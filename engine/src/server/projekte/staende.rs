//! Frühere Stände lesen: `GET /projekt-staende` nennt sie, `GET /projekt-stand` liefert einen davon als kanonisches
//! Dokument.
//!
//! Nur lesend. Die Oberfläche öffnet einen Stand als Kopie unter eigenem Namen, auf demselben Weg wie jedes neue
//! Projekt. Das Stück selbst fasst hier nichts an.

use super::*;
use crate::projekt::staende;

#[derive(serde::Deserialize)]
pub(in crate::server) struct StandAnfrage {
    name: String,
    /// Die Kennung aus der Liste (`zeit_ms`).
    zeit: u64,
    #[serde(default)]
    token: String,
}

/// `GET /projekt-staende?name=…` — die früheren Stände eines Projekts, der neueste zuerst. Leer heißt: Es gibt keinen.
pub(in crate::server) async fn liste(
    State(state): State<Arc<AppState>>,
    Query(a): Query<NameAnfrage>,
) -> Response {
    let Some(pfad) = datei_von(&a.name).filter(|_| state.token_stimmt(&a.token)) else {
        return nichts();
    };
    let gelesen = state
        .ressourcen()
        .ausfuehren(projekt_io_bedarf(), move |_| {
            serde_json::to_string(&serde_json::json!({ "staende": staende::liste(&pfad) }))
        })
        .await;
    match gelesen {
        Ok(text) => json(text),
        Err(e) => nicht_gelesen(&e),
    }
}

/// `GET /projekt-stand?name=…&zeit=…` — ein früherer Stand als kanonisches Dokument.
pub(in crate::server) async fn lesen(
    State(state): State<Arc<AppState>>,
    Query(a): Query<StandAnfrage>,
) -> Response {
    let Some(pfad) = datei_von(&a.name).filter(|_| state.token_stimmt(&a.token)) else {
        return nichts();
    };
    let gelesen = state
        .ressourcen()
        .ausfuehren(projekt_io_bedarf(), move |_| {
            Ok::<_, String>(dokument(&pfad, a.zeit))
        })
        .await;
    match gelesen {
        Ok(Some(Ok(text))) => json(text),
        Ok(Some(Err(grund))) => (StatusCode::UNPROCESSABLE_ENTITY, grund).into_response(),
        Ok(None) => nichts(),
        Err(e) => nicht_gelesen(&e),
    }
}

fn nicht_gelesen(grund: &Brokerfehler) -> Response {
    error!(fehler = %grund, "Fruehere Staende nicht gelesen");
    (
        StatusCode::INTERNAL_SERVER_ERROR,
        "Frühere Stände nicht lesbar",
    )
        .into_response()
}

/// Ein Stand durch denselben Lader wie jede Projektdatei. `None`: Diesen Stand gibt es nicht (mehr).
fn dokument(hauptdatei: &Path, zeit_ms: u64) -> Option<Result<String, String>> {
    let stand = staende::pfad(hauptdatei, zeit_ms)?;
    let geladen = ablage::load(&stand, &hauptdatei.to_string_lossy());
    Some(geladen.and_then(|geladen| ablage::projekt_text(&geladen.project)))
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ein_stand_ist_das_dokument_von_frueher_und_geht_mit_dem_projekt() {
        let o = crate::testordner::Testordner::neu("staende-dienst");
        let name = "Stueck von gestern";
        let pfad = datei_in(o.pfad(), name).unwrap();
        let gestern = Project::with_id(ObjectId("test:gestern".into()), "Gestern".into());
        std::fs::write(&pfad, ablage::projekt_text(&gestern).unwrap()).unwrap();
        let mut heute = gestern.clone();
        heute.name = "Heute".into();
        ablage::save_locked(&pfad, &heute).unwrap();

        let [stand] = staende::liste(&pfad)[..] else {
            panic!("genau ein Stand");
        };
        let text = dokument(&pfad, stand.zeit_ms).unwrap().unwrap();
        assert_eq!(serde_json::from_str::<Project>(&text).unwrap(), gestern);
        assert!(dokument(&pfad, stand.zeit_ms + 1).is_none());

        assert!(loesche_in(o.pfad(), name));
        assert!(dokument(&pfad, stand.zeit_ms).is_none());
        assert!(!o.join("staende").join(name).exists());
    }
}
