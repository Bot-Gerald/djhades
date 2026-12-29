use super::{EditError, absage, blatt, clip_von, kopie, minus, plus};
use crate::projekt::navigation::{Instanzschritt, ebene};
use crate::projekt::{
    Clip, ClipContent, Fades, MAX_CLIPS, MusicalTime, ObjectId, PitchMode, Project, TrackContent,
};

#[allow(clippy::too_many_arguments)]
pub(super) fn ablegen(
    p: &mut Project,
    pfad: &[Instanzschritt],
    spur: &ObjectId,
    muster: &ObjectId,
    start: MusicalTime,
    duration: MusicalTime,
    schleife: bool,
    unabhaengig: bool,
) -> Result<String, EditError> {
    if !start.valid()
        || start < MusicalTime::ZERO
        || !duration.valid()
        || duration <= MusicalTime::ZERO
    {
        return Err(absage(
            "Musterclip braucht einen gültigen lokalen Anfang und positive Länge",
        ));
    }
    if p.clips.len() >= MAX_CLIPS {
        return Err(absage("Das Projekt enthält bereits die maximale Clipzahl"));
    }
    let sicht = ebene(p, pfad).map_err(absage)?;
    if !sicht.arrangement.track_ids.contains(spur) {
        return Err(absage(
            "Die Instrumentenspur gehört nicht zur adressierten Ebene",
        ));
    }
    let track = p
        .tracks
        .iter()
        .find(|t| &t.id == spur)
        .ok_or_else(|| absage("Instrumentenspur fehlt"))?;
    if !matches!(&track.content, TrackContent::Instrument { .. }) {
        return Err(absage(
            "Musterclips werden auf einer Instrumentenspur abgelegt",
        ));
    }
    let pattern = p
        .patterns
        .iter()
        .find(|m| &m.id == muster)
        .cloned()
        .ok_or_else(|| absage("Musterquelle fehlt"))?;
    if !crate::projekt::navigation::muster_auf_spur(p, &pattern, track) {
        return Err(absage(
            "Muster und Instrumentenspur gehören zu verschiedenen Decks oder Sequenzern",
        ));
    }
    if !schleife && duration > pattern.length {
        return Err(absage(
            "Ein Muster ohne Schleife kann nicht über seine Quellenlänge hinausreichen",
        ));
    }
    let arrangement = sicht.arrangement.id.clone();
    let outer = sicht.arrangement.length;
    let pattern_id = if unabhaengig {
        kopie::muster_kopieren(p, muster)?
    } else {
        muster.clone()
    };
    let id = kopie::neue_clipkennung(p)?;
    p.clips.push(Clip {
        muted: false,
        color: None,
        id,
        name: pattern.name,
        arrangement_id: arrangement.clone(),
        track_id: spur.clone(),
        start,
        duration,
        gain_db: 0.0,
        fades: Fades::default(),
        content: ClipContent::Pattern {
            pattern_id,
            offset: MusicalTime::ZERO,
            loop_length: schleife.then_some(pattern.length),
            phase: MusicalTime::ZERO,
        },
        processing: Vec::new(),
        polarity: false,
        offset_ms: 0.0,
        pitch_semitones: 0.0,
        pitch_mode: PitchMode::Speed,
    });
    let end = plus(start, duration)?;
    p.arrangements
        .iter_mut()
        .find(|a| a.id == arrangement)
        .ok_or_else(|| absage("Arrangement fehlt"))?
        .length = outer.max(end);
    Ok(if unabhaengig {
        "Unabhängiges Muster als Clip abgelegt"
    } else {
        "Gemeinsames Muster als Clip abgelegt"
    }
    .into())
}

