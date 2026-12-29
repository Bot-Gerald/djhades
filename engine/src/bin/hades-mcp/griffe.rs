//! `griff_halten`: einen Live-Effekt für n Schläge halten.
//!
//! Ein Ruf, und der Griff löst sich selbst. Die Dauer steht im Befehl an die Engine (`griffHalten` mit `schlaege`),
//! gelöst wird im Callback auf den Frame genau. Der Adapter wartet nicht und kann nichts hängen lassen; reißt seine
//! Verbindung, löst die Engine, was er hält. Der Drop hat dazu ein Landen und auf Wunsch ein Muster (`griff_drop.rs`).

use serde_json::{Value, json};

use crate::Dienst;

/// Alle Griffe unter ihrem Drahtnamen (`audio::Griff`).
const GRIFFE: [&str; 15] = [
    "stottern4",
    "stottern8",
    "stottern16",
    "stottern32",
    "stottern8t",
    "stottern16t",
    "bandstopp",
    "anlauf",
    "rueckwaerts",
    "takttor",
    "zerlegen",
    "hoehenflug",
    "tauchgang",
    "echowurf",
    "drop",
];
/// Länger hält der Adapter nichts: acht Takte.
const SCHLAEGE_MAX: f64 = 32.0;
/// So lange hält er ohne Angabe, ein Drop länger: Nach zwölf Schlägen ist seine Spannung fast voll, und die nächste Eins ist nah.
const SCHLAEGE: f64 = 4.0;
const SCHLAEGE_DROP: f64 = 12.0;
const FELDER: [&str; 9] = [
    "ort",
    "griff",
    "schlaege",
    "staerke",
    "muster",
    "start",
    "loesen",
    "landen",
    "dannMuster",
];

pub fn schema() -> Value {
    json!({
        "type": "object",
        "additionalProperties": false,
        "properties": {
            "ort": {
                "type": "string",
                "enum": ["studio", "pult"],
                "description": "studio: die Summe des Sequenzers (Vorgabe). pult: die Summe des Pults vor dem Limiter."
            },
            "griff": {
                "type": "string",
                "enum": GRIFFE,
                "description": "stottern4/8/16/32 und triolisch 8t/16t wiederholen das laufende Stück; bandstopp, \
                                anlauf, rueckwaerts; takttor (muster 1 bis 8); zerlegen (grob abgetastet); hoehenflug \
                                (Hochpass steigt, der Hall friert ein) und tauchgang (Tiefpass) kommen auf einer Eins \
                                an, frühestens nach zwei Schlägen; echowurf (der letzte Schlag fliegt weiter); drop \
                                (Spannung über vier Takte, danach ein Schlag Stille und auf der nächsten Eins der \
                                Einschlag; setzt immer sofort ein)."
            },
            "schlaege": {
                "type": "number", "exclusiveMinimum": 0, "maximum": SCHLAEGE_MAX,
                "description": "So lange hält der Griff, dann löst ihn die Engine auf den Frame genau; ein drop landet \
                                dann. Vorgabe 4, beim drop 12."
            },
            "staerke": { "type": "number", "minimum": 0, "maximum": 1, "description": "Vorgabe 1." },
            "muster": { "type": "integer", "minimum": 1, "maximum": 8, "description": "Nur takttor. Vorgabe 1." },
            "start": {
                "type": "string",
                "enum": ["sofort", "schlag", "takt"],
                "description": "Wann er einsetzt: gleich, auf dem nächsten Schlag oder auf der nächsten Eins (Vorgabe)."
            },
            "loesen": {
                "type": "boolean",
                "description": "Statt zu halten: alle Griffe dieses Orts sofort lösen, mit griff nur diesen. Ein drop bricht \
                                damit ab, ohne Stille und ohne Einschlag."
            },
            "landen": {
                "type": "boolean",
                "description": "Statt zu halten: Der gehaltene drop schlägt schon auf der nächsten Eins ein."
            },
            "dannMuster": {
                "type": ["integer", "string"],
                "description": "Nur drop im studio, beim Halten oder mit landen: Dieses Muster setzt mit dem Einschlag ein. \
                                1 bis 8 wie im Studio, ein Name, eine Kennung oder naechstes. Beim Halten läuft das als Job."
            }
        }
    })
}

