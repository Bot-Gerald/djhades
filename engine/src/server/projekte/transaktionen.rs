//! Fachliche Aufträge auf einer privaten Kopie; erst der vollständige Plan
//! erreicht den vorhandenen CAS-Schreiber und genau eine Historiengrenze.

use super::*;
use crate::projekt::{
    ChannelSettings, Instrument, MusicalTime, Route, RoutePort, Track, TrackContent,
};
use serde::Deserialize;
use serde_json::{Value, json};
use std::collections::HashSet;

const OPERATIONS_MAX: usize = 64;
const CREATED_NOTES_MAX: usize = 100_000;

#[cfg(test)]
#[path = "transaktionen_tests.rs"]
mod tests;
#[path = "transaktionen_varianten.rs"]
mod variants;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
struct Request {
    #[serde(rename = "tat")]
    action: String,
    #[serde(rename = "titel")]
    title: String,
    #[serde(default)]
    #[serde(rename = "trocken")]
    dry: bool,
    #[serde(rename = "operationen")]
    operations: Vec<Operation>,
}

#[derive(Deserialize)]
#[serde(
    tag = "aktion",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
enum Operation {
    #[serde(rename = "klangAbzweigen")]
    BranchSound {
        #[serde(rename = "muster")]
        pattern_id: ObjectId,
    },
    /// Klang je Muster: eigener Klang an, aus oder von einem anderen Muster, für alle Geräte
    /// oder eines — dieselbe Rechnung wie die Tat `musterKlang`.
    #[serde(rename = "musterKlang")]
    PatternSound {
        #[serde(rename = "muster")]
        pattern_id: ObjectId,
        #[serde(default)]
        an: bool,
        #[serde(default)]
        aus: bool,
        #[serde(default)]
        von: Option<ObjectId>,
        #[serde(default)]
        geraet: Option<String>,
    },
    #[serde(rename = "musterKopieren")]
    CopyPattern {
        #[serde(rename = "quelle")]
        source_id: ObjectId,
        #[serde(rename = "ziel")]
        target_id: ObjectId,
        #[serde(rename = "modus")]
        mode: String,
    },
    #[serde(rename = "bewerten")]
    Rate {
        #[serde(rename = "muster")]
        pattern_id: Option<ObjectId>,
        #[serde(rename = "bewertung")]
        rating: u8,
        #[serde(rename = "art")]
        kind: Option<String>,
    },
    #[serde(rename = "spurAnlegen")]
    CreateTrack {
        #[serde(rename = "besitzer")]
        owner: ObjectId,
        id: ObjectId,
        name: String,
        instrument: Instrument,
    },
    #[serde(rename = "spurKopieren")]
    CopyTrack {
        #[serde(rename = "spur")]
        track_id: ObjectId,
        id: ObjectId,
        name: String,
    },
    #[serde(rename = "notenVerschieben")]
    MoveNotes {
        #[serde(rename = "muster")]
        pattern_id: ObjectId,
        #[serde(rename = "spur")]
        track_id: Option<ObjectId>,
        #[serde(rename = "vonTick")]
        from_tick: i64,
        #[serde(rename = "bisTick")]
        to_tick: i64,
        #[serde(rename = "versatzTicks")]
        offset_ticks: i64,
        #[serde(default)]
        #[serde(rename = "halbtoene")]
        semitones: i16,
    },
    #[serde(rename = "bereichDuplizieren")]
    DuplicateRange {
        #[serde(rename = "muster")]
        pattern_id: ObjectId,
        #[serde(rename = "spur")]
        track_id: Option<ObjectId>,
        #[serde(rename = "vonTick")]
        from_tick: i64,
        #[serde(rename = "bisTick")]
        to_tick: i64,
        #[serde(rename = "zielTick")]
        target_tick: i64,
    },
    #[serde(rename = "klangAendern")]
    ChangeInstrument {
        #[serde(rename = "spur")]
        track_id: ObjectId,
        instrument: Instrument,
    },
    #[serde(rename = "varianteErstellen")]
    CreateVariant {
        #[serde(rename = "muster")]
        pattern_id: ObjectId,
        name: String,
    },
}

#[derive(Debug)]
struct Plan {
    project: Project,
    diff: Vec<Value>,
    title: String,
    dry: bool,
}

fn name_valid(name: &str) -> Result<(), String> {
    if name.trim().is_empty() || name.len() > 200 || name.chars().any(char::is_control) {
        return Err("Name/Titel braucht 1 bis 200 Byte ohne Steuerzeichen".into());
    }
    Ok(())
}

