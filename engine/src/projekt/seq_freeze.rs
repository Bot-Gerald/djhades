//! Reiner Steuerpfad. Quelle, Referenz und Rückweg liegen zusammen im Projekt.
//!
//! Geprüft wird beim Schreiben, nicht beim Laden.

use super::seqmix::{SeqMix, SeqMixSpur};
use super::*;

const OPERATION: &str = "seqFreeze";
const RECORD: &str = "editSource";
/// Fehlt der Schlüssel, hat das Einfrieren keinen angefasst.
const ZUG_VORHER: &str = "mixBefore";

/// Die Absage eines Schreibens, das bewachte Teile anfasst.
const BEWACHT: &str = "Eingefrorenes Muster, Patch oder Tempo geändert: zuerst auftauen";

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct FreezeRecord {
    project: ObjectId,
    revision: String,
    pattern: Pattern,
    frozen_pattern: Pattern,
    tracks: Vec<Track>,
    proxy: Track,
    tempo: TempoMap,
    /// In diesem Tempo ist die Datei gerechnet: das des Musters.
    tempo_bpm: f64,
    source_id: ObjectId,
    route_id: ObjectId,
    #[serde(default)]
    reused_track: Option<Track>,
}

fn state<'a>(p: &'a Project, owner: &ObjectId) -> Result<&'a SequencerState, String> {
    p.global_sequencer
        .as_ref()
        .filter(|g| &g.id == owner)
        .map(|g| &g.state)
        .or_else(|| {
            p.decks
                .iter()
                .find(|d| &d.id == owner)
                .and_then(|d| d.sequencer.as_ref())
        })
        .ok_or_else(|| "Das Muster gehört zu keinem Sequenzer".into())
}

fn state_mut<'a>(p: &'a mut Project, owner: &ObjectId) -> Option<&'a mut SequencerState> {
    if let Some(g) = p.global_sequencer.as_mut().filter(|g| &g.id == owner) {
        return Some(&mut g.state);
    }
    p.decks
        .iter_mut()
        .find(|d| &d.id == owner)
        .and_then(|d| d.sequencer.as_mut())
}

/// Die Spuren des Sequenzers, dem ein Muster gehört.
fn owner_tracks<'a>(p: &'a Project, owner: &ObjectId) -> Option<&'a [ObjectId]> {
    p.global_sequencer
        .as_ref()
        .filter(|g| &g.id == owner)
        .map(|g| g.track_ids.as_slice())
        .or_else(|| {
            p.decks
                .iter()
                .find(|d| &d.id == owner)
                .map(|d| d.track_ids.as_slice())
        })
}

/// Die eine Spur, die trocken in die Datei kommt: Die Auswahl spielt nur sie, und keine Fahrt bewegt etwas hinter
/// ihrem Kanal. Ihre Vertretung erbt dafür Send, Pan, Stumm, Solo und Mischzug. Bei `None` rechnet die Datei die
/// Rückwege mit ([`rueckwege_mitrechnen`]).
fn einzelspur<'a>(muster: &'a Pattern, track: Option<&ObjectId>) -> Option<&'a ObjectId> {
    if !muster.automation_ids.is_empty() {
        return None;
    }
    let mut spuren = muster
        .notes
        .iter()
        .map(|n| &n.track_id)
        .filter(|id| track.is_none_or(|t| t == *id));
    let erste = spuren.next()?;
    spuren.all(|id| id == erste).then_some(erste)
}

/// Mehrere Spuren in einer Datei: Ihre Sends, Breiten, Fader und der Ducker hängen hinter dem Kanal und sind je Spur
/// verschieden; hinter einer einzigen Vertretung lässt sich das nicht nachstellen. Der Plan rechnet sie darum mit.
/// Clubfilter, Grundpegel und Summenkette kommen beim Abspielen und stehen hier neutral.
pub(crate) fn rueckwege_mitrechnen(
    p: &Project,
    pattern: &ObjectId,
    track: Option<&ObjectId>,
    plan: &mut super::planung::PatternPreviewPlan,
) -> Result<(), String> {
    let muster = p
        .patterns
        .iter()
        .find(|m| &m.id == pattern)
        .ok_or("Muster fehlt")?;
    if einzelspur(muster, track).is_some() {
        return Ok(());
    }
    let owner = muster
        .owner_id
        .as_ref()
        .ok_or("Das Muster hat keinen Sequenzerbesitzer")?;
    let spuren: Vec<&Track> = plan.tracks.iter().collect();
    let besitzer = owner_tracks(p, owner).ok_or("Der Sequenzerbesitzer fehlt")?;
    let mut stand = state(p, owner)?.clone();
    let mix = stand.mix.get_or_insert_default();
    mix.summe.aktiv = false;
    mix.regler
        .retain(|kennung, _| !kennung.starts_with("clubfilter."));
    plan.busse = Some(super::seqmix::busse(p, &stand, besitzer, &spuren)?);
    plan.gain_db -= 20.0 * f64::from(crate::audio::SEQ_GRUNDPEGEL).log10();
    Ok(())
}

/// Gibt der Vertretung `an` den Mischzug der einen Spur `von`, für die sie steht; steht sie für mehrere, bekommt sie
/// keinen. Ob sie am Clubfilter vorbeiläuft, schreibt sie dabei hin, sobald die Regel für sie anders ausginge.
fn zug_uebergeben(
    p: &mut Project,
    owner: &ObjectId,
    von: Option<&Track>,
    an: &Track,
) -> Option<Option<SeqMixSpur>> {
    let feld = &mut state_mut(p, owner)?.mix;
    let mut mix = feld.clone().unwrap_or_default();
    let vorher = mix.spuren.get(&an.id.0).cloned();
    let soll = von.and_then(|t| mix.spuren.get(&t.id.0)).cloned();
    let vorbei = von.is_some_and(|t| mix.vorbei(t));
    zug_setzen(&mut mix, &an.id, soll.clone());
    if mix.vorbei(an) != vorbei {
        let zug = SeqMixSpur {
            vorbei: Some(vorbei),
            ..soll.unwrap_or_default()
        };
        zug_setzen(&mut mix, &an.id, Some(zug));
    }
    if mix.spuren.get(&an.id.0) == vorher.as_ref() {
        return None;
    }
    *feld = Some(mix);
    Some(vorher)
}

/// Der Mischzug der Vertretung nach dem Auftauen; `None` heißt: nicht anfassen.
fn zug_nachher(
    mix: &SeqMix,
    r: &FreezeRecord,
    extra: bool,
    vorher: Option<Option<SeqMixSpur>>,
) -> Option<Option<SeqMixSpur>> {
    if extra {
        return Some(None);
    }
    let vorher = vorher?;
    let blieb = |n: &Note| r.frozen_pattern.notes.iter().any(|f| f.id == n.id);
    let eigene = r.pattern.automation_ids.is_empty()
        && r.pattern
            .notes
            .iter()
            .all(|n| n.track_id == r.proxy.id || blieb(n));
    if !eigene {
        return Some(vorher);
    }
    let mut jetzt = mix.spuren.get(&r.proxy.id.0).cloned().unwrap_or_default();
    jetzt.vorbei = vorher.and_then(|z| z.vorbei);
    Some((jetzt != SeqMixSpur::default()).then_some(jetzt))
}

fn zug_setzen(mix: &mut SeqMix, spur: &ObjectId, zug: Option<SeqMixSpur>) {
    match zug {
        Some(zug) => {
            mix.spuren.insert(spur.0.clone(), zug);
        }
        None => {
            mix.spuren.remove(&spur.0);
        }
    }
}

