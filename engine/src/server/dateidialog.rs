//! „Datei öffnen …“: das Dateifenster des Systems für die Oberfläche.
//!
//! Ein Browser verrät seiner Seite nie, wo eine Datei liegt. Darum öffnet die Engine das Fenster und nennt den Pfad: `POST
//! /dateidialog` öffnet es und nennt eine Nummer, `GET /dateidialog/{nr}` sagt, was gewählt ist.
//!
//! Aus dem Explorer gezogen nennt das eigene Fenster die Orte (`fenster_einwurf.rs`); `POST /dateidialog/erlaubt` sagt dazu
//! dasselbe wie nach einer Wahl. Im Browser kennt sie niemand: Dort geht dieses Fenster auf, mit dem Namen darin.

use std::path::Path;
use std::sync::{Arc, Mutex, MutexGuard, PoisonError};

use axum::extract::{Path as Weg, Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use axum::routing::{get, post};
use axum::{Extension, Json, Router};
use serde::{Deserialize, Serialize};
use tracing::warn;

use super::state::AppState;
use super::ws::{pfad_erlaubt, pfade_erlaubt};

/// Die eine Antwort auf alles, was hier nichts zu suchen hat.
const NICHTS: &str = "Kein Dateifenster";

#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize)]
#[serde(rename_all = "camelCase")]
enum Art {
    Audio,
    Ordner,
}

#[cfg_attr(not(windows), allow(dead_code))] // der Mac kennt keinen Vorschlag für den Namen, Linux noch kein Dateifenster
#[derive(Debug, Deserialize)]
struct Bitte {
    art: Art,
    /// Steht schon im Feld „Dateiname“.
    #[serde(default)]
    name: Option<String>,
}

#[derive(Debug, Deserialize)]
struct Gefallen {
    pfade: Vec<String>,
}

#[derive(Debug, Deserialize)]
struct Zugang {
    #[serde(default)]
    token: String,
}

#[derive(Debug, Clone, PartialEq, Eq, Serialize)]
struct Wahl {
    pfad: String,
    /// Ob die Engine die Datei schon öffnen darf. Sonst nimmt die Seite sie zuerst mit `libScan` in die Bibliothek auf:
    /// Nur was dort steht, ist auch nach dem nächsten Start noch erlaubt.
    erlaubt: bool,
}

/// `Ok(None)`: abgebrochen.
type Ausgang = Result<Option<Wahl>, String>;

/// Das jüngste Fenster. Sein Ausgang bleibt lesbar, bis das nächste aufgeht; `None` heißt, es steht noch offen.
struct Buch {
    nr: u32,
    ausgang: Option<Ausgang>,
}

type Tafel = Arc<Mutex<Buch>>;

impl Buch {
    fn leer() -> Tafel {
        Arc::new(Mutex::new(Self {
            nr: 0,
            ausgang: Some(Ok(None)),
        }))
    }

    /// Die Nummer des nächsten Fensters, oder `None`, solange eines offen steht.
    fn beginne(&mut self) -> Option<u32> {
        let _ = self.ausgang.take()?;
        self.nr += 1;
        Some(self.nr)
    }
}

fn schlage_auf(tafel: &Mutex<Buch>) -> MutexGuard<'_, Buch> {
    tafel.lock().unwrap_or_else(PoisonError::into_inner)
}

/// Trägt den Ausgang ein, sobald es fällt, also auch, wenn der Faden nicht startet oder unterwegs stirbt. Sonst hieße es
/// für den Rest des Laufs, es stehe schon ein Fenster offen.
struct Ende {
    tafel: Tafel,
    ausgang: Ausgang,
}

impl Ende {
    fn trage(mut self, ausgang: Ausgang) {
        self.ausgang = ausgang;
    }
}

impl Drop for Ende {
    fn drop(&mut self) {
        let ausgang = std::mem::replace(&mut self.ausgang, Ok(None));
        schlage_auf(&self.tafel).ausgang = Some(ausgang);
    }
}