fn collect_ids(value: &Value, ids: &mut HashSet<String>) {
    match value {
        Value::Object(map) => {
            if let Some(id) = map.get("id").and_then(Value::as_str) {
                ids.insert(id.into());
            }
            for child in map.values() {
                collect_ids(child, ids);
            }
        }
        Value::Array(array) => {
            for child in array {
                collect_ids(child, ids);
            }
        }
        _ => {}
    }
}

/// Alle Kennungen des Dokuments. Der JSON-Baum entsteht nur für den Teil ohne Noten: Eine Note trägt genau eine Kennung,
/// und die steht im Modell.
fn project_ids(project: &Project, ids: &mut HashSet<String>) -> Result<(), String> {
    let mut gerippe = project.clone();
    for pattern in &mut gerippe.patterns {
        for note in &pattern.notes {
            ids.insert(note.id.0.clone());
        }
        pattern.notes = crate::projekt::Noten::default();
    }
    collect_ids(
        &serde_json::to_value(&gerippe).map_err(|e| e.to_string())?,
        ids,
    );
    Ok(())
}

struct Ids {
    taken: HashSet<String>,
    counter: u64,
    revision: u64,
}

impl Ids {
    fn new(project: &Project) -> Result<Self, String> {
        let mut taken = HashSet::new();
        project_ids(project, &mut taken)?;
        Ok(Self {
            taken,
            counter: 0,
            revision: project.edit_revision,
        })
    }

    fn reserve(&mut self, id: &ObjectId) -> Result<(), String> {
        if !id.valid() || !self.taken.insert(id.0.clone()) {
            return Err(format!(
                "Kennung {} ist ungueltig oder bereits belegt",
                id.0
            ));
        }
        Ok(())
    }

    fn next(&mut self) -> ObjectId {
        loop {
            self.counter += 1;
            let id = format!("transaktion:{}:{}", self.revision, self.counter);
            if self.taken.insert(id.clone()) {
                return ObjectId(id);
            }
        }
    }
}

fn add_track(
    project: &mut Project,
    owner: &ObjectId,
    track: Track,
    in_root: bool,
) -> Result<(), String> {
    if let Some(global) = project.global_sequencer.as_mut().filter(|g| &g.id == owner) {
        global.track_ids.push(track.id.clone());
    } else if let Some(deck) = project.decks.iter_mut().find(|d| &d.id == owner) {
        if deck.sequencer.is_none() {
            return Err("Der Besitzer hat keinen Sequenzer".into());
        }
        deck.track_ids.push(track.id.clone());
    } else {
        return Err("Der Sequenzerbesitzer fehlt".into());
    }
    if in_root {
        project
            .arrangements
            .iter_mut()
            .find(|a| a.id == project.root_arrangement_id)
            .ok_or("Hauptarrangement fehlt")?
            .track_ids
            .push(track.id.clone());
    }
    project.tracks.push(track);
    Ok(())
}

fn track_target(project: &Project, owner: &ObjectId) -> RoutePort {
    if project.decks.iter().any(|d| &d.id == owner) {
        RoutePort::Deck(owner.clone())
    } else {
        RoutePort::GlobalSequencer(owner.clone())
    }
}

fn owner_of(project: &Project, track: &ObjectId) -> Result<ObjectId, String> {
    project
        .global_sequencer
        .as_ref()
        .filter(|g| g.track_ids.contains(track))
        .map(|g| g.id.clone())
        .or_else(|| {
            project
                .decks
                .iter()
                .find(|d| d.track_ids.contains(track))
                .map(|d| d.id.clone())
        })
        .ok_or_else(|| "Die Spur gehoert zu keinem Sequenzer".into())
}

fn shifted(time: MusicalTime, delta: i64) -> Result<MusicalTime, String> {
    let tick = time
        .tick
        .checked_add(delta)
        .ok_or("Tickversatz laeuft ueber")?;
    let result = MusicalTime {
        tick,
        sub_tick: time.sub_tick,
    };
    if !result.valid() || result < MusicalTime::ZERO {
        return Err("Der Tickversatz verlaesst die gueltige Zeitachse".into());
    }
    Ok(result)
}

