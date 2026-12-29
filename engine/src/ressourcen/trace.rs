//! Ein Trace der Blockarbeit — nur im Test-Build.
//!
//! Kein Betriebscode. Das Modul gibt es nur mit `cfg(test)`, und jede Stelle, die ihm schreibt, steht
//! hinter demselben Attribut: Im Betrieb kostet der Trace nichts, und der Echtzeitpfad kennt ihn nicht.
//!
//! Eine Aufzeichnung zugleich.

use std::sync::Mutex;
use std::time::Instant;

struct Aufzeichnung {
    beginn: Instant,
    zeilen: Vec<(u64, String)>,
}

static SPUR: Mutex<Option<Aufzeichnung>> = Mutex::new(None);

/// Beginnt eine Aufzeichnung (eine laufende verfällt).
#[allow(dead_code)]
pub(crate) fn beginne() {
    *SPUR
        .lock()
        .unwrap_or_else(|vergiftet| vergiftet.into_inner()) = Some(Aufzeichnung {
        beginn: Instant::now(),
        zeilen: Vec::new(),
    });
}

/// Hängt ein Ereignis an — mit der Zeit seit `beginne` in Mikrosekunden. Ohne Aufzeichnung geschieht
/// nichts, und `text` wird nicht aufgerufen.
pub(crate) fn ereignis(text: impl FnOnce() -> String) {
    let mut sperre = SPUR
        .lock()
        .unwrap_or_else(|vergiftet| vergiftet.into_inner());
    if let Some(a) = sperre.as_mut() {
        let us = u64::try_from(a.beginn.elapsed().as_micros()).unwrap_or(u64::MAX);
        a.zeilen.push((us, text()));
    }
}

/// Beendet die Aufzeichnung und gibt ihre Zeilen in der Reihenfolge ihres Eintreffens zurück:
/// `(Mikrosekunden seit beginne, Text)`.
#[allow(dead_code)]
pub(crate) fn beende() -> Vec<(u64, String)> {
    SPUR.lock()
        .unwrap_or_else(|vergiftet| vergiftet.into_inner())
        .take()
        .map(|a| a.zeilen)
        .unwrap_or_default()
}

/// Die Zeilen als Text für eine Fehlermeldung: `+  123.4 ms  text`.
#[allow(dead_code)]
pub(crate) fn als_text(zeilen: &[(u64, String)]) -> String {
    zeilen
        .iter()
        .map(|(us, text)| format!("  +{:>8.1} ms  {text}", *us as f64 / 1000.0))
        .collect::<Vec<_>>()
        .join("\n")
}
