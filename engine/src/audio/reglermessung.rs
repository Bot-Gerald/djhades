//! Kein Slotreuse im aktiven Stream. Nur die Steuerseite reserviert; je Zeile genau
//! ein terminaler Schreiber: Ersetzung/Ablehnung vor Ringpush oder Callback nach
//! fertigem Block.
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};

pub(crate) const MESSPLAETZE: usize = 4096;
const OFFEN: u32 = 1;
const ANGEWENDET: u32 = 2;
const ERSETZT: u32 = 3;
const ABGEWIESEN: u32 = 4;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct ReglerMarke(pub(super) u32);
impl ReglerMarke {
    pub(super) fn ist_produkt(self) -> bool {
        self.0 & super::reglerprodukt::PRODUKT_MARKER != 0
    }
}
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReglerQuittung {
    pub nummer: u64,
    pub stream_generation: u64,
    pub annahme_ns: u64,
    pub schluessel: u32,
    pub sitzung: u32,
    pub auftrag: u32,
}
struct Zeile {
    zustand: AtomicU32,
    schluessel: AtomicU32,
    sitzung: AtomicU32,
    auftrag: AtomicU32,
    anforderung: AtomicU64,
    annahme_ns: AtomicU64,
    nachfolger: AtomicU64,
    terminal_ns: AtomicU64,
    callback_stream: AtomicU64,
    ordnungsnummer: AtomicU64,
    herzschlag: AtomicU64,
    frames: AtomicU32,
    rate: AtomicU32,
}
impl Zeile {
    fn neu() -> Self {
        Self {
            zustand: AtomicU32::new(0),
            schluessel: AtomicU32::new(0),
            sitzung: AtomicU32::new(0),
            auftrag: AtomicU32::new(0),
            anforderung: AtomicU64::new(0),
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

// Unabhaengiger Copy-Beleg genau eines fertigen, markierten PCM-Blocks.
// Je Slot ein Callbackschreiber, keine Wiederverwendung; Ready publiziert alle Felder.
struct Blockplatz {
    fertig: AtomicBool,
    stream: AtomicU64,
    herzschlag: AtomicU64,
    eintritt_ns: AtomicU64,
    ende_ns: AtomicU64,
    ausgabe_samples: AtomicU64,
    kanaele: AtomicU32,
    rate: AtomicU32,
}
impl Blockplatz {
    fn neu() -> Self {
        Self {
            fertig: AtomicBool::new(false),
            stream: AtomicU64::new(0),
            herzschlag: AtomicU64::new(0),
            eintritt_ns: AtomicU64::new(0),
            ende_ns: AtomicU64::new(0),
            ausgabe_samples: AtomicU64::new(0),
            kanaele: AtomicU32::new(0),
            rate: AtomicU32::new(0),
        }
    }
}
#[derive(Debug, Clone, Copy, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReglerBlock {
    pub stream_generation: u64,
    pub herzschlag: u64,
    pub eintritt_ns: u64,
    pub ende_ns: u64,
    pub ausgabe_samples: u64,
    pub kanaele: u32,
    pub rate: u32,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub enum ReglerEnde {
    Offen,
    Angewendet,
    Ersetzt,
    Abgewiesen,
}
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReglerZeile {
    pub quittung: ReglerQuittung,
    pub anforderung: u64,
    pub ende: ReglerEnde,
    pub nachfolger: u64,
    pub terminal_ns: u64,
    pub callback_stream: u64,
    pub ordnungsnummer: u64,
    pub herzschlag: u64,
    pub frames: u32,
    pub rate: u32,
}
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReglerBericht {
    pub aktiv: bool,
    pub gestartet: bool,
    pub besitzer: u32,
    pub abgebrochen: bool,
    pub stream_generation: u64,
    pub versuche: u64,
    pub messluecken: u64,
    pub fehler_vor_annahme: u64,
    pub zeilen: Vec<ReglerZeile>,
    pub block_versuche: u64,
    pub block_luecken: u64,
    pub bloecke: Vec<ReglerBlock>,
}
pub(crate) struct ReglerMessung {
    aktiv: AtomicBool,
    gestartet: AtomicBool,
    besitzer: AtomicU32,
    abgebrochen: AtomicBool,
    stream: AtomicU64,
    versuche: AtomicU64,
    luecken: AtomicU64,
    fehler: AtomicU64,
    zeilen: Box<[Zeile]>,
    block_versuche: AtomicU64,
    block_luecken: AtomicU64,
    bloecke: Box<[Blockplatz]>,
    produkt: Box<super::reglerprodukt::ReglerProdukt>,
}
impl ReglerMessung {
    #[cfg(test)]
    pub(crate) const fn zeilen_payload_bytes() -> usize {
        MESSPLAETZE * std::mem::size_of::<Zeile>()
    }
    #[cfg(test)]
    pub(crate) const fn objekt_payload_bytes() -> usize {
        Self::zeilen_payload_bytes()
            + Self::bloecke_payload_bytes()
            + super::reglerprodukt::ReglerProdukt::payload_bytes()
            + std::mem::size_of::<Self>()
    }

    #[cfg(test)]
    pub(crate) const fn bloecke_payload_bytes() -> usize {
        MESSPLAETZE * std::mem::size_of::<Blockplatz>()
    }

    /// Nur im Steuerkonstruktor: alle Zeilen vollstaendig initialisiert/erstberuehrt.
    pub(super) fn neu() -> Self {
        Self {
            aktiv: AtomicBool::new(false),
            gestartet: AtomicBool::new(false),
            besitzer: AtomicU32::new(0),
            abgebrochen: AtomicBool::new(false),
            stream: AtomicU64::new(0),
            versuche: AtomicU64::new(0),
            luecken: AtomicU64::new(0),
            fehler: AtomicU64::new(0),
            zeilen: (0..MESSPLAETZE)
                .map(|_| Zeile::neu())
                .collect::<Vec<_>>()
                .into_boxed_slice(),
            block_versuche: AtomicU64::new(0),
            block_luecken: AtomicU64::new(0),
            bloecke: (0..MESSPLAETZE)
                .map(|_| Blockplatz::neu())
                .collect::<Vec<_>>()
                .into_boxed_slice(),
            produkt: Box::new(super::reglerprodukt::ReglerProdukt::neu()),
        }
    }
    /// Aufrufer haelt bestehenden Sendermutex. Kein Reset; zweiter Start wird abgewiesen.
    #[cfg(test)]
    pub(super) fn beginnen(&self, stream: u64) -> bool {
        self.beginnen_mit_besitzer(stream, 0)
    }
    pub(super) fn beginnen_mit_besitzer(&self, stream: u64, besitzer: u32) -> bool {
        if stream == 0 || self.gestartet.load(Ordering::Acquire) {
            return false;
        }
        self.stream.store(stream, Ordering::Relaxed);
        self.besitzer.store(besitzer, Ordering::Relaxed);
        self.aktiv.store(true, Ordering::Release);
        self.gestartet.store(true, Ordering::Release);
        true
    }
    pub(super) fn beenden(&self) {
        self.aktiv.store(false, Ordering::Release);
    }
    pub(super) fn gehoert(&self, stream: u64, sitzung: u32) -> bool {
        self.gestartet.load(Ordering::Acquire)
            && sitzung > 0
            && self.stream.load(Ordering::Acquire) == stream
            && self.besitzer.load(Ordering::Acquire) == sitzung
    }
    pub(super) fn abbrechen(&self, sitzung: u32) {
        if sitzung > 0
            && self.besitzer.load(Ordering::Acquire) == sitzung
            && self.gestartet.load(Ordering::Acquire)
        {
            self.abgebrochen.store(true, Ordering::Relaxed);
            self.beenden();
        }
    }
    /// Nur unter Sendermutex, vor jedem sichtbaren Nutzlastpush.
    #[cfg(test)]
    pub(super) fn vormerken(
        &self,
        schluessel: u32,
        anforderung: u64,
        ns: u64,
    ) -> Option<ReglerMarke> {
        self.vormerken_mit_own(schluessel, anforderung, ns, None)
    }
    pub(super) fn vormerken_mit_own(
        &self,
        schluessel: u32,
        anforderung: u64,
        ns: u64,
        own: Option<(u32, u32)>,
    ) -> Option<ReglerMarke> {
        if !self.aktiv.load(Ordering::Acquire) {
            return None;
        }
        let i = self.versuche.fetch_add(1, Ordering::Relaxed);
        let Some(z) = usize::try_from(i).ok().and_then(|n| self.zeilen.get(n)) else {
            self.luecken.fetch_add(1, Ordering::Relaxed);
            return None;
        };
        z.schluessel.store(schluessel, Ordering::Relaxed);
        z.sitzung
            .store(own.map_or(0, |(s, _)| s), Ordering::Relaxed);
        z.auftrag
            .store(own.map_or(0, |(_, id)| id), Ordering::Relaxed);
        z.anforderung.store(anforderung, Ordering::Relaxed);
        z.annahme_ns.store(ns, Ordering::Relaxed);
        z.zustand.store(OFFEN, Ordering::Release);
        Some(ReglerMarke(i as u32))
    }
    pub(super) fn produkt_vormerken(
        &self,
        stream: u64,
        sitzung: u32,
        id: u32,
        schluessel: u32,
        ns: u64,
    ) -> Option<ReglerMarke> {
        // Ein konkurrierender Produktauftrag gehört nicht zum endlichen Own-Messcohort.
        if self.aktiv.load(Ordering::Acquire) {
            self.luecken.fetch_add(1, Ordering::Relaxed);
        }
        self.produkt.vormerken(stream, sitzung, id, schluessel, ns)
    }
    pub(super) fn produkt_hole(
        &self,
        stream: u64,
        sitzung: u32,
    ) -> Vec<super::reglerprodukt::ReglerProduktZeile> {
        self.produkt.hole(stream, sitzung)
    }
    pub(super) fn produkt_verbindung_ende(&self, sitzung: u32) {
        self.produkt.verbindung_ende(sitzung);
    }
    pub(super) fn quittung(&self, m: ReglerMarke) -> Option<ReglerQuittung> {
        if m.ist_produkt() {
            return self.produkt.quittung(m);
        }
        let z = self.zeilen.get(m.0 as usize)?;
        if z.zustand.load(Ordering::Acquire) == 0 {
            return None;
        }
        Some(ReglerQuittung {
            nummer: u64::from(m.0) + 1,
            stream_generation: self.stream.load(Ordering::Acquire),
            annahme_ns: z.annahme_ns.load(Ordering::Relaxed),
            schluessel: z.schluessel.load(Ordering::Relaxed),
            sitzung: z.sitzung.load(Ordering::Relaxed),
            auftrag: z.auftrag.load(Ordering::Relaxed),
        })
    }
    fn terminal(&self, m: ReglerMarke, ende: u32, ns: u64, nachfolger: u64) {
        if m.ist_produkt() {
            self.produkt.terminal(m, ende == ERSETZT, ns, nachfolger);
            return;
        }
        let Some(z) = self.zeilen.get(m.0 as usize) else {
            self.luecken.fetch_add(1, Ordering::Relaxed);
            return;
        };
        if z.zustand.load(Ordering::Acquire) != OFFEN {
            self.luecken.fetch_add(1, Ordering::Relaxed);
            return;
        }
        z.nachfolger.store(nachfolger, Ordering::Relaxed);
        z.terminal_ns.store(ns, Ordering::Relaxed);
        z.zustand.store(ende, Ordering::Release);
    }
    pub(super) fn ersetzt(&self, alt: ReglerMarke, neu: Option<ReglerMarke>, ns: u64) {
        if alt.ist_produkt() {
            let nachfolger = neu
                .filter(|m| m.ist_produkt())
                .and_then(|m| self.quittung(m))
                .map_or(0, |q| q.nummer);
            self.produkt.terminal(alt, true, ns, nachfolger);
            return;
        }
        let nachfolger = neu.map_or(0, |m| u64::from(m.0) + 1);
        if neu.is_none() {
            self.luecken.fetch_add(1, Ordering::Relaxed);
        }
        self.terminal(alt, ERSETZT, ns, nachfolger);
    }
    pub(super) fn abgewiesen(&self, m: ReglerMarke, ns: u64) {
        self.terminal(m, ABGEWIESEN, ns, 0);
    }
    pub(super) fn fehler_vor_annahme(&self) {
        if self.aktiv.load(Ordering::Acquire) {
            self.fehler.fetch_add(1, Ordering::Relaxed);
        }
    }
    /// Nur nach echter Anwendung und finalem PCM-/Mess-/Stummblock. Kein Heap/Lock.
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
        if m.ist_produkt() {
            self.produkt
                .angewendet(m, nummer, ns, stream, hb, frames, rate);
            return;
        }
        let Some(z) = self.zeilen.get(m.0 as usize) else {
            self.luecken.fetch_add(1, Ordering::Relaxed);
            return;
        };
        if z.zustand.load(Ordering::Acquire) != OFFEN {
            self.luecken.fetch_add(1, Ordering::Relaxed);
            return;
        }
        z.ordnungsnummer.store(nummer, Ordering::Relaxed);
        z.callback_stream.store(stream, Ordering::Relaxed);
        z.herzschlag.store(hb, Ordering::Relaxed);
        z.frames.store(frames, Ordering::Relaxed);
        z.rate.store(rate, Ordering::Relaxed);
        z.terminal_ns.store(ns, Ordering::Relaxed);
        z.zustand.store(ANGEWENDET, Ordering::Release);
    }
    /// Nur Callback, nach PCM und vor den angewendeten Zeilen desselben Blocks.
    /// Unabhaengig von ReglerZeile: Samplezahl aus fuelle-Slice, Kanaele/Rate aus Konstruktor.
    pub(super) fn block_fertig(&self, block: ReglerBlock) {
        let i = self.block_versuche.fetch_add(1, Ordering::Relaxed);
        let Some(z) = usize::try_from(i).ok().and_then(|n| self.bloecke.get(n)) else {
            self.block_luecken.fetch_add(1, Ordering::Relaxed);
            return;
        };
        if z.fertig.load(Ordering::Acquire) {
            self.block_luecken.fetch_add(1, Ordering::Relaxed);
            return;
        }
        z.stream.store(block.stream_generation, Ordering::Relaxed);
        z.herzschlag.store(block.herzschlag, Ordering::Relaxed);
        z.eintritt_ns.store(block.eintritt_ns, Ordering::Relaxed);
        z.ende_ns.store(block.ende_ns, Ordering::Relaxed);
        z.ausgabe_samples
            .store(block.ausgabe_samples, Ordering::Relaxed);
        z.kanaele.store(block.kanaele, Ordering::Relaxed);
        z.rate.store(block.rate, Ordering::Relaxed);
        z.fertig.store(true, Ordering::Release);
    }
    /// Nur steuerseitig. Offene Zeilen bleiben offen; sie werden nicht nullbestaetigt.
    pub(super) fn lies(&self) -> ReglerBericht {
        // Status vor den Zaehlern aufnehmen. Ein aktives Teilsnapshot darf nicht
        // durch gleichzeitiges beenden() am Ende scheinbar vollstaendig werden.
        let gestartet = self.gestartet.load(Ordering::Acquire);
        let aktiv = self.aktiv.load(Ordering::Acquire);
        let stream = self.stream.load(Ordering::Acquire);
        let versuche = self.versuche.load(Ordering::Acquire);
        let zeilen = self
            .zeilen
            .iter()
            .take(usize::try_from(versuche).unwrap_or(usize::MAX))
            .enumerate()
            .filter_map(|(i, z)| {
                let ende = match z.zustand.load(Ordering::Acquire) {
                    OFFEN => ReglerEnde::Offen,
                    ANGEWENDET => ReglerEnde::Angewendet,
                    ERSETZT => ReglerEnde::Ersetzt,
                    ABGEWIESEN => ReglerEnde::Abgewiesen,
                    _ => return None,
                };
                Some(ReglerZeile {
                    quittung: ReglerQuittung {
                        nummer: i as u64 + 1,
                        stream_generation: stream,
                        annahme_ns: z.annahme_ns.load(Ordering::Relaxed),
                        schluessel: z.schluessel.load(Ordering::Relaxed),
                        sitzung: z.sitzung.load(Ordering::Relaxed),
                        auftrag: z.auftrag.load(Ordering::Relaxed),
                    },
                    anforderung: z.anforderung.load(Ordering::Relaxed),
                    ende,
                    nachfolger: z.nachfolger.load(Ordering::Relaxed),
                    terminal_ns: z.terminal_ns.load(Ordering::Relaxed),
                    callback_stream: z.callback_stream.load(Ordering::Relaxed),
                    ordnungsnummer: z.ordnungsnummer.load(Ordering::Relaxed),
                    herzschlag: z.herzschlag.load(Ordering::Relaxed),
                    frames: z.frames.load(Ordering::Relaxed),
                    rate: z.rate.load(Ordering::Relaxed),
                })
            })
            .collect();
        // Nach terminalen Zeilen lesen: Acquire einer Anwendung umfasst den vorherigen Blockpublish.
        let block_versuche = self.block_versuche.load(Ordering::Acquire);
        let bloecke = self
            .bloecke
            .iter()
            .take(usize::try_from(block_versuche).unwrap_or(usize::MAX))
            .filter_map(|z| {
                if !z.fertig.load(Ordering::Acquire) {
                    return None;
                }
                Some(ReglerBlock {
                    stream_generation: z.stream.load(Ordering::Relaxed),
                    herzschlag: z.herzschlag.load(Ordering::Relaxed),
                    eintritt_ns: z.eintritt_ns.load(Ordering::Relaxed),
                    ende_ns: z.ende_ns.load(Ordering::Relaxed),
                    ausgabe_samples: z.ausgabe_samples.load(Ordering::Relaxed),
                    kanaele: z.kanaele.load(Ordering::Relaxed),
                    rate: z.rate.load(Ordering::Relaxed),
                })
            })
            .collect();
        ReglerBericht {
            block_versuche,
            block_luecken: self.block_luecken.load(Ordering::Acquire),
            bloecke,
            aktiv,
            gestartet,
            besitzer: self.besitzer.load(Ordering::Acquire),
            abgebrochen: self.abgebrochen.load(Ordering::Acquire),
            stream_generation: stream,
            versuche,
            messluecken: self.luecken.load(Ordering::Acquire),
            fehler_vor_annahme: self.fehler.load(Ordering::Acquire),
            zeilen,
        }
    }
}
const _: () = assert!(std::mem::size_of::<Zeile>() <= 96);
const _: () = assert!(std::mem::size_of::<Blockplatz>() <= 64);
const _: () = assert!(std::mem::size_of::<ReglerMessung>() <= 128);
const _: () = assert!(std::mem::size_of::<Option<ReglerMarke>>() <= 8);

#[cfg(test)]
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct ReglerAbnahme {
    pub angewendet: usize,
    pub ersetzt: usize,
    pub abgewiesen: usize,
    pub p99_perioden: f64,
}
impl ReglerBericht {
    /// Steuerseitiges vollstaendiges Orakel. OwnBelege stammen ausschliesslich
    /// aus sende_regler_mit_beleg, nicht aus globalem Status-/Transport-MAX.
    #[cfg(test)]
    pub(crate) fn abnahme(
        &self,
        stream: u64,
        profil_rate: u32,
        profil_kanaele: u32,
        own: &[(bool, ReglerQuittung)],
    ) -> Result<ReglerAbnahme, &'static str> {
        if self.abgebrochen
            || !self.gestartet
            || self.aktiv
            || stream == 0
            || self.stream_generation != stream
        {
            return Err("Fenster/Stream nicht abgeschlossen");
        }
        if self.messluecken != 0
            || self.fehler_vor_annahme != 0
            || self.versuche != self.zeilen.len() as u64
            || own.len() != self.zeilen.len()
        {
            return Err("Messluecke oder fehlender OwnBeleg");
        }
        if profil_rate == 0
            || profil_kanaele == 0
            || self.block_luecken != 0
            || self.block_versuche != self.bloecke.len() as u64
            || self.bloecke.is_empty()
        {
            return Err("Fehlender unabhaengiger Callbackblock oder Profil");
        }
        let mut bloecke = std::collections::BTreeMap::new();
        let mut verwendete_bloecke = std::collections::BTreeSet::new();
        let mut vorher_hb = 0;
        let mut vorher_ende = 0;
        for b in &self.bloecke {
            if b.stream_generation != stream
                || b.herzschlag <= vorher_hb
                || b.eintritt_ns == 0
                || b.ende_ns < b.eintritt_ns
                || b.eintritt_ns < vorher_ende
                || b.kanaele != profil_kanaele
                || b.rate != profil_rate
                || b.ausgabe_samples == 0
                || !b.ausgabe_samples.is_multiple_of(u64::from(b.kanaele))
                || b.ausgabe_samples / u64::from(b.kanaele) > u64::from(u32::MAX)
                || bloecke.insert(b.herzschlag, b).is_some()
            {
                return Err("Fremder/inkohaerenter Callbackblock");
            }
            vorher_hb = b.herzschlag;
            vorher_ende = b.ende_ns;
        }
        let mut own = own.to_vec();
        own.sort_by_key(|(_, q)| q.nummer);
        let mut perioden = Vec::new();
        let mut ersetzt = 0;
        let mut abgewiesen = 0;
        for (i, (z, (angenommen, q))) in self.zeilen.iter().zip(&own).enumerate() {
            if (self.besitzer > 0 && q.sitzung != self.besitzer)
                || *q != z.quittung
                || q.nummer != i as u64 + 1
                || q.stream_generation != stream
            {
                return Err("Fremder/duplizierter Annahmebeleg");
            }
            match z.ende {
                ReglerEnde::Offen => return Err("Angenommener Auftrag noch offen"),
                ReglerEnde::Abgewiesen => {
                    if *angenommen || z.terminal_ns < q.annahme_ns {
                        return Err("Ablehnung passt nicht zur eigenen Antwort");
                    }
                    abgewiesen += 1;
                }
                ReglerEnde::Ersetzt => {
                    if !*angenommen || z.terminal_ns < q.annahme_ns || z.nachfolger <= q.nummer {
                        return Err("Ersetzung ungueltig");
                    }
                    let Some(neu) = self
                        .zeilen
                        .iter()
                        .find(|n| n.quittung.nummer == z.nachfolger)
                    else {
                        return Err("Ersetzungsnachfolger fehlt");
                    };
                    if neu.quittung.schluessel != q.schluessel || neu.ende == ReglerEnde::Abgewiesen
                    {
                        return Err("Falscher/abgewiesener Nachfolger");
                    }
                    ersetzt += 1;
                }
                ReglerEnde::Angewendet => {
                    if !*angenommen
                        || z.callback_stream != stream
                        || z.ordnungsnummer == 0
                        || z.herzschlag == 0
                        || z.frames == 0
                        || z.rate == 0
                        || z.terminal_ns < q.annahme_ns
                    {
                        return Err("Keine eigene qualifizierte Callbackanwendung");
                    }
                    let Some(block) = bloecke.get(&z.herzschlag) else {
                        return Err("Callbackblock zur Zeile fehlt");
                    };
                    let echte_frames = block.ausgabe_samples / u64::from(block.kanaele);
                    if z.terminal_ns != block.ende_ns
                        || u64::from(z.frames) != echte_frames
                        || z.rate != block.rate
                    {
                        return Err("Reglerzeile widerspricht unabhaengigem Block/Profil");
                    }
                    verwendete_bloecke.insert(z.herzschlag);
                    let periode = f64::from(z.frames) * 1_000_000_000.0 / f64::from(z.rate);
                    perioden.push((z.terminal_ns - q.annahme_ns) as f64 / periode);
                }
            }
        }
        if verwendete_bloecke.len() != bloecke.len() {
            return Err("Ungebundener Callbackblock");
        }
        if perioden.is_empty() {
            return Err("Keine angewendeten normalen Regler");
        }
        perioden.sort_by(f64::total_cmp);
        // Explizite nearest-rank Definition: ceil(.99*N), keine interpolierte Grenze.
        let rank = (99 * perioden.len()).div_ceil(100) - 1;
        let p99 = perioden[rank];
        if p99 > 2.0 {
            return Err("Regler-p99 groesser als zwei echte Perioden");
        }
        Ok(ReglerAbnahme {
            angewendet: perioden.len(),
            ersetzt,
            abgewiesen,
            p99_perioden: p99,
        })
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[allow(clippy::too_many_arguments)]
    fn markiere_testblock(
        m: &ReglerMessung,
        mark: ReglerMarke,
        nummer: u64,
        ns: u64,
        stream: u64,
        hb: u64,
        frames: u32,
        rate: u32,
    ) {
        // Synthetisches Orakelfixture, kein echter Stream- oder Latenznachweis.
        m.block_fertig(ReglerBlock {
            stream_generation: stream,
            herzschlag: hb,
            eintritt_ns: ns.saturating_sub(1),
            ende_ns: ns,
            ausgabe_samples: u64::from(frames) * 2,
            kanaele: 2,
            rate,
        });
        m.angewendet(mark, nummer, ns, stream, hb, frames, rate);
    }

    #[test]
    fn product_im_aktiven_fenster_verschweigt_keinen_fremden_cohort() {
        let m = ReglerMessung::neu();
        assert!(m.beginnen_mit_besitzer(7, 81));
        assert!(m.produkt_vormerken(7, 82, 101, 1, 100).is_some());
        m.beenden();
        assert_eq!(m.lies().messluecken, 1);
        assert!(m.lies().abnahme(7, 48_000, 2, &[]).is_err());
    }

    #[test]
    fn messfenster_hat_festen_payload_und_copy_metadaten() {
        assert!(ReglerMessung::zeilen_payload_bytes() <= MESSPLAETZE * 96);
        assert!(ReglerMessung::bloecke_payload_bytes() <= MESSPLAETZE * 64);
        crate::haufenzaehler::nullen();
        let messung = ReglerMessung::neu();
        let heap = crate::haufenzaehler::gezaehlt();
        let rufe = crate::haufenzaehler::rufe();
        assert_eq!(
            heap,
            (ReglerMessung::zeilen_payload_bytes()
                + ReglerMessung::bloecke_payload_bytes()
                + super::super::reglerprodukt::ReglerProdukt::payload_bytes()) as u64
        );
        assert_eq!(rufe, 4);
        assert_eq!(messung.zeilen.len(), MESSPLAETZE);
        assert_eq!(messung.bloecke.len(), MESSPLAETZE);
        println!(
            "blockslot={} blockpayload={} blockcopy={}",
            std::mem::size_of::<Blockplatz>(),
            ReglerMessung::bloecke_payload_bytes(),
            std::mem::size_of::<ReglerBlock>()
        );
        assert!(!std::mem::needs_drop::<ReglerMarke>());
        println!(
            "zeile={} messobjekt={} elementpayload={} own={} berichtzeile={} optionmarke={}",
            std::mem::size_of::<Zeile>(),
            std::mem::size_of::<ReglerMessung>(),
            ReglerMessung::objekt_payload_bytes(),
            std::mem::size_of::<ReglerQuittung>(),
            std::mem::size_of::<ReglerZeile>(),
            std::mem::size_of::<Option<ReglerMarke>>()
        );
    }
    #[test]
    fn oracle_bindet_own_stream_perioden_und_vollstaendige_zeilen() {
        let m = ReglerMessung::neu();
        assert!(m.beginnen(7));
        let mark = m.vormerken(2, 41, 100).unwrap();
        let q = m.quittung(mark).unwrap();
        // Reines Messdatenorakel, keine native/Callback-Latenzbehauptung.
        markiere_testblock(&m, mark, 9, 20_000_100, 7, 2, 480, 48_000);
        m.beenden();
        let r = m.lies();
        assert_eq!(
            r.abnahme(7, 48_000, 2, &[(true, q)]).unwrap().p99_perioden,
            2.0
        );
        assert!(r.abnahme(8, 48_000, 2, &[(true, q)]).is_err());
        assert!(r.abnahme(7, 48_000, 2, &[]).is_err());
        let mut fremd = q;
        fremd.nummer += 1;
        assert!(r.abnahme(7, 48_000, 2, &[(true, fremd)]).is_err());
        let mut rot = m.lies();
        rot.zeilen[0].terminal_ns += 1;
        assert!(rot.abnahme(7, 48_000, 2, &[(true, q)]).is_err());
        let mut rot = m.lies();
        rot.messluecken = 1;
        assert!(rot.abnahme(7, 48_000, 2, &[(true, q)]).is_err());
        let mut rot = m.lies();
        rot.zeilen[0].frames = 0;
        assert!(rot.abnahme(7, 48_000, 2, &[(true, q)]).is_err());
        let mut rot = m.lies();
        rot.zeilen[0].rate = 96_000;
        assert!(rot.abnahme(7, 48_000, 2, &[(true, q)]).is_err());
        let mut rot = m.lies();
        rot.aktiv = true;
        assert!(rot.abnahme(7, 48_000, 2, &[(true, q)]).is_err());
        let mut rot = m.lies();
        rot.gestartet = false;
        assert!(rot.abnahme(7, 48_000, 2, &[(true, q)]).is_err());
        let mut rot = m.lies();
        rot.zeilen[0].callback_stream = 8;
        assert!(rot.abnahme(7, 48_000, 2, &[(true, q)]).is_err());
        let mut rot = m.lies();
        rot.zeilen[0].ende = ReglerEnde::Offen;
        assert!(rot.abnahme(7, 48_000, 2, &[(true, q)]).is_err());
        let mut rot = m.lies();
        rot.zeilen[0].ordnungsnummer = 0;
        assert!(rot.abnahme(7, 48_000, 2, &[(true, q)]).is_err());
    }

    #[test]
    fn ersetzt_und_abgewiesen_sind_keine_callbackanwendung() {
        let m = ReglerMessung::neu();
        assert!(m.beginnen(7));
        assert!(!m.beginnen(8));
        let a = m.vormerken(2, 41, 100).unwrap();
        let b = m.vormerken(2, 42, 200).unwrap();
        m.ersetzt(a, Some(b), 200);
        m.abgewiesen(b, 220);
        m.beenden();
        let r = m.lies();
        assert_eq!(r.versuche, 2);
        assert_eq!(r.zeilen[0].ende, ReglerEnde::Ersetzt);
        assert_eq!(r.zeilen[0].nachfolger, 2);
        assert_eq!(r.zeilen[1].ende, ReglerEnde::Abgewiesen);
        assert!(
            r.zeilen
                .iter()
                .all(|z| z.frames == 0 && z.callback_stream == 0)
        );
    }
    #[test]
    fn volle_messung_ueberschreibt_keinen_eigenen_beleg() {
        let m = ReglerMessung::neu();
        assert!(m.beginnen(7));
        for n in 0..MESSPLAETZE {
            assert!(m.vormerken(1, n as u64, 100 + n as u64).is_some());
        }
        assert!(m.vormerken(1, 99999, 99999).is_none());
        m.beenden();
        let r = m.lies();
        assert_eq!(r.versuche, MESSPLAETZE as u64 + 1);
        assert_eq!(r.messluecken, 1);
        assert_eq!(r.zeilen.len(), MESSPLAETZE);
        assert_eq!(r.zeilen[0].quittung.annahme_ns, 100);
        assert_eq!(r.zeilen.last().unwrap().anforderung, MESSPLAETZE as u64 - 1);
    }

    #[test]
    fn own_fremde_sitzung_und_abriss_nach_end_sind_ungueltig() {
        let m = ReglerMessung::neu();
        assert!(m.beginnen_mit_besitzer(7, 81));
        let mark = m.vormerken_mit_own(1, 1, 100, Some((81, 123))).unwrap();
        let q = m.quittung(mark).unwrap();
        markiere_testblock(&m, mark, 1, 101, 7, 1, 480, 48_000);
        m.beenden();
        assert!(m.lies().abnahme(7, 48_000, 2, &[(true, q)]).is_ok());
        let mut falsch = m.lies();
        falsch.zeilen[0].quittung.sitzung = 82;
        let own = falsch.zeilen[0].quittung;
        assert!(falsch.abnahme(7, 48_000, 2, &[(true, own)]).is_err());
        m.abbrechen(82);
        assert!(!m.lies().abgebrochen);
        m.abbrechen(81);
        assert!(m.lies().abnahme(7, 48_000, 2, &[(true, q)]).is_err());
        assert!(
            !m.beginnen_mit_besitzer(8, 81),
            "Kein Wiederverwenden alter Slots nach End/Abriss"
        );
    }
    #[test]
    fn perioden_oracle_bindet_guenstige_und_unguenstige_werte_an_variable_echte_bloecke() {
        let m = ReglerMessung::neu();
        assert!(m.beginnen_mit_besitzer(7, 81));
        let a = m.vormerken_mit_own(1, 1, 100, Some((81, 101))).unwrap();
        let qa = m.quittung(a).unwrap();
        let b = m
            .vormerken_mit_own(2, 2, 21_000_000, Some((81, 102)))
            .unwrap();
        let qb = m.quittung(b).unwrap();
        markiere_testblock(&m, a, 1, 20_000_100, 7, 5, 480, 48_000);
        markiere_testblock(&m, b, 2, 26_333_333, 7, 8, 128, 48_000);
        m.beenden();
        let own = [(true, qa), (true, qb)];
        assert!(
            m.lies().abnahme(7, 48_000, 2, &own).is_ok(),
            "variable480/128Frames; Herzschlagluecken fuer unmarkierte Bloecke bleiben zulaessig"
        );
        type ReglerMutation = fn(&mut ReglerBericht);
        let mutanten: [(&str, ReglerMutation); 14] = [
            ("guenstigeFrames960", |r| r.zeilen[0].frames = 960),
            ("unguenstigeFrames240", |r| r.zeilen[0].frames = 240),
            ("guenstigeRate24000", |r| r.zeilen[0].rate = 24_000),
            ("unguenstigeRate96000", |r| r.zeilen[0].rate = 96_000),
            ("erfundeneRateAuchImBlock", |r| {
                r.zeilen[0].rate = 24_000;
                r.bloecke[0].rate = 24_000;
            }),
            ("fremderBlockStream", |r| r.bloecke[0].stream_generation = 8),
            ("fremderZeilenStream", |r| r.zeilen[0].callback_stream = 8),
            ("fehlenderHerzschlag", |r| r.zeilen[0].herzschlag = 7),
            ("HerzschlagDesAnderenBlocks", |r| r.zeilen[0].herzschlag = 8),
            ("PufferwechselFalsch480", |r| r.zeilen[1].frames = 480),
            ("duplizierterBlock", |r| r.bloecke[1].herzschlag = 5),
            ("fehlenderBlock", |r| {
                r.bloecke.pop();
                r.block_versuche -= 1;
            }),
            ("angebrochenesKanalpaar", |r| {
                r.bloecke[0].ausgabe_samples += 1
            }),
            ("BlockledgerUeberlauf", |r| r.block_luecken = 1),
        ];
        for (name, mutieren) in mutanten {
            let mut r = m.lies();
            mutieren(&mut r);
            assert!(r.abnahme(7, 48_000, 2, &own).is_err(), "{name}");
        }
        assert!(
            m.lies().abnahme(7, 24_000, 2, &own).is_err(),
            "externes Profil muss dieselbe Rate tragen"
        );
        assert!(
            m.lies().abnahme(7, 48_000, 4, &own).is_err(),
            "externes Profil muss dieselben Geraetekanaele tragen"
        );
    }
    #[test]
    fn blockledger_ist_im_callback_begrenzt_und_ueberschreibt_keinen_beleg() {
        let m = ReglerMessung::neu();
        assert!(m.beginnen(7));
        crate::haufenzaehler::nullen();
        for i in 0..MESSPLAETZE + 1 {
            let n = i as u64 + 1;
            m.block_fertig(ReglerBlock {
                stream_generation: 7,
                herzschlag: n,
                eintritt_ns: n * 2,
                ende_ns: n * 2 + 1,
                ausgabe_samples: 960,
                kanaele: 2,
                rate: 48_000,
            });
        }
        assert_eq!(crate::haufenzaehler::rufe(), 0);
        assert_eq!(crate::haufenzaehler::freigegeben(), 0);
        m.beenden();
        let r = m.lies();
        assert_eq!(r.block_versuche, MESSPLAETZE as u64 + 1);
        assert_eq!(r.block_luecken, 1);
        assert_eq!(r.bloecke.len(), MESSPLAETZE);
        assert_eq!(r.bloecke[0].herzschlag, 1);
        assert_eq!(r.bloecke.last().unwrap().herzschlag, MESSPLAETZE as u64);
        assert!(r.abnahme(7, 48_000, 2, &[]).is_err());
    }
}
