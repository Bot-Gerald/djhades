//! Gemeinsame Auswahl im Sequenzer-Studio. Die Annahme nennt eine genaue
//! Wahlnummer. Erst eine passende Meldung einer Oberfläche belegt, dass deren
//! Ansichten dieser Wahl folgen.

use std::time::Duration;

use serde_json::{Value, json};

use crate::{Dienst, live::Antwort, ws::deck_index};

pub fn schema() -> Value {
    json!({
        "type": "object", "additionalProperties": false,
        "required": ["stimme"],
        "properties": {
            "stimme": {"type": ["integer", "string"], "description":
                "Die Spur, Name oder Nummer wie in sequenzer_lesen; am alten Raster die Nummer oder kick, snare, hihat, bass."},
            "seqDeck": {"type": "string", "description":
                "Ohne Angabe das Stück im Studio, sonst global. a bis p: dieses Deck. Fenster dort ziehen mit; andere Adressen behalten ihre Wahl."},
            "projekt": {"type": "string", "description": "Welches Stück, wenn mehrere zu sehen sind."}
        }
    })
}

fn plan(args: &Value, status: &Value) -> Result<(Value, u64, usize), String> {
    let fields = args.as_object().ok_or("Spurwahl erwartet ein Objekt")?;
    if fields
        .keys()
        .any(|k| !["stimme", "seqDeck"].contains(&k.as_str()))
    {
        return Err("Spurwahl kennt nur stimme und seqDeck".into());
    }
    let deck = match args.get("seqDeck") {
        None => None,
        Some(Value::String(s)) if s == "global" => None,
        Some(Value::String(s)) if deck_index(s).is_some() => Some(s.as_str()),
        _ => return Err("seqDeck ist global oder a bis p".into()),
    };
    let address = deck.and_then(deck_index).map_or(255, |i| i as u64);
    let sequencer = if let Some(deck) = deck {
        status["decks"]
            .as_array()
            .and_then(|ds| ds.iter().find(|d| d["deck"] == deck))
            .and_then(|d| d.get("sequenzer"))
    } else {
        status.get("sequenzer")
    }
    .ok_or("An dieser Adresse ist kein Sequenzer gemeldet")?;
    let count = sequencer["stimmen"]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| *n > 0)
        .ok_or("Die gemeldete Stimmenzahl fehlt")?;
    // Die Zahl kommt vom Status, nicht von einer festen Grenze: Auch eine erweiterte
    // Engine wird mit derselben Zählung bedient.
    let voice = match args["stimme"].as_str() {
        Some("kick") => 0,
        Some("snare") => 1,
        Some("hihat") => 2,
        Some("bass") => 3,
        Some(number) => crate::zaehlung::stimme(count).index_aus_text(number, "stimme")?,
        None => crate::zaehlung::stimme(count).index_aus(&args["stimme"], "stimme")?,
    };
    if voice >= count {
        return Err("Diese Stimme ist an der Adresse nicht vorhanden".into());
    }
    Ok((json!({"stimme": voice, "seqDeck": deck}), address, voice))
}

fn follows(display: &Value, address: u64, voice: u64, revision: u64) -> bool {
    display["adresse"].as_u64() == Some(address)
        && display["stimme"].as_u64() == Some(voice)
        && display["nr"].as_u64() == Some(revision)
        && display["wartet"] == false
}

