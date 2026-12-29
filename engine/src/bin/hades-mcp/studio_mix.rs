//! Der Studio-Mixer des Sequenzers, live, als Teil von `sequenzer_klang`: das Feld `mix` (Rückwege, Pumpen, Weichen,
//! Clubfilter, Summenkette) und `stimmen.<Stimme>.mix` (der Zug einer Spur).
//!
//! Zwei Befehle der Engine (`server/ws.rs`): `seqMixRegler {regler, wert, stimme?, start?}` und `seqSummeAktiv {an}`.
//! Kennung und Bereich prüft die Engine an ihren Tafeln (`audio/sequenzer/mix.rs`); hier stehen nur die Grenzen des
//! Agenten und die Namen der Spurwerte. Ins Projekt schreibt keiner von beiden.
//!
//! Lauter macht der Agent nichts: Jeder Regler, der den Pegel hebt, endet für ihn bei 0 dB.

use serde_json::{Map, Value, json};

use crate::live::{Setzung, bool_arg, im_bereich, zahl_arg};
use crate::sequenzer::{stimme_aus_text, stimme_wert};

/// Regler, die über 0 dB lauter machen: Für den Agenten ist dort Schluss.
const HOECHSTENS_NULL_DB: [&str; 8] = [
    "hall.levelDb",
    "delay.levelDb",
    "melinoe.levelDb",
    "glue.makeupDb",
    "sat.trimDb",
    "limit.boostDb",
    "tilt.lowDb",
    "tilt.highDb",
];
/// Der Drive der Summenkette, wie am Ausgang der Masterkette (`driveDb` höchstens 6).
const DRIVE_MAX_DB: f64 = 6.0;
const STELLUNG: &str = "clubfilter.position";

/// Ein Spurwert: Name im Werkzeug, Kennung der Engine, Bereich für den Agenten.
const SPURWERTE: [(&str, &str, f64, f64); 9] = [
    ("pegelDb", "spur.pegelDb", -60.0, 0.0),
    ("pan", "spur.pan", -1.0, 1.0),
    ("breite", "spur.breite", 0.0, 2.0),
    ("weite", "spur.weite", 0.0, 1.0),
    ("raum", "send.raum", 0.0, 1.0),
    ("delay", "send.delay", 0.0, 1.0),
    ("glanz", "send.glanz", 0.0, 1.0),
    ("pumpenDb", "duck.depthDb", 0.0, 30.0),
    ("pumplaenge", "duck.length", 0.25, 4.0),
];
/// Ein Schalter der Spur: Name im Werkzeug, Kennung der Engine.
const SPURSCHALTER: [(&str, &str); 3] = [
    ("offen", "spur.tor"),
    ("fuehrt", "spur.fuehrt"),
    ("vorbei", "spur.vorbei"),
];

pub fn schema_mix() -> Value {
    json!({
        "type": "object", "additionalProperties": false,
        "description": "Studio-Mixer live, ohne Projekt zu schreiben (sichern: sequenzer_projekt felderAendern, Feld mix \
                        des Sequenzerzustands). Pegel höchstens 0 dB.",
        "properties": {
            "regler": {
                "type": "object", "additionalProperties": {"type": "number"},
                "description": "Kennung und Wert: clubfilter.position (-1 zu, 0 aus, 1 dünn), clubfilter.resonanz 0..1, \
                                clubfilter.bissDb 0..24; Raum hall.* (decaySeconds, predelayMs, levelDb), Taktdelay \
                                delay.* (timeBeats, feedback, levelDb), Glanz melinoe.* (shimmer, levelDb), Pumpen duck.* \
                                (attackMs, holdMs, releaseMs, depthDb der Rückwege), weich.*, hp.*, Summe glue.*, sat.*, \
                                tilt.*, limit.*. Bereiche prüft die Engine."
            },
            "start": {
                "type": "string", "enum": ["sofort", "schlag", "takt"],
                "description": "Wann clubfilter.position gilt: takt wartet auf die nächste Eins."
            },
            "duckQuelle": {
                "type": ["string", "null"],
                "description": "Die Stimme, deren Schlag pumpt; null schaltet das Pumpen aus."
            },
            "summe": {"type": "boolean", "description": "Summenkette an oder aus."}
        }
    })
}

