//! Optionale Herkunft der wirklich aufgenommenen Masterframes.
//! Reservierung/JSON/Mutex nur im Steuerpfad; im Callback nur Copy und rtrb.
use std::path::Path;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

const SEGMENTE: usize = 8192;
const BLOCK_FRAMES: usize = 32768;
const MASTER_PLATZ: usize = super::master::MAX_LOOKAHEAD_FRAMES;

#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(tag = "art", rename_all = "camelCase")]
pub(crate) enum FrameHerkunft {
    Unbekannt,
    Stille,
    Schnitt { epoche: u32, frame: u64 },
    Halt { epoche: u32, frame: u64 },
}

impl FrameHerkunft {
    pub(crate) fn als_halt(self) -> Self {
        match self {
            Self::Schnitt { epoche, frame } | Self::Halt { epoche, frame } => {
                Self::Halt { epoche, frame }
            }
            _ => Self::Unbekannt,
        }
    }

    fn folgt(self, start: Self, frames: u64) -> bool {
        match (start, self) {
            (
                Self::Schnitt {
                    epoche: e,
                    frame: f,
                },
                Self::Schnitt { epoche, frame },
            ) => epoche == e && f.checked_add(frames) == Some(frame),
            (
                Self::Halt {
                    epoche: e,
                    frame: f,
                },
                Self::Halt { epoche, frame },
            ) => epoche == e && frame == f,
            (Self::Stille, Self::Stille) | (Self::Unbekannt, Self::Unbekannt) => true,
            _ => false,
        }
    }
}

#[repr(C)]
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct SchnittMetadaten {
    pub(crate) befehl_nummer: u64,
    pub(crate) wechsel_ab: u64,
    pub(crate) sprung_frame: u64,
    pub(crate) soll_epoche: u32,
    pub(crate) sprung_epoche: u32,
    pub(crate) huelle: [u32; 3],
    pub(crate) master: [u32; 3],
    pub(crate) sprung_aktiv: bool,
    pub(crate) sprung_faedelt: bool,
    pub(crate) wartet_auf_epoche: bool,
    pub(crate) laeuft: bool,
}

impl SchnittMetadaten {
    fn pegel(self) -> [u32; 2] {
        [self.huelle[0], self.master[0]]
    }

    pub(super) fn folgt(self, start: Self, ende: [u32; 2]) -> bool {
        let mut h = start.huelle;
        let mut m = start.master;
        h[0] = ende[0];
        m[0] = ende[1];
        let mut erwartet = start;
        erwartet.huelle = super::dsp::Glaetter::beleg_naechster(h);
        erwartet.master = super::dsp::Glaetter::beleg_naechster(m);
        self == erwartet
    }
}

/// Vom wirklichen Master-Schritt gelesene Ringposition; keine Latenzschätzung.
#[derive(Debug, Clone, Copy)]
pub(crate) struct MasterHerkunftWeg {
    pub(crate) schutz_slot: usize,
    pub(crate) neutraler_schutz_eingang: bool,
    pub(crate) transparent: bool,
    pub(crate) direkt: bool,
}

#[derive(Debug, Clone, Copy, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HerkunftSegment {
    take: u64,
    pub(crate) aufnahme_ab: u64,
    pub(crate) frames: u64,
    pub(crate) herkunft: FrameHerkunft,
    #[serde(skip_serializing_if = "Option::is_none")]
    metadaten: Option<SchnittMetadaten>,
    #[serde(skip_serializing_if = "Option::is_none")]
    metadaten_ende: Option<[u32; 2]>,
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub(crate) struct HerkunftBericht {
    schema: u32,
    metadaten_schema: u32,
    stream_generation: u64,
    take: u64,
    aufnahme: String,
    angenommene_frames: u64,
    geschriebene_frames: u64,
    verworfene_samples: u64,
    unbekannte_frames: u64,
    verlorene_belegframes: u64,
    writer_ende_bestaetigt: bool,
    writer_ok: bool,
    segmentdeckung: bool,
    vollstaendig: bool,
    segmente: Vec<HerkunftSegment>,
    // Bestehendes JSON bleibt unveraendert; eigener versionierter Beleg.
    #[serde(skip)]
    blenden: Option<super::blendenbeleg::Bericht>,
}

