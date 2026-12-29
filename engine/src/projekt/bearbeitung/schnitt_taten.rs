//! Kleine Schnittabsichten im bestehenden atomaren Struktur-/CAS-/Undo-Weg. Keine
//! Sicht zurueckschreiben und keine Quell-/Objektkennung aus einer Lage erraten.
use super::{EditError, Strukturwunsch, absage, blatt, clip_von, kopie, minus, plus};
use crate::projekt::{
    Clip, ClipContent, Effect, EffectKind, Fades, Marker, MusicalTime, ObjectId, Parameters,
    PitchMode, Project, Route, RoutePort, Source, SourceOrigin, SourceTime, Track, TrackContent,
    Warp,
};
use serde::{Deserialize, Deserializer};

pub(super) const TATEN: [&str; 14] = [
    "clipLegen",
    "clipsLegen",
    "clipTeilen",
    "clipDoppeln",
    "clipLoeschen",
    "clipSetzen",
    "spurAnlegen",
    "spurLoeschen",
    "markeSetzen",
    "markeLoeschen",
    "effektAnlegen",
    "effektEntfernen",
    "effektVerschieben",
    "effektSetzen",
];

/// Wie viele Audioclips `clipsLegen` hoechstens in einer Tat anlegt.
pub const CLIPS_LEGEN_MAX: usize = 128;

// Fehlend = unveraendert, null = Spurfarbe erben, Zahl = eigene Farbe.
fn nullable<'de, D: Deserializer<'de>>(d: D) -> Result<Option<Option<u32>>, D::Error> {
    Option::<u32>::deserialize(d).map(Some)
}

/// Ein Eintrag von `clipsLegen`: dieselben Felder wie `clipLegen`.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct ClipAngabe {
    spur: ObjectId,
    pfad: String,
    start_takt: f64,
    laenge_takte: f64,
    #[serde(default)]
    quelle_start_s: f64,
    dauer_s: Option<f64>,
    name: Option<String>,
    #[serde(default)]
    db: f64,
    #[serde(default)]
    stumm: bool,
    farbe: Option<u32>,
}

impl ClipAngabe {
    /// Derselbe Weg wie eine einzelne Tat: keine zweite Rechnung fuer Quelle und Laenge.
    fn als_tat(&self) -> Tat {
        Tat::ClipLegen {
            spur: self.spur.clone(),
            pfad: self.pfad.clone(),
            start_takt: self.start_takt,
            laenge_takte: self.laenge_takte,
            quelle_start_s: self.quelle_start_s,
            dauer_s: self.dauer_s,
            name: self.name.clone(),
            db: self.db,
            stumm: self.stumm,
            farbe: self.farbe,
        }
    }
}

#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(
    tag = "tat",
    rename_all = "camelCase",
    rename_all_fields = "camelCase",
    deny_unknown_fields
)]
pub enum Tat {
    ClipLegen {
        spur: ObjectId,
        pfad: String,
        start_takt: f64,
        laenge_takte: f64,
        #[serde(default)]
        quelle_start_s: f64,
        dauer_s: Option<f64>,
        name: Option<String>,
        #[serde(default)]
        db: f64,
        #[serde(default)]
        stumm: bool,
        farbe: Option<u32>,
    },
    /// Viele Ausschnitte als ein Rueckgaengig-Schritt: alle oder keiner.
    ClipsLegen {
        clips: Vec<ClipAngabe>,
    },
    ClipTeilen {
        clip: ObjectId,
        bei_takt: f64,
    },
    ClipDoppeln {
        clip: ObjectId,
        start_takt: Option<f64>,
        spur: Option<ObjectId>,
    },
    ClipLoeschen {
        clip: ObjectId,
    },
    ClipSetzen {
        clip: ObjectId,
        name: Option<String>,
        stumm: Option<bool>,
        #[serde(default, deserialize_with = "nullable")]
        farbe: Option<Option<u32>>,
        einblend_takte: Option<f64>,
        ausblend_takte: Option<f64>,
        einblend_kurve: Option<String>,
        ausblend_kurve: Option<String>,
    },
    SpurAnlegen {
        name: Option<String>,
        farbe: Option<u32>,
    },
    SpurLoeschen {
        spur: ObjectId,
    },
    MarkeSetzen {
        takt: f64,
        name: Option<String>,
        marke: Option<ObjectId>,
    },
    MarkeLoeschen {
        marke: ObjectId,
    },
    EffektAnlegen {
        spur_id: ObjectId,
        art: EffectKind,
        parameters: Option<Parameters>,
    },
    EffektEntfernen {
        spur_id: ObjectId,
        effekt_id: ObjectId,
    },
    EffektVerschieben {
        spur_id: ObjectId,
        effekt_id: ObjectId,
        platz: usize,
    },
    EffektSetzen {
        spur_id: ObjectId,
        effekt_id: ObjectId,
        enabled: Option<bool>,
        bypassed: Option<bool>,
        mix: Option<f64>,
        beats: Option<f64>,
        length: Option<f64>,
        damping: Option<f64>,
        parameters: Option<Parameters>,
    },
}

impl Strukturwunsch {
    pub fn ist_schnitt_tat(tat: &str) -> bool {
        TATEN.contains(&tat)
    }
    pub fn schnitt_wunsch(wert: &serde_json::Value) -> Result<Self, String> {
        serde_json::from_value(wert.clone())
            .map(|tat| Self::Schnitt(Box::new(tat)))
            .map_err(|error| format!("Schnitt-Tat nicht lesbar: {error}"))
    }
    pub(crate) fn schnitt_clip_mut(&mut self) -> Option<&mut ObjectId> {
        let Self::Schnitt(tat) = self else {
            return None;
        };
        match &mut **tat {
            Tat::ClipTeilen { clip, .. }
            | Tat::ClipDoppeln { clip, .. }
            | Tat::ClipLoeschen { clip }
            | Tat::ClipSetzen { clip, .. } => Some(clip),
            _ => None,
        }
    }
}

