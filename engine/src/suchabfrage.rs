//! Die Abfragesprache der Bibliothek — Parser und Prüfung.
//!
//! Ein eigenes Modul, weil es ein abgeschlossenes Thema mit eigener Grammatik
//! ist und ohne Bibliothek, ohne Audio und ohne Server testbar sein soll.
//!
//! ## Die Grammatik
//!
//! Eine Abfrage ist eine Folge von Wörtern, getrennt durch Leerzeichen. Jedes
//! Wort ist entweder ein Feldausdruck `feld:wert` oder ein freies Wort.
//! Alle Bedingungen müssen zutreffen (und), denn beim Suchen engt man ein.

/// Ein Zahlenvergleich, wie er in `bpm:` und `rating:` vorkommt.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum Vergleich {
    /// Innerhalb eines Bereichs, Grenzen eingeschlossen.
    Zwischen(f64, f64),
    Groesser(f64),
    GroesserGleich(f64),
    Kleiner(f64),
    KleinerGleich(f64),
}

impl Vergleich {
    pub fn trifft(self, wert: f64) -> bool {
        match self {
            Self::Zwischen(a, b) => wert >= a && wert <= b,
            Self::Groesser(a) => wert > a,
            Self::GroesserGleich(a) => wert >= a,
            Self::Kleiner(a) => wert < a,
            Self::KleinerGleich(a) => wert <= a,
        }
    }

    /// Liest `>120`, `>=4`, `<130`, `<=8`, `120-130` oder `128`.
    ///
    /// Eine blosse Zahl bei `bpm:` bedeutet ±`toleranz`: Wer `bpm:128`
    /// tippt, meint nicht exakt 128,000 — erkannte Tempi haben Nachkommastellen,
    /// und eine Suche nach der exakten Zahl fände fast nie etwas.
    pub fn lies(text: &str, toleranz: f64) -> Option<Self> {
        let t = text.trim();
        if let Some(rest) = t.strip_prefix(">=") {
            return rest.trim().parse().ok().map(Self::GroesserGleich);
        }
        if let Some(rest) = t.strip_prefix("<=") {
            return rest.trim().parse().ok().map(Self::KleinerGleich);
        }
        if let Some(rest) = t.strip_prefix('>') {
            return rest.trim().parse().ok().map(Self::Groesser);
        }
        if let Some(rest) = t.strip_prefix('<') {
            return rest.trim().parse().ok().map(Self::Kleiner);
        }
        // Bereich `a-b`. Das Minus darf nicht das Vorzeichen sein — Tempi und
        // Bewertungen sind nie negativ, deshalb wird ab Zeichen 1 gesucht.
        if let Some(strich) = t[1..].find('-').map(|i| i + 1) {
            let a: f64 = t[..strich].trim().parse().ok()?;
            let b: f64 = t[strich + 1..].trim().parse().ok()?;
            return Some(Self::Zwischen(a.min(b), a.max(b)));
        }
        let zahl: f64 = t.parse().ok()?;
        Some(Self::Zwischen(zahl - toleranz, zahl + toleranz))
    }
}

/// Eine einzelne Bedingung aus der Abfrage.
#[derive(Debug, Clone, PartialEq)]
pub enum Bedingung {
    /// Freier Text — muss irgendwo im Suchtext vorkommen.
    Text(String),
    Interpret(String),
    Titel(String),
    Album(String),
    /// Vollstaendiger Elternpfad, vereinheitlicht; keine Teilwortsuche.
    Ordner(String),
    Bpm(Vergleich),
    /// Genau diese Camelot-Lage, kleingeschrieben.
    Tonart(String),
    /// Diese Lage und ihre harmonischen Nachbarn.
    TonartVerwandt(String),
    Bewertung(Vergleich),
    /// Diese Farbmarkierung, oder `None` für „ohne Markierung".
    Farbe(Option<String>),
    /// Dieses Schlagwort, oder `None` für „ohne jedes Schlagwort".
    ///
    /// Anders als Farbe und Bewertung kann ein Track mehrere tragen — deshalb
    /// trifft die Bedingung, wenn eines davon passt.
    Tag(Option<String>),
}

