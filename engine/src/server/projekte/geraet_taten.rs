//! Die fünf Gerätetaten an `PUT /projekt?…&format=bearbeitung`.
//!
//! Derselbe Ablauf wie bei den Noten- und Pegeltaten: lesen, Revision prüfen,
//! rechnen (`projekt::geraete::tat`), schreiben, im Verlauf merken. Was die Tat
//! zusätzlich zu sagen hat (`geraet`, `spuren`, `werte`, `hinweise` …), steht in
//! der Quittung neben `revision`, `editRevision`, `schritt` und `bearbeitung`.

use super::*;
use crate::projekt::geraete::{self, Absage};

/// Ob dieser Weg die Tat kennt.
pub(super) fn ist_geraet_tat(tat: &str) -> bool {
    geraete::TATEN.contains(&tat)
}

/// Die Zufallszahl der Gerätekennung aus der Zufallsquelle des Betriebssystems;
/// fällt sie aus, die Uhr (die Kennung muss nur im Projekt eindeutig sein, das
/// prüft die Tat).
fn zufall() -> u32 {
    let mut bytes = [0u8; 4];
    if crate::zufall::fuelle(&mut bytes).is_ok() {
        return u32::from_le_bytes(bytes);
    }
    std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map(|d| d.subsec_nanos())
        .unwrap_or(0)
}

/// Legt die Tat den Teilbaum an (die erste Tat mit `muster`, das erste „eigener Klang an“) oder nimmt sie ihn weg,
/// braucht der Plan Klang-Ereignisse an jeder Musterkante bzw. keine mehr; ohne Neuplanung täte eine Tafel mit `sofort`
/// dann nichts, weil kein Platz klingt. Ebenso, wenn die Tat eine Fahrt ausgeschaltet hat: Der Plan muss die Bahn
/// verlieren — und, als Gegenstück, wenn sie eine wieder eingeschaltet hat: Der Plan muss die Bahn wieder tragen. Die
/// Tat `seqMix` steht in keinem Plan: Den Unterschied der Busse schickt der Folger.
fn nur_werte_tat(
    wert: &serde_json::Value,
    vorher: &crate::projekt::Project,
    nachher: &crate::projekt::Project,
) -> bool {
    matches!(
        wert.get("tat").and_then(serde_json::Value::as_str),
        Some(
            "geraetWerte"
                | "geraetPreset"
                | "musterKlang"
                | geraete::material::TAT
                | crate::projekt::seqmix::tat::TAT
        )
    ) && geraete::musterklang::aktiv(vorher) == geraete::musterklang::aktiv(nachher)
        && bahnen_gleich_geschaltet(vorher, nachher)
}

fn bahnen_gleich_geschaltet(
    vorher: &crate::projekt::Project,
    nachher: &crate::projekt::Project,
) -> bool {
    vorher.automation.len() == nachher.automation.len()
        && vorher
            .automation
            .iter()
            .zip(&nachher.automation)
            .all(|(a, b)| a.id == b.id && a.enabled == b.enabled)
}

/// Rate, Kanäle und Länge einer neuen Aufnahme misst die Engine am Kopf der Datei, statt sie sich sagen zu lassen:
/// Nennt die Tat `geraetMaterial` eine Datei, stehen sie danach in `quelle`. Jeder andere Rumpf geht unverändert
/// durch. Eine Datei, die die Engine nicht öffnen darf oder kann, ist eine Absage mit Satz.
pub(super) async fn mit_quellenkopf(
    state: &Arc<AppState>,
    rumpf: String,
) -> Result<String, Box<Response>> {
    if !rumpf.contains(geraete::material::TAT) {
        return Ok(rumpf);
    }
    let Ok(mut wert) =
        serde_json::from_str::<serde_json::Value>(rumpf.trim_start_matches('\u{feff}'))
    else {
        return Ok(rumpf);
    };
    let pfad = match wert.pointer("/quelle/pfad").and_then(|p| p.as_str()) {
        Some(pfad) if wert["tat"] == geraete::material::TAT => pfad.trim().to_string(),
        _ => return Ok(rumpf),
    };
    let nicht = |satz: String| Box::new(absage(&Absage::Nicht(satz)));
    if !crate::server::ws::endung_erlaubt(Path::new(&pfad)) {
        return Err(nicht("Diese Dateiart kann die Engine nicht lesen.".into()));
    }
    let erlaubt = crate::server::ws::pfade_erlaubt(std::slice::from_ref(&pfad), state)
        .pop()
        .flatten()
        .ok_or_else(|| nicht("Datei nicht lesbar".into()))?;
    let (kopf, _haltung) = crate::server::wellen::quellenkopf(state.ressourcen(), erlaubt)
        .await
        .map_err(|e| nicht(format!("Die Aufnahme lässt sich nicht lesen: {e}")))?;
    let Some(frames) = kopf
        .frames
        .filter(|f| *f > 0 && kopf.abtastrate > 0 && kopf.kanaele > 0)
    else {
        return Err(nicht("Die Aufnahme nennt ihre Länge nicht.".into()));
    };
    wert["quelle"]["rate"] = kopf.abtastrate.into();
    wert["quelle"]["kanaele"] = kopf.kanaele.into();
    wert["quelle"]["frames"] = frames.into();
    Ok(wert.to_string())
}

