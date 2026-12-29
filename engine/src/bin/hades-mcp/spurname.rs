//! Der Name einer Spur folgt ihrem Klang, solange er der des alten Klangs ist: dieselbe Regel wie
//! `nameNachKlang` in `ui/js/klang-name.js`, hier für den Klang, den der Agent ins Projekt übernimmt. Ein selbst
//! vergebener Name bleibt.

use std::collections::HashMap;

use serde_json::{Value, json};

use crate::Dienst;
use crate::sequenzer_klang::PresetInfo;

/// Die Klangarten mit ihrem Namen, wie `KLANGARTEN` in `ui/js/protocol.js`.
const KLANGARTEN: [(&str, &str); 17] = [
    ("kick", "Kick"),
    ("snare", "Snare"),
    ("hihat", "HiHat"),
    ("clap", "Clap"),
    ("tom", "Tom"),
    ("rim", "Rim"),
    ("cowbell", "Cowbell"),
    ("metalhat", "Metal Hat"),
    ("noise", "Noise"),
    ("bass", "Bass"),
    ("sub", "Sub"),
    ("acid", "Acid"),
    ("epiano", "E-Piano"),
    ("pad", "Pad"),
    ("lead", "Lead"),
    ("pluck", "Pluck"),
    ("stumm", "stumm"),
];

fn art_name(art: &str) -> Option<&'static str> {
    KLANGARTEN.iter().find(|k| k.0 == art).map(|k| k.1)
}

/// Zum Vergleich: ohne Groß und Klein und ohne die Zahl, die zwei gleiche Spuren unterscheidet.
fn schlicht(text: &str) -> String {
    let klein = text.trim().to_lowercase();
    let ohne = klein.trim_end_matches(|c: char| c.is_ascii_digit());
    if ohne.len() == klein.len() {
        return klein;
    }
    ohne.trim_end_matches(|c: char| c.is_whitespace() || c == '_' || c == '-')
        .to_string()
}

fn heisst_wie<'a>(name: &str, namen: impl IntoIterator<Item = &'a str>) -> bool {
    let name = schlicht(name);
    !name.is_empty() && namen.into_iter().any(|n| schlicht(n) == name)
}

fn art(instrument: &Value) -> &str {
    instrument["name"].as_str().unwrap_or_default()
}

fn preset(instrument: &Value) -> Option<&str> {
    instrument.pointer("/parameters/presetId")?.as_str()
}

fn klang_gewechselt(vorher: &Value, nachher: &Value) -> bool {
    art(vorher) != art(nachher) || preset(nachher).is_some_and(|neu| preset(vorher) != Some(neu))
}

/// Der Name nach einem Klangwechsel, oder `None`, wenn die Spur ihren behält.
fn name_nach_klang(
    name: &str,
    vorher: &Value,
    nachher: &Value,
    palette: &[PresetInfo],
) -> Option<String> {
    let (alt, neu) = (art(vorher), art(nachher));
    if !klang_gewechselt(vorher, nachher)
        || neu == "stumm"
        || heisst_wie(name, [neu].into_iter().chain(art_name(neu)))
    {
        return None;
    }
    let alte = palette
        .iter()
        .filter(|p| p.klang == alt)
        .map(|p| p.name.as_str());
    if !heisst_wie(name, [alt].into_iter().chain(art_name(alt)).chain(alte)) {
        return None;
    }
    let wort = preset(nachher)
        .and_then(|id| palette.iter().find(|p| p.heisst(id)))
        .map(|p| p.name.as_str())
        .filter(|n| !n.is_empty())
        .or_else(|| art_name(neu))
        .or_else(|| (!neu.is_empty()).then_some(neu))?;
    (wort != name).then(|| wort.to_string())
}

fn instrument(spur: &Value) -> Option<&Value> {
    spur.pointer("/content/instrument")
        .filter(|i| i.is_object())
}

