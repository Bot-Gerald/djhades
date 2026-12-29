//! Import boundary for Schnitt v1/v2, saved patterns and a captured legacy
//! session. The full original JSON is retained alongside the migrated objects.
//! No file is modified by migration; IDs derive from the supplied stable file
//! identity, never from collection order after migration or from a display name.

use super::*;
use serde_json::json;

mod analyseherkunft;
mod pattern_bank;

#[derive(Debug)]
pub struct MigrationOutcome {
    pub project: Project,
    pub notices: Vec<String>,
}

pub fn decode(text: &str, identity: &str) -> Result<Project, String> {
    decode_with_notices(text, identity).map(|outcome| outcome.project)
}

pub fn decode_with_notices(text: &str, identity: &str) -> Result<MigrationOutcome, String> {
    let text = text.strip_prefix('\u{feff}').unwrap_or(text);
    // Der direkte Weg fuer kanonische Dokumente. Ein Kopf liest nur `schema`, `schemaVersion` und die unbekannten
    // Oberfelder, und das Modell entsteht direkt aus dem Text.
    if let Some(outcome) = kanonisch_direkt(text) {
        return Ok(outcome);
    }
    let value: Value =
        serde_json::from_str(text).map_err(|e| format!("Projekt-JSON ist beschaedigt: {e}"))?;
    migrate_with_notices(&value, identity)
}

/// Die Oberfelder, die das Modell kennt. Was sonst oben im Dokument steht, bleibt unter `unmappedDocument` erhalten.
const CURRENT_FIELDS: &[&str] = &[
    "schema",
    "schemaVersion",
    "id",
    "name",
    "editRevision",
    "ppq",
    "tempo",
    "meters",
    "decks",
    "globalSequencer",
    "sources",
    "tracks",
    "patterns",
    "clips",
    "arrangements",
    "rootArrangementId",
    "routes",
    "automation",
    "mixer",
    "sync",
    "master",
    "devicePreferences",
    "analyses",
    "legacy",
    "extensions",
];

/// Ein Antwortfeld des Spiegels `/seq-projekt`, nie Teil des Dokuments.
const NUR_ANTWORT: &str = "klangHerkunft";

/// Der Kopf eines Dokuments: `schema`, `schemaVersion` (wie sie dastehen, auch `null`) und die Oberfelder, die das
/// Modell nicht kennt. Bekannte Felder werden ueberlesen, ohne einen Baum zu bauen. Ein doppeltes Oberfeld ist eine
/// Absage: Der Baum nimmt dort das letzte, und der Weg ueber den Baum soll entscheiden.
struct Kopf {
    schema: Option<Value>,
    schema_version: Option<Value>,
    unbekannt: serde_json::Map<String, Value>,
}

impl<'de> serde::Deserialize<'de> for Kopf {
    fn deserialize<D: serde::Deserializer<'de>>(leser: D) -> Result<Self, D::Error> {
        struct Besucher;
        impl<'de> serde::de::Visitor<'de> for Besucher {
            type Value = Kopf;
            fn expecting(&self, f: &mut std::fmt::Formatter) -> std::fmt::Result {
                f.write_str("ein Projektobjekt")
            }
            fn visit_map<A: serde::de::MapAccess<'de>>(self, mut map: A) -> Result<Kopf, A::Error> {
                let mut kopf = Kopf {
                    schema: None,
                    schema_version: None,
                    unbekannt: serde_json::Map::new(),
                };
                let mut gesehen: std::collections::HashSet<String> =
                    std::collections::HashSet::new();
                while let Some(schluessel) = map.next_key::<String>()? {
                    if !gesehen.insert(schluessel.clone()) {
                        return Err(serde::de::Error::custom("doppeltes Oberfeld"));
                    }
                    match schluessel.as_str() {
                        "schema" => kopf.schema = Some(map.next_value()?),
                        "schemaVersion" => kopf.schema_version = Some(map.next_value()?),
                        bekannt if CURRENT_FIELDS.contains(&bekannt) || bekannt == NUR_ANTWORT => {
                            map.next_value::<serde::de::IgnoredAny>()?;
                        }
                        _ => {
                            let wert: Value = map.next_value()?;
                            kopf.unbekannt.insert(schluessel, wert);
                        }
                    }
                }
                Ok(kopf)
            }
        }
        leser.deserialize_map(Besucher)
    }
}

/// Ob ein Dokument eine Version traegt, die diese Engine liest.
fn version_gelesen(schema: Option<&Value>, version: Option<&Value>) -> bool {
    schema.and_then(Value::as_str) == Some(SCHEMA)
        && version.and_then(Value::as_u64).is_some_and(|v| {
            (u64::from(SCHEMA_VERSION)..=u64::from(SCHEMA_VERSION_MAX)).contains(&v)
        })
}

/// `None` heisst: den Weg ueber den Baum nehmen (kein Objekt, Altformat, fremde Version, doppelte Felder, ein
/// Fehler beim Lesen oder Pruefen).
pub(super) fn kanonisch_direkt(text: &str) -> Option<MigrationOutcome> {
    if !text.trim_start().starts_with('{') {
        return None;
    }
    let kopf: Kopf = serde_json::from_str(text).ok()?;
    if !version_gelesen(kopf.schema.as_ref(), kopf.schema_version.as_ref()) {
        return None;
    }
    let mut project: Project = serde_json::from_str(text).ok()?;
    if !kopf.unbekannt.is_empty() {
        project
            .extensions
            .insert("unmappedDocument".into(), Value::Object(kopf.unbekannt));
    }
    pattern_bank::promote(&mut project);
    project.validate().ok()?;
    let notices = super::seq_freeze::veraltet(&project);
    Some(MigrationOutcome { project, notices })
}

/// Liest ein Dokument, das diese Engine eben selbst dargestellt hat, wie ein Laden der Datei es täte: aus dem Text ins
/// Modell, dann der Umzug der alten Musterbank. Ohne Kopf- und Modellprüfung; beides hat der Schreiber vor dem
/// Darstellen getan, und unbekannte Oberfelder schreibt er nie.
pub(super) fn geschriebenes_lesen(text: &str) -> Result<Project, String> {
    let mut project: Project = serde_json::from_str(text).map_err(|e| e.to_string())?;
    pattern_bank::promote(&mut project);
    Ok(project)
}

/// `#[cfg(test)]`: Der Betriebsweg geht über `decode_with_notices`
/// (`projekt/ablage.rs`); diese Kurzform ohne Hinweise hat ausser den Tests keinen
/// Aufrufer.
#[cfg(test)]
pub fn migrate(value: &Value, identity: &str) -> Result<Project, String> {
    migrate_with_notices(value, identity).map(|outcome| outcome.project)
}

pub fn migrate_with_notices(value: &Value, identity: &str) -> Result<MigrationOutcome, String> {
    if value.get("schema").is_some() || value.get("schemaVersion").is_some() {
        // Version 3 und 4 sind dasselbe Modell: 4 kennzeichnet nur, dass das Dokument
        // Inhalte trägt, die ein Leser von Version 3 nicht versteht (mehr als 32 Stimmen
        // je Besitzer, Freeze-Quellen).
        if !version_gelesen(value.get("schema"), value.get("schemaVersion")) {
            return Err(
                "Diese Projektversion wird noch nicht unterstuetzt; Originaldatei bleibt erhalten"
                    .into(),
            );
        }
        let mut project: Project = <Project as serde::Deserialize>::deserialize(value)
            .map_err(|e| format!("Projektbestandteil ist ungueltig: {e}"))?;
        // Serde may normalise the textual representation of otherwise equal floating-point
        // values. Comparing the complete re-serialised value would therefore treat valid
        // documents as unknown and recursively store another copy of the whole project in
        // `extensions` after every load.
        let unknown: serde_json::Map<String, Value> = value
            .as_object()
            .into_iter()
            .flatten()
            .filter(|(key, _)| !CURRENT_FIELDS.contains(&key.as_str()))
            // Ein Antwortfeld des Spiegels `/seq-projekt`, nie Teil des Dokuments: Wer einen
            // Abzug als Projekt schreibt, legt es nicht ab.
            .filter(|(key, _)| key.as_str() != NUR_ANTWORT)
            .map(|(key, value)| (key.clone(), value.clone()))
            .collect();
        if !unknown.is_empty() {
            project
                .extensions
                .insert("unmappedDocument".into(), Value::Object(unknown));
        }
        pattern_bank::promote(&mut project);
        project.validate()?;
        let notices = super::seq_freeze::veraltet(&project);
        return Ok(MigrationOutcome { project, notices });
    }
    let mut project = Project::with_id(
        ObjectId(format!("project:legacy:{:016x}", digest(identity))),
        text(value, "name", identity).into(),
    );
    project.master.mode = MasterMode::Legacy;
    let mut notices = Vec::new();
    // Der Rohstand der Clips, die die Schnittsicht nicht annimmt: Er steht schon im Original
    // (`hades-pre-project-v3`), aber dort findet ihn niemand — hier bekommt er seinen eigenen
    // Eintrag, den die Sicht zeigt und ein Sichern nicht löscht.
    let mut repair: Vec<Value> = Vec::new();
    let recognized = if value.get("spuren").is_some() && value.get("clips").is_some() {
        repair = import_cut(&mut project, value, &mut notices)?.resolve(Vec::new());
        true
    } else if value.is_array() {
        import_library(&mut project, value, &mut notices)?;
        true
    } else if value.get("muster").is_some() && value.get("bpm").is_some() {
        import_global(&mut project, value, &mut notices)?;
        true
    } else if value.is_object()
        && [
            "schnitt",
            "decks",
            "sequenzer",
            "muster",
            "einstellungen",
            "mischung",
        ]
        .iter()
        .any(|key| value.get(key).is_some())
    {
        if let Some(cut) = value.get("schnitt").filter(|v| !v.is_null()) {
            repair = import_cut(&mut project, cut, &mut notices)?.resolve(Vec::new());
        }
        if let Some(mixture) = value.get("mischung") {
            import_mixture(&mut project, mixture, &mut notices);
        }
        if let Some(decks) = value.get("decks") {
            import_decks(&mut project, decks, &mut notices)?;
        }
        if let Some(seq) = value.get("sequenzer").filter(|v| !v.is_null()) {
            import_global(&mut project, seq, &mut notices)?;
        }
        if let Some(patterns) = value.get("muster") {
            import_library(&mut project, patterns, &mut notices)?;
        }
        if let Some(settings) = value.get("einstellungen") {
            project.device_preferences = parameters(settings);
        }
        true
    } else {
        false
    };
    if !recognized {
        return Err("Datei ist kein bekanntes Schnitt-, Muster- oder Sitzungsprojekt".into());
    }
    project.legacy.push(LegacyDocument {
        kind: "hades-pre-project-v3".into(),
        identity: identity.into(),
        content: value.clone(),
        notices: notices.clone(),
    });
    // Hinter dem Original, nie davor: `legacy[0]` bleibt der Rohstand der Migration.
    cut_repair_store(&mut project.legacy, repair, identity);
    project.validate()?;
    Ok(MigrationOutcome { project, notices })
}

/// Projects the shared model into the established Schnitt-v2 view. This is a
/// transition boundary: the view sees only root-arrangement audio tracks,
/// while deck, mixer, pattern and routing state remains owned by `Project`.
pub fn export_cut_v2(project: &Project) -> Result<Value, String> {
    let tempo = project.tempo.0.first().map_or(120.0, |p| p.bpm);
    let uhr = crate::projekt::schnittuhr::SchnittUhr::neu(tempo, Some(&project.tempo))?;
    let arrangement = project
        .arrangements
        .iter()
        .find(|arrangement| arrangement.id == project.root_arrangement_id)
        .ok_or("Hauptarrangement fehlt")?;
    let audio_tracks: Vec<&Track> = arrangement
        .track_ids
        .iter()
        .filter_map(|id| project.tracks.iter().find(|track| &track.id == id))
        .filter(|track| track.deck_id.is_none() && matches!(&track.content, TrackContent::Audio))
        .collect();
    let track_index: std::collections::HashMap<&ObjectId, usize> = audio_tracks
        .iter()
        .enumerate()
        .map(|(index, track)| (&track.id, index))
        .collect();
    let tracks: Vec<Value> = audio_tracks
        .iter()
        .map(|track| {
            let mut row = json!({
                "name": track.name,
                "farbe": track.color,
                "hoehe": track.height,
                "db": track.channel.gain_db,
                "pan": track.channel.pan,
                "stumm": track.channel.mute,
                "solo": track.channel.solo,
                "kette": {
                    "eq": track.channel.eq,
                    "isolator": track.channel.isolator,
                    "filter": track.channel.filter.position,
                    "guete": track.channel.filter.resonance,
                    "filterTyp": track.channel.filter.kind,
                }
            });
            // Eingefroren steht nur da, wo es wahr ist.
            if project
                .clips
                .iter()
                .any(|clip| clip.track_id == track.id && clip.is_frozen_original())
            {
                row["eingefroren"] = json!(true);
            }
            row
        })
        .collect();
    let mut clips = Vec::new();
    let mut frozen_originals = Vec::new();
    for clip in project
        .clips
        .iter()
        .filter(|clip| clip.arrangement_id == arrangement.id)
    {
        let Some(index) = track_index.get(&clip.track_id) else {
            continue;
        };
        // Die Originale einer eingefrorenen Spur stehen nicht in `clips`: Die Spur klingt nur
        // über ihren Stem, und die Originale liegen voll unter ihm — die Fläche könnte sie nicht
        // halten. Sie stehen in einer eigenen, nicht schreibbaren Liste (`eingefroren`, nach dem
        // Muster von `gruppen`), und `merge_cut_v2` lässt sie liegen, auch wenn die Sicht sie nie
        // zurückschickt.
        if clip.is_frozen_original() {
            frozen_originals.push(json!({ "id": clip.id.0, "spur": index }));
            continue;
        }
        let ClipContent::Audio {
            source_id,
            source_start,
            source_duration,
            warp,
        } = &clip.content
        else {
            continue;
        };
        let source = project
            .sources
            .iter()
            .find(|source| &source.id == source_id)
            .ok_or("Audio-Clip verweist auf fehlende Quelle")?;
        let duration_s = source
            .format
            .as_ref()
            .and_then(|format| {
                format
                    .frames
                    .map(|frames| frames as f64 / f64::from(format.sample_rate))
            })
            .unwrap_or(0.0);
        let grid = source.beatgrid.as_ref();
        let mut row = json!({
            "id": clip.id.0,
            "pfad": source.location,
            "name": clip.name,
            "stumm": clip.muted,
            "farbe": clip.color,
            "spur": index,
            "startTakt": clip.start.quarters() / 4.0,
            "laengeTakte": clip.duration.quarters() / 4.0,
            "quelleStartS": source_start.0,
            "dauerS": duration_s,
            "db": clip.gain_db,
            "einblendTakte": clip.fades.fade_in.quarters() / 4.0,
            "ausblendTakte": clip.fades.fade_out.quarters() / 4.0,
            "einblendKurve": clip.fades.in_curve,
            "ausblendKurve": clip.fades.out_curve,
            "ankerS": grid.map_or(0.0, |grid| grid.anchor.0),
            "intervallS": grid.map_or(0.0, |grid| grid.interval_seconds),
            "schlaegeJeTakt": grid.map_or(4, |grid| grid.beats_per_bar),
            "ankerAn": true,
            "warp": warp.enabled,
            // Polarität, Zeitlage und Tonhöhe: Die Taten der Pegel-Klappe schreiben sie
            // ins Dokument, die Fläche liest es über diese Sicht zurück.
            "polaritaet": clip.polarity,
            "versatzMs": clip.offset_ms,
            "tonhoeheHalbtoene": clip.pitch_semitones,
            "tonhoeheModus": cut_pitch_mode_name(clip.pitch_mode),
        });
        if let Some((markers, context)) =
            cut_warp_projection(clip, warp, *source_start, *source_duration, &uhr)?
        {
            row["warpMarker"] = json!(markers);
            row["warpKontext"] = json!(context);
        }
        if let SourceOrigin::Derived { parameters, .. } = &source.origin
            && let Some(h) = parameters.get("analyseHerkunft")
        {
            row["analyseHerkunft"] = h.clone();
        }
        clips.push(row);
    }
    // Abschnitte sind in dieser Sicht sichtbar, aber nicht schreibbar. Sie stehen
    // in einer eigenen Liste statt zwischen den Audioclips: `import_cut` liest
    // `clips`, und ein Eintrag ohne `pfad` waere dort ein Reparaturfall.
    let gruppen: Vec<Value> = project
        .clips
        .iter()
        .filter(|clip| clip.arrangement_id == arrangement.id && !clip.is_frozen_original())
        .filter_map(|clip| {
            let ClipContent::Arrangement {
                arrangement_id,
                offset,
                repeats,
            } = &clip.content
            else {
                return None;
            };
            let index = track_index.get(&clip.track_id)?;
            let innen = project
                .arrangements
                .iter()
                .find(|value| &value.id == arrangement_id)?;
            let verknuepft = project
                .clips
                .iter()
                .filter(|andere| {
                    matches!(&andere.content, ClipContent::Arrangement { arrangement_id: id, .. } if id == arrangement_id)
                })
                .count();
            Some(json!({
                "id": clip.id.0,
                "arrangement": arrangement_id.0,
                "name": innen.name,
                "spur": index,
                "startTakt": clip.start.quarters() / 4.0,
                "laengeTakte": clip.duration.quarters() / 4.0,
                "versatzTakte": offset.quarters() / 4.0,
                "wiederholungen": repeats,
                "innenLaengeTakte": innen.length.quarters() / 4.0,
                "innereSpuren": innen.track_ids.len(),
                "innereClips": project.clips.iter().filter(|inner| &inner.arrangement_id == arrangement_id).count(),
                "verknuepft": verknuepft > 1,
            }))
        })
        .collect();
    let clip_aliase = cut_clip_aliase(project, &clips);
    let tempo = project.tempo.0.first().map_or(120.0, |point| point.bpm);
    let mut view = json!({
        "v": 2,
        "tempo": tempo,
        "tempoKarte":project.tempo,
        "gruppen": gruppen,
        "masterDb": project.master.channel.gain_db,
        "spuren": tracks,
        "marken": arrangement.markers.iter().map(|marker| json!({
            "takt": marker.at.quarters() / 4.0,
            "name": marker.name,
        })).collect::<Vec<_>>(),
        "regionen": arrangement.regions.iter().map(|region| json!({
            "vonTakt": region.start.quarters() / 4.0,
            "bisTakt": region.end.quarters() / 4.0,
            "name": region.name,
        })).collect::<Vec<_>>(),
        "clips": clips,
    });
    // Der Rohstand der Clips, die die Sicht nicht annimmt: Das Feld gibt es nur, wenn es etwas
    // zu zeigen gibt.
    let reparatur = cut_repair_held(&project.legacy);
    if !reparatur.is_empty() {
        view["reparatur"] = Value::Array(reparatur);
    }
    if !frozen_originals.is_empty() {
        view["eingefroren"] = Value::Array(frozen_originals);
    }
    if !clip_aliase.is_empty() {
        view["clipAliase"] = Value::Array(clip_aliase);
    }
    if let Some(auftrag) = crate::audio::masterauftrag::gespeicherter_auftrag(project)? {
        view["renderMaster"] = serde_json::to_value(auftrag).map_err(|e| e.to_string())?;
    }
    Ok(view)
}

/// Liefert nur die expliziten v2-Kennungen aus dem bewahrten Altrohstand,
/// deren deterministisch berechnetes Importziel noch genau einmal sichtbar ist.
/// Das ist ein additiver Alias fuer den ersten UI-Reload nach einer Mutation;
/// die kanonische Clipkennung wird dabei nie ersetzt.
fn cut_clip_aliase(project: &Project, sichtbare_clips: &[Value]) -> Vec<Value> {
    let mut passende_legacy = project
        .legacy
        .iter()
        .filter(|document| document.kind == "hades-pre-project-v3");
    let Some(legacy) = passende_legacy.next() else {
        return Vec::new();
    };
    if passende_legacy.next().is_some() {
        // Mehrere mögliche Urquellen liefern keine eindeutige Aussage darüber,
        // welches Altprojekt der Editor gerade abbildet.
        return Vec::new();
    }
    let roh = &legacy.content;
    let schnitt = if roh.get("spuren").is_some() && roh.get("clips").is_some() {
        roh
    } else if let Some(schnitt) = roh.get("schnitt") {
        schnitt
    } else {
        return Vec::new();
    };
    if schnitt.get("v").and_then(Value::as_u64) != Some(2) {
        return Vec::new();
    }
    let Some(clips) = schnitt.get("clips").and_then(Value::as_array) else {
        return Vec::new();
    };
    let mut legacy_anzahl = std::collections::HashMap::<&str, usize>::new();
    for id in clips
        .iter()
        .filter_map(|clip| clip.get("id").and_then(Value::as_str))
    {
        *legacy_anzahl.entry(id).or_default() += 1;
    }
    let mut sichtbar_anzahl = std::collections::HashMap::<&str, usize>::new();
    for id in sichtbare_clips
        .iter()
        .filter_map(|clip| clip.get("id").and_then(Value::as_str))
    {
        *sichtbar_anzahl.entry(id).or_default() += 1;
    }
    clips
        .iter()
        .enumerate()
        .filter_map(|(index, raw)| {
            let legacy_id = raw.get("id").and_then(Value::as_str)?;
            if legacy_anzahl.get(legacy_id) != Some(&1) {
                return None;
            }
            let canonical_id = cut_clip_id(project, raw, index);
            if project
                .clips
                .iter()
                .filter(|clip| clip.id == canonical_id)
                .count()
                != 1
                || sichtbar_anzahl.get(canonical_id.0.as_str()) != Some(&1)
            {
                return None;
            }
            Some(json!({
                "legacyId": legacy_id,
                "canonicalId": canonical_id.0,
            }))
        })
        .collect()
}

/// Ob dieser Clip das Original einer eingefrorenen Spur ist. Der Stem, der an seiner
/// Stelle klingt, trägt keine.
fn is_frozen_original(clip: &Clip) -> bool {
    matches!(clip.content, ClipContent::Audio { .. }) && clip.is_frozen_original()
}

fn preserve_unrepresented_cut_channel(
    existing: &ChannelSettings,
    imported: &mut ChannelSettings,
    raw_track: Option<&Value>,
) {
    // A view roundtrip must not silently reset controls which that view never
    // displayed.
    if raw_track.is_none_or(|raw| raw.get("trimDb").is_none()) {
        imported.trim_db = existing.trim_db;
    }
    imported.filter.crossover_hz = existing.filter.crossover_hz;
    imported.filter.boost_db = existing.filter.boost_db;
    imported.filter.cut_db = existing.filter.cut_db;
    imported.effect_send = existing.effect_send;
    imported.pfl = existing.pfl;
    imported.crossfader_assignment = existing.crossfader_assignment;
    imported.effects = existing.effects.clone();
    let mut legacy_parameters = existing.legacy_parameters.clone();
    legacy_parameters.extend(imported.legacy_parameters.clone());
    imported.legacy_parameters = legacy_parameters;
}

/// Applies a Schnitt-v2 edit to a clone of the canonical project and swaps it
/// only after full validation. All state outside the root audio lanes remains
/// intact, including decks, sequencers, mixer, sync and nested arrangements.
///
/// Und auch innerhalb der Audiospuren gehört der Sicht nur, was sie zeigt: Ein
/// Clip, den der Rumpf mit der Kennung eines vorhandenen Clips zurückschickt,
/// bleibt dieser Clip — nur was der Rumpf gegenüber der Sicht des alten Standes
/// ausdrücklich ändert, kommt an (`preserve_cut_clip`).
pub fn merge_cut_v2(
    project: &mut Project,
    cut: &Value,
    identity: &str,
) -> Result<Vec<String>, String> {
    let mut imported = Project::with_id(project.id.clone(), project.name.clone());
    // Die Sicht spricht vom Hauptarrangement und vom Master dieses Dokuments, nicht von denen,
    // die `with_id` aus seiner Kennung ableitet: Ein Paketimport gibt dem Projekt eine neue
    // Kennung, Hauptarrangement und Master behalten ihre alten.
    let abgeleiteter_master = imported.master.id.clone();
    imported.root_arrangement_id = project.root_arrangement_id.clone();
    imported.arrangements[0].id = project.root_arrangement_id.clone();
    imported.master.id = project.master.id.clone();
    for route in &mut imported.routes {
        if let RoutePort::Master(ziel) = &mut route.to
            && *ziel == abgeleiteter_master
        {
            *ziel = project.master.id.clone();
        }
    }
    let mut notices = Vec::new();
    // Altclient ohne TempoKarte bearbeitet weiterhin dieselbe ganze Projektuhr.
    // Sein erster BPM-Wert darf sich ändern, die späteren Punkte gehen nicht verloren.
    let mut effective = cut.clone();
    // Bereits kanonische Herkunft ist unveraenderlich. Die Sicht muss deren
    // historischen Originalpfad nach einem Relink nicht erneut importieren.
    if let Some(clips) = effective.get_mut("clips").and_then(Value::as_array_mut) {
        for clip in clips {
            let bekannt = clip
                .get("pfad")
                .and_then(Value::as_str)
                .is_some_and(|pfad| {
                    project.sources.iter().any(|q| {
                        q.location.replace(char::from(92), "/") == pfad.replace(char::from(92), "/")
                            && !matches!(q.origin, SourceOrigin::Imported)
                    })
                });
            if bekannt && let Some(raw) = clip.as_object_mut() {
                raw.remove("analyseHerkunft");
            }
        }
    }
    if cut.get("tempoKarte").is_none_or(Value::is_null) {
        let mut map = project.tempo.clone();
        if let Some(first) = map.0.first_mut() {
            first.bpm = number(cut, "tempo", first.bpm);
        }
        effective["tempoKarte"] = serde_json::to_value(map).map_err(|e| e.to_string())?;
    }
    let repair = import_cut(&mut imported, &effective, &mut notices)?;
    // Die Sicht kann Stem und eingefrorene Originale weglassen. Ihr Import endet dann
    // vor einer unveraenderten Region.
    let root_length = project
        .arrangements
        .iter()
        .find(|arrangement| arrangement.id == project.root_arrangement_id)
        .ok_or("Hauptarrangement fehlt")?
        .length;
    imported.arrangements[0].length = imported.arrangements[0].length.max(root_length);
    imported.validate()?;
    // Der Massstab für „ausdrücklich geändert".
    let old_view = export_cut_v2(project)?;

    let mut next = project.clone();
    let root_track_order = next
        .arrangements
        .iter()
        .find(|arrangement| arrangement.id == next.root_arrangement_id)
        .ok_or("Hauptarrangement fehlt")?
        .track_ids
        .clone();
    let old_audio_track_order: Vec<ObjectId> = root_track_order
        .iter()
        .filter(|track_id| {
            next.tracks.iter().any(|track| {
                &track.id == *track_id
                    && track.deck_id.is_none()
                    && matches!(&track.content, TrackContent::Audio)
            })
        })
        .cloned()
        .collect();
    let old_audio_tracks: std::collections::HashSet<ObjectId> =
        old_audio_track_order.iter().cloned().collect();
    // Abschnitte bleiben liegen. Die Sicht ersetzt unten nur `ClipContent::Audio`;
    // ein Gruppenclip überlebt, weil seine Spur beim selben Index dieselbe Kennung
    // zurückbekommt.
    let spuren_mit_abschnitt: Vec<usize> = next
        .clips
        .iter()
        .filter(|clip| {
            clip.arrangement_id == next.root_arrangement_id
                && !matches!(&clip.content, ClipContent::Audio { .. })
        })
        .filter_map(|clip| {
            old_audio_track_order
                .iter()
                .position(|id| id == &clip.track_id)
        })
        .collect();
    if let Some(index) = spuren_mit_abschnitt
        .iter()
        .find(|index| **index >= imported.tracks.len())
    {
        return Err(format!(
            "Spur {} traegt einen Abschnitt und laesst sich in dieser Ansicht nicht entfernen",
            index + 1
        ));
    }
    let shared_audio_tracks: std::collections::HashSet<ObjectId> = old_audio_tracks
        .iter()
        .filter(|track_id| {
            next.arrangements.iter().any(|arrangement| {
                arrangement.id != next.root_arrangement_id
                    && arrangement.track_ids.contains(track_id)
            })
        })
        .cloned()
        .collect();
    let old_tracks: std::collections::HashMap<ObjectId, Track> = next
        .tracks
        .iter()
        .filter(|track| old_audio_tracks.contains(&track.id))
        .map(|track| (track.id.clone(), track.clone()))
        .collect();
    let raw_tracks = cut.get("spuren").and_then(Value::as_array);
    for (index, track) in imported.tracks.iter_mut().enumerate() {
        if let Some(existing) = old_audio_track_order
            .get(index)
            .and_then(|id| old_tracks.get(id))
        {
            track.enabled = existing.enabled;
            preserve_unrepresented_cut_channel(
                &existing.channel,
                &mut track.channel,
                raw_tracks.and_then(|tracks| tracks.get(index)),
            );
        }
    }
    // Das Altformat hat keine Spur-ID: Die sichtbare Audiozeile uebernimmt
    // weiterhin die Identitaet am selben Audioindex, sofern sie nicht innen
    // geteilt wird. Die Zuordnung gilt gleichzeitig, auch bei A/B -> B/A:
    // Eine bereits ersetzte ID darf nie Quelle der naechsten Ersetzung sein.
    let mut track_id_map: std::collections::HashMap<ObjectId, ObjectId> = imported
        .tracks
        .iter()
        .zip(&old_audio_track_order)
        .filter(|(_, existing)| !shared_audio_tracks.contains(*existing))
        .map(|(track, existing)| (track.id.clone(), existing.clone()))
        .collect();
    // Alle wiederverwendeten Ziele und alle weiter bestehenden Spuren sind vorab
    // besetzt. Auch die noch nicht behandelten Importziele sind fuer die Vergabe neuer
    // IDs reserviert.
    let mut occupied_tracks: std::collections::HashSet<ObjectId> = next
        .tracks
        .iter()
        .filter(|track| {
            !old_audio_tracks.contains(&track.id) || shared_audio_tracks.contains(&track.id)
        })
        .map(|track| track.id.clone())
        .chain(track_id_map.values().cloned())
        .collect();
    let reserved_tracks: std::collections::HashSet<ObjectId> = imported
        .tracks
        .iter()
        .map(|track| track_id_map.get(&track.id).unwrap_or(&track.id).clone())
        .collect();
    let mut fresh_track_ids = std::collections::HashSet::new();
    for (index, track) in imported.tracks.iter().enumerate() {
        if track_id_map.contains_key(&track.id) {
            continue;
        }
        let mut target = track.id.clone();
        if occupied_tracks.contains(&target) {
            let mut suffix = 0usize;
            target = loop {
                let key = if suffix == 0 {
                    format!("cut-root:{index}")
                } else {
                    format!("cut-root:{index}:{suffix}")
                };
                let candidate = id(&next, "track", &key);
                if !occupied_tracks.contains(&candidate) && !reserved_tracks.contains(&candidate) {
                    break candidate;
                }
                suffix += 1;
            };
            fresh_track_ids.insert(track.id.clone());
        }
        occupied_tracks.insert(target.clone());
        track_id_map.insert(track.id.clone(), target);
    }
    let mut occupied_effects: std::collections::HashSet<ObjectId> = next
        .tracks
        .iter()
        .map(|track| &track.channel)
        .chain(next.decks.iter().map(|deck| &deck.channel))
        .chain(std::iter::once(&next.master.channel))
        .flat_map(|channel| channel.effects.iter())
        .chain(next.mixer.master_effect.iter())
        .chain(next.mixer.sequencer_effect.iter())
        .map(|effect| effect.id.clone())
        .collect();
    for (index, track) in imported.tracks.iter_mut().enumerate() {
        // Der innere Besitzer bleibt auch dann bestehen, wenn die temporaere
        // Root-ID frei ist. Seine Effekte werden kopiert und brauchen eigene
        // IDs; nur eine Track-ID-Kollision zu pruefen reicht dafuer nicht.
        let own_effects = fresh_track_ids.contains(&track.id)
            || old_audio_track_order
                .get(index)
                .is_some_and(|old| shared_audio_tracks.contains(old));
        if let Some(target) = track_id_map.get(&track.id) {
            track.id = target.clone();
        }
        if own_effects {
            for (effect_index, effect) in track.channel.effects.iter_mut().enumerate() {
                let mut suffix = 0usize;
                effect.id = loop {
                    let key = if suffix == 0 {
                        format!("{}:{effect_index}", track.id.0)
                    } else {
                        format!("{}:{effect_index}:{suffix}", track.id.0)
                    };
                    let candidate = id(&next, "effect", &key);
                    if occupied_effects.insert(candidate.clone()) {
                        break candidate;
                    }
                    suffix += 1;
                };
            }
        }
    }
    for track_id in &mut imported.arrangements[0].track_ids {
        if let Some(target) = track_id_map.get(track_id) {
            *track_id = target.clone();
        }
    }
    for clip in &mut imported.clips {
        if let Some(target) = track_id_map.get(&clip.track_id) {
            clip.track_id = target.clone();
        }
    }
    let imported_track_ids: std::collections::HashSet<ObjectId> = imported
        .tracks
        .iter()
        .map(|track| track.id.clone())
        .collect();
    // Die alten Audioclips des Hauptarrangements werden weiter unten
    // zusammengesetzt (bewahrt, ersetzt oder entfernt), nicht hier gelöscht.
    next.routes.retain(|route| {
        !matches!(&route.from, RoutePort::Track(id)
            if old_audio_tracks.contains(id)
                && !shared_audio_tracks.contains(id)
                && !imported_track_ids.contains(id))
    });
    next.tracks.retain(|track| {
        !old_audio_tracks.contains(&track.id) || shared_audio_tracks.contains(&track.id)
    });
    let mut occupied_routes: std::collections::HashSet<ObjectId> =
        next.routes.iter().map(|route| route.id.clone()).collect();
    let reserved_routes: std::collections::HashSet<ObjectId> = imported
        .routes
        .iter()
        .map(|route| route.id.clone())
        .collect();
    for route in &mut imported.routes {
        let mut fresh = None;
        for port in [&mut route.from, &mut route.to] {
            if let RoutePort::Track(track_id) = port
                && let Some(target) = track_id_map.get(track_id)
            {
                if fresh_track_ids.contains(track_id) {
                    fresh = Some(target.clone());
                }
                *track_id = target.clone();
            }
        }
        // Eine gueltige fremde Route kann die Standard-ID dieses neuen
        // Masterwegs bereits tragen. Gleiche ID plus gleiche Ports bleibt
        // gewolltes Dedup; bei anderen Ports braucht der Import eine freie ID.
        if fresh.is_none()
            && next.routes.iter().any(|existing| {
                existing.id == route.id && (existing.from != route.from || existing.to != route.to)
            })
            && let RoutePort::Track(target) = &route.from
        {
            fresh = Some(target.clone());
        }
        if let Some(target) = fresh {
            let mut suffix = 0usize;
            route.id = loop {
                let key = if suffix == 0 {
                    target.0.clone()
                } else {
                    format!("{}:{suffix}", target.0)
                };
                let candidate = id(&next, "route", &key);
                if !occupied_routes.contains(&candidate) && !reserved_routes.contains(&candidate) {
                    break candidate;
                }
                suffix += 1;
            };
            occupied_routes.insert(route.id.clone());
        }
    }
    if let Some(root) = next
        .arrangements
        .iter_mut()
        .find(|arrangement| arrangement.id == next.root_arrangement_id)
    {
        let imported_root = &imported.arrangements[0];
        // Die Sicht kennt nur die Audiozeilen, nicht ihre Nachbarn im kanonischen
        // Arrangement. Ersetze daher dieselben Audioplaetze, statt alle Audiospuren hinter
        // Instrumente/Deckspuren zu schieben.
        let mut audio = imported_root.track_ids.iter();
        root.track_ids = root_track_order
            .iter()
            .filter_map(|id| {
                if old_audio_tracks.contains(id) {
                    audio.next().cloned()
                } else {
                    Some(id.clone())
                }
            })
            .collect();
        root.track_ids.extend(audio.cloned());
        // Marker und Regionen behalten ihre Kennung, solange die Sicht sie nicht ändert;
        // eine Änderung ersetzt die Liste.
        if !cut_field_equal(&old_view, cut, "marken") {
            root.markers = imported_root.markers.clone();
        }
        if !cut_field_equal(&old_view, cut, "regionen") {
            root.regions = imported_root.regions.clone();
        }
        root.length = root.length.max(imported_root.length);
    }
    // Der abgetrennte Root-Kanal erhält eigene freie Bahnen. Gebundene Bahnen gehören
    // weiterhin zu ihren Pattern-/Automationsclips.
    for (index, track) in imported.tracks.iter().enumerate() {
        let Some(old) = old_audio_track_order
            .get(index)
            .filter(|old| **old != track.id)
        else {
            continue;
        };
        let bahnen = project.automation.iter().filter(|a| {
            &a.target_id == old
                && !project.patterns.iter().any(|m| m.automation_ids.contains(&a.id))
                && !project.clips.iter().any(|c| matches!(&c.content,ClipContent::Automation {automation_id, ..} if automation_id == &a.id))
        }).cloned().collect::<Vec<_>>();
        for mut lane in bahnen {
            lane.id = id(
                &next,
                "automation",
                &format!("cut-root:{}:{}", track.id.0, lane.id.0),
            );
            lane.target_id = track.id.clone();
            for (index, point) in lane.points.iter_mut().enumerate() {
                point.id = id(&next, "automation-point", &format!("{}:{index}", lane.id.0));
            }
            next.automation.push(lane);
        }
    }
    // ── Die Audioclips des Hauptarrangements
    //
    // Welche Clips die Fläche zurückschickt, die es im Dokument schon gibt,
    // erkennt man an der Kennung: `export_cut_v2` schreibt sie, die Fläche
    // reicht sie unverändert zurück. Ein solcher Clip bleibt derselbe Clip.
    let root_id = next.root_arrangement_id.clone();
    let is_view_clip = |clip: &Clip| {
        clip.arrangement_id == root_id
            && old_audio_tracks.contains(&clip.track_id)
            && matches!(&clip.content, ClipContent::Audio { .. })
    };
    let old_clips: std::collections::HashMap<ObjectId, Clip> = next
        .clips
        .iter()
        .filter(|clip| is_view_clip(clip))
        .map(|clip| (clip.id.clone(), clip.clone()))
        .collect();
    let old_view_clips: std::collections::HashMap<&str, &Value> = old_view
        .get("clips")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(|clip| Some((clip.get("id")?.as_str()?, clip)))
        .collect();
    let cut_tempo = number(cut, "tempo", 120.0);
    let tempo_unchanged = project.tempo == imported.tempo;
    let cut_uhr = crate::projekt::schnittuhr::SchnittUhr::neu(cut_tempo, Some(&imported.tempo))?;
    // Eine Quelle der Sicht, die es im Dokument unter einer anderen Kennung
    // schon gibt (abgeleitete Quelle, Fingerabdruck, früherer Ort): derselbe
    // Ort heisst dieselbe Quelle.
    let mut source_map: std::collections::HashMap<ObjectId, ObjectId> =
        std::collections::HashMap::new();
    let mut kept: std::collections::HashSet<ObjectId> = std::collections::HashSet::new();
    for (index, raw) in array(cut, "clips").iter().enumerate() {
        // Ein von `import_cut` abgelehnter Clip hat keinen Import — dann
        // gibt es hier nichts zu bewahren.
        let hashed = cut_clip_id(&imported, raw, index);
        let Some(position) = imported.clips.iter().position(|clip| clip.id == hashed) else {
            continue;
        };
        let given = ObjectId(text(raw, "id", "").to_string());
        let Some(old) = old_clips.get(&given) else {
            continue;
        };
        let mut preserved = preserve_cut_clip(
            old,
            old_view_clips.get(given.0.as_str()).copied(),
            raw,
            tempo_unchanged,
            &cut_uhr,
            imported.clips[position].clone(),
        )?;
        if let (
            ClipContent::Audio {
                source_id: old_source,
                ..
            },
            ClipContent::Audio {
                source_id: new_source,
                ..
            },
        ) = (&old.content, &mut preserved.content)
        {
            let same_place = |a: &str, b: &str| a.replace('\\', "/") == b.replace('\\', "/");
            let known = next
                .sources
                .iter()
                .find(|source| &source.id == old_source)
                .zip(
                    imported
                        .sources
                        .iter()
                        .find(|source| &source.id == new_source),
                )
                .is_some_and(|(old, new)| same_place(&old.location, &new.location));
            if known {
                *new_source = source_map
                    .entry(new_source.clone())
                    .or_insert_with(|| old_source.clone())
                    .clone();
            }
        }
        if let Some(reason) = cut_range_conflict(&preserved) {
            return Err(reason);
        }
        imported.clips[position] = preserved;
        kept.insert(given);
    }
    // Auch ein neuer Clip spielt die Quelle, die das Dokument für diesen Ort schon
    // kennt. Ein Duplikat oder ein eingefügter Clip hat keinen Vorgänger, aber
    // dieselbe Datei wie sein Original — und die kann eine abgeleitete Quelle sein
    // (Tonhöhe gerendert), mit Herkunft und Fingerabdruck.
    let same_place = |a: &str, b: &str| a.replace('\\', "/") == b.replace('\\', "/");
    for source in &imported.sources {
        if source_map.contains_key(&source.id) {
            continue;
        }
        if let Some(known) = next
            .sources
            .iter()
            .find(|known| same_place(&known.location, &source.location))
            && known.id != source.id
        {
            source_map.insert(source.id.clone(), known.id.clone());
        }
    }
    for clip in &mut imported.clips {
        if kept.contains(&clip.id) {
            continue;
        }
        if let ClipContent::Audio { source_id, .. } = &mut clip.content
            && let Some(known) = source_map.get(source_id)
        {
            *source_id = known.clone();
        }
    }
    for source in &mut imported.sources {
        if let SourceOrigin::Derived { source_ids, .. } = &mut source.origin {
            for id in source_ids {
                if let Some(known) = source_map.get(id) {
                    *id = known.clone();
                }
            }
        }
    }
    for source in imported.sources {
        let target = source_map.get(&source.id).unwrap_or(&source.id).clone();
        if let Some(existing) = next.sources.iter_mut().find(|old| old.id == target) {
            if existing.location.replace('\\', "/") != source.location.replace('\\', "/") {
                return Err("Quellkennungen kollidieren; Original bleibt erhalten".into());
            }
            // The legacy view carries beatgrid edits, but does not carry a
            // verified fingerprint, derivation provenance or complete format
            // metadata. Preserve those canonical identity fields.
            existing.beatgrid = source.beatgrid;
            if existing.format.is_none() {
                existing.format = source.format;
            }
            if matches!(existing.origin, SourceOrigin::Imported)
                && matches!(source.origin, SourceOrigin::Derived { .. })
            {
                existing.origin = source.origin;
            }
        } else {
            next.sources.push(source);
        }
    }
    next.tracks.extend(imported.tracks);
    // Die Clips werden an ihrem Platz im Dokument ersetzt, nicht hinten
    // angehängt: Reihenfolge und Nachbarn (Abschnitte, Muster) bleiben.
    // Neue Clips kommen ans Ende, gelöschte fehlen, und der Stem-Clip einer
    // eingefrorenen Spur bleibt, auch wenn die Fläche ihn nie schickt.
    let frozen = freeze_results(&next);
    let mut reuse: std::collections::HashMap<ObjectId, Clip> = std::collections::HashMap::new();
    let mut fresh = Vec::new();
    for clip in imported.clips {
        if kept.contains(&clip.id) {
            reuse.insert(clip.id.clone(), clip);
        } else {
            fresh.push(clip);
        }
    }
    let mut rebuilt = Vec::with_capacity(next.clips.len() + fresh.len());
    for clip in std::mem::take(&mut next.clips) {
        if !is_view_clip(&clip) {
            rebuilt.push(clip);
        } else if let Some(replaced) = reuse.remove(&clip.id) {
            rebuilt.push(replaced);
        } else if matches!(&clip.content, ClipContent::Audio { source_id, .. }
            if frozen.contains(&(clip.track_id.clone(), source_id.clone())))
            // Und die Originale einer eingefrorenen Spur. Auftauen holt sie wieder hervor.
            || is_frozen_original(&clip)
        {
            rebuilt.push(clip);
        }
    }
    rebuilt.extend(fresh);
    next.clips = rebuilt;
    for route in imported
        .routes
        .into_iter()
        .filter(|route| matches!(&route.from, RoutePort::Track(_)))
    {
        if !next.routes.iter().any(|existing| {
            existing.id == route.id || (existing.from == route.from && existing.to == route.to)
        }) {
            next.routes.push(route);
        }
    }
    if cut.get("tempoKarte").is_some_and(|v| !v.is_null()) {
        next.tempo = imported.tempo.clone();
    } else if let Some(imported_tempo) = imported.tempo.0.first() {
        if let Some(first) = next.tempo.0.first_mut() {
            first.bpm = imported_tempo.bpm;
        } else {
            next.tempo = imported.tempo;
        }
    }
    next.master.channel.gain_db = imported.master.channel.gain_db;
    uebernehme_render_master(&mut next, cut)?;
    next.edit_revision = next
        .edit_revision
        .checked_add(1)
        .ok_or("Projektrevision ist ausgeschoepft")?;
    // Das Protokoll hält die Sicht ohne den Bericht: Der steht in seinem eigenen
    // Eintrag, und in drei Protokolleinträgen mehr wüchse der Rohstand mit jedem Sichern
    // auf das Vierfache.
    let mut logged = cut.clone();
    if let Some(object) = logged.as_object_mut() {
        object.remove("reparatur");
    }
    let held = cut_repair_held(&next.legacy);
    next.legacy.push(LegacyDocument {
        kind: "schnitt-v2-merge".into(),
        identity: identity.into(),
        content: logged,
        notices: notices.clone(),
    });
    prune_cut_merge_log(&mut next.legacy);
    cut_repair_store(&mut next.legacy, repair.resolve(held), identity);
    next.validate()?;
    *project = next;
    Ok(notices)
}

