//! Strukturierter Transfer vom Sequenzer auf ein Deck. HTTP liefert eine
//! operationId; angewendet ist erst die bestätigte Deckübernahme.
//!
//! Der Deckplan benutzt dieselbe Aufbereitung für seine Projektzeilen
//! (`plane_fuer_deckplan`, `uebertrage_fuer_deckplan`).
mod modell;
mod wache;
use super::protocol::{Deckinhalt, Event};
use super::state::AppState;
use crate::commands::{AudioBefehl, SeqBefehl, Seqadresse};
use crate::deck::DeckId;
use crate::projekt::Project;
use crate::ressourcen::{Bedarf, Jobklasse};
use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use modell::ConflictRule;
pub(crate) use modell::{TransferMode, TransferRequest};
use serde::{Deserialize, Serialize};
use serde_json::{Value, json};
use std::collections::VecDeque;
use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};

const MAX_OPERATIONS: usize = 128;
const MAX_RUNNING: usize = 8;
const MIB: u64 = 1024 * 1024;
/// Was über den reinen WAV-Inhalt hinaus frei bleiben muss: Kopf, Dateisystem,
/// eine zweite Übergabe, die gerade fertig wird.
const PLATZRESERVE: u64 = 64 * MIB;
/// Diese Fehlertexte sind vorübergehend: Der Live-Stand hat sich während des
/// Lesens bewegt. Die Quellwache holt die Prüfung im nächsten Takt nach.
const LIVE_KLANG_GEWECHSELT: &str = "Live-Klang hat während des Lesens gewechselt";
const LIVE_QUELLE_GEWECHSELT: &str = "Live-Quelle hat während des Lesens gewechselt";
/// Wie lange ein Brokerauftrag einer Übergabe auf einen Platz seiner Klasse wartet
/// — dieselbe Frist wie das Laden eines Decks (`deck_stream`) und die Zeitlinie
/// (`ws::aktiviere_zeitlinie`).
const KLASSENFRIST: std::time::Duration = std::time::Duration::from_secs(30);
const KLASSENPAUSE: std::time::Duration = std::time::Duration::from_millis(25);
/// Wie oft eine wartende Übergabe nach ihrem Abbruch fragt.
const ABBRUCH_TAKT: std::time::Duration = std::time::Duration::from_millis(10);

/// Die Übergabeschleuse: Die Rechenphase aller Übergaben — Quelle lesen,
/// Samples holen, rendern — läuft einzeln und in der Reihenfolge der Annahme. Ein
/// `tokio::sync::Semaphore` mit einem Platz ist fair (FIFO). Der Broker rechnet
/// Projektlesen und Rendern ohnehin je Klasse einzeln (`laufend: 1`); die Schleuse
/// verhindert nur, dass acht Übergaben zugleich anklopfen und die Warteschlange der
/// Klasse (`offen: 4` bzw. `2`) füllen, die auch das Sichern und der Export
/// brauchen.
pub(super) struct Schleuse(tokio::sync::Semaphore);
impl Default for Schleuse {
    fn default() -> Self {
        Self(tokio::sync::Semaphore::new(1))
    }
}

struct Operation {
    id: String,
    request: TransferRequest,
    generation: u64,
    status: &'static str,
    result: Value,
    abort: Arc<AtomicBool>,
}
#[derive(Default)]
pub(super) struct Registry(Mutex<VecDeque<Operation>>, wache::Gemeinsam, Schleuse);
impl Registry {
    /// Wartet in der Reihenfolge der Annahme auf den einen Rechenplatz der Übergaben.
    /// Die Erwerbs-Future bleibt dieselbe, solange gewartet wird — so behält der
    /// Auftrag seinen Platz in der Reihe; nur der Abbruch wird alle [`ABBRUCH_TAKT`]
    /// gefragt.
    async fn schleuse(
        &self,
        abort: &AtomicBool,
    ) -> Result<tokio::sync::SemaphorePermit<'_>, String> {
        let erwerb = self.2.0.acquire();
        tokio::pin!(erwerb);
        loop {
            tokio::select! {
                platz = &mut erwerb => {
                    let platz = platz.map_err(|_| "Übergabeschleuse ist geschlossen".to_string())?;
                    // Ein Abbruch, der schon steht, wenn der Platz frei wird, gilt auch dann, wenn der
                    // Takt ihn noch nicht gefragt hat. Ohne diese Frage gewänne der Auftrag hinter
                    // einem gleichzeitig abgebrochenen Vordermann den Platz zufällig noch (ein Takt
                    // gegen den anderen).
                    if abort.load(Ordering::Acquire) {
                        return Err("Transfer abgebrochen; nichts gerechnet, Deck unverändert".into());
                    }
                    return Ok(platz);
                }
                () = tokio::time::sleep(ABBRUCH_TAKT) => {
                    if abort.load(Ordering::Acquire) {
                        return Err("Transfer abgebrochen; nichts gerechnet, Deck unverändert".into());
                    }
                }
            }
        }
    }
    fn start(
        &self,
        state: &AppState,
        audio: Option<&crate::audio::AudioHandle>,
        operation: Operation,
    ) -> Result<(), String> {
        let active: [(Option<u64>, u64); crate::deck::MAX_KANAELE] = std::array::from_fn(|i| {
            let Some(deck) = DeckId::neu(i as u8) else {
                return (None, 0);
            };
            // Der Aufrufer reicht seinen Audio-Lesegriff durch: Unter der Spiegelfolge und
            // hinter einem wartenden Schreiber wäre ein zweiter Griff blockiert.
            let stamp = audio.map_or(0, |a| {
                a.telemetrie().decks[i]
                    .transfer_angewendet
                    .load(Ordering::Acquire)
            });
            (state.track_info(deck).map(|t| t.generation), stamp)
        });
        let mut list = self.0.lock().unwrap_or_else(|p| p.into_inner());
        if list
            .iter()
            .filter(|o| matches!(o.status, "angenommen" | "rechnend" | "uebergeben"))
            .count()
            >= MAX_RUNNING
        {
            return Err("Höchstens acht Transferaufträge dürfen gleichzeitig laufen".into());
        }
        if list.len() >= MAX_OPERATIONS {
            let index = list
                .iter()
                .position(|o| {
                    !matches!(o.status, "angenommen" | "rechnend" | "uebergeben")
                        && !((o.status == "angewendet" || o.result["ringAngenommen"] == true)
                            && (active[o.request.ziel.deck.index()].0 == Some(o.generation)
                                || o.request.modus == TransferMode::LiveVerbinden
                                    && active[o.request.ziel.deck.index()].1 == o.generation))
                })
                .ok_or("Transferhistorie ist belegt")?;
            list.remove(index);
        }
        list.push_back(operation);
        Ok(())
    }
    fn update(&self, id: &str, status: &'static str, result: Value) {
        if let Some(o) = self
            .0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter_mut()
            .find(|o| o.id == id)
        {
            o.status = status;
            o.result = result;
        }
    }
    fn status(&self, id: &str) -> Option<Value> {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .find(|o| o.id == id)
            .map(|o| {
                json!({"schema":"hades-seq-transfer-v1","operationId":o.id,"status":o.status,
                "auftrag":o.request,"generation":o.generation,"ergebnis":o.result})
            })
    }
    /// Die Übergabe, die gerade auf `deck` liegt — oder `None`.
    fn aktuell<T>(
        &self,
        state: &AppState,
        deck: DeckId,
        f: impl FnOnce(&Operation) -> T,
    ) -> Option<T> {
        let loaded = state.track_info(deck).map(|t| t.generation);
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .rev()
            .find(|o| {
                (o.status == "angewendet" || o.result["ringAngenommen"] == true)
                    && o.request.ziel.deck == deck
                    && if o.request.modus == TransferMode::LiveVerbinden {
                        state.deck_generation(deck) == o.generation
                    } else {
                        loaded == Some(o.generation)
                    }
            })
            .map(f)
    }
    /// Die volle Herkunft für `GET /seq-transfer?deck=` und MCP.
    pub(super) fn deck_source(&self, state: &AppState, deck: DeckId) -> Option<Value> {
        self.aktuell(state, deck, |o| json!({"operationId":o.id,"deck":o.request.ziel.deck,"generation":o.generation,"status":o.status,"modus":o.request.modus,
                "quelle":o.result["quelle"],"abgriff":o.request.abgriff,"bereich":o.request.bereich,
                "trackIds":o.request.auswahl.track_ids,"notenAnzahl":o.request.auswahl.note_ids.len(),
                "pfad":o.result["pfad"],"frames":o.result["frames"],"abtastrate":o.result["abtastrate"],
                "neuereFassungVorhanden":o.result["neuereFassungVorhanden"],"aktuelleQuellrevision":o.result["aktuelleQuellrevision"],
                "quellstatus":o.result["quellstatus"],"grund":o.result["quellgrund"],"callbackBestaetigt":o.result["callbackBestaetigt"],
                "ersetzt":o.result["ersetzt"]}))
    }
    /// Die kompakte Plakette im 10-Hz-Status: Kennung, Fassung und ob es eine neuere
    /// gibt. Spuren, Bereich und Pfad liest, wer sie braucht, über `GET
    /// /seq-transfer?deck=`.
    pub(super) fn deck_plakette(&self, state: &AppState, deck: DeckId) -> Option<Value> {
        self.aktuell(state, deck, |o| json!({"operationId":o.id,"generation":o.generation,"status":o.status,
                "modus":o.request.modus,"quelle":{"projekt":o.result["quelle"]["projekt"],"revision":o.result["quelle"]["revision"]},
                "neuereFassungVorhanden":o.result["neuereFassungVorhanden"],"quellstatus":o.result["quellstatus"],
                "callbackBestaetigt":o.result["callbackBestaetigt"],
                "vorige":o.result["ersetzt"]["operationId"]}))
    }
    fn newer(&self, id: &str, revision: Option<String>) {
        if let Some(o) = self
            .0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter_mut()
            .find(|o| o.id == id)
        {
            o.result["aktuelleQuellrevision"] = json!(revision);
            o.result["neuereFassungVorhanden"] = json!(
                revision
                    .as_deref()
                    .is_some_and(|r| Some(r) != o.result["quelle"]["revision"].as_str())
            );
            o.result["quellstatus"] = json!(if revision.is_some() {
                "gelesen"
            } else {
                "nichtLesbar"
            });
        }
    }
    fn live_revision(&self, id: &str, revision: &str, mask: u64) {
        if let Some(o) = self
            .0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter_mut()
            .find(|o| o.id == id)
        {
            o.result["quelle"]["revision"] = json!(revision);
            o.result["stimmenmaske"] = json!(mask);
            o.result["neuereFassungVorhanden"] = json!(false);
            if mask != 0 {
                o.result["quellgrund"] = Value::Null;
            }
        }
    }
    fn live_stumm(&self, id: &str, grund: &str) {
        if let Some(o) = self
            .0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter_mut()
            .find(|o| o.id == id)
        {
            o.result["stimmenmaske"] = json!(0);
            o.result["quellstatus"] = json!("auswahlFehlt");
            o.result["quellgrund"] = json!(grund);
        }
    }
    fn quellgrund(&self, id: &str, grund: &str) {
        if let Some(o) = self
            .0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter_mut()
            .find(|o| o.id == id)
        {
            o.result["quellgrund"] = json!(grund);
        }
    }
    /// Für `zurueck`: die Anfrage und das Ergebnis eines früheren Auftrags.
    fn frueher(&self, id: &str) -> Option<(TransferRequest, Value)> {
        self.0
            .lock()
            .unwrap_or_else(|p| p.into_inner())
            .iter()
            .find(|o| o.id == id)
            .map(|o| (o.request.clone(), o.result.clone()))
    }
    /// Wie viele Wachjobs bisher gelaufen sind (Test und Diagnose).
    #[cfg(test)]
    fn wachjobs(&self) -> u64 {
        self.1.jobs()
    }
}

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct QueryArgs {
    #[serde(default)]
    token: String,
    operation_id: Option<String>,
    deck: Option<DeckId>,
    projekt: Option<String>,
    seq_deck: Option<DeckId>,
    erwartete_generation: Option<u64>,
}
fn response(status: StatusCode, value: Value) -> Response {
    (
        status,
        [(header::CACHE_CONTROL, "no-store")],
        axum::Json(value),
    )
        .into_response()
}
fn failed(text: impl ToString) -> Value {
    json!({"status":"abgelehnt","grund":text.to_string()})
}
fn neue_id() -> Result<String, String> {
    let mut random = [0u8; 16];
    crate::zufall::fuelle(&mut random).map_err(|e| e.to_string())?;
    Ok(random.iter().map(|b| format!("{b:02x}")).collect())
}

