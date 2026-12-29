use super::*;
use crate::{
    analyze::umx,
    ressourcen::trennung::instrumente::{self, InstrumentResult},
};
use axum::{
    extract::{Query, State},
    http::{StatusCode, header},
    response::{IntoResponse, Response},
};

/// Die Statusroute hasht keine Gewichte auf einem HTTP-Worker. Die vollstaendige
/// Pruefung geschieht unter dem Brokerbudget vor jeder echten Inferenz.
pub(super) async fn status(
    State(state): State<Arc<crate::server::AppState>>,
    Query(query): Query<StemsAnfrage>,
) -> Response {
    if !state.token_stimmt(&query.token) {
        return (StatusCode::NOT_FOUND, "Datei nicht lesbar").into_response();
    }
    let directory = umx::model::directory();
    let installed = directory.join("bereit.json").is_file()
        && umx::model::TARGETS
            .iter()
            .all(|target| directory.join(format!("{target}.humx")).is_file());
    (
        [(header::CACHE_CONTROL, "private, no-cache")],
        axum::Json(serde_json::json!({
            "anbieter": "umxhq", "profil": umx::PROFILE, "modellRevision": 1, "installiert": installed,
            "pruefung": "SHA-256 vor jeder Rechnung im Analyseauftrag",
            "grund": if installed { String::new() } else { umx::model::missing(&directory) },
            "modellordner": directory, "aktiv": crate::ressourcen::trennung::aktiv(),
            "instrumente": umx::model::TARGETS, "arbeitBudgetBytes": umx::WORK_BYTES,
            "fensterFramesMax": umx::MAX_FRAMES,
            "fensterSekundenMax": umx::MAX_SECONDS,
        })),
    )
        .into_response()
}

pub(super) async fn trennen(
    State(state): State<Arc<crate::server::AppState>>,
    Query(query): Query<TrennAnfrage>,
) -> Response {
    if !state.token_stimmt(&query.token) {
        return (StatusCode::NOT_FOUND, "Datei nicht lesbar").into_response();
    }
    if query
        .anbieter
        .as_deref()
        .is_some_and(|name| name != "umxhq")
    {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            "Dieser Auftrag trennt mit UMX-HQ.",
        )
            .into_response();
    }
    if !crate::ressourcen::trennung::aktiv() {
        return (
            StatusCode::FORBIDDEN,
            "Die Quellentrennung ist ausgeschaltet.",
        )
            .into_response();
    }
    let directory = umx::model::directory();
    if !directory.join("bereit.json").is_file() {
        return (
            StatusCode::UNPROCESSABLE_ENTITY,
            umx::model::missing(&directory),
        )
            .into_response();
    }
    let choice = Materialwahl {
        von_s: query.von_s,
        bis_s: query.bis_s,
    };
    if let Err(e) = choice.pruefen() {
        return (StatusCode::BAD_REQUEST, e.to_string()).into_response();
    }
    let allowed = match crate::server::ws::pfad_erlaubt(&PathBuf::from(&query.pfad), &state) {
        Ok(path) => path,
        Err(error) => return (StatusCode::NOT_FOUND, error).into_response(),
    };
    let intent = query.auftrag.filter(|n| *n > 0).map(|generation| Absicht {
        bereich: STEMS_BEREICH.to_string(),
        generation,
    });
    match job(state.ressourcen(), allowed, directory, choice, intent).await {
        Ok(mut result) => {
            let response = (
                [(header::CACHE_CONTROL, "private, no-cache")],
                axum::Json(serde_json::json!(&result)),
            )
                .into_response();
            result.keep_files();
            response
        }
        Err(
            e @ (Brokerfehler::Ueberholt
            | Brokerfehler::Abgebrochen
            | Brokerfehler::Abgewiesen(crate::ressourcen::Ablehnung::UeberholteAbsicht)),
        ) => (StatusCode::CONFLICT, e.to_string()).into_response(),
        Err(error) => auftragsfehler_antwort(&error),
    }
}

/// Wonach `POST /stems-instrumente-verwerfen` gefragt wird.
#[derive(serde::Deserialize)]
pub(super) struct VerwerfAnfrage {
    pfad: String,
    #[serde(default)]
    token: String,
}

