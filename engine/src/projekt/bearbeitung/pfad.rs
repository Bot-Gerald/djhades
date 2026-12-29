//! Kopfwerte und Erweiterungen als Pfade.
//!
//! Ein Kopfwert wird bis zu [`PFAD_TIEFE_MAX`] Glieder tief zerlegt: ein JSON-Objekt
//! je Schlüssel, eine Kennungsliste (ein Feld aus Objekten mit eindeutiger
//! Zeichenkette `id`) je Eintrag. Was darunter liegt, oder was seine Form wechselt,
//! ist ein ganzer Wert. Damit ist jede Erweiterung bekannt: Je
//! `extensions.<schlüssel>` wird der ganze Wert gespeichert. Drei eigene
//! Erweiterungen gehen tiefer.

use super::{EditError, EditErrorCode, EditOperation, FELDER, json_gleich};
use crate::projekt::Project;
use crate::projekt::geraete::{self, musterklang};
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::btree_map::Entry as KartenEintrag;
use std::collections::{BTreeMap, BTreeSet, HashMap, HashSet};

/// Ein Glied auf dem Weg zu einem Wert im Dokument.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Glied {
    /// Ein Schlüssel eines JSON-Objekts — ein Kopffeld, ein Erweiterungsschlüssel,
    /// ein Unterschlüssel.
    Schluessel(String),
    /// Ein Eintrag einer Kennungsliste: das Objekt mit diesem `id`.
    Kennung(String),
}

/// Vier, weil die feinste Stelle, die ein Alltagsgriff braucht, vier tief
/// liegt: ein Transportwert eines Decks (`decks` › Kennung › `transport` › Wert).
pub const PFAD_TIEFE_MAX: usize = 4;

/// Wie viele Glieder ein Pfad in den zwei Teilbäumen der Geräte höchstens hat:
/// `extensions.musterKlang` und `extensions.beatgeraete`.
///
/// Acht, weil dort das Blatt einer Gerätespur in einem Muster liegt (`muster` › Muster ›
/// `geraete` › Gerät › `spuren` › Spur) — das, was ein Reglerzug zusammen sichert.
const GERAETE_TIEFE_MAX: usize = 8;

/// Der Schlüssel, unter dem die Erweiterungen im Dokument stehen.
pub(super) const ERWEITERUNGEN: &str = "extensions";

/// Die Kennung eines Eintrags — `None`, wenn er kein Objekt mit Zeichenkette `id` ist.
fn kennung_von(eintrag: &Value) -> Option<&str> {
    eintrag.as_object()?.get("id")?.as_str()
}

/// Die Kennungen einer Liste in ihrer Reihenfolge — oder `None`, wenn sie keine
/// Kennungsliste ist (ein Eintrag ohne `id`, eine doppelte Kennung). Eine leere
/// Liste ist eine.
fn kennungen(liste: &[Value]) -> Option<Vec<&str>> {
    let mut gesehen = HashSet::new();
    liste
        .iter()
        .map(|eintrag| {
            let id = kennung_von(eintrag)?;
            gesehen.insert(id).then_some(id)
        })
        .collect()
}

