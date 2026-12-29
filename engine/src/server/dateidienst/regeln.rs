//! Welche Datei ein Anfragepfad meint und was der Browser davon verlangt: Pfad, Art, Marke, Datum, Bereich.
//!
//! Hier wird nur gerechnet und nachgesehen; die Antwort baut `dateidienst.rs`.

use std::fs::File;
use std::io;
use std::path::{Path, PathBuf};
use std::time::{SystemTime, UNIX_EPOCH};

use crate::logdatei::zivil_aus_tagen;

/// Der aufgelöste Weg zu der Datei, die `pfad` (aus der Anfragezeile, noch prozentkodiert) unter `wurzel` meint.
///
/// Zwei Schranken hintereinander: Jeder Teil des Pfads muss ein gewöhnlicher Dateiname sein, und was die Platte daraus macht,
/// muss in der Wurzel liegen. Die zweite fängt Verweise ab, die aus dem Ordner hinausführen.
pub(super) fn datei_unter(wurzel: &Path, pfad: &str) -> io::Result<PathBuf> {
    let nirgends = || io::Error::from(io::ErrorKind::NotFound);
    let gewuenscht = weg_zu(wurzel, pfad).ok_or_else(nirgends)?;
    let echt = std::fs::canonicalize(gewuenscht)?;
    if echt.starts_with(std::fs::canonicalize(wurzel)?) {
        Ok(echt)
    } else {
        Err(nirgends())
    }
}

/// Öffnet eine Datei zum Ausliefern und sagt, welche Fassung es ist. Ein Ordner ist keine Datei.
pub(super) fn oeffne(weg: &Path, abdruck: Option<&'static str>) -> io::Result<(File, Fassung)> {
    let datei = File::open(weg)?;
    let daten = datei.metadata()?;
    if !daten.is_file() {
        return Err(io::ErrorKind::NotFound.into());
    }
    Ok((
        datei,
        Fassung {
            laenge: daten.len(),
            geaendert: daten.modified()?,
            abdruck,
        },
    ))
}

/// Heißt dieser Fehler für den Browser „gibt es nicht“? Ein Name, den es nicht geben kann, zählt wie einer, den es nicht gibt, und
/// einen Ordner öffnet Windows mit „kein Zugriff“.
pub(super) fn gibt_es_nicht(fehler: &io::Error) -> bool {
    matches!(
        fehler.kind(),
        io::ErrorKind::NotFound
            | io::ErrorKind::PermissionDenied
            | io::ErrorKind::NotADirectory
            | io::ErrorKind::InvalidInput
            | io::ErrorKind::InvalidFilename
    )
}

/// Der Weg, den die Anfrage nennt, oder `None`, wenn sie keine Datei nennt. `//` und `/./` zählen als ein Trenner.
fn weg_zu(wurzel: &Path, pfad: &str) -> Option<PathBuf> {
    let pfad = entschluesselt(pfad)?;
    if pfad.ends_with('/') {
        return None;
    }
    let mut weg = wurzel.to_path_buf();
    for teil in pfad.split('/').filter(|t| !matches!(*t, "" | ".")) {
        if !gewoehnlicher_name(teil) {
            return None;
        }
        weg.push(teil);
    }
    Some(weg)
}

/// Löst `%xx` genau einmal auf. Doppelt Verschlüsseltes (`%252e`) wird darum zu einem Namen, den es nicht gibt.
fn entschluesselt(text: &str) -> Option<String> {
    let mut bytes = Vec::with_capacity(text.len());
    let mut rest = text.bytes();
    let ziffer = |b: Option<u8>| char::from(b?).to_digit(16);
    while let Some(b) = rest.next() {
        bytes.push(if b == b'%' {
            let (hoch, tief) = (ziffer(rest.next())?, ziffer(rest.next())?);
            u8::try_from(hoch * 16 + tief).ok()?
        } else {
            b
        });
    }
    String::from_utf8(bytes).ok()
}

