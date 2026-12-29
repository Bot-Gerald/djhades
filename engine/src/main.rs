//! DJ HADES — Engine.
//!
//! Diese Datei macht nur eines: hochfahren. Die Logik liegt in den Fachordnern.

// Ohne Starter ginge beim Doppelklick ein schwarzes Fenster mit auf. Der Entwicklungsbau behält seine Konsole.
#![cfg_attr(not(debug_assertions), windows_subsystem = "windows")]

mod analyze;
mod audio;
mod aufnahme;
mod bestandsdatei;
mod bibliothek;
/// Die Oberfläche im Browser: unter Linux immer, auf dem Mac, wenn das Fenster nicht aufgeht.
#[cfg(not(windows))]
mod browser;
mod commands;
mod deck;
mod decode;
mod einstellungen;
#[cfg(windows)]
mod fenster;
#[cfg(target_os = "macos")]
mod fenster_mac;
/// Was Seite und Fenster einander sagen, unter Windows und auf dem Mac dasselbe.
#[cfg(any(windows, target_os = "macos"))]
mod fenster_seite;
/// Ein mitzählender Allokator — nur im Test. Von Hand aufgezählt wäre das eine
/// Summe der Felder, an die man gedacht hat — er sieht auch die Puffer, die drei
/// Ebenen tiefer hängen.
#[cfg(test)]
mod haufenzaehler;
mod logdatei;
mod projekt;
/// Der Abnehmer hinter `info!`, `warn!` und den anderen.
mod protokollausgabe;
mod ressourcen;

/// Wo das Programm seine Ordner hat: eine Stelle für alle.
mod orte;

/// FLAC-Export: `schnitt::exportiere` schreibt damit, wenn der Befehl
/// `format: "flac"` trägt.
mod flac;
mod muster;
mod schnitt;
/// Isolator und Filter je Schnitt-Spur: die Kette als Zahlen und als Zustand.
/// Gerufen vom Bounce und vom Renderer-Thread.
mod schnitt_kette;
/// Die Live-Tafel der Schnitt-Spurregler: je Spur des laufenden Plans ein fester Platz aus Atomics; geschrieben
/// von `schnittSpurLive`, gelesen vom Renderer-Thread.
mod schnitt_live;
/// Der Renderer-Thread des Abspielkopfs. Gerufen von `schnittSpielen`.
mod schnitt_renderer;
/// Die Abspielliste des Schnitts: dieselbe Rechnung wie der Bounce, für den
/// Spieler. Gerufen von `schnittSpielen`.
mod schnitt_spieler;
/// Der Tempo-Angleich je Clip: dieselbe WSOLA wie der Key-Lock, offline getrieben.
/// Gerufen von `schnitt::rendere_teil` und `schnittSpielen`.
mod schnitt_warp;
mod server;
/// Die Sperrliste der Namen — nur im Test: Wächter über Katalog und
/// Klangpalette; der MCP-Adapter bindet dieselbe Datei für seine Werkzeugliste ein.
#[cfg(test)]
mod sperrnamen;
/// Unter Linux gibt es keine eigenen Fenster, also auch nichts zu übersetzen.
#[cfg(any(windows, target_os = "macos", test))]
mod sprache;
mod suchabfrage;
/// Ein Temp-Ordner, der sich selbst wegräumt — nur für Tests.
#[cfg(test)]
mod testordner;
/// Zufall aus dem Betriebssystem: Token, Nonce, Kennungen.
mod zufall;

/// Im Test zählt der Allokator mit; ausgeliefert wird er nie eingebaut.
#[cfg(test)]
#[global_allocator]
static HAUFEN: haufenzaehler::Zaehlend = haufenzaehler::Zaehlend;

use std::net::SocketAddr;

use tracing::{error, info, warn};

/// Nur die Loopback-Adresse, niemals `0.0.0.0`.
///
/// `0.0.0.0` löst unter Windows den Firewall-Dialog aus und macht die Engine im
/// gesamten Netz erreichbar — ein DJ-Werkzeug hat dort nichts verloren.
const STANDARD_ADRESSE: &str = "127.0.0.1:7788";

