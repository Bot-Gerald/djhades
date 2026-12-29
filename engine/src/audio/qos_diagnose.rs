// Kein Aufruf im Produkt, in fuelle oder zwischen gemessenen Bloecken.
use serde::Serialize;

#[repr(C)]
#[derive(Clone, Copy, Debug, PartialEq, Eq, Serialize)]
struct Zustand {
    version: u32,
    control_mask: u32,
    state_mask: u32,
}

impl Zustand {
    fn high(self) -> Self {
        Self {
            control_mask: self.control_mask | 1,
            state_mask: self.state_mask & !1,
            ..self
        }
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Modus {
    Baseline,
    ProzessHigh,
}

fn modus(text: &str) -> Result<Modus, String> {
    match text {
        "baseline" => Ok(Modus::Baseline),
        "prozess-high" => Ok(Modus::ProzessHigh),
        _ => Err(format!(
            "Modus {text:?} nicht unterstuetzt; ThreadPowerThrottling hat keinen dokumentierten Getter"
        )),
    }
}

trait Api {
    fn lesen(&mut self) -> Result<Zustand, u32>;
    fn setzen(&mut self, zustand: Zustand) -> Result<(), u32>;
}

#[derive(Clone, Debug, Serialize)]
struct Beleg {
    phase: &'static str,
    api: &'static str,
    ok: bool,
    win32_fehler: Option<u32>,
    zustand: Option<Zustand>,
}

struct Wache<A: Api> {
    api: A,
    vorher: Option<Zustand>,
    geaendert: bool,
    belege: Vec<Beleg>,
}

impl<A: Api> Wache<A> {
    fn neu(api: A) -> Self {
        Self {
            api,
            vorher: None,
            geaendert: false,
            belege: Vec::new(),
        }
    }

    fn lies(&mut self, phase: &'static str) -> Result<Zustand, String> {
        let r = self.api.lesen();
        self.belege.push(Beleg {
            phase,
            api: "GetProcessInformation",
            ok: r.is_ok(),
            win32_fehler: r.as_ref().err().copied(),
            zustand: r.as_ref().ok().copied(),
        });
        r.map_err(|e| format!("GetProcessInformation/{phase}: Win32 {e}"))
    }

    fn setze(&mut self, phase: &'static str, zustand: Zustand) -> Result<(), String> {
        let r = self.api.setzen(zustand);
        self.belege.push(Beleg {
            phase,
            api: "SetProcessInformation",
            ok: r.is_ok(),
            win32_fehler: r.as_ref().err().copied(),
            zustand: Some(zustand),
        });
        r.map_err(|e| format!("SetProcessInformation/{phase}: Win32 {e}"))
    }

    fn vorbereiten(&mut self, modus: Modus) -> Result<(), String> {
        let vorher = self.lies("vorher")?;
        if vorher.version != 1 {
            return Err("Unbekannte PROCESS_POWER_THROTTLING_STATE-Version".into());
        }
        // SDK VALID_FLAGS = EXECUTION_SPEED | IGNORE_TIMER_RESOLUTION = 0x5.
        if (vorher.control_mask | vorher.state_mask) & !5 != 0
            || vorher.state_mask & !vorher.control_mask != 0
        {
            return Err("Gelesene Masken nicht Teil des begrenzten Rueckstellvertrags".into());
        }
        self.vorher = Some(vorher);
        if modus == Modus::ProzessHigh {
            // Vor dem Setzen bewaffnen: selbst ein fehlgeschlagener Versuch
            // wird konservativ auf den vollstaendig gelesenen Zustand zurueckgesetzt.
            self.geaendert = true;
            self.setze("high_angefordert", vorher.high())?;
            let danach = self.lies("high_gelesen")?;
            if danach != vorher.high() {
                return Err("HighQoS-Masken nicht vollstaendig zurueckgelesen".into());
            }
        }
        Ok(())
    }

    fn rueckstellen(&mut self) -> Result<(), String> {
        let Some(vorher) = self.vorher else {
            return Ok(());
        };
        if self.geaendert {
            self.setze("rueckstellen_angefordert", vorher)?;
        }
        let danach = self.lies("rueckstellen_gelesen")?;
        if danach != vorher {
            return Err("Vorherzustand nicht vollstaendig wiederhergestellt/gelesen".into());
        }
        self.geaendert = false;
        Ok(())
    }
}

impl<A: Api> Drop for Wache<A> {
    fn drop(&mut self) {
        if self.geaendert
            && let Err(e) = self.rueckstellen()
        {
            use std::io::Write;
            let _ = writeln!(std::io::stderr(), "PROBE_QOS_RUECKSTELLUNG_FEHLER {e}");
        }
    }
}

#[cfg(windows)]
mod win {
    use super::{Api, Zustand};
    use std::ffi::c_void;
    use windows::Win32::Foundation::{GetLastError, HANDLE};
    use windows::Win32::System::LibraryLoader::{GetModuleHandleW, GetProcAddress};
    use windows::core::{s, w};

    type Lesen = unsafe extern "system" fn(HANDLE, i32, *mut c_void, u32) -> i32;
    type Setzen = unsafe extern "system" fn(HANDLE, i32, *const c_void, u32) -> i32;
    type Aktuell = unsafe extern "system" fn() -> HANDLE;

    pub(super) struct WindowsApi {
        lesen: Lesen,
        setzen: Setzen,
        prozess: HANDLE,
    }

    impl WindowsApi {
        pub(super) fn laden() -> Result<Self, String> {
            // SAFETY: kernel32 ist im eigenen Prozess geladen und bleibt geladen. Adressen
            // einzeln geprueft, Typ/ABI nach SDK.
            unsafe {
                let m = GetModuleHandleW(w!("kernel32.dll"))
                    .map_err(|e| format!("GetModuleHandleW: {e}"))?;
                let lesen = GetProcAddress(m, s!("GetProcessInformation")).ok_or_else(|| {
                    format!(
                        "GetProcAddress/GetProcessInformation: Win32 {}",
                        GetLastError().0
                    )
                })?;
                let setzen = GetProcAddress(m, s!("SetProcessInformation")).ok_or_else(|| {
                    format!(
                        "GetProcAddress/SetProcessInformation: Win32 {}",
                        GetLastError().0
                    )
                })?;
                let aktuell = GetProcAddress(m, s!("GetCurrentProcess")).ok_or_else(|| {
                    format!(
                        "GetProcAddress/GetCurrentProcess: Win32 {}",
                        GetLastError().0
                    )
                })?;
                let aktuell =
                    std::mem::transmute::<unsafe extern "system" fn() -> isize, Aktuell>(aktuell);
                Ok(Self {
                    lesen: std::mem::transmute::<unsafe extern "system" fn() -> isize, Lesen>(
                        lesen,
                    ),
                    setzen: std::mem::transmute::<unsafe extern "system" fn() -> isize, Setzen>(
                        setzen,
                    ),
                    prozess: aktuell(),
                })
            }
        }
    }

    impl Api for WindowsApi {
        fn lesen(&mut self) -> Result<Zustand, u32> {
            let mut z = Zustand {
                version: 1,
                control_mask: 0,
                state_mask: 0,
            };
            // SAFETY: eigener Pseudohandle, SDK-Klasse ProcessPowerThrottling=4,
            // repr(C), drei ULONG/u32, lebender Puffer passender Groesse.
            let ok = unsafe {
                (self.lesen)(
                    self.prozess,
                    4,
                    (&raw mut z).cast(),
                    std::mem::size_of::<Zustand>() as u32,
                )
            };
            if ok != 0 {
                Ok(z)
            } else {
                Err(unsafe { GetLastError().0 })
            }
        }

        fn setzen(&mut self, z: Zustand) -> Result<(), u32> {
            // SAFETY: eigener Prozess; SDK liest den lebenden repr(C)-Puffer
            // nur waehrend dieses Aufrufs. Kein fremder Prozess-/Threadhandle.
            let ok = unsafe {
                (self.setzen)(
                    self.prozess,
                    4,
                    (&raw const z).cast(),
                    std::mem::size_of::<Zustand>() as u32,
                )
            };
            if ok != 0 {
                Ok(())
            } else {
                Err(unsafe { GetLastError().0 })
            }
        }
    }
}

fn ablage() -> Result<std::fs::File, String> {
    let ordner = std::env::var_os("HADES_PROBE_ABLAGE").ok_or("HADES_PROBE_ABLAGE fehlt")?;
    let lauf = std::env::var("HADES_PROBE_LAUF").map_err(|_| "HADES_PROBE_LAUF fehlt")?;
    if lauf.is_empty()
        || !lauf
            .chars()
            .all(|c| c.is_ascii_alphanumeric() || c == '-' || c == '_')
    {
        return Err("Laufkennung ist kein eindeutiger Dateiname".into());
    }
    let ziel = std::path::PathBuf::from(ordner).join(format!("{lauf}-qos.json"));
    std::fs::OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(ziel)
        .map_err(|e| e.to_string())
}

pub(super) fn fahre(takt: bool, messen: impl FnOnce()) {
    let mode = std::env::var("HADES_PROBE_QOS").unwrap_or_default();
    let args: Vec<_> = std::env::args().collect();
    let vorbedingung = !cfg!(debug_assertions)
        && takt
        && args.iter().any(|a| a == "--exact")
        && args.iter().any(|a| a == "--test-threads=1");
    assert!(
        vorbedingung,
        "PROBE_QOS_NICHT_AUSGEFUEHRT: nur serieller exakter getakteter Release-Diagnosetest"
    );
    let mut datei = ablage().unwrap_or_else(|e| panic!("PROBE_QOS_NICHT_AUSGEFUEHRT: {e}"));
    #[cfg(windows)]
    let api = modus(&mode).and_then(|m| win::WindowsApi::laden().map(|a| (m, a)));
    #[cfg(not(windows))]
    let api: Result<(Modus, NichtWindows), String> =
        Err("Windows-API auf dieser Plattform nicht ausgefuehrt".into());
    let (modus, api) = match api {
        Ok(a) => a,
        Err(e) => {
            let _ = serde_json::to_writer(
                &mut datei,
                &serde_json::json!({
                    "status":"nicht_ausgefuehrt", "modus":mode, "grund":e, "api_aufrufe":[]
                }),
            );
            panic!("PROBE_QOS_NICHT_AUSGEFUEHRT: {e}");
        }
    };
    let mut wache = Wache::neu(api);
    let mut messung_gestartet = false;
    let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
        wache.vorbereiten(modus)?;
        messung_gestartet = true;
        messen();
        Ok::<(), String>(())
    }));
    let rueck = wache.rueckstellen();
    let status = if rueck.is_err() {
        "rueckstellung_unbestaetigt"
    } else if messung_gestartet {
        "ausgefuehrt"
    } else {
        "nicht_ausgefuehrt"
    };
    let protokoll = serde_json::json!({
        "schema":"hades-qos-1", "status":status, "modus":mode,
        "pid":std::process::id(), "rust_thread":format!("{:?}", std::thread::current().id()),
        "loader":"kernel32/GetModuleHandleW/GetProcAddress/GetCurrentProcess",
        "api_aufrufe":&wache.belege, "rueckstellung":&rueck,
        "vorbereitung":r.as_ref().ok(), "messung_gestartet":messung_gestartet,
        "messung_panisch":r.is_err(),
        "grenze":"Policyzustand, kein CPU-Takt-/MMCSS-/Performancebeweis"
    });
    let geschrieben = serde_json::to_writer(&mut datei, &protokoll);
    use std::io::Write;
    let gespuehlt = datei.flush();
    println!(
        "PROBE_QOS_ERGEBNIS modus={mode} status={status} pid={}",
        std::process::id()
    );
    assert!(
        geschrieben.is_ok() && gespuehlt.is_ok(),
        "PROBE_QOS_UNGUELTIG: Zustandsbeleg nicht geschrieben"
    );
    assert!(
        rueck.is_ok(),
        "PROBE_QOS_UNGUELTIG: Rueckstellung nicht bestaetigt"
    );
    match r {
        Ok(Ok(())) => {}
        Ok(Err(e)) => panic!("PROBE_QOS_NICHT_AUSGEFUEHRT: {e}"),
        Err(e) => std::panic::resume_unwind(e),
    }
}

