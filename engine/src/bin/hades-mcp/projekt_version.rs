//! Hörbare Versionen behalten die Notenquelle des bestätigten Plans.

use crate::{Dienst, mustertempo, text_von, url_kodieren, werkzeug_fehler};
use serde_json::{Value, json};

fn zustand<'a>(p: &'a mut Value, deck: &str) -> Option<&'a mut Value> {
    if deck == "global" {
        return p.pointer_mut("/globalSequencer/state");
    }
    let index = crate::ws::deck_index(deck)?;
    p["decks"]
        .as_array_mut()?
        .iter_mut()
        .find(|d| d["address"].as_u64() == Some(index as u64))?
        .get_mut("sequencer")
}

fn version(kontext: &Value, erwartet: &str, ziel: &str, deck: &str) -> Result<Value, String> {
    if kontext["stabil"] != true || kontext["quelle"]["revision"].as_str() != Some(erwartet) {
        return Err("Projektkontext geändert; vor dem Sichern erneut lesen".into());
    }
    let bindung = &kontext["live"]["bindung"];
    let zeitlinie = bindung["aktiv"] == true && bindung["spielend"] == true;
    let raster = !zeitlinie && kontext["live"]["raster"]["laeuft"] == true;
    // Was die Engine trägt, gehört nur in die Version, wenn es aus diesem Projekt stammt.
    let fremd = !raster
        && kontext["quelle"]["projekt"]
            .as_str()
            .is_some_and(|name| crate::sequenzer_klang_merge::klang_fremd(kontext, name).is_some());
    let spielt = zeitlinie && !fremd;
    // Bei einer älteren gespielten Revision niemals die jüngeren Dateinoten unterschieben.
    let quelle = if spielt {
        &kontext["gespieltesProjekt"]
    } else if raster {
        &kontext["snapshot"]
    } else {
        &kontext["quellprojekt"]
    };
    if !quelle.is_object() {
        return Err("Die vollständige Notenquelle fehlt; keine Version geschrieben".into());
    }
    let mut p = if fremd {
        quelle.clone()
    } else {
        crate::sequenzer_klang_merge::klang_uebernehmen(
            quelle,
            &kontext["snapshot"],
            (deck != "global").then_some(deck),
        )?
    };
    if !spielt && !fremd {
        let mut snapshot = kontext["snapshot"].clone();
        let bpm = zustand(&mut snapshot, deck)
            .and_then(|s| s.get("tempoBpm"))
            .cloned();
        let eigene = zustand(&mut p, deck).cloned();
        let eigene = eigene.is_some_and(|z| mustertempo::traegt_tempi(&p, &z));
        if let Some(bpm) = bpm.filter(|_| !eigene) {
            zustand(&mut p, deck).ok_or("Tempoquelle fehlt")?["tempoBpm"] = bpm;
        }
    }
    if raster {
        let state = zustand(&mut p, deck).ok_or("Rasterquelle fehlt")?;
        if let Some(platz) = kontext["live"]["raster"]["klingt"]
            .as_u64()
            .and_then(|p| usize::try_from(p).ok())
        {
            let id = state["patternIds"]
                .get(platz)
                .cloned()
                .ok_or("Gespielter Rasterplatz fehlt")?;
            state["playingPatternId"] = id;
        }
        state["tempoBpm"] = kontext["live"]["raster"]["bpm"].clone();
    }
    p["name"] = json!(ziel);
    if !p["extensions"].is_object() {
        p["extensions"] = json!({});
    }
    p["extensions"]["seqVersion"] = json!({"quelle":kontext["quelle"],"gespielt":if fremd {&Value::Null} else {bindung},
        "raster":kontext["live"]["raster"],"klangRevision":kontext["live"]["klangRevision"],"adresse":deck});
    Ok(p)
}

/// Dieselbe additive Noten-Tupeldarstellung wie im UI-Client; keine unbekannten Felder verlieren.
pub(crate) fn rumpf(projekt: &Value) -> String {
    let normal = projekt.to_string();
    if normal.len() <= 2 * 1024 * 1024 {
        return normal;
    }
    let mut p = projekt.clone();
    let felder = [
        "id",
        "trackId",
        "start",
        "duration",
        "pitch",
        "velocity",
        "releaseVelocity",
        "mode",
        "ratchet",
        "originalStart",
    ];
    if let Some(muster) = p["patterns"].as_array_mut() {
        for muster in muster {
            if let Some(noten) = muster["notes"].as_array_mut() {
                for note in noten {
                    if !note.as_object().is_some_and(|n| {
                        n.len() == felder.len() && felder.iter().all(|f| n.contains_key(*f))
                    }) {
                        continue;
                    }
                    let werte = felder
                        .iter()
                        .map(|feld| {
                            let v = &note[*feld];
                            if ["start", "duration", "originalStart"].contains(feld)
                                && v.as_object().is_some_and(|o| {
                                    o.len() == 2
                                        && o.contains_key("tick")
                                        && o.contains_key("subTick")
                                })
                            {
                                json!([v["tick"], v["subTick"]])
                            } else {
                                v.clone()
                            }
                        })
                        .collect::<Vec<_>>();
                    *note = json!(werte);
                }
            }
        }
    }
    p.to_string()
}