/// [`main`] schreibt den Satz ins Protokoll, zeigt ihn und gibt ihn zurück; dann schreibt ihn Rust hinter `Error: ` auf
/// `stderr` und endet mit 1. Darum ist `Debug` hier der Satz selbst.
struct Startfehler(String);

impl Startfehler {
    fn aus(was: impl std::fmt::Display, grund: impl std::fmt::Display) -> Self {
        Self(format!("{was}: {grund}"))
    }
}

impl std::fmt::Debug for Startfehler {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.0)
    }
}

/// Zu einem belegten Port sagt Windows nur, jede Socketadresse dürfe normalerweise einmal verwendet werden; gemeint ist
/// fast immer, dass DJ HADES schon läuft.
fn grund_am_port(e: std::io::Error) -> String {
    if e.kind() == std::io::ErrorKind::AddrInUse {
        "Dort läuft schon ein Programm, meist DJ HADES selbst".to_string()
    } else {
        e.to_string()
    }
}

/// Auf dem Mac gehört der Hauptfaden dem Fenster, also läuft die Engine auf einem Nebenfaden. Ohne Fenster bleibt sie, wo sie
/// überall ist.
#[cfg(target_os = "macos")]
fn main() -> Result<(), Startfehler> {
    if !fenster_gewollt() {
        return laufe();
    }
    let ende = fenster_mac::fuehre(laufe)
        .unwrap_or_else(|e| Err(Startfehler::aus("Der Faden der Engine startet nicht", e)));
    if let Err(Startfehler(satz)) = &ende {
        fenster_mac::melde_startfehler(satz);
    }
    ende
}

/// Der ganze Lauf auf diesem Faden, samt seinem letzten Satz im Protokoll.
#[cfg(target_os = "macos")]
fn laufe() -> Result<(), Startfehler> {
    let ende = tokio::runtime::Builder::new_multi_thread()
        .enable_all()
        .build()
        .map_err(|e| Startfehler::aus("Die Laufzeit liess sich nicht aufbauen", e))
        .and_then(|laufzeit| laufzeit.block_on(starte()));
    if let Err(Startfehler(satz)) = &ende {
        error!("{satz}");
    }
    ende
}

#[cfg(not(target_os = "macos"))]
#[tokio::main]
async fn main() -> Result<(), Startfehler> {
    let ende = starte().await;
    if let Err(Startfehler(satz)) = &ende {
        // Der Starter verbirgt die Konsole: Auf `stderr` allein läse den Satz niemand.
        error!("{satz}");
        #[cfg(windows)]
        if fenster_gewollt() {
            fenster::melde_startfehler(satz);
        }
    }
    ende
}