impl Dienst {
    pub(crate) fn sequenzer_stimme_waehlen(&self, args: &Value) -> Value {
        let (args, spuren) = match self.klang_im_stueck(args) {
            Ok(beides) => beides,
            Err(absage) => return absage,
        };
        let args = &args;
        let before = match self.leitung_bild() {
            Ok(b) => b,
            Err(e) => return e,
        };
        let (fields, address, voice) = match plan(args, &before.status) {
            Ok(p) => p,
            Err(s) => return self.live_fehler(&s, "ungueltig"),
        };
        let answer = match self.sende_erwartet(
            "seqStimmeWaehlen",
            fields,
            &["seqStimmeGewaehlt", "error"],
            Duration::from_secs(1),
        ) {
            Ok(Antwort::Ok(e)) => e,
            Ok(Antwort::Absage { satz, .. }) => return self.live_fehler(&satz, "abgelehnt"),
            Err(e) => return self.leitung_fehler(&e),
        };
        let choice = &answer["wahl"];
        let Some(revision) = choice["nr"].as_u64().filter(|n| *n > 0) else {
            return self.live_fehler("Wahlnummer der Engine fehlt", "protokollfehler");
        };
        let voice = voice as u64;
        if choice["adresse"].as_u64() != Some(address) || choice["stimme"].as_u64() != Some(voice) {
            return self.live_fehler(
                "Engine bestätigt eine andere Spurauswahl",
                "protokollfehler",
            );
        }
        let after = self
            .leitung
            .warte(
                &|b| {
                    b.status["seqStimmwahl"]["anzeigen"]
                        .as_array()
                        .is_some_and(|ds| ds.iter().any(|d| follows(d, address, voice, revision)))
                },
                Duration::from_millis(1500),
            )
            .ok()
            .or_else(|| self.leitung.bild().ok());
        let displays: Vec<Value> = after.as_ref()
            .and_then(|b| b.status["seqStimmwahl"]["anzeigen"].as_array())
            .into_iter().flatten().map(|d| json!({
                "sitzung": d["sitzung"], "adresse": d["adresse"],
                "spur": d["stimme"].as_u64().map(|n| crate::zaehlung::stimme(0).nummer(n as usize)),
                "wahlNr": d["nr"], "wartet": d["wartet"],
                "folgt": follows(d, address, voice, revision)
            })).collect();
        let shown = displays.iter().any(|d| d["folgt"] == true);
        self.werkzeug_ok("", None, if shown { "angezeigt" } else { "angenommen" }, json!({
            "angenommen": true, "angezeigt": shown, "spur": crate::zaehlung::stimme(0).nummer(voice as usize),
            "name": spuren.first().map(|spur| &spur["name"]),
            "wahlNr": revision, "adresse": address, "anzeigen": displays,
            "hinweis": if shown { "Mindestens eine Oberfläche meldet diese Wahl; ausgeblendete Ansichten folgen beim Öffnen." }
                else { "Wahl angenommen, noch keine passende Anzeige gemeldet. Studio an dieser Adresse öffnen; ein offener Entwurf hält den Wechsel zurück." }
        }))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spurnummer_und_deckadresse_werden_einmal_umgerechnet() {
        let status =
            json!({"sequenzer":{"stimmen":32}, "decks":[{"deck":"c","sequenzer":{"stimmen":5}}]});
        let (f, a, v) = plan(&json!({"stimme":32}), &status).unwrap();
        assert_eq!((f["stimme"].as_u64(), a, v), (Some(31), 255, 31));
        let (f, a, v) = plan(&json!({"stimme":5,"seqDeck":"c"}), &status).unwrap();
        assert_eq!((a, v), (2, 4));
        assert_eq!(f["seqDeck"], "c");
        assert_eq!(plan(&json!({"stimme":"bass"}), &status).unwrap().2, 3);
    }

    #[test]
    fn ungueltige_auswahl_sendet_nichts() {
        let status = json!({"sequenzer":{"stimmen":4}});
        for args in [
            json!({"stimme":0}),
            json!({"stimme":5}),
            json!({"stimme":1.5}),
            json!({"stimme":"lead"}),
            json!({"stimme":1,"seqDeck":"q"}),
            json!({"stimme":1,"seqDeck":"a"}),
            json!({"stimme":1,"spur":2}),
            json!({}),
        ] {
            assert!(plan(&args, &status).is_err(), "{args}");
        }
    }

    #[test]
    fn nur_die_korrelierte_anzeige_bestaetigt_die_wahl() {
        let mut d = json!({"adresse":255,"stimme":4,"nr":8,"wartet":false});
        assert!(follows(&d, 255, 4, 8));
        assert!(!follows(&d, 2, 4, 8));
        assert!(!follows(&d, 255, 3, 8));
        assert!(!follows(&d, 255, 4, 7));
        d["wartet"] = json!(true);
        assert!(!follows(&d, 255, 4, 8));
    }
}
