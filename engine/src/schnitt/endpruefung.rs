//! Strenge, blockweise Dateiprüfung im Exportworker. Kein Wiedergabe-Decoder: Kein
//! Paketfehler, Parameterwechsel oder Teilstrom wird als Erfolg übernommen.
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom};
use std::path::Path;
use std::sync::{Arc, Mutex};

use serde::{Deserialize, Serialize};
use symphonia::core::codecs::{CodecParameters, audio::AudioDecoderOptions};
use symphonia::core::formats::{FormatOptions, TrackType, probe::Hint};
use symphonia::core::io::{MediaSource, MediaSourceStream, MediaSourceStreamOptions};
use symphonia::core::meta::MetadataOptions;

use crate::audio::truepeak::{TAPS_PRO_PHASE, TruePeak4x};
use crate::ressourcen::inhaltshash::Inhaltshash;

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Endpruefung {
    pub bytes: u64,
    pub frames: u64,
    pub abtastrate: u32,
    pub kanaele: u16,
    /// Vollhash nach dem vorhandenen MUM-Verfahren; keine kryptographische Signatur.
    pub inhalt: String,
    pub sample_peak_dbfs: f64,
    pub true_peak_dbtp: f64,
    pub endstille_frames: u64,
    pub stille_schwelle_dbfs: i16,
    pub ganz_still: bool,
    pub dekodiert: bool,
    /// Stereo- und Kanalidentität der fertigen Datei, aus denselben dekodierten Frames.
    /// Ein Hinweis, keine Bedingung: Dual-Mono ist gültiges Zweikanalaudio.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub stereo: Option<crate::analyze::stereobild::Stereobefund>,
}

impl Endpruefung {
    pub fn dauer_s(&self) -> f64 {
        self.frames as f64 / f64::from(self.abtastrate)
    }

    /// Die Prüfung ohne den abgeleiteten Stereobefund — zum Vergleich einer
    /// gespeicherten Prüfung mit einer neuen. Die Identität der Datei trägt `inhalt`.
    pub fn ohne_befund(&self) -> Self {
        Self {
            stereo: None,
            ..self.clone()
        }
    }

    pub fn erwartet(&self, dauer_s: f64, rate: u32, kanaele: u16) -> Result<(), String> {
        let frames = (dauer_s * f64::from(rate)).round();
        if !dauer_s.is_finite()
            || dauer_s <= 0.0
            || frames < 1.0
            || self.frames != frames as u64
            || self.abtastrate != rate
            || self.kanaele != kanaele
        {
            return Err(format!(
                "Endprüfung: erwartet {frames:.0} Frames, {rate} Hz, {kanaele} Kanäle; gelesen {} Frames, {} Hz, {} Kanäle",
                self.frames, self.abtastrate, self.kanaele
            ));
        }
        Ok(())
    }
}

/// Was der Decoder liest und der Hash schon gesehen hat — geteilt zwischen dem Leser im
/// `MediaSourceStream` und dem Abschluss nach dem letzten Paket.
struct Hashlauf {
    datei: File,
    /// Bis hierher (ausschließlich) sind die Bytes der Datei im Hash, in Dateireihenfolge.
    gehasht: u64,
    hash: Inhaltshash,
}

impl Hashlauf {
    /// Hasht nach dem Dekodieren `[gehasht, bis)` direkt aus der Datei: den noch nicht in
    /// Dateireihenfolge erfassten Rest (etwa INFO hinter den Daten). Vorwärtssprünge der Probe
    /// füllen Lücken erst hier, damit die WAV-Sondierung keinen zweiten PCM-Durchgang erzwingt.
    fn nachlesen(&mut self, bis: u64, abbrechen: &mut dyn FnMut() -> bool) -> io::Result<()> {
        if bis <= self.gehasht {
            return Ok(());
        }
        self.datei.seek(SeekFrom::Start(self.gehasht))?;
        let mut stueck = [0_u8; 64 * 1024];
        while self.gehasht < bis {
            if abbrechen() {
                return Err(io::Error::other("Export abgebrochen"));
            }
            let k =
                usize::try_from(bis - self.gehasht).map_or(stueck.len(), |n| n.min(stueck.len()));
            self.datei.read_exact(&mut stueck[..k])?;
            #[cfg(test)]
            zaehle_gelesen(k);
            self.hash.weiter(&stueck[..k]);
            self.gehasht += k as u64;
        }
        Ok(())
    }
}

