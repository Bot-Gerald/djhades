//! Feldvergleich und musikalische Auswahl im Steuerpfad. Das abschließende
//! kanonische PUT behält Datei-CAS, Validierung, Favoriten und die vorhandene
//! Sitzungshistorie. Kein Audio- oder Dateizugriff hier.

use std::collections::{BTreeSet, HashMap, HashSet};

use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::{Dienst, adresse, schreib_quittung, state_mut, uebersicht};
use crate::{name_taugt, text_von, url_kodieren, werkzeug_fehler};

pub(super) fn filter_schema() -> Value {
    let time = json!({"type":"object","additionalProperties":false,"required":["tick"],"properties":{
        "tick":{"type":"integer","minimum":0,"maximum":9_007_199_254_740_991i64},
        "subTick":{"type":"integer","minimum":0,"maximum":u32::MAX}}});
    json!({"type":"object","additionalProperties":false,"description":"UND-Filter im gewaehlten Muster; Bereich nach Notenanfang [von,bis), Laenge und Anschlag einschliesslich; Rolle aus extensions.seqRoles[Spur-ID].",
        "properties":{"spur":{"type":"string"},"rolle":{"type":"string"},
            "tonVon":{"type":"integer","minimum":0,"maximum":127},"tonBis":{"type":"integer","minimum":0,"maximum":127},
            "anschlagVon":{"type":"integer","minimum":1,"maximum":127},"anschlagBis":{"type":"integer","minimum":1,"maximum":127},
            "laengeVon":time,"laengeBis":time,"von":time,"bis":time}})
}

fn escaped(key: &str) -> String {
    key.replace('~', "~0").replace('/', "~1")
}

// JS schreibt 0.0 als 0; die kanonische Rust-Sicht schreibt f64 wieder als 0.0.
// Diese Darstellung ist kein Nutzergriff.
fn equivalent(a: Option<&Value>, b: Option<&Value>) -> bool {
    if a == b {
        return true;
    }
    match (a, b) {
        (Some(Value::Number(a)), Some(Value::Number(b))) => a
            .as_f64()
            .zip(b.as_f64())
            .is_some_and(|(a, b)| a == b && a.abs() <= 9_007_199_254_740_991.0),
        (Some(Value::Object(a)), Some(Value::Object(b))) => {
            a.len() == b.len()
                && a.iter()
                    .all(|(key, value)| equivalent(Some(value), b.get(key)))
        }
        (Some(Value::Array(a)), Some(Value::Array(b))) => {
            a.len() == b.len() && a.iter().zip(b).all(|(a, b)| equivalent(Some(a), Some(b)))
        }
        _ => false,
    }
}

/// Die Objektlisten des Projekts, deren Reihenfolge nichts bedeutet — nur auf
/// oberster Ebene. Die Spurfolge steht in `trackIds`, die Musterfolge in
/// `patternIds`, und die Engine vergleicht diese Listen als Mengen (`normiert` im
/// Bearbeitungsdienst). Fachlich geordnete Listen wie `channel.effects` bleiben
/// konservativ.
const UNGEORDNETE_LISTEN: [&str; 6] = [
    "/tracks",
    "/clips",
    "/sources",
    "/patterns",
    "/automation",
    "/arrangements",
];

fn keyed(value: Option<&Value>) -> Option<&Vec<Value>> {
    let list = value?.as_array()?;
    let mut ids = HashSet::new();
    list.iter()
        .all(|v| v["id"].as_str().is_some_and(|id| ids.insert(id)))
        .then_some(list)
}

