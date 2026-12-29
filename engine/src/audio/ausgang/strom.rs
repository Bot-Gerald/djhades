//! Der Tonstrom selbst: der Faden, das Gerät und die Schleife, die es füllt. Nur Windows.

use std::marker::PhantomData;
use std::sync::{Arc, mpsc};
use std::thread::JoinHandle;
use std::time::{Duration, Instant};

use windows::Win32::Foundation::{CloseHandle, HANDLE, WAIT_FAILED, WAIT_OBJECT_0};
use windows::Win32::Media::Audio::{
    AUDCLNT_BUFFERFLAGS_SILENT, AUDCLNT_SHAREMODE_SHARED, AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
    IAudioClient, IAudioClock, IAudioRenderClient, IMMDeviceEnumerator, MMDeviceEnumerator,
    WAVEFORMATEX, WAVEFORMATEXTENSIBLE,
};
use windows::Win32::System::Com::{
    CLSCTX_ALL, COINIT_MULTITHREADED, CoCreateInstance, CoInitializeEx, CoTaskMemFree,
    CoUninitialize,
};
use windows::Win32::System::Threading::{
    CreateEventW, GetCurrentThread, SetEvent, SetThreadPriority, THREAD_PRIORITY_NORMAL,
    THREAD_PRIORITY_TIME_CRITICAL, WaitForMultipleObjects,
};
use windows::core::{GUID, HSTRING, PCWSTR};

use super::vorrat::{Lage, Vorrat};
use super::{Auftrag, Befund, Eckdaten, Tonquelle};

/// So viel fasst der Puffer im Gerät, doppelt so viel wie der größte Vorrat.
const PUFFER_MS: i64 = 200;
/// So lange darf das Öffnen dauern, bevor der Ersatzweg übernimmt. Der Aufbau als Ganzes wartet zehn Sekunden.
const OEFFNEN_FRIST: Duration = Duration::from_secs(4);
/// Nach so vielen Perioden ohne Ereignis sieht der Faden von selbst nach.
const FRIST_PERIODEN: u64 = 2;
/// Mehr rechnet er nicht, ohne wieder aufs Gerät zu warten. Der Vorrat wächst dann im doppelten Tempo, und wer ihm zuarbeitet,
/// kommt mit: Die Planung der Noten hat nur 85 ms Vorsprung. Und der Faden sieht einen Halt auch dann, wenn er nie fertig wird.
const BLOECKE_JE_AUFWACHEN: u32 = 2;

/// Der laufende Ausgang. Fällt er, endet der Ton sofort, und der Faden ist weg, bevor `drop` zurückkehrt.
pub(crate) struct Ausgang {
    halt: Arc<Ereignis>,
    faden: Option<JoinHandle<()>>,
}

impl Drop for Ausgang {
    fn drop(&mut self) {
        self.halt.setze();
        if let Some(faden) = self.faden.take() {
            let _ = faden.join();
        }
    }
}

/// Ein Strom, der Stille spielt und auf seine Quelle wartet.
pub(crate) struct Offen {
    ausgang: Ausgang,
    uebergabe: mpsc::SyncSender<Box<dyn Tonquelle>>,
    pub eck: Eckdaten,
}

impl Offen {
    /// Ab jetzt rechnet `quelle`.
    pub(crate) fn uebergib(
        self,
        quelle: Box<dyn Tonquelle>,
    ) -> Result<Ausgang, Box<dyn Tonquelle>> {
        match self.uebergabe.try_send(quelle) {
            Ok(()) => Ok(self.ausgang),
            Err(mpsc::TrySendError::Full(q) | mpsc::TrySendError::Disconnected(q)) => Err(q),
        }
    }
}

