//! Englisch für die wenigen Texte, die nicht aus der Oberfläche kommen: Meldungen, Dateifenster, die Menüleiste am Mac.
//!
//! Die Oberfläche übersetzt sich selbst (`ui/js/sprache.js`). Hier gilt allein die Sprache des Systems, denn diese Texte stehen oft
//! da, bevor eine Seite geladen ist. Das Wörterbuch ist dasselbe; fehlt es, bleibt es beim Deutschen.

use std::collections::HashMap;
use std::sync::OnceLock;

type Buch = HashMap<String, String>;

/// Der Text, wie er auf den Schirm gehört. In Proben immer deutsch, gleich auf welchem Rechner sie laufen.
pub fn schirm(text: &str) -> String {
    static BUCH: OnceLock<Buch> = OnceLock::new();
    let buch = BUCH.get_or_init(|| {
        if cfg!(test) || ist_deutsch(&system()) {
            return Buch::new();
        }
        std::fs::read_to_string(crate::orte::ui().join("sprache/en.json"))
            .ok()
            .and_then(|t| serde_json::from_str(&t).ok())
            .unwrap_or_default()
    });
    uebersetze(buch, text)
}

/// Am Stück, sonst je Teil vor und hinter einem Doppelpunkt („Port 7788 ließ sich nicht belegen: Dort läuft schon …“).
fn uebersetze(buch: &Buch, text: &str) -> String {
    if buch.is_empty() {
        return text.to_string();
    }
    eins(buch, text).unwrap_or_else(|| {
        let teile: Vec<String> = text
            .split(": ")
            .map(|t| eins(buch, t).unwrap_or_else(|| t.to_string()))
            .collect();
        teile.join(": ")
    })
}

/// Ein Eintrag, wörtlich oder mit einer Lücke. Leer heißt im Wörterbuch: im Englischen gleich.
fn eins(buch: &Buch, text: &str) -> Option<String> {
    if let Some(en) = buch.get(text) {
        return Some(if en.is_empty() { text } else { en }.to_string());
    }
    buch.iter()
        .filter_map(|(de, en)| {
            let (vor, nach) = de.split_once("{}")?;
            let fest = vor.len() + nach.len();
            if nach.contains("{}") || en.is_empty() || fest < 10 {
                return None;
            }
            let wert = text.strip_prefix(vor)?.strip_suffix(nach)?;
            Some((fest, en.replace("{1}", "{}").replace("{}", wert)))
        })
        .max_by_key(|(fest, _)| *fest)
        .map(|(_, en)| en)
}

/// `de`, `de-AT`, `de_DE.UTF-8`. Unbekannt gilt als Deutsch: So steht es im Programm.
fn ist_deutsch(kennung: &str) -> bool {
    let k = kennung.trim().to_ascii_lowercase();
    k.is_empty() || k == "de" || k.starts_with("de-") || k.starts_with("de_")
}

/// Die Anzeigesprache des Benutzers; nach ihr richtet sich auch WebView2.
#[cfg(windows)]
fn system() -> String {
    // SICHERHEIT: nimmt nichts, gibt eine Zahl zurück und ändert nichts.
    let kennung = unsafe { windows::Win32::Globalization::GetUserDefaultUILanguage() };
    // Die unteren zehn Bit nennen die Sprache ohne das Land; 7 ist Deutsch.
    if kennung & 0x3ff == 7 { "de" } else { "en" }.to_string()
}

/// Die erste Sprache aus den Systemeinstellungen.
#[cfg(target_os = "macos")]
fn system() -> String {
    objc2_foundation::NSLocale::preferredLanguages()
        .firstObject()
        .map(|s| s.to_string())
        .unwrap_or_default()
}

#[cfg(not(any(windows, target_os = "macos")))]
fn system() -> String {
    std::env::var("LANG").unwrap_or_default()
}

#[cfg(test)]
mod tests {
    use super::*;

    fn buch() -> Buch {
        [
            ("Datei öffnen", "Open file"),
            ("DJ HADES", ""),
            ("Port {} ließ sich nicht belegen", "Could not bind port {}"),
            (
                "Dort läuft schon ein Programm",
                "A program is already running there",
            ),
            ("{} von {} Dateien gelesen", "{} of {} files read"),
        ]
        .map(|(de, en)| (de.to_string(), en.to_string()))
        .into()
    }

    #[test]
    fn ein_satz_kommt_am_stueck_oder_an_seinem_doppelpunkt_ins_englische() {
        let b = buch();
        assert_eq!(uebersetze(&b, "Datei öffnen"), "Open file");
        assert_eq!(uebersetze(&b, "DJ HADES"), "DJ HADES");
        assert_eq!(
            uebersetze(
                &b,
                "Port 127.0.0.1:7788 ließ sich nicht belegen: Dort läuft schon ein Programm"
            ),
            "Could not bind port 127.0.0.1:7788: A program is already running there"
        );
        // Was es nicht kennt, bleibt stehen; zwei Lücken löst nur die Oberfläche.
        assert_eq!(uebersetze(&b, "Etwas anderes"), "Etwas anderes");
        assert_eq!(
            uebersetze(&b, "3 von 5 Dateien gelesen"),
            "3 von 5 Dateien gelesen"
        );
        assert_eq!(uebersetze(&Buch::new(), "Datei öffnen"), "Datei öffnen");
    }

    #[test]
    fn deutsch_ist_deutsch_mit_und_ohne_land() {
        for k in ["de", "de-AT", "de_DE.UTF-8", "DE-CH", ""] {
            assert!(ist_deutsch(k), "{k}");
        }
        for k in ["en", "en-US", "fr_FR.UTF-8", "C.UTF-8", "den"] {
            assert!(!ist_deutsch(k), "{k}");
        }
        // In Proben bleibt alles deutsch, auch auf einem englischen Läufer.
        assert_eq!(schirm("Datei öffnen"), "Datei öffnen");
        let _ = system();
    }
}