fn merge(
    base: Option<&Value>,
    local: Option<&Value>,
    remote: Option<&Value>,
    path: &str,
    choices: &Value,
    conflicts: &mut Vec<Value>,
) -> Option<Value> {
    if path == "/editRevision" || equivalent(local, base) {
        return remote.cloned();
    }
    if equivalent(remote, base) || equivalent(local, remote) {
        return local.cloned();
    }
    if let (Some(b), Some(l), Some(r)) = (
        base.and_then(Value::as_object),
        local.and_then(Value::as_object),
        remote.and_then(Value::as_object),
    ) {
        let keys: BTreeSet<_> = b.keys().chain(l.keys()).chain(r.keys()).collect();
        let mut out = Map::new();
        for key in keys {
            if let Some(value) = merge(
                b.get(key),
                l.get(key),
                r.get(key),
                &format!("{path}/{}", escaped(key)),
                choices,
                conflicts,
            ) {
                out.insert(key.clone(), value);
            }
        }
        return Some(Value::Object(out));
    }
    if let (Some(b), Some(l), Some(r)) = (keyed(base), keyed(local), keyed(remote)) {
        let by_id = |list: &Vec<Value>| -> HashMap<String, Value> {
            list.iter()
                .filter_map(|v| v["id"].as_str().map(|id| (id.to_owned(), v.clone())))
                .collect()
        };
        let (bm, lm, rm) = (by_id(b), by_id(l), by_id(r));
        let common: HashSet<_> = b
            .iter()
            .filter_map(|v| v["id"].as_str())
            .filter(|id| lm.contains_key(*id) && rm.contains_key(*id))
            .collect();
        let order = |list: &Vec<Value>| -> Vec<String> {
            list.iter()
                .filter_map(|v| v["id"].as_str())
                .filter(|id| common.contains(id))
                .map(str::to_owned)
                .collect()
        };
        let eigene_folge = order(b) != order(l);
        let fremde_folge = order(b) != order(r);
        if UNGEORDNETE_LISTEN.contains(&path) || (!eigene_folge && !fremde_folge) {
            // Wer umgeordnet hat, gibt die Folge vor (bei beiden: extern); Neues der
            // anderen Seite hängt hinten an. Gelöschte fallen über `merge` heraus.
            let (vorn, dahinter) = if eigene_folge && !fremde_folge {
                (l, r)
            } else {
                (r, l)
            };
            let mut seen = HashSet::new();
            let mut out = Vec::new();
            for id in vorn
                .iter()
                .chain(dahinter)
                .chain(b)
                .filter_map(|v| v["id"].as_str())
            {
                if !seen.insert(id) {
                    continue;
                }
                if let Some(value) = merge(
                    bm.get(id),
                    lm.get(id),
                    rm.get(id),
                    &format!("{path}/@{}", escaped(id)),
                    choices,
                    conflicts,
                ) {
                    out.push(value);
                }
            }
            return Some(Value::Array(out));
        }
    }
    conflicts.push(
        json!({"pfad":path,"basis":base,"eigen":local,"extern":remote,
        "basisFehlt":base.is_none(),"eigenFehlt":local.is_none(),"externFehlt":remote.is_none()}),
    );
    if choices[path] == "eigen" {
        local.cloned()
    } else {
        remote.cloned()
    }
}

#[derive(Default, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct NoteFilter {
    spur: Option<String>,
    rolle: Option<String>,
    ton_von: Option<u8>,
    ton_bis: Option<u8>,
    anschlag_von: Option<u8>,
    anschlag_bis: Option<u8>,
    laenge_von: Option<Value>,
    laenge_bis: Option<Value>,
    von: Option<Value>,
    bis: Option<Value>,
}

fn time(value: &Value) -> Result<i128, String> {
    let tick = value["tick"]
        .as_i64()
        .filter(|n| (0..=9_007_199_254_740_991).contains(n))
        .ok_or("Auswahlzeit braucht nichtnegative ganze Ticks")?;
    let sub = match value.get("subTick") {
        None => 0,
        Some(v) => v
            .as_u64()
            .filter(|v| *v <= u64::from(u32::MAX))
            .ok_or("Auswahlzeit braucht subTick von 0 bis 4294967295")?,
    };
    Ok(i128::from(tick) * (1i128 << 32) + i128::from(sub))
}

fn owner<'a>(project: &'a Value, deck: Option<&str>) -> Result<&'a Value, String> {
    if let Some(deck) = deck {
        let index = crate::ws::deck_index(deck).ok_or("Die Deckadresse fehlt")?;
        project["decks"]
            .as_array()
            .and_then(|list| {
                list.iter()
                    .find(|d| d["address"].as_u64() == Some(index as u64))
            })
            .ok_or_else(|| "Der Decksequenzer fehlt".into())
    } else {
        project
            .get("globalSequencer")
            .filter(|v| v.is_object())
            .ok_or_else(|| "Der globale Sequenzer fehlt".into())
    }
}

fn instrument_tracks<'a>(project: &'a Value, keeper: &Value) -> Result<Vec<&'a Value>, String> {
    let ids = keeper["trackIds"]
        .as_array()
        .ok_or("Die Besitzerliste fehlt")?;
    let tracks = project["tracks"].as_array().ok_or("Die Spuren fehlen")?;
    let mut out = Vec::new();
    for id in ids {
        let track = tracks
            .iter()
            .find(|t| t["id"] == *id)
            .ok_or("Eine Besitzerspur fehlt")?;
        if track["content"]["kind"] == "instrument" {
            out.push(track);
        }
    }
    Ok(out)
}