/// Zerlegt den Unterschied an diesem Pfad in Operationen — hin und zurück.
///
/// `None` heisst: Der Wert fehlt (ein fehlender Schlüssel ist etwas anderes als
/// ein JSON-`null`). Gleiche Werte (Zahlen nach ihrem Wert, siehe
/// [`json_gleich`]) ergeben nichts.
pub(super) fn zerlege(
    pfad: &mut Vec<Glied>,
    alt: Option<&Value>,
    neu: Option<&Value>,
    hin: &mut Vec<EditOperation>,
    zurueck: &mut Vec<EditOperation>,
) {
    match (alt, neu) {
        (None, None) => return,
        (Some(a), Some(b)) if json_gleich(a, b) => return,
        _ => {}
    }
    // Erweiterungen sind opake Werte je Schlüssel. Fachlich bekannt sind nur eigene: die
    // Einträge der Musterbank und die Teilbäume der Geräte — dort ändert ein Reglerzug das
    // Blatt einer Spur, nicht den Teilbaum.
    let erweiterung = matches!(pfad.first(), Some(Glied::Schluessel(k)) if k == ERWEITERUNGEN);
    let unter = |name: &str| matches!(pfad.get(1), Some(Glied::Schluessel(k)) if k == name);
    let geraete = erweiterung && (unter(musterklang::SCHLUESSEL) || unter(geraete::SCHLUESSEL));
    let bank = erweiterung && unter("seqPatternBank") && pfad.len() == 2;
    let tiefe = if geraete {
        GERAETE_TIEFE_MAX
    } else {
        PFAD_TIEFE_MAX
    };
    if (!erweiterung || geraete || bank) && pfad.len() < tiefe {
        if let (Some(Value::Object(a)), Some(Value::Object(b))) = (alt, neu) {
            let schluessel: BTreeSet<&String> = a.keys().chain(b.keys()).collect();
            for k in schluessel {
                pfad.push(Glied::Schluessel(k.clone()));
                zerlege(pfad, a.get(k), b.get(k), hin, zurueck);
                pfad.pop();
            }
            return;
        }
        if let (Some(Value::Array(a)), Some(Value::Array(b))) = (alt, neu)
            && let (Some(ka), Some(kb)) = (kennungen(a), kennungen(b))
        {
            zerlege_liste(
                pfad,
                (a.as_slice(), ka.as_slice()),
                (b.as_slice(), kb.as_slice()),
                hin,
                zurueck,
            );
            return;
        }
    }
    hin.push(EditOperation::Feld {
        pfad: pfad.clone(),
        wert: neu.cloned(),
    });
    zurueck.push(EditOperation::Feld {
        pfad: pfad.clone(),
        wert: alt.cloned(),
    });
}

/// Eine Kennungsliste je Eintrag: erst die Einträge des neuen Stands in seiner
/// Reihenfolge, dann die verschwundenen — und die Reihenfolge nur, wo Anhängen
/// und Entfernen sie nicht von selbst ergeben.
fn zerlege_liste(
    pfad: &mut Vec<Glied>,
    (a, ka): (&[Value], &[&str]),
    (b, kb): (&[Value], &[&str]),
    hin: &mut Vec<EditOperation>,
    zurueck: &mut Vec<EditOperation>,
) {
    let in_a: HashMap<&str, &Value> = ka.iter().copied().zip(a).collect();
    let in_b: HashSet<&str> = kb.iter().copied().collect();
    for (id, eintrag) in kb.iter().zip(b) {
        pfad.push(Glied::Kennung((*id).to_string()));
        zerlege(pfad, in_a.get(id).copied(), Some(eintrag), hin, zurueck);
        pfad.pop();
    }
    for (id, eintrag) in ka.iter().zip(a) {
        if in_b.contains(id) {
            continue;
        }
        pfad.push(Glied::Kennung((*id).to_string()));
        zerlege(pfad, Some(eintrag), None, hin, zurueck);
        pfad.pop();
    }
    // Hin: Was bleibt, steht in seiner alten Lage, das Neue kommt hinten an
    // (in der Reihenfolge der Operationen oben, also der von `kb`).
    let hin_von_selbst: Vec<&str> = ka
        .iter()
        .copied()
        .filter(|id| in_b.contains(id))
        .chain(kb.iter().copied().filter(|id| !in_a.contains_key(id)))
        .collect();
    if hin_von_selbst != kb {
        hin.push(EditOperation::Folge {
            pfad: pfad.clone(),
            kennungen: kb.iter().map(|id| (*id).to_string()).collect(),
        });
    }
    // Zurück dasselbe von der anderen Seite: Die verschwundenen Einträge kommen
    // in der Reihenfolge von `ka` hinten an (die zweite Schleife oben).
    let zurueck_von_selbst: Vec<&str> = kb
        .iter()
        .copied()
        .filter(|id| in_a.contains_key(id))
        .chain(ka.iter().copied().filter(|id| !in_b.contains(id)))
        .collect();
    if zurueck_von_selbst != ka {
        zurueck.push(EditOperation::Folge {
            pfad: pfad.clone(),
            kennungen: ka.iter().map(|id| (*id).to_string()).collect(),
        });
    }
}

