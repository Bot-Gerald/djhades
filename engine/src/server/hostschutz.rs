//! Die Host-Schranke vor jedem Weg der Engine.
//!
//! Eine fremde Seite kann ihren eigenen Rechnernamen nachträglich auf 127.0.0.1 zeigen lassen (DNS-Rebinding). Für den
//! Browser bleibt sie dieselbe Herkunft und darf dann alles lesen, was die Engine antwortet, auch die Startseite samt
//! Sitzungstoken. Der Kopf `Host` verrät sie: Der Browser setzt dort den Namen ein, unter dem er fragt, und ein Skript
//! kann ihn nicht ändern.
//!
//! Die Schicht liegt ganz außen: Was hier abgewiesen wird, erreicht keinen Handler, keine Diagnose und keinen
//! Datei-Dienst.

use std::sync::{Arc, Once};

use axum::extract::{Request, State};
use axum::http::{HeaderMap, Method, StatusCode, header};
use axum::middleware::Next;
use axum::response::{IntoResponse, Redirect, Response};

use super::AppState;

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Urteil {
    Durch,
    /// `localhost` mit dem richtigen Port: dieselbe Engine unter ihrem zweiten Namen. Auf den kann keine fremde Seite
    /// zeigen; der WebSocket nimmt ihn aber nicht an, also führt die Antwort auf die Zahlenadresse.
    Umleiten,
    Ab,
}

/// Verlangt ist genau ein `Host`: Bei zweien läse jeder Leser einen anderen (RFC 9112, 3.2). Ein fehlender
/// wird abgewiesen, wie bei `/ws`.
fn urteil(erlaubt: &[String], methode: &Method, kopf: &HeaderMap) -> Urteil {
    let mut hosts = kopf.get_all(header::HOST).iter();
    let (Some(host), None) = (hosts.next(), hosts.next()) else {
        return Urteil::Ab;
    };
    if erlaubt.iter().any(|h| h.as_bytes() == host.as_bytes()) {
        return Urteil::Durch;
    }
    let port = erlaubt
        .first()
        .and_then(|h| h.rsplit_once(':'))
        .map(|(_, port)| port);
    let localhost = host
        .to_str()
        .ok()
        .and_then(|h| h.split_once(':'))
        .is_some_and(|(name, p)| name.eq_ignore_ascii_case("localhost") && Some(p) == port);
    if localhost && (methode == Method::GET || methode == Method::HEAD) {
        Urteil::Umleiten
    } else {
        Urteil::Ab
    }
}