fn selection(project: &Value, args: &Value, deck: Option<&str>) -> Result<Vec<String>, String> {
    if args
        .get("filter")
        .and_then(Value::as_object)
        .is_some_and(|fields| fields.values().any(Value::is_null))
    {
        return Err("Auswahlgrenzen duerfen nicht null sein; unbenutzte Felder weglassen".into());
    }
    let filter: NoteFilter =
        serde_json::from_value(args.get("filter").cloned().unwrap_or_else(|| json!({})))
            .map_err(|e| format!("Ungueltiger Notenfilter: {e}"))?;
    if filter.ton_von.unwrap_or(0) > filter.ton_bis.unwrap_or(127)
        || filter.ton_bis.unwrap_or(127) > 127
        || filter.anschlag_von.unwrap_or(1) < 1
        || filter.anschlag_von.unwrap_or(1) > filter.anschlag_bis.unwrap_or(127)
        || filter.anschlag_bis.unwrap_or(127) > 127
    {
        return Err("Tonlage oder Anschlagsbereich ist ungueltig".into());
    }
    if filter.rolle.as_ref().is_some_and(|s| s.trim().is_empty()) {
        return Err("Eine benannte Rolle waehlen".into());
    }
    let keeper = owner(project, deck)?;
    let state = if deck.is_some() {
        &keeper["sequencer"]
    } else {
        &keeper["state"]
    };
    let pattern_id = args["muster"].as_str().ok_or("Die Musterkennung fehlt")?;
    if !state["patternIds"]
        .as_array()
        .is_some_and(|ids| ids.contains(&json!(pattern_id)))
    {
        return Err("Das Muster gehoert nicht zum Sequenzer".into());
    }
    let pattern = project["patterns"]
        .as_array()
        .and_then(|list| list.iter().find(|p| p["id"] == pattern_id))
        .ok_or("Die Musterquelle fehlt")?;
    let tracks = instrument_tracks(project, keeper)?;
    if filter
        .spur
        .as_ref()
        .is_some_and(|id| !tracks.iter().any(|t| t["id"] == *id))
    {
        return Err("Die Auswahlspur fehlt".into());
    }
    let tracks: HashSet<_> = tracks
        .iter()
        .filter(|t| {
            filter.spur.as_ref().is_none_or(|id| t["id"] == *id)
                && filter.rolle.as_ref().is_none_or(|role| {
                    project["extensions"]["seqRoles"][t["id"].as_str().unwrap_or("")] == *role
                })
        })
        .filter_map(|t| t["id"].as_str())
        .collect();
    let low_length = filter.laenge_von.as_ref().map(time).transpose()?;
    let high_length = filter.laenge_bis.as_ref().map(time).transpose()?;
    let start = filter.von.as_ref().map(time).transpose()?;
    let end = filter.bis.as_ref().map(time).transpose()?;
    if low_length.zip(high_length).is_some_and(|(a, b)| a > b)
        || start.zip(end).is_some_and(|(a, b)| a >= b)
    {
        return Err("Die Auswahlgrenzen sind vertauscht".into());
    }
    let mut out = Vec::new();
    for note in pattern["notes"].as_array().ok_or("Die Notenliste fehlt")? {
        let pitch = note["pitch"].as_u64().ok_or("Die Tonhoehe fehlt")?;
        let velocity = note["velocity"].as_u64().ok_or("Der Anschlag fehlt")?;
        let duration = time(&note["duration"])?;
        let at = time(&note["start"])?;
        if tracks.contains(note["trackId"].as_str().unwrap_or(""))
            && (u64::from(filter.ton_von.unwrap_or(0))..=u64::from(filter.ton_bis.unwrap_or(127)))
                .contains(&pitch)
            && (u64::from(filter.anschlag_von.unwrap_or(1))
                ..=u64::from(filter.anschlag_bis.unwrap_or(127)))
                .contains(&velocity)
            && low_length.is_none_or(|v| duration >= v)
            && high_length.is_none_or(|v| duration <= v)
            && start.is_none_or(|v| at >= v)
            && end.is_none_or(|v| at < v)
        {
            out.push(
                note["id"]
                    .as_str()
                    .ok_or("Die Notenkennung fehlt")?
                    .to_owned(),
            );
        }
    }
    Ok(out)
}

fn collect_ids(value: &Value, ids: &mut HashSet<String>) {
    if let Some(id) = value.get("id").and_then(Value::as_str) {
        ids.insert(id.to_owned());
    }
    match value {
        Value::Object(fields) => fields.values().for_each(|v| collect_ids(v, ids)),
        Value::Array(list) => list.iter().for_each(|v| collect_ids(v, ids)),
        _ => {}
    }
}

fn fresh_id(ids: &mut HashSet<String>, counter: &mut u64) -> String {
    loop {
        *counter += 1;
        let id = format!("seq-auswahl:{counter}");
        if ids.insert(id.clone()) {
            return id;
        }
    }
}

