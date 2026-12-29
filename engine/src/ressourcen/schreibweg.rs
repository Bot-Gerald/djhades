//! Ein ersetzender Schreibweg fuer Dateien, die ein Deck geladen halten kann.
//!
//! Warum. Ein Deck haelt die Datei einer geladenen Quelle mit `FILE_SHARE_READ
//! | FILE_SHARE_DELETE` — ohne `FILE_SHARE_WRITE` (`quellanker.rs`). Wer sie an Ort
//! und Stelle neu schreibt (`File::create` auf den Zielpfad), bekommt einen
//! Sharing-Fehler. Ersetzen per rename bleibt erlaubt: Der Pfad traegt danach die
//! neue Datei, das Deck spielt die alte zu Ende.

use std::fs::OpenOptions;
use std::io;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};
use std::sync::{Mutex, MutexGuard};

static SCHREIBFOLGE: Mutex<()> = Mutex::new(());

/// Dateiveroeffentlichung im Ressourcenworker, niemals im Callback.
/// Ein Exportpaket haelt die Folge auch ueber die blockweise Altzielsicherung
/// und Ruecknahme; Cancelquittung, Status und Audiotransport nehmen sie nicht.
pub(crate) fn schreibfolge() -> io::Result<MutexGuard<'static, ()>> {
    SCHREIBFOLGE
        .lock()
        .map_err(|_| io::Error::other("Dateiveroeffentlichung nach Panik gesperrt"))
}

static FOLGE: AtomicU64 = AtomicU64::new(0);

/// Der Pfad der Temp-Datei neben dem Ziel. Mit Punkt davor, damit keine
/// Dateiliste sie fuer eine Quelle haelt, und mit Prozess- und Folgenummer:
/// Zwei Schreiber desselben Ziels kommen einander nicht in die Quere.
fn temp_pfad(ziel: &Path) -> PathBuf {
    let name = ziel
        .file_name()
        .map_or_else(|| "ziel".to_string(), |n| n.to_string_lossy().into_owned());
    let folge = FOLGE.fetch_add(1, Ordering::Relaxed);
    ziel.with_file_name(format!(".{name}.{}.{folge}.schreibt", std::process::id()))
}

/// Raeumt die Temp-Datei weg, solange der Weg nicht abgeschlossen ist — bei
/// einem Fehler, einem frueh zurueckkehrenden `?` und bei einem Panic.
struct Aufraeumer<'a> {
    pfad: PathBuf,
    abgeschlossen: bool,
    bereinigung_melden: &'a dyn Fn(&Path, &io::Error),
}

impl Drop for Aufraeumer<'_> {
    fn drop(&mut self) {
        if !self.abgeschlossen
            && let Err(e) = std::fs::remove_file(&self.pfad)
            && e.kind() != io::ErrorKind::NotFound
        {
            (self.bereinigung_melden)(&self.pfad, &e);
            tracing::error!(pfad = %self.pfad.display(), grund = %e, "Tempdatei nach Schreiberpanik nicht bereinigt");
        }
    }
}

/// Schreibt `ziel` ersetzend: `schreibe` bekommt den Pfad der Temp-Datei und
/// schreibt dort; kehrt sie mit `Ok` zurueck, wird die Temp-Datei durchgeschrieben
/// und per rename ueber das Ziel gesetzt. `io_fehler` uebersetzt die eigenen
/// Dateifehler des Weges (Ordner anlegen, durchschreiben, ersetzen) in den
/// Fehlertyp des Aufrufers.
#[cfg(test)]
pub fn ersetzend_schreiben<T, E: std::fmt::Display>(
    ziel: &Path,
    schreibe: impl FnOnce(&Path) -> Result<T, E>,
    io_fehler: impl Fn(io::Error) -> E,
) -> Result<T, E> {
    ersetzend_schreiben_mit_bereinigung(ziel, schreibe, io_fehler, |_, _| {})
}

/// Der Exportadapter merkt einen tatsaechlichen Cleanupfehler, auch wenn ein
/// Panic die Closure verlaesst. Ein Cancel darf ihn nicht als sauberes Ende maskieren.
#[cfg(test)]
pub(crate) fn ersetzend_schreiben_mit_bereinigung<T, E: std::fmt::Display>(
    ziel: &Path,
    schreibe: impl FnOnce(&Path) -> Result<T, E>,
    io_fehler: impl Fn(io::Error) -> E,
    bereinigung_melden: impl Fn(&Path, &io::Error),
) -> Result<T, E> {
    ersetzend_schreiben_geprueft(
        ziel,
        true,
        &mut (),
        |pfad, _| schreibe(pfad),
        |_| Ok(()),
        io_fehler,
        bereinigung_melden,
    )
}