impl Dienst {
    pub(crate) fn projekt_version_sichern(&self, args: &Value) -> Value {
        let projekt = text_von(args, "projekt").unwrap_or_default();
        let ziel = text_von(args, "ziel").unwrap_or_default();
        let erwartet = text_von(args, "erwartet").unwrap_or_default();
        let deck = text_von(args, "seqDeck").unwrap_or_else(|| "global".into());
        let absage = |satz: &str| werkzeug_fehler(satz, self.kopf(&projekt, None, "abgelehnt"));
        if !crate::name_taugt(&projekt)
            || !crate::name_taugt(&ziel)
            || erwartet.is_empty()
            || (deck != "global" && !crate::live::DECKS.contains(&deck.as_str()))
        {
            return absage(
                "Version sichern braucht projekt, neuen ziel-Namen, erwartet und eine gültige Adresse",
            );
        }
        let pfad = format!(
            "/seq-kontext?projekt={}&seqDeck={}&mitSnapshot=true",
            url_kodieren(&projekt),
            url_kodieren(&deck)
        );
        let antwort = match self.motor.hole(&pfad) {
            Ok(a) => a,
            Err(e) => return self.motor_fehler(&projekt, &e),
        };
        if antwort.status != 200 {
            return absage("Projektkontext nicht lesbar");
        }
        let kontext = antwort.wert();
        let mut dokument = match version(&kontext, &erwartet, &ziel, &deck) {
            Ok(p) => p,
            Err(e) => return absage(&e),
        };
        self.spurnamen_folgen(&kontext["quellprojekt"], &mut dokument);
        let pfad = format!(
            "/projekt?name={}&format=kanonisch&erwartet=neu&sitzung={}",
            url_kodieren(&ziel),
            self.sitzung
        );
        let antwort = match self.motor.setze(&pfad, &rumpf(&dokument)) {
            Ok(a) => a,
            Err(e) => return self.motor_fehler(&projekt, &e),
        };
        if antwort.status != 200 {
            return absage(&format!(
                "Version nicht gesichert: {}",
                antwort.rumpf.trim()
            ));
        }
        let wert = antwort.wert();
        self.werkzeug_ok(&ziel, wert["revision"].as_str().or(antwort.revision.as_deref()), "geschrieben",
            json!({"version":ziel,"herkunft":dokument["extensions"]["seqVersion"],"liveUnveraendert":true}))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testhilfe::{Puppenmotor, alle_rechte, dienst_mit, rufe};
    use std::sync::Arc;

    fn kontext() -> Value {
        let p = json!({"id":"p","name":"Set","editRevision":3,"sources":[],
            "globalSequencer":{"id":"seq","trackIds":["bass"],"state":{"patternIds":["m1"],"selectedPatternId":"m1","playingPatternId":"m1","tempoBpm":123}},
            "tracks":[{"id":"bass","enabled":true,"channel":{"gainDb":-4,"routing":{"output":"b"}},"content":{"kind":"instrument","instrument":{"name":"acid","parameters":{"guete":4}}}}],
            "patterns":[{"id":"m1","ownerId":"seq","notes":[{"id":"n1","pitch":37,"start":{"tick":241,"subTick":17}}]}]});
        let mut live = p.clone();
        live["tracks"][0]["content"]["instrument"]["name"] = json!("sub");
        live["tracks"][0]["channel"]["gainDb"] = json!(-11);
        json!({"stabil":true,"quelle":{"revision":"r2"},"quellprojekt":p,"gespieltesProjekt":p,"snapshot":live,
            "live":{"klangRevision":"k7","bindung":{"aktiv":true,"spielend":true,"revision":"r1"}}})
    }

    #[test]
    fn version_sichert_gespielte_noten_und_liveklang_mit_cas_neu_ohne_livebefehl() {
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet("/seq-kontext", 200, &kontext().to_string());
        motor.antwortet_mit_revision("/projekt?name=", 200, "{\"revision\":\"v1\"}", "v1");
        let d = dienst_mit(Arc::clone(&motor), alle_rechte());
        let (r, e) = rufe(
            &d,
            "sequenzer_projekt",
            json!({"aktion":"versionSichern","projekt":"Set","ziel":"Version 1","erwartet":"r2"}),
        );
        assert!(!e, "{r}");
        let rufe = motor.rufe.lock().unwrap();
        let puts: Vec<_> = rufe.iter().filter(|(m, _, _)| m == "PUT").collect();
        assert_eq!(puts.len(), 1);
        assert!(puts[0].1.contains("erwartet=neu"));
        assert!(puts[0].1.contains("sitzung=4711"));
        let p: Value = serde_json::from_str(&puts[0].2).unwrap();
        assert_eq!(p["patterns"][0]["notes"][0]["start"]["subTick"], 17);
        assert_eq!(p["tracks"][0]["content"]["instrument"]["name"], "sub");
        assert_eq!(p["tracks"][0]["channel"]["gainDb"], -11);
        assert_eq!(p["tracks"][0]["channel"]["routing"]["output"], "b");
        assert_eq!(p["globalSequencer"]["state"]["tempoBpm"], 123);
        assert_eq!(p["extensions"]["seqVersion"]["gespielt"]["revision"], "r1");
    }

    /// Hat zuletzt ein anderer hier sein Projekt geladen, ist die Version die gesicherte Datei — mit ihren Klängen,
    /// Pegeln, Noten und ihrem Tempo.
    #[test]
    fn version_ohne_den_klang_dieses_projekts_ist_die_datei() {
        for herkunft in [json!({"projekt":"Anderes","editRevision":1}), Value::Null] {
            let mut k = kontext();
            k["quelle"]["projekt"] = json!("Set");
            k["klangHerkunft"] = herkunft.clone();
            k["gespieltesProjekt"]["patterns"][0]["notes"] = json!([]);
            k["snapshot"]["globalSequencer"]["state"]["tempoBpm"] = json!(99);
            let p = version(&k, "r2", "Version", "global").unwrap();
            assert_eq!(p["tracks"], k["quellprojekt"]["tracks"], "{herkunft}");
            assert_eq!(p["patterns"], k["quellprojekt"]["patterns"]);
            assert_eq!(p["globalSequencer"]["state"]["tempoBpm"], 123);
            assert_eq!(p["extensions"]["seqVersion"]["gespielt"], Value::Null);
        }
        // Kontrolle: Der eigene Klang kommt mit.
        let mut k = kontext();
        k["quelle"]["projekt"] = json!("Set");
        k["klangHerkunft"] = json!({"projekt":"Set","editRevision":3});
        let p = version(&k, "r2", "Version", "global").unwrap();
        assert_eq!(p["tracks"][0]["content"]["instrument"]["name"], "sub");
        assert_eq!(p["extensions"]["seqVersion"]["gespielt"]["revision"], "r1");
    }

    #[test]
    fn eine_version_verstellt_kein_tempo_eines_anderen_musters() {
        let mut k = kontext();
        k["live"]["bindung"]["spielend"] = json!(false);
        k["klangHerkunft"] = json!({"projekt":"Set","editRevision":3});
        k["snapshot"]["globalSequencer"]["state"]["tempoBpm"] = json!(159.4);
        let bpm = |k: &Value| {
            let p = version(k, "r2", "Version", "global").unwrap();
            let grund = p["globalSequencer"]["state"]["tempoBpm"].clone();
            (grund, p["patterns"][0]["tempoBpm"].clone())
        };
        assert_eq!(bpm(&k), (json!(159.4), Value::Null));
        k["quellprojekt"]["patterns"][0]["tempoBpm"] = json!(156.97534);
        assert_eq!(bpm(&k), (json!(123), json!(156.97534)));
    }

    #[test]
    fn grosse_version_nutzt_verlustfreie_notentupel_und_behaelt_unbekannte_felder() {
        let n = json!({"id":"n1","trackId":"bass","start":{"tick":241,"subTick":17},"duration":{"tick":1001,"subTick":31},
            "pitch":37,"velocity":97,"releaseVelocity":0,"mode":"gate","ratchet":1,"originalStart":null});
        let mut fremd = n.clone();
        fremd["zusaetzlich"] = json!(true);
        let p = json!({"reserve":"x".repeat(2*1024*1024),"patterns":[{"notes":[n,fremd.clone()]}]});
        let v: Value = serde_json::from_str(&rumpf(&p)).unwrap();
        assert_eq!(v["patterns"][0]["notes"][0][2], json!([241, 17]));
        assert_eq!(v["patterns"][0]["notes"][1], fremd);
    }
    #[test]
    fn version_ohne_vollstaendige_gespielte_quelle_wird_abgelehnt() {
        let k = json!({"stabil":true,"quelle":{"revision":"r2"},"live":{"bindung":{"aktiv":true,"spielend":true,"revision":"r1"}}});
        assert!(
            version(&k, "r2", "Version", "global")
                .unwrap_err()
                .contains("Notenquelle")
        );
        assert!(
            version(&k, "alt", "Version", "global")
                .unwrap_err()
                .contains("geändert")
        );
    }
}
