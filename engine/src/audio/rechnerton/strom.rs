//! Der Strom, in dem Windows den Ton der anderen Programme herausgibt. Nur Windows.
//!
//! Er gehört keinem Gerät. Zu ihm führt allein `ActivateAudioInterfaceAsync`: Man nennt einen Prozess, und Windows sammelt
//! alles außer dem, was er und seine Kinder spielen. Sein Format nennt der Strom nicht, man gibt es vor.

use std::ffi::c_void;
use std::mem::ManuallyDrop;
use std::sync::atomic::{AtomicU32, Ordering};
use std::sync::{Arc, mpsc};

use windows::Win32::Foundation::{E_NOINTERFACE, E_POINTER, RPC_E_CHANGED_MODE, S_OK, WAIT_FAILED};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR, AUDCLNT_E_SERVICE_NOT_RUNNING,
    AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK, AUDCLNT_STREAMFLAGS_LOOPBACK,
    AUDIOCLIENT_ACTIVATION_PARAMS, AUDIOCLIENT_ACTIVATION_PARAMS_0,
    AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK, AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS,
    ActivateAudioInterfaceAsync, IActivateAudioInterfaceCompletionHandler,
    IActivateAudioInterfaceCompletionHandler_Vtbl, IAudioCaptureClient, IAudioClient,
    PROCESS_LOOPBACK_MODE, PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE,
    VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK, WAVEFORMATEX,
};
use windows::Win32::System::Com::StructuredStorage::{
    PROPVARIANT, PROPVARIANT_0, PROPVARIANT_0_0, PROPVARIANT_0_0_0,
};
use windows::Win32::System::Com::{
    APTTYPE, APTTYPE_MAINSTA, APTTYPE_STA, BLOB, CoGetApartmentType,
};
use windows::Win32::System::Threading::{
    INFINITE, QueueUserWorkItem, WT_EXECUTELONGFUNCTION, WaitForSingleObject,
};
use windows::Win32::System::Variant::VT_BLOB;
use windows::core::{BOOL, GUID, HRESULT, IUnknown, IUnknown_Vtbl, Interface};

use super::super::ausgang::{Com, Ereignis, nimm_vorrang};
use super::{GEDULD, KANAELE, Paketquelle, RATE, TAKT, Ton};

/// Fließkomma mit 32 Bit: Was lauter ist als die Vollaussteuerung, bleibt heil.
const FORMAT: WAVEFORMATEX = WAVEFORMATEX {
    wFormatTag: 3,
    nChannels: KANAELE,
    nSamplesPerSec: RATE,
    nAvgBytesPerSec: RATE * JE_FRAME as u32,
    nBlockAlign: JE_FRAME,
    wBitsPerSample: 32,
    cbSize: 0,
};
const JE_FRAME: u16 = KANAELE * size_of::<f32>() as u16;

/// Der laufende Strom. Er lebt ganz auf dem Faden, der ihn geöffnet hat.
pub(super) struct Strom {
    client: IAudioClient,
    abholung: IAudioCaptureClient,
    ereignis: Ereignis,
    /// Wie oft der Zähler des Rechners in der Sekunde geht.
    zaehlt: i64,
    /// Fällt als Letztes, nach allen Schnittstellen.
    _com: Com,
}

impl Strom {
    pub(super) fn oeffne() -> Result<Self, String> {
        Self::mit(PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE).map_err(absage)
    }

    fn mit(auswahl: PROCESS_LOOPBACK_MODE) -> windows::core::Result<Self> {
        let com = Com::neu()?;
        let ereignis = Ereignis::neu(false).map_err(|_| windows::core::Error::from_thread())?;
        let client = aktiviere_sicher(std::process::id(), auswahl)?;
        // SAFETY: COM ist auf diesem Faden eingerichtet, das Format ist eine Konstante, und das Ereignis lebt länger als der
        // Strom, der es setzt: Er fällt zuerst, hier bei einem Fehler und später in der Reihenfolge der Felder.
        unsafe {
            // Der Puffer lässt sich nicht größer bestellen: Windows nimmt den Wunsch an und bleibt bei seinen paar Paketen.
            client.Initialize(
                AUDCLNT_SHAREMODE_SHARED,
                AUDCLNT_STREAMFLAGS_LOOPBACK | AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                0,
                0,
                &FORMAT,
                None,
            )?;
            client.SetEventHandle(ereignis.0)?;
            let abholung = client.GetService()?;
            // Alle elf Millisekunden ein paar Kilobyte kopieren: Der Vorrang kostet niemanden etwas. Steht dieser Faden länger als
            // dreißig Millisekunden, fehlt ein Stück der Aufnahme.
            nimm_vorrang(true);
            client.Start()?;
            Ok(Self {
                client,
                abholung,
                ereignis,
                zaehlt: zaehler_je_sekunde(),
                _com: com,
            })
        }
    }
}

