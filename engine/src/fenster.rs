//! Das Anwendungsfenster: DJ HADES als eigenständiges Programm.
//!
//! Steuer-Pfad, eigener Thread. Der Audio-Callback sieht davon nichts.
//!
//! # Zum `unsafe`
//!
//! WebView2 ist eine COM-Schnittstelle, und ein Fenster entsteht unter Windows über Win32. Beides geht nicht ohne `unsafe`.

#![cfg(windows)]

#[path = "fenster_einwurf.rs"]
mod einwurf;
#[path = "fenster_export.rs"]
mod exportdialog;
#[path = "fenster_farbe.rs"]
mod farbe;
#[path = "fenster_sparen.rs"]
mod sparen;
#[path = "fenster_vollbild.rs"]
mod vollbild;

use std::cell::{Cell, RefCell};
use std::rc::{Rc, Weak};
use std::sync::mpsc;
use std::time::Instant;

use tracing::{info, warn};
use webview2_com::Microsoft::Web::WebView2::Win32::CreateCoreWebView2EnvironmentWithOptions;
use webview2_com::Microsoft::Web::WebView2::Win32::{
    COREWEBVIEW2_BOUNDS_MODE, COREWEBVIEW2_BOUNDS_MODE_USE_RAW_PIXELS,
    COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC, COREWEBVIEW2_PROCESS_FAILED_KIND,
    COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED,
    COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED, COREWEBVIEW2_PROCESS_FAILED_REASON,
    ICoreWebView2, ICoreWebView2Controller, ICoreWebView2Controller3, ICoreWebView2Deferral,
    ICoreWebView2Environment, ICoreWebView2NewWindowRequestedEventArgs,
    ICoreWebView2NewWindowRequestedEventArgs2, ICoreWebView2ProcessFailedEventArgs2,
    ICoreWebView2Settings8,
};
use webview2_com::{
    CoTaskMemPWSTR, CreateCoreWebView2ControllerCompletedHandler,
    CreateCoreWebView2EnvironmentCompletedHandler, NewWindowRequestedEventHandler,
    ProcessFailedEventHandler, RasterizationScaleChangedEventHandler,
    WindowCloseRequestedEventHandler,
};
use windows::Win32::Foundation::{
    E_FAIL, GetLastError, HINSTANCE, HWND, LPARAM, LRESULT, RECT, SetLastError, WIN32_ERROR, WPARAM,
};
use windows::Win32::Graphics::Dwm::{DWMWA_CLOAKED, DwmGetWindowAttribute};
use windows::Win32::Graphics::Gdi::{
    GetMonitorInfoW, MONITOR_DEFAULTTONEAREST, MONITORINFO, MonitorFromWindow,
};
use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx, CoUninitialize};
use windows::Win32::System::LibraryLoader::GetModuleHandleW;
use windows::Win32::UI::HiDpi;
use windows::Win32::UI::WindowsAndMessaging as Wm;
use windows::core::{HSTRING, Interface, PCWSTR, PWSTR, w};

use crate::einstellungen::{self, Fensterplatz};
use crate::fenster_seite::Neuladungen;
use crate::sprache::schirm;

/// Anfangsgrösse des Fensters samt Rahmen, in DIP (96 dpi).
///
/// Breit genug für zwei Decks nebeneinander samt Mixer — darunter bricht das Gitter
/// der Oberfläche um, und man sieht die Decks untereinander. Auf dem Monitor wird
/// daraus `wert * dpi / 96`, höchstens sein Arbeitsbereich: bei 125 % also 1800 ×
/// 1200 Pixel, auf einem 1920 × 1080 grossen Schirm mit Taskleiste 1800 × 1032.
const BREITE: i32 = 1440;
const HOEHE: i32 = 960;

/// Innenfläche eines Zusatzfensters, wenn `window.open` keine Grösse nennt,
/// in DIP — dieselbe, die die Oberfläche für den Schnitt anfordert.
const ZUSATZ_BREITE: i32 = 1200;
const ZUSATZ_HOEHE: i32 = 760;

// COM-Besitz bleibt im UI-Thread. USERDATA ist nur eine positive Nummer, niemals
// ein Zeiger.
const HAUPTFENSTER: usize = 1;
const SCHLIESSEN: u32 = Wm::WM_APP + 1;
/// Eine eingereihte Verdeckungsprüfung. Frei: Schliessen ist `WM_APP + 1`, der
/// Exportdialog `WM_APP + 203` (`fenster_export.rs`).
const VERDECKUNG_PRUEFEN: u32 = Wm::WM_APP + 2;
/// Der Seitenprozess dieses Fensters ist weg; `lParam` ist eine [`Rettung`].
const SEITE_RETTEN: u32 = Wm::WM_APP + 3;

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Rettung {
    /// Die Seite im selben Fenster neu laden.
    Neuladen,
    /// Hier hilft kein Neuladen: die Oberfläche im Standardbrowser öffnen.
    Browser,
}

/// Welche Art von Prozessende welche Rettung braucht. `None` heisst nur protokollieren: GPU- und Hilfsprozesse
/// startet WebView2 selbst neu, und eine Seite, die gerade nicht antwortet, kann noch rechnen.
fn rettung_fuer(art: COREWEBVIEW2_PROCESS_FAILED_KIND) -> Option<Rettung> {
    match art {
        COREWEBVIEW2_PROCESS_FAILED_KIND_RENDER_PROCESS_EXITED => Some(Rettung::Neuladen),
        COREWEBVIEW2_PROCESS_FAILED_KIND_BROWSER_PROCESS_EXITED => Some(Rettung::Browser),
        _ => None,
    }
}

/// Art des Prozessendes als Wort. Die Zahlen stehen in `COREWEBVIEW2_PROCESS_FAILED_KIND`.
fn prozessart(art: COREWEBVIEW2_PROCESS_FAILED_KIND) -> &'static str {
    match art.0 {
        0 => "Browserprozess beendet",
        1 => "Seitenprozess beendet",
        2 => "Seite antwortet nicht",
        3 => "Teilseite beendet",
        4 => "Hilfsprozess beendet",
        5 => "Sandboxprozess beendet",
        6 => "GPU-Prozess beendet",
        _ => "anderer Prozess beendet",
    }
}