/// Der gemerkte Mischzug der Vertretung ([`ZUG_VORHER`]).
fn zug_vorher(source: &Source) -> Option<Option<SeqMixSpur>> {
    let SourceOrigin::Generated { parameters, .. } = &source.origin else {
        return None;
    };
    serde_json::from_value(parameters.get(ZUG_VORHER)?.clone()).ok()
}

fn owner_tracks_mut<'a>(
    p: &'a mut Project,
    owner: &ObjectId,
) -> Result<&'a mut Vec<ObjectId>, String> {
    if let Some(g) = p.global_sequencer.as_mut().filter(|g| &g.id == owner) {
        return Ok(&mut g.track_ids);
    }
    p.decks
        .iter_mut()
        .find(|d| &d.id == owner)
        .map(|d| &mut d.track_ids)
        .ok_or_else(|| "Der Sequenzerbesitzer fehlt".into())
}

fn record(source: &Source) -> Result<Option<FreezeRecord>, String> {
    let SourceOrigin::Generated {
        operation,
        parameters,
    } = &source.origin
    else {
        return Ok(None);
    };
    if operation != OPERATION {
        return Ok(None);
    }
    serde_json::from_value(
        parameters
            .get(RECORD)
            .cloned()
            .ok_or("Die Freeze-Editierquelle fehlt")?,
    )
    .map(Some)
    .map_err(|e| format!("Die Freeze-Editierquelle ist ungültig: {e}"))
}

/// Die Kennungen, die ein Record nennt.
fn kennungen_mut(r: &mut FreezeRecord) -> impl Iterator<Item = &mut ObjectId> {
    let spuren = r
        .tracks
        .iter_mut()
        .chain(std::iter::once(&mut r.proxy))
        .chain(r.reused_track.as_mut());
    std::iter::once(&mut r.source_id).chain(spuren.filter_map(|t| match &mut t.content {
        TrackContent::Instrument { instrument } => instrument.sample_source_id.as_mut(),
        _ => None,
    }))
}

/// Welche Quellen das Auftauen braucht. Leer bei jeder Quelle, die keine Freeze-Quelle ist.
pub(super) fn quellen_im_record(source: &Source) -> Vec<ObjectId> {
    record(source)
        .ok()
        .flatten()
        .map(|mut r| kennungen_mut(&mut r).map(|id| id.clone()).collect())
        .unwrap_or_default()
}

/// Zieht den Record auf neue Quellkennungen um, wenn ein Import sie vergibt.
pub(super) fn record_umziehen(
    source: &mut Source,
    neu: &std::collections::BTreeMap<ObjectId, ObjectId>,
) -> Result<(), String> {
    let Ok(Some(mut r)) = record(source) else {
        return Ok(());
    };
    for id in kennungen_mut(&mut r) {
        if let Some(n) = neu.get(id) {
            *id = n.clone();
        }
    }
    if let SourceOrigin::Generated { parameters, .. } = &mut source.origin {
        parameters.insert(
            RECORD.into(),
            serde_json::to_value(&r).map_err(|e| e.to_string())?,
        );
    }
    Ok(())
}

/// Ob zwei optionale Objekte dasselbe sagen — Zahlen nach ihrem Wert
/// (`bearbeitung::objekt_gleich`).
fn gleich<T: PartialEq + Serialize>(a: Option<&T>, b: Option<&T>) -> bool {
    match (a, b) {
        (Some(a), Some(b)) => super::bearbeitung::objekt_gleich(a, b),
        (None, None) => true,
        _ => false,
    }
}

/// Das Tempo, in dem das eingefrorene Muster heute spielt: sein eigenes, sonst das Grundtempo seines Besitzers.
fn mustertempo_jetzt(p: &Project, r: &FreezeRecord) -> Option<f64> {
    let state = state(p, r.pattern.owner_id.as_ref()?).ok()?;
    let muster = p.patterns.iter().find(|m| m.id == r.pattern.id);
    Some(muster.map_or(state.tempo_bpm, |m| mustertempo::von(state, m)))
}

/// Die Projektkennung im Rückweg ist die Ursprungsreferenz; eine geschützte
/// Variante darf eine eigene haben.
fn abweichungen(p: &Project, source: &Source, r: &FreezeRecord) -> Vec<&'static str> {
    let mut was = Vec::new();
    if r.source_id != source.id {
        was.push("Quelle");
    }
    if !gleich(
        p.patterns.iter().find(|m| m.id == r.pattern.id),
        Some(&r.frozen_pattern),
    ) {
        was.push("Muster");
    }
    if !gleich(p.tracks.iter().find(|t| t.id == r.proxy.id), Some(&r.proxy)) {
        was.push("Audiovertretung");
    }
    if r.tracks
        .iter()
        .any(|t| t.id != r.proxy.id && !gleich(p.tracks.iter().find(|n| n.id == t.id), Some(t)))
    {
        was.push("Patch");
    }
    if !super::bearbeitung::objekt_gleich(&p.tempo, &r.tempo) {
        was.push("Projekttempo");
    }
    if mustertempo_jetzt(p, r) != Some(r.tempo_bpm) {
        was.push("Sequenzertempo");
    }
    was
}

/// Ob ein Projekt Freeze-Quellen trägt — der billige Vorweg vor jeder Prüfung.
pub(crate) fn hat_freeze(p: &Project) -> bool {
    p.sources.iter().any(|s| {
        matches!(&s.origin, SourceOrigin::Generated { operation, .. } if operation == OPERATION)
    })
}

/// Ein veralteter Record macht das Projekt nicht unladbar.
pub(crate) fn veraltet(p: &Project) -> Vec<String> {
    p.sources
        .iter()
        .filter_map(|s| befund(p, s))
        .map(|(_, satz)| satz)
        .collect()
}

/// Dasselbe für ein Muster — für die Antwort des Auftauens (`veraltet`, additiv).
pub(crate) fn veraltet_muster(p: &Project, pattern: &ObjectId) -> Option<String> {
    p.sources
        .iter()
        .filter_map(|s| befund(p, s))
        .find(|(muster, _)| muster.as_ref() == Some(pattern))
        .map(|(_, satz)| satz)
}

fn befund(p: &Project, source: &Source) -> Option<(Option<ObjectId>, String)> {
    match record(source) {
        Ok(None) => None,
        Ok(Some(r)) => {
            let was = abweichungen(p, source, &r);
            (!was.is_empty()).then(|| {
                (
                    Some(r.pattern.id.clone()),
                    format!(
                        "Freeze von „{}“ ist veraltet ({} seit dem Einfrieren geändert) – Auftauen \
                         stellt die Noten wieder her",
                        r.pattern.name,
                        was.join(", ")
                    ),
                )
            })
        }
        Err(grund) => Some((
            None,
            format!("Freeze-Quelle „{}“ ist veraltet: {grund}", source.name),
        )),
    }
}

/// Ob ein Schreiben von `vorher` nach `nachher` die Freeze-Records achtet.
///
/// - Ob er trägt oder schon veraltet ist, spielt keine Rolle: Ein veralteter Record
///   sperrt das Projekt nicht, aber er wird auch nicht weiter verbogen.
/// - Ein neuer oder veränderter Record muss tragen (ein frisches Einfrieren).
pub(crate) fn schreiben_erlaubt(vorher: &Project, nachher: &Project) -> Result<(), String> {
    if !hat_freeze(nachher) {
        return Ok(());
    }
    for source in &nachher.sources {
        let unveraendert = vorher
            .sources
            .iter()
            .find(|s| s.id == source.id)
            .is_some_and(|s| gleich(Some(s), Some(source)));
        let r = match record(source) {
            Ok(Some(r)) => r,
            Ok(None) => continue,
            Err(_) if unveraendert => continue,
            Err(grund) => return Err(grund),
        };
        if !unveraendert {
            if !abweichungen(nachher, source, &r).is_empty() {
                return Err(BEWACHT.into());
            }
            continue;
        }
        let muster = |p: &'_ Project| p.patterns.iter().find(|m| m.id == r.pattern.id).cloned();
        let spur = |p: &'_ Project, id: &ObjectId| p.tracks.iter().find(|t| &t.id == id).cloned();
        let bewacht_gleich = gleich(muster(vorher).as_ref(), muster(nachher).as_ref())
            && gleich(
                spur(vorher, &r.proxy.id).as_ref(),
                spur(nachher, &r.proxy.id).as_ref(),
            )
            && r.tracks
                .iter()
                .all(|t| gleich(spur(vorher, &t.id).as_ref(), spur(nachher, &t.id).as_ref()))
            && super::bearbeitung::objekt_gleich(&vorher.tempo, &nachher.tempo)
            && mustertempo_jetzt(vorher, &r) == mustertempo_jetzt(nachher, &r);
        if !bewacht_gleich {
            return Err(BEWACHT.into());
        }
    }
    Ok(())
}

