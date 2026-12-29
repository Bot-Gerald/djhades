//! Begrenzte priorisierte Transportspur. Beide Producer gehoeren demselben
//! Sendermutex. Im Callback nur Copy-Daten.

use super::reglermessung::{ReglerMarke, ReglerMessung};
use crate::commands::{AudioBefehl, SEQ_ADRESSEN, SeqBefehl, Seqadresse};
use crate::deck::{DeckId, MAX_KANAELE};
use rtrb::Consumer;
use std::sync::Arc;

pub(super) const PRIORITAETSPLAETZE: usize = 64;
pub(super) const MAX_PRIORITAET_PRO_BLOCK: usize = 32;
pub(super) const TRANSPORTZIELE: usize = MAX_KANAELE + 2 * SEQ_ADRESSEN + 2;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum TransportZiel {
    Deck(DeckId),
    Seq(Seqadresse),
    Tasten(Seqadresse),
    Schnitt,
    Dateivorschau,
}
impl TransportZiel {
    pub(super) fn index(self) -> usize {
        match self {
            Self::Deck(d) => d.index(),
            Self::Seq(a) => MAX_KANAELE + a.index(),
            Self::Tasten(a) => MAX_KANAELE + SEQ_ADRESSEN + a.index(),
            Self::Schnitt => MAX_KANAELE + 2 * SEQ_ADRESSEN,
            Self::Dateivorschau => MAX_KANAELE + 2 * SEQ_ADRESSEN + 1,
        }
    }
}

