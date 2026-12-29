//! Der eigene Ausgang: ein Faden, ein geteilter Tonstrom von Windows und ein Vorrat, der mit der Not wächst.
//!
//! Ein großer, stets voller Puffer heißt: immer viel Verzögerung; ein kleiner: ein Loch, sobald Windows den Faden länger
//! anhält. Hier ist der Puffer groß, und wie voll er ist, entscheidet [`vorrat::Vorrat`] jeden Augenblick neu.
//!
//! Der Ablauf. [`oeffne`] startet den Faden, und der richtet alles selbst ein: COM, Gerät, Strom, Stille, Start.

// Anderswo spielt die Tonkiste, und von hier bleibt nur die Naht.
#![cfg_attr(not(windows), allow(dead_code))]

#[cfg(windows)]
mod strom;
pub(crate) mod vorrat;

use std::time::Duration;

pub(crate) use strom::{Ausgang, Offen, oeffne};
/// Was jeder Faden braucht, der selbst mit dem Tondienst spricht (auch `rechnerton`).
#[cfg(windows)]
pub(super) use strom::{Com, Ereignis, nimm_vorrang};
use vorrat::Lage;

#[derive(Debug, Clone, Copy)]
pub(crate) struct Befund {
    pub lage: Lage,
    pub vorrat_ns: u64,
    pub still_ns: u64,
}

/// Wer den Ton rechnet. Alle Methoden laufen im Tonfaden.
pub(crate) trait Tonquelle: Send {
    /// Rechnet den nächsten Block. Sein erster Frame ist nach `latenz` zu hören.
    fn rechne(&mut self, block: &mut [f32], latenz: Duration);
    /// Ob alles da ist, was der nächste Block braucht. Solange der Vorrat reicht, wartet der Faden lieber, als einen Block zu
    /// rechnen, dessen Noten noch nicht geplant sind.
    fn bereit(&mut self) -> bool;
    /// Der Verbrauch in Perioden, mit dem gerechnet werden soll, bevor er eintritt, und ob der Vorrat klein bleiben muss.
    fn umstand(&self) -> (u32, bool);
    /// Nach jedem Blick ins Gerät: bei jedem Aufwachen und nach jedem Block, bevor er geschrieben wird.
    fn gesehen(&mut self, befund: Befund);
    /// Wie lange der letzte Block brauchte und wie viel davon der Faden wirklich
    /// rechnete.
    fn block_fertig(&mut self, dauer_ns: u64, gerechnet_ns: u64);
    /// Der Strom ist zu Ende, `code` nennt den Grund von Windows. Danach kommt nichts mehr.
    fn abgerissen(&mut self, code: i32);
}

#[derive(Debug, Clone)]
pub(crate) struct Auftrag {
    /// Die Kennung des Endpunkts, wie Windows sie nennt.
    pub endpunkt: String,
    pub abtastrate: u32,
    pub kanaele: u16,
    /// Ob der Faden Vorrang bekommt.
    pub vorrang: bool,
}

#[derive(Debug, Clone, Copy)]
pub(crate) struct Eckdaten {
    pub periode_frames: u32,
    pub puffer_frames: u32,
    /// Windows hat den Vorrang verweigert. Der Strom läuft trotzdem.
    pub ohne_vorrang: bool,
}

/// Anderswo gibt es diesen Weg nicht, dort spielt die Tonkiste.
#[cfg(not(windows))]
mod strom {
    use super::{Auftrag, Eckdaten, Tonquelle};

    pub(crate) enum Ausgang {}
    pub(crate) struct Offen {
        nie: Ausgang,
        pub eck: Eckdaten,
    }
    impl Offen {
        pub(crate) fn uebergib(
            self,
            _quelle: Box<dyn Tonquelle>,
        ) -> Result<Ausgang, Box<dyn Tonquelle>> {
            match self.nie {}
        }
    }
    pub(crate) fn oeffne(_auftrag: Auftrag) -> Result<Offen, String> {
        Err("Den eigenen Ausgang gibt es nur unter Windows".into())
    }
}
