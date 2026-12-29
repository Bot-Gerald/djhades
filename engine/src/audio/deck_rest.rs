//! Nominaler Deckprogrammrest am Callback-Messpunkt. Copy-Daten und feste Atomics; keine
//! Quelllesung, Zeitfortschreibung oder Zustellgarantie.
use std::sync::atomic::{AtomicU64, Ordering, fence};

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
#[repr(u64)]
pub enum RestGrund {
    KeineQuelle = 1,
    Pause,
    Ende,
    Loop,
    Slip,
    Seek,
    PcmWarten,
    DeckInhalt,
    Messwert,
}
impl RestGrund {
    fn aus(n: u64) -> Option<Self> {
        Some(match n {
            0 => return None,
            1 => Self::KeineQuelle,
            2 => Self::Pause,
            3 => Self::Ende,
            4 => Self::Loop,
            5 => Self::Slip,
            6 => Self::Seek,
            7 => Self::PcmWarten,
            8 => Self::DeckInhalt,
            _ => Self::Messwert,
        })
    }
}

#[derive(Debug, Default, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckRestPunkt {
    pub stream_generation: u64,
    pub quellen_epoche: u64,
    pub block_folge: u64,
    pub gemessen_ns: u64,
    pub ausgabe_rate: u32,
    pub rest_ausgabe_frames: Option<u64>,
    pub ungueltig_grund: Option<RestGrund>,
}
impl DeckRestPunkt {
    pub fn gueltig(&self) -> bool {
        self.stream_generation != 0
            && self.quellen_epoche != 0
            && self.block_folge != 0
            && self.ausgabe_rate != 0
            && self.rest_ausgabe_frames.is_some()
            && self.ungueltig_grund.is_none()
    }
    fn worte(self) -> [u64; 7] {
        [
            self.stream_generation,
            self.quellen_epoche,
            self.block_folge,
            self.gemessen_ns,
            u64::from(self.ausgabe_rate),
            self.rest_ausgabe_frames.unwrap_or(u64::MAX),
            self.ungueltig_grund.map_or(0, |g| g as u64),
        ]
    }
    fn aus(w: [u64; 7]) -> Self {
        Self {
            stream_generation: w[0],
            quellen_epoche: w[1],
            block_folge: w[2],
            gemessen_ns: w[3],
            ausgabe_rate: w[4] as u32,
            rest_ausgabe_frames: (w[5] != u64::MAX).then_some(w[5]),
            ungueltig_grund: RestGrund::aus(w[6]),
        }
    }
}

#[derive(Debug, Default, Clone, Copy, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DeckRestMessung {
    #[serde(flatten)]
    pub punkt: DeckRestPunkt,
    pub warn_folge: u64,
    pub letzte_warnung: Option<DeckRestPunkt>,
    /// Erst beim Lesen berechnet; der Rest wird niemals weitergerechnet.
    pub alter_ms: f64,
}

/// Callback-lokales Latch: kurze gültige Phasen überleben den Statusabstand.
#[derive(Debug, Default, Clone, Copy)]
pub(super) struct DeckRestWarnung {
    identitaet: (u64, u64),
    gewarnt: bool,
    folge: u64,
    letzte: Option<DeckRestPunkt>,
}
impl DeckRestWarnung {
    pub(super) fn messen(&mut self, punkt: DeckRestPunkt) -> DeckRestMessung {
        let identitaet = (punkt.stream_generation, punkt.quellen_epoche);
        if identitaet != self.identitaet {
            self.identitaet = identitaet;
            self.gewarnt = false;
        }
        let schwelle = u64::from(punkt.ausgabe_rate) * 30;
        if !punkt.gueltig() || punkt.rest_ausgabe_frames.is_some_and(|r| r > schwelle) {
            self.gewarnt = false;
        } else if !self.gewarnt {
            // Sättigung behauptet keine weitere neue Warnung.
            if let Some(folge) = self.folge.checked_add(1) {
                self.folge = folge;
                self.letzte = Some(punkt);
            }
            self.gewarnt = true;
        }
        DeckRestMessung {
            punkt,
            warn_folge: self.folge,
            letzte_warnung: self.letzte,
            alter_ms: 0.0,
        }
    }
}