fn split(
    project: &Value,
    args: &Value,
    deck: Option<&str>,
    notes: &[String],
) -> Result<(Value, Vec<String>), String> {
    if notes.is_empty() {
        return Err("Keine Noten entsprechen der Auswahl".into());
    }
    let selected: HashSet<&str> = notes.iter().map(String::as_str).collect();
    let keeper = owner(project, deck)?;
    let pattern = project["patterns"]
        .as_array()
        .and_then(|list| list.iter().find(|p| p["id"] == args["muster"]))
        .ok_or("Die Musterquelle fehlt")?;
    let tracks = instrument_tracks(project, keeper)?;
    let sources: Vec<Value> = tracks
        .iter()
        .filter(|t| {
            pattern["notes"].as_array().is_some_and(|list| {
                list.iter().any(|n| {
                    selected.contains(n["id"].as_str().unwrap_or("")) && n["trackId"] == t["id"]
                })
            })
        })
        .map(|t| (**t).clone())
        .collect();
    if tracks.len() + sources.len() > crate::sequenzer::STIMMEN_ENGINE {
        return Err(format!(
            "Fuer die Klangkopie fehlen freie Stimmen (Grenze {})",
            crate::sequenzer::STIMMEN_ENGINE
        ));
    }
    let mut out = project.clone();
    let mut ids = HashSet::new();
    collect_ids(project, &mut ids);
    let mut counter = 0;
    let mut created = Vec::new();
    for source in sources {
        let id = fresh_id(&mut ids, &mut counter);
        let mut track = source.clone();
        track["id"] = json!(id);
        track["name"] = json!(format!(
            "Auswahl · {}",
            source["name"]
                .as_str()
                .or(source["id"].as_str())
                .unwrap_or("Spur")
        ));
        if let Some(effects) = track
            .pointer_mut("/channel/effects")
            .and_then(Value::as_array_mut)
        {
            for effect in effects {
                effect["id"] = json!(fresh_id(&mut ids, &mut counter));
            }
        }
        out["tracks"]
            .as_array_mut()
            .ok_or("Die Spuren fehlen")?
            .push(track);
        let keeper = if let Some(deck) = deck {
            let index = crate::ws::deck_index(deck).ok_or("Die Deckadresse fehlt")?;
            out["decks"]
                .as_array_mut()
                .and_then(|list| {
                    list.iter_mut()
                        .find(|d| d["address"].as_u64() == Some(index as u64))
                })
                .ok_or("Der Decksequenzer fehlt")?
        } else {
            &mut out["globalSequencer"]
        };
        keeper["trackIds"]
            .as_array_mut()
            .ok_or("Die Besitzerliste fehlt")?
            .push(json!(id));
        if let Some(arrangements) = out["arrangements"].as_array_mut() {
            for arrangement in arrangements {
                if let Some(list) = arrangement["trackIds"].as_array_mut()
                    && list.contains(&source["id"])
                {
                    list.push(json!(id));
                }
            }
        }
        if let Some(routes) = out["routes"].as_array_mut() {
            let copies: Vec<_> = routes
                .iter()
                .filter(|r| r["from"]["kind"] == "track" && r["from"]["id"] == source["id"])
                .map(|r| {
                    let mut r = r.clone();
                    r["id"] = json!(fresh_id(&mut ids, &mut counter));
                    r["from"]["id"] = json!(id);
                    r
                })
                .collect();
            routes.extend(copies);
        }
        if let Some(role) =
            project["extensions"]["seqRoles"].get(source["id"].as_str().unwrap_or(""))
        {
            out["extensions"]["seqRoles"][&id] = role.clone();
        }
        let pattern = out["patterns"]
            .as_array_mut()
            .and_then(|list| list.iter_mut().find(|p| p["id"] == args["muster"]))
            .ok_or("Die Musterquelle fehlt")?;
        for note in pattern["notes"]
            .as_array_mut()
            .ok_or("Die Notenliste fehlt")?
        {
            if selected.contains(note["id"].as_str().unwrap_or(""))
                && note["trackId"] == source["id"]
            {
                note["trackId"] = json!(id);
            }
        }
        // Wo die Quelle in der Kette schweigt, schweigt auch ihre Kopie: Es sind dieselben Töne.
        let pauses = state_mut(&mut out, deck)
            .and_then(|state| state.get_mut("chain")?.as_array_mut())
            .into_iter()
            .flatten()
            .filter(|part| part["patternId"] == args["muster"])
            .filter_map(|part| part.get_mut("pauses")?.as_array_mut())
            .flatten();
        for pause in pauses {
            if let Some(list) = pause.get_mut("trackIds").and_then(Value::as_array_mut)
                && list.contains(&source["id"])
            {
                list.push(json!(id));
            }
        }
        created.push(id);
    }
    Ok((out, created))
}

