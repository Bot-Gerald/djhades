//! Die Messbilder der Oberfläche, gerechnet wie in der Engine (`engine/src/audio/abgriff/bild.rs`): Pegel, Spektrum,
//! Schwingung, Stereobild, Hülle, Innenwerte. Im Browser läuft das in einem eigenen Web Worker, nie neben dem Ton.
#[path = "../../../../../engine/src/audio/abgriff/bild.rs"]
mod bild;
pub mod uhrwerk;

pub use bild::{
    Augenblick, BILD_BYTES, Bytefolge, Feinspur, MERKER_GEWUENSCHT, Nachlauf, Rechner, Verlauf,
    nummeriere, stilles_bild, trage_ein,
};

use super::effektfolge::Kette;
use super::geraete::Innen;

#[derive(Debug, Clone, Copy)]
pub struct Rechenwerte {
    pub innen: Innen,
    pub kette: Kette,
}

impl Rechenwerte {
    pub const NICHTS: Self = Self {
        innen: Innen::NICHTS,
        kette: Kette::KEINE,
    };
}
