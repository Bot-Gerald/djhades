//! Begrenzter Symphonia-Pfad fuer Detailwelle und Samplezoom.
//!
//! Anders als `decode::lade` sammelt dieser Pfad nie das gesamte PCM einer
//! Quelle. Er sucht auf das benoetigte, gapless getrimmte Zeitfenster und
//! behaelt hoechstens [`PCM_FENSTER_FRAMES_MAX`] Stereo-Frames. Lange
//! Pyramidenanfragen werden in absolut gerasterte Teilfenster zerlegt. Damit
//! bleibt auch eine Stundenquelle innerhalb eines festen Arbeitsspeichers.

use std::fmt;
use std::fs::File;
use std::mem::size_of;
use std::path::Path;

use symphonia::core::codecs::CodecParameters;
use symphonia::core::codecs::audio::{AudioDecoder, AudioDecoderOptions};
use symphonia::core::errors::Error as SymphoniaError;
use symphonia::core::formats::probe::Hint;
use symphonia::core::formats::{FormatOptions, FormatReader, SeekMode, SeekTo, TrackType};
use symphonia::core::io::{MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;
use symphonia::core::units::{Time, TimeBase, Timestamp};

use crate::analyze::{Pyramide, Samples};
use crate::decode::TrackPuffer;

use super::ZeitgerechterStereoPuffer;

const MIB: u64 = 1024 * 1024;

// Bytevertrag der bestehenden HTTP-Antworten. Die Analyze-Untermoduln sind
// absichtlich privat; dieser Streamingpfad schreibt deshalb den stabilen
// Drahtvertrag selbst und prueft ihn gegen echte `Pyramide`-/`Samples`- Antworten.
const HWS_KOPF_BYTES: usize = 32;
const HWS_BYTES_PRO_FRAME: usize = 4;
const HWS_ANZAHL_MAX: u32 = 65_536;

/// Hoechstens ausgelieferte Frames einer HWS1-Antwort. Der Server verwendet
/// dieselbe Zahl schon fuer den Ressourcenschluessel, damit zwei oberhalb
/// der Grenze liegende Anfragen denselben tatsaechlichen Auftrag teilen.
pub const SAMPLE_FRAMES_MAX: u32 = HWS_ANZAHL_MAX;

const HWP_MAGIC: [u8; 4] = *b"HWP1";
const HWP_VERSION: u16 = 1;
const HWP_KOPF_BYTES: usize = 32;
const HWP_BYTES_PRO_SPALTE: usize = 6;
const HWP_FLAG_FARBE: u16 = 1 << 0;
const HWP_FLAG_ONSETS: u16 = 1 << 1;
const HWP_BASIS_FRAMES: u32 = 64;
const HWP_STUFEN: [u32; 3] = [HWP_BASIS_FRAMES, 512, 4096];

const HWF_MAGIC: [u8; 4] = *b"HWF1";
const HWF_VERSION: u16 = 1;
const HWF_KOPF_BYTES: usize = 32;
const HWF_BYTES_PRO_BUCKET: usize = 4;
const HWF_FLAG_BAENDER: u16 = 1 << 0;

const fn hwp_bytes_pro_spalte(mit_farbe: bool, mit_onsets: bool) -> usize {
    HWP_BYTES_PRO_SPALTE + if mit_farbe { 3 } else { 0 } + if mit_onsets { 1 } else { 0 }
}

/// Einschliesslich Kontext darf kein Wellen-Decodefenster mehr Frames besitzen.
/// Stereo-f32 belegt dabei hoechstens 8 MiB. Das Analysefenster beim Laden hat eine
/// eigene, groessere Grenze.
pub const PCM_FENSTER_FRAMES_MAX: u64 = 1_048_576;

/// Hoechstlaenge des Analysefensters beim Deck-Laden. 4.320.000 Frames sind 90 s
/// bei 48 kHz und belegen als Stereo-f32 32,96 MiB - innerhalb des Analysebudgets
/// von 96 MiB (`ANALYSE_ARBEIT_MAX_BYTES` in `server/deck_stream.rs`). Eine
/// Framezahl und keine Sekundenzahl, damit die Speicherspitze von der Abtastrate
/// unabhaengig bleibt.
pub const ANALYSE_FENSTER_FRAMES_MAX: u64 = 4_320_000;

/// Nutzbereich je Pyramidenteilstueck. Der Rest des Fensters steht fuer den
/// Vor-/Nachlauf der nullphasigen Farb- und Onsetanalyse zur Verfuegung.
const PYRAMIDEN_KERN_FRAMES_MAX: u64 = 524_288;

/// Symphonia darf kein einzelnes dekodiertes Paket beliebig aufblasen.
const PAKET_SAMPLES_MAX: usize = 4 * 1024 * 1024;

/// Die rechnerische Nutzdatenspitze liegt unter 32 MiB; die zweite Haelfte deckt
/// Codec- und Containerpuffer ab.
pub const WELLEN_ARBEIT_MAX_BYTES: u64 = 64 * MIB;

/// Ein Wellenresultat darf den zentralen Cache nicht durch eine einzelne
/// extreme HTTP-Zeitspanne fuellen.
pub const WELLEN_ERGEBNIS_MAX_BYTES: u64 = 16 * MIB;

/// Der Samplezoom liefert maximal 65.536 Stereo-Frames und verwendet
/// denselben begrenzten Decoder. 32 MiB decken Ausgabe, Paket und Codec ab.
pub const SAMPLE_ARBEIT_MAX_BYTES: u64 = 32 * MIB;
pub const SAMPLE_ERGEBNIS_MAX_BYTES: u64 =
    HWS_KOPF_BYTES as u64 + HWS_ANZAHL_MAX as u64 * HWS_BYTES_PRO_FRAME as u64;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Quellenmetadaten {
    pub abtastrate: u32,
    pub kanaele: u16,
    /// Spielbare Frames laut Container. `None` bleibt ehrlich unbekannt;
    /// VBR-Container duerfen diese Angabe auslassen.
    pub frames: Option<u64>,
}

#[derive(Debug)]
pub enum Fensterfehler {
    Datei(String),
    Format(String),
    KeineAudiospur,
    KeineParameter,
    KeineAbtastrate,
    Codec(String),
    Dekodieren(String),
    WechselndeParameter,
    Abgebrochen,
    FensterZuGross { frames: u64, grenze: u64 },
    ErgebnisZuGross { bytes: u64, grenze: u64 },
    KeinSpeicher { bytes: u64 },
    QuelleGeaendert,
    UngueltigeAnfrage,
    UngueltigePyramide,
}

impl fmt::Display for Fensterfehler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::Datei(grund) => write!(f, "Datei nicht lesbar: {grund}"),
            Self::Format(grund) => write!(f, "Format nicht erkannt: {grund}"),
            Self::KeineAudiospur => f.write_str("Datei enthaelt keine Audiospur"),
            Self::KeineParameter => f.write_str("Codec-Parameter fehlen"),
            Self::KeineAbtastrate => f.write_str("Abtastrate oder Kanalzahl fehlen"),
            Self::Codec(grund) => write!(f, "Codec wird nicht unterstuetzt: {grund}"),
            Self::Dekodieren(grund) => write!(f, "Fehler beim Dekodieren: {grund}"),
            Self::WechselndeParameter => {
                f.write_str("Abtastrate oder Kanalzahl wechseln innerhalb der Quelle")
            }
            Self::Abgebrochen => f.write_str("Wellenfenster abgebrochen"),
            Self::FensterZuGross { frames, grenze } => write!(
                f,
                "PCM-Fenster mit {frames} Frames ueberschreitet die Grenze {grenze}"
            ),
            Self::ErgebnisZuGross { bytes, grenze } => write!(
                f,
                "Wellenresultat mit {bytes} Byte ueberschreitet die Grenze {grenze}"
            ),
            Self::KeinSpeicher { bytes } => {
                write!(f, "Nicht genug Arbeitsspeicher fuer {bytes} Byte")
            }
            Self::QuelleGeaendert => {
                f.write_str("Quelldatei wurde waehrend der Berechnung geaendert")
            }
            Self::UngueltigeAnfrage => f.write_str("Ungueltiges Wellenfenster"),
            Self::UngueltigePyramide => f.write_str("Interne Pyramidenfassung ist ungueltig"),
        }
    }
}

impl std::error::Error for Fensterfehler {}

/// Bytequelle eines Fensterjobs. Die Haltung bestimmt Pfad, Laenge und Dateifassung
/// gemeinsam; jeder Decoderneustart liest denselben Griff. Den Pfadeingang benutzen
/// nur Proben.
#[derive(Clone, Copy)]
pub struct Wellenquelle<'a> {
    pfad: &'a Path,
    anker: Option<(
        &'a std::sync::Arc<super::quellanker::Quellanker>,
        &'a super::dateifassung::Dateifassung,
    )>,
}