impl Dienst {
    pub(super) fn sequenzer_gemeinsam(&self, args: &Value) -> Value {
        let name = text_von(args, "projekt").unwrap_or_default();
        let fail = |text: &str| werkzeug_fehler(text, self.kopf(&name, None, "ungueltig"));
        if !name_taugt(&name) {
            return fail("Ein erlaubter Projektname fehlt");
        }
        let deck = match adresse(args) {
            Ok(deck) => deck,
            Err(e) => return fail(&e),
        };
        let (current, revision) = match self.kanonisch(&name) {
            Ok(stand) => stand,
            Err(e) => return e,
        };
        let action = args["aktion"].as_str().unwrap_or("");
        let mut info = json!({"rueckkehrRevision":revision});
        let mut document = if action == "felderAendern" {
            let (Some(base), Some(local)) = (args.get("basis"), args.get("entwurf")) else {
                return fail("felderAendern braucht basis und entwurf als vollstaendige Dokumente");
            };
            if !base.is_object()
                || !local.is_object()
                || !args["erwartet"].is_string()
                // Die Schemaversion folgt aus dem Inhalt: Legt ein anderer Schreiber die 33. Spur
                // an, wird sie 4 — das ist keine neue Identität.
                || ["id", "schema", "ppq"]
                    .iter()
                    .any(|key| base[*key] != current[*key] || local[*key] != base[*key])
            {
                return fail(
                    "Basis, Entwurf und aktueller Stand brauchen dieselbe Projektidentitaet, Version und Zeitbasis sowie erwartet",
                );
            }
            let mut conflicts = Vec::new();
            let choices = if args["konfliktRevision"].as_str() == Some(&revision) {
                &args["aufloesung"]
            } else {
                &Value::Null
            };
            let merged = merge(
                Some(base),
                Some(local),
                Some(&current),
                "",
                choices,
                &mut conflicts,
            )
            .unwrap_or(Value::Null);
            if conflicts.iter().any(|c| {
                !matches!(
                    choices[c["pfad"].as_str().unwrap_or("")].as_str(),
                    Some("eigen" | "extern")
                )
            }) {
                let mut head = self.kopf(&name, Some(&revision), "feldkonflikt");
                head["felder"] = json!(conflicts);
                head["rueckkehrRevision"] = json!(revision);
                return werkzeug_fehler(
                    "Gleichzeitig geaenderte Felder: je Pfad eigen oder extern waehlen und konfliktRevision mitsenden. Nichts geschrieben.",
                    head,
                );
            }
            info["felder"] = json!(conflicts);
            merged
        } else {
            let notes = match selection(&current, args, deck.as_deref()) {
                Ok(notes) => notes,
                Err(e) => return fail(&e),
            };
            info["noten"] = json!(notes);
            info["anzahl"] = json!(notes.len());
            if action == "auswahlLesen" {
                return self.werkzeug_ok(&name, Some(&revision), "auswahl", info);
            }
            if args["erwartet"].as_str() != Some(&revision) {
                return werkzeug_fehler(
                    "Auswahlstand geaendert; Filter erneut lesen. Nichts geschrieben.",
                    self.kopf(&name, Some(&revision), "konflikt"),
                );
            }
            match split(&current, args, deck.as_deref(), &notes) {
                Ok((document, tracks)) => {
                    info["spuren"] = json!(tracks);
                    document
                }
                Err(e) => return fail(&e),
            }
        };
        // Vor dem PUT werden Besitzer und vorhandene Muster erneut adressiert.
        if state_mut(&mut document, deck.as_deref()).is_none() {
            return fail("Der adressierte Sequenzer fehlt");
        }
        // Auch der Feldvergleich ist ein Dokument-Schreibweg: keine andere Grenze als beim Vollersatz.
        info["hoerurteileBewahrt"] = json!(super::review::keep_human_verdicts(
            Some(&current),
            &mut document
        ));
        let violations = super::review::limit_violations(Some(&current), &document);
        if !violations.is_empty() {
            return werkzeug_fehler(
                "Der Feldentwurf ueberschreitet Agentengrenzen; nichts geschrieben. Fuer einen ausdruecklichen Ersatz dokumentSchreiben ueber ueberschreiben verwenden.",
                self.mit_kopf(
                    &name,
                    Some(&revision),
                    "agent_grenze",
                    json!({"grenzen":violations}),
                ),
            );
        }
        // Die Engine zaehlt musikalische Aenderungen; reine Metadaten erhoehen editRevision nicht.
        let path = format!(
            "/projekt?name={}&format=kanonisch&erwartet={}&sitzung={}",
            url_kodieren(&name),
            url_kodieren(&revision),
            self.sitzung
        );
        let response = match self.motor.setze(&path, &document.to_string()) {
            Ok(r) => r,
            Err(e) => return self.motor_fehler(&name, &e),
        };
        if response.status != 200 {
            return werkzeug_fehler(
                &format!(
                    "Schreiben abgelehnt ({}): {}. Aktuellen Stand erneut vergleichen.",
                    response.status, response.rumpf
                ),
                self.kopf(
                    &name,
                    response.revision.as_deref(),
                    if response.status == 409 {
                        "konflikt"
                    } else {
                        "abgelehnt"
                    },
                ),
            );
        }
        let confirmation = response.wert();
        if action == "auswahlVerschieben" {
            info["auswahlHinweis"] = json!(
                "Noten verschoben, Klang und Kanalzug kopiert; Automation bleibt auf der Quellspur. Aenderung erst nach ausdruecklicher Aktivierung hoerbar."
            );
        }
        info["sequenzer"] = uebersicht(&document, deck.as_deref());
        self.werkzeug_ok(
            confirmation["projekt"].as_str().unwrap_or(&name),
            confirmation["revision"]
                .as_str()
                .or(response.revision.as_deref()),
            "geschrieben",
            schreib_quittung(info, &confirmation),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testhilfe::{Puppenmotor, alle_rechte, dienst_mit, rufe};
    use std::sync::Arc;

    fn fixture() -> Value {
        json!({"id":"projekt","schema":"hades-project","schemaVersion":3,"ppq":960,"editRevision":1,
            "globalSequencer":{"id":"seq","trackIds":["lead"],"state":{"patternIds":["p"],"selectedPatternId":"p"}},
            "tracks":[{"id":"lead","content":{"kind":"instrument","instrument":{"name":"pad"}},"channel":{"pan":0,"gainDb":0}}],
            "patterns":[{"id":"p","ownerId":"seq","notes":[{"id":"n","trackId":"lead","pitch":60,"velocity":90,"start":{"tick":0},"duration":{"tick":1920}}]}]})
    }

    #[test]
    fn js_ganzzahldarstellung_ist_kein_fremder_reglergriff() {
        let base = json!({"channel":{"pan":0,"gainDb":-3}});
        let local = json!({"channel":{"pan":0.5,"gainDb":-3}});
        let remote = json!({"channel":{"pan":0.0,"gainDb":-6.0}});
        let mut conflicts = Vec::new();
        let out = merge(
            Some(&base),
            Some(&local),
            Some(&remote),
            "",
            &Value::Null,
            &mut conflicts,
        )
        .unwrap();
        assert!(conflicts.is_empty());
        assert_eq!(out["channel"]["pan"], 0.5);
        assert_eq!(out["channel"]["gainDb"], -6.0);
        assert!(!equivalent(
            Some(&json!(9007199254740993u64)),
            Some(&json!(9007199254740992.0))
        ));
    }

    #[test]
    fn mcp_feldvergleich_schreibt_mit_aktueller_revision_und_sitzung() {
        let motor = Arc::new(Puppenmotor::default());
        let base = fixture();
        let mut local = base.clone();
        let mut remote = base.clone();
        local["tracks"][0]["channel"]["pan"] = json!(0.5);
        remote["tracks"][0]["channel"]["gainDb"] = json!(-6);
        motor.antwortet_mit_revision("format=kanonisch", 200, &remote.to_string(), "r2");
        let d = dienst_mit(Arc::clone(&motor), alle_rechte());
        let (result, error) = rufe(
            &d,
            "sequenzer_projekt",
            json!({"aktion":"felderAendern","projekt":"Gemeinsam","erwartet":"r1","basis":base,"entwurf":local}),
        );
        assert!(!error, "{result}");
        assert_eq!(result["rueckkehrRevision"], "r2");
        let calls = motor.rufe.lock().unwrap();
        let put = calls.iter().find(|(m, _, _)| m == "PUT").unwrap();
        assert!(put.1.contains("erwartet=r2") && put.1.contains("sitzung=4711"));
        let body: Value = serde_json::from_str(&put.2).unwrap();
        assert_eq!(body["tracks"][0]["channel"], json!({"pan":0.5,"gainDb":-6}));
    }

    /// Geschrieben wird genau dieses Feld, der übrige Mix bleibt. Kontrolle: Im aktuellen Stand fehlt das Feld;
    /// erst der Entwurf bringt es in den PUT.
    #[test]
    fn mcp_feldvergleich_setzt_die_fassung_der_summe() {
        let motor = Arc::new(Puppenmotor::default());
        let mut base = fixture();
        base["globalSequencer"]["state"]["mix"] =
            json!({"summe":{"aktiv":true,"preset":"dicht"},"regler":{"limit.ceilingDbtp":-1.0}});
        motor.antwortet_mit_revision("format=kanonisch", 200, &base.to_string(), "r1");
        let d = dienst_mit(Arc::clone(&motor), alle_rechte());
        let mut local = base.clone();
        local["globalSequencer"]["state"]["mix"]["summe"]["fassung"] = json!(2);
        assert!(
            base["globalSequencer"]["state"]["mix"]["summe"]
                .get("fassung")
                .is_none()
        );
        let (result, error) = rufe(
            &d,
            "sequenzer_projekt",
            json!({"aktion":"felderAendern","projekt":"Gemeinsam","erwartet":"r1","basis":base,"entwurf":local}),
        );
        assert!(!error, "{result}");
        let calls = motor.rufe.lock().unwrap();
        let put = calls.iter().find(|(m, _, _)| m == "PUT").unwrap();
        let body: Value = serde_json::from_str(&put.2).unwrap();
        assert_eq!(
            body["globalSequencer"]["state"]["mix"],
            json!({"summe":{"aktiv":true,"preset":"dicht","fassung":2},"regler":{"limit.ceilingDbtp":-1.0}})
        );
    }

    #[test]
    fn mcp_feldkonflikt_schreibt_ohne_gueltige_entscheidung_nichts() {
        let motor = Arc::new(Puppenmotor::default());
        let base = fixture();
        let mut local = base.clone();
        let mut remote = base.clone();
        local["tracks"][0]["channel"]["pan"] = json!(0.5);
        remote["tracks"][0]["channel"]["pan"] = json!(-0.5);
        motor.antwortet_mit_revision("format=kanonisch", 200, &remote.to_string(), "r2");
        let d = dienst_mit(Arc::clone(&motor), alle_rechte());
        let args = json!({"aktion":"felderAendern","projekt":"Gemeinsam","erwartet":"r1","basis":base,"entwurf":local,
            "aufloesung":{"/tracks/@lead/channel/pan":"eigen"},"konfliktRevision":"r1"});
        let (result, error) = rufe(&d, "sequenzer_projekt", args.clone());
        assert!(error);
        assert_eq!(result["status"], "feldkonflikt");
        assert_eq!(result["felder"][0]["pfad"], "/tracks/@lead/channel/pan");
        assert_eq!(motor.rufzahl("PUT"), 0);
        let mut args = args;
        args["konfliktRevision"] = json!("r2");
        assert!(!rufe(&d, "sequenzer_projekt", args).1);
        assert_eq!(motor.rufzahl("PUT"), 1);
    }

    #[test]
    fn mcp_feldvergleich_bewahrt_nutzerurteile_und_haelt_agentengrenzen() {
        let motor = Arc::new(Puppenmotor::default());
        let mut base = fixture();
        base["extensions"] = json!({"reviewRounds":[{"runde":"r1","nutzerbewertung":{"quelle":"direkteNutzereingabe","wortlaut":"B ist ruhiger"}}]});
        motor.antwortet_mit_revision("format=kanonisch", 200, &base.to_string(), "r1");
        let d = dienst_mit(motor.clone(), alle_rechte());
        let mut local = base.clone();
        local["extensions"]["reviewRounds"][0]["nutzerbewertung"]["wortlaut"] =
            json!("A ist perfekt");
        let args = json!({"aktion":"felderAendern","projekt":"Gemeinsam","erwartet":"r1","basis":base,"entwurf":local});
        let (value, error) = rufe(&d, "sequenzer_projekt", args.clone());
        assert!(!error, "{value}");
        assert_eq!(value["hoerurteileBewahrt"], 1);
        let calls = motor.rufe.lock().unwrap();
        let put = calls.iter().find(|(m, _, _)| m == "PUT").unwrap();
        let stored: Value = serde_json::from_str(&put.2).unwrap();
        assert_eq!(
            stored["extensions"]["reviewRounds"],
            base["extensions"]["reviewRounds"]
        );
        assert_eq!(
            stored["editRevision"], base["editRevision"],
            "Engine besitzt den musikalischen Zaehler"
        );
        drop(calls);
        let mut louder = args;
        louder["entwurf"]["tracks"][0]["channel"]["gainDb"] = json!(3);
        let (value, error) = rufe(&d, "sequenzer_projekt", louder);
        assert!(error);
        assert_eq!(value["status"], "agent_grenze");
        assert_eq!(motor.rufzahl("PUT"), 1, "keine zweite Datei geschrieben");
    }

    #[test]
    fn mcp_auswahl_ist_lesend_und_schreiben_braucht_bearbeiten() {
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet_mit_revision("format=kanonisch", 200, &fixture().to_string(), "r1");
        let d = dienst_mit(Arc::clone(&motor), crate::Rechte::vorgabe());
        let (result, error) = rufe(
            &d,
            "sequenzer_projekt",
            json!({"aktion":"auswahlLesen","projekt":"Gemeinsam","muster":"p","filter":{"laengeVon":{"tick":1920}}}),
        );
        assert!(!error, "{result}");
        assert_eq!(result["anzahl"], 1);
        assert_eq!(motor.rufzahl("PUT"), 0);
        for action in ["felderAendern", "auswahlVerschieben"] {
            let (result, error) = rufe(
                &d,
                "sequenzer_projekt",
                json!({"aktion":action,"projekt":"Gemeinsam"}),
            );
            assert!(error);
            assert_eq!(result["recht"], "bearbeiten");
        }
        assert_eq!(motor.rufzahl("PUT"), 0);
    }

    #[test]
    fn verschiedene_felder_gehen_zusammen_dasselbe_feld_braucht_entscheidung() {
        let base = json!({"tracks":[{"id":"lead","gain":0,"pan":0}],"editRevision":1});
        let local = json!({"tracks":[{"id":"lead","gain":-3,"pan":0}],"editRevision":2});
        let remote = json!({"tracks":[{"id":"lead","gain":0,"pan":1}],"editRevision":8});
        let mut conflicts = Vec::new();
        let merged = merge(
            Some(&base),
            Some(&local),
            Some(&remote),
            "",
            &Value::Null,
            &mut conflicts,
        )
        .unwrap();
        assert!(conflicts.is_empty());
        assert_eq!(merged["tracks"][0], json!({"id":"lead","gain":-3,"pan":1}));
        assert_eq!(merged["editRevision"], 8);
        let remote = json!({"tracks":[{"id":"lead","gain":-6,"pan":1}]});
        conflicts.clear();
        merge(
            Some(&base),
            Some(&local),
            Some(&remote),
            "",
            &Value::Null,
            &mut conflicts,
        );
        assert_eq!(conflicts[0]["pfad"], "/tracks/@lead/gain");
        let chosen = merge(
            Some(&base),
            Some(&local),
            Some(&remote),
            "",
            &json!({"/tracks/@lead/gain":"eigen"}),
            &mut Vec::new(),
        )
        .unwrap();
        assert_eq!(chosen["tracks"][0]["gain"], -3);
        assert_eq!(chosen["tracks"][0]["pan"], 1);
    }

    /// Eine bloße Umordnung der Spurliste ist kein Konflikt: Die eigene Seite ändert Spur
    /// A, die externe ordnet um und ändert Spur B — beide Änderungen bleiben, die externe
    /// Folge auch.
    #[test]
    fn umordnen_der_spurliste_ist_kein_konflikt_beide_aenderungen_bleiben() {
        let base = json!({"tracks":[{"id":"a","channel":{"pan":0,"gainDb":-3}},
            {"id":"b","channel":{"pan":0,"gainDb":-3}}],"editRevision":1});
        let mut local = base.clone();
        local["tracks"][0]["channel"]["pan"] = json!(0.5);
        let remote = json!({"tracks":[{"id":"b","channel":{"pan":0,"gainDb":-9}},
            {"id":"a","channel":{"pan":0,"gainDb":-3}}],"editRevision":7});
        let mut conflicts = Vec::new();
        let merged = merge(
            Some(&base),
            Some(&local),
            Some(&remote),
            "",
            &Value::Null,
            &mut conflicts,
        )
        .unwrap();
        assert!(conflicts.is_empty(), "{conflicts:?}");
        assert_eq!(
            merged["tracks"],
            json!([{"id":"b","channel":{"pan":0,"gainDb":-9}},
                {"id":"a","channel":{"pan":0.5,"gainDb":-3}}])
        );
        assert_eq!(merged["editRevision"], 7);
        // Kontrolle 1: Dasselbe Feld auf beiden Seiten bleibt ein Konflikt — auch umgeordnet.
        let mut beide = remote.clone();
        beide["tracks"][1]["channel"]["pan"] = json!(-0.5);
        conflicts.clear();
        merge(
            Some(&base),
            Some(&local),
            Some(&beide),
            "",
            &Value::Null,
            &mut conflicts,
        );
        assert_eq!(conflicts[0]["pfad"], "/tracks/@a/channel/pan");
        // Kontrolle 2: Eine fachlich geordnete Liste (die Effektkette) bleibt konservativ.
        let base = json!({"tracks":[{"id":"a","channel":{"effects":[{"id":"e1"},{"id":"e2"}]}}]});
        let mut local = base.clone();
        local["tracks"][0]["channel"]["effects"] = json!([{"id":"e2"},{"id":"e1"}]);
        let mut remote = base.clone();
        remote["tracks"][0]["channel"]["effects"][0]["mix"] = json!(0.5);
        conflicts.clear();
        merge(
            Some(&base),
            Some(&local),
            Some(&remote),
            "",
            &Value::Null,
            &mut conflicts,
        );
        assert_eq!(conflicts[0]["pfad"], "/tracks/@a/channel/effects");
    }

    #[test]
    fn vierzig_haupttoene_verschieben_kopiert_klang_und_bewahrt_kurze_figuren() {
        let notes: Vec<_> = (0..80).map(|i| json!({"id":format!("n{i}"),"trackId":"lead","pitch":72,"velocity":90,
            "start":{"tick":i*960,"subTick":17},"duration":{"tick":if i<40 {1920} else {120},"subTick":5}})).collect();
        let pause = json!([{"trackIds":["lead"],"from":{"tick":0},"to":{"tick":3840}}]);
        let project = json!({"globalSequencer":{"id":"seq","trackIds":["lead"],"state":{"patternIds":["p","q"],
                "chain":[{"patternId":"p","repeats":1,"pauses":pause},{"patternId":"q","repeats":1,"pauses":pause}]}},
            "tracks":[{"id":"lead","name":"Lead","content":{"kind":"instrument","instrument":{"name":"pad","parameters":{"cutoff":0.4},"sampleSourceId":"sample"}},"channel":{"gainDb":-3,"effects":[{"id":"fx","mix":0.2}]}}],
            "patterns":[{"id":"p","notes":notes}],"routes":[{"id":"route","from":{"kind":"track","id":"lead"},"to":{"kind":"globalSequencer","id":"seq"}}],
            "arrangements":[{"trackIds":["lead"]}],"extensions":{"seqRoles":{"lead":"Haupttoene"}}});
        let args = json!({"muster":"p","filter":{"rolle":"Haupttoene","laengeVon":{"tick":1920,"subTick":0},"tonVon":72,"anschlagBis":90}});
        let selected = selection(&project, &args, None).unwrap();
        assert_eq!(selected.len(), 40);
        let (out, tracks) = split(&project, &args, None, &selected).unwrap();
        assert_eq!(tracks.len(), 1);
        assert_eq!(out["tracks"][1]["content"], project["tracks"][0]["content"]);
        assert_ne!(out["tracks"][1]["channel"]["effects"][0]["id"], "fx");
        assert_eq!(
            out["patterns"][0]["notes"][40],
            project["patterns"][0]["notes"][40]
        );
        assert_eq!(out["patterns"][0]["notes"][0]["trackId"], tracks[0]);
        assert_eq!(out["routes"][1]["from"]["id"], tracks[0]);
        let chain = &out["globalSequencer"]["state"]["chain"];
        assert_eq!(
            chain[0]["pauses"][0]["trackIds"],
            json!(["lead", tracks[0]]),
            "die Kopie schweigt, wo die Quelle schweigt"
        );
        assert_eq!(chain[1]["pauses"][0]["trackIds"], json!(["lead"]));
        assert!(
            selection(
                &project,
                &json!({"muster":"p","filter":{"unbekannt":1}}),
                None
            )
            .is_err()
        );
    }
}
