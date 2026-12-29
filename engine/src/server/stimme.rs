//! „Aglaope“ — Gesang umformen: Auftrag, Fortschritt, Abbruch und die abgeleitete Datei.
//!
//! Analyse-Pfad. Gerechnet wird in brokerverwalteten Workern, die Rechnung selbst steht in `analyze/stimme`. Der Weg
//! ist der der Spektrum-Dämpfung: Das Original bleibt, heraus kommt eine neue WAV im Ordner der abgeleiteten Quellen,
//! und erst die Oberfläche legt sie mit einem Rückgängig-Schritt auf den Clip.
//!
//! Anders als bei den Nachbarrouten antwortet ein Auftrag sofort mit seiner Nummer, und `GET` erzählt, wie weit er ist.

mod regal;
mod zettel;

use std::collections::VecDeque;
use std::hash::{Hash, Hasher};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};

use self::zettel::Zettel;
use super::AppState;
use crate::analyze::stimme::{self, Befund, Stimmwahl};
use crate::aufnahme::WavSchreiber;
use crate::ressourcen::quellanker::Quellenhaltung;
use crate::ressourcen::spektrogramm::{self, Materialherkunft, Materialwahl};
use crate::ressourcen::wellenfenster::{
    ANALYSE_FENSTER_FRAMES_MAX, Fensterfehler, analyse_fenster_ab, metadaten,
};
use crate::ressourcen::{Bedarf, Jobklasse, Laufschein};

/// So viel hört man vorab: genug für eine Zeile, kurz genug, um beim Drehen sofort da zu sein.
const PROBE_S: f64 = 8.0;
/// Dasselbe in Frames bis 192 kHz; darüber wird die Hörprobe kürzer statt größer.
const PROBE_FRAMES_MAX: u64 = PROBE_S as u64 * 192_000;
/// So lange hält eine Hörprobe ihre Antwort zurück, statt nur ihre Nummer zu nennen.
const GLEICH: Duration = Duration::from_millis(1_500);
/// Das längste Stück eines Auftrags; gerechnet wird in Abschnitten und gleich in die Datei geschrieben.
const STUECK_MAX_S: f64 = 1_200.0;
/// Mono, Marken, Luft, Bandhüllen und zwei Ausgänge eines Abschnitts: gerechnet unter 160 MiB.
const ARBEIT_BYTES: u64 = 192 * 1024 * 1024;
/// Abgeschlossene Aufträge, deren Ergebnis noch abgeholt werden kann.
const AUFTRAEGE_MAX: usize = 24;
/// So viele Hörproben bleiben liegen: Die gerade klingende darf nicht unter der Wiedergabe verschwinden.
const PROBEN_MAX: usize = 4;

struct Auftrag {
    nr: u64,
    umfang: Umfang,
    begonnen: Instant,
    /// Fortschritt in Promille.
    anteil: AtomicU32,
    abbruch: AtomicBool,
    ende: Mutex<Option<Result<serde_json::Value, String>>>,
}

impl Auftrag {
    /// Wie weit er ist; am Ende das Ergebnis oder der Grund.
    fn bericht(&self) -> serde_json::Value {
        let ende = self.ende.lock().unwrap_or_else(|e| e.into_inner()).clone();
        let (phase, ergebnis, grund) = match ende {
            None => ("rechnet", None, None),
            Some(Ok(e)) => ("fertig", Some(e), None),
            Some(Err(_)) if self.abbruch.load(Ordering::Relaxed) => ("abgebrochen", None, None),
            Some(Err(g)) => ("gescheitert", None, Some(g)),
        };
        serde_json::json!({
            "auftrag": self.nr,
            "phase": phase,
            "anteil": f64::from(self.anteil.load(Ordering::Relaxed)) / 1000.0,
            "dauerMs": self.begonnen.elapsed().as_millis() as u64,
            "ergebnis": ergebnis,
            "grund": grund,
        })
    }