/// Nur Atomics werden vom Callback gelesen/geschrieben. Den Consumer benutzt
/// ausschließlich die Steuerung nach dem echten Abgriffende.
#[derive(Debug)]
pub(crate) struct HerkunftKontrolle {
    stream: u64,
    take: AtomicU64,
    angenommen: AtomicU64,
    unbekannt: AtomicU64,
    verloren: AtomicU64,
    writer_terminal: AtomicBool,
    empfaenger: Mutex<rtrb::Consumer<HerkunftSegment>>,
    blenden: Option<super::blendenbeleg::Kontrolle>,
}

#[derive(Debug)]
pub(crate) struct HerkunftAudio {
    stream: u64,
    take_stream: u64,
    take: u64,
    angenommen: u64,
    unbekannt: u64,
    verloren: u64,
    sender: rtrb::Producer<HerkunftSegment>,
    block: Box<[FrameHerkunft]>,
    block_frames: usize,
    fx_gesehen: bool,
    master: [FrameHerkunft; MASTER_PLATZ],
    block_metadaten: Box<[Option<SchnittMetadaten>]>,
    master_metadaten: [Option<SchnittMetadaten>; MASTER_PLATZ],
    blenden: Option<super::blendenbeleg::Audio>,
}

#[cfg(test)]
pub(crate) fn baue(stream: u64) -> (HerkunftKontrolle, HerkunftAudio) {
    baue_mit_blenden(stream, false)
}

pub(crate) fn baue_mit_blenden(stream: u64, blenden: bool) -> (HerkunftKontrolle, HerkunftAudio) {
    let (blenden_kontrolle, blenden_audio) = if blenden {
        let (k, a) = super::blendenbeleg::baue();
        (Some(k), Some(a))
    } else {
        (None, None)
    };
    let (mut sender, mut empfaenger) = rtrb::RingBuffer::new(SEGMENTE);
    // First-touch jedes Ringplatzes vor dem Stream. Die Dummywerte verlassen
    // den Ring hier wieder; kein fiktiver Aufnahmeframe wird veröffentlicht.
    let leer = HerkunftSegment {
        take: 0,
        aufnahme_ab: 0,
        frames: 0,
        herkunft: FrameHerkunft::Unbekannt,
        metadaten: None,
        metadaten_ende: None,
    };
    for _ in 0..SEGMENTE {
        let _ = sender.push(leer);
    }
    while empfaenger.pop().is_ok() {}
    (
        HerkunftKontrolle {
            stream,
            take: AtomicU64::new(0),
            angenommen: AtomicU64::new(0),
            unbekannt: AtomicU64::new(0),
            verloren: AtomicU64::new(0),
            writer_terminal: AtomicBool::new(true),
            empfaenger: Mutex::new(empfaenger),
            blenden: blenden_kontrolle,
        },
        HerkunftAudio {
            stream,
            take_stream: 0,
            take: 0,
            angenommen: 0,
            unbekannt: 0,
            verloren: 0,
            sender,
            block: vec![FrameHerkunft::Unbekannt; BLOCK_FRAMES].into_boxed_slice(),
            block_frames: 0,
            fx_gesehen: false,
            // Die echte Schutzleitung wird mit Nullen angelegt.
            master: [FrameHerkunft::Stille; MASTER_PLATZ],
            block_metadaten: vec![None; BLOCK_FRAMES].into_boxed_slice(),
            master_metadaten: [None; MASTER_PLATZ],
            blenden: blenden_audio,
        },
    )
}