/// Grund des Prozessendes als Wort. Die Zahlen stehen in `COREWEBVIEW2_PROCESS_FAILED_REASON`.
fn prozessgrund(grund: Option<COREWEBVIEW2_PROCESS_FAILED_REASON>) -> &'static str {
    match grund.map(|g| g.0) {
        Some(0) => "unerwartet",
        Some(1) => "antwortet nicht",
        Some(2) => "von aussen beendet",
        Some(3) => "abgestürzt",
        Some(4) => "Start gescheitert",
        Some(5) => "Speicher voll",
        Some(6) => "Profil gelöscht",
        _ => "nicht genannt",
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Fensterart {
    Haupt,
    Popup,
}

struct EigenesFenster {
    nummer: usize,
    hwnd: HWND,
    art: Fensterart,
    controller: Option<Rc<ICoreWebView2Controller>>,
    auftrag: Option<Rc<PopupAuftrag>>,
    /// Das Deck einer 3D-Ansicht aus der Adresse des Popups (`welle3d_deck`), sonst
    /// `None` – das Pult und alle übrigen Popups. Nur 3D-Fenster werden je verborgen.
    ansicht3d: Option<char>,
    /// Der zuletzt gesetzte Stand: `true` heisst `SetIsVisible(false)`.
    verborgen: bool,
    neuladungen: Neuladungen,
}

struct Fensterbestand {
    fenster: Vec<EigenesFenster>,
    naechste: usize,
    schliesst: bool,
    haupt_zerstoert: bool,
    bauten: usize,
    abschlussfehler: bool,
}

impl Fensterbestand {
    const fn neu() -> Self {
        Self {
            fenster: Vec::new(),
            naechste: 2,
            schliesst: false,
            haupt_zerstoert: false,
            bauten: 0,
            abschlussfehler: false,
        }
    }

    fn neue_nummer(&mut self) -> Option<usize> {
        if self.schliesst {
            return None;
        }
        let nummer = self.naechste;
        self.naechste = nummer
            .checked_add(1)
            .filter(|&n| n <= isize::MAX as usize)?;
        Some(nummer)
    }

    fn bau_begonnen(&mut self) -> bool {
        if self.schliesst {
            return false;
        }
        let Some(n) = self.bauten.checked_add(1) else {
            return false;
        };
        self.bauten = n;
        true
    }

    fn bau_beendet(&mut self) -> Option<bool> {
        self.bauten = self.bauten.checked_sub(1)?;
        Some(self.haupt_zerstoert && self.bauten == 0)
    }

    fn frischer_bestand(&mut self) -> Option<bool> {
        if !self.fenster.is_empty() || self.bauten != 0 {
            return None;
        }
        if self.abschlussfehler {
            // Entfernte Besitzer mit fehlgeschlagenem Ende sind nicht bewiesen
            // terminal. Ein spaeterer oeffne darf sie nicht still ueberspringen.
            self.schliesst = true;
            return Some(true);
        }
        self.schliesst = false;
        self.haupt_zerstoert = false;
        self.abschlussfehler = false;
        // Popupnummern bleiben monoton; alte Close-Nachrichten koennen keine
        // spaeter neu erzeugte Popupnummer erben.
        Some(false)
    }

    fn finde(&self, hwnd: HWND, nummer: usize) -> Option<&EigenesFenster> {
        self.fenster
            .iter()
            .find(|f| f.hwnd == hwnd && f.nummer == nummer)
    }

    fn entferne(&mut self, hwnd: HWND, nummer: usize) -> Option<EigenesFenster> {
        let index = self
            .fenster
            .iter()
            .position(|f| f.hwnd == hwnd && f.nummer == nummer)?;
        Some(self.fenster.remove(index))
    }

    fn naechstes_zum_schliessen(&mut self) -> Option<EigenesFenster> {
        // Popups vor dem Hauptcontroller schliessen, auch wenn sie noch bauen.
        let index = self
            .fenster
            .iter()
            .position(|f| f.art == Fensterart::Popup)
            .or_else(|| (!self.fenster.is_empty()).then_some(0))?;
        Some(self.fenster.remove(index))
    }
}

thread_local! {
    static FENSTER: RefCell<Fensterbestand> = const { RefCell::new(Fensterbestand::neu()) };
    /// Die Adresse der Oberfläche, für den Verweis auf den Browser.
    static ADRESSE: RefCell<String> = const { RefCell::new(String::new()) };
}

struct BauWache {
    fertig: Cell<bool>,
}

impl BauWache {
    fn beginnen() -> windows::core::Result<Rc<Self>> {
        let ok = FENSTER.with(|f| {
            let Ok(mut f) = f.try_borrow_mut() else {
                return false;
            };
            f.bau_begonnen()
        });
        if !ok {
            return Err(com_fehler("Fensterbau nicht mehr zugelassen"));
        }
        Ok(Rc::new(Self {
            fertig: Cell::new(false),
        }))
    }

    fn ende(&self) {
        if self.fertig.get() {
            return;
        }
        let beendet = FENSTER.with(|f| {
            let Ok(mut f) = f.try_borrow_mut() else {
                return None;
            };
            f.bau_beendet()
        });
        if let Some(quit) = beendet {
            self.fertig.set(true);
            if quit {
                // SICHERHEIT: Alle tatsaechlichen Createabschluesse bearbeitet,
                // inklusive Close eines nach Hauptschluss gelieferten Controllers.
                unsafe {
                    Wm::PostQuitMessage(0);
                }
            }
        }
        // Borrow-/Zaehlerfehler ist nicht Ende und nicht null. Pumpe bleibt;
        // es gibt in keinem Produktionspfad einen TLS-Borrow ueber Win32/COM.
    }
}

fn hauptfenster_zerstoert() {
    let quit = FENSTER.with(|f| {
        let Ok(mut f) = f.try_borrow_mut() else {
            return false;
        };
        f.haupt_zerstoert = true;
        f.bauten == 0
    });
    if quit {
        // SICHERHEIT: Nur Hauptschluss ohne ausstehenden echten Createauftrag.
        unsafe {
            Wm::PostQuitMessage(0);
        }
    }
}

struct PopupAuftrag {
    args: ICoreWebView2NewWindowRequestedEventArgs,
    deferral: RefCell<Option<ICoreWebView2Deferral>>,
}

impl PopupAuftrag {
    fn neu(args: ICoreWebView2NewWindowRequestedEventArgs) -> windows::core::Result<Self> {
        // SICHERHEIT: Originalargument und Deferral gehoeren diesem UI-Thread.
        // Sofort Handled setzen: Ein Baufehler darf keinen unbesessenen
        // Runtime-Popup als stillen Ersatz erzeugen.
        unsafe {
            args.SetHandled(true)?;
            let deferral = args.GetDeferral()?;
            Ok(Self {
                args,
                deferral: RefCell::new(Some(deferral)),
            })
        }
    }

    fn beenden(&self, webview: Option<&ICoreWebView2>) -> windows::core::Result<()> {
        // Deferral vor COM ausleihen/entnehmen; kein RefCell-Borrow ueber COM.
        let deferral = match self.deferral.try_borrow_mut() {
            Ok(mut deferral) => deferral.take(),
            Err(_) => {
                merke_abschlussfehler();
                return Err(com_fehler("Popup-Deferral bereits in Bearbeitung"));
            }
        };
        let Some(deferral) = deferral else {
            if webview.is_some() {
                merke_abschlussfehler();
                return Err(com_fehler("Popupauftrag bereits beendet"));
            }
            return Ok(());
        };
        // SICHERHEIT: Ziel ist ein neu erzeugter, bisher nicht navigierter
        // Controller derselben Environment. Complete erfolgt auch bei Fehler.
        let setzen = unsafe {
            if let Some(webview) = webview {
                self.args.SetNewWindow(webview)
            } else {
                self.args.SetHandled(true)
            }
        };
        // SICHERHEIT: Genau das entnommene Original-Deferral wird einmal beendet.
        let ende = unsafe { deferral.Complete() };
        let ergebnis = setzen.and(ende);
        if ergebnis.is_err() {
            merke_abschlussfehler();
        }
        ergebnis
    }
}

impl Drop for PopupAuftrag {
    fn drop(&mut self) {
        // Kein noch haengender window.open, falls schon der APIstart scheitert.
        if let Some(deferral) = self.deferral.get_mut().take() {
            // SICHERHEIT: Der letzte Auftrag faellt auf demselben UI-Thread.
            let setzen = unsafe { self.args.SetHandled(true) };
            let ende = unsafe { deferral.Complete() };
            if setzen.is_err() || ende.is_err() {
                merke_abschlussfehler();
            }
        }
    }
}

fn com_fehler(grund: &str) -> windows::core::Error {
    windows::core::Error::new(E_FAIL, grund)
}

fn ist_hauptfenster(nummer: usize) -> bool {
    nummer == HAUPTFENSTER
}

fn fenster_gilt(hwnd: HWND, nummer: usize) -> bool {
    let bekannt = FENSTER.with(|f| {
        f.try_borrow()
            .ok()
            .is_some_and(|f| !f.schliesst && f.finde(hwnd, nummer).is_some())
    });
    // SICHERHEIT: Nummer ist kein Zeiger; fremde/recycelte HWNDs passen nicht.
    bekannt
        && unsafe {
            Wm::IsWindow(Some(hwnd)).as_bool()
                && Wm::GetWindowLongPtrW(hwnd, Wm::GWLP_USERDATA) == nummer as isize
        }
}

fn controller_fuer(hwnd: HWND, nummer: usize) -> Option<Rc<ICoreWebView2Controller>> {
    FENSTER.with(|f| {
        let f = f.try_borrow().ok()?;
        // Rc::clone ruft kein COM-AddRef auf. Erst nach Ende dieses Borrows COM.
        f.finde(hwnd, nummer)?.controller.as_ref().map(Rc::clone)
    })
}

/// Gibt den Tastaturfokus vom Rahmen an die Seite weiter.
///
/// Beim Aktivieren legt Windows den Fokus auf dieses Fenster (`DefWindowProc` zu
/// `WM_ACTIVATE`), nicht auf die Seite darin. `PROGRAMMATIC` stellt das zuletzt
/// benutzte Element wieder her; ein offenes Textfeld bleibt also offen.
fn fokus_an_die_seite(hwnd: HWND, nummer: usize) {
    let Some(controller) = controller_fuer(hwnd, nummer) else {
        return;
    };
    // SICHERHEIT: Eigener Controller auf seinem UI-Thread, ausserhalb TLS.
    let ergebnis = unsafe { controller.MoveFocus(COREWEBVIEW2_MOVE_FOCUS_REASON_PROGRAMMATIC) };
    if let Err(e) = ergebnis {
        warn!(nummer, fehler = %e, "Tastaturfokus nicht an die Seite gegeben");
    }
}

fn controller_eintragen(
    hwnd: HWND,
    nummer: usize,
    controller: &Rc<ICoreWebView2Controller>,
) -> bool {
    FENSTER.with(|f| {
        let Ok(mut f) = f.try_borrow_mut() else {
            return false;
        };
        if f.schliesst {
            return false;
        }
        let Some(f) = f
            .fenster
            .iter_mut()
            .find(|f| f.hwnd == hwnd && f.nummer == nummer)
        else {
            return false;
        };
        if f.controller.is_some() {
            return false;
        }
        f.controller = Some(Rc::clone(controller));
        true
    })
}

fn merke_abschlussfehler() {
    FENSTER.with(|f| {
        if let Ok(mut f) = f.try_borrow_mut() {
            f.abschlussfehler = true;
        }
    });
}

fn schliesse_controller(controller: &ICoreWebView2Controller) -> windows::core::Result<()> {
    // SICHERHEIT: Eigener Controller auf seinem UI-Thread, ausserhalb TLS.
    let ergebnis = unsafe { controller.Close() };
    if ergebnis.is_err() {
        merke_abschlussfehler();
    }
    ergebnis
}

fn schliesse_besitz(f: EigenesFenster, zerstort: Option<HWND>) -> bool {
    let mut ok = true;
    if let Some(auftrag) = f.auftrag {
        ok &= auftrag.beenden(None).is_ok();
    }
    if let Some(controller) = f.controller {
        // SICHERHEIT: Eigener Controller auf dem UI-Thread; explizites Close
        // beendet Handler und bricht deren Environment-Referenzen.
        info!(nummer = f.nummer, hwnd = ?f.hwnd, "Eigener Controller.Close beginnt");
        let ergebnis = schliesse_controller(&controller);
        info!(nummer = f.nummer, hwnd = ?f.hwnd, angenommen = ergebnis.is_ok(), hresult = ?ergebnis.as_ref().err().map(|e| e.code().0), "Eigener Controller.Close beendet");
        ok &= ergebnis.is_ok();
    }
    // WM_DESTROY kann uns erneut aufrufen; der Eintrag ist schon weg.
    unsafe {
        if zerstort != Some(f.hwnd) && Wm::IsWindow(Some(f.hwnd)).as_bool() {
            if Wm::GetWindowLongPtrW(f.hwnd, Wm::GWLP_USERDATA) != f.nummer as isize {
                merke_abschlussfehler();
                return false;
            }
            info!(nummer = f.nummer, hwnd = ?f.hwnd, "Eigenes DestroyWindow beginnt");
            let ergebnis = Wm::DestroyWindow(f.hwnd);
            info!(nummer = f.nummer, hwnd = ?f.hwnd, angenommen = ergebnis.is_ok(), hresult = ?ergebnis.as_ref().err().map(|e| e.code().0), "Eigenes DestroyWindow beendet");
            ok &= ergebnis.is_ok();
        }
    }
    if !ok {
        merke_abschlussfehler();
    }
    ok
}

fn schliesse_alle_fenster(zerstort: Option<HWND>) -> bool {
    let begonnen = FENSTER.with(|f| {
        let Ok(mut f) = f.try_borrow_mut() else {
            return false;
        };
        f.schliesst = true;
        true
    });
    if !begonnen {
        return false;
    }
    let mut ok = true;
    loop {
        let entnahme = FENSTER.with(|f| {
            f.try_borrow_mut()
                .ok()
                .map(|mut f| f.naechstes_zum_schliessen())
        });
        match entnahme {
            Some(Some(f)) => ok &= schliesse_besitz(f, zerstort),
            Some(None) => return ok,
            None => return false,
        }
    }
}

fn schliesse_eigenes_fenster(hwnd: HWND, nummer: usize, zerstort: bool) -> bool {
    if ist_hauptfenster(nummer) {
        return schliesse_alle_fenster(zerstort.then_some(hwnd));
    }
    let entnahme = FENSTER.with(|f| {
        f.try_borrow_mut()
            .ok()
            .map(|mut f| f.entferne(hwnd, nummer))
    });
    match entnahme {
        Some(Some(f)) => schliesse_besitz(f, zerstort.then_some(hwnd)),
        Some(None) => true,
        None => false,
    }
}

fn fordere_schliessen(hwnd: HWND, nummer: usize) -> windows::core::Result<()> {
    // SICHERHEIT: Nur eine Nachricht an das gehaltene HWND; Nummer verhindert,
    // dass eine spaete Nachricht nach HWND-Reuse ein neues Fenster schliesst.
    let ergebnis = unsafe { Wm::PostMessageW(Some(hwnd), SCHLIESSEN, WPARAM(nummer), LPARAM(0)) };
    info!(nummer, ?hwnd, angenommen = ergebnis.is_ok(), hresult = ?ergebnis.as_ref().err().map(|e| e.code().0), "Eigener Fensterschluss eingereiht");
    ergebnis
}

/// Das Fenster zeigt nur die eigene Adresse. SmartScreen fragte trotzdem bei Microsoft nach jeder Seite und jeder gesicherten
/// Datei; hier gibt es nichts zu prüfen. Eine ältere Laufzeit kennt den Schalter nicht, dann bleibt es bei der Vorgabe.
fn ohne_smartscreen(webview: &ICoreWebView2) {
    // SICHERHEIT: eigene Ansicht auf ihrem UI-Thread; gestellt wird nur ein Schalter.
    let ergebnis = unsafe {
        webview
            .Settings()
            .and_then(|e| e.cast::<ICoreWebView2Settings8>())
            .and_then(|e| e.SetIsReputationCheckingRequired(false))
    };
    if let Err(e) = ergebnis {
        info!(fehler = %e, "SmartScreen liess sich im eigenen Fenster nicht abschalten");
    }
}

fn fenster_handler(
    webview: &ICoreWebView2,
    umgebung: Weak<ICoreWebView2Environment>,
    hwnd: HWND,
    nummer: usize,
) -> windows::core::Result<()> {
    ohne_smartscreen(webview);
    exportdialog::einrichten(webview, hwnd)?;
    farbe::einrichten(webview, hwnd)?;
    vollbild::einrichten(webview, hwnd);
    einwurf::einrichten(webview)?;
    let neu = NewWindowRequestedEventHandler::create(Box::new(move |_sender, args| {
        let Some(args) = args else {
            return Err(com_fehler("Popupargument fehlt"));
        };
        let auftrag = Rc::new(PopupAuftrag::neu(args)?);
        let Some(umgebung) = umgebung.upgrade() else {
            return auftrag.beenden(None);
        };
        if let Err(e) = popup_starten(&umgebung, Rc::clone(&auftrag)) {
            let _ = auftrag.beenden(None);
            warn!(fehler = %e, "Eigenes Zusatzfenster konnte nicht starten");
            return Err(e);
        }
        Ok(())
    }));
    let schluss = WindowCloseRequestedEventHandler::create(Box::new(move |_sender, _args| {
        let gilt = fenster_gilt(hwnd, nummer);
        info!(nummer, ?hwnd, gilt, "WebView fordert Fensterschluss");
        if gilt {
            fordere_schliessen(hwnd, nummer)?;
        }
        Ok(())
    }));
    // Stirbt der Seitenprozess, bliebe das Fenster eine Fehlerseite, während die Musik weiterläuft. Neu
    // geladen wird nicht im Ereignis selbst, sondern über eine eigene Nachricht.
    let ausfall = ProcessFailedEventHandler::create(Box::new(move |_sender, args| {
        let Some(args) = args else {
            return Ok(());
        };
        let mut art = COREWEBVIEW2_PROCESS_FAILED_KIND(-1);
        let mut grund = COREWEBVIEW2_PROCESS_FAILED_REASON(-1);
        let mut code = 0;
        // SICHERHEIT: Das Ereignisargument gilt für die Dauer des Rufs; alle Ausgabezeiger zeigen auf den Stack.
        let genannt = unsafe {
            args.ProcessFailedKind(&mut art)?;
            args.cast::<ICoreWebView2ProcessFailedEventArgs2>()
                .and_then(|a| a.Reason(&mut grund).and(a.ExitCode(&mut code)))
                .is_ok()
        };
        warn!(
            nummer,
            art = prozessart(art),
            grund = prozessgrund(genannt.then_some(grund)),
            exit = code,
            "Ein Prozess der Oberfläche ist ausgefallen — die Engine läuft weiter"
        );
        if let Some(rettung) = rettung_fuer(art)
            && fenster_gilt(hwnd, nummer)
        {
            // SICHERHEIT: Nur eine Nachricht an das eigene HWND; die Nummer verwirft sie nach HWND-Reuse.
            unsafe {
                Wm::PostMessageW(
                    Some(hwnd),
                    SEITE_RETTEN,
                    WPARAM(nummer),
                    LPARAM(rettung as isize),
                )?;
            }
        }
        Ok(())
    }));
    // SICHERHEIT: Alle Handler gehoeren zu dieser WebView auf dem UI-Thread.
    // Sie halten keine Controllerreferenz, nur weak Environment/HWND/Nummer.
    unsafe {
        let mut token = 0;
        webview.add_NewWindowRequested(&neu, &mut token)?;
        webview.add_WindowCloseRequested(&schluss, &mut token)?;
        webview.add_ProcessFailed(&ausfall, &mut token)?;
    }
    Ok(())
}

/// Wechselt das Rasterungsmass (anderer Monitor, neue Skalierung, Textgrösse), stehen Fläche und Mass neu im
/// Protokoll. `WM_DPICHANGED` kommt vor der WebView und kennt ihr neues Mass noch nicht. Ein Fehler kostet
/// nur diese Zeile, nie das Fenster.
fn skalierung_anmelden(controller: &ICoreWebView2Controller, hwnd: HWND, nummer: usize) {
    let geaendert =
        RasterizationScaleChangedEventHandler::create(Box::new(move |controller, _args| {
            if let Some(controller) = controller
                && fenster_gilt(hwnd, nummer)
            {
                passe_groesse_an(&controller, hwnd);
                melde_fenstermass(&controller, hwnd);
            }
            Ok(())
        }));
    // SICHERHEIT: Eigener Controller auf seinem UI-Thread; der Handler hält nur HWND und Nummer.
    let ergebnis = controller
        .cast::<ICoreWebView2Controller3>()
        .and_then(|dritter| {
            let mut token = 0;
            unsafe { dritter.add_RasterizationScaleChanged(&geaendert, &mut token) }
        });
    if let Err(e) = ergebnis {
        warn!(nummer, fehler = %e, "Wechsel des Rasterungsmasses wird nicht gemeldet");
    }
}

/// Holt die Oberfläche nach einem toten Prozess zurück.
fn rette_seite(hwnd: HWND, nummer: usize, gewuenscht: Rettung) {
    let erlaubt = gewuenscht == Rettung::Neuladen
        && FENSTER.with(|f| {
            f.try_borrow_mut().ok().is_some_and(|mut f| {
                f.fenster
                    .iter_mut()
                    .find(|f| f.hwnd == hwnd && f.nummer == nummer)
                    .is_some_and(|f| f.neuladungen.erlaubt(Instant::now()))
            })
        });
    if erlaubt && let Some(controller) = controller_fuer(hwnd, nummer) {
        // SICHERHEIT: Eigener Controller auf seinem UI-Thread, ausserhalb TLS und ausserhalb des Ereignisses.
        match unsafe { controller.CoreWebView2().and_then(|w| w.Reload()) } {
            Ok(()) => {
                info!(nummer, "Oberfläche nach Prozessende neu geladen");
                return;
            }
            Err(e) => warn!(nummer, fehler = %e, "Oberfläche liess sich nicht neu laden"),
        }
    }
    if !ist_hauptfenster(nummer) {
        warn!(
            nummer,
            "Zusatzfenster bleibt leer — bitte schliessen und neu öffnen"
        );
        return;
    }
    let adresse = ADRESSE.with(|a| a.try_borrow().map(|a| a.clone()).unwrap_or_default());
    warn!(%adresse, "Die Oberfläche hält im Fenster nicht — weiter im Standardbrowser");
    // Eigener Faden: Ein Meldungsfenster pumpt Nachrichten, und das gehört nicht in die Schleife dieses Fensters.
    let gestartet = std::thread::Builder::new()
        .name("hades-meldung".into())
        .spawn(move || {
            zeige_im_browser(&adresse);
            meldungsfenster(&text_seite_haelt_nicht(&adresse));
        });
    if let Err(e) = gestartet {
        warn!(fehler = %e, "Meldung zur Oberfläche nicht gezeigt");
    }
}

fn text_seite_haelt_nicht(adresse: &str) -> String {
    format!(
        "{}\n\n{}\n{adresse}\n\n{}",
        schirm(
            "Die Oberfläche stürzt in diesem Fenster immer wieder ab. Musik und Aufnahme laufen weiter."
        ),
        schirm("Sie ist jetzt im Browser offen:"),
        schirm("Dieses Programmfenster bitte offen lassen: Wer es schließt, beendet DJ HADES."),
    )
}

/// Wo Microsoft den Baustein anbietet, auf dem das Fenster steht. Windows 11 hat ihn immer, Windows 10 fast immer.
const WEBVIEW2_SEITE: &str = "https://developer.microsoft.com/microsoft-edge/webview2";

fn text_kein_fenster(grund: &str, adresse: &str) -> String {
    format!(
        "{}\n\n{} {}\n\n{}\n{adresse}\n\n{}\n{WEBVIEW2_SEITE}\n\n{}",
        schirm("Das Fenster von DJ HADES geht nicht auf."),
        schirm("Grund:"),
        schirm(grund),
        schirm("DJ HADES läuft trotzdem und ist jetzt im Browser offen:"),
        schirm("Fehlt „WebView2“, bringt Windows Update oder diese Seite von Microsoft es zurück:"),
        schirm("Beenden lässt es sich im Task-Manager."),
    )
}

fn text_startfehler(grund: &str, protokoll: &std::path::Path) -> String {
    format!(
        "{}\n\n{}\n\n{}\n{}",
        schirm("DJ HADES ist nicht gestartet."),
        schirm(grund),
        schirm("Der Satz steht auch im Protokoll von heute, im Ordner"),
        protokoll.display()
    )
}

/// Zeigt, warum DJ HADES nicht startet.
pub fn melde_startfehler(grund: &str) {
    let ordner = crate::logdatei::log_ordner();
    let ordner = std::path::absolute(&ordner).unwrap_or(ordner);
    meldungsfenster(&text_startfehler(grund, &ordner));
}

/// Holt das Fenster der laufenden Fassung nach vorn, oder zeigt sie im Browser, wenn sie keins hat. Der zweite Doppelklick heißt fast
/// immer: Zeig es mir.
pub fn zeige_laufendes(adresse: &str) {
    // SICHERHEIT: Beide Texte sind Konstanten.
    let vorn = unsafe {
        Wm::FindWindowW(w!("HadesFenster"), w!("DJ HADES")).is_ok_and(|hwnd| {
            if Wm::IsIconic(hwnd).as_bool() {
                let _ = Wm::ShowWindow(hwnd, Wm::SW_RESTORE);
            }
            Wm::SetForegroundWindow(hwnd).as_bool()
        })
    };
    if !vorn {
        zeige_im_browser(adresse);
    }
}

/// Sagt, warum es kein Fenster gibt, und öffnet die Oberfläche im Standardbrowser.
pub fn melde_kein_fenster(grund: &str, adresse: &str) {
    zeige_im_browser(adresse);
    meldungsfenster(&text_kein_fenster(grund, adresse));
}

/// Öffnet die Adresse im Standardbrowser, über denselben Windows-Weg wie ein Doppelklick auf einen Verweis.
fn zeige_im_browser(adresse: &str) {
    match std::process::Command::new("rundll32.exe")
        .arg("url.dll,FileProtocolHandler")
        .arg(adresse)
        .spawn()
    {
        Ok(_) => info!(%adresse, "Oberfläche im Standardbrowser geöffnet"),
        Err(e) => warn!(fehler = %e, %adresse, "Standardbrowser liess sich nicht öffnen"),
    }
}

fn meldungsfenster(text: &str) {
    let text = HSTRING::from(text);
    // SICHERHEIT: Beide Texte leben bis zur Rückkehr; ohne Besitzerfenster hängt nichts an einem fremden Thread.
    unsafe {
        Wm::MessageBoxW(
            None,
            PCWSTR(text.as_ptr()),
            w!("DJ HADES"),
            Wm::MB_OK | Wm::MB_ICONWARNING | Wm::MB_SETFOREGROUND,
        );
    }
}

/// Der Titel eines Zusatzfensters. Die Schnittseite kommt mit Namen; die 3D-Ansicht
/// öffnet mit `_blank` und `noopener`, also ohne Namen — ihr Deck steht in der
/// Adresse.
fn popup_titel(name: &str, uri: &str) -> String {
    if name == "hades-schnitt" {
        return schirm("Schnitt — DJ HADES");
    }
    if let Some(deck) = welle3d_deck(uri) {
        return format!("3D · Deck {} — DJ HADES", deck.to_ascii_uppercase());
    }
    schirm("Zusatzfenster — DJ HADES")
}

/// Das Deck aus `…/welle3d.html?deck=a` (a bis p), sonst nichts.
///
/// Weitere Abfrageteile und ein Anker stören nicht; `xwelle3d.html`, `deck=q`,
/// `deck=ab` oder ein großes `A` sind keine 3D-Ansicht — dieselbe Regel wie
/// `/^[a-p]$/` in der Seite.
fn welle3d_deck(uri: &str) -> Option<char> {
    let ohne_anker = uri.split('#').next().unwrap_or(uri);
    let (pfad, abfrage) = ohne_anker.split_once('?')?;
    if !pfad.ends_with("/welle3d.html") {
        return None;
    }
    abfrage.split('&').find_map(|teil| {
        let wert = teil.strip_prefix("deck=")?;
        let mut zeichen = wert.chars();
        let c = zeichen.next()?;
        (zeichen.next().is_none() && ('a'..='p').contains(&c)).then_some(c)
    })
}

fn popup_starten(
    umgebung: &Rc<ICoreWebView2Environment>,
    auftrag: Rc<PopupAuftrag>,
) -> windows::core::Result<()> {
    let mut raw = PWSTR::null();
    // SICHERHEIT: COM liefert CoTaskMem-Text, dessen RAIIhalter auch bei Err frei wird.
    let uri_result = unsafe { auftrag.args.Uri(&mut raw) };
    let uri = CoTaskMemPWSTR::from(raw);
    uri_result?;
    let uri = uri.to_string();
    let name = if let Ok(args2) = auftrag
        .args
        .cast::<ICoreWebView2NewWindowRequestedEventArgs2>()
    {
        let mut raw = PWSTR::null();
        // SICHERHEIT: Dasselbe COM/PWSTR-Besitzmodell wie Uri.
        let name_result = unsafe { args2.Name(&mut raw) };
        let name = CoTaskMemPWSTR::from(raw);
        name_result?;
        name.to_string()
    } else {
        String::new()
    };
    let nummer = FENSTER
        .with(|f| f.try_borrow_mut().ok().and_then(|mut f| f.neue_nummer()))
        .ok_or_else(|| com_fehler("Hauptfenster schliesst oder Fensternummern erschoepft"))?;
    let lage = popup_lage(&auftrag.args)?;
    let titel = popup_titel(&name, &uri);
    // Dieselbe Regel wie der Titel: Die 3D-Ansicht erkennt man an der Adresse.
    let ansicht3d = welle3d_deck(&uri);
    let hwnd = lege_fenster_an(&titel, nummer, lage).map_err(|e| com_fehler(&e.to_string()))?;
    let eingetragen = FENSTER.with(|f| {
        let Ok(mut f) = f.try_borrow_mut() else {
            return false;
        };
        if f.schliesst {
            return false;
        }
        f.fenster.push(EigenesFenster {
            nummer,
            hwnd,
            art: Fensterart::Popup,
            controller: None,
            auftrag: Some(Rc::clone(&auftrag)),
            ansicht3d,
            verborgen: false,
            neuladungen: Neuladungen::default(),
        });
        true
    });
    if !eingetragen {
        // SICHERHEIT: Gerade erstelltes eigenes HWND, noch kein COMcontroller.
        unsafe {
            if Wm::DestroyWindow(hwnd).is_err() {
                merke_abschlussfehler();
            }
        }
        return Err(com_fehler("Zusatzfenster nach Hauptschluss verworfen"));
    }
    let bau = match BauWache::beginnen() {
        Ok(bau) => bau,
        Err(e) => {
            let _ = schliesse_eigenes_fenster(hwnd, nummer, false);
            return Err(e);
        }
    };
    let bau_callback = Rc::clone(&bau);
    let schwach = Rc::downgrade(umgebung);
    let callback =
        CreateCoreWebView2ControllerCompletedHandler::create(Box::new(move |code, controller| {
            let bereit = code.and_then(|()| {
                let controller = controller.ok_or_else(|| com_fehler("Popupcontroller leer"))?;
                popup_bereit(hwnd, nummer, controller, &schwach, &auftrag)
            });
            if let Err(e) = &bereit {
                let _ = auftrag.beenden(None);
                let _ = schliesse_eigenes_fenster(hwnd, nummer, false);
                warn!(fehler = %e, "Eigenes Zusatzfenster nicht bereit");
            }
            bau_callback.ende();
            bereit
        }));
    // SICHERHEIT: Echte asynchrone Erstellung auf derselben Environment.
    // Kein wait_with_pump/recv/verschachtelter Nachrichtenloop in diesem Event.
    let start = unsafe { umgebung.CreateCoreWebView2Controller(hwnd, &callback) };
    if start.is_err() {
        let _ = schliesse_eigenes_fenster(hwnd, nummer, false);
        bau.ende();
    }
    info!(nummer, %name, %uri, "Eigenes Zusatzfenster angefordert");
    start
}

fn popup_bereit(
    hwnd: HWND,
    nummer: usize,
    controller: ICoreWebView2Controller,
    umgebung: &Weak<ICoreWebView2Environment>,
    auftrag: &PopupAuftrag,
) -> windows::core::Result<()> {
    let controller = Rc::new(controller);
    if !fenster_gilt(hwnd, nummer) {
        // SICHERHEIT: Spaeter eigener Bauabschluss; Fenster schon geschlossen.
        let _ = schliesse_controller(&controller);
        return Err(com_fehler("Popupabschluss nach Fensterende"));
    }
    let vorbereitung = (|| {
        // SICHERHEIT: Neuer Controller, bewusst noch nie navigiert.
        let webview = unsafe { controller.CoreWebView2()? };
        fenster_handler(&webview, Weak::clone(umgebung), hwnd, nummer)?;
        skalierung_anmelden(&controller, hwnd, nummer);
        farbe::auf(&controller);
        passe_groesse_an(&controller, hwnd);
        // SICHERHEIT: Eigener live UIcontroller; ShowWindow allein macht ihn nicht sichtbar.
        unsafe {
            controller.SetIsVisible(true)?;
        }
        Ok(webview)
    })();
    let webview = match vorbereitung {
        Ok(webview) => webview,
        Err(e) => {
            let _ = schliesse_controller(&controller);
            return Err(e);
        }
    };
    if !controller_eintragen(hwnd, nummer, &controller) {
        // SICHERHEIT: Eigener, noch nicht veroeffentlichter Controller.
        let _ = schliesse_controller(&controller);
        return Err(com_fehler("Popupcontroller nicht mehr zugelassen"));
    }
    if !fenster_gilt(hwnd, nummer) {
        return Err(com_fehler("Popup vor SetNewWindow geschlossen"));
    }
    // Echte Runtime-WindowProxy/opener/Name-Navigation, kein window.open-Override
    // und kein SetNewWindow auf einem bereits navigierten bestehenden Fenster.
    auftrag.beenden(Some(&webview))?;
    // SetNewWindow/Complete duerfen eigene Close-Nachrichten reentrant liefern.
    if !fenster_gilt(hwnd, nummer) {
        return Err(com_fehler("Popup waehrend Complete geschlossen"));
    }
    // SICHERHEIT: Erneut geprueftes live eigenes HWND nach Complete.
    unsafe {
        let _ = Wm::ShowWindow(hwnd, Wm::SW_SHOW);
    }
    fokus_an_die_seite(hwnd, nummer);
    info!(nummer, "Eigenes Zusatzfenster bereit");
    Ok(())
}

/// Wo und wie gross ein Fenster werden soll — in DIP (96 dpi).
///
/// Erst nach dem Anlegen ist bekannt, auf welchem Monitor es liegt und mit
/// welcher DPI es rechnet; `bemesse` macht daraus physische Pixel.
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
struct Fensterlage {
    /// Linke obere Ecke in DIP, oder `CW_USEDEFAULT`: Dann wählt Windows.
    x: i32,
    y: i32,
    breite: i32,
    hoehe: i32,
    /// `true`: Breite und Höhe meinen die Innenfläche, wie bei `window.open`;
    /// der Rahmen kommt dazu. `false`: das Mass samt Rahmen.
    innen: bool,
}

impl Fensterlage {
    fn haupt() -> Self {
        Self {
            x: Wm::CW_USEDEFAULT,
            y: Wm::CW_USEDEFAULT,
            breite: BREITE,
            hoehe: HOEHE,
            innen: false,
        }
    }
}

fn popup_lage(
    args: &ICoreWebView2NewWindowRequestedEventArgs,
) -> windows::core::Result<Fensterlage> {
    // SICHERHEIT: Originalfeatures des eigenen window.open.
    unsafe {
        let features = args.WindowFeatures()?;
        let mut position = windows::core::BOOL::from(false);
        let mut groesse = windows::core::BOOL::from(false);
        features.HasPosition(&mut position)?;
        features.HasSize(&mut groesse)?;
        // window.open nennt CSS-Pixel und die Innenfläche; den Rahmen und die
        // DPI rechnet `bemesse`, sobald das Fenster seinen Monitor kennt.
        let mut lage = Fensterlage {
            x: Wm::CW_USEDEFAULT,
            y: Wm::CW_USEDEFAULT,
            breite: ZUSATZ_BREITE,
            hoehe: ZUSATZ_HOEHE,
            innen: true,
        };
        if position.as_bool() {
            let (mut links, mut oben) = (0, 0);
            features.Left(&mut links)?;
            features.Top(&mut oben)?;
            lage.x = i32::try_from(links).map_err(|_| com_fehler("Popupposition zu gross"))?;
            lage.y = i32::try_from(oben).map_err(|_| com_fehler("Popupposition zu gross"))?;
        }
        if groesse.as_bool() {
            let (mut w, mut h) = (0, 0);
            features.Width(&mut w)?;
            features.Height(&mut h)?;
            if w > 0 {
                lage.breite = i32::try_from(w).map_err(|_| com_fehler("Popupbreite zu gross"))?;
            }
            if h > 0 {
                lage.hoehe = i32::try_from(h).map_err(|_| com_fehler("Popuphoehe zu gross"))?;
            }
        }
        Ok(lage)
    }
}

/// DPI 0 heisst „unbekannt“ (`GetDpiForWindow` an einem ungültigen Fenster):
/// dann gilt die Grundlage, 96 dpi.
fn wirksame_dpi(dpi: u32) -> u32 {
    if dpi == 0 {
        Wm::USER_DEFAULT_SCREEN_DPI
    } else {
        dpi
    }
}

/// DIP (96 dpi) in physische Pixel: `wert * dpi / 96`, halbe Pixel
/// von null weg gerundet; ausserhalb von `i32` gesättigt statt
/// übergelaufen.
fn skaliere(wert: i32, dpi: u32) -> i32 {
    let basis = i64::from(Wm::USER_DEFAULT_SCREEN_DPI);
    // Auch i32::MIN * u32::MAX passt samt Rundungszuschlag in i64.
    let produkt = i64::from(wert) * i64::from(wirksame_dpi(dpi));
    let gerundet = (produkt + produkt.signum() * (basis / 2)) / basis;
    i32::try_from(gerundet).unwrap_or(if gerundet < 0 { i32::MIN } else { i32::MAX })
}

/// Legt `wunsch` ganz in den Arbeitsbereich eines Monitors.
///
/// Was grösser ist als der Bereich, wird auf dessen Mass gekürzt; danach wird die
/// Lage so wenig wie möglich verschoben. Ein leerer Bereich (die Abfrage ist
/// gescheitert) lässt `wunsch` stehen.
fn in_arbeitsbereich(wunsch: RECT, bereich: RECT) -> RECT {
    let bereich_breite = bereich.right.saturating_sub(bereich.left);
    let bereich_hoehe = bereich.bottom.saturating_sub(bereich.top);
    if bereich_breite <= 0 || bereich_hoehe <= 0 {
        return wunsch;
    }
    // Ab hier sind beide Obergrenzen >= 1: `clamp(1, ..)` kann nicht panicken.
    let breite = wunsch
        .right
        .saturating_sub(wunsch.left)
        .clamp(1, bereich_breite);
    let hoehe = wunsch
        .bottom
        .saturating_sub(wunsch.top)
        .clamp(1, bereich_hoehe);
    // Die Lage über `max(min(..))`: Auch eine gesättigte Grenze kann so nie
    // vertauscht ankommen.
    let links = wunsch
        .left
        .min(bereich.right.saturating_sub(breite))
        .max(bereich.left);
    let oben = wunsch
        .top
        .min(bereich.bottom.saturating_sub(hoehe))
        .max(bereich.top);
    RECT {
        left: links,
        top: oben,
        right: links.saturating_add(breite),
        bottom: oben.saturating_add(hoehe),
    }
}

/// Das Mass samt Rahmen in physischen Pixeln bei `dpi`.
fn aussenmass(lage: Fensterlage, dpi: u32) -> windows::core::Result<(i32, i32)> {
    let breite = skaliere(lage.breite, dpi);
    let hoehe = skaliere(lage.hoehe, dpi);
    if !lage.innen {
        return Ok((breite, hoehe));
    }
    let mut rahmen = RECT {
        left: 0,
        top: 0,
        right: breite,
        bottom: hoehe,
    };
    // SICHERHEIT: Gültiges, beschreibbares Stack-RECT; derselbe Stil wie beim
    // Anlegen, und die Rahmenmasse für genau die DPI des Fensters.
    unsafe {
        HiDpi::AdjustWindowRectExForDpi(
            &mut rahmen,
            Wm::WS_OVERLAPPEDWINDOW,
            false,
            Default::default(),
            wirksame_dpi(dpi),
        )?;
    }
    Ok((
        rahmen.right.saturating_sub(rahmen.left),
        rahmen.bottom.saturating_sub(rahmen.top),
    ))
}

/// Bringt ein frisch angelegtes, noch verborgenes Fenster auf sein Mass: die
/// Wunschgrösse aus `lage` mal dpi/96 auf dem Monitor, auf dem es liegt, geklemmt
/// auf dessen Arbeitsbereich.
///
/// Als Per-Monitor-v2-Fenster rechnet es selbst — und muss darum auch selbst in den
/// Schirm passen: 1440 × 960 DIP sind bei 125 % 1800 × 1200 Pixel, mehr als ein
/// 1080 Pixel hoher Schirm hat.
fn bemesse(hwnd: HWND, lage: Fensterlage) -> windows::core::Result<(u32, RECT)> {
    // SICHERHEIT: Eigenes, gerade angelegtes HWND auf diesem Thread, noch
    // ohne Controller; alle Zeiger zeigen auf Stack-Werte dieser Funktion.
    unsafe {
        let dpi = wirksame_dpi(HiDpi::GetDpiForWindow(hwnd));
        let (breite, hoehe) = aussenmass(lage, dpi)?;
        let mut jetzt = RECT::default();
        Wm::GetWindowRect(hwnd, &mut jetzt)?;
        let (x, y) = if lage.x == Wm::CW_USEDEFAULT {
            (jetzt.left, jetzt.top)
        } else {
            (skaliere(lage.x, dpi), skaliere(lage.y, dpi))
        };
        let wunsch = RECT {
            left: x,
            top: y,
            right: x.saturating_add(breite),
            bottom: y.saturating_add(hoehe),
        };
        // Derselbe Monitor wie bei GetDpiForWindow: Ein grosser Wunsch darf
        // die Auswahl nicht auf den Nachbarmonitor mit anderer DPI kippen.
        let monitor = MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST);
        let mut monitorinfo = MONITORINFO {
            cbSize: std::mem::size_of::<MONITORINFO>() as u32,
            ..Default::default()
        };
        let ziel = if GetMonitorInfoW(monitor, &mut monitorinfo).as_bool() {
            in_arbeitsbereich(wunsch, monitorinfo.rcWork)
        } else {
            wunsch
        };
        Wm::SetWindowPos(
            hwnd,
            None,
            ziel.left,
            ziel.top,
            ziel.right.saturating_sub(ziel.left),
            ziel.bottom.saturating_sub(ziel.top),
            Wm::SWP_NOZORDER | Wm::SWP_NOACTIVATE,
        )?;
        Ok((dpi, ziel))
    }
}

