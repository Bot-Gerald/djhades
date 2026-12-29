//! Reservation/Rückgabe unter vorhandenem Sendermutex; Callback nur bounded Atomics.
//! 4-Byte-Marke: Produktbit, 22 Slotgenerationbits, 9 Slotbits. Kein Generationwrap.
use super::reglermessung::{ReglerMarke, ReglerQuittung};
use std::sync::atomic::{AtomicU32, AtomicU64, Ordering};

pub(super) const PRODUKT_MARKER: u32 = 1 << 31;
const SLOT_BITS: u32 = 9;
const SLOT_MASK: u32 = (1 << SLOT_BITS) - 1;
const GENERATION_MAX: u32 = (1 << (31 - SLOT_BITS)) - 1;
const PLAETZE: usize = 1 << SLOT_BITS;
const RUECKMELDUNGEN: usize = 64;
const OFFEN: u32 = 1;
const ANGEWENDET: u32 = 2;
const ERSETZT: u32 = 3;
const ABGEWIESEN: u32 = 4;
const UNBESTAETIGT: u32 = 5;
const SCHREIBEND: u32 = 6;
fn status(m: ReglerMarke, z: u32) -> u64 {
    (u64::from(m.0) << 32) | u64::from(z)
}
fn terminal(z: u32) -> bool {
    matches!(z, ANGEWENDET | ERSETZT | ABGEWIESEN | UNBESTAETIGT)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ReglerProduktEnde {
    Angewendet,
    Ersetzt,
    Abgewiesen,
    Unbestaetigt,
}
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReglerProduktZeile {
    pub quittung: ReglerQuittung,
    pub ende: ReglerProduktEnde,
    pub nachfolger: u64,
    pub terminal_ns: u64,
    pub callback_stream: u64,
    pub ordnungsnummer: u64,
    pub herzschlag: u64,
    pub frames: u32,
    pub rate: u32,
}
struct Platz {
    // Marke und Zustand gemeinsam: alter Callback darf neuen OFFEN-Slot nicht beanspruchen.
    status: AtomicU64,
    sitzung: AtomicU32,
    auftrag: AtomicU32,
    schluessel: AtomicU32,
    nummer: AtomicU64,
    annahme_ns: AtomicU64,
    nachfolger: AtomicU64,
    terminal_ns: AtomicU64,
    callback_stream: AtomicU64,
    ordnungsnummer: AtomicU64,
    herzschlag: AtomicU64,
    frames: AtomicU32,
    rate: AtomicU32,
}
impl Platz {
    fn neu() -> Self {
        Self {
            status: AtomicU64::new(0),
            sitzung: AtomicU32::new(0),
            auftrag: AtomicU32::new(0),
            schluessel: AtomicU32::new(0),
            nummer: AtomicU64::new(0),
            annahme_ns: AtomicU64::new(0),
            nachfolger: AtomicU64::new(0),
            terminal_ns: AtomicU64::new(0),
            callback_stream: AtomicU64::new(0),
            ordnungsnummer: AtomicU64::new(0),
            herzschlag: AtomicU64::new(0),
            frames: AtomicU32::new(0),
            rate: AtomicU32::new(0),
        }
    }
}
pub(super) struct ReglerProdukt {
    stream: AtomicU64,
    naechste: AtomicU64,
    plaetze: Box<[Platz]>,
}
impl ReglerProdukt {
    pub(super) fn neu() -> Self {
        Self {
            stream: AtomicU64::new(0),
            naechste: AtomicU64::new(0),
            plaetze: (0..PLAETZE)
                .map(|_| Platz::neu())
                .collect::<Vec<_>>()
                .into_boxed_slice(),
        }
    }
    #[cfg(test)]
    pub(super) const fn payload_bytes() -> usize {
        PLAETZE * std::mem::size_of::<Platz>() + std::mem::size_of::<Self>()
    }
    fn platz(&self, m: ReglerMarke) -> Option<&Platz> {
        if !m.ist_produkt() {
            return None;
        }
        self.plaetze.get((m.0 & SLOT_MASK) as usize)
    }
    /// Nur unter Sendermutex und vor Sichtbarkeit irgendeiner Nutzlast.
    pub(super) fn vormerken(
        &self,
        stream: u64,
        sitzung: u32,
        auftrag: u32,
        schluessel: u32,
        ns: u64,
    ) -> Option<ReglerMarke> {
        if stream == 0 || sitzung == 0 {
            return None;
        }
        let bisher = self.stream.load(Ordering::Acquire);
        if bisher != 0 && bisher != stream {
            return None;
        }
        let nummer = self.naechste.load(Ordering::Relaxed).checked_add(1)?;
        let (i, p) = self.plaetze.iter().enumerate().find(|(_, p)| {
            let s = p.status.load(Ordering::Acquire);
            let z = s as u32;
            let generation = ((s >> 32) as u32 & !PRODUKT_MARKER) >> SLOT_BITS;
            generation < GENERATION_MAX
                && (z == 0 || (terminal(z) && p.sitzung.load(Ordering::Relaxed) == 0))
        })?;
        let generation =
            (((p.status.load(Ordering::Relaxed) >> 32) as u32 & !PRODUKT_MARKER) >> SLOT_BITS) + 1;
        let m = ReglerMarke(PRODUKT_MARKER | (generation << SLOT_BITS) | i as u32);
        self.stream.store(stream, Ordering::Release);
        self.naechste.store(nummer, Ordering::Relaxed);
        p.sitzung.store(sitzung, Ordering::Relaxed);
        p.auftrag.store(auftrag, Ordering::Relaxed);
        p.schluessel.store(schluessel, Ordering::Relaxed);
        p.nummer.store(nummer, Ordering::Relaxed);
        p.annahme_ns.store(ns, Ordering::Relaxed);
        p.nachfolger.store(0, Ordering::Relaxed);
        p.terminal_ns.store(0, Ordering::Relaxed);
        p.callback_stream.store(0, Ordering::Relaxed);
        p.ordnungsnummer.store(0, Ordering::Relaxed);
        p.herzschlag.store(0, Ordering::Relaxed);
        p.frames.store(0, Ordering::Relaxed);
        p.rate.store(0, Ordering::Relaxed);
        p.status.store(status(m, OFFEN), Ordering::Release);
        Some(m)
    }
    /// Unter Sendermutex: Own-Identität kann hier weder recycelt noch entzogen werden.
    pub(super) fn quittung(&self, m: ReglerMarke) -> Option<ReglerQuittung> {
        let p = self.platz(m)?;
        let s = p.status.load(Ordering::Acquire);
        if s >> 32 != u64::from(m.0) || s as u32 == 0 {
            return None;
        }
        Some(ReglerQuittung {
            nummer: p.nummer.load(Ordering::Relaxed),
            stream_generation: self.stream.load(Ordering::Acquire),
            annahme_ns: p.annahme_ns.load(Ordering::Relaxed),
            schluessel: p.schluessel.load(Ordering::Relaxed),
            sitzung: p.sitzung.load(Ordering::Relaxed),
            auftrag: p.auftrag.load(Ordering::Relaxed),
        })
    }
    fn beanspruche(&self, m: ReglerMarke) -> Option<&Platz> {
        let p = self.platz(m)?;
        p.status
            .compare_exchange(
                status(m, OFFEN),
                status(m, SCHREIBEND),
                Ordering::AcqRel,
                Ordering::Acquire,
            )
            .ok()?;
        Some(p)
    }
    pub(super) fn terminal(&self, m: ReglerMarke, ersetzt: bool, ns: u64, nachfolger: u64) {
        let Some(p) = self.beanspruche(m) else {
            return;
        };
        p.nachfolger.store(nachfolger, Ordering::Relaxed);
        p.terminal_ns.store(ns, Ordering::Relaxed);
        // Letzter Zugriff: Reader darf erst nach dieser Release-Veröffentlichung zurückgeben.
        p.status.store(
            status(m, if ersetzt { ERSETZT } else { ABGEWIESEN }),
            Ordering::Release,
        );
    }
    /// Erst nach mixer.befehl und fertigem tatsächlichem Callbackblock. Keine Schleife/Allokation/Locks.
    #[allow(clippy::too_many_arguments)]
    pub(super) fn angewendet(
        &self,
        m: ReglerMarke,
        nummer: u64,
        ns: u64,
        stream: u64,
        hb: u64,
        frames: u32,
        rate: u32,
    ) {
        let Some(p) = self.beanspruche(m) else {
            return;
        };
        p.ordnungsnummer.store(nummer, Ordering::Relaxed);
        p.callback_stream.store(stream, Ordering::Relaxed);
        p.herzschlag.store(hb, Ordering::Relaxed);
        p.frames.store(frames, Ordering::Relaxed);
        p.rate.store(rate, Ordering::Relaxed);
        p.terminal_ns.store(ns, Ordering::Relaxed);
        let belegt = stream != 0
            && stream == self.stream.load(Ordering::Acquire)
            && nummer > 0
            && hb > 0
            && frames > 0
            && rate > 0
            && ns >= p.annahme_ns.load(Ordering::Relaxed);
        p.status.store(
            status(m, if belegt { ANGEWENDET } else { UNBESTAETIGT }),
            Ordering::Release,
        );
    }
    /// Nur eigener WS-Dispatcher unter Sendermutex, max.64 Zeilen im bestehenden Statustakt.
    pub(super) fn hole(&self, stream: u64, sitzung: u32) -> Vec<ReglerProduktZeile> {
        let mut result = Vec::new();
        if sitzung == 0 || stream != self.stream.load(Ordering::Acquire) {
            return result;
        }
        for p in self.plaetze.iter() {
            if result.len() == RUECKMELDUNGEN {
                break;
            }
            let s = p.status.load(Ordering::Acquire);
            let z = s as u32;
            if !terminal(z) || p.sitzung.load(Ordering::Relaxed) != sitzung {
                continue;
            }
            let m = ReglerMarke((s >> 32) as u32);
            let ende = match z {
                ANGEWENDET => ReglerProduktEnde::Angewendet,
                ERSETZT => ReglerProduktEnde::Ersetzt,
                ABGEWIESEN => ReglerProduktEnde::Abgewiesen,
                _ => ReglerProduktEnde::Unbestaetigt,
            };
            let Some(quittung) = self.quittung(m) else {
                continue;
            };
            result.push(ReglerProduktZeile {
                quittung,
                ende,
                nachfolger: p.nachfolger.load(Ordering::Relaxed),
                terminal_ns: p.terminal_ns.load(Ordering::Relaxed),
                callback_stream: p.callback_stream.load(Ordering::Relaxed),
                ordnungsnummer: p.ordnungsnummer.load(Ordering::Relaxed),
                herzschlag: p.herzschlag.load(Ordering::Relaxed),
                frames: p.frames.load(Ordering::Relaxed),
                rate: p.rate.load(Ordering::Relaxed),
            });
            p.status.store(status(m, 0), Ordering::Release);
        }
        result
    }
    /// Abriss entzieht nur Empfängerbesitz. OFFEN/SCHREIBEND werden niemals freigegeben.
    pub(super) fn verbindung_ende(&self, sitzung: u32) {
        if sitzung == 0 {
            return;
        }
        for p in self.plaetze.iter() {
            if p.sitzung.load(Ordering::Acquire) == sitzung {
                p.sitzung.store(0, Ordering::Release);
            }
        }
    }
}
const _: () = assert!(std::mem::size_of::<Platz>() <= 96);
const _: () = assert!(std::mem::size_of::<ReglerProdukt>() <= 32);

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn alte_slotgeneration_kann_juengeren_auftrag_nicht_bestaetigen() {
        let p = ReglerProdukt::neu();
        let alt = p.vormerken(7, 81, 101, 1, 100).unwrap();
        p.angewendet(alt, 1, 101, 7, 1, 480, 48_000);
        let vorher = p.hole(7, 81).pop().unwrap();
        let neu = p.vormerken(7, 81, 102, 1, 200).unwrap();
        assert_ne!(alt, neu);
        assert_eq!(alt.0 & SLOT_MASK, neu.0 & SLOT_MASK);
        assert!(p.quittung(alt).is_none());
        p.angewendet(alt, 999, 999, 7, 999, 480, 48_000);
        p.terminal(alt, false, 999, 0);
        assert!(p.hole(7, 81).is_empty());
        assert_ne!(p.quittung(neu).unwrap().nummer, vorher.quittung.nummer);
        p.angewendet(neu, 2, 201, 7, 2, 128, 48_000);
        let z = p.hole(7, 81).pop().unwrap();
        assert_eq!(z.quittung.auftrag, 102);
        assert_eq!(z.ordnungsnummer, 2);
        assert_eq!(z.ende, ReglerProduktEnde::Angewendet);
    }
    #[test]
    fn abriss_behaelt_offen_und_schreibend_terminal_ist_reclaimbar() {
        let p = ReglerProdukt::neu();
        let alt = p.vormerken(7, 81, 101, 1, 100).unwrap();
        let platz = p.beanspruche(alt).unwrap();
        p.verbindung_ende(81);
        let neu = p.vormerken(7, 82, 102, 1, 200).unwrap();
        assert_ne!(alt.0 & SLOT_MASK, neu.0 & SLOT_MASK);
        assert!(p.hole(7, 81).is_empty());
        platz
            .status
            .store(status(alt, ANGEWENDET), Ordering::Release);
        let wieder = p.vormerken(7, 82, 103, 1, 300).unwrap();
        assert_eq!(alt.0 & SLOT_MASK, wieder.0 & SLOT_MASK);
        assert_ne!(alt, wieder);
        assert!(p.hole(7, 82).is_empty());
    }
    #[test]
    fn volle_bank_und_fremder_stream_nehmen_keine_neue_arbeit_an() {
        let p = ReglerProdukt::neu();
        let a = p.vormerken(7, 81, 1, 1, 100).unwrap();
        assert!(p.vormerken(8, 81, 2, 1, 100).is_none());
        assert!(p.hole(8, 81).is_empty());
        for n in 1..PLAETZE {
            assert!(p.vormerken(7, 81, n as u32 + 1, 1, 100).is_some());
        }
        assert!(p.vormerken(7, 81, 9999, 1, 100).is_none());
        p.verbindung_ende(81);
        assert!(p.vormerken(7, 82, 10000, 1, 200).is_none());
        p.angewendet(a, 1, 201, 7, 1, 480, 48_000);
        assert!(p.vormerken(7, 82, 10001, 1, 300).is_some());
    }
    #[test]
    fn unknown_profile_ersetzt_und_abgewiesen_erfinden_keine_anwendung() {
        let p = ReglerProdukt::neu();
        let a = p.vormerken(7, 81, 1, 1, 100).unwrap();
        p.angewendet(a, 1, 101, 8, 1, 480, 48_000);
        assert_eq!(p.hole(7, 81)[0].ende, ReglerProduktEnde::Unbestaetigt);
        let b = p.vormerken(7, 81, 2, 1, 200).unwrap();
        p.angewendet(b, 1, 201, 7, 1, 0, 48_000);
        assert_eq!(p.hole(7, 81)[0].ende, ReglerProduktEnde::Unbestaetigt);
        let c = p.vormerken(7, 81, 3, 1, 300).unwrap();
        p.terminal(c, true, 301, 0);
        assert_eq!(p.hole(7, 81)[0].ende, ReglerProduktEnde::Ersetzt);
        let d = p.vormerken(7, 81, 4, 1, 400).unwrap();
        p.terminal(d, false, 401, 0);
        assert_eq!(p.hole(7, 81)[0].ende, ReglerProduktEnde::Abgewiesen);
    }
    #[test]
    fn ticket_und_slotgeneration_erreichen_grenze_ohne_wrap() {
        let p = ReglerProdukt::neu();
        p.naechste.store(u64::MAX, Ordering::Relaxed);
        assert!(p.vormerken(7, 81, 1, 1, 100).is_none());
        p.naechste.store(0, Ordering::Relaxed);
        let alt = ReglerMarke(PRODUKT_MARKER | (GENERATION_MAX << SLOT_BITS));
        p.plaetze[0].status.store(status(alt, 0), Ordering::Release);
        let neu = p.vormerken(7, 81, 1, 1, 100).unwrap();
        assert_eq!(neu.0 & SLOT_MASK, 1);
        p.angewendet(alt, 1, 101, 7, 1, 480, 48_000);
        assert!(p.hole(7, 81).is_empty());
    }
}