fn zeit(takte: f64) -> Result<MusicalTime, EditError> {
    if !takte.is_finite() || takte < 0.0 {
        return Err(absage(
            "Die Taktposition muss endlich und nichtnegativ sein",
        ));
    }
    MusicalTime::from_quarters(takte * 4.0).map_err(absage)
}
fn farbe(wert: Option<u32>) -> Result<(), EditError> {
    if wert.is_some_and(|n| n > 7) {
        Err(absage("Die Clip-/Spurfarbe liegt zwischen 0 und 7"))
    } else {
        Ok(())
    }
}
fn root_spur(p: &Project, id: &ObjectId) -> Result<(), EditError> {
    let a = p
        .arrangements
        .iter()
        .find(|a| a.id == p.root_arrangement_id)
        .ok_or_else(|| absage("Hauptarrangement fehlt"))?;
    if !a.track_ids.contains(id)
        || !p
            .tracks
            .iter()
            .any(|t| t.id == *id && t.deck_id.is_none() && matches!(t.content, TrackContent::Audio))
    {
        return Err(absage("Die Audiospur gehoert nicht zum Hauptarrangement"));
    }
    if crate::schnitt::ist_eingefroren(p, id) {
        return Err(absage("Die Spur zuerst auftauen"));
    }
    Ok(())
}

/// FX-Insert gehoert nur einer Root-Spur, die kein weiteres Arrangement teilt.
/// Der Kanalzug liegt auf dem Track selbst; eine Aenderung waere deshalb auch
/// in jeder verschachtelten Instanz hoerbar.
fn fx_root_spur(p: &Project, id: &ObjectId) -> Result<(), EditError> {
    root_spur(p, id)?;
    if p.arrangements
        .iter()
        .any(|a| a.id != p.root_arrangement_id && a.track_ids.contains(id))
    {
        return Err(absage(
            "Diese Audiospur wird auch in einem weiteren Arrangement verwendet",
        ));
    }
    Ok(())
}

fn root_clip(p: &Project, id: &ObjectId) -> Result<Clip, EditError> {
    let c = clip_von(p, id)?.clone();
    if c.arrangement_id != p.root_arrangement_id {
        return Err(absage("Der Clip gehoert nicht zum Hauptarrangement"));
    }
    root_spur(p, &c.track_id)?;
    Ok(c)
}
fn laenge_mindestens(p: &mut Project, ende: MusicalTime) -> Result<(), EditError> {
    let a = p
        .arrangements
        .iter_mut()
        .find(|a| a.id == p.root_arrangement_id)
        .ok_or_else(|| absage("Hauptarrangement fehlt"))?;
    a.length = a.length.max(ende);
    Ok(())
}
fn clips_entfernen(p: &mut Project, ids: &[ObjectId]) {
    let mut ziele = ids.to_vec();
    for clip in p.clips.iter().filter(|c| ids.contains(&c.id)) {
        ziele.extend(clip.processing.iter().map(|process| process.id.clone()));
        if let ClipContent::Audio { warp, .. } = &clip.content {
            ziele.extend(warp.markers.iter().map(|marker| marker.id.clone()));
        }
    }
    p.clips.retain(|c| !ids.contains(&c.id));
    p.automation.retain(|lane| !ziele.contains(&lane.target_id));
}

fn effekt_index(p: &Project, spur: &ObjectId, effekt: &ObjectId) -> Result<usize, EditError> {
    fx_root_spur(p, spur)?;
    let track = p.tracks.iter().find(|t| t.id == *spur).unwrap();
    track
        .channel
        .effects
        .iter()
        .position(|e| e.id == *effekt)
        .ok_or_else(|| absage("Der Effekt gehoert nicht zu dieser Audiospur"))
}

fn aktive_effekte_begrenzt(p: &Project) -> Result<(), EditError> {
    // Derselbe Arrangementgraph und dieselbe Aktivdefinition wie bei der Wiedergabe;
    // die Konstruktion prueft auch mehrfache Arrangement-Instanzen und Freeze-Stems.
    crate::schnitt::arrangement::aktive_effekte_pruefen(p).map_err(absage)
}

