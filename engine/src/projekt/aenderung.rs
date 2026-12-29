//! Der Unterschied zweier Projektstände, klein genug für eine Quittung.
//!
//! Die Engine hat beide Stände in der Hand; sie nennt der Oberfläche nur, was sich unterscheidet.
//!
//! Die Form ist ein Baum aus vier Arten von Knoten, für Rust und JavaScript dieselbe: ein neuer Wert,
//! ein entfernter Schlüssel, ein Objekt mit seinen geänderten Schlüsseln, eine Liste aus Einträgen mit
//! Kennung.

use super::{
    Analysis, Arrangement, AutomationLane, Clip, Note, ObjectId, Pattern, Project, ProjectDeck,
    Route, Source, Track,
};
use serde::Serialize;
use serde_json::Value;
use std::collections::{HashMap, HashSet};

fn text<T: Serialize + ?Sized>(wert: &T) -> Result<String, String> {
    serde_json::to_string(wert).map_err(|e| format!("Änderung nicht darstellbar: {e}"))
}

const FEHLT: &str = "{\"fehlt\":true}";

fn wert<T: Serialize + ?Sized>(neu: &T) -> Result<String, String> {
    Ok(format!("{{\"wert\":{}}}", text(neu)?))
}

/// Sammelt die Knoten eines Objekts.
#[derive(Default)]
struct Felder(Vec<String>);

impl Felder {
    fn knoten(&mut self, name: &str, knoten: Option<String>) -> Result<(), String> {
        if let Some(knoten) = knoten {
            self.0.push(format!("{}:{knoten}", text(name)?));
        }
        Ok(())
    }

    fn ganz<T: Serialize + PartialEq>(
        &mut self,
        name: &str,
        alt: &T,
        neu: &T,
    ) -> Result<(), String> {
        if alt == neu {
            return Ok(());
        }
        let knoten = wert(neu)?;
        self.knoten(name, Some(knoten))
    }

    /// Ein Feld, das im Dokument fehlen darf: Geht es weg, ist der Schlüssel fort und nicht `null`.
    fn wahlfrei<T: Serialize + PartialEq>(
        &mut self,
        name: &str,
        alt: &Option<T>,
        neu: &Option<T>,
    ) -> Result<(), String> {
        match neu {
            None if alt.is_some() => self.knoten(name, Some(FEHLT.into())),
            _ => self.ganz(name, alt, neu),
        }
    }

    fn liste<T: Eintrag>(&mut self, name: &str, alt: &[T], neu: &[T]) -> Result<(), String> {
        let knoten = liste(alt, neu)?;
        self.knoten(name, knoten)
    }

    fn objekt(self) -> String {
        format!("{{{}}}", self.0.join(","))
    }
}

/// Ein Objekt des Dokuments, das in einer Liste steht und an seiner Kennung erkannt wird.
trait Eintrag: Serialize + PartialEq {
    fn kennung(&self) -> &str;

    /// Der Knoten für diesen Eintrag, wenn er sich geändert hat. Vorgabe: der ganze Eintrag.
    fn unterschied(&self, neu: &Self) -> Result<String, String> {
        let _ = self;
        wert(neu)
    }
}

macro_rules! ganzer_eintrag {
    ($($typ:ty),* $(,)?) => {$(
        impl Eintrag for $typ {
            fn kennung(&self) -> &str {
                &self.id.0
            }
        }
    )*};
}
ganzer_eintrag!(
    Analysis,
    Arrangement,
    AutomationLane,
    Clip,
    Note,
    ProjectDeck,
    Route,
    Source,
    Track
);

impl Eintrag for Pattern {
    fn kennung(&self) -> &str {
        &self.id.0
    }

    /// Ein Muster trägt Tausende Noten; eine zurückgenommene ist eine.
    fn unterschied(&self, neu: &Self) -> Result<String, String> {
        let Pattern {
            id: _,
            name,
            owner_id,
            length,
            notes,
            groove,
            automation_ids,
            tempo_bpm,
        } = self;
        let mut f = Felder::default();
        f.ganz("name", name, &neu.name)?;
        f.ganz("ownerId", owner_id, &neu.owner_id)?;
        f.ganz("length", length, &neu.length)?;
        f.liste("notes", notes, &neu.notes)?;
        f.ganz("groove", groove, &neu.groove)?;
        f.ganz("automationIds", automation_ids, &neu.automation_ids)?;
        f.wahlfrei("tempoBpm", tempo_bpm, &neu.tempo_bpm)?;
        Ok(format!("{{\"felder\":{}}}", f.objekt()))
    }
}

