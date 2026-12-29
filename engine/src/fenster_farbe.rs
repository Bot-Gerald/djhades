//! Die Farbe des Fensters, solange seine Seite noch nichts gemalt hat, und die seines Rahmens.
//!
//! Das Fenster steht, bevor der Browser darin lebt. Bis dahin tragen Fenster, leere Browserfläche und leeres Dokument
//! `--grund` des Themas.
//!
//! Das Thema gehört der Seite (`hades-thema` im Browserspeicher). Sie nennt es beim Laden und bei jedem Wechsel; gemerkt
//! wird es in den Einstellungen, weil der nächste Start es braucht, bevor es eine Seite gibt.

use std::cell::Cell;
use std::rc::Rc;

use tracing::warn;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_COLOR, COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK,
    COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT, ICoreWebView2, ICoreWebView2_13,
    ICoreWebView2Controller, ICoreWebView2Controller2,
};
use webview2_com::{CoTaskMemPWSTR, WebMessageReceivedEventHandler};
use windows::Win32::Foundation::{COLORREF, HWND};
use windows::Win32::Graphics::Dwm::{
    DWMWA_BORDER_COLOR, DWMWA_CAPTION_COLOR, DWMWA_TEXT_COLOR, DWMWA_USE_IMMERSIVE_DARK_MODE,
    DwmSetWindowAttribute,
};
use windows::Win32::Graphics::Gdi::{CreateSolidBrush, DeleteObject, HBRUSH, HGDIOBJ};
use windows::Win32::UI::WindowsAndMessaging as Wm;
use windows::core::{BOOL, Interface, PWSTR};

use super::FENSTER;
use crate::einstellungen;
use crate::fenster_seite::{grund, hell_aus, rahmen as farben_des_rahmens};

thread_local! {
    static HELL: Cell<bool> = const { Cell::new(false) };
}

/// Vor dem ersten eigenen Fenster: das zuletzt genannte Thema.
///
/// Die allererste Browserfläche malt WebView2 vor dem ersten Aufruf, mit dem man ihr eine Farbe geben könnte. Dafür
/// liest es diese eine Umgebungsvariable (Microsoft, `ICoreWebView2Controller2::put_DefaultBackgroundColor`).
pub(super) fn beginne(hell: bool) {
    HELL.set(hell);
    let farbe = format!("FF{:06X}", grund(hell));
    // SICHERHEIT: Unter Windows darf `set_var` auch neben anderen Threads laufen (Rust-Doku zu `std::env::set_var`).
    unsafe { std::env::set_var("WEBVIEW2_DEFAULT_BACKGROUND_COLOR", farbe) };
}

/// COLORREF ist 0x00BBGGRR.
fn colorref(rgb: u32) -> COLORREF {
    COLORREF(rgb.swap_bytes() >> 8)
}

/// Ein neuer Pinsel in der Grundfarbe. Als Klassenpinsel gehört er Windows, sonst dem Aufrufer.
pub(super) fn pinsel() -> HBRUSH {
    let farbe = colorref(grund(HELL.get()));
    // SICHERHEIT: Nur eine Zahl geht hinein; ein leerer Griff heisst „kein Pinsel“ und ist erlaubt.
    unsafe { CreateSolidBrush(farbe) }
}

/// Gibt einen Pinsel zurück, den keine Fensterklasse übernommen hat.
pub(super) fn gib_zurueck(pinsel: HBRUSH) {
    let _ = unsafe { DeleteObject(HGDIOBJ(pinsel.0)) };
}

/// Titelzeile, Rand und Fensterknöpfe im Thema der Oberfläche.
///
/// Die Farben kennt Windows 11; Windows 10 lehnt sie ab und malt mit dem ersten Wert allein eine schwarze Titelzeile. Beides ist
/// gut, darum bleibt eine Absage ohne Meldung.
pub(super) fn rahmen(hwnd: HWND) {
    let hell = HELL.get();
    let (flaeche, schrift) = farben_des_rahmens(hell);
    let dunkel = BOOL::from(!hell);
    let vier = std::mem::size_of::<u32>() as u32;
    for (was, wert) in [
        (DWMWA_USE_IMMERSIVE_DARK_MODE, dunkel.0 as u32),
        (DWMWA_CAPTION_COLOR, colorref(flaeche).0),
        (DWMWA_BORDER_COLOR, colorref(flaeche).0),
        (DWMWA_TEXT_COLOR, colorref(schrift).0),
    ] {
        // SICHERHEIT: Eigenes HWND auf seinem Thread. BOOL und COLORREF sind vier Byte; der Zeiger zeigt auf einen Stackwert, den
        // Windows im Aufruf liest.
        let _ = unsafe { DwmSetWindowAttribute(hwnd, was, (&raw const wert).cast(), vier) };
    }
}