/// Der Arbeitsbereich des Monitors, auf dem das Fenster liegt; `None`, wenn Windows ihn nicht nennt.
fn arbeitsbereich(hwnd: HWND) -> Option<RECT> {
    let mut monitorinfo = MONITORINFO {
        cbSize: std::mem::size_of::<MONITORINFO>() as u32,
        ..Default::default()
    };
    // SICHERHEIT: Eigenes HWND auf seinem Thread; der Zeiger zeigt auf einen Stackwert dieser Funktion.
    let gelesen = unsafe {
        GetMonitorInfoW(
            MonitorFromWindow(hwnd, MONITOR_DEFAULTTONEAREST),
            &mut monitorinfo,
        )
    };
    gelesen.as_bool().then_some(monitorinfo.rcWork)
}

/// Ob ein Fenster von `wunsch` Pixeln in den Arbeitsbereich passt.
fn passt_hinein(wunsch: (i32, i32), bereich: RECT) -> bool {
    wunsch.0 <= bereich.right.saturating_sub(bereich.left)
        && wunsch.1 <= bereich.bottom.saturating_sub(bereich.top)
}

/// Ohne gemerkten Platz bleibt das Startmaß. Passt es nicht in den Arbeitsbereich (1440 × 960 DIP sind bei 125 % höher
/// als ein Schirm mit 1080 Zeilen), erscheint das Fenster maximiert: Ein gekürztes Fenster verschenkte dort ein Neuntel
/// der Fläche. Liegt der Platz ganz neben allen Schirmen, rückt Windows ihn herein (Microsoft, `SetWindowPlacement`);
/// ragt er hinaus, klemmt ihn [`in_arbeitsbereich`].
fn stelle_wieder_her(hwnd: HWND, platz: Option<Fensterplatz>) -> bool {
    let Some(platz) = platz.filter(Fensterplatz::gilt) else {
        // SICHERHEIT: Eigenes, eben angelegtes HWND auf seinem Thread.
        let dpi = unsafe { HiDpi::GetDpiForWindow(hwnd) };
        return match (aussenmass(Fensterlage::haupt(), dpi), arbeitsbereich(hwnd)) {
            (Ok(wunsch), Some(bereich)) => !passt_hinein(wunsch, bereich),
            _ => false,
        };
    };
    let lage = Wm::WINDOWPLACEMENT {
        length: std::mem::size_of::<Wm::WINDOWPLACEMENT>() as u32,
        showCmd: Wm::SW_HIDE.0 as u32,
        rcNormalPosition: RECT {
            left: platz.links,
            top: platz.oben,
            right: platz.rechts,
            bottom: platz.unten,
        },
        ..Default::default()
    };
    // SICHERHEIT: Eigenes verborgenes HWND auf seinem Thread, alle Zeiger auf Stackwerte. Zweimal, weil ein Wechsel auf
    // einen Schirm mit anderer DPI das Maß über WM_DPICHANGED einmal umrechnet.
    unsafe {
        for _ in 0..2 {
            if let Err(e) = Wm::SetWindowPlacement(hwnd, &lage) {
                warn!(fehler = %e, "Gemerkter Fensterplatz nicht gesetzt");
                return platz.maximiert;
            }
        }
        let mut jetzt = RECT::default();
        if Wm::GetWindowRect(hwnd, &mut jetzt).is_ok()
            && let Some(bereich) = arbeitsbereich(hwnd)
        {
            let ziel = in_arbeitsbereich(jetzt, bereich);
            if ziel != jetzt {
                let _ = Wm::SetWindowPos(
                    hwnd,
                    None,
                    ziel.left,
                    ziel.top,
                    ziel.right.saturating_sub(ziel.left),
                    ziel.bottom.saturating_sub(ziel.top),
                    Wm::SWP_NOZORDER | Wm::SWP_NOACTIVATE,
                );
            }
        }
    }
    info!(?platz, "Fensterplatz wie zuletzt");
    platz.maximiert
}

