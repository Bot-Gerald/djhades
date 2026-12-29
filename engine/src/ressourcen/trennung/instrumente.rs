//! Offline-Vierstemauftrag mit dem bestehenden Paketwriter und Quellgriff.
use crate::{
    analyze::umx,
    ressourcen::{
        quellanker::Quellenhaltung,
        spektrogramm::{Materialherkunft, Materialwahl},
        wellenfenster::{self, Fensterfehler},
    },
};
use std::{
    path::{Path, PathBuf},
    time::Instant,
};

pub const RESULT_BYTES: u64 = 16 * 1024;

/// Das feste Wort im Namen jeder Ergebnisdatei. Ein Aufraeumer erkennt die Art
/// daran ohne Projektwissen: `{quelle}-umxhq-{ziel}-{16 hex}.wav` im Ordner der
/// abgeleiteten Quellen (`trennung::ordner()`).
pub const KIND: &str = "umxhq";

/// Der Name einer Ergebnisdatei.
pub fn file_name(stem: &str, target: &str, name: u64) -> String {
    format!("{stem}-{KIND}-{target}-{name:016x}.wav")
}

/// Ob ein Dateiname die Form einer Ergebnisdatei der Instrumententrennung hat.
pub fn is_stem_name(file: &str) -> bool {
    let Some(base) = file.strip_suffix(".wav") else {
        return false;
    };
    let Some((rest, hex)) = base.rsplit_once('-') else {
        return false;
    };
    if hex.len() != 16
        || !hex
            .bytes()
            .all(|b| b.is_ascii_digit() || (b'a'..=b'f').contains(&b))
    {
        return false;
    }
    let Some((rest, target)) = rest.rsplit_once('-') else {
        return false;
    };
    let Some(source) = rest.strip_suffix(&format!("-{KIND}")) else {
        return false;
    };
    umx::model::TARGETS.contains(&target) && !source.is_empty()
}

/// Entfernt eine Ergebnisdatei, die die Oberflaeche nicht uebernommen hat. Nur
/// Dateien der eigenen Art und nur direkt im Ordner der abgeleiteten Quellen;
/// uebernommene Dateien gehoeren dem Projekt.
pub fn discard(path: &Path) -> Result<u64, String> {
    discard_in(&super::ordner(), path)
}

fn discard_in(folder: &Path, path: &Path) -> Result<u64, String> {
    let name = path
        .file_name()
        .and_then(|n| n.to_str())
        .ok_or("Kein Dateiname")?;
    if !is_stem_name(name) {
        return Err(format!(
            "{name} ist keine Ergebnisdatei der Instrumententrennung"
        ));
    }
    let real = path
        .canonicalize()
        .map_err(|e| format!("{name} ist nicht lesbar: {e}"))?;
    let root = folder
        .canonicalize()
        .map_err(|e| format!("Der Ordner der abgeleiteten Quellen ist nicht lesbar: {e}"))?;
    if real.parent() != Some(root.as_path()) {
        return Err(format!(
            "{name} liegt nicht im Ordner der abgeleiteten Quellen"
        ));
    }
    let bytes = std::fs::metadata(&real).map(|m| m.len()).unwrap_or(0);
    std::fs::remove_file(&real).map_err(|e| format!("{name} nicht entfernbar: {e}"))?;
    Ok(bytes)
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstrumentResult {
    pub anbieter: &'static str,
    pub profil: &'static str,
    pub modell_revision: u32,
    pub stems: Vec<InstrumentFile>,
    pub abtastrate: u32,
    pub frames: u64,
    pub dauer_ms: u64,
    pub arbeit_budget_bytes: u64,
    /// Der gerechnete Spitzenbedarf dieses Fensters — eine Rechnung aus den
    /// Puffergroessen, kein Messwert des Prozesses.
    pub arbeit_bytes: u64,
    pub differenz_db: Option<f64>,
    pub material: Materialherkunft,
    /// Bis zur Uebergabe der HTTP-Antwort gehoeren die Dateien dem Auftrag.
    #[serde(skip)]
    pending_files: Option<PendingFiles>,
}

/// Nur fuer die vier gerade gemeinsam veroeffentlichten, eindeutigen Ziele.
/// Ein verworfener Brokerwert (auch nach dem letzten Abbruchpunkt) raeumt auf.
#[derive(Debug)]
struct PendingFiles {
    paths: [PathBuf; 4],
    keep: bool,
}

impl PendingFiles {
    fn new(paths: [PathBuf; 4]) -> Self {
        Self { paths, keep: false }
    }
}

impl Drop for PendingFiles {
    fn drop(&mut self) {
        if !self.keep {
            for path in &self.paths {
                if let Err(error) = std::fs::remove_file(path)
                    && error.kind() != std::io::ErrorKind::NotFound
                {
                    eprintln!(
                        "UMX-HQ: Ergebnisdatei {} bleibt liegen: {error}",
                        path.display()
                    );
                }
            }
        }
    }
}

#[derive(Debug, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct InstrumentFile {
    pub instrument: &'static str,
    pub pfad: PathBuf,
    pub start_frame: u64,
    pub frames: u64,
}

