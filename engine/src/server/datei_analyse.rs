//! Lesende Dateianalyse ohne Eintrag oder Änderung in der Bibliothek. Quellenprobe,
//! Dateihaltung und Analyse teilen den Ressourcenbroker des Deckladens.

use std::path::PathBuf;
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;
use serde_json::{Value, json};

use super::AppState;
use crate::ressourcen::broker::{Brokerfehler, Erzeugt};
use crate::ressourcen::wellenfenster::{
    ANALYSE_FENSTER_FRAMES_MAX, Fensterfehler, Wellenquelle, analyse_fenster_ab, analysebereich,
};
use crate::ressourcen::{Bedarf, Jobklasse, RessourcenLeihe, Ressourcenart, Ressourcenschluessel};

const FENSTER_MAX_S: u64 = 90;
const ANALYSE_REVISION: u32 = 611;
const ARBEIT_MAX_BYTES: u64 = 96 * 1024 * 1024;

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Anfrage {
    pfad: String,
    #[serde(default)]
    token: String,
    #[serde(default, rename = "vonS")]
    von_s: Option<f64>,
    #[serde(default, rename = "bisS")]
    bis_s: Option<f64>,
}

struct Ergebnis {
    analyse: Option<crate::analyze::Analyse>,
    von_frame: u64,
    bis_frame: u64,
}

fn bereich_digest(von: u64, bis: u64) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325u64;
    for teil in [von, bis] {
        for byte in teil.to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x100_0000_01b3);
        }
    }
    hash
}

async fn anfordern(
    state: &Arc<AppState>,
    quelle: crate::ressourcen::pcm_stream::PcmQuelle,
    anker: Arc<crate::ressourcen::quellanker::Quellanker>,
    von_s: Option<f64>,
    bis_s: Option<f64>,
) -> Result<RessourcenLeihe<Ergebnis>, Brokerfehler> {
    let info = quelle.info();
    let bereich = analysebereich(
        von_s,
        bis_s,
        info.abtastrate,
        info.frames,
        u64::from(info.abtastrate)
            .saturating_mul(FENSTER_MAX_S)
            .min(ANALYSE_FENSTER_FRAMES_MAX),
        0,
    );
    if bereich.bis <= bereich.von {
        return Err(Brokerfehler::Arbeit(
            "Der Analysebereich liegt außerhalb der Datei oder ist leer.".into(),
        ));
    }
    let bedarf = Bedarf {
        klasse: Jobklasse::Analyse,
        cpu_einheiten: 1,
        io_einheiten: 1,
        bytes_spitze: ARBEIT_MAX_BYTES,
        bytes_ergebnis_max: 4096,
        ergebnis: Some(Ressourcenschluessel {
            quelle: quelle.schluessel().clone(),
            art: Ressourcenart::Analyse,
            verfahrens_revision: ANALYSE_REVISION,
            parameter_digest: bereich_digest(bereich.von, bereich.bis),
        }),
        absicht: None,
    };
    let fassung = quelle.fassung().clone();
    state
        .ressourcen()
        .anfordern_haltend(Arc::clone(&anker), bedarf, move |schein| {
            let mut abbrechen = || schein.soll_abbrechen();
            let puffer = analyse_fenster_ab(
                Wellenquelle::aus_anker(&fassung, &anker),
                bereich.von,
                bereich.bis - bereich.von,
                &mut abbrechen,
            )?;
            let bis_frame = bereich
                .von
                .saturating_add(puffer.frames() as u64)
                .min(bereich.bis);
            let mut analyse = crate::analyze::analysiere_mit_abbruch(&puffer, &mut abbrechen)
                .map_err(|_| Fensterfehler::Abgebrochen)?;
            if let Some(a) = &mut analyse {
                a.grid.anchor_s += bereich.von as f64 / f64::from(info.abtastrate);
            }
            if schein.soll_abbrechen() {
                return Err(Fensterfehler::Abgebrochen);
            }
            if anker
                .fassung()
                .map_err(|_| Fensterfehler::QuelleGeaendert)?
                != fassung
            {
                return Err(Fensterfehler::QuelleGeaendert);
            }
            Ok::<_, Fensterfehler>(Erzeugt::neu(
                Ergebnis {
                    analyse,
                    von_frame: bereich.von,
                    bis_frame,
                },
                std::mem::size_of::<Ergebnis>() as u64,
            ))
        })
        .await
}

fn analyse_json(analyse: Option<&crate::analyze::Analyse>) -> Value {
    let Some(a) = analyse else {
        return json!({
            "bpm": null, "camelot": null, "beatgrid": null,
            "hinweis": "Die Analyse fand kein sicheres Tempo oder keine verwertbare Tonart."
        });
    };
    let belegt = a.tempo_belegt();
    json!({
        "bpm": belegt.then(|| a.grid.bpm()),
        "camelot": a.tonart.map(|k| k.camelot()),
        "tonart": a.tonart.map(|k| json!({
            "name": k.name(), "camelot": k.camelot(),
            "korrelation": k.korrelation, "stimmungCent": k.stimmung_cent,
        })),
        "beatgrid": belegt.then(|| json!({
            "anchorS": a.grid.anchor_s, "intervalS": a.grid.interval_s,
            "beatsPerBar": a.grid.beats_per_bar, "downbeatIndex": a.grid.downbeat_index,
            "residuenMs": a.residuen_ms, "beats": a.beats,
        })),
        "staerke": a.staerke, "oktavVerdacht": a.oktav_verdacht,
        "oktavKandidaten": a.oktav_kandidaten,
        "nichtKonstant": a.nicht_konstant, "rechenzeitMs": a.dauer_ms,
    })
}

