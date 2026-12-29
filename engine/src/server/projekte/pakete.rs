use super::{
    REVISION_NEU, lies_kanonisch_in, ordner, projekt_io_bedarf, schreibe_kanonisch_geprueft_in,
};
use crate::projekt::{ablage, paket};
use crate::ressourcen::broker::Brokerfehler;
use crate::server::state::AppState;
use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};
use std::collections::BTreeMap;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, OnceLock};

#[derive(Deserialize)]
pub struct Anfrage {
    pub token: String,
    pub name: Option<String>,
    pub erwartet: Option<String>,
    pub paketname: Option<String>,
    pub manifest: Option<String>,
    pub auftrag: Option<u64>,
    pub pfad: Option<String>,
}

#[derive(Clone, Serialize)]
#[serde(rename_all = "camelCase")]
struct Stand {
    auftrag: u64,
    phase: &'static str,
    bytes: u64,
    gesamt_bytes: u64,
    pfad: Option<String>,
    fehler: Option<String>,
}
struct Auftrag {
    stand: Mutex<Stand>,
    abbruch: AtomicBool,
}
static NEXT: AtomicU64 = AtomicU64::new(0);
static JOBS: OnceLock<Mutex<BTreeMap<u64, Arc<Auftrag>>>> = OnceLock::new();
fn jobs() -> &'static Mutex<BTreeMap<u64, Arc<Auftrag>>> {
    JOBS.get_or_init(|| Mutex::new(BTreeMap::new()))
}
fn json(value: impl Serialize, status: StatusCode) -> Response {
    (
        status,
        [(header::CACHE_CONTROL, "no-store")],
        axum::Json(value),
    )
        .into_response()
}
fn fehler(status: StatusCode, message: impl Into<String>) -> Response {
    json(serde_json::json!({"fehler": message.into()}), status)
}
fn budgetfehler(e: Brokerfehler) -> Response {
    let status = if matches!(e, Brokerfehler::Abgewiesen(_)) {
        StatusCode::SERVICE_UNAVAILABLE
    } else {
        StatusCode::BAD_REQUEST
    };
    let mut r = fehler(status, e.to_string());
    if status == StatusCode::SERVICE_UNAVAILABLE {
        r.headers_mut()
            .insert(header::RETRY_AFTER, header::HeaderValue::from_static("1"));
    }
    r
}
fn hash(plan: &paket::Plan) -> Result<String, String> {
    Ok(ablage::revision_bytes(
        &serde_json::to_vec(plan.manifest()).map_err(|e| e.to_string())?,
    ))
}
fn projekt(
    state: &AppState,
    name: &str,
    erwartet: &str,
) -> Result<crate::projekt::Project, String> {
    let stand = lies_kanonisch_in(&ordner(), name)?.ok_or("Projekt fehlt")?;
    if stand.revision != erwartet {
        return Err("Projekt wurde verändert; Mitnehmen neu vorbereiten".into());
    }
    // Nur was im Stück noch vorkommt, muss erreichbar sein, und was fehlt, steht mit Spur in einem Satz.
    let wurzeln = super::super::ws::erlaubte_wurzeln(state);
    paket::nur_benutztes(&stand.projekt, &|ort| {
        super::super::ws::pfad_erlaubt_in(Path::new(ort), &wurzeln).is_ok()
    })
}
fn ausgabe() -> PathBuf {
    ordner()
        .parent()
        .unwrap_or(Path::new("daten"))
        .join("pakete")
}

fn paketpfad(
    pfad: &Path,
    pruefen: impl FnOnce(&Path) -> Result<PathBuf, String>,
) -> Result<PathBuf, String> {
    pruefen(pfad).map_err(|_| {
        "Paketordner nicht zugänglich oder außerhalb der erlaubten Orte. Den vollständigen Paketordner in deinen Musikordner kopieren und von dort als neues Projekt öffnen."
            .into()
    })
}