/// Die leere Browserfläche dieses Fensters: vor dem ersten Bild der Seite, und beim Grösserziehen am Rand.
pub(super) fn auf(controller: &ICoreWebView2Controller) {
    let [_, r, g, b] = grund(HELL.get()).to_be_bytes();
    let farbe = COREWEBVIEW2_COLOR {
        A: 255,
        R: r,
        G: g,
        B: b,
    };
    // SICHERHEIT: Eigener Controller auf seinem Thread, die Farbe geht als Wert hinein.
    let gesetzt = unsafe {
        controller
            .cast::<ICoreWebView2Controller2>()
            .and_then(|c| c.SetDefaultBackgroundColor(farbe))
    };
    if let Err(e) = gesetzt {
        warn!(fehler = %e, "Leere Browserfläche behält ihre Farbe");
    }
}

/// Das leere Dokument und alles, was der Browser selbst zeichnet (Rechtsklickmenü, Auswahllisten), im Thema der
/// Oberfläche statt in dem von Windows. Gilt für alle Fenster, und das Browserprofil merkt es sich.
pub(super) fn schema(webview: &ICoreWebView2) {
    let art = if HELL.get() {
        COREWEBVIEW2_PREFERRED_COLOR_SCHEME_LIGHT
    } else {
        COREWEBVIEW2_PREFERRED_COLOR_SCHEME_DARK
    };
    // SICHERHEIT: Eigene WebView auf ihrem Thread.
    let gesetzt = unsafe {
        webview
            .cast::<ICoreWebView2_13>()
            .and_then(|w| w.Profile())
            .and_then(|p| p.SetPreferredColorScheme(art))
    };
    if let Err(e) = gesetzt {
        warn!(fehler = %e, "Der Browser behält das Farbschema von Windows");
    }
}

/// Hört auf die Seite dieses Fensters.
pub(super) fn einrichten(webview: &ICoreWebView2, hwnd: HWND) -> windows::core::Result<()> {
    let gesagt = WebMessageReceivedEventHandler::create(Box::new(move |webview, args| {
        let (Some(webview), Some(args)) = (webview, args) else {
            return Ok(());
        };
        let mut roh = PWSTR::null();
        // SICHERHEIT: COM liefert CoTaskMem-Text, dessen Halter ihn auch bei einem Fehler freigibt.
        let gelesen = unsafe { args.WebMessageAsJson(&mut roh) };
        let text = CoTaskMemPWSTR::from(roh);
        gelesen?;
        if let Some(hell) = hell_aus(&text.to_string()) {
            uebernimm(hell, &webview, hwnd);
        }
        Ok(())
    }));
    let mut token = 0;
    // SICHERHEIT: Der Handler gehört zu dieser WebView auf dem UI-Thread und hält nur das HWND als Zahl.
    unsafe { webview.add_WebMessageReceived(&gesagt, &mut token) }
}

fn uebernimm(hell: bool, webview: &ICoreWebView2, hwnd: HWND) {
    if HELL.replace(hell) != hell {
        // SICHERHEIT: Eigenes HWND auf seinem Thread. Der alte Pinsel gehört nach dem Tausch niemandem mehr.
        let alt =
            unsafe { Wm::SetClassLongPtrW(hwnd, Wm::GCLP_HBRBACKGROUND, pinsel().0 as isize) };
        gib_zurueck(HBRUSH(alt as *mut _));
        let offene: Vec<_> = FENSTER.with(|f| {
            f.try_borrow()
                .map(|f| {
                    f.fenster
                        .iter()
                        .map(|f| (f.hwnd, f.controller.as_ref().map(Rc::clone)))
                        .collect()
                })
                .unwrap_or_default()
        });
        for (hwnd, controller) in &offene {
            rahmen(*hwnd);
            if let Some(controller) = controller {
                auf(controller);
            }
        }
        schema(webview);
    }
    if let Err(e) = einstellungen::aendere(|neu| neu.dunkel = !hell) {
        warn!(fehler = %e, "Thema nicht gemerkt; der nächste Start beginnt in der alten Farbe");
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn der_pinsel_traegt_die_farbe_des_themas_richtig_herum() {
        use windows::Win32::Graphics::Gdi::{GetObjectW, LOGBRUSH};
        for (hell, soll) in [(false, 0x13_14_14), (true, 0xc7_cd_cf)] {
            HELL.set(hell);
            let griff = pinsel();
            let mut gelesen = LOGBRUSH::default();
            // SICHERHEIT: Eigener Griff, der Zeiger zeigt auf einen Stackwert der genannten Grösse.
            let n = unsafe {
                GetObjectW(
                    HGDIOBJ(griff.0),
                    std::mem::size_of::<LOGBRUSH>() as i32,
                    Some((&raw mut gelesen).cast()),
                )
            };
            assert_ne!(n, 0);
            assert_eq!(gelesen.lbColor, COLORREF(soll));
            gib_zurueck(griff);
        }
    }
}