/// Merkt sich, wo das Hauptfenster steht: nach jedem Zug, nach Maximieren und Verkleinern und beim Schließen.
///
/// Nicht erst beim Schließen, denn „Beenden“ in der Oberfläche beendet den Prozess ohne `WM_CLOSE`. Geschrieben wird nur
/// ein neuer Platz.
fn merke_platz(hwnd: HWND) {
    if vollbild::fuellt(hwnd) {
        return;
    }
    let mut lage = Wm::WINDOWPLACEMENT {
        length: std::mem::size_of::<Wm::WINDOWPLACEMENT>() as u32,
        ..Default::default()
    };
    // SICHERHEIT: Eigenes HWND auf seinem Thread; der Zeiger zeigt auf einen Stackwert dieser Funktion.
    let gelesen = unsafe {
        Wm::IsWindowVisible(hwnd).as_bool() && Wm::GetWindowPlacement(hwnd, &mut lage).is_ok()
    };
    if !gelesen {
        return;
    }
    let platz = platz_aus(&lage);
    if !platz.gilt() || GEMERKT.get() == Some(platz) {
        return;
    }
    match einstellungen::aendere(|neu| neu.fenster = Some(platz)) {
        Ok(_) => GEMERKT.set(Some(platz)),
        Err(e) => warn!(fehler = %e, "Fensterplatz nicht gemerkt"),
    }
}

/// Minimiert zählt als maximiert, wenn das Fenster so zurückkäme.
fn platz_aus(lage: &Wm::WINDOWPLACEMENT) -> Fensterplatz {
    let r = lage.rcNormalPosition;
    Fensterplatz {
        links: r.left,
        oben: r.top,
        rechts: r.right,
        unten: r.bottom,
        maximiert: lage.showCmd == Wm::SW_SHOWMAXIMIZED.0 as u32
            || (lage.showCmd == Wm::SW_SHOWMINIMIZED.0 as u32
                && lage.flags.contains(Wm::WPF_RESTORETOMAXIMIZED)),
    }
}

/// Macht den Fensterthread „Per Monitor v2“-DPI-bewusst, bevor das erste eigene
/// Fenster entsteht.
///
/// Ohne das ist die Engine für Windows ein DPI-unbewusstes Programm: Bei 125 %
/// Anzeigeskalierung rechnet Windows ihr einen Schirm von 1536 statt 1920 Pixeln
/// vor und streckt ihr fertiges Bild, während WebView2 selbst schon mit 125 %
/// rastert.
///
/// Zuerst der Prozesswert — die Ebene, die Microsoft empfiehlt, hier per Aufruf,
/// weil die EXE kein Manifest dafür trägt.
fn dpi_bewusst_machen() {
    let v2 = HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2;
    // SICHERHEIT: Reine Zustandsaufrufe ohne Zeiger; `v2` ist ein von Windows
    // definierter Pseudo-Griff (-4), keine Adresse, und bleibt gültig.
    unsafe {
        let prozess = HiDpi::SetProcessDpiAwarenessContext(v2);
        if HiDpi::AreDpiAwarenessContextsEqual(HiDpi::GetThreadDpiAwarenessContext(), v2).as_bool()
        {
            match prozess {
                Ok(()) => info!("DPI-Bewusstsein: Per Monitor v2 (Prozess)"),
                // ERROR_ACCESS_DENIED beim zweiten `oeffne` im selben Prozess.
                Err(e) => info!("DPI-Bewusstsein: Per Monitor v2 war schon gesetzt ({e})"),
            }
            return;
        }
        if HiDpi::SetThreadDpiAwarenessContext(v2).0.is_null() {
            warn!(
                "DPI-Bewusstsein nicht setzbar - das Fenster bleibt DPI-unbewusst, \
                 Windows streckt sein Bild (Prozess: {prozess:?})"
            );
        } else {
            info!("DPI-Bewusstsein: Per Monitor v2 (Fensterthread, Prozess: {prozess:?})");
        }
    }
}

/// Fehler beim Aufbau des Fensters.
#[derive(Debug, thiserror::Error)]
pub enum FensterFehler {
    #[error("COM liess sich nicht starten: {0}")]
    Com(String),
    #[error("Fenster liess sich nicht anlegen: {0}")]
    Fenster(String),
    #[error(
        "WebView2 liess sich nicht starten: {0}. \
         Fehlt die WebView2-Runtime? Sie ist auf Windows 11 vorinstalliert und \
         steht sonst kostenlos bei Microsoft bereit."
    )]
    WebView(String),
    /// Für den Aufrufer ist es geschlossen.
    #[error("Fenster lief und endete mit einem Fehler: {0}")]
    NachDemLauf(String),
}

/// Öffnet das Anwendungsfenster und kehrt erst zurück, wenn es geschlossen wird.
///
/// Blockiert den aufrufenden Thread — eine Win32-Nachrichtenschleife lässt
/// sich nicht anders betreiben. Der Aufrufer gibt dem Fenster deshalb einen
/// eigenen Thread; der Server läuft unterdessen weiter.
pub fn oeffne(url: &str, titel: &str) -> Result<(), FensterFehler> {
    // Als Erstes, vor COM und vor dem ersten Fenster: Microsoft verlangt den Aufruf
    // vor jeder Oberfläche des Prozesses.
    dpi_bewusst_machen();

    // COM für diesen Thread starten. Apartment-threaded, weil WebView2
    // und die Fenster-API beide davon ausgehen.
    let hr = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
    if hr.is_err() {
        return Err(FensterFehler::Com(format!("{hr:?}")));
    }

    let ergebnis = baue_und_laufe(url, titel);

    // SICHERHEIT: Gegenstück zum `CoInitializeEx` oben, auf demselben Thread.
    unsafe { CoUninitialize() };
    ergebnis
}

