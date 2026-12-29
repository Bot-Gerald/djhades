//! Der Broker besitzt den einzigen Schedulerzugang. Cachepruefung,
//! Jobanmeldung und Ergebnisveroeffentlichung laufen unter einer kurzen
//! Koordinationssperre. Die eigentliche Closure und alle grossen Drops laufen
//! auf Tokios Blockingpool; der Audiocallback kennt diesen Typ nicht.

use std::any::{Any, TypeId};
use std::collections::BTreeMap;
use std::collections::btree_map::Entry;
use std::fmt;
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, Weak};
use std::time::Duration;

use tokio::sync::{Notify, OnceCell, oneshot};

use super::dateifassung::{BELEGT_SATZ, FASSUNG_ARBEIT_MAX_BYTES, Fassungsfehler};
use super::quellanker::Quellenhaltung;
use super::{
    Ablehnung, Bedarf, Cachebilanz, Grenzen, Haushalt, JobId, Jobklasse, Laufschein,
    RessourcenCache, RessourcenLeihe, Ressourcenart, Startentscheidung, VerbraucherId,
};

type GeteilterWert = Arc<dyn Any + Send + Sync>;
type GeteiltesErgebnis = Result<GeteilterWert, Brokerfehler>;
type Antwort = oneshot::Sender<GeteiltesErgebnis>;
type Arbeit = Box<
    dyn FnOnce(Laufschein) -> Result<Box<dyn VorbereitetesErgebnis>, Brokerfehler> + Send + 'static,
>;

/// Verschiebt die Zerstoerung nicht verwendeter Closures auf den Blockingpool.
/// Eine Closure darf grosse Analyseparameter oder Pufferanker capturen.
struct Arbeitsabfall(Option<Arbeit>);

impl Arbeitsabfall {
    fn neu(arbeit: Arbeit) -> Self {
        Self(Some(arbeit))
    }

    fn nehmen(&mut self) -> Arbeit {
        self.0.take().expect("Arbeit wird nur einmal uebernommen")
    }

    fn jetzt_freigeben(&mut self) {
        let Some(arbeit) = self.0.take() else {
            return;
        };
        tokio::task::spawn_blocking(move || drop(arbeit));
    }
}

impl Drop for Arbeitsabfall {
    fn drop(&mut self) {
        self.jetzt_freigeben();
    }
}

/// Ob eine Arbeit hinter Oberfläche und Zeichnen zurücksteht: Ausgeben, Analysieren und Modellarbeit. Was ein Deck oder
/// die sichtbare Welle mitbenutzen kann, bleibt oben: Sie dürfen einem laufenden Auftrag beitreten, und dessen Faden
/// hebt danach niemand mehr an. Ein Arrangement trägt je Auftrag seinen eigenen Schlüssel, dem tritt keiner bei.
fn tritt_zurueck(klasse: Jobklasse, art: Option<Ressourcenart>) -> bool {
    matches!(
        klasse,
        Jobklasse::Export | Jobklasse::Analyse | Jobklasse::Modell
    ) && matches!(
        art,
        None | Some(Ressourcenart::Analyse | Ressourcenart::Arrangement)
    )
}

/// Senkt den Vorrang des Fadens für eine Arbeit um eine Stufe und stellt ihn im `Drop` zurück, auch nach einem Panic:
/// Tokio nimmt denselben Faden für die nächste Arbeit, und die kann hörbares Vorladen sein. Auf einem freien Rechner
/// dauert die Arbeit gleich lang. Nicht der Hintergrundmodus von Windows, denn der drosselt auch die Platte.
struct Vorrangwaechter {
    gesenkt: bool,
}

impl Vorrangwaechter {
    fn neu(senken: bool) -> Self {
        Self {
            gesenkt: senken && setze_vorrang(VORRANG_DARUNTER),
        }
    }
}

impl Drop for Vorrangwaechter {
    fn drop(&mut self) {
        if self.gesenkt {
            setze_vorrang(VORRANG_NORMAL);
        }
    }
}

/// `THREAD_PRIORITY_BELOW_NORMAL` und `THREAD_PRIORITY_NORMAL`.
const VORRANG_DARUNTER: i32 = -1;
const VORRANG_NORMAL: i32 = 0;

/// Setzt den Vorrang des laufenden Fadens; `false`, wenn Windows ablehnt. Die beiden Aufrufe stehen hier selbst und nicht
/// aus der Crate `windows`, weil der Einzelbau des Kerns sie nicht kennt.
#[cfg(windows)]
pub(crate) fn setze_vorrang(stufe: i32) -> bool {
    // SAFETY: Pseudohandle des eigenen Fadens, das niemand schließt; eine unbekannte Stufe lehnt Windows nur ab.
    unsafe { SetThreadPriority(GetCurrentThread(), stufe) != 0 }
}

/// Der Vorrang des laufenden Fadens: 0 ist normal, -1 eine Stufe darunter. Wer für seinen Auftrag Helfer startet, gibt
/// ihn weiter, denn Windows startet jeden neuen Faden mit normalem Vorrang.
#[cfg(windows)]
pub(crate) fn vorrang() -> i32 {
    // SAFETY: Pseudohandle des eigenen Fadens, das niemand schließt.
    unsafe { GetThreadPriority(GetCurrentThread()) }
}

#[cfg(windows)]
#[link(name = "kernel32")]
unsafe extern "system" {
    fn GetCurrentThread() -> *mut core::ffi::c_void;
    fn GetThreadPriority(faden: *mut core::ffi::c_void) -> i32;
    fn SetThreadPriority(faden: *mut core::ffi::c_void, stufe: i32) -> i32;
}

#[cfg(not(windows))]
pub(crate) fn setze_vorrang(_stufe: i32) -> bool {
    false
}

#[cfg(not(windows))]
pub(crate) fn vorrang() -> i32 {
    VORRANG_NORMAL
}

/// Ergebnis einer Blocking-Closure samt tatsaechlich residenter Groesse.
pub struct Erzeugt<T> {
    pub wert: T,
    pub bytes: u64,
}

impl<T> Erzeugt<T> {
    pub fn neu(wert: T, bytes: u64) -> Self {
        Self { wert, bytes }
    }
}

#[derive(Clone, Debug, PartialEq, Eq)]
pub enum Brokerfehler {
    Abgewiesen(Ablehnung),
    Abgebrochen,
    Ueberholt,
    Arbeit(Arc<str>),
    Worker(Arc<str>),
    Cache(super::CacheAblehnung),
    Typkonflikt,
    ErgebniskanalGeschlossen,
    /// Ein anderes Programm hat die Quelle zum Schreiben offen, und auch die
    /// Wiederholungen von [`Laufzeitbroker::quelle_halten`] haben daran nichts
    /// geaendert: Die Arbeit wird abgelehnt.
    QuelleBelegt,
}

impl fmt::Display for Brokerfehler {
    fn fmt(&self, f: &mut fmt::Formatter<'_>) -> fmt::Result {
        match self {
            Self::QuelleBelegt => f.write_str(BELEGT_SATZ),
            Self::Abgewiesen(grund) => write!(f, "Auftrag abgewiesen: {grund:?}"),
            Self::Abgebrochen => f.write_str("Auftrag abgebrochen"),
            Self::Ueberholt => f.write_str("Auftrag durch neuere Absicht ersetzt"),
            Self::Arbeit(grund) => write!(f, "Arbeitsfehler: {grund}"),
            Self::Worker(grund) => write!(f, "Workerfehler: {grund}"),
            Self::Cache(grund) => write!(f, "Cacheaufnahme abgewiesen: {grund:?}"),
            Self::Typkonflikt => f.write_str("Ressourcenschluessel hat einen anderen Ergebnistyp"),
            Self::ErgebniskanalGeschlossen => f.write_str("Ergebniskanal unerwartet geschlossen"),
        }
    }
}

impl std::error::Error for Brokerfehler {}

trait VorbereitetesErgebnis: Send {
    fn veroeffentlichen(
        self: Box<Self>,
        cache: &RessourcenCache,
    ) -> Result<GeteilterWert, Brokerfehler>;
}

/// Ein nicht cachebares Ergebnis hat genau einen Empfaenger. Die Mutex macht
/// auch reine `Send`-Werte fuer den kurzen, typgeloeschten Transport durch den
/// bestehenden Antwortkanal geeignet; der Aufrufer nimmt den Wert anschliessend
/// wieder exklusiv heraus.
struct Einmalwert<T: Send + 'static>(Mutex<Option<T>>);

struct VorbereitetEinmalig<T: Send + 'static> {
    schein: Laufschein,
    wert: T,
}

impl<T: Send + 'static> VorbereitetesErgebnis for VorbereitetEinmalig<T> {
    fn veroeffentlichen(
        self: Box<Self>,
        _cache: &RessourcenCache,
    ) -> Result<GeteilterWert, Brokerfehler> {
        let Self { schein, wert } = *self;
        // Erst nach Rueckkehr der Nutzerclosure wird die Spitzenreservierung
        // freigegeben. Das Ergebnis wird weder resident noch im Cache gehalten.
        let abschluss = schein.abschliessen(0).map_err(|fehler| {
            if fehler == Ablehnung::Abgebrochen {
                Brokerfehler::Abgebrochen
            } else {
                Brokerfehler::Abgewiesen(fehler)
            }
        })?;
        drop(abschluss);
        Ok(Arc::new(Einmalwert(Mutex::new(Some(wert)))))
    }
}

struct Vorbereitet<T: Send + Sync + 'static> {
    schein: Laufschein,
    erzeugt: Erzeugt<T>,
}

impl<T: Send + Sync + 'static> VorbereitetesErgebnis for Vorbereitet<T> {
    fn veroeffentlichen(
        self: Box<Self>,
        cache: &RessourcenCache,
    ) -> Result<GeteilterWert, Brokerfehler> {
        let Self { schein, erzeugt } = *self;
        let abschluss = schein.abschliessen(erzeugt.bytes).map_err(|fehler| {
            if fehler == Ablehnung::Abgebrochen {
                Brokerfehler::Abgebrochen
            } else {
                Brokerfehler::Abgewiesen(fehler)
            }
        })?;
        let ergebnis = abschluss.mit_wert(erzeugt.wert).map_err(|fehler| {
            if fehler == Ablehnung::Abgebrochen {
                Brokerfehler::Abgebrochen
            } else {
                Brokerfehler::Abgewiesen(fehler)
            }
        })?;
        let leihe = cache.einsetzen(ergebnis).map_err(|fehler| {
            let grund = fehler.grund;
            // `fehler.ergebnis` faellt hier auf dem Blockingworker, niemals
            // im Audiocallback oder auf dem asynchronen Executor.
            drop(fehler.ergebnis);
            Brokerfehler::Cache(grund)
        })?;
        Ok(Arc::new(leihe))
    }
}

#[derive(Clone, Copy, Debug, PartialEq, Eq, PartialOrd, Ord)]
struct AnfrageId(u64);

struct Auftrag {
    ziel: Auftragsziel,
    // Ergebnistyp der angenommenen Originalclosure, auch waehrend des Wartens.
    typ: TypeId,
    arbeit: Option<Arbeit>,
    abonnenten: BTreeMap<VerbraucherId, BTreeMap<AnfrageId, Antwort>>,
}

#[derive(Clone)]
enum Auftragsziel {
    Cache(super::Ressourcenschluessel),
    Einmalig,
}

/// Per-Ressource-Barriere fuer die Luecke zwischen Haushaltsabschluss und
/// Cacheaufnahme. Nur gleichartige Anfragen warten; andere Ressourcen koennen
/// die globale Koordination waehrend einer teuren Verdraengung weiter nutzen.
struct Publikation {
    fertig: AtomicBool,
    wecken: Notify,
}

impl Publikation {
    fn neu() -> Self {
        Self {
            fertig: AtomicBool::new(false),
            wecken: Notify::new(),
        }
    }

    async fn warten(&self) {
        loop {
            let geweckt = self.wecken.notified();
            if self.fertig.load(Ordering::Acquire) {
                return;
            }
            geweckt.await;
        }
    }

    fn beenden(&self) {
        self.fertig.store(true, Ordering::Release);
        self.wecken.notify_waiters();
    }
}

struct GemerkteAbsicht {
    generation: u64,
    schluessel: super::Ressourcenschluessel,
    verbraucher: Option<VerbraucherId>,
    zuletzt: u64,
}

#[derive(Default)]
struct Koordination {
    naechste_anfrage: u64,
    absichts_uhr: u64,
    auftraege: BTreeMap<JobId, Auftrag>,
    anfragen: BTreeMap<AnfrageId, (JobId, VerbraucherId)>,
    verbraucher_jobs: BTreeMap<VerbraucherId, JobId>,
    absichten: BTreeMap<String, GemerkteAbsicht>,
    publikationen: BTreeMap<super::Ressourcenschluessel, Arc<Publikation>>,
}

#[derive(Default)]
struct Zaehler {
    cachetreffer: AtomicU64,
    worker_gestartet: AtomicU64,
    worker_cachebar_gestartet: AtomicU64,
    worker_erfolgreich: AtomicU64,
    worker_fehler: AtomicU64,
    anfragen_abgebrochen: AtomicU64,
    anfragen_ueberholt: AtomicU64,
    /// Start und wirkliches Ende der Worker je Ressourcenart (Stelle =
    /// [`super::Ressourcenart::index`]), die letzte Stelle fuer Einmalarbeit ohne Ergebnisschluessel.
    je_art: [Artzaehler; WORKERARTEN],
}

/// Zahl der Stellen in [`Zaehler::je_art`]: jede Ressourcenart und eine fuer Einmalarbeit.
pub const WORKERARTEN: usize = super::RESSOURCENARTEN + 1;
/// Die Stelle der Einmalarbeit (Export, Projekt-I/O, Quellenhaltung, Trennung) in den Workerzaehlern.
pub const WORKERART_EINMALIG: usize = super::RESSOURCENARTEN;

/// Der Drahtname einer Stelle in den Workerzaehlern.
pub fn workerart_name(index: usize) -> &'static str {
    super::Ressourcenart::ALLE
        .get(index)
        .map_or("einmalig", |art| art.drahtname())
}

#[derive(Default)]
struct Artzaehler {
    gestartet: AtomicU64,
    beendet: AtomicU64,
    abgebrochen: AtomicU64,
    fehler: AtomicU64,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
enum Workerausgang {
    Erfolgreich,
    Abgebrochen,
    Fehler,
}

/// Die Workerzaehler einer Art, gelesen. `abgebrochen` und `fehler` sind Teilmengen von `beendet`.
#[derive(Clone, Copy, Debug, Default, PartialEq, Eq)]
pub struct Workerstand {
    pub gestartet: u64,
    pub beendet: u64,
    pub abgebrochen: u64,
    pub fehler: u64,
}

impl Workerstand {
    pub fn laufend(&self) -> u64 {
        self.gestartet.saturating_sub(self.beendet)
    }
}

impl Zaehler {
    fn worker_je_art(&self) -> [Workerstand; WORKERARTEN] {
        std::array::from_fn(|i| {
            let z = &self.je_art[i];
            // Das Ende zuerst lesen: Ein Start, der zwischen beiden Ladevorgaengen faellt, macht `laufend` hoechstens
            // um eins zu gross, nie negativ.
            let beendet = z.beendet.load(Ordering::Acquire);
            Workerstand {
                gestartet: z.gestartet.load(Ordering::Acquire),
                beendet,
                abgebrochen: z.abgebrochen.load(Ordering::Relaxed),
                fehler: z.fehler.load(Ordering::Relaxed),
            }
        })
    }

    fn workerende(&self, art: usize, ausgang: Workerausgang) {
        let z = &self.je_art[art];
        match ausgang {
            Workerausgang::Erfolgreich => {}
            Workerausgang::Abgebrochen => {
                z.abgebrochen.fetch_add(1, Ordering::Relaxed);
            }
            Workerausgang::Fehler => {
                z.fehler.fetch_add(1, Ordering::Relaxed);
            }
        }
        z.beendet.fetch_add(1, Ordering::Release);
    }
}

/// Wie oft [`Laufzeitbroker::quelle_halten`] nach einem fremden Schreiber noch einmal versucht, den
/// Griff zu nehmen — und wie lange es davor wartet. Drei Wiederholungen im Abstand von 500 ms: Ein
/// Programm, das nur kurz speichert, ist dann fertig. Das Warten ist ein asynchroner Schlaf, kein
/// belegter Worker.
pub(crate) const HALTEN_WIEDERHOLUNGEN: u32 = 3;
pub(crate) const HALTEN_PAUSE: Duration = Duration::from_millis(500);

/// Im Betrieb immer `false`.
fn halten_ohne_wiederholung() -> bool {
    #[cfg(test)]
    {
        super::mutanten::aktiv("halten_ohne_wiederholung")
    }
    #[cfg(not(test))]
    {
        false
    }
}

/// Im Betrieb immer `false`.
fn workerende_vor_join() -> bool {
    #[cfg(test)]
    {
        super::mutanten::aktiv("workerende_vor_join")
    }
    #[cfg(not(test))]
    {
        false
    }
}

#[derive(Default)]
struct Fassungslauf {
    ergebnis: OnceCell<Result<Quellenhaltung, Brokerfehler>>,
}

struct Inneres {
    haushalt: Haushalt,
    cache: RessourcenCache,
    koordination: Mutex<Koordination>,
    /// Die Fassungsbestimmungen, die gerade laufen.
    fassungen: Mutex<BTreeMap<PathBuf, Weak<Fassungslauf>>>,
    wecken: Arc<Notify>,
    dispatcher_gestartet: AtomicBool,
    anfragen_max: usize,
    absichten_max: usize,
    /// Aus den Grenzen uebernommen, damit die Bilanz es ohne Haushaltssperre
    /// mitliefern kann. Grenzen sind nach `Haushalt::neu` unveraenderlich.
    kalibriert_b: bool,
    zaehler: Zaehler,
}

/// Eine Prozessinstanz fuer alle schweren Tokio-/Blockingarbeiten.
#[derive(Clone)]
pub struct Laufzeitbroker {
    inneres: Arc<Inneres>,
}

#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Brokerbilanz {
    pub cachetreffer: u64,
    pub worker_gestartet: u64,
    /// Begonnene cachebare Ressourcenaufträge; Einmaljobs wie Quellenhaltung fehlen.
    pub worker_cachebar_gestartet: u64,
    pub worker_erfolgreich: u64,
    pub worker_fehler: u64,
    pub anfragen_abgebrochen: u64,
    pub anfragen_ueberholt: u64,
    pub offene_anfragen: usize,
    pub registrierte_auftraege: usize,
    pub gemerkte_absichten: usize,
    pub laufende_publikationen: usize,
    pub kalibriert_b: bool,
}

/// Belegung im Steuerpfad, keine Prozess-RAM- oder Callbackmessung. Haushalt und
/// Cache werden jeweils unter ihrer eigenen kurzen Sperre gelesen; zwischen beiden
/// Teilstaenden koennen Jobs oder Leihen wechseln. Spitzen gibt es nur in der
/// getrennten Bilanz (`getrennt`, `gepinnt_bytes`).
#[derive(Clone, Copy, Debug, PartialEq, Eq)]
pub struct Haushaltsdiagnose {
    pub offen: usize,
    pub wartend: usize,
    pub laufend: usize,
    pub verbraucher: usize,
    pub cpu_belegt: u16,
    pub io_belegt: u16,
    /// Enthaelt bereits die residenten Ergebnisse; Cachebytes nicht addieren.
    pub bytes_belegt: u64,
    pub bytes_resident: u64,
    /// Unbekannt, falls der gelesene Haushalt resident > belegt ausweist.
    pub arbeits_bytes_reserviert: Option<u64>,
    pub cache_eintraege: usize,
    /// Cacheeintraege mit mindestens einer externen Leihe, keine Leihenzahl.
    pub cache_gepinnt: usize,
    /// Die Live-Reserve, aus demselben Haushaltssnapshot wie die acht Felder oben.
    pub reserve: super::Reservebild,
    /// Warteschlange, Arbeitsraum, Ergebnispuffer und Einzelauftrag je Klasse, mit Spitze — aus demselben
    /// Haushaltssnapshot wie die acht Felder oben.
    pub getrennt: super::Bilanzbuch,
    /// Gepinnte Bytes je Klasse, mit Spitze — aus dem Cachesnapshot.
    pub gepinnt_bytes: super::Pinbuch,
    /// Start und wirkliches Ende der Worker je Ressourcenart (letzte Stelle: Einmalarbeit).
    pub worker_je_art: [Workerstand; WORKERARTEN],
    pub worker_erfolgreich: u64,
    pub worker_fehler: u64,
    pub anfragen_abgebrochen: u64,
    pub anfragen_ueberholt: u64,
}

impl Haushaltsdiagnose {
    fn aus_bilanzen(
        haushalt: super::Bilanz,
        reserve: super::Reservebild,
        cache: Cachebilanz,
        zaehler: &Zaehler,
    ) -> Self {
        Self {
            reserve,
            getrennt: haushalt.getrennt,
            gepinnt_bytes: cache.gepinnt_bytes,
            worker_je_art: zaehler.worker_je_art(),
            worker_erfolgreich: zaehler.worker_erfolgreich.load(Ordering::Relaxed),
            worker_fehler: zaehler.worker_fehler.load(Ordering::Relaxed),
            anfragen_abgebrochen: zaehler.anfragen_abgebrochen.load(Ordering::Relaxed),
            anfragen_ueberholt: zaehler.anfragen_ueberholt.load(Ordering::Relaxed),
            offen: haushalt.offen,
            wartend: haushalt.wartend,
            laufend: haushalt.laufend,
            verbraucher: haushalt.verbraucher,
            cpu_belegt: haushalt.cpu_belegt,
            io_belegt: haushalt.io_belegt,
            bytes_belegt: haushalt.bytes_belegt,
            bytes_resident: haushalt.bytes_resident,
            arbeits_bytes_reserviert: haushalt.bytes_belegt.checked_sub(haushalt.bytes_resident),
            cache_eintraege: cache.eintraege,
            cache_gepinnt: cache.gepinnt,
        }
    }
}

