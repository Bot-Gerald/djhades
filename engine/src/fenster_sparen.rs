//! Ist die App klein, geben ihre Seiten Speicher her.
//!
//! Steht kein eigenes Fenster mehr auf dem Schirm (Pult und Zusatzfenster verkleinert) und bleibt das [`NACH_MS`] lang so,
//! schaltet jede WebView auf niedrigen Speicherbedarf (`MemoryUsageTargetLevel`). Ihre Skripte laufen weiter, also auch die
//! Autosicherung und die Leitung zur Engine; der Ton kommt ohnehin aus einem anderen Prozessteil. Sobald eines der Fenster
//! wieder da ist, gilt sofort wieder der volle Bedarf: Von selbst stellt WebView2 ihn nicht zurück (Microsoft,
//! „ICoreWebView2_19“). `SetIsVisible(false)` bekommt das Pult nie.

use std::cell::Cell;

use tracing::{info, warn};
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW,
    COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL, ICoreWebView2_19, ICoreWebView2Controller,
};
use windows::Win32::UI::WindowsAndMessaging as Wm;
use windows::core::Interface;

use super::{Sichtstand, ist_hauptfenster, sichtstaende};

/// So lange muss die App klein sein. Wer nur kurz nachsieht, was dahinter liegt, merkt nichts.
const NACH_MS: u32 = 30_000;
/// Die Nummer der Uhr; sie hängt am Pult, das länger lebt als jedes Zusatzfenster.
pub(super) const UHR: usize = 1;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Lage {
    Voll,
    /// Alles ist klein, die Uhr läuft.
    Wartet,
    Spart,
}

thread_local! {
    static LAGE: Cell<Lage> = const { Cell::new(Lage::Voll) };
}

/// Ein eigenes Fenster bekam eine neue Größe (`WM_SIZE`); `klein`.
pub(super) fn groesse_geaendert(klein: bool) {
    // Der Alltag, bei einem Zug je Pixel.
    if !klein && LAGE.get() == Lage::Voll {
        return;
    }
    let Some(bestand) = sichtstaende() else {
        return;
    };
    let Some(pult) = bestand.iter().find(|f| ist_hauptfenster(f.nummer)) else {
        return;
    };
    if klein {
        if LAGE.get() == Lage::Voll && alles_klein(&bestand) {
            // SICHERHEIT: Eigenes HWND auf seinem Thread, ohne Rückruf: Die Uhr meldet sich als WM_TIMER bei ihm.
            let gestellt = unsafe { Wm::SetTimer(Some(pult.hwnd), UHR, NACH_MS, None) };
            LAGE.set(if gestellt == 0 {
                Lage::Voll
            } else {
                Lage::Wartet
            });
        }
        return;
    }
    // SICHERHEIT: Die eigene Uhr am eigenen Fenster.
    let _ = unsafe { Wm::KillTimer(Some(pult.hwnd), UHR) };
    if LAGE.replace(Lage::Voll) == Lage::Spart {
        stelle(&bestand, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_NORMAL);
    }
}

/// Die Uhr am Pult ist abgelaufen.
pub(super) fn uhr_abgelaufen() {
    let Some(bestand) = sichtstaende() else {
        return;
    };
    if let Some(pult) = bestand.iter().find(|f| ist_hauptfenster(f.nummer)) {
        // SICHERHEIT: Wie oben. Ohne das klingelte sie alle dreißig Sekunden wieder.
        let _ = unsafe { Wm::KillTimer(Some(pult.hwnd), UHR) };
    }
    if LAGE.get() != Lage::Wartet {
        return;
    }
    if !alles_klein(&bestand) {
        LAGE.set(Lage::Voll);
        return;
    }
    LAGE.set(Lage::Spart);
    stelle(&bestand, COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW);
}

/// Ob keines der Fenster zu sehen ist.
fn alles_klein(bestand: &[Sichtstand]) -> bool {
    nichts_zu_sehen(bestand.iter().map(|f| {
        // SICHERHEIT: Eigenes lebendes HWND aus dem Schnappschuss, reine Abfragen.
        unsafe {
            (
                Wm::IsWindowVisible(f.hwnd).as_bool(),
                Wm::IsIconic(f.hwnd).as_bool(),
            )
        }
    }))
}

/// Die Regel ohne Win32, je Fenster (sichtbar, verkleinert). Ein Zusatzfenster im Bau ist noch nicht sichtbar und zählt nicht.
fn nichts_zu_sehen(fenster: impl IntoIterator<Item = (bool, bool)>) -> bool {
    fenster
        .into_iter()
        .all(|(sichtbar, verkleinert)| !sichtbar || verkleinert)
}

/// Stellt jede Seite und schreibt eine Zeile.
fn stelle(bestand: &[Sichtstand], stufe: COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL) {
    let mut seiten = 0u32;
    for controller in bestand.iter().filter_map(|f| f.controller.as_deref()) {
        match stelle_seite(controller, stufe) {
            Ok(()) => seiten += 1,
            Err(e) => warn!(fehler = %e, "Speicherbedarf der Seite nicht stellbar"),
        }
    }
    let spart = stufe == COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL_LOW;
    info!(
        seiten,
        spart,
        "{}",
        if spart {
            "App verkleinert: Die Seiten geben Speicher her"
        } else {
            "App wieder da: Die Seiten haben wieder vollen Speicher"
        }
    );
}

fn stelle_seite(
    controller: &ICoreWebView2Controller,
    stufe: COREWEBVIEW2_MEMORY_USAGE_TARGET_LEVEL,
) -> windows::core::Result<()> {
    // SICHERHEIT: Eigener lebender Controller auf seinem UI-Thread, ausserhalb jedes TLS-Borrows; der Rc im Schnappschuss hält
    // ihn über den Aufruf. Eine ältere Laufzeit kennt die Schnittstelle nicht, dann bleibt es beim Fehler.
    unsafe {
        controller
            .CoreWebView2()?
            .cast::<ICoreWebView2_19>()?
            .SetMemoryUsageTargetLevel(stufe)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gespart_wird_erst_wenn_kein_fenster_mehr_zu_sehen_ist() {
        const OFFEN: (bool, bool) = (true, false);
        const KLEIN: (bool, bool) = (true, true);
        const IM_BAU: (bool, bool) = (false, false);
        assert!(nichts_zu_sehen([KLEIN]));
        assert!(nichts_zu_sehen([KLEIN, KLEIN, IM_BAU]));
        assert!(!nichts_zu_sehen([OFFEN]));
        // Das Pult ist klein, die 3D-Ansicht auf dem zweiten Schirm steht noch: Sie teilt sich mit ihm den Prozess.
        assert!(!nichts_zu_sehen([KLEIN, OFFEN]));
    }
}
