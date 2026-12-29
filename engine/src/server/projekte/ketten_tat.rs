//! `ketteSetzen` an `PUT /projekt?…&format=bearbeitung`: die ganze Kette eines Sequenzers mit den Namen ihrer Teile,
//! ihren Pausen und ihren Fahrten.
//!
//! Ein Pinselstrich im Ablauf ändert ein paar Zeilen. Ohne diese Tat ginge dafür das ganze Projekt über die Leitung, bis
//! zu 11,6 MB. Anders als die Musterwahl (`wahl_tat`) ist sie eine Bearbeitung: ein Rückgängig-Schritt, eine neue
//! Bearbeitungsnummer, und eine folgende Zeitlinie plant neu.

use super::*;
use crate::deck::DeckId;
use crate::projekt::PatternRepeat;
use crate::server::ws::spielwahl::zustand_mut;

pub(super) const TAT: &str = "ketteSetzen";

const FORM: &str = "ketteSetzen braucht seqDeck (a bis p oder null), glieder (Liste aus patternId, repeats und wahlweise name, pauses und sweeps) und an (true oder false)";

struct Wunsch {
    deck: Option<DeckId>,
    glieder: Vec<PatternRepeat>,
    an: bool,
}

fn wunsch(wert: &serde_json::Value) -> Result<Wunsch, String> {
    let form = || FORM.to_string();
    let deck = wahl_tat::adresse(wert).ok_or_else(form)?;
    let an = wert
        .get("an")
        .and_then(serde_json::Value::as_bool)
        .ok_or_else(form)?;
    let glieder = wert.get("glieder").cloned().ok_or_else(form)?;
    let mut glieder: Vec<PatternRepeat> =
        serde_json::from_value(glieder).map_err(|grund| format!("{FORM}: {grund}"))?;
    for glied in &mut glieder {
        // Was nichts sagt, steht auch nicht in der Datei.
        glied.name = glied.name.take().filter(|name| !name.trim().is_empty());
        glied.pauses.retain(|pause| !pause.track_ids.is_empty());
        glied.sweeps.retain(|fahrt| !fahrt.points.is_empty());
    }
    Ok(Wunsch { deck, glieder, an })
}

/// Setzt die Kette und nennt den Satz für den Verlauf. `Ok(None)`, wenn sie schon genau so dasteht. Gewähltes und
/// spielendes Muster bleiben, wie sie sind.
fn anwenden(projekt: &mut Project, w: Wunsch) -> Result<Option<String>, String> {
    let zustand = zustand_mut(projekt, w.deck)
        .ok_or("An dieser Adresse gibt es im Projekt keinen Sequenzer")?;
    if w.glieder.len() > SequencerState::CHAIN_MAX {
        return Err(format!(
            "Eine Kette hat höchstens {} Glieder",
            SequencerState::CHAIN_MAX
        ));
    }
    if w.an && w.glieder.is_empty() {
        return Err("Die Kette hat noch kein Glied".into());
    }
    for (glied, nr) in w.glieder.iter().zip(1..) {
        if !zustand.pattern_ids.contains(&glied.pattern_id) {
            return Err(format!(
                "Glied {nr}: Das Muster {} gehört nicht zu diesem Sequenzer",
                glied.pattern_id.0
            ));
        }
        if !(1..=PatternRepeat::REPEATS_MAX).contains(&glied.repeats) {
            return Err(format!(
                "Glied {nr}: Ein Muster läuft 1 bis {} Mal",
                PatternRepeat::REPEATS_MAX
            ));
        }
        glied
            .check_name_and_pauses()
            .and_then(|()| glied.check_sweeps())
            .map_err(|grund| format!("Glied {nr}: {grund}"))?;
    }
    if zustand.chain == w.glieder && zustand.chain_enabled == w.an {
        return Ok(None);
    }
    let satz = satz(&zustand.chain, &w.glieder, w.an);
    zustand.chain = w.glieder;
    zustand.chain_enabled = w.an;
    wahl_tat::pruefe_kettentempo(projekt, w.deck)?;
    projekt.edit_revision = projekt.edit_revision.saturating_add(1);
    Ok(Some(satz))
}