impl<'a> Wellenquelle<'a> {
    pub fn aus_anker(
        fassung: &'a super::dateifassung::Dateifassung,
        anker: &'a std::sync::Arc<super::quellanker::Quellanker>,
    ) -> Self {
        Self {
            pfad: &fassung.kanonischer_pfad,
            anker: Some((anker, fassung)),
        }
    }

    pub fn pfad(self) -> &'a Path {
        self.pfad
    }

    pub fn fassung(self) -> Option<&'a super::dateifassung::Dateifassung> {
        self.anker.map(|(_, fassung)| fassung)
    }
}

impl<'a> From<&'a Path> for Wellenquelle<'a> {
    fn from(pfad: &'a Path) -> Self {
        Self { pfad, anker: None }
    }
}

impl<'a> From<&'a std::path::PathBuf> for Wellenquelle<'a> {
    fn from(pfad: &'a std::path::PathBuf) -> Self {
        Self::from(pfad.as_path())
    }
}

impl<'a> From<&'a super::quellanker::Quellenhaltung> for Wellenquelle<'a> {
    fn from(haltung: &'a super::quellanker::Quellenhaltung) -> Self {
        Self::aus_anker(haltung.fassung(), haltung.anker())
    }
}

struct Geoeffnet {
    leser: Box<dyn FormatReader>,
    decoder: Box<dyn AudioDecoder>,
    spur_id: u32,
    zeitbasis: TimeBase,
    start: Timestamp,
    metadaten: Quellenmetadaten,
}

impl Geoeffnet {
    fn oeffne(quelle: Wellenquelle<'_>) -> Result<Self, Fensterfehler> {
        let pfad = quelle.pfad();
        #[cfg(test)]
        super::haltepunkt::an_der_datei(&pfad.with_extension("vor-oeffnen"));
        let datei: Box<dyn symphonia::core::io::MediaSource> = match quelle.anker {
            Some((anker, fassung)) => Box::new(super::quellanker::GriffQuelle::neu(
                std::sync::Arc::clone(anker),
                fassung.laenge,
            )),
            None => Box::new(File::open(pfad).map_err(|e| Fensterfehler::Datei(e.to_string()))?),
        };
        #[cfg(test)]
        super::haltepunkt::an_der_datei(&pfad.with_extension("nach-oeffnen"));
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
            .map_err(|e| Fensterfehler::Format(e.to_string()))?;
        let spur = leser
            .default_track(TrackType::Audio)
            .ok_or(Fensterfehler::KeineAudiospur)?;
        let spur_id = spur.id;
        let start = spur.start_ts;
        let frames = spur.num_frames;
        let Some(CodecParameters::Audio(parameter)) = spur.codec_params.clone() else {
            return Err(Fensterfehler::KeineParameter);
        };
        let abtastrate = parameter
            .sample_rate
            .filter(|rate| *rate > 0)
            .ok_or(Fensterfehler::KeineAbtastrate)?;
        let kanaele = parameter
            .channels
            .as_ref()
            .map(|kanaele| kanaele.count())
            .and_then(|anzahl| u16::try_from(anzahl).ok())
            .filter(|anzahl| *anzahl > 0)
            .ok_or(Fensterfehler::KeineAbtastrate)?;
        let zeitbasis = spur
            .time_base
            .or_else(|| TimeBase::try_from_recip(abtastrate))
            .ok_or(Fensterfehler::KeineAbtastrate)?;
        let mut optionen = AudioDecoderOptions::default();
        // PTS/dur und trim_start/trim_end definieren gemeinsam die spielbare
        // Sample-Nullposition. Darum trimmt dieser Pfad explizit selbst.
        optionen.gapless = false;
        optionen.verify = false;
        let decoder = symphonia::default::get_codecs()
            .make_audio_decoder(&parameter, &optionen)
            .map_err(|e| Fensterfehler::Codec(e.to_string()))?;
        Ok(Self {
            leser,
            decoder,
            spur_id,
            zeitbasis,
            start,
            metadaten: Quellenmetadaten {
                abtastrate,
                kanaele,
                frames,
            },
        })
    }

    fn timestamp_fuer_frame(&self, frame: u64) -> Option<Timestamp> {
        let zeit = Time::try_from_secs_f64(frame as f64 / f64::from(self.metadaten.abtastrate))?;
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
        (zeit * f64::from(self.metadaten.abtastrate))
            .round()
            .clamp(0.0, u64::MAX as f64) as u64
    }

    /// Sucht bestmoeglich; ein Container ohne Seekindex faellt kontrolliert
    /// auf sequentielles Lesen zurueck und bleibt trotzdem speicherbegrenzt.
    fn suche(&mut self, frame: u64) -> Option<u64> {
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

pub fn metadaten<'a>(pfad: impl Into<Wellenquelle<'a>>) -> Result<Quellenmetadaten, Fensterfehler> {
    let quelle = pfad.into();
    // Test-Build: ein Tor vor dem Lesen des Kopfes. Der Test fragt, wer die Datei in diesem Augenblick haelt
    // — der Kopfleser eines Handlers, der sie ohne Haltung oeffnet, steht hier ohne.
    #[cfg(test)]
    super::haltepunkt::an_der_datei(quelle.pfad());
    Geoeffnet::oeffne(quelle).map(|quelle| quelle.metadaten)
}

#[derive(Debug)]
struct PcmFenster {
    von_frame: u64,
    abtastrate: u32,
    pcm: Vec<f32>,
}

impl PcmFenster {
    fn frames(&self) -> usize {
        self.pcm.len() / 2
    }

    fn bytes(&self) -> u64 {
        self.pcm.len() as u64 * size_of::<f32>() as u64
    }