/// Realistischer Bedarf einer Quelllesung: die Projektdatei als Bytes, als
/// JSON-Baum, als Modell und als serialisierte Prüfkopie — grob das Achtfache der
/// Dateigröße, mindestens 4 MiB. Die Live-Quelle schätzt 32 MiB.
fn quellbedarf(name: Option<&str>) -> Bedarf {
    let bytes = match name {
        Some(name) => super::projekte::datei_von(name)
            .and_then(|p| std::fs::metadata(p).ok())
            .map_or(4 * MIB, |m| m.len().saturating_mul(8)),
        None => 32 * MIB,
    };
    Bedarf {
        klasse: Jobklasse::ProjektIo,
        cpu_einheiten: 1,
        io_einheiten: 1,
        bytes_spitze: bytes.clamp(4 * MIB, 192 * MIB),
        bytes_ergebnis_max: 0,
        ergebnis: None,
        absicht: None,
    }
}

fn klassenwort(klasse: Jobklasse) -> &'static str {
    match klasse {
        Jobklasse::ProjektIo => "Projektlesen",
        Jobklasse::Export => "Rendern",
        _ => "Rechnen",
    }
}

/// Führt eine Arbeit einer Übergabe im Broker aus und wartet, solange ihre Klasse
/// voll ist: 25-ms-Schritte, höchstens [`KLASSENFRIST`], der Abbruch des Auftrags
/// wird zwischen den Versuchen gefragt. Die Arbeit liegt in einem Halter und
/// überlebt so eine Abweisung — der Broker verwirft bei einer vollen Klasse die
/// Closure, die er bekommen hat, nicht die Arbeit dahinter. Alles andere als eine
/// volle Klasse (Arbeitsfehler, Abbruch) kommt sofort zurück, mit seinem eigenen
/// Satz.
async fn ausfuehren_mit_platz<T, F>(
    state: &AppState,
    bedarf: Bedarf,
    abort: &AtomicBool,
    arbeit: F,
) -> Result<T, String>
where
    T: Send + 'static,
    F: FnOnce(&crate::ressourcen::Laufschein) -> Result<T, String> + Send + 'static,
{
    let klasse = bedarf.klasse;
    let halter = Arc::new(Mutex::new(Some(arbeit)));
    let frist = tokio::time::Instant::now() + KLASSENFRIST;
    loop {
        let h = Arc::clone(&halter);
        let ergebnis = state
            .ressourcen()
            .ausfuehren(bedarf.clone(), move |schein| {
                let arbeit = h
                    .lock()
                    .unwrap_or_else(|p| p.into_inner())
                    .take()
                    .ok_or_else(|| "Die Arbeit dieser Übergabe lief schon".to_string())?;
                arbeit(schein)
            })
            .await;
        match ergebnis {
            Err(fehler) if super::ws::ist_broker_kapazitaet(&fehler) => {
                if abort.load(Ordering::Acquire) {
                    return Err("Transfer abgebrochen; Deck unverändert".into());
                }
                if tokio::time::Instant::now() >= frist {
                    return Err(format!(
                        "Die Reihe „{}“ der Engine blieb {} s voll ({fehler}); nichts übertragen, Deck unverändert",
                        klassenwort(klasse),
                        KLASSENFRIST.as_secs()
                    ));
                }
                tokio::time::sleep(KLASSENPAUSE).await;
            }
            anderes => return anderes.map_err(|e| e.to_string()),
        }
    }
}

/// Die Rate, in der eine Übergabe gerechnet wird: die des laufenden Geräts.
fn geraeterate(state: &AppState) -> Result<u32, String> {
    state
        .audio()
        .as_ref()
        .map(|a| a.abtastrate)
        .filter(|r| *r > 0)
        .ok_or_else(|| "Audio-Ausgabe läuft nicht".into())
}

fn source(
    state: &AppState,
    name: Option<&str>,
    deck: Option<DeckId>,
) -> Result<(Project, String), String> {
    if let Some(name) = name {
        if !super::projekte::name_erlaubt(name) {
            return Err("Projektname ist nicht erlaubt".into());
        }
        let p = super::projekte::lies_kanonisch_in(&super::projekte::ordner(), name)?
            .ok_or("Projekt fehlt")?;
        return Ok((p.projekt, p.revision));
    }
    let address = deck.map_or(Seqadresse::Global, Seqadresse::Deck);
    let binding = state.seq_zeitlinien_abonnieren();
    let current = binding.borrow()[deck.map_or(0, |d| d.index() + 1)].clone();
    let binding_value = serde_json::to_value(&current).map_err(|e| e.to_string())?;
    let project = state
        .seq_kontext
        .quelle(deck.map_or(255, |d| d.index() as u8), &binding_value);
    // Bei einem kanonischen Plan muss genau dessen Dokument gelten, nie das alte Raster.
    let snapshot =
        super::seq_projekt::projekt_aus_spiegel(state, address, "Live-Sequenzer", "transfer-live")?;
    let mut p = match project {
        Some(p) => (*p).clone(),
        None if binding_value["aktiv"] == true => {
            return Err("Gespielte Quellfassung ist nicht mehr verfügbar".into());
        }
        None => snapshot.clone(),
    };
    // Noten stammen aus dem tatsächlich gespielten Plan; Klang und Kanalzüge
    // aus dem aktuellen Live-Spiegel. Ein Reglergriff darf kein altes Preset rendern.
    let (_, ids) = modell::sequencer(&p, deck)?;
    let ids = ids.to_vec();
    let (live_seq, live_ids) = modell::sequencer(&snapshot, deck)?;
    let live_tracks: Vec<_> = live_ids
        .iter()
        .filter_map(|id| snapshot.tracks.iter().find(|t| &t.id == id))
        .filter(|t| matches!(t.content, crate::projekt::TrackContent::Instrument { .. }))
        .collect();
    let target_ids: Vec<_> = ids
        .iter()
        .filter(|id| {
            p.tracks.iter().any(|t| {
                &t.id == *id && matches!(t.content, crate::projekt::TrackContent::Instrument { .. })
            })
        })
        .cloned()
        .collect();
    // Der Live-Vorrat kann nach einem früheren größeren Projekt breiter sein.
    // Seine ungebundenen Plätze sind keine zusätzlichen Spuren dieses Plans.
    if target_ids.len() > live_tracks.len() {
        return Err("Live-Klang enthält weniger Stimmen als der gespielte Plan".into());
    }
    for source in &snapshot.sources {
        let mut copy = source.clone();
        copy.id = crate::projekt::ObjectId(format!("transfer-live:{}", source.id.0));
        p.sources.retain(|s| s.id != copy.id);
        p.sources.push(copy);
    }
    for (id, live) in target_ids.iter().zip(live_tracks) {
        let target = p
            .tracks
            .iter_mut()
            .find(|t| &t.id == id)
            .ok_or("Planspur fehlt")?;
        target.content = live.content.clone();
        target.channel = live.channel.clone();
        target.enabled = target.enabled && live.enabled;
        if let crate::projekt::TrackContent::Instrument { instrument } = &mut target.content
            && let Some(id) = &mut instrument.sample_source_id
        {
            id.0 = format!("transfer-live:{}", id.0);
        }
    }
    let seq = match deck {
        None => {
            &mut p
                .global_sequencer
                .as_mut()
                .ok_or("Globaler Plan fehlt")?
                .state
        }
        Some(d) => p
            .decks
            .iter_mut()
            .find(|s| s.address == d.index() as u8)
            .and_then(|s| s.sequencer.as_mut())
            .ok_or("Deckplan fehlt")?,
    };
    seq.groove = live_seq.groove.clone();
    // Das gehörte Tempo gehört dem Muster, das gerade klingt.
    crate::projekt::mustertempo::stelle_folge(&mut p.patterns, seq, live_seq.tempo_bpm);
    let mut nachher =
        super::seq_projekt::projekt_aus_spiegel(state, address, "Live-Sequenzer", "transfer-live")?;
    // Wer währenddessen leiser dreht, ändert den Klang nicht.
    if let (Some(neu), Some(alt)) = (&mut nachher.global_sequencer, &snapshot.global_sequencer) {
        neu.state.gain_db = alt.state.gain_db;
    }
    if snapshot != nachher {
        return Err(LIVE_KLANG_GEWECHSELT.into());
    }
    p.validate()?;
    if binding.borrow()[deck.map_or(0, |d| d.index() + 1)]
        .as_ref()
        .map(|e| serde_json::to_value(e).ok())
        != current.as_ref().map(|e| serde_json::to_value(e).ok())
    {
        return Err(LIVE_QUELLE_GEWECHSELT.into());
    }
    let bytes = serde_json::to_vec(&p).map_err(|e| e.to_string())?;
    let revision = crate::projekt::ablage::revision_bytes(&bytes);
    Ok((p, revision))
}

