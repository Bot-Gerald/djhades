//! Das Anwendungsfenster auf dem Mac: dieselbe Oberfläche wie unter Windows, in einem `WKWebView`.
//!
//! Steuer-Pfad. Der Audio-Callback sieht davon nichts.
//!
//! AppKit und WebKit laufen nur auf dem Hauptfaden. Darum tauschen die Fäden hier ihre Rollen: [`fuehre`] gibt der Engine einen
//! Nebenfaden und behält den Hauptfaden.

#![cfg(target_os = "macos")]

use std::cell::{Cell, OnceCell, RefCell};
use std::ffi::c_void;
use std::path::{Path, PathBuf};
use std::ptr;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Mutex, PoisonError, mpsc};
use std::time::Instant;

use block2::{DynBlock, RcBlock};
use dispatch2::DispatchQueue;
use objc2::rc::{Retained, autoreleasepool};
use objc2::runtime::{AnyObject, Bool, NSObject, NSObjectProtocol, ProtocolObject, Sel};
use objc2::{
    ClassType, DefinedClass, MainThreadMarker, MainThreadOnly, Message, define_class, msg_send, sel,
};
use objc2_app_kit::{
    NSAlert, NSAlertFirstButtonReturn, NSAppearance, NSAppearanceNameAqua,
    NSAppearanceNameDarkAqua, NSApplication, NSApplicationActivationPolicy, NSApplicationDelegate,
    NSApplicationTerminateReply, NSAutoresizingMaskOptions, NSBackingStoreType, NSColor, NSEvent,
    NSEventModifierFlags, NSEventType, NSMenu, NSMenuItem, NSModalResponse, NSModalResponseOK,
    NSOpenPanel, NSPasteboard, NSPasteboardNameDrag, NSPasteboardURLReadingFileURLsOnlyKey,
    NSRunningApplication, NSSavePanel, NSScreen, NSTextField, NSView, NSWindow,
    NSWindowCollectionBehavior, NSWindowDelegate, NSWindowStyleMask, NSWorkspace,
};
use objc2_foundation::{
    NSActivityOptions, NSArray, NSBundle, NSDictionary, NSError, NSHTTPURLResponse,
    NSKeyValueObservingOptions, NSNotification, NSNumber, NSObjectNSKeyValueObserverRegistration,
    NSPoint, NSProcessInfo, NSRect, NSSize, NSString, NSURL, NSURLRequest, NSURLResponse,
};
use objc2_web_kit::{
    WKDownload, WKDownloadDelegate, WKFrameInfo, WKMediaCaptureType, WKNavigation,
    WKNavigationAction, WKNavigationActionPolicy, WKNavigationDelegate, WKOpenPanelParameters,
    WKPermissionDecision, WKScriptMessage, WKScriptMessageHandler, WKSecurityOrigin, WKUIDelegate,
    WKUserContentController, WKUserScript, WKUserScriptInjectionTime, WKWebView,
    WKWebViewConfiguration, WKWindowFeatures,
};
use tokio::sync::oneshot;
use tracing::{info, warn};

use crate::Fensterende;
use crate::einstellungen;
use crate::fenster_seite::{
    KOPIE_IST_ORIGINAL, Neuladungen, Rahmen, antwort, eigene_seite, grund, hell_aus, kopie_meldung,
    nummer_aus, orte_zu, quellpfad, schirm_fuer, zoomstufe,
};
use crate::sprache::schirm;

/// Startmaß des Hauptfensters samt Titelzeile und die Innenfläche eines weiteren Fensters, wenn die Seite keine nennt. Beides wie unter
/// Windows, hier in Punkten.
const STARTMASS: Rahmen = Rahmen {
    x: 0.0,
    y: 0.0,
    breite: 1440.0,
    hoehe: 960.0,
};
const ZUSATZ: NSSize = NSSize::new(1200.0, 760.0);
/// Kleiner lässt sich keins ziehen (`Fensterplatz::KLEINSTES`).
const KLEINSTES: NSSize = NSSize::new(400.0, 300.0);
/// Weitere Fenster liegen versetzt, sonst verdeckte das zweite das erste genau.
const VERSATZ: f64 = 24.0;

/// So viel Stapel hat der Hauptfaden eines Mac-Programms.
const STAPEL: usize = 8 << 20;

/// `chrome.webview` für die Seite, eine Funktion, die ihre Zoomstufe nimmt, und der Name, unter dem sie das Fenster darin anspricht.
const BRUECKE: &str = include_str!("fenster_mac.js");
const DRAHT: &str = "hades";
/// Die Eigenschaft einer Ansicht, der die Titelzeile folgt.
const TITEL: &str = "title";

/// Aus dem Archiv gestartet, also ohne App-Bündel, hat ein Programm kein `Info.plist`; dann liest macOS es aus diesem Abschnitt. Ohne
/// die Angaben sperrte die App-Transportsicherheit `http://127.0.0.1`, und das Fenster bliebe leer.
#[used]
#[unsafe(link_section = "__TEXT,__info_plist")]
static ANGABEN: [u8; include_bytes!("../../verteilung/mac/Info.plist").len()] =
    *include_bytes!("../../verteilung/mac/Info.plist");

#[link(name = "CoreGraphics", kind = "framework")]
unsafe extern "C" {
    /// Die Sitzung am Bildschirm; leer, wenn dieser Lauf keine hat, etwa über `ssh`.
    fn CGSessionCopyCurrentDictionary() -> *mut c_void;
}

// ── Hauptfaden und Engine ───────────────────────────────────────────────────────────────────────────────────────────

struct Auftrag {
    adresse: String,
    melder: oneshot::Sender<Fensterende>,
}

/// Der Weg vom Nebenfaden zum wartenden Hauptfaden: ein Fenster, oder `None`, wenn der Lauf vorbei ist.
static POST: Mutex<Option<mpsc::Sender<Option<Auftrag>>>> = Mutex::new(None);
/// Ob AppKit gerade läuft. Sonst wartete ein Dateifenster auf jemanden, der nie kommt.
static LAEUFT: AtomicBool = AtomicBool::new(false);

thread_local! {
    /// Nur auf dem Hauptfaden gefüllt. AppKit hält seinen Beauftragten nicht fest, das tut diese Stelle.
    static DIENST: OnceCell<Retained<Dienst>> = const { OnceCell::new() };
}

fn sage_dem_hauptfaden(nachricht: Option<Auftrag>) {
    if let Some(post) = &*POST.lock().unwrap_or_else(PoisonError::into_inner) {
        let _ = post.send(nachricht);
    }
}

/// Meldet das Ende des Laufs, auch wenn er in Panik endet: Sonst wartete der Hauptfaden für immer.
struct Laufende;

impl Drop for Laufende {
    fn drop(&mut self) {
        sage_dem_hauptfaden(None);
        DispatchQueue::main().exec_async(|| mit_dienst(Dienst::lauf_ist_zu_ende));
    }
}

/// Lässt `lauf` auf einem Nebenfaden arbeiten und behält den Hauptfaden für das Fenster. Kehrt zurück, wenn `lauf` fertig ist.
pub fn fuehre<T: Send + 'static>(lauf: impl FnOnce() -> T + Send + 'static) -> std::io::Result<T> {
    let (post, eingang) = mpsc::channel();
    *POST.lock().unwrap_or_else(PoisonError::into_inner) = Some(post);
    let faden = std::thread::Builder::new()
        .name("hades-lauf".into())
        .stack_size(STAPEL)
        .spawn(move || {
            let _ende = Laufende;
            lauf()
        })?;
    if let Ok(Some(auftrag)) = eingang.recv() {
        zeige(auftrag);
    }
    Ok(faden
        .join()
        .unwrap_or_else(|panik| std::panic::resume_unwind(panik)))
}

/// Bestellt das Fenster beim Hauptfaden.
pub fn bestelle(adresse: &str, melder: oneshot::Sender<Fensterende>) {
    sage_dem_hauptfaden(Some(Auftrag {
        adresse: adresse.to_string(),
        melder,
    }));
}

/// Zeigt das Fenster und bleibt in AppKits Schleife, bis die Engine zu Ende ist.
fn zeige(auftrag: Auftrag) {
    let Some(mtm) = MainThreadMarker::new().filter(|_| schirm_da()) else {
        warn!("Kein Bildschirm in dieser Sitzung; das Fenster geht nicht auf");
        crate::browser::zeige(&auftrag.adresse);
        let _ = auftrag.melder.send(Fensterende::Gescheitert);
        return;
    };
    autoreleasepool(|_| {
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
        app.setMainMenu(Some(&menueleiste(&app, mtm)));
        // Eigene Fenster für Bühne und Karten.
        NSWindow::setAllowsAutomaticWindowTabbing(false, mtm);
        let dienst = DIENST.with(|d| d.get_or_init(|| Dienst::neu(auftrag, mtm)).clone());
        app.setDelegate(Some(ProtocolObject::from_ref(&*dienst)));
        LAEUFT.store(true, Ordering::Release);
        app.run();
        LAEUFT.store(false, Ordering::Release);
    });
}