/// Der Wert eines Kopffelds als JSON — nur dieses Feld, nicht das Projekt.
pub(super) fn kopffeld_lesen(p: &Project, name: &str) -> Result<Value, String> {
    let wert = match name {
        "tempo" => serde_json::to_value(&p.tempo),
        "meters" => serde_json::to_value(&p.meters),
        "decks" => serde_json::to_value(&p.decks),
        "globalSequencer" => serde_json::to_value(&p.global_sequencer),
        "routes" => serde_json::to_value(&p.routes),
        "mixer" => serde_json::to_value(&p.mixer),
        "sync" => serde_json::to_value(&p.sync),
        "master" => serde_json::to_value(&p.master),
        "devicePreferences" => serde_json::to_value(&p.device_preferences),
        "analyses" => serde_json::to_value(&p.analyses),
        anderes => return Err(format!("Das Feld {anderes} kennt der Verlauf nicht")),
    };
    wert.map_err(|e| format!("Das Feld {name} ist nicht darstellbar: {e}"))
}

/// Ob ein Kopffeld in beiden Ständen gleich ist — der schnelle Weg vor jeder
/// Serialisierung. Ein `false` heisst nur „nachsehen“: Erst [`zerlege`] vergleicht
/// Zahlen nach ihrem Wert.
pub(super) fn kopffeld_gleich(a: &Project, b: &Project, name: &str) -> bool {
    match name {
        "tempo" => a.tempo == b.tempo,
        "meters" => a.meters == b.meters,
        "decks" => a.decks == b.decks,
        "globalSequencer" => a.global_sequencer == b.global_sequencer,
        "routes" => a.routes == b.routes,
        "mixer" => a.mixer == b.mixer,
        "sync" => a.sync == b.sync,
        "master" => a.master == b.master,
        "devicePreferences" => a.device_preferences == b.device_preferences,
        "analyses" => a.analyses == b.analyses,
        _ => false,
    }
}

/// Setzt ein Kopffeld aus seinem JSON-Wert.
fn kopffeld_setzen(p: &mut Project, name: &str, wert: Value) -> Result<(), String> {
    fn lies<T: serde::de::DeserializeOwned>(name: &str, wert: Value) -> Result<T, String> {
        serde_json::from_value(wert)
            .map_err(|e| format!("Das Feld {name} passt nicht mehr ins Projekt: {e}"))
    }
    match name {
        "tempo" => p.tempo = lies(name, wert)?,
        "meters" => p.meters = lies(name, wert)?,
        "decks" => p.decks = lies(name, wert)?,
        "globalSequencer" => p.global_sequencer = lies(name, wert)?,
        "routes" => p.routes = lies(name, wert)?,
        "mixer" => p.mixer = lies(name, wert)?,
        "sync" => p.sync = lies(name, wert)?,
        "master" => p.master = lies(name, wert)?,
        "devicePreferences" => p.device_preferences = lies(name, wert)?,
        "analyses" => p.analyses = lies(name, wert)?,
        anderes => return Err(format!("Das Feld {anderes} kennt der Verlauf nicht")),
    }
    Ok(())
}

/// Das Kind eines Werts an diesem Glied.
fn kind<'a>(ort: &'a Value, glied: &Glied) -> Option<&'a Value> {
    match glied {
        Glied::Schluessel(k) => ort.as_object()?.get(k),
        Glied::Kennung(id) => ort
            .as_array()?
            .iter()
            .find(|e| kennung_von(e) == Some(id.as_str())),
    }
}

fn kind_mut<'a>(ort: &'a mut Value, glied: &Glied) -> Option<&'a mut Value> {
    match glied {
        Glied::Schluessel(k) => ort.as_object_mut()?.get_mut(k),
        Glied::Kennung(id) => ort
            .as_array_mut()?
            .iter_mut()
            .find(|e| kennung_von(e) == Some(id.as_str())),
    }
}

/// Der Wert unter `rest`, ausgehend von `wurzel` — `None`, wenn er fehlt.
fn lies_im_wert<'a>(wurzel: &'a Value, rest: &[Glied]) -> Option<&'a Value> {
    rest.iter().try_fold(wurzel, kind)
}