pub(super) async fn read(
    State(state): State<Arc<AppState>>,
    Query(a): Query<QueryArgs>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return StatusCode::NOT_FOUND.into_response();
    }
    if let Some(id) = a.operation_id {
        return match state.seq_transfer.status(&id) {
            Some(v) => response(StatusCode::OK, v),
            None => StatusCode::NOT_FOUND.into_response(),
        };
    }
    if let Some(deck) = a.deck {
        return response(
            StatusCode::OK,
            json!({"deck":deck,"quelle":state.seq_transfer.deck_source(&state,deck),
            "generation":state.track_info(deck).map_or(state.deck_generation(deck),|t|t.generation),
            "wachjobs":state.seq_transfer.1.jobs()}),
        );
    }
    let s = Arc::clone(&state);
    let bedarf = quellbedarf(a.projekt.as_deref());
    // Auch das Lesen der Quelle wartet auf einen Platz seiner Klasse.
    match ausfuehren_mit_platz(&state, bedarf, &AtomicBool::new(false), move |_| {
        let (p,revision) = source(&s,a.projekt.as_deref(),a.seq_deck)?;
        let (seq,tracks) = modell::sequencer(&p,a.seq_deck)?;
        let tempo_bpm = crate::projekt::mustertempo::folge(&p,seq)?;
        Ok::<_, String>(json!({"schema":"hades-seq-transfer-quelle-v1","quelle":{"projekt":a.projekt,
            "projektId":p.id,"revision":revision,"seqDeck":a.seq_deck,"musterId":if seq.chain_enabled {None} else {Some(&seq.playing_pattern_id)}},
            "kette":seq.chain_enabled,"trackIds":tracks,"musterIds":seq.pattern_ids,"ppq":p.ppq,
            "tempoBpm":tempo_bpm}))
    }).await {
        Ok(v) => response(StatusCode::OK,v), Err(e) => response(StatusCode::CONFLICT,failed(e)),
    }
}

/// Der Mixer prüft dasselbe selbst und legt aus einer solchen Quelle keine Route an; diese Prüfung gibt der
/// Bedienung den Grund und hält die Quellwache ehrlich (`wache.rs`).
pub(super) fn live_quelle_pruefen(state: &AppState, deck: DeckId) -> Result<(), String> {
    if deck.index() >= state.aktive_kanaele() {
        return Err(format!(
            "Quelldeck {} läuft nicht mit — nur {} Kanäle sind aktiv",
            deck.kurz().to_uppercase(),
            state.aktive_kanaele()
        ));
    }
    if state.deck_inhalt(deck) != Deckinhalt::Sequenzer {
        return Err(format!(
            "Quelldeck {} führt keinen Sequenzer",
            deck.kurz().to_uppercase()
        ));
    }
    Ok(())
}

/// Unter der Audio-Spiegelfolge, direkt vor dem Ring-Push erneut prüfen.
///
/// `audio` ist der Griff, den der Aufrufer schon hält: Die Sperrfolge ist
/// Steuerfolge → Audio-Lesegriff → Deckbelegung, und ein zweiter Lesegriff auf
/// dieselbe `RwLock` im selben Faden kann hinter einem wartenden Schreiber
/// verklemmen.
pub(in crate::server) fn validate_target(
    state: &AppState,
    audio: Option<&crate::audio::AudioHandle>,
    request: &TransferRequest,
    generation: Option<u64>,
) -> Result<(), String> {
    let deck = request.ziel.deck;
    let Some(audio) = audio else {
        return Err("Audio-Ausgabe läuft nicht".into());
    };
    if deck.index() >= state.aktive_kanaele() {
        return Err("Zieldeck ist nicht aktiv".into());
    }
    if generation.is_some_and(|g| state.deck_generation(deck) != g) {
        return Err("Neuere Deckabsicht hat den Transfer überholt".into());
    }
    if state.deck_inhalt(deck) != Deckinhalt::Track {
        return Err("Ziel führt einen Sequenzer; zuerst ausdrücklich auf Track umschalten".into());
    }
    let laeuft = audio.telemetrie().decks[deck.index()]
        .laeuft
        .load(Ordering::Relaxed);
    if laeuft || state.deck_laeuft_ziel(deck) == super::state::LaufWunsch::An {
        return Err("Spielendes oder zum Spielen angefordertes Ziel wird nicht ersetzt".into());
    }
    let source = state.seq_transfer.deck_source(state, deck);
    let occupied = state.track_info(deck).is_some()
        || state.deck_track(deck).is_some()
        || state.deck_stream(deck).is_some()
        || source.is_some();
    if generation.is_none()
        && source
            .as_ref()
            .is_some_and(|v| v["modus"] == "live-verbinden")
    {
        return Err("Ziel ist live verbunden; zuerst ausdrücklich mit unloadTrack trennen".into());
    }
    match request.konfliktregel {
        ConflictRule::NurWennLeer if occupied => {
            Err("Zieldeck ist belegt; nichts wurde ersetzt".into())
        }
        ConflictRule::ErsetzenWennGestoppt
            if state
                .track_info(deck)
                .map_or(state.deck_generation(deck), |t| t.generation)
                != request.ziel.erwartete_generation.unwrap_or(u64::MAX)
                && generation.is_none() =>
        {
            Err("Zielgeneration stimmt nicht mehr".into())
        }
        _ => Ok(()),
    }
}

/// Prüft das Ziel unter Steuerfolge und Audio-Lesegriff, zieht die neue
/// Deckgeneration und trägt den Auftrag ein. `erwartet` ist der Zielschnappschuss
/// einer Deckplanzeile; er muss bis auf die Generation unverändert sein.
fn reserviere(
    state: &AppState,
    id: &str,
    request: &TransferRequest,
    abort: &Arc<AtomicBool>,
    erwartet: Option<&super::deckplan::TargetSnapshot>,
) -> Result<(u64, Option<super::deckplan::TargetSnapshot>), String> {
    state.in_audio_spiegel_folge(|| {
        let guard = state.audio();
        validate_target(state, guard.as_ref(), request, None)?;
        let reserviert = match (erwartet, guard.as_ref()) {
            (Some(erwartet), Some(audio)) => {
                let _belegung = state.deck_belegung(request.ziel.deck);
                if super::deckplan::snapshot(state, audio, request.ziel.deck) != *erwartet {
                    return Err(
                        "Deckkonflikt: Ziel seit der Planung verändert; nichts ersetzt".into(),
                    );
                }
                Some(erwartet.clone())
            }
            (Some(_), None) => return Err("Audio-Ausgabe läuft nicht".into()),
            (None, _) => None,
        };
        let generation = state.neue_deck_generation(request.ziel.deck);
        state.seq_transfer.start(
            state,
            guard.as_ref(),
            Operation {
                id: id.to_string(),
                request: request.clone(),
                generation,
                status: "angenommen",
                result: Value::Null,
                abort: Arc::clone(abort),
            },
        )?;
        Ok((
            generation,
            reserviert.map(|mut s| {
                s.generation = generation;
                s
            }),
        ))
    })
}

fn vorige_fassung(state: &AppState, deck: DeckId) -> Value {
    state
        .seq_transfer
        .aktuell(state, deck, |o| {
            json!({"operationId":o.id,"revision":o.result["quelle"]["revision"],"pfad":o.result["pfad"]})
        })
        .unwrap_or(Value::Null)
}

