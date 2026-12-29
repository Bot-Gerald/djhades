//! Ein gebautes Stück hören, bevor es geschrieben ist.
//!
//! „Stück bauen“ legt im Ablauf einen Vorschlag hin: eine Kette, dazu bis zu zwei neue Muster. Die Datei weiß davon nichts, bis
//! jemand übernimmt. Die Oberfläche schickt mit `seqZeitlinieAktivieren` darum nur, was anders wäre. Hier kommt es in das eben
//! geladene Modell, und ab da geht alles den gewöhnlichen Weg: Plan, Klangtafel, Pausen, Fahrten.

use std::collections::{BTreeMap, HashSet};
use std::sync::Arc;

use serde::Deserialize;
use serde_json::{Map, Value, json};

use super::protocol::{ErrorCode, Schwungvorschau};
use super::ws::spielwahl::zustand_mut;
use crate::deck::DeckId;
use crate::projekt::geraete::musterklang;
use crate::projekt::{AutomationLane, ObjectId, Pattern, PatternRepeat, Project};

/// Die Absage, wenn die Engine den Klang des Projekts noch nicht trägt: Das Klangladen ersetzte den Plan durch den der Datei.
pub(in crate::server) const ERST_KLANG: &str =
    "Ein Stück lässt sich erst vorhören, wenn der Klang des Projekts geladen ist";

/// Länger ist keine Marke; sie steht hinter der Revision in jeder Meldung.
const MARKE_MAX: usize = 64;

/// Was an einem Projekt anders wäre, wenn das gebaute Stück übernommen würde.
#[derive(Debug, Clone, PartialEq, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Stueckvorschau {
    /// Woran die Oberfläche ihren Plan wiedererkennt: Buchstaben, Ziffern und `-`.
    pub marke: String,
    /// Neue und ersetzte Muster. Ein neues bekommt den nächsten Platz, in der Reihenfolge dieser Liste.
    #[serde(default)]
    pub muster: Vec<Pattern>,
    /// Die Bahnen dieser Muster, soweit es sie im Projekt nicht genauso gibt.
    #[serde(default)]
    pub bahnen: Vec<AutomationLane>,
    /// Der eigene Klang dieser Muster, wie er unter `extensions.musterKlang.muster` stünde; `null`: Es hat keinen.
    #[serde(default)]
    pub klang: BTreeMap<String, Value>,
    pub kette: Vec<PatternRepeat>,
}

/// Was nur in dem verlangten Plan steht und nicht in der Datei.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::server) struct Planvorschau {
    /// Der Schwung, den gerade jemand zieht.
    pub(in crate::server) schwung: Option<Schwungvorschau>,
    pub(in crate::server) stueck: Option<Box<Stueckvorschau>>,
}

impl Planvorschau {
    /// `None`, wenn der Befehl nichts davon nennt.
    pub(in crate::server) fn neu(
        schwung: Option<Schwungvorschau>,
        stueck: Option<Box<Stueckvorschau>>,
    ) -> Option<Arc<Self>> {
        (schwung.is_some() || stueck.is_some()).then(|| Arc::new(Self { schwung, stueck }))
    }
}

/// Legt das gebaute Stück in das geladene Modell und gibt die Revision zurück, unter der der Plan gemeldet wird: Keine Datei
/// trägt sie, also hält niemand den Plan für den Stand der Datei.
pub(in crate::server) fn anwenden(
    vorschau: Option<&Planvorschau>,
    projekt: &mut Project,
    deck: Option<DeckId>,
    revision: String,
) -> Result<String, (ErrorCode, String)> {
    let Some(stueck) = vorschau.and_then(|v| v.stueck.as_deref()) else {
        return Ok(revision);
    };
    einsetzen(stueck, projekt, deck).map_err(|grund| (ErrorCode::BadRequest, grund))?;
    Ok(format!("{revision}#{}", stueck.marke))
}

