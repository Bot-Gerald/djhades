//! Die Deck-Logik — virtuelle Plattenspieler.
//!
//! Läuft im Audio-Callback.
//!
//! Von aussen wird nur über diesen Index importiert.

mod player;

pub use player::{Deck, pitch_grenze};
pub(crate) use player::{DeckQuelle, DeckStreamQuelle};
#[cfg(test)]
pub(crate) use player::{anlauf_aus_der_ruhe_wie_vorher, naht_ohne_reparatur};

use serde::{Deserialize, Serialize};

/// Diese Zahl steht zur Übersetzungszeit fest: Der Audio-Callback darf nicht
/// allozieren. Platz für alle Kanäle wird beim Start reserviert — ob er gebraucht
/// wird, entscheidet [`VORGABE_KANAELE`] und die Laufzeitwahl in den Einstellungen.
///
/// Sechzehn: Die Zahl der Kanäle soll wählbar sein, und ein Studio-Pult hat so
/// viele; darüber hinaus wäre die Oberfläche das Problem, nicht die Engine.
pub const MAX_KANAELE: usize = 16;

/// Zwei.
pub const VORGABE_KANAELE: usize = 2;

/// Die Vorgabe muss in die Obergrenze passen — geprüft beim Übersetzen.
///
/// Ein Test dafür wäre zu spät und obendrein sinnlos: Clippy weist eine
/// Zusicherung über zwei Konstanten zu Recht ab (`this assertion has a
/// constant value`). Hier bricht stattdessen der Build, und zwar bevor
/// irgendetwas läuft.
const _: () = assert!(
    VORGABE_KANAELE >= 1 && VORGABE_KANAELE <= MAX_KANAELE,
    "VORGABE_KANAELE muss zwischen 1 und MAX_KANAELE liegen"
);

/// Die Kürzel, wie sie auf der Leitung und in URLs stehen.
///
/// Der Buchstabe ist der Index: `a` = 0, `b` = 1, … `p` = 15.
const KUERZEL: [&str; MAX_KANAELE] = [
    "a", "b", "c", "d", "e", "f", "g", "h", "i", "j", "k", "l", "m", "n", "o", "p",
];

/// Welcher Kanal gemeint ist.
///
/// Ein Neutyp über den Index, kein Aufzählungstyp.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(into = "String", try_from = "String")]
pub struct DeckId(u8);

impl DeckId {
    /// Kanal 0 — das erste Deck.
    pub const A: DeckId = DeckId(0);
    /// Kanal 1 — das zweite Deck.
    pub const B: DeckId = DeckId(1);

    /// Baut eine Kennung aus ihrem Index. `None`, wenn es den Kanal nicht gibt.
    #[inline]
    pub fn neu(index: u8) -> Option<Self> {
        (usize::from(index) < MAX_KANAELE).then_some(DeckId(index))
    }

    /// Index in Feldern der Länge [`MAX_KANAELE`].
    #[inline]
    pub fn index(self) -> usize {
        usize::from(self.0)
    }

    #[inline]
    pub fn nummer(self) -> u8 {
        self.0 + 1
    }

    /// Alle adressierbaren Kanäle, zum Durchlaufen.
    ///
    /// Achtung: alle, nicht nur die aktiven. Wer nur die aktiven will,
    /// nimmt `alle().into_iter().take(aktive)`.
    pub fn alle() -> [DeckId; MAX_KANAELE] {
        std::array::from_fn(|i| DeckId(i as u8))
    }

    /// Das Kürzel, wie es auf der Leitung und in URLs steht.
    ///
    /// Muss zur serde-Darstellung passen — der Test `kurz_stimmt_mit_serde_ueberein`
    /// hält beide zusammen.
    #[inline]
    pub fn kurz(self) -> &'static str {
        KUERZEL[self.index()]
    }

    /// Liest ein Kürzel zurück. Alles Unbekannte ergibt `None`.
    pub fn von_kurz(s: &str) -> Option<Self> {
        KUERZEL
            .iter()
            .position(|k| *k == s)
            .map(|i| DeckId(i as u8))
    }
}