/// Der eigentliche Aufbau. Alle eigenen Controller fallen vor CoUninitialize.
fn baue_und_laufe(url: &str, titel: &str) -> Result<(), FensterFehler> {
    let frei = FENSTER.with(|f| {
        f.try_borrow().ok().is_some_and(|f| {
            f.fenster.is_empty()
                && !f.schliesst
                && !f.abschlussfehler
                && !f.haupt_zerstoert
                && f.bauten == 0
        })
    });
    if !frei {
        return Err(FensterFehler::Fenster(
            "Fensterthread noch belegt oder Abschluss fehlgeschlagen".into(),
        ));
    }
    // Ohne Fenster steht keine Prüfnachricht mehr aus: Ein Merker aus einem früheren
    // Lauf, dessen Nachricht mit dem Pult unterging, darf diesen Lauf nicht sperren.
    PRUEFUNG_AUSSTEHT.set(false);
    ZUG.set(0);
    ADRESSE.with(|a| {
        if let Ok(mut a) = a.try_borrow_mut() {
            url.clone_into(&mut a);
        }
    });
    let gemerkt = einstellungen::lade();
    farbe::beginne(!gemerkt.dunkel);
    let fenster = lege_fenster_an(titel, HAUPTFENSTER, Fensterlage::haupt())?;
    GEMERKT.set(None);
    let maximiert = stelle_wieder_her(fenster, gemerkt.fenster);
    let eingetragen = FENSTER.with(|f| {
        let Ok(mut f) = f.try_borrow_mut() else {
            return false;
        };
        if !f.fenster.is_empty() || f.schliesst {
            return false;
        }
        f.fenster.push(EigenesFenster {
            nummer: HAUPTFENSTER,
            hwnd: fenster,
            art: Fensterart::Haupt,
            controller: None,
            auftrag: None,
            ansicht3d: None,
            verborgen: false,
            neuladungen: Neuladungen::default(),
        });
        true
    });
    if !eingetragen {
        // SICHERHEIT: Gerade erstelltes eigenes Hauptfenster.
        unsafe {
            if Wm::DestroyWindow(fenster).is_err() {
                merke_abschlussfehler();
            }
        }
        return Err(FensterFehler::Fenster(
            "Fensterthread bereits belegt".into(),
        ));
    }
    let lief = Cell::new(false);
    let ergebnis = (|| {
        // Erst das Fenster, dann der Browser darin: Der braucht ein paar hundert Millisekunden, und so lange stünde nach
        // dem Doppelklick nichts auf dem Schirm.
        zeige(fenster, maximiert);
        let umgebung = Rc::new(baue_umgebung()?);
        let controller = Rc::new(baue_controller(&umgebung, fenster)?);
        // SICHERHEIT: Eigener neuer Hauptcontroller auf diesem COM-Thread.
        let webview = unsafe { controller.CoreWebView2() }
            .map_err(|e| FensterFehler::WebView(e.to_string()))?;
        fenster_handler(&webview, Rc::downgrade(&umgebung), fenster, HAUPTFENSTER)
            .map_err(|e| FensterFehler::WebView(e.to_string()))?;
        skalierung_anmelden(&controller, fenster, HAUPTFENSTER);
        if !controller_eintragen(fenster, HAUPTFENSTER, &controller) {
            // SICHERHEIT: Hauptfenster waehrend asynchronem Aufbau geschlossen.
            let _ = schliesse_controller(&controller);
            return Err(FensterFehler::Fenster(
                "Hauptfenster inzwischen geschlossen".into(),
            ));
        }
        farbe::schema(&webview);
        // SICHERHEIT: Originalnavigation der Hauptseite; Popups werden nicht hier navigiert.
        unsafe {
            let ziel = HSTRING::from(url);
            webview
                .Navigate(PCWSTR(ziel.as_ptr()))
                .map_err(|e| FensterFehler::WebView(e.to_string()))?;
        }
        passe_groesse_an(&controller, fenster);
        // SICHERHEIT: Eigener UIcontroller.
        unsafe {
            let mut sichtbar = windows::core::BOOL::from(false);
            match controller.IsVisible(&mut sichtbar) {
                Ok(()) => info!(sichtbar = sichtbar.as_bool(), "WebView-Sichtbarkeit vorher"),
                Err(e) => warn!(fehler = %e, "IsVisible nicht lesbar"),
            }
            controller
                .SetIsVisible(true)
                .map_err(|e| FensterFehler::WebView(e.to_string()))?;
        }
        fokus_an_die_seite(fenster, HAUPTFENSTER);
        melde_fenstermass(&controller, fenster);
        info!(%url, "Anwendungsfenster offen");
        lief.set(true);
        nachrichtenschleife()
    })();
    // Auch wer das Fenster schon beim Aufbau schliesst, will das Programm beenden und keine Fehlermeldung lesen.
    let war_offen = lief.get() || !fenster_gilt(fenster, HAUPTFENSTER);
    let beendet = schliesse_alle_fenster(None);
    let abschluss = FENSTER.with(|f| {
        f.try_borrow_mut()
            .ok()
            .and_then(|mut f| f.frischer_bestand())
    });
    if abschluss.is_some() {
        // SICHERHEIT: Der eigene Thread hat keine Fenster und keine Bauten
        // mehr. Ein initialer Pumpenabbruch kann unser WM_QUIT noch enthalten;
        // nur unsere eigenen Nachrichten vor Wiederaufruf entfernen.
        unsafe {
            let mut msg = Wm::MSG::default();
            while Wm::PeekMessageW(&mut msg, None, Wm::WM_QUIT, Wm::WM_QUIT, Wm::PM_REMOVE)
                .as_bool()
            {}
            while Wm::PeekMessageW(&mut msg, None, SCHLIESSEN, SCHLIESSEN, Wm::PM_REMOVE).as_bool()
            {
            }
            while Wm::PeekMessageW(
                &mut msg,
                None,
                VERDECKUNG_PRUEFEN,
                VERDECKUNG_PRUEFEN,
                Wm::PM_REMOVE,
            )
            .as_bool()
            {}
        }
    }
    let sauber = beendet && abschluss == Some(false);
    schlussurteil(ergebnis, war_offen, sauber)
}

/// Zeigt das Hauptfenster zum ersten Mal.
///
/// Der erste `ShowWindow` eines Prozesses zeigt nicht wie verlangt, sondern mit der Startvorgabe des Starters
/// (STARTUPINFO, Microsoft-Doku zu `ShowWindow`). Startet jemand die Engine mit `-WindowStyle Hidden`, damit ihre
/// Konsole verborgen bleibt, bliebe ohne den zweiten Ruf auch dieses Fenster verborgen.
fn zeige(fenster: HWND, maximiert: bool) {
    let (erster, zweiter) = if maximiert {
        (Wm::SW_SHOWMAXIMIZED, Wm::SW_SHOWMAXIMIZED)
    } else {
        (Wm::SW_SHOW, Wm::SW_SHOWNORMAL)
    };
    // SICHERHEIT: Eigenes HWND auf seinem Thread.
    unsafe {
        let _ = Wm::ShowWindow(fenster, erster);
        let verborgen = !Wm::IsWindowVisible(fenster).as_bool();
        if verborgen
            || (maximiert && !Wm::IsZoomed(fenster).as_bool() && !Wm::IsIconic(fenster).as_bool())
        {
            let _ = Wm::ShowWindow(fenster, zweiter);
            info!(
                verborgen,
                maximiert, "Startvorgabe galt zuerst - zweiter ShowWindow"
            );
        }
    }
}

/// War das Fenster offen, ist jeder Fehler [`FensterFehler::NachDemLauf`], und das Programm endet wie nach jedem
/// Schliessen. Ging es nie auf, bleibt der erste Grund stehen; ein unsauberer Abbau dahinter ist nur die Folge.
fn schlussurteil(
    ergebnis: Result<(), FensterFehler>,
    war_offen: bool,
    sauber: bool,
) -> Result<(), FensterFehler> {
    match ergebnis {
        Err(e) if war_offen => Err(FensterFehler::NachDemLauf(e.to_string())),
        Err(e) => Err(e),
        Ok(()) if !sauber => Err(FensterFehler::NachDemLauf(
            "Eigener Fensterabschluss fehlgeschlagen oder unbestaetigt".into(),
        )),
        Ok(()) => Ok(()),
    }
}

/// Registriert die Fensterklasse und legt das eigene HWND an.
fn lege_fenster_an(titel: &str, nummer: usize, lage: Fensterlage) -> Result<HWND, FensterFehler> {
    // SICHERHEIT: Eine UI-Thread-Fensterklasse mit fester FFI-Signatur.
    unsafe {
        let instanz = GetModuleHandleW(None)
            .map(|h| HINSTANCE(h.0))
            .map_err(|e| FensterFehler::Fenster(e.to_string()))?;
        let klasse = Wm::WNDCLASSW {
            lpfnWndProc: Some(fensterprozess),
            lpszClassName: w!("HadesFenster"),
            hInstance: instanz,
            // Das Zeichen liegt als Nummer 1 in der EXE (`build.rs`). Das kleine für die Titelzeile sucht Windows im selben Satz
            // aus, solange die Klasse keines nennt.
            hIcon: Wm::LoadIconW(Some(instanz), PCWSTR(std::ptr::without_provenance(1)))
                .unwrap_or_default(),
            hCursor: Wm::LoadCursorW(None, Wm::IDC_ARROW).unwrap_or_default(),
            hbrBackground: farbe::pinsel(),
            ..Default::default()
        };
        if Wm::RegisterClassW(&klasse) == 0 {
            // Die Klasse gibt es schon, und sie hat ihren Pinsel.
            farbe::gib_zurueck(klasse.hbrBackground);
        }
        let name = HSTRING::from(titel);
        let hwnd = Wm::CreateWindowExW(
            Default::default(),
            w!("HadesFenster"),
            PCWSTR(name.as_ptr()),
            // CLIPCHILDREN: Der Pinsel malt nie über die Browserfläche, sonst flackert sie beim Ziehen am Rand.
            Wm::WS_OVERLAPPEDWINDOW | Wm::WS_CLIPCHILDREN,
            lage.x,
            lage.y,
            lage.breite,
            lage.hoehe,
            None,
            None,
            Some(instanz),
            None,
        )
        .map_err(|e| FensterFehler::Fenster(e.to_string()))?;
        farbe::rahmen(hwnd);
        // USERDATA enthaelt ausschliesslich die panikfreie positive Nummer,
        // keinen heap-/COM-Zeiger. Null als Rueckgabe kann auch Erfolg sein.
        SetLastError(WIN32_ERROR(0));
        let alt = Wm::SetWindowLongPtrW(hwnd, Wm::GWLP_USERDATA, nummer as isize);
        let fehler = GetLastError();
        if alt == 0 && fehler.0 != 0 {
            if Wm::DestroyWindow(hwnd).is_err() {
                merke_abschlussfehler();
            }
            return Err(FensterFehler::Fenster(format!(
                "USERDATA nicht gesetzt: {fehler:?}"
            )));
        }
        // Noch verborgen: Grösse und Lage für den eigenen Monitor setzen, bevor
        // jemand das Fenster sieht. Scheitert das, bleibt das vorläufige Mass -
        // ein zu kleines Fenster ist kein Grund, ohne Fenster zu starten.
        match bemesse(hwnd, lage) {
            Ok((dpi, ziel)) => info!(
                nummer,
                "Fensterlage: dpi={dpi} {}x{} bei {},{}",
                ziel.right.saturating_sub(ziel.left),
                ziel.bottom.saturating_sub(ziel.top),
                ziel.left,
                ziel.top
            ),
            Err(e) => warn!(nummer, fehler = %e, "Fensterlage nicht nach DPI gesetzt"),
        }
        Ok(hwnd)
    }
}

/// Baut die WebView2-Umgebung.
///
/// Mit eigenem Benutzerdatenordner: Ohne Angabe legt WebView2 ihn neben
/// die EXE, also in `target/release/`. Ein `cargo clean` löschte damit alles,
/// was der Browser sich gemerkt hat, und in einem Programmverzeichnis darf
/// man ohnehin nicht schreiben.
fn baue_umgebung() -> Result<ICoreWebView2Environment, FensterFehler> {
    let ordner = crate::orte::systemort()
        .unwrap_or_else(|| std::env::temp_dir().join("DJ HADES"))
        .join("webview");
    if let Err(e) = std::fs::create_dir_all(&ordner) {
        warn!(fehler = %e, ordner = %ordner.display(), "Benutzerdatenordner nicht anlegbar");
    }
    let ordner = HSTRING::from(ordner.as_os_str());

    let bau = BauWache::beginnen().map_err(|e| FensterFehler::WebView(e.to_string()))?;
    let bau_api = Rc::clone(&bau);
    let bau_callback = Rc::clone(&bau);
    let (sender, empfaenger) = mpsc::channel();
    CreateCoreWebView2EnvironmentCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| {
            // SICHERHEIT: Beide Zeiger zeigen auf nullterminierte UTF-16-Texte, die diesen
            // Aufruf überleben.
            unsafe {
                let ergebnis = CreateCoreWebView2EnvironmentWithOptions(
                    PCWSTR::null(),
                    PCWSTR(ordner.as_ptr()),
                    None,
                    &handler,
                )
                .map_err(webview2_com::Error::WindowsError);
                if ergebnis.is_err() {
                    bau_api.ende();
                }
                ergebnis
            }
        }),
        Box::new(move |code, umgebung| {
            let ergebnis = code.map(|()| {
                let _ = sender.send(umgebung);
            });
            bau_callback.ende();
            ergebnis
        }),
    )
    .map_err(|e| FensterFehler::WebView(e.to_string()))?;

    empfaenger
        .recv()
        .map_err(|_| FensterFehler::WebView("Umgebung kam nicht zurück".into()))?
        .ok_or_else(|| FensterFehler::WebView("Umgebung war leer".into()))
}

/// Hängt einen WebView-Controller in das Fenster.
fn baue_controller(
    umgebung: &ICoreWebView2Environment,
    fenster: HWND,
) -> Result<ICoreWebView2Controller, FensterFehler> {
    let bau = BauWache::beginnen().map_err(|e| FensterFehler::WebView(e.to_string()))?;
    let bau_api = Rc::clone(&bau);
    let bau_callback = Rc::clone(&bau);
    let (sender, empfaenger) = mpsc::channel();
    let umgebung = umgebung.clone();
    CreateCoreWebView2ControllerCompletedHandler::wait_for_async_operation(
        Box::new(move |handler| {
            // SICHERHEIT: `fenster` ist gültig und gehört diesem Thread.
            unsafe {
                let ergebnis = umgebung
                    .CreateCoreWebView2Controller(fenster, &handler)
                    .map_err(webview2_com::Error::WindowsError);
                if ergebnis.is_err() {
                    bau_api.ende();
                }
                ergebnis
            }
        }),
        Box::new(move |code, controller| {
            let ergebnis = code.and_then(|()| {
                if !fenster_gilt(fenster, HAUPTFENSTER) {
                    if let Some(controller) = controller {
                        // SICHERHEIT: Echter spaeter eigener Callback vor COMende.
                        let _ = schliesse_controller(&controller);
                    }
                    return Err(com_fehler("Hauptcontroller nach Fensterende"));
                }
                let _ = sender.send(controller);
                Ok(())
            });
            bau_callback.ende();
            ergebnis
        }),
    )
    .map_err(|e| FensterFehler::WebView(e.to_string()))?;

    empfaenger
        .recv()
        .map_err(|_| FensterFehler::WebView("Controller kam nicht zurück".into()))?
        .ok_or_else(|| FensterFehler::WebView("Controller war leer".into()))
}

