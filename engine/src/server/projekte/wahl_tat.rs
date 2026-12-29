//! `musterWahl` an `PUT /projekt?…&format=bearbeitung`: welches Muster gezeigt wird, welches klingt und ob die Kette
//! gilt.
//!
//! Kein Schritt des Verlaufs, keine neue Planung, keine neue Bearbeitungsnummer. Die Wahl ist keine Bearbeitung;
//! gespielt wird sie über den Befehl `seqZeitlinieAktivieren`, diese Tat schreibt sie nur hinterher in die Datei.

use super::*;
use crate::commands::Seqadresse;
use crate::deck::DeckId;
use crate::projekt::mustertempo;
use crate::server::ws::spielwahl::{self, zustand_mut};

pub(super) const TAT: &str = "musterWahl";

const FORM: &str = "musterWahl braucht seqDeck (a bis p oder null) und mindestens eines von gewaehlt, spielt (Musterkennung) und kette (true oder false)";

struct Wunsch {
    deck: Option<DeckId>,
    gewaehlt: Option<ObjectId>,
    spielt: Option<ObjectId>,
    kette: Option<bool>,
}

/// `seqDeck` einer Tat: fehlt es oder ist es `null`, der globale Sequenzer, sonst ein Deck a bis p. `None`: falsche Form.
pub(super) fn adresse(wert: &serde_json::Value) -> Option<Option<DeckId>> {
    use serde_json::Value;
    match wert.get("seqDeck") {
        None | Some(Value::Null) => Some(None),
        Some(Value::String(s)) => DeckId::von_kurz(s).map(Some),
        Some(_) => None,
    }
}

fn wunsch(wert: &serde_json::Value) -> Option<Wunsch> {
    use serde_json::Value;
    let deck = adresse(wert)?;
    let kennung = |feld: &str| match wert.get(feld) {
        None | Some(Value::Null) => Some(None),
        Some(Value::String(s)) => Some(Some(ObjectId(s.clone()))),
        Some(_) => None,
    };
    let kette = match wert.get("kette") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(b)) => Some(*b),
        Some(_) => return None,
    };
    let w = Wunsch {
        deck,
        gewaehlt: kennung("gewaehlt")?,
        spielt: kennung("spielt")?,
        kette,
    };
    (w.gewaehlt.is_some() || w.spielt.is_some() || w.kette.is_some()).then_some(w)
}

/// Setzt die Wahl. `Ok(false)`, wenn das Dokument sie schon trägt.
fn anwenden(projekt: &mut Project, w: &Wunsch) -> Result<bool, String> {
    let zustand = zustand_mut(projekt, w.deck)
        .ok_or("An dieser Adresse gibt es im Projekt keinen Sequenzer")?;
    for muster in [&w.gewaehlt, &w.spielt].into_iter().flatten() {
        if !zustand.pattern_ids.contains(muster) {
            return Err(format!(
                "Das Muster {} gehört nicht zu diesem Sequenzer",
                muster.0
            ));
        }
    }
    if w.kette == Some(true) && zustand.chain.is_empty() {
        return Err("Die Kette hat noch kein Glied".into());
    }
    let vorher = (
        zustand.selected_pattern_id.clone(),
        zustand.playing_pattern_id.clone(),
        zustand.chain_enabled,
    );
    if let Some(id) = &w.gewaehlt {
        zustand.selected_pattern_id = id.clone();
    }
    if let Some(id) = &w.spielt {
        zustand.playing_pattern_id = id.clone();
    }
    if let Some(kette) = w.kette {
        zustand.chain_enabled = kette;
    }
    let geaendert = vorher
        != (
            zustand.selected_pattern_id.clone(),
            zustand.playing_pattern_id.clone(),
            zustand.chain_enabled,
        );
    pruefe_kettentempo(projekt, w.deck)?;
    Ok(geaendert)
}

