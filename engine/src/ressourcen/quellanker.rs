//! Der Griff einer gehaltenen Quelle.
//!
//! Ein Deck liest seinen Track in Bloecken; oeffnete jeder Block die Datei ueber
//! ihren Pfad neu, koennten sich zwei Fassungen mischen. Eine Erkennung
//! (ChangeTime, Probe, Hash) schliesst das nicht aus, solange ein fremder Schreiber
//! offen ist: Nach der Doku des Betriebssystems ist ein Zeitstempel erst richtig,
//! wenn der Griff geschlossen wird, der geschrieben hat. Kohaerenz kann nur ein
//! Griff erzwingen.

use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::sync::Arc;

use symphonia::core::io::MediaSource;

use super::dateifassung::{Dateifassung, Fassungsfehler, lies_einmal};

/// `FILE_SHARE_READ` (1) und `FILE_SHARE_DELETE` (4) — ohne `FILE_SHARE_WRITE`
/// (2). Werte nach `winnt.h` und der Doku von `OpenOptionsExt::share_mode`.
#[cfg(windows)]
const SHARE_LESEN_UND_LOESCHEN: u32 = 1 | 4;

/// `ERROR_SHARING_VIOLATION` aus `winerror.h`.
#[cfg(windows)]
const FEHLER_SHARING_VIOLATION: i32 = 32;

/// Der Griff einer gehaltenen Quelle. Geteilt wird er als `Arc<Quellanker>`: Das
/// Deck haelt einen, jeder laufende Blockjob hoechstens fuer die Dauer seiner
/// Arbeit einen weiteren.
#[derive(Debug)]
pub struct Quellanker {
    datei: File,
    kanonischer_pfad: PathBuf,
}

impl Quellanker {
    /// Nimmt die Lease: ein einziger Versuch, ohne Warten (das Warten mit
    /// Wiederholung gehoert zum async Aufrufer, `Laufzeitbroker::quelle_halten`).
    ///
    /// Gelingt das Oeffnen ohne `FILE_SHARE_WRITE` nicht, weil ein anderes
    /// Programm die Datei zum Schreiben offen hat, ist das
    /// [`Fassungsfehler::Belegt`]. Ein Sharing-Fehler, den auch ein gewoehnliches
    /// Oeffnen haette (ein Programm, das die Datei ganz fuer sich haelt), ist
    /// dagegen ein gewoehnlicher Lesefehler — der Satz ueber den Schreiber waere
    /// dort falsch.
    pub fn oeffnen(pfad: &Path) -> Result<Self, Fassungsfehler> {
        let fehler = |e: io::Error| Fassungsfehler::NichtLesbar(e.to_string());
        let kanonischer_pfad = std::fs::canonicalize(pfad).map_err(fehler)?;
        let datei = match oeffne_ohne_schreibfreigabe(&kanonischer_pfad) {
            Ok(datei) => datei,
            Err(e) if ist_sharing_fehler(&e) => {
                return Err(match File::open(&kanonischer_pfad) {
                    Ok(_) => Fassungsfehler::Belegt,
                    Err(anderer) => fehler(anderer),
                });
            }
            Err(e) => return Err(fehler(e)),
        };
        if !datei.metadata().map_err(fehler)?.is_file() {
            return Err(Fassungsfehler::NichtLesbar(
                "Quelle ist keine regulaere Datei".into(),
            ));
        }
        Ok(Self {
            datei,
            kanonischer_pfad,
        })
    }

    /// Die Kontrolle dieser Generation: Laenge, Zeit, ChangeTime und Probe der
    /// Datei, die der Griff haelt — nicht der, die der Pfad gerade traegt. Billig
    /// (rund 0,4 ms), ohne Hash.
    pub fn fassung(&self) -> Result<Dateifassung, Fassungsfehler> {
        Dateifassung::lesen_aus_griff(&self.datei, self.kanonischer_pfad.clone())
    }

