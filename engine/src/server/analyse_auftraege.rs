//! Begrenzte Besitzscheine fuer HTTP-Analysen.
//!
//! Anmeldung geschieht vor der Bekanntgabe der MCP-Jobkennung. Ein Abbruch
//! bleibt deshalb auch vor dem ersten GET wirksam. Die Schicht verwirft nur
//! die eigene Handlerzukunft: Der Broker meldet deren Verbraucher ab und
//! behaelt einen gemeinsamen Produzenten fuer andere Verbraucher am Leben.

use std::collections::HashMap;
use std::future::Future;
use std::sync::{Arc, Mutex, MutexGuard};
use std::time::{Duration, Instant};

use axum::extract::{Query, Request, State};
use axum::http::{StatusCode, Uri};
use axum::middleware::Next;
use axum::response::{IntoResponse, Response};
use axum::{Extension, Json, Router};
use tokio::sync::watch;

use super::AppState;

const PLAETZE: usize = 128;
const LEER_FRIST: Duration = Duration::from_secs(60);
type Kennung = (String, u64);

struct Eintrag {
    schluessel: String,
    abbruch: watch::Sender<bool>,
    aktive: usize,
    zuletzt: Instant,
    beendet: bool,
}

#[derive(Default)]
pub(super) struct Auftragsbuch(Mutex<HashMap<Kennung, Eintrag>>);

impl Auftragsbuch {
    fn liste(&self) -> MutexGuard<'_, HashMap<Kennung, Eintrag>> {
        self.0.lock().unwrap_or_else(|e| e.into_inner())
    }

    fn anmelden(&self, kennung: Kennung, jetzt: Instant) -> Result<String, &'static str> {
        if kennung.0.is_empty()
            || kennung.0.len() > 64
            || !kennung
                .0
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b == b'-' || b == b'_')
            || kennung.1 == 0
        {
            return Err("aufrufer braucht 1 bis 64 ASCII-Zeichen, auftrag beginnt bei 1");
        }
        let mut liste = self.liste();
        // Ein aktiver Schein wird nie verdraengt. Nach Ablauf wird ein spaeter
        // GET abgewiesen; ein fehlender Schein startet keine neue Rechnung.
        liste.retain(|_, e| e.aktive > 0 || jetzt.duration_since(e.zuletzt) < LEER_FRIST);
        if liste.contains_key(&kennung) {
            return Err("Dieser Auftrag ist bereits angemeldet");
        }
        if liste.len() >= PLAETZE {
            return Err("Alle Analyse-Auftragsplaetze sind belegt");
        }
        let schluessel = super::csp_nonce();
        if schluessel.is_empty() {
            return Err("Kein sicherer Auftragsschluessel verfuegbar");
        }
        liste.insert(
            kennung,
            Eintrag {
                schluessel: schluessel.clone(),
                abbruch: watch::channel(false).0,
                aktive: 0,
                zuletzt: jetzt,
                beendet: false,
            },
        );
        Ok(schluessel)
    }

    fn eintreten(
        self: &Arc<Self>,
        kennung: Kennung,
        schluessel: &str,
    ) -> Result<Wache, &'static str> {
        let mut liste = self.liste();
        let e = liste
            .get_mut(&kennung)
            .ok_or("Analyseauftrag fehlt oder ist abgelaufen")?;
        if e.schluessel != schluessel || e.beendet {
            return Err("Analyseauftrag gehoert nicht zu diesem Schein");
        }
        if *e.abbruch.borrow() {
            return Err("Analyseauftrag wurde abgebrochen");
        }
        if e.aktive == 0 && e.zuletzt.elapsed() >= LEER_FRIST {
            return Err("Analyseauftrag ist abgelaufen");
        }
        // Ein Job fuehrt seine Schritte nacheinander aus. Doppeltes GET mit
        // demselben Schein ist kein zweiter Verbraucher dieses Jobs.
        if e.aktive != 0 {
            return Err("Dieser Analyseauftrag hat bereits eine aktive Anfrage");
        }
        e.aktive += 1;
        e.zuletzt = Instant::now();
        Ok(Wache {
            buch: Arc::clone(self),
            kennung,
            abbruch: e.abbruch.subscribe(),
        })
    }

    fn abbrechen(
        &self,
        kennung: &Kennung,
        schluessel: &str,
        beenden: bool,
    ) -> Result<usize, &'static str> {
        let mut liste = self.liste();
        let e = liste
            .get_mut(kennung)
            .ok_or("Analyseauftrag fehlt oder ist abgelaufen")?;
        if e.schluessel != schluessel {
            return Err("Analyseauftrag gehoert nicht zu diesem Schein");
        }
        e.abbruch.send_replace(true);
        e.zuletzt = Instant::now();
        e.beendet |= beenden;
        let aktive = e.aktive;
        if beenden && aktive == 0 {
            liste.remove(kennung);
        }
        Ok(aktive)
    }
}