/// Öffnet das Gerät auf einem eigenen Faden und kehrt zurück, sobald es läuft oder feststeht, dass es nicht geht.
pub(crate) fn oeffne(auftrag: Auftrag) -> Result<Offen, String> {
    let halt = Arc::new(Ereignis::neu(true)?);
    let (melde, gemeldet) = mpsc::sync_channel::<Result<Eckdaten, String>>(1);
    let (uebergabe, annahme) = mpsc::sync_channel::<Box<dyn Tonquelle>>(1);
    let halt_im_faden = Arc::clone(&halt);
    let faden = std::thread::Builder::new()
        .name("hades-ton".into())
        .spawn(move || lauf(&auftrag, &halt_im_faden, &melde, &annahme))
        .map_err(|e| format!("Der Tonfaden ließ sich nicht starten: {e}"))?;
    let mut ausgang = Ausgang {
        halt,
        faden: Some(faden),
    };
    match gemeldet.recv_timeout(OEFFNEN_FRIST) {
        Ok(Ok(eck)) => Ok(Offen {
            ausgang,
            uebergabe,
            eck,
        }),
        Ok(Err(grund)) => Err(grund),
        Err(_) => {
            // Der Treiber antwortet nicht. Auf den Faden zu warten hieße mitzuhängen; er sieht den Halt, sobald er zurückkommt.
            ausgang.faden = None;
            Err("Das Gerät antwortet nicht".into())
        }
    }
}

fn lauf(
    auftrag: &Auftrag,
    halt: &Ereignis,
    melde: &mpsc::SyncSender<Result<Eckdaten, String>>,
    annahme: &mpsc::Receiver<Box<dyn Tonquelle>>,
) {
    // Fällt als Letztes, nach allen Schnittstellen des Stroms.
    let _com = match Com::neu() {
        Ok(com) => com,
        Err(e) => {
            let _ = melde.send(Err(format!("COM: {e}")));
            return;
        }
    };
    let mut strom = match Strom::oeffne(auftrag) {
        Ok(strom) => strom,
        Err(grund) => {
            let _ = melde.send(Err(grund));
            return;
        }
    };
    let ohne_vorrang = auftrag.vorrang && !nimm_vorrang(true);
    let eck = Eckdaten {
        periode_frames: strom.periode,
        puffer_frames: strom.puffer,
        ohne_vorrang,
    };
    if let Err(e) = strom.starte() {
        let _ = melde.send(Err(format!("Der Strom startet nicht: {e}")));
        return;
    }
    if melde.send(Ok(eck)).is_err() {
        return;
    }
    let mut quelle = match strom.warte_auf_quelle(halt, annahme) {
        Ok(Some(quelle)) => quelle,
        Ok(None) | Err(_) => return,
    };
    let ende = strom.spiele(quelle.as_mut(), halt);
    // Erst verstummt das Gerät, dann geht der Vorrang, dann wird aufgeräumt.
    drop(strom);
    nimm_vorrang(false);
    if let Err(e) = ende {
        quelle.abgerissen(e.code().0);
    }
}

type Windowsergebnis<T> = windows::core::Result<T>;

/// COM auf dem eigenen Faden, freigegeben mit ihm.
pub(in crate::audio) struct Com {
    /// Gehört diesem einen Faden.
    _hier: PhantomData<*mut ()>,
}

impl Com {
    pub(in crate::audio) fn neu() -> Windowsergebnis<Self> {
        // SAFETY: ein frischer, eigener Faden; das Gegenstück steht in `drop`.
        unsafe { CoInitializeEx(None, COINIT_MULTITHREADED) }.ok()?;
        Ok(Self { _hier: PhantomData })
    }
}

impl Drop for Com {
    fn drop(&mut self) {
        // SAFETY: Gegenstück zum gelungenen `CoInitializeEx` desselben Fadens.
        unsafe { CoUninitialize() };
    }
}

/// Ein Ereignis von Windows.
pub(in crate::audio) struct Ereignis(pub(in crate::audio) HANDLE);

// SAFETY: Ein Ereignis ist dazu da, von mehreren Fäden gesetzt und erwartet zu werden; das Handle ist nur eine Nummer.
unsafe impl Send for Ereignis {}
// SAFETY: wie oben.
unsafe impl Sync for Ereignis {}

impl Ereignis {
    /// `bleibt`: Einmal gesetzt, gilt es für jedes weitere Warten.
    pub(in crate::audio) fn neu(bleibt: bool) -> Result<Self, String> {
        // SAFETY: keine Zeiger außer dem leeren Namen.
        unsafe { CreateEventW(None, bleibt, false, PCWSTR::null()) }
            .map(Self)
            .map_err(|e| format!("Ereignis: {e}"))
    }