    /// Nimmt den Fortschritt an; falsch heißt aufhören.
    fn melde(&self, anteil: f32, schein: &Laufschein) -> bool {
        self.anteil
            .store((anteil.clamp(0.0, 1.0) * 990.0) as u32, Ordering::Relaxed);
        !(self.abbruch.load(Ordering::Relaxed) || schein.soll_abbrechen())
    }
}

static NUMMER: AtomicU64 = AtomicU64::new(1);
static AUFTRAEGE: Mutex<VecDeque<Arc<Auftrag>>> = Mutex::new(VecDeque::new());
static PROBEN: Mutex<VecDeque<PathBuf>> = Mutex::new(VecDeque::new());

fn auftrag(nr: u64) -> Option<Arc<Auftrag>> {
    let liste = AUFTRAEGE.lock().unwrap_or_else(|e| e.into_inner());
    liste.iter().find(|a| a.nr == nr).cloned()
}

#[derive(Clone, Copy, Debug, Default, PartialEq, Eq, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
enum Umfang {
    /// Der ganze Bereich als Datei für den Clip.
    #[default]
    Fertig,
    /// Die ersten acht Sekunden, zum Hören.
    Probe,
    /// Die Hörprobe vorbereiten: dasselbe Stück untersuchen und bereitlegen, nichts singen.
    Vorab,
    /// Nur die Melodie lesen; keine Datei.
    Lesen,
}

#[derive(Default, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
struct Anfrage {
    #[serde(default)]
    pfad: String,
    #[serde(default)]
    token: String,
    #[serde(default, alias = "von_s")]
    von_s: Option<f64>,
    #[serde(default, alias = "bis_s")]
    bis_s: Option<f64>,
    #[serde(default)]
    umfang: Umfang,
    #[serde(default)]
    tonart_frei: bool,
    #[serde(default)]
    auftrag: u64,
}

pub fn routen() -> axum::Router<Arc<AppState>> {
    use axum::routing::{get, post};
    axum::Router::new()
        .route("/stimme-katalog", get(katalog))
        .route("/stimme-formen", get(stand).post(formen))
        .route("/stimme-abbrechen", post(abbrechen))
        .route("/stimme-stand", get(einstellung))
}

fn json(wert: serde_json::Value) -> Response {
    (
        [(header::CACHE_CONTROL, "private, no-cache")],
        axum::Json(wert),
    )
        .into_response()
}

async fn katalog(State(state): State<Arc<AppState>>, Query(a): Query<Anfrage>) -> Response {
    if !state.token_stimmt(&a.token) {
        return (StatusCode::NOT_FOUND, "nicht gefunden").into_response();
    }
    let mut k = stimme::katalog();
    k["bereichMaxS"] = STUECK_MAX_S.into();
    k["probeS"] = PROBE_S.into();
    json(k)
}

