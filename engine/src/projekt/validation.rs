use super::*;
use std::collections::{HashMap, HashSet};

/// So viele Silben trägt eine Aufnahme höchstens; eine Note zählt sie ab 1.
const SILBE_MAX: u8 = crate::audio::geraete::kokytos_gut::SCHNIPSEL_MAX as u8;

const MIN_AUDIO_RANGE_FRAMES: f64 = 512.0;

/// Die Kennungen werden geborgt, nicht kopiert.
fn register<'a>(ids: &mut HashSet<&'a ObjectId>, id: &'a ObjectId) -> Result<(), String> {
    if !id.valid() {
        return Err(format!("Ungueltige Objektkennung: {}", id.0));
    }
    eindeutig(ids, id)
}

fn eindeutig<'a>(ids: &mut HashSet<&'a ObjectId>, id: &'a ObjectId) -> Result<(), String> {
    if !ids.insert(id) {
        return Err(format!("Doppelte Objektkennung: {}", id.0));
    }
    Ok(())
}

fn reference(ids: &HashSet<&ObjectId>, id: &ObjectId, kind: &str) -> Result<(), String> {
    if !ids.contains(id) {
        return Err(format!("{kind} {} fehlt", id.0));
    }
    Ok(())
}

fn unique_references(ids: &[ObjectId], kind: &str) -> Result<(), String> {
    let mut seen = HashSet::with_capacity(ids.len());
    for id in ids {
        if !seen.insert(id) {
            return Err(format!("{kind} enthaelt {} mehrfach", id.0));
        }
    }
    Ok(())
}

fn time(time: MusicalTime, positive: bool) -> Result<(), String> {
    if !time.valid() || time < MusicalTime::ZERO || (positive && time == MusicalTime::ZERO) {
        return Err("Positionen beginnen bei 0; Dauern sind positiv".into());
    }
    Ok(())
}

fn source_range(range: &SourceRange) -> Result<(), String> {
    if !range.start.valid() || !range.end.valid() || range.start.0 >= range.end.0 {
        return Err("Quellbereich braucht Anfang vor Ende".into());
    }
    Ok(())
}

fn known_source_extent(source: &Source) -> Option<(f64, f64)> {
    let format = source.format.as_ref()?;
    let frames = format.frames?;
    (format.sample_rate > 0 && frames > 0).then(|| {
        (
            frames as f64 / f64::from(format.sample_rate),
            f64::from(format.sample_rate),
        )
    })
}

fn source_point_within(source: &Source, point: SourceTime, kind: &str) -> Result<(), String> {
    if !point.valid() {
        return Err(format!("{kind} ist ungueltig"));
    }
    if let Some((duration, sample_rate)) = known_source_extent(source) {
        let tolerance = 0.5 / sample_rate;
        if point.0 > duration + tolerance {
            return Err(format!(
                "{kind} {:.6} s liegt hinter Quelle {} ({duration:.6} s)",
                point.0, source.id.0
            ));
        }
    }
    Ok(())
}

fn source_interval_within(
    source: &Source,
    start: SourceTime,
    end: SourceTime,
    minimum_frames: bool,
    kind: &str,
) -> Result<(), String> {
    let range = SourceRange { start, end };
    source_range(&range)?;
    if let Some((duration, sample_rate)) = known_source_extent(source) {
        let tolerance = 0.5 / sample_rate;
        if end.0 > duration + tolerance {
            return Err(format!(
                "{kind} endet bei {:.6} s hinter Quelle {} ({duration:.6} s)",
                end.0, source.id.0
            ));
        }
        if minimum_frames && (end.0 - start.0) * sample_rate + 1e-6 < MIN_AUDIO_RANGE_FRAMES {
            return Err(format!(
                "{kind} braucht mindestens {} Quellframes",
                MIN_AUDIO_RANGE_FRAMES as u64
            ));
        }
    }
    Ok(())
}

fn channel(c: &ChannelSettings) -> Result<(), String> {
    if !c.gain_db.is_finite()
        || !c.trim_db.is_finite()
        || !(-12.0..=12.0).contains(&c.trim_db)
        || !c.pan.is_finite()
        || c.pan.abs() > 1.0
        || c.eq
            .iter()
            .any(|value| !value.is_finite() || !(0.0..=1.0).contains(value))
        || !c.filter.position.is_finite()
        || !(-1.0..=1.0).contains(&c.filter.position)
        || !c.filter.resonance.is_finite()
        || !(0.5..=4.0).contains(&c.filter.resonance)
        || !c.filter.crossover_hz[0].is_finite()
        || !(80.0..=500.0).contains(&c.filter.crossover_hz[0])
        || !c.filter.crossover_hz[1].is_finite()
        || !(1_500.0..=8_000.0).contains(&c.filter.crossover_hz[1])
        || !c.filter.boost_db.is_finite()
        || !(0.0..=12.0).contains(&c.filter.boost_db)
        || !c.filter.cut_db.is_finite()
        || !(-60.0..=-6.0).contains(&c.filter.cut_db)
        || !c.effect_send.is_finite()
        || !(0.0..=1.0).contains(&c.effect_send)
    {
        return Err("Kanalpegel, Panorama, EQ, Filter oder Send sind ungueltig".into());
    }
    Ok(())
}

fn validate_effect(effect: &Effect) -> Result<(), String> {
    if effect.kind != EffectKind::Compressor && effect.parameters.contains_key("sidechainTrackId") {
        return Err("Eine externe Sidechain gehoert ausschliesslich zu einem Kompressor".into());
    }
    if !effect.mix.is_finite()
        || !(0.0..=1.0).contains(&effect.mix)
        || !effect.beats.is_finite()
        || !(0.0..=8.0).contains(&effect.beats)
        || !effect.length.is_finite()
        || !(0.0..=20.0).contains(&effect.length)
        || !effect.damping.is_finite()
        || !(0.0..=1.0).contains(&effect.damping)
    {
        return Err(format!("Effekt {} hat ungueltige Parameter", effect.id.0));
    }
    if effect.kind.ist_vollsignal_insert() {
        if effect.beats != 1.0 || effect.length != 0.5 || effect.damping != 0.5 {
            return Err(format!(
                "Effekt {}: beats, length und damping sind bei dieser Art nicht belegt",
                effect.id.0
            ));
        }
        super::effekt_parameter::pruefe_effekt_parameter(effect)?;
    }
    Ok(())
}

fn root_fx_track(p: &Project, track: &Track) -> bool {
    track.deck_id.is_none()
        && matches!(track.content, TrackContent::Audio)
        && p.arrangements
            .iter()
            .find(|arrangement| arrangement.id == p.root_arrangement_id)
            .is_some_and(|root| root.track_ids.contains(&track.id))
        && !p.arrangements.iter().any(|arrangement| {
            arrangement.id != p.root_arrangement_id && arrangement.track_ids.contains(&track.id)
        })
}

/// Inserts auf einer Sequenzerspur: eine Instrumentspur — des globalen oder eines Deck-Sequenzers —, die in
/// keinem Arrangement ausser dem Hauptarrangement steht. Live rechnet sie die serielle Effektfolge der Stimme,
/// im Render derselbe `KanonischerKanal`; eine Spur in einem zweiten Arrangement bekäme im Gruppenbus je Instanz
/// eine eigene Kette.
fn stimmen_fx_track(p: &Project, track: &Track, kind: EffectKind) -> bool {
    kind.darf_auf_stimmen()
        && matches!(track.content, TrackContent::Instrument { .. })
        && !p.arrangements.iter().any(|arrangement| {
            arrangement.id != p.root_arrangement_id && arrangement.track_ids.contains(&track.id)
        })
}

/// Nur Root-Audiospuren: jede Signalquelle hat genau einen Bus. Auch inaktive
/// Kanten werden geprueft, damit Einschalten keinen latenten Kreis aktiviert.
fn validate_sidechains(p: &Project) -> Result<(), String> {
    let mut kanten = Vec::new();
    for target in &p.tracks {
        for effect in &target.channel.effects {
            if effect.kind != EffectKind::Compressor {
                continue;
            }
            let parameter = super::effekt_parameter::kompressor_parameter(effect)?;
            let Some(source_id) = parameter.sidechain_track_id else {
                continue;
            };
            let source = p
                .tracks
                .iter()
                .find(|t| t.id == source_id)
                .ok_or_else(|| format!("Sidechain-Quellspur {} fehlt", source_id.0))?;
            if !root_fx_track(p, source) || !root_fx_track(p, target) {
                return Err(
                    "Sidechain braucht ungeteilte Root-Audiospuren ohne Deckbindung".into(),
                );
            }
            kanten.push((&source.id, &target.id));
        }
    }
    if kanten.is_empty() {
        return Ok(());
    }
    let mut graph: HashMap<String, Vec<String>> = HashMap::new();
    for (source, target) in kanten {
        graph
            .entry(format!("track:{}", source.0))
            .or_default()
            .push(format!("track:{}", target.0));
    }
    for route in p.routes.iter().filter(|route| route.enabled) {
        graph
            .entry(route_key(&route.from))
            .or_default()
            .push(route_key(&route.to));
    }
    for clip in &p.clips {
        if let ClipContent::Arrangement { arrangement_id, .. } = &clip.content
            && let Some(child) = p.arrangements.iter().find(|a| &a.id == arrangement_id)
        {
            for source in &child.track_ids {
                graph
                    .entry(format!("track:{}", source.0))
                    .or_default()
                    .push(format!("track:{}", clip.track_id.0));
            }
        }
    }
    acyclic_keys(&graph, "Sidechain-Signalgraph")
        .map_err(|grund| format!("Sidechain-Signalgraph enthaelt einen Zyklus: {grund}"))
}

fn groove(g: &Groove) -> Result<(), String> {
    if !g.swing.is_finite()
        || !(0.5..=0.75).contains(&g.swing)
        || !g.humanize_ms.is_finite()
        || !(0.0..=30.0).contains(&g.humanize_ms)
        || !g.humanize_velocity.is_finite()
        || !(0.0..=0.5).contains(&g.humanize_velocity)
    {
        return Err("Grooveparameter sind ungueltig".into());
    }
    g.shuffle.as_ref().map_or(Ok(()), |s| s.validate())
}

fn note(note: &Note, tracks: &HashSet<&ObjectId>) -> Result<(), String> {
    reference(tracks, &note.track_id, "Notenspur")?;
    notenwerte(note)
}

/// Was an einer Note ohne das übrige Dokument prüfbar ist — das Urteil, das ein Blatt über sich behält
/// ([`super::notenblatt::Blattbefund`]).
pub(super) fn note_fuer_sich(note: &Note) -> Result<(), String> {
    if !note.id.valid() {
        return Err(format!("Ungueltige Objektkennung: {}", note.id.0));
    }
    notenwerte(note)
}

fn notenwerte(note: &Note) -> Result<(), String> {
    time(note.start, false)?;
    time(note.duration, true)?;
    if note.pitch > 127
        || !(1..=127).contains(&note.velocity)
        || note.release_velocity > 127
        || !(1..=4).contains(&note.ratchet)
    {
        return Err(format!(
            "Note {} hat ungueltige MIDI-Werte oder Wiederholungen",
            note.id.0
        ));
    }
    if let Some(t) = note.original_start {
        time(t, false)?;
    }
    if note
        .flam
        .is_some_and(|f| !(2..=3).contains(&f.strokes) || !(5..=60).contains(&f.ms))
    {
        return Err(format!(
            "Note {}: Ein Flam hat zwei oder drei Schlaege im Abstand von 5 bis 60 ms",
            note.id.0
        ));
    }
    if note.chance.is_some_and(|c| !(1..=99).contains(&c)) {
        return Err(format!(
            "Note {}: Eine Chance liegt zwischen 1 und 99 Prozent; ohne das Feld klingt die Note immer",
            note.id.0
        ));
    }
    if note.runde.is_some_and(|r| !r.gueltig()) {
        return Err(format!(
            "Note {}: Eine Runde heisst a von b mit a ab 1 und b hoechstens {}",
            note.id.0,
            super::Rundenwahl::HOECHSTENS
        ));
    }
    if note.silbe.is_some_and(|s| !(1..=SILBE_MAX).contains(&s)) {
        return Err(format!(
            "Note {}: Eine Silbe liegt zwischen 1 und {SILBE_MAX}",
            note.id.0
        ));
    }
    Ok(())
}

