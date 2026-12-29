//! Das Laufprotokoll auf die Platte, mit Tagesrotation.
//!
//! Im eigenen WebView2-Fenster gibt es keine Konsole; hier lässt sich ein Absturz
//! auch am nächsten Tag noch nachlesen.

use std::fs::{File, OpenOptions};
use std::io::{self, Write};
use std::path::{Path, PathBuf};
use std::sync::Mutex;

/// Vierzehn, weil ein Fehlerbericht typischerweise „letzte Woche" sagt und
/// eine Woche Reserve dahinter nicht schadet. Bei rund 100 KB je Tag sind
/// das etwa 1,4 MB — nichts, was man verwalten müsste.
const TAGE: usize = 14;

/// Wohin geschrieben wird. Über `HADES_DATEN` umstellbar, wie alles andere.
fn ordner() -> PathBuf {
    crate::orte::daten().join("logs")
}

/// Der Dateiname für einen Tag: `hades-2026-09-04.log`.
fn name_fuer(tag: &str) -> String {
    format!("hades-{tag}.log")
}

/// Das heutige Datum als `2026-09-04`.
///
/// Aus `SystemTime` gerechnet statt über ein Datums-Crate: Das ist die
/// bürgerliche Kalenderrechnung nach Howard Hinnant („days from civil"),
/// rund zwanzig Zeilen, und sie ist für UTC exakt.
pub(crate) fn heute() -> String {
    let sekunden = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let tage = sekunden.div_euclid(86_400);
    let (j, m, t) = zivil_aus_tagen(tage);
    format!("{j:04}-{m:02}-{t:02}")
}

/// Zeitpunkt für einen Dateinamen: `20260905-183042` (UTC, mit Sekunden).
///
/// Steht hier und nicht beim Aufrufer, obwohl kein Log ihn braucht: Die
/// bürgerliche Kalenderrechnung [`zivil_aus_tagen`] liegt in dieser Datei, und eine
/// zweite Kopie davon liefe irgendwann auseinander. Gebraucht wird er von
/// `muster::nach_wav`, wenn ein Render ohne Wunschnamen kommt.
pub(crate) fn zeitstempel_kompakt() -> String {
    let sekunden = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.as_secs() as i64)
        .unwrap_or(0);
    let (j, m, t) = zivil_aus_tagen(sekunden.div_euclid(86_400));
    let im_tag = sekunden.rem_euclid(86_400);
    let (std, min, sek) = (im_tag / 3600, (im_tag % 3600) / 60, im_tag % 60);
    format!("{j:04}{m:02}{t:02}-{std:02}{min:02}{sek:02}")
}

/// Tage seit 1970-01-01 → (Jahr, Monat, Tag).
///
/// Nach Howard Hinnant, *chrono-Compatible Low-Level Date Algorithms*
/// (`civil_from_days`).
pub(crate) fn zivil_aus_tagen(tage: i64) -> (i64, u32, u32) {
    let z = tage + 719_468;
    let aera = if z >= 0 { z } else { z - 146_096 } / 146_097;
    let tag_der_aera = z - aera * 146_097; // 0…146096
    let jahr_der_aera =
        (tag_der_aera - tag_der_aera / 1460 + tag_der_aera / 36524 - tag_der_aera / 146_096) / 365;
    let jahr = jahr_der_aera + aera * 400;
    let tag_des_jahres =
        tag_der_aera - (365 * jahr_der_aera + jahr_der_aera / 4 - jahr_der_aera / 100);
    let mp = (5 * tag_des_jahres + 2) / 153; // 0…11, beginnt im Maerz
    let tag = (tag_des_jahres - (153 * mp + 2) / 5 + 1) as u32;
    let monat = if mp < 10 { mp + 3 } else { mp - 9 } as u32;
    (if monat <= 2 { jahr + 1 } else { jahr }, monat, tag)
}

/// Der Logordner, wie ihn die Engine benutzt — für den Panik-Hook.
pub(crate) fn log_ordner() -> PathBuf {
    ordner()
}

/// Schreibt eine Zeile in die heutige Tagesdatei — ohne jedes Schloss.
///
/// Nicht durch den [`Tageslog`]: Ein Panik-Hook läuft in dem Thread, der gerade
/// panickt, und der kann dessen Schloss noch halten.
pub(crate) fn panik_zeile_in(ordner: &Path, text: &str) {
    let Some(mut datei) = oeffne(ordner, &heute()) else {
        return;
    };
    let zeile = format!("{} ERROR hades_engine: {text}\n", zeitpunkt_iso());
    let _ = datei.write_all(zeile.as_bytes());
    let _ = datei.flush();
}

