//! Freie Piano-Roll-Bearbeitung auf dem gemeinsamen Dokument.
//! Quelle und sichtbare Instanz sind explizit adressiert; keine eigene
//! Historie und keine Audiowirkung durch Navigation.

use super::bearbeitung::{
    EditError, EditErrorCode, Strukturwunsch, muster_kopieren, strukturieren,
};
use super::{ClipContent, Note, Noten, ObjectId, Pattern, Project, Shuffle, navigation};
use serde::{Deserialize, Serialize};

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Noteninstanz {
    #[serde(default)]
    pub pfad: Vec<navigation::Instanzschritt>,
    pub clip: ObjectId,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Notenziel {
    pub muster: ObjectId,
    #[serde(default)]
    pub instanz: Option<Noteninstanz>,
}

fn absage(text: impl Into<String>) -> EditError {
    EditError::neu(EditErrorCode::NotApplicable, text)
}

fn muster<'a>(p: &'a Project, ziel: &Notenziel) -> Result<&'a Pattern, EditError> {
    let pattern = p
        .patterns
        .iter()
        .find(|pattern| pattern.id == ziel.muster)
        .ok_or_else(|| {
            EditError::neu(
                EditErrorCode::MissingObject,
                format!("Muster {} fehlt", ziel.muster.0),
            )
        })?;
    if let Some(instanz) = &ziel.instanz {
        let sicht = navigation::ebene(p, &instanz.pfad).map_err(absage)?;
        if !sicht.clips.iter().any(|c| c.clip.id == instanz.clip && matches!(&c.clip.content, ClipContent::Pattern { pattern_id, .. } if pattern_id == &ziel.muster)) {
            return Err(absage("Muster und Patternclip gehoeren nicht zur adressierten Instanz"));
        }
    }
    Ok(pattern)
}

/// Das Muster, wie es in der Oberfläche heisst: sein Platz („Muster 3“), ohne Platz der Name im Dokument. Der Satz steht
/// am Zurück-Knopf, bevor jemand drückt.
fn platzname(p: &Project, muster: &Pattern) -> String {
    p.global_sequencer
        .iter()
        .map(|s| &s.state)
        .chain(p.decks.iter().filter_map(|d| d.sequencer.as_ref()))
        .find_map(|s| s.pattern_ids.iter().position(|id| *id == muster.id))
        .map_or_else(
            || format!("„{}“", muster.name),
            |platz| format!("Muster {}", platz + 1),
        )
}

/// Die Spuren hinter diesen Noten: „Lethe“ oder „Lethe und 2 weitere“, in der Folge des Projekts.
fn spurname(p: &Project, spuren: &std::collections::HashSet<ObjectId>) -> Option<String> {
    let mut namen = p
        .tracks
        .iter()
        .filter(|t| spuren.contains(&t.id))
        .map(|t| t.name.as_str());
    let erste = namen.next()?;
    Some(match namen.count() {
        0 => erste.to_owned(),
        weitere => format!("{erste} und {weitere} weitere"),
    })
}

/// „1 Note gesetzt, 2 entfernt“: Eine Null bleibt weg, „Note“ steht einmal.
fn notensatz(gesetzt: usize, geaendert: usize, entfernt: usize) -> String {
    let mut satz = String::new();
    for (n, was) in [
        (gesetzt, "gesetzt"),
        (geaendert, "geändert"),
        (entfernt, "entfernt"),
    ] {
        if n == 0 {
            continue;
        }
        if satz.is_empty() {
            let wort = if n == 1 { "Note" } else { "Noten" };
            satz = format!("{n} {wort} {was}");
        } else {
            satz.push_str(&format!(", {n} {was}"));
        }
    }
    satz
}

/// Ganze Notenliste einer eindeutig gewaehlten Quelle. Die Oberflaeche kann
/// damit Setzen, Loeschen und Mehrfachgriffe als genau eine Geste sichern.
/// Eigene Noten-, Timing- und Clipboard-Felder werden niemals wegprojiziert.
pub fn setzen(
    p: &mut Project,
    ziel: &Notenziel,
    noten: impl Into<Noten>,
) -> Result<String, EditError> {
    let wo = platzname(p, muster(p, ziel)?);
    let mut neu = p.clone();
    let pattern = neu
        .patterns
        .iter_mut()
        .find(|m| m.id == ziel.muster)
        .ok_or_else(|| absage("Muster fehlt"))?;
    pattern.notes = noten.into();
    neu.edit_revision = neu.edit_revision.saturating_add(1);
    neu.validate().map_err(absage)?;
    *p = neu;
    Ok(format!("{wo}: Noten geändert"))
}