/// Windows liest in Namen mehr hinein, als dasteht: `..` und `\` als Wege, `C:` als Laufwerk, `a.js:x` als Datenstrom, `a.js.`
/// und `a.js ` als `a.js`, `CON` als Gerät. Nichts davon kommt durch.
fn gewoehnlicher_name(name: &str) -> bool {
    let fremd = |z: char| z.is_control() || r#"\/:*?"<>|"#.contains(z);
    !name.contains(fremd) && !name.ends_with(['.', ' ']) && !ist_geraet(name)
}

/// `CON`, `COM1` und Verwandte sind in jedem Ordner ein Gerät, auch mit Endung (`con.js`).
fn ist_geraet(name: &str) -> bool {
    let stamm = name.split('.').next().unwrap_or(name).trim_end();
    let stamm = stamm.to_uppercase();
    let nummer = stamm
        .strip_prefix("COM")
        .or_else(|| stamm.strip_prefix("LPT"));
    matches!(
        stamm.as_str(),
        "CON" | "PRN" | "AUX" | "NUL" | "CONIN$" | "CONOUT$"
    ) || nummer.is_some_and(|n| {
        let mut zeichen = n.chars();
        matches!(zeichen.next(), Some('0'..='9' | '¹' | '²' | '³')) && zeichen.next().is_none()
    })
}

/// Die Art einer Datei nach ihrer Endung. Was hier fehlt, ist eine Folge von Bytes, die der Browser höchstens speichert.
pub(super) fn art(pfad: &Path) -> &'static str {
    let endung = pfad.extension().and_then(|e| e.to_str()).unwrap_or("");
    match endung.to_ascii_lowercase().as_str() {
        "js" | "mjs" => "text/javascript",
        "css" => "text/css",
        "html" => "text/html",
        "json" | "map" => "application/json",
        "txt" => "text/plain",
        "md" => "text/markdown",
        "svg" => "image/svg+xml",
        "png" => "image/png",
        "ico" => "image/x-icon",
        "woff2" => "font/woff2",
        "wav" => "audio/wav",
        "flac" => "audio/flac",
        _ => "application/octet-stream",
    }
}

/// Eine Fassung einer Datei: am Abdruck ihres Inhalts erkannt, wo einer bekannt ist, sonst an Länge und Änderungszeit.
pub(super) struct Fassung {
    pub(super) laenge: u64,
    geaendert: SystemTime,
    abdruck: Option<&'static str>,
}

impl Fassung {
    fn seit_1970(&self) -> std::time::Duration {
        self.geaendert
            .duration_since(UNIX_EPOCH)
            .unwrap_or_default()
    }

    /// Das ETag: Es wechselt mit jeder Änderung, auch innerhalb einer Sekunde.
    pub(super) fn marke(&self) -> String {
        if let Some(abdruck) = self.abdruck {
            return format!("\"{abdruck}\"");
        }
        let zeit = self.seit_1970();
        format!(
            "\"{:x}.{:08x}-{:x}\"",
            zeit.as_secs(),
            zeit.subsec_nanos(),
            self.laenge
        )
    }

    /// `Last-Modified`, wie HTTP es schreibt: `Fri, 25 Dec 2026 01:23:45 GMT`.
    pub(super) fn datum(&self) -> String {
        let sekunden = self.seit_1970().as_secs();
        let tage = i64::try_from(sekunden / 86_400).unwrap_or(0);
        let wochentag =
            ["Thu", "Fri", "Sat", "Sun", "Mon", "Tue", "Wed"][(sekunden / 86_400 % 7) as usize];
        let (jahr, monat, tag) = zivil_aus_tagen(tage);
        let (h, min, s) = (sekunden / 3_600 % 24, sekunden / 60 % 60, sekunden % 60);
        let monat = MONATE[monat as usize - 1];
        format!("{wochentag}, {tag:02} {monat} {jahr:04} {h:02}:{min:02}:{s:02} GMT")
    }