pub(super) fn teilen(
    p: &mut Project,
    pfad: &[Instanzschritt],
    id: &ObjectId,
    at: MusicalTime,
) -> Result<String, EditError> {
    if p.clips.len() >= MAX_CLIPS {
        return Err(absage("Das Projekt enthält bereits die maximale Clipzahl"));
    }
    let sicht = ebene(p, pfad).map_err(absage)?;
    let old = clip_von(p, id)?.clone();
    if old.arrangement_id != sicht.arrangement.id {
        return Err(absage("Der Musterclip gehört nicht zur adressierten Ebene"));
    }
    if !matches!(&old.content, ClipContent::Pattern { .. }) {
        return Err(absage(
            "patternTeilen braucht einen tatsächlichen Musterclip",
        ));
    }
    let end = plus(old.start, old.duration)?;
    if !at.valid() || at <= old.start || at >= end {
        return Err(absage(
            "Der lokale Schnitt muss strikt innerhalb des Musterclips liegen",
        ));
    }
    let links = minus(at, old.start)?;
    let rechts = minus(end, at)?;
    if old.fades.fade_in > links || old.fades.fade_out > rechts {
        return Err(absage(
            "Eine laufende Clipblende kann nicht innerhalb ihrer Kurve geteilt werden; außerhalb der Blende schneiden",
        ));
    }
    // Derselbe geprüfte Blatttrim rechnet Quelloffset/Loopphase; Noten bleiben unangetastet.
    blatt::bearbeiten(p, pfad, id, at, Some(minus(end, at)?))?;
    let mut right = kopie::clipfenster_kopieren(p, clip_von(p, id)?)?;
    right.fades.fade_in = MusicalTime::ZERO;
    let mut left = old;
    left.duration = links;
    left.fades.fade_out = MusicalTime::ZERO;
    *p.clips
        .iter_mut()
        .find(|c| c.id == *id)
        .ok_or_else(|| absage("Musterclip fehlt"))? = left;
    p.clips.push(right);
    Ok("Musterclip mit fortgesetzter Quellenphase geteilt; beide Fenster verwenden dieselben Noten".into())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::bearbeitung::{Strukturwunsch, apply, difference, strukturieren};
    fn id(s: &str) -> ObjectId {
        ObjectId(s.into())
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
    fn pattern_ablegen_gemeinsam_unabhaengig_und_undo_neuladen() {
        let mut p = crate::projekt::navigation::tests::testprojekt();
        let before = p.clone();
        strukturieren(
            &mut p,
            &Strukturwunsch::PatternAblegen {
                pfad: pfad(),
                spur: id("instrument"),
                muster: id("muster"),
                start: MusicalTime::ticks(2100),
                duration: MusicalTime::ticks(960),
                schleife: true,
                unabhaengig: false,
            },
        )
        .unwrap();
        let shared = p.clips.last().unwrap();
        assert!(
            matches!(&shared.content,ClipContent::Pattern{pattern_id,..}if pattern_id==&id("muster"))
        );
        assert_eq!(p.patterns, before.patterns);
        let tx = difference(&before, &p).unwrap();
        apply(&mut p, &tx.backward).unwrap();
        assert_eq!(p.clips, before.clips);
        assert_eq!(p.patterns, before.patterns);
        strukturieren(
            &mut p,
            &Strukturwunsch::PatternAblegen {
                pfad: pfad(),
                spur: id("instrument"),
                muster: id("muster"),
                start: MusicalTime::ticks(2100),
                duration: MusicalTime::ticks(960),
                schleife: true,
                unabhaengig: true,
            },
        )
        .unwrap();
        let ClipContent::Pattern { pattern_id, .. } = &p.clips.last().unwrap().content else {
            panic!()
        };
        assert_ne!(pattern_id, &id("muster"));
        let copy = p.patterns.iter().find(|m| &m.id == pattern_id).unwrap();
        assert_eq!(copy.notes.len(), before.patterns[0].notes.len());
        assert_ne!(copy.notes[0].id, before.patterns[0].notes[0].id);
        assert_eq!(copy.notes[0].track_id, before.patterns[0].notes[0].track_id);
        let json = serde_json::to_string(&p).unwrap();
        assert_eq!(
            crate::projekt::migration::decode(&json, "ablegen-reload").unwrap(),
            p
        );
    }
    #[test]
    fn pattern_split_behaelt_quelle_phase_und_absagen_atomar() {
        let mut p = crate::projekt::navigation::tests::testprojekt();
        let c = p
            .clips
            .iter_mut()
            .find(|c| c.id == id("patternclip"))
            .unwrap();
        let ClipContent::Pattern {
            loop_length, phase, ..
        } = &mut c.content
        else {
            panic!()
        };
        *loop_length = Some(MusicalTime::ticks(480));
        *phase = MusicalTime::ticks(60);
        let before = p.clone();
        strukturieren(
            &mut p,
            &Strukturwunsch::PatternTeilen {
                pfad: pfad(),
                clip: id("patternclip"),
                at: MusicalTime::ticks(700),
            },
        )
        .unwrap();
        let left = p.clips.iter().find(|c| c.id == id("patternclip")).unwrap();
        let right = p.clips.last().unwrap();
        assert_eq!(plus(left.start, left.duration).unwrap(), right.start);
        assert_eq!(
            plus(right.start, right.duration).unwrap(),
            plus(before.clips[3].start, before.clips[3].duration).unwrap()
        );
        let ClipContent::Pattern {
            pattern_id, phase, ..
        } = &right.content
        else {
            panic!()
        };
        assert_eq!(pattern_id, &id("muster"));
        assert_eq!(*phase, MusicalTime::ticks(180));
        assert_eq!(p.patterns, before.patterns);
        assert_ne!(left.id, right.id);
        let left_start = left.start;
        let good = p.clone();
        assert!(
            strukturieren(
                &mut p,
                &Strukturwunsch::PatternTeilen {
                    pfad: vec![],
                    clip: id("patternclip"),
                    at: MusicalTime::ticks(300)
                }
            )
            .is_err()
        );
        assert_eq!(p, good);
        assert!(
            strukturieren(
                &mut p,
                &Strukturwunsch::PatternTeilen {
                    pfad: pfad(),
                    clip: id("patternclip"),
                    at: left_start
                }
            )
            .is_err()
        );
        assert_eq!(p, good);
        let json = serde_json::to_string(&p).unwrap();
        assert_eq!(
            crate::projekt::migration::decode(&json, "split-reload").unwrap(),
            p
        );
    }
    #[test]
    fn teilen_erhaelt_tatsaechliche_note_on_off_phase_und_stereo_pcm() {
        use crate::projekt::noten::Notenziel;
        use crate::projekt::planung::{
            BlockPlanner, CallbackEventKind, CallbackPayload, compile_pattern_preview,
            compile_project,
        };
        let mut p = crate::projekt::navigation::tests::testprojekt();
        p.patterns[0].automation_ids.clear();
        let TrackContent::Instrument { instrument } = &mut p
            .tracks
            .iter_mut()
            .find(|t| t.id == id("instrument"))
            .unwrap()
            .content
        else {
            panic!()
        };
        instrument.name = "sub".into();
        let c = p
            .clips
            .iter_mut()
            .find(|c| c.id == id("patternclip"))
            .unwrap();
        let ClipContent::Pattern {
            loop_length, phase, ..
        } = &mut c.content
        else {
            panic!()
        };
        *loop_length = Some(MusicalTime::ticks(480));
        *phase = MusicalTime::ticks(60);
        p.tempo.0.push(crate::projekt::zeit::TempoPoint {
            at: MusicalTime::ticks(1000),
            bpm: 90.0,
        });
        let before = p.clone();
        strukturieren(
            &mut p,
            &Strukturwunsch::PatternTeilen {
                pfad: pfad(),
                clip: id("patternclip"),
                at: MusicalTime::ticks(700),
            },
        )
        .unwrap();
        let notes = |project: &Project| {
            let plan = compile_project(project, 48_000).unwrap();
            let end = plan
                .global_arrangement
                .frame_at(
                    project
                        .arrangements
                        .iter()
                        .find(|a| a.id == project.root_arrangement_id)
                        .unwrap()
                        .length,
                )
                .unwrap();
            let mut planner = BlockPlanner::new(plan.global_arrangement).unwrap();
            planner.seek(MusicalTime::ZERO).unwrap();
            let mut payload = CallbackPayload::with_capacity(1024);
            planner
                .plan_block(0, (end + 1) as u32, &mut payload)
                .unwrap();
            payload
                .events()
                .iter()
                .filter(|e| {
                    matches!(
                        e.kind,
                        CallbackEventKind::NoteOn
                            | CallbackEventKind::NoteOff
                            | CallbackEventKind::TriggerOn
                            | CallbackEventKind::TriggerOff
                    )
                })
                .map(|e| (e.sample_offset, e.kind, e.data))
                .collect::<Vec<_>>()
        };
        assert_eq!(
            notes(&p),
            notes(&before),
            "echte Planereignisse dürfen am inneren Schnitt keine Note verlieren/neu anschlagen"
        );
        let render = |project: &Project| {
            let mut plan = compile_pattern_preview(
                project,
                &Notenziel {
                    muster: id("muster"),
                    instanz: None,
                },
                None,
                48_000,
            )
            .unwrap();
            let normal = compile_project(project, 48_000).unwrap();
            let end = project
                .arrangements
                .iter()
                .find(|a| a.id == project.root_arrangement_id)
                .unwrap()
                .length;
            plan.frames = normal.global_arrangement.frame_at(end).unwrap();
            plan.vorlauf_frames = 0;
            plan.registry = normal.registry;
            plan.timeline = normal.global_arrangement;
            plan.tempo_verlauf = project
                .tempo
                .0
                .iter()
                .skip(1)
                .map(|p| (plan.timeline.frame_at(p.at).unwrap(), p.bpm))
                .collect();
            crate::audio::mustervorhoeren::rendere(
                plan,
                &[],
                &crate::audio::mastermix::Mastermix::default(),
                &mut || false,
            )
            .unwrap()
        };
        let a = render(&before);
        let b = render(&p);
        assert_eq!(a.frames(), b.frames());
        assert!((0..a.frames()).any(|i| a.frame(i).0.abs() > 0.005));
        for i in 0..a.frames() {
            assert_eq!(
                a.frame(i),
                b.frame(i),
                "PCM/Sample {i} vor/nach echtem Schnitt"
            );
        }
        let after = p.clone();
        let tx = difference(&before, &after).unwrap();
        apply(&mut p, &tx.backward).unwrap();
        assert_eq!(
            notes(&p),
            notes(&before),
            "Undo erhält denselben tatsächlichen Notenplan"
        );
        apply(&mut p, &tx.forward).unwrap();
        assert_eq!(notes(&p), notes(&after));
        let json = serde_json::to_string(&p).unwrap();
        let loaded = crate::projekt::migration::decode(&json, "split-pcm").unwrap();
        assert_eq!(notes(&loaded), notes(&after));
    }
}