/// AppKit bricht den Prozess ab, wenn es keinen Bildschirm findet.
fn schirm_da() -> bool {
    // SICHERHEIT: Ein Ruf ohne Argumente. Die Antwort ist leer oder ein Wörterbuch, das uns gehört; `Retained` gibt es wieder her.
    unsafe { Retained::from_raw(CGSessionCopyCurrentDictionary().cast::<NSDictionary>()) }.is_some()
}

/// Ruft den Dienst, wenn es ihn auf diesem Faden gibt.
fn mit_dienst(tue: impl FnOnce(&Dienst)) {
    if let Some(dienst) = DIENST.with(|d| d.get().cloned()) {
        tue(&dienst);
    }
}

/// Holt die laufende App nach vorn, oder zeigt ihre Oberfläche im Browser, wenn sie keine App ist. Der zweite Doppelklick auf dieselbe App
/// kommt hier nicht an: Den gibt macOS selbst an die laufende weiter.
pub fn zeige_laufendes(adresse: &str) {
    let wir = NSRunningApplication::currentApplication();
    let app = NSBundle::mainBundle()
        .bundleIdentifier()
        .and_then(|kennung| {
            NSRunningApplication::runningApplicationsWithBundleIdentifier(&kennung)
                .iter()
                .filter(|a| *a != wir)
                .filter_map(|a| a.bundleURL()?.to_file_path())
                .find(|ort| ort.extension().is_some_and(|endung| endung == "app"))
        });
    // `open` darf sie nach vorn holen. Gewartet wird hier, weil dieser Prozess gleich danach endet.
    let ziel = app.unwrap_or_else(|| PathBuf::from(adresse));
    if let Err(e) = std::process::Command::new("open").arg(ziel).status() {
        warn!(fehler = %e, "Die laufende Fassung liess sich nicht zeigen");
    }
}

/// Zeigt, warum DJ HADES nicht startet, und kehrt zurück, wenn die Meldung weggeklickt ist. Nur auf dem Hauptfaden zu rufen; anderswo
/// und ohne Bildschirm steht der Satz im Protokoll.
pub fn melde_startfehler(grund: &str) {
    let Some(mtm) = MainThreadMarker::new().filter(|_| schirm_da()) else {
        return;
    };
    let ordner = crate::logdatei::log_ordner();
    let ordner = std::path::absolute(&ordner).unwrap_or(ordner);
    autoreleasepool(|_| {
        let app = NSApplication::sharedApplication(mtm);
        app.setActivationPolicy(NSApplicationActivationPolicy::Regular);
        app.activate();
        melde(
            "DJ HADES ist nicht gestartet.",
            &format!(
                "{}\n\n{}\n{}",
                schirm(grund),
                schirm("Der Satz steht auch im Protokoll von heute, im Ordner"),
                ordner.display()
            ),
            mtm,
        );
    });
}

/// Das Dateifenster zu „Datei öffnen …“ (`server/dateidialog.rs`). Wartet auf dem Faden des Rufers, bis gewählt ist; `None` heißt
/// abgebrochen.
pub fn waehle_datei(
    ordner: bool,
    endungen: &'static [&'static str],
) -> Result<Option<String>, String> {
    let ohne = || "Das Dateifenster gibt es nur im eigenen Fenster von DJ HADES".to_string();
    if !LAEUFT.load(Ordering::Acquire) {
        return Err(ohne());
    }
    let (melder, wahl) = mpsc::channel();
    DispatchQueue::main().exec_async(move || {
        mit_dienst(|d| d.oeffne_dateifenster(ordner, endungen, melder));
    });
    wahl.recv().map_err(|_| ohne())
}

// ── Kleine Helfer ───────────────────────────────────────────────────────────────────────────────────────────────────

fn ns(text: &str) -> Retained<NSString> {
    NSString::from_str(text)
}

fn text_von(url: Option<Retained<NSURL>>) -> String {
    url.and_then(|u| u.absoluteString())
        .map(|s| s.to_string())
        .unwrap_or_default()
}

fn rahmen_aus(r: NSRect) -> Rahmen {
    Rahmen {
        x: r.origin.x,
        y: r.origin.y,
        breite: r.size.width,
        hoehe: r.size.height,
    }
}

fn rechteck(r: Rahmen) -> NSRect {
    NSRect::new(NSPoint::new(r.x, r.y), NSSize::new(r.breite, r.hoehe))
}

/// Wohin ein Fenster darf: die Schirme ohne Menüleiste und Dock, der Hauptschirm zuerst.
fn bereiche(mtm: MainThreadMarker) -> Vec<Rahmen> {
    NSScreen::screens(mtm)
        .iter()
        .map(|s| rahmen_aus(s.visibleFrame()))
        .collect()
}

/// Die Höhe des Hauptschirms: Von dort zählt AppKit nach oben, alles andere nach unten.
fn schirmhoehe(mtm: MainThreadMarker) -> f64 {
    NSScreen::screens(mtm)
        .firstObject()
        .map_or(0.0, |s| s.frame().size.height)
}

/// Rückt ein Fenster ganz auf den Schirm, auf dem das meiste von ihm liegt.
fn auf_den_schirm(wunsch: Rahmen, mtm: MainThreadMarker) -> Rahmen {
    schirm_fuer(wunsch, &bereiche(mtm)).map_or(wunsch, |bereich| wunsch.hinein(bereich))
}

/// Die Grundfarbe des Themas, wo die Seite nichts malt: vor ihrem ersten Bild, in der Titelzeile und am Rand beim Größerziehen.
fn male(rahmen: &NSWindow, ansicht: &WKWebView, hell: bool) {
    let [_, r, g, b] = grund(hell).to_be_bytes().map(|w| f64::from(w) / 255.0);
    let farbe = NSColor::colorWithSRGBRed_green_blue_alpha(r, g, b, 1.0);
    rahmen.setBackgroundColor(Some(&farbe));
    // SICHERHEIT: eigene Ansicht auf dem Hauptfaden.
    unsafe { ansicht.setUnderPageBackgroundColor(Some(&farbe)) };
}

/// Ob beide Pfade dieselbe Datei meinen, auch über einen Verweis.
fn dieselbe_datei(a: &Path, b: &Path) -> bool {
    use std::os::unix::fs::MetadataExt as _;
    let art = |p: &Path| std::fs::metadata(p).ok().map(|m| (m.dev(), m.ino()));
    art(a).is_some_and(|x| art(b) == Some(x))
}

/// Eine Meldung ohne Fenster dazu. Kehrt zurück, wenn sie weggeklickt ist.
fn melde(titel: &str, text: &str, mtm: MainThreadMarker) {
    let alarm = NSAlert::new(mtm);
    alarm.setMessageText(&ns(&schirm(titel)));
    alarm.setInformativeText(&ns(text));
    alarm.runModal();
}

/// Sagt der Seite etwas, so wie WebView2 es täte. JSON ist auch ein gültiger Ausdruck, darum steht es unverändert im Skript.
fn sage_der_seite(ansicht: &WKWebView, json: &str) {
    let ruf =
        format!("chrome.webview.dispatchEvent(new MessageEvent('message', {{ data: {json} }}))");
    // SICHERHEIT: eigene Ansicht auf dem Hauptfaden; das Ergebnis will niemand wissen.
    unsafe { ansicht.evaluateJavaScript_completionHandler(&ns(&ruf), None) };
}

/// Öffnet einen fremden Verweis dort, wo er hingehört: im Browser oder im Mailprogramm.
fn oeffne_draussen(url: &NSURL) {
    let art = url.scheme().map(|s| s.to_string().to_lowercase());
    if matches!(art.as_deref(), Some("http" | "https" | "mailto")) {
        NSWorkspace::sharedWorkspace().openURL(url);
    }
}

/// WebKit liest dieselbe Zwischenablage auf dieselbe Weise nach dem Loslassen.
fn gezogene_dateien() -> Vec<(String, String)> {
    // SICHERHEIT: zwei Konstanten von AppKit.
    let (zug, nur_dateien) =
        unsafe { (NSPasteboardNameDrag, NSPasteboardURLReadingFileURLsOnlyKey) };
    let ablage = NSPasteboard::pasteboardWithName(zug);
    let ja = NSNumber::new_bool(true);
    let ja: &AnyObject = &ja;
    let wie = NSDictionary::from_slices(&[nur_dateien], &[ja]);
    // SICHERHEIT: `NSURL` kann aus einer Zwischenablage gelesen werden, und der Schalter erwartet genau eine Zahl.
    let dinge = unsafe {
        ablage.readObjectsForClasses_options(&NSArray::from_slice(&[NSURL::class()]), Some(&wie))
    };
    dinge
        .iter()
        .flat_map(|d| d.iter())
        .filter_map(|d| ort_von(&*d.downcast::<NSURL>().ok()?))
        .filter_map(|ort| {
            let name = zusammengesetzt(ort.file_name()?.to_str()?);
            Some((name, ort.to_str()?.to_string()))
        })
        .collect()
}

/// Der Pfad einer Datei, geschrieben wie auf der Platte. AppKit zerlegt darin jedes „ü“ in zwei Zeichen, der Ordner nicht immer; die
/// Bibliothek führte dieselbe Datei sonst zweimal.
fn ort_von(url: &NSURL) -> Option<PathBuf> {
    let ort = url.to_file_path()?;
    Some(ort.canonicalize().unwrap_or(ort))
}