impl Dienst {
    /// Zieht die Spurnamen von `nachher` dem Klang nach, der gegenüber `vorher` gewechselt hat. Gibt `[alt, neu]` je
    /// umbenannter Spur zurück. Ohne lesbare Palette gelten die Namen der Klangarten.
    pub(crate) fn spurnamen_folgen(&self, vorher: &Value, nachher: &mut Value) -> Vec<Value> {
        let alt: HashMap<&str, &Value> = vorher["tracks"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|t| Some((t["id"].as_str()?, instrument(t)?)))
            .collect();
        let Some(spuren) = nachher["tracks"].as_array_mut() else {
            return Vec::new();
        };
        let mut palette: Option<Vec<PresetInfo>> = None;
        let mut umbenannt = Vec::new();
        for spur in spuren {
            let neu = {
                let (Some(id), Some(name), Some(jetzt)) =
                    (spur["id"].as_str(), spur["name"].as_str(), instrument(spur))
                else {
                    continue;
                };
                let Some(davor) = alt.get(id).filter(|i| klang_gewechselt(i, jetzt)) else {
                    continue;
                };
                let palette = palette.get_or_insert_with(|| self.palette().unwrap_or_default());
                let Some(neu) = name_nach_klang(name, davor, jetzt, palette) else {
                    continue;
                };
                umbenannt.push(json!([name, neu]));
                neu
            };
            spur["name"] = json!(neu);
        }
        umbenannt
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::beat::testbild::{bild_mit_deck_sequenzer, mit};

    fn klang(art: &str, preset: Value) -> Value {
        json!({"name": art, "parameters": {"presetId": preset}})
    }

    fn eintrag(id: &str, name: &str, klang: &str) -> PresetInfo {
        PresetInfo {
            id: id.into(),
            name: name.into(),
            gruppe: "g".into(),
            klang: klang.into(),
            makros: [0.5; 5],
            pegel_db: 0.0,
            frueher: Vec::new(),
        }
    }

    /// Die Regel von `nameNachKlang`, Fall für Fall.
    #[test]
    fn der_spurname_folgt_dem_klang_und_ein_eigener_bleibt() {
        let palette = [
            eintrag("kick-hart", "Kick hart", "kick"),
            eintrag("bass-rau", "Bass rau", "bass"),
        ];
        let epiano = klang("epiano", Value::Null);
        let hart = klang("kick", json!("kick-hart"));
        let rau = klang("bass", json!("bass-rau"));
        let neu = |name: &str, a: &Value, b: &Value| name_nach_klang(name, a, b, &palette);
        assert_eq!(neu("E-Piano", &epiano, &hart).as_deref(), Some("Kick hart"));
        assert_eq!(
            neu("e-piano 2", &epiano, &hart).as_deref(),
            Some("Kick hart")
        );
        assert_eq!(neu("Kick hart", &hart, &rau).as_deref(), Some("Bass rau"));
        assert_eq!(
            neu("E-Piano", &epiano, &klang("pad", Value::Null)).as_deref(),
            Some("Pad")
        );
        // Behalten: selbst benannt, passt zum neuen Klang, unverändert, stumm.
        assert_eq!(neu("Mein Bass", &epiano, &hart), None);
        assert_eq!(neu("Kick", &epiano, &hart), None);
        assert_eq!(neu("E-Piano", &epiano, &epiano), None);
        assert_eq!(neu("E-Piano", &epiano, &klang("stumm", Value::Null)), None);
    }

    #[test]
    fn spurnamen_folgen_nur_an_spuren_mit_neuem_klang() {
        let (d, _) = mit(bild_mit_deck_sequenzer());
        let spur = |id: &str, name: &str, art: &str| json!({"id": id, "name": name, "content": {"instrument": klang(art, Value::Null)}});
        let vorher = json!({"tracks": [spur("a", "Bass", "bass"), spur("b", "Säge", "bass"), spur("c", "Pad", "pad")]});
        let mut nachher = vorher.clone();
        nachher["tracks"][0]["content"]["instrument"]["name"] = json!("lead");
        nachher["tracks"][1]["content"]["instrument"]["name"] = json!("lead");
        let um = d.spurnamen_folgen(&vorher, &mut nachher);
        assert_eq!(um, vec![json!(["Bass", "Lead"])]);
        let namen: Vec<_> = nachher["tracks"]
            .as_array()
            .unwrap()
            .iter()
            .map(|t| t["name"].as_str().unwrap())
            .collect();
        assert_eq!(namen, ["Lead", "Säge", "Pad"]);
    }
}