struct Wache {
    buch: Arc<Auftragsbuch>,
    kennung: Kennung,
    abbruch: watch::Receiver<bool>,
}

impl Drop for Wache {
    fn drop(&mut self) {
        let mut liste = self.buch.liste();
        if let Some(e) = liste.get_mut(&self.kennung) {
            e.aktive -= 1;
            e.zuletzt = Instant::now();
            if e.beendet && e.aktive == 0 {
                liste.remove(&self.kennung);
            }
        }
    }
}

impl Wache {
    async fn fuehren<T>(mut self, arbeit: impl Future<Output = T>) -> Result<T, &'static str> {
        let signal = async {
            loop {
                if *self.abbruch.borrow_and_update() {
                    break;
                }
                if self.abbruch.changed().await.is_err() {
                    break;
                }
            }
        };
        tokio::select! {
            biased;
            _ = signal => Err("Analyseauftrag wurde abgebrochen"),
            ergebnis = arbeit => Ok(ergebnis),
        }
    }
}

#[derive(serde::Deserialize, Default)]
struct Anfrage {
    #[serde(default)]
    token: String,
    #[serde(default)]
    aufrufer: Option<String>,
    #[serde(default)]
    analyse_auftrag: Option<u64>,
    #[serde(default)]
    analyse_schluessel: Option<String>,
}

impl Anfrage {
    fn kennung(&self) -> Result<Kennung, &'static str> {
        Ok((
            self.aufrufer.clone().ok_or("aufrufer fehlt")?,
            self.analyse_auftrag
                .filter(|n| *n > 0)
                .ok_or("analyse_auftrag beginnt bei 1")?,
        ))
    }
    fn schluessel(&self) -> Result<&str, &'static str> {
        self.analyse_schluessel
            .as_deref()
            .filter(|s| s.len() == 32)
            .ok_or("analyse_schluessel fehlt")
    }
}

pub(super) fn routes() -> Router<Arc<AppState>> {
    use axum::routing::post;
    Router::new()
        .route("/analyse-auftrag", post(anmelden))
        .route("/analyse-abbruch", post(abbrechen))
        .route("/analyse-auftrag-beenden", post(beenden))
        .layer(axum::middleware::map_response(ungespeichert))
}

/// Diese Antworten hebt kein Zwischenspeicher auf: Die Anmeldung trägt einen Schlüssel.
async fn ungespeichert(mut antwort: Response) -> Response {
    let nie = axum::http::HeaderValue::from_static("no-store");
    antwort
        .headers_mut()
        .insert(axum::http::header::CACHE_CONTROL, nie);
    antwort
}

async fn anmelden(
    State(state): State<Arc<AppState>>,
    Extension(buch): Extension<Arc<Auftragsbuch>>,
    Query(a): Query<Anfrage>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return (StatusCode::NOT_FOUND, "Datei nicht lesbar").into_response();
    }
    match a.kennung().and_then(|k| buch.anmelden(k, Instant::now())) {
        Ok(schluessel) => {
            Json(serde_json::json!({ "analyseSchluessel": schluessel })).into_response()
        }
        Err(e) => (StatusCode::CONFLICT, e).into_response(),
    }
}

