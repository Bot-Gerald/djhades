//! Steuer-Pfad. Datei-Zugriff — im Callback wäre das verboten.
//!
//! Ersetzt wird durchgeschrieben: daneben schreiben, auf die Platte zwingen, umbenennen.
//!
//! Geht der Rechner mittendrin aus, steht am Platz der alte oder der neue Stand, nie ein leerer.

use std::io::Write;
use std::path::{Path, PathBuf};
use std::time::Duration;

use serde::de::{DeserializeOwned, IgnoredAny};
use tracing::warn;

const TAGESSTAENDE: usize = 3;
/// Woran ein Tagesstand zu erkennen ist; dahinter steht sein Tag.
const TAGESZEICHEN: &str = "vom-";
/// Wie oft und in welchem Abstand ein Griff wiederholt wird, den eine fremde Sperre aufhält — so lange hält ein Virenscanner
/// eine frisch geschriebene Datei.
const SPERRE_VERSUCHE: u32 = 10;
const SPERRE_PAUSE: Duration = Duration::from_millis(30);

/// Warum ein Bestand nicht zu haben ist, obwohl an seinem Platz eine Datei liegt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Lesefehler {
    /// Sie lässt sich nicht öffnen. Ihr Inhalt kann heil sein, also darf sie niemand ersetzen.
    NichtLesbar(String),
    /// Ihr Inhalt taugt nicht.
    Beschaedigt(String),
}

impl Lesefehler {
    pub fn satz(&self) -> &str {
        match self {
            Self::NichtLesbar(satz) | Self::Beschaedigt(satz) => satz,
        }
    }
}

/// Liest einen Bestand; `None`, wenn es ihn noch nicht gibt.
pub fn lies<T: DeserializeOwned>(pfad: &Path) -> Result<Option<T>, Lesefehler> {
    let bytes = match geduldig(|| std::fs::read(pfad)) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(None),
        Err(e) => {
            return Err(Lesefehler::NichtLesbar(format!(
                "{} ist nicht lesbar: {e}",
                pfad.display()
            )));
        }
    };
    entziffere(&bytes).map(Some).map_err(|e| {
        Lesefehler::Beschaedigt(format!(
            "{} ist beschädigt (Zeile {}, Spalte {}): {e}",
            pfad.display(),
            e.line(),
            e.column()
        ))
    })
}

/// Ein BOM vorne ist kein Schaden: Notepad und PowerShell schreiben UTF-8 damit, und `serde_json` weist es ab.
fn entziffere<T: DeserializeOwned>(bytes: &[u8]) -> serde_json::Result<T> {
    serde_json::from_slice(bytes.strip_prefix(b"\xef\xbb\xbf").unwrap_or(bytes))
}

/// Ersetzt die Datei durch `text`.
///
/// Ein Schreiber zugleich: Den ordnet der Aufrufer. Die Vorläufige trägt die Prozessnummer, damit zwei Engines auf demselben
/// Datenordner sich nicht dieselbe teilen.
pub fn ersetze(pfad: &Path, text: &str) -> Result<(), String> {
    if let Some(ordner) = pfad.parent() {
        std::fs::create_dir_all(ordner)
            .map_err(|e| format!("Ordner {} nicht anlegbar: {e}", ordner.display()))?;
    }
    if let Err(e) = hebe_tagesstand_auf(pfad) {
        // Gesichert wird trotzdem: Ohne Tagesstand ist der neue Stand mehr als keiner.
        warn!(datei = %pfad.display(), fehler = %e, "Tagesstand nicht aufgehoben");
    }
    lege_an_den_platz(pfad, text.as_bytes())
        .map_err(|e| format!("{} nicht geschrieben: {e}", pfad.display()))
}

/// Daneben schreiben, durchschreiben, umbenennen — ohne Tagesstand.
pub fn lege_an_den_platz(pfad: &Path, bytes: &[u8]) -> std::io::Result<()> {
    let neben = daneben(pfad, &format!("{}.neu", std::process::id()));
    let ergebnis = std::fs::File::create(&neben)
        .and_then(|mut datei| {
            datei.write_all(bytes)?;
            datei.sync_all()
        })
        .and_then(|()| geduldig(|| std::fs::rename(&neben, pfad)));
    if ergebnis.is_err() {
        let _ = std::fs::remove_file(&neben);
    }
    ergebnis
}