fn absage(a: &Absage) -> Response {
    let satz = a.satz().to_string();
    match a {
        Absage::Form(_) => (StatusCode::BAD_REQUEST, satz).into_response(),
        Absage::Nicht(_) => bearbeitung_absage(&bearbeitung::EditError {
            code: bearbeitung::EditErrorCode::NotApplicable,
            message: satz,
            expected_revision: None,
            current_revision: None,
        }),
    }
}

pub(super) fn sichern(
    ordner: &Path,
    name: &str,
    wert: &serde_json::Value,
    erwartet: &str,
    sitzung: Option<u32>,
) -> Response {
    let presets = crate::server::beatgeraete::presets::ordner();
    sichern_mit_zufall(ordner, &presets, name, wert, erwartet, sitzung, zufall())
}

/// Der Rumpf, wie ihn die Tat sieht: ohne ein mitgeschicktes `eigenesPreset` (das
/// legt nur der Server bei), und mit den Werten des eigenen Presets, wenn die Tat
/// eines wählt (`geraetPreset`, `quelle: "eigen"`) oder ein Gerät mit eigenem Preset
/// verändert (`geraetWerte`: Daran misst sich `geaendert`).
pub(super) fn mit_eigenem_preset(
    presets: &Path,
    projekt: &crate::projekt::Project,
    wert: &serde_json::Value,
) -> Result<serde_json::Value, String> {
    let mut wunsch = wert.clone();
    if let Some(o) = wunsch.as_object_mut() {
        o.remove(geraete::EIGENES_PRESET);
    }
    let tat = wunsch.get("tat").and_then(serde_json::Value::as_str);
    let Some(id) = wunsch.get("geraet").and_then(serde_json::Value::as_str) else {
        return Ok(wunsch);
    };
    let Ok(Some(b)) = geraete::lesen(projekt) else {
        return Ok(wunsch);
    };
    let Some(g) = b.liste.iter().find(|g| g.id == id) else {
        return Ok(wunsch);
    };
    let Some(art) = crate::audio::geraete::art_von_name(&g.art) else {
        return Ok(wunsch);
    };
    let kennung = match tat {
        Some("geraetPreset")
            if wunsch.get("quelle").and_then(serde_json::Value::as_str) == Some("eigen") =>
        {
            wunsch.get("kennung").and_then(serde_json::Value::as_str)
        }
        Some("geraetWerte") => g
            .preset
            .as_ref()
            .filter(|h| h.quelle == "eigen")
            .map(|h| h.kennung.as_str()),
        _ => None,
    };
    let Some(kennung) = kennung.map(str::to_owned) else {
        return Ok(wunsch);
    };
    if let Some(eigen) = crate::server::beatgeraete::presets::lies_eigenes(presets, art, &kennung)?
    {
        wunsch[geraete::EIGENES_PRESET] = eigen;
    }
    Ok(wunsch)
}