/// Derselbe eigene Temp-/Cleanup-/Mutexweg mit einem letzten Cancelcheck
/// nach Schlossaufnahme und unmittelbar vor der bestaetigten Ersetzung.
/// Der mutable Pruefzustand wird nacheinander benutzt, nie doppelt geborgt.
pub(crate) fn ersetzend_schreiben_mit_abbruch<T, E: std::fmt::Display, A: FnMut() -> bool>(
    ziel: &Path,
    soll_abbrechen: &mut A,
    schreibe: impl FnOnce(&Path, &mut A) -> Result<T, E>,
    io_fehler: impl Fn(io::Error) -> E,
    abbruch_fehler: impl FnOnce() -> E,
    bereinigung_melden: impl Fn(&Path, &io::Error),
) -> Result<T, E> {
    schreiben_mit_wahl_mit_abbruch(
        ziel,
        true,
        soll_abbrechen,
        schreibe,
        io_fehler,
        abbruch_fehler,
        bereinigung_melden,
    )
}

/// Ohne ausdrücklichen Ersatz wird das fertige Temp atomar als neuer
/// Dateiname veröffentlicht. Ein konkurrierendes Ziel wird nie überschrieben.
pub(crate) fn schreiben_mit_wahl_mit_abbruch<T, E: std::fmt::Display, A: FnMut() -> bool>(
    ziel: &Path,
    ersetzen: bool,
    soll_abbrechen: &mut A,
    schreibe: impl FnOnce(&Path, &mut A) -> Result<T, E>,
    io_fehler: impl Fn(io::Error) -> E,
    abbruch_fehler: impl FnOnce() -> E,
    bereinigung_melden: impl Fn(&Path, &io::Error),
) -> Result<T, E> {
    ersetzend_schreiben_geprueft(
        ziel,
        ersetzen,
        soll_abbrechen,
        schreibe,
        |abbrechen| {
            if abbrechen() {
                Err(abbruch_fehler())
            } else {
                Ok(())
            }
        },
        io_fehler,
        bereinigung_melden,
    )
}

fn ersetzend_schreiben_geprueft<T, E: std::fmt::Display, Z>(
    ziel: &Path,
    ersetzen: bool,
    zustand: &mut Z,
    schreibe: impl FnOnce(&Path, &mut Z) -> Result<T, E>,
    pruefe: impl FnOnce(&mut Z) -> Result<(), E>,
    io_fehler: impl Fn(io::Error) -> E,
    bereinigung_melden: impl Fn(&Path, &io::Error),
) -> Result<T, E> {
    if let Some(ordner) = ziel.parent() {
        std::fs::create_dir_all(ordner).map_err(&io_fehler)?;
    }
    let temp = reserviere_temp(ziel).map_err(&io_fehler)?;
    let mut aufraeumer = Aufraeumer {
        pfad: temp.clone(),
        abgeschlossen: false,
        bereinigung_melden: &bereinigung_melden,
    };
    let ergebnis = (|| {
        let ergebnis = schreibe(&temp, zustand)?;
        OpenOptions::new()
            .write(true)
            .open(&temp)
            .and_then(|datei| datei.sync_all())
            .map_err(&io_fehler)?;
        let _folge = schreibfolge().map_err(&io_fehler)?;
        pruefe(zustand)?;
        if ersetzen {
            std::fs::rename(&temp, ziel).map_err(&io_fehler)?;
        } else {
            // Ein Hardlink auf das neue Temp (kein geladener Alttrack).
            std::fs::hard_link(&temp, ziel).map_err(&io_fehler)?;
            std::fs::remove_file(&temp).map_err(&io_fehler)?;
        }
        Ok(ergebnis)
    })();
    // Expliziter Normalweg: kein stiller Drop-Cleanup, dessen Fehler niemand liest.
    aufraeumer.abgeschlossen = true;
    match ergebnis {
        Ok(ergebnis) => Ok(ergebnis),
        Err(grund) => match std::fs::remove_file(&temp) {
            Ok(()) => Err(grund),
            Err(e) if e.kind() == io::ErrorKind::NotFound => Err(grund),
            Err(e) => {
                bereinigung_melden(&temp, &e);
                Err(io_fehler(io::Error::other(format!(
                    "{grund}; Tempbereinigung fehlgeschlagen: {}: {e}",
                    temp.display(),
                ))))
            }
        },
    }
}

fn reserviere_temp(ziel: &Path) -> io::Result<PathBuf> {
    for _ in 0..128 {
        let temp = temp_pfad(ziel);
        match OpenOptions::new().write(true).create_new(true).open(&temp) {
            Ok(datei) => {
                drop(datei);
                return Ok(temp);
            }
            Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
            Err(e) => return Err(e),
        }
    }
    Err(io::Error::new(
        io::ErrorKind::AlreadyExists,
        "kein eigener Schreibtempname frei",
    ))
}

