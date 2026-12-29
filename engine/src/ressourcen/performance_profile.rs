//! Maschinenabhaengige Steuerpfad-Budgets.

use std::sync::OnceLock;

use serde::Serialize;

use super::Grenzen;

const GIB: u64 = 1024 * 1024 * 1024;

/// Erkannte Hardware und die daraus abgeleiteten Grenzen. Kein Lastmesswert:
/// `kalibriert_b` bleibt im Haushalt ausdruecklich false.
#[derive(Clone, Copy, Debug, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct PerformanceProfile {
    #[serde(rename = "logischeThreads")]
    pub logical_threads: Option<usize>,
    #[serde(rename = "arbeitsspeicherBytes")]
    pub physical_memory_bytes: Option<u64>,
    #[serde(rename = "speicherStufe")]
    pub memory_tier: u16,
    #[serde(rename = "cpuEinheiten")]
    pub cpu_units: u16,
    #[serde(rename = "ioEinheiten")]
    pub io_units: u16,
    #[serde(rename = "bytesGesamt")]
    pub total_bytes: u64,
    #[serde(rename = "bytesJeJob")]
    pub per_job_bytes: u64,
    #[serde(rename = "cacheBytes")]
    pub cache_bytes: u64,
    #[serde(rename = "cacheEintraege")]
    pub cache_entries: usize,
    #[serde(rename = "analyseLaufend")]
    pub analysis_workers: usize,
    #[serde(rename = "exportLaufend")]
    pub export_workers: usize,
    #[serde(rename = "sichtbareWelleLaufend")]
    pub waveform_workers: usize,
    #[serde(rename = "hoerbaresVorladenLaufend")]
    pub preload_workers: usize,
}

impl PerformanceProfile {
    /// Reine, deterministische Ableitung. Ab 15/30/60 GiB nutzbarem RAM
    /// gelten Stufen 2/3/4: etwas Reserve gegenueber 16/32/64 GiB installiert.
    /// Ohne beide Hardwareangaben bleibt das Referenzprofil bestehen.
    fn from_hardware(threads: Option<usize>, memory_bytes: Option<u64>) -> Self {
        let threads = threads.filter(|n| *n > 0);
        let memory_bytes = memory_bytes.filter(|n| *n > 0);
        let memory_tier = match threads.zip(memory_bytes) {
            Some((_, bytes)) if bytes >= 60 * GIB => 4,
            Some((_, bytes)) if bytes >= 30 * GIB => 3,
            Some((_, bytes)) if bytes >= 15 * GIB => 2,
            _ => 1,
        };
        // Hoechstens die Haelfte der logischen Threads fuer Steuerarbeit, hoechstens 16
        // Einheiten.
        let cpu_units = (threads.unwrap_or(0) / 2).clamp(4, usize::from(4 * memory_tier)) as u16;
        let parallel = usize::from(memory_tier.min(cpu_units / 2 - 1));
        let baseline = Grenzen::speicherschonend();
        Self {
            logical_threads: threads,
            physical_memory_bytes: memory_bytes,
            memory_tier,
            cpu_units,
            io_units: cpu_units.min(8),
            total_bytes: baseline.bytes_gesamt * u64::from(memory_tier),
            per_job_bytes: baseline.bytes_je_job * u64::from(memory_tier),
            cache_bytes: baseline.cache_bytes * u64::from(memory_tier),
            cache_entries: baseline.cache_eintraege * usize::from(memory_tier),
            analysis_workers: parallel,
            export_workers: parallel,
            waveform_workers: parallel,
            // Die statische PCM-Zusicherung bleibt gueltig: vier Liveworker.
            preload_workers: baseline.klassen.hoerbares_vorladen.laufend,
        }
    }

    pub fn limits(self) -> Grenzen {
        let mut limits = Grenzen::speicherschonend();
        limits.cpu_einheiten = self.cpu_units;
        limits.io_einheiten = self.io_units;
        limits.bytes_gesamt = self.total_bytes;
        limits.bytes_je_job = self.per_job_bytes;
        limits.cache_bytes = self.cache_bytes;
        limits.cache_eintraege = self.cache_entries;
        limits.klassen.analyse.laufend = self.analysis_workers;
        limits.klassen.analyse.offen *= self.analysis_workers;
        limits.klassen.export.laufend = self.export_workers;
        limits.klassen.export.offen *= self.export_workers;
        limits.klassen.sichtbare_welle.laufend = self.waveform_workers;
        limits.klassen.sichtbare_welle.offen *= self.waveform_workers;
        limits
    }
}

