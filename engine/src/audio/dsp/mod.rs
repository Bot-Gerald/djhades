//! Reine Signalmathematik. Kein I/O, keine Allokation, keine Zustände ausserhalb der Structs.
//!
//! Alles hier läuft im Audio-Callback. Ausnahme, benannt und an ihrer Stelle gekennzeichnet: Im
//! Lesekopf (`lesekopf`) gehören der Bau (`Lesekopf::neu`, `Lesekopf::mit_kern`, `kern_bereitstellen`)
//! und die Leihe für Spieler und Export (`mit_render_lesekopf`, eine `RefCell` je Thread) dem Steuer-,
//! Renderer- und Exportthread; was der Callback aufruft (`lies`, `lies_fest`), allokiert nie und baut
//! nie — auch nicht den Kern.
//!
//! Von aussen wird nur über diesen Index importiert.

mod allpasspaar;
mod bandecho;
mod bank;
// Chorus, Ensemble, Phaser, Flanger, Schweben als ein Insert.
mod bewegung;
// Der Mix des Sequenzers: Kern, Raum (Clubhall), Delay, Hochpass, Ducker, Summenkette.
mod clubfilter;
mod clubhall;
mod ducker;
mod hochpass;
mod melinoe;
mod mixkern;
mod summenkette;
mod taktdelay;
pub(crate) use bank::{SamplerMonoFenster, SamplerMonoPfad};
pub(crate) use bewegung::Bewegung;
mod echo;
mod eq;
mod frequenzschieber;
mod gain;
// Die gehaltenen Live-Effekte an der Summe des Sequenzers und des Pults.
mod griffe;
mod hall;
mod insert_fx;
mod koernerwolke;
// „Satt“: der Bass beim leisen Hören.
mod leisehoeren;
// Klangkörper und Dichte, beide hinter der Schnittstelle der Spureffekte.
mod dichte;
mod klangkoerper;
// Die Leiter von Charon.
mod leiter;
mod leitung;
mod oszillator;
mod pegel;
// Vokale im Takt auf jeder Spur.
mod sprechen;
// Clubfilter und Bandecho hinter einer Schnittstelle.
mod spureffekt;
mod stereo;
mod svf;
mod sweep;
mod takttor;
mod verstaerker;
mod verzerrerkette;
// Der wahlfreie Leser über dem Wandlerkern — Deck, Schnittspieler und Export holen ihr Fenster daraus.
// Der Sequenzer-Clip (`audio/sequenzer/clip.rs`) ist kein Nutzer.
mod lesekopf;
// Der Wandlerkern und sein Strom. Verdrahtet sind der Lesekopf (Deck, Spieler, Export) und der Strom
// (`schnitt::wandle_rate`); die 20-kHz-Regel (`schwelle`) ist im Deck angeschlossen
// (`Deck::berechne_skala`).
#[allow(
    dead_code,
    reason = "Wandler::variabel ist im Betrieb unbenutzt — die Vergleichsrechnung des Lesekopfs"
)]
mod wandler;
mod weichen;
mod wsola;
mod xfade;

#[cfg(test)]
pub(crate) use bank::bank_tabelle_ausschalten;
#[allow(
    unused_imports,
    reason = "Nicht jeder Name der Bank hat einen Nutzer ausserhalb von Tests und Modul"
)]
pub use bank::{
    BANK_SKALA_MIN, Bank, BankTabelle, TOLERANZ_RATE, TOLERANZ_VARISPEED, bank_tabelle,
    bank_tabelle_falls_gebaut,
};
pub(crate) use clubfilter::{CLUBFILTER_REGLER, Clubfilter};
pub(crate) use clubhall::{Clubhall, HALL_REGLER};
pub(crate) use ducker::{DUCK_LAENGE, DUCK_REGLER, DUCK_TIEFE, DuckZiel, Duckkurve};
pub use echo::{
    Echo, MAX_SEKUNDEN as ECHO_MAX_SEKUNDEN, rueckkopplung_aus_nachhall, sekunden_aus_beats,
};
pub use eq::{
    Band, Bandfaktoren, Isolator, MAX_BOOST_DB, MIN_EQ_DB, TRENNUNG_1_HZ, TRENNUNG_2_HZ,
    knopf_zu_gain,
};
pub use gain::{Glaetter, db_zu_linear};
pub use griffe::{DropStand, GRIFFE, Griff, GriffDruck, GriffOrt, GriffStart, Griffe, TORMUSTER};
pub use hall::Hall;
pub(crate) use hochpass::{HP_REGLER, Hochpass};
pub(crate) use insert_fx::{InsertCompressor, InsertFilter, InsertSaturation};
pub use leisehoeren::Satt;
pub(crate) use leiter::{
    Leiter, LeiterKern, ausgleich_diode, einpol_koeffizient, rueckweg_koeffizient,
};
#[allow(
    unused_imports,
    reason = "Nicht jeder Name der Schnittstelle des Lesekopfs hat einen Nutzer ausserhalb von Tests und Modul"
)]
pub use lesekopf::{Lesekopf, SKALA_MIN_RENDER, mit_render_lesekopf, reichweite_fest, skala_fest};
#[cfg(test)]
pub(crate) use lesekopf::{bank_rufe, bank_rufe_nullen, kern_rufe, kern_rufe_nullen};
pub(crate) use melinoe::{MELINOE_REGLER, Melinoe};
pub(crate) use mixkern::Regler;
pub use oszillator::Sinus;
pub use pegel::Pegelmesser;
pub(crate) use spureffekt::{Spureffekt, baue_spureffekt};
pub use stereo::{MonoVorschau, StereoMessung, StereoStand};
pub(crate) use summenkette::{SUMME_DICHT, SUMME_HART, SUMME_REGLER, SUMME_SAUBER, Summenkette};
pub use svf::{Svf, SvfKoeffizienten};
pub use sweep::{Filterart, Modus, Q_MAX, Q_MIN, Q_NEUTRAL, Sweep, abbildung_fuer};
/// Nur im Test: der Suchweg des Dehners für die Messung bei sechzehn Decks.
pub(crate) use taktdelay::{DELAY_REGLER, Taktdelay};
pub(crate) use takttor::{
    Takttor, schritt_aus_kode as tor_schritt_aus_kode, schritt_kode as tor_schritt_kode,
};
// Die Verzerrerkette: der Kanal baut sie nach den Schlüsseln des Projekts.
pub(crate) use verzerrerkette::{
    DistortionChain, MIX as VERZERRER_MIX, default_values as verzerrer_vorgaben,
    parameter_index as verzerrer_index,
};
#[allow(
    unused_imports,
    reason = "Teile des Wandlers importieren nur das Deck oder die Referenzaufnahme"
)]
pub use wandler::{
    HOERBAND_HZ, Kern, SKALA_MIN, Stufe, Wandler, ausgabelaenge, kern_fuer, schwelle,
};
pub(crate) use weichen::{WEICH_REGLER, Weichen};
#[cfg(test)]
pub(crate) use wsola::{SUCHWEG, Suchweg};
pub use wsola::{Wsola, bedarf_je_block_max};
pub use xfade::{BILD_PUNKTE, CUT_IN_MAX, Form, Kurve, bild, gains_form, klemme, soft_clip};