impl Drop for Strom {
    fn drop(&mut self) {
        // SAFETY: eigener, eingerichteter Strom dieses Fadens.
        let _ = unsafe { self.client.Stop() };
    }
}

impl Paketquelle for Strom {
    fn warte(&mut self) -> Result<(), String> {
        // SAFETY: lebendes eigenes Handle.
        let was = unsafe { WaitForSingleObject(self.ereignis.0, GEDULD.as_millis() as u32) };
        if was == WAIT_FAILED {
            return Err(abriss(windows::core::Error::from_thread()));
        }
        Ok(())
    }

    fn naechstes(&mut self, nimm: &mut dyn FnMut(Option<u64>, Ton<'_>)) -> Result<bool, String> {
        let mut daten = std::ptr::null_mut();
        let (mut frames, mut zeichen, mut wann) = (0u32, 0u32, 0u64);
        // SAFETY: gültige Zeiger auf lokale Zahlen; der Strom gehört diesem Faden.
        unsafe {
            self.abholung
                .GetBuffer(&mut daten, &mut frames, &mut zeichen, None, Some(&mut wann))
        }
        .map_err(abriss)?;
        if frames == 0 {
            return Ok(false);
        }
        let ist = |z: i32| zeichen & z as u32 != 0;
        let wann = (!ist(AUDCLNT_BUFFERFLAGS_TIMESTAMP_ERROR.0)).then_some(wann);
        if ist(AUDCLNT_BUFFERFLAGS_SILENT.0) || daten.is_null() {
            nimm(wann, Ton::Stille(u64::from(frames)));
        } else {
            let samples = frames as usize * usize::from(KANAELE);
            // SAFETY: Windows gibt genau diese Frames im bestellten Format heraus, und bis `ReleaseBuffer` bleiben sie
            // stehen.
            nimm(
                wann,
                Ton::Klang(unsafe { std::slice::from_raw_parts(daten.cast::<f32>(), samples) }),
            );
        }
        // SAFETY: dieselben Frames, die `GetBuffer` eben herausgab.
        unsafe { self.abholung.ReleaseBuffer(frames) }.map_err(abriss)?;
        Ok(true)
    }

    fn jetzt(&self) -> u64 {
        windows::core::link!("kernel32.dll" "system" fn QueryPerformanceCounter(stand: *mut i64) -> BOOL);
        let mut stand = 0i64;
        // SAFETY: gültiger Zeiger auf eine lokale Zahl; seit Windows XP scheitert der Aufruf nicht.
        let _ = unsafe { QueryPerformanceCounter(&mut stand) };
        (u128::from(stand.unsigned_abs()) * u128::from(TAKT)
            / u128::from(self.zaehlt.max(1).unsigned_abs())) as u64
    }
}

fn zaehler_je_sekunde() -> i64 {
    windows::core::link!("kernel32.dll" "system" fn QueryPerformanceFrequency(je_sekunde: *mut i64) -> BOOL);
    let mut je_sekunde = 0i64;
    // SAFETY: gültiger Zeiger auf eine lokale Zahl.
    let _ = unsafe { QueryPerformanceFrequency(&mut je_sekunde) };
    je_sekunde
}

/// Im Bericht geht der Satz weiter, darum ohne Punkt.
fn abriss(e: windows::core::Error) -> String {
    match e.code() {
        AUDCLNT_E_SERVICE_NOT_RUNNING => "Der Tondienst von Windows läuft nicht mehr".into(),
        HRESULT(code) => format!("Windows hat die Aufnahme beendet ({code:#010x})"),
    }
}

fn absage(e: windows::core::Error) -> String {
    match e.code() {
        RPC_E_CHANGED_MODE => {
            "Windows gibt den Ton gerade nicht heraus. Starte DJ HADES neu, dann geht es.".into()
        }
        AUDCLNT_E_SERVICE_NOT_RUNNING => "Der Tondienst von Windows läuft nicht.".into(),
        // Zugesagt ist der Weg ab Build 20348, auf Arbeitsplatzrechnern also ab Windows 11.
        HRESULT(code) => format!(
            "Windows gibt den Ton anderer Programme nicht heraus ({code:#010x}). Sicher kann das erst Windows 11."
        ),
    }
}

/// Wie [`aktiviere`], auch wenn der gemeinsame Faden verstellt ist, den Windows dafür nähme.
fn aktiviere_sicher(
    prozess: u32,
    auswahl: PROCESS_LOOPBACK_MODE,
) -> windows::core::Result<IAudioClient> {
    let versperrt = |e: &windows::core::Error| e.code() == RPC_E_CHANGED_MODE;
    let strom = aktiviere(prozess, auswahl);
    if !strom.as_ref().is_err_and(versperrt) {
        return strom;
    }
    let Ok(weiter) = Ereignis::neu(true) else {
        return strom;
    };
    let umweg = Umweg {
        weiter: Arc::new(weiter),
    };
    // Zwischen Frage und Aufruf kann ein anderer verstellter Faden frei werden. Dann kommt auch er an die Reihe.
    (0..8)
        .find_map(|_| {
            umweg.gehe();
            let strom = aktiviere(prozess, auswahl);
            (!strom.as_ref().is_err_and(versperrt)).then_some(strom)
        })
        .unwrap_or(strom)
}

/// Beschäftigt die verstellten unter den gemeinsamen Fäden von Windows, solange er lebt.
///
/// Hat ein anderer Teil des Programms, etwa ein Dateifenster, ihn auf die andere Art von COM gestellt und so zurückgegeben,
/// scheitert der Aufruf mit `RPC_E_CHANGED_MODE`, und jeder weitere trifft denselben Faden. Ist er beschäftigt, nimmt Windows
/// den nächsten.
struct Umweg {
    weiter: Arc<Ereignis>,
}

/// Was ein Faden wissen muss: wem er sagt, wie er steht, und worauf er dann wartet.
struct Frage {
    antwort: mpsc::SyncSender<bool>,
    weiter: Arc<Ereignis>,
}

impl Umweg {
    /// Beschäftigt verstellte Fäden, bis einer drankommt, der es nicht ist.
    fn gehe(&self) {
        for _ in 0..64 {
            if !self.der_naechste_ist_verstellt() {
                break;
            }
        }
    }

