//! Musikalische Sequenzerabschnitte verwenden die Unterarrangements. Alle Teiltaten
//! werden von `strukturieren` gemeinsam validiert und gesichert.
use super::{EditError, absage, gruppenclip, kopie, plus, wiederholen};
use crate::projekt::{
    Arrangement, ChannelSettings, Clip, ClipContent, Fades, MusicalTime, ObjectId, PitchMode,
    Project, Track, TrackContent,
};
use serde::Deserialize;

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(tag = "aktion", rename_all = "camelCase", deny_unknown_fields)]
pub enum Abschnittswunsch {
    Anlegen {
        muster: ObjectId,
        name: String,
        start: MusicalTime,
        duration: MusicalTime,
    },
    Umbenennen {
        clip: ObjectId,
        name: String,
    },
    Wiederholen {
        clip: ObjectId,
        start: MusicalTime,
    },
    LeerVerlaengern {
        clip: ObjectId,
        name: String,
        start: MusicalTime,
    },
    Entwickeln {
        clip: ObjectId,
        name: String,
        start: MusicalTime,
    },
}

fn name_pruefen(name: &str) -> Result<String, EditError> {
    let name = name.trim();
    if name.is_empty() || name.chars().count() > 120 || name.chars().any(char::is_control) {
        return Err(absage(
            "Ein Abschnitt braucht einen Namen mit 1 bis 120 Zeichen",
        ));
    }
    Ok(name.into())
}

fn lage_pruefen(start: MusicalTime, duration: MusicalTime) -> Result<(), EditError> {
    if !start.valid()
        || start < MusicalTime::ZERO
        || !duration.valid()
        || duration <= MusicalTime::ZERO
    {
        return Err(absage(
            "Ein Abschnitt braucht einen gültigen Anfang und positive Länge",
        ));
    }
    plus(start, duration)?;
    Ok(())
}

/// Ein Abschnitt liegt auf einer Audiospur; die Instrumentenspuren innen bleiben
/// kanonische Spuren. Keine zweite Klang- oder Notenrechnung in der Oberfläche.
fn einsetzen(
    p: &mut Project,
    name: String,
    start: MusicalTime,
    duration: MusicalTime,
    tracks: Vec<ObjectId>,
    anchor: ObjectId,
) -> Result<ObjectId, EditError> {
    lage_pruefen(start, duration)?;
    let inner = kopie::neue_clipkennung(p)?;
    p.arrangements.push(Arrangement {
        id: inner.clone(),
        name: name.clone(),
        length: duration,
        track_ids: tracks,
        markers: Vec::new(),
        regions: Vec::new(),
    });
    let id = kopie::neue_clipkennung(p)?;
    p.clips.push(Clip {
        id: id.clone(),
        name,
        muted: false,
        color: None,
        arrangement_id: p.root_arrangement_id.clone(),
        track_id: anchor,
        start,
        duration,
        gain_db: 0.0,
        fades: Fades::default(),
        content: ClipContent::Arrangement {
            arrangement_id: inner,
            offset: MusicalTime::ZERO,
            repeats: 1,
        },
        processing: Vec::new(),
        polarity: false,
        offset_ms: 0.0,
        pitch_semitones: 0.0,
        pitch_mode: PitchMode::Speed,
    });
    let root = p
        .arrangements
        .iter_mut()
        .find(|a| a.id == p.root_arrangement_id)
        .ok_or_else(|| absage("Das Hauptarrangement fehlt"))?;
    root.length = root.length.max(plus(start, duration)?);
    Ok(id)
}

