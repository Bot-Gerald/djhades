use crate::{Dienst, http::url_kodieren};
use serde_json::{Value, json};

pub(crate) fn ziel_schema() -> Value {
    json!({"oneOf":[
        {"type":"object","required":["art","deck"],"additionalProperties":false,
         "properties":{"art":{"const":"deck"},"deck":{"type":"string","enum":crate::live::DECKS}}},
        {"type":"object","required":["art","stimme"],"additionalProperties":false,
         "properties":{"art":{"const":"stimme"},"seqDeck":{"type":["string","null"],"enum":[null,"a","b","c","d","e","f","g","h","i","j","k","l","m","n","o","p"]},"stimme":{"type":"integer","minimum":0,"description":"Index ab null; aktive Stimmenzahl und Enginegrenze aus dem Zustand verwenden."}}}
    ]})
}

pub(crate) fn schema() -> Value {
    let mut schema = json!({"type":"object","additionalProperties":false,"required":["ziel","tat"],"properties":{
        "ziel":ziel_schema(),"tat":{"enum":["lesen","effektAnlegen","effektSetzen","effektVerschieben"]},
        "erwartet":{"type":"integer","minimum":0},"streamGeneration":{"type":"integer","minimum":1},
        "effektId":{"type":"string"},"platz":{"type":"integer","minimum":1,"maximum":8},
        "effekt":{"type":"object","description":"Vollständige kanonische Instanz mit stabiler id, kind, enabled, bypassed, mix, beats, length, damping, parameters. Echo.length ist Rückkopplung, keine Sekunden. mix und Echo.length höchstens 0,5; Hall.length höchstens 0,5; Kompressor-Ausgleich höchstens 0 dB; beim Verzerrer mix höchstens 0,8 und Körper (bodyDb) höchstens 0 dB; bei der Bewegung mix bis 1. Verzerrer und Bewegung gehen auch auf eine Sequenzerstimme. Bewegung (movement): parameters mode chorus, ensemble, phaser, flanger oder tremolo (Schweben); stages beim Chorus 1 (I), 2 (II) oder 3 (I+II), beim Phaser 4, 6, 8, 10 oder 12, sonst 2; rateHz 0,02 bis 10; rateBeats Dauer eines Umlaufs in Schlägen 0,25 bis 64, 0 = frei in Hz; depth und width 0 bis 1 (Tremolo width 0, Autopan 1); color -1 bis 1: Chorus und Ensemble dunkel bis hell, Phaser und Flanger Rückkopplung (für dich höchstens ±0,8), Schweben gezupft bis gestuft. Alles ausser mode und stages gleitet live. Breites Pad: chorus, 2, 0,863, 0, 1, 1, 0,1, mix 0,45. Streicher: ensemble, 2, 0,65, 0, 0,55, 1, -0,2, mix 0,85."}
    }});
    if let Some(Value::String(text)) = schema.pointer_mut("/properties/effekt/description") {
        text.push(' ');
        text.push_str(&crate::spureffekte::erklaerung());
    }
    schema
}

pub(crate) fn ergaenze_schutz(name: &str, eintrag: &mut Value) {
    if name != "ueberschreiben" {
        return;
    }
    if let Some(aktionen) = eintrag
        .pointer_mut("/inputSchema/properties/aktion/enum")
        .and_then(Value::as_array_mut)
    {
        aktionen.push(json!("kanalEffektEntfernen"));
    }
    if let Some(p) = eintrag
        .pointer_mut("/inputSchema/properties")
        .and_then(Value::as_object_mut)
    {
        p.insert("effektZiel".into(), ziel_schema());
        p.insert(
            "erwarteteFolge".into(),
            json!({"type":"integer","minimum":0}),
        );
        p.insert(
            "streamGeneration".into(),
            json!({"type":"integer","minimum":1}),
        );
    }
}

/// Echo und Hall bleiben bei [`crate::effekt::MISCHUNG_MAX`] (0,5).
pub(crate) const VERZERRER_MISCHUNG_MAX: f64 = 0.8;