    fn in_track(self) -> TrackPuffer {
        let frames = self.frames();
        TrackPuffer::aus_samples(self.pcm.into_boxed_slice(), 2, self.abtastrate, frames)
    }
}

fn pcm_fenster<'a>(
    quelle: impl Into<Wellenquelle<'a>>,
    von_frame: u64,
    anzahl: u64,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<PcmFenster, Fensterfehler> {
    let zugriff = quelle.into();
    #[cfg(test)]
    let pfad = zugriff.pfad();
    // Die Wache ist der Rueckhalt, nicht die Politik: Jeder Aufrufer klemmt selbst auf
    // seine eigene Grenze. Hier steht die groesste davon.
    if anzahl > ANALYSE_FENSTER_FRAMES_MAX {
        return Err(Fensterfehler::FensterZuGross {
            frames: anzahl,
            grenze: ANALYSE_FENSTER_FRAMES_MAX,
        });
    }
    if soll_abbrechen() {
        return Err(Fensterfehler::Abgebrochen);
    }
    let mut quelle = Geoeffnet::oeffne(zugriff)?;
    // Ein fehlgeschlagener Seek darf den FormatReader in einem nur teilweise
    // definierten Zustand hinterlassen. Fuer den sequentiellen Fallback wird die
    // Quelle deshalb frisch geoeffnet statt denselben Reader weiter zu verwenden.
    let cursor_nach_seek = quelle.suche(von_frame);
    if cursor_nach_seek.is_none() {
        quelle = Geoeffnet::oeffne(zugriff)?;
    }
    let abtastrate = quelle.metadaten.abtastrate;
    if anzahl == 0 {
        return Ok(PcmFenster {
            von_frame,
            abtastrate,
            pcm: Vec::new(),
        });
    }
    let bis_frame = von_frame.saturating_add(anzahl);
    let mut cursor = cursor_nach_seek.unwrap_or(0);
    // Derselbe einmalige Rückfall wie beim PCM-Block: ein angeblich erfolgreicher
    // komprimierter Byte-Seek darf kein erfundenes leeres Samplefenster liefern.
    let mut seek_rueckfall = cursor_nach_seek.is_some()
        && von_frame > 0
        && quelle.metadaten.frames.is_none_or(|n| von_frame < n);
    let samples_max = anzahl
        .checked_mul(2)
        .and_then(|samples| usize::try_from(samples).ok())
        .ok_or(Fensterfehler::FensterZuGross {
            frames: anzahl,
            grenze: ANALYSE_FENSTER_FRAMES_MAX,
        })?;
    let mut pcm = Vec::new();
    pcm.try_reserve_exact(samples_max)
        .map_err(|_| Fensterfehler::KeinSpeicher {
            bytes: samples_max as u64 * size_of::<f32>() as u64,
        })?;
    let mut pcm = ZeitgerechterStereoPuffer::neu(pcm, von_frame, bis_frame, samples_max);
    let mut zwischen = Vec::<f32>::new();

    loop {
        // Test-Build: ein Tor mitten im Lesen. Die Datei ist geoeffnet, der Worker steht vor
        // dem naechsten Paket — genau dort fragt der Test, wer die Datei haelt.
        #[cfg(test)]
        super::haltepunkt::an_der_datei(pfad);
        if soll_abbrechen() {
            return Err(Fensterfehler::Abgebrochen);
        }
        let paket = match quelle.leser.next_packet() {
            Ok(Some(paket)) => paket,
            Ok(None) if seek_rueckfall => {
                quelle = Geoeffnet::oeffne(zugriff)?;
                cursor = 0;
                seek_rueckfall = false;
                continue;
            }
            Ok(None) => break,
            Err(SymphoniaError::ResetRequired) => {
                return Err(Fensterfehler::WechselndeParameter);
            }
            Err(fehler) => return Err(Fensterfehler::Dekodieren(fehler.to_string())),
        };
        if paket.track_id != quelle.spur_id {
            continue;
        }
        seek_rueckfall = false;
        let paket_von = quelle.frame_fuer_timestamp(paket.pts);
        let paket_bis = quelle.frame_fuer_timestamp(paket.pts.saturating_add(paket.dur));
        let block = match quelle.decoder.decode(&paket) {
            Ok(block) => block,
            Err(SymphoniaError::DecodeError(_)) => {
                cursor = cursor.max(paket_bis.max(paket_von));
                if pcm.decoderluecke(paket_von, paket_bis) {
                    return Ok(PcmFenster {
                        von_frame,
                        abtastrate,
                        pcm: pcm.in_pcm(),
                    });
                }
                continue;
            }
            Err(SymphoniaError::ResetRequired) => {
                return Err(Fensterfehler::WechselndeParameter);
            }
            Err(fehler) => return Err(Fensterfehler::Dekodieren(fehler.to_string())),
        };
        let block_rate = block.spec().rate();
        let block_kanaele = block.spec().channels().count();
        if block_rate != abtastrate || block_kanaele == 0 {
            return Err(Fensterfehler::WechselndeParameter);
        }
        let samples = block.samples_interleaved();
        if samples > PAKET_SAMPLES_MAX {
            return Err(Fensterfehler::FensterZuGross {
                frames: (samples / block_kanaele) as u64,
                grenze: PCM_FENSTER_FRAMES_MAX,
            });
        }
        if zwischen.len() < samples {
            zwischen
                .try_reserve(samples - zwischen.len())
                .map_err(|_| Fensterfehler::KeinSpeicher {
                    bytes: samples as u64 * size_of::<f32>() as u64,
                })?;
            zwischen.resize(samples, 0.0);
        }
        block.copy_to_slice_interleaved(&mut zwischen[..samples]);
        let block_frames = samples / block_kanaele;
        let trim_vorn = usize::try_from(paket.trim_start.get())
            .unwrap_or(usize::MAX)
            .min(block_frames);
        let trim_hinten = usize::try_from(paket.trim_end.get())
            .unwrap_or(usize::MAX)
            .min(block_frames.saturating_sub(trim_vorn));
        let gueltig_bis = block_frames.saturating_sub(trim_hinten);
        cursor = cursor.max(paket_von);
        for index in trim_vorn..gueltig_bis {
            let frame = paket_von.saturating_add((index - trim_vorn) as u64);
            cursor = cursor.max(frame.saturating_add(1));
            if frame < von_frame {
                continue;
            }
            let basis = index * block_kanaele;
            let links = zwischen.get(basis).copied().unwrap_or(0.0);
            let rechts = if block_kanaele == 1 {
                links
            } else {
                zwischen.get(basis + 1).copied().unwrap_or(links)
            };
            if pcm.frame(frame, links, rechts) {
                return Ok(PcmFenster {
                    von_frame,
                    abtastrate,
                    pcm: pcm.in_pcm(),
                });
            }
        }
        cursor = cursor.max(paket_bis);
        if cursor >= bis_frame || pcm.ist_voll() {
            break;
        }
    }

    let tatsaechlicher_start = if pcm.ist_leer() {
        von_frame.min(cursor)
    } else {
        von_frame
    };
    Ok(PcmFenster {
        von_frame: tatsaechlicher_start,
        abtastrate,
        pcm: pcm.in_pcm(),
    })
}

/// Dekodiert fuer Tempo- und Tonartanalyse nur ein fest begrenztes Fenster vom
/// Quellenanfang. Der Aufrufer fuehrt diese Funktion in einem brokerverwalteten
/// Worker aus; sie startet selbst keinen Thread und prueft den Abbruch zwischen
/// Decoderpaketen.
pub fn analyse_fenster<'a>(
    pfad: impl Into<Wellenquelle<'a>>,
    frames_gesamt: u64,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<TrackPuffer, Fensterfehler> {
    pcm_fenster(
        pfad.into(),
        0,
        frames_gesamt.min(ANALYSE_FENSTER_FRAMES_MAX),
        soll_abbrechen,
    )
    .map(PcmFenster::in_track)
}

/// Dasselbe Analysefenster, aber irgendwo in der Quelle.
///
/// Das Fenster ist eine Groesse - es begrenzt Speicher und Zeit -, kein Ort.
/// `analyse_fenster` klebt es an den Dateianfang; diese Funktion legt es an
/// `von_frame`.
pub fn analyse_fenster_ab<'a>(
    pfad: impl Into<Wellenquelle<'a>>,
    von_frame: u64,
    anzahl: u64,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<TrackPuffer, Fensterfehler> {
    pcm_fenster(
        pfad.into(),
        von_frame,
        anzahl.min(ANALYSE_FENSTER_FRAMES_MAX),
        soll_abbrechen,
    )
    .map(PcmFenster::in_track)
}

/// Wie viel vor einem Bereich mitten in der Quelle mitgelesen wird, in Sekunden.
///
/// Drei Gruende, eine Zahl: Ein verlustbehafteter Decoder braucht nach einem
/// Sprung ein paar Pakete, bis seine Ueberlappung stimmt; die Onset-Kurve
/// vergleicht jedes Fenster mit dem zwei davor und braucht fuer ihre
/// gleitende Schwelle eine Viertelsekunde Umgebung; und der tiefste Bandpass
/// (40 Hz) schwingt ueber einige zehn Millisekunden ein. Eine halbe Sekunde
/// deckt alle drei - dieselbe Zahl wie der Kontext der Pyramide.
pub const ANALYSE_VORLAUF_S: f64 = 0.5;

/// Das Raster, auf das der Decodeanfang abgerundet wird: die Fensterlaenge
/// der Onset-Kurve (`analyze::onset::HOP`). So liegen die Fenster eines
/// Bereichs deckungsgleich mit denen einer Analyse ab Dateianfang, und zwei
/// ueberlappende Abschnitte melden denselben Einsatz an derselben Stelle.
const ANALYSE_RASTER_FRAMES: u64 = 512;

/// Der Bereich einer Analyse in Frames der Datei.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Analysebereich {
    /// Erster dekodierter Frame: `von` abzueglich Vorlauf, auf das Raster
    /// abgerundet. Am Dateianfang 0.
    pub dekodiert_ab: u64,
    /// Erster Frame, ueber den die Antwort spricht.
    pub von: u64,
    /// Erster Frame hinter dem Bereich.
    pub bis: u64,
}

impl Analysebereich {
    /// Wie viele Frames gelesen werden muessen: Vorlauf plus Bereich.
    pub fn dekodierte_frames(&self) -> u64 {
        self.bis.saturating_sub(self.dekodiert_ab)
    }

    /// Wo der Bereich im gelesenen Puffer beginnt.
    pub fn vorlauf(&self) -> u64 {
        self.von.saturating_sub(self.dekodiert_ab)
    }

    /// Ob der Puffer am Dateianfang beginnt.
    pub fn am_dateianfang(&self) -> bool {
        self.dekodiert_ab == 0
    }
}

/// Rechnet aus dem, was ein Aufrufer verlangt, den Bereich, den eine Analyse
/// wirklich sieht.
///
/// ```text
/// von  = von_s  (fehlt: 0)            geklemmt auf das Dateiende
/// bis  = bis_s  (fehlt: Dateiende)    geklemmt auf [von, Dateiende]
/// ab   = von - Vorlauf, abgerundet auf 512; 0 bleibt 0
/// bis  = min(bis, von + bereich_max, ab + ANALYSE_FENSTER_FRAMES_MAX)
/// ```
///
/// Negatives, Unendliches und NaN gelten als nicht angegeben. Kennt der
/// Container seine Laenge nicht (`frames == None`), gibt es kein Dateiende
/// zum Klemmen: Dann zaehlt nur die Laengengrenze, und der Aufrufer liest am
/// Puffer ab, wie weit die Quelle wirklich reichte.
pub fn analysebereich(
    von_s: Option<f64>,
    bis_s: Option<f64>,
    abtastrate: u32,
    frames: Option<u64>,
    bereich_max: u64,
    vorlauf_frames: u64,
) -> Analysebereich {
    let rate = f64::from(abtastrate);
    let in_frames = |s: Option<f64>| -> Option<u64> {
        s.filter(|x| x.is_finite() && *x >= 0.0)
            .map(|x| (x * rate).round().clamp(0.0, u64::MAX as f64) as u64)
    };
    let ende = frames.unwrap_or(u64::MAX);
    let von = in_frames(von_s).unwrap_or(0).min(ende);
    let bis = in_frames(bis_s).unwrap_or(ende).clamp(von, ende);
    let dekodiert_ab = if vorlauf_frames == 0 {
        von
    } else {
        abrunden(von.saturating_sub(vorlauf_frames), ANALYSE_RASTER_FRAMES)
    };
    let bis = bis
        .min(von.saturating_add(bereich_max))
        .min(dekodiert_ab.saturating_add(ANALYSE_FENSTER_FRAMES_MAX))
        .max(von);
    Analysebereich {
        dekodiert_ab,
        von,
        bis,
    }
}

