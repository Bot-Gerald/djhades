//! Fuer Dateien, die noch keinem Projekt zugeordnet sind, dient `Dateifassung` als ehrlich benannter prozesslokaler Ersatz. Sie
//! traegt kanonischen Pfad, Laenge, hochaufgeloeste Aenderungszeit und eine Inhaltsprobe.
//!
//! - Auf NTFS und ReFS die ChangeTime des Dateisystems (`dateisystem.rs`), ohne zusaetzliches Lesen der Datei.
//! - Sonst — exFAT, FAT, Netzwerkfreigaben, alles, was sich nicht eindeutig meldet — ein Hash ueber alle Bytes
//!   (`inhaltshash.rs`), bestimmt von [`Dateifassung::lesen_voll_aus_griff`] (unter dem Griff, den der Aufrufer fuer seine Arbeit
//!   haelt; die Pfadfassung `lesen_voll` bleibt fuer Proben): einmal beim Laden aufs Deck, bei der Fassungsbestimmung einer Wellen-
//!   oder Analyseanfrage und zu Exportbeginn, nie je PCM-Block. Es gibt auf diesen Datentraegern bewusst keinen Merker je
//!   Pfad ueber Ladungen hinweg.

use std::fmt;
use std::fs::File;
use std::path::{Path, PathBuf};
use std::time::UNIX_EPOCH;

use super::Quellschluessel;
use super::dateisystem;
use super::inhaltshash::Inhaltshash;

/// Der Algorithmusname einer Fassung mit ChangeTime. Er steht nur hier.
///
/// Ein anderer Name ist eine andere Identitaet.
const ALGORITHMUS_AENDERUNGSZEIT: &str = "path-size-mtime-ctime-probe-v3";

/// Der Name einer Fassung ohne ChangeTime, mit Hash ueber alle Bytes. Eine
/// andere Zusammensetzung des Fingerprints heisst anders: Ein NTFS-Schluessel
/// und ein Hash-Schluessel koennen einander nie treffen.
const ALGORITHMUS_HASH: &str = "path-size-mtime-probe-hash-v3";

/// Groesse eines Probefensters.
const PROBE_FENSTER_BYTES: u64 = 64 * 1024;

/// Bis zu dieser Laenge (drei Fenster) wird die ganze Datei gelesen: Die
/// drei Fenster wuerden sie ohnehin fast ganz abdecken.
const PROBE_VOLL_BIS: u64 = 3 * PROBE_FENSTER_BYTES;

/// Lesestueck des Vollhashes. Ein Stueck ist der ganze Arbeitsspeicher der
/// Bestimmung: Egal wie gross die Datei ist, der Puffer waechst nicht mit.
const HASH_STUECK_BYTES: usize = 256 * 1024;

/// So viel Arbeitsspitze meldet ein Brokerjob fuer eine Fassungsbestimmung an:
/// das Probefenster (64 KiB), ein Hashstueck (256 KiB) und Luft.
pub const FASSUNG_ARBEIT_MAX_BYTES: u64 = 512 * 1024;

#[derive(Clone, Debug)]
pub struct Dateifassung {
    pub kanonischer_pfad: PathBuf,
    pub laenge: u64,
    pub geaendert_ns: i128,
    /// Die ChangeTime des Dateisystems (FILETIME), wenn der Datentraeger sie
    /// verlaesslich fuehrt (NTFS, ReFS) — sonst `None`, und der Hash springt ein.
    pub aenderungszeit: Option<i64>,
    pub inhaltsprobe: u128,
    /// Hash ueber alle Bytes — nur nach [`Dateifassung::lesen_voll`] und nur
    /// auf Datentraegern ohne verlaessliche ChangeTime.
    pub inhaltshash: Option<u128>,
}

/// Strikter Vergleich: alles, was die billige Lesung (`lesen`) bestimmt — Pfad,
/// Laenge, Aenderungszeit, ChangeTime, Probe. Der Hash zaehlt nicht mit (siehe
/// Kopf der Datei).
impl PartialEq for Dateifassung {
    fn eq(&self, anderes: &Self) -> bool {
        self.kanonischer_pfad == anderes.kanonischer_pfad
            && self.laenge == anderes.laenge
            && self.geaendert_ns == anderes.geaendert_ns
            && self.aenderungszeit == anderes.aenderungszeit
            && self.inhaltsprobe == anderes.inhaltsprobe
    }
}

impl Eq for Dateifassung {}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Fassungsfehler {
    NichtLesbar(String),
    KeineAenderungszeit(String),
    UngueltigerFingerprint,
    UngueltigeDecoderrevision,
    Abgebrochen,
    /// Die Fassung stammt aus der billigen Lesung eines Datentraegers ohne
    /// ChangeTime: Sie hat keinen Hash und darum keinen Schluessel. Ein Aufrufer,
    /// der einen Schluessel braucht, bestimmt sie mit `lesen_voll`.
    OhneInhaltsnachweis,
    /// Ein anderes Programm hat die Datei zum Schreiben offen: Der Griff ohne
    /// `FILE_SHARE_WRITE` (`quellanker.rs`) ist nicht zu bekommen, und eine Fassung
    /// unter einem offenen Schreiber waere keine — der Zeitstempel ist erst richtig,
    /// wenn dessen Griff geschlossen wird. Die Arbeit wird abgelehnt, nicht mit einem
    /// Warnsatz zugelassen.
    Belegt,
}

pub const BELEGT_SATZ: &str =
    "Die Datei wird gerade von einem anderen Programm geschrieben. Laden, wenn es fertig ist.";

impl fmt::Display for Fassungsfehler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::NichtLesbar(grund) => write!(f, "Dateifassung nicht lesbar: {grund}"),
            Self::KeineAenderungszeit(grund) => {
                write!(f, "Aenderungszeit nicht bestimmbar: {grund}")
            }
            Self::UngueltigerFingerprint => f.write_str("Inhaltsfingerprint ist ungueltig"),
            Self::UngueltigeDecoderrevision => {
                f.write_str("Decoderrevision muss groesser null sein")
            }
            Self::Abgebrochen => f.write_str("Fassungsbestimmung abgebrochen"),
            Self::OhneInhaltsnachweis => f.write_str(
                "Auf diesem Datentraeger gibt es keine verlaessliche ChangeTime: \
                 die Fassung braucht den Hash (lesen_voll)",
            ),
            Self::Belegt => f.write_str(BELEGT_SATZ),
        }
    }
}

impl std::error::Error for Fassungsfehler {}

impl Dateifassung {
    /// Die billige Lesung: Pfad, Laenge, Zeit, ChangeTime und Probe, rund
    /// 0,4 ms, ohne die Datei ganz zu lesen. Fuer die Wiedervalidierung nach
    /// einem Job und fuer jeden Block — nie fuer einen Schluessel auf einem
    /// Datentraeger ohne ChangeTime (siehe [`Fassungsfehler::OhneInhaltsnachweis`]).
    pub fn lesen(pfad: &Path) -> Result<Self, Fassungsfehler> {
        Ok(Self::lesen_mit_griff(pfad)?.0)
    }