pub(super) fn routes() -> Router<Arc<AppState>> {
    Router::new()
        .route("/dateidialog", post(oeffnen))
        .route("/dateidialog/{nr}", get(nachsehen))
        .route("/dateidialog/erlaubt", post(erlaubt))
        .layer(Extension(Buch::leer()))
}

async fn oeffnen(
    State(state): State<Arc<AppState>>,
    Extension(tafel): Extension<Tafel>,
    Query(a): Query<Zugang>,
    Json(bitte): Json<Bitte>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return (StatusCode::NOT_FOUND, NICHTS).into_response();
    }
    let Some(nr) = schlage_auf(&tafel).beginne() else {
        return (StatusCode::CONFLICT, "Es ist schon ein Dateifenster offen").into_response();
    };
    let ende = Ende {
        tafel,
        ausgang: Err("Das Dateifenster ging nicht auf".to_string()),
    };
    let faden = std::thread::Builder::new()
        .name("dateifenster".to_string())
        .spawn(move || ende.trage(frage(&state, bitte)));
    if let Err(e) = faden {
        warn!(fehler = %e, "Dateifenster: Der Faden startet nicht");
    }
    (StatusCode::ACCEPTED, Json(serde_json::json!({ "nr": nr }))).into_response()
}

async fn nachsehen(
    State(state): State<Arc<AppState>>,
    Extension(tafel): Extension<Tafel>,
    Query(a): Query<Zugang>,
    Weg(nr): Weg<u32>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return (StatusCode::NOT_FOUND, NICHTS).into_response();
    }
    let ausgang = {
        let buch = schlage_auf(&tafel);
        if buch.nr != nr {
            return (StatusCode::NOT_FOUND, NICHTS).into_response();
        }
        buch.ausgang.clone()
    };
    match ausgang {
        None => StatusCode::NO_CONTENT.into_response(),
        Some(Ok(wahl)) => ([(header::CACHE_CONTROL, "no-store")], Json(wahl)).into_response(),
        Some(Err(satz)) => (StatusCode::INTERNAL_SERVER_ERROR, satz).into_response(),
    }
}

/// Eine Datei aus dem Explorer, wie die Seite sie weitergeben darf.
#[derive(Debug, Serialize)]
struct Fund {
    #[serde(flatten)]
    wahl: Wahl,
    /// Sie liegt im Temp-Ordner: Dorthin legt der Browser, was man aus einem ZIP oder einem Mailprogramm zieht.
    fluechtig: bool,
}

/// Dieselbe Auskunft wie nach einer Wahl, für jede Datei eines Wurfs. Wie jede Prüfung der Engine sagt sie für „darf nicht“
/// und „gibt es nicht“ dasselbe.
async fn erlaubt(
    State(state): State<Arc<AppState>>,
    Query(a): Query<Zugang>,
    Json(gefallen): Json<Gefallen>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return (StatusCode::NOT_FOUND, NICHTS).into_response();
    }
    // Ein schlafendes Netzlaufwerk antwortet erst nach Sekunden.
    let gelesen = tokio::task::spawn_blocking(move || {
        let temp = std::env::temp_dir().canonicalize();
        pfade_erlaubt(&gefallen.pfade, &state)
            .into_iter()
            .zip(gefallen.pfade)
            .map(|(ort, pfad)| Fund {
                fluechtig: ort
                    .as_ref()
                    .is_some_and(|ort| temp.as_ref().is_ok_and(|temp| ort.starts_with(temp))),
                wahl: Wahl {
                    pfad,
                    erlaubt: ort.is_some(),
                },
            })
            .collect::<Vec<_>>()
    })
    .await;
    match gelesen {
        Ok(funde) => Json(funde).into_response(),
        Err(e) => {
            warn!(fehler = %e, "Orte der abgelegten Dateien nicht geprüft");
            StatusCode::INTERNAL_SERVER_ERROR.into_response()
        }
    }
}

