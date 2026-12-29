//! Schnitte in Schnitten: Gruppieren, Aufloesen, Verknuepfen, Kopieren, Trimmen und
//! Instanzpfade entkoppeln.
//!
//! Warum diese Strukturtaten in der Engine liegen und nicht in der
//! Oberflaeche. Ein Unterarrangement beruehrt drei Listen des Dokuments
//! auf einmal (Arrangements, Spuren, Clips) und muss danach die
//! Verschachtelungsgrenzen einhalten. Zwei Fassungen dieser Rechnung — eine
//! im Browser, eine hier — waeren zwei Wahrheiten darueber, wo ein Ton
//! liegt. Die Oberflaeche schickt darum die Absicht, nicht das Ergebnis.

use super::{EditError, EditErrorCode, kopie};
use crate::projekt::navigation::{Instanzschritt, ebene, erreichbare_arrangements};
use crate::projekt::{
    Arrangement, Clip, ClipContent, MAX_CLIPS, MAX_TRACKS_PER_ARRANGEMENT, MusicalTime, ObjectId,
    Project, Track,
};

#[path = "blatt.rs"]
mod blatt;

#[path = "patternblatt.rs"]
mod patternblatt;

#[path = "zeitbereich.rs"]
mod zeitbereich;

#[path = "schnitt_taten.rs"]
mod schnitt_taten;

#[path = "abschnitte.rs"]
mod abschnitte;
pub use abschnitte::Abschnittswunsch;

const SUBTICKS: i128 = 1i128 << 32;

fn einheiten(zeit: MusicalTime) -> i128 {
    i128::from(zeit.tick) * SUBTICKS + i128::from(zeit.sub_tick)
}

fn aus_einheiten(wert: i128) -> Result<MusicalTime, EditError> {
    let tick = i64::try_from(wert.div_euclid(SUBTICKS)).map_err(|_| {
        EditError::neu(
            EditErrorCode::NotApplicable,
            "Diese Zeit liegt außerhalb des Zahlenbereichs des Projekts",
        )
    })?;
    Ok(MusicalTime {
        tick,
        sub_tick: wert.rem_euclid(SUBTICKS) as u32,
    })
}

fn plus(a: MusicalTime, b: MusicalTime) -> Result<MusicalTime, EditError> {
    aus_einheiten(einheiten(a) + einheiten(b))
}

fn minus(a: MusicalTime, b: MusicalTime) -> Result<MusicalTime, EditError> {
    aus_einheiten(einheiten(a) - einheiten(b))
}

fn absage(text: impl Into<String>) -> EditError {
    EditError::neu(EditErrorCode::NotApplicable, text)
}

fn fehlt(was: &str, id: &ObjectId) -> EditError {
    EditError::neu(
        EditErrorCode::MissingObject,
        format!("{was} {} gibt es nicht", id.0),
    )
}