#[derive(Debug, Default)]
pub struct DeckRestMessstelle {
    stand: AtomicU64,
    worte: [AtomicU64; 15],
}
impl DeckRestMessstelle {
    pub(super) fn setze(&self, m: DeckRestMessung) {
        let punkt = m.punkt.worte();
        let warnung = m.letzte_warnung.unwrap_or_default().worte();
        self.stand.fetch_add(1, Ordering::Relaxed);
        fence(Ordering::Release);
        for (ziel, wert) in self.worte[..7].iter().zip(punkt) {
            ziel.store(wert, Ordering::Relaxed);
        }
        for (ziel, wert) in self.worte[7..14].iter().zip(warnung) {
            ziel.store(wert, Ordering::Relaxed);
        }
        self.worte[14].store(m.warn_folge, Ordering::Relaxed);
        self.stand.fetch_add(1, Ordering::Release);
    }
    pub fn lies(&self) -> Option<DeckRestMessung> {
        for _ in 0..3 {
            let stand = self.stand.load(Ordering::Acquire);
            if stand == 0 || stand & 1 != 0 {
                continue;
            }
            let w: [u64; 15] = std::array::from_fn(|i| self.worte[i].load(Ordering::Relaxed));
            fence(Ordering::Acquire);
            if self.stand.load(Ordering::Relaxed) != stand {
                continue;
            }
            let punkt = DeckRestPunkt::aus(std::array::from_fn(|i| w[i]));
            let warnung = DeckRestPunkt::aus(std::array::from_fn(|i| w[7 + i]));
            if punkt.stream_generation == 0 {
                return None;
            }
            return Some(DeckRestMessung {
                punkt,
                warn_folge: w[14],
                letzte_warnung: (w[14] != 0 && warnung.gueltig()).then_some(warnung),
                alter_ms: super::telemetrie::jetzt_ns().saturating_sub(punkt.gemessen_ns) as f64
                    / 1_000_000.0,
            });
        }
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn punkt(rest: u64) -> DeckRestPunkt {
        DeckRestPunkt {
            stream_generation: 7,
            quellen_epoche: 1,
            block_folge: 9,
            gemessen_ns: 12,
            ausgabe_rate: 48_000,
            rest_ausgabe_frames: Some(rest),
            ungueltig_grund: None,
        }
    }
    #[test]
    fn warnschwelle_ist_inklusiv_und_ungueltige_kurzphasen_bleiben_gelatcht() {
        let mut w = DeckRestWarnung::default();
        assert_eq!(w.messen(punkt(1_440_001)).warn_folge, 0);
        let warnung = w.messen(punkt(1_440_000));
        assert_eq!(warnung.warn_folge, 1);
        assert_eq!(w.messen(punkt(5)).warn_folge, 1);
        let mut pause = punkt(0);
        pause.rest_ausgabe_frames = None;
        pause.ungueltig_grund = Some(RestGrund::Pause);
        let danach = w.messen(pause);
        assert_eq!(danach.letzte_warnung, warnung.letzte_warnung);
        assert_eq!(w.messen(punkt(5)).warn_folge, 2);
        let mut neue_quelle = punkt(5);
        neue_quelle.quellen_epoche = 2;
        assert_eq!(w.messen(neue_quelle).warn_folge, 3);
    }
    #[test]
    fn messstelle_hat_begrenzten_leser_und_behaelt_einen_konsistenten_satz() {
        let m = DeckRestMessstelle::default();
        assert!(m.lies().is_none());
        let mut w = DeckRestWarnung::default();
        let a = w.messen(punkt(10));
        m.setze(a);
        let b = m.lies().unwrap();
        assert_eq!(b.punkt, a.punkt);
        assert_eq!(b.letzte_warnung, a.letzte_warnung);
        m.stand.store(3, Ordering::Relaxed);
        assert!(
            m.lies().is_none(),
            "Schreibphase liefert keinen erfundenen Satz"
        );
    }
    #[test]
    fn nullidentitaet_rate_und_widerspruechlicher_rest_sind_keine_warnung() {
        for feld in 0..5 {
            let mut p = punkt(10);
            match feld {
                0 => p.stream_generation = 0,
                1 => p.quellen_epoche = 0,
                2 => p.block_folge = 0,
                3 => p.ausgabe_rate = 0,
                _ => p.ungueltig_grund = Some(RestGrund::Messwert),
            }
            let mut w = DeckRestWarnung::default();
            assert!(!p.gueltig());
            assert_eq!(w.messen(p).warn_folge, 0);
        }
    }
    #[test]
    fn messstelle_reisst_bei_echtem_konkurrierendem_schreiber_keine_identitaet_auseinander() {
        let m = std::sync::Arc::new(DeckRestMessstelle::default());
        let fertig = std::sync::Arc::new(std::sync::atomic::AtomicBool::new(false));
        let start = std::sync::Arc::new(std::sync::Barrier::new(2));
        let thread = {
            let m = m.clone();
            let fertig = fertig.clone();
            let start = start.clone();
            std::thread::spawn(move || {
                start.wait();
                for n in 1..20_000 {
                    let mut p = punkt(n);
                    p.quellen_epoche = n;
                    p.block_folge = n;
                    p.gemessen_ns = n;
                    m.setze(DeckRestMessung {
                        punkt: p,
                        warn_folge: n,
                        letzte_warnung: Some(p),
                        alter_ms: 0.0,
                    });
                }
                fertig.store(true, Ordering::Release);
            })
        };
        start.wait();
        let mut gelesen = 0;
        while !fertig.load(Ordering::Acquire) && !thread.is_finished() {
            if let Some(s) = m.lies() {
                gelesen += 1;
                assert_eq!(s.punkt.quellen_epoche, s.punkt.block_folge);
                assert_eq!(s.punkt.rest_ausgabe_frames, Some(s.warn_folge));
                assert_eq!(s.letzte_warnung, Some(s.punkt));
            }
        }
        thread.join().unwrap();
        let letzter = m
            .lies()
            .expect("der wirklich publizierte Endsatz ist lesbar");
        gelesen += 1;
        assert!(gelesen > 0);
        assert_eq!(letzter.warn_folge, 19_999);
        assert_eq!(letzter.punkt.quellen_epoche, 19_999);
        assert_eq!(letzter.punkt.rest_ausgabe_frames, Some(19_999));
        assert_eq!(letzter.letzte_warnung, Some(letzter.punkt));
    }
}