    /// Die Lesung, aus der ein Schluessel wird: wie [`Self::lesen`], und auf
    /// einem Datentraeger ohne verlaessliche ChangeTime zusaetzlich der Hash
    /// ueber alle Bytes. Laeuft im budgetierten Worker; `soll_abbrechen` wird
    /// zwischen den Lesestuecken gefragt.
    ///
    /// Auf NTFS und ReFS ist das dieselbe Arbeit wie `lesen`.
    #[cfg(test)]
    pub fn lesen_voll(
        pfad: &Path,
        soll_abbrechen: &mut dyn FnMut() -> bool,
    ) -> Result<Self, Fassungsfehler> {
        let (mut fassung, datei) = Self::lesen_mit_griff(pfad)?;
        fassung.hash_ergaenzen(&datei, soll_abbrechen)?;
        Ok(fassung)
    }

    /// Dieselbe Lesung wie [`Self::lesen_voll`], aber an einem offenen Griff — dem,
    /// den der Aufrufer fuer die Dauer seiner Arbeit haelt (`Quellanker`, ohne
    /// `FILE_SHARE_WRITE`).
    ///
    /// Gelesen wird positional in Stuecken; `soll_abbrechen` wird zwischen den
    /// Stuecken gefragt.
    pub fn lesen_voll_aus_griff(
        datei: &File,
        kanonischer_pfad: PathBuf,
        soll_abbrechen: &mut dyn FnMut() -> bool,
    ) -> Result<Self, Fassungsfehler> {
        #[cfg(test)]
        test_vor_dem_lesen(&kanonischer_pfad);
        let mut fassung = Self::lesen_aus_griff(datei, kanonischer_pfad)?;
        fassung.hash_ergaenzen(datei, soll_abbrechen)?;
        Ok(fassung)
    }

    /// Der Hash ueber alle Bytes — nur dort, wo der Datentraeger keine
    /// ChangeTime fuehrt (siehe Kopf der Datei).
    fn hash_ergaenzen(
        &mut self,
        datei: &File,
        soll_abbrechen: &mut dyn FnMut() -> bool,
    ) -> Result<(), Fassungsfehler> {
        if self.aenderungszeit.is_none() {
            #[cfg(test)]
            test_zaehle_voll(&self.kanonischer_pfad);
            self.inhaltshash = Some(inhalt_hashen(datei, self.laenge, soll_abbrechen)?);
        }
        Ok(())
    }

    /// Ob dieselbe Generation gemeint ist: der strenge Vergleich (`==`) und,
    /// wo beide Seiten einen Hash tragen, auch er. Fuer den Fall, dass eine
    /// Fassung aus einem frueheren Lauf (mit Hash) gegen eine unter einem Griff
    /// bestimmte gehalten wird — auf einem Datentraeger ohne ChangeTime ist der
    /// Hash dort das einzige Merkmal, das eine Aenderung zwischen den
    /// Probefenstern sieht.
    pub fn dieselbe_generation(&self, anderes: &Self) -> bool {
        self == anderes
            && match (self.inhaltshash, anderes.inhaltshash) {
                (Some(a), Some(b)) => a == b,
                _ => true,
            }
    }

    /// Ob unter einem gehaltenen Griff noch dieselben Bytes vorliegen: Pfad, Laenge, Aenderungszeit
    /// und Probe — ohne die ChangeTime.
    ///
    /// Unter dem Griff eines [`super::quellanker::Quellanker`] (ohne `FILE_SHARE_WRITE`) schreibt kein
    /// anderes Programm in die Datei; ihre ChangeTime wechselt dort nur noch mit Metadaten — ein neuer
    /// Hardlink, das Archivbit, ein Attribut, eine ACL, ein Cloud-Abgleich. Der strenge Vergleich
    /// (`==`) beendete damit die Generation eines spielenden Decks.
    pub fn dieselben_bytes_unter_griff(&self, anderes: &Self) -> bool {
        self.kanonischer_pfad == anderes.kanonischer_pfad
            && self.laenge == anderes.laenge
            && self.geaendert_ns == anderes.geaendert_ns
            && self.inhaltsprobe == anderes.inhaltsprobe
    }

    fn lesen_mit_griff(pfad: &Path) -> Result<(Self, File), Fassungsfehler> {
        let kanonischer_pfad =
            std::fs::canonicalize(pfad).map_err(|e| Fassungsfehler::NichtLesbar(e.to_string()))?;
        #[cfg(test)]
        test_vor_dem_lesen(&kanonischer_pfad);
        let pfad_metadaten = std::fs::metadata(&kanonischer_pfad)
            .map_err(|e| Fassungsfehler::NichtLesbar(e.to_string()))?;
        if !pfad_metadaten.is_file() {
            return Err(Fassungsfehler::NichtLesbar(
                "Quelle ist keine regulaere Datei".into(),
            ));
        }
        // Laenge, Zeit, ChangeTime, Probe und Hash kommen aus einem Griff.
        // Wuerde die Datei zwischen `metadata(pfad)` und `open(pfad)` ersetzt,
        // trueg die Fassung die Zeit der alten und die Bytes der neuen Datei —
        // und ein Cache haette sie unter einem Schluessel abgelegt, der keine
        // der beiden Dateien bezeichnet.
        let datei = File::open(&kanonischer_pfad)
            .map_err(|e| Fassungsfehler::NichtLesbar(e.to_string()))?;
        let fassung = Self::lesen_aus_griff(&datei, kanonischer_pfad)?;
        Ok((fassung, datei))
    }

    /// Die billige Lesung an einem offenen Griff: Laenge, Zeit, ChangeTime und
    /// Probe der Datei, die dieser Griff haelt. Gelesen wird positional; der
    /// Dateizeiger des Griffs spielt keine Rolle.
    ///
    /// Das ist die Kontrolle der Quelle eines Decks (`Quellanker::fassung`):
    /// Sie sieht, was diese Ladegeneration noch ist, nicht, was der Pfad
    /// gerade traegt.
    pub fn lesen_aus_griff(
        datei: &File,
        kanonischer_pfad: PathBuf,
    ) -> Result<Self, Fassungsfehler> {
        let metadaten = datei
            .metadata()
            .map_err(|e| Fassungsfehler::NichtLesbar(e.to_string()))?;
        let geaendert = metadaten
            .modified()
            .map_err(|e| Fassungsfehler::KeineAenderungszeit(e.to_string()))?;
        let geaendert_ns = match geaendert.duration_since(UNIX_EPOCH) {
            Ok(dauer) => i128::try_from(dauer.as_nanos()).unwrap_or(i128::MAX),
            Err(vor_epoche) => {
                -i128::try_from(vor_epoche.duration().as_nanos()).unwrap_or(i128::MAX)
            }
        };
        let laenge = metadaten.len();
        // Die Zeiten vor den Inhaltsbytes: Aendert sich die Datei danach,
        // zeigt der naechste Vergleich eine andere Zeit — nicht umgekehrt.
        let aenderungszeit = aenderungszeit_von(datei, &kanonischer_pfad);
        let inhaltsprobe = probe_lesen(datei, laenge)
            .map_err(|e| Fassungsfehler::NichtLesbar(format!("Inhaltsprobe: {e}")))?;
        Ok(Self {
            kanonischer_pfad,
            laenge,
            geaendert_ns,
            aenderungszeit,
            inhaltsprobe,
            inhaltshash: None,
        })
    }

