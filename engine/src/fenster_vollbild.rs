//! Der ganze Schirm: Füllt ein Element der Seite den Bildschirm (`requestFullscreen`), tut es auch das Fenster.
//!
//! WebView2 füllt dabei nur die eigene Fläche und sagt es mit `ContainsFullScreenElementChanged`; Titelzeile, Rahmen und
//! Taskleiste sind Sache des Programms. Hier legt das Fenster seinen Rahmen ab und bekommt den ganzen Schirm, auf dem es
//! liegt. Ändert sich dabei der Schirm oder sein Maßstab, füllt es ihn weiter.
//!
//! Wie alles in `fenster.rs` läuft es nur auf dem Fensterthread.

use std::cell::{Cell, RefCell};

use tracing::{info, warn};
use webview2_com::ContainsFullScreenElementChangedEventHandler;
use webview2_com::Microsoft::Web::WebView2::Win32::ICoreWebView2;
use windows::Win32::Foundation::{HWND, RECT};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::UI::WindowsAndMessaging as Wm;
use windows::core::BOOL;

struct Vorher {
    hwnd: HWND,
    stil: isize,
    lage: Wm::WINDOWPLACEMENT,
    rahmen: RECT,
    schirm: RECT,
}

thread_local! {
    static GEFUELLT: RefCell<Vec<Vorher>> = const { RefCell::new(Vec::new()) };
    /// Das Fenster kehrt gerade an seinen Platz zurück. Wechselt dabei der Maßstab, gilt die Lage, die hier gesetzt wird.
    static KEHRT_ZURUECK: Cell<bool> = const { Cell::new(false) };
}

/// Der ganze Schirm, auf dem dieses Fenster liegt.
fn schirm_von(hwnd: HWND) -> Option<RECT> {
    let mut schirm = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SICHERHEIT: Eigenes HWND auf seinem Thread; der Zeiger zeigt auf einen Stackwert dieser Funktion.
    let da = unsafe {
        GetMonitorInfoW(
            MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
            &mut schirm,
        )
    };
    da.as_bool().then_some(schirm.rcMonitor)
}

/// Legt das Fenster auf dieses Rechteck.
fn lege(hwnd: HWND, r: RECT, wie: Wm::SET_WINDOW_POS_FLAGS) -> windows::core::Result<()> {
    // SICHERHEIT: Eigenes HWND auf seinem Thread, nur Zahlen. Kein TLS ist geliehen, während Windows zurückruft.
    unsafe {
        Wm::SetWindowPos(
            hwnd,
            None,
            r.left,
            r.top,
            r.right.saturating_sub(r.left),
            r.bottom.saturating_sub(r.top),
            wie | Wm::SWP_NOOWNERZORDER,
        )
    }
}

/// Auflösung oder Maßstab haben gewechselt. Füllt das Fenster den Schirm, füllt es auch den neuen; was Windows als Größe
/// vorschlägt, wäre die alte mal dem neuen Maßstab. `false`: Es füllt ihn nicht, und der Vorschlag gilt.
pub(super) fn folgt_dem_schirm(hwnd: HWND) -> bool {
    if !fuellt(hwnd) {
        return false;
    }
    if !KEHRT_ZURUECK.get()
        && let Some(schirm) = schirm_von(hwnd)
        && let Err(e) = lege(hwnd, schirm, Wm::SWP_NOZORDER | Wm::SWP_NOACTIVATE)
    {
        warn!(fehler = %e, "Das Fenster folgt dem neuen Schirm nicht");
    }
    true
}

pub(super) fn vergiss(hwnd: HWND) {
    GEFUELLT.with(|g| {
        if let Ok(mut g) = g.try_borrow_mut() {
            g.retain(|v| v.hwnd != hwnd);
        }
    });
}

/// Der Stil ohne Rahmen. Auch „maximiert“ muss weg: Sonst liesse Windows die Taskleiste davor stehen.
fn ohne_rahmen(stil: isize) -> isize {
    stil & !((Wm::WS_OVERLAPPEDWINDOW | Wm::WS_MAXIMIZE).0 as isize)
}

/// Füllt dieses Fenster gerade den Schirm? Dann ist sein Mass das des Schirms und kein Platz, den man sich merkt.
pub(super) fn fuellt(hwnd: HWND) -> bool {
    GEFUELLT.with(|g| {
        g.try_borrow()
            .is_ok_and(|g| g.iter().any(|v| v.hwnd == hwnd))
    })
}

/// Hört auf die Seite dieses Fensters. Geht das nicht, füllt sie nur das Fenster; mehr hängt nicht daran.
pub(super) fn einrichten(webview: &ICoreWebView2, hwnd: HWND) {
    let gewechselt =
        ContainsFullScreenElementChangedEventHandler::create(Box::new(move |webview, _args| {
            let Some(webview) = webview else {
                return Ok(());
            };
            let mut da = BOOL::from(false);
            // SICHERHEIT: Eigene WebView auf ihrem Thread; der Zeiger zeigt auf einen Stackwert dieses Rufs.
            unsafe { webview.ContainsFullScreenElement(&mut da)? };
            if da.as_bool() {
                fuelle(hwnd);
            } else {
                stelle_zurueck(hwnd);
            }
            Ok(())
        }));
    let mut token = 0;
    // SICHERHEIT: Eigene WebView auf ihrem Thread; der Handler hält nur das HWND.
    if let Err(e) = unsafe { webview.add_ContainsFullScreenElementChanged(&gewechselt, &mut token) }
    {
        warn!(fehler = %e, "Der ganze Schirm bleibt ein ganzes Fenster");
    }
}