/// Ein Name in einer Schreibweise, zum Vergleichen: Ein „ü“ kann ein Zeichen sein oder zwei.
fn zusammengesetzt(name: &str) -> String {
    ns(name).precomposedStringWithCanonicalMapping().to_string()
}

// ── Menü ────────────────────────────────────────────────────────────────────────────────────────────────────────────

/// Titel, Tat, Taste und ihre Zusatztasten. Die Tat geht an den Ersten, der sie kennt: Seite, Fenster, Programm oder [`Dienst`].
type Punkt = (&'static str, Sel, &'static str, NSEventModifierFlags);

/// Die Menüleiste. Die Seite bekommt jede Taste zuerst; hier kommt nur an, was sie nicht selbst nimmt. Ohne „Bearbeiten“ wirkten Cmd+C
/// und Cmd+V in keinem Textfeld.
fn menueleiste(app: &NSApplication, mtm: MainThreadMarker) -> Retained<NSMenu> {
    const CMD: NSEventModifierFlags = NSEventModifierFlags::Command;
    const OPT_CMD: NSEventModifierFlags = CMD.union(NSEventModifierFlags::Option);
    const UMSCHALT_CMD: NSEventModifierFlags = CMD.union(NSEventModifierFlags::Shift);
    const CTRL_CMD: NSEventModifierFlags = CMD.union(NSEventModifierFlags::Control);
    /// Ein Strich zwischen zwei Gruppen.
    const STRICH: Option<Punkt> = None;

    let leiste = NSMenu::new(mtm);
    let haenge_an = |titel: &str, punkte: &[Option<Punkt>]| {
        let menue = NSMenu::initWithTitle(NSMenu::alloc(mtm), &ns(&schirm(titel)));
        for punkt in punkte {
            let Some((titel, tat, taste, dazu)) = *punkt else {
                menue.addItem(&NSMenuItem::separatorItem(mtm));
                continue;
            };
            // SICHERHEIT: Jede Tat hier nimmt genau einen Absender und gibt nichts zurück; so verlangt es ein Menüpunkt.
            let eintrag = unsafe {
                menue.addItemWithTitle_action_keyEquivalent(
                    &ns(&schirm(titel)),
                    Some(tat),
                    &ns(taste),
                )
            };
            eintrag.setKeyEquivalentModifierMask(dazu);
        }
        let kopf = NSMenuItem::new(mtm);
        kopf.setSubmenu(Some(&menue));
        leiste.addItem(&kopf);
        menue
    };
    haenge_an(
        "DJ HADES",
        &[
            Some((
                "Über DJ HADES",
                sel!(orderFrontStandardAboutPanel:),
                "",
                CMD,
            )),
            STRICH,
            Some(("DJ HADES ausblenden", sel!(hide:), "h", CMD)),
            Some((
                "Andere ausblenden",
                sel!(hideOtherApplications:),
                "h",
                OPT_CMD,
            )),
            Some(("Alle einblenden", sel!(unhideAllApplications:), "", CMD)),
            STRICH,
            Some(("DJ HADES beenden", sel!(terminate:), "q", CMD)),
        ],
    );
    haenge_an(
        "Bearbeiten",
        &[
            Some(("Widerrufen", sel!(undo:), "z", CMD)),
            Some(("Wiederholen", sel!(redo:), "z", UMSCHALT_CMD)),
            STRICH,
            Some(("Ausschneiden", sel!(cut:), "x", CMD)),
            Some(("Kopieren", sel!(copy:), "c", CMD)),
            Some(("Einsetzen", sel!(paste:), "v", CMD)),
            Some(("Alles auswählen", sel!(selectAll:), "a", CMD)),
        ],
    );
    haenge_an(
        "Darstellung",
        &[
            Some(("Vergrößern", sel!(vergroessere:), "+", CMD)),
            Some(("Verkleinern\u{2060}", sel!(verkleinere:), "-", CMD)),
            Some(("Originalgröße", sel!(zeigeOriginalgroesse:), "0", CMD)),
        ],
    );
    let fenster = haenge_an(
        "Fenster",
        &[
            Some(("Im Dock ablegen", sel!(performMiniaturize:), "m", CMD)),
            Some(("Zoomen", sel!(performZoom:), "", CMD)),
            Some(("Vollbildmodus", sel!(toggleFullScreen:), "f", CTRL_CMD)),
            Some(("Fenster schließen", sel!(schliesseFenster:), "w", CMD)),
            STRICH,
            Some(("Alle nach vorne bringen", sel!(arrangeInFront:), "", CMD)),
        ],
    );
    // Darunter führt AppKit die offenen Fenster selbst auf.
    app.setWindowsMenu(Some(&fenster));
    leiste
}

// ── Fläche und Seite ────────────────────────────────────────────────────────────────────────────────────────────────

define_class!(
    // SICHERHEIT: `NSView` stellt an eine Unterklasse keine Bedingung, die wir verletzen: Überschrieben ist nur `keyDown:`, und
    // `Drop` gibt es nicht.
    #[unsafe(super(NSView))]
    #[thread_kind = MainThreadOnly]
    #[name = "HadesFlaeche"]
    /// Liegt unter der Seite. Eine Taste, die weder sie noch das Menü nimmt, endet hier; sonst piepte der Mac bei jeder.
    struct Flaeche;

    impl Flaeche {
        // SICHERHEIT: dieselbe Signatur wie `-[NSResponder keyDown:]`.
        #[unsafe(method(keyDown:))]
        fn taste(&self, _ereignis: &NSEvent) {}
    }
);

/// Das Skript für jede eigene Seite eines Fensters, mit der Zoomstufe, in der sie beginnt.
fn skript(zoom: f64, mtm: MainThreadMarker) -> Retained<WKUserScript> {
    // SICHERHEIT: ein neues Objekt auf dem Hauptfaden.
    unsafe {
        WKUserScript::initWithSource_injectionTime_forMainFrameOnly(
            WKUserScript::alloc(mtm),
            &ns(&format!("({BRUECKE})({zoom});")),
            WKUserScriptInjectionTime::AtDocumentStart,
            // Auch in Rahmen: Der Schnitt liegt in einem.
            false,
        )
    }
}

/// Zoomt die Seite einer Ansicht, `schritt` wie bei [`zoomstufe`]. Die Stufe gehört dem Fenster und gilt auch für die nächste Seite darin.
fn zoome(ansicht: &WKWebView, schritt: i32) {
    // SICHERHEIT: eigene Ansicht auf dem Hauptfaden. Die Konfiguration kommt als Kopie, der Regler darin ist der dieses Fensters.
    unsafe {
        let stufe = zoomstufe(ansicht.pageZoom(), schritt);
        let regler = ansicht.configuration().userContentController();
        regler.removeAllUserScripts();
        regler.addUserScript(&skript(stufe, ansicht.mtm()));
        // Erst die Zahl, dann das Maß: Was sich beim Zoomen neu misst, kennt die Stufe schon.
        let ruf = format!("chrome.webview.zoom = {stufe}");
        ansicht.evaluateJavaScript_completionHandler(&ns(&ruf), None);
        ansicht.setPageZoom(stufe);
    }
}

define_class!(
    // SICHERHEIT: `WKWebView` darf man ableiten. Überschrieben ist nur eine Auskunft an AppKit, und `Drop` gibt es nicht.
    #[unsafe(super(WKWebView))]
    #[thread_kind = MainThreadOnly]
    #[name = "HadesSeite"]
    /// Die Ansicht der Seite. Von Haus aus holt der erste Klick ein Fenster nur nach vorn, und wer zwischen Pult und Karten wechselt,
    /// drückte jedes Mal einmal ins Leere. Kommt der Klick aus einem anderen Programm herüber, bleibt es dabei.
    struct Seite;

    impl Seite {
        // SICHERHEIT: dieselbe Signatur wie `-[NSView acceptsFirstMouse:]`.
        #[unsafe(method(acceptsFirstMouse:))]
        fn nimmt_den_ersten_klick(&self, _ereignis: Option<&NSEvent>) -> bool {
            NSApplication::sharedApplication(self.mtm()).isActive()
        }

        // Das Menü „Darstellung“. Eine Menütat geht zuerst an die Seite, die vorn ist, also zoomt immer nur ihr Fenster.
        #[unsafe(method(vergroessere:))]
        fn vergroessere(&self, _von: Option<&AnyObject>) {
            zoome(self, 1);
        }

        #[unsafe(method(verkleinere:))]
        fn verkleinere(&self, _von: Option<&AnyObject>) {
            zoome(self, -1);
        }

        #[unsafe(method(zeigeOriginalgroesse:))]
        fn zeige_originalgroesse(&self, _von: Option<&AnyObject>) {
            zoome(self, 0);
        }
    }
);

// ── Dienst ──────────────────────────────────────────────────────────────────────────────────────────────────────────

struct Fenster {
    haupt: bool,
    rahmen: Retained<NSWindow>,
    ansicht: Retained<WKWebView>,
    neuladungen: Neuladungen,
}

/// Ein Download, von seinem Beginn bis zur Quittung, und wohin er schreibt.
struct Kopie {
    auftrag: Retained<WKDownload>,
    adresse: String,
    ziel: PathBuf,
    ansicht: Option<Retained<WKWebView>>,
}