/// Zieht die WebView auf die Innenfläche des Fensters.
///
/// `GetClientRect` liefert im Per-Monitor-v2-Fenster physische Pixel, und
/// genau die erwartet `SetBounds` im Vorgabemodus `USE_RAW_PIXELS`.
fn passe_groesse_an(controller: &ICoreWebView2Controller, fenster: HWND) {
    let mut flaeche = RECT::default();
    // SICHERHEIT: `fenster` ist gültig, `flaeche` ist ein gültiges,
    // beschreibbares Rechteck auf dem Stack.
    unsafe {
        if Wm::GetClientRect(fenster, &mut flaeche).is_ok() {
            let _ = controller.SetBounds(flaeche);
        }
    }
}

/// Eine Zeile im Protokoll, an der sich das Fenstermass ohne Bild prüfen lässt: DPI
/// des Fensters, Rasterungsmass der WebView, ob WebView2 den Monitor selbst
/// verfolgt, ob die Bounds Rohpixel sind, und die Innenfläche in Pixeln. Bei 125 %
/// erwartet: dpi=120, rasterung=1.250, verfolgt=true, rohpixel=true.
fn melde_fenstermass(controller: &ICoreWebView2Controller, fenster: HWND) {
    let mut flaeche = RECT::default();
    let mut rasterung = 0.0_f64;
    let mut verfolgt = windows::core::BOOL::from(false);
    let mut modus = COREWEBVIEW2_BOUNDS_MODE::default();
    // SICHERHEIT: Eigener Controller auf seinem UI-Thread, eigenes HWND; alle
    // Ausgabezeiger zeigen auf Stack-Werte dieser Funktion. Nur lesen.
    let (dpi, gelesen) = unsafe {
        let dpi = HiDpi::GetDpiForWindow(fenster);
        let _ = Wm::GetClientRect(fenster, &mut flaeche);
        let gelesen = match controller.cast::<ICoreWebView2Controller3>() {
            Ok(dritter) => {
                let raster = dritter.RasterizationScale(&mut rasterung);
                let monitor = dritter.ShouldDetectMonitorScaleChanges(&mut verfolgt);
                let bounds = dritter.BoundsMode(&mut modus);
                raster.and(monitor).and(bounds)
            }
            Err(e) => Err(e),
        };
        (dpi, gelesen)
    };
    if let Err(e) = gelesen {
        warn!(fehler = %e, "Rasterungsmass der WebView nicht lesbar");
    }
    info!(
        "Fenstermass: dpi={dpi} rasterung={rasterung:.3} verfolgt={} rohpixel={} innen={}x{}",
        verfolgt.as_bool(),
        modus == COREWEBVIEW2_BOUNDS_MODE_USE_RAW_PIXELS,
        flaeche.right.saturating_sub(flaeche.left),
        flaeche.bottom.saturating_sub(flaeche.top)
    );
}

// ── Verdeckte 3D-Fenster

/// So viele Schritte geht die Suche in der Z-Ordnung höchstens nach oben.
/// Eine `GetWindow`-Schleife muss bei sich ändernder Z-Ordnung nicht enden
/// (Microsoft-Doku zu `GetWindow`); ein Desktop trägt einige hundert
/// Top-Level-Fenster.
const Z_SCHRITTE_HOECHSTENS: usize = 4096;

thread_local! {
    /// Eine Prüfung ist eingereiht und noch nicht gelaufen.
    static PRUEFUNG_AUSSTEHT: Cell<bool> = const { Cell::new(false) };
    /// Die Nummer des Fensters im Zug, sonst 0. Solange ist alles sichtbar
    /// und es wird nicht geprüft.
    static ZUG: Cell<usize> = const { Cell::new(0) };
    /// Der zuletzt gemerkte Platz des Hauptfensters, damit nur ein neuer geschrieben wird.
    static GEMERKT: Cell<Option<Fensterplatz>> = const { Cell::new(None) };
}

/// Ob `oben` das Rechteck `unten` ganz enthält, Kanten eingeschlossen. Ein
/// leeres Rechteck umschliesst nie und wird nie umschlossen.
fn umschliesst(oben: &RECT, unten: &RECT) -> bool {
    let leer = |r: &RECT| r.right <= r.left || r.bottom <= r.top;
    !leer(oben)
        && !leer(unten)
        && oben.left <= unten.left
        && oben.top <= unten.top
        && oben.right >= unten.right
        && oben.bottom >= unten.bottom
}

/// Die Regel ohne Win32. `None` heisst nichts tun: kein 3D-Popup, unsichtbar
/// oder minimiert (das Minimieren regelt WebView2 selbst). Sonst, ob die
/// WebView verborgen sein soll.
fn soll_verbergen(
    ist3d: bool,
    sichtbar: bool,
    minimiert: bool,
    vordergrund: bool,
    verdeckt: bool,
) -> Option<bool> {
    if !ist3d || !sichtbar || minimiert {
        return None;
    }
    Some(verdeckt && !vordergrund)
}

/// Was die Prüfung je eigenem Fenster braucht – unter einem kurzen Borrow
/// kopiert, damit Win32 und COM ausserhalb von TLS laufen.
struct Sichtstand {
    hwnd: HWND,
    nummer: usize,
    deck: Option<char>,
    verborgen: bool,
    controller: Option<Rc<ICoreWebView2Controller>>,
}

fn sichtstaende() -> Option<Vec<Sichtstand>> {
    FENSTER.with(|f| {
        let f = f.try_borrow().ok()?;
        if f.schliesst {
            return None;
        }
        // Rc::clone ruft kein COM-AddRef auf (wie controller_fuer).
        let staende = f.fenster.iter().map(|f| Sichtstand {
            hwnd: f.hwnd,
            nummer: f.nummer,
            deck: f.ansicht3d,
            verborgen: f.verborgen,
            controller: f.controller.as_ref().map(Rc::clone),
        });
        Some(staende.collect())
    })
}

/// Reiht höchstens eine Prüfung ein, und zwar beim Pult: Eine Nachricht an
/// ein Popup, das gerade zerstört wird, ginge mit ihm unter, und der Merker
/// hinge. Nur ohne Pult im Bestand (beim Anlegen) an `hwnd` selbst.
fn plane_verdeckungspruefung(hwnd: HWND, nummer: usize) {
    if PRUEFUNG_AUSSTEHT.get() || ZUG.get() != 0 {
        return;
    }
    let ziel = FENSTER.with(|f| {
        let f = f.try_borrow().ok()?;
        if f.schliesst {
            return None;
        }
        let pult = f.fenster.iter().find(|f| f.art == Fensterart::Haupt);
        Some(pult.map_or((hwnd, nummer), |p| (p.hwnd, p.nummer)))
    });
    let Some((ziel, zielnummer)) = ziel else {
        return;
    };
    // SICHERHEIT: Nur eine Nachricht an ein eigenes HWND; die Nummer im
    // wParam bindet sie wie bei Schliessen an genau dieses Fenster.
    let ergebnis = unsafe {
        Wm::PostMessageW(
            Some(ziel),
            VERDECKUNG_PRUEFEN,
            WPARAM(zielnummer),
            LPARAM(0),
        )
    };
    if let Err(e) = &ergebnis {
        warn!(nummer, fehler = %e, "Verdeckungspruefung nicht eingereiht");
    }
    PRUEFUNG_AUSSTEHT.set(ergebnis.is_ok());
}

/// Prüft jedes 3D-Popup und setzt seine WebView-Sichtbarkeit, wo sie vom
/// gemerkten Stand abweicht. Erst alle Abfragen, dann COM: `SetIsVisible`
/// darf reentrant Nachrichten liefern, die Abfragen sehen also einen Bestand,
/// in dem jedes HWND noch lebt (zerstört wird nur auf diesem Thread).
fn pruefe_verdeckung() {
    if ZUG.get() != 0 {
        return;
    }
    let Some(bestand) = sichtstaende() else {
        return;
    };
    // SICHERHEIT: Reine Abfrage ohne Zeiger; null passt zu keinem eigenen HWND.
    let vorn = unsafe { Wm::GetForegroundWindow() };
    let ziele: Vec<Option<bool>> = bestand
        .iter()
        .map(|p| sichtziel(p, &bestand, vorn))
        .collect();
    for (p, ziel) in bestand.iter().zip(ziele) {
        if let Some(verbergen) = ziel
            && verbergen != p.verborgen
        {
            setze_verborgen(p, verbergen, "Verdeckung");
        }
    }
}

/// Soll die WebView von `p` verborgen sein? `None`: nichts tun.
fn sichtziel(p: &Sichtstand, bestand: &[Sichtstand], vorn: HWND) -> Option<bool> {
    // Kein 3D-Popup, oder noch im Bau (kein Controller): nichts zu setzen.
    if p.deck.is_none() || p.controller.is_none() {
        return None;
    }
    // SICHERHEIT: Eigenes lebendes HWND aus dem Schnappschuss, reine Abfragen.
    let (sichtbar, minimiert) = unsafe {
        (
            Wm::IsWindowVisible(p.hwnd).as_bool(),
            Wm::IsIconic(p.hwnd).as_bool(),
        )
    };
    let verdeckt = sichtbar && !minimiert && ist_verdeckt(p.hwnd, bestand);
    soll_verbergen(true, sichtbar, minimiert, p.hwnd == vorn, verdeckt)
}

/// Ob ein eigenes Fenster, das in der Z-Ordnung über `p` liegt, als
/// Verdecker taugt und `p` ganz umschliesst. Fremde HWNDs zählen nicht.
fn ist_verdeckt(p: HWND, bestand: &[Sichtstand]) -> bool {
    let mut unten = RECT::default();
    // SICHERHEIT: Eigenes HWND, gültiges Stack-RECT.
    if unsafe { Wm::GetWindowRect(p, &mut unten) }.is_err() {
        return false;
    }
    // Erst die Kandidaten: Ohne einen (nebeneinander) entfällt die Suche.
    let deckende: Vec<HWND> = bestand
        .iter()
        .map(|f| f.hwnd)
        .filter(|&w| w != p && deckt_ganz(w, &unten))
        .collect();
    if deckende.is_empty() {
        return false;
    }
    let mut darueber = p;
    for _ in 0..Z_SCHRITTE_HOECHSTENS {
        // SICHERHEIT: Reine Abfrage.
        let Ok(w) = (unsafe { Wm::GetWindow(darueber, Wm::GW_HWNDPREV) }) else {
            return false;
        };
        if deckende.contains(&w) {
            return true;
        }
        darueber = w;
    }
    false
}

/// Ob das eigene Fenster `w` sichtbar, nicht minimiert und nicht cloaked ist
/// und `unten` ganz umschliesst. Was sich nicht lesen lässt, zählt nicht: Im
/// Zweifel bleibt das 3D-Fenster sichtbar.
fn deckt_ganz(w: HWND, unten: &RECT) -> bool {
    let mut cloaked = 0_u32;
    let mut oben = RECT::default();
    // SICHERHEIT: Eigenes HWND auf diesem Thread. Die Ausgabezeiger zeigen auf
    // Stack-Werte dieser Funktion; DWMWA_CLOAKED schreibt ein DWORD, und die
    // übergebene Grösse ist die eines u32.
    unsafe {
        if !Wm::IsWindowVisible(w).as_bool() || Wm::IsIconic(w).as_bool() {
            return false;
        }
        let groesse = std::mem::size_of::<u32>() as u32;
        let gelesen = DwmGetWindowAttribute(w, DWMWA_CLOAKED, (&raw mut cloaked).cast(), groesse);
        if gelesen.is_err() || cloaked != 0 {
            return false;
        }
        Wm::GetWindowRect(w, &mut oben).is_ok() && umschliesst(&oben, unten)
    }
}

/// Setzt die WebView eines 3D-Popups sichtbar oder verborgen und merkt den
/// Stand. COM erst nach jedem Borrow, mit dem Rc-Schnappschuss.
fn setze_verborgen(p: &Sichtstand, verbergen: bool, anlass: &str) {
    let (Some(deck), Some(controller)) = (p.deck, p.controller.as_ref()) else {
        return;
    };
    if !fenster_gilt(p.hwnd, p.nummer) {
        return;
    }
    // SICHERHEIT: Eigener live Controller auf seinem UI-Thread, ausserhalb
    // jedes TLS-Borrows; der Rc hält ihn über den Aufruf.
    match unsafe { controller.SetIsVisible(!verbergen) } {
        Ok(()) => {
            merke_verborgen(p.hwnd, p.nummer, verbergen);
            info!(nummer = p.nummer, %deck, verborgen = verbergen, anlass, "3D-Fenster-Sichtbarkeit gesetzt");
        }
        Err(e) => {
            warn!(nummer = p.nummer, %deck, verborgen = verbergen, fehler = %e, "3D-Fenster-Sichtbarkeit nicht setzbar");
        }
    }
}

fn merke_verborgen(hwnd: HWND, nummer: usize, verborgen: bool) {
    FENSTER.with(|f| {
        if let Ok(mut f) = f.try_borrow_mut()
            && let Some(eintrag) = f
                .fenster
                .iter_mut()
                .find(|f| f.hwnd == hwnd && f.nummer == nummer)
        {
            eintrag.verborgen = verborgen;
        }
    });
}

fn zug_beginnt(nummer: usize) {
    ZUG.set(nummer);
    let Some(bestand) = sichtstaende() else {
        return;
    };
    for p in bestand.iter().filter(|p| p.verborgen) {
        setze_verborgen(p, false, "Zug");
    }
}

/// Keine zweite Pumpenschleife in WebView-Events; nur dieser Hauptloop.
fn nachrichtenschleife() -> Result<(), FensterFehler> {
    let mut nachricht = Wm::MSG::default();
    // SICHERHEIT: Gueltiger Stack-MSG. -1 ist Fehler, nicht BOOL=true.
    unsafe {
        loop {
            match Wm::GetMessageW(&mut nachricht, None, 0, 0).0 {
                -1 => {
                    return Err(FensterFehler::Fenster(
                        windows::core::Error::from_thread().to_string(),
                    ));
                }
                0 => return Ok(()),
                _ => {
                    let _ = Wm::TranslateMessage(&nachricht);
                    Wm::DispatchMessageW(&nachricht);
                }
            }
        }
    }
}

/// Die drei Auslöser der Verdeckungsprüfung, die danach unverändert an die
/// Standardprozedur gehen.
fn lage_geaendert(hwnd: HWND, nummer: usize, nachricht: u32) {
    match nachricht {
        Wm::WM_ENTERSIZEMOVE => zug_beginnt(nummer),
        Wm::WM_EXITSIZEMOVE => {
            ZUG.set(0);
            plane_verdeckungspruefung(hwnd, nummer);
            if ist_hauptfenster(nummer) {
                merke_platz(hwnd);
            }
        }
        _ => plane_verdeckungspruefung(hwnd, nummer),
    }
}

