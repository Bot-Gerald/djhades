//! Datenschutz beim Mitnehmen und neue Identitäten beim Import.
use super::super::{ClipContent, ObjectId, Project, SourceOrigin, TrackContent, seq_freeze};
use serde_json::Value;
use std::collections::BTreeMap;

fn dateiname(text: &str) -> String {
    text.trim_end_matches(['/', '\\'])
        .rsplit(['/', '\\'])
        .next()
        .filter(|s| !s.is_empty() && *s != "..")
        .unwrap_or("entfernter-pfad")
        .to_string()
}

fn benutzerpfad(text: &str) -> bool {
    text.starts_with(['/', '\\'])
        || text.starts_with("../")
        || text.starts_with("..\\")
        || text.contains("/Users/")
        || text.contains("/home/")
        || text.as_bytes().windows(3).enumerate().any(|(i, s)| {
            (i == 0 || !text.as_bytes()[i - 1].is_ascii_alphanumeric())
                && s[0].is_ascii_alphabetic()
                && s[1] == b':'
                && matches!(s[2], b'/' | b'\\')
        })
}

fn bereinige_wert(wert: &mut Value, orte: &BTreeMap<String, String>) -> Result<(), String> {
    match wert {
        Value::String(text) => {
            if let Some(neu) = orte.get(text) {
                *text = neu.clone();
            } else if benutzerpfad(text) {
                *text = dateiname(text);
            }
        }
        Value::Array(werte) => {
            for wert in werte {
                bereinige_wert(wert, orte)?;
            }
        }
        Value::Object(werte) => {
            // Auch unbekannte Erweiterungen und Legacy-Spiegel können Pfade als Schlüssel tragen.
            let vorher = std::mem::take(werte);
            for (key, mut wert) in vorher {
                let mut key = Value::String(key);
                bereinige_wert(&mut key, orte)?;
                bereinige_wert(&mut wert, orte)?;
                if let Value::String(key) = key
                    && werte.insert(key, wert).is_some()
                {
                    return Err("Paket enthält nach Pfadbereinigung mehrdeutige Metadaten".into());
                }
            }
        }
        _ => {}
    }
    Ok(())
}

pub(super) fn bereinigen(mut portable: Project, original: &Project) -> Result<Project, String> {
    let mut orte = BTreeMap::new();
    for (quelle, ziel) in original.sources.iter().zip(&mut portable.sources) {
        for alt in std::iter::once(&quelle.location).chain(&quelle.previous_locations) {
            if !alt.is_empty() {
                orte.entry(alt.clone())
                    .or_insert_with(|| ziel.location.clone());
                orte.entry(alt.replace('\\', "/"))
                    .or_insert_with(|| ziel.location.clone());
            }
        }
        ziel.previous_locations.clear();
    }
    let mut wert = serde_json::to_value(portable).map_err(|e| e.to_string())?;
    bereinige_wert(&mut wert, &orte)?;
    let portable: Project = serde_json::from_value(wert).map_err(|e| e.to_string())?;
    portable.validate()?;
    Ok(portable)
}

pub(super) fn importieren(mut project: Project, project_hash: &str) -> Result<Project, String> {
    let mut zufall = [0u8; 16];
    crate::zufall::fuelle(&mut zufall)
        .map_err(|e| format!("Neue Paketkennung nicht erzeugbar: {e}"))?;
    let prefix = format!("paket-{:032x}", u128::from_le_bytes(zufall));
    let original_id = project.id.clone();
    let ids: BTreeMap<_, _> = project
        .sources
        .iter()
        .enumerate()
        .map(|(i, source)| (source.id.clone(), ObjectId(format!("{prefix}-quelle-{i}"))))
        .collect();
    let umstellen = |id: &mut ObjectId| {
        if let Some(neu) = ids.get(id) {
            *id = neu.clone();
        }
    };
    for source in &mut project.sources {
        umstellen(&mut source.id);
        if let SourceOrigin::Derived { source_ids, .. } = &mut source.origin {
            for id in source_ids {
                umstellen(id);
            }
        }
        seq_freeze::record_umziehen(source, &ids)?;
    }
    for deck in &mut project.decks {
        if let Some(id) = &mut deck.source_id {
            umstellen(id);
        }
    }
    for track in &mut project.tracks {
        if let TrackContent::Instrument { instrument } = &mut track.content
            && let Some(id) = &mut instrument.sample_source_id
        {
            umstellen(id);
        }
    }
    for clip in &mut project.clips {
        if let ClipContent::Audio { source_id, .. } = &mut clip.content {
            umstellen(source_id);
        }
        for processing in &mut clip.processing {
            if let Some(id) = &mut processing.result_source_id {
                umstellen(id);
            }
        }
    }
    for analysis in &mut project.analyses {
        for id in &mut analysis.source_ids {
            umstellen(id);
        }
        for id in &mut analysis.result_source_ids {
            umstellen(id);
        }
    }
    project.id = ObjectId(prefix);
    project.extensions.insert(
        "packageOrigin".into(),
        serde_json::json!({
            "projectId": original_id,
            "projectHash": project_hash,
            "sources": ids.iter().map(|(alt, neu)| serde_json::json!({
                "sourceId": alt, "importedSourceId": neu
            })).collect::<Vec<_>>()
        }),
    );
    project.validate()?;
    Ok(project)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn relative_adressen_klangnamen_und_lizenzlinks_bleiben_erhalten() {
        let mut wert = serde_json::json!({
            "name":"Mein Set", "location":"media/00000.wav",
            "licenseUrl":"https://example.invalid/license", "relative":"samples/ton.wav",
            "absolut":"C:/Users/Privat/ton.wav", "unc":r"\\server\Privat\ton.wav"
        });
        bereinige_wert(&mut wert, &BTreeMap::new()).unwrap();
        assert_eq!(wert["name"], "Mein Set");
        assert_eq!(wert["location"], "media/00000.wav");
        assert_eq!(wert["relative"], "samples/ton.wav");
        assert_eq!(wert["licenseUrl"], "https://example.invalid/license");
        assert_eq!(wert["absolut"], "ton.wav");
        assert_eq!(wert["unc"], "ton.wav");
    }

    #[test]
    fn kollidierende_metadatenschluessel_werden_nicht_still_ueberschrieben() {
        let mut wert = serde_json::json!({"C:/Users/A/ton.wav":1,"C:/Users/B/ton.wav":2});
        assert!(bereinige_wert(&mut wert, &BTreeMap::new()).is_err());
    }
}
