//! Der HTTP-Weg zur Engine und die Sitzungsmarke dazu.
//!
//! Eine blockierende Anfrage an `127.0.0.1` mit `Connection: close` — keine
//! Bibliothek. Dazu die Marke (das Sitzungstoken der Engine), die dieser Weg
//! und der Live-Draht ([`crate::ws`]) gemeinsam führen.
//!
//! Die Marke wird träge geholt.
//!
//! - Die Marke wird erst gebraucht, wenn ein Werkzeug ruft.

use std::io::{Read, Write};
use std::net::{TcpStream, ToSocketAddrs};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::Value;

use crate::schloss;

#[derive(Debug, Clone, Default)]
pub struct Antwort {
    pub status: u16,
    pub rumpf: String,
    /// Der Kopf `x-hades-revision` — die Revision, auf die ein `PUT` sich bindet.
    /// Sie ist ein Hash über den Dateiinhalt und nicht das `editRevision` im
    /// Dokument; die beiden zu verwechseln hiesse, mit einer Zahl zu schreiben, die die
    /// Engine nicht prüft.
    pub revision: Option<String>,
    /// Der Kopf `x-hades-edit-revision`: welchen Moment des Projekts die Antwort zeigt. Nur zum Nennen, nie zum Schreiben.
    pub nummer: Option<u64>,
}

impl Antwort {
    /// Der Rumpf als JSON — oder als Zeichenkette, wenn es keines ist
    /// (die Engine antwortet auf Fehler mit einem nackten Satz).
    pub fn wert(&self) -> Value {
        serde_json::from_str(&self.rumpf).unwrap_or_else(|_| Value::String(self.rumpf.clone()))
    }
}

/// Beide tragen einen ganzen deutschen Satz: Der Ort, der den Fehler
/// erkennt, weiss am besten, was er gesehen hat.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum MotorFehler {
    /// Keine Verbindung oder keine lesbare Antwort: Die Engine läuft unter
    /// dieser Adresse nicht (mehr).
    Weg(String),
    /// Die Engine antwortet, nimmt die Marke aber nicht an — auch nicht nach
    /// dem Neuholen.
    Marke(String),
}

pub type MotorErgebnis = Result<Antwort, MotorFehler>;

/// Der Draht zur Engine. Als Merkmal, damit die Tests messen können, was der
/// Adapter tut, ohne eine Engine zu starten — und damit es genau eine Stelle
/// gibt, an der HTTP vorkommt.
pub trait Motor: Send + Sync {
    fn hole(&self, pfad: &str) -> MotorErgebnis;
    fn setze(&self, pfad: &str, rumpf: &str) -> MotorErgebnis;
    /// `GET`, dessen Antwort Bytes bleiben (`HWF1`, `HWP1`, `HWS1`, `HSG1`).
    /// Die Vorgabe geht über den Textweg — genug für eine Puppe, die Text
    /// antwortet; der echte Draht überschreibt sie.
    fn hole_bytes(&self, pfad: &str) -> Result<crate::klangdaten::Rohantwort, MotorFehler> {
        self.hole(pfad)
            .map(|antwort| crate::klangdaten::Rohantwort {
                status: antwort.status,
                bytes: antwort.rumpf.into_bytes(),
            })
    }
    /// `POST` ohne Rumpf: Die Routen, die etwas anlegen oder umstellen, lesen
    /// alles aus der Abfrage. Ein Draht, der das nicht kann, sagt es.
    fn sende_post(&self, pfad: &str) -> Result<crate::klangdaten::Rohantwort, MotorFehler> {
        Err(MotorFehler::Weg(format!(
            "Dieser Draht zur Engine kann kein POST ({pfad})."
        )))
    }
    /// `POST` mit JSON-Rumpf — für Routen, die eine Zuordnung anlegen. Dieselbe
    /// Markenbehandlung wie `PUT`; ein Draht, der es nicht kann, sagt es.
    fn sende_post_rumpf(&self, pfad: &str, _rumpf: &str) -> MotorErgebnis {
        Err(MotorFehler::Weg(format!(
            "Dieser Draht zur Engine kann kein POST mit Rumpf ({pfad})."
        )))
    }
}

