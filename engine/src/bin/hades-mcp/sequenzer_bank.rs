//! Eigene Musterbank-Erweiterung, niemals im Callback. Dieselben Felder schreibt und liest die Oberfläche
//! (`ui/js/seq-musterbank.js`): trägt ein Eintrag auch den eigenen Klang des Musters (`musterKlang`,
//! ausdrücklich `null` beim gemeinsamen) und die Länge seiner Fahrtschleifen (`fahrtschleifen`).

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value, json};

fn bank_value(project: &Value) -> Option<&Value> {
    project
        .pointer("/extensions/seqPatternBank")
        .or_else(|| project.pointer("/extensions/seqArbeitsplatz/musterbank"))
}

fn entries(project: &Value) -> Result<&Vec<Value>, String> {
    bank_value(project)
        .and_then(Value::as_array)
        .ok_or_else(|| "Die Musterbank fehlt oder ist ungültig".into())
}

fn owner<'a>(project: &'a Value, deck: Option<&str>) -> Result<(&'a Value, &'a Value), String> {
    let entity = if let Some(deck) = deck {
        let index = crate::ws::deck_index(deck).ok_or("Die Deckadresse ist ungültig")?;
        project["decks"]
            .as_array()
            .and_then(|decks| {
                decks
                    .iter()
                    .find(|d| d["address"].as_u64() == Some(index as u64))
            })
            .ok_or("Das Deck fehlt")?
    } else {
        &project["globalSequencer"]
    };
    let state = if deck.is_some() {
        &entity["sequencer"]
    } else {
        &entity["state"]
    };
    if !entity["id"].is_string() || !state["patternIds"].is_array() {
        return Err("An dieser Adresse fehlt der Sequenzer".into());
    }
    Ok((entity, state))
}

pub(super) fn list(project: &Value, deck: Option<&str>, args: &Value) -> Result<Value, String> {
    let (owner, _) = owner(project, deck)?;
    let query = match args.get("suche") {
        None => String::new(),
        Some(Value::String(query)) => query.trim().to_lowercase(),
        _ => return Err("suche braucht Text".into()),
    };
    let favorites = match args.get("nurFavoriten") {
        None => false,
        Some(Value::Bool(favorites)) => *favorites,
        _ => return Err("nurFavoriten braucht wahr oder falsch".into()),
    };
    let bank = match bank_value(project) {
        None => Vec::new(),
        Some(_) => entries(project)?.clone(),
    };
    let result: Vec<_> = bank.iter().filter(|e| e["ownerId"] == owner["id"]
        && (!favorites || e["favorite"] == true)
        && e["name"].as_str().unwrap_or("").to_lowercase().contains(&query))
        .map(|e| json!({"id":e["id"],"name":e["name"],"favorite":e["favorite"],
            "notes":e["pattern"]["notes"].as_array().map_or(0, Vec::len),"length":e["pattern"]["length"]}))
        .collect();
    Ok(json!({"musterbank":result,"performanceplaetze":8,
        "umfang":"Noten, Länge, Groove, Fahrten und der eigene Klang des Musters; ein gemeinsamer Klang bleibt projektweit"}))
}

fn collect_ids(value: &Value, ids: &mut HashSet<String>) {
    match value {
        Value::Object(map) => {
            if let Some(id) = map.get("id").and_then(Value::as_str) {
                ids.insert(id.into());
            }
            for value in map.values() {
                collect_ids(value, ids);
            }
        }
        Value::Array(values) => {
            for value in values {
                collect_ids(value, ids);
            }
        }
        _ => {}
    }
}

fn collect_references(value: &Value, ids: &mut HashSet<String>) {
    match value {
        Value::Object(map) => {
            for (key, child) in map {
                if key.ends_with("Id")
                    && let Some(id) = child.as_str()
                {
                    ids.insert(id.into());
                }
                if key.ends_with("Ids")
                    && let Some(values) = child.as_array()
                {
                    ids.extend(values.iter().filter_map(Value::as_str).map(str::to_string));
                }
                collect_references(child, ids);
            }
        }
        Value::Array(values) => {
            for child in values {
                collect_references(child, ids);
            }
        }
        _ => {}
    }
}

fn fresh(ids: &mut HashSet<String>, prefix: &str, next: &mut u64) -> String {
    loop {
        *next += 1;
        let id = format!("{prefix}:{next}");
        if ids.insert(id.clone()) {
            return id;
        }
    }
}