fn abbruch_anfordern(job: &Auftrag) -> Response {
    let s = job.stand.lock().unwrap_or_else(|e| e.into_inner());
    if matches!(s.phase, "veröffentlichen" | "fertig") {
        return fehler(
            StatusCode::CONFLICT,
            "Paket ist bereits vollständig; Veröffentlichung wird abgeschlossen",
        );
    }
    job.abbruch.store(true, Ordering::Release);
    json(
        serde_json::json!({"auftrag":s.auftrag,"phase":"abbruchAngefordert"}),
        StatusCode::ACCEPTED,
    )
}

pub(in crate::server) async fn vorbereiten(
    State(state): State<Arc<AppState>>,
    Query(a): Query<Anfrage>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return super::nichts();
    }
    let (Some(name), Some(erwartet)) = (a.name, a.erwartet) else {
        return fehler(StatusCode::BAD_REQUEST, "Projekt und Revision fehlen");
    };
    let zustand = Arc::clone(&state);
    match state.ressourcen().ausfuehren(projekt_io_bedarf(), move |schein| {
        let projekt = projekt(&zustand, &name, &erwartet)?;
        let plan = paket::vorbereiten(&projekt, &ordner(), &mut || schein.soll_abbrechen())?;
        let manifest = hash(&plan)?;
        let projekt_bytes = serde_json::to_vec_pretty(&projekt).map_err(|e| e.to_string())?.len() as u64;
        let manifest_bytes = serde_json::to_vec_pretty(plan.manifest()).map_err(|e| e.to_string())?.len() as u64;
        Ok::<_, String>(serde_json::json!({"projekt":name,"revision":erwartet,"manifest":manifest,"medien":plan.manifest().media,"medienBytes":plan.manifest().media_bytes,"platzbedarfBytes":plan.manifest().media_bytes.saturating_add(projekt_bytes).saturating_add(manifest_bytes)}))
    }).await {
        Ok(wert) => json(wert, StatusCode::OK), Err(e) => budgetfehler(e),
    }
}

pub(in crate::server) async fn starten(
    State(state): State<Arc<AppState>>,
    Query(a): Query<Anfrage>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return super::nichts();
    }
    let (Some(name), Some(erwartet), Some(paketname), Some(manifest)) =
        (a.name, a.erwartet, a.paketname, a.manifest)
    else {
        return fehler(
            StatusCode::BAD_REQUEST,
            "Projekt, Revision, Paketname und geprüfte Medien fehlen",
        );
    };
    let id = NEXT.fetch_add(1, Ordering::Relaxed).saturating_add(1);
    let job = Arc::new(Auftrag {
        stand: Mutex::new(Stand {
            auftrag: id,
            phase: "vorbereiten",
            bytes: 0,
            gesamt_bytes: 0,
            pfad: None,
            fehler: None,
        }),
        abbruch: AtomicBool::new(false),
    });
    {
        let mut liste = jobs().lock().unwrap_or_else(|e| e.into_inner());
        if liste.len() >= 16 {
            let alt = liste
                .iter()
                .find(|(_, j)| {
                    matches!(
                        j.stand.lock().unwrap_or_else(|e| e.into_inner()).phase,
                        "fertig" | "abgebrochen" | "fehler"
                    )
                })
                .map(|(id, _)| *id);
            if let Some(alt) = alt {
                liste.remove(&alt);
            } else {
                return fehler(
                    StatusCode::SERVICE_UNAVAILABLE,
                    "Alle Paketaufträge sind belegt",
                );
            }
        }
        liste.insert(id, Arc::clone(&job));
    }
    let arbeit = Arc::clone(&job);
    tokio::spawn(async move {
        let zustand = Arc::clone(&state);
        let ergebnis = state
            .ressourcen()
            .ausfuehren(projekt_io_bedarf(), move |schein| {
                let projekt = projekt(&zustand, &name, &erwartet)?;
                let mut abbrechen =
                    || arbeit.abbruch.load(Ordering::Acquire) || schein.soll_abbrechen();
                let plan = paket::vorbereiten(&projekt, &ordner(), &mut abbrechen)?;
                if hash(&plan)? != manifest {
                    return Err("Medien haben sich seit der Vorbereitung verändert".into());
                }
                {
                    let mut s = arbeit.stand.lock().unwrap_or_else(|e| e.into_inner());
                    s.phase = "kopieren";
                    s.gesamt_bytes = plan.manifest().media_bytes;
                }
                let mut fortschritt = |bytes, _| {
                    arbeit.stand.lock().unwrap_or_else(|e| e.into_inner()).bytes = bytes;
                };
                let mut veroeffentlichen = || {
                    let mut s = arbeit.stand.lock().unwrap_or_else(|e| e.into_inner());
                    if arbeit.abbruch.load(Ordering::Acquire) || schein.soll_abbrechen() {
                        return Err("Mitnehmen abgebrochen".into());
                    }
                    s.phase = "veröffentlichen";
                    Ok(())
                };
                paket::schreiben(
                    &plan,
                    &ausgabe(),
                    &paketname,
                    &mut abbrechen,
                    &mut fortschritt,
                    &mut veroeffentlichen,
                )
            })
            .await;
        let mut s = job.stand.lock().unwrap_or_else(|e| e.into_inner());
        match ergebnis {
            Ok(pfad) => {
                s.phase = "fertig";
                s.pfad = Some(pfad.to_string_lossy().into_owned());
            }
            Err(e) => {
                s.phase = if job.abbruch.load(Ordering::Acquire) {
                    "abgebrochen"
                } else {
                    "fehler"
                };
                s.fehler = Some(e.to_string());
            }
        }
    });
    json(
        serde_json::json!({"auftrag":id,"phase":"vorbereiten"}),
        StatusCode::ACCEPTED,
    )
}

