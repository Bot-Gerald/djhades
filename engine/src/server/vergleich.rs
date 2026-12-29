//! Bestätigte Vergleichssicht je lebender UI-Verbindung. Nur Steuerpfad; keine
//! Audiomischung und keine geschätzte Fensterposition.

use std::collections::BTreeMap;
use std::sync::Mutex;
use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use crate::deck::{DeckId, MAX_KANAELE};
use serde::Serialize;

pub type Vergleiche = [Option<DeckId>; MAX_KANAELE];
const MAX_FENSTER: usize = 16;
const FRIST: Duration = Duration::from_secs(3);

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Auftrag {
    pub nr: u64,
    pub deck: DeckId,
    pub vergleich: Option<DeckId>,
    pub basis: Vergleiche,
    pub gueltig_bis_ms: u64,
    #[serde(skip)]
    bis: Instant,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Ergebnis {
    pub auftrag: u64,
    pub status: &'static str,
    pub angewendet: bool,
}

#[derive(Debug, Clone, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Sicht {
    pub sitzung: u32,
    pub revision: u64,
    pub vergleiche: Vergleiche,
    pub offen: Option<Auftrag>,
    pub zuletzt: Option<Ergebnis>,
}

impl Sicht {
    fn ablaufen(&mut self, jetzt: Instant) {
        if self.offen.as_ref().is_some_and(|a| jetzt >= a.bis) {
            self.beende("bestaetigungFehlt", false);
        }
    }

    fn beende(&mut self, status: &'static str, angewendet: bool) {
        if let Some(a) = self.offen.take() {
            self.zuletzt = Some(Ergebnis {
                auftrag: a.nr,
                status,
                angewendet,
            });
        }
    }
}

#[derive(Debug, Default)]
struct Bestand {
    fenster: BTreeMap<u32, Sicht>,
    folge: u64,
}

#[derive(Debug, Default)]
pub struct Register(Mutex<Bestand>);

impl Register {
    pub fn lesen(&self) -> Vec<Sicht> {
        let mut b = self.0.lock().unwrap_or_else(|p| p.into_inner());
        for s in b.fenster.values_mut() {
            s.ablaufen(Instant::now());
        }
        b.fenster.values().cloned().collect()
    }

    pub fn abmelden(&self, sitzung: u32) {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .fenster
            .remove(&sitzung);
    }

    pub fn offen(&self, sitzung: u32) -> Option<Auftrag> {
        let mut b = self.0.lock().unwrap_or_else(|p| p.into_inner());
        let s = b.fenster.get_mut(&sitzung)?;
        s.ablaufen(Instant::now());
        s.offen.clone()
    }

    /// Ohne Auftrag meldet das Fenster seinen wirklichen lokalen Stand.
    /// Mit Auftrag bestätigt es ausschließlich die konkrete noch offene Tat.
    pub fn melden(
        &self,
        sitzung: u32,
        vergleiche: Vergleiche,
        auftrag: Option<u64>,
        angewendet: bool,
    ) -> Result<Sicht, String> {
        if sitzung == 0
            || vergleiche
                .iter()
                .enumerate()
                .any(|(i, v)| v.is_some_and(|d| d.index() == i))
        {
            return Err("Vergleich braucht eine echte Sitzung und ein anderes Deck".into());
        }
        let mut b = self.0.lock().unwrap_or_else(|p| p.into_inner());
        let voll = b.fenster.len() >= MAX_FENSTER;
        if let std::collections::btree_map::Entry::Vacant(e) = b.fenster.entry(sitzung) {
            if auftrag.is_some() || voll {
                return Err("Keine angemeldete Vergleichssicht oder Fensterbudget belegt".into());
            }
            e.insert(Sicht {
                sitzung,
                revision: 0,
                vergleiche,
                offen: None,
                zuletzt: None,
            });
        }
        let s = b
            .fenster
            .get_mut(&sitzung)
            .ok_or("Vergleichssitzung fehlt")?;
        s.ablaufen(Instant::now());
        if let Some(nr) = auftrag {
            let a = s
                .offen
                .as_ref()
                .filter(|a| a.nr == nr)
                .ok_or("Vergleichsauftrag nicht mehr offen; nicht bestätigt")?;
            if angewendet && vergleiche[a.deck.index()] != a.vergleich {
                return Err("Bestätigung nennt nicht die verlangte Vergleichsspur".into());
            }
            s.beende(
                if angewendet {
                    "angewendet"
                } else {
                    "uiAbgelehnt"
                },
                angewendet,
            );
        } else {
            s.beende("sichtGeaendert", false);
        }
        s.vergleiche = vergleiche;
        s.revision = s.revision.saturating_add(1);
        Ok(s.clone())
    }

