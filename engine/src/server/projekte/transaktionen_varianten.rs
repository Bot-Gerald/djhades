//! Variantenoperationen im vorhandenen atomaren Projektauftrag.
use super::*;
use std::collections::HashMap;

fn sound_tracks(
    project: &Project,
    pattern: &crate::projekt::Pattern,
) -> Result<Vec<ObjectId>, String> {
    let owner = pattern.owner_id.as_ref().ok_or("Musterbesitzer fehlt")?;
    let owned = if let Some(g) = project.global_sequencer.as_ref().filter(|g| &g.id == owner) {
        &g.track_ids
    } else {
        &project
            .decks
            .iter()
            .find(|d| &d.id == owner && d.sequencer.is_some())
            .ok_or("Sequenzerbesitzer fehlt")?
            .track_ids
    };
    // Ein Deck darf auch Audio-/Automationsspuren tragen.
    let voice_ids: Vec<_> = owned
        .iter()
        .filter(|id| {
            project
                .tracks
                .iter()
                .any(|t| &t.id == *id && matches!(&t.content, TrackContent::Instrument { .. }))
        })
        .cloned()
        .collect();
    let owned = &voice_ids;
    let mut tracks: Vec<ObjectId> = match project
        .extensions
        .get("patternSounds")
        .and_then(|v| v.get(&pattern.id.0))
    {
        Some(v) => serde_json::from_value(v.clone()).map_err(|_| "Klangbindung ist ungueltig")?,
        None => owned
            .iter()
            .filter(|id| {
                project.tracks.iter().any(|t| {
                    &t.id == *id
                        && (t.enabled
                            || pattern.notes.iter().any(|n| &n.track_id == *id)
                            || project.automation.iter().any(|a| {
                                pattern.automation_ids.contains(&a.id) && &a.target_id == *id
                            }))
                })
            })
            .cloned()
            .collect(),
    };
    if tracks.is_empty()
        && let Some(id) = owned.first()
    {
        tracks.push(id.clone());
    }
    for note in &pattern.notes {
        if !tracks.contains(&note.track_id) {
            tracks.push(note.track_id.clone());
        }
    }
    if tracks.is_empty()
        || tracks.iter().any(|id| !owned.contains(id))
        || tracks.iter().collect::<HashSet<_>>().len() != tracks.len()
    {
        return Err("Klangbindung dieses Musters ist unvollstaendig".into());
    }
    Ok(tracks)
}

fn bind(project: &mut Project, pattern: &ObjectId, tracks: &[ObjectId]) -> Result<(), String> {
    let map = project
        .extensions
        .entry("patternSounds".into())
        .or_insert_with(|| json!({}));
    map.as_object_mut()
        .ok_or("Klangbindungen sind ungueltig")?
        .insert(pattern.0.clone(), json!(tracks));
    Ok(())
}

fn copy_lanes(
    project: &mut Project,
    source: &crate::projekt::Pattern,
    target: &mut crate::projekt::Pattern,
    remap: &HashMap<ObjectId, ObjectId>,
    ids: &mut Ids,
) -> Result<(), String> {
    let mut copies = Vec::new();
    let mut kennungen = Vec::new();
    for id in &source.automation_ids {
        let mut lane = project
            .automation
            .iter()
            .find(|a| &a.id == id)
            .cloned()
            .ok_or("Automationsbahn fehlt")?;
        lane.id = ids.next();
        kennungen.push((id.clone(), lane.id.clone()));
        lane.target_id = remap
            .get(&lane.target_id)
            .cloned()
            .unwrap_or(lane.target_id);
        if let Some(effect) = &mut lane.effect_id {
            *effect = remap.get(effect).cloned().unwrap_or_else(|| effect.clone());
        }
        for point in &mut lane.points {
            point.id = ids.next();
        }
        copies.push(lane);
    }
    let used: HashSet<_> = project
        .patterns
        .iter()
        .filter(|p| p.id != target.id)
        .flat_map(|p| p.automation_ids.iter().cloned())
        .collect();
    project
        .automation
        .retain(|a| !target.automation_ids.contains(&a.id) || used.contains(&a.id));
    target.automation_ids = copies.iter().map(|a| a.id.clone()).collect();
    project.automation.extend(copies);
    crate::projekt::bearbeitung::schleifen_mitnehmen(
        project,
        kennungen.iter().map(|(alt, neu)| (alt, neu)),
    );
    Ok(())
}

