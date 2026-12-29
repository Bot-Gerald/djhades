//! Wo DJ HADES seine Ordner hat: eine Stelle für alle.
//!
//! Im Quellbaum setzt der Starter die Variablen. Ein heruntergeladenes Paket hat keinen Starter, eine Mac-App läuft mit dem
//! Arbeitsordner `/`, und unter `Program Files` darf niemand schreiben.
//!
//! Die Reihenfolge ist für jeden Ordner dieselbe: die Umgebungsvariable, dann neben dem Programm, dann der Arbeitsordner (beide
//! nur, wenn der Ordner dort schon liegt), zuletzt der Ort, den das Betriebssystem vorsieht.

use std::ffi::OsString;
use std::path::{Path, PathBuf};

/// Der Name des Ordners auf Windows und dem Mac.
const NAME: &str = "DJ HADES";
/// Derselbe unter Linux: klein und ohne Leerzeichen, wie dort üblich.
const NAME_LINUX: &str = "dj-hades";

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum System {
    Windows,
    Mac,
    /// Linux und seine Verwandten: die Ordner nach der XDG-Vorgabe.
    Andere,
}

const HIER: System = if cfg!(windows) {
    System::Windows
} else if cfg!(target_os = "macos") {
    System::Mac
} else {
    System::Andere
};

/// Alles, wovon die Wahl abhängt, als Werte: So spielen die Proben alle drei Systeme auf einem Rechner durch.
struct Lage<'a> {
    system: System,
    variable: &'a dyn Fn(&str) -> Option<OsString>,
    /// Der Ordner, in dem das Programm liegt.
    programm: Option<&'a Path>,
    /// Der Musikordner, wie ihn das System nennt; `None`, wenn es keinen nennt.
    musik: Option<PathBuf>,
    gibt_es: &'a dyn Fn(&Path) -> bool,
}