/// Ein Lesedurchgang für Hash und Dekodierung. Dieser Leser hasht, was der Decoder ohnehin liest,
/// jedes Byte genau einmal in Dateireihenfolge. Liest der Decoder erneut (ein Rücksprung der
/// Probe), zählt das Byte nicht doppelt.
struct HashQuelle {
    lauf: Arc<Mutex<Hashlauf>>,
    stelle: u64,
    laenge: u64,
}

// Nur Tests: wie viele Bytes die Endprüfung auf diesem Faden aus Dateien gelesen hat.
#[cfg(test)]
thread_local! {
    static GELESEN: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
}

#[cfg(test)]
fn zaehle_gelesen(n: usize) {
    GELESEN.with(|g| g.set(g.get() + n as u64));
}

/// Nur Tests: die auf diesem Faden bisher von Endprüfungen gelesenen Bytes.
#[cfg(test)]
pub(crate) fn gelesene_bytes() -> u64 {
    GELESEN.with(std::cell::Cell::get)
}

impl Read for HashQuelle {
    fn read(&mut self, puffer: &mut [u8]) -> io::Result<usize> {
        let mut lauf = self
            .lauf
            .lock()
            .map_err(|_| io::Error::other("Endprüfung: Hashzustand nach Panik gesperrt"))?;
        // WAV sondiert auch den Dateischluss und springt danach zu den Audiodaten zurück. Eine
        // Lücke hier sofort zu hashen würde das gesamte PCM vor dem Decoder lesen.
        lauf.datei.seek(SeekFrom::Start(self.stelle))?;
        let n = lauf.datei.read(puffer)?;
        #[cfg(test)]
        zaehle_gelesen(n);
        let von = self.stelle;
        self.stelle += n as u64;
        let ende = self.stelle.min(self.laenge);
        if ende > lauf.gehasht && lauf.gehasht >= von {
            let ab = usize::try_from(lauf.gehasht - von).map_err(io::Error::other)?;
            let bis = usize::try_from(ende - von).map_err(io::Error::other)?;
            lauf.hash.weiter(&puffer[ab..bis]);
            lauf.gehasht = ende;
        }
        Ok(n)
    }
}

impl Seek for HashQuelle {
    fn seek(&mut self, ziel: SeekFrom) -> io::Result<u64> {
        let neu = match ziel {
            SeekFrom::Start(stelle) => Some(stelle),
            SeekFrom::End(abstand) => self.laenge.checked_add_signed(abstand),
            SeekFrom::Current(abstand) => self.stelle.checked_add_signed(abstand),
        }
        .ok_or_else(|| io::Error::new(io::ErrorKind::InvalidInput, "Seek vor den Dateianfang"))?;
        self.stelle = neu;
        Ok(neu)
    }
}

impl MediaSource for HashQuelle {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.laenge)
    }
}

