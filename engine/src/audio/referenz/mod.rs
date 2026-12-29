//! Die Referenzaufnahme am Produktionsweg — nur Tests.
//!
//! Was hier läuft, ist der echte [`AudioCallback`](super::callback::AudioCallback):
//! derselbe Befehlsring, derselbe Mixer, dieselbe Masterkette, derselbe Aufnahme-Abgriff
//! wie im Betrieb — nur ohne Soundkarte. Eine parallel nachgebaute Signalrechnung gibt
//! es nicht; was als Erwartung dient, ist entweder eine einfache Rechnung auf den
//! Fixtures (die Summe, die verzögerte Quelle) oder ein anderer Lauf desselben
//! Produktionswegs (einmal live in Blöcken, einmal in einem Block; ein Kanal allein
//! gegen alle zusammen).
//!
//! ```text
//!   Fixtures ──► Sitzung (AudioCallback, Befehlsring, Aufnahme-Ring, Schnitt-Ringe)
//!   (Seed)         │  Ereignisplan: Befehle an absoluten Frames, Blockplan dazu
//!                  ▼
//!              Rekorder im Mixer (cfg(test)) ── vor_kanalfx · nach_fader · schnitt_ausgang
//!                  │                            vor_master · nach_summenregler · nach_master
//!                  ▼
//!              Aufnahme  ── geraetepuffer · dateipuffer
//!                  │
//!                  ▼
//!              Messrunner ──► Ergebnis (Pipeline-ID, Vertrag v1, JSON)
//! ```
//!
//! Wie ein roter Test zu lesen ist: Jeder Fall trägt seine Pipeline-ID im Namen und im Ergebnis. Schlägt er fehl, steht das Ergebnis als
//! JSON in der Meldung — mit Quellhashes, Seed, Blockplan, Ereignisfolge und jedem Messwert samt Grenze.

pub(super) mod abgriff;
mod automation;
mod automation_live;
mod block;
mod clip;
mod ergebnis;
mod export;
mod fixtures;
mod fx;
mod gemeinsam;
mod hoermappe;
mod klangauftrag;
mod messung;
mod naht;
mod phase;
mod phase_kopien;
mod pitch;
mod pultrundlauf;
mod rate;
mod restore;
mod solo;
pub(crate) use pultrundlauf::pult_referenz_pcm;
mod sitzung;
mod summe;
mod uebergang;
mod vertrag;

mod tests;