    /// Die Fassung, aus der ein Schluessel wird, unter dem Griff bestimmt: wie
    /// [`Self::fassung`], und auf einem Datentraeger ohne ChangeTime zusaetzlich
    /// der Hash ueber alle Bytes. Laeuft im budgetierten Worker; `soll_abbrechen`
    /// wird zwischen den Hashstuecken gefragt.
    pub fn fassung_voll(
        &self,
        soll_abbrechen: &mut dyn FnMut() -> bool,
    ) -> Result<Dateifassung, Fassungsfehler> {
        Dateifassung::lesen_voll_aus_griff(
            &self.datei,
            self.kanonischer_pfad.clone(),
            soll_abbrechen,
        )
    }
}

/// Wer sie besitzt, haelt die Datei; fallen lassen gibt sie frei.
#[derive(Clone, Debug)]
pub struct Quellenhaltung {
    anker: Arc<Quellanker>,
    fassung: Dateifassung,
}

impl Quellenhaltung {
    /// Nimmt die Lease und bestimmt die Fassung unter ihr (ein Versuch, siehe
    /// [`Quellanker::oeffnen`]). Laeuft im budgetierten Worker.
    pub fn nehmen(
        pfad: &Path,
        soll_abbrechen: &mut dyn FnMut() -> bool,
    ) -> Result<Self, Fassungsfehler> {
        let anker = Arc::new(Quellanker::oeffnen(pfad)?);
        let fassung = anker.fassung_voll(soll_abbrechen)?;
        Ok(Self { anker, fassung })
    }

    pub fn fassung(&self) -> &Dateifassung {
        &self.fassung
    }

    /// Die Lease selbst, fuer den, der sie an eine laenger lebende Quelle haengt
    /// (das Deck).
    pub fn anker(&self) -> &Arc<Quellanker> {
        &self.anker
    }
}

/// Mit Sperre gegen fremdes Schreiben, soweit das Betriebssystem sie kennt.
#[cfg(windows)]
fn oeffne_ohne_schreibfreigabe(pfad: &Path) -> io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(SHARE_LESEN_UND_LOESCHEN)
        .open(pfad)
}

/// Ohne Windows gibt es diesen Share-Modus nicht: Der Griff haelt die Datei
/// dann nur fuer das Ersetzen per rename, ohne Schreibsperre.
#[cfg(not(windows))]
fn oeffne_ohne_schreibfreigabe(pfad: &Path) -> io::Result<File> {
    File::open(pfad)
}

#[cfg(windows)]
fn ist_sharing_fehler(fehler: &io::Error) -> bool {
    fehler.raw_os_error() == Some(FEHLER_SHARING_VIOLATION)
}

#[cfg(not(windows))]
fn ist_sharing_fehler(_fehler: &io::Error) -> bool {
    false
}

/// Die Bytes einer Ladegeneration als Quelle fuer den Decoder: ein
/// positionaler Leser ueber den geteilten Griff. Jeder Leser hat seine eigene
/// Stelle, der Griff hat keine, auf die es ankaeme.
///
/// Die Quelle endet an der Laenge der Generation, auch wenn die Datei
/// hinter dem Griff laenger geworden ist (ohne Windows, wo kein Share-Modus
/// das Schreiben aussperrt).
pub struct GriffQuelle {
    anker: Arc<Quellanker>,
    stelle: u64,
    laenge: u64,
}

impl GriffQuelle {
    pub fn neu(anker: Arc<Quellanker>, laenge: u64) -> Self {
        Self {
            anker,
            stelle: 0,
            laenge,
        }
    }
}

impl Read for GriffQuelle {
    fn read(&mut self, puffer: &mut [u8]) -> io::Result<usize> {
        let uebrig = self.laenge.saturating_sub(self.stelle);
        let erlaubt = usize::try_from(uebrig).map_or(puffer.len(), |n| n.min(puffer.len()));
        if erlaubt == 0 {
            return Ok(0);
        }
        let gelesen = lies_einmal(&self.anker.datei, self.stelle, &mut puffer[..erlaubt])?;
        self.stelle += gelesen as u64;
        Ok(gelesen)
    }
}

impl Seek for GriffQuelle {
    fn seek(&mut self, ziel: SeekFrom) -> io::Result<u64> {
        let neu = match ziel {
            SeekFrom::Start(stelle) => Some(stelle),
            SeekFrom::End(abstand) => self.laenge.checked_add_signed(abstand),
            SeekFrom::Current(abstand) => self.stelle.checked_add_signed(abstand),
        };
        let neu = neu.ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidInput,
                "Seek vor den Anfang der Quelle",
            )
        })?;
        self.stelle = neu;
        Ok(neu)
    }
}