/// Eine Tat je Aufruf, wie in der Rastersicht.
#[derive(Debug, Clone, PartialEq)]
pub enum Strukturwunsch {
    /// Benannte musikalische Sequenzerabschnitte, ein gemeinsamer Undo-Schritt.
    Abschnitt(Abschnittswunsch),
    /// Ausdrueckliche Schnittabsicht, kanonische IDs und vorhandene Quellrechnung.
    Schnitt(Box<schnitt_taten::Tat>),
    /// Eine Zeitspanne im Hauptarrangement mitsamt ihren zeitgebundenen Daten entfernen.
    ZeitEntfernen { von: MusicalTime, bis: MusicalTime },
    /// Diese Clips werden ein Abschnitt mit diesem Namen.
    Gruppieren { clips: Vec<ObjectId>, name: String },
    /// Dieser Gruppenclip gibt seinen Inhalt wieder nach aussen.
    Aufloesen { clip: ObjectId },
    /// Eine verknuepfte Wiederholung: dasselbe Unterarrangement noch
    /// einmal. Wer drinnen etwas aendert, aendert beide.
    Verknuepfen { clip: ObjectId, start: MusicalTime },
    /// Eine eigenstaendige Kopie: ein zweites Unterarrangement mit
    /// demselben Inhalt. Wer drinnen etwas aendert, aendert nur diese.
    Kopieren { clip: ObjectId, start: MusicalTime },
    /// Loest die Quellen entlang des Instanzpfads. Wiederholungen desselben
    /// Clipobjekts bleiben eine gemeinsame Clipinstanz; keine neue Kante.
    Entkoppeln { pfad: Vec<Instanzschritt> },
    /// Lokale Lage eines realen Clips in einer adressierten gemeinsamen Ebene.
    Verschieben {
        pfad: Vec<Instanzschritt>,
        clip: ObjectId,
        start: MusicalTime,
    },
    /// Blatt-/Gruppenfenster mit exakten Zeiten; Audio-/Patternoffset folgt in der Engine.
    BlattTrimmen {
        pfad: Vec<Instanzschritt>,
        clip: ObjectId,
        start: MusicalTime,
        duration: MusicalTime,
    },
    /// Eine reale Musterinstanz auf der lokalen Instrumentenspur ablegen.
    PatternAblegen {
        pfad: Vec<Instanzschritt>,
        spur: ObjectId,
        muster: ObjectId,
        start: MusicalTime,
        duration: MusicalTime,
        schleife: bool,
        unabhaengig: bool,
    },
    /// Zwei bearbeitbare Fenster derselben Musterquelle mit fortgesetzter Phase.
    PatternTeilen {
        pfad: Vec<Instanzschritt>,
        clip: ObjectId,
        at: MusicalTime,
    },
    /// Aeusseres Trimmen: derselbe Inhalt, ein anderer Ausschnitt.
    Trimmen {
        clip: ObjectId,
        start: MusicalTime,
        duration: MusicalTime,
    },
}

/// Strukturtat und Protokollsatz; Entkoppeln quittiert den aktualisierten
/// Instanzpfad, damit die Ansicht mit neuen inneren Kennungen weiterliest.
pub fn strukturieren(
    project: &mut Project,
    wunsch: &Strukturwunsch,
) -> Result<(String, Option<Vec<Instanzschritt>>), EditError> {
    let mut naechste = project.clone();
    let mut neuer_pfad = None;
    let satz = match wunsch {
        Strukturwunsch::Abschnitt(wish) => abschnitte::bearbeiten(&mut naechste, wish)?,
        Strukturwunsch::Schnitt(tat) => schnitt_taten::bearbeiten(&mut naechste, tat)?,
        Strukturwunsch::ZeitEntfernen { von, bis } => {
            zeitbereich::entfernen(&mut naechste, *von, *bis)?
        }
        Strukturwunsch::Gruppieren { clips, name } => gruppieren(&mut naechste, clips, name)?,
        Strukturwunsch::Aufloesen { clip } => aufloesen(&mut naechste, clip)?,
        Strukturwunsch::Verknuepfen { clip, start } => {
            wiederholen(&mut naechste, clip, *start, false)?
        }
        Strukturwunsch::Kopieren { clip, start } => wiederholen(&mut naechste, clip, *start, true)?,
        Strukturwunsch::Entkoppeln { pfad } => {
            let (pfad, geloest) = entkoppeln(&mut naechste, pfad)?;
            neuer_pfad = Some(pfad);
            if geloest == 0 {
                // Kein zweiter Clip benutzt eine Quelle dieses Pfads: Es gibt nichts zu kopieren,
                // und der Satz sagt das.
                "Abschnitt war schon eigenständig – nichts kopiert; Wiederholungen bleiben zusammen"
                    .into()
            } else {
                "Abschnitt und innere Quellen im Instanzpfad unabhängig gemacht; Wiederholungen bleiben zusammen".into()
            }
        }
        Strukturwunsch::Verschieben { pfad, clip, start } => {
            blatt::bearbeiten(&mut naechste, pfad, clip, *start, None)?
        }
        Strukturwunsch::BlattTrimmen {
            pfad,
            clip,
            start,
            duration,
        } => blatt::bearbeiten(&mut naechste, pfad, clip, *start, Some(*duration))?,
        Strukturwunsch::PatternAblegen {
            pfad,
            spur,
            muster,
            start,
            duration,
            schleife,
            unabhaengig,
        } => {
            neuer_pfad = Some(pfad.clone());
            patternblatt::ablegen(
                &mut naechste,
                pfad,
                spur,
                muster,
                *start,
                *duration,
                *schleife,
                *unabhaengig,
            )?
        }
        Strukturwunsch::PatternTeilen { pfad, clip, at } => {
            neuer_pfad = Some(pfad.clone());
            patternblatt::teilen(&mut naechste, pfad, clip, *at)?
        }
        Strukturwunsch::Trimmen {
            clip,
            start,
            duration,
        } => trimmen(&mut naechste, clip, *start, *duration)?,
    };
    naechste.edit_revision = naechste.edit_revision.saturating_add(1);
    // Die Grenzen aus `projekt/mod.rs` stehen in `validate`; ihr Satz ist
    // schon der, den die Oberflaeche zeigen soll.
    naechste.validate().map_err(absage)?;
    *project = naechste;
    Ok((satz, neuer_pfad))
}