/// Eine Neuanlage hat keinen vorherigen Record: Alle mitgebrachten Records
/// müssen tragen. Laden einer vorhandenen alten Datei bleibt davon unabhängig.
pub(crate) fn validate_new_records(project: &Project) -> Result<(), String> {
    for source in &project.sources {
        if let Some(record) = record(source)?
            && !abweichungen(project, source, &record).is_empty()
        {
            return Err(BEWACHT.into());
        }
    }
    Ok(())
}

/// Ein exklusiver Zieltrack kann selbst zum Sampletrack werden. Sonst darf
/// ein vollständig unbenutzter Platz dienen; andere Muster bleiben intakt.
fn reusable_track(p: &Project, pattern: &Pattern, selected: Option<&ObjectId>) -> Option<Track> {
    let owner = pattern.owner_id.as_ref()?;
    let owned = if let Some(g) = p.global_sequencer.as_ref().filter(|g| &g.id == owner) {
        &g.track_ids
    } else {
        &p.decks.iter().find(|d| &d.id == owner)?.track_ids
    };
    p.tracks
        .iter()
        .filter(|t| owned.contains(&t.id) && matches!(t.content, TrackContent::Instrument { .. }))
        .find(|t| {
            pattern.notes.iter().any(|n| n.track_id == t.id)
                && selected.is_none_or(|id| id == &t.id)
                && !p
                    .patterns
                    .iter()
                    .filter(|m| m.id != pattern.id)
                    .any(|m| m.notes.iter().any(|n| n.track_id == t.id))
        })
        .or_else(|| {
            p.tracks.iter().find(|t| {
                owned.contains(&t.id)
                    && matches!(t.content, TrackContent::Instrument { .. })
                    && !p
                        .patterns
                        .iter()
                        .any(|m| m.notes.iter().any(|n| n.track_id == t.id))
            })
        })
        .cloned()
}

/// Der Render bekommt nur die gewählte Spur oder das vollständige Muster.
/// Die Eingabe bleibt auch bei einer Absage unverändert.
pub(crate) fn render_source(
    p: &Project,
    pattern: &ObjectId,
    track: Option<&ObjectId>,
) -> Result<Project, String> {
    p.validate()?;
    let original = p
        .patterns
        .iter()
        .find(|m| &m.id == pattern)
        .ok_or("Muster fehlt")?;
    let owner = original
        .owner_id
        .as_ref()
        .ok_or("Das Muster hat keinen Sequenzerbesitzer")?;
    let ids = if let Some(g) = p.global_sequencer.as_ref().filter(|g| &g.id == owner) {
        &g.track_ids
    } else {
        &p.decks
            .iter()
            .find(|d| &d.id == owner)
            .ok_or("Deck fehlt")?
            .track_ids
    };
    let count = p
        .tracks
        .iter()
        .filter(|t| ids.contains(&t.id) && matches!(t.content, TrackContent::Instrument { .. }))
        .count();
    if count >= crate::audio::MAX_STIMMEN && reusable_track(p, original, track).is_none() {
        return Err("Freeze braucht einen freien Audioplatz; höchstens 64 Instrumentenspuren. Zuerst eine unbenutzte Spur entfernen".into());
    }
    if track.is_some_and(|id| !ids.contains(id)) {
        return Err("Die Spur gehört nicht zum Musterbesitzer".into());
    }
    for source in &p.sources {
        if record(source)?.is_some_and(|r| r.pattern.id == *pattern) {
            return Err("Dieses Muster zuerst auftauen".into());
        }
    }
    // Der Schwung hindert eine einzelne Spur nicht: Der Bounce kommt aus demselben Planer und trägt ihn schon. Die Saat
    // auch nicht: Sie klingt nur an Noten mit Chance, und die friert niemand ein (unten).
    let ohne_schwung = Groove {
        shuffle: None,
        seed: 0,
        ..original.groove.clone()
    };
    if track.is_some() && (ohne_schwung != Groove::default() || !original.automation_ids.is_empty())
    {
        return Err("Bei Groove oder Automation das ganze Muster einfrieren".into());
    }
    let mut out = p.clone();
    let m = out
        .patterns
        .iter_mut()
        .find(|m| &m.id == pattern)
        .ok_or("Muster fehlt")?;
    m.notes.retain(|n| track.is_none_or(|id| &n.track_id == id));
    if m.notes.is_empty() {
        return Err("Die Freeze-Auswahl enthält keine Noten".into());
    }
    // Eine Datei klingt in jeder Runde gleich.
    if m.notes.iter().any(Note::hat_zufall) {
        return Err("Hier klingen Noten nur mit Chance oder in bestimmten Runden; eingefroren wäre jede Runde gleich. Zuerst „Runde behalten“ oder die Chance dieser Noten auf 100 % stellen".into());
    }
    // Eine einzelne Spur kommt trocken in die Datei; Pan, Stumm und Solo erbt ihre Vertretung.
    if let Some(id) = einzelspur(original, track)
        && let Some(t) = out.tracks.iter_mut().find(|t| &t.id == id)
    {
        t.channel.pan = 0.0;
        t.channel.mute = false;
        t.channel.solo = false;
    }
    Ok(out)
}

