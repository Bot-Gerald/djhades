//! Das Tempo eines Plans im Sequenzer und im Spiegel.
//!
//! Im Lauf stellt es der Plan selbst, mit einem Ereignis am Anfang jedes Musterfensters und auf den Frame genau. Der
//! Steuerpfad tut, was ein Ereignis nicht kann: Er schickt den Befehl, wo keines kommt (es läuft nichts, oder das letzte
//! eigene Tempo ist eben weggefallen), und er zieht nach, was aus dem Tempo gerechnet ist: das Tempo im Spiegel, aus dem ein
//! neuer Insert und ein Gerätewechsel lesen, und die Echozeit des Effektpaars, die in Sekunden im Sequenzer liegt.
//!
//! Ein Projekt ohne Tempo je Muster kommt hier nicht vorbei: Es bekommt keinen zusätzlichen Befehl.

use tracing::warn;

use super::spielwahl::zustand;
use crate::audio::AudioHandle;
use crate::commands::{AudioBefehl, SeqBefehl, Seqadresse};
use crate::deck::DeckId;
use crate::projekt::{Project, SequencerState, TransportOwner, mustertempo};
use crate::server::protocol::{EffektWahl, seq_fx_befehl};
use crate::server::state::AppState;

/// Was ein Plan an seiner Adresse am Tempo stellt.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(in crate::server) struct Plantempo {
    adresse: Seqadresse,
    bpm: f64,
    /// Der Plan trägt das Tempo in seinen Musterfenstern.
    im_plan: bool,
}

/// Der Sequenzer, den ein Plan an dieser Adresse spielt. Ein Deck, das sein Arrangement spielt, folgt der Tempokarte des
/// Projekts.
fn sequenzer(projekt: &Project, deck: Option<DeckId>) -> Option<&SequencerState> {
    let arrangement = deck.is_some_and(|deck| {
        projekt.decks.iter().any(|d| {
            usize::from(d.address) == deck.index()
                && d.transport.owner == TransportOwner::Arrangement
        })
    });
    zustand(projekt, deck).filter(|_| !arrangement)
}

impl Plantempo {
    /// `None`: Hier ist kein Tempo je Muster im Spiel.
    pub(in crate::server) fn von(
        projekt: &Project,
        davor: Option<&Project>,
        deck: Option<DeckId>,
    ) -> Option<Self> {
        let traegt = |p: &Project| {
            sequenzer(p, deck).is_some_and(|stand| mustertempo::traegt_eigenes(p, stand))
        };
        let im_plan = traegt(projekt);
        if !im_plan && !davor.is_some_and(traegt) {
            return None;
        }
        Some(Self {
            adresse: deck.map_or(Seqadresse::Global, Seqadresse::Deck),
            bpm: mustertempo::folge(projekt, sequenzer(projekt, deck)?).ok()?,
            im_plan,
        })
    }

    /// Die Befehle dazu. `klingt`: Dieser Plan setzt einen fort, der schon klingt; dann kommt sein Ereignis, und ein Befehl
    /// träfe noch Noten des alten.
    pub(in crate::server) fn befehle(self, state: &AppState, klingt: bool) -> Vec<AudioBefehl> {
        let mut befehle = Vec::new();
        if !(klingt && self.im_plan) {
            befehle.push(SeqBefehl::Bpm(self.bpm).an(self.adresse));
        }
        let m = state.seq_mischung(self.adresse);
        if m.seq_fx_typ == EffektWahl::Echo {
            befehle.push(seq_fx_befehl(
                self.adresse,
                m.seq_fx_typ,
                m.seq_fx_beats,
                m.seq_fx_laenge,
                m.seq_fx_daempfung,
                self.bpm,
            ));
        }
        befehle
    }

    /// Ab jetzt gilt dieses Tempo auch im Spiegel.
    pub(in crate::server) fn in_den_spiegel(self, state: &AppState) {
        state.seq(self.adresse).setze_seq_bpm(self.bpm);
    }