pub(super) async fn start(
    State(state): State<Arc<AppState>>,
    Query(a): Query<QueryArgs>,
    axum::Json(request): axum::Json<TransferRequest>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return StatusCode::NOT_FOUND.into_response();
    }
    if let Err(e) = request.validate() {
        return response(StatusCode::BAD_REQUEST, failed(e));
    }
    let id = match neue_id() {
        Ok(id) => id,
        Err(e) => return response(StatusCode::INTERNAL_SERVER_ERROR, failed(e)),
    };
    let abort = Arc::new(AtomicBool::new(false));
    let ersetzt = vorige_fassung(&state, request.ziel.deck);
    let generation = match reserviere(&state, &id, &request, &abort, None) {
        Ok((g, _)) => g,
        Err(e) => return response(StatusCode::CONFLICT, failed(e)),
    };
    let operation = id.clone();
    // `rechnend` setzt `execute`, sobald der Auftrag durch die Schleuse ist.
    tokio::spawn(async move {
        match execute(
            &state,
            &operation,
            &request,
            generation,
            Arc::clone(&abort),
            None,
        )
        .await
        {
            Ok(mut result) => {
                if !ersetzt.is_null() && request.modus != TransferMode::LiveVerbinden {
                    result["ersetzt"] = ersetzt;
                }
                state.seq_transfer.update(&operation, "angewendet", result);
                wache::wachen(Arc::clone(&state), operation, request, generation).await;
            }
            Err(result) => state.seq_transfer.update(&operation, "gescheitert", result),
        }
    });
    response(
        StatusCode::ACCEPTED,
        json!({"schema":"hades-seq-transfer-v1","operationId":id,"status":"angenommen"}),
    )
}

pub(super) async fn cancel(
    State(state): State<Arc<AppState>>,
    Query(a): Query<QueryArgs>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let list = state
        .seq_transfer
        .0
        .lock()
        .unwrap_or_else(|p| p.into_inner());
    match list
        .iter()
        .find(|o| Some(o.id.as_str()) == a.operation_id.as_deref())
    {
        Some(o) if o.status == "angenommen" || o.status == "rechnend" => {
            o.abort.store(true, Ordering::Release);
            response(
                StatusCode::OK,
                json!({"operationId":o.id,"status":"abbruchAngefordert"}),
            )
        }
        Some(o) => response(
            StatusCode::CONFLICT,
            json!({"operationId":o.id,"status":o.status,"grund":"Vorgang ist bereits abgeschlossen"}),
        ),
        None => StatusCode::NOT_FOUND.into_response(),
    }
}

/// Entfernt eine Übergabedatei, die kein Deck übernommen hat. Ein Fehler beim
/// Entfernen steht im Ergebnis, er wird nicht verschwiegen.
async fn entferne_uebergabe(path: &Path, result: &mut Value) {
    let pfad = crate::bibliothek::vereinheitliche(path);
    match tokio::fs::remove_file(path).await {
        Ok(()) => result["dateiEntfernt"] = json!(true),
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => {
            result["dateiEntfernt"] = json!(true);
        }
        Err(e) => {
            tracing::warn!(pfad = %path.display(), fehler = %e, "Übergabedatei nicht entfernt");
            result["dateiEntfernt"] = json!(false);
            result["bereinigungsfehler"] = json!(e.to_string());
        }
    }
    if result["dateiEntfernt"] == true
        && let Some(o) = result.as_object_mut()
    {
        o.remove("pfad");
        o.insert("entfernterPfad".into(), json!(pfad));
    }
}

/// Bedarf an Platz für eine Übergabe von `frames` Stereo-Float-Frames.
fn uebergabeplatz(frames: u64) -> Option<u64> {
    frames.checked_mul(8)?.checked_add(44 + PLATZRESERVE)
}

async fn execute(
    state: &Arc<AppState>,
    id: &str,
    request: &TransferRequest,
    generation: u64,
    abort: Arc<AtomicBool>,
    erwartet: Option<super::deckplan::TargetSnapshot>,
) -> Result<Value, Value> {
    let rate = geraeterate(state).map_err(failed)?;
    // Die Rechenphase in der Reihenfolge der Annahme. Wer wartet, bleibt `angenommen`;
    // `rechnend` heisst ab jetzt: durch die Schleuse.
    let schleuse = state.seq_transfer.schleuse(&abort).await.map_err(failed)?;
    state.seq_transfer.update(id, "rechnend", Value::Null);
    let s = Arc::clone(state);
    let q = request.clone();
    let (project, mask, plan) = ausfuehren_mit_platz(
        state,
        quellbedarf(q.quelle.projekt.as_deref()),
        &abort,
        move |_| {
            let (project, revision) = source(&s, q.quelle.projekt.as_deref(), q.quelle.seq_deck)?;
            if revision != q.quelle.revision {
                return Err("Quellrevision stimmt nicht mehr; Quelle neu lesen".to_string());
            }
            let (_, mask) = q.select(&project)?;
            let plan = if q.modus == TransferMode::LiveVerbinden {
                None
            } else {
                Some(q.plan(&project, rate)?)
            };
            Ok((project, mask, plan))
        },
    )
    .await
    .map_err(failed)?;
    let mut result = json!({"operationId":id,"deck":request.ziel.deck,"generation":generation,
        "modus":request.modus,"quelle":request.quelle,"auswahl":request.auswahl,"bereich":request.bereich,
        "abgriff":request.abgriff,"neuereFassungVorhanden":false,"transport":"unabhaengigerDecktransport"});
    result["quelle"]["projektId"] = json!(project.id);
    if request.modus == TransferMode::LiveVerbinden {
        // Live rechnet nichts mehr; Ring und Bestätigung warten nicht in der Schleuse.
        drop(schleuse);
        let source_address = request
            .quelle
            .seq_deck
            .map_or(Seqadresse::Global, Seqadresse::Deck);
        state
            .in_audio_spiegel_folge(|| {
                let guard = state.audio();
                validate_target(state, guard.as_ref(), request, Some(generation))?;
                // Der Mixer weist sie ebenfalls ab; hier bekommt die Bedienung den Grund.
                if let Some(quelle) = request.quelle.seq_deck {
                    live_quelle_pruefen(state, quelle)?;
                }
                if abort.load(Ordering::Acquire) {
                    return Err("Transfer abgebrochen".into());
                }
                let audio = guard.as_ref().ok_or("Audio-Ausgabe läuft nicht")?;
                if !audio.sende_alle(vec![
                    SeqBefehl::Transfer(request.ziel.deck, mask).an(source_address),
                    AudioBefehl::DeckQuellMarke(request.ziel.deck, generation),
                ]) {
                    return Err("Befehlspuffer voll; Live-Verbindung unverändert".into());
                }
                Ok::<_, String>(())
            })
            .map_err(failed)?;
        result["transport"] = json!("folgtQuelltransport;ZielkanalformungBleibtWirksam");
        result["stimmenmaske"] = json!(mask);
        result["ringAngenommen"] = json!(true);
        result["callbackBestaetigt"] = json!(false);
        state.seq_transfer.update(id, "uebergeben", result.clone());
        confirm(state, request.ziel.deck, generation)
            .await
            .map_err(|e| {
                result["grund"] = json!(e);
                result.clone()
            })?;
        result["callbackBestaetigt"] = json!(true);
        return Ok(result);
    }
    let plan = plan.ok_or_else(|| failed("Transferplan fehlt"))?;
    let frames = plan.frames;
    if frames
        .checked_mul(8)
        .is_none_or(|n| n > 3_800 * 1024 * 1024)
    {
        return Err(failed(
            "Transfer überschreitet die WAV-Grenze; es wird nichts gekürzt",
        ));
    }
    // Platz vor dem Rechnen: Eine volle Platte soll nicht erst nach Minuten am letzten
    // Block scheitern.
    let ordner = crate::muster::beat_ordner().join("uebergaben");
    if let Err(e) = std::fs::create_dir_all(&ordner) {
        return Err(failed(format!("Übergabeordner nicht anlegbar: {e}")));
    }
    let bedarf = uebergabeplatz(frames).ok_or_else(|| failed("Transfer ist zu groß"))?;
    if let Err(e) = crate::schnitt::pruefe_stream_platz(&ordner, bedarf) {
        return Err(failed(e));
    }
    let bpm = plan.tempo_bpm;
    let mut samples = Vec::new();
    let a = Arc::clone(&abort);
    let intent = super::arrangement_audio::ArrangementAbsicht {
        klasse: Jobklasse::Export,
        bereich: format!("transfer-{id}"),
        generation,
        rate,
        quell_bereich: None,
        abbruch: Arc::new(move || a.load(Ordering::Acquire)),
    };
    for (index, track) in plan.tracks.iter().enumerate() {
        if matches!(&track.content,crate::projekt::TrackContent::Instrument {instrument} if instrument.sample_source_id.is_some())
        {
            let sample =
                super::mustervorhoeren::sample_mit_absicht(state, &project, track, &intent, index)
                    .await
                    .map_err(failed)?;
            samples.push((track.id.clone(), sample));
        }
    }
    let peak = crate::audio::mustervorhoeren::transfer_bytes(&plan).map_err(failed)?;
    let peak = super::sampler_worker::arbeitsbytes(&samples, rate, peak).map_err(failed)?;
    let path = ordner.join(format!("transfer-{id}.wav"));
    let output = path.clone();
    let flag = Arc::clone(&abort);
    let committed = Arc::new(AtomicBool::new(false));
    let committed_worker = Arc::clone(&committed);
    let rendered=ausfuehren_mit_platz(state, Bedarf {klasse:Jobklasse::Export,cpu_einheiten:1,io_einheiten:1,
        bytes_spitze:peak,bytes_ergebnis_max:0,ergebnis:None,absicht:None},&abort,move |permit| {
        let mut cancelled=|| flag.load(Ordering::Acquire) || permit.soll_abbrechen();
        let stereo=super::sampler_worker::vorbereiten(&samples,rate,&mut cancelled)?;
        let written=crate::ressourcen::schreibweg::schreiben_mit_wahl_mit_abbruch(&output,false,&mut cancelled,
            |temp,cancelled| {
                let mut writer=crate::aufnahme::WavSchreiber::neu(temp,rate,2).map_err(|e|e.to_string())?;
                crate::audio::mustervorhoeren::stream_transfer(plan,&stereo,cancelled,&mut |block|writer.schreibe(block).map_err(|e|e.to_string()))?;
                writer.sichere().map_err(|e|e.to_string())?;
                drop(writer);
                // Die Endprüfung der Exportlinie nach dem Schließen des Schreibers und vor dem
                // Veröffentlichen: vollständig dekodiert, genau `frames` Frames in der Rate des Geräts.
                // Eine abgeschnittene Temp wird so nie die Übergabedatei eines Decks; der Schreibweg
                // räumt sie weg.
                crate::muster::endpruefung_vor_veroeffentlichung_in_rate(temp,&output,frames,rate,cancelled)
                    .map_err(|e|if cancelled() {"Transfer abgebrochen".to_string()} else {e})
            },|e|e.to_string(),||"Transfer abgebrochen".to_string(),|p,e|tracing::warn!(pfad=%p.display(),fehler=%e,"Transferbereinigung fehlgeschlagen"));
        if written.is_ok() {committed_worker.store(true,Ordering::Release);}
        written
    }).await;
    // Gerechnet ist; Laden und Bestätigen des Decks warten nicht in der Schleuse
    // (das Laden hat eigene Kapazitätsfristen in `deck_stream`).
    drop(schleuse);
    result["abtastrate"] = json!(rate);
    let pruefung = match rendered {
        Ok(pruefung) => pruefung,
        Err(e) => {
            result["grund"] = json!(e.to_string());
            result["dateiFertig"] = json!(committed.load(Ordering::Acquire));
            if committed.load(Ordering::Acquire) {
                result["pfad"] = json!(crate::bibliothek::vereinheitliche(&path));
                result["frames"] = json!(frames);
                entferne_uebergabe(&path, &mut result).await;
            }
            return Err(result);
        }
    };
    result["endpruefung"] = serde_json::to_value(&pruefung).map_err(failed)?;
    result["dateiFertig"] = json!(true);
    result["pfad"] = json!(crate::bibliothek::vereinheitliche(&path));
    result["frames"] = json!(frames);
    result["loopVonFrame"] = json!(0);
    result["loopBisFrame"] = json!(frames);
    result["bpm"] = json!(bpm);
    let anker_s = anker_im_bereich(request.bereich.map_or(0, |b| b.von_tick), bpm);
    result["ankerS"] = json!(anker_s);
    result["endregel"] = json!("exaktesBereichsendeOhneAngehaengteFahne");
    if abort.load(Ordering::Acquire) {
        result["grund"] = json!("Abgebrochen; Deck unverändert, Übergabedatei entfernt");
        entferne_uebergabe(&path, &mut result).await;
        return Err(result);
    }
    // Der Dateibeleg der eigenen Übergabe — gerechnet vor der Steuerfolge, unter ihr
    // wird nur noch verglichen.
    let erwartet = match erwartet {
        Some(snapshot) => match super::deckplan::source_seal(state, &path.to_string_lossy()) {
            Ok(seal) => Some((snapshot, seal)),
            Err(e) => {
                result["grund"] = json!(e);
                entferne_uebergabe(&path, &mut result).await;
                return Err(result);
            }
        },
        None => None,
    };
    let loaded = super::ws::lade_transfer(
        state,
        request.clone(),
        generation,
        path.clone(),
        frames,
        rate,
        Arc::clone(&abort),
        projekttempo(bpm, anker_s, frames, rate),
        erwartet,
    )
    .await;
    match loaded {
        Event::TrackLoaded { track, .. } if track.frames == frames => {
            result["deckquelle"] = serde_json::to_value(track).map_err(failed)?;
            result["ringAngenommen"] = json!(true);
            result["callbackBestaetigt"] = json!(false);
            state.seq_transfer.update(id, "uebergeben", result.clone());
            // Ab hier gehört die Datei dem Deck: Auch eine ausbleibende
            // Bestätigung entfernt sie nicht, das Deck liest aus ihr.
            confirm(state, request.ziel.deck, generation)
                .await
                .map_err(|e| {
                    result["grund"] = json!(e);
                    result.clone()
                })?;
            result["callbackBestaetigt"] = json!(true);
            Ok(result)
        }
        other => {
            result["grund"] = json!("Deckübernahme fehlgeschlagen; Übergabedatei entfernt");
            result["deckAntwort"] = serde_json::to_value(other).map_err(failed)?;
            entferne_uebergabe(&path, &mut result).await;
            Err(result)
        }
    }
}