/// Ein zusätzlicher Sampletrack ersetzt nur die gewählten Noten. Andere
/// Muster und deren Instrumentbindungen bleiben erhalten, auch bei Spurfrost.
pub(crate) fn freeze(
    p: &Project,
    pattern: &ObjectId,
    track: Option<&ObjectId>,
    revision: &str,
    path: &str,
    frames: u64,
    identity: &str,
) -> Result<Project, String> {
    let _ = render_source(p, pattern, track)?;
    if frames == 0 || frames.saturating_mul(8) > crate::decode::SEQUENZER_CLIP_PCM_BYTES_MAX as u64
    {
        return Err("Freeze überschreitet den 12-MiB-Sampleplatz; kürzeres Muster wählen".into());
    }
    let original = p
        .patterns
        .iter()
        .find(|m| &m.id == pattern)
        .ok_or("Muster fehlt")?
        .clone();
    let owner = original.owner_id.clone().ok_or("Musterbesitzer fehlt")?;
    let tempo_bpm = mustertempo::von(state(p, &owner)?, &original);
    let mut selected: Vec<Track> = p
        .tracks
        .iter()
        .filter(|t| {
            original
                .notes
                .iter()
                .any(|n| n.track_id == t.id && track.is_none_or(|id| id == &t.id))
        })
        .cloned()
        .collect();
    let allein = einzelspur(&original, track)
        .and_then(|id| selected.iter().find(|t| &t.id == id))
        .cloned();
    let reused_track = reusable_track(p, &original, track);
    if let Some(t) = &reused_track
        && !selected.iter().any(|s| s.id == t.id)
    {
        selected.push(t.clone());
    }
    let prefix = format!("seq-freeze:{identity}");
    let id = |part: &str| ObjectId(format!("{prefix}:{part}"));
    // Alle Dokumentkennungen prüfen, einschließlich Noten und fremder Erweiterungen.
    let serialized = serde_json::to_string(p).map_err(|e| e.to_string())?;
    if serialized.contains(&prefix) {
        return Err("Freeze-Kennung ist bereits vergeben".into());
    }
    let proxy = Track {
        id: reused_track
            .as_ref()
            .map_or_else(|| id("track"), |t| t.id.clone()),
        name: format!("Audio · {}", original.name),
        enabled: true,
        deck_id: p.decks.iter().find(|d| d.id == owner).map(|d| d.id.clone()),
        color: 0,
        height: 110.0,
        content: TrackContent::Instrument {
            instrument: Instrument {
                name: "stumm".into(),
                sample_source_id: Some(id("source")),
                root_note: 36,
                voice_mode: VoiceMode::Poly,
                note_mode: NoteMode::OneShot,
                voice_limit: 32,
                glide_ms: 0.0,
                choke_group: 0,
                parameters: Parameters::new(),
            },
        },
        // Was hinter dem Kanal hängt, steckt nicht in der Datei einer einzelnen Spur: Ihre Vertretung erbt es (den
        // Mischzug unten). Steht sie für mehrere, sind die Rückwege schon gerechnet.
        channel: ChannelSettings {
            effect_send: allein.as_ref().map_or(0.0, |t| t.channel.effect_send),
            pan: allein.as_ref().map_or(0.0, |t| t.channel.pan),
            mute: allein.as_ref().is_some_and(|t| t.channel.mute),
            solo: allein.as_ref().is_some_and(|t| t.channel.solo),
            ..ChannelSettings::default()
        },
    };
    let mut frozen = original.clone();
    frozen
        .notes
        .retain(|n| track.is_some_and(|id| &n.track_id != id));
    frozen.notes.push(Note {
        id: id("note"),
        track_id: proxy.id.clone(),
        start: MusicalTime::ZERO,
        duration: original.length,
        pitch: 36,
        velocity: 127,
        release_velocity: 0,
        mode: NoteMode::OneShot,
        ratchet: 1,
        original_start: Some(MusicalTime::ZERO),
        ratchet_shape: None,
        flam: None,
        chance: None,
        runde: None,
        silbe: None,
    });
    if track.is_none() {
        frozen.groove = Groove::default();
        frozen.automation_ids.clear();
    }
    let r = FreezeRecord {
        project: p.id.clone(),
        revision: revision.into(),
        pattern: original,
        frozen_pattern: frozen.clone(),
        tracks: selected,
        proxy: proxy.clone(),
        tempo: p.tempo.clone(),
        tempo_bpm,
        source_id: id("source"),
        route_id: id("route"),
        reused_track: reused_track.clone(),
    };
    let mut parameters = Parameters::new();
    parameters.insert(
        RECORD.into(),
        serde_json::to_value(&r).map_err(|e| e.to_string())?,
    );
    let mut out = p.clone();
    if let Some(vorher) = zug_uebergeben(&mut out, &owner, allein.as_ref(), &r.proxy) {
        parameters.insert(
            ZUG_VORHER.into(),
            serde_json::to_value(vorher).map_err(|e| e.to_string())?,
        );
    }
    *out.patterns
        .iter_mut()
        .find(|m| &m.id == pattern)
        .ok_or("Muster fehlt")? = frozen;
    out.sources.push(Source {
        id: r.source_id.clone(),
        name: proxy.name.clone(),
        location: path.into(),
        previous_locations: vec![],
        format: Some(SourceFormat {
            sample_rate: 48_000,
            channels: 2,
            frames: Some(frames),
        }),
        fingerprint: None,
        beatgrid: None,
        origin: SourceOrigin::Generated {
            operation: OPERATION.into(),
            parameters,
        },
    });
    if reused_track.is_none() {
        owner_tracks_mut(&mut out, &owner)?.push(proxy.id.clone());
        if let Some(root) = out
            .arrangements
            .iter_mut()
            .find(|a| a.id == out.root_arrangement_id)
        {
            root.track_ids.push(proxy.id.clone());
        }
        out.routes.push(Route {
            id: r.route_id,
            from: RoutePort::Track(proxy.id.clone()),
            to: if proxy.deck_id.is_some() {
                RoutePort::Deck(owner)
            } else {
                RoutePort::GlobalSequencer(owner)
            },
            gain_db: 0.0,
            enabled: true,
            pre_fader: false,
        });
        out.tracks.push(proxy);
    } else if let Some(t) = out.tracks.iter_mut().find(|t| t.id == proxy.id) {
        *t = proxy;
    }
    out.validate()?;
    // Der neue Record muss tragen — dieselbe Prüfung wie jedes Schreiben.
    schreiben_erlaubt(p, &out)?;
    Ok(out)
}

/// Das Muster nach dem Auftauen: das eingefrorene Original.
///
/// Trägt das Muster noch genau den Stand des Einfrierens, ist das Ergebnis das
/// Original, Bit für Bit. Sonst (ein veralteter Record) zählt jede Änderung.
fn aufgetautes_muster(aktuell: &Pattern, r: &FreezeRecord) -> Pattern {
    if super::bearbeitung::objekt_gleich(aktuell, &r.frozen_pattern) {
        return r.pattern.clone();
    }
    let audionoten: Vec<&ObjectId> = r
        .frozen_pattern
        .notes
        .iter()
        .filter(|n| n.track_id == r.proxy.id)
        .map(|n| &n.id)
        .collect();
    let blieben: Vec<&ObjectId> = r.frozen_pattern.notes.iter().map(|n| &n.id).collect();
    let mut out = r.pattern.clone();
    out.notes = aktuell
        .notes
        .iter()
        .filter(|n| !audionoten.contains(&&n.id))
        .cloned()
        .chain(
            r.pattern
                .notes
                .iter()
                .filter(|n| !blieben.contains(&&n.id))
                .cloned(),
        )
        .collect();
    if aktuell.name != r.frozen_pattern.name {
        out.name.clone_from(&aktuell.name);
    }
    if aktuell.length != r.frozen_pattern.length {
        out.length = aktuell.length;
    }
    if !super::bearbeitung::objekt_gleich(&aktuell.groove, &r.frozen_pattern.groove) {
        out.groove = aktuell.groove.clone();
    }
    if aktuell.automation_ids != r.frozen_pattern.automation_ids {
        out.automation_ids.clone_from(&aktuell.automation_ids);
    }
    if aktuell.tempo_bpm != r.frozen_pattern.tempo_bpm {
        out.tempo_bpm = aktuell.tempo_bpm;
    }
    out
}