/// Der Zeitpunkt am Anfang jeder Zeile: `2026-09-08T11:12:13.000450Z` (UTC, immer 27 Zeichen).
pub(crate) fn zeitpunkt_iso() -> String {
    zeitpunkt_aus(
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap_or_default(),
    )
}

fn zeitpunkt_aus(seit_1970: std::time::Duration) -> String {
    let sekunden = seit_1970.as_secs() as i64;
    let (j, m, t) = zivil_aus_tagen(sekunden.div_euclid(86_400));
    let im_tag = sekunden.rem_euclid(86_400);
    let (std, min, sek) = (im_tag / 3600, (im_tag % 3600) / 60, im_tag % 60);
    let mikro = seit_1970.subsec_micros();
    format!("{j:04}-{m:02}-{t:02}T{std:02}:{min:02}:{sek:02}.{mikro:06}Z")
}

/// Ein Schreiber, der bei Tageswechsel die Datei wechselt.
pub struct Tageslog {
    inneres: Mutex<Offen>,
    /// Der Logordner, einmal beim Anlegen bestimmt. Der Tageswechsel öffnet
    /// die nächste Datei im selben Ordner, ohne die Umgebung erneut zu lesen.
    ordner: PathBuf,
}

struct Offen {
    tag: String,
    datei: Option<File>,
}

impl Tageslog {
    /// Legt den Ordner an und öffnet die heutige Datei.
    ///
    /// Schlägt das fehl, wird nicht abgebrochen: Eine Engine, die wegen
    /// eines Logordners nicht startet, ist schlimmer als eine ohne Log. Der
    /// Fehler steht dann auf `stderr`, wo ihn ein Terminalstart sieht.
    pub fn neu() -> Self {
        Self::neu_in(ordner())
    }

    /// Wie [`Tageslog::neu`], aber mit ausdrücklichem Ordner — die Tests brauchen so
    /// keine Umgebungsvariable.
    pub fn neu_in(ordner: PathBuf) -> Self {
        let tag = heute();
        let datei = oeffne(&ordner, &tag);
        if datei.is_none() {
            eprintln!(
                "Hinweis: Das Laufprotokoll konnte nicht geschrieben werden ({}). \
                 Die Engine läuft weiter.",
                ordner.display()
            );
        }
        raeume_auf(&ordner);
        Self {
            inneres: Mutex::new(Offen { tag, datei }),
            ordner,
        }
    }
}

fn oeffne(ordner: &Path, tag: &str) -> Option<File> {
    std::fs::create_dir_all(ordner).ok()?;
    OpenOptions::new()
        .create(true)
        .append(true)
        .open(ordner.join(name_fuer(tag)))
        .ok()
}

/// Löscht, was älter ist als `TAGE` Dateien.
///
/// Über den Namen sortiert, nicht über die Änderungszeit: Der Name trägt
/// das Datum in einer Form, die lexikografisch aufsteigt, und ist damit
/// unabhängig davon, ob jemand eine Datei angefasst hat.
fn raeume_auf(ordner: &Path) {
    let Ok(eintraege) = std::fs::read_dir(ordner) else {
        return;
    };
    let mut logs: Vec<PathBuf> = eintraege
        .flatten()
        .map(|e| e.path())
        .filter(|p| {
            p.file_name()
                .and_then(|n| n.to_str())
                .is_some_and(|n| n.starts_with("hades-") && n.ends_with(".log"))
        })
        .collect();
    if logs.len() <= TAGE {
        return;
    }
    logs.sort();
    let weg = logs.len() - TAGE;
    for p in logs.into_iter().take(weg) {
        let _ = std::fs::remove_file(p);
    }
}

impl Write for &Tageslog {
    fn write(&mut self, puffer: &[u8]) -> io::Result<usize> {
        // Ein vergifteter Mutex darf das Protokollieren nicht beenden - er
        // heisst nur, dass ein anderer Schreiber gepanickt ist, und genau
        // dann will man die Zeile erst recht haben.
        let mut inneres = self.inneres.lock().unwrap_or_else(|v| v.into_inner());
        let jetzt = heute();
        if jetzt != inneres.tag {
            inneres.datei = oeffne(&self.ordner, &jetzt);
            inneres.tag = jetzt;
            raeume_auf(&self.ordner);
        }
        match inneres.datei.as_mut() {
            // Ohne Datei still weiterlaufen.
            None => Ok(puffer.len()),
            Some(f) => f.write(puffer),
        }
    }