/// Läuft auf einem eigenen Faden und darf so lange warten, wie er sucht.
fn frage(state: &AppState, bitte: Bitte) -> Ausgang {
    let antwort = std::env::var("HADES_DIALOG_ANTWORT").ok();
    let pfad = if state.stumm && antwort.as_deref() != Some("fenster") {
        antwort
    } else {
        zeige(bitte)?
    };
    Ok(pfad.map(|pfad| Wahl {
        erlaubt: pfad_erlaubt(Path::new(&pfad), state).is_ok(),
        pfad,
    }))
}

#[cfg(windows)]
fn zeige(bitte: Bitte) -> Result<Option<String>, String> {
    nativ::zeige(bitte).map_err(|e| {
        warn!(fehler = %e, "Das Dateifenster ging nicht auf");
        format!("Das Dateifenster ging nicht auf: {e}")
    })
}

#[cfg(target_os = "macos")]
fn zeige(bitte: Bitte) -> Result<Option<String>, String> {
    crate::fenster_mac::waehle_datei(bitte.art == Art::Ordner, &super::ws::ERLAUBTE_ENDUNGEN)
}

#[cfg(not(any(windows, target_os = "macos")))]
fn zeige(_: Bitte) -> Result<Option<String>, String> {
    Err(
        "Ein Dateifenster gibt es hier noch nicht. Bitte den ganzen Pfad der Datei eintragen"
            .to_string(),
    )
}

#[cfg(windows)]
mod nativ {
    use windows::Win32::Foundation::{E_UNEXPECTED, ERROR_CANCELLED, HWND, RECT};
    use windows::Win32::System::Com::{
        CLSCTX_INPROC_SERVER, COINIT_APARTMENTTHREADED, COINIT_DISABLE_OLE1DDE, CoCreateInstance,
        CoInitializeEx, CoTaskMemFree, CoUninitialize,
    };
    use windows::Win32::UI::HiDpi::{
        DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2, SetThreadDpiAwarenessContext,
    };
    use windows::Win32::UI::Shell::Common::COMDLG_FILTERSPEC;
    use windows::Win32::UI::Shell::{
        FILEOPENDIALOGOPTIONS, FOLDERID_Music, FOS_FILEMUSTEXIST, FOS_FORCEFILESYSTEM,
        FOS_NOCHANGEDIR, FOS_PICKFOLDERS, FileOpenDialog, IFileOpenDialog, IShellItem,
        KF_FLAG_DEFAULT, SHGetKnownFolderItem, SIGDN_FILESYSPATH,
    };
    use windows::Win32::UI::WindowsAndMessaging::{
        CreateWindowExW, DestroyWindow, GetForegroundWindow, GetWindowRect,
        GetWindowThreadProcessId, SetForegroundWindow, WINDOW_EX_STYLE, WS_EX_TOOLWINDOW,
        WS_EX_TOPMOST, WS_POPUP,
    };
    use windows::core::{GUID, HRESULT, HSTRING, PCWSTR, Result, w};

    use super::super::ws::ERLAUBTE_ENDUNGEN;
    use super::{Art, Bitte};
    use crate::sprache::schirm;

    /// Unter diesen Kennungen merkt sich Windows Ordner und Fenstergröße, für Dateien und für Ordner getrennt.
    const FUER_DATEIEN: GUID = GUID::from_u128(0xbbc6a1b0_52fc_4625_b263_6d734e644687);
    const FUER_ORDNER: GUID = GUID::from_u128(0x3db6ba2e_1ff5_4561_bdc9_36d1137f2b9c);