fn sequencer(
    project: &Project,
    owner: &ObjectId,
    track_ids: &[ObjectId],
    seq: &SequencerState,
) -> Result<(), String> {
    unique_references(&seq.pattern_ids, "Sequenzerpatternliste")?;
    let voices = track_ids
        .iter()
        .filter(|id| {
            project
                .tracks
                .iter()
                .any(|t| &t.id == *id && matches!(t.content, TrackContent::Instrument { .. }))
        })
        .count();
    if voices > crate::audio::MAX_STIMMEN {
        return Err(format!(
            "Ein Sequenzer darf hoechstens {} Instrumentenspuren fuehren",
            crate::audio::MAX_STIMMEN
        ));
    }
    if !seq.pattern_ids.contains(&seq.selected_pattern_id)
        || !seq.pattern_ids.contains(&seq.playing_pattern_id)
    {
        return Err("Auswahl und Wiedergabe gehoeren zum selben Sequenzer".into());
    }
    for id in &seq.pattern_ids {
        let pattern = project
            .patterns
            .iter()
            .find(|p| &p.id == id)
            .ok_or("Sequenzerpattern fehlt")?;
        if pattern.owner_id.as_ref() != Some(owner)
            || pattern
                .notes
                .befund()
                .spuren
                .iter()
                .any(|spur| !track_ids.contains(spur))
        {
            return Err(
                "Pattern und Instrumentenspuren gehoeren zum adressierten Sequenzer".into(),
            );
        }
    }
    for part in &seq.chain {
        if !seq.pattern_ids.contains(&part.pattern_id) || part.repeats == 0 {
            return Err("Patternkette hat einen ungueltigen Abschnitt".into());
        }
        // Name, Pausen und Fahrten; für Decks gilt dieselbe Stelle.
        part.check_name_and_pauses()?;
        part.check_sweeps()?;
    }
    if seq.chain_enabled && seq.chain.is_empty() {
        return Err("Aktive Patternkette braucht mindestens einen Abschnitt".into());
    }
    // Eine Folge spielt in einem Tempo.
    super::mustertempo::folge(project, seq)?;
    if !seq.tempo_bpm.is_finite()
        || !(40.0..=220.0).contains(&seq.tempo_bpm)
        || !seq.gain_db.is_finite()
    {
        return Err("Sequenzerpegel oder Tempo sind ungueltig".into());
    }
    groove(&seq.groove)?;
    // Der Mix: Tafelkennungen, Bereiche und Spuren dieses Sequenzers.
    match &seq.mix {
        Some(mix) => super::seqmix::pruefe(mix, track_ids),
        None => Ok(()),
    }
}

fn acyclic(edges: &HashMap<&ObjectId, Vec<&ObjectId>>, label: &str) -> Result<(), String> {
    // Iterative DFS keeps deeply nested documents off the call stack.
    let mut done = HashSet::new();
    for root in edges.keys() {
        if done.contains(root) {
            continue;
        }
        let mut active = HashSet::new();
        let mut stack = vec![(*root, false)];
        while let Some((id, exit)) = stack.pop() {
            if exit {
                active.remove(id);
                done.insert(id);
                continue;
            }
            if done.contains(id) {
                continue;
            }
            if !active.insert(id) {
                return Err(format!("{label} enthaelt einen Kreis bei {}", id.0));
            }
            stack.push((id, true));
            if let Some(children) = edges.get(id) {
                stack.extend(children.iter().map(|id| (*id, false)));
            }
        }
    }
    Ok(())
}

/// Wie tief die Verschachtelung unter dem tiefsten Knoten wird.
///
/// Iterativ mit Merkzettel, aus demselben Grund wie [`acyclic`]: Ein
/// beschädigtes Dokument darf den Aufrufstapel nicht sprengen. Die Kanten
/// sind zu diesem Zeitpunkt schon als kreisfrei erwiesen, sonst käme diese
/// Schleife nicht zum Ende.
fn deepest_nesting(edges: &HashMap<&ObjectId, Vec<&ObjectId>>) -> u32 {
    let mut depth: HashMap<&ObjectId, u32> = HashMap::new();
    for root in edges.keys() {
        if depth.contains_key(root) {
            continue;
        }
        let mut stack = vec![(*root, false)];
        while let Some((id, exit)) = stack.pop() {
            if exit {
                let own = edges.get(id).map_or(0, |children| {
                    children
                        .iter()
                        .map(|child| depth.get(*child).copied().unwrap_or(0) + 1)
                        .max()
                        .unwrap_or(0)
                });
                depth.insert(id, own);
                continue;
            }
            if depth.contains_key(id) {
                continue;
            }
            stack.push((id, true));
            if let Some(children) = edges.get(id) {
                stack.extend(children.iter().map(|child| (*child, false)));
            }
        }
    }
    depth.values().copied().max().unwrap_or(0)
}

fn acyclic_keys(edges: &HashMap<String, Vec<String>>, label: &str) -> Result<(), String> {
    let mut done: HashSet<&str> = HashSet::new();
    for root in edges.keys() {
        if done.contains(root.as_str()) {
            continue;
        }
        let mut active: HashSet<&str> = HashSet::new();
        let mut stack = vec![(root.as_str(), false)];
        while let Some((id, exit)) = stack.pop() {
            if exit {
                active.remove(id);
                done.insert(id);
                continue;
            }
            if done.contains(id) {
                continue;
            }
            if !active.insert(id) {
                return Err(format!("{label} enthaelt einen Kreis bei {id}"));
            }
            stack.push((id, true));
            if let Some(children) = edges.get(id) {
                stack.extend(children.iter().map(|child| (child.as_str(), false)));
            }
        }
    }
    Ok(())
}

fn route_key(port: &RoutePort) -> String {
    match port {
        RoutePort::Track(id) => format!("track:{}", id.0),
        RoutePort::Deck(id) => format!("deck:{}", id.0),
        RoutePort::GlobalSequencer(id) => format!("global:{}", id.0),
        RoutePort::Master(id) => format!("master:{}", id.0),
        RoutePort::Cue => "bus:cue".into(),
        RoutePort::Booth => "bus:booth".into(),
        RoutePort::Hardware(name) => format!("hardware:{}", name.trim()),
    }
}

