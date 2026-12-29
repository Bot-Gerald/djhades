//! Die Route des Ohrs: `GET /ohr`.
//!
//! Steuer-Pfad. Sie liest, was der Faden `hades-ohr` zuletzt abgelegt hat (`audio/ohr.rs`), und
//! setzt daneben, was die Engine ohnehin weiss: welcher Kanal mit welchem Pegel in die Summe geht. Sie
//! rechnet kein Audio, fasst den Callback nicht an und schickt ihm nichts.
//!
//! ## Zwei Auskünfte in einer Antwort
//!
//! Was die Summe gerade tut, und wer in ihr klingt — je Kanal der Pegel hinter dem Fader mal dem Gain
//! seiner Crossfader-Seite.

use std::sync::Arc;
use std::time::Instant;

use axum::Router;
use axum::extract::{Query, State};
use axum::handler::Handler;
use axum::http::{Method, StatusCode, Uri, header};
use axum::response::{IntoResponse, Response};
use serde_json::{Value, json};

use super::protocol::{XfadeSeite, xfade_form};
use super::state::AppState;
use crate::audio::dsp;
use crate::audio::ohr::{BAND_FLOOR, BandPowers, EarReading, HISTORY_SECONDS};
use crate::deck::DeckId;

/// Wie viele Sekunden Verlauf eine Antwort trägt, wenn die Anfrage nichts sagt.
const HISTORY_DEFAULT_SECONDS: usize = 10;

/// Ab welchem Pegel in der Summe ein Kanal als klingend gilt, in dBFS.
///
/// Dieselbe Grössenordnung wie der Boden einer Pegelanzeige: Was darunter liegt, hört am Pult niemand
/// mehr aus der Summe heraus.
const SOUNDS_FROM_DB: f64 = -60.0;

/// Als Dienst eingehängt (`route_service`), nicht als `get(ear)` — das ist der zweite Teil der
/// Zusage aus [`unknown_path`], kein Stil. Einer Route aus `get(…)` setzt axum nach dem Handler
/// selbst `Content-Length` (axum 0.8.9, `routing/route.rs`, `RouteFuture::poll`: nur bei `top_level`),
/// einem Dienst nicht (`routing/path_router.rs`: `call_owned`, also `not_top_level`). Bei `GET` sieht
/// das am Draht niemand, bei `HEAD` schon: Dort schreibt hyper die Kopfzeile nur, wenn sie gesetzt ist.
pub fn routes(state: Arc<AppState>) -> Router<Arc<AppState>> {
    Router::new()
        .route_service("/ohr", ear.with_state(state.clone()))
        .route_service("/ohr/messung", measurement.with_state(state))
}

/// Die Absage an einen Fremden: dieselbe, die ein Pfad bekommt, den es nicht gibt.
///
/// Einen solchen Pfad beantwortet der Datei-Dienst (`server::router`, der Fallback): 404, leerer Körper
/// und `Cache-Control: no-cache` aus seiner Schicht.
///
/// Nachgebaut, nicht geerbt: Die Antwort entsteht hier und nicht im Datei-Dienst.
fn unknown_path() -> Response {
    (StatusCode::NOT_FOUND, [(header::CACHE_CONTROL, "no-cache")]).into_response()
}

/// Jede andere Methode als `GET` und `HEAD` — mit oder ohne Token.
///
/// Der Datei-Dienst lehnt sie mit 405 und `Allow: GET,HEAD` ab (`dateidienst::ausliefern`) und setzt
/// `Cache-Control: no-cache` dahinter. Liesse man die Methode axum prüfen, antwortete es hier ebenfalls
/// mit 405 und `Allow`, aber ohne `Cache-Control` — die Route wäre an einem `POST` zu erkennen gewesen.
fn other_method() -> Response {
    (
        StatusCode::METHOD_NOT_ALLOWED,
        [
            (header::ALLOW, "GET,HEAD"),
            (header::CACHE_CONTROL, "no-cache"),
        ],
    )
        .into_response()
}

/// Was eine Anfrage verlangt, nachdem ihr Token geprüft ist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct EarQuery {
    /// Wie viele Sekunden Verlauf mitkommen, 0 bis 60.
    history_seconds: usize,
}

/// Das Token der Anfrage: der erste Parameter dieses Namens, sonst leer.
fn query_token(pairs: &[(String, String)]) -> &str {
    pairs
        .iter()
        .find(|(name, _)| name == "token")
        .map_or("", |(_, value)| value.as_str())
}

/// Liest die Parameter neben dem Token. Der Fehler ist der Satz, mit dem die Route 400 antwortet.
///
/// Geklemmt wird nur, was dokumentiert geklemmt wird: mehr als 60 Sekunden sind 60.
fn parse_query(pairs: &[(String, String)]) -> Result<EarQuery, String> {
    let mut history_seconds = None;
    for (name, value) in pairs {
        match name.as_str() {
            "token" => {}
            "verlaufS" => {
                if history_seconds.is_some() {
                    return Err("verlaufS steht mehrfach in der Anfrage.".into());
                }
                // Nur Ziffern: `parse` nähme auch ein Vorzeichen. Eine Zahl jenseits von `usize` ist
                // mehr als 60 und wird geklemmt wie jede andere.
                if value.is_empty() || !value.bytes().all(|b| b.is_ascii_digit()) {
                    return Err("verlaufS muss eine ganze Zahl von 0 bis 60 sein.".into());
                }
                history_seconds = Some(
                    value
                        .parse::<usize>()
                        .map_or(HISTORY_SECONDS, |seconds| seconds.min(HISTORY_SECONDS)),
                );
            }
            other => {
                let shown: String = other.chars().take(40).collect();
                return Err(format!(
                    "Unbekannter Parameter »{shown}«. Diese Route kennt token und verlaufS (0 bis 60)."
                ));
            }
        }
    }
    Ok(EarQuery {
        history_seconds: history_seconds.unwrap_or(HISTORY_DEFAULT_SECONDS),
    })
}

/// Dezibel aus einer Amplitude, ungerundet. `None` für alles, was nicht positiv und endlich ist.
fn amplitude_db(value: f64) -> Option<f64> {
    (value.is_finite() && value > 0.0).then(|| 20.0 * value.log10())
}

/// Dezibel aus einer Leistung (einem mittleren Quadrat), ungerundet.
fn power_db(value: f64) -> Option<f64> {
    (value.is_finite() && value > 0.0).then(|| 10.0 * value.log10())
}

/// Zwei Nachkommastellen: mehr trägt keine dieser Messungen, und ein Agent liest die Zahl.
fn round(value: f64) -> f64 {
    (value * 100.0).round() / 100.0
}

/// Ein Paar `[links, rechts]` in Dezibel. Immer ein Paar — nicht messbar ist `[null, null]`, nie ein
/// einzelnes `null`: Wer `[0]` liest, liest in jedem Zustand dieselbe Form.
fn pair_db(values: Option<[f64; 2]>, db: fn(f64) -> Option<f64>) -> [Option<f64>; 2] {
    values.map_or([None; 2], |v| [db(v[0]).map(round), db(v[1]).map(round)])
}

