//! Nichtpersistente Projektion genau eines gespeicherten Projektstands. Nur Projekt-I/O.
use super::*;
use crate::projekt::{ClipContent, PitchMode, SourceOrigin, TrackContent};
use crate::ressourcen::dateifassung::Dateifassung;
use crate::ressourcen::renderherkunft::{PARAMETER, Renderfassung, Renderherkunft};
use std::collections::{BTreeMap, HashMap, HashSet};

fn ursprung(q: &crate::projekt::Source) -> Option<(&str, &crate::projekt::Parameters)> {
    match &q.origin {
        SourceOrigin::Derived {
            operation,
            parameters,
            ..
        } => Some((operation, parameters)),
        SourceOrigin::Generated {
            operation,
            parameters,
        } if operation == "freeze" => Some((operation, parameters)),
        _ => None,
    }
}
pub(super) fn regenerations_parameter(
    p: &Project,
    id: &ObjectId,
) -> Result<(ObjectId, f64, PitchMode), String> {
    let q = p
        .sources
        .iter()
        .find(|q| &q.id == id)
        .ok_or("Pitchquelle fehlt")?;
    let SourceOrigin::Derived {
        source_ids,
        operation,
        parameters,
        ..
    } = &q.origin
    else {
        return Err("Diese Quelle ist keine gerenderte Tonhoehe".into());
    };
    if operation != "tonhoehe" || source_ids.len() != 1 {
        return Err("Eindeutiger Pitchursprung fehlt".into());
    }
    let n = parameters
        .get("halbtoene")
        .and_then(serde_json::Value::as_f64)
        .ok_or("Gespeicherte Halbtoene fehlen")?;
    if !n.is_finite() || n == 0.0 || crate::projekt::pegel::halbtoene_sauber(n) != n {
        return Err("Gespeicherte Halbtoene sind ungueltig".into());
    }
    let modus = match parameters.get("modus").and_then(serde_json::Value::as_str) {
        Some("geschwindigkeit") => PitchMode::Speed,
        Some("dauer") => PitchMode::PreserveDuration,
        _ => return Err("Gespeicherter Pitchmodus fehlt".into()),
    };
    if !p.sources.iter().any(|s| s.id == source_ids[0]) {
        return Err("Ursprungsquelle fehlt".into());
    }
    Ok((source_ids[0].clone(), n, modus))
}

type Quellenbeobachter<'a> = dyn FnMut(&crate::projekt::Source, &mut dyn FnMut() -> bool) -> Result<Dateifassung, String>
    + 'a;

enum Erwartung {
    Render(Renderfassung),
    Analyse(String),
}

fn belege(
    q: &crate::projekt::Source,
    parameter: &crate::projekt::Parameters,
) -> Option<Vec<(Option<ObjectId>, Erwartung)>> {
    if let Some(h) = parameter
        .get(PARAMETER)
        .and_then(|v| serde_json::from_value::<Renderherkunft>(v.clone()).ok())
        .filter(|h| h.pruefen().is_ok())
    {
        return Some(
            h.quellen
                .into_iter()
                .map(|r| (r.source_id.map(ObjectId), Erwartung::Render(r.fassung)))
                .collect(),
        );
    }
    let SourceOrigin::Derived {
        source_ids,
        operation,
        ..
    } = &q.origin
    else {
        return None;
    };
    let h = parameter.get("analyseHerkunft")?;
    let fassung = h.get("quellenFassung")?.as_str()?;
    if source_ids.len() != 1
        || !matches!(operation.as_str(), "spektrumDaempfung" | "stems" | "stimme")
        || h.get("v")?.as_u64()? != 1
        || h.get("operation")?.as_str()? != operation
        || fassung.is_empty()
        || fassung.len() > 1024
        || !fassung.bytes().all(|b| b.is_ascii_graphic())
        || fassung.split(':').count() < 3
    {
        return None;
    }
    Some(vec![(
        Some(source_ids[0].clone()),
        Erwartung::Analyse(fassung.into()),
    )])
}