    fn der_naechste_ist_verstellt(&self) -> bool {
        let (antwort, da) = mpsc::sync_channel(1);
        let frage = Box::into_raw(Box::new(Frage {
            antwort,
            weiter: Arc::clone(&self.weiter),
        }));
        // SAFETY: Der Auftrag bekommt den Kasten geschenkt; nimmt Windows ihn nicht an, wird er hier
        // zurückgeholt.
        unsafe {
            if QueueUserWorkItem(
                Some(Self::am_faden),
                Some(frage.cast_const().cast()),
                WT_EXECUTELONGFUNCTION,
            )
            .is_err()
            {
                drop(Box::from_raw(frage));
                return false;
            }
        }
        da.recv_timeout(GEDULD).unwrap_or(false)
    }

    unsafe extern "system" fn am_faden(frage: *mut c_void) -> u32 {
        let frage = unsafe { Box::from_raw(frage.cast::<Frage>()) };
        let (mut art, mut naeher) = (APTTYPE(-1), Default::default());
        // SAFETY: zwei gültige Zeiger auf lokale Zahlen.
        let _ = unsafe { CoGetApartmentType(&mut art, &mut naeher) };
        let verstellt = art == APTTYPE_STA || art == APTTYPE_MAINSTA;
        if frage.antwort.try_send(verstellt).is_ok() && verstellt {
            // SAFETY: Das Ereignis lebt, solange jemand es hält, und dieser Faden hält es.
            unsafe { WaitForSingleObject(frage.weiter.0, INFINITE) };
        }
        0
    }
}

impl Drop for Umweg {
    fn drop(&mut self) {
        self.weiter.setze();
    }
}

/// Bestellt den Strom und wartet, bis Windows ihn hergibt. Die Frist dafür hat, wer auf den Faden wartet: Bis zur Antwort liest
/// Windows die Parameter in diesem Rahmen.
fn aktiviere(prozess: u32, auswahl: PROCESS_LOOPBACK_MODE) -> windows::core::Result<IAudioClient> {
    let mut wen = AUDIOCLIENT_ACTIVATION_PARAMS {
        ActivationType: AUDIOCLIENT_ACTIVATION_TYPE_PROCESS_LOOPBACK,
        Anonymous: AUDIOCLIENT_ACTIVATION_PARAMS_0 {
            ProcessLoopbackParams: AUDIOCLIENT_PROCESS_LOOPBACK_PARAMS {
                TargetProcessId: prozess,
                ProcessLoopbackMode: auswahl,
            },
        },
    };
    // Nie fallen lassen: Ein `PROPVARIANT` gäbe seinen Inhalt an Windows zurück, und dieser liegt hier im Rahmen.
    let bestellung = ManuallyDrop::new(PROPVARIANT {
        Anonymous: PROPVARIANT_0 {
            Anonymous: ManuallyDrop::new(PROPVARIANT_0_0 {
                vt: VT_BLOB,
                wReserved1: 0,
                wReserved2: 0,
                wReserved3: 0,
                Anonymous: PROPVARIANT_0_0_0 {
                    blob: BLOB {
                        cbSize: size_of::<AUDIOCLIENT_ACTIVATION_PARAMS>() as u32,
                        pBlobData: (&raw mut wen).cast(),
                    },
                },
            }),
        },
    });
    let (fertig, da) = mpsc::sync_channel(1);
    let mut ergebnis = HRESULT(0);
    let mut strom: Option<IUnknown> = None;
    // SAFETY: Bestellung und Parameter leben bis zur Antwort in diesem Rahmen, der Rückruf so lange, wie jemand ihn hält.
    unsafe {
        let vorgang = ActivateAudioInterfaceAsync(
            VIRTUAL_AUDIO_DEVICE_PROCESS_LOOPBACK,
            &IAudioClient::IID,
            Some(&raw const *bestellung),
            &Rueckruf::neu(fertig),
        )?;
        let _ = da.recv();
        vorgang.GetActivateResult(&mut ergebnis, &mut strom)?;
    }
    ergebnis.ok()?;
    strom.ok_or_else(windows::core::Error::empty)?.cast()
}

/// Der Rückruf, mit dem Windows sagt, dass der Strom bereitsteht: ein COM-Objekt von Hand. Das Makro der Windows-Kiste
/// verlangte dafür einen eigenen Eintrag in `Cargo.toml`.
///
/// Windows ruft ihn von einem seiner Fäden.
#[repr(C)]
struct Rueckruf {
    /// Nur Windows liest sie.
    _tafel: &'static IActivateAudioInterfaceCompletionHandler_Vtbl,
    halter: AtomicU32,
    fertig: mpsc::SyncSender<()>,
}

const UNGEBUNDEN: GUID = GUID::from_u128(0x94ea2b94_e9cc_49e0_c0ff_ee64ca8f5b90);

impl Rueckruf {
    const TAFEL: IActivateAudioInterfaceCompletionHandler_Vtbl =
        IActivateAudioInterfaceCompletionHandler_Vtbl {
            base__: IUnknown_Vtbl {
                QueryInterface: Self::frage,
                AddRef: Self::halte,
                Release: Self::lass,
            },
            ActivateCompleted: Self::bereit,
        };