fn einsetzen(
    stueck: &Stueckvorschau,
    projekt: &mut Project,
    deck: Option<DeckId>,
) -> Result<(), String> {
    let lesbar = |b: u8| b.is_ascii_alphanumeric() || b == b'-';
    if !(1..=MARKE_MAX).contains(&stueck.marke.len()) || !stueck.marke.bytes().all(lesbar) {
        return Err("Die Marke eines Stücks hat 1 bis 64 Buchstaben, Ziffern oder Striche".into());
    }
    let mut verlassen: HashSet<ObjectId> = HashSet::new();
    for neu in &stueck.muster {
        match projekt.patterns.iter_mut().find(|m| m.id == neu.id) {
            Some(alt) => {
                verlassen.extend(alt.automation_ids.iter().cloned());
                *alt = neu.clone();
            }
            None => projekt.patterns.push(neu.clone()),
        }
    }
    // Eine Bahn ohne Muster gälte im ganzen Stück: Was ein ersetztes Muster fuhr, geht mit ihm.
    let benutzt: HashSet<&ObjectId> = projekt
        .patterns
        .iter()
        .flat_map(|m| &m.automation_ids)
        .collect();
    projekt
        .automation
        .retain(|bahn| !verlassen.contains(&bahn.id) || benutzt.contains(&bahn.id));
    for neu in &stueck.bahnen {
        match projekt.automation.iter_mut().find(|b| b.id == neu.id) {
            Some(alt) => *alt = neu.clone(),
            None => projekt.automation.push(neu.clone()),
        }
    }
    let zustand = zustand_mut(projekt, deck)
        .ok_or("An dieser Adresse gibt es im Projekt keinen Sequenzer")?;
    for neu in &stueck.muster {
        if !zustand.pattern_ids.contains(&neu.id) {
            zustand.pattern_ids.push(neu.id.clone());
        }
    }
    zustand.chain = stueck.kette.clone();
    zustand.chain_enabled = true;
    klang_einsetzen(stueck, projekt)?;
    projekt.validate()
}