    pub fn setzen(
        &self,
        sitzung: u32,
        deck: DeckId,
        vergleich: Option<DeckId>,
        erwartet: u64,
        kanaele: usize,
    ) -> Result<Auftrag, String> {
        if deck.index() >= kanaele || vergleich.is_some_and(|d| d == deck || d.index() >= kanaele) {
            return Err(
                "Vergleich braucht zwei verschiedene aktive Decks oder null zum Ausschalten".into(),
            );
        }
        let mut b = self.0.lock().unwrap_or_else(|p| p.into_inner());
        let s = b
            .fenster
            .get_mut(&sitzung)
            .ok_or("Zielsitzung lebt nicht oder hat keine Vergleichssicht angemeldet")?;
        s.ablaufen(Instant::now());
        if s.revision != erwartet || s.offen.is_some() {
            return Err(
                "Vergleichssicht inzwischen geändert oder Auftrag noch offen; erneut lesen".into(),
            );
        }
        let basis = s.vergleiche;
        b.folge = b
            .folge
            .checked_add(1)
            .ok_or("Vergleichsauftragszähler erschöpft")?;
        let a = Auftrag {
            nr: b.folge,
            deck,
            vergleich,
            basis,
            gueltig_bis_ms: (SystemTime::now()
                .duration_since(UNIX_EPOCH)
                .unwrap_or_default()
                .as_millis() as u64)
                .saturating_add(FRIST.as_millis() as u64),
            bis: Instant::now() + FRIST,
        };
        b.fenster
            .get_mut(&sitzung)
            .ok_or("Vergleichssitzung fehlt")?
            .offen = Some(a.clone());
        Ok(a)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn zwei_fenster_bestaetigen_nur_ihre_eigene_vergleichstat() {
        let r = Register::default();
        let stand = [None; MAX_KANAELE];
        r.melden(7, stand, None, false).unwrap();
        r.melden(9, stand, None, false).unwrap();
        let a = r.setzen(7, DeckId::A, Some(DeckId::B), 1, 2).unwrap();
        assert_eq!(
            r.lesen()[0].vergleiche,
            stand,
            "Annahme ist keine UI-Anwendung"
        );
        let mut neu = stand;
        neu[0] = Some(DeckId::B);
        assert!(r.melden(9, neu, Some(a.nr), true).is_err());
        assert!(r.melden(7, stand, Some(a.nr), true).is_err());
        let s = r.melden(7, neu, Some(a.nr), true).unwrap();
        assert!(s.zuletzt.as_ref().unwrap().angewendet);
        assert_eq!(s.revision, 2);
        assert_eq!(r.lesen()[1].vergleiche, stand);
        assert!(r.setzen(7, DeckId::A, None, 1, 2).is_err());
        r.abmelden(7);
        assert!(r.setzen(7, DeckId::A, None, 2, 2).is_err());
    }

    #[test]
    fn fehlende_bestaetigung_und_menschliche_aenderung_bleiben_erkennbar() {
        let r = Register::default();
        let stand = [None; MAX_KANAELE];
        r.melden(7, stand, None, false).unwrap();
        let a = r.setzen(7, DeckId::A, Some(DeckId::B), 1, 2).unwrap();
        r.0.lock()
            .unwrap()
            .fenster
            .get_mut(&7)
            .unwrap()
            .ablaufen(Instant::now() + FRIST);
        assert_eq!(
            r.lesen()[0].zuletzt.as_ref().unwrap().status,
            "bestaetigungFehlt"
        );
        assert!(r.melden(7, stand, Some(a.nr), true).is_err());
        let a = r.setzen(7, DeckId::A, Some(DeckId::B), 1, 2).unwrap();
        r.melden(7, stand, None, false).unwrap();
        assert_eq!(
            r.lesen()[0].zuletzt.as_ref().unwrap().status,
            "sichtGeaendert"
        );
        assert!(r.melden(7, stand, Some(a.nr), true).is_err());
    }
}