/// Was der Schritt im Verlauf sagt: das Größte, das sich geändert hat.
fn satz(alt: &[PatternRepeat], neu: &[PatternRepeat], an: bool) -> String {
    let teile = |kette: &[PatternRepeat]| -> Vec<(String, u32)> {
        kette
            .iter()
            .map(|glied| (glied.pattern_id.0.clone(), glied.repeats))
            .collect()
    };
    if teile(alt) != teile(neu) {
        return match neu.len() {
            0 => "Kette geleert".into(),
            1 => "Kette geändert (1 Teil)".into(),
            n => format!("Kette geändert ({n} Teile)"),
        };
    }
    let paare = || alt.iter().zip(neu);
    if paare().any(|(a, b)| a.sweeps != b.sweeps) {
        "Filterfahrt im Stück geändert".into()
    } else if paare().any(|(a, b)| a.pauses != b.pauses) {
        "Pausen in der Kette geändert".into()
    } else if paare().any(|(a, b)| a.name != b.name) {
        "Teil der Kette benannt".into()
    } else if an {
        "Kette an".into()
    } else {
        "Kette aus".into()
    }
}

pub(super) fn sichern(
    ordner: &Path,
    name: &str,
    wert: &serde_json::Value,
    erwartet: &str,
    sitzung: Option<u32>,
) -> Response {
    let w = match wunsch(wert) {
        Ok(w) => w,
        Err(grund) => return (StatusCode::BAD_REQUEST, grund).into_response(),
    };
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
    // Lesen, Rechnen und Schreiben unter einem Schloss, wie bei den Gerätetaten.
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
    let mut projekt = Project::clone(vorher);
    let satz = match anwenden(&mut projekt, w) {
        Ok(satz) => satz,
        Err(grund) => {
            return bearbeitung_absage(&bearbeitung::EditError {
                code: bearbeitung::EditErrorCode::NotApplicable,
                message: grund,
                expected_revision: None,
                current_revision: None,
            });
        }
    };
    // Steht die Kette schon so da, gibt es nichts zu schreiben — die Quittung ist trotzdem die der Tat.
    let revision = if satz.is_some() {
        match schreibe_kanonisch_gesperrt(ordner, name, &ziel, &projekt, Some(&stand)) {
            Ok(revision) => revision,
            Err(SchreibFehler::Konflikt { revision, .. }) => {
                return wahl_tat::konflikt_ohne_inhalt(revision.as_deref());
            }
            Err(SchreibFehler::Variante(write)) => return favoriten::response(*write, sitzung),
            Err(SchreibFehler::NameVerboten) => return nichts(),
            Err(SchreibFehler::Platte(grund)) => {
                error!(name, %grund, "Kette nicht geschrieben");
                return (
                    platten_status(&grund, StatusCode::INTERNAL_SERVER_ERROR),
                    grund,
                )
                    .into_response();
            }
        }
    } else {
        stand.revision.clone()
    };
    drop(prozess_schloss);
    drop(wache);
    let wort = if satz.is_some() {
        let wort = merke_bearbeitung_mit_titel(
            name,
            sitzung,
            Some(vorher),
            Some(&projekt),
            &revision,
            satz.as_deref(),
        );
        melde_geschrieben(name, "kanonisch", &revision, sitzung);
        wort
    } else {
        "nichts"
    };
    info!(name, ?satz, %revision, "Kette gesetzt");
    let edit_revision = projekt.edit_revision;
    let mut rumpf = bearbeitung_stand(&bearbeitung::stats(name, sitzung));
    rumpf["tat"] = serde_json::json!(TAT);
    rumpf["revision"] = serde_json::json!(revision);
    rumpf["editRevision"] = serde_json::json!(edit_revision);
    rumpf["schritt"] = serde_json::json!(satz);
    rumpf["bearbeitung"] = serde_json::json!(wort);
    let rumpf = super::verlauf::quittung(&rumpf, vorher, &projekt, erwartet, &revision);
    mit_edit_revision(json_bearbeitung(rumpf, &revision), edit_revision)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::server::ws::spielwahl::zustand;
    use serde_json::json;

    fn projekt(name: &str) -> Project {
        let mut alle = vec![vec![vec![false; 16]; 4]; 8];
        alle[0][0][0] = true;
        migration::migrate(
            &json!({"sequenzer":{"stimmen":4,"bpm":120,"musterAlle":alle}}),
            name,
        )
        .expect("Sequenzerprojekt")
    }

    async fn json_von(antwort: Response) -> serde_json::Value {
        let bytes = axum::body::to_bytes(antwort.into_body(), usize::MAX)
            .await
            .expect("Rumpf");
        serde_json::from_slice(&bytes).expect("JSON")
    }

    fn tat(o: &Path, name: &str, wert: serde_json::Value, erwartet: &str) -> Response {
        bearbeiten_fuer_test(o, name, &wert, erwartet, Some(7))
    }

    fn stand(o: &Path, name: &str) -> (Project, String) {
        let s = lies_kanonisch_in(o, name).unwrap().unwrap();
        (s.projekt, s.revision)
    }

    fn kette(p: &Project) -> &SequencerState {
        zustand(p, None).expect("globaler Sequenzer")
    }

    /// Die Tat des Vertrags über den Draht.
    #[tokio::test]
    async fn kette_setzen_laeuft_rund_und_ist_genau_ein_schritt() {
        let name = "KetteSetzenRund";
        let o = crate::testordner::Testordner::neu("kette-setzen-rund");
        let p = projekt(name);
        let r0 = anlegen_fuer_test(&o, name, &p);
        let ids = kette(&p).pattern_ids.clone();
        let spur = p.global_sequencer.as_ref().unwrap().track_ids[0].clone();
        let gewaehlt = kette(&p).selected_pattern_id.clone();
        let spielt = kette(&p).playing_pattern_id.clone();
        let nummer = stand(&o, name).0.edit_revision;
        let glieder = json!([
            {"patternId":ids[1],"repeats":2,"name":"Aufbau",
             "pauses":[{"trackIds":[spur],"from":{"tick":0,"subTick":0},"to":{"tick":3840,"subTick":0}}]},
            {"patternId":ids[0],"repeats":4,
             "sweeps":[{"parameter":"clubfilter.position","points":[
                {"at":{"tick":0,"subTick":0},"value":-0.7,"curve":"linear"},
                {"at":{"tick":15360,"subTick":0},"value":0.0,"curve":"linear"}]}]},
        ]);
        let antwort = tat(
            &o,
            name,
            json!({"tat":"ketteSetzen","seqDeck":null,"glieder":glieder,"an":true}),
            &r0,
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        let q = json_von(antwort).await;
        assert_eq!(q["tat"], "ketteSetzen");
        assert_eq!(q["rueckgaengig"], 1, "genau ein Schritt");
        assert_eq!(q["bearbeitung"], "gemerkt");
        assert_eq!(q["schritt"], "Kette geändert (2 Teile)");
        assert_eq!(q["editRevision"], json!(nummer + 1));
        assert_eq!(q["aenderung"]["vorher"], json!(r0));
        assert_eq!(q["aenderung"]["nachher"], q["revision"]);
        let (jetzt, r1) = stand(&o, name);
        assert_eq!(q["revision"], json!(r1));
        assert_eq!(
            serde_json::to_value(&kette(&jetzt).chain).unwrap(),
            glieder,
            "die Datei trägt, was geschickt wurde; ein Glied ohne Namen, Pausen und Fahrten bleibt ohne"
        );
        assert!(kette(&jetzt).chain_enabled);
        assert_eq!(kette(&jetzt).selected_pattern_id, gewaehlt);
        assert_eq!(kette(&jetzt).playing_pattern_id, spielt);

        // Dieselbe Kette noch einmal: nichts geschrieben, kein Schritt, die Quittung ist die der Tat. Ein leerer Name,
        // eine Pause ohne Spur und eine Fahrt ohne Punkte sagen nichts und zählen darum nicht als Änderung.
        let mut gleich = glieder.clone();
        gleich[0]["sweeps"] = json!([{"parameter":"clubfilter.resonanz","points":[]}]);
        gleich[1]["name"] = json!("  ");
        gleich[1]["pauses"] =
            json!([{"trackIds":[],"from":{"tick":0,"subTick":0},"to":{"tick":240,"subTick":0}}]);
        let q = json_von(tat(
            &o,
            name,
            json!({"tat":"ketteSetzen","seqDeck":null,"glieder":gleich,"an":true}),
            &r1,
        ))
        .await;
        assert_eq!(q["revision"], json!(r1));
        assert_eq!(q["bearbeitung"], "nichts");
        assert_eq!(q["rueckgaengig"], 1);
        assert_eq!(q["aenderung"]["felder"], json!({}));

        // Zurück nimmt Kette und Schalter fort, Vor bringt beides wieder, samt Namen und Pause.
        let q = json_von(tat(&o, name, json!({"tat":"rueckgaengig"}), &r1)).await;
        let (zurueck, r2) = stand(&o, name);
        assert_eq!(q["revision"], json!(r2));
        assert_eq!(kette(&zurueck).chain, kette(&p).chain);
        assert_eq!(kette(&zurueck).chain_enabled, kette(&p).chain_enabled);
        json_von(tat(&o, name, json!({"tat":"wiederholen"}), &r2)).await;
        let (vor, _) = stand(&o, name);
        assert_eq!(kette(&vor).chain, kette(&jetzt).chain);
        assert!(kette(&vor).chain_enabled);
        bearbeitung::vergiss(name);
    }

    /// Jede Absage nennt ihren Grund, und keine schreibt.
    #[tokio::test]
    async fn kette_setzen_sagt_ab_ohne_zu_schreiben() {
        let name = "KetteSetzenAbsage";
        let o = crate::testordner::Testordner::neu("kette-setzen-absage");
        let p = projekt(name);
        let r0 = anlegen_fuer_test(&o, name, &p);
        let muster = kette(&p).pattern_ids[0].clone();
        let glied = |mehr: serde_json::Value| {
            let mut g = json!({"patternId":muster,"repeats":1});
            for (feld, wert) in mehr.as_object().unwrap() {
                g[feld] = wert.clone();
            }
            json!({"tat":"ketteSetzen","seqDeck":null,"glieder":[g],"an":true})
        };
        let pause =
            |von: i64, bis: i64| json!({"trackIds":["s"],"from":{"tick":von},"to":{"tick":bis}});
        let fahrt = |regler: &str, punkte: &[(i64, f64)]| {
            let punkte: Vec<_> = punkte
                .iter()
                .map(|(t, w)| json!({"at":{"tick":t},"value":w,"curve":"linear"}))
                .collect();
            json!({"parameter":regler,"points":punkte})
        };
        let filter = "clubfilter.position";
        let nicht = StatusCode::UNPROCESSABLE_ENTITY;
        let form = StatusCode::BAD_REQUEST;
        for (wert, lage, grund) in [
            (glied(json!({"patternId":"fort"})), nicht, "gehört nicht"),
            (glied(json!({"repeats":0})), nicht, "1 bis 64"),
            (glied(json!({"repeats":65})), nicht, "1 bis 64"),
            (glied(json!({"name":"x".repeat(121)})), nicht, "120 Zeichen"),
            (glied(json!({"pauses":[pause(-1, 240)]})), nicht, "Pause"),
            (glied(json!({"pauses":[pause(240, 240)]})), nicht, "Pause"),
            (
                glied(json!({"pauses":vec![pause(0, 240); 257]})),
                nicht,
                "256 Pausen",
            ),
            (
                glied(json!({"sweeps":[fahrt("summe.drive", &[(0, 0.5)])]})),
                nicht,
                "nur der Clubfilter",
            ),
            (
                glied(json!({"sweeps":[fahrt(filter, &[(0, 0.0)]), fahrt(filter, &[(0, 0.1)])]})),
                nicht,
                "nur einmal",
            ),
            (
                glied(json!({"sweeps":[fahrt(filter, &[(960, 0.0), (960, 0.1)])]})),
                nicht,
                "aufsteigender Zeit",
            ),
            (
                glied(json!({"sweeps":[fahrt(filter, &[(-1, 0.0)])]})),
                nicht,
                "ab null",
            ),
            (
                glied(json!({"sweeps":[fahrt(filter, &[(0, -1.1)])]})),
                nicht,
                "zwischen -1 und 1",
            ),
            (
                glied(json!({"sweeps":[fahrt(filter, &vec![(0, 0.0); 2049])]})),
                nicht,
                "2048 Punkte",
            ),
            (
                json!({"tat":"ketteSetzen","glieder":vec![json!({"patternId":muster,"repeats":1}); 65],"an":true}),
                nicht,
                "64 Glieder",
            ),
            (
                json!({"tat":"ketteSetzen","glieder":[],"an":true}),
                nicht,
                "kein Glied",
            ),
            (
                json!({"tat":"ketteSetzen","seqDeck":"b","glieder":[],"an":false}),
                nicht,
                "keinen Sequenzer",
            ),
            (
                json!({"tat":"ketteSetzen","seqDeck":"z","glieder":[],"an":false}),
                form,
                "seqDeck",
            ),
            (json!({"tat":"ketteSetzen","glieder":[]}), form, "an"),
            (json!({"tat":"ketteSetzen","an":true}), form, "glieder"),
            (glied(json!({"repeats":"zwei"})), form, "repeats"),
        ] {
            let antwort = tat(&o, name, wert.clone(), &r0);
            assert_eq!(antwort.status(), lage, "{wert}");
            let bytes = axum::body::to_bytes(antwort.into_body(), usize::MAX)
                .await
                .unwrap();
            let text = String::from_utf8_lossy(&bytes).into_owned();
            assert!(text.contains(grund), "{wert}: {text}");
        }
        let antwort = tat(&o, name, glied(json!({})), "sha256:fremd");
        assert_eq!(antwort.status(), StatusCode::CONFLICT);
        assert_eq!(json_von(antwort).await["inhalt"], serde_json::Value::Null);
        assert_eq!(stand(&o, name).1, r0, "keine Absage hat geschrieben");
        // Der gute Fall mit derselben Form: Ein `to` und ein Punkt hinter dem Ende und eine unbekannte Spur sind kein Fehler.
        let gut = json!({"pauses":[pause(0, 999_999)],"sweeps":[fahrt(filter, &[(0, -1.0), (999_999, 1.0)])]});
        let antwort = tat(&o, name, glied(gut), &r0);
        assert_eq!(antwort.status(), StatusCode::OK);
        let jetzt = stand(&o, name).0;
        assert_eq!(kette(&jetzt).chain[0].pauses.len(), 1);
        assert_eq!(kette(&jetzt).chain[0].sweeps[0].points.len(), 2);
        bearbeitung::vergiss(name);
    }

    /// Muster mit verschiedenem Tempo stehen nur in einer ausgeschalteten Kette: Eingeschaltet ist es eine Absage, die beide
    /// nennt, und geschrieben ist nichts.
    #[tokio::test]
    async fn eine_eingeschaltete_kette_spielt_in_einem_tempo() {
        let name = "KetteSetzenTempo";
        let o = crate::testordner::Testordner::neu("kette-setzen-tempo");
        let mut p = projekt(name);
        let ids = kette(&p).pattern_ids.clone();
        p.patterns
            .iter_mut()
            .find(|m| m.id == ids[1])
            .unwrap()
            .tempo_bpm = Some(159.4);
        let r0 = anlegen_fuer_test(&o, name, &p);
        let setze = |an: bool| {
            json!({"tat":"ketteSetzen","seqDeck":null,"an":an,
                "glieder":[{"patternId":ids[0],"repeats":1},{"patternId":ids[1],"repeats":2}]})
        };
        let antwort = tat(&o, name, setze(true), &r0);
        assert_eq!(antwort.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let bytes = axum::body::to_bytes(antwort.into_body(), usize::MAX)
            .await
            .unwrap();
        let satz = String::from_utf8_lossy(&bytes);
        assert!(satz.contains("120 und 159,4 BPM"), "{satz}");
        assert_eq!(stand(&o, name).1, r0, "geschrieben ist nichts");
        assert_eq!(tat(&o, name, setze(false), &r0).status(), StatusCode::OK);
        assert_eq!(kette(&stand(&o, name).0).chain.len(), 2);
        bearbeitung::vergiss(name);
    }

    #[tokio::test]
    async fn vierundsechzig_glieder_und_die_saetze_im_verlauf() {
        let name = "KetteSetzenLang";
        let o = crate::testordner::Testordner::neu("kette-setzen-lang");
        let p = projekt(name);
        let mut r = anlegen_fuer_test(&o, name, &p);
        let ids = kette(&p).pattern_ids.clone();
        let mut glieder: Vec<serde_json::Value> = (0..64)
            .map(|i| json!({"patternId":ids[i % ids.len()],"repeats":1 + i % 4}))
            .collect();
        for (griff, satz) in [
            ("bauen", "Kette geändert (64 Teile)"),
            ("name", "Teil der Kette benannt"),
            ("pause", "Pausen in der Kette geändert"),
            ("fahrt", "Filterfahrt im Stück geändert"),
        ] {
            match griff {
                "name" => glieder[63]["name"] = json!("Ausklang"),
                "pause" => {
                    glieder[63]["pauses"] =
                        json!([{"trackIds":["s"],"from":{"tick":0},"to":{"tick":240}}]);
                }
                "fahrt" => {
                    glieder[63]["sweeps"] = json!([{"parameter":"clubfilter.position",
                        "points":[{"at":{"tick":0},"value":-0.5,"curve":"linear"}]}]);
                }
                _ => {}
            }
            let q = json_von(tat(
                &o,
                name,
                json!({"tat":"ketteSetzen","glieder":glieder,"an":true}),
                &r,
            ))
            .await;
            assert_eq!(q["schritt"], satz);
            assert_eq!(q["marke"], satz, "so heißt der Rückgängig-Schritt");
            r = q["revision"].as_str().unwrap().to_string();
        }
        assert_eq!(kette(&stand(&o, name).0).chain.len(), 64);
        // Nur der Schalter: gesichert, aber kein Schritt des Verlaufs.
        let q = json_von(tat(
            &o,
            name,
            json!({"tat":"ketteSetzen","glieder":glieder,"an":false}),
            &r,
        ))
        .await;
        assert_eq!(q["bearbeitung"], "nichts");
        assert_eq!(q["rueckgaengig"], 4);
        assert_ne!(q["revision"], json!(r));
        assert!(!kette(&stand(&o, name).0).chain_enabled);
        bearbeitung::vergiss(name);
    }
}
