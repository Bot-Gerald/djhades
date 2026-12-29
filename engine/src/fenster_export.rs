//! Speichern-Dialog fuer bestaetigte Exportkopien im WebView-Fenster.
use std::cell::{Cell, RefCell};
use std::os::windows::io::AsRawHandle;
use std::path::Path;
use std::rc::Rc;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_DOWNLOAD_STATE, COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED,
    COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED, ICoreWebView2, ICoreWebView2_4, ICoreWebView2Deferral,
    ICoreWebView2DownloadStartingEventArgs,
};
use webview2_com::{CoTaskMemPWSTR, DownloadStartingEventHandler, StateChangedEventHandler};
use windows::Win32::Foundation::HANDLE;
use windows::Win32::Foundation::{HWND, LPARAM, WPARAM};
use windows::Win32::Storage::FileSystem::{BY_HANDLE_FILE_INFORMATION, GetFileInformationByHandle};
use windows::Win32::UI::WindowsAndMessaging::PostMessageW;
use windows::core::{HSTRING, Interface, PCWSTR, PWSTR};

use crate::fenster_seite::{KOPIE_IST_ORIGINAL, kopie_meldung, quellpfad};

pub(super) const DIALOG_NACHRICHT: u32 = 0x8000 + 203;
type DialogArbeit = Box<dyn FnOnce()>;
struct DialogDeferral(ICoreWebView2Deferral);
impl Drop for DialogDeferral {
    fn drop(&mut self) {
        // SICHERHEIT: Auch abgewiesene Nachrichten beenden ihre eigene COM-Deferral.
        unsafe {
            let _ = self.0.Complete();
        }
    }
}
thread_local! {
    static WARTEND: RefCell<Vec<DialogArbeit>> = const {RefCell::new(Vec::new())};
    static DIALOG_OFFEN: Cell<bool> = const {Cell::new(false)};
}
pub(super) fn abarbeiten() {
    if DIALOG_OFFEN.with(|d| d.replace(true)) {
        return;
    }
    loop {
        let arbeit = WARTEND.with(|w| w.borrow_mut().pop());
        let Some(arbeit) = arbeit else {
            break;
        };
        arbeit();
    }
    DIALOG_OFFEN.with(|d| d.set(false));
}
use windows::Win32::UI::Controls::Dialogs::{
    CommDlgExtendedError, GetSaveFileNameW, OFN_EXPLORER, OFN_NOCHANGEDIR, OFN_OVERWRITEPROMPT,
    OFN_PATHMUSTEXIST, OPENFILENAMEW,
};

fn melde(
    webview: &ICoreWebView2,
    uri: &str,
    phase: &str,
    bytes: u64,
    grund: &str,
) -> windows::core::Result<()> {
    let text = HSTRING::from(kopie_meldung(uri, phase, bytes, grund));
    // SICHERHEIT: dieselbe WebView auf ihrem UI-Thread; HSTRING lebt bis zur Rueckkehr.
    unsafe { webview.PostWebMessageAsJson(&text) }
}

fn file_identity(path: &Path) -> Option<(u32, u32, u32)> {
    let file = std::fs::File::open(path).ok()?;
    let mut info = BY_HANDLE_FILE_INFORMATION::default();
    // SICHERHEIT: Das gehaltene File und sein Ausgabezeiger leben bis zur Rueckkehr.
    unsafe {
        GetFileInformationByHandle(HANDLE(file.as_raw_handle()), &mut info).ok()?;
    }
    Some((
        info.dwVolumeSerialNumber,
        info.nFileIndexHigh,
        info.nFileIndexLow,
    ))
}

pub(super) fn einrichten(webview: &ICoreWebView2, hwnd: HWND) -> windows::core::Result<()> {
    let download = DownloadStartingEventHandler::create(Box::new(move |sender, args| {
        let (Some(webview), Some(args)) = (sender, args) else {
            return Ok(());
        };
        let cancel = args.clone();
        let deferral = DialogDeferral(unsafe { args.GetDeferral()? });
        WARTEND.with(|w| {
            w.borrow_mut().push(Box::new(move || {
                if let Err(e) = speichern(&webview, &args, hwnd) {
                    unsafe {
                        let _ = args.SetCancel(true);
                    }
                    tracing::warn!(fehler=%e,"Exportdialog fehlgeschlagen");
                    // Die Karte erhaelt auch bei einem nativen API-Fehler sofort einen Grund.
                    unsafe {
                        if let Ok(operation) = args.DownloadOperation() {
                            let mut raw = PWSTR::null();
                            let gelesen = operation.Uri(&mut raw);
                            let adresse = CoTaskMemPWSTR::from(raw);
                            if gelesen.is_ok() {
                                let _ = melde(
                                    &webview,
                                    &adresse.to_string(),
                                    "fehler",
                                    0,
                                    &e.to_string(),
                                );
                            }
                        }
                    }
                }
                drop(deferral);
            }))
        });
        // SICHERHEIT: nur eine eigene Nachricht, kein Zeiger im LPARAM.
        if let Err(e) = unsafe { PostMessageW(Some(hwnd), DIALOG_NACHRICHT, WPARAM(0), LPARAM(0)) }
        {
            unsafe {
                let _ = cancel.SetCancel(true);
            }
            WARTEND.with(|w| {
                w.borrow_mut().pop();
            });
            return Err(e);
        }
        Ok(())
    }));
    let mut token = 0;
    // SICHERHEIT: Registrierung auf der WebView des aufrufenden Fensterthreads.
    unsafe {
        webview
            .cast::<ICoreWebView2_4>()?
            .add_DownloadStarting(&download, &mut token)
    }
}