pub(super) fn copy_pattern(
    project: &mut Project,
    source_id: &ObjectId,
    target_id: &ObjectId,
    mode: &str,
    ids: &mut Ids,
    created: &mut usize,
) -> Result<Value, String> {
    if source_id == target_id || !["nurNoten", "vollstaendig"].contains(&mode) {
        return Err("Anderes Zielmuster und Modus nurNoten oder vollstaendig waehlen".into());
    }
    let source = project
        .patterns
        .iter()
        .find(|p| &p.id == source_id)
        .cloned()
        .ok_or("Quellmuster fehlt")?;
    let mut target = project
        .patterns
        .iter()
        .find(|p| &p.id == target_id)
        .cloned()
        .ok_or("Zielmuster fehlt")?;
    if source.owner_id != target.owner_id {
        return Err("Muster muessen demselben Sequenzer gehoeren".into());
    }
    let sound = sound_tracks(project, &source)?;
    let target_sound = sound_tracks(project, &target)?;
    if mode == "nurNoten" && sound.len() != target_sound.len() {
        return Err("Nur Noten braucht dieselbe Zahl gebundener Klangspuren".into());
    }
    *created += source.notes.len();
    if *created > CREATED_NOTES_MAX {
        return Err("Auftrag erzeugt mehr als 100000 Noten".into());
    }
    target.notes = source
        .notes
        .iter()
        .map(|n| {
            let mut copy = n.clone();
            copy.id = ids.next();
            if mode == "nurNoten" {
                copy.track_id = target_sound[sound
                    .iter()
                    .position(|id| id == &n.track_id)
                    .expect("Klangbindung geprueft")]
                .clone();
            }
            copy
        })
        .collect();
    target.length = source.length;
    if mode == "vollstaendig" {
        target.name = format!("{} Kopie", source.name);
        target.groove = source.groove.clone();
        // Eine Kopie spielt so schnell wie ihre Quelle, auch ohne eigenes Tempo.
        target.tempo_bpm = source.tempo_bpm;
        copy_lanes(
            project,
            &source,
            &mut target,
            &HashMap::from([(source_id.clone(), target_id.clone())]),
            ids,
        )?;
        bind(project, target_id, &sound)?;
        crate::projekt::geraete::musterklang::klang_kopieren(project, &source_id.0, &target_id.0)?;
        if let Some(ratings) = project
            .extensions
            .get_mut("variantRatings")
            .and_then(Value::as_object_mut)
        {
            ratings.remove(&target_id.0);
        }
    }
    *project
        .patterns
        .iter_mut()
        .find(|p| &p.id == target_id)
        .ok_or("Zielmuster fehlt")? = target;
    Ok(
        json!({"aktion":"musterKopieren","quelle":source_id,"muster":target_id,"modus":mode,"satz":"Zielmuster ersetzt; vollstaendig kopiert Groove, eigenes Tempo, eigene Automation und den Klang je Muster bei gemeinsamer Klangbindung"}),
    )
}

pub(super) fn branch_sound(
    project: &mut Project,
    pattern_id: &ObjectId,
    ids: &mut Ids,
) -> Result<Value, String> {
    let pattern = project
        .patterns
        .iter()
        .find(|p| &p.id == pattern_id)
        .cloned()
        .ok_or("Muster fehlt")?;
    let owner = pattern.owner_id.clone().ok_or("Musterbesitzer fehlt")?;
    let sound = sound_tracks(project, &pattern)?;
    let owned = project
        .tracks
        .iter()
        .filter(|t| {
            matches!(&t.content, TrackContent::Instrument { .. })
                && owner_of(project, &t.id).ok().as_ref() == Some(&owner)
        })
        .count();
    if owned + sound.len() > crate::audio::MAX_STIMMEN {
        return Err("Klangkopie ueberschreitet 64 Stimmen; Projektkopie verwenden".into());
    }
    let bindings: Vec<_> = project
        .patterns
        .iter()
        .filter(|p| p.owner_id.as_ref() == Some(&owner))
        .map(|p| Ok((p.id.clone(), sound_tracks(project, p)?)))
        .collect::<Result<_, String>>()?;
    let mut remap: HashMap<ObjectId, ObjectId> =
        sound.iter().map(|id| (id.clone(), ids.next())).collect();
    let mut clones = Vec::new();
    for id in &sound {
        let mut track = project
            .tracks
            .iter()
            .find(|t| &t.id == id)
            .cloned()
            .ok_or("Klangspur fehlt")?;
        track.id = remap[id].clone();
        track.name = format!("{} · {}", track.name, pattern.name);
        for effect in &mut track.channel.effects {
            let new = ids.next();
            remap.insert(effect.id.clone(), new.clone());
            effect.id = new;
        }
        clones.push(track);
    }
    for arrangement in &mut project.arrangements {
        let added: Vec<_> = sound
            .iter()
            .filter(|id| arrangement.track_ids.contains(id))
            .map(|id| remap[id].clone())
            .collect();
        if arrangement.track_ids.len() + added.len() > crate::projekt::MAX_TRACKS_PER_ARRANGEMENT {
            return Err("Klangkopie ueberschreitet 64 Arrangementspuren".into());
        }
        arrangement.track_ids.extend(added);
    }
    let routes: Vec<_> = project
        .routes
        .iter()
        .filter(|r| matches!(&r.from, RoutePort::Track(id) if sound.contains(id)))
        .cloned()
        .map(|mut r| {
            r.id = ids.next();
            if let RoutePort::Track(id) = &mut r.from {
                *id = remap[id].clone();
            }
            if let RoutePort::Track(id) = &mut r.to {
                *id = remap.get(id).cloned().unwrap_or_else(|| id.clone());
            }
            r
        })
        .collect();
    for track in clones {
        add_track(project, &owner, track, false)?;
    }
    project.routes.extend(routes);
    for (id, tracks) in bindings {
        bind(project, &id, &tracks)?;
    }
    bind(
        project,
        pattern_id,
        &sound.iter().map(|id| remap[id].clone()).collect::<Vec<_>>(),
    )?;
    let local: HashSet<_> = project
        .patterns
        .iter()
        .flat_map(|p| p.automation_ids.iter().cloned())
        .collect();
    let free: Vec<_> = project
        .automation
        .iter()
        .filter(|a| !local.contains(&a.id) && remap.contains_key(&a.target_id))
        .cloned()
        .collect();
    let mut target = pattern.clone();
    for note in &mut target.notes {
        note.track_id = remap[&note.track_id].clone();
    }
    copy_lanes(project, &pattern, &mut target, &remap, ids)?;
    for mut lane in free {
        lane.id = ids.next();
        lane.target_id = remap[&lane.target_id].clone();
        if let Some(effect) = &mut lane.effect_id {
            *effect = remap.get(effect).cloned().unwrap_or_else(|| effect.clone());
        }
        for point in &mut lane.points {
            point.id = ids.next();
        }
        project.automation.push(lane);
    }
    *project
        .patterns
        .iter_mut()
        .find(|p| &p.id == pattern_id)
        .ok_or("Muster fehlt")? = target;
    rename_paused_tracks(project, pattern_id, &remap);
    Ok(
        json!({"aktion":"klangAbzweigen","muster":pattern_id,"neueSpuren":sound.len(),"satz":"Eigene Instrumente, Kanaele, Effekte und Automation; andere Muster behalten ihre Klangspuren"}),
    )
}

