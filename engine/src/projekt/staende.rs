//! Frühere Stände: Bevor ein Lauf der Engine eine Projektdatei zum ersten Mal ersetzt, hebt er auf, was darin steht.
//!
//! Rückgängig gehört der Sitzung und ist nach einem Neustart leer; `.previous` ist genau einen Griff alt.
//!
//! Ein zweiter Name, keine zweite Datei. Der Stand liegt unter `staende/<Name>/<Schreibzeit in ms>.projekt.json` neben den
//! Projekten und ist ein fester Verweis auf die Hauptdatei: Sie wird immer getauscht und nie an Ort und Stelle beschrieben,
//! ihr alter Inhalt lebt unter dem neuen Namen weiter. Wo ein Datenträger keine Verweise kennt, wird kopiert.

use std::collections::HashSet;
use std::fs;
use std::path::{Path, PathBuf};
use std::sync::{Mutex, OnceLock};
use std::time::UNIX_EPOCH;

/// Der Unterordner neben den Projekten. Die Projektliste liest nur Dateien direkt in ihrem Ordner.
const ORDNER: &str = "staende";
const ENDUNG: &str = ".projekt.json";
/// So viele Stände behält ein Projekt.
const JE_PROJEKT: usize = 4;
/// So viel dürfen alle Stände zusammen wiegen.
const SUMME_MAX: u64 = 500 * 1024 * 1024;

/// Ein Stand, wie ihn die Liste nennt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
pub struct Stand {
    pub zeit_ms: u64,
    pub bytes: u64,
}

/// Der Ordner der Stände dieses Projekts. `None`: Der Pfad ist keine Projektdatei.
fn ordner_von(hauptdatei: &Path) -> Option<PathBuf> {
    let name = hauptdatei.file_name()?.to_str()?.strip_suffix(ENDUNG)?;
    Some(hauptdatei.parent()?.join(ORDNER).join(name))
}

fn datei(ordner: &Path, zeit_ms: u64) -> PathBuf {
    ordner.join(format!("{zeit_ms}{ENDUNG}"))
}

/// Die Stände in einem Ordner, der neueste zuerst. Was nicht wie ein Stand heißt, gehört nicht dazu.
fn im_ordner(ordner: &Path) -> Vec<Stand> {
    let Ok(eintraege) = fs::read_dir(ordner) else {
        return Vec::new();
    };
    let mut staende: Vec<Stand> = eintraege
        .flatten()
        .filter_map(|e| {
            let zeit_ms = e.file_name().to_str()?.strip_suffix(ENDUNG)?.parse().ok()?;
            let angaben = e.metadata().ok()?;
            angaben.is_file().then_some(Stand {
                zeit_ms,
                bytes: angaben.len(),
            })
        })
        .collect();
    staende.sort_unstable_by_key(|s| std::cmp::Reverse(s.zeit_ms));
    staende
}

/// Die Stände eines Projekts, der neueste zuerst.
pub fn liste(hauptdatei: &Path) -> Vec<Stand> {
    ordner_von(hauptdatei).map_or_else(Vec::new, |ordner| im_ordner(&ordner))
}

/// Die Datei eines Stands, wenn es ihn gibt.
pub fn pfad(hauptdatei: &Path, zeit_ms: u64) -> Option<PathBuf> {
    let pfad = datei(&ordner_von(hauptdatei)?, zeit_ms);
    pfad.is_file().then_some(pfad)
}

/// Hebt auf, was die Hauptdatei gerade trägt — beim ersten Mal in diesem Lauf. Gerufen unter dem Projektschloss, direkt
/// bevor sie ersetzt wird. Ein Projekt, das dieser Lauf erst anlegt (`neu`), hat noch nichts Früheres.
pub(super) fn merken(hauptdatei: &Path, neu: bool) {
    static GESEHEN: OnceLock<Mutex<HashSet<PathBuf>>> = OnceLock::new();
    let zum_ersten_mal = GESEHEN
        .get_or_init(Mutex::default)
        .lock()
        .unwrap_or_else(|gift| gift.into_inner())
        .insert(hauptdatei.to_path_buf());
    if neu || !zum_ersten_mal {
        return;
    }
    if let Err(grund) = aufheben(hauptdatei) {
        tracing::warn!(datei = %hauptdatei.display(), %grund, "Frueherer Stand nicht aufgehoben - das Sichern geht weiter");
    }
}