#[cfg(test)]
mod tests {
    use std::io::Write;

    use super::*;

    fn ordner(name: &str) -> PathBuf {
        let o =
            std::env::temp_dir().join(format!("hades-schreibweg-{}-{name}", std::process::id()));
        let _ = std::fs::remove_dir_all(&o);
        std::fs::create_dir_all(&o).unwrap();
        o
    }

    fn dateien(ordner: &Path) -> Vec<String> {
        let mut namen: Vec<String> = std::fs::read_dir(ordner)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        namen.sort();
        namen
    }

    fn schreibe_bytes(pfad: &Path, bytes: &[u8]) -> io::Result<()> {
        let mut datei = std::fs::File::create(pfad)?;
        datei.write_all(bytes)?;
        datei.flush()
    }

    #[test]
    fn neuer_export_schuetzt_auch_ein_erst_waehrend_des_schreibens_entstandenes_ziel() {
        let o = ordner("create-new-race");
        let ziel = o.join("ton.wav");
        let result = schreiben_mit_wahl_mit_abbruch(
            &ziel,
            false,
            &mut || false,
            |temp, _| {
                schreibe_bytes(temp, b"neu")?;
                std::fs::write(&ziel, b"anderer Schreiber")
            },
            |e| e,
            || io::Error::other("abgebrochen"),
            |_, _| {},
        );
        assert_eq!(result.unwrap_err().kind(), io::ErrorKind::AlreadyExists);
        assert_eq!(std::fs::read(&ziel).unwrap(), b"anderer Schreiber");
        assert_eq!(dateien(&o), vec!["ton.wav"]);
        std::fs::remove_dir_all(o).unwrap();
    }

    #[test]
    fn neuer_export_erzeugt_datei_ohne_temp_und_expliziter_ersatz_bleibt_moeglich() {
        let o = ordner("create-new-ok");
        let ziel = o.join("ton.wav");
        for (ersatz, bytes) in [(false, b"eins".as_slice()), (true, b"zwei".as_slice())] {
            schreiben_mit_wahl_mit_abbruch(
                &ziel,
                ersatz,
                &mut || false,
                |temp, _| schreibe_bytes(temp, bytes),
                |e| e,
                || io::Error::other("abgebrochen"),
                |_, _| {},
            )
            .unwrap();
            assert_eq!(std::fs::read(&ziel).unwrap(), bytes);
            assert_eq!(dateien(&o), vec!["ton.wav"]);
        }
        std::fs::remove_dir_all(o).unwrap();
    }

    #[test]
    fn schreibt_ueber_das_ziel_und_hinterlaesst_keine_temp_datei() {
        let o = ordner("ersetzt");
        let ziel = o.join("ton.wav");
        std::fs::write(&ziel, b"alt").unwrap();
        let ergebnis = ersetzend_schreiben(&ziel, |temp| schreibe_bytes(temp, b"neu"), |e| e);
        assert!(ergebnis.is_ok());
        assert_eq!(std::fs::read(&ziel).unwrap(), b"neu");
        assert_eq!(
            dateien(&o),
            vec!["ton.wav"],
            "keine Temp-Datei bleibt liegen"
        );
        std::fs::remove_dir_all(&o).unwrap();
    }

    #[test]
    fn legt_fehlende_ordner_an() {
        let o = ordner("ordner");
        let ziel = o.join("unter").join("ton.wav");
        ersetzend_schreiben(&ziel, |temp| schreibe_bytes(temp, b"x"), |e| e).unwrap();
        assert_eq!(std::fs::read(&ziel).unwrap(), b"x");
        std::fs::remove_dir_all(&o).unwrap();
    }

    /// Ein Abbruch mitten im Schreiben (die Closure kehrt mit einem Fehler
    /// zurueck): Das Ziel bleibt unveraendert, die Temp-Datei ist weg.
    #[test]
    fn ein_abbruch_mitten_im_schreiben_laesst_das_ziel_und_keine_temp_datei_zurueck() {
        let o = ordner("abbruch");
        let ziel = o.join("ton.wav");
        std::fs::write(&ziel, b"alt-und-heil").unwrap();
        let ergebnis: Result<(), String> = ersetzend_schreiben(
            &ziel,
            |temp| {
                let mut datei = std::fs::File::create(temp).map_err(|e| e.to_string())?;
                datei.write_all(b"halb").map_err(|e| e.to_string())?;
                // Hier bricht der Auftrag ab, mit dem Schreiber noch offen.
                Err("abgebrochen".to_string())
            },
            |e| e.to_string(),
        );
        assert_eq!(ergebnis, Err("abgebrochen".to_string()));
        assert_eq!(
            std::fs::read(&ziel).unwrap(),
            b"alt-und-heil",
            "das Ziel bleibt"
        );
        assert_eq!(
            dateien(&o),
            vec!["ton.wav"],
            "keine Temp-Datei bleibt liegen"
        );
        std::fs::remove_dir_all(&o).unwrap();
    }

