//! Der Dateidienst: Er liefert die Oberfläche und fertige Audiodateien von der Platte aus, nur lesend.
//!
//! Welche Datei ein Pfad meint und welche Bytes davon hinausgehen, sagen die `regeln`; hier wird gelesen und geantwortet.

mod regeln;

use std::collections::BTreeMap;
use std::fs::File;
use std::io::{self, Read, Seek, SeekFrom};
use std::path::{Path, PathBuf};
use std::pin::Pin;
use std::sync::{Arc, OnceLock};
use std::task::{Context, Poll, ready};

use axum::Router;
use axum::body::{Body, Bytes, HttpBody};
use axum::extract::{Request, State};
use axum::handler::Handler;
use axum::http::request::Parts;
use axum::http::{HeaderValue, Method, StatusCode, header};
use axum::response::{IntoResponse, Response};
use http_body::{Frame, SizeHint};
use tokio::task::{JoinHandle, spawn_blocking};
use tracing::error;

use regeln::Ausschnitt;

/// So viel geht auf einmal hinaus. Jede Datei der Oberfläche passt hinein; eine lange Aufnahme kommt in Stücken dieser Länge.
const STUECK: u64 = 1024 * 1024;

/// Heißt nicht „nicht speichern“, sondern „vor jeder Benutzung nachfragen“: Der Browser behält die Datei und schickt ihre Marke
/// mit; ist sie unverändert, kommt ein 304 ohne Inhalt. So zeigt die Oberfläche immer, was auf der Platte liegt.
const NACHFRAGEN: &str = "no-cache";

/// Unter einer festen Adresse ändert sich nie etwas: ein Jahr ohne Rückfrage.
const FUER_IMMER: &str = "public, max-age=31536000, immutable";

struct Quelle {
    wurzel: PathBuf,
    paket: Option<&'static Paket>,
}

/// Jede Datei unter `wurzel`; aus einem Paket haben Skripte und Stile dazu ihre feste Adresse.
pub(super) fn oberflaeche(wurzel: PathBuf) -> Router {
    let quelle = Quelle {
        wurzel,
        paket: paket(),
    };
    // Als Dienst und nicht als Handler: Ein `HEAD` nach einer unbekannten Datei bekommt so dieselben Kopfzeilen wie ein `GET`.
    Router::new().fallback_service(ausliefern.with_state(Arc::new(quelle)))
}

async fn ausliefern(State(quelle): State<Arc<Quelle>>, anfrage: Request) -> Response {
    let (teile, _) = anfrage.into_parts();
    let mut haltbar = NACHFRAGEN;
    let mut antwort = if matches!(teile.method, Method::GET | Method::HEAD) {
        let pfad = teile.uri.path().to_owned();
        let abdruck = quelle.paket.and_then(|p| p.abdruck(&pfad));
        let verlangt = teile.uri.query().and_then(|f| f.strip_prefix(FASSUNG));
        match quelle.paket.and(verlangt) {
            Some(fassung) if abdruck != Some(fassung) => StatusCode::NOT_FOUND.into_response(),
            fest => {
                if fest.is_some() {
                    haltbar = FUER_IMMER;
                }
                let finde = move || regeln::datei_unter(&quelle.wurzel, &pfad);
                datei(teile, abdruck, finde).await
            }
        }
    } else {
        (
            StatusCode::METHOD_NOT_ALLOWED,
            [(header::ALLOW, "GET,HEAD")],
        )
            .into_response()
    };
    // Was es nicht gibt, merkt sich niemand für ein Jahr.
    if antwort.status().as_u16() >= 400 {
        haltbar = NACHFRAGEN;
    }
    let haltbar = HeaderValue::from_static(haltbar);
    antwort.headers_mut().insert(header::CACHE_CONTROL, haltbar);
    antwort
}