fn sichern_mit_zufall(
    ordner: &Path,
    presets: &Path,
    name: &str,
    wert: &serde_json::Value,
    erwartet: &str,
    sitzung: Option<u32>,
    zufall: u32,
) -> Response {
    // Die Phasen der Tat stehen in ihrer Logzeile.
    let beginn = std::time::Instant::now();
    let ms = |bis: std::time::Duration| u64::try_from(bis.as_millis()).unwrap_or(u64::MAX);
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
    // Ein Schloss für Lesen, Rechnen und Schreiben. Unter einem gehaltenen Schloss ist die Datei die eben
    // gelesene; die Revision ist geprüft, und der Vorgänger (Bytes und Modell) kommt aus derselben Lesung.
    let schloss = schloss_fuer(&ziel);
    let wache = schloss.lock().unwrap_or_else(|e| e.into_inner());
    let prozess_schloss = match ablage::acquire_project_lock(&ziel) {
        Ok(schloss) => schloss,
        Err(grund) => return nicht_ladbar(grund),
    };
    // Aus dem Lesespeicher, solange die Datei dieselbe ist: ohne Lesen, ohne Streuwert, ohne Parsen.
    let stand = match lies_gesperrt(&ziel) {
        Ok(Some(stand)) => stand,
        Ok(None) => return nichts(),
        Err(grund) => return nicht_ladbar(grund),
    };
    if stand.revision != erwartet {
        return konflikt(Some(&stand.revision));
    }
    let gelesen = beginn.elapsed();
    let wunsch = match mit_eigenem_preset(presets, &stand.modell, wert) {
        Ok(wunsch) => wunsch,
        Err(grund) => return absage(&Absage::Nicht(grund)),
    };
    let (projekt, ergebnis) = match geraete::tat_auf(Project::clone(&stand.modell), &wunsch, zufall)
    {
        Ok(paar) => paar,
        Err(a) => return absage(&a),
    };
    let gerechnet = beginn.elapsed();
    let geschrieben = schreibe_kanonisch_gesperrt(ordner, name, &ziel, &projekt, Some(&stand));
    drop(prozess_schloss);
    drop(wache);
    match geschrieben {
        Ok(revision) => {
            let geschrieben = beginn.elapsed();
            let vorher: &crate::projekt::Project = &stand.modell;
            let wort = merke_bearbeitung_mit_titel(
                name,
                sitzung,
                Some(vorher),
                Some(&projekt),
                &revision,
                Some(&ergebnis.satz),
            );
            let gemerkt = beginn.elapsed();
            info!(
                name,
                satz = %ergebnis.satz,
                %revision,
                lesen_ms = ms(gelesen),
                rechnen_ms = ms(gerechnet - gelesen),
                schreiben_ms = ms(geschrieben - gerechnet),
                verlauf_ms = ms(gemerkt - geschrieben),
                "Beatgeraet geaendert"
            );
            let nur_werte = nur_werte_tat(wert, vorher, &projekt);
            let edit_revision = projekt.edit_revision;
            // Werte und Presets ändern keine Struktur: Der Folger wendet sie an, ohne neu zu planen, und rückt die
            // Revision einer Zeitlinie nach, die auf `erwartet` spielt.
            if nur_werte {
                melde_geschrieben_werte(name, erwartet, &revision, sitzung);
            } else {
                melde_geschrieben(name, "kanonisch", &revision, sitzung);
            }
            let mut rumpf = bearbeitung_stand(&bearbeitung::stats(name, sitzung));
            for (feld, wert) in ergebnis.felder {
                rumpf[feld] = wert;
            }
            rumpf["revision"] = serde_json::Value::String(revision.clone());
            rumpf["schritt"] = serde_json::Value::String(ergebnis.satz);
            rumpf["bearbeitung"] = serde_json::Value::String(wort.into());
            let rumpf = super::verlauf::quittung(&rumpf, vorher, &projekt, erwartet, &revision);
            mit_edit_revision(json_bearbeitung(rumpf, &revision), edit_revision)
        }
        Err(SchreibFehler::Konflikt { revision, .. }) => konflikt(revision.as_deref()),
        Err(SchreibFehler::Variante(write)) => favoriten::response(*write, sitzung),
        Err(SchreibFehler::NameVerboten) => nichts(),
        Err(SchreibFehler::Platte(grund)) => {
            error!(name, %grund, "Beatgeraet nicht geschrieben");
            (
                platten_status(&grund, StatusCode::INTERNAL_SERVER_ERROR),
                grund,
            )
                .into_response()
        }
    }
}

