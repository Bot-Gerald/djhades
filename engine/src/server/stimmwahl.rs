//! Die gewählte Stimme des Sequenzers — eine Wahl je Adresse.
//!
//! Die Wahl liegt in der Engine und nicht in jedem Fenster für sich — auf dem
//! Steuerpfad, als Ansichtszustand: Der Audio-Callback erfährt nichts davon, kein
//! Ringbefehl, keine Zeile unter `audio/`, kein Schloss, das er je sieht.
//!
//! Geführt werden die Wahl je Sequenzeradresse (der globale und einer je Deck) —
//! welche Stimme, die wievielte Wahl an dieser Adresse (`nr`) und wer gewählt hat
//! (`von`) — und was jede Oberfläche davon zeigt.

use std::collections::BTreeMap;
use std::sync::{Mutex, MutexGuard};

use serde::Serialize;

use super::urheber::Urheber;
use crate::deck::MAX_KANAELE;

/// Die Adresse des globalen Sequenzers auf dem Draht — dieselbe Zahl wie in
/// `seqPositionen` und `seqZeitlinie` (`planung::GLOBAL_ADDRESS`). Die Decks
/// sind 0 bis 15.
pub const GLOBAL: u8 = u8::MAX;

/// Ein Fenster ist eine Verbindung, und eine Liste ohne Grenze wäre ein Speicher, den
/// jeder Client füllen kann. Die Meldung einer Verbindung endet mit ihr
/// ([`Stimmwahlbuch::abmelden`]).
pub const MAX_ANZEIGEN: usize = 32;

/// Die Wahl an einer Adresse, wie sie auf dem Draht steht.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Wahl {
    /// 255 der globale Sequenzer, 0 bis 15 der Sequenzer von Deck a bis p.
    pub adresse: u8,
    /// Die Stimme ab 0, in derselben Reihenfolge wie `sequenzer.klaenge`.
    pub stimme: u8,
    pub nr: u32,
    /// Wer gewählt hat: die Sitzungsnummer, `"engine"` oder `"unbekannt"`.
    pub von: Urheber,
}

/// Was eine Oberfläche von der Wahl zeigt, wie sie es selbst gemeldet hat.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Anzeige {
    /// Die Verbindung, die gemeldet hat (`hello.sessionId`).
    pub sitzung: u32,
    /// Welche Adresse ihr Studio zeigt.
    pub adresse: u8,
    /// Welche Stimme sie markiert, ab 0.
    pub stimme: u8,
    /// Die Nummer der Wahl, der ihre Anzeige folgt; 0, wenn sie keiner folgt.
    pub nr: u32,
    /// Eine neuere Wahl wartet, weil ein Entwurf offen ist.
    pub wartet: bool,
}

/// `seqStimmwahl` im Statusbericht.
#[derive(Debug, Clone, Default, PartialEq, Eq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct StimmwahlBericht {
    pub wahlen: Vec<Wahl>,
    pub anzeigen: Vec<Anzeige>,
}

impl StimmwahlBericht {
    /// Nichts gewählt, nichts gemeldet: Dann fehlt das Feld auf der Leitung.
    pub fn ist_leer(&self) -> bool {
        self.wahlen.is_empty() && self.anzeigen.is_empty()
    }
}

/// Der Platz einer Drahtadresse im Buch: die Decks vorn, der globale zuletzt.
fn platz(adresse: u8) -> Option<usize> {
    if adresse == GLOBAL {
        Some(MAX_KANAELE)
    } else if usize::from(adresse) < MAX_KANAELE {
        Some(usize::from(adresse))
    } else {
        None
    }
}

fn adresse_fehlt(adresse: u8) -> String {
    format!(
        "Eine Sequenzeradresse {adresse} gibt es nicht: 255 ist der globale Sequenzer, 0 bis {} \
         die Decks.",
        MAX_KANAELE - 1
    )
}

#[derive(Debug)]
struct Bestand {
    wahlen: [Option<Wahl>; MAX_KANAELE + 1],
    anzeigen: BTreeMap<u32, Anzeige>,
}

/// Das Buch der Stimmwahl. Liegt im `AppState`, also im Steuerpfad; das Schloss
/// sieht kein Audio-Callback.
#[derive(Debug)]
pub struct Stimmwahlbuch(Mutex<Bestand>);