/// `POST /stimme-formen`: nimmt den Auftrag an und antwortet mit seiner Nummer (202), eine Hörprobe meist gleich mit dem
/// Bericht (200), den sonst `GET` gibt.
async fn formen(
    State(state): State<Arc<AppState>>,
    Query(a): Query<Anfrage>,
    axum::Json(wahl): axum::Json<Stimmwahl>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return (StatusCode::NOT_FOUND, "Datei nicht lesbar").into_response();
    }
    let mut material = Materialwahl {
        von_s: a.von_s,
        bis_s: a.bis_s,
    };
    if let Err(e) = material.pruefen() {
        return (StatusCode::BAD_REQUEST, e.to_string()).into_response();
    }
    let erlaubt = match super::ws::pfad_erlaubt(Path::new(&a.pfad), &state) {
        Ok(p) => p,
        Err(grund) => return (StatusCode::NOT_FOUND, grund).into_response(),
    };
    if matches!(a.umfang, Umfang::Probe | Umfang::Vorab) {
        let ende = a.von_s.unwrap_or(0.0) + PROBE_S;
        material.bis_s = Some(a.bis_s.map_or(ende, |b| b.min(ende)));
    }
    let neu = Arc::new(Auftrag {
        nr: NUMMER.fetch_add(1, Ordering::Relaxed),
        umfang: a.umfang,
        begonnen: Instant::now(),
        anteil: AtomicU32::new(0),
        abbruch: AtomicBool::new(false),
        ende: Mutex::new(None),
    });
    {
        let mut liste = AUFTRAEGE.lock().unwrap_or_else(|e| e.into_inner());
        if a.umfang == Umfang::Probe {
            // Zu hören ist nur die letzte: Wer noch an einer älteren singt, hört auf.
            for x in liste.iter().filter(|x| x.umfang == Umfang::Probe) {
                x.abbruch.store(true, Ordering::Relaxed);
            }
        }
        while liste.len() >= AUFTRAEGE_MAX {
            // Nur Fertiges fällt heraus; sind alle offen, ist die Schlange voll.
            let Some(i) = liste
                .iter()
                .position(|x| x.ende.lock().unwrap_or_else(|e| e.into_inner()).is_some())
            else {
                return (
                    StatusCode::TOO_MANY_REQUESTS,
                    "Zu viele offene Stimmaufträge",
                )
                    .into_response();
            };
            liste.remove(i);
        }
        liste.push_back(neu.clone());
    }
    let x = neu.clone();
    let lauf = tokio::spawn(async move {
        let ergebnis = rechnen(&state, &x, erlaubt, material, wahl, a.tonart_frei).await;
        if let Err(grund) = &ergebnis
            && !x.abbruch.load(Ordering::Relaxed)
        {
            tracing::info!(auftrag = x.nr, grund = %grund, "Stimme nicht geformt");
        }
        x.anteil.store(1000, Ordering::Relaxed);
        *x.ende.lock().unwrap_or_else(|e| e.into_inner()) = Some(ergebnis);
    });
    if a.umfang == Umfang::Probe && tokio::time::timeout(GLEICH, lauf).await.is_ok() {
        let mut liste = AUFTRAEGE.lock().unwrap_or_else(|e| e.into_inner());
        liste.retain(|x| x.nr != neu.nr);
        return json(neu.bericht());
    }
    (
        StatusCode::ACCEPTED,
        json(serde_json::json!({ "auftrag": neu.nr })),
    )
        .into_response()
}

/// `GET /stimme-formen?auftrag=`: der Bericht eines Auftrags.
async fn stand(State(state): State<Arc<AppState>>, Query(a): Query<Anfrage>) -> Response {
    if !state.token_stimmt(&a.token) {
        return (StatusCode::NOT_FOUND, "nicht gefunden").into_response();
    }
    match auftrag(a.auftrag) {
        Some(x) => json(x.bericht()),
        None => (
            StatusCode::NOT_FOUND,
            "Diesen Stimmauftrag gibt es nicht mehr",
        )
            .into_response(),
    }
}

/// `GET /stimme-stand?pfad=`.
async fn einstellung(State(state): State<Arc<AppState>>, Query(a): Query<Anfrage>) -> Response {
    if !state.token_stimmt(&a.token) {
        return (StatusCode::NOT_FOUND, "nicht gefunden").into_response();
    }
    let datei = match super::ws::pfad_erlaubt(Path::new(&a.pfad), &state) {
        Ok(p) => p,
        Err(grund) => return (StatusCode::NOT_FOUND, grund).into_response(),
    };
    let stand = tokio::task::spawn_blocking(move || {
        Zettel::lies_neben(&datei).filter(|z| Path::new(z.original()).is_file())
    })
    .await;
    json(serde_json::json!({ "stand": stand.ok().flatten() }))
}

async fn abbrechen(State(state): State<Arc<AppState>>, Query(a): Query<Anfrage>) -> Response {
    if !state.token_stimmt(&a.token) {
        return (StatusCode::NOT_FOUND, "nicht gefunden").into_response();
    }
    let gab_es = auftrag(a.auftrag)
        .map(|x| x.abbruch.store(true, Ordering::Relaxed))
        .is_some();
    json(serde_json::json!({ "auftrag": a.auftrag, "angefordert": gab_es }))
}

