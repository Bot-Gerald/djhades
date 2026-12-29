//! Welche Klangbänke ein Stück braucht. Steuerpfad: reine Rechnung am Dokument.
//!
//! Eine Spur spielt eine Bank in jedem Muster, in dem sie mindestens eine Note hat. Welche Bank, sagen ihr Grundklang, der
//! eigene Klang dieses Musters und ihre Fahrten. Stumm, Solo und „Spur aus“ zählen nicht mit: Wer eine Spur dazuschaltet,
//! hört sie sofort.

use std::collections::HashSet;

use super::{musterklang, spurklang};
use crate::audio::geraete::{self as katalog, GERAET_PARAM_MAX, GeraeteStimme, baenke_der_werte};
use crate::audio::klangbank::{Bankbedarf, Bankmenge};
use crate::projekt::klangvertrag::geraetespur_bereinigt;
use crate::projekt::{AutomationLane, ObjectId, Project, Track};

/// Der Bedarf des Sequenzers mit diesen Spuren, in ihrer Stimmenfolge. `global`: Es ist der globale; nur er trägt einen
/// Klang je Muster.
pub(crate) fn bankbedarf(p: &Project, spuren: &[&Track], global: bool) -> Bankbedarf {
    let geraete = super::lesen(p).ok().flatten();
    let klang = if global {
        musterklang::plaetze(p, spuren).ok().flatten()
    } else {
        None
    };
    let plaetze: &[ObjectId] = match &p.global_sequencer {
        Some(s) if global => &s.state.pattern_ids,
        _ => &[],
    };
    let mit_noten: Vec<HashSet<&ObjectId>> = p
        .patterns
        .iter()
        .map(|m| m.notes.iter().map(|n| &n.track_id).collect())
        .collect();
    let mut bedarf = Bankbedarf::default();
    for (stimme, track) in spuren.iter().enumerate() {
        let mut alle = Bankmenge::default();
        if let Ok(Some(k)) = spurklang(geraete.as_ref(), &geraetespur_bereinigt(track)) {
            let grund: Bankmenge = baenke_der_werte(k.art, &k.werte).collect();
            let fahrten = fahrtbaenke(&p.automation, track, k.art, &k.werte);
            alle = grund.und(fahrten);
            for (muster, noten) in p.patterns.iter().zip(&mit_noten) {
                let eigen = plaetze
                    .iter()
                    .position(|id| id == &muster.id)
                    .and_then(|platz| klang.as_ref()?.get(platz))
                    .and_then(|platz| platz.iter().find(|s| s.stimme == stimme))
                    .map(|s| baenke_der_werte(s.art, &s.werte).collect());
                let hier = eigen.unwrap_or(grund).und(fahrten);
                alle = alle.und(hier);
                if noten.contains(&track.id) {
                    bedarf.stueck = bedarf.stueck.und(hier);
                }
            }
        }
        bedarf.je_stimme.push(alle);
    }
    bedarf
}

/// Welche Bänke eine Fahrt dieser Spur dazuholt: Ein Wahlregler kann die Bank selbst wählen, und zwischen zwei Punkten
/// kommt er an jeder Stufe vorbei.
pub(crate) fn fahrtbaenke(
    bahnen: &[AutomationLane],
    track: &Track,
    art: GeraeteStimme,
    werte: &[f32; GERAET_PARAM_MAX],
) -> Bankmenge {
    let mut menge = Bankmenge::default();
    for b in bahnen
        .iter()
        .filter(|b| b.enabled && b.effect_id.is_none() && b.target_id == track.id)
    {
        let Some(index) = katalog::param_index(art, &b.parameter).map(usize::from) else {
            continue;
        };
        let Some(stufen) = katalog::tafel(art).get(index).and_then(|p| p.stufen) else {
            continue;
        };
        let stufe = |wert: f64| wert.round().clamp(0.0, (stufen.len() - 1) as f64) as usize;
        let punkte = || b.points.iter().map(|p| stufe(p.value));
        let (Some(von), Some(bis)) = (punkte().min(), punkte().max()) else {
            continue;
        };
        for s in von..=bis {
            let mut dort = *werte;
            dort[index] = s as f32;
            menge = menge.und(baenke_der_werte(art, &dort).collect());
        }
    }
    menge
}

#[cfg(test)]
#[path = "bankbedarf_tests.rs"]
mod tests;