    pub(in crate::audio) fn setze(&self) {
        // SAFETY: lebendes eigenes Handle.
        let _ = unsafe { SetEvent(self.0) };
    }
}

impl Drop for Ereignis {
    fn drop(&mut self) {
        // SAFETY: das eigene Handle, genau einmal geschlossen.
        let _ = unsafe { CloseHandle(self.0) };
    }
}

/// Der Rang des Tonfadens: der höchste, den ein gewöhnliches Programm vergeben darf. `false`: Windows verweigert ihn.
///
/// Nicht der Multimediadienst von Windows (MMCSS), den die Tonkiste nimmt.
pub(in crate::audio) fn nimm_vorrang(an: bool) -> bool {
    let rang = if an {
        THREAD_PRIORITY_TIME_CRITICAL
    } else {
        THREAD_PRIORITY_NORMAL
    };
    // SAFETY: Pseudohandle des eigenen Fadens.
    unsafe { SetThreadPriority(GetCurrentThread(), rang) }.is_ok()
}

/// Das Mischformat des Geräts, von Windows angelegt und hier freigegeben.
struct Mischformat(*mut WAVEFORMATEX);

impl Drop for Mischformat {
    fn drop(&mut self) {
        // SAFETY: Der Speicher kommt aus `GetMixFormat` und wird genau einmal freigegeben.
        unsafe { CoTaskMemFree(Some(self.0.cast_const().cast())) };
    }
}

impl Mischformat {
    /// Fließkomma mit 32 Bit, und Rate und Kanäle, mit denen die Engine gebaut ist.
    fn pruefe(&self, abtastrate: u32, kanaele: u16) -> Result<(), String> {
        const GLEITKOMMA: u16 = 3;
        const ERWEITERT: u16 = 0xFFFE;
        const GLEITKOMMA_ART: GUID = GUID::from_u128(0x00000003_0000_0010_8000_00aa00389b71);
        // SAFETY: `GetMixFormat` liefert einen gültigen, gepackten Kopf.
        let kopf = unsafe { *self.0 };
        let (art, rate, k, bit, je_frame, mehr) = (
            kopf.wFormatTag,
            kopf.nSamplesPerSec,
            kopf.nChannels,
            kopf.wBitsPerSample,
            kopf.nBlockAlign,
            kopf.cbSize,
        );
        let gleitkomma = match art {
            GLEITKOMMA => true,
            ERWEITERT
                if usize::from(mehr) + size_of::<WAVEFORMATEX>()
                    >= size_of::<WAVEFORMATEXTENSIBLE>() =>
            {
                // SAFETY: `cbSize` sagt, dass hinter dem Kopf das erweiterte Format steht.
                let ganz = unsafe { *self.0.cast::<WAVEFORMATEXTENSIBLE>() };
                let unterart = ganz.SubFormat;
                unterart == GLEITKOMMA_ART
            }
            _ => false,
        };
        if !gleitkomma || bit != 32 || usize::from(je_frame) != size_of::<f32>() * usize::from(k) {
            return Err(format!(
                "Mischformat {art:#x} mit {bit} Bit und {je_frame} Byte je Frame"
            ));
        }
        if rate != abtastrate || k != kanaele {
            return Err(format!(
                "Das Gerät mischt mit {rate} Hz und {k} Kanälen, gebaut ist die Engine für {abtastrate} Hz und {kanaele}"
            ));
        }
        Ok(())
    }
}

/// Der geteilte Strom und alles, was der Faden zum Füllen braucht.
struct Strom {
    client: IAudioClient,
    abgabe: IAudioRenderClient,
    uhr: IAudioClock,
    ereignis: Ereignis,
    uhr_takt: u64,
    eigenlatenz: Duration,
    abtastrate: u32,
    periode: u32,
    puffer: u32,
    vorrat: Vorrat,
    /// Eine Periode, alle Kanäle. Gerechnet wird hierher und erst danach ins Gerät kopiert.
    block: Vec<f32>,
    geschrieben: u64,
    reicht_bis: Option<Instant>,
    zeitmesser: Zeitmesser,
}

