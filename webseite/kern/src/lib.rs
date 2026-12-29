//! Der Rechenkern der Hades-Geräte im Browser.
//!
//! Die Klangmodelle, die Effekte und die Summenkette sind derselbe Quelltext wie im Programm; dieser Baum bindet die
//! Dateien unter `engine/src` ein und ersetzt nur, was ein Browser nicht hat: Dateien, Fäden, das Projekt. Die Namen der
//! Module sind die der Engine, damit jedes `crate::audio::…` darin stimmt.
//!
//! Neu ist hier nur zweierlei: ein kleiner Sequenzer ([`studio`]: Lauf, Stimmen und Mischung, [`spur`]: der Kanal einer Spur,
//! [`bahnen`]: die Fahrten eines Stücks) und [`tor`], die Ausfuhren für den AudioWorklet.
#![allow(
    dead_code,
    unused_imports,
    reason = "Vom Quelltext der Engine braucht der Browser nur einen Teil"
)]
#![allow(
    unused_variables,
    reason = "Die Makros von tracing tun hier nichts, ihre Werte fragt niemand"
)]
#![allow(
    clippy::all,
    reason = "Der eingebundene Quelltext wird in der Engine geprüft"
)]

mod analyze;
mod audio;
mod bahnen;
mod decode;
mod messwerk;
mod projekt;
mod spur;
mod studio;
mod tor;