/// Eine eingeschaltete Kette spielt in einem Tempo. Gefragt nach dem Ändern und vor dem Schreiben: So ist es eine
/// Absage mit Satz und kein Fehler der Ablage.
pub(super) fn pruefe_kettentempo(projekt: &Project, deck: Option<DeckId>) -> Result<(), String> {
    match spielwahl::zustand(projekt, deck) {
        Some(stand) => mustertempo::folge(projekt, stand).map(|_| ()),
        None => Ok(()),
    }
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
        return konflikt_ohne_inhalt(Some(&stand.revision));
    }
    let mut projekt = Project::clone(&stand.modell);
    let geaendert = match anwenden(&mut projekt, &w) {
        Ok(geaendert) => geaendert,
        Err(grund) => {
            return bearbeitung_absage(&bearbeitung::EditError {
                code: bearbeitung::EditErrorCode::NotApplicable,
                message: grund,
                expected_revision: None,
                current_revision: None,
            });
        }
    };
    let edit_revision = projekt.edit_revision;
    // Steht die Wahl schon da, gibt es nichts zu schreiben — die Quittung ist trotzdem die der Tat.
    let revision = if geaendert {
        match schreibe_kanonisch_gesperrt(ordner, name, &ziel, &projekt, Some(&stand)) {
            Ok(revision) => revision,
            Err(SchreibFehler::Konflikt { revision, .. }) => {
                return konflikt_ohne_inhalt(revision.as_deref());
            }
            Err(SchreibFehler::Variante(write)) => return favoriten::response(*write, sitzung),
            Err(SchreibFehler::NameVerboten) => return nichts(),
            Err(SchreibFehler::Platte(grund)) => {
                error!(name, %grund, "Musterwahl nicht geschrieben");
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
    if geaendert {
        // Der Verlauf rückt nur seine Revision nach: Zurück und Vor gelten weiter, ohne einen Schritt mehr.
        bearbeitung::revision_nachziehen(name, &revision);
        let adresse = w.deck.map_or(Seqadresse::Global, Seqadresse::Deck);
        let spielwahl = Spielwahl::neu(w.spielt.map(|id| id.0), w.kette);
        melde_geschrieben_wahl(
            name,
            erwartet,
            &revision,
            sitzung,
            spielwahl.map(|x| (adresse.index(), x)),
        );
    }
    info!(name, %revision, geaendert, "Musterwahl gesichert");
    let mut rumpf = bearbeitung_stand(&bearbeitung::stats(name, sitzung));
    rumpf["revision"] = serde_json::Value::String(revision.clone());
    rumpf["editRevision"] = serde_json::json!(edit_revision);
    rumpf["tat"] = serde_json::Value::String(TAT.into());
    rumpf["bearbeitung"] = serde_json::Value::String("nichts".into());
    mit_edit_revision(
        json_bearbeitung(rumpf.to_string(), &revision),
        edit_revision,
    )
}

/// Die Absage bei fremdem Stand ohne das ganze Projekt darin: Beide Clients holen danach den Stand selbst.
pub(super) fn konflikt_ohne_inhalt(revision: Option<&str>) -> Response {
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
    use crate::server::ws::spielwahl::zustand;

    fn projekt(name: &str) -> Project {
        let mut alle = vec![vec![vec![false; 16]; 4]; 8];
        alle[0][0][0] = true;
        migration::migrate(
            &serde_json::json!({"sequenzer":{"stimmen":4,"bpm":120,"musterAlle":alle}}),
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

    /// Die Regel in einem Lauf: Die Datei trägt die Wahl, der Verlauf zählt keinen Schritt und behält seine, die
    /// Bearbeitungsnummer steht. Kontrolle: Dieselbe Wahl über das ganze Dokument schreibt eine neue Nummer.
    #[tokio::test]
    async fn die_wahl_steht_in_der_datei_und_ist_kein_schritt() {
        let name = "MusterWahlKeinSchritt";
        let o = crate::testordner::Testordner::neu("muster-wahl-kein-schritt");
        let p = projekt(name);
        let r0 = anlegen_fuer_test(&o, name, &p);
        let ids: Vec<String> = zustand(&p, None)
            .unwrap()
            .pattern_ids
            .iter()
            .map(|id| id.0.clone())
            .collect();
        // Ein echter Schritt davor: Er muss nach der Wahl noch zurückgehen.
        let note = serde_json::to_value(&p.patterns[0].notes[0]).unwrap();
        let mut hoeher = note.clone();
        hoeher["pitch"] = serde_json::json!(41);
        let q = json_von(tat(
            &o,
            name,
            serde_json::json!({"tat":"notenAendern","ziel":{"muster":ids[0]},"geltung":"quelle","setzen":[hoeher]}),
            &r0,
        ))
        .await;
        assert_eq!(q["rueckgaengig"], 1);
        let r1 = q["revision"].as_str().unwrap().to_string();
        let nummer = lies_kanonisch_in(&o, name)
            .unwrap()
            .unwrap()
            .projekt
            .edit_revision;

        let antwort = tat(
            &o,
            name,
            serde_json::json!({"tat":"musterWahl","seqDeck":null,"gewaehlt":ids[4],"spielt":ids[4],"kette":false}),
            &r1,
        );
        assert_eq!(antwort.status(), StatusCode::OK);
        let q = json_von(antwort).await;
        assert_eq!(q["rueckgaengig"], 1, "kein Schritt mehr");
        assert_eq!(q["editRevision"], serde_json::json!(nummer));
        let r2 = q["revision"].as_str().unwrap().to_string();
        assert_ne!(r2, r1, "die Datei hat sich geändert");
        let jetzt = lies_kanonisch_in(&o, name).unwrap().unwrap();
        assert_eq!(jetzt.revision, r2);
        assert_eq!(jetzt.projekt.edit_revision, nummer);
        let z = zustand(&jetzt.projekt, None).unwrap();
        assert_eq!(z.selected_pattern_id.0, ids[4]);
        assert_eq!(z.playing_pattern_id.0, ids[4]);

        // Zurück nimmt die Note, nicht die Ansicht.
        let antwort = tat(&o, name, serde_json::json!({"tat":"rueckgaengig"}), &r2);
        assert_eq!(antwort.status(), StatusCode::OK);
        let nachher = lies_kanonisch_in(&o, name).unwrap().unwrap().projekt;
        assert_eq!(
            nachher.patterns[0].notes[0].pitch,
            p.patterns[0].notes[0].pitch
        );
        assert_eq!(
            zustand(&nachher, None).unwrap().selected_pattern_id.0,
            ids[4],
            "die Ansicht bleibt, wo der Mensch sie hat"
        );
        bearbeitung::vergiss(name);
    }

    /// Dieselbe Wahl noch einmal schreibt nichts; eine fremde Revision und ein fremdes Muster sagen ab.
    #[tokio::test]
    async fn gleiche_wahl_schreibt_nicht_und_absagen_tragen_ihren_grund() {
        let name = "MusterWahlAbsage";
        let o = crate::testordner::Testordner::neu("muster-wahl-absage");
        let p = projekt(name);
        let r0 = anlegen_fuer_test(&o, name, &p);
        let erstes = zustand(&p, None).unwrap().pattern_ids[0].0.clone();
        let q = json_von(tat(
            &o,
            name,
            serde_json::json!({"tat":"musterWahl","gewaehlt":erstes,"spielt":erstes}),
            &r0,
        ))
        .await;
        assert_eq!(q["revision"], serde_json::json!(r0), "nichts geschrieben");
        let antwort = tat(
            &o,
            name,
            serde_json::json!({"tat":"musterWahl","gewaehlt":erstes}),
            "sha256:fremd",
        );
        assert_eq!(antwort.status(), StatusCode::CONFLICT);
        assert_eq!(json_von(antwort).await["inhalt"], serde_json::Value::Null);
        for (wert, lage) in [
            (
                serde_json::json!({"tat":"musterWahl","gewaehlt":"fort"}),
                StatusCode::UNPROCESSABLE_ENTITY,
            ),
            (
                serde_json::json!({"tat":"musterWahl","kette":true}),
                StatusCode::UNPROCESSABLE_ENTITY,
            ),
            (
                serde_json::json!({"tat":"musterWahl","seqDeck":"b","gewaehlt":erstes}),
                StatusCode::UNPROCESSABLE_ENTITY,
            ),
            (
                serde_json::json!({"tat":"musterWahl"}),
                StatusCode::BAD_REQUEST,
            ),
            (
                serde_json::json!({"tat":"musterWahl","kette":"ja"}),
                StatusCode::BAD_REQUEST,
            ),
        ] {
            assert_eq!(tat(&o, name, wert.clone(), &r0).status(), lage, "{wert}");
        }
        assert_eq!(
            lies_kanonisch_in(&o, name).unwrap().unwrap().revision,
            r0,
            "keine Absage hat geschrieben"
        );
        bearbeitung::vergiss(name);
    }

    /// Eine Kette aus Mustern mit verschiedenem Tempo geht nicht an: Die Absage nennt beide Tempi, geschrieben ist nichts.
    /// Kontrolle: Mit demselben Tempo geht sie an.
    #[tokio::test]
    async fn eine_kette_mit_zwei_tempi_geht_nicht_an() {
        let name = "MusterWahlKettentempo";
        let o = crate::testordner::Testordner::neu("muster-wahl-kettentempo");
        let mut p = projekt(name);
        let stand = &mut p.global_sequencer.as_mut().unwrap().state;
        let ids = stand.pattern_ids.clone();
        stand.chain = ids[..2]
            .iter()
            .map(|id| crate::projekt::PatternRepeat::new(id.clone(), 1))
            .collect();
        stand.chain_enabled = false;
        p.patterns
            .iter_mut()
            .find(|m| m.id == ids[1])
            .unwrap()
            .tempo_bpm = Some(159.4);
        let r0 = anlegen_fuer_test(&o, name, &p);
        let an = serde_json::json!({"tat":"musterWahl","kette":true});
        let antwort = tat(&o, name, an.clone(), &r0);
        assert_eq!(antwort.status(), StatusCode::UNPROCESSABLE_ENTITY);
        let bytes = axum::body::to_bytes(antwort.into_body(), usize::MAX)
            .await
            .unwrap();
        let satz = String::from_utf8_lossy(&bytes);
        assert!(satz.contains("120 und 159,4 BPM"), "{satz}");
        let da = lies_kanonisch_in(&o, name).unwrap().unwrap();
        assert_eq!(da.revision, r0, "geschrieben ist nichts");
        // Das Muster selbst lässt sich wählen; sein Tempo wechselt mit.
        let wahl = serde_json::json!({"tat":"musterWahl","gewaehlt":ids[1],"spielt":ids[1]});
        assert_eq!(tat(&o, name, wahl, &r0).status(), StatusCode::OK);

        let mut gleich = da.projekt;
        gleich
            .patterns
            .iter_mut()
            .find(|m| m.id == ids[1])
            .unwrap()
            .tempo_bpm = Some(120.0);
        let name = "MusterWahlKettentempoGleich";
        let r0 = anlegen_fuer_test(&o, name, &gleich);
        assert_eq!(tat(&o, name, an, &r0).status(), StatusCode::OK);
        bearbeitung::vergiss(name);
        bearbeitung::vergiss("MusterWahlKettentempo");
    }
}
