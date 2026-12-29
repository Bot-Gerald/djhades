//! `standHolen` an `PUT /projekt?…&format=bearbeitung`: Ein Moment, den man eben gehört hat, kommt ganz zurück.
//!
//! Was nur die Oberfläche weiß, schickt sie mit. `vorMs` steht nur im Satz des Verlaufs.
//!
//! Ein Schreiben, ein Schritt. Der Folger zieht Klang, Mischung und Plan nach wie bei einem Zurück, und das Stück läuft
//! weiter.

use super::*;
use crate::audio::{
    effekt_live_kennung, pruefe_effektfolge_echozeit as pruefe_echozeit, setze_effekt_live_wert,
};
use crate::projekt::geraete::{self, Absage};
use crate::projekt::{mustertempo, seq_freeze, seqmix};
use crate::server::effektfolgen::gespeicherte_livewerte;
use crate::server::ws::spielwahl::zustand_mut;

pub(super) const TAT: &str = "standHolen";

/// Pegel, EQ, Filter und Effektregler einer Spur. Sie sichert sonst nur das ganze Dokument; hier gibt es sie als Wert.
const KANALWERT: &str = "kanalWert";

const FORM: &str = "standHolen braucht nummer (die editRevision von damals) und wahlweise vorMs (Millisekunden), werte (eine Liste aus geraetWerte, seqMix und kanalWert), muster (Kennung) und kette (true oder false)";

struct Wunsch {
    nummer: u64,
    vor_ms: Option<u64>,
    werte: Vec<serde_json::Value>,
    muster: Option<ObjectId>,
    kette: Option<bool>,
}

fn wunsch(wert: &serde_json::Value) -> Option<Wunsch> {
    use serde_json::Value;
    let feld = |name: &str| wert.get(name).filter(|v| !v.is_null());
    let werte = match feld("werte") {
        None => Vec::new(),
        Some(liste) => liste.as_array()?.clone(),
    };
    let erlaubt = |tat: &Value| {
        let name = tat.get("tat").and_then(Value::as_str);
        matches!(name, Some("geraetWerte" | seqmix::tat::TAT | KANALWERT))
    };
    Some(Wunsch {
        nummer: feld("nummer")?.as_u64()?,
        vor_ms: match feld("vorMs") {
            None => None,
            Some(ms) => Some(ms.as_u64()?),
        },
        werte: werte.iter().all(erlaubt).then_some(werte)?,
        muster: match feld("muster") {
            None => None,
            Some(id) => Some(ObjectId(id.as_str()?.to_string())),
        },
        kette: match feld("kette") {
            None => None,
            Some(an) => Some(an.as_bool()?),
        },
    })
}

/// Legt auf den zurückgerechneten Stand, was nur die Oberfläche wusste.
fn ergaenzen(mut projekt: Project, w: &Wunsch) -> Result<Project, String> {
    let presets = crate::server::beatgeraete::presets::ordner();
    for tat in &w.werte {
        if tat["tat"] == KANALWERT {
            kanalwert(&mut projekt, tat)?;
            continue;
        }
        let tat = geraet_taten::mit_eigenem_preset(&presets, &projekt, tat)?;
        projekt = match geraete::tat_auf(projekt.clone(), &tat, 0) {
            Ok((neu, _)) => neu,
            Err(Absage::Nicht(satz)) if satz == seqmix::tat::OHNE_WIRKUNG => projekt,
            Err(absage) => return Err(absage.satz().to_string()),
        };
    }
    if w.muster.is_none() && w.kette.is_none() {
        return Ok(projekt);
    }
    let zustand = zustand_mut(&mut projekt, None).ok_or("Das Stück hat keinen Sequenzer")?;
    if let Some(muster) = &w.muster {
        if !zustand.pattern_ids.contains(muster) {
            return Err("Das Muster von damals gibt es nicht mehr".into());
        }
        zustand.selected_pattern_id = muster.clone();
        zustand.playing_pattern_id = muster.clone();
    }
    if let Some(kette) = w.kette {
        zustand.chain_enabled = kette && !zustand.chain.is_empty();
    }
    Ok(projekt)
}