/// Eine freie Kennung `<praefix>` oder `<praefix>:<n>`.
fn freie_kennung(project: &Project, praefix: &str) -> ObjectId {
    let belegt = |kandidat: &ObjectId| {
        project.arrangements.iter().any(|a| &a.id == kandidat)
            || project.tracks.iter().any(|t| &t.id == kandidat)
            || project.clips.iter().any(|c| &c.id == kandidat)
    };
    let erste = ObjectId(praefix.to_string());
    if !belegt(&erste) {
        return erste;
    }
    for nummer in 1..100_000u32 {
        let kandidat = ObjectId(format!("{praefix}:{nummer}"));
        if !belegt(&kandidat) {
            return kandidat;
        }
    }
    ObjectId(format!("{praefix}:{}", project.edit_revision))
}

fn clip_von<'a>(project: &'a Project, id: &ObjectId) -> Result<&'a Clip, EditError> {
    project
        .clips
        .iter()
        .find(|clip| &clip.id == id)
        .ok_or_else(|| fehlt("Den Clip", id))
}

fn arrangement_von<'a>(project: &'a Project, id: &ObjectId) -> Result<&'a Arrangement, EditError> {
    project
        .arrangements
        .iter()
        .find(|a| &a.id == id)
        .ok_or_else(|| fehlt("Das Arrangement", id))
}

/// Der Gruppenclip und sein Unterarrangement — oder eine Absage.
fn gruppenclip<'a>(
    project: &'a Project,
    id: &ObjectId,
) -> Result<(&'a Clip, &'a ObjectId, MusicalTime, u32), EditError> {
    let clip = clip_von(project, id)?;
    match &clip.content {
        ClipContent::Arrangement {
            arrangement_id,
            offset,
            repeats,
        } => Ok((clip, arrangement_id, *offset, *repeats)),
        _ => Err(absage(format!(
            "Der Clip {} ist kein Abschnitt, sondern gewöhnlicher Inhalt",
            id.0
        ))),
    }
}

