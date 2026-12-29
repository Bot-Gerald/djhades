//! Reine Ebenenprojektion. Der Pfad bezeichnet eine Instanz, die IDs im
//! Dokument bezeichnen die gemeinsam bearbeitete Quelle. Kein Transport,
//! keine Dateiaenderung und kein Umschalten des Hauptarrangements.

use super::{
    Arrangement, Clip, ClipContent, MAX_NESTING_DEPTH, Meter, MusicalTime, ObjectId, Project,
    TempoMap, Track,
};
use serde::{Deserialize, Serialize};
use std::collections::{HashMap, HashSet};

const SUBTICKS: i128 = 1i128 << 32;

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Instanzschritt {
    pub clip: ObjectId,
    /// Nullbasiert; ausgelassen bezeichnet die erste Wiederholung.
    #[serde(default)]
    pub wiederholung: u32,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Zeitfenster {
    pub start: MusicalTime,
    pub ende: MusicalTime,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ebenenmarke {
    pub arrangement_id: ObjectId,
    pub name: String,
    pub pfad: Vec<Instanzschritt>,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Clipansicht {
    #[serde(flatten)]
    pub clip: Clip,
    pub global_start: MusicalTime,
    pub global_ende: MusicalTime,
    /// Zeitlich sichtbarer Ausschnitt in der gewaehlten Instanz. Kein
    /// Hoerbarkeitsversprechen: Mute, Routing und Pegel gelten weiterhin.
    pub globales_fenster: Option<Zeitfenster>,
    pub quelle: ObjectId,
    pub quellart: &'static str,
    /// Dokumentverweise auf die Quelle, nicht die Zahl klingender Stimmen.
    pub direkte_verweise: usize,
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Musterangebot {
    pub muster: super::Pattern,
    pub spuren: Vec<ObjectId>,
}
/// Dieselbe Ownerregel wie die kanonische Validierung; keine Instrument-Fallbackspur.
pub(crate) fn muster_auf_spur(p: &Project, muster: &super::Pattern, spur: &Track) -> bool {
    if !matches!(&spur.content, super::TrackContent::Instrument { .. }) {
        return false;
    }
    let owner = spur.deck_id.as_ref().or_else(|| {
        p.global_sequencer
            .as_ref()
            .filter(|g| g.track_ids.contains(&spur.id))
            .map(|g| &g.id)
    });
    muster.owner_id.as_ref() == owner
}

#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ebenensicht {
    pub pfad: Vec<Instanzschritt>,
    pub brotkrumen: Vec<Ebenenmarke>,
    pub arrangement: Arrangement,
    pub spuren: Vec<Track>,
    pub clips: Vec<Clipansicht>,
    /// Muster aus genau diesem Dateistand; keine zweite, spaetere Anfrage.
    pub muster: Vec<super::Pattern>,
    /// Vorhandene ablegbare Quellen mit exakt zulässigen lokalen Instrumenttracks.
    pub muster_angebot: Vec<Musterangebot>,
    /// Global = lokal + globalVersatz, exakt in Ticks und Subticks.
    /// Der Versatz darf negativ sein; der beschnittene Inhalt davor klingt
    /// deshalb nicht. Die Tempokarte gehoert immer zum ganzen Projekt.
    pub global_versatz: MusicalTime,
    pub lokales_fenster: Option<Zeitfenster>,
    pub globales_fenster: Option<Zeitfenster>,
    pub tempo: TempoMap,
    pub meters: Vec<Meter>,
    pub ppq: u32,
    pub edit_revision: u64,
    pub instanz_geteilt: bool,
}

fn einheiten(t: MusicalTime) -> i128 {
    i128::from(t.tick) * SUBTICKS + i128::from(t.sub_tick)
}

fn zeit(wert: i128) -> Result<MusicalTime, String> {
    let tick = i64::try_from(wert.div_euclid(SUBTICKS))
        .map_err(|_| "Ebenenzeit liegt ausserhalb des Zahlenbereichs")?;
    let t = MusicalTime {
        tick,
        sub_tick: wert.rem_euclid(SUBTICKS) as u32,
    };
    if !t.valid() {
        return Err("Ebenenzeit liegt ausserhalb des Projektbereichs".into());
    }
    Ok(t)
}

fn fenster(start: i128, ende: i128) -> Result<Option<Zeitfenster>, String> {
    if start >= ende {
        return Ok(None);
    }
    Ok(Some(Zeitfenster {
        start: zeit(start)?,
        ende: zeit(ende)?,
    }))
}

fn arrangement<'a>(p: &'a Project, id: &ObjectId) -> Result<&'a Arrangement, String> {
    p.arrangements
        .iter()
        .find(|a| &a.id == id)
        .ok_or_else(|| format!("Arrangement {} fehlt", id.0))
}

fn quellbezug(clip: &Clip) -> (&ObjectId, &'static str) {
    match &clip.content {
        ClipContent::Audio { source_id, .. } => (source_id, "audio"),
        ClipContent::Pattern { pattern_id, .. } => (pattern_id, "pattern"),
        ClipContent::Arrangement { arrangement_id, .. } => (arrangement_id, "arrangement"),
        ClipContent::Automation { automation_id, .. } => (automation_id, "automation"),
    }
}

/// Die Abschnitte, die von der Wurzel aus ueber Abschnittsclips zu erreichen
/// sind — nur sie koennen klingen und in einer Ebene stehen.
///
/// Wer Verweise ueber alle Clips zaehlt, zaehlt auch die Clips unerreichbarer
/// Abschnitte mit. Solche Dokumente gibt es; sie werden hier richtig gelesen, auch
/// wenn sie niemand aufraeumt.
pub(crate) fn erreichbare_arrangements(p: &Project) -> HashSet<ObjectId> {
    let mut kanten: HashMap<&ObjectId, Vec<&ObjectId>> = HashMap::new();
    for clip in &p.clips {
        if let ClipContent::Arrangement { arrangement_id, .. } = &clip.content {
            kanten
                .entry(&clip.arrangement_id)
                .or_default()
                .push(arrangement_id);
        }
    }
    let mut erreicht = HashSet::from([p.root_arrangement_id.clone()]);
    let mut offen = vec![&p.root_arrangement_id];
    while let Some(aktuell) = offen.pop() {
        for ziel in kanten.get(aktuell).into_iter().flatten() {
            if erreicht.insert((*ziel).clone()) {
                offen.push(ziel);
            }
        }
    }
    erreicht
}

/// Entspricht compiler::entfalte_gruppe: `Basis + Gruppenstart + r * Laenge - Offset`.
/// Ein Pfad kann keine andere Quelle ausserhalb seiner Eltern anspringen.
/// Auch ein vollstaendig beschnittener Zyklus bleibt ansehbar.
pub fn ebene(p: &Project, pfad: &[Instanzschritt]) -> Result<Ebenensicht, String> {
    if pfad.len() > MAX_NESTING_DEPTH as usize {
        return Err(format!(
            "Höchstens {MAX_NESTING_DEPTH} innere Ebenen sind erlaubt"
        ));
    }
    // Gezaehlt wird, was von der Wurzel aus zu erreichen ist: Ein Clip in einem
    // Abschnitt ohne Weg dorthin ist kein Verweis, den jemand hoert oder bearbeiten
    // kann.
    let erreichbar = erreichbare_arrangements(p);
    let mut verweise: HashMap<(ObjectId, &str), usize> = HashMap::new();
    for clip in p
        .clips
        .iter()
        .filter(|clip| erreichbar.contains(&clip.arrangement_id))
    {
        let (id, art) = quellbezug(clip);
        *verweise.entry((id.clone(), art)).or_default() += 1;
    }
    let mut a = arrangement(p, &p.root_arrangement_id)?;
    let mut basis = 0i128;
    let mut von = 0i128;
    let mut bis = einheiten(a.length);
    let mut geteilt = false;
    let mut brotkrumen = vec![Ebenenmarke {
        arrangement_id: a.id.clone(),
        name: a.name.clone(),
        pfad: Vec::new(),
    }];
    for (index, schritt) in pfad.iter().enumerate() {
        let clip = p
            .clips
            .iter()
            .find(|c| c.id == schritt.clip && c.arrangement_id == a.id)
            .ok_or_else(|| format!("Clip {} gehoert nicht zu dieser Ebene", schritt.clip.0))?;
        let ClipContent::Arrangement {
            arrangement_id,
            offset,
            repeats,
        } = &clip.content
        else {
            return Err(format!("Clip {} ist kein Abschnitt", clip.id.0));
        };
        if schritt.wiederholung >= *repeats {
            return Err(format!(
                "Wiederholung {} gibt es in diesem Abschnitt nicht",
                schritt.wiederholung
            ));
        }
        let innen = arrangement(p, arrangement_id)?;
        let start = basis + einheiten(clip.start);
        von = von.max(start);
        bis = bis.min(start + einheiten(clip.duration));
        basis =
            start + i128::from(schritt.wiederholung) * einheiten(innen.length) - einheiten(*offset);
        // Alle inneren Clips liegen innerhalb der Quelllaenge; ihre
        // Ereignisse koennen diesen Bereich nicht verlaengern.
        von = von.max(basis);
        bis = bis.min(basis + einheiten(innen.length));
        zeit(basis)?;
        geteilt |= *repeats > 1
            || verweise
                .get(&(arrangement_id.clone(), "arrangement"))
                .copied()
                .unwrap_or(0)
                > 1;
        a = innen;
        brotkrumen.push(Ebenenmarke {
            arrangement_id: a.id.clone(),
            name: a.name.clone(),
            pfad: pfad[..=index].to_vec(),
        });
    }
    let spuren = a
        .track_ids
        .iter()
        .map(|id| {
            p.tracks
                .iter()
                .find(|t| &t.id == id)
                .cloned()
                .ok_or_else(|| format!("Spur {} fehlt", id.0))
        })
        .collect::<Result<Vec<_>, _>>()?;
    let mut clips = Vec::new();
    for clip in p.clips.iter().filter(|c| c.arrangement_id == a.id) {
        let start = basis + einheiten(clip.start);
        let ende = start + einheiten(clip.duration);
        let (quelle, art) = quellbezug(clip);
        let direkte_verweise = verweise.get(&(quelle.clone(), art)).copied().unwrap_or(0);
        clips.push(Clipansicht {
            clip: clip.clone(),
            global_start: zeit(start)?,
            global_ende: zeit(ende)?,
            globales_fenster: fenster(start.max(von), ende.min(bis))?,
            quelle: quelle.clone(),
            quellart: art,
            direkte_verweise,
        });
    }
    let muster = p.patterns.iter().filter(|pattern| clips.iter().any(|c| matches!(&c.clip.content, ClipContent::Pattern { pattern_id, .. } if pattern_id == &pattern.id))).cloned().collect();
    let muster_angebot = p
        .patterns
        .iter()
        .filter_map(|m| {
            let erlaubt: Vec<_> = spuren
                .iter()
                .filter(|t| muster_auf_spur(p, m, t))
                .map(|t| t.id.clone())
                .collect();
            (!erlaubt.is_empty()).then(|| Musterangebot {
                muster: m.clone(),
                spuren: erlaubt,
            })
        })
        .collect();
    Ok(Ebenensicht {
        pfad: pfad.to_vec(),
        brotkrumen,
        arrangement: a.clone(),
        spuren,
        clips,
        muster,
        muster_angebot,
        global_versatz: zeit(basis)?,
        lokales_fenster: fenster(von - basis, bis - basis)?,
        globales_fenster: fenster(von, bis)?,
        tempo: p.tempo.clone(),
        meters: p.meters.clone(),
        ppq: p.ppq,
        edit_revision: p.edit_revision,
        instanz_geteilt: geteilt,
    })
}

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::projekt::bearbeitung::{self, Strukturwunsch};
    use crate::projekt::planung::{
        BlockPlanner, CallbackEventKind, CallbackPayload, compile_project,
    };
    use crate::projekt::*;

    fn id(s: &str) -> ObjectId {
        ObjectId(s.into())
    }
    fn track(s: &str, content: TrackContent) -> Track {
        Track {
            id: id(s),
            name: s.into(),
            enabled: true,
            deck_id: None,
            color: 0,
            height: 72.0,
            content,
            channel: ChannelSettings::default(),
        }
    }
    fn clip(
        s: &str,
        arrangement: ObjectId,
        spur: &str,
        start: i64,
        dauer: i64,
        content: ClipContent,
    ) -> Clip {
        Clip {
            muted: false,
            color: None,
            id: id(s),
            name: s.into(),
            arrangement_id: arrangement,
            track_id: id(spur),
            start: MusicalTime::ticks(start),
            duration: MusicalTime::ticks(dauer),
            gain_db: 0.0,
            fades: Fades::default(),
            content,
            processing: Vec::new(),
            polarity: false,
            offset_ms: 0.0,
            pitch_semitones: 0.0,
            pitch_mode: PitchMode::Speed,
        }
    }
    pub(crate) fn testprojekt() -> Project {
        let mut p = Project::with_id(id("projekt"), "Testprojekt".into());
        let root = p.root_arrangement_id.clone();
        p.arrangements[0].length = MusicalTime::ticks(20_000);
        p.arrangements[0].track_ids = vec![id("aussen-spur")];
        p.arrangements.push(Arrangement {
            id: id("mitte"),
            name: "Mitte".into(),
            length: MusicalTime::ticks(6000),
            track_ids: vec![id("mitte-spur")],
            markers: Vec::new(),
            regions: Vec::new(),
        });
        p.arrangements.push(Arrangement {
            id: id("innen"),
            name: "Innen".into(),
            length: MusicalTime::ticks(2400),
            track_ids: vec![id("instrument"), id("audio")],
            markers: vec![Marker {
                id: id("marke"),
                name: "A".into(),
                at: MusicalTime::ticks(500),
            }],
            regions: vec![Region {
                id: id("region"),
                name: "B".into(),
                start: MusicalTime::ticks(100),
                end: MusicalTime::ticks(1000),
            }],
        });
        p.tracks.push(track("aussen-spur", TrackContent::Audio));
        p.tracks.push(track("mitte-spur", TrackContent::Audio));
        p.tracks.push(track(
            "instrument",
            TrackContent::Instrument {
                instrument: Instrument {
                    name: "Klang".into(),
                    sample_source_id: None,
                    root_note: 60,
                    voice_mode: VoiceMode::Poly,
                    note_mode: NoteMode::Gate,
                    voice_limit: 8,
                    glide_ms: 0.0,
                    choke_group: 0,
                    parameters: Parameters::new(),
                },
            },
        ));
        p.tracks.push(track("audio", TrackContent::Audio));
        p.patterns.push(Pattern {
            id: id("muster"),
            name: "Muster".into(),
            owner_id: None,
            length: MusicalTime::ticks(2400),
            notes: vec![Note {
                id: id("note"),
                track_id: id("instrument"),
                start: MusicalTime::ticks(125),
                duration: MusicalTime::ticks(300),
                pitch: 60,
                velocity: 100,
                release_velocity: 0,
                mode: NoteMode::Gate,
                ratchet: 1,
                original_start: Some(MusicalTime::ticks(125)),
                ratchet_shape: None,
                flam: None,
                chance: None,
                runde: None,
                silbe: None,
            }]
            .into(),
            groove: Groove::default(),
            automation_ids: vec![id("lane")],
            tempo_bpm: None,
        });
        p.automation.push(AutomationLane {
            id: id("lane"),
            target_id: id("instrument"),
            effect_id: None,
            rhythmus: None,
            parameter: "linearGain".into(),
            enabled: true,
            mode: AutomationMode::Read,
            points: vec![AutomationPoint {
                id: id("punkt"),
                at: MusicalTime::ZERO,
                value: 1.0,
                curve: "linear".into(),
            }],
        });
        p.sources.push(Source {
            id: id("quelle"),
            name: "Audio".into(),
            location: "f03.wav".into(),
            previous_locations: Vec::new(),
            format: None,
            fingerprint: None,
            beatgrid: None,
            origin: SourceOrigin::Imported,
        });
        p.clips.push(clip(
            "aussen",
            root,
            "aussen-spur",
            1000,
            10_000,
            ClipContent::Arrangement {
                arrangement_id: id("mitte"),
                offset: MusicalTime::ticks(400),
                repeats: 2,
            },
        ));
        p.clips.push(clip(
            "gruppe",
            id("mitte"),
            "mitte-spur",
            300,
            2400,
            ClipContent::Arrangement {
                arrangement_id: id("innen"),
                offset: MusicalTime::ticks(200),
                repeats: 1,
            },
        ));
        p.clips.push(clip(
            "geschwister",
            id("mitte"),
            "mitte-spur",
            3600,
            2400,
            ClipContent::Arrangement {
                arrangement_id: id("innen"),
                offset: MusicalTime::ZERO,
                repeats: 1,
            },
        ));
        p.clips.push(clip(
            "patternclip",
            id("innen"),
            "instrument",
            100,
            1000,
            ClipContent::Pattern {
                pattern_id: id("muster"),
                offset: MusicalTime::ZERO,
                loop_length: None,
                phase: MusicalTime::ZERO,
            },
        ));
        p.clips.push(clip(
            "audioclip",
            id("innen"),
            "audio",
            1300,
            700,
            ClipContent::Audio {
                source_id: id("quelle"),
                source_start: SourceTime(0.0),
                source_duration: SourceTime(1.0),
                warp: Warp {
                    markers: vec![WarpMarker {
                        id: id("warp"),
                        source: SourceTime(0.0),
                        position: MusicalTime::ZERO,
                    }],
                    ..Warp::default()
                },
            },
        ));
        p.clips.last_mut().unwrap().processing.push(Processing {
            id: id("prozess"),
            kind: ProcessingKind::Gain,
            enabled: true,
            parameters: Parameters::new(),
            source_range: None,
            frequency_range_hz: None,
            result_source_id: None,
        });
        p.routes.push(Route {
            id: id("instr-route"),
            from: RoutePort::Track(id("instrument")),
            to: RoutePort::Master(p.master.id.clone()),
            gain_db: 0.0,
            enabled: true,
            pre_fader: false,
        });
        p.validate().expect("Testprojekt gueltig");
        p
    }
    fn pfad() -> Vec<Instanzschritt> {
        vec![
            Instanzschritt {
                clip: id("aussen"),
                wiederholung: 1,
            },
            Instanzschritt {
                clip: id("gruppe"),
                wiederholung: 0,
            },
        ]
    }

    #[test]
    fn navigation_hat_exakte_globale_zeit_und_mutiert_nichts() {
        let p = testprojekt();
        let vorher = serde_json::to_vec(&p).unwrap();
        let sicht = ebene(&p, &pfad()).unwrap();
        assert_eq!(sicht.global_versatz, MusicalTime::ticks(6700));
        assert_eq!(sicht.clips[0].global_start, MusicalTime::ticks(6800));
        assert_eq!(
            sicht.globales_fenster,
            Some(Zeitfenster {
                start: MusicalTime::ticks(6900),
                ende: MusicalTime::ticks(9100)
            })
        );
        assert_eq!(sicht.brotkrumen.len(), 3);
        assert!(sicht.instanz_geteilt);
        assert_eq!(serde_json::to_vec(&p).unwrap(), vorher);

        // Unabhaengige Kontrolle am produktiven Blockplan: Die Note wird
        // am selben globalen Tick geplant, auch nach einem Tempowechsel.
        let mut p = p;
        p.tempo.0.push(crate::projekt::zeit::TempoPoint {
            at: MusicalTime::ticks(5000),
            bpm: 90.0,
        });
        let plan = compile_project(&p, 48_000).unwrap();
        let note_handle = plan.registry.handle(&id("note")).unwrap();
        let erwarteter_frame = plan
            .global_arrangement
            .frame_at(MusicalTime::ticks(6925))
            .unwrap();
        let mut planner = BlockPlanner::new(plan.global_arrangement).unwrap();
        planner.seek(MusicalTime::ZERO).unwrap();
        let mut payload = CallbackPayload::with_capacity(256);
        planner
            .plan_block(0, (erwarteter_frame + 1) as u32, &mut payload)
            .unwrap();
        assert!(
            payload
                .events()
                .iter()
                .any(|e| e.kind == CallbackEventKind::NoteOn
                    && e.identity.event == note_handle
                    && u64::from(e.sample_offset) == erwarteter_frame)
        );
    }

    #[test]
    fn freie_subticks_bleiben_exakt_und_falsche_pfade_werden_abgewiesen() {
        let mut p = testprojekt();
        p.clips[0].start.sub_tick = 17;
        let sicht = ebene(&p, &pfad()).unwrap();
        assert_eq!(sicht.global_versatz.sub_tick, 17);
        assert_eq!(sicht.clips[0].global_start.sub_tick, 17);
        assert!(
            ebene(
                &p,
                &[Instanzschritt {
                    clip: id("gruppe"),
                    wiederholung: 0
                }]
            )
            .is_err(),
            "kein Quersprung in eine fremde Ebene"
        );
        assert!(
            ebene(
                &p,
                &[Instanzschritt {
                    clip: id("aussen"),
                    wiederholung: 2
                }]
            )
            .is_err()
        );
        assert!(ebene(&p, &vec![pfad()[0].clone(); MAX_NESTING_DEPTH as usize + 1]).is_err());
    }

    #[test]
    fn entkoppeln_ist_ueber_ebenen_ein_globaler_undo_schritt() {
        let name = "ebenen-undo";
        bearbeitung::vergiss(name);
        let alt = testprojekt();
        let mut neu = alt.clone();
        let (_, quittung) =
            bearbeitung::strukturieren(&mut neu, &Strukturwunsch::Entkoppeln { pfad: pfad() })
                .unwrap();
        let quittung = quittung.unwrap();
        assert_eq!(quittung[0].clip, id("aussen"));
        assert_eq!(quittung[1].clip, id("gruppe"));
        let sicht = ebene(&neu, &quittung).unwrap();
        assert_ne!(sicht.arrangement.id, id("innen"));
        assert_eq!(
            erreichbare_arrangements(&neu).len(),
            neu.arrangements.len(),
            "kein Abschnitt bleibt ohne Weg von der Wurzel"
        );
        assert!(matches!(
            bearbeitung::record(name, Some(91), &alt, &neu, "r1"),
            bearbeitung::Recorded::Gemerkt(_)
        ));
        assert_eq!(bearbeitung::stats(name, Some(91)).undo_groups, 1);
        // Ansicht wechseln, dann Undo auf demselben Projekt-/Sitzungsfach.
        ebene(&neu, &[]).unwrap();
        let plan =
            bearbeitung::plan(name, Some(91), bearbeitung::Direction::Undo, "r1", &neu).unwrap();
        bearbeitung::apply(&mut neu, &plan.operations).unwrap();
        neu.edit_revision = alt.edit_revision;
        assert_eq!(neu, alt);
        bearbeitung::vergiss(name);
    }
}