/// Taut ein Muster auf — ohne Vorbedingung an den Record.
pub(crate) fn thaw(p: &Project, pattern: &ObjectId) -> Result<Project, String> {
    let mut selected = None;
    for source in &p.sources {
        if let Some(r) = record(source)?
            && &r.pattern.id == pattern
        {
            selected = Some((r, zug_vorher(source)));
            break;
        }
    }
    let (r, zug) = selected.ok_or("Dieses Muster ist nicht eingefroren")?;
    let mut out = p.clone();
    // Der Mischzug der Vertretung geht zurück, ehe ihre Spur geht: Sonst wiese die Prüfung des Mischfelds das Auftauen
    // ab. Ein Feld, in dem danach nichts mehr steht, fehlt wieder, wie es auch die Tat `seqMix` hält.
    let extra = r.reused_track.is_none();
    if let Some(feld) = r
        .pattern
        .owner_id
        .as_ref()
        .and_then(|owner| state_mut(&mut out, owner))
        .map(|s| &mut s.mix)
        && let Some(mix) = feld
    {
        if let Some(nachher) = zug_nachher(mix, &r, extra, zug) {
            zug_setzen(mix, &r.proxy.id, nachher);
        }
        if extra && mix.duck_quelle.as_ref() == Some(&r.proxy.id) {
            mix.duck_quelle = None;
        }
        if *mix == SeqMix::default() {
            *feld = None;
        }
    }
    // Eine Pause der Kette, die nur die Vertretung nannte, geht mit ihr.
    if extra
        && let Some(owner) = r.pattern.owner_id.as_ref()
        && let Some(stand) = state_mut(&mut out, owner)
    {
        stand.forget_paused_tracks(std::slice::from_ref(&r.proxy.id));
    }
    let muster = out
        .patterns
        .iter_mut()
        .find(|m| &m.id == pattern)
        .ok_or("Muster fehlt")?;
    *muster = aufgetautes_muster(muster, &r);
    if let Some(original) = &r.reused_track {
        let spur = out
            .tracks
            .iter_mut()
            .find(|t| t.id == original.id)
            .ok_or("Freeze-Spur fehlt")?;
        let kanal = (!super::bearbeitung::objekt_gleich(&spur.channel, &r.proxy.channel))
            .then(|| spur.channel.clone());
        *spur = original.clone();
        if let Some(kanal) = kanal {
            spur.channel = kanal;
        }
    } else {
        owner_tracks_mut(
            &mut out,
            r.pattern.owner_id.as_ref().ok_or("Musterbesitzer fehlt")?,
        )?
        .retain(|id| id != &r.proxy.id);
        for a in &mut out.arrangements {
            a.track_ids.retain(|id| id != &r.proxy.id);
        }
        out.routes.retain(|route| route.id != r.route_id);
        out.tracks.retain(|t| t.id != r.proxy.id);
    }
    out.sources.retain(|s| s.id != r.source_id);
    out.validate()?;
    Ok(out)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn project() -> Project {
        super::super::migration::migrate(&serde_json::json!({"sequenzer":{"stimmen":4,"bpm":120,
            "muster":[[true,false,false,false],[false,true,false,false],[false,false,true,false],[false,false,false,true]]}}),"freeze-test").unwrap()
    }
    /// Der Durchlauf des Sequenzers, wie ihn der Export rechnet: mit Bussen und Summe.
    fn hoere(p: &Project, samples: &[(ObjectId, crate::decode::GeteilterTrack)]) -> Vec<f32> {
        let plan = super::super::planung::compile_sequencer_render(p, 1, 48_000).unwrap();
        crate::audio::mustervorhoeren::rendere_roh(plan, samples, &mut || false).unwrap()
    }
    /// Der größte Abstand zweier Fassungen, die kürzere mit Stille aufgefüllt.
    fn abstand(a: &[f32], b: &[f32]) -> f32 {
        let wert = |x: &[f32], i: usize| x.get(i).copied().unwrap_or(0.0);
        (0..a.len().max(b.len()))
            .map(|i| (wert(a, i) - wert(b, i)).abs())
            .fold(0.0f32, f32::max)
    }
    /// Friert ein wie die Route: rechnen, dann ins Dokument setzen. Dazu die Aufnahme an ihrer Vertretung.
    fn friere(
        p: &Project,
        m: &ObjectId,
        track: Option<&ObjectId>,
    ) -> (Project, [(ObjectId, crate::decode::GeteilterTrack); 1]) {
        let quelle = render_source(p, m, track).unwrap();
        let ziel = super::super::noten::Notenziel {
            muster: m.clone(),
            instanz: None,
        };
        let mut plan =
            super::super::planung::compile_pattern_preview(&quelle, &ziel, None, 48_000).unwrap();
        rueckwege_mitrechnen(p, m, track, &mut plan).unwrap();
        assert_eq!(plan.busse.is_some(), track.is_none());
        let datei = crate::audio::mustervorhoeren::rendere_roh(plan, &[], &mut || false).unwrap();
        let frames = datei.len() / 2;
        let fest = freeze(p, m, track, "r", "f.wav", frames as u64, "busse").unwrap();
        let proxy = record(fest.sources.last().unwrap()).unwrap().unwrap().proxy;
        let audio = std::sync::Arc::new(crate::decode::TrackPuffer::aus_samples(
            datei.into_boxed_slice(),
            2,
            48_000,
            frames,
        ));
        (fest, [(proxy.id, audio)])
    }
    /// Ein zweites Muster mit denselben Spuren: Danach gehört keine Spur mehr diesem Muster allein.
    fn zweites_muster(p: &mut Project, m: &ObjectId) {
        let mut zweites = p.patterns.iter().find(|x| &x.id == m).unwrap().clone();
        zweites.id = ObjectId("freeze-test:zweites".into());
        for n in &mut zweites.notes {
            n.id = ObjectId(format!("{}:zweites", n.id.0));
        }
        let state = &mut p.global_sequencer.as_mut().unwrap().state;
        state.pattern_ids.push(zweites.id.clone());
        p.patterns.push(zweites);
    }
    #[test]
    fn freeze_roundtrip_preserves_notes_patch_tempo_reference_and_unrelated_edits() {
        for one_track in [false, true] {
            let p = project();
            let m = p
                .global_sequencer
                .as_ref()
                .unwrap()
                .state
                .playing_pattern_id
                .clone();
            let track = one_track.then(|| {
                p.patterns.iter().find(|x| x.id == m).unwrap().notes[0]
                    .track_id
                    .clone()
            });
            let frozen = freeze(
                &p,
                &m,
                track.as_ref(),
                "revision-1",
                "freeze.wav",
                96_000,
                "probe",
            )
            .unwrap();
            assert_ne!(frozen.patterns, p.patterns);
            assert_eq!(frozen.tempo, p.tempo);
            let saved = serde_json::to_string(&frozen).unwrap();
            let loaded: Project = serde_json::from_str(&saved).unwrap();
            let thawed = thaw(&loaded, &m).unwrap();
            assert_eq!(thawed, p);
            // Ein geändertes Tempo macht das Dokument nicht ungültig — aber kein Schreiben
            // darf es aus dem eingefrorenen Stand machen.
            let mut changed = frozen.clone();
            changed.tempo = TempoMap::constant(130.0);
            changed.validate().unwrap();
            assert_eq!(schreiben_erlaubt(&frozen, &changed).unwrap_err(), BEWACHT);
            assert_eq!(
                record(frozen.sources.last().unwrap())
                    .unwrap()
                    .unwrap()
                    .revision,
                "revision-1"
            );
        }
    }
    /// Überlauf und eine fremde Spur werden mit ihrem Satz abgewiesen, der Gutfall
    /// geht durch.
    #[test]
    fn freeze_weist_ueberlauf_und_fremde_spur_mit_ihrem_satz_ab() {
        let p = project();
        let m = p
            .global_sequencer
            .as_ref()
            .unwrap()
            .state
            .playing_pattern_id
            .clone();
        assert!(
            freeze(&p, &m, None, "r", "x.wav", u64::MAX, "x")
                .unwrap_err()
                .contains("12-MiB")
        );
        assert!(
            render_source(&p, &m, Some(&ObjectId("fremd".into())))
                .unwrap_err()
                .contains("Musterbesitzer")
        );
        // Kontrolle: Dieselben Rufe mit gültigen Werten gehen durch.
        assert!(freeze(&p, &m, None, "r", "x.wav", 96_000, "x").is_ok());
        assert!(render_source(&p, &m, None).is_ok());
    }

    /// Eine Datei klingt in jeder Runde gleich: Noten mit Chance oder Runde frieren nicht ein, und die Absage sagt, was
    /// hilft. Eine andere Spur desselben Musters schon, und die Saat des Musters stört sie nicht.
    #[test]
    fn noten_mit_chance_frieren_nicht_ein() {
        let mut p = project();
        let m = playing(&p);
        let muster = p.patterns.iter_mut().find(|x| x.id == m).unwrap();
        muster.groove.seed = 7;
        muster.notes[0].chance = Some(50);
        let (mit, ohne) = (
            muster.notes[0].track_id.clone(),
            muster.notes[1].track_id.clone(),
        );
        assert_ne!(mit, ohne);
        for spur in [None, Some(&mit)] {
            let absage = render_source(&p, &m, spur).unwrap_err();
            assert!(absage.contains("Runde behalten"), "{absage}");
        }
        assert!(render_source(&p, &m, Some(&ohne)).is_ok());
    }

    #[test]
    fn freeze_at_64_reuses_exclusive_track_and_rejects_missing_room() {
        // Zwei Plätze (`musterAlle`): Mit `muster` allein legte der Import nur einen
        // an, und `pattern_ids[1]` unten griffe ins Leere.
        let rows = vec![vec![true; 16]; 64];
        let leer = vec![vec![false; 16]; 64];
        let mut p = migration::migrate(
            &serde_json::json!({"sequenzer":{"stimmen":64,"bpm":120,"musterAlle":[rows,leer]}}),
            "freeze-64",
        )
        .unwrap();
        let owner = p.global_sequencer.as_ref().unwrap();
        let id = owner.state.playing_pattern_id.clone();
        // Die minimale Migration legt nur ein Muster an; die zweite Belegung wird ausdrücklich vorbereitet.
        let mut other = p.patterns.iter().find(|m| m.id == id).unwrap().clone();
        let other_id = ObjectId("freeze-64:zweites-muster".into());
        other.id = other_id.clone();
        other.notes.clear();
        p.global_sequencer
            .as_mut()
            .unwrap()
            .state
            .pattern_ids
            .push(other_id.clone());
        p.patterns.push(other);
        let frozen = freeze(&p, &id, None, "r", "freeze.wav", 96_000, "full").unwrap();
        assert_eq!(
            frozen.global_sequencer.as_ref().unwrap().track_ids.len(),
            64
        );
        assert_eq!(thaw(&frozen, &id).unwrap(), p);
        // Alle 64 Instrumente auch im zweiten Muster: kein exklusiver oder
        // unbenutzter Platz, und eine 65. Stimme wird nicht angelegt.
        let mut notes = p
            .patterns
            .iter()
            .find(|m| m.id == id)
            .unwrap()
            .notes
            .clone();
        for n in &mut notes {
            n.id = ObjectId(format!("{}:zweites", n.id.0));
        }
        p.patterns
            .iter_mut()
            .find(|m| m.id == other_id)
            .unwrap()
            .notes = notes;
        p.validate().unwrap();
        assert!(render_source(&p, &id, None).unwrap_err().contains("64"));
        assert!(
            freeze(&p, &id, None, "r", "freeze.wav", 96_000, "voll")
                .unwrap_err()
                .contains("64"),
            "auch das Einfrieren selbst sagt es"
        );
    }

    fn playing(p: &Project) -> ObjectId {
        p.global_sequencer
            .as_ref()
            .unwrap()
            .state
            .playing_pattern_id
            .clone()
    }

    /// Eine Datei mit geändertem Tempo und Freeze-Record lädt und lässt sich
    /// auftauen.
    #[test]
    fn veralteter_record_laedt_meldet_sich_und_laesst_sich_auftauen() {
        let p = project();
        let m = playing(&p);
        let frozen = freeze(&p, &m, None, "r", "freeze.wav", 96_000, "veraltet").unwrap();
        // Was eine ältere Engine schriebe: dasselbe Dokument mit anderem Tempo.
        let mut aelter = frozen.clone();
        aelter.tempo = TempoMap::constant(130.0);
        let ordner = crate::testordner::Testordner::neu("freeze-veraltet");
        let pfad = ordner.join("alt.projekt.json");
        std::fs::write(&pfad, serde_json::to_string_pretty(&aelter).unwrap()).unwrap();

        let geladen = super::super::ablage::load(&pfad, "alt").unwrap();
        assert_eq!(geladen.origin, super::super::ablage::LoadOrigin::Primary);
        assert!(
            geladen
                .notices
                .iter()
                .any(|n| n.contains("veraltet") && n.contains("Projekttempo")),
            "{:?}",
            geladen.notices
        );
        assert!(veraltet_muster(&geladen.project, &m).is_some());
        assert!(veraltet(&frozen).is_empty(), "ein frischer Record trägt");

        let aufgetaut = thaw(&geladen.project, &m).unwrap();
        assert_eq!(aufgetaut.patterns, p.patterns, "die Noten sind zurück");
        assert_eq!(
            aufgetaut.tempo,
            TempoMap::constant(130.0),
            "das Tempo von jetzt"
        );
        assert!(!hat_freeze(&aufgetaut));
        // Gespeichert wird es wieder ein Dokument der Version 3, ohne Archivkopie.
        super::super::ablage::save_locked(&pfad, &aufgetaut).unwrap();
        let text = std::fs::read_to_string(&pfad).unwrap();
        let wert: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(wert["schemaVersion"], 3, "Rückweg 4 → 3");
        assert!(std::fs::read_dir(ordner.pfad()).unwrap().all(|e| {
            !e.unwrap()
                .file_name()
                .to_string_lossy()
                .contains(".damaged-")
        }));
    }

    /// Ein veralteter Record sperrt das Projekt nicht.
    #[test]
    fn schreiben_achtet_den_record_auch_wenn_er_veraltet_ist() {
        let p = project();
        let m = playing(&p);
        let frozen = freeze(&p, &m, None, "r", "freeze.wav", 96_000, "schreiben").unwrap();
        let mut aelter = frozen.clone();
        aelter.tempo = TempoMap::constant(130.0);
        // Ein anderer Teil des Projekts: erlaubt, auch bei veraltetem Record.
        let mut mixer = aelter.clone();
        mixer.mixer.crossfader = 0.5;
        assert_eq!(schreiben_erlaubt(&aelter, &mixer), Ok(()));
        // Weiter am Tempo drehen: nein — zuerst auftauen.
        let mut tempo = aelter.clone();
        tempo.tempo = TempoMap::constant(140.0);
        assert_eq!(schreiben_erlaubt(&aelter, &tempo).unwrap_err(), BEWACHT);
        // Das eingefrorene Muster anfassen: nein.
        let mut muster = aelter.clone();
        muster.patterns.iter_mut().find(|x| x.id == m).unwrap().name = "Anders".into();
        assert_eq!(schreiben_erlaubt(&aelter, &muster).unwrap_err(), BEWACHT);
        // Auftauen ist immer erlaubt; der Record ist danach weg.
        let aufgetaut = thaw(&aelter, &m).unwrap();
        assert_eq!(schreiben_erlaubt(&aelter, &aufgetaut), Ok(()));
        // Ein neuer Record, der nicht trägt, wird nicht geschrieben.
        let mut falsch = frozen.clone();
        falsch.tempo = TempoMap::constant(99.0);
        assert_eq!(schreiben_erlaubt(&p, &falsch).unwrap_err(), BEWACHT);
    }

    #[test]
    fn neue_datei_prueft_records_ohne_den_ladeweg_zu_verschaerfen() {
        let p = project();
        let m = playing(&p);
        let mut frozen = freeze(&p, &m, None, "r", "freeze.wav", 96_000, "neu").unwrap();
        let folder = crate::testordner::Testordner::neu("freeze-neuanlage");
        let path = folder.join("neu.json");
        frozen.tempo = TempoMap::constant(130.0);
        assert_eq!(
            super::super::ablage::save_locked(&path, &frozen).unwrap_err(),
            BEWACHT
        );
        assert!(
            !path.exists(),
            "eine abgewiesene Neuanlage schreibt keine Datei"
        );
        frozen.tempo = p.tempo.clone();
        super::super::ablage::save_locked(&path, &frozen).unwrap();
        let loaded = super::super::ablage::load(&path, "neu").unwrap();
        assert!(veraltet(&loaded.project).is_empty());
    }

    #[test]
    fn auftauen_behaelt_was_seither_am_muster_geschah() {
        let p = project();
        let m = playing(&p);
        let original = p.patterns.iter().find(|x| x.id == m).unwrap().clone();
        let spur = original.notes[0].track_id.clone();
        let andere = original
            .notes
            .iter()
            .find(|n| n.track_id != spur)
            .unwrap()
            .track_id
            .clone();
        let frozen = freeze(&p, &m, Some(&spur), "r", "freeze.wav", 96_000, "teil").unwrap();
        let mut spaeter = frozen.clone();
        let neu = Note {
            id: ObjectId("seither:gesetzt".into()),
            track_id: andere,
            start: MusicalTime::ticks(960),
            duration: MusicalTime::ticks(240),
            pitch: 64,
            velocity: 90,
            release_velocity: 0,
            mode: NoteMode::Gate,
            ratchet: 1,
            original_start: None,
            ratchet_shape: None,
            flam: None,
            chance: None,
            runde: None,
            silbe: None,
        };
        spaeter
            .patterns
            .iter_mut()
            .find(|x| x.id == m)
            .unwrap()
            .notes
            .push(neu.clone());
        assert!(veraltet_muster(&spaeter, &m).is_some_and(|s| s.contains("Muster")));
        let aufgetaut = thaw(&spaeter, &m).unwrap();
        let muster = aufgetaut.patterns.iter().find(|x| x.id == m).unwrap();
        assert!(muster.notes.contains(&neu), "die Note von seither bleibt");
        for note in &original.notes {
            assert!(muster.notes.contains(note), "{} ist zurück", note.id.0);
        }
        assert_eq!(
            muster.notes.len(),
            original.notes.len() + 1,
            "keine Audionote"
        );
        aufgetaut.validate().unwrap();
        assert_eq!(thaw(&frozen, &m).unwrap(), p);
    }

    /// Echo, Raum, Pan, Breite, Zugpegel und Ducker hängen hinter dem Kanal: Eine einzelne Spur vererbt sie ihrer
    /// Vertretung, ein ganzes Muster rechnet sie in die Datei.
    #[test]
    fn eingefroren_klingt_durch_die_busse_wie_vorher() {
        let mut grund = project();
        let m = playing(&grund);
        let ids = grund.global_sequencer.as_ref().unwrap().track_ids.clone();
        let (kick, bass) = (ids[0].clone(), ids[3].clone());
        // Nur Kick und Bass: Sie rechnen ohne Rauschen, ihr Klang hängt also nicht davon ab, wer sonst noch spielt.
        let muster = grund.patterns.iter_mut().find(|x| x.id == m).unwrap();
        muster
            .notes
            .retain(|n| n.track_id == kick || n.track_id == bass);
        for t in &mut grund.tracks {
            t.channel.effect_send = if t.id == bass { 0.3 } else { 0.1 };
            t.channel.pan = if t.id == bass { -0.4 } else { 0.0 };
        }
        grund.global_sequencer.as_mut().unwrap().state.mix = Some(
            serde_json::from_value(serde_json::json!({
                "duckQuelle": kick, "duckReturnDb": 6.0,
                "summe": {"aktiv": true, "preset": "dicht"},
                "spuren": {
                    (bass.0.clone()): {"raum":0.4,"delay":0.2,"duckDb":9.0,"breite":1.3,"pegelDb":-4.0},
                    (kick.0.clone()): {"raum":0.1,"duckDb":0.0,"pegelDb":-2.0}
                }
            }))
            .unwrap(),
        );
        grund.validate().unwrap();
        for (fall, track, geteilt) in [
            ("eine Spur", Some(&bass), false),
            (
                "eine Spur, die auch ein anderes Muster braucht",
                Some(&bass),
                true,
            ),
            ("das ganze Muster", None, false),
        ] {
            let mut p = grund.clone();
            if geteilt {
                zweites_muster(&mut p, &m);
            }
            p.validate().unwrap();
            let soll = hoere(&p, &[]);
            assert!(soll.iter().any(|v| v.abs() > 0.05), "{fall}: zu leise");
            let (fest, sample) = friere(&p, &m, track);
            let proxy = sample[0].0.clone();
            assert_eq!(proxy == bass, !geteilt && track.is_some(), "{fall}");
            let fehler = abstand(&soll, &hoere(&fest, &sample));
            assert!(fehler <= 4e-3, "{fall}: größter Abstand {fehler}");
            // Kontrolle: Mit der Vorgabe des Kanals klingt es hörbar anders; der Vergleich sieht den Unterschied.
            let mut alt = fest.clone();
            let t = alt.tracks.iter_mut().find(|t| t.id == proxy).unwrap();
            t.channel.effect_send = ChannelSettings::default().effect_send;
            assert_eq!(t.channel.effect_send, 1.0);
            let fehler = abstand(&soll, &hoere(&alt, &sample));
            assert!(
                fehler > 1e-2,
                "{fall}: die Kontrolle misst nichts ({fehler})"
            );
            assert_eq!(thaw(&fest, &m).unwrap(), p, "{fall}: aufgetaut");
        }
    }

    /// Das eigene Tempo eines Musters friert mit: Die Datei ist so lang wie der Takt in seinem Tempo, und
    /// eingefroren klingt es wie davor. Sein Tempo ist bewacht, das Grundtempo der anderen nicht, und Auftauen bringt es
    /// zurück.
    #[test]
    fn das_eigene_tempo_eines_musters_friert_mit() {
        let mut p = project();
        let m = playing(&p);
        zweites_muster(&mut p, &m);
        for t in &mut p.tracks {
            t.channel.effect_send = 0.0;
        }
        let tempo = |p: &mut Project, bpm| {
            let muster = p.patterns.iter_mut().find(|x| x.id == m).unwrap();
            muster.tempo_bpm = Some(bpm);
        };
        let grundtempo = |p: &mut Project, bpm| {
            p.global_sequencer.as_mut().unwrap().state.tempo_bpm = bpm;
        };
        tempo(&mut p, 150.0);
        p.validate().unwrap();
        let soll = hoere(&p, &[]);
        assert!(soll.iter().any(|v| v.abs() > 0.05), "zu leise");
        let (fest, aufnahme) = friere(&p, &m, None);
        let quelle = fest.sources.last().unwrap();
        let eintrag = record(quelle).unwrap().unwrap();
        assert_eq!(eintrag.tempo_bpm, 150.0);
        assert_eq!(abweichungen(&fest, quelle, &eintrag), Vec::<&str>::new());
        let fehler = abstand(&soll, &hoere(&fest, &aufnahme));
        assert!(fehler <= 4e-3, "größter Abstand {fehler}");

        let mut anders = fest.clone();
        grundtempo(&mut anders, 100.0);
        anders.validate().unwrap();
        schreiben_erlaubt(&fest, &anders).expect("das Grundtempo gilt hier nicht");
        assert_eq!(abweichungen(&anders, quelle, &eintrag), Vec::<&str>::new());
        tempo(&mut anders, 140.0);
        assert_eq!(schreiben_erlaubt(&fest, &anders).unwrap_err(), BEWACHT);
        assert_eq!(
            abweichungen(&anders, quelle, &eintrag),
            ["Muster", "Sequenzertempo"]
        );
        assert_eq!(thaw(&fest, &m).unwrap(), p);

        // Kontrolle: Ohne eigenes Tempo ist es das Grundtempo, das bewacht wird.
        let mut ohne = p.clone();
        ohne.patterns
            .iter_mut()
            .find(|x| x.id == m)
            .unwrap()
            .tempo_bpm = None;
        let (fest, _) = friere(&ohne, &m, None);
        let mut anders = fest.clone();
        grundtempo(&mut anders, 100.0);
        assert_eq!(schreiben_erlaubt(&fest, &anders).unwrap_err(), BEWACHT);
    }

    /// Der Clubfilter fährt über alles außer der Kick, auch wenn sie eingefroren ist: Ihre Vertretung heißt nach dem
    /// Muster und spielt eine Aufnahme, daran allein wäre keine Kick zu erkennen.
    #[test]
    fn eine_eingefrorene_kick_laeuft_weiter_am_clubfilter_vorbei() {
        let mut grund = project();
        let m = playing(&grund);
        let ids = grund.global_sequencer.as_ref().unwrap().track_ids.clone();
        let (kick, bass) = (ids[0].clone(), ids[3].clone());
        let muster = grund.patterns.iter_mut().find(|x| x.id == m).unwrap();
        muster
            .notes
            .retain(|n| n.track_id == kick || n.track_id == bass);
        for t in &mut grund.tracks {
            t.channel.effect_send = 0.0;
        }
        for (zugeteilt, geteilt) in [(false, false), (false, true), (true, false)] {
            let mut p = grund.clone();
            p.global_sequencer.as_mut().unwrap().state.mix = Some(
                serde_json::from_value(serde_json::json!({
                    "regler": {"clubfilter.position": -0.6},
                    "spuren": if zugeteilt { serde_json::json!({(kick.0.clone()): {"pegelDb": -3.0}}) }
                              else { serde_json::json!({}) }
                }))
                .unwrap(),
            );
            if geteilt {
                zweites_muster(&mut p, &m);
            }
            p.validate().unwrap();
            let fall = format!("eigener Zug {zugeteilt}, zweites Muster {geteilt}");
            let soll = hoere(&p, &[]);
            let (fest, sample) = friere(&p, &m, Some(&kick));
            let proxy = sample[0].0.clone();
            assert_eq!(proxy == kick, !geteilt, "{fall}");
            let fehler = abstand(&soll, &hoere(&fest, &sample));
            assert!(fehler <= 4e-3, "{fall}: größter Abstand {fehler}");
            // Kontrolle: Ohne den Vermerk ginge die Kick durch das zugezogene Filter.
            let mut alt = fest.clone();
            let mix = alt.global_sequencer.as_mut().unwrap().state.mix.as_mut();
            mix.unwrap().spuren.get_mut(&proxy.0).unwrap().vorbei = None;
            let fehler = abstand(&soll, &hoere(&alt, &sample));
            assert!(
                fehler > 1e-2,
                "{fall}: die Kontrolle misst nichts ({fehler})"
            );
            assert_eq!(thaw(&fest, &m).unwrap(), p, "{fall}: aufgetaut");
        }
        // Ohne Mischfeld im Projekt: Das Einfrieren legt eines an, das Auftauen nimmt es wieder mit.
        assert!(grund.global_sequencer.as_ref().unwrap().state.mix.is_none());
        let (fest, _) = friere(&grund, &m, Some(&kick));
        let mix = &fest.global_sequencer.as_ref().unwrap().state.mix;
        assert_eq!(mix.as_ref().unwrap().spuren[&kick.0].vorbei, Some(true));
        assert_eq!(thaw(&fest, &m).unwrap(), grund);
    }

    /// Was am Zug einer eingefrorenen Spur gestellt wird, bleibt nach dem Auftauen; nur der Vermerk des Einfrierens geht.
    #[test]
    fn auftauen_behaelt_den_mischzug_der_eigenen_spur() {
        let p = project();
        let m = playing(&p);
        let kick = p.global_sequencer.as_ref().unwrap().track_ids[0].clone();
        let (mut fest, sample) = friere(&p, &m, Some(&kick));
        assert_eq!(
            sample[0].0, kick,
            "die Vertretung steht auf ihrer eigenen Spur"
        );
        let mix = fest.global_sequencer.as_mut().unwrap().state.mix.as_mut();
        mix.unwrap().spuren.get_mut(&kick.0).unwrap().raum = 0.4;
        let auf = thaw(&fest, &m).unwrap();
        let mix = auf.global_sequencer.unwrap().state.mix.unwrap();
        assert_eq!(
            mix.spuren[&kick.0],
            SeqMixSpur {
                raum: 0.4,
                ..SeqMixSpur::default()
            }
        );
    }

    #[test]
    fn auftauen_geht_auch_mit_einem_rueckweg_an_der_vertretung() {
        let mut p = project();
        let m = playing(&p);
        let track = p.patterns.iter().find(|x| x.id == m).unwrap().notes[0]
            .track_id
            .clone();
        zweites_muster(&mut p, &m);
        let mut fest = freeze(&p, &m, Some(&track), "r", "f.wav", 96_000, "zug").unwrap();
        let proxy = record(fest.sources.last().unwrap())
            .unwrap()
            .unwrap()
            .proxy
            .id;
        assert_ne!(proxy, track, "eine eigene Spur für die Vertretung");
        let mix = &mut fest.global_sequencer.as_mut().unwrap().state.mix;
        mix.get_or_insert_default().spuren.insert(
            proxy.0.clone(),
            SeqMixSpur {
                raum: 0.5,
                ..SeqMixSpur::default()
            },
        );
        fest.validate().unwrap();
        assert_eq!(thaw(&fest, &m).unwrap(), p);
    }

    #[test]
    fn freeze_audio_sum_and_thaw_match_original_render() {
        use super::super::{noten::Notenziel, planung::compile_pattern_preview};
        let p = project();
        let pattern = p
            .global_sequencer
            .as_ref()
            .unwrap()
            .state
            .playing_pattern_id
            .clone();
        let plan = |p: &Project| {
            compile_pattern_preview(
                p,
                &Notenziel {
                    muster: pattern.clone(),
                    instanz: None,
                },
                None,
                48_000,
            )
            .unwrap()
        };
        let reference =
            crate::audio::mustervorhoeren::rendere_roh(plan(&p), &[], &mut || false).unwrap();
        assert!(reference.iter().any(|v| v.abs() > 0.01));
        let frames = reference.len() / 2;
        let frozen = freeze(
            &p,
            &pattern,
            None,
            "r",
            "freeze.wav",
            frames as u64,
            "pcm-probe",
        )
        .unwrap();
        let proxy = record(frozen.sources.last().unwrap())
            .unwrap()
            .unwrap()
            .proxy
            .id;
        let audio = std::sync::Arc::new(crate::decode::TrackPuffer::aus_samples(
            reference.clone().into_boxed_slice(),
            2,
            48_000,
            frames,
        ));
        let actual = crate::audio::mustervorhoeren::rendere_roh(
            plan(&frozen),
            &[(proxy, audio)],
            &mut || false,
        )
        .unwrap();
        let error = (0..reference.len().max(actual.len()))
            .map(|i| {
                (reference.get(i).copied().unwrap_or(0.0) - actual.get(i).copied().unwrap_or(0.0))
                    .abs()
            })
            .fold(0.0f32, f32::max);
        assert!(error <= 1e-5, "Freeze-Summenfehler {error}");
        let thawed = thaw(&frozen, &pattern).unwrap();
        let back =
            crate::audio::mustervorhoeren::rendere_roh(plan(&thawed), &[], &mut || false).unwrap();
        assert_eq!(
            back, reference,
            "Auftauen stellt den ursprünglichen PCM-Render wieder her"
        );
    }
}