impl HerkunftKontrolle {
    /// Nur nach stillgelegtem Abgriff und tatsächlich beendetem Vorgänger.
    pub(crate) fn beginne(&self) -> Result<(), String> {
        if self.stream == 0 || !self.writer_terminal.load(Ordering::Acquire) {
            return Err("Herkunft: Stream oder vorheriges Writerende nicht bestätigt".into());
        }
        let take = self
            .take
            .load(Ordering::Acquire)
            .checked_add(1)
            .ok_or_else(|| "Herkunft: Take-ID erschöpft".to_string())?;
        let rx = self.empfaenger.lock().unwrap_or_else(|e| e.into_inner());
        // Ein neuer Take darf nie undokumentierte Reste des alten übernehmen.
        if rx.slots() != 0 {
            return Err("Herkunft: vorherige Segmente noch nicht abgeschlossen".into());
        }
        if let Some(b) = &self.blenden {
            b.vorbereiten()?;
        }
        self.angenommen.store(0, Ordering::Relaxed);
        self.unbekannt.store(0, Ordering::Relaxed);
        self.verloren.store(0, Ordering::Relaxed);
        self.writer_terminal.store(false, Ordering::Release);
        self.take.store(take, Ordering::Release);
        // Das Flag aufnahme_an wird erst vom bestehenden Startpfad gesetzt.
        Ok(())
    }

    pub(crate) fn beende(
        &self,
        pfad: &Path,
        geschrieben: u64,
        writer_terminal: bool,
        writer_ok: bool,
        verworfene_samples: u64,
    ) -> HerkunftBericht {
        let take = self.take.load(Ordering::Acquire);
        let angenommen = self.angenommen.load(Ordering::Acquire);
        let mut rx = self.empfaenger.lock().unwrap_or_else(|e| e.into_inner());
        let mut segmente = Vec::with_capacity(SEGMENTE);
        while let Ok(segment) = rx.pop() {
            segmente.push(segment);
        }
        let mut ab = Some(0u64);
        let mut deckung = take > 0;
        for s in &segmente {
            deckung &= s.take == take && s.frames > 0 && ab == Some(s.aufnahme_ab);
            ab = s.aufnahme_ab.checked_add(s.frames);
        }
        deckung &= ab == Some(angenommen);
        let unbekannt = self.unbekannt.load(Ordering::Acquire);
        let verloren = self.verloren.load(Ordering::Acquire);
        // Auch ein panisch geendeter Writer ist kein positiver Endbeleg.
        self.writer_terminal
            .store(writer_terminal, Ordering::Release);
        HerkunftBericht {
            schema: 1,
            metadaten_schema: 2,
            stream_generation: self.stream,
            take,
            aufnahme: pfad.display().to_string(),
            angenommene_frames: angenommen,
            geschriebene_frames: geschrieben,
            verworfene_samples,
            unbekannte_frames: unbekannt,
            verlorene_belegframes: verloren,
            writer_ende_bestaetigt: writer_terminal,
            writer_ok,
            segmentdeckung: deckung,
            vollstaendig: deckung
                && writer_terminal
                && writer_ok
                && verloren == 0
                && unbekannt == 0
                && verworfene_samples == 0
                && angenommen == geschrieben,
            segmente,
            blenden: self.blenden.as_ref().map(|b| {
                b.beende(super::blendenbeleg::Ende {
                    stream: self.stream,
                    take,
                    wav: pfad,
                    geschrieben,
                    terminal: writer_terminal,
                    writer_ok,
                    verworfen: verworfene_samples,
                })
            }),
        }
    }
}

impl HerkunftBericht {
    /// Steuerpfad, eigener neuer Beleg im vorhandenen Markenordner, ausdrücklich nicht
    /// neben einer Nutzer-WAV und nie überschrieben.
    pub(crate) fn sichere(&self, wav: &Path) -> Result<(), String> {
        let daten = crate::orte::daten();
        self.sichere_in(&daten, wav)
    }

    pub(crate) fn sichere_in(&self, daten: &Path, wav: &Path) -> Result<(), String> {
        use std::io::Write;
        let ziel = crate::aufnahme::marken_datei_in(daten, wav).with_extension(format!(
            "herkunft-{}-{}.json",
            self.stream_generation, self.take
        ));
        if let Some(p) = ziel.parent() {
            std::fs::create_dir_all(p).map_err(|e| format!("Herkunftordner: {e}"))?;
        }
        let bytes = serde_json::to_vec(self).map_err(|e| format!("Herkunftbericht: {e}"))?;
        let mut f = std::fs::OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(&ziel)
            .map_err(|e| format!("{}: {e}", ziel.display()))?;
        f.write_all(&bytes)
            .map_err(|e| format!("{}: {e}", ziel.display()))?;
        if let Some(b) = &self.blenden {
            b.sichere_in(daten, wav)?;
        }
        Ok(())
    }
}

