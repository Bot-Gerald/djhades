//! Aufbau/Writer/Mutex nur Steuerpfad. Audio: Copy, feste Puffer, SPSC.
use super::herkunft::{MasterHerkunftWeg, SchnittMetadaten};
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicU64, Ordering};

const BLOCK: usize = 32768;
const SEGMENTE: usize = 8192;
const MASTER: usize = super::master::MAX_LOOKAHEAD_FRAMES;
const MAX_JSON: usize = 12 * 1024 * 1024;
pub(super) const NEUSTART: u32 = 1;
pub(super) const HARTER_ANLASS: u32 = 2;

#[repr(u32)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) enum Art {
    Rein,
    Material,
    Versatz,
    Stille,
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct BlendMetadaten {
    pub neu_frame: u64,
    pub alt_frame: u64,
    pub beginn_frame: u64,
    pub anker_neu_frame: u64,
    pub neu_epoche: u32,
    pub alt_epoche: u32,
    pub art: Art,
    pub flags: u32,
    pub glaetter: [u32; 3],
    pub rest: [u32; 2],
    pub versatz: [u32; 2],
}
impl BlendMetadaten {
    fn stille() -> Self {
        Self {
            neu_frame: 0,
            alt_frame: 0,
            beginn_frame: 0,
            anker_neu_frame: 0,
            neu_epoche: 0,
            alt_epoche: 0,
            art: Art::Stille,
            flags: 0,
            glaetter: [0; 3],
            rest: [0; 2],
            versatz: [0; 2],
        }
    }
}
#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Frame {
    pub schnitt: Option<SchnittMetadaten>,
    pub blende: BlendMetadaten,
}
impl Frame {
    pub fn stille() -> Self {
        Self {
            schnitt: None,
            blende: BlendMetadaten::stille(),
        }
    }
    // Nur beim Abschluss, nicht im Callback. Ungueltige Bits sind kein Beleg.
    fn gueltig(self) -> bool {
        self.blende
            .glaetter
            .iter()
            .chain(self.blende.rest.iter())
            .chain(self.blende.versatz.iter())
            .all(|&b| f32::from_bits(b).is_finite())
            && self.schnitt.is_none_or(|s| {
                s.huelle
                    .iter()
                    .chain(s.master.iter())
                    .all(|&b| f32::from_bits(b).is_finite())
            })
            && (self.blende.art == Art::Stille) == self.schnitt.is_none()
    }
    fn pegel(self) -> [u32; 3] {
        let p = self
            .schnitt
            .map(|m| [m.huelle[0], m.master[0]])
            .unwrap_or([0; 2]);
        [self.blende.glaetter[0], p[0], p[1]]
    }
    // Lokale Kopien, keine Bewegung eines Audiozustands. Maximal drei
    // vorhandene Glaetter-Schritte und feste Vergleiche; kein Heap/Lock/I/O.
    fn folgt(self, start: Self, frames: u64, ende: [u32; 3]) -> bool {
        let mut soll = start;
        if start.blende.art != Art::Stille {
            let Some(n) = start.blende.neu_frame.checked_add(frames) else {
                return false;
            };
            soll.blende.neu_frame = n;
        }
        if start.blende.art == Art::Material {
            let Some(n) = start.blende.alt_frame.checked_add(frames) else {
                return false;
            };
            soll.blende.alt_frame = n;
        }
        soll.blende.flags &= !(NEUSTART | HARTER_ANLASS);
        if matches!(start.blende.art, Art::Material | Art::Versatz) {
            let mut g = start.blende.glaetter;
            g[0] = ende[0];
            soll.blende.glaetter = super::dsp::Glaetter::beleg_naechster(g);
        }
        match (self.schnitt, start.schnitt) {
            (Some(m), Some(b)) if m.folgt(b, [ende[1], ende[2]]) => soll.schnitt = Some(m),
            (None, None) => {}
            _ => return false,
        }
        self == soll
    }
}
#[derive(Debug, Clone, Copy, serde::Serialize)]
#[serde(rename_all = "camelCase")]
struct Segment {
    take: u64,
    aufnahme_ab: u64,
    frames: u64,
    frame: Option<Frame>,
    ende: [u32; 3],
}
#[derive(Debug)]
pub(super) struct Kontrolle {
    rx: Mutex<rtrb::Consumer<Segment>>,
    angenommen: AtomicU64,
    unbekannt: AtomicU64,
    verloren: AtomicU64,
}
#[derive(Debug)]
pub(super) struct Audio {
    tx: rtrb::Producer<Segment>,
    block: Box<[Option<Frame>]>,
    master: [Option<Frame>; MASTER],
    block_frames: usize,
    take: u64,
    angenommen: u64,
    unbekannt: u64,
    verloren: u64,
}
pub(super) fn baue() -> (Kontrolle, Audio) {
    let (mut tx, mut rx) = rtrb::RingBuffer::new(SEGMENTE);
    let leer = Segment {
        take: 0,
        aufnahme_ab: 0,
        frames: 0,
        frame: None,
        ende: [0; 3],
    };
    for _ in 0..SEGMENTE {
        let _ = tx.push(leer);
    }
    while rx.pop().is_ok() {}
    let mut block = vec![None; BLOCK].into_boxed_slice();
    // Vor dem Stream jede Payloadseite wirklich beschreiben. black_box
    // verhindert, dass der Uebersetzer den vorgezogenen First-touch entfernt.
    for slot in block.iter_mut() {
        *std::hint::black_box(slot) = Some(Frame::stille());
    }
    block.fill(None);
    (
        Kontrolle {
            rx: Mutex::new(rx),
            angenommen: AtomicU64::new(0),
            unbekannt: AtomicU64::new(0),
            verloren: AtomicU64::new(0),
        },
        Audio {
            tx,
            block,
            master: [Some(Frame::stille()); MASTER],
            block_frames: 0,
            take: 0,
            angenommen: 0,
            unbekannt: 0,
            verloren: 0,
        },
    )
}
impl Audio {
    pub fn beginne_block(&mut self, frames: usize) {
        self.block_frames = frames;
        let n = frames.min(self.block.len());
        if let Some(b) = self.block.get_mut(..n) {
            b.fill(None);
        }
    }
    pub fn stille(&mut self) {
        let n = self.block_frames.min(self.block.len());
        if let Some(b) = self.block.get_mut(..n) {
            b.fill(Some(Frame::stille()));
        }
    }
    pub fn frame(
        &mut self,
        offset: usize,
        eingang: Option<Frame>,
        weg: MasterHerkunftWeg,
        preview: bool,
    ) {
        let mut verzoegert = None;
        if let Some(slot) = self.master.get_mut(weg.schutz_slot) {
            verzoegert = *slot;
            *slot = if weg.neutraler_schutz_eingang {
                eingang
            } else {
                None
            };
        }
        let aus = if preview {
            None
        } else if weg.transparent {
            verzoegert
        } else if weg.direkt {
            eingang
        } else {
            None
        };
        if let Some(slot) = self.block.get_mut(offset) {
            *slot = aus;
        }
    }
    fn schiebe(&mut self, s: Segment) {
        if self.tx.push(s).is_err() {
            self.verloren = self.verloren.saturating_add(s.frames);
        }
    }
    /// Genau dasselbe angenommene Praefix wie die WAV, keine eigene Uhr.
    pub fn angenommen(&mut self, k: &Kontrolle, take: u64, frames: usize) {
        if take != self.take {
            self.take = take;
            self.angenommen = 0;
            self.unbekannt = 0;
            self.verloren = 0;
        }
        let mut segment: Option<Segment> = None;
        for i in 0..frames {
            let frame = if take > 0 && i < self.block_frames {
                self.block.get(i).copied().flatten()
            } else {
                None
            };
            if frame.is_none() {
                self.unbekannt = self.unbekannt.saturating_add(1);
            }
            let folgt = segment.as_ref().is_some_and(|s| match (frame, s.frame) {
                (Some(f), Some(start)) => f.folgt(start, s.frames, s.ende),
                (None, None) => true,
                _ => false,
            });
            if folgt {
                if let Some(s) = segment.as_mut() {
                    s.frames = s.frames.saturating_add(1);
                    s.ende = frame.map(Frame::pegel).unwrap_or([0; 3]);
                }
            } else {
                if let Some(s) = segment.take() {
                    self.schiebe(s);
                }
                segment = Some(Segment {
                    take,
                    aufnahme_ab: self.angenommen.saturating_add(i as u64),
                    frames: 1,
                    frame,
                    ende: frame.map(Frame::pegel).unwrap_or([0; 3]),
                });
            }
        }
        if let Some(s) = segment {
            self.schiebe(s);
        }
        if let Some(n) = self.angenommen.checked_add(frames as u64) {
            self.angenommen = n;
        } else {
            self.angenommen = u64::MAX;
            self.verloren = u64::MAX;
        }
        k.angenommen.store(self.angenommen, Ordering::Release);
        k.unbekannt.store(self.unbekannt, Ordering::Release);
        k.verloren.store(self.verloren, Ordering::Release);
    }
}
#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Bericht {
    schema: u32,
    stream_generation: u64,
    take: u64,
    aufnahme: String,
    angenommene_frames: u64,
    geschriebene_frames: u64,
    unbekannte_frames: u64,
    ungueltige_belegframes: u64,
    verlorene_belegframes: u64,
    verworfene_samples: u64,
    writer_ende_bestaetigt: bool,
    writer_ok: bool,
    segmentdeckung: bool,
    vollstaendig: bool,
    // Metadatendeckung ist noch kein unabhaengiger Replay-/Exportnachweis.
    replay_geprueft: bool,
    paritaet_freigegeben: bool,
    segmente: Vec<Segment>,
}
pub(super) struct Ende<'a> {
    pub stream: u64,
    pub take: u64,
    pub wav: &'a Path,
    pub geschrieben: u64,
    pub terminal: bool,
    pub writer_ok: bool,
    pub verworfen: u64,
}
impl Kontrolle {
    pub fn vorbereiten(&self) -> Result<(), String> {
        let rx = self.rx.lock().unwrap_or_else(|e| e.into_inner());
        if rx.slots() != 0 {
            return Err("Blendenbeleg: vorherige Segmente nicht abgeschlossen".into());
        }
        self.angenommen.store(0, Ordering::Relaxed);
        self.unbekannt.store(0, Ordering::Relaxed);
        self.verloren.store(0, Ordering::Relaxed);
        Ok(())
    }
    pub fn beende(&self, ende: Ende<'_>) -> Bericht {
        let Ende {
            stream,
            take,
            wav,
            geschrieben,
            terminal,
            writer_ok,
            verworfen,
        } = ende;
        let mut rx = self.rx.lock().unwrap_or_else(|e| e.into_inner());
        let mut segmente = Vec::with_capacity(SEGMENTE);
        while let Ok(s) = rx.pop() {
            segmente.push(s);
        }
        let angenommen = self.angenommen.load(Ordering::Acquire);
        let unbekannt = self.unbekannt.load(Ordering::Acquire);
        let verloren = self.verloren.load(Ordering::Acquire);
        let mut ab = Some(0u64);
        let mut deckung = take > 0;
        let mut ungueltig = 0u64;
        for s in &segmente {
            deckung &= s.take == take && s.frames > 0 && ab == Some(s.aufnahme_ab);
            if s.frame.is_some_and(|f| !f.gueltig()) {
                ungueltig = ungueltig.saturating_add(s.frames);
            }
            ab = s.aufnahme_ab.checked_add(s.frames);
        }
        deckung &= ab == Some(angenommen);
        Bericht {
            schema: 1,
            stream_generation: stream,
            take,
            aufnahme: wav.display().to_string(),
            angenommene_frames: angenommen,
            geschriebene_frames: geschrieben,
            unbekannte_frames: unbekannt,
            ungueltige_belegframes: ungueltig,
            verlorene_belegframes: verloren,
            verworfene_samples: verworfen,
            writer_ende_bestaetigt: terminal,
            writer_ok,
            segmentdeckung: deckung,
            vollstaendig: deckung
                && terminal
                && writer_ok
                && unbekannt == 0
                && ungueltig == 0
                && verloren == 0
                && verworfen == 0
                && angenommen == geschrieben,
            replay_geprueft: false,
            paritaet_freigegeben: false,
            segmente,
        }
    }
}
struct BegrenzteBytes(Vec<u8>);
impl std::io::Write for BegrenzteBytes {
    fn write(&mut self, b: &[u8]) -> std::io::Result<usize> {
        if b.len() > MAX_JSON.saturating_sub(self.0.len()) {
            return Err(std::io::Error::other("AUTOMATION-JSON-Grenze"));
        }
        self.0.extend_from_slice(b);
        Ok(b.len())
    }
    fn flush(&mut self) -> std::io::Result<()> {
        Ok(())
    }
}
impl Bericht {
    pub fn sichere_in(&self, daten: &Path, wav: &Path) -> Result<(), String> {
        use std::io::Write;
        let ziel = crate::aufnahme::marken_datei_in(daten, wav).with_extension(format!(
            "blenden-{}-{}.json",
            self.stream_generation, self.take
        ));
        if let Some(p) = ziel.parent() {
            std::fs::create_dir_all(p).map_err(|e| format!("AUTOMATION-Ordner: {e}"))?;
        }
        let mut bytes = BegrenzteBytes(Vec::with_capacity(MAX_JSON));
        let serialisiert = serde_json::to_writer(&mut bytes, self);
        if serialisiert.is_err() {
            bytes.0.clear();
            serde_json::to_writer(&mut bytes, &serde_json::json!({"schema":1,"streamGeneration":self.stream_generation,"take":self.take,"vollstaendig":false,"fehler":"JSON-Grenze","angenommeneFrames":self.angenommene_frames,"geschriebeneFrames":self.geschriebene_frames,"unbekannteFrames":self.unbekannte_frames,"verloreneBelegframes":self.verlorene_belegframes})).map_err(|e| e.to_string())?;
        }
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&ziel)
            .map_err(|e| format!("{}: {e}", ziel.display()))?;
        f.write_all(&bytes.0)
            .map_err(|e| format!("{}: {e}", ziel.display()))?;
        if let Err(e) = serialisiert {
            return Err(format!("Blendenbeleg unvollstaendig: {e}"));
        }
        Ok(())
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn geplantes_zusatzbudget_ist_verbindlich_begrenzt() {
        assert!(std::mem::size_of::<Option<Frame>>() <= 160);
        assert!(std::mem::size_of::<Segment>() <= 224);
        assert_eq!(std::mem::size_of::<BlendMetadaten>(), 80);
        assert!(
            BLOCK * std::mem::size_of::<Option<Frame>>()
                + MASTER * std::mem::size_of::<Option<Frame>>()
                + SEGMENTE * std::mem::size_of::<Segment>()
                <= 7_123_968
        );
    }
    #[test]
    fn fehlende_frames_und_falsches_writerende_bleiben_negativ() {
        let (k, mut a) = baue();
        a.beginne_block(4);
        a.angenommen(&k, 1, 4);
        let b = k.beende(Ende {
            stream: 7,
            take: 1,
            wav: Path::new("privat.wav"),
            geschrieben: 4,
            terminal: true,
            writer_ok: true,
            verworfen: 0,
        });
        assert_eq!(b.unbekannte_frames, 4);
        assert!(!b.vollstaendig);
        a.beginne_block(4);
        a.stille();
        a.angenommen(&k, 2, 4);
        let b = k.beende(Ende {
            stream: 7,
            take: 2,
            wav: Path::new("privat.wav"),
            geschrieben: 4,
            terminal: false,
            writer_ok: true,
            verworfen: 0,
        });
        assert!(!b.vollstaendig);
    }
    #[test]
    fn voller_ring_verliert_nie_still_frames() {
        let (k, mut a) = baue();
        for _ in 0..SEGMENTE + 1 {
            a.beginne_block(1);
            a.stille();
            a.angenommen(&k, 1, 1);
        }
        let b = k.beende(Ende {
            stream: 7,
            take: 1,
            wav: Path::new("privat.wav"),
            geschrieben: (SEGMENTE + 1) as u64,
            terminal: true,
            writer_ok: true,
            verworfen: 0,
        });
        assert_eq!(b.verlorene_belegframes, 1);
        assert!(!b.vollstaendig);
    }
    #[test]
    fn nur_angenommenes_praefix_zaehlt_und_takewechsel_setzt_den_verlust_zurueck() {
        let (k, mut a) = baue();
        k.vorbereiten().unwrap();
        a.beginne_block(8);
        a.stille();
        a.block[4] = None;
        a.angenommen(&k, 1, 4);
        assert!(
            k.vorbereiten().is_err(),
            "offener Ring darf nicht neu beginnen"
        );
        let b = k.beende(Ende {
            stream: 7,
            take: 1,
            wav: Path::new("privat.wav"),
            geschrieben: 4,
            terminal: true,
            writer_ok: true,
            verworfen: 0,
        });
        assert_eq!(b.angenommene_frames, 4);
        assert_eq!(b.unbekannte_frames, 0);
        assert!(b.vollstaendig);
        assert!(!b.replay_geprueft);
        assert!(!b.paritaet_freigegeben);
        k.vorbereiten().unwrap();
        a.beginne_block(BLOCK + 1);
        a.stille();
        a.angenommen(&k, 2, BLOCK + 1);
        let b = k.beende(Ende {
            stream: 7,
            take: 2,
            wav: Path::new("privat.wav"),
            geschrieben: (BLOCK + 1) as u64,
            terminal: true,
            writer_ok: true,
            verworfen: 0,
        });
        assert_eq!(b.unbekannte_frames, 1);
        assert!(!b.vollstaendig);
        k.vorbereiten().unwrap();
        a.beginne_block(2);
        a.stille();
        a.angenommen(&k, 3, 2);
        let b = k.beende(Ende {
            stream: 7,
            take: 3,
            wav: Path::new("privat.wav"),
            geschrieben: 2,
            terminal: true,
            writer_ok: true,
            verworfen: 0,
        });
        assert!(b.vollstaendig);
        assert_eq!(b.unbekannte_frames, 0);
    }
    #[test]
    fn echter_master_slot_preview_und_ungueltige_bits_sind_keine_erfundene_herkunft() {
        let (k, mut a) = baue();
        a.beginne_block(4);
        let weg = MasterHerkunftWeg {
            schutz_slot: 4,
            neutraler_schutz_eingang: true,
            transparent: true,
            direkt: false,
        };
        a.frame(0, None, weg, false);
        a.frame(1, Some(Frame::stille()), weg, false);
        a.frame(2, Some(Frame::stille()), weg, true);
        assert_eq!(a.block[0], Some(Frame::stille()));
        assert_eq!(a.block[1], None);
        assert_eq!(a.block[2], None);
        let mut ungueltig = Frame::stille();
        ungueltig.blende.rest[0] = f32::NAN.to_bits();
        a.block[3] = Some(ungueltig);
        a.angenommen(&k, 1, 4);
        let b = k.beende(Ende {
            stream: 7,
            take: 1,
            wav: Path::new("privat.wav"),
            geschrieben: 4,
            terminal: true,
            writer_ok: true,
            verworfen: 0,
        });
        assert_eq!(b.unbekannte_frames, 2);
        assert_eq!(b.ungueltige_belegframes, 1);
        assert!(!b.vollstaendig);
    }
    #[test]
    fn callback_pfade_fassen_den_haufen_nicht_an_auch_bei_ring_und_zaehlueberlauf() {
        let (k, mut a) = baue();
        crate::haufenzaehler::nullen();
        for _ in 0..SEGMENTE + 1 {
            a.beginne_block(2);
            a.stille();
            a.angenommen(&k, 1, 2);
        }
        a.angenommen = u64::MAX;
        a.angenommen(&k, 1, 2);
        let gemessen = (
            crate::haufenzaehler::rufe(),
            crate::haufenzaehler::freigegeben(),
        );
        assert_eq!(gemessen, (0, 0));
        assert_eq!(a.verloren, u64::MAX);
        let b = k.beende(Ende {
            stream: 7,
            take: 1,
            wav: Path::new("privat.wav"),
            geschrieben: 0,
            terminal: true,
            writer_ok: true,
            verworfen: 0,
        });
        assert!(!b.vollstaendig);
    }
    #[test]
    fn json_grenze_wird_vor_dem_wachstum_verweigert() {
        use std::io::Write;
        let mut bytes = BegrenzteBytes(vec![0; MAX_JSON - 1]);
        assert_eq!(bytes.write(&[1]).unwrap(), 1);
        assert!(bytes.write(&[2]).is_err());
        assert_eq!(bytes.0.len(), MAX_JSON);
    }
}
