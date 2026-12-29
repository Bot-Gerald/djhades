//! Die Sperrliste der Namen: Im Produkt steht kein Künstler-, Personen-, Marken- oder Gerätemodellname.
//! Geteilt von den Wächtertests der Engine (Katalog, Klangpalette) und des MCP-Adapters (Werkzeugliste,
//! Anleitung; eingebunden über `#[path]`).
//!
//! Nur im Testbau.

use serde_json::Value;

const LISTE: &str = include_str!(concat!(
    env!("CARGO_MANIFEST_DIR"),
    "/../proben/geraete/sperrnamen.json"
));

/// Die Einträge der Liste als (Art, Name), erst `teil` (trifft auch mitten im Wort), dann `wort` (nur als
/// ganzes Wort).
fn eintraege() -> Vec<(&'static str, String)> {
    let liste: Value = serde_json::from_str(LISTE).expect("sperrnamen.json ist JSON");
    ["teil", "wort"]
        .into_iter()
        .flat_map(|art| {
            liste[art]
                .as_array()
                .unwrap_or_else(|| panic!("sperrnamen.json: {art} ist keine Liste"))
                .iter()
                .map(move |n| {
                    let name = n.as_str().expect("sperrnamen.json: ein Name ist Text");
                    assert_eq!(
                        name,
                        name.to_lowercase(),
                        "sperrnamen.json: {name} nicht klein"
                    );
                    (art, name.to_string())
                })
        })
        .collect()
}

/// Masseinheiten: Eine Zahl mit Einheit dahinter ist ein Wert, kein Name (`303 px`, `909 ms`).
const EINHEITEN: [&str; 16] = [
    "px", "ms", "s", "hz", "khz", "db", "dbfs", "dbtp", "lu", "lufs", "bpm", "rlh", "%", "frames",
    "cent", "takte",
];

/// Ob `rest` (nach Leerzeichen) mit einer Masseinheit als ganzem Wort beginnt.
fn mit_einheit(rest: &str) -> bool {
    let rest = rest.trim_start_matches([' ', '\u{a0}', '\u{202f}']);
    let wort: String = rest
        .chars()
        .take_while(|c| c.is_alphabetic() || *c == '%')
        .collect();
    EINHEITEN.contains(&wort.as_str())
}

/// Ob `name` in `klein` als ganzes Wort steht: Buchstaben und Ziffern grenzen, und eine Zahl zählt nicht
/// als Teil einer Dezimalzahl (`0,303` und `303.5`) und nicht mit Masseinheit (`303 px`): Das sind Werte,
/// keine Namen.
fn als_wort(klein: &str, name: &str) -> bool {
    let zahl = name.chars().all(|c| c.is_ascii_digit());
    let trenner = |c: char| c == '.' || c == ',';
    klein.match_indices(name).any(|(i, _)| {
        if zahl && mit_einheit(&klein[i + name.len()..]) {
            return false;
        }
        let vor = klein[..i].chars().next_back();
        let mut rest = klein[i + name.len()..].chars();
        let (nach, danach) = (rest.next(), rest.next());
        let grenze_vor = !vor.is_some_and(|c| c.is_alphanumeric() || (zahl && trenner(c)));
        let grenze_nach = !nach.is_some_and(char::is_alphanumeric)
            && !(zahl && nach.is_some_and(trenner) && danach.is_some_and(|c| c.is_ascii_digit()));
        grenze_vor && grenze_nach
    })
}

/// Die Namen der Liste, die `text` trifft; Groß- und Kleinschreibung zählt nicht.
pub fn treffer(text: &str) -> Vec<String> {
    let klein = text.to_lowercase();
    eintraege()
        .into_iter()
        .filter(|(art, name)| match *art {
            "teil" => klein.contains(name.as_str()),
            _ => als_wort(&klein, name),
        })
        .map(|(_, name)| name)
        .collect()
}