impl MediaSource for GriffQuelle {
    fn is_seekable(&self) -> bool {
        true
    }

    fn byte_len(&self) -> Option<u64> {
        Some(self.laenge)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn temp(name: &str) -> PathBuf {
        std::env::temp_dir().join(format!("hades-anker-{}-{name}", std::process::id()))
    }

    fn inhalt(bytes: usize) -> Vec<u8> {
        (0..bytes)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
            .collect()
    }

    /// Solange der Griff lebt, kann niemand sonst in die Datei schreiben — und
    /// danach wieder. Umbenennen und Lesen bleiben dabei erlaubt.
    #[cfg(windows)]
    #[test]
    fn der_griff_sperrt_fremdes_schreiben_und_gibt_es_beim_schliessen_frei() {
        let pfad = temp("sperre.bin");
        std::fs::write(&pfad, inhalt(10_000)).unwrap();
        let kanonisch = std::fs::canonicalize(&pfad).unwrap();

        let anker = Quellanker::oeffnen(&kanonisch).unwrap();

        // Fremdes Schreiben scheitert mit einem Sharing-Fehler ...
        let schreiben = std::fs::OpenOptions::new().write(true).open(&kanonisch);
        let fehler = schreiben.expect_err("Schreiben waehrend der Sperre muss scheitern");
        assert_eq!(
            fehler.raw_os_error(),
            Some(FEHLER_SHARING_VIOLATION),
            "{fehler}"
        );
        let anhaengen = std::fs::OpenOptions::new().append(true).open(&kanonisch);
        assert!(anhaengen.is_err(), "auch Anhaengen scheitert");

        // ... Lesen aber bleibt erlaubt (Wellen, Analyse, Export per Pfad) ...
        assert_eq!(std::fs::read(&kanonisch).unwrap().len(), 10_000);
        assert!(Dateifassung::lesen(&kanonisch).is_ok());

        // ... und der Griff haelt die Datei in sich kohaerent.
        assert!(anker.fassung().is_ok());

        drop(anker);
        // Nach dem Schliessen darf wieder in place geschrieben werden.
        let mut schreiber = std::fs::OpenOptions::new()
            .write(true)
            .open(&kanonisch)
            .expect("nach dem Schliessen ist die Datei wieder beschreibbar");
        io::Write::write_all(&mut schreiber, b"x").unwrap();
        drop(schreiber);
        std::fs::remove_file(&pfad).unwrap();
    }

    /// Ersetzen per rename waehrend der Griff lebt: Der Pfad traegt danach
    /// eine andere Datei; der Griff liest weiter die alte, bitgleich, und seine
    /// Fassung bleibt dieselbe.
    #[cfg(windows)]
    #[test]
    fn nach_dem_ersetzen_per_rename_liest_der_griff_die_alte_datei_bitgleich() {
        let pfad = temp("ersetzt.bin");
        let neu = temp("ersetzt-neu.bin");
        let alt_bytes = inhalt(300_000);
        std::fs::write(&pfad, &alt_bytes).unwrap();
        let kanonisch = std::fs::canonicalize(&pfad).unwrap();
        let anker = Arc::new(Quellanker::oeffnen(&kanonisch).unwrap());
        let vorher = anker.fassung().unwrap();

        // Ein anderes Programm ersetzt die Datei: gleiche Laenge, andere Bytes.
        let neue_bytes: Vec<u8> = alt_bytes.iter().map(|b| !b).collect();
        std::fs::write(&neu, &neue_bytes).unwrap();
        std::fs::rename(&neu, &kanonisch).expect("Ersetzen per rename muss erlaubt bleiben");
        assert_eq!(
            std::fs::read(&kanonisch).unwrap(),
            neue_bytes,
            "der Pfad traegt jetzt die neue"
        );

        let mut quelle = GriffQuelle::neu(Arc::clone(&anker), vorher.laenge);
        let mut gelesen = Vec::new();
        quelle.read_to_end(&mut gelesen).unwrap();
        assert_eq!(
            gelesen, alt_bytes,
            "der Griff liest die alte Fassung bitgleich"
        );
        assert_eq!(
            anker.fassung().unwrap(),
            vorher,
            "seine Fassung ist dieselbe geblieben"
        );
        // Der Pfad dagegen traegt eine andere Fassung.
        assert_ne!(Dateifassung::lesen(&kanonisch).unwrap(), vorher);

        drop(quelle);
        drop(anker);
        std::fs::remove_file(&pfad).unwrap();
    }

    /// Ein fremder Schreibgriff ist vor dem Oeffnen offen: Der Griff wird
    /// nicht gewaehrt — `Belegt`, kein Rueckfall ohne Sperre. Schliesst der
    /// Schreiber, gelingt es.
    #[cfg(windows)]
    #[test]
    fn mit_fremdem_schreibgriff_wird_der_griff_nicht_gewaehrt() {
        let pfad = temp("fremd.bin");
        std::fs::write(&pfad, inhalt(10_000)).unwrap();
        let kanonisch = std::fs::canonicalize(&pfad).unwrap();
        let fremd = std::fs::OpenOptions::new()
            .write(true)
            .open(&kanonisch)
            .unwrap();

        let fehler = Quellanker::oeffnen(&kanonisch).expect_err("ein offener Schreiber sperrt");
        assert_eq!(fehler, Fassungsfehler::Belegt);
        let haltung = Quellenhaltung::nehmen(&kanonisch, &mut || false)
            .expect_err("auch die Haltung wird abgelehnt");
        assert_eq!(haltung, Fassungsfehler::Belegt);
        assert!(
            fehler.to_string().contains("von einem anderen Programm"),
            "der Satz fuer den Menschen: {fehler}"
        );

        drop(fremd);
        assert!(
            Quellanker::oeffnen(&kanonisch).is_ok(),
            "nach dem Schliessen des Schreibers gelingt es"
        );
        std::fs::remove_file(&pfad).unwrap();
    }

    /// Ein Programm, das die Datei ganz fuer sich haelt (Share-Modus 0),
    /// verweigert auch ein gewoehnliches Oeffnen: Das ist kein „wird gerade
    /// geschrieben“ und darum auch nicht `Belegt` — der Satz ueber den Schreiber
    /// waere dort falsch.
    #[cfg(windows)]
    #[test]
    fn ein_exklusiver_halter_ist_kein_schreiber() {
        use std::os::windows::fs::OpenOptionsExt;
        let pfad = temp("exklusiv.bin");
        std::fs::write(&pfad, inhalt(1_000)).unwrap();
        let kanonisch = std::fs::canonicalize(&pfad).unwrap();
        let halter = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&kanonisch)
            .unwrap();

        let fehler = Quellanker::oeffnen(&kanonisch).expect_err("exklusiv gehalten");
        assert!(
            matches!(fehler, Fassungsfehler::NichtLesbar(_)),
            "ein Lesefehler, nicht Belegt: {fehler:?}"
        );
        drop(halter);
        assert!(Quellanker::oeffnen(&kanonisch).is_ok());
        std::fs::remove_file(&pfad).unwrap();
    }