impl Strom {
    fn oeffne(auftrag: &Auftrag) -> Result<Self, String> {
        let sage = |was: &'static str| move |e: windows::core::Error| format!("{was}: {e}");
        let ereignis = Ereignis::neu(false)?;
        // SAFETY: COM ist auf diesem Faden eingerichtet, alle Zeiger leben über ihren Aufruf hinaus, und das Ereignis lebt so
        // lange wie der Strom, der es setzt (Reihenfolge der Felder: der Client fällt zuerst).
        unsafe {
            let liste: IMMDeviceEnumerator =
                CoCreateInstance(&MMDeviceEnumerator, None, CLSCTX_ALL)
                    .map_err(sage("Geräteliste"))?;
            let client: IAudioClient = liste
                .GetDevice(&HSTRING::from(auftrag.endpunkt.as_str()))
                .and_then(|geraet| geraet.Activate(CLSCTX_ALL, None))
                .map_err(sage("Endpunkt"))?;
            let format = Mischformat(client.GetMixFormat().map_err(sage("Mischformat"))?);
            format.pruefe(auftrag.abtastrate, auftrag.kanaele)?;
            client
                .Initialize(
                    AUDCLNT_SHAREMODE_SHARED,
                    AUDCLNT_STREAMFLAGS_EVENTCALLBACK,
                    PUFFER_MS * 10_000,
                    0,
                    format.0,
                    None,
                )
                .map_err(sage("Einrichten"))?;
            let puffer = client.GetBufferSize().map_err(sage("Puffergröße"))?;
            let mut periode_hns = 0i64;
            client
                .GetDevicePeriod(Some(&mut periode_hns), None)
                .map_err(sage("Periode"))?;
            let periode = u32::try_from(
                (i128::from(periode_hns) * i128::from(auftrag.abtastrate) + 5_000_000) / 10_000_000,
            )
            .map_err(|_| "Periode außerhalb jeder Vernunft".to_string())?;
            let vorrat = Vorrat::neu(periode, auftrag.abtastrate, puffer)
                .ok_or_else(|| format!("Periode {periode} und Puffer {puffer} passen nicht"))?;
            client
                .SetEventHandle(ereignis.0)
                .map_err(sage("Ereignis"))?;
            let abgabe: IAudioRenderClient = client.GetService().map_err(sage("Abgabe"))?;
            let uhr: IAudioClock = client.GetService().map_err(sage("Uhr"))?;
            let uhr_takt = uhr.GetFrequency().map_err(sage("Uhrtakt"))?;
            if uhr_takt == 0 {
                return Err("Die Uhr des Geräts steht".into());
            }
            let eigenlatenz = client.GetStreamLatency().map_err(sage("Latenz"))?;
            Ok(Self {
                client,
                abgabe,
                uhr,
                ereignis,
                uhr_takt,
                eigenlatenz: Duration::from_nanos(eigenlatenz.max(0) as u64 * 100),
                abtastrate: auftrag.abtastrate,
                periode,
                puffer,
                vorrat,
                block: vec![0.0; periode as usize * usize::from(auftrag.kanaele)],
                geschrieben: 0,
                reicht_bis: None,
                zeitmesser: Zeitmesser::default(),
            })
        }
    }

    /// Der kleinste Vorrat aus Stille, dann läuft das Gerät.
    fn starte(&mut self) -> Windowsergebnis<()> {
        self.stille(self.vorrat.soll_frames())?;
        // SAFETY: eingerichteter Strom dieses Fadens.
        unsafe { self.client.Start() }
    }