/// Der Ort unter `rest`, ausgehend von `wurzel` — eine Absage, wenn ein Glied fehlt.
fn ort_im_wert<'a>(wurzel: &'a mut Value, rest: &[Glied]) -> Result<&'a mut Value, String> {
    let mut ort = wurzel;
    for glied in rest {
        ort = kind_mut(ort, glied).ok_or("Der Ort dieser Änderung gibt es nicht mehr")?;
    }
    Ok(ort)
}

/// Ordnet die Einträge, die `kennungen` nennt, in dieser Reihenfolge — an den
/// Stellen, an denen sie stehen.
fn ordne(liste: &mut [Value], kennungen: &[String]) {
    let rang: HashMap<&str, usize> = kennungen
        .iter()
        .enumerate()
        .map(|(i, k)| (k.as_str(), i))
        .collect();
    let stellen: Vec<usize> = liste
        .iter()
        .enumerate()
        .filter(|(_, e)| kennung_von(e).is_some_and(|k| rang.contains_key(k)))
        .map(|(i, _)| i)
        .collect();
    let mut genannte: Vec<Value> = stellen
        .iter()
        .map(|&i| std::mem::take(&mut liste[i]))
        .collect();
    genannte.sort_by_key(|e| kennung_von(e).and_then(|k| rang.get(k)).copied());
    for (stelle, eintrag) in stellen.into_iter().zip(genannte) {
        liste[stelle] = eintrag;
    }
}

/// Wendet eine Feld- oder Folgeoperation unterhalb von `wurzel` an; `rest` ist der
/// Pfad ab `wurzel` und darf für ein Feld nicht leer sein.
///
/// Ein Schlüssel wird gesetzt oder entfernt; ein Eintrag einer Kennungsliste an
/// seinem Ort ersetzt, hinten angehängt oder entfernt. Fehlt ein Glied davor, ist
/// der Ort weg — dann sagt es die Absage, statt ihn zu erfinden.
fn wende_an(wurzel: &mut Value, rest: &[Glied], operation: &EditOperation) -> Result<(), String> {
    match operation {
        EditOperation::Feld { wert, .. } => {
            let Some((letztes, weg)) = rest.split_last() else {
                return Err("Ein leerer Pfad zeigt auf nichts".into());
            };
            match (letztes, ort_im_wert(wurzel, weg)?) {
                (Glied::Schluessel(k), Value::Object(karte)) => {
                    match wert {
                        Some(v) => {
                            karte.insert(k.clone(), v.clone());
                        }
                        None => {
                            karte.remove(k);
                        }
                    }
                    Ok(())
                }
                (Glied::Kennung(id), Value::Array(liste)) => {
                    let stelle = liste
                        .iter()
                        .position(|e| kennung_von(e) == Some(id.as_str()));
                    match (wert, stelle) {
                        (Some(v), Some(i)) => liste[i] = v.clone(),
                        (Some(v), None) => liste.push(v.clone()),
                        (None, Some(i)) => {
                            liste.remove(i);
                        }
                        (None, None) => {}
                    }
                    Ok(())
                }
                _ => Err("Der Ort dieser Änderung hat inzwischen eine andere Form".into()),
            }
        }
        EditOperation::Folge { kennungen, .. } => {
            let liste = ort_im_wert(wurzel, rest)?
                .as_array_mut()
                .ok_or("Die Folge zeigt nicht auf eine Liste")?;
            ordne(liste, kennungen);
            Ok(())
        }
        _ => Err("Keine Pfadoperation".into()),
    }
}

/// Der Pfad einer Feld- oder Folgeoperation.
pub(super) fn pfad_von(operation: &EditOperation) -> Option<&[Glied]> {
    match operation {
        EditOperation::Feld { pfad, .. } | EditOperation::Folge { pfad, .. } => Some(pfad),
        _ => None,
    }
}

/// Das Kopffeld eines Pfads als `'static`-Name — `None`, wenn das erste Glied keines ist.
fn kopffeld_von(pfad: &[Glied]) -> Option<&'static str> {
    let Some(Glied::Schluessel(wurzel)) = pfad.first() else {
        return None;
    };
    FELDER.iter().copied().find(|f| *f == wurzel.as_str())
}