impl HerkunftAudio {
    pub(crate) fn beginne_block(&mut self, frames: usize) {
        if let Some(b) = &mut self.blenden {
            b.beginne_block(frames);
        }
        self.block_frames = frames;
        let n = frames.min(self.block.len());
        if let Some(b) = self.block_metadaten.get_mut(..n) {
            b.fill(None);
        }
        if let Some(b) = self.block.get_mut(..n) {
            b.fill(FrameHerkunft::Unbekannt);
        }
    }

    pub(crate) fn stille(&mut self) {
        if let Some(b) = &mut self.blenden {
            b.stille();
        }
        let n = self.block_frames.min(self.block.len());
        if let Some(b) = self.block_metadaten.get_mut(..n) {
            b.fill(None);
        }
        if let Some(b) = self.block.get_mut(..n) {
            b.fill(FrameHerkunft::Stille);
        }
    }

    pub(crate) fn merke_fx(&mut self, send: f32) {
        self.fx_gesehen |= send != 0.0;
    }

    pub(crate) fn fx_gesehen(&self) -> bool {
        self.fx_gesehen
    }

    pub(crate) fn blenden_aktiv(&self) -> bool {
        self.blenden.is_some()
    }

    pub(super) fn frame_mit_blenden(
        &mut self,
        offset: usize,
        eingang: Option<super::blendenbeleg::Frame>,
        weg: MasterHerkunftWeg,
        preview: bool,
    ) {
        if let Some(b) = &mut self.blenden {
            b.frame(offset, eingang, weg, preview);
        }
    }

    #[cfg(test)]
    pub(crate) fn frame(
        &mut self,
        offset: usize,
        eingang: FrameHerkunft,
        weg: MasterHerkunftWeg,
        preview: bool,
    ) {
        self.frame_mit_metadaten(offset, eingang, weg, preview, None);
    }

    pub(crate) fn frame_mit_metadaten(
        &mut self,
        offset: usize,
        eingang: FrameHerkunft,
        weg: MasterHerkunftWeg,
        preview: bool,
        metadaten: Option<SchnittMetadaten>,
    ) {
        let mut verzoegert = FrameHerkunft::Unbekannt;
        let mut verzoegerte_metadaten = None;
        if let Some(slot) = self.master_metadaten.get_mut(weg.schutz_slot) {
            verzoegerte_metadaten = *slot;
            *slot = if weg.neutraler_schutz_eingang {
                metadaten
            } else {
                None
            };
        }
        if let Some(slot) = self.master.get_mut(weg.schutz_slot) {
            verzoegert = *slot;
            *slot = if weg.neutraler_schutz_eingang {
                eingang
            } else {
                FrameHerkunft::Unbekannt
            };
        }
        let aus = if preview {
            FrameHerkunft::Unbekannt
        } else if weg.transparent {
            verzoegert
        } else if weg.direkt {
            eingang
        } else {
            FrameHerkunft::Unbekannt
        };
        if let Some(ziel) = self.block.get_mut(offset) {
            *ziel = aus;
        }
        if let Some(ziel) = self.block_metadaten.get_mut(offset) {
            *ziel = if preview {
                None
            } else if weg.transparent {
                verzoegerte_metadaten
            } else if weg.direkt {
                metadaten
            } else {
                None
            };
            if !matches!(
                aus,
                FrameHerkunft::Schnitt { .. } | FrameHerkunft::Halt { .. }
            ) {
                *ziel = None;
            }
        }
    }

