//! Zeit im Hauptarrangement herausnehmen, als eine atomare Strukturtat. Nur Steuerpfad.
//! Quellfenster werden vor dem Umzug mit den vorhandenen Blattregeln getrimmt.
use super::{EditError, absage, aus_einheiten, blatt, einheiten, freie_kennung, minus, plus};
use crate::projekt::{Clip, ClipContent, MusicalTime, Project};

pub(super) fn entfernen(
    p: &mut Project,
    von: MusicalTime,
    bis: MusicalTime,
) -> Result<String, EditError> {
    if !von.valid() || !bis.valid() || von < MusicalTime::ZERO || bis <= von {
        return Err(absage(
            "Zeit herausnehmen braucht einen gueltigen Anfang und ein Ende dahinter",
        ));
    }
    let root = p.root_arrangement_id.clone();
    let master = p.master.id.clone();
    let arrangement = p
        .arrangements
        .iter()
        .find(|a| a.id == root)
        .ok_or_else(|| absage("Hauptarrangement fehlt"))?
        .clone();
    let original: Vec<Clip> = p
        .clips
        .iter()
        .filter(|c| c.arrangement_id == root)
        .cloned()
        .collect();
    // Muster- und Automationclip-Bahnen haben lokale Quellzeit. Ihre Instanzen
    // ziehen mit den Clips um; ihre gemeinsam verwendeten Punkte bleiben stehen.
    let quellenbahnen: Vec<_> = p
        .patterns
        .iter()
        .flat_map(|pattern| pattern.automation_ids.iter().cloned())
        .chain(p.clips.iter().filter_map(|clip| match &clip.content {
            ClipContent::Automation { automation_id, .. } => Some(automation_id.clone()),
            _ => None,
        }))
        .collect();
    let zeitbahn = |lane: &crate::projekt::AutomationLane| {
        !quellenbahnen.contains(&lane.id)
            && (arrangement.track_ids.contains(&lane.target_id)
                || lane.target_id == root
                || lane.target_id == master
                || original.iter().any(|clip| clip.id == lane.target_id))
    };
    if von >= arrangement.length
        && !arrangement.markers.iter().any(|m| m.at >= von)
        && !arrangement.regions.iter().any(|r| r.end > von)
        && !p
            .automation
            .iter()
            .any(|lane| zeitbahn(lane) && lane.points.iter().any(|point| point.at >= von))
    {
        return Err(absage(
            "Der Zeitbereich liegt hinter dem Hauptarrangement und seinen Zeitdaten",
        ));
    }
    let delta = minus(bis, von)?;
    let versetze = |zeit: MusicalTime| -> Result<MusicalTime, EditError> {
        if zeit < von {
            Ok(zeit)
        } else if zeit < bis {
            Ok(von)
        } else {
            minus(zeit, delta)
        }
    };
    for c in &original {
        if plus(c.start, c.duration)? > von && crate::schnitt::ist_eingefroren(p, &c.track_id) {
            return Err(absage(
                "Zeit auf einer eingefrorenen Spur laesst sich erst nach dem Auftauen herausnehmen",
            ));
        }
    }
    for alt in &original {
        let ende = plus(alt.start, alt.duration)?;
        if ende <= von {
            continue;
        }
        if alt.start >= bis {
            p.clips
                .iter_mut()
                .find(|c| c.id == alt.id)
                .ok_or_else(|| absage("Clip fehlt"))?
                .start = minus(alt.start, delta)?;
            continue;
        }
        p.clips.retain(|c| c.id != alt.id);
        let links = alt.start < von;
        if links {
            stueck(p, alt, alt.start, von, alt.id.clone(), None)?;
        }
        if ende > bis {
            let id = if links {
                freie_kennung(p, &format!("{}:zeit", alt.id.0))
            } else {
                alt.id.clone()
            };
            stueck(p, alt, bis, ende, id, Some(delta))?;
        }
    }
    let entfernte: Vec<_> = original
        .iter()
        .filter(|c| !p.clips.iter().any(|n| n.id == c.id))
        .map(|c| c.id.clone())
        .collect();
    for lane in &mut p.automation {
        if !zeitbahn(lane) {
            continue;
        }
        lane.points
            .retain(|point| point.at < von || point.at >= bis);
        for point in &mut lane.points {
            point.at = versetze(point.at)?;
        }
    }
    p.automation
        .retain(|lane| !entfernte.contains(&lane.target_id));
    // Eine lokale Quellbahn darf nach Verlust ihrer letzten Instanz nicht
    // ploetzlich als freie Root-Automation ueber das ganze Projekt wirken.
    let verwendete_quellen: Vec<_> = p
        .patterns
        .iter()
        .flat_map(|pattern| pattern.automation_ids.iter().cloned())
        .chain(p.clips.iter().filter_map(|clip| match &clip.content {
            ClipContent::Automation { automation_id, .. } => Some(automation_id.clone()),
            _ => None,
        }))
        .collect();
    p.automation
        .retain(|lane| !quellenbahnen.contains(&lane.id) || verwendete_quellen.contains(&lane.id));
    let a = p
        .arrangements
        .iter_mut()
        .find(|a| a.id == root)
        .ok_or_else(|| absage("Hauptarrangement fehlt"))?;
    a.markers.retain(|m| m.at < von || m.at >= bis);
    for marker in &mut a.markers {
        marker.at = versetze(marker.at)?;
    }
    for region in &mut a.regions {
        region.start = versetze(region.start)?;
        region.end = versetze(region.end)?;
    }
    a.regions.retain(|r| r.end > r.start);
    a.length = versetze(arrangement.length)?;

    // Tempowechsel und Taktarten gehoeren zu derselben Zeit. Der am rechten Rand
    // geltende Wert wird an die neue Naht gesetzt, damit die Folge ihren Takt behaelt.
    let mut tempo_naht = p.tempo.0.iter().rev().find(|t| t.at <= bis).cloned();
    p.tempo.0.retain(|t| t.at < von || t.at > bis);
    for point in &mut p.tempo.0 {
        point.at = versetze(point.at)?;
    }
    if let Some(point) = &mut tempo_naht {
        point.at = von;
        p.tempo.0.push(point.clone());
    }
    p.tempo.0.sort_by_key(|t| t.at);
    let mut meter_naht = p.meters.iter().rev().find(|t| t.at <= bis).cloned();
    p.meters.retain(|t| t.at < von || t.at > bis);
    for point in &mut p.meters {
        point.at = versetze(point.at)?;
    }
    if let Some(point) = &mut meter_naht {
        point.at = von;
        p.meters.push(point.clone());
    }
    p.meters.sort_by_key(|t| t.at);
    Ok("Zeit herausgenommen; Clips, Marken, Regionen und Automation nachgefuehrt".into())
}