/// Die Bewegung darf der Agent ganz nass stellen: Sie mischt mit gleicher Leistung und ist im Mittel
/// pegelneutral; Schweben ist erst bei 1 ganz da. Begrenzt ist die Rückkopplung von Phaser und Flanger — an einem
/// stehenden Ton trägt sie bis rund 10 dB auf.
pub(crate) const BEWEGUNG_MISCHUNG_MAX: f64 = 1.0;
pub(crate) const BEWEGUNG_FARBE_MAX: f64 = 0.8;

/// Die Grenzen des Agenten für eine kanonische Effektinstanz: Mischung und Echo-Rückkopplung bzw. Hallraum höchstens 0,5, Drive höchstens 12
/// dB, Kompressorausgleich höchstens 0 dB, beim Verzerrer die Mischung höchstens [`VERZERRER_MISCHUNG_MAX`] und der Körper höchstens 0 dB
/// (seine Zerrung ist pegelausgeglichen), bei der Bewegung die Rückkopplung höchstens [`BEWEGUNG_FARBE_MAX`]; eine unbekannte Art hält keine.
pub(crate) fn effekt_in_grenzen(e: &Value) -> bool {
    if let Some(gut) = crate::spureffekte::in_grenzen(e) {
        return gut;
    }
    let mischung_max = match e["kind"].as_str() {
        Some("distortionChain") => VERZERRER_MISCHUNG_MAX,
        // Filter und Takttor nehmen nur weg: Ganz nass ist ihr gewöhnlicher Betrieb.
        Some("movement" | "filter" | "gate") => BEWEGUNG_MISCHUNG_MAX,
        _ => crate::effekt::MISCHUNG_MAX,
    };
    e["mix"]
        .as_f64()
        .is_some_and(|v| (0.0..=mischung_max).contains(&v))
        && match e["kind"].as_str() {
            Some("echo" | "hall") => e["length"]
                .as_f64()
                .is_some_and(|v| (0.0..=0.5).contains(&v)),
            Some("filter" | "gate") => true,
            Some("saturation") => e["parameters"]["driveDb"]
                .as_f64()
                .is_some_and(|v| (0.0..=12.0).contains(&v)),
            Some("compressor") => e["parameters"]["makeupDb"]
                .as_f64()
                .is_some_and(|v| (-24.0..=0.0).contains(&v)),
            Some("distortionChain") => e["parameters"]["bodyDb"]
                .as_f64()
                .is_some_and(|v| (-60.0..=0.0).contains(&v)),
            Some("movement") => {
                let grenze = match e["parameters"]["mode"].as_str() {
                    Some("phaser" | "flanger") => BEWEGUNG_FARBE_MAX,
                    _ => 1.0,
                };
                e["parameters"]["color"]
                    .as_f64()
                    .is_some_and(|v| (-grenze..=grenze).contains(&v))
            }
            _ => false,
        }
}