/// Prozentkodierung für alles, was nicht unreserviert ist (RFC 3986).
///
/// Projektnamen dürfen Leerzeichen tragen; unkodiert zerbräche daran die
/// Anfragezeile.
pub fn url_kodieren(text: &str) -> String {
    let mut fertig = String::with_capacity(text.len());
    for b in text.bytes() {
        if b.is_ascii_alphanumeric() || matches!(b, b'-' | b'_' | b'.' | b'~') {
            fertig.push(char::from(b));
        } else {
            fertig.push_str(&format!("%{b:02X}"));
        }
    }
    fertig
}

/// Jedes Schreiben an einem Projekt legt seinen Schritt in den Verlauf des Fensters, in dem es offen ist: Dann nimmt Strg + Z
/// zurück, was der Agent getan hat. Es steht hier, an der einen Stelle, durch die alle Schreibwege gehen, damit keiner es
/// vergisst. Ist das Projekt nirgends offen, bleibt der Schritt in der eigenen Sitzung.
fn mit_verlaufsfach(pfad: &str) -> std::borrow::Cow<'_, str> {
    let schreibt = pfad.starts_with("/projekt?") && pfad.contains("sitzung=");
    if schreibt && !pfad.contains("verlaufsfach=") {
        format!("{pfad}&verlaufsfach=offen").into()
    } else {
        pfad.into()
    }
}

/// Die Gegenrichtung zu [`url_kodieren`] — für die Ressourcen-URI.
pub fn url_dekodieren(text: &str) -> String {
    let bytes = text.as_bytes();
    let mut roh = Vec::with_capacity(bytes.len());
    let mut i = 0;
    while i < bytes.len() {
        // `get` statt einer Scheibe: Steht hinter dem Prozentzeichen ein
        // mehrbyteiges Zeichen, ist `i + 1..i + 3` keine Zeichengrenze, und
        // `&text[..]` hätte hier gepanikt.
        if bytes[i] == b'%'
            && let Some(wert) = text
                .get(i + 1..i + 3)
                .and_then(|paar| u8::from_str_radix(paar, 16).ok())
        {
            roh.push(wert);
            i += 3;
            continue;
        }
        roh.push(bytes[i]);
        i += 1;
    }
    String::from_utf8_lossy(&roh).into_owned()
}

thread_local! {
    /// Die Diagnosekennung des Werkzeugrufs, der gerade auf diesem Faden läuft. Sie geht als
    /// Kopf `x-hades-diagnose-id` mit jeder Anfrage an die Engine; Jobfäden erben sie beim
    /// Start ([`diagnose_mit`]).
    static DIAGNOSE: std::cell::RefCell<Option<String>> = const { std::cell::RefCell::new(None) };
}

/// Die Kennung des laufenden Rufs auf diesem Faden, wenn es eine gibt.
pub fn diagnose_kennung() -> Option<String> {
    DIAGNOSE.with(|d| d.borrow().clone())
}

/// Führt `f` unter der Kennung `id` aus und stellt danach die vorige wieder her.
pub fn diagnose_mit<T>(id: Option<String>, f: impl FnOnce() -> T) -> T {
    let vorher = DIAGNOSE.with(|d| d.replace(id));
    let ergebnis = f();
    DIAGNOSE.with(|d| *d.borrow_mut() = vorher);
    ergebnis
}

/// Die Kopfzeile für die Anfrage, wenn eine Kennung gilt.
pub fn diagnose_kopfzeile() -> String {
    diagnose_kennung().map_or_else(String::new, |id| format!("x-hades-diagnose-id: {id}\r\n"))
}