/// Der Speicher wächst nur bis zur Paketgröße (höchstens 8 MiB PCM), nie mit der Dauer.
/// `hinweis` trägt die echte Endung, auch wenn `pfad` eine eigene Export-Tempdatei ist.
/// Der Exportvertrag: höchstens zwei Kanäle.
pub fn pruefe(
    pfad: &Path,
    hinweis: &Path,
    abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Endpruefung, String> {
    pruefe_bis_kanaele(pfad, hinweis, 2, abbrechen)
}

/// Dieselbe Prüfung für Dateien mit bis zu `kanaele_max` Kanälen: Eine Aufnahme vom
/// Mehrkanal-Eingang ist keine kaputte Datei. Der Spitzenwert gilt über alle Kanäle, je Kanalpaar
/// ein True-Peak-Filter.
pub(crate) fn pruefe_bis_kanaele(
    pfad: &Path,
    hinweis: &Path,
    kanaele_max: usize,
    abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Endpruefung, String> {
    let kanaele_max = kanaele_max.max(2);
    let mut optionen = OpenOptions::new();
    optionen.read(true);
    #[cfg(windows)]
    {
        use std::os::windows::fs::OpenOptionsExt;
        // Ein stabiler Inhalt während Hash und Dekodierung: weder Schreiben noch Ersetzen.
        optionen.share_mode(1);
    }
    let datei = optionen.open(pfad).map_err(|e| e.to_string())?;
    let bytes = datei.metadata().map_err(|e| e.to_string())?.len();
    if abbrechen() {
        return Err("Export abgebrochen".into());
    }
    let lauf = Arc::new(Mutex::new(Hashlauf {
        datei,
        gehasht: 0,
        hash: Inhaltshash::neu(),
    }));
    let quelle = MediaSourceStream::new(
        Box::new(HashQuelle {
            lauf: Arc::clone(&lauf),
            stelle: 0,
            laenge: bytes,
        }),
        MediaSourceStreamOptions::default(),
    );
    let mut hint = Hint::new();
    let mp3 = hinweis
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("mp3"));
    if let Some(e) = hinweis.extension().and_then(|e| e.to_str()) {
        hint.with_extension(e);
    }
    let mut leser = symphonia::default::get_probe()
        .probe(
            &hint,
            quelle,
            FormatOptions::default(),
            MetadataOptions::default(),
        )
        .map_err(|e| format!("Endprüfung: Formatfehler: {e}"))?;
    let spur = leser
        .default_track(TrackType::Audio)
        .ok_or("Endprüfung: keine Audiospur")?;
    let spur_id = spur.id;
    let kopf_frames = spur.num_frames;
    let start = spur.start_ts;
    let zeitbasis = spur.time_base;
    let Some(CodecParameters::Audio(parameter)) = spur.codec_params.clone() else {
        return Err("Endprüfung: keine Audioparameter".into());
    };
    let mut optionen = AudioDecoderOptions::default();
    optionen.verify = true;
    // Symphonias Gapless-Trim erhält die musikalische MP3-Dauer.
    optionen.gapless = true;
    let mut decoder = symphonia::default::get_codecs()
        .make_audio_decoder(&parameter, &optionen)
        .map_err(|e| format!("Endprüfung: Decoder: {e}"))?;
    let mut pcm = Vec::<f32>::new();
    let (mut frames, mut rate, mut kanaele, mut stille) = (0_u64, 0_u32, 0_u16, 0_u64);
    // Je Kanalpaar ein Filter; angelegt beim ersten Paket, wenn die Kanalzahl feststeht.
    let mut peaks: Vec<TruePeak4x> = Vec::new();
    // Stereo- und Kanalidentität: nur für Mono und Stereo gemessen — eine Mehrkanalaufnahme
    // hat kein einzelnes Stereobild.
    let mut stereo = crate::audio::dsp::StereoMessung::default();
    let mut ganz_still = true;
    loop {
        if abbrechen() {
            return Err("Export abgebrochen".into());
        }
        let Some(paket) = leser
            .next_packet()
            .map_err(|e| format!("Endprüfung: Lesefehler: {e}"))?
        else {
            break;
        };
        if paket.track_id != spur_id {
            continue;
        }
        let block = decoder
            .decode(&paket)
            .map_err(|e| format!("Endprüfung: Dekodierfehler: {e}"))?;
        let r = block.spec().rate();
        let k = block.spec().channels().count();
        if r == 0
            || !(1..=kanaele_max).contains(&k)
            || (rate != 0 && (rate != r || usize::from(kanaele) != k))
        {
            return Err(if kanaele_max == 2 {
                "Endprüfung: ungültige oder wechselnde Rate/Kanalzahl (nur Mono/Stereo)".into()
            } else {
                format!(
                    "Endprüfung: ungültige oder wechselnde Rate/Kanalzahl (höchstens {kanaele_max} Kanäle)"
                )
            });
        }
        rate = r;
        kanaele = k as u16;
        if peaks.is_empty() {
            peaks.resize_with(k.div_ceil(2), TruePeak4x::default);
        }
        if !mp3 && let Some(tb) = zeitbasis {
            let versatz = paket.pts.get().saturating_sub(start.get());
            let position = tb
                .calc_time(symphonia::core::units::Timestamp::new(versatz))
                .ok_or("Endprüfung: ungültige Paketzeit")?;
            let position = (position.as_secs_f64() * f64::from(rate)).round() as u64;
            if position != frames {
                return Err("Endprüfung: Lücke oder Überlappung im Dateistrom".into());
            }
        }
        let n = block.samples_interleaved();
        if n > 2 * 1024 * 1024 || !n.is_multiple_of(k) {
            return Err("Endprüfung: ungültige Paketgröße".into());
        }
        if pcm.len() < n {
            pcm.try_reserve(n - pcm.len())
                .map_err(|_| "Endprüfung: kein Paketspeicher")?;
            pcm.resize(n, 0.0);
        }
        block.copy_to_slice_interleaved(&mut pcm[..n]);
        for (index, frame) in pcm[..n].chunks_exact(k).enumerate() {
            if index.is_multiple_of(4096) && abbrechen() {
                return Err("Export abgebrochen".into());
            }
            if frame.iter().any(|s| !s.is_finite()) {
                return Err("Endprüfung: NaN oder unendliches Sample".into());
            }
            let ist_still = frame.iter().all(|s| s.abs() <= 0.00001);
            stille = if ist_still { stille + 1 } else { 0 };
            ganz_still &= ist_still;
            // Mono: zweimal derselbe Kanal; Stereo: links und rechts. Darüber Paare, ein
            // ungerader letzter Kanal gegen sich selbst.
            for (paar, peak) in peaks.iter_mut().enumerate() {
                peak.schritt(frame[2 * paar], frame[(2 * paar + 1).min(k - 1)]);
            }
            if k <= 2 {
                stereo.nimm(frame[0], frame[k - 1]);
            }
        }
        frames += (n / k) as u64;
    }
    if decoder.finalize().verify_ok == Some(false) {
        return Err("Endprüfung: Codec-Prüfsumme falsch".into());
    }
    if frames == 0 || rate == 0 {
        return Err("Endprüfung: kein dekodierter Ton".into());
    }
    // MP3-Containerzahlen können Schätzungen sein; dort prüft die Familie gegen die Masterdauer.
    if !mp3 && kopf_frames.is_some_and(|soll| soll != frames) {
        return Err(format!(
            "Endprüfung: gekürzt, {frames} statt {kopf_frames:?} Frames"
        ));
    }
    let (mut sample_peak, mut true_peak) = (0.0_f64, 0.0_f64);
    for peak in &mut peaks {
        peak.stille(TAPS_PRO_PHASE);
        let werte = peak.auslesen();
        sample_peak = sample_peak
            .max(werte.sample_peak[0])
            .max(werte.sample_peak[1]);
        true_peak = true_peak.max(werte.true_peak[0]).max(werte.true_peak[1]);
    }
    // Was der Decoder nicht gelesen hat (Chunks hinter den Daten), gehört trotzdem zum Vollhash.
    drop(leser);
    let hash = {
        let mut lauf = lauf
            .lock()
            .map_err(|_| "Endprüfung: Hashzustand nach Panik gesperrt".to_string())?;
        if let Err(e) = lauf.nachlesen(bytes, abbrechen) {
            return Err(if abbrechen() {
                "Export abgebrochen".into()
            } else {
                format!("Endprüfung: Lesefehler: {e}")
            });
        }
        std::mem::take(&mut lauf.hash).fertig()
    };
    let mut befund = crate::analyze::stereobild::befund(&stereo.stand());
    if kanaele == 1 {
        befund.kanalbild = crate::analyze::stereobild::Kanalbild::EinKanal;
    }
    Ok(Endpruefung {
        bytes,
        frames,
        abtastrate: rate,
        kanaele,
        inhalt: format!("hades-mum128-v1:{hash:032x}"),
        sample_peak_dbfs: crate::analyze::lautheit::db_aus_linear(sample_peak),
        true_peak_dbtp: crate::analyze::lautheit::db_aus_linear(true_peak),
        endstille_frames: stille,
        stille_schwelle_dbfs: -100,
        ganz_still,
        dekodiert: true,
        stereo: (kanaele <= 2).then_some(befund),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn wav(p: &Path, pcm: &[f32]) {
        let mut w = crate::aufnahme::WavSchreiber::neu(p, 48_000, 2).unwrap();
        w.schreibe(pcm).unwrap();
        w.sichere().unwrap();
    }

    #[test]
    fn endpruefung_zaehlt_ton_und_endstille_ohne_den_inhalt_zu_aendern() {
        let o = crate::testordner::Testordner::neu("endpruefung-ton");
        let p = o.join("master.wav");
        let mut pcm = [0.25, -0.5].repeat(480);
        pcm.extend(vec![0.0; 960]);
        wav(&p, &pcm);
        let vorher = std::fs::read(&p).unwrap();
        let b = pruefe(&p, &p, &mut || false).unwrap();
        assert_eq!(
            (b.frames, b.abtastrate, b.kanaele, b.endstille_frames),
            (960, 48_000, 2, 480)
        );
        assert!(!b.ganz_still);
        assert!((b.sample_peak_dbfs + 6.0206).abs() < 0.001);
        assert!(b.true_peak_dbtp >= b.sample_peak_dbfs);
        b.erwartet(0.02, 48_000, 2).unwrap();
        assert_eq!(std::fs::read(p).unwrap(), vorher);
    }

    #[test]
    fn endpruefung_weist_trunkierung_und_verkuerzung_mit_passendem_kopf_ab() {
        let o = crate::testordner::Testordner::neu("endpruefung-kurz");
        let p = o.join("master.wav");
        wav(&p, &[0.25, -0.5].repeat(960));
        let mut bytes = std::fs::read(&p).unwrap();
        bytes.truncate(44 + 480 * 8);
        std::fs::write(&p, &bytes).unwrap();
        assert!(
            pruefe(&p, &p, &mut || false).is_err(),
            "ursprünglicher Kopf kündigt mehr Frames an"
        );
        bytes[4..8].copy_from_slice(&(36_u32 + 480 * 8).to_le_bytes());
        bytes[40..44].copy_from_slice(&(480_u32 * 8).to_le_bytes());
        std::fs::write(&p, &bytes).unwrap();
        let kurz = pruefe(&p, &p, &mut || false).unwrap();
        assert!(
            kurz.erwartet(0.02, 48_000, 2).is_err(),
            "ein passender Dateikopf ersetzt nicht die Export-Solldauer"
        );
        assert!(kurz.erwartet(0.01, 48_000, 2).is_ok());
        assert!(
            kurz.erwartet(481.0 / 48_000.0, 48_000, 2).is_err(),
            "auch ein fehlender Frame ist kein voller Export"
        );
        assert!(kurz.erwartet(0.01, 44_100, 2).is_err());
        assert!(kurz.erwartet(0.01, 48_000, 1).is_err());
    }

    #[test]
    fn endpruefung_akzeptiert_stille_und_ueberpegel_aber_keine_nan_samples() {
        let o = crate::testordner::Testordner::neu("endpruefung-samples");
        let p = o.join("master.wav");
        wav(&p, &[0.0; 960]);
        assert!(pruefe(&p, &p, &mut || false).unwrap().ganz_still);
        wav(&p, &[1.25, -1.25].repeat(480));
        assert!(pruefe(&p, &p, &mut || false).unwrap().sample_peak_dbfs > 0.0);
        let mut bytes = std::fs::read(&p).unwrap();
        bytes[44..48].copy_from_slice(&f32::NAN.to_le_bytes());
        std::fs::write(&p, bytes).unwrap();
        assert!(pruefe(&p, &p, &mut || false).is_err());
    }

    #[test]
    fn endpruefung_flac_hat_eine_defekte_gegenprobe() {
        let o = crate::testordner::Testordner::neu("endpruefung-flac");
        let p = o.join("master.flac");
        let mut w = crate::flac::FlacSchreiber::neu(&p, 2, 48_000, 9600).unwrap();
        let pcm: Vec<f32> = (0..9600).map(|n| (n as f32 * 0.03).sin() * 0.5).collect();
        w.schreibe(&pcm).unwrap();
        w.sichere().unwrap();
        assert_eq!(pruefe(&p, &p, &mut || false).unwrap().frames, 4800);
        let bytes = std::fs::read(&p).unwrap();
        std::fs::write(&p, &bytes[..bytes.len() / 2]).unwrap();
        assert!(pruefe(&p, &p, &mut || false).is_err());
    }

    /// Die Endprüfung benennt die Kanalidentität der fertigen Datei — Dual-Mono, ein
    /// Kanal, echte Breite.
    #[test]
    fn endpruefung_benennt_dual_mono_ein_kanal_und_echte_breite() {
        use crate::analyze::stereobild::Kanalbild;
        let o = crate::testordner::Testordner::neu("endpruefung-stereobild");
        let p = o.join("mix.wav");
        let mono: Vec<f32> = (0..4800)
            .flat_map(|n| {
                let x = (n as f32 * 0.05).sin() * 0.3;
                [x, x]
            })
            .collect();
        wav(&p, &mono);
        let dual = pruefe(&p, &p, &mut || false).unwrap();
        assert_eq!(dual.stereo.unwrap().kanalbild, Kanalbild::DualMono);
        assert_eq!(dual.stereo.unwrap().seite_db, None);

        let breit: Vec<f32> = (0..4800)
            .flat_map(|n| {
                [
                    (n as f32 * 0.05).sin() * 0.3,
                    (n as f32 * 0.071).sin() * 0.3,
                ]
            })
            .collect();
        wav(&p, &breit);
        let stereo = pruefe(&p, &p, &mut || false).unwrap();
        assert_eq!(stereo.stereo.unwrap().kanalbild, Kanalbild::Stereo);

        let einzeln = o.join("mono.wav");
        {
            // Der Schreiber hält die Datei bis zu seinem Ende; die Prüfung
            // öffnet ohne Schreibfreigabe — also erst schliessen.
            let mut w = crate::aufnahme::WavSchreiber::neu(&einzeln, 48_000, 1).unwrap();
            w.schreibe(&mono[..4800]).unwrap();
            w.sichere().unwrap();
        }
        let ein = pruefe(&einzeln, &einzeln, &mut || false).unwrap();
        assert_eq!(ein.kanaele, 1);
        assert_eq!(ein.stereo.unwrap().kanalbild, Kanalbild::EinKanal);

        let mut alt = serde_json::to_value(&dual).unwrap();
        assert_eq!(alt["stereo"]["kanalbild"], "dualMono");
        alt.as_object_mut().unwrap().remove("stereo");
        let alt: Endpruefung = serde_json::from_value(alt).unwrap();
        assert_eq!(alt.stereo, None);
        assert_ne!(alt, dual, "der Befund ist Teil der Prüfung");
        assert_eq!(alt.ohne_befund(), dual.ohne_befund());
    }

    /// Der Hash ist derselbe MUM-Vollhash über alle Bytes — auch über einen INFO-Chunk hinter den
    /// Daten, den der Decoder nie liest —, und gelesen wird höchstens die Datei plus der Vorlauf
    /// der Probe, nicht zweimal.
    #[test]
    fn endpruefung_liest_die_datei_einmal_und_hasht_alle_bytes() {
        let o = crate::testordner::Testordner::neu("endpruefung-ein-durchgang");
        let p = o.join("master.wav");
        let pcm: Vec<f32> = (0..400_000)
            .map(|n| (n as f32 * 0.0137).sin() * 0.4)
            .collect();
        wav(&p, &pcm);
        super::super::exportinfo::ergaenze(&p, "Prüfung").unwrap();
        let alles = std::fs::read(&p).unwrap();
        let mut erwartet = Inhaltshash::neu();
        erwartet.weiter(&alles);
        let erwartet = format!("hades-mum128-v1:{:032x}", erwartet.fertig());
        GELESEN.with(|g| g.set(0));
        let b = pruefe(&p, &p, &mut || false).unwrap();
        let gelesen = GELESEN.with(std::cell::Cell::get);
        assert_eq!(b.inhalt, erwartet, "Vollhash samt INFO-Chunk");
        assert_eq!(b.bytes, alles.len() as u64);
        assert_eq!(b.frames, 200_000);
        assert!(
            gelesen >= alles.len() as u64,
            "jedes Byte gelesen: {gelesen}"
        );
        assert!(
            gelesen <= alles.len() as u64 + 128 * 1024,
            "ein einziger Durchgang: {gelesen} Bytes für {} Bytes Datei",
            alles.len()
        );
        assert!(2 * alles.len() as u64 > alles.len() as u64 + 128 * 1024);
        // Ein verändertes Byte im INFO-Chunk ändert den Hash — der Rest wird wirklich gelesen.
        let mut anders = alles.clone();
        let letzte = anders.len() - 3;
        anders[letzte] ^= 0x20;
        std::fs::write(&p, &anders).unwrap();
        assert_ne!(pruefe(&p, &p, &mut || false).unwrap().inhalt, erwartet);
    }

    #[test]
    fn endpruefung_abbruch_laesst_die_datei_bitgleich() {
        let o = crate::testordner::Testordner::neu("endpruefung-cancel");
        let p = o.join("master.wav");
        wav(&p, &[0.25; 400_000]);
        let vorher = std::fs::read(&p).unwrap();
        let fragen = std::cell::Cell::new(0u32);
        GELESEN.with(|g| g.set(0));
        let e = pruefe(&p, &p, &mut || {
            fragen.set(fragen.get() + 1);
            fragen.get() > 8
        })
        .unwrap_err();
        let gelesen = GELESEN.with(std::cell::Cell::get);
        assert!(e.contains("abgebrochen"), "{e}");
        assert!(
            gelesen > 0,
            "es wurde wirklich gelesen, bevor abgebrochen wurde"
        );
        assert!(
            gelesen < vorher.len() as u64,
            "abgebrochen vor dem Ende: {gelesen} von {}",
            vorher.len()
        );
        assert_eq!(std::fs::read(&p).unwrap(), vorher);
        GELESEN.with(|g| g.set(0));
        pruefe(&p, &p, &mut || false).unwrap();
        assert!(GELESEN.with(std::cell::Cell::get) >= vorher.len() as u64);
    }
}