/// Der Ursprungseinsatz einer verschobenen Note wandert um denselben Versatz mit:
/// Die Quantisierung rechnet von ihm aus (`projekt/timing.rs`), und ein
/// zurückgelassener Ursprung zöge die Note beim nächsten Quantisieren an ihre alte
/// Stelle zurück. Fiele er vor den Anfang der Zeitachse, liegt er am Anfang — die
/// Note selbst steht gültig, und ein Ursprung vor Takt 1 ist nicht spielbar; eine
/// Absage wiese einen gültigen Griff wegen eines Hilfswerts ab.
fn shifted_origin(time: MusicalTime, delta: i64) -> Result<MusicalTime, String> {
    let tick = time
        .tick
        .checked_add(delta)
        .ok_or("Ursprungseinsatz laeuft ueber")?;
    if tick < 0 {
        return Ok(MusicalTime::ZERO);
    }
    shifted(time, delta)
}

fn range_valid(from: i64, to: i64) -> Result<(), String> {
    if from < 0 || to <= from || !MusicalTime::ticks(to).valid() {
        return Err("Der Bereich braucht 0 <= vonTick < bisTick".into());
    }
    Ok(())
}

fn apply_operation(
    project: &mut Project,
    operation: Operation,
    ids: &mut Ids,
    created: &mut usize,
) -> Result<Value, String> {
    match operation {
        Operation::BranchSound { pattern_id } => variants::branch_sound(project, &pattern_id, ids),
        Operation::PatternSound {
            pattern_id,
            an,
            aus,
            von,
            geraet,
        } => {
            let mut wunsch = json!({"tat":"musterKlang", "muster":pattern_id});
            if an {
                wunsch["an"] = json!(true);
            }
            if aus {
                wunsch["aus"] = json!(true);
            }
            if let Some(von) = von {
                wunsch["von"] = json!(von);
            }
            if let Some(geraet) = geraet {
                wunsch["geraet"] = json!(geraet);
            }
            let ergebnis = crate::projekt::geraete::musterklang::tat_musterklang(project, &wunsch)
                .map_err(|a| a.satz().to_string())?;
            let mut antwort = json!({"aktion":"musterKlang", "muster":pattern_id, "satz":ergebnis.satz,
                "geltung":"klangJeMuster"});
            for (feld, wert) in ergebnis.felder {
                antwort[feld.as_str()] = wert;
            }
            Ok(antwort)
        }
        Operation::CopyPattern {
            source_id,
            target_id,
            mode,
        } => variants::copy_pattern(project, &source_id, &target_id, &mode, ids, created),
        Operation::Rate {
            pattern_id,
            rating,
            kind,
        } => variants::rate(project, pattern_id, rating, kind),
        Operation::CreateTrack {
            owner,
            id,
            name,
            instrument,
        } => {
            name_valid(&name)?;
            ids.reserve(&id)?;
            let deck_id = project
                .decks
                .iter()
                .find(|d| d.id == owner)
                .map(|d| d.id.clone());
            let track = Track {
                id: id.clone(),
                name: name.clone(),
                enabled: true,
                deck_id,
                color: 0,
                height: 80.0,
                content: TrackContent::Instrument { instrument },
                channel: ChannelSettings::default(),
            };
            let route = Route {
                id: ids.next(),
                from: RoutePort::Track(id.clone()),
                to: track_target(project, &owner),
                gain_db: 0.0,
                enabled: true,
                pre_fader: false,
            };
            add_track(project, &owner, track, true)?;
            project.routes.push(route);
            Ok(
                json!({"aktion":"spurAnlegen", "spur":id, "nachher":name, "satz":"Instrumentenspur angelegt"}),
            )
        }
        Operation::CopyTrack { track_id, id, name } => {
            name_valid(&name)?;
            ids.reserve(&id)?;
            let owner = owner_of(project, &track_id)?;
            let mut track = project
                .tracks
                .iter()
                .find(|t| t.id == track_id)
                .cloned()
                .ok_or("Spur fehlt")?;
            if !matches!(track.content, TrackContent::Instrument { .. }) {
                return Err("spurKopieren braucht eine Instrumentenspur".into());
            }
            let source_port = RoutePort::Track(track_id.clone());
            let target = track_target(project, &owner);
            let routes: Vec<_> = project
                .routes
                .iter()
                .filter(|r| r.from == source_port || r.to == source_port)
                .cloned()
                .collect();
            // Die normale Root-Zuordnung und Route zum Besitzer gehoeren zur
            // Stimme. Weitere Graphverknuepfungen werden nicht still weggelassen.
            if !track.channel.effects.is_empty()
                || project.automation.iter().any(|a| a.target_id == track_id)
                || project.clips.iter().any(|c| c.track_id == track_id)
                || project
                    .arrangements
                    .iter()
                    .any(|a| a.id != project.root_arrangement_id && a.track_ids.contains(&track_id))
                || routes
                    .iter()
                    .any(|r| r.from != source_port || r.to != target)
            {
                return Err("Spur hat Clips, zusaetzliche Arrangementverwendungen/Routen, Effekte oder Automation; diese Kopierart waere unvollstaendig".into());
            }
            track.id = id.clone();
            track.name = name;
            let mut count = 0;
            for pattern in project
                .patterns
                .iter_mut()
                .filter(|p| p.owner_id.as_ref() == Some(&owner))
            {
                let copies: Vec<_> = pattern
                    .notes
                    .iter()
                    .filter(|n| n.track_id == track_id)
                    .cloned()
                    .collect();
                *created += copies.len();
                if *created > CREATED_NOTES_MAX {
                    return Err("Auftrag erzeugt mehr als 100000 Noten".into());
                }
                for mut note in copies {
                    note.id = ids.next();
                    note.track_id = id.clone();
                    pattern.notes.push(note);
                    count += 1;
                }
            }
            let in_root = project
                .arrangements
                .iter()
                .any(|a| a.id == project.root_arrangement_id && a.track_ids.contains(&track_id));
            add_track(project, &owner, track, in_root)?;
            for mut route in routes {
                route.id = ids.next();
                route.from = RoutePort::Track(id.clone());
                project.routes.push(route);
            }
            Ok(
                json!({"aktion":"spurKopieren", "quelle":track_id, "spur":id, "noten":count, "satz":"Instrument, Kanal und Noten aller eigenen Muster kopiert"}),
            )
        }
        Operation::MoveNotes {
            pattern_id,
            track_id,
            from_tick,
            to_tick,
            offset_ticks,
            semitones,
        } => {
            range_valid(from_tick, to_tick)?;
            if !(-127..=127).contains(&semitones) {
                return Err("halbtoene braucht -127 bis 127".into());
            }
            let pattern = project
                .patterns
                .iter_mut()
                .find(|p| p.id == pattern_id)
                .ok_or("Muster fehlt")?;
            let mut count = 0;
            for note in pattern.notes.iter_mut().filter(|n| {
                track_id.as_ref().is_none_or(|s| s == &n.track_id)
                    && n.start.tick >= from_tick
                    && n.start.tick < to_tick
            }) {
                note.start = shifted(note.start, offset_ticks)?;
                note.original_start = note
                    .original_start
                    .map(|t| shifted_origin(t, offset_ticks))
                    .transpose()?;
                let pitch = i16::from(note.pitch) + semitones;
                if !(0..=127).contains(&pitch) {
                    return Err("Transposition verlaesst MIDI 0 bis 127".into());
                }
                note.pitch = pitch as u8;
                count += 1;
            }
            if count == 0 {
                return Err("Der Notenbereich ist leer".into());
            }
            Ok(
                json!({"aktion":"notenVerschieben", "muster":pattern_id, "spur":track_id, "noten":count, "versatzTicks":offset_ticks, "halbtoene":semitones, "satz":"Noteneinsaetze verschoben; Dauern, Unterticks und andere Stimmen erhalten"}),
            )
        }
        Operation::DuplicateRange {
            pattern_id,
            track_id,
            from_tick,
            to_tick,
            target_tick,
        } => {
            range_valid(from_tick, to_tick)?;
            if target_tick < 0 {
                return Err("zielTick braucht eine nichtnegative Position".into());
            }
            let delta = target_tick
                .checked_sub(from_tick)
                .ok_or("Tickversatz laeuft ueber")?;
            let pattern = project
                .patterns
                .iter_mut()
                .find(|p| p.id == pattern_id)
                .ok_or("Muster fehlt")?;
            let copies: Vec<_> = pattern
                .notes
                .iter()
                .filter(|n| {
                    track_id.as_ref().is_none_or(|s| s == &n.track_id)
                        && n.start.tick >= from_tick
                        && n.start.tick < to_tick
                })
                .cloned()
                .collect();
            let count = copies.len();
            if count == 0 {
                return Err("Der Notenbereich ist leer".into());
            }
            *created += count;
            if *created > CREATED_NOTES_MAX {
                return Err("Auftrag erzeugt mehr als 100000 Noten".into());
            }
            for mut note in copies {
                note.id = ids.next();
                note.start = shifted(note.start, delta)?;
                note.original_start = note
                    .original_start
                    .map(|t| shifted_origin(t, delta))
                    .transpose()?;
                pattern.notes.push(note);
            }
            Ok(
                json!({"aktion":"bereichDuplizieren", "muster":pattern_id, "spur":track_id, "noten":count, "zielTick":target_tick, "geltung":"noten", "satz":"Noteneinsaetze im halboffenen Bereich kopiert; Klang, Groove und Automation bleiben gemeinsam"}),
            )
        }
        Operation::ChangeInstrument {
            track_id,
            instrument,
        } => {
            let track = project
                .tracks
                .iter_mut()
                .find(|t| t.id == track_id)
                .ok_or("Spur fehlt")?;
            let TrackContent::Instrument {
                instrument: current,
            } = &mut track.content
            else {
                return Err("Spur hat kein Instrument".into());
            };
            let before = current.clone();
            *current = instrument.clone();
            Ok(
                json!({"aktion":"klangAendern", "spur":track_id, "vorher":before, "nachher":instrument, "satz":"Gespeichertes Instrument ersetzt; betrifft alle Verwendungen dieser Spur"}),
            )
        }
        Operation::CreateVariant { pattern_id, name } => {
            name_valid(&name)?;
            let pattern = project
                .patterns
                .iter()
                .find(|p| p.id == pattern_id)
                .ok_or("Muster fehlt")?;
            *created += pattern.notes.len();
            if *created > CREATED_NOTES_MAX {
                return Err("Auftrag erzeugt mehr als 100000 Noten".into());
            }
            let id =
                bearbeitung::muster_kopieren(project, &pattern_id).map_err(|e| e.to_string())?;
            project
                .patterns
                .iter_mut()
                .find(|p| p.id == id)
                .ok_or("Variantenmuster fehlt")?
                .name = name;
            // Der bestehende Graphkopierer reserviert ebenfalls global. Seine IDs
            // muessen auch fuer nachfolgende Operationen dieses Auftrags belegt sein.
            project_ids(project, &mut ids.taken)?;
            Ok(
                json!({"aktion":"varianteErstellen", "quelle":pattern_id, "muster":id, "geltung":"musterMitAutomation", "satz":"Muster, Noten, Groove und Automation unabhaengig kopiert; Instrumentenspuren bleiben gemeinsam"}),
            )
        }
    }
}

