//! Echte Objektkennungen nach einer nativen Schnittabsicht, keine Lageheuristik.
use crate::projekt::{ObjectId, Project};
use serde_json::{Value, json};

pub(super) fn ergebnis(vorher: &Project, nachher: &Project) -> Value {
    let clips: Vec<_> = nachher
        .clips
        .iter()
        .filter(|c| !vorher.clips.iter().any(|alt| alt == *c))
        .map(|c| c.id.clone())
        .collect();
    let clips_weg: Vec<_> = vorher
        .clips
        .iter()
        .filter(|c| !nachher.clips.iter().any(|neu| neu.id == c.id))
        .map(|c| c.id.clone())
        .collect();
    let spuren: Vec<_> = nachher
        .tracks
        .iter()
        .filter(|t| !vorher.tracks.iter().any(|alt| alt == *t))
        .map(|t| t.id.clone())
        .collect();
    let spuren_weg: Vec<_> = vorher
        .tracks
        .iter()
        .filter(|t| !nachher.tracks.iter().any(|neu| neu.id == t.id))
        .map(|t| t.id.clone())
        .collect();
    let alt = vorher
        .arrangements
        .iter()
        .find(|a| a.id == vorher.root_arrangement_id);
    let neu = nachher
        .arrangements
        .iter()
        .find(|a| a.id == nachher.root_arrangement_id);
    let marken: Vec<ObjectId> = neu
        .into_iter()
        .flat_map(|a| &a.markers)
        .filter(|m| {
            !alt.into_iter()
                .flat_map(|a| &a.markers)
                .any(|old| old == *m)
        })
        .map(|m| m.id.clone())
        .collect();
    let marken_weg: Vec<ObjectId> = alt
        .into_iter()
        .flat_map(|a| &a.markers)
        .filter(|m| {
            !neu.into_iter()
                .flat_map(|a| &a.markers)
                .any(|new| new.id == m.id)
        })
        .map(|m| m.id.clone())
        .collect();
    let alte_effekte: Vec<_> = vorher
        .tracks
        .iter()
        .flat_map(|t| t.channel.effects.iter().map(move |e| (&t.id, e)))
        .collect();
    let neue_effekte: Vec<_> = nachher
        .tracks
        .iter()
        .flat_map(|t| t.channel.effects.iter().map(move |e| (&t.id, e)))
        .collect();
    let effekte: Vec<ObjectId> = neue_effekte
        .iter()
        .filter(|(spur, e)| {
            !alte_effekte
                .iter()
                .any(|(alte_spur, alt)| alte_spur == spur && alt.id == e.id)
        })
        .map(|(_, e)| e.id.clone())
        .collect();
    let effekte_weg: Vec<ObjectId> = alte_effekte
        .iter()
        .filter(|(spur, e)| {
            !neue_effekte
                .iter()
                .any(|(neue_spur, neu)| neue_spur == spur && neu.id == e.id)
        })
        .map(|(_, e)| e.id.clone())
        .collect();
    let effekte_geaendert: Vec<ObjectId> = neue_effekte
        .iter()
        .filter(|(spur, e)| {
            alte_effekte
                .iter()
                .any(|(alte_spur, alt)| alte_spur == spur && alt.id == e.id && *alt != *e)
        })
        .map(|(_, e)| e.id.clone())
        .collect();
    let mut aenderte: Vec<ObjectId> = Vec::new();
    for track in vorher.tracks.iter().chain(nachher.tracks.iter()) {
        let alt = vorher
            .tracks
            .iter()
            .find(|t| t.id == track.id)
            .map(|t| &t.channel.effects);
        let neu = nachher
            .tracks
            .iter()
            .find(|t| t.id == track.id)
            .map(|t| &t.channel.effects);
        if alt != neu {
            aenderte.push(track.id.clone());
            aenderte.extend(
                alt.into_iter()
                    .flat_map(|es| es.iter().map(|e| e.id.clone())),
            );
            aenderte.extend(
                neu.into_iter()
                    .flat_map(|es| es.iter().map(|e| e.id.clone())),
            );
        }
    }
    aenderte.sort();
    aenderte.dedup();
    json!({"clipIds":clips,"clipsEntfernt":clips_weg,"spurIds":spuren,"spurenEntfernt":spuren_weg,"markenIds":marken,"markenEntfernt":marken_weg,"effektId":effekte.first(),"effektIds":effekte,"effekteEntfernt":effekte_weg,"effekteGeaendert":effekte_geaendert,"aenderteIds":aenderte})
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn altkennungen_am_selben_ort_werden_nicht_verwechselt() {
        let raw = json!({"v":2,"tempo":120,"spuren":[{}],"clips":[
            {"id":"a","pfad":"a.wav","spur":0,"startTakt":0,"laengeTakte":1},
            {"id":"b","pfad":"b.wav","spur":0,"startTakt":0,"laengeTakte":1}]});
        let p = crate::projekt::migration::migrate(&raw, "AltIdProbe").unwrap();
        let ordner = crate::testordner::Testordner::neu("schnitt-native-altids");
        super::super::schreibe_gepruef_in(&ordner, "AltIdProbe", &raw.to_string(), None).unwrap();
        let mut ids = [ObjectId("b".into()), ObjectId("a".into())];
        super::super::uebersetze_clipkennungen(&mut ids, &p, &ordner, "AltIdProbe");
        assert_eq!(
            ids[0],
            crate::projekt::migration::cut_clip_id(&p, &raw["clips"][1], 1)
        );
        assert_eq!(
            ids[1],
            crate::projekt::migration::cut_clip_id(&p, &raw["clips"][0], 0)
        );
        assert_ne!(ids[0], ids[1]);
    }

    #[tokio::test]
    async fn native_schnitttat_laeuft_durch_revision_ids_und_echten_undo_dienst() {
        let raw = json!({"v":2,"tempo":120,"spuren":[{}],"clips":[
            {"id":"a","pfad":"a.wav","spur":0,"startTakt":0,"laengeTakte":1},
            {"id":"b","pfad":"b.wav","spur":0,"startTakt":0,"laengeTakte":1}]});
        let ordner = crate::testordner::Testordner::neu("schnitt-native-cas-undo");
        let name = "NativeSchnittUndo";
        let rev = super::super::schreibe_gepruef_in(&ordner, name, &raw.to_string(), None).unwrap();
        let vorher = super::super::lies_kanonisch_in(&ordner, name)
            .unwrap()
            .unwrap()
            .projekt;
        let b = crate::projekt::migration::cut_clip_id(&vorher, &raw["clips"][1], 1);
        let antwort = super::super::antwort_bearbeitung_sichern(
            &ordner,
            name,
            &json!({"tat":"clipTeilen","clip":"b","beiTakt":0.5}).to_string(),
            Some(&rev),
            Some(67),
        );
        assert_eq!(antwort.status(), axum::http::StatusCode::OK);
        let bytes = axum::body::to_bytes(antwort.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let quittung: Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(quittung["bearbeitung"], "gemerkt");
        assert_eq!(quittung["clipIds"].as_array().unwrap().len(), 2);
        assert!(quittung["clipIds"].as_array().unwrap().contains(&json!(b)));
        let nachher = super::super::lies_kanonisch_in(&ordner, name)
            .unwrap()
            .unwrap()
            .projekt;
        assert_eq!(
            nachher.clips[0], vorher.clips[0],
            "Der Clip am gleichen Ort wird nicht verwechselt"
        );
        assert_eq!(nachher.clips.len(), 3);
        let konflikt = super::super::antwort_bearbeitung_sichern(
            &ordner,
            name,
            &json!({"tat":"clipLoeschen","clip":b}).to_string(),
            Some(&rev),
            Some(67),
        );
        assert_eq!(konflikt.status(), axum::http::StatusCode::CONFLICT);
        let undo = super::super::antwort_bearbeitung_sichern(
            &ordner,
            name,
            r#"{"tat":"rueckgaengig"}"#,
            quittung["revision"].as_str(),
            Some(67),
        );
        assert_eq!(undo.status(), axum::http::StatusCode::OK);
        let zurueck = super::super::lies_kanonisch_in(&ordner, name)
            .unwrap()
            .unwrap()
            .projekt;
        assert_eq!(
            crate::projekt::bearbeitung::inhalt(&zurueck),
            crate::projekt::bearbeitung::inhalt(&vorher)
        );
    }

    #[tokio::test]
    async fn native_effekttat_hat_cas_undo_und_stabile_quittungskennungen() {
        let raw = json!({"v":2,"tempo":120,"spuren":[{},{}],"clips":[]});
        let ordner = crate::testordner::Testordner::neu("schnitt-native-effekt-cas");
        let name = "NativeEffektUndo";
        let rev = super::super::schreibe_gepruef_in(&ordner, name, &raw.to_string(), None).unwrap();
        let vorher = super::super::lies_kanonisch_in(&ordner, name)
            .unwrap()
            .unwrap()
            .projekt;
        let spur = vorher.tracks[0].id.clone();
        let antwort = super::super::antwort_bearbeitung_sichern(
            &ordner,
            name,
            &json!({"tat":"effektAnlegen","spurId":spur,"art":"echo"}).to_string(),
            Some(&rev),
            Some(83),
        );
        assert_eq!(antwort.status(), axum::http::StatusCode::OK);
        let bytes = axum::body::to_bytes(antwort.into_body(), 1024 * 1024)
            .await
            .unwrap();
        let quittung: Value = serde_json::from_slice(&bytes).unwrap();
        let effekt_id = quittung["effektId"].as_str().expect("neue echte Effekt-ID");
        assert_eq!(quittung["effektIds"][0], effekt_id);
        assert!(
            quittung["aenderteIds"]
                .as_array()
                .unwrap()
                .contains(&json!(spur))
        );
        let nachher = super::super::lies_kanonisch_in(&ordner, name)
            .unwrap()
            .unwrap()
            .projekt;
        assert_eq!(nachher.tracks[0].channel.effects[0].id.0, effekt_id);
        let konflikt = super::super::antwort_bearbeitung_sichern(
            &ordner,
            name,
            &json!({"tat":"effektEntfernen","spurId":spur,"effektId":effekt_id}).to_string(),
            Some(&rev),
            Some(83),
        );
        assert_eq!(konflikt.status(), axum::http::StatusCode::CONFLICT);
        let undo = super::super::antwort_bearbeitung_sichern(
            &ordner,
            name,
            r#"{"tat":"rueckgaengig"}"#,
            quittung["revision"].as_str(),
            Some(83),
        );
        assert_eq!(undo.status(), axum::http::StatusCode::OK);
        let zurueck = super::super::lies_kanonisch_in(&ordner, name)
            .unwrap()
            .unwrap()
            .projekt;
        assert!(zurueck.tracks[0].channel.effects.is_empty());
        assert_eq!(
            crate::projekt::bearbeitung::inhalt(&zurueck),
            crate::projekt::bearbeitung::inhalt(&vorher)
        );
    }
}