    /// Hält das Gerät mit Stille am Laufen, bis jemand rechnet. `None`: Es kommt keiner mehr.
    fn warte_auf_quelle(
        &mut self,
        halt: &Ereignis,
        annahme: &mpsc::Receiver<Box<dyn Tonquelle>>,
    ) -> Windowsergebnis<Option<Box<dyn Tonquelle>>> {
        loop {
            match annahme.try_recv() {
                Ok(quelle) => return Ok(Some(quelle)),
                Err(mpsc::TryRecvError::Disconnected) => return Ok(None),
                Err(mpsc::TryRecvError::Empty) => {}
            }
            if !self.warte(halt)? {
                return Ok(None);
            }
            let fuellstand = self.fuellstand()?;
            // Was im Anlauf geschieht, sagt nichts über den Rechner: Der Vorrat merkt sich nur den Füllstand.
            self.vorrat.steht_bei(fuellstand);
            let fehlt = self.vorrat.soll_frames().saturating_sub(fuellstand);
            if fehlt > 0 {
                self.stille(fehlt)?;
            }
        }
    }

    /// Die Schleife des Tons. Endet mit `Ok` auf Wunsch und mit einem Fehler, wenn das Gerät geht. Echtzeit.
    fn spiele(&mut self, quelle: &mut dyn Tonquelle, halt: &Ereignis) -> Windowsergebnis<()> {
        while self.warte(halt)? {
            self.sieh_nach(quelle)?;
            for _ in 0..BLOECKE_JE_AUFWACHEN {
                if !self.vorrat.rechnet(|| quelle.bereit()) {
                    break;
                }
                self.rechne(quelle)?;
            }
        }
        Ok(())
    }

    /// Wie voll das Gerät ist, was der Vorrat daraus lernt und was die Quelle davon erfährt.
    fn sieh_nach(&mut self, quelle: &mut dyn Tonquelle) -> Windowsergebnis<()> {
        let fuellstand = self.fuellstand()?;
        let (vorsorge, fest) = quelle.umstand();
        let lage = self.vorrat.blick(fuellstand, vorsorge, fest);
        let still_ns = match (lage, self.reicht_bis) {
            (Lage::Leer, Some(bis)) => nanos(Instant::now().saturating_duration_since(bis)),
            _ => 0,
        };
        quelle.gesehen(Befund {
            lage,
            vorrat_ns: self.dauer_ns(self.vorrat.soll_frames()),
            still_ns,
        });
        Ok(())
    }

    /// Rechnet genau eine Periode und legt sie ins Gerät.
    fn rechne(&mut self, quelle: &mut dyn Tonquelle) -> Windowsergebnis<()> {
        self.block.fill(0.0);
        let latenz = self.latenz();
        let beginn = self.zeitmesser.beginn();
        quelle.rechne(&mut self.block, latenz);
        let (dauer_ns, gerechnet_ns) = self.zeitmesser.ende(beginn);
        self.sieh_nach(quelle)?;
        if self.vorrat.stand() == 0 {
            // Der Sockel ist mit verspielt. Diese zwei Millisekunden Stille hängen am Loch.
            self.stille(self.vorrat.sockel())?;
        }
        // SAFETY: eigener, laufender Strom. `GetBuffer` gibt Platz für genau diese Frames, je Kanal ein `f32` (das Format ist
        // geprüft), und `block` ist genau so lang. Bis `ReleaseBuffer` gehört der Platz allein diesem Faden.
        unsafe {
            let platz = self.abgabe.GetBuffer(self.periode)?;
            std::ptr::copy_nonoverlapping(
                self.block.as_ptr(),
                platz.cast::<f32>(),
                self.block.len(),
            );
            self.abgabe.ReleaseBuffer(self.periode, 0)?;
        }
        self.geschrieben += u64::from(self.periode);
        self.vorrat.geschrieben(dauer_ns);
        self.reicht_bis =
            Instant::now().checked_add(Duration::from_nanos(self.dauer_ns(self.vorrat.stand())));
        quelle.block_fertig(dauer_ns, gerechnet_ns);
        Ok(())
    }

    fn stille(&mut self, frames: u32) -> Windowsergebnis<()> {
        // SAFETY: wie in `rechne`; mit dem Stille-Zeichen liest Windows den Inhalt nicht.
        unsafe {
            self.abgabe.GetBuffer(frames)?;
            self.abgabe
                .ReleaseBuffer(frames, AUDCLNT_BUFFERFLAGS_SILENT.0 as u32)?;
        }
        self.geschrieben += u64::from(frames);
        self.vorrat.stille_geschrieben(frames);
        Ok(())
    }

