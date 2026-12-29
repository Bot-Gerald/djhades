//! Das Tempo eines Musters im Dokument: `tempoBpm` am Muster, und wo es fehlt, das Grundtempo im Zustand seines Sequenzers.
//! Dieselben Regeln wie `projekt/mustertempo.rs` der Engine und `ui/js/muster-tempo.js`. Ob eine Kette in einem Tempo
//! spielt, prüft die Engine beim Schreiben; ihr Satz geht dann an den Agenten.

use serde_json::{Value, json};

use crate::sequenzer_projekt::state_mut;

fn muster<'a>(dokument: &'a Value, id: &str) -> Option<&'a Value> {
    dokument["patterns"]
        .as_array()?
        .iter()
        .find(|m| m["id"] == id)
}

fn muster_mut<'a>(dokument: &'a mut Value, id: &str) -> Option<&'a mut Value> {
    let liste = dokument.get_mut("patterns")?.as_array_mut()?;
    liste.iter_mut().find(|m| m["id"] == id)
}

pub(crate) fn traegt_eigenes(muster: &Value) -> bool {
    !muster["tempoBpm"].is_null()
}

/// Trägt an diesem Sequenzer irgendein Muster ein eigenes?
pub(crate) fn traegt_tempi(dokument: &Value, zustand: &Value) -> bool {
    let ids = zustand["patternIds"].as_array();
    let alle = dokument["patterns"].as_array().into_iter().flatten();
    alle.filter(|m| traegt_eigenes(m))
        .any(|m| ids.is_some_and(|ids| ids.contains(&m["id"])))
}

/// Das Tempo, in dem dieses Muster an seinem Sequenzer spielt, so wie es dasteht.
pub(crate) fn von(zustand: &Value, muster: &Value) -> Value {
    let traeger = if traegt_eigenes(muster) {
        muster
    } else {
        zustand
    };
    traeger["tempoBpm"].clone()
}

/// Das Tempo dessen, was der Sequenzer spielt: das der Kette, wenn sie an ist, sonst das des spielenden Musters.
pub(crate) fn der_folge(dokument: &Value, zustand: &Value) -> Value {
    let kette = zustand["chain"]
        .as_array()
        .filter(|_| zustand["chainEnabled"] == true);
    let glied = kette.and_then(|k| k.iter().find(|glied| glied["repeats"] != 0));
    let id = glied.map_or(&zustand["playingPatternId"], |glied| &glied["patternId"]);
    let spielt = id.as_str().and_then(|id| muster(dokument, id));
    spielt.map_or_else(|| zustand["tempoBpm"].clone(), |m| von(zustand, m))
}

/// Wem eine Tempozahl gilt, solange dieses Muster gemeint ist: ihm, wenn es ein eigenes Tempo trägt, sonst (`None`) dem
/// Grundtempo.
pub(crate) fn ziel(dokument: &Value, id: Option<&str>) -> Option<String> {
    let id = id?;
    muster(dokument, id)
        .is_some_and(traegt_eigenes)
        .then(|| id.to_string())
}

/// Die Stelle, an der die Zahl für dieses Ziel steht.
pub(crate) fn stelle<'a>(
    dokument: &'a mut Value,
    deck: Option<&str>,
    ziel: Option<&str>,
) -> Option<&'a mut Value> {
    let traeger = match ziel {
        Some(id) => muster_mut(dokument, id)?,
        None => state_mut(dokument, deck)?,
    };
    Some(&mut traeger["tempoBpm"])
}