/// Antwortet auf `GET` oder `HEAD` mit der Datei, die `finde` nennt: ganz, als Ausschnitt oder mit „unverändert“. Ob ihr Pfad
/// erlaubt ist, prüft `finde`. Kennt das Paket ihren Abdruck, ist er ihre Marke; sonst entscheiden Länge und Änderungszeit.
pub(super) async fn datei(
    anfrage: Parts,
    abdruck: Option<&'static str>,
    finde: impl FnOnce() -> io::Result<PathBuf> + Send + 'static,
) -> Response {
    let fertig = spawn_blocking(move || antworte(&finde()?, abdruck, &anfrage)).await;
    match fertig.unwrap_or_else(|e| Err(io::Error::other(e))) {
        Ok(antwort) => antwort,
        Err(e) if regeln::gibt_es_nicht(&e) => StatusCode::NOT_FOUND.into_response(),
        Err(e) => {
            error!(fehler = %e, "Datei nicht lesbar");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

fn antworte(weg: &Path, abdruck: Option<&'static str>, anfrage: &Parts) -> io::Result<Response> {
    let sagt = |name| anfrage.headers.get(name).and_then(|w| w.to_str().ok());
    let (mut datei, fassung) = regeln::oeffne(weg, abdruck)?;
    let (marke, datum) = (fassung.marke(), fassung.datum());
    if fassung.schon_da(sagt(header::IF_NONE_MATCH), sagt(header::IF_MODIFIED_SINCE)) {
        let kopf = [(header::ETAG, marke), (header::LAST_MODIFIED, datum)];
        return Ok((StatusCode::NOT_MODIFIED, kopf).into_response());
    }
    let kopf = [
        (header::CONTENT_TYPE, regeln::art(weg).to_owned()),
        (header::ACCEPT_RANGES, "bytes".to_owned()),
        (header::LAST_MODIFIED, datum),
        (header::ETAG, marke),
    ];
    let alles = fassung.laenge;
    let (status, von, laenge, bereich) =
        match fassung.ausschnitt(sagt(header::RANGE), sagt(header::IF_RANGE)) {
            Ausschnitt::Ganz => (StatusCode::OK, 0, alles, None),
            Ausschnitt::Teil { von, bis } => {
                let bereich = [(header::CONTENT_RANGE, format!("bytes {von}-{bis}/{alles}"))];
                (
                    StatusCode::PARTIAL_CONTENT,
                    von,
                    bis - von + 1,
                    Some(bereich),
                )
            }
            Ausschnitt::Unmoeglich => {
                let bereich = [(header::CONTENT_RANGE, format!("bytes */{alles}"))];
                return Ok((StatusCode::RANGE_NOT_SATISFIABLE, kopf, bereich, ()).into_response());
            }
        };
    let rumpf = if anfrage.method == Method::HEAD {
        Body::empty()
    } else {
        datei.seek(SeekFrom::Start(von))?;
        if laenge <= STUECK {
            Body::from(lies(datei, laenge)?.1)
        } else {
            Body::new(Strom::neu(datei, laenge))
        }
    };
    let laenge = [(header::CONTENT_LENGTH, laenge)];
    Ok((status, kopf, bereich, laenge, rumpf).into_response())
}

/// Die nächsten `laenge` Bytes.
fn lies(mut datei: File, laenge: u64) -> io::Result<(File, Vec<u8>)> {
    let mut bytes = vec![0; usize::try_from(laenge).map_err(io::Error::other)?];
    datei.read_exact(&mut bytes)?;
    Ok((datei, bytes))
}

/// Eine lange Datei auf dem Weg hinaus. Das nächste Stück liegt schon bereit, während eines gesendet wird; mehr als diese zwei
/// sind nie im Speicher.
struct Strom {
    stueck: JoinHandle<io::Result<(File, Vec<u8>)>>,
    /// Was noch hinausgeht, das bereitliegende Stück mitgezählt.
    rest: u64,
}

impl Strom {
    fn neu(datei: File, rest: u64) -> Self {
        Self {
            stueck: spawn_blocking(move || lies(datei, rest.min(STUECK))),
            rest,
        }
    }
}

impl HttpBody for Strom {
    type Data = Bytes;
    type Error = io::Error;

    fn poll_frame(
        mut self: Pin<&mut Self>,
        cx: &mut Context<'_>,
    ) -> Poll<Option<io::Result<Frame<Bytes>>>> {
        if self.rest == 0 {
            return Poll::Ready(None);
        }
        let gelesen = ready!(Pin::new(&mut self.stueck).poll(cx));
        match gelesen.unwrap_or_else(|e| Err(io::Error::other(e))) {
            Ok((datei, bytes)) => {
                self.rest -= bytes.len() as u64;
                if self.rest > 0 {
                    *self = Self::neu(datei, self.rest);
                }
                Poll::Ready(Some(Ok(Frame::data(bytes.into()))))
            }
            Err(e) => {
                self.rest = 0;
                Poll::Ready(Some(Err(e)))
            }
        }
    }

    fn is_end_stream(&self) -> bool {
        self.rest == 0
    }

    fn size_hint(&self) -> SizeHint {
        SizeHint::with_exact(self.rest)
    }
}

// ── Die feste Adresse je Datei ──────────────────────────────────────────

/// So hängt der Abdruck an einer Adresse: `/js/index.js?f=0123456789abcdef`.
const FASSUNG: &str = "f=";

/// Was das Manifest eines versiegelten Pakets über seine Skripte und Stile sagt.
///
/// Jede Datei hat ihren eigenen Abdruck. Nach einem neuen Paket lädt der Browser darum nur, was sich geändert hat, und behält
/// vom Rest auch, was er schon übersetzt hat.
pub(super) struct Paket {
    /// `js/index.js` → die ersten 16 Ziffern seiner Prüfsumme.
    abdruecke: BTreeMap<String, String>,
    /// Sagt dem Browser zu jedem Skript die feste Adresse. So findet er sie auch für das, was die Skripte einander nachladen.
    importkarte: String,
}

/// Das Paket, aus dem die Engine läuft. Aus dem Quellbaum gibt es keins: Dort gilt immer, was gerade auf der Platte liegt.
pub(super) fn paket() -> Option<&'static Paket> {
    static EINMAL: OnceLock<Option<Paket>> = OnceLock::new();
    EINMAL
        .get_or_init(|| Paket::aus(&super::manifest_der_oberflaeche()?))
        .as_ref()
}

impl Paket {
    fn aus(manifest: &serde_json::Value) -> Option<Self> {
        let mut abdruecke = BTreeMap::new();
        for datei in manifest.get("ui")?.as_array()? {
            let teil = |name| datei.get(name)?.as_str();
            let name = teil("path")?.strip_prefix("ui/")?;
            let abdruck = teil("sha256")?.get(..16)?.to_ascii_lowercase();
            // Der Name steht gleich in einer Seite; was dort etwas anderes hieße, bleibt bei seiner gewöhnlichen Adresse.
            let schlicht = |b: u8| b.is_ascii_alphanumeric() || b"-_./".contains(&b);
            if (name.starts_with("js/") || name.starts_with("css/")) && name.bytes().all(schlicht) {
                abdruck
                    .bytes()
                    .all(|b| b.is_ascii_hexdigit())
                    .then_some(())?;
                abdruecke.insert(name.to_owned(), abdruck);
            }
        }
        let importe: BTreeMap<_, _> = abdruecke
            .iter()
            .filter(|(name, _)| name.starts_with("js/"))
            .map(|(name, a)| (format!("/{name}"), format!("/{name}?{FASSUNG}{a}")))
            .collect();
        let importkarte = serde_json::json!({ "imports": importe }).to_string();
        (!abdruecke.is_empty()).then_some(Self {
            abdruecke,
            importkarte,
        })
    }

    /// Der Abdruck eines Skripts oder Stils, mit oder ohne Schrägstrich davor genannt.
    fn abdruck(&self, pfad: &str) -> Option<&str> {
        let name = pfad.strip_prefix('/').unwrap_or(pfad);
        self.abdruecke.get(name).map(String::as_str)
    }
}

/// Hängt an jedes Skript und jeden Stil, den eine Seite nennt, den Abdruck und setzt die Importkarte vor ihr erstes Modul.
pub(super) fn mit_festen_adressen(seite: String, paket: Option<&Paket>) -> String {
    let Some(paket) = paket else { return seite };
    let mut aus = String::with_capacity(seite.len() * 2);
    for (i, teil) in seite.split('"').enumerate() {
        if i > 0 {
            aus.push('"');
        }
        let genannt = aus.ends_with("href=\"") || aus.ends_with("src=\"");
        aus.push_str(teil);
        if let Some(abdruck) = paket.abdruck(teil).filter(|_| genannt) {
            aus.extend(["?", FASSUNG, abdruck]);
        }
    }
    let (nonce, karte) = (super::NONCE_PLATZHALTER, &paket.importkarte);
    let einstieg = "<script type=\"module\" ";
    let davor = format!(r#"<script type="importmap" nonce="{nonce}">{karte}</script>{einstieg}"#);
    aus.replacen(einstieg, &davor, 1)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testordner::Testordner;

    /// Ein Paket, das `js/index.js` mit dem Abdruck `0123456789abcdef` führt.
    fn paket_mit(dateien: &[(&str, &str)]) -> &'static Paket {
        let ui: Vec<_> = dateien
            .iter()
            .map(|(pfad, summe)| serde_json::json!({ "path": pfad, "sha256": summe }))
            .collect();
        let paket = Paket::aus(&serde_json::json!({ "ui": ui })).expect("Paket");
        Box::leak(Box::new(paket))
    }

    fn kleines_paket() -> &'static Paket {
        paket_mit(&[("ui/js/index.js", "0123456789ABCDEF0011")])
    }

    fn anfrage(methode: &str, pfad: &str, kopf: &[(&str, &str)]) -> Request {
        let mut anfrage = Request::builder().method(methode).uri(pfad);
        for (name, wert) in kopf {
            anfrage = anfrage.header(*name, *wert);
        }
        anfrage.body(Body::empty()).unwrap()
    }

    fn quelle(ordner: &Testordner, paket: Option<&'static Paket>) -> State<Arc<Quelle>> {
        let wurzel = ordner.join("ui");
        std::fs::create_dir_all(wurzel.join("js")).unwrap();
        std::fs::write(wurzel.join("js/index.js"), "0123456789").unwrap();
        std::fs::write(ordner.join("geheim.txt"), "token").unwrap();
        State(Arc::new(Quelle { wurzel, paket }))
    }

    /// Status, Kopfzeilen in ihrer Folge und der Rumpf.
    async fn frage(
        quelle: &State<Arc<Quelle>>,
        methode: &str,
        pfad: &str,
        kopf: &[(&str, &str)],
    ) -> (u16, Vec<(String, String)>, Vec<u8>) {
        let antwort = ausliefern(quelle.clone(), anfrage(methode, pfad, kopf)).await;
        let (teile, rumpf) = antwort.into_parts();
        let kopf = teile
            .headers
            .iter()
            .map(|(name, wert)| (name.to_string(), wert.to_str().unwrap().to_string()))
            .collect();
        let bytes = axum::body::to_bytes(rumpf, usize::MAX).await.unwrap();
        (teile.status.as_u16(), kopf, bytes.to_vec())
    }

    fn namen(kopf: &[(String, String)]) -> Vec<&str> {
        kopf.iter().map(|(name, _)| name.as_str()).collect()
    }

    fn wert<'a>(kopf: &'a [(String, String)], name: &str) -> &'a str {
        kopf.iter()
            .find(|(n, _)| n == name)
            .map_or("", |(_, wert)| wert)
    }

    #[tokio::test]
    async fn eine_datei_kommt_mit_ihren_kopfzeilen() {
        let ordner = Testordner::neu("dienst-datei");
        let quelle = quelle(&ordner, None);
        let (status, kopf, rumpf) = frage(&quelle, "GET", "/js/index.js", &[]).await;
        assert_eq!((status, rumpf.as_slice()), (200, &b"0123456789"[..]));
        assert_eq!(
            namen(&kopf),
            [
                "content-type",
                "accept-ranges",
                "last-modified",
                "etag",
                "content-length",
                "cache-control"
            ]
        );
        assert_eq!(wert(&kopf, "content-type"), "text/javascript");
        assert_eq!(wert(&kopf, "content-length"), "10");
        assert_eq!(wert(&kopf, "cache-control"), "no-cache");

        let (status, nur_kopf, rumpf) = frage(&quelle, "HEAD", "/js/index.js", &[]).await;
        assert_eq!((status, rumpf.len()), (200, 0));
        assert_eq!(nur_kopf, kopf);

        let marke = [("if-none-match", wert(&kopf, "etag"))];
        let (status, unveraendert, rumpf) = frage(&quelle, "GET", "/js/index.js", &marke).await;
        assert_eq!((status, rumpf.len()), (304, 0));
        assert_eq!(
            namen(&unveraendert),
            ["etag", "last-modified", "cache-control"]
        );
    }

    #[tokio::test]
    async fn ein_ausschnitt_nennt_was_er_ist() {
        let ordner = Testordner::neu("dienst-ausschnitt");
        let quelle = quelle(&ordner, None);
        for methode in ["GET", "HEAD"] {
            let bereich = [("range", "bytes=2-4")];
            let (status, kopf, rumpf) = frage(&quelle, methode, "/js/index.js", &bereich).await;
            assert_eq!(status, 206);
            assert_eq!(wert(&kopf, "content-range"), "bytes 2-4/10");
            assert_eq!(wert(&kopf, "content-length"), "3");
            let erwartet: &[u8] = if methode == "GET" { b"234" } else { b"" };
            assert_eq!(rumpf, erwartet);
        }
        let bereich = [("range", "bytes=10-")];
        let (status, kopf, rumpf) = frage(&quelle, "GET", "/js/index.js", &bereich).await;
        assert_eq!((status, rumpf.len()), (416, 0));
        assert_eq!(wert(&kopf, "content-range"), "bytes */10");
        assert_eq!(
            namen(&kopf)[..5],
            [
                "content-type",
                "accept-ranges",
                "last-modified",
                "etag",
                "content-range"
            ]
        );
    }

    /// Ein Ausbruch sieht aus wie ein Name, den es nicht gibt. Die ganze Liste der Versuche steht bei den `regeln`.
    #[tokio::test]
    async fn was_es_nicht_gibt_und_was_nicht_hinausdarf_sieht_gleich_aus() {
        let ordner = Testordner::neu("dienst-ausbruch-draht");
        let quelle = quelle(&ordner, Some(kleines_paket()));
        assert!(ordner.join("ui/../geheim.txt").is_file());
        let unbekannt = frage(&quelle, "GET", "/js/fehlt.js", &[]).await;
        assert_eq!(unbekannt.0, 404);
        assert_eq!(namen(&unbekannt.1), ["cache-control"]);
        for pfad in [
            "/../geheim.txt",
            "/%2e%2e/geheim.txt",
            "/%252e%252e/geheim.txt",
            "/..%5cgeheim.txt",
            "/C:/Windows/win.ini",
            "/js/index.js%00",
            "/js/index.js::$DATA",
            "/con",
            "/js",
            "/../geheim.txt?f=0123456789abcdef",
            "/js/%2e%2e/%2e%2e/geheim.txt?f=0123456789abcdef",
        ] {
            assert_eq!(frage(&quelle, "GET", pfad, &[]).await, unbekannt, "{pfad}");
        }
        let (status, kopf, _) = frage(&quelle, "POST", "/js/index.js", &[]).await;
        assert_eq!(
            (status, namen(&kopf)),
            (405, vec!["allow", "cache-control"])
        );
    }

    #[tokio::test]
    async fn die_feste_adresse_gilt_nur_fuer_ihre_fassung() {
        let ordner = Testordner::neu("dienst-fest");
        let paket = quelle(&ordner, Some(kleines_paket()));
        let fest = "/js/index.js?f=0123456789abcdef";
        let (status, kopf, rumpf) = frage(&paket, "GET", fest, &[]).await;
        assert_eq!((status, rumpf.len()), (200, 10));
        assert_eq!(
            wert(&kopf, "cache-control"),
            "public, max-age=31536000, immutable"
        );
        // Unter der gewöhnlichen Adresse fragt der Browser nach, und der Abdruck beantwortet es: Dieselbe Datei aus einem anderen
        // Paket ist für ihn dieselbe, auch mit neuer Änderungszeit.
        let (_, kopf, _) = frage(&paket, "GET", "/js/index.js", &[]).await;
        assert_eq!(wert(&kopf, "cache-control"), "no-cache");
        assert_eq!(wert(&kopf, "etag"), "\"0123456789abcdef\"");
        std::fs::write(ordner.join("ui/js/index.js"), "0123456789").unwrap();
        let marke = [("if-none-match", wert(&kopf, "etag"))];
        let (status, kopf, _) = frage(&paket, "GET", "/js/index.js", &marke).await;
        assert_eq!((status, wert(&kopf, "cache-control")), (304, "no-cache"));

        for pfad in [
            "/js/index.js?f=fedcba9876543210",
            "/js/index.js?f=",
            "/js/index%2Ejs?f=0123456789abcdef",
            "/js/fehlt.js?f=0123456789abcdef",
            "/index.html?f=0123456789abcdef",
        ] {
            let (status, kopf, _) = frage(&paket, "GET", pfad, &[]).await;
            assert_eq!(
                (status, wert(&kopf, "cache-control")),
                (404, "no-cache"),
                "{pfad}"
            );
        }
        // Eine andere Frage hinter der Adresse ist keine Fassung, und aus dem Quellbaum gibt es keine: Dort gilt die Platte.
        let quellbaum = quelle(&ordner, None);
        for (woher, pfad) in [(&paket, "/js/index.js?pruefung=1"), (&quellbaum, fest)] {
            let (status, kopf, _) = frage(woher, "GET", pfad, &[]).await;
            assert_eq!((status, wert(&kopf, "cache-control")), (200, "no-cache"));
        }
    }

    #[test]
    fn das_manifest_gibt_jeder_datei_ihren_abdruck() {
        let paket = paket_mit(&[
            ("ui/js/index.js", "0123456789ABCDEF0011"),
            ("ui/js/glut/uhr.js", "aaaaaaaaaaaaaaaabbbb"),
            ("ui/css/index.css", "bbbbbbbbbbbbbbbbcccc"),
            ("ui/js/mit \"leer.js", "ccccccccccccccccdddd"),
            ("ui/index.html", "ddddddddddddddddeeee"),
        ]);
        assert_eq!(paket.abdruck("/js/index.js"), Some("0123456789abcdef"));
        assert_eq!(paket.abdruck("css/index.css"), Some("bbbbbbbbbbbbbbbb"));
        // Eine Seite trägt das Sitzungstoken und bekommt nie eine feste Adresse; ein Name, der die Karte zerrisse, auch nicht.
        for ohne in ["/index.html", "/js/mit \"leer.js", "/", ""] {
            assert_eq!(paket.abdruck(ohne), None, "{ohne}");
        }
        assert_eq!(
            paket.importkarte,
            concat!(
                r#"{"imports":{"/js/glut/uhr.js":"/js/glut/uhr.js?f=aaaaaaaaaaaaaaaa","#,
                r#""/js/index.js":"/js/index.js?f=0123456789abcdef"}}"#
            )
        );
        // Ein Manifest, dem etwas fehlt, gibt kein halbes Paket, sondern keins.
        for ohne in [
            serde_json::json!({}),
            serde_json::json!({ "ui": [] }),
            serde_json::json!({ "ui": [{ "path": "ui/js/index.js" }] }),
            serde_json::json!({ "ui": [{ "path": "ui/js/index.js", "sha256": "kurz" }] }),
            serde_json::json!({ "ui": [{ "path": "ui/js/index.js", "sha256": "keine Prüfsumme" }] }),
        ] {
            assert!(Paket::aus(&ohne).is_none(), "{ohne}");
        }
    }

    #[test]
    fn eine_seite_aus_dem_paket_nennt_feste_adressen() {
        let seite = concat!(
            r#"<link rel="stylesheet" href="css/index.css"><a href="./#pult">"Pult"</a>"#,
            r#"<script type="module" src="js/index.js"></script>"#,
            r#"<script type="module" src="/js/index.js"></script><p title="js/index.js">"#
        );
        assert_eq!(mit_festen_adressen(seite.to_string(), None), seite);
        let paket = paket_mit(&[
            ("ui/js/index.js", "0123456789abcdef"),
            ("ui/css/index.css", "bbbbbbbbbbbbbbbb"),
        ]);
        let nonce = super::super::NONCE_PLATZHALTER;
        let karte = r#"{"imports":{"/js/index.js":"/js/index.js?f=0123456789abcdef"}}"#;
        assert_eq!(
            mit_festen_adressen(seite.to_string(), Some(paket)),
            [
                r#"<link rel="stylesheet" href="css/index.css?f=bbbbbbbbbbbbbbbb"><a href="./#pult">"Pult"</a>"#,
                &format!(r#"<script type="importmap" nonce="{nonce}">{karte}</script>"#),
                r#"<script type="module" src="js/index.js?f=0123456789abcdef"></script>"#,
                r#"<script type="module" src="/js/index.js?f=0123456789abcdef"></script><p title="js/index.js">"#,
            ]
            .concat()
        );
    }

    /// Länger als ein Stück: Die Bytes kommen vollständig und in ihrer Folge, auch mitten aus der Datei.
    #[tokio::test]
    async fn eine_lange_datei_kommt_in_stuecken_und_ganz() {
        let ordner = Testordner::neu("dienst-lang");
        let lang: Vec<u8> = (0..STUECK as u32 * 2 + 777)
            .map(|i| (i.wrapping_mul(2_654_435_761) >> 24) as u8)
            .collect();
        let weg = ordner.join("lang.wav");
        std::fs::write(&weg, &lang).unwrap();
        for (kopf, erwartet) in [
            (None, &lang[..]),
            (Some("bytes=5-"), &lang[5..]),
            (Some("bytes=1000000-2000000"), &lang[1_000_000..=2_000_000]),
        ] {
            let kopf: Vec<_> = kopf.map(|b| ("range", b)).into_iter().collect();
            let (teile, _) = anfrage("GET", "/", &kopf).into_parts();
            let weg = weg.clone();
            let antwort = datei(teile, None, move || Ok(weg)).await;
            assert_eq!(antwort.headers()["content-type"], "audio/wav");
            let laenge = erwartet.len().to_string();
            assert_eq!(antwort.headers()["content-length"], laenge.as_str());
            let bytes = axum::body::to_bytes(antwort.into_body(), usize::MAX)
                .await
                .unwrap();
            assert!(bytes == erwartet, "{kopf:?}");
        }
    }

    /// Wird eine Datei unterwegs kürzer, bricht die Antwort ab.
    #[tokio::test]
    async fn eine_gekuerzte_datei_ist_ein_fehler_und_kein_warten() {
        let ordner = Testordner::neu("dienst-kurz");
        let weg = ordner.join("kurz.wav");
        std::fs::write(&weg, vec![7u8; STUECK as usize + 10]).unwrap();
        let ganz = Strom::neu(File::open(&weg).unwrap(), STUECK + 10);
        assert!(
            axum::body::to_bytes(Body::new(ganz), usize::MAX)
                .await
                .is_ok()
        );
        let zu_viel = Strom::neu(File::open(&weg).unwrap(), STUECK + 11);
        assert!(
            axum::body::to_bytes(Body::new(zu_viel), usize::MAX)
                .await
                .is_err()
        );
    }
}
