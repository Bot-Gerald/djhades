use super::{
    EditError, absage, arrangement_von, aus_einheiten, clip_von, einheiten, minus, plus, trimmen,
};
use crate::projekt::navigation::{Instanzschritt, ebene};
use crate::projekt::planung::TempoIndex;
use crate::projekt::{ClipContent, MusicalTime, ObjectId, Project, SourceTime, Warp};
use crate::schnitt_warp::{WarpAbbildung, WarpKontext, WarpPunkt};

pub(super) fn bearbeiten(
    project: &mut Project,
    pfad: &[Instanzschritt],
    id: &ObjectId,
    start: MusicalTime,
    duration: Option<MusicalTime>,
) -> Result<String, EditError> {
    if !start.valid()
        || start < MusicalTime::ZERO
        || duration.is_some_and(|d| !d.valid() || d <= MusicalTime::ZERO)
    {
        return Err(absage(
            "Clipanfang und Länge müssen gültig und nichtnegativ sein; die Länge ist positiv",
        ));
    }
    let sicht = ebene(project, pfad).map_err(absage)?;
    let old = clip_von(project, id)?.clone();
    if old.arrangement_id != sicht.arrangement.id {
        return Err(absage("Der Clip gehört nicht zur adressierten Ebene"));
    }
    let Some(duration) = duration else {
        let end = plus(start, old.duration)?;
        project
            .clips
            .iter_mut()
            .find(|c| c.id == *id)
            .ok_or_else(|| absage("Clip fehlt"))?
            .start = start;
        project
            .arrangements
            .iter_mut()
            .find(|a| a.id == old.arrangement_id)
            .ok_or_else(|| absage("Arrangement fehlt"))?
            .length = sicht.arrangement.length.max(end);
        return Ok("Clip in der gemeinsamen Quelle verschoben".into());
    };
    if matches!(&old.content, ClipContent::Arrangement { .. }) {
        return trimmen(project, id, start, duration);
    }
    let mut new = old.clone();
    new.start = start;
    new.duration = duration;
    match &mut new.content {
        ClipContent::Audio {
            source_start,
            source_duration,
            warp,
            ..
        } => {
            let clock = TempoIndex::new(&project.tempo, 48_000)
                .map_err(|error| absage(error.to_string()))?;
            let old_global = plus(sicht.global_versatz, old.start)?;
            let new_global = plus(sicht.global_versatz, start)?;
            let end_global = plus(new_global, duration)?;
            let seconds = |time: MusicalTime| -> Result<f64, EditError> {
                if time < MusicalTime::ZERO {
                    Ok(time.quarters() * 60.0 / project.tempo.0[0].bpm)
                } else {
                    clock
                        .seconds_at(time)
                        .map_err(|error| absage(error.to_string()))
                }
            };
            let delta = seconds(new_global)? - seconds(old_global)?;
            let span = seconds(end_global)? - seconds(new_global)?;
            let old_source = source_start.0;
            if warp.enabled && (warp.context.is_some() || !warp.markers.is_empty()) {
                let mut context = full_context(warp, old_source, source_duration.0, old.duration)?;
                let origin_bars = context
                    .uhrursprung_takt(old_global.quarters() / 4.0, old_source, |bar| {
                        let time = MusicalTime::from_quarters(bar * 4.0)?;
                        seconds(time).map_err(|error| error.message)
                    })
                    .map_err(absage)?;
                let original_global =
                    MusicalTime::from_quarters(origin_bars * 4.0).map_err(absage)?;
                let origin_seconds = seconds(original_global)?;
                let map = WarpAbbildung::neu_mit_zeiten(&context, warp.ratio, |bar| {
                    let local = MusicalTime::from_quarters(bar * 4.0)?;
                    let global = plus(original_global, local).map_err(|error| error.message)?;
                    seconds(global)
                        .map(|value| value - origin_seconds)
                        .map_err(|error| error.message)
                })
                .map_err(absage)?;
                let output_start = map.ausgabezeit(old_source) + delta;
                let source = map.quellzeit(output_start);
                let end = map.quellzeit(output_start + span);
                context.takt_an_quelle(source).map_err(absage)?;
                context.takt_an_quelle(end).map_err(absage)?;
                *source_start = SourceTime(source);
                *source_duration = SourceTime(end - source);
                let shift = minus(start, old.start)?;
                warp.markers.retain_mut(|marker| {
                    let Ok(position) = minus(marker.position, shift) else {
                        return false;
                    };
                    marker.position = position;
                    marker.position >= MusicalTime::ZERO
                        && marker.position <= duration
                        && marker.source.0 >= source
                        && marker.source.0 <= end
                });
                context.phase_takt =
                    Some((new_global.quarters() - original_global.quarters()) / 4.0);
                context.pruefe_struktur().map_err(absage)?;
                warp.context = Some(context);
            } else {
                let ratio = if warp.enabled { warp.ratio } else { 1.0 };
                *source_start = SourceTime(old_source + delta / ratio);
                *source_duration = SourceTime(span / ratio);
                let shift = minus(start, old.start)?;
                warp.markers.retain_mut(|marker| {
                    let Ok(position) = minus(marker.position, shift) else {
                        return false;
                    };
                    marker.position = position;
                    marker.position >= MusicalTime::ZERO
                        && marker.position <= duration
                        && marker.source.0 >= source_start.0
                        && marker.source.0 <= source_start.0 + source_duration.0
                });
            }
        }
        ClipContent::Pattern {
            pattern_id,
            offset,
            loop_length,
            phase,
        } => {
            let pattern = project
                .patterns
                .iter()
                .find(|p| p.id == *pattern_id)
                .ok_or_else(|| absage("Patternquelle fehlt"))?;
            let shift = minus(start, old.start)?;
            if let Some(length) = loop_length {
                *phase = aus_einheiten(
                    (einheiten(*phase) + einheiten(shift)).rem_euclid(einheiten(*length)),
                )?;
            } else {
                *offset = plus(*offset, shift)?;
                if *offset < MusicalTime::ZERO || plus(*offset, duration)? > pattern.length {
                    return Err(absage(
                        "Der getrimmte Patternclip liegt außerhalb seiner Musterquelle",
                    ));
                }
            }
        }
        ClipContent::Automation { offset, .. } => {
            if !offset.valid() || *offset < MusicalTime::ZERO {
                return Err(absage("Das Automationsquellfenster ist ungueltig"));
            }
            *offset = plus(*offset, minus(start, old.start)?)?;
            if !offset.valid() || *offset < MusicalTime::ZERO || !plus(*offset, duration)?.valid() {
                return Err(absage(
                    "Das Automationsquellfenster liegt ausserhalb des Projektbereichs",
                ));
            }
        }
        ClipContent::Arrangement { .. } => unreachable!("oben auf dem Gruppenweg"),
    }
    let end = plus(start, duration)?;
    let outer = arrangement_von(project, &old.arrangement_id)?.length;
    *project
        .clips
        .iter_mut()
        .find(|c| c.id == *id)
        .ok_or_else(|| absage("Clip fehlt"))? = new;
    project
        .arrangements
        .iter_mut()
        .find(|a| a.id == old.arrangement_id)
        .ok_or_else(|| absage("Arrangement fehlt"))?
        .length = outer.max(end);
    Ok("Clip in der gemeinsamen Quelle getrimmt".into())
}