pub(super) async fn pruefen(
    State(state): State<Arc<AppState>>,
    anfrage: Request,
    weiter: Next,
) -> Response {
    let eigen = state.allowed_hosts.first().map_or("", String::as_str);
    match urteil(&state.allowed_hosts, anfrage.method(), anfrage.headers()) {
        Urteil::Durch => weiter.run(anfrage).await,
        Urteil::Umleiten => {
            let ziel = anfrage
                .uri()
                .path_and_query()
                .map_or("/", |teil| teil.as_str());
            Redirect::temporary(&format!("http://{eigen}{ziel}")).into_response()
        }
        Urteil::Ab => {
            // Einmal je Lauf: Eine fremde Seite, die im Kreis fragt, soll das Protokoll nicht füllen.
            static GEMELDET: Once = Once::new();
            GEMELDET.call_once(|| {
                tracing::warn!(
                    host = ?anfrage.headers().get(header::HOST),
                    "Anfrage unter einem fremden Rechnernamen abgewiesen (weitere ohne Meldung)"
                );
            });
            (
                StatusCode::FORBIDDEN,
                [(header::CACHE_CONTROL, "no-store")],
                format!("Diese Engine antwortet nur unter http://{eigen}/"),
            )
                .into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::time::Duration;

    const EIGEN: &str = "127.0.0.1:7848";

    fn kopf(hosts: &[&str]) -> HeaderMap {
        let mut kopf = HeaderMap::new();
        for h in hosts {
            kopf.append(header::HOST, h.parse().expect("Kopfwert"));
        }
        kopf
    }

    #[test]
    fn nur_die_eigene_adresse_kommt_durch() {
        let erlaubt = [EIGEN.to_string()];
        let u = |methode: Method, hosts: &[&str]| urteil(&erlaubt, &methode, &kopf(hosts));
        assert_eq!(u(Method::GET, &[EIGEN]), Urteil::Durch);
        assert_eq!(u(Method::DELETE, &[EIGEN]), Urteil::Durch);
        for fremd in [
            "boese.example:7848",
            "boese.example",
            "127.0.0.1",
            "127.0.0.1:80",
            "127.0.0.1:7848.boese.example",
            "localhost.boese.example:7848",
            "localhost:80",
            "localhost",
            "[::1]:7848",
            "",
        ] {
            assert_eq!(u(Method::GET, &[fremd]), Urteil::Ab, "{fremd:?}");
        }
        assert_eq!(u(Method::GET, &[]), Urteil::Ab, "ohne Host");
        assert_eq!(
            u(Method::GET, &[EIGEN, "boese.example"]),
            Urteil::Ab,
            "zwei Köpfe"
        );
        // Der zweite eigene Name führt lesend weiter; schreiben darf niemand über einen Umweg.
        assert_eq!(u(Method::GET, &["localhost:7848"]), Urteil::Umleiten);
        assert_eq!(u(Method::HEAD, &["LOCALHOST:7848"]), Urteil::Umleiten);
        assert_eq!(u(Method::PUT, &["localhost:7848"]), Urteil::Ab);
        assert_eq!(urteil(&[], &Method::GET, &kopf(&[EIGEN])), Urteil::Ab);
    }

    /// Eine rohe Anfrage; zurück kommt alles, was auf dem Draht steht.
    fn roh(adresse: std::net::SocketAddr, methode: &str, ziel: &str, host: Option<&str>) -> String {
        use std::io::{Read, Write};
        let mut draht = std::net::TcpStream::connect(adresse).expect("verbinden");
        draht
            .set_read_timeout(Some(Duration::from_secs(20)))
            .expect("Zeitgrenze");
        let host = host.map_or(String::new(), |h| format!("Host: {h}\r\n"));
        write!(
            draht,
            "{methode} {ziel} HTTP/1.1\r\n{host}Connection: close\r\n\r\n"
        )
        .expect("senden");
        let mut bytes = Vec::new();
        draht.read_to_end(&mut bytes).expect("lesen");
        String::from_utf8_lossy(&bytes).into_owned()
    }

    fn status(antwort: &str) -> &str {
        antwort.split(' ').nth(1).unwrap_or_default()
    }

    #[tokio::test]
    async fn unter_fremdem_namen_antwortet_kein_weg() {
        let state = AppState::mit_audio(EIGEN, None, None, true).unwrap();
        let token = state.token.clone();
        let lauscher = tokio::net::TcpListener::bind("127.0.0.1:0")
            .await
            .expect("ein freier Port");
        let adresse = lauscher.local_addr().expect("Adresse");
        let server =
            tokio::spawn(async move { axum::serve(lauscher, crate::server::router(state)).await });
        tokio::task::spawn_blocking(move || {
            let projekte = format!("/projekte?token={token}");
            let wege = [
                ("GET", "/"),
                ("GET", "/index.html"),
                ("GET", "/schnitt.html"),
                ("GET", "/laufzeit"),
                ("GET", "/js/index.js"),
                ("GET", projekte.as_str()),
                ("DELETE", projekte.as_str()),
            ];
            for (methode, ziel) in wege {
                for fremd in [Some("boese.example:7848"), None] {
                    let antwort = roh(adresse, methode, ziel, fremd);
                    assert_eq!(status(&antwort), "403", "{methode} {ziel} {fremd:?}");
                    assert!(
                        !antwort.contains(&token) && !antwort.contains("executable"),
                        "{methode} {ziel} verrät etwas: {antwort}"
                    );
                }
                // Kontrolle: Unter der eigenen Adresse kommt dieselbe Anfrage durch.
                let eigen = roh(adresse, methode, ziel, Some(EIGEN));
                assert_ne!(status(&eigen), "403", "{methode} {ziel}");
            }
            // Welche Fassung laeuft, darf jedes Programm auf diesem Rechner ohne Token lesen.
            let laufzeit = roh(adresse, "GET", "/laufzeit", Some(EIGEN));
            assert_eq!(status(&laufzeit), "200");
            assert!(laufzeit.contains("\"executable\""));

            let umleitung = roh(adresse, "GET", "/schnitt.html?p=1", Some("localhost:7848"));
            assert_eq!(status(&umleitung), "307");
            assert!(
                umleitung.contains("location: http://127.0.0.1:7848/schnitt.html?p=1\r\n"),
                "{umleitung}"
            );
            assert_eq!(
                status(&roh(adresse, "PUT", "/projekt", Some("localhost:7848"))),
                "403"
            );
        })
        .await
        .expect("die Anfragen laufen durch");
        server.abort();
    }
}
