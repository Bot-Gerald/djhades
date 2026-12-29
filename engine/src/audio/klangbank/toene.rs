//! Die Töne einer Klangbank im Speicher: lesen, warm halten, freigeben, zurückholen. Steuerpfad; der Callback liest nur
//! das Feld.
//!
//! Freigegebene Seiten darf Windows sofort anderswo verwenden. `MEM_RESET_UNDO` holt sie zurück.

use std::fs::File;
use std::io::{self, ErrorKind, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::ptr::NonNull;
use std::sync::atomic::{AtomicBool, AtomicUsize, Ordering};
use std::time::{Duration, SystemTime};

const SEITE: usize = 4096;
/// So viele Bytes gehen auf einmal: Solange Windows Seiten umhängt, wartet jeder Faden, der gerade Speicher anfordert.
const STUECK: usize = 8 << 20;

#[derive(Debug)]
struct Quelle {
    pfad: PathBuf,
    /// Das erste Byte der Töne in der Datei.
    ab: u64,
    stand: SystemTime,
}

/// Ein Feld aus i16, hinter einem Zeiger statt in einem `Box`: Was Windows oder das Zurückholen darin ändert, ändert es
/// hinter keinem lebenden Verweis.
#[derive(Debug)]
pub struct Toene {
    feld: NonNull<[i16]>,
    /// Ohne Quelle (Prüfbänke) ist der Inhalt nie entbehrlich.
    quelle: Option<Quelle>,
    /// So viele Bytes ab der ersten ganzen Seite darf Windows gerade durch Nullen ersetzen.
    entbehrlich: AtomicUsize,
    /// Es hat das getan, und die Datei ist noch nicht wieder gelesen.
    lueckenhaft: AtomicBool,
}

// SICHERHEIT: `Toene` besitzt sein Feld allein, wie ein `Box<[i16]>`. Aus mehreren Fäden wird es nur gelesen; ändern dürfen es
// allein `gib_frei` und `hole_zurueck`, und die verlangen, dass gerade niemand liest.
unsafe impl Send for Toene {}
unsafe impl Sync for Toene {}

impl From<Vec<i16>> for Toene {
    fn from(feld: Vec<i16>) -> Self {
        Self {
            feld: NonNull::from(Box::leak(feld.into_boxed_slice())),
            quelle: None,
            entbehrlich: AtomicUsize::new(0),
            lueckenhaft: AtomicBool::new(false),
        }
    }
}

impl std::ops::Deref for Toene {
    type Target = [i16];
    #[inline(always)]
    fn deref(&self) -> &[i16] {
        // SICHERHEIT: das Feld aus `from`.
        unsafe { self.feld.as_ref() }
    }
}

impl Drop for Toene {
    fn drop(&mut self) {
        // SICHERHEIT: Genau das `Box`, das `from` hergegeben hat, genau einmal.
        drop(unsafe { Box::from_raw(self.feld.as_ptr()) });
    }
}

impl Toene {
    /// Liest `n` Töne ab Byte `ab` der Datei.
    pub fn lies(pfad: &Path, ab: u64, n: usize) -> io::Result<Self> {
        let quelle = Quelle {
            pfad: pfad.to_owned(),
            ab,
            stand: geschrieben(pfad)?,
        };
        let mut feld = leeres_feld(n).ok_or(ErrorKind::OutOfMemory)?;
        fuelle(&mut feld, pfad, ab)?;
        let mut toene = Self::from(feld);
        toene.quelle = Some(quelle);
        Ok(toene)
    }

    /// Liest von jeder Seite einen Wert: Was nicht im Arbeitssatz liegt, ist danach da, bevor der Callback es liest. Alle
    /// 16 MiB eine kurze Pause: Der Zwischenspeicher gehört auch dem Callback.
    pub fn beruehre(&self) {
        for stueck in self.chunks(8 << 20) {
            let summe = stueck.iter().step_by(SEITE / 2).fold(0i16, |s, x| s ^ x);
            std::hint::black_box(summe);
            std::thread::sleep(Duration::from_millis(1));
        }
    }

    /// Anfang und Länge der ganzen Seiten im Inneren. In den angeschnittenen am Rand steht auch, was dem Allokator gehört.
    fn ganze_seiten(&self) -> (*const u8, usize) {
        let ab = self.feld.as_ptr().cast::<u8>().cast_const();
        let vorn = ab.addr().next_multiple_of(SEITE) - ab.addr();
        let innen = (self.feld.len() * size_of::<i16>()).saturating_sub(vorn);
        (ab.wrapping_add(vorn), innen / SEITE * SEITE)
    }

    /// Gibt die Seiten her.
    ///
    /// # Sicherheit
    /// Bis [`Self::hole_zurueck`] gelungen ist, liest niemand diese Töne: Windows darf sie so lange durch Nullen ersetzen.
    pub unsafe fn gib_frei(&self) {
        let (ab, laenge) = self.ganze_seiten();
        let mut entbehrlich = self.quelle.is_some();
        for i in (0..laenge).step_by(STUECK) {
            let (stueck, n) = (ab.wrapping_add(i), STUECK.min(laenge - i));
            // SICHERHEIT: ganze Seiten im Inneren des eigenen Felds, das nach dem Vertrag gerade niemand liest.
            unsafe {
                entbehrlich = entbehrlich && seiten::vergiss(stueck, n);
                seiten::hinaus(stueck, n);
            }
            if entbehrlich {
                self.entbehrlich.store(i + n, Ordering::Relaxed);
            }
        }
    }

    /// Macht die Töne wieder ganz und bringt sie in den Arbeitssatz. Nach einem Fehler sind sie es nicht.
    ///
    /// # Sicherheit
    /// Bis das gelungen ist, liest niemand diese Töne.
    pub unsafe fn hole_zurueck(&self) -> io::Result<()> {
        let (ab, _) = self.ganze_seiten();
        let bis = self.entbehrlich.swap(0, Ordering::Relaxed);
        for i in (0..bis).step_by(STUECK) {
            // SICHERHEIT: genau die Stücke, deren Inhalt `gib_frei` entbehrlich genannt hat.
            if !unsafe { seiten::erinnere(ab.wrapping_add(i), STUECK.min(bis - i)) } {
                self.lueckenhaft.store(true, Ordering::Relaxed);
            }
        }
        let verloren = |_: &&Quelle| self.lueckenhaft.load(Ordering::Relaxed);
        let Some(q) = self.quelle.as_ref().filter(verloren) else {
            self.beruehre();
            return Ok(());
        };
        if geschrieben(&q.pfad)? != q.stand {
            return Err(io::Error::other("die Datei ist inzwischen eine andere"));
        }
        // SICHERHEIT: das eigene Feld; nach dem Vertrag gibt es gerade keinen anderen Verweis darauf.
        fuelle(unsafe { &mut *self.feld.as_ptr() }, &q.pfad, q.ab)?;
        self.lueckenhaft.store(false, Ordering::Relaxed);
        Ok(())
    }
}

/// Die drei Rufe an Windows, je für ganze Seiten eines lebenden, eigenen Felds.
#[cfg(windows)]
mod seiten {
    use windows::Win32::System::Memory::{
        MEM_RESET, MEM_RESET_UNDO, PAGE_NOACCESS, VirtualAlloc, VirtualUnlock,
    };

    /// `MEM_RESET`: „The pages should not be read from or written to the paging file.“ Den Schutz beachtet der Ruf dabei
    /// nicht, verlangt aber einen gültigen Wert.
    pub(super) unsafe fn vergiss(ab: *const u8, n: usize) -> bool {
        // SICHERHEIT: siehe Modul; reserviert oder verschoben wird nichts.
        !unsafe { VirtualAlloc(Some(ab.cast()), n, MEM_RESET, PAGE_NOACCESS) }.is_null()
    }

    /// `MEM_RESET_UNDO`, nur nach einem gelungenen [`vergiss`]. `true`: „all data in the specified address range is intact“;
    /// sonst stehen irgendwo darin Nullen.
    pub(super) unsafe fn erinnere(ab: *const u8, n: usize) -> bool {
        // SICHERHEIT: wie oben.
        !unsafe { VirtualAlloc(Some(ab.cast()), n, MEM_RESET_UNDO, PAGE_NOACCESS) }.is_null()
    }

    /// Seiten, die niemand gesperrt hat, nimmt `VirtualUnlock` nur aus dem Arbeitssatz und meldet dafür ERROR_NOT_LOCKED:
    /// Der Fehler ist hier der Erfolg (Microsoft, „VirtualUnlock“, Remarks).
    pub(super) unsafe fn hinaus(ab: *const u8, n: usize) {
        // SICHERHEIT: siehe Modul; am Inhalt ändert das nichts.
        let _ = unsafe { VirtualUnlock(ab.cast(), n) };
    }
}

#[cfg(not(windows))]
mod seiten {
    pub(super) unsafe fn vergiss(_: *const u8, _: usize) -> bool {
        false
    }
    pub(super) unsafe fn erinnere(_: *const u8, _: usize) -> bool {
        true
    }
    pub(super) unsafe fn hinaus(_: *const u8, _: usize) {}
}

fn geschrieben(pfad: &Path) -> io::Result<SystemTime> {
    std::fs::metadata(pfad)?.modified()
}

/// Ein genulltes Feld; `None`, wenn der Speicher nicht reicht. Seine Seiten entstehen erst, wenn das Lesen sie beschreibt.
fn leeres_feld(n: usize) -> Option<Vec<i16>> {
    let form = std::alloc::Layout::array::<i16>(n).ok()?;
    if n == 0 {
        return Some(Vec::new());
    }
    // SICHERHEIT: `form` ist größer als null.
    let ab = unsafe { std::alloc::alloc_zeroed(form) }.cast::<i16>();
    // SICHERHEIT: nicht null, vom selben Allokator und mit der Form eines `Vec<i16>` aus n Werten; lauter Nullbits sind
    // gültige i16.
    (!ab.is_null()).then(|| unsafe { Vec::from_raw_parts(ab, n, n) })
}

/// Liest die Töne ab Byte `ab` geradewegs in das Feld, in zwei Hälften zugleich. Eine Bank lädt erst, wenn jemand sie anfasst;
/// so lange wartet ihr erster Ton, darum lesen zwei zugleich.
fn fuelle(feld: &mut [i16], pfad: &Path, ab: u64) -> io::Result<()> {
    let bytes = size_of_val(feld);
    // SICHERHEIT: derselbe Bereich, so lange ausgeliehen wie `feld`; ein Byte braucht keine Ausrichtung, und jedes Bitmuster
    // ist ein gültiges i16.
    let roh = unsafe { std::slice::from_raw_parts_mut(feld.as_mut_ptr().cast::<u8>(), bytes) };
    let lies = |stueck: &mut [u8], ab: u64| -> io::Result<()> {
        let mut f = File::open(pfad)?;
        f.seek(SeekFrom::Start(ab))?;
        f.read_exact(stueck)
    };
    let (vorn, hinten) = roh.split_at_mut(bytes / 2);
    let mitte = ab + vorn.len() as u64;
    std::thread::scope(|s| {
        let zweiter = std::thread::Builder::new().spawn_scoped(s, || lies(hinten, mitte))?;
        let erster = lies(vorn, ab);
        let zweiter = zweiter
            .join()
            .unwrap_or_else(|_| Err(ErrorKind::Other.into()));
        erster.and(zweiter)
    })?;
    // Die Datei ist little-endian wie dieser Rechner; hier kostet die Zeile nichts.
    feld.iter_mut().for_each(|x| *x = i16::from_le(*x));
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zurueck(toene: &Toene) -> io::Result<()> {
        // SICHERHEIT: Diese Töne kennt nur der Test, der gerade ruft.
        unsafe { toene.hole_zurueck() }
    }

    fn hergeben(toene: &Toene) {
        // SICHERHEIT: wie in `zurueck`.
        unsafe { toene.gib_frei() }
    }

    /// Freigeben und zurückholen ändern keinen Ton. Verliert Windows unterwegs etwas, kommt es aus der Datei wieder; ist sie
    /// weg oder eine andere, gibt es einen Fehler und nie falsche Töne.
    #[test]
    fn freigegebene_toene_kommen_ganz_zurueck() {
        let ordner = crate::testordner::Testordner::neu("klangbank-toene");
        let pfad = ordner.join("toene.bin");
        let soll: Vec<i16> = (0..300_001i32)
            .map(|i| i.wrapping_mul(31_337) as i16)
            .collect();
        let mut bytes = vec![0xAA; 44];
        bytes.extend(soll.iter().flat_map(|x| x.to_le_bytes()));
        std::fs::write(&pfad, &bytes).unwrap();
        let toene = Toene::lies(&pfad, 44, soll.len()).unwrap();
        assert_eq!(*toene, *soll);

        let laenge = toene.ganze_seiten().1;
        assert!(laenge.is_multiple_of(SEITE) && laenge + 2 * SEITE > bytes.len() - 44);
        for _ in 0..3 {
            hergeben(&toene);
            let entbehrlich = toene.entbehrlich.load(Ordering::Relaxed);
            assert_eq!(entbehrlich, if cfg!(windows) { laenge } else { 0 });
            zurueck(&toene).unwrap();
            assert_eq!(*toene, *soll);
        }

        let verliere = || {
            hergeben(&toene);
            let ab = toene.ganze_seiten().0.cast_mut();
            // SICHERHEIT: ganze Seiten im eigenen Feld, auf das gerade niemand verweist.
            unsafe { ab.write_bytes(0, laenge / 2) };
            toene.lueckenhaft.store(true, Ordering::Relaxed);
        };
        verliere();
        zurueck(&toene).unwrap();
        assert_eq!(*toene, *soll);

        verliere();
        let datei = File::options().write(true).open(&pfad).unwrap();
        datei
            .set_modified(SystemTime::now() + Duration::from_secs(60))
            .unwrap();
        assert!(zurueck(&toene).is_err(), "eine andere Datei");
        drop(datei);
        std::fs::remove_file(&pfad).unwrap();
        assert!(zurueck(&toene).is_err(), "keine Datei");
    }

    /// Ohne Datei ist nichts entbehrlich: Eine Prüfbank geht nur aus dem Arbeitssatz.
    #[test]
    fn ohne_datei_bleibt_der_inhalt() {
        let soll: Vec<i16> = (0..100_000).map(|i| (i % 251) as i16).collect();
        let toene = Toene::from(soll.clone());
        hergeben(&toene);
        assert_eq!(toene.entbehrlich.load(Ordering::Relaxed), 0);
        assert_eq!(*toene, *soll);
        zurueck(&toene).unwrap();
        assert_eq!(*toene, *soll);
        assert!(Toene::from(Vec::new()).is_empty());
    }
}