fn stueck(
    p: &mut Project,
    alt: &Clip,
    start: MusicalTime,
    ende: MusicalTime,
    id: crate::projekt::ObjectId,
    delta: Option<MusicalTime>,
) -> Result<(), EditError> {
    let mut clip = alt.clone();
    clip.id = id.clone();
    let duration = minus(ende, start)?;
    if start != alt.start {
        clip.fades.fade_in = MusicalTime::ZERO;
    }
    if ende != plus(alt.start, alt.duration)? {
        clip.fades.fade_out = MusicalTime::ZERO;
    }
    clip.fades.fade_in = clip.fades.fade_in.min(duration);
    clip.fades.fade_out = clip
        .fades
        .fade_out
        .min(minus(duration, clip.fades.fade_in)?);
    // Wiederholte Gruppen brauchen eine Phase innerhalb ihrer Quelle, nicht einen
    // Offset hinter dem Quellenende. Die Blattregel ist fuer nicht wiederholte Gruppen.
    if let ClipContent::Arrangement {
        arrangement_id,
        offset,
        ..
    } = &alt.content
    {
        let nested = p
            .arrangements
            .iter()
            .find(|a| a.id == *arrangement_id)
            .ok_or_else(|| absage("Abschnittsquelle fehlt"))?;
        let length = einheiten(nested.length);
        if length <= 0 {
            return Err(absage("Abschnittsquelle ist leer"));
        }
        let phase = (einheiten(*offset) + einheiten(minus(start, alt.start)?)).rem_euclid(length);
        let repeats = u32::try_from((phase + einheiten(duration) + length - 1) / length)
            .map_err(|_| absage("Zu viele Abschnittswiederholungen"))?;
        clip.content = ClipContent::Arrangement {
            arrangement_id: arrangement_id.clone(),
            offset: aus_einheiten(phase)?,
            repeats,
        };
        clip.start = start;
        clip.duration = duration;
        p.clips.push(clip);
    } else {
        p.clips.push(clip);
        blatt::bearbeiten(p, &[], &id, start, Some(duration))?;
    }
    if let Some(delta) = delta {
        p.clips
            .iter_mut()
            .find(|c| c.id == id)
            .ok_or_else(|| absage("Clip fehlt"))?
            .start = minus(start, delta)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::{
        AutomationLane, AutomationMode, AutomationPoint, Marker, ObjectId, Region,
    };
    #[test]
    fn zeitbereich_zieht_marken_regionen_und_automation_atomar_mit() {
        let raw = serde_json::json!({"v":2,"tempo":120,"spuren":[{}],"clips":[{"id":"a","pfad":"q.wav","spur":0,"startTakt":0,"laengeTakte":6,"dauerS":20}]});
        let mut p = crate::projekt::migration::migrate(&raw, "zeitbereich-test").unwrap();
        let at = |bar: f64| MusicalTime::from_quarters(bar * 4.0).unwrap();
        p.arrangements[0].markers = vec![Marker {
            id: ObjectId("m".into()),
            name: "danach".into(),
            at: at(5.0),
        }];
        p.arrangements[0].regions = vec![Region {
            id: ObjectId("r".into()),
            name: "quer".into(),
            start: at(1.0),
            end: at(5.0),
        }];
        p.automation.push(AutomationLane {
            id: ObjectId("auto".into()),
            target_id: p.tracks[0].id.clone(),
            effect_id: None,
            rhythmus: None,
            parameter: "spurPegel".into(),
            enabled: true,
            mode: AutomationMode::Read,
            points: [1.0, 3.0, 5.0]
                .map(|bar| AutomationPoint {
                    id: ObjectId(format!("punkt-{bar}")),
                    at: at(bar),
                    value: 0.5,
                    curve: "linear".into(),
                })
                .to_vec(),
        });
        let mut quellbahn = p.automation[0].clone();
        quellbahn.id = ObjectId("quell-auto".into());
        for point in &mut quellbahn.points {
            point.id.0.push_str("-quelle");
        }
        p.patterns.push(crate::projekt::Pattern {
            id: ObjectId("quelle".into()),
            name: "Quelle".into(),
            owner_id: None,
            length: at(6.0),
            notes: Default::default(),
            groove: Default::default(),
            automation_ids: vec![quellbahn.id.clone()],
            tempo_bpm: None,
        });
        p.automation.push(quellbahn.clone());
        let vorher = p.clone();
        super::super::strukturieren(
            &mut p,
            &super::super::Strukturwunsch::ZeitEntfernen {
                von: at(2.0),
                bis: at(4.0),
            },
        )
        .unwrap();
        p.validate().unwrap();
        assert_eq!(p.arrangements[0].markers[0].at, at(3.0));
        assert_eq!(p.arrangements[0].regions[0].end, at(3.0));
        assert_eq!(
            p.automation[0]
                .points
                .iter()
                .map(|x| x.at)
                .collect::<Vec<_>>(),
            vec![at(1.0), at(3.0)]
        );
        assert_eq!(
            p.automation[1], quellbahn,
            "Lokale Quellpunkte werden nicht als globale Arrangementzeit verschoben"
        );
        assert_eq!(p.clips.len(), 2);
        assert_eq!(p.arrangements[0].length, at(4.0));
        let transaktion = crate::projekt::bearbeitung::difference(&vorher, &p)
            .expect("Eine kanonische Rueckgaengig-Tat");
        let nachher = p.clone();
        crate::projekt::bearbeitung::apply(&mut p, &transaktion.backward).unwrap();
        p.edit_revision = vorher.edit_revision;
        assert_eq!(
            p, vorher,
            "Rueckgaengig stellt auch Quellen, Marken, Regionen und Bahnen wieder her"
        );
        crate::projekt::bearbeitung::apply(&mut p, &transaktion.forward).unwrap();
        p.edit_revision = nachher.edit_revision;
        assert_eq!(
            p, nachher,
            "Wiederholen geht durch dieselbe kanonische Transaktion"
        );
        let stand = p.clone();
        assert!(
            super::super::strukturieren(
                &mut p,
                &super::super::Strukturwunsch::ZeitEntfernen {
                    von: at(4.0),
                    bis: at(2.0)
                }
            )
            .is_err()
        );
        assert_eq!(p, stand, "Eine Absage darf kein Teilprojekt hinterlassen");
    }
}