/// Einzelne Noten einer eindeutig gewählten Quelle: Die Noten mit den Kennungen
/// in `weg` verschwinden; jede Note in `setzen` ersetzt die Note mit ihrer Kennung
/// an deren Platz oder kommt, wenn es sie noch nicht gibt, ans Ende. Alle übrigen
/// Noten bleiben, wie und wo sie sind.
pub fn aendern(
    p: &mut Project,
    ziel: &Notenziel,
    weg: &[ObjectId],
    setzen: Vec<Note>,
) -> Result<String, EditError> {
    let platz_im_bild = platzname(p, muster(p, ziel)?);
    if weg.is_empty() && setzen.is_empty() {
        return Err(absage("notenAendern braucht weg oder setzen"));
    }
    let mut genannt = std::collections::HashSet::with_capacity(weg.len() + setzen.len());
    for id in weg.iter().chain(setzen.iter().map(|n| &n.id)) {
        if !genannt.insert(id) {
            return Err(absage(format!(
                "Die Note {} steht doppelt im Auftrag; nichts geschrieben",
                id.0
            )));
        }
    }
    let mut neu = p.clone();
    let pattern = neu
        .patterns
        .iter_mut()
        .find(|m| m.id == ziel.muster)
        .ok_or_else(|| absage("Muster fehlt"))?;
    let platz: std::collections::HashMap<&ObjectId, usize> = pattern
        .notes
        .iter()
        .enumerate()
        .map(|(i, n)| (&n.id, i))
        .collect();
    if let Some(fehlt) = weg.iter().find(|id| !platz.contains_key(id)) {
        return Err(absage(format!(
            "Die Note {} gibt es im Muster nicht; nichts geschrieben",
            fehlt.0
        )));
    }
    let mut spuren: std::collections::HashSet<ObjectId> =
        setzen.iter().map(|n| n.track_id.clone()).collect();
    let mut ersetzt: Vec<(usize, Note)> = Vec::new();
    let mut dazu: Vec<Note> = Vec::new();
    for note in setzen {
        match platz.get(&note.id) {
            Some(&i) => ersetzt.push((i, note)),
            None => dazu.push(note),
        }
    }
    let was = notensatz(dazu.len(), ersetzt.len(), weg.len());
    for (i, note) in ersetzt {
        pattern.notes[i] = note;
    }
    let weg: std::collections::HashSet<&ObjectId> = weg.iter().collect();
    spuren.extend(
        pattern
            .notes
            .iter()
            .filter(|n| weg.contains(&n.id))
            .map(|n| n.track_id.clone()),
    );
    pattern.notes.retain(|n| !weg.contains(&n.id));
    pattern.notes.extend(dazu);
    neu.edit_revision = neu.edit_revision.saturating_add(1);
    neu.validate().map_err(absage)?;
    *p = neu;
    Ok(match spurname(p, &spuren) {
        Some(spur) => format!("{spur}, {platz_im_bild}: {was}"),
        None => format!("{platz_im_bild}: {was}"),
    })
}

/// Setzt den Schwung eines Musters; `None` nimmt ihn ganz weg.
pub fn schwingen(
    p: &mut Project,
    ziel: &Notenziel,
    schwung: Option<Shuffle>,
) -> Result<String, EditError> {
    let wo = platzname(p, muster(p, ziel)?);
    if let Some(s) = &schwung {
        s.validate().map_err(absage)?;
    }
    let satz = match schwung.as_ref().filter(|s| s.on) {
        Some(s) => format!("{wo}: Schwung auf {:.0} %", s.amount * 100.0),
        None => format!("{wo}: Schwung aus"),
    };
    let pattern = p
        .patterns
        .iter_mut()
        .find(|m| m.id == ziel.muster)
        .ok_or_else(|| absage("Muster fehlt"))?;
    pattern.groove.shuffle = schwung;
    p.edit_revision = p.edit_revision.saturating_add(1);
    Ok(satz)
}

