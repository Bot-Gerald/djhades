//! Freeze bereitet Audio und Dokument vor; der CAS-PUT übernimmt beides.
//!
//! Alles, was rechnet, läuft im Haushalt: Laden, Auftauen, Kompilieren und der Probelauf des
//! Einfrierens klonen und serialisieren das ganze Projekt.
//!
//! `Freeze-<hex>.wav` liegt im Beat-Ordner, bevor ein Projekt sie nennt; erst der CAS-PUT
//! der Oberfläche oder des MCP übernimmt sie. Scheitert er oder kommt er nie, bleibt sie
//! unreferenziert liegen — der ausdrückliche Befehl `/abgeleitet-aufraeumen` erkennt sie
//! dann als nie übernommen. Die Antwort sagt es mit `datei: "vorbereitet"`.
use super::state::AppState;
use crate::projekt::planung::PatternPreviewPlan;
use crate::projekt::{
    ObjectId, Project, TrackContent, noten::Notenziel, planung::compile_pattern_preview,
};
use crate::ressourcen::{Bedarf, Jobklasse};
use axum::{
    extract::{Query, State},
    http::StatusCode,
    response::{IntoResponse, Response},
};
use serde::Deserialize;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

const HINWEIS_VORBEREITET: &str = "Die Freeze-Datei ist vorbereitet, nicht übernommen: Erst der CAS-PUT des Projekts nennt sie. Ohne ihn bleibt sie unreferenziert, und /abgeleitet-aufraeumen kann sie ausdrücklich entfernen.";

/// Setzt beim Fallenlassen das Abbruchsignal dieser Anfrage.
///
/// Die Route hat kein eigenes Abbruchwort. Abgebrochen wird, wenn der Server die Anfrage
/// fallen lässt — erkannter Verbindungsabbruch, Abschalten der Engine.
struct AnfrageAbbruch(Arc<AtomicBool>);

impl Drop for AnfrageAbbruch {
    fn drop(&mut self) {
        self.0.store(true, Ordering::Release);
    }
}

/// Unter welcher Absicht das Einfrieren seine Aufnahmen lädt. Generation 1, nie 0: Der Haushalt weist eine Absicht
/// ohne Generation ab. Jede Anfrage hat ihren eigenen Bereich; überholen kann sie hier niemand.
fn ladeabsicht(
    identity: &str,
    signal: &Arc<AtomicBool>,
) -> super::arrangement_audio::ArrangementAbsicht {
    super::arrangement_audio::ArrangementAbsicht {
        klasse: Jobklasse::Export,
        bereich: format!("seq-freeze:{identity}"),
        generation: 1,
        rate: 48_000,
        quell_bereich: None,
        abbruch: absicht_abbruch(signal),
    }
}