impl Lage<'_> {
    fn wert(&self, name: &str) -> Option<PathBuf> {
        (self.variable)(name)
            .filter(|w| !w.is_empty())
            .map(PathBuf::from)
    }

    fn heim(&self) -> Option<PathBuf> {
        self.wert(if self.system == System::Windows {
            "USERPROFILE"
        } else {
            "HOME"
        })
    }

    /// Der Ordner, den das Betriebssystem einem Programm für seine Daten gibt.
    fn systemort(&self) -> Option<PathBuf> {
        match self.system {
            System::Windows => Some(self.wert("LOCALAPPDATA")?.join(NAME)),
            System::Mac => Some(
                self.heim()?
                    .join("Library")
                    .join("Application Support")
                    .join(NAME),
            ),
            // Einen relativen Wert soll man laut Vorgabe übergehen (XDG Base Directory).
            System::Andere => Some(
                self.wert("XDG_DATA_HOME")
                    .filter(|p| p.has_root())
                    .or_else(|| Some(self.heim()?.join(".local").join("share")))?
                    .join(NAME_LINUX),
            ),
        }
    }

    /// Wo das Paket seine festen Teile hat: neben dem Programm, im Bündel einer Mac-App, unter `share` einer Linux-Installation.
    fn paketorte(&self) -> Vec<PathBuf> {
        let Some(neben) = self.programm else {
            return Vec::new();
        };
        let mut orte = vec![neben.to_path_buf()];
        if let Some(darueber) = neben.parent() {
            match self.system {
                System::Windows => {}
                System::Mac => orte.push(darueber.join("Resources")),
                System::Andere => orte.push(darueber.join("share").join(NAME_LINUX)),
            }
        }
        orte
    }

    fn ui(&self) -> PathBuf {
        self.wert("HADES_UI_DIR")
            .or_else(|| {
                self.paketorte()
                    .into_iter()
                    .map(|o| o.join("ui"))
                    .find(|o| (self.gibt_es)(&o.join("index.html")))
            })
            .unwrap_or_else(|| PathBuf::from("ui"))
    }

    /// Ein Datenordner, der schon daliegt: neben dem Programm oder im Quellbaum.
    fn liegt_da(&self) -> Option<PathBuf> {
        let neben = self.programm.map(|p| p.join("daten"));
        if let Some(neben) = neben.filter(|n| (self.gibt_es)(n)) {
            return Some(neben);
        }
        let baum = Path::new("daten");
        ((self.gibt_es)(&Path::new("ui").join("index.html")) && (self.gibt_es)(baum))
            .then(|| baum.to_path_buf())
    }

    fn daten(&self) -> PathBuf {
        self.wert("HADES_DATEN")
            .or_else(|| self.liegt_da())
            .or_else(|| Some(self.systemort()?.join("daten")))
            .unwrap_or_else(|| PathBuf::from("daten"))
    }

    fn aufnahmen(&self) -> PathBuf {
        if let Some(gesetzt) = self.wert("HADES_AUFNAHMEN") {
            return gesetzt;
        }
        if self.wert("HADES_DATEN").is_some() {
            return PathBuf::from("aufnahmen");
        }
        if let Some(daten) = self.liegt_da() {
            return daten.with_file_name("aufnahmen");
        }
        self.musik
            .clone()
            .or_else(|| Some(self.heim()?.join("Music")))
            .map_or_else(|| PathBuf::from("aufnahmen"), |m| m.join(NAME))
    }

    /// Die Orte, an denen der Ordner `klangbaenke` liegen darf, in Suchreihenfolge.
    fn klangbaenke(&self) -> Vec<PathBuf> {
        let mut orte = Vec::new();
        orte.extend(self.wert("HADES_KLANGBAENKE"));
        if let Some(neben) = self.wert("HADES_DATEN").as_deref().and_then(Path::parent) {
            orte.push(neben.join("klangbaenke"));
        }
        orte.extend(
            self.paketorte()
                .into_iter()
                .chain(self.systemort())
                .map(|o| o.join("klangbaenke")),
        );
        orte.push(PathBuf::from("klangbaenke"));
        orte
    }

    /// Wo der Ordner `klangbaenke` hingehört, wenn er fehlt: neben die Daten. Dort bleibt er bei einer neuen Fassung, und in der Mac-App
    /// bräche er die Unterschrift.
    fn klangbaenke_hin(&self) -> PathBuf {
        self.wert("HADES_KLANGBAENKE")
            .unwrap_or_else(|| self.daten().with_file_name("klangbaenke"))
    }
}

struct Orte {
    ui: PathBuf,
    daten: PathBuf,
    aufnahmen: PathBuf,
}

fn mit_lage<T>(tue: impl FnOnce(&Lage) -> T) -> T {
    let programm = std::env::current_exe().ok().map(|p| {
        // Unter Windows bekäme der Pfad so nur ein `\\?\` davor, und Linux löst schon auf.
        let p = if HIER == System::Mac {
            std::fs::canonicalize(&p).unwrap_or(p)
        } else {
            p
        };
        p.parent().map(Path::to_path_buf).unwrap_or_default()
    });
    tue(&Lage {
        system: HIER,
        variable: &|n| std::env::var_os(n),
        programm: programm.as_deref(),
        musik: musikordner(),
        gibt_es: &|p| p.exists(),
    })
}

/// Einmal gewählt, dann fest: Entstünde ein Ordner erst im Lauf, wechselte sonst mitten darin der Ort.
#[cfg(not(test))]
fn orte() -> &'static Orte {
    static ORTE: std::sync::OnceLock<Orte> = std::sync::OnceLock::new();
    ORTE.get_or_init(|| {
        mit_lage(|l| Orte {
            ui: l.ui(),
            daten: l.daten(),
            aufnahmen: l.aufnahmen(),
        })
    })
}

