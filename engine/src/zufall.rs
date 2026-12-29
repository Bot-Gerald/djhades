//! Zufall aus dem Betriebssystem: Sitzungstoken, Nonce, Kennungen.
//!
//! Unter Windows über die ohnehin vorhandene Kiste `windows`, sonst aus `/dev/urandom`. Die Datei hängt an nichts anderem im
//! Baum, der MCP-Adapter bindet sie mit `#[path]` ein.

use std::io;

/// Füllt `bytes` ganz mit Zufall aus dem bevorzugten Generator des Systems.
///
/// Ein Ausfall ist ein Fehler, nie ein schwacher Ersatz: Was ohne Zufall geschieht, entscheidet der Aufrufer (kein Token, keine
/// Nonce). Im Fehlerfall ist der Inhalt von `bytes` unbestimmt.
#[cfg(windows)]
pub fn fuelle(bytes: &mut [u8]) -> io::Result<()> {
    use windows::Win32::Security::Cryptography::{
        BCRYPT_USE_SYSTEM_PREFERRED_RNG, BCryptGenRandom,
    };
    // SAFETY: Zeiger und Länge kommen aus demselben Slice. Mit diesem Schalter verlangt Windows statt eines Griffs auf einen
    // Algorithmus die Null (`None`) und nimmt seinen eigenen Generator.
    let status = unsafe { BCryptGenRandom(None, bytes, BCRYPT_USE_SYSTEM_PREFERRED_RNG) };
    if status.is_ok() {
        Ok(())
    } else {
        Err(io::Error::other(format!(
            "BCryptGenRandom meldet {:#010x}",
            status.0
        )))
    }
}

/// Füllt `bytes` ganz mit Zufall; `read_exact` meldet eine zu kurze Lesung als Fehler.
#[cfg(not(windows))]
pub fn fuelle(bytes: &mut [u8]) -> io::Result<()> {
    use std::io::Read as _;
    std::fs::File::open("/dev/urandom")?.read_exact(bytes)
}

#[cfg(test)]
mod tests {
    use super::fuelle;

    /// Gefüllt wird das ganze Stück, und jede Ziehung ist eine andere. Eine Quelle, die nur den Anfang füllt oder Nullen
    /// liefert, fiele an den Vierteln und an der Bitzahl auf.
    #[test]
    fn jede_ziehung_fuellt_alles_und_ist_neu() {
        let mut a = [0u8; 4096];
        let mut b = [0u8; 4096];
        fuelle(&mut a).expect("Zufall");
        fuelle(&mut b).expect("Zufall");
        assert_ne!(a, b);
        for viertel in a.chunks(1024) {
            let gesetzt: u32 = viertel.iter().map(|x| x.count_ones()).sum();
            // 8192 Bits, im Mittel 4096, Streuung 45: acht Streuungen Abstand trifft kein echter Zufall.
            assert!((3734..=4458).contains(&gesetzt), "{gesetzt} von 8192 Bits");
        }
        // Kontrolle: Ein nur zur Hälfte gefülltes Stück bestünde diese Prüfung nicht.
        a[2048..].fill(0);
        assert!(
            a.chunks(1024)
                .any(|v| v.iter().all(|x| x.count_ones() == 0))
        );
    }

    #[test]
    fn ein_leeres_stueck_ist_kein_fehler() {
        assert!(fuelle(&mut []).is_ok());
    }
}
