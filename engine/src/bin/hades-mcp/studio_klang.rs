//! Die Klangwerkzeuge am offenen Stück: „bass“ ist in `sequenzer_klang`, `instrument_beschreiben` und `sequenzer_stimme_waehlen`
//! dieselbe Spur wie in `sequenzer_lesen` und `sequenzer_muster`.
//!
//! Welche Spur an welcher Stelle steht, bestimmt das Stück: Beginnt es mit einem Trommelgerät, ist die vierte Stimme eine
//! Trommel, und der Bass liegt weiter hinten. Hier wird das Wort am Stück gesucht und als Nummer weitergereicht; die Antwort
//! nennt die Spur beim Namen.

use serde_json::{Map, Value, json};

use crate::Dienst;
use crate::sequenzer::stimme_name;
use crate::studio_muster::Stueck;
use crate::studio_werkzeug::gemeint;
use crate::studio_ziel::Ziel;

/// Was die Antwort vom Klang einer Spur nennt, wie es in `sequenzer_bild` steht.
const KLANG: [&str; 5] = ["klang", "preset", "pegelDb", "stumm", "send"];

impl Dienst {
    /// Der Ruf eines Klangwerkzeugs mit den Nummern der gemeinten Spuren, und welche es sind. Ohne offenes Stück oder ohne
    /// genannte Spur bleibt er, wie er ist, und die Liste ist leer.
    pub(crate) fn klang_im_stueck(&self, args: &Value) -> Result<(Value, Vec<Value>), Value> {
        let offen = match self.studio_ziel(args)? {
            Ziel::Stueck(offen) => Some(*offen),
            Ziel::Raster(_) => None,
        };
        let mut ruf = args.clone();
        if let Some(felder) = ruf.as_object_mut() {
            felder.remove("projekt");
            if felder.get("seqDeck").is_some_and(|a| a == "raster") {
                felder.remove("seqDeck");
            }
            if let Some(deck) = offen.as_ref().and_then(|o| o.deck.as_ref()) {
                felder.insert("seqDeck".into(), json!(deck));
            }
        }
        let quelle = args["mix"]["duckQuelle"].as_str();
        let nennt = args["stimmen"].is_object() || !args["stimme"].is_null() || quelle.is_some();
        let Some(offen) = offen.filter(|_| nennt) else {
            return Ok((ruf, Vec::new()));
        };
        let (dokument, revision) = self.kanonisch(&offen.projekt)?;
        let nein = |satz: &str, status: &str| {
            let satz = format!("{}. Gesendet wurde nichts.", satz.trim_end_matches('.'));
            self.studio_absage(&offen, Some(&revision), &satz, status)
        };
        let stueck = Stueck::lies(&dokument, offen.deck.as_deref())
            .map_err(|satz| nein(&satz, "nicht_gefunden"))?;
        let vor_ihm = gemeint(&stueck, &offen, &Value::Null).map_or(&Value::Null, |g| g.muster);
        let mut getroffen: Vec<usize> = Vec::new();
        let mut finde = |wort: &str| -> Result<String, Value> {
            let stelle = stueck
                .spur(wort, vor_ihm)
                .map_err(|satz| nein(&satz, "ungueltig"))?;
            if !getroffen.contains(&stelle) {
                getroffen.push(stelle);
            }
            Ok(stueck.spuren[stelle].nr.to_string())
        };
        if let Some(alle) = args["stimmen"].as_object() {
            let mut nach_nummer = Map::new();
            for (wort, klang) in alle {
                if nach_nummer.insert(finde(wort)?, klang.clone()).is_some() {
                    let satz = format!("{wort:?} nennt eine Spur zum zweiten Mal");
                    return Err(nein(&satz, "ungueltig"));
                }
            }
            ruf["stimmen"] = Value::Object(nach_nummer);
        }
        match &args["stimme"] {
            Value::Null => {}
            Value::String(wort) => ruf["stimme"] = json!(finde(wort)?),
            zahl => ruf["stimme"] = json!(finde(&zahl.to_string())?),
        }
        if let Some(wort) = quelle {
            ruf["mix"]["duckQuelle"] = json!(finde(wort)?);
        }
        let spuren = getroffen.iter().map(|i| stueck.nennen(*i)).collect();
        Ok((ruf, spuren))
    }
}

/// Die getroffenen Spuren mit dem Klang, den die Engine danach an ihnen meldet (`bild` aus `sequenzer_bild`).
pub(crate) fn mit_klang(mut spuren: Vec<Value>, bild: &Value) -> Vec<Value> {
    for spur in &mut spuren {
        let stelle = spur["nr"].as_u64().and_then(|n| n.checked_sub(1));
        let Some(stimme) = stelle.and_then(|i| bild.pointer(&format!("/stimmen/{i}"))) else {
            continue;
        };
        for feld in KLANG {
            if let Some(wert) = stimme.get(feld) {
                spur[feld] = wert.clone();
            }
        }
    }
    spuren
}

/// Der feste Name einer der ersten vier Stimmen als Nummer: Am Stück hieße die vierte Spur sonst „bass“, gleich was sie ist.
fn nummer(name: &str) -> String {
    (0..4)
        .find(|i| stimme_name(*i) == name)
        .map_or_else(|| name.to_string(), |i| (i + 1).to_string())
}

/// Felder, deren Schlüssel Stimmen sind.
pub(crate) fn nach_nummer(felder: Map<String, Value>) -> Map<String, Value> {
    let paare = felder.into_iter();
    paare.map(|(name, wert)| (nummer(&name), wert)).collect()
}

/// Sätze, die mit einer Stimme beginnen („bass: Pegel gewünscht …“).
pub(crate) fn saetze_nach_nummer(saetze: Vec<String>) -> Vec<String> {
    let spur = |satz: &String| {
        let (name, rest) = satz.split_once(": ")?;
        Some(format!("Spur {}: {rest}", nummer(name)))
    };
    saetze
        .into_iter()
        .map(|satz| spur(&satz).unwrap_or(satz))
        .collect()
}