/// Setzt die Saat, mit der ein Muster über seine Noten mit Chance würfelt: ein neuer Wurf.
pub fn wuerfeln(p: &mut Project, ziel: &Notenziel, saat: u32) -> Result<String, EditError> {
    let name = muster(p, ziel)?.name.clone();
    let pattern = p
        .patterns
        .iter_mut()
        .find(|m| m.id == ziel.muster)
        .ok_or_else(|| absage("Muster fehlt"))?;
    pattern.groove.seed = u64::from(saat);
    p.edit_revision = p.edit_revision.saturating_add(1);
    Ok(format!("Neuer Wurf in „{name}“"))
}

/// Loest erst alle Gruppenvorfahren und danach genau die gewaehlte
/// Patternclipquelle. Instrumente bleiben gemeinsame Spuren innerhalb der
/// gewaehlten Ebene; Wiederholungen desselben Clipobjekts bleiben zusammen.
/// Ohne Clipinstanz wird eine neue Musterquelle im selben Sequenzer erzeugt,
/// ohne das ausgewaehlte/klingende Muster umzuschalten.
pub fn entkoppeln(p: &mut Project, ziel: &Notenziel) -> Result<Notenziel, EditError> {
    muster(p, ziel)?;
    let mut neu = p.clone();
    let mut neues_ziel = ziel.clone();
    if let Some(instanz) = &ziel.instanz {
        let sicht = navigation::ebene(p, &instanz.pfad).map_err(absage)?;
        let index = sicht
            .clips
            .iter()
            .position(|c| c.clip.id == instanz.clip)
            .ok_or_else(|| absage("Patternclip fehlt"))?;
        let pfad = if instanz.pfad.is_empty() {
            Vec::new()
        } else {
            let (_, pfad) = strukturieren(
                &mut neu,
                &Strukturwunsch::Entkoppeln {
                    pfad: instanz.pfad.clone(),
                },
            )?;
            pfad.ok_or_else(|| absage("Der neue Instanzpfad fehlt"))?
        };
        let aktuelle_sicht = navigation::ebene(&neu, &pfad).map_err(absage)?;
        let clip = aktuelle_sicht
            .clips
            .get(index)
            .ok_or_else(|| absage("Patternclip fehlt nach dem Entkoppeln"))?;
        let ClipContent::Pattern { pattern_id, .. } = &clip.clip.content else {
            return Err(absage("Patternclipquelle fehlt"));
        };
        let neue_muster_id = muster_kopieren(&mut neu, pattern_id)?;
        let clip_id = clip.clip.id.clone();
        let clip = neu
            .clips
            .iter_mut()
            .find(|c| c.id == clip_id)
            .ok_or_else(|| absage("Patternclip fehlt"))?;
        let ClipContent::Pattern { pattern_id, .. } = &mut clip.content else {
            return Err(absage("Patternclipquelle fehlt"));
        };
        *pattern_id = neue_muster_id.clone();
        neues_ziel = Notenziel {
            muster: neue_muster_id,
            instanz: Some(Noteninstanz {
                pfad,
                clip: clip_id,
            }),
        };
    } else {
        neues_ziel.muster = muster_kopieren(&mut neu, &ziel.muster)?;
    }
    neu.edit_revision = p.edit_revision.saturating_add(1);
    neu.validate().map_err(absage)?;
    *p = neu;
    Ok(neues_ziel)
}

#[cfg(test)]
mod tests {
    use super::*;
    fn id(s: &str) -> ObjectId {
        ObjectId(s.into())
    }
    fn ziel() -> Notenziel {
        Notenziel {
            muster: id("muster"),
            instanz: Some(Noteninstanz {
                pfad: vec![
                    navigation::Instanzschritt {
                        clip: id("aussen"),
                        wiederholung: 0,
                    },
                    navigation::Instanzschritt {
                        clip: id("gruppe"),
                        wiederholung: 0,
                    },
                ],
                clip: id("patternclip"),
            }),
        }
    }

    #[test]
    fn noten_mutationen_bewahren_beziehungen_und_haben_exakte_adresse() {
        let mut p = navigation::tests::testprojekt();
        let mut noten = p.patterns[0].notes.clone();
        noten[0].pitch = 72;
        noten[0].velocity = 55;
        noten[0].start = super::super::MusicalTime {
            tick: 140,
            sub_tick: 23,
        };
        noten[0].duration = super::super::MusicalTime::ticks(800);
        let automation = p.patterns[0].automation_ids.clone();
        setzen(&mut p, &ziel(), noten.clone()).unwrap();
        assert_eq!(p.patterns[0].notes, noten);
        assert_eq!(p.patterns[0].automation_ids, automation);
        let alt = p.clone();
        let mut falsch = ziel();
        falsch.instanz.as_mut().unwrap().clip = id("audioclip");
        assert!(setzen(&mut p, &falsch, Noten::default()).is_err());
        assert_eq!(p, alt);
        setzen(&mut p, &ziel(), Noten::default()).unwrap();
        assert!(
            p.patterns[0].notes.is_empty(),
            "Loeschen ist dieselbe atomare Quellmutation"
        );
    }

