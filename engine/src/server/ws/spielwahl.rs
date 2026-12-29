//! Die Spielwahl eines Sequenzers: welches Muster klingt und ob die Kette gilt.
//!
//! Zwischen Befehl und Sicherung plant die Engine womöglich neu (`folgen` nach einem Notengriff, `seqStart`): Ohne
//! Gedächtnis spränge der Lauf auf das Muster zurück, das noch in der Datei steht. Die Wahl gilt darum je Adresse
//! und Projekt, bis die Datei sie trägt; von da an ist wieder die Datei die Wahrheit.

use crate::deck::DeckId;
use crate::projekt::{ObjectId, Project, SequencerState};

/// Ein fehlendes Feld heisst: wie in der Datei.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::server) struct Spielwahl {
    muster: Option<ObjectId>,
    kette: Option<bool>,
}

impl Spielwahl {
    /// `None`, wenn der Befehl keine Wahl nennt.
    pub(in crate::server) fn neu(muster: Option<String>, kette: Option<bool>) -> Option<Self> {
        (muster.is_some() || kette.is_some()).then(|| Self {
            muster: muster.map(ObjectId),
            kette,
        })
    }

    /// Die ganze Wahl, wie sie in einem geladenen Modell steht: Nichts daran fragt noch die Datei. Zu einer Kette
    /// gehört kein einzelnes Muster.
    pub(in crate::server) fn aus_modell(projekt: &Project, deck: Option<DeckId>) -> Option<Self> {
        zustand(projekt, deck).map(|z| {
            let kette = z.chain_enabled && !z.chain.is_empty();
            Self {
                muster: (!kette).then(|| z.playing_pattern_id.clone()),
                kette: Some(kette),
            }
        })
    }

    /// Setzt die Wahl in ein geladenes Modell. Die Datei bleibt, wie sie ist.
    pub(in crate::server) fn anwenden(
        &self,
        projekt: &mut Project,
        deck: Option<DeckId>,
    ) -> Result<(), String> {
        let Some(zustand) = zustand_mut(projekt, deck) else {
            return Err("An dieser Adresse gibt es im Projekt keinen Sequenzer".into());
        };
        if let Some(muster) = &self.muster {
            if !zustand.pattern_ids.contains(muster) {
                return Err(format!(
                    "Das Muster {} gehört nicht zu diesem Sequenzer",
                    muster.0
                ));
            }
            zustand.playing_pattern_id = muster.clone();
        }
        if let Some(kette) = self.kette {
            if kette && zustand.chain.is_empty() {
                return Err("Die Kette hat noch kein Glied".into());
            }
            zustand.chain_enabled = kette;
        }
        Ok(())
    }

    /// Ob das Gedächtnis dieser Wahl noch gebraucht wird.
    pub(in crate::server) fn noch_offen(&self, projekt: &Project, deck: Option<DeckId>) -> bool {
        let Some(zustand) = zustand(projekt, deck) else {
            return false;
        };
        let muster_da = self
            .muster
            .as_ref()
            .is_none_or(|m| zustand.pattern_ids.contains(m));
        let kette_da = self.kette != Some(true) || !zustand.chain.is_empty();
        let traegt = self
            .muster
            .as_ref()
            .is_none_or(|m| zustand.playing_pattern_id == *m)
            && self.kette.is_none_or(|k| zustand.chain_enabled == k);
        muster_da && kette_da && !traegt
    }
}

/// Was die Datei an einer Adresse über die Wiedergabe sagt — der Vergleichsstand des Folgers.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(in crate::server) struct Dateiwahl {
    muster: ObjectId,
    kette: bool,
}

impl Dateiwahl {
    pub(in crate::server) fn aus(projekt: &Project, deck: Option<DeckId>) -> Option<Self> {
        zustand(projekt, deck).map(|z| Self {
            muster: z.playing_pattern_id.clone(),
            kette: z.chain_enabled,
        })
    }
}