/// Entfernt eine Ergebnisdatei, die die Oberflaeche nicht uebernommen hat:
/// Die Uebernahme ist gescheitert (Clip weg, Bereich passt nicht, Spurgrenze),
/// also verweist kein Projekt auf sie. Nur Dateien der Art `umxhq` direkt im
/// Ordner der abgeleiteten Quellen; alles andere bleibt, mit einem Satz.
pub(super) async fn verwerfen(
    State(state): State<Arc<crate::server::AppState>>,
    Query(query): Query<VerwerfAnfrage>,
) -> Response {
    if !state.token_stimmt(&query.token) {
        return (StatusCode::NOT_FOUND, "Datei nicht lesbar").into_response();
    }
    let path = PathBuf::from(&query.pfad);
    match instrumente::discard(&path) {
        Ok(bytes) => {
            crate::server::abgeleitet_aufraeumen::zettel_entfernen(&path);
            (
                [(header::CACHE_CONTROL, "private, no-cache")],
                axum::Json(serde_json::json!({ "entfernt": true, "bytes": bytes })),
            )
                .into_response()
        }
        Err(grund) => (StatusCode::UNPROCESSABLE_ENTITY, grund).into_response(),
    }
}

async fn job(
    broker: &Laufzeitbroker,
    path: PathBuf,
    directory: PathBuf,
    choice: Materialwahl,
    intent: Option<Absicht>,
) -> Result<InstrumentResult, Brokerfehler> {
    let source = broker.quelle_halten(&path, Jobklasse::Analyse).await?;
    let version = source.fassung().clone();
    let parameters = digest_u64(&[
        0x554d584851,
        1,
        sekunden_bits(choice.von_s.unwrap_or(0.0)),
        sekunden_bits(choice.bis_s.unwrap_or(0.0)),
    ]);
    let source_version = material_quellenfassung(&version).map_err(arbeitsfehler)?;
    let stem = path
        .file_stem()
        .map(|s| crate::schnitt::sicherer_name(&s.to_string_lossy()))
        .unwrap_or_else(|| "quelle".into());
    let stamp = std::time::SystemTime::now()
        .duration_since(std::time::UNIX_EPOCH)
        .map_err(arbeitsfehler)?
        .as_nanos() as u64;
    static NEXT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(1);
    let serial = NEXT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    let name = digest_u64(&[parameters, version.namensabdruck(), stamp, serial]);
    let demand = Bedarf {
        klasse: Jobklasse::Analyse,
        cpu_einheiten: 1,
        io_einheiten: 1,
        bytes_spitze: umx::WORK_BYTES,
        bytes_ergebnis_max: 0,
        // Dateipublikation ist Einmalarbeit. Kein Cache darf die Dateiwache eines
        // verworfenen Ergebnisses festhalten.
        ergebnis: None,
        absicht: intent,
    };
    // Die Art steht im Namen: `{quelle}-umxhq-{ziel}-{16 hex}.wav`.
    let targets = umx::model::TARGETS.map(|target| {
        crate::ressourcen::trennung::ordner().join(instrumente::file_name(&stem, target, name))
    });
    broker
        .ausfuehren(demand, move |ticket| {
            instrumente::write(
                &source,
                source_version,
                &targets,
                &directory,
                choice,
                &mut || ticket.soll_abbrechen(),
            )
        })
        .await
}

#[cfg(test)]
mod tests {
    use super::*;

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn umxhq_broker_kleines_budget_erreicht_die_modellpruefung() {
        let folder = crate::testordner::Testordner::neu("umxhq-broker");
        let source = folder.join("quelle.wav");
        crate::ressourcen::spektrogramm::schreibe_wav_temp(
            &source,
            &[0.25; 4096],
            44100,
            &mut || false,
        )
        .unwrap();
        let broker = Laufzeitbroker::speicherschonend();
        let result = job(
            &broker,
            source,
            folder.join("fehlende-modelle"),
            Materialwahl::default(),
            None,
        )
        .await;
        match result {
            Err(Brokerfehler::Arbeit(message)) => {
                assert!(message.contains("nicht verfügbar:"), "{message}")
            }
            Err(other) => panic!("Modellpruefung nicht erreicht: {other}"),
            Ok(_) => panic!("Ohne Gewichte darf keine Trennung entstehen"),
        }
        assert_eq!(std::fs::read_dir(folder.pfad()).unwrap().count(), 1);
    }
}
