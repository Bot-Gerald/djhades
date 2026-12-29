//! Unabhaengige Bearbeitungsgraphen. Audioquellen und globale Decks/Master
//! bleiben referenziert; mutable Muster, Spuren und innere Abschnitte werden
//! mitsamt ihren Relationen kopiert. Gemeinsame Verweise innerhalb derselben
//! Kopie bleiben gemeinsame Verweise, aber kein Objekt zeigt zur alten
//! bearbeitbaren Teilstruktur zurueck.

use super::{EditError, EditErrorCode};
use crate::projekt::{ClipContent, MAX_CLIPS, MAX_NESTING_DEPTH, ObjectId, Project, RoutePort};
use std::collections::{BTreeMap, BTreeSet, HashSet};

pub(super) struct Kopie {
    pub arrangement: ObjectId,
    pub ids: BTreeMap<ObjectId, ObjectId>,
}

fn absage(text: impl Into<String>) -> EditError {
    EditError::neu(EditErrorCode::NotApplicable, text)
}

fn sammeln(
    p: &Project,
    id: &ObjectId,
    tiefe: u32,
    stack: &mut BTreeSet<ObjectId>,
    ids: &mut BTreeSet<ObjectId>,
) -> Result<(), EditError> {
    if tiefe > MAX_NESTING_DEPTH || !stack.insert(id.clone()) {
        return Err(absage(
            "Diese Teilstruktur ist zyklisch oder zu tief verschachtelt",
        ));
    }
    if !p.arrangements.iter().any(|a| &a.id == id) {
        return Err(absage(format!("Arrangement {} fehlt", id.0)));
    }
    if ids.insert(id.clone()) {
        for clip in p.clips.iter().filter(|c| &c.arrangement_id == id) {
            if let ClipContent::Arrangement { arrangement_id, .. } = &clip.content {
                sammeln(p, arrangement_id, tiefe + 1, stack, ids)?;
            }
        }
    }
    stack.remove(id);
    Ok(())
}

fn reserviere_ids(value: &serde_json::Value, ids: &mut HashSet<String>) {
    match value {
        serde_json::Value::Object(objekt) => {
            if let Some(id) = objekt.get("id").and_then(serde_json::Value::as_str) {
                ids.insert(id.to_string());
            }
            for child in objekt.values() {
                reserviere_ids(child, ids);
            }
        }
        serde_json::Value::Array(liste) => {
            for child in liste {
                reserviere_ids(child, ids);
            }
        }
        _ => {}
    }
}

/// Reserviert kurze Kennungen ueber das ganze Dokument, auch fuer Noten,
/// Marker, Warpmarker, Effekte und Automationspunkte. Lange Original-IDs
/// werden niemals durch Anhaengen ueber die 200-Zeichen-Grenze geschoben.
fn zuordnung(
    p: &Project,
    ids: &BTreeSet<ObjectId>,
) -> Result<BTreeMap<ObjectId, ObjectId>, EditError> {
    let value = serde_json::to_value(p).map_err(|e| absage(e.to_string()))?;
    let mut belegt = HashSet::new();
    reserviere_ids(&value, &mut belegt);
    let mut nummer = 0u64;
    let mut map = BTreeMap::new();
    for alt in ids {
        loop {
            nummer = nummer
                .checked_add(1)
                .ok_or_else(|| absage("Keine weitere Objektkennung verfuegbar"))?;
            let neu = format!("kopie:{}:{nummer:020}", p.edit_revision);
            if belegt.insert(neu.clone()) {
                map.insert(alt.clone(), ObjectId(neu));
                break;
            }
        }
    }
    Ok(map)
}

fn umsetzen(id: &mut ObjectId, map: &BTreeMap<ObjectId, ObjectId>) {
    if let Some(neu) = map.get(id) {
        *id = neu.clone();
    }
}

fn port_umsetzen(port: &mut RoutePort, map: &BTreeMap<ObjectId, ObjectId>) {
    if let RoutePort::Track(id) = port {
        umsetzen(id, map);
    }
}

