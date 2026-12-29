//! Ein Tor vor dem Lesen einer Datei — nur im Test-Build, nur `std`.
//!
//! Es beantwortet eine Frage nach dem Augenblick: Wer hält die Datei, während ein Worker sie
//! liest, und was geschieht, wenn der letzte Warter geht, bevor der Worker endet? Ein Test kann
//! das nur beantworten, wenn er den Worker an einer Stelle anhalten kann, an der er mitten im
//! Lesen steht — und wieder loslassen, wann er will. Eine künstliche Lesezeit
//! (`setze_lese_verzoegerung`) schläft eine feste Zeit und schlägt auf jede Fassungslesung durch,
//! auch auf die unter der Lease; ein Tor hält genau den Worker an, der die Bytes liest, und gibt
//! ihn auf Zuruf frei.
#![allow(dead_code)]

use std::ffi::OsString;
use std::path::Path;
use std::sync::{Arc, Condvar, Mutex};
use std::time::Duration;

/// Wie lange ein Leser höchstens am Tor wartet, wenn niemand es öffnet. Eine Notbremse gegen
/// einen vergessenen Torhüter, keine Zeit, auf die ein Test sich verlässt.
const NOTBREMSE: Duration = Duration::from_secs(60);

#[derive(Default)]
struct Zustand {
    offen: bool,
    wartende: u32,
    erreicht: u32,
}

/// Das Tor selbst: ein Zustand und eine Bedingung.
pub(crate) struct Tor {
    zustand: Mutex<Zustand>,
    wecken: Condvar,
}

static TORE: Mutex<Vec<(OsString, Arc<Tor>)>> = Mutex::new(Vec::new());

fn sperre<T>(mutex: &Mutex<T>) -> std::sync::MutexGuard<'_, T> {
    mutex
        .lock()
        .unwrap_or_else(|vergiftet| vergiftet.into_inner())
}

/// Stellt ein geschlossenes Tor vor jede Datei dieses Namens. Der Torhüter öffnet es und nimmt
/// es weg, wenn er fällt.
pub(crate) fn schliessen(pfad: &Path) -> Torhueter {
    let name = pfad
        .file_name()
        .expect("ein Tor steht vor einer Datei, nicht vor einem Ordner")
        .to_os_string();
    let tor = Arc::new(Tor {
        zustand: Mutex::new(Zustand::default()),
        wecken: Condvar::new(),
    });
    let mut tore = sperre(&TORE);
    tore.retain(|(vorhanden, _)| *vorhanden != name);
    tore.push((name.clone(), Arc::clone(&tor)));
    Torhueter { name, tor }
}

/// Von der Produktion im Test-Build gerufen, mitten im Lesen: Steht ein geschlossenes Tor vor
/// dieser Datei, wartet der Aufrufer, bis es geöffnet wird. Ohne Tor, oder nach dem Öffnen, kehrt
/// der Aufruf sofort zurück.
pub(crate) fn an_der_datei(pfad: &Path) {
    let Some(name) = pfad.file_name() else {
        return;
    };
    let tor = {
        let tore = sperre(&TORE);
        tore.iter()
            .find(|(vorhanden, _)| vorhanden == name)
            .map(|(_, tor)| Arc::clone(tor))
    };
    let Some(tor) = tor else {
        return;
    };
    let mut zustand = sperre(&tor.zustand);
    if zustand.offen {
        return;
    }
    zustand.wartende += 1;
    zustand.erreicht += 1;
    tor.wecken.notify_all();
    let (mut zustand, _) = tor
        .wecken
        .wait_timeout_while(zustand, NOTBREMSE, |z| !z.offen)
        .unwrap_or_else(|vergiftet| vergiftet.into_inner());
    zustand.wartende -= 1;
}

impl Tor {
    /// Wartet bis zu `frist`, bis ein Leser am Tor steht. `true`, wenn einer dort steht.
    pub(crate) fn warte_bis_ein_leser_steht(&self, frist: Duration) -> bool {
        let zustand = sperre(&self.zustand);
        let (zustand, _) = self
            .wecken
            .wait_timeout_while(zustand, frist, |z| z.wartende == 0)
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        zustand.wartende > 0
    }

    pub(crate) fn erreicht(&self) -> u32 {
        sperre(&self.zustand).erreicht
    }

    pub(crate) fn wartende(&self) -> u32 {
        sperre(&self.zustand).wartende
    }

    /// Lässt jeden Leser durch — auch jeden, der später kommt.
    pub(crate) fn oeffnen(&self) {
        sperre(&self.zustand).offen = true;
        self.wecken.notify_all();
    }
}

/// Besitzt das Tor eines Tests: gibt es beim Fallenlassen frei und nimmt es aus der Liste.
pub(crate) struct Torhueter {
    name: OsString,
    tor: Arc<Tor>,
}

impl std::ops::Deref for Torhueter {
    type Target = Tor;

    fn deref(&self) -> &Tor {
        &self.tor
    }
}

impl Drop for Torhueter {
    fn drop(&mut self) {
        self.tor.oeffnen();
        let mut tore = sperre(&TORE);
        tore.retain(|(vorhanden, tor)| !(*vorhanden == self.name && Arc::ptr_eq(tor, &self.tor)));
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Das Tor hält einen Leser an, bis es geöffnet wird — und lässt danach jeden durch.
    #[test]
    fn ein_geschlossenes_tor_haelt_den_leser_bis_zum_oeffnen() {
        let pfad = std::path::PathBuf::from("haltepunkt-probe-a.bin");
        let tor = schliessen(&pfad);
        let leser = {
            let pfad = pfad.clone();
            std::thread::spawn(move || {
                an_der_datei(&pfad);
            })
        };
        assert!(
            tor.warte_bis_ein_leser_steht(Duration::from_secs(5)),
            "der Leser erreicht das Tor"
        );
        assert_eq!(tor.wartende(), 1);
        assert!(
            !leser.is_finished(),
            "am geschlossenen Tor geht keiner durch"
        );
        tor.oeffnen();
        leser.join().unwrap();
        assert_eq!(tor.wartende(), 0);
        // Ein Leser nach dem Öffnen kommt ohne Warten durch.
        an_der_datei(&pfad);
        assert_eq!(tor.erreicht(), 1, "nur der erste stand je am Tor");
    }

    /// Ein Tor gilt dem Namen: Eine andere Datei geht ungehindert durch, und nach dem Fallen des
    /// Torhüters gilt das auch für die erste.
    #[test]
    fn ein_tor_gilt_seiner_datei_und_faellt_mit_seinem_hueter() {
        let tor_pfad = std::path::PathBuf::from("haltepunkt-probe-b.bin");
        let fremd = std::path::PathBuf::from("haltepunkt-probe-c.bin");
        {
            let _tor = schliessen(&tor_pfad);
            an_der_datei(&fremd);
        }
        // Der Torhüter ist gefallen: Das Tor ist weg, und niemand wartet.
        an_der_datei(&tor_pfad);
        assert!(
            sperre(&TORE)
                .iter()
                .all(|(name, _)| name != "haltepunkt-probe-b.bin")
        );
    }
}
