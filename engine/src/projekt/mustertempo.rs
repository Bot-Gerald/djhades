//! Das Tempo eines Musters.
//!
//! Ein Sequenzer hat ein Grundtempo ([`SequencerState::tempo_bpm`]). Ein Muster darf ein eigenes tragen
//! ([`Pattern::tempo_bpm`]); fehlt es, gilt das Grundtempo. Welche Zahl gilt, sagt nur diese Datei: Plan, Render,
//! Klangladen, Einfrieren, Vorhören und Übergabe fragen alle hier.
//!
//! Eine Folge spielt in einem Tempo.

use super::{ObjectId, Pattern, Project, SequencerState};

/// Derselbe Bereich wie beim Grundtempo.
pub(crate) const BEREICH: std::ops::RangeInclusive<f64> = 40.0..=220.0;

/// Das Tempo, in dem dieses Muster an seinem Sequenzer klingt.
pub(crate) fn von(state: &SequencerState, muster: &Pattern) -> f64 {
    muster.tempo_bpm.unwrap_or(state.tempo_bpm)
}

/// Ob ein Muster dieses Sequenzers ein eigenes Tempo trägt. Nur dann setzt sein Plan das Tempo an jedem Fensteranfang, auch
/// an denen der Muster ohne eigenes: Sonst kehrte das Grundtempo nach einem schnelleren Muster nicht zurück.
pub(crate) fn traegt_eigenes(projekt: &Project, state: &SequencerState) -> bool {
    projekt
        .patterns
        .iter()
        .any(|m| m.tempo_bpm.is_some() && state.pattern_ids.contains(&m.id))
}

/// Die Muster eines Durchlaufs: die Glieder der Kette, wenn sie an ist, sonst das spielende.
fn muster_der_folge(state: &SequencerState) -> Vec<&ObjectId> {
    if state.chain_enabled && !state.chain.is_empty() {
        let klingend = state.chain.iter().filter(|glied| glied.repeats > 0);
        klingend.map(|glied| &glied.pattern_id).collect()
    } else {
        vec![&state.playing_pattern_id]
    }
}

/// Das Tempo der Folge, die dieser Sequenzer spielt. `Err` ist der Satz für eine Kette, deren Muster verschieden schnell
/// sind.
pub(crate) fn folge(projekt: &Project, state: &SequencerState) -> Result<f64, String> {
    let mut tempi = muster_der_folge(state).into_iter().filter_map(|id| {
        let muster = projekt.patterns.iter().find(|m| &m.id == id)?;
        Some(von(state, muster))
    });
    let erstes = tempi.next().unwrap_or(state.tempo_bpm);
    match tempi.find(|bpm| *bpm != erstes) {
        None => Ok(erstes),
        Some(anderes) => Err(format!(
            "Eine Kette spielt in einem Tempo, hier stehen Muster mit {} und {} BPM: die Kette ausschalten oder den Mustern \
             dasselbe Tempo geben",
            zahl(erstes),
            zahl(anderes)
        )),
    }
}

/// Stellt das Tempo der Folge auf `bpm`, dort, wo es steht: im Muster, wenn es ein eigenes trägt, sonst im Grundtempo. So
/// kommt ein gehörtes Tempo in ein Dokument, ohne ein anderes Muster zu verstellen.
pub(crate) fn stelle_folge(muster: &mut [Pattern], state: &mut SequencerState, bpm: f64) {
    let folge: Vec<ObjectId> = muster_der_folge(state).into_iter().cloned().collect();
    let mut im_grundtempo = false;
    for m in muster.iter_mut().filter(|m| folge.contains(&m.id)) {
        match &mut m.tempo_bpm {
            Some(eigenes) => *eigenes = bpm,
            None => im_grundtempo = true,
        }
    }
    if im_grundtempo {
        state.tempo_bpm = bpm;
    }
}

fn zahl(bpm: f64) -> String {
    bpm.to_string().replace('.', ",")
}

#[cfg(test)]
pub(crate) mod tests;
