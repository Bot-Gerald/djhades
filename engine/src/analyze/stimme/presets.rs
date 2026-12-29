//! Werkseinstellungen. Sie setzen nur, was sie nennen; der Rest steht auf der Vorgabe.
//! Tonart, Tempo und Taktlage gehören dem Clip und kommen nie aus einem Preset.

use serde_json::{Value, json};

use super::wahl::Stimmwahl;

fn schritte(muster: &str) -> Value {
    Value::Array(
        muster
            .chars()
            .filter(|c| !c.is_whitespace())
            .map(|c| json!(c == 'x'))
            .collect(),
    )
}

fn harmonien(paare: [(i32, f32); 4]) -> Value {
    Value::Array(
        paare
            .iter()
            .map(|(s, p)| json!({ "stufen": s, "pegelDb": p }))
            .collect(),
    )
}

/// Der Katalog der Route `/stimme-katalog`: Vorgaben und Presets in der Reihenfolge der Oberfläche.
pub fn katalog() -> Value {
    let p = |kennung: &str, name: &str, satz: &str, werte: Value| json!({ "kennung": kennung, "name": name, "satz": satz, "werte": werte });
    json!({
        "vorgaben": Stimmwahl::default(),
        "presets": [
            p("fein", "Fein gestimmt", "Zieht sanft auf den Ton, bleibt menschlich",
                json!({ "tonfang": 0.45, "zischbremse": 0.25 })),
            p("eisern", "Eiserner Ton", "Jeder Ton springt sofort auf die Leiter",
                json!({ "tonfang": 1.0, "vibrato": 0.0, "hoehen": 0.2, "waerme": 0.2, "zischbremse": 0.4 })),
            p("breit", "Breite Dopplung", "Drei Mal gesungen, weit im Raum",
                json!({ "tonfang": 0.6, "dopplung": 0.75, "hoehen": 0.15, "zischbremse": 0.35 })),
            p("sirenen", "Sirenenchor", "Fünfstimmig: Terz, Quinte, Quarte darunter, Oktave tief",
                json!({ "tonfang": 0.8, "dopplung": 0.35, "breite": 1.0, "zischbremse": 0.5, "waerme": 0.1,
                    "harmonien": harmonien([(2, -4.0), (4, -6.0), (-3, -5.0), (-7, -7.0)]) })),
            p("kobold", "Kobold", "Kleine Kehle, hoch und frech",
                json!({ "tonfang": 0.7, "tonhoehe": 7.0, "kehle": 4.5, "zischbremse": 0.4 })),
            p("titan", "Titan", "Große Kehle, tief und ruhig",
                json!({ "tonfang": 0.7, "tonhoehe": -7.0, "kehle": -3.5, "hoehen": 0.1 })),
            p("ungeheuer", "Ungeheuer", "Oktave tiefer, rau, mit Schatten",
                json!({ "tonfang": 0.9, "tonhoehe": -12.0, "kehle": -5.5, "rauheit": 0.55, "waerme": 0.6, "hoehen": 0.15,
                    "harmonien": harmonien([(-7, -8.0), (0, 0.0), (0, 0.0), (0, 0.0)]) })),
            p("automat", "Automat", "Ein einziger Ton, wie eine Maschine",
                json!({ "art": "roboter", "waerme": 0.35, "hoehen": 0.2, "dopplung": 0.4 })),
            p("orgelwort", "Akkordstimme", "Ein Akkord je Takt spricht den Text",
                json!({ "art": "vocoder", "traeger": "akkordfolge", "hoehen": 0.15, "waerme": 0.15 })),
            p("fluestern", "Flüstern", "Nur Atem, der Text bleibt",
                json!({ "art": "fluestern", "hoehen": 0.15, "zischbremse": 0.3 })),
            p("hacker", "Taktschnipsel", "Die Silbe stottert am Ende jedes Taktes",
                json!({ "tonfang": 0.9, "schnipsel": schritte(".... .... ..xx xxxx"), "schnipselRaster": 16, "schnipselTor": 0.75 })),
            p("anlauf", "Anlauf", "Zweiunddreißigstel steigen in den Drop",
                json!({ "tonfang": 0.9, "schnipsel": schritte(".... .... xxxx xxxx"), "schnipselRaster": 32,
                    "schnipselTor": 0.8, "schnipselTreppe": 3.5, "hoehen": 0.15 })),
            p("vorbeiflug", "Vorbeiflug", "Die Stimme rast am Ohr vorbei",
                json!({ "tonfang": 0.5, "doppler": 0.7, "dopplerTakte": 2.0 })),
            p("sog", "Sog", "Jeder Einsatz wird aus dem Hall herangezogen",
                json!({ "tonfang": 0.5, "sog": 0.7, "sogTakte": 1.0, "zischbremse": 0.3 })),
            p("fernruf", "Fernruf", "Aus der Leitung, schmal und nah",
                json!({ "tonfang": 0.4, "farbe": "telefon" })),
            p("funkspruch", "Funkspruch", "Gepresst und verrauscht",
                json!({ "tonfang": 0.4, "tonhoehe": -2.0, "farbe": "funk" })),
        ],
    })
}