struct Stand {
    /// Endet auf `/`.
    adresse: String,
    /// Leer, sobald die Engine weiß, wie es mit dem Fenster ausging.
    melder: Cell<Option<oneshot::Sender<Fensterende>>>,
    fenster: RefCell<Vec<Fenster>>,
    kopien: RefCell<Vec<Kopie>>,
    hell: Cell<bool>,
    stand: Cell<bool>,
    /// AppKit will enden und wartet auf die Engine.
    endet: Cell<bool>,
    vor_vollbild: Cell<Option<Rahmen>>,
    /// Solange es ihn gibt, legt macOS den Prozess nicht schlafen, auch wenn kein Fenster zu sehen ist: Die Musik läuft weiter.
    _wach: Retained<ProtocolObject<dyn NSObjectProtocol>>,
}

define_class!(
    // SICHERHEIT: `NSObject` stellt an eine Unterklasse keine Bedingungen, und `Drop` gibt es nicht.
    #[unsafe(super(NSObject))]
    #[thread_kind = MainThreadOnly]
    #[name = "HadesFensterdienst"]
    #[ivars = Stand]
    struct Dienst;

    // SICHERHEIT: ohne eigene Bedingungen.
    unsafe impl NSObjectProtocol for Dienst {}

    // SICHERHEIT: Alle Signaturen in diesem und den folgenden Blöcken stehen so in den Protokollen der Kisten.
    unsafe impl NSApplicationDelegate for Dienst {
        #[unsafe(method(applicationDidFinishLaunching:))]
        fn gestartet(&self, _n: &NSNotification) {
            self.oeffne_hauptfenster();
        }

        /// Cmd+Q, das Dock, das Abmelden und das Schließen des Hauptfensters kommen alle hier an.
        #[unsafe(method(applicationShouldTerminate:))]
        fn soll_enden(&self, _app: &NSApplication) -> NSApplicationTerminateReply {
            self.beende();
            NSApplicationTerminateReply::TerminateLater
        }

        /// Ein Klick ins Dock oder ein zweiter Doppelklick auf die App.
        #[unsafe(method(applicationShouldHandleReopen:hasVisibleWindows:))]
        fn wieder_gerufen(&self, _app: &NSApplication, _sichtbar: bool) -> bool {
            if self.ivars().fenster.borrow().is_empty() && !self.ivars().endet.get() {
                crate::browser::zeige(&self.ivars().adresse);
            }
            true
        }

        #[unsafe(method(applicationSupportsSecureRestorableState:))]
        fn sichert_seinen_stand(&self, _app: &NSApplication) -> bool {
            true
        }
    }

    // SICHERHEIT: wie oben.
    unsafe impl NSWindowDelegate for Dienst {
        /// Das Hauptfenster ist das Programm. Es geht erst zu, wenn die Engine fertig ist.
        #[unsafe(method(windowShouldClose:))]
        fn soll_schliessen(&self, rahmen: &NSWindow) -> bool {
            let haupt = self.mit_fenster(|f| f.haupt && ptr::eq(&*f.rahmen, rahmen), |_| ());
            if haupt.is_some() {
                NSApplication::sharedApplication(self.mtm()).terminate(None);
            }
            haupt.is_none()
        }

        #[unsafe(method(windowWillClose:))]
        fn schliesst(&self, n: &NSNotification) {
            let Some(rahmen) = n.object() else { return };
            let mut fenster = self.ivars().fenster.borrow_mut();
            let stelle = fenster
                .iter()
                .position(|f| ptr::addr_eq(&*f.rahmen, &*rahmen));
            if let Some(i) = stelle {
                let weg = fenster.remove(i);
                drop(fenster);
                self.gib_her(weg);
            }
        }

        #[unsafe(method(windowWillEnterFullScreen:))]
        fn fuellt_den_schirm(&self, n: &NSNotification) {
            let da = self.mit_fenster(
                |f| f.haupt && n.object().is_some_and(|o| ptr::addr_eq(&*f.rahmen, &*o)),
                |f| rahmen_aus(f.rahmen.frame()),
            );
            if da.is_some() {
                self.ivars().vor_vollbild.set(da);
            }
        }
    }

    // SICHERHEIT: wie oben.
    unsafe impl WKUIDelegate for Dienst {
        #[unsafe(method_id(webView:createWebViewWithConfiguration:forNavigationAction:windowFeatures:))]
        fn neues_fenster(
            &self,
            von: &WKWebView,
            konfiguration: &WKWebViewConfiguration,
            tat: &WKNavigationAction,
            wuensche: &WKWindowFeatures,
        ) -> Option<Retained<WKWebView>> {
            // SICHERHEIT: gelesen wird eine Eigenschaft, die WebKit für die Dauer dieses Rufs bereithält.
            let url = unsafe { tat.request() }.URL();
            let eigen = self.ist_eigen(&text_von(url.clone()));
            if let (false, Some(url)) = (eigen, url) {
                oeffne_draussen(&url);
            }
            eigen.then(|| self.oeffne_zusatzfenster(von, konfiguration, wuensche))
        }

        #[unsafe(method(webViewDidClose:))]
        fn seite_schliesst_sich(&self, ansicht: &WKWebView) {
            let rahmen = self.mit_fenster(
                |f| !f.haupt && ptr::eq(&*f.ansicht, ansicht),
                |f| f.rahmen.clone(),
            );
            if let Some(rahmen) = rahmen {
                schliesse(&rahmen);
            }
        }

        #[unsafe(method(webView:runJavaScriptAlertPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn hinweis(
            &self,
            ansicht: &WKWebView,
            text: &NSString,
            _von: &WKFrameInfo,
            fertig: &DynBlock<dyn Fn()>,
        ) {
            let fertig = fertig.copy();
            self.frage(ansicht, text, &["OK"], None, move |_| fertig.call(()));
        }

        #[unsafe(method(webView:runJavaScriptConfirmPanelWithMessage:initiatedByFrame:completionHandler:))]
        fn rueckfrage(
            &self,
            ansicht: &WKWebView,
            text: &NSString,
            _von: &WKFrameInfo,
            fertig: &DynBlock<dyn Fn(Bool)>,
        ) {
            let fertig = fertig.copy();
            self.frage(ansicht, text, &["OK", "Abbrechen"], None, move |ja| {
                fertig.call((Bool::new(ja),));
            });
        }

        #[unsafe(method(webView:runJavaScriptTextInputPanelWithPrompt:defaultText:initiatedByFrame:completionHandler:))]
        fn eingabe(
            &self,
            ansicht: &WKWebView,
            text: &NSString,
            vorgabe: Option<&NSString>,
            _von: &WKFrameInfo,
            fertig: &DynBlock<dyn Fn(*mut NSString)>,
        ) {
            let leer = ns("");
            let feld = NSTextField::textFieldWithString(vorgabe.unwrap_or(&leer), self.mtm());
            feld.setFrame(NSRect::new(NSPoint::ZERO, NSSize::new(280.0, 24.0)));
            let (fertig, gelesen) = (fertig.copy(), feld.clone());
            self.frage(ansicht, text, &["OK", "Abbrechen"], Some(&feld), move |ja| {
                let text = ja.then(|| gelesen.stringValue());
                fertig.call((zeiger(text.as_deref()),));
            });
        }

        #[unsafe(method(webView:runOpenPanelWithParameters:initiatedByFrame:completionHandler:))]
        fn dateien_waehlen(
            &self,
            ansicht: &WKWebView,
            wunsch: &WKOpenPanelParameters,
            _von: &WKFrameInfo,
            fertig: &DynBlock<dyn Fn(*mut NSArray<NSURL>)>,
        ) {
            let tafel = NSOpenPanel::openPanel(self.mtm());
            // SICHERHEIT: zwei Schalter aus dem Ereignis dieses Rufs.
            let (mehrere, ordner) =
                unsafe { (wunsch.allowsMultipleSelection(), wunsch.allowsDirectories()) };
            tafel.setCanChooseFiles(true);
            tafel.setCanChooseDirectories(ordner);
            tafel.setAllowsMultipleSelection(mehrere);
            let (fertig, gewaehlt) = (fertig.copy(), tafel.clone());
            zeige_tafel(&tafel, ansicht.window().as_deref(), move |ja| {
                let orte = ja.then(|| gewaehlt.URLs());
                fertig.call((zeiger(orte.as_deref()),));
            });
        }

        /// Die Engine nimmt selbst auf und fragt über das System. Will die Seite ans Mikrofon, darf es nur die eigene; die Kamera keine.
        #[unsafe(method(webView:requestMediaCapturePermissionForOrigin:initiatedByFrame:type:decisionHandler:))]
        fn mikrofon(
            &self,
            _ansicht: &WKWebView,
            _ursprung: &WKSecurityOrigin,
            von: &WKFrameInfo,
            art: WKMediaCaptureType,
            entscheidung: &DynBlock<dyn Fn(WKPermissionDecision)>,
        ) {
            let ja = art == WKMediaCaptureType::Microphone && self.kommt_von_uns(von);
            entscheidung.call((if ja {
                WKPermissionDecision::Grant
            } else {
                WKPermissionDecision::Deny
            },));
        }
    }

    // SICHERHEIT: wie oben.
    unsafe impl WKNavigationDelegate for Dienst {
        /// Im Fenster lädt nur die eigene Adresse. Alles andere öffnet das System.
        #[unsafe(method(webView:decidePolicyForNavigationAction:decisionHandler:))]
        fn darf_laden(
            &self,
            _ansicht: &WKWebView,
            tat: &WKNavigationAction,
            entscheidung: &DynBlock<dyn Fn(WKNavigationActionPolicy)>,
        ) {
            // SICHERHEIT: gelesen werden Eigenschaften, die WebKit für die Dauer dieses Rufs bereithält.
            let (url, sichern, ganze_seite) = unsafe {
                (
                    tat.request().URL(),
                    tat.shouldPerformDownload(),
                    tat.targetFrame().is_none_or(|f| f.isMainFrame()),
                )
            };
            let eigen = self.ist_eigen(&text_von(url.clone()));
            if let (false, false, true, Some(url)) = (eigen, sichern, ganze_seite, url) {
                oeffne_draussen(&url);
            }
            entscheidung.call((match (eigen, sichern) {
                (true, true) => WKNavigationActionPolicy::Download,
                (true, false) => WKNavigationActionPolicy::Allow,
                (false, _) => WKNavigationActionPolicy::Cancel,
            },));
        }

        #[unsafe(method(webView:navigationAction:didBecomeDownload:))]
        fn wird_download(
            &self,
            _ansicht: &WKWebView,
            _tat: &WKNavigationAction,
            auftrag: &WKDownload,
        ) {
            // Gelesen werden zwei Eigenschaften.
            let (ansicht, anfrage) = unsafe {
                auftrag.setDelegate(Some(ProtocolObject::from_ref(self)));
                (auftrag.webView(), auftrag.originalRequest())
            };
            self.ivars().kopien.borrow_mut().push(Kopie {
                auftrag: auftrag.retain(),
                adresse: text_von(anfrage.and_then(|a| a.URL())),
                ziel: PathBuf::new(),
                ansicht,
            });
        }

        #[unsafe(method(webView:didFinishNavigation:))]
        fn seite_steht(&self, ansicht: &WKWebView, _n: Option<&WKNavigation>) {
            // SICHERHEIT: eigene Ansicht auf dem Hauptfaden.
            let adresse = text_von(unsafe { ansicht.URL() });
            let haupt = self.mit_fenster(|f| ptr::eq(&*f.ansicht, ansicht), |f| f.haupt);
            if haupt == Some(true) {
                self.ivars().stand.set(true);
            }
            info!(haupt, %adresse, "Seite steht im Fenster");
        }

        #[unsafe(method(webView:didFailProvisionalNavigation:withError:))]
        fn seite_kam_nicht(
            &self,
            ansicht: &WKWebView,
            _n: Option<&WKNavigation>,
            fehler: &NSError,
        ) {
            if matches!(fehler.code(), -999 | 102) {
                return;
            }
            let satz = fehler.localizedDescription().to_string();
            warn!(code = fehler.code(), %satz, "Die Seite kam nicht ins Fenster");
            let haupt = self.mit_fenster(|f| f.haupt && ptr::eq(&*f.ansicht, ansicht), |_| ());
            if haupt.is_some() && !self.ivars().stand.get() {
                self.weiter_im_browser("Das Fenster von DJ HADES geht nicht auf.", &satz);
            }
        }

        /// Stirbt der Seitenprozess, bliebe das Fenster leer, während die Musik weiterläuft.
        #[unsafe(method(webViewWebContentProcessDidTerminate:))]
        fn seite_tot(&self, ansicht: &WKWebView) {
            warn!("Der Prozess der Oberfläche ist ausgefallen — die Engine läuft weiter");
            let gefunden = self.mit_fenster(
                |f| ptr::eq(&*f.ansicht, ansicht),
                |f| (f.neuladungen.erlaubt(Instant::now()), f.haupt),
            );
            match gefunden {
                Some((true, _)) => {
                    // SICHERHEIT: eigene Ansicht auf dem Hauptfaden.
                    unsafe { ansicht.reload() };
                    info!("Oberfläche nach Prozessende neu geladen");
                }
                Some((false, true)) => self.weiter_im_browser(
                    "Die Oberfläche stürzt in diesem Fenster immer wieder ab.",
                    "Musik und Aufnahme laufen weiter.",
                ),
                _ => warn!("Zusatzfenster bleibt leer — bitte schließen und neu öffnen"),
            }
        }
    }

    // SICHERHEIT: wie oben.
    unsafe impl WKScriptMessageHandler for Dienst {
        #[unsafe(method(userContentController:didReceiveScriptMessage:))]
        fn seite_sagt(&self, _c: &WKUserContentController, n: &WKScriptMessage) {
            // SICHERHEIT: gelesen werden Eigenschaften, die WebKit für die Dauer dieses Rufs bereithält.
            let (von, ansicht, inhalt) = unsafe { (n.frameInfo(), n.webView(), n.body()) };
            let (true, Some(ansicht), Ok(text)) = (
                self.kommt_von_uns(&von),
                ansicht,
                inhalt.downcast::<NSString>(),
            ) else {
                return;
            };
            let gesagt: serde_json::Value =
                serde_json::from_str(&text.to_string()).unwrap_or_default();
            let nachricht = gesagt["nachricht"].to_string();
            if let Some(hell) = hell_aus(&nachricht) {
                self.uebernimm_thema(hell);
            } else if let Some(nr) = nummer_aus(&nachricht) {
                let namen: Vec<String> = gesagt["namen"]
                    .as_array()
                    .into_iter()
                    .flatten()
                    .map(|name| zusammengesetzt(name.as_str().unwrap_or_default()))
                    .collect();
                // Auch ohne Pfade kommt eine Antwort: Dann fragt die Seite über das Dateifenster.
                sage_der_seite(&ansicht, &antwort(nr, &orte_zu(&namen, gezogene_dateien())));
            }
        }
    }

    // SICHERHEIT: wie oben.
    unsafe impl WKDownloadDelegate for Dienst {
        #[unsafe(method(download:decideDestinationUsingResponse:suggestedFilename:completionHandler:))]
        fn wohin(
            &self,
            auftrag: &WKDownload,
            kopf: &NSURLResponse,
            vorschlag: &NSString,
            fertig: &DynBlock<dyn Fn(*mut NSURL)>,
        ) {
            self.frage_ziel(auftrag, kopf, vorschlag, fertig);
        }

        #[unsafe(method(downloadDidFinish:))]
        fn gesichert(&self, auftrag: &WKDownload) {
            self.quittiere(auftrag, "gespeichert", "");
        }

        #[unsafe(method(download:didFailWithError:resumeData:))]
        fn nicht_gesichert(
            &self,
            auftrag: &WKDownload,
            fehler: &NSError,
            _rest: Option<&objc2_foundation::NSData>,
        ) {
            self.quittiere(auftrag, "fehler", &fehler.localizedDescription().to_string());
        }
    }

    impl Dienst {
        /// Cmd+W. Das Hauptfenster bleibt offen: Es zu schließen beendet DJ HADES, und das soll kein Fehlgriff tun, solange Musik läuft.
        // SICHERHEIT: die Form einer Menütat, ein Absender und kein Ergebnis.
        #[unsafe(method(schliesseFenster:))]
        fn schliesse_fenster(&self, _von: Option<&AnyObject>) {
            if let Some(rahmen) = self.nebenfenster_vorn() {
                rahmen.performClose(None);
            }
        }

        // SICHERHEIT: die Signatur von `NSMenuItemValidation`.
        #[unsafe(method(validateMenuItem:))]
        fn gilt_der_punkt(&self, punkt: &NSMenuItem) -> bool {
            punkt.action() != Some(sel!(schliesseFenster:)) || self.nebenfenster_vorn().is_some()
        }

        /// Eine Seite hat ihren Titel geändert. Er steht in der Titelzeile und im Menü „Fenster“.
        // SICHERHEIT: dieselbe Signatur wie `-[NSObject observeValueForKeyPath:ofObject:change:context:]`. Angemeldet ist der Dienst nur
        // für [`TITEL`] seiner Ansichten.
        #[unsafe(method(observeValueForKeyPath:ofObject:change:context:))]
        fn titel_neu(
            &self,
            _was: Option<&NSString>,
            ansicht: Option<&AnyObject>,
            _wie: Option<&NSDictionary>,
            _dazu: *mut c_void,
        ) {
            let Some(ansicht) = ansicht.and_then(|a| a.downcast_ref::<WKWebView>()) else {
                return;
            };
            // SICHERHEIT: eigene Ansicht auf dem Hauptfaden.
            let titel = unsafe { ansicht.title() }.filter(|t| !t.is_empty());
            let rahmen = self.mit_fenster(
                |f| ptr::eq(&*f.ansicht, ansicht),
                |f| f.rahmen.clone(),
            );
            if let (Some(rahmen), Some(titel)) = (rahmen, titel) {
                rahmen.setTitle(&titel);
            }
        }

        /// Die Seite holt eines ihrer Fenster nach vorn (`window.focus()`). WebKit ruft das nur, wenn es die Methode gibt.
        // SICHERHEIT: die Signatur aus WebKits `WKUIDelegatePrivate.h`.
        #[unsafe(method(_focusWebView:))]
        fn nach_vorn(&self, ansicht: &WKWebView) {
            if let Some(rahmen) = ansicht.window() {
                if rahmen.isMiniaturized() {
                    rahmen.deminiaturize(None);
                }
                rahmen.makeKeyAndOrderFront(None);
            }
        }
    }
);