async fn starte() -> Result<(), Startfehler> {
    // Jede Meldung geht auf `stdout` fuer den Terminalstart und in eine Tagesdatei
    // unter `daten/logs/`: Im eigenen Fenster gibt es keine Konsole.
    protokollausgabe::starte()
        .map_err(|e| Startfehler::aus("Das Laufprotokoll liess sich nicht starten", e))?;

    // Auch ein Panic hinterlaesst eine Spur: Der Standard-Hook schreibt nur auf
    // `stderr`, und das sieht im eigenen Fenster niemand.
    setze_panik_spur(logdatei::log_ordner());

    let adresse = std::env::var("HADES_ADDR").unwrap_or_else(|_| STANDARD_ADRESSE.to_string());
    let socket: SocketAddr = adresse.parse().map_err(|e| {
        Startfehler::aus(
            format!("HADES_ADDR ist keine gültige Adresse ({adresse})"),
            e,
        )
    })?;

    if !socket.ip().is_loopback() {
        return Err(Startfehler(format!(
            "Die Engine bindet ausschliesslich an die Loopback-Adresse. \
             {socket} wäre im Netz erreichbar."
        )));
    }

    let ui = server::ui_verzeichnis();
    if let Err(grund) = server::pruefe_ui_verzeichnis(&ui) {
        warn!(
            "{grund}. Die Engine startet trotzdem, aber statt der Oberfläche steht ein Fehler da. \
             Fehlt der Ordner „ui“ neben dem Programm, ist das Paket nicht ganz entpackt."
        );
    }

    // Erst der Port, dann das Fenster, dann der Ton. Der Tonstart dauert rund 300 ms, und so lange stünde nach dem
    // Doppelklick nichts auf dem Schirm.
    let url = format!("http://{adresse}/");
    let lauscher = match tokio::net::TcpListener::bind(socket).await {
        Ok(lauscher) => lauscher,
        // Ein zweiter Doppelklick heißt fast immer: Zeig es mir. Proben laufen ohne Fenster und bekommen weiter den Fehler.
        Err(e)
            if e.kind() == std::io::ErrorKind::AddrInUse
                && fenster_gewollt()
                && dort_laeuft_dj_hades(socket).await =>
        {
            info!("DJ HADES läuft schon unter {url}; diese Fassung zeigt es und endet");
            #[cfg(windows)]
            fenster::zeige_laufendes(&url);
            #[cfg(target_os = "macos")]
            fenster_mac::zeige_laufendes(&url);
            #[cfg(not(any(windows, target_os = "macos")))]
            browser::zeige_und_warte(&url);
            return Ok(());
        }
        Err(e) => {
            return Err(Startfehler::aus(
                format!("Port {adresse} ließ sich nicht belegen"),
                grund_am_port(e),
            ));
        }
    };

    // Das Fenster bekommt einen eigenen Thread, auf dem Mac den Hauptfaden: Eine Nachrichtenschleife
    // blockiert, und der Server soll weiterlaufen. Schliesst jemand das Fenster, fährt die Engine
    // herunter — es ist die Anwendung, nicht ein Beiwerk.
    let fenster_zu = oeffne_fenster(&url);

    // Der Ton ist der Teil, der scheitern kann. Scheitert er, läuft die Engine
    // trotzdem weiter und sagt in der Oberfläche, warum kein Ton kommt.
    let gespeichert = einstellungen::lade();
    let wunschgeraet = gespeichert.ausgabegeraet.clone();
    let wunschgeraet_id = gespeichert.ausgabegeraet_id.clone();
    // Und das Cue-Gerät daneben. `None` heisst: kein Kopfhörerweg, die PFL-Knöpfe
    // bleiben ausgegraut.
    let cue_geraet = gespeichert.cue_geraet.clone();
    // Und das Booth-Gerät daneben. `None` heisst: kein Monitorweg, der Booth-Regler
    // bleibt gesperrt.
    let booth_geraet = gespeichert.booth_geraet.clone();
    // Und das Mikrofon daneben. `None` heisst: kein Eingang — das ist die Vorgabe, und
    // sie kostet nichts: ohne Wunsch wird kein Eingangsstrom gebaut und kein Thread
    // gestartet.
    let mic_geraet = gespeichert.mic_geraet.clone();
    // Der Stummschalter wird einmal gelesen und dann als `bool` weitergereicht —
    // bis in den Stream-Aufbau und in den Zustand, den der Gerätewechsel später wieder
    // braucht.
    let stumm = stumm_gewuenscht();
    if stumm {
        info!("stumm: Ausgabe wird genullt");
    }
    let audio_versuch = if gespeichert.cue_geraet_id.is_some()
        || gespeichert.booth_geraet_id.is_some()
        || gespeichert.mic_geraet_id.is_some()
    {
        audio::starte_mit_endpunkten(
            wunschgeraet.as_deref(),
            cue_geraet.as_deref(),
            booth_geraet.as_deref(),
            mic_geraet.as_deref(),
            audio::EndpunktWuensche {
                ausgabe: wunschgeraet_id.as_deref(),
                cue: gespeichert.cue_geraet_id.as_deref(),
                booth: gespeichert.booth_geraet_id.as_deref(),
                mikro: gespeichert.mic_geraet_id.as_deref(),
            },
            stumm,
        )
    } else if wunschgeraet_id.is_some() {
        audio::starte_mit_geraete_id(
            wunschgeraet.as_deref(),
            wunschgeraet_id.as_deref(),
            cue_geraet.as_deref(),
            booth_geraet.as_deref(),
            mic_geraet.as_deref(),
            stumm,
        )
    } else {
        audio::starte(
            wunschgeraet.as_deref(),
            cue_geraet.as_deref(),
            booth_geraet.as_deref(),
            mic_geraet.as_deref(),
            stumm,
        )
    };
    let (audio, audio_fehler) = match audio_versuch {
        Ok(handle) => {
            // Die nativen IDs der laufenden Geräte, erst hier gefragt: In der Sperre der Einstellungen wird nur
            // zugewiesen, kein zweites Schloss genommen.
            let ausgabe_id = if handle.wunsch_erfuellt() {
                handle.geraet_id().map(str::to_string)
            } else {
                None
            };
            let cue_id = handle.cue().geraet_id().map(str::to_string);
            let booth_id = handle.booth().geraet_id().map(str::to_string);
            let mic_id = handle
                .mikro
                .lock()
                .unwrap_or_else(|p| p.into_inner())
                .geraet_id()
                .map(str::to_string);
            // Ergänzt wird nur, was fehlt, am Stand dieses Moments; geschrieben nur bei einer Änderung.
            if let Err(e) = einstellungen::aendere(|neu| {
                if neu.ausgabegeraet_id.is_none() && neu.ausgabegeraet.is_some() {
                    neu.ausgabegeraet_id = ausgabe_id;
                }
                if neu.cue_geraet_id.is_none() && neu.cue_geraet.is_some() {
                    neu.cue_geraet_id = cue_id;
                }
                if neu.booth_geraet_id.is_none() && neu.booth_geraet.is_some() {
                    neu.booth_geraet_id = booth_id;
                }
                if neu.mic_geraet_id.is_none() && neu.mic_geraet.is_some() {
                    neu.mic_geraet_id = mic_id;
                }
            }) {
                warn!(fehler = %e, "Native Geräte-IDs nicht gespeichert");
            }
            (Some(handle), None)
        }
        Err(e) => {
            error!("Audio-Ausgabe konnte nicht starten: {e}");
            (None, Some(e.to_string()))
        }
    };

    let state = server::AppState::mit_audio(&adresse, audio, audio_fehler, stumm)
        .map_err(|e| Startfehler::aus("Zustand liess sich nicht aufbauen", e))?;

    info!(
        protokoll_version = server::PROTOCOL_VERSION,
        "DJ HADES bereit"
    );
    if fenster_zu.is_none() {
        info!("Oberfläche im Browser öffnen: {url}");
    }

    // Der Sync-Waechter haelt Decks auf Linie, die dauerhaft gekoppelt sind. Er haengt
    // an der Engine und nicht an einer Verbindung: Der Ton laeuft auch weiter, wenn
    // kein Fenster offen ist.
    server::starte_waechter(std::sync::Arc::clone(&state));
    // Und der Neuaufbau-Waechter daneben: Verschwindet ein Geraet, baut er den Stream
    // selbst wieder auf, statt es nur ins Log zu schreiben. Er haengt aus demselben
    // Grund an der Engine wie der Sync-Waechter - ein Geraet, das nachts um drei
    // ausfaellt, wartet nicht auf ein offenes Fenster.
    server::starte_neuaufbau_waechter(std::sync::Arc::clone(&state));
    // Und der Echo-Waechter: Er haelt die Verzoegerung jedes Kanal-Echos auf dem Tempo
    // seines Decks. Auch er haengt an der Engine und nicht an einer Verbindung - ein
    // gezogener Pitch-Fader aendert das Tempo, ob jemand hinsieht oder nicht.
    server::starte_echotempo_waechter(std::sync::Arc::clone(&state));
    // Und das Startpult: Ist eines gewählt, lädt die Engine es einmal, sobald die Ausgabe läuft — auch wenn
    // das Gerät erst später kommt.
    server::starte_startpult_waechter(std::sync::Arc::clone(&state));
    // Und der Hörpegel des Studios.
    server::starte_hoerpegel(std::sync::Arc::clone(&state));
    // Der Zustand geht in den Router; für den dritten Schluss-Auslöser
    // (Befehl `beenden`) braucht das Schlusssignal einen eigenen Griff darauf.
    let zustand_fuer_schluss = std::sync::Arc::clone(&state);

    axum::serve(lauscher, server::router(state))
        .with_graceful_shutdown(schlusssignal(fenster_zu, zustand_fuer_schluss))
        .await
        .map_err(|e| Startfehler::aus("Server abgebrochen", e))?;

    info!("beendet");
    Ok(())
}