/// FNV statt des zufällig gesäten Hashers: Derselbe Auftrag heißt morgen noch gleich.
struct Fnv(u64);

impl Default for Fnv {
    fn default() -> Self {
        Self(0xcbf2_9ce4_8422_2325)
    }
}

impl Hasher for Fnv {
    fn finish(&self) -> u64 {
        self.0
    }
    fn write(&mut self, bytes: &[u8]) {
        for b in bytes {
            self.0 = (self.0 ^ u64::from(*b)).wrapping_mul(0x0100_0000_01b3);
        }
    }
}

async fn rechnen(
    state: &Arc<AppState>,
    x: &Arc<Auftrag>,
    pfad: PathBuf,
    material: Materialwahl,
    wahl: Stimmwahl,
    tonart_frei: bool,
) -> Result<serde_json::Value, String> {
    let klasse = match x.umfang {
        Umfang::Probe => Jobklasse::HoerbaresVorladen,
        _ => Jobklasse::Analyse,
    };
    let haltung = (state.ressourcen().quelle_halten(&pfad, klasse))
        .await
        .map_err(|e| e.to_string())?;
    if x.umfang == Umfang::Vorab {
        let stueck = regal::hole(state, &haltung, material, klasse).await?;
        regal::zurueck(state, stueck);
        return Ok(serde_json::Value::Null);
    }
    let fassung = haltung.fassung();
    let stamm = fassung
        .kanonischer_pfad
        .file_stem()
        .map(|s| crate::schnitt::sicherer_name(&s.to_string_lossy()))
        .unwrap_or_else(|| "quelle".into());
    let abdruck = {
        let mut h = Fnv::default();
        serde_json::to_string(&wahl.sauber())
            .unwrap_or_default()
            .hash(&mut h);
        material.von_s.unwrap_or(0.0).to_bits().hash(&mut h);
        material.bis_s.unwrap_or(-1.0).to_bits().hash(&mut h);
        fassung.namensabdruck().hash(&mut h);
        h.finish()
    };
    let ordner = spektrogramm::ordner();
    let (ziel, (befund, herkunft, frames)) = match x.umfang {
        Umfang::Probe => {
            let ziel = ordner.join(format!("{stamm}-stimmprobe-{abdruck:016x}.wav"));
            let ergebnis = singe_probe(state, x, &haltung, material, wahl, &ziel).await?;
            proben_aufraeumen(&ziel, &ordner);
            (Some(ziel), ergebnis)
        }
        umfang => {
            let ziel = (umfang == Umfang::Fertig)
                .then(|| ordner.join(format!("{stamm}-stimme-{abdruck:016x}.wav")));
            let (auftrag, arbeitsziel) = (x.clone(), ziel.clone());
            let ergebnis = state
                .ressourcen()
                .ausfuehren(einmal(klasse, ARBEIT_BYTES), move |schein| {
                    let fertig = forme_datei(
                        &haltung,
                        arbeitsziel.as_deref(),
                        &wahl,
                        material,
                        &mut |p| auftrag.melde(p, schein),
                    )?;
                    if let Some(z) = &arbeitsziel {
                        Zettel::neu(&wahl, tonart_frei, &fertig.1).lege_neben(z);
                    }
                    Ok::<_, Fensterfehler>(fertig)
                })
                .await
                .map_err(|e| e.to_string())?;
            (ziel, ergebnis)
        }
    };
    let fs = f64::from(herkunft.abtastrate);
    Ok(serde_json::json!({
        "quelle": ziel.as_ref().map(|z| z.to_string_lossy().into_owned()),
        "name": ziel.as_ref().and_then(|z| z.file_name()).map(|n| n.to_string_lossy().into_owned()),
        "operation": "stimme",
        "abtastrate": herkunft.abtastrate,
        "frames": frames,
        "fensterS": frames as f64 / fs,
        "gekuerzt": !herkunft.vollstaendig,
        "material": herkunft,
        "befund": befund,
    }))
}