/// Setzt den Listenknoten aus seinen fertigen Teilen zusammen; leere Teile fehlen.
fn listenknoten(
    weg: &[&str],
    aendern: Vec<(&str, String)>,
    neu: Vec<(usize, String)>,
    folge: Option<Vec<&str>>,
    anzahl: usize,
) -> Result<String, String> {
    let mut teile = Vec::new();
    if !weg.is_empty() {
        teile.push(format!("\"weg\":{}", text(weg)?));
    }
    if !aendern.is_empty() {
        let mut f = Felder::default();
        for (id, knoten) in aendern {
            f.knoten(id, Some(knoten))?;
        }
        teile.push(format!("\"aendern\":{}", f.objekt()));
    }
    if !neu.is_empty() {
        let eintraege: Vec<String> = neu
            .into_iter()
            .map(|(an, eintrag)| format!("[{an},{eintrag}]"))
            .collect();
        teile.push(format!("\"neu\":[{}]", eintraege.join(",")));
    }
    if let Some(folge) = folge {
        teile.push(format!("\"folge\":{}", text(&folge)?));
    }
    teile.push(format!("\"anzahl\":{anzahl}"));
    Ok(format!("{{\"liste\":{{{}}}}}", teile.join(",")))
}

/// Die Reihenfolge, die Entfernen und Einsetzen von selbst ergeben, gegen die gewünschte: `None`, wenn sie stimmt.
fn folge_noetig<'a>(alt: &[&'a str], neu: &[&'a str]) -> Option<Vec<&'a str>> {
    let in_alt: HashSet<&str> = alt.iter().copied().collect();
    let in_neu: HashSet<&str> = neu.iter().copied().collect();
    let geblieben = alt.iter().filter(|id| in_neu.contains(*id));
    let stehen = neu.iter().filter(|id| in_alt.contains(*id));
    (!geblieben.eq(stehen)).then(|| neu.to_vec())
}

/// Ob jede Kennung einmal vorkommt. Sonst beschreibt „der Eintrag mit dieser Kennung“ nichts Eindeutiges.
fn eindeutig(ids: &[&str]) -> bool {
    ids.iter().collect::<HashSet<_>>().len() == ids.len()
}

fn liste<T: Eintrag>(alt: &[T], neu: &[T]) -> Result<Option<String>, String> {
    if alt == neu {
        return Ok(None);
    }
    let ids_alt: Vec<&str> = alt.iter().map(Eintrag::kennung).collect();
    let ids_neu: Vec<&str> = neu.iter().map(Eintrag::kennung).collect();
    if !eindeutig(&ids_alt) || !eindeutig(&ids_neu) {
        return wert(neu).map(Some);
    }
    let vorher: HashMap<&str, &T> = ids_alt.iter().copied().zip(alt).collect();
    let bleibt: HashSet<&str> = ids_neu.iter().copied().collect();
    let mut aendern = Vec::new();
    let mut dazu = Vec::new();
    for (an, eintrag) in neu.iter().enumerate() {
        match vorher.get(eintrag.kennung()) {
            None => dazu.push((an, text(eintrag)?)),
            Some(davor) if *davor == eintrag => {}
            Some(davor) => aendern.push((eintrag.kennung(), davor.unterschied(eintrag)?)),
        }
    }
    let weg: Vec<&str> = ids_alt
        .iter()
        .copied()
        .filter(|id| !bleibt.contains(id))
        .collect();
    let folge = folge_noetig(&ids_alt, &ids_neu);
    listenknoten(&weg, aendern, dazu, folge, neu.len()).map(Some)
}

/// Dieselbe Rechnung auf JSON-Werten — für die Erweiterungen, die das Modell als JSON hält. `None`: gleich.
fn wertknoten(alt: &Value, neu: &Value) -> Result<Option<String>, String> {
    if alt == neu {
        return Ok(None);
    }
    match (alt, neu) {
        (Value::Object(a), Value::Object(b)) => {
            let mut f = Felder::default();
            for (k, v) in b {
                let knoten = match a.get(k) {
                    None => Some(wert(v)?),
                    Some(davor) => wertknoten(davor, v)?,
                };
                f.knoten(k, knoten)?;
            }
            for k in a.keys().filter(|k| !b.contains_key(*k)) {
                f.knoten(k, Some(FEHLT.into()))?;
            }
            Ok(Some(format!("{{\"felder\":{}}}", f.objekt())))
        }
        (Value::Array(a), Value::Array(b)) => {
            fn ids(liste: &[Value]) -> Option<Vec<&str>> {
                let ids: Vec<&str> = liste
                    .iter()
                    .map(|e| e.as_object()?.get("id")?.as_str())
                    .collect::<Option<_>>()?;
                eindeutig(&ids).then_some(ids)
            }
            let (Some(ids_alt), Some(ids_neu)) = (ids(a), ids(b)) else {
                return wert(neu).map(Some);
            };
            let vorher: HashMap<&str, &Value> = ids_alt.iter().copied().zip(a).collect();
            let bleibt: HashSet<&str> = ids_neu.iter().copied().collect();
            let mut aendern = Vec::new();
            let mut dazu = Vec::new();
            for (an, (id, eintrag)) in ids_neu.iter().zip(b).enumerate() {
                match vorher.get(id) {
                    None => dazu.push((an, text(eintrag)?)),
                    Some(davor) => {
                        if let Some(knoten) = wertknoten(davor, eintrag)? {
                            aendern.push((*id, knoten));
                        }
                    }
                }
            }
            let weg: Vec<&str> = ids_alt
                .iter()
                .copied()
                .filter(|id| !bleibt.contains(id))
                .collect();
            let folge = folge_noetig(&ids_alt, &ids_neu);
            listenknoten(&weg, aendern, dazu, folge, b.len()).map(Some)
        }
        _ => wert(neu).map(Some),
    }
}

/// Die geänderten Oberfelder von `alt` nach `neu`, als JSON-Objekt aus Knoten.
fn felder(alt: &Project, neu: &Project) -> Result<String, String> {
    let Project {
        schema,
        schema_version,
        id,
        name,
        edit_revision,
        ppq,
        tempo,
        meters,
        decks,
        global_sequencer,
        sources,
        tracks,
        patterns,
        clips,
        arrangements,
        root_arrangement_id,
        routes,
        automation,
        mixer,
        sync,
        master,
        device_preferences,
        analyses,
        legacy,
        extensions,
    } = alt;
    let mut f = Felder::default();
    f.ganz("schema", schema, &neu.schema)?;
    // Die Version, die in der Datei steht: Das Schreiben gleicht sie an den Inhalt an.
    f.ganz(
        "schemaVersion",
        schema_version,
        &neu.noetige_schema_version(),
    )?;
    f.ganz("id", id, &neu.id)?;
    f.ganz("name", name, &neu.name)?;
    f.ganz("editRevision", edit_revision, &neu.edit_revision)?;
    f.ganz("ppq", ppq, &neu.ppq)?;
    f.ganz("tempo", tempo, &neu.tempo)?;
    f.ganz("meters", meters, &neu.meters)?;
    f.liste("decks", decks, &neu.decks)?;
    f.ganz("globalSequencer", global_sequencer, &neu.global_sequencer)?;
    f.liste("sources", sources, &neu.sources)?;
    f.liste("tracks", tracks, &neu.tracks)?;
    f.liste("patterns", patterns, &neu.patterns)?;
    f.liste("clips", clips, &neu.clips)?;
    f.liste("arrangements", arrangements, &neu.arrangements)?;
    f.ganz::<ObjectId>(
        "rootArrangementId",
        root_arrangement_id,
        &neu.root_arrangement_id,
    )?;
    f.liste("routes", routes, &neu.routes)?;
    f.liste("automation", automation, &neu.automation)?;
    f.ganz("mixer", mixer, &neu.mixer)?;
    f.ganz("sync", sync, &neu.sync)?;
    f.ganz("master", master, &neu.master)?;
    f.ganz(
        "devicePreferences",
        device_preferences,
        &neu.device_preferences,
    )?;
    f.liste("analyses", analyses, &neu.analyses)?;
    f.ganz("legacy", legacy, &neu.legacy)?;
    if *extensions != neu.extensions {
        let mut e = Felder::default();
        for (k, v) in &neu.extensions {
            let knoten = match extensions.get(k) {
                None => Some(wert(v)?),
                Some(davor) => wertknoten(davor, v)?,
            };
            e.knoten(k, knoten)?;
        }
        for k in extensions
            .keys()
            .filter(|k| !neu.extensions.contains_key(*k))
        {
            e.knoten(k, Some(FEHLT.into()))?;
        }
        f.knoten("extensions", Some(format!("{{\"felder\":{}}}", e.objekt())))?;
    }
    Ok(f.objekt())
}

/// Die Änderung von `alt` nach `neu` als fertiger JSON-Text: `{vorher, nachher, felder}` mit den Revisionen, zwischen
/// denen sie gilt. Wer genau auf `vorher` steht und sie anwendet, hält danach den Stand `nachher`.
pub(crate) fn als_json(
    alt: &Project,
    neu: &Project,
    vorher: &str,
    nachher: &str,
) -> Result<String, String> {
    Ok(format!(
        "{{\"vorher\":{},\"nachher\":{},\"felder\":{}}}",
        text(vorher)?,
        text(nachher)?,
        felder(alt, neu)?
    ))
}

#[cfg(test)]
pub(crate) mod tests;