/// Das Abbruchsignal einer Anfrage in der Form, die `ArrangementAbsicht` trägt.
fn absicht_abbruch(signal: &Arc<AtomicBool>) -> Arc<dyn Fn() -> bool + Send + Sync> {
    let signal = Arc::clone(signal);
    Arc::new(move || signal.load(Ordering::Acquire))
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Request {
    token: String,
    projekt: String,
    erwartet: String,
    muster: String,
    spur: Option<String>,
    aktion: String,
}
fn budget(bytes: u64) -> Bedarf {
    Bedarf {
        klasse: Jobklasse::Export,
        cpu_einheiten: 1,
        io_einheiten: 1,
        bytes_spitze: bytes,
        bytes_ergebnis_max: 0,
        ergebnis: None,
        absicht: None,
    }
}

pub(super) async fn prepare(
    State(state): State<Arc<AppState>>,
    Query(request): Query<Request>,
) -> Response {
    if !state.token_stimmt(&request.token) {
        return (StatusCode::NOT_FOUND, "nicht gefunden").into_response();
    }
    if !super::projekte::name_erlaubt(&request.projekt)
        || !matches!(request.aktion.as_str(), "einfrieren" | "auftauen")
    {
        return (
            StatusCode::BAD_REQUEST,
            "Projektname oder Freeze-Aktion ist ungültig",
        )
            .into_response();
    }
    match work(&state, request).await {
        Ok(value) => axum::Json(value).into_response(),
        Err(e) => (StatusCode::UNPROCESSABLE_ENTITY, e).into_response(),
    }
}

/// Aufgetaut — fertig zum CAS-PUT.
struct Aufgetaut {
    projekt: Project,
    veraltet: Option<String>,
}

/// Bereit zum Rendern: geprüft, kompiliert, im Probelauf eingefroren.
struct Einfrierplan {
    projekt: Project,
    subset: Project,
    plan: PatternPreviewPlan,
    bytes: u64,
    identity: String,
}

/// Was der erste Auftrag im Haushalt vorbereitet hat (beides ganze Projekte, darum
/// in der Box).
enum Vorbereitet {
    Aufgetaut(Box<Aufgetaut>),
    Einfrieren(Box<Einfrierplan>),
}

/// Lädt, taut auf oder bereitet das Einfrieren vor — im Haushalt.
fn vorbereiten(
    name: &str,
    erwartet: &str,
    pattern: &ObjectId,
    track: Option<&ObjectId>,
    auftauen: bool,
) -> Result<Vorbereitet, String> {
    let project = super::projekte::lies_masterprojekt_mit_revision_in(
        &super::projekte::ordner(),
        name,
        erwartet,
    )?;
    if auftauen {
        let veraltet = crate::projekt::seq_freeze::veraltet_muster(&project, pattern);
        let projekt = crate::projekt::seq_freeze::thaw(&project, pattern)?;
        return Ok(Vorbereitet::Aufgetaut(Box::new(Aufgetaut {
            projekt,
            veraltet,
        })));
    }
    let subset = crate::projekt::seq_freeze::render_source(&project, pattern, track)?;
    let mut plan = compile_pattern_preview(
        &subset,
        &Notenziel {
            muster: pattern.clone(),
            instanz: None,
        },
        None,
        48_000,
    )
    .map_err(|e| e.to_string())?;
    crate::projekt::seq_freeze::rueckwege_mitrechnen(&project, pattern, track, &mut plan)?;
    let limit = crate::decode::SEQUENZER_CLIP_PCM_BYTES_MAX as u64;
    if plan.frames.saturating_mul(8) > limit {
        return Err("Freeze überschreitet den 12-MiB-Sampleplatz; kürzeres Muster wählen".into());
    }
    let bytes = crate::audio::mustervorhoeren::arbeitsbytes(&plan)?;
    let mut random = [0u8; 16];
    crate::zufall::fuelle(&mut random).map_err(|e| e.to_string())?;
    let identity = random
        .iter()
        .map(|b| format!("{b:02x}"))
        .collect::<String>();
    // Strukturelle Absagen (etwa eine weiter referenzierte Effektkennung)
    // vor Sampleladen, DSP und Veröffentlichung irgendeiner Audiodatei.
    let _ = crate::projekt::seq_freeze::freeze(
        &project,
        pattern,
        track,
        erwartet,
        "freeze-vorbereitung.wav",
        plan.frames,
        &identity,
    )?;
    Ok(Vorbereitet::Einfrieren(Box::new(Einfrierplan {
        projekt: project,
        subset,
        plan,
        bytes,
        identity,
    })))
}

/// Die Spitze eines Freeze-Renders — oder die Absage, wenn er nicht taugt.
///
/// Erst die Endlichkeit, dann die Spitze. `f32::max` gibt bei einem NaN den
/// anderen Wert zurück; eine Faltung über `max` übersähe darum jedes NaN, und eine
/// Datei mit NaN-Samples würde als Freeze veröffentlicht.
fn spitze(pcm: &[f32]) -> Result<f32, String> {
    if pcm.iter().any(|v| !v.is_finite()) {
        return Err(
            "Freeze-Render enthält nicht-endliche Werte (NaN oder unendlich) – nichts veröffentlicht"
                .into(),
        );
    }
    let peak = pcm.iter().fold(0.0f32, |p, v| p.max(v.abs()));
    if peak > 1.0 {
        return Err("Freeze übersteuert: zuerst den Spurpegel absenken".into());
    }
    Ok(peak)
}

async fn work(state: &Arc<AppState>, request: Request) -> Result<serde_json::Value, String> {
    let abgebrochen = Arc::new(AtomicBool::new(false));
    let _wache = AnfrageAbbruch(Arc::clone(&abgebrochen));
    let pattern = ObjectId(request.muster.clone());
    let track = request.spur.as_ref().map(|s| ObjectId(s.clone()));
    let vorbereitet = {
        let (name, erwartet) = (request.projekt.clone(), request.erwartet.clone());
        let (pattern, track) = (pattern.clone(), track.clone());
        let auftauen = request.aktion == "auftauen";
        state
            .ressourcen()
            .ausfuehren(budget(192 * 1024 * 1024), move |ticket| {
                if ticket.soll_abbrechen() {
                    return Err("Freeze abgebrochen".to_string());
                }
                vorbereiten(&name, &erwartet, &pattern, track.as_ref(), auftauen)
            })
            .await
            .map_err(|e| e.to_string())?
    };
    let Einfrierplan {
        projekt: project,
        subset,
        plan,
        bytes,
        identity,
    } = match vorbereitet {
        Vorbereitet::Aufgetaut(aufgetaut) => {
            return Ok(
                serde_json::json!({"projekt":aufgetaut.projekt,"revision":request.erwartet,
                "eingefroren":false,"veraltet":aufgetaut.veraltet}),
            );
        }
        Vorbereitet::Einfrieren(plan) => *plan,
    };
    let intent = ladeabsicht(&identity, &abgebrochen);
    let mut samples = Vec::new();
    for (i, t) in plan.tracks.iter().enumerate() {
        if matches!(&t.content,TrackContent::Instrument{instrument} if instrument.sample_source_id.is_some())
        {
            samples.push((
                t.id.clone(),
                super::mustervorhoeren::sample_mit_absicht(state, &subset, t, &intent, i).await?,
            ));
        }
    }
    let bytes = super::sampler_worker::arbeitsbytes(&samples, 48_000, bytes)?;
    let limit = crate::decode::SEQUENZER_CLIP_PCM_BYTES_MAX as u64;
    let signal = Arc::clone(&abgebrochen);
    state.ressourcen().ausfuehren(budget(bytes),move |ticket| -> Result<serde_json::Value, String> {
        // Auch das Rendern fragt die Anfrage: Ist sie weg, wird keine Datei veröffentlicht.
        let mut cancel=||ticket.soll_abbrechen() || signal.load(Ordering::Acquire);
        let samples=super::sampler_worker::vorbereiten(&samples,48_000,&mut cancel)?;
        let bpm=plan.tempo_bpm;
        let pcm=crate::audio::mustervorhoeren::rendere_roh(plan,&samples,&mut cancel)?;
        let frames=(pcm.len()/2) as u64;
        // Einschließlich Ausklang vor dem Schreiben prüfen. Keine lange Datei,
        // die danach nicht in ihren Sampleplatz passt, wird veröffentlicht.
        if frames.saturating_mul(8)>limit { return Err("Freeze samt Ausklang überschreitet 12 MiB".into()); }
        let peak=spitze(&pcm)?;
        let name=format!("Freeze-{identity}");
        let written=crate::muster::schreibe_beat(&name,&pcm,peak,bpm,false,&mut cancel,|path,error| {
            tracing::warn!(pfad=%path.display(),%error,"Freeze-Temporärdatei nicht bereinigt");
        })?;
        let path=crate::bibliothek::vereinheitliche(&written.pfad);
        let out=crate::projekt::seq_freeze::freeze(&project,&pattern,track.as_ref(),&request.erwartet,&path,frames,&identity)?;
        Ok(serde_json::json!({"projekt":out,"revision":request.erwartet,"pfad":path,"frames":frames,"eingefroren":true,
            "datei":"vorbereitet","hinweis":HINWEIS_VORBEREITET}))
    }).await.map_err(|e|e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ein NaN wird abgewiesen, nicht übersehen: `f32::max` gibt bei NaN den anderen
    /// Wert zurück — die Kontrolle zeigt, dass eine reine Spitzenfaltung das NaN
    /// tatsächlich übersähe.
    #[test]
    fn freeze_render_mit_nan_oder_unendlich_wird_abgewiesen() {
        let mit_nan = [0.25f32, f32::NAN, -0.5];
        let faltung = mit_nan.iter().fold(0.0f32, |p, v| p.max(v.abs()));
        assert_eq!(
            faltung, 0.5,
            "eine reine Spitzenfaltung sieht das NaN nicht"
        );
        for kaputt in [
            vec![0.1f32, f32::NAN],
            vec![f32::INFINITY, 0.0],
            vec![0.0, f32::NEG_INFINITY],
        ] {
            let satz = spitze(&kaputt).expect_err("nicht endlich");
            assert!(satz.contains("nicht-endliche"), "{satz}");
        }
        // Übersteuert bleibt übersteuert, mit seinem eigenen Satz.
        assert!(spitze(&[1.5f32]).unwrap_err().contains("übersteuert"));
        // Gutfall: die Spitze, auch für negative Werte.
        assert_eq!(spitze(&[0.25f32, -0.75, 0.5]), Ok(0.75));
        assert_eq!(spitze(&[]), Ok(0.0));
    }

    /// Eine Spur mit Aufnahme lässt sich einfrieren und auftauen, hier Kokytos auf dem ganzen Weg der Route:
    /// lesen, Aufnahme laden, rechnen, Datei schreiben.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn eine_spur_mit_aufnahme_laesst_sich_einfrieren() {
        use serde_json::json;
        let o = crate::testordner::Testordner::neu("freeze-aufnahme");
        let ruf = o.join("ruf.wav");
        let mut w = crate::aufnahme::WavSchreiber::neu_mit_bits(&ruf, 48_000, 2, 32).unwrap();
        let ton: Vec<f32> = (0..48_000)
            .flat_map(|i| {
                let x = 0.4 * (std::f32::consts::TAU * 220.0 * i as f32 / 48_000.0).sin();
                [x, x]
            })
            .collect();
        w.schreibe(&ton).unwrap();
        w.sichere().unwrap();
        // Solange der Schreiber die Datei offen hält, lädt sie niemand: erst schließen, dann einfrieren.
        drop(w);
        let (s, _ring) = super::super::ws::tests::zustand_mit_ring(64);
        s.erlaube_wurzel(o.to_path_buf());
        let name = format!("freeze-aufnahme-{}", std::process::id());
        let mut p = crate::projekt::migration::migrate(
            &json!({"bpm":120.0,"laeuft":false,"stimmen":4,"muster":[[true],[],[],[]]}),
            &name,
        )
        .unwrap();
        let tat = |p: &mut Project, tat: serde_json::Value| {
            crate::projekt::geraete::tat(p, &tat, 0x2126_0002).expect("Tat")
        };
        let e = tat(
            &mut p,
            json!({"tat":"geraetAnlegen","art":"slicer","besitzer":"global"}),
        );
        let geraet = e.felder["geraet"]["id"].as_str().unwrap().to_string();
        tat(
            &mut p,
            json!({"tat":"geraetMaterial","geraet":geraet,"teile":4,
                "quelle":{"pfad":ruf.to_string_lossy(),"rate":48_000,"kanaele":2,"frames":48_000}}),
        );
        let (spur, muster) = (
            ObjectId(format!("{geraet}:schnipsel")),
            p.global_sequencer
                .as_ref()
                .unwrap()
                .state
                .playing_pattern_id
                .clone(),
        );
        // Die eine Note des Musters spielt jetzt den ersten Schnipsel.
        let note = p
            .patterns
            .iter_mut()
            .find(|m| m.id == muster)
            .and_then(|m| m.notes.first_mut())
            .unwrap();
        note.track_id = spur.clone();
        note.pitch = 36;
        let ordner = super::super::projekte::ordner();
        let revision = super::super::projekte::anlegen_fuer_test(&ordner, &name, &p);
        let frage = Request {
            token: String::new(),
            projekt: name.clone(),
            erwartet: revision,
            muster: muster.0.clone(),
            spur: Some(spur.0.clone()),
            aktion: "einfrieren".into(),
        };
        let a = work(&s, frage).await.expect("eingefroren");
        assert_eq!(a["eingefroren"], true, "{a}");
        let datei = std::path::PathBuf::from(a["pfad"].as_str().unwrap());
        let bytes = std::fs::read(&datei).unwrap();
        assert!(
            bytes.iter().skip(200).any(|b| *b != 0),
            "die Datei ist nicht still"
        );
        let fest: Project = serde_json::from_value(a["projekt"].clone()).unwrap();
        let taut = crate::projekt::seq_freeze::thaw(&fest, &muster).unwrap();
        assert_eq!(taut.patterns, p.patterns);
        assert_eq!(taut.tracks, p.tracks);
        let mut alt = budget(1024);
        let absicht = ladeabsicht("probe", &Arc::new(AtomicBool::new(false)));
        assert!(absicht.generation > 0);
        for (generation, gilt) in [(absicht.generation, true), (0, false)] {
            alt.absicht = Some(crate::ressourcen::Absicht {
                bereich: absicht.bereich.clone(),
                generation,
            });
            let r = s
                .ressourcen()
                .ausfuehren(alt.clone(), |_| Ok::<_, String>(()))
                .await;
            assert_eq!(r.is_ok(), gilt, "Generation {generation}");
        }
        let _ = std::fs::remove_file(datei);
        let _ = std::fs::remove_file(ordner.join(format!("{name}.projekt.json")));
        crate::projekt::bearbeitung::vergiss(&name);
    }

    #[test]
    fn das_abbruchsignal_folgt_dem_ende_der_anfrage() {
        let signal = Arc::new(AtomicBool::new(false));
        let wache = AnfrageAbbruch(Arc::clone(&signal));
        let abbruch = absicht_abbruch(&signal);
        assert!(
            !abbruch(),
            "solange die Anfrage lebt, wird nicht abgebrochen"
        );
        drop(wache);
        assert!(abbruch(), "fällt die Anfrage weg, bricht das Laden ab");
        let bisher: Arc<dyn Fn() -> bool + Send + Sync> = Arc::new(|| false);
        let wache = AnfrageAbbruch(Arc::new(AtomicBool::new(false)));
        drop(wache);
        assert!(
            !bisher(),
            "Kontrolle: ohne Bindung an die Anfrage bricht nichts ab"
        );
    }
}
