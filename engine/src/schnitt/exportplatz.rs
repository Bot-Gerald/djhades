//! Platzpruefung und Schreibfehler im Offline-Pfad.
use std::io;
use std::path::Path;

pub(crate) fn pruefe(ordner: &Path, benoetigt: u64) -> io::Result<()> {
    let frei = freier_platz(ordner)?;
    vergleiche(frei, benoetigt)
}

fn vergleiche(frei: u64, benoetigt: u64) -> io::Result<()> {
    if frei < benoetigt {
        Err(io::Error::new(
            io::ErrorKind::StorageFull,
            format!(
                "Datentraeger voll: mindestens {benoetigt} Bytes benoetigt, {frei} Bytes frei. Platz schaffen oder einen kuerzeren Bereich exportieren."
            ),
        ))
    } else {
        Ok(())
    }
}

fn freier_platz(ordner: &Path) -> io::Result<u64> {
    // Nur explizite Pruefengines; kein kuenstliches Limit im normalen Betrieb.
    if std::env::var("HADES_PRUEF_EXPORT").as_deref() == Ok("1")
        && let Ok(wert) = std::env::var("HADES_PRUEF_EXPORT_FREI")
    {
        return wert
            .parse()
            .map_err(|_| io::Error::other("ungueltiger Pruefplatz"));
    }
    systemplatz(ordner)
}

#[cfg(windows)]
fn systemplatz(ordner: &Path) -> io::Result<u64> {
    use std::os::windows::ffi::OsStrExt;
    use windows::Win32::Storage::FileSystem::GetDiskFreeSpaceExW;
    use windows::core::PCWSTR;
    let name: Vec<u16> = ordner.as_os_str().encode_wide().chain(Some(0)).collect();
    let mut frei = 0;
    // SICHERHEIT: terminierter Pfad und gueltiger Ausgabezeiger bis zur Rueckkehr.
    unsafe { GetDiskFreeSpaceExW(PCWSTR(name.as_ptr()), Some(&mut frei), None, None) }
        .map_err(|e| io::Error::other(e.to_string()))?;
    Ok(frei)
}

#[cfg(unix)]
#[allow(clippy::useless_conversion)] // Auf dem Mac sind die Blöcke 32 Bit breit, unter Linux 64.
fn systemplatz(ordner: &Path) -> io::Result<u64> {
    use std::os::unix::ffi::OsStrExt as _;

    let name = std::ffi::CString::new(ordner.as_os_str().as_bytes()).map_err(io::Error::other)?;
    let mut angaben = std::mem::MaybeUninit::<libc::statvfs>::uninit();
    // SICHERHEIT: terminierter Pfad, Platz für genau diese Struktur; gelesen wird sie nur, wenn der Aufruf 0 meldet.
    let angaben = unsafe {
        if libc::statvfs(name.as_ptr(), angaben.as_mut_ptr()) != 0 {
            return Err(io::Error::last_os_error());
        }
        angaben.assume_init()
    };
    Ok(u64::from(angaben.f_bavail).saturating_mul(u64::from(angaben.f_frsize)))
}

pub(super) fn schreibgrenze() -> Option<u64> {
    #[cfg(test)]
    if let Some(grenze) = SCHREIBLIMIT.with(std::cell::Cell::get) {
        return Some(grenze);
    }
    (std::env::var("HADES_PRUEF_EXPORT").as_deref() == Ok("1"))
        .then(|| {
            std::env::var("HADES_PRUEF_EXPORT_SCHREIBGRENZE")
                .ok()?
                .parse()
                .ok()
        })
        .flatten()
}

#[cfg(test)]
thread_local! {
    pub(super) static SCHREIBLIMIT: std::cell::Cell<Option<u64>> = const {std::cell::Cell::new(None)};
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn platzgrenze_hat_eine_positive_gegenprobe() {
        assert!(vergleiche(1024, 1024).is_ok());
        assert_eq!(
            vergleiche(1023, 1024).unwrap_err().kind(),
            io::ErrorKind::StorageFull
        );
        assert!(vergleiche(u64::MAX, u64::MAX).is_ok());
    }
}