pub(super) async fn lesen(
    State(state): State<Arc<AppState>>,
    Query(anfrage): Query<Anfrage>,
) -> Response {
    if !state.token_stimmt(&anfrage.token) {
        return (StatusCode::NOT_FOUND, "Datei nicht lesbar").into_response();
    }
    if [anfrage.von_s, anfrage.bis_s]
        .into_iter()
        .flatten()
        .any(|s| !s.is_finite() || s < 0.0)
        || anfrage
            .von_s
            .zip(anfrage.bis_s)
            .is_some_and(|(von, bis)| bis <= von)
    {
        return (
            StatusCode::BAD_REQUEST,
            "vonS und bisS müssen endliche, nichtnegative Sekunden mit bisS > vonS sein.",
        )
            .into_response();
    }
    let pfad = match super::ws::pfad_erlaubt(&PathBuf::from(anfrage.pfad), &state) {
        Ok(p) => p,
        Err(grund) => return (StatusCode::NOT_FOUND, grund).into_response(),
    };
    let (quelle, anker) = match super::deck_stream::quelle_gehalten_anfordern(
        &state,
        pfad,
        Jobklasse::Analyse,
        None,
        || false,
    )
    .await
    {
        Ok(q) => q,
        Err(e) => return super::wellen::auftragsfehler_antwort(&e),
    };
    let info = quelle.info();
    let dauer = info.frames.map(|f| f as f64 / f64::from(info.abtastrate));
    let ergebnis = match anfordern(&state, quelle, anker, anfrage.von_s, anfrage.bis_s).await {
        Ok(a) => a,
        Err(e) => return super::wellen::auftragsfehler_antwort(&e),
    };
    let mut antwort = analyse_json(ergebnis.analyse.as_ref());
    antwort["dauerS"] = json!(dauer);
    antwort["abtastrate"] = json!(info.abtastrate);
    antwort["kanaele"] = json!(info.kanaele);
    let von = ergebnis.von_frame as f64 / f64::from(info.abtastrate);
    let bis = ergebnis.bis_frame as f64 / f64::from(info.abtastrate);
    antwort["vonS"] = json!(von);
    antwort["bisS"] = json!(bis);
    antwort["fensterS"] = json!(bis - von);
    antwort["fensterMaxS"] = json!(FENSTER_MAX_S);
    antwort["gekuerzt"] = json!(anfrage.bis_s.or(dauer).is_some_and(|ende| bis < ende));
    antwort["weiterAbS"] = json!(dauer.filter(|ende| bis < *ende).map(|_| bis));
    (
        [(header::CACHE_CONTROL, "private, no-cache")],
        axum::Json(antwort),
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn dateianalyse_der_schluessel_unterscheidet_anfang_und_ende() {
        assert_ne!(bereich_digest(0, 8000), bereich_digest(8000, 16000));
        assert_ne!(bereich_digest(8000, 16000), bereich_digest(8000, 24000));
        assert_eq!(bereich_digest(8000, 16000), bereich_digest(8000, 16000));
    }

    #[tokio::test]
    async fn dateianalyse_token_geht_vor_pfad_und_bereich() {
        let state = AppState::mit_audio("127.0.0.1:0", None, None, true).unwrap();
        let rufe = |token: String, von_s, bis_s| {
            lesen(
                State(Arc::clone(&state)),
                Query(Anfrage {
                    pfad: "nicht-vorhanden.wav".into(),
                    token,
                    von_s,
                    bis_s,
                }),
            )
        };
        assert_eq!(
            rufe("falsch".into(), Some(f64::NAN), None).await.status(),
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            rufe(state.token.clone(), Some(f64::NAN), None)
                .await
                .status(),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            rufe(state.token.clone(), Some(2.0), Some(1.0))
                .await
                .status(),
            StatusCode::BAD_REQUEST
        );
        assert_eq!(
            rufe(state.token.clone(), None, None).await.status(),
            StatusCode::NOT_FOUND
        );
    }

    #[tokio::test]
    async fn dateianalyse_liest_hinter_90_sekunden_und_verwechselt_die_bereiche_nicht() {
        let ordner = crate::testordner::Testordner::neu("dateianalyse-bereich");
        let pfad = ordner.join("lang.wav");
        let mut wav = crate::aufnahme::WavSchreiber::neu_mit_bits(&pfad, 8000, 1, 16).unwrap();
        for _ in 0..110 {
            wav.schreibe(&[0.0; 8000]).unwrap();
        }
        wav.sichere().unwrap();
        drop(wav);
        let state = AppState::mit_audio("127.0.0.1:0", None, None, true).unwrap();
        state.erlaube_wurzel(ordner.to_path_buf());
        for (von, bis) in [(0.0, 1.0), (100.0, 102.0), (100.0, 103.0), (100.0, 102.0)] {
            let antwort = lesen(
                State(Arc::clone(&state)),
                Query(Anfrage {
                    pfad: pfad.to_string_lossy().into_owned(),
                    token: state.token.clone(),
                    von_s: Some(von),
                    bis_s: Some(bis),
                }),
            )
            .await;
            assert_eq!(antwort.status(), StatusCode::OK);
            let wert: Value = serde_json::from_slice(
                &axum::body::to_bytes(antwort.into_body(), 16384)
                    .await
                    .unwrap(),
            )
            .unwrap();
            assert_eq!(wert["dauerS"], 110.0);
            assert_eq!(wert["vonS"], von);
            assert_eq!(wert["bisS"], bis);
            assert_eq!(wert["fensterS"], bis - von);
            assert!(
                wert["bpm"].is_null(),
                "Stille bekommt kein erfundenes Tempo"
            );
            assert!(wert["beatgrid"].is_null());
        }
    }
}