fn plan(before: &Project, request: Request) -> Result<Plan, (usize, String)> {
    if request.action != "projektTransaktion"
        || request.operations.is_empty()
        || request.operations.len() > OPERATIONS_MAX
    {
        return Err((0, "projektTransaktion braucht 1 bis 64 Operationen".into()));
    }
    name_valid(&request.title).map_err(|e| (0, e))?;
    let mut project = before.clone();
    let mut ids = Ids::new(before).map_err(|e| (0, e))?;
    let mut diff = Vec::new();
    let mut created = 0;
    for (index, operation) in request.operations.into_iter().enumerate() {
        let change = apply_operation(&mut project, operation, &mut ids, &mut created)
            .map_err(|e| (index + 1, e))?;
        project.validate().map_err(|e| (index + 1, e))?;
        // Eingefrorene Muster, ihr Patch und das Tempo bleiben — die Teilabsage nennt die
        // Operation, die sie angefasst hätte.
        crate::projekt::seq_freeze::schreiben_erlaubt(before, &project)
            .map_err(|e| (index + 1, e))?;
        diff.push(change);
    }
    erhoehe_geaenderten_klangstand(before, &mut project);
    if before.edit_revision == u64::MAX
        && !nur_metadaten_geaendert(before, &project)
        && &project != before
    {
        return Err((0, "Editrevision ist ausgeschoepft".into()));
    }
    Ok(Plan {
        project,
        diff,
        title: request.title,
        dry: request.dry,
    })
}