/// Gibt einem Muster den eigenen Klang oder nimmt ihn (`null`), wie `musterKlangSetzen` der Oberfläche: Ein
/// leerer Teilbaum verschwindet, wo nichts zu tun ist, bleibt alles.
fn muster_klang_setzen(project: &mut Value, muster: &str, klang: &Value) {
    let hat = project
        .pointer("/extensions/musterKlang/muster")
        .is_some_and(|m| m.get(muster).is_some());
    if klang.is_null() && !hat {
        return;
    }
    if !project["extensions"].is_object() {
        project["extensions"] = json!({});
    }
    let teilbaum = &mut project["extensions"]["musterKlang"];
    if !teilbaum.is_object() {
        *teilbaum = json!({"version": 1});
    }
    if !teilbaum["muster"].is_object() {
        teilbaum["muster"] = json!({});
    }
    if let Some(tafel) = teilbaum["muster"].as_object_mut() {
        if klang.is_null() {
            tafel.remove(muster);
        } else {
            tafel.insert(muster.into(), klang.clone());
        }
    }
    let leer = teilbaum["muster"].as_object().is_none_or(Map::is_empty)
        && teilbaum
            .as_object()
            .is_none_or(|t| t.keys().all(|k| k == "version" || k == "muster"));
    if leer && let Some(extensions) = project["extensions"].as_object_mut() {
        extensions.remove("musterKlang");
    }
}

/// Trägt die Längen geladener Fahrtschleifen nach und wirft Einträge ohne Bahn weg (`extensions.fahrtschleifen`).
fn schleifen_nachziehen(project: &mut Value, neue: Map<String, Value>) {
    let mut laengen = project
        .pointer("/extensions/fahrtschleifen")
        .and_then(Value::as_object)
        .cloned()
        .unwrap_or_default();
    if laengen.is_empty() && neue.is_empty() {
        return;
    }
    laengen.extend(neue);
    let da: HashSet<&str> = project["automation"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|a| a["id"].as_str())
        .collect();
    laengen.retain(|id, _| da.contains(id.as_str()));
    if !project["extensions"].is_object() {
        project["extensions"] = json!({});
    }
    if let Some(extensions) = project["extensions"].as_object_mut() {
        if laengen.is_empty() {
            extensions.remove("fahrtschleifen");
        } else {
            extensions.insert("fahrtschleifen".into(), Value::Object(laengen));
        }
    }
}