/// Ein Objekt als Zeiger für einen Rückruf; `nil` heißt abgebrochen. Der Zeiger gilt, solange der Rufer das Objekt hält.
fn zeiger<T>(ding: Option<&T>) -> *mut T {
    ding.map_or(ptr::null_mut(), |d| ptr::from_ref(d).cast_mut())
}

/// Schließt ein weiteres Fenster. Steht darauf noch eine Frage, gilt sie als abgebrochen: WebKit verlangt auf jede eine Antwort.
fn schliesse(rahmen: &NSWindow) {
    if let Some(blatt) = rahmen.attachedSheet() {
        rahmen.endSheet(&blatt);
    }
    rahmen.close();
}

/// Welche Endungen ein Öffnen- oder Sichern-Fenster nimmt. Der neuere Weg über Dateiarten verlangte dafür eine weitere Kiste.
#[allow(deprecated)]
fn nur_endungen(tafel: &NSSavePanel, endungen: &[&str]) {
    let arten: Vec<_> = endungen.iter().map(|e| ns(e)).collect();
    tafel.setAllowedFileTypes(Some(&NSArray::from_retained_slice(&arten)));
}

/// Zeigt ein Öffnen- oder Sichern-Fenster als Blatt auf `ueber` oder für sich, und kehrt gleich zurück. `dann` erfährt, ob gewählt ist.
fn zeige_tafel(tafel: &NSSavePanel, ueber: Option<&NSWindow>, dann: impl Fn(bool) + 'static) {
    let fertig = RcBlock::new(move |wahl: NSModalResponse| dann(wahl == NSModalResponseOK));
    match ueber {
        Some(rahmen) => tafel.beginSheetModalForWindow_completionHandler(rahmen, &fertig),
        None => tafel.beginWithCompletionHandler(&fertig),
    }
}

