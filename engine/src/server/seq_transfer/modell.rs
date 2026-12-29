//! Fachlicher Transfervertrag; alle Prüfungen vor einer Deckmutation.
use crate::deck::DeckId;
use crate::projekt::planung::{
    PatternPreviewPlan, Renderlaenge, compile_sequencer_render_laenge, sequenz_mass,
};
use crate::projekt::{MusicalTime, ObjectId, PPQ, Project, SequencerState, TrackContent};
use serde::{Deserialize, Serialize};

#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct SourceRef {
    pub projekt: Option<String>,
    pub projekt_id: Option<String>,
    pub revision: String,
    pub muster_id: Option<String>,
    pub seq_deck: Option<DeckId>,
}
#[derive(Clone, Debug, Default, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Selection {
    #[serde(default)]
    pub track_ids: Vec<String>,
    #[serde(default)]
    pub note_ids: Vec<String>,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct TickRange {
    pub von_tick: i64,
    pub bis_tick: i64,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum TransferMode {
    LiveVerbinden,
    Momentaufnahme,
    FestRendern,
    ProjektBinden,
}
#[derive(Clone, Copy, Debug, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "kebab-case")]
pub(crate) enum ConflictRule {
    NurWennLeer,
    ErsetzenWennGestoppt,
}
#[derive(Clone, Copy, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct Target {
    pub deck: DeckId,
    pub erwartete_generation: Option<u64>,
}
#[derive(Clone, Debug, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(crate) struct TransferRequest {
    pub quelle: SourceRef,
    #[serde(default)]
    pub auswahl: Selection,
    pub bereich: Option<TickRange>,
    pub modus: TransferMode,
    pub abgriff: String,
    pub ziel: Target,
    pub konfliktregel: ConflictRule,
}

pub(super) fn sequencer(
    p: &Project,
    deck: Option<DeckId>,
) -> Result<(&SequencerState, &[ObjectId]), String> {
    match deck {
        None => p
            .global_sequencer
            .as_ref()
            .map(|s| (&s.state, s.track_ids.as_slice())),
        Some(d) => p
            .decks
            .iter()
            .find(|s| s.address == d.index() as u8)
            .and_then(|s| s.sequencer.as_ref().map(|q| (q, s.track_ids.as_slice()))),
    }
    .ok_or_else(|| "Die Quelle enthält an dieser Adresse keinen Sequenzer".into())
}

impl TransferRequest {
    pub(super) fn validate(&self) -> Result<(), String> {
        if self.quelle.revision.is_empty() || self.quelle.revision.len() > 256 {
            return Err("Eine erwartete Quellrevision ist erforderlich".into());
        }
        if self
            .quelle
            .projekt
            .as_deref()
            .is_some_and(|n| !super::super::projekte::name_erlaubt(n))
        {
            return Err("Projektname ist nicht erlaubt".into());
        }
        if self.auswahl.track_ids.len() > crate::audio::MAX_STIMMEN
            || self.auswahl.note_ids.len() > 65536
        {
            return Err("Auswahl überschreitet die Transferkapazität".into());
        }
        // Eine Menge statt `ids[..i].contains(id)`.
        for ids in [&self.auswahl.track_ids, &self.auswahl.note_ids] {
            let mut gesehen = std::collections::HashSet::with_capacity(ids.len());
            if ids
                .iter()
                .any(|id| !ObjectId(id.clone()).valid() || !gesehen.insert(id.as_str()))
            {
                return Err("Auswahl enthält ungültige oder doppelte Kennungen".into());
            }
        }
        if let Some(b) = self.bereich
            && (b.von_tick < 0
                || b.bis_tick <= b.von_tick
                || b.bis_tick > i64::from(PPQ) * 4 * 4096)
        {
            return Err("Bereich ist ein nichtleeres Tickfenster innerhalb von 4096 Takten".into());
        }
        if self.modus == TransferMode::LiveVerbinden {
            if self.quelle.projekt.is_some()
                || self.bereich.is_some()
                || !self.auswahl.note_ids.is_empty()
            {
                return Err("Live verbindet ganze Stimmen des laufenden Sequenzers; für eine gespeicherte Fassung, Notenauswahl oder einen Ausschnitt Momentaufnahme wählen".into());
            }
            if self.quelle.seq_deck == Some(self.ziel.deck) {
                return Err("Eine Live-Quelle kann nicht ihr eigenes Ziel sein".into());
            }
            if self.abgriff != "nach-spurkanal-vor-sendfx" {
                return Err("Live greift nach dem Spurkanal vor dem gemeinsamen Send-FX ab".into());
            }
        } else if self.abgriff != "nach-spurkanal-vor-master" {
            return Err(
                "Audioübernahmen greifen nach dem kanonischen Spurkanal vor dem Master ab".into(),
            );
        }
        if self.modus == TransferMode::ProjektBinden && self.quelle.projekt.is_none() {
            return Err("Projekt binden braucht einen gespeicherten Projektnamen".into());
        }
        if self.konfliktregel == ConflictRule::ErsetzenWennGestoppt
            && self.ziel.erwartete_generation.is_none()
        {
            return Err(
                "Ersetzen braucht die zuvor gelesene erwarteteGeneration des Zieldecks".into(),
            );
        }
        Ok(())
    }