/// Legt den Panik-Hook, der jeden Panic in die Tagesdatei schreibt.
///
/// Was er schreibt: Meldung, Thread-Name und Ort — genau die drei Dinge, die der
/// Standard-Hook auf `stderr` ausgibt.
///
/// Was er nicht tut: Er ruft weder `tracing` noch den [`logdatei::Tageslog`]
/// des Subscribers.
fn setze_panik_spur(ordner: std::path::PathBuf) {
    let vorheriger = std::panic::take_hook();
    std::panic::set_hook(Box::new(move |info| {
        logdatei::panik_zeile_in(&ordner, &panik_text(info));
        vorheriger(info);
    }));
}

/// Der Text einer Panik-Zeile — getrennt, damit er ohne Absturz prüfbar ist.
///
/// Die Meldung steckt in einer `Any`-Nutzlast; in der Praxis ist sie ein
/// `&str` (`panic!("...")`) oder ein `String` (`panic!("{x}")`). Beide Faelle
/// werden gelesen, alles andere bekommt ein Wort statt einer leeren Zeile -
/// eine Absturzmeldung ohne Text waere fast so nutzlos wie gar keine.
fn panik_text(info: &std::panic::PanicHookInfo<'_>) -> String {
    let nutzlast = info.payload();
    let meldung = nutzlast
        .downcast_ref::<&str>()
        .copied()
        .or_else(|| nutzlast.downcast_ref::<String>().map(String::as_str))
        .unwrap_or("Panik ohne Text");
    let ort = info
        .location()
        .map(|l| format!("{}:{}:{}", l.file(), l.line(), l.column()))
        .unwrap_or_else(|| "unbekannter Ort".to_string());
    let thread = std::thread::current();
    let name = thread.name().unwrap_or("unbenannt").to_string();
    format!("PANIC thread=\"{name}\" ort={ort} meldung={meldung}")
}