/// Eine Einmalarbeit dieser Klasse; ihr Ergebnis geht in die Datei.
fn einmal(klasse: Jobklasse, bytes_spitze: u64) -> Bedarf {
    Bedarf {
        klasse,
        cpu_einheiten: 1,
        io_einheiten: 1,
        bytes_spitze,
        bytes_ergebnis_max: 0,
        ergebnis: None,
        absicht: None,
    }
}

type Geformt = (Befund, Materialherkunft, u64);

/// Die Hörprobe: singt aus dem untersuchten Stück und legt die Datei ab, die gleich klingt.
async fn singe_probe(
    state: &Arc<AppState>,
    x: &Arc<Auftrag>,
    haltung: &Quellenhaltung,
    material: Materialwahl,
    wahl: Stimmwahl,
    ziel: &Path,
) -> Result<Geformt, String> {
    let klasse = Jobklasse::HoerbaresVorladen;
    let stueck = regal::hole(state, haltung, material, klasse).await?;
    let frames = stueck.vorrat.frames() as u64;
    // Zwei Ausgänge je Lage, ihre Linien und die Summe.
    let bedarf = einmal(klasse, (frames * 128).clamp(32 << 20, ARBEIT_BYTES));
    let (auftrag, arbeit, datei) = (x.clone(), stueck.clone(), ziel.to_path_buf());
    let befund = state
        .ressourcen()
        .ausfuehren(bedarf, move |schein| {
            let vorrat = &arbeit.vorrat;
            let (pcm, befund) = vorrat.singe(&wahl, &mut |p| auftrag.melde(p, schein))?;
            // Derselbe Dreh, dieselbe Datei: Liegt sie schon da, spielt sie vielleicht gerade.
            if !liegt_da(&datei, frames) {
                WavSchreiber::fluechtig(&datei, vorrat.abtastrate(), 2)
                    .and_then(|mut s| {
                        s.schreibe(&pcm)?;
                        s.sichere()
                    })
                    .map_err(|e| Fensterfehler::Datei(e.to_string()))?;
            }
            Ok::<_, Fensterfehler>(befund)
        })
        .await;
    let herkunft = stueck.herkunft.clone();
    regal::zurueck(state, stueck);
    Ok((befund.map_err(|e| e.to_string())?, herkunft, frames))
}

fn liegt_da(datei: &Path, frames: u64) -> bool {
    std::fs::metadata(datei).is_ok_and(|m| m.len() >= frames * 8)
}

/// Der gewählte Bereich einer Quelle und woher er stammt.
struct Umriss {
    abtastrate: u32,
    von: u64,
    frames: u64,
    herkunft: Materialherkunft,
}

fn umriss(
    quelle: &Quellenhaltung,
    material: Materialwahl,
    frames_max: u64,
) -> Result<Umriss, Fensterfehler> {
    let info = metadaten(quelle)?;
    if info.abtastrate == 0 {
        return Err(Fensterfehler::KeineAbtastrate);
    }
    let max = (STUECK_MAX_S * f64::from(info.abtastrate)) as u64;
    let bereich = material.bereich(info, max)?;
    let frames = (bereich.bis - bereich.von).min(frames_max);
    let mut herkunft = Materialherkunft::aus(quelle.into(), info, bereich, frames, max);
    herkunft.quellen_fassung = Some(super::wellen::material_quellenfassung(quelle.fassung())?);
    Ok(Umriss {
        abtastrate: info.abtastrate,
        von: bereich.von,
        frames,
        herkunft,
    })
}