async fn confirm(state: &AppState, deck: DeckId, generation: u64) -> Result<(), String> {
    for _ in 0..200 {
        if state.deck_generation(deck) != generation {
            return Err("Übernahme durch eine neuere Deckabsicht überholt".into());
        }
        let applied = state.audio().as_ref().is_some_and(|a| {
            a.telemetrie().decks[deck.index()]
                .transfer_angewendet
                .load(Ordering::Acquire)
                == generation
        });
        if applied {
            return Ok(());
        }
        tokio::time::sleep(std::time::Duration::from_millis(10)).await;
    }
    Err("Übernahme im Ring angenommen, aber kein bestätigter Callbackblock innerhalb von zwei Sekunden".into())
}

/// Wie „Neu übertragen“ nur mit der zuvor gelesenen Deckgeneration; nichts wird neu
/// gerechnet, die Wache meldet danach wieder, dass es eine neuere Fassung gibt.
pub(super) async fn zurueck(
    State(state): State<Arc<AppState>>,
    Query(a): Query<QueryArgs>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return StatusCode::NOT_FOUND.into_response();
    }
    let (Some(alt), Some(erwartet)) = (a.operation_id.as_deref(), a.erwartete_generation) else {
        return response(
            StatusCode::BAD_REQUEST,
            failed("Zurück braucht operationId der vorigen Fassung und erwarteteGeneration"),
        );
    };
    let Some((mut request, alt_ergebnis)) = state.seq_transfer.frueher(alt) else {
        return response(
            StatusCode::NOT_FOUND,
            failed("Vorige Fassung ist nicht mehr bekannt"),
        );
    };
    let (Some(pfad), Some(frames), Some(rate)) = (
        alt_ergebnis["pfad"].as_str().map(std::path::PathBuf::from),
        alt_ergebnis["frames"].as_u64(),
        alt_ergebnis["abtastrate"]
            .as_u64()
            .and_then(|r| u32::try_from(r).ok()),
    ) else {
        return response(
            StatusCode::CONFLICT,
            failed("Die vorige Fassung hat keine erhaltene Übergabedatei"),
        );
    };
    if request.modus == TransferMode::LiveVerbinden || !pfad.is_file() {
        return response(
            StatusCode::CONFLICT,
            failed("Die vorige Fassung ist keine erhaltene Audiodatei mehr"),
        );
    }
    request.konfliktregel = ConflictRule::ErsetzenWennGestoppt;
    request.ziel.erwartete_generation = Some(erwartet);
    let tempo = alt_ergebnis["bpm"]
        .as_f64()
        .zip(alt_ergebnis["ankerS"].as_f64())
        .and_then(|(bpm, anker_s)| projekttempo(bpm, anker_s, frames, rate));
    let id = match neue_id() {
        Ok(id) => id,
        Err(e) => return response(StatusCode::INTERNAL_SERVER_ERROR, failed(e)),
    };
    let abort = Arc::new(AtomicBool::new(false));
    let ersetzt = vorige_fassung(&state, request.ziel.deck);
    let generation = match reserviere(&state, &id, &request, &abort, None) {
        Ok((g, _)) => g,
        Err(e) => return response(StatusCode::CONFLICT, failed(e)),
    };
    let operation = id.clone();
    let alt_id = alt.to_string();
    tokio::spawn(async move {
        let mut result = alt_ergebnis;
        result["operationId"] = json!(operation);
        result["generation"] = json!(generation);
        result["wiederhergestelltAus"] = json!(alt_id);
        result["ersetzt"] = ersetzt;
        result["neuereFassungVorhanden"] = json!(false);
        for feld in ["deckquelle", "grund", "deckAntwort"] {
            if let Some(o) = result.as_object_mut() {
                o.remove(feld);
            }
        }
        state
            .seq_transfer
            .update(&operation, "rechnend", result.clone());
        let loaded = super::ws::lade_transfer(
            &state,
            request.clone(),
            generation,
            pfad,
            frames,
            rate,
            Arc::clone(&abort),
            tempo,
            None,
        )
        .await;
        match loaded {
            Event::TrackLoaded { track, .. } if track.frames == frames => {
                result["deckquelle"] = serde_json::to_value(track).unwrap_or(Value::Null);
                result["ringAngenommen"] = json!(true);
                result["callbackBestaetigt"] = json!(false);
                state
                    .seq_transfer
                    .update(&operation, "uebergeben", result.clone());
                match confirm(&state, request.ziel.deck, generation).await {
                    Ok(()) => {
                        result["callbackBestaetigt"] = json!(true);
                        state.seq_transfer.update(&operation, "angewendet", result);
                        wache::wachen(Arc::clone(&state), operation, request, generation).await;
                    }
                    Err(e) => {
                        result["grund"] = json!(e);
                        state.seq_transfer.update(&operation, "gescheitert", result);
                    }
                }
            }
            other => {
                result["grund"] = json!("Vorige Fassung nicht übernommen; Deck unverändert");
                result["deckAntwort"] = serde_json::to_value(other).unwrap_or(Value::Null);
                state.seq_transfer.update(&operation, "gescheitert", result);
            }
        }
    });
    response(
        StatusCode::ACCEPTED,
        json!({"schema":"hades-seq-transfer-v1","operationId":id,"status":"angenommen","wiederhergestelltAus":alt}),
    )
}