    fn fuellstand(&self) -> Windowsergebnis<u32> {
        // SAFETY: eingerichteter Strom dieses Fadens.
        unsafe { self.client.GetCurrentPadding() }
    }

    /// Wartet auf das Gerät; `false` heißt Halt. Bleibt das Ereignis aus, sieht der Faden trotzdem nach: Ein verschwundenes
    /// Gerät meldet sich über den Füllstand, nicht über das Ereignis.
    fn warte(&self, halt: &Ereignis) -> Windowsergebnis<bool> {
        let frist = u32::try_from(self.dauer_ns(self.periode) * FRIST_PERIODEN / 1_000_000)
            .unwrap_or(500)
            .clamp(10, 500);
        // SAFETY: zwei lebende Handles.
        let was = unsafe { WaitForMultipleObjects(&[halt.0, self.ereignis.0], false, frist) };
        if was == WAIT_FAILED {
            return Err(windows::core::Error::from_thread());
        }
        Ok(was != WAIT_OBJECT_0)
    }

    /// Wann der nächste geschriebene Frame zu hören ist: was noch vor ihm liegt, dazu die Eigenlatenz des Stroms. Kann die Uhr
    /// nicht antworten, zählt der volle Vorrat; ob das Gerät weg ist, sagt der Füllstand.
    fn latenz(&self) -> Duration {
        let mut stelle = 0u64;
        // SAFETY: gültiger Zeiger auf eine lokale Zahl.
        if unsafe { self.uhr.GetPosition(&mut stelle, None) }.is_err() {
            return Duration::from_nanos(self.dauer_ns(self.vorrat.soll_frames()))
                + self.eigenlatenz;
        }
        let gespielt = u128::from(stelle) * 1_000_000_000 / u128::from(self.uhr_takt);
        let geschrieben =
            u128::from(self.geschrieben) * 1_000_000_000 / u128::from(self.abtastrate.max(1));
        let davor = u64::try_from(geschrieben.saturating_sub(gespielt)).unwrap_or(u64::MAX);
        Duration::from_nanos(davor).saturating_add(self.eigenlatenz)
    }

    fn dauer_ns(&self, frames: u32) -> u64 {
        u64::from(frames) * 1_000_000_000 / u64::from(self.abtastrate.max(1))
    }
}

fn nanos(d: Duration) -> u64 {
    u64::try_from(d.as_nanos()).unwrap_or(u64::MAX)
}

/// Windows zählt die Taktzyklen je Faden; steht er, steht ihr Zähler. Wie viele Zyklen eine Nanosekunde hat, zeigt der
/// ungestörteste Block bisher: Mehr als die ganze Zeit kann kein Faden rechnen.
#[derive(Default)]
struct Zeitmesser {
    zyklen_je_ns: f64,
}

impl Zeitmesser {
    fn beginn(&self) -> (Instant, u64) {
        (Instant::now(), fadenzyklen())
    }

    fn ende(&mut self, beginn: (Instant, u64)) -> (u64, u64) {
        let zyklen = fadenzyklen().saturating_sub(beginn.1) as f64;
        let dauer = nanos(beginn.0.elapsed());
        // Kurze Blöcke taugen nicht zum Eichen: Der Weg in den Kern und zurück fiele ins Gewicht.
        if dauer > 200_000 {
            self.zyklen_je_ns = self.zyklen_je_ns.max(zyklen / dauer as f64);
        }
        if self.zyklen_je_ns <= 0.0 {
            return (dauer, dauer);
        }
        (dauer, ((zyklen / self.zyklen_je_ns) as u64).min(dauer))
    }
}

/// Die Taktzyklen, die dieser Faden bisher gerechnet hat; 0, wenn Windows sie nicht nennt.
fn fadenzyklen() -> u64 {
    windows::core::link!("kernel32.dll" "system" fn QueryThreadCycleTime(faden: HANDLE, zyklen: *mut u64) -> windows::core::BOOL);
    let mut zyklen = 0u64;
    // SAFETY: Pseudohandle des eigenen Fadens und ein gültiger Zeiger auf eine lokale Zahl.
    let _ = unsafe { QueryThreadCycleTime(GetCurrentThread(), &mut zyklen) };
    zyklen
}