    /// Hat der Browser diese Fassung schon? Nennt er Marken (`If-None-Match`), zählen nur sie, sonst das Datum
    /// (`If-Modified-Since`).
    pub(super) fn schon_da(&self, marken: Option<&str>, seit: Option<&str>) -> bool {
        match (marken, seit.and_then(zeitpunkt)) {
            (Some(marken), _) => {
                let meine = self.marke();
                marken
                    .split(',')
                    .map(|m| m.trim().trim_start_matches("W/"))
                    .any(|m| m == "*" || m == meine)
            }
            (None, Some(seit)) => zeitpunkt(&self.datum()).is_some_and(|meiner| meiner <= seit),
            (None, None) => false,
        }
    }

    /// Welche Bytes hinausgehen. `falls` (`If-Range`) nennt die Fassung, zu der der Browser ein Stück nachholt.
    pub(super) fn ausschnitt(&self, bereich: Option<&str>, falls: Option<&str>) -> Ausschnitt {
        let gilt = falls.is_none_or(|f| f == self.marke() || f == self.datum());
        match bereich.filter(|_| gilt) {
            None => Ausschnitt::Ganz,
            Some(bereich) => {
                ein_bereich(bereich, self.laenge).map_or(Ausschnitt::Unmoeglich, |(von, bis)| {
                    Ausschnitt::Teil { von, bis }
                })
            }
        }
    }
}

const MONATE: [&str; 12] = [
    "Jan", "Feb", "Mar", "Apr", "May", "Jun", "Jul", "Aug", "Sep", "Oct", "Nov", "Dec",
];

/// Ein HTTP-Datum als vergleichbare Zahlen (Jahr, Monat, Tag, Stunde, Minute, Sekunde).
fn zeitpunkt(text: &str) -> Option<[u32; 6]> {
    let teile: Vec<&str> = text.split([' ', ':']).collect();
    let [_, tag, monat, jahr, h, min, s, "GMT"] = teile[..] else {
        return None;
    };
    let monat = MONATE.iter().position(|m| *m == monat)?;
    let zahl = |t: &str| t.parse::<u32>().ok();
    Some([
        zahl(jahr)?,
        u32::try_from(monat).ok()?,
        zahl(tag)?,
        zahl(h)?,
        zahl(min)?,
        zahl(s)?,
    ])
}

#[derive(Debug, PartialEq)]
pub(super) enum Ausschnitt {
    Ganz,
    Teil { von: u64, bis: u64 },
    Unmoeglich,
}