impl Dienst {
    pub(crate) fn kanal_effektfolge(&self, folge: &Value, entfernen: bool) -> Value {
        let tat = folge["tat"].as_str().unwrap_or("");
        if !matches!(
            tat,
            "lesen" | "effektAnlegen" | "effektSetzen" | "effektVerschieben"
        ) && !(entfernen && tat == "effektEntfernen")
        {
            return self.live_fehler(
                "Entfernen läuft ausschließlich über ueberschreiben; unbekannte Effektabsicht.",
                "ungueltig",
            );
        }
        if !folge["ziel"].is_object() {
            return self.live_fehler(
                "Ein ausdrückliches Deck- oder Stimmenziel fehlt.",
                "ungueltig",
            );
        }
        if matches!(tat, "effektAnlegen" | "effektSetzen") && !effekt_in_grenzen(&folge["effekt"]) {
            return self.live_fehler("Effektfolge: Mischung und Echo-Rückkopplung/Hallraum höchstens 0,5 (Verzerrer: Mischung höchstens 0,8, Körper höchstens 0 dB; Bewegung: Mischung bis 1, Rückkopplung von Phaser und Flanger höchstens ±0,8); Drive höchstens 12 dB und Kompressorausgleich höchstens 0 dB; Clubfilter und weitere Arten: Grenzen in der Beschreibung von effekt.","agent_grenze");
        }
        let lesepfad = format!(
            "/kanal-effekte?ziel={}",
            url_kodieren(&folge["ziel"].to_string())
        );
        let vorher = if entfernen {
            let a = match self.motor.hole(&lesepfad) {
                Ok(a) if a.status == 200 => a,
                Ok(a) => {
                    return self.live_fehler(
                        &format!("Effektstand nicht lesbar: {}", a.rumpf),
                        "konflikt",
                    );
                }
                Err(e) => return self.motor_fehler("", &e),
            };
            let stand = a.wert();
            if stand["revision"] != folge["erwartet"]
                || stand["streamGeneration"] != folge["streamGeneration"]
            {
                return self.live_fehler(
                    "Effektfolge oder Audiostream wurde geändert; neu lesen.",
                    "konflikt",
                );
            }
            let Some(effekt) = stand["effekte"]
                .as_array()
                .and_then(|e| e.iter().find(|e| e["id"] == folge["effektId"]))
            else {
                return self.live_fehler("Effekt gehört nicht zu diesem Kanal.", "konflikt");
            };
            effekt.clone()
        } else {
            Value::Null
        };
        let antwort = if tat == "lesen" {
            self.motor.hole(&lesepfad)
        } else {
            self.motor.setze("/kanal-effekte", &folge.to_string())
        };
        match antwort {
            Err(e)=>self.motor_fehler("",&e),
            Ok(a) if a.status==200=>self.werkzeug_ok("",None,"ok",json!({"effektfolge":a.wert(),"vorher":vorher,
                "hinweis":"Annahme und angewendete Revision sind getrennt. Deckfolge im Pult sichern; Live-Stimmenfolge ausdrücklich in das gewünschte Sequenzerprojekt übernehmen."})),
            Ok(a)=>self.live_fehler(&format!("Effektfolge abgelehnt: {}",a.rumpf),"konflikt"),
        }
    }

