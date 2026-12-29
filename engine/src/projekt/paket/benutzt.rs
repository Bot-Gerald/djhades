//! Was ein Paket mitnimmt: die Quellen, die im Stück noch vorkommen.
use super::super::{ClipContent, ObjectId, Project, SourceOrigin, TrackContent, seq_freeze};
use serde_json::Value;
use std::collections::{BTreeMap, BTreeSet};

/// Kennung der Quelle und wo sie gebraucht wird, in den Worten der Oberfläche.
type Gebraucht = BTreeMap<ObjectId, BTreeSet<String>>;

/// Nimmt eine Quelle auf, samt allem, wovon sie abstammt: Vorfahren einer Ableitung und die Klänge, die ein
/// eingefrorenes Muster beim Auftauen zurückholt.
fn nimm(p: &Project, id: &ObjectId, wo: &str, aus: &mut Gebraucht) {
    let mut offen = vec![id.clone()];
    while let Some(id) = offen.pop() {
        if !aus.entry(id.clone()).or_default().insert(wo.to_string()) {
            continue;
        }
        let Some(quelle) = p.sources.iter().find(|s| s.id == id) else {
            continue;
        };
        if let SourceOrigin::Derived { source_ids, .. } = &quelle.origin {
            offen.extend(source_ids.iter().cloned());
        }
        offen.extend(seq_freeze::quellen_im_record(quelle));
    }
}

fn gebraucht(p: &Project) -> Gebraucht {
    let mut aus = Gebraucht::new();
    for deck in &p.decks {
        if let Some(id) = &deck.source_id {
            nimm(p, id, &deck.name, &mut aus);
        }
    }
    for spur in &p.tracks {
        if let TrackContent::Instrument { instrument } = &spur.content
            && let Some(id) = &instrument.sample_source_id
        {
            nimm(p, id, &format!("Spur „{}“", spur.name), &mut aus);
        }
    }
    for clip in &p.clips {
        let wo = p.tracks.iter().find(|t| t.id == clip.track_id).map_or_else(
            || format!("Clip „{}“", clip.name),
            |t| format!("Spur „{}“", t.name),
        );
        if let ClipContent::Audio { source_id, .. } = &clip.content {
            nimm(p, source_id, &wo, &mut aus);
        }
        for id in clip
            .processing
            .iter()
            .filter_map(|x| x.result_source_id.as_ref())
        {
            nimm(p, id, &wo, &mut aus);
        }
    }
    aus
}

/// Alle Zeichenketten eines Erweiterungsfelds: Ein Gerät kann seine Quelle dort nennen, mit Kennung oder Adresse.
fn worte<'a>(wert: &'a Value, aus: &mut BTreeSet<&'a str>) {
    match wert {
        Value::String(s) => {
            aus.insert(s);
        }
        Value::Array(werte) => werte.iter().for_each(|w| worte(w, aus)),
        Value::Object(werte) => werte.values().for_each(|w| worte(w, aus)),
        _ => {}
    }
}

/// Dasselbe Projekt ohne die Quellen, die nirgends mehr vorkommen. `da` sagt, ob die Datei einer Adresse zu haben ist.
///
/// Fehlt eine Datei, die das Stück braucht, nennt der Fehler alle auf einmal, mit Spur.
pub fn nur_benutztes(p: &Project, da: &dyn Fn(&str) -> bool) -> Result<Project, String> {
    let pflicht = gebraucht(p);
    let vorhanden: BTreeMap<&ObjectId, bool> =
        p.sources.iter().map(|s| (&s.id, da(&s.location))).collect();
    let ist_da = |id: &ObjectId| vorhanden.get(id).copied().unwrap_or(false);
    let fehlt: Vec<String> = p
        .sources
        .iter()
        .filter(|s| pflicht.contains_key(&s.id) && !ist_da(&s.id))
        .map(|s| {
            let datei = s
                .location
                .rsplit(['/', '\\'])
                .next()
                .filter(|n| !n.is_empty())
                .unwrap_or(&s.name);
            let wo: Vec<&str> = pflicht[&s.id].iter().map(String::as_str).collect();
            format!("„{datei}“ ({})", wo.join(", "))
        })
        .collect();
    if !fehlt.is_empty() {
        return Err(format!(
            "Zum Mitnehmen fehlen Dateien oder sind nicht lesbar: {}",
            fehlt.join(", ")
        ));
    }

    let mut bleibt: BTreeSet<ObjectId> = pflicht.keys().cloned().collect();
    let mut erwaehnt = BTreeSet::new();
    for (_, wert) in p.extensions.iter().filter(|(k, _)| *k != "packageOrigin") {
        worte(wert, &mut erwaehnt);
    }
    let nebenbei = p
        .sources
        .iter()
        .filter(|s| erwaehnt.contains(s.id.0.as_str()) || erwaehnt.contains(s.location.as_str()))
        .map(|s| &s.id)
        .chain(
            p.analyses
                .iter()
                .filter(|a| a.source_ids.iter().all(|id| pflicht.contains_key(id)))
                .flat_map(|a| &a.result_source_ids),
        );
    for id in nebenbei {
        let mut samt = Gebraucht::new();
        nimm(p, id, "", &mut samt);
        if samt.keys().all(ist_da) {
            bleibt.extend(samt.into_keys());
        }
    }

    let mut aus = p.clone();
    aus.sources.retain(|s| bleibt.contains(&s.id));
    aus.analyses.retain(|a| {
        a.source_ids
            .iter()
            .chain(&a.result_source_ids)
            .all(|id| bleibt.contains(id))
    });
    aus.validate()?;
    Ok(aus)
}