pub(super) fn bearbeiten(p: &mut Project, tat: &Tat) -> Result<String, EditError> {
    match tat {
        Tat::ClipLegen {
            spur,
            pfad,
            start_takt,
            laenge_takte,
            quelle_start_s,
            dauer_s,
            name,
            db,
            stumm,
            farbe: color,
        } => {
            root_spur(p, spur)?;
            farbe(*color)?;
            let start = zeit(*start_takt)?;
            let duration = zeit(*laenge_takte)?;
            if duration <= MusicalTime::ZERO
                || pfad.trim().is_empty()
                || !quelle_start_s.is_finite()
                || *quelle_start_s < 0.0
            {
                return Err(absage(
                    "Ein Audioclip braucht Datei, positive Laenge und gueltigen Quellanfang",
                ));
            }
            let ende = plus(start, duration)?;
            let clock = crate::projekt::planung::TempoIndex::new(&p.tempo, 48_000)
                .map_err(|e| absage(e.to_string()))?;
            let span = clock.seconds_at(ende).map_err(|e| absage(e.to_string()))?
                - clock.seconds_at(start).map_err(|e| absage(e.to_string()))?;
            if dauer_s
                .is_some_and(|d| !d.is_finite() || d <= 0.0 || quelle_start_s + span > d + 1e-6)
            {
                return Err(absage(
                    "Das verlangte Fenster liegt hinter der angegebenen Dateidauer",
                ));
            }
            let source_id = if let Some(source) = p.sources.iter().find(|s| s.location == *pfad) {
                source.id.clone()
            } else {
                let id = kopie::neue_clipkennung(p)?;
                p.sources.push(Source {
                    id: id.clone(),
                    name: pfad.rsplit(['/', '\\']).next().unwrap_or(pfad).into(),
                    location: pfad.clone(),
                    previous_locations: vec![],
                    format: None,
                    fingerprint: None,
                    beatgrid: None,
                    origin: SourceOrigin::Imported,
                });
                id
            };
            let id = kopie::neue_clipkennung(p)?;
            p.clips.push(Clip {
                id,
                name: name
                    .clone()
                    .unwrap_or_else(|| pfad.rsplit(['/', '\\']).next().unwrap_or(pfad).into()),
                muted: *stumm,
                color: *color,
                arrangement_id: p.root_arrangement_id.clone(),
                track_id: spur.clone(),
                start,
                duration,
                gain_db: *db,
                fades: Fades::default(),
                content: ClipContent::Audio {
                    source_id,
                    source_start: SourceTime(*quelle_start_s),
                    source_duration: SourceTime(span),
                    warp: Warp::default(),
                },
                processing: vec![],
                polarity: false,
                offset_ms: 0.0,
                pitch_semitones: 0.0,
                pitch_mode: PitchMode::Speed,
            });
            laenge_mindestens(p, ende)?;
            Ok("Audioclip angelegt".into())
        }
        // `strukturieren` rechnet auf einer Kopie.
        Tat::ClipsLegen { clips } => {
            if clips.is_empty() || clips.len() > CLIPS_LEGEN_MAX {
                return Err(absage(format!(
                    "clipsLegen nimmt 1 bis {CLIPS_LEGEN_MAX} Clips, nicht {}",
                    clips.len()
                )));
            }
            for (nr, angabe) in clips.iter().enumerate() {
                bearbeiten(p, &angabe.als_tat()).map_err(|mut fehler| {
                    fehler.message =
                        format!("Clip {} von {}: {}", nr + 1, clips.len(), fehler.message);
                    fehler
                })?;
            }
            Ok(format!("{} Audioclips angelegt", clips.len()))
        }
        Tat::ClipTeilen { clip, bei_takt } => {
            let kandidat = clip_von(p, clip)?;
            let old = if matches!(kandidat.content, ClipContent::Automation { .. }) {
                let root = super::arrangement_von(p, &p.root_arrangement_id)?;
                if kandidat.arrangement_id != root.id
                    || !root.track_ids.contains(&kandidat.track_id)
                    || crate::schnitt::ist_eingefroren(p, &kandidat.track_id)
                {
                    return Err(absage(
                        "Die Automationsinstanz muss auf einer freien Hauptspur liegen",
                    ));
                }
                kandidat.clone()
            } else {
                root_clip(p, clip)?
            };
            let at = zeit(*bei_takt)?;
            let ende = plus(old.start, old.duration)?;
            if at <= old.start || at >= ende {
                return Err(absage("Der Schnitt muss strikt innerhalb des Clips liegen"));
            }
            if matches!(old.content, ClipContent::Pattern { .. }) {
                return super::patternblatt::teilen(p, &[], clip, at);
            }
            if !matches!(
                old.content,
                ClipContent::Audio { .. } | ClipContent::Automation { .. }
            ) {
                return Err(absage(
                    "clipTeilen braucht einen Audioclip; Muster verwenden patternTeilen, Abschnitte ihren Strukturweg",
                ));
            }
            let links = minus(at, old.start)?;
            let rechts = minus(ende, at)?;
            if old.fades.fade_in > links || old.fades.fade_out > rechts {
                return Err(absage("Ausserhalb einer laufenden Clipblende schneiden"));
            }
            // Beide Quellfenster werden durch dieselbe reale Blattrechnung getrimmt.
            blatt::bearbeiten(p, &[], clip, at, Some(rechts))?;
            let mut right = kopie::clipfenster_kopieren(p, clip_von(p, clip)?)?;
            right.fades.fade_in = MusicalTime::ZERO;
            let mut left = old;
            left.fades.fade_out = MusicalTime::ZERO;
            *p.clips
                .iter_mut()
                .find(|c| c.id == *clip)
                .ok_or_else(|| absage("Clip fehlt"))? = left.clone();
            blatt::bearbeiten(p, &[], clip, left.start, Some(links))?;
            p.clips.push(right);
            Ok(if matches!(&left.content, ClipContent::Automation { .. }) {
                "Automationclip mit fortgesetztem Quellfenster geteilt"
            } else {
                "Audioclip mit fortgesetztem Quellfenster geteilt"
            }
            .into())
        }
        Tat::ClipDoppeln {
            clip,
            start_takt,
            spur,
        } => {
            let old = root_clip(p, clip)?;
            let mut neu = kopie::clipfenster_kopieren(p, &old)?;
            neu.start = match start_takt {
                Some(t) => zeit(*t)?,
                None => plus(old.start, old.duration)?,
            };
            if let Some(spur) = spur {
                root_spur(p, spur)?;
                neu.track_id = spur.clone();
            }
            laenge_mindestens(p, plus(neu.start, neu.duration)?)?;
            p.clips.push(neu);
            Ok("Clip mit eigener Kennung gedoppelt; Quelle bleibt gemeinsam".into())
        }
        Tat::ClipLoeschen { clip } => {
            root_clip(p, clip)?;
            clips_entfernen(p, std::slice::from_ref(clip));
            Ok("Clip geloescht".into())
        }
        Tat::ClipSetzen {
            clip,
            name,
            stumm,
            farbe: color,
            einblend_takte,
            ausblend_takte,
            einblend_kurve,
            ausblend_kurve,
        } => {
            let mut neu = root_clip(p, clip)?;
            if name.is_none()
                && stumm.is_none()
                && color.is_none()
                && einblend_takte.is_none()
                && ausblend_takte.is_none()
                && einblend_kurve.is_none()
                && ausblend_kurve.is_none()
            {
                return Err(absage("clipSetzen braucht mindestens eine Clipeigenschaft"));
            }
            if let Some(name) = name {
                neu.name = name.clone();
            }
            if let Some(stumm) = stumm {
                neu.muted = *stumm;
            }
            if let Some(color) = color {
                farbe(*color)?;
                neu.color = *color;
            }
            if let Some(t) = einblend_takte {
                neu.fades.fade_in = zeit(*t)?;
            }
            if let Some(t) = ausblend_takte {
                neu.fades.fade_out = zeit(*t)?;
            }
            if let Some(k) = einblend_kurve {
                neu.fades.in_curve = k.clone();
            }
            if let Some(k) = ausblend_kurve {
                neu.fades.out_curve = k.clone();
            }
            if plus(neu.fades.fade_in, neu.fades.fade_out)? > neu.duration {
                return Err(absage("Beide Blenden zusammen sind laenger als der Clip"));
            }
            *p.clips
                .iter_mut()
                .find(|c| c.id == *clip)
                .ok_or_else(|| absage("Clip fehlt"))? = neu;
            Ok("Clipeigenschaften geaendert".into())
        }
        Tat::SpurAnlegen { name, farbe: color } => {
            farbe(*color)?;
            let id = kopie::neue_clipkennung(p)?;
            let a = p
                .arrangements
                .iter_mut()
                .find(|a| a.id == p.root_arrangement_id)
                .ok_or_else(|| absage("Hauptarrangement fehlt"))?;
            let nummer = a.track_ids.len() + 1;
            a.track_ids.push(id.clone());
            p.tracks.push(Track {
                id: id.clone(),
                name: name.clone().unwrap_or_else(|| format!("Spur {nummer}")),
                enabled: true,
                deck_id: None,
                color: color.unwrap_or(((nummer - 1) % 8) as u32),
                height: 110.0,
                content: TrackContent::Audio,
                channel: Default::default(),
            });
            let route_id = kopie::neue_clipkennung(p)?;
            p.routes.push(Route {
                id: route_id,
                from: RoutePort::Track(id),
                to: RoutePort::Master(p.master.id.clone()),
                gain_db: 0.0,
                enabled: true,
                pre_fader: false,
            });
            Ok("Audiospur angelegt".into())
        }
        Tat::SpurLoeschen { spur } => {
            root_spur(p, spur)?;
            let a = p
                .arrangements
                .iter()
                .find(|a| a.id == p.root_arrangement_id)
                .ok_or_else(|| absage("Hauptarrangement fehlt"))?;
            let audio = a
                .track_ids
                .iter()
                .filter(|id| {
                    p.tracks.iter().any(|t| {
                        t.id == **id
                            && t.deck_id.is_none()
                            && matches!(t.content, TrackContent::Audio)
                    })
                })
                .count();
            if audio <= 1 {
                return Err(absage("Die letzte Audiospur bleibt erhalten"));
            }
            if p.arrangements
                .iter()
                .any(|a| a.id != p.root_arrangement_id && a.track_ids.contains(spur))
            {
                return Err(absage(
                    "Diese Spur wird auch in einer anderen Quelle verwendet",
                ));
            }
            let ids: Vec<_> = p
                .clips
                .iter()
                .filter(|c| c.track_id == *spur)
                .map(|c| c.id.clone())
                .collect();
            clips_entfernen(p, &ids);
            let mut ziele = vec![spur.clone()];
            if let Some(t) = p.tracks.iter().find(|t| t.id == *spur) {
                ziele.extend(t.channel.effects.iter().map(|effect| effect.id.clone()));
            }
            ziele.extend(
                p.routes
                    .iter()
                    .filter(|route| {
                        matches!(&route.from, RoutePort::Track(id) if id == spur)
                            || matches!(&route.to, RoutePort::Track(id) if id == spur)
                    })
                    .map(|route| route.id.clone()),
            );
            p.automation.retain(|lane| !ziele.contains(&lane.target_id));
            p.routes.retain(|route| {
                !matches!(&route.from, RoutePort::Track(id) if id == spur)
                    && !matches!(&route.to, RoutePort::Track(id) if id == spur)
            });
            p.tracks.retain(|t| t.id != *spur);
            for a in &mut p.arrangements {
                a.track_ids.retain(|id| id != spur);
            }
            Ok("Audiospur mit ihren Clips geloescht".into())
        }
        Tat::MarkeSetzen { takt, name, marke } => {
            let at = zeit(*takt)?;
            let id = match marke {
                Some(id) => id.clone(),
                None => kopie::neue_clipkennung(p)?,
            };
            let a = p
                .arrangements
                .iter_mut()
                .find(|a| a.id == p.root_arrangement_id)
                .ok_or_else(|| absage("Hauptarrangement fehlt"))?;
            let neu = Marker {
                id: id.clone(),
                name: name.clone().unwrap_or_default(),
                at,
            };
            if marke.is_some() {
                *a.markers
                    .iter_mut()
                    .find(|m| m.id == id)
                    .ok_or_else(|| absage("Die Marke fehlt"))? = neu;
            } else {
                a.markers.push(neu);
            }
            a.markers.sort_by_key(|m| m.at);
            a.length = a.length.max(at);
            Ok("Marke gesetzt".into())
        }
        Tat::MarkeLoeschen { marke } => {
            let a = p
                .arrangements
                .iter_mut()
                .find(|a| a.id == p.root_arrangement_id)
                .ok_or_else(|| absage("Hauptarrangement fehlt"))?;
            if !a.markers.iter().any(|m| m.id == *marke) {
                return Err(absage("Die Marke fehlt"));
            }
            a.markers.retain(|m| m.id != *marke);
            p.automation.retain(|lane| lane.target_id != *marke);
            Ok("Marke geloescht".into())
        }
        Tat::EffektAnlegen {
            spur_id,
            art,
            parameters,
        } => {
            fx_root_spur(p, spur_id)?;
            let parameters = match (art.ist_vollsignal_insert(), parameters) {
                (true, Some(parameters)) => parameters.clone(),
                (true, None) => crate::projekt::effekt_parameter::default_effekt_parameter(*art),
                (false, Some(_)) => {
                    return Err(absage(
                        "parameters gibt es nur fuer Vollsignal-Inserts, nicht fuer Echo und Hall",
                    ));
                }
                (false, None) => Default::default(),
            };
            let id = kopie::neue_clipkennung(p)?;
            let track = p.tracks.iter_mut().find(|t| t.id == *spur_id).unwrap();
            track.channel.effects.push(Effect {
                id,
                kind: *art,
                enabled: true,
                bypassed: false,
                mix: art.vorgabe_mix(),
                beats: 1.0,
                length: 0.5,
                damping: 0.5,
                parameters,
            });
            aktive_effekte_begrenzt(p)?;
            Ok("Kanal-Effekt angelegt".into())
        }
        Tat::EffektEntfernen { spur_id, effekt_id } => {
            let i = effekt_index(p, spur_id, effekt_id)?;
            p.tracks
                .iter_mut()
                .find(|t| t.id == *spur_id)
                .unwrap()
                .channel
                .effects
                .remove(i);
            Ok("Kanal-Effekt entfernt".into())
        }
        Tat::EffektVerschieben {
            spur_id,
            effekt_id,
            platz,
        } => {
            let i = effekt_index(p, spur_id, effekt_id)?;
            let effects = &mut p
                .tracks
                .iter_mut()
                .find(|t| t.id == *spur_id)
                .unwrap()
                .channel
                .effects;
            if *platz == 0 || *platz > effects.len() {
                return Err(absage(
                    "platz muss eine Position der Effektliste ab 1 nennen",
                ));
            }
            let effekt = effects.remove(i);
            effects.insert(*platz - 1, effekt);
            Ok("Kanal-Effekt verschoben".into())
        }
        Tat::EffektSetzen {
            spur_id,
            effekt_id,
            enabled,
            bypassed,
            mix,
            beats,
            length,
            damping,
            parameters,
        } => {
            if enabled.is_none()
                && bypassed.is_none()
                && mix.is_none()
                && beats.is_none()
                && length.is_none()
                && damping.is_none()
                && parameters.is_none()
            {
                return Err(absage("effektSetzen braucht mindestens ein Effektfeld"));
            }
            let i = effekt_index(p, spur_id, effekt_id)?;
            let effects = &mut p
                .tracks
                .iter_mut()
                .find(|t| t.id == *spur_id)
                .unwrap()
                .channel
                .effects;
            let e = &mut effects[i];
            if e.kind.ist_vollsignal_insert()
                && (beats.is_some() || length.is_some() || damping.is_some())
            {
                return Err(absage(
                    "beats, length und damping sind nur fuer Echo und Hall vorgesehen",
                ));
            }
            if parameters.is_some() && !e.kind.ist_vollsignal_insert() {
                return Err(absage("parameters gibt es bei Echo und Hall nicht"));
            }
            if let Some(v) = enabled {
                e.enabled = *v;
            }
            if let Some(v) = bypassed {
                e.bypassed = *v;
            }
            if let Some(v) = mix {
                e.mix = *v;
            }
            if let Some(v) = beats {
                e.beats = *v;
            }
            if let Some(v) = length {
                e.length = *v;
            }
            if let Some(v) = damping {
                e.damping = *v;
            }
            if let Some(v) = parameters {
                e.parameters = v.clone();
            }
            e_mix_valid(e)?;
            crate::projekt::effekt_parameter::pruefe_effekt_parameter(e).map_err(absage)?;
            aktive_effekte_begrenzt(p)?;
            Ok("Kanal-Effekt geaendert".into())
        }
    }
}