/// Öffnet eine Verbindung zur Engine — mit Frist, damit eine tote Adresse
/// keinen Werkzeugruf auf unbestimmte Zeit festhält.
pub fn verbinde(adresse: &str, frist: Duration) -> Result<TcpStream, String> {
    let anschriften = adresse
        .to_socket_addrs()
        .map_err(|e| format!("Die Adresse {adresse:?} ist keine gültige Anschrift: {e}."))?;
    let mut letzter = format!("Unter {adresse} nimmt niemand eine Verbindung an.");
    for anschrift in anschriften {
        match TcpStream::connect_timeout(&anschrift, frist) {
            Ok(strom) => return Ok(strom),
            Err(e) => letzter = format!("Die Engine unter {adresse} ist nicht erreichbar ({e})."),
        }
    }
    Err(letzter)
}

/// Eine blockierende HTTP/1.1-Anfrage an die Loopback-Engine. `pfad` trägt
/// die Marke schon, wenn eine gebraucht wird.
pub fn http_rufe(
    adresse: &str,
    methode: &str,
    pfad: &str,
    rumpf: Option<&str>,
) -> Result<Antwort, String> {
    let mut strom = verbinde(adresse, Duration::from_secs(3))?;
    strom
        .set_read_timeout(Some(Duration::from_secs(120)))
        .map_err(|e| e.to_string())?;
    strom
        .set_write_timeout(Some(Duration::from_secs(30)))
        .map_err(|e| e.to_string())?;
    let mut kopf = format!("{methode} {pfad} HTTP/1.1\r\nHost: {adresse}\r\nConnection: close\r\n");
    kopf.push_str(&diagnose_kopfzeile());
    if let Some(rumpf) = rumpf {
        kopf.push_str("Content-Type: application/json\r\n");
        kopf.push_str(&format!("Content-Length: {}\r\n", rumpf.len()));
    }
    kopf.push_str("\r\n");
    strom
        .write_all(kopf.as_bytes())
        .map_err(|e| format!("Anfrage nicht gesendet: {e}"))?;
    if let Some(rumpf) = rumpf {
        strom
            .write_all(rumpf.as_bytes())
            .map_err(|e| format!("Rumpf nicht gesendet: {e}"))?;
    }
    strom.flush().map_err(|e| e.to_string())?;
    // `Connection: close` macht das Dateiende zur Rumpfgrenze — damit ist es
    // gleichgültig, ob die Engine `Content-Length` oder `Transfer-Encoding: chunked`
    // benutzt hätte.
    let mut roh = Vec::new();
    strom
        .read_to_end(&mut roh)
        .map_err(|e| format!("Antwort nicht gelesen: {e}"))?;
    zerlege_http(&roh)
}

/// Aus den rohen Bytes werden Status und Rumpf.
pub fn zerlege_http(roh: &[u8]) -> Result<Antwort, String> {
    let text = String::from_utf8_lossy(roh);
    let Some((kopf, rumpf)) = text.split_once("\r\n\r\n") else {
        return Err("Antwort ohne Kopfende".into());
    };
    let erste = kopf.lines().next().unwrap_or_default();
    let status = erste
        .split_whitespace()
        .nth(1)
        .and_then(|z| z.parse::<u16>().ok())
        .ok_or_else(|| format!("Antwort ohne Status: {erste:?}"))?;
    let kopfwert = |gesucht: &str| {
        kopf.lines().skip(1).find_map(|zeile| {
            let (name, wert) = zeile.split_once(':')?;
            // Kopfnamen sind ohne Rücksicht auf Gross- und Kleinschreibung gleich
            // (RFC 9110); `axum` schreibt sie klein, aber darauf zu bauen hiesse,
            // eine fremde Entscheidung als Vertrag zu lesen.
            name.trim()
                .eq_ignore_ascii_case(gesucht)
                .then(|| wert.trim().to_string())
        })
    };
    Ok(Antwort {
        status,
        rumpf: rumpf.to_string(),
        revision: kopfwert("x-hades-revision"),
        nummer: kopfwert("x-hades-edit-revision").and_then(|n| n.parse().ok()),
    })
}