/// Der Vorlauf in Frames bei dieser Abtastrate.
pub fn analyse_vorlauf_frames(abtastrate: u32) -> u64 {
    (ANALYSE_VORLAUF_S * f64::from(abtastrate)).round() as u64
}

/// Liefert direkt HWS1-Bytes fuer genau das angefragte Fenster. Es entsteht
/// keine vollstaendige `Samples`-Fassung des Tracks.
pub fn samples_fenster<'a>(
    pfad: impl Into<Wellenquelle<'a>>,
    von_frame: u64,
    anzahl: u32,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Vec<u8>, Fensterfehler> {
    let anzahl = anzahl.min(SAMPLE_FRAMES_MAX);
    let pcm = pcm_fenster(pfad.into(), von_frame, u64::from(anzahl), soll_abbrechen)?;
    let start = pcm.von_frame;
    let track = pcm.in_track();
    let samples = Samples::aus(&track);
    let mut bytes = samples.fenster(0, anzahl);
    bytes[20..28].copy_from_slice(&start.to_le_bytes());
    Ok(bytes)
}

#[derive(Clone, Copy, Debug)]
pub struct Pyramidenanfrage {
    pub von_s: f64,
    pub bis_s: f64,
    pub spalten: u32,
    pub mit_farbe: bool,
    pub mit_onsets: bool,
}

#[derive(Debug)]
pub struct GerechnetePyramide {
    pub bytes: Vec<u8>,
    pub teilfenster: u32,
    pub groesstes_pcm_fenster: u64,
}

/// Bestehendes HWF1-Deckformat aus einem begrenzten HWP1-Gesamtausschnitt.
///
/// Die Gesamtframezahl steht im HWF1-Kopf ab Byte 20 und wird deshalb nicht
/// noch einmal als eigenes Feld gefuehrt.
#[derive(Debug)]
pub struct GerechneteWellenform {
    pub bytes: Vec<u8>,
    pub stride: u32,
    pub buckets: u32,
}

/// Wandelt einen HWP1-Ausschnitt ueber die ganze Quelle in die vorhandene
/// HWF1-Deckwelle um, ohne PCM oder eine zweite Pyramide aufzubauen.
///
/// HWP1 und HWF1 benutzen dieselbe logarithmische Kennlinie. Der Peak ist deshalb
/// das groesste Betragsbyte aus `lmin/lmax/rmin/rmax`, lediglich von 0..127 auf
/// 0..255 skaliert.
pub fn hwp_gesamt_in_hwf(
    hwp: &[u8],
    frames_gesamt: u64,
) -> Result<GerechneteWellenform, Fensterfehler> {
    let mut nie = || false;
    hwp_gesamt_in_hwf_begrenzt(hwp, frames_gesamt, u32::MAX, &mut nie)
}