/// Ein exakt paralleler Metadatensatz je sichtbarem normalen Ringbefehl.
/// Metadaten werden vor dem Befehl publiziert; beide werden zusammen entnommen.
#[derive(Debug, Clone, Copy)]
pub(super) struct Befehlsordnung {
    pub nummer: u64,
    pub ziel: Option<TransportZiel>,
    pub planfreigabe: Option<(u8, u32)>,
    pub gesendet_ns: Option<u64>,
    pub regler: Option<ReglerMarke>,
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Halt {
    DeckPause(DeckId),
    DeckStop(DeckId),
    /// Der Cue-Rücksprung an einen Punkt: Halt und Ziel als ein Wert, wie `DeckStop` an den Anfang.
    DeckStopBei(DeckId, u64),
    SeqStop(Seqadresse),
    AlleNotenAus(Seqadresse),
    SchnittPause,
    DateivorschauStop,
    PlanSperre(u8),
}
impl Halt {
    pub(super) fn aus_befehl(b: &AudioBefehl) -> Option<Self> {
        match b {
            AudioBefehl::DeckPause(d) => Some(Self::DeckPause(*d)),
            AudioBefehl::DeckStop(d) => Some(Self::DeckStop(*d)),
            AudioBefehl::DeckStopBei(d, frame) => Some(Self::DeckStopBei(*d, *frame)),
            AudioBefehl::Seq(a, SeqBefehl::Stop) => Some(Self::SeqStop(*a)),
            AudioBefehl::Seq(a, SeqBefehl::AlleNotenAus) => Some(Self::AlleNotenAus(*a)),
            AudioBefehl::SchnittPlay(false) => Some(Self::SchnittPause),
            AudioBefehl::DateivorschauStop => Some(Self::DateivorschauStop),
            _ => None,
        }
    }
    pub(super) fn ziel(self) -> Option<TransportZiel> {
        match self {
            Self::DeckPause(d) | Self::DeckStop(d) | Self::DeckStopBei(d, _) => {
                Some(TransportZiel::Deck(d))
            }
            Self::SeqStop(a) => Some(TransportZiel::Seq(a)),
            Self::AlleNotenAus(a) => Some(TransportZiel::Tasten(a)),
            Self::SchnittPause => Some(TransportZiel::Schnitt),
            Self::DateivorschauStop => Some(TransportZiel::Dateivorschau),
            Self::PlanSperre(a) => seqadresse(a).map(TransportZiel::Seq),
        }
    }
    pub(super) fn befehl(self) -> Option<AudioBefehl> {
        match self {
            Self::DeckPause(d) => Some(AudioBefehl::DeckPause(d)),
            Self::DeckStop(d) => Some(AudioBefehl::DeckStop(d)),
            Self::DeckStopBei(d, frame) => Some(AudioBefehl::DeckStopBei(d, frame)),
            Self::PlanSperre(a) => seqadresse(a).map(|a| AudioBefehl::Seq(a, SeqBefehl::Stop)),
            Self::SeqStop(a) => Some(AudioBefehl::Seq(a, SeqBefehl::Stop)),
            Self::AlleNotenAus(a) => Some(AudioBefehl::Seq(a, SeqBefehl::AlleNotenAus)),
            Self::SchnittPause => Some(AudioBefehl::SchnittPlay(false)),
            Self::DateivorschauStop => Some(AudioBefehl::DateivorschauStop),
        }
    }
}

#[derive(Debug, Clone, Copy)]
pub(super) enum Prioritaetsart {
    Halt(Halt),
}
#[derive(Debug, Clone, Copy)]
pub(super) struct Prioritaet {
    pub nummer: u64,
    pub gesendet_ns: u64,
    pub art: Prioritaetsart,
    /// Stop/Pause und angewendete Decktransportnummer sind ein Ringelement.
    pub deckmarke: Option<(DeckId, u64)>,
}

pub(super) struct TransportEmpfaenger {
    pub ordnung: Consumer<Befehlsordnung>,
    pub prioritaet: Consumer<Prioritaet>,
    pub regler: Arc<ReglerMessung>,
}

pub(super) fn seqadresse(a: u8) -> Option<Seqadresse> {
    if a == u8::MAX {
        Some(Seqadresse::Global)
    } else {
        DeckId::neu(a).map(Seqadresse::Deck)
    }
}
pub(super) fn ereignisadresse(a: Seqadresse) -> u8 {
    match a {
        Seqadresse::Global => u8::MAX,
        Seqadresse::Deck(d) => d.index() as u8,
    }
}

/// Nur diese besitzfreien Varianten duerfen nach einem neueren Halt entfallen.
/// Box-/Arc-Ladevorgaenge werden niemals hier klassifiziert oder verworfen.
///
/// `SchnittSpringen` gehoert nicht dazu: Ein Sprung ist eine Stelle mit Epoche, kein Lauf.
pub(super) fn ziel(b: &AudioBefehl) -> Option<TransportZiel> {
    match b {
        AudioBefehl::DeckPlay(d)
        | AudioBefehl::DeckPause(d)
        | AudioBefehl::DeckStop(d)
        | AudioBefehl::DeckStopBei(d, _)
        | AudioBefehl::DeckSuche(d, _)
        | AudioBefehl::DeckSpringeRelativ(d, _)
        | AudioBefehl::DeckTransportMarke(d, _) => Some(TransportZiel::Deck(*d)),
        AudioBefehl::Seq(a, SeqBefehl::Start | SeqBefehl::Stop) => Some(TransportZiel::Seq(*a)),
        AudioBefehl::Seq(
            a,
            SeqBefehl::AlleNotenAus
            | SeqBefehl::NoteAn(..)
            | SeqBefehl::NoteAus(..)
            // Ein Griff ist eine Taste der Hand: `AlleNotenAus` kommt über die Prioritätsspur und überholt, was noch
            // im Ring wartet.
            | SeqBefehl::GeraetParamMaske {
                griff: Some(true), ..
            }
            | SeqBefehl::StimmeGainMaske {
                griff: Some(true), ..
            },
        ) => Some(TransportZiel::Tasten(*a)),
        AudioBefehl::DateivorschauStop => Some(TransportZiel::Dateivorschau),
        AudioBefehl::SchnittPlay(_) => Some(TransportZiel::Schnitt),
        _ => None,
    }
}

/// Nur besitzfreie Schnittzustandsbefehle tragen den kausalen Paketbeleg.
pub(super) fn ist_schnittbefehl(b: &AudioBefehl) -> bool {
    matches!(
        b,
        AudioBefehl::SchnittPlay(_)
            | AudioBefehl::SchnittMasterDb(_)
            | AudioBefehl::SchnittFrames(_)
            | AudioBefehl::SchnittSpringen(..)
            | AudioBefehl::SchnittEpoche(..)
            | AudioBefehl::SchnittLoop(..)
            | AudioBefehl::SchnittLoopAus
    )
}