/// Zerlegt eine Abfrage in ihre Bedingungen.
///
/// Schlägt nie fehl: Was nicht als Feldausdruck lesbar ist, wird ein freies
/// Wort. Eine Suchzeile, die beim Tippen zwischendurch unvollständig ist
/// (`bpm:` ohne Zahl), soll keine Fehlermeldung erzeugen, sondern einfach noch
/// nichts einschränken.
pub fn zerlege(abfrage: &str) -> Vec<Bedingung> {
    let mut bedingungen = Vec::new();
    let mut rest = abfrage;
    while !rest.trim_start().is_empty() {
        rest = rest.trim_start();
        let mut ende = rest.find(char::is_whitespace).unwrap_or(rest.len());
        // Nur Ordnerwerte bekommen Anfuehrungszeichen. Freier Text und die uebrigen
        // Feldausdruecke kennen keine.
        if let Some((feld, wert)) = rest.split_once(':')
            && (feld.eq_ignore_ascii_case("ordner") || feld.eq_ignore_ascii_case("folder"))
            && let Some(wert) = wert.strip_prefix('"')
        {
            if let Some(schluss) = wert.find('"') {
                let kandidat = feld.len() + 2 + schluss + 1;
                if rest[kandidat..].starts_with(char::is_whitespace) || kandidat == rest.len() {
                    ende = kandidat;
                }
            } else {
                // Ein noch offenes Zitat beim Tippen ist freier Text.
                ende = rest.len();
            }
        }
        let wort = &rest[..ende];
        rest = &rest[ende..];
        if let Some(b) = feldausdruck(wort) {
            bedingungen.push(b);
        } else {
            bedingungen.push(Bedingung::Text(wort.to_lowercase()));
        }
    }
    bedingungen
}

/// Versucht, ein Wort als `feld:wert` zu lesen. `None`, wenn es keins ist.
fn feldausdruck(wort: &str) -> Option<Bedingung> {
    let (feld, wert) = wort.split_once(':')?;
    if wert.is_empty() {
        return None;
    }
    let wert_klein = wert.to_lowercase();
    match feld.to_lowercase().as_str() {
        "artist" | "interpret" => Some(Bedingung::Interpret(wert_klein)),
        "title" | "titel" => Some(Bedingung::Titel(wert_klein)),
        "album" => Some(Bedingung::Album(wert_klein)),
        "ordner" | "folder" => {
            let wert = if wert.starts_with('"') {
                wert.strip_prefix('"')?.strip_suffix('"')?
            } else {
                wert
            };
            (!wert.trim().is_empty()).then(|| Bedingung::Ordner(normalisiere_ordner(wert)))
        }
        // Toleranz 1,0: Erkannte Tempi haben Nachkommastellen, und wer
        // `bpm:128` tippt, meint „ungefähr 128".
        "bpm" => Vergleich::lies(wert, 1.0).map(Bedingung::Bpm),
        "key" | "tonart" => Some(Bedingung::Tonart(wert_klein)),
        "~key" | "~tonart" => Some(Bedingung::TonartVerwandt(wert_klein)),
        // Toleranz 0: Sterne sind ganze Zahlen.
        "rating" | "sterne" => Vergleich::lies(wert, 0.0).map(Bedingung::Bewertung),
        "color" | "farbe" => Some(Bedingung::Farbe(
            (wert_klein != "keine" && wert_klein != "none").then_some(wert_klein),
        )),
        // Schlagworte. `tag:keine` findet, was gar keines trägt — dieselbe
        // Sonderbedeutung wie bei `farbe:keine`, damit man beides gleich
        // schreibt und nicht nachschlagen muss.
        "tag" | "schlagwort" => Some(Bedingung::Tag(
            (wert_klein != "keine" && wert_klein != "none").then_some(wert_klein),
        )),
        _ => None,
    }
}