fn e_mix_valid(e: &Effect) -> Result<(), EditError> {
    if !e.mix.is_finite()
        || !(0.0..=1.0).contains(&e.mix)
        || !e.beats.is_finite()
        || !(0.0..=8.0).contains(&e.beats)
        || !e.length.is_finite()
        || !(0.0..=20.0).contains(&e.length)
        || !e.damping.is_finite()
        || !(0.0..=1.0).contains(&e.damping)
    {
        return Err(absage(
            "Effektwerte muessen endlich sein und innerhalb der bestehenden Bereiche liegen",
        ));
    }
    if e.kind.ist_vollsignal_insert() && (e.beats != 1.0 || e.length != 0.5 || e.damping != 0.5) {
        return Err(absage(
            "beats, length und damping bleiben bei diesen Effektarten auf ihren neutralen Werten",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::bearbeitung::{apply, difference, strukturieren};
    use crate::projekt::{Arrangement, Processing, ProcessingKind};
    use serde_json::json;

    fn projekt() -> Project {
        crate::projekt::migration::migrate(&json!({"v":2,"tempo":120,"spuren":[{},{}],"clips":[
            {"id":"alt","pfad":"q.wav","spur":0,"startTakt":0,"laengeTakte":4,"dauerS":20,"db":-3,"stumm":true,"farbe":6}]}), "schnitt-taten").unwrap()
    }
    fn tue(p: &mut Project, tat: serde_json::Value) {
        let vor = p.clone();
        let w = Strukturwunsch::schnitt_wunsch(&tat).unwrap();
        strukturieren(p, &w).unwrap();
        p.validate().unwrap();
        let nach = p.clone();
        let t = difference(&vor, &nach).expect("Jede Schnittabsicht ist ein echter Undo-Schritt");
        apply(p, &t.backward).unwrap();
        p.edit_revision = vor.edit_revision;
        assert_eq!(
            crate::projekt::bearbeitung::inhalt(p),
            crate::projekt::bearbeitung::inhalt(&vor),
            "Rueckweg bewahrt auch Quellen und Kennungen"
        );
        apply(p, &t.forward).unwrap();
        p.edit_revision = nach.edit_revision;
        assert_eq!(
            crate::projekt::bearbeitung::inhalt(p),
            crate::projekt::bearbeitung::inhalt(&nach),
            "Wiederholen setzt denselben kanonischen Unterschied"
        );
        *p = nach;
    }

    #[test]
    fn schnitt_primitive_behalten_ids_quellen_eigenschaften_und_rueckwege() {
        let mut p = projekt();
        let alt = p.clips[0].id.clone();
        let spur = p.tracks[0].id.clone();
        tue(&mut p, json!({"tat":"clipTeilen","clip":alt,"beiTakt":1}));
        assert_eq!(p.clips[0].id, alt);
        assert_eq!(p.clips.len(), 2);
        assert!(
            p.clips
                .iter()
                .all(|c| c.muted && c.color == Some(6) && c.gain_db == -3.0)
        );
        let right = p.clips[1].clone();
        assert!(
            matches!(right.content, ClipContent::Audio { source_start: SourceTime(s), .. } if s == 2.0)
        );
        tue(&mut p, json!({"tat":"clipDoppeln","clip":right.id}));
        assert_eq!(p.clips.len(), 3);
        assert_ne!(p.clips[2].id, right.id);
        assert_eq!(p.clips[2].content, right.content);
        let duplikat = p.clips[2].id.clone();
        tue(
            &mut p,
            json!({"tat":"clipSetzen","clip":duplikat,"stumm":false}),
        );
        assert_eq!(
            p.clips[2].color,
            Some(6),
            "Fehlende Farbe ist keine Ruecksetzung"
        );
        tue(
            &mut p,
            json!({"tat":"clipSetzen","clip":duplikat,"farbe":null}),
        );
        assert_eq!(p.clips[2].color, None);
        tue(
            &mut p,
            json!({"tat":"clipLegen","spur":spur,"pfad":"neu.wav","startTakt":8,"laengeTakte":1,"dauerS":4}),
        );
        assert_eq!(
            p.clips[0].id, alt,
            "Neu anlegen nummeriert bestehende Clips nicht um"
        );
        assert_eq!(p.sources.len(), 2);
        tue(&mut p, json!({"tat":"markeSetzen","takt":12,"name":"Ende"}));
        let marke = p.arrangements[0].markers[0].id.clone();
        tue(
            &mut p,
            json!({"tat":"markeSetzen","marke":marke,"takt":11,"name":"Naht"}),
        );
        assert_eq!(p.arrangements[0].markers[0].id, marke);
        tue(&mut p, json!({"tat":"markeLoeschen","marke":marke}));
        tue(&mut p, json!({"tat":"clipLoeschen","clip":duplikat}));
        tue(&mut p, json!({"tat":"spurAnlegen","name":"Neu"}));
        let letzte = p.tracks.last().unwrap().id.clone();
        tue(&mut p, json!({"tat":"spurLoeschen","spur":letzte}));
    }

    /// Hundert Ausschnitte derselben Quelle, geschichtet auf zwei Spuren, als ein
    /// Rueckgaengig-Schritt - mit einer Quelle und echten Fenstern.
    #[test]
    fn clips_legen_legt_hundert_ausschnitte_als_einen_schritt() {
        let mut p = projekt();
        let spuren = [p.tracks[0].id.clone(), p.tracks[1].id.clone()];
        let clips: Vec<serde_json::Value> = (0..100)
            .map(|i| {
                json!({"spur": spuren[i % 2], "pfad": "referenz.mp3", "startTakt": 4.0 + (i / 2) as f64 * 0.25,
                       "laengeTakte": 0.5, "quelleStartS": i as f64 * 0.25, "dauerS": 60.0,
                       "name": format!("Ausschnitt {}", i + 1), "db": -6.0})
            })
            .collect();
        let vorher = p.clips.len();
        tue(&mut p, json!({"tat": "clipsLegen", "clips": clips}));
        assert_eq!(p.clips.len(), vorher + 100);
        let quellen: Vec<_> = p
            .sources
            .iter()
            .filter(|s| s.location == "referenz.mp3")
            .collect();
        assert_eq!(quellen.len(), 1, "hundert Ausschnitte, eine Quelle");
        let neue: Vec<&Clip> = p
            .clips
            .iter()
            .filter(|c| c.name.starts_with("Ausschnitt "))
            .collect();
        assert_eq!(neue.len(), 100);
        let ids: std::collections::BTreeSet<_> = neue.iter().map(|c| c.id.0.clone()).collect();
        assert_eq!(ids.len(), 100, "jede Kennung einmal");
        // Ausschnitt 58: Quelle ab 14,25 s, eine Sekunde Material fuer einen halben Takt bei 120 BPM.
        let c = neue.iter().find(|c| c.name == "Ausschnitt 58").unwrap();
        assert_eq!(c.track_id, spuren[1]);
        assert_eq!(c.gain_db, -6.0);
        assert!(
            matches!(c.content, ClipContent::Audio { source_start: SourceTime(s), source_duration: SourceTime(d), .. }
            if (s - 14.25).abs() < 1e-9 && (d - 1.0).abs() < 1e-9)
        );
        // Uebereinander: an Takt 4 liegen zwei Clips auf zwei Spuren.
        let takt4 = zeit(4.0).unwrap();
        let gleichzeitig: Vec<_> = neue.iter().filter(|c| c.start == takt4).collect();
        assert_eq!(gleichzeitig.len(), 2);
        assert_ne!(gleichzeitig[0].track_id, gleichzeitig[1].track_id);
    }

    /// Kontrolle: Ein falscher Eintrag mitten in der Liste nimmt keinen Clip an.
    #[test]
    fn clips_legen_bleibt_atomar_und_nennt_den_falschen_eintrag() {
        let mut p = projekt();
        let spur = p.tracks[0].id.clone();
        let mut clips: Vec<serde_json::Value> = (0..60)
            .map(|i| json!({"spur": spur, "pfad": "r.mp3", "startTakt": i as f64, "laengeTakte": 1.0}))
            .collect();
        clips[56]["quelleStartS"] = json!(-1.0);
        let vor = p.clone();
        let w =
            Strukturwunsch::schnitt_wunsch(&json!({"tat": "clipsLegen", "clips": clips})).unwrap();
        let fehler = strukturieren(&mut p, &w).unwrap_err();
        assert!(
            fehler.message.starts_with("Clip 57 von 60"),
            "{}",
            fehler.message
        );
        assert_eq!(p, vor, "nichts angelegt");
        for leer in [json!([]), json!((0..=CLIPS_LEGEN_MAX).map(|i| json!({"spur": spur, "pfad": "r.mp3", "startTakt": i as f64, "laengeTakte": 1.0})).collect::<Vec<_>>())] {
            let w = Strukturwunsch::schnitt_wunsch(&json!({"tat": "clipsLegen", "clips": leer})).unwrap();
            assert!(strukturieren(&mut p, &w).is_err());
            assert_eq!(p, vor);
        }
        assert!(
            Strukturwunsch::schnitt_wunsch(
                &json!({"tat": "clipsLegen", "clips": [{"spur": spur, "pfad": "r.mp3", "startTakt": 0, "laengeTakte": 1, "fremd": 1}]})
            )
            .is_err(),
            "unbekannte Felder je Eintrag werden abgewiesen"
        );
    }

    #[test]
    fn falsche_schnittabsicht_bleibt_atomar_und_letzte_spur_bleibt() {
        let mut p = projekt();
        let vor = p.clone();
        let id = p.clips[0].id.clone();
        let w = Strukturwunsch::schnitt_wunsch(&json!({"tat":"clipTeilen","clip":id,"beiTakt":9}))
            .unwrap();
        assert!(strukturieren(&mut p, &w).is_err());
        assert_eq!(p, vor);
        assert!(
            Strukturwunsch::schnitt_wunsch(
                &json!({"tat":"clipSetzen","clip":id,"farbe":99,"unbekannt":true})
            )
            .is_err()
        );
        let zweite = p.tracks[1].id.clone();
        tue(&mut p, json!({"tat":"spurLoeschen","spur":zweite}));
        let vor = p.clone();
        let letzte = p.tracks[0].id.clone();
        let w =
            Strukturwunsch::schnitt_wunsch(&json!({"tat":"spurLoeschen","spur":letzte})).unwrap();
        assert!(strukturieren(&mut p, &w).is_err());
        assert_eq!(p, vor);
    }

    #[test]
    fn kanal_effekte_arbeiten_mit_stabilen_ids_geordneter_kette_und_undo() {
        let mut p = projekt();
        let spur = p.tracks[0].id.clone();
        tue(
            &mut p,
            json!({"tat":"effektAnlegen","spurId":spur,"art":"echo"}),
        );
        let echo = p.tracks[0].channel.effects[0].id.clone();
        assert!(echo.valid());
        assert_eq!(p.tracks[0].channel.effects[0].kind, EffectKind::Echo);
        tue(
            &mut p,
            json!({"tat":"effektAnlegen","spurId":spur,"art":"hall"}),
        );
        let hall = p.tracks[0].channel.effects[1].id.clone();
        tue(
            &mut p,
            json!({"tat":"effektVerschieben","spurId":spur,"effektId":echo,"platz":2}),
        );
        assert_eq!(
            p.tracks[0]
                .channel
                .effects
                .iter()
                .map(|e| &e.id)
                .collect::<Vec<_>>(),
            vec![&hall, &echo]
        );
        tue(
            &mut p,
            json!({"tat":"effektSetzen","spurId":spur,"effektId":echo,"mix":0.25,"bypassed":true}),
        );
        let echo_stand = p.tracks[0]
            .channel
            .effects
            .iter()
            .find(|e| e.id == echo)
            .unwrap();
        assert_eq!(echo_stand.mix, 0.25);
        assert!(echo_stand.bypassed);
        let vorher = p.clone();
        let absage = Strukturwunsch::schnitt_wunsch(
            &json!({"tat":"effektSetzen","spurId":spur,"effektId":echo,"mix":1.5}),
        )
        .unwrap();
        assert!(strukturieren(&mut p, &absage).is_err());
        assert_eq!(p, vorher, "ungueltige Parameter schreiben nichts");
        tue(
            &mut p,
            json!({"tat":"effektEntfernen","spurId":spur,"effektId":hall}),
        );
        assert_eq!(p.tracks[0].channel.effects.len(), 1);
        assert_eq!(p.tracks[0].channel.effects[0].id, echo);
    }

    #[test]
    fn vollsignal_inserts_sind_typisiert_und_parameters_wird_vollstaendig_ersetzt() {
        let mut p = projekt();
        let spur = p.tracks[0].id.clone();
        tue(
            &mut p,
            json!({
                "tat":"effektAnlegen","spurId":spur,"art":"filter",
                "parameters":{"mode":"highpass","cutoffHz":220.0,"resonanceQ":1.2}
            }),
        );
        let id = p.tracks[0].channel.effects[0].id.clone();
        let fx = &p.tracks[0].channel.effects[0];
        assert_eq!(fx.kind, EffectKind::Filter);
        assert_eq!(fx.mix, 1.0);
        assert_eq!(fx.parameters["mode"], "highpass");

        let vorher = p.clone();
        let absicht = Strukturwunsch::schnitt_wunsch(&json!({
            "tat":"effektSetzen","spurId":spur,"effektId":id,
            "parameters":{"cutoffHz":440.0}
        }))
        .unwrap();
        assert!(strukturieren(&mut p, &absicht).is_err());
        assert_eq!(p, vorher, "unvollstaendige Vollersetzung aendert nichts");

        tue(
            &mut p,
            json!({
                "tat":"effektSetzen","spurId":spur,"effektId":id,
                "parameters":{"mode":"lowpass","cutoffHz":440.0,"resonanceQ":0.8}
            }),
        );
        let fx = &p.tracks[0].channel.effects[0];
        assert_eq!(fx.parameters.len(), 3);
        assert_eq!(fx.parameters["mode"], "lowpass");

        let echo =
            json!({"tat":"effektAnlegen","spurId":spur,"art":"echo","parameters":{"anything":1}});
        assert!(Strukturwunsch::schnitt_wunsch(&echo).is_ok());
        let vorher = p.clone();
        let absicht = Strukturwunsch::schnitt_wunsch(&echo).unwrap();
        assert!(strukturieren(&mut p, &absicht).is_err());
        assert_eq!(p, vorher, "Echo nimmt keine Insert-Parameter an");
    }

    #[test]
    fn neue_insert_taten_erzeugen_gueltige_typisierte_standardparameter() {
        let mut p = projekt();
        let spur = p.tracks[0].id.clone();
        for (art, kind) in [
            ("filter", EffectKind::Filter),
            ("saturation", EffectKind::Saturation),
            ("compressor", EffectKind::Compressor),
            ("distortionChain", EffectKind::DistortionChain),
            ("movement", EffectKind::Movement),
            ("gate", EffectKind::Gate),
        ]
        .into_iter()
        .chain(crate::projekt::spureffekte::tafelarten().map(|(t, kind)| (t.art, kind)))
        {
            tue(
                &mut p,
                json!({"tat":"effektAnlegen","spurId":spur,"art":art}),
            );
            let effect = p.tracks[0].channel.effects.last().unwrap();
            assert_eq!(effect.kind, kind);
            // Inserts voll, die Verzerrerkette mit ihrer Vorgabe 0,8, die Bewegung mit 0,5.
            assert_eq!(effect.mix, kind.vorgabe_mix());
            crate::projekt::effekt_parameter::pruefe_effekt_parameter(effect).unwrap();
        }
    }

    #[test]
    fn fx_taten_weisen_geteilte_eingefrorene_und_fremde_spuren_atomar_ab() {
        let pruefe = |mut p: Project, spur: ObjectId, tat: serde_json::Value| {
            let vorher = p.clone();
            let absicht = Strukturwunsch::schnitt_wunsch(&tat).unwrap();
            assert!(strukturieren(&mut p, &absicht).is_err(), "{tat}");
            assert_eq!(p, vorher, "abgewiesene FX-Ziele bleiben unveraendert");
            assert_eq!(spur, vorher.tracks[0].id);
        };

        let mut geteilt = projekt();
        let spur = geteilt.tracks[0].id.clone();
        geteilt.arrangements.push(Arrangement {
            id: ObjectId("kind-arrangement".into()),
            name: "Kind".into(),
            length: MusicalTime::ZERO,
            track_ids: vec![spur.clone()],
            markers: vec![],
            regions: vec![],
        });
        pruefe(
            geteilt,
            spur.clone(),
            serde_json::json!({"tat":"effektAnlegen","spurId":spur,"art":"echo"}),
        );

        let mut eingefroren = projekt();
        let spur = eingefroren.tracks[0].id.clone();
        eingefroren.clips[0].processing.push(Processing {
            id: ObjectId("freeze".into()),
            kind: ProcessingKind::Freeze,
            enabled: true,
            parameters: Default::default(),
            source_range: None,
            frequency_range_hz: None,
            result_source_id: Some(ObjectId("freeze-source".into())),
        });
        pruefe(
            eingefroren,
            spur.clone(),
            serde_json::json!({"tat":"effektAnlegen","spurId":spur,"art":"hall"}),
        );

        let mut fremd = projekt();
        let spur = fremd.tracks[0].id.clone();
        fremd.tracks[0].deck_id = Some(ObjectId("deck-a".into()));
        pruefe(
            fremd,
            spur.clone(),
            serde_json::json!({"tat":"effektAnlegen","spurId":spur,"art":"echo"}),
        );
    }

    #[test]
    fn arrangementeffektgrenze_zaehlt_nur_wirklich_aktive_effekte() {
        let mut p = projekt();
        let spur = p.tracks[0].id.clone();
        p.tracks[0].channel.effects = (0..32)
            .map(|i| Effect {
                id: ObjectId(format!("fx-{i}")),
                kind: EffectKind::Echo,
                enabled: true,
                bypassed: i == 31,
                mix: 0.5,
                beats: 1.0,
                length: 0.5,
                damping: 0.5,
                parameters: Default::default(),
            })
            .collect();
        tue(
            &mut p,
            json!({"tat":"effektAnlegen","spurId":spur,"art":"hall"}),
        );
        assert_eq!(p.tracks[0].channel.effects.len(), 33);
        let vorher = p.clone();
        let tat = Strukturwunsch::schnitt_wunsch(
            &json!({"tat":"effektAnlegen","spurId":spur,"art":"echo"}),
        )
        .unwrap();
        assert!(
            strukturieren(&mut p, &tat).is_err(),
            "33. aktiver Arrangement-Effekt wird atomar abgewiesen"
        );
        assert_eq!(p, vorher);
    }
}