/// Wie viele der zuletzt gespeicherten Sichten das Protokoll `schnitt-v2-merge`
/// behält.
const CUT_MERGE_LOG_KEEP: usize = 3;

/// Kürzt das Herkunftsprotokoll der Sichten auf die letzten
/// [`CUT_MERGE_LOG_KEEP`] Einträge der Art `schnitt-v2-merge`. Alles andere —
/// der Rohstand der Migration und jeder Eintrag fremder Art — bleibt, wo es
/// steht, und die Reihenfolge ändert sich nicht.
fn prune_cut_merge_log(legacy: &mut Vec<LegacyDocument>) {
    let mut surplus = legacy
        .iter()
        .filter(|entry| entry.kind == "schnitt-v2-merge")
        .count()
        .saturating_sub(CUT_MERGE_LOG_KEEP);
    if surplus == 0 {
        return;
    }
    // Die ältesten zuerst: `retain` geht von vorn nach hinten.
    legacy.retain(|entry| {
        if surplus > 0 && entry.kind == "schnitt-v2-merge" {
            surplus -= 1;
            false
        } else {
            true
        }
    });
}

// ── Der Rohstand der Clips, die die Sicht nicht annehmen kann
//
// Ungültiges geht nie still verloren. Ein Clip der Sicht ohne Pfad, ohne positive Dauer,
// mit einem Anfang vor dem Beginn oder auf einer Spur, die es nicht gibt, wird von
// `import_cut` abgelehnt.

/// Die Art des Eintrags in `Project.legacy`, der den Rohstand hält.
const CUT_REPAIR_KIND: &str = "schnitt-v2-reparatur";

/// Warum `import_cut` einen Clip der Sicht ablehnt — `None`, wenn er ihn annimmt.
///
/// Die eine Fassung der Bedingung: `import_cut` lehnt mit ihr ab, und der Bericht nennt
/// denselben Grund. Die Sätze sind die der Fläche (`clipAblehnung` in
/// `ui/js/schnitt-modell.js`); beide Seiten halten sie in einem Test fest.
fn cut_clip_rejection(clip: &Value, track_count: usize) -> Option<String> {
    if text(clip, "pfad", "").is_empty() {
        return Some("ohne Pfad".into());
    }
    if number(clip, "laengeTakte", 0.0) <= 0.0 {
        return Some("keine positive Dauer".into());
    }
    if number(clip, "startTakt", -1.0) < 0.0 {
        return Some("Anfang fehlt oder ist negativ".into());
    }
    match clip.get("spur").and_then(Value::as_u64) {
        None => Some("ohne gültige Spur".into()),
        Some(track) if usize::try_from(track).is_ok_and(|track| track < track_count) => None,
        Some(track) => Some(format!("Spur {} gibt es nicht", track.saturating_add(1))),
    }
}

/// Ein Eintrag des Berichts: der Grund und der Rohstand, wie er dastand.
fn cut_repair_entry(raw: &Value, reason: &str) -> Value {
    json!({ "grund": reason, "roh": raw })
}

/// Der Rohstand, den das Dokument hält: die Einträge der Art `schnitt-v2-reparatur`.
fn cut_repair_held(legacy: &[LegacyDocument]) -> Vec<Value> {
    legacy
        .iter()
        .filter(|entry| entry.kind == CUT_REPAIR_KIND)
        .flat_map(|entry| array(&entry.content, "clips"))
        .collect()
}

/// Die Liste `reparatur` einer Sicht — `None`, wenn das Feld fehlt (dann bleibt der gehaltene
/// Stand), sonst jeder Eintrag als `{grund, roh}`.
///
/// Ein Eintrag ohne `roh` ist kein Bericht, sondern ein Clip, den jemand unmittelbar in
/// die Liste gelegt hat. Er wird eingewickelt, mit dem Grund, den die Prüfung ihm gibt —
/// nicht abgewiesen und nicht verworfen.
fn cut_repair_sent(cut: &Value, track_count: usize) -> Result<Option<Vec<Value>>, String> {
    let Some(sent) = cut.get("reparatur").filter(|value| !value.is_null()) else {
        return Ok(None);
    };
    let Some(list) = sent.as_array() else {
        return Err("Der Reparaturbericht (reparatur) ist keine Liste".into());
    };
    let guessed = |raw: &Value| {
        cut_clip_rejection(raw, track_count).unwrap_or_else(|| "nicht geprüft".into())
    };
    Ok(Some(
        list.iter()
            .map(|entry| match entry.get("roh") {
                Some(raw) => {
                    let reason = entry
                        .get("grund")
                        .and_then(Value::as_str)
                        .map_or_else(|| guessed(raw), str::to_owned);
                    cut_repair_entry(raw, &reason)
                }
                None => cut_repair_entry(entry, &guessed(entry)),
            })
            .collect(),
    ))
}

/// Was `import_cut` über die Clips sagt, die es nicht annimmt.
struct CutRepair {
    /// Die gesendete Liste (`reparatur`); `None`, wenn das Feld fehlt.
    sent: Option<Vec<Value>>,
    /// Die Clips aus `clips`, die `import_cut` abgelehnt hat — mit ihrem Grund.
    rejected: Vec<Value>,
}

impl CutRepair {
    /// Der Rohstand nach diesem Import.
    fn resolve(self, held: Vec<Value>) -> Vec<Value> {
        let mut list = self.sent.unwrap_or(held);
        for entry in self.rejected {
            if !list
                .iter()
                .any(|known| known.get("roh") == entry.get("roh"))
            {
                list.push(entry);
            }
        }
        list
    }
}

/// Legt den Rohstand ins Herkunftsprotokoll: ein Eintrag der Art `schnitt-v2-reparatur`, an
/// seinem Platz, wenn es ihn schon gibt, sonst hinten. Eine leere Liste nimmt ihn weg.
fn cut_repair_store(legacy: &mut Vec<LegacyDocument>, list: Vec<Value>, identity: &str) {
    let place = legacy
        .iter()
        .position(|entry| entry.kind == CUT_REPAIR_KIND);
    legacy.retain(|entry| entry.kind != CUT_REPAIR_KIND);
    if list.is_empty() {
        return;
    }
    let notices = list
        .iter()
        .enumerate()
        .map(|(index, entry)| {
            format!(
                "Rohstand {}: {}",
                index + 1,
                entry.get("grund").and_then(Value::as_str).unwrap_or("")
            )
        })
        .collect();
    let at = place.map_or(legacy.len(), |place| place.min(legacy.len()));
    legacy.insert(
        at,
        LegacyDocument {
            kind: CUT_REPAIR_KIND.into(),
            identity: identity.into(),
            content: json!({ "clips": list }),
            notices,
        },
    );
}

fn digest(text: &str) -> u64 {
    text.as_bytes()
        .iter()
        .fold(0xcbf2_9ce4_8422_2325, |hash, byte| {
            (hash ^ u64::from(*byte)).wrapping_mul(0x0000_0100_0000_01b3)
        })
}
fn id(project: &Project, kind: &str, key: &str) -> ObjectId {
    ObjectId(format!("{}:{kind}:{:016x}", project.id.0, digest(key)))
}
fn text<'a>(value: &'a Value, key: &str, default: &'a str) -> &'a str {
    value.get(key).and_then(Value::as_str).unwrap_or(default)
}
fn number(value: &Value, key: &str, default: f64) -> f64 {
    value
        .get(key)
        .and_then(Value::as_f64)
        .filter(|v| v.is_finite())
        .unwrap_or(default)
}
fn canonical_audio_default(value: f32) -> f64 {
    // KlangParam belongs to the real-time DSP API and therefore exposes f32. Preserve
    // its intended shortest decimal value in the f64 project model instead of
    // persisting the binary f32 expansion (for example 0.12 as 0.11999999731779099).
    value
        .to_string()
        .parse()
        .expect("finite KlangParam default has a decimal representation")
}
fn canonical_persisted_number(value: f64) -> f64 {
    // Derived values have no original textual spelling to preserve. Normalize them
    // once through the project's actual JSON codec so the in-memory value is exactly
    // the one a later load reconstructs.
    let encoded = serde_json::to_string(&value)
        .expect("finite derived project number has a JSON representation");
    serde_json::from_str(&encoded).expect("serialized project number can be decoded")
}
fn integer(value: &Value, key: &str, default: u64) -> u64 {
    value.get(key).and_then(Value::as_u64).unwrap_or(default)
}
fn yes(value: &Value, key: &str) -> bool {
    value.get(key).and_then(Value::as_bool) == Some(true)
}
fn filter_kind(value: &Value, key: &str) -> FilterKind {
    match text(value, key, "sweep").to_ascii_lowercase().as_str() {
        "lp" => FilterKind::Lp,
        "hp" => FilterKind::Hp,
        "bp" => FilterKind::Bp,
        _ => FilterKind::Sweep,
    }
}
fn crossfader_assignment(value: Option<&Value>) -> CrossfaderAssignment {
    match value
        .and_then(Value::as_str)
        .unwrap_or("durch")
        .to_ascii_lowercase()
        .as_str()
    {
        "a" => CrossfaderAssignment::A,
        "b" => CrossfaderAssignment::B,
        _ => CrossfaderAssignment::Durch,
    }
}
fn effect_kind(value: Option<&Value>) -> EffectKind {
    match value
        .and_then(Value::as_str)
        .unwrap_or("echo")
        .to_ascii_lowercase()
        .as_str()
    {
        "hall" => EffectKind::Hall,
        _ => EffectKind::Echo,
    }
}
fn analysis_grid(raw: &Value) -> Option<(Beatgrid, f64)> {
    if number(raw, "staerke", 0.0) < 0.12 {
        return None;
    }
    let interval = number(raw, "intervalS", number(raw, "intervallS", 0.0));
    let bpm = number(raw, "bpmGefaltet", number(raw, "bpm", 0.0));
    let beats_per_bar =
        integer(raw, "beatsPerBar", integer(raw, "schlaegeJeTakt", 4)).clamp(1, 32) as u8;
    let downbeat_index = raw
        .get("downbeatIndex")
        .and_then(Value::as_i64)
        .unwrap_or(0) as f64;
    let anchor = number(raw, "anchorS", number(raw, "ankerS", f64::NAN));
    if !interval.is_finite() || interval <= 0.0 || !bpm.is_finite() || bpm <= 0.0 {
        return None;
    }
    let period = interval * f64::from(beats_per_bar);
    let downbeat = (anchor + downbeat_index * interval).rem_euclid(period);
    downbeat.is_finite().then_some((
        Beatgrid {
            anchor: SourceTime(downbeat),
            interval_seconds: interval,
            beats_per_bar,
        },
        bpm,
    ))
}
fn parameters(value: &Value) -> Parameters {
    value
        .as_object()
        .map(|o| o.iter().map(|(k, v)| (k.clone(), v.clone())).collect())
        .unwrap_or_default()
}
fn array(value: &Value, key: &str) -> Vec<Value> {
    value
        .get(key)
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default()
}
fn bars(value: f64) -> Result<MusicalTime, String> {
    MusicalTime::from_quarters(value * 4.0)
}
fn db(value: &Value, default: f64) -> f64 {
    if let Some(db) = value.get("db").and_then(Value::as_f64) {
        return db;
    }
    value
        .get("gain")
        .and_then(Value::as_f64)
        .map_or(default, |gain| {
            if gain <= 0.0 {
                -120.0
            } else {
                20.0 * gain.log10()
            }
        })
}

// ── Die Schnittansicht und das Dokument: wem gehört welches Feld?
//
// Die Sicht kennt nur, was `export_cut_v2` schreibt — Bearbeitungen, Warpmarker,
// die Kantenhülle und die Quelle samt Herkunft gehören ihr nicht.

/// Absagen, nicht beschneiden: Die Bearbeitung ist der Beleg dafür, was in der
/// abgeleiteten Quelle steckt; ein still gekürzter Bereich belegte etwas anderes,
/// und ohne Ursprung für das rechte Stück könnte nur eine Hälfte ihn tragen.
fn cut_range_conflict(clip: &Clip) -> Option<String> {
    let ClipContent::Audio {
        source_start,
        source_duration,
        ..
    } = &clip.content
    else {
        return None;
    };
    let end = source_start.0 + source_duration.0;
    clip.processing.iter().find_map(|entry| {
        let range = entry.source_range.as_ref()?;
        (range.start.0 < source_start.0 || range.end.0 > end).then(|| {
            format!(
                "Clip \"{}\": die Bearbeitung {:?} wirkt auf {:.3} bis {:.3} s der Quelle, \
                 der Clip zeigt nur noch {:.3} bis {:.3} s — Kuerzen oder Teilen an dieser \
                 Stelle wuerde sie verfaelschen",
                clip.name, entry.kind, range.start.0, range.end.0, source_start.0, end
            )
        })
    })
}

/// Die Wörter der Sicht für den Tonhöhenmodus — dieselben wie die Tat der
/// Pegel-Klappe (`tonhoehe` in `server/projekte.rs`): `geschwindigkeit` und `dauer`.
fn cut_pitch_mode_name(mode: PitchMode) -> &'static str {
    match mode {
        PitchMode::Speed => "geschwindigkeit",
        PitchMode::PreserveDuration => "dauer",
    }
}

/// Der Modus aus einem Clip der Sicht; was fehlt oder unbekannt ist, gilt als
/// `Speed`.
fn cut_pitch_mode(clip: &Value) -> PitchMode {
    match clip.get("tonhoeheModus").and_then(Value::as_str) {
        Some("dauer") => PitchMode::PreserveDuration,
        _ => PitchMode::Speed,
    }
}

/// Die Kennung, die `import_cut` einem Clip der Sicht gibt — aus seiner Kennung
/// abgeleitet, nie aus der Reihenfolge.
pub(crate) fn cut_clip_id(project: &Project, clip: &Value, index: usize) -> ObjectId {
    id(project, "clip", text(clip, "id", &format!("cut:{index}")))
}

/// Wie viel Quellmaterial ein Clip spielt: seine Länge auf der Fläche in
/// Sekunden, geteilt durch die Dehnung. Dieselbe Rechnung für den Import und
/// für einen Clip, dessen Länge sich ändert, während seine Dehnung bleibt.
fn cut_source_duration(
    start: f64,
    length_bars: f64,
    uhr: &crate::projekt::schnittuhr::SchnittUhr,
    ratio: f64,
) -> Result<SourceTime, String> {
    Ok(SourceTime(canonical_persisted_number(
        uhr.spanne(start, length_bars)? / ratio,
    )))
}

/// Neue lokale Warpanker tragen stets den vollständigen Kontext; alte Projektionen ohne
/// diese Felder bleiben kompatibel. Die Abbildung ist dieselbe wie für Vorschau und Bounce.
fn cut_local_warp(
    project: &Project,
    raw: &Value,
    clip_id: &ObjectId,
    source_start: f64,
    length_bars: f64,
    uhr: &crate::projekt::schnittuhr::SchnittUhr,
    baseline: Warp,
) -> Result<(Warp, SourceTime), String> {
    use crate::schnitt_warp::{LokalerMarker, WarpKontext, WarpPunkt};
    let Warp { enabled, ratio, .. } = baseline;
    let clip_start = number(raw, "startTakt", 0.0);
    let markers: Vec<LokalerMarker> = match raw.get("warpMarker") {
        None => Vec::new(),
        Some(value) => serde_json::from_value(value.clone())
            .map_err(|error| format!("Warpmarker sind ungültig: {error}"))?,
    };
    let mut context: Option<WarpKontext> = match raw.get("warpKontext") {
        None | Some(Value::Null) => None,
        Some(value) => Some(
            serde_json::from_value(value.clone())
                .map_err(|error| format!("Warpkontext ist ungültig: {error}"))?,
        ),
    };
    if context.is_none() && !markers.is_empty() {
        if markers
            .first()
            .is_none_or(|m| m.takt != 0.0 || m.quelle_s != source_start)
            || markers.last().is_none_or(|m| m.takt != length_bars)
        {
            return Err("Warpmarker brauchen feste Clipkanten".into());
        }
        context = Some(WarpKontext {
            punkte: markers
                .iter()
                .map(|marker| WarpPunkt {
                    quelle_s: marker.quelle_s,
                    takt: marker.takt,
                })
                .collect(),

            phase_takt: Some(0.0),
        });
    }
    if let Some(context) = &context {
        context.pruefe_struktur()?;
    }
    // Inaktiver Kontext ist gespeicherte Bearbeitungsabsicht. Sein Klang wird
    // erst beim Einschalten gegen die aktuelle Uhr/±8%-Regel geprüft.
    let map = if enabled {
        context
            .as_ref()
            .map(|c| uhr.lokaler_warp(c, clip_start, source_start, ratio))
            .transpose()?
    } else {
        None
    };
    let mut seen = std::collections::HashSet::new();
    let mut previous: Option<(f64, f64)> = None;
    let mut canonical_markers = Vec::with_capacity(markers.len());
    for marker in markers {
        if !ObjectId(marker.id.clone()).valid()
            || !seen.insert(marker.id.clone())
            || !marker.quelle_s.is_finite()
            || !marker.takt.is_finite()
            || marker.takt < 0.0
            || marker.takt > length_bars
            || previous.is_some_and(|(source, bar)| source >= marker.quelle_s || bar >= marker.takt)
        {
            return Err(
                "Warpmarker brauchen eindeutige Kennungen und steigende Achsen innerhalb des Clips"
                    .into(),
            );
        }
        if let Some(map) = &map {
            let expected = uhr.warp_quellzeit(
                context.as_ref().ok_or("Warpkontext fehlt")?,
                map,
                clip_start,
                source_start,
                marker.takt,
            )?;
            if (expected - marker.quelle_s).abs() > 1e-8 {
                return Err("Warpmarker widersprechen dem vollständigen Warpkontext".into());
            }
        }
        previous = Some((marker.quelle_s, marker.takt));
        canonical_markers.push(WarpMarker {
            id: id(
                project,
                "warpmarker",
                &format!("{}:{}", clip_id.0, marker.id),
            ),
            source: SourceTime(marker.quelle_s),
            position: bars(marker.takt)?,
        });
    }
    let source_duration = if enabled && let Some(map) = &map {
        let context = context.as_ref().ok_or("Warpkontext fehlt")?;
        let end = uhr.warp_quellzeit(context, map, clip_start, source_start, length_bars)?;
        context.takt_an_quelle(source_start)?;
        context.takt_an_quelle(end)?;
        SourceTime(canonical_persisted_number(end - source_start))
    } else {
        cut_source_duration(clip_start, length_bars, uhr, ratio)?
    };
    Ok((
        Warp {
            enabled,
            ratio,
            markers: canonical_markers,
            context,
            ..Warp::default()
        },
        source_duration,
    ))
}

fn cut_warp_projection(
    clip: &Clip,
    warp: &Warp,
    start: SourceTime,
    duration: SourceTime,
    uhr: &crate::projekt::schnittuhr::SchnittUhr,
) -> Result<
    Option<(
        Vec<crate::schnitt_warp::LokalerMarker>,
        crate::schnitt_warp::WarpKontext,
    )>,
    String,
> {
    use crate::schnitt_warp::LokalerMarker;
    if warp.context.is_none() {
        return Ok(None);
    }
    let mut context = warp.context.clone().ok_or("Warpkontext fehlt")?;
    context.pruefe_struktur()?;
    if warp.enabled {
        uhr.lokaler_warp(&context, clip.start.quarters() / 4.0, start.0, warp.ratio)?;
        context.phase_takt =
            Some(uhr.explizite_phase(&context, clip.start.quarters() / 4.0, start.0)?);
    }
    let length = clip.duration.quarters() / 4.0;
    // Gespeicherte inaktive Metadaten werden nicht durch eine aktive ±8%-Prüfung verändert.
    let end_source = start.0 + duration.0;
    let mut visible: Vec<LokalerMarker> = warp
        .markers
        .iter()
        .map(|marker| LokalerMarker {
            id: marker.id.0.clone(),
            quelle_s: marker.source.0,
            takt: marker.position.quarters() / 4.0,
        })
        .collect();
    if !visible.iter().any(|marker| marker.takt == 0.0) {
        visible.insert(
            0,
            LokalerMarker {
                id: format!("warp-start:{:016x}", digest(&clip.id.0)),
                quelle_s: start.0,
                takt: 0.0,
            },
        );
    }
    if !visible.iter().any(|marker| marker.takt == length) {
        visible.push(LokalerMarker {
            id: format!("warp-end:{:016x}", digest(&clip.id.0)),
            quelle_s: end_source,
            takt: length,
        });
    }
    // Der volle Kontext ist numerisch und unverändert; nur die sichtbaren Anker gehören dem Teilclip.
    Ok(Some((visible, context)))
}

/// Eine Zahl, wie sie ankommt, wenn man sie als Text schickt und wieder liest:
/// der Weg, den jeder Wert der Sicht zur Fläche und zurück nimmt.
///
/// `serde_json` ohne `float_roundtrip` trifft bei 16 bis 17 Stellen nicht immer die
/// nächste `f64`.
fn over_the_wire(x: f64) -> Option<f64> {
    serde_json::from_str(&serde_json::to_string(&x).ok()?).ok()
}

/// Ob zwei Werte der Sicht dasselbe sagen. Zahlen zählen als Zahlen — ein
/// Rumpf aus JavaScript schreibt `1` für `1.0` —, alles andere Wert für Wert.
///
/// Eine Zahl, die genau so zurückkommt, wie der Draht sie zurückbringt, ist
/// unverändert (`over_the_wire`).
fn cut_value_equal(a: &Value, b: &Value) -> bool {
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => {
            let (x, y) = (x.as_f64(), y.as_f64());
            x == y || x.and_then(over_the_wire) == y
        }
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len() && x.iter().zip(y).all(|(p, q)| cut_value_equal(p, q))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter()
                    .all(|(key, p)| y.get(key).is_some_and(|q| cut_value_equal(p, q)))
        }
        _ => a == b,
    }
}

/// Ob dieses Feld in beiden Sichten gleich steht (fehlt es in beiden, auch).
fn cut_field_equal(old: &Value, new: &Value, key: &str) -> bool {
    match (old.get(key), new.get(key)) {
        (Some(a), Some(b)) => cut_value_equal(a, b),
        (None, None) => true,
        _ => false,
    }
}

/// Ob eine Kurvenwahl dieselbe ist. Leer heisst automatisch: Die Fläche
/// schreibt `""`, das Dokument führt `"auto"`, und beides ist dieselbe Wahl — sonst
/// änderte jedes Speichern ohne Bearbeitung die Kurve.
fn cut_curve_equal(a: Option<&Value>, b: Option<&Value>) -> bool {
    let name = |wert: Option<&Value>| match wert.and_then(Value::as_str) {
        None | Some("") => "auto".to_string(),
        Some(name) => name.to_string(),
    };
    name(a) == name(b)
}

/// Welche Quellen ein Einfrieren als Ergebnis angelegt hat, je Spur: die
/// `result_source_id` jeder `Freeze`-Bearbeitung eines Clips dieser Spur.
fn freeze_results(project: &Project) -> std::collections::HashSet<(ObjectId, ObjectId)> {
    project
        .clips
        .iter()
        .flat_map(|clip| {
            clip.processing
                .iter()
                .filter(|process| process.kind == ProcessingKind::Freeze)
                .filter_map(|process| process.result_source_id.as_ref())
                .map(|source| (clip.track_id.clone(), source.clone()))
        })
        .collect()
}

/// Setzt den Clip zusammen, der ins Dokument kommt, wenn die Fläche einen Clip
/// zurückschickt, der dort schon liegt (gleiche Kennung).
///
/// `new` ist der Clip, den `import_cut` aus der Sicht gebaut hat — mit den Vorgaben
/// für alles, was die Sicht nicht trägt.
fn preserve_cut_clip(
    old: &Clip,
    old_view: Option<&Value>,
    raw: &Value,
    tempo_unchanged: bool,
    uhr: &crate::projekt::schnittuhr::SchnittUhr,
    mut new: Clip,
) -> Result<Clip, String> {
    let same = |key: &str| old_view.is_some_and(|view| cut_field_equal(view, raw, key));
    let same_curve =
        |key: &str| old_view.is_some_and(|view| cut_curve_equal(view.get(key), raw.get(key)));
    new.id = old.id.clone();
    new.processing = old.processing.clone();
    new.polarity = old.polarity;
    new.offset_ms = old.offset_ms;
    new.pitch_semitones = old.pitch_semitones;
    new.pitch_mode = old.pitch_mode;
    new.fades.minimum_ms = old.fades.minimum_ms;
    // Alte Oberflaechen kennen diese Felder nicht; Abwesenheit darf sie nicht loeschen.
    if raw.get("stumm").is_none() {
        new.muted = old.muted;
    }
    if raw.get("farbe").is_none() {
        new.color = old.color;
    }
    if same("name") {
        new.name = old.name.clone();
    }
    if same("startTakt") {
        new.start = old.start;
    }
    if same("laengeTakte") {
        new.duration = old.duration;
    }
    if same("db") {
        new.gain_db = old.gain_db;
    }
    if same("einblendTakte") {
        new.fades.fade_in = old.fades.fade_in;
    }
    if same("ausblendTakte") {
        new.fades.fade_out = old.fades.fade_out;
    }
    if same_curve("einblendKurve") {
        new.fades.in_curve = old.fades.in_curve.clone();
    }
    if same_curve("ausblendKurve") {
        new.fades.out_curve = old.fades.out_curve.clone();
    }
    if let (
        ClipContent::Audio {
            source_start,
            source_duration,
            warp,
            ..
        },
        ClipContent::Audio {
            source_start: old_start,
            source_duration: old_duration,
            warp: old_warp,
            ..
        },
    ) = (&mut new.content, &old.content)
    {
        if same("quelleStartS") {
            *source_start = *old_start;
        }
        warp.preserve_pitch = old_warp.preserve_pitch;
        if !warp.enabled && !old_warp.enabled && same("warp") && same("intervallS") {
            warp.ratio = old_warp.ratio;
        }
        let local_unchanged = (raw.get("warpMarker").is_none() && raw.get("warpKontext").is_none())
            || (same("warpMarker") && same("warpKontext"));
        if local_unchanged {
            warp.markers = old_warp.markers.clone();
            warp.context = old_warp.context.clone();
        }
        if tempo_unchanged && same("warp") && same("intervallS") && local_unchanged {
            warp.enabled = old_warp.enabled;
            warp.ratio = old_warp.ratio;
            *source_duration = if same("laengeTakte")
                && same("quelleStartS")
                && uhr.spanne(new.start.quarters() / 4.0, new.duration.quarters() / 4.0)?
                    == uhr.spanne(old.start.quarters() / 4.0, old.duration.quarters() / 4.0)?
            {
                *old_duration
            } else {
                if warp.enabled
                    && let Some(context) = &warp.context
                {
                    let map = uhr.lokaler_warp(
                        context,
                        new.start.quarters() / 4.0,
                        source_start.0,
                        warp.ratio,
                    )?;
                    let end = uhr.warp_quellzeit(
                        context,
                        &map,
                        new.start.quarters() / 4.0,
                        source_start.0,
                        new.duration.quarters() / 4.0,
                    )?;
                    context.takt_an_quelle(end)?;
                    SourceTime(canonical_persisted_number(end - source_start.0))
                } else {
                    cut_source_duration(
                        new.start.quarters() / 4.0,
                        number(raw, "laengeTakte", 0.0),
                        uhr,
                        if old_warp.enabled {
                            old_warp.ratio
                        } else {
                            1.0
                        },
                    )?
                }
            };
        }
    }
    Ok(new)
}