enum Registrierung {
    Publikation(Arc<Publikation>),
    Anfrage {
        anfrage: AnfrageId,
        empfaenger: oneshot::Receiver<GeteiltesErgebnis>,
    },
}

impl Laufzeitbroker {
    pub fn neu(grenzen: Grenzen) -> Result<Self, Ablehnung> {
        Self::mit_haushalt(Haushalt::neu(grenzen)?)
    }

    pub fn mit_haushalt(haushalt: Haushalt) -> Result<Self, Ablehnung> {
        let grenzen = haushalt.grenzen();
        let anfragen_max = grenzen.offene_verbraucher;
        let absichten_max = grenzen.gemerkte_absichten;
        let cache = haushalt.cache();
        Ok(Self {
            inneres: Arc::new(Inneres {
                haushalt,
                cache,
                koordination: Mutex::new(Koordination::default()),
                fassungen: Mutex::new(BTreeMap::new()),
                wecken: Arc::new(Notify::new()),
                dispatcher_gestartet: AtomicBool::new(false),
                anfragen_max,
                absichten_max,
                kalibriert_b: grenzen.kalibriert_b,
                zaehler: Zaehler::default(),
            }),
        })
    }

    #[cfg(test)]
    pub fn speicherschonend() -> Self {
        Self::neu(Grenzen::speicherschonend()).expect("eingebautes Profil ist gueltig")
    }

    pub fn haushalt(&self) -> &Haushalt {
        &self.inneres.haushalt
    }

    pub fn bilanz(&self) -> Brokerbilanz {
        let koordination = self
            .inneres
            .koordination
            .lock()
            .unwrap_or_else(|e| e.into_inner());
        Brokerbilanz {
            cachetreffer: self.inneres.zaehler.cachetreffer.load(Ordering::Relaxed),
            worker_gestartet: self
                .inneres
                .zaehler
                .worker_gestartet
                .load(Ordering::Relaxed),
            worker_cachebar_gestartet: self
                .inneres
                .zaehler
                .worker_cachebar_gestartet
                .load(Ordering::Relaxed),
            worker_erfolgreich: self
                .inneres
                .zaehler
                .worker_erfolgreich
                .load(Ordering::Relaxed),
            worker_fehler: self.inneres.zaehler.worker_fehler.load(Ordering::Relaxed),
            anfragen_abgebrochen: self
                .inneres
                .zaehler
                .anfragen_abgebrochen
                .load(Ordering::Relaxed),
            anfragen_ueberholt: self
                .inneres
                .zaehler
                .anfragen_ueberholt
                .load(Ordering::Relaxed),
            offene_anfragen: koordination.anfragen.len(),
            registrierte_auftraege: koordination.auftraege.len(),
            gemerkte_absichten: koordination.absichten.len(),
            laufende_publikationen: koordination.publikationen.len(),
            kalibriert_b: self.inneres.kalibriert_b,
        }
    }

    /// Die Abfrage haelt nur dessen kurze Metadatensperre und bewegt oder zerstoert
    /// keine Werte.
    pub fn cachebilanz(&self) -> Cachebilanz {
        self.inneres.cache.bilanz()
    }

    /// Momentaufnahme fuer den Steuerpfad. Keine Sperre im Audiocallback.
    pub fn haushaltsdiagnose(&self) -> Haushaltsdiagnose {
        let (haushalt, reserve) = self.inneres.haushalt.bilanz_und_reserve();
        let cache = self.inneres.cache.bilanz();
        Haushaltsdiagnose::aus_bilanzen(haushalt, reserve, cache, &self.inneres.zaehler)
    }

    /// Verwirft die bisherige Arbeit eines Bedienbereichs ohne einen neuen
    /// Auftrag zu erzeugen, etwa beim Entladen eines Decks. Bei geteilter
    /// Arbeit wird nur dieser Verbraucher entfernt; der Produzent laeuft fuer
    /// verbleibende Verbraucher weiter.
    ///
    /// Auch Einmalarbeit ([`Self::ausfuehren`]) mit Absicht wird getroffen.
    pub fn absicht_verwerfen(&self, absicht: super::Absicht) -> Result<bool, Brokerfehler> {
        if absicht.bereich.trim().is_empty()
            || absicht.bereich.len() > 128
            || absicht.generation == 0
        {
            return Err(Brokerfehler::Abgewiesen(Ablehnung::UngueltigerBedarf));
        }

        let (antworten, verworfen) = {
            let mut koordination = self
                .inneres
                .koordination
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            let vorhanden = koordination
                .absichten
                .get(&absicht.bereich)
                .map(|alt| (alt.generation, alt.verbraucher));
            if let Some((generation, _)) = vorhanden
                && generation > absicht.generation
            {
                return Err(Brokerfehler::Abgewiesen(Ablehnung::UeberholteAbsicht));
            }
            // Pruefung und Abbruch der Einmalarbeit unter der Haushaltssperre;
            // ein Fehler aendert weder Haushalt noch Koordination.
            let einmal = self
                .inneres
                .haushalt
                .einmal_absicht_abbrechen(&absicht)
                .map_err(Brokerfehler::Abgewiesen)?;
            let verbraucher = vorhanden.and_then(|(_, verbraucher)| verbraucher);
            let mut antworten = if let Some(verbraucher) = verbraucher {
                let _ = self.inneres.haushalt.verbraucher_abbrechen(verbraucher);
                entferne_verbraucher(&mut koordination, verbraucher, None)
            } else {
                Vec::new()
            };
            if let Some(einmal) = einmal {
                antworten.extend(entferne_verbraucher(&mut koordination, einmal, None));
            }
            if vorhanden.is_some() {
                let takt = naechster_absichtstakt(&mut koordination);
                if let Some(gemerkt) = koordination.absichten.get_mut(&absicht.bereich) {
                    gemerkt.generation = absicht.generation;
                    gemerkt.verbraucher = None;
                    gemerkt.zuletzt = takt;
                }
            }
            (antworten, verbraucher.is_some() || einmal.is_some())
        };
        if !antworten.is_empty() {
            self.inneres
                .zaehler
                .anfragen_ueberholt
                .fetch_add(antworten.len() as u64, Ordering::Relaxed);
        }
        for antwort in antworten {
            let _ = antwort.send(Err(Brokerfehler::Ueberholt));
        }
        self.inneres.wecken.notify_one();
        Ok(verworfen)
    }

    /// Fordert eine cachebare Ressource an. Wird diese Zukunft abgebrochen,
    /// meldet ihre Drop-Wache genau diesen Abonnenten ab.
    pub async fn anfordern<T, F, E>(
        &self,
        bedarf: Bedarf,
        arbeit: F,
    ) -> Result<RessourcenLeihe<T>, Brokerfehler>
    where
        T: Send + Sync + 'static,
        F: FnOnce(&Laufschein) -> Result<Erzeugt<T>, E> + Send + 'static,
        E: fmt::Display,
    {
        self.dispatcher_sicherstellen();
        self.inneres
            .haushalt
            .bedarf_pruefen(&bedarf)
            .map_err(Brokerfehler::Abgewiesen)?;
        let Some(schluessel) = bedarf.ergebnis.clone() else {
            return Err(Brokerfehler::Abgewiesen(
                Ablehnung::OhneRessourcenschluessel,
            ));
        };
        let absicht = bedarf.absicht.clone();
        let mut arbeitsabfall = Arbeitsabfall::neu(Box::new(move |schein| {
            if schein.soll_abbrechen() {
                return Err(Brokerfehler::Abgebrochen);
            }
            let erzeugt = arbeit(&schein)
                .map_err(|fehler| Brokerfehler::Arbeit(Arc::from(fehler.to_string())))?;
            if schein.soll_abbrechen() {
                drop(erzeugt);
                return Err(Brokerfehler::Abgebrochen);
            }
            Ok(Box::new(Vorbereitet { schein, erzeugt }))
        }));
        let (anfrage, empfaenger) = loop {
            let registrierung = {
                let mut koordination = self
                    .inneres
                    .koordination
                    .lock()
                    .unwrap_or_else(|e| e.into_inner());

                if let Some(publikation) = koordination.publikationen.get(&schluessel) {
                    Registrierung::Publikation(Arc::clone(publikation))
                } else {
                    // Alle Fehler vor der verbindlichen Absichtsumschaltung.
                    // Die Koordination bleibt auch durch die echte atomare
                    // Haushaltanmeldung gehalten; ein Preflight allein reicht nicht.
                    let alter_verbraucher = if let Some(absicht) = &absicht {
                        let vorhanden = koordination.absichten.get(&absicht.bereich);
                        if let Some(alt) = vorhanden {
                            if alt.generation > absicht.generation {
                                return Err(Brokerfehler::Abgewiesen(Ablehnung::UeberholteAbsicht));
                            }
                            if alt.generation == absicht.generation && alt.schluessel != schluessel
                            {
                                return Err(Brokerfehler::Abgewiesen(
                                    Ablehnung::UnvereinbarerGeteilterBedarf,
                                ));
                            }
                            if alt.generation < absicht.generation {
                                alt.verbraucher
                            } else {
                                None
                            }
                        } else {
                            None
                        }
                    } else {
                        None
                    };
                    let absichtsplatz = if let Some(absicht) = &absicht
                        && !koordination.absichten.contains_key(&absicht.bereich)
                    {
                        absichtsplatz_pruefen(&koordination, self.inneres.absichten_max)?
                    } else {
                        None
                    };
                    if koordination.auftraege.values().any(|auftrag| {
                        matches!(&auftrag.ziel, Auftragsziel::Cache(key) if key == &schluessel)
                            && auftrag.typ != TypeId::of::<T>()
                    }) {
                        return Err(Brokerfehler::Typkonflikt);
                    }
                    let cachetreffer = self.inneres.cache.holen::<T>(&schluessel);
                    if cachetreffer.is_none() && self.inneres.cache.enthaelt(&schluessel) {
                        return Err(Brokerfehler::Typkonflikt);
                    }
                    let (anmeldung, naechste_anfrage) = if cachetreffer.is_some() {
                        (None, None)
                    } else {
                        let ersetzte_anfragen = alter_verbraucher
                            .and_then(|alt| {
                                koordination
                                    .verbraucher_jobs
                                    .get(&alt)
                                    .and_then(|job| koordination.auftraege.get(job))
                                    .and_then(|a| a.abonnenten.get(&alt))
                            })
                            .map_or(0, BTreeMap::len);
                        if koordination
                            .anfragen
                            .len()
                            .saturating_sub(ersetzte_anfragen)
                            >= self.inneres.anfragen_max
                        {
                            return Err(Brokerfehler::Abgewiesen(Ablehnung::VerbraucherlisteVoll));
                        }
                        let nummer = koordination
                            .naechste_anfrage
                            .checked_add(1)
                            .ok_or(Brokerfehler::Abgewiesen(Ablehnung::KennungenErschoepft))?;
                        let angenommen = self
                            .inneres
                            .haushalt
                            .anmelden(bedarf.clone())
                            .map_err(Brokerfehler::Abgewiesen)?;
                        (Some(angenommen), Some(nummer))
                    };

                    // Erst die wirkliche Annahme ersetzt den alten Verbraucher.
                    // Bei gleichem Produzenten erhaelt der Haushalt dessen
                    // Verbraucher und Worker; nur die alten Antworten enden.
                    let haushalt_alt = anmeldung.and_then(|a| a.ersetzter_verbraucher);
                    let zusaetzlich_alt =
                        haushalt_alt.filter(|alt| Some(*alt) != alter_verbraucher);
                    let mut ueberholte_antworten = Vec::new();
                    for alt in [alter_verbraucher, zusaetzlich_alt].into_iter().flatten() {
                        if anmeldung.is_none_or(|a| {
                            a.verbraucher != alt && a.ersetzter_verbraucher != Some(alt)
                        }) {
                            let _ = self.inneres.haushalt.verbraucher_abbrechen(alt);
                        }
                        ueberholte_antworten.extend(entferne_verbraucher(
                            &mut koordination,
                            alt,
                            anmeldung.map(|a| a.job),
                        ));
                    }
                    if let Some(absicht) = &absicht {
                        if let Some(platz) = absichtsplatz {
                            koordination.absichten.remove(&platz);
                        }
                        let takt = naechster_absichtstakt(&mut koordination);
                        koordination.absichten.insert(
                            absicht.bereich.clone(),
                            GemerkteAbsicht {
                                generation: absicht.generation,
                                schluessel: schluessel.clone(),
                                verbraucher: anmeldung.map(|a| a.verbraucher),
                                zuletzt: takt,
                            },
                        );
                    }
                    if !ueberholte_antworten.is_empty() {
                        self.inneres
                            .zaehler
                            .anfragen_ueberholt
                            .fetch_add(ueberholte_antworten.len() as u64, Ordering::Relaxed);
                    }
                    for antwort in ueberholte_antworten {
                        let _ = antwort.send(Err(Brokerfehler::Ueberholt));
                    }
                    if let Some(leihe) = cachetreffer {
                        self.inneres
                            .zaehler
                            .cachetreffer
                            .fetch_add(1, Ordering::Relaxed);
                        return Ok(leihe);
                    }
                    let anmeldung = anmeldung.expect("angenommene Anfrage ohne Cachetreffer");
                    #[cfg(test)]
                    super::trace::ereignis(|| {
                        format!(
                            "anmeldung {:016x}: job {} verbraucher {} ({}) bereich {}",
                            schluessel.parameter_digest,
                            anmeldung.job.0,
                            anmeldung.verbraucher.0,
                            if anmeldung.geteilter_produzent {
                                "geteilt"
                            } else {
                                "neuer Auftrag"
                            },
                            absicht.as_ref().map_or("-", |a| a.bereich.as_str())
                        )
                    });
                    koordination.naechste_anfrage =
                        naechste_anfrage.expect("angenommene Anfrage hat Kennung");
                    let anfrage = AnfrageId(koordination.naechste_anfrage);
                    let (sender, empfaenger) = oneshot::channel();
                    let eintrag = match koordination.auftraege.entry(anmeldung.job) {
                        Entry::Vacant(frei) => frei.insert(Auftrag {
                            ziel: Auftragsziel::Cache(schluessel.clone()),
                            typ: TypeId::of::<T>(),
                            arbeit: Some(arbeitsabfall.nehmen()),
                            abonnenten: BTreeMap::new(),
                        }),
                        Entry::Occupied(belegt) => belegt.into_mut(),
                    };
                    eintrag
                        .abonnenten
                        .entry(anmeldung.verbraucher)
                        .or_default()
                        .insert(anfrage, sender);
                    koordination
                        .anfragen
                        .insert(anfrage, (anmeldung.job, anmeldung.verbraucher));
                    koordination
                        .verbraucher_jobs
                        .insert(anmeldung.verbraucher, anmeldung.job);
                    Registrierung::Anfrage {
                        anfrage,
                        empfaenger,
                    }
                }
            };
            match registrierung {
                Registrierung::Publikation(publikation) => publikation.warten().await,
                Registrierung::Anfrage {
                    anfrage,
                    empfaenger,
                } => break (anfrage, empfaenger),
            }
        };
        // Bei Deduplizierung bleibt die zweite Closure unbenutzt. Sie kann
        // grosse Captures besitzen und wird deshalb erst nach Freigabe der
        // Koordinationssperre auf dem Blockingpool zerstoert.
        arbeitsabfall.jetzt_freigeben();
        self.inneres.wecken.notify_one();

        let mut wache = Anfragewache {
            inneres: Arc::clone(&self.inneres),
            anfrage: Some(anfrage),
        };
        let ergebnis = empfaenger
            .await
            .map_err(|_| Brokerfehler::ErgebniskanalGeschlossen)?;
        wache.anfrage = None;
        let wert = ergebnis?;
        let typisiert =
            Arc::downcast::<RessourcenLeihe<T>>(wert).map_err(|_| Brokerfehler::Typkonflikt)?;
        Ok((*typisiert).clone())
    }

    /// Wie [`Self::anfordern`], unter einem Halter: Was die Arbeit liest, haelt der Worker selbst, bis
    /// er endet.
    ///
    /// Der Halter zieht in die Closure des Auftrags und faellt mit ihr: am Ende der Arbeit im Worker.
    pub async fn anfordern_haltend<H, T, F, E>(
        &self,
        halter: H,
        bedarf: Bedarf,
        arbeit: F,
    ) -> Result<RessourcenLeihe<T>, Brokerfehler>
    where
        H: Send + 'static,
        T: Send + Sync + 'static,
        F: FnOnce(&Laufschein) -> Result<Erzeugt<T>, E> + Send + 'static,
        E: fmt::Display,
    {
        self.anfordern(bedarf, move |schein| {
            // Ein benanntes Binding, kein `_`.
            let _halter = halter;
            arbeit(schein)
        })
        .await
    }

    /// Fuehrt einen einzelnen, nicht cachebaren Auftrag unter demselben
    /// Haushalt und Dispatcher wie [`Self::anfordern`] aus.
    ///
    /// Diese Fassung ist fuer Seiteneffekte wie Projekt-I/O und Export bestimmt. Jeder
    /// Aufruf erzeugt einen eigenen Job; Arbeit und Ergebnis werden weder dedupliziert
    /// noch im Ressourcen-Cache abgelegt.
    pub async fn ausfuehren<T, F, E>(&self, bedarf: Bedarf, arbeit: F) -> Result<T, Brokerfehler>
    where
        T: Send + 'static,
        F: FnOnce(&Laufschein) -> Result<T, E> + Send + 'static,
        E: fmt::Display,
    {
        self.dispatcher_sicherstellen();
        self.inneres
            .haushalt
            .bedarf_pruefen(&bedarf)
            .map_err(Brokerfehler::Abgewiesen)?;
        if bedarf.ergebnis.is_some() || bedarf.bytes_ergebnis_max != 0 {
            return Err(Brokerfehler::Abgewiesen(Ablehnung::UngueltigerBedarf));
        }

        let mut arbeitsabfall = Arbeitsabfall::neu(Box::new(move |schein| {
            if schein.soll_abbrechen() {
                return Err(Brokerfehler::Abgebrochen);
            }
            let wert = arbeit(&schein)
                .map_err(|fehler| Brokerfehler::Arbeit(Arc::from(fehler.to_string())))?;
            if schein.soll_abbrechen() {
                drop(wert);
                return Err(Brokerfehler::Abgebrochen);
            }
            Ok(Box::new(VorbereitetEinmalig { schein, wert }))
        }));

        let (anfrage, empfaenger) = {
            let mut koordination = self
                .inneres
                .koordination
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            if koordination.anfragen.len() >= self.inneres.anfragen_max {
                return Err(Brokerfehler::Abgewiesen(Ablehnung::VerbraucherlisteVoll));
            }

            let nummer = koordination
                .naechste_anfrage
                .checked_add(1)
                .ok_or(Brokerfehler::Abgewiesen(Ablehnung::KennungenErschoepft))?;
            // Einmalarbeit darf keinen Verbraucher teilen, auch nicht kurz
            // vor ihrer Ablehnung dessen Klasse/Absicht veraendern.
            let anmeldung = self
                .inneres
                .haushalt
                .anmelden_einmal(bedarf)
                .map_err(Brokerfehler::Abgewiesen)?;

            let ueberholte_antworten = anmeldung
                .ersetzter_verbraucher
                .map(|alt| entferne_verbraucher(&mut koordination, alt, None))
                .unwrap_or_default();
            if !ueberholte_antworten.is_empty() {
                self.inneres
                    .zaehler
                    .anfragen_ueberholt
                    .fetch_add(ueberholte_antworten.len() as u64, Ordering::Relaxed);
            }
            for antwort in ueberholte_antworten {
                let _ = antwort.send(Err(Brokerfehler::Ueberholt));
            }

            koordination.naechste_anfrage = nummer;
            let anfrage = AnfrageId(koordination.naechste_anfrage);
            let (sender, empfaenger) = oneshot::channel();
            let auftrag = match koordination.auftraege.entry(anmeldung.job) {
                Entry::Vacant(frei) => frei.insert(Auftrag {
                    ziel: Auftragsziel::Einmalig,
                    typ: TypeId::of::<T>(),
                    arbeit: Some(arbeitsabfall.nehmen()),
                    abonnenten: BTreeMap::new(),
                }),
                Entry::Occupied(_) => {
                    unreachable!("nichtteilbare Haushaltannahme vergibt einen neuen Job")
                }
            };
            auftrag
                .abonnenten
                .entry(anmeldung.verbraucher)
                .or_default()
                .insert(anfrage, sender);
            koordination
                .anfragen
                .insert(anfrage, (anmeldung.job, anmeldung.verbraucher));
            koordination
                .verbraucher_jobs
                .insert(anmeldung.verbraucher, anmeldung.job);
            (anfrage, empfaenger)
        };

        // Normal nur bei einer vor Spawn abgewiesenen Anfrage belegt. Der
        // grosse Capture faellt wie beim Cachepfad auf dem Blockingpool.
        arbeitsabfall.jetzt_freigeben();
        self.inneres.wecken.notify_one();

        let mut wache = Anfragewache {
            inneres: Arc::clone(&self.inneres),
            anfrage: Some(anfrage),
        };
        let ergebnis = empfaenger
            .await
            .map_err(|_| Brokerfehler::ErgebniskanalGeschlossen)?;
        wache.anfrage = None;
        let wert = ergebnis?;
        let einmalig =
            Arc::downcast::<Einmalwert<T>>(wert).map_err(|_| Brokerfehler::Typkonflikt)?;
        einmalig
            .0
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .take()
            .ok_or(Brokerfehler::Typkonflikt)
    }

