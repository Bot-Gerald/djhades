//! Prüfschalter der Umgebung — sie wirken nur im stummen Prüfbetrieb.
//!
//! Einige Umgebungsvariablen stellen die Engine für eine Kontrolle um, darunter `HADES_PRUEF_VORAB` (wie die Pumpe den Folgeblock
//! eines Starts anmeldet), `HADES_PRUEF_DECODE_VERZOEGERUNG_MS` (eine künstliche Dekodierzeit je Block) und `HADES_PRUEF_BREMSE`
//! (ein Callback, der absichtlich zu lange rechnet). Ein Schalter,
//!
//! der nicht wirkt, sagt es: `audio::starte` schreibt je gesetztem Schalter eine Zeile ins Laufprotokoll — „wirkt“ oder „wirkt
//! nicht“ ([`Schalter`]). Die Zeilen im Protokoll schreibt der Aufrufer.
#![allow(dead_code)]

use std::env;

/// Die Prüfschalter der Umgebung, die die Engine liest. Die letzten drei gehören zum Tonausgang: `_STILLSTAND` hält seinen
/// Faden an, `_AUSGANG=kiste` nimmt den Weg über die Tonkiste, `_VORRANG=1` gibt einer stummen Engine den Vorrang, den sie
/// sonst nicht nimmt.
pub(crate) const NAMEN: [&str; 7] = [
    "HADES_PRUEF_VORAB",
    "HADES_PRUEF_DECODE_VERZOEGERUNG_MS",
    "HADES_PRUEF_BREMSE",
    "HADES_PRUEF_SPRUNG_ALT",
    "HADES_PRUEF_STILLSTAND",
    "HADES_PRUEF_AUSGANG",
    "HADES_PRUEF_VORRANG",
];

/// Ob diese Engine stumm läuft: `HADES_STUMM=1` — genau ein Wert, wie in `main.rs`.
fn stumm() -> bool {
    env::var("HADES_STUMM").as_deref() == Ok("1")
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Schalter {
    /// Die Variable ist nicht gesetzt: der Normalbetrieb.
    Ungesetzt,
    /// Gesetzt, und die Engine ist stumm: Der Wert gilt.
    Wirkt(String),
    /// Gesetzt, aber die Engine ist nicht stumm: Der Wert gilt nicht, es bleibt der Normalbetrieb.
    Wirkungslos(String),
}

/// Die Entscheidung, rein: gesetzt und stumm wirkt, gesetzt und nicht stumm nicht, ungesetzt ist der Normalbetrieb.
pub(crate) fn bewerte(wert: Option<String>, stumm: bool) -> Schalter {
    #[cfg(test)]
    let stumm = stumm || super::mutanten::aktiv("pruefschalter_immer");
    match wert {
        None => Schalter::Ungesetzt,
        Some(wert) if stumm => Schalter::Wirkt(wert),
        Some(wert) => Schalter::Wirkungslos(wert),
    }
}

/// Liest den Schalter `name` aus der Umgebung dieses Prozesses.
pub(crate) fn lies(name: &str) -> Schalter {
    bewerte(env::var(name).ok(), stumm())
}

/// Der Wert eines wirkenden Schalters; `None`, wenn er nicht gesetzt ist oder die Engine nicht stumm läuft.
pub(crate) fn wert(name: &str) -> Option<String> {
    wirkender(lies(name))
}

/// Der Wert, wenn der Schalter wirkt.
fn wirkender(schalter: Schalter) -> Option<String> {
    match schalter {
        Schalter::Wirkt(wert) => Some(wert),
        Schalter::Ungesetzt | Schalter::Wirkungslos(_) => None,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ein_pruefschalter_wirkt_nur_in_einer_stummen_engine() {
        let aus = || Some("aus".to_string());
        assert_eq!(bewerte(aus(), true), Schalter::Wirkt("aus".to_string()));
        assert_eq!(
            bewerte(aus(), false),
            Schalter::Wirkungslos("aus".to_string()),
            "gesetzt, aber nicht stumm: Der Schalter gilt nicht"
        );
        assert_eq!(bewerte(None, true), Schalter::Ungesetzt);
        assert_eq!(bewerte(None, false), Schalter::Ungesetzt);
    }

    /// Der Kontrollfall steht daneben — ohne ihn bewiese „kein Wert“ nur, dass die Funktion nie einen liefert.
    #[test]
    fn nur_ein_wirkender_schalter_liefert_seinen_wert() {
        assert_eq!(
            wirkender(bewerte(Some("25".to_string()), true)),
            Some("25".to_string()),
            "stumm: der Wert kommt an"
        );
        assert_eq!(
            wirkender(bewerte(Some("25".to_string()), false)),
            None,
            "nicht stumm: kein Wert"
        );
        assert_eq!(wirkender(bewerte(None, true)), None);
        let mut einmal = NAMEN.to_vec();
        einmal.sort_unstable();
        einmal.dedup();
        assert_eq!(einmal.len(), NAMEN.len());
        assert!(NAMEN.iter().all(|n| n.starts_with("HADES_PRUEF_")));
    }
}
