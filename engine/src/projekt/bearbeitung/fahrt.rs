//! Die Tat `fahrtSetzen`: Fahrten eines Musters setzen und wegnehmen, samt ihren zwei Vermerken, in einem
//! Rückgängig-Schritt.
//!
//! Dieselbe Rechnung wie `fahrtLokal` in `ui/js/fahrt-tat.js`; die Oberfläche nimmt sie damit vorweg. Der Weg über
//! Revision, Datei und Verlauf ist der der Gerätetaten (`server/projekte/geraet_taten.rs`); hier steht nur die Rechnung.

use std::collections::{HashMap, HashSet};

use serde_json::{Map, Value, json};

use crate::projekt::geraete::{Absage, Ergebnis};
use crate::projekt::{AutomationLane, ObjectId, Project};

/// Der Name der Tat.
pub(crate) const TAT: &str = "fahrtSetzen";

const FELDER: [&str; 6] = ["tat", "muster", "setzen", "weg", "schleifen", "vorher"];
/// Die Länge einer Fahrtschleife in Ticks, je Kennung ihrer Bahn.
const LAENGEN: &str = "fahrtschleifen";
pub(super) const VORHER: &str = "fahrtVorher";

fn form(satz: impl std::fmt::Display) -> Absage {
    Absage::Form(format!("{TAT}: {satz}"))
}

/// Ein Feld des Rumpfs in seinem Typ; fehlt es oder ist es `null`, gilt die Vorgabe.
fn feld<T: serde::de::DeserializeOwned + Default>(wunsch: &Value, name: &str) -> Result<T, Absage> {
    match wunsch.get(name).filter(|v| !v.is_null()) {
        None => Ok(T::default()),
        Some(wert) => {
            serde_json::from_value(wert.clone()).map_err(|e| form(format!("{name}: {e}")))
        }
    }
}

fn gleiche_punkte(a: &AutomationLane, b: &AutomationLane) -> bool {
    a.points.len() == b.points.len()
        && a.points
            .iter()
            .zip(&b.points)
            .all(|(a, b)| a.at == b.at && a.value == b.value && a.curve == b.curve)
}

/// Trägt Einträge eines Vermerks ein und wirft jeden ohne Bahn weg; ein leerer Schlüssel entfällt.
fn vermerken(p: &mut Project, name: &str, neue: Map<String, Value>) {
    let mut liste = match p.extensions.remove(name) {
        Some(Value::Object(liste)) => liste,
        _ => Map::new(),
    };
    liste.extend(neue);
    let da: HashSet<&str> = p.automation.iter().map(|b| b.id.0.as_str()).collect();
    liste.retain(|id, _| da.contains(id.as_str()));
    if !liste.is_empty() {
        p.extensions.insert(name.into(), Value::Object(liste));
    }
}

/// Der Satz des Verlaufs.
fn satz(gesetzt: usize, weg: usize) -> String {
    match (gesetzt, weg) {
        (0, 1) => "Fahrt gelöscht".into(),
        (0, n) => format!("{n} Fahrten gelöscht"),
        (1, _) => "Fahrt gesetzt".into(),
        (n, _) => format!("{n} Fahrten gesetzt"),
    }
}

