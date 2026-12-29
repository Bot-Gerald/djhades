//! Dateien aus dem Explorer, über der Seite losgelassen.
//!
//! Der Browser gibt seiner Seite Name und Inhalt einer abgelegten Datei, aber nie ihren Ort. Das Fenster darf ihn wissen: Die
//! Seite reicht ihm die Dateien weiter (`postMessageWithAdditionalObjects`), und es nennt ihr die Pfade. Ob die Engine sie
//! öffnen darf, sagt danach der Server, wie beim Dateifenster (`server/dateidialog.rs`).

use tracing::warn;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    ICoreWebView2, ICoreWebView2File, ICoreWebView2WebMessageReceivedEventArgs,
    ICoreWebView2WebMessageReceivedEventArgs2,
};
use webview2_com::{CoTaskMemPWSTR, WebMessageReceivedEventHandler};
use windows::core::{HSTRING, Interface, PWSTR};

use super::ADRESSE;
use crate::fenster_seite::{antwort, eigene_seite, nummer_aus};

/// Hört auf die Seite dieses Fensters.
pub(super) fn einrichten(webview: &ICoreWebView2) -> windows::core::Result<()> {
    let gesagt = WebMessageReceivedEventHandler::create(Box::new(move |webview, args| {
        let (Some(webview), Some(args)) = (webview, args) else {
            return Ok(());
        };
        // SICHERHEIT: Das Ereignisargument gilt für die Dauer des Rufs, `text` hält und befreit jeden gelieferten Text.
        let Some(nr) = nummer_aus(&text(|roh| unsafe { args.WebMessageAsJson(roh) })?) else {
            return Ok(());
        };
        // SICHERHEIT: wie oben.
        let quelle = text(|roh| unsafe { args.Source(roh) })?;
        if !ADRESSE.with(|a| a.try_borrow().is_ok_and(|a| eigene_seite(&quelle, &a))) {
            return Ok(());
        }
        // Auch ohne Pfade kommt eine Antwort: Dann fragt die Seite über das Dateifenster.
        let pfade = orte_aus(&args).unwrap_or_else(|e| {
            warn!(fehler = %e, "Orte der abgelegten Dateien nicht lesbar");
            Vec::new()
        });
        let antwort = HSTRING::from(antwort(nr, &pfade));
        // SICHERHEIT: Dieselbe WebView auf ihrem UI-Thread; `antwort` lebt bis zur Rückkehr.
        unsafe { webview.PostWebMessageAsJson(&antwort) }
    }));
    let mut token = 0;
    // SICHERHEIT: Der Handler gehört zu dieser WebView auf dem UI-Thread und hält nichts von ihr fest.
    unsafe { webview.add_WebMessageReceived(&gesagt, &mut token) }
}

/// Ein Text aus COM; sein Speicher wird auch bei einem Fehler frei.
fn text(
    hole: impl FnOnce(*mut PWSTR) -> windows::core::Result<()>,
) -> windows::core::Result<String> {
    let mut roh = PWSTR::null();
    let gelesen = hole(&mut roh);
    let text = CoTaskMemPWSTR::from(roh);
    gelesen?;
    Ok(text.to_string())
}

/// Die Orte der mitgereichten Dateien, in der Reihenfolge des Wurfs. Einer, der nicht zu lesen ist, bleibt leer und hält die
/// anderen nicht auf.
fn orte_aus(
    args: &ICoreWebView2WebMessageReceivedEventArgs,
) -> windows::core::Result<Vec<Option<String>>> {
    // SICHERHEIT: Ereignisargument und Sammlung gelten für die Dauer des Rufs, alle Ausgabezeiger zeigen auf den Stack.
    unsafe {
        let dinge = args
            .cast::<ICoreWebView2WebMessageReceivedEventArgs2>()?
            .AdditionalObjects()?;
        let mut anzahl = 0;
        dinge.Count(&mut anzahl)?;
        let ort = |i: u32| -> windows::core::Result<String> {
            let datei = dinge.GetValueAtIndex(i)?.cast::<ICoreWebView2File>()?;
            text(|roh| datei.Path(roh))
        };
        Ok((0..anzahl)
            .map(|i| {
                ort(i)
                    .inspect_err(|e| warn!(fehler = %e, "Ort einer abgelegten Datei nicht lesbar"))
                    .ok()
            })
            .collect())
    }
}