    /// Innerhalb derselben AufnahmeGrenze, nach fill_from_iter. Der Index
    /// beschreibt nur das wirklich angenommene Präfix; nicht das Angebot.
    pub(crate) fn angenommen(&mut self, k: &HerkunftKontrolle, frames: usize) {
        let take = k.take.load(Ordering::Acquire);
        if take != self.take || k.stream != self.take_stream {
            self.take_stream = k.stream;
            self.take = take;
            self.angenommen = 0;
            self.unbekannt = 0;
            self.verloren = 0;
        }
        let gebunden = take > 0 && self.stream == k.stream;
        let mut segment: Option<HerkunftSegment> = None;
        let mut unbekannt = 0u64;
        let mut verloren = 0u64;
        for i in 0..frames {
            let h = if gebunden && i < self.block_frames {
                self.block
                    .get(i)
                    .copied()
                    .unwrap_or(FrameHerkunft::Unbekannt)
            } else {
                FrameHerkunft::Unbekannt
            };
            let metadaten = if gebunden && i < self.block_frames {
                self.block_metadaten.get(i).copied().flatten()
            } else {
                None
            };
            if h == FrameHerkunft::Unbekannt {
                unbekannt = unbekannt.saturating_add(1);
            }
            if let Some(s) = segment.as_mut()
                && h.folgt(s.herkunft, s.frames)
                && match (metadaten, s.metadaten, s.metadaten_ende) {
                    (Some(m), Some(start), Some(ende)) => m.folgt(start, ende),
                    (None, None, None) => true,
                    _ => false,
                }
            {
                s.frames = s.frames.saturating_add(1);
                s.metadaten_ende = metadaten.map(SchnittMetadaten::pegel);
            } else {
                if let Some(s) = segment.take()
                    && self.sender.push(s).is_err()
                {
                    verloren = verloren.saturating_add(s.frames);
                }
                segment = Some(HerkunftSegment {
                    take,
                    aufnahme_ab: self.angenommen.saturating_add(i as u64),
                    frames: 1,
                    herkunft: h,
                    metadaten,
                    metadaten_ende: metadaten.map(SchnittMetadaten::pegel),
                });
            }
        }
        if let Some(s) = segment
            && self.sender.push(s).is_err()
        {
            verloren = verloren.saturating_add(s.frames);
        }
        match self.angenommen.checked_add(frames as u64) {
            Some(n) => self.angenommen = n,
            None => {
                verloren = u64::MAX;
                self.angenommen = u64::MAX;
            }
        }
        self.unbekannt = self.unbekannt.saturating_add(unbekannt);
        self.verloren = self.verloren.saturating_add(verloren);
        k.unbekannt.store(self.unbekannt, Ordering::Relaxed);
        k.verloren.store(self.verloren, Ordering::Relaxed);
        k.angenommen.store(self.angenommen, Ordering::Release);
        if let (Some(b), Some(kb)) = (&mut self.blenden, &k.blenden) {
            b.angenommen(kb, if gebunden { take } else { 0 }, frames);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::master::{Masterausgang, Mastermodus, Masterqualitaet};

    #[test]
    fn optin_zusatzspur_bleibt_privat_und_fremde_streamkontrolle_bleibt_negativ() {
        let (ohne, audio_ohne) = baue_mit_blenden(61, false);
        assert!(ohne.blenden.is_none());
        assert!(audio_ohne.blenden.is_none());
        let (k, mut a) = baue_mit_blenden(62, true);
        k.beginne().unwrap();
        a.beginne_block(4);
        a.stille();
        a.angenommen(&k, 4);
        let b = k.beende(Path::new("eigener-stream.wav"), 4, true, true, 0);
        let alt = serde_json::to_value(&b).unwrap();
        assert_eq!(alt["metadatenSchema"], 2);
        assert!(alt.get("blenden").is_none());
        let neu = serde_json::to_value(b.blenden.as_ref().unwrap()).unwrap();
        assert_eq!(neu["vollstaendig"], true);
        assert_eq!(neu["paritaetFreigegeben"], false);
        let (fremd, _) = baue_mit_blenden(63, true);
        fremd.beginne().unwrap();
        a.beginne_block(2);
        a.stille();
        a.angenommen(&fremd, 2);
        let b = fremd.beende(Path::new("fremder-stream.wav"), 2, true, true, 0);
        let neu = serde_json::to_value(b.blenden.as_ref().unwrap()).unwrap();
        assert_eq!(neu["unbekannteFrames"], 2);
        assert_eq!(neu["segmentdeckung"], false);
        assert_eq!(neu["vollstaendig"], false);
    }

    #[test]
    fn metadaten_budget_und_f32_verlauf_bleiben_begrenzt() {
        assert_eq!(std::mem::size_of::<FrameHerkunft>(), 16);
        assert_eq!(std::mem::size_of::<SchnittMetadaten>(), 64);
        assert!(std::mem::size_of::<Option<SchnittMetadaten>>() <= 72);
        assert!(std::mem::size_of::<HerkunftSegment>() <= 128);
        let (k, mut a) = baue(51);
        k.beginne().unwrap();
        let mut h = super::super::dsp::Glaetter::neu(48_000.0, 5.0, 1.0);
        let m = super::super::dsp::Glaetter::neu(48_000.0, 5.0, 1.0);
        h.setze_ziel(0.0);
        a.beginne_block(2400);
        for n in 0..2400 {
            h.naechstes();
            let meta = SchnittMetadaten {
                befehl_nummer: 7,
                wechsel_ab: 0,
                sprung_frame: 100,
                soll_epoche: 3,
                sprung_epoche: 4,
                huelle: h.beleg_bits(),
                master: m.beleg_bits(),
                sprung_aktiv: true,
                sprung_faedelt: true,
                wartet_auf_epoche: false,
                laeuft: true,
            };
            a.block[n] = FrameHerkunft::Halt {
                epoche: 3,
                frame: 90,
            };
            a.block_metadaten[n] = Some(meta);
        }
        a.angenommen(&k, 2400);
        let b = k.beende(Path::new("kein-writer.wav"), 2400, true, true, 0);
        assert_eq!(
            b.segmente.len(),
            1,
            "eine echte f32-Halteblende braucht nur ein Segment"
        );
        assert_eq!(b.segmente[0].frames, 2400);
        assert_eq!(b.segmente[0].metadaten_ende.unwrap()[0], 0f32.to_bits());
        let start = b.segmente[0].metadaten.unwrap();
        let mut falsch = start;
        falsch.huelle[0] = 0.5f32.to_bits();
        assert!(
            !falsch.folgt(start, start.pegel()),
            "falsche Reihenfolge ist keine Fortsetzung"
        );
        let mut fremd = start;
        fremd.soll_epoche += 1;
        assert!(
            !fremd.folgt(start, start.pegel()),
            "andere Soll-Epoche ist kein gleicher Verlauf"
        );
    }

    #[test]
    fn echte_masterleitung_ordnete_sourceframes_ohne_blockstatus_zu() {
        let (_, mut audio) = baue(17);
        let mut master = Masterausgang::neu(48_000.0);
        master.setze_mit_qualitaet(Mastermodus::Transparent, 1.0, Masterqualitaet::Standard);
        audio.beginne_block(200);
        for i in 0..200 {
            let input = 0.1 + i as f32 / 4096.0;
            let pcm = master.schritt(input, -input);
            audio.frame(
                i,
                FrameHerkunft::Schnitt {
                    epoche: 9,
                    frame: i as u64,
                },
                master.herkunft_weg(),
                false,
            );
            if i < 72 {
                assert_eq!(pcm, (0.0, 0.0));
                assert_eq!(audio.block[i], FrameHerkunft::Stille);
            } else {
                let erwartet = 0.1 + (i - 72) as f32 / 4096.0;
                assert_eq!(pcm.0.to_bits(), erwartet.to_bits());
                assert_eq!(pcm.1.to_bits(), (-erwartet).to_bits());
                assert_eq!(
                    audio.block[i],
                    FrameHerkunft::Schnitt {
                        epoche: 9,
                        frame: (i - 72) as u64
                    }
                );
            }
        }
        // Tatsächlicher Moduswechsel: der Mischframe ist keine erfundene
        // einzelne Schnittposition, obwohl weiter echtes PCM ausgegeben wird.
        master.setze_mit_qualitaet(Mastermodus::Saturator, 2.0, Masterqualitaet::Standard);
        let _ = master.schritt(0.2, -0.2);
        audio.frame(
            0,
            FrameHerkunft::Schnitt {
                epoche: 10,
                frame: 200,
            },
            master.herkunft_weg(),
            false,
        );
        assert_eq!(audio.block[0], FrameHerkunft::Unbekannt);
        master.setze_mit_qualitaet(Mastermodus::Clipper, 2.0, Masterqualitaet::Oversampled4x);
        let _ = master.schritt(0.2, -0.2);
        audio.frame(
            1,
            FrameHerkunft::Schnitt {
                epoche: 10,
                frame: 201,
            },
            master.herkunft_weg(),
            false,
        );
        assert_eq!(audio.block[1], FrameHerkunft::Unbekannt);
        audio.frame(
            2,
            FrameHerkunft::Schnitt {
                epoche: 10,
                frame: 202,
            },
            master.herkunft_weg(),
            true,
        );
        assert_eq!(
            audio.block[2],
            FrameHerkunft::Unbekannt,
            "Vorschau ersetzt tatsächlichen Masterausgang"
        );
        audio.merke_fx(0.5);
        audio.merke_fx(0.0);
        assert!(
            audio.fx_gesehen(),
            "ein Send-Reset beweist keine verschwundene Effektfahne"
        );
    }

    #[test]
    fn voller_segmentring_verliert_keine_pcmkoordinate_und_bleibt_rot() {
        let (k, mut audio) = baue(18);
        k.beginne().unwrap();
        for _ in 0..SEGMENTE + 1 {
            audio.beginne_block(1);
            audio.stille();
            audio.angenommen(&k, 1);
        }
        let b = k.beende(Path::new("kein-fiktiver-writer.wav"), 0, false, false, 0);
        assert_eq!(b.angenommene_frames, (SEGMENTE + 1) as u64);
        assert_eq!(b.verlorene_belegframes, 1);
        assert_eq!(b.segmente.len(), SEGMENTE);
        assert_eq!(
            b.segmente.last().unwrap().aufnahme_ab,
            (SEGMENTE - 1) as u64
        );
        assert!(!b.segmentdeckung);
        assert!(!b.vollstaendig);
        assert!(!b.writer_ende_bestaetigt);
        assert!(
            k.beginne().is_err(),
            "unbewiesenes Writerende ist kein neuer Take"
        );
    }

    #[test]
    fn fehlender_tagblock_und_streamabweichung_sind_unbekannt_statt_null() {
        let (k, mut audio) = baue(19);
        k.beginne().unwrap();
        // Kein passender gerenderter Block: keine erfundene Epoche0/Frame0.
        audio.angenommen(&k, 3);
        let b = k.beende(Path::new("fehlender-tagblock.wav"), 0, false, false, 0);
        assert_eq!(b.unbekannte_frames, 3);
        assert_eq!(b.segmente[0].herkunft, FrameHerkunft::Unbekannt);
        assert!(!b.vollstaendig);
        let (fremd, _) = baue(20);
        fremd.beginne().unwrap();
        audio.beginne_block(2);
        audio.stille();
        audio.angenommen(&fremd, 2);
        let b = fremd.beende(Path::new("fremder-stream.wav"), 0, false, false, 0);
        assert_eq!(b.unbekannte_frames, 2);
        assert_eq!(b.angenommene_frames, 2);
        assert!(
            !b.segmentdeckung,
            "fremde Kontrolle besitzt diesen Sender nicht"
        );
        assert!(!b.vollstaendig);
        // Dieselbe fremde Stream/Take-Kombination beginnt nicht je Block neu.
        audio.angenommen(&fremd, 1);
        let b = fremd.beende(Path::new("fremder-stream.wav"), 0, false, false, 0);
        assert_eq!(b.unbekannte_frames, 3);
        assert_eq!(b.angenommene_frames, 3);
        assert!(!b.segmentdeckung);
        assert!(!b.vollstaendig);
    }
}