/// Schneidet den Tokenwert aus der Seite.
pub fn token_aus_seite(html: &str) -> Option<String> {
    let ab = html.find("id=\"hades-token\"")?;
    let rest = &html[ab..];
    let auf = rest.find('>')? + 1;
    let zu = rest[auf..].find('<')? + auf;
    let roh = rest[auf..zu].trim();
    serde_json::from_str::<String>(roh).ok().filter(|t| {
        // Ein ungefülltes Muster ist kein Token.
        !t.is_empty() && !t.contains('%')
    })
}

/// Die Marke der laufenden Engine und woher sie kommt.
pub struct Zugang {
    pub adresse: String,
    fest: Option<String>,
    aktuell: Mutex<Option<String>>,
}

impl Zugang {
    pub fn neu(adresse: &str, fest: Option<String>) -> Self {
        Self {
            adresse: adresse.to_string(),
            fest: fest.filter(|t| !t.is_empty()),
            aktuell: Mutex::new(None),
        }
    }

    pub fn ist_fest(&self) -> bool {
        self.fest.is_some()
    }

    /// Die Marke, wie sie gerade gilt: die feste, die zuletzt geholte — oder,
    /// beim ersten Mal, eine frisch geholte.
    pub fn marke(&self) -> Result<String, MotorFehler> {
        if let Some(fest) = &self.fest {
            return Ok(fest.clone());
        }
        if let Some(marke) = schloss(&self.aktuell).clone() {
            return Ok(marke);
        }
        self.frische_marke()
    }

    /// Holt die Marke aus der ausgelieferten Seite neu und merkt sie. Eine
    /// feste Marke bleibt, wie sie ist.
    pub fn frische_marke(&self) -> Result<String, MotorFehler> {
        if let Some(fest) = &self.fest {
            return Ok(fest.clone());
        }
        let seite = http_rufe(&self.adresse, "GET", "/", None).map_err(MotorFehler::Weg)?;
        if seite.status != 200 {
            return Err(MotorFehler::Weg(format!(
                "Die Engine unter {} liefert die Oberfläche nicht aus (Status {}).",
                self.adresse, seite.status
            )));
        }
        let marke = token_aus_seite(&seite.rumpf).ok_or_else(|| {
            MotorFehler::Weg(format!(
                "In der Seite der Engine unter {} steht kein hades-token.",
                self.adresse
            ))
        })?;
        *schloss(&self.aktuell) = Some(marke.clone());
        Ok(marke)
    }
}

/// Hängt die Marke an die Abfrage. Sie steht nicht in einem Kopf: Die Routen
/// der Engine lesen sie aus der Abfrage, und ein zweiter Weg dorthin wäre eine
/// zweite Wahrheit.
pub fn mit_marke(pfad: &str, marke: &str) -> String {
    let trenner = if pfad.contains('?') { '&' } else { '?' };
    format!("{pfad}{trenner}token={}", url_kodieren(marke))
}

/// Ob eine Antwort „abgelehnt“ heissen kann — von der Marke oder der Sache.
fn absage(status: u16) -> bool {
    matches!(status, 403 | 404)
}

/// Der echte Draht: HTTP mit träger, erneuerbarer Marke.
pub struct HttpMotor {
    zugang: Arc<Zugang>,
}

impl HttpMotor {
    pub fn neu(zugang: Arc<Zugang>) -> Self {
        Self { zugang }
    }

    fn einmal(&self, methode: &str, pfad: &str, rumpf: Option<&str>, marke: &str) -> MotorErgebnis {
        http_rufe(
            &self.zugang.adresse,
            methode,
            &mit_marke(pfad, marke),
            rumpf,
        )
        .map_err(MotorFehler::Weg)
    }