    /// Haelt eine Quelle fuer die Dauer der Arbeit des Aufrufers und bestimmt ihre
    /// [`super::dateifassung::Dateifassung`] unter diesem Griff.
    ///
    /// Der Aufrufer behaelt die zurueckgegebene [`Quellenhaltung`], solange er
    /// Quellbytes liest — ein Wellen-, Analyse- oder Exportjob fuer die Dauer des Jobs,
    /// das Deck, solange die Quelle geladen ist. Solange sie lebt, kann niemand sonst
    /// in die Datei schreiben (`quellanker.rs`); sie loslassen gibt die Datei frei.
    pub async fn quelle_halten(
        &self,
        pfad: &Path,
        klasse: Jobklasse,
    ) -> Result<Quellenhaltung, Brokerfehler> {
        let lauf = self.inneres.fassungslauf(pfad);
        let ergebnis = lauf
            .ergebnis
            .get_or_init(|| self.halten_im_worker(pfad.to_path_buf(), klasse))
            .await
            .clone();
        self.inneres.fassungslauf_beenden(pfad, &lauf);
        ergebnis
    }

    async fn halten_im_worker(
        &self,
        pfad: PathBuf,
        klasse: Jobklasse,
    ) -> Result<Quellenhaltung, Brokerfehler> {
        let mut wiederholt = 0;
        loop {
            let versuchspfad = pfad.clone();
            let bedarf = Bedarf {
                klasse,
                cpu_einheiten: 1,
                io_einheiten: 1,
                bytes_spitze: FASSUNG_ARBEIT_MAX_BYTES,
                bytes_ergebnis_max: 0,
                ergebnis: None,
                absicht: None,
            };
            // `None` heisst „belegt“ und ist kein Fehler des Jobs: Der Haushalt
            // zaehlt einen kurzen, sauberen Versuch, und das Warten davor und
            // danach geschieht hier, im Async, nicht in einem belegten Worker.
            let versuch = self
                .ausfuehren(bedarf, move |schein| {
                    match Quellenhaltung::nehmen(&versuchspfad, &mut || schein.soll_abbrechen()) {
                        Ok(haltung) => Ok(Some(haltung)),
                        Err(Fassungsfehler::Belegt) => Ok(None),
                        Err(anderes) => Err(anderes),
                    }
                })
                .await?;
            match versuch {
                Some(haltung) => return Ok(haltung),
                None if wiederholt < HALTEN_WIEDERHOLUNGEN && !halten_ohne_wiederholung() => {
                    wiederholt += 1;
                    tokio::time::sleep(HALTEN_PAUSE).await;
                }
                None => return Err(Brokerfehler::QuelleBelegt),
            }
        }
    }

    fn dispatcher_sicherstellen(&self) {
        if self
            .inneres
            .dispatcher_gestartet
            .compare_exchange(false, true, Ordering::AcqRel, Ordering::Acquire)
            .is_err()
        {
            return;
        }
        let schwach = Arc::downgrade(&self.inneres);
        let wecken = Arc::clone(&self.inneres.wecken);
        tokio::spawn(async move {
            loop {
                // Vor dem Scannen erzeugt: Ein Weckruf zwischen Scan und
                // await bleibt als Notify-Permit erhalten.
                let geweckt = wecken.notified();
                let Some(inneres) = schwach.upgrade() else {
                    return;
                };
                inneres.starte_bereite_auftraege();
                drop(inneres);
                geweckt.await;
            }
        });
    }
}

impl Inneres {
    /// Der laufende Lauf dieser Quelle — oder ein neuer, wenn keiner lebt. Die
    /// Karte haelt nur schwache Verweise: Ein Lauf, den alle Aufrufer
    /// verlassen haben (jeder hat seine Future fallen lassen), verschwindet mit
    /// ihnen und blockiert die naechste Anfrage nicht.
    fn fassungslauf(&self, pfad: &Path) -> Arc<Fassungslauf> {
        let mut karte = self.fassungen.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(lauf) = karte.get(pfad).and_then(Weak::upgrade) {
            return lauf;
        }
        // Tote Eintraege nebenbei wegraeumen, damit die Karte nicht waechst.
        if karte.len() >= 64 {
            karte.retain(|_, schwach| schwach.strong_count() > 0);
        }
        let lauf = Arc::new(Fassungslauf::default());
        karte.insert(pfad.to_path_buf(), Arc::downgrade(&lauf));
        lauf
    }

    /// Nimmt den Lauf aus der Karte, wenn er noch der eingetragene ist: Das
    /// naechste `quelle_halten` haelt und bestimmt neu, statt ein altes Ergebnis
    /// (und dessen Lease) zu teilen.
    fn fassungslauf_beenden(&self, pfad: &Path, lauf: &Arc<Fassungslauf>) {
        let mut karte = self.fassungen.lock().unwrap_or_else(|e| e.into_inner());
        if karte
            .get(pfad)
            .is_some_and(|schwach| std::ptr::eq(schwach.as_ptr(), Arc::as_ptr(lauf)))
        {
            karte.remove(pfad);
        }
    }

    fn starte_bereite_auftraege(self: &Arc<Self>) {
        loop {
            let start = {
                let mut koordination = self.koordination.lock().unwrap_or_else(|e| e.into_inner());
                match self.haushalt.naechster() {
                    Startentscheidung::Gestartet(schein) => {
                        let job = schein.id();
                        let auftrag = koordination.auftraege.get_mut(&job);
                        let cachebar = auftrag
                            .as_ref()
                            .is_some_and(|a| matches!(&a.ziel, Auftragsziel::Cache(_)));
                        // Die Stelle in den Workerzaehlern — die Ressourcenart des Ergebnisses, sonst
                        // Einmalarbeit.
                        let ressource = match auftrag.as_ref().map(|a| &a.ziel) {
                            Some(Auftragsziel::Cache(schluessel)) => Some(schluessel.art),
                            _ => None,
                        };
                        let art = ressource.map_or(WORKERART_EINMALIG, Ressourcenart::index);
                        let senken = tritt_zurueck(schein.klasse(), ressource);
                        let arbeit = auftrag.and_then(|auftrag| auftrag.arbeit.take());
                        Some((job, schein, arbeit, cachebar, art, senken))
                    }
                    Startentscheidung::Blockiert | Startentscheidung::Leer => None,
                }
            };
            let Some((job, schein, arbeit, cachebar, art, senken)) = start else {
                return;
            };
            let Some(arbeit) = arbeit else {
                // Ein direkter Zugriff auf den inneren Haushalt waere ein
                // Integrationsfehler. Der Schein faellt hier und gibt seine
                // Reservierung zurueck; registrierte Brokerkunden erhalten
                // einen sichtbaren Fehler statt endlos zu warten.
                drop(schein);
                self.beende(
                    job,
                    Err(Brokerfehler::Worker(Arc::from(
                        "gestarteter Auftrag besitzt keine Brokerclosure",
                    ))),
                );
                continue;
            };
            self.zaehler
                .worker_gestartet
                .fetch_add(1, Ordering::Relaxed);
            if cachebar {
                self.zaehler
                    .worker_cachebar_gestartet
                    .fetch_add(1, Ordering::Relaxed);
            }
            self.zaehler.je_art[art]
                .gestartet
                .fetch_add(1, Ordering::Release);
            let ende_vorab = workerende_vor_join();
            if ende_vorab {
                self.zaehler.workerende(art, Workerausgang::Erfolgreich);
            }
            let inneres = Arc::clone(self);
            tokio::spawn(async move {
                let im_worker = Arc::clone(&inneres);
                let verbunden = tokio::task::spawn_blocking(move || {
                    // Nur die Arbeit selbst: `beende` nimmt die Koordinationssperre, auf die andere warten.
                    let ergebnis = {
                        let _vorrang = Vorrangwaechter::neu(senken);
                        arbeit(schein)
                    };
                    im_worker.beende(job, ergebnis)
                })
                .await;
                let wirklich_gejoint = verbunden.is_ok();
                let ausgang = match verbunden {
                    Ok(ausgang) => ausgang,
                    Err(fehler) => {
                        inneres.beende(
                            job,
                            Err(Brokerfehler::Worker(Arc::from(fehler.to_string()))),
                        );
                        Workerausgang::Fehler
                    }
                };
                // Das Ende zaehlt erst hier, nach dem Join — der Laufschein ist dann abgeschlossen oder
                // gefallen, der Haushalt hat die Reservierung zurueck.
                if !ende_vorab {
                    inneres.zaehler.workerende(art, ausgang);
                }
                super::pcm_stream::fault_worker_gejoint(job, wirklich_gejoint);
            });
        }
    }

    /// Wird aus dem Blockingworker gerufen. Damit bleiben Cacheverdrängung,
    /// grosse Drops und die Haushaltsrueckgabe ausserhalb des Executors.
    fn beende(
        &self,
        job: JobId,
        vorbereitet: Result<Box<dyn VorbereitetesErgebnis>, Brokerfehler>,
    ) -> Workerausgang {
        let phase = {
            let mut koordination = self.koordination.lock().unwrap_or_else(|e| e.into_inner());
            match koordination.auftraege.get(&job) {
                Some(auftrag) => {
                    let hat_abonnenten = !auftrag.abonnenten.is_empty();
                    match auftrag.ziel.clone() {
                        Auftragsziel::Cache(schluessel) => {
                            let publikation = Arc::new(Publikation::neu());
                            match koordination.publikationen.entry(schluessel.clone()) {
                                Entry::Vacant(frei) => {
                                    frei.insert(Arc::clone(&publikation));
                                    Some((Some((schluessel, publikation)), hat_abonnenten))
                                }
                                Entry::Occupied(_) => None,
                            }
                        }
                        Auftragsziel::Einmalig => Some((None, hat_abonnenten)),
                    }
                }
                None => None,
            }
        };
        let Some((cachepublikation, hat_abonnenten)) = phase else {
            // Niemand nimmt das Ergebnis mehr an: Auch ein fertiges zaehlt als abgebrochen (verworfen).
            let ausgang = match &vorbereitet {
                Ok(_) | Err(Brokerfehler::Abgebrochen) => Workerausgang::Abgebrochen,
                Err(_) => Workerausgang::Fehler,
            };
            drop(vorbereitet);
            self.wecken.notify_one();
            return ausgang;
        };

        // Cacheaufnahme, Verdraengung und alle grossen Drops laufen auf dem
        // Blockingworker, aber ausserhalb der globalen Brokerkoordination.
        // Nur Anfragen nach demselben Schluessel warten an `publikation`.
        let ergebnis = if hat_abonnenten {
            match vorbereitet {
                Ok(vorbereitet) => vorbereitet.veroeffentlichen(&self.cache),
                Err(fehler) => Err(fehler),
            }
        } else {
            drop(vorbereitet);
            Err(Brokerfehler::Abgebrochen)
        };
        let erfolgreich = ergebnis.is_ok();
        let ausgang = match &ergebnis {
            Ok(_) => Workerausgang::Erfolgreich,
            Err(Brokerfehler::Abgebrochen) => Workerausgang::Abgebrochen,
            Err(_) => Workerausgang::Fehler,
        };

        {
            let mut koordination = self.koordination.lock().unwrap_or_else(|e| e.into_inner());
            let Some(auftrag) = koordination.auftraege.remove(&job) else {
                if let Some((schluessel, _)) = &cachepublikation {
                    koordination.publikationen.remove(schluessel);
                }
                drop(koordination);
                if let Some((_, publikation)) = cachepublikation {
                    publikation.beenden();
                }
                self.wecken.notify_one();
                return ausgang;
            };
            for (verbraucher, abonnenten) in auftrag.abonnenten {
                koordination.verbraucher_jobs.remove(&verbraucher);
                loese_absicht(&mut koordination, verbraucher);
                for (anfrage, antwort) in abonnenten {
                    koordination.anfragen.remove(&anfrage);
                    let _ = antwort.send(ergebnis.clone());
                }
            }
            if let Some((schluessel, publikation)) = &cachepublikation
                && koordination
                    .publikationen
                    .get(schluessel)
                    .is_some_and(|eingetragen| Arc::ptr_eq(eingetragen, publikation))
            {
                koordination.publikationen.remove(schluessel);
            }
        }
        if let Some((_, publikation)) = cachepublikation {
            publikation.beenden();
        }

        if erfolgreich {
            self.zaehler
                .worker_erfolgreich
                .fetch_add(1, Ordering::Relaxed);
        } else {
            self.zaehler.worker_fehler.fetch_add(1, Ordering::Relaxed);
        }
        self.wecken.notify_one();
        ausgang
    }

    fn anfrage_abbrechen(&self, anfrage: AnfrageId) {
        let mut koordination = self.koordination.lock().unwrap_or_else(|e| e.into_inner());
        let Some((job, verbraucher)) = koordination.anfragen.remove(&anfrage) else {
            return;
        };
        let mut letzter_des_verbrauchers = false;
        let mut auftrag_ist_leer_und_wartet = false;
        if let Some(auftrag) = koordination.auftraege.get_mut(&job) {
            if let Some(abonnenten) = auftrag.abonnenten.get_mut(&verbraucher) {
                abonnenten.remove(&anfrage);
                if abonnenten.is_empty() {
                    auftrag.abonnenten.remove(&verbraucher);
                    letzter_des_verbrauchers = true;
                }
            }
            auftrag_ist_leer_und_wartet = auftrag.abonnenten.is_empty() && auftrag.arbeit.is_some();
        }
        if letzter_des_verbrauchers {
            koordination.verbraucher_jobs.remove(&verbraucher);
            loese_absicht(&mut koordination, verbraucher);
            let _ = self.haushalt.verbraucher_abbrechen(verbraucher);
        }
        let verworfene_arbeit = if auftrag_ist_leer_und_wartet {
            koordination
                .auftraege
                .remove(&job)
                .and_then(|mut auftrag| auftrag.arbeit.take())
        } else {
            None
        };
        self.zaehler
            .anfragen_abgebrochen
            .fetch_add(1, Ordering::Relaxed);
        drop(koordination);
        if let Some(arbeit) = verworfene_arbeit {
            Arbeitsabfall::neu(arbeit).jetzt_freigeben();
        }
        self.wecken.notify_one();
    }
}

fn entferne_verbraucher(
    koordination: &mut Koordination,
    verbraucher: VerbraucherId,
    erhaltener_job: Option<JobId>,
) -> Vec<Antwort> {
    let Some(job) = koordination.verbraucher_jobs.remove(&verbraucher) else {
        return Vec::new();
    };
    loese_absicht(koordination, verbraucher);
    let (antworten, auftrag_entfernen) = {
        let Some(auftrag) = koordination.auftraege.get_mut(&job) else {
            return Vec::new();
        };
        let antworten = auftrag.abonnenten.remove(&verbraucher).unwrap_or_default();
        (
            antworten,
            auftrag.abonnenten.is_empty() && auftrag.arbeit.is_some(),
        )
    };
    let mut aus = Vec::with_capacity(antworten.len());
    for (anfrage, antwort) in antworten {
        koordination.anfragen.remove(&anfrage);
        aus.push(antwort);
    }
    if auftrag_entfernen && erhaltener_job != Some(job) {
        koordination.auftraege.remove(&job);
    }
    aus
}

fn loese_absicht(koordination: &mut Koordination, verbraucher: VerbraucherId) {
    for absicht in koordination.absichten.values_mut() {
        if absicht.verbraucher == Some(verbraucher) {
            absicht.verbraucher = None;
        }
    }
}

fn naechster_absichtstakt(koordination: &mut Koordination) -> u64 {
    if koordination.absichts_uhr == u64::MAX {
        let mut reihenfolge = koordination
            .absichten
            .iter()
            .map(|(bereich, absicht)| (bereich.clone(), absicht.zuletzt))
            .collect::<Vec<_>>();
        reihenfolge.sort_by(|a, b| a.1.cmp(&b.1).then_with(|| a.0.cmp(&b.0)));
        for (index, (bereich, _)) in reihenfolge.into_iter().enumerate() {
            if let Some(absicht) = koordination.absichten.get_mut(&bereich) {
                absicht.zuletzt = index as u64 + 1;
            }
        }
        koordination.absichts_uhr = koordination.absichten.len() as u64;
    }
    koordination.absichts_uhr += 1;
    koordination.absichts_uhr
}

fn absichtsplatz_pruefen(
    koordination: &Koordination,
    absichten_max: usize,
) -> Result<Option<String>, Brokerfehler> {
    if koordination.absichten.len() < absichten_max {
        return Ok(None);
    }
    let aelteste_freie = koordination
        .absichten
        .iter()
        .filter(|(_, absicht)| absicht.verbraucher.is_none())
        .min_by(|a, b| a.1.zuletzt.cmp(&b.1.zuletzt).then_with(|| a.0.cmp(b.0)))
        .map(|(bereich, _)| bereich.clone());
    let Some(aelteste_freie) = aelteste_freie else {
        return Err(Brokerfehler::Abgewiesen(Ablehnung::AbsichtslisteVoll));
    };
    Ok(Some(aelteste_freie))
}

struct Anfragewache {
    inneres: Arc<Inneres>,
    anfrage: Option<AnfrageId>,
}

impl Drop for Anfragewache {
    fn drop(&mut self) {
        if let Some(anfrage) = self.anfrage.take() {
            self.inneres.anfrage_abbrechen(anfrage);
        }
    }
}

#[cfg(test)]
mod tests {
    use std::sync::atomic::AtomicUsize;
    use std::sync::mpsc::{SyncSender, sync_channel};
    use std::thread::ThreadId;
    use std::time::Duration;

    use super::super::{
        Absicht, Jobklasse, Klassengrenzen, Klassenlimit, Quellschluessel, Ressourcenart,
        Ressourcenschluessel,
    };
    use super::*;

    struct Dropmeldung {
        sender: Option<SyncSender<ThreadId>>,
        _ballast: Vec<u8>,
    }

    impl Drop for Dropmeldung {
        fn drop(&mut self) {
            if let Some(sender) = self.sender.take() {
                let _ = sender.send(std::thread::current().id());
            }
        }
    }

    struct BlockierenderDrop {
        blockiert: Option<Arc<AtomicBool>>,
        freigabe: Option<Arc<AtomicBool>>,
    }

    impl BlockierenderDrop {
        fn normal() -> Self {
            Self {
                blockiert: None,
                freigabe: None,
            }
        }
    }

    impl Drop for BlockierenderDrop {
        fn drop(&mut self) {
            let (Some(blockiert), Some(freigabe)) = (&self.blockiert, &self.freigabe) else {
                return;
            };
            blockiert.store(true, Ordering::Release);
            while !freigabe.load(Ordering::Acquire) {
                std::thread::sleep(Duration::from_millis(2));
            }
        }
    }

    fn grenzen() -> Grenzen {
        Grenzen {
            cpu_einheiten: 2,
            io_einheiten: 2,
            offene_jobs: 8,
            offene_verbraucher: 32,
            gemerkte_absichten: 16,
            bytes_gesamt: 200,
            bytes_je_job: 100,
            cache_bytes: 100,
            cache_eintraege: 4,
            reserve_cpu_live: 1,
            reserve_io_live: 1,
            reserve_bytes_live: 40,
            klassen: Klassengrenzen {
                hoerbares_vorladen: Klassenlimit {
                    offen: 4,
                    laufend: 1,
                },
                projekt_io: Klassenlimit {
                    offen: 2,
                    laufend: 1,
                },
                sichtbare_welle: Klassenlimit {
                    offen: 4,
                    laufend: 1,
                },
                export: Klassenlimit {
                    offen: 1,
                    laufend: 1,
                },
                analyse: Klassenlimit {
                    offen: 2,
                    laufend: 1,
                },
                modell: Klassenlimit {
                    offen: 1,
                    laufend: 1,
                },
            },
            kalibriert_b: true,
        }
    }

    fn schluessel(n: u64) -> Ressourcenschluessel {
        Ressourcenschluessel {
            quelle: Quellschluessel {
                algorithmus: "test".into(),
                fingerprint: format!("quelle-{n}"),
                decoder_revision: 1,
            },
            art: Ressourcenart::Wellenpyramide,
            verfahrens_revision: 1,
            parameter_digest: n,
        }
    }

    fn bedarf(key: Ressourcenschluessel) -> Bedarf {
        Bedarf {
            klasse: Jobklasse::SichtbareWelle,
            cpu_einheiten: 1,
            io_einheiten: 1,
            bytes_spitze: 40,
            bytes_ergebnis_max: 30,
            ergebnis: Some(key),
            absicht: None,
        }
    }

    fn einmalbedarf(klasse: Jobklasse) -> Bedarf {
        Bedarf {
            klasse,
            cpu_einheiten: 1,
            io_einheiten: 1,
            bytes_spitze: 40,
            bytes_ergebnis_max: 0,
            ergebnis: None,
            absicht: None,
        }
    }

    #[test]
    fn nur_hintergrundarbeit_ohne_hoerer_tritt_zurueck() {
        for klasse in [Jobklasse::Export, Jobklasse::Analyse, Jobklasse::Modell] {
            assert!(tritt_zurueck(klasse, None), "{klasse:?}");
            assert!(tritt_zurueck(klasse, Some(Ressourcenart::Analyse)));
            assert!(tritt_zurueck(klasse, Some(Ressourcenart::Arrangement)));
            for teilbar in [
                Ressourcenart::Quelleninfo,
                Ressourcenart::PcmFenster,
                Ressourcenart::SequenzerClip,
                Ressourcenart::Stretch,
                Ressourcenart::Wellenpyramide,
                Ressourcenart::Wellensamples,
            ] {
                assert!(!tritt_zurueck(klasse, Some(teilbar)), "{teilbar:?}");
            }
        }
        for klasse in [
            Jobklasse::SichtbareWelle,
            Jobklasse::ProjektIo,
            Jobklasse::HoerbaresVorladen,
        ] {
            assert!(!tritt_zurueck(klasse, None), "{klasse:?}");
        }
    }