/// Der Sequenzerzustand einer Adresse: `None` ist der globale.
pub(in crate::server) fn zustand(
    projekt: &Project,
    deck: Option<DeckId>,
) -> Option<&SequencerState> {
    match deck {
        None => projekt.global_sequencer.as_ref().map(|s| &s.state),
        Some(d) => projekt
            .decks
            .iter()
            .find(|x| usize::from(x.address) == d.index())
            .and_then(|x| x.sequencer.as_ref()),
    }
}

pub(in crate::server) fn zustand_mut(
    projekt: &mut Project,
    deck: Option<DeckId>,
) -> Option<&mut SequencerState> {
    match deck {
        None => projekt.global_sequencer.as_mut().map(|s| &mut s.state),
        Some(d) => projekt
            .decks
            .iter_mut()
            .find(|x| usize::from(x.address) == d.index())
            .and_then(|x| x.sequencer.as_mut()),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn projekt() -> Project {
        crate::projekt::migration::migrate(
            &serde_json::json!({"sequenzer":{"stimmen":4,"bpm":120,
                "musterAlle":vec![vec![vec![false; 16]; 4]; 8]}}),
            "Spielwahl",
        )
        .expect("Sequenzerprojekt")
    }

    fn muster(p: &Project, i: usize) -> String {
        zustand(p, None).expect("global").pattern_ids[i].0.clone()
    }

    #[test]
    fn ohne_felder_gibt_es_keine_wahl() {
        assert_eq!(Spielwahl::neu(None, None), None);
        assert!(Spielwahl::neu(None, Some(false)).is_some(), "Kontrolle");
    }

    /// Die Wahl steht nur im geladenen Modell; ohne sie bleibt das Muster der Datei.
    #[test]
    fn die_wahl_setzt_muster_und_kette_im_modell() {
        let vorher = projekt();
        let mut p = vorher.clone();
        let drei = muster(&p, 3);
        Spielwahl::neu(Some(drei.clone()), Some(false))
            .unwrap()
            .anwenden(&mut p, None)
            .expect("Muster 4 gibt es");
        let z = zustand(&p, None).unwrap();
        assert_eq!(z.playing_pattern_id.0, drei);
        assert!(!z.chain_enabled);
        assert_eq!(
            z.selected_pattern_id,
            zustand(&vorher, None).unwrap().selected_pattern_id,
            "die Ansicht ist nicht Sache der Wiedergabe"
        );
        assert_ne!(muster(&vorher, 0), drei, "Kontrolle: es war ein anderes");
    }

    #[test]
    fn fremdes_muster_und_leere_kette_sagen_ab() {
        let mut p = projekt();
        let vorher = p.clone();
        assert!(
            Spielwahl::neu(Some("gibt:es:nicht".into()), None)
                .unwrap()
                .anwenden(&mut p, None)
                .is_err()
        );
        assert!(
            Spielwahl::neu(None, Some(true))
                .unwrap()
                .anwenden(&mut p, None)
                .is_err()
        );
        assert_eq!(p, vorher, "eine Absage ändert nichts");
        assert!(
            Spielwahl::neu(Some(muster(&p, 0)), None)
                .unwrap()
                .anwenden(&mut p, DeckId::neu(0))
                .is_err(),
            "Deck A hat hier keinen Sequenzer"
        );
    }

    #[test]
    fn das_gedaechtnis_endet_mit_der_datei() {
        let mut p = projekt();
        let wahl = Spielwahl::neu(Some(muster(&p, 2)), Some(false)).unwrap();
        assert!(wahl.noch_offen(&p, None), "die Datei nennt noch Muster 1");
        zustand_mut(&mut p, None).unwrap().playing_pattern_id = ObjectId(muster(&p, 2));
        assert!(!wahl.noch_offen(&p, None), "gesichert");
        let fort = Spielwahl::neu(Some("fort".into()), None).unwrap();
        assert!(
            !fort.noch_offen(&p, None),
            "ein gelöschtes Muster hält nichts fest"
        );
    }
}
