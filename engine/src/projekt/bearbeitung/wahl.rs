//! Die Musterwahl eines Sequenzers steht neben dem Verlauf.
//!
//! Ein Schritt trägt die Wahl nicht ([`ohne_wahl`]). Ausnahme: `chainEnabled` zusammen mit der Kette selbst — wer
//! eine Kette setzt und sie damit einschaltet, bekommt mit „Vor“ beides wieder.
//! Zeigt die Wahl nach einem Schritt ins Leere, wird sie geheilt ([`wahl_heilen`]).

use super::{EditOperation, Glied, Transaction};
use crate::projekt::{Project, SequencerState};

/// Die Wahlfelder eines Sequenzerzustands, wie sie im Dokument heissen.
const WAHL: [&str; 3] = ["selectedPatternId", "playingPatternId", "chainEnabled"];

/// Ist das der Pfad eines Wahlfelds? Zurück kommen der Pfad des Sequenzerzustands und der Name des Felds.
pub(super) fn wahlfeld(pfad: &[Glied]) -> Option<(&[Glied], &str)> {
    let (letztes, zustand) = pfad.split_last()?;
    let Glied::Schluessel(feld) = letztes else {
        return None;
    };
    let schluessel = |g: &Glied, soll: &str| matches!(g, Glied::Schluessel(k) if k == soll);
    let ist_zustand = match zustand {
        [a, b] => schluessel(a, "globalSequencer") && schluessel(b, "state"),
        [a, Glied::Kennung(_), c] => schluessel(a, "decks") && schluessel(c, "sequencer"),
        _ => false,
    };
    (ist_zustand && WAHL.contains(&feld.as_str())).then_some((zustand, feld.as_str()))
}

/// Ob diese Operationen die Kette genau dieses Sequenzers ändern.
fn aendert_kette(operationen: &[EditOperation], zustand: &[Glied]) -> bool {
    operationen.iter().any(|o| {
        super::pfad::pfad_von(o).is_some_and(|p| {
            p.len() > zustand.len()
                && p.starts_with(zustand)
                && matches!(&p[zustand.len()], Glied::Schluessel(k) if k == "chain")
        })
    })
}

/// Der Schritt ohne die Musterwahl darin.
pub(super) fn ohne_wahl(schritt: Transaction) -> Transaction {
    let sieb = |operationen: Vec<EditOperation>| -> Vec<EditOperation> {
        let bleibt: Vec<bool> = operationen
            .iter()
            .map(|o| match super::pfad::pfad_von(o).and_then(wahlfeld) {
                None => true,
                Some((zustand, feld)) => {
                    feld == "chainEnabled" && aendert_kette(&operationen, zustand)
                }
            })
            .collect();
        operationen
            .into_iter()
            .zip(bleibt)
            .filter_map(|(o, b)| b.then_some(o))
            .collect()
    };
    Transaction {
        forward: sieb(schritt.forward),
        backward: sieb(schritt.backward),
    }
}