/// Keine aktuelle Fassung wird in den Renderbeleg zurueckgeschrieben.
fn zustaende(
    p: &Project,
    verwendet: &[ObjectId],
    beobachten: &mut Quellenbeobachter<'_>,
    abbruch: &mut dyn FnMut() -> bool,
) -> Result<HashMap<ObjectId, &'static str>, String> {
    let ids = p
        .sources
        .iter()
        .enumerate()
        .map(|(i, q)| (q.id.clone(), i))
        .collect::<HashMap<_, _>>();
    let mut status = HashMap::new();
    let mut aktuell = HashMap::new();
    let mut aktiv = HashSet::new();
    for start in verwendet.iter().filter_map(|id| ids.get(id)) {
        let mut offen = vec![(*start, false)];
        while let Some((i, ende)) = offen.pop() {
            if abbruch() {
                return Err("Herkunftpruefung abgebrochen".into());
            }
            let q = &p.sources[i];
            if status.contains_key(&q.id) {
                continue;
            }
            let Some((_, parameter)) = ursprung(q) else {
                status.insert(q.id.clone(), "gueltig");
                continue;
            };
            if aktuell
                .entry(q.id.clone())
                .or_insert_with(|| beobachten(q, abbruch))
                .is_err()
            {
                status.insert(q.id.clone(), "nichtverfuegbar");
                continue;
            }
            let Some(belege) = belege(q, parameter) else {
                status.insert(q.id.clone(), "unbekannt");
                continue;
            };
            if !ende {
                if !aktiv.insert(i) {
                    return Err("Zyklische Renderherkunft".into());
                }
                offen.push((i, true));
                for parent in belege
                    .iter()
                    .filter_map(|(id, _)| id.as_ref())
                    .filter_map(|id| ids.get(id))
                {
                    if aktiv.contains(parent) {
                        return Err("Zyklische Renderherkunft".into());
                    }
                    if !status.contains_key(&p.sources[*parent].id) {
                        offen.push((*parent, false));
                    }
                }
                continue;
            }
            aktiv.remove(&i);
            let mut wert = "gueltig";
            for (id, erwartung) in &belege {
                let Some(id) = id else {
                    wert = zusammen(wert, "unbekannt");
                    continue;
                };
                let Some(&index) = ids.get(id) else {
                    wert = zusammen(wert, "nichtverfuegbar");
                    continue;
                };
                let jetzige = aktuell
                    .entry(id.clone())
                    .or_insert_with(|| beobachten(&p.sources[index], abbruch));
                let direkt = match (erwartung, jetzige) {
                    (_, Err(_)) => "nichtverfuegbar",
                    (Erwartung::Render(r), Ok(neu)) => match r.lesen() {
                        Some(alt) if alt.dieselbe_generation(neu) => "gueltig",
                        Some(_) => "veraltet",
                        None => "unbekannt",
                    },
                    (Erwartung::Analyse(fassung), Ok(neu)) => {
                        if super::super::wellen::pruefe_quellenfassung(neu, Some(fassung)).is_ok() {
                            "gueltig"
                        } else {
                            "veraltet"
                        }
                    }
                };
                wert = zusammen(wert, direkt);
                wert = zusammen(wert, status.get(id).copied().unwrap_or("unbekannt"));
            }
            status.insert(q.id.clone(), wert);
        }
    }
    Ok(status)
}
fn zusammen(a: &'static str, b: &'static str) -> &'static str {
    ["nichtverfuegbar", "veraltet", "unbekannt"]
        .into_iter()
        .find(|s| *s == a || *s == b)
        .unwrap_or("gueltig")
}