/// Was eine Projektzeile des Deckplans bei der Planung zusagt: die geprüfte
/// Revision und die Deckfassung in Geräterate.
#[derive(Clone, Debug, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub(super) struct Planquelle {
    pub projekt_id: String,
    pub revision: String,
    pub frames: u64,
    pub abtastrate: u32,
    pub bpm: f64,
    pub schlaege: u32,
}

/// Wo in der Übergabedatei die erste Eins liegt, in Sekunden: am Anfang, oder beim nächsten Takt, wenn der Bereich
/// mitten in einem beginnt.
fn anker_im_bereich(von_tick: i64, bpm: f64) -> f64 {
    let ppq = i64::from(crate::projekt::PPQ);
    (-von_tick).rem_euclid(4 * ppq) as f64 / ppq as f64 * 60.0 / bpm
}

/// Das Raster der Übergabe für das Deck. `None`, wenn keine Eins in der Datei liegt (ein Ausschnitt unter einem Takt)
/// oder das Tempo außerhalb des Deckbereichs steht; dann gilt die Analyse wie bei jeder Datei.
fn projekttempo(
    bpm: f64,
    anker_s: f64,
    frames: u64,
    rate: u32,
) -> Option<super::decktempo::DeckTempo> {
    super::decktempo::DeckTempo::pruefe(
        Some(bpm),
        anker_s,
        frames as f64 / f64::from(rate),
        super::decktempo::Tempoart::Projekt,
    )
    .ok()
    .flatten()
}

/// Wie viele ganze Schläge ein Tickbereich umfasst — oder warum er für einen
/// Gruppenstart nicht taugt.
pub(super) fn schlaege(request: &TransferRequest) -> Result<u32, String> {
    let bereich = request
        .bereich
        .ok_or("Eine Projektzeile braucht einen Bereich (von Takt, bis Takt)")?;
    let ppq = i64::from(crate::projekt::PPQ);
    let laenge = bereich.bis_tick - bereich.von_tick;
    if laenge <= 0 || laenge % ppq != 0 {
        return Err("Der Bereich einer Projektzeile liegt auf ganzen Schlägen".into());
    }
    u32::try_from(laenge / ppq).map_err(|_| "Bereich ist zu lang".into())
}

/// Plant eine Projektzeile: Projekt lesen, Revision vergleichen, Auswahl
/// prüfen und den Bereich in Geräterate übersetzen — nichts wird gerechnet.
pub(super) async fn plane_fuer_deckplan(
    state: &Arc<AppState>,
    request: &TransferRequest,
) -> Result<Planquelle, String> {
    request.validate()?;
    if request.modus == TransferMode::LiveVerbinden {
        return Err("Ein Deckplan legt unabhängige Audiofassungen; Live verbinden gehört nicht in eine Planzeile".into());
    }
    if request.quelle.projekt.is_none() {
        return Err("Eine Projektzeile nennt ein gespeichertes Projekt".into());
    }
    let schlaege = schlaege(request)?;
    let rate = geraeterate(state)?;
    let s = Arc::clone(state);
    let q = request.clone();
    // Die Planung wartet wie die Übergabe auf einen Platz ihrer Klasse.
    ausfuehren_mit_platz(
        state,
        quellbedarf(q.quelle.projekt.as_deref()),
        &AtomicBool::new(false),
        move |_| {
            let (project, revision) = source(&s, q.quelle.projekt.as_deref(), q.quelle.seq_deck)?;
            if revision != q.quelle.revision {
                return Err("Quellrevision stimmt nicht mehr; Quelle neu lesen".to_string());
            }
            let plan = q.plan(&project, rate)?;
            Ok(Planquelle {
                projekt_id: project.id.0.clone(),
                revision,
                frames: plan.frames,
                abtastrate: rate,
                bpm: plan.tempo_bpm,
                schlaege,
            })
        },
    )
    .await
}