async fn aendern(state: &AppState, buch: &Auftragsbuch, a: Anfrage, beenden: bool) -> Response {
    if !state.token_stimmt(&a.token) {
        return (StatusCode::NOT_FOUND, "Datei nicht lesbar").into_response();
    }
    match a.kennung().and_then(|k| buch.abbrechen(&k, a.schluessel()?, beenden)) {
        Ok(aktive) => Json(serde_json::json!({ "angenommen": true, "aktiveAnfragen": aktive, "workerBeendet": false })).into_response(),
        Err(e) => (StatusCode::CONFLICT, e).into_response(),
    }
}

async fn abbrechen(
    State(state): State<Arc<AppState>>,
    Extension(buch): Extension<Arc<Auftragsbuch>>,
    Query(a): Query<Anfrage>,
) -> Response {
    aendern(&state, &buch, a, false).await
}

async fn beenden(
    State(state): State<Arc<AppState>>,
    Extension(buch): Extension<Arc<Auftragsbuch>>,
    Query(a): Query<Anfrage>,
) -> Response {
    aendern(&state, &buch, a, true).await
}

/// Die Routen, deren Handler ein Besitzschein verwerfen darf.
pub(super) fn analysepfad(pfad: &str) -> bool {
    matches!(
        pfad,
        "/noten-vorschlag"
            | "/stems-trennen"
            | "/stems-instrumente"
            | "/datei-analyse"
            | "/schnitt-lautheit"
            | "/schnitt-slices"
            | "/wellenform-datei"
            | "/wellen-ausschnitt"
            | "/wellen-samples"
            | "/spektrogramm"
            | "/exporte/vorschau"
    )
}

fn ist_scoped_steuerfeld(teil: &str) -> bool {
    let name = teil.split('=').next().unwrap_or_default().as_bytes();
    let mut gelesen = Vec::with_capacity(name.len().min(32));
    let mut i = 0;
    while i < name.len() && gelesen.len() <= 32 {
        if name[i] == b'%' && i + 2 < name.len() {
            let paar = std::str::from_utf8(&name[i + 1..i + 3]).ok();
            if let Some(byte) = paar.and_then(|p| u8::from_str_radix(p, 16).ok()) {
                gelesen.push(byte);
                i += 3;
                continue;
            }
        }
        gelesen.push(name[i]);
        i += 1;
    }
    matches!(
        gelesen.as_slice(),
        b"auftrag" | b"aufrufer" | b"analyse_auftrag" | b"analyse_schluessel"
    )
}