/// Alle Rust-Entnahmen sind panikfrei; kein COM-Aufruf unter einem TLS-Borrow.
/// WM_SIZE cloned nur Rc; Close nimmt ganze Besitzer heraus, ohne hier neue Fenster
/// oder Vektoren anzulegen. USERDATA wird nie als Zeiger dereferenziert.
extern "system" fn fensterprozess(
    hwnd: HWND,
    nachricht: u32,
    wparam: WPARAM,
    lparam: LPARAM,
) -> LRESULT {
    // SICHERHEIT: Win32-eigenes HWND; USERDATA ist null waehrend Create/NCDESTROY.
    let nummer = unsafe { Wm::GetWindowLongPtrW(hwnd, Wm::GWLP_USERDATA) };
    let nummer = usize::try_from(nummer).unwrap_or(0);
    match nachricht {
        exportdialog::DIALOG_NACHRICHT => {
            exportdialog::abarbeiten();
            LRESULT(0)
        }
        Wm::WM_SIZE => {
            if let Some(controller) = controller_fuer(hwnd, nummer) {
                passe_groesse_an(&controller, hwnd);
            }
            // Maximieren, Verkleinern, Anheften. Während eines Zugs kommt WM_SIZE je Pixel; den merkt sein Ende.
            let art = wparam.0 as u32;
            if ist_hauptfenster(nummer)
                && ZUG.get() == 0
                && (art == Wm::SIZE_MAXIMIZED || art == Wm::SIZE_RESTORED)
            {
                merke_platz(hwnd);
            }
            if nummer != 0 {
                sparen::groesse_geaendert(art == Wm::SIZE_MINIMIZED);
            }
            LRESULT(0)
        }
        Wm::WM_TIMER if ist_hauptfenster(nummer) && wparam.0 == sparen::UHR => {
            sparen::uhr_abgelaufen();
            LRESULT(0)
        }
        Wm::WM_SETFOCUS if nummer != 0 => {
            fokus_an_die_seite(hwnd, nummer);
            LRESULT(0)
        }
        Wm::WM_DPICHANGED => {
            // Anderer Monitor oder neue Skalierung. Windows schlägt in lParam die Lage für die
            // neue DPI vor; übernommen wie in der Microsoft-Doku, danach die WebView auf die
            // neue Innenfläche.
            let vorschlag = unsafe { (lparam.0 as *const RECT).as_ref().copied() };
            // Füllt es den Schirm, gilt der Schirm.
            if !vollbild::folgt_dem_schirm(hwnd)
                && let Some(lage) = vorschlag
            {
                // SICHERHEIT: Eigenes HWND auf seinem Thread, reine Zahlen.
                let _ = unsafe {
                    Wm::SetWindowPos(
                        hwnd,
                        None,
                        lage.left,
                        lage.top,
                        lage.right.saturating_sub(lage.left),
                        lage.bottom.saturating_sub(lage.top),
                        Wm::SWP_NOZORDER | Wm::SWP_NOACTIVATE,
                    )
                };
            }
            if let Some(controller) = controller_fuer(hwnd, nummer) {
                passe_groesse_an(&controller, hwnd);
            }
            info!(nummer, dpi = wparam.0 & 0xFFFF, "Fenster-DPI gewechselt");
            LRESULT(0)
        }
        Wm::WM_DISPLAYCHANGE if nummer != 0 => {
            vollbild::folgt_dem_schirm(hwnd);
            // SICHERHEIT: Unveraenderte Originalparameter an die Standardprozedur.
            unsafe { Wm::DefWindowProcW(hwnd, nachricht, wparam, lparam) }
        }
        SCHLIESSEN if nummer != 0 && wparam.0 == nummer => {
            info!(
                nummer,
                ?hwnd,
                gesendete_nummer = wparam.0,
                "Eigener Fensterschluss angekommen"
            );
            if !schliesse_eigenes_fenster(hwnd, nummer, false) {
                let _ = fordere_schliessen(hwnd, nummer);
            }
            LRESULT(0)
        }
        Wm::WM_CLOSE if nummer != 0 => {
            if ist_hauptfenster(nummer) {
                merke_platz(hwnd);
            }
            if !schliesse_eigenes_fenster(hwnd, nummer, false) {
                let _ = fordere_schliessen(hwnd, nummer);
            }
            LRESULT(0)
        }
        VERDECKUNG_PRUEFEN if nummer != 0 && wparam.0 == nummer => {
            PRUEFUNG_AUSSTEHT.set(false);
            pruefe_verdeckung();
            LRESULT(0)
        }
        SEITE_RETTEN if nummer != 0 && wparam.0 == nummer => {
            let rettung = if lparam.0 == Rettung::Browser as isize {
                Rettung::Browser
            } else {
                Rettung::Neuladen
            };
            rette_seite(hwnd, nummer, rettung);
            LRESULT(0)
        }
        Wm::WM_WINDOWPOSCHANGED | Wm::WM_ENTERSIZEMOVE | Wm::WM_EXITSIZEMOVE if nummer != 0 => {
            lage_geaendert(hwnd, nummer, nachricht);
            // SICHERHEIT: Unveraenderte Originalparameter an die Standardprozedur;
            // erst sie erzeugt aus WM_WINDOWPOSCHANGED WM_SIZE und WM_MOVE.
            unsafe { Wm::DefWindowProcW(hwnd, nachricht, wparam, lparam) }
        }
        Wm::WM_DESTROY if nummer != 0 => {
            vollbild::vergiss(hwnd);
            let beendet = schliesse_eigenes_fenster(hwnd, nummer, true);
            if ist_hauptfenster(nummer) && beendet {
                // SICHERHEIT: Nur Hauptfensterende beendet die UI-Thread-Pumpe.
                hauptfenster_zerstoert();
            }
            // Endet ein Zug mit seinem Fenster, kommt kein WM_EXITSIZEMOVE mehr.
            if ZUG.get() == nummer {
                ZUG.set(0);
            }
            // Ein Verdecker kann eben gegangen sein; beim Pult schliesst alles,
            // und `plane_verdeckungspruefung` tut dann nichts.
            plane_verdeckungspruefung(hwnd, nummer);
            sparen::groesse_geaendert(true);
            LRESULT(0)
        }
        Wm::WM_NCDESTROY => {
            // SICHERHEIT: Reine Nummer entfernen; kein dangling USERDATA-Zeiger.
            unsafe {
                Wm::SetWindowLongPtrW(hwnd, Wm::GWLP_USERDATA, 0);
                Wm::DefWindowProcW(hwnd, nachricht, wparam, lparam)
            }
        }
        // SICHERHEIT: Unveraenderte Originalparameter an die Standardprozedur.
        _ => unsafe { Wm::DefWindowProcW(hwnd, nachricht, wparam, lparam) },
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn eintrag(hwnd: isize, nummer: usize, art: Fensterart) -> EigenesFenster {
        EigenesFenster {
            nummer,
            hwnd: HWND(hwnd as *mut _),
            art,
            controller: None,
            auftrag: None,
            ansicht3d: None,
            verborgen: false,
            neuladungen: Neuladungen::default(),
        }
    }

    #[test]
    fn nur_seiten_und_browserprozess_werden_gerettet() {
        let art = COREWEBVIEW2_PROCESS_FAILED_KIND;
        assert_eq!(rettung_fuer(art(1)), Some(Rettung::Neuladen));
        assert_eq!(rettung_fuer(art(0)), Some(Rettung::Browser));
        for n in 2..=9 {
            assert_eq!(rettung_fuer(art(n)), None, "Art {n}");
        }
        assert_ne!(Rettung::Browser as isize, Rettung::Neuladen as isize);
        assert_eq!(prozessart(art(1)), "Seitenprozess beendet");
        assert_eq!(prozessgrund(None), "nicht genannt");
        assert_eq!(
            prozessgrund(Some(COREWEBVIEW2_PROCESS_FAILED_REASON(5))),
            "Speicher voll"
        );
    }

    #[test]
    fn nur_ein_nie_geoeffnetes_fenster_gilt_als_gescheitert() {
        let bau = || Err(FensterFehler::WebView("Runtime fehlt".into()));
        assert!(matches!(
            schlussurteil(bau(), false, false),
            Err(FensterFehler::WebView(g)) if g == "Runtime fehlt"
        ));
        assert!(matches!(
            schlussurteil(bau(), true, true),
            Err(FensterFehler::NachDemLauf(_))
        ));
        assert!(matches!(
            schlussurteil(Ok(()), true, false),
            Err(FensterFehler::NachDemLauf(_))
        ));
        assert!(schlussurteil(Ok(()), true, true).is_ok());
    }

    #[test]
    fn die_meldung_ohne_fenster_nennt_grund_und_adresse() {
        let t = text_kein_fenster("WebView2 fehlt", "http://127.0.0.1:1234/");
        assert!(
            t.contains("WebView2 fehlt") && t.contains("http://127.0.0.1:1234/"),
            "{t}"
        );
        assert!(text_seite_haelt_nicht("http://127.0.0.1:1234/").contains("127.0.0.1:1234"));
        let t = text_startfehler(
            "Port 1234 ließ sich nicht belegen",
            std::path::Path::new("D:/gast/logs"),
        );
        assert!(
            t.starts_with("DJ HADES ist nicht gestartet.")
                && t.contains("Port 1234")
                && t.ends_with("D:/gast/logs"),
            "{t}"
        );
    }

    #[test]
    fn popup_destroy_ist_keine_hauptfenster_quittung() {
        assert!(ist_hauptfenster(1));
        assert!(!ist_hauptfenster(0));
        assert!(!ist_hauptfenster(2));
        assert!(!ist_hauptfenster(usize::MAX));
    }

    #[test]
    fn resize_und_close_sind_an_eigenes_hwnd_und_nummer_gebunden() {
        let mut f = Fensterbestand::neu();
        f.fenster.push(eintrag(100, 1, Fensterart::Haupt));
        f.fenster.push(eintrag(200, 2, Fensterart::Popup));
        assert_eq!(
            f.finde(HWND(200 as *mut _), 2).map(|f| f.art),
            Some(Fensterart::Popup)
        );
        assert!(f.finde(HWND(100 as *mut _), 2).is_none());
        assert!(f.finde(HWND(200 as *mut _), 1).is_none());
        assert!(f.entferne(HWND(100 as *mut _), 2).is_none());
        assert_eq!(f.fenster.len(), 2);
    }

    #[test]
    fn gleicher_hwnd_nach_reuse_erbt_keinen_alten_auftrag() {
        let mut f = Fensterbestand::neu();
        f.fenster.push(eintrag(200, 2, Fensterart::Popup));
        assert!(f.entferne(HWND(200 as *mut _), 2).is_some());
        f.fenster.push(eintrag(200, 3, Fensterart::Popup));
        assert!(f.finde(HWND(200 as *mut _), 2).is_none());
        assert!(f.entferne(HWND(200 as *mut _), 2).is_none());
        assert_eq!(f.finde(HWND(200 as *mut _), 3).map(|f| f.nummer), Some(3));
    }

    #[test]
    fn hauptschluss_nimmt_alle_popups_zuerst_und_sperrt_neue_nummern() {
        let mut f = Fensterbestand::neu();
        f.fenster.push(eintrag(100, 1, Fensterart::Haupt));
        f.fenster.push(eintrag(200, 2, Fensterart::Popup));
        f.fenster.push(eintrag(300, 3, Fensterart::Popup));
        f.schliesst = true;
        assert!(f.neue_nummer().is_none());
        assert_eq!(f.naechstes_zum_schliessen().map(|f| f.nummer), Some(2));
        assert_eq!(f.naechstes_zum_schliessen().map(|f| f.nummer), Some(3));
        assert_eq!(f.naechstes_zum_schliessen().map(|f| f.nummer), Some(1));
        assert!(f.naechstes_zum_schliessen().is_none());
    }

    #[test]
    fn nummernueberlauf_ist_absage_und_keine_hwnd_aliasidentitaet() {
        let mut f = Fensterbestand::neu();
        assert_eq!(f.neue_nummer(), Some(2));
        f.naechste = isize::MAX as usize;
        assert!(f.neue_nummer().is_none());
        assert_eq!(f.naechste, isize::MAX as usize);
    }
    #[test]
    fn hauptclose_wartet_auf_alle_echten_async_createabschluesse() {
        let mut f = Fensterbestand::neu();
        assert!(f.bau_begonnen());
        assert!(f.bau_begonnen());
        f.schliesst = true;
        f.haupt_zerstoert = true;
        assert!(!f.bau_begonnen());
        assert_eq!(f.bau_beendet(), Some(false));
        assert_eq!(f.frischer_bestand(), None);
        assert_eq!(f.bau_beendet(), Some(true));
        assert_eq!(f.bau_beendet(), None);
        assert_eq!(f.frischer_bestand(), Some(false));
    }

    #[test]
    fn leere_spaete_cleanup_verliert_keinen_closefehler() {
        let mut f = Fensterbestand::neu();
        f.schliesst = true;
        f.haupt_zerstoert = true;
        f.abschlussfehler = true;
        assert!(f.naechstes_zum_schliessen().is_none());
        assert_eq!(f.frischer_bestand(), Some(true));
        assert!(f.abschlussfehler);
        assert!(f.schliesst);
        assert!(f.haupt_zerstoert);
        assert!(!f.bau_begonnen());
        assert!(f.neue_nummer().is_none());
        assert_eq!(f.frischer_bestand(), Some(true));
    }

    #[test]
    fn zweiter_oeffne_startet_mit_frischem_hauptende_und_monotonen_nummern() {
        let mut f = Fensterbestand::neu();
        assert_eq!(f.neue_nummer(), Some(2));
        f.schliesst = true;
        f.haupt_zerstoert = true;
        assert_eq!(f.frischer_bestand(), Some(false));
        assert!(f.bau_begonnen());
        assert_eq!(f.bau_beendet(), Some(false));
        assert_eq!(f.neue_nummer(), Some(3));
    }

    // ── Masse und DPI

    fn rechteck(left: i32, top: i32, right: i32, bottom: i32) -> RECT {
        RECT {
            left,
            top,
            right,
            bottom,
        }
    }

    #[test]
    fn dip_werden_mit_der_monitor_dpi_zu_pixeln() {
        // 100 %, 125 %, 150 %, 200 %: das Startfenster und das Schnittfenster.
        assert_eq!(skaliere(1440, 96), 1440);
        assert_eq!(skaliere(1440, 120), 1800);
        assert_eq!(skaliere(960, 120), 1200);
        assert_eq!(skaliere(1200, 144), 1800);
        assert_eq!(skaliere(760, 144), 1140);
        assert_eq!(skaliere(1440, 192), 2880);
        assert_eq!(skaliere(-100, 120), -125);
        // DPI 0 heisst „unbekannt“: Grundlage 96.
        assert_eq!(skaliere(1440, 0), 1440);
        assert_eq!(wirksame_dpi(0), 96);
        assert_eq!(wirksame_dpi(144), 144);
    }

    #[test]
    fn halbe_pixel_runden_auf_und_nichts_laeuft_ueber() {
        // 2 * 120 / 96 = 2,5 -> 3 (wie MulDiv); 1 * 120 / 96 = 1,25 -> 1.
        assert_eq!(skaliere(2, 120), 3);
        assert_eq!(skaliere(1, 120), 1);
        assert_eq!(skaliere(-2, 120), -3);
        assert_eq!(skaliere(-1, 120), -1);
        // Gesättigt statt übergelaufen, in beide Richtungen.
        assert_eq!(skaliere(i32::MAX, 192), i32::MAX);
        assert_eq!(skaliere(i32::MIN, 192), i32::MIN);
        assert_eq!(skaliere(i32::MAX, u32::MAX), i32::MAX);
        assert_eq!(skaliere(i32::MIN, u32::MAX), i32::MIN);
    }

    #[test]
    fn startfenster_passt_bei_125_prozent_in_den_arbeitsbereich() {
        // 1440 x 960 DIP sind 1800 x 1200 Pixel - 168 mehr, als der Schirm hoch ist.
        let bereich = rechteck(0, 0, 1920, 1032);
        let wunsch = rechteck(26, 26, 26 + 1800, 26 + 1200);
        assert_eq!(
            in_arbeitsbereich(wunsch, bereich),
            rechteck(26, 0, 1826, 1032)
        );
    }

    #[test]
    fn was_in_den_arbeitsbereich_passt_bleibt_wie_es_ist() {
        let bereich = rechteck(0, 0, 1920, 1040);
        let wunsch = rechteck(26, 26, 26 + 1440, 26 + 960);
        assert_eq!(in_arbeitsbereich(wunsch, bereich), wunsch);
    }

    #[test]
    fn zu_grosses_fenster_wird_gekuerzt_und_an_die_ecke_gelegt() {
        // 1366 x 768 bei 100 %, Taskleiste 40 px: 1440 x 960 passen nicht.
        let bereich = rechteck(0, 0, 1366, 728);
        let wunsch = rechteck(100, 50, 100 + 1440, 50 + 960);
        assert_eq!(in_arbeitsbereich(wunsch, bereich), bereich);
    }

    #[test]
    fn ueber_den_rand_ragendes_fenster_wird_nur_verschoben() {
        let bereich = rechteck(0, 0, 1920, 1040);
        let wunsch = rechteck(1500, 900, 1500 + 800, 900 + 600);
        assert_eq!(
            in_arbeitsbereich(wunsch, bereich),
            rechteck(1120, 440, 1920, 1040)
        );
        // Zweiter Monitor rechts, Taskleiste oben: nach rechts und unten hinein.
        let rechts = rechteck(1920, 40, 3840, 1080);
        assert_eq!(
            in_arbeitsbereich(rechteck(1900, 0, 2700, 600), rechts),
            rechteck(1920, 40, 2720, 640)
        );
    }

    #[test]
    fn arbeitsbereich_randfaelle_panikfrei() {
        // Leerer Bereich (Abfrage gescheitert): der Wunsch bleibt stehen.
        let wunsch = rechteck(10, 20, 30, 40);
        assert_eq!(in_arbeitsbereich(wunsch, RECT::default()), wunsch);
        // Ein Wunsch über den ganzen i32-Raum wird der Bereich selbst.
        let bereich = rechteck(0, 0, 1920, 1040);
        let riesig = rechteck(i32::MIN, i32::MIN, i32::MAX, i32::MAX);
        assert_eq!(in_arbeitsbereich(riesig, bereich), bereich);
        // Vertauschte Kanten ergeben mindestens ein Pixel, kein negatives Mass.
        assert_eq!(
            in_arbeitsbereich(rechteck(50, 50, 10, 10), rechteck(0, 0, 100, 100)),
            rechteck(50, 50, 51, 51)
        );
        // Ein Bereich über den ganzen i32-Raum klemmt nichts.
        let alles = rechteck(i32::MIN, i32::MIN, i32::MAX, i32::MAX);
        assert_eq!(
            in_arbeitsbereich(rechteck(0, 0, 10, 10), alles),
            rechteck(0, 0, 10, 10)
        );
    }

    #[test]
    fn nur_ein_zu_grosses_startmass_erscheint_maximiert() {
        assert!(!passt_hinein((1800, 1200), rechteck(0, 0, 1920, 1032)));
        assert!(!passt_hinein((1950, 900), rechteck(0, 0, 1920, 1032)));
        assert!(passt_hinein((1440, 960), rechteck(0, 0, 1920, 1040)));
        assert!(passt_hinein((1440, 960), rechteck(-1920, 0, 0, 1040)));
    }

    #[test]
    fn ein_minimiertes_fenster_merkt_wohin_es_zurueckkehrt() {
        let lage = |zeigen: Wm::SHOW_WINDOW_CMD, flags| Wm::WINDOWPLACEMENT {
            showCmd: zeigen.0 as u32,
            flags,
            rcNormalPosition: rechteck(10, 20, 1210, 820),
            ..Default::default()
        };
        let ohne = Wm::WINDOWPLACEMENT_FLAGS(0);
        for (zeigen, flags, maximiert) in [
            (Wm::SW_SHOWNORMAL, ohne, false),
            (Wm::SW_SHOWMAXIMIZED, ohne, true),
            (Wm::SW_SHOWMINIMIZED, ohne, false),
            (Wm::SW_SHOWMINIMIZED, Wm::WPF_RESTORETOMAXIMIZED, true),
            // Das Flag gilt nur für ein minimiertes Fenster.
            (Wm::SW_SHOWNORMAL, Wm::WPF_RESTORETOMAXIMIZED, false),
        ] {
            let platz = platz_aus(&lage(zeigen, flags));
            assert_eq!(platz.maximiert, maximiert, "{zeigen:?} {flags:?}");
            assert_eq!(
                (platz.links, platz.oben, platz.rechts, platz.unten),
                (10, 20, 1210, 820)
            );
        }
    }

    #[test]
    fn hauptfenster_wuenscht_1440_mal_960_dip_samt_rahmen() {
        let lage = Fensterlage::haupt();
        assert_eq!(lage.x, Wm::CW_USEDEFAULT);
        assert!(!lage.innen);
        // Ohne Innenmass kein Win32-Aufruf: reine Rechnung.
        assert_eq!(aussenmass(lage, 96).ok(), Some((1440, 960)));
        assert_eq!(aussenmass(lage, 120).ok(), Some((1800, 1200)));
    }

    #[test]
    fn zusatzfenster_bekommt_den_rahmen_der_eigenen_dpi_dazu() {
        // window.open('...', 'hades-schnitt', 'width=1200,height=760') bei 125 %:
        // Innenfläche 1500 x 950 Pixel, der Rahmen von AdjustWindowRectExForDpi
        // kommt dazu - echter Win32-Aufruf, ohne Fenster.
        let lage = Fensterlage {
            x: Wm::CW_USEDEFAULT,
            y: Wm::CW_USEDEFAULT,
            breite: ZUSATZ_BREITE,
            hoehe: ZUSATZ_HOEHE,
            innen: true,
        };
        let (breite, hoehe) = aussenmass(lage, 120).expect("AdjustWindowRectExForDpi");
        assert!((1501..1600).contains(&breite), "Breite {breite}");
        assert!((951..1100).contains(&hoehe), "Höhe {hoehe}");
        // Der Rahmen wächst mit der DPI: bei 200 % breiter als bei 125 %.
        let (breite_200, _) = aussenmass(lage, 192).expect("AdjustWindowRectExForDpi");
        assert!(
            breite_200 - 2400 > breite - 1500,
            "{breite_200} gegen {breite}"
        );
    }

    #[test]
    fn fensterthread_wird_per_monitor_v2() {
        // Echter Aufruf: setzt das DPI-Bewusstsein des Testprozesses. Danach muss dieser
        // Thread Per Monitor v2 sein - über den Prozesswert oder über den Thread-Weg.
        dpi_bewusst_machen();
        dpi_bewusst_machen();
        // SICHERHEIT: Reine Zustandsabfrage ohne Zeiger.
        let v2 = unsafe {
            HiDpi::AreDpiAwarenessContextsEqual(
                HiDpi::GetThreadDpiAwarenessContext(),
                HiDpi::DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2,
            )
        };
        assert!(v2.as_bool());
    }

    // ── Fenstertitel

    #[test]
    fn popup_titel_nennt_schnitt_und_3d_und_sonst_zusatzfenster() {
        const ZUSATZ: &str = "Zusatzfenster — DJ HADES";
        assert_eq!(
            popup_titel("hades-schnitt", "http://127.0.0.1:7788/schnitt.html"),
            "Schnitt — DJ HADES"
        );
        assert_eq!(
            popup_titel("", "http://127.0.0.1:7788/welle3d.html?deck=c"),
            "3D · Deck C — DJ HADES"
        );
        // Weitere Abfrageteile und ein Anker stören nicht.
        assert_eq!(
            popup_titel(
                "welle3d-Kontrolle",
                "http://127.0.0.1:7989/welle3d.html?pruef=opener&deck=b#x"
            ),
            "3D · Deck B — DJ HADES"
        );
        assert_eq!(
            popup_titel("", "http://127.0.0.1:7788/welle3d.html?deck=p"),
            "3D · Deck P — DJ HADES"
        );
        // Kein Deck, ein Deck außerhalb a bis p, zwei Zeichen, groß geschrieben,
        // ein Deck nur im Anker, ein fremdes Fenster mit Namen.
        for (name, uri) in [
            ("", "http://127.0.0.1:7788/welle3d.html?deck=q"),
            ("", "http://127.0.0.1:7788/welle3d.html"),
            ("", "http://127.0.0.1:7788/welle3d.html?pruef=opener"),
            ("", "http://127.0.0.1:7788/welle3d.html?deck=ab"),
            ("", "http://127.0.0.1:7788/welle3d.html?deck=A"),
            ("", "http://127.0.0.1:7788/welle3d.html?deck="),
            ("", "http://127.0.0.1:7788/welle3d.html#?deck=a"),
            ("hades-mixer", "http://127.0.0.1:7788/?panel=mixer"),
        ] {
            assert_eq!(popup_titel(name, uri), ZUSATZ, "{name} {uri}");
        }
        // Kontrolle des Pfadvergleichs: nur die Seite selbst, kein Name,
        // der auf `welle3d.html` endet.
        assert_eq!(
            popup_titel("", "http://127.0.0.1:7788/xwelle3d.html?deck=a"),
            ZUSATZ
        );
        assert_eq!(
            welle3d_deck("http://127.0.0.1:7788/welle3d.html?deck=a"),
            Some('a')
        );
        assert_eq!(
            welle3d_deck("http://127.0.0.1:7788/xwelle3d.html?deck=a"),
            None
        );
    }

    // ── Verdeckte 3D-Fenster

    #[test]
    fn umschliesst_nur_ganz_und_mit_den_kanten() {
        let p = rechteck(930, 40, 1907, 812);
        assert!(umschliesst(&p, &p));
        assert!(umschliesst(&rechteck(0, 0, 1920, 1032), &p));
        // Oben je Kante 1 px kleiner.
        for oben in [
            rechteck(931, 40, 1907, 812),
            rechteck(930, 41, 1907, 812),
            rechteck(930, 40, 1906, 812),
            rechteck(930, 40, 1907, 811),
        ] {
            assert!(!umschliesst(&oben, &p), "{oben:?}");
        }
        // Gleiches Mass, verschoben.
        assert!(!umschliesst(&rechteck(931, 41, 1908, 813), &p));
        assert!(!umschliesst(&rechteck(929, 39, 1906, 811), &p));
        // Leer oben oder unten, auch ein leeres mitten in einem grossen.
        let gross = rechteck(0, 0, 1920, 1032);
        for leer in [
            RECT::default(),
            rechteck(100, 100, 100, 200),
            rechteck(100, 100, 200, 100),
            rechteck(200, 200, 100, 100),
        ] {
            assert!(!umschliesst(&leer, &p), "oben {leer:?}");
            assert!(!umschliesst(&gross, &leer), "unten {leer:?}");
        }
    }

    #[test]
    fn gegenprobe_weder_schnitt_noch_vereinigung_gilt_als_verdeckt() {
        // Das untere Fenster ist 1 px grösser und schaut am Rand hervor; eine
        // Schnittprüfung hielte es für verdeckt.
        let oben = rechteck(930, 40, 1907, 812);
        for unten in [
            rechteck(929, 40, 1907, 812),
            rechteck(930, 39, 1907, 812),
            rechteck(930, 40, 1908, 812),
            rechteck(930, 40, 1907, 813),
        ] {
            assert!(!umschliesst(&oben, &unten), "{unten:?}");
        }
        // Zwei Hälften decken zusammen ganz, jede für sich nicht. Gefragt wird
        // je Verdecker einzeln (`ist_verdeckt`), eine Vereinigung hielte es
        // für verdeckt.
        let p = rechteck(0, 0, 200, 100);
        assert!(!umschliesst(&rechteck(0, 0, 100, 100), &p));
        assert!(!umschliesst(&rechteck(100, 0, 200, 100), &p));
    }

    #[test]
    fn soll_verbergen_als_tafel_ueber_alle_eingaenge() {
        // (ist3d, sichtbar, minimiert, vordergrund, verdeckt) -> erwartet
        let tafel = [
            ((false, true, false, false, true), None), // Pult, Schnitt
            ((true, false, false, false, true), None), // unsichtbar
            ((true, true, true, false, true), None),   // minimiert: WebView2 selbst
            ((true, true, false, true, true), Some(false)), // vorn: nie
            ((true, true, false, false, true), Some(true)), // verdeckt
            ((true, true, false, false, false), Some(false)), // frei
            ((true, true, false, true, false), Some(false)), // frei und vorn
        ];
        for ((ist3d, sichtbar, minimiert, vorn, verdeckt), erwartet) in tafel {
            assert_eq!(
                soll_verbergen(ist3d, sichtbar, minimiert, vorn, verdeckt),
                erwartet,
                "{ist3d} {sichtbar} {minimiert} {vorn} {verdeckt}"
            );
        }
        // Alle 32 Eingänge: Nichts tun genau ohne 3D, unsichtbar oder
        // minimiert; verborgen nur ein verdecktes, das nicht vorn ist.
        for bits in 0..32_u8 {
            let b = |i: u8| bits & (1 << i) != 0;
            let (ist3d, sichtbar, minimiert, vorn, verdeckt) = (b(0), b(1), b(2), b(3), b(4));
            let ergebnis = soll_verbergen(ist3d, sichtbar, minimiert, vorn, verdeckt);
            let nichts = !ist3d || !sichtbar || minimiert;
            assert_eq!(ergebnis.is_none(), nichts, "{bits:05b}");
            assert_eq!(
                ergebnis == Some(true),
                !nichts && verdeckt && !vorn,
                "{bits:05b}"
            );
        }
    }

    #[test]
    fn eigene_nachrichten_haben_verschiedene_private_nummern() {
        let eigene = [
            SCHLIESSEN,
            VERDECKUNG_PRUEFEN,
            SEITE_RETTEN,
            exportdialog::DIALOG_NACHRICHT,
        ];
        for (i, a) in eigene.iter().enumerate() {
            // WM_APP bis 0xBFFF gehört der Anwendung.
            assert!((Wm::WM_APP..0xC000).contains(a), "{a:#x}");
            assert!(!eigene[i + 1..].contains(a), "{a:#x} doppelt");
        }
    }
}