/// Wendet alle Feld- und Folgeoperationen an — in ihrer Reihenfolge.
///
/// Erweiterungen direkt, Kopffelder je Feld. `extensions` ist schon eine Karte
/// aus JSON-Werten; ein Kopffeld wird einmal in JSON übersetzt, alle seine
/// Operationen laufen darauf, und erst dann geht es in seinen Typ zurück.
pub(super) fn anwenden(
    project: &mut Project,
    operationen: &[&EditOperation],
) -> Result<(), EditError> {
    let absage = |text: String| EditError::neu(EditErrorCode::NotApplicable, text);
    let mut kopf: BTreeMap<&'static str, Value> = BTreeMap::new();
    for operation in operationen {
        let pfad = pfad_von(operation).unwrap_or_default();
        if let Some(Glied::Schluessel(wurzel)) = pfad.first()
            && wurzel == ERWEITERUNGEN
        {
            let Some(Glied::Schluessel(schluessel)) = pfad.get(1) else {
                return Err(absage(
                    "Eine Erweiterung wird je Schlüssel gesetzt, nie als Ganzes".into(),
                ));
            };
            match (operation, pfad.len()) {
                (EditOperation::Feld { wert: Some(v), .. }, 2) => {
                    project.extensions.insert(schluessel.clone(), v.clone());
                }
                (EditOperation::Feld { wert: None, .. }, 2) => {
                    project.extensions.remove(schluessel);
                }
                _ => {
                    let Some(eintrag) = project.extensions.get_mut(schluessel) else {
                        return Err(absage(format!(
                            "Die Erweiterung {schluessel} gibt es nicht mehr - diese Bearbeitung laesst sich nicht anwenden"
                        )));
                    };
                    wende_an(eintrag, &pfad[2..], operation).map_err(absage)?;
                }
            }
            continue;
        }
        let Some(feld) = kopffeld_von(pfad) else {
            return Err(absage(format!(
                "Das Feld {} kennt der Verlauf nicht - diese Bearbeitung laesst sich nicht anwenden",
                match pfad.first() {
                    Some(Glied::Schluessel(k) | Glied::Kennung(k)) => k.as_str(),
                    None => "(leer)",
                }
            )));
        };
        let wert = match kopf.entry(feld) {
            KartenEintrag::Occupied(e) => e.into_mut(),
            KartenEintrag::Vacant(e) => e.insert(kopffeld_lesen(project, feld).map_err(absage)?),
        };
        match (operation, pfad.len()) {
            // Das ganze Kopffeld. Es fehlt nie; `None` hiesse, es zu löschen.
            (EditOperation::Feld { wert: Some(v), .. }, 1) => *wert = v.clone(),
            (EditOperation::Feld { wert: None, .. }, 1) => {
                return Err(absage(format!(
                    "Das Feld {feld} laesst sich nicht entfernen"
                )));
            }
            _ => wende_an(wert, &pfad[1..], operation).map_err(absage)?,
        }
    }
    for (name, wert) in kopf {
        kopffeld_setzen(project, name, wert).map_err(absage)?;
    }
    Ok(())
}

/// Übersetzt das Kopffeld eines Pfads einmal in JSON — für [`lies`].
pub(super) fn kopf_vorbereiten(
    project: &Project,
    kopf: &mut BTreeMap<&'static str, Value>,
    pfad: &[Glied],
) {
    if let Some(feld) = kopffeld_von(pfad)
        && !kopf.contains_key(feld)
        && let Ok(wert) = kopffeld_lesen(project, feld)
    {
        kopf.insert(feld, wert);
    }
}

/// Liest den Wert am Pfad — für die Vorbedingung eines Schritts.
pub(super) fn lies<'a>(
    project: &'a Project,
    kopf: &'a BTreeMap<&'static str, Value>,
    pfad: &[Glied],
) -> Option<&'a Value> {
    match pfad.first() {
        Some(Glied::Schluessel(wurzel)) if wurzel == ERWEITERUNGEN => {
            let Some(Glied::Schluessel(schluessel)) = pfad.get(1) else {
                return None;
            };
            lies_im_wert(project.extensions.get(schluessel)?, &pfad[2..])
        }
        _ => lies_im_wert(kopf.get(kopffeld_von(pfad)?)?, &pfad[1..]),
    }
}