    /// Auch ein Panic im Schreiber raeumt auf.
    #[test]
    fn ein_panic_im_schreiber_raeumt_die_temp_datei_weg() {
        let o = ordner("panic");
        let ziel = o.join("ton.wav");
        std::fs::write(&ziel, b"alt").unwrap();
        let ergebnis = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let _: Result<(), io::Error> = ersetzend_schreiben(
                &ziel,
                |temp| {
                    schreibe_bytes(temp, b"halb")?;
                    panic!("Absturz im Schreiber");
                },
                |e| e,
            );
        }));
        assert!(ergebnis.is_err());
        assert_eq!(std::fs::read(&ziel).unwrap(), b"alt");
        assert_eq!(dateien(&o), vec!["ton.wav"]);
        std::fs::remove_dir_all(&o).unwrap();
    }

    /// Ein Halter mit `FILE_SHARE_READ | FILE_SHARE_DELETE` — so haelt ein Deck
    /// seine Quelle: Das Ersetzen gelingt, und der Halter liest danach weiter
    /// die alte Fassung, bitgleich.
    #[cfg(windows)]
    #[test]
    fn ein_gehaltener_griff_liest_nach_dem_ersetzen_die_alte_fassung_bitgleich() {
        use std::io::Read;
        use std::os::windows::fs::OpenOptionsExt;

        let o = ordner("halter");
        let ziel = o.join("ton.wav");
        let alt: Vec<u8> = (0..50_000_u32).map(|i| (i % 251) as u8).collect();
        std::fs::write(&ziel, &alt).unwrap();
        // FILE_SHARE_READ (1) | FILE_SHARE_DELETE (4), ohne FILE_SHARE_WRITE (2).
        let mut halter = OpenOptionsExt::share_mode(OpenOptions::new().read(true), 1 | 4)
            .open(&ziel)
            .unwrap();

        let alter_weg = std::fs::File::create(&ziel);
        assert!(
            alter_weg.is_err(),
            "Kontrolle: File::create auf den Zielpfad muss bei gehaltenem Griff scheitern"
        );

        // Der ersetzende Weg gelingt.
        let neu: Vec<u8> = alt.iter().map(|b| !b).collect();
        ersetzend_schreiben(&ziel, |temp| schreibe_bytes(temp, &neu), |e| e)
            .expect("das Ersetzen per rename muss gelingen");
        assert_eq!(
            std::fs::read(&ziel).unwrap(),
            neu,
            "der Pfad traegt die neue Fassung"
        );

        let mut gelesen = Vec::new();
        halter.read_to_end(&mut gelesen).unwrap();
        assert_eq!(gelesen, alt, "der Halter liest die alte Fassung bitgleich");
        assert_eq!(dateien(&o), vec!["ton.wav"]);
        drop(halter);
        std::fs::remove_dir_all(&o).unwrap();
    }

    /// Ein Leser ohne `FILE_SHARE_DELETE` macht das Ersetzen zu einem
    /// sichtbaren Fehler: Das Ziel bleibt, die Temp-Datei ist weg.
    #[cfg(windows)]
    #[test]
    fn ein_halter_ohne_delete_macht_das_ersetzen_zum_sichtbaren_fehler() {
        use std::os::windows::fs::OpenOptionsExt;

        let o = ordner("ohne-delete");
        let ziel = o.join("ton.wav");
        std::fs::write(&ziel, b"alt").unwrap();
        // FILE_SHARE_READ (1) | FILE_SHARE_WRITE (2), ohne FILE_SHARE_DELETE (4).
        let halter = OpenOptionsExt::share_mode(OpenOptions::new().read(true), 1 | 2)
            .open(&ziel)
            .unwrap();
        let ergebnis = ersetzend_schreiben(&ziel, |temp| schreibe_bytes(temp, b"neu"), |e| e);
        assert!(
            ergebnis.is_err(),
            "das Ersetzen eines so gehaltenen Ziels scheitert"
        );
        drop(halter);
        assert_eq!(
            std::fs::read(&ziel).unwrap(),
            b"alt",
            "das Ziel bleibt unveraendert"
        );
        assert_eq!(
            dateien(&o),
            vec!["ton.wav"],
            "keine Temp-Datei bleibt liegen"
        );
        std::fs::remove_dir_all(&o).unwrap();
    }
}