impl Dienst {
    pub(crate) fn griff_halten(&self, args: &Value) -> Value {
        let Some(objekt) = args.as_object() else {
            return self.live_fehler("griff_halten erwartet ein Objekt.", "ungueltig");
        };
        if let Some(fremd) = objekt.keys().find(|k| !FELDER.contains(&k.as_str())) {
            return self.live_fehler(
                &format!(
                    "griff_halten kennt {fremd:?} nicht. Erlaubt sind {}.",
                    FELDER.join(", ")
                ),
                "ungueltig",
            );
        }
        let ort = match args.get("ort").and_then(Value::as_str).unwrap_or("studio") {
            ort @ ("studio" | "pult") => ort,
            _ => return self.live_fehler("ort ist studio oder pult.", "ungueltig"),
        };
        let (landen, loesen) = (args["landen"] == true, args["loesen"] == true);
        let griff = args["griff"].as_str().filter(|g| GRIFFE.contains(g));
        let genannt = args.get("griff").is_some_and(|g| !g.is_null());
        if griff.is_none() && (genannt || !(landen || loesen)) {
            return self.live_fehler(
                &format!("griff_halten braucht griff: {}.", GRIFFE.join(", ")),
                "ungueltig",
            );
        }
        let dann = args.get("dannMuster").filter(|m| !m.is_null());
        let fremd = griff.is_some_and(|g| g != "drop");
        let ohne_muster = loesen || fremd || ort != "studio";
        if (landen && (loesen || fremd)) || (dann.is_some() && ohne_muster) {
            return self.live_fehler(
                "Landen kann nur der drop, dannMuster gibt es nur zum drop im studio, und loesen steht für sich.",
                "ungueltig",
            );
        }
        if loesen {
            if ort == "studio" && !fremd {
                self.drop_job_beenden();
            }
            let mut felder = json!({ "ort": ort });
            if let Some(griff) = griff {
                felder["griff"] = json!(griff);
            }
            return match self.beat_sende("griffLoesen", felder.clone()) {
                Ok(_) => self.werkzeug_ok("", None, "geloest", felder),
                Err(fehler) => fehler,
            };
        }
        if landen {
            return self.drop_landen(ort, dann);
        }
        let griff = griff.unwrap_or_default();
        let vorgabe = if griff == "drop" {
            SCHLAEGE_DROP
        } else {
            SCHLAEGE
        };
        let schlaege = args.get("schlaege").map_or(Some(vorgabe), Value::as_f64);
        let Some(schlaege) = schlaege.filter(|n| *n > 0.0 && *n <= SCHLAEGE_MAX) else {
            return self.live_fehler("schlaege liegt über 0 und höchstens bei 32.", "ungueltig");
        };
        let staerke = args.get("staerke").map_or(Some(1.0), Value::as_f64);
        let Some(staerke) = staerke.filter(|n| (0.0..=1.0).contains(n)) else {
            return self.live_fehler("staerke liegt zwischen 0 und 1.", "ungueltig");
        };
        let muster = args.get("muster").map_or(Some(1), Value::as_u64);
        let Some(muster) = muster.filter(|n| (1..=8).contains(n)) else {
            return self.live_fehler("muster ist 1 bis 8.", "ungueltig");
        };
        let start = match args.get("start").and_then(Value::as_str).unwrap_or("takt") {
            start @ ("sofort" | "schlag" | "takt") => start,
            _ => return self.live_fehler("start ist sofort, schlag oder takt.", "ungueltig"),
        };
        if griff == "drop" {
            return self.drop_halten(ort, staerke, schlaege, dann);
        }
        let befehl = json!({
            "ort": ort, "griff": griff, "an": true, "staerke": staerke,
            "muster": muster, "start": start, "schlaege": schlaege,
        });
        match self.beat_sende("griffHalten", befehl.clone()) {
            Ok(_) => self.werkzeug_ok("", None, "ok", json!({ "gehalten": befehl })),
            Err(fehler) => fehler,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Die Liste des Werkzeugs ist die der Engine: Beide Quelltexte nennen dieselben Drahtnamen.
    #[test]
    fn griff_halten_kennt_jeden_griff_der_engine() {
        let quelle = include_str!("../../audio/dsp/griffe.rs");
        let namen: Vec<String> = quelle
            .split("pub const ALLE: [Griff; GRIFFE] = [")
            .nth(1)
            .and_then(|r| r.split("];").next())
            .expect("die Liste der Griffe")
            .split("Griff::")
            .skip(1)
            .map(|n| n.trim().trim_end_matches(',').to_lowercase())
            .collect();
        assert_eq!(namen, GRIFFE);
    }
}