fn gruppieren(
    project: &mut Project,
    auswahl: &[ObjectId],
    name: &str,
) -> Result<String, EditError> {
    if auswahl.is_empty() {
        return Err(absage("Zum Gruppieren gehört mindestens ein Clip"));
    }
    let mut gewaehlt = Vec::with_capacity(auswahl.len());
    for id in auswahl {
        gewaehlt.push(clip_von(project, id)?.clone());
    }
    let aussen = gewaehlt[0].arrangement_id.clone();
    if gewaehlt.iter().any(|clip| clip.arrangement_id != aussen) {
        return Err(absage(
            "Gruppieren geht nur mit Clips aus demselben Arrangement",
        ));
    }
    let von = gewaehlt
        .iter()
        .map(|clip| clip.start)
        .min()
        .unwrap_or(MusicalTime::ZERO);
    let mut bis = von;
    for clip in &gewaehlt {
        bis = bis.max(plus(clip.start, clip.duration)?);
    }
    let laenge = minus(bis, von)?;
    if laenge <= MusicalTime::ZERO {
        return Err(absage("Die Auswahl hat keine Länge"));
    }

    let aussen_spuren: Vec<ObjectId> = arrangement_von(project, &aussen)?
        .track_ids
        .iter()
        .filter(|id| gewaehlt.iter().any(|clip| &&clip.track_id == id))
        .cloned()
        .collect();
    if aussen_spuren.len() > MAX_TRACKS_PER_ARRANGEMENT {
        return Err(absage(format!(
            "Ein Abschnitt fasst höchstens {MAX_TRACKS_PER_ARRANGEMENT} Spuren; die Auswahl liegt auf {}",
            aussen_spuren.len()
        )));
    }
    if project.clips.len() + 1 > MAX_CLIPS {
        return Err(absage(format!(
            "Ein Projekt fasst höchstens {MAX_CLIPS} Clips"
        )));
    }

    let nested_id = freie_kennung(project, &format!("{}:arrangement:gruppe", project.id.0));
    let mut innen_spuren = Vec::with_capacity(aussen_spuren.len());
    let mut zuordnung: Vec<(ObjectId, ObjectId)> = Vec::with_capacity(aussen_spuren.len());
    for (index, aussen_spur) in aussen_spuren.iter().enumerate() {
        let vorlage = project
            .tracks
            .iter()
            .find(|track| &track.id == aussen_spur)
            .ok_or_else(|| fehlt("Die Spur", aussen_spur))?;
        let innen = Track {
            id: ObjectId(format!("{}:spur:{index}", nested_id.0)),
            // Eine innere Spur gehoert dem Abschnitt, nie einem Deck.
            deck_id: None,
            ..vorlage.clone()
        };
        zuordnung.push((aussen_spur.clone(), innen.id.clone()));
        innen_spuren.push(innen.id.clone());
        project.tracks.push(innen);
    }

    for clip in project
        .clips
        .iter_mut()
        .filter(|clip| auswahl.contains(&clip.id))
    {
        let innen = zuordnung
            .iter()
            .find(|(aussen, _)| aussen == &clip.track_id)
            .map(|(_, innen)| innen.clone())
            .ok_or_else(|| fehlt("Die Spur", &clip.track_id))?;
        clip.arrangement_id = nested_id.clone();
        clip.track_id = innen;
        clip.start = minus(clip.start, von)?;
    }

    project.arrangements.push(Arrangement {
        id: nested_id.clone(),
        name: if name.trim().is_empty() {
            "Abschnitt".into()
        } else {
            name.trim().to_string()
        },
        length: laenge,
        track_ids: innen_spuren,
        markers: Vec::new(),
        regions: Vec::new(),
    });

    let clip_id = freie_kennung(project, &format!("{}:clip", nested_id.0));
    project.clips.push(Clip {
        muted: false,
        color: None,
        id: clip_id,
        name: project
            .arrangements
            .last()
            .map_or_else(|| "Abschnitt".into(), |a| a.name.clone()),
        arrangement_id: aussen.clone(),
        track_id: aussen_spuren[0].clone(),
        start: von,
        duration: laenge,
        gain_db: 0.0,
        fades: crate::projekt::Fades::default(),
        content: ClipContent::Arrangement {
            arrangement_id: nested_id,
            offset: MusicalTime::ZERO,
            repeats: 1,
        },
        processing: Vec::new(),
        // Ein neu angelegter Gruppenclip formt nichts — die Formung sitzt an den Clips
        // in ihm.
        polarity: false,
        offset_ms: 0.0,
        pitch_semitones: 0.0,
        pitch_mode: crate::projekt::PitchMode::Speed,
    });
    if let Some(arrangement) = project.arrangements.iter_mut().find(|a| a.id == aussen) {
        arrangement.length = arrangement.length.max(bis);
    }
    Ok(if auswahl.len() == 1 {
        "1 Clip gruppiert".to_string()
    } else {
        format!("{} Clips gruppiert", auswahl.len())
    })
}

