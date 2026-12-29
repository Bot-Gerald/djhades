//! Begrenzte PCM-Bloecke fuer Deck- und Schnittwiedergabe.
//!
//! Ein Block ist eine feste, stereofone `f32`-Spanne einer Quellenfassung. Seek,
//! Loop und Richtungswechsel erzeugen eine neue Epoche; jeder Ringslot besitzt
//! zusaetzlich eine monotone Brokerabsicht. Damit kann ein spaetes Decodeergebnis
//! nie eine neuere Belegung ueberschreiben.
//!
//! Alle Datei- und Decoderarbeit geschieht im Blockingworker.

use std::fmt;
use std::fs::File;
use std::mem::size_of;
use std::path::Path;
#[cfg(test)]
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64};

use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::well_known::{CODEC_ID_AAC, CODEC_ID_MP3};
use symphonia::core::codecs::audio::{AudioCodecId, AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Time, TimeBase, Timestamp};

use super::broker::{Brokerfehler, Erzeugt, Laufzeitbroker};
use super::dateifassung::{Dateifassung, Fassungsfehler};
use super::quellanker::{GriffQuelle, Quellanker, Quellenhaltung};
use super::{
    Absicht, Bedarf, Jobklasse, Quellschluessel, RessourcenLeihe, Ressourcenart,
    Ressourcenschluessel, ZeitgerechterStereoPuffer,
};

const MIB: u64 = 1024 * 1024;

/// Semantik des PCM-Decoders und seiner getrimmten Frame-Nullposition.
pub const PCM_STREAM_DECODER_REVISION: u32 = 3;
/// Semantik der Blockgrenzen und Stereoabbildung.
pub const PCM_STREAM_VERFAHREN_REVISION: u32 = 1;

/// Rund 0,68 s bei 48 kHz. Ein Stereo-f32-Block belegt genau 256 KiB.
pub const PCM_BLOCK_FRAMES: u32 = 32_768;
pub const PCM_BLOCK_BYTES_MAX: u64 = PCM_BLOCK_FRAMES as u64 * 2 * size_of::<f32>() as u64;

/// Aktueller Block, vier in Spielrichtung und einer hinter dem Kopf.
pub const VORHALTE_SLOTS: usize = 6;
pub const VORAUS_BLOECKE: usize = 4;
pub const HINTER_BLOECKE: usize = 1;
pub const DECKS_MAX: usize = 16;

/// Wie viele Frames hinter dem Lesekopf zusaetzlich lesbar sein muessen, bevor ein
/// Start oder Sprung als bereit gilt.
///
/// Das Fenster des Lesekopfs ([`LESE_HINTEN_FRAMES`] zurueck,
/// [`LESE_VORN_FRAMES`] voraus) ist das Minimum fuer den ersten Frame. Ohne Vorlauf
/// stuende ein Ziel kurz vor einer Blockgrenze lesbar da und liefe einen
/// Wimpernschlag spaeter in ein Loch: Der Start waere „bereit", der Ton nach zwei
/// Millisekunden wieder weg.
pub const BEREIT_VORLAUF_FRAMES: u64 = 2_048;

/// Die halbe Fensterbreite, mit der der Lesekopf des Decks höchstens um eine Stelle liest: `⌈H
/// / skala_min⌉` mit `H = Stufe::Echtzeit.breite() / 2 = 60` und `skala_min = DECK_SKALA_MIN =
/// 0,25` — `⌈60 / 0,25⌉ = 240`, schon ein Vielfaches von 4 (`halb_gedehnt_stufe` in
/// `audio/dsp/wandler.rs`, `DECK_SKALA_MIN` in `deck/player.rs`).
///
/// Woraus sie folgt, und wo sie gebunden ist. Der Lesekopf holt für die Stelle `ganz + frac`
/// die Frames `ganz − hd + 1 ..= ganz + hd` (`Lesekopf::lies`); `hd` ist 60 ungedehnt und wächst
/// mit der Dehnung bis 240 (vier zu eins, 192 kHz auf 48 kHz; darüber klemmt das Deck).
pub const LESEFENSTER_HALB_MAX: u64 = 240;

/// Wie viele Frames hinter dem Zeiger das Fenster des Lesekopfs reicht: `hd − 1`
/// (das erste Frame des Fensters liegt bei `ganz − hd + 1`).
pub const LESE_HINTEN_FRAMES: u64 = LESEFENSTER_HALB_MAX - 1;

/// Wie viele Frames vor dem Zeiger das Fenster des Lesekopfs reicht: `hd`
/// (das letzte Frame des Fensters liegt bei `ganz + hd`).
pub const LESE_VORN_FRAMES: u64 = LESEFENSTER_HALB_MAX;

/// Soviel PCM kann ein Vorhaltefenster hoechstens vor dem Kopf halten: der
/// aktuelle Block und alle Voraus-Bloecke. Der Deckel fuer `pcmVorratFrames`.
pub const VORRAT_DECKEL_FRAMES: u64 = (1 + VORAUS_BLOECKE as u64) * PCM_BLOCK_FRAMES as u64;

/// Decoder, Paketpuffer und Ergebnis muessen gemeinsam darunter bleiben.
pub const PCM_BLOCK_ARBEIT_MAX_BYTES: u64 = 48 * MIB;
const PAKET_SAMPLES_MAX: usize = 4 * 1024 * 1024;
/// Ein reiner Laengenscan haelt nur ein komprimiertes Paket zugleich. Ein
/// fehlerhafter Container darf trotzdem kein einzelnes Riesenpaket anlegen.
pub const METADATEN_PAKET_BYTES_MAX: usize = 32 * MIB as usize;

/// Harte statische Obergrenze gepinnter PCM-Nutzdaten fuer 16 Decks. Die
/// Trackdauer kommt in dieser Rechnung nicht vor.
pub const PCM_16_DECK_RESIDENT_MAX_BYTES: u64 =
    DECKS_MAX as u64 * VORHALTE_SLOTS as u64 * PCM_BLOCK_BYTES_MAX;