    /// Gilt diese Marke? `/projekte` antwortet mit gültiger Marke immer 200.
    fn marke_gilt(&self, marke: &str) -> Result<bool, MotorFehler> {
        Ok(self.einmal("GET", "/projekte", None, marke)?.status == 200)
    }

    fn rufe(&self, methode: &str, pfad: &str, rumpf: Option<&str>) -> MotorErgebnis {
        let mut marke = self.zugang.marke()?;
        let mut antwort = self.einmal(methode, pfad, rumpf, &marke)?;
        if !absage(antwort.status) {
            return Ok(antwort);
        }
        if !self.zugang.ist_fest() {
            let neu = self.zugang.frische_marke()?;
            if neu != marke {
                marke = neu;
                antwort = self.einmal(methode, pfad, rumpf, &marke)?;
                if !absage(antwort.status) {
                    return Ok(antwort);
                }
            }
        }
        // Noch immer eine Absage. `/projekte` selbst kann mit gültiger Marke
        // nicht absagen; für jede andere Route entscheidet seine Antwort.
        let gilt = !pfad.starts_with("/projekte") && self.marke_gilt(&marke)?;
        if gilt {
            return Ok(antwort);
        }
        Err(MotorFehler::Marke(if self.zugang.ist_fest() {
            format!(
                "Die Engine unter {} nimmt die Marke nicht an, die mit --token oder HADES_TOKEN \
                 fest vorgegeben wurde. Eine Marke gilt nur für einen Lauf der Engine; der \
                 Mensch startet den Adapter ohne feste Marke neu, dann holt er sich die \
                 gültige selbst.",
                self.zugang.adresse
            )
        } else {
            format!(
                "Die Engine unter {} nimmt auch die frisch geholte Marke nicht an (Status {}). \
                 Das sollte nicht vorkommen; der Mensch startet den Adapter neu.",
                self.zugang.adresse, antwort.status
            )
        }))
    }
}

impl Motor for HttpMotor {
    fn hole(&self, pfad: &str) -> MotorErgebnis {
        self.rufe("GET", pfad, None)
    }

    fn setze(&self, pfad: &str, rumpf: &str) -> MotorErgebnis {
        self.rufe("PUT", &mit_verlaufsfach(pfad), Some(rumpf))
    }
    fn hole_bytes(&self, pfad: &str) -> Result<crate::klangdaten::Rohantwort, MotorFehler> {
        crate::klangdaten::rufe_roh(&self.zugang, "GET", pfad)
    }