/// Der erste Name, der auch mitten im Wort trifft, und die erste Zahl der Liste: Damit prüfen die Kontrollen,
/// dass ein eingeschleuster Name auffällt, gleich welche Liste daliegt.
pub fn beispiele() -> (String, String) {
    let namen = eintraege();
    let erster = |gesucht: &str, zahl: bool| {
        namen
            .iter()
            .find(|(art, name)| {
                *art == gesucht && (!zahl || name.chars().all(|c| c.is_ascii_digit()))
            })
            .map(|(_, name)| name.clone())
            .unwrap_or_else(|| panic!("sperrnamen.json: {gesucht} nennt kein Beispiel"))
    };
    (erster("teil", false), erster("wort", true))
}

/// Jeder Text eines JSON-Baums, der einen Namen trifft, mit seinem Ort: Werte und Schlüssel. Zahlen sind
/// Werte, keine Namen, und werden nicht gelesen.
pub fn treffer_im_baum(wurzel: &Value) -> Vec<String> {
    fn gehe(v: &Value, ort: &str, aus: &mut Vec<String>) {
        match v {
            Value::String(s) => {
                let t = treffer(s);
                if !t.is_empty() {
                    aus.push(format!("{ort}: {s:?} trifft {t:?}"));
                }
            }
            Value::Array(liste) => {
                for (i, x) in liste.iter().enumerate() {
                    gehe(x, &format!("{ort}/{i}"), aus);
                }
            }
            Value::Object(felder) => {
                for (k, x) in felder {
                    let t = treffer(k);
                    if !t.is_empty() {
                        aus.push(format!("{ort}/{k} (Schlüssel) trifft {t:?}"));
                    }
                    gehe(x, &format!("{ort}/{k}"), aus);
                }
            }
            _ => {}
        }
    }
    let mut aus = Vec::new();
    gehe(wurzel, "", &mut aus);
    aus
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Die Regeln der Liste selbst, mit Kontrollen: ein Teilwort mitten in einer Kennung, Groß- und
    /// Kleinschreibung, eine Zahl als Wort neben einem Bindestrich, aber nicht als Teil einer anderen Zahl,
    /// einer Dezimalzahl, eines Hexwerts oder mit Masseinheit. Geprüft wird mit den ersten Einträgen der
    /// Liste, nicht mit festen Namen: Die Probe gilt für jede Liste.
    #[test]
    fn die_sperrliste_trifft_namen_und_laesst_werte_stehen() {
        let (teil, zahl) = beispiele();
        let wort = eintraege()
            .into_iter()
            .find(|(art, name)| *art == "wort" && !name.chars().any(|c| c.is_ascii_digit()))
            .map(|(_, name)| name)
            .expect("ein Wort ohne Ziffern");
        let gross = teil.to_uppercase();
        assert_eq!(treffer(&format!("lethe-club-{gross}")), [teil.as_str()]);
        assert_eq!(
            treffer(&format!("Kern {gross}-{zahl}")),
            [teil.as_str(), zahl.as_str()]
        );
        assert_eq!(treffer(&format!("Leiter{teil}Kern")), [teil.as_str()]);
        assert_eq!(treffer(&format!("ein {wort}.")), [wort.as_str()]);
        assert_eq!(treffer(&format!("Stufe {zahl}.")), [zahl.as_str()]);
        assert_eq!(
            treffer(&format!("{zahl} Stufen, 1600 px: {zahl} px")),
            [zahl.as_str()]
        );
        for wert in [
            format!("1{zahl} Hz"),
            format!("0,{zahl} s"),
            format!("{zahl}.5"),
            format!("{zahl}0"),
            format!("a{zahl}b"),
            format!("{zahl} px"),
            format!("{zahl}\u{a0}ms"),
            format!("x{wort}y"),
            "fb30e66e".to_string(),
            "Schwebung".to_string(),
            "Rund".to_string(),
        ] {
            assert!(treffer(&wert).is_empty(), "{wert} ist kein Name");
        }
        let mut baum = serde_json::json!({"a": ["Rund", {"name": gross}], "b": 909.0});
        baum[format!("Kern {teil}")] = serde_json::json!(303);
        assert_eq!(
            treffer_im_baum(&baum),
            [
                format!("/Kern {teil} (Schlüssel) trifft [{teil:?}]"),
                format!("/a/1/name: {gross:?} trifft [{teil:?}]"),
            ]
        );
    }
}