    fn neu(fertig: mpsc::SyncSender<()>) -> IActivateAudioInterfaceCompletionHandler {
        let objekt = Box::new(Self {
            _tafel: &Self::TAFEL,
            halter: AtomicU32::new(1),
            fertig,
        });
        // SAFETY: Das Objekt beginnt mit dem Zeiger auf eine Tafel genau dieser Schnittstelle, und seine erste Referenz geht hier
        // an den Rückgabewert.
        unsafe { IActivateAudioInterfaceCompletionHandler::from_raw(Box::into_raw(objekt).cast()) }
    }

    // SAFETY (für alle vier): Windows ruft sie nur an einem Objekt aus `neu`, und nur, solange es eine Referenz hält.
    unsafe extern "system" fn frage(
        dies: *mut c_void,
        wonach: *const GUID,
        antwort: *mut *mut c_void,
    ) -> HRESULT {
        if wonach.is_null() || antwort.is_null() {
            return E_POINTER;
        }
        let bekannt = [
            IUnknown::IID,
            IActivateAudioInterfaceCompletionHandler::IID,
            UNGEBUNDEN,
        ];
        unsafe {
            if bekannt.contains(&*wonach) {
                Self::halte(dies);
                *antwort = dies;
                S_OK
            } else {
                *antwort = std::ptr::null_mut();
                E_NOINTERFACE
            }
        }
    }