/// Ob die Liste am Pfad die Folge trägt: Die Einträge, die sie nennt und die da
/// sind, stehen in dieser Reihenfolge.
pub(super) fn traegt_folge(liste: Option<&Value>, kennungen: &[String]) -> bool {
    let Some(liste) = liste.and_then(Value::as_array) else {
        return false;
    };
    let genannt: HashSet<&str> = kennungen.iter().map(String::as_str).collect();
    let da: Vec<&str> = liste
        .iter()
        .filter_map(kennung_von)
        .filter(|k| genannt.contains(k))
        .collect();
    let da_menge: HashSet<&str> = da.iter().copied().collect();
    let soll: Vec<&str> = kennungen
        .iter()
        .map(String::as_str)
        .filter(|k| da_menge.contains(k))
        .collect();
    da == soll
}

pub(super) fn wort(pfad: &[Glied]) -> String {
    let schluessel = |i: usize| match pfad.get(i) {
        Some(Glied::Schluessel(k)) => Some(k.as_str()),
        _ => None,
    };
    match schluessel(0) {
        Some(ERWEITERUNGEN) => match (schluessel(1), schluessel(2)) {
            (Some("seqPatternBank"), _) => "Musterbank".into(),
            (Some("seqArbeitsplatz"), Some("musterbank")) => "Musterbank".into(),
            (Some("seqArbeitsplatz"), _) => "Sequenzerklang".into(),
            (Some("variantRatings"), _) => "Musterbewertung".into(),
            (Some("variantFamily"), _) => "Variantenfamilie".into(),
            (Some("patternSounds"), _) => "Klangbindung".into(),
            (Some("seqRoles"), _) => "Spurrolle".into(),
            (Some("reviewRounds"), _) => "Reviewrunden".into(),
            (Some("favoriteProtection"), _) => "Favoritenschutz".into(),
            (Some("variantOf"), _) => "Variantenherkunft".into(),
            (Some("seqVersion"), _) => "Versionsherkunft".into(),
            (Some(musterklang::SCHLUESSEL), _) => "Klang des Musters".into(),
            (Some(geraete::SCHLUESSEL), _) => "Geräteliste".into(),
            (Some(anderer), _) => format!("Erweiterung „{anderer}“"),
            (None, _) => "Erweiterungen".into(),
        },
        Some(feld) => super::feld_wort(feld).to_string(),
        None => "Projekt".into(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use serde_json::json;

    fn wege(alt: &Value, neu: &Value) -> (Vec<EditOperation>, Vec<EditOperation>) {
        let (mut hin, mut zurueck) = (Vec::new(), Vec::new());
        let mut pfad = vec![Glied::Schluessel("x".into())];
        zerlege(&mut pfad, Some(alt), Some(neu), &mut hin, &mut zurueck);
        (hin, zurueck)
    }

    #[test]
    fn erweiterungen_bleiben_ganze_werte_nur_die_bank_hat_eintragsweise_schritte() {
        let alt = json!([{"id":"a","value":1,"keep":{"opaque":true}}]);
        let neu = json!([{"id":"a","value":2,"keep":{"opaque":true}}]);
        for key in [
            "unbekannt",
            "variantRatings",
            "seqArbeitsplatz",
            "seqPatternBank",
        ] {
            let mut path = vec![
                Glied::Schluessel("extensions".into()),
                Glied::Schluessel(key.into()),
            ];
            let (mut forward, mut backward) = (Vec::new(), Vec::new());
            zerlege(
                &mut path,
                Some(&alt),
                Some(&neu),
                &mut forward,
                &mut backward,
            );
            assert_eq!((forward.len(), backward.len()), (1, 1));
            let (expected_path, before, after) = if key == "seqPatternBank" {
                path.push(Glied::Kennung("a".into()));
                (path, alt[0].clone(), neu[0].clone())
            } else {
                (path, alt.clone(), neu.clone())
            };
            assert_eq!(
                forward[0],
                EditOperation::Feld {
                    pfad: expected_path.clone(),
                    wert: Some(after)
                }
            );
            assert_eq!(
                backward[0],
                EditOperation::Feld {
                    pfad: expected_path,
                    wert: Some(before)
                }
            );
        }
    }

    /// Ein Reglerzug nennt das Blatt einer Spur in einem Muster, eine Geräteänderung das Feld
    /// eines Geräts — nicht den Teilbaum. Kontrolle: Unter einem fremden Schlüssel bleibt derselbe
    /// Unterschied ein ganzer Wert.
    #[test]
    fn geraeteteilbaeume_gehen_bis_zur_geraetespur() {
        let klang = |wert: f64| {
            json!({"version":1,"muster":{"m1":{"geraete":{"g":{
                "preset":{"kennung":"a","geaendert":false},
                "spuren":{"s":{"werte":{"x":wert,"y":1.0},"pegelDb":-6.0},"t":{"werte":{"x":9.0}}}}}}}})
        };
        let liste = |geaendert: bool| json!({"version":1,"liste":[{"id":"g","preset":{"kennung":"a","geaendert":geaendert}},{"id":"h"}]});
        let glieder = |schluessel: &str, alt: Value, neu: Value| {
            let mut pfad = vec![
                Glied::Schluessel("extensions".into()),
                Glied::Schluessel(schluessel.into()),
            ];
            let (mut hin, mut zurueck) = (Vec::new(), Vec::new());
            zerlege(&mut pfad, Some(&alt), Some(&neu), &mut hin, &mut zurueck);
            assert_eq!((hin.len(), zurueck.len()), (1, 1), "{schluessel}");
            let EditOperation::Feld { pfad, wert } = hin.remove(0) else {
                panic!("ein Feld");
            };
            (pfad, wert.expect("ein Wert"))
        };
        let (pfad, wert) = glieder("musterKlang", klang(1.0), klang(2.0));
        assert_eq!(pfad.len(), GERAETE_TIEFE_MAX);
        assert_eq!(pfad.last(), Some(&Glied::Schluessel("s".into())));
        assert_eq!(wert, json!({"werte":{"x":2.0,"y":1.0},"pegelDb":-6.0}));
        assert_eq!(wort(&pfad), "Klang des Musters");
        let (pfad, wert) = glieder("beatgeraete", liste(false), liste(true));
        assert!(pfad.contains(&Glied::Kennung("g".into())), "{pfad:?}");
        assert_eq!(wert, json!(true));
        assert_eq!(wort(&pfad), "Geräteliste");
        let (pfad, wert) = glieder("fremd", klang(1.0), klang(2.0));
        assert_eq!((pfad.len(), wert), (2, klang(2.0)));
    }

    /// Spielt Operationen auf einem Wert nach (der Pfad beginnt bei diesem Wert).
    fn spiele(start: &Value, ops: &[EditOperation]) -> Value {
        let mut wert = start.clone();
        for op in ops {
            let pfad = pfad_von(op).unwrap();
            match op {
                EditOperation::Feld { wert: neu, .. } if pfad.len() == 1 => {
                    wert = neu.clone().unwrap_or(Value::Null);
                }
                _ => wende_an(&mut wert, &pfad[1..], op).unwrap(),
            }
        }
        wert
    }

    /// Eine Kennungsliste: Anhängen, Ändern und Entfernen gehen je Eintrag, und beide
    /// Richtungen treffen ihren Stand samt Reihenfolge — auch ein Eintrag aus der
    /// Mitte kommt beim Zurücknehmen an seine Stelle zurück.
    #[test]
    fn kennungsliste_hin_und_zurueck_exakt_samt_reihenfolge() {
        let alt = json!([{"id":"a","v":1},{"id":"b","v":2},{"id":"c","v":3}]);
        for neu in [
            json!([{"id":"a","v":1},{"id":"b","v":2},{"id":"c","v":3},{"id":"d","v":4}]),
            json!([{"id":"a","v":1},{"id":"c","v":3}]),
            json!([{"id":"a","v":1},{"id":"b","v":9},{"id":"c","v":3}]),
            json!([{"id":"c","v":3},{"id":"a","v":1},{"id":"b","v":2}]),
            json!([{"id":"d","v":4},{"id":"b","v":2}]),
            json!([]),
        ] {
            let (hin, zurueck) = wege(&alt, &neu);
            assert_eq!(spiele(&alt, &hin), neu, "hin {neu}");
            assert_eq!(spiele(&neu, &zurueck), alt, "zurueck {neu}");
        }
        // Nur angehängt: keine Folge, ein Eintrag — der Schritt ist so gross wie er.
        let (hin, zurueck) = wege(
            &alt,
            &json!([{"id":"a","v":1},{"id":"b","v":2},{"id":"c","v":3},{"id":"d","v":4}]),
        );
        assert_eq!((hin.len(), zurueck.len()), (1, 1));
        assert!(matches!(&hin[0], EditOperation::Feld { pfad, .. } if pfad.len() == 2));
        // Ein Feld eines Eintrags: nur dieses Feld, keine Folge.
        let (hin, _) = wege(
            &alt,
            &json!([{"id":"a","v":1},{"id":"b","v":9},{"id":"c","v":3}]),
        );
        assert_eq!(hin.len(), 1);
        assert!(matches!(&hin[0], EditOperation::Feld { pfad, .. } if pfad.len() == 3));
    }

    /// Ein Objekt je Schlüssel, ein fehlender Schlüssel ist kein `null`, und eine
    /// Liste ohne Kennungen bleibt ein Wert.
    #[test]
    fn objekte_je_schluessel_und_listen_ohne_kennung_ganz() {
        let alt = json!({"a":1,"b":{"c":[1,2]},"n":null});
        let neu = json!({"a":1,"b":{"c":[1,3]},"z":0});
        let (hin, zurueck) = wege(&alt, &neu);
        assert_eq!(spiele(&alt, &hin), neu);
        assert_eq!(spiele(&neu, &zurueck), alt);
        assert!(hin.iter().any(|op| matches!(
            op,
            EditOperation::Feld { pfad, wert: None } if pfad.last() == Some(&Glied::Schluessel("n".into()))
        )));
        // Doppelte Kennungen sind keine Kennungsliste: die Liste geht ganz.
        let (hin, _) = wege(
            &json!({"l":[{"id":"a","v":0}]}),
            &json!({"l":[{"id":"a","v":1},{"id":"a","v":2}]}),
        );
        assert!(matches!(&hin[0], EditOperation::Feld { pfad, .. } if pfad.len() == 2));
    }

    /// Ab [`PFAD_TIEFE_MAX`] Gliedern ist ein Wert ganz — und Zahlen sind gleich, wenn
    /// sie denselben Wert haben (`1` und `1.0`).
    #[test]
    fn tiefe_ist_begrenzt_und_zahlen_zaehlen_nach_wert() {
        let alt = json!({"a":{"b":{"c":{"d":1}}}});
        let neu = json!({"a":{"b":{"c":{"d":2}}}});
        let (hin, _) = wege(&alt, &neu);
        let EditOperation::Feld { pfad, .. } = &hin[0] else {
            panic!("ein Feld");
        };
        assert_eq!(pfad.len(), PFAD_TIEFE_MAX);
        let (hin, zurueck) = wege(&json!({"a":1.0}), &json!({"a":1}));
        assert!(hin.is_empty() && zurueck.is_empty());
    }

    /// Eine Folge ordnet nur, was sie nennt — ein fremder Eintrag bleibt an seiner Stelle.
    #[test]
    fn folge_laesst_fremde_eintraege_an_ihrer_stelle() {
        let mut liste = vec![
            json!({"id":"b"}),
            json!({"id":"fremd"}),
            json!({"id":"a"}),
            json!({"id":"c"}),
        ];
        let folge = ["a".to_string(), "b".into(), "c".into()];
        ordne(&mut liste, &folge);
        let ids: Vec<_> = liste.iter().filter_map(kennung_von).collect();
        assert_eq!(ids, ["a", "fremd", "b", "c"]);
        assert!(traegt_folge(Some(&Value::Array(liste.clone())), &folge));
        assert!(!traegt_folge(
            Some(&Value::Array(liste)),
            &["b".into(), "a".into(), "c".into()]
        ));
    }
}