    /// Prozesslokale Identitaet: Pfad, Laenge, Aenderungszeit, Probe und — je
    /// nach Datentraeger — ChangeTime oder Hash ueber alle Bytes. Sie erkennt
    /// jede normale Aenderung derselben Datei und auch gleich lange Bytes mit
    /// zurueckgesetzter Aenderungszeit, wo immer die Aenderung liegt.
    ///
    /// Auf einem Datentraeger ohne ChangeTime braucht sie die Fassung aus
    /// [`Self::lesen_voll`]; die billige Lesung hat keinen Hash und liefert
    /// [`Fassungsfehler::OhneInhaltsnachweis`] statt eines Schluessels, der die
    /// Luecke wieder aufmachte.
    pub fn quellschluessel(
        &self,
        decoder_revision: u32,
    ) -> Result<Quellschluessel, Fassungsfehler> {
        if decoder_revision == 0 {
            return Err(Fassungsfehler::UngueltigeDecoderrevision);
        }
        let (algorithmus, merkmal) = match (self.aenderungszeit, self.inhaltshash) {
            (Some(zeit), _) => (
                ALGORITHMUS_AENDERUNGSZEIT,
                format!("{:016x}", zeit.cast_unsigned()),
            ),
            (None, Some(hash)) => (ALGORITHMUS_HASH, format!("{hash:032x}")),
            (None, None) => return Err(Fassungsfehler::OhneInhaltsnachweis),
        };
        let mut pfad = self.kanonischer_pfad.to_string_lossy().into_owned();
        if cfg!(windows) {
            pfad.make_ascii_lowercase();
        }
        let pfad_digest = fnv1a128(pfad.as_bytes());
        Ok(Quellschluessel {
            algorithmus: algorithmus.into(),
            fingerprint: format!(
                "{pfad_digest:032x}:{:016x}:{:032x}:{:032x}:{merkmal}",
                self.laenge,
                self.geaendert_ns.cast_unsigned(),
                self.inhaltsprobe
            ),
            decoder_revision,
        })
    }

    /// Pfad, Laenge, Aenderungszeit, ChangeTime, Probe und — wo bestimmt — der Hash ueber alle Bytes. Wird eine
    /// Quelle unter demselben Pfad neu geschrieben, ist das eine andere Fassung und damit ein anderer Name: Die
    /// alte Ableitung kommt nicht zurueck und bleibt fuer ein Rueckgaengig liegen.
    pub fn namensabdruck(&self) -> u64 {
        let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
        let mut nimm = |bytes: &[u8]| {
            for byte in bytes {
                hash ^= u64::from(*byte);
                hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
            }
        };
        nimm(self.kanonischer_pfad.to_string_lossy().as_bytes());
        nimm(&self.laenge.to_le_bytes());
        nimm(&self.geaendert_ns.to_le_bytes());
        nimm(&self.aenderungszeit.unwrap_or(0).to_le_bytes());
        nimm(&self.inhaltsprobe.to_le_bytes());
        nimm(&self.inhaltshash.unwrap_or(0).to_le_bytes());
        hash
    }
}

/// Die ChangeTime der Datei, soweit ihr Datentraeger sie verlaesslich fuehrt.
fn aenderungszeit_von(datei: &File, kanonischer_pfad: &Path) -> Option<i64> {
    #[cfg(test)]
    if test_ohne_aenderungszeit(kanonischer_pfad) {
        return None;
    }
    dateisystem::aenderungszeit(datei, kanonischer_pfad)
}

