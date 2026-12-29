//! Vom Sequenzer der Engine brauchen die Geräte zwei Namen und das kleine Studio die Fahrtenbank; gespielt wird hier von
//! [`crate::studio`].
#[path = "../../../../../engine/src/audio/sequenzer/fahrten.rs"]
pub mod fahrten;
#[path = "../../../../../engine/src/audio/sequenzer/geraete/mod.rs"]
pub mod geraete;

pub const MAX_STIMMEN: usize = 64;

/// Welche Stimme eines Rasters gemeint ist. Im Browser zählt nur die Spur.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stimme {
    Kick,
    Frei(u8),
}

/// Der Platz einer klingenden Stimme; die Engine prüft seine Größe beim Bau.
pub struct Klangzustand(pub geraete::GeraeteZustand);