/// Legt den bisherigen Stand beiseite, einmal am Tag — und nur, wenn er sich lesen lässt: Ein beschädigter verdrängte sonst
/// den letzten guten.
fn hebe_tagesstand_auf(pfad: &Path) -> std::io::Result<()> {
    let ziel = daneben(pfad, &format!("{TAGESZEICHEN}{}", crate::logdatei::heute()));
    if ziel.exists() {
        return Ok(());
    }
    let bytes = match std::fs::read(pfad) {
        Ok(bytes) => bytes,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(()),
        Err(e) => return Err(e),
    };
    if entziffere::<IgnoredAny>(&bytes).is_err() {
        return Ok(());
    }
    lege_an_den_platz(&ziel, &bytes)?;
    for alt in tagesstaende(pfad).into_iter().skip(TAGESSTAENDE) {
        let _ = std::fs::remove_file(alt);
    }
    Ok(())
}

/// Die Tagesstände neben der Datei, der jüngste zuerst: Das Datum im Namen ordnet sie.
fn tagesstaende(pfad: &Path) -> Vec<PathBuf> {
    let (Some(name), Some(ordner)) = (pfad.file_name().and_then(|n| n.to_str()), pfad.parent())
    else {
        return Vec::new();
    };
    let anfang = format!("{name}.{TAGESZEICHEN}");
    let mut funde: Vec<PathBuf> = std::fs::read_dir(ordner)
        .into_iter()
        .flatten()
        .flatten()
        .map(|eintrag| eintrag.path())
        .filter(|p| tag_im_namen(p, &anfang).is_some())
        .collect();
    funde.sort();
    funde.reverse();
    funde
}

/// Der Tag eines Tagesstands (`2026-12-24`).
fn tag_im_namen<'a>(pfad: &'a Path, anfang: &str) -> Option<&'a str> {
    let tag = pfad.file_name()?.to_str()?.strip_prefix(anfang)?;
    let echt = tag.len() == 10
        && tag.bytes().enumerate().all(|(i, b)| {
            if i == 4 || i == 7 {
                b == b'-'
            } else {
                b.is_ascii_digit()
            }
        });
    echt.then_some(tag)
}

/// Der jüngste Tagesstand, der sich lesen lässt, und sein Tag, wie man ihn schreibt (`24.12.2026`).
pub fn juengster_tagesstand<T: DeserializeOwned>(pfad: &Path) -> Option<(T, String)> {
    let anfang = format!("{}.{TAGESZEICHEN}", pfad.file_name()?.to_str()?);
    tagesstaende(pfad).into_iter().find_map(|p| {
        let stand = lies(&p).ok()??;
        let tag = tag_im_namen(&p, &anfang)?;
        Some((stand, format!("{}.{}.{}", &tag[8..], &tag[5..7], &tag[..4])))
    })
}