/// In den Proben zählen nur die Variablen, sonst gelten die Namen im Arbeitsordner.
#[cfg(test)]
fn orte() -> Orte {
    let gesetzt = |n: &str, sonst: &str| {
        std::env::var_os(n).map_or_else(|| PathBuf::from(sonst), PathBuf::from)
    };
    Orte {
        ui: gesetzt("HADES_UI_DIR", "ui"),
        daten: gesetzt("HADES_DATEN", "daten"),
        aufnahmen: gesetzt("HADES_AUFNAHMEN", "aufnahmen"),
    }
}

/// Die Oberfläche.
pub fn ui() -> PathBuf {
    orte().ui.clone()
}

/// Projekte, Bibliothek, Einstellungen, Protokoll und alles, was die Engine sonst ablegt.
pub fn daten() -> PathBuf {
    orte().daten.clone()
}

pub fn aufnahmen() -> PathBuf {
    orte().aufnahmen.clone()
}

/// Die Orte, an denen der Ordner `klangbaenke` liegen darf, in Suchreihenfolge.
pub fn klangbaenke() -> Vec<PathBuf> {
    mit_lage(|l| l.klangbaenke())
}

/// Wo der Ordner `klangbaenke` hingehört, wenn er fehlt.
pub fn klangbaenke_hin() -> PathBuf {
    mit_lage(|l| l.klangbaenke_hin())
}

/// Der Ordner, den das Betriebssystem diesem Programm gibt (Trennmodelle, Gedächtnis des Fensters).
pub fn systemort() -> Option<PathBuf> {
    mit_lage(|l| l.systemort())
}

/// Der Benutzerordner. Was darunter liegt, darf die Oberfläche laden.
pub fn heim() -> Option<PathBuf> {
    mit_lage(|l| l.heim())
}

/// Der Musikordner, wie ihn Windows führt; er kann verschoben sein.
#[cfg(windows)]
fn musikordner() -> Option<PathBuf> {
    use std::os::windows::ffi::OsStringExt as _;

    use windows::Win32::System::Com::CoTaskMemFree;
    use windows::Win32::UI::Shell::{FOLDERID_Music, KF_FLAG_DEFAULT, SHGetKnownFolderPath};

    // SAFETY: Die Kennung ist eine Konstante. Den Text legt Windows an; er endet mit einer Null, und er wird genau einmal
    // freigegeben, nachdem er kopiert ist.
    unsafe {
        let roh = SHGetKnownFolderPath(&FOLDERID_Music, KF_FLAG_DEFAULT, None).ok()?;
        let text = OsString::from_wide(roh.as_wide());
        CoTaskMemFree(Some(roh.0.cast_const().cast()));
        (!text.is_empty()).then(|| PathBuf::from(text))
    }
}

/// Der Musikordner anderswo: Linux führt ihn in `user-dirs.dirs` („Musik“ auf Deutsch), der Mac nennt ihn immer `Music`.
#[cfg(not(windows))]
fn musikordner() -> Option<PathBuf> {
    if HIER != System::Andere {
        return None;
    }
    let heim = PathBuf::from(std::env::var_os("HOME")?);
    let ordner = std::env::var_os("XDG_CONFIG_HOME")
        .map(PathBuf::from)
        .filter(|p| p.has_root())
        .unwrap_or_else(|| heim.join(".config"));
    musik_aus(
        &std::fs::read_to_string(ordner.join("user-dirs.dirs")).ok()?,
        &heim,
    )
}