/// Ob die Ausgabe genullt werden soll — `HADES_STUMM=1`.
///
/// Die Vorgabe ist laut. Wer nichts setzt, hört Ton.
fn stumm_gewuenscht() -> bool {
    std::env::var("HADES_STUMM").as_deref() == Ok("1")
}

/// Ob hinter einem belegten Port DJ HADES steht. Gefragt wird die Auskunft, die auch der Starter liest; ein fremdes Programm antwortet
/// anders oder gar nicht, und länger als zwei Sekunden wartet niemand.
async fn dort_laeuft_dj_hades(socket: SocketAddr) -> bool {
    use tokio::io::{AsyncReadExt as _, AsyncWriteExt as _};

    let frage = async {
        let mut draht = tokio::net::TcpStream::connect(socket).await?;
        draht
            .write_all(
                format!("GET /laufzeit HTTP/1.1\r\nHost: {socket}\r\nConnection: close\r\n\r\n")
                    .as_bytes(),
            )
            .await?;
        let mut antwort = Vec::new();
        draht.take(1 << 20).read_to_end(&mut antwort).await?;
        std::io::Result::Ok(antwort)
    };
    match tokio::time::timeout(std::time::Duration::from_secs(2), frage).await {
        Ok(Ok(antwort)) => ist_dj_hades(&antwort),
        _ => false,
    }
}

fn ist_dj_hades(antwort: &[u8]) -> bool {
    let text = String::from_utf8_lossy(antwort);
    text.starts_with("HTTP/1.1 200")
        && text.contains("\"protocolVersion\"")
        && text.contains("\"uiDirectory\"")
}

#[cfg_attr(not(any(windows, target_os = "macos")), allow(dead_code))] // Linux hat kein eigenes Fenster
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fensterende {
    Geschlossen,
    Gescheitert,
}

/// Ob ein Anwendungsfenster gewollt ist. Nur `HADES_FENSTER=0` schaltet es ab.
fn fenster_gewollt() -> bool {
    std::env::var("HADES_FENSTER").as_deref() != Ok("0")
}

