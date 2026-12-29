//! Die Systemlage zu einer Aussetzerzeile.
//!
//! Ohne diese Zahlen sucht man den Grund in der Engine. Gelesen wird nur im Steuer-Faden des Wachhunds,
//! nie im Callback: je Wachrunde
//!
//! zwei Aufrufe ohne Allokation, der Schnappschuss der Prozesse nur für eine Zeile und höchstens alle
//! [`PROZESSE_ABSTAND`].

use std::fmt;
use std::time::{Duration, Instant};

use super::ausgang::vorrat::VORSORGE_PERIODEN;

/// So oft wird höchstens gezählt, wie viele Engines laufen. Der Schnappschuss geht über alle Prozesse des Rechners
/// und kostet Millisekunden; bei einer Serie von Xruns stünde er sonst viermal je Sekunde an.
const PROZESSE_ABSTAND: Duration = Duration::from_secs(10);

/// Die Programmnamen, die als „Engine“ zählen: aus dem Bau und aus dem Paket zum Herunterladen.
const ENGINE_PROGRAMME: [&str; 2] = ["hades-engine.exe", "DJ HADES.exe"];

const MIB: u64 = 1024 * 1024;

/// Ab dieser Auslastung aller Kerne legt der Ausgang vorsorglich Vorrat an.
const VORSORGE_AB_PROZENT: u32 = 70;

/// `None`: nicht lesbar.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub(super) struct Systemlage {
    /// Hängt der Rechner am Netz?
    pub netz: Option<bool>,
    pub akku_prozent: Option<u8>,
    pub energiesparen: Option<bool>,
    pub speicher_frei_mib: Option<u64>,
    pub speicherlast_prozent: Option<u32>,
    /// Auslastung aller Kerne zusammen in der letzten Wachrunde.
    pub rechnerlast_prozent: Option<u32>,
    pub arbeitssatz_mib: Option<u64>,
    pub arbeitssatz_spitze_mib: Option<u64>,
    /// Seitenfehler der Engine in der letzten Wachrunde. Windows zählt weiche und harte zusammen.
    pub seitenfehler: Option<u32>,
    pub engines: Option<u32>,
}

/// Eine Zahl oder „?“.
struct Zahl<T>(Option<T>);

impl<T: fmt::Display> fmt::Display for Zahl<T> {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match &self.0 {
            Some(wert) => wert.fmt(f),
            None => f.write_str("?"),
        }
    }
}

impl fmt::Display for Systemlage {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        let strom = match self.netz {
            Some(true) => "Netz",
            Some(false) => "Akku",
            None => "Strom ?",
        };
        let sparen = match self.energiesparen {
            Some(true) => "an",
            Some(false) => "aus",
            None => "?",
        };
        write!(
            f,
            "{strom} {} %, Energiesparen {sparen}, Speicher frei {} MiB ({} % belegt), Rechner {} % ausgelastet, \
             Arbeitssatz {} von höchstens {} MiB, {} Seitenfehler, {} Engine-Prozesse",
            Zahl(self.akku_prozent),
            Zahl(self.speicher_frei_mib),
            Zahl(self.speicherlast_prozent),
            Zahl(self.rechnerlast_prozent),
            Zahl(self.arbeitssatz_mib),
            Zahl(self.arbeitssatz_spitze_mib),
            Zahl(self.seitenfehler),
            Zahl(self.engines),
        )
    }
}

/// Zählerstände, von denen nur der Zuwachs je Runde etwas sagt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Zaehler {
    seitenfehler: u32,
    arbeitssatz: u64,
    arbeitssatz_spitze: u64,
}

/// Belegte und gesamte Rechenzeit aller Kerne in 100-ns-Schritten.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Rechenzeit {
    belegt: u64,
    gesamt: u64,
}

/// Auslastung zwischen zwei Ständen.
fn auslastung(vorher: Rechenzeit, jetzt: Rechenzeit) -> Option<u32> {
    let gesamt = jetzt.gesamt.checked_sub(vorher.gesamt)?;
    let belegt = jetzt.belegt.checked_sub(vorher.belegt)?;
    if gesamt == 0 {
        return None;
    }
    u32::try_from((belegt.min(gesamt) * 100 + gesamt / 2) / gesamt).ok()
}