impl From<DeckId> for String {
    fn from(d: DeckId) -> String {
        d.kurz().to_owned()
    }
}

impl TryFrom<String> for DeckId {
    type Error = String;

    fn try_from(s: String) -> Result<Self, Self::Error> {
        DeckId::von_kurz(&s).ok_or_else(|| {
            format!(
                "unbekannter Kanal {s:?} — erlaubt sind \"a\" bis \"{}\"",
                KUERZEL[MAX_KANAELE - 1]
            )
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn index_passt_zur_anzahl() {
        for (i, d) in DeckId::alle().into_iter().enumerate() {
            assert_eq!(d.index(), i);
            assert!(d.index() < MAX_KANAELE);
        }
    }

    #[test]
    fn a_und_b_sind_die_ersten_beiden() {
        // Diese beiden Konstanten stehen an vielen Stellen im Code. Wenn sie ihre
        // Bedeutung aendern, aendert sich alles - lautlos.
        assert_eq!(DeckId::A.index(), 0);
        assert_eq!(DeckId::B.index(), 1);
        assert_eq!(DeckId::A.kurz(), "a");
        assert_eq!(DeckId::B.kurz(), "b");
    }

    #[test]
    fn kurz_stimmt_mit_serde_ueberein() {
        // Wenn serde und kurz() auseinanderlaufen, zeigt die Oberfläche die
        // Wellenform des falschen Decks an — und niemand käme darauf, warum.
        for d in DeckId::alle() {
            let json = serde_json::to_string(&d).unwrap();
            assert_eq!(json, format!("\"{}\"", d.kurz()));
            assert_eq!(DeckId::von_kurz(d.kurz()), Some(d));
        }
        assert_eq!(DeckId::von_kurz("q"), None, "einer ueber dem letzten");
        assert_eq!(
            DeckId::von_kurz("A"),
            None,
            "Grossbuchstabe ist nicht dasselbe"
        );
        assert_eq!(DeckId::von_kurz(""), None);
    }

    #[test]
    fn deck_ist_auf_der_leitung_kleingeschrieben() {
        assert_eq!(serde_json::to_string(&DeckId::A).unwrap(), r#""a""#);
        assert_eq!(serde_json::to_string(&DeckId::B).unwrap(), r#""b""#);
        let d: DeckId = serde_json::from_str(r#""b""#).unwrap();
        assert_eq!(d, DeckId::B);
    }

    #[test]
    fn das_alte_protokoll_bleibt_gueltig() {
        // Die Kürzel `a` und `b` gelten auch allein.
        for (roh, erwartet) in [(r#""a""#, DeckId::A), (r#""b""#, DeckId::B)] {
            let d: DeckId = serde_json::from_str(roh).unwrap();
            assert_eq!(d, erwartet);
        }
    }

    #[test]
    fn neue_kanaele_sind_adressierbar() {
        let p: DeckId = serde_json::from_str(r#""p""#).unwrap();
        assert_eq!(p.index(), MAX_KANAELE - 1);
        assert_eq!(p.nummer(), 16);
    }

    #[test]
    fn ein_kanal_ausserhalb_der_grenze_gibt_es_nicht() {
        // Das Feld ist privat, und beide Wege hierher pruefen. Damit ist jeder
        // Feldzugriff ueber index() im Callback sicher.
        assert_eq!(DeckId::neu(MAX_KANAELE as u8), None);
        assert_eq!(DeckId::neu(255), None);
        assert!(DeckId::neu(MAX_KANAELE as u8 - 1).is_some());
        assert!(serde_json::from_str::<DeckId>(r#""z""#).is_err());
    }

    #[test]
    fn die_vorgabe_ist_das_pult_von_frueher() {
        assert_eq!(
            VORGABE_KANAELE, 2,
            "wer nichts einstellt, bekommt zwei Decks"
        );
    }
}