/// Öffnet das Anwendungsfenster auf einem eigenen Thread.
///
/// Gibt den Kanal zurück, über den sich das Schliessen meldet — oder `None`,
/// wenn ohne Fenster gearbeitet wird. Das ist der Fall, wenn `HADES_FENSTER=0`
/// gesetzt ist oder das Fenster nicht aufgeht.
#[cfg(windows)]
fn oeffne_fenster(url: &str) -> Option<tokio::sync::oneshot::Receiver<Fensterende>> {
    if !fenster_gewollt() {
        info!("HADES_FENSTER=0 — kein Anwendungsfenster");
        return None;
    }

    let (melder, empfaenger) = tokio::sync::oneshot::channel();
    let ziel = url.to_string();
    let gestartet = std::thread::Builder::new()
        .name("hades-fenster".into())
        .spawn(move || {
            match fenster::oeffne(&ziel, "DJ HADES") {
                Err(e) if !matches!(e, fenster::FensterFehler::NachDemLauf(_)) => {
                    error!("{e}");
                    warn!("Die Oberfläche steht weiterhin im Browser unter {ziel}");
                    // Erst melden, dann das Meldungsfenster: Es steht, bis jemand es wegklickt.
                    let _ = melder.send(Fensterende::Gescheitert);
                    fenster::melde_kein_fenster(&e.to_string(), &ziel);
                }
                ergebnis => {
                    if let Err(e) = ergebnis {
                        error!("{e}");
                    }
                    let _ = melder.send(Fensterende::Geschlossen);
                }
            }
        });

    match gestartet {
        Ok(_) => Some(empfaenger),
        Err(e) => {
            error!(fehler = %e, "Fenster-Thread liess sich nicht starten");
            None
        }
    }
}

/// Auf dem Mac baut der Hauptfaden das Fenster. Geht es nicht auf, öffnet er die Oberfläche im Browser und meldet
/// `Gescheitert`.
#[cfg(target_os = "macos")]
fn oeffne_fenster(url: &str) -> Option<tokio::sync::oneshot::Receiver<Fensterende>> {
    if !fenster_gewollt() {
        info!("HADES_FENSTER=0 — kein Anwendungsfenster");
        return None;
    }
    let (melder, empfaenger) = tokio::sync::oneshot::channel();
    fenster_mac::bestelle(url, melder);
    Some(empfaenger)
}

/// Unter Linux gibt es kein eigenes Fenster: Die Oberfläche geht im Browser auf. Der Lauscher ist schon belegt; was die Seite
/// fragt, wartet dort, bis der Server annimmt.
#[cfg(not(any(windows, target_os = "macos")))]
fn oeffne_fenster(url: &str) -> Option<tokio::sync::oneshot::Receiver<Fensterende>> {
    if fenster_gewollt() {
        browser::zeige(url);
    }
    None
}

/// Ohne Fenster — nicht gewollt oder nicht aufgegangen — kehrt sie nie zurück: Dann beenden nur Strg+C und der
/// Befehl `beenden`. Fällt der Kanal ohne Wort weg, ist auch der Fensterthread weg; das zählt als geschlossen,
/// damit keine unsichtbare Engine zurückbleibt.
async fn fenster_geschlossen(fenster_zu: Option<tokio::sync::oneshot::Receiver<Fensterende>>) {
    let geschlossen = match fenster_zu {
        Some(zu) => zu.await != Ok(Fensterende::Gescheitert),
        None => false,
    };
    if !geschlossen {
        std::future::pending::<()>().await;
    }
}

/// Wie lange nach dem Befehl `beenden` noch weitergelaufen wird.
///
/// Der Handler löst aus, bevor seine Antwort im Socket steht — er gibt sie erst
/// zurück, geschrieben wird sie eine Schleifenrunde später. Ohne diesen Nachlauf
/// beendet sich der Prozess dazwischen, und die Oberfläche sieht statt der Quittung
/// einen abgerissenen Socket.
const NACHLAUF_NACH_BEFEHL: std::time::Duration = std::time::Duration::from_millis(250);