/// Führt die Zählerstände des Wachhunds von Runde zu Runde.
#[derive(Debug, Default)]
pub(super) struct Lagebeobachter {
    zaehler: Option<Zaehler>,
    rechenzeit: Option<Rechenzeit>,
    seitenfehler: Option<u32>,
    last_prozent: Option<u32>,
    engines: Option<(Instant, Option<u32>)>,
}

impl Lagebeobachter {
    /// Einmal je Wachrunde.
    pub(super) fn runde(&mut self) {
        self.uebernimm(system::zaehler(), system::rechenzeit());
    }

    fn uebernimm(&mut self, zaehler: Option<Zaehler>, rechenzeit: Option<Rechenzeit>) {
        self.seitenfehler = self
            .zaehler
            .zip(zaehler)
            // Der Zähler ist ein DWORD und läuft über.
            .map(|(vorher, jetzt)| jetzt.seitenfehler.wrapping_sub(vorher.seitenfehler));
        self.last_prozent = self
            .rechenzeit
            .zip(rechenzeit)
            .and_then(|(vorher, jetzt)| auslastung(vorher, jetzt));
        self.zaehler = zaehler;
        self.rechenzeit = rechenzeit;
    }

    /// Womit der Tonausgang rechnen soll, bevor etwas fehlt: In Perioden, 0 bei einem ruhigen Rechner.
    pub(super) fn vorsorge(&self) -> u32 {
        match self.last_prozent {
            Some(p) if p >= VORSORGE_AB_PROZENT => VORSORGE_PERIODEN,
            _ => 0,
        }
    }

    /// Die Lage für eine Zeile. Nur rufen, wenn wirklich eine geschrieben wird.
    pub(super) fn lage(&mut self, jetzt: Instant) -> Systemlage {
        let engines = match self.engines {
            Some((wann, zahl)) if jetzt.duration_since(wann) < PROZESSE_ABSTAND => zahl,
            _ => {
                let zahl = system::prozesse(&ENGINE_PROGRAMME);
                self.engines = Some((jetzt, zahl));
                zahl
            }
        };
        let (netz, akku_prozent, energiesparen) = system::strom();
        let (speicher_frei, speicherlast_prozent) = system::speicher();
        Systemlage {
            netz,
            akku_prozent,
            energiesparen,
            speicher_frei_mib: speicher_frei.map(|b| b / MIB),
            speicherlast_prozent,
            rechnerlast_prozent: self.last_prozent,
            arbeitssatz_mib: self.zaehler.map(|z| z.arbeitssatz / MIB),
            arbeitssatz_spitze_mib: self.zaehler.map(|z| z.arbeitssatz_spitze / MIB),
            seitenfehler: self.seitenfehler,
            engines,
        }
    }
}