impl Dienst {
    fn neu(auftrag: Auftrag, mtm: MainThreadMarker) -> Retained<Self> {
        let gemerkt = einstellungen::lade();
        let dienst = Self::alloc(mtm).set_ivars(Stand {
            adresse: auftrag.adresse,
            melder: Cell::new(Some(auftrag.melder)),
            fenster: RefCell::default(),
            kopien: RefCell::default(),
            hell: Cell::new(!gemerkt.dunkel && gemerkt.fenster.is_some()),
            stand: Cell::new(false),
            endet: Cell::new(false),
            vor_vollbild: Cell::new(None),
            _wach: NSProcessInfo::processInfo().beginActivityWithOptions_reason(
                NSActivityOptions::UserInitiatedAllowingIdleSystemSleep,
                &ns("Musik in Echtzeit"),
            ),
        });
        // SICHERHEIT: `init` von `NSObject`, ohne Argumente, gibt das Objekt zurück.
        unsafe { msg_send![super(dienst), init] }
    }

    /// Sucht ein Fenster und rechnet damit. Der Rückgabewert ist `None`, wenn keins passt.
    fn mit_fenster<T>(
        &self,
        passt: impl Fn(&Fenster) -> bool,
        tue: impl FnOnce(&mut Fenster) -> T,
    ) -> Option<T> {
        self.ivars()
            .fenster
            .borrow_mut()
            .iter_mut()
            .find(|f| passt(f))
            .map(tue)
    }

    fn alle_fenster(&self) -> Vec<(Retained<NSWindow>, Retained<WKWebView>)> {
        let fenster = self.ivars().fenster.borrow();
        fenster
            .iter()
            .map(|f| (f.rahmen.clone(), f.ansicht.clone()))
            .collect()
    }

    /// Die eigene Oberfläche, eine Datei daraus oder das leere Blatt, mit dem ein Fenster beginnt.
    fn ist_eigen(&self, adresse: &str) -> bool {
        matches!(adresse, "" | "about:blank")
            || eigene_seite(
                adresse.strip_prefix("blob:").unwrap_or(adresse),
                &self.ivars().adresse,
            )
    }

    fn kommt_von_uns(&self, von: &WKFrameInfo) -> bool {
        // SICHERHEIT: gelesen wird die Adresse eines Rahmens, den WebKit für die Dauer des Rufs hält.
        let adresse = text_von(unsafe { von.request() }.URL());
        eigene_seite(&adresse, &self.ivars().adresse)
    }

    /// Das vordere Fenster, außer es ist das Hauptfenster oder eine Frage darauf. Auch „Über DJ HADES“ gehört dazu und die Bühne: Ihr
    /// Fenster ist von WebKit, und das verlässt damit den ganzen Schirm.
    fn nebenfenster_vorn(&self) -> Option<Retained<NSWindow>> {
        let vorn = NSApplication::sharedApplication(self.mtm()).keyWindow()?;
        let haupt = self.mit_fenster(|f| f.haupt && ptr::eq(&*f.rahmen, &*vorn), |_| ());
        (haupt.is_none() && !vorn.isSheet()).then_some(vorn)
    }

    /// Lässt ein Fenster erst am Ende dieses Ereignisses los: AppKit oder WebKit arbeiten gerade noch damit.
    fn gib_her(&self, f: Fenster) {
        // SICHERHEIT: Angemeldet hat ihn `baue`, und jedes Fenster kommt hier genau einmal vorbei.
        unsafe { f.ansicht.removeObserver_forKeyPath(self, &ns(TITEL)) };
        let _ = Retained::autorelease_ptr(f.ansicht);
        let _ = Retained::autorelease_ptr(f.rahmen);
    }

    // ── Fenster öffnen ──

    fn oeffne_hauptfenster(&self) {
        let mtm = self.mtm();
        let gemerkt = einstellungen::lade().fenster;
        self.stelle_erscheinung();
        let ansicht = self.baue(&self.konfiguration(), true);
        let Some(rahmen) = ansicht.window() else {
            return self.weiter_im_browser("Das Fenster von DJ HADES geht nicht auf.", "");
        };
        let stelle = match gemerkt {
            Some(platz) => auf_den_schirm(Rahmen::aus_platz(&platz, schirmhoehe(mtm)), mtm),
            None => bereiche(mtm).first().map_or(STARTMASS, |&bereich| {
                Rahmen::mittig(STARTMASS.breite, STARTMASS.hoehe, bereich)
            }),
        };
        rahmen.setFrame_display(rechteck(stelle), false);
        rahmen.makeKeyAndOrderFront(None);
        if gemerkt.is_some_and(|platz| platz.maximiert) {
            rahmen.toggleFullScreen(None);
        }
        NSApplication::sharedApplication(mtm).activate();
        let adresse = &self.ivars().adresse;
        if let Some(url) = NSURL::URLWithString(&ns(adresse)) {
            // SICHERHEIT: eigene Ansicht auf dem Hauptfaden.
            unsafe { ansicht.loadRequest(&NSURLRequest::requestWithURL(&url)) };
        }
        info!(%adresse, ?stelle, "Anwendungsfenster offen");
    }

    /// Ein Fenster aus `window.open`: Bühne, 3D-Ansicht, Schnitt oder eine Karte des Pults.
    fn oeffne_zusatzfenster(
        &self,
        von: &WKWebView,
        konfiguration: &WKWebViewConfiguration,
        wuensche: &WKWindowFeatures,
    ) -> Retained<WKWebView> {
        let mtm = self.mtm();
        let zahl = |n: Option<Retained<NSNumber>>| n.map(|n| n.doubleValue());
        // SICHERHEIT: gelesen werden vier Zahlen aus dem Ereignis dieses Rufs.
        let (x, y, breite, hoehe) = unsafe {
            (
                zahl(wuensche.x()),
                zahl(wuensche.y()),
                zahl(wuensche.width()),
                zahl(wuensche.height()),
            )
        };
        let innen = NSSize::new(
            breite.unwrap_or(ZUSATZ.width),
            hoehe.unwrap_or(ZUSATZ.height),
        );
        let nummer = self.ivars().fenster.borrow().len();
        self.verdrahte(konfiguration);
        let ansicht = self.baue(konfiguration, false);
        let Some(rahmen) = ansicht.window() else {
            return ansicht;
        };
        // Füllt das Pult den Schirm, steht das neue Fenster davor. Sonst bekäme es einen Schirm für sich, und das Pult wäre dahinter weg.
        if von
            .window()
            .is_some_and(|f| f.styleMask().contains(NSWindowStyleMask::FullScreen))
        {
            rahmen.setCollectionBehavior(NSWindowCollectionBehavior::FullScreenAuxiliary);
        }
        let mass = rahmen
            .frameRectForContentRect(NSRect::new(NSPoint::ZERO, innen))
            .size;
        let mitte = von.window().map_or(
            Rahmen {
                x: 0.0,
                y: 0.0,
                breite: mass.width,
                hoehe: mass.height,
            },
            |f| rahmen_aus(f.frame()),
        );
        let versatz = VERSATZ * nummer as f64;
        // Die Seite zählt von oben links, AppKit von unten links.
        let wunsch = Rahmen {
            x: x.unwrap_or(mitte.x + (mitte.breite - mass.width) / 2.0 + versatz),
            y: y.map_or(mitte.y + (mitte.hoehe - mass.height) / 2.0 - versatz, |y| {
                schirmhoehe(mtm) - y - mass.height
            }),
            breite: mass.width,
            hoehe: mass.height,
        };
        rahmen.setFrame_display(rechteck(auf_den_schirm(wunsch, mtm)), false);
        rahmen.makeKeyAndOrderFront(None);
        ansicht
    }