pub(super) fn bearbeiten(p: &mut Project, wish: &Abschnittswunsch) -> Result<String, EditError> {
    match wish {
        Abschnittswunsch::Anlegen {
            muster,
            name,
            start,
            duration,
        } => {
            let name = name_pruefen(name)?;
            lage_pruefen(*start, *duration)?;
            let pattern = p
                .patterns
                .iter()
                .find(|m| &m.id == muster)
                .cloned()
                .ok_or_else(|| absage("Die Musterquelle fehlt"))?;
            let tracks: Vec<_> = p
                .tracks
                .iter()
                .filter(|t| crate::projekt::navigation::muster_auf_spur(p, &pattern, t))
                .map(|t| t.id.clone())
                .collect();
            if tracks.is_empty() {
                return Err(absage("Die Musterquelle hat keine Instrumentenspuren"));
            }
            // Eine neutrale Klammer, kein zweites Instrument und kein eigener Audiokern.
            let anchor = kopie::neue_clipkennung(p)?;
            p.tracks.push(Track {
                id: anchor.clone(),
                name: name.clone(),
                enabled: true,
                deck_id: None,
                color: 0x648cb4,
                height: 80.0,
                content: TrackContent::Audio,
                channel: ChannelSettings::default(),
            });
            p.arrangements
                .iter_mut()
                .find(|a| a.id == p.root_arrangement_id)
                .ok_or_else(|| absage("Das Hauptarrangement fehlt"))?
                .track_ids
                .push(anchor.clone());
            let id = einsetzen(p, name, *start, *duration, tracks.clone(), anchor)?;
            let path = [crate::projekt::navigation::Instanzschritt {
                clip: id,
                wiederholung: 0,
            }];
            for track in tracks {
                super::patternblatt::ablegen(
                    p,
                    &path,
                    &track,
                    muster,
                    MusicalTime::ZERO,
                    *duration,
                    true,
                    false,
                )?;
            }
            Ok("Benannten Abschnitt mit gemeinsamer Musterquelle angelegt".into())
        }
        Abschnittswunsch::Umbenennen { clip, name } => {
            let name = name_pruefen(name)?;
            gruppenclip(p, clip)?;
            p.clips
                .iter_mut()
                .find(|c| &c.id == clip)
                .ok_or_else(|| absage("Der Abschnitt fehlt"))?
                .name = name;
            Ok("Abschnitt benannt; andere Verweise behalten ihren Namen".into())
        }
        Abschnittswunsch::Wiederholen { clip, start } => {
            let (source, _, _, _) = gruppenclip(p, clip)?;
            lage_pruefen(*start, source.duration)?;
            wiederholen(p, clip, *start, false)
        }
        Abschnittswunsch::Entwickeln { clip, name, start } => {
            let name = name_pruefen(name)?;
            let (source, _, _, _) = gruppenclip(p, clip)?;
            lage_pruefen(*start, source.duration)?;
            wiederholen(p, clip, *start, true)?;
            p.clips
                .last_mut()
                .ok_or_else(|| absage("Die Abschnittskopie fehlt"))?
                .name = name;
            Ok("Unabhängigen Abschnitt zum Entwickeln angelegt; Noten, Groove und Automation kopiert".into())
        }
        Abschnittswunsch::LeerVerlaengern { clip, name, start } => {
            let name = name_pruefen(name)?;
            let (source, inner, _, _) = gruppenclip(p, clip)?;
            if source.arrangement_id != p.root_arrangement_id {
                return Err(absage(
                    "Leeres Verlängern braucht einen Abschnitt im Hauptarrangement",
                ));
            }
            let tracks = p
                .arrangements
                .iter()
                .find(|a| &a.id == inner)
                .ok_or_else(|| absage("Die Abschnittsquelle fehlt"))?
                .track_ids
                .clone();
            let duration = source.duration;
            let anchor = source.track_id.clone();
            einsetzen(p, name, *start, duration, tracks, anchor)?;
            Ok("Gleich langen leeren Abschnitt angefügt; keine Noten oder Automationspunkte kopiert".into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::bearbeitung::{Strukturwunsch, apply, difference, strukturieren};

    fn id(s: &str) -> ObjectId {
        ObjectId(s.into())
    }
    fn projekt() -> Project {
        let mut p = crate::projekt::navigation::tests::testprojekt();
        p.arrangements[0].track_ids.push(id("instrument"));
        p.validate().unwrap();
        p
    }
    fn tue(p: &mut Project, wish: Abschnittswunsch) {
        strukturieren(p, &Strukturwunsch::Abschnitt(wish)).unwrap();
    }
    fn anlegen(p: &mut Project) -> ObjectId {
        tue(
            p,
            Abschnittswunsch::Anlegen {
                muster: id("muster"),
                name: "Intro".into(),
                start: MusicalTime::ticks(21_000),
                duration: MusicalTime::ticks(4800),
            },
        );
        p.clips
            .iter()
            .find(|c| c.name == "Intro")
            .unwrap()
            .id
            .clone()
    }
    fn innen(p: &Project, clip: &ObjectId) -> ObjectId {
        let ClipContent::Arrangement { arrangement_id, .. } =
            &p.clips.iter().find(|c| &c.id == clip).unwrap().content
        else {
            panic!("Abschnitt erwartet")
        };
        arrangement_id.clone()
    }
    fn roundtrip(before: &Project, after: &Project) {
        let tx = difference(before, after).unwrap();
        let mut undo = after.clone();
        apply(&mut undo, &tx.backward).unwrap();
        assert!(
            difference(before, &undo).unwrap().forward.is_empty(),
            "ein inverser Schritt stellt alle Nutzdaten wieder her"
        );
        apply(&mut undo, &tx.forward).unwrap();
        assert!(difference(after, &undo).unwrap().forward.is_empty());
        let json = serde_json::to_string(after).unwrap();
        assert_eq!(
            crate::projekt::migration::decode(&json, "abschnitt-reload").unwrap(),
            *after
        );
    }

    #[test]
    fn ga_abschnitt_anlegen_bewahrt_quelle_und_ist_ein_schritt() {
        let mut p = projekt();
        let before = p.clone();
        let clip = anlegen(&mut p);
        let inner = innen(&p, &clip);
        assert_eq!(p.patterns, before.patterns);
        let clips: Vec<_> = p
            .clips
            .iter()
            .filter(|c| c.arrangement_id == inner)
            .collect();
        assert_eq!(clips.len(), 1);
        assert!(
            matches!(&clips[0].content, ClipContent::Pattern { pattern_id, loop_length: Some(_), .. } if pattern_id == &id("muster"))
        );
        assert_eq!(p.edit_revision, before.edit_revision + 1);
        roundtrip(&before, &p);
    }

    #[test]
    fn ga_drei_modi_unterscheiden_quellen_noten_groove_automation_und_undo() {
        let mut source = projekt();
        let clip = anlegen(&mut source);
        let inner = innen(&source, &clip);
        for action in ["wiederholen", "leerVerlaengern", "entwickeln"] {
            let mut p = source.clone();
            let wish = match action {
                "wiederholen" => Abschnittswunsch::Wiederholen {
                    clip: clip.clone(),
                    start: MusicalTime::ticks(25_800),
                },
                "leerVerlaengern" => Abschnittswunsch::LeerVerlaengern {
                    clip: clip.clone(),
                    name: "Pause".into(),
                    start: MusicalTime::ticks(25_800),
                },
                _ => Abschnittswunsch::Entwickeln {
                    clip: clip.clone(),
                    name: "Rückkehr".into(),
                    start: MusicalTime::ticks(25_800),
                },
            };
            tue(&mut p, wish);
            let new_clip = p.clips.last().unwrap().id.clone();
            let new_inner = innen(&p, &new_clip);
            assert_eq!(p.clips.last().unwrap().duration, MusicalTime::ticks(4800));
            assert_eq!(p.edit_revision, source.edit_revision + 1);
            assert_eq!(p.patterns[0], source.patterns[0]);
            if action == "wiederholen" {
                assert_eq!(new_inner, inner);
                assert_eq!(p.patterns, source.patterns);
                assert_eq!(p.automation, source.automation);
            } else if action == "leerVerlaengern" {
                assert_ne!(new_inner, inner);
                assert!(!p.clips.iter().any(|c| c.arrangement_id == new_inner));
                assert_eq!(p.patterns, source.patterns);
                assert_eq!(p.automation, source.automation);
            } else {
                assert_ne!(new_inner, inner);
                let content = p
                    .clips
                    .iter()
                    .find(|c| c.arrangement_id == new_inner)
                    .unwrap();
                let ClipContent::Pattern { pattern_id, .. } = &content.content else {
                    panic!()
                };
                let copy = p.patterns.iter().find(|m| &m.id == pattern_id).unwrap();
                assert_ne!(copy.id, id("muster"));
                assert_eq!(copy.notes.len(), source.patterns[0].notes.len());
                assert_eq!(copy.notes[0].pitch, source.patterns[0].notes[0].pitch);
                assert_ne!(copy.notes[0].id, source.patterns[0].notes[0].id);
                assert_eq!(copy.groove, source.patterns[0].groove);
                assert_ne!(copy.automation_ids, source.patterns[0].automation_ids);
                assert_eq!(
                    p.automation.last().unwrap().points[0].value,
                    source.automation[0].points[0].value
                );
            }
            roundtrip(&source, &p);
        }
    }

    #[test]
    fn ga_abschnitt_name_und_fehler_sind_atomare_griffe() {
        let mut p = projekt();
        let clip = anlegen(&mut p);
        let before = p.clone();
        tue(
            &mut p,
            Abschnittswunsch::Umbenennen {
                clip: clip.clone(),
                name: "Höhepunkt".into(),
            },
        );
        assert_eq!(
            p.clips.iter().find(|c| c.id == clip).unwrap().name,
            "Höhepunkt"
        );
        roundtrip(&before, &p);
        for wish in [
            Abschnittswunsch::Anlegen {
                muster: id("fehlt"),
                name: "Intro".into(),
                start: MusicalTime::ZERO,
                duration: MusicalTime::ticks(960),
            },
            Abschnittswunsch::Umbenennen {
                clip: clip.clone(),
                name: "  ".into(),
            },
            Abschnittswunsch::Wiederholen {
                clip: clip.clone(),
                start: MusicalTime::ticks(-1),
            },
            Abschnittswunsch::Entwickeln {
                clip: id("fehlt"),
                name: "Leadteil".into(),
                start: MusicalTime::ZERO,
            },
        ] {
            let old = p.clone();
            assert!(strukturieren(&mut p, &Strukturwunsch::Abschnitt(wish)).is_err());
            assert_eq!(p, old);
        }
    }

    #[test]
    fn ga_abschnitt_draht_ist_additiv_und_streng() {
        let good = serde_json::json!({"aktion":"wiederholen","clip":"eins","start":{"tick":960,"subTick":17}});
        assert!(serde_json::from_value::<Abschnittswunsch>(good.clone()).is_ok());
        let mut bad = good;
        bad["automatischVariieren"] = serde_json::json!(true);
        assert!(serde_json::from_value::<Abschnittswunsch>(bad).is_err());
        assert!(
            serde_json::from_value::<Abschnittswunsch>(serde_json::json!({"aktion":"tanzen"}))
                .is_err()
        );
    }
}