fn failure(
    status: StatusCode,
    step: usize,
    reason: impl Into<String>,
    revision: Option<&str>,
) -> Response {
    (
        status,
        json(
            json!({"status":"abgelehnt", "geschrieben":false, "fehlendeOperation":step,
        "grund":reason.into(), "revision":revision})
            .to_string(),
        ),
    )
        .into_response()
}

pub(super) fn respond(
    ordner: &Path,
    name: &str,
    value: &Value,
    expected: &str,
    session: Option<u32>,
) -> Response {
    let request: Request = match serde_json::from_value(value.clone()) {
        Ok(request) => request,
        Err(e) => return failure(StatusCode::BAD_REQUEST, 0, e.to_string(), None),
    };
    let current = match lies_kanonisch_in(ordner, name) {
        Ok(Some(current)) => current,
        Ok(None) => return nichts(),
        Err(reason) => {
            let status = platten_status(&reason, StatusCode::UNPROCESSABLE_ENTITY);
            return failure(status, 0, reason, None);
        }
    };
    if current.revision != expected {
        return failure(
            StatusCode::CONFLICT,
            0,
            "Projektstand geaendert; neu lesen und neu planen",
            Some(&current.revision),
        );
    }
    // Der Favoritenautomat schreibt sonst bereits beim CAS in eine neue Datei.
    // Dieser Auftrag verspricht ein Ziel und ein Undo; deshalb expliziter Konflikt.
    if let Some(protection) = current.projekt.extensions.get("favoriteProtection")
        && (protection.get("project").and_then(Value::as_bool) == Some(true)
            || protection
                .get("patternIds")
                .and_then(Value::as_array)
                .is_some_and(|a| !a.is_empty()))
    {
        return failure(
            StatusCode::CONFLICT,
            0,
            "Favorit geschuetzt; zuerst eine ausdrueckliche Projektkopie erstellen",
            Some(expected),
        );
    }
    let planned = match plan(&current.projekt, request) {
        Ok(plan) => plan,
        Err((step, reason)) => {
            return failure(
                StatusCode::UNPROCESSABLE_ENTITY,
                step,
                reason,
                Some(expected),
            );
        }
    };
    let changed = match bearbeitung::vorab(
        name,
        session,
        &current.projekt,
        &planned.project,
        Some(&planned.title),
    ) {
        bearbeitung::Vorab::Gemerkt { .. } => true,
        bearbeitung::Vorab::Nichts => false,
        bearbeitung::Vorab::Unbekannt { grund, .. } => {
            return failure(StatusCode::UNPROCESSABLE_ENTITY, 0, grund, Some(expected));
        }
        bearbeitung::Vorab::ZuGross { .. } => {
            return failure(
                StatusCode::UNPROCESSABLE_ENTITY,
                0,
                format!(
                    "Der Rückgängig-Schritt dieses Auftrags wäre größer als der Verlauf ({} MiB): Er ändert zu viele Noten oder Objekte auf einmal. In kleineren Aufträgen ändern; nichts wurde geschrieben",
                    bearbeitung::VERLAUF_BUDGET_BYTES / (1024 * 1024)
                ),
                Some(expected),
            );
        }
    };
    let mut result = json!({"projekt":name, "revision":expected, "trocken":planned.dry,
        "diff":planned.diff, "schritt":planned.title, "geaendert":changed,
        "angewendet":false, "liveHinweis":"Nur gespeichertes Projekt; Liveanwendung separat beauftragen"});
    if planned.dry || !changed {
        result["status"] = json!(if planned.dry {
            "geplant"
        } else {
            "unveraendert"
        });
        result["undoSchritte"] = json!(usize::from(changed));
        return json_mit_revision(result.to_string(), expected);
    }
    match schreibe_kanonisch_geprueft_in(ordner, name, &planned.project, Some(expected)) {
        Ok(revision) => {
            let history = merke_bearbeitung_mit_titel(
                name,
                session,
                Some(&current.projekt),
                Some(&planned.project),
                &revision,
                Some(&planned.title),
            );
            melde_geschrieben(name, "kanonisch", &revision, session);
            result["revision"] = json!(revision);
            result["editRevision"] = json!(planned.project.edit_revision);
            result["status"] = json!("gespeichert");
            result["bearbeitung"] = json!(history);
            result["undoSchritte"] = json!(1);
            mit_edit_revision(
                json_mit_revision(result.to_string(), &revision),
                planned.project.edit_revision,
            )
        }
        Err(SchreibFehler::Konflikt { revision, .. }) => failure(
            StatusCode::CONFLICT,
            0,
            "Projektstand beim Schreiben geaendert",
            revision.as_deref(),
        ),
        // Nach der Schutzpruefung plus CAS nicht erreichbar. Falls ein neuer
        // Schreibweg spaeter doch umleitet, das bereits gespeicherte Ziel
        // quittieren statt faelschlich "geschrieben: false" zu behaupten.
        Err(SchreibFehler::Variante(write)) => favoriten::response(*write, session),
        Err(SchreibFehler::NameVerboten) => nichts(),
        Err(SchreibFehler::Platte(reason)) => {
            let status = platten_status(&reason, StatusCode::INTERNAL_SERVER_ERROR);
            failure(status, 0, reason, Some(expected))
        }
    }
}