#[cfg(not(windows))]
struct NichtWindows;
#[cfg(not(windows))]
impl Api for NichtWindows {
    fn lesen(&mut self) -> Result<Zustand, u32> {
        Err(50)
    }
    fn setzen(&mut self, _: Zustand) -> Result<(), u32> {
        Err(50)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::cell::RefCell;
    use std::rc::Rc;

    struct Modell {
        zustand: Rc<RefCell<Zustand>>,
        setzen: Rc<RefCell<Vec<Zustand>>>,
        lesefehler: bool,
        setzfehler: usize,
        ignoriert: bool,
    }
    impl Api for Modell {
        fn lesen(&mut self) -> Result<Zustand, u32> {
            if self.lesefehler {
                Err(87)
            } else {
                Ok(*self.zustand.borrow())
            }
        }
        fn setzen(&mut self, z: Zustand) -> Result<(), u32> {
            self.setzen.borrow_mut().push(z);
            if self.setzfehler > 0 {
                self.setzfehler -= 1;
                return Err(50);
            }
            if !self.ignoriert {
                *self.zustand.borrow_mut() = z;
            }
            Ok(())
        }
    }
    fn modell(vorher: Zustand) -> Wache<Modell> {
        Wache::neu(Modell {
            zustand: Rc::new(RefCell::new(vorher)),
            setzen: Rc::new(RefCell::new(Vec::new())),
            lesefehler: false,
            setzfehler: 0,
            ignoriert: false,
        })
    }

    #[test]
    fn baseline_schreibt_nie_high_erhaelt_timerbits_und_exakten_rueckweg() {
        for vorher in [
            Zustand {
                version: 1,
                control_mask: 0,
                state_mask: 0,
            },
            Zustand {
                version: 1,
                control_mask: 5,
                state_mask: 5,
            },
            Zustand {
                version: 1,
                control_mask: 5,
                state_mask: 4,
            },
        ] {
            let mut a = modell(vorher);
            a.vorbereiten(Modus::Baseline).unwrap();
            a.rueckstellen().unwrap();
            assert!(a.api.setzen.borrow().is_empty());
            let mut b = modell(vorher);
            b.vorbereiten(Modus::ProzessHigh).unwrap();
            assert_eq!(*b.api.zustand.borrow(), vorher.high());
            assert_eq!(vorher.high().control_mask & !1, vorher.control_mask & !1);
            assert_eq!(vorher.high().state_mask & !1, vorher.state_mask & !1);
            b.rueckstellen().unwrap();
            assert_eq!(*b.api.zustand.borrow(), vorher);
            assert_eq!(&*b.api.setzen.borrow(), &[vorher.high(), vorher]);
        }
    }

    #[test]
    fn lesefehler_verhindert_setzen_unwind_stellt_zurueck() {
        let vorher = Zustand {
            version: 1,
            control_mask: 0,
            state_mask: 0,
        };
        let mut a = modell(vorher);
        a.api.lesefehler = true;
        assert!(a.vorbereiten(Modus::ProzessHigh).is_err());
        assert!(a.api.setzen.borrow().is_empty());
        let b = modell(vorher);
        let zustand = Rc::clone(&b.api.zustand);
        let r = std::panic::catch_unwind(std::panic::AssertUnwindSafe(|| {
            let mut b = b;
            b.vorbereiten(Modus::ProzessHigh).unwrap();
            panic!("Modellabbruch");
        }));
        assert!(r.is_err());
        assert_eq!(*zustand.borrow(), vorher);
        assert!(modus("thread-high").is_err());
        assert!(modus("unbekannt").is_err());
        let mut unbekannt = modell(Zustand {
            version: 2,
            ..vorher
        });
        assert!(unbekannt.vorbereiten(Modus::ProzessHigh).is_err());
        assert!(unbekannt.api.setzen.borrow().is_empty());
        for z in [
            Zustand {
                control_mask: 8,
                ..vorher
            },
            Zustand {
                state_mask: 1,
                ..vorher
            },
        ] {
            let mut unbekannt = modell(z);
            assert!(unbekannt.vorbereiten(Modus::ProzessHigh).is_err());
            assert!(unbekannt.api.setzen.borrow().is_empty());
        }
    }

    #[test]
    fn setzfehler_ignorierter_zustand_und_rueckstellfehler_sind_nie_gruen() {
        let vorher = Zustand {
            version: 1,
            control_mask: 0,
            state_mask: 0,
        };
        let mut a = modell(vorher);
        a.api.setzfehler = 1;
        assert!(a.vorbereiten(Modus::ProzessHigh).is_err());
        a.rueckstellen().unwrap();
        assert_eq!(*a.api.zustand.borrow(), vorher);
        let mut b = modell(vorher);
        b.api.ignoriert = true;
        assert!(b.vorbereiten(Modus::ProzessHigh).is_err());
        b.rueckstellen().unwrap();
        let mut c = modell(vorher);
        c.vorbereiten(Modus::ProzessHigh).unwrap();
        c.api.lesefehler = true;
        assert!(c.rueckstellen().is_err());
        assert!(c.geaendert);
        c.api.lesefehler = false;
        c.rueckstellen().unwrap();
        let mut d = modell(vorher);
        d.vorbereiten(Modus::ProzessHigh).unwrap();
        d.api.setzfehler = 1;
        assert!(d.rueckstellen().is_err());
        assert!(d.geaendert);
        d.rueckstellen().unwrap();
    }

    #[test]
    fn abi_hat_drei_ulong_ohne_zusaetzliche_felder() {
        assert_eq!(std::mem::size_of::<Zustand>(), 12);
        assert_eq!(std::mem::align_of::<Zustand>(), 4);
    }
}