/// Richtet eine Wahl, die nach einem Schritt ins Leere zeigt: Ein verschwundenes Muster wird das erste des
/// Sequenzers, eine Kette ohne Glied ist aus. Ohne solchen Fall ändert sich nichts.
pub(crate) fn wahl_heilen(projekt: &mut Project) {
    fn heile(z: &mut SequencerState) {
        if let Some(erstes) = z.pattern_ids.first().cloned() {
            if !z.pattern_ids.contains(&z.selected_pattern_id) {
                z.selected_pattern_id = erstes.clone();
            }
            if !z.pattern_ids.contains(&z.playing_pattern_id) {
                z.playing_pattern_id = erstes;
            }
        }
        if z.chain.is_empty() {
            z.chain_enabled = false;
        }
    }
    if let Some(global) = projekt.global_sequencer.as_mut() {
        heile(&mut global.state);
    }
    for deck in &mut projekt.decks {
        if let Some(seq) = deck.sequencer.as_mut() {
            heile(seq);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::bearbeitung::{
        Direction, Recorded, apply, committed, difference, plan, record, vergiss,
    };
    use crate::projekt::{ObjectId, PatternRepeat};

    fn projekt(name: &str) -> Project {
        let mut alle = vec![vec![vec![false; 16]; 4]; 8];
        alle[0][0][0] = true;
        crate::projekt::migration::migrate(
            &serde_json::json!({"sequenzer":{"stimmen":4,"bpm":120,"musterAlle":alle}}),
            name,
        )
        .expect("Sequenzerprojekt")
    }

    fn global(p: &mut Project) -> &mut SequencerState {
        &mut p.global_sequencer.as_mut().expect("global").state
    }

    fn muster(p: &Project, i: usize) -> ObjectId {
        p.global_sequencer.as_ref().unwrap().state.pattern_ids[i].clone()
    }

    #[test]
    fn eine_wahl_allein_ist_kein_schritt() {
        let name = "wahl-kein-schritt";
        let alt = projekt(name);
        let mut neu = alt.clone();
        let vier = muster(&neu, 4);
        global(&mut neu).selected_pattern_id = vier.clone();
        global(&mut neu).playing_pattern_id = vier;
        assert!(!difference(&alt, &neu).unwrap().forward.is_empty());
        let Recorded::Nichts(stand) = record(name, Some(1), &alt, &neu, "r1") else {
            panic!("eine Musterwahl ist keine Bearbeitung");
        };
        assert_eq!(stand.undo_groups, 0);
        vergiss(name);
    }

    #[test]
    fn kette_setzen_bleibt_ein_schritt_samt_schalter() {
        let name = "wahl-kette-schritt";
        let alt = projekt(name);
        let mut neu = alt.clone();
        let zwei = muster(&neu, 1);
        global(&mut neu).chain = vec![PatternRepeat::new(zwei.clone(), 2)];
        global(&mut neu).chain_enabled = true;
        global(&mut neu).selected_pattern_id = zwei.clone();
        assert!(matches!(
            record(name, Some(1), &alt, &neu, "r1"),
            Recorded::Gemerkt(_)
        ));
        let mut jetzt = neu.clone();
        let fuenf = muster(&jetzt, 5);
        global(&mut jetzt).chain_enabled = false;
        global(&mut jetzt).playing_pattern_id = fuenf.clone();
        global(&mut jetzt).selected_pattern_id = fuenf.clone();
        let zurueck = plan(name, Some(1), Direction::Undo, "r1", &jetzt)
            .expect("die Wahl seither ist kein Konflikt");
        apply(&mut jetzt, &zurueck.operations).unwrap();
        wahl_heilen(&mut jetzt);
        jetzt.validate().expect("gültig");
        assert!(global(&mut jetzt).chain.is_empty());
        assert_eq!(
            global(&mut jetzt).selected_pattern_id,
            fuenf,
            "die Ansicht bleibt"
        );
        committed(name, Some(1), Direction::Undo, "r2");
        let vor = plan(name, Some(1), Direction::Redo, "r2", &jetzt).expect("wieder vor");
        apply(&mut jetzt, &vor.operations).unwrap();
        assert!(
            global(&mut jetzt).chain_enabled,
            "„Vor“ schaltet sie wieder ein"
        );
        assert_eq!(global(&mut jetzt).chain.len(), 1);
        assert_eq!(global(&mut jetzt).selected_pattern_id, fuenf);
        vergiss(name);
    }

    /// Ein Schritt, der nebenbei die Wahl mitschrieb, nimmt nur die Bearbeitung zurück.
    #[test]
    fn ein_gemischter_schritt_nimmt_die_ansicht_nicht_mit() {
        let name = "wahl-gemischt";
        let alt = projekt(name);
        let mut neu = alt.clone();
        neu.patterns[0].notes[0].pitch = 40;
        let drei = muster(&neu, 2);
        global(&mut neu).selected_pattern_id = drei.clone();
        global(&mut neu).playing_pattern_id = drei.clone();
        assert!(matches!(
            record(name, None, &alt, &neu, "r1"),
            Recorded::Gemerkt(_)
        ));
        let schritt = plan(name, None, Direction::Undo, "r1", &neu).unwrap();
        apply(&mut neu, &schritt.operations).unwrap();
        assert_eq!(
            neu.patterns[0].notes[0].pitch,
            alt.patterns[0].notes[0].pitch
        );
        assert_eq!(global(&mut neu).selected_pattern_id, drei);
        vergiss(name);
    }

    #[test]
    fn eine_wahl_ins_leere_wird_geheilt() {
        let mut p = projekt("wahl-heilen");
        global(&mut p).chain_enabled = true;
        global(&mut p).playing_pattern_id = ObjectId("fort".into());
        global(&mut p).selected_pattern_id = ObjectId("fort".into());
        assert!(p.validate().is_err(), "Kontrolle");
        wahl_heilen(&mut p);
        p.validate().expect("geheilt");
        let erstes = muster(&p, 0);
        assert_eq!(global(&mut p).playing_pattern_id, erstes);
        let gesund = p.clone();
        wahl_heilen(&mut p);
        assert_eq!(p, gesund, "ohne Schaden ändert sich nichts");
    }

    /// Die Felder werden am Pfad erkannt, nicht am Namen: Ein gleichnamiges Feld anderswo bleibt im Verlauf.
    #[test]
    fn nur_die_felder_des_sequenzerzustands_zaehlen() {
        let s = |k: &str| Glied::Schluessel(k.into());
        let global = [s("globalSequencer"), s("state"), s("playingPatternId")];
        assert!(wahlfeld(&global).is_some());
        let deck = [
            s("decks"),
            Glied::Kennung("deck:a".into()),
            s("sequencer"),
            s("chainEnabled"),
        ];
        assert!(wahlfeld(&deck).is_some());
        for fremd in [
            vec![s("extensions"), s("selectedPatternId")],
            vec![s("globalSequencer"), s("state"), s("tempoBpm")],
            vec![s("globalSequencer"), s("playingPatternId")],
        ] {
            assert!(wahlfeld(&fremd).is_none(), "{fremd:?}");
        }
    }
}