pub fn schema_spur() -> Value {
    json!({
        "type": "object", "additionalProperties": false,
        "description": "Zug der Spur im Studio-Mixer, live: pegelDb -60..0 (der Fader, neben dem Klangpegel), pan -1..1, \
                        breite 0..2, weite 0..1 (öffnet Monoklänge, Mono bleibt gleich), Sends raum, delay, glanz 0..1, pumpenDb 0..30, pumplaenge 0.25..4, offen (false ist \
                        stumm), fuehrt (die Rückwege weichen ihr), vorbei (läuft am Clubfilter vorbei).",
        "properties": {
            "pegelDb": {"type": "number"}, "pan": {"type": "number"}, "breite": {"type": "number"},
            "weite": {"type": "number"},
            "raum": {"type": "number"}, "delay": {"type": "number"}, "glanz": {"type": "number"},
            "pumpenDb": {"type": "number"}, "pumplaenge": {"type": "number"},
            "offen": {"type": "boolean"}, "fuehrt": {"type": "boolean"}, "vorbei": {"type": "boolean"}
        }
    })
}

/// Die Befehle und das, was sie stellen (für die Antwort: der Statusbericht führt den Mix nicht).
#[derive(Debug, Clone, PartialEq, Default)]
pub struct MixPlan {
    pub befehle: Vec<Setzung>,
    pub gestellt: Map<String, Value>,
}

fn regler(kennung: &str, wert: f64, stimme: Option<usize>) -> Setzung {
    let mut felder = json!({"regler": kennung, "wert": wert});
    if let Some(s) = stimme {
        felder["stimme"] = stimme_wert(s);
    }
    Setzung {
        typ: "seqMixRegler",
        felder,
    }
}

fn nur(o: &Map<String, Value>, erlaubt: &[&str], wo: &str) -> Result<(), String> {
    if let Some(fremd) = o.keys().find(|k| !erlaubt.contains(&k.as_str())) {
        return Err(format!(
            "{wo}: {fremd:?} gibt es nicht. Erlaubt sind {}.",
            erlaubt.join(", ")
        ));
    }
    if o.is_empty() {
        return Err(format!(
            "{wo}: nichts zu tun. Nenne {}.",
            erlaubt.join(", ")
        ));
    }
    Ok(())
}

fn pegelgrenze(kennung: &str, wert: f64) -> Result<(), String> {
    let grenze = if HOECHSTENS_NULL_DB.contains(&kennung) {
        0.0
    } else if kennung == "sat.driveDb" {
        DRIVE_MAX_DB
    } else {
        return Ok(());
    };
    if wert > grenze {
        return Err(format!(
            "{kennung} = {wert} dB ist über der Grenze, die für dich gilt (höchstens {grenze} dB). Gesendet wurde nichts."
        ));
    }
    Ok(())
}