fn aufheben(hauptdatei: &Path) -> Result<(), String> {
    let ordner = ordner_von(hauptdatei).ok_or("keine Projektdatei")?;
    let geschrieben = fs::metadata(hauptdatei)
        .and_then(|angaben| angaben.modified())
        .map_err(|e| e.to_string())?
        .duration_since(UNIX_EPOCH)
        .map_err(|e| e.to_string())?;
    let zeit_ms = u64::try_from(geschrieben.as_millis()).map_err(|e| e.to_string())?;
    let ziel = datei(&ordner, zeit_ms);
    if ziel.exists() {
        return Ok(());
    }
    fs::create_dir_all(&ordner).map_err(|e| e.to_string())?;
    if fs::hard_link(hauptdatei, &ziel).is_err() {
        // Über einen vorläufigen Namen: Eine abgebrochene Kopie ist kein Stand.
        let vorlaeufig = ordner.join(format!("{zeit_ms}.tmp"));
        let kopiert =
            fs::copy(hauptdatei, &vorlaeufig).and_then(|_| fs::rename(&vorlaeufig, &ziel));
        if let Err(e) = kopiert {
            let _ = fs::remove_file(&vorlaeufig);
            return Err(e.to_string());
        }
    }
    begrenzen(&ordner, &ziel, JE_PROJEKT, SUMME_MAX);
    Ok(())
}

/// Hält beide Grenzen ein, der älteste Stand zuerst. `eben` ist der gerade aufgehobene und bleibt in jedem Fall.
fn begrenzen(ordner: &Path, eben: &Path, je_projekt: usize, summe_max: u64) {
    let weg = |pfad: &Path| pfad != eben && fs::remove_file(pfad).is_ok();
    for alt in im_ordner(ordner).iter().skip(je_projekt) {
        weg(&datei(ordner, alt.zeit_ms));
    }
    let Some(projekte) = ordner.parent().and_then(|wurzel| fs::read_dir(wurzel).ok()) else {
        return;
    };
    let mut alle: Vec<(u64, u64, PathBuf)> = projekte
        .flatten()
        .flat_map(|e| {
            let ordner = e.path();
            im_ordner(&ordner)
                .into_iter()
                .map(move |s| (s.zeit_ms, s.bytes, datei(&ordner, s.zeit_ms)))
        })
        .collect();
    alle.sort_unstable();
    let mut summe: u64 = alle.iter().map(|(_, bytes, _)| bytes).sum();
    for (_, bytes, pfad) in &alle {
        if summe <= summe_max {
            break;
        }
        if weg(pfad) {
            summe -= bytes;
            // Nur ein leerer Ordner lässt sich so entfernen.
            let _ = pfad.parent().map(fs::remove_dir);
        }
    }
}

/// Das Projekt wandert in den Papierkorb: Seine Stände ziehen mit, nach `ziel`. Geht das nicht, sind sie weg: Unter
/// diesem Namen gehörten sie sonst dem nächsten Stück, das so heißt.
pub fn weglegen(hauptdatei: &Path, ziel: &Path) {
    if let Some(ordner) = ordner_von(hauptdatei)
        && ordner.exists()
        && fs::rename(&ordner, ziel).is_err()
    {
        leeren(&ordner);
    }
}

/// Der Weg zurück. Liegen unter dem Namen schon Stände, bleiben die geholten im Papierkorb.
pub fn zuruecklegen(von: &Path, hauptdatei: &Path) {
    let Some(ziel) = ordner_von(hauptdatei) else {
        return;
    };
    if von.exists() && !ziel.exists() {
        let _ = ziel.parent().map(fs::create_dir_all);
        let _ = fs::rename(von, &ziel);
    }
}

/// Entfernt aus einem Ordner nur, was ein Stand ist, und dann den leeren Ordner.
pub fn leeren(ordner: &Path) {
    for stand in im_ordner(ordner) {
        let _ = fs::remove_file(datei(ordner, stand.zeit_ms));
    }
    let _ = fs::remove_dir(ordner);
}