fn verwendet(p: &Project) -> BTreeMap<ObjectId, (Vec<ObjectId>, Vec<ObjectId>)> {
    let mut verwendung = BTreeMap::<ObjectId, (Vec<ObjectId>, Vec<ObjectId>)>::new();
    let mut aufnehmen = |source: &ObjectId, clip: &ObjectId, track: &ObjectId| {
        let row = verwendung.entry(source.clone()).or_default();
        if !row.0.contains(clip) {
            row.0.push(clip.clone());
        }
        if !row.1.contains(track) {
            row.1.push(track.clone());
        }
    };
    for c in p.clips.iter().filter(|c| !c.is_frozen_original()) {
        match &c.content {
            ClipContent::Audio { source_id, .. } => aufnehmen(source_id, &c.id, &c.track_id),
            ClipContent::Pattern { pattern_id, .. } => {
                if let Some(pattern) = p.patterns.iter().find(|m| &m.id == pattern_id) {
                    for note in &pattern.notes {
                        if let Some(t) = p.tracks.iter().find(|t| t.id == note.track_id)
                            && let TrackContent::Instrument { instrument } = &t.content
                            && let Some(source) = &instrument.sample_source_id
                        {
                            aufnehmen(source, &c.id, &t.id);
                        }
                    }
                }
            }
            _ => {}
        }
    }
    verwendung
}
fn reine_synthese(p: &Project, parameter: &crate::projekt::Parameters) -> bool {
    let Some(ids) = parameter
        .get("clipIds")
        .and_then(serde_json::Value::as_array)
    else {
        return false;
    };
    if ids.is_empty() || ids.len() > crate::projekt::MAX_CLIPS {
        return false;
    }
    let mut offen = ids
        .iter()
        .filter_map(|v| v.as_str().map(|id| ObjectId(id.into())))
        .collect::<Vec<_>>();
    if offen.len() != ids.len() {
        return false;
    }
    let mut gesehen = HashSet::new();
    while let Some(id) = offen.pop() {
        if !gesehen.insert(id.clone()) {
            continue;
        }
        let Some(c) = p.clips.iter().find(|c| c.id == id) else {
            return false;
        };
        match &c.content {
            ClipContent::Audio { .. } => return false,
            ClipContent::Pattern { pattern_id, .. } => {
                let Some(m) = p.patterns.iter().find(|m| &m.id == pattern_id) else {
                    return false;
                };
                for n in &m.notes {
                    let Some(t) = p.tracks.iter().find(|t| t.id == n.track_id) else {
                        return false;
                    };
                    if matches!(&t.content, TrackContent::Instrument { instrument } if instrument.sample_source_id.is_some())
                    {
                        return false;
                    }
                }
            }
            ClipContent::Arrangement { arrangement_id, .. } => {
                offen.extend(
                    p.clips
                        .iter()
                        .filter(|c| &c.arrangement_id == arrangement_id)
                        .map(|c| c.id.clone()),
                );
            }
            ClipContent::Automation { .. } => {}
        }
    }
    true
}
pub(super) fn lesen(
    state: &AppState,
    ordner: &Path,
    name: &str,
    abbruch: &mut dyn FnMut() -> bool,
) -> Response {
    let stand = match lies_kanonisch_in(ordner, name) {
        Ok(Some(s)) => s,
        Ok(None) => return nichts(),
        Err(e) => return (StatusCode::UNPROCESSABLE_ENTITY, e).into_response(),
    };
    let p = &stand.projekt;
    let verwendung = verwendet(p);
    let gewollt = verwendung.keys().cloned().collect::<Vec<_>>();
    let status = match zustaende(
        p,
        &gewollt,
        &mut |q, abbruch| {
            let path = PathBuf::from(&q.location);
            let path = if path.is_absolute() {
                path
            } else {
                ordner.join(path)
            };
            let path = super::super::ws::pfad_erlaubt(&path, state)?;
            Quellenhaltung::nehmen(&path, abbruch)
                .map(|h| h.fassung().clone())
                .map_err(|e| e.to_string())
        },
        abbruch,
    ) {
        Ok(s) => s,
        Err(e) => return (StatusCode::SERVICE_UNAVAILABLE, e).into_response(),
    };
    let quellen = verwendung.into_iter().filter_map(|(id, (clips, tracks))| {
        let q = p.sources.iter().find(|q| q.id == id)?;
        let (operation, parameter) = ursprung(q)?;
        if matches!(&q.origin, SourceOrigin::Generated { .. }) {
            let h = parameter.get(PARAMETER).and_then(|v| serde_json::from_value::<Renderherkunft>(v.clone()).ok());
            if h.as_ref().is_some_and(|h| h.pruefen().is_ok() && h.quellen.is_empty())
                || (h.is_none() && reine_synthese(p, parameter)) {
                return None; // Echte reine Synthese ist keine Dateiableitung; alte Sampleherkunft bleibt unbekannt.
            }
        }
        let regen = if regenerations_parameter(p, &id).is_ok() {
            let clips = clips.iter().filter(|id| p.clips.iter().any(|c| &c.id == *id && c.pitch_semitones == 0.0
                && matches!(&c.content, ClipContent::Audio { source_id, .. } if source_id == &q.id)
                && c.processing.iter().any(|s| s.enabled && s.kind == crate::projekt::ProcessingKind::PitchShift && s.result_source_id.as_ref() == Some(&q.id))))
                .map(|id| id.0.clone()).collect::<Vec<_>>();
            (!clips.is_empty()).then(|| serde_json::json!({"tat":"tonhoeheRegenerieren", "clipIds":clips}))
        } else { None };
        Some(serde_json::json!({"sourceId":id.0,"operation":operation,"status":status.get(&id).copied().unwrap_or("unbekannt"),
            "clipIds":clips.iter().map(|id|&id.0).collect::<Vec<_>>(),"trackIds":tracks.iter().map(|id|&id.0).collect::<Vec<_>>(),"regeneration":regen}))
    }).collect::<Vec<_>>();
    let body = serde_json::json!({"v":1,"projekt":name,"revision":stand.revision,"editRevision":p.edit_revision,"quellen":quellen});
    mit_edit_revision(
        json_mit_revision(body.to_string(), &stand.revision),
        p.edit_revision,
    )
}