pub(super) fn arrangement_kopieren(
    p: &mut Project,
    id: &ObjectId,
    zusaetzliche_clips: usize,
) -> Result<Kopie, EditError> {
    let mut arrangements = BTreeSet::new();
    sammeln(p, id, 0, &mut BTreeSet::new(), &mut arrangements)?;
    let clips: Vec<_> = p
        .clips
        .iter()
        .filter(|c| arrangements.contains(&c.arrangement_id))
        .cloned()
        .collect();
    if p.clips
        .len()
        .saturating_add(clips.len())
        .saturating_add(zusaetzliche_clips)
        > MAX_CLIPS
    {
        return Err(absage(format!(
            "Ein Projekt fasst hoechstens {MAX_CLIPS} Clips"
        )));
    }
    let mut spuren: BTreeSet<_> = p
        .arrangements
        .iter()
        .filter(|a| arrangements.contains(&a.id))
        .flat_map(|a| a.track_ids.iter().cloned())
        .collect();
    let muster: BTreeSet<_> = clips
        .iter()
        .filter_map(|c| match &c.content {
            ClipContent::Pattern { pattern_id, .. } => Some(pattern_id.clone()),
            _ => None,
        })
        .collect();
    for pattern in p.patterns.iter().filter(|m| muster.contains(&m.id)) {
        spuren.extend(pattern.notes.iter().map(|n| n.track_id.clone()));
    }
    let mut ids = arrangements.clone();
    ids.extend(spuren.iter().cloned());
    ids.extend(muster.iter().cloned());
    for a in p
        .arrangements
        .iter()
        .filter(|a| arrangements.contains(&a.id))
    {
        ids.extend(a.markers.iter().map(|m| m.id.clone()));
        ids.extend(a.regions.iter().map(|r| r.id.clone()));
    }
    for t in p.tracks.iter().filter(|t| spuren.contains(&t.id)) {
        ids.extend(t.channel.effects.iter().map(|e| e.id.clone()));
    }
    for c in &clips {
        ids.insert(c.id.clone());
        ids.extend(c.processing.iter().map(|s| s.id.clone()));
        if let ClipContent::Audio { warp, .. } = &c.content {
            ids.extend(warp.markers.iter().map(|m| m.id.clone()));
        }
    }
    for pattern in p.patterns.iter().filter(|m| muster.contains(&m.id)) {
        ids.extend(pattern.notes.iter().map(|n| n.id.clone()));
    }
    let mut automation: BTreeSet<_> = clips
        .iter()
        .filter_map(|c| match &c.content {
            ClipContent::Automation { automation_id, .. } => Some(automation_id.clone()),
            _ => None,
        })
        .collect();
    for pattern in p.patterns.iter().filter(|m| muster.contains(&m.id)) {
        automation.extend(pattern.automation_ids.iter().cloned());
    }
    // Auch Lanes, die ohne eigenen Clip ein kopiertes Objekt steuern, und
    // ihre Punkte gehoeren zur Teilstruktur; Zielketten werden geschlossen.
    loop {
        let vorher = ids.len();
        for lane in &p.automation {
            if automation.contains(&lane.id) || ids.contains(&lane.target_id) {
                automation.insert(lane.id.clone());
                ids.insert(lane.id.clone());
                ids.extend(lane.points.iter().map(|point| point.id.clone()));
            }
        }
        if ids.len() == vorher {
            break;
        }
    }
    let routes: Vec<_> = p
        .routes
        .iter()
        .filter(|route| {
            [&route.from, &route.to]
                .iter()
                .any(|port| matches!(port, RoutePort::Track(id) if spuren.contains(id)))
        })
        .cloned()
        .collect();
    ids.extend(routes.iter().map(|route| route.id.clone()));
    let map = zuordnung(p, &ids)?;
    let mut neue_arrangements: Vec<_> = p
        .arrangements
        .iter()
        .filter(|a| arrangements.contains(&a.id))
        .cloned()
        .collect();
    for a in &mut neue_arrangements {
        umsetzen(&mut a.id, &map);
        a.name = format!("{} (Kopie)", a.name);
        for track in &mut a.track_ids {
            umsetzen(track, &map);
        }
        for marker in &mut a.markers {
            umsetzen(&mut marker.id, &map);
        }
        for region in &mut a.regions {
            umsetzen(&mut region.id, &map);
        }
    }
    let mut neue_spuren: Vec<_> = p
        .tracks
        .iter()
        .filter(|t| spuren.contains(&t.id))
        .cloned()
        .collect();
    for t in &mut neue_spuren {
        umsetzen(&mut t.id, &map);
        // Eine Schnittkopie ist keine zweite live laufende Deckspur.
        t.deck_id = None;
        for effect in &mut t.channel.effects {
            umsetzen(&mut effect.id, &map);
        }
    }
    let mut neue_muster: Vec<_> = p
        .patterns
        .iter()
        .filter(|m| muster.contains(&m.id))
        .cloned()
        .collect();
    for pattern in &mut neue_muster {
        umsetzen(&mut pattern.id, &map);
        pattern.owner_id = None;
        for note in &mut pattern.notes {
            umsetzen(&mut note.id, &map);
            umsetzen(&mut note.track_id, &map);
        }
        for lane in &mut pattern.automation_ids {
            umsetzen(lane, &map);
        }
    }
    let mut neue_clips = clips;
    for c in &mut neue_clips {
        umsetzen(&mut c.id, &map);
        umsetzen(&mut c.arrangement_id, &map);
        umsetzen(&mut c.track_id, &map);
        for process in &mut c.processing {
            umsetzen(&mut process.id, &map);
        }
        match &mut c.content {
            ClipContent::Audio { warp, .. } => {
                for marker in &mut warp.markers {
                    umsetzen(&mut marker.id, &map);
                }
            }
            ClipContent::Pattern { pattern_id, .. } => umsetzen(pattern_id, &map),
            ClipContent::Arrangement { arrangement_id, .. } => umsetzen(arrangement_id, &map),
            ClipContent::Automation { automation_id, .. } => umsetzen(automation_id, &map),
        }
    }
    let mut neue_automation: Vec<_> = p
        .automation
        .iter()
        .filter(|a| automation.contains(&a.id))
        .cloned()
        .collect();
    for lane in &mut neue_automation {
        umsetzen(&mut lane.id, &map);
        umsetzen(&mut lane.target_id, &map);
        for point in &mut lane.points {
            umsetzen(&mut point.id, &map);
        }
    }
    let mut neue_routes = routes;
    for route in &mut neue_routes {
        umsetzen(&mut route.id, &map);
        port_umsetzen(&mut route.from, &map);
        port_umsetzen(&mut route.to, &map);
    }
    let arrangement = map
        .get(id)
        .cloned()
        .ok_or_else(|| absage("Kopierziel fehlt"))?;
    p.arrangements.extend(neue_arrangements);
    p.tracks.extend(neue_spuren);
    p.patterns.extend(neue_muster);
    p.clips.extend(neue_clips);
    p.automation.extend(neue_automation);
    p.routes.extend(neue_routes);
    schleifen_mitnehmen(p, &map);
    Ok(Kopie {
        arrangement,
        ids: map,
    })
}