/// Das Tempo in `einstellungen`: `eigenes` gibt dem Muster `id` ein eigenes (`bpm`, sonst das, in dem es eben spielt) oder
/// nimmt es ihm. Ohne `eigenes` gilt `bpm` wie im Tempofeld des Studios: dem Muster, wenn es ein eigenes trägt, sonst dem
/// Grundtempo; ohne `id` ist das gewählte gemeint.
pub(crate) fn einstellen(
    dokument: &mut Value,
    deck: Option<&str>,
    id: Option<&str>,
    eigenes: Option<bool>,
    bpm: Option<f64>,
) -> Result<(), String> {
    let zustand = state_mut(dokument, deck)
        .ok_or("Der Sequenzerzustand fehlt")?
        .clone();
    if let Some(id) = id
        && !zustand["patternIds"]
            .as_array()
            .is_some_and(|ids| ids.contains(&json!(id)))
    {
        return Err("Dieses Muster gehört nicht zum adressierten Sequenzer".into());
    }
    let Some(an) = eigenes else {
        let ziel = ziel(dokument, id.or(zustand["selectedPatternId"].as_str()));
        if let (Some(bpm), Some(ort)) = (bpm, stelle(dokument, deck, ziel.as_deref())) {
            *ort = json!(bpm);
        }
        return Ok(());
    };
    let id = id.ok_or("eigenesTempo braucht muster")?;
    if !an && bpm.is_some() {
        return Err("Ohne eigenes Tempo spielt das Muster im Grundtempo: eigenesTempo false und bpm in zwei Rufen".into());
    }
    let muster = muster_mut(dokument, id).ok_or("Die Musterquelle fehlt")?;
    if an {
        muster["tempoBpm"] = bpm.map_or_else(|| von(&zustand, muster), |bpm| json!(bpm));
    } else if let Some(felder) = muster.as_object_mut() {
        felder.remove("tempoBpm");
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Drei Muster an einem Sequenzer, das zweite mit eigenem Tempo.
    fn dokument() -> Value {
        json!({"globalSequencer":{"id":"g","state":{"patternIds":["m1","m2","m3"],"selectedPatternId":"m1","playingPatternId":"m1",
                "chainEnabled":false,"chain":[{"patternId":"m1","repeats":1},{"patternId":"m3","repeats":2},{"patternId":"m2","repeats":0}],"tempoBpm":134}},
            "patterns":[{"id":"m1"},{"id":"m2","tempoBpm":159.4},{"id":"m3"}]})
    }

    fn zustand(p: &mut Value) -> &mut Value {
        state_mut(p, None).unwrap()
    }

    /// Ein Muster spielt in seinem Tempo, eines ohne im Grundtempo; die Folge ist die Kette nur, wenn sie an ist.
    #[test]
    fn es_gilt_das_eigene_sonst_das_grundtempo() {
        let mut p = dokument();
        let z = zustand(&mut p).clone();
        assert_eq!(von(&z, &p["patterns"][1]), 159.4);
        assert_eq!(von(&z, &p["patterns"][0]), 134);
        assert_eq!(der_folge(&p, &z), 134);
        zustand(&mut p)["playingPatternId"] = json!("m2");
        let z = zustand(&mut p).clone();
        assert_eq!(der_folge(&p, &z), 159.4);
        zustand(&mut p)["chainEnabled"] = json!(true);
        let z = zustand(&mut p).clone();
        assert_eq!(der_folge(&p, &z), 134, "die Kette beginnt mit Muster 1");
        assert!(traegt_tempi(&p, &z));
        zustand(&mut p)["patternIds"] = json!(["m1", "m3"]);
        let z = zustand(&mut p).clone();
        assert!(!traegt_tempi(&p, &z), "ein fremdes Muster zählt nicht");
    }

    /// An und aus: Es behält, was es eben spielte, und ohne ist der Schlüssel fort. `bpm` allein stellt, was gilt.
    #[test]
    fn eigenes_tempo_an_und_aus() {
        let mut p = dokument();
        einstellen(&mut p, None, Some("m1"), Some(true), None).unwrap();
        assert_eq!(p["patterns"][0]["tempoBpm"], 134);
        einstellen(&mut p, None, Some("m1"), None, Some(120.0)).unwrap();
        einstellen(&mut p, None, None, None, Some(121.0)).unwrap();
        assert_eq!(
            p["patterns"][0]["tempoBpm"], 121.0,
            "ohne muster gilt das gewählte"
        );
        assert_eq!(p["globalSequencer"]["state"]["tempoBpm"], 134);
        einstellen(&mut p, None, Some("m1"), Some(false), None).unwrap();
        assert_eq!(p["patterns"][0], json!({"id":"m1"}));
        einstellen(&mut p, None, Some("m1"), None, Some(120.0)).unwrap();
        assert_eq!(p["globalSequencer"]["state"]["tempoBpm"], 120.0);
        einstellen(&mut p, None, Some("m3"), Some(true), Some(99.0)).unwrap();
        assert_eq!(p["patterns"][2]["tempoBpm"], 99.0);
        let davor = p.clone();
        for (id, eigenes, bpm) in [
            (None, Some(true), None),
            (Some("fremd"), Some(true), None),
            (Some("fremd"), None, Some(120.0)),
            (Some("m2"), Some(false), Some(120.0)),
        ] {
            assert!(
                einstellen(&mut p, None, id, eigenes, bpm).is_err(),
                "{id:?} {eigenes:?} {bpm:?}"
            );
        }
        assert_eq!(p, davor);
    }
}