/// Die Zeile `XDG_MUSIC_DIR="$HOME/Musik"`. Die Vorgabe erlaubt nur diese Form oder einen ganzen Pfad.
#[cfg(any(test, not(windows)))]
fn musik_aus(text: &str, heim: &Path) -> Option<PathBuf> {
    let wert = text
        .lines()
        .find_map(|z| z.trim().strip_prefix("XDG_MUSIC_DIR="))?
        .trim()
        .trim_matches('"');
    match wert.strip_prefix("$HOME/") {
        Some("") => None,
        Some(rest) => Some(heim.join(rest)),
        None => (wert.len() > 1 && wert.starts_with('/')).then(|| PathBuf::from(wert)),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Wählt für ein System, mit den gesetzten Variablen und den Pfaden, die es dort gibt.
    fn auf<T>(
        system: System,
        variablen: &[(&str, &str)],
        programm: &str,
        da: &[&str],
        tue: impl FnOnce(&Lage) -> T,
    ) -> T {
        let variable = |n: &str| {
            variablen
                .iter()
                .find(|(k, _)| *k == n)
                .map(|(_, w)| OsString::from(w))
        };
        let da: Vec<PathBuf> = da.iter().map(PathBuf::from).collect();
        tue(&Lage {
            system,
            variable: &variable,
            programm: Some(Path::new(programm)),
            musik: None,
            gibt_es: &|p| da.iter().any(|d| d == p),
        })
    }

    const WIN: &[(&str, &str)] = &[
        ("USERPROFILE", "C:/Users/gast"),
        ("LOCALAPPDATA", "C:/Users/gast/AppData/Local"),
    ];
    const UNIX: &[(&str, &str)] = &[("HOME", "/heim/gast")];

    fn alle(l: &Lage) -> [PathBuf; 3] {
        [l.ui(), l.daten(), l.aufnahmen()]
    }

    fn pfade(p: [&str; 3]) -> [PathBuf; 3] {
        p.map(PathBuf::from)
    }

    /// Ein entpacktes Paket: Die Oberfläche liegt neben dem Programm, die Daten beim Benutzer. Der Arbeitsordner zählt nicht.
    #[test]
    fn ein_fremdes_paket_findet_alles_und_schreibt_nie_neben_sich() {
        for programm in [
            "C:/Users/gast/Downloads/DJ HADES",
            "C:/Program Files/DJ HADES",
        ] {
            let seite = format!("{programm}/ui/index.html");
            assert_eq!(
                auf(System::Windows, WIN, programm, &[&seite], alle),
                [
                    PathBuf::from(format!("{programm}/ui")),
                    PathBuf::from("C:/Users/gast/AppData/Local/DJ HADES/daten"),
                    PathBuf::from("C:/Users/gast/Music/DJ HADES"),
                ]
            );
        }
    }

    /// Eine Mac-App läuft mit dem Arbeitsordner `/` und hat ihre festen Teile unter `Contents/Resources`.
    #[test]
    fn die_mac_app_findet_ihre_oberflaeche_im_buendel() {
        let programm = "/Applications/DJ HADES.app/Contents/MacOS";
        let seite = "/Applications/DJ HADES.app/Contents/Resources/ui/index.html";
        assert_eq!(
            auf(System::Mac, UNIX, programm, &[seite], alle),
            pfade([
                "/Applications/DJ HADES.app/Contents/Resources/ui",
                "/heim/gast/Library/Application Support/DJ HADES/daten",
                "/heim/gast/Music/DJ HADES",
            ])
        );
        let baenke = auf(System::Mac, UNIX, programm, &[], |l| l.klangbaenke());
        assert!(baenke.contains(&PathBuf::from(
            "/Applications/DJ HADES.app/Contents/Resources/klangbaenke"
        )));
    }

    #[test]
    fn linux_haelt_sich_an_die_vorgabe_der_ordner() {
        let seite = "/usr/share/dj-hades/ui/index.html";
        assert_eq!(
            auf(System::Andere, UNIX, "/usr/bin", &[seite], alle),
            pfade([
                "/usr/share/dj-hades/ui",
                "/heim/gast/.local/share/dj-hades/daten",
                "/heim/gast/Music/DJ HADES",
            ])
        );
        let mit = |wert| [("HOME", "/heim/gast"), ("XDG_DATA_HOME", wert)];
        assert_eq!(
            auf(System::Andere, &mit("/platte/xdg"), "/usr/bin", &[], |l| l
                .daten()),
            PathBuf::from("/platte/xdg/dj-hades/daten")
        );
        // Ein relativer Wert gilt nicht.
        assert_eq!(
            auf(System::Andere, &mit("xdg"), "/usr/bin", &[], |l| l.daten()),
            PathBuf::from("/heim/gast/.local/share/dj-hades/daten")
        );
    }

    /// Der Starter des Entwicklers setzt die Variablen, und dabei bleibt es, was immer sonst daliegt.
    #[test]
    fn die_variablen_gewinnen_immer() {
        let gesetzt = [
            ("USERPROFILE", "C:/Users/gast"),
            ("LOCALAPPDATA", "C:/Users/gast/AppData/Local"),
            ("HADES_UI_DIR", "D:/paket/ui"),
            ("HADES_DATEN", "D:/projekt/daten"),
            ("HADES_AUFNAHMEN", "D:/projekt/aufnahmen"),
        ];
        let da = [
            "D:/paket/daten",
            "D:/paket/ui/index.html",
            "ui/index.html",
            "daten",
        ];
        assert_eq!(
            auf(System::Windows, &gesetzt, "D:/paket", &da, alle),
            pfade(["D:/paket/ui", "D:/projekt/daten", "D:/projekt/aufnahmen"])
        );
        assert_eq!(
            auf(System::Windows, &gesetzt, "D:/paket", &da, |l| l
                .klangbaenke())[0],
            PathBuf::from("D:/projekt/klangbaenke")
        );
    }

    /// Eine Probe stellt nur den Datenordner um. Ihre Aufnahmen landen im Arbeitsordner, nie im Musikordner.
    #[test]
    fn wer_nur_die_daten_umstellt_nimmt_nie_in_den_musikordner_auf() {
        let gesetzt = [
            ("USERPROFILE", "C:/Users/gast"),
            ("HADES_DATEN", "D:/probe"),
        ];
        assert_eq!(
            auf(System::Windows, &gesetzt, "D:/paket", &[], |l| l
                .aufnahmen()),
            PathBuf::from("aufnahmen")
        );
        // Ein leerer Wert ist kein Wert.
        let leer = [("USERPROFILE", "C:/Users/gast"), ("HADES_DATEN", "")];
        assert_eq!(
            auf(System::Windows, &leer, "D:/paket", &[], |l| l.aufnahmen()),
            PathBuf::from("C:/Users/gast/Music/DJ HADES")
        );
    }

    /// Liegt `daten` neben dem Programm, bleibt alles dort: der Stick. Im Quellbaum gilt `daten` im Arbeitsordner, aber nur, wenn
    /// dort auch die Oberfläche liegt, denn `daten` heißt mancher Ordner.
    #[test]
    fn ein_vorhandener_datenordner_gewinnt_vor_dem_system() {
        let stick = ["E:/DJ HADES/daten", "E:/DJ HADES/ui/index.html"];
        assert_eq!(
            auf(System::Windows, WIN, "E:/DJ HADES", &stick, alle),
            pfade([
                "E:/DJ HADES/ui",
                "E:/DJ HADES/daten",
                "E:/DJ HADES/aufnahmen"
            ])
        );
        let baum = ["ui/index.html", "daten"];
        assert_eq!(
            auf(System::Windows, WIN, "D:/bau/debug", &baum, alle),
            pfade(["ui", "daten", "aufnahmen"])
        );
        assert_eq!(
            auf(System::Windows, WIN, "D:/bau/debug", &["daten"], |l| l
                .daten()),
            PathBuf::from("C:/Users/gast/AppData/Local/DJ HADES/daten")
        );
    }

    /// Die mitgelieferten Klangbänke liegen beim Programm, am Mac in der App. Fehlen sie, nennt der Satz dazu einen Ort neben den Daten,
    /// und dort findet die Engine sie auch.
    #[test]
    fn mitgelieferte_klangbaenke_gewinnen_und_fehlende_gehoeren_neben_die_daten() {
        for (system, variablen, programm, mitgeliefert, hin) in [
            (
                System::Windows,
                WIN,
                "C:/DJ HADES",
                "C:/DJ HADES/klangbaenke",
                "C:/Users/gast/AppData/Local/DJ HADES/klangbaenke",
            ),
            (
                System::Mac,
                UNIX,
                "/Applications/DJ HADES.app/Contents/MacOS",
                "/Applications/DJ HADES.app/Contents/Resources/klangbaenke",
                "/heim/gast/Library/Application Support/DJ HADES/klangbaenke",
            ),
            (
                System::Andere,
                UNIX,
                "/opt/DJ HADES",
                "/opt/DJ HADES/klangbaenke",
                "/heim/gast/.local/share/dj-hades/klangbaenke",
            ),
        ] {
            let (orte, ort) = auf(system, variablen, programm, &[], |l| {
                (l.klangbaenke(), l.klangbaenke_hin())
            });
            assert_eq!(ort, PathBuf::from(hin));
            let stelle = |p: &str| orte.iter().position(|o| o == Path::new(p)).unwrap();
            assert!(stelle(mitgeliefert) < stelle(hin));
        }
        // Am Stick liegen die Daten neben dem Programm, also auch die Bänke. Davor gilt, was jemand selbst nennt.
        for (name, wert, hin) in [
            ("HADES_DATEN", "", "E:/DJ HADES/klangbaenke"),
            ("HADES_DATEN", "D:/projekt/daten", "D:/projekt/klangbaenke"),
            ("HADES_KLANGBAENKE", "D:/klaenge", "D:/klaenge"),
        ] {
            let stick = ["E:/DJ HADES/daten"];
            let ort = auf(
                System::Windows,
                &[(name, wert)],
                "E:/DJ HADES",
                &stick,
                |l| l.klangbaenke_hin(),
            );
            assert_eq!(ort, PathBuf::from(hin));
        }
    }

    /// Ohne jede Auskunft bleibt es bei den Namen im Arbeitsordner; niemand schreibt in die Wurzel der Platte.
    #[test]
    fn ohne_auskunft_bleibt_der_arbeitsordner() {
        for system in [System::Windows, System::Mac, System::Andere] {
            assert_eq!(
                auf(system, &[], "/opt/hades", &[], alle),
                pfade(["ui", "daten", "aufnahmen"])
            );
        }
    }

    #[test]
    fn der_musikordner_aus_den_benutzerordnern_von_linux() {
        let heim = Path::new("/heim/gast");
        let deutsch =
            "# Kommentar\nXDG_DESKTOP_DIR=\"$HOME/Schreibtisch\"\nXDG_MUSIC_DIR=\"$HOME/Musik\"\n";
        assert_eq!(musik_aus(deutsch, heim), Some(heim.join("Musik")));
        assert_eq!(
            musik_aus("XDG_MUSIC_DIR=\"/platte/toene\"", heim),
            Some(PathBuf::from("/platte/toene"))
        );
        // `$HOME/` allein heißt: Es gibt keinen eigenen Ordner dafür.
        for ohne in [
            "XDG_MUSIC_DIR=\"$HOME/\"",
            "XDG_MUSIC_DIR=\"musik\"",
            "XDG_MUSIC_DIR=\"/\"",
            "",
        ] {
            assert_eq!(musik_aus(ohne, heim), None, "{ohne}");
        }
    }

    /// Im Testlauf gilt nur, was gesetzt ist.
    #[test]
    fn im_testlauf_bleibt_alles_im_arbeitsordner() {
        if std::env::var_os("HADES_DATEN").is_none() {
            assert_eq!(daten(), PathBuf::from("daten"));
        }
        if std::env::var_os("HADES_AUFNAHMEN").is_none() {
            assert_eq!(aufnahmen(), PathBuf::from("aufnahmen"));
        }
    }
}