fn fuelle(hwnd: HWND) {
    if fuellt(hwnd) {
        return;
    }
    let mut rahmen = RECT::default();
    let mut lage = Wm::WINDOWPLACEMENT {
        length: std::mem::size_of::<Wm::WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    // SICHERHEIT: Eigenes HWND auf seinem Thread; die Zeiger zeigen auf Stackwerte dieser Funktion.
    let gelesen = unsafe {
        Wm::GetWindowPlacement(hwnd, &mut lage).and(Wm::GetWindowRect(hwnd, &mut rahmen))
    };
    let (Ok(()), Some(schirm)) = (gelesen, schirm_von(hwnd)) else {
        warn!("Lage oder Schirm des Fensters sind nicht zu lesen, es bleibt im Rahmen");
        return;
    };
    // SICHERHEIT: Eigenes HWND auf seinem Thread, gelesen wird eine Zahl.
    let stil = unsafe { Wm::GetWindowLongPtrW(hwnd, Wm::GWL_STYLE) };
    // Schon vor der neuen Grösse: `WM_SIZE` kommt noch während des Rufs, und `merke_platz` fragt danach.
    GEFUELLT.with(|g| {
        g.borrow_mut().push(Vorher {
            hwnd,
            stil,
            lage,
            rahmen,
            schirm,
        });
    });
    // SICHERHEIT: Eigenes HWND auf seinem Thread, nur Zahlen. Kein TLS ist geliehen, während Windows zurückruft.
    unsafe { Wm::SetWindowLongPtrW(hwnd, Wm::GWL_STYLE, ohne_rahmen(stil)) };
    match lege(hwnd, schirm, Wm::SWP_FRAMECHANGED) {
        Ok(()) => info!(?schirm, "Das Fenster füllt den Schirm"),
        Err(e) => {
            warn!(fehler = %e, "Der ganze Schirm liess sich nicht füllen");
            stelle_zurueck(hwnd);
        }
    }
}

fn stelle_zurueck(hwnd: HWND) {
    let vorher = GEFUELLT.with(|g| {
        g.borrow()
            .iter()
            .find(|v| v.hwnd == hwnd)
            .map(|v| (v.stil, v.lage, v.rahmen, v.schirm))
    });
    let Some((stil, lage, rahmen, schirm)) = vorher else {
        return;
    };
    let maximiert = lage.showCmd == Wm::SW_SHOWMAXIMIZED.0 as u32;
    let derselbe_schirm = schirm_von(hwnd) == Some(schirm);
    KEHRT_ZURUECK.set(true);
    // SICHERHEIT: Eigenes HWND auf seinem Thread; `lage` ist die Kopie, die Windows selbst ausgefüllt hat.
    let gesetzt = unsafe {
        Wm::SetWindowLongPtrW(hwnd, Wm::GWL_STYLE, stil & !(Wm::WS_MAXIMIZE.0 as isize));
        // Vom ganzen Schirm gleich zu maximiert; `SetWindowPlacement` allein ginge über die normale Grösse, und das zuckte.
        if maximiert {
            let _ = Wm::ShowWindow(hwnd, Wm::SW_SHOWMAXIMIZED);
        }
        Wm::SetWindowPlacement(hwnd, &lage).and(Wm::SetWindowPos(
            hwnd,
            None,
            0,
            0,
            0,
            0,
            Wm::SWP_NOMOVE
                | Wm::SWP_NOSIZE
                | Wm::SWP_NOZORDER
                | Wm::SWP_NOOWNERZORDER
                | Wm::SWP_FRAMECHANGED,
        ))
    };
    let gesetzt = match gesetzt {
        Ok(()) if !maximiert && derselbe_schirm => lege(hwnd, rahmen, Wm::SWP_NOZORDER),
        sonst => sonst,
    };
    KEHRT_ZURUECK.set(false);
    if let Err(e) = gesetzt {
        warn!(fehler = %e, "Das Fenster steht nach dem ganzen Schirm nicht wieder an seinem Platz");
    }
    vergiss(hwnd);
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn im_ganzen_schirm_bleibt_kein_rahmen_und_nichts_maximiert() {
        let bleibt = Wm::WS_VISIBLE | Wm::WS_CLIPCHILDREN;
        for rahmen in [
            Wm::WS_OVERLAPPEDWINDOW,
            Wm::WS_OVERLAPPEDWINDOW | Wm::WS_MAXIMIZE,
        ] {
            let stil = (rahmen | bleibt).0 as isize;
            assert_eq!(ohne_rahmen(stil), bleibt.0 as isize);
        }
    }

    /// Merkt vor, dass dieses Fenster den Schirm füllt, ohne Windows zu fragen.
    fn als_gefuellt(hwnd: HWND) {
        GEFUELLT.with(|g| {
            g.borrow_mut().push(Vorher {
                hwnd,
                stil: 0,
                lage: Wm::WINDOWPLACEMENT::default(),
                rahmen: RECT::default(),
                schirm: RECT::default(),
            });
        });
    }

    #[test]
    fn ein_zerstoertes_fenster_bleibt_nicht_vorgemerkt() {
        let (eines, zweites) = (HWND(0x1234 as *mut _), HWND(0x5678 as *mut _));
        als_gefuellt(eines);
        als_gefuellt(zweites);
        vergiss(eines);
        assert!(!fuellt(eines) && fuellt(zweites));
        assert!(
            !folgt_dem_schirm(eines),
            "sonst gälte für ein gewöhnliches Fenster der Vorschlag von Windows nicht"
        );
    }

    #[test]
    fn ein_fremdes_fenster_fuellt_keinen_schirm() {
        let eines = HWND(0x1234 as *mut _);
        assert!(!fuellt(eines));
        als_gefuellt(eines);
        assert!(fuellt(eines));
        assert!(!fuellt(HWND(0x5678 as *mut _)));
        GEFUELLT.with(|g| g.borrow_mut().clear());
    }
}