    /// Der Satz am Zurück-Knopf nennt Spur, Musterplatz und was verschwindet; keine Kennung, keine Null.
    #[test]
    fn der_schritt_nennt_spur_muster_und_was_geschah() {
        let mut p = navigation::tests::testprojekt();
        let note = p.patterns[0].notes[0].clone();
        let spur = p
            .tracks
            .iter()
            .find(|t| t.id == note.track_id)
            .expect("die Note hat eine Spur")
            .name
            .clone();
        let wo = platzname(&p, &p.patterns[0]);
        let mut neue = note.clone();
        neue.id = id("note-neu");
        neue.pitch = 62;
        let satz = aendern(&mut p, &ziel(), &[], vec![neue.clone()]).unwrap();
        assert_eq!(satz, format!("{spur}, {wo}: 1 Note gesetzt"));
        neue.velocity = 33;
        let mut zweite = note.clone();
        zweite.id = id("note-zwei");
        zweite.pitch = 64;
        let weg = std::slice::from_ref(&note.id);
        let satz = aendern(&mut p, &ziel(), weg, vec![neue, zweite]).unwrap();
        assert_eq!(
            satz,
            format!("{spur}, {wo}: 1 Note gesetzt, 1 geändert, 1 entfernt")
        );
        assert_eq!(notensatz(0, 0, 3), "3 Noten entfernt");
    }

    /// Der Platz zählt ab 1, wie die Knöpfe im Studio; wer keinen hat, behält seinen Namen.
    #[test]
    fn das_muster_heisst_wie_sein_platz() {
        let mut p = navigation::tests::testprojekt();
        let mut zweites = p.patterns[0].clone();
        zweites.id = id("muster-platz-zwei");
        let mut fremdes = p.patterns[0].clone();
        fremdes.id = id("muster-ohne-platz");
        fremdes.name = "Zwischenspiel".into();
        p.global_sequencer = Some(crate::projekt::GlobalSequencer {
            id: id("global"),
            track_ids: Vec::new(),
            state: crate::projekt::SequencerState {
                pattern_ids: vec![p.patterns[0].id.clone(), zweites.id.clone()],
                selected_pattern_id: p.patterns[0].id.clone(),
                playing_pattern_id: p.patterns[0].id.clone(),
                chain: Vec::new(),
                chain_enabled: false,
                tempo_bpm: 140.0,
                playing: false,
                gain_db: 0.0,
                groove: p.patterns[0].groove.clone(),
                mix: None,
            },
        });
        assert_eq!(platzname(&p, &zweites), "Muster 2");
        assert_eq!(platzname(&p, &fremdes), "„Zwischenspiel“");
    }

    #[test]
    fn schwung_ist_ein_kleiner_schritt_und_geht_zurueck() {
        let alt = navigation::tests::testprojekt();
        let mut p = alt.clone();
        let schwung = Shuffle {
            on: true,
            amount: 0.58,
            grid: crate::projekt::ShuffleGrid::Sixteenth,
            tracks: Default::default(),
        };
        schwingen(&mut p, &ziel(), Some(schwung.clone())).unwrap();
        assert_eq!(p.patterns[0].notes, alt.patterns[0].notes);
        let schritt = crate::projekt::bearbeitung::difference(&alt, &p).unwrap();
        assert!(
            serde_json::to_string(&schritt.forward).unwrap().len() < 400,
            "der Verlauf trägt den Schwung und nicht das Muster: {:?}",
            schritt.forward
        );
        let mut zurueck = p.clone();
        crate::projekt::bearbeitung::apply(&mut zurueck, &schritt.backward).unwrap();
        assert_eq!(zurueck.patterns, alt.patterns);

        let vorher = p.clone();
        let zuviel = Shuffle {
            amount: 0.8,
            ..schwung
        };
        assert!(schwingen(&mut p, &ziel(), Some(zuviel)).is_err());
        assert_eq!(p, vorher);
    }

