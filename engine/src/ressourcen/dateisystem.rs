//! Dateisystemmerkmale, die die Standardbibliothek nicht stabil anbietet.
//!
//! Das einzige Modul des Ressourcenkerns mit Win32-Aufrufen (`unsafe` FFI) — zwei,
//! je einer in einer eigenen kleinen Funktion mit ihrer Invariante. Darüber
//! liegt eine sichere Schicht ([`aenderungszeit`]), die entscheidet, wann ein
//! Wert überhaupt zählt.
//!
//! ## Was gesucht ist
//!
//! Die ChangeTime einer Datei: Das Dateisystem setzt sie bei jeder Änderung von
//! Daten oder Metadaten auf die jetzige Zeit — auch dann, wenn ein Werkzeug danach die
//! Änderungszeit (`LastWriteTime`) auf den alten Wert zurückstellt (`robocopy
//! /COPY:T`, `touch -r`, jedes Werkzeug, das Zeitstempel erhält). Genau dieser Fall
//! ist die Lücke der Stichprobe.

use std::fs::File;
use std::path::Path;

/// Die ChangeTime der Datei, wenn ihr Datenträger sie verlässlich führt — sonst
/// `None`.
///
/// `kanonischer_pfad` ist der Pfad, den `std::fs::canonicalize` geliefert hat
/// (`\\?\C:\…` oder `\\?\UNC\…`).
#[cfg(windows)]
pub(crate) fn aenderungszeit(datei: &File, kanonischer_pfad: &Path) -> Option<i64> {
    if !lokaler_laufwerkspfad(kanonischer_pfad) {
        return None;
    }
    let name = dateisystemname(datei)?;
    if !fuehrt_changetime(&name) {
        return None;
    }
    changetime(datei)
}

/// Mac und Linux führen sie als `ctime`: Der Kern setzt sie bei jeder Änderung, und kein Programm kann sie zurückstellen. Sie kommt
/// in denselben Schritten wie unter Windows heraus. Auf einem Netzlaufwerk zählt sie nicht, aus demselben Grund wie dort.
#[cfg(unix)]
pub(crate) fn aenderungszeit(datei: &File, _kanonischer_pfad: &Path) -> Option<i64> {
    use std::os::unix::fs::MetadataExt as _;

    if !liegt_oertlich(datei) {
        return None;
    }
    let angaben = datei.metadata().ok()?;
    filetime(angaben.ctime(), angaben.ctime_nsec())
}

/// Sekunden und Nanosekunden seit 1970 als 100-ns-Schritte 1601.
#[cfg(any(test, unix))]
fn filetime(sekunden: i64, nanosekunden: i64) -> Option<i64> {
    sekunden
        .checked_add(11_644_473_600)?
        .checked_mul(10_000_000)?
        .checked_add(nanosekunden / 100)
}

/// Liegt die Datei auf einem Datenträger dieses Rechners? Der Mac sagt es selbst.
#[cfg(target_os = "macos")]
fn liegt_oertlich(datei: &File) -> bool {
    datentraeger(datei).is_some_and(|a| a.f_flags & libc::MNT_LOCAL as u32 != 0)
}

/// Linux nennt nur die Art des Dateisystems. Hier stehen die gebräuchlichen örtlichen; bei jeder anderen springt der Hash ein.
#[cfg(target_os = "linux")]
fn liegt_oertlich(datei: &File) -> bool {
    datentraeger(datei).is_some_and(|a| {
        [
            libc::EXT4_SUPER_MAGIC,
            libc::BTRFS_SUPER_MAGIC,
            libc::XFS_SUPER_MAGIC,
            libc::F2FS_SUPER_MAGIC,
            libc::TMPFS_MAGIC,
        ]
        .contains(&a.f_type)
    })
}

#[cfg(all(unix, not(any(target_os = "macos", target_os = "linux"))))]
fn liegt_oertlich(_datei: &File) -> bool {
    false
}

#[cfg(any(target_os = "macos", target_os = "linux"))]
fn datentraeger(datei: &File) -> Option<libc::statfs> {
    use std::os::fd::AsRawFd as _;

    let mut angaben = std::mem::MaybeUninit::<libc::statfs>::uninit();
    // SAFETY: Der Griff gehört `datei` und bleibt für den Aufruf offen; der Zeiger zeigt auf Platz für genau diese Struktur.
    // Gelesen wird sie nur, wenn der Aufruf 0 meldet, dann hat der Kern sie ganz gefüllt.
    unsafe {
        (libc::fstatfs(datei.as_raw_fd(), angaben.as_mut_ptr()) == 0).then(|| angaben.assume_init())
    }
}