/// Stereo, verschachtelt, ab `von`.
fn lies_stereo(
    quelle: &Quellenhaltung,
    von: u64,
    frames: u64,
    abbruch: &mut dyn FnMut() -> bool,
) -> Result<Vec<f32>, Fensterfehler> {
    let puffer = analyse_fenster_ab(quelle, von, frames, abbruch)?;
    let n = puffer.frames();
    let mut pcm = Vec::new();
    pcm.try_reserve_exact(n * 2)
        .map_err(|_| Fensterfehler::KeinSpeicher {
            bytes: n as u64 * 8,
        })?;
    for i in 0..n {
        let (l, r) = puffer.frame(i);
        pcm.extend([l, r]);
    }
    Ok(pcm)
}

/// Die Arbeit im Worker: lesen, formen, schreiben.
fn forme_datei(
    quelle: &Quellenhaltung,
    ziel: Option<&Path>,
    wahl: &Stimmwahl,
    material: Materialwahl,
    weiter: &mut dyn FnMut(f32) -> bool,
) -> Result<Geformt, Fensterfehler> {
    let Umriss {
        abtastrate: fs,
        von: ab,
        frames,
        herkunft,
    } = umriss(quelle, material, u64::MAX)?;
    let abbruch = std::cell::Cell::new(false);
    let mut melde = |p: f32| {
        let gut = weiter(p);
        abbruch.set(!gut);
        gut
    };
    let mut lies =
        |von: u64, anzahl: u64| lies_stereo(quelle, ab + von, anzahl, &mut || abbruch.get());
    let Some(ziel) = ziel else {
        let befund = stimme::forme_lang(
            frames,
            fs,
            ANALYSE_FENSTER_FRAMES_MAX,
            wahl,
            &mut lies,
            None,
            &mut melde,
        )?;
        return Ok((befund, herkunft, frames));
    };
    let datei = |e: std::io::Error| Fensterfehler::Datei(e.to_string());
    let mut rechne = |schreiber: &mut Option<WavSchreiber>| -> Result<Befund, Fensterfehler> {
        let mut geschrieben = 0u64;
        let mut schreibe = |x: &[f32]| -> Result<(), Fensterfehler> {
            geschrieben += x.len() as u64 / 2;
            schreiber
                .as_mut()
                .map_or(Ok(()), |s| s.schreibe(x).map_err(datei))
        };
        let befund = stimme::forme_lang(
            frames,
            fs,
            ANALYSE_FENSTER_FRAMES_MAX,
            wahl,
            &mut lies,
            Some(&mut schreibe),
            &mut melde,
        )?;
        if geschrieben != frames {
            return Err(Fensterfehler::UngueltigeAnfrage);
        }
        Ok(befund)
    };
    // Derselbe Auftrag, dieselbe Datei: Liegt sie schon da, spielt sie vielleicht gerade.
    if liegt_da(ziel, frames) {
        let befund = rechne(&mut None)?;
        return Ok((befund, herkunft, frames));
    }
    let befund = crate::ressourcen::schreibweg::ersetzend_schreiben_mit_abbruch(
        ziel,
        &mut || abbruch.get(),
        |temp, _| {
            let mut schreiber = Some(WavSchreiber::neu(temp, fs, 2).map_err(datei)?);
            let befund = rechne(&mut schreiber)?;
            if let Some(mut s) = schreiber {
                s.sichere().map_err(datei)?;
            }
            Ok(befund)
        },
        datei,
        || Fensterfehler::Abgebrochen,
        |pfad, e| {
            tracing::error!(pfad = %pfad.display(), grund = %e, "Stimm-Temp nicht bereinigt");
        },
    )?;
    Ok((befund, herkunft, frames))
}

impl From<stimme::Abgebrochen> for Fensterfehler {
    fn from(_: stimme::Abgebrochen) -> Self {
        Self::Abgebrochen
    }
}