pub(super) fn validate(p: &Project) -> Result<(), String> {
    // Alle Versionen ab 3 sind dasselbe Modell; welche die Datei trägt, folgt beim
    // Schreiben aus dem Inhalt (`Project::noetige_schema_version`).
    if p.schema != SCHEMA || !(SCHEMA_VERSION..=SCHEMA_VERSION_MAX).contains(&p.schema_version) {
        return Err(format!(
            "Projektformat {} Version {} wird nicht unterstuetzt",
            p.schema, p.schema_version
        ));
    }
    if p.ppq != PPQ {
        return Err("Dieses Projekt braucht 960 PPQ".into());
    }
    p.tempo.validate()?;
    if p.decks.len() != 16 {
        return Err("Das gemeinsame Projekt enthaelt die 16 stabilen Decks A bis P".into());
    }
    if p.meters.is_empty() || p.meters[0].at != MusicalTime::ZERO {
        return Err("Taktarten beginnen bei Tick 0".into());
    }
    let mut previous = None;
    for meter in &p.meters {
        time(meter.at, false)?;
        if meter.numerator == 0
            || !meter.denominator.is_power_of_two()
            || previous.is_some_and(|t| t >= meter.at)
        {
            return Err("Taktarten brauchen gueltige Brueche und aufsteigende Positionen".into());
        }
        previous = Some(meter.at);
    }
    // Platz für alle Kennungen auf einmal: Noten und Bahnpunkte sind fast alle, der Rest passt in die Reserve.
    let mut ids: HashSet<&ObjectId> = HashSet::with_capacity(
        p.patterns.iter().map(|m| m.notes.len()).sum::<usize>()
            + p.automation.iter().map(|a| a.points.len()).sum::<usize>()
            + p.clips.len()
            + 1_024,
    );
    register(&mut ids, &p.id)?;
    register(&mut ids, &p.master.id)?;
    if !p.master.drive_db.is_finite()
        || !(0.0..=24.0).contains(&p.master.drive_db)
        || p.master.limiter.level > 6
    {
        return Err("Master braucht 0 bis 24 dB Drive und Limiterstufe 0 bis 6".into());
    }
    if !p.mixer.crossfader.is_finite()
        || !(-1.0..=1.0).contains(&p.mixer.crossfader)
        || p.mixer
            .curve_value
            .is_some_and(|value| !value.is_finite() || !(0.0..=1.0).contains(&value))
        || p.mixer
            .cut_in
            .iter()
            .any(|value| !value.is_finite() || !(0.0..=0.5).contains(value))
        || !p.mixer.cue_mix.is_finite()
        || !(0.0..=1.0).contains(&p.mixer.cue_mix)
        || !p.mixer.cue_gain_db.is_finite()
        || !(-60.0..=0.0).contains(&p.mixer.cue_gain_db)
        || !p.mixer.booth_gain_db.is_finite()
        || !(-60.0..=0.0).contains(&p.mixer.booth_gain_db)
        || !p.mixer.test_tone_hz.is_finite()
        || !(20.0..=20_000.0).contains(&p.mixer.test_tone_hz)
        || !p.mixer.test_tone_gain_db.is_finite()
        || !(-60.0..=0.0).contains(&p.mixer.test_tone_gain_db)
        || p.mixer
            .sequencer_target_deck
            .is_some_and(|address| address >= 16)
    {
        return Err("Mixerparameter liegen ausserhalb ihrer gueltigen Bereiche".into());
    }
    if !(-60.0..=14.0).contains(&p.master.channel.gain_db) {
        return Err("Masterpegel braucht -60 bis +14 dB".into());
    }
    if p.sync
        .coupled_tempo_bpm
        .is_some_and(|bpm| !bpm.is_finite() || !(60.0..=200.0).contains(&bpm))
    {
        return Err("Gekoppeltes Projekttempo braucht 60 bis 200 BPM".into());
    }
    if let Some(global) = &p.global_sequencer {
        register(&mut ids, &global.id)?;
    }
    channel(&p.master.channel)?;
    for id in p
        .decks
        .iter()
        .map(|x| &x.id)
        .chain(p.sources.iter().map(|x| &x.id))
        .chain(p.tracks.iter().map(|x| &x.id))
        .chain(p.patterns.iter().map(|x| &x.id))
        .chain(p.clips.iter().map(|x| &x.id))
        .chain(p.arrangements.iter().map(|x| &x.id))
        .chain(p.routes.iter().map(|x| &x.id))
        .chain(p.automation.iter().map(|x| &x.id))
        .chain(p.analyses.iter().map(|x| &x.id))
    {
        register(&mut ids, id)?;
    }
    for deck in &p.decks {
        channel(&deck.channel)?;
        for effect in &deck.channel.effects {
            register(&mut ids, &effect.id)?;
            validate_effect(effect)?;
            if effect.kind.ist_vollsignal_insert() {
                return Err(format!(
                    "Effekt {}: Filter, Saettigung und Kompressor sind Schnitt-Inserts auf Root-Audiospuren",
                    effect.id.0
                ));
            }
        }
    }
    for track in &p.tracks {
        channel(&track.channel)?;
        for effect in &track.channel.effects {
            register(&mut ids, &effect.id)?;
            validate_effect(effect)?;
            if effect.kind.ist_vollsignal_insert()
                && !root_fx_track(p, track)
                && !stimmen_fx_track(p, track, effect.kind)
            {
                return Err(format!(
                    "Effekt {}: Dieser Effekt braucht eine nicht geteilte Root-Audiospur oder eine Sequenzerspur nur im Hauptarrangement",
                    effect.id.0
                ));
            }
        }
    }
    channel(&p.master.channel)?;
    for effect in &p.master.channel.effects {
        register(&mut ids, &effect.id)?;
        validate_effect(effect)?;
        if effect.kind.ist_vollsignal_insert() {
            return Err(format!(
                "Effekt {}: neue Schnitt-Inserts koennen nicht im Masterkanal liegen",
                effect.id.0
            ));
        }
    }
    for effect in [
        p.mixer.master_effect.as_ref(),
        p.mixer.sequencer_effect.as_ref(),
    ]
    .into_iter()
    .flatten()
    {
        register(&mut ids, &effect.id)?;
        validate_effect(effect)?;
        if effect.kind.ist_vollsignal_insert() {
            return Err(format!(
                "Effekt {}: neue Schnitt-Inserts sind keine Master- oder Sequenzer-Sends",
                effect.id.0
            ));
        }
    }
    let decks: HashSet<_> = p.decks.iter().map(|x| &x.id).collect();
    let sources: HashSet<_> = p.sources.iter().map(|x| &x.id).collect();
    let tracks: HashSet<_> = p.tracks.iter().map(|x| &x.id).collect();
    let instrument_tracks: HashSet<_> = p
        .tracks
        .iter()
        .filter(|t| matches!(t.content, TrackContent::Instrument { .. }))
        .map(|t| &t.id)
        .collect();
    let patterns: HashSet<_> = p.patterns.iter().map(|x| &x.id).collect();
    let arrangements: HashSet<_> = p.arrangements.iter().map(|x| &x.id).collect();
    let automation: HashSet<_> = p.automation.iter().map(|x| &x.id).collect();
    reference(&arrangements, &p.root_arrangement_id, "Hauptarrangement")?;
    if let Some(id) = &p.sync.master_deck_id {
        reference(&decks, id, "Sync-Master")?;
    }
    let mut addresses = HashSet::new();
    let mut claimed_tracks: HashMap<&ObjectId, &ObjectId> = HashMap::new();
    let mut claimed_patterns: HashMap<&ObjectId, &ObjectId> = HashMap::new();
    for d in &p.decks {
        if d.address >= 16 || !addresses.insert(d.address) {
            return Err("Deckadressen A bis P sind eindeutig".into());
        }
        if let Some(id) = &d.source_id {
            reference(&sources, id, "Deckquelle")?;
        }
        unique_references(&d.track_ids, "Deckspurliste")?;
        for id in &d.track_ids {
            reference(&tracks, id, "Deckspur")?;
            let track = p
                .tracks
                .iter()
                .find(|track| &track.id == id)
                .ok_or("Deckspur fehlt")?;
            if track.deck_id.as_ref() != Some(&d.id) {
                return Err("Deck und Deckspur brauchen dieselbe Zuordnung".into());
            }
            if claimed_tracks.insert(id, &d.id).is_some() {
                return Err(format!("Spur {} gehoert zu mehreren Sequenzern", id.0));
            }
        }
        if !d.transport.source_position.valid()
            || !d.transport.pitch_ratio.is_finite()
            || d.transport.pitch_ratio <= 0.0
        {
            return Err("Decktransport hat ungueltige Quellzeit oder Rate".into());
        }
        time(d.transport.musical_position, false)?;
        let deck_source = d
            .source_id
            .as_ref()
            .and_then(|id| p.sources.iter().find(|source| &source.id == id));
        if let Some(source) = deck_source {
            source_point_within(source, d.transport.source_position, "Abspielposition")?;
            source_point_within(source, d.tempo_source.anchor, "Tempoanker")?;
        }
        if let Some(range) = &d.transport.loop_range {
            if let Some(source) = deck_source {
                source_interval_within(source, range.start, range.end, true, "Deckloop")?;
            } else {
                return Err("Ein Deckloop braucht eine Deckquelle".into());
            }
        }
        if d.transport.loop_enabled && d.transport.loop_range.is_none() {
            return Err("Ein aktiver Deckloop braucht einen gueltigen Quellbereich".into());
        }
        if !d.tempo_source.anchor.valid()
            || d.tempo_source
                .bpm
                .is_some_and(|bpm| !bpm.is_finite() || !(20.0..=400.0).contains(&bpm))
            || (d.tempo_source.kind != TempoSourceKind::Auto && d.tempo_source.bpm.is_none())
        {
            return Err("Decktempo braucht eine gueltige Auto-, Manuell- oder Tap-Quelle".into());
        }
        for cue in d
            .transport
            .hotcues
            .iter()
            .flatten()
            .chain(d.transport.cue.iter())
        {
            let source = deck_source.ok_or("Eine Cueposition braucht eine Deckquelle")?;
            source_point_within(source, *cue, "Cueposition")?;
        }
        if let Some(seq) = &d.sequencer {
            sequencer(p, &d.id, &d.track_ids, seq)?;
            for id in &seq.pattern_ids {
                reference(&patterns, id, "Deckpattern")?;
                if claimed_patterns.insert(id, &d.id).is_some() {
                    return Err(format!("Pattern {} gehoert zu mehreren Sequenzern", id.0));
                }
            }
            if !seq.pattern_ids.contains(&seq.selected_pattern_id)
                || !seq.pattern_ids.contains(&seq.playing_pattern_id)
            {
                return Err(
                    "Ausgewaehltes und klingendes Pattern gehoeren zum Decksequenzer".into(),
                );
            }
            for part in &seq.chain {
                if !seq.pattern_ids.contains(&part.pattern_id) || part.repeats == 0 {
                    return Err("Patternkette hat einen ungueltigen Abschnitt".into());
                }
            }
            if !seq.tempo_bpm.is_finite() || seq.tempo_bpm <= 0.0 || !seq.gain_db.is_finite() {
                return Err("Sequenzerpegel oder Tempo sind ungueltig".into());
            }
            groove(&seq.groove)?;
        }
    }
    if let Some(global) = &p.global_sequencer {
        unique_references(&global.track_ids, "Globale Spurliste")?;
        for id in &global.track_ids {
            reference(&instrument_tracks, id, "Globale Instrumentenspur")?;
            if p.tracks.iter().any(|t| &t.id == id && t.deck_id.is_some()) {
                return Err("Globaler Sequenzer hat eigenstaendige Instrumentenspuren".into());
            }
            if claimed_tracks.insert(id, &global.id).is_some() {
                return Err(format!("Spur {} gehoert zu mehreren Sequenzern", id.0));
            }
        }
        sequencer(p, &global.id, &global.track_ids, &global.state)?;
        for id in &global.state.pattern_ids {
            reference(&patterns, id, "Globales Pattern")?;
            if claimed_patterns.insert(id, &global.id).is_some() {
                return Err(format!("Pattern {} gehoert zu mehreren Sequenzern", id.0));
            }
        }
    }
    for track in &p.tracks {
        if let Some(owner) = &track.deck_id
            && claimed_tracks.get(&track.id).copied() != Some(owner)
        {
            return Err(format!(
                "Spur {} ist ihrem Deck nicht beidseitig zugeordnet",
                track.id.0
            ));
        }
    }
    for pattern in &p.patterns {
        match (
            &pattern.owner_id,
            claimed_patterns.get(&pattern.id).copied(),
        ) {
            (Some(owner), Some(claimed)) if owner == claimed => {}
            (None, None) => {}
            (Some(_), _) => {
                return Err(format!(
                    "Pattern {} ist seinem Sequenzer nicht beidseitig zugeordnet",
                    pattern.id.0
                ));
            }
            (None, Some(_)) => {
                return Err(format!(
                    "Pattern {} hat eine Sequenzerzuordnung ohne Besitzer",
                    pattern.id.0
                ));
            }
        }
    }
    let mut source_edges = HashMap::new();
    for source in &p.sources {
        if source.location.trim().is_empty() {
            return Err(format!("Quelle {} hat keinen Speicherort", source.id.0));
        }
        if let Some(f) = &source.format
            && (f.sample_rate == 0 || f.channels == 0 || f.frames.is_some_and(|frames| frames == 0))
        {
            return Err("Quellformat braucht Abtastrate, Kanaele und positive Laenge".into());
        }
        if let Some(grid) = &source.beatgrid {
            if !grid.anchor.valid()
                || !grid.interval_seconds.is_finite()
                || grid.interval_seconds <= 0.0
                || grid.beats_per_bar == 0
            {
                return Err("Quellbeatgrid ist ungueltig".into());
            }
            source_point_within(source, grid.anchor, "Beatgridanker")?;
        }
        if source.fingerprint.as_ref().is_some_and(|fingerprint| {
            fingerprint.algorithm.trim().is_empty() || fingerprint.value.trim().is_empty()
        }) {
            return Err("Quellfingerabdruck braucht Algorithmus und Wert".into());
        }
        if let SourceOrigin::Generated { operation, .. } = &source.origin
            && operation.trim().is_empty()
        {
            return Err("Erzeugte Quelle braucht eine Operation".into());
        }
        if let SourceOrigin::Derived {
            source_ids,
            operation,
            ..
        } = &source.origin
        {
            if source_ids.is_empty() || operation.trim().is_empty() {
                return Err("Abgeleitete Quelle braucht Ursprung und Operation".into());
            }
            unique_references(source_ids, "Ursprungsquellenliste")?;
            for id in source_ids {
                reference(&sources, id, "Ursprungsquelle")?;
            }
            source_edges.insert(&source.id, source_ids.iter().collect());
        }
    }
    acyclic(&source_edges, "Quellenableitung")?;
    for track in &p.tracks {
        if let Some(id) = &track.deck_id {
            reference(&decks, id, "Spurdeck")?;
            if claimed_tracks.get(&track.id).copied() != Some(id) {
                return Err("Deck und innere Spur brauchen dieselbe Zuordnung".into());
            }
        }
        if !track.height.is_finite() || track.height <= 0.0 {
            return Err("Spurhoehe ist ungueltig".into());
        }
        if let TrackContent::Instrument { instrument } = &track.content {
            if instrument.root_note > 127
                || instrument.voice_limit == 0
                || !instrument.glide_ms.is_finite()
                || instrument.glide_ms < 0.0
            {
                return Err("Instrument hat ungueltige Stimmenparameter".into());
            }
            if let Some(id) = &instrument.sample_source_id {
                reference(&sources, id, "Instrumentquelle")?;
            }
            if let Some(value) = instrument
                .parameters
                .get(super::geraete::material::SCHNIPSEL)
                && super::geraete::material::liste(value).is_none()
            {
                return Err("Schnipselgrenzen sind eine Liste von höchstens 64 Framezahlen".into());
            }
            if let Some(value) = instrument.parameters.get("sampleAusschnitt") {
                let ausschnitt: crate::audio::SampleAusschnitt =
                    serde_json::from_value(value.clone())
                        .map_err(|e| format!("Sampler-Ausschnitt ist ungültig: {e}"))?;
                let source = p
                    .sources
                    .iter()
                    .find(|s| Some(&s.id) == instrument.sample_source_id.as_ref())
                    .ok_or("Ein Ausschnitt braucht eine Originalquelle")?;
                let ende = ausschnitt
                    .anfang
                    .checked_add(ausschnitt.laenge)
                    .ok_or("Sampler-Ausschnitt hat keine gültige Grenze")?;
                ausschnitt.pruefe(crate::ressourcen::pcm_stream::Quelleninfo {
                    abtastrate: source
                        .format
                        .as_ref()
                        .map_or(ausschnitt.abtastrate, |f| f.sample_rate),
                    kanaele: 2,
                    frames: Some(
                        source
                            .format
                            .as_ref()
                            .and_then(|f| f.frames)
                            .unwrap_or(ende),
                    ),
                })?;
            }
        }
    }
    for pattern in &p.patterns {
        time(pattern.length, true)?;
        groove(&pattern.groove)?;
        // Auch NaN liegt in keinem Bereich.
        if pattern
            .tempo_bpm
            .is_some_and(|bpm| !super::mustertempo::BEREICH.contains(&bpm))
        {
            return Err("Das eigene Tempo eines Musters liegt zwischen 40 und 220 BPM".into());
        }
        if let Some(owner) = &pattern.owner_id
            && !decks.contains(owner)
            && p.global_sequencer.as_ref().is_none_or(|s| &s.id != owner)
        {
            return Err("Patternbesitzer fehlt".into());
        }
        // Was ein Blatt über sich selbst weiß, prüft es einmal. Jedes Mal geprüft wird, was vom übrigen Dokument
        // abhängt: die Spuren, das Musterende und dass jede Kennung projektweit nur einmal vorkommt.
        let befund = pattern.notes.befund();
        let traegt = befund.gueltig
            && befund.spaetester.is_none_or(|t| t < pattern.length)
            && befund
                .spuren
                .iter()
                .all(|spur| instrument_tracks.contains(spur));
        for n in &pattern.notes {
            if traegt {
                eindeutig(&mut ids, &n.id)?;
                continue;
            }
            register(&mut ids, &n.id)?;
            note(n, &instrument_tracks)?;
            if n.start >= pattern.length {
                return Err("Noteneinsatz liegt hinter dem Patternende".into());
            }
        }
        unique_references(&pattern.automation_ids, "Patternautomationsliste")?;
        for id in &pattern.automation_ids {
            reference(&automation, id, "Patternautomation")?;
        }
    }
    if p.clips.len() > MAX_CLIPS {
        return Err(format!(
            "Ein Projekt fasst hoechstens {MAX_CLIPS} Clips; dieses hat {}",
            p.clips.len()
        ));
    }
    let mut arrangement_edges = HashMap::new();
    for a in &p.arrangements {
        time(a.length, false)?;
        if a.track_ids.len() > MAX_TRACKS_PER_ARRANGEMENT {
            return Err(format!(
                "Arrangement {} traegt {} Spuren; hoechstens {MAX_TRACKS_PER_ARRANGEMENT} sind erlaubt",
                a.id.0,
                a.track_ids.len()
            ));
        }
        unique_references(&a.track_ids, "Arrangementspurliste")?;
        for id in &a.track_ids {
            reference(&tracks, id, "Arrangementspur")?;
        }
        for marker in &a.markers {
            register(&mut ids, &marker.id)?;
            time(marker.at, false)?;
            if marker.at > a.length {
                return Err("Marker liegt hinter dem Arrangementende".into());
            }
        }
        for region in &a.regions {
            register(&mut ids, &region.id)?;
            time(region.start, false)?;
            time(region.end, true)?;
            if region.start >= region.end || region.end > a.length {
                return Err("Region braucht Anfang vor Ende".into());
            }
        }
    }
    for clip in &p.clips {
        if clip.color.is_some_and(|farbe| farbe >= 8) {
            return Err("Clipfarbe muss zwischen 0 und 7 liegen oder fehlen".into());
        }
        reference(&arrangements, &clip.arrangement_id, "Cliparrangement")?;
        reference(&tracks, &clip.track_id, "Clipspur")?;
        let arrangement = p
            .arrangements
            .iter()
            .find(|a| a.id == clip.arrangement_id)
            .ok_or("Cliparrangement fehlt")?;
        if !arrangement.track_ids.contains(&clip.track_id) {
            return Err("Clipspur gehoert nicht zum Arrangement".into());
        }
        time(clip.start, false)?;
        time(clip.duration, true)?;
        if clip.start.quarters() + clip.duration.quarters() > arrangement.length.quarters() + 1e-9 {
            return Err("Cliplage liegt hinter dem Arrangementende".into());
        }
        time(clip.fades.fade_in, false)?;
        time(clip.fades.fade_out, false)?;
        if clip.fades.fade_in.quarters() + clip.fades.fade_out.quarters()
            > clip.duration.quarters() + 1e-12
        {
            return Err("Ein- und Ausblendung sind zusammen laenger als der Clip".into());
        }
        if !clip.gain_db.is_finite()
            || !clip.offset_ms.is_finite()
            || !clip.pitch_semitones.is_finite()
            || !clip.fades.minimum_ms.is_finite()
            || clip.fades.minimum_ms < 0.0
        {
            return Err("Clippegel, Zeitlage, Tonhoehe oder Kantenhuelle sind ungueltig".into());
        }
        let track = p
            .tracks
            .iter()
            .find(|track| track.id == clip.track_id)
            .ok_or("Clipspur fehlt")?;
        let role_matches = matches!(
            (&clip.content, &track.content),
            (ClipContent::Audio { .. }, TrackContent::Audio)
                | (ClipContent::Arrangement { .. }, TrackContent::Audio)
                | (ClipContent::Pattern { .. }, TrackContent::Instrument { .. })
                | (ClipContent::Automation { .. }, TrackContent::Automation)
        );
        if !role_matches {
            return Err(format!(
                "Clip {} passt nicht zur Inhaltsrolle seiner Spur",
                clip.id.0
            ));
        }
        match &clip.content {
            ClipContent::Audio {
                source_id,
                source_start,
                source_duration,
                warp,
            } => {
                reference(&sources, source_id, "Audioquelle")?;
                if !source_start.valid()
                    || !source_duration.valid()
                    || source_duration.0 <= 0.0
                    || !warp.ratio.is_finite()
                    || warp.ratio <= 0.0
                {
                    return Err("Audioausschnitt oder Dehnung sind ungueltig".into());
                }
                let source = p
                    .sources
                    .iter()
                    .find(|source| &source.id == source_id)
                    .ok_or("Audioquelle fehlt")?;
                let source_end = SourceTime(source_start.0 + source_duration.0);
                // Die Länge einer importierten Datei ist ein Messwert, kein Vertrag. Die
                // Fläche rastet einen abgelegten Titel auf das nächste Sechzehntel (bis zu einen
                // halben Rasterschritt über das Dateiende) und lässt mit „Trotzdem ersetzen“
                // ausdrücklich Clips stehen, die über eine kürzere Ersatzdatei reichen; dort
                // klingt Stille.
                if !matches!(source.origin, SourceOrigin::Imported) {
                    source_interval_within(
                        source,
                        *source_start,
                        source_end,
                        true,
                        "Audioausschnitt",
                    )?;
                }
                if let Some(context) = &warp.context {
                    context.pruefe_struktur()?;
                    if warp.enabled {
                        context.takt_an_quelle(source_start.0)?;
                        context.takt_an_quelle(source_end.0)?;
                    }
                    if let Some(format) = &source.format
                        && let Some(frames) = format.frames
                    {
                        let ende = context.punkte.last().ok_or("Warpkontext fehlt")?.quelle_s;
                        if ende > frames as f64 / f64::from(format.sample_rate) + 1e-10 {
                            return Err(
                                "Warpkontext liegt hinter dem Ende der Originalquelle".into()
                            );
                        }
                    }
                }
                let mut previous = None;
                for marker in &warp.markers {
                    register(&mut ids, &marker.id)?;
                    time(marker.position, false)?;
                    if !marker.source.valid()
                        || (warp.enabled
                            && (marker.source.0 < source_start.0 || marker.source.0 > source_end.0))
                        || marker.position > clip.duration
                        || previous
                            .is_some_and(|(s, t)| s >= marker.source.0 || t >= marker.position)
                    {
                        return Err(
                            "Warpmarker liegen im Clip und steigen in Quellzeit und musikalischer Zeit"
                                .into(),
                        );
                    }
                    previous = Some((marker.source.0, marker.position));
                }
            }
            ClipContent::Pattern {
                pattern_id,
                offset,
                loop_length,
                phase,
            } => {
                reference(&patterns, pattern_id, "Clippattern")?;
                time(*offset, false)?;
                if let Some(length) = loop_length {
                    time(*length, true)?;
                }
                let pattern = p
                    .patterns
                    .iter()
                    .find(|pattern| &pattern.id == pattern_id)
                    .ok_or("Clippattern fehlt")?;
                time(*phase, false)?;
                let window = loop_length.unwrap_or(MusicalTime::from_quarters(
                    pattern.length.quarters() - offset.quarters(),
                )?);
                if *phase >= window || (loop_length.is_none() && *phase != MusicalTime::ZERO) {
                    return Err("Patternphase liegt außerhalb der Loopsektion".into());
                }
                if *offset >= pattern.length {
                    return Err("Patternoffset liegt hinter dem Patternende".into());
                }
                if loop_length.is_some_and(|length| {
                    offset.quarters() + length.quarters() > pattern.length.quarters() + 1e-12
                }) {
                    return Err("Patternloop liegt hinter dem Patternende".into());
                }
                let owner = track.deck_id.as_ref().or_else(|| {
                    p.global_sequencer
                        .as_ref()
                        .filter(|g| g.track_ids.contains(&track.id))
                        .map(|g| &g.id)
                });
                if pattern.owner_id.as_ref() != owner {
                    return Err("Clippattern gehoert zu einem anderen Deck oder Sequenzer".into());
                }
            }
            ClipContent::Arrangement {
                arrangement_id,
                offset,
                repeats,
            } => {
                reference(&arrangements, arrangement_id, "Unterarrangement")?;
                time(*offset, false)?;
                if *repeats == 0 {
                    return Err("Unterarrangement braucht mindestens eine Wiederholung".into());
                }
                let nested = p
                    .arrangements
                    .iter()
                    .find(|arrangement| &arrangement.id == arrangement_id)
                    .ok_or("Unterarrangement fehlt")?;
                if *offset >= nested.length
                    || clip.duration.quarters()
                        > nested.length.quarters() * f64::from(*repeats) + 1e-9
                {
                    return Err(
                        "Unterarrangementoffset oder Wiederholungslaenge ist ungueltig".into(),
                    );
                }
                arrangement_edges
                    .entry(&clip.arrangement_id)
                    .or_insert_with(Vec::new)
                    .push(arrangement_id);
            }
            ClipContent::Automation {
                automation_id,
                offset,
            } => {
                reference(&automation, automation_id, "Clipautomation")?;
                time(*offset, false)?;
                super::planung::zeit_addieren(*offset, clip.duration).map_err(|_| {
                    "Automationsquellfenster liegt ausserhalb des Projektbereichs".to_string()
                })?;
            }
        }
        for process in &clip.processing {
            register(&mut ids, &process.id)?;
            if let Some(id) = &process.result_source_id {
                reference(&sources, id, "Bearbeitete Quelle")?;
            }
            if let Some(range) = &process.source_range {
                source_range(range)?;
                if let ClipContent::Audio {
                    source_id,
                    source_start,
                    source_duration,
                    ..
                } = &clip.content
                {
                    let source = p
                        .sources
                        .iter()
                        .find(|source| &source.id == source_id)
                        .ok_or("Bearbeitungsquelle fehlt")?;
                    source_interval_within(
                        source,
                        range.start,
                        range.end,
                        false,
                        "Bearbeitungsbereich",
                    )?;
                    if range.start.0 < source_start.0
                        || range.end.0 > source_start.0 + source_duration.0
                    {
                        return Err(
                            "Bearbeitungsbereich liegt ausserhalb des Audioausschnitts".into()
                        );
                    }
                }
            }
            if let Some([lo, hi]) = process.frequency_range_hz
                && (!lo.is_finite() || !hi.is_finite() || lo < 0.0 || lo >= hi)
            {
                return Err("Frequenzauswahl ist ungueltig".into());
            }
        }
    }
    acyclic(&arrangement_edges, "Arrangement")?;
    // Ein Abschnitt, in den man hineingehen kann, hat eine Spur. Ein
    // Unterarrangement ohne jede Spur sieht in der Fläche aus wie ein Clip, kann aber
    // nichts tragen — das ist der Rest einer halben Bearbeitung, kein Zustand, den ein
    // Dokument führen soll.
    for nested_id in arrangement_edges.values().flatten() {
        let nested = p
            .arrangements
            .iter()
            .find(|arrangement| &arrangement.id == *nested_id)
            .ok_or("Unterarrangement fehlt")?;
        if nested.track_ids.is_empty() {
            return Err(format!(
                "Unterarrangement {} ist leer; es braucht mindestens eine Spur",
                nested.id.0
            ));
        }
    }
    let tiefe = deepest_nesting(&arrangement_edges);
    if tiefe > MAX_NESTING_DEPTH {
        return Err(format!(
            "Arrangements liegen {tiefe} Ebenen tief ineinander; hoechstens {MAX_NESTING_DEPTH} sind erlaubt"
        ));
    }
    let mut route_edges = HashMap::new();
    let port = |port: &RoutePort| -> Result<(), String> {
        match port {
            RoutePort::Track(id) => reference(&tracks, id, "Routingspur"),
            RoutePort::Deck(id) => reference(&decks, id, "Routingdeck"),
            RoutePort::GlobalSequencer(id)
                if p.global_sequencer.as_ref().is_none_or(|s| &s.id != id) =>
            {
                Err("Globaler Routingsequenzer fehlt".into())
            }
            RoutePort::Master(id) if *id != p.master.id => Err("Routingmaster fehlt".into()),
            RoutePort::Hardware(name) if name.trim().is_empty() => {
                Err("Hardwareausgang fehlt".into())
            }
            _ => Ok(()),
        }
    };
    for route in &p.routes {
        port(&route.from)?;
        port(&route.to)?;
        if !route.gain_db.is_finite() {
            return Err("Routingpegel ist ungueltig".into());
        }
        if route.enabled {
            route_edges
                .entry(route_key(&route.from))
                .or_insert_with(Vec::new)
                .push(route_key(&route.to));
        }
    }
    acyclic_keys(&route_edges, "Routing")?;
    for analysis in &p.analyses {
        unique_references(&analysis.source_ids, "Analysequellenliste")?;
        unique_references(&analysis.result_source_ids, "Analyseergebnisliste")?;
        for id in analysis
            .source_ids
            .iter()
            .chain(&analysis.result_source_ids)
        {
            reference(&sources, id, "Analysequelle")?;
        }
        for region in &analysis.source_regions {
            source_range(region)?;
            if analysis.source_ids.len() == 1 {
                let source = p
                    .sources
                    .iter()
                    .find(|source| source.id == analysis.source_ids[0])
                    .ok_or("Analysequelle fehlt")?;
                source_interval_within(source, region.start, region.end, false, "Analysebereich")?;
            }
        }
        for n in &analysis.note_candidates {
            register(&mut ids, &n.id)?;
            note(n, &instrument_tracks)?;
        }
        if analysis
            .confidence
            .is_some_and(|v| !v.is_finite() || !(0.0..=1.0).contains(&v))
        {
            return Err("Analysezuversicht ist ungueltig".into());
        }
    }
    // Eindeutig sein muss es dort, wo zwei Bahnen um denselben Wert stritten:
    // projektweit unter den freien Bahnen, aber nur je Muster unter den Bahnen, die
    // ein Muster ueber `automation_ids` besitzt. Die klingen nur im Fenster ihres
    // Musters, und der Sequenzer-Import legt je Musterplatz eine Rampe auf dasselbe
    // Ziel an (acht je Sequenzer).
    let automationsziel = |lane: &AutomationLane| {
        (
            lane.target_id.0.clone(),
            lane.effect_id.as_ref().map(|id| id.0.clone()),
            lane.parameter.clone(),
        )
    };
    let bahnen: HashMap<&ObjectId, &AutomationLane> =
        p.automation.iter().map(|lane| (&lane.id, lane)).collect();
    let mut musterbahnen = HashSet::new();
    for pattern in &p.patterns {
        let mut im_muster = HashSet::new();
        // Eingeschaltete Gerätebahnen dieses Musters: so viele, wie die Fahrtenbank Plätze hat.
        let mut geraetebahnen = 0usize;
        // Und die Bahnen auf Effektregler von Sequenzerspuren, eine zweite Bank gleicher Größe.
        let mut effektbahnen = 0usize;
        for id in &pattern.automation_ids {
            musterbahnen.insert(id);
            if let Some(lane) = bahnen.get(id)
                && !im_muster.insert(automationsziel(lane))
            {
                return Err(
                    "Automationsziele (Spur, Effekt und Parameter) muessen je Muster eindeutig sein"
                        .into(),
                );
            }
            if let Some(lane) = bahnen.get(id)
                && lane.enabled
                && lane.effect_id.is_none()
                && super::planung::ist_geraeteregler(&lane.parameter)
            {
                geraetebahnen += 1;
            }
            if let Some(lane) = bahnen.get(id)
                && lane.enabled
                && lane.effect_id.is_some()
                && p.tracks.iter().any(|t| {
                    t.id == lane.target_id && matches!(t.content, TrackContent::Instrument { .. })
                })
            {
                effektbahnen += 1;
            }
        }
        if effektbahnen > super::planung::FAHRT_BAHNEN_JE_MUSTER_MAX {
            return Err(format!(
                "Muster {} traegt {effektbahnen} eingeschaltete Effektbahnen; hoechstens {} sind erlaubt",
                pattern.id.0,
                super::planung::FAHRT_BAHNEN_JE_MUSTER_MAX
            ));
        }
        if geraetebahnen > super::planung::FAHRT_BAHNEN_JE_MUSTER_MAX {
            return Err(format!(
                "Muster {} traegt {geraetebahnen} eingeschaltete Geraetebahnen; hoechstens {} sind erlaubt",
                pattern.id.0,
                super::planung::FAHRT_BAHNEN_JE_MUSTER_MAX
            ));
        }
    }
    let mut automation_schluessel = HashSet::new();
    for lane in &p.automation {
        if !ids.contains(&lane.target_id) || lane.parameter.trim().is_empty() {
            return Err("Automation braucht vorhandenes Ziel und Parameter".into());
        }
        if !musterbahnen.contains(&lane.id) && !automation_schluessel.insert(automationsziel(lane))
        {
            return Err(
                "Automationsziele (Spur, Effekt und Parameter) muessen eindeutig sein".into(),
            );
        }
        let bereich = if let Some(effect_id) = &lane.effect_id {
            let Some(track) = p.tracks.iter().find(|track| track.id == lane.target_id) else {
                return Err(format!(
                    "Effektautomation {} hat keine Besitzer-Spur {}",
                    lane.id.0, lane.target_id.0
                ));
            };
            let ist_root_audio = p
                .arrangements
                .iter()
                .find(|arrangement| arrangement.id == p.root_arrangement_id)
                .is_some_and(|root| root.track_ids.contains(&lane.target_id))
                && track.deck_id.is_none()
                && matches!(&track.content, TrackContent::Audio);
            // Eine Sequenzerspur fährt ihre Effekte wie ihre Geräteregler: als Strecken je Muster.
            let ist_stimme = matches!(track.content, TrackContent::Instrument { .. });
            if !ist_root_audio && !ist_stimme {
                return Err(format!(
                    "Effektautomation {} braucht eine Root-Audiospur im Hauptarrangement oder eine Sequenzerspur",
                    lane.id.0
                ));
            }
            if ist_stimme && lane.points.len() > super::planung::FAHRT_PUNKTE_MAX {
                return Err(format!(
                    "Effektbahn {} hat {} Punkte; hoechstens {} sind erlaubt",
                    lane.id.0,
                    lane.points.len(),
                    super::planung::FAHRT_PUNKTE_MAX
                ));
            }
            if ist_stimme && lane.rhythmus.is_some() {
                return Err(format!(
                    "Effektbahn {}: Einen Rhythmus gibt es nur auf Schnittspuren; auf der Sequenzerspur macht das ein Takttor",
                    lane.id.0
                ));
            }
            let arrangement_uses = p
                .arrangements
                .iter()
                .filter(|arrangement| arrangement.track_ids.contains(&lane.target_id))
                .count();
            if arrangement_uses > 1 {
                return Err(format!(
                    "Effektautomation {} zielt auf eine Spur, die in mehreren Arrangements geteilt wird",
                    lane.id.0
                ));
            }
            let effekte: Vec<_> = track
                .channel
                .effects
                .iter()
                .filter(|effect| &effect.id == effect_id)
                .collect();
            if effekte.len() != 1 {
                return Err(format!(
                    "Effektautomation {} braucht genau einen Effekt {} an Spur {}",
                    lane.id.0, effect_id.0, lane.target_id.0
                ));
            }
            if lane.parameter == "damping"
                && !matches!(effekte[0].kind, EffectKind::Echo | EffectKind::Hall)
            {
                return Err(format!(
                    "Effektautomation {}: damping gibt es nur bei Echo und Hall",
                    lane.id.0
                ));
            }
            Some(super::effekt_parameter::automationsbereich(effekte[0].kind, &lane.parameter)
                .ok_or_else(|| format!("Effektautomation {} erlaubt nur mix oder damping oder passende Klangparameter der Effektart", lane.id.0))?)
        } else if super::planung::ist_geraeteregler(&lane.parameter) {
            // Ein Geräteregler: höchstens 2048 Punkte, Werte in der Tafel der Gerätestimme auf der Zielspur. Kennt die
            // Spur den Regler nicht, bleibt die Bahn gültig und wirkungslos (Hinweis bei der Bindung).
            if lane.points.len() > super::planung::FAHRT_PUNKTE_MAX {
                return Err(format!(
                    "Geraetebahn {} hat {} Punkte; hoechstens {} sind erlaubt",
                    lane.id.0,
                    lane.points.len(),
                    super::planung::FAHRT_PUNKTE_MAX
                ));
            }
            p.tracks
                .iter()
                .find(|track| track.id == lane.target_id)
                .map_or_else(
                    // Ohne Spur bleibt nur der Clubfilter des Sequenzers.
                    || crate::audio::clubfahrt_bereich(&lane.parameter),
                    |track| super::planung::geraetebereich(track, &lane.parameter),
                )
        } else {
            match lane.parameter.as_str() {
                "spurPegel" => Some((0.0, 1.0)),
                "filter" => Some((-1.0, 1.0)),
                _ => None,
            }
        };
        let mut previous = None;
        for point in &lane.points {
            register(&mut ids, &point.id)?;
            time(point.at, false)?;
            if !point.value.is_finite()
                || bereich.is_some_and(|(min, max)| !(min..=max).contains(&point.value))
                || previous.is_some_and(|t| t >= point.at)
            {
                return Err(
                    "Automationspunkte brauchen aufsteigende Zeiten und Werte im Parameterbereich"
                        .into(),
                );
            }
            previous = Some(point.at);
        }
        if let Some(rhythmus) = &lane.rhythmus {
            let periode = rhythmus.periode.quarters();
            let bereich = if lane.effect_id.is_some() {
                bereich
            } else {
                match lane.parameter.as_str() {
                    "spurPegel" => Some((0.0, 1.0)),
                    "filter" => Some((-1.0, 1.0)),
                    _ => None,
                }
            };
            let Some((min, max)) = bereich else {
                return Err(format!(
                    "Rhythmusautomation {} braucht einen festen Parameterbereich",
                    lane.id.0
                ));
            };
            if !periode.is_finite()
                || !(0.25..=256.0).contains(&periode)
                || !rhythmus.tiefe.is_finite()
                || !(0.0..=1.0).contains(&rhythmus.tiefe)
                || !rhythmus.phase.is_finite()
                || !(0.0..1.0).contains(&rhythmus.phase)
            {
                return Err(format!(
                    "Rhythmusautomation {} braucht einen festen Parameterbereich, Periode 1/4 bis 256 Beats, Tiefe 0 bis 1 und Phase unter 1",
                    lane.id.0
                ));
            }
            if lane.points.is_empty() {
                return Err(format!(
                    "Rhythmusautomation {} braucht mindestens einen Basisstützpunkt",
                    lane.id.0
                ));
            }
            if lane
                .points
                .iter()
                .any(|point| !(min..=max).contains(&point.value))
            {
                return Err(format!(
                    "Rhythmusautomation {} hat einen Basiswert ausserhalb des Parameterbereichs",
                    lane.id.0
                ));
            }
        }
    }
    validate_sidechains(p)?;
    // Klang je Muster: Werte in der Tafel der Zielspur, Pegel in -60 bis 0 dB.
    super::geraete::musterklang::pruefen(p)?;
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Jeder Vollsignal-Insert: alle stehen auch auf Sequenzerspuren.
    fn inserts() -> impl Iterator<Item = EffectKind> {
        [
            EffectKind::Filter,
            EffectKind::Saturation,
            EffectKind::Compressor,
            EffectKind::DistortionChain,
            EffectKind::Movement,
            EffectKind::Gate,
        ]
        .into_iter()
        .chain(spureffekte::tafelarten().map(|(_, kind)| kind))
    }
    use serde_json::json;

    fn audio_project() -> Project {
        migration::migrate(
            &json!({
                "v": 2,
                "tempo": 120.0,
                "spuren": 1,
                "clips": [{
                    "id": "audio",
                    "pfad": "source.wav",
                    "spur": 0,
                    "startTakt": 0.0,
                    "laengeTakte": 1.0
                }]
            }),
            "validation-audio",
        )
        .unwrap()
    }

    fn project_b() -> (Project, ObjectId, ObjectId) {
        let mut p = audio_project();
        let target = p.arrangements[0].track_ids[0].clone();
        let mut source = p.tracks.iter().find(|t| t.id == target).unwrap().clone();
        source.id = ObjectId("track:key".into());
        source.channel = ChannelSettings::default();
        let source_id = source.id.clone();
        p.arrangements[0].track_ids.push(source.id.clone());
        p.tracks.push(source);
        let mut parameters = effekt_parameter::default_effekt_parameter(EffectKind::Compressor);
        parameters.insert("sidechainTrackId".into(), json!(source_id));
        p.tracks
            .iter_mut()
            .find(|t| t.id == target)
            .unwrap()
            .channel
            .effects
            .push(Effect {
                id: ObjectId("fx:validation".into()),
                kind: EffectKind::Compressor,
                enabled: true,
                bypassed: false,
                mix: 1.0,
                beats: 1.0,
                length: 0.5,
                damping: 0.5,
                parameters,
            });
        (p, target, source_id)
    }

    #[test]
    fn sidechain_verweigert_fehlende_quelle_selbstbezug_und_inaktive_kreise() {
        let (p, target, source) = project_b();
        p.validate().unwrap();
        for id in [ObjectId("track:fehlt".into()), target.clone()] {
            let mut defekt = p.clone();
            defekt
                .tracks
                .iter_mut()
                .find(|t| t.id == target)
                .unwrap()
                .channel
                .effects[0]
                .parameters
                .insert("sidechainTrackId".into(), json!(id));
            assert!(defekt.validate().unwrap_err().contains("Sidechain"));
        }
        let mut kreis = p.clone();
        let mut effect = kreis
            .tracks
            .iter()
            .find(|t| t.id == target)
            .unwrap()
            .channel
            .effects[0]
            .clone();
        effect.id = ObjectId("fx:kreis".into());
        effect.enabled = false;
        effect.bypassed = true;
        effect.mix = 0.0;
        effect
            .parameters
            .insert("sidechainTrackId".into(), json!(target));
        kreis
            .tracks
            .iter_mut()
            .find(|t| t.id == source)
            .unwrap()
            .channel
            .effects
            .push(effect);
        assert!(kreis.validate().unwrap_err().contains("Zyklus"));
        assert!(crate::schnitt::gruppenbus::Gruppenbus::neu(&kreis, 48_000, vec![], &[]).is_err());
        let mut route_kreis = p;
        route_kreis.routes.push(Route {
            id: ObjectId("route:kreis".into()),
            from: RoutePort::Track(target),
            to: RoutePort::Track(source),
            gain_db: 0.0,
            enabled: true,
            pre_fader: false,
        });
        assert!(route_kreis.validate().unwrap_err().contains("Zyklus"));
    }

    #[test]
    fn sidechain_quelle_braucht_eine_ungeteilte_root_audiospur() {
        let (p, _, source) = project_b();
        let mut geteilt = p.clone();
        let mut innen = geteilt.arrangements[0].clone();
        innen.id = ObjectId("arr:geteilt".into());
        innen.track_ids = vec![source.clone()];
        geteilt.arrangements.push(innen);
        assert!(geteilt.validate().unwrap_err().contains("Sidechain"));
        let mut instrument = p;
        instrument
            .tracks
            .iter_mut()
            .find(|t| t.id == source)
            .unwrap()
            .content = TrackContent::Automation;
        assert!(instrument.validate().unwrap_err().contains("Sidechain"));
    }

    #[test]
    fn klangbahnen_pruefen_jede_skala_effektart_und_eindeutigkeit_je_muster() {
        for (kind, parameter) in [
            (EffectKind::Filter, "cutoffHz"),
            (EffectKind::Filter, "resonanceQ"),
            (EffectKind::Saturation, "driveDb"),
            (EffectKind::Compressor, "thresholdDbfs"),
            (EffectKind::Compressor, "ratio"),
            (EffectKind::Compressor, "attackMs"),
            (EffectKind::Compressor, "releaseMs"),
            (EffectKind::Compressor, "kneeDb"),
            (EffectKind::Compressor, "makeupDb"),
            (EffectKind::DistortionChain, "splitHz"),
            (EffectKind::DistortionChain, "bodyDb"),
            (EffectKind::DistortionChain, "biteHz"),
            (EffectKind::DistortionChain, "distortionDb"),
            (EffectKind::DistortionChain, "hardness"),
            (EffectKind::DistortionChain, "asymmetry"),
            (EffectKind::DistortionChain, "toneHz"),
            (EffectKind::DistortionChain, "tightness"),
            (EffectKind::Movement, "rateHz"),
            (EffectKind::Movement, "depth"),
            (EffectKind::Movement, "width"),
            (EffectKind::Movement, "color"),
        ]
        .into_iter()
        .chain(spureffekte::tafelarten().flat_map(|(tafel, kind)| {
            tafel
                .regler
                .iter()
                .filter(|r| r.art.faehrt())
                .map(move |r| (kind, r.name))
        })) {
            let (mut p, target, _) = project_b();
            let effect = &mut p
                .tracks
                .iter_mut()
                .find(|t| t.id == target)
                .unwrap()
                .channel
                .effects[0];
            effect.kind = kind;
            effect.parameters = effekt_parameter::default_effekt_parameter(kind);
            let effect_id = effect.id.clone();
            let (min, max) = effekt_parameter::automationsbereich(kind, parameter).unwrap();
            p.automation.push(AutomationLane {
                id: ObjectId("auto:lv4".into()),
                target_id: target,
                effect_id: Some(effect_id),
                parameter: parameter.into(),
                enabled: true,
                mode: AutomationMode::Read,
                points: vec![AutomationPoint {
                    id: ObjectId("auto:probe:p".into()),
                    at: MusicalTime::ZERO,
                    value: min,
                    curve: "linear".into(),
                }],
                rhythmus: None,
            });
            for value in [min, max] {
                p.automation[0].points[0].value = value;
                p.validate().unwrap();
            }
            for value in [min - 0.01, max + 0.01, f64::NAN] {
                p.automation[0].points[0].value = value;
                assert!(
                    p.validate().unwrap_err().contains("Parameterbereich"),
                    "{parameter}"
                );
            }
            p.automation[0].points[0].value = min;
            let mut zweite = p.automation[0].clone();
            zweite.id = ObjectId("auto:probe:zweite".into());
            zweite.points[0].id = ObjectId("auto:probe:zweite:p".into());
            p.automation.push(zweite);
            assert!(p.validate().unwrap_err().contains("eindeutig"));
            p.patterns = (0..2)
                .map(|i| Pattern {
                    id: ObjectId(format!("pattern:probe:{i}")),
                    name: "LV4".into(),
                    owner_id: None,
                    length: MusicalTime::ticks(3840),
                    notes: Default::default(),
                    groove: Groove::default(),
                    automation_ids: vec![p.automation[i].id.clone()],
                    tempo_bpm: None,
                })
                .collect();
            p.validate()
                .expect("dasselbe Klangziel ist in zwei Mustern erlaubt");
            p.patterns[0]
                .automation_ids
                .push(p.automation[1].id.clone());
            assert!(p.validate().unwrap_err().contains("je Muster"));
            p.patterns.clear();
            p.automation.truncate(1);
            let target = p.automation[0].target_id.clone();
            p.tracks
                .iter_mut()
                .find(|t| t.id == target)
                .unwrap()
                .channel
                .effects[0]
                .kind = EffectKind::Echo;
            assert!(p.validate().is_err(), "{parameter} passt nicht zu Echo");
        }
    }

    fn sequencer_project() -> Project {
        migration::migrate(
            &json!({
                "decks": [{
                    "deck": "c",
                    "inhalt": "sequenzer",
                    "sequenzer": { "bpm": 140.0, "muster": [[true]] }
                }]
            }),
            "validation-sequencer",
        )
        .unwrap()
    }

    #[test]
    fn project_validation_requires_unique_bidirectional_ownership_and_velocity() {
        let project = sequencer_project();
        let mut duplicate = project.clone();
        let track = duplicate.decks[2].track_ids[0].clone();
        duplicate.decks[2].track_ids.push(track);
        assert!(duplicate.validate().unwrap_err().contains("mehrfach"));

        let mut one_sided = project.clone();
        let mut unlisted = one_sided.tracks[0].clone();
        unlisted.id = ObjectId("track:unlisted-deck-voice".into());
        one_sided.tracks.push(unlisted);
        assert!(one_sided.validate().unwrap_err().contains("beidseitig"));

        let mut duplicate_pattern = project.clone();
        let pattern = duplicate_pattern.decks[2]
            .sequencer
            .as_ref()
            .unwrap()
            .pattern_ids[0]
            .clone();
        duplicate_pattern.decks[2]
            .sequencer
            .as_mut()
            .unwrap()
            .pattern_ids
            .push(pattern);
        assert!(
            duplicate_pattern
                .validate()
                .unwrap_err()
                .contains("mehrfach")
        );

        let mut unlisted_pattern = project.clone();
        let mut pattern = unlisted_pattern.patterns[0].clone();
        pattern.id = ObjectId("pattern:unlisted".into());
        for (index, note) in pattern.notes.iter_mut().enumerate() {
            note.id = ObjectId(format!("note:unlisted:{index}"));
        }
        unlisted_pattern.patterns.push(pattern);
        assert!(
            unlisted_pattern
                .validate()
                .unwrap_err()
                .contains("beidseitig")
        );

        let mut silent_note = project;
        silent_note.patterns[0].notes[0].velocity = 0;
        assert!(silent_note.validate().unwrap_err().contains("MIDI"));
    }

    #[test]
    fn project_validation_rejects_derived_source_cycles() {
        let mut project = Project::with_id(ObjectId("project:source-cycle".into()), "Cycle".into());
        let a = ObjectId("source:a".into());
        let b = ObjectId("source:b".into());
        project.sources.push(Source {
            id: a.clone(),
            name: "A".into(),
            location: "a.wav".into(),
            previous_locations: Vec::new(),
            format: None,
            fingerprint: None,
            beatgrid: None,
            origin: SourceOrigin::Derived {
                source_ids: vec![b.clone()],
                operation: "bounce".into(),
                parameters: Parameters::new(),
                provider: None,
            },
        });
        project.sources.push(Source {
            id: b,
            name: "B".into(),
            location: "b.wav".into(),
            previous_locations: Vec::new(),
            format: None,
            fingerprint: None,
            beatgrid: None,
            origin: SourceOrigin::Derived {
                source_ids: vec![a],
                operation: "freeze".into(),
                parameters: Parameters::new(),
                provider: None,
            },
        });
        assert!(project.validate().unwrap_err().contains("Kreis"));
    }

    #[test]
    fn project_validation_bounds_source_ranges_warp_and_fades() {
        let mut project = audio_project();
        project.sources[0].format = Some(SourceFormat {
            sample_rate: 48_000,
            channels: 2,
            frames: Some(96_000),
        });
        project.validate().unwrap();

        let mut short = project.clone();
        if let ClipContent::Audio {
            source_duration, ..
        } = &mut short.clips[0].content
        {
            *source_duration = SourceTime(511.0 / 48_000.0);
        }
        let mut beyond = project.clone();
        if let ClipContent::Audio { source_start, .. } = &mut beyond.clips[0].content {
            *source_start = SourceTime(0.25);
        }
        // Eine importierte Datei begrenzt ihren Clip nicht: Ihre Länge ist ein Messwert, und
        // die Fläche legt Clips über das Dateiende (Rasten beim Ablegen, „Trotzdem ersetzen“).
        // Ende und Mindestlänge gelten für das, was die Engine erzeugt.
        assert!(matches!(short.sources[0].origin, SourceOrigin::Imported));
        short.validate().unwrap();
        beyond.validate().unwrap();
        let erzeugt = SourceOrigin::Generated {
            operation: "freeze".into(),
            parameters: Parameters::new(),
        };
        short.sources[0].origin = erzeugt.clone();
        assert!(short.validate().unwrap_err().contains("512"));
        beyond.sources[0].origin = erzeugt;
        assert!(beyond.validate().unwrap_err().contains("hinter Quelle"));

        let mut warp = project.clone();
        if let ClipContent::Audio { warp: markers, .. } = &mut warp.clips[0].content {
            markers.markers.push(WarpMarker {
                id: ObjectId("warp:outside".into()),
                source: SourceTime(2.0),
                position: MusicalTime::ticks(3_841),
            });
        }
        assert!(warp.validate().unwrap_err().contains("Warpmarker"));

        let mut short_loop = project.clone();
        short_loop.decks[0].source_id = Some(short_loop.sources[0].id.clone());
        short_loop.decks[0].transport.loop_range = Some(SourceRange {
            start: SourceTime(0.0),
            end: SourceTime(511.0 / 48_000.0),
        });
        assert!(short_loop.validate().unwrap_err().contains("512"));

        let mut cue_outside = project.clone();
        cue_outside.decks[0].source_id = Some(cue_outside.sources[0].id.clone());
        cue_outside.decks[0].transport.cue = Some(SourceTime(2.1));
        assert!(
            cue_outside
                .validate()
                .unwrap_err()
                .contains("hinter Quelle")
        );

        project.clips[0].fades.fade_in = MusicalTime::ticks(2_400);
        project.clips[0].fades.fade_out = MusicalTime::ticks(2_400);
        assert!(
            project
                .validate()
                .unwrap_err()
                .contains("laenger als der Clip")
        );
    }

    #[test]
    fn neue_inserts_brauchen_eindeutige_root_audiospur_und_echo_altfeedback_bleibt_lesbar() {
        let mut project = audio_project();
        let effect = Effect {
            id: ObjectId("fx:filter-root-guard".into()),
            kind: EffectKind::Filter,
            enabled: true,
            bypassed: false,
            mix: 1.0,
            beats: 1.0,
            length: 0.5,
            damping: 0.5,
            parameters: [
                ("mode".into(), serde_json::json!("lowpass")),
                ("cutoffHz".into(), serde_json::json!(1_000.0)),
                (
                    "resonanceQ".into(),
                    serde_json::json!(std::f64::consts::FRAC_1_SQRT_2),
                ),
            ]
            .into_iter()
            .collect(),
        };
        project.tracks[0].channel.effects.push(effect);
        project.validate().unwrap();

        let mut shared = project.clone();
        shared.arrangements.push(Arrangement {
            id: ObjectId("arrangement:shared-filter".into()),
            name: "Geteilt".into(),
            length: shared.arrangements[0].length,
            track_ids: vec![shared.tracks[0].id.clone()],
            markers: vec![],
            regions: vec![],
        });
        assert!(
            shared
                .validate()
                .unwrap_err()
                .contains("nicht geteilte Root-Audiospur")
        );

        let mut legacy_echo = audio_project();
        legacy_echo.tracks[0].channel.effects.push(Effect {
            id: ObjectId("fx:echo-large-feedback".into()),
            kind: EffectKind::Echo,
            enabled: true,
            bypassed: false,
            mix: 0.5,
            beats: 8.0,
            length: 1.25,
            damping: 0.5,
            parameters: Parameters::new(),
        });
        legacy_echo.validate().unwrap();

        let mut shared_legacy_echo = legacy_echo.clone();
        shared_legacy_echo.arrangements.push(Arrangement {
            id: ObjectId("arrangement:shared-legacy-echo".into()),
            name: "Geteilt".into(),
            length: shared_legacy_echo.arrangements[0].length,
            track_ids: vec![shared_legacy_echo.tracks[0].id.clone()],
            markers: vec![],
            regions: vec![],
        });
        shared_legacy_echo.validate().unwrap();
    }

    /// Der Verzerrer auf Sequenzerspuren: auf einer Instrumentspur des globalen und eines Deck-Sequenzers angenommen;
    /// steht dieselbe Spur zusätzlich in einem zweiten Arrangement (geteilt), abgewiesen. Kontrollen: Die geteilte
    /// Spur ohne Verzerrer ist gültig (die Absage gilt der Kette, nicht dem Arrangement), und am Projekt-Deck und im
    /// Masterkanal bleibt der Verzerrer verboten.
    #[test]
    fn verzerrer_auf_sequenzerspuren_nur_ungeteilt_und_nur_diese_art() {
        let effekt = |id: &str, kind: EffectKind| Effect {
            id: ObjectId(id.into()),
            kind,
            enabled: true,
            bypassed: false,
            mix: if kind == EffectKind::DistortionChain {
                0.6
            } else {
                1.0
            },
            beats: 1.0,
            length: 0.5,
            damping: 0.5,
            parameters: effekt_parameter::default_effekt_parameter(kind),
        };
        let projekte = [
            (
                "global",
                json!({"bpm":120.0,"laeuft":false,"stimmen":4,"muster":[[true],[],[],[true]]}),
            ),
            (
                "deck",
                json!({"decks":[{"deck":"a","inhalt":"sequenzer","sequenzer":{
                    "bpm":120.0,"laeuft":false,"stimmen":4,"muster":[[],[],[],[true]]
                }}]}),
            ),
        ];
        for (quelle, dokument) in projekte {
            let p =
                migration::migrate(&dokument, &format!("validation-verzerrer-{quelle}")).unwrap();
            p.validate().unwrap();
            let spur_id = if quelle == "deck" {
                p.decks
                    .iter()
                    .find(|d| d.sequencer.is_some())
                    .and_then(|d| d.track_ids.last().cloned())
            } else {
                p.global_sequencer
                    .as_ref()
                    .and_then(|g| g.track_ids.last().cloned())
            }
            .expect("eine Sequenzerspur");
            let spur = p.tracks.iter().position(|t| t.id == spur_id).unwrap();
            assert!(matches!(
                p.tracks[spur].content,
                TrackContent::Instrument { .. }
            ));
            assert_eq!(
                p.tracks[spur].deck_id.is_some(),
                quelle == "deck",
                "{quelle}: die Spur gehört dem erwarteten Sequenzer"
            );
            let mit = |kind: EffectKind| {
                let mut q = p.clone();
                q.tracks[spur]
                    .channel
                    .effects
                    .push(effekt("fx:verzerrer-sequenzer", kind));
                q
            };
            // Jeder Insert darf auf eine Sequenzerspur.
            for kind in inserts() {
                mit(kind)
                    .validate()
                    .unwrap_or_else(|e| panic!("{quelle}: {kind:?} auf der Sequenzerspur: {e}"));
            }
            let teile = |mut q: Project| {
                q.arrangements.push(Arrangement {
                    id: ObjectId("arrangement:verzerrer-geteilt".into()),
                    name: "Geteilt".into(),
                    length: MusicalTime::ticks(3840),
                    track_ids: vec![q.tracks[spur].id.clone()],
                    markers: vec![],
                    regions: vec![],
                });
                q
            };
            teile(p.clone())
                .validate()
                .unwrap_or_else(|e| panic!("{quelle}: Kontrolle ohne Verzerrer: {e}"));
            for kind in inserts() {
                assert!(
                    teile(mit(kind))
                        .validate()
                        .unwrap_err()
                        .contains("Sequenzerspur nur im Hauptarrangement"),
                    "{quelle}: eine geteilte Spur trägt kein {kind:?}"
                );
                let mut master = p.clone();
                master
                    .master
                    .channel
                    .effects
                    .push(effekt("fx:verzerrer-master", kind));
                assert!(master.validate().unwrap_err().contains("Masterkanal"));
                if let Some(deck) = p.decks.first() {
                    let mut am_deck = p.clone();
                    let index = am_deck.decks.iter().position(|d| d.id == deck.id).unwrap();
                    am_deck.decks[index]
                        .channel
                        .effects
                        .push(effekt("fx:verzerrer-deck", kind));
                    assert!(am_deck.validate().unwrap_err().contains("Root-Audiospuren"));
                }
            }
        }
    }

    #[test]
    fn effect_automation_requires_stable_owned_target_and_fixed_parameter_range() {
        let mut project = audio_project();
        let track_id = project.clips[0].track_id.clone();
        let effect_id = ObjectId("fx:echo-a".into());
        project
            .tracks
            .iter_mut()
            .find(|track| track.id == track_id)
            .unwrap()
            .channel
            .effects
            .push(Effect {
                id: effect_id.clone(),
                kind: EffectKind::Echo,
                enabled: true,
                bypassed: false,
                mix: 0.5,
                beats: 1.0,
                length: 0.5,
                damping: 0.5,
                parameters: Parameters::new(),
            });
        let lane = AutomationLane {
            id: ObjectId("automation:fx-mix".into()),
            target_id: track_id.clone(),
            effect_id: Some(effect_id.clone()),
            parameter: "mix".into(),
            enabled: true,
            mode: AutomationMode::Read,
            points: vec![AutomationPoint {
                id: ObjectId("automation:fx-mix:p0".into()),
                at: MusicalTime::ZERO,
                value: 0.0,
                curve: "linear".into(),
            }],
            rhythmus: None,
        };
        project.automation.push(lane.clone());
        project.validate().unwrap();

        // Ein Ziel, das es nicht gibt, faengt schon die allgemeine Pruefung jeder Bahn ab.
        let mut fehlendes_ziel = project.clone();
        fehlendes_ziel.automation[0].target_id = ObjectId("track:missing".into());
        assert!(
            fehlendes_ziel
                .validate()
                .unwrap_err()
                .contains("vorhandenes Ziel")
        );
        let mut andere_spur = project.clone();
        andere_spur.automation[0].target_id = project.clips[0].id.clone();
        assert!(
            andere_spur
                .validate()
                .unwrap_err()
                .contains("Besitzer-Spur")
        );

        let mut andere_fx = project.clone();
        andere_fx.automation[0].effect_id = Some(ObjectId("fx:missing".into()));
        assert!(
            andere_fx
                .validate()
                .unwrap_err()
                .contains("genau einen Effekt")
        );

        let mut keine_root_audio_spur = project.clone();
        let mut instrument = keine_root_audio_spur.tracks[0].clone();
        instrument.id = ObjectId("track:fx-automation-instrument".into());
        instrument.name = "Instrument".into();
        instrument.content = TrackContent::Instrument {
            instrument: Instrument {
                name: "Testinstrument".into(),
                sample_source_id: None,
                root_note: 60,
                voice_mode: VoiceMode::Poly,
                note_mode: NoteMode::OneShot,
                voice_limit: 8,
                glide_ms: 0.0,
                choke_group: 0,
                parameters: Parameters::new(),
            },
        };
        instrument.channel.effects[0].id = ObjectId("fx:instrument".into());
        let instrument_id = instrument.id.clone();
        let instrument_fx = instrument.channel.effects[0].id.clone();
        keine_root_audio_spur.tracks.push(instrument);
        keine_root_audio_spur.arrangements[0]
            .track_ids
            .push(instrument_id.clone());
        let mut instrument_lane = lane.clone();
        instrument_lane.id = ObjectId("automation:instrument-fx".into());
        instrument_lane.target_id = instrument_id;
        instrument_lane.effect_id = Some(instrument_fx);
        instrument_lane.points[0].id = ObjectId("automation:instrument-fx:p0".into());
        keine_root_audio_spur.automation.push(instrument_lane);
        // Eine Sequenzerspur fährt ihre Effekte; mehr als 2048 Punkte trägt eine Bahn dort nicht.
        keine_root_audio_spur.validate().unwrap();
        let bahn = keine_root_audio_spur.automation.last_mut().unwrap();
        let punkt = bahn.points[0].clone();
        bahn.points = (0..2049)
            .map(|i| AutomationPoint {
                id: ObjectId(format!("automation:instrument-fx:q{i}")),
                at: MusicalTime::ticks(i),
                ..punkt.clone()
            })
            .collect();
        assert!(
            keine_root_audio_spur
                .validate()
                .unwrap_err()
                .contains("hoechstens 2048")
        );

        let mut keine_root_spur = project.clone();
        let mut extra_audio = keine_root_spur.tracks[0].clone();
        extra_audio.id = ObjectId("track:fx-automation-nicht-root".into());
        extra_audio.name = "Nicht Root".into();
        extra_audio.channel.effects[0].id = ObjectId("fx:nicht-root".into());
        let extra_audio_id = extra_audio.id.clone();
        let extra_audio_fx = extra_audio.channel.effects[0].id.clone();
        keine_root_spur.tracks.push(extra_audio);
        let mut nicht_root_lane = lane.clone();
        nicht_root_lane.id = ObjectId("automation:nicht-root-fx".into());
        nicht_root_lane.target_id = extra_audio_id;
        nicht_root_lane.effect_id = Some(extra_audio_fx);
        nicht_root_lane.points[0].id = ObjectId("automation:nicht-root-fx:p0".into());
        keine_root_spur.automation.push(nicht_root_lane);
        assert!(
            keine_root_spur
                .validate()
                .unwrap_err()
                .contains("Root-Audiospur")
        );

        let mut parameter = project.clone();
        parameter.automation[0].parameter = "beats".into();
        assert!(
            parameter
                .validate()
                .unwrap_err()
                .contains("nur mix oder damping")
        );

        let mut bereich = project.clone();
        bereich.automation[0].points[0].value = 1.01;
        assert!(bereich.validate().unwrap_err().contains("Parameterbereich"));

        let mut doppelt = project;
        let mut zweites = lane;
        zweites.id = ObjectId("automation:fx-mix-zweite".into());
        doppelt.automation.push(zweites);
        assert!(doppelt.validate().unwrap_err().contains("eindeutig"));

        let mut geteilt = andere_fx.clone();
        let mut zweite_arrangement = geteilt.arrangements[0].clone();
        zweite_arrangement.id = ObjectId("arrangement:shared-second".into());
        geteilt.arrangements.push(zweite_arrangement);
        let mut spur_pegel = AutomationLane {
            id: ObjectId("automation:shared-track-level".into()),
            target_id: track_id,
            effect_id: None,
            parameter: "spurPegel".into(),
            enabled: true,
            mode: AutomationMode::Read,
            points: vec![AutomationPoint {
                id: ObjectId("automation:shared-track-level:p0".into()),
                at: MusicalTime::ZERO,
                value: 0.75,
                curve: "linear".into(),
            }],
            rhythmus: None,
        };
        geteilt.automation.retain(|lane| lane.effect_id.is_none());
        geteilt.automation.push(spur_pegel.clone());
        geteilt.validate().unwrap();
        crate::projekt::planung::compile_arrangement_pattern_plan(&geteilt, 48_000)
            .expect("bestehende Spurpegelbahn bleibt trotz geteilter Spur ausfuehrbar");
        // Eine eigene Bahn mit eigenen Kennungen: Mit den Kennungen der Pegelbahn fiele schon die
        // doppelte Kennung auf und nicht die geteilte Spur.
        spur_pegel.id = ObjectId("automation:shared-fx-mix".into());
        spur_pegel.points[0].id = ObjectId("automation:shared-fx-mix:p0".into());
        spur_pegel.effect_id = Some(effect_id);
        spur_pegel.parameter = "mix".into();
        geteilt.automation.push(spur_pegel);
        let fehler = geteilt.validate().unwrap_err();
        assert!(
            fehler.contains("in mehreren Arrangements geteilt"),
            "{fehler}"
        );
    }

    #[test]
    fn project_validation_enforces_clip_track_roles_and_arrangement_bounds() {
        let project = audio_project();
        let mut wrong_role = project.clone();
        wrong_role.tracks[0].content = TrackContent::Automation;
        assert!(wrong_role.validate().unwrap_err().contains("Inhaltsrolle"));

        let mut marker_outside = project;
        marker_outside.arrangements[0].markers.push(Marker {
            id: ObjectId("marker:outside".into()),
            name: "Outside".into(),
            at: MusicalTime::ticks(3_841),
        });
        assert!(
            marker_outside
                .validate()
                .unwrap_err()
                .contains("Arrangementende")
        );
    }

    /// Verschachtelung hat eine Obergrenze, ein Abschnitt hat einen Inhalt, und ein
    /// Arrangement hat eine Spurgrenze.
    #[test]
    fn validation_bounds_nesting_depth_and_empty_sections() {
        use crate::projekt::bearbeitung::{Strukturwunsch, strukturieren};
        let mut projekt = migration::migrate(
            &json!({
                "v": 2,
                "tempo": 120.0,
                "spuren": [{ "name": "A" }],
                "clips": [
                    { "id": "eins", "pfad": "a.wav", "spur": 0, "startTakt": 0.0, "laengeTakte": 1.0 }
                ]
            }),
            "validation",
        )
        .unwrap();
        // Vier Ebenen sind die Zusage: viermal dieselbe Auswahl gruppieren.
        for ebene in 0..MAX_NESTING_DEPTH {
            let clips: Vec<ObjectId> = projekt
                .clips
                .iter()
                .filter(|clip| clip.arrangement_id == projekt.root_arrangement_id)
                .map(|clip| clip.id.clone())
                .collect();
            strukturieren(
                &mut projekt,
                &Strukturwunsch::Gruppieren {
                    clips,
                    name: format!("Ebene {ebene}"),
                },
            )
            .expect("vier Ebenen gehen");
        }
        projekt.validate().expect("vier Ebenen sind gueltig");

        // Die fuenfte wird abgesagt — mit der Zahl im Satz.
        let clips: Vec<ObjectId> = projekt
            .clips
            .iter()
            .filter(|clip| clip.arrangement_id == projekt.root_arrangement_id)
            .map(|clip| clip.id.clone())
            .collect();
        let fehler = strukturieren(
            &mut projekt,
            &Strukturwunsch::Gruppieren {
                clips,
                name: "zu tief".into(),
            },
        )
        .expect_err("die fuenfte Ebene wird abgesagt");
        assert!(
            fehler.message.contains(&MAX_NESTING_DEPTH.to_string()),
            "{}",
            fehler.message
        );

        // Ein Unterarrangement ohne jede Spur ist leer und wird abgewiesen.
        let mut leer = projekt.clone();
        let innen = leer
            .clips
            .iter()
            .find_map(|clip| match &clip.content {
                ClipContent::Arrangement { arrangement_id, .. } => Some(arrangement_id.clone()),
                _ => None,
            })
            .expect("ein Abschnitt");
        leer.clips.retain(|clip| clip.arrangement_id != innen);
        // Kontrolle: Spuren ohne Clips sind nur Stille, und die ist erlaubt.
        leer.validate().expect("eine stille Spur ist kein Fehler");
        if let Some(arrangement) = leer.arrangements.iter_mut().find(|a| a.id == innen) {
            arrangement.track_ids.clear();
        }
        assert!(leer.validate().unwrap_err().contains("leer"));

        // Und eine Spurgrenze hat ein Arrangement auch.
        let mut breit = projekt;
        let vorlage = breit.tracks[0].clone();
        let wurzel = breit.root_arrangement_id.clone();
        for nummer in 0..=MAX_TRACKS_PER_ARRANGEMENT {
            let id = ObjectId(format!("track:breit:{nummer}"));
            breit.tracks.push(Track {
                id: id.clone(),
                ..vorlage.clone()
            });
            if let Some(root) = breit.arrangements.iter_mut().find(|a| a.id == wurzel) {
                root.track_ids.push(id);
            }
        }
        assert!(
            breit
                .validate()
                .unwrap_err()
                .contains(&MAX_TRACKS_PER_ARRANGEMENT.to_string())
        );
    }

    #[test]
    fn project_validation_detects_cycles_through_cue_and_booth_buses() {
        let mut project = Project::with_id(ObjectId("project:route-cycle".into()), "Route".into());
        project.routes.push(Route {
            id: ObjectId("route:master-cue".into()),
            from: RoutePort::Master(project.master.id.clone()),
            to: RoutePort::Cue,
            gain_db: 0.0,
            enabled: true,
            pre_fader: false,
        });
        project.routes.push(Route {
            id: ObjectId("route:cue-deck".into()),
            from: RoutePort::Cue,
            to: RoutePort::Deck(project.decks[0].id.clone()),
            gain_db: 0.0,
            enabled: true,
            pre_fader: false,
        });
        assert!(project.validate().unwrap_err().contains("Routing"));
    }
    #[test]
    fn generated_hat_operation_derived_braucht_weiterhin_echte_ursprungsdateien() {
        let mut p = audio_project();
        p.sources[0].origin = SourceOrigin::Generated {
            operation: "freeze".into(),
            parameters: Parameters::new(),
        };
        p.validate().unwrap();
        p.sources[0].origin = SourceOrigin::Generated {
            operation: " \n".into(),
            parameters: Parameters::new(),
        };
        assert!(p.validate().unwrap_err().contains("Operation"));
        p.sources[0].origin = SourceOrigin::Derived {
            source_ids: Vec::new(),
            operation: "freeze".into(),
            parameters: Parameters::new(),
            provider: None,
        };
        assert!(p.validate().unwrap_err().contains("Ursprung"));
    }

    /// Doppelt sein darf ein Ziel weder innerhalb eines Musters noch unter den freien
    /// Bahnen.
    #[test]
    fn musterrampen_auf_demselben_ziel_sind_je_muster_eindeutig() {
        let muster_alle: Vec<serde_json::Value> =
            (0..8).map(|_| json!(vec![vec![false; 16]; 4])).collect();
        let rampen: Vec<serde_json::Value> = (0..8)
            .map(|_| json!({"an": false, "ziel": "bassFilter", "von": 0.0, "bis": 1.0, "start": 0, "laenge": 16}))
            .collect();
        let project = migration::migrate(
            &json!({
                "name": "Musterrampen",
                "sequenzer": {
                    "bpm": 128.0,
                    "stimmen": 4,
                    "musterAlle": muster_alle,
                    "automationAlle": rampen
                }
            }),
            "validation-musterrampen",
        )
        .expect("acht Musterrampen auf demselben Ziel sind gueltig");
        let seq = project
            .global_sequencer
            .as_ref()
            .expect("globaler Sequenzer");
        let bahnen: Vec<&AutomationLane> = seq
            .state
            .pattern_ids
            .iter()
            .map(|id| {
                let muster = project.patterns.iter().find(|m| &m.id == id).unwrap();
                assert_eq!(muster.automation_ids.len(), 1);
                project
                    .automation
                    .iter()
                    .find(|lane| lane.id == muster.automation_ids[0])
                    .unwrap()
            })
            .collect();
        assert_eq!(bahnen.len(), 8);
        for lane in &bahnen {
            assert_eq!(lane.target_id, bahnen[0].target_id);
            assert!(lane.effect_id.is_none());
            assert_eq!(lane.parameter, bahnen[0].parameter);
        }

        // Zwei Rampen auf dasselbe Ziel in einem Muster stritten um den Wert.
        let mut doppelt_im_muster = project.clone();
        let zweite = bahnen[1].id.clone();
        doppelt_im_muster
            .patterns
            .iter_mut()
            .find(|m| m.id == seq.state.pattern_ids[0])
            .unwrap()
            .automation_ids
            .push(zweite);
        assert!(
            doppelt_im_muster
                .validate()
                .unwrap_err()
                .contains("je Muster eindeutig")
        );

        // Freie Bahnen bleiben projektweit eindeutig.
        let mut frei_doppelt = project.clone();
        for n in 0..2 {
            let mut frei = bahnen[0].clone();
            frei.id = ObjectId(format!("automation:frei-{n}"));
            for (i, punkt) in frei.points.iter_mut().enumerate() {
                punkt.id = ObjectId(format!("automation:frei-{n}:p{i}"));
            }
            frei_doppelt.automation.push(frei);
        }
        assert!(
            frei_doppelt
                .validate()
                .unwrap_err()
                .contains("muessen eindeutig sein")
        );
    }

    /// Ein Name, den die Tafel nicht kennt, ist gültig (die Bindung meldet ihn, die Bahn bleibt stumm). Kontrolle:
    /// ein Wert in der Tafel geht durch.
    #[test]
    fn geraetebahnen_halten_tafel_punkt_und_bahngrenzen() {
        let mut p = migration::migrate(
            &json!({"bpm":120.0,"laeuft":false,"stimmen":4,"muster":[[true],[],[],[true]]}),
            "bahnfahrt-validierung",
        )
        .unwrap();
        crate::projekt::geraete::tat(
            &mut p,
            &json!({"tat":"geraetAnlegen","art":"acidbass","besitzer":"global"}),
            0x1951,
        )
        .unwrap();
        let charon = p.tracks.last().unwrap().id.clone();
        let muster = p.patterns[0].id.clone();
        let bahn = |id: String, parameter: &str, werte: &[f64]| AutomationLane {
            id: ObjectId(id.clone()),
            target_id: charon.clone(),
            effect_id: None,
            parameter: parameter.into(),
            enabled: true,
            mode: AutomationMode::Read,
            points: werte
                .iter()
                .enumerate()
                .map(|(i, &value)| AutomationPoint {
                    id: ObjectId(format!("{id}:{i}")),
                    at: MusicalTime::ticks(i as i64),
                    value,
                    curve: "linear".into(),
                })
                .collect(),
            rhythmus: None,
        };
        let mit = |p: &Project, bahnen: Vec<AutomationLane>| {
            let mut q = p.clone();
            let m = q.patterns.iter_mut().find(|m| m.id == muster).unwrap();
            m.automation_ids.extend(bahnen.iter().map(|b| b.id.clone()));
            q.automation.extend(bahnen);
            q.validate()
        };
        // Charon: filter.baseHz 20 … 12000 Hz.
        mit(
            &p,
            vec![bahn("gut".into(), "filter.baseHz", &[300.0, 9000.0])],
        )
        .unwrap();
        let fehler = mit(
            &p,
            vec![bahn("hoch".into(), "filter.baseHz", &[300.0, 13_000.0])],
        )
        .unwrap_err();
        assert!(fehler.contains("Parameterbereich"), "{fehler}");
        mit(
            &p,
            vec![bahn("fremd".into(), "filter.gibtsNicht", &[-5.0, 1e6])],
        )
        .expect("ein unbekannter Regler ist gültig und stumm");
        let viele: Vec<f64> = (0..2049).map(|i| 300.0 + f64::from(i)).collect();
        let fehler = mit(&p, vec![bahn("lang".into(), "filter.baseHz", &viele)]).unwrap_err();
        assert!(fehler.contains("2048"), "{fehler}");
        mit(
            &p,
            vec![bahn("genau".into(), "filter.baseHz", &viele[..2048])],
        )
        .unwrap();
        // 33 eingeschaltete Gerätebahnen in einem Muster: je ein anderer Name, damit das Ziel eindeutig bleibt.
        let bahnen: Vec<_> = (0..33)
            .map(|i| bahn(format!("b{i}"), &format!("x.regler{i}"), &[1.0]))
            .collect();
        let fehler = mit(&p, bahnen.clone()).unwrap_err();
        assert!(fehler.contains("Geraetebahnen"), "{fehler}");
        mit(&p, bahnen[..32].to_vec()).unwrap();
    }
}