/// Der Scheitelfaktor: je Seite die Spitze gegen den Effektivwert derselben Seite, davon der grössere.
///
/// Bei gleich lauten Seiten ist das dasselbe. Ein Sinus hat 3,01, gleich auf welcher Seite er liegt.
fn crest_db(peak: Option<[f64; 2]>, square: Option<[f64; 2]>) -> Option<f64> {
    let (peak, square) = peak.zip(square)?;
    (0..2)
        .filter_map(|side| {
            amplitude_db(peak[side])
                .zip(power_db(square[side]))
                .map(|(top, rms)| top - rms)
        })
        .reduce(f64::max)
        .map(round)
}

/// Wo die Summe zwischen den Seiten liegt: `(balance, balanceDb)`.
///
/// `balance` ist `(rechts − links) / (rechts + links)` der Leistungen: −1 ganz links, 0 Mitte, +1 ganz
/// rechts. Sie ist eine Aussage, sobald eine Seite Signal trägt — auch im äussersten Fall, in dem
/// die andere digital null ist.
fn balance(square: Option<[f64; 2]>) -> (Option<f64>, Option<f64>) {
    let Some([left, right]) = square else {
        return (None, None);
    };
    let sum = left + right;
    let position = (sum.is_finite() && sum > 0.0).then(|| round((right - left) / sum));
    let db = power_db(left)
        .zip(power_db(right))
        .map(|(l, r)| round(r - l));
    (position, db)
}

/// Ein Band in Dezibel. Unter dem Messboden der Bänder (`audio::ohr::BAND_FLOOR`) ist es `null`.
fn band_db(power: f64) -> Option<f64> {
    (power.is_finite() && power >= BAND_FLOOR).then(|| round(10.0 * power.log10()))
}