/// Wartet darauf, dass Schluss ist: geschlossenes Fenster, Strg+C, das Zeichen des Systems oder der
/// Befehl `beenden` aus der Oberfläche.
///
/// Alle müssen gleichermassen zählen. Wer nur auf Strg+C hört, lässt eine unsichtbare Engine im
/// Speicher zurück, nachdem das Fenster zu ist — und wer im Browser arbeitet, hat weder Fenster
/// noch Konsole.
async fn schlusssignal(
    fenster_zu: Option<tokio::sync::oneshot::Receiver<Fensterende>>,
    state: std::sync::Arc<server::AppState>,
) {
    let per_befehl = async {
        state.warte_auf_beenden().await;
        info!("Befehl beenden — fahre herunter");
        tokio::time::sleep(NACHLAUF_NACH_BEFEHL).await;
    };

    tokio::select! {
        _ = fenster_geschlossen(fenster_zu) => info!("Fenster geschlossen — fahre herunter"),
        _ = strg_c() => {}
        _ = abgemeldet() => {}
        _ = per_befehl => {}
    }
    server::sichere_hoerpegel(&state);
    // Fenster/Strg+C muessen dieselbe reale Recordgrenze wie der WS-Befehl abwarten.
    // Die Graceful-Shutdown-Future bleibt bei ausstehendem Abgriff offen.
    loop {
        let schluss_state = std::sync::Arc::clone(&state);
        match tokio::task::spawn_blocking(move || schluss_state.bereite_beenden_vor()).await {
            Ok(Ok(pfade)) => {
                for pfad in pfade {
                    info!(datei=%pfad, "Aufnahme vor Serverende geschlossen");
                }
                break;
            }
            Ok(Err(grund)) => warn!(grund, "Serverende wartet auf Aufnahmeabschluss"),
            Err(e) => warn!(fehler=%e, "Aufnahmeabschluss vor Serverende noch nicht bestaetigt"),
        }
        tokio::time::sleep(std::time::Duration::from_millis(100)).await;
    }
    // Endet die Engine, enden ihre Exporte — bei jedem Auslöser. Die Fahne ist kooperativ: Der Prozess wartet
    // beim Herunterfahren auf seine Arbeitsthreads, wer sie gesehen hat, räumt seine Datei weg.
    let abgebrochen = state.exporte_beenden();
    if abgebrochen > 0 {
        info!(abgebrochen, "Exporte vor dem Beenden abgebrochen");
    }
}

/// Wartet auf Strg+C, damit der Server sauber herunterfährt statt abgewürgt zu werden.
async fn strg_c() {
    if let Err(e) = tokio::signal::ctrl_c().await {
        warn!(fehler = %e, "Strg+C nicht abfangbar, laufe weiter");
        // Nie zurückkehren: sonst würde der Server sofort herunterfahren.
        std::future::pending::<()>().await;
    }
    info!("Strg+C — fahre herunter");
}

/// Mac und Linux beenden ein Programm mit einem Zeichen: beim Abmelden, mit `kill`, beim Schließen des Terminals.
#[cfg(unix)]
async fn abgemeldet() {
    use tokio::signal::unix::{SignalKind, signal};

    match (
        signal(SignalKind::terminate()),
        signal(SignalKind::hangup()),
    ) {
        (Ok(mut ende), Ok(mut aufgelegt)) => {
            tokio::select! {
                _ = ende.recv() => {}
                _ = aufgelegt.recv() => {}
            }
            info!("Das System beendet das Programm — fahre herunter");
        }
        (Err(e), _) | (_, Err(e)) => {
            warn!(fehler = %e, "Das Zeichen zum Beenden ist nicht abfangbar, laufe weiter");
            std::future::pending::<()>().await;
        }
    }
}