impl InstrumentResult {
    /// Die Antwort geht an den Verbraucher; gescheiterte Projektuebernahmen
    /// verwirft danach der Client explizit. Undo behaelt sie fuer Redo.
    pub fn keep_files(&mut self) {
        if let Some(mut files) = self.pending_files.take() {
            files.keep = true;
        }
    }

    pub fn resident(&self) -> u64 {
        std::mem::size_of_val(self) as u64
            + self.stems.capacity() as u64 * std::mem::size_of::<InstrumentFile>() as u64
            + self
                .stems
                .iter()
                .map(|stem| stem.pfad.capacity() as u64)
                .sum::<u64>()
            + self.material.resident()
            + self.pending_files.as_ref().map_or(0, |files| {
                files.paths.iter().map(|path| path.capacity() as u64).sum()
            })
    }
}

/// Der Aufrufer hat das ganze Speicherbudget schon beim Broker geliehen.
/// Veraltete Quellen und Cancel scheitern vor dem gemeinsamen Dateicommit.
pub fn write(
    source: &Quellenhaltung,
    source_version: String,
    targets: &[PathBuf; 4],
    directory: &Path,
    choice: Materialwahl,
    cancel: &mut dyn FnMut() -> bool,
) -> Result<InstrumentResult, Fensterfehler> {
    let started = Instant::now();
    let info = wellenfenster::metadaten(source)?;
    if !(8000..=192000).contains(&info.abtastrate) {
        return Err(Fensterfehler::UngueltigeAnfrage);
    }
    let max = umx::MAX_FRAMES.min(u64::from(info.abtastrate) * umx::MAX_SECONDS);
    let range = choice.bereich(info, max)?;
    let buffer =
        wellenfenster::analyse_fenster_ab(source, range.von, range.bis - range.von, cancel)?;
    let frames = buffer.frames();
    let mut material = Materialherkunft::aus(source.into(), info, range, frames as u64, max);
    material.quellen_fassung = Some(source_version);
    let mut pcm = Vec::new();
    pcm.try_reserve_exact(frames * 2)
        .map_err(|_| Fensterfehler::KeinSpeicher {
            bytes: frames as u64 * 8,
        })?;
    for i in 0..frames {
        let (left, right) = buffer.frame(i);
        pcm.extend([left, right]);
    }
    drop(buffer);
    let mut models = umx::model::Models::open(directory, cancel).map_err(model_error)?;
    let stems = umx::separate(&pcm, info.abtastrate, &mut models, cancel).map_err(model_error)?;
    let residual: f64 = pcm
        .iter()
        .enumerate()
        .map(|(i, original)| {
            let sum = ((stems[0][i] + stems[1][i]) + stems[2][i]) + stems[3][i];
            f64::from(*original - sum).powi(2)
        })
        .sum();
    let db = 10.0 * (residual / pcm.len() as f64).log10();
    let mut metadata = InstrumentResult {
        anbieter: "umxhq",
        profil: umx::PROFILE,
        modell_revision: 1,
        stems: umx::model::TARGETS
            .into_iter()
            .zip(targets)
            .map(|(instrument, path)| InstrumentFile {
                instrument,
                pfad: path.clone(),
                start_frame: material.von_frame,
                frames: frames as u64,
            })
            .collect(),
        abtastrate: info.abtastrate,
        frames: frames as u64,
        dauer_ms: 0,
        arbeit_budget_bytes: umx::WORK_BYTES,
        arbeit_bytes: umx::work_bytes(frames as u64, info.abtastrate),
        differenz_db: db.is_finite().then_some(db),
        material,
        pending_files: None,
    };
    if metadata.resident() > RESULT_BYTES {
        return Err(Fensterfehler::ErgebnisZuGross {
            bytes: metadata.resident(),
            grenze: RESULT_BYTES,
        });
    }
    publish(source, targets, &stems, info.abtastrate, cancel)?;
    metadata.pending_files = Some(PendingFiles::new(targets.clone()));
    if metadata.resident() > RESULT_BYTES {
        return Err(Fensterfehler::ErgebnisZuGross {
            bytes: metadata.resident(),
            grenze: RESULT_BYTES,
        });
    }
    metadata.dauer_ms = started.elapsed().as_millis() as u64;
    Ok(metadata)
}