/// Die Absage bei fremdem Stand: `konflikt` und die Revision, die wirklich dort liegt — ohne den Inhalt.
fn konflikt(revision: Option<&str>) -> Response {
    (
        StatusCode::CONFLICT,
        json(
            serde_json::json!({ "konflikt": true, "revision": revision, "inhalt": null })
                .to_string(),
        ),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    const NAME: &str = "GeraetTatenDraht";

    /// Ein kanonisches Projekt mit globalem Sequenzer in einem eigenen Ordner.
    fn ordner_mit_projekt(was: &str, name: &str) -> (crate::testordner::Testordner, String) {
        let o = crate::testordner::Testordner::neu(was);
        let mut alle = vec![vec![vec![false; 16]; 4]; 8];
        alle[0][0][0] = true;
        let p = crate::projekt::migration::migrate(
            &serde_json::json!({"sequenzer":{"stimmen":4,"bpm":120,"musterAlle":alle}}),
            name,
        )
        .expect("Sequenzerprojekt");
        let revision =
            schreibe_kanonisch_geprueft_in(&o, name, &p, Some(REVISION_NEU)).expect("anlegen");
        (o, revision)
    }

    async fn json_von(antwort: Response) -> serde_json::Value {
        let bytes = axum::body::to_bytes(antwort.into_body(), usize::MAX)
            .await
            .expect("Rumpf");
        serde_json::from_slice(&bytes).expect("JSON")
    }

    /// Die Datei ohne `editRevision`: Zurücknehmen ist eine neue, höhere Revision.
    fn datei_inhalt(o: &Path, name: &str) -> String {
        let mut p = lies_kanonisch_in(o, name).unwrap().unwrap().projekt;
        p.edit_revision = 0;
        serde_json::to_string_pretty(&p).unwrap()
    }

    fn rumpf(wert: serde_json::Value) -> String {
        wert.to_string()
    }

    /// Anlegen über den Draht, Quittung mit den Feldern, dann Zurück und Vor über
    /// `format=bearbeitung`.
    #[tokio::test]
    async fn anlegen_ueber_den_draht_und_zurueck_ist_die_datei_von_vorher() {
        let (o, revision) = ordner_mit_projekt("geraet-taten-draht", NAME);
        let vorher = datei_inhalt(&o, NAME);
        let antwort = sichern_mit_zufall(
            &o,
            &o.join("presets"),
            NAME,
            &serde_json::json!({"tat":"geraetAnlegen","art":"analogdrums","besitzer":"global"}),
            &revision,
            Some(7),
            0x0000_00aa,
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        let edit = antwort
            .headers()
            .get(EDIT_REVISION_KOPF)
            .and_then(|w| w.to_str().ok())
            .map(str::to_string);
        let q = json_von(antwort).await;
        assert_eq!(q["schritt"], "Kerberos eingesetzt (11 Spuren)");
        assert_eq!(q["bearbeitung"], "gemerkt");
        assert_eq!(q["rueckgaengig"], 1);
        assert_eq!(q["geraet"]["id"], "geraet:000000aa");
        assert_eq!(q["spuren"].as_array().map(Vec::len), Some(11));
        assert_eq!(q["hinweise"], serde_json::json!([]));
        assert!(edit.is_some(), "die Quittung traegt editRevision im Kopf");
        let revision = q["revision"].as_str().unwrap().to_string();
        assert_ne!(
            datei_inhalt(&o, NAME),
            vorher,
            "Kontrolle: die Datei hat sich geaendert"
        );

        let antwort = antwort_sichern_mit_format(
            &o,
            NAME,
            &rumpf(serde_json::json!({"tat":"rueckgaengig"})),
            Some(&revision),
            ProjektFormat::Bearbeitung,
            Some(7),
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        let q = json_von(antwort).await;
        assert_eq!(q["schritt"], "Kerberos eingesetzt (11 Spuren)");
        assert_eq!(
            datei_inhalt(&o, NAME),
            vorher,
            "Rueckgaengig: bytegleich bis auf editRevision"
        );
        let revision = q["revision"].as_str().unwrap().to_string();

        let antwort = antwort_sichern_mit_format(
            &o,
            NAME,
            &rumpf(serde_json::json!({"tat":"wiederholen"})),
            Some(&revision),
            ProjektFormat::Bearbeitung,
            Some(7),
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        let nachher = lies_kanonisch_in(&o, NAME).unwrap().unwrap().projekt;
        assert_eq!(geraete::lesen(&nachher).unwrap().unwrap().liste.len(), 1);
        bearbeitung::vergiss(NAME);
    }

    /// Absagen am Draht: 409 bei fremder Revision, 422 mit Satz, 400 bei falscher Form.
    #[tokio::test]
    async fn absagen_am_draht_tragen_code_und_satz() {
        let name = "GeraetTatenAbsage";
        let (o, revision) = ordner_mit_projekt("geraet-taten-absage", name);
        let antwort = sichern_mit_zufall(
            &o,
            &o.join("presets"),
            name,
            &serde_json::json!({"tat":"geraetAnlegen","art":"acidbass"}),
            "sha256:falsch",
            None,
            1,
        );
        assert_eq!(antwort.status(), StatusCode::CONFLICT);
        let antwort = sichern_mit_zufall(
            &o,
            &o.join("presets"),
            name,
            &serde_json::json!({"tat":"geraetAnlegen","art":"acidbass","besitzer":"deck:b"}),
            &revision,
            None,
            1,
        );
        assert_eq!(antwort.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let q = json_von(antwort).await;
        assert_eq!(q["code"], "notApplicable");
        assert_eq!(
            q["message"],
            "Beatgeräte gibt es nur im globalen Sequenzer."
        );
        let antwort = sichern_mit_zufall(
            &o,
            &o.join("presets"),
            name,
            &serde_json::json!({"tat":"geraetUmbenennen"}),
            &revision,
            None,
            1,
        );
        assert_eq!(antwort.status(), StatusCode::BAD_REQUEST);
        // Und der Eingang an `format=bearbeitung` führt hierher.
        let antwort = antwort_sichern_mit_format(
            &o,
            name,
            &rumpf(serde_json::json!({"tat":"geraetAnlegen","art":"acidbass"})),
            Some(&revision),
            ProjektFormat::Bearbeitung,
            None,
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        bearbeitung::vergiss(name);
    }

    #[tokio::test]
    async fn konflikt_ohne_inhalt_und_beide_leser_liefern_dasselbe_modell() {
        let name = "GeraetTatenKonfliktText";
        let (o, revision) = ordner_mit_projekt("geraet-taten-konflikt-text", name);
        let antwort = sichern_mit_zufall(
            &o,
            &o.join("presets"),
            name,
            &serde_json::json!({"tat":"geraetAnlegen","art":"acidbass","besitzer":"global"}),
            &revision,
            None,
            0x0000_0d0d,
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        let revision = json_von(antwort).await["revision"]
            .as_str()
            .unwrap()
            .to_string();
        let antwort = sichern_mit_zufall(
            &o,
            &o.join("presets"),
            name,
            &serde_json::json!({"tat":"geraetAnlegen","art":"acidbass","besitzer":"global"}),
            "sha256:falsch",
            None,
            1,
        );
        assert_eq!(antwort.status(), StatusCode::CONFLICT);
        let q = json_von(antwort).await;
        assert_eq!(q["revision"], revision.as_str());
        assert_eq!(q["konflikt"], true);
        assert!(
            q.as_object().is_some_and(|o| o.contains_key("inhalt")),
            "das Feld bleibt stehen"
        );
        assert!(
            q["inhalt"].is_null(),
            "der Konflikt trägt keinen Inhalt mehr"
        );
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        let text = stand.text().unwrap();
        assert!(!text.contains('\n'), "der Text ist kompakt");
        let aus_dem_text: crate::projekt::Project = serde_json::from_str(&text).unwrap();
        assert_eq!(
            serde_json::to_value(&stand.projekt).unwrap(),
            serde_json::to_value(&aus_dem_text).unwrap(),
            "das Modell ist das, das der Umweg über den Text liefert"
        );
        bearbeitung::vergiss(name);
    }

    #[test]
    fn nur_werte_solange_der_klang_je_muster_bleibt() {
        let mut alle = vec![vec![vec![false; 16]; 4]; 8];
        alle[0][0][0] = true;
        let mut ohne = crate::projekt::migration::migrate(
            &serde_json::json!({"sequenzer":{"stimmen":4,"bpm":120,"musterAlle":alle}}),
            "NurWerteMusterKlang",
        )
        .expect("Sequenzerprojekt");
        let anlegen =
            serde_json::json!({"tat":"geraetAnlegen","art":"acidbass","besitzer":"global"});
        let e = geraete::tat(&mut ohne, &anlegen, 0x1955_0a01).expect("Charon");
        let g = e.felder["geraet"]["id"].as_str().unwrap().to_string();
        let m = |i: usize| {
            ohne.global_sequencer.as_ref().unwrap().state.pattern_ids[i]
                .0
                .clone()
        };
        let (m2, m3) = (m(1), m(2));
        let werte = |muster: Option<&str>, wert: f64| {
            let mut w = serde_json::json!({"tat":"geraetWerte","geraet":g,
                "werte":{"bass":{"filter.resonance":wert}}});
            if let Some(muster) = muster {
                w["muster"] = serde_json::json!(muster);
            }
            w
        };
        let nach = |p: &crate::projekt::Project, w: &serde_json::Value| {
            let mut q = p.clone();
            geraete::tat(&mut q, w, 0).unwrap_or_else(|a| panic!("{w}: {a:?}"));
            q
        };
        let grund = werte(None, 0.3);
        assert!(
            nur_werte_tat(&grund, &ohne, &nach(&ohne, &grund)),
            "Grundklang ohne Teilbaum"
        );
        let erste = werte(Some(m2.as_str()), 0.4);
        let mit = nach(&ohne, &erste);
        assert!(
            geraete::musterklang::aktiv(&mit),
            "die Tat legt den Teilbaum an"
        );
        assert!(
            !nur_werte_tat(&erste, &ohne, &mit),
            "Teilbaum neu: neu planen"
        );
        let zweite = werte(Some(m2.as_str()), 0.6);
        assert!(nur_werte_tat(&zweite, &mit, &nach(&mit, &zweite)));
        assert!(
            nur_werte_tat(&grund, &mit, &nach(&mit, &grund)),
            "Grundklang neben dem Teilbaum"
        );
        let an = serde_json::json!({"tat":"musterKlang","muster":m3,"an":true});
        assert!(nur_werte_tat(&an, &mit, &nach(&mit, &an)));
        let von = serde_json::json!({"tat":"musterKlang","muster":m3,"von":m2});
        assert!(nur_werte_tat(&von, &mit, &nach(&mit, &von)));
        let aus = serde_json::json!({"tat":"musterKlang","muster":m2,"aus":true});
        let leer = nach(&mit, &aus);
        assert!(!geraete::musterklang::aktiv(&leer));
        assert!(
            !nur_werte_tat(&aus, &mit, &leer),
            "der letzte eigene Klang fällt: neu planen"
        );
        assert!(
            !nur_werte_tat(&anlegen, &ohne, &ohne),
            "Kontrolle: Struktur plant neu"
        );
    }

    #[test]
    fn eine_fahrt_wieder_an_plant_neu() {
        let mut alle = vec![vec![vec![false; 16]; 4]; 8];
        alle[0][0][0] = true;
        let mut p = crate::projekt::migration::migrate(
            &serde_json::json!({"sequenzer":{"stimmen":4,"bpm":120,"musterAlle":alle}}),
            "FahrtWiederAn",
        )
        .expect("Sequenzerprojekt");
        let anlegen =
            serde_json::json!({"tat":"geraetAnlegen","art":"acidbass","besitzer":"global"});
        let e = geraete::tat(&mut p, &anlegen, 0x1953_0a05).expect("Charon");
        let g = e.felder["geraet"]["id"].as_str().unwrap().to_string();
        let bahn = crate::projekt::AutomationLane {
            id: crate::projekt::ObjectId("probe:l".into()),
            target_id: crate::projekt::ObjectId(format!("{g}:bass")),
            effect_id: None,
            parameter: "filter.baseHz".into(),
            enabled: false,
            mode: crate::projekt::AutomationMode::Read,
            points: vec![crate::projekt::AutomationPoint {
                id: crate::projekt::ObjectId("probe:l:0".into()),
                at: crate::projekt::MusicalTime::ticks(0),
                value: 300.0,
                curve: "linear".into(),
            }],
            rhythmus: None,
        };
        p.patterns[0].automation_ids.push(bahn.id.clone());
        p.automation.push(bahn);
        p.validate().expect("gueltig mit ausgeschalteter Bahn");
        let nach = |w: &serde_json::Value| {
            let mut q = p.clone();
            geraete::tat(&mut q, w, 0).unwrap_or_else(|a| panic!("{w}: {a:?}"));
            q
        };
        let an = serde_json::json!({"tat":"geraetWerte","geraet":g,"fahrtenAn":["probe:l"]});
        assert!(
            !nur_werte_tat(&an, &p, &nach(&an)),
            "eine Fahrt wieder an: neu planen"
        );
        let werte = serde_json::json!({"tat":"geraetWerte","geraet":g,
            "werte":{"bass":{"filter.resonance":0.3}}});
        assert!(
            nur_werte_tat(&werte, &p, &nach(&werte)),
            "Kontrolle: reine Werte planen nicht neu"
        );
    }

    /// Ein eigenes Preset über den Draht: Der Server legt seine Werte bei, ein
    /// mitgeschicktes `eigenesPreset` gilt nicht, ein fehlendes ist eine Absage
    /// mit Satz, und `geaendert` misst sich danach am eigenen Preset.
    #[tokio::test]
    async fn ein_eigenes_preset_setzt_seine_werte_und_misst_geaendert_daran() {
        use crate::server::beatgeraete::presets;
        let name = "GeraetTatenEigen";
        let (o, revision) = ordner_mit_projekt("geraet-taten-eigen", name);
        let po = o.join("presets");
        let antwort = sichern_mit_zufall(
            &o,
            &po,
            name,
            &serde_json::json!({"tat":"geraetAnlegen","art":"acidbass","besitzer":"global"}),
            &revision,
            None,
            0x0000_00cc,
        );
        let q = json_von(antwort).await;
        let revision = q["revision"].as_str().unwrap().to_string();
        let geraet = q["geraet"]["id"].as_str().unwrap().to_string();
        let preset = "Säure ÄÖÜß <>&\"'";
        let datei = po
            .join("acidbass")
            .join(format!("{}.json", presets::dateiname(preset)));
        std::fs::create_dir_all(datei.parent().unwrap()).unwrap();
        std::fs::write(
            &datei,
            serde_json::json!({"version":1,"art":"acidbass","name":preset,"geaendertAm":1,
                "werte":{"bass":{"filter.resonance":0.95,"filter.baseHz":330}},
                "pegelDb":{"bass":-9}})
            .to_string(),
        )
        .unwrap();

        // Ein fehlendes Preset ist eine Absage, auch wenn der Client Werte mitschickt.
        let antwort = sichern_mit_zufall(
            &o,
            &po,
            name,
            &serde_json::json!({"tat":"geraetPreset","geraet":geraet,"quelle":"eigen",
                "kennung":"Gibt es nicht","eigenesPreset":{"werte":{"bass":{"filter.resonance":0.1}}}}),
            &revision,
            None,
            0,
        );
        assert_eq!(antwort.status(), StatusCode::UNPROCESSABLE_ENTITY);
        assert!(
            json_von(antwort).await["message"]
                .as_str()
                .unwrap()
                .contains("Gibt es nicht")
        );

        let antwort = sichern_mit_zufall(
            &o,
            &po,
            name,
            &serde_json::json!({"tat":"geraetPreset","geraet":geraet,"quelle":"eigen","kennung":preset}),
            &revision,
            None,
            0,
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        let q = json_von(antwort).await;
        assert_eq!(q["werte"]["bass"]["filter.resonance"], 0.95);
        assert_eq!(q["werte"]["bass"]["filter.baseHz"], 330.0);
        assert_eq!(
            q["werte"]["bass"]["acid.decaySeconds"], 0.18,
            "Vorgabe der Tafel"
        );
        assert_eq!(q["pegelDb"]["bass"], -9.0);
        assert_eq!(
            q["preset"],
            serde_json::json!({"quelle": "eigen", "kennung": preset, "geaendert": false})
        );
        let p = lies_kanonisch_in(&o, name).unwrap().unwrap().projekt;
        let g = &geraete::lesen(&p).unwrap().unwrap().liste[0];
        let h = g.preset.as_ref().unwrap();
        assert_eq!(
            (h.quelle.as_str(), h.kennung.as_str(), h.geaendert),
            ("eigen", preset, false)
        );

        // Ein Wert auf denselben Stand bleibt „nicht geändert“, ein anderer ist geändert.
        for (wert, geaendert) in [(0.95, false), (0.5, true)] {
            let antwort = sichern_mit_zufall(
                &o,
                &po,
                name,
                &serde_json::json!({"tat":"geraetWerte","geraet":geraet,
                    "werte":{"bass":{"filter.resonance":wert}}}),
                &lies_kanonisch_in(&o, name).unwrap().unwrap().revision,
                None,
                0,
            );
            assert_eq!(antwort.status(), StatusCode::OK);
            let p = lies_kanonisch_in(&o, name).unwrap().unwrap().projekt;
            let g = &geraete::lesen(&p).unwrap().unwrap().liste[0];
            assert_eq!(
                g.preset.as_ref().unwrap().geaendert,
                geaendert,
                "Wert {wert}"
            );
        }
        bearbeitung::vergiss(name);
    }

    #[tokio::test]
    async fn tat_auf_beschaedigter_hauptdatei_behaelt_den_gueltigen_vorgaenger() {
        let name = "GeraetTatenBeschaedigt";
        let (o, revision) = ordner_mit_projekt("geraet-taten-beschaedigt", name);
        let ziel = datei_in(&o, name).unwrap();
        let anlegen =
            serde_json::json!({"tat":"geraetAnlegen","art":"acidbass","besitzer":"global"});
        // Gesund: `.previous` sind danach die alten Bytes, die Hauptdatei ist kompakt.
        let alt = std::fs::read(&ziel).unwrap();
        let antwort = sichern_mit_zufall(
            &o,
            &o.join("presets"),
            name,
            &anlegen,
            &revision,
            None,
            0x11,
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        assert_eq!(std::fs::read(ablage::previous_path(&ziel)).unwrap(), alt);
        let neu = std::fs::read(&ziel).unwrap();
        assert!(!neu.contains(&b'\n'), "kompakt geschrieben");
        // Beschädigt: Das Modell kommt aus `.previous`, die Revision ist die der kaputten Bytes.
        std::fs::write(&ziel, b"{kaputt").unwrap();
        let stand = lies_kanonisch_in(&o, name).unwrap().unwrap();
        assert_eq!(stand.ursprung, "previous");
        let antwort = sichern_mit_zufall(
            &o,
            &o.join("presets"),
            name,
            &serde_json::json!({"tat":"geraetAnlegen","art":"acidbass","besitzer":"global"}),
            &stand.revision,
            None,
            0x22,
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        let vorgaenger = std::fs::read(ablage::previous_path(&ziel)).unwrap();
        assert_ne!(
            vorgaenger,
            b"{kaputt".to_vec(),
            "die kaputte Datei wurde nicht Vorgänger"
        );
        assert!(
            crate::projekt::migration::decode(std::str::from_utf8(&vorgaenger).unwrap(), "x")
                .is_ok(),
            "der Vorgänger bleibt ein gültiges Projekt"
        );
        let aufgehoben = std::fs::read_dir(o.pfad())
            .unwrap()
            .flatten()
            .any(|e| e.file_name().to_string_lossy().contains(".damaged-"));
        assert!(aufgehoben, "die kaputte Datei ist als Beleg aufgehoben");
        let jetzt = lies_kanonisch_in(&o, name).unwrap().unwrap();
        assert_eq!(jetzt.ursprung, "primary");
        bearbeitung::vergiss(name);
    }

    /// Der Zwischenspeicher geladener Projekte: Eine zweite Lesung derselben Bytes teilt das Modell (kein Parsen),
    /// eine Datei mit anderen Bytes wird neu gelesen. Kontrolle: Nach dem fremden Schreiben liefert der Leser den
    /// neuen Inhalt, nicht den gemerkten.
    #[test]
    fn zwischenspeicher_trifft_dieselben_bytes_und_liest_fremde_neu() {
        let name = "GeraetTatenZwischenspeicher";
        let (o, _) = ordner_mit_projekt("geraet-taten-zwischenspeicher", name);
        let ziel = datei_in(&o, name).unwrap();
        let lies = || {
            let schloss = schloss_fuer(&ziel);
            let _wache = schloss.lock().unwrap_or_else(|e| e.into_inner());
            let _p = ablage::acquire_project_lock(&ziel).unwrap();
            lies_gesperrt(&ziel).unwrap().unwrap()
        };
        let arbeit = ablage::plattenarbeit::stand();
        assert!(
            std::sync::Arc::ptr_eq(&lies().modell, &lies().modell),
            "dieselbe Datei, zweimal geladen"
        );
        assert_eq!(
            ablage::plattenarbeit::stand().seit(arbeit).gelesen,
            0,
            "der Schreiber hat das Modell hinterlassen; niemand muss die Datei lesen"
        );
        let vorher = lies();
        let mut fremd = Project::clone(&vorher.modell);
        fremd.name = "Von außen geändert".into();
        std::fs::write(&ziel, serde_json::to_string_pretty(&fremd).unwrap()).unwrap();
        let nachher = lies();
        assert_ne!(nachher.revision, vorher.revision);
        assert!(!std::sync::Arc::ptr_eq(&nachher.modell, &vorher.modell));
        assert_eq!(nachher.modell.name, "Von außen geändert");
        assert_ne!(
            vorher.modell.name, "Von außen geändert",
            "das gemerkte Modell blieb, wie es war"
        );
    }

    #[test]
    fn sitzungsende_raeumt_nur_den_eigenen_stapel() {
        let name = "GeraetTatenSitzungsende";
        let (o, revision) = ordner_mit_projekt("geraet-taten-sitzungsende", name);
        let anlegen =
            serde_json::json!({"tat":"geraetAnlegen","art":"acidbass","besitzer":"global"});
        let antwort = sichern_mit_zufall(
            &o,
            &o.join("presets"),
            name,
            &anlegen,
            &revision,
            Some(424_201),
            0x31,
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        let revision = lies_kanonisch_in(&o, name).unwrap().unwrap().revision;
        let antwort = sichern_mit_zufall(
            &o,
            &o.join("presets"),
            name,
            &anlegen,
            &revision,
            Some(424_202),
            0x32,
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        assert_eq!(bearbeitung::schluessel_der_sitzung(424_201), 1);
        assert_eq!(bearbeitung::schluessel_der_sitzung(424_202), 1);
        assert_eq!(
            bearbeitung::vergiss_sitzung(424_201),
            1,
            "ein Schritt verworfen"
        );
        assert_eq!(bearbeitung::schluessel_der_sitzung(424_201), 0);
        assert_eq!(
            bearbeitung::schluessel_der_sitzung(424_202),
            1,
            "die andere Sitzung bleibt"
        );
        bearbeitung::vergiss(name);
    }
}