    unsafe extern "system" fn halte(dies: *mut c_void) -> u32 {
        unsafe { &(*dies.cast::<Self>()).halter }.fetch_add(1, Ordering::Relaxed) + 1
    }

    unsafe extern "system" fn lass(dies: *mut c_void) -> u32 {
        let noch = unsafe { &(*dies.cast::<Self>()).halter }.fetch_sub(1, Ordering::AcqRel) - 1;
        if noch == 0 {
            // SAFETY: die letzte Referenz auf den Kasten aus `neu`.
            drop(unsafe { Box::from_raw(dies.cast::<Self>()) });
        }
        noch
    }

    unsafe extern "system" fn bereit(dies: *mut c_void, _vorgang: *mut c_void) -> HRESULT {
        let _ = unsafe { &(*dies.cast::<Self>()).fertig }.try_send(());
        S_OK
    }
}

#[cfg(test)]
mod tests {
    use super::super::super::ausgang::{Auftrag, Befund, Tonquelle, oeffne};
    use super::super::{Mitschrift, Stand};
    use super::*;
    use cpal::traits::{DeviceTrait, HostTrait};
    use std::time::{Duration, Instant};
    use windows::Win32::Media::Audio::PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE;
    use windows::Win32::System::Com::{COINIT_APARTMENTTHREADED, CoInitializeEx};

    /// Dort hört niemand etwas, und Musik, die nebenher läuft, hat dort nichts.
    const PROBE_HZ: f64 = 21_000.0;

    /// Der Probeton mit −80 dBFS: in Fließkomma klar zu messen.
    struct Leiseton {
        kanaele: usize,
        schritt: f64,
        phase: f64,
    }

    impl Tonquelle for Leiseton {
        fn rechne(&mut self, block: &mut [f32], _latenz: Duration) {
            for frame in block.chunks_exact_mut(self.kanaele) {
                self.phase = (self.phase + self.schritt) % std::f64::consts::TAU;
                frame.fill((1e-4 * self.phase.sin()) as f32);
            }
        }
        fn bereit(&mut self) -> bool {
            true
        }
        fn umstand(&self) -> (u32, bool) {
            (0, false)
        }
        fn gesehen(&mut self, _befund: Befund) {}
        fn block_fertig(&mut self, _dauer_ns: u64, _gerechnet_ns: u64) {}
        fn abgerissen(&mut self, _code: i32) {}
    }

    /// Die Stärke des Probetons in einer Sekunde Aufnahme, in dBFS. Nichts davon wird aufgehoben. Auf eigenem Faden wie im
    /// Betrieb: Die Tonkiste stellt den Faden, der sie ruft, auf eine andere Art von COM.
    fn eigener_ton(auswahl: PROCESS_LOOPBACK_MODE) -> f64 {
        std::thread::spawn(move || lausche(auswahl)).join().unwrap()
    }

    fn lausche(auswahl: PROCESS_LOOPBACK_MODE) -> f64 {
        let mut strom = Strom::mit(auswahl).expect("der Strom öffnet");
        let (schreiben, mut lesen) = rtrb::RingBuffer::new(4 * RATE as usize);
        let mut schrift = Mitschrift::neu(schreiben, Arc::new(Stand::default()), strom.jetzt());
        let beginn = Instant::now();
        while beginn.elapsed() < Duration::from_millis(1_200) {
            strom.warte().unwrap();
            while strom
                .naechstes(&mut |wann, ton| schrift.paket(wann, ton))
                .unwrap()
            {}
        }
        let n = lesen.slots();
        let samples: Vec<f32> = lesen.read_chunk(n).unwrap().into_iter().collect();
        let links: Vec<f64> = samples.iter().step_by(2).map(|x| f64::from(*x)).collect();
        let (mut re, mut im) = (0.0, 0.0);
        for (i, x) in links.iter().enumerate() {
            let w = std::f64::consts::TAU * PROBE_HZ * i as f64 / f64::from(RATE);
            re += x * w.cos();
            im += x * w.sin();
        }
        20.0 * (2.0 * f64::hypot(re, im) / links.len() as f64)
            .max(1e-12)
            .log10()
    }