fn model_error(error: String) -> Fensterfehler {
    if error == "abgebrochen" {
        Fensterfehler::Abgebrochen
    } else {
        Fensterfehler::Datei(error)
    }
}

fn publish(
    source: &Quellenhaltung,
    targets: &[PathBuf; 4],
    stems: &[Vec<f32>; 4],
    rate: u32,
    cancel: &mut dyn FnMut() -> bool,
) -> Result<(), Fensterfehler> {
    let mut files = crate::schnitt::ExportDateien::default();
    let result = (|| {
        for (target, samples) in targets.iter().zip(stems) {
            if cancel() {
                return Err(crate::schnitt::SchnittFehler::Abgebrochen);
            }
            if let Some(parent) = target.parent() {
                std::fs::create_dir_all(parent).map_err(crate::schnitt::SchnittFehler::Datei)?;
            }
            let temporary = files.vorbereiten(target)?;
            crate::ressourcen::spektrogramm::schreibe_wav_temp(&temporary, samples, rate, cancel)
                .map_err(|e| match e {
                Fensterfehler::Abgebrochen => crate::schnitt::SchnittFehler::Abgebrochen,
                other => {
                    crate::schnitt::SchnittFehler::Datei(std::io::Error::other(other.to_string()))
                }
            })?;
        }
        if source.anker().fassung().map_err(|e| {
            crate::schnitt::SchnittFehler::Datei(std::io::Error::other(e.to_string()))
        })? != *source.fassung()
        {
            return Err(crate::schnitt::SchnittFehler::Datei(std::io::Error::other(
                "Die Quelle wurde waehrend der Trennung geaendert",
            )));
        }
        files.veroeffentliche(cancel)
    })();
    if let Err(error) = result {
        return Err(match files.bei_fehler(error) {
            crate::schnitt::SchnittFehler::Abgebrochen => Fensterfehler::Abgebrochen,
            other => Fensterfehler::Datei(other.to_string()),
        });
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn umxhq_nur_uebergebene_dateien_bleiben_fuer_undo_und_redo() {
        let folder = crate::testordner::Testordner::neu("umxhq-eigentuemer");
        let source = source(&folder);
        let original = std::fs::read(folder.join("original.wav")).unwrap();
        let targets = umx::model::TARGETS.map(|name| folder.join(format!("{name}.wav")));
        let stems = std::array::from_fn(|_| vec![0.0625; 4096]);
        publish(&source, &targets, &stems, 44100, &mut || false).unwrap();
        drop(PendingFiles::new(targets.clone()));
        assert!(targets.iter().all(|path| !path.exists()));
        assert_eq!(
            std::fs::read(folder.join("original.wav")).unwrap(),
            original
        );

        publish(&source, &targets, &stems, 44100, &mut || false).unwrap();
        let mut files = PendingFiles::new(targets.clone());
        files.keep = true;
        drop(files);
        for target in &targets {
            assert_eq!(
                crate::decode::lade(target).unwrap().frame(0),
                (0.0625, 0.0625)
            );
        }
    }

    /// Der echte Broker verwirft ein schon veroeffentlichtes Ergebnis nach
    /// Rueckkehr aus dem Worker: genau die Luecke hinter publish().
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn umxhq_spaeter_brokerabbruch_entfernt_die_vier_publizierten_stems() {
        use crate::ressourcen::{Absicht, Bedarf, Jobklasse, broker::Laufzeitbroker};
        use std::sync::{
            Arc,
            atomic::{AtomicBool, Ordering},
        };
        use std::time::Duration;

        let folder = crate::testordner::Testordner::neu("umxhq-spaeter-abbruch");
        let source = source(&folder);
        let targets = umx::model::TARGETS.map(|name| folder.join(format!("{name}.wav")));
        let broker = Laufzeitbroker::speicherschonend();
        let published = Arc::new(AtomicBool::new(false));
        let worker_flag = published.clone();
        let worker_targets = targets.clone();
        let worker_broker = broker.clone();
        let task = tokio::spawn(async move {
            worker_broker
                .ausfuehren(
                    Bedarf {
                        klasse: Jobklasse::Analyse,
                        cpu_einheiten: 1,
                        io_einheiten: 1,
                        bytes_spitze: 1024 * 1024,
                        bytes_ergebnis_max: 0,
                        ergebnis: None,
                        absicht: Some(Absicht {
                            bereich: "umxhq-test".into(),
                            generation: 1,
                        }),
                    },
                    move |ticket| {
                        let stems = std::array::from_fn(|_| vec![0.0625; 4096]);
                        publish(&source, &worker_targets, &stems, 44100, &mut || false)?;
                        let files = PendingFiles::new(worker_targets);
                        worker_flag.store(true, Ordering::Release);
                        let deadline = Instant::now() + Duration::from_secs(5);
                        while !ticket.soll_abbrechen() && Instant::now() < deadline {
                            std::thread::sleep(Duration::from_millis(1));
                        }
                        // Absichtlich Erfolg: der Broker muss die spaete Absage tragen.
                        Ok::<_, Fensterfehler>(files)
                    },
                )
                .await
        });
        tokio::time::timeout(Duration::from_secs(5), async {
            while !published.load(Ordering::Acquire) {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .unwrap();
        assert!(
            targets.iter().all(|path| path.exists()),
            "Kontrolle: publiziert"
        );
        task.abort();
        assert!(task.await.unwrap_err().is_cancelled());
        tokio::time::timeout(Duration::from_secs(5), async {
            while targets.iter().any(|path| path.exists()) {
                tokio::time::sleep(Duration::from_millis(1)).await;
            }
        })
        .await
        .unwrap();
        assert!(folder.join("original.wav").exists());
        assert_eq!(std::fs::read_dir(folder.pfad()).unwrap().count(), 1);
    }

    fn source(folder: &crate::testordner::Testordner) -> Quellenhaltung {
        let path = folder.join("original.wav");
        crate::ressourcen::spektrogramm::schreibe_wav_temp(
            &path,
            &[0.25; 4096],
            44100,
            &mut || false,
        )
        .unwrap();
        Quellenhaltung::nehmen(&path, &mut || false).unwrap()
    }

    #[test]
    fn umxhq_vier_stems_erscheinen_gemeinsam_bei_unveraendertem_original() {
        let folder = crate::testordner::Testordner::neu("umxhq-paket");
        let source = source(&folder);
        let original = std::fs::read(folder.join("original.wav")).unwrap();
        let targets = umx::model::TARGETS.map(|name| folder.join(format!("{name}.wav")));
        let stems = std::array::from_fn(|_| vec![0.0625; 4096]);
        publish(&source, &targets, &stems, 44100, &mut || false).unwrap();
        for path in &targets {
            let pcm = crate::decode::lade(path).unwrap();
            assert_eq!(pcm.frames(), 2048);
            assert_eq!(pcm.frame(0), (0.0625, 0.0625));
        }
        assert_eq!(
            std::fs::read(folder.join("original.wav")).unwrap(),
            original
        );
        assert_eq!(std::fs::read_dir(folder.pfad()).unwrap().count(), 5);
    }

    #[test]
    fn umxhq_abbruch_beim_dritten_stem_erhaelt_alle_altziele() {
        let folder = crate::testordner::Testordner::neu("umxhq-abbruch");
        let source = source(&folder);
        let targets = umx::model::TARGETS.map(|name| folder.join(format!("{name}.wav")));
        for target in &targets {
            std::fs::write(target, b"vorher").unwrap();
        }
        let stems = std::array::from_fn(|_| vec![0.0625; 65536]);
        let mut third_seen = false;
        let result = publish(&source, &targets, &stems, 44100, &mut || {
            third_seen |= std::fs::read_dir(folder.pfad()).unwrap().any(|entry| {
                let entry = entry.unwrap();
                entry
                    .file_name()
                    .to_string_lossy()
                    .starts_with(".bass.wav.")
                    && entry.metadata().unwrap().len() >= 44
            });
            third_seen
        });
        assert!(third_seen);
        assert!(
            matches!(result, Err(Fensterfehler::Abgebrochen)),
            "{result:?}"
        );
        for target in &targets {
            assert_eq!(std::fs::read(target).unwrap(), b"vorher");
        }
        assert_eq!(std::fs::read_dir(folder.pfad()).unwrap().count(), 5);
    }

    #[test]
    fn umxhq_ergebnisnamen_tragen_ihre_art_und_nur_sie_werden_verworfen() {
        let name = file_name("mein-lied", "bass", 0x0123_4567_89ab_cdef);
        assert_eq!(name, "mein-lied-umxhq-bass-0123456789abcdef.wav");
        assert!(is_stem_name(&name));
        for fremd in [
            "mein-lied-harmonisch-0123456789abcdef.wav",
            "mein-lied-spektrum-0123456789abcdef.wav",
            "mein-lied-umxhq-piano-0123456789abcdef.wav",
            "mein-lied-umxhq-bass-0123456789ABCDEF.wav",
            "mein-lied-umxhq-bass-0123.wav",
            "-umxhq-bass-0123456789abcdef.wav",
            "mein-lied-umxhq-bass-0123456789abcdef.flac",
            "original.wav",
        ] {
            assert!(!is_stem_name(fremd), "{fremd}");
        }
        let folder = crate::testordner::Testordner::neu("umxhq-verwerfen");
        let stem = folder.join(&name);
        std::fs::write(&stem, b"RIFF").unwrap();
        let fremd = folder.join("mein-lied-harmonisch-0123456789abcdef.wav");
        std::fs::write(&fremd, b"RIFF").unwrap();
        let unterordner = folder.join("tiefer");
        std::fs::create_dir_all(&unterordner).unwrap();
        let tiefer = unterordner.join(&name);
        std::fs::write(&tiefer, b"RIFF").unwrap();
        assert!(discard_in(folder.pfad(), &fremd).is_err());
        assert!(discard_in(folder.pfad(), &tiefer).is_err());
        assert_eq!(discard_in(folder.pfad(), &stem).unwrap(), 4);
        assert!(!stem.exists());
        assert!(fremd.exists() && tiefer.exists(), "fremde Dateien bleiben");
        assert!(
            discard_in(folder.pfad(), &stem).is_err(),
            "schon weg: kein Erfolg"
        );
    }

    #[cfg(windows)]
    #[test]
    fn umxhq_vierter_renamefehler_nimmt_erste_drei_stems_zurueck() {
        use std::os::windows::fs::OpenOptionsExt;
        let folder = crate::testordner::Testordner::neu("umxhq-rollback");
        let source = source(&folder);
        let targets = umx::model::TARGETS.map(|name| folder.join(format!("{name}.wav")));
        for target in &targets {
            std::fs::write(target, b"vorher").unwrap();
        }
        let held = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&targets[3])
            .unwrap();
        let stems = std::array::from_fn(|_| vec![0.0625; 4096]);
        assert!(publish(&source, &targets, &stems, 44100, &mut || false).is_err());
        for target in &targets {
            assert_eq!(std::fs::read(target).unwrap(), b"vorher");
        }
        assert_eq!(std::fs::read_dir(folder.pfad()).unwrap().count(), 5);
        drop(held);
        publish(&source, &targets, &stems, 44100, &mut || false).unwrap();
        assert_ne!(std::fs::read(&targets[3]).unwrap(), b"vorher");
    }
}