#[cfg(not(unix))]
async fn abgemeldet() {
    std::future::pending::<()>().await;
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Rust schreibt einen Startfehler mit `{:?}`: Der Satz steht ohne Anführungszeichen da und nennt den Grund des Systems.
    #[test]
    fn ein_startfehler_ist_ein_satz_mit_grund() {
        let grund = "localhost".parse::<SocketAddr>().unwrap_err();
        let text = format!(
            "{:?}",
            Startfehler::aus("Port 7788 ließ sich nicht belegen", &grund)
        );
        assert_eq!(text, format!("Port 7788 ließ sich nicht belegen: {grund}"));
        assert!(!text.contains('"'));
    }

    /// Nur wer wie DJ HADES antwortet, wird statt eines zweiten Starts gezeigt.
    #[test]
    fn ein_fremdes_programm_am_port_ist_nicht_dj_hades() {
        let echt = b"HTTP/1.1 200 OK\r\n\r\n{\"protocolVersion\":5,\"uiDirectory\":\"x\"}";
        assert!(ist_dj_hades(echt));
        for fremd in [
            &b""[..],
            b"HTTP/1.1 404 Not Found\r\n\r\n{\"protocolVersion\":5,\"uiDirectory\":\"x\"}",
            b"HTTP/1.1 200 OK\r\n\r\n{\"protocolVersion\":5}",
            b"SSH-2.0-OpenSSH_9.6\r\n",
        ] {
            assert!(!ist_dj_hades(fremd));
        }
    }

    /// Ein belegter Port nennt, was meist dahintersteckt; jeder andere Grund kommt vom System.
    #[test]
    fn ein_belegter_port_sagt_dass_schon_etwas_laeuft() {
        let erster = std::net::TcpListener::bind("127.0.0.1:0").unwrap();
        let belegt = std::net::TcpListener::bind(erster.local_addr().unwrap()).unwrap_err();
        assert!(grund_am_port(belegt).contains("läuft schon"));
        let verboten = std::io::Error::from(std::io::ErrorKind::PermissionDenied);
        assert_eq!(grund_am_port(verboten), "permission denied");
    }

    #[tokio::test]
    async fn ein_gescheitertes_fenster_beendet_die_engine_nicht() {
        let frist = std::time::Duration::from_millis(50);
        for (ende, schluss) in [
            (Some(Fensterende::Geschlossen), true),
            (Some(Fensterende::Gescheitert), false),
            (None, true),
        ] {
            let (melder, zu) = tokio::sync::oneshot::channel();
            match ende {
                Some(e) => melder.send(e).expect("Empfänger lebt"),
                None => drop(melder),
            }
            let fertig = tokio::time::timeout(frist, fenster_geschlossen(Some(zu))).await;
            assert_eq!(fertig.is_ok(), schluss, "{ende:?}");
        }
        let ohne = tokio::time::timeout(frist, fenster_geschlossen(None)).await;
        assert!(ohne.is_err(), "ohne Fenster endet nichts von selbst");
    }

    /// Ein Panic in einem Thread hinterlaesst eine Zeile in der Tagesdatei.
    ///
    /// Mit Kontrolle: Der Thread traegt einen Namen und die Panik einen Text, und
    /// beide muessen in der Zeile stehen.
    #[test]
    fn ein_panic_hinterlaesst_eine_spur() {
        let ordner =
            crate::testordner::Testordner::neu(&format!("panik-{:?}", std::thread::current().id()));

        let alt = std::panic::take_hook();
        setze_panik_spur(ordner.to_path_buf());

        // Der Panic selbst darf den Test nicht mitreissen.
        let gestorben = std::thread::Builder::new()
            .name("hades-testopfer".to_string())
            .spawn(|| panic!("absichtlich gestorben"))
            .expect("Thread muss starten")
            .join();
        assert!(
            gestorben.is_err(),
            "der Thread muss wirklich gepanickt sein"
        );

        std::panic::set_hook(alt);

        let dateien: Vec<_> = std::fs::read_dir(&ordner)
            .expect("der Hook muss den Ordner angelegt haben")
            .flatten()
            .map(|e| e.path())
            .collect();
        assert_eq!(dateien.len(), 1, "genau eine Tagesdatei: {dateien:?}");
        let inhalt = std::fs::read_to_string(&dateien[0]).expect("lesbar");

        assert!(inhalt.contains("PANIC"), "keine Panik-Zeile: {inhalt}");
        assert!(
            inhalt.contains("absichtlich gestorben"),
            "die Meldung fehlt: {inhalt}"
        );
        assert!(
            inhalt.contains("hades-testopfer"),
            "der Thread-Name fehlt: {inhalt}"
        );
        assert!(inhalt.contains("main.rs:"), "der Ort fehlt: {inhalt}");

        let _ = std::fs::remove_dir_all(&ordner);
    }
}