fn bands_json(bands: Option<BandPowers>) -> [Option<f64>; 3] {
    bands.map_or([None; 3], |b| {
        [band_db(b.low), band_db(b.mid), band_db(b.high)]
    })
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct ChannelContribution {
    /// Der Kanalpegel hinter dem Fader, vor dem Crossfader.
    pub post_fader_db: Option<f64>,
    /// `None` heisst: ganz zu.
    pub xfade_db: Option<f64>,
    /// Der Pegel, mit dem der Kanal am Summenpunkt ankommt.
    pub in_sum_db: Option<f64>,
    /// Ob er dort zu hören ist (ab [`SOUNDS_FROM_DB`]).
    pub sounds: bool,
}

/// Rechnet je Kanal den Beitrag zur Summe: Pegel hinter dem Fader mal Gain seiner Crossfader-Seite.
///
/// `post_fader_rms` ist der lineare Effektivwert je Kanal (`DeckTelemetrie::rms`), `sides` die Zuweisung,
/// `gains` das Paar `(a, b)` aus `dsp::gains_form` — dieselbe Funktion, aus der der Mixer seine Gains
/// bekommt. Ein Kanal auf „Durch" läuft mit 1,0.
pub fn channel_contributions(
    post_fader_rms: &[f32],
    sides: &[XfadeSeite],
    gains: (f32, f32),
) -> Vec<ChannelContribution> {
    post_fader_rms
        .iter()
        .zip(sides)
        .map(|(rms, side)| {
            let gain = match side {
                XfadeSeite::A => gains.0,
                XfadeSeite::B => gains.1,
                XfadeSeite::Durch => 1.0,
            };
            let in_sum_db = amplitude_db(f64::from(*rms) * f64::from(gain)).map(round);
            ChannelContribution {
                post_fader_db: amplitude_db(f64::from(*rms)).map(round),
                xfade_db: amplitude_db(f64::from(gain)).map(round),
                in_sum_db,
                sounds: in_sum_db.is_some_and(|db| db >= SOUNDS_FROM_DB),
            }
        })
        .collect()
}

/// Was die Route neben dem Gehörten über die Engine weiss.
#[derive(Debug, Clone)]
pub struct EarContext {
    pub sample_rate: u32,
    pub stream_generation: u64,
    pub dropped_frames: u64,
    pub muted: bool,
    pub mono_preview: bool,
    /// Der Hörpegel des Studios in Dezibel, und ob „Satt“ an ist.
    pub studio_level_db: f32,
    pub studio_bass: bool,
    pub device_channels: u16,
    pub channels: Vec<ChannelContribution>,
    /// Transportbelege und gemessene Quellenwege, keine aus der Summe erfundenen Solo-Stems.
    pub sources: Vec<Value>,
}

/// Baut die Antwort. Eine reine Funktion: dieselben Eingaben, dasselbe JSON.
pub fn ear_report(reading: &EarReading, context: &EarContext, history_seconds: usize) -> Value {
    let hears = reading.hears;
    // Ein taubes Ohr behauptet nichts: Der letzte Schnappschuss ist dann alt, und alt ist nicht gemessen.
    let snapshot = hears.then_some(&reading.snapshot);

    let peak = snapshot.and_then(|s| s.peak);
    let square = snapshot.and_then(|s| s.mean_square);
    let (balance, balance_db) = balance(square);
    let [low, mid, high] = bands_json(snapshot.and_then(|s| s.bands));

    let silent = snapshot.and_then(|s| s.silent);
    let silent_seconds = snapshot
        .filter(|_| silent == Some(true))
        .map(|s| round(s.silent_parts as f64 / 10.0));
    let integrated = &reading.snapshot.integrated;

    // Verlauf und Kanäle hängen am selben Callback wie die Messfelder: Steht er, sind sie `null`. Ein
    // leeres Feld wäre eine Aussage („keine Sekunde, kein Kanal"), und die hätte das taube Ohr nicht.
    let history = snapshot.map(|s| {
        s.history
            .iter()
            .take(history_seconds.min(HISTORY_SECONDS))
            .enumerate()
            .map(|(i, entry)| {
                let [low, mid, high] = bands_json(Some(entry.bands));
                json!({
                    "vorS": i + 1,
                    "still": entry.silent,
                    "momentanLufsMax": entry.momentary_lufs_max.map(round),
                    "tiefDb": low,
                    "mitteDb": mid,
                    "hochDb": high,
                    "luecke": entry.gap,
                })
            })
            .collect::<Vec<Value>>()
    });

    let channels = hears.then(|| {
        context
            .channels
            .iter()
            .zip(DeckId::alle())
            .map(|(c, deck)| {
                json!({
                    "kanal": deck.kurz(),
                    "nachFaderDb": c.post_fader_db,
                    "xfadeDb": c.xfade_db,
                    "inSummeDb": c.in_sum_db,
                    "klingt": c.sounds,
                })
            })
            .collect::<Vec<Value>>()
    });

    json!({
        "aussage": "Messung; kein Hörurteil",
        "abgriff": "master-nach-kette",
        "abtastrate": context.sample_rate,
        "streamGeneration": context.stream_generation,
        "hoert": hears,
        "alterMs": reading.age.map(|age| age.as_millis().min(u128::from(u32::MAX)) as u64),
        "gehoertS": round(reading.snapshot.frames_heard as f64 / f64::from(context.sample_rate.max(1))),
        "verworfenFrames": context.dropped_frames,
        "stumm": context.muted,
        "monoVorschau": context.mono_preview,
        // Wie leise das Studio gehört wird: gemessen ist dahinter, eine gerechnete Datei trägt es nicht.
        "hoerpegelDb": round(f64::from(context.studio_level_db)),
        "satt": context.studio_bass,
        "geraetKanaele": context.device_channels,
        "still": silent,
        "stillSeitS": silent_seconds,
        "lautheit": {
            "momentanLufs": snapshot.and_then(|s| s.momentary_lufs).map(round),
            "kurzzeitLufs": snapshot.and_then(|s| s.short_term_lufs).map(round),
        },
        "messung": {
            "abgriff":"master-nach-kette", "quelle":"summe",
            "angewendet":integrated.applied_request,
            "laeuft":integrated.running, "grund":integrated.reason,
            "vonFrame":integrated.start_frame, "bisFrame":integrated.end_frame,
            "abtastrate":context.sample_rate,
            "gemessenFrames":integrated.measured_frames,
            "verworfenFrames":integrated.dropped_frames,
            "integriertLufs":integrated.lufs.map(round),
            "bloecke":integrated.blocks, "bloeckeGezaehlt":integrated.counted_blocks,
            "maximumS":crate::audio::ohr::MAX_MEASUREMENT_SECONDS,
            "historisch":!integrated.running || !hears,
        },
        "pegel": {
            "spitzeDbfs": pair_db(peak, amplitude_db),
            "rmsDbfs": pair_db(square, power_db),
            "crestDb": crest_db(peak, square),
            "balance": balance,
            "balanceDb": balance_db,
        },
        "baender": {
            "grenzenHz": [dsp::TRENNUNG_1_HZ, dsp::TRENNUNG_2_HZ],
            "tiefDb": low,
            "mitteDb": mid,
            "hochDb": high,
        },
        "kanaele": channels,
        "quellen":hears.then_some(&context.sources),
        "verlauf": history,
    })
}

/// `GET /ohr?token=…&verlaufS=0..60` — was die Summe gerade tut und wer in ihr klingt.
///
/// Erst das Token, dann alles andere. Ein falsches oder fehlendes Token ist 404, gleich was sonst in der
/// Anfrage steht — und zwar die 404 eines Pfads, den es nicht gibt ([`unknown_path`]): An Statuszeile,
/// Kopfzeilen und Körper liest ein Fremder nicht ab, dass es die Route gibt.
async fn ear(State(state): State<Arc<AppState>>, method: Method, uri: Uri) -> Response {
    if method != Method::GET && method != Method::HEAD {
        return other_method();
    }
    let pairs = Query::<Vec<(String, String)>>::try_from_uri(&uri)
        .map(|Query(pairs)| pairs)
        .unwrap_or_default();
    if !state.token_stimmt(query_token(&pairs)) {
        return unknown_path();
    }
    let query = match parse_query(&pairs) {
        Ok(query) => query,
        Err(reason) => {
            return (
                StatusCode::BAD_REQUEST,
                [(header::CACHE_CONTROL, "no-store")],
                reason,
            )
                .into_response();
        }
    };

    // Der Spiegel der Mischung vor dem Lesegriff auf das Audio: Unter dem Griff wird dann nur noch der
    // Mutex des Ohrs genommen, und den hält sonst nur der Faden des Ohrs — für die Dauer einer Kopie und
    // ohne je ein zweites Schloss zu nehmen.
    let mix = state.mischung();
    let status = state.status();
    // Alles unter dem Lesegriff sind Kopien von ein paar Zahlen — kein Warten, kein I/O.
    let report = {
        let audio = state.audio();
        let Some(handle) = audio.as_ref() else {
            return unavailable("Das Ohr hört nichts: Es läuft keine Audio-Ausgabe.");
        };
        let Some(ear_state) = handle.ear() else {
            return unavailable(
                "Das Ohr ist aus: Die Engine läuft mit HADES_OHR=0, oder sein Faden liess sich nicht starten.",
            );
        };
        let reading = ear_state.read_at(Instant::now());
        let telemetry = handle.telemetrie();
        let active = usize::from(mix.aktive_kanaele).min(crate::deck::MAX_KANAELE);
        let rms: Vec<f32> = telemetry
            .decks
            .iter()
            .take(active)
            .map(|d| d.rms())
            .collect();
        // Dieselben zwei Funktionen, aus denen `SetCrossfader` und der Neuaufbau ihre Gains rechnen.
        let form = xfade_form(mix.kurve, mix.kurve_wert, mix.cut_in, mix.hamster);
        let gains = dsp::gains_form(mix.crossfader, form);
        let context = EarContext {
            sample_rate: ear_state.sample_rate(),
            stream_generation: handle.stream_generation(),
            dropped_frames: ear_state.dropped_frames(),
            muted: state.stumm,
            studio_level_db: mix.seq_gain_db,
            studio_bass: mix.satt,
            mono_preview: telemetry
                .mono_vorschau
                .load(std::sync::atomic::Ordering::Relaxed),
            device_channels: handle.geraete_kanaele(),
            channels: channel_contributions(&rms, &mix.xfade_seite[..active], gains),
            sources: source_context(status.as_ref(), telemetry.ear_sources.read()),
        };
        ear_report(&reading, &context, query.history_seconds)
    };
    ([(header::CACHE_CONTROL, "no-store")], axum::Json(report)).into_response()
}

fn source_context(
    report: Option<&super::state::Bericht>,
    readings: Option<
        [crate::audio::ohr::quellen::SourceReading; crate::audio::ohr::quellen::SOURCE_COUNT],
    >,
) -> Vec<Value> {
    use crate::audio::ohr::quellen::{CUT, GLOBAL};
    let source = |index: usize, name: String, active: Option<bool>, tap: &str| {
        let reading = readings
            .as_ref()
            .and_then(|r| r.get(index))
            .filter(|r| r.frames > 0);
        json!({
            "quelle": name, "aktiv": active, "abgriff": tap,
            "beleg": if reading.is_some() { "Messung" } else { "nicht gemessen" },
            "soloLufs": Value::Null,
            "hinweis": "Quellenweg vor Master; Kanalwege können während Quellenblenden Mischsignal enthalten. Gemeinsame Mastereffekte sind nur in der Summe enthalten.",
            "spitze": reading.map(|r| r.peak), "rms": reading.map(|r| r.rms),
            "spitzeDbfs": reading.and_then(|r| amplitude_db(f64::from(r.peak))).map(round),
            "rmsDbfs": reading.and_then(|r| amplitude_db(f64::from(r.rms))).map(round),
            "klingt": reading.map(|r| r.rms >= 0.001),
            "blockFrames": reading.map(|r| r.frames),
            "lautheit": {
                "momentanLufs": reading.and_then(|r| r.momentary_lufs).map(round),
                "fensterVoll": reading.map(|r| r.loudness_ready), "fensterMs": 400,
            },
        })
    };
    let mut sources = vec![source(
        GLOBAL,
        "sequenzer-global".into(),
        report.map(|r| r.sequenzer.laeuft),
        "direkt-und-zielkanal-vor-master",
    )];
    for deck in DeckId::alle() {
        let active = report.map(|r| {
            r.decks
                .iter()
                .take(r.aktive_kanaele)
                .find(|d| d.deck == deck)
                .and_then(|d| d.sequenzer.as_ref())
                .is_some_and(|s| s.laeuft)
        });
        sources.push(source(
            1 + deck.index(),
            format!("sequenzer-deck-{}", deck.kurz()),
            active,
            "kanal-nach-crossfader-vor-master",
        ));
    }
    sources.push(source(
        CUT,
        "schnitt".into(),
        report.and_then(|r| r.schnitt.as_ref().map(|s| s.laeuft)),
        "schnitt-spieler-vor-master",
    ));
    sources
}

/// POST mit token und aktion=start|stop|reset. Die 202 quittiert nur den
/// Auftrag. GET /ohr.messung.angewendet quittiert seine Anwendung im Ohr-Faden.
async fn measurement(State(state): State<Arc<AppState>>, method: Method, uri: Uri) -> Response {
    let pairs = Query::<Vec<(String, String)>>::try_from_uri(&uri)
        .map(|Query(p)| p)
        .unwrap_or_default();
    if !state.token_stimmt(query_token(&pairs)) {
        return unknown_path();
    }
    if method != Method::POST {
        return (
            StatusCode::METHOD_NOT_ALLOWED,
            [(header::ALLOW, "POST"), (header::CACHE_CONTROL, "no-store")],
        )
            .into_response();
    }
    let mut action = None;
    for (key, value) in &pairs {
        match key.as_str() {
            "token" => {}
            "aktion" if action.is_none() => {
                action = match value.as_str() {
                    "start" => Some(crate::audio::ohr::MeasurementAction::Start),
                    "stop" => Some(crate::audio::ohr::MeasurementAction::Stop),
                    "reset" => Some(crate::audio::ohr::MeasurementAction::Reset),
                    _ => {
                        return (
                            StatusCode::BAD_REQUEST,
                            "aktion muss start, stop oder reset sein",
                        )
                            .into_response();
                    }
                }
            }
            _ => {
                return (
                    StatusCode::BAD_REQUEST,
                    "Nur token und eine aktion sind erlaubt",
                )
                    .into_response();
            }
        }
    }
    let Some(action) = action else {
        return (StatusCode::BAD_REQUEST, "aktion fehlt").into_response();
    };
    let audio = state.audio();
    let Some(ear) = audio.as_ref().and_then(|h| h.ear()) else {
        return unavailable("Das Ohr ist nicht verfügbar.");
    };
    let request = ear.request_measurement(action);
    (
        StatusCode::ACCEPTED,
        [(header::CACHE_CONTROL, "no-store")],
        axum::Json(json!({"auftrag":request,
        "maximumS":crate::audio::ohr::MAX_MEASUREMENT_SECONDS,"abgriff":"master-nach-kette"})),
    )
        .into_response()
}

fn unavailable(reason: &'static str) -> Response {
    (
        StatusCode::SERVICE_UNAVAILABLE,
        [(header::CACHE_CONTROL, "no-store")],
        reason,
    )
        .into_response()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::AudioHandle;
    use crate::audio::ohr::{EarAnalyzer, EarState};
    use std::f64::consts::TAU;
    use std::sync::atomic::AtomicU64;
    use std::time::Duration;

    fn tone(amplitude: f64, hz: f64, seconds: f64, rate: u32) -> Vec<f32> {
        let n = (seconds * f64::from(rate)).round() as usize;
        (0..n)
            .flat_map(|i| {
                let x = (amplitude * (TAU * hz * i as f64 / f64::from(rate)).sin()) as f32;
                [x, x]
            })
            .collect()
    }

    fn context(channels: Vec<ChannelContribution>) -> EarContext {
        EarContext {
            sample_rate: 48_000,
            stream_generation: 7,
            dropped_frames: 0,
            muted: true,
            mono_preview: false,
            studio_level_db: -6.0,
            studio_bass: false,
            device_channels: 2,
            channels,
            sources: Vec::new(),
        }
    }

    #[test]
    fn quellen_melden_messung_null_und_keine_transport_lautheit() {
        use crate::audio::ohr::quellen::{CUT, GLOBAL, SOURCE_COUNT, SourceReading};
        let mut readings = [SourceReading {
            frames: 480,
            ..SourceReading::default()
        }; SOURCE_COUNT];
        for source in [GLOBAL, 1, CUT] {
            readings[source].peak = 0.25;
            readings[source].rms = 0.17678;
            readings[source].momentary_lufs = Some(-12.04);
            readings[source].loudness_ready = true;
        }
        let sources = source_context(None, Some(readings));
        assert_eq!(sources.len(), SOURCE_COUNT);
        for source in [GLOBAL, 1, CUT] {
            assert_eq!(sources[source]["beleg"], "Messung");
            assert_eq!(sources[source]["klingt"], true);
            assert_eq!(sources[source]["lautheit"]["momentanLufs"], -12.04);
            assert!(sources[source]["soloLufs"].is_null());
        }
        assert_eq!(sources[2]["rms"], 0.0);
        assert_eq!(sources[2]["klingt"], false);
        assert!(sources[2]["rmsDbfs"].is_null());
        let missing = source_context(None, None);
        assert_eq!(missing[0]["beleg"], "nicht gemessen");
        assert!(missing[0]["klingt"].is_null());
        let mut context = context(Vec::new());
        context.sources = sources;
        let deaf = ear_report(&reading(&tone(0.25, 1000.0, 1.0, 48_000), 900), &context, 0);
        assert!(
            deaf["quellen"].is_null(),
            "kein alter Quellenpegel bei taubem Ohr"
        );
        assert_eq!(deaf["aussage"], "Messung; kein Hörurteil");
    }

    fn reading(pcm: &[f32], age_ms: u64) -> EarReading {
        let state = EarState::new(48_000, Arc::new(AtomicU64::new(0)));
        let mut ear = EarAnalyzer::new(48_000);
        ear.feed(pcm);
        let now = Instant::now();
        state.publish(&ear, now);
        state.read_at(now + Duration::from_millis(age_ms))
    }

    async fn body(response: Response) -> Value {
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
            .await
            .expect("Antwort lesbar");
        serde_json::from_slice(&bytes).expect("JSON")
    }

    async fn text(response: Response) -> String {
        let bytes = axum::body::to_bytes(response.into_body(), 1 << 20)
            .await
            .expect("Antwort lesbar");
        String::from_utf8(bytes.to_vec()).expect("Text")
    }

    /// Ein Kanal, der mit −15,05 dBFS in der Summe klingt.
    fn klingender_kanal() -> Vec<ChannelContribution> {
        channel_contributions(&[0.1768], &[XfadeSeite::Durch], (1.0, 1.0))
    }

    /// Wer klingt in der Summe. Beide Kanäle haben Pegel; steht der Crossfader ganz auf A, klingt B
    /// nicht — obwohl sein Kanalpegel ausschlägt. Kontrolle: Mit vertauschten Seiten kippt die Meldung,
    /// bei denselben Pegeln und demselben Fader.
    #[test]
    fn der_crossfader_entscheidet_wer_in_der_summe_klingt() {
        let form = dsp::Form::fest(dsp::Kurve::Mix);
        let ganz_a = dsp::gains_form(-1.0, form);
        assert_eq!(ganz_a.1, 0.0, "ganz A heisst: B ist zu");
        let rms = [0.25f32, 0.35];

        let k = channel_contributions(&rms, &[XfadeSeite::A, XfadeSeite::B], ganz_a);
        assert!(k[0].sounds);
        assert!(!k[1].sounds, "B hat Pegel, klingt aber nicht in der Summe");
        assert_eq!(k[1].post_fader_db, Some(-9.12));
        assert_eq!(k[1].xfade_db, None);
        assert_eq!(k[1].in_sum_db, None);
        assert_eq!(
            k[0].in_sum_db,
            k[0].post_fader_db
                .map(|db| round(db + k[0].xfade_db.unwrap()))
        );

        let getauscht = channel_contributions(&rms, &[XfadeSeite::B, XfadeSeite::A], ganz_a);
        assert!(!getauscht[0].sounds);
        assert!(getauscht[1].sounds);

        // Ein Kanal auf „Durch" läuft am Crossfader vorbei.
        let durch = channel_contributions(&rms, &[XfadeSeite::Durch, XfadeSeite::B], ganz_a);
        assert!(durch[0].sounds);
        assert_eq!(durch[0].xfade_db, Some(0.0));
        assert_eq!(durch[0].in_sum_db, durch[0].post_fader_db);
    }

    /// Die Schwelle: −59 dBFS klingt, −61 dBFS nicht — und null Pegel ist `None`, keine Zahl.
    #[test]
    fn die_schwelle_trennt_klingend_von_nicht_klingend() {
        let amplitude = |db: f64| 10.0f64.powf(db / 20.0) as f32;
        let k = channel_contributions(
            &[amplitude(-59.0), amplitude(-61.0), 0.0],
            &[XfadeSeite::Durch; 3],
            (1.0, 1.0),
        );
        assert!(k[0].sounds);
        assert!(!k[1].sounds);
        assert_eq!(k[1].in_sum_db, Some(-61.0));
        assert!(!k[2].sounds);
        assert_eq!(k[2].post_fader_db, None);
    }

    /// Die Antwort am bekannten Ton. 1 kHz, Amplitude 0,25, beide Seiten: −12,03 LUFS (auf ein Zehntel
    /// geprüft), Spitze −12,04, Effektivwert −15,05, Scheitelfaktor 3,01, Balance 0, die Mitte −15,05.
    #[test]
    fn die_antwort_traegt_die_zahlen_des_tons() {
        let pcm = tone(0.25, 1000.0, 4.0, 48_000);
        let frisch = ear_report(&reading(&pcm, 40), &context(klingender_kanal()), 10);
        assert_eq!(frisch["abgriff"], "master-nach-kette");
        assert_eq!(frisch["hoert"], true);
        assert_eq!(frisch["alterMs"], 40);
        assert_eq!(frisch["gehoertS"], 4.0);
        assert_eq!(frisch["stumm"], true);
        assert_eq!(frisch["still"], false);
        assert!(frisch["stillSeitS"].is_null());
        let nah = |wert: &Value, soll: f64, was: &str| {
            let ist = wert
                .as_f64()
                .unwrap_or_else(|| panic!("{was}: keine Zahl ({wert})"));
            assert!((ist - soll).abs() <= 0.1, "{was}: {ist} statt {soll}");
        };
        nah(&frisch["lautheit"]["momentanLufs"], -12.04, "momentan");
        nah(&frisch["lautheit"]["kurzzeitLufs"], -12.04, "kurzzeit");
        nah(&frisch["pegel"]["spitzeDbfs"][0], -12.04, "Spitze links");
        nah(
            &frisch["pegel"]["rmsDbfs"][1],
            -15.05,
            "Effektivwert rechts",
        );
        nah(&frisch["pegel"]["crestDb"], 3.01, "Scheitelfaktor");
        nah(&frisch["pegel"]["balanceDb"], 0.0, "Balance in dB");
        nah(&frisch["pegel"]["balance"], 0.0, "Balance");
        nah(&frisch["baender"]["mitteDb"], -15.05, "Mitte");
        assert_eq!(frisch["baender"]["grenzenHz"], json!([250.0, 2500.0]));
        assert!(
            frisch["baender"]["mitteDb"].as_f64().unwrap()
                - frisch["baender"]["tiefDb"].as_f64().unwrap()
                > 40.0
        );
        assert!(
            frisch["baender"]["mitteDb"].as_f64().unwrap()
                - frisch["baender"]["hochDb"].as_f64().unwrap()
                > 40.0
        );
        assert_eq!(frisch["verlauf"].as_array().unwrap().len(), 4);
        assert_eq!(frisch["verlauf"][0]["vorS"], 1);
        assert_eq!(frisch["verlauf"][0]["still"], false);
        nah(&frisch["verlauf"][0]["momentanLufsMax"], -12.04, "Verlauf");
        nah(&frisch["verlauf"][0]["mitteDb"], -15.05, "Verlauf, Mitte");
        assert_eq!(frisch["verlauf"][0]["luecke"], false);
        assert_eq!(frisch["kanaele"][0]["klingt"], true);

        // `verlaufS` begrenzt den Verlauf; 0 lässt ihn weg — als leeres Feld, nicht als `null`.
        assert_eq!(
            ear_report(&reading(&pcm, 40), &context(Vec::new()), 2)["verlauf"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(
            ear_report(&reading(&pcm, 40), &context(Vec::new()), 0)["verlauf"],
            json!([])
        );
    }

    /// Taub heisst taub. Dieselbe Messung, 600 ms alt: `hoert` ist falsch, und alles, was vom
    /// Callback kommt, ist `null` — die Messfelder in ihrer Form, der Verlauf und die Kanäle.
    ///
    /// Kontrolle: Derselbe Schnappschuss mit denselben Kanälen, 40 ms alt, trägt vier Sekunden
    /// Verlauf und einen klingenden Kanal.
    #[test]
    fn ein_taubes_ohr_behauptet_nichts_auch_keinen_verlauf_und_keinen_kanal() {
        let pcm = tone(0.25, 1000.0, 4.0, 48_000);
        let taub = ear_report(&reading(&pcm, 600), &context(klingender_kanal()), 10);
        assert_eq!(taub["hoert"], false);
        assert_eq!(taub["alterMs"], 600);
        for feld in [
            &taub["lautheit"]["momentanLufs"],
            &taub["lautheit"]["kurzzeitLufs"],
            &taub["pegel"]["crestDb"],
            &taub["pegel"]["balance"],
            &taub["pegel"]["balanceDb"],
            &taub["baender"]["tiefDb"],
            &taub["baender"]["mitteDb"],
            &taub["baender"]["hochDb"],
            &taub["still"],
            &taub["stillSeitS"],
            &taub["verlauf"],
            &taub["kanaele"],
        ] {
            assert!(feld.is_null(), "ein taubes Ohr misst nichts, fand {feld}");
        }
        assert_eq!(taub["pegel"]["spitzeDbfs"], json!([null, null]));
        assert_eq!(taub["pegel"]["rmsDbfs"], json!([null, null]));
        // Was nicht vom Callback kommt, bleibt.
        assert_eq!(taub["gehoertS"], 4.0);
        assert_eq!(taub["stumm"], true);
        assert_eq!(taub["abtastrate"], 48_000);

        let frisch = ear_report(&reading(&pcm, 40), &context(klingender_kanal()), 10);
        assert_eq!(frisch["hoert"], true);
        assert_eq!(frisch["verlauf"].as_array().unwrap().len(), 4);
        assert_eq!(frisch["kanaele"].as_array().unwrap().len(), 1);
        assert_eq!(frisch["kanaele"][0]["klingt"], true);
        assert_eq!(frisch["kanaele"][0]["inSummeDb"], -15.05);

        // Und ein Ohr, das noch nie etwas gehört hat, ist ebenso taub.
        let nie = EarState::new(48_000, Arc::new(AtomicU64::new(0))).read_at(Instant::now());
        let leer = ear_report(&nie, &context(klingender_kanal()), 10);
        assert_eq!(leer["hoert"], false);
        assert!(
            leer["alterMs"].is_null() && leer["verlauf"].is_null() && leer["kanaele"].is_null()
        );
    }

    /// Stille ist `still` und trägt keine Zahl — in derselben Form wie jede andere Antwort.
    ///
    /// Eine Form je Feld: Auch vor dem vollen Fenster (300 ms gehört) sind die Paare Paare.
    /// Kontrolle: Im Ton stehen in denselben Paaren Zahlen.
    #[test]
    fn stille_hat_keine_zahl_und_jedes_feld_hat_eine_form() {
        let still = ear_report(
            &reading(&vec![0.0f32; 48_000 * 2 * 2], 40),
            &context(Vec::new()),
            10,
        );
        assert_eq!(still["hoert"], true);
        assert_eq!(still["still"], true);
        assert_eq!(still["stillSeitS"], 2.0);
        assert!(still["lautheit"]["momentanLufs"].is_null());
        assert_eq!(still["pegel"]["spitzeDbfs"], json!([null, null]));
        assert_eq!(still["pegel"]["rmsDbfs"], json!([null, null]));
        assert!(still["pegel"]["crestDb"].is_null());
        assert!(still["pegel"]["balance"].is_null());
        assert!(still["baender"]["mitteDb"].is_null());
        assert_eq!(still["verlauf"][0]["still"], true);
        assert!(still["verlauf"][0]["momentanLufsMax"].is_null());
        assert!(still["verlauf"][0]["mitteDb"].is_null());

        let kurz = ear_report(
            &reading(&vec![0.0f32; 14_400 * 2], 40),
            &context(Vec::new()),
            10,
        );
        assert_eq!(kurz["hoert"], true);
        assert!(
            kurz["still"].is_null(),
            "vor dem vollen Fenster ist die Frage offen"
        );
        assert_eq!(kurz["pegel"]["spitzeDbfs"], json!([null, null]));
        assert_eq!(kurz["pegel"]["rmsDbfs"], json!([null, null]));
        assert_eq!(kurz["verlauf"], json!([]));

        let ton = ear_report(
            &reading(&tone(0.25, 1000.0, 1.0, 48_000), 40),
            &context(Vec::new()),
            0,
        );
        assert_eq!(ton["pegel"]["rmsDbfs"], json!([-15.05, -15.05]));
        assert_eq!(ton["pegel"]["spitzeDbfs"], json!([-12.04, -12.04]));
    }

    /// Nach dem Ton kommt Stille, keine Zahl — an der Antwort selbst: Vier Sekunden Ton, zwei Sekunden
    /// digitale Null. Die Lautheit ist `null`, `stillSeitS` nennt 1,9 (das erste Zehntel nach dem Ton
    /// trägt noch die Fahne des Messfilters), und die jüngste Sekunde des Verlaufs ist still ohne Zahl.
    ///
    /// Kontrolle: Die Sekunde davor trägt das Ausklingen als Zahl über dem Gate und ist nicht still.
    #[test]
    fn nach_dem_ton_steht_stille_in_der_antwort_und_keine_zahl() {
        let mut pcm = tone(0.25, 1000.0, 4.0, 48_000);
        pcm.extend(std::iter::repeat_n(0.0f32, 48_000 * 2 * 2));
        let antwort = ear_report(&reading(&pcm, 40), &context(Vec::new()), 10);
        assert_eq!(antwort["still"], true);
        assert_eq!(antwort["stillSeitS"], 1.9);
        assert!(antwort["lautheit"]["momentanLufs"].is_null());
        assert!(antwort["lautheit"]["kurzzeitLufs"].is_number());
        for band in ["tiefDb", "mitteDb", "hochDb"] {
            assert!(antwort["baender"][band].is_null(), "{band}");
            assert!(antwort["verlauf"][0][band].is_null(), "Verlauf {band}");
        }
        assert_eq!(antwort["verlauf"][0]["still"], true);
        assert!(antwort["verlauf"][0]["momentanLufsMax"].is_null());

        assert_eq!(antwort["verlauf"][1]["still"], false);
        let ausklang = antwort["verlauf"][1]["momentanLufsMax"]
            .as_f64()
            .expect("die Sekunde mit dem Tonende");
        assert!((-70.0..=-12.0).contains(&ausklang), "{ausklang}");
        // Kein Feld der Antwort trägt eine Lautheit unter dem Gate.
        for eintrag in antwort["verlauf"].as_array().unwrap() {
            if let Some(lufs) = eintrag["momentanLufsMax"].as_f64() {
                assert!(lufs >= -70.0, "{lufs}");
            }
        }
    }

    /// Schiefe Summen. Rechts 6 dB leiser: Balance −6,02 dB und −0,6, das Vorzeichen sagt die Seite,
    /// und der Scheitelfaktor bleibt der eines Sinus. Nur links: `balance` ist −1 (eine Aussage),
    /// `balanceDb` bleibt `null` (der Abstand wäre unendlich), die rechte Seite ist im Paar `null`.
    #[test]
    fn balance_und_scheitelfaktor_stimmen_auch_bei_ungleichen_seiten() {
        let schief = |rechts: f32, links: f32| {
            let mut pcm = tone(0.25, 1000.0, 1.0, 48_000);
            for frame in pcm.as_chunks_mut::<2>().0 {
                frame[0] *= links;
                frame[1] *= rechts;
            }
            ear_report(&reading(&pcm, 40), &context(Vec::new()), 0)
        };
        let leiser = schief(0.5, 1.0);
        assert_eq!(leiser["pegel"]["balanceDb"], -6.02);
        assert_eq!(leiser["pegel"]["balance"], -0.6);
        assert_eq!(leiser["pegel"]["crestDb"], 3.01);

        let nur_links = schief(0.0, 1.0);
        assert_eq!(nur_links["pegel"]["rmsDbfs"], json!([-15.05, null]));
        assert_eq!(nur_links["pegel"]["balance"], -1.0);
        assert!(nur_links["pegel"]["balanceDb"].is_null());
        assert_eq!(nur_links["pegel"]["crestDb"], 3.01);
        assert_eq!(nur_links["still"], false);

        let nur_rechts = schief(1.0, 0.0);
        assert_eq!(nur_rechts["pegel"]["balance"], 1.0);
        assert_eq!(nur_rechts["pegel"]["crestDb"], 3.01);

        // 1 kHz bei 48 kHz: 24 Frames oben, 24 unten.
        let rechteck: Vec<f32> = (0..48_000)
            .flat_map(|i| {
                let x = if i % 48 < 24 { 0.25 } else { -0.25 };
                [x, x]
            })
            .collect();
        let antwort = ear_report(&reading(&rechteck, 40), &context(Vec::new()), 0);
        assert_eq!(antwort["pegel"]["crestDb"], 0.0);
    }

    /// Die Parameter, ohne Netz: Vorgabe zehn Sekunden, mehr als sechzig wird geklemmt, alles andere,
    /// was nicht eine ganze Zahl ist, ist ein Fehler mit einem Satz — und ebenso ein falsch geschriebener
    /// oder doppelter Name. Kontrolle: Der richtig geschriebene Name mit einer Zahl geht durch.
    #[test]
    fn die_parameter_werden_streng_gelesen() {
        let paare = |text: &[(&str, &str)]| -> Vec<(String, String)> {
            text.iter()
                .map(|(n, v)| ((*n).to_string(), (*v).to_string()))
                .collect()
        };
        let sekunden = |text: &[(&str, &str)]| parse_query(&paare(text)).map(|q| q.history_seconds);
        assert_eq!(sekunden(&[("token", "x")]), Ok(10));
        assert_eq!(sekunden(&[]), Ok(10));
        assert_eq!(sekunden(&[("verlaufS", "0")]), Ok(0));
        assert_eq!(sekunden(&[("verlaufS", "60"), ("token", "x")]), Ok(60));
        assert_eq!(sekunden(&[("verlaufS", "61")]), Ok(60));
        assert_eq!(
            sekunden(&[("verlaufS", "99999999999999999999999999")]),
            Ok(60)
        );
        for wert in ["abc", "-1", "+5", "1.5", "", " 5", "5s"] {
            let fehler = sekunden(&[("verlaufS", wert)]).expect_err(wert);
            assert!(fehler.contains("verlaufS"), "{wert}: {fehler}");
        }
        let fehler = sekunden(&[("verlaufs", "60")]).expect_err("falsch geschrieben");
        assert!(fehler.contains("verlaufs") && fehler.contains("verlaufS"));
        assert!(sekunden(&[("verlaufS", "3"), ("verlaufS", "4")]).is_err());
        assert!(sekunden(&[("token", "x"), ("irgendwas", "")]).is_err());

        assert_eq!(
            query_token(&paare(&[("verlaufS", "3"), ("token", "abc")])),
            "abc"
        );
        assert_eq!(query_token(&paare(&[("verlaufS", "3")])), "");
    }

    /// Die Route selbst: falsches Token 404, ohne Audio 503, ohne Ohr 503 — und mit Ohr die Antwort
    /// samt Kanälen aus Telemetrie und Mischung. Kontrolle: Das richtige Token an derselben Engine ohne
    /// Ohr bekommt nicht 404; die zwei Absagen sind verschieden.
    #[tokio::test]
    async fn die_route_prueft_erst_das_token_dann_die_parameter() {
        let frage = |state: &Arc<AppState>, query: String| {
            let uri: Uri = format!("/ohr{query}").parse().expect("gültige Adresse");
            ear(State(state.clone()), Method::GET, uri)
        };
        let ohne_audio = AppState::mit_audio("127.0.0.1:7848", None, None, true).unwrap();
        for ohne_token in [
            "",
            "?token=falsch",
            "?token=",
            "?verlaufS=abc",
            "?token=falsch&verlaufS=abc",
            "?verlaufs=60",
            "?token=%ZZ&verlaufS=-1",
        ] {
            assert_eq!(
                frage(&ohne_audio, ohne_token.to_string()).await.status(),
                StatusCode::NOT_FOUND,
                "{ohne_token}"
            );
        }
        let token = ohne_audio.token.clone();
        assert_eq!(
            frage(&ohne_audio, format!("?token={token}")).await.status(),
            StatusCode::SERVICE_UNAVAILABLE
        );
        // Mit Token: erst die Parameter, dann die Frage nach dem Audio.
        for kaputt in [
            "verlaufS=abc",
            "verlaufS=-1",
            "verlaufS=1.5",
            "verlaufS=",
            "verlaufs=60",
        ] {
            let antwort = frage(&ohne_audio, format!("?token={token}&{kaputt}")).await;
            assert_eq!(antwort.status(), StatusCode::BAD_REQUEST, "{kaputt}");
            assert_eq!(
                antwort.headers().get(header::CACHE_CONTROL).unwrap(),
                "no-store"
            );
            let satz = text(antwort).await;
            assert!(satz.contains("verlauf"), "{kaputt}: {satz}");
        }
        // Dieselbe Reihenfolge andersherum geschrieben: Das Token muss nicht vorn stehen.
        assert_eq!(
            frage(&ohne_audio, format!("?verlaufS=abc&token={token}"))
                .await
                .status(),
            StatusCode::BAD_REQUEST
        );

        let (handle, _befehle) = AudioHandle::fuer_test(64);
        let ohne_ohr = AppState::mit_audio("127.0.0.1:7848", Some(handle), None, true).unwrap();
        let token = ohne_ohr.token.clone();
        let antwort = frage(&ohne_ohr, format!("?token={token}&verlaufS=3")).await;
        assert_eq!(antwort.status(), StatusCode::SERVICE_UNAVAILABLE);
        assert_eq!(
            frage(&ohne_ohr, "?token=falsch&verlaufS=3".to_string())
                .await
                .status(),
            StatusCode::NOT_FOUND
        );

        let stand = Arc::new(EarState::new(48_000, Arc::new(AtomicU64::new(96))));
        let mut gehoert = EarAnalyzer::new(48_000);
        gehoert.feed(&tone(0.25, 1000.0, 2.0, 48_000));
        stand.publish(&gehoert, Instant::now());
        let (handle, _befehle) = AudioHandle::fuer_test(64);
        // Kanal A schlägt aus, Kanal B nicht: −12,04 dBFS hinter dem Fader.
        handle.telemetrie().decks[0].setze_pegel(0.3, 0.25, 0.3);
        let mit_ohr = AppState::mit_audio(
            "127.0.0.1:7848",
            Some(handle.with_ear_for_test(Arc::clone(&stand))),
            None,
            true,
        )
        .unwrap();
        let token = mit_ohr.token.clone();
        let antwort = frage(&mit_ohr, format!("?token={token}&verlaufS=3")).await;
        assert_eq!(antwort.status(), StatusCode::OK);
        assert_eq!(
            antwort.headers().get(header::CACHE_CONTROL).unwrap(),
            "no-store"
        );
        let json = body(antwort).await;
        assert_eq!(json["hoert"], true);
        assert_eq!(json["verworfenFrames"], 96);
        assert_eq!(json["stumm"], true);
        assert_eq!(json["abtastrate"], 48_000);
        assert_eq!(json["verlauf"].as_array().unwrap().len(), 2);
        let kanaele = json["kanaele"].as_array().unwrap();
        assert_eq!(
            kanaele.len(),
            usize::from(mit_ohr.mischung().aktive_kanaele)
        );
        assert_eq!(kanaele[0]["kanal"], "a");
        assert_eq!(kanaele[0]["nachFaderDb"], -12.04);
        assert_eq!(kanaele[0]["klingt"], true);
        assert_eq!(kanaele[1]["kanal"], "b");
        assert!(kanaele[1]["nachFaderDb"].is_null());
        assert_eq!(kanaele[1]["klingt"], false);

        // `verlaufS` wirkt über die Adresse: eine Sekunde, null Sekunden, und die Vorgabe.
        for (query, erwartet) in [
            ("&verlaufS=1", 1),
            ("&verlaufS=0", 0),
            ("", 2),
            ("&verlaufS=999", 2),
        ] {
            let json = body(frage(&mit_ohr, format!("?token={token}{query}")).await).await;
            assert_eq!(
                json["verlauf"].as_array().unwrap().len(),
                erwartet,
                "{query}"
            );
        }
    }

    /// Die Adresse, unter der die Engine des Router-Tests sich kennt; ein anderer `Host` bekommt 403.
    const HOST: &str = "127.0.0.1:7848";

    /// Eine Anfrage über eine echte Verbindung, roh: die Kopfzeilen (ohne `date`, das die Uhr schreibt)
    /// und der Körper, Byte für Byte, wie sie auf dem Draht stehen.
    fn roh(adresse: std::net::SocketAddr, methode: &str, ziel: &str) -> (Vec<String>, Vec<u8>) {
        use std::io::{Read, Write};
        let mut verbindung = std::net::TcpStream::connect(adresse).expect("verbinden");
        verbindung
            .set_read_timeout(Some(Duration::from_secs(20)))
            .expect("Zeitgrenze");
        write!(
            verbindung,
            "{methode} {ziel} HTTP/1.1\r\nHost: {HOST}\r\nConnection: close\r\n\r\n"
        )
        .expect("senden");
        let mut bytes = Vec::new();
        verbindung.read_to_end(&mut bytes).expect("lesen");
        let ende = bytes
            .windows(4)
            .position(|fenster| fenster == b"\r\n\r\n")
            .unwrap_or_else(|| panic!("{methode} {ziel}: die Antwort hat keinen Kopf"));
        let kopf = String::from_utf8(bytes[..ende].to_vec()).expect("der Kopf ist Text");
        let zeilen = kopf
            .split("\r\n")
            .filter(|zeile| !zeile.to_ascii_lowercase().starts_with("date:"))
            .map(str::to_string)
            .collect();
        (zeilen, bytes[ende + 4..].to_vec())
    }

    /// Ohne Token ist `/ohr` von einem Pfad, den es nicht gibt, nicht zu unterscheiden — am echten
    /// Router, über eine echte Verbindung: Statuszeile, jede Kopfzeile in ihrer Reihenfolge und der
    /// Körper sind Byte für Byte gleich, für sieben Methoden und vier Schreibweisen der Anfrage.
    ///
    /// Kontrollen: (1) Was gleich ist, ist nicht leer — die Absage ist eine 404 mit der Kopfzeile
    /// des Datei-Dienstes, ein `POST` eine 405 mit `Allow`. (2) Mit Token antwortet dieselbe Route
    /// anders als der unbekannte Pfad: Der Vergleich kann zwei Antworten unterscheiden.
    #[tokio::test]
    async fn ohne_token_antwortet_die_route_wie_ein_pfad_den_es_nicht_gibt() {
        let state = AppState::mit_audio(HOST, None, None, true).unwrap();
        let token = state.token.clone();
        let lauscher = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ein freier Port");
        let adresse = lauscher.local_addr().expect("Adresse");
        let server =
            tokio::spawn(async move { axum::serve(lauscher, crate::server::router(state)).await });
        let frage = |methode: &'static str, ziel: String| async move {
            tokio::task::spawn_blocking(move || roh(adresse, methode, &ziel))
                .await
                .expect("die Anfrage läuft durch")
        };
        const NIRGENDS: &str = "/gibt-es-nicht-4711";

        for methode in ["GET", "HEAD", "POST", "PUT", "DELETE", "OPTIONS", "PATCH"] {
            for anfrage in [
                "",
                "?token=falsch",
                "?verlaufS=abc",
                "?token=falsch&verlaufS=3",
            ] {
                let ohr = frage(methode, format!("/ohr{anfrage}")).await;
                let nirgends = frage(methode, format!("{NIRGENDS}{anfrage}")).await;
                assert_eq!(ohr, nirgends, "{methode} /ohr{anfrage}");
            }
        }

        let (kopf, koerper) = frage("GET", "/ohr".into()).await;
        assert_eq!(kopf[0], "HTTP/1.1 404 Not Found");
        assert!(
            kopf.iter()
                .any(|zeile| zeile.eq_ignore_ascii_case("cache-control: no-cache")),
            "{kopf:?}"
        );
        assert!(
            !kopf
                .iter()
                .any(|zeile| zeile.to_ascii_lowercase().starts_with("content-type")),
            "{kopf:?}"
        );
        assert!(koerper.is_empty(), "{koerper:?}");
        let (kopf, koerper) = frage("POST", format!("/ohr?token={token}")).await;
        assert_eq!(kopf[0], "HTTP/1.1 405 Method Not Allowed");
        assert!(
            kopf.iter()
                .any(|zeile| zeile.eq_ignore_ascii_case("allow: GET,HEAD")),
            "{kopf:?}"
        );
        assert!(koerper.is_empty());

        let mit_token = frage("GET", format!("/ohr?token={token}")).await;
        assert_eq!(mit_token.0[0], "HTTP/1.1 503 Service Unavailable");
        assert_ne!(
            mit_token,
            frage("GET", format!("{NIRGENDS}?token={token}")).await
        );

        assert_ne!(
            frage("GET", "/aufnahmen?token=falsch".into()).await,
            frage("GET", format!("{NIRGENDS}?token=falsch")).await,
            "der Vergleich muss eine selbst geschriebene Absage vom Datei-Dienst unterscheiden"
        );
        server.abort();
    }
}