fn full_context(
    warp: &Warp,
    start: f64,
    duration: f64,
    length: MusicalTime,
) -> Result<WarpKontext, EditError> {
    if let Some(context) = &warp.context {
        return Ok(context.clone());
    }
    let bars = length.quarters() / 4.0;
    let mut punkte = vec![WarpPunkt {
        quelle_s: start,
        takt: 0.0,
    }];
    for marker in &warp.markers {
        let bar = marker.position.quarters() / 4.0;
        if (marker.source.0 == start && bar == 0.0)
            || (marker.source.0 == start + duration && bar == bars)
        {
            continue;
        }
        punkte.push(WarpPunkt {
            quelle_s: marker.source.0,
            takt: bar,
        });
    }
    punkte.push(WarpPunkt {
        quelle_s: start + duration,
        takt: bars,
    });
    let context = WarpKontext {
        punkte,
        phase_takt: Some(0.0),
    };
    context.pruefe_struktur().map_err(absage)?;
    Ok(context)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::bearbeitung::{Strukturwunsch, strukturieren};
    use crate::projekt::{TempoMap, zeit::TempoPoint};
    fn id(value: &str) -> ObjectId {
        ObjectId(value.into())
    }
    fn pfad() -> Vec<Instanzschritt> {
        vec![
            Instanzschritt {
                clip: id("aussen"),
                wiederholung: 0,
            },
            Instanzschritt {
                clip: id("gruppe"),
                wiederholung: 0,
            },
        ]
    }
    #[test]
    fn audio_fronttrim_verwendet_die_echte_globale_tempokarte() {
        let mut p = crate::projekt::navigation::tests::testprojekt();
        p.tempo = TempoMap::constant(120.0);
        p.tempo.0.push(TempoPoint {
            at: MusicalTime::ticks(2100),
            bpm: 240.0,
        });
        let before = p.clone();
        strukturieren(
            &mut p,
            &Strukturwunsch::BlattTrimmen {
                pfad: pfad(),
                clip: id("audioclip"),
                start: MusicalTime::ticks(1500),
                duration: MusicalTime::ticks(400),
            },
        )
        .unwrap();
        let clip = p.clips.iter().find(|c| c.id == id("audioclip")).unwrap();
        let ClipContent::Audio {
            source_start,
            source_duration,
            ..
        } = &clip.content
        else {
            panic!("Audio fehlt")
        };
        assert!(
            (source_start.0 - 0.078125).abs() < 1e-12,
            "Quelle folgt beiden Tempointervallen"
        );
        assert!((source_duration.0 - 400.0 * 0.25 / 960.0).abs() < 1e-12);
        assert_eq!(p.clips[..4], before.clips[..4]);
        assert_eq!(p.edit_revision, before.edit_revision + 1);
        assert_eq!(clip.processing, before.clips[4].processing);
    }
    #[test]
    fn pattern_fronttrim_bewahrt_loopfenster_und_phase_statt_noten_umzuschreiben() {
        let mut p = crate::projekt::navigation::tests::testprojekt();
        let clip = p
            .clips
            .iter_mut()
            .find(|c| c.id == id("patternclip"))
            .unwrap();
        clip.duration = MusicalTime::ticks(1800);
        let ClipContent::Pattern { loop_length, .. } = &mut clip.content else {
            panic!("Pattern fehlt")
        };
        *loop_length = Some(MusicalTime::ticks(960));
        let before = p.clone();
        strukturieren(
            &mut p,
            &Strukturwunsch::BlattTrimmen {
                pfad: pfad(),
                clip: id("patternclip"),
                start: MusicalTime::ticks(340),
                duration: MusicalTime::ticks(1560),
            },
        )
        .unwrap();
        let clip = p.clips.iter().find(|c| c.id == id("patternclip")).unwrap();
        let ClipContent::Pattern {
            offset,
            loop_length,
            phase,
            ..
        } = &clip.content
        else {
            panic!("Pattern fehlt")
        };
        assert_eq!(*offset, MusicalTime::ZERO);
        assert_eq!(*loop_length, Some(MusicalTime::ticks(960)));
        assert_eq!(*phase, MusicalTime::ticks(240));
        assert_eq!(
            p.patterns, before.patterns,
            "gemeinsame Notenquelle bleibt unverändert"
        );
        assert_eq!(
            plus(clip.start, clip.duration).unwrap(),
            MusicalTime::ticks(1900)
        );

        // Tatsächliche Note-On-Planung: der nächste Loop bleibt am alten
        // Quellereignis 100 + 960 + 125, nicht bei 340 + 960 + 125.
        let plan = crate::projekt::planung::compile_project(&p, 48_000).unwrap();
        let note = plan.registry.handle(&id("note")).unwrap();
        let container = plan.registry.handle(&id("patternclip")).unwrap();
        let erwartet = plan
            .global_arrangement
            .frame_at(MusicalTime::ticks(1885))
            .unwrap();
        let verschoben = plan
            .global_arrangement
            .frame_at(MusicalTime::ticks(2125))
            .unwrap();
        let mut planner =
            crate::projekt::planung::BlockPlanner::new(plan.global_arrangement).unwrap();
        planner.seek(MusicalTime::ZERO).unwrap();
        let mut payload = crate::projekt::planung::CallbackPayload::with_capacity(256);
        planner
            .plan_block(0, (verschoben + 1) as u32, &mut payload)
            .unwrap();
        let note_ons: Vec<_> = payload
            .events()
            .iter()
            .filter(|event| {
                event.kind == crate::projekt::planung::CallbackEventKind::NoteOn
                    && event.identity.event == note
                    && event.identity.container == container
            })
            .map(|event| u64::from(event.sample_offset))
            .collect();
        assert_eq!(
            note_ons,
            vec![erwartet],
            "Fronttrim erhält den nächsten tatsächlichen Loop-Auslöser"
        );

        let persisted = serde_json::to_string(&p).unwrap();
        assert_eq!(
            crate::projekt::migration::decode(&persisted, "phase-reload").unwrap(),
            p
        );
    }
    #[test]
    fn falsche_ebene_oder_unmoeglicher_trim_bleiben_atomare_absagen() {
        let mut p = crate::projekt::navigation::tests::testprojekt();
        let before = p.clone();
        assert!(
            strukturieren(
                &mut p,
                &Strukturwunsch::Verschieben {
                    pfad: vec![],
                    clip: id("patternclip"),
                    start: MusicalTime::ticks(10)
                }
            )
            .is_err()
        );
        assert_eq!(p, before);
        assert!(
            strukturieren(
                &mut p,
                &Strukturwunsch::BlattTrimmen {
                    pfad: pfad(),
                    clip: id("patternclip"),
                    start: MusicalTime::ticks(2000),
                    duration: MusicalTime::ticks(1000)
                }
            )
            .is_err()
        );
        assert_eq!(p, before);
        strukturieren(
            &mut p,
            &Strukturwunsch::Verschieben {
                pfad: pfad(),
                clip: id("patternclip"),
                start: MusicalTime {
                    tick: 200,
                    sub_tick: 23,
                },
            },
        )
        .unwrap();
        let moved = p.clips.iter().find(|c| c.id == id("patternclip")).unwrap();
        assert_eq!(
            moved.content, before.clips[3].content,
            "Verschieben ist kein Quelltrim"
        );
        assert_eq!(
            moved.start,
            MusicalTime {
                tick: 200,
                sub_tick: 23
            }
        );
    }
}
