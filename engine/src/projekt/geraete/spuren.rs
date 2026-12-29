//! Eine einzelne Spur des globalen Sequenzers umbenennen oder herausnehmen: die Taten `seqSpurUmbenennen` und
//! `seqSpurEntfernen`.
//!
//! Gerätespuren gehören ihrem Gerät und gehen mit ihm; hier wird eine solche Spur mit einem Satz abgewiesen.

use super::*;

pub(super) const UMBENENNEN: &str = "seqSpurUmbenennen";
pub(super) const ENTFERNEN: &str = "seqSpurEntfernen";

/// Die Spur der Tat: Sie steht im globalen Sequenzer und gehört zu keinem Gerät.
fn eigene_spur(p: &Project, wunsch: &Value, tat: &str) -> Result<ObjectId, Absage> {
    let id = ObjectId(text(wunsch, "spur", tat)?.to_string());
    let im_sequenzer = p
        .global_sequencer
        .as_ref()
        .is_some_and(|g| g.track_ids.contains(&id));
    let Some(spur) = p.tracks.iter().find(|t| t.id == id && im_sequenzer) else {
        return Err(Absage::Nicht(
            "Diese Spur gibt es im Studio nicht mehr.".into(),
        ));
    };
    let geraet = lesen(p).map_err(Absage::Nicht)?.and_then(|b| {
        b.liste
            .into_iter()
            .find(|g| g.rollen.iter().any(|r| r.spur == id))
    });
    match geraet {
        Some(g) => Err(Absage::Nicht(format!(
            "Die Spur {} gehört zu {}. Das Gerät geht als Ganzes, über sein Menü.",
            spur.name, g.name
        ))),
        None => Ok(id),
    }
}

pub(super) fn umbenennen(p: &mut Project, wunsch: &Value) -> Result<Ergebnis, Absage> {
    let id = eigene_spur(p, wunsch, UMBENENNEN)?;
    let name = name_pruefen(text(wunsch, "name", UMBENENNEN)?, "Spurname")?;
    let spur = p
        .tracks
        .iter_mut()
        .find(|t| t.id == id)
        .ok_or_else(|| Absage::Nicht("Diese Spur gibt es im Studio nicht mehr.".into()))?;
    let alt = std::mem::replace(&mut spur.name, name.clone());
    Ok(Ergebnis {
        satz: format!("Spur umbenannt: {alt} → {name}"),
        felder: Map::new(),
    })
}

pub(super) fn entfernen(p: &mut Project, wunsch: &Value) -> Result<Ergebnis, Absage> {
    let id = eigene_spur(p, wunsch, ENTFERNEN)?;
    if p.global_sequencer
        .as_ref()
        .is_some_and(|g| g.track_ids.len() < 2)
    {
        return Err(Absage::Nicht(
            "Eine Spur bleibt immer stehen: Sie ist die letzte im Studio.".into(),
        ));
    }
    let name = p
        .tracks
        .iter()
        .find(|t| t.id == id)
        .map_or_else(String::new, |t| t.name.clone());
    let noten: usize = p
        .patterns
        .iter()
        .map(|m| m.notes.iter().filter(|n| n.track_id == id).count())
        .sum();
    let fahrten = spuren_entfernen(p, std::slice::from_ref(&id))?;
    let mut felder = Map::new();
    felder.insert("spur".into(), json!(id));
    felder.insert("noten".into(), json!(noten));
    felder.insert("fahrten".into(), json!(fahrten));
    Ok(Ergebnis {
        satz: format!("Spur {name} entfernt{}", mit_anhang(noten, fahrten)),
        felder,
    })
}

/// Ohne beides nichts.
fn mit_anhang(noten: usize, fahrten: usize) -> String {
    let wort = |n: usize, eins: &str, viele: &str| match n {
        0 => None,
        1 => Some(format!("1 {eins}")),
        n => Some(format!("{n} {viele}")),
    };
    let teile: Vec<String> = [
        wort(noten, "Note", "Noten"),
        wort(fahrten, "Fahrt", "Fahrten"),
    ]
    .into_iter()
    .flatten()
    .collect();
    if teile.is_empty() {
        String::new()
    } else {
        format!(" ({})", teile.join(", "))
    }
}