/// `{"tat":"kanalWert","spur":…,"pegelDb":…,"eq":{"tief":…,"mitte":…,"hoch":…},"filter":…,"effekt":…,"regler":{…},
/// "fahrtenAus":[…]}`. Ob die Zahlen des Kanals in ihren Bereich passen, sagt danach die Prüfung des ganzen Dokuments.
///
/// `Project::validate` darf das nicht sagen.
fn kanalwert(projekt: &mut Project, wert: &serde_json::Value) -> Result<(), String> {
    let zahl = |w: &serde_json::Value| {
        w.as_f64()
            .ok_or("Ein Reglerwert von damals ist keine Zahl".to_string())
    };
    let text = |feld: &str| wert.get(feld).and_then(serde_json::Value::as_str);
    let bpm = projekt
        .global_sequencer
        .as_ref()
        .filter(|s| {
            s.track_ids
                .iter()
                .any(|t| Some(t.0.as_str()) == text("spur"))
        })
        .and_then(|s| mustertempo::folge(projekt, &s.state).ok());
    let kanal = text("spur")
        .and_then(|id| projekt.tracks.iter_mut().find(|t| t.id.0 == id))
        .map(|t| &mut t.channel)
        .ok_or("Eine Spur von damals gibt es nicht mehr")?;
    for (band, name) in kanal.eq.iter_mut().zip(["tief", "mitte", "hoch"]) {
        if let Some(w) = wert["eq"].get(name) {
            *band = zahl(w)?;
        }
    }
    if let Some(w) = wert.get("filter") {
        kanal.filter.position = zahl(w)?;
    }
    if let Some(w) = wert.get("pegelDb") {
        kanal.gain_db = zahl(w)?;
    }
    let Some(regler) = wert.get("regler").and_then(serde_json::Value::as_object) else {
        return Ok(());
    };
    let effekt = text("effekt")
        .and_then(|id| kanal.effects.iter_mut().find(|e| e.id.0 == id))
        .ok_or("Einen Effekt von damals gibt es nicht mehr")?;
    for (name, w) in regler {
        let kennung =
            effekt_live_kennung(name).ok_or_else(|| format!("{name} ist kein Effektregler"))?;
        setze_effekt_live_wert(effekt, kennung, zahl(w)?)?;
    }
    let dieser = std::slice::from_ref(&*effekt);
    let _ = gespeicherte_livewerte(dieser)?;
    if regler.contains_key("beats")
        && let Some(bpm) = bpm
    {
        pruefe_echozeit(dieser, bpm)?;
    }
    let aus = wert["fahrtenAus"].as_array().into_iter().flatten();
    for id in aus.filter_map(serde_json::Value::as_str) {
        let bahn = projekt.automation.iter_mut().find(|b| {
            b.id.0 == id
                && Some(b.target_id.0.as_str()) == text("spur")
                && b.effect_id.as_ref().map(|e| e.0.as_str()) == text("effekt")
                && regler.contains_key(&b.parameter)
        });
        if let Some(bahn) = bahn {
            bahn.enabled = false;
        }
    }
    Ok(())
}

fn titel(vor_ms: Option<u64>) -> String {
    let Some(ms) = vor_ms else {
        return "So war es".into();
    };
    let s = ms.saturating_add(500) / 1000;
    format!("So war es vor {}:{:02}", s / 60, s % 60)
}