    /// Die Fassung unter dem Griff ist die der Pfadlesung — fuer eine ruhende
    /// Datei Bit fuer Bit —, auch im Rueckfall auf den Hash (ohne ChangeTime).
    #[test]
    fn die_fassung_unter_dem_griff_gleicht_der_pfadfassung() {
        for ohne_changetime in [false, true] {
            let pfad = temp(if ohne_changetime {
                "haltung-hash.bin"
            } else {
                "haltung-ntfs.bin"
            });
            std::fs::write(&pfad, inhalt(700_000)).unwrap();
            let kanonisch = std::fs::canonicalize(&pfad).unwrap();
            super::super::dateifassung::setze_ohne_aenderungszeit(&kanonisch, ohne_changetime);

            let haltung = Quellenhaltung::nehmen(&kanonisch, &mut || false).unwrap();
            let pfadfassung = Dateifassung::lesen_voll(&kanonisch, &mut || false).unwrap();
            assert_eq!(haltung.fassung(), &pfadfassung);
            // Genau dort ein Hash, wo es keine ChangeTime gibt.
            assert_eq!(
                haltung.fassung().inhaltshash.is_some(),
                haltung.fassung().aenderungszeit.is_none(),
                "der Hash steht genau dort, wo es keine ChangeTime gibt"
            );
            if ohne_changetime {
                assert!(
                    haltung.fassung().inhaltshash.is_some(),
                    "der erzwungene Rueckfall bestimmt den Hash"
                );
            }
            assert_eq!(
                haltung.fassung().inhaltshash,
                pfadfassung.inhaltshash,
                "und ist derselbe Hash"
            );
            assert_eq!(
                haltung.anker().fassung().unwrap(),
                *haltung.fassung(),
                "die billige Kontrolle des Griffs stimmt mit ihr ueberein"
            );
            // Der Abbruch kommt mitten im Hash an — und gibt den Griff frei.
            if ohne_changetime {
                let mut gefragt = 0;
                let abgebrochen = Quellenhaltung::nehmen(&kanonisch, &mut || {
                    gefragt += 1;
                    gefragt > 1
                });
                assert_eq!(abgebrochen.unwrap_err(), Fassungsfehler::Abgebrochen);
            }
            super::super::dateifassung::setze_ohne_aenderungszeit(&kanonisch, false);
            drop(haltung);
            std::fs::remove_file(&pfad).unwrap();
        }
    }