    /// `FOS_NOCHANGEDIR` gibt Windows 11 schon vor, hier steht es ausdrücklich.
    pub(super) fn wunsch(art: Art) -> FILEOPENDIALOGOPTIONS {
        let art = match art {
            Art::Audio => FOS_FILEMUSTEXIST,
            Art::Ordner => FOS_PICKFOLDERS,
        };
        FOS_FORCEFILESYSTEM | FOS_NOCHANGEDIR | art
    }

    struct ComEnde;
    impl Drop for ComEnde {
        fn drop(&mut self) {
            // SICHERHEIT: Gegenstück zum gelungenen `CoInitializeEx` desselben Fadens.
            unsafe { CoUninitialize() }
        }
    }

    /// Wem das Dateifenster gehört. Windows sperrt den Besitzer, solange gesucht wird; wäre das die App selbst, stünde das
    /// Pult so lange still. Das unsichtbare gehört dafür seinerseits der App, darum liegt das Dateifenster immer vor ihr.
    struct Besitzer {
        hwnd: HWND,
        vorn: HWND,
    }

    impl Besitzer {
        fn neu() -> Result<Self> {
            // SICHERHEIT: Nur Abfragen und ein eigenes Fenster dieses Fadens; alle Zeiger leben bis zur Rückkehr.
            unsafe {
                let vorn = GetForegroundWindow();
                let mut prozess = 0;
                GetWindowThreadProcessId(vorn, Some(&mut prozess));
                let (app, oben) = if prozess == std::process::id() {
                    (Some(vorn), WINDOW_EX_STYLE(0))
                } else {
                    (None, WS_EX_TOPMOST)
                };
                let mut r = RECT::default();
                let _ = GetWindowRect(vorn, &mut r);
                let hwnd = CreateWindowExW(
                    WS_EX_TOOLWINDOW | oben,
                    w!("STATIC"),
                    w!("DJ HADES"),
                    WS_POPUP,
                    r.left,
                    r.top,
                    r.right - r.left,
                    r.bottom - r.top,
                    app,
                    None,
                    None,
                    None,
                )?;
                Ok(Self { hwnd, vorn })
            }
        }
    }

    impl Drop for Besitzer {
        fn drop(&mut self) {
            // SICHERHEIT: das eigene Fenster dieses Fadens.
            unsafe {
                let _ = DestroyWindow(self.hwnd);
                let _ = SetForegroundWindow(self.vorn);
            }
        }
    }