/// Liest `mix` und jedes `stimmen.<Stimme>.mix`. Alles wird geprüft, bevor etwas hinausgeht.
pub fn plane(args: &Value, anzahl: usize) -> Result<MixPlan, String> {
    let mut plan = MixPlan::default();
    if let Some(alle) = args.get("stimmen").and_then(Value::as_object) {
        for (schluessel, spec) in alle {
            let Some(zug) = spec.get("mix").filter(|m| !m.is_null()) else {
                continue;
            };
            let stimme = stimme_aus_text(schluessel, anzahl)?;
            let name = schluessel.trim().to_string();
            let o = zug
                .as_object()
                .ok_or_else(|| format!("Stimme {name}: mix ist ein Objekt."))?;
            let erlaubt: Vec<&str> = SPURWERTE
                .iter()
                .map(|w| w.0)
                .chain(SPURSCHALTER.iter().map(|s| s.0))
                .collect();
            nur(o, &erlaubt, &format!("Stimme {name}, mix"))?;
            for (feld, kennung, min, max) in SPURWERTE {
                if let Some(wert) = zahl_arg(zug, feld)? {
                    let wert = im_bereich(feld, wert, min, max, "")
                        .map_err(|e| format!("Stimme {name}: {e}"))?;
                    plan.befehle.push(regler(kennung, wert, Some(stimme)));
                }
            }
            for (feld, kennung) in SPURSCHALTER {
                if let Some(an) = bool_arg(zug, feld)? {
                    plan.befehle
                        .push(regler(kennung, f64::from(u8::from(an)), Some(stimme)));
                }
            }
            plan.gestellt.insert(name, zug.clone());
        }
    }
    let Some(mix) = args.get("mix").filter(|m| !m.is_null()) else {
        return Ok(plan);
    };
    let o = mix.as_object().ok_or("mix ist ein Objekt.")?;
    nur(o, &["regler", "start", "duckQuelle", "summe"], "mix")?;
    let start = match o.get("start").filter(|s| !s.is_null()) {
        None => None,
        Some(Value::String(s)) if ["sofort", "schlag", "takt"].contains(&s.as_str()) => Some(s),
        Some(_) => return Err("mix.start ist sofort, schlag oder takt.".into()),
    };
    let werte = match o.get("regler").filter(|r| !r.is_null()) {
        None => None,
        Some(r) => Some(
            r.as_object()
                .ok_or("mix.regler ist ein Objekt aus Kennung und Zahl.")?,
        ),
    };
    if start.is_some() && !werte.is_some_and(|w| w.contains_key(STELLUNG)) {
        return Err(format!(
            "mix.start gilt nur für {STELLUNG}; nenne sie in mix.regler."
        ));
    }
    for (kennung, roh) in werte.into_iter().flatten() {
        if kennung.starts_with("spur.")
            || kennung.starts_with("send.")
            || kennung == "duck.length"
            || kennung == "duck.source"
        {
            return Err(format!(
                "{kennung} gehört zu einer Spur: Nenne es unter stimmen.<Stimme>.mix (die Quelle als mix.duckQuelle)."
            ));
        }
        let wert = roh
            .as_f64()
            .filter(|w| w.is_finite())
            .ok_or_else(|| format!("mix.regler: {kennung} braucht eine Zahl."))?;
        pegelgrenze(kennung, wert)?;
        let mut befehl = regler(kennung, wert, None);
        if let Some(start) = start.filter(|_| kennung == STELLUNG) {
            befehl.felder["start"] = json!(start);
        }
        plan.befehle.push(befehl);
    }
    match o.get("duckQuelle") {
        None => {}
        Some(Value::Null) => plan.befehle.push(regler("duck.source", 0.0, None)),
        Some(Value::String(s)) => {
            let stimme = stimme_aus_text(s, anzahl)?;
            plan.befehle.push(regler("duck.source", 1.0, Some(stimme)));
        }
        Some(_) => return Err("mix.duckQuelle ist eine Stimme oder null.".into()),
    }
    if let Some(an) = bool_arg(mix, "summe")? {
        plan.befehle.push(Setzung {
            typ: "seqSummeAktiv",
            felder: json!({"an": an}),
        });
    }
    if plan.befehle.is_empty() {
        return Err("mix stellt nichts: Nenne regler, duckQuelle oder summe.".into());
    }
    plan.gestellt.insert("mix".into(), mix.clone());
    Ok(plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::beat::testbild::{bild_mit_deck_sequenzer, mit, status_von};
    use crate::testhilfe::rufe;

    #[test]
    fn mix_stellt_clubfilter_spurzug_und_summe_an_der_adresse() {
        let (d, leitung) = mit(bild_mit_deck_sequenzer());
        let (antwort, _) = rufe(
            &d,
            "sequenzer_klang",
            json!({
                "seqDeck": "b",
                "stimmen": {"kick": {"mix": {"pegelDb": -3.0, "vorbei": true}}},
                "mix": {"regler": {"clubfilter.position": -0.6}, "start": "takt", "duckQuelle": "kick", "summe": true}
            }),
        );
        assert_eq!(status_von(&antwort), "ok", "{antwort}");
        assert_eq!(antwort["mix"]["gesichert"], false, "{antwort}");
        let gesendet = leitung.gesendet();
        let arten: Vec<_> = gesendet.iter().map(|(typ, _)| typ.as_str()).collect();
        assert_eq!(
            arten,
            [
                "seqMixRegler",
                "seqMixRegler",
                "seqMixRegler",
                "seqMixRegler",
                "seqSummeAktiv"
            ]
        );
        assert!(gesendet.iter().all(|(_, f)| f["seqDeck"] == "b"));
        let felder: Vec<_> = gesendet.iter().map(|(_, f)| f).collect();
        assert_eq!(felder[0]["regler"], "spur.pegelDb");
        assert_eq!(felder[0]["stimme"], "kick");
        assert_eq!(felder[0]["wert"], -3.0);
        assert_eq!(
            (&felder[1]["regler"], &felder[1]["wert"]),
            (&json!("spur.vorbei"), &json!(1.0))
        );
        assert_eq!(felder[2]["regler"], "clubfilter.position");
        assert_eq!(felder[2]["start"], "takt");
        assert_eq!(
            (&felder[3]["regler"], &felder[3]["stimme"]),
            (&json!("duck.source"), &json!("kick"))
        );
        assert_eq!(felder[4]["an"], true);
    }

    /// Der Agent öffnet einen Monoklang mit demselben Wert wie der Mixer. Kontrolle: über 1 sagt er ab.
    #[test]
    fn die_weite_einer_spur_geht_als_spurwert_hinaus() {
        let (d, leitung) = mit(bild_mit_deck_sequenzer());
        let ruf = |weite: f64| json!({"stimmen": {"hihat": {"mix": {"weite": weite}}}});
        let (antwort, _) = rufe(&d, "sequenzer_klang", ruf(0.4));
        assert_eq!(status_von(&antwort), "ok", "{antwort}");
        let gesendet = leitung.gesendet();
        assert_eq!(gesendet.len(), 1);
        assert_eq!(
            (&gesendet[0].1["regler"], &gesendet[0].1["wert"]),
            (&json!("spur.weite"), &json!(0.4))
        );
        let (antwort, _) = rufe(&d, "sequenzer_klang", ruf(1.2));
        assert_eq!(status_von(&antwort), "ungueltig", "{antwort}");
    }

    #[test]
    fn mix_hebt_nichts_ueber_null_db_und_sendet_bei_absage_nichts() {
        let (d, leitung) = mit(bild_mit_deck_sequenzer());
        for args in [
            json!({"stimmen": {"kick": {"mix": {"pegelDb": 0.5}}}}),
            json!({"mix": {"regler": {"clubfilter.position": 0.2, "hall.levelDb": 1.0}}}),
            json!({"mix": {"regler": {"limit.boostDb": 4.0}}}),
            json!({"mix": {"regler": {"sat.driveDb": 6.5}}}),
            json!({"mix": {"regler": {"spur.pegelDb": 3.0}}}),
            json!({"mix": {"regler": {"clubfilter.resonanz": 0.4}, "start": "takt"}}),
            json!({"mix": {"start": "sofort"}}),
            json!({"mix": {"preset": "hart"}}),
            json!({"mix": {}}),
            json!({}),
        ] {
            let (antwort, _) = rufe(&d, "sequenzer_klang", args.clone());
            assert_eq!(status_von(&antwort), "ungueltig", "{args}: {antwort}");
        }
        assert!(leitung.gesendet().is_empty());
        // Kontrolle: An der Grenze geht es hinaus.
        let (antwort, _) = rufe(
            &d,
            "sequenzer_klang",
            json!({"mix": {"regler": {"hall.levelDb": 0.0}}}),
        );
        assert_eq!(status_von(&antwort), "ok", "{antwort}");
        assert_eq!(leitung.gesendet().len(), 1);
    }
}