#[cfg(windows)]
mod system {
    use super::{Rechenzeit, Zaehler};
    use windows::Win32::Foundation::{CloseHandle, FILETIME};
    use windows::Win32::System::Diagnostics::ToolHelp::{
        CreateToolhelp32Snapshot, PROCESSENTRY32W, Process32FirstW, Process32NextW,
        TH32CS_SNAPPROCESS,
    };
    use windows::Win32::System::Power::{GetSystemPowerStatus, SYSTEM_POWER_STATUS};
    use windows::Win32::System::ProcessStatus::{K32GetProcessMemoryInfo, PROCESS_MEMORY_COUNTERS};
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};
    use windows::Win32::System::Threading::{GetCurrentProcess, GetSystemTimes};

    /// Seitenfehler und Arbeitssatz dieses Prozesses.
    pub(super) fn zaehler() -> Option<Zaehler> {
        let mut z = PROCESS_MEMORY_COUNTERS {
            cb: size_of::<PROCESS_MEMORY_COUNTERS>() as u32,
            ..Default::default()
        };
        // SAFETY: Pseudohandle des eigenen Prozesses, gültiger Zeiger auf eine Struktur der genannten Länge.
        let gelesen = unsafe { K32GetProcessMemoryInfo(GetCurrentProcess(), &mut z, z.cb) };
        gelesen.as_bool().then_some(Zaehler {
            seitenfehler: z.PageFaultCount,
            arbeitssatz: z.WorkingSetSize as u64,
            arbeitssatz_spitze: z.PeakWorkingSetSize as u64,
        })
    }

    /// Rechenzeit aller Kerne. Windows zählt den Leerlauf in der Kernelzeit mit.
    pub(super) fn rechenzeit() -> Option<Rechenzeit> {
        let (mut leer, mut kernel, mut nutzer) = (
            FILETIME::default(),
            FILETIME::default(),
            FILETIME::default(),
        );
        // SAFETY: drei gültige, exklusive Zeiger auf lebende Strukturen.
        unsafe { GetSystemTimes(Some(&mut leer), Some(&mut kernel), Some(&mut nutzer)) }.ok()?;
        let zahl = |t: FILETIME| (u64::from(t.dwHighDateTime) << 32) | u64::from(t.dwLowDateTime);
        let gesamt = zahl(kernel).checked_add(zahl(nutzer))?;
        Some(Rechenzeit {
            belegt: gesamt.checked_sub(zahl(leer))?,
            gesamt,
        })
    }

    /// Netz, Akkustand und Energiesparen. 255 heisst in dieser Struktur „unbekannt“.
    pub(super) fn strom() -> (Option<bool>, Option<u8>, Option<bool>) {
        let mut s = SYSTEM_POWER_STATUS::default();
        // SAFETY: gültiger, exklusiver Zeiger auf eine lebende Struktur.
        if unsafe { GetSystemPowerStatus(&mut s) }.is_err() {
            return (None, None, None);
        }
        (
            match s.ACLineStatus {
                0 => Some(false),
                1 => Some(true),
                _ => None,
            },
            (s.BatteryLifePercent <= 100).then_some(s.BatteryLifePercent),
            match s.SystemStatusFlag {
                0 => Some(false),
                1 => Some(true),
                _ => None,
            },
        )
    }

    /// Freier physischer Speicher in Byte und seine Belegung in Prozent.
    pub(super) fn speicher() -> (Option<u64>, Option<u32>) {
        let mut s = MEMORYSTATUSEX {
            dwLength: size_of::<MEMORYSTATUSEX>() as u32,
            ..Default::default()
        };
        // SAFETY: gültiger, exklusiver Zeiger auf eine Struktur mit der verlangten Länge.
        match unsafe { GlobalMemoryStatusEx(&mut s) } {
            Ok(()) => (Some(s.ullAvailPhys), Some(s.dwMemoryLoad)),
            Err(_) => (None, None),
        }
    }

    pub(super) fn prozesse(programme: &[&str]) -> Option<u32> {
        // SAFETY: ein Schnappschuss ohne Zeiger; das Handle schliesst der Wächter unten.
        let schnappschuss = unsafe { CreateToolhelp32Snapshot(TH32CS_SNAPPROCESS, 0) }.ok()?;
        let mut eintrag = PROCESSENTRY32W {
            dwSize: size_of::<PROCESSENTRY32W>() as u32,
            ..Default::default()
        };
        let mut zahl = 0u32;
        // SAFETY: lebendes Handle und ein gültiger Zeiger auf einen Eintrag mit gesetzter Länge.
        let mut weiter = unsafe { Process32FirstW(schnappschuss, &mut eintrag) }.is_ok();
        let gelesen = weiter;
        while weiter {
            let name = &eintrag.szExeFile;
            let ende = name.iter().position(|&z| z == 0).unwrap_or(name.len());
            let name = String::from_utf16_lossy(&name[..ende]);
            zahl += u32::from(programme.iter().any(|p| p.eq_ignore_ascii_case(&name)));
            // SAFETY: wie oben.
            weiter = unsafe { Process32NextW(schnappschuss, &mut eintrag) }.is_ok();
        }
        // SAFETY: das eigene Handle, genau einmal geschlossen.
        let _ = unsafe { CloseHandle(schnappschuss) };
        gelesen.then_some(zahl)
    }
}