/// Bei Windows-Pfaden zaehlen Gross- und Kleinschreibung und die
/// Schraegstrichrichtung nicht.
pub(crate) fn normalisiere_ordner(pfad: &str) -> String {
    let text = pfad.replace('\\', "/").to_lowercase();
    if text == "/" {
        text
    } else {
        text.trim_end_matches('/').to_owned()
    }
}

/// Die harmonischen Nachbarn einer Camelot-Lage, sie selbst eingeschlossen.
///
/// Nach dem Camelot-Rad: dieselbe Zahl in der anderen Tongeschlechts-Spur
/// (8A ↔ 8B), und die Nachbarzahlen derselben Spur (7A, 9A). Das sind die
/// Übergänge, die ohne Reibung klingen.
pub fn camelot_nachbarn(lage: &str) -> Vec<String> {
    let l = lage.trim().to_lowercase();
    let (zahl_teil, spur) = l.split_at(l.len().saturating_sub(1));
    let Ok(zahl) = zahl_teil.parse::<i32>() else {
        return Vec::new();
    };
    if !(1..=12).contains(&zahl) || (spur != "a" && spur != "b") {
        return Vec::new();
    }
    // Das Rad hat zwölf Stellen und schliesst sich: nach 12 kommt 1.
    let vor = if zahl == 12 { 1 } else { zahl + 1 };
    let zurueck = if zahl == 1 { 12 } else { zahl - 1 };
    let andere_spur = if spur == "a" { "b" } else { "a" };
    vec![
        format!("{zahl}{spur}"),
        format!("{zahl}{andere_spur}"),
        format!("{vor}{spur}"),
        format!("{zurueck}{spur}"),
    ]
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ordner_mit_leerzeichen_und_windows_trennern_bleibt_ein_ausdruck() {
        assert_eq!(
            zerlege(r#"ordner:"C:\Meine  Musik\Warmup\" bpm:>=120"#),
            vec![
                Bedingung::Ordner("c:/meine  musik/warmup".into()),
                Bedingung::Bpm(Vergleich::GroesserGleich(120.0))
            ]
        );
        assert_eq!(
            zerlege("FOLDER:C:/Musik/"),
            vec![Bedingung::Ordner("c:/musik".into())]
        );
        assert_eq!(zerlege("ordner:/"), vec![Bedingung::Ordner("/".into())]);
    }

    #[test]
    fn unvollstaendige_ordnerzitate_bleiben_text_und_aendern_keine_anderen_felder() {
        for text in ["ordner:", "ordner:\"\"", "ordner:\"C:/Meine Musik"] {
            assert_eq!(zerlege(text), vec![Bedingung::Text(text.to_lowercase())]);
        }
        assert_eq!(
            zerlege("album:\"Zwei Worte\""),
            vec![
                Bedingung::Album("\"zwei".into()),
                Bedingung::Text("worte\"".into())
            ]
        );
    }

    #[test]
    fn freier_text_bleibt_freier_text() {
        assert_eq!(
            zerlege("nord funk"),
            vec![
                Bedingung::Text("nord".into()),
                Bedingung::Text("funk".into())
            ]
        );
    }

    #[test]
    fn felder_werden_erkannt() {
        assert_eq!(
            zerlege("artist:Nord album:Waldrand"),
            vec![
                Bedingung::Interpret("nord".into()),
                Bedingung::Album("waldrand".into())
            ]
        );
    }

    #[test]
    fn ein_unbekanntes_feld_ist_freier_text() {
        // Kein Fehler: Wer `remix:2019` tippt, meint wahrscheinlich den Text.
        assert_eq!(
            zerlege("remix:2019"),
            vec![Bedingung::Text("remix:2019".into())]
        );
    }

    #[test]
    fn ein_feld_ohne_wert_schraenkt_nichts_ein() {
        // Der Zustand beim Tippen. Eine Fehlermeldung waere hier nur im Weg.
        assert_eq!(zerlege("bpm:"), vec![Bedingung::Text("bpm:".into())]);
    }

    #[test]
    fn bpm_als_blosse_zahl_meint_ungefaehr() {
        let Bedingung::Bpm(v) = &zerlege("bpm:128")[0] else {
            panic!("kein BPM-Ausdruck");
        };
        assert!(v.trifft(128.0));
        assert!(v.trifft(127.4), "erkannte Tempi haben Nachkommastellen");
        assert!(v.trifft(128.9));
        assert!(!v.trifft(130.0));
    }

    #[test]
    fn bpm_bereich_und_vergleiche() {
        let f = |s: &str| {
            let Bedingung::Bpm(v) = &zerlege(s)[0] else {
                panic!("kein BPM-Ausdruck in {s}");
            };
            *v
        };
        let bereich = f("bpm:120-130");
        assert!(bereich.trifft(120.0) && bereich.trifft(130.0) && bereich.trifft(125.0));
        assert!(!bereich.trifft(119.9) && !bereich.trifft(130.1));

        assert!(f("bpm:>120").trifft(120.1) && !f("bpm:>120").trifft(120.0));
        assert!(f("bpm:>=120").trifft(120.0));
        assert!(f("bpm:<130").trifft(129.9) && !f("bpm:<130").trifft(130.0));
        assert!(f("bpm:<=130").trifft(130.0));
    }

    #[test]
    fn ein_verdrehter_bereich_wird_geradegerueckt() {
        let Bedingung::Bpm(v) = &zerlege("bpm:130-120")[0] else {
            panic!("kein BPM-Ausdruck");
        };
        assert!(
            v.trifft(125.0),
            "auch verkehrt herum getippt muss es treffen"
        );
    }

    #[test]
    fn sterne_sind_ganze_zahlen() {
        let Bedingung::Bewertung(v) = &zerlege("rating:4")[0] else {
            panic!("kein Bewertungsausdruck");
        };
        assert!(v.trifft(4.0));
        assert!(
            !v.trifft(3.0),
            "ohne Toleranz \u{2014} vier Sterne sind vier"
        );
        assert!(!v.trifft(5.0));
    }

    #[test]
    fn farbe_und_keine_farbe() {
        assert_eq!(
            zerlege("color:rot"),
            vec![Bedingung::Farbe(Some("rot".into()))]
        );
        assert_eq!(zerlege("color:keine"), vec![Bedingung::Farbe(None)]);
    }

    #[test]
    fn camelot_nachbarn_schliessen_das_rad() {
        let n = camelot_nachbarn("8A");
        assert!(n.contains(&"8a".to_string()), "sich selbst");
        assert!(n.contains(&"8b".to_string()), "die andere Spur");
        assert!(n.contains(&"9a".to_string()) && n.contains(&"7a".to_string()));

        // Das Rad schliesst sich: nach 12 kommt 1.
        let zwoelf = camelot_nachbarn("12B");
        assert!(zwoelf.contains(&"1b".to_string()), "12 -> 1");
        let eins = camelot_nachbarn("1A");
        assert!(eins.contains(&"12a".to_string()), "1 -> 12");
    }

    #[test]
    fn keine_camelot_lage_trifft_nichts_statt_alles() {
        assert!(camelot_nachbarn("C-Dur").is_empty());
        assert!(camelot_nachbarn("13A").is_empty());
        assert!(camelot_nachbarn("8C").is_empty());
        assert!(camelot_nachbarn("").is_empty());
    }

    #[test]
    fn gross_und_kleinschreibung_ist_gleichgueltig() {
        assert_eq!(
            zerlege("ARTIST:Nord"),
            vec![Bedingung::Interpret("nord".into())]
        );
        assert_eq!(zerlege("KEY:8a"), zerlege("key:8A"));
    }
}