/// Auch eine verknuepfte Gruppenwiederholung besitzt eigene Clip-/Process-IDs.
/// Nur die Inhaltsquelle ist bei diesem Weg absichtlich weiterhin dieselbe.
pub(super) fn clip_kennungen_kopieren(
    p: &Project,
    c: &mut crate::projekt::Clip,
) -> Result<(), EditError> {
    let mut ids = BTreeSet::from([c.id.clone()]);
    ids.extend(c.processing.iter().map(|process| process.id.clone()));
    if let ClipContent::Audio { warp, .. } = &c.content {
        ids.extend(warp.markers.iter().map(|marker| marker.id.clone()));
    }
    let map = zuordnung(p, &ids)?;
    umsetzen(&mut c.id, &map);
    for process in &mut c.processing {
        umsetzen(&mut process.id, &map);
    }
    if let ClipContent::Audio { warp, .. } = &mut c.content {
        for marker in &mut warp.markers {
            umsetzen(&mut marker.id, &map);
        }
    }
    Ok(())
}

/// Eine Fahrtschleife ist eine gewöhnliche Bahn; nur ihre Länge steht daneben. Wer Bahnen kopiert, gibt hier alte und
/// neue Kennungen mit: Ohne den Eintrag klingt die Fahrt, aber am Regler fehlen Kreis, Längenwahl und „Schleife
/// beenden“. Einträge ohne Bahn fallen weg.
pub(crate) fn schleifen_mitnehmen<'a>(
    p: &mut Project,
    kennungen: impl IntoIterator<Item = (&'a ObjectId, &'a ObjectId)>,
) {
    let kennungen: Vec<_> = kennungen.into_iter().collect();
    let da: HashSet<&str> = p.automation.iter().map(|a| a.id.0.as_str()).collect();
    for name in ["fahrtschleifen", super::fahrt::VORHER] {
        let Some(vermerke) = p
            .extensions
            .get_mut(name)
            .and_then(serde_json::Value::as_object_mut)
        else {
            continue;
        };
        for (alt, neu) in &kennungen {
            if let Some(eintrag) = vermerke.get(&alt.0).cloned() {
                vermerke.insert(neu.0.clone(), eintrag);
            }
        }
        vermerke.retain(|id, _| da.contains(id.as_str()));
        if vermerke.is_empty() {
            p.extensions.remove(name);
        }
    }
}

/// Eine einzelne Patternquelle mit ihren Noten und Automationsdaten, dem Schleifenvermerk ihrer Fahrten und ihrem
/// eigenen Klang: Die Kopie klingt wie die Quelle. Die Instrumentenspuren bleiben absichtlich dieselben: Ein
/// neues Muster ist kein neues Instrument. Die Sequenzer-Besitzerliste wird beidseitig ergaenzt.
pub(crate) fn muster_kopieren(p: &mut Project, id: &ObjectId) -> Result<ObjectId, EditError> {
    let vorlage = p
        .patterns
        .iter()
        .find(|pattern| &pattern.id == id)
        .cloned()
        .ok_or_else(|| absage(format!("Muster {} fehlt", id.0)))?;
    let mut ids = BTreeSet::from([id.clone()]);
    ids.extend(vorlage.notes.iter().map(|n| n.id.clone()));
    let mut lanes: BTreeSet<_> = vorlage.automation_ids.iter().cloned().collect();
    loop {
        let vorher = ids.len();
        for lane in &p.automation {
            if lanes.contains(&lane.id) || ids.contains(&lane.target_id) {
                lanes.insert(lane.id.clone());
                ids.insert(lane.id.clone());
                ids.extend(lane.points.iter().map(|point| point.id.clone()));
            }
        }
        if ids.len() == vorher {
            break;
        }
    }
    let map = zuordnung(p, &ids)?;
    let mut pattern = vorlage;
    umsetzen(&mut pattern.id, &map);
    pattern.name = format!("{} (Kopie)", pattern.name);
    for note in &mut pattern.notes {
        umsetzen(&mut note.id, &map);
    }
    for lane in &mut pattern.automation_ids {
        umsetzen(lane, &map);
    }
    let mut automation: Vec<_> = p
        .automation
        .iter()
        .filter(|a| lanes.contains(&a.id))
        .cloned()
        .collect();
    for lane in &mut automation {
        umsetzen(&mut lane.id, &map);
        umsetzen(&mut lane.target_id, &map);
        for point in &mut lane.points {
            umsetzen(&mut point.id, &map);
        }
    }
    if let Some(owner) = &pattern.owner_id {
        if let Some(deck) = p.decks.iter_mut().find(|d| &d.id == owner) {
            let seq = deck
                .sequencer
                .as_mut()
                .ok_or_else(|| absage("Der Musterbesitzer hat keinen Sequenzer"))?;
            seq.pattern_ids.push(pattern.id.clone());
        } else if let Some(global) = p.global_sequencer.as_mut().filter(|g| &g.id == owner) {
            global.state.pattern_ids.push(pattern.id.clone());
        } else {
            return Err(absage("Der Musterbesitzer fehlt"));
        }
    }
    let neu = pattern.id.clone();
    p.patterns.push(pattern);
    p.automation.extend(automation);
    schleifen_mitnehmen(p, &map);
    crate::projekt::geraete::musterklang::klang_kopieren(p, &id.0, &neu.0).map_err(absage)?;
    Ok(neu)
}

