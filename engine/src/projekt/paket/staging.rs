//! Verwaiste Paketkopien: Altersgrenze plus nicht blockierende Betriebssystemsperre.
use std::fs::{self, File, OpenOptions};
use std::path::{Path, PathBuf};
use std::time::{Duration, SystemTime};

const STALE_AGE: Duration = Duration::from_secs(24 * 60 * 60);

pub(super) struct Unfertig {
    path: PathBuf,
    lock_path: PathBuf,
    lock: Option<File>,
}

impl Unfertig {
    pub(super) fn nehmen(path: PathBuf) -> Result<Self, String> {
        let lock_path = path.with_extension("lock");
        let lock = OpenOptions::new()
            .read(true)
            .write(true)
            .create(true)
            .truncate(false)
            .open(&lock_path)
            .map_err(|e| e.to_string())?;
        lock.try_lock().map_err(|e| e.to_string())?;
        Ok(Self {
            path,
            lock_path,
            lock: Some(lock),
        })
    }
}

impl Drop for Unfertig {
    fn drop(&mut self) {
        let _ = fs::remove_dir_all(&self.path);
        drop(self.lock.take());
        let _ = fs::remove_file(&self.lock_path);
    }
}

fn eigener_name(name: &str) -> bool {
    let Some(rest) = name.strip_prefix(".paket-") else {
        return false;
    };
    let parts: Vec<_> = rest.split('-').collect();
    (parts.len() == 2 || parts.len() == 3)
        && parts
            .iter()
            .all(|s| !s.is_empty() && s.bytes().all(|b| b.is_ascii_digit()))
}

fn ohne_verweis(path: &Path, tiefe: u8) -> bool {
    if tiefe > 2 {
        return false;
    }
    let Ok(meta) = fs::symlink_metadata(path) else {
        return false;
    };
    if meta.file_type().is_symlink() {
        return false;
    }
    #[cfg(windows)]
    {
        use std::os::windows::fs::MetadataExt;
        if meta.file_attributes() & 0x400 != 0 {
            return false;
        }
    }
    if meta.is_dir() {
        let Ok(mut entries) = fs::read_dir(path) else {
            return false;
        };
        entries.all(|e| e.is_ok_and(|e| ohne_verweis(&e.path(), tiefe + 1)))
    } else {
        meta.is_file()
    }
}

pub(super) fn aufraeumen(
    parent: &Path,
    now: SystemTime,
    soll: &mut dyn FnMut() -> bool,
) -> Result<(), String> {
    for entry in fs::read_dir(parent).map_err(|e| e.to_string())? {
        super::pruefe_abbruch(soll)?;
        let Ok(entry) = entry else { continue };
        let name = entry.file_name().to_string_lossy().into_owned();
        let nur_sperre = name.strip_suffix(".lock").is_some_and(eigener_name);
        if !eigener_name(&name) && !nur_sperre {
            continue;
        }
        let path = entry.path();
        let alt = fs::symlink_metadata(&path)
            .and_then(|m| m.modified())
            .ok()
            .and_then(|zeit| now.duration_since(zeit).ok())
            .is_some_and(|alter| alter >= STALE_AGE);
        if !alt || !ohne_verweis(&path, 0) {
            continue;
        }
        let path = if nur_sperre {
            let stage = path.with_extension("");
            if stage.exists() {
                continue;
            }
            stage
        } else if path.is_dir() {
            path
        } else {
            continue;
        };
        // Sofortige Absage bei aktiver Kopie, selbst nach mehr als 24 Stunden.
        // Die Sperre liegt neben dem Ordner und verhindert auch zwei gleichzeitige Bereiniger.
        if let Ok(wache) = Unfertig::nehmen(path) {
            drop(wache);
        }
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn bereinigung_bewahrt_frische_fremde_und_aktiv_gesperrte_ordner() {
        let tmp = crate::testordner::Testordner::neu("paket-bereinigung");
        let parent = tmp.join("");
        let alt = parent.join(".paket-123-4");
        let fremd = parent.join(".paket-meine-dateien");
        let aktiv = parent.join(".paket-123-5-100");
        let sperrrest = parent.join(".paket-123-6.lock");
        fs::write(&sperrrest, b"").unwrap();
        let wache = Unfertig::nehmen(aktiv.clone()).unwrap();
        for p in [&alt, &fremd, &aktiv] {
            fs::create_dir(p).unwrap();
            fs::write(p.join("medienrest"), b"Rest nach Absturz").unwrap();
        }
        aufraeumen(&parent, SystemTime::now(), &mut || false).unwrap();
        assert!(alt.exists(), "Junge Reste bleiben liegen");
        assert!(sperrrest.exists());
        aufraeumen(
            &parent,
            SystemTime::now() + STALE_AGE + Duration::from_secs(1),
            &mut || false,
        )
        .unwrap();
        assert!(!alt.exists(), "Verwaister alter Rest wird beseitigt");
        assert!(fremd.exists());
        assert!(
            !sperrrest.exists(),
            "Verwaiste Sperrdatei ohne Ordner wird beseitigt"
        );
        assert!(
            aktiv.exists(),
            "Aktive Kopie bleibt auch über der Altersgrenze erhalten"
        );
        drop(wache);
    }

    #[test]
    fn abbruch_beendet_bereinigung_ohne_loeschung() {
        let tmp = crate::testordner::Testordner::neu("paket-bereinigung-abbruch");
        let alt = tmp.join(".paket-123-4");
        fs::create_dir(&alt).unwrap();
        assert!(
            aufraeumen(
                &tmp.join(""),
                SystemTime::now() + STALE_AGE * 2,
                &mut || true
            )
            .is_err()
        );
        assert!(alt.exists());
    }
}