/// Wie viele Byte die Stände in einem Ordner wiegen.
pub fn gewicht(ordner: &Path) -> u64 {
    im_ordner(ordner).iter().map(|stand| stand.bytes).sum()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::ablage::{load, save_locked};
    use crate::projekt::{ObjectId, Project};

    /// Eine Datei, wie sie ein früherer Lauf hinterlassen hat: nicht über `save_locked`, denn das zählte schon als dieser.
    fn aus_dem_vorigen_lauf(pfad: &Path, name: &str) -> Project {
        let projekt = Project::with_id(ObjectId(format!("test:{name}")), name.into());
        fs::write(pfad, serde_json::to_string(&projekt).unwrap()).unwrap();
        projekt
    }

    #[test]
    fn der_stand_von_frueher_bleibt_ueber_viele_griffe() {
        let o = crate::testordner::Testordner::neu("staende-gestern");
        let pfad_haupt = o.join("Stueck.projekt.json");
        let gestern = aus_dem_vorigen_lauf(&pfad_haupt, "Gestern");
        assert!(liste(&pfad_haupt).is_empty(), "noch kein Schreiben");
        let mut heute = gestern.clone();
        for griff in 1..=5 {
            heute.edit_revision = griff;
            save_locked(&pfad_haupt, &heute).unwrap();
        }
        let staende = liste(&pfad_haupt);
        assert_eq!(staende.len(), 1, "{staende:?}");
        let stand = pfad(&pfad_haupt, staende[0].zeit_ms).expect("die Datei");
        assert_eq!(load(&stand, "x").unwrap().project, gestern);
        let vorher = crate::projekt::ablage::previous_path(&pfad_haupt);
        assert_eq!(load(&vorher, "x").unwrap().project.edit_revision, 4);
        assert_eq!(load(&pfad_haupt, "x").unwrap().project, heute);
        assert_eq!(pfad(&pfad_haupt, 1), None, "ein Stand, den es nicht gibt");

        // In den Papierkorb und zurück.
        let korb = o.join("korb");
        weglegen(&pfad_haupt, &korb);
        assert!(liste(&pfad_haupt).is_empty());
        assert!(pfad_haupt.is_file(), "das Projekt selbst bleibt");
        assert_eq!(gewicht(&korb), staende[0].bytes);
        zuruecklegen(&korb, &pfad_haupt);
        assert_eq!(liste(&pfad_haupt), staende);
        leeren(&ordner_von(&pfad_haupt).unwrap());
        assert!(liste(&pfad_haupt).is_empty());
    }

    /// Ein Projekt, das dieser Lauf erst anlegt, hat keinen früheren Stand.
    #[test]
    fn ein_neues_projekt_hebt_nichts_auf() {
        let o = crate::testordner::Testordner::neu("staende-neu");
        let pfad = o.join("Neu.projekt.json");
        let projekt = Project::with_id(ObjectId("test:neu".into()), "Neu".into());
        save_locked(&pfad, &projekt).unwrap();
        save_locked(&pfad, &projekt).unwrap();
        assert!(liste(&pfad).is_empty());
        assert!(!o.join(ORDNER).exists());
    }

    /// Je Projekt vier, zusammen die Summe, der älteste zuerst — auch der eines anderen Projekts. Der eben aufgehobene
    /// bleibt, selbst wenn er der älteste ist.
    #[test]
    fn die_grenzen_nehmen_den_aeltesten() {
        let o = crate::testordner::Testordner::neu("staende-grenzen");
        let (a, b) = (o.join("a"), o.join("b"));
        let zeiten =
            |ordner: &Path| -> Vec<u64> { im_ordner(ordner).iter().map(|s| s.zeit_ms).collect() };
        for (ordner, alle) in [
            (&a, [10u64, 20, 30, 40, 50, 60]),
            (&b, [5, 15, 25, 35, 45, 55]),
        ] {
            fs::create_dir_all(ordner).unwrap();
            for zeit in alle {
                fs::write(datei(ordner, zeit), [0u8; 100]).unwrap();
            }
        }
        fs::write(a.join("notiz.txt"), "gehört ihm").unwrap();
        begrenzen(&a, &datei(&a, 60), 4, u64::MAX);
        assert_eq!(zeiten(&a), [60, 50, 40, 30]);
        assert_eq!(zeiten(&b), [55, 45, 35, 25, 15, 5], "b war nicht dran");
        begrenzen(&b, &datei(&b, 5), 6, 600);
        assert_eq!(zeiten(&b), [55, 45, 5], "der eben aufgehobene bleibt");
        assert_eq!(zeiten(&a), [60, 50, 40]);
        assert!(a.join("notiz.txt").is_file(), "Fremdes bleibt liegen");
    }
}