/// Behält die letzten Hörproben dieses Laufs und räumt die liegengebliebenen früherer Läufe weg.
fn proben_aufraeumen(neu: &Path, ordner: &Path) {
    let mut proben = PROBEN.lock().unwrap_or_else(|e| e.into_inner());
    let erste = proben.is_empty();
    proben.retain(|p| p != neu);
    proben.push_back(neu.to_path_buf());
    while proben.len() > PROBEN_MAX {
        if let Some(alt) = proben.pop_front() {
            // Hält sie noch jemand offen, bleibt sie liegen und fällt dem nächsten Lauf zu.
            let _ = std::fs::remove_file(alt);
        }
    }
    if !erste {
        return;
    }
    let Ok(eintraege) = std::fs::read_dir(ordner) else {
        return;
    };
    for e in eintraege.flatten() {
        let name = e.file_name();
        let probe = name
            .to_str()
            .is_some_and(|n| n.contains("-stimmprobe-") && n.ends_with(".wav"));
        let alt = e
            .metadata()
            .and_then(|m| m.modified())
            .is_ok_and(|t| t.elapsed().is_ok_and(|d| d > Duration::from_secs(3600)));
        if probe && alt && !proben.contains(&e.path()) {
            let _ = std::fs::remove_file(e.path());
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::analyze::stimme::tests::kunststimme;
    use crate::testordner::Testordner;

    fn probe(nr: u64) -> Arc<Auftrag> {
        Arc::new(Auftrag {
            nr,
            umfang: Umfang::Probe,
            begonnen: Instant::now(),
            anteil: AtomicU32::new(0),
            abbruch: AtomicBool::new(false),
            ende: Mutex::new(None),
        })
    }

    fn frage(state: &AppState, pfad: &Path, umfang: Umfang) -> Query<Anfrage> {
        Query(Anfrage {
            pfad: pfad.to_string_lossy().into_owned(),
            token: state.token.clone(),
            umfang,
            ..Default::default()
        })
    }

    async fn rumpf(antwort: Response) -> serde_json::Value {
        let bytes = (axum::body::to_bytes(antwort.into_body(), usize::MAX).await).unwrap();
        serde_json::from_slice(&bytes).unwrap()
    }

    /// Der zweite Dreh untersucht nichts mehr, und jede Hörprobe ist Bit für Bit die Datei des langen Wegs.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn die_zweite_hoerprobe_singt_aus_dem_vorrat() {
        let o = Testordner::neu("stimmprobe");
        let original = o.join("lied.wav");
        let mut s = WavSchreiber::neu(&original, 48_000, 2).unwrap();
        let gesang = kunststimme(&[(57.0, 0.7), (60.0, 0.7), (64.0, 0.7)], 30.0);
        s.schreibe(&gesang).unwrap();
        drop(s);
        let (state, _ring) = super::super::ws::tests::zustand_mit_ring(128);
        let haltung = (state.ressourcen())
            .quelle_halten(&original, Jobklasse::HoerbaresVorladen)
            .await
            .unwrap();
        let material = Materialwahl {
            von_s: Some(0.5),
            bis_s: Some(1.9),
        };
        let mut wahl = Stimmwahl {
            tonfang: 0.8,
            dopplung: 0.4,
            ..Default::default()
        };
        wahl.harmonien[0].stufen = 4;
        for nr in 1..=2 {
            wahl.kehle = nr as f32;
            // Ein gezogener Ton zählt ab dem Bereich, nicht ab der Datei: Hier liegt er in der zweiten Silbe.
            if nr == 2 {
                wahl.zuege = vec![stimme::Zug {
                    von_s: 0.3,
                    bis_s: 0.85,
                    toene: 4.0,
                }];
            }
            let (kurz, lang) = (o.join(format!("p{nr}.wav")), o.join(format!("l{nr}.wav")));
            let x = probe(nr);
            let (b, h, f) = singe_probe(&state, &x, &haltung, material, wahl.clone(), &kurz)
                .await
                .unwrap();
            let (befund, herkunft, frames) =
                forme_datei(&haltung, Some(&lang), &wahl, material, &mut |_| true).unwrap();
            assert_eq!(std::fs::read(&kurz).unwrap(), std::fs::read(&lang).unwrap());
            assert_eq!((h, f), (herkunft, frames));
            let l = &b.linie;
            let hub = l.nachher[28] - l.vorher[28];
            assert!((hub > 3.0) == (nr == 2), "Probe {nr}: um {hub}");
            assert_eq!(
                serde_json::to_value(b).unwrap(),
                serde_json::to_value(befund).unwrap()
            );
        }
        let bilanz = state.ressourcen().bilanz();
        assert_eq!(
            (bilanz.worker_cachebar_gestartet, bilanz.cachetreffer),
            (1, 1)
        );

        let x = probe(3);
        x.abbruch.store(true, Ordering::Relaxed);
        let weg = o.join("weg.wav");
        let ende = singe_probe(&state, &x, &haltung, material, wahl, &weg).await;
        *x.ende.lock().unwrap() = Some(ende.map(|_| serde_json::Value::Null));
        assert_eq!(x.bericht()["phase"], "abgebrochen");
        assert!(!weg.exists());
    }

    /// Eine Hörprobe bringt ihren Bericht gleich mit und ist danach vergessen; ein ganzer Clip nennt nur seine Nummer.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn eine_hoerprobe_antwortet_im_auftrag() {
        let o = Testordner::neu("stimme-gleich");
        let datei = o.join("kaputt.wav");
        std::fs::write(&datei, "kein Klang").unwrap();
        let (state, _ring) = super::super::ws::tests::zustand_mit_ring(128);
        let auf = |umfang| {
            formen(
                State(state.clone()),
                frage(&state, &datei, umfang),
                axum::Json(Stimmwahl::default()),
            )
        };
        let antwort = auf(Umfang::Probe).await;
        assert_eq!(antwort.status(), StatusCode::OK);
        let j = rumpf(antwort).await;
        assert_eq!(j["phase"], "gescheitert", "{j}");
        assert!(auftrag(j["auftrag"].as_u64().unwrap()).is_none());
        let antwort = auf(Umfang::Fertig).await;
        assert_eq!(antwort.status(), StatusCode::ACCEPTED);
        let nr = rumpf(antwort).await["auftrag"].as_u64().unwrap();
        assert_eq!(auftrag(nr).unwrap().umfang, Umfang::Fertig);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn das_fenster_bekommt_die_einstellung_neben_der_datei() {
        let o = Testordner::neu("stimme-stand");
        let (original, datei) = (
            o.join("lied.wav"),
            o.join("lied-stimme-0123456789abcdef.wav"),
        );
        for p in [&original, &datei] {
            std::fs::write(p, "x").unwrap();
        }
        let (state, _ring) = super::super::ws::tests::zustand_mit_ring(128);
        let stand = || einstellung(State(state.clone()), frage(&state, &datei, Umfang::Fertig));
        assert_eq!(rumpf(stand().await).await["stand"], serde_json::Value::Null);
        let herkunft = Materialherkunft {
            original_pfad: original.to_string_lossy().into_owned(),
            quellen_fassung: None,
            abtastrate: 48_000,
            von_frame: 0,
            bis_frame: 48_000,
            von_s: 0.0,
            bis_s: 1.0,
            datei_s: Some(1.0),
            bereich_max_s: STUECK_MAX_S,
            weiter_ab_s: None,
            vollstaendig: true,
        };
        let wahl = Stimmwahl {
            kehle: -4.0,
            ..Default::default()
        };
        Zettel::neu(&wahl, false, &herkunft).lege_neben(&datei);
        let j = rumpf(stand().await).await;
        assert_eq!(j["stand"]["original"], *original.to_string_lossy());
        assert_eq!(j["stand"]["wahl"]["kehle"], -4.0);
        std::fs::remove_file(&original).unwrap();
        assert_eq!(rumpf(stand().await).await["stand"], serde_json::Value::Null);
        let mut fremd = frage(&state, &datei, Umfang::Fertig);
        fremd.0.token = "falsch".into();
        let antwort = einstellung(State(state.clone()), fremd).await;
        assert_eq!(antwort.status(), StatusCode::NOT_FOUND);
    }
}