/// Neue Clipkennung über sämtliche IDs im Dokument, auch Noten/Marker/Effekte.
pub(super) fn neue_clipkennung(p: &Project) -> Result<ObjectId, EditError> {
    let alt = ObjectId("neuer-patternclip".into());
    let mut map = zuordnung(p, &BTreeSet::from([alt.clone()]))?;
    map.remove(&alt)
        .ok_or_else(|| absage("Neue Clipkennung fehlt"))
}
/// Clipfenster kopieren; mutable Processing-IDs werden unabhängig, Quellen referenziert.
pub(super) fn clipfenster_kopieren(
    p: &Project,
    clip: &crate::projekt::Clip,
) -> Result<crate::projekt::Clip, EditError> {
    let mut ids = BTreeSet::from([clip.id.clone()]);
    ids.extend(clip.processing.iter().map(|v| v.id.clone()));
    if let ClipContent::Audio { warp, .. } = &clip.content {
        ids.extend(warp.markers.iter().map(|v| v.id.clone()));
    }
    let map = zuordnung(p, &ids)?;
    let mut neu = clip.clone();
    umsetzen(&mut neu.id, &map);
    for process in &mut neu.processing {
        umsetzen(&mut process.id, &map);
    }
    if let ClipContent::Audio { warp, .. } = &mut neu.content {
        for marker in &mut warp.markers {
            umsetzen(&mut marker.id, &map);
        }
    }
    Ok(neu)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::bearbeitung::{Strukturwunsch, strukturieren};
    use crate::projekt::planung::{BlockPlanner, CallbackData, CallbackPayload, compile_project};
    use crate::projekt::{MusicalTime, navigation};
    fn id(s: &str) -> ObjectId {
        ObjectId(s.into())
    }

    #[test]
    fn musterkopie_nimmt_schleifenvermerk_und_eigenen_klang_mit() {
        let mut p = navigation::tests::testprojekt();
        p.extensions.insert(
            "fahrtschleifen".into(),
            serde_json::json!({"lane": 960, "gibt-es-nicht": 480}),
        );
        let verdeckt = serde_json::to_value(&p.automation[0]).unwrap();
        p.extensions.insert(
            "fahrtVorher".into(),
            serde_json::json!({"lane": verdeckt.clone()}),
        );
        let klang = serde_json::json!({"geraete": {"g": {"spuren": {"s": {"werte": {}, "pegelDb": -6.0}}}}});
        p.extensions.insert(
            "musterKlang".into(),
            serde_json::json!({"version": 1, "muster": {"muster": klang}}),
        );
        let neu = muster_kopieren(&mut p, &id("muster")).unwrap();
        let bahn = p
            .patterns
            .iter()
            .find(|m| m.id == neu)
            .unwrap()
            .automation_ids[0]
            .clone();
        assert_ne!(bahn, id("lane"));
        let mut soll = serde_json::json!({"lane": 960});
        soll[bahn.0.as_str()] = serde_json::json!(960);
        assert_eq!(p.extensions["fahrtschleifen"], soll);
        assert_eq!(p.extensions["fahrtVorher"][bahn.0.as_str()], verdeckt);
        assert_eq!(p.extensions["musterKlang"]["muster"][neu.0.as_str()], klang);
        assert_eq!(p.extensions["musterKlang"]["muster"]["muster"], klang);
        // Ohne Vermerk und ohne Klang je Muster entsteht keiner von beiden.
        let mut leer = navigation::tests::testprojekt();
        muster_kopieren(&mut leer, &id("muster")).unwrap();
        assert!(!leer.extensions.contains_key("fahrtschleifen"));
        assert!(!leer.extensions.contains_key("musterKlang"));
    }

    #[test]
    fn tiefe_kopie_behaelt_marker_regionen_und_loest_musterrelationen() {
        let mut p = navigation::tests::testprojekt();
        p.arrangements[2].markers[0].id = ObjectId("a".repeat(200));
        let original = p.clone();
        let kopie = arrangement_kopieren(&mut p, &id("mitte"), 0).unwrap();
        p.validate().unwrap();
        assert_ne!(kopie.arrangement, id("mitte"));
        assert!(kopie.ids.values().all(ObjectId::valid));
        let innen = p
            .arrangements
            .iter()
            .find(|a| a.id == kopie.ids[&id("innen")])
            .unwrap();
        assert_eq!(
            innen.markers[0].name,
            original.arrangements[2].markers[0].name
        );
        assert_eq!(innen.markers[0].at, MusicalTime::ticks(500));
        assert_ne!(innen.markers[0].id, original.arrangements[2].markers[0].id);
        assert_eq!(innen.regions[0].start, MusicalTime::ticks(100));
        assert_eq!(innen.regions[0].end, MusicalTime::ticks(1000));
        assert_ne!(innen.regions[0].id, id("region"));
        let muster_id = kopie.ids[&id("muster")].clone();
        let muster = p.patterns.iter_mut().find(|m| m.id == muster_id).unwrap();
        assert_eq!(muster.notes[0].track_id, kopie.ids[&id("instrument")]);
        assert_ne!(muster.notes[0].id, id("note"));
        assert_eq!(muster.automation_ids, vec![kopie.ids[&id("lane")].clone()]);
        muster.notes[0].pitch = 72;
        let lane = p
            .automation
            .iter()
            .find(|a| a.id == kopie.ids[&id("lane")])
            .unwrap();
        assert_eq!(lane.target_id, kopie.ids[&id("instrument")]);
        assert_eq!(lane.points[0].id, kopie.ids[&id("punkt")]);
        let audio = p
            .clips
            .iter()
            .find(|c| c.id == kopie.ids[&id("audioclip")])
            .unwrap();
        assert_eq!(audio.processing[0].id, kopie.ids[&id("prozess")]);
        let ClipContent::Audio {
            source_id, warp, ..
        } = &audio.content
        else {
            panic!("Audio bleibt Audio");
        };
        assert_eq!(source_id, &id("quelle"));
        assert_eq!(warp.markers[0].id, kopie.ids[&id("warp")]);
        assert_eq!(
            p.sources, original.sources,
            "Audiodateien werden weder ersetzt noch verdoppelt"
        );
        assert_eq!(
            p.patterns[0], original.patterns[0],
            "Kopie aendert kein Originalmuster"
        );
        assert_eq!(
            p.arrangements[2], original.arrangements[2],
            "Originalmarkierungen bleiben"
        );
        for clip_id in ["gruppe", "geschwister"] {
            let c = p
                .clips
                .iter()
                .find(|c| c.id == kopie.ids[&id(clip_id)])
                .unwrap();
            assert!(
                matches!(&c.content, ClipContent::Arrangement { arrangement_id, .. } if arrangement_id == &kopie.ids[&id("innen")]),
                "interne Verknuepfung ist erhalten, extern geloest"
            );
        }
    }

    fn ereignisse(p: &Project) -> Vec<(u32, String, String)> {
        ereignisse_mit(p, 256)
    }

    /// Dasselbe mit waehlbarem Platz: Ein Block vergroessert seine Kapazitaet
    /// nie still, und drei Stufen mit Wiederholungen planen mehr Ereignisse.
    fn ereignisse_mit(p: &Project, platz: usize) -> Vec<(u32, String, String)> {
        let plan = compile_project(p, 48_000).unwrap();
        let mut planner = BlockPlanner::new(plan.global_arrangement).unwrap();
        let mut payload = CallbackPayload::with_capacity(platz);
        planner.plan_block(0, 1_000_000, &mut payload).unwrap();
        payload
            .events()
            .iter()
            .map(|e| {
                let data = match e.data {
                    CallbackData::Note {
                        pitch,
                        velocity,
                        release_velocity,
                        mode,
                        ..
                    } => format!("note:{pitch}:{velocity}:{release_velocity}:{mode:?}"),
                    CallbackData::Clip {
                        kind,
                        source_frame,
                        gain,
                        ..
                    } => format!("clip:{kind:?}:{source_frame}:{gain:?}"),
                    CallbackData::Automation { value, .. } => format!("auto:{value:?}"),
                    CallbackData::Fahrt {
                        kurve,
                        frames,
                        von,
                        bis,
                        t0,
                        t1,
                        ..
                    } => format!("fahrt:{kurve}:{frames}:{von:?}:{bis:?}:{t0:?}:{t1:?}"),
                    CallbackData::Pattern { .. } => "pattern".into(),
                    CallbackData::Klang { platz } => format!("klang:{platz}"),
                    CallbackData::Tempo { bpm } => format!("tempo:{bpm:?}"),
                    CallbackData::Reset { reason } => format!("reset:{reason:?}"),
                };
                (e.sample_offset, format!("{:?}", e.kind), data)
            })
            .collect()
    }

    #[test]
    fn entkoppeln_behaelt_ereignisse_und_loest_geteilte_geschwister() {
        let alt = navigation::tests::testprojekt();
        let mut p = alt.clone();
        let pfad = vec![
            navigation::Instanzschritt {
                clip: id("aussen"),
                wiederholung: 1,
            },
            navigation::Instanzschritt {
                clip: id("gruppe"),
                wiederholung: 0,
            },
        ];
        let (_, neuer_pfad) = strukturieren(&mut p, &Strukturwunsch::Entkoppeln { pfad }).unwrap();
        assert_eq!(
            ereignisse(&alt),
            ereignisse(&p),
            "Entkoppeln veraendert keine geplanten Zeiten, Pegel oder Noten"
        );
        let sicht = navigation::ebene(&p, &neuer_pfad.unwrap()).unwrap();
        let selected = sicht.arrangement.id.clone();
        let aussen = &p.clips[0];
        let ClipContent::Arrangement {
            arrangement_id: mitte,
            ..
        } = &aussen.content
        else {
            panic!();
        };
        let geschwister = p
            .clips
            .iter()
            .find(|c| &c.arrangement_id == mitte && c.name == "geschwister")
            .unwrap();
        assert!(
            matches!(&geschwister.content, ClipContent::Arrangement { arrangement_id, .. } if arrangement_id != &selected)
        );
        assert_eq!(p.clips[0].start, alt.clips[0].start);
        assert_eq!(p.clips[0].duration, alt.clips[0].duration);
        assert_eq!(p.clips[0].fades, alt.clips[0].fades);
    }

    fn schritt(clip: ObjectId, wiederholung: u32) -> navigation::Instanzschritt {
        navigation::Instanzschritt { clip, wiederholung }
    }

    /// Ein zweiter Verweis aus der Wurzel auf „mitte“ (Tick 12 000 bis 18 000).
    fn zweiter_verweis(p: &mut Project) {
        let mut zweiter = p.clips[0].clone();
        zweiter.id = id("aussen2");
        zweiter.name = "aussen2".into();
        zweiter.start = MusicalTime::ticks(12_000);
        zweiter.duration = MusicalTime::ticks(6000);
        zweiter.content = ClipContent::Arrangement {
            arrangement_id: id("mitte"),
            offset: MusicalTime::ZERO,
            repeats: 1,
        };
        p.clips.push(zweiter);
    }

    /// Zwei Verweise auf „mitte“, darin ein Abschnittsclip auf „innen“ — der
    /// gewoehnliche Fall ohne Geschwister.
    fn zwei_verweise_ohne_geschwister() -> Project {
        let mut p = navigation::tests::testprojekt();
        p.clips.retain(|c| c.id != id("geschwister"));
        zweiter_verweis(&mut p);
        p.validate().expect("Nachstellfall gueltig");
        p
    }

    /// Die Abschnitte, zu denen von der Wurzel kein Weg fuehrt.
    fn ohne_weg(p: &Project) -> Vec<ObjectId> {
        let erreichbar = navigation::erreichbare_arrangements(p);
        p.arrangements
            .iter()
            .filter(|a| !erreichbar.contains(&a.id))
            .map(|a| a.id.clone())
            .collect()
    }

    /// Was die Ansicht als „n Verweise auf diese Quelle“ fuer den Audioclip der Ebene nennt.
    fn verweise_der_ansicht(p: &Project, pfad: &[navigation::Instanzschritt]) -> usize {
        navigation::ebene(p, pfad)
            .unwrap()
            .clips
            .iter()
            .find(|c| c.quellart == "audio")
            .expect("die Ebene hat einen Audioclip")
            .direkte_verweise
    }

    fn alter_weg(p: &mut Project, pfad: &[ObjectId]) -> Vec<ObjectId> {
        let mut pfad = pfad.to_vec();
        for index in 0..pfad.len() {
            let clip_id = pfad[index].clone();
            let quelle = match &p.clips.iter().find(|c| c.id == clip_id).unwrap().content {
                ClipContent::Arrangement { arrangement_id, .. } => arrangement_id.clone(),
                _ => panic!("kein Abschnitt"),
            };
            let kopie = arrangement_kopieren(p, &quelle, 0).unwrap();
            let clip = p.clips.iter_mut().find(|c| c.id == clip_id).unwrap();
            if let ClipContent::Arrangement { arrangement_id, .. } = &mut clip.content {
                *arrangement_id = kopie.arrangement.clone();
            }
            for spaeter in &mut pfad[index + 1..] {
                let neu = kopie.ids[&*spaeter].clone();
                *spaeter = neu;
            }
        }
        pfad
    }

    #[test]
    fn entkoppeln_laesst_keinen_abschnitt_ohne_weg_zurueck() {
        let alt = zwei_verweise_ohne_geschwister();
        assert!(ohne_weg(&alt).is_empty(), "vorher liegt nichts herum");
        let gewaehlt = vec![schritt(id("aussen2"), 0), schritt(id("gruppe"), 0)];
        assert_eq!(verweise_der_ansicht(&alt, &gewaehlt), 1);

        let mut wie_bisher = alt.clone();
        let alter_pfad = alter_weg(&mut wie_bisher, &[id("aussen2"), id("gruppe")]);
        wie_bisher.validate().unwrap();
        assert_eq!(
            ohne_weg(&wie_bisher).len(),
            1,
            "der Gegenentwurf laesst genau eine Kopie ohne Weg liegen"
        );
        assert_eq!(wie_bisher.arrangements.len(), alt.arrangements.len() + 3);
        assert_eq!(wie_bisher.clips.len(), alt.clips.len() + 5);
        // Auch ein Dokument, das so eine Kopie schon traegt, wird richtig
        // gezaehlt: drei Audioclips zeigen auf die Datei, zwei sind erreichbar.
        let auf_die_datei = wie_bisher
            .clips
            .iter()
            .filter(|c| matches!(&c.content, ClipContent::Audio { source_id, .. } if source_id == &id("quelle")))
            .count();
        assert_eq!(auf_die_datei, 3);
        let alter_pfad = vec![
            schritt(alter_pfad[0].clone(), 0),
            schritt(alter_pfad[1].clone(), 0),
        ];
        assert_eq!(
            verweise_der_ansicht(&wie_bisher, &alter_pfad),
            2,
            "die liegengebliebene Kopie ist kein Verweis"
        );

        let mut p = alt.clone();
        let (satz, neuer_pfad) = strukturieren(
            &mut p,
            &Strukturwunsch::Entkoppeln {
                pfad: gewaehlt.clone(),
            },
        )
        .unwrap();
        let neuer_pfad = neuer_pfad.unwrap();
        assert!(satz.contains("gemacht"), "{satz}");
        assert_eq!(
            ohne_weg(&p),
            Vec::<ObjectId>::new(),
            "nach dem Loesen fuehrt zu jedem Abschnitt ein Weg von der Wurzel"
        );
        assert_eq!(
            p.arrangements.len(),
            alt.arrangements.len() + 2,
            "zwei neue Abschnitte: die Kopie von mitte und die von innen"
        );
        assert_eq!(
            p.clips.len(),
            alt.clips.len() + 3,
            "drei neue Clips: gruppe, patternclip und audioclip der Kopie"
        );
        assert_eq!(
            verweise_der_ansicht(&p, &neuer_pfad),
            2,
            "Original und eigenstaendige Kopie"
        );
        // Die geloeste Instanz teilt nichts mehr, die andere behaelt das Gemeinsame.
        let geloest = navigation::ebene(&p, &neuer_pfad).unwrap();
        assert!(!geloest.instanz_geteilt);
        assert_ne!(geloest.arrangement.id, id("innen"));
        let andere =
            navigation::ebene(&p, &[schritt(id("aussen"), 0), schritt(id("gruppe"), 0)]).unwrap();
        assert_eq!(andere.arrangement.id, id("innen"));
        assert_eq!(p.sources, alt.sources, "die Audioquelle wird nicht kopiert");
        assert_eq!(
            ereignisse(&alt),
            ereignisse(&p),
            "der Klang bleibt derselbe"
        );
    }

    #[test]
    fn entkoppeln_kopiert_nichts_wenn_niemand_mitbenutzt() {
        // Ein einziger Verweis auf „mitte“ (mit zwei Wiederholungen), ein
        // einziger auf „innen“: Der Pfad ist schon eigenstaendig.
        let mut alt = navigation::tests::testprojekt();
        alt.clips.retain(|c| c.id != id("geschwister"));
        alt.validate().unwrap();
        let pfad = vec![schritt(id("aussen"), 1), schritt(id("gruppe"), 0)];

        let mut wie_bisher = alt.clone();
        alter_weg(&mut wie_bisher, &[id("aussen"), id("gruppe")]);
        wie_bisher.validate().unwrap();
        assert_eq!(ohne_weg(&wie_bisher).len(), 3);

        let mut p = alt.clone();
        let (satz, neuer_pfad) =
            strukturieren(&mut p, &Strukturwunsch::Entkoppeln { pfad: pfad.clone() }).unwrap();
        assert_eq!(neuer_pfad.unwrap(), pfad, "keine Kennung aendert sich");
        assert!(satz.contains("schon eigenst"), "{satz}");
        let mut erwartet = alt.clone();
        erwartet.edit_revision += 1;
        assert_eq!(p, erwartet, "am Dokument aendert sich nur die Revision");
    }

    /// Tiefe drei, gebaut mit den Taten der Engine selbst: Der Clip „aussen“
    /// wird ein Abschnitt („Dach“), und das Dach bekommt eine verknuepfte
    /// Wiederholung. Wurzel → Dach → mitte → innen; das Dach teilen sich zwei
    /// Clips der Wurzel, „mitte“ gehoert allein „aussen“, „innen“ teilen sich
    /// „gruppe“ und „geschwister“. Zurueck kommt der erste Clip auf das Dach.
    fn drei_stufen() -> (Project, ObjectId) {
        let mut p = navigation::tests::testprojekt();
        strukturieren(
            &mut p,
            &Strukturwunsch::Gruppieren {
                clips: vec![id("aussen")],
                name: "Dach".into(),
            },
        )
        .expect("ein Abschnittsclip laesst sich gruppieren");
        let wurzel = p.root_arrangement_id.clone();
        let dach = p
            .clips
            .iter()
            .find(|c| c.arrangement_id == wurzel)
            .expect("in der Wurzel liegt der Clip auf das Dach")
            .id
            .clone();
        strukturieren(
            &mut p,
            &Strukturwunsch::Verknuepfen {
                clip: dach.clone(),
                start: MusicalTime::ticks(12_000),
            },
        )
        .expect("das Dach laesst sich verknuepft wiederholen");
        p.validate().expect("drei Stufen gueltig");
        (p, dach)
    }

    /// Wie viele Clips mit einem Weg von der Wurzel zeigen auf die Quelle
    /// dieses Abschnittsclips — er selbst eingeschlossen?
    fn mitbenutzer(p: &Project, clip: &ObjectId) -> usize {
        let quelle = match &p.clips.iter().find(|c| &c.id == clip).unwrap().content {
            ClipContent::Arrangement { arrangement_id, .. } => arrangement_id.clone(),
            _ => panic!("kein Abschnitt"),
        };
        let erreichbar = navigation::erreichbare_arrangements(p);
        p.clips
            .iter()
            .filter(|c| erreichbar.contains(&c.arrangement_id))
            .filter(|c| {
                matches!(&c.content, ClipContent::Arrangement { arrangement_id, .. } if arrangement_id == &quelle)
            })
            .count()
    }

    /// Tiefe drei, mit der Mischung, die die Schleife am meisten fordert.
    #[test]
    fn entkoppeln_ueber_drei_stufen_laesst_keinen_abschnitt_ohne_weg_zurueck() {
        let (alt, dach) = drei_stufen();
        assert!(ohne_weg(&alt).is_empty(), "vorher liegt nichts herum");
        let gewaehlt = vec![
            schritt(dach.clone(), 0),
            schritt(id("aussen"), 1),
            schritt(id("gruppe"), 0),
        ];
        navigation::ebene(&alt, &gewaehlt).expect("der Pfad ueber drei Stufen gilt");
        assert_eq!(
            [
                mitbenutzer(&alt, &dach),
                mitbenutzer(&alt, &id("aussen")),
                mitbenutzer(&alt, &id("gruppe")),
            ],
            [2, 1, 2],
            "Ausgangslage: Stufe 0 und Stufe 2 sind geteilt, Stufe 1 nicht"
        );

        let mut wie_bisher = alt.clone();
        alter_weg(&mut wie_bisher, &[dach.clone(), id("aussen"), id("gruppe")]);
        wie_bisher.validate().unwrap();
        assert_eq!(
            ohne_weg(&wie_bisher).len(),
            2,
            "der Gegenentwurf laesst zwei Kopien ohne Weg liegen"
        );
        assert_eq!(wie_bisher.arrangements.len(), alt.arrangements.len() + 6);
        assert_eq!(wie_bisher.clips.len(), alt.clips.len() + 11);

        let mut p = alt.clone();
        let (satz, neuer_pfad) = strukturieren(
            &mut p,
            &Strukturwunsch::Entkoppeln {
                pfad: gewaehlt.clone(),
            },
        )
        .unwrap();
        let neuer_pfad = neuer_pfad.unwrap();
        p.validate().expect("das geloeste Dokument ist gueltig");
        assert!(satz.contains("gemacht"), "{satz}");
        assert_eq!(
            ohne_weg(&p),
            Vec::<ObjectId>::new(),
            "auch ueber drei Stufen fuehrt zu jedem Abschnitt ein Weg von der Wurzel"
        );
        assert_eq!(
            p.arrangements.len(),
            alt.arrangements.len() + 4,
            "vier neue Abschnitte: die Kopie von Dach, mitte und innen, dazu die eigene Quelle von gruppe"
        );
        assert_eq!(
            p.clips.len(),
            alt.clips.len() + 7,
            "sieben neue Clips: fuenf der Dachkopie, zwei der eigenen Quelle"
        );
        assert_eq!(
            neuer_pfad[0].clip, dach,
            "der Clip der Wurzel behaelt seine Kennung"
        );
        assert_ne!(neuer_pfad[1].clip, id("aussen"), "darunter liegt die Kopie");
        // Entlang des geloesten Pfads benutzt keine Quelle mehr ein zweiter Clip.
        let geloest = navigation::ebene(&p, &neuer_pfad).unwrap();
        assert_ne!(geloest.arrangement.id, id("innen"));
        assert_eq!(
            neuer_pfad
                .iter()
                .map(|s| mitbenutzer(&p, &s.clip))
                .collect::<Vec<_>>(),
            vec![1, 1, 1],
            "jede Stufe des geloesten Pfads hat ihre Quelle fuer sich"
        );
        // Die verknuepfte Wiederholung des Dachs behaelt das Gemeinsame.
        let zweites_dach = p
            .clips
            .iter()
            .find(|c| c.arrangement_id == p.root_arrangement_id && c.id != dach)
            .expect("die verknuepfte Wiederholung liegt in der Wurzel")
            .id
            .clone();
        let andere = navigation::ebene(
            &p,
            &[
                schritt(zweites_dach, 0),
                schritt(id("aussen"), 1),
                schritt(id("gruppe"), 0),
            ],
        )
        .unwrap();
        assert_eq!(andere.arrangement.id, id("innen"));
        assert_eq!(
            mitbenutzer(&p, &id("gruppe")),
            2,
            "gruppe und geschwister teilen dort weiter"
        );
        assert_eq!(p.sources, alt.sources, "die Audioquelle wird nicht kopiert");
        // Als Menge verglichen: Was gleichzeitig faellt, darf in anderer
        // Reihenfolge geplant sein — die Kopien stehen hinten im Dokument.
        let mut vorher = ereignisse_mit(&alt, 4096);
        let mut nachher = ereignisse_mit(&p, 4096);
        assert!(!vorher.is_empty(), "verglichen wird nicht leer gegen leer");
        vorher.sort();
        nachher.sort();
        assert_eq!(vorher, nachher, "der Klang bleibt derselbe");
    }

    #[test]
    fn budgetabsage_laesst_dokument_unveraendert() {
        let mut p = navigation::tests::testprojekt();
        let template = p.clips[4].clone();
        zweiter_verweis(&mut p);
        while p.clips.len() < MAX_CLIPS {
            let mut c = template.clone();
            c.id = id(&format!("budget:{}", p.clips.len()));
            c.arrangement_id = p.root_arrangement_id.clone();
            c.track_id = id("aussen-spur");
            c.processing.clear();
            if let ClipContent::Audio { warp, .. } = &mut c.content {
                warp.markers.clear();
            }
            p.clips.push(c);
        }
        p.validate().unwrap();
        let alt = p.clone();
        let pfad = vec![navigation::Instanzschritt {
            clip: id("aussen"),
            wiederholung: 0,
        }];
        let absage = strukturieren(&mut p, &Strukturwunsch::Entkoppeln { pfad }).unwrap_err();
        assert!(
            absage.message.contains("Clips"),
            "die Absage nennt das Budget, nicht etwas anderes: {}",
            absage.message
        );
        assert_eq!(
            p, alt,
            "auch Revision und IDs bleiben bei Absage unveraendert"
        );
    }
    #[test]
    fn neue_notenids_behalten_lexikografische_quellreihenfolge() {
        let mut p = navigation::tests::testprojekt();
        let template = p.patterns[0].notes[0].clone();
        for n in 0..15 {
            let mut note = template.clone();
            note.id = id(&format!("note:{n:02}"));
            p.patterns[0].notes.push(note);
        }
        let kopie = arrangement_kopieren(&mut p, &id("mitte"), 0).unwrap();
        let mut vorher: Vec<_> = p.patterns[0].notes.iter().map(|n| n.id.clone()).collect();
        vorher.sort();
        let nachher: Vec<_> = vorher.iter().map(|id| kopie.ids[id].clone()).collect();
        let mut sortiert = nachher.clone();
        sortiert.sort();
        assert_eq!(
            nachher, sortiert,
            "auch ueber Ziffernwechsel bleibt die Reihenfolge fuer Voice-Stealing gleich"
        );
    }
}
