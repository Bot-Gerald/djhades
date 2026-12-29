//! Derselbe Baum wie `engine/src/audio`, nur mit den Teilen, die klingen.
pub mod abgriff;
pub mod dsp;
pub mod effektfolge;
pub mod klangbank;
#[path = "../../../../engine/src/audio/oversampling.rs"]
pub mod oversampling;
pub mod sequenzer;

/// Unter diesem Namen kennt die Engine die Geräte auch.
pub use sequenzer::geraete;