    /// Filtert nur eine Arbeitskopie. Quellnotizen, Solo/Mute und Datei bleiben unangetastet.
    pub(super) fn select(&self, p: &Project) -> Result<(Project, u64), String> {
        if self
            .quelle
            .projekt_id
            .as_deref()
            .is_some_and(|id| id != p.id.0)
        {
            return Err("Projektkennung stimmt nicht mit der Quelle überein".into());
        }
        let (seq, owner_tracks) = sequencer(p, self.quelle.seq_deck)?;
        if let Some(id) = &self.quelle.muster_id
            && !seq.pattern_ids.iter().any(|p| &p.0 == id)
        {
            return Err("Das Muster gehört nicht zum Quellsequenzer".into());
        }
        let voices: Vec<_> = owner_tracks
            .iter()
            .filter_map(|id| p.tracks.iter().find(|t| &t.id == id))
            .filter(|t| matches!(t.content, TrackContent::Instrument { .. }))
            .collect();
        if voices.len() > crate::audio::MAX_STIMMEN {
            return Err("Quelle überschreitet die Stimmenkapazität".into());
        }
        for id in &self.auswahl.track_ids {
            if !voices.iter().any(|t| &t.id.0 == id && t.enabled) {
                return Err(format!(
                    "Gewählte Instrumentspur {id} fehlt oder ist deaktiviert"
                ));
            }
        }
        let selected = |id: &ObjectId| {
            self.auswahl.track_ids.is_empty() || self.auswahl.track_ids.contains(&id.0)
        };
        let mut mask = 0;
        for (i, t) in voices.iter().enumerate() {
            if t.enabled && selected(&t.id) {
                mask |= 1u64 << i;
            }
        }
        if mask == 0 {
            return Err("Keine aktive Instrumentspur gewählt".into());
        }
        for id in &self.auswahl.note_ids {
            if !p
                .patterns
                .iter()
                .filter(|m| seq.pattern_ids.contains(&m.id))
                .filter(|m| {
                    self.quelle
                        .muster_id
                        .as_ref()
                        .is_none_or(|id| &m.id.0 == id)
                })
                .any(|m| {
                    m.notes
                        .iter()
                        .any(|n| &n.id.0 == id && selected(&n.track_id))
                })
            {
                return Err(format!(
                    "Gewählte Note {id} gehört nicht zur gewählten Quelle"
                ));
            }
        }
        let mut out = p.clone();
        for m in &mut out.patterns {
            if seq.pattern_ids.contains(&m.id) {
                m.notes.retain(|n| {
                    selected(&n.track_id)
                        && (self.auswahl.note_ids.is_empty()
                            || self.auswahl.note_ids.contains(&n.id.0))
                });
                m.automation_ids.retain(|id| {
                    p.automation
                        .iter()
                        .find(|a| &a.id == id)
                        .is_some_and(|a| selected(&a.target_id))
                });
            }
        }
        if let Some(id) = &self.quelle.muster_id {
            let seq = match self.quelle.seq_deck {
                None => {
                    &mut out
                        .global_sequencer
                        .as_mut()
                        .ok_or("Globaler Sequenzer fehlt")?
                        .state
                }
                Some(d) => out
                    .decks
                    .iter_mut()
                    .find(|s| s.address == d.index() as u8)
                    .and_then(|s| s.sequencer.as_mut())
                    .ok_or("Deck-Sequenzer fehlt")?,
            };
            seq.playing_pattern_id = ObjectId(id.clone());
            seq.chain_enabled = false;
        }
        if self.modus == TransferMode::LiveVerbinden
            && self
                .quelle
                .muster_id
                .as_ref()
                .is_some_and(|id| id != &seq.playing_pattern_id.0 || seq.chain_enabled)
        {
            return Err("Live verbindet die tatsächlich spielende Folge; die angeforderte Musterauswahl weicht davon ab".into());
        }
        Ok((out, mask))
    }