    /// Der Verlauf trägt nur die Saat, und Zurück stellt den vorigen Wurf wieder her.
    #[test]
    fn ein_neuer_wurf_ist_ein_kleiner_schritt_und_geht_zurueck() {
        let alt = navigation::tests::testprojekt();
        let mut p = alt.clone();
        wuerfeln(&mut p, &ziel(), u32::MAX).unwrap();
        assert_eq!(p.patterns[0].groove.seed, u64::from(u32::MAX));
        assert_eq!(p.patterns[0].notes, alt.patterns[0].notes);
        p.validate().unwrap();
        let schritt = crate::projekt::bearbeitung::difference(&alt, &p).unwrap();
        assert!(
            serde_json::to_string(&schritt.forward).unwrap().len() < 400,
            "{:?}",
            schritt.forward
        );
        crate::projekt::bearbeitung::apply(&mut p, &schritt.backward).unwrap();
        assert_eq!(p.patterns, alt.patterns);
    }

    #[test]
    fn unabhaengige_patterninstanz_loest_vorfahren_und_original_noten() {
        let mut p = navigation::tests::testprojekt();
        let alt = p.clone();
        let neues_ziel = entkoppeln(&mut p, &ziel()).unwrap();
        assert_ne!(neues_ziel.muster, ziel().muster);
        assert_ne!(neues_ziel.instanz.as_ref().unwrap().clip, id("patternclip"));
        assert_eq!(p.edit_revision, alt.edit_revision + 1);
        let mut noten = muster(&p, &neues_ziel).unwrap().notes.clone();
        noten[0].pitch = 84;
        setzen(&mut p, &neues_ziel, noten).unwrap();
        assert_eq!(p.patterns[0], alt.patterns[0]);
        // Der Clip „gruppe“ (Index 1) zeigt darum auf die eigene Kopie.
        assert_eq!(p.clips[0], alt.clips[0], "der aeussere Clip bleibt");
        assert!(
            matches!(&p.clips[1].content, ClipContent::Arrangement { arrangement_id, .. } if arrangement_id != &id("innen")),
            "gruppe hat eine eigene innere Quelle"
        );
        assert_eq!(
            p.clips[2..alt.clips.len()],
            alt.clips[2..],
            "alte innere Quellen bleiben unveraendert"
        );
        assert_eq!(
            navigation::erreichbare_arrangements(&p).len(),
            p.arrangements.len(),
            "kein Abschnitt bleibt ohne Weg von der Wurzel"
        );
    }

    #[test]
    fn ungueltige_note_oder_gefaelschte_quelle_bleibt_atomar() {
        let mut p = navigation::tests::testprojekt();
        let alt = p.clone();
        let mut noten = p.patterns[0].notes.clone();
        noten[0].pitch = 128;
        assert!(setzen(&mut p, &ziel(), noten).is_err());
        assert_eq!(p, alt);
        let mut falsch = ziel();
        falsch.muster = id("nicht-da");
        assert!(entkoppeln(&mut p, &falsch).is_err());
        assert_eq!(p, alt);
    }
    #[test]
    fn live_musterkopie_behaelt_owner_und_wechselt_nicht_den_transport() {
        let mut p = crate::projekt::migration::migrate(&serde_json::json!({
            "decks":[{"deck":"a", "inhalt":"sequenzer", "sequenzer":{"bpm":120.0,"laeuft":true,"stimmen":4,"muster":[[true],[],[],[]]}}]
        }), "owner").unwrap();
        let alt = p.clone();
        let seq = alt.decks[0].sequencer.as_ref().unwrap();
        let ziel = Notenziel {
            muster: seq.selected_pattern_id.clone(),
            instanz: None,
        };
        let neu = entkoppeln(&mut p, &ziel).unwrap();
        assert_eq!(
            p.patterns
                .iter()
                .find(|m| m.id == neu.muster)
                .unwrap()
                .owner_id,
            Some(p.decks[0].id.clone())
        );
        let danach = p.decks[0].sequencer.as_ref().unwrap();
        assert!(danach.pattern_ids.contains(&neu.muster));
        assert_eq!(danach.selected_pattern_id, seq.selected_pattern_id);
        assert_eq!(danach.playing_pattern_id, seq.playing_pattern_id);
        assert_eq!(p.decks[0].transport, alt.decks[0].transport);
        assert_eq!(p.tracks, alt.tracks, "ein Muster ist kein neues Instrument");
        p.validate().unwrap();
    }
}