fn klang_einsetzen(stueck: &Stueckvorschau, projekt: &mut Project) -> Result<(), String> {
    if stueck.klang.is_empty() {
        return Ok(());
    }
    let klang = projekt
        .extensions
        .entry(musterklang::SCHLUESSEL.to_string())
        .or_insert_with(|| json!({"version": 1, "muster": {}}))
        .as_object_mut()
        .ok_or("Der Klang je Muster des Projekts ist nicht lesbar")?;
    let muster = klang
        .entry("muster")
        .or_insert_with(|| Value::Object(Map::new()))
        .as_object_mut()
        .ok_or("Der Klang je Muster des Projekts ist nicht lesbar")?;
    for (id, wert) in &stueck.klang {
        if wert.is_null() {
            muster.remove(id);
        } else {
            muster.insert(id.clone(), wert.clone());
        }
    }
    musterklang::lesen(projekt).map(|_| ())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::planung::compile_project;

    /// Dieselbe Datei prüft die Oberfläche: `start` ist ein Projekt der Engine, `stueck` der Teil des Befehls, `danach` das
    /// ganze Dokument, das „Übernehmen“ daraus schriebe.
    const VERTRAG: &str = include_str!("../../../proben/vertraege/stueck-vorschau.json");

    struct Vertrag {
        start: Project,
        stueck: Box<Stueckvorschau>,
        danach: Project,
    }

    fn vertrag() -> Vertrag {
        let roh: Value = serde_json::from_str(VERTRAG).expect("die Vertragsdatei ist JSON");
        let projekt = |feld: &str| -> Project {
            let p: Project = serde_json::from_value(roh[feld].clone()).expect(feld);
            p.validate().expect(feld);
            p
        };
        Vertrag {
            start: projekt("start"),
            stueck: serde_json::from_value(roh["stueck"].clone()).expect("stueck"),
            danach: projekt("danach"),
        }
    }

    fn hoere(p: &mut Project, stueck: &Stueckvorschau) -> Result<String, (ErrorCode, String)> {
        let vorschau = Planvorschau::neu(None, Some(Box::new(stueck.clone())));
        anwenden(vorschau.as_deref(), p, None, "abc".into())
    }

    /// Was man hört, ist, was „Übernehmen“ schriebe: dieselben Muster, Bahnen, Kette und Klänge, also derselbe Plan.
    #[test]
    fn die_vorschau_klingt_wie_das_uebernommene_stueck() {
        let v = vertrag();
        let mut p = v.start.clone();
        assert_eq!(
            hoere(&mut p, &v.stueck).unwrap(),
            format!("abc#{}", v.stueck.marke)
        );
        assert_eq!(p.patterns, v.danach.patterns);
        assert_eq!(p.automation, v.danach.automation);
        assert_eq!(
            p.global_sequencer.as_ref().unwrap().state,
            v.danach.global_sequencer.as_ref().unwrap().state
        );
        assert_eq!(
            p.extensions.get(musterklang::SCHLUESSEL),
            v.danach.extensions.get(musterklang::SCHLUESSEL)
        );
        let ereignisse = |p: &Project| {
            let plan = compile_project(p, 48_000).unwrap();
            plan.global_sequencer.unwrap().event_count()
        };
        assert_eq!(ereignisse(&p), ereignisse(&v.danach));
        assert!(
            ereignisse(&p) > 2 * ereignisse(&v.start),
            "Kontrolle: das Muster allein ist viel kürzer"
        );
    }

    /// Ohne Stück ändert sich nichts, auch nicht neben einem gezogenen Schwung.
    #[test]
    fn ohne_stueck_bleibt_das_projekt_die_datei() {
        let v = vertrag();
        let mut p = v.start.clone();
        assert_eq!(anwenden(None, &mut p, None, "abc".into()).unwrap(), "abc");
        assert!(Planvorschau::neu(None, None).is_none());
        assert_eq!(p, v.start);
    }

    /// Eine Kette mit einem Muster, das es nicht gibt, eine fremde Adresse und eine Marke, die niemand lesen kann, sagen ab.
    #[test]
    fn was_nicht_passt_sagt_ab() {
        let v = vertrag();
        let absage = |stueck: &Stueckvorschau| {
            let mut p = v.start.clone();
            let (code, grund) = hoere(&mut p, stueck).unwrap_err();
            assert!(matches!(code, ErrorCode::BadRequest), "{grund}");
        };
        let mut kaputt = (*v.stueck).clone();
        kaputt.kette[0].pattern_id = ObjectId("gibt:es:nicht".into());
        absage(&kaputt);
        for marke in ["", "zwei worte", "a#b"] {
            absage(&Stueckvorschau {
                marke: marke.into(),
                ..(*v.stueck).clone()
            });
        }
        let vorschau = Planvorschau::neu(None, Some(v.stueck.clone()));
        let mut p = v.start.clone();
        assert!(
            anwenden(vorschau.as_deref(), &mut p, DeckId::neu(0), "abc".into()).is_err(),
            "Deck A hat hier keinen Sequenzer"
        );
    }

    /// Ein ersetztes Muster nimmt seine Bahnen mit. Bliebe eine ohne Muster zurück, führe sie im ganzen Stück.
    #[test]
    fn was_ein_ersetztes_muster_fuhr_geht_mit_ihm() {
        let v = vertrag();
        let ziel = v.stueck.muster[0].id.clone();
        let mut p = v.start.clone();
        let mut bahn = v.stueck.bahnen[0].clone();
        bahn.id = ObjectId("bahn:alt".into());
        for (i, punkt) in bahn.points.iter_mut().enumerate() {
            punkt.id = ObjectId(format!("bahn:alt:{i}"));
        }
        p.automation.push(bahn.clone());
        let muster = p.patterns.iter_mut().find(|m| m.id == ziel).unwrap();
        muster.automation_ids.push(bahn.id.clone());
        p.validate().unwrap();
        hoere(&mut p, &v.stueck).unwrap();
        assert!(!p.automation.iter().any(|b| b.id == bahn.id));
        assert_eq!(p.automation, v.danach.automation);
    }

    /// Der Klang der Kopie steht auf ihrem Platz der Klangtafel, der des Themas auf seinem.
    #[test]
    fn die_klangtafel_traegt_die_kopie() {
        let v = vertrag();
        let mut p = v.start.clone();
        hoere(&mut p, &v.stueck).unwrap();
        let tafel = crate::server::ws::klang_tafel_live(&p).unwrap().unwrap();
        let danach = crate::server::ws::klang_tafel_live(&v.danach)
            .unwrap()
            .unwrap();
        assert_eq!(tafel, danach);
        assert_ne!(
            Some(tafel),
            crate::server::ws::klang_tafel_live(&v.start).unwrap(),
            "Kontrolle: vorher klang dort etwas anderes"
        );
    }

    /// Der Befehl trägt das Feld nur, wenn jemand vorhört; ein unbekanntes darin wird nicht geraten.
    #[test]
    fn das_feld_ist_additiv() {
        use crate::server::protocol::Command;
        let roh: Value = serde_json::from_str(VERTRAG).unwrap();
        let mut befehl = json!({"type":"seqZeitlinieAktivieren","id":7,"projekt":"P"});
        let stueck = |b: &Value| match serde_json::from_value(b.clone()) {
            Ok(Command::SeqZeitlinieAktivieren { stueck, .. }) => Ok(stueck.is_some()),
            Ok(_) => panic!("ein anderer Befehl"),
            Err(grund) => Err(grund),
        };
        assert!(!stueck(&befehl).unwrap());
        befehl["stueck"] = roh["stueck"].clone();
        assert!(stueck(&befehl).unwrap());
        befehl["stueck"]["geraten"] = json!(1);
        assert!(stueck(&befehl).is_err());
    }
}