    /// Die Quelle liest positional, endet an der Laenge der Generation und
    /// kennt Seek in alle Richtungen.
    #[test]
    fn die_griffquelle_liest_positional_und_endet_an_der_laenge() {
        let pfad = temp("quelle.bin");
        let bytes = inhalt(5_000);
        std::fs::write(&pfad, &bytes).unwrap();
        let kanonisch = std::fs::canonicalize(&pfad).unwrap();
        let anker = Arc::new(Quellanker::oeffnen(&kanonisch).unwrap());
        // Die Generation ist nur 4 000 Byte lang, auch wenn die Datei 5 000 hat.
        let mut quelle = GriffQuelle::neu(Arc::clone(&anker), 4_000);
        assert_eq!(quelle.byte_len(), Some(4_000));
        assert!(quelle.is_seekable());

        let mut puffer = [0_u8; 100];
        assert_eq!(quelle.seek(SeekFrom::Start(1_000)).unwrap(), 1_000);
        quelle.read_exact(&mut puffer).unwrap();
        assert_eq!(&puffer[..], &bytes[1_000..1_100]);
        assert_eq!(quelle.seek(SeekFrom::Current(-50)).unwrap(), 1_050);
        quelle.read_exact(&mut puffer).unwrap();
        assert_eq!(&puffer[..], &bytes[1_050..1_150]);
        assert_eq!(quelle.seek(SeekFrom::End(-10)).unwrap(), 3_990);
        let mut rest = Vec::new();
        quelle.read_to_end(&mut rest).unwrap();
        assert_eq!(
            rest,
            &bytes[3_990..4_000],
            "die Quelle endet an der Laenge der Generation"
        );
        assert!(
            quelle.seek(SeekFrom::Current(-5_000)).is_err(),
            "vor den Anfang gibt es kein Seek"
        );

        // Zwei Leser ueber denselben Griff stoeren einander nicht.
        let mut a = GriffQuelle::neu(Arc::clone(&anker), 5_000);
        let mut b = GriffQuelle::neu(Arc::clone(&anker), 5_000);
        a.seek(SeekFrom::Start(10)).unwrap();
        b.seek(SeekFrom::Start(2_000)).unwrap();
        let mut pa = [0_u8; 20];
        let mut pb = [0_u8; 20];
        a.read_exact(&mut pa).unwrap();
        b.read_exact(&mut pb).unwrap();
        a.read_exact(&mut pa).unwrap();
        assert_eq!(&pa[..], &bytes[30..50]);
        assert_eq!(&pb[..], &bytes[2_000..2_020]);
        drop((quelle, a, b, anker));
        std::fs::remove_file(&pfad).unwrap();
    }
}