    pub(crate) fn kanal_effekt_entfernen(&self, args: &Value) -> Value {
        self.kanal_effektfolge(&json!({"ziel":args["effektZiel"],"erwartet":args["erwarteteFolge"],
            "streamGeneration":args["streamGeneration"],"tat":"effektEntfernen","effektId":args["effektId"]}),true)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testhilfe::{Puppenmotor, alle_rechte, dienst_mit, rufe};
    use std::sync::Arc;

    /// Ein Verzerrer mit dem Rezept „Knurrend“, Mischung und Körper nach Wunsch.
    fn verzerrer(mix: f64, body_db: f64) -> Value {
        json!({"id":"fx:verzerrer","kind":"distortionChain","enabled":true,"bypassed":false,
            "mix":mix,"beats":1.0,"length":0.5,"damping":0.5,
            "parameters":{"splitHz":150.0,"bodyDb":body_db,"biteHz":500.0,"distortionDb":33.0,
                "hardness":0.6,"asymmetry":0.15,"toneHz":4500.0,"tightness":0.5}})
    }

    fn send(kind: &str, mix: f64) -> Value {
        json!({"id":"fx:send","kind":kind,"enabled":true,"bypassed":false,
            "mix":mix,"beats":0.75,"length":0.35,"damping":0.4,"parameters":{}})
    }

    fn bewegung(mode: &str, mix: f64, color: f64) -> Value {
        json!({"id":"fx:bewegung","kind":"movement","enabled":true,"bypassed":false,
            "mix":mix,"beats":1.0,"length":0.5,"damping":0.5,
            "parameters":{"mode":mode,"stages":4,"rateHz":0.5,"rateBeats":0.0,"depth":1.0,"width":1.0,"color":color}})
    }

    /// Die Bewegung für den Agenten: ganz nass erlaubt, die Rückkopplung von Phaser und Flanger höchstens ±0,8; das
    /// Werkzeug sagt Arten und Bereiche selbst. Kontrollen: 0,81 Rückkopplung ist abgelehnt, derselbe Wert als
    /// Klangfarbe des Chorus nicht; ohne `color` hält sie keine Grenze.
    #[test]
    fn die_bewegung_darf_ganz_nass_ihre_rueckkopplung_nicht_ganz_auf() {
        for mode in ["chorus", "ensemble", "phaser", "flanger", "tremolo"] {
            assert!(effekt_in_grenzen(&bewegung(mode, 1.0, 0.8)), "{mode}");
            assert!(effekt_in_grenzen(&bewegung(mode, 1.0, -0.8)), "{mode}");
            assert!(!effekt_in_grenzen(&bewegung(mode, 1.01, 0.0)), "{mode}");
            assert_eq!(
                effekt_in_grenzen(&bewegung(mode, 0.5, 0.81)),
                !matches!(mode, "phaser" | "flanger"),
                "{mode}"
            );
        }
        let mut ohne = bewegung("chorus", 0.5, 0.0);
        ohne["parameters"].as_object_mut().unwrap().remove("color");
        assert!(!effekt_in_grenzen(&ohne));
        let schema = schema().to_string();
        for wort in ["movement", "rateBeats", "ensemble", "Bewegung"] {
            assert!(schema.contains(wort), "{wort} fehlt im Schema");
        }
    }

    /// Die Mischungsgrenze des Agenten je Art: Der Verzerrer darf bis 0,8 mischen (die Rezepte brauchen 0,6 bis
    /// 0,8, die Kette ist pegelgeeicht), Echo und Hall bleiben bei 0,5 — an der Prüfung und am Werkzeug
    /// `effekt_setzen.folge` auf einer Sequenzerstimme: Was die Grenze hält, geht zur Engine, was sie reisst, nicht.
    /// Kontrollen: 0,81 beim Verzerrer, 0,6 bei Echo und Hall und ein Körper über 0 dB bei erlaubter Mischung sind
    /// abgelehnt, und keiner dieser Rufe erreicht die Engine.
    #[test]
    fn verzerrer_mischt_bis_0_8_echo_und_hall_bleiben_bei_0_5() {
        assert!(effekt_in_grenzen(&verzerrer(0.8, 0.0)));
        assert!(effekt_in_grenzen(&verzerrer(0.6, 0.0)), "Rezept Knurrend");
        assert!(!effekt_in_grenzen(&verzerrer(0.81, 0.0)));
        assert!(!effekt_in_grenzen(&verzerrer(0.6, 0.5)), "Körper über 0 dB");
        for kind in ["echo", "hall"] {
            assert!(effekt_in_grenzen(&send(kind, 0.5)), "{kind}");
            assert!(
                !effekt_in_grenzen(&send(kind, 0.6)),
                "{kind}: bleibt bei 0,5"
            );
            assert!(!effekt_in_grenzen(&send(kind, 0.8)), "{kind}");
        }
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet(
            "/kanal-effekte",
            200,
            r#"{"revision":1,"angewendet":false,"effekte":[]}"#,
        );
        let dienst = dienst_mit(Arc::clone(&motor), alle_rechte());
        let folge = |effekt: Value| {
            json!({"folge":{"ziel":{"art":"stimme","seqDeck":null,"stimme":3},"tat":"effektAnlegen",
                "erwartet":0,"streamGeneration":1,"effekt":effekt}})
        };
        let (_, fehler) = rufe(&dienst, "effekt_setzen", folge(verzerrer(0.8, 0.0)));
        assert!(!fehler, "Verzerrer mit 0,8 auf einer Sequenzerstimme");
        assert_eq!(motor.rufzahl("PUT"), 1, "er ging zur Engine");
        for (effekt, wort) in [
            (verzerrer(0.81, 0.0), "Verzerrer 0,81"),
            (send("echo", 0.6), "Echo 0,6"),
            (send("hall", 0.6), "Hall 0,6"),
        ] {
            let (antwort, fehler) = rufe(&dienst, "effekt_setzen", folge(effekt));
            assert!(fehler, "{wort}: abgelehnt");
            assert_eq!(antwort["status"], "agent_grenze", "{wort}: {antwort}");
        }
        assert_eq!(motor.rufzahl("PUT"), 1, "keine Absage erreichte die Engine");
    }
}