    /// Ein einziger Arbeitsfaden für alle Aufträge: Jeder erbt, was der vorige hinterließ, auch nach einem Panic.
    #[cfg(windows)]
    #[test]
    fn hintergrundarbeit_tritt_zurueck_und_gibt_den_faden_normal_zurueck() {
        let laufzeit = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .max_blocking_threads(1)
            .enable_all()
            .build()
            .unwrap();
        laufzeit.block_on(async {
            let broker = Laufzeitbroker::neu(grenzen()).unwrap();
            for (klasse, erwartet) in [
                (Jobklasse::Export, VORRANG_DARUNTER),
                (Jobklasse::HoerbaresVorladen, VORRANG_NORMAL),
                (Jobklasse::Analyse, VORRANG_DARUNTER),
                (Jobklasse::SichtbareWelle, VORRANG_NORMAL),
                (Jobklasse::Modell, VORRANG_DARUNTER),
                (Jobklasse::ProjektIo, VORRANG_NORMAL),
            ] {
                let vorrang = broker
                    .ausfuehren(einmalbedarf(klasse), |_: &Laufschein| {
                        Ok::<i32, &str>(vorrang())
                    })
                    .await
                    .unwrap();
                assert_eq!(vorrang, erwartet, "{klasse:?}");
            }
            let gefallen = broker
                .ausfuehren(
                    einmalbedarf(Jobklasse::Export),
                    |_: &Laufschein| -> Result<i32, &'static str> {
                        panic!("kontrollierter Workerpanic")
                    },
                )
                .await;
            assert!(matches!(gefallen, Err(Brokerfehler::Worker(_))));
            let danach = broker
                .ausfuehren(einmalbedarf(Jobklasse::ProjektIo), |_: &Laufschein| {
                    Ok::<i32, &str>(vorrang())
                })
                .await
                .unwrap();
            assert_eq!(danach, VORRANG_NORMAL, "nach einem Panic");
        });
    }

    async fn warte_bis(pruefung: impl Fn() -> bool) {
        // Die Frist fängt nur ein Hängen ab. Auf einem vollen Rechner bekommt der Arbeitsfaden manchmal sekundenlang keine Zeit.
        tokio::time::timeout(Duration::from_secs(60), async {
            while !pruefung() {
                tokio::task::yield_now().await;
            }
        })
        .await
        .expect("Zustand rechtzeitig erreicht");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn broker_ersatzabsicht_auf_anderen_produzenten_ist_vor_annahme_unveraendert() {
        let mut g = grenzen();
        g.cpu_einheiten = 4;
        g.io_einheiten = 4;
        g.klassen.analyse.laufend = 2;
        g.klassen.hoerbares_vorladen.offen = 1;
        let broker = Laufzeitbroker::neu(g).unwrap();
        let (fremd_frei, fremd_warten) = sync_channel(0);
        let (ziel_frei, ziel_warten) = sync_channel(0);
        let (alt_frei, alt_warten) = sync_channel(0);
        let fremd_begonnen = Arc::new(AtomicBool::new(false));
        let ziel_begonnen = Arc::new(AtomicBool::new(false));
        let alt_begonnen = Arc::new(AtomicBool::new(false));
        let fremd = {
            let broker = broker.clone();
            let begonnen = Arc::clone(&fremd_begonnen);
            tokio::spawn(async move {
                broker
                    .ausfuehren(einmalbedarf(Jobklasse::HoerbaresVorladen), move |_| {
                        begonnen.store(true, Ordering::Release);
                        fremd_warten
                            .recv_timeout(Duration::from_secs(2))
                            .map_err(|e| e.to_string())
                    })
                    .await
            })
        };
        warte_bis(|| fremd_begonnen.load(Ordering::Acquire)).await;
        let ziel = {
            let broker = broker.clone();
            let begonnen = Arc::clone(&ziel_begonnen);
            tokio::spawn(async move {
                broker
                    .anfordern(
                        Bedarf {
                            klasse: Jobklasse::Analyse,
                            ..bedarf(schluessel(902))
                        },
                        move |_| {
                            begonnen.store(true, Ordering::Release);
                            ziel_warten
                                .recv_timeout(Duration::from_secs(2))
                                .map_err(|e| e.to_string())?;
                            Ok::<_, String>(Erzeugt::neu(vec![82_u8; 30], 30))
                        },
                    )
                    .await
            })
        };
        warte_bis(|| ziel_begonnen.load(Ordering::Acquire)).await;
        let alt = {
            let broker = broker.clone();
            let begonnen = Arc::clone(&alt_begonnen);
            tokio::spawn(async move {
                broker
                    .anfordern(
                        Bedarf {
                            klasse: Jobklasse::Analyse,
                            absicht: Some(super::super::Absicht {
                                bereich: "broker-atomarer-ersatz".into(),
                                generation: 1,
                            }),
                            ..bedarf(schluessel(901))
                        },
                        move |_| {
                            begonnen.store(true, Ordering::Release);
                            alt_warten
                                .recv_timeout(Duration::from_secs(2))
                                .map_err(|e| e.to_string())?;
                            Ok::<_, String>(Erzeugt::neu(vec![81_u8; 30], 30))
                        },
                    )
                    .await
            })
        };
        warte_bis(|| alt_begonnen.load(Ordering::Acquire)).await;
        let (alt_verbraucher, alt_job) = {
            let k = broker.inneres.koordination.lock().unwrap();
            let v = k
                .absichten
                .get("broker-atomarer-ersatz")
                .unwrap()
                .verbraucher
                .unwrap();
            (v, *k.verbraucher_jobs.get(&v).unwrap())
        };
        let steuerung = {
            let s = broker.haushalt().stand.lock().unwrap();
            Arc::clone(&s.jobs.get(&alt_job).unwrap().steuerung)
        };
        let vorher = broker.haushalt().bilanz();
        let neuer_bedarf = Bedarf {
            klasse: Jobklasse::HoerbaresVorladen,
            absicht: Some(super::super::Absicht {
                bereich: "broker-atomarer-ersatz".into(),
                generation: 2,
            }),
            ..bedarf(schluessel(902))
        };
        let unbenutzt = Arc::new(AtomicUsize::new(0));
        let zaehler = Arc::clone(&unbenutzt);
        let fehler = broker
            .anfordern(neuer_bedarf.clone(), move |_| {
                zaehler.fetch_add(1, Ordering::Relaxed);
                Ok::<_, String>(Erzeugt::neu(vec![99_u8; 30], 30))
            })
            .await
            .unwrap_err();
        assert_eq!(
            fehler,
            Brokerfehler::Abgewiesen(Ablehnung::KlassenwarteschlangeVoll)
        );
        assert!(
            !steuerung.abbruch.load(Ordering::Acquire),
            "abgewiesen ist nicht abgebrochen"
        );
        assert_eq!(broker.haushalt().bilanz(), vorher);
        assert!(
            !alt.is_finished(),
            "der alte wirkliche Antwortweg bleibt offen"
        );
        {
            let k = broker.inneres.koordination.lock().unwrap();
            let a = k.absichten.get("broker-atomarer-ersatz").unwrap();
            assert_eq!((a.generation, a.verbraucher), (1, Some(alt_verbraucher)));
            assert_eq!(a.schluessel, schluessel(901));
            assert_eq!(k.verbraucher_jobs.get(&alt_verbraucher), Some(&alt_job));
        }
        assert_eq!(unbenutzt.load(Ordering::Relaxed), 0);

        fremd_frei.send(()).unwrap();
        fremd.await.unwrap().unwrap();
        warte_bis(|| broker.haushalt().bilanz().laufend == 2).await;
        let reserviert = broker.haushalt().bilanz();
        let neu = {
            let broker = broker.clone();
            let zaehler = Arc::clone(&unbenutzt);
            tokio::spawn(async move {
                broker
                    .anfordern(neuer_bedarf, move |_| {
                        zaehler.fetch_add(1, Ordering::Relaxed);
                        Ok::<_, String>(Erzeugt::neu(vec![99_u8; 30], 30))
                    })
                    .await
            })
        };
        warte_bis(|| {
            broker
                .inneres
                .koordination
                .lock()
                .unwrap()
                .absichten
                .get("broker-atomarer-ersatz")
                .is_some_and(|a| a.generation == 2 && a.verbraucher.is_some())
        })
        .await;
        assert_eq!(alt.await.unwrap().unwrap_err(), Brokerfehler::Ueberholt);
        assert!(steuerung.abbruch.load(Ordering::Acquire));
        let danach = broker.haushalt().bilanz();
        assert_eq!(
            (danach.cpu_belegt, danach.io_belegt, danach.bytes_belegt),
            (
                reserviert.cpu_belegt,
                reserviert.io_belegt,
                reserviert.bytes_belegt
            ),
            "alter Worker bis Ende, geteilter Zielworker nur einmal"
        );
        assert_eq!(broker.bilanz().worker_gestartet, 3);
        alt_frei.send(()).unwrap();
        warte_bis(|| broker.haushalt().bilanz().laufend == 1).await;
        ziel_frei.send(()).unwrap();
        let zielwert = ziel.await.unwrap().unwrap();
        let neuwert = neu.await.unwrap().unwrap();
        assert_eq!(&zielwert[..], &[82_u8; 30]);
        assert_eq!(&neuwert[..], &[82_u8; 30]);
        assert_eq!(unbenutzt.load(Ordering::Relaxed), 0);
        warte_bis(|| broker.haushalt().bilanz().offen == 0).await;
        let ende = broker.haushalt().bilanz();
        assert_eq!((ende.cpu_belegt, ende.io_belegt), (0, 0));
        assert_eq!((ende.bytes_belegt, ende.bytes_resident), (30, 30));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn broker_angenommene_gleiche_quelle_behaelt_die_wartende_originalarbeit() {
        let broker = Laufzeitbroker::neu(grenzen()).unwrap();
        let (frei, warten) = sync_channel(0);
        let begonnen = Arc::new(AtomicBool::new(false));
        let blocker = {
            let broker = broker.clone();
            let begonnen = Arc::clone(&begonnen);
            tokio::spawn(async move {
                broker
                    .ausfuehren(einmalbedarf(Jobklasse::HoerbaresVorladen), move |_| {
                        begonnen.store(true, Ordering::Release);
                        warten
                            .recv_timeout(Duration::from_secs(2))
                            .map_err(|e| e.to_string())
                    })
                    .await
            })
        };
        warte_bis(|| begonnen.load(Ordering::Acquire)).await;
        let mit_absicht = |generation| Bedarf {
            klasse: Jobklasse::Analyse,
            absicht: Some(super::super::Absicht {
                bereich: "broker-gleiche-quelle".into(),
                generation,
            }),
            ..bedarf(schluessel(903))
        };
        let original = Arc::new(AtomicUsize::new(0));
        let ersatz = Arc::new(AtomicUsize::new(0));
        let alt = {
            let broker = broker.clone();
            let zaehler = Arc::clone(&original);
            let b = mit_absicht(1);
            tokio::spawn(async move {
                broker
                    .anfordern(b, move |_| {
                        zaehler.fetch_add(1, Ordering::Relaxed);
                        Ok::<_, String>(Erzeugt::neu(vec![31_u8; 30], 30))
                    })
                    .await
            })
        };
        warte_bis(|| broker.bilanz().offene_anfragen == 2).await;
        let (verbraucher, job) = {
            let k = broker.inneres.koordination.lock().unwrap();
            let v = k
                .absichten
                .get("broker-gleiche-quelle")
                .unwrap()
                .verbraucher
                .unwrap();
            (v, *k.verbraucher_jobs.get(&v).unwrap())
        };
        let neu = {
            let broker = broker.clone();
            let zaehler = Arc::clone(&ersatz);
            let b = mit_absicht(2);
            tokio::spawn(async move {
                broker
                    .anfordern(b, move |_| {
                        zaehler.fetch_add(1, Ordering::Relaxed);
                        Ok::<_, String>(Erzeugt::neu(vec![99_u8; 30], 30))
                    })
                    .await
            })
        };
        warte_bis(|| {
            broker
                .inneres
                .koordination
                .lock()
                .unwrap()
                .absichten
                .get("broker-gleiche-quelle")
                .is_some_and(|a| a.generation == 2)
        })
        .await;
        assert_eq!(alt.await.unwrap().unwrap_err(), Brokerfehler::Ueberholt);
        {
            let k = broker.inneres.koordination.lock().unwrap();
            assert_eq!(
                k.absichten
                    .get("broker-gleiche-quelle")
                    .unwrap()
                    .verbraucher,
                Some(verbraucher)
            );
            assert_eq!(k.verbraucher_jobs.get(&verbraucher), Some(&job));
            assert!(
                k.auftraege.get(&job).unwrap().arbeit.is_some(),
                "Originalclosure bleibt wartend"
            );
        }
        assert_eq!(original.load(Ordering::Relaxed), 0);
        assert_eq!(ersatz.load(Ordering::Relaxed), 0);
        frei.send(()).unwrap();
        blocker.await.unwrap().unwrap();
        let wert = neu.await.unwrap().unwrap();
        assert_eq!(&wert[..], &[31_u8; 30]);
        assert_eq!(original.load(Ordering::Relaxed), 1);
        assert_eq!(ersatz.load(Ordering::Relaxed), 0);
        assert_eq!(broker.bilanz().worker_gestartet, 2);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn broker_typkonflikt_vor_ersatz_haelt_wartenden_und_laufenden_altverbraucher() {
        for laeuft in [false, true] {
            let mut g = grenzen();
            if laeuft {
                g.cpu_einheiten = 4;
                g.io_einheiten = 4;
                g.klassen.analyse.laufend = 2;
            }
            let broker = Laufzeitbroker::neu(g).unwrap();
            let (block_frei, block_warten) = sync_channel(0);
            let (ziel_frei, ziel_warten) = sync_channel(0);
            let (alt_frei, alt_warten) = sync_channel(0);
            let block_begonnen = Arc::new(AtomicBool::new(false));
            let ziel_begonnen = Arc::new(AtomicBool::new(false));
            let alt_begonnen = Arc::new(AtomicBool::new(false));
            let blocker = {
                let broker = broker.clone();
                let begonnen = Arc::clone(&block_begonnen);
                tokio::spawn(async move {
                    broker
                        .ausfuehren(einmalbedarf(Jobklasse::HoerbaresVorladen), move |_| {
                            begonnen.store(true, Ordering::Release);
                            block_warten
                                .recv_timeout(Duration::from_secs(2))
                                .map_err(|e| e.to_string())
                        })
                        .await
                })
            };
            warte_bis(|| block_begonnen.load(Ordering::Acquire)).await;
            let ziel = {
                let broker = broker.clone();
                let begonnen = Arc::clone(&ziel_begonnen);
                tokio::spawn(async move {
                    broker
                        .anfordern(
                            Bedarf {
                                klasse: Jobklasse::Analyse,
                                ..bedarf(schluessel(912))
                            },
                            move |_| {
                                begonnen.store(true, Ordering::Release);
                                ziel_warten
                                    .recv_timeout(Duration::from_secs(2))
                                    .map_err(|e| e.to_string())?;
                                Ok::<_, String>(Erzeugt::neu(vec![12_u8; 30], 30))
                            },
                        )
                        .await
                })
            };
            warte_bis(|| broker.bilanz().offene_anfragen == 2).await;
            let alt = {
                let broker = broker.clone();
                let begonnen = Arc::clone(&alt_begonnen);
                tokio::spawn(async move {
                    broker
                        .anfordern(
                            Bedarf {
                                klasse: Jobklasse::Analyse,
                                absicht: Some(super::super::Absicht {
                                    bereich: "broker-typ".into(),
                                    generation: 1,
                                }),
                                ..bedarf(schluessel(911))
                            },
                            move |_| {
                                begonnen.store(true, Ordering::Release);
                                alt_warten
                                    .recv_timeout(Duration::from_secs(2))
                                    .map_err(|e| e.to_string())?;
                                Ok::<_, String>(Erzeugt::neu(vec![11_u8; 30], 30))
                            },
                        )
                        .await
                })
            };
            warte_bis(|| broker.bilanz().offene_anfragen == 3).await;
            if laeuft {
                warte_bis(|| {
                    ziel_begonnen.load(Ordering::Acquire) && alt_begonnen.load(Ordering::Acquire)
                })
                .await;
                assert_eq!(broker.haushalt().bilanz().laufend, 3);
            } else {
                assert_eq!(broker.haushalt().bilanz().wartend, 2);
                assert!(!ziel_begonnen.load(Ordering::Acquire));
                assert!(!alt_begonnen.load(Ordering::Acquire));
            }
            let (v, job, steuerung) = {
                let k = broker.inneres.koordination.lock().unwrap();
                let v = k.absichten.get("broker-typ").unwrap().verbraucher.unwrap();
                let job = *k.verbraucher_jobs.get(&v).unwrap();
                let s = broker.haushalt().stand.lock().unwrap();
                (v, job, Arc::clone(&s.jobs.get(&job).unwrap().steuerung))
            };
            let vorher = broker.haushalt().bilanz();
            let falsch = {
                let broker = broker.clone();
                tokio::spawn(async move {
                    broker
                        .anfordern(
                            Bedarf {
                                klasse: Jobklasse::Analyse,
                                absicht: Some(super::super::Absicht {
                                    bereich: "broker-typ".into(),
                                    generation: 2,
                                }),
                                ..bedarf(schluessel(912))
                            },
                            |_| Ok::<_, String>(Erzeugt::neu(99_u64, 8)),
                        )
                        .await
                })
            };
            // Ein falsch typisierter Beitritt ist sofort ein Fehler: Er schaltet die Absicht
            // nicht um und wartet nicht auf den spaeteren Downcast.
            warte_bis(|| {
                falsch.is_finished()
                    || broker
                        .inneres
                        .koordination
                        .lock()
                        .unwrap()
                        .absichten
                        .get("broker-typ")
                        .is_some_and(|a| a.generation == 2)
            })
            .await;
            assert!(!steuerung.abbruch.load(Ordering::Acquire));
            assert_eq!(broker.haushalt().bilanz(), vorher);
            {
                let k = broker.inneres.koordination.lock().unwrap();
                let a = k.absichten.get("broker-typ").unwrap();
                assert_eq!((a.generation, a.verbraucher), (1, Some(v)));
                assert_eq!(a.schluessel, schluessel(911));
                assert_eq!(k.verbraucher_jobs.get(&v), Some(&job));
            }
            assert_eq!(
                falsch.await.unwrap().unwrap_err(),
                Brokerfehler::Typkonflikt
            );
            assert!(!alt.is_finished());
            block_frei.send(()).unwrap();
            blocker.await.unwrap().unwrap();
            warte_bis(|| ziel_begonnen.load(Ordering::Acquire)).await;
            ziel_frei.send(()).unwrap();
            assert_eq!(ziel.await.unwrap().unwrap()[0], 12);
            warte_bis(|| alt_begonnen.load(Ordering::Acquire)).await;
            alt_frei.send(()).unwrap();
            assert_eq!(alt.await.unwrap().unwrap()[0], 11);
            let gut = broker
                .anfordern(
                    Bedarf {
                        klasse: Jobklasse::Analyse,
                        absicht: Some(super::super::Absicht {
                            bereich: "broker-typ".into(),
                            generation: 2,
                        }),
                        ..bedarf(schluessel(912))
                    },
                    |_| Ok::<_, String>(Erzeugt::neu(vec![99_u8; 30], 30)),
                )
                .await
                .unwrap();
            assert_eq!(gut[0], 12, "korrekter Typ kann anschliessend fortschreiten");
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn broker_einmal_idmaximum_laesst_alte_absicht_bis_annahme_unveraendert() {
        let broker = Laufzeitbroker::neu(grenzen()).unwrap();
        let (frei, warten) = sync_channel(0);
        let begonnen = Arc::new(AtomicBool::new(false));
        let alt = {
            let broker = broker.clone();
            let begonnen = Arc::clone(&begonnen);
            tokio::spawn(async move {
                broker
                    .ausfuehren(
                        Bedarf {
                            absicht: Some(super::super::Absicht {
                                bereich: "einmal-id".into(),
                                generation: 1,
                            }),
                            ..einmalbedarf(Jobklasse::Analyse)
                        },
                        move |_| {
                            begonnen.store(true, Ordering::Release);
                            warten
                                .recv_timeout(Duration::from_secs(2))
                                .map_err(|e| e.to_string())
                        },
                    )
                    .await
            })
        };
        warte_bis(|| begonnen.load(Ordering::Acquire)).await;
        let (v, job, steuerung) = {
            let s = broker.haushalt().stand.lock().unwrap();
            let (_, v) = *s.absichten.get("einmal-id").unwrap();
            let job = *s.verbraucher_jobs.get(&v).unwrap();
            (v, job, Arc::clone(&s.jobs.get(&job).unwrap().steuerung))
        };
        let letzte_nummer = {
            let mut k = broker.inneres.koordination.lock().unwrap();
            let letzte = k.naechste_anfrage;
            k.naechste_anfrage = u64::MAX;
            letzte
        };
        let vorher = broker.haushalt().bilanz();
        let neu = Bedarf {
            absicht: Some(super::super::Absicht {
                bereich: "einmal-id".into(),
                generation: 2,
            }),
            ..einmalbedarf(Jobklasse::HoerbaresVorladen)
        };
        let fehler = broker
            .ausfuehren(neu.clone(), |_| Ok::<_, String>(7_u64))
            .await
            .unwrap_err();
        assert_eq!(
            fehler,
            Brokerfehler::Abgewiesen(Ablehnung::KennungenErschoepft)
        );
        assert!(!steuerung.abbruch.load(Ordering::Acquire));
        assert_eq!(broker.haushalt().bilanz(), vorher);
        assert!(!alt.is_finished());
        {
            let s = broker.haushalt().stand.lock().unwrap();
            assert_eq!(s.absichten.get("einmal-id"), Some(&(1, v)));
            assert_eq!(s.verbraucher_jobs.get(&v), Some(&job));
        }
        {
            let mut k = broker.inneres.koordination.lock().unwrap();
            assert_eq!(k.naechste_anfrage, u64::MAX);
            assert_eq!(k.verbraucher_jobs.get(&v), Some(&job));
            k.naechste_anfrage = letzte_nummer;
        }
        assert_eq!(
            broker
                .ausfuehren(neu, |_| Ok::<_, String>(7_u64))
                .await
                .unwrap(),
            7
        );
        assert_eq!(alt.await.unwrap().unwrap_err(), Brokerfehler::Ueberholt);
        assert!(steuerung.abbruch.load(Ordering::Acquire));
        frei.send(()).unwrap();
        warte_bis(|| broker.haushalt().bilanz().offen == 0).await;
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn broker_einmal_gleiche_generation_teilt_keine_klasse_wartend_oder_laufend() {
        for laeuft in [false, true] {
            let broker = Laufzeitbroker::neu(grenzen()).unwrap();
            let (block_frei, block_warten) = sync_channel(0);
            let (alt_frei, alt_warten) = sync_channel(0);
            let block_begonnen = Arc::new(AtomicBool::new(false));
            let alt_begonnen = Arc::new(AtomicBool::new(false));
            let blocker = if laeuft {
                None
            } else {
                let b = broker.clone();
                let begonnen = Arc::clone(&block_begonnen);
                Some(tokio::spawn(async move {
                    b.ausfuehren(einmalbedarf(Jobklasse::HoerbaresVorladen), move |_| {
                        begonnen.store(true, Ordering::Release);
                        block_warten
                            .recv_timeout(Duration::from_secs(2))
                            .map_err(|e| e.to_string())
                    })
                    .await
                }))
            };
            if !laeuft {
                warte_bis(|| block_begonnen.load(Ordering::Acquire)).await;
            }
            let alt = {
                let b = broker.clone();
                let begonnen = Arc::clone(&alt_begonnen);
                tokio::spawn(async move {
                    b.ausfuehren(
                        Bedarf {
                            absicht: Some(super::super::Absicht {
                                bereich: "einmal-klasse".into(),
                                generation: 1,
                            }),
                            ..einmalbedarf(Jobklasse::Analyse)
                        },
                        move |_| {
                            begonnen.store(true, Ordering::Release);
                            alt_warten
                                .recv_timeout(Duration::from_secs(2))
                                .map_err(|e| e.to_string())
                        },
                    )
                    .await
                })
            };
            warte_bis(|| broker.bilanz().offene_anfragen == if laeuft { 1 } else { 2 }).await;
            if laeuft {
                warte_bis(|| alt_begonnen.load(Ordering::Acquire)).await;
            } else {
                assert_eq!(broker.haushalt().bilanz().wartend, 1);
            }
            let (v, job, steuerung) = {
                let s = broker.haushalt().stand.lock().unwrap();
                let (_, v) = *s.absichten.get("einmal-klasse").unwrap();
                let job = *s.verbraucher_jobs.get(&v).unwrap();
                (v, job, Arc::clone(&s.jobs.get(&job).unwrap().steuerung))
            };
            let vorher = broker.haushalt().bilanz();
            let fehler = broker
                .ausfuehren(
                    Bedarf {
                        absicht: Some(super::super::Absicht {
                            bereich: "einmal-klasse".into(),
                            generation: 1,
                        }),
                        ..einmalbedarf(Jobklasse::HoerbaresVorladen)
                    },
                    |_| Ok::<_, String>(()),
                )
                .await
                .unwrap_err();
            assert_eq!(
                fehler,
                Brokerfehler::Abgewiesen(Ablehnung::UnvereinbarerGeteilterBedarf)
            );
            assert_eq!(broker.haushalt().bilanz(), vorher);
            assert!(!steuerung.abbruch.load(Ordering::Acquire));
            {
                let s = broker.haushalt().stand.lock().unwrap();
                let e = s.jobs.get(&job).unwrap();
                assert_eq!(e.bedarf.klasse, Jobklasse::Analyse);
                assert_eq!(e.verbraucher.get(&v), Some(&Jobklasse::Analyse));
                assert_eq!(s.absichten.get("einmal-klasse"), Some(&(1, v)));
            }
            if let Some(blocker) = blocker {
                block_frei.send(()).unwrap();
                blocker.await.unwrap().unwrap();
            }
            warte_bis(|| alt_begonnen.load(Ordering::Acquire)).await;
            alt_frei.send(()).unwrap();
            alt.await.unwrap().unwrap();
            assert_eq!(
                broker
                    .ausfuehren(
                        Bedarf {
                            absicht: Some(super::super::Absicht {
                                bereich: "einmal-klasse".into(),
                                generation: 2,
                            }),
                            ..einmalbedarf(Jobklasse::HoerbaresVorladen)
                        },
                        |_| Ok::<_, String>(17_u64)
                    )
                    .await
                    .unwrap(),
                17
            );
        }
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn haushaltsdiagnose_sieht_export_ohne_cachepublikation() {
        let broker = Laufzeitbroker::neu(grenzen()).unwrap();
        let begonnen = Arc::new(AtomicBool::new(false));
        let (freigabe, empfaenger) = sync_channel(0);
        let anfrage = {
            let broker = broker.clone();
            let begonnen = Arc::clone(&begonnen);
            tokio::spawn(async move {
                broker
                    .ausfuehren(einmalbedarf(Jobklasse::Export), move |_| {
                        begonnen.store(true, Ordering::Release);
                        empfaenger
                            .recv_timeout(Duration::from_secs(2))
                            .map_err(|e| e.to_string())
                    })
                    .await
            })
        };
        warte_bis(|| begonnen.load(Ordering::Acquire)).await;
        let publikationen = broker.bilanz().laufende_publikationen;
        let stand = broker.haushaltsdiagnose();
        freigabe.send(()).unwrap();
        anfrage.await.unwrap().unwrap();

        assert_eq!(publikationen, 0, "Einmalexport hat keine Cachepublikation");
        assert_eq!(stand.offen, 1);
        assert_eq!(stand.wartend, 0);
        assert_eq!(stand.laufend, 1);
        assert_eq!(stand.verbraucher, 1);
        assert_eq!(stand.cpu_belegt, 1);
        assert_eq!(stand.io_belegt, 1);
        assert_eq!(stand.bytes_belegt, 40);
        assert_eq!(stand.bytes_resident, 0);
        assert_eq!(stand.arbeits_bytes_reserviert, Some(40));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn haushaltsdiagnose_baseline_behaelt_resident_und_cachepins() {
        let broker = Laufzeitbroker::neu(grenzen()).unwrap();
        let leihe = broker
            .anfordern(bedarf(schluessel(41)), |_| {
                Ok::<_, String>(Erzeugt::neu(vec![41_u8; 30], 30))
            })
            .await
            .unwrap();
        warte_bis(|| broker.haushaltsdiagnose().offen == 0).await;
        let vorher = broker.haushaltsdiagnose();
        assert_eq!(vorher.bytes_belegt, 30);
        assert_eq!(vorher.bytes_resident, 30);
        assert_eq!(vorher.arbeits_bytes_reserviert, Some(0));
        assert_eq!(vorher.cache_eintraege, 1);
        assert_eq!(vorher.cache_gepinnt, 1);

        let begonnen = Arc::new(AtomicBool::new(false));
        let (freigabe, empfaenger) = sync_channel(0);
        let anfrage = {
            let broker = broker.clone();
            let begonnen = Arc::clone(&begonnen);
            tokio::spawn(async move {
                broker
                    .ausfuehren(einmalbedarf(Jobklasse::Export), move |_| {
                        begonnen.store(true, Ordering::Release);
                        empfaenger
                            .recv_timeout(Duration::from_secs(2))
                            .map_err(|e| e.to_string())
                    })
                    .await
            })
        };
        warte_bis(|| begonnen.load(Ordering::Acquire)).await;
        let waehrend = broker.haushaltsdiagnose();
        freigabe.send(()).unwrap();
        anfrage.await.unwrap().unwrap();
        warte_bis(|| broker.haushaltsdiagnose().offen == vorher.offen).await;
        let nachher = broker.haushaltsdiagnose();

        assert_eq!(waehrend.bytes_belegt, 70);
        assert_eq!(waehrend.bytes_resident, vorher.bytes_resident);
        assert_eq!(waehrend.arbeits_bytes_reserviert, Some(40));
        assert_eq!(waehrend.cache_gepinnt, vorher.cache_gepinnt);
        // Verglichen wird der Moment, die Spitze einzeln.
        let ohne_verlauf = |d: Haushaltsdiagnose| Haushaltsdiagnose {
            getrennt: super::super::Bilanzbuch::default(),
            gepinnt_bytes: super::super::Pinbuch::default(),
            worker_je_art: [Workerstand::default(); WORKERARTEN],
            worker_erfolgreich: 0,
            worker_fehler: 0,
            anfragen_abgebrochen: 0,
            anfragen_ueberholt: 0,
            ..d
        };
        assert_eq!(
            ohne_verlauf(nachher),
            ohne_verlauf(vorher),
            "Lebende Ergebnisse sind die Baseline, keine Null"
        );
        assert_eq!(
            nachher.getrennt.gesamt.ergebnis_bytes.jetzt,
            vorher.getrennt.gesamt.ergebnis_bytes.jetzt
        );
        assert_eq!(nachher.getrennt.gesamt.arbeit_bytes.jetzt, 0);
        assert_eq!(
            nachher.getrennt.gesamt.arbeit_bytes.spitze, 40,
            "der Export hinterlaesst seine Spitze"
        );
        assert_eq!(leihe[0], 41);

        // Unmoegliche Differenz darf nicht als gemessene Arbeits-Null erscheinen.
        let mut ungueltig = broker.haushalt().bilanz();
        ungueltig.bytes_resident = ungueltig.bytes_belegt + 1;
        let unbekannt = Haushaltsdiagnose::aus_bilanzen(
            ungueltig,
            broker.haushalt().reservebild(),
            broker.cachebilanz(),
            &broker.inneres.zaehler,
        );
        assert_eq!(unbekannt.arbeits_bytes_reserviert, None);
        assert_eq!(unbekannt.cache_gepinnt, 1);
    }

    /// Am echten Dispatcher mit echten Workern halten die vier Lastjobs der Live-Reserve-Proben (`lastjobs`,
    /// Produktionsprofil) die Quote der nicht interaktiven Arbeit; ein hörbarer Auftrag kommt durch die Reserve, und
    /// die Diagnose - dieselbe, die der Statusbericht trägt - zählt ihn als Start in der Reserve. Die Uhr ist nur der
    /// Schutz vor dem Hängen, geurteilt wird nach den Zählern. Rot mit `HADES_MUTANT=live_reserve_aus`: Dann laufen
    /// alle vier Lastjobs, und der Haushalt steht nicht wie mit Reserve.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn diagnose_zaehlt_den_hoerbaren_start_in_der_reserve_am_echten_broker() {
        use super::super::lastjobs::{Last, MIT_RESERVE, last_steht};
        let broker = Laufzeitbroker::speicherschonend();
        let last = Last::anmelden(&broker);
        let bild = last_steht(&broker, &last, MIT_RESERVE.laufend).await;
        assert_eq!(bild, MIT_RESERVE, "drei Lastjobs laufen, der vierte wartet");
        let vorher = broker.haushaltsdiagnose().reserve;
        assert_eq!(
            (vorher.cpu_nicht_interaktiv, vorher.quote_nicht_interaktiv),
            (3, 3),
            "die nicht interaktive Arbeit haelt ihre ganze Quote"
        );
        let hoerbar = tokio::time::timeout(
            Duration::from_secs(5),
            broker.ausfuehren(einmalbedarf(Jobklasse::HoerbaresVorladen), |_| {
                Ok::<_, String>(())
            }),
        )
        .await;
        let nachher = broker.haushaltsdiagnose().reserve;
        last.beenden().await;
        hoerbar
            .expect("der hoerbare Auftrag bekommt einen Platz")
            .expect("der hoerbare Auftrag laeuft");
        let summe = |h: &super::super::Hoerbarzaehler| h.warte_klassen.iter().sum::<u64>();
        assert_eq!(nachher.hoerbar.gestartet - vorher.hoerbar.gestartet, 1);
        assert_eq!(
            nachher.hoerbar.in_reserve - vorher.hoerbar.in_reserve,
            1,
            "der Start lag in der Reserve"
        );
        assert_eq!(summe(&nachher.hoerbar) - summe(&vorher.hoerbar), 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn einmalauftraege_laufen_jedes_mal_und_liefern_normale_send_werte() {
        use std::cell::Cell;

        let broker = Laufzeitbroker::neu(grenzen()).unwrap();
        let laeufe = Arc::new(AtomicUsize::new(0));
        let zaehler = Arc::clone(&laeufe);
        let eins = broker
            .ausfuehren(einmalbedarf(Jobklasse::ProjektIo), move |_| {
                zaehler.fetch_add(1, Ordering::SeqCst);
                Ok::<_, String>(Cell::new(11))
            })
            .await
            .unwrap();
        let zaehler = Arc::clone(&laeufe);
        let zwei = broker
            .ausfuehren(einmalbedarf(Jobklasse::ProjektIo), move |_| {
                zaehler.fetch_add(1, Ordering::SeqCst);
                Ok::<_, String>(Cell::new(22))
            })
            .await
            .unwrap();

        assert_eq!((eins.get(), zwei.get()), (11, 22));
        assert_eq!(laeufe.load(Ordering::SeqCst), 2);
        assert_eq!(broker.bilanz().worker_gestartet, 2);
        assert_eq!(broker.cachebilanz().eintraege, 0);
        assert_eq!(broker.haushalt().bilanz().bytes_belegt, 0);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn gleiche_einmalbedarfe_werden_nicht_dedupliziert() {
        let broker = Laufzeitbroker::neu(grenzen()).unwrap();
        let laeufe = Arc::new(AtomicUsize::new(0));
        let erster = {
            let broker = broker.clone();
            let laeufe = Arc::clone(&laeufe);
            tokio::spawn(async move {
                broker
                    .ausfuehren(einmalbedarf(Jobklasse::SichtbareWelle), move |_| {
                        laeufe.fetch_add(1, Ordering::SeqCst);
                        Ok::<_, String>("eins")
                    })
                    .await
            })
        };
        let zweiter = {
            let broker = broker.clone();
            let laeufe = Arc::clone(&laeufe);
            tokio::spawn(async move {
                broker
                    .ausfuehren(einmalbedarf(Jobklasse::SichtbareWelle), move |_| {
                        laeufe.fetch_add(1, Ordering::SeqCst);
                        Ok::<_, String>("zwei")
                    })
                    .await
            })
        };

        assert_eq!(erster.await.unwrap().unwrap(), "eins");
        assert_eq!(zweiter.await.unwrap().unwrap(), "zwei");
        assert_eq!(laeufe.load(Ordering::SeqCst), 2);
        assert_eq!(broker.bilanz().worker_gestartet, 2);
        assert_eq!(broker.cachebilanz().eintraege, 0);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn future_drop_bricht_einmalarbeit_ab_und_haelt_reserve_bis_workerende() {
        let broker = Laufzeitbroker::neu(grenzen()).unwrap();
        let begonnen = Arc::new(AtomicBool::new(false));
        let abbruch_gesehen = Arc::new(AtomicBool::new(false));
        let worker_freigabe = Arc::new(AtomicBool::new(false));
        let anfrage = {
            let broker = broker.clone();
            let begonnen = Arc::clone(&begonnen);
            let abbruch_gesehen = Arc::clone(&abbruch_gesehen);
            let worker_freigabe = Arc::clone(&worker_freigabe);
            tokio::spawn(async move {
                broker
                    .ausfuehren(einmalbedarf(Jobklasse::Export), move |schein| {
                        begonnen.store(true, Ordering::Release);
                        while !schein.soll_abbrechen() {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        abbruch_gesehen.store(true, Ordering::Release);
                        while !worker_freigabe.load(Ordering::Acquire) {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        Err::<(), _>("kontrolliert beendet")
                    })
                    .await
            })
        };

        warte_bis(|| begonnen.load(Ordering::Acquire)).await;
        assert_eq!(broker.haushalt().bilanz().bytes_belegt, 40);
        anfrage.abort();
        let _ = anfrage.await;
        warte_bis(|| abbruch_gesehen.load(Ordering::Acquire)).await;
        assert_eq!(
            broker.haushalt().bilanz().bytes_belegt,
            40,
            "Abbruchsignal allein darf die laufende Reservierung nicht freigeben"
        );

        worker_freigabe.store(true, Ordering::Release);
        warte_bis(|| broker.haushalt().bilanz().offen == 0).await;
        assert_eq!(broker.haushalt().bilanz().bytes_belegt, 0);
        assert_eq!(broker.bilanz().offene_anfragen, 0);
        assert_eq!(broker.bilanz().anfragen_abgebrochen, 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn einmalapi_weist_cachebedarf_vor_spawn_ab() {
        let broker = Laufzeitbroker::neu(grenzen()).unwrap();
        let gelaufen = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&gelaufen);
        let ergebnis = broker
            .ausfuehren(bedarf(schluessel(999)), move |_| {
                flag.store(true, Ordering::Release);
                Ok::<_, String>(())
            })
            .await;

        assert!(matches!(
            ergebnis,
            Err(Brokerfehler::Abgewiesen(Ablehnung::UngueltigerBedarf))
        ));
        assert!(!gelaufen.load(Ordering::Acquire));
        assert_eq!(broker.bilanz().worker_gestartet, 0);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn gleiche_ressource_hat_einen_worker_und_sechzehn_antworten() {
        let broker = Laufzeitbroker::neu(grenzen()).unwrap();
        let laeufe = Arc::new(AtomicUsize::new(0));
        let mut anfragen = Vec::new();
        for _ in 0..16 {
            let broker = broker.clone();
            let laeufe = Arc::clone(&laeufe);
            anfragen.push(tokio::spawn(async move {
                broker
                    .anfordern(bedarf(schluessel(1)), move |_| {
                        laeufe.fetch_add(1, Ordering::SeqCst);
                        std::thread::sleep(Duration::from_millis(20));
                        Ok::<_, String>(Erzeugt::neu(vec![9_u8; 30], 30))
                    })
                    .await
                    .map(|leihe| leihe.len())
            }));
        }
        for anfrage in anfragen {
            assert_eq!(anfrage.await.unwrap().unwrap(), 30);
        }
        assert_eq!(laeufe.load(Ordering::SeqCst), 1);
        assert_eq!(broker.bilanz().worker_gestartet, 1);
        assert_eq!(broker.bilanz().worker_cachebar_gestartet, 1);
        assert_eq!(broker.bilanz().offene_anfragen, 0);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn zwoelf_quellenhaltungen_sind_keine_zwoelf_ressourcenberechnungen() {
        let pfad = fassungsdatei("gehalten-dedupliziert");
        // Die Miniaturgrenze (100 Bytes je Job) reicht für den 30-Byte-Cache,
        // aber nicht für die echte, budgetierte Dateifassungsprüfung. Nur diese
        // Fixture bekommt deren Arbeitsreserve plus Cache und Live-Rücklage.
        let mut limits = grenzen();
        limits.bytes_je_job = FASSUNG_ARBEIT_MAX_BYTES;
        limits.bytes_gesamt =
            FASSUNG_ARBEIT_MAX_BYTES + limits.cache_bytes + limits.reserve_bytes_live;
        let broker = Laufzeitbroker::neu(limits).unwrap();
        let rechnungen = Arc::new(AtomicUsize::new(0));
        // Absichtlich gestaffelt: Jede neue Pfadanfrage prüft ihre Fassung frisch,
        // auch während das eigentliche Rechenergebnis bereits im Cache liegt.
        for _ in 0..12 {
            let halter = broker
                .quelle_halten(&pfad, Jobklasse::SichtbareWelle)
                .await
                .unwrap();
            let zaehler = Arc::clone(&rechnungen);
            let wert = broker
                .anfordern_haltend(halter, bedarf(schluessel(613)), move |_| {
                    zaehler.fetch_add(1, Ordering::SeqCst);
                    Ok::<_, String>(Erzeugt::neu(vec![1_u8; 30], 30))
                })
                .await
                .unwrap();
            assert_eq!(wert.len(), 30);
        }
        assert_eq!(rechnungen.load(Ordering::SeqCst), 1);
        assert_eq!(
            broker.bilanz().worker_gestartet,
            13,
            "zwölf frische Fassungen plus eine Rechnung"
        );
        assert_eq!(
            broker.bilanz().worker_cachebar_gestartet,
            1,
            "nur eine cachebare Ressourcenrechnung"
        );
        std::fs::remove_file(&pfad).unwrap();
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn ungenutzte_deduplizierte_closure_faellt_auf_dem_blockingpool() {
        let broker = Laufzeitbroker::neu(grenzen()).unwrap();
        let begonnen = Arc::new(AtomicBool::new(false));
        let freigabe = Arc::new(AtomicBool::new(false));
        let erster = {
            let broker = broker.clone();
            let begonnen = Arc::clone(&begonnen);
            let freigabe = Arc::clone(&freigabe);
            tokio::spawn(async move {
                broker
                    .anfordern(bedarf(schluessel(101)), move |_| {
                        begonnen.store(true, Ordering::Release);
                        while !freigabe.load(Ordering::Acquire) {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        Ok::<_, String>(Erzeugt::neu(vec![1_u8; 30], 30))
                    })
                    .await
            })
        };
        warte_bis(|| begonnen.load(Ordering::Acquire)).await;

        let (aufrufer_sender, aufrufer_empfaenger) = oneshot::channel();
        let (drop_sender, drop_empfaenger) = sync_channel(1);
        let zweiter = {
            let broker = broker.clone();
            tokio::spawn(async move {
                let _ = aufrufer_sender.send(std::thread::current().id());
                let ballast = Dropmeldung {
                    sender: Some(drop_sender),
                    _ballast: vec![7_u8; 1024 * 1024],
                };
                broker
                    .anfordern::<Vec<u8>, _, String>(bedarf(schluessel(101)), move |_| {
                        drop(ballast);
                        panic!("deduplizierte Closure darf nie laufen")
                    })
                    .await
            })
        };
        let aufrufer_thread = aufrufer_empfaenger.await.unwrap();
        let drop_thread = tokio::task::spawn_blocking(move || {
            drop_empfaenger
                .recv_timeout(Duration::from_secs(2))
                .expect("ungenutzte Closure wurde freigegeben")
        })
        .await
        .unwrap();
        assert_ne!(
            drop_thread, aufrufer_thread,
            "grosser Capture darf nicht auf dem Async-Worker fallen"
        );

        freigabe.store(true, Ordering::Release);
        assert!(erster.await.unwrap().is_ok());
        assert!(zweiter.await.unwrap().is_ok());
        assert_eq!(broker.bilanz().worker_gestartet, 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn cachetreffer_startet_keine_zweite_arbeit() {
        let broker = Laufzeitbroker::neu(grenzen()).unwrap();
        let laeufe = Arc::new(AtomicUsize::new(0));
        let zaehler = Arc::clone(&laeufe);
        let a = broker
            .anfordern(bedarf(schluessel(2)), move |_| {
                zaehler.fetch_add(1, Ordering::SeqCst);
                Ok::<_, String>(Erzeugt::neu(vec![2_u8; 30], 30))
            })
            .await
            .unwrap();
        drop(a);
        let zaehler = Arc::clone(&laeufe);
        let b = broker
            .anfordern(bedarf(schluessel(2)), move |_| {
                zaehler.fetch_add(1, Ordering::SeqCst);
                Ok::<_, String>(Erzeugt::neu(vec![3_u8; 30], 30))
            })
            .await
            .unwrap();
        assert_eq!(b[0], 2);
        assert_eq!(laeufe.load(Ordering::SeqCst), 1);
        assert_eq!(broker.bilanz().cachetreffer, 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn blockierende_cacheverdraengung_sperrt_weder_andere_jobs_noch_deduplizierung() {
        let mut eng = grenzen();
        eng.cache_bytes = 30;
        eng.cache_eintraege = 1;
        let broker = Laufzeitbroker::neu(eng).unwrap();
        let blockiert = Arc::new(AtomicBool::new(false));
        let drop_freigabe = Arc::new(AtomicBool::new(false));

        let alt = broker
            .anfordern(bedarf(schluessel(201)), {
                let blockiert = Arc::clone(&blockiert);
                let freigabe = Arc::clone(&drop_freigabe);
                move |_| {
                    Ok::<_, String>(Erzeugt::neu(
                        BlockierenderDrop {
                            blockiert: Some(blockiert),
                            freigabe: Some(freigabe),
                        },
                        30,
                    ))
                }
            })
            .await
            .unwrap();
        drop(alt);

        let zweiter = {
            let broker = broker.clone();
            tokio::spawn(async move {
                broker
                    .anfordern(bedarf(schluessel(202)), |_| {
                        Ok::<_, String>(Erzeugt::neu(BlockierenderDrop::normal(), 30))
                    })
                    .await
            })
        };
        warte_bis(|| blockiert.load(Ordering::Acquire)).await;
        assert_eq!(broker.bilanz().laufende_publikationen, 1);

        // Dieselbe Ressource wartet an der schmalen Publikationsbarriere und
        // darf keinen zweiten Worker starten.
        let gleich = {
            let broker = broker.clone();
            tokio::spawn(async move {
                broker
                    .anfordern::<BlockierenderDrop, _, String>(bedarf(schluessel(202)), |_| {
                        panic!("Publikationsbarriere muss Doppellauf verhindern")
                    })
                    .await
            })
        };

        // Eine andere Ressource muss trotz des absichtlich haengenden grossen
        // Drops bis in ihren Blockingworker gelangen.
        let dritter_begonnen = Arc::new(AtomicBool::new(false));
        let dritter_freigabe = Arc::new(AtomicBool::new(false));
        let dritter = {
            let broker = broker.clone();
            let begonnen = Arc::clone(&dritter_begonnen);
            let freigabe = Arc::clone(&dritter_freigabe);
            tokio::spawn(async move {
                broker
                    .anfordern(bedarf(schluessel(203)), move |_| {
                        begonnen.store(true, Ordering::Release);
                        while !freigabe.load(Ordering::Acquire) {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        Ok::<_, String>(Erzeugt::neu(BlockierenderDrop::normal(), 30))
                    })
                    .await
            })
        };
        warte_bis(|| dritter_begonnen.load(Ordering::Acquire)).await;
        assert_eq!(broker.bilanz().worker_gestartet, 3);

        drop_freigabe.store(true, Ordering::Release);
        let neu = zweiter.await.unwrap().unwrap();
        let mitbenutzt = gleich.await.unwrap().unwrap();
        assert_eq!(broker.bilanz().worker_gestartet, 3);
        drop(neu);
        drop(mitbenutzt);
        dritter_freigabe.store(true, Ordering::Release);
        assert!(dritter.await.unwrap().is_ok());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn letzter_abonnent_bricht_den_worker_kooperativ_ab() {
        let broker = Laufzeitbroker::neu(grenzen()).unwrap();
        let begonnen = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&begonnen);
        let anfrage = {
            let broker = broker.clone();
            tokio::spawn(async move {
                broker
                    .anfordern(bedarf(schluessel(3)), move |schein| {
                        flag.store(true, Ordering::Release);
                        while !schein.soll_abbrechen() {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        Err::<Erzeugt<Vec<u8>>, _>("kontrolliert beendet")
                    })
                    .await
            })
        };
        warte_bis(|| begonnen.load(Ordering::Acquire)).await;
        anfrage.abort();
        let _ = anfrage.await;
        warte_bis(|| broker.haushalt().bilanz().offen == 0).await;
        assert_eq!(broker.bilanz().anfragen_abgebrochen, 1);
        assert_eq!(broker.bilanz().offene_anfragen, 0);
    }

    /// Das Workerende je Ressourcenart zaehlt erst nach dem Join. Ein abgebrochener Worker, der das Signal gesehen hat,
    /// aber noch in seiner Arbeit steckt, ist nicht beendet, und seine Reservierung steht noch; erst nach der
    /// Rueckkehr steht `beendet`, `abgebrochen` — und der Haushalt ist zurueck auf null. Einmalarbeit zaehlt unter
    /// `einmalig`, ein Arbeitsfehler unter `fehler`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn workerende_je_art_zaehlt_erst_nach_dem_join() {
        let broker = Laufzeitbroker::neu(grenzen()).unwrap();
        let welle = Ressourcenart::Wellenpyramide.index();
        let begonnen = Arc::new(AtomicBool::new(false));
        let abbruch_gesehen = Arc::new(AtomicBool::new(false));
        let freigabe = Arc::new(AtomicBool::new(false));
        let anfrage = {
            let broker = broker.clone();
            let begonnen = Arc::clone(&begonnen);
            let abbruch_gesehen = Arc::clone(&abbruch_gesehen);
            let freigabe = Arc::clone(&freigabe);
            tokio::spawn(async move {
                broker
                    .anfordern(bedarf(schluessel(61)), move |schein| {
                        // Eine Frist statt endlosen Wartens.
                        let frist = std::time::Instant::now() + Duration::from_secs(10);
                        begonnen.store(true, Ordering::Release);
                        while !schein.soll_abbrechen() && std::time::Instant::now() < frist {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        abbruch_gesehen.store(true, Ordering::Release);
                        while !freigabe.load(Ordering::Acquire) && std::time::Instant::now() < frist
                        {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        Err::<Erzeugt<Vec<u8>>, _>("kontrolliert beendet")
                    })
                    .await
            })
        };
        warte_bis(|| begonnen.load(Ordering::Acquire)).await;
        let laeuft = broker.haushaltsdiagnose().worker_je_art[welle];
        assert_eq!(
            (laeuft.gestartet, laeuft.beendet, laeuft.laufend()),
            (1, 0, 1)
        );

        anfrage.abort();
        let _ = anfrage.await;
        warte_bis(|| abbruch_gesehen.load(Ordering::Acquire)).await;
        let vor_ende = broker.haushaltsdiagnose();
        assert_eq!(
            vor_ende.worker_je_art[welle].beendet, 0,
            "das Abbruchsignal ist kein Workerende"
        );
        assert_eq!(
            vor_ende.cpu_belegt, 1,
            "die Reservierung steht bis zum Ende"
        );

        freigabe.store(true, Ordering::Release);
        warte_bis(|| broker.haushaltsdiagnose().worker_je_art[welle].beendet == 1).await;
        let nach = broker.haushaltsdiagnose();
        let w = nach.worker_je_art[welle];
        assert_eq!((w.abgebrochen, w.fehler, w.laufend()), (1, 0, 0));
        assert_eq!(
            (nach.cpu_belegt, nach.io_belegt, nach.bytes_belegt),
            (0, 0, 0),
            "nach dem gezaehlten Ende ist der Haushalt zurueck"
        );
        assert_eq!(nach.anfragen_abgebrochen, 1);

        broker
            .ausfuehren(einmalbedarf(Jobklasse::Export), |_| Ok::<_, String>(()))
            .await
            .unwrap();
        let fehler = broker
            .ausfuehren(einmalbedarf(Jobklasse::ProjektIo), |_| {
                Err::<(), _>("absichtlich")
            })
            .await;
        assert!(matches!(fehler, Err(Brokerfehler::Arbeit(_))));
        warte_bis(|| broker.haushaltsdiagnose().worker_je_art[WORKERART_EINMALIG].beendet == 2)
            .await;
        let ende = broker.haushaltsdiagnose();
        let e = ende.worker_je_art[WORKERART_EINMALIG];
        assert_eq!((e.gestartet, e.abgebrochen, e.fehler), (2, 0, 1));
        assert_eq!(
            ende.worker_je_art[welle], w,
            "die andere Art bleibt unberuehrt"
        );
        assert_eq!((ende.worker_erfolgreich, ende.worker_fehler), (1, 2));
        assert_eq!(ende.anfragen_ueberholt, 0);
        assert_eq!(
            ende.gepinnt_bytes.gesamt.jetzt, 0,
            "ein abgebrochenes Ergebnis pinnt nichts"
        );
        assert_eq!(workerart_name(WORKERART_EINMALIG), "einmalig");
        assert_eq!(workerart_name(welle), "wellenpyramide");
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn neueste_absicht_beendet_alten_antwortweg_und_gewinnt() {
        let broker = Laufzeitbroker::neu(grenzen()).unwrap();
        let begonnen = Arc::new(AtomicBool::new(false));
        let flag = Arc::clone(&begonnen);
        let alt = {
            let broker = broker.clone();
            tokio::spawn(async move {
                let mut alt = bedarf(schluessel(4));
                alt.absicht = Some(Absicht {
                    bereich: "deck-a-laden".into(),
                    generation: 1,
                });
                broker
                    .anfordern(alt, move |schein| {
                        flag.store(true, Ordering::Release);
                        while !schein.soll_abbrechen() {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        Err::<Erzeugt<Vec<u8>>, _>("ueberholt")
                    })
                    .await
            })
        };
        warte_bis(|| begonnen.load(Ordering::Acquire)).await;

        let mut neu = bedarf(schluessel(5));
        neu.absicht = Some(Absicht {
            bereich: "deck-a-laden".into(),
            generation: 2,
        });
        let neu = broker
            .anfordern(neu, |_| Ok::<_, String>(Erzeugt::neu(vec![5_u8; 30], 30)))
            .await
            .unwrap();
        assert_eq!(neu[0], 5);
        assert!(matches!(alt.await.unwrap(), Err(Brokerfehler::Ueberholt)));
        assert_eq!(broker.bilanz().anfragen_ueberholt, 1);
        assert_eq!(broker.bilanz().offene_anfragen, 0);

        let mut veraltet = bedarf(schluessel(4));
        veraltet.absicht = Some(Absicht {
            bereich: "deck-a-laden".into(),
            generation: 1,
        });
        let veraltet = broker
            .anfordern::<Vec<u8>, _, String>(veraltet, |_| {
                panic!("veraltete Cache-/Jobanfrage darf nicht laufen")
            })
            .await;
        assert!(matches!(
            veraltet,
            Err(Brokerfehler::Abgewiesen(Ablehnung::UeberholteAbsicht))
        ));
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn absicht_verwerfen_laesst_geteilten_produzenten_fuer_andere_weiterlaufen() {
        let broker = Laufzeitbroker::neu(grenzen()).unwrap();
        let begonnen = Arc::new(AtomicBool::new(false));
        let freigabe = Arc::new(AtomicBool::new(false));
        let unerwartet_abgebrochen = Arc::new(AtomicBool::new(false));

        let erster = {
            let broker = broker.clone();
            let begonnen = Arc::clone(&begonnen);
            let freigabe = Arc::clone(&freigabe);
            let abgebrochen = Arc::clone(&unerwartet_abgebrochen);
            tokio::spawn(async move {
                let mut anfrage = bedarf(schluessel(44));
                anfrage.absicht = Some(Absicht {
                    bereich: "deck-a-laden".into(),
                    generation: 1,
                });
                broker
                    .anfordern(anfrage, move |schein| {
                        begonnen.store(true, Ordering::Release);
                        while !freigabe.load(Ordering::Acquire) {
                            if schein.soll_abbrechen() {
                                abgebrochen.store(true, Ordering::Release);
                                return Err("geteilt abgebrochen");
                            }
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        Ok::<_, &str>(Erzeugt::neu(vec![44_u8; 30], 30))
                    })
                    .await
            })
        };
        warte_bis(|| begonnen.load(Ordering::Acquire)).await;

        let zweiter = {
            let broker = broker.clone();
            tokio::spawn(async move {
                let mut anfrage = bedarf(schluessel(44));
                anfrage.absicht = Some(Absicht {
                    bereich: "deck-b-laden".into(),
                    generation: 1,
                });
                broker
                    .anfordern::<Vec<u8>, _, &str>(anfrage, |_| {
                        panic!("geteilter Produzent darf nicht doppelt laufen")
                    })
                    .await
            })
        };
        warte_bis(|| broker.bilanz().offene_anfragen == 2).await;

        assert!(
            broker
                .absicht_verwerfen(Absicht {
                    bereich: "deck-a-laden".into(),
                    generation: 2,
                })
                .unwrap()
        );
        assert!(matches!(
            erster.await.unwrap(),
            Err(Brokerfehler::Ueberholt)
        ));
        assert!(!unerwartet_abgebrochen.load(Ordering::Acquire));

        freigabe.store(true, Ordering::Release);
        let weiter = zweiter.await.unwrap().unwrap();
        assert_eq!(weiter[0], 44);
        assert!(!unerwartet_abgebrochen.load(Ordering::Acquire));
        assert_eq!(broker.bilanz().worker_gestartet, 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn wechselnde_bereiche_bleiben_lru_begrenzt_und_laufende_bleiben_verankert() {
        let mut klein = grenzen();
        klein.gemerkte_absichten = 2;
        let broker = Laufzeitbroker::neu(klein).unwrap();

        for n in 1..=2 {
            let mut anfrage = bedarf(schluessel(110 + n));
            anfrage.absicht = Some(Absicht {
                bereich: format!("bereich-{n}"),
                generation: 1,
            });
            drop(
                broker
                    .anfordern(anfrage, move |_| {
                        Ok::<_, String>(Erzeugt::neu(vec![n as u8; 30], 30))
                    })
                    .await
                    .unwrap(),
            );
        }

        // Ein Cachetreffer ist ebenfalls reale Nutzung und beruehrt Bereich 2.
        let mut beruehre_zwei = bedarf(schluessel(112));
        beruehre_zwei.absicht = Some(Absicht {
            bereich: "bereich-2".into(),
            generation: 1,
        });
        drop(
            broker
                .anfordern::<Vec<u8>, _, String>(beruehre_zwei, |_| {
                    panic!("Cachetreffer darf nicht arbeiten")
                })
                .await
                .unwrap(),
        );

        for n in 3..=20 {
            let mut anfrage = bedarf(schluessel(110 + n));
            anfrage.absicht = Some(Absicht {
                bereich: format!("bereich-{n}"),
                generation: 1,
            });
            drop(
                broker
                    .anfordern(anfrage, move |_| {
                        Ok::<_, String>(Erzeugt::neu(vec![n as u8; 30], 30))
                    })
                    .await
                    .unwrap(),
            );
            assert!(broker.bilanz().gemerkte_absichten <= 2);
        }
        {
            let koordination = broker
                .inneres
                .koordination
                .lock()
                .unwrap_or_else(|e| e.into_inner());
            assert_eq!(koordination.absichten.len(), 2);
            assert!(koordination.absichten.contains_key("bereich-19"));
            assert!(koordination.absichten.contains_key("bereich-20"));
        }

        let mut eins = grenzen();
        eins.gemerkte_absichten = 1;
        let broker = Laufzeitbroker::neu(eins).unwrap();
        let begonnen = Arc::new(AtomicBool::new(false));
        let freigabe = Arc::new(AtomicBool::new(false));
        let laufend = {
            let broker = broker.clone();
            let begonnen = Arc::clone(&begonnen);
            let freigabe = Arc::clone(&freigabe);
            tokio::spawn(async move {
                let mut anfrage = bedarf(schluessel(140));
                anfrage.absicht = Some(Absicht {
                    bereich: "aktiv".into(),
                    generation: 1,
                });
                broker
                    .anfordern(anfrage, move |_| {
                        begonnen.store(true, Ordering::Release);
                        while !freigabe.load(Ordering::Acquire) {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        Ok::<_, String>(Erzeugt::neu(vec![1_u8; 30], 30))
                    })
                    .await
            })
        };
        warte_bis(|| begonnen.load(Ordering::Acquire)).await;
        let mut zweite_absicht = bedarf(schluessel(141));
        zweite_absicht.absicht = Some(Absicht {
            bereich: "noch-aktiv".into(),
            generation: 1,
        });
        assert!(matches!(
            broker
                .anfordern::<Vec<u8>, _, String>(zweite_absicht, |_| {
                    panic!("volle aktive Absichtsliste darf nicht starten")
                })
                .await,
            Err(Brokerfehler::Abgewiesen(Ablehnung::AbsichtslisteVoll))
        ));
        freigabe.store(true, Ordering::Release);
        assert!(laufend.await.unwrap().is_ok());
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ein_abgebrochener_von_zwei_abonnenten_stoppt_den_worker_nicht() {
        let broker = Laufzeitbroker::neu(grenzen()).unwrap();
        let begonnen = Arc::new(AtomicBool::new(false));
        let freigabe = Arc::new(AtomicBool::new(false));
        let erster = {
            let broker = broker.clone();
            let begonnen = Arc::clone(&begonnen);
            let freigabe = Arc::clone(&freigabe);
            tokio::spawn(async move {
                broker
                    .anfordern(bedarf(schluessel(6)), move |schein| {
                        begonnen.store(true, Ordering::Release);
                        while !freigabe.load(Ordering::Acquire) {
                            assert!(!schein.soll_abbrechen());
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        Ok::<_, String>(Erzeugt::neu(vec![6_u8; 30], 30))
                    })
                    .await
            })
        };
        warte_bis(|| begonnen.load(Ordering::Acquire)).await;
        let zweiter = {
            let broker = broker.clone();
            tokio::spawn(async move {
                broker
                    .anfordern::<Vec<u8>, _, String>(bedarf(schluessel(6)), |_| {
                        panic!("zweite Closure darf nie laufen")
                    })
                    .await
            })
        };
        warte_bis(|| broker.bilanz().offene_anfragen == 2).await;
        erster.abort();
        let _ = erster.await;
        freigabe.store(true, Ordering::Release);
        assert_eq!(zweiter.await.unwrap().unwrap()[0], 6);
        assert_eq!(broker.bilanz().worker_gestartet, 1);
    }

    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn feste_anfragegrenze_liefert_backpressure_ohne_spawn() {
        let mut klein = grenzen();
        klein.offene_jobs = 1;
        klein.offene_verbraucher = 1;
        let broker = Laufzeitbroker::neu(klein).unwrap();
        let begonnen = Arc::new(AtomicBool::new(false));
        let freigabe = Arc::new(AtomicBool::new(false));
        let eins = {
            let broker = broker.clone();
            let begonnen = Arc::clone(&begonnen);
            let freigabe = Arc::clone(&freigabe);
            tokio::spawn(async move {
                broker
                    .anfordern(bedarf(schluessel(7)), move |_| {
                        begonnen.store(true, Ordering::Release);
                        while !freigabe.load(Ordering::Acquire) {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        Ok::<_, String>(Erzeugt::neu(vec![7_u8; 30], 30))
                    })
                    .await
            })
        };
        warte_bis(|| begonnen.load(Ordering::Acquire)).await;
        let abgelehnt = broker
            .anfordern(bedarf(schluessel(8)), |_| {
                Ok::<_, String>(Erzeugt::neu(vec![8_u8; 30], 30))
            })
            .await;
        assert!(matches!(
            abgelehnt,
            Err(Brokerfehler::Abgewiesen(Ablehnung::VerbraucherlisteVoll))
        ));
        freigabe.store(true, Ordering::Release);
        assert!(eins.await.unwrap().is_ok());
        assert_eq!(broker.bilanz().worker_gestartet, 1);
    }

    #[test]
    fn jobklassen_bleiben_im_brokerbedarf_explizit() {
        let mut b = bedarf(schluessel(9));
        b.klasse = Jobklasse::HoerbaresVorladen;
        assert_eq!(b.klasse, Jobklasse::HoerbaresVorladen);
    }

    use super::super::dateifassung::{lese_zaehler, setze_lese_verzoegerung};

    fn fassungsdatei(name: &str) -> std::path::PathBuf {
        let pfad = std::env::temp_dir().join(format!(
            "hades-broker-fassung-{}-{name}.bin",
            std::process::id()
        ));
        std::fs::write(&pfad, vec![7_u8; 100_000]).unwrap();
        pfad
    }

    /// Gleichzeitige Aufrufe derselben Quelle werden zusammengefasst:
    /// Vier Aufrufer, die zugleich fragen, lesen die Datei einmal — und jeder
    /// bekommt dieselbe Fassung (und dieselbe Lease). Gleich danach fragt einer
    /// neu: Es gibt keinen Merker ueber den Abschluss hinaus, also wird wieder
    /// gelesen.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn gleichzeitige_aufrufe_derselben_quelle_lesen_die_datei_einmal() {
        let pfad = fassungsdatei("gleichzeitig");
        // Das Lesen dauert 150 ms: Alle Aufrufer treffen den laufenden Lauf.
        setze_lese_verzoegerung(&pfad, 150);
        let broker = Laufzeitbroker::speicherschonend();
        let (a, b, c, d) = tokio::join!(
            broker.quelle_halten(&pfad, Jobklasse::SichtbareWelle),
            broker.quelle_halten(&pfad, Jobklasse::SichtbareWelle),
            broker.quelle_halten(&pfad, Jobklasse::SichtbareWelle),
            broker.quelle_halten(&pfad, Jobklasse::Analyse),
        );
        let (a, b, c, d) = (a.unwrap(), b.unwrap(), c.unwrap(), d.unwrap());
        assert_eq!(a.fassung(), b.fassung());
        assert_eq!(a.fassung(), c.fassung());
        assert_eq!(a.fassung(), d.fassung());
        assert!(
            Arc::ptr_eq(a.anker(), b.anker()) && Arc::ptr_eq(a.anker(), d.anker()),
            "alle teilen dieselbe Lease"
        );
        assert_eq!(
            lese_zaehler(&pfad).0,
            1,
            "vier gleichzeitige Aufrufer, eine Lesung"
        );
        assert_eq!(broker.bilanz().worker_gestartet, 1, "ein Job im Haushalt");

        let noch_einmal = broker
            .quelle_halten(&pfad, Jobklasse::SichtbareWelle)
            .await
            .unwrap();
        assert_eq!(noch_einmal.fassung(), a.fassung());
        assert!(
            !Arc::ptr_eq(a.anker(), noch_einmal.anker()),
            "wer nach dem Abschluss fragt, haelt neu"
        );
        assert_eq!(
            lese_zaehler(&pfad).0,
            2,
            "kein Merker ueber den Abschluss hinaus: Wer danach fragt, liest neu"
        );
        setze_lese_verzoegerung(&pfad, 0);
        drop((a, b, c, d, noch_einmal));
        std::fs::remove_file(&pfad).unwrap();
    }

    /// Verlaesst der erste Aufrufer seine Anfrage (Abbruch, Verbindungsende), bleibt
    /// kein anderer haengen: Der naechste uebernimmt die Bestimmung.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ein_abgebrochener_erster_aufrufer_laesst_die_anderen_nicht_haengen() {
        let pfad = fassungsdatei("abgebrochen");
        setze_lese_verzoegerung(&pfad, 200);
        let broker = Laufzeitbroker::speicherschonend();
        let erster = tokio::time::timeout(
            Duration::from_millis(40),
            broker.quelle_halten(&pfad, Jobklasse::SichtbareWelle),
        );
        let zweiter = broker.quelle_halten(&pfad, Jobklasse::SichtbareWelle);
        let (erster, zweiter) = tokio::join!(erster, zweiter);
        assert!(erster.is_err(), "der erste Aufrufer hat aufgegeben");
        assert!(zweiter.is_ok(), "der zweite bekommt seine Fassung trotzdem");
        setze_lese_verzoegerung(&pfad, 0);
        drop(zweiter);
        std::fs::remove_file(&pfad).unwrap();
    }

    /// Ein Fehler (die Datei gibt es nicht) kommt bei jedem Aufrufer an — und
    /// bleibt nicht als Merker liegen: Die Datei, die danach entsteht, wird
    /// gefunden.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn ein_fehler_bleibt_nicht_als_merker_liegen() {
        let pfad = std::env::temp_dir().join(format!(
            "hades-broker-fassung-{}-spaeter.bin",
            std::process::id()
        ));
        let _ = std::fs::remove_file(&pfad);
        let broker = Laufzeitbroker::speicherschonend();
        let (a, b) = tokio::join!(
            broker.quelle_halten(&pfad, Jobklasse::Analyse),
            broker.quelle_halten(&pfad, Jobklasse::Analyse),
        );
        assert!(matches!(a, Err(Brokerfehler::Arbeit(_))), "{a:?}");
        assert!(matches!(b, Err(Brokerfehler::Arbeit(_))), "{b:?}");
        std::fs::write(&pfad, b"da").unwrap();
        let spaeter = broker.quelle_halten(&pfad, Jobklasse::Analyse).await;
        assert!(
            spaeter.is_ok(),
            "der Fehler von eben darf nicht stehen bleiben"
        );
        drop(spaeter);
        std::fs::remove_file(&pfad).unwrap();
    }

    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn ein_fremder_schreiber_lehnt_das_halten_nach_dem_warten_ab() {
        let pfad = fassungsdatei("belegt");
        let fremd = std::fs::OpenOptions::new().write(true).open(&pfad).unwrap();
        let broker = Laufzeitbroker::speicherschonend();

        let beginn = std::time::Instant::now();
        let ergebnis = broker.quelle_halten(&pfad, Jobklasse::SichtbareWelle).await;
        let gewartet = beginn.elapsed();
        assert!(
            matches!(ergebnis, Err(Brokerfehler::QuelleBelegt)),
            "{ergebnis:?}"
        );
        assert!(
            gewartet >= Duration::from_millis(1_400),
            "dreimal 500 ms Wiederholung, gewartet wurde nur {gewartet:?}"
        );
        assert!(
            gewartet < Duration::from_millis(4_000),
            "das Warten ist begrenzt: {gewartet:?}"
        );
        assert_eq!(
            Brokerfehler::QuelleBelegt.to_string(),
            "Die Datei wird gerade von einem anderen Programm geschrieben. \
             Laden, wenn es fertig ist."
        );
        assert_eq!(
            broker.bilanz().worker_gestartet,
            4,
            "ein Versuch und drei Wiederholungen, jeder ein kurzer Job"
        );

        // Schliesst der Schreiber, gelingt es sofort — und sperrt dann selbst.
        drop(fremd);
        let haltung = broker
            .quelle_halten(&pfad, Jobklasse::SichtbareWelle)
            .await
            .unwrap();
        assert!(
            std::fs::OpenOptions::new().write(true).open(&pfad).is_err(),
            "die Haltung sperrt fremdes Schreiben"
        );
        drop(haltung);
        assert!(
            std::fs::OpenOptions::new().write(true).open(&pfad).is_ok(),
            "und gibt es beim Loslassen frei"
        );
        std::fs::remove_file(&pfad).unwrap();
    }

    /// Wartet auf einen Zustand — ohne die Wanduhr als Urteil: Die Frist ist nur das Netz gegen ein Haengen,
    /// kein Teil der Aussage. Gepollt wird mit einem kurzen Schlaf, nicht mit `yield_now`.
    #[cfg_attr(not(windows), allow(dead_code))] // nur die Proben für Windows brauchen sie
    async fn warte_auf(pruefung: impl Fn() -> bool) {
        tokio::time::timeout(Duration::from_secs(60), async {
            while !pruefung() {
                tokio::time::sleep(Duration::from_millis(2)).await;
            }
        })
        .await
        .expect("der Zustand wurde erreicht (die Frist ist nur das Netz gegen ein Haengen)");
    }

    /// Geurteilt wird nach Zaehlern und nach dem Haushalt.
    ///
    /// `last_ms` ist die kuenstliche Last: Ein Job derselben Klasse haelt fuer diese Zeit den einzigen Platz der
    /// Klasse (`sichtbare_welle: laufend 1`), der erste Versuch wartet im Haushalt, wie auf einer ausgelasteten
    /// Maschine. Mit 0 laeuft es ohne.
    #[cfg(windows)]
    async fn halten_mit_einem_schreiber_der_waehrend_des_wartens_schliesst(
        name: &str,
        last_ms: u64,
    ) {
        let pfad = fassungsdatei(name);
        let fremd = std::fs::OpenOptions::new().write(true).open(&pfad).unwrap();
        let broker = Laufzeitbroker::speicherschonend();

        let vorlauf = u64::from(last_ms > 0);
        let last = (last_ms > 0).then(|| {
            let broker = broker.clone();
            tokio::spawn(async move {
                broker
                    .ausfuehren(einmalbedarf(Jobklasse::SichtbareWelle), move |_| {
                        std::thread::sleep(Duration::from_millis(last_ms));
                        Ok::<_, String>(())
                    })
                    .await
            })
        });
        if last.is_some() {
            warte_auf(|| broker.bilanz().worker_gestartet == 1).await;
        }

        let halten = {
            let broker = broker.clone();
            let pfad = pfad.clone();
            tokio::spawn(
                async move { broker.quelle_halten(&pfad, Jobklasse::SichtbareWelle).await },
            )
        };
        // Ursaechlich statt nach der Uhr: Der Schreiber schliesst, sobald der erste Versuch (nach der Last, falls
        // es sie gibt) gelaufen ist und „belegt“ gemeldet hat.
        warte_auf(|| broker.bilanz().worker_erfolgreich > vorlauf).await;
        drop(fremd);

        let haltung = halten
            .await
            .unwrap()
            .expect("der Schreiber hat geschlossen, bevor die Wiederholungen aufgebraucht waren");
        if let Some(last) = last {
            last.await.unwrap().expect("die Last lief zu Ende");
        }

        let bilanz = broker.bilanz();
        assert!(
            bilanz.worker_gestartet >= vorlauf + 2,
            "der erste Versuch und mindestens eine Wiederholung, je ein kurzer Job: {bilanz:?}"
        );
        assert_eq!(
            bilanz.worker_fehler, 0,
            "kein Versuch ist gescheitert: {bilanz:?}"
        );
        assert_eq!(
            bilanz.worker_gestartet, bilanz.worker_erfolgreich,
            "jeder gestartete Worker kam zurueck: {bilanz:?}"
        );
        warte_auf(|| {
            let haushalt = broker.haushalt().bilanz();
            haushalt.laufend == 0 && haushalt.offen == 0
        })
        .await;
        assert!(
            std::fs::OpenOptions::new().write(true).open(&pfad).is_err(),
            "die Haltung sperrt fremdes Schreiben"
        );
        drop(haltung);
        std::fs::remove_file(&pfad).unwrap();
    }

    /// Schliesst der Schreiber waehrend des Wartens, gelingt eine spaetere Wiederholung. Ohne Wanduhr.
    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn ein_schreiber_der_waehrend_des_wartens_schliesst_laesst_das_halten_gelingen() {
        halten_mit_einem_schreiber_der_waehrend_des_wartens_schliesst("belegt-kurz", 0).await;
    }

    /// Derselbe Ablauf unter Last: Der erste Versuch wartet 300 ms im Haushalt, ehe er laeuft.
    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn ein_schreiber_der_waehrend_des_wartens_schliesst_auch_unter_last() {
        halten_mit_einem_schreiber_der_waehrend_des_wartens_schliesst("belegt-last", 300).await;
    }

    // -----------------------------------------------------------------------
    // Live tritt einem wartenden Analyseauftrag bei
    // -----------------------------------------------------------------------

    /// Setzt die Freigabe eines blockierten Workers beim Fallen.
    struct Freigabe(Arc<AtomicBool>);

    impl Drop for Freigabe {
        fn drop(&mut self) {
            self.0.store(true, Ordering::Release);
        }
    }

    /// Der Haushalt hebt einen wartenden Analyseauftrag in die Klasse eines beitretenden Live-Abnehmers
    /// (`ressourcen::tests`); hier steht derselbe Ablauf am Dispatcher: Nach dem Beitritt scannt er
    /// neu, startet den Auftrag in der Live-Reserve.
    ///
    /// (1) Einen Analyseplatz blockieren, (2) eine zweite Quelle in die Analysewarteschlange stellen
    /// (Kontrollfall: Sie startet binnen 150 ms nicht), (3) einen Live-Abnehmer derselben Quelle
    /// beitreten lassen. Verlangt ist begrenzter Live-Fortschritt.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn live_der_einem_wartenden_analyseauftrag_beitritt_bringt_ihn_in_die_live_reserve() {
        let broker = Laufzeitbroker::neu(grenzen()).unwrap();
        let klasse = |klasse: Jobklasse, n: u64| Bedarf {
            klasse,
            ..bedarf(schluessel(n))
        };

        // (1) Den einen Analyseplatz blockieren.
        let platz_begonnen = Arc::new(AtomicBool::new(false));
        let platz_frei = Arc::new(AtomicBool::new(false));
        let _freigabe = Freigabe(Arc::clone(&platz_frei));
        let platz = {
            let broker = broker.clone();
            let begonnen = Arc::clone(&platz_begonnen);
            let frei = Arc::clone(&platz_frei);
            tokio::spawn(async move {
                broker
                    .anfordern(klasse(Jobklasse::Analyse, 501), move |_| {
                        begonnen.store(true, Ordering::Release);
                        while !frei.load(Ordering::Acquire) {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        Ok::<_, String>(Erzeugt::neu(vec![1_u8; 30], 30))
                    })
                    .await
            })
        };
        warte_bis(|| platz_begonnen.load(Ordering::Acquire)).await;

        // (2) Eine zweite Quelle wartet in der Analyseklasse — und startet nicht.
        let zweite_begonnen = Arc::new(AtomicBool::new(false));
        let zweite = {
            let broker = broker.clone();
            let begonnen = Arc::clone(&zweite_begonnen);
            tokio::spawn(async move {
                broker
                    .anfordern(klasse(Jobklasse::Analyse, 502), move |_| {
                        begonnen.store(true, Ordering::Release);
                        Ok::<_, String>(Erzeugt::neu(vec![2_u8; 30], 30))
                    })
                    .await
            })
        };
        warte_bis(|| broker.haushalt().bilanz().wartend == 1).await;
        tokio::time::sleep(Duration::from_millis(150)).await;
        assert!(
            !zweite_begonnen.load(Ordering::Acquire),
            "Kontrollfall: Solange der Analyseplatz belegt ist, startet die zweite Quelle nicht"
        );

        // (3) Live tritt derselben Quelle bei (seine Closure laeuft nie: der Produzent ist geteilt).
        let live = {
            let broker = broker.clone();
            tokio::spawn(async move {
                broker
                    .anfordern::<Vec<u8>, _, String>(
                        klasse(Jobklasse::HoerbaresVorladen, 502),
                        |_| {
                            panic!(
                                "Live teilt den wartenden Produzenten und startet keinen zweiten"
                            )
                        },
                    )
                    .await
            })
        };
        // Begrenzter Live-Fortschritt: Die Quelle wird gerechnet, ohne dass der Analyseplatz frei wird.
        warte_bis(|| zweite_begonnen.load(Ordering::Acquire)).await;
        assert!(
            !platz_frei.load(Ordering::Acquire) && !platz.is_finished(),
            "der Analyseplatz war die ganze Zeit belegt"
        );
        assert_eq!(live.await.unwrap().unwrap()[0], 2);
        assert_eq!(zweite.await.unwrap().unwrap()[0], 2);
        assert_eq!(
            broker.bilanz().worker_gestartet,
            2,
            "zwei Worker, nicht drei"
        );

        platz_frei.store(true, Ordering::Release);
        assert!(platz.await.unwrap().is_ok());
    }

    // -----------------------------------------------------------------------
    // Der Halter gehoert dem Worker, nicht dem Warter
    // -----------------------------------------------------------------------

    /// Meldet sein Fallen — und wo.
    struct MeldenderHalter {
        gefallen: Arc<AtomicBool>,
        thread: Arc<Mutex<Option<ThreadId>>>,
    }

    impl Drop for MeldenderHalter {
        fn drop(&mut self) {
            *self.thread.lock().unwrap_or_else(|e| e.into_inner()) =
                Some(std::thread::current().id());
            self.gefallen.store(true, Ordering::Release);
        }
    }

    fn meldender_halter() -> (
        MeldenderHalter,
        Arc<AtomicBool>,
        Arc<Mutex<Option<ThreadId>>>,
    ) {
        let gefallen = Arc::new(AtomicBool::new(false));
        let thread = Arc::new(Mutex::new(None));
        (
            MeldenderHalter {
                gefallen: Arc::clone(&gefallen),
                thread: Arc::clone(&thread),
            },
            gefallen,
            thread,
        )
    }

    /// Der letzte Warter geht, der Worker steht noch mitten in der Arbeit — der Halter lebt weiter
    /// und faellt erst mit dem Ende der Arbeit, im Worker und nicht auf dem Thread des Aufrufers.
    /// (`ein_geschlossenes_tor…` und die Dateitests in `server/wellen.rs` und `server/deck_stream.rs`
    /// zeigen es an echten Dateien; dieser Test haengt nicht an einem Dateisystem.)
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn der_halter_lebt_bis_der_worker_endet_auch_wenn_der_letzte_warter_geht() {
        let broker = Laufzeitbroker::neu(grenzen()).unwrap();
        let (halter, gefallen, fallthread) = meldender_halter();
        let begonnen = Arc::new(AtomicBool::new(false));
        let freigabe = Arc::new(AtomicBool::new(false));
        let _frei = Freigabe(Arc::clone(&freigabe));
        let (aufrufer_sender, aufrufer_empfaenger) = oneshot::channel();
        let warter = {
            let broker = broker.clone();
            let begonnen = Arc::clone(&begonnen);
            let freigabe = Arc::clone(&freigabe);
            tokio::spawn(async move {
                let _ = aufrufer_sender.send(std::thread::current().id());
                broker
                    .anfordern_haltend(halter, bedarf(schluessel(601)), move |_| {
                        begonnen.store(true, Ordering::Release);
                        while !freigabe.load(Ordering::Acquire) {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        Ok::<_, String>(Erzeugt::neu(vec![6_u8; 30], 30))
                    })
                    .await
            })
        };
        let aufrufer_thread = aufrufer_empfaenger.await.unwrap();
        warte_bis(|| begonnen.load(Ordering::Acquire)).await;

        // Der letzte Warter geht; der Worker steht.
        warter.abort();
        let _ = warter.await;
        tokio::time::sleep(Duration::from_millis(100)).await;
        assert!(
            !gefallen.load(Ordering::Acquire),
            "der letzte Warter ist weg, der Worker arbeitet noch: Der Halter darf nicht gefallen sein"
        );
        assert_eq!(
            broker.haushalt().bilanz().laufend,
            1,
            "der Worker laeuft noch"
        );

        // Der Worker endet; erst jetzt fällt der Halter — und zwar vor dem Ende des Haushaltsjobs.
        freigabe.store(true, Ordering::Release);
        warte_bis(|| broker.haushalt().bilanz().offen == 0).await;
        assert!(
            gefallen.load(Ordering::Acquire),
            "mit dem Ende des Workers faellt der Halter"
        );
        let faellt_in = fallthread.lock().unwrap().expect("Fall-Thread notiert");
        assert_ne!(
            faellt_in, aufrufer_thread,
            "der Halter faellt im Worker (Blockingpool), nicht auf dem Thread des Aufrufers"
        );
    }

    /// Wartet der Auftrag noch (kein Platz), und der letzte Warter geht, wird die Closure verworfen — und
    /// mit ihr der Halter, auf dem Blockingpool: Wer nie gelesen hat, haelt auch nicht.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ein_verworfener_wartender_auftrag_laesst_seinen_halter_los() {
        let broker = Laufzeitbroker::neu(grenzen()).unwrap();
        // Den einen Analyseplatz blockieren, damit der zweite Auftrag wartet.
        let platz_begonnen = Arc::new(AtomicBool::new(false));
        let platz_frei = Arc::new(AtomicBool::new(false));
        let _freigabe = Freigabe(Arc::clone(&platz_frei));
        let platz = {
            let broker = broker.clone();
            let begonnen = Arc::clone(&platz_begonnen);
            let frei = Arc::clone(&platz_frei);
            tokio::spawn(async move {
                broker
                    .anfordern(
                        Bedarf {
                            klasse: Jobklasse::Analyse,
                            ..bedarf(schluessel(611))
                        },
                        move |_| {
                            begonnen.store(true, Ordering::Release);
                            while !frei.load(Ordering::Acquire) {
                                std::thread::sleep(Duration::from_millis(2));
                            }
                            Ok::<_, String>(Erzeugt::neu(vec![1_u8; 30], 30))
                        },
                    )
                    .await
            })
        };
        warte_bis(|| platz_begonnen.load(Ordering::Acquire)).await;

        let (halter, gefallen, _fallthread) = meldender_halter();
        let wartend = {
            let broker = broker.clone();
            tokio::spawn(async move {
                broker
                    .anfordern_haltend::<_, Vec<u8>, _, String>(
                        halter,
                        Bedarf {
                            klasse: Jobklasse::Analyse,
                            ..bedarf(schluessel(612))
                        },
                        |_| panic!("der wartende Auftrag darf nie laufen"),
                    )
                    .await
            })
        };
        warte_bis(|| broker.haushalt().bilanz().wartend == 1).await;
        assert!(
            !gefallen.load(Ordering::Acquire),
            "der Auftrag wartet, sein Halter ist noch in der Closure"
        );
        wartend.abort();
        let _ = wartend.await;
        warte_bis(|| gefallen.load(Ordering::Acquire)).await;
        assert_eq!(
            broker.bilanz().worker_gestartet,
            1,
            "nur der Platzhalter lief"
        );

        platz_frei.store(true, Ordering::Release);
        assert!(platz.await.unwrap().is_ok());
    }

    /// Die Clipwandlung ist ein Einmalauftrag (`ausfuehren`, kein Ergebnisschlüssel) der Klasse `SichtbareWelle`
    /// (laufend 1) mit einer Absicht je Adresse und Stimme und der Generation des Befehls.
    ///
    /// Der Ablauf: (A) Generation 1 läuft und steht · (B) Generation 2 kommt.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn eine_neuere_absicht_ersetzt_den_laufenden_und_den_wartenden_einmalauftrag() {
        let broker = Laufzeitbroker::neu(grenzen()).unwrap();
        let wandlung = |generation: u64| Bedarf {
            absicht: Some(Absicht {
                bereich: "seq:0:wandlung:3".into(),
                generation,
            }),
            ..einmalbedarf(Jobklasse::SichtbareWelle)
        };
        let a_begonnen = Arc::new(AtomicBool::new(false));
        let a_sah_abbruch = Arc::new(AtomicBool::new(false));
        let a_frei = Arc::new(AtomicBool::new(false));
        let _freigabe = Freigabe(Arc::clone(&a_frei));
        let b_lief = Arc::new(AtomicBool::new(false));
        let c_lief = Arc::new(AtomicBool::new(false));

        // (A) Generation 1 läuft und steht.
        let a = {
            let broker = broker.clone();
            let begonnen = Arc::clone(&a_begonnen);
            let abbruch = Arc::clone(&a_sah_abbruch);
            let frei = Arc::clone(&a_frei);
            tokio::spawn(async move {
                broker
                    .ausfuehren(wandlung(1), move |schein| {
                        begonnen.store(true, Ordering::Release);
                        while !frei.load(Ordering::Acquire) {
                            if schein.soll_abbrechen() {
                                abbruch.store(true, Ordering::Release);
                            }
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        Ok::<_, String>("alt")
                    })
                    .await
            })
        };
        warte_bis(|| a_begonnen.load(Ordering::Acquire)).await;

        // (B) Generation 2: A wird ersetzt, B wartet.
        let b = {
            let broker = broker.clone();
            let lief = Arc::clone(&b_lief);
            tokio::spawn(async move {
                broker
                    .ausfuehren(wandlung(2), move |_| {
                        lief.store(true, Ordering::Release);
                        Ok::<_, String>("neu")
                    })
                    .await
            })
        };
        for _ in 0..400 {
            if a_sah_abbruch.load(Ordering::Acquire) || b.is_finished() {
                break;
            }
            tokio::time::sleep(Duration::from_millis(5)).await;
        }
        if b.is_finished() {
            panic!(
                "die neuere Generation ersetzt die laufende Wandlung nicht, B wurde abgewiesen: {:?}",
                b.await
            );
        }
        assert!(
            a_sah_abbruch.load(Ordering::Acquire),
            "A sieht das Abbruchflag der neueren Generation nie"
        );
        let a_ergebnis = tokio::time::timeout(Duration::from_secs(2), a)
            .await
            .expect("der ersetzte Aufrufer endet, bevor sein Worker endet")
            .unwrap();
        assert_eq!(
            a_ergebnis,
            Err(Brokerfehler::Ueberholt),
            "der Aufrufer der alten Wandlung bekommt `Ueberholt`"
        );
        warte_bis(|| broker.haushalt().bilanz().wartend == 1).await;
        assert!(
            !b_lief.load(Ordering::Acquire),
            "B wartet: A belegt den Platz bis zum Workerende"
        );

        // (C) Generation 3: B (wartend) wird entfernt.
        let c = {
            let broker = broker.clone();
            let lief = Arc::clone(&c_lief);
            tokio::spawn(async move {
                broker
                    .ausfuehren(wandlung(3), move |_| {
                        lief.store(true, Ordering::Release);
                        Ok::<_, String>("neuer")
                    })
                    .await
            })
        };
        assert_eq!(
            b.await.unwrap(),
            Err(Brokerfehler::Ueberholt),
            "die wartende Wandlung wird ersetzt: Ihr Aufrufer bekommt `Ueberholt`"
        );
        assert!(
            !b_lief.load(Ordering::Acquire),
            "die ersetzte, wartende Wandlung läuft nie"
        );

        // A endet, C läuft.
        a_frei.store(true, Ordering::Release);
        assert_eq!(c.await.unwrap(), Ok("neuer"));
        assert!(c_lief.load(Ordering::Acquire));
        assert!(!b_lief.load(Ordering::Acquire));
        warte_bis(|| broker.haushalt().bilanz().offen == 0).await;
        assert_eq!(broker.haushalt().bilanz().bytes_belegt, 0);
    }

    // -----------------------------------------------------------------------
    // Ein Abbruch trifft laufende Einmalarbeit
    // -----------------------------------------------------------------------

    /// `absicht_verwerfen` bricht einen laufenden Einmalauftrag ab. Kontrollen im selben Lauf: Ein anderer
    /// Bereich trifft nichts, eine aeltere Nummer ist ueberholt und laesst den Auftrag laufen.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn absicht_verwerfen_bricht_laufende_einmalarbeit_ab() {
        let broker = Laufzeitbroker::neu(grenzen()).unwrap();
        let bereich = "stems-trennung";
        let trennung = Bedarf {
            absicht: Some(Absicht {
                bereich: bereich.into(),
                generation: 5,
            }),
            ..einmalbedarf(Jobklasse::Analyse)
        };
        let begonnen = Arc::new(AtomicBool::new(false));
        let sah_abbruch = Arc::new(AtomicBool::new(false));
        let frei = Arc::new(AtomicBool::new(false));
        let _freigabe = Freigabe(Arc::clone(&frei));
        let lauf = {
            let broker = broker.clone();
            let begonnen = Arc::clone(&begonnen);
            let abbruch = Arc::clone(&sah_abbruch);
            let frei = Arc::clone(&frei);
            tokio::spawn(async move {
                broker
                    .ausfuehren(trennung, move |schein| {
                        begonnen.store(true, Ordering::Release);
                        while !frei.load(Ordering::Acquire) {
                            if schein.soll_abbrechen() {
                                abbruch.store(true, Ordering::Release);
                                return Err("abgebrochen".to_string());
                            }
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        Ok::<_, String>("fertig")
                    })
                    .await
            })
        };
        warte_bis(|| begonnen.load(Ordering::Acquire)).await;

        // Kontrolle 1: ein anderer Bereich trifft nichts.
        assert_eq!(
            broker.absicht_verwerfen(Absicht {
                bereich: "noten-vorschlag".into(),
                generation: 9,
            }),
            Ok(false)
        );
        // Kontrolle 2: eine aeltere Nummer ist ueberholt und aendert nichts.
        assert_eq!(
            broker.absicht_verwerfen(Absicht {
                bereich: bereich.into(),
                generation: 4,
            }),
            Err(Brokerfehler::Abgewiesen(Ablehnung::UeberholteAbsicht))
        );
        tokio::time::sleep(Duration::from_millis(30)).await;
        assert!(
            !sah_abbruch.load(Ordering::Acquire) && !lauf.is_finished(),
            "eine ueberholte Nummer bricht nichts ab"
        );

        // Die Nummer, die die Oberflaeche schickt (dieselbe wie der Auftrag), trifft.
        assert_eq!(
            broker.absicht_verwerfen(Absicht {
                bereich: bereich.into(),
                generation: 5,
            }),
            Ok(true),
            "der Abbruch findet die Einmalarbeit"
        );
        let ergebnis = tokio::time::timeout(Duration::from_secs(2), lauf)
            .await
            .expect("der abgebrochene Aufrufer endet sofort")
            .unwrap();
        assert_eq!(ergebnis, Err(Brokerfehler::Ueberholt));
        warte_bis(|| sah_abbruch.load(Ordering::Acquire)).await;
        warte_bis(|| broker.haushalt().bilanz().offen == 0).await;
        assert_eq!(broker.haushalt().bilanz().bytes_belegt, 0);
        // Danach ist unter dem Bereich nichts mehr offen.
        assert_eq!(
            broker.absicht_verwerfen(Absicht {
                bereich: bereich.into(),
                generation: 6,
            }),
            Ok(false)
        );
    }

    /// Welche Eintrittsfunktion des Brokers ein Test faehrt: `anfordern` (Wellen, Analyse, Deck-Strom — cachebar)
    /// oder `ausfuehren` (Export, Projekt-I/O — ein Einmalauftrag ohne Ergebnisschluessel).
    #[derive(Clone, Copy, Debug)]
    enum Eintritt {
        Anfordern,
        Ausfuehren,
    }

    /// Faehrt einen Auftrag, dessen Closure die Ressource `halter` haelt (ein benanntes Binding im Rumpf, wie die
    /// Haltungen eines Exports): Sie meldet ihren Beginn, steht dann an einem Haken (`freigabe`) und kehrt erst zurueck,
    /// wenn der Test ihn oeffnet. `nummer` unterscheidet den Ergebnisschluessel des cachebaren Auftrags.
    async fn auftrag_mit_halter_in_der_closure(
        broker: Laufzeitbroker,
        eintritt: Eintritt,
        nummer: u64,
        halter: MeldenderHalter,
        begonnen: Arc<AtomicBool>,
        freigabe: Arc<AtomicBool>,
    ) -> Result<(), Brokerfehler> {
        match eintritt {
            Eintritt::Ausfuehren => {
                broker
                    .ausfuehren(einmalbedarf(Jobklasse::Export), move |_| {
                        let _ressource = halter;
                        begonnen.store(true, Ordering::Release);
                        while !freigabe.load(Ordering::Acquire) {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        Ok::<_, String>(())
                    })
                    .await
            }
            Eintritt::Anfordern => broker
                .anfordern(bedarf(schluessel(nummer)), move |_| {
                    let _ressource = halter;
                    begonnen.store(true, Ordering::Release);
                    while !freigabe.load(Ordering::Acquire) {
                        std::thread::sleep(Duration::from_millis(2));
                    }
                    Ok::<_, String>(Erzeugt::neu(vec![8_u8; 30], 30))
                })
                .await
                .map(|_| ()),
        }
    }

    /// Der Worker steht an einem Haken, die wartende Future wird verworfen — der Broker setzt nur das kooperative
    /// Abbruchsignal. Erwartet: Die Ressource lebt bis zur Rueckkehr der Closure, auf dem Worker faellt sie,
    /// danach ist sie frei. Gefahren mit den Produktionsgrenzen (`speicherschonend`) und durch beide
    /// Eintrittsfunktionen: Der Export geht ueber `ausfuehren`, die Wellen und das Deck ueber `anfordern`.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn eine_ressource_in_der_closure_lebt_bis_zur_rueckkehr_auch_wenn_die_future_verworfen_wird()
     {
        for eintritt in [Eintritt::Ausfuehren, Eintritt::Anfordern] {
            let broker = Laufzeitbroker::speicherschonend();
            let (halter, gefallen, fallthread) = meldender_halter();
            let begonnen = Arc::new(AtomicBool::new(false));
            let freigabe = Arc::new(AtomicBool::new(false));
            let _frei = Freigabe(Arc::clone(&freigabe));
            let (aufrufer_sender, aufrufer_empfaenger) = oneshot::channel();
            let warter = {
                let broker = broker.clone();
                let begonnen = Arc::clone(&begonnen);
                let freigabe = Arc::clone(&freigabe);
                tokio::spawn(async move {
                    let _ = aufrufer_sender.send(std::thread::current().id());
                    auftrag_mit_halter_in_der_closure(
                        broker, eintritt, 801, halter, begonnen, freigabe,
                    )
                    .await
                })
            };
            let aufrufer_thread = aufrufer_empfaenger.await.unwrap();
            warte_bis(|| begonnen.load(Ordering::Acquire)).await;

            // Die wartende Future wird verworfen; der Worker steht am Haken.
            warter.abort();
            let _ = warter.await;
            tokio::time::sleep(Duration::from_millis(100)).await;
            assert!(
                !gefallen.load(Ordering::Acquire),
                "{eintritt:?}: Die Future ist verworfen, der Worker steht noch — die Ressource in seiner Closure muss leben"
            );
            assert_eq!(
                broker.haushalt().bilanz().laufend,
                1,
                "{eintritt:?}: Der Worker laeuft noch"
            );

            // Der Worker kehrt zurueck: erst jetzt faellt die Ressource, auf dem Worker.
            freigabe.store(true, Ordering::Release);
            warte_bis(|| broker.haushalt().bilanz().offen == 0).await;
            assert!(
                gefallen.load(Ordering::Acquire),
                "{eintritt:?}: Mit der Rueckkehr der Closure faellt die Ressource"
            );
            let faellt_in = fallthread.lock().unwrap().expect("Fall-Thread notiert");
            assert_ne!(
                faellt_in, aufrufer_thread,
                "{eintritt:?}: Die Ressource faellt im Worker, nicht auf dem Thread des Aufrufers"
            );
        }
    }

    /// Wer nie gelesen hat, haelt auch nicht (die Kehrseite): Wartet der Auftrag noch — der Platz seiner Klasse
    /// ist belegt —, und seine Future wird verworfen, verwirft der Broker die Closure samt Ressource sofort, auf
    /// dem Blockingpool. Beide Eintrittsfunktionen.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn eine_ressource_in_der_closure_eines_wartenden_auftrags_faellt_mit_der_verworfenen_future()
     {
        for eintritt in [Eintritt::Ausfuehren, Eintritt::Anfordern] {
            let broker = Laufzeitbroker::speicherschonend();
            // Den einen Platz der Klasse belegen: derselbe Eintritt, ein anderer Auftrag.
            let (platz_halter, platz_gefallen, _) = meldender_halter();
            let platz_begonnen = Arc::new(AtomicBool::new(false));
            let platz_frei = Arc::new(AtomicBool::new(false));
            let _platz_freigabe = Freigabe(Arc::clone(&platz_frei));
            let platz = {
                let broker = broker.clone();
                let begonnen = Arc::clone(&platz_begonnen);
                let freigabe = Arc::clone(&platz_frei);
                tokio::spawn(async move {
                    auftrag_mit_halter_in_der_closure(
                        broker,
                        eintritt,
                        802,
                        platz_halter,
                        begonnen,
                        freigabe,
                    )
                    .await
                })
            };
            warte_bis(|| platz_begonnen.load(Ordering::Acquire)).await;

            // Der zweite Auftrag der Klasse wartet.
            let (halter, gefallen, _fallthread) = meldender_halter();
            let begonnen = Arc::new(AtomicBool::new(false));
            let wartend = {
                let broker = broker.clone();
                let begonnen = Arc::clone(&begonnen);
                tokio::spawn(async move {
                    auftrag_mit_halter_in_der_closure(
                        broker,
                        eintritt,
                        803,
                        halter,
                        begonnen,
                        Arc::new(AtomicBool::new(true)),
                    )
                    .await
                })
            };
            warte_bis(|| broker.haushalt().bilanz().wartend == 1).await;
            assert!(
                !gefallen.load(Ordering::Acquire) && !begonnen.load(Ordering::Acquire),
                "{eintritt:?}: Der Auftrag wartet, seine Closure ist noch ungestartet"
            );

            wartend.abort();
            let _ = wartend.await;
            warte_bis(|| gefallen.load(Ordering::Acquire)).await;
            assert!(
                !begonnen.load(Ordering::Acquire),
                "{eintritt:?}: Die verworfene, wartende Closure laeuft nie"
            );
            assert!(
                !platz_gefallen.load(Ordering::Acquire),
                "{eintritt:?}: Der Platzhalter steht weiter"
            );

            platz_frei.store(true, Ordering::Release);
            assert!(platz.await.unwrap().is_ok(), "{eintritt:?}");
        }
    }

    /// Kontrolle des Melders: Haelt der Warter die Ressource statt der Closure, faellt sie mit der
    /// verworfenen Future — vor dem Ende des Workers. Der Test oben waere dafuer rot; ohne diese Zeile
    /// bewiese seine Gruen nur, dass der Melder nichts sieht.
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn gegenprobe_ein_halter_am_warter_faellt_mit_der_verworfenen_future_vor_dem_worker() {
        for eintritt in [Eintritt::Ausfuehren, Eintritt::Anfordern] {
            let broker = Laufzeitbroker::speicherschonend();
            let (halter, gefallen, _fallthread) = meldender_halter();
            let begonnen = Arc::new(AtomicBool::new(false));
            let freigabe = Arc::new(AtomicBool::new(false));
            let _frei = Freigabe(Arc::clone(&freigabe));
            let warter = {
                let broker = broker.clone();
                let begonnen = Arc::clone(&begonnen);
                let freigabe = Arc::clone(&freigabe);
                tokio::spawn(async move {
                    // Der Halter gehoert dem Warter, die Closure kennt ihn nicht.
                    let _am_warter = halter;
                    match eintritt {
                        Eintritt::Ausfuehren => {
                            broker
                                .ausfuehren(einmalbedarf(Jobklasse::Export), move |_| {
                                    begonnen.store(true, Ordering::Release);
                                    while !freigabe.load(Ordering::Acquire) {
                                        std::thread::sleep(Duration::from_millis(2));
                                    }
                                    Ok::<_, String>(())
                                })
                                .await
                        }
                        Eintritt::Anfordern => broker
                            .anfordern(bedarf(schluessel(804)), move |_| {
                                begonnen.store(true, Ordering::Release);
                                while !freigabe.load(Ordering::Acquire) {
                                    std::thread::sleep(Duration::from_millis(2));
                                }
                                Ok::<_, String>(Erzeugt::neu(vec![8_u8; 30], 30))
                            })
                            .await
                            .map(|_| ()),
                    }
                })
            };
            warte_bis(|| begonnen.load(Ordering::Acquire)).await;
            warter.abort();
            let _ = warter.await;
            warte_bis(|| gefallen.load(Ordering::Acquire)).await;
            assert_eq!(
                broker.haushalt().bilanz().laufend,
                1,
                "{eintritt:?}: Der Worker laeuft noch, als die Ressource des Warters faellt — genau der Fehler"
            );
        }
    }

    /// Dieselbe Eigenschaft an einer echten Datei (Windows, Share-Modus): Ein Einmalauftrag der Klasse `Export` nimmt
    /// die Lease in seiner Arbeit (wie `schnitt::halte_und_vermesse_quellen`) und haelt sie bis zur Rueckkehr. Die
    /// Future wird verworfen, der Worker steht am Haken: Ein Schreiber, der die Quelle zu oeffnen versucht, scheitert mit
    /// `ERROR_SHARING_VIOLATION` (32); nach der Rueckkehr gelingt er (der Kontrollfall).
    #[cfg(windows)]
    #[tokio::test(flavor = "multi_thread", worker_threads = 4)]
    async fn ein_einmalauftrag_haelt_seine_quelle_bis_zur_rueckkehr_auch_wenn_die_future_verworfen_wird()
     {
        let pfad = fassungsdatei("ausfuehren-lease");
        let broker = Laufzeitbroker::speicherschonend();
        let begonnen = Arc::new(AtomicBool::new(false));
        let freigabe = Arc::new(AtomicBool::new(false));
        let _frei = Freigabe(Arc::clone(&freigabe));
        let warter = {
            let broker = broker.clone();
            let pfad = pfad.clone();
            let begonnen = Arc::clone(&begonnen);
            let freigabe = Arc::clone(&freigabe);
            tokio::spawn(async move {
                broker
                    .ausfuehren(einmalbedarf(Jobklasse::Export), move |schein| {
                        // Die Lease wird IN der Arbeit genommen und lebt bis zu ihrer Rueckkehr.
                        let mut abbrechen = || schein.soll_abbrechen();
                        let _haltung = Quellenhaltung::nehmen(&pfad, &mut abbrechen)
                            .map_err(|fehler| fehler.to_string())?;
                        begonnen.store(true, Ordering::Release);
                        while !freigabe.load(Ordering::Acquire) {
                            std::thread::sleep(Duration::from_millis(2));
                        }
                        Ok::<_, String>(())
                    })
                    .await
            })
        };
        warte_bis(|| begonnen.load(Ordering::Acquire)).await;

        warter.abort();
        let _ = warter.await;
        let waehrend = std::fs::OpenOptions::new()
            .write(true)
            .open(&pfad)
            .err()
            .and_then(|fehler| fehler.raw_os_error());
        assert_eq!(
            waehrend,
            Some(32),
            "Die Future ist verworfen, der Worker steht — ein Schreiber darf nicht in die Quelle ({waehrend:?})"
        );

        freigabe.store(true, Ordering::Release);
        warte_bis(|| broker.haushalt().bilanz().offen == 0).await;
        assert!(
            std::fs::OpenOptions::new().write(true).open(&pfad).is_ok(),
            "Nach der Rueckkehr der Closure ist die Datei wieder frei (der Kontrollfall)"
        );
        std::fs::remove_file(&pfad).unwrap();
    }
}