    pub(super) fn zeige(Bitte { art, name }: Bitte) -> Result<Option<String>> {
        let gruppe = HSTRING::from(schirm("Audiodateien"));
        let muster = HSTRING::from(ERLAUBTE_ENDUNGEN.map(|e| format!("*.{e}")).join(";"));
        // SICHERHEIT: Alles geschieht auf diesem einen Faden, der dafür ein eigenes STA hat. `_com` fällt nach `dialog`
        // und `besitzer`; `gruppe` und `muster` leben länger als der Aufruf, der darauf zeigt.
        unsafe {
            SetThreadDpiAwarenessContext(DPI_AWARENESS_CONTEXT_PER_MONITOR_AWARE_V2);
            CoInitializeEx(None, COINIT_APARTMENTTHREADED | COINIT_DISABLE_OLE1DDE).ok()?;
            let _com = ComEnde;
            let dialog: IFileOpenDialog =
                CoCreateInstance(&FileOpenDialog, None, CLSCTX_INPROC_SERVER)?;
            // Die Kennung zuerst: So verlangt es die Doku zu `SetClientGuid`.
            let (kennung, titel) = match art {
                Art::Audio => (&FUER_DATEIEN, "Datei öffnen"),
                Art::Ordner => (&FUER_ORDNER, "Ordner wählen"),
            };
            dialog.SetClientGuid(kennung)?;
            dialog.SetTitle(&HSTRING::from(schirm(titel)))?;
            dialog.SetOptions(dialog.GetOptions()? | wunsch(art))?;
            if art == Art::Audio {
                dialog.SetFileTypes(&[COMDLG_FILTERSPEC {
                    pszName: PCWSTR(gruppe.as_ptr()),
                    pszSpec: PCWSTR(muster.as_ptr()),
                }])?;
                if let Some(name) = name {
                    dialog.SetFileName(&HSTRING::from(name))?;
                }
            }
            // Gilt nur beim allerersten Mal, danach der Ordner, den Windows sich gemerkt hat.
            if let Ok(musik) =
                SHGetKnownFolderItem::<IShellItem>(&FOLDERID_Music, KF_FLAG_DEFAULT, None)
            {
                let _ = dialog.SetDefaultFolder(&musik);
            }
            let besitzer = Besitzer::neu()?;
            match dialog.Show(Some(besitzer.hwnd)) {
                Err(e) if e.code() == HRESULT::from_win32(ERROR_CANCELLED.0) => return Ok(None),
                andere => andere?,
            }
            let roh = dialog.GetResult()?.GetDisplayName(SIGDN_FILESYSPATH)?;
            let pfad = roh.to_string();
            CoTaskMemFree(Some(roh.0.cast()));
            pfad.map(Some).map_err(|_| E_UNEXPECTED.into())
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const HOST: &str = "127.0.0.1:7794";

    /// Eine Anfrage, wie die Seite sie stellt: Status und Rumpf.
    fn ruf(
        adresse: std::net::SocketAddr,
        methode: &str,
        ziel: &str,
        rumpf: &str,
    ) -> (String, String) {
        use std::io::{Read, Write};
        let mut draht = std::net::TcpStream::connect(adresse).expect("verbinden");
        write!(
            draht,
            "{methode} {ziel} HTTP/1.1\r\nHost: {HOST}\r\nConnection: close\r\n\
             Content-Type: application/json\r\nContent-Length: {}\r\n\r\n{rumpf}",
            rumpf.len()
        )
        .expect("senden");
        let mut antwort = String::new();
        draht.read_to_string(&mut antwort).expect("lesen");
        let (kopf, rumpf) = antwort.split_once("\r\n\r\n").expect("eine Antwort");
        let status = kopf.split(' ').nth(1).unwrap_or_default();
        (status.to_string(), rumpf.to_string())
    }

    #[test]
    fn es_steht_hoechstens_ein_fenster_zugleich() {
        let tafel = Buch::leer();
        assert_eq!(schlage_auf(&tafel).beginne(), Some(1));
        assert_eq!(schlage_auf(&tafel).beginne(), None, "eines steht offen");
        Ende {
            tafel: tafel.clone(),
            ausgang: Err("nie eingetragen".to_string()),
        }
        .trage(Ok(None));
        assert_eq!(schlage_auf(&tafel).beginne(), Some(2));
    }

    #[test]
    fn ein_gestorbener_faden_haelt_das_fenster_nicht_offen() {
        let tafel = Buch::leer();
        schlage_auf(&tafel).beginne();
        let ende = Ende {
            tafel: tafel.clone(),
            ausgang: Err("ging nicht auf".to_string()),
        };
        let faden = std::thread::spawn(move || {
            let _ende = ende;
            panic!("unterwegs gestorben");
        });
        assert!(faden.join().is_err());
        assert_eq!(
            schlage_auf(&tafel).ausgang,
            Some(Err("ging nicht auf".to_string()))
        );
    }

    /// Die Wahl lässt das Arbeitsverzeichnis der Engine, wo es ist.
    #[cfg(windows)]
    #[test]
    fn das_fenster_zieht_das_arbeitsverzeichnis_nicht_mit() {
        use windows::Win32::UI::Shell::{FOS_FILEMUSTEXIST, FOS_NOCHANGEDIR, FOS_PICKFOLDERS};
        for (art, eigen) in [
            (Art::Audio, FOS_FILEMUSTEXIST),
            (Art::Ordner, FOS_PICKFOLDERS),
        ] {
            let wunsch = nativ::wunsch(art);
            assert!(wunsch.contains(FOS_NOCHANGEDIR | eigen), "{art:?}");
        }
    }

    /// Der ganze Weg am echten Router. Die Engine ist stumm: Sie öffnet kein Fenster, sondern antwortet sofort.
    #[tokio::test]
    async fn die_seite_bekommt_ihre_antwort_und_ohne_token_geht_nichts_auf() {
        let state = AppState::mit_audio(HOST, None, None, true).unwrap();
        let token = state.token.clone();
        // Drei Orte: Diese Probe selbst bleibt liegen (erlaubt, wenn der Quelltext im Benutzerprofil liegt), die zweite liegt im
        // Temp-Ordner, die dritte gibt es nicht.
        let ordner = crate::testordner::Testordner::neu("einwurf");
        let kurz = ordner.pfad().join("Übergang Süd 1.wav");
        std::fs::write(&kurz, b"RIFF").unwrap();
        let [da, kurz, fort] = [
            std::env::current_exe().unwrap(),
            kurz.clone(),
            kurz.with_file_name("fort.wav"),
        ]
        .map(|p| p.display().to_string());
        let im_profil = ["USERPROFILE", "HOME"]
            .iter()
            .filter_map(std::env::var_os)
            .any(|heim| Path::new(&da).starts_with(heim));
        let rumpf_des_wurfs = serde_json::json!({ "pfade": [da, kurz, fort] }).to_string();
        let lauscher = tokio::net::TcpListener::bind("127.0.0.1:0").await.unwrap();
        let adresse = lauscher.local_addr().unwrap();
        let server =
            tokio::spawn(async move { axum::serve(lauscher, crate::server::router(state)).await });
        tokio::task::spawn_blocking(move || {
            let bitte = |token: &str| {
                let ziel = format!("/dateidialog?token={token}");
                ruf(adresse, "POST", &ziel, r#"{"art":"audio"}"#)
            };
            let sieh = |nr: u32| {
                ruf(
                    adresse,
                    "GET",
                    &format!("/dateidialog/{nr}?token={token}"),
                    "",
                )
            };
            assert_eq!(bitte("falsch").0, "404");
            let (status, rumpf) = bitte(&token);
            assert_eq!(
                (status.as_str(), rumpf.as_str()),
                ("202", r#"{"nr":1}"#),
                "das erste Fenster: Ohne Token ging keines auf"
            );
            let (status, rumpf) = loop {
                let antwort = sieh(1);
                if antwort.0 != "204" {
                    break antwort;
                }
                std::thread::sleep(std::time::Duration::from_millis(5));
            };
            assert_eq!(
                (status.as_str(), rumpf.as_str()),
                ("200", "null"),
                "ohne HADES_DIALOG_ANTWORT gilt die Wahl als abgebrochen"
            );
            assert_eq!(sieh(2).0, "404", "ein Fenster, das es nie gab");
            // Aus dem Explorer gezogen: je Datei eine Antwort, in der Reihenfolge des Wurfs.
            let wurf = |token: &str| {
                let ziel = format!("/dateidialog/erlaubt?token={token}");
                ruf(adresse, "POST", &ziel, &rumpf_des_wurfs)
            };
            assert_eq!(wurf("falsch").0, "404");
            let (status, rumpf) = wurf(&token);
            assert_eq!(status, "200", "{rumpf}");
            assert_eq!(
                serde_json::from_str::<serde_json::Value>(&rumpf).unwrap(),
                serde_json::json!([
                    { "pfad": da, "erlaubt": im_profil, "fluechtig": false },
                    { "pfad": kurz, "erlaubt": true, "fluechtig": true },
                    { "pfad": fort, "erlaubt": false, "fluechtig": false },
                ])
            );
        })
        .await
        .expect("die Anfragen laufen durch");
        server.abort();
    }
}
