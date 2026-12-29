//! Aus der Effektküche der Engine: was die Geräte selbst brauchen, und für das kleine Studio Isolator und Verzerrer je Spur, Raum, Echo,
//! Pumpen und Summe.
#[path = "../../../../../engine/src/audio/dsp/allpasspaar.rs"]
mod allpasspaar;
mod bewegung;
#[path = "../../../../../engine/src/audio/dsp/clubfilter.rs"]
mod clubfilter;
#[path = "../../../../../engine/src/audio/dsp/clubhall.rs"]
mod clubhall;
#[path = "../../../../../engine/src/audio/dsp/ducker.rs"]
mod ducker;
#[path = "../../../../../engine/src/audio/dsp/eq.rs"]
mod eq;
#[path = "../../../../../engine/src/audio/dsp/gain.rs"]
mod gain;
#[path = "../../../../../engine/src/audio/dsp/hochpass.rs"]
mod hochpass;
#[path = "../../../../../engine/src/audio/dsp/leiter.rs"]
mod leiter;
#[path = "../../../../../engine/src/audio/dsp/mixkern.rs"]
mod mixkern;
mod spureffekt;
#[path = "../../../../../engine/src/audio/dsp/summenkette.rs"]
mod summenkette;
#[path = "../../../../../engine/src/audio/dsp/svf.rs"]
mod svf;
#[path = "../../../../../engine/src/audio/dsp/taktdelay.rs"]
mod taktdelay;
#[path = "../../../../../engine/src/audio/dsp/verzerrerkette.rs"]
mod verzerrerkette;

pub(crate) use clubfilter::Clubfilter;
pub(crate) use clubhall::{Clubhall, HALL_REGLER};
pub(crate) use ducker::{DUCK_LAENGE, DUCK_REGLER, DUCK_TIEFE, DuckZiel, Duckkurve};
pub use eq::{Bandfaktoren, Isolator};
pub use gain::{Glaetter, db_zu_linear};
pub(crate) use hochpass::{HP_REGLER, Hochpass};
pub(crate) use leiter::{
    Leiter, LeiterKern, ausgleich_diode, einpol_koeffizient, rueckweg_koeffizient,
};
pub(crate) use mixkern::Regler;
pub(crate) use spureffekt::Spureffekt;
pub(crate) use summenkette::{SUMME_DICHT, SUMME_HART, SUMME_REGLER, SUMME_SAUBER, Summenkette};
pub(crate) use taktdelay::{DELAY_REGLER, Taktdelay};
pub(crate) use verzerrerkette::{
    DistortionChain, PARAMETER_COUNT as VERZERRER_REGLER, parameter_index as verzerrer_index,
};