/// Hebt eine beschädigte Datei neben sich auf. Erst danach darf ihr Platz wieder beschrieben werden.
pub fn hebe_beschaedigte_auf(pfad: &Path) -> std::io::Result<PathBuf> {
    let seit = std::fs::metadata(pfad)?
        .modified()?
        .duration_since(std::time::UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    let ziel = daneben(pfad, &format!("beschaedigt-{seit}"));
    if !ziel.exists() {
        std::fs::copy(pfad, &ziel)?;
    }
    Ok(ziel)
}

/// `bibliothek.json` und `vom-2026-12-24` ergeben `bibliothek.json.vom-2026-12-24`.
fn daneben(pfad: &Path, ende: &str) -> PathBuf {
    let mut name = pfad.file_name().unwrap_or_default().to_os_string();
    name.push(".");
    name.push(ende);
    pfad.with_file_name(name)
}

/// Hält gerade jemand anders die Datei? Zugriff verweigert, gerade benutzt, gesperrt.
pub(crate) fn gesperrt(e: &std::io::Error) -> bool {
    matches!(e.raw_os_error(), Some(5 | 32 | 33))
}

/// Wiederholt einen Griff, solange jemand anders die Datei hält; danach gilt sein Fehler.
pub(crate) fn geduldig<T>(mut tat: impl FnMut() -> std::io::Result<T>) -> std::io::Result<T> {
    for _ in 1..SPERRE_VERSUCHE {
        match tat() {
            Err(e) if gesperrt(&e) => std::thread::sleep(SPERRE_PAUSE),
            ergebnis => return ergebnis,
        }
    }
    tat()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn namen(ordner: &Path) -> Vec<String> {
        let mut namen: Vec<String> = std::fs::read_dir(ordner)
            .unwrap()
            .map(|e| e.unwrap().file_name().to_string_lossy().into_owned())
            .collect();
        namen.sort();
        namen
    }

    /// Der Stand vor der ersten Änderung des Tages bleibt liegen. Und neben der Datei bleibt keine Vorläufige.
    #[test]
    fn vor_der_ersten_aenderung_des_tages_bleibt_der_alte_stand_liegen() {
        let ordner = crate::testordner::Testordner::neu("bestand-tag");
        let datei = ordner.join("b.json");
        ersetze(&datei, "[1]").unwrap();
        assert_eq!(
            namen(ordner.pfad()),
            ["b.json"],
            "ein neuer Bestand hat keinen Vorgänger"
        );
        ersetze(&datei, "[1,2]").unwrap();
        ersetze(&datei, "[1,2,3]").unwrap();
        let heute = format!("b.json.vom-{}", crate::logdatei::heute());
        assert_eq!(namen(ordner.pfad()), ["b.json".to_string(), heute]);
        assert_eq!(lies::<Vec<u8>>(&datei).unwrap().unwrap(), [1, 2, 3]);
        assert_eq!(juengster_tagesstand::<Vec<u8>>(&datei).unwrap().0, [1]);
    }

    /// Ein beschädigter Stand verdrängt keinen guten; weggeräumt werden nur eigene Tagesstände, die ältesten zuerst.
    #[test]
    fn ein_beschaedigter_stand_wird_kein_tagesstand() {
        let ordner = crate::testordner::Testordner::neu("bestand-kaputt");
        let datei = ordner.join("b.json");
        for (name, text) in [
            ("b.json.vom-2026-12-01", "[1]"),
            ("b.json.vom-2026-12-02", "[2]"),
            ("b.json.vom-2026-12-03", "kaputt"),
            ("b.json.vom-anderswo", "bleibt"),
        ] {
            std::fs::write(ordner.join(name), text).unwrap();
        }
        std::fs::write(&datei, [0_u8; 64]).unwrap();
        assert!(matches!(
            lies::<Vec<u8>>(&datei),
            Err(Lesefehler::Beschaedigt(_))
        ));
        ersetze(&datei, "[9]").unwrap();
        assert_eq!(
            namen(ordner.pfad()).len(),
            5,
            "die Nullen wurden kein Tagesstand"
        );
        let (stand, tag) = juengster_tagesstand::<Vec<u8>>(&datei).unwrap();
        assert_eq!((stand, tag.as_str()), (vec![2], "02.12.2026"));
        // Kontrolle: Ein heiler Stand wird einer, und der älteste geht dafür.
        ersetze(&datei, "[10]").unwrap();
        assert_eq!(juengster_tagesstand::<Vec<u8>>(&datei).unwrap().0, [9]);
        assert!(!ordner.join("b.json.vom-2026-12-01").exists());
        assert!(ordner.join("b.json.vom-anderswo").exists());
    }

    /// Eine Datei, die ein anderes Programm hält, ist nicht leer: Kurz wird gewartet, danach ist es ein Fehler.
    #[cfg(windows)]
    #[test]
    fn eine_gesperrte_datei_ist_nicht_leer() {
        use std::os::windows::fs::OpenOptionsExt;
        let ordner = crate::testordner::Testordner::neu("bestand-gesperrt");
        let datei = ordner.join("b.json");
        std::fs::write(&datei, "[7]").unwrap();
        let sperre = || {
            std::fs::OpenOptions::new()
                .read(true)
                .share_mode(0)
                .open(&datei)
                .unwrap()
        };
        let halter = sperre();
        assert!(matches!(
            lies::<Vec<u8>>(&datei),
            Err(Lesefehler::NichtLesbar(_))
        ));
        assert!(ersetze(&datei, "[8]").is_err());
        drop(halter);
        assert_eq!(lies::<Vec<u8>>(&datei).unwrap().unwrap(), [7]);
        assert_eq!(
            namen(ordner.pfad()),
            ["b.json"],
            "nichts bleibt daneben liegen"
        );
        let halter = sperre();
        let warte = std::thread::spawn(move || {
            std::thread::sleep(SPERRE_PAUSE * 2);
            drop(halter);
        });
        assert_eq!(lies::<Vec<u8>>(&datei).unwrap().unwrap(), [7]);
        warte.join().unwrap();
    }
}