/// Nur angemeldete Aufrufer nutzen diese Schicht. Alle anderen Aufrufe bleiben
/// unveraendert. Ihre globale `auftrag`-Generation darf ein MCP-Schein nicht
/// ueberholen: Unter einem Schein wird sie vor dem Handler entfernt.
pub(super) async fn schuetzen(
    State((state, buch)): State<(Arc<AppState>, Arc<Auftragsbuch>)>,
    mut anfrage: Request,
    weiter: Next,
) -> Response {
    if !analysepfad(anfrage.uri().path()) {
        return weiter.run(anfrage).await;
    }
    let Ok(Query(a)) = Query::<Anfrage>::try_from_uri(anfrage.uri()) else {
        return (StatusCode::BAD_REQUEST, "Ungueltige Analyseauftragsangaben").into_response();
    };
    if a.aufrufer.is_none() && a.analyse_auftrag.is_none() && a.analyse_schluessel.is_none() {
        return weiter.run(anfrage).await;
    }
    if !state.token_stimmt(&a.token) {
        return (StatusCode::NOT_FOUND, "Datei nicht lesbar").into_response();
    }
    let wache = match a.kennung().and_then(|k| buch.eintreten(k, a.schluessel()?)) {
        Ok(wache) => wache,
        Err(e) => return (StatusCode::CONFLICT, e).into_response(),
    };
    // Raw-Query nur an dieser bekannten ASCII-Schluesselgrenze bearbeiten;
    // Prozentkodierung der Werte (insbesondere pfad) bleibt exakt erhalten.
    let query = anfrage
        .uri()
        .query()
        .unwrap_or_default()
        .split('&')
        .filter(|teil| !ist_scoped_steuerfeld(teil))
        .collect::<Vec<_>>()
        .join("&");
    let uri = format!("{}?{query}", anfrage.uri().path()).parse::<Uri>();
    let Ok(uri) = uri else {
        return (StatusCode::BAD_REQUEST, "Ungueltige Analyseadresse").into_response();
    };
    *anfrage.uri_mut() = uri;
    match wache.fuehren(weiter.run(anfrage)).await {
        Ok(antwort) => antwort,
        Err(e) => (StatusCode::CONFLICT, e).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::sync::atomic::{AtomicBool, Ordering};

    #[test]
    fn scoped_anfrage_kann_auch_kodiert_keine_ui_generation_setzen() {
        for feld in [
            "auftrag=88",
            "%61uftrag=88",
            "auftr%61g=88",
            "aufrufer=mcp",
            "aufr%75fer=mcp",
            "analyse_auftrag=88",
            "analyse%5Fauftrag=88",
            "analyse_schluessel=abc",
            "%61nalyse_schluessel=abc",
        ] {
            assert!(ist_scoped_steuerfeld(feld), "{feld}");
        }
        for feld in [
            "pfad=C%3A%2Fauftrag%3D88.wav",
            "fremdesFeld=1",
            "vonS=100",
            "bisS=108",
            "analyse_auftrag_extra=88",
            "token=abc",
        ] {
            assert!(!ist_scoped_steuerfeld(feld), "{feld}");
        }
    }

    #[test]
    fn vorschau_ist_ein_abbrechbarer_pfad_die_nachbarn_nicht() {
        assert!(analysepfad("/exporte/vorschau"));
        for pfad in [
            "/exporte/ziele",
            "/exporte/datei",
            "/exporte/familie",
            "/vorschau.html",
        ] {
            assert!(!analysepfad(pfad), "{pfad}");
        }
    }

    /// Echter Router samt Middleware und fachlichen Extractors. Kein Engine-
    /// Prozess, kein Audio; ein lokaler Testsocket mit automatisch freiem Port.
    struct Routerprobe {
        adresse: std::net::SocketAddr,
        /// Unter welcher Adresse sich die Engine kennt; ein anderer `Host` bekommt 403.
        host: String,
        server: tokio::task::JoinHandle<()>,
    }

    impl Drop for Routerprobe {
        fn drop(&mut self) {
            self.server.abort();
        }
    }

    impl Routerprobe {
        async fn neu(state: Arc<AppState>) -> Self {
            let listener = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
            let adresse = listener.local_addr().unwrap();
            let host = state.allowed_hosts[0].clone();
            let server = tokio::spawn(async move {
                axum::serve(listener, super::super::router(state))
                    .await
                    .unwrap();
            });
            Self {
                adresse,
                host,
                server,
            }
        }

        async fn ruf(&self, methode: &str, ziel: &str) -> (StatusCode, String) {
            let adresse = self.adresse;
            let host = &self.host;
            let ruf = format!(
                "{methode} {ziel} HTTP/1.1\r\nHost: {host}\r\nConnection: close\r\nContent-Length: 0\r\n\r\n"
            );
            tokio::task::spawn_blocking(move || {
                use std::io::{Read, Write};
                let mut draht =
                    std::net::TcpStream::connect_timeout(&adresse, Duration::from_secs(5)).unwrap();
                draht
                    .set_read_timeout(Some(Duration::from_secs(15)))
                    .unwrap();
                draht
                    .set_write_timeout(Some(Duration::from_secs(5)))
                    .unwrap();
                draht.write_all(ruf.as_bytes()).unwrap();
                let mut bytes = Vec::new();
                draht.read_to_end(&mut bytes).unwrap();
                let text = String::from_utf8(bytes).unwrap();
                let (kopf, rumpf) = text.split_once("\r\n\r\n").unwrap();
                assert!(
                    !kopf
                        .to_ascii_lowercase()
                        .contains("transfer-encoding: chunked"),
                    "Testantwort erwartet einen begrenzten Json-/Textkoerper: {kopf}"
                );
                let status = kopf
                    .lines()
                    .next()
                    .unwrap()
                    .split_whitespace()
                    .nth(1)
                    .unwrap()
                    .parse()
                    .unwrap();
                (StatusCode::from_u16(status).unwrap(), rumpf.to_string())
            })
            .await
            .unwrap()
        }

        async fn anmelden(&self, token: &str, wer: &str) -> String {
            let (status, rumpf) = self
                .ruf(
                    "POST",
                    &format!("/analyse-auftrag?aufrufer={wer}&analyse_auftrag=1&token={token}"),
                )
                .await;
            assert_eq!(status, StatusCode::OK, "{rumpf}");
            serde_json::from_str::<serde_json::Value>(&rumpf).unwrap()["analyseSchluessel"]
                .as_str()
                .unwrap()
                .to_string()
        }
    }

    fn query_text(text: &str) -> String {
        text.bytes()
            .map(|b| {
                if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
                    char::from(b).to_string()
                } else {
                    format!("%{b:02X}")
                }
            })
            .collect()
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn router_scoped_get_post_wege_behalten_ihren_fachlichen_parser() {
        let state = AppState::mit_audio("127.0.0.1:0", None, None, true).unwrap();
        let probe = Routerprobe::neu(state.clone()).await;
        let schluessel = probe.anmelden(&state.token, "router-a").await;
        let scope = format!("aufrufer=router-a&analyse_auftrag=1&analyse_schluessel={schluessel}");
        for (methode, route, parameter) in [
            ("GET", "/datei-analyse", "vonS=100&bisS=108"),
            ("GET", "/noten-vorschlag", "von_s=0&bis_s=1"),
            ("POST", "/stems-trennen", "von_s=0&bis_s=1"),
            ("POST", "/stems-instrumente", "von_s=0&bis_s=1"),
            ("GET", "/schnitt-lautheit", "von_s=0&bis_s=1"),
            ("GET", "/schnitt-slices", "von_s=0&bis_s=1"),
            ("GET", "/wellenform-datei", "kopf=true"),
            ("GET", "/wellen-ausschnitt", "von_s=0&bis_s=1&spalten=16"),
            ("GET", "/wellen-samples", "von_frame=0&anzahl=16"),
            (
                "GET",
                "/spektrogramm",
                "von_s=0&bis_s=1&spalten=16&zeilen=16",
            ),
        ] {
            let basis = format!(
                "{route}?pfad=nicht-vorhanden.wav&token={}&{parameter}",
                state.token
            );
            let ohne = probe.ruf(methode, &basis).await;
            assert_ne!(
                ohne.0,
                StatusCode::BAD_REQUEST,
                "Fachlich gueltige Testquery: {route}: {}",
                ohne.1
            );
            let mit = probe
                .ruf(methode, &format!("{basis}&{scope}&%61uftrag=999"))
                .await;
            assert_eq!(
                mit, ohne,
                "Besitzfelder duerfen keinen anderen Fachparserweg ausloesen: {route}"
            );
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn router_dateianalyse_liest_spaeten_bereich_und_bleibt_streng() {
        let ordner = crate::testordner::Testordner::neu("router-dateianalyse");
        let pfad = ordner.join("lang-auftrag=88.wav");
        let mut wav = crate::aufnahme::WavSchreiber::neu_mit_bits(&pfad, 8000, 1, 16).unwrap();
        for _ in 0..110 {
            wav.schreibe(&[0.0; 8000]).unwrap();
        }
        wav.sichere().unwrap();
        drop(wav);
        let state = AppState::mit_audio("127.0.0.1:0", None, None, true).unwrap();
        state.erlaube_wurzel(ordner.to_path_buf());
        let probe = Routerprobe::neu(state.clone()).await;
        let schluessel = probe.anmelden(&state.token, "router-b").await;
        let basis = format!(
            "/datei-analyse?pfad={}&token={}&vonS=100&bisS=108",
            query_text(&pfad.to_string_lossy()),
            state.token
        );
        let scope = format!(
            "aufr%75fer=router-b&analyse%5Fauftrag=1&%61nalyse_schluessel={schluessel}&%61uftrag=999"
        );
        let (status, rumpf) = probe.ruf("GET", &format!("{basis}&{scope}")).await;
        assert_eq!(status, StatusCode::OK, "{rumpf}");
        let wert: serde_json::Value = serde_json::from_str(&rumpf).unwrap();
        assert_eq!(wert["dauerS"], 110.0);
        assert_eq!(wert["vonS"], 100.0);
        assert_eq!(wert["bisS"], 108.0);
        assert_eq!(
            probe
                .ruf("GET", &format!("{basis}&{scope}&fremdesFeld=1"))
                .await
                .0,
            StatusCode::BAD_REQUEST,
            "deny_unknown_fields bleibt wirksam"
        );
        assert_eq!(
            probe
                .ruf(
                    "GET",
                    &format!("{basis}&aufrufer=router-b&analyse_auftrag=1")
                )
                .await
                .0,
            StatusCode::CONFLICT,
            "teilweiser Schein wird nicht durchgereicht"
        );
        let fremd = probe.anmelden(&state.token, "router-fremd").await;
        assert_eq!(
            probe
                .ruf(
                    "GET",
                    &format!(
                        "{basis}&aufrufer=router-b&analyse_auftrag=1&analyse_schluessel={fremd}"
                    )
                )
                .await
                .0,
            StatusCode::CONFLICT
        );
        let falsch_token = basis.replace(&state.token, "falsch");
        assert_eq!(
            probe.ruf("GET", &format!("{falsch_token}&{scope}")).await.0,
            StatusCode::NOT_FOUND
        );
        assert_eq!(
            probe
                .ruf(
                    "POST",
                    &format!("/analyse-abbruch?token={}&{scope}", state.token)
                )
                .await
                .0,
            StatusCode::OK
        );
        assert_eq!(
            probe.ruf("GET", &format!("{basis}&{scope}")).await.0,
            StatusCode::CONFLICT,
            "Abbruch vor GET bleibt wirksam"
        );
    }

    #[tokio::test]
    async fn abbruch_vor_get_startet_keine_arbeit_und_braucht_den_eigenen_schein() {
        let buch = Arc::new(Auftragsbuch::default());
        let a = ("mcp-a".into(), 1);
        let b = ("mcp-b".into(), 1);
        let sa = buch.anmelden(a.clone(), Instant::now()).unwrap();
        let sb = buch.anmelden(b.clone(), Instant::now()).unwrap();
        assert!(
            buch.abbrechen(&a, &sb, false).is_err(),
            "fremder Schein stoppt nichts"
        );
        assert_eq!(buch.abbrechen(&a, &sa, false), Ok(0));
        assert!(
            buch.eintreten(a, &sa).is_err(),
            "spaeter GET bleibt abgebrochen"
        );
        let tat = AtomicBool::new(false);
        buch.eintreten(b, &sb)
            .unwrap()
            .fuehren(async { tat.store(true, Ordering::SeqCst) })
            .await
            .unwrap();
        assert!(
            tat.load(Ordering::SeqCst),
            "andere Sitzung laeuft wirklich weiter"
        );
    }

    #[tokio::test]
    async fn abbruch_zwischen_zulassung_und_poll_verwirft_nur_die_eigene_zukunft() {
        let buch = Arc::new(Auftragsbuch::default());
        let a = ("mcp-a".into(), 2);
        let sa = buch.anmelden(a.clone(), Instant::now()).unwrap();
        let wache = buch.eintreten(a.clone(), &sa).unwrap();
        buch.abbrechen(&a, &sa, false).unwrap();
        let tat = AtomicBool::new(false);
        assert!(
            wache
                .fuehren(async { tat.store(true, Ordering::SeqCst) })
                .await
                .is_err()
        );
        assert!(
            !tat.load(Ordering::SeqCst),
            "Cancel vor erstem Poll gewinnt"
        );
        assert_eq!(buch.liste()[&a].aktive, 0);
        buch.abbrechen(&a, &sa, true).unwrap();
        assert!(buch.liste().is_empty());
        assert!(
            buch.eintreten(a, &sa).is_err(),
            "fehlender Schein startet nie neu"
        );
    }

    #[test]
    fn register_bleibt_begrenzt_und_verdraengt_keine_aktive_haltung() {
        let buch = Arc::new(Auftragsbuch::default());
        let jetzt = Instant::now();
        let a = ("mcp-a".into(), 1);
        let sa = buch.anmelden(a.clone(), jetzt).unwrap();
        let wache = buch.eintreten(a.clone(), &sa).unwrap();
        for n in 2..=PLAETZE as u64 {
            buch.anmelden(("mcp-a".into(), n), jetzt).unwrap();
        }
        assert!(buch.anmelden(("mcp-b".into(), 1), jetzt).is_err());
        buch.anmelden(("mcp-b".into(), 1), jetzt + LEER_FRIST)
            .unwrap();
        assert_eq!(
            buch.liste().len(),
            2,
            "nur aktive Haltung und neuer Auftrag"
        );
        assert!(buch.liste().contains_key(&a));
        drop(wache);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn zwei_scheine_teilen_echten_broker_produzenten_und_cancel_loest_nur_einen() {
        use crate::ressourcen::broker::{Erzeugt, Laufzeitbroker};
        use crate::ressourcen::{
            Bedarf, Jobklasse, Quellschluessel, Ressourcenart, Ressourcenschluessel,
        };
        let broker = Laufzeitbroker::speicherschonend();
        let buch = Arc::new(Auftragsbuch::default());
        let a = ("mcp-a".into(), 1);
        let b = ("mcp-b".into(), 1);
        let sa = buch.anmelden(a.clone(), Instant::now()).unwrap();
        let sb = buch.anmelden(b.clone(), Instant::now()).unwrap();
        let frei = Arc::new(AtomicBool::new(false));
        let produzent_abgebrochen = Arc::new(AtomicBool::new(false));
        let bedarf = || Bedarf {
            klasse: Jobklasse::Analyse,
            cpu_einheiten: 1,
            io_einheiten: 1,
            bytes_spitze: 1024,
            bytes_ergebnis_max: 32,
            ergebnis: Some(Ressourcenschluessel {
                quelle: Quellschluessel {
                    algorithmus: "test".into(),
                    fingerprint: "gemeinsam".into(),
                    decoder_revision: 1,
                },
                art: Ressourcenart::Analyse,
                verfahrens_revision: 1,
                parameter_digest: 1,
            }),
            absicht: None,
        };
        let erster = {
            let wache = buch.eintreten(a.clone(), &sa).unwrap();
            let broker = broker.clone();
            let frei = frei.clone();
            let abgebrochen = produzent_abgebrochen.clone();
            let bedarf = bedarf();
            tokio::spawn(async move {
                wache
                    .fuehren(broker.anfordern(bedarf, move |schein| {
                        let ende = Instant::now() + Duration::from_secs(10);
                        while !frei.load(Ordering::Acquire) && Instant::now() < ende {
                            if schein.soll_abbrechen() {
                                abgebrochen.store(true, Ordering::Release);
                                return Err("Produzent abgebrochen".to_string());
                            }
                            std::thread::sleep(Duration::from_millis(1));
                        }
                        if !frei.load(Ordering::Acquire) {
                            return Err("Testfreigabe fehlt".into());
                        }
                        Ok::<_, String>(Erzeugt::neu(vec![7_u8; 32], 32))
                    }))
                    .await
            })
        };
        tokio::time::timeout(Duration::from_secs(5), async {
            while broker.bilanz().worker_cachebar_gestartet != 1 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        let zweiter = {
            let wache = buch.eintreten(b, &sb).unwrap();
            let broker = broker.clone();
            let bedarf = bedarf();
            tokio::spawn(async move {
                wache
                    .fuehren(broker.anfordern(bedarf, move |_| {
                        Err::<Erzeugt<Vec<u8>>, String>("Unerlaubter zweiter Produzent".into())
                    }))
                    .await
            })
        };
        tokio::time::timeout(Duration::from_secs(5), async {
            while broker.bilanz().offene_anfragen != 2 {
                tokio::task::yield_now().await;
            }
        })
        .await
        .unwrap();
        assert_eq!(buch.abbrechen(&a, &sa, false), Ok(1));
        assert!(erster.await.unwrap().is_err());
        assert_eq!(
            broker.bilanz().offene_anfragen,
            1,
            "nur eigener Verbraucher faellt"
        );
        assert!(!produzent_abgebrochen.load(Ordering::Acquire));
        frei.store(true, Ordering::Release);
        assert_eq!(
            zweiter.await.unwrap().unwrap().unwrap().as_slice(),
            &[7_u8; 32]
        );
        assert_eq!(broker.bilanz().worker_cachebar_gestartet, 1);
        assert_eq!(broker.bilanz().offene_anfragen, 0);
    }
}