/// Liest `bytes=a-b`, `bytes=a-` oder `bytes=-n` als erstes und letztes Byte. Mehrere Bereiche in einer Anfrage und alles andere
/// sind `None`.
fn ein_bereich(text: &str, laenge: u64) -> Option<(u64, u64)> {
    let zahl = |t: &str| {
        (!t.is_empty() && t.bytes().all(|b| b.is_ascii_digit()))
            .then(|| t.parse::<u64>().ok())
            .flatten()
    };
    let letztes = laenge.checked_sub(1)?;
    let (von, bis) = text.strip_prefix("bytes=")?.split_once('-')?;
    let (von, bis) = match (von, bis) {
        ("", ende) => (laenge.checked_sub(zahl(ende).filter(|n| *n > 0)?)?, letztes),
        (von, "") => (zahl(von)?, letztes),
        (von, bis) => (zahl(von)?, zahl(bis)?.min(letztes)),
    };
    (von <= bis).then_some((von, bis))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testordner::Testordner;
    use std::fs;

    /// `ui/js/index.js` mit einem Geheimnis daneben, das nie hinausdarf.
    fn oberflaeche(name: &str) -> (Testordner, PathBuf) {
        let ordner = Testordner::neu(name);
        let ui = ordner.join("ui");
        fs::create_dir_all(ui.join("js")).unwrap();
        fs::write(ui.join("js/index.js"), "export {};\n").unwrap();
        fs::write(ui.join("js/mit leer & ä.js"), "export {};\n").unwrap();
        fs::write(ui.join("js/100%.js"), "export {};\n").unwrap();
        fs::write(ordner.join("geheim.txt"), "token").unwrap();
        (ordner, ui)
    }

    /// Beide Schritte des Dienstes: den Weg finden und die Datei öffnen.
    fn hole(ui: &Path, pfad: &str) -> io::Result<(File, Fassung)> {
        oeffne(&datei_unter(ui, pfad)?, None)
    }

    #[test]
    fn eine_datei_der_oberflaeche_wird_gefunden() {
        let (_ordner, ui) = oberflaeche("dienst-gut");
        let ziel = fs::canonicalize(ui.join("js/index.js")).unwrap();
        for pfad in [
            "/js/index.js",
            "/js/index%2Ejs",
            "/js%2Findex.js",
            "//js//index.js",
            "/./js/./index.js",
        ] {
            assert_eq!(datei_unter(&ui, pfad).unwrap(), ziel, "{pfad}");
        }
        assert!(hole(&ui, "/js/mit%20leer%20&%20%C3%A4.js").is_ok());
        // Nur einmal entschlüsselt: `%25` ist ein Prozentzeichen im Namen und nicht der Anfang eines weiteren Zeichens.
        assert!(hole(&ui, "/js/100%25.js").is_ok());
    }

    /// Die üblichen Wege hinaus und Namen, die Windows anders liest, als sie dastehen. Jeder endet wie ein Name, den es nicht gibt.
    #[test]
    fn kein_pfad_fuehrt_aus_der_oberflaeche_hinaus() {
        let (ordner, ui) = oberflaeche("dienst-ausbruch");
        // Kontrolle: Das Geheimnis liegt wirklich da, wohin die Wege zeigen.
        assert!(ui.join("../geheim.txt").is_file());
        let voll = ordner.join("geheim.txt").to_string_lossy().into_owned();
        let als_adresse = voll.replace('\\', "/");
        let kodiert = voll.replace('\\', "%5C").replace(':', "%3A");
        let feste = [
            // Punktpfade, einfach, kodiert, doppelt kodiert, mit Rückstrich, mit überlangem UTF-8.
            "/../geheim.txt",
            "/js/../../geheim.txt",
            "/%2e%2e/geheim.txt",
            "/%2E%2E%2Fgeheim.txt",
            "/%252e%252e/geheim.txt",
            "/%252e%252e%252fgeheim.txt",
            "/..\\geheim.txt",
            "/..%5Cgeheim.txt",
            "/js%5C..%5C..%5Cgeheim.txt",
            "/.../geheim.txt",
            "/..%2F",
            "/%c0%ae%c0%ae/geheim.txt",
            "/..%00/geheim.txt",
            "/.. /geheim.txt",
            "/..%20/geheim.txt",
            // Laufwerke, Netzpfade, Gerätepfade.
            "/C:/Windows/win.ini",
            "/C%3A/Windows/win.ini",
            "/C:%5CWindows%5Cwin.ini",
            "/C:",
            "//?/C:/Windows/win.ini",
            "/%5C%5C%3F%5CC:%5CWindows%5Cwin.ini",
            "/%5C%5C.%5CC:%5CWindows%5Cwin.ini",
            "/%5C%5C127.0.0.1%5CC$%5CWindows%5Cwin.ini",
            // Nullbyte und Steuerzeichen.
            "/js/index.js%00",
            "/js/index.js%00.css",
            "/%00",
            "/js/index.js%0A",
            // Datenströme, Kurznamen mit Platzhaltern, was Windows am Ende abschneidet.
            "/js/index.js::$DATA",
            "/js/index.js:geheim",
            "/js:$I30:$INDEX_ALLOCATION/index.js",
            "/js/index.js.",
            "/js/index.js%20",
            "/js/index.*",
            "/js/index.j%3F",
            // Ordner und Unfug.
            "/",
            "",
            "/js",
            "/js/",
            "/js/index.js/",
            "/js/index.js/x",
            "/js/index.js%",
            "/js/index.js%2",
            "/js/index.js%zz",
            "/js/index%+2.js",
            "/js/%ff.js",
        ];
        let lang = format!("/js/{}.js", "a".repeat(40_000));
        let tief = format!("/{}index.js", "js/".repeat(4_000));
        for pfad in feste.into_iter().chain([
            &*format!("/{als_adresse}"),
            &*format!("/{kodiert}"),
            &*lang,
            &*tief,
        ]) {
            let kurz: String = pfad.chars().take(80).collect();
            let fehler = hole(&ui, pfad).err();
            assert!(
                fehler.as_ref().is_some_and(gibt_es_nicht),
                "{kurz}: {fehler:?}"
            );
        }
    }

    #[test]
    fn geraetenamen_sind_keine_dateien() {
        for name in [
            "con",
            "CON",
            "Con.js",
            "con .js",
            "prn",
            "aux.css",
            "NUL",
            "nul.tar.gz",
            "com1",
            "COM9.txt",
            "com0",
            "lpt1.js",
            "com¹",
            "LPT³.css",
            "conin$",
            "CONOUT$.js",
        ] {
            assert!(ist_geraet(name), "{name}");
            assert!(!gewoehnlicher_name(name), "{name}");
        }
        for name in [
            "console.js",
            "com.js",
            "com10.js",
            "auxiliar.css",
            "null.js",
            "icon.js",
            "lpt.css",
            "comet.js",
        ] {
            assert!(gewoehnlicher_name(name), "{name}");
        }
    }

    /// Ein Verweis im Ordner, der hinauszeigt, wird aufgelöst und abgewiesen; einer, der drinnen bleibt, gilt.
    #[cfg(windows)]
    #[test]
    fn ein_verweis_nach_draussen_gilt_nicht() {
        let (ordner, ui) = oberflaeche("dienst-verweis");
        let draussen = ordner.join("draussen");
        fs::create_dir_all(&draussen).unwrap();
        fs::write(draussen.join("offen.js"), "x").unwrap();
        for (name, ziel) in [("hinaus", draussen.clone()), ("drinnen", ui.join("js"))] {
            let gelegt = std::process::Command::new("cmd")
                .args(["/C", "mklink", "/J"])
                .arg(ui.join(name))
                .arg(ziel)
                .output()
                .expect("mklink");
            assert!(gelegt.status.success(), "{gelegt:?}");
        }
        // Kontrolle: Ohne die zweite Schranke läse Windows die Datei.
        assert!(ui.join("hinaus/offen.js").is_file());
        assert!(hole(&ui, "/hinaus/offen.js").is_err());
        assert!(hole(&ui, "/drinnen/index.js").is_ok());
    }

    #[test]
    fn die_art_kommt_aus_der_endung() {
        for (name, erwartet) in [
            ("a.js", "text/javascript"),
            ("A.CSS", "text/css"),
            ("mix.wav", "audio/wav"),
            ("mix.flac", "audio/flac"),
            ("mix.cue", "application/octet-stream"),
            ("ohne", "application/octet-stream"),
            (".js", "application/octet-stream"),
        ] {
            assert_eq!(art(Path::new(name)), erwartet, "{name}");
        }
    }

    fn fassung(sekunden: u64, nanos: u32, laenge: u64) -> Fassung {
        Fassung {
            laenge,
            geaendert: UNIX_EPOCH + std::time::Duration::new(sekunden, nanos),
            abdruck: None,
        }
    }

    /// Das Beispiel aus RFC 9110 und zwei Ränder.
    #[test]
    fn datum_und_marke_haben_ihre_feste_form() {
        let beispiel = fassung(784_111_777, 1_000_000, 4_096);
        assert_eq!(beispiel.datum(), "Sun, 06 Nov 1994 08:49:37 GMT");
        assert_eq!(beispiel.marke(), "\"2ebc98a1.000f4240-1000\"");
        let abdruck = Some("0123456789abcdef");
        let aus_dem_paket = Fassung {
            abdruck,
            ..beispiel
        };
        assert_eq!(aus_dem_paket.marke(), "\"0123456789abcdef\"");
        assert_eq!(fassung(0, 0, 0).datum(), "Thu, 01 Jan 1970 00:00:00 GMT");
        assert_eq!(
            fassung(1_709_164_800, 0, 0).datum(),
            "Thu, 29 Feb 2024 00:00:00 GMT"
        );
        assert_eq!(
            zeitpunkt("Sun, 06 Nov 1994 08:49:37 GMT"),
            Some([1994, 10, 6, 8, 49, 37])
        );
        for falsch in [
            "",
            "Sun, 06 Nov 1994",
            "Sun, 06 Foo 1994 08:49:37 GMT",
            "784111777",
        ] {
            assert_eq!(zeitpunkt(falsch), None, "{falsch}");
        }
    }

    #[test]
    fn der_browser_bekommt_nur_was_er_noch_nicht_hat() {
        let f = fassung(784_111_777, 500, 10);
        let marke = f.marke();
        for marken in [
            marke.clone(),
            format!("W/{marke}"),
            format!("\"alt\", {marke}"),
            "*".to_string(),
        ] {
            assert!(f.schon_da(Some(&marken), None), "{marken}");
        }
        // Dieselbe Sekunde, andere Bruchteile: eine andere Fassung.
        assert!(!f.schon_da(Some(&fassung(784_111_777, 600, 10).marke()), None));
        // Eine genannte Marke entscheidet allein, auch gegen ein passendes Datum.
        assert!(!f.schon_da(Some("\"alt\""), Some(&f.datum())));
        assert!(f.schon_da(None, Some(&f.datum())));
        assert!(f.schon_da(None, Some("Sun, 06 Nov 1994 08:49:38 GMT")));
        assert!(!f.schon_da(None, Some("Sun, 06 Nov 1994 08:49:36 GMT")));
        assert!(!f.schon_da(None, Some("gestern")));
        assert!(!f.schon_da(None, None));
    }

    #[test]
    fn ein_bereich_nennt_erstes_und_letztes_byte() {
        let teil = |von, bis| Ausschnitt::Teil { von, bis };
        let f = fassung(784_111_777, 0, 100);
        for (kopf, erwartet) in [
            ("bytes=0-9", teil(0, 9)),
            ("bytes=0-0", teil(0, 0)),
            ("bytes=90-", teil(90, 99)),
            ("bytes=-7", teil(93, 99)),
            ("bytes=-100", teil(0, 99)),
            ("bytes=95-5000", teil(95, 99)),
            ("bytes=100-", Ausschnitt::Unmoeglich),
            ("bytes=100-200", Ausschnitt::Unmoeglich),
            ("bytes=9-5", Ausschnitt::Unmoeglich),
            ("bytes=-0", Ausschnitt::Unmoeglich),
            ("bytes=-101", Ausschnitt::Unmoeglich),
            ("bytes=-", Ausschnitt::Unmoeglich),
            ("bytes=0-1,3-4", Ausschnitt::Unmoeglich),
            ("bytes= 0-1", Ausschnitt::Unmoeglich),
            ("bytes=+1-2", Ausschnitt::Unmoeglich),
            ("bytes=a-b", Ausschnitt::Unmoeglich),
            ("zeilen=0-1", Ausschnitt::Unmoeglich),
            ("bytes=0-99999999999999999999999", Ausschnitt::Unmoeglich),
        ] {
            assert_eq!(f.ausschnitt(Some(kopf), None), erwartet, "{kopf}");
        }
        assert_eq!(f.ausschnitt(None, None), Ausschnitt::Ganz);
        assert_eq!(
            fassung(0, 0, 0).ausschnitt(Some("bytes=0-"), None),
            Ausschnitt::Unmoeglich
        );
        // Fortsetzen nur bei derselben Fassung.
        assert_eq!(
            f.ausschnitt(Some("bytes=5-"), Some(&f.marke())),
            teil(5, 99)
        );
        assert_eq!(
            f.ausschnitt(Some("bytes=5-"), Some(&f.datum())),
            teil(5, 99)
        );
        assert_eq!(
            f.ausschnitt(Some("bytes=5-"), Some("\"alt\"")),
            Ausschnitt::Ganz
        );
    }
}