    /// Befehle und Spiegel in einem Zug, nachdem der Planungsdienst den Plan übernommen hat.
    pub(in crate::server) fn zieht_nach(self, state: &AppState, audio: &AudioHandle, klingt: bool) {
        if !audio.sende_alle(self.befehle(state, klingt)) {
            warn!(
                "Tempo je Muster: Der Befehlsring nahm das Tempo nicht an; es folgt mit dem nächsten Plan"
            );
            return;
        }
        self.in_den_spiegel(state);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::ObjectId;
    use crate::projekt::mustertempo::tests::{muster_mit, sequenzerprojekt};

    fn spielt(p: &mut Project, i: usize) {
        let stand = &mut p.global_sequencer.as_mut().unwrap().state;
        stand.playing_pattern_id = stand.pattern_ids[i].clone();
    }

    fn bpm(befehle: &[AudioBefehl]) -> Option<f64> {
        befehle.iter().find_map(|b| match b {
            AudioBefehl::Seq(Seqadresse::Global, SeqBefehl::Bpm(bpm)) => Some(*bpm),
            _ => None,
        })
    }

    /// Ohne Tempo je Muster geschieht nichts; mit einem gilt das des spielenden, und nach dem letzten wieder das Grundtempo.
    #[test]
    fn gestellt_wird_nur_wo_ein_muster_ein_eigenes_tempo_trug() {
        let ohne = sequenzerprojekt(134.0);
        assert_eq!(Plantempo::von(&ohne, None, None), None);
        assert_eq!(Plantempo::von(&ohne, Some(&ohne), None), None);

        let mut mit = ohne.clone();
        muster_mit(&mut mit, 1, 159.4);
        let eins = Plantempo::von(&mit, None, None).expect("ein Muster trägt eines");
        assert_eq!((eins.bpm, eins.im_plan), (134.0, true));
        spielt(&mut mit, 1);
        let zwei = Plantempo::von(&mit, None, None).unwrap();
        assert_eq!((zwei.bpm, zwei.im_plan), (159.4, true));

        let weg = Plantempo::von(&ohne, Some(&mit), None).expect("eben trug noch eines eines");
        assert_eq!((weg.bpm, weg.im_plan), (134.0, false));
        assert_eq!(
            Plantempo::von(&mit, None, DeckId::neu(0)),
            None,
            "Deck A hat hier keinen Sequenzer"
        );
    }

    /// Klingt schon ein Plan, stellt das Ereignis das Tempo; sonst, und wenn keines mehr kommt, der Befehl.
    #[test]
    fn der_befehl_geht_nur_wo_kein_ereignis_kommt() {
        let (s, _ring) = crate::server::ws::tests::zustand_mit_ring(32);
        let ohne = sequenzerprojekt(134.0);
        let mut mit = ohne.clone();
        muster_mit(&mut mit, 0, 159.4);
        let da = Plantempo::von(&mit, None, None).unwrap();
        assert_eq!(
            bpm(&da.befehle(&s, true)),
            None,
            "im Lauf trägt es der Plan"
        );
        assert_eq!(
            bpm(&da.befehle(&s, false)),
            Some(159.4),
            "im Stand der Befehl"
        );
        let weg = Plantempo::von(&ohne, Some(&mit), None).unwrap();
        assert_eq!(bpm(&weg.befehle(&s, true)), Some(134.0));
        da.in_den_spiegel(&s);
        assert_eq!(s.seq(Seqadresse::Global).seq_bpm(), 159.4);
    }

    /// Die Echozeit des Effektpaars ist eine Notenlänge: Sie geht mit dem Tempo. Ein Hall kennt keines.
    #[test]
    fn das_echo_des_effektpaars_folgt_dem_tempo() {
        let (s, _ring) = crate::server::ws::tests::zustand_mit_ring(32);
        let mut mit = sequenzerprojekt(120.0);
        muster_mit(&mut mit, 0, 150.0);
        let tempo = Plantempo::von(&mit, None, None).unwrap();
        let zeit = |befehle: &[AudioBefehl]| {
            befehle.iter().find_map(|b| match b {
                AudioBefehl::Seq(_, SeqBefehl::StimmenFx { zeit_s, .. }) => Some(*zeit_s),
                _ => None,
            })
        };
        s.spiegle_seq_mischung(Seqadresse::Global, |m| {
            m.seq_fx_typ = EffektWahl::Echo;
            m.seq_fx_beats = 0.5;
        });
        assert_eq!(
            zeit(&tempo.befehle(&s, true)),
            Some(0.2),
            "ein Achtel bei 150"
        );
        s.spiegle_seq_mischung(Seqadresse::Global, |m| m.seq_fx_typ = EffektWahl::Hall);
        assert_eq!(zeit(&tempo.befehle(&s, true)), None);
    }

    /// Das eigene Tempo eines Musters, das ein anderer Sequenzer führt, stellt hier nichts.
    #[test]
    fn ein_muster_eines_anderen_sequenzers_zaehlt_nicht() {
        let mut p = sequenzerprojekt(134.0);
        muster_mit(&mut p, 0, 159.4);
        let m = &mut p.patterns[0];
        m.owner_id = Some(ObjectId("jemand anderes".into()));
        let id = m.id.clone();
        let stand = &mut p.global_sequencer.as_mut().unwrap().state;
        stand.pattern_ids.retain(|x| *x != id);
        stand.playing_pattern_id = stand.pattern_ids[0].clone();
        assert_eq!(Plantempo::von(&p, None, None), None);
    }
}