fn source(project: &mut Project, location: &str, raw: &Value) -> Result<ObjectId, String> {
    let key = location.replace('\\', "/");
    let origin = analyseherkunft::anlegen(project, location, raw)?;
    if let Some(existing) = project
        .sources
        .iter_mut()
        .find(|s| s.location.replace('\\', "/") == key)
    {
        if !matches!(origin, SourceOrigin::Imported) {
            if matches!(existing.origin, SourceOrigin::Imported) {
                existing.origin = origin;
            } else if existing.origin != origin {
                return Err("Widerspruechliche Analyseherkunft derselben Datei".into());
            }
        }
        return Ok(existing.id.clone());
    }
    let source_id = id(project, "source", &key);
    if project.sources.iter().any(|s| s.id == source_id) {
        return Err("Quellkennungen kollidieren; Original bleibt erhalten".into());
    }
    let rate = integer(raw, "abtastrate", integer(raw, "sampleRate", 0));
    let frames = integer(raw, "frames", 0);
    let channels = integer(raw, "kanaele", integer(raw, "channels", 0));
    let format = if rate > 0
        && rate <= u64::from(u32::MAX)
        && channels > 0
        && channels <= u64::from(u16::MAX)
    {
        Some(SourceFormat {
            sample_rate: rate as u32,
            channels: channels as u16,
            frames: (frames > 0).then_some(frames),
        })
    } else {
        None
    };
    let interval = number(raw, "intervallS", number(raw, "intervalS", 0.0));
    let beats_per_bar =
        integer(raw, "schlaegeJeTakt", integer(raw, "beatsPerBar", 4)).clamp(1, 32) as u8;
    let beatgrid = analysis_grid(raw).map(|(grid, _)| grid).or_else(|| {
        (interval > 0.0).then(|| {
            let raw_anchor = number(raw, "ankerS", number(raw, "anchorS", 0.0));
            let period = interval * f64::from(beats_per_bar);
            Beatgrid {
                anchor: SourceTime(raw_anchor.rem_euclid(period)),
                interval_seconds: interval,
                beats_per_bar,
            }
        })
    });
    project.sources.push(Source {
        id: source_id.clone(),
        name: text(raw, "name", location).into(),
        location: location.into(),
        previous_locations: Vec::new(),
        format,
        fingerprint: None,
        beatgrid,
        origin,
    });
    Ok(source_id)
}

fn channel(raw: &Value) -> ChannelSettings {
    let mut channel = ChannelSettings {
        gain_db: db(raw, number(raw, "gainDb", 0.0)),
        trim_db: number(raw, "trimDb", 0.0),
        pan: number(raw, "pan", 0.0),
        mute: yes(raw, "stumm") || yes(raw, "mute"),
        solo: yes(raw, "solo"),
        legacy_parameters: parameters(raw),
        ..ChannelSettings::default()
    };
    let chain = raw.get("kette").unwrap_or(raw);
    if let Some(eq) = chain.get("eq").and_then(Value::as_array) {
        for (band, value) in channel.eq.iter_mut().zip(eq) {
            *band = value.as_f64().unwrap_or(0.5);
        }
    }
    channel.isolator = chain
        .get("isolator")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    if let Some(isolator) = chain.get("isolator").filter(|v| v.is_object()) {
        channel.eq = [
            number(isolator, "tief", 0.5),
            number(isolator, "mitte", 0.5),
            number(isolator, "hoch", 0.5),
        ];
        channel.isolator = true;
    }
    channel.filter.position = number(chain, "filter", 0.0);
    channel.filter.resonance = number(chain, "guete", channel.filter.resonance);
    channel.filter.kind = if chain.get("filterTyp").is_some() {
        filter_kind(chain, "filterTyp")
    } else {
        filter_kind(chain, "typ")
    };
    channel
}

fn track_route(project: &mut Project, track_id: &ObjectId, target: RoutePort) {
    project.routes.push(Route {
        id: id(project, "route", &track_id.0),
        from: RoutePort::Track(track_id.clone()),
        to: target,
        gain_db: 0.0,
        enabled: true,
        pre_fader: false,
    });
}

/// Liest eine Schnittsicht in `project`. Zurück kommt, was sie über die Clips sagt, die sie
/// nicht annimmt: `import_cut` lehnt sie ab, das Dokument aber behält ihren Rohstand
/// (`CutRepair::resolve`).
fn uebernehme_render_master(project: &mut Project, cut: &Value) -> Result<(), String> {
    let Some(raw) = cut.get("renderMaster") else {
        return Ok(());
    };
    if raw.is_null() {
        project
            .extensions
            .remove(crate::audio::masterauftrag::MASTER_AUFTRAG_SCHLUESSEL);
        return Ok(());
    }
    let auftrag: crate::audio::masterauftrag::MasterSchnappschuss =
        serde_json::from_value(raw.clone())
            .map_err(|e| format!("Gespeicherter Masterauftrag ungültig: {e}"))?;
    auftrag.in_projekt_speichern(project)
}

fn import_cut(
    project: &mut Project,
    cut: &Value,
    notices: &mut Vec<String>,
) -> Result<CutRepair, String> {
    let tempo = number(cut, "tempo", 120.0);
    project.tempo = match cut.get("tempoKarte").filter(|v| !v.is_null()) {
        Some(raw) => {
            serde_json::from_value(raw.clone()).map_err(|e| format!("TempoKarte ungültig: {e}"))?
        }
        None => TempoMap::constant(tempo),
    };
    let uhr = crate::projekt::schnittuhr::SchnittUhr::neu(tempo, Some(&project.tempo))?;
    uebernehme_render_master(project, cut)?;
    project.master.channel.gain_db = number(cut, "masterDb", 0.0);
    let rows = if let Some(rows) = cut.get("spuren").and_then(Value::as_array) {
        rows.clone()
    } else {
        vec![Value::Null; integer(cut, "spuren", 8).clamp(1, 16) as usize]
    };
    if rows.is_empty() {
        return Err("Altprojekt hat keine Spuren".into());
    }
    let sent = cut_repair_sent(cut, rows.len())?;
    let mut rejected = Vec::new();
    let master_id = project.master.id.clone();
    let mut track_ids = Vec::new();
    for (index, row) in rows.iter().enumerate() {
        let track_id = id(project, "track", &format!("cut:{index}"));
        let mut lane = channel(row);
        // `eingefroren` ist kein Spurparameter, sondern ein Zustand der Clips: Die Sicht
        // sagt ihn an der Zeile, der Rohspiegel hält ihn nicht — er bliebe nach dem Auftauen
        // als stehengebliebenes „wahr“ im Dokument.
        lane.legacy_parameters.remove("eingefroren");
        project.tracks.push(Track {
            id: track_id.clone(),
            name: text(row, "name", &format!("Spur {}", index + 1)).into(),
            enabled: true,
            deck_id: None,
            color: integer(row, "farbe", (index % 8) as u64) as u32,
            height: number(row, "hoehe", 110.0),
            content: TrackContent::Audio,
            channel: lane,
        });
        project.arrangements[0].track_ids.push(track_id.clone());
        track_route(project, &track_id, RoutePort::Master(master_id.clone()));
        track_ids.push(track_id);
    }
    let mut length = 0.0f64;
    for (index, clip) in array(cut, "clips").iter().enumerate() {
        // Die Bedingung steht an einer Stelle (`cut_clip_rejection`); was sie ablehnt, ist
        // hier kein Clip des Dokuments — wohl aber ein Rohstand, der bleibt.
        if let Some(reason) = cut_clip_rejection(clip, track_ids.len()) {
            notices.push(format!(
                "Schnittclip {} bleibt zur Reparatur im Rohstand: {reason}",
                index + 1
            ));
            rejected.push(cut_repair_entry(clip, &reason));
            continue;
        }
        let track = integer(clip, "spur", u64::MAX) as usize;
        let start = number(clip, "startTakt", -1.0);
        let duration = number(clip, "laengeTakte", 0.0);
        let path = text(clip, "pfad", "");
        let clip_id = cut_clip_id(project, clip, index);
        if project.clips.iter().any(|c| c.id == clip_id) {
            return Err("Altprojekt hat doppelte Clipkennungen".into());
        }
        let source_id = source(project, path, clip)?;
        let interval = number(clip, "intervallS", 0.0);
        let raw_ratio = if interval > 0.0 {
            60.0 / interval / tempo
        } else {
            1.0
        };
        let warp_enabled = clip.get("warp").and_then(Value::as_bool).unwrap_or(
            clip.get("warpKontext")
                .is_some_and(|value| !value.is_null())
                || clip
                    .get("warpMarker")
                    .and_then(Value::as_array)
                    .is_some_and(|value| !value.is_empty())
                || (interval > 0.0 && (raw_ratio - 1.0).abs() <= 0.08),
        );
        // Same effective range as the existing Schnitt-v2 renderer.
        let ratio = if warp_enabled && (raw_ratio - 1.0).abs() <= 0.080_001 {
            (raw_ratio * 1_000_000.0).round() / 1_000_000.0
        } else {
            1.0
        };
        let source_start = number(clip, "quelleStartS", 0.0);
        let (warp, source_duration) = cut_local_warp(
            project,
            clip,
            &clip_id,
            source_start,
            duration,
            &uhr,
            Warp {
                enabled: warp_enabled,
                ratio,
                ..Warp::default()
            },
        )?;
        project.clips.push(Clip {
            id: clip_id,
            name: text(clip, "name", path).into(),
            muted: yes(clip, "stumm"),
            color: clip
                .get("farbe")
                .and_then(Value::as_u64)
                .filter(|c| *c < 8)
                .map(|c| c as u32),
            arrangement_id: project.root_arrangement_id.clone(),
            track_id: track_ids[track].clone(),
            start: bars(start)?,
            duration: bars(duration)?,
            gain_db: db(clip, 0.0),
            fades: Fades {
                fade_in: bars(number(clip, "einblendTakte", 0.0))?,
                fade_out: bars(number(clip, "ausblendTakte", 0.0))?,
                in_curve: text(clip, "einblendKurve", "auto").to_string(),
                out_curve: text(clip, "ausblendKurve", "auto").to_string(),
                minimum_ms: 5.0,
            },
            content: ClipContent::Audio {
                source_id,
                source_start: SourceTime(source_start),
                source_duration,
                warp,
            },
            processing: Vec::new(),
            // Ein Clip aus dem Altformat ohne diese Felder kennt keine Formung. Ein Duplikat
            // oder ein eingefügter Clip bekommt, was die Fläche von seinem Original kopiert
            // hat.
            polarity: yes(clip, "polaritaet"),
            offset_ms: pegel::versatz_sauber(number(clip, "versatzMs", 0.0)),
            pitch_semitones: pegel::halbtoene_sauber(number(clip, "tonhoeheHalbtoene", 0.0)),
            pitch_mode: cut_pitch_mode(clip),
        });
        length = length.max(start + duration);
    }
    for (index, marker) in array(cut, "marken").iter().enumerate() {
        let marker_id = id(project, "marker", &format!("cut:{index}"));
        project.arrangements[0].markers.push(Marker {
            id: marker_id,
            name: text(marker, "name", "").into(),
            at: bars(number(marker, "takt", 0.0))?,
        });
    }
    for (index, region) in array(cut, "regionen").iter().enumerate() {
        let region_id = id(project, "region", &format!("cut:{index}"));
        project.arrangements[0].regions.push(Region {
            id: region_id,
            name: text(region, "name", "").into(),
            start: bars(number(region, "vonTakt", 0.0))?,
            end: bars(number(region, "bisTakt", 0.0))?,
        });
    }
    project.arrangements[0].length = bars(length)?;
    Ok(CutRepair { sent, rejected })
}

fn import_mixture(project: &mut Project, mix: &Value, notices: &mut Vec<String>) {
    project.master.channel.gain_db = number(mix, "masterGainDb", project.master.channel.gain_db);
    project.master.channel.legacy_parameters = parameters(mix);
    if let Some(eq) = mix.get("masterEq").and_then(Value::as_array) {
        for (band, value) in project.master.channel.eq.iter_mut().zip(eq) {
            *band = value.as_f64().unwrap_or(0.5);
        }
    }
    project.master.channel.isolator = mix
        .get("masterIsolator")
        .and_then(Value::as_bool)
        .unwrap_or(true);
    project.master.channel.filter.position = number(mix, "masterFilter", 0.0);
    project.master.channel.filter.resonance =
        number(mix, "masterGuete", project.master.channel.filter.resonance);
    project.master.channel.filter.kind = filter_kind(mix, "masterFilterTyp");
    project.master.mode = mix
        .get("masterModus")
        .and_then(|v| serde_json::from_value(v.clone()).ok())
        .unwrap_or(MasterMode::Legacy);
    project.master.drive_db = number(mix, "masterDriveDb", 0.0);
    project.master.limiter.level = integer(mix, "limiter", 0).min(255) as u8;
    project.mixer.crossfader = number(mix, "crossfader", 0.0);
    project.mixer.curve = match text(mix, "kurve", "mix").to_ascii_lowercase().as_str() {
        "club" => CrossfaderCurve::Club,
        "cut" => CrossfaderCurve::Cut,
        _ => CrossfaderCurve::Mix,
    };
    project.mixer.curve_value = mix.get("kurveWert").and_then(Value::as_f64);
    if let Some(cut_in) = mix.get("cutIn").and_then(Value::as_array) {
        for (target, value) in project.mixer.cut_in.iter_mut().zip(cut_in) {
            *target = value.as_f64().unwrap_or(0.0);
        }
    }
    project.mixer.hamster = yes(mix, "hamster");
    project.mixer.cue_mix = number(mix, "cueMix", project.mixer.cue_mix);
    project.mixer.cue_gain_db = number(mix, "cuePegelDb", project.mixer.cue_gain_db);
    project.mixer.booth_gain_db = number(mix, "boothPegelDb", project.mixer.booth_gain_db);
    project.mixer.test_tone_hz = number(mix, "testHz", project.mixer.test_tone_hz);
    project.mixer.test_tone_gain_db = number(mix, "testGainDb", project.mixer.test_tone_gain_db);
    project.mixer.sequencer_target_deck = mix
        .get("seqZiel")
        .and_then(Value::as_u64)
        .and_then(|value| u8::try_from(value).ok());
    project.sync.coupled_tempo_bpm = mix
        .get("tempoBpm")
        .and_then(Value::as_f64)
        .filter(|tempo| *tempo > 0.0);
    if mix.get("seqFxTyp").is_some() {
        let effect_id = id(project, "effect", "sequencer");
        project.mixer.sequencer_effect = Some(Effect {
            id: effect_id,
            kind: effect_kind(mix.get("seqFxTyp")),
            enabled: true,
            bypassed: false,
            mix: 1.0,
            beats: number(mix, "seqFxBeats", 0.5),
            length: number(mix, "seqFxLaenge", 0.5),
            damping: number(mix, "seqFxDaempfung", 0.35),
            parameters: Parameters::new(),
        });
    }
    if mix.get("effektTyp").is_some() {
        let effect_id = id(project, "effect", "master");
        project.mixer.master_effect = Some(Effect {
            id: effect_id,
            kind: effect_kind(mix.get("effektTyp")),
            enabled: number(mix, "effektSend", 0.0) > 0.0,
            bypassed: false,
            mix: number(mix, "effektSend", 0.0),
            beats: number(mix, "effektBeats", 0.5),
            length: number(mix, "effektLaenge", 0.5),
            damping: number(mix, "effektDaempfung", 0.35),
            parameters: Parameters::new(),
        });
    }
    if mix.get("masterModus").is_none() {
        notices.push("Bisheriger Masterklang wird als Legacy wiederhergestellt".into());
    }
    let active = integer(mix, "aktiveKanaele", 2).min(16);
    for deck in &mut project.decks {
        let i = usize::from(deck.address);
        deck.enabled = u64::from(deck.address) < active;
        deck.channel.gain_db = mix
            .get("deckGainDb")
            .and_then(|v| v.get(i))
            .and_then(Value::as_f64)
            .unwrap_or(-6.0);
        deck.channel.trim_db = mix
            .get("deckTrimDb")
            .and_then(|v| v.get(i))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        if let Some(eq) = mix
            .get("eq")
            .and_then(|v| v.get(i))
            .and_then(Value::as_array)
        {
            for (band, value) in deck.channel.eq.iter_mut().zip(eq) {
                *band = value.as_f64().unwrap_or(0.5);
            }
        }
        deck.channel.isolator = mix
            .get("isolator")
            .and_then(|v| v.get(i))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        let at = |key: &str| mix.get(key).and_then(|v| v.get(i));
        deck.channel.filter.position = at("filter").and_then(Value::as_f64).unwrap_or(0.0);
        deck.channel.filter.resonance = at("guete")
            .and_then(Value::as_f64)
            .unwrap_or(deck.channel.filter.resonance);
        deck.channel.filter.kind = match at("filterTyp")
            .and_then(Value::as_str)
            .unwrap_or("sweep")
            .to_ascii_lowercase()
            .as_str()
        {
            "lp" => FilterKind::Lp,
            "hp" => FilterKind::Hp,
            "bp" => FilterKind::Bp,
            _ => FilterKind::Sweep,
        };
        deck.channel.filter.boost_db = at("boostDb")
            .and_then(Value::as_f64)
            .unwrap_or(deck.channel.filter.boost_db);
        deck.channel.filter.cut_db = at("cutDb")
            .and_then(Value::as_f64)
            .unwrap_or(deck.channel.filter.cut_db);
        if let Some(crossovers) = at("eqTrennung").and_then(Value::as_array) {
            for (target, value) in deck.channel.filter.crossover_hz.iter_mut().zip(crossovers) {
                *target = value.as_f64().unwrap_or(*target);
            }
        }
        deck.channel.crossfader_assignment = at("xfadeSeite")
            .map(|value| crossfader_assignment(Some(value)))
            .unwrap_or(match i {
                0 => CrossfaderAssignment::A,
                1 => CrossfaderAssignment::B,
                _ => CrossfaderAssignment::Durch,
            });
        deck.channel.pfl = at("pfl").and_then(Value::as_bool).unwrap_or(false);
        deck.channel.effect_send = at("deckSend").and_then(Value::as_f64).unwrap_or(1.0);
    }
}

fn import_decks(
    project: &mut Project,
    value: &Value,
    notices: &mut Vec<String>,
) -> Result<(), String> {
    let decks = value.as_array().ok_or("Deckbestand ist keine Liste")?;
    let mut seen = std::collections::HashSet::new();
    for (index, raw) in decks.iter().enumerate() {
        let address = raw
            .get("deck")
            .and_then(Value::as_str)
            .and_then(|s| {
                if s.len() == 1 {
                    s.as_bytes()[0].to_ascii_lowercase().checked_sub(b'a')
                } else {
                    None
                }
            })
            .map(usize::from)
            .unwrap_or_else(|| integer(raw, "address", index as u64) as usize);
        if address >= 16 || !seen.insert(address) {
            return Err("Altstand hat ungueltige oder doppelte Deckadressen".into());
        }
        let path = text(
            raw,
            "pfad",
            text(raw.get("track").unwrap_or(&Value::Null), "pfad", ""),
        );
        let source_id = if path.is_empty() {
            None
        } else {
            Some(source(project, path, raw.get("track").unwrap_or(raw))?)
        };
        let deck_id = project.decks[address].id.clone();
        let seq = if let Some(seq) = raw.get("sequenzer").filter(|v| !v.is_null()) {
            Some(import_seq(
                project,
                seq,
                &format!("deck:{address}"),
                Some(&deck_id),
                notices,
            )?)
        } else {
            None
        };
        let tempo = raw
            .get("tempoQuelle")
            .or_else(|| raw.get("track").and_then(|v| v.get("tempoQuelle")));
        let analysis = raw
            .get("analyse")
            .or_else(|| raw.get("track").and_then(|v| v.get("analyse")));
        let automatic_grid = analysis.and_then(analysis_grid);
        if let (Some(source_id), Some((grid, _))) = (&source_id, &automatic_grid)
            && let Some(source) = project
                .sources
                .iter_mut()
                .find(|source| &source.id == source_id)
        {
            source.beatgrid = Some(grid.clone());
        }
        let deck_id_for_sync = deck_id.clone();
        let deck = &mut project.decks[address];
        deck.source_id = source_id;
        deck.sequencer = seq;
        deck.enabled = raw.get("enabled").and_then(Value::as_bool).unwrap_or(true);
        deck.source_mode = match text(raw, "inhalt", "track") {
            "sequenzer" => SourceMode::Sequencer,
            "layered" => SourceMode::Layered,
            _ => SourceMode::Audio,
        };
        deck.transport.source_position = SourceTime(number(raw, "positionS", 0.0));
        deck.transport.playing = yes(raw, "laeuft");
        deck.transport.pitch_ratio =
            number(raw, "pitch", 1.0 + number(raw, "pitchProzent", 0.0) / 100.0);
        deck.transport.keylock = yes(raw, "keylock");
        deck.transport.sync_hold = yes(raw, "syncDauer");
        deck.transport.follows_global_tempo = yes(raw, "folgtTempo");
        deck.transport.hotcues = array(raw, "hotcues")
            .iter()
            .map(|v| v.as_f64().map(SourceTime))
            .collect();
        deck.transport.cue = raw.get("cueS").and_then(Value::as_f64).map(SourceTime);
        let loop_from = number(raw, "loopVonS", 0.0);
        let loop_to = number(raw, "loopBisS", 0.0);
        deck.transport.loop_range =
            (loop_from >= 0.0 && loop_to > loop_from).then_some(SourceRange {
                start: SourceTime(loop_from),
                end: SourceTime(loop_to),
            });
        deck.transport.loop_enabled = yes(raw, "loopAn") && deck.transport.loop_range.is_some();
        if let Some((grid, bpm)) = automatic_grid {
            deck.tempo_source = DeckTempoSource {
                kind: TempoSourceKind::Auto,
                bpm: Some(bpm),
                anchor: grid.anchor,
            };
        }
        if yes(raw, "loopAn") && deck.transport.loop_range.is_none() {
            notices.push(format!(
                "Deck {}: ungueltiger Loop bleibt ausgeschaltet; Grenzen stehen im Rohstand",
                address + 1
            ));
        }
        if let Some(tempo) = tempo.filter(|v| !v.is_null()) {
            let bpm = tempo
                .get("bpm")
                .and_then(Value::as_f64)
                .filter(|bpm| bpm.is_finite() && (20.0..=400.0).contains(bpm));
            let anchor = number(tempo, "anchorS", f64::NAN);
            if bpm.is_some() && anchor.is_finite() && anchor >= 0.0 {
                deck.tempo_source = DeckTempoSource {
                    kind: match text(tempo, "art", "manuell") {
                        "tap" => TempoSourceKind::Tap,
                        "auto" => TempoSourceKind::Auto,
                        _ => TempoSourceKind::Manuell,
                    },
                    bpm,
                    anchor: SourceTime(anchor),
                };
            } else {
                notices.push(format!(
                    "Deck {}: ungueltige Tempoquelle bleibt im Rohstand; die sichere Analyse gilt",
                    address + 1
                ));
            }
        }
        if yes(raw, "syncMaster") {
            if project.sync.master_deck_id.is_some() {
                notices.push(format!(
                    "Deck {}: weiterer Sync-Master bleibt im Rohstand; der erste Master gilt",
                    address + 1
                ));
            } else {
                project.sync.master_deck_id = Some(deck_id_for_sync);
            }
        }
        if let Some(effect) = raw.get("kanalEffekt").filter(|value| value.is_object()) {
            let effect_id = id(project, "effect", &format!("deck:{address}:insert"));
            project.decks[address].channel.effects.push(Effect {
                id: effect_id,
                kind: effect_kind(effect.get("typ")),
                enabled: !yes(effect, "umgangen"),
                bypassed: yes(effect, "umgangen"),
                mix: number(effect, "anteil", 0.0),
                beats: number(effect, "beats", 0.5),
                length: number(effect, "laenge", 0.5),
                damping: number(effect, "daempfung", 0.35),
                parameters: parameters(effect),
            });
        }
    }
    Ok(())
}

fn import_global(
    project: &mut Project,
    seq: &Value,
    notices: &mut Vec<String>,
) -> Result<(), String> {
    let mut seq = seq.clone();
    if !seq.is_object() {
        return Err("Globaler Sequenzer ist kein Objekt".into());
    }
    for (old, new) in [
        ("seqGainDb", "gainDb"),
        ("seqStimmeGainDb", "stimmenGainDb"),
        ("seqStimmeEq", "stimmenEq"),
        ("seqStimmeIsolator", "stimmenIsolator"),
        ("seqStimmeFilter", "stimmenFilter"),
        ("seqStimmeGuete", "stimmenGuete"),
        ("seqStimmeFilterTyp", "stimmenFilterTyp"),
    ] {
        if seq.get(new).is_none()
            && let Some(value) = project.master.channel.legacy_parameters.get(old)
        {
            seq[new] = value.clone();
        }
    }
    let global_id = id(project, "sequencer", "global");
    let state = import_seq(project, &seq, "global", Some(&global_id), notices)?;
    let track_ids = project
        .tracks
        .iter()
        .filter(|t| {
            t.id.0.contains(":track:")
                && t.channel
                    .legacy_parameters
                    .get("legacyOwner")
                    .and_then(Value::as_str)
                    == Some("global")
        })
        .map(|t| t.id.clone())
        .collect();
    project.routes.push(Route {
        id: id(project, "route", "global"),
        from: RoutePort::GlobalSequencer(global_id.clone()),
        to: RoutePort::Master(project.master.id.clone()),
        gain_db: 0.0,
        enabled: true,
        pre_fader: false,
    });
    project.global_sequencer = Some(GlobalSequencer {
        id: global_id,
        track_ids,
        state,
    });
    Ok(())
}

fn import_library(
    project: &mut Project,
    patterns: &Value,
    notices: &mut Vec<String>,
) -> Result<(), String> {
    for (index, pattern) in patterns
        .as_array()
        .ok_or("Musterspeicher ist keine Liste")?
        .iter()
        .enumerate()
    {
        let key = format!("library:{}", text(pattern, "id", &format!("index:{index}")));
        import_seq(project, pattern, &key, None, notices)?;
    }
    Ok(())
}

fn import_seq(
    project: &mut Project,
    seq: &Value,
    key: &str,
    owner: Option<&ObjectId>,
    notices: &mut Vec<String>,
) -> Result<SequencerState, String> {
    if !seq.is_object() {
        return Err("Sequenzerbestand ist kein Objekt".into());
    }
    let explicit_slots = array(seq, "slots");
    let all_patterns = array(seq, "musterAlle");
    let slots = if !explicit_slots.is_empty() {
        explicit_slots
    } else if !all_patterns.is_empty() {
        all_patterns
            .into_iter()
            .enumerate()
            .map(|(index, pattern)| {
                let mut slot = seq.clone();
                slot["muster"] = pattern;
                for (source, target) in [
                    ("notenAlle", "notenStimmen"),
                    ("gatesAlle", "gates"),
                    ("velocityAlle", "velocity"),
                    ("ratchetAlle", "ratchet"),
                    ("automationAlle", "automation"),
                ] {
                    if let Some(value) = seq.get(source).and_then(|v| v.get(index)) {
                        slot[target] = value.clone();
                    }
                }
                slot
            })
            .collect()
    } else {
        vec![seq.clone()]
    };
    if slots.len() > crate::audio::SLOTS {
        notices.push(format!(
            "{key}: mehr als acht Slots bleiben als freie Patterns erhalten"
        ));
    }
    // Vor dem Anlegen irgendeiner Spur prüfen; niemals überzählige Spuren abschneiden.
    const VOICE_FIELDS: &[&str] = &[
        "muster",
        "notenStimmen",
        "velocity",
        "ratchet",
        "ratchets",
        "klaenge",
        "klangWerte",
        "clipPfade",
        "clipAusschnitte",
        "choke",
        "stimmenGainDb",
        "stimmenEq",
        "stimmenIsolator",
        "stimmenFilter",
        "stimmenGuete",
        "stimmenFilterTyp",
        "stimmenSend",
    ];
    if integer(seq, "stimmen", crate::audio::VORGABE_STIMMEN as u64)
        > crate::audio::MAX_STIMMEN as u64
        || std::iter::once(seq).chain(slots.iter()).any(|s| {
            VOICE_FIELDS.iter().any(|f| {
                s.get(*f)
                    .and_then(Value::as_array)
                    .is_some_and(|a| a.len() > crate::audio::MAX_STIMMEN)
            })
        })
    {
        return Err(format!(
            "Ein Sequenzer darf hoechstens {} Instrumentenspuren fuehren",
            crate::audio::MAX_STIMMEN
        ));
    }
    let active = integer(seq, "stimmen", crate::audio::VORGABE_STIMMEN as u64)
        .clamp(1, crate::audio::MAX_STIMMEN as u64) as usize;
    let width = std::iter::once(seq)
        .chain(slots.iter())
        .flat_map(|s| {
            VOICE_FIELDS
                .iter()
                .map(move |f| s.get(*f).and_then(Value::as_array).map_or(0, Vec::len))
        })
        .max()
        .unwrap_or(0)
        .max(active)
        .min(crate::audio::MAX_STIMMEN);
    let legacy_voices = slots
        .iter()
        .map(|s| {
            s.get("muster")
                .and_then(Value::as_array)
                .map_or(0, Vec::len)
        })
        .max()
        .unwrap_or(0)
        .max(active);
    let voices = if width > crate::audio::ALT_SPURBREITE {
        width
    } else {
        legacy_voices
    };
    let deck_id = owner
        .filter(|id| project.decks.iter().any(|d| &d.id == *id))
        .cloned();
    let mut tracks = Vec::new();
    let mut modes = Vec::new();
    for voice in 0..voices {
        let track_id = id(project, "track", &format!("{key}:{voice}"));
        let sound_name = seq
            .get("klaenge")
            .and_then(|v| v.get(voice))
            .and_then(Value::as_str)
            .unwrap_or_else(|| crate::audio::Klangart::vorgabe(voice).name());
        let path = seq
            .get("clipPfade")
            .and_then(|v| v.get(voice))
            .and_then(Value::as_str);
        let sample = path
            .filter(|p| !p.is_empty())
            .map(|path| source(project, path, &Value::Null))
            .transpose()?;
        // Gerätestimmen mit Gate-Rolle (Charon, Lethe, Makaria) halten ihre Töne wie das Projekt
        // der Oberfläche.
        let mode = if sample.is_none()
            && (matches!(
                sound_name,
                "bass" | "sub" | "acid" | "epiano" | "pad" | "lead" | "pluck"
            ) || crate::audio::geraete::stimme_haelt_gate(sound_name))
        {
            NoteMode::Gate
        } else {
            NoteMode::OneShot
        };
        let mut instrument_parameters = Parameters::new();
        if let Some(value) = seq
            .get("clipAusschnitte")
            .and_then(|v| v.get(voice))
            .filter(|v| !v.is_null())
        {
            if sample.is_none() {
                return Err("Ein Ausschnitt braucht eine Originalquelle".into());
            }
            let ausschnitt: crate::audio::SampleAusschnitt = serde_json::from_value(value.clone())
                .map_err(|e| format!("Sampler-Ausschnitt ist ungültig: {e}"))?;
            let ende = ausschnitt
                .anfang
                .checked_add(ausschnitt.laenge)
                .ok_or("Sampler-Ausschnitt hat keine gültige Grenze")?;
            ausschnitt.pruefe(crate::ressourcen::pcm_stream::Quelleninfo {
                abtastrate: ausschnitt.abtastrate,
                kanaele: 2,
                frames: Some(ende),
            })?;
            instrument_parameters.insert("sampleAusschnitt".into(), value.clone());
        }

        for parameter in crate::audio::KlangParam::ALLE {
            let value = seq
                .get("klangWerte")
                .and_then(|v| v.get(voice))
                .and_then(|v| v.get(parameter.index()))
                .and_then(Value::as_f64)
                .unwrap_or_else(|| canonical_audio_default(parameter.vorgabe()));
            instrument_parameters.insert(parameter.name().into(), json!(value));
        }
        let mut channel = ChannelSettings::default();
        channel
            .legacy_parameters
            .insert("legacyOwner".into(), json!(key));
        for field in [
            "stimmenEq",
            "stimmenIsolator",
            "stimmenFilter",
            "stimmenGuete",
            "stimmenFilterTyp",
            "stimmenGainDb",
        ] {
            if let Some(value) = seq.get(field).and_then(|v| v.get(voice)) {
                channel
                    .legacy_parameters
                    .insert(field.into(), value.clone());
            }
        }
        if let Some(eq) = seq
            .get("stimmenEq")
            .and_then(|v| v.get(voice))
            .and_then(Value::as_array)
        {
            for (band, value) in channel.eq.iter_mut().zip(eq) {
                *band = value.as_f64().unwrap_or(0.5);
            }
        }
        channel.gain_db = seq
            .get("stimmenGainDb")
            .and_then(|v| v.get(voice))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        channel.isolator = seq
            .get("stimmenIsolator")
            .and_then(|v| v.get(voice))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        channel.filter.position = seq
            .get("stimmenFilter")
            .and_then(|v| v.get(voice))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        channel.filter.resonance = seq
            .get("stimmenGuete")
            .and_then(|v| v.get(voice))
            .and_then(Value::as_f64)
            .unwrap_or(channel.filter.resonance);
        channel.filter.kind = match seq
            .get("stimmenFilterTyp")
            .and_then(|v| v.get(voice))
            .and_then(Value::as_str)
            .unwrap_or("sweep")
            .to_ascii_lowercase()
            .as_str()
        {
            "lp" => FilterKind::Lp,
            "hp" => FilterKind::Hp,
            "bp" => FilterKind::Bp,
            _ => FilterKind::Sweep,
        };
        channel.effect_send = seq
            .get("stimmenSend")
            .and_then(|v| v.get(voice))
            .and_then(Value::as_f64)
            .unwrap_or(0.0);
        project.tracks.push(Track {
            id: track_id.clone(),
            name: format!("{key} {}", voice + 1),
            enabled: voice < active,
            deck_id: deck_id.clone(),
            color: (voice % 8) as u32,
            height: 110.0,
            content: TrackContent::Instrument {
                instrument: Instrument {
                    name: sound_name.into(),
                    sample_source_id: sample,
                    root_note: 36,
                    voice_mode: VoiceMode::MonoRetrigger,
                    note_mode: mode,
                    voice_limit: 1,
                    glide_ms: 0.0,
                    choke_group: seq
                        .get("choke")
                        .and_then(|v| v.get(voice))
                        .and_then(Value::as_u64)
                        .unwrap_or(0)
                        .min(4) as u8,
                    parameters: instrument_parameters,
                },
            },
            channel,
        });
        project.arrangements[0].track_ids.push(track_id.clone());
        if let Some(deck_id) = &deck_id {
            project
                .decks
                .iter_mut()
                .find(|d| &d.id == deck_id)
                .expect("known deck")
                .track_ids
                .push(track_id.clone());
            track_route(project, &track_id, RoutePort::Deck(deck_id.clone()));
        } else if key == "global" {
            track_route(
                project,
                &track_id,
                RoutePort::GlobalSequencer(
                    owner.ok_or("Globaler Sequenzer braucht Kennung")?.clone(),
                ),
            );
        }
        // Library tracks have no live route until a pattern is assigned.
        tracks.push(track_id);
        modes.push(mode);
    }
    let raw_swing = number(seq, "swing", 0.5);
    let raw_humanize_ms = number(seq, "humanizeMs", 0.0);
    let raw_humanize_velocity = number(seq, "humanizeVelocity", 0.0);
    if !(0.5..=0.75).contains(&raw_swing)
        || !(0.0..=30.0).contains(&raw_humanize_ms)
        || !(0.0..=0.5).contains(&raw_humanize_velocity)
    {
        notices.push(format!(
            "{key}: Groovewerte wurden auf den ausfuehrbaren Bereich begrenzt; Rohwerte bleiben erhalten"
        ));
    }
    let groove = Groove {
        swing: raw_swing.clamp(0.5, 0.75),
        humanize_ms: raw_humanize_ms.clamp(0.0, 30.0),
        humanize_velocity: raw_humanize_velocity.clamp(0.0, 0.5),
        seed: integer(seq, "seed", 0),
        shuffle: None,
    };
    let mut pattern_ids = Vec::new();
    for (slot_index, slot) in slots.iter().enumerate() {
        let pattern_id = id(project, "pattern", &format!("{key}:{slot_index}"));
        let mut notes = Vec::new();
        for voice in 0..voices {
            for step in 0..crate::audio::SCHRITTE {
                if slot
                    .get("muster")
                    .and_then(|v| v.get(voice))
                    .and_then(|v| v.get(step))
                    .and_then(Value::as_bool)
                    != Some(true)
                {
                    continue;
                }
                let cell = |field: &str| {
                    slot.get(field)
                        .and_then(|v| v.get(voice))
                        .and_then(|v| v.get(step))
                        .and_then(Value::as_u64)
                };
                let pitch = cell("notenStimmen")
                    .or_else(|| {
                        if voice == 3 {
                            slot.get("noten")
                                .and_then(|v| v.get(step))
                                .and_then(Value::as_u64)
                        } else {
                            None
                        }
                    })
                    .unwrap_or(if voice == 3 {
                        integer(slot, "note", integer(seq, "note", 36))
                    } else {
                        36
                    })
                    .min(127) as u8;
                let gate = if modes[voice] == NoteMode::Gate {
                    slot.get("gates")
                        .and_then(|v| v.get(step))
                        .and_then(Value::as_u64)
                        .unwrap_or(1)
                        .clamp(1, 16)
                } else {
                    1
                };
                notes.push(Note {
                    id: id(
                        project,
                        "note",
                        &format!("{key}:{slot_index}:{voice}:{step}"),
                    ),
                    track_id: tracks[voice].clone(),
                    start: MusicalTime::ticks(step as i64 * 240),
                    duration: MusicalTime::ticks(gate as i64 * 240),
                    pitch,
                    velocity: cell("velocity").unwrap_or(100).clamp(1, 127) as u8,
                    release_velocity: 0,
                    mode: modes[voice],
                    ratchet: cell("ratchet")
                        .or_else(|| cell("ratchets"))
                        .unwrap_or(1)
                        .clamp(1, 4) as u8,
                    original_start: None,
                    ratchet_shape: None,
                    flam: None,
                    chance: None,
                    runde: None,
                    silbe: None,
                });
            }
        }
        let mut automation_ids = Vec::new();
        if let Some(automation) = slot.get("automation").filter(|v| v.is_object()) {
            let lane_id = id(project, "automation", &format!("{key}:{slot_index}"));
            let bass_filter = text(automation, "ziel", "bassFilter") == "bassFilter";
            let target_id = if bass_filter {
                tracks.get(3).cloned().unwrap_or_else(|| pattern_id.clone())
            } else {
                owner.cloned().unwrap_or_else(|| pattern_id.clone())
            };
            let start = integer(automation, "start", 0).min(15) as i64 * 240;
            let duration = integer(automation, "laenge", 16).clamp(1, 16) as i64 * 240;
            let points = [(start, "von", 0.0), (start + duration, "bis", 1.0)]
                .into_iter()
                .enumerate()
                .map(|(index, (tick, field, default))| AutomationPoint {
                    id: id(
                        project,
                        "automation-point",
                        &format!("{key}:{slot_index}:{index}"),
                    ),
                    at: MusicalTime::ticks(tick),
                    value: number(automation, field, default),
                    curve: "linear".into(),
                })
                .collect();
            project.automation.push(AutomationLane {
                id: lane_id.clone(),
                target_id,
                effect_id: None,
                rhythmus: None,
                parameter: if bass_filter {
                    "bassFilter".into()
                } else {
                    "linearGain".into()
                },
                enabled: yes(automation, "an"),
                mode: AutomationMode::Read,
                points,
            });
            automation_ids.push(lane_id);
        }
        project.patterns.push(Pattern {
            id: pattern_id.clone(),
            name: text(slot, "name", &format!("{key} {}", slot_index + 1)).into(),
            owner_id: owner.cloned(),
            length: MusicalTime::ticks(3840),
            notes: notes.into(),
            groove: groove.clone(),
            automation_ids,
            tempo_bpm: None,
        });
        pattern_ids.push(pattern_id);
    }
    let selected = integer(seq, "platz", 0).min((pattern_ids.len() - 1) as u64) as usize;
    let playing =
        integer(seq, "klingt", selected as u64).min((pattern_ids.len() - 1) as u64) as usize;
    let chain_length = integer(seq, "kettenLaenge", 0) as usize;
    let chain = array(seq, "kette")
        .iter()
        .take(chain_length)
        .filter_map(|part| {
            let slot = part.get(0)?.as_u64()? as usize;
            Some(PatternRepeat::new(
                pattern_ids.get(slot)?.clone(),
                part.get(1)?.as_u64()?.clamp(1, 64) as u32,
            ))
        })
        .collect::<Vec<_>>();
    let chain_complete = chain.len() == chain_length;
    if chain_length > 0 && !chain_complete {
        notices.push(format!(
            "{key}: unvollstaendige Musterkette bleibt ausgeschaltet; Rohwerte bleiben erhalten"
        ));
    }
    let raw_tempo = number(seq, "bpm", 128.0);
    if !(40.0..=220.0).contains(&raw_tempo) {
        notices.push(format!(
            "{key}: Tempo wurde auf den ausfuehrbaren Bereich begrenzt; Rohwert bleibt erhalten"
        ));
    }
    Ok(SequencerState {
        selected_pattern_id: pattern_ids[selected].clone(),
        playing_pattern_id: pattern_ids[playing].clone(),
        pattern_ids,
        chain,
        chain_enabled: chain_length > 0 && chain_complete,
        tempo_bpm: raw_tempo.clamp(40.0, 220.0),
        playing: yes(seq, "laeuft"),
        gain_db: number(seq, "gainDb", -6.0),
        groove,
        // Das alte Muster kennt keinen Mix.
        mix: None,
    })
}