/// Das Muster spielt jetzt auf eigenen Spuren: Die Pausen seiner Kettenglieder nennen sie mit. Glieder anderer Muster
/// behalten ihre.
fn rename_paused_tracks(
    project: &mut Project,
    pattern_id: &ObjectId,
    remap: &HashMap<ObjectId, ObjectId>,
) {
    let states = project
        .global_sequencer
        .iter_mut()
        .map(|g| &mut g.state)
        .chain(
            project
                .decks
                .iter_mut()
                .filter_map(|d| d.sequencer.as_mut()),
        );
    states
        .flat_map(|state| &mut state.chain)
        .filter(|part| &part.pattern_id == pattern_id)
        .flat_map(|part| &mut part.pauses)
        .flat_map(|pause| &mut pause.track_ids)
        .for_each(|id| {
            if let Some(neu) = remap.get(id) {
                *id = neu.clone();
            }
        });
}

pub(super) fn rate(
    project: &mut Project,
    pattern: Option<ObjectId>,
    rating: u8,
    kind: Option<String>,
) -> Result<Value, String> {
    if rating > 5 {
        return Err("Bewertung braucht 0 bis 5".into());
    }
    if let Some(id) = &pattern {
        if kind.is_some() || !project.patterns.iter().any(|p| &p.id == id) {
            return Err("Musterbewertung braucht ein vorhandenes Muster ohne art".into());
        }
        let map = project
            .extensions
            .entry("variantRatings".into())
            .or_insert_with(|| json!({}));
        map.as_object_mut()
            .ok_or("Musterbewertungen sind ungueltig")?
            .insert(id.0.clone(), json!(rating));
    } else {
        let kind = kind
            .or_else(|| {
                project
                    .extensions
                    .get("variantFamily")
                    .and_then(|f| f["kind"].as_str())
                    .map(str::to_owned)
            })
            .unwrap_or_else(|| "variant".into());
        if !["variant", "probe", "final"].contains(&kind.as_str()) {
            return Err("Art ist variant, probe oder final".into());
        }
        let family = project.extensions.entry("variantFamily".into()).or_insert_with(|| json!({"id":project.id,"root":{"project":project.name,"id":project.id,"revision":null},"parent":null}));
        let map = family
            .as_object_mut()
            .ok_or("Variantenfamilie ist ungueltig")?;
        map.insert("rating".into(), json!(rating));
        map.insert("kind".into(), json!(kind));
    }
    Ok(
        json!({"aktion":"bewerten","muster":pattern,"bewertung":rating,"hoerurteil":false,"satz":"Ordnungsmarkierung des Agenten, kein Hörurteil"}),
    )
}