/// Überträgt eine Projektzeile des Deckplans — derselbe Weg wie
/// `PUT /seq-transfer`, zusätzlich gegen den Zielschnappschuss der Planung
/// geprüft. Der Auftrag steht danach wie jeder andere in der Historie: mit
/// Plakette am Deck, Quellwache und Abbruch über seine operationId.
pub(super) async fn uebertrage_fuer_deckplan(
    state: &Arc<AppState>,
    request: TransferRequest,
    erwartet: super::deckplan::TargetSnapshot,
    abort: Arc<AtomicBool>,
) -> Result<Value, Value> {
    request.validate().map_err(failed)?;
    let id = neue_id().map_err(failed)?;
    let ersetzt = vorige_fassung(state, request.ziel.deck);
    let (generation, reserviert) =
        reserviere(state, &id, &request, &abort, Some(&erwartet)).map_err(failed)?;
    // `rechnend` setzt `execute` nach der Schleuse.
    match execute(state, &id, &request, generation, abort, reserviert).await {
        Ok(mut result) => {
            if !ersetzt.is_null() {
                result["ersetzt"] = ersetzt;
            }
            state.seq_transfer.update(&id, "angewendet", result.clone());
            tokio::spawn(wache::wachen(Arc::clone(state), id, request, generation));
            Ok(result)
        }
        Err(mut result) => {
            result["operationId"] = json!(id);
            state
                .seq_transfer
                .update(&id, "gescheitert", result.clone());
            Err(result)
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    fn request() -> TransferRequest {
        serde_json::from_value(json!({"quelle":{"revision":"r1"},"modus":"momentaufnahme",
            "abgriff":"nach-spurkanal-vor-master","ziel":{"deck":"b"},"konfliktregel":"nur-wenn-leer"})).unwrap()
    }
    #[test]
    fn belegtes_oder_zum_spielen_angefordertes_deck_bleibt_unveraendert() {
        let (state, _ring) = super::super::ws::tests::zustand_mit_ring(32);
        let r = request();
        let pruefe = |g| validate_target(&state, state.audio().as_ref(), &r, g);
        assert!(pruefe(None).is_ok());
        state.setze_deck_track(
            DeckId::B,
            Some(Arc::new(crate::decode::TrackPuffer::aus_samples(
                vec![0.1; 960].into_boxed_slice(),
                2,
                48_000,
                480,
            ))),
        );
        assert!(pruefe(None).is_err());
        assert!(state.deck_track(DeckId::B).is_some());
        state.setze_deck_track(DeckId::B, None);
        state.setze_deck_laeuft_ziel(DeckId::B, super::super::state::LaufWunsch::An, 1);
        assert!(pruefe(None).is_err());
    }
    #[test]
    fn neuere_deckabsicht_gewinnt_auch_nach_langer_renderarbeit() {
        let (state, _ring) = super::super::ws::tests::zustand_mit_ring(32);
        let r = request();
        let old = state.neue_deck_generation(DeckId::B);
        assert!(validate_target(&state, state.audio().as_ref(), &r, Some(old)).is_ok());
        let new = state.neue_deck_generation(DeckId::B);
        assert!(validate_target(&state, state.audio().as_ref(), &r, Some(old)).is_err());
        assert_eq!(state.deck_generation(DeckId::B), new);
    }

    /// Ein Track-Deck und ein Deck hinter der Kanalzahl werden mit Grund abgewiesen — der Mixer legte aus ihnen eine
    /// Route an, die das Ziel stumm schaltete. Dieselbe Prüfung lässt die Quellwache einer Route folgen.
    #[test]
    fn live_quelle_ist_ein_deck_sequenzer_innerhalb_der_kanalzahl() {
        let (state, _ring) = super::super::ws::tests::zustand_mit_ring(32);
        let c = DeckId::neu(2).unwrap();
        state.spiegle(|m| m.aktive_kanaele = 4);
        let grund = live_quelle_pruefen(&state, c).unwrap_err();
        assert!(grund.contains("keinen Sequenzer"), "{grund}");
        state.setze_deck_inhalt(c, Deckinhalt::Sequenzer);
        assert!(live_quelle_pruefen(&state, c).is_ok());
        state.spiegle(|m| m.aktive_kanaele = 2);
        let grund = live_quelle_pruefen(&state, c).unwrap_err();
        assert!(grund.contains("läuft nicht mit"), "{grund}");
    }

    /// Die Übergabe rechnet in der Rate des laufenden Geräts — am Funkkopfhörer 44,1
    /// kHz, nicht fest 48 kHz.
    #[test]
    fn uebergabe_rechnet_in_geraeterate() {
        let (state, _ring) = super::super::ws::tests::zustand_mit_ring(32);
        let rate = geraeterate(&state).unwrap();
        assert_eq!(rate, state.audio().as_ref().unwrap().abtastrate);
        let p = crate::projekt::migration::migrate(
            &json!({"sequenzer":{"bpm":120.0,"laeuft":true,"muster":[[true],[],[],[]]}}),
            "rate",
        )
        .unwrap();
        let mut r = request();
        r.bereich = Some(modell::TickRange {
            von_tick: 0,
            bis_tick: 4 * i64::from(crate::projekt::PPQ) * 4,
        });
        // Vier Takte bei 120 BPM sind acht Sekunden — in jeder Geräterate.
        assert_eq!(r.plan(&p, 44_100).unwrap().frames, 352_800);
        assert_eq!(r.plan(&p, 48_000).unwrap().frames, 384_000);
        assert_eq!(schlaege(&r).unwrap(), 16);
        r.bereich = Some(modell::TickRange {
            von_tick: 0,
            bis_tick: 100,
        });
        assert!(schlaege(&r).is_err(), "kein Bruchteil eines Schlags");
    }

    /// Platz wird vor dem Rechnen geprüft; eine nicht übernommene Datei verschwindet,
    /// ein Fehler dabei steht im Ergebnis.
    #[tokio::test]
    async fn nicht_uebernommene_uebergabe_wird_entfernt() {
        assert_eq!(uebergabeplatz(1000), Some(8000 + 44 + PLATZRESERVE));
        assert_eq!(uebergabeplatz(u64::MAX), None);
        let ordner = crate::testordner::Testordner::neu("transfer-g1");
        let pfad = ordner.join("transfer-x.wav");
        std::fs::write(&pfad, b"RIFF").unwrap();
        let mut ergebnis = json!({"pfad": pfad.to_string_lossy()});
        entferne_uebergabe(&pfad, &mut ergebnis).await;
        assert!(!pfad.exists());
        assert_eq!(ergebnis["dateiEntfernt"], true);
        assert!(ergebnis.get("pfad").is_none());
        assert!(ergebnis["entfernterPfad"].is_string());
        // Ein zweites Mal: nichts mehr da, kein Fehler.
        let mut nochmal = json!({});
        entferne_uebergabe(&pfad, &mut nochmal).await;
        assert_eq!(nochmal["dateiEntfernt"], true);
    }

    /// Eine Übergabe ohne Anlass kostet die Wache keinen Haushaltsjob — Sichern und
    /// Laden der Oberfläche finden ihre Plätze frei. Ein geladener Track mit dieser
    /// Generation, ohne Datei und ohne Analyse.
    fn track_auf(state: &AppState, deck: DeckId) -> u64 {
        let generation = state.neue_deck_generation(deck);
        state.setze_track_info(
            deck,
            Some(super::super::protocol::TrackInfo {
                generation,
                tempo_quelle: None,
                name: "transfer.wav".into(),
                dauer_s: 2.0,
                abtastrate: 48_000,
                kanaele: 2,
                frames: 96_000,
                enc_delay: 0,
                enc_padding: 0,
                ladedauer_ms: 0,
                speicher_mib: 0.0,
                wellenform_url: String::new(),
                wellenform_stride: 0,
                wellenform_buckets: 0,
                wellenform_ms: 0,
                analyse: None,
                analyse_fenster_s: None,
                dekodier_hinweis: None,
            }),
        );
        generation
    }

    #[test]
    fn uebergabe_nimmt_tempo_und_eins_aus_dem_projekt() {
        let ppq = i64::from(crate::projekt::PPQ);
        assert_eq!(anker_im_bereich(0, 137.0), 0.0);
        assert_eq!(anker_im_bereich(8 * ppq, 137.0), 0.0);
        // Ab dem zweiten Schlag eines Takts fehlen drei Schläge bis zur Eins: bei 120 BPM anderthalb Sekunden.
        assert!((anker_im_bereich(5 * ppq, 120.0) - 1.5).abs() < 1e-12);
        let t = projekttempo(137.0, 0.0, 96_000, 48_000).unwrap();
        assert_eq!(t.art, super::super::decktempo::Tempoart::Projekt);
        assert_eq!(t.raster(), (0.0, 60.0 / 137.0));
        assert!(
            projekttempo(120.0, 1.5, 48_000, 48_000).is_none(),
            "in einer Sekunde Datei liegt die Eins nicht"
        );
    }

    /// `HADES_VERTRAG_SCHREIBEN=1` schreibt die Datei neu.
    #[test]
    fn transfervertrag_ist_die_serialisierte_engineantwort() {
        let (state, _ring) = super::super::ws::tests::zustand_mit_ring(32);
        let generation = track_auf(&state, DeckId::B);
        let mut r = request();
        r.quelle.projekt = Some("Vertrag".into());
        r.quelle.projekt_id = Some("projekt-1".into());
        state
            .seq_transfer
            .start(
                &state,
                state.audio().as_ref(),
                Operation {
                    id: "op-vertrag".into(),
                    request: r.clone(),
                    generation,
                    status: "angenommen",
                    result: Value::Null,
                    abort: Arc::new(AtomicBool::new(false)),
                },
            )
            .unwrap();
        // Dieselben Felder wie `execute` für eine Momentaufnahme.
        let mut ergebnis = json!({"operationId":"op-vertrag","deck":r.ziel.deck,"generation":generation,
            "modus":r.modus,"quelle":r.quelle,"auswahl":r.auswahl,"bereich":r.bereich,"abgriff":r.abgriff,
            "neuereFassungVorhanden":false,"transport":"unabhaengigerDecktransport"});
        ergebnis["quelle"]["projektId"] = json!("projekt-1");
        for (feld, wert) in [
            ("abtastrate", json!(44_100)),
            ("dateiFertig", json!(true)),
            (
                "pfad",
                json!("daten/beats/uebergaben/transfer-op-vertrag.wav"),
            ),
            ("frames", json!(88_200)),
            ("loopVonFrame", json!(0)),
            ("loopBisFrame", json!(88_200)),
            ("bpm", json!(120.0)),
            ("ankerS", json!(0.0)),
            ("endregel", json!("exaktesBereichsendeOhneAngehaengteFahne")),
            ("ringAngenommen", json!(true)),
            ("callbackBestaetigt", json!(true)),
        ] {
            ergebnis[feld] = wert;
        }
        state
            .seq_transfer
            .update("op-vertrag", "angewendet", ergebnis);
        let vertrag = json!({
            "start": {"schema":"hades-seq-transfer-v1","operationId":"op-vertrag","status":"angenommen"},
            "status": state.seq_transfer.status("op-vertrag"),
            "deck": {"deck":DeckId::B,"quelle":state.seq_transfer.deck_source(&state, DeckId::B),
                "generation":generation,"wachjobs":0},
            "plakette": state.seq_transfer.deck_plakette(&state, DeckId::B),
        });
        let text = serde_json::to_string_pretty(&vertrag).unwrap() + "\n";
        let pfad = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../proben/vertraege/transfer.json");
        if std::env::var("HADES_VERTRAG_SCHREIBEN").as_deref() == Ok("1") {
            std::fs::create_dir_all(pfad.parent().unwrap()).unwrap();
            std::fs::write(&pfad, &text).unwrap();
        }
        let datei = std::fs::read_to_string(&pfad)
            .unwrap_or_default()
            .replace("\r\n", "\n");
        assert_eq!(datei, text, "proben/vertraege/transfer.json ist veraltet");
        assert_eq!(
            vertrag["deck"]["quelle"]["deck"], "b",
            "die Deckquelle nennt ihr Deck"
        );
    }

    /// Kommt die Quelle wieder, liest der nächste Takt sie (geprüft wird hier die erste Hälfte; die zweite hängt an einem
    /// lesbaren Live-Spiegel).
    #[tokio::test]
    async fn quellwache_schliesst_eine_weggefallene_live_quelle() {
        let (state, mut ring) = super::super::ws::tests::zustand_mit_ring(64);
        state.spiegle(|m| m.aktive_kanaele = 4);
        let c = DeckId::neu(2).unwrap();
        let mut r = request();
        r.modus = TransferMode::LiveVerbinden;
        r.abgriff = "nach-spurkanal-vor-sendfx".into();
        r.quelle.seq_deck = Some(c);
        let generation = state.neue_deck_generation(DeckId::B);
        let id = "live-r3".to_string();
        state
            .seq_transfer
            .start(
                &state,
                state.audio().as_ref(),
                Operation {
                    id: id.clone(),
                    request: r.clone(),
                    generation,
                    status: "angenommen",
                    result: Value::Null,
                    abort: Arc::new(AtomicBool::new(false)),
                },
            )
            .unwrap();
        state.seq_transfer.update(
            &id,
            "angewendet",
            json!({"quelle":{"revision":"r1"},"stimmenmaske":1}),
        );
        assert!(
            state.seq_transfer.deck_source(&state, DeckId::B).is_some(),
            "die Route liegt auf B"
        );
        let wache = tokio::spawn(wache::wachen(Arc::clone(&state), id.clone(), r, generation));
        tokio::time::sleep(wache::TAKT * 3).await;
        assert!(!wache.is_finished(), "die Wache läuft weiter");
        let status = state.seq_transfer.status(&id).unwrap();
        let ergebnis = &status["ergebnis"];
        assert_eq!(ergebnis["stimmenmaske"], 0, "{ergebnis}");
        assert!(
            ergebnis["quellgrund"]
                .as_str()
                .is_some_and(|g| g.contains("keinen Sequenzer")),
            "{ergebnis}"
        );
        let mut geschlossen = 0;
        while let Some(b) = super::super::ws::tests::naechster_audiobefehl(&mut ring) {
            if matches!(
                b,
                AudioBefehl::Seq(Seqadresse::Deck(d), SeqBefehl::Transfer(DeckId::B, 0)) if d == c
            ) {
                geschlossen += 1;
            }
        }
        assert_eq!(geschlossen, 1, "genau einmal geschlossen, nicht je Takt");
        wache.abort();
    }

    #[tokio::test]
    async fn ruhige_quellwache_belegt_keinen_projekt_io_platz() {
        let (state, _ring) = super::super::ws::tests::zustand_mit_ring(32);
        // Sechzehn Wachen auf gespeicherte Projekte, die sich nicht ändern.
        let mut wachen = Vec::new();
        for i in 0..16u8 {
            let deck = DeckId::neu(i).unwrap();
            let generation = track_auf(&state, deck);
            let mut r = request();
            r.ziel.deck = deck;
            r.quelle.projekt = Some(format!("Ruhig{i}"));
            let id = format!("op{i}");
            state
                .seq_transfer
                .start(
                    &state,
                    state.audio().as_ref(),
                    Operation {
                        id: id.clone(),
                        request: r.clone(),
                        generation,
                        status: "angenommen",
                        result: Value::Null,
                        abort: Arc::new(AtomicBool::new(false)),
                    },
                )
                .unwrap();
            state
                .seq_transfer
                .update(&id, "angewendet", json!({"quelle":{"revision":"r1"}}));
            assert!(state.seq_transfer.deck_source(&state, deck).is_some());
            wachen.push(tokio::spawn(wache::wachen(
                Arc::clone(&state),
                id,
                r,
                generation,
            )));
        }
        tokio::time::sleep(wache::TAKT * 3).await;
        assert!(
            wachen.iter().all(|w| !w.is_finished()),
            "die Wachen laufen noch, sonst misst die Probe nichts"
        );
        assert_eq!(state.seq_transfer.wachjobs(), 0, "ohne Anlass kein Wachjob");
        // Vier ProjektIo-Aufträge zugleich: keiner wird abgewiesen.
        let auftraege: Vec<_> = (0..4)
            .map(|_| {
                let s = Arc::clone(&state);
                tokio::spawn(async move {
                    s.ressourcen()
                        .ausfuehren(quellbedarf(None), |_| Ok::<_, String>(()))
                        .await
                })
            })
            .collect();
        for a in auftraege {
            assert!(
                a.await.unwrap().is_ok(),
                "Sichern/Laden darf nicht abgewiesen werden"
            );
        }
        for w in wachen {
            w.abort();
        }
    }

    /// Belegt die Klasse `ProjektIo` ganz mit fremden Aufträgen, die erst weiterlaufen, wenn `tor` aufgeht —
    /// und wartet, bis der Haushalt sie alle zählt. Zurück kommen die Aufträge.
    async fn projekt_io_belegen(
        state: &Arc<AppState>,
        tor: &Arc<(std::sync::Mutex<bool>, std::sync::Condvar)>,
    ) -> Vec<tokio::task::JoinHandle<Result<(), crate::ressourcen::broker::Brokerfehler>>> {
        let offen = state
            .ressourcen()
            .haushalt()
            .grenzen()
            .klassen
            .projekt_io
            .offen;
        let vorher = state.ressourcen().haushaltsdiagnose().offen;
        let mut fremde = Vec::new();
        for _ in 0..offen {
            let s = Arc::clone(state);
            let t = Arc::clone(tor);
            fremde.push(tokio::spawn(async move {
                s.ressourcen()
                    .ausfuehren(quellbedarf(None), move |_| {
                        let (m, c) = &*t;
                        let mut auf = m.lock().unwrap_or_else(|p| p.into_inner());
                        while !*auf {
                            auf = c.wait(auf).unwrap_or_else(|p| p.into_inner());
                        }
                        Ok::<_, String>(())
                    })
                    .await
            }));
        }
        let bis = std::time::Instant::now() + std::time::Duration::from_secs(5);
        while state.ressourcen().haushaltsdiagnose().offen < vorher + offen {
            assert!(
                std::time::Instant::now() < bis,
                "die fremden Aufträge belegen die Klasse nicht"
            );
            tokio::time::sleep(std::time::Duration::from_millis(2)).await;
        }
        fremde
    }

    fn tor_auf(tor: &(std::sync::Mutex<bool>, std::sync::Condvar)) {
        *tor.0.lock().unwrap_or_else(|p| p.into_inner()) = true;
        tor.1.notify_all();
    }

    /// Die Rechenphase einer Übergabe, wie `execute` sie fährt: Schleuse, Quelle lesen (`ProjektIo`), rendern
    /// (`Export`). Die Arbeit selbst ist ein Platzhalter — geprüft wird der Weg durch Schleuse und Broker.
    async fn rechenphase(
        state: Arc<AppState>,
        nummer: usize,
        abort: Arc<AtomicBool>,
        reihe: Arc<Mutex<Vec<usize>>>,
    ) -> Result<usize, String> {
        let schleuse = state.seq_transfer.schleuse(&abort).await?;
        reihe.lock().unwrap_or_else(|p| p.into_inner()).push(nummer);
        let gelesen =
            ausfuehren_mit_platz(&state, quellbedarf(None), &abort, move |_| Ok(nummer)).await?;
        let export = Bedarf {
            klasse: Jobklasse::Export,
            cpu_einheiten: 1,
            io_einheiten: 1,
            bytes_spitze: 4 * MIB,
            bytes_ergebnis_max: 0,
            ergebnis: None,
            absicht: None,
        };
        let gerendert = ausfuehren_mit_platz(&state, export, &abort, move |_| Ok(gelesen)).await?;
        drop(schleuse);
        Ok(gerendert)
    }

    /// Jede wartet in der Schleuse — in der Reihenfolge der Annahme — und dann auf einen Platz ihrer Klasse, statt
    /// mit `KlassenwarteschlangeVoll` zu scheitern; alle acht kommen durch, sobald die fremde Last abläuft.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn b_acht_parallele_uebergaben_warten_statt_an_der_klassengrenze_zu_scheitern() {
        let (state, _ring) = super::super::ws::tests::zustand_mit_ring(32);
        let tor = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
        let fremde = projekt_io_belegen(&state, &tor).await;
        let alt = state
            .ressourcen()
            .ausfuehren(quellbedarf(None), |_| Ok::<_, String>(()))
            .await;
        assert!(
            matches!(
                alt,
                Err(crate::ressourcen::broker::Brokerfehler::Abgewiesen(
                    crate::ressourcen::Ablehnung::KlassenwarteschlangeVoll
                ))
            ),
            "Kontrolle: ohne Warten scheitert eine Übergabe an der vollen Klasse ({alt:?})"
        );
        let reihe = Arc::new(Mutex::new(Vec::new()));
        let mut uebergaben = Vec::new();
        for nummer in 0..8 {
            uebergaben.push(tokio::spawn(rechenphase(
                Arc::clone(&state),
                nummer,
                Arc::new(AtomicBool::new(false)),
                Arc::clone(&reihe),
            )));
            // Jede Übergabe steht in der Reihe, bevor die nächste angenommen wird.
            tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        }
        tokio::time::sleep(std::time::Duration::from_millis(200)).await;
        assert!(
            uebergaben.iter().all(|u| !u.is_finished()),
            "solange die Klasse voll ist, wartet jede Übergabe — keine scheitert"
        );
        tor_auf(&tor);
        for (nummer, u) in uebergaben.into_iter().enumerate() {
            assert_eq!(u.await.unwrap(), Ok(nummer), "Übergabe {nummer}");
        }
        assert_eq!(
            *reihe.lock().unwrap(),
            (0..8).collect::<Vec<_>>(),
            "durch die Schleuse in der Reihenfolge der Annahme"
        );
        for f in fremde {
            assert!(f.await.unwrap().is_ok(), "die fremde Last läuft zu Ende");
        }
    }

    /// Ein Abbruch erreicht eine Übergabe auch, während sie in der Schleuse oder vor einer vollen Klasse wartet —
    /// sie endet mit einem Satz, und die Übergabe hinter ihr kommt trotzdem dran.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn b_abbruch_erreicht_eine_wartende_uebergabe() {
        let (state, _ring) = super::super::ws::tests::zustand_mit_ring(32);
        let tor = Arc::new((std::sync::Mutex::new(false), std::sync::Condvar::new()));
        let fremde = projekt_io_belegen(&state, &tor).await;
        let reihe = Arc::new(Mutex::new(Vec::new()));
        let vorn_abbruch = Arc::new(AtomicBool::new(false));
        let mitte_abbruch = Arc::new(AtomicBool::new(false));
        let vorn = tokio::spawn(rechenphase(
            Arc::clone(&state),
            0,
            Arc::clone(&vorn_abbruch),
            Arc::clone(&reihe),
        ));
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        let mitte = tokio::spawn(rechenphase(
            Arc::clone(&state),
            1,
            Arc::clone(&mitte_abbruch),
            Arc::clone(&reihe),
        ));
        tokio::time::sleep(std::time::Duration::from_millis(5)).await;
        let hinten = tokio::spawn(rechenphase(
            Arc::clone(&state),
            2,
            Arc::new(AtomicBool::new(false)),
            Arc::clone(&reihe),
        ));
        tokio::time::sleep(std::time::Duration::from_millis(60)).await;
        // Die mittlere wartet in der Schleuse, die vordere vor der vollen Klasse.
        mitte_abbruch.store(true, Ordering::Release);
        vorn_abbruch.store(true, Ordering::Release);
        let grund = mitte.await.unwrap().unwrap_err();
        assert!(grund.contains("abgebrochen"), "{grund}");
        let grund = vorn.await.unwrap().unwrap_err();
        assert!(grund.contains("abgebrochen"), "{grund}");
        tor_auf(&tor);
        assert_eq!(
            hinten.await.unwrap(),
            Ok(2),
            "die Übergabe dahinter kommt dran"
        );
        assert_eq!(
            *reihe.lock().unwrap(),
            vec![0, 2],
            "die mittlere kam nie in die Schleuse"
        );
        for f in fremde {
            assert!(f.await.unwrap().is_ok());
        }
    }
}
