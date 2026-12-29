//! Öffnet die Oberfläche im Browser, wo es kein eigenes Fenster gibt: unter Linux, und auf dem Mac, wenn es nicht aufgeht.

use std::os::unix::process::CommandExt as _;
use std::process::{Child, Command, Stdio};
#[cfg(not(target_os = "macos"))]
use std::time::{Duration, Instant};

use tracing::{info, warn};

/// Browser, die eine Seite ohne Leisten und Reiter zeigen, also fast wie ein eigenes Fenster. Der erste vorhandene gewinnt.
#[cfg(not(target_os = "macos"))]
const OHNE_LEISTEN: [&str; 7] = [
    "google-chrome-stable",
    "google-chrome",
    "chromium",
    "chromium-browser",
    "microsoft-edge-stable",
    "microsoft-edge",
    "brave-browser",
];

/// So lange wartet ein zweiter Start höchstens auf seinen Öffner. Was dann noch läuft, ist der Browser selbst.
#[cfg(not(target_os = "macos"))]
const UEBERGABE: Duration = Duration::from_secs(5);

/// Alle Wege, die Adresse zu öffnen, der beste zuerst.
fn wege(adresse: &str) -> Vec<(&'static str, String)> {
    #[cfg(target_os = "macos")]
    return vec![("open", adresse.to_string())];
    #[cfg(not(target_os = "macos"))]
    OHNE_LEISTEN
        .into_iter()
        .map(|b| (b, format!("--app={adresse}")))
        .chain([("xdg-open", adresse.to_string())])
        .collect()
}

/// Startet den ersten Öffner, den es gibt. Nur ein fehlender macht dem nächsten Platz: Ein Ende mit Fehler kann Stunden später kommen.
/// `fuer_sich` gibt ihm eine eigene Prozessgruppe.
fn starte(wege: Vec<(&'static str, String)>, fuer_sich: bool) -> Option<Child> {
    wege.into_iter().find_map(|(programm, wunsch)| {
        let mut befehl = Command::new(programm);
        befehl
            .arg(wunsch)
            .stdin(Stdio::null())
            .stdout(Stdio::null())
            .stderr(Stdio::null());
        if fuer_sich {
            befehl.process_group(0);
        }
        let kind = befehl.spawn().ok()?;
        info!(programm, "Oberfläche im Browser geöffnet");
        Some(kind)
    })
}

fn oeffne(adresse: &str, fuer_sich: bool) -> Option<Child> {
    let kind = starte(wege(adresse), fuer_sich);
    if kind.is_none() {
        warn!(%adresse, "Kein Browser gefunden. Bitte die Adresse von Hand öffnen");
    }
    kind
}

/// Öffnet die Adresse. Der Faden wartet auf den Browser, damit kein beendeter Prozess liegen bleibt; die Engine wartet nicht.
pub fn zeige(adresse: &str) {
    let adresse = adresse.to_string();
    let gestartet = std::thread::Builder::new()
        .name("hades-browser".into())
        .spawn(move || {
            if let Some(mut kind) = oeffne(&adresse, false) {
                let _ = kind.wait();
            }
        });
    if let Err(e) = gestartet {
        warn!(fehler = %e, "Der Browser liess sich nicht öffnen");
    }
}

/// Dasselbe für einen Start, der danach endet. Aus dem Anwendungsmenü läuft er in einem Terminal, das mit ihm zugeht und seine ganze Gruppe
/// beendet; der Öffner steht darum für sich, und der Start wartet, bis der Browser die Adresse hat.
#[cfg(not(target_os = "macos"))]
pub fn zeige_und_warte(adresse: &str) {
    if let Some(mut kind) = oeffne(adresse, true) {
        warte(&mut kind, UEBERGABE);
    }
}

/// Wartet auf das Ende eines Prozesses. `false`: Nach der Frist läuft er noch.
#[cfg(not(target_os = "macos"))]
fn warte(kind: &mut Child, frist: Duration) -> bool {
    let schluss = Instant::now() + frist;
    while matches!(kind.try_wait(), Ok(None)) {
        if Instant::now() >= schluss {
            return false;
        }
        std::thread::sleep(Duration::from_millis(20));
    }
    true
}

#[cfg(all(test, not(target_os = "macos")))]
mod tests {
    use super::*;

    /// Der Öffner eines zweiten Starts gehört nicht dazu.
    #[test]
    fn der_oeffner_eines_zweiten_starts_steht_fuer_sich() {
        let wege = || {
            vec![
                ("gibt-es-nicht", String::new()),
                ("sleep", "30".to_string()),
            ]
        };
        for fuer_sich in [true, false] {
            let mut kind = starte(wege(), fuer_sich).expect("sleep gibt es überall");
            let nummer = kind.id() as libc::pid_t;
            // SICHERHEIT: Der Ruf fragt nur.
            let gruppe = unsafe { libc::getpgid(nummer) };
            assert_eq!(gruppe == nummer, fuer_sich);
            assert!(!warte(&mut kind, Duration::from_millis(60)), "läuft noch");
            kind.kill().expect("unser eigener Prozess");
            assert!(warte(&mut kind, UEBERGABE), "beendet");
        }
        assert!(starte(wege()[..1].to_vec(), true).is_none());
    }
}