fn hole(a: &Anfrage) -> Option<Arc<Auftrag>> {
    jobs()
        .lock()
        .unwrap_or_else(|e| e.into_inner())
        .get(&a.auftrag?)
        .cloned()
}
pub(in crate::server) async fn status(
    State(state): State<Arc<AppState>>,
    Query(a): Query<Anfrage>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return super::nichts();
    }
    let Some(job) = hole(&a) else {
        return fehler(StatusCode::NOT_FOUND, "Paketauftrag fehlt");
    };
    json(
        job.stand.lock().unwrap_or_else(|e| e.into_inner()).clone(),
        StatusCode::OK,
    )
}
pub(in crate::server) async fn abbrechen(
    State(state): State<Arc<AppState>>,
    Query(a): Query<Anfrage>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return super::nichts();
    }
    let Some(job) = hole(&a) else {
        return fehler(StatusCode::NOT_FOUND, "Paketauftrag fehlt");
    };
    abbruch_anfordern(&job)
}

pub(in crate::server) async fn oeffnen(
    State(state): State<Arc<AppState>>,
    Query(a): Query<Anfrage>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return super::nichts();
    }
    let (Some(pfad), Some(name)) = (a.pfad, a.name) else {
        return fehler(
            StatusCode::BAD_REQUEST,
            "Paketordner und neuer Projektname fehlen",
        );
    };
    let zustand = Arc::clone(&state);
    match state
        .ressourcen()
        .ausfuehren(projekt_io_bedarf(), move |schein| {
            let pfad = paketpfad(Path::new(&pfad), |p| {
                super::super::ws::pfad_erlaubt(p, &zustand)
            })?;
            let mut projekt = paket::lesen(&pfad, &mut || schein.soll_abbrechen())?;
            projekt.name = name.clone();
            Ok::<_, String>(
                match schreibe_kanonisch_geprueft_in(&ordner(), &name, &projekt, Some(REVISION_NEU))
                {
                    Ok(revision) => json(
                        serde_json::json!({"projekt":name,"revision":revision}),
                        StatusCode::CREATED,
                    ),
                    Err(super::SchreibFehler::Konflikt { .. }) => fehler(
                        StatusCode::CONFLICT,
                        "Der Projektname ist schon belegt; einen neuen Namen wählen",
                    ),
                    Err(super::SchreibFehler::NameVerboten) => fehler(
                        StatusCode::BAD_REQUEST,
                        "Der neue Projektname ist nicht zulässig",
                    ),
                    Err(super::SchreibFehler::Platte(grund)) => fehler(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        format!("Projektkopie nicht gesichert: {grund}"),
                    ),
                    Err(super::SchreibFehler::Variante(_)) => fehler(
                        StatusCode::INTERNAL_SERVER_ERROR,
                        "Projektkopie nicht gesichert: Das Ziel ist ein geschützter Stand",
                    ),
                },
            )
        })
        .await
    {
        Ok(antwort) => antwort,
        Err(e) => budgetfehler(e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn auftrag(phase: &'static str) -> Auftrag {
        Auftrag {
            stand: Mutex::new(Stand {
                auftrag: 875,
                phase,
                bytes: 64 * 1024,
                gesamt_bytes: 256 * 1024,
                pfad: None,
                fehler: None,
            }),
            abbruch: AtomicBool::new(false),
        }
    }

    #[tokio::test]
    async fn kopierabbruch_quittiert_nur_den_wunsch_und_keinen_fertigen_ordner() {
        let job = auftrag("kopieren");
        let antwort = abbruch_anfordern(&job);
        assert_eq!(antwort.status(), StatusCode::ACCEPTED);
        assert_eq!(antwort.headers()[header::CACHE_CONTROL], "no-store");
        let bytes = axum::body::to_bytes(antwort.into_body(), 4096)
            .await
            .unwrap();
        let wert: serde_json::Value = serde_json::from_slice(&bytes).unwrap();
        assert_eq!(wert["auftrag"], 875);
        assert_eq!(wert["phase"], "abbruchAngefordert");
        assert!(job.abbruch.load(Ordering::Acquire));
        let s = job.stand.lock().unwrap();
        assert_eq!(s.phase, "kopieren");
        assert!(s.bytes > 0 && s.bytes < s.gesamt_bytes);
        assert!(s.pfad.is_none());
    }

    #[test]
    fn veroeffentlichung_und_fertig_wehren_verspaeteten_abbruch_ab() {
        for phase in ["veröffentlichen", "fertig"] {
            let job = auftrag(phase);
            assert_eq!(abbruch_anfordern(&job).status(), StatusCode::CONFLICT);
            assert!(!job.abbruch.load(Ordering::Acquire));
        }
    }

    #[test]
    fn verweigerter_und_fehlender_paketpfad_nennen_denselben_konkreten_importweg() {
        let pfad = Path::new("fremdes-paket");
        let verweigert = paketpfad(pfad, |_| Err("nicht erlaubt".into())).unwrap_err();
        let fehlt = paketpfad(pfad, |_| Err("nicht gefunden".into())).unwrap_err();
        assert_eq!(verweigert, fehlt, "Kein Orakel über fremde Dateien");
        assert!(verweigert.contains("vollständigen Paketordner"));
        assert!(verweigert.contains("Musikordner"));
        assert_eq!(paketpfad(pfad, |p| Ok(p.to_path_buf())).unwrap(), pfad);
    }

    #[test]
    fn import_schreibt_ein_neues_projekt_und_schuetzt_den_belegten_namen() {
        let tmp = crate::testordner::Testordner::neu("server-import");
        let basis = tmp.join("");
        let p = crate::projekt::Project::with_id(
            crate::projekt::ObjectId("server".into()),
            "Kopie".into(),
        );
        let revision =
            schreibe_kanonisch_geprueft_in(&basis, "Kopie", &p, Some(REVISION_NEU)).unwrap();
        assert!(matches!(
            schreibe_kanonisch_geprueft_in(&basis, "Kopie", &p, Some(REVISION_NEU)),
            Err(super::super::SchreibFehler::Konflikt { .. })
        ));
        let stand = lies_kanonisch_in(&basis, "Kopie").unwrap().unwrap();
        assert_eq!(stand.revision, revision);
        assert_eq!(stand.projekt, p);
    }
}