#[cfg(test)]
mod tests {
    use super::*;
    use cpal::traits::{DeviceTrait, HostTrait};
    use std::sync::atomic::{AtomicI32, AtomicU32, AtomicU64, Ordering::Relaxed};

    #[derive(Default)]
    struct Zahlen {
        loecher: AtomicU32,
        vorrat_max_ns: AtomicU64,
        code: AtomicI32,
    }

    /// Schreibt Nullen und bleibt alle zwei Sekunden 65 ms stehen.
    struct Stillsteher {
        zahlen: Arc<Zahlen>,
        fest: bool,
        zuletzt: Instant,
    }

    impl Tonquelle for Stillsteher {
        fn rechne(&mut self, block: &mut [f32], _latenz: Duration) {
            block.fill(0.0);
            if self.zuletzt.elapsed() >= Duration::from_secs(2) {
                self.zuletzt = Instant::now();
                std::thread::sleep(Duration::from_millis(65));
            }
        }
        fn bereit(&mut self) -> bool {
            true
        }
        fn umstand(&self) -> (u32, bool) {
            (0, self.fest)
        }
        fn gesehen(&mut self, b: Befund) {
            self.zahlen
                .loecher
                .fetch_add(u32::from(b.lage == Lage::Leer), Relaxed);
            self.zahlen.vorrat_max_ns.fetch_max(b.vorrat_ns, Relaxed);
        }
        fn block_fertig(&mut self, _dauer_ns: u64, _gerechnet_ns: u64) {}
        fn abgerissen(&mut self, code: i32) {
            self.zahlen.code.store(code, Relaxed);
        }
    }

    fn lauf_am_geraet(fest: bool) -> (u32, u64) {
        let geraet = cpal::default_host()
            .default_output_device()
            .expect("ein Ausgabegerät");
        let k = geraet.default_output_config().expect("sein Mischformat");
        let zahlen = Arc::new(Zahlen::default());
        let offen = oeffne(Auftrag {
            endpunkt: geraet.id().expect("seine Kennung").id().to_string(),
            abtastrate: k.sample_rate(),
            kanaele: k.channels(),
            vorrang: false,
        })
        .expect("der eigene Ausgang öffnet");
        let ausgang = offen
            .uebergib(Box::new(Stillsteher {
                zahlen: Arc::clone(&zahlen),
                fest,
                zuletzt: Instant::now(),
            }))
            .map_err(|_| "der Faden ist fort")
            .unwrap();
        std::thread::sleep(Duration::from_secs(21));
        drop(ausgang);
        assert_eq!(zahlen.code.load(Relaxed), 0, "Windows brach den Strom ab");
        (
            zahlen.loecher.load(Relaxed),
            zahlen.vorrat_max_ns.load(Relaxed) / 1_000_000,
        )
    }

    /// Der echte Weg am echten Gerät, lautlos: zehn Halte von 65 ms in 21 Sekunden. Mit wachsendem Vorrat reißt es höchstens
    /// zweimal; mit kleinem Vorrat, so wie neben einem zweiten Ausgang, fast jedes Mal.
    #[test]
    #[ignore = "Messung am Ausgabegerät, nur Nullen, rund 45 s"]
    fn am_geraet_reisst_es_hoechstens_zweimal() {
        let (loecher, vorrat) = lauf_am_geraet(false);
        println!("wachsend: {loecher} Löcher, Vorrat bis {vorrat} ms");
        assert!(loecher <= 2, "{loecher}");
        assert!(vorrat >= 100, "{vorrat}");
        let (loecher, vorrat) = lauf_am_geraet(true);
        println!("klein: {loecher} Löcher, Vorrat bis {vorrat} ms");
        assert!(loecher >= 8, "{loecher}: Der Zähler sieht nichts");
        assert!(vorrat <= 24, "{vorrat}");
    }
}