pub(super) fn sichern(
    ordner: &Path,
    name: &str,
    wert: &serde_json::Value,
    erwartet: &str,
    sitzung: Option<u32>,
) -> Response {
    let Some(w) = wunsch(wert) else {
        return (StatusCode::BAD_REQUEST, FORM).into_response();
    };
    let beginn = std::time::Instant::now();
    let Some(ziel) = datei_in(ordner, name) else {
        return nichts();
    };
    let nicht_ladbar = |grund: String| {
        (
            platten_status(&grund, StatusCode::UNPROCESSABLE_ENTITY),
            format!("Projekt nicht kanonisch ladbar: {grund}"),
        )
            .into_response()
    };
    let nicht_zurueck = |grund: &str| {
        bearbeitung_absage(&bearbeitung::EditError {
            code: bearbeitung::EditErrorCode::NotApplicable,
            message: format!("Dieser Takt lässt sich nicht zurückholen: {grund}"),
            expected_revision: None,
            current_revision: None,
        })
    };
    // Lesen, Rechnen und Schreiben unter einem Schloss, wie bei Zurück und Vor.
    let schloss = schloss_fuer(&ziel);
    let wache = schloss.lock().unwrap_or_else(|e| e.into_inner());
    let prozess_schloss = match ablage::acquire_project_lock(&ziel) {
        Ok(schloss) => schloss,
        Err(grund) => return nicht_ladbar(grund),
    };
    let stand = match lies_gesperrt(&ziel) {
        Ok(Some(stand)) => stand,
        Ok(None) => return nichts(),
        Err(grund) => return nicht_ladbar(grund),
    };
    if stand.revision != erwartet {
        return wahl_tat::konflikt_ohne_inhalt(Some(&stand.revision));
    }
    let vorher: &Project = &stand.modell;
    let (damals, schritte) = match bearbeitung::stand_zu(name, w.nummer, vorher) {
        Ok(gerechnet) => gerechnet,
        Err(fehler) => {
            info!(name, grund = %fehler.message, "Stand von damals nicht geholt");
            return bearbeitung_absage(&fehler);
        }
    };
    let mut projekt = match ergaenzen(damals, &w) {
        Ok(projekt) => projekt,
        Err(grund) => return nicht_zurueck(&grund),
    };
    projekt.edit_revision = vorher.edit_revision;
    let geaendert = projekt != *vorher;
    let titel = titel(w.vor_ms);
    let mut revision = stand.revision.clone();
    if geaendert {
        // Ein eingefrorenes Muster schützt seine Teile auch hier.
        if seq_freeze::hat_freeze(&projekt)
            && let Err(grund) = seq_freeze::schreiben_erlaubt(vorher, &projekt)
        {
            return nicht_zurueck(&grund);
        }
        if let Err(grund) = projekt.validate() {
            warn!(name, %grund, "Stand von damals waere ungueltig");
            return nicht_zurueck("daraus würde kein gültiges Stück");
        }
        projekt.edit_revision = vorher.edit_revision.saturating_add(1);
        revision = match schreibe_kanonisch_gesperrt(ordner, name, &ziel, &projekt, Some(&stand)) {
            Ok(revision) => revision,
            Err(SchreibFehler::Konflikt { revision, .. }) => {
                return wahl_tat::konflikt_ohne_inhalt(revision.as_deref());
            }
            Err(SchreibFehler::Variante(write)) => return favoriten::response(*write, sitzung),
            Err(SchreibFehler::NameVerboten) => return nichts(),
            Err(SchreibFehler::Platte(grund)) => {
                error!(name, %grund, "Stand von damals nicht geschrieben");
                return (
                    platten_status(&grund, StatusCode::INTERNAL_SERVER_ERROR),
                    grund,
                )
                    .into_response();
            }
        };
    }
    drop(prozess_schloss);
    drop(wache);
    let wort = if geaendert {
        let gemerkt =
            bearbeitung::merke_geholten_stand(name, sitzung, vorher, &projekt, &revision, &titel);
        melde_geschrieben(name, "kanonisch", &revision, sitzung);
        match gemerkt {
            bearbeitung::Recorded::Gemerkt(_) => "gemerkt",
            bearbeitung::Recorded::Nichts(_) => "nichts",
            bearbeitung::Recorded::Unbekannt { .. } => "unbekannt",
            bearbeitung::Recorded::ZuGross(_) => "zuGross",
        }
    } else {
        "nichts"
    };
    info!(
        name,
        nummer = w.nummer,
        schritte,
        werte = w.werte.len(),
        wort,
        %revision,
        gesamt_ms = u64::try_from(beginn.elapsed().as_millis()).unwrap_or(u64::MAX),
        "Stand von damals geholt"
    );
    let edit_revision = projekt.edit_revision;
    // `save_locked` gleicht die Schemaversion beim Schreiben an den Inhalt an; die Änderung nennt, was in der Datei steht.
    projekt.schema_version = projekt.noetige_schema_version();
    let mut rumpf = bearbeitung_stand(&bearbeitung::stats(name, sitzung));
    rumpf["tat"] = serde_json::json!(TAT);
    rumpf["revision"] = serde_json::json!(revision);
    rumpf["editRevision"] = serde_json::json!(edit_revision);
    rumpf["schritt"] = serde_json::json!(geaendert.then_some(titel));
    rumpf["schritte"] = serde_json::json!(schritte);
    rumpf["bearbeitung"] = serde_json::json!(wort);
    let rumpf = verlauf::quittung(&rumpf, vorher, &projekt, erwartet, &revision);
    mit_edit_revision(json_bearbeitung(rumpf, &revision), edit_revision)
}

#[cfg(test)]
#[path = "stand_tat_tests.rs"]
mod tests;