fn aufloesen(project: &mut Project, id: &ObjectId) -> Result<String, EditError> {
    let (clip, nested_id, offset, repeats) = gruppenclip(project, id)?;
    let clip = clip.clone();
    let nested_id = nested_id.clone();
    let nested = arrangement_von(project, &nested_id)?.clone();
    if repeats != 1 || offset != MusicalTime::ZERO || clip.duration != nested.length {
        return Err(absage(
            "Dieser Abschnitt ist beschnitten oder wiederholt; erst auf seine volle Länge ziehen, dann auflösen",
        ));
    }
    if project
        .clips
        .iter()
        .any(|andere| andere.id != clip.id && verweist_auf(andere, &nested_id))
    {
        return Err(absage(
            "Dieser Abschnitt ist mehrfach verknüpft; erst eine eigenständige Kopie daraus machen, dann auflösen",
        ));
    }

    // Innere Spur -> aeussere Spur. Gleicher Name heisst dieselbe Spur.
    let aussen = clip.arrangement_id.clone();
    let mut zuordnung: Vec<(ObjectId, ObjectId)> = Vec::new();
    for innen_id in &nested.track_ids {
        let innen = project
            .tracks
            .iter()
            .find(|track| &track.id == innen_id)
            .ok_or_else(|| fehlt("Die Spur", innen_id))?
            .clone();
        let treffer = arrangement_von(project, &aussen)?
            .track_ids
            .iter()
            .find(|kandidat| {
                project
                    .tracks
                    .iter()
                    .any(|track| &&track.id == kandidat && track.name == innen.name)
            })
            .cloned();
        let ziel = match treffer {
            Some(vorhanden) => vorhanden,
            None => {
                let neu = Track {
                    id: freie_kennung(project, &format!("{}:spur:aufgeloest", aussen.0)),
                    ..innen.clone()
                };
                let neu_id = neu.id.clone();
                project.tracks.push(neu);
                if let Some(arrangement) = project.arrangements.iter_mut().find(|a| a.id == aussen)
                {
                    arrangement.track_ids.push(neu_id.clone());
                }
                neu_id
            }
        };
        zuordnung.push((innen_id.clone(), ziel));
    }

    let mut ende = MusicalTime::ZERO;
    let mut bewegt = 0usize;
    for inner in project
        .clips
        .iter_mut()
        .filter(|inner| inner.arrangement_id == nested_id)
    {
        let ziel = zuordnung
            .iter()
            .find(|(innen, _)| innen == &inner.track_id)
            .map(|(_, aussen)| aussen.clone())
            .ok_or_else(|| fehlt("Die Spur", &inner.track_id))?;
        inner.arrangement_id = aussen.clone();
        inner.track_id = ziel;
        inner.start = plus(inner.start, clip.start)?;
        ende = ende.max(plus(inner.start, inner.duration)?);
        bewegt += 1;
    }
    project.clips.retain(|andere| andere.id != clip.id);
    project.arrangements.retain(|a| a.id != nested_id);
    project
        .tracks
        .retain(|track| !nested.track_ids.contains(&track.id));
    if let Some(arrangement) = project.arrangements.iter_mut().find(|a| a.id == aussen) {
        arrangement.length = arrangement.length.max(ende);
    }
    Ok(if bewegt == 1 {
        "Abschnitt mit 1 Clip aufgelöst".to_string()
    } else {
        format!("Abschnitt mit {bewegt} Clips aufgelöst")
    })
}

fn verweist_auf(clip: &Clip, arrangement: &ObjectId) -> bool {
    matches!(&clip.content, ClipContent::Arrangement { arrangement_id, .. } if arrangement_id == arrangement)
}

/// Verknuepfte Wiederholung (`eigenstaendig = false`) oder eigene Kopie.
fn wiederholen(
    project: &mut Project,
    id: &ObjectId,
    start: MusicalTime,
    eigenstaendig: bool,
) -> Result<String, EditError> {
    let (clip, nested_id, offset, repeats) = gruppenclip(project, id)?;
    let clip = clip.clone();
    let nested_id = nested_id.clone();
    let mut ziel_arrangement = nested_id.clone();
    if project.clips.len() + 1 > MAX_CLIPS {
        return Err(absage(format!(
            "Ein Projekt fasst höchstens {MAX_CLIPS} Clips"
        )));
    }
    if eigenstaendig {
        ziel_arrangement = kopie::arrangement_kopieren(project, &nested_id, 1)?.arrangement;
    }
    let mut neuer_clip = Clip {
        start,
        arrangement_id: clip.arrangement_id.clone(),
        content: ClipContent::Arrangement {
            arrangement_id: ziel_arrangement,
            offset,
            repeats,
        },
        ..clip.clone()
    };
    kopie::clip_kennungen_kopieren(project, &mut neuer_clip)?;
    project.clips.push(neuer_clip);
    let ende = plus(start, clip.duration)?;
    if let Some(arrangement) = project
        .arrangements
        .iter_mut()
        .find(|a| a.id == clip.arrangement_id)
    {
        arrangement.length = arrangement.length.max(ende);
    }
    Ok(if eigenstaendig {
        "Abschnitt als eigenständige Kopie eingesetzt".into()
    } else {
        "Abschnitt verknüpft wiederholt".into()
    })
}