impl Default for Stimmwahlbuch {
    fn default() -> Self {
        Self::neu()
    }
}

impl Stimmwahlbuch {
    pub fn neu() -> Self {
        Self(Mutex::new(Bestand {
            wahlen: [None; MAX_KANAELE + 1],
            anzeigen: BTreeMap::new(),
        }))
    }

    /// Ein vergifteter Nachbar nimmt die Wahl nicht mit: Im Buch stehen nur
    /// fertige Einträge, nichts halb Geschriebenes.
    fn bestand(&self) -> MutexGuard<'_, Bestand> {
        self.0
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
    }

    /// Wählt `stimme` an der Drahtadresse `adresse`. Jede Wahl zählt, auch eine
    /// zweite derselben Stimme: Sie holt jede Oberfläche wieder auf diese Spur.
    pub fn waehle(&self, adresse: u8, stimme: u8, von: Urheber) -> Result<Wahl, String> {
        let platz = platz(adresse).ok_or_else(|| adresse_fehlt(adresse))?;
        let mut bestand = self.bestand();
        // Nach u32::MAX Wahlen beginnt die Zählung wieder bei 1, nie bei 0: Die
        // Null heisst auf dem Draht „keiner Wahl gefolgt“.
        let nr = bestand.wahlen[platz].map_or(1, |alt| alt.nr.wrapping_add(1).max(1));
        let neu = Wahl {
            adresse,
            stimme,
            nr,
            von,
        };
        bestand.wahlen[platz] = Some(neu);
        Ok(neu)
    }

    /// Die Meldung einer Oberfläche: Sie ersetzt deren vorige.
    pub fn melde(&self, anzeige: Anzeige) -> Result<Anzeige, String> {
        if anzeige.sitzung == 0 {
            return Err("Die Anzeige einer Stimmwahl meldet nur eine echte Sitzung.".into());
        }
        platz(anzeige.adresse).ok_or_else(|| adresse_fehlt(anzeige.adresse))?;
        let mut bestand = self.bestand();
        if !bestand.anzeigen.contains_key(&anzeige.sitzung)
            && bestand.anzeigen.len() >= MAX_ANZEIGEN
        {
            return Err(format!(
                "Schon {MAX_ANZEIGEN} Oberflächen melden ihre Stimmwahl; diese Meldung wird nicht \
                 geführt."
            ));
        }
        bestand.anzeigen.insert(anzeige.sitzung, anzeige);
        Ok(anzeige)
    }

    /// Die Wahl bleibt — sie gehört der Adresse, nicht dem Fenster.
    pub fn abmelden(&self, sitzung: u32) {
        self.bestand().anzeigen.remove(&sitzung);
    }

    /// Die Wahl an einer Adresse, wenn es eine gibt.
    #[cfg(test)]
    pub fn wahl(&self, adresse: u8) -> Option<Wahl> {
        let platz = platz(adresse)?;
        self.bestand().wahlen[platz]
    }

    /// `seqStimmwahl` für den Statusbericht: die Wahlen in der Reihenfolge der
    /// Adressen, die Anzeigen nach Sitzung.
    pub fn bericht(&self) -> StimmwahlBericht {
        let bestand = self.bestand();
        StimmwahlBericht {
            wahlen: bestand.wahlen.iter().flatten().copied().collect(),
            anzeigen: bestand.anzeigen.values().copied().collect(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn anzeige(sitzung: u32, adresse: u8, stimme: u8, nr: u32) -> Anzeige {
        Anzeige {
            sitzung,
            adresse,
            stimme,
            nr,
            wartet: false,
        }
    }

    #[test]
    fn ohne_wahl_und_meldung_ist_der_bericht_leer() {
        let buch = Stimmwahlbuch::neu();
        assert!(buch.bericht().ist_leer());
        assert_eq!(buch.wahl(GLOBAL), None);
        buch.melde(anzeige(3, GLOBAL, 3, 0)).unwrap();
        assert!(!buch.bericht().ist_leer());
    }

    #[test]
    fn jede_wahl_zaehlt_je_adresse_und_nennt_wer() {
        let buch = Stimmwahlbuch::neu();
        let a = buch.waehle(GLOBAL, 4, Urheber::Sitzung(7)).unwrap();
        assert_eq!((a.stimme, a.nr, a.von), (4, 1, Urheber::Sitzung(7)));
        // Dieselbe Stimme ein zweites Mal ist eine zweite Wahl.
        let b = buch.waehle(GLOBAL, 4, Urheber::Sitzung(3)).unwrap();
        assert_eq!((b.nr, b.von), (2, Urheber::Sitzung(3)));
        // Deck c zählt für sich.
        let c = buch.waehle(2, 0, Urheber::Sitzung(3)).unwrap();
        assert_eq!(c.nr, 1);
        assert_eq!(buch.wahl(GLOBAL).map(|w| w.stimme), Some(4));
        assert_eq!(
            serde_json::to_value(buch.bericht()).unwrap(),
            json!({
                "wahlen": [
                    { "adresse": 2, "stimme": 0, "nr": 1, "von": 3 },
                    { "adresse": 255, "stimme": 4, "nr": 2, "von": 3 }
                ],
                "anzeigen": []
            })
        );
    }

    #[test]
    fn eine_unbekannte_adresse_wird_abgewiesen() {
        let buch = Stimmwahlbuch::neu();
        assert!(buch.waehle(16, 0, Urheber::Sitzung(1)).is_err());
        assert!(buch.melde(anzeige(1, 200, 0, 0)).is_err());
        // Kontrolle: Die letzte Decknummer und der globale gehen.
        assert!(buch.waehle(15, 0, Urheber::Sitzung(1)).is_ok());
        assert!(buch.waehle(GLOBAL, 0, Urheber::Sitzung(1)).is_ok());
        assert!(buch.bericht().anzeigen.is_empty());
    }

    #[test]
    fn die_meldung_gilt_je_sitzung_und_endet_mit_ihr() {
        let buch = Stimmwahlbuch::neu();
        assert!(
            buch.melde(anzeige(0, GLOBAL, 1, 0)).is_err(),
            "ohne Sitzung"
        );
        buch.melde(anzeige(4, GLOBAL, 1, 0)).unwrap();
        buch.melde(anzeige(9, 2, 5, 3)).unwrap();
        // Eine zweite Meldung derselben Sitzung ersetzt die erste.
        buch.melde(Anzeige {
            wartet: true,
            ..anzeige(4, GLOBAL, 2, 1)
        })
        .unwrap();
        let bericht = buch.bericht();
        assert_eq!(bericht.anzeigen.len(), 2);
        assert_eq!(
            serde_json::to_value(bericht.anzeigen[0]).unwrap(),
            json!({ "sitzung": 4, "adresse": 255, "stimme": 2, "nr": 1, "wartet": true })
        );
        buch.abmelden(4);
        assert_eq!(buch.bericht().anzeigen, vec![anzeige(9, 2, 5, 3)]);
        // Die Wahl gehört der Adresse und bleibt, wenn ein Fenster geht.
        buch.waehle(GLOBAL, 6, Urheber::Sitzung(9)).unwrap();
        buch.abmelden(9);
        assert_eq!(buch.wahl(GLOBAL).map(|w| w.stimme), Some(6));
    }

    #[test]
    fn mehr_als_die_grenze_an_fenstern_wird_nicht_gefuehrt() {
        let buch = Stimmwahlbuch::neu();
        for sitzung in 1..=MAX_ANZEIGEN as u32 {
            buch.melde(anzeige(sitzung, GLOBAL, 0, 0)).unwrap();
        }
        assert!(buch.melde(anzeige(999, GLOBAL, 0, 0)).is_err());
        // Eine schon gemeldete Sitzung darf ihre Meldung weiter ersetzen.
        assert!(buch.melde(anzeige(1, GLOBAL, 3, 0)).is_ok());
        assert_eq!(buch.bericht().anzeigen.len(), MAX_ANZEIGEN);
    }

    #[test]
    fn die_zaehlung_beginnt_nach_dem_ueberlauf_bei_eins() {
        let buch = Stimmwahlbuch::neu();
        buch.waehle(GLOBAL, 0, Urheber::Engine).unwrap();
        buch.bestand().wahlen[MAX_KANAELE] = Some(Wahl {
            adresse: GLOBAL,
            stimme: 0,
            nr: u32::MAX,
            von: Urheber::Engine,
        });
        assert_eq!(buch.waehle(GLOBAL, 1, Urheber::Engine).unwrap().nr, 1);
    }
}