/// Wandelt eine Gesamtpyramide in eine HWF1-Uebersicht mit harter
/// Spaltenobergrenze um. Ist die groebste HWP1-Stufe fuer eine mehrstuendige
/// Quelle noch feiner als verlangt, werden benachbarte Spalten ohne eine
/// weitere PCM-Fassung zusammengefasst. Peak und Farbbaender verwenden dabei
/// jeweils das Maximum der Gruppe; Transienten gehen dadurch nicht verloren.
pub fn hwp_gesamt_in_hwf_begrenzt(
    hwp: &[u8],
    frames_gesamt: u64,
    buckets_max: u32,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<GerechneteWellenform, Fensterfehler> {
    if buckets_max == 0 || soll_abbrechen() {
        return Err(if buckets_max == 0 {
            Fensterfehler::UngueltigeAnfrage
        } else {
            Fensterfehler::Abgebrochen
        });
    }
    if hwp.len() < HWP_KOPF_BYTES || hwp[..4] != HWP_MAGIC {
        return Err(Fensterfehler::UngueltigePyramide);
    }
    let version = u16::from_le_bytes(hwp[4..6].try_into().expect("zwei Bytes"));
    let flags = u16::from_le_bytes(hwp[6..8].try_into().expect("zwei Bytes"));
    let abtastrate = u32::from_le_bytes(hwp[8..12].try_into().expect("vier Bytes"));
    let stride = u32::from_le_bytes(hwp[12..16].try_into().expect("vier Bytes"));
    let buckets = u32::from_le_bytes(hwp[16..20].try_into().expect("vier Bytes"));
    let von_frame = u64::from_le_bytes(hwp[20..28].try_into().expect("acht Bytes"));
    if version != HWP_VERSION
        || flags & HWP_FLAG_FARBE == 0
        || flags & !(HWP_FLAG_FARBE | HWP_FLAG_ONSETS) != 0
        || abtastrate == 0
        || stride == 0
        || von_frame != 0
    {
        return Err(Fensterfehler::UngueltigePyramide);
    }
    let je_spalte = hwp_bytes_pro_spalte(true, flags & HWP_FLAG_ONSETS != 0);
    let rumpf_bytes = usize::try_from(buckets)
        .ok()
        .and_then(|anzahl| anzahl.checked_mul(je_spalte))
        .and_then(|rumpf| HWP_KOPF_BYTES.checked_add(rumpf))
        .ok_or(Fensterfehler::UngueltigePyramide)?;
    if hwp.len() != rumpf_bytes {
        return Err(Fensterfehler::UngueltigePyramide);
    }

    let abdeckung = u64::from(buckets).saturating_mul(u64::from(stride));
    let vorherige_abdeckung =
        u64::from(buckets.saturating_sub(1)).saturating_mul(u64::from(stride));
    let deckt_gesamt = if frames_gesamt == 0 {
        buckets == 0
    } else {
        buckets > 0 && vorherige_abdeckung < frames_gesamt && abdeckung >= frames_gesamt
    };
    if !deckt_gesamt {
        return Err(Fensterfehler::UngueltigePyramide);
    }

    let gruppengroesse = u64::from(buckets).div_ceil(u64::from(buckets_max)).max(1);
    let ausgabe_buckets_u64 = u64::from(buckets).div_ceil(gruppengroesse);
    let ausgabe_buckets =
        u32::try_from(ausgabe_buckets_u64).map_err(|_| Fensterfehler::UngueltigePyramide)?;
    let ausgabe_stride = u64::from(stride)
        .checked_mul(gruppengroesse)
        .and_then(|wert| u32::try_from(wert).ok())
        .ok_or(Fensterfehler::UngueltigePyramide)?;
    let kapazitaet = usize::try_from(ausgabe_buckets)
        .ok()
        .and_then(|anzahl| anzahl.checked_mul(HWF_BYTES_PRO_BUCKET))
        .and_then(|rumpf| HWF_KOPF_BYTES.checked_add(rumpf))
        .ok_or(Fensterfehler::UngueltigePyramide)?;
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(kapazitaet)
        .map_err(|_| Fensterfehler::KeinSpeicher {
            bytes: kapazitaet as u64,
        })?;
    bytes.extend_from_slice(&HWF_MAGIC);
    bytes.extend_from_slice(&HWF_VERSION.to_le_bytes());
    bytes.extend_from_slice(&HWF_FLAG_BAENDER.to_le_bytes());
    bytes.extend_from_slice(&abtastrate.to_le_bytes());
    bytes.extend_from_slice(&ausgabe_stride.to_le_bytes());
    bytes.extend_from_slice(&ausgabe_buckets.to_le_bytes());
    bytes.extend_from_slice(&frames_gesamt.to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    let gruppengroesse =
        usize::try_from(gruppengroesse).map_err(|_| Fensterfehler::UngueltigePyramide)?;
    for (gruppenindex, gruppe) in hwp[HWP_KOPF_BYTES..]
        .chunks(je_spalte.saturating_mul(gruppengroesse))
        .enumerate()
    {
        if gruppenindex & 0x3ff == 0 && soll_abbrechen() {
            return Err(Fensterfehler::Abgebrochen);
        }
        let mut peak_127 = 0u16;
        let mut tief = 0u8;
        let mut mitte = 0u8;
        let mut hoch = 0u8;
        for spalte in gruppe.chunks_exact(je_spalte) {
            peak_127 = peak_127.max(
                spalte[..4]
                    .iter()
                    .map(|wert| i16::from(*wert as i8).abs().min(127) as u16)
                    .max()
                    .unwrap_or(0),
            );
            tief = tief.max(spalte[6]);
            mitte = mitte.max(spalte[7]);
            hoch = hoch.max(spalte[8]);
        }
        let peak = ((u32::from(peak_127) * 255 + 63) / 127) as u8;
        bytes.extend_from_slice(&[peak, tief, mitte, hoch]);
    }
    debug_assert_eq!(bytes.len(), kapazitaet);
    Ok(GerechneteWellenform {
        bytes,
        stride: ausgabe_stride,
        buckets: ausgabe_buckets,
    })
}

/// Rechnet eine beliebig lange sichtbare Spanne mit fester PCM-Spitze. Die
/// Teilfenster liegen auf dem absoluten 4096-Frame-Raster; dadurch stimmen
/// die Gruppen an ihren Grenzen ohne Doppelung oder Luecke ueberein.
pub fn pyramiden_ausschnitt<'a>(
    pfad: impl Into<Wellenquelle<'a>>,
    anfrage: Pyramidenanfrage,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<GerechnetePyramide, Fensterfehler> {
    let quelle = pfad.into();
    if !anfrage.von_s.is_finite()
        || !anfrage.bis_s.is_finite()
        || anfrage.bis_s <= anfrage.von_s
        || anfrage.spalten == 0
    {
        return Err(Fensterfehler::UngueltigeAnfrage);
    }
    if soll_abbrechen() {
        return Err(Fensterfehler::Abgebrochen);
    }
    let meta = metadaten(quelle)?;
    let rate = u64::from(meta.abtastrate);
    let von = sekunden_zu_frame(anfrage.von_s, meta.abtastrate);
    let bis = sekunden_zu_frame(anfrage.bis_s, meta.abtastrate).max(von);
    let basis = u64::from(HWP_BASIS_FRAMES);
    let basis_von = von / basis;
    let basis_bis = bis.div_ceil(basis);
    let stufe = HWP_STUFEN
        .into_iter()
        .map(u64::from)
        .find(|stufe| {
            let gruppe = *stufe / basis;
            basis_bis
                .div_ceil(gruppe)
                .saturating_sub(basis_von / gruppe)
                <= u64::from(anfrage.spalten)
        })
        .unwrap_or_else(|| u64::from(*HWP_STUFEN.last().expect("Pyramidenstufen sind nicht leer")));
    let gruppe = stufe / basis;
    let gruppe_von = basis_von / gruppe;
    let gruppe_bis = basis_bis.div_ceil(gruppe);
    let zeilen = gruppe_bis.saturating_sub(gruppe_von);
    let je_zeile = hwp_bytes_pro_spalte(anfrage.mit_farbe, anfrage.mit_onsets) as u64;
    let ergebnis_bytes = (HWP_KOPF_BYTES as u64).saturating_add(zeilen.saturating_mul(je_zeile));
    if ergebnis_bytes > WELLEN_ERGEBNIS_MAX_BYTES || zeilen > u64::from(u32::MAX) {
        return Err(Fensterfehler::ErgebnisZuGross {
            bytes: ergebnis_bytes,
            grenze: WELLEN_ERGEBNIS_MAX_BYTES,
        });
    }

    let kontext = rate / 2;
    let raster = u64::from(*HWP_STUFEN.last().expect("Pyramidenstufen sind nicht leer"));
    let rand = kontext.saturating_mul(2).saturating_add(raster * 2);
    let kern_max = PYRAMIDEN_KERN_FRAMES_MAX.min(PCM_FENSTER_FRAMES_MAX.saturating_sub(rand));
    if kern_max < stufe {
        return Err(Fensterfehler::FensterZuGross {
            frames: rand.saturating_add(stufe),
            grenze: PCM_FENSTER_FRAMES_MAX,
        });
    }
    let gruppen_je_fenster = (kern_max / stufe).max(1);
    let mut rumpf = Vec::new();
    rumpf
        .try_reserve_exact(usize::try_from(zeilen.saturating_mul(je_zeile)).unwrap_or(usize::MAX))
        .map_err(|_| Fensterfehler::KeinSpeicher {
            bytes: zeilen.saturating_mul(je_zeile),
        })?;
    let mut teilfenster = 0u32;
    let mut groesstes_pcm = 0u64;
    let mut erste_frame = None;
    let mut naechste_frame = None;
    let mut aktuelle_gruppe = gruppe_von;

    while aktuelle_gruppe < gruppe_bis {
        if soll_abbrechen() {
            return Err(Fensterfehler::Abgebrochen);
        }
        let fenster_gruppe_bis = aktuelle_gruppe
            .saturating_add(gruppen_je_fenster)
            .min(gruppe_bis);
        let kern_von = aktuelle_gruppe.saturating_mul(stufe);
        let kern_bis = fenster_gruppe_bis.saturating_mul(stufe);
        let decode_von = abrunden(kern_von.saturating_sub(kontext), raster);
        let decode_bis = aufrunden(kern_bis.saturating_add(kontext), raster);
        let pcm = pcm_fenster(
            quelle,
            decode_von,
            decode_bis.saturating_sub(decode_von),
            soll_abbrechen,
        )?;
        let pcm_frames = pcm.frames() as u64;
        groesstes_pcm = groesstes_pcm.max(pcm.bytes());
        if pcm_frames == 0 || pcm.von_frame.saturating_add(pcm_frames) <= kern_von {
            break;
        }
        let lokaler_von = kern_von.saturating_sub(pcm.von_frame);
        let lokaler_bis = kern_bis
            .min(pcm.von_frame.saturating_add(pcm_frames))
            .saturating_sub(pcm.von_frame);
        let pcm_von_frame = pcm.von_frame;
        let track = pcm.in_track();
        if soll_abbrechen() {
            return Err(Fensterfehler::Abgebrochen);
        }
        // Die Anschläge nur, wenn die Anfrage sie ausliefert.
        let pyramide = Pyramide::rechne_mit(&track, anfrage.mit_onsets);
        if soll_abbrechen() {
            return Err(Fensterfehler::Abgebrochen);
        }
        let gewuenschte_gruppen = fenster_gruppe_bis.saturating_sub(aktuelle_gruppe);
        // In Frames und mit der hier gewaehlten Stufe, nicht in Sekunden.
        let bytes = pyramide
            .ausschnitt_frames(
                lokaler_von,
                lokaler_bis,
                u32::try_from(gewuenschte_gruppen).unwrap_or(u32::MAX),
                u32::try_from(stufe).ok(),
            )
            .nach_bytes(anfrage.mit_farbe, anfrage.mit_onsets);
        let (lokaler_start, anzahl, zeilen_bytes) = zerlege_pyramide(&bytes, stufe, je_zeile)?;
        let globaler_start = pcm_von_frame.saturating_add(lokaler_start);
        if let Some(erwartet) = naechste_frame
            && globaler_start != erwartet
        {
            return Err(Fensterfehler::UngueltigePyramide);
        }
        erste_frame.get_or_insert(globaler_start);
        naechste_frame = Some(globaler_start.saturating_add(u64::from(anzahl) * stufe));
        rumpf.extend_from_slice(zeilen_bytes);
        teilfenster = teilfenster.saturating_add(1);
        aktuelle_gruppe = fenster_gruppe_bis;
        if lokaler_bis < kern_bis.saturating_sub(pcm_von_frame) {
            break;
        }
    }

    let anzahl = u32::try_from(rumpf.len() as u64 / je_zeile).map_err(|_| {
        Fensterfehler::ErgebnisZuGross {
            bytes: rumpf.len() as u64,
            grenze: WELLEN_ERGEBNIS_MAX_BYTES,
        }
    })?;
    let flags = if anfrage.mit_farbe { HWP_FLAG_FARBE } else { 0 }
        | if anfrage.mit_onsets {
            HWP_FLAG_ONSETS
        } else {
            0
        };
    let kapazitaet = HWP_KOPF_BYTES.saturating_add(rumpf.len());
    let mut bytes = Vec::new();
    bytes
        .try_reserve_exact(kapazitaet)
        .map_err(|_| Fensterfehler::KeinSpeicher {
            bytes: kapazitaet as u64,
        })?;
    bytes.extend_from_slice(&HWP_MAGIC);
    bytes.extend_from_slice(&HWP_VERSION.to_le_bytes());
    bytes.extend_from_slice(&flags.to_le_bytes());
    bytes.extend_from_slice(&meta.abtastrate.to_le_bytes());
    bytes.extend_from_slice(&(stufe as u32).to_le_bytes());
    bytes.extend_from_slice(&anzahl.to_le_bytes());
    bytes.extend_from_slice(&erste_frame.unwrap_or(gruppe_von * stufe).to_le_bytes());
    bytes.extend_from_slice(&0u32.to_le_bytes());
    bytes.extend_from_slice(&rumpf);
    let gerechnet = GerechnetePyramide {
        bytes,
        teilfenster,
        groesstes_pcm_fenster: groesstes_pcm,
    };
    // Die beiden Zahlen zeigen, dass eine lange Quelle geteilt wird und kein
    // Teilfenster das feste PCM-Budget sprengt.
    tracing::debug!(
        teilfenster = gerechnet.teilfenster,
        groesstes_pcm_fenster = gerechnet.groesstes_pcm_fenster,
        spalten = anzahl,
        "Pyramidenausschnitt gerechnet"
    );
    Ok(gerechnet)
}

fn zerlege_pyramide(
    bytes: &[u8],
    erwartete_stufe: u64,
    je_zeile: u64,
) -> Result<(u64, u32, &[u8]), Fensterfehler> {
    let kopf = HWP_KOPF_BYTES;
    if bytes.len() < kopf || bytes[..4] != HWP_MAGIC {
        return Err(Fensterfehler::UngueltigePyramide);
    }
    let stufe = u32::from_le_bytes(bytes[12..16].try_into().expect("vier Bytes"));
    let anzahl = u32::from_le_bytes(bytes[16..20].try_into().expect("vier Bytes"));
    let von = u64::from_le_bytes(bytes[20..28].try_into().expect("acht Bytes"));
    let erwartet = (kopf as u64).saturating_add(u64::from(anzahl) * je_zeile);
    if u64::from(stufe) != erwartete_stufe || bytes.len() as u64 != erwartet {
        return Err(Fensterfehler::UngueltigePyramide);
    }
    Ok((von, anzahl, &bytes[kopf..]))
}

fn sekunden_zu_frame(sekunden: f64, rate: u32) -> u64 {
    if !sekunden.is_finite() || sekunden <= 0.0 {
        return 0;
    }
    (sekunden * f64::from(rate))
        .floor()
        .clamp(0.0, u64::MAX as f64) as u64
}

fn abrunden(wert: u64, raster: u64) -> u64 {
    wert / raster * raster
}

fn aufrunden(wert: u64, raster: u64) -> u64 {
    wert.div_ceil(raster).saturating_mul(raster)
}

#[cfg(test)]
mod tests {
    use std::io::{Seek, SeekFrom, Write};
    use std::sync::atomic::{AtomicU64, AtomicUsize, Ordering};

    use super::*;

    static DATEI: AtomicU64 = AtomicU64::new(0);

    struct Testdatei(std::path::PathBuf);

    impl Drop for Testdatei {
        fn drop(&mut self) {
            let _ = std::fs::remove_file(&self.0);
        }
    }

    fn wav(frames: u32, rate: u32) -> Testdatei {
        let nummer = DATEI.fetch_add(1, Ordering::Relaxed);
        let pfad = std::env::temp_dir().join(format!(
            "hades-wellenfenster-{}-{nummer}.wav",
            std::process::id()
        ));
        let mut datei = File::create(&pfad).expect("Test-WAV anlegen");
        let daten_bytes = frames * 2;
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
        let mut block = Vec::with_capacity(4096 * 2);
        for n in 0..frames {
            let wert = ((n % 20_000) as i16).wrapping_sub(10_000);
            block.extend_from_slice(&wert.to_le_bytes());
            if block.len() >= 8_192 {
                datei.write_all(&block).unwrap();
                block.clear();
            }
        }
        datei.write_all(&block).unwrap();
        datei.flush().unwrap();
        Testdatei(pfad)
    }

    fn u32_bei(bytes: &[u8], stelle: usize) -> u32 {
        u32::from_le_bytes(bytes[stelle..stelle + 4].try_into().unwrap())
    }

    fn u64_bei(bytes: &[u8], stelle: usize) -> u64 {
        u64::from_le_bytes(bytes[stelle..stelle + 8].try_into().unwrap())
    }

    fn hwp_testdaten(flags: u16, stride: u32, von_frame: u64, spalten: &[Vec<u8>]) -> Vec<u8> {
        let mut bytes = Vec::new();
        bytes.extend_from_slice(&HWP_MAGIC);
        bytes.extend_from_slice(&HWP_VERSION.to_le_bytes());
        bytes.extend_from_slice(&flags.to_le_bytes());
        bytes.extend_from_slice(&48_000u32.to_le_bytes());
        bytes.extend_from_slice(&stride.to_le_bytes());
        bytes.extend_from_slice(&(spalten.len() as u32).to_le_bytes());
        bytes.extend_from_slice(&von_frame.to_le_bytes());
        bytes.extend_from_slice(&0u32.to_le_bytes());
        for spalte in spalten {
            bytes.extend_from_slice(spalte);
        }
        bytes
    }

    #[test]
    fn hwp_gesamtwelle_wird_bytegenau_zum_bestehenden_hwf1_vertrag() {
        let flags = HWP_FLAG_FARBE | HWP_FLAG_ONSETS;
        let hwp = hwp_testdaten(
            flags,
            512,
            0,
            &[
                vec![(-127i8) as u8, 64, (-32i8) as u8, 100, 0, 0, 11, 22, 33, 9],
                vec![(-64i8) as u8, 63, 1, 2, 0, 0, 44, 55, 66, 8],
            ],
        );
        let hwf = hwp_gesamt_in_hwf(&hwp, 900).unwrap();

        assert_eq!(hwf.stride, 512);
        assert_eq!(hwf.buckets, 2);
        assert_eq!(&hwf.bytes[..4], b"HWF1");
        assert_eq!(u16::from_le_bytes(hwf.bytes[4..6].try_into().unwrap()), 1);
        assert_eq!(u16::from_le_bytes(hwf.bytes[6..8].try_into().unwrap()), 1);
        assert_eq!(u32_bei(&hwf.bytes, 8), 48_000);
        assert_eq!(u32_bei(&hwf.bytes, 12), 512);
        assert_eq!(u32_bei(&hwf.bytes, 16), 2);
        assert_eq!(u64_bei(&hwf.bytes, 20), 900);
        assert_eq!(
            &hwf.bytes[HWF_KOPF_BYTES..],
            &[255, 11, 22, 33, 129, 44, 55, 66],
            "Peak kommt aus allen vier Min/Max-Werten; Farbe bleibt bytegleich"
        );
    }

    #[test]
    fn hwp_zu_hwf_weist_teilfenster_und_fehlende_farben_ab() {
        let farbspalte = vec![0, 1, 0, 1, 0, 0, 1, 2, 3];
        let teil = hwp_testdaten(HWP_FLAG_FARBE, 512, 512, std::slice::from_ref(&farbspalte));
        assert!(matches!(
            hwp_gesamt_in_hwf(&teil, 512),
            Err(Fensterfehler::UngueltigePyramide)
        ));

        let zu_kurz = hwp_testdaten(HWP_FLAG_FARBE, 512, 0, &[farbspalte]);
        assert!(matches!(
            hwp_gesamt_in_hwf(&zu_kurz, 513),
            Err(Fensterfehler::UngueltigePyramide)
        ));

        let ohne_farbe = hwp_testdaten(0, 512, 0, &[vec![0; 6]]);
        assert!(matches!(
            hwp_gesamt_in_hwf(&ohne_farbe, 500),
            Err(Fensterfehler::UngueltigePyramide)
        ));
    }

    #[test]
    fn hwf_gesamtwelle_haelt_spaltenlimit_und_transienten() {
        let spalte = |peak: i8, tief: u8, mitte: u8, hoch: u8| {
            vec![peak as u8, 0, 0, 0, 0, 0, tief, mitte, hoch]
        };
        let hwp = hwp_testdaten(
            HWP_FLAG_FARBE,
            512,
            0,
            &[
                spalte(10, 1, 2, 3),
                spalte(-50, 7, 4, 5),
                spalte(20, 2, 8, 9),
                spalte(-127, 10, 3, 4),
                spalte(30, 11, 12, 13),
            ],
        );
        let mut nie = || false;
        let hwf = hwp_gesamt_in_hwf_begrenzt(&hwp, 2_500, 2, &mut nie).unwrap();

        assert_eq!(hwf.stride, 1_536);
        assert_eq!(hwf.buckets, 2);
        assert_eq!(u32_bei(&hwf.bytes, 12), 1_536);
        assert_eq!(u32_bei(&hwf.bytes, 16), 2);
        assert_eq!(
            &hwf.bytes[HWF_KOPF_BYTES..],
            &[100, 7, 8, 9, 255, 11, 12, 13]
        );

        let mut sofort = || true;
        assert!(matches!(
            hwp_gesamt_in_hwf_begrenzt(&hwp, 2_500, 2, &mut sofort),
            Err(Fensterfehler::Abgebrochen)
        ));
    }

    #[test]
    fn samplefenster_am_ende_dekodiert_nur_den_verlangten_bereich() {
        let datei = wav(160_000, 8_000);
        let mut nie = || false;
        let bytes = samples_fenster(&datei.0, 159_900, 50, &mut nie).unwrap();
        assert_eq!(&bytes[..4], b"HWS1");
        assert_eq!(u32_bei(&bytes, 8), 8_000);
        assert_eq!(u32_bei(&bytes, 16), 50);
        assert_eq!(u64_bei(&bytes, 20), 159_900);
        assert_eq!(bytes.len(), 32 + 50 * 4);
        assert_eq!(&bytes[32..34], &bytes[34..36], "Mono wird gedoppelt");
    }

    #[test]
    fn lange_quelle_wird_in_mehrere_fest_begrenzte_fenster_zerlegt() {
        let datei = wav(560_000, 8_000); // 70 Sekunden, aber nur 1,1 MiB Fixture.
        let mut nie = || false;
        let ergebnis = pyramiden_ausschnitt(
            &datei.0,
            Pyramidenanfrage {
                von_s: 0.0,
                bis_s: 70.0,
                spalten: 1_000,
                mit_farbe: true,
                mit_onsets: true,
            },
            &mut nie,
        )
        .unwrap();
        assert_eq!(&ergebnis.bytes[..4], b"HWP1");
        assert!(ergebnis.teilfenster >= 2, "Langquelle muss geteilt werden");
        assert!(
            ergebnis.groesstes_pcm_fenster <= PCM_FENSTER_FRAMES_MAX * 2 * size_of::<f32>() as u64
        );
        assert!(ergebnis.bytes.len() as u64 <= WELLEN_ERGEBNIS_MAX_BYTES);
    }

    #[test]
    fn krummer_ausschnitt_kippt_nicht_auf_die_groebere_stufe() {
        let datei = wav(192_000, 48_000);
        let mut nie = || false;
        let anfrage = |von_s, bis_s| Pyramidenanfrage {
            von_s,
            bis_s,
            spalten: 128,
            mit_farbe: true,
            mit_onsets: true,
        };
        let ergebnis = pyramiden_ausschnitt(&datei.0, anfrage(3.0, 3.5), &mut nie).unwrap();
        assert_eq!(u32_bei(&ergebnis.bytes, 12), 512, "Stufe");
        assert_eq!(u32_bei(&ergebnis.bytes, 16), 48, "Spalten");
        assert_eq!(u64_bei(&ergebnis.bytes, 20), 143_872, "erster Frame");
        assert_eq!(ergebnis.teilfenster, 1);
        for (von, bis) in [
            (2.9, 3.4),
            (3.1, 3.6),
            (2.500042, 3.000042),
            (3.500042, 4.000042),
        ] {
            assert!(
                pyramiden_ausschnitt(&datei.0, anfrage(von, bis), &mut nie).is_ok(),
                "{von}..{bis}"
            );
        }
    }

    #[test]
    fn kurzes_fenster_bleibt_bytekompatibel_zum_bisherigen_http_vertrag() {
        let datei = wav(48_000, 8_000);
        let voll = crate::decode::lade(&datei.0).expect("Referenzdecode");

        let erwartet_samples = Samples::aus(&voll).fenster(123, 456);
        let mut nie = || false;
        let neu_samples = samples_fenster(&datei.0, 123, 456, &mut nie).unwrap();
        assert_eq!(
            neu_samples, erwartet_samples,
            "HWS1 muss bytegleich bleiben"
        );

        let erwartet_pyramide = Pyramide::rechne(&voll)
            .ausschnitt(0.0, 6.0, 1_000)
            .nach_bytes(true, true);
        let mut nie = || false;
        let neu_pyramide = pyramiden_ausschnitt(
            &datei.0,
            Pyramidenanfrage {
                von_s: 0.0,
                bis_s: 6.0,
                spalten: 1_000,
                mit_farbe: true,
                mit_onsets: true,
            },
            &mut nie,
        )
        .unwrap();
        assert_eq!(
            neu_pyramide.bytes, erwartet_pyramide,
            "ein einzelnes Analysefenster muss HWP1 bytegleich liefern"
        );
    }

    #[test]
    fn abbruch_wird_zwischen_decoderpaketen_beobachtet() {
        let datei = wav(160_000, 8_000);
        let aufrufe = AtomicUsize::new(0);
        let mut abbrechen = || aufrufe.fetch_add(1, Ordering::Relaxed) >= 3;
        let fehler = pcm_fenster(&datei.0, 0, 100_000, &mut abbrechen).unwrap_err();
        assert!(matches!(fehler, Fensterfehler::Abgebrochen));
        assert!(aufrufe.load(Ordering::Relaxed) >= 4);
    }

    // ── Ein Analysefenster irgendwo in der Quelle

    #[test]
    fn ein_analysefenster_mitten_in_der_quelle_ist_der_ausschnitt_des_ganzen() {
        // 20 s bei 8 kHz; die Testwelle ist eine Saege mit Periode 20.000.
        //
        // Der Anfang ist mit Absicht krumm (100.123).
        const AB: usize = 100_123;
        let datei = wav(160_000, 8_000);
        let mut nie = || false;
        let ganz = analyse_fenster(&datei.0, 160_000, &mut nie).unwrap();
        assert_eq!(ganz.frames(), 160_000);

        let mitte = analyse_fenster_ab(&datei.0, AB as u64, 5_000, &mut nie).unwrap();
        assert_eq!(mitte.frames(), 5_000);
        assert_eq!(mitte.abtastrate(), 8_000);
        for i in 0..5_000 {
            assert_eq!(mitte.frame(i), ganz.frame(AB + i), "Frame {i}");
        }
        // Kontrolle: Ein Fenster, das nicht verschoben waere, truege die
        // Frames 0..5000 - und die sind andere.
        assert_ne!(mitte.frame(0), ganz.frame(0));

        let alt = analyse_fenster(&datei.0, 4_096, &mut nie).unwrap();
        let neu = analyse_fenster_ab(&datei.0, 0, 4_096, &mut nie).unwrap();
        assert_eq!(neu.frames(), alt.frames());
        for i in 0..alt.frames() {
            assert_eq!(neu.frame(i), alt.frame(i));
        }

        // Am Ende gibt es nur, was da ist - und dahinter nichts.
        let ende = analyse_fenster_ab(&datei.0, 159_000, 5_000, &mut nie).unwrap();
        assert_eq!(ende.frames(), 1_000);
        assert_eq!(ende.frame(999), ganz.frame(159_999));
        let dahinter = analyse_fenster_ab(&datei.0, 200_000, 5_000, &mut nie).unwrap();
        assert_eq!(dahinter.frames(), 0);
    }

    fn bereich_von_frueher(
        von_s: Option<f64>,
        bis_s: Option<f64>,
        rate: u32,
        frames: Option<u64>,
    ) -> (u64, u64) {
        let grenze = ANALYSE_FENSTER_FRAMES_MAX;
        let in_frames = |s: Option<f64>, vorgabe: u64| -> u64 {
            s.filter(|x| x.is_finite() && *x >= 0.0)
                .map_or(vorgabe, |x| (x * f64::from(rate)).round() as u64)
        };
        let gesamt = frames.map_or(grenze, |f| f.min(grenze));
        let von = in_frames(von_s, 0).min(gesamt);
        let bis = in_frames(bis_s, gesamt).clamp(von, gesamt);
        (von, bis)
    }

    #[test]
    fn der_bereich_in_den_ersten_neunzig_sekunden_ist_der_von_frueher() {
        // Sechs Minuten bei 48 kHz, eine kurze Datei und eine ohne Laenge.
        for (rate, frames) in [
            (48_000_u32, Some(360 * 48_000_u64)),
            (44_100, Some(20 * 44_100)),
            (48_000, None),
        ] {
            let vorlauf = analyse_vorlauf_frames(rate);
            for (von_s, bis_s) in [
                (None, None),
                (Some(0.0), None),
                (None, Some(12.5)),
                (Some(3.0), Some(7.25)),
                (Some(10.0), Some(90.0)),
                (Some(0.2), Some(90.0)),
                (Some(7.0), Some(3.0)),
                (Some(f64::NAN), Some(f64::INFINITY)),
                (Some(-4.0), Some(-1.0)),
            ] {
                let neu = analysebereich(
                    von_s,
                    bis_s,
                    rate,
                    frames,
                    ANALYSE_FENSTER_FRAMES_MAX,
                    vorlauf,
                );
                let alt = bereich_von_frueher(von_s, bis_s, rate, frames);
                assert_eq!(
                    (neu.von, neu.bis),
                    alt,
                    "{von_s:?}..{bis_s:?} bei {rate} Hz, {frames:?} Frames"
                );
                assert!(neu.dekodiert_ab <= neu.von);
                assert!(neu.dekodierte_frames() <= ANALYSE_FENSTER_FRAMES_MAX);
            }
            // Ohne Angabe wird am Dateianfang gelesen, ohne Vorlauf.
            let ohne = analysebereich(
                None,
                None,
                rate,
                frames,
                ANALYSE_FENSTER_FRAMES_MAX,
                vorlauf,
            );
            assert_eq!(ohne.dekodiert_ab, 0);
            assert!(ohne.am_dateianfang());
            assert_eq!(ohne.vorlauf(), 0);
        }
    }

    #[test]
    fn ein_bereich_hinter_dem_fenster_bleibt_wo_er_verlangt_wurde() {
        let rate = 48_000_u32;
        let frames = Some(360 * 48_000_u64);
        let vorlauf = analyse_vorlauf_frames(rate);
        assert_eq!(vorlauf, 24_000);
        // 3:10 bis 3:20 in sechs Minuten.
        let b = analysebereich(
            Some(190.0),
            Some(200.0),
            rate,
            frames,
            ANALYSE_FENSTER_FRAMES_MAX,
            vorlauf,
        );
        assert_eq!((b.von, b.bis), (190 * 48_000, 200 * 48_000));
        assert_eq!(
            bereich_von_frueher(Some(190.0), Some(200.0), rate, frames),
            (4_320_000, 4_320_000)
        );
        // Vorlauf: eine halbe Sekunde davor, auf 512 abgerundet.
        assert_eq!(b.dekodiert_ab, (190 * 48_000 - 24_000) / 512 * 512);
        assert_eq!(b.dekodiert_ab % 512, 0);
        assert!(!b.am_dateianfang());
        assert!((24_000..24_000 + 512).contains(&b.vorlauf()));

        // Zu lang verlangt: Der Anfang bleibt, das Ende rueckt heran - und
        // gelesen wird nie mehr als das Fenster.
        let lang = analysebereich(
            Some(100.0),
            None,
            rate,
            frames,
            ANALYSE_FENSTER_FRAMES_MAX,
            vorlauf,
        );
        assert_eq!(lang.von, 100 * 48_000);
        assert_eq!(lang.dekodierte_frames(), ANALYSE_FENSTER_FRAMES_MAX);
        assert!(lang.bis < 360 * 48_000);
        // Eine engere Laengengrenze (Noten: 60 s) gilt ab `von`.
        let noten = analysebereich(Some(100.0), None, rate, frames, 60 * 48_000, vorlauf);
        assert_eq!((noten.von, noten.bis), (100 * 48_000, 160 * 48_000));
        // Hinter dem Dateiende ist der Bereich leer und steht am Ende.
        let dahinter = analysebereich(
            Some(400.0),
            Some(410.0),
            rate,
            frames,
            ANALYSE_FENSTER_FRAMES_MAX,
            vorlauf,
        );
        assert_eq!((dahinter.von, dahinter.bis), (360 * 48_000, 360 * 48_000));
        // Ohne Vorlauf beginnt das Lesen genau am Bereich.
        let knapp = analysebereich(Some(190.0), Some(200.0), rate, frames, u64::MAX, 0);
        assert_eq!(knapp.dekodiert_ab, knapp.von);
    }

    #[test]
    fn testdatei_ist_echt_seekbar() {
        let datei = wav(8_000, 8_000);
        let mut roh = File::open(&datei.0).unwrap();
        assert!(roh.seek(SeekFrom::End(-2)).unwrap() > 44);
    }
    #[cfg(windows)]
    #[test]
    fn gehaltene_fenster_lesen_kopf_pcm_samples_und_pyramide_aus_derselben_generation() {
        use crate::ressourcen::quellanker::Quellenhaltung;
        let datei = wav(48_000, 8_000);
        let mut nie = || false;
        let original_meta = metadaten(&datei.0).unwrap();
        let original_pcm = analyse_fenster(&datei.0, 4096, &mut nie).unwrap();
        let original_samples = samples_fenster(&datei.0, 32, 128, &mut nie).unwrap();
        let wunsch = Pyramidenanfrage {
            von_s: 0.0,
            bis_s: 0.1,
            spalten: 32,
            mit_farbe: true,
            mit_onsets: true,
        };
        let original_welle = pyramiden_ausschnitt(&datei.0, wunsch, &mut nie)
            .unwrap()
            .bytes;
        let haltung = Quellenhaltung::nehmen(&datei.0, &mut nie).unwrap();
        let ersatz = datei.0.with_extension("ersatz.wav");
        let mut b = std::fs::read(&datei.0).unwrap();
        b[24..28].copy_from_slice(&16_000_u32.to_le_bytes());
        b[28..32].copy_from_slice(&32_000_u32.to_le_bytes());
        for sample in b[44..].as_chunks_mut::<2>().0 {
            sample.copy_from_slice(&12_000_i16.to_le_bytes());
        }
        std::fs::write(&ersatz, b).unwrap();
        std::fs::rename(&ersatz, &datei.0).expect("FILE_SHARE_DELETE erlaubt Namensaustausch");
        let meta = metadaten(&haltung).unwrap();
        assert_eq!(meta.abtastrate, original_meta.abtastrate);
        assert_eq!(meta.frames, original_meta.frames);
        assert_ne!(meta.abtastrate, metadaten(&datei.0).unwrap().abtastrate);
        let pcm = analyse_fenster(&haltung, 4096, &mut nie).unwrap();
        assert_eq!(pcm.frames(), original_pcm.frames());
        for frame in 0..pcm.frames() {
            assert_eq!(pcm.frame(frame), original_pcm.frame(frame));
        }
        assert_eq!(
            samples_fenster(&haltung, 32, 128, &mut nie).unwrap(),
            original_samples
        );
        assert_ne!(
            samples_fenster(&datei.0, 32, 128, &mut nie).unwrap(),
            original_samples
        );
        assert_eq!(
            pyramiden_ausschnitt(&haltung, wunsch, &mut nie)
                .unwrap()
                .bytes,
            original_welle
        );
        assert!(matches!(
            analyse_fenster(&haltung, 4096, &mut || true),
            Err(Fensterfehler::Abgebrochen)
        ));
    }

    /// Deckwelle und Schnitt fragen dieselbe Quelle mit verschiedenen Anfangsframes; ihre
    /// Teilfenster liegen darum an verschiedenen Stellen. Mit 0,5 s Kontext je Seite muessen
    /// die Zeilen (Spitzen und Farben) im gemeinsamen Bereich trotzdem Byte fuer Byte gleich
    /// sein - sonst saehe dieselbe Stelle im Deck anders aus als im Schnitt.
    #[test]
    fn farben_haengen_nicht_an_der_fenstergrenze() {
        let frames = 1_500_000u32;
        let datei = wav(frames, 48_000);
        let mut nie = || false;
        let je_zeile = hwp_bytes_pro_spalte(true, false);
        let ganz = pyramiden_ausschnitt(
            &datei.0,
            Pyramidenanfrage {
                von_s: 0.0,
                bis_s: f64::from(frames) / 48_000.0,
                spalten: frames.div_ceil(64),
                mit_farbe: true,
                mit_onsets: false,
            },
            &mut nie,
        )
        .unwrap();
        let teil = pyramiden_ausschnitt(
            &datei.0,
            Pyramidenanfrage {
                von_s: 7.3,
                bis_s: 20.0,
                spalten: 10_000,
                mit_farbe: true,
                mit_onsets: false,
            },
            &mut nie,
        )
        .unwrap();
        assert_eq!(u32_bei(&ganz.bytes, 12), 64, "Stufe des Ganzen");
        assert_eq!(u32_bei(&teil.bytes, 12), 64, "Stufe des Teils");
        assert!(ganz.teilfenster >= 3, "das Ganze ist geteilt");
        assert!(teil.teilfenster >= 1);
        let start = usize::try_from(u64_bei(&teil.bytes, 20) / 64).unwrap();
        assert_ne!(start % (524_288 / 64), 0, "die Fenster beginnen woanders");
        let zeilen = usize::try_from(u32_bei(&teil.bytes, 16)).unwrap();
        let a = &ganz.bytes[32 + start * je_zeile..32 + (start + zeilen) * je_zeile];
        let b = &teil.bytes[32..32 + zeilen * je_zeile];
        let verschieden = a.iter().zip(b).filter(|(x, y)| x != y).count();
        assert_eq!(
            verschieden,
            0,
            "{verschieden} von {} Bytes haengen an der Fenstergrenze",
            a.len()
        );
        // Kontrolle des Vergleichs: um eine Zeile verschoben ist er nicht gleich.
        let c = &ganz.bytes[32 + (start + 1) * je_zeile..32 + (start + 1 + zeilen) * je_zeile];
        assert!(
            c.iter().zip(b).any(|(x, y)| x != y),
            "der Vergleich sieht keine Verschiebung"
        );
    }
}