    pub(super) fn plan(&self, p: &Project, rate: u32) -> Result<PatternPreviewPlan, String> {
        let (p, _) = self.select(p)?;
        let mass = sequenz_mass(&p, self.quelle.seq_deck.map(|d| d.index() as u8))
            .map_err(|e| e.to_string())?;
        let wish = self.bereich.map_or(Renderlaenge::Durchlaeufe(1), |b| {
            Renderlaenge::Takte(
                ((b.bis_tick + i64::from(PPQ) * 4 - 1) / (i64::from(PPQ) * 4)) as u32,
            )
        });
        let mut plan = compile_sequencer_render_laenge(
            &p,
            self.quelle.seq_deck.map(|d| d.index() as u8),
            wish,
            rate,
        )
        .map_err(|e| e.to_string())?;
        if plan.timeline.event_count() == 0 {
            return Err("Die gewählte Quelle enthält keine spielbare Note".into());
        }
        if let Some(b) = self.bereich {
            let from = crate::projekt::planung::sequenz_frames(
                &mass,
                MusicalTime::ticks(b.von_tick),
                rate,
            )
            .map_err(|e| e.to_string())?;
            let end = crate::projekt::planung::sequenz_frames(
                &mass,
                MusicalTime::ticks(b.bis_tick),
                rate,
            )
            .map_err(|e| e.to_string())?;
            plan.frames = end
                .checked_sub(from)
                .filter(|n| *n > 0)
                .ok_or("Bereich ist kürzer als ein Frame")?;
            plan.vorlauf_frames = from;
        }
        Ok(plan)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn project() -> Project {
        crate::projekt::migration::migrate(
            &serde_json::json!({"sequenzer":{
                "bpm":120.0,"laeuft":true,"muster":[[true],[true],[],[]]
            }}),
            "transfer-modell",
        )
        .unwrap()
    }
    fn request() -> TransferRequest {
        serde_json::from_value(serde_json::json!({"quelle":{"revision":"r1"},
            "modus":"momentaufnahme","abgriff":"nach-spurkanal-vor-master", "ziel":{"deck":"b"},"konfliktregel":"nur-wenn-leer"})).unwrap()
    }
    #[test]
    fn einzelstimme_und_einzelnote_aendern_nie_das_quellprojekt() {
        let p = project();
        let original = p.clone();
        let mut a = request();
        let note = &p
            .patterns
            .iter()
            .find(|m| !m.notes.is_empty())
            .unwrap()
            .notes[0];
        a.auswahl.track_ids.push(note.track_id.0.clone());
        a.auswahl.note_ids.push(note.id.0.clone());
        let (copy, mask) = a.select(&p).unwrap();
        assert_eq!(mask.count_ones(), 1);
        // Gefiltert wird wirklich: Die Quelle trägt mehr Noten als die Arbeitskopie; dass
        // `select(&p)` die Quelle nicht ändert, garantiert schon der Compiler.
        let quelle_noten = p.patterns.iter().flat_map(|m| &m.notes).count();
        assert!(quelle_noten >= 2, "die Probe braucht mehr als eine Note");
        assert_eq!(copy.patterns.iter().flat_map(|m| &m.notes).count(), 1);
        assert_ne!(copy, original);
        a.auswahl.note_ids.push("fremd".into());
        assert!(a.select(&p).is_err());
    }
    #[test]
    fn sechzehn_und_160_takte_sowie_spaeter_ursprung_bleiben_exakt() {
        let mut a = request();
        let p = project();
        a.bereich = Some(TickRange {
            von_tick: 0,
            bis_tick: 160 * 3840,
        });
        assert_eq!(a.plan(&p, 48_000).unwrap().frames, 15_360_000);
        a.bereich = Some(TickRange {
            von_tick: 16 * 3840,
            bis_tick: 32 * 3840,
        });
        let plan = a.plan(&p, 48_000).unwrap();
        assert_eq!(plan.frames, 1_536_000);
        assert_eq!(plan.vorlauf_frames, 1_536_000);
    }
    #[test]
    fn doppelte_kennungen_werden_ohne_quadratische_suche_erkannt() {
        let mut a = request();
        a.auswahl.note_ids = (0..65_535).map(|i| format!("n{i}")).collect();
        let beginn = std::time::Instant::now();
        assert!(a.validate().is_ok());
        assert!(beginn.elapsed() < std::time::Duration::from_secs(2));
        // Genau an der Kapazitätsgrenze, aber doppelt: abgewiesen wegen der Doppelung.
        a.auswahl.note_ids.push("n17".into());
        assert_eq!(a.auswahl.note_ids.len(), 65_536);
        assert_eq!(
            a.validate().unwrap_err(),
            "Auswahl enthält ungültige oder doppelte Kennungen"
        );
    }

    #[test]
    fn live_behauptet_keinen_unabhaengigen_loop_und_kein_stilles_ersetzen() {
        let mut a = request();
        a.modus = TransferMode::LiveVerbinden;
        a.abgriff = "nach-spurkanal-vor-sendfx".into();
        assert!(a.validate().is_ok());
        a.bereich = Some(TickRange {
            von_tick: 0,
            bis_tick: 3840,
        });
        assert!(a.validate().is_err());
        a = request();
        a.konfliktregel = ConflictRule::ErsetzenWennGestoppt;
        assert!(a.validate().is_err());
        a.ziel.erwartete_generation = Some(2);
        assert!(a.validate().is_ok());
    }
}