    /// Gibt einem Fenster, bevor es entsteht, sein Skript und den Draht zum Dienst. Beides hat jedes für sich, denn im Skript steht seine
    /// Zoomstufe; von Haus aus teilte ein weiteres Fenster es mit dem, das es öffnet.
    fn verdrahte(&self, konfiguration: &WKWebViewConfiguration) {
        let mtm = self.mtm();
        // SICHERHEIT: ein neues Objekt auf dem Hauptfaden, bevor es eine Ansicht gibt. WebKit hält den Dienst als Hörer fest.
        unsafe {
            let regler = WKUserContentController::new(mtm);
            regler.addUserScript(&skript(1.0, mtm));
            regler.addScriptMessageHandler_name(ProtocolObject::from_ref(self), &ns(DRAHT));
            konfiguration.setUserContentController(&regler);
        }
    }

    /// Die Konfiguration des Hauptfensters. Ihre Schalter reicht WebKit an jedes weitere selbst durch.
    fn konfiguration(&self) -> Retained<WKWebViewConfiguration> {
        // SICHERHEIT: ein neues Objekt auf dem Hauptfaden, und Schalter daran, bevor es eine Ansicht gibt.
        unsafe {
            let konfiguration = WKWebViewConfiguration::new(self.mtm());
            self.verdrahte(&konfiguration);
            let regeln = konfiguration.preferences();
            // Die Bühne füllt den Schirm; von Haus aus ist das im eigenen Fenster abgeschaltet.
            regeln.setElementFullscreenEnabled(true);
            // Mit Tab kommt man an jeden Knopf, nicht nur in Textfelder.
            regeln.setTabFocusesLinks(true);
            // Es gibt nur die eigene Adresse, zu prüfen ist nichts.
            regeln.setFraudulentWebsiteWarningEnabled(false);
            konfiguration
        }
    }

    /// Baut ein Fenster mit einer leeren Seite in der Grundfarbe, noch unsichtbar.
    fn baue(&self, konfiguration: &WKWebViewConfiguration, haupt: bool) -> Retained<WKWebView> {
        let mtm = self.mtm();
        let mass = NSRect::new(NSPoint::ZERO, ZUSATZ);
        // SICHERHEIT: ein neues Fenster auf dem Hauptfaden. Beim Schließen gibt AppKit es nicht von sich aus frei; sonst zählte
        // `Retained` eins zu viel.
        let rahmen = unsafe {
            let rahmen = NSWindow::initWithContentRect_styleMask_backing_defer(
                NSWindow::alloc(mtm),
                mass,
                NSWindowStyleMask::Titled
                    | NSWindowStyleMask::Closable
                    | NSWindowStyleMask::Miniaturizable
                    | NSWindowStyleMask::Resizable,
                NSBackingStoreType::Buffered,
                false,
            );
            rahmen.setReleasedWhenClosed(false);
            rahmen
        };
        rahmen.setTitle(&ns("DJ HADES"));
        // Die Titelzeile trägt die Farbe des Fensters und wird so ein Stück der Oberfläche.
        rahmen.setTitlebarAppearsTransparent(true);
        rahmen.setCollectionBehavior(NSWindowCollectionBehavior::FullScreenPrimary);
        rahmen.setContentMinSize(KLEINSTES);
        rahmen.setRestorable(false);
        rahmen.setDelegate(Some(ProtocolObject::from_ref(self)));

        // SICHERHEIT: der Bauweg von `NSView` mit einem Rechteck.
        let flaeche: Retained<Flaeche> =
            unsafe { msg_send![Flaeche::alloc(mtm), initWithFrame: mass] };
        // SICHERHEIT: neue Ansicht auf dem Hauptfaden mit der Konfiguration, die WebKit dafür verlangt; der Dienst überlebt sie.
        let ansicht = unsafe {
            let ansicht: Retained<Seite> = msg_send![
                Seite::alloc(mtm),
                initWithFrame: mass,
                configuration: konfiguration,
            ];
            let ansicht: Retained<WKWebView> = ansicht.into_super();
            ansicht.addObserver_forKeyPath_options_context(
                self,
                &ns(TITEL),
                NSKeyValueObservingOptions::empty(),
                ptr::null_mut(),
            );
            ansicht.setUIDelegate(Some(ProtocolObject::from_ref(self)));
            ansicht.setNavigationDelegate(Some(ProtocolObject::from_ref(self)));
            ansicht.setInspectable(cfg!(debug_assertions));
            // Vor dem ersten Bild malt WebKit weiß. Der Schalter steht nur in WebKits `WKWebViewPrivate.h`, darum erst gefragt, ob es
            // ihn gibt.
            if ansicht.respondsToSelector(sel!(_setDrawsBackground:)) {
                let _: () = msg_send![&ansicht, _setDrawsBackground: false];
            }
            ansicht
        };
        ansicht.setAutoresizingMask(
            NSAutoresizingMaskOptions::ViewWidthSizable
                | NSAutoresizingMaskOptions::ViewHeightSizable,
        );
        flaeche.addSubview(&ansicht);
        rahmen.setContentView(Some(&flaeche));
        rahmen.setInitialFirstResponder(Some(&ansicht));
        rahmen.makeFirstResponder(Some(&ansicht));
        male(&rahmen, &ansicht, self.ivars().hell.get());
        self.ivars().fenster.borrow_mut().push(Fenster {
            haupt,
            rahmen,
            ansicht: ansicht.clone(),
            neuladungen: Neuladungen::default(),
        });
        ansicht
    }

    // ── Thema ──

    /// Titelzeilen, Blätter, Rechtsklickmenüs und Rollbalken im Thema der Oberfläche statt in dem des Systems.
    fn stelle_erscheinung(&self) {
        // SICHERHEIT: zwei Konstanten von AppKit.
        let name = unsafe {
            if self.ivars().hell.get() {
                NSAppearanceNameAqua
            } else {
                NSAppearanceNameDarkAqua
            }
        };
        NSApplication::sharedApplication(self.mtm())
            .setAppearance(NSAppearance::appearanceNamed(name).as_deref());
    }

    fn uebernimm_thema(&self, hell: bool) {
        if self.ivars().hell.replace(hell) != hell {
            self.stelle_erscheinung();
            for (rahmen, ansicht) in self.alle_fenster() {
                male(&rahmen, &ansicht, hell);
            }
        }
        if let Err(e) = einstellungen::aendere(|neu| neu.dunkel = !hell) {
            warn!(fehler = %e, "Thema nicht gemerkt; der nächste Start beginnt in der alten Farbe");
        }
    }

    // ── Fragen der Seite ──

    /// Eine Frage der Seite als Blatt auf ihrem Fenster.
    fn frage(
        &self,
        ansicht: &WKWebView,
        text: &NSString,
        knoepfe: &[&str],
        feld: Option<&NSTextField>,
        dann: impl Fn(bool) + 'static,
    ) {
        let Some(rahmen) = ansicht.window() else {
            return dann(false);
        };
        let alarm = NSAlert::new(self.mtm());
        alarm.setMessageText(text);
        for (i, titel) in knoepfe.iter().enumerate() {
            let knopf = alarm.addButtonWithTitle(&ns(&schirm(titel)));
            if i == 1 {
                knopf.setKeyEquivalent(&ns("\u{1b}"));
            }
        }
        if let Some(feld) = feld {
            alarm.setAccessoryView(Some(feld));
            alarm.window().setInitialFirstResponder(Some(feld));
        }
        let fertig =
            RcBlock::new(move |wahl: NSModalResponse| dann(wahl == NSAlertFirstButtonReturn));
        alarm.beginSheetModalForWindow_completionHandler(&rahmen, Some(&fertig));
    }