// ---------------------------------------------------------------------------
// Der Rückweg: das 16-Schritt-Raster als Sicht auf das kanonische Muster.
//
// `import_seq` oben ist der Hinweg — aus jeder gesetzten Zelle wird eine Note.

/// Ticks je Sechzehntel — 960 PPQ durch vier, dieselbe Zahl wie beim Hinweg.
const GRID_TICKS: i64 = 240;

/// Eine Note, so wie das Raster sie zeigt: eine Zelle mit Torlänge.
struct GridCell {
    voice: usize,
    step: usize,
    gate: i64,
    /// Stelle der Note in `Pattern::notes` — die Zelle beschreibt sie, sie
    /// ersetzt sie nicht.
    note: usize,
}

/// Die Stimmen eines Sequenzers in ihrer Reihenfolge, samt seinem Zustand.
///
/// `owner` ist die Kennung, die auch `Pattern::owner_id` trägt: die des
/// Decks oder die des globalen Sequenzers.
fn sequencer_voices<'a>(
    project: &'a Project,
    owner: &ObjectId,
) -> Option<(Vec<&'a Track>, &'a SequencerState)> {
    let (track_ids, state) = match project.global_sequencer.as_ref() {
        Some(global) if &global.id == owner => (global.track_ids.as_slice(), &global.state),
        _ => {
            let deck = project.decks.iter().find(|deck| &deck.id == owner)?;
            (deck.track_ids.as_slice(), deck.sequencer.as_ref()?)
        }
    };
    let voices = track_ids
        .iter()
        .filter_map(|id| project.tracks.iter().find(|track| &track.id == id))
        .filter(|track| matches!(track.content, TrackContent::Instrument { .. }))
        .collect();
    Some((voices, state))
}

fn voice_note_mode(track: &Track) -> NoteMode {
    match &track.content {
        TrackContent::Instrument { instrument } => instrument.note_mode,
        _ => NoteMode::OneShot,
    }
}

/// Wo eine Note im Raster läge — oder `None`, wenn das Raster sie nicht
/// darstellen kann.
///
/// Geprüft wird genau das, was [`import_seq`] beim Hinweg erzeugt: Einsatz auf
/// einem Sechzehntel des einen Takts, Dauer in ganzen Sechzehnteln (bei einem
/// One-Shot genau eines, weil der Hinweg dort kein Tor kennt), Spielart der Spur,
/// MIDI-Werte im gültigen Bereich, keine Loslass-Anschlagstärke und kein
/// gemerkter Ursprungseinsatz.
fn grid_place(note: &Note, mode: NoteMode) -> Option<(usize, i64)> {
    let steps = crate::audio::SCHRITTE as i64;
    if note.mode != mode
        || note.release_velocity != 0
        || note.original_start.is_some()
        || note.flam.is_some()
        || note.ratchet_shape.is_some()
        || note.hat_zufall()
        || note.start.sub_tick != 0
        || note.duration.sub_tick != 0
        || note.pitch > 127
        || !(1..=127).contains(&note.velocity)
        || !(1..=4).contains(&note.ratchet)
        || note.start.tick < 0
        || note.start.tick % GRID_TICKS != 0
        || note.duration.tick <= 0
        || note.duration.tick % GRID_TICKS != 0
    {
        return None;
    }
    let step = note.start.tick / GRID_TICKS;
    let gate = note.duration.tick / GRID_TICKS;
    if step >= steps {
        return None;
    }
    match mode {
        NoteMode::OneShot if gate != 1 => None,
        NoteMode::Gate if !(1..=steps).contains(&gate) => None,
        _ => Some((step as usize, gate)),
    }
}

/// Teilt die Noten eines Musters in die Zellen, die das Raster zeigt, und die
/// Stellen der Noten, die es stehen lässt.
///
/// Die zweite Tonhöhe auf derselben Spur und demselben Schritt bleibt frei — das
/// Raster hat dort genau einen Platz. Ebenso eine Gate-Note, deren Tor nicht zu dem
/// passt, das eine andere Stimme im selben Schritt schon gesetzt hat: `gates` ist
/// im Altformat eine Zeile für alle Stimmen, nicht eine je Stimme.
fn grid_cells(
    pattern: &Pattern,
    voice_ids: &[ObjectId],
    modes: &[NoteMode],
) -> (Vec<GridCell>, Vec<usize>) {
    let steps = crate::audio::SCHRITTE;
    let mut taken = vec![false; voice_ids.len() * steps];
    let mut gates: Vec<Option<i64>> = vec![None; steps];
    let mut cells = Vec::new();
    let mut free = Vec::new();
    for (index, note) in pattern.notes.iter().enumerate() {
        let Some(voice) = voice_ids.iter().position(|id| id == &note.track_id) else {
            free.push(index);
            continue;
        };
        let Some((step, gate)) = grid_place(note, modes[voice]) else {
            free.push(index);
            continue;
        };
        if taken[voice * steps + step]
            || (modes[voice] == NoteMode::Gate && *gates[step].get_or_insert(gate) != gate)
        {
            free.push(index);
            continue;
        }
        taken[voice * steps + step] = true;
        cells.push(GridCell {
            voice,
            step,
            gate,
            note: index,
        });
    }
    (cells, free)
}

/// Das 16-Schritt-Raster eines Sequenzers — das Gegenstück zu [`import_seq`].
///
/// Geliefert wird der Sequenzerbestand in der Sprache des Altformats, den derselbe
/// Hinweg wieder einliest. Ein Slot, dessen Muster Noten enthält, die das Raster
/// nicht darstellen kann, trägt zusätzlich `freieNoten` mit ihrer Zahl.
pub fn export_seq(project: &Project, owner: &ObjectId) -> Result<Value, String> {
    let (voices, state) = sequencer_voices(project, owner).ok_or("Sequenzer fehlt im Projekt")?;
    let voice_ids: Vec<ObjectId> = voices.iter().map(|track| track.id.clone()).collect();
    let modes: Vec<NoteMode> = voices.iter().map(|track| voice_note_mode(track)).collect();
    let steps = crate::audio::SCHRITTE;
    let mut slots = Vec::new();
    for pattern_id in &state.pattern_ids {
        let pattern = project
            .patterns
            .iter()
            .find(|pattern| &pattern.id == pattern_id)
            .ok_or("Sequenzerpattern fehlt")?;
        let (cells, free) = grid_cells(pattern, &voice_ids, &modes);
        let mut set = vec![vec![false; steps]; voice_ids.len()];
        let mut pitches = vec![vec![36u64; steps]; voice_ids.len()];
        let mut velocities = vec![vec![100u64; steps]; voice_ids.len()];
        let mut ratchets = vec![vec![1u64; steps]; voice_ids.len()];
        let mut gates = vec![1u64; steps];
        for cell in &cells {
            let note = &pattern.notes[cell.note];
            set[cell.voice][cell.step] = true;
            pitches[cell.voice][cell.step] = u64::from(note.pitch);
            velocities[cell.voice][cell.step] = u64::from(note.velocity);
            ratchets[cell.voice][cell.step] = u64::from(note.ratchet);
            if modes[cell.voice] == NoteMode::Gate {
                gates[cell.step] = cell.gate as u64;
            }
        }
        let mut slot = json!({
            "name": pattern.name,
            "muster": set,
            "notenStimmen": pitches,
            "velocity": velocities,
            "ratchet": ratchets,
            "gates": gates,
        });
        if !free.is_empty() {
            slot["freieNoten"] = json!(free.len());
        }
        slots.push(slot);
    }
    let slot_index = |id: &ObjectId| {
        state
            .pattern_ids
            .iter()
            .position(|pattern_id| pattern_id == id)
            .unwrap_or(0)
    };
    // Eine Kette, die nicht läuft, kann das Altformat nicht ausdrücken: Es
    // kennt nur ihre Länge. Sie bleibt darum im Dokument stehen, statt beim
    // Einlesen von selbst anzugehen.
    let chain: Vec<Value> = if state.chain_enabled {
        state
            .chain
            .iter()
            .filter_map(|part| {
                let slot = state
                    .pattern_ids
                    .iter()
                    .position(|id| id == &part.pattern_id)?;
                Some(json!([slot, part.repeats]))
            })
            .collect()
    } else {
        Vec::new()
    };
    Ok(json!({
        "bpm": state.tempo_bpm,
        "laeuft": state.playing,
        "gainDb": state.gain_db,
        "stimmen": voices
            .iter()
            .take_while(|track| track.enabled)
            .count()
            .clamp(1, crate::audio::MAX_STIMMEN),
        "platz": slot_index(&state.selected_pattern_id),
        "klingt": slot_index(&state.playing_pattern_id),
        "kettenLaenge": chain.len(),
        "kette": chain,
        "swing": state.groove.swing,
        "humanizeMs": state.groove.humanize_ms,
        "humanizeVelocity": state.groove.humanize_velocity,
        "seed": state.groove.seed,
        "klaenge": voices.iter().map(|track| match &track.content {
            TrackContent::Instrument { instrument } => instrument.name.clone(),
            _ => String::new(),
        }).collect::<Vec<_>>(),

        "clipAusschnitte": voices.iter().map(|track| match &track.content {
            TrackContent::Instrument { instrument } => instrument.parameters
                .get("sampleAusschnitt").cloned().unwrap_or(Value::Null),
            _ => Value::Null,
        }).collect::<Vec<_>>(),
        "clipPfade": voices.iter().map(|track| match &track.content {
            TrackContent::Instrument { instrument } => instrument
                .sample_source_id
                .as_ref()
                .and_then(|id| project.sources.iter().find(|source| &source.id == id))
                .map_or(String::new(), |source| source.location.clone()),
            _ => String::new(),
        }).collect::<Vec<_>>(),
        "choke": voices.iter().map(|track| match &track.content {
            TrackContent::Instrument { instrument } => u64::from(instrument.choke_group),
            _ => 0,
        }).collect::<Vec<_>>(),
        "slots": slots,
    }))
}

/// Schreibt einen Rasterslot in sein Muster zurück, ohne freie Noten zu
/// verlieren.
///
/// Ersetzt werden genau die Noten, die [`export_seq`] als Zellen gezeigt hat; jede
/// andere bleibt unverändert stehen — mit ihrer Kennung, ihrer Lage und ihrer
/// Dauer.
///
/// Verschoben wird nichts: Alle geschriebenen Noten bekommen eine Spur des
/// eigenen Sequenzers (`validation.rs`: „Pattern und Instrumentenspuren gehoeren
/// zum adressierten Sequenzer").
pub fn merge_seq(
    project: &mut Project,
    pattern_id: &ObjectId,
    slot: &Value,
) -> Result<usize, String> {
    let mut next = project.clone();
    let pattern_index = next
        .patterns
        .iter()
        .position(|pattern| &pattern.id == pattern_id)
        .ok_or("Muster fehlt im Projekt")?;
    let owner = next.patterns[pattern_index]
        .owner_id
        .clone()
        .ok_or("Ein Muster ohne Sequenzer hat kein Raster")?;
    let (voice_ids, modes): (Vec<ObjectId>, Vec<NoteMode>) = {
        let (voices, _) = sequencer_voices(&next, &owner).ok_or("Sequenzer fehlt im Projekt")?;
        voices
            .iter()
            .map(|track| (track.id.clone(), voice_note_mode(track)))
            .unzip()
    };
    let steps = crate::audio::SCHRITTE;
    let (cells, free) = grid_cells(&next.patterns[pattern_index], &voice_ids, &modes);
    let mut known: std::collections::HashMap<(usize, usize), ObjectId> = cells
        .iter()
        .map(|cell| {
            (
                (cell.voice, cell.step),
                next.patterns[pattern_index].notes[cell.note].id.clone(),
            )
        })
        .collect();
    let kept: Vec<Note> = free
        .iter()
        .map(|index| next.patterns[pattern_index].notes[*index].clone())
        .collect();
    let mut written = Vec::new();
    for (voice, track_id) in voice_ids.iter().enumerate() {
        for step in 0..steps {
            let cell = |field: &str| {
                slot.get(field)
                    .and_then(|value| value.get(voice))
                    .and_then(|value| value.get(step))
                    .and_then(Value::as_u64)
            };
            if slot
                .get("muster")
                .and_then(|value| value.get(voice))
                .and_then(|value| value.get(step))
                .and_then(Value::as_bool)
                != Some(true)
            {
                continue;
            }
            let gate = if modes[voice] == NoteMode::Gate {
                slot.get("gates")
                    .and_then(|value| value.get(step))
                    .and_then(Value::as_u64)
                    .unwrap_or(1)
                    .clamp(1, steps as u64)
            } else {
                1
            };
            written.push(Note {
                id: known.remove(&(voice, step)).unwrap_or_else(|| {
                    id(&next, "note", &format!("{}:{voice}:{step}", pattern_id.0))
                }),
                track_id: track_id.clone(),
                start: MusicalTime::ticks(step as i64 * GRID_TICKS),
                duration: MusicalTime::ticks(gate as i64 * GRID_TICKS),
                pitch: cell("notenStimmen").unwrap_or(36).min(127) as u8,
                velocity: cell("velocity").unwrap_or(100).clamp(1, 127) as u8,
                release_velocity: 0,
                mode: modes[voice],
                ratchet: cell("ratchet").unwrap_or(1).clamp(1, 4) as u8,
                original_start: None,
                ratchet_shape: None,
                flam: None,
                chance: None,
                runde: None,
                silbe: None,
            });
        }
    }
    written.extend(kept);
    next.patterns[pattern_index].notes = written.into();
    next.validate()?;
    *project = next;
    Ok(free.len())
}

/// Rastet eine einzelne Note auf das Sechzehntelraster: Einsatz auf das
/// nächste Sechzehntel, Dauer auf ganze Sechzehntel, mindestens eines.
///
/// Sie wird nirgends von selbst gerufen. Das Raster verändert nichts, was
/// jemand anderswo gesetzt hat.
pub fn snap_to_grid(note: &mut Note) {
    fn snapped(time: MusicalTime) -> i64 {
        let ticks = time.quarters() * f64::from(PPQ) / GRID_TICKS as f64;
        ticks.round() as i64 * GRID_TICKS
    }
    note.start = MusicalTime::ticks(snapped(note.start).max(0));
    note.duration = MusicalTime::ticks(snapped(note.duration).max(GRID_TICKS));
}