#[cfg(not(windows))]
mod system {
    use super::{Rechenzeit, Zaehler};

    pub(super) fn zaehler() -> Option<Zaehler> {
        None
    }
    pub(super) fn rechenzeit() -> Option<Rechenzeit> {
        None
    }
    pub(super) fn strom() -> (Option<bool>, Option<u8>, Option<bool>) {
        (None, None, None)
    }
    pub(super) fn speicher() -> (Option<u64>, Option<u32>) {
        (None, None)
    }
    pub(super) fn prozesse(_programme: &[&str]) -> Option<u32> {
        None
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn zaehler(seitenfehler: u32, arbeitssatz_mib: u64) -> Option<Zaehler> {
        Some(Zaehler {
            seitenfehler,
            arbeitssatz: arbeitssatz_mib * MIB,
            arbeitssatz_spitze: 900 * MIB,
        })
    }

    #[test]
    fn vorsorge_erst_wenn_der_rechner_schuftet() {
        let mit = |last_prozent| Lagebeobachter {
            last_prozent,
            ..Lagebeobachter::default()
        };
        assert_eq!(mit(None).vorsorge(), 0, "nicht lesbar ist kein Alarm");
        assert_eq!(mit(Some(69)).vorsorge(), 0);
        assert_eq!(mit(Some(70)).vorsorge(), VORSORGE_PERIODEN);
        assert_eq!(mit(Some(100)).vorsorge(), VORSORGE_PERIODEN);
    }

    #[test]
    fn die_zeile_nennt_alles_und_unbekanntes_als_fragezeichen() {
        let lage = Systemlage {
            netz: Some(false),
            akku_prozent: Some(43),
            energiesparen: Some(true),
            speicher_frei_mib: Some(812),
            speicherlast_prozent: Some(94),
            rechnerlast_prozent: Some(88),
            arbeitssatz_mib: Some(214),
            arbeitssatz_spitze_mib: Some(1180),
            seitenfehler: Some(5321),
            engines: Some(3),
        };
        assert_eq!(
            lage.to_string(),
            "Akku 43 %, Energiesparen an, Speicher frei 812 MiB (94 % belegt), Rechner 88 % ausgelastet, \
             Arbeitssatz 214 von höchstens 1180 MiB, 5321 Seitenfehler, 3 Engine-Prozesse"
        );
        // Kontrolle: Nichts gelesen ist nicht „null“.
        let leer = Systemlage::default().to_string();
        assert!(!leer.contains('0'), "{leer}");
        assert_eq!(leer.matches('?').count(), 10, "{leer}");
    }

    #[test]
    fn gezaehlt_wird_der_zuwachs_der_runde() {
        let mut b = Lagebeobachter::default();
        let zeit = |belegt, gesamt| Some(Rechenzeit { belegt, gesamt });
        b.uebernimm(zaehler(u32::MAX - 10, 500), zeit(1_000, 4_000));
        assert_eq!(
            (b.seitenfehler, b.last_prozent),
            (None, None),
            "Die erste Runde hat keinen Vergleich"
        );
        // Der Zähler läuft als DWORD über.
        b.uebernimm(zaehler(39, 320), zeit(4_000, 8_000));
        assert_eq!((b.seitenfehler, b.last_prozent), (Some(50), Some(75)));
        // Kontrolle: eine Runde ohne Lesewert hinterlässt keinen alten Zuwachs.
        b.uebernimm(None, None);
        assert_eq!((b.seitenfehler, b.last_prozent), (None, None));
        assert_eq!(
            auslastung(
                Rechenzeit {
                    belegt: 5,
                    gesamt: 9
                },
                Rechenzeit {
                    belegt: 5,
                    gesamt: 9
                }
            ),
            None
        );
    }

    #[test]
    #[cfg(windows)]
    fn windows_liefert_jede_zahl() {
        let mut b = Lagebeobachter::default();
        b.runde();
        // 16 MiB frisch anlegen und jede Seite berühren: 4096 Seitenfehler gehören in diese Runde.
        let feld = std::hint::black_box(vec![1u8; 16 * MIB as usize]);
        std::thread::sleep(Duration::from_millis(60));
        b.runde();
        let lage = b.lage(Instant::now());
        assert!(lage.seitenfehler.is_some_and(|n| n >= 4_000), "{lage}");
        assert!(lage.arbeitssatz_mib.is_some_and(|m| m >= 16), "{lage}");
        assert!(
            lage.arbeitssatz_spitze_mib >= lage.arbeitssatz_mib,
            "{lage}"
        );
        assert!(lage.speicher_frei_mib.is_some_and(|m| m > 0), "{lage}");
        assert!(
            lage.speicherlast_prozent
                .is_some_and(|p| (1..=100).contains(&p)),
            "{lage}"
        );
        assert!(lage.rechnerlast_prozent.is_some_and(|p| p <= 100), "{lage}");
        assert!(lage.engines.is_some(), "{lage}");
        drop(feld);

        // Der Zähler der Prozesse findet das eigene Programm und keines, das es nicht gibt.
        let ich = std::env::current_exe().unwrap();
        let ich = ich.file_name().unwrap().to_string_lossy().to_uppercase();
        assert!(system::prozesse(&[&ich]).is_some_and(|n| n >= 1), "{ich}");
        assert_eq!(system::prozesse(&["gibt-es-nicht-hades.exe"]), Some(0));
    }

    /// Die Zahl der Engines wird gemerkt, nicht je Zeile neu gelesen.
    #[test]
    fn der_schnappschuss_wird_gemerkt() {
        let beginn = Instant::now();
        let mut b = Lagebeobachter {
            engines: Some((beginn, Some(77))),
            ..Default::default()
        };
        assert_eq!(b.lage(beginn + PROZESSE_ABSTAND / 2).engines, Some(77));
        assert_ne!(b.lage(beginn + PROZESSE_ABSTAND).engines, Some(77));
    }

    /// Die Regel „nie im Callback“ am Quelltext: Dort kommt das Modul nicht vor, im Wachhund schon.
    #[test]
    fn gelesen_wird_nur_im_wachhund() {
        for (name, text) in [
            ("callback.rs", include_str!("callback.rs")),
            ("engine.rs", include_str!("engine.rs")),
            ("sequenzer/mod.rs", include_str!("sequenzer/mod.rs")),
        ] {
            assert!(
                !text.contains("systemlage") && !text.contains("Lagebeobachter"),
                "{name} liest die Systemlage"
            );
        }
        let wachhund = include_str!("mod.rs")
            .split_once("fn wachhund(")
            .expect("Der Wachhund steht in mod.rs")
            .1;
        assert!(wachhund.contains("lagebeobachter.runde()"));
    }

    /// Welcher Rang trägt einen Tonfaden? Er weckt sich alle 10 ms und rechnet eine feste Arbeit, die seine Periode fast füllt,
    /// einmal in Ruhe und einmal neben so vielen Rechenfäden, wie der Rechner Kerne hat: unter den beiden Aufgaben des
    /// Multimediadienstes und im höchsten gewöhnlichen Rang. Nimmt der Dienst ihm den Rang, dauert dieselbe Arbeit länger.
    #[test]
    #[cfg(windows)]
    #[ignore = "Messung, rund 30 s Rechenlast; von Hand mit HADES_MESS_LOG"]
    fn messung_rang_des_tonfadens() {
        use std::io::Write as _;
        use std::sync::atomic::{AtomicBool, Ordering};
        use windows::Win32::System::Threading::{
            AvRevertMmThreadCharacteristics, AvSetMmThreadCharacteristicsW, GetCurrentThread,
            SetThreadPriority, THREAD_PRIORITY_TIME_CRITICAL,
        };
        use windows::core::{PCWSTR, w};

        fn arbeit(schritte: u32) -> f32 {
            let mut y = 0.3f32;
            for i in 0..schritte {
                y = std::hint::black_box(y * 0.999_9 + (i as f32) * 1.0e-9);
            }
            y
        }
        // Der schnellste von vielen Läufen ist der ungestörte.
        let je_probe = (0..200)
            .map(|_| {
                let beginn = Instant::now();
                std::hint::black_box(arbeit(20_000));
                beginn.elapsed().as_secs_f64()
            })
            .fold(f64::MAX, f64::min);
        let schritte = (20_000.0 * 0.009_5 / je_probe) as u32;

        // `None`: der höchste gewöhnliche Rang. Der Faden endet danach, zurückzugeben ist nichts.
        let lauf = |aufgabe: Option<PCWSTR>| {
            let mut index = 0u32;
            let griff = match aufgabe {
                // SAFETY: nullterminierter Name und gültiger Zeiger; zurückgegeben wird unten auf demselben Faden.
                Some(name) => {
                    Some(unsafe { AvSetMmThreadCharacteristicsW(name, &mut index) }.unwrap())
                }
                None => {
                    // SAFETY: Pseudohandle des eigenen Fadens.
                    unsafe { SetThreadPriority(GetCurrentThread(), THREAD_PRIORITY_TIME_CRITICAL) }
                        .unwrap();
                    None
                }
            };
            let (mut spaet, mut dauer) = (Vec::with_capacity(400), Vec::with_capacity(400));
            let mut geplant = Instant::now() + Duration::from_millis(20);
            for _ in 0..400 {
                std::thread::sleep(geplant.saturating_duration_since(Instant::now()));
                let beginn = Instant::now();
                std::hint::black_box(arbeit(schritte));
                spaet.push(beginn.duration_since(geplant).as_secs_f64() * 1e3);
                dauer.push(beginn.elapsed().as_secs_f64() * 1e3);
                geplant = (geplant + Duration::from_millis(10)).max(Instant::now());
            }
            if let Some(griff) = griff {
                // SAFETY: der Griff von oben, genau einmal.
                unsafe { AvRevertMmThreadCharacteristics(griff) }.unwrap();
            }
            spaet.sort_by(f64::total_cmp);
            dauer.sort_by(f64::total_cmp);
            (spaet, dauer)
        };

        let kerne = std::thread::available_parallelism().map_or(4, usize::from);
        let mut zeilen = String::new();
        for last in [0usize, kerne] {
            let halt = AtomicBool::new(false);
            std::thread::scope(|s| {
                for _ in 0..last {
                    s.spawn(|| {
                        while !halt.load(Ordering::Relaxed) {
                            std::hint::black_box(arbeit(20_000));
                        }
                    });
                }
                for (name, dienst) in [
                    ("Dienst Audio", Some(true)),
                    ("Dienst Pro Audio", Some(false)),
                    ("höchster Rang", None),
                ] {
                    let aufgabe = move || {
                        dienst.map(|audio| if audio { w!("Audio") } else { w!("Pro Audio") })
                    };
                    let (spaet, dauer) = s.spawn(move || lauf(aufgabe())).join().unwrap();
                    let punkt = |v: &[f64], p: f64| v[((v.len() - 1) as f64 * p) as usize];
                    zeilen.push_str(&format!(
                        "rang last={last:2} {name:16} spaet p99 {:.3} max {:.3} ms, dauer p50 {:.3} p99 {:.3} max {:.3} ms\n",
                        punkt(&spaet, 0.99),
                        punkt(&spaet, 1.0),
                        punkt(&dauer, 0.5),
                        punkt(&dauer, 0.99),
                        punkt(&dauer, 1.0),
                    ));
                }
                halt.store(true, Ordering::Relaxed);
            });
        }
        eprint!("{zeilen}");
        if let Ok(pfad) = std::env::var("HADES_MESS_LOG") {
            std::fs::OpenOptions::new()
                .create(true)
                .append(true)
                .open(pfad)
                .unwrap()
                .write_all(zeilen.as_bytes())
                .unwrap();
        }
    }
}