    fn sende_post(&self, pfad: &str) -> Result<crate::klangdaten::Rohantwort, MotorFehler> {
        crate::klangdaten::rufe_roh(&self.zugang, "POST", pfad)
    }
    fn sende_post_rumpf(&self, pfad: &str, rumpf: &str) -> MotorErgebnis {
        self.rufe("POST", pfad, Some(rumpf))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::net::TcpListener;
    use std::sync::atomic::{AtomicBool, Ordering};

    /// Eine kleine Engine für die Tests: spricht HTTP auf einem freien Loopback-Port,
    /// kennt eine Marke (die der Test wechseln kann) und ein Projekt „Set“.
    struct Testengine {
        adresse: String,
        marke: Arc<Mutex<String>>,
        anfragen: Arc<Mutex<Vec<String>>>,
        /// Der ganze Kopf jeder Anfrage.
        koepfe: Arc<Mutex<Vec<String>>>,
        ende: Arc<AtomicBool>,
    }

    impl Testengine {
        fn starten(marke: &str) -> Self {
            let lauscher = TcpListener::bind("127.0.0.1:0").expect("freier Port");
            lauscher.set_nonblocking(true).expect("nicht blockierend");
            let adresse = lauscher.local_addr().expect("Adresse").to_string();
            let marke = Arc::new(Mutex::new(marke.to_string()));
            let anfragen = Arc::new(Mutex::new(Vec::new()));
            let koepfe = Arc::new(Mutex::new(Vec::new()));
            let ende = Arc::new(AtomicBool::new(false));
            let (m, a, e) = (Arc::clone(&marke), Arc::clone(&anfragen), Arc::clone(&ende));
            let k = Arc::clone(&koepfe);
            std::thread::spawn(move || {
                while !e.load(Ordering::SeqCst) {
                    match lauscher.accept() {
                        Ok((mut strom, _)) => {
                            strom.set_nonblocking(false).ok();
                            strom.set_read_timeout(Some(Duration::from_secs(5))).ok();
                            let mut puffer = Vec::new();
                            let mut stueck = [0u8; 2048];
                            while !puffer.windows(4).any(|f| f == b"\r\n\r\n") {
                                match strom.read(&mut stueck) {
                                    Ok(0) | Err(_) => break,
                                    Ok(n) => puffer.extend_from_slice(&stueck[..n]),
                                }
                            }
                            let text = String::from_utf8_lossy(&puffer).into_owned();
                            let zeile = text.lines().next().unwrap_or_default().to_string();
                            a.lock().expect("Anfragen").push(zeile.clone());
                            k.lock().expect("Köpfe").push(text.clone());
                            let jetzt = m.lock().expect("Marke").clone();
                            let antwort = Self::beantworte(&zeile, &jetzt);
                            strom.write_all(antwort.as_bytes()).ok();
                        }
                        Err(_) => std::thread::sleep(Duration::from_millis(2)),
                    }
                }
            });
            Self {
                adresse,
                marke,
                anfragen,
                koepfe,
                ende,
            }
        }

        fn beantworte(zeile: &str, marke: &str) -> String {
            let ziel = zeile.split_whitespace().nth(1).unwrap_or("/");
            let (pfad, abfrage) = ziel.split_once('?').unwrap_or((ziel, ""));
            let hat = |schluessel: &str, wert: &str| {
                abfrage
                    .split('&')
                    .any(|p| p == format!("{schluessel}={wert}"))
            };
            let (status, rumpf) = match pfad {
                "/" => (
                    "200 OK",
                    format!(
                        "<script id=\"hades-token\" type=\"application/json\">\"{marke}\"</script>"
                    ),
                ),
                "/projekte" if hat("token", marke) => {
                    ("200 OK", r#"{"projekte":[{"name":"Set"}]}"#.to_string())
                }
                "/projekt" if hat("token", marke) && hat("name", "Set") => {
                    ("200 OK", r#"{"name":"Set"}"#.to_string())
                }
                _ => ("404 Not Found", "nicht gefunden".to_string()),
            };
            format!(
                "HTTP/1.1 {status}\r\nContent-Length: {}\r\nConnection: close\r\n\r\n{rumpf}",
                rumpf.len()
            )
        }

        fn neue_marke(&self, marke: &str) {
            *self.marke.lock().expect("Marke") = marke.to_string();
        }

        fn gezaehlt(&self, teil: &str) -> usize {
            self.anfragen
                .lock()
                .expect("Anfragen")
                .iter()
                .filter(|z| z.contains(teil))
                .count()
        }
    }

    impl Drop for Testengine {
        fn drop(&mut self) {
            self.ende.store(true, Ordering::SeqCst);
        }
    }

    fn motor_fuer(engine: &Testengine, fest: Option<&str>) -> HttpMotor {
        HttpMotor::neu(Arc::new(Zugang::neu(
            &engine.adresse,
            fest.map(str::to_string),
        )))
    }

    #[test]
    fn mcp_diagnosekennung_geht_als_kopf_mit_und_gilt_nur_im_ruf() {
        let engine = Testengine::starten("marke-1");
        let motor = motor_fuer(&engine, Some("marke-1"));
        diagnose_mit(Some("M-1-7".into()), || {
            motor.hole("/projekte").expect("Antwort mit Kennung")
        });
        assert!(
            diagnose_kennung().is_none(),
            "nach dem Ruf gilt wieder keine"
        );
        motor.hole("/projekte").expect("Antwort ohne Kennung");
        let koepfe = engine.koepfe.lock().expect("Köpfe");
        assert_eq!(koepfe.len(), 2, "{koepfe:?}");
        assert!(
            koepfe[0].contains("x-hades-diagnose-id: M-1-7\r\n"),
            "{}",
            koepfe[0]
        );
        assert!(!koepfe[1].contains("x-hades-diagnose-id"), "{}", koepfe[1]);
    }

    #[test]
    fn mcp_marke_wird_erst_beim_ersten_ruf_geholt() {
        let engine = Testengine::starten("marke-1");
        let motor = motor_fuer(&engine, None);
        assert_eq!(
            engine.gezaehlt("GET / "),
            0,
            "beim Bauen des Motors wird die Engine nicht gefragt"
        );
        let antwort = motor.hole("/projekte").expect("Antwort");
        assert_eq!(antwort.status, 200);
        assert_eq!(engine.gezaehlt("GET / "), 1, "genau ein Abruf der Marke");
        motor.hole("/projekte").expect("Antwort");
        assert_eq!(engine.gezaehlt("GET / "), 1, "die Marke wird behalten");
    }

    /// Jeder Schreibweg nennt das Fenster, in dessen Verlauf der Schritt gehört, wenn er es nicht selbst tut.
    #[test]
    fn jedes_schreiben_am_projekt_nennt_das_verlaufsfach() {
        for (pfad, soll) in [
            (
                "/projekt?name=Set&format=bearbeitung&erwartet=r1&sitzung=7",
                "/projekt?name=Set&format=bearbeitung&erwartet=r1&sitzung=7&verlaufsfach=offen",
            ),
            (
                "/projekt?name=Set&sitzung=7&verlaufsfach=3",
                "/projekt?name=Set&sitzung=7&verlaufsfach=3",
            ),
            (
                "/projekt?name=Set&erwartet=neu",
                "/projekt?name=Set&erwartet=neu",
            ),
            ("/projektmaster?sitzung=7", "/projektmaster?sitzung=7"),
        ] {
            assert_eq!(mit_verlaufsfach(pfad), soll);
        }
        // Am echten Draht: Das PUT trägt es, ein Lesen nie.
        let engine = Testengine::starten("marke-1");
        let motor = motor_fuer(&engine, None);
        let _ = motor.setze("/projekt?name=Set&sitzung=7", "{}");
        assert_eq!(engine.gezaehlt("verlaufsfach=offen"), 1);
        let _ = motor.hole("/projekt?name=Set&format=bearbeitung&sitzung=7");
        assert_eq!(engine.gezaehlt("verlaufsfach=offen"), 1);
    }

    #[test]
    fn mcp_veraltete_marke_nach_neustart_wird_neu_geholt_und_der_ruf_wiederholt() {
        let engine = Testengine::starten("marke-1");
        let motor = motor_fuer(&engine, None);
        assert_eq!(
            motor.hole("/projekt?name=Set").expect("erster Ruf").status,
            200
        );
        // Die Engine startet neu und würfelt eine andere Marke.
        engine.neue_marke("marke-2");
        let antwort = motor.hole("/projekt?name=Set").expect("zweiter Ruf");
        assert_eq!(
            antwort.status, 200,
            "die neue Marke wurde geholt und der Ruf gelang"
        );
        assert_eq!(engine.gezaehlt("GET / "), 2, "Marke zweimal geholt");
    }

    #[test]
    fn mcp_fehlendes_projekt_mit_gueltiger_marke_bleibt_ein_fehlendes_projekt() {
        let engine = Testengine::starten("marke-1");
        let motor = motor_fuer(&engine, None);
        let antwort = motor
            .hole("/projekt?name=Nichts")
            .expect("keine Fehlerdeutung nötig");
        assert_eq!(
            antwort.status, 404,
            "die 404 der Engine kommt unverändert an"
        );
        assert!(
            motor
                .hole("/projekt?name=Set")
                .is_ok_and(|a| a.status == 200),
            "ein vorhandenes Projekt geht danach weiter"
        );
    }

    #[test]
    fn mcp_feste_marke_wird_nie_ersetzt_und_ihre_ablehnung_wird_benannt() {
        let engine = Testengine::starten("marke-1");
        let motor = motor_fuer(&engine, Some("falsch"));
        let fehler = motor.hole("/projekt?name=Set").expect_err("abgelehnt");
        let MotorFehler::Marke(satz) = fehler else {
            panic!("erwartet wurde eine abgelehnte Marke");
        };
        assert!(satz.contains("--token"), "{satz}");
        assert_eq!(
            engine.gezaehlt("GET / "),
            0,
            "eine feste Marke wird nie von der Seite geholt"
        );
        // Kontrolle: die richtige feste Marke geht durch.
        let gut = motor_fuer(&engine, Some("marke-1"));
        assert!(gut.hole("/projekt?name=Set").is_ok_and(|a| a.status == 200));
    }

    #[test]
    fn mcp_engine_weg_ist_etwas_anderes_als_kein_projekt() {
        // Ein Port, an dem niemand lauscht: erst binden, dann loslassen.
        let adresse = {
            let l = TcpListener::bind("127.0.0.1:0").expect("Port");
            l.local_addr().expect("Adresse").to_string()
        };
        let motor = HttpMotor::neu(Arc::new(Zugang::neu(&adresse, None)));
        let fehler = motor.hole("/projekt?name=Set").expect_err("keine Engine");
        let MotorFehler::Weg(satz) = fehler else {
            panic!("erwartet wurde: Engine nicht erreichbar");
        };
        assert!(satz.contains(&adresse), "{satz}");
    }

    #[test]
    fn mcp_url_kodierung_haelt_leerzeichen_und_kommt_zurueck() {
        assert_eq!(url_kodieren("Mein Set-2"), "Mein%20Set-2");
        assert_eq!(url_dekodieren("Mein%20Set-2"), "Mein Set-2");
        assert_eq!(url_dekodieren(&url_kodieren("A_b c.d~e")), "A_b c.d~e");
        // Ein abgeschnittenes oder ungültiges Prozentzeichen bleibt stehen.
        assert_eq!(url_dekodieren("a%2"), "a%2");
        assert_eq!(url_dekodieren("a%zz"), "a%zz");
    }

    #[test]
    fn mcp_token_wird_aus_der_seite_geschnitten() {
        let seite =
            r#"<head><script id="hades-token" type="application/json">"abc123"</script></head>"#;
        assert_eq!(token_aus_seite(seite).as_deref(), Some("abc123"));
        // Kontrolle: das ungefuellte Muster ist kein Token.
        let ohne = r#"<script id="hades-token" type="application/json">"%HADES_TOKEN%"</script>"#;
        assert_eq!(token_aus_seite(ohne), None);
        assert_eq!(token_aus_seite("<html></html>"), None);
    }

    #[test]
    fn mcp_http_antwort_wird_zerlegt() {
        let roh = b"HTTP/1.1 409 Conflict\r\nContent-Type: application/json\r\n\r\n{\"a\":1}";
        let antwort = zerlege_http(roh).unwrap();
        assert_eq!(antwort.status, 409);
        assert_eq!(antwort.rumpf, "{\"a\":1}");
        assert_eq!(antwort.wert()["a"], 1);
        assert_eq!(antwort.revision, None, "diese Antwort trug keinen Kopf");
        assert!(zerlege_http(b"Murks").is_err());

        // Der Revisionskopf - auch gross geschrieben.
        let mit = b"HTTP/1.1 200 OK\r\nX-Hades-Revision: abc123\r\n\r\n{}";
        assert_eq!(
            zerlege_http(mit).unwrap().revision.as_deref(),
            Some("abc123")
        );
    }
}