    fn flush(&mut self) -> io::Result<()> {
        let mut inneres = self.inneres.lock().unwrap_or_else(|v| v.into_inner());
        match inneres.datei.as_mut() {
            None => Ok(()),
            Some(f) => f.flush(),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn beat_zeitstempel_enthaelt_stunden_minuten_und_sekunden() {
        let zeit = zeitstempel_kompakt();
        assert_eq!(zeit.len(), 15, "JJJJMMTT-HHMMSS: {zeit}");
        assert_eq!(zeit.as_bytes()[8], b'-');
        assert!(zeit[..8].bytes().all(|b| b.is_ascii_digit()));
        assert!(zeit[9..].bytes().all(|b| b.is_ascii_digit()));
        assert!(zeit[9..11].parse::<u32>().unwrap() < 24);
        assert!(zeit[11..13].parse::<u32>().unwrap() < 60);
        assert!(zeit[13..15].parse::<u32>().unwrap() < 60);
    }

    /// Die Datumsrechnung gegen bekannte Werte.
    ///
    /// Mit Kontrolle: Ohne den Schalttag-Fall bestünde der Test auch
    /// dann, wenn die Rechnung den Februar falsch zählt.
    #[test]
    fn tage_werden_zu_kalenderdaten() {
        assert_eq!(zivil_aus_tagen(0), (1970, 1, 1), "der Nullpunkt von Unix");
        assert_eq!(zivil_aus_tagen(1), (1970, 1, 2));
        assert_eq!(
            zivil_aus_tagen(365),
            (1971, 1, 1),
            "1970 war kein Schaltjahr"
        );
        assert_eq!(
            zivil_aus_tagen(11_016),
            (2000, 2, 29),
            "der 29. Februar 2000"
        );
        assert_eq!(zivil_aus_tagen(11_017), (2000, 3, 1));
        assert_eq!(zivil_aus_tagen(20_700), (2026, 9, 4));
    }

    /// Die Bruchteile behalten ihre führenden Nullen, sonst sortierten sich Zeilen derselben Sekunde falsch.
    #[test]
    fn der_zeitpunkt_hat_immer_dieselbe_laenge() {
        let bei = |sekunden: u64, mikro: u32| {
            zeitpunkt_aus(std::time::Duration::new(sekunden, mikro * 1_000 + 999))
        };
        assert_eq!(bei(0, 0), "1970-01-01T00:00:00.000000Z");
        assert_eq!(bei(1_788_520_333, 450), "2026-09-04T11:12:13.000450Z");
        assert_eq!(bei(1_788_520_333, 999_999), "2026-09-04T11:12:13.999999Z");
        assert_eq!(zeitpunkt_iso().len(), 27);
    }

    /// Der Name traegt das Datum so, dass Sortieren nach Namen die Reihenfolge
    /// nach Zeit ergibt - darauf verlaesst sich `raeume_auf`.
    #[test]
    fn namen_sortieren_sich_zeitlich() {
        let mut namen = vec![
            name_fuer("2026-09-04"),
            name_fuer("2025-12-31"),
            name_fuer("2026-01-01"),
        ];
        namen.sort();
        assert_eq!(
            namen,
            vec![
                name_fuer("2025-12-31"),
                name_fuer("2026-01-01"),
                name_fuer("2026-09-04"),
            ],
            "sonst loescht `raeume_auf` die falschen Dateien"
        );
    }

    /// Geschrieben wird wirklich, und in die Datei des heutigen Tages.
    #[test]
    fn schreibt_in_die_tagesdatei() {
        let ordner = crate::testordner::Testordner::neu("logtest");
        let log = Tageslog::neu_in(ordner.join("logs"));
        (&log).write_all(b"eine Zeile\n").expect("schreiben");
        (&log).flush().expect("leeren");

        let pfad = ordner.join("logs").join(name_fuer(&heute()));
        let inhalt = std::fs::read_to_string(&pfad).expect("Datei muss es geben");
        assert!(
            inhalt.contains("eine Zeile"),
            "die Zeile steht nicht in {pfad:?}"
        );

        assert!(!inhalt.contains("nie geschrieben"));
    }
}