/// Dieselbe unveraenderliche Ableitung fuer AppState, /laufzeit und Status.
pub fn current() -> &'static PerformanceProfile {
    static PROFILE: OnceLock<PerformanceProfile> = OnceLock::new();
    PROFILE.get_or_init(|| {
        PerformanceProfile::from_hardware(
            std::thread::available_parallelism().ok().map(usize::from),
            physical_memory(),
        )
    })
}

#[cfg(windows)]
fn physical_memory() -> Option<u64> {
    use windows::Win32::System::SystemInformation::{GlobalMemoryStatusEx, MEMORYSTATUSEX};

    let mut status = MEMORYSTATUSEX {
        dwLength: std::mem::size_of::<MEMORYSTATUSEX>() as u32,
        ..Default::default()
    };
    // SAFETY: gueltiger exklusiver Zeiger auf die vollstaendig initialisierte
    // Struktur mit der von Win32 verlangten Laenge; nur beim Profilstart.
    unsafe { GlobalMemoryStatusEx(&mut status) }.ok()?;
    Some(status.ullTotalPhys).filter(|bytes| *bytes > 0)
}

#[cfg(target_os = "macos")]
fn physical_memory() -> Option<u64> {
    let mut bytes = 0_u64;
    let mut laenge = std::mem::size_of::<u64>();
    // SAFETY: Der Name endet mit einer Null; Zeiger und Länge beschreiben dieselbe Zahl, und geschrieben wird nur in sie.
    let ende = unsafe {
        libc::sysctlbyname(
            c"hw.memsize".as_ptr(),
            (&raw mut bytes).cast(),
            &raw mut laenge,
            std::ptr::null_mut(),
            0,
        )
    };
    (ende == 0 && laenge == std::mem::size_of::<u64>() && bytes > 0).then_some(bytes)
}

#[cfg(target_os = "linux")]
fn physical_memory() -> Option<u64> {
    speicher_aus_meminfo(&std::fs::read_to_string("/proc/meminfo").ok()?)
}

#[cfg(not(any(windows, target_os = "macos", target_os = "linux")))]
fn physical_memory() -> Option<u64> {
    None
}