pub(super) fn freeze_beleg(
    h: &Renderherkunft,
    p: &Project,
    name: &str,
    revision: &str,
    spur: &ObjectId,
    datei: &Path,
) -> Result<(), String> {
    h.pruefen()?;
    let k = h
        .kontext
        .as_ref()
        .ok_or("Freeze-Herkunft hat keinen kanonischen Renderkontext")?;
    if k.projekt != name
        || k.revision != revision
        || k.edit_revision != p.edit_revision
        || k.spur_id.as_deref() != Some(spur.0.as_str())
        || k.datei.as_deref() != Some(datei)
        || h.quellen.iter().any(|q| {
            q.source_id
                .as_ref()
                .is_none_or(|id| !p.sources.iter().any(|s| &s.id.0 == id))
        })
    {
        return Err(
            "Freeze-Herkunft gehoert nicht zu diesem Projektstand, Stem oder Dateipfad".into(),
        );
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ressourcen::renderherkunft::Renderquelle;
    #[test]
    fn analyseableitungen_veralten_ohne_stillen_ersatz_auch_nach_neuoeffnen() {
        let f = Dateifassung {
            kanonischer_pfad: std::env::temp_dir().join("original.wav"),
            laenge: 100,
            geaendert_ns: 2,
            aenderungszeit: None,
            inhaltsprobe: 3,
            inhaltshash: Some(4),
        };
        let key = f
            .quellschluessel(super::super::super::wellen::WELLEN_DECODER_REVISION)
            .unwrap();
        let generation = format!(
            "{}:{}:{}",
            key.algorithmus, key.decoder_revision, key.fingerprint
        );
        for operation in ["spektrumDaempfung", "stems", "stimme"] {
            let raw = serde_json::json!({"v":2,"tempo":120,"spuren":[{}],"clips":[
                {"id":"a","pfad":std::env::temp_dir().join("ergebnis.wav"),"spur":0,"startTakt":0,"laengeTakte":1,
                "analyseHerkunft":{"v":1,"operation":operation,"originalPfad":f.kanonischer_pfad,"quellenFassung":generation}}
            ]});
            let p = crate::projekt::migration::migrate(&raw, "analyse").unwrap();
            let p =
                crate::projekt::migration::decode(&serde_json::to_string(&p).unwrap(), "analyse")
                    .unwrap();
            let original = p
                .sources
                .iter()
                .find(|q| matches!(q.origin, SourceOrigin::Imported))
                .unwrap()
                .id
                .clone();
            let derived = p
                .sources
                .iter()
                .find(|q| matches!(q.origin, SourceOrigin::Derived { .. }))
                .unwrap()
                .id
                .clone();
            let vorher = p.clone();
            let status = zustaende(
                &p,
                std::slice::from_ref(&derived),
                &mut |_, _| Ok(f.clone()),
                &mut || false,
            )
            .unwrap();
            assert_eq!(status[&derived], "gueltig");
            let mut neu = f.clone();
            neu.inhaltshash = Some(5);
            let status = zustaende(
                &p,
                std::slice::from_ref(&derived),
                &mut |q, _| {
                    Ok(if q.id == original {
                        neu.clone()
                    } else {
                        f.clone()
                    })
                },
                &mut || false,
            )
            .unwrap();
            assert_eq!(status[&derived], "veraltet");
            let status = zustaende(
                &p,
                std::slice::from_ref(&derived),
                &mut |q, _| {
                    if q.id == original {
                        Err("weg".into())
                    } else {
                        Ok(f.clone())
                    }
                },
                &mut || false,
            )
            .unwrap();
            assert_eq!(status[&derived], "nichtverfuegbar");
            assert_eq!(p, vorher);
        }
    }
    #[test]
    fn alte_reine_synthese_wird_nicht_mit_sampleherkunft_verwechselt() {
        let mut p = crate::projekt::navigation::tests::testprojekt();
        let muster = p
            .clips
            .iter()
            .find(|c| matches!(&c.content, ClipContent::Pattern { .. }))
            .unwrap()
            .id
            .clone();
        let parameter =
            crate::projekt::Parameters::from([("clipIds".into(), serde_json::json!([muster]))]);
        assert!(reine_synthese(&p, &parameter));
        let source = p.sources[0].id.clone();
        for t in &mut p.tracks {
            if let TrackContent::Instrument { instrument } = &mut t.content {
                instrument.sample_source_id = Some(source.clone());
            }
        }
        assert!(!reine_synthese(&p, &parameter));
        let fehlend =
            crate::projekt::Parameters::from([("clipIds".into(), serde_json::json!(["fehlt"]))]);
        assert!(!reine_synthese(&p, &fehlend));
    }
    #[test]
    fn abgeleitete_eltern_veralten_transitiv_ohne_belegmutation() {
        let mut p = crate::projekt::migration::migrate(
            &serde_json::json!({"v":2,"tempo":120,"spuren":[{}],"clips":[]}),
            "herkunft",
        )
        .unwrap();
        let f = Dateifassung {
            kanonischer_pfad: std::env::temp_dir().join("herkunft.wav"),
            laenge: 1,
            geaendert_ns: 2,
            aenderungszeit: None,
            inhaltsprobe: 3,
            inhaltshash: Some(4),
        };
        let source = |id: &str, parent: Option<&str>| {
            let mut h = Renderherkunft::default();
            if let Some(id) = parent {
                h.aufnehmen(Renderquelle::aus(Some(id.into()), &f)).unwrap();
            }
            crate::projekt::Source {
                id: ObjectId(id.into()),
                name: id.into(),
                location: f.kanonischer_pfad.to_string_lossy().into_owned(),
                previous_locations: Vec::new(),
                format: None,
                fingerprint: None,
                beatgrid: None,
                origin: if let Some(parent) = parent {
                    SourceOrigin::Derived {
                        source_ids: vec![ObjectId(parent.into())],
                        operation: "tonhoehe".into(),
                        parameters: crate::projekt::Parameters::from([(
                            PARAMETER.into(),
                            serde_json::json!(h),
                        )]),
                        provider: None,
                    }
                } else {
                    SourceOrigin::Imported
                },
            }
        };
        p.sources = vec![
            source("a", None),
            source("b", Some("a")),
            source("c", Some("b")),
        ];
        let gewollt = [ObjectId("c".into())];
        let vorher = p.clone();
        let mut neu = f.clone();
        neu.inhaltshash = Some(5);
        let s = zustaende(
            &p,
            &gewollt,
            &mut |q, _| {
                Ok(if q.id.0 == "a" {
                    neu.clone()
                } else {
                    f.clone()
                })
            },
            &mut || false,
        )
        .unwrap();
        assert_eq!(s[&ObjectId("b".into())], "veraltet");
        assert_eq!(s[&ObjectId("c".into())], "veraltet");
        assert_eq!(p, vorher);
        if let SourceOrigin::Derived { parameters, .. } = &mut p.sources[1].origin {
            parameters.remove(PARAMETER);
        }
        let s = zustaende(&p, &gewollt, &mut |_, _| Ok(f.clone()), &mut || false).unwrap();
        assert_eq!(s[&ObjectId("b".into())], "unbekannt");
        assert_eq!(s[&ObjectId("c".into())], "unbekannt");
        assert_eq!(
            zustaende(&p, &gewollt, &mut |_, _| Err("weg".into()), &mut || false).unwrap()
                [&ObjectId("c".into())],
            "nichtverfuegbar"
        );
    }
}
