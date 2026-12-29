//! Fahrten im Stück: eine Linie auf dem Clubfilter, die einem Glied der Kette gehört und nicht seinem Muster. Sie
//! läuft über alle Wiederholungen des Glieds durch.
//!
//! Die eine Stelle für alle Wege durch die Kette, wie bei den Pausen: Der Live-Plan und der Datei-Export legen hier je
//! Glied dieselben Strecken an. Übersetzt werden sie wie die Bahn eines Musters ([`append_fahrt_window`]); der Callback
//! kennt keinen Unterschied. An einer Naht steht die Freigabe des einen Teils vor der Strecke des nächsten, beide im
//! selben Frame.

use super::PlanningError;
use super::compiler::{IdRegistry, UnframedEvent, append_fahrt_window};
use super::ereignis::{CallbackData, ObjectHandle, ParameterHandle};
use crate::projekt::{
    AutomationLane, AutomationMode, AutomationPoint, ChainSweep, MusicalTime, ObjectId, Project,
    SequencerState,
};

/// Die Linien eines Kettenglieds, aufgelöst für einen Plan.
#[derive(Debug)]
pub(super) struct Gliedlinien {
    bahnen: Vec<AutomationLane>,
    ziel: ObjectHandle,
    regler: Vec<ParameterHandle>,
}

impl Gliedlinien {
    /// `None`, wenn diesem Teil keine Linie gehört.
    pub(super) fn neu(
        linien: &[ChainSweep],
        besitzer: &ObjectId,
        muster: &ObjectId,
        registry: &IdRegistry,
    ) -> Result<Option<Self>, PlanningError> {
        if linien.is_empty() {
            return Ok(None);
        }
        Ok(Some(Self {
            bahnen: linien.iter().map(|l| bahn(l, besitzer, muster)).collect(),
            ziel: registry.handle(besitzer)?,
            regler: linien
                .iter()
                .map(|l| registry.parameter_handle(&l.parameter))
                .collect::<Result<_, _>>()?,
        }))
    }

    /// Legt die Linien an den Anfang ihres Glieds. `laenge` zählt alle seine Wiederholungen, `ausgabe` reicht vom Anfang
    /// des Glieds bis dorthin, wo der Plan endet: Dahinter klingt nichts mehr.
    pub(super) fn anhaengen(
        &self,
        registry: &IdRegistry,
        laenge: MusicalTime,
        ausgabe: (MusicalTime, MusicalTime),
        occurrence: u32,
        events: &mut Vec<UnframedEvent>,
    ) -> Result<(), PlanningError> {
        for bahn in &self.bahnen {
            append_fahrt_window(
                registry,
                bahn,
                self.ziel,
                MusicalTime::ZERO,
                laenge,
                ausgabe.0,
                ausgabe,
                occurrence,
                // Kein Musterplatz: Die Linie ist keine Bahn, die ein Loslassen im Muster ausschalten könnte.
                0,
                events,
            )?;
        }
        Ok(())
    }

    /// Ob dieses Ereignis der Bahn gehört, die das Muster selbst auf einen der Regler hat: Unter der Linie des Teils
    /// schweigt sie, samt ihrer Freigabe am Ende jedes Durchgangs. Andere Regler fährt das Muster weiter.
    pub(super) fn verdraengt(&self, event: &UnframedEvent) -> bool {
        event.template.target == self.ziel
            && matches!(
                event.template.data,
                CallbackData::Fahrt { parameter, .. } if self.regler.contains(&parameter)
            )
    }
}

/// Eine Linie in der Form einer Bahn. Eigene Kennungen hat sie nicht: Sie trägt die ihres Musters, und die kennt jeder Plan.
fn bahn(linie: &ChainSweep, besitzer: &ObjectId, muster: &ObjectId) -> AutomationLane {
    AutomationLane {
        id: muster.clone(),
        target_id: besitzer.clone(),
        effect_id: None,
        parameter: linie.parameter.clone(),
        enabled: true,
        mode: AutomationMode::Read,
        points: linie
            .points
            .iter()
            .map(|p| AutomationPoint {
                id: muster.clone(),
                at: p.at,
                value: p.value,
                curve: p.curve.clone(),
            })
            .collect(),
        rhythmus: None,
    }
}

/// Alle Sequenzer des Projekts mit ihrer Adresse und der Kennung, auf die eine Fahrt zielt.
fn sequenzer(project: &Project) -> impl Iterator<Item = (Option<u8>, &ObjectId, &SequencerState)> {
    let global = project
        .global_sequencer
        .iter()
        .map(|g| (None, &g.id, &g.state));
    let decks = project
        .decks
        .iter()
        .filter_map(|d| Some((Some(d.address), &d.id, d.sequencer.as_ref()?)));
    global.chain(decks)
}

/// Die Regler aller Linien, für die Namenstafel des Plans.
pub(super) fn regler(project: &Project) -> impl Iterator<Item = &String> {
    sequenzer(project)
        .flat_map(|(_, _, s)| &s.chain)
        .flat_map(|glied| &glied.sweeps)
        .map(|linie| &linie.parameter)
}

/// Die Linien, die ein Sequenzer gerade spielt, als Bahnen für [`super::binde_automation`]: Sie stehen an der Kette und nicht
/// unter `automation`. Ohne laufende Kette keine.
pub(crate) fn kettenbahnen(project: &Project, deck: Option<u8>) -> Vec<AutomationLane> {
    sequenzer(project)
        .filter(|(adresse, _, s)| *adresse == deck && s.chain_enabled)
        .flat_map(|(_, besitzer, s)| {
            s.chain.iter().flat_map(move |glied| {
                glied
                    .sweeps
                    .iter()
                    .map(move |linie| bahn(linie, besitzer, &glied.pattern_id))
            })
        })
        .collect()
}

#[cfg(test)]
#[path = "kettenfahrt_tests.rs"]
mod tests;