/// Rastet jede freie Note eines Musters — der eine Griff hinter dem Knopf „Auf
/// das Raster rasten".
///
/// Die kleine Hülle um [`snap_to_grid`], die der Weg über
/// `server/projekte.rs` braucht: *Welche* Noten frei sind, weiss nur diese
/// Datei — [`grid_cells`] ist ihre Rechnung, und eine zweite daneben wäre
/// eine zweite Wahrheit darüber, was das Raster zeigt.
///
/// Von selbst ruft sie niemand.
pub fn snap_free_notes(project: &mut Project, pattern_id: &ObjectId) -> Result<usize, String> {
    let mut next = project.clone();
    let pattern_index = next
        .patterns
        .iter()
        .position(|pattern| &pattern.id == pattern_id)
        .ok_or("Muster fehlt im Projekt")?;
    let owner = next.patterns[pattern_index]
        .owner_id
        .clone()
        .ok_or("Ein Muster ohne Sequenzer hat kein Raster")?;
    let (voice_ids, modes): (Vec<ObjectId>, Vec<NoteMode>) = {
        let (voices, _) = sequencer_voices(&next, &owner).ok_or("Sequenzer fehlt im Projekt")?;
        voices
            .iter()
            .map(|track| (track.id.clone(), voice_note_mode(track)))
            .unzip()
    };
    let (_, free) = grid_cells(&next.patterns[pattern_index], &voice_ids, &modes);
    for index in free {
        snap_to_grid(&mut next.patterns[pattern_index].notes[index]);
    }
    next.validate()?;
    let (_, rest) = grid_cells(&next.patterns[pattern_index], &voice_ids, &modes);
    *project = next;
    Ok(rest.len())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::zeit::TempoPoint;

    #[test]
    fn direkter_weg_liest_wie_der_baum() {
        let p = Project::with_id(ObjectId("direkt".into()), "Direkt".into());
        let mut wert = serde_json::to_value(&p).unwrap();
        wert["fremdesFeld"] = json!({"a": [1, 2.5, null]});
        wert["klangHerkunft"] = json!({"x": 1});
        let text = wert.to_string();
        let direkt = kanonisch_direkt(&text).expect("Kontrolle: direkt genommen");
        let baum = migrate_with_notices(&wert, "id").unwrap();
        assert_eq!(direkt.project, baum.project);
        assert_eq!(direkt.notices, baum.notices);
        assert_eq!(
            direkt.project.extensions["unmappedDocument"],
            json!({"fremdesFeld": {"a": [1, 2.5, null]}})
        );
        assert_eq!(decode(&text, "id").unwrap(), baum.project);
        // Doppeltes Oberfeld: Der Baum nimmt das letzte.
        let doppelt = text.replacen('{', "{\"name\":\"Zuerst\",", 1);
        assert!(kanonisch_direkt(&doppelt).is_none());
        assert_eq!(decode(&doppelt, "id").unwrap().name, "Direkt");
        // Fremde Version: über den Baum, dieselbe Absage.
        let mut fremd = wert.clone();
        fremd["schemaVersion"] = json!(99);
        assert!(kanonisch_direkt(&fremd.to_string()).is_none());
        assert!(decode(&fremd.to_string(), "id").is_err());
    }

    fn legacy_clip_mit_id(id: Option<&str>) -> Value {
        let mut clip = json!({
            "pfad": "alias.wav",
            "spur": 0,
            "startTakt": 0.0,
            "laengeTakte": 1.0
        });
        if let Some(id) = id {
            clip["id"] = json!(id);
        }
        clip
    }

    fn legacy_v2_mit_clips(clips: Vec<Value>) -> Value {
        json!({
            "v": 2,
            "tempo": 120.0,
            "spuren": [{ "name": "Audio" }],
            "clips": clips
        })
    }

    #[test]
    fn schnitt_v2_projektion_gibt_eindeutigen_legacy_clipalias_additiv_aus() {
        let roh = legacy_v2_mit_clips(vec![legacy_clip_mit_id(Some("alt-clip"))]);
        let projekt = migrate(&roh, "legacy-alias").unwrap();
        let kanonisch = projekt.clips[0].id.0.clone();
        let sicht = export_cut_v2(&projekt).unwrap();

        assert_eq!(sicht["clips"][0]["id"], kanonisch);
        assert_eq!(
            sicht["clipAliase"],
            json!([{ "legacyId": "alt-clip", "canonicalId": kanonisch }])
        );
    }

    #[test]
    fn schnitt_v2_projektion_laesst_fehlende_legacy_id_und_geloeschtes_ziel_aus() {
        let roh = legacy_v2_mit_clips(vec![legacy_clip_mit_id(None)]);
        let projekt = migrate(&roh, "legacy-alias-ohne-id").unwrap();
        let sicht = export_cut_v2(&projekt).unwrap();
        assert!(sicht.get("clipAliase").is_none(), "keine erfundene Alt-ID");

        let roh = legacy_v2_mit_clips(vec![legacy_clip_mit_id(Some("geloescht"))]);
        let mut projekt = migrate(&roh, "legacy-alias-geloescht").unwrap();
        projekt.clips.clear();
        let sicht = export_cut_v2(&projekt).unwrap();
        assert!(sicht.get("clipAliase").is_none(), "kein gelöschtes Ziel");
    }

    #[test]
    fn schnitt_v2_projektion_laesst_mehrdeutige_legacy_ids_und_kanonische_ziele_aus() {
        let roh = legacy_v2_mit_clips(vec![legacy_clip_mit_id(Some("doppelt"))]);
        let mut projekt = migrate(&roh, "legacy-alias-doppelt").unwrap();
        projekt.legacy[0].content["clips"]
            .as_array_mut()
            .unwrap()
            .push(legacy_clip_mit_id(Some("doppelt")));
        let sicht = export_cut_v2(&projekt).unwrap();
        assert!(
            sicht.get("clipAliase").is_none(),
            "doppelte Alt-ID bleibt ungebunden"
        );

        let roh = legacy_v2_mit_clips(vec![legacy_clip_mit_id(Some("zweideutige-quelle"))]);
        let mut projekt = migrate(&roh, "legacy-alias-mehrere-quellen").unwrap();
        projekt.legacy.push(projekt.legacy[0].clone());
        let sicht = export_cut_v2(&projekt).unwrap();
        assert!(
            sicht.get("clipAliase").is_none(),
            "mehrere erhaltene Altquellen bleiben ungebunden"
        );

        let roh = legacy_v2_mit_clips(vec![legacy_clip_mit_id(Some("ziel-doppelt"))]);
        let mut projekt = migrate(&roh, "legacy-alias-ziel-doppelt").unwrap();
        let doppeltes_ziel = projekt.clips[0].clone();
        projekt.clips.push(doppeltes_ziel);
        let sicht = export_cut_v2(&projekt).unwrap();
        assert!(
            sicht.get("clipAliase").is_none(),
            "nicht eindeutiges kanonisches Ziel bleibt ungebunden"
        );
    }

    #[test]
    fn schnittsicht_zeigt_und_bewahrt_abschnitte() {
        use crate::projekt::bearbeitung::{Strukturwunsch, strukturieren};
        let mut projekt = migrate(
            &json!({
                "v": 2,
                "tempo": 120.0,
                "spuren": [{ "name": "A" }, { "name": "B" }],
                "clips": [
                    { "id": "eins", "pfad": "a.wav", "spur": 0, "startTakt": 1.0, "laengeTakte": 2.0 },
                    { "id": "zwei", "pfad": "b.wav", "spur": 1, "startTakt": 2.0, "laengeTakte": 1.0 }
                ]
            }),
            "sicht",
        )
        .unwrap();
        // Kontrolle: ohne Abschnitt ist die Liste leer.
        let ohne = export_cut_v2(&projekt).unwrap();
        assert_eq!(ohne["gruppen"].as_array().map(Vec::len), Some(0));

        let clips: Vec<ObjectId> = projekt.clips.iter().map(|clip| clip.id.clone()).collect();
        strukturieren(
            &mut projekt,
            &Strukturwunsch::Gruppieren {
                clips,
                name: "Teil".into(),
            },
        )
        .unwrap();

        let sicht = export_cut_v2(&projekt).unwrap();
        let gruppen = sicht["gruppen"].as_array().expect("Liste");
        assert_eq!(gruppen.len(), 1);
        assert_eq!(gruppen[0]["name"], "Teil");
        assert_eq!(gruppen[0]["innereSpuren"], 2);
        assert_eq!(gruppen[0]["innereClips"], 2);
        assert_eq!(gruppen[0]["verknuepft"], false);
        assert_eq!(
            sicht["clips"].as_array().map(Vec::len),
            Some(0),
            "die Audioclips liegen jetzt innen"
        );

        // Die Sicht schreibt ihre zwei Spuren zurueck — der Abschnitt bleibt.
        let mut zurueck = projekt.clone();
        merge_cut_v2(&mut zurueck, &sicht, "sicht").expect("uebernehmbar");
        zurueck.validate().expect("gueltig");
        let abschnitte = zurueck
            .clips
            .iter()
            .filter(|clip| matches!(clip.content, ClipContent::Arrangement { .. }))
            .count();
        assert_eq!(abschnitte, 1, "der Abschnitt hat das Speichern ueberlebt");
        assert_eq!(zurueck.arrangements.len(), 2);
        assert_eq!(
            export_cut_v2(&zurueck).unwrap()["gruppen"]
                .as_array()
                .map(Vec::len),
            Some(1)
        );

        // Und wer die Spur des Abschnitts wegnimmt, bekommt einen Satz statt
        // eines stillen Verlusts. Dafuer ein zweiter Abschnitt, der auf der
        // unteren Spur liegt — die obere bleibt beim Kuerzen ja stehen.
        let mut unten = migrate(
            &json!({
                "v": 2,
                "tempo": 120.0,
                "spuren": [{ "name": "A" }, { "name": "B" }],
                "clips": [
                    { "id": "eins", "pfad": "a.wav", "spur": 0, "startTakt": 1.0, "laengeTakte": 2.0 },
                    { "id": "zwei", "pfad": "b.wav", "spur": 1, "startTakt": 2.0, "laengeTakte": 1.0 }
                ]
            }),
            "sicht-unten",
        )
        .unwrap();
        let auf_b = unten
            .clips
            .iter()
            .find(|clip| clip.name == "b.wav")
            .map(|clip| clip.id.clone())
            .expect("Clip auf Spur B");
        strukturieren(
            &mut unten,
            &Strukturwunsch::Gruppieren {
                clips: vec![auf_b],
                name: "Unten".into(),
            },
        )
        .unwrap();
        let mut ohne_spur = export_cut_v2(&unten).unwrap();
        ohne_spur["spuren"] = json!([{ "name": "A" }]);
        let fehler = merge_cut_v2(&mut unten, &ohne_spur, "sicht").expect_err("Absage");
        assert!(fehler.contains("Abschnitt"), "{fehler}");
    }

    fn roundtrip(project: &Project) -> Project {
        let restored = decode(
            &serde_json::to_string_pretty(project).unwrap(),
            "renamed-after-save",
        )
        .unwrap();
        if restored != *project {
            let expected = serde_json::to_value(project).unwrap();
            let actual = serde_json::to_value(&restored).unwrap();
            let difference = first_json_difference("$", &expected, &actual)
                .unwrap_or_else(|| "Strukturwerte gleich, Typwerte weichen ab".into());
            panic!("Projekt-Rundreise weicht zuerst ab bei {difference}");
        }
        restored
    }

    fn first_json_difference(path: &str, expected: &Value, actual: &Value) -> Option<String> {
        match (expected, actual) {
            (Value::Object(expected), Value::Object(actual)) => {
                for (key, value) in expected {
                    let next = format!("{path}.{key}");
                    match actual.get(key) {
                        Some(other) => {
                            if let Some(difference) = first_json_difference(&next, value, other) {
                                return Some(difference);
                            }
                        }
                        None => return Some(format!("{next}: erwartet {value}, fehlt")),
                    }
                }
                actual
                    .keys()
                    .find(|key| !expected.contains_key(*key))
                    .map(|key| format!("{path}.{key}: unerwartet {}", actual[key]))
            }
            (Value::Array(expected), Value::Array(actual)) => {
                for (index, (value, other)) in expected.iter().zip(actual).enumerate() {
                    if let Some(difference) =
                        first_json_difference(&format!("{path}[{index}]"), value, other)
                    {
                        return Some(difference);
                    }
                }
                (expected.len() != actual.len()).then(|| {
                    format!(
                        "{path}.length: erwartet {}, erhalten {}",
                        expected.len(),
                        actual.len()
                    )
                })
            }
            _ if expected != actual => {
                Some(format!("{path}: erwartet {expected}, erhalten {actual}"))
            }
            _ => None,
        }
    }

    #[test]
    fn project_migration_cut_v1_v2_preserves_timing_levels_and_raw_fields() {
        for tracks in [
            json!(2),
            json!([{ "name": "Audio", "db": -2.5, "pan": 0.25, "kette": { "eq": [0.3, 0.5, 0.8], "isolator": false } }, { "name": "Second", "stumm": true }]),
        ] {
            let raw = json!({ "v": 2, "tempo": 137.0, "masterDb": -1.5, "spuren": tracks,
                "clips": [
                    { "id": "kept-a", "pfad": "source.wav", "spur": 0, "startTakt": 1.23456789, "laengeTakte": 3.456789, "quelleStartS": 0.123456789123, "gain": 0.5, "einblendTakte": 0.25, "ausblendTakte": 0.125, "einblendKurve": "equalPower", "futureClipSetting": { "keep": true } },
                    { "id": "kept-b", "pfad": "source.wav", "spur": 1, "startTakt": 8.0, "laengeTakte": 1.0, "quelleStartS": 2.0, "db": -7.0 }
                ], "futureProjectSetting": [4, 5, 6], "marken": [{ "takt": 4.0, "name": "Drop" }], "regionen": [{ "vonTakt": 2.0, "bisTakt": 6.0, "name": "Main" }] });
            let project = migrate(&raw, "stable-file-identity").unwrap();
            assert_eq!(project.master.mode, MasterMode::Legacy);
            assert_eq!(
                project.sources.len(),
                1,
                "same file has one source identity"
            );
            assert!((project.clips[0].start.quarters() / 4.0 - 1.23456789).abs() < 1e-12);
            assert!((project.clips[0].gain_db + 6.020599913279624).abs() < 1e-12);
            assert_eq!(project.clips[1].gain_db, -7.0);
            match &project.clips[0].content {
                ClipContent::Audio { source_start, .. } => {
                    assert_eq!(source_start.0, 0.123456789123)
                }
                _ => panic!("audio clip expected"),
            }
            assert_eq!(project.legacy[0].content, raw);
            assert_eq!(
                migrate(&raw, "stable-file-identity").unwrap(),
                project,
                "repeated migration has stable IDs"
            );
            assert_eq!(roundtrip(&project), project);
        }
    }

    #[test]
    fn spiegel_meldet_gate_fuer_geraetestimmen_mit_gate_rolle() {
        let raw = json!({
            "sequenzer": { "bpm": 138.0, "stimmen": 4, "platz": 0, "klingt": 0,
                "klaenge": ["acidladder", "monoota", "supersawpoly", "drumkick"],
                "muster": [[true], [true], [true], [true]] }
        });
        let project = migrate(&raw, "geraete-gate").unwrap();
        let modi: Vec<NoteMode> = project
            .tracks
            .iter()
            .filter_map(|t| match &t.content {
                TrackContent::Instrument { instrument } => Some(instrument.note_mode),
                _ => None,
            })
            .collect();
        assert_eq!(
            modi,
            vec![
                NoteMode::Gate,
                NoteMode::Gate,
                NoteMode::Gate,
                NoteMode::OneShot
            ]
        );
    }

    #[test]
    fn project_migration_global_and_c_d_keep_slots_notes_sound_and_tempo_origin() {
        let raw = json!({
            "mischung": { "aktiveKanaele": 4, "masterGainDb": -3.0, "masterDriveDb": 12.0, "limiter": 4, "seqGainDb": -9.0, "deckGainDb": [-6.0, -6.0, -2.0, -8.0], "futureMixer": "kept" },
            "einstellungen": { "ausgabegeraet": "Test output", "cueGeraet": "Test cue", "futureDevice": 7 },
            "sequenzer": { "bpm": 128.0, "stimmen": 4, "muster": [[true], [], [], [true]], "note": 52, "automation": { "an": true, "ziel": "lautstaerke", "von": 0.25, "bis": 0.75, "start": 2, "laenge": 4 } },
            "decks": [
                { "deck": "c", "inhalt": "sequenzer", "pfad": "c.wav", "quelleVersion": 12, "tempoQuelle": { "art": "manuell", "bpm": 140.0, "anchorS": 0.25 }, "loopAn": true, "loopVonS": 1.0, "loopBisS": 3.0,
                    "sequenzer": { "bpm": 140.0, "stimmen": 4, "platz": 1, "klingt": 0, "kettenLaenge": 2, "kette": [[0, 2], [1, 3]], "klaenge": ["kick", "snare", "hihat", "bass"], "slots": [
                        { "name": "C-A", "muster": [[true], [], [], [true]], "noten": [48], "gates": [3], "velocity": [[110], [], [], [86]], "ratchet": [[2]] },
                        { "name": "C-B", "muster": [[false, true]], "notenStimmen": [[36, 38]] }
                    ] } },
                { "deck": "d", "inhalt": "sequenzer", "quelleVersion": 13, "tempoQuelle": { "art": "tap", "bpm": 174.0, "anchorS": 0.5 },
                    "sequenzer": { "bpm": 174.0, "stimmen": 4, "muster": [[], [], [false, false, true], [true]], "clipPfade": [null, null, null, "sample.wav"], "gates": [8] } }
            ]
        });
        let project = migrate(&raw, "live-session").unwrap();
        let c = &project.decks[2];
        let d = &project.decks[3];
        assert_eq!(c.tempo_source.kind, TempoSourceKind::Manuell);
        assert_eq!(c.tempo_source.anchor, SourceTime(0.25));
        assert_eq!(d.tempo_source.kind, TempoSourceKind::Tap);
        assert_eq!(c.channel.gain_db, -2.0);
        assert_eq!(d.channel.gain_db, -8.0);
        assert_eq!(project.master.channel.gain_db, -3.0);
        assert_eq!(project.master.drive_db, 12.0);
        assert!(c.transport.loop_enabled);
        let cseq = c.sequencer.as_ref().unwrap();
        assert_eq!(cseq.pattern_ids.len(), 2);
        assert_eq!(cseq.selected_pattern_id, cseq.pattern_ids[1]);
        assert_eq!(cseq.playing_pattern_id, cseq.pattern_ids[0]);
        assert_eq!(cseq.chain[1].repeats, 3);
        let pattern = project
            .patterns
            .iter()
            .find(|p| p.id == cseq.pattern_ids[0])
            .unwrap();
        let bass = pattern.notes.iter().find(|n| n.pitch == 48).unwrap();
        assert_eq!(
            (bass.duration.tick, bass.velocity, bass.mode),
            (720, 86, NoteMode::Gate)
        );
        let kick = pattern.notes.iter().find(|n| n.pitch == 36).unwrap();
        assert_eq!(
            (kick.duration.tick, kick.ratchet, kick.mode),
            (240, 2, NoteMode::OneShot)
        );
        let dpattern = project
            .patterns
            .iter()
            .find(|p| p.id == d.sequencer.as_ref().unwrap().pattern_ids[0])
            .unwrap();
        assert!(
            dpattern.notes.iter().all(|n| n.mode == NoteMode::OneShot),
            "samples retain one-shot behavior despite stored gates"
        );
        let global = project.global_sequencer.as_ref().unwrap();
        assert_eq!(global.state.gain_db, -9.0);
        assert!(
            global
                .track_ids
                .iter()
                .all(|id| !c.track_ids.contains(id) && !d.track_ids.contains(id))
        );
        assert_eq!(project.master.mode, MasterMode::Legacy);
        assert_eq!(project.master.drive_db, 12.0);
        assert_eq!(project.master.limiter.level, 4);
        assert_eq!(project.automation[0].points[0].at.tick, 480);
        assert_eq!(project.automation[0].points[1].at.tick, 1440);
        assert_eq!(project.device_preferences["futureDevice"], json!(7));
        assert_eq!(roundtrip(&project), project);
        assert_eq!(project.legacy[0].content, raw);
    }

    #[test]
    fn project_migration_eight_slots_and_library_identity_survive_reordering() {
        let patterns: Vec<_> = (0..8)
            .map(|slot| {
                let mut row = vec![false; 16];
                row[slot] = true;
                json!([row])
            })
            .collect();
        let raw = json!({ "sequenzer": { "stimmen": 1, "bpm": 135.0, "musterAlle": patterns, "platz": 7 }, "muster": [{ "id": "saved-42", "name": "Library", "bpm": 128.0, "muster": [[true]] }] });
        let mut project = migrate(&raw, "slots").unwrap();
        assert_eq!(
            project
                .global_sequencer
                .as_ref()
                .unwrap()
                .state
                .pattern_ids
                .len(),
            8
        );
        assert_eq!(project.patterns.len(), 9);
        let selected = project
            .global_sequencer
            .as_ref()
            .unwrap()
            .state
            .selected_pattern_id
            .clone();
        assert_eq!(
            project
                .patterns
                .iter()
                .find(|p| p.id == selected)
                .unwrap()
                .notes[0]
                .start
                .tick,
            7 * 240
        );
        project.patterns.reverse();
        project.tracks.reverse();
        project.routes.reverse();
        project.validate().unwrap();
        assert_eq!(roundtrip(&project), project);
    }

    #[test]
    fn project_migration_recoverable_bad_parts_and_unknown_fields_stay_available() {
        let raw = json!({ "schnitt": { "v": 2, "spuren": 1, "clips": [ { "id": "broken", "pfad": "x.wav", "spur": 9, "startTakt": 0, "laengeTakte": 1 } ] }, "decks": [{ "deck": "a", "loopAn": true, "loopVonS": 2, "loopBisS": 1 }] });
        let project = migrate(&raw, "repair").unwrap();
        assert!(project.clips.is_empty());
        assert!(!project.decks[0].transport.loop_enabled);
        assert_eq!(project.legacy[0].notices.len(), 2);
        assert_eq!(project.legacy[0].content, raw);
        let mut extended = serde_json::to_value(&project).unwrap();
        extended["unexpectedFutureField"] = json!({ "keep": [1, 2, 3] });
        let restored = migrate(&extended, "repair").unwrap();
        assert_eq!(
            restored.extensions["unmappedDocument"]["unexpectedFutureField"],
            extended["unexpectedFutureField"]
        );
        assert_eq!(roundtrip(&restored), restored);
        // Bis zur höchsten Version ist es dasselbe Modell — erst darüber ist es unbekannt.
        extended["schemaVersion"] = json!(SCHEMA_VERSION_MAX);
        assert!(migrate(&extended, "repair").is_ok());
        extended["schemaVersion"] = json!(SCHEMA_VERSION_MAX + 1);
        assert!(migrate(&extended, "repair").is_err());
    }

    #[test]
    fn project_migration_types_mixer_sync_effect_and_folded_downbeat() {
        let raw = json!({
            "mischung": {
                "aktiveKanaele": 3, "deckGainDb": [-4.0, -5.0, -6.0],
                "deckTrimDb": [1.0, 2.0, 3.0], "eq": [[0.2, 0.5, 0.8]],
                "isolator": [false], "filter": [0.4], "guete": [1.1],
                "filterTyp": ["hp"], "boostDb": [9.0], "cutDb": [-32.0],
                "eqTrennung": [[180.0, 3200.0]], "xfadeSeite": ["b"],
                "pfl": [true], "deckSend": [0.35], "crossfader": -0.25,
                "kurve": "club", "kurveWert": 0.7, "cutIn": [0.1, 0.2],
                "hamster": true, "cueMix": 0.2, "cuePegelDb": -8.0,
                "boothPegelDb": -4.0, "testHz": 880.0, "testGainDb": -24.0,
                "seqZiel": 2, "tempoBpm": 140.0, "seqFxTyp": "hall",
                "seqFxBeats": 0.25, "seqFxLaenge": 0.8, "seqFxDaempfung": 0.45
            },
            "decks": [{
                "deck": "a", "pfad": "folded.wav", "syncMaster": true,
                "syncDauer": true, "folgtTempo": true,
                "analyse": { "staerke": 0.9, "bpm": 120.0, "bpmGefaltet": 120.0,
                    "anchorS": -16.25, "intervalS": 0.5, "beatsPerBar": 4,
                    "downbeatIndex": 1 },
                "kanalEffekt": { "typ": "echo", "umgangen": false, "anteil": 0.3,
                    "beats": 0.5, "laenge": 1.2, "daempfung": 0.25 }
            }]
        });
        let project = migrate(&raw, "typed-state").unwrap();
        let deck = &project.decks[0];
        assert_eq!(project.sync.master_deck_id.as_ref(), Some(&deck.id));
        assert_eq!(project.sync.coupled_tempo_bpm, Some(140.0));
        assert!(deck.transport.sync_hold);
        assert!(deck.transport.follows_global_tempo);
        assert_eq!(deck.tempo_source.anchor, SourceTime(0.25));
        assert_eq!(
            project.sources[0].beatgrid.as_ref().unwrap().anchor,
            SourceTime(0.25)
        );
        assert_eq!(deck.channel.filter.kind, FilterKind::Hp);
        assert_eq!(deck.channel.filter.crossover_hz, [180.0, 3200.0]);
        assert_eq!(deck.channel.crossfader_assignment, CrossfaderAssignment::B);
        assert!(deck.channel.pfl);
        assert_eq!(deck.channel.effect_send, 0.35);
        assert_eq!(deck.channel.effects[0].kind, EffectKind::Echo);
        assert_eq!(project.mixer.curve, CrossfaderCurve::Club);
        assert!(project.mixer.hamster);
        assert_eq!(
            project.mixer.sequencer_effect.as_ref().unwrap().kind,
            EffectKind::Hall
        );
        assert_eq!(roundtrip(&project), project);
    }

    #[test]
    fn project_cut_adapter_preserves_live_state_and_updates_only_root_audio_lanes() {
        let raw = json!({
            "schnitt": { "v": 2, "tempo": 128.0, "masterDb": -2.0,
                "spuren": [{ "name": "Old audio" }],
                "clips": [{ "id": "old", "pfad": "old.wav", "spur": 0,
                    "startTakt": 0.0, "laengeTakte": 2.0 }] },
            "mischung": { "aktiveKanaele": 4, "crossfader": 0.4, "tempoBpm": 136.0 },
            "decks": [{ "deck": "c", "inhalt": "sequenzer",
                "sequenzer": { "bpm": 174.0, "muster": [[true]] } }]
        });
        let mut project = migrate(&raw, "shared-project").unwrap();
        let deck_before = project.decks[2].clone();
        let patterns_before = project.patterns.clone();
        let mixer_before = project.mixer.clone();
        let revision_before = project.edit_revision;
        let view = export_cut_v2(&project).unwrap();
        assert_eq!(view["spuren"][0]["name"], "Old audio");
        let edited = json!({
            "v": 2, "tempo": 150.0, "masterDb": -5.0,
            "spuren": [{ "name": "New audio", "db": -3.0 }],
            "marken": [{ "takt": 1.0, "name": "Drop" }], "regionen": [],
            "clips": [{ "id": "new", "pfad": "new.wav", "spur": 0,
                "startTakt": 0.5, "laengeTakte": 4.0 }]
        });
        merge_cut_v2(&mut project, &edited, "shared-project").unwrap();
        assert_eq!(project.decks[2], deck_before);
        assert_eq!(project.patterns, patterns_before);
        assert_eq!(project.mixer, mixer_before);
        assert_eq!(project.edit_revision, revision_before + 1);
        assert_eq!(project.master.channel.gain_db, -5.0);
        let view = export_cut_v2(&project).unwrap();
        assert_eq!(view["tempo"], 150.0);
        assert_eq!(view["spuren"][0]["name"], "New audio");
        assert_eq!(view["clips"][0]["pfad"], "new.wav");
        assert_eq!(roundtrip(&project), project);
    }

    /// Ein Paketimport gibt dem Projekt eine neue Kennung, Hauptarrangement und Master behalten ihre
    /// alten. Die erste Bearbeitung des Imports laesst sich trotzdem sichern.
    #[test]
    fn schnittsicht_eines_paketimports_behaelt_hauptarrangement_und_master() {
        let mut project = migrate(
            &json!({ "schnitt": { "v": 2, "tempo": 120.0, "spuren": [{ "name": "A" }],
                "clips": [
                    { "id": "eins", "pfad": "a.wav", "spur": 0, "startTakt": 0.0, "laengeTakte": 2.0 },
                    { "id": "zwei", "pfad": "b.wav", "spur": 0, "startTakt": 2.0, "laengeTakte": 2.0 }
                ] } }),
            "original",
        )
        .unwrap();
        // Wie `paket::portable::importieren`: nur die Projektkennung ist neu.
        project.id = ObjectId("paket-0123456789abcdef0123456789abcdef".into());
        project.validate().expect("der Import selbst ist gueltig");
        let root = project.root_arrangement_id.clone();
        let master = project.master.id.clone();
        assert!(
            !root.0.starts_with("paket-") && !master.0.starts_with("paket-"),
            "Hauptarrangement und Master behalten beim Import ihre Kennung"
        );
        // Ein Clip weg, ein neuer auf einer neuen Spur: beide Wege, auf denen die Sicht Kennungen ableitet.
        let mut sicht = export_cut_v2(&project).unwrap();
        sicht["clips"].as_array_mut().unwrap().remove(1);
        sicht["clips"].as_array_mut().unwrap().push(
            json!({ "id": "drei", "pfad": "c.wav", "spur": 1, "startTakt": 1.0, "laengeTakte": 1.0 }),
        );
        sicht["spuren"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "name": "B" }));
        merge_cut_v2(&mut project, &sicht, "paket")
            .expect("die Bearbeitung eines Paketimports ist uebernehmbar");
        project.validate().unwrap();
        assert_eq!(project.clips.len(), 2);
        assert!(project.clips.iter().all(|clip| clip.arrangement_id == root));
        assert!(
            project
                .routes
                .iter()
                .all(|route| !matches!(&route.to, RoutePort::Master(ziel) if ziel != &master)),
            "jede Route endet am Master des Dokuments"
        );
        assert_eq!(roundtrip(&project), project);
    }

    fn gemischte_spuren() -> Project {
        migrate(
            &json!({
                "schnitt": {
                    "v": 2, "tempo": 120.0, "masterDb": 0.0,
                    "spuren": [{ "name": "A" }, { "name": "B" }],
                    "clips": [
                        { "id": "eins", "pfad": "a.wav", "name": "Eins", "spur": 0,
                          "startTakt": 1.0, "laengeTakte": 4.0, "quelleStartS": 0.0, "db": -3.0 },
                        { "id": "zwei", "pfad": "b.wav", "name": "Zwei", "spur": 1,
                          "startTakt": 2.0, "laengeTakte": 2.0, "quelleStartS": 0.0, "db": 0.0 }
                    ]
                },
                "sequenzer": {
                    "bpm": 124.0, "laeuft": false, "gainDb": -6.0, "stimmen": 2,
                    "platz": 0, "klingt": 0, "kettenLaenge": 0, "kette": [],
                    "klaenge": ["kick", "snare"],
                    "slots": [
                        { "name": "Eins", "muster": [[true, false, false, false, true], [false, false, true]] },
                        { "name": "Zwei", "muster": [[true], [false, true]] }
                    ]
                }
            }),
            "spurplaetze",
        )
        .expect("gueltiger originaler Aufbau")
    }

    fn verschraenkte_spuren() -> Project {
        let mut project = gemischte_spuren();
        assert_eq!(project.arrangements[0].track_ids.len(), 4);
        project.arrangements[0].track_ids.swap(1, 2); // Audio, MIDI, Audio, MIDI
        project.validate().expect("gueltige gemischte Spurfolge");
        project
    }

    fn marke_b(alt: &Project, neu: &Project) -> crate::projekt::bearbeitung::Vorab {
        crate::projekt::bearbeitung::vorab("spurplaetze", None, alt, neu, None)
    }

    #[test]
    fn altformat_clip_und_tempo_verschieben_keine_audiospur() {
        use crate::projekt::bearbeitung::Vorab;
        let vorher = gemischte_spuren();
        let mut sicht = export_cut_v2(&vorher).unwrap();
        sicht.as_object_mut().unwrap().remove("tempoKarte");
        sicht["tempo"] = json!(133.0);
        sicht["clips"][1]["startTakt"] = json!(4.0);
        let mut nachher = vorher.clone();
        merge_cut_v2(&mut nachher, &ueber_draht(&sicht), "tempo-und-clip").unwrap();
        assert_eq!(
            nachher.arrangements[0].track_ids,
            vorher.arrangements[0].track_ids
        );
        assert_eq!(nachher.patterns, vorher.patterns);
        assert_eq!(nachher.global_sequencer, vorher.global_sequencer);
        assert_eq!(
            marke_b(&vorher, &nachher),
            Vorab::Gemerkt {
                marke: "Clip verschoben, Tempo geändert".into()
            }
        );
        // Kontrolle: Die Root-Umsortierung muss dieselbe zusaetzliche, berechtigte Marke
        // erzeugen.
        let mut umsortiert = nachher.clone();
        umsortiert.arrangements[0].track_ids.rotate_left(2);
        umsortiert.validate().unwrap();
        assert_eq!(
            marke_b(&vorher, &umsortiert),
            Vorab::Gemerkt {
                marke: "Clip verschoben, Spur verschoben, Tempo geändert".into()
            }
        );
    }

    #[test]
    fn altformat_bewahrt_audio_midi_audio_und_alle_unsichtbaren_felder() {
        let vorher = verschraenkte_spuren();
        let sicht = ueber_draht(&export_cut_v2(&vorher).unwrap());
        let mut nachher = vorher.clone();
        merge_cut_v2(&mut nachher, &sicht, "verschraenkt").unwrap();
        assert_eq!(
            nachher.arrangements[0].track_ids,
            vorher.arrangements[0].track_ids
        );
        let mut soll = vorher.clone();
        soll.edit_revision += 1;
        let mut matrix = Vec::new();
        unterschiede_b(
            "$",
            &serde_json::to_value(&soll).unwrap(),
            &serde_json::to_value(&nachher).unwrap(),
            &mut matrix,
        );
        matrix.retain(|zeile| !erlaubt_b(zeile));
        assert!(
            matrix.is_empty(),
            "unerwartete Feldaenderungen:\n{}",
            matrix.join("\n")
        );
    }

    #[test]
    fn altformat_haengt_neue_audiozeile_an_ohne_fremde_spuren_umzusortieren() {
        let vorher = verschraenkte_spuren();
        let mut sicht = export_cut_v2(&vorher).unwrap();
        sicht["spuren"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "name": "C" }));
        let mut nachher = vorher.clone();
        merge_cut_v2(&mut nachher, &ueber_draht(&sicht), "audio-neu").unwrap();
        let root = &nachher.arrangements[0].track_ids;
        assert_eq!(&root[..4], vorher.arrangements[0].track_ids.as_slice());
        assert_eq!(root.len(), 5);
        let neue_spur = nachher
            .tracks
            .iter()
            .find(|spur| &spur.id == root.last().unwrap())
            .unwrap();
        assert_eq!(neue_spur.name, "C");
        assert!(matches!(&neue_spur.content, TrackContent::Audio));
        assert_eq!(export_cut_v2(&nachher).unwrap()["spuren"][2]["name"], "C");
        assert_eq!(nachher.patterns, vorher.patterns);
        assert_eq!(nachher.global_sequencer, vorher.global_sequencer);
        assert_eq!(nachher.clips, vorher.clips);
    }

    #[test]
    fn altformat_entfernt_audiozeile_ohne_fremde_spuren_umzusortieren() {
        let vorher = verschraenkte_spuren();
        let mut sicht = export_cut_v2(&vorher).unwrap();
        sicht["spuren"].as_array_mut().unwrap().truncate(1);
        sicht["clips"]
            .as_array_mut()
            .unwrap()
            .retain(|clip| clip["spur"] == 0);
        let mut nachher = vorher.clone();
        merge_cut_v2(&mut nachher, &ueber_draht(&sicht), "audio-weg").unwrap();
        let alt = &vorher.arrangements[0].track_ids;
        assert_eq!(
            nachher.arrangements[0].track_ids,
            vec![alt[0].clone(), alt[1].clone(), alt[3].clone()]
        );
        assert!(!nachher.tracks.iter().any(|spur| spur.id == alt[2]));
        assert_eq!(nachher.clips, vec![vorher.clips[0].clone()]);
        assert_eq!(nachher.patterns, vorher.patterns);
        assert_eq!(nachher.global_sequencer, vorher.global_sequencer);
    }

    #[test]
    fn geteilte_audiospur_wird_am_selben_rootplatz_abgetrennt() {
        let mut vorher = verschraenkte_spuren();
        let alt = vorher.arrangements[0].track_ids.clone();
        let innen = Arrangement {
            id: ObjectId("probe:innen".into()),
            name: "Innen".into(),
            length: MusicalTime::ZERO,
            track_ids: vec![alt[0].clone()],
            markers: Vec::new(),
            regions: Vec::new(),
        };
        vorher.arrangements.push(innen.clone());
        vorher.validate().unwrap();
        let sicht = ueber_draht(&export_cut_v2(&vorher).unwrap());
        let mut nachher = vorher.clone();
        merge_cut_v2(&mut nachher, &sicht, "geteilte-spur").unwrap();
        let root = &nachher.arrangements[0].track_ids;
        assert_ne!(root[0], alt[0], "Root bekommt seine eigene Identitaet");
        assert_eq!(&root[1..], &alt[1..], "alle Nachbarplaetze bleiben");
        assert_eq!(
            nachher.arrangements[1], innen,
            "innerer Besitz bleibt unveraendert"
        );
        let alte_spur = vorher.tracks.iter().find(|spur| spur.id == alt[0]).unwrap();
        assert!(nachher.tracks.contains(alte_spur));
        assert_eq!(nachher.patterns, vorher.patterns);
        assert_eq!(nachher.global_sequencer, vorher.global_sequencer);
    }

    #[test]
    fn echte_audiospurverschiebung_bleibt_benannt_und_beim_altformat_sichern_erhalten() {
        use crate::projekt::bearbeitung::Vorab;
        let vorher = verschraenkte_spuren();
        let mut verschoben = vorher.clone();
        verschoben.arrangements[0].track_ids.swap(0, 2);
        verschoben.validate().unwrap();
        assert_eq!(
            marke_b(&vorher, &verschoben),
            Vorab::Gemerkt {
                marke: "Spur verschoben".into()
            }
        );
        assert_eq!(
            marke_b(&verschoben, &vorher),
            Vorab::Gemerkt {
                marke: "Spur verschoben".into()
            }
        );
        let sicht = ueber_draht(&export_cut_v2(&verschoben).unwrap());
        let mut gesichert = verschoben.clone();
        merge_cut_v2(&mut gesichert, &sicht, "verschoben-sichern").unwrap();
        assert_eq!(
            gesichert.arrangements[0].track_ids,
            verschoben.arrangements[0].track_ids
        );
        assert_eq!(gesichert.patterns, verschoben.patterns);
        assert_eq!(gesichert.global_sequencer, verschoben.global_sequencer);
        assert_eq!(gesichert.clips, verschoben.clips);
    }

    #[test]
    fn altformat_remap_erhaelt_einen_dreierzyklus_der_audiospur_ids() {
        use crate::projekt::bearbeitung::Vorab;
        let mut vorher = gemischte_spuren();
        let mut sicht = export_cut_v2(&vorher).unwrap();
        sicht["spuren"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "name": "C" }));
        sicht["clips"].as_array_mut().unwrap().push(json!({
            "id": "drei", "pfad": "c.wav", "name": "Drei", "spur": 2,
            "startTakt": 3.0, "laengeTakte": 1.0
        }));
        merge_cut_v2(&mut vorher, &ueber_draht(&sicht), "drei-aufbau").unwrap();
        let alt = vorher.arrangements[0].track_ids.clone();
        let mut verschoben = vorher.clone();
        verschoben.arrangements[0].track_ids = vec![
            alt[1].clone(),
            alt[4].clone(),
            alt[2].clone(),
            alt[3].clone(),
            alt[0].clone(),
        ];
        verschoben.validate().unwrap();
        assert_eq!(
            marke_b(&vorher, &verschoben),
            Vorab::Gemerkt {
                marke: "Spur verschoben".into()
            }
        );
        let sicht = ueber_draht(&export_cut_v2(&verschoben).unwrap());
        let mut gesichert = verschoben.clone();
        merge_cut_v2(&mut gesichert, &sicht, "dreierzyklus").unwrap();
        assert_eq!(
            gesichert.arrangements[0].track_ids,
            verschoben.arrangements[0].track_ids
        );
        assert_eq!(
            gesichert.clips, verschoben.clips,
            "Clip-ID und eigene Spur-ID bleiben"
        );
        for spur in &verschoben.tracks {
            let danach = gesichert
                .tracks
                .iter()
                .find(|andere| andere.id == spur.id)
                .unwrap();
            assert_eq!(danach.name, spur.name, "jede ID behaelt ihre eigene Spur");
        }
        assert_eq!(gesichert.patterns, verschoben.patterns);
        assert_eq!(gesichert.global_sequencer, verschoben.global_sequencer);
    }

    #[test]
    fn zyklus_mit_geteilter_spur_reserviert_alle_wiederverwendeten_ziele() {
        use crate::projekt::bearbeitung::Vorab;
        let mut vorher = verschraenkte_spuren();
        let innen_a = Arrangement {
            id: ObjectId("probe:zyklus-innen-a".into()),
            name: "Innen A".into(),
            length: MusicalTime::ZERO,
            track_ids: vec![vorher.arrangements[0].track_ids[0].clone()],
            markers: Vec::new(),
            regions: Vec::new(),
        };
        vorher.arrangements.push(innen_a.clone());
        vorher.validate().unwrap();
        let sicht = ueber_draht(&export_cut_v2(&vorher).unwrap());
        merge_cut_v2(&mut vorher, &sicht, "zyklus-erster-rootkanal").unwrap();
        let alt = vorher.arrangements[0].track_ids.clone();
        assert_eq!(alt[0], id(&vorher, "track", "cut-root:0"));
        let innen = Arrangement {
            id: ObjectId("probe:zyklus-innen".into()),
            name: "Innen".into(),
            length: MusicalTime::ZERO,
            track_ids: vec![alt[2].clone()],
            markers: Vec::new(),
            regions: Vec::new(),
        };
        vorher.arrangements.push(innen.clone());
        vorher.validate().unwrap();
        let mut verschoben = vorher.clone();
        verschoben.arrangements[0].track_ids.swap(0, 2);
        verschoben.validate().unwrap();
        assert_eq!(
            marke_b(&vorher, &verschoben),
            Vorab::Gemerkt {
                marke: "Spur verschoben".into()
            }
        );
        let sicht = ueber_draht(&export_cut_v2(&verschoben).unwrap());
        let mut gesichert = verschoben.clone();
        merge_cut_v2(&mut gesichert, &sicht, "zyklus-geteilt").unwrap();
        gesichert.validate().unwrap();
        let root = &gesichert.arrangements[0].track_ids;
        assert_eq!(
            &root[1..],
            &[alt[1].clone(), alt[0].clone(), alt[3].clone()]
        );
        assert!(
            !alt.contains(&root[0]),
            "eigene Root-ID kollidiert mit keinem alten Ziel"
        );
        assert_eq!(gesichert.arrangements[1], innen_a);
        assert_eq!(gesichert.arrangements[2], innen);
        let alte_spur = vorher.tracks.iter().find(|spur| spur.id == alt[2]).unwrap();
        assert!(
            gesichert.tracks.contains(alte_spur),
            "geteilte innere Spur bleibt ganz"
        );
        assert_eq!(clip_c(&gesichert, "Eins"), clip_c(&vorher, "Eins"));
        assert_eq!(clip_c(&gesichert, "Zwei").track_id, root[0]);
        assert_eq!(
            gesichert
                .routes
                .iter()
                .filter(|route| {
                    route.from == RoutePort::Track(root[0].clone())
                        && route.to == RoutePort::Master(gesichert.master.id.clone())
                })
                .count(),
            1,
            "neue Rootkopie hat genau ihren eigenen Masterweg"
        );
        assert_eq!(gesichert.patterns, vorher.patterns);
        assert_eq!(gesichert.global_sequencer, vorher.global_sequencer);
    }

    #[test]
    fn neue_audiozeile_kollidiert_nicht_mit_einem_spaeteren_wiederverwendeten_ziel() {
        let mut vorher = gemischte_spuren();
        let mut sicht = export_cut_v2(&vorher).unwrap();
        sicht["spuren"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "name": "C" }));
        merge_cut_v2(&mut vorher, &sicht, "neukollision-aufbau").unwrap();
        let alt = vorher.arrangements[0].track_ids.clone();
        // Kanonisch die erste Audioidentitaet entfernen; B/C behalten ihre
        // eigenen IDs. Der naechste Import schreibt drei Zeilen B/C/D.
        vorher.arrangements[0].track_ids = vec![
            alt[1].clone(),
            alt[2].clone(),
            alt[4].clone(),
            alt[3].clone(),
        ];
        vorher.tracks.retain(|spur| spur.id != alt[0]);
        vorher.clips.retain(|clip| clip.track_id != alt[0]);
        vorher
            .routes
            .retain(|route| route.from != RoutePort::Track(alt[0].clone()));
        vorher.validate().unwrap();
        let mut sicht = export_cut_v2(&vorher).unwrap();
        sicht["spuren"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "name": "D" }));
        sicht["clips"].as_array_mut().unwrap().push(json!({
            "id": "vier", "pfad": "d.wav", "name": "Vier", "spur": 2,
            "startTakt": 6.0, "laengeTakte": 1.0
        }));
        let mut gesichert = vorher.clone();
        merge_cut_v2(&mut gesichert, &ueber_draht(&sicht), "neukollision").unwrap();
        gesichert.validate().unwrap();
        let root = &gesichert.arrangements[0].track_ids;
        assert_eq!(&root[..4], vorher.arrangements[0].track_ids.as_slice());
        assert_eq!(root.len(), 5);
        assert_ne!(
            root[4], alt[4],
            "neue temporaere cut:2-ID ist bereits fuer C reserviert"
        );
        assert_eq!(clip_c(&gesichert, "Zwei"), clip_c(&vorher, "Zwei"));
        assert_eq!(clip_c(&gesichert, "Vier").track_id, root[4]);
        assert_eq!(export_cut_v2(&gesichert).unwrap()["spuren"][2]["name"], "D");
        assert_eq!(
            gesichert
                .routes
                .iter()
                .filter(|route| {
                    route.from == RoutePort::Track(root[4].clone())
                        && route.to == RoutePort::Master(gesichert.master.id.clone())
                })
                .count(),
            1
        );
        assert_eq!(gesichert.patterns, vorher.patterns);
        assert_eq!(gesichert.global_sequencer, vorher.global_sequencer);
    }

    fn eine_audiospur() -> Project {
        migrate(
            &json!({
                "v": 2, "tempo": 120.0, "spuren": [{ "name": "A" }],
                "clips": [{ "id": "a", "pfad": "a.wav", "name": "A", "spur": 0,
                    "startTakt": 0.0, "laengeTakte": 2.0 }]
            }),
            "rootbesitz",
        )
        .unwrap()
    }

    #[test]
    fn neuer_masterweg_behaelt_seine_route_trotz_fremder_standard_id() {
        let mut vorher = eine_audiospur();
        let neue_spur = id(&vorher, "track", "cut:1");
        let fremd = Route {
            id: id(&vorher, "route", &neue_spur.0),
            from: RoutePort::Master(vorher.master.id.clone()),
            to: RoutePort::Hardware("Privater Testausgang".into()),
            gain_db: -2.0,
            enabled: true,
            pre_fader: false,
        };
        vorher.routes.push(fremd.clone());
        vorher.validate().unwrap();
        let mut sicht = export_cut_v2(&vorher).unwrap();
        sicht["spuren"]
            .as_array_mut()
            .unwrap()
            .push(json!({ "name": "B" }));
        sicht["clips"].as_array_mut().unwrap().push(json!({
            "id": "b", "pfad": "b.wav", "name": "B", "spur": 1,
            "startTakt": 3.0, "laengeTakte": 1.0
        }));
        let mut nachher = vorher.clone();
        merge_cut_v2(&mut nachher, &ueber_draht(&sicht), "fremde-route-id").unwrap();
        nachher.validate().unwrap();
        assert!(
            nachher.routes.contains(&fremd),
            "fremder Hardwareweg bleibt ganz"
        );
        assert_eq!(
            nachher.arrangements[0].track_ids[1], neue_spur,
            "Track-ID war frei"
        );
        assert_eq!(clip_c(&nachher, "B").track_id, neue_spur);
        let wege: Vec<_> = nachher
            .routes
            .iter()
            .filter(|route| {
                route.from == RoutePort::Track(neue_spur.clone())
                    && route.to == RoutePort::Master(nachher.master.id.clone())
            })
            .collect();
        assert_eq!(wege.len(), 1, "neue Spur besitzt ihren eigenen Masterweg");
        assert_ne!(wege[0].id, fremd.id, "andere Ports duerfen keine ID teilen");
        assert_eq!(wege[0].gain_db, 0.0);
        assert!(wege[0].enabled && !wege[0].pre_fader);
    }

    #[test]
    fn identische_masterports_werden_weiter_ohne_parameterverlust_dedupliziert() {
        for gleiche_id in [true, false] {
            let mut vorher = eine_audiospur();
            let spur = vorher.arrangements[0].track_ids[0].clone();
            let route = vorher
                .routes
                .iter_mut()
                .find(|route| route.from == RoutePort::Track(spur.clone()))
                .unwrap();
            if !gleiche_id {
                route.id = ObjectId("probe:eigene-route-id".into());
            }
            route.gain_db = -7.0;
            route.enabled = false;
            route.pre_fader = true;
            let behalten = route.clone();
            vorher.validate().unwrap();
            let sicht = ueber_draht(&export_cut_v2(&vorher).unwrap());
            let mut nachher = vorher.clone();
            merge_cut_v2(&mut nachher, &sicht, "route-dedup").unwrap();
            nachher.validate().unwrap();
            assert_eq!(nachher.routes, vorher.routes, "gleiche_id={gleiche_id}");
            assert_eq!(
                nachher
                    .routes
                    .iter()
                    .filter(|route| { route.from == behalten.from && route.to == behalten.to })
                    .count(),
                1
            );
        }
    }

    #[test]
    fn geteilte_spur_mit_freier_temporaerer_root_id_besitzt_eigene_effekte() {
        for geteilt in [false, true] {
            let mut vorher = eine_audiospur();
            let temporaer = vorher.arrangements[0].track_ids[0].clone();
            let kanonisch = ObjectId("probe:kanonische-audiospur".into());
            vorher.tracks[0].id = kanonisch.clone();
            vorher.arrangements[0].track_ids[0] = kanonisch.clone();
            vorher.clips[0].track_id = kanonisch.clone();
            for route in &mut vorher.routes {
                if route.from == RoutePort::Track(temporaer.clone()) {
                    route.from = RoutePort::Track(kanonisch.clone());
                }
            }
            let effekt = Effect {
                // Selbst die erste abgeleitete Root-Effekt-ID darf bereits
                // dem unveraenderten inneren Besitzer gehoeren.
                id: id(&vorher, "effect", &format!("{}:0", temporaer.0)),
                kind: EffectKind::Echo,
                enabled: true,
                bypassed: false,
                mix: 0.4,
                beats: 0.5,
                length: 1.0,
                damping: 0.25,
                parameters: Parameters::new(),
            };
            vorher.tracks[0].channel.effects.push(effekt.clone());
            if geteilt {
                let innen = Arrangement {
                    id: ObjectId("probe:effekt-innen".into()),
                    name: "Innen".into(),
                    length: vorher.arrangements[0].length,
                    track_ids: vec![kanonisch.clone()],
                    markers: Vec::new(),
                    regions: Vec::new(),
                };
                let mut clip = vorher.clips[0].clone();
                clip.id = ObjectId("probe:effekt-innen-clip".into());
                clip.arrangement_id = innen.id.clone();
                vorher.arrangements.push(innen);
                vorher.clips.push(clip);
            }
            vorher.validate().unwrap();
            let sicht = ueber_draht(&export_cut_v2(&vorher).unwrap());
            let mut nachher = vorher.clone();
            merge_cut_v2(&mut nachher, &sicht, "eigener-effektbesitz").unwrap();
            nachher.validate().unwrap();
            let root_id = &nachher.arrangements[0].track_ids[0];
            let root = nachher
                .tracks
                .iter()
                .find(|spur| &spur.id == root_id)
                .unwrap();
            assert_eq!(root.channel.effects.len(), 1);
            let mut erwartet = effekt.clone();
            if geteilt {
                assert_eq!(
                    root_id, &temporaer,
                    "freie temporaere Track-ID bleibt frei verwendbar"
                );
                assert_ne!(
                    root.channel.effects[0].id, effekt.id,
                    "zwei Besitzer brauchen zwei Effekt-IDs"
                );
                erwartet.id = root.channel.effects[0].id.clone();
                assert!(nachher.tracks.contains(&vorher.tracks[0]));
                assert_eq!(nachher.arrangements[1], vorher.arrangements[1]);
                assert!(nachher.clips.contains(&vorher.clips[1]));
            } else {
                assert_eq!(
                    root_id, &kanonisch,
                    "ungeteilter Kanal behaelt seine Identitaet"
                );
            }
            assert_eq!(
                root.channel.effects[0], erwartet,
                "nur Besitz-ID darf bei Kopie wechseln"
            );
            assert_eq!(
                nachher
                    .routes
                    .iter()
                    .filter(|route| {
                        route.from == RoutePort::Track(root_id.clone())
                            && route.to == RoutePort::Master(nachher.master.id.clone())
                    })
                    .count(),
                1
            );
            let effekte = root.channel.effects.clone();
            let sicht = ueber_draht(&export_cut_v2(&nachher).unwrap());
            let mut nochmal = nachher.clone();
            merge_cut_v2(&mut nochmal, &sicht, "eigener-effektbesitz-zweites-sichern").unwrap();
            assert_eq!(
                nochmal
                    .tracks
                    .iter()
                    .find(|spur| &spur.id == root_id)
                    .unwrap()
                    .channel
                    .effects,
                effekte
            );
            assert_eq!(
                nochmal.routes, nachher.routes,
                "zweites Sichern erzeugt keinen weiteren Weg"
            );
        }
    }

    #[test]
    fn project_cut_adapter_keeps_nested_content_and_verified_shared_source_state() {
        let raw = json!({
            "v": 2,
            "tempo": 120.0,
            "masterDb": -2.0,
            "spuren": [{ "name": "Root audio" }],
            "clips": [{ "id": "root", "pfad": "shared.wav", "spur": 0,
                "startTakt": 0.0, "laengeTakte": 4.0,
                "ankerS": 0.25, "intervallS": 0.5 }]
        });
        let mut project = migrate(&raw, "nested-cut-adapter").unwrap();
        let source_id = project.sources[0].id.clone();
        project.sources[0].format = Some(SourceFormat {
            sample_rate: 48_000,
            channels: 2,
            frames: Some(480_000),
        });
        project.sources[0].fingerprint = Some(Fingerprint {
            algorithm: "sha256".into(),
            value: "verified-shared-source".into(),
        });
        project.decks[0].source_id = Some(source_id.clone());
        project.sync.master_deck_id = Some(project.decks[0].id.clone());
        project.sync.coupled_tempo_bpm = Some(120.0);
        project.mixer.crossfader = 0.35;
        project.tempo.0.push(TempoPoint {
            at: MusicalTime::ticks(7_680),
            bpm: 174.0,
        });

        let root_track_id = project.arrangements[0].track_ids[0].clone();
        let mut nested_track = project.tracks[0].clone();
        nested_track.id = ObjectId("track:nested-audio".into());
        nested_track.name = "Nested audio".into();
        project.tracks.push(nested_track.clone());
        let nested_id = ObjectId("arrangement:nested-cut-proof".into());
        let nested = Arrangement {
            id: nested_id.clone(),
            name: "Nested".into(),
            length: MusicalTime::ticks(3_840),
            // The root track is intentionally shared as well: replacing the
            // legacy root lane must neither delete nor mutate this identity.
            track_ids: vec![root_track_id.clone(), nested_track.id.clone()],
            markers: Vec::new(),
            regions: Vec::new(),
        };
        project.arrangements.push(nested.clone());
        let mut nested_clip = project.clips[0].clone();
        nested_clip.id = ObjectId("clip:nested-audio".into());
        nested_clip.arrangement_id = nested_id;
        nested_clip.track_id = nested_track.id.clone();
        nested_clip.start = MusicalTime::ZERO;
        nested_clip.duration = MusicalTime::ticks(3_840);
        project.clips.push(nested_clip.clone());

        let root_track = project
            .tracks
            .iter_mut()
            .find(|track| track.id == root_track_id)
            .unwrap();
        root_track.enabled = false;
        root_track.channel.trim_db = 3.0;
        root_track.channel.filter.crossover_hz = [180.0, 3_200.0];
        root_track.channel.filter.boost_db = 9.0;
        root_track.channel.filter.cut_db = -32.0;
        root_track.channel.effect_send = 0.25;
        root_track.channel.pfl = true;
        root_track.channel.crossfader_assignment = CrossfaderAssignment::A;
        root_track.channel.effects.push(Effect {
            id: ObjectId("effect:root-hidden".into()),
            kind: EffectKind::Echo,
            enabled: true,
            bypassed: false,
            mix: 0.4,
            beats: 0.5,
            length: 1.0,
            damping: 0.25,
            parameters: Parameters::new(),
        });
        project.validate().unwrap();

        let deck_before = project.decks[0].clone();
        let mixer_before = project.mixer.clone();
        let sync_before = project.sync.clone();
        let source_before = project.sources[0].clone();
        let nested_arrangement_before = project.arrangements[1].clone();
        let mut edited = export_cut_v2(&project).unwrap();
        edited.as_object_mut().unwrap().remove("tempoKarte"); // tatsächlicher Altclient kennt das neue Feld nicht
        edited["tempo"] = json!(150.0);
        edited["spuren"][0]["name"] = json!("Edited root audio");
        merge_cut_v2(&mut project, &edited, "nested-cut-adapter").unwrap();

        assert_eq!(project.decks[0], deck_before);
        assert_eq!(project.mixer, mixer_before);
        assert_eq!(project.sync, sync_before);
        assert_eq!(project.sources[0].format, source_before.format);
        assert_eq!(project.sources[0].fingerprint, source_before.fingerprint);
        assert_eq!(project.sources[0].origin, source_before.origin);
        assert_eq!(project.arrangements[1], nested_arrangement_before);
        assert!(project.tracks.iter().any(|track| track == &nested_track));
        assert!(project.clips.iter().any(|clip| clip == &nested_clip));
        assert_eq!(project.tempo.0.len(), 2);
        assert_eq!(project.tempo.0[0].bpm, 150.0);
        assert_eq!(project.tempo.0[1].bpm, 174.0);

        let root = project
            .arrangements
            .iter()
            .find(|arrangement| arrangement.id == project.root_arrangement_id)
            .unwrap();
        let edited_track = project
            .tracks
            .iter()
            .find(|track| root.track_ids.contains(&track.id))
            .unwrap();
        assert_ne!(edited_track.id, root_track_id);
        assert_eq!(edited_track.name, "Edited root audio");
        assert!(!edited_track.enabled);
        assert_eq!(edited_track.channel.trim_db, 3.0);
        assert_eq!(edited_track.channel.filter.crossover_hz, [180.0, 3_200.0]);
        assert_eq!(edited_track.channel.filter.boost_db, 9.0);
        assert_eq!(edited_track.channel.filter.cut_db, -32.0);
        assert_eq!(edited_track.channel.effect_send, 0.25);
        assert!(edited_track.channel.pfl);
        assert_eq!(
            edited_track.channel.crossfader_assignment,
            CrossfaderAssignment::A
        );
        assert_eq!(edited_track.channel.effects.len(), 1);
        assert_ne!(
            edited_track.channel.effects[0].id,
            ObjectId("effect:root-hidden".into())
        );
        assert_eq!(roundtrip(&project), project);
    }

    #[test]
    fn project_schema_rejects_inconsistent_loops_notes_ownership_and_master() {
        let raw = json!({ "decks": [{ "deck": "c", "inhalt": "sequenzer", "sequenzer": { "bpm": 140, "muster": [[true]] } }] });
        let project = migrate(&raw, "validation").unwrap();
        let mut bad = project.clone();
        bad.decks[2].transport.loop_enabled = true;
        assert!(
            bad.validate().unwrap_err().contains("Loop")
                || bad.validate().unwrap_err().contains("loop")
        );
        let mut bad = project.clone();
        bad.master.drive_db = 25.0;
        assert!(bad.validate().is_err());
        let mut bad = project.clone();
        bad.master.limiter.level = 7;
        assert!(bad.validate().is_err());
        let mut bad = project.clone();
        bad.tracks[0].content = TrackContent::Audio;
        assert!(bad.validate().is_err(), "notes need an instrument track");
        let mut bad = project.clone();
        bad.patterns[0].owner_id = Some(bad.decks[3].id.clone());
        assert!(bad.validate().is_err());
        let mut bad = project.clone();
        bad.decks[2].tempo_source.kind = TempoSourceKind::Tap;
        assert!(
            bad.validate().is_err(),
            "manual/tap tempo needs a BPM value"
        );
        let mut bad = project;
        bad.arrangements[0].length = MusicalTime::ticks(3840);
        bad.arrangements[0].track_ids.clear();
        bad.clips.push(Clip {
            muted: false,
            color: None,
            id: ObjectId("clip:invalid-arrangement-membership".into()),
            name: "Pattern".into(),
            arrangement_id: bad.root_arrangement_id.clone(),
            track_id: bad.tracks[0].id.clone(),
            start: MusicalTime::ZERO,
            duration: MusicalTime::ticks(3840),
            gain_db: 0.0,
            fades: Fades::default(),
            content: ClipContent::Pattern {
                pattern_id: bad.patterns[0].id.clone(),
                offset: MusicalTime::ZERO,
                loop_length: None,
                phase: MusicalTime::ZERO,
            },
            processing: Vec::new(),
            polarity: false,
            offset_ms: 0.0,
            pitch_semitones: 0.0,
            pitch_mode: PitchMode::Speed,
        });
        assert!(bad.validate().unwrap_err().contains("Clipspur"));
    }

    #[test]
    fn project_schema_accepts_shared_arrangements_and_rejects_cycles() {
        let raw = json!({ "v": 2, "tempo": 120, "spuren": 1, "clips": [{ "id": "audio", "pfad": "same.wav", "spur": 0, "startTakt": 0, "laengeTakte": 4 }] });
        let mut project = migrate(&raw, "nested").unwrap();
        let inner = ObjectId("arrangement:shared".into());
        let track = project.tracks[0].id.clone();
        project.arrangements.push(Arrangement {
            id: inner.clone(),
            name: "Shared section".into(),
            length: MusicalTime::ticks(15360),
            track_ids: vec![track.clone()],
            markers: Vec::new(),
            regions: Vec::new(),
        });
        for repeat in 0..2 {
            project.clips.push(Clip {
                muted: false,
                color: None,
                id: ObjectId(format!("clip:reference:{repeat}")),
                name: "Shared".into(),
                arrangement_id: project.root_arrangement_id.clone(),
                track_id: track.clone(),
                start: MusicalTime::ticks(repeat * 3840),
                duration: MusicalTime::ticks(3840),
                gain_db: 0.0,
                fades: Fades::default(),
                content: ClipContent::Arrangement {
                    arrangement_id: inner.clone(),
                    offset: MusicalTime::ZERO,
                    repeats: 1,
                },
                processing: Vec::new(),
                polarity: false,
                offset_ms: 0.0,
                pitch_semitones: 0.0,
                pitch_mode: PitchMode::Speed,
            });
        }
        project.validate().unwrap();
        assert_eq!(roundtrip(&project), project);
        let mut cycle = project.clone();
        let mut clip = cycle.clips.last().unwrap().clone();
        clip.id = ObjectId("clip:back-reference".into());
        clip.arrangement_id = inner;
        clip.content = ClipContent::Arrangement {
            arrangement_id: cycle.root_arrangement_id.clone(),
            offset: MusicalTime::ZERO,
            repeats: 1,
        };
        cycle.clips.push(clip);
        assert!(cycle.validate().unwrap_err().contains("Kreis"));
        project.routes.push(Route {
            id: ObjectId("route:feedback".into()),
            from: RoutePort::Master(project.master.id.clone()),
            to: RoutePort::Track(track),
            gain_db: 0.0,
            enabled: true,
            pre_fader: false,
        });
        assert!(project.validate().unwrap_err().contains("Kreis"));
    }

    /// Dieselbe Kennung für beide Migrationen — die abgeleiteten Kennungen
    /// hängen daran, und nur so ist „kein Bit" überhaupt prüfbar.
    const RASTER_IDENTITAET: &str = "raster-rueckweg";

    /// Ein globaler Sequenzer im Altformat: vier Stimmen, zwei Plätze, eine
    /// laufende Kette — mit Ratsche, Tor und beiden Spielarten in einem
    /// Muster. `bass` ist die einzige Gate-Stimme; `gates` ist im Altformat
    /// eine Zeile für alle Stimmen.
    fn raster_quelle() -> Value {
        json!({ "sequenzer": {
            "bpm": 124.0,
            "laeuft": true,
            "gainDb": -4.5,
            "stimmen": 4,
            "swing": 0.58,
            "humanizeMs": 3.0,
            "humanizeVelocity": 0.1,
            "seed": 7,
            "platz": 0,
            "klingt": 0,
            "kettenLaenge": 2,
            "kette": [[0, 2], [1, 1]],
            "klaenge": ["kick", "snare", "hat", "bass"],
            "slots": [
                {
                    "name": "Grundmuster",
                    "muster": [
                        [true, false, false, false, true, false, false, false, true, false, false, false, true],
                        [false, false, false, false, true, false, false, false, false, false, false, false, true],
                        [false, false, true, false, false, false, true, false, false, false, true, false, false, false, true],
                        [true, false, false, false, false, false, false, false, true]
                    ],
                    "notenStimmen": [
                        [],
                        [0, 0, 0, 0, 38, 0, 0, 0, 0, 0, 0, 0, 38],
                        [0, 0, 42, 0, 0, 0, 42, 0, 0, 0, 42, 0, 0, 0, 42],
                        [45, 0, 0, 0, 0, 0, 0, 0, 48]
                    ],
                    "velocity": [[], [100, 100, 100, 100, 118], [], [90]],
                    "ratchet": [[], [], [1, 1, 1, 1, 1, 1, 3], []],
                    "gates": [4, 1, 1, 1, 1, 1, 1, 1, 2]
                },
                {
                    "name": "Zweites",
                    "muster": [[false, true, false, true], [], [], [true]],
                    "notenStimmen": [[], [], [], [50]],
                    "gates": [2]
                }
            ]
        }})
    }

    fn raster_sequenzer(project: &Project) -> ObjectId {
        project
            .global_sequencer
            .as_ref()
            .expect("globaler Sequenzer")
            .id
            .clone()
    }

    fn raster_rueckweg(project: &Project) -> Project {
        let sicht = export_seq(project, &raster_sequenzer(project)).expect("Rastersicht");
        migrate(&json!({ "sequenzer": sicht }), RASTER_IDENTITAET).expect("Rückweg migrierbar")
    }

    /// Die Ereignisse eines globalen Sequenzers über gut zwei Sekunden, mit
    /// ihrem Geräteframe. 200 Blöcke zu 512 Frames sind bei 48 kHz 102.400
    /// Frames — bei 124 bpm mehr als ein ganzer Takt.
    fn raster_ereignisse(
        project: &Project,
    ) -> (usize, Vec<(u64, crate::projekt::planung::CallbackEvent)>) {
        use crate::projekt::planung::{BlockPlanner, CallbackPayload, compile_project};
        let plan = compile_project(project, 48_000).expect("Projekt planbar");
        let zeitlinie = plan
            .global_sequencer
            .expect("Zeitlinie des globalen Sequenzers");
        let zahl = zeitlinie.event_count();
        let mut planer = BlockPlanner::new(zeitlinie).expect("Blockplaner");
        let mut paket = CallbackPayload::with_capacity(256);
        let mut spur = Vec::new();
        for block in 0..200u64 {
            planer
                .plan_block(block * 512, 512, &mut paket)
                .expect("Block planbar");
            for ereignis in paket.events() {
                spur.push((
                    paket.event_device_frame(ereignis).expect("Geraeteframe"),
                    *ereignis,
                ));
            }
        }
        (zahl, spur)
    }

    #[test]
    fn project_grid_view_round_trips_a_migrated_pattern_without_changing_a_bit() {
        let vorher = migrate(&raster_quelle(), RASTER_IDENTITAET).unwrap();
        let sicht = export_seq(&vorher, &raster_sequenzer(&vorher)).unwrap();
        for slot in sicht["slots"].as_array().unwrap() {
            assert!(
                slot.get("freieNoten").is_none(),
                "ein migriertes Muster hat keine freie Note; das Feld steht nur, wenn es eine gibt"
            );
        }
        let nachher = raster_rueckweg(&vorher);
        assert_eq!(
            serde_json::to_value(&vorher.patterns).unwrap(),
            serde_json::to_value(&nachher.patterns).unwrap(),
            "der Weg zurück ins Raster ändert bei rasternahen Noten kein Bit"
        );
        assert_eq!(
            serde_json::to_value(&vorher.global_sequencer.as_ref().unwrap().state).unwrap(),
            serde_json::to_value(&nachher.global_sequencer.as_ref().unwrap().state).unwrap(),
        );
        let spielarten = |project: &Project| {
            project
                .tracks
                .iter()
                .map(|track| (track.name.clone(), voice_note_mode(track), track.enabled))
                .collect::<Vec<_>>()
        };
        assert_eq!(spielarten(&vorher), spielarten(&nachher));
        // Kontrolle: Der Vergleich ist nicht leer — das Muster trägt Noten,
        // eine Ratsche, ein Tor und beide Spielarten.
        let muster = vorher
            .patterns
            .iter()
            .find(|pattern| pattern.name == "Grundmuster")
            .unwrap();
        assert_eq!(muster.notes.len(), 12);
        assert!(muster.notes.iter().any(|note| note.ratchet == 3));
        assert!(
            muster
                .notes
                .iter()
                .any(|note| note.duration == MusicalTime::ticks(960))
        );
        assert!(muster.notes.iter().any(|note| note.mode == NoteMode::Gate));
        assert!(
            muster
                .notes
                .iter()
                .any(|note| note.mode == NoteMode::OneShot)
        );
    }

    #[test]
    fn project_grid_view_keeps_every_event_at_the_same_frame() {
        let vorher = migrate(&raster_quelle(), RASTER_IDENTITAET).unwrap();
        let nachher = raster_rueckweg(&vorher);
        let (zahl_vorher, spur_vorher) = raster_ereignisse(&vorher);
        let (zahl_nachher, spur_nachher) = raster_ereignisse(&nachher);
        assert!(
            zahl_vorher > 0 && !spur_vorher.is_empty(),
            "ohne Ereignisse misst der Vergleich nichts"
        );
        assert_eq!(zahl_vorher, zahl_nachher, "gleiche Ereigniszahl");
        assert_eq!(
            spur_vorher, spur_nachher,
            "gleiche Ereignisse, gleiche Frames"
        );
        // Kontrolle: Eine um ein Sechzehntel verschobene Note ergibt eine
        // andere Spur — der Vergleich oben würde einen Unterschied also sehen.
        let mut verschoben = vorher.clone();
        let muster = verschoben
            .patterns
            .iter_mut()
            .find(|pattern| pattern.name == "Grundmuster")
            .unwrap();
        muster.notes[0].start = MusicalTime::ticks(GRID_TICKS);
        verschoben.validate().unwrap();
        assert_ne!(raster_ereignisse(&verschoben).1, spur_vorher);
    }

    #[test]
    fn project_grid_view_counts_free_notes_and_the_merge_keeps_them() {
        let mut project = migrate(&raster_quelle(), RASTER_IDENTITAET).unwrap();
        let owner = raster_sequenzer(&project);
        let stimmen = project.global_sequencer.as_ref().unwrap().track_ids.clone();
        let platz = project.global_sequencer.as_ref().unwrap().state.pattern_ids[0].clone();
        let index = project
            .patterns
            .iter()
            .position(|pattern| pattern.id == platz)
            .unwrap();
        let erste = project.patterns[index].notes[0].clone();
        let bass = project.patterns[index]
            .notes
            .iter()
            .find(|note| note.track_id == stimmen[3])
            .unwrap()
            .clone();
        let frei = vec![
            // nicht auf einem Sechzehntel
            Note {
                id: ObjectId("note:frei:zwischen".into()),
                start: MusicalTime::ticks(360),
                ..erste.clone()
            },
            // zweite Tonhöhe auf derselben Spur und demselben Schritt
            Note {
                id: ObjectId("note:frei:zweiterton".into()),
                pitch: erste.pitch + 7,
                ..erste.clone()
            },
            // dieselbe Zelle noch einmal: zwei gleiche Tonhöhen übereinander
            Note {
                id: ObjectId("note:frei:doppelt".into()),
                ..erste.clone()
            },
            // länger als das Muster
            Note {
                id: ObjectId("note:frei:lang".into()),
                start: MusicalTime::ticks(3600),
                duration: MusicalTime::ticks(7680),
                ..bass.clone()
            },
            Note {
                id: ObjectId("note:frei:erinnert".into()),
                start: MusicalTime::ticks(1200),
                original_start: Some(MusicalTime::ticks(1180)),
                ..erste.clone()
            },
        ];
        project.patterns[index].notes.extend(frei.iter().cloned());
        project.validate().unwrap();

        let sauber = migrate(&raster_quelle(), RASTER_IDENTITAET).unwrap();
        let ohne_freie = export_seq(&sauber, &owner).unwrap();
        let sicht = export_seq(&project, &owner).unwrap();
        assert_eq!(sicht["slots"][0]["freieNoten"], json!(frei.len()));
        assert!(sicht["slots"][1].get("freieNoten").is_none());
        assert_eq!(
            sicht["slots"][0]["muster"], ohne_freie["slots"][0]["muster"],
            "das Raster zeigt die freien Noten nicht und verändert seine Zellen nicht"
        );

        let mut slot = sicht["slots"][0].clone();
        slot["muster"][1][4] = json!(false);
        slot["muster"][1][6] = json!(true);
        slot["notenStimmen"][1][4] = json!(36);
        slot["notenStimmen"][1][6] = json!(40);
        let stehengeblieben = merge_seq(&mut project, &platz, &slot).unwrap();
        assert_eq!(stehengeblieben, frei.len());

        let noten = &project.patterns[index].notes;
        let (geschrieben, gehalten) = noten.split_at(noten.len() - frei.len());
        for note in &frei {
            // Kontrolle: Was der Slot allein beschreibt, kennt keine der
            // freien Noten — ohne die Regel, die sie anhängt, wären sie mit
            // diesem Schreiben verloren.
            assert!(
                !geschrieben.iter().any(|andere| andere.id == note.id),
                "{} steht im Raster und nicht daneben",
                note.id.0
            );
            assert!(
                gehalten.contains(note),
                "{} hat das Zurückschreiben nicht überlebt",
                note.id.0
            );
        }
        let danach = export_seq(&project, &owner).unwrap();
        assert_eq!(danach["slots"][0]["muster"], slot["muster"]);
        assert_eq!(danach["slots"][0]["notenStimmen"], slot["notenStimmen"]);
        assert_eq!(danach["slots"][0]["freieNoten"], json!(frei.len()));
        assert_eq!(
            danach["slots"][1], ohne_freie["slots"][1],
            "ein Muster, das niemand angefasst hat, bleibt Feld für Feld dasselbe"
        );
    }

    #[test]
    fn project_grid_snap_moves_one_note_and_calls_nobody() {
        let mut project = migrate(&raster_quelle(), RASTER_IDENTITAET).unwrap();
        let owner = raster_sequenzer(&project);
        let platz = project.global_sequencer.as_ref().unwrap().state.pattern_ids[0].clone();
        let index = project
            .patterns
            .iter()
            .position(|pattern| pattern.id == platz)
            .unwrap();
        let erste = project.patterns[index].notes[0].clone();
        project.patterns[index].notes.push(Note {
            id: ObjectId("note:frei:zuraster".into()),
            start: MusicalTime::ticks(360),
            duration: MusicalTime::ticks(300),
            ..erste
        });
        project.validate().unwrap();
        let vorher = export_seq(&project, &owner).unwrap();
        assert_eq!(vorher["slots"][0]["freieNoten"], json!(1));

        let mut note = project.patterns[index].notes.last().unwrap().clone();
        snap_to_grid(&mut note);
        assert_eq!(
            note.start,
            MusicalTime::ticks(480),
            "360 Ticks rasten auf 480"
        );
        assert_eq!(
            note.duration,
            MusicalTime::ticks(240),
            "300 Ticks Dauer werden ein ganzes Sechzehntel"
        );
        assert_eq!(
            export_seq(&project, &owner).unwrap(),
            vorher,
            "gerastet wird die übergebene Note, nicht das Dokument"
        );

        *project.patterns[index].notes.last_mut().unwrap() = note;
        project.validate().unwrap();
        let danach = export_seq(&project, &owner).unwrap();
        assert!(danach["slots"][0].get("freieNoten").is_none());
        assert_eq!(danach["slots"][0]["muster"][0][2], json!(true));
    }

    /// Der Knopf-Griff: alle freien Noten eines Musters auf einmal — und
    /// die zurückgegebene Zahl sagt, was danach noch frei ist.
    ///
    /// Die Kontrolle steckt im selben Test: Zwei Noten, die auf dieselbe Zelle
    /// rasten, teilen sich einen Platz, den das Raster nur einmal hat. Eine bleibt
    /// frei.
    #[test]
    fn project_grid_snap_free_notes_moves_all_of_them_and_counts_what_stays() {
        let mut project = migrate(&raster_quelle(), RASTER_IDENTITAET).unwrap();
        let owner = raster_sequenzer(&project);
        let platz = project.global_sequencer.as_ref().unwrap().state.pattern_ids[0].clone();
        let index = project
            .patterns
            .iter()
            .position(|pattern| pattern.id == platz)
            .unwrap();
        let erste = project.patterns[index].notes[0].clone();
        project.patterns[index].notes.push(Note {
            id: ObjectId("note:frei:eine".into()),
            start: MusicalTime::ticks(360),
            duration: MusicalTime::ticks(300),
            ..erste.clone()
        });
        project.validate().unwrap();
        assert_eq!(
            export_seq(&project, &owner).unwrap()["slots"][0]["freieNoten"],
            json!(1)
        );

        assert_eq!(snap_free_notes(&mut project, &platz).unwrap(), 0);
        let gerastet = project.patterns[index]
            .notes
            .iter()
            .find(|note| note.id.0 == "note:frei:eine")
            .unwrap();
        assert_eq!(gerastet.start, MusicalTime::ticks(480));
        assert_eq!(gerastet.duration, MusicalTime::ticks(240));
        let danach = export_seq(&project, &owner).unwrap();
        assert!(danach["slots"][0].get("freieNoten").is_none());
        assert_eq!(danach["slots"][0]["muster"][0][2], json!(true));

        // Kontrolle: zwei freie Noten auf dieselbe Zelle - eine bleibt frei.
        // Beide liegen zwischen den Sechzehnteln und runden auf 1200 - sonst
        // waere die zweite schon vor dem Rasten eine Zelle.
        for (kennung, tick) in [("note:frei:a", 1160), ("note:frei:b", 1170)] {
            project.patterns[index].notes.push(Note {
                id: ObjectId(kennung.into()),
                start: MusicalTime::ticks(tick),
                duration: MusicalTime::ticks(240),
                ..erste.clone()
            });
        }
        project.validate().unwrap();
        assert_eq!(
            export_seq(&project, &owner).unwrap()["slots"][0]["freieNoten"],
            json!(2)
        );
        assert_eq!(
            snap_free_notes(&mut project, &platz).unwrap(),
            1,
            "zwei Noten auf einer Zelle: eine bleibt frei, und die Zahl sagt es"
        );
    }

    /// Alle Unterschiede zweier Dokumentwerte — ein Eintrag je Feld.
    ///
    /// Listen mit Kennungen werden nach Kennung gepaart, nicht nach Platz:
    /// Sonst sähe ein Clip, der seine Kennung wechselt, wie ein anderer Clip an
    /// derselben Stelle aus, und der Identitätsverlust fiele als Zahlenunterschied
    /// irgendwo anders auf.
    fn unterschiede_b(pfad: &str, vorher: &Value, nachher: &Value, aus: &mut Vec<String>) {
        fn kennung(wert: &Value) -> Option<&str> {
            wert.get("id").and_then(Value::as_str)
        }
        match (vorher, nachher) {
            (Value::Object(a), Value::Object(b)) => {
                for (schluessel, wert) in a {
                    let pfad = format!("{pfad}.{schluessel}");
                    match b.get(schluessel) {
                        Some(anderer) => unterschiede_b(&pfad, wert, anderer, aus),
                        None => aus.push(format!("{pfad}: {wert} -> (fehlt)")),
                    }
                }
                for (schluessel, wert) in b {
                    if !a.contains_key(schluessel) {
                        aus.push(format!("{pfad}.{schluessel}: (fehlt) -> {wert}"));
                    }
                }
            }
            (Value::Array(a), Value::Array(b)) => {
                let mit_kennung = !a.is_empty()
                    && !b.is_empty()
                    && a.iter().chain(b.iter()).all(|wert| kennung(wert).is_some());
                if mit_kennung {
                    for wert in a {
                        let id = kennung(wert).unwrap_or_default();
                        let pfad = format!("{pfad}[{id}]");
                        match b.iter().find(|anderer| kennung(anderer) == Some(id)) {
                            Some(anderer) => unterschiede_b(&pfad, wert, anderer, aus),
                            None => aus.push(format!("{pfad}: vorhanden -> VERSCHWUNDEN")),
                        }
                    }
                    for wert in b {
                        let id = kennung(wert).unwrap_or_default();
                        if !a.iter().any(|alt| kennung(alt) == Some(id)) {
                            aus.push(format!("{pfad}[{id}]: (fehlt) -> NEU"));
                        }
                    }
                } else {
                    if a.len() != b.len() {
                        aus.push(format!("{pfad}: Laenge {} -> {}", a.len(), b.len()));
                    }
                    for (index, (wert, anderer)) in a.iter().zip(b).enumerate() {
                        unterschiede_b(&format!("{pfad}[{index}]"), wert, anderer, aus);
                    }
                }
            }
            _ if vorher != nachher => aus.push(format!("{pfad}: {vorher} -> {nachher}")),
            _ => {}
        }
    }

    /// Was beim Speichern aus der Schnittfläche erlaubt anders wird.
    ///
    /// `legacy` ist das Herkunftsprotokoll (jedes Speichern hängt die Sicht
    /// an), `legacyParameters` der Rohspiegel der Spurzeile in der Sicht:
    /// beides keine fachlichen Felder des Dokuments. Alles andere ist eines.
    fn erlaubt_b(zeile: &str) -> bool {
        zeile.starts_with("$.legacy") || zeile.contains(".legacyParameters")
    }

    /// Die Sicht, wie sie über den Draht kommt: als Text und wieder zurück.
    fn ueber_draht(sicht: &Value) -> Value {
        serde_json::from_str(&serde_json::to_string(sicht).unwrap()).unwrap()
    }

    fn clip_c<'a>(project: &'a Project, name: &str) -> &'a Clip {
        project
            .clips
            .iter()
            .find(|clip| clip.name == name)
            .unwrap_or_else(|| panic!("Clip {name} fehlt"))
    }

    fn clip_mut<'a>(project: &'a mut Project, name: &str) -> &'a mut Clip {
        project
            .clips
            .iter_mut()
            .find(|clip| clip.name == name)
            .unwrap_or_else(|| panic!("Clip {name} fehlt"))
    }

    /// Ein gültiges Projekt, in dem jedes Feld besetzt ist, das die Schnittansicht
    /// nicht darstellt — so, wie es entsteht:
    ///
    /// * `bass.wav`: Polarität, Zeitlage 7,25 ms, Kantenhülle 12 ms, ein
    ///   Warpmarker, `preserve_pitch = false`, eine vom Wert der Sicht
    ///   abweichende Dehnung und Quelldauer, eine Spektralbearbeitung.
    /// * `lead.wav`: Tonhöhe +2 Halbtöne mit `PreserveDuration`, eine
    ///   Tonhöhenbearbeitung — und der Clip spielt eine abgeleitete Quelle mit
    ///   Fingerabdruck, Herkunftsliste und früherem Ort.
    fn projekt_d() -> Project {
        let mut project = migrate(
            &json!({
                "v": 2, "tempo": 120.0, "masterDb": -1.5,
                "spuren": [{ "name": "Bass" }, { "name": "Lead" }],
                "clips": [
                    { "id": "bass", "pfad": "bass.wav", "spur": 0, "startTakt": 1.0,
                      "laengeTakte": 4.0, "quelleStartS": 0.5, "db": -3.0,
                      "einblendTakte": 0.25, "ausblendTakte": 0.5,
                      "ankerS": 0.25, "intervallS": 0.5, "schlaegeJeTakt": 4 },
                    { "id": "lead", "pfad": "lead.wav", "spur": 1, "startTakt": 2.0,
                      "laengeTakte": 2.0 }
                ],
                "marken": [{ "takt": 1.0, "name": "Drop" }],
                "regionen": [{ "vonTakt": 2.0, "bisTakt": 3.0, "name": "Refrain" }]
            }),
            "datei",
        )
        .unwrap();

        let lead_roh = project
            .sources
            .iter()
            .find(|quelle| quelle.location == "lead.wav")
            .unwrap()
            .id
            .clone();
        let abgeleitet = ObjectId("probe:quelle:lead-plus2".into());
        project.sources.push(Source {
            id: abgeleitet.clone(),
            name: "Lead +2".into(),
            location: "abgeleitet/lead-plus2.wav".into(),
            previous_locations: vec!["lead.wav".into()],
            format: Some(SourceFormat {
                sample_rate: 44_100,
                channels: 2,
                frames: Some(441_000),
            }),
            fingerprint: Some(Fingerprint {
                algorithm: "sha256".into(),
                value: "aa55aa55".into(),
            }),
            beatgrid: None,
            origin: SourceOrigin::Derived {
                source_ids: vec![lead_roh],
                operation: "pitchShift".into(),
                parameters: Parameters::from([("halbtoene".to_string(), json!(2.0))]),
                provider: None,
            },
        });
        let lead = clip_mut(&mut project, "lead.wav");
        lead.name = "Lead +2".into();
        lead.content = ClipContent::Audio {
            source_id: abgeleitet.clone(),
            source_start: SourceTime(0.0),
            source_duration: SourceTime(4.0),
            warp: Warp::default(),
        };
        lead.pitch_semitones = 2.0;
        lead.pitch_mode = PitchMode::PreserveDuration;
        lead.processing.push(Processing {
            id: ObjectId("probe:bearbeitung:ton".into()),
            kind: ProcessingKind::PitchShift,
            enabled: true,
            parameters: Parameters::from([("halbtoene".to_string(), json!(2.0))]),
            source_range: None,
            frequency_range_hz: None,
            result_source_id: Some(abgeleitet),
        });

        let bass = clip_mut(&mut project, "bass.wav");
        bass.name = "Bass".into();
        bass.polarity = true;
        bass.offset_ms = 7.25;
        bass.fades.minimum_ms = 12.0;
        if let ClipContent::Audio {
            source_duration,
            warp,
            ..
        } = &mut bass.content
        {
            *source_duration = SourceTime(7.9);
            warp.preserve_pitch = false;
            warp.ratio = 1.0125;
            warp.markers.push(WarpMarker {
                id: ObjectId("probe:warpmarker:1".into()),
                source: SourceTime(1.5),
                position: MusicalTime::from_quarters(4.0).unwrap(),
            });
        }
        bass.processing.push(Processing {
            id: ObjectId("probe:bearbeitung:spektral".into()),
            kind: ProcessingKind::SpectralGain,
            enabled: true,
            parameters: Parameters::from([("gainDb".to_string(), json!(-12.0))]),
            source_range: Some(SourceRange {
                start: SourceTime(1.0),
                end: SourceTime(2.0),
            }),
            frequency_range_hz: Some([3_900.0, 4_100.0]),
            result_source_id: None,
        });

        project.arrangements[0].markers[0].id = ObjectId("probe:marker:fremd".into());
        project.arrangements[0].regions[0].id = ObjectId("probe:region:fremd".into());
        let spur = project.tracks[0].id.clone();
        project.automation.push(AutomationLane {
            id: ObjectId("probe:bahn".into()),
            target_id: spur,
            effect_id: None,
            rhythmus: None,
            parameter: "spurPegel".into(),
            enabled: true,
            mode: AutomationMode::Read,
            points: vec![
                AutomationPoint {
                    id: ObjectId("probe:bahn:p:0".into()),
                    at: MusicalTime::ticks(0),
                    value: 1.0,
                    curve: "linear".into(),
                },
                AutomationPoint {
                    id: ObjectId("probe:bahn:p:3840".into()),
                    at: MusicalTime::ticks(3_840),
                    value: 0.5,
                    curve: "hold".into(),
                },
            ],
        });
        project.validate().expect("Fixture ist gueltig");
        project
    }

    /// Ein kanonisches Projekt mit Polarität, Zeitlage 7,25 ms, Tonhöhe +2 /
    /// `PreserveDuration` und Bearbeitungen; über die Schnittansicht wird nur ein
    /// Clipname geändert und gesichert. Alles andere muss bleiben — auch alles, was die
    /// Ansicht nie gezeigt hat.
    ///
    /// Die Ausgabe im Fehlerfall ist die Feldmatrix.
    #[test]
    fn noop_roundtrip_ueber_die_schnittansicht_erhaelt_jedes_feld() {
        let vorher = projekt_d();
        let mut sicht = export_cut_v2(&vorher).unwrap();
        sicht["clips"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|clip| clip["name"] == "Bass")
            .unwrap()["name"] = json!("Bass neu");
        let eingang = ueber_draht(&sicht);

        let mut nachher = vorher.clone();
        merge_cut_v2(&mut nachher, &eingang, "datei").expect("uebernehmbar");

        // Soll: dasselbe Dokument, ein Clipname und die Revision.
        let mut soll = vorher.clone();
        clip_mut(&mut soll, "Bass").name = "Bass neu".into();
        soll.edit_revision += 1;

        let mut matrix = Vec::new();
        unterschiede_b(
            "$",
            &serde_json::to_value(&soll).unwrap(),
            &serde_json::to_value(&nachher).unwrap(),
            &mut matrix,
        );
        matrix.retain(|zeile| !erlaubt_b(zeile));
        assert!(
            matrix.is_empty(),
            "Feldmatrix kanonisch -> Schnittansicht -> kanonisch ({} Felder weichen ab):\n{}",
            matrix.len(),
            matrix.join("\n")
        );

        // Zweites Speichern ohne jede Änderung: nichts bewegt sich mehr.
        let mut zweite_sicht = export_cut_v2(&nachher).unwrap();
        zweite_sicht = ueber_draht(&zweite_sicht);
        let mut zweimal = nachher.clone();
        merge_cut_v2(&mut zweimal, &zweite_sicht, "datei").expect("uebernehmbar");
        let mut soll_zwei = nachher.clone();
        soll_zwei.edit_revision += 1;
        let mut matrix = Vec::new();
        unterschiede_b(
            "$",
            &serde_json::to_value(&soll_zwei).unwrap(),
            &serde_json::to_value(&zweimal).unwrap(),
            &mut matrix,
        );
        matrix.retain(|zeile| !erlaubt_b(zeile));
        assert!(
            matrix.is_empty(),
            "zweites Speichern ohne Aenderung bewegt {} Felder:\n{}",
            matrix.len(),
            matrix.join("\n")
        );
    }

    /// Was die Ansicht ausdrücklich ändert, kommt an — und nur das.
    ///
    /// Verschieben, Kürzen, Pegel und Quellstart sind Sichtfelder: Sie gelten.
    /// Alles, was die Sicht nicht trägt, bleibt am Clip, und abgeleitete Werte
    /// folgen der Änderung mit der bewahrten Dehnung (die Quelldauer eines
    /// gekürzten Clips rechnet mit seiner Dehnung, nicht mit der Vorgabe).
    #[test]
    fn geaenderte_sichtfelder_kommen_an_und_nur_diese() {
        let vorher = projekt_d();
        let mut sicht = export_cut_v2(&vorher).unwrap();
        {
            let clips = sicht["clips"].as_array_mut().unwrap();
            let bass = clips.iter_mut().find(|c| c["name"] == "Bass").unwrap();
            bass["startTakt"] = json!(2.5);
            bass["laengeTakte"] = json!(3.0);
            bass["db"] = json!(-6.0);
            let lead = clips.iter_mut().find(|c| c["name"] == "Lead +2").unwrap();
            lead["quelleStartS"] = json!(0.25);
            lead["name"] = json!("Lead lauter");
        }
        let mut nachher = vorher.clone();
        merge_cut_v2(&mut nachher, &ueber_draht(&sicht), "datei").expect("uebernehmbar");

        let mut soll = vorher.clone();
        soll.edit_revision += 1;
        // Das Hauptarrangement wächst mit dem Ende des spätesten Clips (2,5 + 3 Takte).
        soll.arrangements[0].length = MusicalTime::from_quarters(5.5 * 4.0).unwrap();
        {
            let bass = clip_mut(&mut soll, "Bass");
            bass.start = MusicalTime::from_quarters(2.5 * 4.0).unwrap();
            bass.duration = MusicalTime::from_quarters(3.0 * 4.0).unwrap();
            bass.gain_db = -6.0;
            if let ClipContent::Audio {
                source_duration,
                warp,
                ..
            } = &mut bass.content
            {
                // Dieselbe Formel wie `import_cut`, mit der bewahrten Dehnung.
                assert_eq!(
                    warp.ratio, 1.0125,
                    "Fixture: die Dehnung weicht von der Sicht ab"
                );
                *source_duration =
                    SourceTime(canonical_persisted_number(3.0 * 240.0 / 120.0 / 1.0125));
            }
            let lead = clip_mut(&mut soll, "Lead +2");
            lead.name = "Lead lauter".into();
            if let ClipContent::Audio { source_start, .. } = &mut lead.content {
                *source_start = SourceTime(0.25);
            }
        }
        let mut matrix = Vec::new();
        unterschiede_b(
            "$",
            &serde_json::to_value(&soll).unwrap(),
            &serde_json::to_value(&nachher).unwrap(),
            &mut matrix,
        );
        matrix.retain(|zeile| !erlaubt_b(zeile));
        assert!(
            matrix.is_empty(),
            "Sichtaenderung: {} Felder weichen vom Soll ab:\n{}",
            matrix.len(),
            matrix.join("\n")
        );
    }

    /// Und eine Quelle, die kein Clip mehr braucht, wird nicht gelöscht (Quellen
    /// gehören dem Projekt).
    #[test]
    fn neue_clips_bekommen_vorgaben_und_geloeschte_verschwinden() {
        let vorher = projekt_d();
        let mut sicht = export_cut_v2(&vorher).unwrap();
        {
            let clips = sicht["clips"].as_array_mut().unwrap();
            clips.retain(|c| c["name"] != "Lead +2");
            clips.push(json!({
                "id": "neu", "pfad": "neu.wav", "name": "Neu", "spur": 1,
                "startTakt": 6.0, "laengeTakte": 1.0
            }));
        }
        let mut nachher = vorher.clone();
        merge_cut_v2(&mut nachher, &ueber_draht(&sicht), "datei").expect("uebernehmbar");

        assert!(
            !nachher.clips.iter().any(|clip| clip.name == "Lead +2"),
            "der gelöschte Clip ist weg"
        );
        assert_eq!(
            clip_c(&nachher, "Bass"),
            clip_c(&vorher, "Bass"),
            "der unveränderte Clip bleibt Feld für Feld, wie er war"
        );
        let neu = clip_c(&nachher, "Neu");
        assert_eq!(
            neu.id,
            id(&nachher, "clip", "neu"),
            "neue Clips bekommen die abgeleitete Kennung"
        );
        assert!(!neu.polarity && neu.offset_ms == 0.0 && neu.pitch_semitones == 0.0);
        assert_eq!(neu.pitch_mode, PitchMode::Speed);
        assert!(neu.processing.is_empty());
        assert_eq!(
            nachher.sources.len(),
            vorher.sources.len() + 1,
            "die neue Quelle kommt dazu, die abgeleitete bleibt als Quelle des Projekts"
        );
        assert!(
            nachher
                .sources
                .iter()
                .any(|quelle| quelle.id.0 == "probe:quelle:lead-plus2"),
            "die abgeleitete Quelle wird nie still gelöscht"
        );
    }

    /// Ein anderer Pfad ist eine andere Quelle — aber derselbe Clip.
    ///
    /// So wechselt „Spektrum" den Clip auf die neue Datei.
    #[test]
    fn pfadwechsel_behaelt_den_clip_und_legt_eine_neue_quelle_an() {
        let vorher = projekt_d();
        let mut sicht = export_cut_v2(&vorher).unwrap();
        sicht["clips"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|c| c["name"] == "Lead +2")
            .unwrap()["pfad"] = json!("abgeleitet/lead-plus5.wav");
        let mut nachher = vorher.clone();
        merge_cut_v2(&mut nachher, &ueber_draht(&sicht), "datei").expect("uebernehmbar");

        let alt = clip_c(&vorher, "Lead +2");
        let neu = clip_c(&nachher, "Lead +2");
        assert_eq!(neu.id, alt.id, "dieselbe Kennung");
        assert_eq!(neu.pitch_semitones, 2.0);
        assert_eq!(neu.pitch_mode, PitchMode::PreserveDuration);
        assert_eq!(neu.processing, alt.processing);
        let (
            ClipContent::Audio {
                source_id: alt_quelle,
                ..
            },
            ClipContent::Audio {
                source_id: neue_quelle,
                ..
            },
        ) = (&alt.content, &neu.content)
        else {
            panic!("Audioclips erwartet");
        };
        assert_ne!(
            neue_quelle, alt_quelle,
            "der neue Pfad ist eine neue Quelle"
        );
        let quelle = nachher
            .sources
            .iter()
            .find(|quelle| &quelle.id == neue_quelle)
            .expect("die neue Quelle steht im Projekt");
        assert_eq!(quelle.location, "abgeleitet/lead-plus5.wav");
        assert!(
            nachher
                .sources
                .iter()
                .any(|quelle| &quelle.id == alt_quelle),
            "die alte abgeleitete Quelle bleibt stehen"
        );
    }

    /// Der Stem-Clip einer eingefrorenen Spur überlebt das Speichern.
    ///
    /// Einfrieren legt einen Clip dazu, der die ganze Spur als Stem spielt — und liegt
    /// voll über den Originalen. Die Fläche darf überlappende Clips nur bis zur halben
    /// Länge halten und kann ihn deshalb nicht darstellen: Sie schickt ihn nicht
    /// zurück.
    #[test]
    fn der_stem_clip_einer_eingefrorenen_spur_ueberlebt_das_speichern() {
        use crate::schnitt::{auftauen, einfrieren, ist_eingefroren};
        let mut vorher = projekt_d();
        let spur = vorher.tracks[0].id.clone();
        einfrieren(
            &mut vorher,
            &spur,
            std::path::Path::new("stems/bass-spur1.wav"),
            4.0,
        )
        .expect("einfrieren");
        vorher.validate().expect("eingefroren ist gueltig");

        let mut sicht = export_cut_v2(&vorher).unwrap();
        let clips = sicht["clips"].as_array_mut().unwrap();
        let davor = clips.len();
        clips.retain(|c| !c["id"].as_str().unwrap().ends_with(":freeze:clip"));
        assert_eq!(
            clips.len() + 1,
            davor,
            "Kontrolle: die Sicht trägt den Stem-Clip, und die Fläche lässt ihn weg"
        );
        clips.iter_mut().find(|c| c["name"] == "Lead +2").unwrap()["name"] = json!("Lead zwei");

        let mut nachher = vorher.clone();
        merge_cut_v2(&mut nachher, &ueber_draht(&sicht), "datei").expect("uebernehmbar");

        let stem = |project: &Project| {
            project
                .clips
                .iter()
                .find(|clip| clip.id.0.ends_with(":freeze:clip"))
                .cloned()
        };
        assert_eq!(
            stem(&nachher),
            stem(&vorher),
            "der Stem-Clip bleibt, wie er war"
        );
        assert!(stem(&nachher).is_some());
        assert!(
            ist_eingefroren(&nachher, &spur),
            "die Originale tragen weiter ihre Freeze-Bearbeitung"
        );
        assert_eq!(
            clip_c(&nachher, "Bass").processing,
            clip_c(&vorher, "Bass").processing
        );
        assert_eq!(
            nachher.sources, vorher.sources,
            "auch die Freeze-Quelle bleibt"
        );
        // Und der Weg zurück funktioniert noch: Auftauen findet, was es sucht.
        let mut aufgetaut = nachher.clone();
        auftauen(&mut aufgetaut, &spur).expect("auftauen");
        assert!(!ist_eingefroren(&aufgetaut, &spur));
        assert!(
            stem(&aufgetaut).is_none(),
            "das Auftauen nimmt den Stem-Clip weg"
        );
    }

    #[test]
    fn altclient_ohne_stem_bewahrt_region_bis_zum_kanonischen_rootende() {
        use crate::schnitt::{einfrieren, ist_eingefroren};
        let mut vorher = projekt_d();
        vorher.arrangements[0].regions.push(Region {
            id: ObjectId("probe:region:bis-rootende".into()),
            name: "Eine Region mit einem sehr langen Namen".into(),
            start: MusicalTime {
                tick: 15_834,
                sub_tick: 318_127_197,
            },
            end: MusicalTime::ticks(19_200),
        });
        let spur = vorher.tracks[0].id.clone();
        einfrieren(
            &mut vorher,
            &spur,
            std::path::Path::new("stems/bass-spur1.wav"),
            4.0,
        )
        .expect("einfrieren");
        vorher
            .validate()
            .expect("kanonischer Ausgangsstand ist gueltig");
        assert_eq!(vorher.arrangements[0].length, MusicalTime::ticks(19_200));

        let mut sicht = export_cut_v2(&vorher).unwrap();
        let clips = sicht["clips"].as_array_mut().unwrap();
        let davor = clips.len();
        clips.retain(|clip| !clip["id"].as_str().unwrap().ends_with(":freeze:clip"));
        assert_eq!(
            clips.len() + 1,
            davor,
            "genau der echte Stem fehlt im Altclient"
        );
        assert_eq!(
            clips.len(),
            1,
            "die eingefrorenen Originale sind keine Sichtclips"
        );
        assert_eq!(clips[0]["startTakt"], json!(2.0));
        assert_eq!(clips[0]["laengeTakte"], json!(2.0));
        clips[0]["name"] = json!("Lead zwei");
        assert_eq!(sicht["regionen"][1]["bisTakt"], json!(5.0));

        // Eine Region darf nicht selbst ein groesseres Arrangement erfinden.
        let mut ungueltig = sicht.clone();
        ungueltig["regionen"][1]["bisTakt"] = json!(5.25);
        let mut abgewiesen = vorher.clone();
        let fehler = merge_cut_v2(&mut abgewiesen, &ueber_draht(&ungueltig), "datei")
            .expect_err("Region hinter altem Rootende und allen gesendeten Clipenden");
        assert!(fehler.contains("Region"), "{fehler}");
        assert_eq!(
            abgewiesen, vorher,
            "die Absage hinterlaesst keine Teilmutation"
        );

        let mut nachher = vorher.clone();
        merge_cut_v2(&mut nachher, &ueber_draht(&sicht), "datei")
            .expect("gueltige Region liegt im bewahrten kanonischen Arrangement");
        nachher
            .validate()
            .expect("der ganze neue Stand ist gueltig");
        assert!(ist_eingefroren(&nachher, &spur));
        assert_eq!(
            nachher.sources, vorher.sources,
            "Quellen, Format und Herkunft bleiben"
        );
        assert_eq!(
            nachher.arrangements, vorher.arrangements,
            "Region samt Teilticks bleibt"
        );
        assert_eq!(clip_c(&nachher, "Bass"), clip_c(&vorher, "Bass"));
        let stem = vorher
            .clips
            .iter()
            .find(|clip| clip.id.0.ends_with(":freeze:clip"))
            .expect("Stem liegt im kanonischen Dokument");
        assert!(
            nachher.clips.contains(stem),
            "der ganze unveraenderte Stem bleibt"
        );

        let mut soll = vorher.clone();
        clip_mut(&mut soll, "Lead +2").name = "Lead zwei".into();
        soll.edit_revision += 1;
        let mut matrix = Vec::new();
        unterschiede_b(
            "$",
            &serde_json::to_value(&soll).unwrap(),
            &serde_json::to_value(&nachher).unwrap(),
            &mut matrix,
        );
        matrix.retain(|zeile| !erlaubt_b(zeile));
        assert!(
            matrix.is_empty(),
            "Nur Name und Revision duerfen sich aendern:\n{}",
            matrix.join("\n")
        );
    }

    /// Marker und Regionen behalten ihre Kennung, solange die Ansicht sie
    /// nicht ändert — und eine Änderung kommt an.
    #[test]
    fn marker_und_regionen_bleiben_bis_die_ansicht_sie_aendert() {
        let vorher = projekt_d();
        let mut sicht = export_cut_v2(&vorher).unwrap();
        // Unveraendert: dieselben Kennungen, Feld fuer Feld.
        let mut gleich = vorher.clone();
        merge_cut_v2(&mut gleich, &ueber_draht(&sicht), "datei").unwrap();
        assert_eq!(
            gleich.arrangements[0].markers, vorher.arrangements[0].markers,
            "unverändert: dieselbe Kennung mit demselben Namen"
        );
        assert_eq!(
            gleich.arrangements[0].regions,
            vorher.arrangements[0].regions
        );
        assert_eq!(gleich.arrangements[0].markers[0].id.0, "probe:marker:fremd");

        // Eine Änderung kommt an (der Name), und die Region daneben bleibt.
        sicht["marken"][0]["name"] = json!("Drop zwei");
        let mut anders = vorher.clone();
        merge_cut_v2(&mut anders, &ueber_draht(&sicht), "datei").unwrap();
        assert_eq!(anders.arrangements[0].markers[0].name, "Drop zwei");
        assert_eq!(
            anders.arrangements[0].regions,
            vorher.arrangements[0].regions
        );
    }

    /// Abschnitte, freie Noten und Automation bleiben, die Reihenfolge der
    /// Clips im Dokument auch. Ein Projekt, in dem alles zugleich liegt: zwei
    /// Spuren, ein Abschnitt auf der zweiten, ein globaler Sequenzer mit einer
    /// freien Note, eine Automationsbahn.
    #[test]
    fn abschnitte_freie_noten_und_automation_ueberleben_das_speichern() {
        use crate::projekt::bearbeitung::{Strukturwunsch, strukturieren};
        let mut projekt = migrate(
            &json!({
                "schnitt": {
                    "v": 2, "tempo": 124.0,
                    "spuren": [{ "name": "A" }, { "name": "B" }, { "name": "C" }],
                    "clips": [
                        { "id": "a", "pfad": "a.wav", "spur": 0, "startTakt": 0.0, "laengeTakte": 2.0 },
                        { "id": "b", "pfad": "b.wav", "spur": 1, "startTakt": 0.0, "laengeTakte": 2.0 },
                        { "id": "c", "pfad": "c.wav", "spur": 2, "startTakt": 1.0, "laengeTakte": 2.0 }
                    ]
                },
                "sequenzer": raster_quelle()["sequenzer"].clone()
            }),
            "gemischt",
        )
        .unwrap();
        let auf_b = project_clip_id(&projekt, "b.wav");
        strukturieren(
            &mut projekt,
            &Strukturwunsch::Gruppieren {
                clips: vec![auf_b],
                name: "Teil".into(),
            },
        )
        .unwrap();
        // Eine freie Note im ersten Muster des globalen Sequenzers.
        let platz = projekt.global_sequencer.as_ref().unwrap().state.pattern_ids[0].clone();
        let muster = projekt
            .patterns
            .iter()
            .position(|pattern| pattern.id == platz)
            .unwrap();
        let erste = projekt.patterns[muster].notes[0].clone();
        projekt.patterns[muster].notes.push(Note {
            id: ObjectId("probe:note:frei".into()),
            start: MusicalTime::ticks(360),
            duration: MusicalTime::ticks(300),
            ..erste
        });
        let spur_a = projekt.tracks[0].id.clone();
        projekt.automation.push(AutomationLane {
            id: ObjectId("probe:bahn:a".into()),
            target_id: spur_a,
            effect_id: None,
            rhythmus: None,
            parameter: "spurPegel".into(),
            enabled: true,
            mode: AutomationMode::Touch,
            points: vec![AutomationPoint {
                id: ObjectId("probe:bahn:a:p:0".into()),
                at: MusicalTime::ticks(0),
                value: 0.75,
                curve: "linear".into(),
            }],
        });
        projekt.validate().expect("Fixture ist gueltig");

        let mut sicht = export_cut_v2(&projekt).unwrap();
        assert_eq!(sicht["gruppen"].as_array().map(Vec::len), Some(1));
        sicht["clips"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|c| c["name"] == "a.wav")
            .unwrap()["name"] = json!("A neu");
        let mut nachher = projekt.clone();
        merge_cut_v2(&mut nachher, &ueber_draht(&sicht), "gemischt").expect("uebernehmbar");

        assert_eq!(
            nachher.patterns, projekt.patterns,
            "Muster samt freier Note"
        );
        assert!(
            nachher.patterns[muster]
                .notes
                .iter()
                .any(|note| note.id.0 == "probe:note:frei"),
            "die freie Note steht noch da"
        );
        assert_eq!(nachher.global_sequencer, projekt.global_sequencer);
        assert_eq!(nachher.automation, projekt.automation, "die Bahn bleibt");
        assert_eq!(
            nachher.arrangements[1], projekt.arrangements[1],
            "der Abschnitt innen"
        );
        let abschnitte = |p: &Project| {
            p.clips
                .iter()
                .filter(|clip| matches!(clip.content, ClipContent::Arrangement { .. }))
                .cloned()
                .collect::<Vec<_>>()
        };
        assert_eq!(
            abschnitte(&nachher),
            abschnitte(&projekt),
            "der Abschnittsclip"
        );
        let kennungen = |p: &Project| {
            p.clips
                .iter()
                .map(|clip| clip.id.clone())
                .collect::<Vec<_>>()
        };
        assert_eq!(
            kennungen(&nachher),
            kennungen(&projekt),
            "dieselben Clips in derselben Reihenfolge"
        );
        assert_eq!(clip_c(&nachher, "A neu").id, clip_c(&projekt, "a.wav").id);
        nachher.validate().expect("gueltig");
    }

    /// Was sich nicht vertragen kann, wird abgesagt — nicht still verändert.
    ///
    /// Die Fläche kennt keine Warpmarker. Kürzt sie einen Clip so weit, dass ein Marker
    /// hinter sein Ende fiele, gibt es zwei ehrliche Antworten: die Marker mitnehmen
    /// (still verloren) oder absagen.
    #[test]
    fn ein_unmoeglicher_zustand_wird_abgesagt_und_laesst_das_dokument_unveraendert() {
        let vorher = projekt_d();
        let mut sicht = export_cut_v2(&vorher).unwrap();
        {
            // 0,9 Takte: kürzer als der Marker bei einem Takt, aber lang genug für die
            // Spektralbearbeitung. So kann nur der Warpmarker der Grund sein.
            let bass = sicht["clips"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|c| c["name"] == "Bass")
                .unwrap();
            bass["laengeTakte"] = json!(0.9);
            bass["einblendTakte"] = json!(0.0);
            bass["ausblendTakte"] = json!(0.0);
        }
        let mut nachher = vorher.clone();
        let fehler = merge_cut_v2(&mut nachher, &ueber_draht(&sicht), "datei")
            .expect_err("der Warpmarker läge hinter dem Clipende");
        assert!(fehler.contains("Warpmarker"), "{fehler}");
        assert_eq!(nachher, vorher, "eine Absage hinterlässt nichts");

        // Kontrolle: dieselbe Kürzung ohne Warpmarker geht durch — die Absage
        // gilt dem Marker, nicht dem Kürzen.
        let mut ohne = vorher.clone();
        if let ClipContent::Audio { warp, .. } = &mut clip_mut(&mut ohne, "Bass").content {
            warp.markers.clear();
        }
        merge_cut_v2(&mut ohne, &ueber_draht(&sicht), "datei").expect("ohne Marker möglich");
        assert_eq!(
            clip_c(&ohne, "Bass").duration,
            MusicalTime::from_quarters(0.9 * 4.0).unwrap()
        );
    }

    /// Lage, Länge und Blenden rechnet die Sicht aus Ticks in Dezimaltakte; diese
    /// Zahlen sind nie durch Text gegangen, bevor die Fläche sie zurückschickt.
    /// `serde_json` ohne `float_roundtrip` liest 16 bis 17 Stellen nicht immer als die
    /// nächste Zahl.
    #[test]
    fn unveraenderte_krumme_zahlen_bleiben_ueber_den_draht_bitgleich() {
        // Eine feste Folge, kein Zufall: dieselben Zahlen bei jedem Lauf.
        let mut zustand = 0x2545_f491_4f6c_dd1d_u64;
        let mut naechste = move || {
            zustand = zustand
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (zustand >> 11) as f64 / (1u64 << 53) as f64
        };
        let mut clips = Vec::new();
        for spur in 0..5 {
            for nummer in 0..20 {
                clips.push(json!({
                    "id": format!("krumm-{spur}-{nummer}"), "pfad": "krumm.wav", "spur": spur,
                    "startTakt": 1.0 + f64::from(nummer) * 150.0 + naechste() * 100.0,
                    "laengeTakte": 0.5 + naechste() * 3.0,
                    "quelleStartS": naechste() * 2.0,
                    "db": naechste() * 40.0 - 30.0,
                    "einblendTakte": naechste() * 0.2,
                    "ausblendTakte": naechste() * 0.2,
                }));
            }
        }
        let spuren: Vec<Value> = (0..5)
            .map(|nummer| json!({ "name": format!("K{nummer}") }))
            .collect();
        let vorher = migrate(
            &json!({ "v": 2, "tempo": 120.0, "masterDb": 0.0, "spuren": spuren, "clips": clips }),
            "datei",
        )
        .unwrap();
        let sicht = export_cut_v2(&vorher).unwrap();

        // Kontrolle: Der Draht verschiebt in dieser Sicht wirklich Zahlen — sonst bewiese der
        // Test nichts. Liest `serde_json` genau (mit `float_roundtrip`), gibt es nichts zu zeigen.
        let leser_genau = serde_json::from_str::<f64>("-96.65973707396073").unwrap()
            == "-96.65973707396073".parse::<f64>().unwrap();
        let mut krumm = 0;
        for clip in sicht["clips"].as_array().unwrap() {
            for feld in ["startTakt", "laengeTakte", "einblendTakte", "ausblendTakte"] {
                if let Some(x) = clip[feld].as_f64()
                    && over_the_wire(x) != Some(x)
                {
                    krumm += 1;
                }
            }
        }
        assert!(
            leser_genau || krumm > 0,
            "Kontrolle: keine Zahl der Sicht verändert sich über den Draht — der Test prüft nichts"
        );

        let eingang = ueber_draht(&sicht);
        let mut nachher = vorher.clone();
        merge_cut_v2(&mut nachher, &eingang, "datei").expect("uebernehmbar");
        let mut soll = vorher.clone();
        soll.edit_revision += 1;
        let mut matrix = Vec::new();
        unterschiede_b(
            "$",
            &serde_json::to_value(&soll).unwrap(),
            &serde_json::to_value(&nachher).unwrap(),
            &mut matrix,
        );
        matrix.retain(|zeile| !erlaubt_b(zeile));
        assert!(
            matrix.is_empty(),
            "ein Speichern ohne Aenderung bewegt {} Felder ({krumm} Zahlen der Sicht kommen ueber den Draht anders an):\n{}",
            matrix.len(),
            matrix.join("\n")
        );
    }

    /// Jedes Speichern aus der Schnittfläche hängt die ganze Sicht an `legacy` an. Es
    /// bleiben die letzten drei Sichten dieser Art; der Rohstand der Migration (und was
    /// sonst dort liegt) bleibt unberührt.
    #[test]
    fn das_protokoll_der_sichten_behaelt_nur_die_letzten_drei() {
        let mut projekt = projekt_d();
        let fremd: Vec<LegacyDocument> = projekt
            .legacy
            .iter()
            .filter(|eintrag| eintrag.kind != "schnitt-v2-merge")
            .cloned()
            .collect();
        assert!(
            !fremd.is_empty(),
            "Fixture: die Migration legt ihren Rohstand ab"
        );
        let bass = clip_c(&projekt, "Bass").id.0.clone();
        let mut groessen = Vec::new();
        let mut sichtgroesse = 0;
        for lauf in 0..8 {
            let mut sicht = export_cut_v2(&projekt).unwrap();
            sicht["clips"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|c| c["id"] == json!(bass))
                .unwrap()["name"] = json!(format!("Bass {lauf}"));
            sichtgroesse = serde_json::to_string(&sicht).unwrap().len();
            merge_cut_v2(&mut projekt, &ueber_draht(&sicht), "datei").unwrap();
            groessen.push(serde_json::to_string(&projekt).unwrap().len());
        }
        // Kontrolle des Messgeräts: Eine Sicht ist nicht winzig — ohne Grenze
        // wüchse das Dokument bei jedem Speichern um genau diese Zahl.
        assert!(
            sichtgroesse > 1_000,
            "Kontrolle: die Sicht ist nur {sichtgroesse} Zeichen gross — der Test misst nichts"
        );
        let sichten: Vec<&LegacyDocument> = projekt
            .legacy
            .iter()
            .filter(|eintrag| eintrag.kind == "schnitt-v2-merge")
            .collect();
        assert_eq!(
            sichten.len(),
            3,
            "nach acht Speichervorgängen bleiben drei Sichten (Wachstum {groessen:?})"
        );
        let namen: Vec<String> = sichten
            .iter()
            .map(|eintrag| {
                eintrag.content["clips"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|c| c["id"] == json!(bass))
                    .unwrap()["name"]
                    .as_str()
                    .unwrap()
                    .to_string()
            })
            .collect();
        assert_eq!(namen, vec!["Bass 5", "Bass 6", "Bass 7"]);
        // Der Rohstand und alles, was nicht aus dem Speichern kommt, ist unberührt.
        let uebrig: Vec<LegacyDocument> = projekt
            .legacy
            .iter()
            .filter(|eintrag| eintrag.kind != "schnitt-v2-merge")
            .cloned()
            .collect();
        assert_eq!(uebrig, fremd, "ein fremder Eintrag wurde angefasst");
        assert!(
            groessen[7] <= groessen[3] + 64,
            "das Dokument wächst weiter: {groessen:?}"
        );
    }

    /// Die Sicht trägt die vier Felder, jedes mit dem Namen, den die Fläche
    /// und die Taten der Klappe sprechen.
    #[test]
    fn die_sicht_traegt_polaritaet_zeitlage_und_tonhoehe() {
        let sicht = export_cut_v2(&projekt_d()).unwrap();
        let clips = sicht["clips"].as_array().unwrap();
        let bass = clips.iter().find(|c| c["name"] == "Bass").unwrap();
        assert_eq!(bass["polaritaet"], json!(true), "Polarität des Basses");
        assert_eq!(bass["versatzMs"], json!(7.25), "Zeitlage des Basses");
        assert_eq!(bass["tonhoeheHalbtoene"], json!(0.0));
        assert_eq!(bass["tonhoeheModus"], json!("geschwindigkeit"));
        let lead = clips.iter().find(|c| c["name"] == "Lead +2").unwrap();
        assert_eq!(lead["polaritaet"], json!(false));
        assert_eq!(lead["versatzMs"], json!(0.0));
        assert_eq!(lead["tonhoeheHalbtoene"], json!(2.0), "Tonhöhe des Leads");
        assert_eq!(lead["tonhoeheModus"], json!("dauer"), "Modus des Leads");
    }

    /// Eine Kopie aus der Sicht: neue Kennung, neue Lage, alles andere wie das
    /// Original — so, wie die Fläche beim Duplizieren und Einfügen kopiert.
    fn kopie_c(sicht: &mut Value, name: &str, neue_kennung: &str, start_takt: f64) {
        let clips = sicht["clips"].as_array_mut().unwrap();
        let mut kopie = clips.iter().find(|c| c["name"] == name).unwrap().clone();
        kopie["id"] = json!(neue_kennung);
        kopie["startTakt"] = json!(start_takt);
        clips.push(kopie);
    }

    /// Ein Duplikat trägt die Felder ins Dokument. Die Fläche kopiert sie vom
    /// Ursprungsclip (sie stehen in der Sicht); `import_cut` liest sie, und die Kopie
    /// spielt dieselbe Quelle wie das Original — auch eine abgeleitete.
    #[test]
    fn ein_duplikat_traegt_die_klangfelder_ins_dokument() {
        let vorher = projekt_d();
        let bass_alt = clip_c(&vorher, "Bass").clone();
        let lead_alt = clip_c(&vorher, "Lead +2").clone();
        let mut sicht = export_cut_v2(&vorher).unwrap();
        kopie_c(&mut sicht, "Bass", "fl-bass-kopie", 6.0);
        kopie_c(&mut sicht, "Lead +2", "fl-lead-kopie", 8.0);
        let mut nachher = vorher.clone();
        merge_cut_v2(&mut nachher, &ueber_draht(&sicht), "probe-datei")
            .expect("Duplikate sind speicherbar");

        assert_eq!(clip_c(&nachher, "Bass"), &bass_alt, "der Ursprung bleibt");
        assert_eq!(
            clip_c(&nachher, "Lead +2"),
            &lead_alt,
            "der Ursprung bleibt"
        );

        let bass_kopie = nachher
            .clips
            .iter()
            .find(|c| c.id == id(&nachher, "clip", "fl-bass-kopie"))
            .expect("die Kopie des Basses");
        assert!(bass_kopie.polarity, "Polarität");
        assert_eq!(bass_kopie.offset_ms, 7.25, "Zeitlage");
        assert_eq!(bass_kopie.pitch_semitones, 0.0);
        assert_eq!(bass_kopie.pitch_mode, PitchMode::Speed);

        let lead_kopie = nachher
            .clips
            .iter()
            .find(|c| c.id == id(&nachher, "clip", "fl-lead-kopie"))
            .expect("die Kopie des Leads");
        assert!(!lead_kopie.polarity);
        assert_eq!(lead_kopie.offset_ms, 0.0);
        assert_eq!(lead_kopie.pitch_semitones, 2.0, "Tonhöhe");
        assert_eq!(lead_kopie.pitch_mode, PitchMode::PreserveDuration, "Modus");
        // Dieselbe Quelle wie das Original, keine zweite für denselben Ort —
        // die abgeleitete mit ihrer Herkunft, nicht ein neuer Import der Datei.
        let quelle = |clip: &Clip| match &clip.content {
            ClipContent::Audio { source_id, .. } => source_id.clone(),
            _ => panic!("Audioclip erwartet"),
        };
        assert_eq!(quelle(lead_kopie), quelle(&lead_alt), "dieselbe Quelle");
        assert_eq!(quelle(bass_kopie), quelle(&bass_alt), "dieselbe Quelle");
        assert_eq!(
            nachher.sources.len(),
            vorher.sources.len(),
            "kein Ort bekommt eine zweite Quelle"
        );

        // Kontrolle des Messgeräts: Ohne die vier Felder in der Kopie bekommt
        // sie die Vorgaben — der Test misst also, was die Sicht trägt.
        let mut ohne = sicht.clone();
        for clip in ohne["clips"].as_array_mut().unwrap() {
            if clip["id"] == "fl-bass-kopie" || clip["id"] == "fl-lead-kopie" {
                let objekt = clip.as_object_mut().unwrap();
                for feld in [
                    "polaritaet",
                    "versatzMs",
                    "tonhoeheHalbtoene",
                    "tonhoeheModus",
                ] {
                    objekt.remove(feld);
                }
            }
        }
        let mut leer = vorher.clone();
        merge_cut_v2(&mut leer, &ueber_draht(&ohne), "probe-datei").expect("auch ohne Felder");
        let vorgabe = leer
            .clips
            .iter()
            .find(|c| c.id == id(&leer, "clip", "fl-bass-kopie"))
            .unwrap();
        assert!(!vorgabe.polarity && vorgabe.offset_ms == 0.0, "Kontrolle");
    }

    /// Die Fläche ändert diese Felder nie selbst — das tun nur die Taten der Klappe, am
    /// Bearbeitungsdienst vorbei an der Sicht.
    #[test]
    fn eine_veraltete_flaeche_setzt_die_klangfelder_nicht_zurueck() {
        let vorher = projekt_d();
        let bass_alt = clip_c(&vorher, "Bass").clone();
        let lead_alt = clip_c(&vorher, "Lead +2").clone();
        for (art, verbleib) in [("fehlen", None), ("vorgaben", Some(()))] {
            let mut sicht = export_cut_v2(&vorher).unwrap();
            for clip in sicht["clips"].as_array_mut().unwrap() {
                let objekt = clip.as_object_mut().unwrap();
                for feld in [
                    "polaritaet",
                    "versatzMs",
                    "tonhoeheHalbtoene",
                    "tonhoeheModus",
                ] {
                    objekt.remove(feld);
                }
                if verbleib.is_some() {
                    objekt.insert("polaritaet".into(), json!(false));
                    objekt.insert("versatzMs".into(), json!(0.0));
                    objekt.insert("tonhoeheHalbtoene".into(), json!(0.0));
                    objekt.insert("tonhoeheModus".into(), json!("geschwindigkeit"));
                }
            }
            let mut nachher = vorher.clone();
            merge_cut_v2(&mut nachher, &ueber_draht(&sicht), "probe-datei").expect("uebernehmbar");
            assert_eq!(clip_c(&nachher, "Bass"), &bass_alt, "{art}: Bass");
            assert_eq!(clip_c(&nachher, "Lead +2"), &lead_alt, "{art}: Lead");
        }
    }

    /// Bearbeitungen mit Quellbereich: Absage mit Grund, kein stilles Beschneiden.
    #[test]
    fn eine_bearbeitung_ausserhalb_des_fensters_sagt_ab_und_nennt_den_grund() {
        let mut vorher = projekt_d();
        // Ohne Marker, damit nur die Bearbeitung der Grund sein kann.
        if let ClipContent::Audio { warp, .. } = &mut clip_mut(&mut vorher, "Bass").content {
            warp.markers.clear();
        }
        let mut sicht = export_cut_v2(&vorher).unwrap();
        {
            // 0,5 Takte = 1 s Quelle ab 0,5 s: das Fenster endet bei 1,49 s, die
            // Spektralbearbeitung wirkt auf 1,0 bis 2,0 s.
            let bass = sicht["clips"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|c| c["name"] == "Bass")
                .unwrap();
            bass["laengeTakte"] = json!(0.5);
            bass["einblendTakte"] = json!(0.0);
            bass["ausblendTakte"] = json!(0.0);
        }
        let mut nachher = vorher.clone();
        let fehler = merge_cut_v2(&mut nachher, &ueber_draht(&sicht), "probe-datei")
            .expect_err("der Bereich 1,0 bis 2,0 s liegt nicht mehr im Ausschnitt");
        assert!(fehler.contains("Bass"), "der Clip wird genannt: {fehler}");
        assert!(
            fehler.contains("SpectralGain"),
            "die Bearbeitung wird genannt: {fehler}"
        );
        assert!(
            fehler.contains("1.000") && fehler.contains("2.000"),
            "beide Bereiche stehen da: {fehler}"
        );
        assert_eq!(nachher, vorher, "eine Absage hinterlaesst nichts");

        // Kontrolle: Ein Kürzen, das den Bereich nicht berührt, geht durch —
        // die Absage gilt der Bearbeitung, nicht dem Kürzen.
        let mut sicht = export_cut_v2(&vorher).unwrap();
        {
            let bass = sicht["clips"]
                .as_array_mut()
                .unwrap()
                .iter_mut()
                .find(|c| c["name"] == "Bass")
                .unwrap();
            bass["laengeTakte"] = json!(3.0);
            bass["einblendTakte"] = json!(0.0);
            bass["ausblendTakte"] = json!(0.0);
        }
        let mut weiter = vorher.clone();
        merge_cut_v2(&mut weiter, &ueber_draht(&sicht), "probe-datei")
            .expect("ein Kürzen ohne Berührung des Bereichs");
    }

    /// Messung, kein Urteil: Wie weit trägt `serde_json` ohne
    /// `float_roundtrip` eine Gleitkommazahl durch Text und zurück? Jeder
    /// Klangparameter des Dokuments geht diesen Weg (Speichern, Laden, Draht).
    /// Ausgeführt mit `-- --ignored --nocapture messung_c`.
    #[test]
    #[ignore = "Messung: gibt Zahlen aus, urteilt nicht"]
    fn messung_serde_json_gleitkomma_ueber_text() {
        // Eine feste Folge (kein Zufall): 64-Bit-Mischer, gleiche Zahlen bei jedem Lauf.
        let mut zustand = 0x9e37_79b9_7f4a_7c15_u64;
        let mut abweichend = 0u32;
        let mut instabil = 0u32;
        let mut erstes = None;
        let gesamt = 200_000u32;
        for _ in 0..gesamt {
            zustand = zustand
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1);
            let x = (zustand >> 11) as f64 / (1u64 << 53) as f64 * 240.0 - 120.0;
            let text = serde_json::to_string(&x).unwrap();
            let y: f64 = serde_json::from_str(&text).unwrap();
            if x.to_bits() != y.to_bits() {
                abweichend += 1;
                if erstes.is_none() {
                    erstes = Some((text, y));
                }
            }
            let text_zwei = serde_json::to_string(&y).unwrap();
            let z: f64 = serde_json::from_str(&text_zwei).unwrap();
            if y.to_bits() != z.to_bits() {
                instabil += 1;
            }
        }
        eprintln!(
            "MESSUNG serde_json f64 ueber Text: {abweichend} von {gesamt} Zahlen kommen nicht bitgleich zurueck; \
             bei der zweiten Reise (Ergebnis -> Text -> Ergebnis) kommen {instabil} noch einmal anders zurueck; erstes Beispiel: {erstes:?}"
        );
    }

    /// Sieben Clips, vier davon kann die Sicht nicht annehmen (ohne Pfad, Dauer 0, negative Dauer,
    /// Spur 99), drei sind gültig.
    fn datei_mit_abgelehnten_clips() -> Value {
        json!({
            "v": 2, "tempo": 120.0,
            "spuren": [{ "name": "A" }, { "name": "B" }],
            "clips": [
                { "id": "gut-1", "pfad": "a.wav", "spur": 0, "startTakt": 0.0, "laengeTakte": 2.0 },
                { "id": "ohne-pfad", "pfad": "", "spur": 0, "startTakt": 2.0, "laengeTakte": 1.0 },
                { "id": "dauer-null", "pfad": "b.wav", "spur": 1, "startTakt": 0.0, "laengeTakte": 0.0 },
                { "id": "gut-2", "pfad": "c.wav", "spur": 1, "startTakt": 1.0, "laengeTakte": 2.0 },
                { "id": "dauer-minus", "pfad": "d.wav", "spur": 1, "startTakt": 4.0, "laengeTakte": -1.0 },
                { "id": "spur-99", "pfad": "e.wav", "spur": 99, "startTakt": 0.0, "laengeTakte": 1.0 },
                { "id": "gut-3", "pfad": "f.wav", "spur": 0, "startTakt": 3.0, "laengeTakte": 1.0 }
            ]
        })
    }

    /// Grund und Rohstand jedes Berichtseintrags einer Sicht.
    fn bericht_b(sicht: &Value) -> Vec<(String, Value)> {
        sicht
            .get("reparatur")
            .and_then(Value::as_array)
            .map(|liste| {
                liste
                    .iter()
                    .map(|eintrag| {
                        (
                            eintrag["grund"].as_str().unwrap_or("").to_string(),
                            eintrag["roh"].clone(),
                        )
                    })
                    .collect()
            })
            .unwrap_or_default()
    }

    /// Der Bericht: Die Sicht zeigt die vier Clips, die sie nicht annimmt, mit Grund und
    /// Rohstand — und die drei gültigen bleiben Clips.
    #[test]
    fn die_sicht_zeigt_abgelehnte_clips_im_bericht() {
        let projekt = migrate(&datei_mit_abgelehnten_clips(), "probe-b-datei").unwrap();
        let sicht = export_cut_v2(&projekt).unwrap();
        assert_eq!(
            sicht["clips"].as_array().unwrap().len(),
            3,
            "die gültigen bleiben Clips"
        );
        let datei = datei_mit_abgelehnten_clips();
        let alle = datei["clips"].as_array().unwrap();
        assert_eq!(
            bericht_b(&sicht),
            vec![
                ("ohne Pfad".to_string(), alle[1].clone()),
                ("keine positive Dauer".to_string(), alle[2].clone()),
                ("keine positive Dauer".to_string(), alle[4].clone()),
                ("Spur 100 gibt es nicht".to_string(), alle[5].clone()),
            ],
            "Grund und Rohstand je Clip, Wort für Wort, in der Reihenfolge der Datei"
        );
        // Der Rohstand der Migration bleibt der erste Eintrag, der Bericht steht dahinter.
        assert_eq!(projekt.legacy[0].kind, "hades-pre-project-v3");
        assert_eq!(projekt.legacy[1].kind, CUT_REPAIR_KIND);

        // Kontrolle: Ein Dokument ohne Mangel hat weder das Feld noch den Eintrag.
        let sauber = migrate(
            &json!({ "v": 2, "tempo": 120.0, "spuren": [{}],
                "clips": [{ "id": "x", "pfad": "a.wav", "spur": 0, "startTakt": 0.0,
                            "laengeTakte": 1.0 }] }),
            "sauber",
        )
        .unwrap();
        assert!(export_cut_v2(&sauber).unwrap().get("reparatur").is_none());
        assert!(sauber.legacy.iter().all(|e| e.kind != CUT_REPAIR_KIND));
    }

    #[test]
    fn ein_sichern_loescht_den_rohstand_nicht_und_verwerfen_ist_ausdruecklich() {
        let mut projekt = migrate(&datei_mit_abgelehnten_clips(), "probe-b-datei").unwrap();
        let rohstand = |p: &Project| bericht_b(&export_cut_v2(p).unwrap());
        let vorher = rohstand(&projekt);
        assert_eq!(vorher.len(), 4, "Fixture: vier abgelehnte Clips");

        // (a) Die Sicht kommt unverändert zurück — mit dem Bericht darin.
        let sicht = ueber_draht(&export_cut_v2(&projekt).unwrap());
        merge_cut_v2(&mut projekt, &sicht, "probe-sicht").unwrap();
        assert_eq!(rohstand(&projekt), vorher, "unverändert zurück");

        // (b) Ein Sender, der das Feld nicht kennt: Der Stand bleibt.
        let mut ohne = sicht.clone();
        ohne.as_object_mut().unwrap().remove("reparatur");
        merge_cut_v2(&mut projekt, &ohne, "probe-sicht").unwrap();
        assert_eq!(rohstand(&projekt), vorher, "ohne das Feld bleibt der Stand");

        // (c) ... und was er in `clips` schickt und die Sicht nicht annimmt, kommt dazu — einmal.
        let neu = json!({ "id": "neu-kaputt", "pfad": "", "spur": 0, "startTakt": 0.0,
                          "laengeTakte": 1.0 });
        ohne["clips"].as_array_mut().unwrap().push(neu.clone());
        merge_cut_v2(&mut projekt, &ohne, "probe-sicht").unwrap();
        merge_cut_v2(&mut projekt, &ohne, "probe-sicht").unwrap();
        let mit = rohstand(&projekt);
        assert_eq!(
            mit.len(),
            5,
            "der neue Clip steht einmal im Rohstand: {mit:?}"
        );
        assert_eq!(mit[4], ("ohne Pfad".to_string(), neu));

        // Das Protokoll der Sichten trägt den Bericht nicht noch einmal: In drei Einträgen mehr
        // wüchse der Rohstand mit jedem Sichern auf das Vierfache.
        assert!(
            projekt
                .legacy
                .iter()
                .filter(|e| e.kind == "schnitt-v2-merge")
                .all(|e| e.content.get("reparatur").is_none())
        );

        // (d) Eine leere Liste ist das ausdrückliche Verwerfen: Feld und Eintrag sind weg.
        let mut leer = sicht;
        leer["reparatur"] = json!([]);
        merge_cut_v2(&mut projekt, &leer, "probe-sicht").unwrap();
        assert!(export_cut_v2(&projekt).unwrap().get("reparatur").is_none());
        assert!(
            projekt.legacy.iter().all(|e| e.kind != CUT_REPAIR_KIND),
            "auch der Eintrag ist weg"
        );
    }

    /// Die Gründe sind die der Fläche: `clipAblehnung` in `ui/js/schnitt-modell.js` hält
    /// dieselbe Tafel. Ändert sich ein Satz, ändern sich beide.
    #[test]
    fn die_gruende_sind_die_der_flaeche() {
        let clip = |zusatz: Value| {
            let mut basis = json!({ "pfad": "a.wav" });
            basis
                .as_object_mut()
                .unwrap()
                .extend(zusatz.as_object().unwrap().clone());
            basis
        };
        let tafel = [
            (json!({}), Some("ohne Pfad")),
            (json!(42), Some("ohne Pfad")),
            (clip(json!({})), Some("keine positive Dauer")),
            (
                clip(json!({ "laengeTakte": 0 })),
                Some("keine positive Dauer"),
            ),
            (
                clip(json!({ "laengeTakte": -1.5 })),
                Some("keine positive Dauer"),
            ),
            (
                clip(json!({ "laengeTakte": 1 })),
                Some("Anfang fehlt oder ist negativ"),
            ),
            (
                clip(json!({ "laengeTakte": 1, "startTakt": -0.5 })),
                Some("Anfang fehlt oder ist negativ"),
            ),
            (
                clip(json!({ "laengeTakte": 1, "startTakt": 0 })),
                Some("ohne gültige Spur"),
            ),
            (
                clip(json!({ "laengeTakte": 1, "startTakt": 0, "spur": -1 })),
                Some("ohne gültige Spur"),
            ),
            (
                clip(json!({ "laengeTakte": 1, "startTakt": 0, "spur": 2 })),
                Some("Spur 3 gibt es nicht"),
            ),
            (
                clip(json!({ "laengeTakte": 1, "startTakt": 0, "spur": 1 })),
                None,
            ),
            // Werte von der falschen Art: Die Bedingung prüft den rohen JSON-Wert, bevor etwas umgewandelt
            // oder gerundet wird — `as_u64` und `as_f64` kennen keine Zeichenkette, kein `null` und keinen
            // Bruch. Dieselben sieben Zeilen stehen in der Tafel der Fläche (`lesen()` prüft vor
            // `clipSetzen`); ohne sie machte `Math.round("0")` einen Clip.
            (
                clip(json!({ "laengeTakte": 1, "startTakt": 0, "spur": 0.4 })),
                Some("ohne gültige Spur"),
            ),
            (
                clip(json!({ "laengeTakte": 1, "startTakt": 0, "spur": "0" })),
                Some("ohne gültige Spur"),
            ),
            (
                clip(json!({ "laengeTakte": 1, "startTakt": 0, "spur": null })),
                Some("ohne gültige Spur"),
            ),
            (
                clip(json!({ "laengeTakte": 1, "startTakt": "2", "spur": 0 })),
                Some("Anfang fehlt oder ist negativ"),
            ),
            (
                clip(json!({ "laengeTakte": 1, "startTakt": null, "spur": 0 })),
                Some("Anfang fehlt oder ist negativ"),
            ),
            (
                clip(json!({ "laengeTakte": 1, "startTakt": -4e-7, "spur": 0 })),
                Some("Anfang fehlt oder ist negativ"),
            ),
            (
                clip(json!({ "laengeTakte": "2", "startTakt": 0, "spur": 0 })),
                Some("keine positive Dauer"),
            ),
        ];
        for (wert, soll) in tafel {
            assert_eq!(cut_clip_rejection(&wert, 2).as_deref(), soll, "{wert}");
        }
    }

    /// Das Feld muss eine Liste sein: Still überlesen hieße, den Rohstand ohne Ansage zu
    /// löschen. `null` heisst „nicht gesendet“, und ein Eintrag ohne `roh` ist ein Clip, den
    /// jemand unmittelbar in die Liste gelegt hat — er wird eingewickelt, nicht verworfen.
    #[test]
    fn ein_bericht_der_keine_liste_ist_weist_das_sichern_ab() {
        let mut projekt = migrate(&datei_mit_abgelehnten_clips(), "probe-b-datei").unwrap();
        let vorher = projekt.clone();
        let sicht = ueber_draht(&export_cut_v2(&projekt).unwrap());

        let mut falsch = sicht.clone();
        falsch["reparatur"] = json!(5);
        let fehler = merge_cut_v2(&mut projekt, &falsch, "probe-sicht").expect_err("keine Liste");
        assert!(fehler.contains("keine Liste"), "{fehler}");
        assert_eq!(projekt, vorher, "eine Absage hinterlässt nichts");

        let mut leer = sicht.clone();
        leer["reparatur"] = Value::Null;
        merge_cut_v2(&mut projekt, &leer, "probe-sicht").unwrap();
        assert_eq!(
            bericht_b(&export_cut_v2(&projekt).unwrap()).len(),
            4,
            "null heisst: nicht gesendet"
        );

        let mut eingelegt = sicht;
        eingelegt["reparatur"] = json!([
            { "id": "x", "pfad": "", "spur": 0, "startTakt": 0.0, "laengeTakte": 1.0 }
        ]);
        merge_cut_v2(&mut projekt, &eingelegt, "probe-sicht").unwrap();
        let bericht = bericht_b(&export_cut_v2(&projekt).unwrap());
        assert_eq!(bericht.len(), 1, "die gesendete Liste ist die Wahrheit");
        assert_eq!(bericht[0].0, "ohne Pfad");
        assert_eq!(bericht[0].1["id"], "x");
    }

    /// Der Weg der Altformat-Datei: Schreibt die Fläche ihre Sicht in eine Datei, stehen die
    /// Clips, die sie nicht zeigt, im Bericht statt in `clips`. Wandert die Datei später ins
    /// Dokument, wird daraus derselbe Rohstand — auch wenn die Sicht unter `schnitt` einer
    /// Sitzungsdatei liegt.
    #[test]
    fn eine_datei_mit_bericht_geht_in_denselben_rohstand_ueber() {
        let mut datei = datei_mit_abgelehnten_clips();
        let alle = datei["clips"].as_array().unwrap().clone();
        let bericht = vec![
            json!({ "grund": "ohne Pfad", "roh": alle[1] }),
            json!({ "grund": "Spur 100 gibt es nicht", "roh": alle[5] }),
        ];
        datei["clips"] = json!([alle[0], alle[3], alle[6]]);
        datei["reparatur"] = Value::Array(bericht.clone());

        let projekt = migrate(&datei, "probe-b-datei").unwrap();
        assert_eq!(
            export_cut_v2(&projekt).unwrap()["reparatur"],
            Value::Array(bericht.clone())
        );

        let sitzung = json!({ "schnitt": datei, "decks": [] });
        let projekt = migrate(&sitzung, "sitzung").unwrap();
        assert_eq!(
            export_cut_v2(&projekt).unwrap()["reparatur"],
            Value::Array(bericht)
        );
    }

    /// Die Fläche rechnet in Takten mit einem Millionstel Auflösung; das Dokument hält `MusicalTime`
    /// (960 Ticks je Viertel, 2^32 Unterticks je Tick). Der Weg Sicht → Dokument → Sicht darf daran
    /// nichts ändern — bei keinem Tempo, denn das Tempo steht im Dokument und nicht in den Zeiten.
    /// Gemessen wird die größte Abweichung in Takten und in Frames (96 kHz bei Tempo 20 ist der
    /// ungünstigste Fall: ein Takt sind dort 1 152 000 Frames).
    #[test]
    fn die_zeit_uebersteht_den_weg_durch_das_dokument() {
        let mut zustand: u64 = 0x5ee0_0403;
        let mut zufall = move || {
            zustand = zustand
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            (zustand >> 33) as f64 / f64::from(1u32 << 31)
        };
        let sechs = |x: f64| (x * 1e6).round() / 1e6;
        let mut groesste_takte: f64 = 0.0;
        for tempo in [20.0, 120.0, 300.0] {
            // Nacheinander, ohne Überlappung: 200 Clips, Anfang und Länge frei auf sechs Stellen.
            let mut clips = Vec::new();
            let mut cursor = 0.0;
            for i in 0..200 {
                let start = sechs(cursor + zufall() * 2.0);
                let laenge = sechs(0.01 + zufall() * 8.0);
                cursor = start + laenge + 0.01;
                clips.push(json!({
                    "id": format!("z{i}"), "pfad": "z.wav", "spur": 0,
                    "startTakt": start, "laengeTakte": laenge
                }));
            }
            assert!(cursor < 4000.0, "die Fläche endet bei Takt 4096: {cursor}");
            let sicht =
                json!({ "v": 2, "tempo": tempo, "spuren": [{ "name": "A" }], "clips": clips });
            let projekt = migrate(&sicht, "zeit").expect("migrierbar");
            let aus = export_cut_v2(&projekt).expect("exportierbar");
            let zurueck = aus["clips"].as_array().expect("clips");
            assert_eq!(
                zurueck.len(),
                200,
                "kein Clip geht verloren (Tempo {tempo})"
            );
            for (vorher, nachher) in clips.iter().zip(zurueck) {
                for feld in ["startTakt", "laengeTakte"] {
                    let soll = vorher[feld].as_f64().unwrap();
                    let ist = nachher[feld].as_f64().unwrap();
                    groesste_takte = groesste_takte.max((ist - soll).abs());
                }
            }
        }
        // 1e-9 Takt sind bei 96 kHz und Tempo 20 (1 152 000 Frames je Takt) gut ein Tausendstel Frame.
        assert!(
            groesste_takte < 1e-9,
            "das Dokument ändert die Zeit um {groesste_takte} Takte (= {} Frames bei 96 kHz, Tempo 20)",
            groesste_takte * 1_152_000.0
        );
    }

    // Die Sicht sagt, was eingefroren ist, damit die Fläche es mitschicken kann.

    /// Ein Projekt, dessen Bass-Spur eingefroren ist: Das Original trägt seine `Freeze`-Bearbeitung,
    /// daneben liegt der Stem-Clip.
    fn eingefroren_b() -> (Project, ObjectId) {
        use crate::schnitt::{einfrieren, ist_eingefroren};
        let mut projekt = projekt_d();
        let spur = projekt.tracks[0].id.clone();
        einfrieren(
            &mut projekt,
            &spur,
            std::path::Path::new("stems/bass-spur1.wav"),
            4.0,
        )
        .expect("einfrieren");
        projekt.validate().expect("eingefroren ist gueltig");
        assert!(
            ist_eingefroren(&projekt, &spur),
            "Fixture: die Spur ist eingefroren"
        );
        (projekt, spur)
    }

    /// Die Sicht nennt die Originale einer eingefrorenen Spur nicht als Clips — und die Spur sagt,
    /// dass sie eingefroren ist.
    #[test]
    fn die_sicht_nennt_die_originale_einer_eingefrorenen_spur_nicht_als_clips() {
        let (projekt, _spur) = eingefroren_b();
        let original = clip_c(&projekt, "Bass").id.0.clone();
        let sicht = export_cut_v2(&projekt).unwrap();
        let clips = sicht["clips"].as_array().unwrap();
        let namen: Vec<&str> = clips.iter().filter_map(|c| c["name"].as_str()).collect();
        assert!(
            !namen.contains(&"Bass"),
            "das Original steht nicht in clips: {namen:?}"
        );
        assert!(
            clips.iter().any(|c| c["id"]
                .as_str()
                .is_some_and(|id| id.ends_with(":freeze:clip"))),
            "der Stem steht in clips: {namen:?}"
        );
        assert!(namen.contains(&"Lead +2"), "die anderen Clips bleiben");
        assert_eq!(
            sicht["eingefroren"],
            json!([{ "id": original, "spur": 0 }]),
            "die Originale stehen in der nicht schreibbaren Liste"
        );
        assert_eq!(sicht["spuren"][0]["eingefroren"], json!(true));
        assert!(
            sicht["spuren"][1].get("eingefroren").is_none(),
            "nur die eingefrorene Spur sagt es"
        );

        // Kontrolle: Ohne Einfrieren steht nichts davon da.
        let ohne = export_cut_v2(&projekt_d()).unwrap();
        assert!(ohne.get("eingefroren").is_none());
        assert!(
            ohne["spuren"]
                .as_array()
                .unwrap()
                .iter()
                .all(|spur| spur.get("eingefroren").is_none())
        );
    }

    /// Auftauen setzt die Sicht zurück.
    #[test]
    fn das_speichern_der_flaeche_laesst_originale_und_stem_einer_eingefrorenen_spur_stehen() {
        use crate::schnitt::{auftauen, ist_eingefroren};
        let (vorher, spur) = eingefroren_b();

        // Ohne Änderung: dasselbe Dokument (Nummer, Herkunftsprotokoll und der Rohspiegel der
        // Spurzeile zählen nicht — `erlaubt_b`).
        let sicht = ueber_draht(&export_cut_v2(&vorher).unwrap());
        assert_eq!(sicht["spuren"][0]["eingefroren"], json!(true), "Fixture");
        let mut nachher = vorher.clone();
        merge_cut_v2(&mut nachher, &sicht, "probe-b-datei").expect("uebernehmbar");
        let mut soll = vorher.clone();
        soll.edit_revision += 1;
        let mut matrix = Vec::new();
        unterschiede_b(
            "$",
            &serde_json::to_value(&soll).unwrap(),
            &serde_json::to_value(&nachher).unwrap(),
            &mut matrix,
        );
        matrix.retain(|zeile| !erlaubt_b(zeile));
        assert!(
            matrix.is_empty(),
            "ein Speichern ohne Änderung ändert nichts ({} Felder weichen ab):\n{}",
            matrix.len(),
            matrix.join("\n")
        );
        assert!(ist_eingefroren(&nachher, &spur));
        // Der Rohspiegel der Spurzeile hält den Zustand nicht — er gehört den Clips, und ein
        // stehengebliebenes „wahr“ überlebte das Auftauen.
        assert!(
            nachher
                .tracks
                .iter()
                .all(|track| !track.channel.legacy_parameters.contains_key("eingefroren")),
            "eingefroren steht nicht im Rohspiegel"
        );

        // Die Fläche ändert etwas anderes: Das Original bleibt, der Stem auch.
        let mut anders = export_cut_v2(&vorher).unwrap();
        anders["clips"]
            .as_array_mut()
            .unwrap()
            .iter_mut()
            .find(|c| c["name"] == "Lead +2")
            .unwrap()["name"] = json!("Lead zwei");
        let mut geaendert = vorher.clone();
        merge_cut_v2(&mut geaendert, &ueber_draht(&anders), "probe-b-datei").expect("uebernehmbar");
        assert_eq!(
            clip_c(&geaendert, "Bass"),
            clip_c(&vorher, "Bass"),
            "das Original ist unberührt"
        );
        assert_eq!(
            geaendert
                .clips
                .iter()
                .filter(|c| c.id.0.ends_with(":freeze:clip"))
                .count(),
            1,
            "der Stem steht einmal da"
        );
        assert_eq!(clip_c(&geaendert, "Lead zwei").name, "Lead zwei");

        // Auftauen: Die Sicht ist wieder die einer Spur ohne Einfrieren.
        let mut aufgetaut = geaendert.clone();
        auftauen(&mut aufgetaut, &spur).expect("auftauen");
        let danach = export_cut_v2(&aufgetaut).unwrap();
        assert!(danach.get("eingefroren").is_none());
        assert!(
            danach["spuren"]
                .as_array()
                .unwrap()
                .iter()
                .all(|s| s.get("eingefroren").is_none())
        );
        assert!(
            danach["clips"]
                .as_array()
                .unwrap()
                .iter()
                .any(|c| c["name"] == "Bass"),
            "das Original ist wieder ein Clip der Sicht"
        );
    }

    /// Die Kennung des Audioclips, der `ort` spielt.
    fn project_clip_id(project: &Project, ort: &str) -> ObjectId {
        project
            .clips
            .iter()
            .find(|clip| clip.name == ort)
            .map(|clip| clip.id.clone())
            .unwrap_or_else(|| panic!("Clip {ort} fehlt"))
    }
    #[test]
    fn warpanker_ueberstehen_sichern_und_altclient_ohne_verlust() {
        let raw = json!({"v":2,"tempo":120.0,"spuren":[{"name":"Warp"}],"clips":[{
            "id":"w","pfad":"warp.wav","spur":0,"startTakt":0.0,"laengeTakte":1.0,
            "quelleStartS":0.0,"warp":true,"warpMarker":[
                {"id":"start","quelleS":0.0,"takt":0.0},
                {"id":"hit","quelleS":1.0,"takt":0.525},
                {"id":"end","quelleS":2.0,"takt":1.0}]}]});
        let mut project = migrate(&raw, "rundlauf").unwrap();
        let before = project.clips[0].clone();
        let view = export_cut_v2(&project).unwrap();
        let context = view["clips"][0]["warpKontext"].clone();
        assert_eq!(context["punkte"][1]["takt"], json!(0.525));
        merge_cut_v2(&mut project, &ueber_draht(&view), "save").unwrap();
        assert_eq!(
            project.clips[0], before,
            "kein neuer Marker und kein verschobener Quellbereich beim Sichern"
        );
        let mut legacy = export_cut_v2(&project).unwrap();
        legacy["clips"][0]
            .as_object_mut()
            .unwrap()
            .remove("warpMarker");
        legacy["clips"][0]
            .as_object_mut()
            .unwrap()
            .remove("warpKontext");
        merge_cut_v2(&mut project, &legacy, "altclient").unwrap();
        assert_eq!(
            project.clips[0], before,
            "alte Clients löschen den unbekannten Kontext nicht"
        );
        let reloaded = decode(&serde_json::to_string(&project).unwrap(), "reload").unwrap();
        assert_eq!(reloaded, project);
        let mut removed = export_cut_v2(&project).unwrap();
        removed["clips"][0]["warpMarker"] = json!([]);
        removed["clips"][0]["warpKontext"] = Value::Null;
        merge_cut_v2(&mut project, &removed, "remove").unwrap();
        let ClipContent::Audio { warp, .. } = &project.clips[0].content else {
            panic!("Audio fehlt")
        };
        assert!(
            warp.markers.is_empty() && warp.context.is_none(),
            "ausdrückliches Entfernen kommt an"
        );
    }

    #[test]
    fn acht_teilclips_behalten_einen_kontext_und_echte_quellgrenzen() {
        use crate::schnitt_warp::{WarpAbbildung, WarpKontext, WarpPunkt};
        let context = WarpKontext {
            punkte: vec![
                WarpPunkt {
                    quelle_s: 0.0,
                    takt: 0.0,
                },
                WarpPunkt {
                    quelle_s: 1.0,
                    takt: 0.525,
                },
                WarpPunkt {
                    quelle_s: 2.0,
                    takt: 1.0,
                },
            ],

            phase_takt: Some(0.0),
        };
        let map = WarpAbbildung::neu(&context, 120.0, 1.0).unwrap();
        let clips: Vec<Value> = (0..8)
            .map(|i| {
                let bar = f64::from(i) / 8.0;
                let start = map.quellzeit(bar * 2.0);
                let end = map.quellzeit((bar + 0.125) * 2.0);
                let mut split_context = context.clone();
                split_context.phase_takt = Some(bar);
                json!({"id":format!("slice-{i}"),"pfad":"warp.wav","spur":0,
                "startTakt":bar,"laengeTakte":0.125,"quelleStartS":start,"warp":true,
                "warpKontext":split_context,"warpMarker":[
                    {"id":"first","quelleS":start,"takt":0.0},
                    {"id":"last","quelleS":end,"takt":0.125}]})
            })
            .collect();
        let raw = json!({"v":2,"tempo":120.0,"spuren":[{"name":"Warp"}],"clips":clips});
        let project = migrate(&raw, "split").unwrap();
        let mut ids = std::collections::HashSet::new();
        for (i, clip) in project.clips.iter().enumerate() {
            let ClipContent::Audio {
                source_start,
                source_duration,
                warp,
                ..
            } = &clip.content
            else {
                panic!("Audio fehlt")
            };
            assert_eq!(warp.context.as_ref().unwrap().punkte, context.punkte);
            assert_eq!(
                warp.context.as_ref().unwrap().phase_takt,
                Some(i as f64 / 8.0)
            );
            let expected_end = map.quellzeit((i as f64 + 1.0) * 0.25);
            assert!(
                (source_start.0 + source_duration.0 - expected_end).abs() < 1e-12,
                "Quelldauer folgt dem lokalen Mapper statt einem globalen Verhältnis"
            );
            for marker in &warp.markers {
                assert!(ids.insert(marker.id.clone()));
            }
            assert_eq!(
                crate::schnitt_warp::aus_kanonisch(
                    warp,
                    source_start.0,
                    source_duration.0,
                    clip.duration,
                    120.0
                )
                .unwrap()
                .unwrap()
                .parameter_digest(),
                map.parameter_digest()
            );
        }
    }

    #[test]
    fn ungueltige_marker_weisen_den_ganzen_speichervorgang_ab() {
        let mut project = projekt_d();
        let before = project.clone();
        let mut raw = export_cut_v2(&project).unwrap();
        raw["clips"][0]["warpMarker"] = json!([
            {"id":"a","quelleS":0.5,"takt":0.0},
            {"id":"b","quelleS":0.5,"takt":4.0}]);
        assert!(
            merge_cut_v2(&mut project, &raw, "bad")
                .unwrap_err()
                .contains("Warp")
        );
        assert_eq!(
            project, before,
            "kein halber Import bei falschen Warpankern"
        );
    }

    #[test]
    fn masterauftrag_und_tempos_ueberstehen_cut_rundlauf_und_altclient() {
        use crate::audio::masterauftrag::{MasterSchnappschuss, gespeicherter_auftrag};
        let mut p=migrate(&json!({"v":2,"tempo":120.0,"masterDb":-6.0,"spuren":[{"name":"Audio"}],"clips":[{"id":"a","pfad":"a.wav","spur":0,"startTakt":0.0,"laengeTakte":2.0}]}),"map").unwrap();
        p.tempo.0.push(TempoPoint {
            at: MusicalTime::ticks(3840),
            bpm: 123.0,
        });
        let a = MasterSchnappschuss::aus_projekt(
            &p,
            ObjectId("snapshot".into()),
            "Projektmaster -6 dB".into(),
            120.0,
        )
        .unwrap();
        a.in_projekt_speichern(&mut p).unwrap();
        let view = export_cut_v2(&p).unwrap();
        assert_eq!(view["renderMaster"]["name"], "Projektmaster -6 dB");
        let reimport = migrate(&view, "import").unwrap();
        assert_eq!(reimport.tempo, p.tempo);
        assert_eq!(gespeicherter_auftrag(&reimport).unwrap(), Some(a.clone()));
        let mut old = view.clone();
        old.as_object_mut().unwrap().remove("tempoKarte");
        old.as_object_mut().unwrap().remove("renderMaster");
        merge_cut_v2(&mut p, &old, "alt").unwrap();
        assert_eq!(
            p.tempo, reimport.tempo,
            "alter Client darf Mehrpunktkarte nicht abflachen"
        );
        assert_eq!(gespeicherter_auftrag(&p).unwrap(), Some(a));
        let original = p.clone();
        let mut kaputt = view.clone();
        kaputt["renderMaster"]["zustand"]["gainDb"] = json!(200);
        assert!(merge_cut_v2(&mut p, &kaputt, "kaputt").is_err());
        assert_eq!(p, original, "keine Teilmutation");
        let mut weg = export_cut_v2(&p).unwrap();
        weg["renderMaster"] = Value::Null;
        merge_cut_v2(&mut p, &weg, "weg").unwrap();
        assert!(gespeicherter_auftrag(&p).unwrap().is_none());
    }

    #[test]
    fn variable_uhr_uebersteht_save_reload_und_altclient_laengenbearbeitung() {
        let mut karte = TempoMap::constant(120.0);
        karte.0.push(TempoPoint {
            at: MusicalTime::ticks(7680),
            bpm: 240.0,
        });
        let raw = json!({"v":2,"tempo":120.0,"tempoKarte":karte,"spuren":[{"name":"Audio"}],"clips":[
            {"id":"a","pfad":"uhr.wav","spur":0,"startTakt":1.5,"laengeTakte":1.0,"quelleStartS":0.25,"warp":false}]});
        let mut p = migrate(&raw, "uhr-import").unwrap();
        let source_span = |p: &Project| match &p.clips[0].content {
            ClipContent::Audio {
                source_duration, ..
            } => source_duration.0,
            _ => panic!("Audio fehlt"),
        };
        assert_eq!(
            source_span(&p),
            1.5,
            "0,5 Takte vor und nach Wechsel dauern 1,5 Sekunden"
        );
        let original = p.clone();
        let view = export_cut_v2(&p).unwrap();
        merge_cut_v2(&mut p, &ueber_draht(&view), "uhr-save").unwrap();
        assert_eq!(p.clips, original.clips);
        assert_eq!(p.tempo, original.tempo);
        let reloaded = decode(&serde_json::to_string(&p).unwrap(), "uhr-reload").unwrap();
        assert_eq!(reloaded, p);
        let mut old = view;
        old.as_object_mut().unwrap().remove("tempoKarte");
        old["clips"][0]["laengeTakte"] = json!(1.5);
        merge_cut_v2(&mut p, &old, "uhr-altclient-trim").unwrap();
        assert_eq!(p.tempo, original.tempo);
        assert_eq!(
            source_span(&p),
            2.0,
            "Altclient benutzt weiter die volle Uhr"
        );
        assert_ne!(
            source_span(&p),
            3.0,
            "Kontrolle: erstes BPM allein ist falsch"
        );
    }

    #[test]
    fn inaktiver_warp_bleibt_absicht_ohne_den_quellspan_zu_dehnen() {
        let raw = json!({"v":2,"tempo":120.0,"spuren":[{"name":"Audio"}],"clips":[
            {"id":"a","pfad":"uhr.wav","spur":0,"startTakt":0.0,"laengeTakte":1.0,"quelleStartS":0.0,"warp":true,"warpMarker":[
             {"id":"a0","quelleS":0.0,"takt":0.0},{"id":"a1","quelleS":2.0,"takt":1.0}]}]});
        let mut p = migrate(&raw, "inaktiv").unwrap();
        let ClipContent::Audio { warp, .. } = &mut p.clips[0].content else {
            panic!("Audio fehlt")
        };
        warp.enabled = false;
        warp.ratio = 1.05;
        let intent = warp.context.clone();
        let mut view = export_cut_v2(&p).unwrap();
        view["clips"][0]["laengeTakte"] = json!(0.75);
        view["clips"][0]["warpMarker"][1]["takt"] = json!(0.75);
        view["clips"][0]["warpMarker"][1]["quelleS"] = json!(1.5);
        merge_cut_v2(&mut p, &view, "inaktiv-trim").unwrap();
        let ClipContent::Audio {
            warp,
            source_duration,
            ..
        } = &p.clips[0].content
        else {
            panic!("Audio fehlt")
        };
        assert!(!warp.enabled);
        assert_eq!(warp.ratio, 1.05);
        assert_eq!(warp.context, intent);
        assert_eq!(source_duration.0, 1.5);
        // Andere Tempoabsicht darf einen ausgeschalteten Kontext weiterhin speichern.
        let mut view = export_cut_v2(&p).unwrap();
        view["tempo"] = json!(240.0);
        view["tempoKarte"] = json!(TempoMap::constant(240.0));
        merge_cut_v2(&mut p, &view, "inaktiv-tempo").unwrap();
        let ClipContent::Audio {
            warp,
            source_duration,
            ..
        } = &p.clips[0].content
        else {
            panic!("Audio fehlt")
        };
        assert!(!warp.enabled);
        assert_eq!(warp.context, intent);
        assert_eq!(source_duration.0, 0.75);
        let loaded = decode(&serde_json::to_string(&p).unwrap(), "inaktiv-reload").unwrap();
        assert_eq!(loaded, p);
    }
    #[test]
    fn native_warpteilung_mit_tempowechsel_bleibt_sicherbar() {
        let fixture: Value =
            serde_json::from_str(include_str!("fixtures/native-warp-teilung.json")).unwrap();
        let original: Project = serde_json::from_value(fixture["project"].clone()).unwrap();
        let cut = &fixture["cut"];
        let uhr =
            crate::projekt::schnittuhr::SchnittUhr::neu(120.0, Some(&original.tempo)).unwrap();
        for (i, raw) in array(cut, "clips").iter().enumerate() {
            let source_start = number(raw, "quelleStartS", 0.0);
            let (warp, duration) = cut_local_warp(
                &original,
                raw,
                &cut_clip_id(&original, raw, i),
                source_start,
                number(raw, "laengeTakte", 0.0),
                &uhr,
                Warp {
                    enabled: true,
                    ratio: 1.0,
                    ..Warp::default()
                },
            )
            .unwrap();
            let end = source_start + duration.0;
            for marker in &warp.markers {
                if marker.source.0 < source_start || marker.source.0 > end {
                    eprintln!(
                        "Native Warpgrenze Clip{i}: start={source_start:.17} dauer={:.17} ende={end:.17} marker={:.17}; bits start={:x} ende={:x} marker={:x}",
                        duration.0,
                        marker.source.0,
                        source_start.to_bits(),
                        end.to_bits(),
                        marker.source.0.to_bits()
                    );
                }
            }
        }
        let mut merged = original.clone();
        let result = merge_cut_v2(&mut merged, cut, "native-warp-teilung");
        assert!(
            result.is_ok(),
            "Echte native Schreiblast muss übernommen werden: {result:?}"
        );
        assert_eq!(merged.clips.len(), 2);
        assert_eq!(merged.tempo, original.tempo);
        for (i, clip) in merged.clips.iter().enumerate() {
            let ClipContent::Audio { warp, .. } = &clip.content else {
                panic!("Audioclip fehlt")
            };
            let context = warp.context.as_ref().unwrap();
            let expected_context: crate::schnitt_warp::WarpKontext =
                serde_json::from_value(cut["clips"][i]["warpKontext"].clone()).unwrap();
            assert_eq!(context, &expected_context);
            assert_eq!(context.phase_takt, Some(if i == 0 { 0.0 } else { 0.25 }));
        }
        let mut corrupted = cut.clone();
        corrupted["clips"][0]["warpMarker"][1]["quelleS"] = json!(1.3);
        assert!(merge_cut_v2(&mut original.clone(), &corrupted, "kaputte-quellgrenze").is_err());
        corrupted = cut.clone();
        corrupted["clips"][0]["warpMarker"][1]["takt"] = json!(0.0);
        assert!(merge_cut_v2(&mut original.clone(), &corrupted, "invertierte-marke").is_err());
    }
}