/// Faltet alle Bytes der Datei in den Hash, in Stuecken zu 256 KiB.
///
/// Wird die Datei zwischen Metadaten und Lesen gekuerzt, endet `read_exact` mit
/// einem Fehler — die Fassung scheitert, statt einen halben Hash als Identitaet
/// auszugeben. Waechst sie, zaehlen nur die Bytes bis zur gemessenen Laenge; die
/// Aenderungszeit und die ChangeTime der Fassung zeigen dann beim naechsten
/// Vergleich die Aenderung.
fn inhalt_hashen(
    datei: &File,
    laenge: u64,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<u128, Fassungsfehler> {
    let fehler = |e: std::io::Error| Fassungsfehler::NichtLesbar(format!("Inhaltshash: {e}"));
    let stueck = usize::try_from(laenge).map_or(HASH_STUECK_BYTES, |n| n.min(HASH_STUECK_BYTES));
    let mut puffer = vec![0_u8; stueck];
    let mut hash = Inhaltshash::neu();
    let mut von = 0_u64;
    while von < laenge {
        if soll_abbrechen() {
            return Err(Fassungsfehler::Abgebrochen);
        }
        let jetzt = usize::try_from(laenge - von).map_or(stueck, |n| n.min(stueck));
        lies_bei(datei, von, &mut puffer[..jetzt]).map_err(fehler)?;
        hash.weiter(&puffer[..jetzt]);
        von += jetzt as u64;
    }
    Ok(hash.fertig())
}

/// Ein einzelner Lesezugriff an einer festen Stelle der Datei, unabhaengig vom
/// Dateizeiger — kann weniger Bytes liefern als verlangt, und `0` am Ende.
#[cfg(windows)]
pub(crate) fn lies_einmal(datei: &File, von: u64, puffer: &mut [u8]) -> std::io::Result<usize> {
    use std::os::windows::fs::FileExt;
    datei.seek_read(puffer, von)
}

/// Wie die Windows-Fassung (positional, ohne den Dateizeiger zu brauchen).
#[cfg(unix)]
pub(crate) fn lies_einmal(datei: &File, von: u64, puffer: &mut [u8]) -> std::io::Result<usize> {
    use std::os::unix::fs::FileExt;
    datei.read_at(puffer, von)
}

/// Fuellt `puffer` ganz aus der Datei ab Stelle `von`. Positional: Mehrere Leser
/// koennen denselben Griff gleichzeitig benutzen, jeder mit seinen Stellen.
pub(crate) fn lies_bei(datei: &File, mut von: u64, mut puffer: &mut [u8]) -> std::io::Result<()> {
    while !puffer.is_empty() {
        let gelesen = lies_einmal(datei, von, puffer)?;
        if gelesen == 0 {
            return Err(std::io::ErrorKind::UnexpectedEof.into());
        }
        von += gelesen as u64;
        puffer = &mut puffer[gelesen..];
    }
    Ok(())
}

/// Die Probefenster einer Datei als `(Anfang, Laenge)`, hoechstens drei.
///
/// Bis [`PROBE_VOLL_BIS`] ist es ein Fenster ueber die ganze Datei, darueber
/// Anfang, Mitte und Ende. Die Fenster ueberlappen nie: Die Mitte beginnt bei
/// `laenge / 2 - 32 KiB`, und das liegt hinter dem Ende des ersten Fensters,
/// sobald `laenge > 3 * 64 KiB` ist.
fn probefenster(laenge: u64) -> ([(u64, u64); 3], usize) {
    if laenge <= PROBE_VOLL_BIS {
        return ([(0, laenge), (0, 0), (0, 0)], usize::from(laenge > 0));
    }
    let mitte = laenge / 2 - PROBE_FENSTER_BYTES / 2;
    (
        [
            (0, PROBE_FENSTER_BYTES),
            (mitte, PROBE_FENSTER_BYTES),
            (laenge - PROBE_FENSTER_BYTES, PROBE_FENSTER_BYTES),
        ],
        3,
    )
}

/// Gelesen wird in Stuecken zu 64 KiB: Ein Puffer von hoechstens dieser
/// Groesse, egal wie lang das Fenster ist. Wird die Datei zwischen Metadaten
/// und Lesen gekuerzt, endet `read_exact` mit einem Fehler — die Fassung
/// scheitert dann, statt eine halbe Probe als Identitaet auszugeben.
fn probe_lesen(datei: &File, laenge: u64) -> std::io::Result<u128> {
    let (fenster, anzahl) = probefenster(laenge);
    let mut puffer = vec![0_u8; PROBE_FENSTER_BYTES.min(laenge) as usize];
    let mut hash = FNV128_BASIS;
    for &(von, fenster_laenge) in &fenster[..anzahl] {
        let mut gelesen = 0_u64;
        while gelesen < fenster_laenge {
            let stueck = (fenster_laenge - gelesen).min(PROBE_FENSTER_BYTES) as usize;
            lies_bei(datei, von + gelesen, &mut puffer[..stueck])?;
            hash = fnv1a128_weiter(hash, &puffer[..stueck]);
            gelesen += stueck as u64;
        }
    }
    Ok(hash)
}

pub fn inhaltsquelle(
    algorithmus: &str,
    fingerprint: &str,
    decoder_revision: u32,
) -> Result<Quellschluessel, Fassungsfehler> {
    let quelle = Quellschluessel {
        algorithmus: algorithmus.trim().to_owned(),
        fingerprint: fingerprint.trim().to_owned(),
        decoder_revision,
    };
    if decoder_revision == 0 {
        return Err(Fassungsfehler::UngueltigeDecoderrevision);
    }
    if !quelle.gueltig() {
        return Err(Fassungsfehler::UngueltigerFingerprint);
    }
    Ok(quelle)
}

const FNV128_BASIS: u128 = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d;
const FNV128_PRIMZAHL: u128 = 0x0000_0000_0100_0000_0000_0000_0000_013b;

fn fnv1a128(bytes: &[u8]) -> u128 {
    fnv1a128_weiter(FNV128_BASIS, bytes)
}

/// Faltet weitere Bytes in einen laufenden Hash — fuer die Probefenster, die
/// nacheinander gelesen werden.
fn fnv1a128_weiter(mut hash: u128, bytes: &[u8]) -> u128 {
    for byte in bytes {
        hash ^= u128::from(*byte);
        hash = hash.wrapping_mul(FNV128_PRIMZAHL);
    }
    hash
}

// ---------------------------------------------------------------------------
// Pruefhaken — nur im Test-Build
// ---------------------------------------------------------------------------

/// Was ein Test an einer Datei (nach ihrem Namen) einstellen kann. Nach dem
/// Namen gekeyt, weil `cargo test` viele Tests in einem Prozess parallel fahrt
/// und eine globale Verzoegerung jedem fremden Lesen die Zeit stahle.
#[cfg(test)]
#[derive(Default)]
struct TestLesen {
    name: std::ffi::OsString,
    verzoegerung_ms: u64,
    ohne_aenderungszeit: bool,
    lesungen: u64,
    voll_lesungen: u64,
}

#[cfg(test)]
static TEST_LESEN: std::sync::Mutex<Vec<TestLesen>> = std::sync::Mutex::new(Vec::new());

#[cfg(test)]
fn test_eintrag<T>(pfad: &Path, tun: impl FnOnce(&mut TestLesen) -> T) -> Option<T> {
    let name = pfad.file_name()?;
    let mut liste = TEST_LESEN
        .lock()
        .unwrap_or_else(|vergiftet| vergiftet.into_inner());
    if let Some(eintrag) = liste.iter_mut().find(|e| e.name == name) {
        return Some(tun(eintrag));
    }
    let mut neu = TestLesen {
        name: name.to_os_string(),
        ..TestLesen::default()
    };
    let ergebnis = tun(&mut neu);
    liste.push(neu);
    Some(ergebnis)
}

/// Stellt eine kuenstliche Lesezeit ein (`0` nimmt sie weg): Jede Fassungslesung
/// dieser Datei dauert so lange — als blockierendes Schlafen, genau wie ein
/// langsamer Datentraeger den Aufrufer blockierte.
#[cfg(test)]
pub(crate) fn setze_lese_verzoegerung(pfad: &Path, ms: u64) {
    test_eintrag(pfad, |e| e.verzoegerung_ms = ms);
}

/// Laesst die ChangeTime dieser Datei als nicht verfuegbar gelten (der Rueckfall
/// auf den Hash), oder nimmt das wieder weg.
#[cfg(test)]
pub(crate) fn setze_ohne_aenderungszeit(pfad: &Path, an: bool) {
    test_eintrag(pfad, |e| e.ohne_aenderungszeit = an);
}

#[cfg(test)]
pub(crate) fn lese_zaehler(pfad: &Path) -> (u64, u64) {
    test_eintrag(pfad, |e| (e.lesungen, e.voll_lesungen)).unwrap_or((0, 0))
}

#[cfg(test)]
fn test_vor_dem_lesen(kanonischer_pfad: &Path) {
    let ms = test_eintrag(kanonischer_pfad, |e| {
        e.lesungen += 1;
        e.verzoegerung_ms
    })
    .unwrap_or(0);
    if ms > 0 {
        std::thread::sleep(std::time::Duration::from_millis(ms));
    }
}

#[cfg(test)]
fn test_zaehle_voll(kanonischer_pfad: &Path) {
    test_eintrag(kanonischer_pfad, |e| e.voll_lesungen += 1);
}

#[cfg(test)]
fn test_ohne_aenderungszeit(kanonischer_pfad: &Path) -> bool {
    test_eintrag(kanonischer_pfad, |e| e.ohne_aenderungszeit).unwrap_or(false)
}

#[cfg(test)]
mod tests {
    use std::io::Write;
    use std::sync::atomic::{AtomicU64, Ordering};

    use super::*;

    static DATEI: AtomicU64 = AtomicU64::new(0);

    fn testpfad() -> PathBuf {
        let nummer = DATEI.fetch_add(1, Ordering::Relaxed);
        std::env::temp_dir().join(format!(
            "hades-dateifassung-{}-{nummer}.bin",
            std::process::id()
        ))
    }

    /// Die Fassung, aus der ein Schluessel wird (siehe `lesen_voll`).
    fn voll(pfad: &Path) -> Dateifassung {
        Dateifassung::lesen_voll(pfad, &mut || false).unwrap()
    }

    #[test]
    fn der_namensabdruck_traegt_die_fassung_und_eine_neue_quelle_hat_einen_anderen() {
        let pfad = testpfad();
        let mut bytes = inhalt(1024 * 1024);
        let alt = fassung_von(&pfad, &bytes);
        assert_eq!(
            alt.namensabdruck(),
            Dateifassung::lesen(&pfad).unwrap().namensabdruck(),
            "dieselbe, unveränderte Quelle: derselbe Abdruck"
        );
        let mitte = bytes.len() / 2;
        bytes[mitte] ^= 0xff;
        let neu = fassung_von(&pfad, &bytes);
        // Vorbedingung des Versuchs: Länge und Änderungszeit sind gleich, nur der Inhalt unterscheidet die beiden.
        assert_eq!(alt.laenge, neu.laenge);
        assert_eq!(alt.geaendert_ns, neu.geaendert_ns);
        assert_ne!(
            alt.namensabdruck(),
            neu.namensabdruck(),
            "eine neu geschriebene Quelle unter demselben Pfad braucht einen anderen Namen"
        );
        std::fs::remove_file(pfad).unwrap();
    }

    #[test]
    fn unveraenderte_datei_hat_stabilen_schluessel() {
        let pfad = testpfad();
        std::fs::write(&pfad, b"gleich").unwrap();
        let a = voll(&pfad).quellschluessel(1).unwrap();
        let b = voll(&pfad).quellschluessel(1).unwrap();
        assert_eq!(a, b);
        std::fs::remove_file(pfad).unwrap();
    }

    #[test]
    fn aenderung_am_selben_pfad_erzeugt_neue_fassung() {
        let pfad = testpfad();
        std::fs::write(&pfad, b"alt").unwrap();
        let alt = voll(&pfad).quellschluessel(1).unwrap();
        let mut datei = std::fs::OpenOptions::new()
            .append(true)
            .open(&pfad)
            .unwrap();
        datei.write_all(b"-neu").unwrap();
        datei.sync_all().unwrap();
        let neu = voll(&pfad).quellschluessel(1).unwrap();
        assert_ne!(alt, neu);
        std::fs::remove_file(pfad).unwrap();
    }

    #[test]
    fn inhaltsfingerprint_bleibt_bevorzugte_identitaet() {
        let quelle = inhaltsquelle("sha256", "abc123", 7).unwrap();
        assert_eq!(quelle.algorithmus, "sha256");
        assert_eq!(quelle.fingerprint, "abc123");
        assert_eq!(quelle.decoder_revision, 7);
    }

    /// Setzt die Aenderungszeit zurueck - das, was `robocopy /COPY:T`,
    /// `touch -r` und jedes Werkzeug tut, das Zeitstempel erhaelt.
    fn aenderungszeit_setzen(pfad: &Path, zeit: std::time::SystemTime) {
        let datei = std::fs::OpenOptions::new().write(true).open(pfad).unwrap();
        datei.set_modified(zeit).unwrap();
    }

    /// Deterministischer Inhalt ohne lange gleiche Strecken.
    fn inhalt(bytes: usize) -> Vec<u8> {
        (0..bytes)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 13) as u8)
            .collect()
    }

    /// Eine feste Aenderungszeit, auf die jeder Versuch sie zuruecksetzt.
    fn fest() -> std::time::SystemTime {
        UNIX_EPOCH + std::time::Duration::from_secs(1_600_000_000)
    }

    /// Schreibt die Bytes, setzt die feste Aenderungszeit und liest die billige
    /// Fassung (Probe und Zeiten).
    fn fassung_von(pfad: &Path, bytes: &[u8]) -> Dateifassung {
        std::fs::write(pfad, bytes).unwrap();
        aenderungszeit_setzen(pfad, fest());
        Dateifassung::lesen(pfad).unwrap()
    }

    /// Wie [`fassung_von`], mit der Fassung, aus der ein Schluessel wird.
    fn voll_von(pfad: &Path, bytes: &[u8]) -> Dateifassung {
        std::fs::write(pfad, bytes).unwrap();
        aenderungszeit_setzen(pfad, fest());
        voll(pfad)
    }

    /// Mehr als ein Zeittick (Windows rundet Dateizeiten auf Ticks von bis zu
    /// 15,6 ms): So sicher ist „zu anderer Zeit geaendert" messbar.
    fn ueber_einen_zeittick() {
        std::thread::sleep(std::time::Duration::from_millis(60));
    }

    /// Gleiche Laenge, gleiche Aenderungszeit, anderer Inhalt in einem Probefenster.
    /// Ohne die Inhaltsprobe antwortete der Schluessel mit demselben Wert, und jeder
    /// Cache lieferte das Ergebnis der alten Datei.
    #[test]
    fn gleich_lange_bytes_mit_zurueckgesetzter_aenderungszeit_sind_eine_neue_fassung() {
        let pfad = testpfad();
        let mut bytes = inhalt(1024 * 1024);
        let alt = voll_von(&pfad, &bytes);

        let mitte = bytes.len() / 2;
        bytes[mitte] ^= 0xff;
        let neu = voll_von(&pfad, &bytes);

        // Vorbedingung des Versuchs: Nur der Inhalt unterscheidet die beiden.
        assert_eq!(alt.laenge, neu.laenge);
        assert_eq!(alt.geaendert_ns, neu.geaendert_ns);
        assert_ne!(
            alt.quellschluessel(1).unwrap(),
            neu.quellschluessel(1).unwrap(),
            "gleich lange Bytes mit zurueckgesetzter Aenderungszeit duerfen nicht \
             den Schluessel der alten Datei tragen"
        );
        // Dieselbe Frage stellen die Brokerjobs nach ihrer Arbeit: `danach != fassung`.
        assert_ne!(
            alt, neu,
            "der Vorher-Nachher-Vergleich der Jobs muss den Austausch sehen"
        );
        // Im mittleren Fenster sieht schon die Probe allein den Austausch.
        assert_ne!(alt.inhaltsprobe, neu.inhaltsprobe);
        std::fs::remove_file(pfad).unwrap();
    }

    /// Die Kontrolle zur Probe oben: Dieselben Bytes, dieselbe Zeit ergeben
    /// denselben Schluessel. Sonst waere jeder Unterschied oben wertlos.
    #[test]
    fn gleiche_bytes_und_gleiche_zeit_ergeben_denselben_schluessel() {
        let pfad = testpfad();
        let bytes = inhalt(1024 * 1024);
        let a = voll_von(&pfad, &bytes);
        // Der zweite Schreibvorgang bekommt eine neue ChangeTime: Auf NTFS ist
        // es darum nicht dieselbe Fassung, und das ist richtig — der Schluessel
        // folgt dort der ChangeTime, nicht den Bytes. Auf dem Rueckfallweg
        // folgt er den Bytes, und dieselben Bytes ergeben denselben Schluessel
        // (siehe `der_rueckfall_...`).
        ueber_einen_zeittick();
        let b = voll_von(&pfad, &bytes);
        assert_eq!(a.laenge, b.laenge, "dieselben Daten");
        assert_eq!(a.geaendert_ns, b.geaendert_ns, "dieselben Daten");
        assert_eq!(a.inhaltsprobe, b.inhaltsprobe, "dieselben Daten");
        if a.aenderungszeit.is_none() {
            assert_eq!(a.quellschluessel(1).unwrap(), b.quellschluessel(1).unwrap());
        }
        std::fs::remove_file(pfad).unwrap();
    }

    /// Wo die Probe hinsieht: Anfang, Mitte, Ende — und wo nicht. Die Luecken
    /// dazwischen sind die dokumentierte Grenze der Probe (Kopf der Datei);
    /// der Test haelt sie fest, damit eine Aenderung der Fenster eine
    /// Entscheidung bleibt und kein Versehen. Geschlossen wird die Luecke nicht
    /// hier, sondern von ChangeTime und Hash (siehe die Tests darunter).
    #[test]
    fn die_probe_sieht_anfang_mitte_und_ende_aber_nicht_die_luecken() {
        let pfad = testpfad();
        let bytes = inhalt(1024 * 1024);
        let laenge = bytes.len() as u64;
        let basis = fassung_von(&pfad, &bytes);
        let (fenster, anzahl) = probefenster(laenge);
        assert_eq!(anzahl, 3);
        let (kopf, mitte, ende) = (fenster[0], fenster[1], fenster[2]);

        let gesehen = [
            0,
            kopf.0 + kopf.1 - 1,
            mitte.0,
            mitte.0 + mitte.1 - 1,
            ende.0,
            laenge - 1,
        ];
        for stelle in gesehen {
            let mut geaendert = bytes.clone();
            geaendert[stelle as usize] ^= 0x01;
            let neu = fassung_von(&pfad, &geaendert);
            assert_ne!(
                basis.inhaltsprobe, neu.inhaltsprobe,
                "ein Byte bei {stelle} liegt in einem Fenster und muss auffallen"
            );
        }

        // Die beiden Luecken: zwischen Kopf und Mitte, zwischen Mitte und Ende.
        let luecken = [kopf.0 + kopf.1, mitte.0 - 1, mitte.0 + mitte.1, ende.0 - 1];
        for stelle in luecken {
            let mut geaendert = bytes.clone();
            geaendert[stelle as usize] ^= 0x01;
            let neu = fassung_von(&pfad, &geaendert);
            assert_eq!(
                basis.inhaltsprobe, neu.inhaltsprobe,
                "ein Byte bei {stelle} liegt zwischen den Fenstern: die Probe \
                 behauptet dort nichts"
            );
        }
        std::fs::remove_file(pfad).unwrap();
    }

    /// Das Material der beiden Luecken-Tests: eine Datei, in der die Luecke
    /// zwischen Kopf und Mitte liegt, ihr Inhalt, die Stelle in der Luecke.
    fn lueckenmaterial() -> (Vec<u8>, usize) {
        let bytes = inhalt(1024 * 1024);
        let (fenster, _) = probefenster(bytes.len() as u64);
        let stelle = (fenster[0].0 + fenster[0].1 + 4_096) as usize;
        assert!(
            (stelle as u64) < fenster[1].0,
            "die Stelle muss in der Luecke liegen"
        );
        (bytes, stelle)
    }

    #[test]
    fn eine_aenderung_zwischen_den_fenstern_wird_auf_ntfs_an_der_changetime_erkannt() {
        let pfad = testpfad();
        let (mut bytes, stelle) = lueckenmaterial();
        let alt = voll_von(&pfad, &bytes);
        if alt.aenderungszeit.is_none() {
            eprintln!("uebersprungen: der Temp-Ordner liegt nicht auf NTFS/ReFS");
            std::fs::remove_file(pfad).unwrap();
            return;
        }
        ueber_einen_zeittick();
        bytes[stelle] ^= 0xff;
        let neu = voll_von(&pfad, &bytes);

        // Vorbedingung: Laenge, Zeit und Probe sind dieselben — nur die Bytes
        // in der Luecke sind andere.
        assert_eq!(alt.laenge, neu.laenge);
        assert_eq!(alt.geaendert_ns, neu.geaendert_ns);
        assert_eq!(
            alt.inhaltsprobe, neu.inhaltsprobe,
            "die Probe sieht die Luecke nicht"
        );

        assert_ne!(
            alt.aenderungszeit, neu.aenderungszeit,
            "die ChangeTime hat gewechselt"
        );
        assert_ne!(
            alt.quellschluessel(1).unwrap(),
            neu.quellschluessel(1).unwrap(),
            "gleich lange Bytes in der Luecke, Zeit zurueckgesetzt: der Schluessel muss wechseln"
        );
        assert_ne!(
            alt, neu,
            "der strikte Vergleich eines kurzen Jobs sieht den Austausch"
        );
        std::fs::remove_file(pfad).unwrap();
    }

    /// Der Rueckfall, erzwungen (kein anderes Dateisystem zur Hand): Ohne
    /// ChangeTime findet der Hash die Aenderung in der Luecke beim naechsten
    /// Laden — und die alten Bytes ergeben wieder den alten Schluessel, weil er
    /// dem Inhalt folgt.
    #[test]
    fn der_rueckfall_ohne_changetime_findet_die_aenderung_in_der_luecke_beim_naechsten_laden() {
        let pfad = testpfad();
        let (original, stelle) = lueckenmaterial();
        let alt = voll_von(&pfad, &original);
        setze_ohne_aenderungszeit(&pfad, true);
        // Die kanonische Datei traegt denselben Namen: Der Haken gilt ab jetzt.
        let alt = {
            let neu = voll(&pfad);
            drop(alt);
            neu
        };
        assert_eq!(alt.aenderungszeit, None, "der Haken erzwingt den Rueckfall");
        assert!(alt.inhaltshash.is_some(), "der Rueckfall hasht alle Bytes");

        let mut geaendert = original.clone();
        geaendert[stelle] ^= 0xff;
        let neu = voll_von(&pfad, &geaendert);
        assert_eq!(alt.laenge, neu.laenge);
        assert_eq!(alt.geaendert_ns, neu.geaendert_ns);
        assert_eq!(
            alt.inhaltsprobe, neu.inhaltsprobe,
            "die Probe sieht die Luecke nicht"
        );
        assert_ne!(alt.inhaltshash, neu.inhaltshash);
        assert_ne!(
            alt.quellschluessel(1).unwrap(),
            neu.quellschluessel(1).unwrap(),
            "der Hash muss die Aenderung in der Luecke beim naechsten Laden finden"
        );
        assert_eq!(
            alt.quellschluessel(1).unwrap().algorithmus,
            ALGORITHMUS_HASH
        );

        // Und zurueck: dieselben Bytes, derselbe Schluessel — er folgt dem Inhalt.
        let zurueck = voll_von(&pfad, &original);
        assert_eq!(
            alt.quellschluessel(1).unwrap(),
            zurueck.quellschluessel(1).unwrap()
        );
        setze_ohne_aenderungszeit(&pfad, false);
        std::fs::remove_file(pfad).unwrap();
    }

    /// Die billige Lesung eines Datentraegers ohne ChangeTime hat keinen Hash —
    /// und deshalb keinen Schluessel. Ein Aufrufer, der sie fuer einen Schluessel
    /// benutzte, bekaeme sonst still die Stichprobe zurueck.
    #[test]
    fn ohne_changetime_ist_die_billige_lesung_kein_schluessel() {
        let pfad = testpfad();
        std::fs::write(&pfad, inhalt(5000)).unwrap();
        setze_ohne_aenderungszeit(&pfad, true);
        let billig = Dateifassung::lesen(&pfad).unwrap();
        assert_eq!(billig.aenderungszeit, None);
        assert_eq!(billig.inhaltshash, None);
        assert_eq!(
            billig.quellschluessel(1),
            Err(Fassungsfehler::OhneInhaltsnachweis)
        );
        // Mit dem Hash geht es, und die billige Wiedervalidierung bleibt gleich.
        let mit_hash = voll(&pfad);
        assert!(mit_hash.quellschluessel(1).is_ok());
        assert_eq!(billig, mit_hash, "der Hash gehoert nicht zum Vergleich");
        setze_ohne_aenderungszeit(&pfad, false);
        std::fs::remove_file(pfad).unwrap();
    }

    /// Der Vollhash ist abbrechbar: Er fragt zwischen den Stuecken, und ein
    /// Abbruch beendet ihn mit dem eigenen Fehler (nicht mit einer halben
    /// Fassung).
    #[test]
    fn der_vollhash_ist_zwischen_den_stuecken_abbrechbar() {
        let pfad = testpfad();
        std::fs::write(&pfad, inhalt(4 * HASH_STUECK_BYTES + 17)).unwrap();
        setze_ohne_aenderungszeit(&pfad, true);
        let mut fragen = 0;
        let ergebnis = Dateifassung::lesen_voll(&pfad, &mut || {
            fragen += 1;
            fragen > 2
        });
        assert_eq!(ergebnis, Err(Fassungsfehler::Abgebrochen));
        assert_eq!(fragen, 3, "gefragt wird vor jedem Stueck");
        // Ohne Abbruch laeuft er durch (die Kontrolle des Melders).
        assert!(Dateifassung::lesen_voll(&pfad, &mut || false).is_ok());
        setze_ohne_aenderungszeit(&pfad, false);
        std::fs::remove_file(pfad).unwrap();
    }

    /// Kein Share-Modus sperrt andere Programme: Steht der Vollhash mitten in der
    /// Datei — der Griff ist offen, der Abbruch-Haken laeuft zwischen den Stuecken —,
    /// darf ein anderer Oeffner die Datei beschreiben und umbenennen.
    #[test]
    fn die_lesung_sperrt_andere_programme_nicht() {
        let pfad = testpfad();
        std::fs::write(&pfad, inhalt(3 * HASH_STUECK_BYTES)).unwrap();
        setze_ohne_aenderungszeit(&pfad, true);
        let umbenannt = pfad.with_extension("umbenannt");
        let mut fragen = 0;
        let ergebnis = Dateifassung::lesen_voll(&pfad, &mut || {
            fragen += 1;
            if fragen == 2 {
                {
                    let mut schreiber = std::fs::OpenOptions::new()
                        .append(true)
                        .open(&pfad)
                        .expect("Schreiben waehrend der Lesung");
                    schreiber.write_all(b"x").unwrap();
                }
                std::fs::rename(&pfad, &umbenannt).expect("Umbenennen waehrend der Lesung");
            }
            false
        });
        assert!(
            ergebnis.is_ok(),
            "die Lesung selbst laeuft ueber ihren Griff weiter: {ergebnis:?}"
        );
        assert!(umbenannt.exists(), "das Umbenennen hat stattgefunden");
        setze_ohne_aenderungszeit(&pfad, false);
        std::fs::remove_file(umbenannt).unwrap();
    }

    /// Der Haken ist das Messgeraet der Proben in `broker.rs` und `wellen.rs`; wer ihn
    /// nicht pruefte, bewiese mit ihm nichts.
    #[test]
    fn die_kuenstliche_lesezeit_blockiert_das_lesen_und_wird_gezaehlt() {
        let pfad = testpfad();
        std::fs::write(&pfad, b"x").unwrap();
        assert_eq!(lese_zaehler(&pfad), (0, 0), "noch nichts gelesen");
        setze_lese_verzoegerung(&pfad, 80);
        let beginn = std::time::Instant::now();
        Dateifassung::lesen(&pfad).unwrap();
        assert!(
            beginn.elapsed() >= std::time::Duration::from_millis(80),
            "das Lesen dauerte nur {:?}",
            beginn.elapsed()
        );
        assert_eq!(lese_zaehler(&pfad).0, 1);
        setze_lese_verzoegerung(&pfad, 0);
        Dateifassung::lesen(&pfad).unwrap();
        assert_eq!(lese_zaehler(&pfad).0, 2, "jede Lesung zaehlt");
        std::fs::remove_file(pfad).unwrap();
    }

    /// Auf NTFS zahlt die Fassung keinen Hash: `lesen_voll` ist dort dieselbe
    /// Arbeit wie `lesen` und fragt nie, ob abgebrochen werden soll.
    #[test]
    fn auf_ntfs_kostet_lesen_voll_keinen_hash() {
        let pfad = testpfad();
        std::fs::write(&pfad, inhalt(2 * HASH_STUECK_BYTES)).unwrap();
        let mut fragen = 0;
        let fassung = Dateifassung::lesen_voll(&pfad, &mut || {
            fragen += 1;
            false
        })
        .unwrap();
        if fassung.aenderungszeit.is_none() {
            eprintln!("uebersprungen: der Temp-Ordner liegt nicht auf NTFS/ReFS");
        } else {
            assert_eq!(fassung.inhaltshash, None);
            assert_eq!(fragen, 0, "ohne Hash gibt es nichts abzubrechen");
            assert_eq!(lese_zaehler(&pfad).1, 0, "kein Vollhash gezaehlt");
        }
        std::fs::remove_file(pfad).unwrap();
    }

    /// Die zwei Algorithmusnamen passen in die Grenzen des Schluessels, sind
    /// verschieden, und weder sie noch die alten Namen treffen einander.
    #[test]
    fn die_algorithmusnamen_sind_gueltig_verschieden_und_treffen_keinen_alten() {
        let pfad = testpfad();
        std::fs::write(&pfad, inhalt(4096)).unwrap();
        let ntfs = voll(&pfad);
        setze_ohne_aenderungszeit(&pfad, true);
        let hash = voll(&pfad);
        setze_ohne_aenderungszeit(&pfad, false);
        let k_hash = hash.quellschluessel(3).unwrap();
        assert_eq!(k_hash.algorithmus, ALGORITHMUS_HASH);
        assert!(
            k_hash.gueltig(),
            "Name und Fingerprint muessen in die Grenzen passen"
        );
        if ntfs.aenderungszeit.is_some() {
            let k_ct = ntfs.quellschluessel(3).unwrap();
            assert_eq!(k_ct.algorithmus, ALGORITHMUS_AENDERUNGSZEIT);
            assert!(k_ct.gueltig());
            assert_ne!(k_ct, k_hash);
            assert_ne!(k_ct.cmp(&k_hash), std::cmp::Ordering::Equal);
        }
        for alt in ["path-size-mtime-v1", "path-size-mtime-probe-v2"] {
            let alt = Quellschluessel {
                algorithmus: alt.into(),
                fingerprint: k_hash.fingerprint.clone(),
                decoder_revision: 3,
            };
            assert_ne!(
                alt, k_hash,
                "der alte Name darf den neuen Schluessel nie treffen"
            );
            // Und auch umgekehrt in der Ordnung, nach der die Caches sortieren.
            assert_ne!(alt.cmp(&k_hash), std::cmp::Ordering::Equal);
        }
        assert!(ALGORITHMUS_AENDERUNGSZEIT.len() <= 32 && ALGORITHMUS_HASH.len() <= 32);
        std::fs::remove_file(pfad).unwrap();
    }

    /// Eine Datei, die es nicht gibt, und ein Ordner sind keine Fassung.
    #[test]
    fn fehlende_datei_und_ordner_sind_keine_fassung() {
        let pfad = testpfad();
        assert!(matches!(
            Dateifassung::lesen(&pfad),
            Err(Fassungsfehler::NichtLesbar(_))
        ));
        let ordner = std::env::temp_dir();
        match Dateifassung::lesen(&ordner) {
            Err(Fassungsfehler::NichtLesbar(grund)) => {
                assert!(grund.contains("keine regulaere Datei"), "{grund}");
            }
            anderes => panic!("ein Ordner ist keine Fassung: {anderes:?}"),
        }
    }

    /// Kleine Dateien werden ganz gelesen: Jedes Byte zaehlt, auch bei genau
    /// drei Fenstern Laenge. Eine Stelle darueber sind es drei Fenster, und
    /// die Fenster liegen lueckenlos aneinander bis auf ein Byte.
    #[test]
    fn dateien_bis_drei_fenster_werden_ganz_gelesen() {
        let pfad = testpfad();
        for laenge in [1_u64, 1000, PROBE_FENSTER_BYTES, PROBE_VOLL_BIS] {
            let bytes = inhalt(laenge as usize);
            let basis = fassung_von(&pfad, &bytes);
            for stelle in [0, laenge / 3, laenge - 1] {
                let mut geaendert = bytes.clone();
                geaendert[stelle as usize] ^= 0x80;
                let neu = fassung_von(&pfad, &geaendert);
                assert_ne!(
                    basis.inhaltsprobe, neu.inhaltsprobe,
                    "Laenge {laenge}, Byte {stelle}: kleine Dateien liest die Probe ganz"
                );
            }
        }
        // Eine Stelle darueber: Die Probenfenster sind jetzt drei und
        // ueberlappen einander nicht.
        let (fenster, anzahl) = probefenster(PROBE_VOLL_BIS + 1);
        assert_eq!(anzahl, 3);
        assert!(fenster[0].0 + fenster[0].1 <= fenster[1].0);
        assert!(fenster[1].0 + fenster[1].1 <= fenster[2].0);
        assert_eq!(fenster[2].0 + fenster[2].1, PROBE_VOLL_BIS + 1);
        std::fs::remove_file(pfad).unwrap();
    }

    /// Eine leere Datei ist eine gueltige Fassung, und ihr Schluessel traegt —
    /// auch ohne ChangeTime (der Hash ueber nichts ist der Anfangswert, nicht
    /// ein Fehler).
    #[test]
    fn eine_leere_datei_hat_eine_gueltige_fassung() {
        let pfad = testpfad();
        let fassung = voll_von(&pfad, b"");
        assert_eq!(fassung.laenge, 0);
        assert_eq!(
            fassung.inhaltsprobe, FNV128_BASIS,
            "nichts gelesen, nichts gefaltet"
        );
        assert!(fassung.quellschluessel(1).unwrap().gueltig());
        setze_ohne_aenderungszeit(&pfad, true);
        let leer = voll(&pfad);
        assert_eq!(leer.inhaltshash, Some(Inhaltshash::neu().fertig()));
        assert!(leer.quellschluessel(1).unwrap().gueltig());
        setze_ohne_aenderungszeit(&pfad, false);
        std::fs::remove_file(pfad).unwrap();
    }

    /// `fnv1a128_weiter` ergibt denselben Pfadabdruck wie die einfache Schleife: Sie
    /// steht hier woertlich, und beide muessen auf denselben Eingaben dasselbe sagen.
    #[test]
    fn der_pfadabdruck_ist_seit_der_umstellung_unveraendert() {
        fn alt(bytes: &[u8]) -> u128 {
            let mut hash = 0x6c62_272e_07bb_0142_62b8_2175_6295_c58d_u128;
            for byte in bytes {
                hash ^= u128::from(*byte);
                hash = hash.wrapping_mul(0x0000_0000_0100_0000_0000_0000_0000_013b_u128);
            }
            hash
        }
        for eingabe in [&b""[..], b"a", b"c:\\musik\\kick.wav", &inhalt(777)[..]] {
            assert_eq!(fnv1a128(eingabe), alt(eingabe));
        }
        // In zwei Stuecken gefaltet gibt es dasselbe wie am Stueck.
        let ganz = inhalt(5000);
        let (vorn, hinten) = ganz.split_at(1234);
        assert_eq!(
            fnv1a128_weiter(fnv1a128_weiter(FNV128_BASIS, vorn), hinten),
            fnv1a128(&ganz)
        );
    }

    /// `cargo test --all -- --ignored --nocapture kosten_der_fassung`.
    /// Gemessen wird warm (die Datei liegt im Dateicache des
    /// Betriebssystems); eine kalte Platte misst dieser Lauf nicht.
    #[test]
    #[ignore = "Messlauf: gibt Zeiten aus, behauptet nichts"]
    fn kosten_der_fassung_warm() {
        use std::time::Instant;
        const DURCHLAEUFE: u32 = 500;
        let pfad = testpfad();
        std::fs::write(&pfad, inhalt(32 * 1024 * 1024)).unwrap();

        let t = Instant::now();
        for _ in 0..DURCHLAEUFE {
            std::hint::black_box(Dateifassung::lesen(&pfad).unwrap());
        }
        let billig = t.elapsed() / DURCHLAEUFE;

        setze_ohne_aenderungszeit(&pfad, true);
        let t = Instant::now();
        for _ in 0..8 {
            std::hint::black_box(voll(&pfad));
        }
        let hash = t.elapsed() / 8;
        setze_ohne_aenderungszeit(&pfad, false);

        println!(
            "MESSUNG Dateifassung warm: lesen {billig:?} je Aufruf; lesen_voll mit Hash ueber \
             32 MiB {hash:?} je Aufruf"
        );
        std::fs::remove_file(pfad).unwrap();
    }
}
