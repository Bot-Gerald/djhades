//! Eine Zählung – die der Oberfläche.
//!
//! Wer mit dem Agenten spricht, sagt „Hotcue 3“ und „Muster 2“ – so, wie er es am
//! Pult sieht.
//!
//! Zur Engine geht ihr Index. Die Umrechnung steht hier, an einer Stelle je
//! Größe – wer anderswo `+ 1` oder `- 1` an einen Platz schreibt, hat sie
//! verfehlt. Die `0` ist kein gültiger Platz mehr.

use serde_json::{Value, json};

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Zaehlung {
    pub wort: &'static str,
    pub anzahl: usize,
}

/// Die acht Hotcues eines Decks (`ANZAHL_HOTCUES` der Engine).
pub const HOTCUE: Zaehlung = Zaehlung {
    wort: "Hotcue",
    anzahl: 8,
};
/// Die acht Muster-Plätze des Sequenzers (`SLOTS`).
pub const PLATZ: Zaehlung = Zaehlung {
    wort: "Muster-Platz",
    anzahl: 8,
};
/// Die sechzehn Schritte eines Takts (`SCHRITTE`).
pub const SCHRITT: Zaehlung = Zaehlung {
    wort: "Schritt",
    anzahl: 16,
};
/// Die höchstens sechzehn Glieder der Kette (`KETTE_MAX`).
pub const GLIED: Zaehlung = Zaehlung {
    wort: "Kettenglied",
    anzahl: 16,
};

/// Die Stimmen, die der Sequenzer gerade führt (die Oberfläche sagt „Spur 1“
/// bis „Spur n“). Die ersten vier haben im Adapter Namen; die Nummer gilt für
/// alle.
pub const fn stimme(anzahl: usize) -> Zaehlung {
    Zaehlung {
        wort: "Stimme",
        anzahl,
    }
}

impl Zaehlung {
    pub const fn nummer(self, index: usize) -> usize {
        index + 1
    }

    /// `None`, wenn es die Nummer nicht gibt — die `0` gehört dazu.
    pub fn index(self, nummer: u64) -> Option<usize> {
        usize::try_from(nummer)
            .ok()
            .filter(|n| (1..=self.anzahl).contains(n))
            .map(|n| n - 1)
    }

    pub fn bereich(self) -> String {
        format!("1 bis {}", self.anzahl)
    }

    /// Liest eine Nummer aus einem JSON-Wert.
    pub fn index_aus(self, wert: &Value, feld: &str) -> Result<usize, String> {
        wert.as_u64().and_then(|n| self.index(n)).ok_or_else(|| {
            format!(
                "{feld}: {wert} ist kein {} (erlaubt sind {}, gezählt wie am Pult).",
                self.wort,
                self.bereich()
            )
        })
    }

    /// Dasselbe aus einem Schlüssel wie `"3"` (die Objekte `{"3": 80}` je Schritt).
    pub fn index_aus_text(self, text: &str, feld: &str) -> Result<usize, String> {
        text.trim()
            .parse::<u64>()
            .ok()
            .and_then(|n| self.index(n))
            .ok_or_else(|| {
                format!(
                    "{feld}: {text:?} ist kein {} (erlaubt sind {}, gezählt wie am Pult).",
                    self.wort,
                    self.bereich()
                )
            })
    }

    /// Ein Index aus dem Statusbericht als Nummer für das Bild; `null` bleibt `null`.
    pub fn nummer_wert(self, index: Option<u64>) -> Value {
        index
            .and_then(|i| usize::try_from(i).ok())
            .map_or(Value::Null, |i| json!(self.nummer(i)))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Je Größe beide Enden — der erste und der letzte Platz — und die Kontrolle.
    #[test]
    fn mcp_zaehlung_beide_enden_je_groesse_und_eins_daneben_wird_abgelehnt() {
        for (groesse, letzter) in [
            (HOTCUE, 8u64),
            (PLATZ, 8),
            (SCHRITT, 16),
            (GLIED, 16),
            (stimme(4), 4),
            (stimme(16), 16),
        ] {
            let wort = groesse.wort;
            // Der erste: Nummer 1 ist Index 0 — und zurück.
            assert_eq!(groesse.index(1), Some(0), "{wort}");
            assert_eq!(groesse.nummer(0), 1, "{wort}");
            // Der letzte: Nummer n ist Index n − 1 — und zurück.
            let n = usize::try_from(letzter).expect("klein");
            assert_eq!(groesse.index(letzter), Some(n - 1), "{wort}");
            assert_eq!(groesse.nummer(n - 1), n, "{wort}");
            assert_eq!(groesse.index_aus(&json!(1), "feld"), Ok(0), "{wort}");
            assert_eq!(
                groesse.index_aus(&json!(letzter), "feld"),
                Ok(n - 1),
                "{wort}"
            );
            assert_eq!(
                groesse.index_aus_text(&letzter.to_string(), "feld"),
                Ok(n - 1),
                "{wort}"
            );
            // Kontrolle: eins daneben, unten wie oben. Die 0 ist kein Platz.
            for daneben in [
                json!(0),
                json!(letzter + 1),
                json!(-1),
                json!(1.5),
                json!("1"),
            ] {
                assert_eq!(
                    daneben.as_u64().and_then(|x| groesse.index(x)),
                    None,
                    "{wort} {daneben}"
                );
                let satz = groesse
                    .index_aus(&daneben, "feld")
                    .expect_err("eins daneben gibt es nicht");
                assert!(
                    satz.contains(&format!("1 bis {letzter}")) && satz.contains(wort),
                    "der Satz nennt den Bereich des Menschen: {satz}"
                );
            }
            for daneben in ["0", &(letzter + 1).to_string(), "drei", ""] {
                let satz = groesse
                    .index_aus_text(daneben, "feld")
                    .expect_err("eins daneben gibt es nicht");
                assert!(satz.contains(&format!("1 bis {letzter}")), "{satz}");
            }
        }
    }

    #[test]
    fn mcp_zaehlung_das_bild_nennt_die_nummer_des_pults_und_null_bleibt_null() {
        assert_eq!(PLATZ.nummer_wert(Some(0)), json!(1));
        assert_eq!(PLATZ.nummer_wert(Some(7)), json!(8));
        assert_eq!(PLATZ.nummer_wert(None), Value::Null);
        // Kontrolle: Die Nummer ist nie der Index selbst.
        for index in 0..16usize {
            assert_ne!(SCHRITT.nummer(index), index);
        }
    }
}