/// Benutzt ausser `clip` noch ein zweiter erreichbarer Clip diese Quelle?
/// Wiederholungen desselben Clips zaehlen nicht: Sie sind eine Instanz.
fn von_zweitem_clip_benutzt(project: &Project, clip: &ObjectId, quelle: &ObjectId) -> bool {
    let erreichbar = erreichbare_arrangements(project);
    project.clips.iter().any(|andere| {
        &andere.id != clip
            && erreichbar.contains(&andere.arrangement_id)
            && verweist_auf(andere, quelle)
    })
}

/// Zuerst wird der vollstaendige Pfad auf dem alten Dokument geprueft.
/// Danach bekommt jede Stufe eine eigene Quelle, die sie noch mit einem
/// zweiten Clip teilt; sonst bliebe ein tief gewaehlter Clip ueber gemeinsam
/// genutzte Vorfahren oder Geschwister verbunden. Alle Positionen,
/// Wiederholungen, Fades und Pegel bleiben.
fn entkoppeln(
    project: &mut Project,
    pfad: &[Instanzschritt],
) -> Result<(Vec<Instanzschritt>, usize), EditError> {
    if pfad.is_empty() {
        return Err(absage("Entkoppeln braucht einen Abschnitt im Instanzpfad"));
    }
    ebene(project, pfad).map_err(absage)?;
    let mut neuer_pfad = pfad.to_vec();
    let mut geloest = 0usize;
    for index in 0..neuer_pfad.len() {
        let clip_id = neuer_pfad[index].clip.clone();
        let (_, quelle, _, _) = gruppenclip(project, &clip_id)?;
        let quelle = quelle.clone();
        if !von_zweitem_clip_benutzt(project, &clip_id, &quelle) {
            continue;
        }
        geloest += 1;
        let kopie = kopie::arrangement_kopieren(project, &quelle, 0)?;
        let clip = project
            .clips
            .iter_mut()
            .find(|c| c.id == clip_id)
            .ok_or_else(|| fehlt("Den Clip", &clip_id))?;
        let ClipContent::Arrangement { arrangement_id, .. } = &mut clip.content else {
            return Err(absage("Der Abschnitt fehlt"));
        };
        *arrangement_id = kopie.arrangement;
        for schritt in &mut neuer_pfad[index + 1..] {
            schritt.clip = kopie
                .ids
                .get(&schritt.clip)
                .cloned()
                .ok_or_else(|| fehlt("Den inneren Clip", &schritt.clip))?;
        }
    }
    Ok((neuer_pfad, geloest))
}

fn trimmen(
    project: &mut Project,
    id: &ObjectId,
    start: MusicalTime,
    duration: MusicalTime,
) -> Result<String, EditError> {
    let (clip, nested_id, offset, repeats) = gruppenclip(project, id)?;
    let nested_id = nested_id.clone();
    let alt_start = clip.start;
    let clip_id = clip.id.clone();
    let aussen = clip.arrangement_id.clone();
    let nested = arrangement_von(project, &nested_id)?.clone();
    if duration <= MusicalTime::ZERO || start < MusicalTime::ZERO {
        return Err(absage("Ein Abschnitt braucht eine positive Länge"));
    }
    let neuer_versatz = plus(offset, minus(start, alt_start)?)?;
    if neuer_versatz < MusicalTime::ZERO || neuer_versatz >= nested.length {
        return Err(absage(
            "So weit lässt sich dieser Abschnitt nicht beschneiden; sein Inhalt wäre leer",
        ));
    }
    let ende = plus(start, duration)?;
    if let Some(clip) = project.clips.iter_mut().find(|clip| clip.id == clip_id) {
        clip.start = start;
        clip.duration = duration;
        clip.content = ClipContent::Arrangement {
            arrangement_id: nested_id,
            offset: neuer_versatz,
            repeats,
        };
    }
    if let Some(arrangement) = project.arrangements.iter_mut().find(|a| a.id == aussen) {
        arrangement.length = arrangement.length.max(ende);
    }
    Ok("Abschnitt getrimmt".into())
}