/// Rechnet die Tat auf dem Dokument. Bei einer Absage verwirft der Aufrufer seine Kopie.
pub(crate) fn anwenden(p: &mut Project, wunsch: &Value) -> Result<Ergebnis, Absage> {
    let felder = wunsch
        .as_object()
        .ok_or_else(|| form("der Rumpf ist ein Objekt"))?;
    if let Some(fremd) = felder.keys().find(|k| !FELDER.contains(&k.as_str())) {
        return Err(form(format!(
            "das Feld {fremd} gibt es nicht; es gibt {}",
            FELDER[1..].join(", ")
        )));
    }
    let muster: ObjectId = match wunsch.get("muster").and_then(Value::as_str) {
        Some(id) => ObjectId(id.into()),
        None => return Err(form("muster ist eine Musterkennung")),
    };
    let setzen: Vec<AutomationLane> = feld(wunsch, "setzen")?;
    let weg: HashSet<ObjectId> = feld::<Vec<String>>(wunsch, "weg")?
        .into_iter()
        .map(ObjectId)
        .collect();
    let schleifen: HashMap<String, u64> = feld(wunsch, "schleifen")?;
    let _: HashMap<String, AutomationLane> = feld(wunsch, "vorher")?;
    let vorher: Map<String, Value> = feld(wunsch, "vorher")?;
    if setzen.is_empty() && weg.is_empty() {
        return Err(form("nichts zu tun; nenne setzen oder weg"));
    }
    let gesetzt: Vec<ObjectId> = setzen.iter().map(|b| b.id.clone()).collect();
    if gesetzt.iter().collect::<HashSet<_>>().len() != gesetzt.len() {
        return Err(form("eine Bahn steht zweimal in setzen"));
    }
    if gesetzt.iter().any(|id| weg.contains(id)) {
        return Err(form("eine Bahn steht in setzen und in weg"));
    }
    if !p.patterns.iter().any(|m| m.id == muster) {
        return Err(Absage::Nicht(
            "Das Muster dieser Fahrt gibt es nicht mehr.".into(),
        ));
    }

    // Was ein anderes Muster noch benutzt, bleibt dort; alles andere verschwindet, denn eine Bahn ohne Muster gälte im
    // ganzen Stück.
    let fremd: HashSet<ObjectId> = p
        .patterns
        .iter()
        .filter(|m| m.id != muster)
        .flat_map(|m| m.automation_ids.iter().cloned())
        .collect();
    p.automation
        .retain(|b| !weg.contains(&b.id) || fremd.contains(&b.id));
    // Andere Punkte ohne neue Länge: Die Schleife ist nachgezeichnet, also eine gewöhnliche Fahrt.
    let mut nachgezeichnet = Vec::new();
    let mut stelle: HashMap<ObjectId, usize> = p
        .automation
        .iter()
        .enumerate()
        .map(|(i, b)| (b.id.clone(), i))
        .collect();
    for bahn in setzen {
        match stelle.get(&bahn.id) {
            Some(&i) => {
                if !gleiche_punkte(&p.automation[i], &bahn) {
                    nachgezeichnet.push(bahn.id.0.clone());
                }
                p.automation[i] = bahn;
            }
            None => {
                stelle.insert(bahn.id.clone(), p.automation.len());
                p.automation.push(bahn);
            }
        }
    }
    if let Some(m) = p.patterns.iter_mut().find(|m| m.id == muster) {
        m.automation_ids.retain(|id| !weg.contains(id));
        for id in &gesetzt {
            if !m.automation_ids.contains(id) {
                m.automation_ids.push(id.clone());
            }
        }
    }
    if let Some(laengen) = p.extensions.get_mut(LAENGEN).and_then(Value::as_object_mut) {
        for id in &nachgezeichnet {
            laengen.remove(id);
        }
    }
    let laengen = schleifen
        .into_iter()
        .map(|(id, ticks)| (id, json!(ticks)))
        .collect();
    vermerken(p, LAENGEN, laengen);
    vermerken(p, VORHER, vorher);

    let mut felder = Map::new();
    felder.insert("tat".into(), json!(TAT));
    felder.insert("fahrten".into(), json!(gesetzt.len()));
    Ok(Ergebnis {
        satz: satz(gesetzt.len(), weg.len()),
        felder,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::geraete::tat_auf;
    use crate::projekt::navigation;

    fn id(s: &str) -> ObjectId {
        ObjectId(s.into())
    }

    fn muster(p: &Project) -> &crate::projekt::Pattern {
        p.patterns.iter().find(|m| m.id == id("muster")).unwrap()
    }

    /// Die ganze Rechnung über den Weg der Engine: neu setzen mit Vermerken, An und Aus, nachzeichnen, wegnehmen.
    #[test]
    fn fahrt_setzen_rechnet_wie_die_oberflaeche() {
        let p = navigation::tests::testprojekt();
        let alt = p.automation.iter().find(|b| b.id == id("lane")).unwrap();
        assert!(muster(&p).automation_ids.contains(&id("lane")));
        let mut neu = serde_json::to_value(alt).unwrap();
        neu["id"] = json!("neu");
        for (i, punkt) in neu["points"].as_array_mut().unwrap().iter_mut().enumerate() {
            punkt["id"] = json!(format!("neu:{i}"));
        }
        let alt_wert = serde_json::to_value(alt).unwrap();
        let edit = p.edit_revision;
        let (p, e) = tat_auf(
            p,
            &json!({"tat": TAT, "muster": "muster", "setzen": [neu], "weg": ["lane"],
                "schleifen": {"neu": 960}, "vorher": {"neu": alt_wert}}),
            0,
        )
        .unwrap();
        assert_eq!(e.satz, "Fahrt gesetzt");
        assert_eq!(p.edit_revision, edit + 1);
        assert_eq!(muster(&p).automation_ids, vec![id("neu")]);
        assert!(!p.automation.iter().any(|b| b.id == id("lane")));
        assert_eq!(p.extensions[LAENGEN], json!({"neu": 960}));
        assert_eq!(p.extensions[VORHER]["neu"], alt_wert);

        // Aus: dieselben Punkte, die Vermerke bleiben.
        neu["enabled"] = json!(false);
        let aus = json!({"tat": TAT, "muster": "muster", "setzen": [neu]});
        let (p, _) = tat_auf(p, &aus, 0).unwrap();
        assert_eq!(p.extensions[LAENGEN], json!({"neu": 960}));
        assert_eq!(muster(&p).automation_ids, vec![id("neu")]);

        // Nachgezeichnet: Die Länge fällt, die Fahrt davor bleibt.
        neu["points"][0]["curve"] = json!("hold");
        neu["points"][0]["at"]["tick"] = json!(1);
        let anders = json!({"tat": TAT, "muster": "muster", "setzen": [neu]});
        let (p, _) = tat_auf(p, &anders, 0).unwrap();
        assert!(!p.extensions.contains_key(LAENGEN));
        assert!(p.extensions.contains_key(VORHER));

        // Weg: Die Bahn und ihr letzter Vermerk gehen.
        let fort = json!({"tat": TAT, "muster": "muster", "weg": ["neu"]});
        let (p, e) = tat_auf(p, &fort, 0).unwrap();
        assert_eq!(e.satz, "Fahrt gelöscht");
        assert!(muster(&p).automation_ids.is_empty());
        assert!(!p.extensions.contains_key(VORHER));
    }

    /// Eine Bahn, die ein zweites Muster benutzt, verlässt nur dieses.
    #[test]
    fn fahrt_setzen_laesst_eine_geteilte_bahn_dem_anderen_muster() {
        let mut p = navigation::tests::testprojekt();
        let mut zweites = muster(&p).clone();
        zweites.id = id("zweites");
        zweites.notes.clear();
        p.patterns.push(zweites);
        anwenden(
            &mut p,
            &json!({"tat": TAT, "muster": "muster", "weg": ["lane"]}),
        )
        .unwrap();
        assert!(muster(&p).automation_ids.is_empty());
        assert!(p.automation.iter().any(|b| b.id == id("lane")));
    }

    #[test]
    fn fahrt_setzen_sagt_ab_ohne_zu_raten() {
        let p = navigation::tests::testprojekt();
        let bahn = serde_json::to_value(&p.automation[0]).unwrap();
        for wunsch in [
            json!({"tat": TAT, "weg": ["lane"]}),
            json!({"tat": TAT, "muster": "muster"}),
            json!({"tat": TAT, "muster": "muster", "weg": ["lane"], "fremd": 1}),
            json!({"tat": TAT, "muster": "muster", "setzen": [bahn, bahn]}),
            json!({"tat": TAT, "muster": "muster", "setzen": [{"id": "halb"}]}),
        ] {
            assert!(
                matches!(tat_auf(p.clone(), &wunsch, 0), Err(Absage::Form(_))),
                "{wunsch}"
            );
        }
        assert!(matches!(
            tat_auf(
                p,
                &json!({"tat": TAT, "muster": "fort", "weg": ["lane"]}),
                0
            ),
            Err(Absage::Nicht(_))
        ));
    }
}
