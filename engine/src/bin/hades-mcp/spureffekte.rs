//! Die Spureffekte für den Agenten, gelesen aus den Reglertafeln der Engine: Eine
//! neue Art erscheint hier von selbst.

#[cfg(test)]
use crate::spurtafeln::Spurtafel;
use crate::spurtafeln::{TAFELN, VOKALE, VOKALSCHRITTE, tafel};
use serde_json::{Map, Value, json};

/// Die Namen der Arten, wie das Projekt sie schreibt.
pub(crate) fn arten() -> impl Iterator<Item = &'static str> {
    TAFELN.iter().map(|t| t.art)
}

/// Je Art ihr geschlossenes `parameters`-Objekt. Was später dazukam, darf fehlen.
pub(crate) fn schemas() -> impl Iterator<Item = Value> {
    TAFELN.iter().map(|t| {
        let mut felder = Map::new();
        for w in t.wahlen {
            let feld = if w.folge() {
                json!({"type": "string", "pattern": format!("^[{VOKALE}]{{{VOKALSCHRITTE}}}$"), "description": w.hilfe})
            } else {
                json!({"type": "string", "enum": w.werte, "description": w.hilfe})
            };
            felder.insert(w.name.into(), feld);
        }
        for r in t.regler {
            felder.insert(
                r.name.into(),
                json!({"type": "number", "minimum": r.min, "maximum": r.max, "description": r.hilfe}),
            );
        }
        let pflicht: Vec<String> = felder
            .keys()
            .filter(|k| !t.regler(k).is_some_and(|r| r.spaeter))
            .cloned()
            .collect();
        json!({"type": "object", "additionalProperties": false, "description": format!("{} ({})", t.wort, t.art),
            "properties": felder, "required": pflicht})
    })
}

/// Trägt jede Art in die Felder von `schnitt_bearbeiten` ein: den Namen, ihr `parameters`-Objekt und ihre Fahrtziele.
pub(crate) fn ergaenze_schnitt(felder: &mut Value) {
    let liste = |v: &mut Value, pfad: &str, neu: Vec<Value>| {
        if let Some(Value::Array(a)) = v.pointer_mut(pfad) {
            for wert in neu {
                if !a.contains(&wert) {
                    a.push(wert);
                }
            }
        }
    };
    liste(felder, "/art/enum", arten().map(Value::from).collect());
    liste(felder, "/parameters/oneOf", schemas().collect());
    let ziele = TAFELN
        .iter()
        .flat_map(|t| t.regler)
        .filter(|r| r.art.faehrt())
        .map(|r| Value::from(r.name))
        .collect();
    liste(felder, "/parameter/enum", ziele);
    for (pfad, text) in [
        (
            "/art/description",
            TAFELN
                .iter()
                .map(|t| format!(" {} ({}): {}", t.wort, t.art, t.hilfe))
                .collect::<String>(),
        ),
        (
            "/parameter/description",
            TAFELN
                .iter()
                .map(|t| {
                    let ziele: Vec<_> = t
                        .regler
                        .iter()
                        .filter(|r| r.art.faehrt())
                        .map(|r| r.name)
                        .collect();
                    format!(" {}: {}.", t.wort, ziele.join("/"))
                })
                .collect(),
        ),
    ] {
        if let Some(Value::String(s)) = felder.pointer_mut(pfad) {
            s.push_str(&text);
        }
    }
}

/// Alle Arten in Worten, für Werkzeuge, die eine ganze Instanz nehmen. Bereiche sind die des Agenten.
pub(crate) fn erklaerung() -> String {
    TAFELN
        .iter()
        .map(|t| {
            let wahlen = t.wahlen.iter().map(|w| {
                let muster = if w.folge() { "wie " } else { "" };
                format!("{} {muster}{} ({})", w.name, w.werte.join("|"), w.hilfe)
            });
            let regler = t.regler.iter().map(|r| {
                format!("{} {} bis {}, Vorgabe {} ({})", r.name, r.min, r.agent_max, r.vorgabe, r.hilfe)
            });
            format!(
                "{} ({}, mix bis {}, Vorgabe {}; beats 1, length 0.5, damping 0.5): {} parameters: {}.",
                t.wort,
                t.art,
                t.agent_mix,
                t.mix,
                t.hilfe,
                wahlen.chain(regler).collect::<Vec<_>>().join("; ")
            )
        })
        .collect::<Vec<_>>()
        .join(" ")
}

/// Ob ein Effekt dieser Art die Grenzen des Agenten hält; `None` für die Arten mit eigener Regel.
pub(crate) fn in_grenzen(e: &Value) -> Option<bool> {
    let t = tafel(e["kind"].as_str()?)?;
    Some(
        e["mix"]
            .as_f64()
            .is_some_and(|v| (0.0..=t.agent_mix).contains(&v))
            && t.regler.iter().all(|r| match &e["parameters"][r.name] {
                Value::Null => r.spaeter,
                v => v
                    .as_f64()
                    .is_some_and(|v| (r.min..=r.agent_max).contains(&v)),
            }),
    )
}

/// Der Bereich einer Fahrt; `None`, wenn die Art den Regler nicht fährt.
pub(crate) fn fahrtbereich(art: &str, name: &str) -> Option<(f64, f64)> {
    tafel(art)?
        .regler(name)
        .filter(|r| r.art.faehrt())
        .map(|r| (r.min, r.max))
}

/// Die Vorgaben einer Art, wie die Engine sie anlegt.
#[cfg(test)]
pub(crate) fn vorgaben(t: &Spurtafel) -> Value {
    let mut felder = Map::new();
    for w in t.wahlen {
        felder.insert(w.name.into(), json!(w.werte[0]));
    }
    for r in t.regler {
        felder.insert(r.name.into(), json!(r.vorgabe));
    }
    Value::Object(felder)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Schema, Grenze und Fahrt folgen der Tafel; die Vorgabe jeder Art darf der Agent stellen, einen Hauch über seiner
    /// Grenze nicht.
    #[test]
    fn jede_tafel_ergibt_schema_grenze_und_fahrt() {
        assert_eq!(schemas().count(), TAFELN.len());
        for (t, schema) in TAFELN.iter().zip(schemas()) {
            assert_eq!(
                schema["required"].as_array().unwrap().len(),
                t.regler.iter().filter(|r| !r.spaeter).count() + t.wahlen.len()
            );
            assert!(erklaerung().contains(t.art));
            let gut = json!({"kind": t.art, "mix": t.mix, "parameters": vorgaben(t)});
            assert_eq!(in_grenzen(&gut), Some(true), "{}", t.art);
            let mut nass = gut.clone();
            nass["mix"] = json!(t.agent_mix + 0.01);
            assert_eq!(in_grenzen(&nass), Some(false));
            for r in t.regler {
                let mut zu_viel = gut.clone();
                zu_viel["parameters"][r.name] = json!(r.agent_max + 0.01);
                assert_eq!(in_grenzen(&zu_viel), Some(false), "{}", r.name);
                assert_eq!(fahrtbereich(t.art, r.name).is_some(), r.art.faehrt());
                let mut ohne = gut.clone();
                ohne["parameters"].as_object_mut().unwrap().remove(r.name);
                assert_eq!(in_grenzen(&ohne), Some(r.spaeter), "{}", r.name);
            }
        }
        assert_eq!(in_grenzen(&json!({"kind": "echo"})), None);
        assert_eq!(fahrtbereich("echo", "feedback"), None);
    }
}