/// `MemTotal:       16307024 kB` aus `/proc/meminfo`.
#[cfg(any(test, target_os = "linux"))]
fn speicher_aus_meminfo(text: &str) -> Option<u64> {
    text.lines()
        .find_map(|z| z.strip_prefix("MemTotal:"))?
        .trim()
        .strip_suffix("kB")?
        .trim_end()
        .parse::<u64>()
        .ok()?
        .checked_mul(1024)
        .filter(|b| *b > 0)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::ressourcen::{Bedarf, Haushalt, Jobklasse, Startentscheidung};

    fn profile(threads: usize, gib: u64) -> PerformanceProfile {
        PerformanceProfile::from_hardware(Some(threads), Some(gib * GIB))
    }

    #[test]
    fn der_arbeitsspeicher_von_linux_steht_in_meminfo() {
        let text = "MemTotal:       16307024 kB\nMemFree:          812344 kB\n";
        assert_eq!(speicher_aus_meminfo(text), Some(16_307_024 * 1024));
        for ohne in [
            "",
            "MemFree: 1 kB",
            "MemTotal: 0 kB",
            "MemTotal: viel kB",
            "MemTotal: 5",
        ] {
            assert_eq!(speicher_aus_meminfo(ohne), None, "{ohne}");
        }
    }

    #[test]
    fn small_machine_preserves_reference_limits() {
        let baseline = Grenzen::speicherschonend();
        let limits = profile(16, 14).limits();
        assert_eq!((limits.cpu_einheiten, limits.io_einheiten), (4, 4));
        assert_eq!(limits.bytes_gesamt, baseline.bytes_gesamt);
        assert_eq!(limits.bytes_je_job, baseline.bytes_je_job);
        assert_eq!(limits.cache_bytes, baseline.cache_bytes);
        assert_eq!(limits.cache_eintraege, baseline.cache_eintraege);
        assert_eq!(limits.klassen, baseline.klassen);
        assert_eq!(limits.offene_jobs, baseline.offene_jobs);
        assert_eq!(limits.offene_verbraucher, baseline.offene_verbraucher);
        assert_eq!(limits.gemerkte_absichten, baseline.gemerkte_absichten);
        assert!(!limits.kalibriert_b);
    }

    #[test]
    fn desktop_and_large_machine_scale() {
        for (threads, memory_bytes, cpu, io, tier, parallel) in
            [(12, 16, 6, 6, 2, 2), (32, 64, 16, 8, 4, 4)]
        {
            let p = profile(threads, memory_bytes);
            let g = p.limits();
            assert_eq!((g.cpu_einheiten, g.io_einheiten), (cpu, io));
            assert_eq!(p.memory_tier, tier);
            assert_eq!(g.bytes_gesamt, 512 * 1024 * 1024 * u64::from(tier));
            assert_eq!(g.bytes_je_job, 192 * 1024 * 1024 * u64::from(tier));
            assert_eq!(g.cache_bytes, 256 * 1024 * 1024 * u64::from(tier));
            assert_eq!(g.klassen.analyse.laufend, parallel);
            assert_eq!(g.klassen.export.laufend, parallel);
            assert_eq!(g.klassen.sichtbare_welle.laufend, parallel);
            assert!(g.pruefen().is_ok());
        }
    }

    #[test]
    fn bounds_and_missing_detection_stay_conservative() {
        for (threads, memory_bytes) in [
            (None, None),
            (Some(128), None),
            (None, Some(64 * GIB)),
            (Some(0), Some(64 * GIB)),
            (Some(128), Some(0)),
            (Some(1), Some(GIB)),
        ] {
            let p = PerformanceProfile::from_hardware(threads, memory_bytes);
            assert_eq!((p.cpu_units, p.io_units), (4, 4));
            assert_eq!(p.memory_tier, 1);
            assert_eq!((p.analysis_workers, p.export_workers), (1, 1));
        }
        let p = PerformanceProfile::from_hardware(Some(usize::MAX), Some(u64::MAX));
        assert_eq!((p.cpu_units, p.io_units), (16, 8));
        assert_eq!(p.total_bytes, 2 * GIB);
        assert_eq!(p.per_job_bytes, 768 * 1024 * 1024);
        assert_eq!(p.cache_bytes, GIB);
        assert_eq!(p.cache_entries, 512);
        assert!(p.limits().pruefen().is_ok());
        assert_eq!(
            profile(4, 64).analysis_workers,
            1,
            "wenig CPU begrenzt Jobs"
        );
        assert_eq!(profile(128, 14).cpu_units, 4, "wenig RAM begrenzt Jobs");
    }

    #[test]
    fn memory_thresholds_and_live_reserve() {
        for (bytes, tier) in [
            (15 * GIB - 1, 1),
            (15 * GIB, 2),
            (30 * GIB - 1, 2),
            (30 * GIB, 3),
            (60 * GIB - 1, 3),
            (60 * GIB, 4),
        ] {
            let p = PerformanceProfile::from_hardware(Some(32), Some(bytes));
            assert_eq!(p.memory_tier, tier);
            let g = p.limits();
            assert_eq!((g.reserve_cpu_live, g.reserve_io_live), (1, 1));
            assert_eq!(g.reserve_bytes_live, 64 * 1024 * 1024);
            assert_eq!(g.klassen.hoerbares_vorladen.laufend, 4);
            assert!(!g.kalibriert_b);
            assert!(g.pruefen().is_ok());
        }
    }

    #[test]
    fn report_contains_hardware_and_effective_limits() {
        let profile_value = profile(12, 16);
        let value = serde_json::to_value(profile_value).unwrap();
        assert_eq!(value["logischeThreads"], 12);
        assert_eq!(value["arbeitsspeicherBytes"], 16 * GIB);
        assert_eq!(value["speicherStufe"], 2);
        assert_eq!(value["cpuEinheiten"], profile_value.limits().cpu_einheiten);
        assert_eq!(value["bytesGesamt"], profile_value.limits().bytes_gesamt);
        assert_eq!(value["analyseLaufend"], 2);
        let unknown = serde_json::to_value(PerformanceProfile::from_hardware(None, None)).unwrap();
        assert!(unknown["logischeThreads"].is_null());
        assert!(unknown["arbeitsspeicherBytes"].is_null());
    }

    #[test]
    fn scheduler_starts_additional_analyses_and_exports() {
        for job_class in [Jobklasse::Analyse, Jobklasse::Export] {
            for (threads, memory_bytes, parallel) in [(16, 14, 1), (12, 16, 2), (32, 64, 4)] {
                let scheduler = Haushalt::neu(profile(threads, memory_bytes).limits()).unwrap();
                let mut permits = Vec::new();
                for _ in 0..=parallel {
                    scheduler
                        .anmelden(Bedarf {
                            klasse: job_class,
                            cpu_einheiten: 1,
                            io_einheiten: 1,
                            bytes_spitze: 96 * 1024 * 1024,
                            bytes_ergebnis_max: 0,
                            ergebnis: None,
                            absicht: None,
                        })
                        .unwrap();
                }
                for _ in 0..parallel {
                    match scheduler.naechster() {
                        Startentscheidung::Gestartet(permit) => permits.push(permit),
                        _ => panic!("Profil muss zusaetzliche Jobs starten"),
                    }
                }
                assert!(matches!(
                    scheduler.naechster(),
                    Startentscheidung::Blockiert
                ));
                drop(permits);
            }
        }
    }
}