const _: () = assert!(VORHALTE_SLOTS == 1 + VORAUS_BLOECKE + HINTER_BLOECKE);
const _: () = assert!(PCM_16_DECK_RESIDENT_MAX_BYTES <= 32 * MIB);
const _: () = assert!(PCM_BLOCK_BYTES_MAX <= PCM_BLOCK_ARBEIT_MAX_BYTES);
// Vier laufende Liveworker sind das Profilmaximum. Selbst zusammen mit allen
// gepinnten Deckbloecken bleibt das unter dem 512-MiB-Haushalt: 24 MiB + 4 x 48
// MiB = 216 MiB.
const _: () = assert!(PCM_16_DECK_RESIDENT_MAX_BYTES + 4 * PCM_BLOCK_ARBEIT_MAX_BYTES <= 512 * MIB);

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub enum Richtung {
    Vorwaerts,
    Rueckwaerts,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Framebereich {
    pub von: u64,
    pub bis: u64,
}

impl Framebereich {
    pub fn neu(von: u64, bis: u64) -> Result<Self, Streamfehler> {
        if bis <= von {
            return Err(Streamfehler::UngueltigeSchleife);
        }
        Ok(Self { von, bis })
    }

    fn enthaelt(self, frame: u64) -> bool {
        frame >= self.von && frame < self.bis
    }

    fn normalisiere(self, frame: u64) -> u64 {
        let laenge = self.bis - self.von;
        self.von + frame.saturating_sub(self.von) % laenge
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quelleninfo {
    pub abtastrate: u32,
    pub kanaele: u16,
    pub frames: Option<u64>,
}

/// Steht bewusst neben [`Quelleninfo`] und nicht darin: Die Info ist der kleine
/// `Copy`-Wert, den Planung, Vorhalt und Callbackvorbereitung von Hand
/// weiterreichen; ein `String` darin naehme ihr das `Copy`. Der Nachweis wird genau
/// einmal gelesen — im Steuerpfad, bevor der erste Block angefordert wird — und
/// geht nie in den Audiocallback.
#[derive(Clone, Debug, Default, PartialEq, Eq)]
pub struct Quellennachweis {
    /// Fuehrende Frames, die der Encoder eingefuegt hat und die beim Spielen
    /// uebersprungen werden. Aus dem Container (`Track::delay`), nicht geraten.
    pub enc_delay: u32,
    /// Dieselbe Angabe am Ende (`Track::padding`).
    pub enc_padding: u32,
    /// Ein Satz, wenn dieser Lauf weniger gesehen hat, als in der Datei
    /// steht — sonst `None`. Wortlaut wie im residenten Decoder.
    pub hinweis: Option<String>,
}

#[derive(Clone, Debug)]
pub struct PcmQuelle {
    /// Geteilt (`Arc`): Die Fassung ist gross geworden (ChangeTime, Hash), und
    /// jede Kopie der Quelle — jeder Blockjob, jedes Deck — braucht nur einen
    /// Verweis. Nebenbei haelt sie `Quellbasis::Blockweise` (`schnitt_spieler.rs`)
    /// unter der Groessenschwelle von clippy (`large_enum_variant`).
    fassung: Arc<Dateifassung>,
    schluessel: Quellschluessel,
    info: Quelleninfo,
    nachweis: Quellennachweis,
    /// Der Griff der Ladegeneration — nur an der Kopie, die ein Deck haelt; die
    /// Quelle im Zwischenspeicher traegt nie einen. Mit ihm lesen alle Blockjobs dieses
    /// Decks, nie ueber den Pfad. Er sperrt fremdes Schreiben: Ohne ihn gibt es kein
    /// Deck.
    anker: Option<Arc<Quellanker>>,
    /// Die warmen Decoder dieser Kopie: wie der Griff nur an der Kopie, die ein Deck, ein
    /// Renderer oder ein Spieler hält ([`Self::mit_anker`]); alle Blockjobs dieser Kopie
    /// teilen sie. Endet die Kopie, enden sie mit ihr — samt ihrem Griff, der ohnehin so lange
    /// lebt wie die Kopie.
    warm: Option<Arc<WarmeDecoder>>,
}

impl PcmQuelle {
    /// Bequeme Async-Huelle um [`Self::dateifassung_im_worker`] fuer Proben,
    /// die eine echte Datei brauchen, aber keinen Brokerauftrag. Der Betrieb
    /// geht immer durch einen Laufschein und darum nie hier entlang.
    #[cfg(test)]
    pub async fn dateifassung(pfad: PathBuf) -> Result<Self, Streamfehler> {
        tokio::task::spawn_blocking(move || Self::dateifassung_im_worker(&pfad, &mut || false))
            .await
            .expect("Metadatenworker der Probe ist nicht gefallen")
    }

    /// Liest Quellenidentitaet, Codecparameter und bei Bedarf die VBR-Laenge
    /// synchron innerhalb eines bereits vom [`Laufzeitbroker`] gestarteten
    /// Blockingworkers. Es gibt bewusst keine `spawn_blocking`-Huelle davor:
    /// Der Laufschein des Aufrufers kann den Paketlauf so direkt und zeitnah
    /// abbrechen.
    ///
    /// Die Identitaet ist ehrlich nur prozesslokal: Pfad, Groesse, mtime, eine
    /// Inhaltsprobe aus drei Fenstern und — je nach Datentraeger — die ChangeTime oder
    /// ein Hash ueber alle Bytes.
    #[cfg(test)]
    pub(crate) fn dateifassung_im_worker(
        pfad: &Path,
        soll_abbrechen: &mut dyn FnMut() -> bool,
    ) -> Result<Self, Streamfehler> {
        let fassung =
            Dateifassung::lesen_voll(pfad, soll_abbrechen).map_err(Streamfehler::fassung)?;
        Self::aus_bestimmter_fassung(fassung, soll_abbrechen)
    }

    /// Wie [`Self::dateifassung_im_worker`] mit einer Fassung, die der Aufrufer
    /// schon bestimmt hat (`lesen_voll`, auf einem Datentraeger ohne ChangeTime
    /// samt Hash). Ihr Schluessel ist der der Quelle; die Datei wird nicht
    /// noch einmal ganz gelesen — nur die billige Kontrolle am Ende
    /// (`aus_fassung`) prueft, dass sie sich seitdem nicht geaendert hat.
    ///
    /// Nur noch für Tests, wie [`Self::dateifassung_im_worker`].
    #[cfg(test)]
    pub(crate) fn aus_bestimmter_fassung(
        fassung: Dateifassung,
        soll_abbrechen: &mut dyn FnMut() -> bool,
    ) -> Result<Self, Streamfehler> {
        let schluessel = fassung
            .quellschluessel(PCM_STREAM_DECODER_REVISION)
            .map_err(Streamfehler::fassung)?;
        let pfad = fassung.kanonischer_pfad.clone();
        Self::aus_fassung(fassung, schluessel, &Zugriff::Pfad(&pfad), soll_abbrechen)
    }

    /// Die Quellenprobe ueber die Lease: Der Decoder liest die Bytes des
    /// Griffs (positional), nicht die der Datei, die der Pfad gerade traegt, und
    /// die Kontrolle am Ende ist die Fassung des Griffs. Die Fassung kommt aus
    /// der Haltung (unter dem Griff bestimmt, samt Hash, wo es keine ChangeTime
    /// gibt). Das Ergebnis traegt keinen Griff — es geht in den
    /// Zwischenspeicher und gehoert dort allen; das Deck haengt den seinen mit
    /// [`Self::mit_anker`] an.
    pub(crate) fn aus_haltung(
        haltung: &Quellenhaltung,
        soll_abbrechen: &mut dyn FnMut() -> bool,
    ) -> Result<Self, Streamfehler> {
        let fassung = haltung.fassung().clone();
        let schluessel = fassung
            .quellschluessel(PCM_STREAM_DECODER_REVISION)
            .map_err(Streamfehler::fassung)?;
        let pfad = fassung.kanonischer_pfad.clone();
        let zugriff = Zugriff::Anker(haltung.anker(), &pfad, fassung.laenge);
        Self::aus_fassung(fassung, schluessel, &zugriff, soll_abbrechen)
    }

    fn aus_fassung(
        fassung: Dateifassung,
        schluessel: Quellschluessel,
        zugriff: &Zugriff<'_>,
        soll_abbrechen: &mut dyn FnMut() -> bool,
    ) -> Result<Self, Streamfehler> {
        if soll_abbrechen() {
            return Err(Streamfehler::Abgebrochen);
        }
        let mut geoeffnet = zugriff.oeffnen()?;
        let mut info = geoeffnet.info;
        let mut nachweis = geoeffnet.nachweis.clone();
        if info.frames.is_none() {
            // Nennt der Container eine Laenge, laeuft der Paketlauf gar nicht — dann kann von
            // hier auch kein Hinweis kommen, und die Antwort ist `None`.
            let mut bilanz = Paketbilanz::default();
            info.frames = Some(geoeffnet.frames_bis_eof(&mut bilanz, soll_abbrechen)?);
            nachweis.hinweis = bilanz.teilergebnis();
        }
        if !zugriff.unveraendert(&fassung)? {
            return Err(Streamfehler::QuelleGeaendert);
        }
        Ok(Self {
            fassung: Arc::new(fassung),
            schluessel,
            info,
            nachweis,
            anker: None,
            warm: None,
        })
    }

    /// Die Kopie fuer ein Deck: mit der Lease der Ladegeneration. Sie sperrt
    /// fremdes Schreiben, solange das Deck diese Quelle haelt — und alle
    /// Blockjobs lesen ueber sie. Dazu bekommt sie ihre eigenen warmen
    /// Decoder ([`WarmeDecoder`]): Fortlaufende Bloecke dieser Kopie
    /// dekodieren weiter, statt neu zu oeffnen und zu suchen.
    pub(crate) fn mit_anker(mut self, anker: Arc<Quellanker>) -> Self {
        self.anker = Some(anker);
        self.warm = Some(Arc::new(WarmeDecoder::default()));
        self
    }

    /// Eigene warme Decoder ohne Griff — nur fuer Proben, die ueber den Pfad
    /// lesen und den warmen Weg messen wollen.
    #[cfg(test)]
    pub(crate) fn mit_warmen_decodern(mut self) -> Self {
        self.warm = Some(Arc::new(WarmeDecoder::default()));
        self
    }

    /// Nur die Legacy-Kontrolle oeffnet dieselbe Quellenkennung pfadneu.
    /// Produktive Wellen- und Analysejobs behalten den Griff der Generation.
    /// Ohne Griff auch ohne die warmen Decoder der Kopie: Die lesen ueber ihn.
    #[cfg(test)]
    #[cfg_attr(not(windows), allow(dead_code))] // nur die Proben für Windows brauchen sie
    pub(crate) fn ohne_anker(&self) -> Self {
        Self {
            anker: None,
            warm: None,
            ..self.clone()
        }
    }

    /// Die Lease dieses Decks, soweit die Kopie eine traegt — fuer Aufgaben, die
    /// unter der Lease des Decks lesen wollen, statt eine zweite zu nehmen (die
    /// Analyse eines geladenen Tracks).
    pub(crate) fn anker(&self) -> Option<&Arc<Quellanker>> {
        self.anker.as_ref()
    }

    pub fn pfad(&self) -> &Path {
        &self.fassung.kanonischer_pfad
    }

    /// Die beim Quellen-Probe festgehaltene Dateifassung. Abgeleitete
    /// Brokerjobs vergleichen sie nach ihrer Arbeit erneut, damit kein
    /// Ergebnis einer waehrenddessen ersetzten Datei publiziert wird.
    pub fn fassung(&self) -> &Dateifassung {
        &self.fassung
    }

    pub fn schluessel(&self) -> &Quellschluessel {
        &self.schluessel
    }

    pub fn info(&self) -> Quelleninfo {
        self.info
    }

    /// Encoder-Trim und, falls die Probe ein Teilergebnis gesehen hat, ihr
    /// Hinweis. Reiner Steuerpfad: Der Aufrufer liest ihn beim Laden, bevor
    /// der erste Block angefordert wird.
    pub fn nachweis(&self) -> &Quellennachweis {
        &self.nachweis
    }

    /// Ein kleiner, framegenauer Ausschnitt aus einer auch beliebig langen Originalquelle.
    /// Steuerpfad-Worker: Der Aufrufer reserviert Ergebnis plus Blockdecode beim Broker.
    /// Es lebt höchstens ein temporärer PCM-Block neben dem begrenzten Ergebnis.
    pub(crate) fn ausschnitt_dekodieren(
        &self,
        anfang: u64,
        laenge: u64,
        max_bytes: usize,
        soll_abbrechen: &mut dyn FnMut() -> bool,
    ) -> Result<Vec<f32>, Streamfehler> {
        let ende = anfang
            .checked_add(laenge)
            .filter(|_| laenge > 0)
            .ok_or(Streamfehler::UngueltigerBlock)?;
        if self.info.frames.is_none_or(|frames| ende > frames) {
            return Err(Streamfehler::UngueltigerBlock);
        }
        let samples = usize::try_from(laenge)
            .ok()
            .and_then(|n| n.checked_mul(2))
            .ok_or(Streamfehler::UngueltigerBlock)?;
        if samples > max_bytes / size_of::<f32>() {
            return Err(Streamfehler::UngueltigerBlock);
        }
        let mut pcm = Vec::new();
        pcm.try_reserve_exact(samples)
            .map_err(|_| Streamfehler::KeinSpeicher(samples as u64 * size_of::<f32>() as u64))?;
        let pfad = self.pfad();
        let zugriff = match &self.anker {
            Some(anker) => Zugriff::Anker(anker, pfad, self.fassung.laenge),
            None => Zugriff::Pfad(pfad),
        };
        let mut cursor = anfang;
        // Die Bloecke eines Ausschnitts folgen aufeinander: Der Decoder des einen dekodiert den
        // naechsten weiter, statt neu zu oeffnen und zu suchen (bei AAC: vom Dateianfang).
        let mut warm: Option<WarmerDecoder> = None;
        while cursor < ende {
            if soll_abbrechen() {
                return Err(Streamfehler::Abgebrochen);
            }
            let block_von = cursor / u64::from(PCM_BLOCK_FRAMES) * u64::from(PCM_BLOCK_FRAMES);
            let vorher = warm
                .take()
                .filter(|w| w.naechster == block_von)
                .or_else(|| self.warm.as_deref().and_then(|p| p.nimm(block_von)));
            let (block, nachher) =
                dekodiere_block_warm(&zugriff, vorher, block_von, soll_abbrechen)?;
            warm = nachher;
            let bis = ende.min(block_von.saturating_add(u64::from(block.frames())));
            if bis <= cursor {
                return Err(Streamfehler::UngueltigerBlock);
            }
            for frame in cursor..bis {
                if frame.is_multiple_of(4_096) && soll_abbrechen() {
                    return Err(Streamfehler::Abgebrochen);
                }
                let (links, rechts) = block.frame(frame).ok_or(Streamfehler::UngueltigerBlock)?;
                pcm.extend_from_slice(&[links, rechts]);
            }
            cursor = bis;
        }
        if !zugriff.unveraendert(&self.fassung)? {
            return Err(Streamfehler::QuelleGeaendert);
        }
        if let (Some(platz), Some(w)) = (self.warm.as_deref(), warm) {
            platz.lege(w);
        }
        Ok(pcm)
    }

    /// Der Aufrufer hält bereits einen budgetierten Renderworker und reserviert Block plus Decoderarbeit.
    /// Kein weiterer Brokerjob: auch ein Haushalt mit einem CPU-Platz bleibt fortschrittsfähig.
    pub(crate) fn block_im_renderworker(
        &self,
        von_frame: u64,
        abbruch: &mut dyn FnMut() -> bool,
    ) -> Result<PcmBlock, Streamfehler> {
        let anker = self.anker.as_ref().ok_or(Streamfehler::QuelleGeaendert)?;
        let zugriff = Zugriff::Anker(anker, self.pfad(), self.fassung.laenge);
        let vorher = self.warm.as_deref().and_then(|p| p.nimm(von_frame));
        let (block, nachher) = dekodiere_block_warm(&zugriff, vorher, von_frame, abbruch)?;
        if !zugriff.unveraendert(&self.fassung)? {
            return Err(Streamfehler::QuelleGeaendert);
        }
        if let (Some(platz), Some(w)) = (self.warm.as_deref(), nachher) {
            platz.lege(w);
        }
        Ok(block)
    }

    pub fn blockschluessel(&self, von_frame: u64) -> Ressourcenschluessel {
        blockschluessel(self.schluessel.clone(), von_frame)
    }
}

fn blockschluessel(quelle: Quellschluessel, von_frame: u64) -> Ressourcenschluessel {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for teil in [von_frame, u64::from(PCM_BLOCK_FRAMES)] {
        for byte in teil.to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x100_0000_01b3);
        }
    }
    Ressourcenschluessel {
        quelle,
        art: Ressourcenart::PcmFenster,
        verfahrens_revision: PCM_STREAM_VERFAHREN_REVISION,
        parameter_digest: hash,
    }
}

#[derive(Debug)]
pub struct PcmBlock {
    von_frame: u64,
    pcm: Box<[f32]>,
}

impl PcmBlock {
    fn neu(von_frame: u64, pcm: Vec<f32>) -> Result<Self, Streamfehler> {
        if !pcm.len().is_multiple_of(2) || pcm.len() > PCM_BLOCK_FRAMES as usize * 2 {
            return Err(Streamfehler::UngueltigerBlock);
        }
        Ok(Self {
            von_frame,
            pcm: pcm.into_boxed_slice(),
        })
    }

    pub fn von_frame(&self) -> u64 {
        self.von_frame
    }

    pub fn frames(&self) -> u32 {
        (self.pcm.len() / 2) as u32
    }

    pub fn bytes(&self) -> u64 {
        self.pcm.len() as u64 * size_of::<f32>() as u64
    }

    #[inline]
    pub fn frame(&self, absolut: u64) -> Option<(f32, f32)> {
        let lokal = absolut.checked_sub(self.von_frame)?;
        if lokal >= u64::from(self.frames()) {
            return None;
        }
        let basis = usize::try_from(lokal).ok()?.checked_mul(2)?;
        Some((self.pcm[basis], self.pcm[basis + 1]))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Blockwunsch {
    pub deck: u8,
    pub epoche: u64,
    pub slot: u8,
    pub von_frame: u64,
    pub absicht_generation: u64,
}

impl Blockwunsch {
    fn bedarf(self, quelle: &PcmQuelle) -> Bedarf {
        blockbedarf(
            quelle,
            self.von_frame,
            Jobklasse::HoerbaresVorladen,
            // Ein Bereich je Ringslot: Mehrere Bloecke derselben Epoche sind
            // verschiedene Absichten und duerfen einander nicht ersetzen.
            Some(Absicht {
                bereich: format!("deck:{}:pcm:{}", self.deck, self.slot),
                generation: self.absicht_generation,
            }),
        )
    }
}

fn blockbedarf(
    quelle: &PcmQuelle,
    von_frame: u64,
    klasse: Jobklasse,
    absicht: Option<Absicht>,
) -> Bedarf {
    Bedarf {
        klasse,
        cpu_einheiten: 1,
        io_einheiten: 1,
        bytes_spitze: PCM_BLOCK_ARBEIT_MAX_BYTES,
        bytes_ergebnis_max: PCM_BLOCK_BYTES_MAX,
        ergebnis: Some(quelle.blockschluessel(von_frame)),
        absicht,
    }
}

/// Die Epoche steht in jedem einzelnen [`Blockwunsch`]; der Plan traegt sie
/// nicht noch einmal.
#[derive(Clone, Debug)]
pub struct Vorhalteplan {
    pub erwartet: [Option<u64>; VORHALTE_SLOTS],
    pub wuensche: Vec<Blockwunsch>,
    pub freigeben: Vec<u8>,
}

/// Reine Steuerpfadplanung. `cursor_fortschreiben` erhoeht die Epoche nicht;
/// explizite Spruenge und semantische Aenderungen tun es immer.
#[derive(Debug)]
pub struct StreamSteuerung {
    deck: u8,
    epoche: u64,
    naechste_absicht: u64,
    cursor: u64,
    frames_gesamt: Option<u64>,
    richtung: Richtung,
    schleife: Option<Framebereich>,
    slots: [Option<u64>; VORHALTE_SLOTS],
}

impl StreamSteuerung {
    pub fn neu(deck: u8, info: Quelleninfo) -> Result<Self, Streamfehler> {
        if usize::from(deck) >= DECKS_MAX || info.abtastrate == 0 || info.kanaele == 0 {
            return Err(Streamfehler::UngueltigeQuelle);
        }
        Ok(Self {
            deck,
            epoche: 1,
            naechste_absicht: 1,
            cursor: 0,
            frames_gesamt: info.frames,
            richtung: Richtung::Vorwaerts,
            schleife: None,
            slots: [None; VORHALTE_SLOTS],
        })
    }

    /// Im Betrieb traegt jeder [`Blockwunsch`] seine Epoche selbst mit; nur
    /// die Proben fragen die Steuerung danach.
    #[cfg(test)]
    pub fn epoche(&self) -> u64 {
        self.epoche
    }

    pub fn cursor_fortschreiben(&mut self, frame: u64) -> Vorhalteplan {
        self.cursor = self.begrenze_cursor(frame);
        self.plane()
    }

    /// Der Kopf, an dem die Steuerung gerade plant — im Betrieb fragt ihn
    /// niemand (die Pumpe gibt ihn vor), nur die Proben.
    #[cfg(test)]
    pub fn cursor(&self) -> u64 {
        self.cursor
    }

    /// Die Bloecke, die am Kopf fuer „bereit" da sein muessen — der Block am
    /// Kopf zuerst (siehe [`kritische_bloecke`]).
    pub fn kritische(&self) -> Vec<u64> {
        kritische_bloecke(self.cursor, self.frames_gesamt, self.schleife)
    }

    /// Sortiert Wuensche stabil in die Abholreihenfolge am aktuellen Kopf
    /// ([`hoerrang`]): erst die kritischen, dann die Hoerreihenfolge. Die Pumpe setzt
    /// eine Runde aus Cursorplan und Wiederholungen zusammen; jeder Teil ist fuer sich
    /// sortiert, die Verkettung nicht. Ohne diese Sortierung bekaeme ein Sprung, der
    /// einen noch laufenden Folgeblock der alten Absicht abbricht, ihn erst als
    /// Wiederholung hinter allen neuen Bloecken zurueck.
    pub fn sortiere_nach_hoerrang(&self, wuensche: &mut [Blockwunsch]) {
        let kritisch = self.kritische();
        let gewuenscht = gewuenschte_bloecke(
            self.cursor,
            self.frames_gesamt,
            self.schleife,
            self.richtung,
        );
        wuensche.sort_by_key(|w| hoerrang(w.von_frame, &kritisch, &gewuenscht));
    }

    /// Der Steuerpfad setzt den Kopf ueber `cursor_fortschreiben`; einen eigenen
    /// Sprungbefehl ruft das Deck nicht.
    #[cfg(test)]
    pub fn springen(&mut self, frame: u64) -> Vorhalteplan {
        self.neue_epoche();
        self.cursor = self.begrenze_cursor(frame);
        self.plane()
    }

    /// Wie [`Self::springen`]: vom Deck nicht gerufen.
    #[cfg(test)]
    pub fn setze_richtung(&mut self, richtung: Richtung) -> Vorhalteplan {
        if self.richtung != richtung {
            self.richtung = richtung;
            self.neue_epoche();
        }
        self.plane()
    }

    pub fn setze_schleife(
        &mut self,
        schleife: Option<Framebereich>,
    ) -> Result<Vorhalteplan, Streamfehler> {
        if let (Some(frames), Some(bereich)) = (self.frames_gesamt, schleife)
            && (bereich.von >= frames || bereich.bis > frames)
        {
            return Err(Streamfehler::UngueltigeSchleife);
        }
        if self.schleife != schleife {
            self.schleife = schleife;
            self.neue_epoche();
            self.cursor = self.begrenze_cursor(self.cursor);
        }
        Ok(self.plane())
    }

    fn neue_epoche(&mut self) {
        self.epoche = self.epoche.wrapping_add(1).max(1);
        // Slots werden absichtlich nicht blind geleert: Ein Block, der nach
        // Richtungswechsel weiterhin gebraucht wird, bleibt sofort lesbar.
    }

    fn begrenze_cursor(&self, frame: u64) -> u64 {
        if let Some(schleife) = self.schleife {
            if schleife.enthaelt(frame) {
                frame
            } else {
                schleife.normalisiere(frame.max(schleife.von))
            }
        } else if let Some(frames) = self.frames_gesamt {
            frame.min(frames.saturating_sub(1))
        } else {
            frame
        }
    }

    fn plane(&mut self) -> Vorhalteplan {
        let gewuenscht = gewuenschte_bloecke(
            self.cursor,
            self.frames_gesamt,
            self.schleife,
            self.richtung,
        );
        let erwartet = slots_zuweisen(&self.slots, &gewuenscht);

        let mut wuensche = Vec::with_capacity(VORHALTE_SLOTS);
        let mut freigeben = Vec::with_capacity(VORHALTE_SLOTS);
        for (slot, &soll) in erwartet.iter().enumerate() {
            if self.slots[slot] == soll {
                continue;
            }
            if self.slots[slot].is_some() {
                freigeben.push(slot as u8);
            }
            self.slots[slot] = soll;
            if let Some(von_frame) = soll {
                let generation = self.naechste_absicht;
                self.naechste_absicht = self.naechste_absicht.wrapping_add(1).max(1);
                wuensche.push(Blockwunsch {
                    deck: self.deck,
                    epoche: self.epoche,
                    slot: slot as u8,
                    von_frame,
                    absicht_generation: generation,
                });
            }
        }
        // Hoerreihenfolge statt Slotreihenfolge - aber zuerst das, was fuer „bereit" am
        // Kopf da sein muss: der Block am Kopf und, kurz vor einer Blockgrenze, sein
        // Nachbar. Alles Uebrige darf den lesbaren Anfang nicht aufhalten.
        let kritisch = kritische_bloecke(self.cursor, self.frames_gesamt, self.schleife);
        wuensche.sort_by_key(|w| hoerrang(w.von_frame, &kritisch, &gewuenscht));
        Vorhalteplan {
            erwartet,
            wuensche,
            freigeben,
        }
    }
}

/// Der bevorzugte Slot eines Blocks: sein Index modulo der Slotzahl. Ein
/// linear laufender Kopf haelt sechs aufeinanderfolgende Bloecke, und die haben
/// sechs verschiedene Reste — jeder liegt in seinem eigenen Slot.
fn slot_fuer(von_frame: u64) -> usize {
    ((von_frame / u64::from(PCM_BLOCK_FRAMES)) % VORHALTE_SLOTS as u64) as usize
}

/// Verteilt die gewuenschten Bloecke auf die Slots — jeder auf einen eigenen.
///
/// Die reine Modulorechnung (`slot_fuer`) genuegt nur, solange die gewuenschten
/// Bloecke aufeinanderfolgen. Eine Schleife ueber sieben Bloecke wickelt aber: Mit
/// dem Kopf im letzten Block sind Block 6, der Anfang (Block 0) und seine Nachbarn
/// gewuenscht — 6 und 0 haben denselben Rest.
fn slots_zuweisen(
    bisher: &[Option<u64>; VORHALTE_SLOTS],
    gewuenscht: &[u64],
) -> [Option<u64>; VORHALTE_SLOTS] {
    let mut neu = [None; VORHALTE_SLOTS];
    let mut platziert = [false; VORHALTE_SLOTS];
    debug_assert!(gewuenscht.len() <= VORHALTE_SLOTS);
    let anzahl = gewuenscht.len().min(VORHALTE_SLOTS);
    for (i, &von) in gewuenscht.iter().take(anzahl).enumerate() {
        if let Some(slot) = bisher.iter().position(|s| *s == Some(von)) {
            neu[slot] = Some(von);
            platziert[i] = true;
        }
    }
    for (i, &von) in gewuenscht.iter().take(anzahl).enumerate() {
        let bevorzugt = slot_fuer(von);
        if !platziert[i] && neu[bevorzugt].is_none() {
            neu[bevorzugt] = Some(von);
            platziert[i] = true;
        }
    }
    for (i, &von) in gewuenscht.iter().take(anzahl).enumerate() {
        if platziert[i] {
            continue;
        }
        if let Some(frei) = neu.iter().position(Option::is_none) {
            neu[frei] = Some(von);
        }
    }
    neu
}

/// Die Bloecke, die fuer „bereit" am Kopf `cursor` da sein muessen — als Beginn in
/// Frames, der Block am Kopf zuerst.
///
/// „Bereit" heisst: das Fenster des Lesekopfs um den Kopf
/// ([`LESE_HINTEN_FRAMES`] zurueck, [`LESE_VORN_FRAMES`] voraus) und
/// [`BEREIT_VORLAUF_FRAMES`] dahinter sind lesbar. Das ist ein Block; kurz hinter
/// einer Blockgrenze (der Rueckgriff reicht in den Block davor) oder kurz davor
/// (der Vorlauf reicht in den naechsten) sind es zwei — die Strecke ist kuerzer als
/// ein Block.
pub fn kritische_bloecke(
    cursor: u64,
    frames_gesamt: Option<u64>,
    schleife: Option<Framebereich>,
) -> Vec<u64> {
    let block = u64::from(PCM_BLOCK_FRAMES);
    let hinten = cursor.saturating_sub(LESE_HINTEN_FRAMES);
    let mut vorn = cursor.saturating_add(2 + BEREIT_VORLAUF_FRAMES);
    // Die Stellen an der Naht, in der Reihenfolge ihrer Dringlichkeit: das Fenster hinter dem
    // Schleifenende, das Wrap-Ziel, dessen vorderes und dessen hinteres Fensterende.
    let mut naht: [Option<u64>; 4] = [None; 4];
    if let Some(s) = schleife
        && cursor < s.bis
        && vorn >= s.bis
    {
        let ziel = s.von + (vorn - s.bis) % (s.bis - s.von);
        naht = [
            Some((s.bis - 1).saturating_add(LESE_VORN_FRAMES)),
            Some(ziel),
            Some(ziel.saturating_add(LESE_VORN_FRAMES)),
            Some(s.von.saturating_sub(LESE_HINTEN_FRAMES)),
        ];
        vorn = s.bis - 1;
    }
    let letzte = frames_gesamt.map(|frames| frames.saturating_sub(1));
    let klemme = |stelle: u64| letzte.map_or(stelle, |l| stelle.min(l));
    let mut bloecke: Vec<u64> = Vec::with_capacity(6);
    for stelle in [Some(cursor), Some(hinten), Some(klemme(vorn))]
        .into_iter()
        .chain(naht.map(|n| n.map(klemme)))
        .flatten()
    {
        let von = stelle / block * block;
        if !bloecke.contains(&von) {
            bloecke.push(von);
        }
    }
    bloecke
}

/// Die zwei Bloecke (als Index), die das Fenster des Lesekopfs am Kopf `cursor`
/// beruehrt — der, in den der Rueckgriff reicht, und der, in den der Vorgriff
/// reicht. Linear gerechnet, ohne Wrap: Der Lesekopf liest `ganz − hd + 1
/// ..= ganz + hd` und kennt keine Schleife; am Schleifenende reicht das Fenster
/// also hinter `bis`, am Anfang vor `von`. Hinter dem Dateiende ist Randstille.
fn fensterbloecke(cursor: u64, frames_gesamt: Option<u64>) -> [u64; 2] {
    let block = u64::from(PCM_BLOCK_FRAMES);
    let vorn = cursor.saturating_add(LESE_VORN_FRAMES);
    let vorn = frames_gesamt.map_or(vorn, |frames| vorn.min(frames.saturating_sub(1)));
    [
        cursor.saturating_sub(LESE_HINTEN_FRAMES) / block,
        vorn / block,
    ]
}

/// Rang eines Blocks in der Abholreihenfolge: erst die kritischen Bloecke (in
/// der Reihenfolge von [`kritische_bloecke`]), danach die Hoerreihenfolge.
fn hoerrang(von_frame: u64, kritisch: &[u64], gewuenscht: &[u64]) -> usize {
    if let Some(rang) = kritisch.iter().position(|von| *von == von_frame) {
        return rang;
    }
    kritisch.len().saturating_add(
        gewuenscht
            .iter()
            .position(|von| *von == von_frame)
            .unwrap_or(usize::MAX / 2),
    )
}

/// Die Bloecke, die der Vorhalt am Kopf `cursor` haelt — in der Reihenfolge, in der sie
/// gebraucht werden: der Block am Kopf, vier in Spielrichtung (in einer Schleife gewickelt),
/// einer dahinter; dazu, was das Fenster des Lesekopfs braucht. Hoechstens
/// [`VORHALTE_SLOTS`].
fn gewuenschte_bloecke(
    cursor: u64,
    frames_gesamt: Option<u64>,
    schleife: Option<Framebereich>,
    richtung: Richtung,
) -> Vec<u64> {
    let block = u64::from(PCM_BLOCK_FRAMES);
    let (erster, letzter) = if let Some(s) = schleife {
        (s.von / block, s.bis.saturating_sub(1) / block)
    } else {
        (
            0,
            frames_gesamt
                .map(|frames| frames.saturating_sub(1) / block)
                .unwrap_or(u64::MAX / block),
        )
    };
    let aktuell = (cursor / block).clamp(erster, letzter);
    let mut indexe: Vec<u64> = Vec::with_capacity(2 * VORHALTE_SLOTS);
    indexe.push(aktuell);
    for abstand in 1..=VORAUS_BLOECKE as u64 {
        let kandidat = schritt_index(
            aktuell,
            abstand,
            richtung,
            erster,
            letzter,
            schleife.is_some(),
        );
        if let Some(index) = kandidat
            && !indexe.contains(&index)
        {
            indexe.push(index);
        }
    }
    // Wie viele Eintraege die Folge nach vorn hat: Der Rand der Schleife gehoert in sie, nicht in
    // den Block dahinter.
    let voraus = indexe.len();
    let rueckrichtung = match richtung {
        Richtung::Vorwaerts => Richtung::Rueckwaerts,
        Richtung::Rueckwaerts => Richtung::Vorwaerts,
    };
    for abstand in 1..=HINTER_BLOECKE as u64 {
        let kandidat = schritt_index(
            aktuell,
            abstand,
            rueckrichtung,
            erster,
            letzter,
            schleife.is_some(),
        );
        if let Some(index) = kandidat
            && !indexe.contains(&index)
        {
            indexe.push(index);
        }
    }

    let mut geschuetzt: Vec<u64> = vec![aktuell];

    // 1. Der Rand der Schleife, hinter dem Block `letzter` der Folge (die Naht).
    if richtung == Richtung::Vorwaerts
        && let Some(s) = schleife
        && let Some(naht) = indexe[..voraus].iter().position(|&index| index == letzter)
    {
        let letzte_stelle = frames_gesamt.map_or(u64::MAX, |frames| frames.saturating_sub(1));
        let hinter_dem_ende = (s.bis - 1)
            .saturating_add(LESE_VORN_FRAMES)
            .min(letzte_stelle)
            / block;
        let vor_dem_anfang = s
            .von
            .checked_sub(LESE_HINTEN_FRAMES)
            .map(|stelle| stelle / block);
        let raender = [
            Some(hinter_dem_ende).filter(|&index| index != (s.bis - 1) / block),
            vor_dem_anfang.filter(|&index| index != s.von / block),
        ];
        let mut eingefuegt = 0;
        for rand in raender.into_iter().flatten() {
            geschuetzt.push(rand);
            if !indexe.contains(&rand) {
                indexe.insert(naht + 1 + eingefuegt, rand);
                eingefuegt += 1;
            }
        }
    }

    // 2. Das Fenster am Kopf und, in Spielrichtung, alles Kritische: direkt hinter den Kopf.
    let mut pflicht: Vec<u64> = fensterbloecke(cursor, frames_gesamt).to_vec();
    if richtung == Richtung::Vorwaerts {
        pflicht.extend(
            kritische_bloecke(cursor, frames_gesamt, schleife)
                .iter()
                .map(|von| von / block),
        );
    }
    let mut fehlend: Vec<u64> = Vec::new();
    for index in pflicht {
        if !geschuetzt.contains(&index) {
            geschuetzt.push(index);
        }
        if !indexe.contains(&index) && !fehlend.contains(&index) {
            fehlend.push(index);
        }
    }
    indexe.splice(1..1, fehlend);

    // 3. Mehr als sechs gibt es nicht: von hinten das Letzte, das nicht geschuetzt ist.
    while indexe.len() > VORHALTE_SLOTS {
        match indexe.iter().rposition(|index| !geschuetzt.contains(index)) {
            Some(stelle) => {
                indexe.remove(stelle);
            }
            None => break,
        }
    }
    indexe.into_iter().map(|index| index * block).collect()
}

fn schritt_index(
    aktuell: u64,
    abstand: u64,
    richtung: Richtung,
    erster: u64,
    letzter: u64,
    wickeln: bool,
) -> Option<u64> {
    let breite = letzter.saturating_sub(erster).saturating_add(1);
    if breite == 0 {
        return None;
    }
    match richtung {
        Richtung::Vorwaerts => {
            let versatz = aktuell.saturating_sub(erster);
            if wickeln {
                Some(erster + (versatz % breite + abstand % breite) % breite)
            } else if abstand <= letzter.saturating_sub(aktuell) {
                Some(aktuell + abstand)
            } else {
                None
            }
        }
        Richtung::Rueckwaerts => {
            let versatz = aktuell.saturating_sub(erster);
            if wickeln {
                let schritt = abstand % breite;
                Some(erster + (versatz % breite + breite - schritt) % breite)
            } else if abstand <= versatz {
                Some(aktuell - abstand)
            } else {
                None
            }
        }
    }
}

/// Steuerpfadbesitz der Leihen. Alte Slotbelegungen werden hier ersetzt und
/// fallen damit ausserhalb des Audiocallbacks. Die Momentaufnahme klont nur
/// kleine Arc-Anker; der Cache behaelt stets einen weiteren starken Verweis.
pub struct StreamVorhalt {
    steuerung: StreamSteuerung,
    bloecke: [Option<RessourcenLeihe<PcmBlock>>; VORHALTE_SLOTS],
    angefordert: [Option<Blockwunsch>; VORHALTE_SLOTS],
}

impl StreamVorhalt {
    pub fn neu(deck: u8, info: Quelleninfo) -> Result<Self, Streamfehler> {
        Ok(Self {
            steuerung: StreamSteuerung::neu(deck, info)?,
            bloecke: std::array::from_fn(|_| None),
            angefordert: [None; VORHALTE_SLOTS],
        })
    }

    pub fn steuerung_mut(&mut self) -> &mut StreamSteuerung {
        &mut self.steuerung
    }

    pub fn plan_uebernehmen(&mut self, plan: &Vorhalteplan) {
        for slot in 0..VORHALTE_SLOTS {
            let stimmt = self.bloecke[slot]
                .as_ref()
                .is_some_and(|block| Some(block.von_frame()) == plan.erwartet[slot]);
            if !stimmt {
                self.bloecke[slot] = None;
            }
            if self.angefordert[slot]
                .is_some_and(|wunsch| Some(wunsch.von_frame) != plan.erwartet[slot])
            {
                self.angefordert[slot] = None;
            }
        }
        for &wunsch in &plan.wuensche {
            let slot = usize::from(wunsch.slot);
            if slot < VORHALTE_SLOTS && Some(wunsch.von_frame) == plan.erwartet[slot] {
                self.angefordert[slot] = Some(wunsch);
            }
        }
    }

    /// Quittiert einen fehlgeschlagenen Brokerwunsch. Nur exakt der noch
    /// laufende Wunsch darf den Slot wieder freigeben; ein spaeter Fehler aus
    /// einer alten Generation kann keinen neueren Retry ausradieren.
    pub fn block_fehlgeschlagen(&mut self, wunsch: Blockwunsch) -> bool {
        let slot = usize::from(wunsch.slot);
        if slot >= VORHALTE_SLOTS || self.angefordert[slot] != Some(wunsch) {
            return false;
        }
        self.angefordert[slot] = None;
        true
    }

    /// Plant nur erwartete Slots neu, die weder resident noch gerade
    /// angefordert sind. Jeder Retry erhaelt eine frische Absichtsgeneration;
    /// wiederholtes Pumpen waehrend eines laufenden Versuchs bleibt leer.
    pub fn fehlende_neu_anfordern(&mut self) -> Vorhalteplan {
        let erwartet = self.steuerung.slots;
        let hoerreihenfolge = gewuenschte_bloecke(
            self.steuerung.cursor,
            self.steuerung.frames_gesamt,
            self.steuerung.schleife,
            self.steuerung.richtung,
        );
        let mut wuensche = Vec::with_capacity(VORHALTE_SLOTS);
        for (slot, &soll) in erwartet.iter().enumerate() {
            let Some(von_frame) = soll else {
                continue;
            };
            let vorhanden = self.bloecke[slot]
                .as_ref()
                .is_some_and(|block| block.von_frame() == von_frame);
            if vorhanden || self.angefordert[slot].is_some() {
                continue;
            }
            let generation = self.steuerung.naechste_absicht;
            self.steuerung.naechste_absicht =
                self.steuerung.naechste_absicht.wrapping_add(1).max(1);
            wuensche.push(Blockwunsch {
                deck: self.steuerung.deck,
                epoche: self.steuerung.epoche,
                slot: slot as u8,
                von_frame,
                absicht_generation: generation,
            });
        }
        let kritisch = self.steuerung.kritische();
        wuensche.sort_by_key(|wunsch| hoerrang(wunsch.von_frame, &kritisch, &hoerreihenfolge));
        let plan = Vorhalteplan {
            erwartet,
            wuensche,
            freigeben: Vec::new(),
        };
        self.plan_uebernehmen(&plan);
        plan
    }

    /// Ob alle Bloecke da sind, die am Kopf fuer „bereit" gebraucht werden
    /// ([`StreamSteuerung::kritische`]) — der Zeitpunkt, an dem ein Fenster
    /// veroeffentlicht werden muss, auch wenn der Rest des Vorhalts noch fehlt.
    pub fn kritisch_bereit(&self) -> bool {
        // Gesucht wird in allen Slots: Ein Block liegt nicht zwingend auf
        // seinem Modulo-Platz (`slots_zuweisen`).
        self.steuerung.kritische().iter().all(|&von| {
            self.bloecke
                .iter()
                .flatten()
                .any(|block| block.von_frame() == von)
        })
    }

    /// Ob ein Wunsch noch gilt: Sein Ringslot erwartet genau diesen Block. Ein
    /// Wunsch, den ein spaeterer Plan ueberschrieben hat, ist keine Arbeit mehr
    /// wert.
    pub fn wunsch_gilt(&self, wunsch: Blockwunsch) -> bool {
        self.erwartet(wunsch, wunsch.von_frame)
    }

    /// Ein Ergebnis aus einer alten Epoche darf ankommen, wenn exakt derselbe
    /// unveraenderliche Quellblock weiterhin erwartet wird. Das entspricht der
    /// Brokerregel, einen identischen Produzenten bei neuer Absicht zu teilen, und
    /// verhindert eine unnoetige Decodewiederholung.
    pub fn block_uebernehmen(
        &mut self,
        wunsch: Blockwunsch,
        block: RessourcenLeihe<PcmBlock>,
    ) -> bool {
        if !self.erwartet(wunsch, block.von_frame()) {
            return false;
        }
        let slot = usize::from(wunsch.slot);
        self.bloecke[slot] = Some(block);
        self.angefordert[slot] = None;
        true
    }

    fn erwartet(&self, wunsch: Blockwunsch, block_von: u64) -> bool {
        let slot = usize::from(wunsch.slot);
        slot < VORHALTE_SLOTS
            && wunsch.deck == self.steuerung.deck
            && self.steuerung.slots[slot] == Some(wunsch.von_frame)
            && block_von == wunsch.von_frame
    }

    pub fn momentaufnahme(&self) -> StreamMomentaufnahme {
        StreamMomentaufnahme {
            epoche: self.steuerung.epoche,
            bloecke: std::array::from_fn(|slot| self.bloecke[slot].clone()),
        }
    }

    /// Welche Bloecke der Steuerpfad jetzt haelt (Beginn je Slot) — auch
    /// die, die noch in keinem veroeffentlichten Fenster stehen. Der Vergleich
    /// mit [`StreamMomentaufnahme::belegung`] sagt, ob ein neues Fenster dem
    /// Deck etwas bringt.
    pub fn belegung(&self) -> [Option<u64>; VORHALTE_SLOTS] {
        std::array::from_fn(|slot| self.bloecke[slot].as_ref().map(|block| block.von_frame()))
    }
}

/// Unveraenderliche Callbackansicht. `frame` ist reine Indexrechnung ueber
/// vorgehaltenen Leihen.
///
/// Sie traegt bewusst keine Loop- oder Richtungssemantik: Das Deck
/// (`deck/player.rs`) rechnet seine naechste Leseposition selbst und fragt
/// hier nur nach dem Sample an einem absoluten Frame.
pub struct StreamMomentaufnahme {
    pub epoche: u64,
    bloecke: [Option<RessourcenLeihe<PcmBlock>>; VORHALTE_SLOTS],
}

impl StreamMomentaufnahme {
    /// Tatsaechlich gepinnte PCM-Nutzdaten dieses Fensters. Jeder Ringslot
    /// besitzt hoechstens einen Block; die Zahl bleibt unabhaengig von der
    /// Gesamtdauer der Quelle.
    pub fn residente_bytes(&self) -> u64 {
        self.bloecke
            .iter()
            .flatten()
            .map(|block| block.bytes())
            .sum()
    }

    /// Das Sample an einem absoluten Frame — Callbackpfad: eine Indexrechnung
    /// ueber vorgehaltene Leihen, ohne Allokation, ohne Schloss, ohne I/O.
    ///
    /// Der Normalfall trifft beim ersten Blick: Der Block liegt auf seinem Modulo-Platz (`slot_fuer`).
    /// Nur wenn dort ein anderer liegt, sieht er in den uebrigen hoechstens fuenf Slots nach.
    #[inline]
    pub fn frame(&self, frame: u64) -> Option<(f32, f32)> {
        let bevorzugt = slot_fuer(frame);
        if let Some(sample) = self.bloecke[bevorzugt]
            .as_ref()
            .and_then(|block| block.frame(frame))
        {
            return Some(sample);
        }
        for (slot, block) in self.bloecke.iter().enumerate() {
            if slot == bevorzugt {
                continue;
            }
            if let Some(sample) = block.as_ref().and_then(|block| block.frame(frame)) {
                return Some(sample);
            }
        }
        None
    }

    /// Welcher Block in welchem Slot liegt (sein Beginn in Frames). Der
    /// Steuerpfad rechnet daraus den Vorrat am Kopf, ohne das Fenster zu
    /// durchsuchen.
    pub fn belegung(&self) -> [Option<u64>; VORHALTE_SLOTS] {
        std::array::from_fn(|slot| self.bloecke[slot].as_ref().map(|block| block.von_frame()))
    }
}

/// Wie viele Frames ab `position` ohne Luecke lesbar sind, gedeckelt bei
/// [`VORRAT_DECKEL_FRAMES`] — der Wert hinter `pcmVorratFrames`.
///
/// `belegung` ist der Beginn des Blocks je Slot
/// ([`StreamMomentaufnahme::belegung`]).
pub fn vorrat_frames(
    belegung: &[Option<u64>; VORHALTE_SLOTS],
    position: u64,
    frames_gesamt: u64,
    schleife: Option<Framebereich>,
) -> u64 {
    let block = u64::from(PCM_BLOCK_FRAMES);
    let da = |von: u64| belegung.iter().flatten().any(|b| *b == von);
    let grenze = schleife.map_or(frames_gesamt, |s| s.bis.min(frames_gesamt));
    if position >= grenze {
        return VORRAT_DECKEL_FRAMES;
    }
    let mut bis = position;
    let mut gezaehlt = 0;
    while bis < grenze && gezaehlt <= VORHALTE_SLOTS {
        let von = bis / block * block;
        if !da(von) {
            break;
        }
        bis = (von + block).min(grenze);
        gezaehlt += 1;
    }
    let vorrat = (bis - position).min(VORRAT_DECKEL_FRAMES);
    if bis < grenze {
        return vorrat;
    }
    let schleife_steht = schleife.is_none_or(|s| {
        (s.von / block..=(s.bis.saturating_sub(1)) / block).all(|index| da(index * block))
    });
    if schleife_steht {
        VORRAT_DECKEL_FRAMES
    } else {
        vorrat
    }
}

/// Was ein Deck der Steuerseite ueber sein Warten auf PCM sagt: Der
/// Audiocallback schreibt, der Steuerpfad liest.
///
/// Nur Atomics, vor der ersten Wiedergabe angelegt: Im Callback gibt es dafuer kein
/// Schloss und keine Allokation, nur `store` und `fetch_add`. Jedes Deck des
/// Programms hat genau einen — er lebt so lange wie die Engine, und die
/// Streamquelle traegt nur einen Verweis darauf.
#[derive(Debug, Default)]
pub struct StreamZaehler {
    pub fehlframes: AtomicU64,
    /// Getrennte Luecken - zusammenhaengende stille Strecken (lebensdauer).
    pub luecken: AtomicU64,
    pub abbrueche: AtomicU64,
    /// Die laengste Luecke in Frames (maximum).
    pub laengste_luecke: AtomicU64,
    /// Abgeschlossene Wartezeiten von Start und Sprung (je Quelle).
    pub bereit_anzahl: AtomicU32,
    /// Die zuletzt abgeschlossene Wartezeit in Ausgabeframes (je Quelle).
    pub bereit_frames: AtomicU32,
    /// Ob das Deck gerade auf lesbares Material wartet - beim Start, bei
    /// einem Sprung oder in einer Luecke.
    pub wartet: AtomicBool,
}

/// Fordert genau einen festen PCM-Block beim globalen Broker an.
pub async fn block_anfordern(
    broker: &Laufzeitbroker,
    quelle: PcmQuelle,
    wunsch: Blockwunsch,
) -> Result<RessourcenLeihe<PcmBlock>, Brokerfehler> {
    let bedarf = wunsch.bedarf(&quelle);
    block_mit_bedarf_anfordern(broker, quelle, wunsch.von_frame, bedarf).await
}

/// Ob dieser Block jetzt sofort einen Worker bekaeme: Der Haushalt hat fuer ihn
/// freie Kapazitaet, und in seiner Klasse wartet niemand
/// ([`crate::ressourcen::Haushalt::wuerde_sofort_starten`]). Eine Auskunft, die der
/// Vorhalt eines Starts braucht, um freie Kapazitaet mitzunehmen, ohne einem
/// fremden Kopfblock den Platz wegzunehmen — angefordert wird danach ueber
/// [`block_anfordern`].
pub fn block_hat_sofort_platz(
    broker: &Laufzeitbroker,
    quelle: &PcmQuelle,
    wunsch: Blockwunsch,
) -> bool {
    broker
        .haushalt()
        .wuerde_sofort_starten(&wunsch.bedarf(quelle))
}

/// Fordert denselben immutable PCM-Block fuer Analyse, Schnitt oder Export
/// an, ohne dafuer eine Deckslot-Absicht zu erfinden. Dadurch teilen alle
/// Verbraucher den Inhalts-/Blockschluessel, waehrend nur der Aufrufer
/// entscheidet, welche eigene Absicht eine Hintergrundarbeit ersetzen darf.
pub async fn block_anfordern_mit(
    broker: &Laufzeitbroker,
    quelle: PcmQuelle,
    von_frame: u64,
    klasse: Jobklasse,
    absicht: Option<Absicht>,
) -> Result<RessourcenLeihe<PcmBlock>, Brokerfehler> {
    let bedarf = blockbedarf(&quelle, von_frame, klasse, absicht);
    block_mit_bedarf_anfordern(broker, quelle, von_frame, bedarf).await
}

// Im Test-Build steht der Trace zwischen `let ergebnis` und seiner Rueckgabe.
#[allow(clippy::let_and_return)]
async fn block_mit_bedarf_anfordern(
    broker: &Laufzeitbroker,
    quelle: PcmQuelle,
    von_frame: u64,
    bedarf: Bedarf,
) -> Result<RessourcenLeihe<PcmBlock>, Brokerfehler> {
    let pfad = quelle.fassung.kanonischer_pfad.clone();
    let fassung = quelle.fassung.clone();
    let anker = quelle.anker.clone();
    let warm = quelle.warm.clone();
    #[cfg(test)]
    let spur_name = pfad
        .file_name()
        .map(|n| n.to_string_lossy().into_owned())
        .unwrap_or_default();
    #[cfg(test)]
    let spur_block = von_frame / u64::from(PCM_BLOCK_FRAMES);
    #[cfg(test)]
    super::trace::ereignis(|| {
        format!(
            "anfordern {spur_name} Block {spur_block} ({:016x}), Absicht {:?}",
            bedarf.ergebnis.as_ref().map_or(0, |k| k.parameter_digest),
            bedarf.absicht
        )
    });
    let ergebnis = broker
        .anfordern(bedarf, move |schein| {
            let _fault = ProbeFaultWache::beginnen(schein.id(), von_frame);
            // Mit Griff (das Deck): Bytes und Kontrolle kommen aus der Datei,
            // die dieser Griff haelt — nicht aus der, die der Pfad gerade traegt.
            // Ohne Griff: Pfad und strenge Kontrolle ueber den Pfad.
            let zugriff = match &anker {
                Some(anker) => Zugriff::Anker(anker, &pfad, fassung.laenge),
                None => Zugriff::Pfad(&pfad),
            };
            // Ein warmer Decoder dieser Kopie, der genau hier ansetzt (oder, bei AAC, davor steht):
            // Dann wird weiterdekodiert statt neu geoeffnet und gesucht.
            let vorher = warm.as_deref().and_then(|w| w.nimm(von_frame));
            // Im Test-Build steht der Trace um den Decode.
            #[cfg(test)]
            super::trace::ereignis(|| {
                format!(
                    "job {} dekodiert Block {}",
                    schein.id().0,
                    von_frame / u64::from(PCM_BLOCK_FRAMES)
                )
            });
            let roh =
                dekodiere_block_warm(&zugriff, vorher, von_frame, &mut || schein.soll_abbrechen());
            #[cfg(test)]
            super::trace::ereignis(|| {
                format!(
                    "job {} fertig mit Block {}: {}",
                    schein.id().0,
                    von_frame / u64::from(PCM_BLOCK_FRAMES),
                    if roh.is_ok() {
                        "ok"
                    } else {
                        "abgebrochen oder gescheitert"
                    }
                )
            });
            let (block, nachher) = roh?;
            if !zugriff.unveraendert(&fassung)? {
                return Err(Streamfehler::QuelleGeaendert);
            }
            // Erst nach der Kontrolle wird der Decoder fuer den naechsten Block hingelegt.
            if let (Some(platz), Some(w)) = (warm.as_deref(), nachher) {
                platz.lege(w);
            }
            let bytes = block.bytes();
            if bytes > PCM_BLOCK_BYTES_MAX {
                return Err(Streamfehler::UngueltigerBlock);
            }
            Ok(Erzeugt::neu(block, bytes))
        })
        .await;
    #[cfg(test)]
    super::trace::ereignis(|| {
        format!(
            "ergebnis {spur_name} Block {spur_block}: {}",
            match &ergebnis {
                Ok(_) => "ok".to_string(),
                Err(fehler) => format!("{fehler:?}"),
            }
        )
    });
    ergebnis
}

/// So viele beschaedigte Pakete ueberspringt der Paketlauf, bevor er die
/// Quelle als unlesbar meldet. Ohne Grenze koennte ein Container, der denselben
/// Fehler ohne Fortschritt wiederholt, den Lauf endlos drehen.
const PAKET_LUECKEN_MAX: u64 = 64;

/// Derselbe Wortlaut wie `Abbruch::BeimLesen::grund()` im residenten Decoder
/// (`decode/symphonia.rs`). Absichtlich abgeschrieben statt geteilt: Dieses
/// Modul laesst sich einzeln mit `rustc` bauen und darf nichts aus
/// dem Engine-Baum ziehen.
const ABBRUCH_BEIM_LESEN: &str = "die Codec-Parameter mitten in der Datei wechseln \
     (verketteter OGG- oder MP4-Strom)";

/// Beide Zahlen bedeuten dasselbe wie im residenten Decoder. Keins von beidem ist
/// ein Fehler — der Track laedt, sagt aber, dass er ein Teilergebnis ist.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
struct Paketbilanz {
    uebersprungen: u64,
    abbruch: bool,
}

impl Paketbilanz {
    fn teilergebnis(self) -> Option<String> {
        if self.uebersprungen == 0 && !self.abbruch {
            return None;
        }
        let mut teile: Vec<String> = Vec::new();
        if self.abbruch {
            teile.push(format!(
                "abgebrochen vor dem Dateiende, weil {ABBRUCH_BEIM_LESEN}"
            ));
        }
        if self.uebersprungen == 1 {
            teile.push("ein beschädigtes Paket wurde übersprungen".to_string());
        } else if self.uebersprungen > 1 {
            teile.push(format!(
                "{} beschädigte Pakete wurden übersprungen",
                self.uebersprungen
            ));
        }
        Some(teile.join("; "))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum CodecPreroll {
    FromStart,
    Frames(u64),
}

impl CodecPreroll {
    fn seek_frame(self, target: u64) -> u64 {
        match self {
            Self::FromStart => 0,
            Self::Frames(frames) => target.saturating_sub(frames),
        }
    }
}

/// Vorlauf nach einem Decoderreset. AAC-LC braucht mindestens das vorherige
/// 1024er-Paket fuer Overlap und Fensterform. Sein privater PNS-Zufallsgenerator
/// haengt aber an allen vorherigen Rauschbaendern (aac/cpe.rs, common.rs,
/// ics/mod.rs).
fn codec_preroll(codec: AudioCodecId, rate: u32, channels: u16) -> CodecPreroll {
    if codec == CODEC_ID_AAC {
        return CodecPreroll::FromStart;
    }
    if codec != CODEC_ID_MP3 {
        return CodecPreroll::Frames(0);
    }
    let mpeg1 = rate >= 32_000;
    let (frame_samples, min_frame_bytes, reservoir_bytes, side_info_bytes): (u64, u64, u64, u64) =
        if mpeg1 {
            (
                1_152,
                144 * 32_000 / u64::from(rate.max(1)),
                511,
                if channels == 1 { 17 } else { 32 },
            )
        } else {
            (
                576,
                72 * 8_000 / u64::from(rate.max(1)),
                255,
                if channels == 1 { 9 } else { 17 },
            )
        };
    let payload_bytes = min_frame_bytes
        .saturating_sub(4 + 2 + side_info_bytes)
        .max(1);
    CodecPreroll::Frames((reservoir_bytes.div_ceil(payload_bytes) + 2) * frame_samples)
}

struct Geoeffnet {
    leser: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    spur_id: u32,
    zeitbasis: TimeBase,
    start: Timestamp,
    info: Quelleninfo,
    nachweis: Quellennachweis,
    preroll: CodecPreroll,
}

impl Geoeffnet {
    fn oeffne(pfad: &Path) -> Result<Self, Streamfehler> {
        let datei = File::open(pfad).map_err(|e| Streamfehler::Datei(e.to_string()))?;
        Self::oeffne_aus(pfad, Box::new(datei))
    }

    /// Wie [`Self::oeffne`], mit einer fertigen Quelle (der Griff einer
    /// Ladegeneration). Der Pfad liefert nur noch den Hinweis auf die Endung.
    fn oeffne_aus(pfad: &Path, datei: Box<dyn MediaSource>) -> Result<Self, Streamfehler> {
        let quelle = MediaSourceStream::new(datei, MediaSourceStreamOptions::default());
        let mut hint = Hint::new();
        if let Some(endung) = pfad.extension().and_then(|e| e.to_str()) {
            hint.with_extension(endung);
        }
        let leser = symphonia::default::get_probe()
            .probe(
                &hint,
                quelle,
                FormatOptions::default(),
                MetadataOptions::default(),
            )
            .map_err(|e| Streamfehler::Format(e.to_string()))?;
        let spur = leser
            .default_track(TrackType::Audio)
            .ok_or(Streamfehler::KeineAudiospur)?;
        let spur_id = spur.id;
        let start = spur.start_ts;
        let frames = spur.num_frames;
        // Encoder-Delay und Padding stehen im Container, nicht im PCM: bei MP3 im
        // LAME-Tag, bei MP4 in der Editliste. Die paketweisen `trim_start`/`trim_end`
        // weiter unten sind dieselbe Angabe, nur schon auf Pakete verteilt; sie
        // aufzuaddieren waere derselbe Wert auf dem teureren Weg.
        let enc_delay = spur.delay.unwrap_or(0);
        let enc_padding = spur.padding.unwrap_or(0);
        let Some(CodecParameters::Audio(parameter)) = spur.codec_params.clone() else {
            return Err(Streamfehler::KeineParameter);
        };
        let abtastrate = parameter
            .sample_rate
            .filter(|rate| *rate > 0)
            .ok_or(Streamfehler::KeineAbtastrate)?;
        let kanaele = parameter
            .channels
            .as_ref()
            .map(|kanaele| kanaele.count())
            .and_then(|n| u16::try_from(n).ok())
            .filter(|n| *n > 0)
            .ok_or(Streamfehler::KeineAbtastrate)?;
        let zeitbasis = spur
            .time_base
            .or_else(|| TimeBase::try_from_recip(abtastrate))
            .ok_or(Streamfehler::KeineAbtastrate)?;
        let mut optionen = AudioDecoderOptions::default();
        optionen.gapless = false;
        optionen.verify = false;
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(&parameter, &optionen)
            .map_err(|e| Streamfehler::Codec(e.to_string()))?;
        let preroll = codec_preroll(parameter.codec, abtastrate, kanaele);
        Ok(Self {
            leser,
            decoder,
            spur_id,
            zeitbasis,
            start,
            info: Quelleninfo {
                abtastrate,
                kanaele,
                frames,
            },
            nachweis: Quellennachweis {
                enc_delay,
                enc_padding,
                hinweis: None,
            },
            preroll,
        })
    }

    fn timestamp_fuer_frame(&self, frame: u64) -> Option<Timestamp> {
        let zeit = Time::try_from_secs_f64(frame as f64 / f64::from(self.info.abtastrate))?;
        let versatz = self.zeitbasis.calc_timestamp(zeit)?.get();
        Some(Timestamp::new(self.start.get().saturating_add(versatz)))
    }

    fn frame_fuer_timestamp(&self, timestamp: Timestamp) -> u64 {
        let versatz = timestamp.get().saturating_sub(self.start.get());
        if versatz <= 0 {
            return 0;
        }
        let zeit = self
            .zeitbasis
            .calc_time(Timestamp::new(versatz))
            .map(|zeit| zeit.as_secs_f64())
            .unwrap_or(0.0);
        (zeit * f64::from(self.info.abtastrate))
            .round()
            .clamp(0.0, u64::MAX as f64) as u64
    }

    /// Ermittelt die spielbare Laenge ohne PCM-Allokation. `Packet::dur`
    /// bezeichnet laut Symphonia ausschliesslich gueltige Frames; Encoder-
    /// Delay und Padding in `trim_start`/`trim_end` gehoeren gerade nicht zur
    /// Spielzeit und werden deshalb nicht ueber `block_dur()` addiert.
    ///
    /// `bilanz` haelt fest, was der Lauf unterwegs gesehen hat.
    fn frames_bis_eof(
        &mut self,
        bilanz: &mut Paketbilanz,
        soll_abbrechen: &mut dyn FnMut() -> bool,
    ) -> Result<u64, Streamfehler> {
        let mut ende = 0u64;
        loop {
            if soll_abbrechen() {
                return Err(Streamfehler::Abgebrochen);
            }
            let paket = match self.leser.next_packet() {
                Ok(Some(paket)) => paket,
                Ok(None) => return Ok(ende),
                Err(SymphoniaError::ResetRequired) => {
                    bilanz.abbruch = true;
                    return Ok(ende);
                }
                // Ein einzelnes beschaedigtes Paket beendet die Laengenprobe
                // nicht. Die Grenze verhindert, dass ein Container ohne
                // Fortschritt den Lauf endlos drehen laesst.
                Err(SymphoniaError::DecodeError(_)) if bilanz.uebersprungen < PAKET_LUECKEN_MAX => {
                    bilanz.uebersprungen += 1;
                    continue;
                }
                Err(fehler) => return Err(Streamfehler::Dekodieren(fehler.to_string())),
            };
            if paket.track_id != self.spur_id {
                continue;
            }
            if paket.data.len() > METADATEN_PAKET_BYTES_MAX {
                return Err(Streamfehler::PaketdatenZuGross(paket.data.len()));
            }
            let paket_ende = self.frame_fuer_timestamp(paket.pts.saturating_add(paket.dur));
            ende = ende.max(paket_ende);
        }
    }

    fn suche(&mut self, frame: u64) -> Option<u64> {
        // Ein Accurate-Seek garantiert nur die Paketgrenze, keinen warmen Decoder. Vorlauf
        // wirklich dekodieren; erst die Blockschleife verwirft alles vor ihrem
        // unveraenderten von_frame.
        let frame = self.preroll.seek_frame(frame);
        if frame == 0 {
            return Some(0);
        }
        let ziel = self.timestamp_fuer_frame(frame)?;
        match self.leser.seek(
            SeekMode::Accurate,
            SeekTo::Timestamp {
                ts: ziel,
                track_id: self.spur_id,
            },
        ) {
            Ok(gefunden) => {
                self.decoder.reset();
                Some(self.frame_fuer_timestamp(gefunden.actual_ts))
            }
            Err(_) => None,
        }
    }
}

// Nur ausdrueckliche stumme Faultproben erhalten diese Herkunftszeilen. Kein
// Callbackpfad ruft diese Funktionen; die Beobachtung haelt keine Quelle, keine
// PCM-Leihe und keinen Job offen.
pub(crate) fn fault_beleg_aktiv() -> bool {
    static AKTIV: std::sync::OnceLock<bool> = std::sync::OnceLock::new();
    *AKTIV.get_or_init(|| {
        super::pruefschalter::wert("HADES_PROBE_FAULT_BELEG").as_deref() == Some("1")
    })
}

thread_local! {
    static PROBE_FAULT_JOB: std::cell::Cell<Option<(super::JobId, u64)>> = const { std::cell::Cell::new(None) };
    #[cfg(test)]
    static PROBE_FAULT_TESTZEILEN: std::cell::RefCell<Vec<String>> = const { std::cell::RefCell::new(Vec::new()) };
}

struct ProbeFaultWache(Option<(super::JobId, u64)>);

impl ProbeFaultWache {
    fn beginnen(job: super::JobId, von_frame: u64) -> Option<Self> {
        fault_beleg_aktiv().then(|| Self::setzen(job, von_frame))
    }

    fn setzen(job: super::JobId, von_frame: u64) -> Self {
        Self(PROBE_FAULT_JOB.with(|j| j.replace(Some((job, von_frame)))))
    }
}

impl Drop for ProbeFaultWache {
    fn drop(&mut self) {
        PROBE_FAULT_JOB.with(|j| j.set(self.0));
    }
}

fn fault_schreiben(zeile: &str) {
    #[cfg(test)]
    PROBE_FAULT_TESTZEILEN.with(|z| z.borrow_mut().push(zeile.to_owned()));
    #[cfg(not(test))]
    {
        use std::io::Write;
        // Nur Faultworker/Steuerpfad: Ausgabe ist kein terminaler PCM-/Leasebeleg.
        // Fehlende/fehlerhafte Ausgabe ergibt im Adapter unbekannt, keinen Erfolg.
        let _ = writeln!(std::io::stderr().lock(), "{zeile}");
    }
}

fn fault_verzoegerung(phase: &str, pfad: &Path, ms: u64) {
    if let Some((job, von_frame)) = PROBE_FAULT_JOB.with(std::cell::Cell::get) {
        fault_schreiben(&format!(
            "HADES_PROBE_FAULT phase={phase} job={} von_frame={von_frame} delay_ms={ms} path={pfad:?}",
            job.0
        ));
    }
}

// Aufgerufen erst nach dem wirklichen Join des Blockingjobs, niemals aus beende
// oder beim Fallenlassen einer Verbraucherfuture. Poolthreadende wird nicht behauptet.
pub(crate) fn fault_worker_gejoint(job: super::JobId, erfolgreich: bool) {
    if fault_beleg_aktiv() {
        fault_schreiben(&format!(
            "HADES_PROBE_WORKER_JOIN job={} ok={erfolgreich}",
            job.0
        ));
    }
}

/// Künstliche Dekodierzeit je Quelldatei — die Fehlerlage der Deck-Proben: ein
/// kalter Block, der Zeit braucht.
///
/// Im Test-Build gilt eine Liste `(Dateiname, Millisekunden)`; sie ist nach dem
/// Dateinamen gekeyt, weil `cargo test` viele Tests in einem Prozess parallel
/// fährt und eine globale Verzögerung jedem fremden Decode die Zeit stähle. Im
/// Betrieb gilt `HADES_PRUEF_DECODE_VERZOEGERUNG_MS` (einmal gelesen, für jeden
/// Decode dieses Prozesses).
#[cfg(test)]
static TEST_VERZOEGERUNG: std::sync::Mutex<Vec<(std::ffi::OsString, u64)>> =
    std::sync::Mutex::new(Vec::new());

/// Stellt die künstliche Dekodierzeit einer Datei ein (`0` nimmt sie weg).
#[cfg(test)]
pub(crate) fn setze_decode_verzoegerung(pfad: &Path, ms: u64) {
    let Some(name) = pfad.file_name() else {
        return;
    };
    let mut liste = TEST_VERZOEGERUNG
        .lock()
        .unwrap_or_else(|vergiftet| vergiftet.into_inner());
    liste.retain(|(n, _)| n != name);
    if ms > 0 {
        liste.push((name.to_os_string(), ms));
    }
}

#[cfg(test)]
fn kuenstliche_verzoegerung_ms(pfad: &Path) -> u64 {
    let Some(name) = pfad.file_name() else {
        return 0;
    };
    TEST_VERZOEGERUNG
        .lock()
        .unwrap_or_else(|vergiftet| vergiftet.into_inner())
        .iter()
        .find(|(n, _)| n == name)
        .map_or(0, |(_, ms)| *ms)
}

/// Zwei kritische Blöcke (ein Start kurz vor einer Blockgrenze) sind gleichzeitig
/// geholt, wenn sich ihre Verzögerungen überlappen; nacheinander geholt überlappen
/// sie nie. Das belegt es ohne Uhr (`deck_transport_proben`).
#[cfg(test)]
static TEST_UEBERLAPP: std::sync::Mutex<Vec<(std::ffi::OsString, u32, u32)>> =
    std::sync::Mutex::new(Vec::new());

/// Zählt eine laufende künstliche Verzögerung, solange sie lebt.
#[cfg(test)]
struct UeberlappSpur(std::ffi::OsString);

#[cfg(test)]
impl UeberlappSpur {
    fn beginne(pfad: &Path) -> Option<Self> {
        let name = pfad.file_name()?.to_os_string();
        let mut liste = TEST_UEBERLAPP
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        match liste.iter_mut().find(|(n, _, _)| *n == name) {
            Some(eintrag) => {
                eintrag.1 += 1;
                eintrag.2 = eintrag.2.max(eintrag.1);
            }
            None => liste.push((name.clone(), 1, 1)),
        }
        Some(Self(name))
    }
}

#[cfg(test)]
impl Drop for UeberlappSpur {
    fn drop(&mut self) {
        let mut liste = TEST_UEBERLAPP
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        if let Some(eintrag) = liste.iter_mut().find(|(n, _, _)| *n == self.0) {
            eintrag.1 = eintrag.1.saturating_sub(1);
        }
    }
}

#[cfg(test)]
pub(crate) fn hoechste_gleichzeitige_dekodierungen(pfad: &Path) -> u32 {
    let Some(name) = pfad.file_name() else {
        return 0;
    };
    TEST_UEBERLAPP
        .lock()
        .unwrap_or_else(|vergiftet| vergiftet.into_inner())
        .iter()
        .find(|(n, _, _)| n == name)
        .map_or(0, |(_, _, hoechstens)| *hoechstens)
}

/// Setzt den Überlappungszähler dieser Datei zurück.
#[cfg(test)]
pub(crate) fn ueberlappung_nullen(pfad: &Path) {
    let Some(name) = pfad.file_name() else {
        return;
    };
    let mut liste = TEST_UEBERLAPP
        .lock()
        .unwrap_or_else(|vergiftet| vergiftet.into_inner());
    liste.retain(|(n, _, _)| n != name);
}

#[cfg(not(test))]
fn kuenstliche_verzoegerung_ms(_pfad: &Path) -> u64 {
    static WERT: std::sync::OnceLock<u64> = std::sync::OnceLock::new();
    *WERT.get_or_init(|| {
        // Der Schalter wirkt nur in einer stummen Engine: `wert` liefert ihn sonst nicht.
        super::pruefschalter::wert("HADES_PRUEF_DECODE_VERZOEGERUNG_MS")
            .and_then(|text| text.trim().parse::<u64>().ok())
            .unwrap_or(0)
    })
}

enum Zugriff<'a> {
    /// Ueber den Pfad: jede Quelle ohne Griff — Wellen und Analyse (unter einer
    /// Lease, die ihren Schreiber aussperrt), die Proben. Die Kontrolle danach
    /// liest ebenfalls den Pfad.
    Pfad(&'a Path),
    /// Ueber den Griff der Ladegeneration (`Quellanker`), mit der Laenge der
    /// Generation.
    Anker(&'a Arc<Quellanker>, &'a Path, u64),
}

impl Zugriff<'_> {
    fn pfad(&self) -> &Path {
        match self {
            Self::Pfad(pfad) | Self::Anker(_, pfad, _) => pfad,
        }
    }

    fn oeffnen(&self) -> Result<Geoeffnet, Streamfehler> {
        match self {
            Self::Pfad(pfad) => Geoeffnet::oeffne(pfad),
            Self::Anker(anker, pfad, laenge) => {
                Geoeffnet::oeffne_aus(pfad, Box::new(GriffQuelle::neu(Arc::clone(anker), *laenge)))
            }
        }
    }

    /// Die Kontrolle nach der Arbeit: bei einem Griff die Fassung des
    /// Griffs, sonst die des Pfades.
    fn gegenprobe(&self) -> Result<Dateifassung, Fassungsfehler> {
        match self {
            Self::Pfad(pfad) => Dateifassung::lesen(pfad),
            Self::Anker(anker, _, _) => anker.fassung(),
        }
    }

    /// Das Urteil der Kontrolle: Liegen noch die Bytes der Fassung `soll` vor?
    ///
    /// Ueber den Pfad streng (`==`, mit ChangeTime): Ein Ersetzen per rename oder
    /// ein Schreiber, den keine Lease aussperrt, beendet die Generation. Ueber den
    /// Griff ohne ChangeTime: Unter ihm schreibt niemand, und seine ChangeTime
    /// wechselt nur noch mit Metadaten.
    fn unveraendert(&self, soll: &Dateifassung) -> Result<bool, Streamfehler> {
        let danach = self.gegenprobe().map_err(Streamfehler::fassung)?;
        Ok(match self {
            Self::Pfad(_) => danach == *soll,
            Self::Anker(..) => danach.dieselben_bytes_unter_griff(soll),
        })
    }
}

/// Der Blockdecode ueber den Pfad, immer kalt — nur die Proben rufen ihn direkt;
/// im Betrieb geht jeder Job ueber [`dekodiere_block_warm`] mit dem passenden
/// Zugriff und, wo die Quellenkopie welche hat, mit ihren warmen Decodern.
#[cfg(test)]
pub(crate) fn dekodiere_block(
    pfad: &Path,
    von_frame: u64,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<PcmBlock, Streamfehler> {
    dekodiere_block_warm(&Zugriff::Pfad(pfad), None, von_frame, soll_abbrechen)
        .map(|(block, _)| block)
}

/// Wie viele warme Decoder eine Quellenkopie höchstens hält: einer für das Vorspielen, dazu Platz
/// für eine Schleife oder einen zweiten Leser derselben Kopie. Jeder weitere kostet nur Speicher
/// ausserhalb des Brokerhaushalts (ein Reader samt Puffer, ein Decoder, höchstens ein Paketrest).
const WARME_JE_QUELLE: usize = 3;

/// Ein angebrochenes Paket bleibt nur warm, solange sein Rest höchstens so viele Frames trägt. Ein
/// riesiges Paket (FLAC erlaubt 65 535 Frames) liest der nächste Block lieber neu, als es zu halten.
const REST_FRAMES_MAX: usize = 2 * PCM_BLOCK_FRAMES as usize;

/// Ein Decoder, der am Ende seines Blocks stehen bleibt. Der nächste Block dekodiert mit ihm
/// weiter: kein Öffnen, keine Suche, kein Vorlauf — und der Codec-Zustand ist der des
/// Volldecodes, auch der PNS-Zustand, weil kein Paket ausgelassen wird. Bei einem Vorlauf vom
/// Dateianfang (AAC) kostete Block `k` sonst `k + 1` Blöcke Decodierarbeit, ein ganzer Durchlauf
/// rund `N²/2`.
struct WarmerDecoder {
    quelle: Geoeffnet,
    /// Der Block, der hier ohne Lücke anschliesst, beginnt bei diesem Frame.
    naechster: u64,
    /// Schon dekodierte, noch nicht abgelegte Frames: verschränktes Stereo ab [`Self::rest_von`].
    rest: Vec<f32>,
    rest_von: u64,
    /// Bis hierher ist es Stille (ein unlesbares Paket über das Blockende hinaus); sonst `0`.
    luecke_bis: u64,
    cursor: u64,
    gelegt: u64,
}

impl WarmerDecoder {
    fn neu(
        quelle: Geoeffnet,
        naechster: u64,
        rest: Vec<f32>,
        rest_von: u64,
        luecke_bis: u64,
        cursor: u64,
    ) -> Self {
        Self {
            quelle,
            naechster,
            rest,
            rest_von,
            luecke_bis,
            cursor,
            gelegt: 0,
        }
    }
}

/// Die warmen Decoder einer Quellenkopie ([`PcmQuelle::mit_anker`]). Nur Blockingworker greifen
/// zu, nie der Audio-Callback; das Schloss hält niemand über einen Decode hinweg — der Decoder wird
/// herausgenommen, benutzt und danach wieder hingelegt.
#[derive(Default)]
pub(crate) struct WarmeDecoder {
    plaetze: std::sync::Mutex<Vec<WarmerDecoder>>,
    zaehler: AtomicU64,
}

impl fmt::Debug for WarmeDecoder {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let anzahl = self.plaetze.lock().map_or(0, |p| p.len());
        write!(f, "WarmeDecoder({anzahl})")
    }
}

impl WarmeDecoder {
    /// Der Decoder, der genau bei `von_frame` ansetzt. Bei einem Codec mit Vorlauf vom Dateianfang
    /// (AAC) auch einer, der davor steht: Er dekodiert die Strecke bis `von_frame` weiter und
    /// verwirft sie — dasselbe Ergebnis wie der Weg von vorn, nur ohne den Anfang. Bei allen
    /// anderen Codecs ist eine Suche mit begrenztem Vorlauf billiger als eine lange Strecke.
    fn nimm(&self, von_frame: u64) -> Option<WarmerDecoder> {
        #[cfg(test)]
        if super::mutanten::aktiv("warme_decoder_aus") {
            return None;
        }
        let mut plaetze = self.plaetze.lock().unwrap_or_else(|v| v.into_inner());
        let index = plaetze
            .iter()
            .position(|w| w.naechster == von_frame)
            .or_else(|| {
                plaetze
                    .iter()
                    .enumerate()
                    .filter(|(_, w)| {
                        w.quelle.preroll == CodecPreroll::FromStart && w.naechster < von_frame
                    })
                    .max_by_key(|(_, w)| w.naechster)
                    .map(|(i, _)| i)
            })?;
        Some(plaetze.swap_remove(index))
    }

    /// Legt einen Decoder für den nächsten Block hin. Einer für dieselbe Stelle ersetzt den alten;
    /// über [`WARME_JE_QUELLE`] geht der älteste. Fallen gelassen wird erst nach dem Schloss.
    fn lege(&self, mut warm: WarmerDecoder) {
        warm.gelegt = self
            .zaehler
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        let mut weg = Vec::new();
        {
            let mut plaetze = self.plaetze.lock().unwrap_or_else(|v| v.into_inner());
            if let Some(i) = plaetze.iter().position(|w| w.naechster == warm.naechster) {
                weg.push(plaetze.swap_remove(i));
            }
            plaetze.push(warm);
            while plaetze.len() > WARME_JE_QUELLE {
                let Some(aeltester) = plaetze
                    .iter()
                    .enumerate()
                    .min_by_key(|(_, w)| w.gelegt)
                    .map(|(i, _)| i)
                else {
                    break;
                };
                weg.push(plaetze.swap_remove(aeltester));
            }
        }
        drop(weg);
    }
}

enum Schluss {
    /// Dateiende, oder ein Halt, an dem kein Block lückenlos anschliessen kann: kein warmer Decoder.
    Offen,
    Voll(Vec<f32>, u64),
    /// Der Block ist voll von der Stille eines unlesbaren Pakets, die bis zu diesem Frame reicht.
    Luecke(u64),
}

/// Die Arbeit eines Blockdecodes, je Datei gezählt — nur im Test-Build und nur für Dateien,
/// die eine Probe mit [`decodearbeit_beobachten`] anmeldet. So belegt eine Probe, dass fortlaufende
/// Blöcke weiterdekodieren statt neu zu öffnen, ohne eine Uhr zu brauchen.
#[cfg(test)]
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub(crate) struct Decodearbeit {
    pub(crate) oeffnungen: u64,
    pub(crate) warm: u64,
    pub(crate) pakete: u64,
}

#[cfg(test)]
static TEST_DECODEARBEIT: std::sync::Mutex<Vec<(std::ffi::OsString, Decodearbeit)>> =
    std::sync::Mutex::new(Vec::new());

/// Meldet eine Datei zur Zählung an (und setzt ihre Zählung auf null).
#[cfg(test)]
pub(crate) fn decodearbeit_beobachten(pfad: &Path) {
    let Some(name) = pfad.file_name() else {
        return;
    };
    let mut liste = TEST_DECODEARBEIT
        .lock()
        .unwrap_or_else(|vergiftet| vergiftet.into_inner());
    liste.retain(|(n, _)| n != name);
    liste.push((name.to_os_string(), Decodearbeit::default()));
}

/// Die bisher gezählte Arbeit einer angemeldeten Datei.
#[cfg(test)]
pub(crate) fn decodearbeit(pfad: &Path) -> Decodearbeit {
    let Some(name) = pfad.file_name() else {
        return Decodearbeit::default();
    };
    TEST_DECODEARBEIT
        .lock()
        .unwrap_or_else(|vergiftet| vergiftet.into_inner())
        .iter()
        .find(|(n, _)| n == name)
        .map_or_else(Decodearbeit::default, |(_, a)| *a)
}

#[cfg(test)]
fn arbeit_zaehlen(pfad: &Path, zaehle: impl FnOnce(&mut Decodearbeit)) {
    let Some(name) = pfad.file_name() else {
        return;
    };
    let mut liste = TEST_DECODEARBEIT
        .lock()
        .unwrap_or_else(|vergiftet| vergiftet.into_inner());
    if let Some((_, arbeit)) = liste.iter_mut().find(|(n, _)| n == name) {
        zaehle(arbeit);
    }
}

/// Der Blockdecode, wahlweise mit einem warmen Decoder ([`WarmerDecoder`]). Gibt neben dem Block den
/// Decoder zurück, mit dem der nächste Block lückenlos weiterdekodiert — `None` am Dateiende und an
/// jedem Halt, an dem das nicht sicher ginge.
///
/// Warm und kalt liefern dieselben Samples: Kalt stellt der Vorlauf den Codec-Zustand her, warm ist
/// er nie verloren gegangen.
fn dekodiere_block_warm(
    zugriff: &Zugriff<'_>,
    warm: Option<WarmerDecoder>,
    von_frame: u64,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<(PcmBlock, Option<WarmerDecoder>), Streamfehler> {
    if soll_abbrechen() {
        return Err(Streamfehler::Abgebrochen);
    }
    let pfad = zugriff.pfad();
    let verzoegerung = kuenstliche_verzoegerung_ms(pfad);
    if verzoegerung > 0 {
        #[cfg(test)]
        let _spur = UeberlappSpur::beginne(pfad);
        // In kleinen Schritten, damit der Abbruch eines überholten Blocks
        // auch während der künstlichen Wartezeit ankommt.
        let ende = std::time::Instant::now() + std::time::Duration::from_millis(verzoegerung);
        fault_verzoegerung("eintritt", pfad, verzoegerung);
        while std::time::Instant::now() < ende {
            if soll_abbrechen() {
                fault_verzoegerung("abgebrochen", pfad, verzoegerung);
                return Err(Streamfehler::Abgebrochen);
            }
            std::thread::sleep(std::time::Duration::from_millis(2));
        }
        fault_verzoegerung("zeit_abgelaufen", pfad, verzoegerung);
    }
    let bis_frame = von_frame.saturating_add(u64::from(PCM_BLOCK_FRAMES));
    let samples_max = PCM_BLOCK_FRAMES as usize * 2;
    let mut pcm = Vec::new();
    pcm.try_reserve_exact(samples_max)
        .map_err(|_| Streamfehler::KeinSpeicher(PCM_BLOCK_BYTES_MAX))?;
    let mut pcm = ZeitgerechterStereoPuffer::neu(pcm, von_frame, bis_frame, samples_max);
    let mut zwischen = Vec::<f32>::new();
    // Kalt: öffnen und suchen, mit dem Vorlauf des Codecs.
    let (mut quelle, mut cursor, mut seek_rueckfall) = match warm {
        Some(w) => {
            #[cfg(test)]
            arbeit_zaehlen(pfad, |a| a.warm += 1);
            let WarmerDecoder {
                quelle,
                naechster,
                rest,
                rest_von,
                luecke_bis,
                mut cursor,
                ..
            } = w;
            if luecke_bis > naechster && pcm.decoderluecke(naechster, luecke_bis) {
                let weiter = WarmerDecoder::neu(
                    quelle,
                    bis_frame,
                    Vec::new(),
                    bis_frame,
                    luecke_bis,
                    cursor,
                );
                return Ok((PcmBlock::neu(von_frame, pcm.in_pcm())?, Some(weiter)));
            }
            let rest_frames = rest.len() / 2;
            for i in 0..rest_frames {
                let frame = rest_von.saturating_add(i as u64);
                cursor = cursor.max(frame.saturating_add(1));
                if frame < von_frame {
                    continue;
                }
                if pcm.frame(frame, rest[2 * i], rest[2 * i + 1]) {
                    // Der Rest reicht über diesen Block hinaus: Was ab seinem Ende liegt, bleibt Rest.
                    let ab = usize::try_from(bis_frame.saturating_sub(rest_von))
                        .unwrap_or(usize::MAX)
                        .min(rest_frames);
                    let weiter = WarmerDecoder::neu(
                        quelle,
                        bis_frame,
                        rest[2 * ab..].to_vec(),
                        rest_von.saturating_add(ab as u64),
                        luecke_bis,
                        cursor,
                    );
                    return Ok((PcmBlock::neu(von_frame, pcm.in_pcm())?, Some(weiter)));
                }
            }
            (quelle, cursor, false)
        }
        None => {
            #[cfg(test)]
            arbeit_zaehlen(pfad, |a| a.oeffnungen += 1);
            let mut quelle = zugriff.oeffnen()?;
            let nach_seek = quelle.suche(von_frame);
            if nach_seek.is_none() {
                // Ein fehlgeschlagener Seek darf den Reader veraendert haben.
                #[cfg(test)]
                arbeit_zaehlen(pfad, |a| a.oeffnungen += 1);
                quelle = zugriff.oeffnen()?;
            }
            // Ein Container kann einen falschen Byte-Seek als Ok quittieren (blockkomprimierte
            // RIFF/AIFF). EOF vor dem ersten Audiopaket innerhalb der bekannten Quelle fällt einmal
            // auf denselben gehaltenen Zugriff von vorn zurück.
            let seek_rueckfall = nach_seek.is_some()
                && von_frame > 0
                && quelle.info.frames.is_none_or(|n| von_frame < n);
            (quelle, nach_seek.unwrap_or(0), seek_rueckfall)
        }
    };
    let abtastrate = quelle.info.abtastrate;
    let mut schluss = Schluss::Offen;

    'pakete: loop {
        if soll_abbrechen() {
            return Err(Streamfehler::Abgebrochen);
        }
        let paket = match quelle.leser.next_packet() {
            Ok(Some(paket)) => paket,
            Ok(None) if seek_rueckfall => {
                #[cfg(test)]
                arbeit_zaehlen(pfad, |a| a.oeffnungen += 1);
                quelle = zugriff.oeffnen()?;
                cursor = 0;
                seek_rueckfall = false;
                continue;
            }
            Ok(None) => break,
            Err(SymphoniaError::ResetRequired) => return Err(Streamfehler::WechselndeParameter),
            Err(e) => return Err(Streamfehler::Dekodieren(e.to_string())),
        };
        if paket.track_id != quelle.spur_id {
            continue;
        }
        seek_rueckfall = false;
        #[cfg(test)]
        arbeit_zaehlen(pfad, |a| a.pakete += 1);
        let paket_von = quelle.frame_fuer_timestamp(paket.pts);
        let paket_bis = quelle.frame_fuer_timestamp(paket.pts.saturating_add(paket.dur));
        let block = match quelle.decoder.decode(&paket) {
            Ok(block) => block,
            Err(SymphoniaError::DecodeError(_)) => {
                cursor = cursor.max(paket_bis.max(paket_von));
                if pcm.decoderluecke(paket_von, paket_bis) {
                    schluss = Schluss::Luecke(paket_bis.max(paket_von));
                    break 'pakete;
                }
                continue;
            }
            Err(SymphoniaError::ResetRequired) => return Err(Streamfehler::WechselndeParameter),
            Err(e) => return Err(Streamfehler::Dekodieren(e.to_string())),
        };
        let block_rate = block.spec().rate();
        let block_kanaele = block.spec().channels().count();
        if block_rate != abtastrate || block_kanaele == 0 {
            return Err(Streamfehler::WechselndeParameter);
        }
        let samples = block.samples_interleaved();
        if samples > PAKET_SAMPLES_MAX {
            return Err(Streamfehler::PaketZuGross(samples));
        }
        let block_frames = samples / block_kanaele;
        // Hier faellt der Encoder-Trim paketweise weg; die Summe steht nicht
        // in diesem Block, sondern als `enc_delay`/`enc_padding` im
        // [`Quellennachweis`] der Quelle. Eine Zaehlung an dieser Stelle saehe
        // ohnehin nur die Pakete dieses einen Fensters.
        let trim_vorn = usize::try_from(paket.trim_start.get())
            .unwrap_or(usize::MAX)
            .min(block_frames);
        let trim_hinten = usize::try_from(paket.trim_end.get())
            .unwrap_or(usize::MAX)
            .min(block_frames.saturating_sub(trim_vorn));
        let gueltig_bis = block_frames.saturating_sub(trim_hinten);
        let gueltiges_ende = paket_von.saturating_add((gueltig_bis - trim_vorn) as u64);
        // Den Codec-Zustand aufbauen, ohne verworfenen Vorlauf in den
        // Zwischenpuffer zu kopieren oder Frame fuer Frame zu durchlaufen.
        if paket_bis <= von_frame && gueltiges_ende <= von_frame {
            cursor = cursor.max(paket_bis).max(gueltiges_ende);
            continue;
        }
        if zwischen.len() < samples {
            zwischen
                .try_reserve(samples - zwischen.len())
                .map_err(|_| Streamfehler::KeinSpeicher(samples as u64 * 4))?;
            zwischen.resize(samples, 0.0);
        }
        block.copy_to_slice_interleaved(&mut zwischen[..samples]);
        cursor = cursor.max(paket_von);
        let stereo = |index: usize| {
            let basis = index * block_kanaele;
            let links = zwischen.get(basis).copied().unwrap_or(0.0);
            let rechts = if block_kanaele == 1 {
                links
            } else {
                zwischen.get(basis + 1).copied().unwrap_or(links)
            };
            (links, rechts)
        };
        for index in trim_vorn..gueltig_bis {
            let frame = paket_von.saturating_add((index - trim_vorn) as u64);
            cursor = cursor.max(frame.saturating_add(1));
            if frame < von_frame {
                continue;
            }
            let (links, rechts) = stereo(index);
            if pcm.frame(frame, links, rechts) {
                // Voll. Was dieses Paket ab dem Blockende trägt, ist der Rest für den nächsten
                // Block — er gehört schon zum dekodierten Codec-Zustand und kommt nie wieder.
                let rest_von = bis_frame.max(paket_von);
                let ab = trim_vorn
                    .saturating_add(usize::try_from(rest_von - paket_von).unwrap_or(usize::MAX))
                    .min(gueltig_bis);
                let anzahl = gueltig_bis - ab;
                let mut rest = Vec::new();
                if anzahl <= REST_FRAMES_MAX && rest.try_reserve_exact(anzahl * 2).is_ok() {
                    for k in ab..gueltig_bis {
                        let (l, r) = stereo(k);
                        rest.push(l);
                        rest.push(r);
                    }
                    schluss = Schluss::Voll(rest, rest_von);
                }
                break 'pakete;
            }
        }
        cursor = cursor.max(paket_bis);
        if cursor >= bis_frame || pcm.ist_voll() {
            if pcm.ist_voll() {
                schluss = Schluss::Voll(Vec::new(), bis_frame);
            }
            break;
        }
    }
    // Nur ein volles Fenster hat einen lückenlosen Nachfolger; am Dateiende bleibt nichts warm.
    let voll = pcm.ist_voll();
    let block = PcmBlock::neu(von_frame, pcm.in_pcm())?;
    let weiter = match schluss {
        Schluss::Voll(rest, rest_von) if voll => Some(WarmerDecoder::neu(
            quelle, bis_frame, rest, rest_von, 0, cursor,
        )),
        Schluss::Luecke(bis) if voll => Some(WarmerDecoder::neu(
            quelle,
            bis_frame,
            Vec::new(),
            bis_frame,
            bis,
            cursor,
        )),
        _ => None,
    };
    Ok((block, weiter))
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Streamfehler {
    Datei(String),
    Format(String),
    KeineAudiospur,
    KeineParameter,
    KeineAbtastrate,
    Codec(String),
    Dekodieren(String),
    WechselndeParameter,
    PaketZuGross(usize),
    PaketdatenZuGross(usize),
    KeinSpeicher(u64),
    Abgebrochen,
    QuelleGeaendert,
    UngueltigeQuelle,
    UngueltigeSchleife,
    UngueltigerBlock,
    Fassung(String),
}

impl Streamfehler {
    /// Ein Abbruch mitten im Vollhash der Fassung ist ein Abbruch, kein
    /// Fassungsfehler: Er soll bei den Aufrufern wie jeder andere ankommen.
    fn fassung(fehler: Fassungsfehler) -> Self {
        match fehler {
            Fassungsfehler::Abgebrochen => Self::Abgebrochen,
            anderes => Self::Fassung(anderes.to_string()),
        }
    }
}

impl fmt::Display for Streamfehler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Datei(e) => write!(f, "Datei nicht lesbar: {e}"),
            Self::Format(e) => write!(f, "Format nicht erkannt: {e}"),
            Self::KeineAudiospur => f.write_str("Datei enthaelt keine Audiospur"),
            Self::KeineParameter => f.write_str("Codec-Parameter fehlen"),
            Self::KeineAbtastrate => f.write_str("Abtastrate oder Kanaele fehlen"),
            Self::Codec(e) => write!(f, "Codec wird nicht unterstuetzt: {e}"),
            Self::Dekodieren(e) => write!(f, "Fehler beim Dekodieren: {e}"),
            Self::WechselndeParameter => f.write_str("Codec-Parameter wechseln in der Quelle"),
            Self::PaketZuGross(samples) => {
                write!(f, "Decoderpaket mit {samples} Samples ist zu gross")
            }
            Self::PaketdatenZuGross(bytes) => {
                write!(f, "Containerpaket mit {bytes} Bytes ist zu gross")
            }
            Self::KeinSpeicher(bytes) => write!(f, "Nicht genug Arbeitsspeicher fuer {bytes} Byte"),
            Self::Abgebrochen => f.write_str("PCM-Blockdecode abgebrochen"),
            Self::QuelleGeaendert => f.write_str("Quelldatei wurde waehrend des Decode geaendert"),
            Self::UngueltigeQuelle => f.write_str("Ungueltige PCM-Quelle oder Deckadresse"),
            Self::UngueltigeSchleife => f.write_str("Ungueltiger PCM-Schleifenbereich"),
            Self::UngueltigerBlock => f.write_str("Ungueltiger PCM-Block"),
            Self::Fassung(e) => write!(f, "Quelldateifassung ungueltig: {e}"),
        }
    }
}

impl std::error::Error for Streamfehler {}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};
    use std::time::{Duration, Instant};

    use super::super::Grenzen;
    use super::*;

    static DATEI: AtomicU64 = AtomicU64::new(0);

    #[test]
    fn codec_vorlauf_gilt_fuer_aac_und_mp3_aber_nicht_fuer_pcm() {
        for rate in [8_000, 44_100, 48_000, 96_000] {
            assert_eq!(
                codec_preroll(CODEC_ID_AAC, rate, 2),
                CodecPreroll::FromStart
            );
            assert_eq!(
                codec_preroll(AudioCodecId::default(), rate, 2),
                CodecPreroll::Frames(0)
            );
        }
        for target in [0, 1, 1_024, 12_345, u64::MAX] {
            assert_eq!(CodecPreroll::FromStart.seek_frame(target), 0);
            assert_eq!(CodecPreroll::Frames(0).seek_frame(target), target);
        }
    }

    #[test]
    fn mp3_vorlauf_deckt_auch_die_kleinsten_rahmen_mit_crc_und_bitreserve() {
        // Alle neun Raten aus Symphonias header.rs; jeweils Mono und Stereo. Besonders 24
        // kHz: 24 Byte bei 8 kbit/s, davon 4 Header + 2 CRC + 17 Side-Info.
        for (rate, mono, stereo) in [
            (8_000, 4_032, 4_608),
            (11_025, 5_184, 6_336),
            (12_000, 5_760, 7_488),
            (16_000, 8_640, 12_672),
            (22_050, 14_976, 50_112),
            (24_000, 17_856, 148_032),
            (32_000, 8_064, 8_064),
            (44_100, 10_368, 11_520),
            (48_000, 10_368, 12_672),
        ] {
            assert_eq!(
                codec_preroll(CODEC_ID_MP3, rate, 1),
                CodecPreroll::Frames(mono)
            );
            assert_eq!(
                codec_preroll(CODEC_ID_MP3, rate, 2),
                CodecPreroll::Frames(stereo)
            );
        }
    }

    #[test]
    fn seek_mit_vorlauf_landet_vor_dem_ziel_und_bleibt_am_anfang_stehen() {
        let datei = wav(PCM_BLOCK_FRAMES * 2);
        let mut quelle = Geoeffnet::oeffne(&datei.0).unwrap();
        // WAV als materialfreie Kontrolle der echten Seek-Verdrahtung:
        // Der Codec-Vorlauf wird vor der Timestamp- und Paketgrenzenrechnung abgezogen.
        quelle.preroll = CodecPreroll::Frames(1_024);
        let gesucht = 12_345;
        let gefunden = quelle.suche(gesucht).unwrap();
        let paket = quelle.leser.next_packet().unwrap().unwrap();
        assert!(gefunden <= gesucht - 1_024);
        assert!(quelle.frame_fuer_timestamp(paket.pts) <= gesucht - 1_024);

        for ziel in [0, 1, 1_023, 1_024] {
            let mut quelle = Geoeffnet::oeffne(&datei.0).unwrap();
            quelle.preroll = CodecPreroll::Frames(1_024);
            assert_eq!(quelle.suche(ziel), Some(0));
            let paket = quelle.leser.next_packet().unwrap().unwrap();
            assert_eq!(quelle.frame_fuer_timestamp(paket.pts), 0);
        }
        let mut quelle = Geoeffnet::oeffne(&datei.0).unwrap();
        quelle.preroll = CodecPreroll::FromStart;
        assert_eq!(quelle.suche(12_345), Some(0));
        let paket = quelle.leser.next_packet().unwrap().unwrap();
        assert_eq!(quelle.frame_fuer_timestamp(paket.pts), 0);
    }

    struct Testdatei(PathBuf);

    impl Drop for Testdatei {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn wav(frames: u32) -> Testdatei {
        let nummer = DATEI.fetch_add(1, Ordering::Relaxed);
        let pfad = std::env::temp_dir().join(format!(
            "hades-pcm-stream-{}-{nummer}.wav",
            std::process::id()
        ));
        let rate = 48_000u32;
        let daten_bytes = frames * 2;
        let mut datei = File::create(&pfad).unwrap();
        datei.write_all(b"RIFF").unwrap();
        datei.write_all(&(36 + daten_bytes).to_le_bytes()).unwrap();
        datei.write_all(b"WAVEfmt ").unwrap();
        datei.write_all(&16u32.to_le_bytes()).unwrap();
        datei.write_all(&1u16.to_le_bytes()).unwrap();
        datei.write_all(&1u16.to_le_bytes()).unwrap();
        datei.write_all(&rate.to_le_bytes()).unwrap();
        datei.write_all(&(rate * 2).to_le_bytes()).unwrap();
        datei.write_all(&2u16.to_le_bytes()).unwrap();
        datei.write_all(&16u16.to_le_bytes()).unwrap();
        datei.write_all(b"data").unwrap();
        datei.write_all(&daten_bytes.to_le_bytes()).unwrap();
        // Ein Schreibaufruf statt einem je Frame.
        let mut roh = Vec::with_capacity(frames as usize * 2);
        for frame in 0..frames {
            let sample = (frame as i16).wrapping_mul(31);
            roh.extend_from_slice(&sample.to_le_bytes());
        }
        datei.write_all(&roh).unwrap();
        datei.sync_all().unwrap();
        Testdatei(pfad)
    }

    fn fault_testzeilen() -> Vec<String> {
        PROBE_FAULT_TESTZEILEN.with(|z| std::mem::take(&mut *z.borrow_mut()))
    }

    #[test]
    fn fault_eintritt_und_abbruch_kommen_aus_der_wirklichen_decodewarte() {
        let datei = wav(128);
        setze_decode_verzoegerung(&datei.0, 80);
        let _ = fault_testzeilen();
        let wache = ProbeFaultWache::setzen(super::super::JobId(9001), 0);
        let mut pruefungen = 0;
        let ergebnis = dekodiere_block(&datei.0, 0, &mut || {
            pruefungen += 1;
            pruefungen >= 2
        });
        drop(wache);
        setze_decode_verzoegerung(&datei.0, 0);
        assert!(matches!(ergebnis, Err(Streamfehler::Abgebrochen)));
        let zeilen = fault_testzeilen();
        assert_eq!(zeilen.len(), 2);
        assert!(zeilen[0].starts_with(
            "HADES_PROBE_FAULT phase=eintritt job=9001 von_frame=0 delay_ms=80 path="
        ));
        assert!(zeilen[1].starts_with(
            "HADES_PROBE_FAULT phase=abgebrochen job=9001 von_frame=0 delay_ms=80 path="
        ));
        assert!(!zeilen.iter().any(|z| z.contains("WORKER_JOIN")));
        assert_eq!(PROBE_FAULT_JOB.with(std::cell::Cell::get), None);
    }

    #[test]
    fn fault_unbeobachtet_bleibt_ohne_beleg_und_beobachtet_ist_pcm_bitgleich() {
        let datei = wav(128);
        setze_decode_verzoegerung(&datei.0, 2);
        let _ = fault_testzeilen();
        let referenz = dekodiere_block(&datei.0, 0, &mut || false).unwrap();
        assert!(
            fault_testzeilen().is_empty(),
            "Delay allein besitzt keine echte Jobidentitaet"
        );
        let wache = ProbeFaultWache::setzen(super::super::JobId(9002), 0);
        let beobachtet = dekodiere_block(&datei.0, 0, &mut || false).unwrap();
        drop(wache);
        setze_decode_verzoegerung(&datei.0, 0);
        assert_eq!(referenz.von_frame, beobachtet.von_frame);
        assert_eq!(referenz.pcm.len(), beobachtet.pcm.len());
        for (&a, &b) in referenz.pcm.iter().zip(beobachtet.pcm.iter()) {
            assert_eq!(a.to_bits(), b.to_bits());
        }
        let zeilen = fault_testzeilen();
        assert_eq!(zeilen.len(), 2);
        assert!(zeilen[0].contains("phase=eintritt job=9002"));
        assert!(zeilen[1].contains("phase=zeit_abgelaufen job=9002"));
    }

    #[test]
    fn fault_scope_erbt_weder_vorherigen_noch_fremden_threadjob() {
        assert_eq!(PROBE_FAULT_JOB.with(std::cell::Cell::get), None);
        let a = ProbeFaultWache::setzen(super::super::JobId(9003), 0);
        {
            let _b = ProbeFaultWache::setzen(super::super::JobId(9004), 64);
            assert_eq!(
                PROBE_FAULT_JOB.with(std::cell::Cell::get),
                Some((super::super::JobId(9004), 64))
            );
            assert_eq!(
                std::thread::spawn(|| PROBE_FAULT_JOB.with(std::cell::Cell::get))
                    .join()
                    .unwrap(),
                None
            );
        }
        assert_eq!(
            PROBE_FAULT_JOB.with(std::cell::Cell::get),
            Some((super::super::JobId(9003), 0))
        );
        drop(a);
        assert_eq!(PROBE_FAULT_JOB.with(std::cell::Cell::get), None);
    }

    fn info(frames: Option<u64>) -> Quelleninfo {
        Quelleninfo {
            abtastrate: 48_000,
            kanaele: 2,
            frames,
        }
    }

    #[test]
    fn sechzehn_lange_quellen_bleiben_unabhaengig_von_der_dauer_begrenzt() {
        let acht_stunden = 8 * 60 * 60 * 48_000u64;
        let mut gesamt_slots = 0usize;
        for deck in 0..DECKS_MAX as u8 {
            let mut steuerung = StreamSteuerung::neu(deck, info(Some(acht_stunden))).unwrap();
            let plan = steuerung.springen(acht_stunden / 2 + u64::from(deck) * 17);
            assert!(plan.erwartet.iter().flatten().count() <= VORHALTE_SLOTS);
            gesamt_slots += plan.erwartet.iter().flatten().count();
        }
        assert_eq!(gesamt_slots, DECKS_MAX * VORHALTE_SLOTS);
        assert_eq!(PCM_16_DECK_RESIDENT_MAX_BYTES, 24 * MIB);
    }

    #[test]
    fn vorwaerts_und_rueckwaerts_planen_jeweils_in_spielrichtung() {
        let block = u64::from(PCM_BLOCK_FRAMES);
        let vor = gewuenschte_bloecke(10 * block, Some(100 * block), None, Richtung::Vorwaerts);
        assert_eq!(
            vor,
            vec![10, 11, 12, 13, 14, 9]
                .into_iter()
                .map(|i| i * block)
                .collect::<Vec<_>>()
        );
        let rueck = gewuenschte_bloecke(10 * block, Some(100 * block), None, Richtung::Rueckwaerts);
        assert_eq!(
            rueck,
            vec![10, 9, 8, 7, 6, 11]
                .into_iter()
                .map(|i| i * block)
                .collect::<Vec<_>>()
        );
    }

    #[test]
    fn schleife_wickelt_ohne_doppelte_bloecke() {
        let block = u64::from(PCM_BLOCK_FRAMES);
        let schleife = Framebereich::neu(5 * block + 17, 8 * block + 23).unwrap();
        let plan = gewuenschte_bloecke(8 * block, None, Some(schleife), Richtung::Vorwaerts);
        // Dazu der Block vor dem Anfang der Schleife: Nach dem Wrap greift das Fenster des Lesekopfs
        // 239 Frames hinter `von` zurueck, und `5B + 17 − 239` liegt in Block 4. Er steht an der Naht,
        // hinter `letzter` und vor dem Wrap-Ziel.
        assert_eq!(
            plan,
            vec![8 * block, 4 * block, 5 * block, 6 * block, 7 * block]
        );

        let ohne_rand = Framebereich::neu(5 * block + 1_000, 8 * block + 1_000).unwrap();
        let plan = gewuenschte_bloecke(8 * block, None, Some(ohne_rand), Richtung::Vorwaerts);
        assert_eq!(plan, vec![8 * block, 5 * block, 6 * block, 7 * block]);
    }

    #[test]
    fn seek_loop_und_reverse_erhoehen_die_epoche_und_slotabsicht() {
        let block = u64::from(PCM_BLOCK_FRAMES);
        let mut s = StreamSteuerung::neu(3, info(Some(100 * block))).unwrap();
        let anfang = s.cursor_fortschreiben(10 * block);
        let epoche = s.epoche();
        let generation = anfang.wuensche[0].absicht_generation;
        assert!(
            anfang.wuensche.iter().all(|w| w.epoche == epoche),
            "jeder Wunsch traegt die Epoche seines Plans"
        );
        s.cursor_fortschreiben(11 * block);
        assert_eq!(s.epoche(), epoche, "normale Bewegung ist kein Seek");
        let seek = s.springen(50 * block);
        assert!(s.epoche() > epoche);
        assert!(
            seek.wuensche
                .iter()
                .all(|w| w.absicht_generation > generation && w.epoche == s.epoche())
        );
        let nach_seek = s.epoche();
        s.setze_richtung(Richtung::Rueckwaerts);
        assert!(s.epoche() > nach_seek);
        let nach_reverse = s.epoche();
        s.setze_schleife(Some(Framebereich::neu(40 * block, 60 * block).unwrap()))
            .unwrap();
        assert!(s.epoche() > nach_reverse);
    }

    #[test]
    fn gleicher_quellblock_teilt_den_schluessel_deckunabhaengig() {
        let quelle = Quellschluessel {
            algorithmus: "sha256".into(),
            fingerprint: "abc".into(),
            decoder_revision: PCM_STREAM_DECODER_REVISION,
        };
        let a = blockschluessel(quelle.clone(), 7 * u64::from(PCM_BLOCK_FRAMES));
        let b = blockschluessel(quelle.clone(), 7 * u64::from(PCM_BLOCK_FRAMES));
        let c = blockschluessel(quelle, 8 * u64::from(PCM_BLOCK_FRAMES));
        assert_eq!(a, b);
        assert_ne!(a, c);
    }

    #[test]
    fn blockdecode_liefert_nur_das_feste_fenster_und_prueft_abbruch() {
        let datei = wav(PCM_BLOCK_FRAMES * 3);
        let start = u64::from(PCM_BLOCK_FRAMES);
        let block = dekodiere_block(&datei.0, start, &mut || false).unwrap();
        assert_eq!(block.von_frame(), start);
        assert_eq!(block.frames(), PCM_BLOCK_FRAMES);
        assert_eq!(block.bytes(), PCM_BLOCK_BYTES_MAX);
        let erster = block.frame(start).unwrap();
        assert!(
            erster.0.abs() > 0.9,
            "Seek muss am zweiten Block landen, nicht erneut bei Frame 0"
        );
        assert!(block.frame(start - 1).is_none());
        assert!(matches!(
            dekodiere_block(&datei.0, 0, &mut || true),
            Err(Streamfehler::Abgebrochen)
        ));
    }

    fn bits(frame: Option<(f32, f32)>) -> Option<(u32, u32)> {
        frame.map(|(l, r)| (l.to_bits(), r.to_bits()))
    }

    /// Fortlaufende Blöcke dekodieren warm weiter — Sample für Sample wie kalt.
    ///
    /// Eine Quellenkopie mit warmen Decodern liest sechs Blöcke nacheinander über den Broker: Nur
    /// der erste öffnet die Datei, die übrigen fünf setzen am Ende des vorigen an, und jeder ist
    /// bitgleich mit dem kalt dekodierten Block derselben Stelle. Der letzte endet am Dateiende
    /// (777 Frames) und hinterlässt keinen warmen Decoder.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn fortlaufende_bloecke_dekodieren_warm_weiter_und_bitgleich() {
        let bloecke = 6u64;
        let frames = PCM_BLOCK_FRAMES * 5 + 777;
        // Zwei Dateien mit denselben Bytes: Gezählt wird je Dateiname, und der kalte Vergleich soll
        // die Zählung des warmen Wegs nicht berühren.
        let datei = wav(frames);
        let vergleich = wav(frames);
        let quelle = PcmQuelle::dateifassung(datei.0.clone()).await.unwrap();
        let broker = Laufzeitbroker::speicherschonend();

        decodearbeit_beobachten(&datei.0);
        let warme = quelle.mit_warmen_decodern();
        for k in 0..bloecke {
            let von = k * u64::from(PCM_BLOCK_FRAMES);
            let warm = block_anfordern_mit(&broker, warme.clone(), von, Jobklasse::Analyse, None)
                .await
                .unwrap();
            let arbeit = decodearbeit(&datei.0);
            assert_eq!(
                (arbeit.oeffnungen, arbeit.warm),
                (1, k),
                "Block {k}: {arbeit:?}"
            );
            let kalt = dekodiere_block(&vergleich.0, von, &mut || false).unwrap();
            assert_eq!(warm.frames(), kalt.frames(), "Block {k}");
            for frame in von..von + u64::from(kalt.frames()) {
                assert_eq!(
                    bits(warm.frame(frame)),
                    bits(kalt.frame(frame)),
                    "Block {k}, Frame {frame}"
                );
            }
        }
        assert_eq!(
            warme.warm.as_ref().map(|w| w.plaetze.lock().unwrap().len()),
            Some(0),
            "am Dateiende bleibt kein warmer Decoder liegen"
        );

        // Kontrolle: ohne warme Decoder öffnet jeder Block selbst.
        let anders = wav(PCM_BLOCK_FRAMES * 3);
        let kalte = PcmQuelle::dateifassung(anders.0.clone()).await.unwrap();
        decodearbeit_beobachten(&anders.0);
        for k in 0..3u64 {
            block_anfordern_mit(
                &broker,
                kalte.clone(),
                k * u64::from(PCM_BLOCK_FRAMES),
                Jobklasse::Analyse,
                None,
            )
            .await
            .unwrap();
        }
        let arbeit = decodearbeit(&anders.0);
        assert_eq!((arbeit.oeffnungen, arbeit.warm), (3, 0), "{arbeit:?}");
    }

    /// Welcher warme Decoder einen Block bekommt: der, der genau dort ansetzt; bei einem Codec mit
    /// Vorlauf vom Dateianfang (AAC) sonst der späteste davor — nie einer dahinter, und bei allen
    /// anderen Codecs keiner, der erst eine Strecke weiterdekodieren müsste.
    #[test]
    fn ein_warmer_decoder_setzt_genau_an_oder_bei_aac_davor() {
        let datei = wav(PCM_BLOCK_FRAMES * 2);
        let warm = |naechster: u64, vorlauf: CodecPreroll| {
            let mut quelle = Geoeffnet::oeffne(&datei.0).unwrap();
            quelle.preroll = vorlauf;
            WarmerDecoder::neu(quelle, naechster, Vec::new(), naechster, 0, naechster)
        };
        let block = u64::from(PCM_BLOCK_FRAMES);

        let platz = WarmeDecoder::default();
        platz.lege(warm(block, CodecPreroll::Frames(0)));
        assert!(
            platz.nimm(2 * block).is_none(),
            "ohne Vorlauf vom Anfang keine Strecke"
        );
        assert!(platz.nimm(0).is_none(), "nie einer dahinter");
        assert_eq!(platz.nimm(block).map(|w| w.naechster), Some(block));
        assert!(
            platz.nimm(block).is_none(),
            "herausgenommen ist herausgenommen"
        );

        let aac = WarmeDecoder::default();
        aac.lege(warm(block, CodecPreroll::FromStart));
        aac.lege(warm(3 * block, CodecPreroll::FromStart));
        aac.lege(warm(5 * block, CodecPreroll::FromStart));
        assert_eq!(
            aac.nimm(4 * block).map(|w| w.naechster),
            Some(3 * block),
            "der späteste davor"
        );
        assert_eq!(aac.nimm(5 * block).map(|w| w.naechster), Some(5 * block));
        assert!(aac.nimm(0).is_none());

        // Höchstens drei: Der vierte verdrängt den ältesten, derselbe Platz ersetzt.
        let voll = WarmeDecoder::default();
        for k in 1..=4 {
            voll.lege(warm(k * block, CodecPreroll::Frames(0)));
        }
        voll.lege(warm(4 * block, CodecPreroll::Frames(0)));
        let mut stellen: Vec<u64> = voll
            .plaetze
            .lock()
            .unwrap()
            .iter()
            .map(|w| w.naechster)
            .collect();
        stellen.sort_unstable();
        assert_eq!(stellen, [2 * block, 3 * block, 4 * block]);
    }

    #[test]
    fn paketlaengenscan_bleibt_ohne_pcm_und_ist_abbrechbar() {
        let datei = wav(12_345);
        let mut geoeffnet = Geoeffnet::oeffne(&datei.0).unwrap();
        let mut bilanz = Paketbilanz::default();
        let frames = geoeffnet
            .frames_bis_eof(&mut bilanz, &mut || false)
            .unwrap();
        assert_eq!(frames, 12_345);
        assert_eq!(
            bilanz,
            Paketbilanz::default(),
            "eine heile Datei hinterlaesst nichts in der Bilanz"
        );
        assert!(matches!(
            geoeffnet.frames_bis_eof(&mut bilanz, &mut || true),
            Err(Streamfehler::Abgebrochen)
        ));
    }

    /// Der Wortlaut ist derselbe wie im residenten Decoder
    /// (`decode/symphonia.rs`, `fn teilergebnis`); die Oberflaeche zeigt ihn
    /// woertlich an. Mit Kontrolle: Ein glatter Lauf sagt nichts.
    #[test]
    fn die_paketbilanz_spricht_im_wortlaut_des_residenten_decoders() {
        assert_eq!(
            Paketbilanz::default().teilergebnis(),
            None,
            "glatter Lauf, kein Wort"
        );

        let nur_abbruch = Paketbilanz {
            uebersprungen: 0,
            abbruch: true,
        }
        .teilergebnis()
        .expect("ein Abbruch meldet");
        assert_eq!(
            nur_abbruch,
            "abgebrochen vor dem Dateiende, weil die Codec-Parameter mitten in der \
             Datei wechseln (verketteter OGG- oder MP4-Strom)",
            "Wort fuer Wort wie `decode/symphonia.rs`"
        );
        assert!(
            !nur_abbruch.contains("übersprungen"),
            "ohne uebersprungene Pakete steht davon nichts da: {nur_abbruch}"
        );

        let eines = Paketbilanz {
            uebersprungen: 1,
            abbruch: false,
        }
        .teilergebnis()
        .expect("ein Paket meldet");
        assert_eq!(eines, "ein beschädigtes Paket wurde übersprungen");

        let viele = Paketbilanz {
            uebersprungen: 7,
            abbruch: false,
        }
        .teilergebnis()
        .expect("sieben Pakete melden");
        assert_eq!(viele, "7 beschädigte Pakete wurden übersprungen");

        let beides = Paketbilanz {
            uebersprungen: 2,
            abbruch: true,
        }
        .teilergebnis()
        .expect("beides meldet");
        assert!(beides.contains("; "), "beide Teile in einem Satz: {beides}");
    }

    /// Encoder-Trim kommt aus dem Container, nicht aus einer Schaetzung. Eine
    /// WAV traegt weder Delay noch Padding — genau das muss die Probe sagen,
    /// und sie darf keinen Hinweis erfinden.
    #[test]
    fn eine_heile_quelle_nennt_den_encoder_trim_und_keinen_hinweis() {
        let datei = wav(12_345);
        let quelle = PcmQuelle::dateifassung_im_worker(&datei.0, &mut || false).unwrap();
        assert_eq!(quelle.nachweis().enc_delay, 0);
        assert_eq!(quelle.nachweis().enc_padding, 0);
        assert_eq!(quelle.nachweis().hinweis, None);
        assert_eq!(quelle.info().frames, Some(12_345));
    }

    /// Die Grenze des Hinweises.
    ///
    /// Die Datei nennt im `data`-Kopf mehr Bytes, als sie hat. Weil der Container damit
    /// eine Laenge nennt, laeuft der Paketlauf gar nicht — die Probe sieht die Kuerzung
    /// nicht und meldet die versprochene Laenge.
    #[test]
    fn eine_gekuerzte_datei_faellt_erst_beim_lesen_auf_nicht_schon_bei_der_probe() {
        let datei = wav(12_345);
        let roh = std::fs::read(&datei.0).unwrap();
        let gekuerzt = &roh[..roh.len() - 4_000];
        std::fs::write(&datei.0, gekuerzt).unwrap();

        let quelle = PcmQuelle::dateifassung_im_worker(&datei.0, &mut || false).unwrap();
        assert_eq!(
            quelle.info().frames,
            Some(12_345),
            "der Kopf verspricht weiterhin die volle Laenge"
        );
        assert_eq!(quelle.nachweis().hinweis, None, "und nichts wird erfunden");
        let hinter_dem_ende = dekodiere_block(&datei.0, 0, &mut || false);
        assert!(
            hinter_dem_ende.is_err(),
            "der Block hinter dem Dateiende scheitert laut"
        );
    }

    #[test]
    fn worker_metadatenweg_ist_synchron_abbrechbar_und_erkennt_dateiaustausch() {
        let datei = wav(12_345);
        let fehler = PcmQuelle::dateifassung_im_worker(&datei.0, &mut || true).unwrap_err();
        assert_eq!(fehler, Streamfehler::Abgebrochen);

        let mut geaendert = false;
        let fehler = PcmQuelle::dateifassung_im_worker(&datei.0, &mut || {
            if !geaendert {
                let mut ausgabe = std::fs::OpenOptions::new()
                    .append(true)
                    .open(&datei.0)
                    .unwrap();
                ausgabe.write_all(&[0]).unwrap();
                ausgabe.sync_all().unwrap();
                geaendert = true;
            }
            false
        })
        .unwrap_err();
        assert_eq!(fehler, Streamfehler::QuelleGeaendert);
    }

    /// Der Schluessel einer PCM-Quelle — und mit ihm der jedes Blocks, jeder Analyse
    /// und jeder Welle, die ihn tragen — folgt dem Inhalt. Gleiche Laenge, gleiche
    /// Aenderungszeit, anderer Inhalt: ein anderer Schluessel, und ein Block, der unter
    /// dem alten schon im Cache liegt, wird nicht fuer die neue Datei ausgeliefert.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn pcm_cache_liefert_nach_gleich_langem_austausch_nicht_die_alten_samples() {
        fn zeit_setzen(pfad: &Path, zeit: std::time::SystemTime) {
            let datei = std::fs::OpenOptions::new().write(true).open(pfad).unwrap();
            datei.set_modified(zeit).unwrap();
        }
        let datei = wav(PCM_BLOCK_FRAMES * 2);
        let fest = std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000);
        zeit_setzen(&datei.0, fest);
        let broker = Laufzeitbroker::speicherschonend();

        let alt = PcmQuelle::dateifassung_im_worker(&datei.0, &mut || false).unwrap();
        let alter_block = block_anfordern_mit(&broker, alt.clone(), 0, Jobklasse::Analyse, None)
            .await
            .unwrap();
        let alter_wert = alter_block.frame(100).unwrap();

        // Gleich lang, gleiche Zeit, anderer Inhalt: jedes Sample negiert
        // (mono, 16 Bit; der Kopf der Testdatei ist 44 Byte lang).
        let mut roh = std::fs::read(&datei.0).unwrap();
        for paar in roh[44..].as_chunks_mut::<2>().0 {
            *paar = i16::from_le_bytes(*paar).wrapping_neg().to_le_bytes();
        }
        std::fs::write(&datei.0, &roh).unwrap();
        zeit_setzen(&datei.0, fest);

        let neu = PcmQuelle::dateifassung_im_worker(&datei.0, &mut || false).unwrap();
        assert_eq!(alt.fassung().laenge, neu.fassung().laenge);
        assert_eq!(alt.fassung().geaendert_ns, neu.fassung().geaendert_ns);
        assert_ne!(
            alt.schluessel(),
            neu.schluessel(),
            "gleich lange Bytes mit zurueckgesetzter Zeit duerfen den Schluessel der alten Datei nicht tragen"
        );
        let neuer_block = block_anfordern_mit(&broker, neu, 0, Jobklasse::Analyse, None)
            .await
            .unwrap();
        assert_ne!(
            alter_wert,
            neuer_block.frame(100).unwrap(),
            "der Cache hat die Samples der alten Datei ausgeliefert"
        );
        assert_eq!(
            broker.bilanz().worker_gestartet,
            2,
            "zwei Inhaltsfassungen, zwei Decodes"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn zwei_decks_teilen_einen_pcm_decode_und_cacheblock() {
        let datei = wav(PCM_BLOCK_FRAMES * 2);
        let quelle = PcmQuelle::dateifassung(datei.0.clone()).await.unwrap();
        let broker = Laufzeitbroker::speicherschonend();
        let wunsch = Blockwunsch {
            deck: 0,
            epoche: 1,
            slot: 0,
            von_frame: 0,
            absicht_generation: 1,
        };
        let (a, b) = tokio::join!(
            block_anfordern(&broker, quelle.clone(), wunsch),
            block_anfordern(&broker, quelle, Blockwunsch { deck: 1, ..wunsch }),
        );
        let a = a.unwrap();
        let b = b.unwrap();
        assert_eq!(a.von_frame(), b.von_frame());
        assert_eq!(a.frame(100), b.frame(100));
        assert_eq!(broker.bilanz().worker_gestartet, 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn analyse_block_teilt_cache_ohne_deckslot_absicht() {
        let datei = wav(PCM_BLOCK_FRAMES * 2);
        let quelle = PcmQuelle::dateifassung_im_worker(&datei.0, &mut || false).unwrap();
        let broker = Laufzeitbroker::speicherschonend();
        let analyse = block_anfordern_mit(&broker, quelle.clone(), 0, Jobklasse::Analyse, None)
            .await
            .unwrap();
        let deck = block_anfordern(
            &broker,
            quelle,
            Blockwunsch {
                deck: 4,
                epoche: 1,
                slot: 0,
                von_frame: 0,
                absicht_generation: 1,
            },
        )
        .await
        .unwrap();
        assert_eq!(analyse.frame(100), deck.frame(100));
        assert_eq!(broker.bilanz().worker_gestartet, 1);
    }

    /// Der Kontrollfall steht daneben: Füllen die Wartenden die Plätze der Klasse (vier Blockjobs zugleich),
    /// kommt ein neuer in der Reihe nicht vorbei.
    #[test]
    fn ein_block_hat_sofort_platz_solange_fuer_alle_wartenden_und_ihn_platz_ist() {
        let datei = wav(PCM_BLOCK_FRAMES * 8);
        let quelle = PcmQuelle::dateifassung_im_worker(&datei.0, &mut || false).unwrap();
        let broker = Laufzeitbroker::speicherschonend();
        let wunsch = Blockwunsch {
            deck: 0,
            epoche: 1,
            slot: 0,
            von_frame: 0,
            absicht_generation: 1,
        };
        assert!(
            block_hat_sofort_platz(&broker, &quelle, wunsch),
            "ein leerer Haushalt hat Platz"
        );
        // Je Wartender ein eigenes Deck.
        let anderer = |n: u64| Blockwunsch {
            deck: u8::try_from(n).expect("wenige Wartende"),
            slot: 1,
            von_frame: u64::from(PCM_BLOCK_FRAMES) * n,
            ..wunsch
        };
        // Ein anderer Block wartet (angemeldet, nie gestartet): Er kommt zuerst dran, aber die Klasse darf vier
        // Blockjobs zugleich.
        broker
            .haushalt()
            .anmelden(anderer(1).bedarf(&quelle))
            .unwrap();
        assert!(
            block_hat_sofort_platz(&broker, &quelle, wunsch),
            "ein Wartender nimmt den Platz nicht, solange für beide Platz ist"
        );
        // Vier Wartende füllen die vier Plätze der Klasse: Der Neue käme nicht vorbei.
        for n in 2..=4 {
            broker
                .haushalt()
                .anmelden(anderer(n).bedarf(&quelle))
                .unwrap();
        }
        assert!(
            !block_hat_sofort_platz(&broker, &quelle, wunsch),
            "vier Wartende füllen die Plätze der Klasse: kein sofortiger Platz"
        );
    }

    // -----------------------------------------------------------------------
    //
    // Genügt eine Live-Reserve von einem Slot bei vier laufenden Jobs? Das zeigen der kleinste PCM-Vorrat und die
    // Wartezeit. Die Proben der Reserve in `mod.rs` und `broker.rs` fahren die Reihenfolge mit Testgrenzen (zwei
    // Einheiten, ein Auftrag je Klasse).

    const PLANMASS_EINZELWARTEZEIT: Duration = Duration::from_millis(500);
    const PLANMASS_ZUWACHS: Duration = Duration::from_millis(50);
    /// Nach dieser Frist gilt ein Block als „kommt nicht“ — nur der Schutz vor dem Hängen. In der Kontrolle
    /// (keine Reserve) ist sie das Ende der Szene.
    const HAENGESCHUTZ: Duration = Duration::from_secs(2);
    /// So viele Blöcke rückt der Kopf nach dem Start vor; jede Runde fordert genau einen Nachschubblock an. Zwanzig
    /// Runden, damit der p95 (nächster Rang: der zweitgrößte Wert) einen Ausreißer übersteht.
    const NACHSCHUB_RUNDEN: u64 = 20;

    // Die vier Lastjobs (Welle, Export, Analyse, Render), ihr Haushaltsbild und das Warten darauf stehen in
    // `ressourcen/lastjobs.rs`: Das echte Deck mit Key-Lock fährt dieselbe Last (`deck_transport_proben`).
    use super::super::lastjobs::{LASTEN, Last, Lastbild, MIT_RESERVE, last_steht, lastbild};

    #[derive(Debug, Clone)]
    struct LiveMessung {
        /// Wartezeit des Kopfblocks beim Start: von der Anmeldung bis zur Leihe.
        kopf: Duration,
        /// Wartezeit jedes Nachschubblocks, einer je Runde, aufsteigend.
        nachschub: Vec<Duration>,
        vorrat_min: u64,
        last_vorher: Lastbild,
        last_nachher: Lastbild,
    }

    /// Ein gelieferter Block: sein Wunsch, die Wartezeit ab der Anmeldung und die Leihe.
    type Lieferung = (Blockwunsch, Duration, RessourcenLeihe<PcmBlock>);

    /// Meldet die Wünsche zugleich an (wie die Pumpe) und wartet auf alle; jede Lieferung trägt ihre eigene
    /// Wartezeit ab der gemeinsamen Anmeldung. Kommt einer nicht binnen [`HAENGESCHUTZ`], sind die übrigen
    /// abgemeldet und der Grund ist der Rückgabewert. Die Reihenfolge der Anmeldung am Haushalt ist bei mehreren
    /// Wünschen nicht die der Liste (jeder läuft in einer eigenen Aufgabe auf dem Executor): Was auf seine Stelle
    /// in der Reihe angewiesen ist, bekommt darum einen Aufruf für sich allein.
    async fn liefere(
        broker: &Laufzeitbroker,
        quelle: &PcmQuelle,
        wuensche: &[Blockwunsch],
    ) -> Result<Vec<Lieferung>, String> {
        let beginn = Instant::now();
        let mut aufgaben: Vec<_> = wuensche
            .iter()
            .map(|&wunsch| {
                let (broker, quelle) = (broker.clone(), quelle.clone());
                tokio::spawn(async move {
                    let ergebnis = block_anfordern(&broker, quelle, wunsch).await;
                    (wunsch, beginn.elapsed(), ergebnis)
                })
            })
            .collect();
        let mut geliefert = Vec::with_capacity(aufgaben.len());
        let mut fehler = None;
        for (aufgabe, wunsch) in aufgaben.iter_mut().zip(wuensche) {
            let nummer = wunsch.von_frame / u64::from(PCM_BLOCK_FRAMES);
            let rest = HAENGESCHUTZ.saturating_sub(beginn.elapsed());
            match tokio::time::timeout(rest, aufgabe).await {
                Ok(Ok((wunsch, wartezeit, Ok(leihe)))) => {
                    geliefert.push((wunsch, wartezeit, leihe))
                }
                Ok(Ok((_, _, Err(grund)))) => {
                    fehler = Some(format!("Block {nummer}: {grund}"));
                    break;
                }
                Ok(Err(grund)) => {
                    fehler = Some(format!("Block {nummer}: Aufgabe gestorben ({grund})"));
                    break;
                }
                Err(_) => {
                    fehler = Some(format!(
                        "Block {nummer} kam nicht binnen {HAENGESCHUTZ:?} - der Live-Abnehmer bekam keinen Platz"
                    ));
                    break;
                }
            }
        }
        match fehler {
            None => Ok(geliefert),
            Some(grund) => {
                for aufgabe in &aufgaben {
                    aufgabe.abort();
                }
                Err(grund)
            }
        }
    }

    /// Eine Szene: ein Deck startet in Block 2, spielt [`NACHSCHUB_RUNDEN`] Blöcke weiter, und sein Vorhalt holt
    /// jeden Block vom echten Broker — mit oder ohne die vier Lastjobs daneben.
    async fn live_szene(grenzen: Grenzen, mit_last: bool) -> Result<LiveMessung, String> {
        let block = u64::from(PCM_BLOCK_FRAMES);
        // Block 0 bis 1 dahinter, der Kopf in Block 2, dazu die Runden und der Vorhalt voraus, und einer als Rand.
        let bloecke = 2 + NACHSCHUB_RUNDEN + VORAUS_BLOECKE as u64 + 2;
        let datei = wav(PCM_BLOCK_FRAMES * u32::try_from(bloecke).expect("klein genug"));
        let quelle = PcmQuelle::dateifassung_im_worker(&datei.0, &mut || false)
            .map_err(|e| e.to_string())?;
        let frames = quelle
            .info()
            .frames
            .ok_or("die Probe-WAV nennt ihre Länge")?;
        let broker = Laufzeitbroker::neu(grenzen).map_err(|e| format!("{e:?}"))?;
        let erwartet_laufend = LASTEN.len().min(usize::from(
            grenzen.cpu_einheiten - grenzen.reserve_cpu_live,
        ));

        let (last, last_vorher) = if mit_last {
            let last = Last::anmelden(&broker);
            let bild = last_steht(&broker, &last, erwartet_laufend).await;
            (Some(last), bild)
        } else {
            (None, lastbild(&broker))
        };

        // Der Start: Der Kopf steht mitten in Block 2. Der Plan wünscht den Kopfblock zuerst; wie die Pumpe holt
        // diese Szene ihn vor dem Rest des Fensters („Alles Übrige darf den lesbaren Anfang nicht aufhalten“),
        // und seine Wartezeit ist die des Starts.
        let mut vorhalt = StreamVorhalt::neu(0, quelle.info()).map_err(|e| e.to_string())?;
        let mut kopf = 2 * block + 5_000;
        let plan = vorhalt.steuerung_mut().cursor_fortschreiben(kopf);
        vorhalt.plan_uebernehmen(&plan);
        let (kopfwunsch, rest) = plan
            .wuensche
            .split_first()
            .ok_or("der Plan wünscht nichts")?;
        if kopfwunsch.von_frame != 2 * block {
            return Err(format!(
                "der Plan wünscht nicht zuerst den Kopfblock, sondern Block {}",
                kopfwunsch.von_frame / block
            ));
        }
        let mut start = liefere(&broker, &quelle, &[*kopfwunsch]).await?;
        let kopf_wartezeit = start[0].1;
        start.extend(liefere(&broker, &quelle, rest).await?);
        for (wunsch, _, leihe) in start {
            assert!(
                vorhalt.block_uebernehmen(wunsch, leihe),
                "der Slot erwartet den Block"
            );
        }

        // Das Deck spielt weiter: Der Kopf tritt in den nächsten Block, der Vorhalt wünscht den Nachschub.
        let (mut nachschub, mut vorrat_min) = (Vec::new(), u64::MAX);
        for _ in 0..NACHSCHUB_RUNDEN {
            kopf += block;
            let plan = vorhalt.steuerung_mut().cursor_fortschreiben(kopf);
            vorhalt.plan_uebernehmen(&plan);
            // Der Vorrat in diesem Augenblick: alles, was ohne den Nachschub ab dem Kopf lesbar ist.
            vorrat_min = vorrat_min.min(vorrat_frames(&vorhalt.belegung(), kopf, frames, None));
            for (wunsch, wartezeit, leihe) in liefere(&broker, &quelle, &plan.wuensche).await? {
                nachschub.push(wartezeit);
                assert!(
                    vorhalt.block_uebernehmen(wunsch, leihe),
                    "der Slot erwartet den Block"
                );
            }
        }
        nachschub.sort();
        let last_nachher = lastbild(&broker);
        if let Some(last) = last {
            last.beenden().await;
        }
        Ok(LiveMessung {
            kopf: kopf_wartezeit,
            nachschub,
            vorrat_min,
            last_vorher,
            last_nachher,
        })
    }

    /// p95 nach dem Rang (nächster Rang): bei zwanzig Werten der zweitgrößte.
    fn p95(aufsteigend: &[Duration]) -> Duration {
        aufsteigend[(aufsteigend.len() * 95).div_ceil(100) - 1]
    }

    fn vorrat_ms(frames: u64) -> i128 {
        i128::from(frames) * 1000 / 48_000
    }

    /// Die PCM-Reserve in Millisekunden: was dem Deck an Vorrat bleibt, wenn der Nachschub so lange braucht wie
    /// sein p95 in dieser Szene. (Der größte Wert ginge ein einzelner Scheduler-Aussetzer des Rechners ein; für ihn
    /// gilt die harte Obergrenze von 500 ms.)
    fn reserve_ms(m: &LiveMessung) -> i128 {
        vorrat_ms(m.vorrat_min) - p95(&m.nachschub).as_millis() as i128
    }

    /// Das Urteil: alle Verstöße gegen die Grenzwerte, leer heißt „eingehalten“. `Err` ist ein Verstoß für sich —
    /// der Live-Abnehmer ist nicht durchgekommen. Derselbe Melder urteilt über den guten und über den schlechten
    /// Fall.
    fn live_verstoesse(
        solo: &LiveMessung,
        last: &Result<LiveMessung, String>,
        erwartet: Lastbild,
    ) -> Vec<String> {
        let last = match last {
            Ok(last) => last,
            Err(grund) => return vec![format!("bei laufender Last: {grund}")],
        };
        let mut v = Vec::new();
        if last.last_vorher != erwartet {
            v.push(format!(
                "Haushalt nach dem Aufbau der Last: {:?}, erwartet {erwartet:?}",
                last.last_vorher
            ));
        }
        if last.last_nachher != erwartet {
            v.push(format!(
                "Haushalt am Ende der Messung: {:?}, erwartet {erwartet:?} - die Last stand nicht die ganze Zeit",
                last.last_nachher
            ));
        }
        let schlimmste = last.nachschub.last().copied().unwrap_or_default();
        if last.kopf > PLANMASS_EINZELWARTEZEIT {
            v.push(format!("Kopfblock wartete {:?}", last.kopf));
        }
        if schlimmste > PLANMASS_EINZELWARTEZEIT {
            v.push(format!("ein Nachschubblock wartete {schlimmste:?}"));
        }
        if p95(&last.nachschub) > p95(&solo.nachschub) + PLANMASS_ZUWACHS {
            v.push(format!(
                "p95 des Nachschubs {:?} gegen {:?} allein",
                p95(&last.nachschub),
                p95(&solo.nachschub)
            ));
        }
        if last.vorrat_min < solo.vorrat_min {
            v.push(format!(
                "Vorrat {} Frames gegen {} allein",
                last.vorrat_min, solo.vorrat_min
            ));
        }
        if vorrat_ms(last.vorrat_min) <= PLANMASS_EINZELWARTEZEIT.as_millis() as i128 {
            v.push(format!(
                "der Vorrat ({} ms) deckt die zulässige Einzelwartezeit nicht",
                vorrat_ms(last.vorrat_min)
            ));
        }
        if reserve_ms(last) < reserve_ms(solo) - PLANMASS_ZUWACHS.as_millis() as i128 {
            v.push(format!(
                "PCM-Reserve {} ms gegen {} ms allein",
                reserve_ms(last),
                reserve_ms(solo)
            ));
        }
        v
    }

    fn zeige(name: &str, m: &LiveMessung) {
        println!(
            "MESSUNG {name}: Kopfblock {:?}, Nachschub p95 {:?} / größter {:?} ({} Runden), kleinster Vorrat {} Frames = {} ms, \
             PCM-Reserve {} ms, Haushalt vorher {:?}, nachher {:?}",
            m.kopf,
            p95(&m.nachschub),
            m.nachschub.last().copied().unwrap_or_default(),
            m.nachschub.len(),
            m.vorrat_min,
            vorrat_ms(m.vorrat_min),
            reserve_ms(m),
            m.last_vorher,
            m.last_nachher
        );
    }

    /// Rot ohne die Reserve: `HADES_MUTANT=live_reserve_aus` (die Reserve im Haushalt ausgeschaltet — alle vier
    /// Lastjobs laufen, der Live-Abnehmer bekommt keinen Platz), und die Szene daneben mit Grenzen ohne Reserve.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ein_slot_live_reserve_haelt_den_live_abnehmer_bei_vier_lastjobs_im_planmass() {
        let solo = live_szene(Grenzen::speicherschonend(), false)
            .await
            .expect("allein kommt jeder Block");
        let last = live_szene(Grenzen::speicherschonend(), true).await;
        zeige("allein", &solo);
        if let Ok(last) = &last {
            zeige("unter vier Lastjobs", last);
        }
        let verstoesse = live_verstoesse(&solo, &last, MIT_RESERVE);
        assert!(
            verstoesse.is_empty(),
            "die Live-Reserve von einem Slot hält das Planmaß nicht: {verstoesse:#?}"
        );
    }

    /// Kontrolle der Szene: Dieselben Grenzen ohne Live-Reserve — alle vier Lastjobs laufen, die CPU ist
    /// belegt, und der Live-Abnehmer bekommt keinen Platz, solange die Last steht. Der Melder muss das sagen;
    /// ohne diese Probe bewiese ein grüner Lauf oben nur, dass die Szene nichts misst.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ohne_live_reserve_bekommt_der_live_abnehmer_bei_vier_lastjobs_keinen_platz() {
        let ohne = Grenzen {
            reserve_cpu_live: 0,
            reserve_io_live: 0,
            reserve_bytes_live: 0,
            ..Grenzen::speicherschonend()
        };
        let solo = live_szene(Grenzen::speicherschonend(), false)
            .await
            .expect("allein kommt jeder Block");
        let last = live_szene(ohne, true).await;
        let grund = last
            .as_ref()
            .expect_err("ohne Reserve darf der Live-Abnehmer nicht durchkommen");
        assert!(
            grund.contains("keinen Platz"),
            "der Live-Abnehmer scheitert am Platz, nicht an etwas anderem: {grund}"
        );
        let verstoesse = live_verstoesse(&solo, &last, MIT_RESERVE);
        assert_eq!(verstoesse.len(), 1, "{verstoesse:#?}");
    }

    /// Kontrolle des Melders: Er findet jeden der Verstöße, wenn man ihn ihm hinhält. Ohne diese Probe
    /// wäre „keine Verstöße“ eine Null ohne Beleg, dass der Melder treffen könnte.
    #[test]
    fn der_melder_der_live_reserve_findet_jeden_verstoss() {
        let ms = Duration::from_millis;
        let gut = LiveMessung {
            kopf: ms(2),
            nachschub: vec![ms(1); 20],
            vorrat_min: 4 * u64::from(PCM_BLOCK_FRAMES) - 5_000,
            last_vorher: MIT_RESERVE,
            last_nachher: MIT_RESERVE,
        };
        assert_eq!(
            live_verstoesse(&gut, &Ok(gut.clone()), MIT_RESERVE),
            Vec::<String>::new(),
            "Kontrollfall: dieselbe Messung ist kein Verstoß"
        );
        let schlecht = |aendern: &dyn Fn(&mut LiveMessung)| {
            let mut m = gut.clone();
            aendern(&mut m);
            live_verstoesse(&gut, &Ok(m), MIT_RESERVE)
        };
        assert!(
            !schlecht(&|m| m.kopf = ms(600)).is_empty(),
            "Kopfblock über 500 ms"
        );
        assert!(
            !schlecht(&|m| m.nachschub[19] = ms(501)).is_empty(),
            "Nachschubblock über 500 ms"
        );
        assert!(
            !schlecht(&|m| m.nachschub = vec![ms(60); 20]).is_empty(),
            "p95 mehr als 50 ms über allein"
        );
        assert!(
            !schlecht(&|m| m.vorrat_min -= 1).is_empty(),
            "Vorrat kleiner als allein"
        );
        assert!(
            !schlecht(&|m| m.vorrat_min = 24_000).is_empty(),
            "Vorrat deckt 500 ms nicht"
        );
        assert!(
            !schlecht(&|m| m.last_vorher.laufend = 4).is_empty(),
            "Last nach dem Aufbau nicht wie erwartet"
        );
        assert!(
            !schlecht(&|m| m.last_nachher.wartend = 0).is_empty(),
            "Last am Ende nicht wie erwartet"
        );
        assert_eq!(
            live_verstoesse(&gut, &Err("kein Platz".to_string()), MIT_RESERVE).len(),
            1,
            "ein ausbleibender Block ist ein Verstoß"
        );
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn fehlgeschlagener_slot_bekommt_am_selben_cursor_einen_retry() {
        let datei = wav(PCM_BLOCK_FRAMES * 2);
        let quelle = PcmQuelle::dateifassung_im_worker(&datei.0, &mut || false).unwrap();
        let broker = Laufzeitbroker::speicherschonend();
        let mut vorhalt = StreamVorhalt::neu(2, quelle.info()).unwrap();

        let erster_plan = vorhalt.steuerung_mut().cursor_fortschreiben(0);
        vorhalt.plan_uebernehmen(&erster_plan);
        let fehlgeschlagen = erster_plan.wuensche[0];
        assert!(vorhalt.block_fehlgeschlagen(fehlgeschlagen));

        let gleicher_cursor = vorhalt.steuerung_mut().cursor_fortschreiben(0);
        assert!(
            gleicher_cursor.wuensche.is_empty(),
            "die Sollbelegung allein erkennt den leeren Ist-Slot nicht"
        );
        vorhalt.plan_uebernehmen(&gleicher_cursor);
        let retry_plan = vorhalt.fehlende_neu_anfordern();
        let retry = retry_plan
            .wuensche
            .iter()
            .copied()
            .find(|wunsch| wunsch.slot == fehlgeschlagen.slot)
            .expect("fehlender aktueller Slot wird erneut angefordert");
        assert_eq!(retry.von_frame, fehlgeschlagen.von_frame);
        assert!(retry.absicht_generation > fehlgeschlagen.absicht_generation);
        assert!(
            vorhalt.fehlende_neu_anfordern().wuensche.is_empty(),
            "ein laufender Retry wird nicht bei jedem Pumpzyklus verdoppelt"
        );

        let block = block_anfordern(&broker, quelle, retry).await.unwrap();
        assert!(vorhalt.block_uebernehmen(retry, block));
        assert!(vorhalt.momentaufnahme().frame(retry.von_frame).is_some());
    }

    #[test]
    fn spaetes_resultat_passt_nur_zur_aktuellen_slotbelegung() {
        let block = u64::from(PCM_BLOCK_FRAMES);
        let mut vorhalt = StreamVorhalt::neu(2, info(Some(100 * block))).unwrap();
        let erster_plan = vorhalt.steuerung_mut().springen(10 * block);
        vorhalt.plan_uebernehmen(&erster_plan);
        let alt = erster_plan.wuensche[0];
        assert!(vorhalt.erwartet(alt, alt.von_frame));

        let neuer_plan = vorhalt.steuerung_mut().springen(70 * block);
        vorhalt.plan_uebernehmen(&neuer_plan);
        assert!(
            !vorhalt.erwartet(alt, alt.von_frame),
            "der alte Slot darf nach dem Seek nicht mehr angenommen werden"
        );

        let gleich = neuer_plan.wuensche[0];
        let richtung = vorhalt
            .steuerung_mut()
            .setze_richtung(Richtung::Rueckwaerts);
        vorhalt.plan_uebernehmen(&richtung);
        if richtung.erwartet[usize::from(gleich.slot)] == Some(gleich.von_frame) {
            assert!(
                vorhalt.erwartet(gleich, gleich.von_frame),
                "derselbe immutable Block darf epochenuebergreifend fertig werden"
            );
        }
    }

    #[test]
    fn snapshot_ohne_block_liefert_stille_statt_zu_raten() {
        let leer = StreamMomentaufnahme {
            epoche: 7,
            bloecke: std::array::from_fn(|_| None),
        };
        assert_eq!(leer.residente_bytes(), 0);
        assert!(leer.frame(0).is_none());
        assert!(leer.frame(u64::from(PCM_BLOCK_FRAMES) * 3 + 17).is_none());
    }

    #[test]
    fn kritische_bloecke_sind_einer_mitten_im_block_und_zwei_an_der_grenze() {
        let block = u64::from(PCM_BLOCK_FRAMES);
        let frames = Some(100 * block);
        // Mitten im Block: nur dieser.
        assert_eq!(
            kritische_bloecke(10 * block + 5_000, frames, None),
            vec![10 * block]
        );
        // Genau BEREIT_VORLAUF_FRAMES + 2 vor der Grenze reicht der Vorlauf
        // gerade in den Nachbarn - einen Frame weiter vorn noch nicht.
        let grenze = 11 * block;
        assert_eq!(
            kritische_bloecke(grenze - (BEREIT_VORLAUF_FRAMES + 2), frames, None),
            vec![10 * block, 11 * block]
        );
        assert_eq!(
            kritische_bloecke(grenze - (BEREIT_VORLAUF_FRAMES + 3), frames, None),
            vec![10 * block]
        );
        // Gerade hinter der Grenze: Die erste Stuetzstelle (`pos-1`) liegt noch
        // im Block davor, und der Block am Kopf steht trotzdem vorn.
        assert_eq!(
            kritische_bloecke(grenze, frames, None),
            vec![11 * block, 10 * block]
        );
        // Am Anfang der Datei gibt es nichts davor.
        assert_eq!(kritische_bloecke(0, frames, None), vec![0]);
    }

    #[test]
    fn kritische_bloecke_am_dateiende_und_am_schleifenende() {
        let block = u64::from(PCM_BLOCK_FRAMES);
        // Hinter dem letzten Frame ist Randstille und braucht keinen Block.
        let frames = 3 * block - 10;
        assert_eq!(
            kritische_bloecke(frames - 1, Some(frames), None),
            vec![2 * block]
        );
        // Kurz vor dem Schleifenende wickelt der Kopf an den Anfang. Hinter dem Ende (`8B + 22 +
        // 240`) bleibt es in Block 8: kein Rand.
        let schleife = Framebereich::neu(5 * block + 17, 8 * block + 23).unwrap();
        assert_eq!(
            kritische_bloecke(8 * block + 10, None, Some(schleife)),
            vec![8 * block, 7 * block, 5 * block, 4 * block]
        );
        // Ein Ende knapp vor einer Blockgrenze (100 Frames): Das Fenster am letzten Frame
        // (`bis − 1 + 240 = 8B + 139`) greift in Block 8 — den die Schleife nicht enthaelt.
        let knapp = Framebereich::neu(5 * block + 17, 8 * block - 100).unwrap();
        assert_eq!(
            kritische_bloecke(8 * block - 500, None, Some(knapp)),
            vec![7 * block, 8 * block, 5 * block, 4 * block]
        );
        // Weit vor dem Ende, weit hinter dem Blockanfang: nur der Block am Kopf.
        assert_eq!(
            kritische_bloecke(6 * block + 5_000, None, Some(schleife)),
            vec![6 * block]
        );
        // 100 Frames hinter dem Blockanfang: Der Rueckgriff (239) reicht in den Block davor.
        assert_eq!(
            kritische_bloecke(6 * block + 100, None, Some(schleife)),
            vec![6 * block, 5 * block]
        );
    }

    #[test]
    fn die_abholreihenfolge_nennt_zuerst_was_fuer_bereit_gebraucht_wird() {
        let block = u64::from(PCM_BLOCK_FRAMES);
        let mut s = StreamSteuerung::neu(0, info(Some(100 * block))).unwrap();
        // Genau an einer Blockgrenze: Block 10 am Kopf, und der Block davor
        // gehoert zur ersten Stuetzstelle. Die Hoerreihenfolge allein hiesse
        // `10, 11, 12, 13, 14, 9` - der Block, ohne den der erste Frame nicht
        // lesbar ist, kaeme als letzter.
        let plan = s.cursor_fortschreiben(10 * block);
        let reihenfolge: Vec<u64> = plan.wuensche.iter().map(|w| w.von_frame / block).collect();
        assert_eq!(reihenfolge, vec![10, 9, 11, 12, 13, 14]);
        assert_eq!(s.kritische(), vec![10 * block, 9 * block]);
        assert_eq!(s.cursor(), 10 * block);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn kritisch_bereit_wird_mit_dem_ersten_block_wahr_und_der_vorrat_folgt() {
        let block = u64::from(PCM_BLOCK_FRAMES);
        let datei = wav(PCM_BLOCK_FRAMES * 8);
        let quelle = PcmQuelle::dateifassung_im_worker(&datei.0, &mut || false).unwrap();
        let broker = Laufzeitbroker::speicherschonend();
        let mut vorhalt = StreamVorhalt::neu(1, quelle.info()).unwrap();
        let kopf = 3 * block + 5_000;
        let plan = vorhalt.steuerung_mut().cursor_fortschreiben(kopf);
        vorhalt.plan_uebernehmen(&plan);
        assert!(!vorhalt.kritisch_bereit(), "noch ist nichts da");
        assert_eq!(plan.wuensche[0].von_frame, 3 * block, "der Kopf zuerst");

        let erster = plan.wuensche[0];
        let leihe = block_anfordern(&broker, quelle.clone(), erster)
            .await
            .unwrap();
        assert!(vorhalt.block_uebernehmen(erster, leihe));
        assert!(
            vorhalt.kritisch_bereit(),
            "der Block am Kopf genuegt: Der Rest des Vorhalts haelt den Anfang nicht auf"
        );

        let belegung = vorhalt.momentaufnahme().belegung();
        assert_eq!(belegung.iter().flatten().count(), 1);
        assert_eq!(
            vorhalt.belegung(),
            belegung,
            "was der Steuerpfad haelt, ist das, was das Fenster traegt"
        );
        assert_eq!(
            vorrat_frames(&belegung, kopf, 8 * block, None),
            block - 5_000,
            "der Vorrat ist die Strecke bis zur Luecke"
        );
        assert_eq!(
            vorrat_frames(&belegung, kopf + block, 8 * block, None),
            0,
            "wo der Block am Kopf fehlt, ist nichts lesbar"
        );

        // Ein Sprung ans Ende ueberschreibt die Slots der uebrigen Wuensche.
        let uebrig = plan.wuensche[1];
        assert!(vorhalt.wunsch_gilt(uebrig));
        let sprung = vorhalt.steuerung_mut().springen(7 * block);
        vorhalt.plan_uebernehmen(&sprung);
        assert!(
            !vorhalt.wunsch_gilt(uebrig),
            "ein ueberschriebener Wunsch ist keine Arbeit mehr wert"
        );
    }

    #[test]
    fn der_vorrat_ist_am_dateiende_und_in_der_schleife_voll_statt_null() {
        let block = u64::from(PCM_BLOCK_FRAMES);
        let mut belegung = [None; VORHALTE_SLOTS];
        for index in [4u64, 5, 7] {
            belegung[slot_fuer(index * block)] = Some(index * block);
        }
        // Bis zur Luecke bei Block 6.
        assert_eq!(
            vorrat_frames(&belegung, 4 * block + block / 2, 100 * block, None),
            block + block / 2
        );
        let mut voll = [None; VORHALTE_SLOTS];
        for index in 10u64..15 {
            voll[slot_fuer(index * block)] = Some(index * block);
        }
        assert_eq!(
            vorrat_frames(&voll, 10 * block, 100 * block, None),
            VORRAT_DECKEL_FRAMES
        );

        let frames = 2 * block + 1_000;
        let mut ende = [None; VORHALTE_SLOTS];
        ende[slot_fuer(2 * block)] = Some(2 * block);
        assert_eq!(
            vorrat_frames(&ende, 2 * block + 500, frames, None),
            VORRAT_DECKEL_FRAMES
        );
        assert_eq!(
            vorrat_frames(&ende, frames, frames, None),
            VORRAT_DECKEL_FRAMES,
            "auch am Ende selbst"
        );

        // In einer Schleife: voll, wenn alle ihre Bloecke stehen.
        let schleife = Framebereich::neu(5 * block + 17, 7 * block + 23).unwrap();
        let mut stehen = [None; VORHALTE_SLOTS];
        for index in 5u64..=7 {
            stehen[slot_fuer(index * block)] = Some(index * block);
        }
        assert_eq!(
            vorrat_frames(&stehen, 7 * block + 10, 100 * block, Some(schleife)),
            VORRAT_DECKEL_FRAMES
        );
        stehen[slot_fuer(5 * block)] = None;
        assert_eq!(
            vorrat_frames(&stehen, 7 * block + 10, 100 * block, Some(schleife)),
            13,
            "ohne den Anfang der Schleife bleiben die 13 Frames bis zu ihrem Ende"
        );
    }

    #[test]
    fn der_bevorzugte_slot_liegt_fuer_jeden_frame_in_der_slotzahl() {
        let block = u64::from(PCM_BLOCK_FRAMES);
        let mut proben = vec![
            0,
            1,
            block - 1,
            block,
            block + 1,
            u64::MAX / 2,
            u64::MAX - block,
            u64::MAX - 1,
            u64::MAX,
        ];
        // Jede Blockgrenze und ihre Nachbarn ueber vier volle Umlaeufe der Slots.
        for index in 0..4 * VORHALTE_SLOTS as u64 {
            proben.extend([index * block, index * block + 1, (index + 1) * block - 1]);
        }
        for &frame in &proben {
            let slot = slot_fuer(frame);
            assert!(
                slot < VORHALTE_SLOTS,
                "slot_fuer({frame}) = {slot} liegt hinter dem letzten Slot ({VORHALTE_SLOTS})"
            );
        }
        let leer = StreamMomentaufnahme {
            epoche: 0,
            bloecke: std::array::from_fn(|_| None),
        };
        for &frame in &proben {
            assert!(
                leer.frame(frame).is_none(),
                "frame({frame}) auf leeren Slots"
            );
        }
    }

    #[test]
    fn der_zaehler_eines_decks_beginnt_leer() {
        use std::sync::atomic::Ordering::Relaxed;
        let z = StreamZaehler::default();
        assert_eq!(z.fehlframes.load(Relaxed), 0);
        assert_eq!(z.luecken.load(Relaxed), 0);
        assert_eq!(z.abbrueche.load(Relaxed), 0);
        assert_eq!(z.laengste_luecke.load(Relaxed), 0);
        assert_eq!(z.bereit_anzahl.load(Relaxed), 0);
        assert_eq!(z.bereit_frames.load(Relaxed), 0);
        assert!(!z.wartet.load(Relaxed));
    }

    /// Die künstliche Dekodierzeit hängt am Dateinamen, nicht am Pfad: Wer sie für
    /// `a/zeit-1.wav` setzt, setzt sie für jede Datei dieses Namens. Ein neuer Wert
    /// ersetzt den alten, null nimmt ihn weg. Die Probe benutzt außerdem die
    /// Hilfsfunktion selbst, damit sie auch im Einzelbau dieses Moduls nicht als
    /// ungenutzt gilt.
    #[test]
    fn die_kuenstliche_dekodierzeit_haengt_am_dateinamen() {
        let a = Path::new("ordner-a").join("zeitprobe-eindeutig-1.wav");
        let b = Path::new("ordner-b").join("zeitprobe-eindeutig-1.wav");
        let c = Path::new("ordner-a").join("zeitprobe-eindeutig-2.wav");
        assert_eq!(kuenstliche_verzoegerung_ms(&a), 0, "ohne Setzen keine Zeit");
        setze_decode_verzoegerung(&a, 120);
        assert_eq!(
            kuenstliche_verzoegerung_ms(&b),
            120,
            "derselbe Name in einem anderen Ordner trägt dieselbe Zeit"
        );
        assert_eq!(kuenstliche_verzoegerung_ms(&c), 0, "ein anderer Name nicht");
        setze_decode_verzoegerung(&b, 400);
        assert_eq!(
            kuenstliche_verzoegerung_ms(&a),
            400,
            "ein neuer Wert ersetzt den alten, er addiert sich nicht"
        );
        setze_decode_verzoegerung(&a, 0);
        assert_eq!(kuenstliche_verzoegerung_ms(&b), 0, "null nimmt sie weg");
    }

    /// Die Überlappung künstlicher Dekodierzeiten wird je Datei gezählt: zwei zugleich
    /// laufende melden 2, nacheinander laufende nie mehr als 1. Das ist das Messgerät
    /// der Probe „zwei kritische Blöcke gleichzeitig" (`deck_transport_proben`); wer es
    /// nicht prüft, beweist mit ihm nichts. Die Probe benutzt die Hilfsfunktionen auch,
    /// damit sie im Einzelbau dieses Moduls nicht als ungenutzt gelten.
    #[test]
    fn die_ueberlappung_kuenstlicher_dekodierzeiten_wird_je_datei_gezaehlt() {
        let a = Path::new("ueberlapp-eindeutig-a.wav");
        let b = Path::new("ueberlapp-eindeutig-b.wav");
        ueberlappung_nullen(a);
        ueberlappung_nullen(b);
        assert_eq!(
            hoechste_gleichzeitige_dekodierungen(a),
            0,
            "noch nichts lief"
        );
        {
            let _erste = UeberlappSpur::beginne(a);
            assert_eq!(hoechste_gleichzeitige_dekodierungen(a), 1);
            let _zweite = UeberlappSpur::beginne(a);
            assert_eq!(
                hoechste_gleichzeitige_dekodierungen(a),
                2,
                "zwei zugleich laufende überlappen"
            );
            let _fremde = UeberlappSpur::beginne(b);
            assert_eq!(
                hoechste_gleichzeitige_dekodierungen(b),
                1,
                "eine andere Datei zählt für sich"
            );
        }
        ueberlappung_nullen(a);
        drop(UeberlappSpur::beginne(a));
        drop(UeberlappSpur::beginne(a));
        assert_eq!(
            hoechste_gleichzeitige_dekodierungen(a),
            1,
            "nacheinander laufende überlappen nie"
        );
        ueberlappung_nullen(a);
        ueberlappung_nullen(b);
    }

    use super::super::dateifassung::setze_ohne_aenderungszeit;

    /// Eine feste Aenderungszeit, auf die jeder Versuch sie zuruecksetzt.
    fn fest() -> std::time::SystemTime {
        std::time::UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000)
    }

    fn zeit_setzen(pfad: &Path, zeit: std::time::SystemTime) {
        let datei = std::fs::OpenOptions::new().write(true).open(pfad).unwrap();
        datei.set_modified(zeit).unwrap();
    }

    /// Mehr als ein Zeittick (Windows rundet Dateizeiten auf Ticks von bis zu
    /// 15,6 ms): So sicher ist „zu anderer Zeit geaendert" messbar.
    fn ueber_einen_zeittick() {
        std::thread::sleep(std::time::Duration::from_millis(60));
    }

    /// Der Block 1 einer 8-Block-Quelle (mono, 16 Bit, 512 KiB): Seine Bytes
    /// `65 580 .. 131 116` liegen in der ersten Luecke zwischen den Probefenstern
    /// (Fenster: `0..65 536`, `229 398..294 934`, `458 796..524 332`). Negiert jedes
    /// Sample dieses Blocks; Laenge und Aenderungszeit bleiben.
    fn block_eins_in_der_luecke_negieren(pfad: &Path) {
        let von = 44 + 2 * PCM_BLOCK_FRAMES as usize;
        let bis = von + 2 * PCM_BLOCK_FRAMES as usize;
        let mut roh = std::fs::read(pfad).unwrap();
        for paar in roh[von..bis].as_chunks_mut::<2>().0 {
            *paar = i16::from_le_bytes(*paar).wrapping_neg().to_le_bytes();
        }
        std::fs::write(pfad, &roh).unwrap();
        zeit_setzen(pfad, fest());
    }

    /// Die Probe liefert in beiden Faellen dieselbe Aussage: PCM und Schluessel
    /// folgen dem Inhalt, auch wo ihn keine Stichprobe sieht.
    async fn aenderung_in_der_luecke_liefert_die_neue_fassung(ohne_changetime: bool) {
        let datei = wav(PCM_BLOCK_FRAMES * 8);
        if ohne_changetime {
            setze_ohne_aenderungszeit(&datei.0, true);
        }
        zeit_setzen(&datei.0, fest());
        let broker = Laufzeitbroker::speicherschonend();
        let alt = PcmQuelle::dateifassung_im_worker(&datei.0, &mut || false).unwrap();
        if !ohne_changetime && alt.fassung().aenderungszeit.is_none() {
            eprintln!("uebersprungen: der Temp-Ordner liegt nicht auf NTFS/ReFS");
            return;
        }
        let block = u64::from(PCM_BLOCK_FRAMES);
        let alter_block =
            block_anfordern_mit(&broker, alt.clone(), block, Jobklasse::Analyse, None)
                .await
                .unwrap();
        let alter_wert = alter_block.frame(block + 100).unwrap();

        ueber_einen_zeittick();
        block_eins_in_der_luecke_negieren(&datei.0);

        let neu = PcmQuelle::dateifassung_im_worker(&datei.0, &mut || false).unwrap();
        // Vorbedingung des Versuchs: Die Stichprobe sieht den Unterschied nicht.
        assert_eq!(alt.fassung().laenge, neu.fassung().laenge);
        assert_eq!(alt.fassung().geaendert_ns, neu.fassung().geaendert_ns);
        assert_eq!(alt.fassung().inhaltsprobe, neu.fassung().inhaltsprobe);
        assert_ne!(
            alt.schluessel(),
            neu.schluessel(),
            "gleich lange Bytes in der Luecke, Zeit zurueckgesetzt: der Schluessel muss wechseln \
             (ohne ChangeTime: {ohne_changetime})"
        );
        // Die Analyse traegt diesen Schluessel (Quellschluessel + Revision + Fenster),
        // die Welle ebenso: Mit einem anderen Schluessel koennen sie das alte Ergebnis
        // nicht treffen.
        let neuer_block = block_anfordern_mit(&broker, neu, block, Jobklasse::Analyse, None)
            .await
            .unwrap();
        assert_ne!(
            alter_wert,
            neuer_block.frame(block + 100).unwrap(),
            "der Cache hat die Samples der alten Datei ausgeliefert"
        );
        assert_eq!(
            broker.bilanz().worker_gestartet,
            2,
            "zwei Inhaltsfassungen, zwei Decodes"
        );
        setze_ohne_aenderungszeit(&datei.0, false);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn aenderung_ausserhalb_der_fenster_liefert_auf_ntfs_die_neue_fassung() {
        aenderung_in_der_luecke_liefert_die_neue_fassung(false).await;
    }

    /// Derselbe Versuch auf dem erzwungenen Rueckfall (kein ChangeTime): der
    /// Hash ueber alle Bytes findet die Aenderung beim naechsten Laden.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn aenderung_ausserhalb_der_fenster_findet_der_rueckfall_beim_naechsten_laden() {
        aenderung_in_der_luecke_liefert_die_neue_fassung(true).await;
    }

    /// Eine Aenderung beendet die Generation: Ohne Griff vergleicht jeder Blockjob
    /// nach seiner Arbeit die Datei streng mit der Fassung der Quelle — mit ChangeTime.
    /// Wird die Datei danach in einer Luecke geaendert (Laenge und Zeit gleich), kommt
    /// der naechste Block nicht an, statt unter dem alten Schluessel neue Bytes zu
    /// mischen.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ohne_griff_beendet_eine_aenderung_die_generation_statt_zu_mischen() {
        let datei = wav(PCM_BLOCK_FRAMES * 8);
        zeit_setzen(&datei.0, fest());
        let broker = Laufzeitbroker::speicherschonend();
        let quelle = PcmQuelle::dateifassung_im_worker(&datei.0, &mut || false).unwrap();
        if quelle.fassung().aenderungszeit.is_none() {
            eprintln!("uebersprungen: der Temp-Ordner liegt nicht auf NTFS/ReFS");
            return;
        }
        let block = u64::from(PCM_BLOCK_FRAMES);
        // Block 0 steht im Cache; Block 1 wird erst nach der Aenderung gelesen.
        block_anfordern_mit(&broker, quelle.clone(), 0, Jobklasse::Analyse, None)
            .await
            .unwrap();
        ueber_einen_zeittick();
        block_eins_in_der_luecke_negieren(&datei.0);
        let fehler = block_anfordern_mit(&broker, quelle, block, Jobklasse::Analyse, None)
            .await
            .expect_err("der Block aus der geaenderten Datei darf nicht ankommen");
        assert!(
            fehler.to_string().contains("geaendert"),
            "die Generation endet mit einem Fehler, nicht mit gemischten Bytes: {fehler}"
        );
        // Der Worker schickt sein Ergebnis an die Abonnenten, bevor er seinen Zaehler
        // erhoeht (broker.rs: `antwort.send` vor `worker_fehler.fetch_add`). Wie
        // `warte_bis` in den Broker-Tests: bis zu 2 s auf den Zaehler warten, dann genau
        // pruefen.
        let _ = tokio::time::timeout(std::time::Duration::from_secs(2), async {
            while broker.bilanz().worker_fehler == 0 {
                tokio::task::yield_now().await;
            }
        })
        .await;
        assert_eq!(
            broker.bilanz().worker_fehler,
            1,
            "genau der eine Job ist gescheitert"
        );
    }

    /// Ein offener Griff mit `READ|DELETE`, wie ihn ein Deck haelt: Das
    /// Ersetzen per rename gelingt, und der Halter liest danach weiter die alte
    /// Fassung — bitgleich zu dem, was der Pfad vor dem Ersetzen lieferte.
    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn der_deckgriff_liest_nach_dem_ersetzen_per_rename_die_alte_fassung_bitgleich() {
        let datei = wav(PCM_BLOCK_FRAMES * 8);
        zeit_setzen(&datei.0, fest());
        let quelle = PcmQuelle::dateifassung_im_worker(&datei.0, &mut || false).unwrap();
        let anker = Arc::new(Quellanker::oeffnen(quelle.pfad()).unwrap());
        let quelle = quelle.mit_anker(anker);
        assert!(quelle.anker().is_some());

        // Die Referenz: was der Pfad vor dem Ersetzen liefert.
        let bloecke = [0_u64, 1, 5];
        let referenz: Vec<PcmBlock> = bloecke
            .iter()
            .map(|nr| {
                dekodiere_block(&datei.0, nr * u64::from(PCM_BLOCK_FRAMES), &mut || false).unwrap()
            })
            .collect();

        // Ein anderes Programm ersetzt die Datei per rename: gleiche Laenge, gleiche
        // Aenderungszeit, andere Bytes (alle Samples negiert).
        let ersatz = datei.0.with_extension("neu");
        let mut roh = std::fs::read(&datei.0).unwrap();
        for paar in roh[44..].as_chunks_mut::<2>().0 {
            *paar = i16::from_le_bytes(*paar).wrapping_neg().to_le_bytes();
        }
        std::fs::write(&ersatz, &roh).unwrap();
        zeit_setzen(&ersatz, fest());
        std::fs::rename(&ersatz, &datei.0).expect("das Ersetzen per rename muss erlaubt bleiben");
        let pfad_jetzt = dekodiere_block(&datei.0, 0, &mut || false).unwrap();
        assert_ne!(
            pfad_jetzt.frame(100),
            referenz[0].frame(100),
            "Vorbedingung: Der Pfad traegt jetzt die neue Fassung"
        );

        // Ein frischer Broker (kein Cachetreffer): Die Blockjobs des Decks lesen ueber
        // den Griff — alte Bytes, und die Kontrolle ueber den Griff bleibt gleich.
        let broker = Laufzeitbroker::speicherschonend();
        for (nr, soll) in bloecke.iter().zip(&referenz) {
            let block = block_anfordern_mit(
                &broker,
                quelle.clone(),
                nr * u64::from(PCM_BLOCK_FRAMES),
                Jobklasse::HoerbaresVorladen,
                None,
            )
            .await
            .expect("der Griff liest die alte Datei weiter, ohne Fehler");
            let a: Vec<u32> = (0..soll.frames())
                .map(|i| {
                    soll.frame(soll.von_frame() + u64::from(i))
                        .unwrap()
                        .0
                        .to_bits()
                })
                .collect();
            let b: Vec<u32> = (0..block.frames())
                .map(|i| {
                    block
                        .frame(block.von_frame() + u64::from(i))
                        .unwrap()
                        .0
                        .to_bits()
                })
                .collect();
            assert_eq!(a, b, "Block {nr}: nicht bitgleich zur alten Fassung");
        }
    }

    /// Eine reine Metadatenaenderung haelt das Deck nicht an. Ein zweiter Hardlink und ein
    /// umgeschaltetes Attribut aendern die NTFS-ChangeTime der gehaltenen Datei, nicht ihre Bytes und
    /// nicht ihre Aenderungszeit.
    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn eine_metadatenaenderung_unter_dem_griff_haelt_das_deck_nicht_an() {
        let datei = wav(PCM_BLOCK_FRAMES * 8);
        zeit_setzen(&datei.0, fest());
        let quelle = PcmQuelle::dateifassung_im_worker(&datei.0, &mut || false).unwrap();
        if quelle.fassung().aenderungszeit.is_none() {
            eprintln!("uebersprungen: der Temp-Ordner liegt nicht auf NTFS/ReFS");
            return;
        }
        let anker = Arc::new(Quellanker::oeffnen(quelle.pfad()).unwrap());
        let deck = quelle.clone().mit_anker(anker);
        let block = u64::from(PCM_BLOCK_FRAMES);
        let referenz: Vec<PcmBlock> = [1_u64, 3]
            .iter()
            .map(|nr| dekodiere_block(&datei.0, nr * block, &mut || false).unwrap())
            .collect();
        let broker = Laufzeitbroker::speicherschonend();
        block_anfordern_mit(&broker, deck.clone(), 0, Jobklasse::HoerbaresVorladen, None)
            .await
            .expect("Block 0 vor dem Eingriff");
        let bits = |b: &PcmBlock| -> Vec<u32> {
            (0..b.frames())
                .map(|i| b.frame(b.von_frame() + u64::from(i)).unwrap().0.to_bits())
                .collect()
        };

        ueber_einen_zeittick();
        let link = datei.0.with_extension("zweitlink.wav");
        std::fs::hard_link(&datei.0, &link).expect("Hardlink anlegen");
        let unter_griff = deck.anker().unwrap().fassung().unwrap();
        assert_ne!(
            unter_griff.aenderungszeit,
            quelle.fassung().aenderungszeit,
            "Vorbedingung: der Hardlink aendert die ChangeTime"
        );
        assert_eq!(
            unter_griff.geaendert_ns,
            quelle.fassung().geaendert_ns,
            "Vorbedingung: die Aenderungszeit bleibt"
        );
        assert!(
            unter_griff != *quelle.fassung()
                && unter_griff.dieselben_bytes_unter_griff(quelle.fassung()),
            "der strenge Vergleich weist ab, der unter dem Griff nicht"
        );
        let b1 = block_anfordern_mit(
            &broker,
            deck.clone(),
            block,
            Jobklasse::HoerbaresVorladen,
            None,
        )
        .await
        .expect("nach dem Hardlink kommt der naechste Block");
        assert_eq!(bits(&b1), bits(&referenz[0]), "Block 1 bitgleich");
        // Kontrolle: Ueber den Pfad beendet dieselbe ChangeTime die Generation weiter.
        let fehler =
            block_anfordern_mit(&broker, quelle.clone(), 2 * block, Jobklasse::Analyse, None)
                .await
                .expect_err("ueber den Pfad bleibt der Vergleich streng");
        assert!(fehler.to_string().contains("geaendert"), "{fehler}");

        // Eingriff 2: ein Attribut umschalten (schreibgeschuetzt an und wieder aus).
        ueber_einen_zeittick();
        let vorher = std::fs::metadata(&datei.0).unwrap().permissions();
        let mut rechte = vorher.clone();
        rechte.set_readonly(true);
        std::fs::set_permissions(&datei.0, rechte).expect("Attribut setzen");
        std::fs::set_permissions(&datei.0, vorher).expect("Attribut zuruecksetzen");
        let b3 = block_anfordern_mit(
            &broker,
            deck.clone(),
            3 * block,
            Jobklasse::HoerbaresVorladen,
            None,
        )
        .await
        .expect("nach dem Attribut kommt der naechste Block");
        assert_eq!(bits(&b3), bits(&referenz[1]), "Block 3 bitgleich");
        drop(deck);
        let _ = std::fs::remove_file(&link);
    }

    /// Die Quellenprobe ueber die Lease: Wird die Datei zwischen dem Halten
    /// und der Probe per rename ersetzt (andere Laenge), sieht die Probe ueber den
    /// Griff die alte Datei — Info und Fassung gehoeren zu denselben Bytes. Die
    /// Probe ueber den Pfad dagegen scheitert mit „geaendert“.
    #[cfg(windows)]
    #[test]
    fn die_probe_ueber_die_lease_sieht_die_alte_datei_und_die_ueber_den_pfad_den_wechsel() {
        let datei = wav(PCM_BLOCK_FRAMES * 8);
        let haltung = Quellenhaltung::nehmen(&datei.0, &mut || false).unwrap();
        if haltung.fassung().aenderungszeit.is_none() {
            eprintln!("uebersprungen: der Temp-Ordner liegt nicht auf NTFS/ReFS");
            return;
        }

        // Ein anderes Programm ersetzt die Datei durch eine kuerzere.
        let ersatz = wav(PCM_BLOCK_FRAMES * 4);
        std::fs::rename(&ersatz.0, &datei.0).expect("das Ersetzen per rename muss erlaubt bleiben");

        let ueber_die_lease = PcmQuelle::aus_haltung(&haltung, &mut || false)
            .expect("ueber den Griff ist alles beim Alten");
        assert_eq!(
            ueber_die_lease.info().frames,
            Some(u64::from(PCM_BLOCK_FRAMES) * 8),
            "die Lease zeigt die alte, achtblockige Datei"
        );
        assert!(
            ueber_die_lease.anker().is_none(),
            "die Quelle fuer den Zwischenspeicher traegt nie eine Lease"
        );
        let ueber_den_pfad =
            PcmQuelle::aus_bestimmter_fassung(haltung.fassung().clone(), &mut || false)
                .expect_err("ueber den Pfad wechselt die Datei unter der Probe weg");
        assert_eq!(ueber_den_pfad, Streamfehler::QuelleGeaendert);
    }

    /// Ein fremder Schreibgriff ist vor dem Laden offen: Es entsteht keine Haltung
    /// und damit keine Quelle fuer ein Deck. Es gibt keinen Rueckfall ohne Sperre.
    #[cfg(windows)]
    #[test]
    fn mit_fremdem_schreibgriff_entsteht_keine_quelle_fuer_ein_deck() {
        let datei = wav(PCM_BLOCK_FRAMES * 2);
        let fremd = std::fs::OpenOptions::new()
            .write(true)
            .open(&datei.0)
            .unwrap();

        let fehler = Quellenhaltung::nehmen(&datei.0, &mut || false)
            .expect_err("unter einem offenen Schreiber wird nichts gehalten");
        assert_eq!(fehler, Fassungsfehler::Belegt);
        assert_eq!(
            Streamfehler::fassung(fehler),
            Streamfehler::Fassung(
                "Die Datei wird gerade von einem anderen Programm geschrieben. \
                 Laden, wenn es fertig ist."
                    .to_string()
            ),
            "der Satz fuer den Menschen steht im Fehler"
        );

        // Schliesst der Schreiber, ist alles wie sonst.
        drop(fremd);
        let haltung = Quellenhaltung::nehmen(&datei.0, &mut || false).unwrap();
        let quelle = PcmQuelle::aus_haltung(&haltung, &mut || false)
            .unwrap()
            .mit_anker(Arc::clone(haltung.anker()));
        assert!(quelle.anker().is_some());
        assert_eq!(quelle.nachweis().hinweis, None, "kein erfundener Hinweis");
    }

    /// Unter der Lease schreibt niemand in place: Ein anderes Programm, das die Datei
    /// nach dem Laden zum Schreiben oeffnen will, bekommt einen Sharing-Fehler, statt
    /// Bytes unter einer gelesenen Fassung zu aendern. Der Deckgriff liest danach
    /// weiter dieselben Bytes.
    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn unter_der_lease_kann_niemand_in_der_datei_schreiben() {
        let datei = wav(PCM_BLOCK_FRAMES * 8);
        let haltung = Quellenhaltung::nehmen(&datei.0, &mut || false).unwrap();
        let quelle = PcmQuelle::aus_haltung(&haltung, &mut || false)
            .unwrap()
            .mit_anker(Arc::clone(haltung.anker()));
        drop(haltung);
        assert!(quelle.anker().is_some());

        let versuch = std::fs::OpenOptions::new().write(true).open(quelle.pfad());
        assert_eq!(
            versuch
                .expect_err("das Schreiben waehrend der Lease muss scheitern")
                .raw_os_error(),
            Some(32),
            "ERROR_SHARING_VIOLATION"
        );

        let broker = Laufzeitbroker::speicherschonend();
        block_anfordern_mit(
            &broker,
            quelle.clone(),
            u64::from(PCM_BLOCK_FRAMES),
            Jobklasse::HoerbaresVorladen,
            None,
        )
        .await
        .expect("der Block ueber die Lease kommt an");

        // Ohne die Lease ist die Datei wieder frei.
        let frei = quelle.ohne_anker();
        drop(quelle);
        assert!(
            std::fs::OpenOptions::new()
                .write(true)
                .open(frei.pfad())
                .is_ok(),
            "ohne Lease ist die Datei wieder beschreibbar"
        );
    }

    /// Die Planung: Fuer jede Schleifenlaenge von 1 bis 14 Bloecken — darunter 6, 7, 12
    /// und 13 —, beide Richtungen und jede Kopfposition der Schleife in Viertelbloecken
    /// steht jeder gewuenschte Block im Fenster, und zwar genau einmal. Eine reine
    /// Modulorechnung liesse bei 7 und 13 Bloecken den Anfang der Schleife ihr Ende
    /// verdraengen (Block 6 und Block 0 haben denselben Rest).
    #[test]
    fn jeder_gewuenschte_block_hat_einen_eigenen_slot_auch_in_schleifen_ueber_7_12_13_bloecke() {
        let block = u64::from(PCM_BLOCK_FRAMES);
        let frames = 40 * block;
        let mut kollisionen_ohne_zuweisung = 0_u32;
        for laenge in 1..=14_u64 {
            let von = 3 * block;
            let bis = von + laenge * block;
            for richtung in [Richtung::Vorwaerts, Richtung::Rueckwaerts] {
                let mut steuerung = StreamSteuerung::neu(0, info(Some(frames))).unwrap();
                steuerung
                    .setze_schleife(Some(Framebereich::neu(von, bis).unwrap()))
                    .unwrap();
                steuerung.setze_richtung(richtung);
                for schritt in 0..laenge * 4 {
                    let kopf = von + schritt * block / 4;
                    let plan = steuerung.cursor_fortschreiben(kopf);
                    let soll = gewuenschte_bloecke(
                        steuerung.cursor(),
                        Some(frames),
                        steuerung.schleife,
                        steuerung.richtung,
                    );
                    for gewollt in &soll {
                        assert!(
                            plan.erwartet.contains(&Some(*gewollt)),
                            "Schleife ueber {laenge} Bloecke, Kopf {kopf}, {richtung:?}: \
                             Block {} fehlt im Fenster {:?}",
                            gewollt / block,
                            plan.erwartet.map(|s| s.map(|v| v / block))
                        );
                    }
                    assert_eq!(
                        plan.erwartet.iter().flatten().count(),
                        soll.len(),
                        "jeder Block genau einmal: {:?}",
                        plan.erwartet.map(|s| s.map(|v| v / block))
                    );
                    // Zaehlt die Faelle, in denen die reine Modulorechnung zwei Bloecke auf einen Slot
                    // legte: Die Probe saehe den Fehler also (Kontrolle des Melders).
                    let mut reste = [false; VORHALTE_SLOTS];
                    for gewollt in &soll {
                        let slot = slot_fuer(*gewollt);
                        if reste[slot] {
                            kollisionen_ohne_zuweisung += 1;
                        }
                        reste[slot] = true;
                    }
                }
            }
        }
        assert!(
            kollisionen_ohne_zuweisung > 0,
            "die Probe findet keinen einzigen Fall, in dem die Modulorechnung allein versagte"
        );
    }

    /// Der Lesepfad: Mit dem Kopf im letzten Block einer Schleife ueber sieben
    /// Bloecke (6 und der wickelnde Anfang 0 teilen den Rest) hat die Momentaufnahme
    /// in jedem gewuenschten Block ein Sample — der Block am Kopf eingeschlossen.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn eine_schleife_ueber_sieben_bloecke_hat_in_jedem_gewuenschten_block_ein_sample() {
        let datei = wav(PCM_BLOCK_FRAMES * 8);
        let quelle = PcmQuelle::dateifassung_im_worker(&datei.0, &mut || false).unwrap();
        let broker = Laufzeitbroker::speicherschonend();
        let block = u64::from(PCM_BLOCK_FRAMES);
        let mut vorhalt = StreamVorhalt::neu(0, quelle.info()).unwrap();
        vorhalt
            .steuerung_mut()
            .setze_schleife(Some(Framebereich::neu(0, 7 * block).unwrap()))
            .unwrap();
        vorhalt
            .steuerung_mut()
            .cursor_fortschreiben(6 * block + 100);
        let plan = vorhalt.fehlende_neu_anfordern();
        for wunsch in plan.wuensche {
            let geholt = block_anfordern_mit(
                &broker,
                quelle.clone(),
                wunsch.von_frame,
                Jobklasse::HoerbaresVorladen,
                None,
            )
            .await
            .unwrap();
            assert!(vorhalt.block_uebernehmen(wunsch, geholt));
        }
        assert!(vorhalt.kritisch_bereit(), "der Block am Kopf ist da");

        let aufnahme = vorhalt.momentaufnahme();
        for index in [6_u64, 7, 0, 1, 2, 5] {
            assert!(
                aufnahme.frame(index * block + 17).is_some(),
                "Block {index} fehlt im Fenster: {:?}",
                aufnahme.belegung().map(|s| s.map(|v| v / block))
            );
        }
    }

    /// Abstände hinter einem Blockanfang und vor einem Blockende, an denen das Fenster des
    /// Lesekopfs (239 zurück, 240 voraus) und der Vorlauf der Bereitschaft (2 050) eine
    /// Blockgrenze berühren — und die Nachbarn darum herum, damit die Probe auch sieht, wo es
    /// nicht mehr zutrifft.
    fn kantenabstaende() -> Vec<u64> {
        let block = u64::from(PCM_BLOCK_FRAMES);
        let mut v = vec![0, 1, 2, 100, 238, 239, 240, 241, 5_000];
        for hinten in [1, 2, 100, 239, 240, 241, 2_049, 2_050, 2_051, 2_052, 5_000] {
            v.push(block - hinten);
        }
        v.sort_unstable();
        v.dedup();
        v
    }

    /// Alle Schleifen der Planproben: Anfang und Ende an und neben den Kanten des Fensters, in der
    /// Länge von der Mindestschleife bis über zwölf Blöcke — und keine Schleife als linearer Fall.
    fn probenschleifen(frames: u64) -> Vec<Option<Framebereich>> {
        let block = u64::from(PCM_BLOCK_FRAMES);
        let mut aus = vec![None];
        let anfaenge: Vec<u64> = [0u64, 1, 3]
            .into_iter()
            .flat_map(|k| {
                [0, 1, 10, 238, 239, 240, 5_000, block - 1]
                    .into_iter()
                    .map(move |o| k * block + o)
            })
            .collect();
        let enden: Vec<u64> = [2u64, 4, 7, 14]
            .into_iter()
            .flat_map(|j| {
                [0, 1, 2, block - 241, block - 240, block - 239, block - 1]
                    .into_iter()
                    .map(move |o| j * block + o)
            })
            .collect();
        for &von in &anfaenge {
            for &bis in &enden {
                if bis > von + 511 && bis <= frames {
                    aus.push(Some(Framebereich::neu(von, bis).unwrap()));
                }
            }
            // Kurze Schleifen: die Mindestlänge und ein paar Vielfache, auch innerhalb eines Blocks.
            for laenge in [512u64, 1_000, 5_000] {
                aus.push(Some(Framebereich::neu(von, von + laenge).unwrap()));
            }
        }
        aus
    }

    /// Die Köpfe, an denen eine Schleife geprobt wird: in der Schleife, an und neben den Kanten
    /// des Fensters — am Schleifenanfang und -ende und an jeder Blockgrenze dazwischen.
    fn probenkoepfe(schleife: Option<Framebereich>, frames: u64) -> Vec<u64> {
        let block = u64::from(PCM_BLOCK_FRAMES);
        let mut koepfe: Vec<u64> = Vec::new();
        match schleife {
            None => {
                for k in [0u64, 1, 10, 39] {
                    for o in kantenabstaende() {
                        koepfe.push(k * block + o);
                    }
                }
            }
            Some(s) => {
                for o in [0u64, 1, 100, 238, 239, 240, 241, 5_000] {
                    koepfe.push(s.von + o);
                }
                for o in [
                    1u64, 2, 100, 239, 240, 241, 2_049, 2_050, 2_051, 2_052, 5_000,
                ] {
                    koepfe.push(s.bis.saturating_sub(o));
                }
                let mut grenze = (s.von / block + 1) * block;
                while grenze < s.bis {
                    for o in [0u64, 1, 239, 240] {
                        koepfe.push(grenze + o);
                    }
                    for o in [1u64, 2, 240, 2_050] {
                        koepfe.push(grenze.saturating_sub(o));
                    }
                    grenze += block;
                }
            }
        }
        koepfe.retain(|&k| k < frames && schleife.is_none_or(|s| k >= s.von && k < s.bis));
        koepfe.sort_unstable();
        koepfe.dedup();
        koepfe
    }

    /// Meldet höchstens so viele Verstöße einzeln — der Rest steht als Zahl da.
    fn bericht(verstoesse: &[String]) -> String {
        let zeigen = verstoesse.iter().take(12).cloned().collect::<Vec<_>>();
        format!(
            "{} Verstöße, die ersten:\n{}",
            verstoesse.len(),
            zeigen.join("\n")
        )
    }

    /// Die Blöcke, die eine Strecke von Frames `von ..= bis` berührt. Hinter dem Dateiende ist
    /// Randstille und kein Block; die Strecke wird dort abgeschnitten.
    fn bloecke_der_strecke(von: u64, bis: u64, frames: u64) -> Vec<u64> {
        let block = u64::from(PCM_BLOCK_FRAMES);
        if von >= frames {
            return Vec::new();
        }
        let bis = bis.min(frames - 1);
        (von / block..=bis / block).map(|b| b * block).collect()
    }

    /// Dieselben Blöcke als Zahlen in Blöcken (für die Meldung).
    fn in_bloecken(liste: &[u64]) -> Vec<u64> {
        liste
            .iter()
            .map(|b| b / u64::from(PCM_BLOCK_FRAMES))
            .collect()
    }

    /// Die kritischen Blöcke decken jede Strecke, die das Deck zur Bereitschaft liest.
    ///
    /// Das Deck prüft für „bereit“ nur Stellen (`Deck::lesbar_bereit`): `pos − hd + 1` und `pos +
    /// hd` seines Fensters und einen Punkt `BEREIT_VORLAUF_FRAMES` weiter (in einer Schleife
    /// gewickelt). Die Planung darf mehr verlangen, nie weniger — und was das Deck im ersten
    /// Zug danach liest, ist das ganze Fenster: am Kopf 239 zurück und 240 voraus, am Schleifenende
    /// auch hinter `bis`, am Wrap-Ziel auch vor `von`.
    #[test]
    fn die_kritischen_bloecke_decken_jede_strecke_die_das_deck_zur_bereitschaft_liest() {
        let block = u64::from(PCM_BLOCK_FRAMES);
        let frames = 40 * block;
        let mut verstoesse: Vec<String> = Vec::new();
        let mut gezaehlt = 0usize;
        for schleife in probenschleifen(frames) {
            for cursor in probenkoepfe(schleife, frames) {
                gezaehlt += 1;
                let kritisch = kritische_bloecke(cursor, Some(frames), schleife);
                let vor = cursor + BEREIT_VORLAUF_FRAMES;
                let mut strecken: Vec<(u64, u64)> = vec![(
                    cursor.saturating_sub(LESE_HINTEN_FRAMES),
                    cursor + LESE_VORN_FRAMES,
                )];
                match schleife {
                    Some(s) if cursor < s.bis && vor >= s.bis => {
                        // Der Vorlauf wickelt: Das Deck prüft `bis − 1` und das Wrap-Ziel; der Kopf
                        // liest bis `bis − 1 + 240` hinter dem Ende und, nach dem Wrap, ab
                        // `von − 239` vor dem Anfang.
                        let ziel = s.von + (vor - s.bis) % (s.bis - s.von);
                        strecken.push((cursor, s.bis - 1 + LESE_VORN_FRAMES));
                        strecken.push((
                            s.von.saturating_sub(LESE_HINTEN_FRAMES),
                            ziel + LESE_VORN_FRAMES,
                        ));
                    }
                    _ => strecken.push((vor, vor)),
                }
                for (von, bis) in strecken {
                    if let Some(fehlt) = bloecke_der_strecke(von, bis, frames)
                        .into_iter()
                        .find(|b| !kritisch.contains(b))
                    {
                        verstoesse.push(format!(
                            "Schleife {schleife:?}, Kopf {cursor}: die Strecke {von}..={bis} \
                             braucht Block {}, kritisch sind {:?}",
                            fehlt / block,
                            in_bloecken(&kritisch)
                        ));
                        break;
                    }
                }
            }
        }
        assert!(verstoesse.is_empty(), "{}", bericht(&verstoesse));
        assert!(
            gezaehlt > 2_000,
            "die Probe muss viele Fälle sehen, hat aber nur {gezaehlt}"
        );
    }

    /// Die Wunschliste hält den Kopf, trägt das Fenster und gibt jedem Block genau einen Slot.
    ///
    /// Für jede Schleife und jeden Kopf der Probe, in beiden Richtungen: Der Block am Kopf steht
    /// vorn; es sind nie mehr Blöcke als Slots und keiner doppelt; jeder Block, den das Fenster
    /// berührt (239 zurück, 240 voraus, am Schleifenende auch dahinter), ist gewünscht — sonst
    /// bekäme der Kopf nach dem Wrap oder an der Blockgrenze `None` vom Lesekopf und stünde still;
    /// in Spielrichtung ist jeder kritische Block gewünscht (sonst wartete `kritisch_bereit` auf
    /// einen Block, den niemand anfordert); und die Slotzuweisung bringt jeden gewünschten Block
    /// genau einmal unter — auch dann, wenn ein Plan auf den vorigen folgt (die Köpfe laufen der
    /// Reihe nach, jeder Plan bekommt die Slots des vorigen).
    #[test]
    fn die_wunschliste_haelt_den_kopf_traegt_das_lesefenster_und_gibt_jedem_block_einen_slot() {
        let block = u64::from(PCM_BLOCK_FRAMES);
        let frames = 40 * block;
        let mut verstoesse: Vec<String> = Vec::new();
        let mut gezaehlt = 0usize;
        let mut ergaenzt = 0usize;
        for schleife in probenschleifen(frames) {
            for richtung in [Richtung::Vorwaerts, Richtung::Rueckwaerts] {
                let mut bisher = [None; VORHALTE_SLOTS];
                for cursor in probenkoepfe(schleife, frames) {
                    gezaehlt += 1;
                    let soll = gewuenschte_bloecke(cursor, Some(frames), schleife, richtung);
                    let kopf = schleife.map_or(cursor / block, |s| {
                        (cursor / block).clamp(s.von / block, (s.bis - 1) / block)
                    }) * block;
                    let mut melde = |text: String| {
                        verstoesse.push(format!(
                            "Schleife {schleife:?}, Kopf {cursor}, {richtung:?}: {text}"
                        ));
                    };
                    if soll.first() != Some(&kopf) {
                        melde(format!(
                            "der Kopfblock steht nicht vorn: {:?}",
                            in_bloecken(&soll)
                        ));
                    }
                    if soll.len() > VORHALTE_SLOTS {
                        melde(format!("{} Blöcke für {VORHALTE_SLOTS} Slots", soll.len()));
                    }
                    let mut einzeln = soll.clone();
                    einzeln.sort_unstable();
                    einzeln.dedup();
                    if einzeln.len() != soll.len() {
                        melde(format!("ein Block doppelt: {:?}", in_bloecken(&soll)));
                    }
                    let fenster = bloecke_der_strecke(
                        cursor.saturating_sub(LESE_HINTEN_FRAMES),
                        cursor + LESE_VORN_FRAMES,
                        frames,
                    );
                    if let Some(fehlt) = fenster.iter().find(|b| !soll.contains(b)) {
                        melde(format!(
                            "Block {} des Lesefensters ist nicht gewünscht: {:?}",
                            fehlt / block,
                            in_bloecken(&soll)
                        ));
                    }
                    if richtung == Richtung::Vorwaerts {
                        let kritisch = kritische_bloecke(cursor, Some(frames), schleife);
                        if let Some(fehlt) = kritisch.iter().find(|k| !soll.contains(k)) {
                            melde(format!(
                                "der kritische Block {} ist nicht gewünscht: {:?}",
                                fehlt / block,
                                in_bloecken(&soll)
                            ));
                        }
                    }
                    let erwartet = slots_zuweisen(&bisher, &soll);
                    if erwartet.iter().flatten().count() != soll.len()
                        || soll.iter().any(|b| !erwartet.contains(&Some(*b)))
                    {
                        melde(format!(
                            "die Slots {:?} tragen nicht genau die Blöcke {:?}",
                            erwartet.map(|s| s.map(|v| v / block)),
                            in_bloecken(&soll)
                        ));
                    }
                    bisher = erwartet;
                    ergaenzt += usize::from(
                        alt_gewuenschte_bloecke(cursor, Some(frames), schleife, richtung) != soll,
                    );
                }
            }
        }
        assert!(verstoesse.is_empty(), "{}", bericht(&verstoesse));
        assert!(gezaehlt > 4_000, "nur {gezaehlt} Fälle gesehen");
        assert!(
            ergaenzt > 0,
            "die Probe findet keinen Fall, in dem die Planung etwas ergänzen musste"
        );
    }

    fn alt_gewuenschte_bloecke(
        cursor: u64,
        frames_gesamt: Option<u64>,
        schleife: Option<Framebereich>,
        richtung: Richtung,
    ) -> Vec<u64> {
        let block = u64::from(PCM_BLOCK_FRAMES);
        let (erster, letzter) = if let Some(s) = schleife {
            (s.von / block, s.bis.saturating_sub(1) / block)
        } else {
            (
                0,
                frames_gesamt
                    .map(|frames| frames.saturating_sub(1) / block)
                    .unwrap_or(u64::MAX / block),
            )
        };
        let aktuell = (cursor / block).clamp(erster, letzter);
        let mut indexe = Vec::with_capacity(VORHALTE_SLOTS);
        indexe.push(aktuell);
        for abstand in 1..=VORAUS_BLOECKE as u64 {
            let kandidat = schritt_index(
                aktuell,
                abstand,
                richtung,
                erster,
                letzter,
                schleife.is_some(),
            );
            if let Some(index) = kandidat
                && !indexe.contains(&index)
            {
                indexe.push(index);
            }
        }
        let rueckrichtung = match richtung {
            Richtung::Vorwaerts => Richtung::Rueckwaerts,
            Richtung::Rueckwaerts => Richtung::Vorwaerts,
        };
        for abstand in 1..=HINTER_BLOECKE as u64 {
            let kandidat = schritt_index(
                aktuell,
                abstand,
                rueckrichtung,
                erster,
                letzter,
                schleife.is_some(),
            );
            if let Some(index) = kandidat
                && !indexe.contains(&index)
            {
                indexe.push(index);
            }
        }
        indexe.into_iter().map(|index| index * block).collect()
    }

    /// „Nichts Neues“ ist hier unabhängig von der geprüften Funktion festgelegt: Das Fenster am
    /// Kopf und die kritischen Blöcke liegen schon in der alten Liste, und die Schleife hat an
    /// keinem Ende einen Rand (`von − 239` und `bis − 1 + 240` bleiben in ihrem Block).
    #[test]
    fn wo_das_fenster_nichts_neues_verlangt_bleibt_die_wunschliste_wie_vorher() {
        let block = u64::from(PCM_BLOCK_FRAMES);
        let frames = 40 * block;
        let mut gleich = 0usize;
        let mut verstoesse: Vec<String> = Vec::new();
        for schleife in probenschleifen(frames) {
            let hat_rand = schleife.is_some_and(|s| {
                let hinten = s.von >= LESE_HINTEN_FRAMES
                    && (s.von - LESE_HINTEN_FRAMES) / block != s.von / block;
                let vorn =
                    (s.bis - 1 + LESE_VORN_FRAMES).min(frames - 1) / block != (s.bis - 1) / block;
                hinten || vorn
            });
            if hat_rand {
                continue;
            }
            for richtung in [Richtung::Vorwaerts, Richtung::Rueckwaerts] {
                for cursor in probenkoepfe(schleife, frames) {
                    let alt = alt_gewuenschte_bloecke(cursor, Some(frames), schleife, richtung);
                    let neu = gewuenschte_bloecke(cursor, Some(frames), schleife, richtung);
                    let fenster = bloecke_der_strecke(
                        cursor.saturating_sub(LESE_HINTEN_FRAMES),
                        cursor + LESE_VORN_FRAMES,
                        frames,
                    );
                    let fenster_gedeckt = fenster.iter().all(|b| alt.contains(b));
                    let kritisch_gedeckt = richtung == Richtung::Rueckwaerts
                        || kritische_bloecke(cursor, Some(frames), schleife)
                            .iter()
                            .all(|k| alt.contains(k));
                    if fenster_gedeckt && kritisch_gedeckt {
                        gleich += 1;
                        if alt != neu {
                            verstoesse.push(format!(
                                "Schleife {schleife:?}, Kopf {cursor}, {richtung:?}: \
                                 vorher {:?}, jetzt {:?}",
                                in_bloecken(&alt),
                                in_bloecken(&neu)
                            ));
                        }
                    }
                }
            }
        }
        assert!(verstoesse.is_empty(), "{}", bericht(&verstoesse));
        assert!(
            gleich > 1_000,
            "nur {gleich} Fälle ohne Ergänzungsbedarf gesehen"
        );
    }
}