/// Liegt der Pfad auf einem lokalen Laufwerksbuchstaben (`\\?\C:\…`)? Eine
/// Netzwerkfreigabe (`\\?\UNC\…`), ein Gerätepfad und ein Datenträger ohne
/// Buchstaben (`\\?\Volume{…}\…`) fallen auf den Hash zurück, auch wenn sie
/// sich als NTFS melden würden: Der Zwischenspeicher einer Freigabe kann eine
/// ältere ChangeTime liefern, als die Datei hat.
#[cfg_attr(not(windows), allow(dead_code))]
fn lokaler_laufwerkspfad(pfad: &Path) -> bool {
    let text = pfad.to_string_lossy();
    let rest: &str = text.strip_prefix(r"\\?\").unwrap_or(&text);
    let mut zeichen = rest.chars();
    matches!(
        (zeichen.next(), zeichen.next(), zeichen.next()),
        (Some(laufwerk), Some(':'), Some('\\' | '/')) if laufwerk.is_ascii_alphabetic()
    )
}

/// Führt dieses Dateisystem die ChangeTime? Nur NTFS und ReFS (ohne Rücksicht
/// auf Groß- und Kleinschreibung); jeder andere Name, auch ein leerer, heißt nein.
#[cfg_attr(not(windows), allow(dead_code))]
fn fuehrt_changetime(dateisystem: &str) -> bool {
    dateisystem.eq_ignore_ascii_case("NTFS") || dateisystem.eq_ignore_ascii_case("ReFS")
}

/// Der Name des Dateisystems, auf dem die Datei liegt („NTFS", „exFAT" …) — oder
/// `None`, wenn die Auskunft verweigert wird (SMB-Freigaben, einige Treiber).
#[cfg(windows)]
fn dateisystemname(datei: &File) -> Option<String> {
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::GetVolumeInformationByHandleW;

    let griff = HANDLE(datei.as_raw_handle());
    // MAX_PATH + 1: die Größe, die die Dokumentation für diesen Puffer nennt.
    let mut name = [0_u16; 261];
    // SAFETY: `griff` ist der Griff von `datei`, die für die Dauer des Aufrufs
    // geborgt ist und offen bleibt. Alle Zeiger außer dem Namenspuffer sind
    // `None` (nicht angefordert); der Puffer ist ein lokales, beschreibbares
    // `[u16]`, dessen Länge der Wrapper als `nFileSystemNameSize` mitgibt — die
    // Funktion schreibt höchstens so viele Zeichen.
    let antwort = unsafe {
        GetVolumeInformationByHandleW(griff, None, None, None, None, Some(&mut name[..]))
    };
    antwort.ok()?;
    let ende = name.iter().position(|&zeichen| zeichen == 0)?;
    Some(String::from_utf16_lossy(&name[..ende]))
}

/// Die ChangeTime aus `FILE_BASIC_INFO`; `0` heißt „nicht geführt".
#[cfg(windows)]
fn changetime(datei: &File) -> Option<i64> {
    use std::ffi::c_void;
    use std::mem::size_of;
    use std::os::windows::io::AsRawHandle;
    use windows::Win32::Foundation::HANDLE;
    use windows::Win32::Storage::FileSystem::{
        FILE_BASIC_INFO, FileBasicInfo, GetFileInformationByHandleEx,
    };

    let griff = HANDLE(datei.as_raw_handle());
    let mut info = FILE_BASIC_INFO::default();
    // SAFETY: `griff` ist der Griff von `datei`, geborgt und offen für die Dauer
    // des Aufrufs. `info` ist ein lokaler, beschreibbarer `FILE_BASIC_INFO`
    // (`#[repr(C)]`, 40 Byte); als Puffergröße geht genau dessen `size_of`
    // mit, die Funktion schreibt nicht darüber hinaus. `FileBasicInfo` ist die
    // Klasse, die diese Struktur füllt.
    let antwort = unsafe {
        GetFileInformationByHandleEx(
            griff,
            FileBasicInfo,
            std::ptr::from_mut(&mut info).cast::<c_void>(),
            size_of::<FILE_BASIC_INFO>() as u32,
        )
    };
    antwort.ok()?;
    (info.ChangeTime != 0).then_some(info.ChangeTime)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Beide Wege zählen vom selben Tag an: Der Rest der Engine rechnet mit der Zeit von Windows.
    #[test]
    fn die_zeit_von_unix_zaehlt_ab_1601() {
        assert_eq!(filetime(0, 0), Some(116_444_736_000_000_000));
        assert_eq!(filetime(1, 200), Some(116_444_736_010_000_002));
        // Vor 1970 und jenseits jeder Uhr.
        assert_eq!(filetime(-11_644_473_600, 0), Some(0));
        assert_eq!(filetime(i64::MAX, 0), None);
    }

    #[test]
    fn nur_ntfs_und_refs_fuehren_die_changetime() {
        for ja in ["NTFS", "ntfs", "ReFS", "REFS", "refs"] {
            assert!(fuehrt_changetime(ja), "{ja} führt die ChangeTime");
        }
        for nein in [
            "exFAT", "FAT", "FAT32", "CDFS", "UDF", "CSVFS", "", "NTFS ", "WSL", "9p",
        ] {
            assert!(
                !fuehrt_changetime(nein),
                "{nein:?} führt sie nicht (Rückfall)"
            );
        }
    }

    #[test]
    fn nur_ein_lokaler_laufwerksbuchstabe_zaehlt() {
        for lokal in [
            r"\\?\C:\musik\a.wav",
            r"\\?\d:\x.flac",
            r"C:\musik\a.wav",
            r"E:/musik/a.wav",
        ] {
            assert!(lokaler_laufwerkspfad(Path::new(lokal)), "{lokal} ist lokal");
        }
        for fremd in [
            r"\\?\UNC\server\freigabe\a.wav",
            r"\\server\freigabe\a.wav",
            r"\\?\Volume{12345678-1234-1234-1234-123456789abc}\a.wav",
            r"\\.\PhysicalDrive0",
            r"musik\a.wav",
            r"\\?\C:",
            "",
        ] {
            assert!(
                !lokaler_laufwerkspfad(Path::new(fremd)),
                "{fremd} ist nicht lokal"
            );
        }
    }

    /// Eine Datei im Temp-Ordner dieser Maschine: Liegt er auf NTFS, muss die
    /// ChangeTime da sein — sonst fiele jede Fassung dieser Maschine auf den
    /// Hash zurück, und die Entscheidung dieses Moduls wäre am Gerät falsch.
    /// Liegt er auf einem anderen Dateisystem, sagt der Test das und prüft nur,
    /// dass keine ChangeTime erfunden wird.
    #[cfg(windows)]
    #[test]
    fn auf_ntfs_gibt_es_eine_changetime_sonst_keine() {
        let pfad =
            std::env::temp_dir().join(format!("hades-dateisystem-{}.bin", std::process::id()));
        std::fs::write(&pfad, b"x").unwrap();
        let kanonisch = std::fs::canonicalize(&pfad).unwrap();
        let datei = File::open(&kanonisch).unwrap();
        let name = dateisystemname(&datei);
        let zeit = aenderungszeit(&datei, &kanonisch);
        drop(datei);
        std::fs::remove_file(&pfad).unwrap();
        eprintln!("Dateisystem des Temp-Ordners: {name:?}, ChangeTime: {zeit:?}");
        match name.as_deref() {
            Some(n) if fuehrt_changetime(n) => {
                assert!(zeit.is_some_and(|z| z > 0), "auf {n} fehlt die ChangeTime");
            }
            _ => assert_eq!(
                zeit, None,
                "ohne verlässliches Dateisystem keine ChangeTime"
            ),
        }
    }

    /// Der Kern der Entscheidung, am Gerät: Inhalt in der Lücke ändern, Länge und
    /// Änderungszeit unangetastet lassen — die ChangeTime wechselt trotzdem.
    #[cfg(windows)]
    #[test]
    fn die_changetime_wechselt_auch_wenn_die_aenderungszeit_zurueckgesetzt_wird() {
        use std::io::{Seek, SeekFrom, Write};

        let pfad =
            std::env::temp_dir().join(format!("hades-dateisystem-ct-{}.bin", std::process::id()));
        std::fs::write(&pfad, vec![7_u8; 1024 * 1024]).unwrap();
        let kanonisch = std::fs::canonicalize(&pfad).unwrap();
        let alt = std::fs::metadata(&pfad).unwrap().modified().unwrap();
        let vorher = aenderungszeit(&File::open(&kanonisch).unwrap(), &kanonisch);
        if vorher.is_none() {
            eprintln!("übersprungen: der Temp-Ordner liegt nicht auf NTFS/ReFS");
            std::fs::remove_file(&pfad).unwrap();
            return;
        }
        // Mehr als ein Zeittick (Windows rundet Dateizeiten auf Ticks von bis
        // zu 15,6 ms), damit „anders" sicher messbar ist.
        std::thread::sleep(std::time::Duration::from_millis(60));
        {
            let mut schreiber = std::fs::OpenOptions::new().write(true).open(&pfad).unwrap();
            schreiber.seek(SeekFrom::Start(300 * 1024)).unwrap();
            schreiber.write_all(&[0xaa; 16]).unwrap();
            schreiber.sync_all().unwrap();
            schreiber.set_modified(alt).unwrap();
        }
        let nachher = aenderungszeit(&File::open(&kanonisch).unwrap(), &kanonisch);
        let zeit_gleich = std::fs::metadata(&pfad).unwrap().modified().unwrap() == alt;
        std::fs::remove_file(&pfad).unwrap();
        assert!(
            zeit_gleich,
            "Vorbedingung: Die Änderungszeit ist zurückgesetzt"
        );
        assert!(
            nachher > vorher,
            "die ChangeTime hat die Änderung nicht gesehen: {vorher:?} -> {nachher:?}"
        );
    }
}