    /// Bricht eine laufende Aufnahme ab, kann es Windows ja: Von einem neueren ist dann keine Rede.
    #[test]
    fn ein_abriss_nennt_nicht_das_falsche_windows() {
        let fort = || windows::core::Error::from_hresult(HRESULT(0x8889_0004_u32.cast_signed()));
        assert_eq!(
            abriss(fort()),
            "Windows hat die Aufnahme beendet (0x88890004)"
        );
        assert!(absage(fort()).contains("(0x88890004). Sicher kann das erst Windows 11."));
        let dienst = windows::core::Error::from_hresult(AUDCLNT_E_SERVICE_NOT_RUNNING);
        assert_eq!(abriss(dienst), "Der Tondienst von Windows läuft nicht mehr");
    }

    /// Am echten Tondienst: Was DJ HADES selbst spielt, ist nicht in der Aufnahme. Die Kontrolle kehrt die Auswahl um; dann
    /// ist es da, und der Melder ist kein tauber.
    #[test]
    #[ignore = "Messung am Ausgabegerät, unhörbar leise, rund 4 s"]
    fn der_eigene_ton_ist_nicht_mit_drauf() {
        let geraet = cpal::default_host()
            .default_output_device()
            .expect("ein Ausgabegerät");
        let k = geraet.default_output_config().expect("sein Mischformat");
        let ausgang = oeffne(Auftrag {
            endpunkt: geraet.id().expect("seine Kennung").id().to_string(),
            abtastrate: k.sample_rate(),
            kanaele: k.channels(),
            vorrang: false,
        })
        .expect("der eigene Ausgang öffnet")
        .uebergib(Box::new(Leiseton {
            kanaele: usize::from(k.channels()),
            schritt: std::f64::consts::TAU * PROBE_HZ / f64::from(k.sample_rate()),
            phase: 0.0,
        }))
        .map_err(|_| "der Faden ist fort")
        .unwrap();
        std::thread::sleep(Duration::from_millis(300));
        let ohne = eigener_ton(PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE);
        let nur = eigener_ton(PROCESS_LOOPBACK_MODE_INCLUDE_TARGET_PROCESS_TREE);
        drop(ausgang);
        println!("eigener Ton: ausgenommen {ohne:.1} dB, allein {nur:.1} dB");
        assert!(nur > -90.0, "{nur}: Der Melder hört nichts");
        // Wirkte die Auswahl nicht, stünde er beide Male gleich stark da. Was bleibt, gehört der Musik nebenher.
        assert!(ohne < nur - 15.0, "{ohne} gegen {nur}");
    }

    /// Schon ein verstellter Faden versperrt den geraden Weg für immer. Der Umweg führt daran vorbei.
    #[test]
    #[ignore = "verstellt gemeinsame Fäden des Prozesses, darum allein fahren"]
    fn verstellte_faeden_versperren_den_weg_nicht() {
        unsafe extern "system" fn verstelle(_: *mut c_void) -> u32 {
            // SAFETY: ein Faden von Windows, der absichtlich so zurückgegeben wird.
            let _ = unsafe { CoInitializeEx(None, COINIT_APARTMENTTHREADED) };
            // So lange, dass jeder Auftrag seinen eigenen Faden bekommt.
            std::thread::sleep(Duration::from_millis(100));
            0
        }
        let _com = Com::neu().unwrap();
        let bestelle =
            |wie: fn(u32, PROCESS_LOOPBACK_MODE) -> windows::core::Result<IAudioClient>| {
                wie(
                    std::process::id(),
                    PROCESS_LOOPBACK_MODE_EXCLUDE_TARGET_PROCESS_TREE,
                )
            };
        bestelle(aktiviere).expect("vorher ist der Weg frei");
        for _ in 0..3 {
            // SAFETY: eine Funktion ohne Inhalt, der sie überleben müsste.
            unsafe { QueueUserWorkItem(Some(verstelle), None, WT_EXECUTELONGFUNCTION) }.unwrap();
        }
        std::thread::sleep(Duration::from_millis(300));
        assert_eq!(
            bestelle(aktiviere).unwrap_err().code(),
            RPC_E_CHANGED_MODE,
            "ohne verstellten Faden prüft diese Probe nichts"
        );
        for _ in 0..5 {
            bestelle(aktiviere_sicher).expect("der Umweg führt hin");
        }
    }
}
