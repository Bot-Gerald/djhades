//! Der belegte Analyseursprung bleibt beim Wechsel von Sicht zu Dokument erhalten.
use super::*;

pub(super) fn anlegen(
    project: &mut Project,
    location: &str,
    raw: &Value,
) -> Result<SourceOrigin, String> {
    let Some(h) = raw.get("analyseHerkunft").filter(|v| !v.is_null()) else {
        return Ok(SourceOrigin::Imported);
    };
    let operation = h.get("operation").and_then(Value::as_str).unwrap_or("");
    let original = h.get("originalPfad").and_then(Value::as_str).unwrap_or("");
    let fassung = h
        .get("quellenFassung")
        .and_then(Value::as_str)
        .unwrap_or("");
    if h.get("v").and_then(Value::as_u64) != Some(1)
        || !matches!(operation, "spektrumDaempfung" | "stems" | "stimme")
        || original.is_empty()
        || original
            .replace(char::from(92), "/")
            .eq_ignore_ascii_case(&location.replace(char::from(92), "/"))
        || fassung.is_empty()
        || fassung.len() > 1024
        || !fassung.bytes().all(|b| b.is_ascii_graphic())
        || fassung.split(':').count() < 3
    {
        return Err("Analyseherkunft ist unvollstaendig oder zyklisch".into());
    }
    let original_id = source(project, original, &Value::Null)?;
    Ok(SourceOrigin::Derived {
        source_ids: vec![original_id],
        operation: operation.into(),
        parameters: Parameters::from([("analyseHerkunft".into(), h.clone())]),
        provider: None,
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spektrum_und_stems_behalten_die_gehaltene_generation_ueber_sichern_und_neuoeffnen() {
        for operation in ["spektrumDaempfung", "stems", "stimme"] {
            let h = json!({"v":1,"operation":operation,"originalPfad":"C:/original.wav","quellenFassung":"gehalten:2:abc"});
            let sicht = json!({"v":2,"tempo":120,"spuren":[{}],"clips":[
                {"id":"a","pfad":"C:/ergebnis.wav","spur":0,"startTakt":0,"laengeTakte":1,"analyseHerkunft":h}
            ]});
            let mut p = migrate(&sicht, "analyseherkunft").unwrap();
            let vorher = p.sources.clone();
            let export = export_cut_v2(&p).unwrap();
            assert_eq!(export["clips"][0]["analyseHerkunft"], h);
            merge_cut_v2(&mut p, &export, "analyseherkunft").unwrap();
            assert_eq!(p.sources, vorher);
            let geladen = decode(&serde_json::to_string(&p).unwrap(), "analyseherkunft").unwrap();
            assert_eq!(geladen.sources, vorher);
            assert_eq!(geladen.sources.len(), 2);
            // Ein Relink der Originalquelle aendert nicht den historischen Beleg.
            p.sources
                .iter_mut()
                .find(|q| matches!(q.origin, SourceOrigin::Imported))
                .unwrap()
                .location = "C:/verschoben.wav".into();
            let vor_relink_sichern = p.sources.clone();
            let export = export_cut_v2(&p).unwrap();
            merge_cut_v2(&mut p, &export, "analyseherkunft").unwrap();
            assert_eq!(p.sources, vor_relink_sichern);
        }
    }

    #[test]
    fn falsche_und_widerspruechliche_herkunft_wird_nicht_still_angenommen() {
        let mut p = Project::with_id(ObjectId("p".into()), "Probe".into());
        let mut h = json!({"analyseHerkunft":{"v":1,"operation":"stems","originalPfad":"C:/a.wav","quellenFassung":"gehalten:2:abc"}});
        assert!(source(&mut p, "C:/a.wav", &h).is_err());
        source(&mut p, "C:/b.wav", &h).unwrap();
        h["analyseHerkunft"]["quellenFassung"] = json!("gehalten:2:neu");
        assert!(source(&mut p, "C:/b.wav", &h).is_err());
        h["analyseHerkunft"]["operation"] = json!("unbekannt");
        assert!(source(&mut p, "C:/c.wav", &h).is_err());
    }
}