    /// Ein Fenster für sich, kein Blatt. Es steht immer davor, auch wenn die Seite im Browser offen ist oder das Hauptfenster den
    /// Schirm füllt.
    fn oeffne_dateifenster(
        &self,
        ordner: bool,
        endungen: &[&str],
        melder: mpsc::Sender<Option<String>>,
    ) {
        let tafel = NSOpenPanel::openPanel(self.mtm());
        tafel.setCanChooseFiles(!ordner);
        tafel.setCanChooseDirectories(ordner);
        tafel.setAllowsMultipleSelection(false);
        if !ordner {
            nur_endungen(&tafel, endungen);
        }
        // Beim ersten Mal steht es in „Musik“. Danach setzt macOS mit der Kennung den zuletzt gewählten Ordner ein, je Art für sich.
        let musik = crate::orte::heim().map(|h| h.join("Music"));
        tafel.setDirectoryURL(musik.and_then(NSURL::from_directory_path).as_deref());
        tafel.setIdentifier(Some(&ns(if ordner { "ordner" } else { "dateien" })));
        tafel.setFloatingPanel(true);
        tafel.setHidesOnDeactivate(false);
        tafel.setCollectionBehavior(NSWindowCollectionBehavior::FullScreenAuxiliary);
        NSApplication::sharedApplication(self.mtm()).activate();
        let gewaehlt = tafel.clone();
        zeige_tafel(&tafel, None, move |ja| {
            let ort = ja.then(|| ort_von(&*gewaehlt.URL()?)).flatten();
            let _ = melder.send(ort.and_then(|o| Some(o.to_str()?.to_string())));
        });
    }

    // ── Sichern ──

    /// Sagt der Seite, wie es ausging, und das genau einmal: Nach „Abbrechen“ meldet WebKit noch einen Fehler.
    fn quittiere(&self, auftrag: &WKDownload, phase: &str, grund: &str) {
        let kopie = {
            let mut kopien = self.ivars().kopien.borrow_mut();
            let stelle = kopien.iter().position(|k| ptr::eq(&*k.auftrag, auftrag));
            let Some(i) = stelle else { return };
            kopien.remove(i)
        };
        let bytes = if phase == "gespeichert" {
            std::fs::metadata(&kopie.ziel).map_or(0, |m| m.len())
        } else {
            let adresse = kopie.adresse.split('?').next().unwrap_or_default();
            info!(adresse, phase, grund, "Keine Kopie gesichert");
            0
        };
        if let Some(ansicht) = &kopie.ansicht {
            sage_der_seite(ansicht, &kopie_meldung(&kopie.adresse, phase, bytes, grund));
        }
    }

    /// Fragt, wohin eine Kopie soll. Das Original im Exportordner bleibt unberührt.
    fn frage_ziel(
        &self,
        auftrag: &WKDownload,
        kopf: &NSURLResponse,
        vorschlag: &NSString,
        fertig: &DynBlock<dyn Fn(*mut NSURL)>,
    ) {
        // WebKit sicherte auch die Absage der Engine als Datei.
        let code = kopf
            .downcast_ref::<NSHTTPURLResponse>()
            .map_or(200, |k| k.statusCode());
        if code >= 400 {
            let grund = format!("Die Engine gibt die Datei nicht heraus ({code})");
            self.quittiere(auftrag, "fehler", &grund);
            return fertig.call((ptr::null_mut(),));
        }
        let (quelle, ueber) = {
            let kopien = self.ivars().kopien.borrow();
            let kopie = kopien.iter().find(|k| ptr::eq(&*k.auftrag, auftrag));
            (
                kopie.and_then(|k| quellpfad(&k.adresse)).map(PathBuf::from),
                kopie.and_then(|k| k.ansicht.as_ref()?.window()),
            )
        };
        let name = quelle
            .as_deref()
            .and_then(Path::file_name)
            .map_or_else(|| vorschlag.to_string(), |n| n.to_string_lossy().into());
        let tafel = NSSavePanel::savePanel(self.mtm());
        // Die Endung steht im Namen, und wer sie weglässt, bekommt sie dazu. Von Haus aus blendet macOS sie aus und vergisst sie dann.
        tafel.setExtensionHidden(false);
        if let Some(endung) = Path::new(&name).extension().and_then(|e| e.to_str()) {
            nur_endungen(&tafel, &[endung]);
        }
        tafel.setNameFieldStringValue(&ns(&name));
        tafel.setCanCreateDirectories(true);
        let (dienst, auftrag, fertig, gewaehlt) = (
            self.retain(),
            auftrag.retain(),
            fertig.copy(),
            tafel.clone(),
        );
        zeige_tafel(&tafel, ueber.as_deref(), move |ja| {
            let url = ja.then(|| gewaehlt.URL()).flatten();
            let Some((url, ziel)) = url.and_then(|u| u.to_file_path().map(|z| (u, z))) else {
                dienst.quittiere(&auftrag, "abgebrochen", "");
                return fertig.call((ptr::null_mut(),));
            };
            if let Err(grund) = mache_platz(quelle.as_deref(), &ziel) {
                dienst.quittiere(&auftrag, "fehler", &grund);
                return fertig.call((ptr::null_mut(),));
            }
            let mut kopien = dienst.ivars().kopien.borrow_mut();
            if let Some(kopie) = kopien.iter_mut().find(|k| k.auftrag == auftrag) {
                kopie.ziel = ziel;
            }
            drop(kopien);
            fertig.call((zeiger(Some(&*url)),));
        });
    }

    // ── Ende ──

    /// Merkt, wo das Hauptfenster steht und ob es den Schirm füllt.
    fn merke_platz(&self) {
        let Some((da, voll)) = self.mit_fenster(
            |f| f.haupt,
            |f| {
                let voll = f.rahmen.styleMask().contains(NSWindowStyleMask::FullScreen);
                (rahmen_aus(f.rahmen.frame()), voll)
            },
        ) else {
            return;
        };
        let da = if voll {
            self.ivars().vor_vollbild.get().unwrap_or(da)
        } else {
            da
        };
        let platz = da.als_platz(schirmhoehe(self.mtm()), voll);
        if !platz.gilt() {
            return;
        }
        if let Err(e) = einstellungen::aendere(|neu| neu.fenster = Some(platz)) {
            warn!(fehler = %e, "Fensterplatz nicht gemerkt");
        }
    }

    /// Bittet die Engine zu enden. Die Fenster sind gleich weg; was noch zu schließen ist, schließt sie danach.
    fn beende(&self) {
        self.merke_platz();
        self.ivars().endet.set(true);
        for rahmen in &NSApplication::sharedApplication(self.mtm()).windows() {
            rahmen.orderOut(None);
        }
        match self.ivars().melder.take() {
            Some(melder) => {
                let _ = melder.send(Fensterende::Geschlossen);
            }
            // Sie weiß schon, dass es kein Fenster gibt. Dann ist es dasselbe wie ein `kill`: Darauf hört sie immer.
            None => unsafe {
                libc::raise(libc::SIGTERM);
            },
        }
    }

    /// Die Engine ist fertig, also auch das Programm.
    fn lauf_ist_zu_ende(&self) {
        let app = NSApplication::sharedApplication(self.mtm());
        if self.ivars().endet.get() {
            // AppKit beendet den Prozess selbst; hierher kommt niemand zurück.
            return app.replyToApplicationShouldTerminate(true);
        }
        self.merke_platz();
        // Steht noch eine Meldung offen, beendete `stop:` nur sie. Also erst sie, dann das Programm.
        if app.modalWindow().is_some() {
            app.abortModal();
            return DispatchQueue::main().exec_async(|| mit_dienst(Self::lauf_ist_zu_ende));
        }
        app.stop(None);
        // `stop:` gilt erst nach dem nächsten Ereignis, und ohne dieses käme vielleicht lange keins.
        let ereignis = NSEvent::otherEventWithType_location_modifierFlags_timestamp_windowNumber_context_subtype_data1_data2(
            NSEventType::ApplicationDefined,
            NSPoint::ZERO,
            NSEventModifierFlags::empty(),
            0.0,
            0,
            None,
            0,
            0,
            0,
        );
        if let Some(ereignis) = ereignis {
            app.postEvent_atStart(&ereignis, true);
        }
    }

    /// Das Fenster trägt die Seite nicht. Die Engine läuft weiter und die Oberfläche steht im Browser. Das Programm bleibt im Dock, damit
    /// man es beenden kann.
    fn weiter_im_browser(&self, titel: &'static str, grund: &str) {
        let adresse = &self.ivars().adresse;
        warn!(titel, grund, "Weiter im Browser");
        if let Some(melder) = self.ivars().melder.take() {
            let _ = melder.send(Fensterende::Gescheitert);
        }
        for f in self.ivars().fenster.take() {
            schliesse(&f.rahmen);
            self.gib_her(f);
        }
        crate::browser::zeige(adresse);
        let text = format!(
            "{}\n\n{}\n{adresse}\n\n{}",
            schirm(grund),
            schirm("DJ HADES läuft weiter und ist jetzt im Browser offen:"),
            schirm("Beenden lässt es sich im Menü „DJ HADES“ oder im Dock."),
        );
        DispatchQueue::main().exec_async(move || {
            if let Some(mtm) = MainThreadMarker::new() {
                melde(titel, &text, mtm);
            }
        });
    }
}

/// Räumt den gewählten Platz frei. WebKit schreibt nur, wo nichts liegt.
fn mache_platz(quelle: Option<&Path>, ziel: &Path) -> Result<(), String> {
    if quelle.is_some_and(|q| dieselbe_datei(q, ziel)) {
        return Err(KOPIE_IST_ORIGINAL.to_string());
    }
    match std::fs::remove_file(ziel) {
        Err(e) if e.kind() != std::io::ErrorKind::NotFound => Err(format!(
            "Die vorhandene Datei lässt sich nicht ersetzen: {e}"
        )),
        _ => Ok(()),
    }
}