fn speichern(
    webview: &ICoreWebView2,
    args: &ICoreWebView2DownloadStartingEventArgs,
    hwnd: HWND,
) -> windows::core::Result<()> {
    // SICHERHEIT: COM-Ereignis und alle Zeiger bleiben auf dem UI-Thread.
    unsafe {
        let operation = args.DownloadOperation()?;
        let mut raw = PWSTR::null();
        let gelesen = operation.Uri(&mut raw);
        let adresse = CoTaskMemPWSTR::from(raw);
        gelesen?;
        let uri = adresse.to_string();
        let Some(quelle) = quellpfad(&uri) else {
            return Ok(());
        };
        let Ok(adresse) = uri.parse::<axum::http::Uri>() else {
            return Ok(());
        };
        if adresse.host() != Some("127.0.0.1") || adresse.path() != "/exporte/datei" {
            return Ok(());
        }
        args.SetHandled(true)?;
        let name = Path::new(&quelle)
            .file_name()
            .unwrap_or_default()
            .to_string_lossy();
        let mut auswahl = vec![0u16; 32768];
        for (nach, von) in auswahl.iter_mut().zip(name.encode_utf16()) {
            *nach = von;
        }
        let titel = HSTRING::from("Exportkopie speichern");
        let mut dialog = OPENFILENAMEW {
            lStructSize: std::mem::size_of::<OPENFILENAMEW>() as u32,
            hwndOwner: hwnd,
            lpstrFile: PWSTR(auswahl.as_mut_ptr()),
            nMaxFile: auswahl.len() as u32,
            lpstrTitle: PCWSTR(titel.as_ptr()),
            Flags: OFN_EXPLORER | OFN_NOCHANGEDIR | OFN_OVERWRITEPROMPT | OFN_PATHMUSTEXIST,
            ..Default::default()
        };
        if !GetSaveFileNameW(&mut dialog).as_bool() {
            args.SetCancel(true)?;
            // windows 0.62: `COMMON_DLG_ERRORS(pub u32)`; 0 heisst „abgebrochen“, sonst CDERR_*/FNERR_*.
            let code = CommDlgExtendedError().0;
            return melde(
                webview,
                &uri,
                if code == 0 { "abgebrochen" } else { "fehler" },
                0,
                &format!("Dateidialog: {code}"),
            );
        }
        let ende = auswahl
            .iter()
            .position(|&c| c == 0)
            .unwrap_or(auswahl.len());
        let ziel = String::from_utf16_lossy(&auswahl[..ende]);
        if file_identity(Path::new(&quelle))
            .zip(file_identity(Path::new(&ziel)))
            .is_some_and(|(a, b)| a == b)
            || std::fs::canonicalize(&quelle)
                .ok()
                .zip(std::fs::canonicalize(&ziel).ok())
                .is_some_and(|(a, b)| a == b)
        {
            args.SetCancel(true)?;
            return melde(webview, &uri, "fehler", 0, KOPIE_IST_ORIGINAL);
        }
        args.SetResultFilePath(PCWSTR(auswahl.as_ptr()))?;
        let webview = webview.clone();
        let token = Rc::new(Cell::new(0i64));
        let rueckruf_token = Rc::clone(&token);
        let fertig = StateChangedEventHandler::create(Box::new(move |sender, _| {
            let Some(operation) = sender else {
                return Ok(());
            };
            let mut state = COREWEBVIEW2_DOWNLOAD_STATE::default();
            operation.State(&mut state)?;
            if state == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED
                || state == COREWEBVIEW2_DOWNLOAD_STATE_INTERRUPTED
            {
                operation.remove_StateChanged(rueckruf_token.get())?;
                let bytes = std::fs::metadata(&ziel).map_or(0, |m| m.len());
                melde(
                    &webview,
                    &uri,
                    if state == COREWEBVIEW2_DOWNLOAD_STATE_COMPLETED {
                        "gespeichert"
                    } else {
                        "fehler"
                    },
                    bytes,
                    "Download im Fenster unterbrochen",
                )?;
            }
            Ok(())
        }));
        let mut event_token = 0;
        operation.add_StateChanged(&fertig, &mut event_token)?;
        token.set(event_token);
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn kopie_erkennt_auch_hardlinks_auf_das_original() {
        let o = crate::testordner::Testordner::neu("kopie-identitaet");
        let original = o.pfad().join("original.wav");
        let link = o.pfad().join("link.wav");
        let andere = o.pfad().join("andere.wav");
        std::fs::write(&original, b"original").unwrap();
        std::fs::hard_link(&original, &link).unwrap();
        std::fs::write(&andere, b"original").unwrap();
        assert_eq!(file_identity(&original), file_identity(&link));
        assert_ne!(file_identity(&original), file_identity(&andere));
    }
}