pub(super) fn change(project: &Value, deck: Option<&str>, args: &Value) -> Result<Value, String> {
    let (entity, state) = owner(project, deck)?;
    let mut bank = match bank_value(project) {
        None => Vec::new(),
        Some(_) => entries(project)?.clone(),
    };
    let mut result = project.clone();
    let action = args["aktion"].as_str().unwrap_or("");
    let entry_index = bank
        .iter()
        .position(|e| e["id"] == args["bankId"] && e["ownerId"] == entity["id"]);
    if action == "bankFavorit" {
        let index = entry_index.ok_or("Der Bankeintrag gehört nicht zu diesem Sequenzer")?;
        let favorite = args["favorit"]
            .as_bool()
            .ok_or("bankFavorit braucht favorit als wahr oder falsch")?;
        bank[index]["favorite"] = json!(favorite);
    } else {
        let pattern_id = args["muster"]
            .as_str()
            .ok_or("Die Aktion braucht muster als Performanceziel oder Quelle")?;
        if !state["patternIds"]
            .as_array()
            .is_some_and(|ids| ids.iter().take(8).any(|id| id == pattern_id))
        {
            return Err("Einen vorhandenen Performanceplatz von 1 bis 8 wählen".into());
        }
        let index = project["patterns"]
            .as_array()
            .and_then(|patterns| patterns.iter().position(|p| p["id"] == pattern_id))
            .ok_or("Die Musterquelle fehlt")?;
        let pattern = &project["patterns"][index];
        let mut ids = HashSet::new();
        let mut next = 0;
        collect_ids(project, &mut ids);
        if action == "bankSichern" {
            let name = args["name"]
                .as_str()
                .map(str::trim)
                .filter(|name| !name.is_empty() && name.chars().count() <= 120)
                .ok_or("Einen Namen mit 1 bis 120 Zeichen wählen")?;
            if bank.len() >= 512 {
                return Err("Die Musterbank fasst höchstens 512 Varianten je Projekt".into());
            }
            let mut automation = Vec::new();
            for id in pattern["automationIds"].as_array().into_iter().flatten() {
                let lane = project["automation"]
                    .as_array()
                    .and_then(|lanes| lanes.iter().find(|a| a["id"] == *id))
                    .ok_or("Eine Musterautomation fehlt; nichts gesichert")?;
                automation.push(lane.clone());
            }
            let klang = project
                .pointer("/extensions/musterKlang/muster")
                .and_then(|m| m.get(pattern_id))
                .cloned()
                .unwrap_or(Value::Null);
            let schleifen: Map<String, Value> = automation
                .iter()
                .filter_map(|a| {
                    let id = a["id"].as_str()?;
                    let ticks = project
                        .pointer("/extensions/fahrtschleifen")?
                        .get(id)?
                        .clone();
                    Some((id.to_string(), ticks))
                })
                .collect();
            let mut eintrag = json!({"id":fresh(&mut ids,"bank", &mut next),"name":name,
                "ownerId":entity["id"],"favorite":false,"pattern":pattern,"automation":automation,
                "musterKlang":klang});
            if !schleifen.is_empty() {
                eintrag["fahrtschleifen"] = Value::Object(schleifen);
            }
            bank.push(eintrag);
        } else if action == "bankLaden" {
            let entry =
                &bank[entry_index.ok_or("Der Bankeintrag gehört nicht zu diesem Sequenzer")?];
            if project.pointer("/extensions/favoriteProtection/project") == Some(&json!(true))
                || project
                    .pointer("/extensions/favoriteProtection/patternIds")
                    .and_then(Value::as_array)
                    .is_some_and(|ids| ids.contains(&json!(pattern_id)))
            {
                return Err("Der Performanceplatz ist geschützt. Einen freien Platz wählen oder ausdrücklich freigeben".into());
            }
            let mut loaded = entry["pattern"].clone();
            let notes = loaded["notes"]
                .as_array_mut()
                .ok_or("Die archivierten Noten fehlen")?;
            let mut remap = HashMap::new();
            remap.insert(loaded_id(entry)?, pattern_id.to_string());
            for note in notes {
                if !entity["trackIds"]
                    .as_array()
                    .is_some_and(|tracks| tracks.contains(&note["trackId"]))
                {
                    return Err("Eine gespeicherte Stimme fehlt. Die Bank bleibt erhalten".into());
                }
                let id = fresh(&mut ids, "bank-load", &mut next);
                remap.insert(
                    note["id"]
                        .as_str()
                        .ok_or("Eine Notenkennung fehlt")?
                        .to_string(),
                    id.clone(),
                );
                note["id"] = json!(id);
            }
            let mut lanes = entry["automation"]
                .as_array()
                .ok_or("Die archivierte Automation fehlt")?
                .clone();
            for lane in &mut lanes {
                let id = fresh(&mut ids, "bank-load", &mut next);
                remap.insert(
                    lane["id"]
                        .as_str()
                        .ok_or("Eine Bahnkennung fehlt")?
                        .to_string(),
                    id.clone(),
                );
                lane["id"] = json!(id);
                for point in lane["points"].as_array_mut().into_iter().flatten() {
                    point["id"] = json!(fresh(&mut ids, "bank-load", &mut next));
                }
            }
            for lane in &mut lanes {
                if let Some(id) = lane["targetId"].as_str().and_then(|id| remap.get(id)) {
                    lane["targetId"] = json!(id);
                }
            }
            loaded["id"] = json!(pattern_id);
            loaded["ownerId"] = entity["id"].clone();
            loaded["name"] = entry["name"].clone();
            loaded["automationIds"] = json!(lanes.iter().map(|a| &a["id"]).collect::<Vec<_>>());
            result["patterns"][index] = loaded;
            let old: Vec<Value> = pattern["automationIds"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            let mut automation = project["automation"]
                .as_array()
                .cloned()
                .unwrap_or_default();
            let mut live = result.clone();
            live.as_object_mut()
                .ok_or("Das Projekt ist ungültig")?
                .remove("extensions");
            live["automation"] = json!(
                automation
                    .iter()
                    .filter(|a| !old.contains(&a["id"]))
                    .collect::<Vec<_>>()
            );
            let mut references = HashSet::new();
            collect_references(&live, &mut references);
            automation.retain(|a| {
                !old.contains(&a["id"])
                    || a["id"].as_str().is_some_and(|id| references.contains(id))
            });
            automation.extend(lanes);
            result["automation"] = json!(automation);
            // Eine Fassung ohne das Feld ist älter: Der Zielplatz behält dann seinen Klang.
            if let Some(klang) = entry.get("musterKlang") {
                muster_klang_setzen(&mut result, pattern_id, klang);
            }
            let neue = entry["fahrtschleifen"]
                .as_object()
                .into_iter()
                .flatten()
                .filter_map(|(alt, ticks)| Some((remap.get(alt)?.clone(), ticks.clone())))
                .collect();
            schleifen_nachziehen(&mut result, neue);
        } else {
            return Err("Unbekannte Bankaktion".into());
        }
    }
    if !result["extensions"].is_object() {
        result["extensions"] = json!({});
    }
    if result.pointer("/extensions/seqPatternBank").is_none()
        && let Some(workspace) = result["extensions"]["seqArbeitsplatz"].as_object_mut()
        && workspace.get("musterbank").is_some_and(Value::is_array)
    {
        workspace.remove("musterbank");
    }
    result["extensions"]["seqPatternBank"] = json!(bank);
    Ok(result)
}

fn loaded_id(entry: &Value) -> Result<String, String> {
    entry["pattern"]["id"]
        .as_str()
        .map(str::to_string)
        .ok_or_else(|| "Die archivierte Musterkennung fehlt".into())
}
