//! Eigentumsfeste Leitung vom musikalischen Planer zum Audiocallback.
//!
//! Der Planungsdienst besitzt die grossen Nutzlasten. Er fuellt sie auf einem
//! eigenen Steuerthread und schiebt nur fertige Bloecke in SPSC-Ringe. Der
//! Callback liest feste Zahlen, behaelt hoechstens einen angebrochenen Block
//! je Zeitlinie und gibt jeden Besitz ueber Ruecklauf oder Parkplatz zurueck.
//! Damit wird im Callback weder geplant noch alloziert oder freigegeben.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicI64, AtomicU32, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::thread::JoinHandle;
use std::time::Duration;

use rtrb::{Consumer, Producer, PushError, RingBuffer};

use super::{MAX_STIMMEN, Stimme};
use crate::projekt::MusicalTime;
use crate::projekt::planung::{
    BlockPlanner, CallbackData, CallbackEvent, CallbackPayload, EventIdentity, Kreisstand,
    ObjectHandle, ParameterHandle, PlanningError, ResetReason, Taktgrenze,
};

/// Feste Zeitspanne eines vorgeplanten Pakets. Callbackgroessen duerfen davon
/// abweichen: Ereignisse werden ueber absolute Geraeteframes zusammengesetzt.
pub const PLAN_FRAMES: u32 = 512;
/// Acht Pakete decken bei 48 kHz rund 85 ms ab und lassen dem Steuerthread auch bei
/// einem grossen Treiberblock Luft.
pub const PAKETE_PRO_ZEITLINIE: usize = 8;
pub const MINDEST_VORLAUF: usize = 3;
/// Harte Kapazitaet je Paket. Eine Ueberschreitung wird gemessen und stoppt die
/// betreffende Planung, statt im Callback Speicher nachzufordern.
pub const EREIGNISSE_PRO_PAKET: usize = 256;

const ZEITLINIEN: usize = 17;
const GLOBAL_INDEX: usize = 16;
const PLAN_WARTEZEIT: Duration = Duration::from_micros(500);
const PLANSTATUS_INAKTIV: u64 = 0;
const PLANSTATUS_VORFUELLEN: u64 = 1 << 32;
const PLANSTATUS_AKTIV: u64 = 2 << 32;
const PLANSTATUS_PHASE: u64 = 0xffff_ffff_0000_0000;

#[inline]
fn planstatus_vorfuellen(epoche: u32) -> u64 {
    PLANSTATUS_VORFUELLEN | u64::from(epoche)
}

#[inline]
fn planstatus_aktiv(epoche: u32) -> u64 {
    PLANSTATUS_AKTIV | u64::from(epoche)
}

#[inline]
fn planstatus_epoche(status: u64) -> u32 {
    status as u32
}

#[inline]
fn planstatus_ist_vorfuellen(status: u64) -> bool {
    status & PLANSTATUS_PHASE == PLANSTATUS_VORFUELLEN
}

#[inline]
fn planstatus_ist_aktiv(status: u64) -> bool {
    status & PLANSTATUS_PHASE == PLANSTATUS_AKTIV
}

#[inline]
fn epoche_ist_neuer(kandidat: u32, referenz: u32) -> bool {
    let abstand = kandidat.wrapping_sub(referenz);
    abstand != 0 && abstand < (1 << 31)
}

#[derive(Debug, thiserror::Error)]
pub enum EreignisFehler {
    #[error("ungueltige Ereignisadresse {0}")]
    Adresse(u8),
    #[error("Ereignisrouting enthaelt mehr als {MAX_STIMMEN} Ziele")]
    ZuVieleRouten,
    #[error("Ereignisrouting enthaelt Ziel {0} mehrfach")]
    DoppelteRoute(u32),
    #[error("Planungsdienst ist beendet")]
    DienstBeendet,
    #[error("Planungsdienst antwortet nicht")]
    Zeitueberschreitung,
    #[error("Ereignisplanung fehlgeschlagen: {0}")]
    Planung(String),
    #[error("Planungsdienst konnte nicht gestartet werden: {0}")]
    Thread(String),
    #[error("Transportspur ist voll oder beendet")]
    TransportUeberlastet,
    #[error("Planauftrag wurde durch einen neueren Transportauftrag ueberholt")]
    Ueberholt,
    /// Ein Kreis, den es hier nicht geben kann.
    #[error("{0}")]
    Kreis(String),
}

impl From<PlanningError> for EreignisFehler {
    fn from(value: PlanningError) -> Self {
        Self::Planung(value.to_string())
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Route {
    target: ObjectHandle,
    stimme: u8,
}

const LEERE_ROUTE: Route = Route {
    target: ObjectHandle::UNBOUND,
    stimme: 0,
};

/// Die Zahl ist eine Obergrenze, keine Erwartung. Wer mehr bindet, bekommt
/// [`EreignisFehler::ZuVieleRouten`] und damit eine Absage — nicht eine stille
/// Haelfte.
///
/// Der Callback liest das Routing nur ueber eine Referenz
/// (`EreignisRouting::stimme` und `EreignisRouting::automationsziel` nehmen
/// `&self`): Mit der Decke von 32 Stimmen ist die Struktur gut ein Kilobyte gross,
/// und eine Kopie je Ereignis waere ein `memcpy` dieser Groesse, den niemand
/// braucht.
const MAX_PARAMETER_ROUTEN: usize = MAX_STIMMEN + 2 * crate::deck::MAX_KANAELE;

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct EreignisRouting {
    eintraege: [Route; MAX_STIMMEN],
    len: u8,
    parameter: [ParameterRoute; MAX_PARAMETER_ROUTEN],
    parameter_len: u8,
}

/// Bekannte Automationsziele der heutigen Sequenzer-API. Ungebundene
/// Parameter bleiben wirkungslos; sie werden nie als Gain fehlinterpretiert.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum AutomationsZiel {
    StimmeGain,
    StimmeFilter {
        guete: f32,
    },
    /// Der Kanalfader eines Decks. Der Wert ist der lineare Faktor 0..1 — dieselbe
    /// Groesse, die `AudioBefehl::DeckGainDb` nach `db_zu_linear` in den Glaetter legt,
    /// und deshalb genau derselbe Weg.
    KanalFader {
        deck: u8,
    },
    /// Der Effekt-Send desselben Kanals, ebenfalls 0..1.
    KanalSend {
        deck: u8,
    },
    /// Ein Regler der Gerätestimme auf der Spur des Ziels: `index` ist der Platz in
    /// ihrer Tafel (`geraete::param_index`), `log` sagt, ob die Tafel ihn logarithmisch
    /// führt (dann fährt die Bank in Oktaven), `stufen`, ob er nur ganze Stufen kennt
    /// (dann wird gerundet). Nur Fahrten ([`CallbackData::Fahrt`]) bewegen ihn; ein
    /// Punktwert auf dieses Ziel bleibt wirkungslos.
    GeraetParam {
        index: u8,
        log: bool,
        stufen: bool,
    },
    /// Ein Regler eines Effekts auf der Spur des Ziels: `effekt` ist die Kurzform seiner Kennung
    /// (`effektfolge::effekt_kurz`), `kennung` der Platz in `EFFEKT_LIVE_PARAMETER`, `log` fährt in Oktaven, `faktor`
    /// ist der Send des Kanals, den die Live-Folge von Echo und Hall in ihrer Mischung schon trägt.
    EffektParam {
        effekt: u32,
        kennung: u8,
        log: bool,
        faktor: f32,
    },
    /// Ein Regler des Clubfilters über der ganzen Musik: das einzige Ziel ohne Spur, es gehört dem Sequenzer
    /// selbst. `platz` zählt in `sequenzer::CLUBFAHRT`.
    Clubfilter {
        platz: u8,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
struct ParameterRoute {
    parameter: ParameterHandle,
    /// An welches Objekt diese Bindung gilt.
    ///
    /// Fuer Kanaele reicht das nicht — zwei Decks tragen beide eine Spur namens
    /// `fader`, und der Parameterhandle ist fuer beide derselbe
    /// (`IdRegistry::parameter_handle` schlaegt den Namen nach). Erst das Ziel des
    /// Ereignisses sagt, welches Deck gemeint ist.
    ziel_objekt: ObjectHandle,
    ziel: AutomationsZiel,
}

const LEERE_PARAMETER_ROUTE: ParameterRoute = ParameterRoute {
    parameter: ParameterHandle(u16::MAX),
    ziel_objekt: ObjectHandle::UNBOUND,
    ziel: AutomationsZiel::StimmeGain,
};

#[derive(Debug, Clone, Copy)]
pub(crate) struct EreignisZiel {
    pub stimme: Option<Stimme>,
    pub automation: Option<AutomationsZiel>,
    /// Der Planauftrag des Pakets, aus dem das Ereignis kommt; 0 ohne Paket (Offline-Wege, Resets).
    pub auftrag: u64,
}

impl EreignisRouting {
    pub fn neu(routen: &[(ObjectHandle, Stimme)]) -> Result<Self, EreignisFehler> {
        if routen.len() > MAX_STIMMEN {
            return Err(EreignisFehler::ZuVieleRouten);
        }
        let mut routing = Self {
            eintraege: [LEERE_ROUTE; MAX_STIMMEN],
            len: routen.len() as u8,
            parameter: [LEERE_PARAMETER_ROUTE; MAX_PARAMETER_ROUTEN],
            parameter_len: 0,
        };
        for (index, &(target, stimme)) in routen.iter().enumerate() {
            if routing.eintraege[..index]
                .iter()
                .any(|route| route.target == target)
            {
                return Err(EreignisFehler::DoppelteRoute(target.0));
            }
            routing.eintraege[index] = Route {
                target,
                stimme: stimme.index() as u8,
            };
        }
        Ok(routing)
    }

    /// Gilt fuer jedes Ziel dieses Parameters — der Weg der zwei Stimmenparameter,
    /// unveraendert.
    pub fn binde_parameter(
        self,
        parameter: ParameterHandle,
        ziel: AutomationsZiel,
    ) -> Result<Self, EreignisFehler> {
        self.binde_parameter_an(parameter, ObjectHandle::UNBOUND, ziel)
    }

    /// Bindet einen Parameterhandle an ein bestimmtes Objekt.
    ///
    /// Dasselbe Paar `(Parameter, Ziel)` darf nicht zweimal vorkommen;
    /// derselbe Parameter an zwei verschiedenen Objekten sehr wohl — genau
    /// dafuer gibt es diesen Weg.
    pub fn binde_parameter_an(
        mut self,
        parameter: ParameterHandle,
        ziel_objekt: ObjectHandle,
        ziel: AutomationsZiel,
    ) -> Result<Self, EreignisFehler> {
        if self.parameter[..usize::from(self.parameter_len)]
            .iter()
            .any(|route| route.parameter == parameter && route.ziel_objekt == ziel_objekt)
        {
            return Err(EreignisFehler::DoppelteRoute(u32::from(parameter.0)));
        }
        let index = usize::from(self.parameter_len);
        if index >= self.parameter.len() {
            return Err(EreignisFehler::ZuVieleRouten);
        }
        self.parameter[index] = ParameterRoute {
            parameter,
            ziel_objekt,
            ziel,
        };
        self.parameter_len += 1;
        Ok(self)
    }

    /// Die Kanaele, deren Fader oder Send eine Bindung bewegen kann, ein Bit je Deck. Gerechnet auf dem
    /// Planungsfaden, wenn er ein Paket fuellt; der Callback liest nur die Zahl.
    fn kanaele(&self) -> u16 {
        self.parameter
            .iter()
            .take(usize::from(self.parameter_len))
            .fold(0, |maske, route| match route.ziel {
                AutomationsZiel::KanalFader { deck } | AutomationsZiel::KanalSend { deck } => {
                    maske | 1u16.checked_shl(u32::from(deck)).unwrap_or(0)
                }
                // Ein Effektregler liegt auf der Folge einer Sequenzerspur, nie auf der eines Deckkanals.
                AutomationsZiel::StimmeGain
                | AutomationsZiel::StimmeFilter { .. }
                | AutomationsZiel::GeraetParam { .. }
                | AutomationsZiel::EffektParam { .. }
                | AutomationsZiel::Clubfilter { .. } => maske,
            })
    }

    /// Wie viele Parameterbindungen noch frei sind: Die Bindung der Fahrten hört dort
    /// mit einem Hinweis auf, statt die Zeitlinie abzusagen.
    pub fn freie_parameterplaetze(&self) -> usize {
        MAX_PARAMETER_ROUTEN - usize::from(self.parameter_len)
    }

    pub(crate) fn ziel_fuer(&self, event: CallbackEvent) -> EreignisZiel {
        EreignisZiel {
            stimme: self.stimme(event.target),
            automation: match event.data {
                CallbackData::Automation { parameter, .. }
                | CallbackData::Fahrt { parameter, .. } => {
                    self.automationsziel(parameter, event.target)
                }
                _ => None,
            },
            auftrag: 0,
        }
    }

    #[inline]
    fn stimme(&self, target: ObjectHandle) -> Option<Stimme> {
        self.eintraege[..usize::from(self.len)]
            .iter()
            .find(|route| route.target == target)
            .map(|route| Stimme::von_index(usize::from(route.stimme)))
    }

    /// Erst das genaue Ziel, dann die freie Bindung. Ein Kanal, der
    /// ausdruecklich gebunden ist, gewinnt gegen eine Namensbindung, die
    /// fuer jedes Ziel gilt; sonst haenge eine Faderspur am Stimmengain.
    #[inline]
    fn automationsziel(
        &self,
        parameter: ParameterHandle,
        target: ObjectHandle,
    ) -> Option<AutomationsZiel> {
        let routen = &self.parameter[..usize::from(self.parameter_len)];
        routen
            .iter()
            .find(|route| route.parameter == parameter && route.ziel_objekt == target)
            .or_else(|| {
                routen.iter().find(|route| {
                    route.parameter == parameter && route.ziel_objekt == ObjectHandle::UNBOUND
                })
            })
            .map(|route| route.ziel)
    }
}

#[derive(Debug)]
struct PlanPaket {
    stream_epoche: u64,
    zeitlinien_epoche: u32,
    adresse: u8,
    /// Der Auftrag des Plans, der dieses Paket gefüllt hat. Ein nahtloser Tausch behält die Epoche; die Nummer
    /// zeigt, ob ein Paket noch vom Vorgänger stammt.
    auftrag: u64,
    kanaele: u16,
    routing: EreignisRouting,
    payload: CallbackPayload,
}

impl PlanPaket {
    fn leer(adresse: u8) -> Self {
        Self {
            stream_epoche: 0,
            zeitlinien_epoche: 0,
            adresse,
            auftrag: 0,
            kanaele: 0,
            routing: EreignisRouting {
                eintraege: [LEERE_ROUTE; MAX_STIMMEN],
                len: 0,
                parameter: [LEERE_PARAMETER_ROUTE; MAX_PARAMETER_ROUTEN],
                parameter_len: 0,
            },
            payload: CallbackPayload::with_capacity(EREIGNISSE_PRO_PAKET),
        }
    }
}

/// Atomare Diagnose des Pfads. Alle Zaehler werden im Callback nur erhoeht.
#[derive(Debug)]
pub struct EreignisStand {
    stream_epoche: u64,
    geraeteframe: AtomicU64,
    plan_unterlaeufe: AtomicU64,
    spaete_ereignisse: AtomicU64,
    rueckgabe_parkierungen: AtomicU64,
    planungsfehler: AtomicU64,
    vorgefuellte_pakete: AtomicU64,
    dienst_beendet: AtomicBool,
    planstatus: [Arc<AtomicU64>; ZEITLINIEN],
    callback_positionen: [PositionsMessstelle; ZEITLINIEN],
    /// Tatsächliche Callback-Freigabe: Epoche und Versatz gegen den vorgeplanten Anfang.
    start_bindungen: [PositionsMessstelle; ZEITLINIEN],
    positionen: [PositionsMessstelle; ZEITLINIEN],
    /// Je Zeitlinie der Plan, der auf seine Taktgrenze wartet.
    wartende: [Wartestelle; ZEITLINIEN],
}

/// Wer an einer Zeitlinie wartet und wie viele Takte noch. Ein Schreiber, der Planungsfaden; `kennung` 0 heisst:
/// keiner.
#[derive(Debug, Default)]
struct Wartestelle {
    kennung: AtomicU64,
    rest_takte: AtomicU64,
}

impl Wartestelle {
    fn setze(&self, wert: Option<(u64, f64)>) {
        let (kennung, rest) = wert.unwrap_or((0, 0.0));
        self.rest_takte.store(rest.to_bits(), Ordering::Release);
        self.kennung.store(kennung, Ordering::Release);
    }

    fn lies(&self) -> Option<(u64, f64)> {
        let kennung = self.kennung.load(Ordering::Acquire);
        let rest = f64::from_bits(self.rest_takte.load(Ordering::Acquire));
        (kennung != 0 && self.kennung.load(Ordering::Acquire) == kennung).then_some((kennung, rest))
    }
}

/// Bestaetigte musikalische Position eines freigegebenen Plans. Der Frame
/// bezeichnet den Callback-Blockanfang, keine vorausgeplante Nutzlast.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EreignisPosition {
    pub adresse: u8,
    pub stream_epoche: u64,
    pub zeitlinien_epoche: u32,
    pub geraeteframe: u64,
    pub position: MusicalTime,
    pub umlauf: u64,
    /// Nach ihm sind die Noten mit Chance oder Runde gewürfelt.
    pub durchlauf: u64,
    /// Die Takte, die hier kreisen.
    pub kreis: Option<Kreisstand>,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct PositionsWert {
    epoche: u32,
    geraeteframe: u64,
    position: MusicalTime,
    umlauf: u64,
    durchlauf: u64,
    kreis: Option<Kreisstand>,
}

/// Ein Schreiber je Messstelle: Callback fuer den Frameanker, Planungsthread
/// fuer die musikalische Position. Leser versuchen hoechstens dreimal und
/// lassen einen kollidierenden Satz aus. Keine Locks oder Warte-Schleife.
#[derive(Debug, Default)]
struct PositionsMessstelle {
    stand: AtomicU64,
    epoche: AtomicU32,
    geraeteframe: AtomicU64,
    tick: AtomicI64,
    sub_tick: AtomicU32,
    umlauf: AtomicU64,
    durchlauf: AtomicU64,
    kreis_von: AtomicI64,
    /// 0: Hier kreist nichts. Ein Kreis endet nie bei 0.
    kreis_bis: AtomicI64,
    kreis_runde: AtomicU64,
}

impl PositionsMessstelle {
    fn setze(&self, wert: PositionsWert) {
        self.stand.fetch_add(1, Ordering::AcqRel);
        std::sync::atomic::fence(Ordering::Release);
        self.epoche.store(wert.epoche, Ordering::Relaxed);
        self.geraeteframe
            .store(wert.geraeteframe, Ordering::Relaxed);
        self.tick.store(wert.position.tick, Ordering::Relaxed);
        self.sub_tick
            .store(wert.position.sub_tick, Ordering::Relaxed);
        self.umlauf.store(wert.umlauf, Ordering::Relaxed);
        self.durchlauf.store(wert.durchlauf, Ordering::Relaxed);
        let (von, bis, runde) = wert
            .kreis
            .map_or((0, 0, 0), |k| (k.von_tick, k.bis_tick, k.runde));
        self.kreis_von.store(von, Ordering::Relaxed);
        self.kreis_bis.store(bis, Ordering::Relaxed);
        self.kreis_runde.store(runde, Ordering::Relaxed);
        self.stand.fetch_add(1, Ordering::Release);
    }

    fn lies(&self) -> Option<PositionsWert> {
        for _ in 0..3 {
            let vorher = self.stand.load(Ordering::Acquire);
            if vorher == 0 || vorher & 1 != 0 {
                continue;
            }
            let wert = PositionsWert {
                epoche: self.epoche.load(Ordering::Relaxed),
                geraeteframe: self.geraeteframe.load(Ordering::Relaxed),
                position: MusicalTime {
                    tick: self.tick.load(Ordering::Relaxed),
                    sub_tick: self.sub_tick.load(Ordering::Relaxed),
                },
                umlauf: self.umlauf.load(Ordering::Relaxed),
                durchlauf: self.durchlauf.load(Ordering::Relaxed),
                kreis: match self.kreis_bis.load(Ordering::Relaxed) {
                    0 => None,
                    bis_tick => Some(Kreisstand {
                        von_tick: self.kreis_von.load(Ordering::Relaxed),
                        bis_tick,
                        runde: self.kreis_runde.load(Ordering::Relaxed),
                    }),
                },
            };
            std::sync::atomic::fence(Ordering::Acquire);
            if self.stand.load(Ordering::Relaxed) == vorher {
                return (wert.epoche != 0).then_some(wert);
            }
        }
        None
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct EreignisStandbild {
    pub stream_epoche: u64,
    pub geraeteframe: u64,
    pub plan_unterlaeufe: u64,
    pub spaete_ereignisse: u64,
    pub rueckgabe_parkierungen: u64,
    pub planungsfehler: u64,
    pub vorgefuellte_pakete: u64,
    pub dienst_beendet: bool,
    /// Decks 0..15, danach global. None bei Halt, Vorlauf, Fehler oder Rennen.
    pub positionen: [Option<EreignisPosition>; ZEITLINIEN],
}

impl EreignisStand {
    fn neu(stream_epoche: u64) -> Self {
        Self {
            stream_epoche,
            geraeteframe: AtomicU64::new(0),
            plan_unterlaeufe: AtomicU64::new(0),
            spaete_ereignisse: AtomicU64::new(0),
            rueckgabe_parkierungen: AtomicU64::new(0),
            planungsfehler: AtomicU64::new(0),
            vorgefuellte_pakete: AtomicU64::new(0),
            dienst_beendet: AtomicBool::new(false),
            planstatus: std::array::from_fn(|_| Arc::new(AtomicU64::new(PLANSTATUS_INAKTIV))),
            callback_positionen: std::array::from_fn(|_| PositionsMessstelle::default()),
            start_bindungen: std::array::from_fn(|_| PositionsMessstelle::default()),
            positionen: std::array::from_fn(|_| PositionsMessstelle::default()),
            wartende: std::array::from_fn(|_| Wartestelle::default()),
        }
    }

    /// Gezaehlt ab dem Block, den der Callback zuletzt begonnen hat.
    pub(crate) fn wartender(&self, adresse: u8) -> Option<(u64, f64)> {
        self.wartende[adress_index(adresse)?].lies()
    }

    pub fn standbild(&self) -> EreignisStandbild {
        EreignisStandbild {
            stream_epoche: self.stream_epoche,
            geraeteframe: self.geraeteframe.load(Ordering::Acquire),
            plan_unterlaeufe: self.plan_unterlaeufe.load(Ordering::Relaxed),
            spaete_ereignisse: self.spaete_ereignisse.load(Ordering::Relaxed),
            rueckgabe_parkierungen: self.rueckgabe_parkierungen.load(Ordering::Relaxed),
            planungsfehler: self.planungsfehler.load(Ordering::Relaxed),
            vorgefuellte_pakete: self.vorgefuellte_pakete.load(Ordering::Relaxed),
            dienst_beendet: self.dienst_beendet.load(Ordering::Acquire),
            positionen: std::array::from_fn(|index| self.position(index)),
        }
    }

    /// Spielt gerade irgendeine Zeitlinie?
    pub(crate) fn spielt(&self) -> bool {
        self.planstatus
            .iter()
            .any(|s| planstatus_ist_aktiv(s.load(Ordering::Acquire)))
    }

    /// Nur im Testbau: Ob der Dienst an dieser Adresse eine Zeitlinie hält — im Vorlauf oder veröffentlicht, auch
    /// eine gesperrte. Das Standbild zeigt das nicht (eine gesperrte Zeitlinie hat keine Position).
    #[cfg(test)]
    pub(crate) fn plant(&self, adresse: u8) -> bool {
        adress_index(adresse).is_some_and(|index| {
            self.planstatus[index].load(Ordering::Acquire) != PLANSTATUS_INAKTIV
        })
    }

    /// Die bestätigte Stelle einer Zeitlinie: 0 bis 15 die der Decks, 16 die globale. `None` bei Halt und Vorlauf — und
    /// wenn der Callback sie eben schreibt; dann hilft ein zweiter Blick.
    pub(crate) fn position(&self, index: usize) -> Option<EreignisPosition> {
        if self.dienst_beendet.load(Ordering::Acquire) {
            return None;
        }
        let status = self.planstatus[index].load(Ordering::Acquire);
        if !planstatus_ist_aktiv(status) {
            return None;
        }
        let wert = self.positionen[index].lies()?;
        let callback = self.callback_positionen[index].lies()?;
        if wert.epoche != planstatus_epoche(status)
            || callback.epoche != wert.epoche
            || callback.geraeteframe < wert.geraeteframe
            || self.planstatus[index].load(Ordering::Acquire) != status
        {
            return None;
        }
        Some(EreignisPosition {
            adresse: index_adresse(index),
            stream_epoche: self.stream_epoche,
            zeitlinien_epoche: wert.epoche,
            geraeteframe: wert.geraeteframe,
            position: wert.position,
            umlauf: wert.umlauf,
            durchlauf: wert.durchlauf,
            kreis: wert.kreis,
        })
    }
}

static NAECHSTE_STREAM_EPOCHE: AtomicU64 = AtomicU64::new(1);

/// Ab wo die gemeldete Stelle gerechnet wird. Der Planer ist dem Ohr bis zu 85 ms voraus: Jeder Sprung im Kreis, jeder
/// neue Kreis und jeder Tausch mit anderer Uhr hinterlaesst darum einen Anker, und gemeldet wird nach dem letzten, den der
/// Callback erreicht hat.
#[derive(Debug, Clone, Copy)]
struct Anker {
    /// Der Planframe, ab dem er gilt.
    ab: u64,
    /// Wo der Plan dort steht; `None`, wenn er nicht spielt.
    projektframe: Option<u64>,
    /// Der Durchlauf dort.
    durchlauf: u32,
    umlauf: u64,
    kreis: Option<Kreisstand>,
}

struct AktivePlanung {
    planner: BlockPlanner,
    routing: EreignisRouting,
    /// Der Auftrag, der diesen Planer installiert oder zuletzt nahtlos getauscht hat.
    auftrag: u64,
    epoche: u32,
    naechster_frame: u64,
    beginn: u64,
    /// Nie leer; so lang wie der Vorlauf Spruenge fasst, also fast immer einer.
    anker: VecDeque<Anker>,
    vorbereitet: usize,
    veroeffentlicht: bool,
    antwort: Option<mpsc::SyncSender<Result<u32, EreignisFehler>>>,
    /// Der Plan, der diesen an der naechsten Taktgrenze abloest. Faellt die Planung, faellt er mit.
    wartend: Option<Box<Wartender>>,
    /// Abgeloeste Plaene, deren Grenze der Callback noch nicht erreicht hat. Fast immer leer, sonst fuer hoechstens
    /// einen Vorlauf (85 ms) einer.
    vorgaenger: Vec<Vorgaenger>,
    /// Die Kennung, unter der `planner` gewartet hat.
    eingesetzt: u64,
}

type Wechselmelder = tokio::sync::oneshot::Sender<()>;

/// Ein Plan, der auf die Taktgrenze des klingenden wartet. Er liegt auf dem Planungsfaden; der Callback weiss
/// nichts von ihm.
struct Wartender {
    planner: BlockPlanner,
    routing: EreignisRouting,
    /// Diese Nummer tragen die Pakete ab der Grenze.
    auftrag: u64,
    /// Woran die Steuerseite ihn wiedererkennt. Eine Neuplanung im Warten behaelt sie.
    kennung: u64,
    takte: u8,
    ende: Wechselmelder,
}

/// Der abgeloeste Plan, bis der Callback die Grenze erreicht.
struct Vorgaenger {
    planner: BlockPlanner,
    anker: VecDeque<Anker>,
    bis: u64,
    /// Die Kennung seines Nachfolgers.
    kennung: u64,
    /// Meldet, dass der Nachfolger klingt.
    ende: Option<Wechselmelder>,
}

impl AktivePlanung {
    /// Wie lang das naechste Paket wird: so lang wie immer, aber nie ueber die Grenze eines Wartenden und nie ueber die
    /// Naht eines Kreises hinaus. Steht der Cursor auf der Grenze, setzt der Wartende hier ein, und das Paket ist sein
    /// erstes - darum fragt `fuelle` zuerst hier und liest danach Planer, Routing und Auftrag.
    fn naechste_laenge(&mut self, stand: &EreignisStand) -> u32 {
        let mut frames = u64::from(PLAN_FRAMES);
        if let Some(wartend) = self.wartend.as_ref() {
            match self.planner.naechste_grenze(wartend.takte) {
                Ok(grenze) if grenze.frames == 0 => {
                    self.setze_ein(grenze, stand);
                    return PLAN_FRAMES;
                }
                Ok(grenze) => frames = frames.min(grenze.frames),
                Err(_) => {
                    // Die Grenze laesst sich nicht ausdruecken: Der klingende laeuft weiter, der Wartende faellt.
                    stand.planungsfehler.fetch_add(1, Ordering::Relaxed);
                    self.wartend = None;
                }
            }
        }
        frames.min(self.bis_zur_naht(stand)) as u32
    }

    /// Wie viele Frames der Kreis bis zu seinem Sprung noch laeuft. Muss er schon am Cursor springen, tut er es hier.
    fn bis_zur_naht(&mut self, stand: &EreignisStand) -> u64 {
        let naht = self.planner.springe_am_cursor().and_then(|gesprungen| {
            if gesprungen {
                self.verankere();
            }
            self.planner.naechster_sprung()
        });
        match naht {
            Ok(naht) => naht.map_or(u64::MAX, |naht| naht.frames),
            Err(_) => {
                // Die Naht laesst sich nicht ausdruecken: Das Stueck laeuft ohne Kreis weiter.
                stand.planungsfehler.fetch_add(1, Ordering::Relaxed);
                let _ = self.planner.setze_kreis(None);
                self.verankere();
                u64::MAX
            }
        }
    }

    /// Haelt fest, wo der Planer am Cursor steht. Steht dort schon ein Anker, ersetzt er ihn: So bleibt die Schlange kurz,
    /// auch wenn viele Auftraege zwischen zwei Paketen kommen.
    fn verankere(&mut self) {
        let durchlauf = self.planner.durchlauf();
        let umlauf = self.anker.back().map_or(0, |a| {
            a.umlauf + u64::from(durchlauf.wrapping_sub(a.durchlauf))
        });
        if self
            .anker
            .back()
            .is_some_and(|a| a.ab == self.naechster_frame)
        {
            self.anker.pop_back();
        }
        self.anker.push_back(Anker {
            ab: self.naechster_frame,
            projektframe: self.planner.position_anchor_frame(),
            durchlauf,
            umlauf,
            kreis: self.planner.kreisstand(),
        });
    }

    /// Der Wartende loest den klingenden Plan am Cursor ab. Der alte bleibt als [`Vorgaenger`], bis er verklungen ist.
    fn setze_ein(&mut self, grenze: Taktgrenze, stand: &EreignisStand) {
        let Some(wartend) = self.wartend.take() else {
            return;
        };
        let Wartender {
            mut planner,
            routing,
            auftrag,
            kennung,
            takte: _,
            ende,
        } = *wartend;
        if planner
            .uebernimm_an_grenze(&mut self.planner, grenze)
            .is_err()
        {
            stand.planungsfehler.fetch_add(1, Ordering::Relaxed);
            return;
        }
        self.vorgaenger.push(Vorgaenger {
            planner: std::mem::replace(&mut self.planner, planner),
            anker: std::mem::take(&mut self.anker),
            bis: self.naechster_frame,
            kennung,
            ende: Some(ende),
        });
        self.routing = routing;
        self.auftrag = auftrag;
        self.eingesetzt = kennung;
        // Ein anderes Muster zaehlt seine Runden ab seiner Eins.
        self.verankere();
    }

    /// Wer noch wartet und wie viele Takte bis zu seiner Grenze klingen, gerechnet ab `callback_frame`.
    fn wartet_noch(&self, callback_frame: u64, versatz: u64) -> Option<(u64, f64)> {
        let (kennung, grenze, takt) = match self.wartend.as_ref() {
            Some(wartend) => {
                let grenze = self.planner.naechste_grenze(wartend.takte).ok()?;
                (
                    wartend.kennung,
                    self.naechster_frame.saturating_add(grenze.frames),
                    self.planner.takt_frames()?,
                )
            }
            None => {
                // Eingesetzt, aber noch nicht zu hoeren: Fuer den, der zuhoert, wartet er weiter.
                let vorgaenger = self.vorgaenger.last()?;
                (
                    vorgaenger.kennung,
                    vorgaenger.bis,
                    vorgaenger.planner.takt_frames()?,
                )
            }
        };
        let rest = grenze
            .saturating_add(versatz)
            .saturating_sub(callback_frame);
        Some((kennung, rest as f64 / takt))
    }
}

struct SteuerZeitlinie {
    adresse: u8,
    bereit: Producer<PlanPaket>,
    ruecklauf: Consumer<PlanPaket>,
    parkplatz: Consumer<PlanPaket>,
    frei: Vec<PlanPaket>,
    planstatus: Arc<AtomicU64>,
    aktiv_ab: Arc<AtomicU64>,
    naechste_epoche: u32,
    letzter_auftrag: u64,
    aktiv: Option<AktivePlanung>,
}

impl SteuerZeitlinie {
    fn sammle(&mut self) -> bool {
        let mut fortschritt = false;
        while let Ok(paket) = self.ruecklauf.pop() {
            self.frei.push(paket);
            fortschritt = true;
        }
        while let Ok(paket) = self.parkplatz.pop() {
            self.frei.push(paket);
            fortschritt = true;
        }
        fortschritt
    }

    fn deaktiviere(&mut self) {
        self.planstatus.store(PLANSTATUS_INAKTIV, Ordering::Release);
        self.aktiv_ab.store(u64::MAX, Ordering::Release);
        if let Some(mut alt) = self.aktiv.take()
            && let Some(antwort) = alt.antwort.take()
        {
            let _ = antwort.send(Err(EreignisFehler::DienstBeendet));
        }
    }

    fn installiere(
        &mut self,
        planner: BlockPlanner,
        routing: EreignisRouting,
        start_frame: u64,
        antwort: mpsc::SyncSender<Result<u32, EreignisFehler>>,
    ) {
        self.deaktiviere();
        self.naechste_epoche = self.naechste_epoche.wrapping_add(1).max(1);
        // Vor dem ersten Push sichtbar machen, welche noch nicht
        // veroeffentlichte Epoche der Callback unangetastet lassen muss.
        self.planstatus.store(
            planstatus_vorfuellen(self.naechste_epoche),
            Ordering::Release,
        );
        let mut aktiv = AktivePlanung {
            planner,
            routing,
            auftrag: 0,
            epoche: self.naechste_epoche,
            naechster_frame: start_frame,
            beginn: start_frame,
            anker: VecDeque::new(),
            vorbereitet: 0,
            veroeffentlicht: false,
            antwort: Some(antwort),
            wartend: None,
            vorgaenger: Vec::new(),
            eingesetzt: 0,
        };
        aktiv.verankere();
        self.aktiv = Some(aktiv);
    }

    /// Laesst Takte der Folge kreisen, die hier laeuft, oder sie weiterlaufen. Greift am Planungscursor, also nach
    /// hoechstens einem Vorlauf.
    fn setze_kreis(&mut self, bereich: Option<(i64, i64)>) -> Result<(), EreignisFehler> {
        let Some(aktiv) = self.aktiv.as_mut().filter(|a| a.planner.spielt()) else {
            return match bereich {
                Some(_) => Err(EreignisFehler::Kreis("Hier läuft gerade nichts".into())),
                None => Ok(()),
            };
        };
        match aktiv.planner.setze_kreis(bereich) {
            Ok(neu) => {
                if neu {
                    aktiv.verankere();
                }
                Ok(())
            }
            Err(fehler) => Err(EreignisFehler::Kreis(fehler.to_string())),
        }
    }

    /// Ob der Callback die Epoche dieser Zeitlinie zuletzt wirklich gespielt hat (siehe [`Self::uebernimm_nahtlos`]).
    fn klingt(&self, stand: &EreignisStand) -> bool {
        let (Some(index), Some(aktiv)) = (adress_index(self.adresse), self.aktiv.as_ref()) else {
            return false;
        };
        aktiv.veroeffentlicht
            && aktiv.planner.spielt()
            && stand.callback_positionen[index]
                .lies()
                .is_some_and(|callback| callback.epoche == aktiv.epoche)
    }

    /// Ein Auftrag fuer eine Taktgrenze: hinstellen oder im Warten neu planen ([`Warteart`]).
    fn nimm_warteauftrag(
        &mut self,
        planner: BlockPlanner,
        routing: EreignisRouting,
        auftrag: u64,
        art: Warteart,
        stand: &EreignisStand,
    ) -> Warteantwort {
        let klingt = self.klingt(stand) && planner.spielt();
        let wartet = self
            .aktiv
            .as_ref()
            .and_then(|aktiv| aktiv.wartend.as_ref())
            .map(|wartend| wartend.kennung);
        match art {
            Warteart::Neu {
                kennung,
                takte,
                ende,
            } => {
                let Some(aktiv) = self.aktiv.as_mut().filter(|_| klingt) else {
                    return Warteantwort::KeinLauf(Box::new((planner, routing)));
                };
                // Wer hier schon wartete, faellt: Ein neuer Auftrag ersetzt ihn.
                aktiv.wartend = Some(Box::new(Wartender {
                    planner,
                    routing,
                    auftrag,
                    kennung,
                    takte,
                    ende,
                }));
                self.wartet_antwort(stand)
            }
            Warteart::Klingend { wartet: gemeint } => {
                if !klingt || wartet != Some(gemeint) {
                    return Warteantwort::Vorbei;
                }
                self.tausche_im_warten(planner, routing, auftrag, stand)
            }
            Warteart::Wartend { wartet: gemeint } => {
                if wartet == Some(gemeint)
                    && planner.spielt()
                    && let Some(wartend) = self.aktiv.as_mut().and_then(|a| a.wartend.as_mut())
                {
                    wartend.planner = planner;
                    wartend.routing = routing;
                    wartend.auftrag = auftrag;
                    return self.wartet_antwort(stand);
                }
                if klingt && self.aktiv.as_ref().is_some_and(|a| a.eingesetzt == gemeint) {
                    return self.tausche_im_warten(planner, routing, auftrag, stand);
                }
                Warteantwort::Vorbei
            }
        }
    }

    /// Der nahtlose Tausch des klingenden Plans, der einen Wartenden stehen laesst.
    fn tausche_im_warten(
        &mut self,
        planner: BlockPlanner,
        routing: EreignisRouting,
        auftrag: u64,
        stand: &EreignisStand,
    ) -> Warteantwort {
        match self.uebernimm_nahtlos(planner, routing, stand) {
            Ok(epoche) => {
                if let Some(aktiv) = self.aktiv.as_mut() {
                    aktiv.auftrag = auftrag;
                }
                Warteantwort::Sofort { epoche }
            }
            Err(_) => Warteantwort::Vorbei,
        }
    }

    fn wartet_antwort(&self, stand: &EreignisStand) -> Warteantwort {
        match (self.aktiv.as_ref(), self.rest_im_callback(stand)) {
            (Some(aktiv), Some((_, rest_takte))) => Warteantwort::Wartet {
                epoche: aktiv.epoche,
                rest_takte,
            },
            _ => Warteantwort::Vorbei,
        }
    }

    /// Der Rest bis zur Grenze ab dem letzten Block des Callbacks.
    fn rest_im_callback(&self, stand: &EreignisStand) -> Option<(u64, f64)> {
        let index = adress_index(self.adresse)?;
        let aktiv = self.aktiv.as_ref().filter(|a| a.veroeffentlicht)?;
        if aktiv.wartend.is_none() && aktiv.vorgaenger.is_empty() {
            return None;
        }
        let callback = stand.callback_positionen[index]
            .lies()
            .filter(|c| c.epoche == aktiv.epoche)
            .map_or_else(
                || stand.geraeteframe.load(Ordering::Acquire),
                |c| c.geraeteframe,
            );
        aktiv.wartet_noch(callback, versatz_von(stand, index, aktiv.epoche))
    }

    /// Schreibt den Wartenden in den Stand. Vergleicht erst: Ohne Wartenden bleibt es ein Lesezugriff je Durchgang.
    fn melde_wartenden(&self, stand: &EreignisStand) {
        let Some(index) = adress_index(self.adresse) else {
            return;
        };
        let jetzt = self.rest_im_callback(stand);
        if jetzt.is_some() || stand.wartende[index].lies().is_some() {
            stand.wartende[index].setze(jetzt);
        }
    }

    /// Der nahtlose Plantausch: Der Nachfolger setzt den Lauf des Plans dieser
    /// Adresse fort, statt ihn zu ersetzen.
    ///
    /// Laeuft auf dem Planungsthread. Der Callback bekommt davon nichts mit ausser
    /// anderen Ereignissen: dieselbe Epoche, derselbe Ring, die Pakete des Nachfolgers
    /// schliessen Frame an Frame an die des Vorgaengers an (`naechster_frame`).
    // Der grosse Err ist der Planer selbst, der an seinen Besitzer
    // zurueckgeht - kein Fehlerwert, den jemand durch viele Ebenen reicht.
    #[allow(clippy::result_large_err)]
    fn uebernimm_nahtlos(
        &mut self,
        mut planner: BlockPlanner,
        routing: EreignisRouting,
        stand: &EreignisStand,
    ) -> Result<u32, BlockPlanner> {
        let Some(index) = adress_index(self.adresse) else {
            return Err(planner);
        };
        let Some(aktiv) = self.aktiv.as_mut() else {
            return Err(planner);
        };
        // Spielt der Callback diese Epoche wirklich? Veroeffentlicht heisst nur: Der
        // Vorlauf steht.
        let klingt = stand.callback_positionen[index]
            .lies()
            .is_some_and(|callback| callback.epoche == aktiv.epoche);
        if !aktiv.veroeffentlicht || !klingt || !aktiv.planner.spielt() || !planner.spielt() {
            return Err(planner);
        }
        let kreis = aktiv.planner.kreisstand();
        let Ok(gleiche_uhr) = planner.uebernimm_lauf(&mut aktiv.planner) else {
            return Err(planner);
        };
        // Freigaben am Uebergabepunkt. Sie bekommt die Bindung des Vorgaengers; mehr bewegt diese Route nie.
        let mut routing = routing;
        for freigabe in planner.tausch_freigaben() {
            if routing
                .automationsziel(freigabe.parameter, freigabe.ziel)
                .is_none()
                && let Some(ziel) = aktiv
                    .routing
                    .automationsziel(freigabe.parameter_alt, freigabe.ziel_alt)
                && let Ok(mit) = routing.binde_parameter_an(freigabe.parameter, freigabe.ziel, ziel)
            {
                routing = mit;
            }
        }
        // Der Vorgaenger faellt am Ende dieser Zeile - auf dem Planungsthread.
        aktiv.planner = planner;
        aktiv.routing = routing;
        if !gleiche_uhr {
            // Tempo, Musterlaenge oder Muster sind andere: Die Positionsmeldung
            // rechnet ab dem Uebergabepunkt neu. Bis der Callback ihn
            // erreicht, bleibt der letzte Stand des Vorgaengers stehen.
            aktiv.anker.clear();
        }
        if !gleiche_uhr || aktiv.planner.kreisstand() != kreis {
            aktiv.verankere();
        }
        Ok(aktiv.epoche)
    }

    fn fuelle(&mut self, stream_epoche: u64, stand: &EreignisStand) -> bool {
        let mut fortschritt = self.sammle();
        loop {
            if self.bereit.slots() == 0 || self.frei.is_empty() || self.aktiv.is_none() {
                break;
            }
            let mut paket = self.frei.pop().expect("freie Nutzlast wurde geprueft");
            let aktiv = self.aktiv.as_mut().expect("aktive Planung wurde geprueft");
            // Zuerst die Taktgrenze: Hier kann der Plan wechseln, dessen Felder darunter gelesen werden.
            let mut laenge = aktiv.naechste_laenge(stand);
            paket.stream_epoche = stream_epoche;
            paket.zeitlinien_epoche = aktiv.epoche;
            paket.adresse = self.adresse;
            paket.auftrag = aktiv.auftrag;
            paket.kanaele = aktiv.routing.kanaele();
            paket.routing = aktiv.routing;
            let geplant = loop {
                match aktiv
                    .planner
                    .plan_block(aktiv.naechster_frame, laenge, &mut paket.payload)
                {
                    // An der Naht eines Kreises kommt viel zusammen: lieber ein kurzes Paket als keins.
                    Err(PlanningError::CapacityExceeded { .. })
                        if aktiv.planner.entlaste(&mut laenge) => {}
                    geplant => break geplant,
                }
            };
            let gesprungen = match geplant {
                Ok(bericht) => bericht.gesprungen,
                Err(fehler) => {
                    self.frei.push(paket);
                    stand.planungsfehler.fetch_add(1, Ordering::Relaxed);
                    self.planstatus.store(PLANSTATUS_INAKTIV, Ordering::Release);
                    self.aktiv_ab.store(u64::MAX, Ordering::Release);
                    if let Some(antwort) = aktiv.antwort.take() {
                        let _ = antwort.send(Err(fehler.into()));
                    }
                    self.aktiv = None;
                    break;
                }
            };
            match self.bereit.push(paket) {
                Ok(()) => {
                    // Erst der gebundene Push zaehlt zum Vorlauf. So kann
                    // weder ein voller Ring noch ein spaeterer Sonderfall
                    // eine Epoche mit weniger als drei Paketen freigeben.
                    aktiv.naechster_frame = aktiv.naechster_frame.saturating_add(u64::from(laenge));
                    if gesprungen {
                        aktiv.verankere();
                    }
                    aktiv.vorbereitet += 1;
                    fortschritt = true;
                    stand.vorgefuellte_pakete.fetch_add(1, Ordering::Relaxed);
                }
                Err(PushError::Full(paket)) => {
                    self.frei.push(paket);
                    break;
                }
            }
            if !aktiv.veroeffentlicht && aktiv.vorbereitet >= MINDEST_VORLAUF {
                self.aktiv_ab.store(aktiv.beginn, Ordering::Release);
                self.planstatus
                    .store(planstatus_aktiv(aktiv.epoche), Ordering::Release);
                aktiv.veroeffentlicht = true;
                if let Some(antwort) = aktiv.antwort.take() {
                    let _ = antwort.send(Ok(aktiv.epoche));
                }
            }
        }
        fortschritt
    }

    fn melde_position(&mut self, stand: &EreignisStand) {
        let Some(aktiv) = self.aktiv.as_mut().filter(|aktiv| aktiv.veroeffentlicht) else {
            return;
        };
        let Some(index) = adress_index(self.adresse) else {
            return;
        };
        let Some(callback) = stand.callback_positionen[index].lies() else {
            return;
        };
        if callback.epoche != aktiv.epoche {
            return;
        }
        let versatz = versatz_von(stand, index, aktiv.epoche);
        // Taktgrenzen, die der Callback erreicht hat: Ab hier klingt der Nachfolger, und die Steuerseite erfaehrt
        // es.
        while aktiv
            .vorgaenger
            .first()
            .is_some_and(|v| callback.geraeteframe >= v.bis.saturating_add(versatz))
        {
            if let Some(ende) = aktiv.vorgaenger.remove(0).ende {
                let _ = ende.send(());
            }
        }
        let (planner, schlange) = match aktiv.vorgaenger.first_mut() {
            Some(v) => (&v.planner, &mut v.anker),
            None => (&aktiv.planner, &mut aktiv.anker),
        };
        // Was der Callback hinter sich hat, faellt; der letzte erreichte Anker gilt.
        while schlange
            .get(1)
            .is_some_and(|a| callback.geraeteframe >= a.ab.saturating_add(versatz))
        {
            schlange.pop_front();
        }
        let Some(&anker) = schlange.front() else {
            return;
        };
        let Some(projektframe) = anker.projektframe else {
            return;
        };
        let anfang = anker.ab.saturating_add(versatz);
        if callback.geraeteframe < anfang {
            return;
        }
        if stand.positionen[index].lies().is_some_and(|alt| {
            alt.epoche == callback.epoche && alt.geraeteframe == callback.geraeteframe
        }) {
            return;
        }
        let Ok((position, umlauf)) =
            planner.position_after_frames(projektframe, callback.geraeteframe - anfang)
        else {
            stand.positionen[index].setze(PositionsWert {
                epoche: 0,
                ..callback
            });
            return;
        };
        stand.positionen[index].setze(PositionsWert {
            position,
            umlauf: anker.umlauf + umlauf,
            durchlauf: u64::from(anker.durchlauf) + umlauf,
            kreis: anker.kreis,
            ..callback
        });
    }
}

struct AudioZeitlinie {
    adresse: u8,
    bereit: Consumer<PlanPaket>,
    ruecklauf: Producer<PlanPaket>,
    park_ring: Producer<PlanPaket>,
    planstatus: Arc<AtomicU64>,
    aktiv_ab: Arc<AtomicU64>,
    aktuell: Option<PlanPaket>,
    ereignis_index: usize,
    parkplatz: Option<PlanPaket>,
    letzte_aktive_epoche: u32,
    block_status: u64,
    unterlauf_in_diesem_block: bool,
}

impl AudioZeitlinie {
    #[inline]
    fn gib_zurueck(&mut self, paket: PlanPaket, stand: &EreignisStand) {
        self.gib_zurueck_inner(paket, stand, true);
    }

    #[inline]
    fn gib_zurueck_inner(
        &mut self,
        paket: PlanPaket,
        stand: &EreignisStand,
        neue_parkierung: bool,
    ) {
        match self.ruecklauf.push(paket) {
            Ok(()) => {}
            Err(PushError::Full(paket)) => match self.park_ring.push(paket) {
                Ok(()) => {
                    if neue_parkierung {
                        stand.rueckgabe_parkierungen.fetch_add(1, Ordering::Relaxed);
                    }
                }
                Err(PushError::Full(paket)) => {
                    // Es wird erst ein weiteres Paket genommen, wenn diese
                    // eine Notablage wieder leer ist. Daher bleibt der Besitz
                    // hier gebunden und kann im naechsten Block zurueck.
                    self.parkplatz = Some(paket);
                    if neue_parkierung {
                        stand.rueckgabe_parkierungen.fetch_add(1, Ordering::Relaxed);
                    }
                }
            },
        }
    }

    #[inline]
    fn leere_parkplatz(&mut self, stand: &EreignisStand) {
        let Some(paket) = self.parkplatz.take() else {
            return;
        };
        // Ein wiederholter Versuch ist keine neue Parkierung und darf die
        // Telemetrie nicht bei jedem Hostblock erneut erhoehen.
        self.gib_zurueck_inner(paket, stand, false);
    }

    fn nimm_naechstes(&mut self, stand: &EreignisStand) -> bool {
        self.leere_parkplatz(stand);
        if self.parkplatz.is_some() || self.aktuell.is_some() {
            return self.aktuell.is_some();
        }
        match self.bereit.pop() {
            Ok(paket) => {
                self.ereignis_index = 0;
                self.aktuell = Some(paket);
                true
            }
            Err(_) => false,
        }
    }

    fn raeume_falsche_pakete(
        &mut self,
        stream_epoche: u64,
        erwartete_epoche: u32,
        stand: &EreignisStand,
    ) {
        #[cfg(test)]
        if super::blockprobe::alt(super::blockprobe::ALT_PAKETKOPIE)
            && let Some(paket) = self.aktuell.take()
        {
            super::blockprobe::trage_ein(|a| a.paketkopien += 1);
            self.aktuell = Some(std::hint::black_box(paket));
        }
        loop {
            // Erst ansehen, dann bewegen: `wende_frame` fragt je Frame, und ein Paket traegt sein Routing von
            // rund 3 KiB bei sich.
            //
            // Bei Epoche 0 kann der Steuerthread schon Vorlauf fuellen.
            if self.aktuell.as_ref().is_some_and(|paket| {
                erwartete_epoche != 0
                    && paket.stream_epoche == stream_epoche
                    && paket.adresse == self.adresse
                    && (paket.zeitlinien_epoche == erwartete_epoche
                        || epoche_ist_neuer(paket.zeitlinien_epoche, erwartete_epoche))
            }) {
                return;
            }
            if let Some(paket) = self.aktuell.take() {
                self.gib_zurueck(paket, stand);
                if self.parkplatz.is_some() {
                    return;
                }
            }
            if !self.nimm_naechstes(stand) {
                return;
            }
        }
    }

    fn melde_unterlauf(&mut self, stand: &EreignisStand) {
        if !self.unterlauf_in_diesem_block {
            stand.plan_unterlaeufe.fetch_add(1, Ordering::Relaxed);
            self.unterlauf_in_diesem_block = true;
        }
    }

    fn bereite_block(
        &mut self,
        stream_epoche: u64,
        block_start: u64,
        block_ende: u64,
        status: u64,
        stand: &EreignisStand,
    ) -> bool {
        self.unterlauf_in_diesem_block = false;
        if planstatus_ist_vorfuellen(status) {
            // Ein Callback zwischen den Vorlauf-Pushes darf die neue Epoche
            // weder verbrauchen noch als veraltet zurueckschicken. Alte Pakete
            // werden jedoch zurueckgegeben, damit ein voller e1-Ring den
            // Vorlauf von e2 nicht blockiert.
            self.raeume_falsche_pakete(stream_epoche, planstatus_epoche(status), stand);
            return false;
        }
        if !planstatus_ist_aktiv(status) {
            // Nur bereits gebundener Besitz wird zurueckgegeben. Der Ready-
            // Ring bleibt unangetastet, falls direkt nach diesem Snapshot eine
            // neue Vorfuellepoche begonnen hat.
            if let Some(paket) = self.aktuell.take() {
                self.gib_zurueck(paket, stand);
            }
            return false;
        }
        let erwartete_epoche = planstatus_epoche(status);
        self.raeume_falsche_pakete(stream_epoche, erwartete_epoche, stand);
        let erwartet_ab = self.aktiv_ab.load(Ordering::Acquire);
        // Die Deckungsmarke: Bis zu diesem Frame ist das Fenster dieses Hostblocks lueckenlos mit Plan belegt.
        // Vor dem Planbeginn wird nichts erwartet; jedes Paket, das die Schleife ansieht, schiebt die Marke an
        // sein Ende.
        let mut gedeckt_bis = block_start.max(erwartet_ab);
        loop {
            self.raeume_falsche_pakete(stream_epoche, erwartete_epoche, stand);
            if self.aktuell.is_none() && !self.nimm_naechstes(stand) {
                if block_ende > gedeckt_bis {
                    self.melde_unterlauf(stand);
                }
                return false;
            }
            let Some(paket) = self.aktuell.as_ref() else {
                return false;
            };
            if paket.zeitlinien_epoche != erwartete_epoche {
                // Paket einer nach dem Snapshot begonnenen Epoche.
                return false;
            }
            let paket_start = paket.payload.device_start_frame();
            let paket_ende = paket_start.saturating_add(u64::from(paket.payload.frames()));
            // Beginnt das Paket hinter der Deckungsmarke, fehlt dem Block der Plan dazwischen - gleich, ob das
            // Paket selbst ein Ereignis in den Block traegt.
            let luecke = paket_start > gedeckt_bis;
            gedeckt_bis = gedeckt_bis.max(paket_ende);
            while let Some(event) = paket.payload.events().get(self.ereignis_index) {
                let event_frame = paket_start.saturating_add(u64::from(event.sample_offset));
                if event_frame >= block_start {
                    break;
                }
                self.ereignis_index += 1;
                stand.spaete_ereignisse.fetch_add(1, Ordering::Relaxed);
            }
            let hat_event = paket.payload.events()[self.ereignis_index..]
                .first()
                .is_some_and(|event| {
                    paket_start.saturating_add(u64::from(event.sample_offset)) < block_ende
                });
            if luecke {
                self.melde_unterlauf(stand);
            }
            if hat_event {
                return true;
            }
            // Ein leerer, echt innerhalb des halb offenen Hostfensters endender Chunk kann
            // sofort zurueck; das Folgepaket schliesst an der Deckungsmarke an.
            if paket_ende < block_ende {
                if let Some(paket) = self.aktuell.take() {
                    self.gib_zurueck(paket, stand);
                }
                if self.parkplatz.is_some() {
                    return false;
                }
                continue;
            }
            return false;
        }
    }

    fn wende_frame(
        &mut self,
        stream_epoche: u64,
        frame: u64,
        stand: &EreignisStand,
        anwenden: &mut impl FnMut(u8, u32, CallbackEvent, EreignisZiel),
    ) {
        let erwartete_epoche = planstatus_epoche(self.block_status);
        if !planstatus_ist_aktiv(self.block_status) {
            return;
        }
        loop {
            self.raeume_falsche_pakete(stream_epoche, erwartete_epoche, stand);
            let Some(paket) = self.aktuell.as_ref() else {
                return;
            };
            if paket.zeitlinien_epoche != erwartete_epoche {
                return;
            }
            let start = paket.payload.device_start_frame();
            let ende = start.saturating_add(u64::from(paket.payload.frames()));
            while let Some(&event) = paket.payload.events().get(self.ereignis_index) {
                let event_frame = start.saturating_add(u64::from(event.sample_offset));
                if event_frame > frame {
                    return;
                }
                self.ereignis_index += 1;
                if event_frame < frame {
                    stand.spaete_ereignisse.fetch_add(1, Ordering::Relaxed);
                    continue;
                }
                let automation = match event.data {
                    CallbackData::Automation { parameter, .. }
                    | CallbackData::Fahrt { parameter, .. } => {
                        paket.routing.automationsziel(parameter, event.target)
                    }
                    _ => None,
                };
                anwenden(
                    self.adresse,
                    paket.payload.generation(),
                    event,
                    EreignisZiel {
                        stimme: paket.routing.stimme(event.target),
                        automation,
                        // Der Plan, der dieses Paket gefüllt hat: Danach wählt der Clipspieler die Bank.
                        auftrag: paket.auftrag,
                    },
                );
            }
            if frame < ende {
                return;
            }
            if let Some(paket) = self.aktuell.take() {
                self.gib_zurueck(paket, stand);
            }
            if self.parkplatz.is_some() {
                return;
            }
            if !self.nimm_naechstes(stand) {
                // Das Paket endet in diesem Hostblock (`ende <= frame`), und der Ring hat kein Folgepaket: Ab
                // `ende` fehlt dem Block der Plan. Derselbe Unterlauf, den `bereite_block` in einem Block ohne
                // Ereignis zaehlt - hoechstens einer je Block, ein Vergleich und ein atomarer Zaehler.
                self.melde_unterlauf(stand);
                return;
            }
        }
    }

    fn gib_letzten_besitz_zurueck(&mut self) {
        for paket in [self.aktuell.take(), self.parkplatz.take()]
            .into_iter()
            .flatten()
        {
            match self.ruecklauf.push(paket) {
                Ok(()) => {}
                Err(PushError::Full(paket)) => match self.park_ring.push(paket) {
                    Ok(()) => {}
                    Err(PushError::Full(paket)) => {
                        // Drop laeuft erst nach Ende des Callbackbesitzes auf
                        // dem Audiosteuerthread. Sind beide Rueckwege voll,
                        // darf genau diese Seite den letzten Besitz freigeben;
                        // ein Destruktor darf niemals endlos warten.
                        drop(paket);
                    }
                },
            }
        }
    }
}

impl Drop for AudioZeitlinie {
    fn drop(&mut self) {
        self.gib_letzten_besitz_zurueck();
    }
}

/// Callback-Seite aller 16 Deckzeitlinien plus globaler Arrangementzeitlinie.
pub(crate) struct EreignisEmpfaenger {
    freigegebene_epochen: Option<[u32; ZEITLINIEN]>,
    zeitlinien: Vec<AudioZeitlinie>,
    stand: Arc<EreignisStand>,
    block_start: u64,
    block_frames: u32,
    block_versatz: [u64; ZEITLINIEN],
    ereignis_zeitlinien: [u8; ZEITLINIEN],
    ereignis_anzahl: usize,
    reset_zeitlinien: [u8; ZEITLINIEN],
    reset_anzahl: usize,
    aktive_zeitlinien: [u8; ZEITLINIEN],
    aktive_anzahl: usize,
}

impl EreignisEmpfaenger {
    pub(crate) fn transportkontrolle_einschalten(&mut self) {
        self.freigegebene_epochen = Some([0; ZEITLINIEN]);
    }
    pub(crate) fn transport_sperren(&mut self, adresse: u8) {
        if let Some(index) = adress_index(adresse)
            && let Some(epochen) = self.freigegebene_epochen.as_mut()
        {
            epochen[index] = 0;
            self.stand.callback_positionen[index].setze(PositionsWert {
                epoche: 0,
                geraeteframe: self.block_start,
                position: MusicalTime::ZERO,
                umlauf: 0,
                durchlauf: 0,
                kreis: None,
            });
        }
    }
    pub(crate) fn transport_freigeben(&mut self, adresse: u8, epoche: u32) {
        if let Some(index) = adress_index(adresse)
            && let Some(epochen) = self.freigegebene_epochen.as_mut()
        {
            // Der Klangstapel kann viele 32-Befehl-Blöcke brauchen. Erst hier kennt der
            // Callback seinen wirklichen Freigabeframe.
            if self.stand.planstatus[index].load(Ordering::Acquire) == planstatus_aktiv(epoche)
                && !self.stand.start_bindungen[index]
                    .lies()
                    .is_some_and(|s| s.epoche == epoche)
                && let Some(z) = self.zeitlinien.iter().find(|z| z.adresse == adresse)
            {
                let jetzt = self.stand.geraeteframe.load(Ordering::Acquire);
                let geplant = z.aktiv_ab.load(Ordering::Acquire);
                self.stand.start_bindungen[index].setze(PositionsWert {
                    epoche,
                    geraeteframe: jetzt.saturating_sub(geplant),
                    position: MusicalTime::ZERO,
                    umlauf: 0,
                    durchlauf: 0,
                    kreis: None,
                });
            }
            epochen[index] = epoche;
        }
    }

    /// Der Geräteframe am Anfang des laufenden Blocks (nach [`Self::beginne_block`]).
    #[inline]
    pub(crate) fn block_start(&self) -> u64 {
        self.block_start
    }

    /// Der erste Geräteframe hinter dem laufenden Block: Ab hier gilt, was der Callback am Ende meldet.
    #[inline]
    pub(crate) fn block_ende(&self) -> u64 {
        self.block_start
            .saturating_add(u64::from(self.block_frames))
    }

    pub(crate) fn beginne_block(&mut self, frames: usize) {
        let frames = u32::try_from(frames).unwrap_or(u32::MAX);
        self.block_frames = frames;
        self.block_start = self
            .stand
            .geraeteframe
            .fetch_add(u64::from(frames), Ordering::AcqRel);
        self.ereignis_anzahl = 0;
        self.reset_anzahl = 0;
        self.aktive_anzahl = 0;
        let block_ende = self.block_start.saturating_add(u64::from(frames));
        for (index, zeitlinie) in self.zeitlinien.iter_mut().enumerate() {
            let publiziert = zeitlinie.planstatus.load(Ordering::Acquire);
            // Ein unbekannter aktiver Plan wird wie Vorlauf gehalten, nie gespielt.
            // Die Epoche bindet die Freigabe an genau diesen Aktivierungsauftrag.
            let status = if planstatus_ist_aktiv(publiziert)
                && self.freigegebene_epochen.as_ref().is_some_and(|e| {
                    adress_index(zeitlinie.adresse)
                        .is_none_or(|i| e[i] != planstatus_epoche(publiziert))
                }) {
                planstatus_vorfuellen(planstatus_epoche(publiziert))
            } else {
                publiziert
            };
            // Dieser eine Acquire-Snapshot bindet Vorbereitung und Anwendung
            // fuer den gesamten Hostblock. Eine danach publizierte Epoche
            // kann erst im naechsten Callback erklingen.
            zeitlinie.block_status = status;
            let aktive_epoche = if planstatus_ist_aktiv(status) {
                planstatus_epoche(status)
            } else {
                0
            };
            if let Some(adress_index) = adress_index(zeitlinie.adresse) {
                self.stand.callback_positionen[adress_index].setze(PositionsWert {
                    epoche: aktive_epoche,
                    geraeteframe: self.block_start,
                    position: MusicalTime::ZERO,
                    umlauf: 0,
                    durchlauf: 0,
                    kreis: None,
                });
            }
            if zeitlinie.letzte_aktive_epoche != 0
                && zeitlinie.letzte_aktive_epoche != aktive_epoche
            {
                self.reset_zeitlinien[self.reset_anzahl] = index as u8;
                self.reset_anzahl += 1;
            }
            zeitlinie.letzte_aktive_epoche = aktive_epoche;
            let versatz = adress_index(zeitlinie.adresse)
                .and_then(|i| self.stand.start_bindungen[i].lies())
                .filter(|s| s.epoche == aktive_epoche)
                .map_or(0, |s| s.geraeteframe);
            self.block_versatz[index] = versatz;
            if planstatus_ist_aktiv(status) {
                self.aktive_zeitlinien[self.aktive_anzahl] = index as u8;
                self.aktive_anzahl += 1;
            }
            let hat_payload = zeitlinie.bereite_block(
                self.stand.stream_epoche,
                self.block_start.saturating_sub(versatz),
                block_ende.saturating_sub(versatz),
                status,
                &self.stand,
            );
            if hat_payload {
                self.ereignis_zeitlinien[self.ereignis_anzahl] = index as u8;
                self.ereignis_anzahl += 1;
            }
        }
    }

    #[inline]
    pub(crate) fn hat_ereignisse(&self) -> bool {
        self.reset_anzahl > 0 || self.ereignis_anzahl > 0
    }

    /// Welche Kanaele die Ereignisse dieses Blocks beruehren koennen, ein Bit je Deck: die Adressen der
    /// Deckzeitlinien mit Ereignis oder Reset und jeder Kanal, dessen Fader oder Send ein Paket des Blocks bewegen kann.
    /// Alle anderen Kanaele duerfen stehen und den Blockweg nehmen, obwohl im Block etwas anschlaegt. Einmal je Block
    /// gefragt: hoechstens siebzehn Zeitlinien mit je acht Paketen, nur gelesen.
    pub(crate) fn beruehrte_kanaele(&mut self) -> u16 {
        let deck = |adresse: u8| 1u16.checked_shl(u32::from(adresse)).unwrap_or(0);
        let mut maske = 0u16;
        for &index in &self.reset_zeitlinien[..self.reset_anzahl] {
            maske |= deck(self.zeitlinien[usize::from(index)].adresse);
        }
        let block_ende = self
            .block_start
            .saturating_add(u64::from(self.block_frames));
        for &index in &self.ereignis_zeitlinien[..self.ereignis_anzahl] {
            let index = usize::from(index);
            let ende = block_ende.saturating_sub(self.block_versatz[index]);
            let zeitlinie = &mut self.zeitlinien[index];
            maske |= deck(zeitlinie.adresse);
            let epoche = planstatus_epoche(zeitlinie.block_status);
            let stream_epoche = self.stand.stream_epoche;
            let deckt = |paket: &PlanPaket| {
                paket.stream_epoche == stream_epoche
                    && paket.zeitlinien_epoche == epoche
                    && paket
                        .payload
                        .device_start_frame()
                        .saturating_add(u64::from(paket.payload.frames()))
                        >= ende
            };
            let mut gedeckt = false;
            if let Some(paket) = zeitlinie.aktuell.as_ref() {
                maske |= paket.kanaele;
                gedeckt = deckt(paket);
            }
            // Endet das Paket im Block, wendet der Frameweg auch die folgenden an: ihre Masken gleich mit.
            if !gedeckt {
                let bereit = zeitlinie.bereit.slots();
                if let Ok(folgende) = zeitlinie.bereit.read_chunk(bereit) {
                    let (a, b) = folgende.as_slices();
                    for paket in a.iter().chain(b) {
                        maske |= paket.kanaele;
                        gedeckt |= deckt(paket);
                    }
                }
            }
            if !gedeckt {
                return u16::MAX;
            }
        }
        maske
    }

    /// Ob jede klingende Zeitlinie so viele Pakete vor sich hat, dass der naechste Block nicht ins Leere greift. Hoechstens
    /// siebzehn Blicke in einen Ring.
    #[cfg_attr(not(windows), allow(dead_code))] // nur der eigene Ausgang fragt danach
    pub(crate) fn plan_reicht(&self) -> bool {
        // Ein angebrochenes Paket mehr, als der Block lang ist; ab 192 kHz sind das ueber drei.
        let noetig = (self.block_frames.div_ceil(PLAN_FRAMES) as usize + 1).max(MINDEST_VORLAUF);
        self.aktive_zeitlinien[..self.aktive_anzahl]
            .iter()
            .all(|&i| self.zeitlinien[usize::from(i)].bereit.slots() >= noetig)
    }

    /// Nur Tests: ob der Vorlauf jeder klingenden Zeitlinie mindestens halb gefuellt ist. Eine Probe, die schneller
    /// rendert als die Uhr laeuft, wartet darauf - sonst misst sie die Fremdlast des Rechners.
    #[cfg(test)]
    pub(crate) fn vorlauf_steht(&self) -> bool {
        self.aktive_zeitlinien[..self.aktive_anzahl]
            .iter()
            .all(|&i| self.zeitlinien[usize::from(i)].bereit.slots() >= PAKETE_PRO_ZEITLINIE / 2)
    }

    /// Nur Tests: ein Block, begonnen und Frame fuer Frame angewendet wie im Callback. Nennt jeden Anschlag mit seinem
    /// Geraeteframe und seiner Tonhoehe.
    #[cfg(test)]
    pub(crate) fn hoere_block(&mut self, frames: u32, mut anschlag: impl FnMut(u64, u8)) {
        use crate::projekt::planung::CallbackEventKind::{NoteOn, TriggerOn};
        self.beginne_block(frames as usize);
        let ab = self.block_start;
        for i in 0..frames {
            self.wende_an(i, |_, _, e, _| {
                if let CallbackData::Note { pitch, .. } = e.data
                    && matches!(e.kind, NoteOn | TriggerOn)
                {
                    anschlag(ab + u64::from(i), pitch);
                }
            });
        }
    }

    pub(crate) fn fuer_jede_aktive_adresse(&self, mut f: impl FnMut(u8)) {
        for &index in &self.aktive_zeitlinien[..self.aktive_anzahl] {
            f(self.zeitlinien[usize::from(index)].adresse);
        }
    }

    /// Wo jede klingende Zeitlinie in diesem Block steht: Adresse, Epoche, Frame am Blockanfang und der Anker des
    /// Pakets, das gerade gelesen wird - der Schlag des Laufs an seinem ersten Frame. Er kommt mit den Ereignissen,
    /// nicht vom Plandienst daneben: dieselbe Zahl, die der Render liest. Ohne passendes Paket (Unterlauf) `None`; der
    /// Sequenzer zaehlt dann von seinem letzten Anker weiter.
    pub(crate) fn fuer_jede_lage(&self, mut f: impl FnMut(u8, u32, u64, Option<(f64, u64)>)) {
        for &index in &self.aktive_zeitlinien[..self.aktive_anzahl] {
            let index = usize::from(index);
            let z = &self.zeitlinien[index];
            let epoche = planstatus_epoche(z.block_status);
            let anker = z
                .aktuell
                .as_ref()
                .filter(|p| {
                    p.stream_epoche == self.stand.stream_epoche && p.zeitlinien_epoche == epoche
                })
                .and_then(|p| {
                    let ab = p.payload.device_start_frame();
                    Some((
                        p.payload.lage()?,
                        ab.saturating_add(self.block_versatz[index]),
                    ))
                });
            f(z.adresse, epoche, self.block_start, anker);
        }
    }

    /// Die Epoche, die in diesem Block an `adresse` klingt — aus demselben Snapshot wie die Anwendung
    /// ([`Self::beginne_block`]); 0, wenn dort nichts klingt. Höchstens siebzehn Vergleiche. Der
    /// Auftrag des Pakets, das an der Adresse gerade gelesen wird; 0 ohne.
    pub(crate) fn aktueller_auftrag(&self, adresse: u8) -> u64 {
        self.aktive_zeitlinien[..self.aktive_anzahl]
            .iter()
            .map(|&index| &self.zeitlinien[usize::from(index)])
            .find(|z| z.adresse == adresse)
            .and_then(|z| z.aktuell.as_ref())
            .map_or(0, |paket| paket.auftrag)
    }

    pub(crate) fn aktive_epoche(&self, adresse: u8) -> u32 {
        self.aktive_zeitlinien[..self.aktive_anzahl]
            .iter()
            .map(|&index| &self.zeitlinien[usize::from(index)])
            .find(|z| z.adresse == adresse)
            .map_or(0, |z| planstatus_epoche(z.block_status))
    }

    #[inline]
    pub(crate) fn wende_an(
        &mut self,
        sample_offset: u32,
        mut anwenden: impl FnMut(u8, u32, CallbackEvent, EreignisZiel),
    ) {
        let frame = self.block_start.saturating_add(u64::from(sample_offset));
        let stream_epoche = self.stand.stream_epoche;
        // Ein verlorener oder ersetzter Plan beendet alte Instanzen vor allen
        // regulaeren Ereignissen am Sample 0. Das feste Array besitzt nichts.
        if sample_offset == 0 {
            for &index in &self.reset_zeitlinien[..self.reset_anzahl] {
                let adresse = self.zeitlinien[usize::from(index)].adresse;
                anwenden(
                    adresse,
                    0,
                    CallbackEvent {
                        data: CallbackData::Reset {
                            reason: ResetReason::Stop,
                        },
                        identity: EventIdentity {
                            container: ObjectHandle::UNBOUND,
                            event: ObjectHandle::UNBOUND,
                            occurrence: 0,
                            loop_iteration: 0,
                            sub_index: 0,
                            reserved: 0,
                        },
                        sample_offset: 0,
                        target: ObjectHandle::UNBOUND,
                        kind: crate::projekt::planung::CallbackEventKind::TransportReset,
                        deck_address: adresse,
                        muster: 0,
                    },
                    EreignisZiel {
                        stimme: None,
                        automation: None,
                        auftrag: 0,
                    },
                );
            }
            self.reset_anzahl = 0;
        }
        for &index in &self.ereignis_zeitlinien[..self.ereignis_anzahl] {
            let zeitlinie = &mut self.zeitlinien[usize::from(index)];
            zeitlinie.wende_frame(
                stream_epoche,
                frame.saturating_sub(self.block_versatz[usize::from(index)]),
                &self.stand,
                &mut anwenden,
            );
        }
    }
}

/// Eigener Typ, damit die Variante darunter ihn boxen kann: Planer und Routing
/// zusammen sind rund 350 Byte, die Deaktivierung siebzehn — und im Betrieb traegt
/// der Kanal weit mehr Deaktivierungen. Der Kasten faellt auf dem Steuerthread, nie
/// im Callback.
struct Aktivierung {
    adresse: u8,
    nummer: u64,
    planner: BlockPlanner,
    routing: EreignisRouting,
    antwort: mpsc::SyncSender<Result<u32, EreignisFehler>>,
    /// Der Wunsch nach einem nahtlosen Tausch. Der Planungsthread setzt den Schalter
    /// vor seiner Antwort, wenn er den Lauf uebernommen hat.
    nahtlos: Option<Arc<AtomicBool>>,
}

pub(crate) enum Warteart {
    /// Ein neuer Auftrag: Er wartet auf das naechste Vielfache von `takte` Takten und ersetzt, wer schon wartet.
    Neu {
        kennung: u64,
        takte: u8,
        ende: tokio::sync::oneshot::Sender<()>,
    },
    /// Der klingende Plan mit neuem Inhalt, solange der genannte noch wartet.
    Klingend { wartet: u64 },
    /// Der wartende Plan mit neuem Inhalt. Hat er schon eingesetzt, ist er der klingende und wird nahtlos getauscht.
    Wartend { wartet: u64 },
}

pub(crate) enum Warteantwort {
    /// Er wartet; der klingende laeuft in seiner Epoche weiter.
    Wartet {
        epoche: u32,
        rest_takte: f64,
    },
    /// Er klingt ab dem Uebergabepunkt.
    Sofort {
        epoche: u32,
    },
    Vorbei,
    /// An der Adresse klingt nichts, auf dessen Takt sich warten liesse: Planer und Routing kommen unveraendert zurueck,
    /// und die Auftragsnummer ist nicht verbraucht.
    KeinLauf(Box<(BlockPlanner, EreignisRouting)>),
}

/// Der Inhalt von [`DienstBefehl::Warte`].
struct Warteauftrag {
    adresse: u8,
    nummer: u64,
    planner: BlockPlanner,
    routing: EreignisRouting,
    art: Warteart,
    antwort: mpsc::SyncSender<Result<Warteantwort, EreignisFehler>>,
}

enum DienstBefehl {
    Aktiviere(Box<Aktivierung>),
    /// Ein Auftrag fuer eine Taktgrenze.
    Warte(Box<Warteauftrag>),
    /// Nimmt den Wartenden weg, dessen Kennung unter `vor` liegt; der klingende bleibt. Geht beim Empfang eines neuen
    /// Auftrags hinaus, bevor dessen Uebersetzung beginnt.
    VerwirfWartenden {
        adresse: u8,
        vor: u64,
    },
    /// Laesst die Takte zwischen zwei Ticks der klingenden Folge kreisen; `None` laesst sie weiterlaufen.
    Kreis {
        adresse: u8,
        bereich: Option<(i64, i64)>,
        antwort: mpsc::SyncSender<Result<(), EreignisFehler>>,
    },
    Deaktiviere {
        adresse: u8,
        nummer: u64,
        antwort: mpsc::SyncSender<Result<(), EreignisFehler>>,
    },
    /// Nimmt die vorbereitete, nie freigegebene Zeitlinie des Auftrags `nummer` wieder weg — nur, solange
    /// dieser Auftrag der letzte an der Adresse ist. Anders als `Deaktiviere` traegt der Befehl keine neue
    /// Nummer.
    Verwirf {
        adresse: u8,
        nummer: u64,
        antwort: mpsc::SyncSender<Result<(), EreignisFehler>>,
    },
}

/// Steuerseitiger Griff des automatisch nachfuellenden Planungsdienstes.
pub(crate) struct EreignisDienst {
    befehle: mpsc::Sender<DienstBefehl>,
    stand: Arc<EreignisStand>,
    beenden: Arc<AtomicBool>,
    thread: Option<JoinHandle<()>>,
    thread_ablage: Arc<Mutex<Option<JoinHandle<()>>>>,
    audio_beendet: Arc<AtomicBool>,
}

impl EreignisDienst {
    /// Stellt den Planungsfaden vor alles, was nebenher rechnet, und hinter den Tonfaden. Er liegt 85 ms vor dem Callback. `false`: Das
    /// System verweigert es, dann bleibt es beim gewoehnlichen Rang.
    pub(crate) fn nimm_vorrang(&self) -> bool {
        #[cfg(windows)]
        {
            use std::os::windows::io::AsRawHandle;
            use windows::Win32::Foundation::HANDLE;
            use windows::Win32::System::Threading::{SetThreadPriority, THREAD_PRIORITY_HIGHEST};
            self.thread.as_ref().is_some_and(|faden| {
                // SAFETY: Das Handle gehoert dem Join-Griff und lebt ueber den Aufruf hinaus.
                unsafe { SetThreadPriority(HANDLE(faden.as_raw_handle()), THREAD_PRIORITY_HIGHEST) }
                    .is_ok()
            })
        }
        #[cfg(not(windows))]
        {
            false
        }
    }

    /// Die Kurzform mit einer Routenliste statt eines fertigen Routings.
    ///
    /// `#[cfg(test)]`: Im Betrieb bindet `server/ws.rs` zusaetzlich die
    /// Automationsparameter und baut das [`EreignisRouting`] deshalb selbst
    /// (`schalte_zeitlinie`). Diese Kurzform ohne Parameterbindung ist der
    /// Weg der Tests darunter.
    #[cfg(test)]
    pub(crate) fn aktiviere(
        &self,
        adresse: u8,
        planner: BlockPlanner,
        routen: &[(ObjectHandle, Stimme)],
    ) -> Result<(), EreignisFehler> {
        adress_index(adresse).ok_or(EreignisFehler::Adresse(adresse))?;
        let routing = EreignisRouting::neu(routen)?;
        self.aktiviere_mit_routing(adresse, planner, routing, 0)
            .map(|_| ())
    }

    pub(crate) fn aktiviere_mit_routing(
        &self,
        adresse: u8,
        planner: BlockPlanner,
        routing: EreignisRouting,
        nummer: u64,
    ) -> Result<u32, EreignisFehler> {
        adress_index(adresse).ok_or(EreignisFehler::Adresse(adresse))?;
        let (antwort, empfang) = mpsc::sync_channel(1);
        self.befehle
            .send(DienstBefehl::Aktiviere(Box::new(Aktivierung {
                adresse,
                nummer,
                planner,
                routing,
                antwort,
                nahtlos: None,
            })))
            .map_err(|_| EreignisFehler::DienstBeendet)?;
        empfang
            .recv_timeout(Duration::from_secs(2))
            .map_err(|_| EreignisFehler::Zeitueberschreitung)?
    }

    /// Aktivieren, und wenn an der Adresse schon ein Plan klingt: seinen Lauf
    /// fortsetzen.
    ///
    /// Nicht uebernommen (`false`): eine neue Epoche, gesperrt bis zur Freigabe, genau
    /// wie nach [`Self::aktiviere_mit_routing`].
    pub(crate) fn aktiviere_nahtlos(
        &self,
        adresse: u8,
        planner: BlockPlanner,
        routing: EreignisRouting,
        nummer: u64,
    ) -> Result<(u32, bool), EreignisFehler> {
        adress_index(adresse).ok_or(EreignisFehler::Adresse(adresse))?;
        let (antwort, empfang) = mpsc::sync_channel(1);
        let uebernommen = Arc::new(AtomicBool::new(false));
        self.befehle
            .send(DienstBefehl::Aktiviere(Box::new(Aktivierung {
                adresse,
                nummer,
                planner,
                routing,
                antwort,
                nahtlos: Some(Arc::clone(&uebernommen)),
            })))
            .map_err(|_| EreignisFehler::DienstBeendet)?;
        let epoche = empfang
            .recv_timeout(Duration::from_secs(2))
            .map_err(|_| EreignisFehler::Zeitueberschreitung)??;
        Ok((epoche, uebernommen.load(Ordering::Acquire)))
    }

    /// Ein Auftrag fuer eine Taktgrenze.
    pub(crate) fn warte(
        &self,
        adresse: u8,
        planner: BlockPlanner,
        routing: EreignisRouting,
        nummer: u64,
        art: Warteart,
    ) -> Result<Warteantwort, EreignisFehler> {
        adress_index(adresse).ok_or(EreignisFehler::Adresse(adresse))?;
        let (antwort, empfang) = mpsc::sync_channel(1);
        self.befehle
            .send(DienstBefehl::Warte(Box::new(Warteauftrag {
                adresse,
                nummer,
                planner,
                routing,
                art,
                antwort,
            })))
            .map_err(|_| EreignisFehler::DienstBeendet)?;
        empfang
            .recv_timeout(Duration::from_secs(2))
            .unwrap_or_else(|_| {
                // Abgesagt ist abgesagt: Kommt der Dienst spaeter doch noch dazu, wechselte er unangekuendigt.
                self.verwirf_wartenden(adresse, nummer.saturating_add(1));
                Err(EreignisFehler::Zeitueberschreitung)
            })
    }

    /// Laesst Takte der klingenden Folge kreisen, oder sie mit `None` weiterlaufen. Die Ticks zaehlen ab dem Anfang der
    /// Folge.
    pub(crate) fn setze_kreis(
        &self,
        adresse: u8,
        bereich: Option<(i64, i64)>,
    ) -> Result<(), EreignisFehler> {
        adress_index(adresse).ok_or(EreignisFehler::Adresse(adresse))?;
        let (antwort, empfang) = mpsc::sync_channel(1);
        self.befehle
            .send(DienstBefehl::Kreis {
                adresse,
                bereich,
                antwort,
            })
            .map_err(|_| EreignisFehler::DienstBeendet)?;
        empfang
            .recv_timeout(Duration::from_secs(2))
            .map_err(|_| EreignisFehler::Zeitueberschreitung)?
    }

    /// Nimmt einen aelteren Wartenden weg. Wartet nicht auf den Dienst.
    pub(crate) fn verwirf_wartenden(&self, adresse: u8, vor: u64) {
        let _ = self
            .befehle
            .send(DienstBefehl::VerwirfWartenden { adresse, vor });
    }

    pub(crate) fn deaktiviere_geordnet(
        &self,
        adresse: u8,
        nummer: u64,
    ) -> Result<(), EreignisFehler> {
        adress_index(adresse).ok_or(EreignisFehler::Adresse(adresse))?;
        let (antwort, empfang) = mpsc::sync_channel(1);
        self.befehle
            .send(DienstBefehl::Deaktiviere {
                adresse,
                nummer,
                antwort,
            })
            .map_err(|_| EreignisFehler::DienstBeendet)?;
        empfang
            .recv_timeout(Duration::from_secs(2))
            .map_err(|_| EreignisFehler::Zeitueberschreitung)?
    }

    /// Die erste Haelfte einer Aktivierung zuruecknehmen.
    pub(crate) fn verwirf_vorbereitete(
        &self,
        adresse: u8,
        nummer: u64,
    ) -> Result<(), EreignisFehler> {
        adress_index(adresse).ok_or(EreignisFehler::Adresse(adresse))?;
        let (antwort, empfang) = mpsc::sync_channel(1);
        self.befehle
            .send(DienstBefehl::Verwirf {
                adresse,
                nummer,
                antwort,
            })
            .map_err(|_| EreignisFehler::DienstBeendet)?;
        empfang
            .recv_timeout(Duration::from_secs(2))
            .map_err(|_| EreignisFehler::Zeitueberschreitung)?
    }

    pub(crate) fn stand(&self) -> &Arc<EreignisStand> {
        &self.stand
    }
}

impl Drop for EreignisDienst {
    fn drop(&mut self) {
        self.beenden.store(true, Ordering::Release);
        let Some(thread) = self.thread.take() else {
            return;
        };
        if self.audio_beendet.load(Ordering::Acquire) {
            let _ = thread.join();
            return;
        }
        {
            let mut ablage = self
                .thread_ablage
                .lock()
                .unwrap_or_else(|vergiftet| vergiftet.into_inner());
            *ablage = Some(thread);
        }
        // Schliesst das Rennen: AudioEnde kann zwischen dem ersten Flagblick
        // und der Ablage gelaufen sein und dort noch keinen Griff gefunden
        // haben. Dann uebernimmt diese Seite den Join jetzt selbst.
        if self.audio_beendet.load(Ordering::Acquire) {
            join_planungsdienst(&self.thread_ablage);
        }
    }
}

pub(crate) struct Leitungsaufbau {
    pub dienst: EreignisDienst,
    pub empfaenger: EreignisEmpfaenger,
    pub audio_beendet: Arc<AtomicBool>,
    pub thread_ablage: Arc<Mutex<Option<JoinHandle<()>>>>,
}

pub(crate) fn starte(beenden: Arc<AtomicBool>) -> Result<Leitungsaufbau, EreignisFehler> {
    let stream_epoche = NAECHSTE_STREAM_EPOCHE.fetch_add(1, Ordering::Relaxed);
    let stand = Arc::new(EreignisStand::neu(stream_epoche));
    let audio_beendet = Arc::new(AtomicBool::new(false));
    let thread_ablage = Arc::new(Mutex::new(None));
    let mut steuer = Vec::with_capacity(ZEITLINIEN);
    let mut audio = Vec::with_capacity(ZEITLINIEN);
    for index in 0..ZEITLINIEN {
        let adresse = index_adresse(index);
        let (bereit_tx, bereit_rx) = RingBuffer::new(PAKETE_PRO_ZEITLINIE);
        let (rueck_tx, rueck_rx) = RingBuffer::new(PAKETE_PRO_ZEITLINIE);
        let (park_tx, park_rx) = RingBuffer::new(1);
        let planstatus = Arc::clone(&stand.planstatus[index]);
        let aktiv_ab = Arc::new(AtomicU64::new(u64::MAX));
        steuer.push(SteuerZeitlinie {
            adresse,
            bereit: bereit_tx,
            ruecklauf: rueck_rx,
            parkplatz: park_rx,
            frei: (0..PAKETE_PRO_ZEITLINIE)
                .map(|_| PlanPaket::leer(adresse))
                .collect(),
            planstatus: Arc::clone(&planstatus),
            aktiv_ab: Arc::clone(&aktiv_ab),
            naechste_epoche: 0,
            letzter_auftrag: 0,
            aktiv: None,
        });
        audio.push(AudioZeitlinie {
            adresse,
            bereit: bereit_rx,
            ruecklauf: rueck_tx,
            park_ring: park_tx,
            planstatus,
            aktiv_ab,
            aktuell: None,
            ereignis_index: 0,
            parkplatz: None,
            letzte_aktive_epoche: 0,
            block_status: PLANSTATUS_INAKTIV,
            unterlauf_in_diesem_block: false,
        });
    }

    let (befehl_tx, befehl_rx) = mpsc::channel();
    let thread_stand = Arc::clone(&stand);
    let thread_beenden = Arc::clone(&beenden);
    let thread_audio_beendet = Arc::clone(&audio_beendet);
    let thread = std::thread::Builder::new()
        .name("hades-ereignisplan".into())
        .spawn(move || {
            planungsdienst(
                steuer,
                befehl_rx,
                thread_stand,
                thread_beenden,
                thread_audio_beendet,
            )
        })
        .map_err(|fehler| EreignisFehler::Thread(fehler.to_string()))?;

    Ok(Leitungsaufbau {
        dienst: EreignisDienst {
            befehle: befehl_tx,
            stand: Arc::clone(&stand),
            beenden,
            thread: Some(thread),
            thread_ablage: Arc::clone(&thread_ablage),
            audio_beendet: Arc::clone(&audio_beendet),
        },
        empfaenger: EreignisEmpfaenger {
            freigegebene_epochen: None,
            zeitlinien: audio,
            stand,
            block_start: 0,
            block_frames: 0,
            block_versatz: [0; ZEITLINIEN],
            ereignis_zeitlinien: [0; ZEITLINIEN],
            ereignis_anzahl: 0,
            reset_zeitlinien: [0; ZEITLINIEN],
            reset_anzahl: 0,
            aktive_zeitlinien: [0; ZEITLINIEN],
            aktive_anzahl: 0,
        },
        audio_beendet,
        thread_ablage,
    })
}

/// Abschluss auf der Audio-Steuerseite, nachdem Stream und Callback gefallen
/// sind. Ein eventuell vom `AudioHandle` abgelegter Join-Griff wird hier
/// gebunden abgeholt; der Echtzeitcallback sieht weder Mutex noch Join.
pub(crate) fn audio_ist_beendet(
    audio_beendet: &AtomicBool,
    beenden: &AtomicBool,
    thread_ablage: &Mutex<Option<JoinHandle<()>>>,
) {
    beenden.store(true, Ordering::Release);
    audio_beendet.store(true, Ordering::Release);
    let thread = thread_ablage
        .lock()
        .unwrap_or_else(|vergiftet| vergiftet.into_inner())
        .take();
    if let Some(thread) = thread {
        let _ = thread.join();
    }
}

fn join_planungsdienst(thread_ablage: &Mutex<Option<JoinHandle<()>>>) {
    let thread = thread_ablage
        .lock()
        .unwrap_or_else(|vergiftet| vergiftet.into_inner())
        .take();
    if let Some(thread) = thread {
        let _ = thread.join();
    }
}

fn planungsdienst(
    mut zeitlinien: Vec<SteuerZeitlinie>,
    befehle: mpsc::Receiver<DienstBefehl>,
    stand: Arc<EreignisStand>,
    beenden: Arc<AtomicBool>,
    audio_beendet: Arc<AtomicBool>,
) {
    struct DienstEnde(Arc<EreignisStand>);
    impl Drop for DienstEnde {
        fn drop(&mut self) {
            self.0.dienst_beendet.store(true, Ordering::Release);
        }
    }
    let _dienst_ende = DienstEnde(Arc::clone(&stand));
    loop {
        while let Ok(befehl) = befehle.try_recv() {
            bearbeite_befehl(befehl, &mut zeitlinien, &stand);
        }
        let mut fortschritt = false;
        for zeitlinie in &mut zeitlinien {
            fortschritt |= zeitlinie.fuelle(stand.stream_epoche, &stand);
            zeitlinie.melde_position(&stand);
            zeitlinie.melde_wartenden(&stand);
        }
        if beenden.load(Ordering::Acquire) {
            for zeitlinie in &mut zeitlinien {
                zeitlinie.deaktiviere();
                zeitlinie.sammle();
            }
            if audio_beendet.load(Ordering::Acquire) {
                // Die Ready-Consumer sind jetzt gefallen. Beim anschliessenden
                // Drop dieser Producer und Pools wird jede grosse Nutzlast
                // auf diesem Steuerthread freigegeben.
                break;
            }
        }
        if !fortschritt {
            match befehle.recv_timeout(PLAN_WARTEZEIT) {
                Ok(befehl) => bearbeite_befehl(befehl, &mut zeitlinien, &stand),
                Err(mpsc::RecvTimeoutError::Timeout) => {}
                Err(mpsc::RecvTimeoutError::Disconnected) => {
                    beenden.store(true, Ordering::Release);
                    // Ohne Sender kommt der Empfang sofort zurück, und der Tonfaden braucht noch bis zu einer Viertelsekunde.
                    std::thread::sleep(PLAN_WARTEZEIT);
                }
            }
        }
    }
}

fn bearbeite_befehl(
    befehl: DienstBefehl,
    zeitlinien: &mut [SteuerZeitlinie],
    stand: &EreignisStand,
) {
    match befehl {
        DienstBefehl::Aktiviere(auftrag) => {
            let Aktivierung {
                adresse,
                nummer,
                planner,
                routing,
                antwort,
                nahtlos,
            } = *auftrag;
            let Some(index) = adress_index(adresse) else {
                let _ = antwort.send(Err(EreignisFehler::Adresse(adresse)));
                return;
            };
            if nummer != 0 && nummer <= zeitlinien[index].letzter_auftrag {
                let _ = antwort.send(Err(EreignisFehler::Ueberholt));
                return;
            }
            zeitlinien[index].letzter_auftrag = zeitlinien[index].letzter_auftrag.max(nummer);
            // Erst der nahtlose Weg: Klingt an der Adresse ein Plan, setzt der Nachfolger
            // dessen Lauf fort - dieselbe Epoche, kein Vorlauf, keine Luecke. Sonst kommt der
            // Planer unveraendert zurueck und wird unten installiert wie immer.
            let planner = match nahtlos {
                Some(uebernommen) => {
                    match zeitlinien[index].uebernimm_nahtlos(planner, routing, stand) {
                        Ok(epoche) => {
                            // Ab dem nächsten Paket trägt der Lauf die Nummer des Nachfolgers.
                            if let Some(aktiv) = zeitlinien[index].aktiv.as_mut() {
                                aktiv.auftrag = nummer;
                                // Wer sofort wirkt, raeumt den Wartenden weg - auch den, der schon eingesetzt,
                                // aber noch nicht zu hoeren ist: Seine Grenze meldet niemand mehr.
                                aktiv.wartend = None;
                                for v in &mut aktiv.vorgaenger {
                                    v.ende = None;
                                }
                                aktiv.eingesetzt = 0;
                            }
                            uebernommen.store(true, Ordering::Release);
                            let _ = antwort.send(Ok(epoche));
                            return;
                        }
                        Err(planner) => planner,
                    }
                }
                None => planner,
            };
            // Zwei feste Chunks Aktivierungsabstand verhindern, dass ein
            // gerade laufender Callback den ersten Plan schon ueberholt,
            // waehrend die drei Vorlaufpakete entstehen.
            let jetzt = stand.geraeteframe.load(Ordering::Acquire);
            let start = aufrunden_planframe(jetzt.saturating_add(2 * u64::from(PLAN_FRAMES)));
            zeitlinien[index].installiere(planner, routing, start, antwort);
            // Jedes Paket dieses Plans nennt seinen Auftrag; `installiere` füllt noch keins.
            if let Some(aktiv) = zeitlinien[index].aktiv.as_mut() {
                aktiv.auftrag = nummer;
            }
        }
        DienstBefehl::Warte(auftrag) => {
            let Warteauftrag {
                adresse,
                nummer,
                planner,
                routing,
                art,
                antwort,
            } = *auftrag;
            let Some(index) = adress_index(adresse) else {
                let _ = antwort.send(Err(EreignisFehler::Adresse(adresse)));
                return;
            };
            let zeitlinie = &mut zeitlinien[index];
            if nummer != 0 && nummer <= zeitlinie.letzter_auftrag {
                let _ = antwort.send(Err(EreignisFehler::Ueberholt));
                return;
            }
            let ergebnis = zeitlinie.nimm_warteauftrag(planner, routing, nummer, art, stand);
            if !matches!(ergebnis, Warteantwort::KeinLauf(_) | Warteantwort::Vorbei) {
                zeitlinie.letzter_auftrag = zeitlinie.letzter_auftrag.max(nummer);
            }
            let _ = antwort.send(Ok(ergebnis));
        }
        DienstBefehl::VerwirfWartenden { adresse, vor } => {
            if let Some(index) = adress_index(adresse)
                && let Some(aktiv) = zeitlinien[index].aktiv.as_mut()
                && aktiv.wartend.as_ref().is_some_and(|w| w.kennung < vor)
            {
                aktiv.wartend = None;
            }
        }
        DienstBefehl::Kreis {
            adresse,
            bereich,
            antwort,
        } => {
            let ergebnis = match adress_index(adresse) {
                Some(index) => zeitlinien[index].setze_kreis(bereich),
                None => Err(EreignisFehler::Adresse(adresse)),
            };
            let _ = antwort.send(ergebnis);
        }
        DienstBefehl::Deaktiviere {
            adresse,
            nummer,
            antwort,
        } => {
            let ergebnis = if let Some(index) = adress_index(adresse) {
                if nummer != 0 && nummer <= zeitlinien[index].letzter_auftrag {
                    Err(EreignisFehler::Ueberholt)
                } else {
                    zeitlinien[index].letzter_auftrag =
                        zeitlinien[index].letzter_auftrag.max(nummer);
                    zeitlinien[index].deaktiviere();
                    Ok(())
                }
            } else {
                Err(EreignisFehler::Adresse(adresse))
            };
            let _ = antwort.send(ergebnis);
        }
        DienstBefehl::Verwirf {
            adresse,
            nummer,
            antwort,
        } => {
            let ergebnis = match adress_index(adresse) {
                // Nur der Auftrag, der die Adresse zuletzt bekommen hat, nimmt seine Zeitlinie zurueck. Die Nummer
                // bleibt, wie sie ist: Ein Auftrag, der spaeter reserviert hat, kommt danach ungehindert an.
                Some(index) if nummer != 0 && zeitlinien[index].letzter_auftrag == nummer => {
                    zeitlinien[index].deaktiviere();
                    Ok(())
                }
                Some(_) => Err(EreignisFehler::Ueberholt),
                None => Err(EreignisFehler::Adresse(adresse)),
            };
            let _ = antwort.send(ergebnis);
        }
    }
}

fn versatz_von(stand: &EreignisStand, index: usize, epoche: u32) -> u64 {
    stand.start_bindungen[index]
        .lies()
        .filter(|s| s.epoche == epoche)
        .map_or(0, |s| s.geraeteframe)
}

#[inline]
fn adress_index(adresse: u8) -> Option<usize> {
    match adresse {
        0..=15 => Some(usize::from(adresse)),
        u8::MAX => Some(GLOBAL_INDEX),
        _ => None,
    }
}

#[inline]
fn index_adresse(index: usize) -> u8 {
    if index == GLOBAL_INDEX {
        u8::MAX
    } else {
        index as u8
    }
}

#[inline]
fn aufrunden_planframe(frame: u64) -> u64 {
    let block = u64::from(PLAN_FRAMES);
    frame.saturating_add(block - 1) / block * block
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::migration;
    use crate::projekt::planung::{CallbackEventKind, compile_project};
    use serde_json::json;
    use tokio::sync::oneshot::error::TryRecvError;

    const RATE: u32 = 48_000;

    fn live_plan() -> (BlockPlanner, ObjectHandle) {
        let raw = json!({
            "decks": [{
                "deck": "a",
                "inhalt": "sequenzer",
                "sequenzer": {
                    "bpm": 120.0,
                    "laeuft": true,
                    "stimmen": 4,
                    "muster": [[true], [], [], []]
                }
            }]
        });
        let projekt = migration::migrate(&raw, "audio-leitung").unwrap();
        let track_id = projekt.tracks[0].id.clone();
        let mut plan = compile_project(&projekt, RATE).unwrap();
        let target = plan.registry.handle(&track_id).unwrap();
        (BlockPlanner::new(plan.decks.remove(0)).unwrap(), target)
    }

    fn global_plan() -> (BlockPlanner, ObjectHandle) {
        let raw = json!({
            "bpm": 120.0,
            "laeuft": true,
            "stimmen": 4,
            "muster": [[true], [], [], []]
        });
        let projekt = migration::migrate(&raw, "audio-mixer").unwrap();
        let track_id = projekt.tracks[0].id.clone();
        let mut plan = compile_project(&projekt, RATE).unwrap();
        let target = plan.registry.handle(&track_id).unwrap();
        (
            BlockPlanner::new(plan.global_sequencer.take().unwrap()).unwrap(),
            target,
        )
    }

    struct TestLeitung {
        dienst: Option<EreignisDienst>,
        empfaenger: Option<EreignisEmpfaenger>,
        beenden: Arc<AtomicBool>,
        audio_beendet: Arc<AtomicBool>,
        thread_ablage: Arc<Mutex<Option<JoinHandle<()>>>>,
        stand: Arc<EreignisStand>,
    }

    impl TestLeitung {
        fn neu() -> Self {
            let beenden = Arc::new(AtomicBool::new(false));
            let aufbau = starte(Arc::clone(&beenden)).unwrap();
            let stand = Arc::clone(aufbau.dienst.stand());
            Self {
                dienst: Some(aufbau.dienst),
                empfaenger: Some(aufbau.empfaenger),
                beenden,
                audio_beendet: aufbau.audio_beendet,
                thread_ablage: aufbau.thread_ablage,
                stand,
            }
        }

        fn herunterfahren(&mut self) {
            drop(self.empfaenger.take());
            audio_ist_beendet(&self.audio_beendet, &self.beenden, &self.thread_ablage);
            drop(self.dienst.take());
        }
    }

    impl Drop for TestLeitung {
        fn drop(&mut self) {
            self.herunterfahren();
        }
    }

    fn rohe_testzeitlinie(
        payload_kapazitaet: usize,
    ) -> (
        SteuerZeitlinie,
        EreignisEmpfaenger,
        Arc<AtomicU64>,
        Arc<EreignisStand>,
    ) {
        let stand = Arc::new(EreignisStand::neu(1));
        let (bereit_tx, bereit_rx) = RingBuffer::new(PAKETE_PRO_ZEITLINIE);
        let (rueck_tx, rueck_rx) = RingBuffer::new(PAKETE_PRO_ZEITLINIE);
        let (park_tx, park_rx) = RingBuffer::new(1);
        let planstatus = Arc::clone(&stand.planstatus[0]);
        let aktiv_ab = Arc::new(AtomicU64::new(u64::MAX));
        let freie_pakete = (0..PAKETE_PRO_ZEITLINIE)
            .map(|_| {
                let mut paket = PlanPaket::leer(0);
                paket.payload = CallbackPayload::with_capacity(payload_kapazitaet);
                paket
            })
            .collect();
        let steuer = SteuerZeitlinie {
            adresse: 0,
            bereit: bereit_tx,
            ruecklauf: rueck_rx,
            parkplatz: park_rx,
            frei: freie_pakete,
            planstatus: Arc::clone(&planstatus),
            aktiv_ab: Arc::clone(&aktiv_ab),
            naechste_epoche: 0,
            letzter_auftrag: 0,
            aktiv: None,
        };
        let audio = AudioZeitlinie {
            adresse: 0,
            bereit: bereit_rx,
            ruecklauf: rueck_tx,
            park_ring: park_tx,
            planstatus: Arc::clone(&planstatus),
            aktiv_ab,
            aktuell: None,
            ereignis_index: 0,
            parkplatz: None,
            letzte_aktive_epoche: 0,
            block_status: PLANSTATUS_INAKTIV,
            unterlauf_in_diesem_block: false,
        };
        let empfaenger = EreignisEmpfaenger {
            freigegebene_epochen: None,
            zeitlinien: vec![audio],
            stand: Arc::clone(&stand),
            block_start: 0,
            block_frames: 0,
            block_versatz: [0; ZEITLINIEN],
            ereignis_zeitlinien: [0; ZEITLINIEN],
            ereignis_anzahl: 0,
            reset_zeitlinien: [0; ZEITLINIEN],
            reset_anzahl: 0,
            aktive_zeitlinien: [0; ZEITLINIEN],
            aktive_anzahl: 0,
        };
        (steuer, empfaenger, planstatus, stand)
    }

    /// Der Ausgang rechnet nur voraus, solange jede klingende Zeitlinie genug Pakete vor sich hat.
    #[test]
    fn plan_reicht_zaehlt_die_pakete_der_klingenden_zeitlinien() {
        let (mut steuer, mut empfaenger, planstatus, _stand) = rohe_testzeitlinie(8);
        empfaenger.beginne_block(480);
        assert!(empfaenger.plan_reicht(), "wo nichts klingt, wartet niemand");
        planstatus.store(planstatus_aktiv(1), Ordering::Release);
        empfaenger.beginne_block(480);
        for pakete in 0..MINDEST_VORLAUF {
            assert!(!empfaenger.plan_reicht(), "{pakete} Pakete");
            let paket = steuer.frei.pop().expect("acht freie Pakete");
            assert!(steuer.bereit.push(paket).is_ok());
        }
        assert!(empfaenger.plan_reicht());
        // 192 kHz: Der Block ist länger als drei Pakete.
        empfaenger.block_frames = 1920;
        assert!(!empfaenger.plan_reicht());
    }

    fn reset_im_naechsten_block(empfaenger: &mut EreignisEmpfaenger) -> usize {
        empfaenger.beginne_block(1);
        let mut resets = 0;
        empfaenger.wende_an(0, |_, _, event, _| {
            if event.kind == CallbackEventKind::TransportReset {
                resets += 1;
            }
        });
        resets
    }

    fn installiere_testplan(
        steuer: &mut SteuerZeitlinie,
    ) -> mpsc::Receiver<Result<u32, EreignisFehler>> {
        let (planner, target) = live_plan();
        let routing = EreignisRouting::neu(&[(target, Stimme::Kick)]).unwrap();
        let (antwort, empfang) = mpsc::sync_channel(1);
        steuer.installiere(planner, routing, 0, antwort);
        empfang
    }

    #[test]
    fn seq_position_vorlauf_zaehlt_erst_ab_bestaetigtem_callbackanker() {
        let (mut steuer, mut empfaenger, _, stand) = rohe_testzeitlinie(EREIGNISSE_PRO_PAKET);
        let (planner, target) = live_plan();
        let (antwort, empf) = mpsc::sync_channel(1);
        steuer.installiere(
            planner,
            EreignisRouting::neu(&[(target, Stimme::Kick)]).unwrap(),
            1024,
            antwort,
        );
        steuer.fuelle(1, &stand);
        let epoche = empf.recv().unwrap().unwrap();
        assert!(
            steuer
                .aktiv
                .as_ref()
                .unwrap()
                .planner
                .position_anchor_frame()
                .unwrap()
                > 0,
            "der Planercursor liegt nach Vorfuellen bereits voraus"
        );
        steuer.melde_position(&stand);
        assert!(stand.standbild().positionen[0].is_none());
        for _ in 0..4 {
            empfaenger.beginne_block(256);
            steuer.melde_position(&stand);
            assert!(
                stand.standbild().positionen[0].is_none(),
                "vor Aktivierungsframe kein Kopf"
            );
        }
        empfaenger.beginne_block(256);
        steuer.melde_position(&stand);
        let position = stand.standbild().positionen[0].unwrap();
        assert_eq!(position.position, MusicalTime::ZERO);
        assert_eq!(
            position.geraeteframe, 1024,
            "Blockanfang, nicht der bereits erhoehte globale Frame"
        );
        assert_eq!(position.zeitlinien_epoche, epoche);
        empfaenger.beginne_block(256);
        steuer.melde_position(&stand);
        let position = stand.standbild().positionen[0].unwrap();
        assert_eq!(
            position.position,
            MusicalTime::from_quarters(256.0 / 24_000.0).unwrap()
        );
        assert_eq!(position.umlauf, 0);
    }

    #[test]
    fn spaete_klangfreigabe_bindet_ersten_ton_und_position_an_den_tatsaechlichen_callback() {
        for warten in [1, 4, 32, 128] {
            let (mut steuer, mut empfaenger, _, stand) = rohe_testzeitlinie(EREIGNISSE_PRO_PAKET);
            empfaenger.transportkontrolle_einschalten();
            let empf = installiere_testplan(&mut steuer);
            steuer.fuelle(1, &stand);
            let epoche = empf.recv().unwrap().unwrap();
            for _ in 0..warten {
                empfaenger.beginne_block(512);
            }
            let freigabe_frame = stand.geraeteframe.load(Ordering::Acquire);
            empfaenger.transport_freigeben(0, epoche);
            empfaenger.beginne_block(512);
            let mut toene = 0;
            for offset in 0..512 {
                empfaenger.wende_an(offset, |_, _, e, _| {
                    if matches!(
                        e.kind,
                        CallbackEventKind::NoteOn | CallbackEventKind::TriggerOn
                    ) {
                        assert_eq!(offset, 0);
                        toene += 1;
                    }
                });
            }
            assert!(
                toene > 0,
                "der Anfang darf bei verzögerter Klangfreigabe nicht verloren gehen"
            );
            assert_eq!(stand.standbild().spaete_ereignisse, 0);
            steuer.melde_position(&stand);
            let p = stand.standbild().positionen[0].unwrap();
            assert_eq!(p.geraeteframe, freigabe_frame);
            assert_eq!(p.position, MusicalTime::ZERO);
            // Eine wiederholte Freigabe derselben Epoche darf die Uhr nicht nochmals verschieben.
            empfaenger.transport_freigeben(0, epoche);
            empfaenger.beginne_block(512);
            steuer.melde_position(&stand);
            assert_eq!(
                stand.standbild().positionen[0].unwrap().position,
                MusicalTime::from_quarters(512.0 / 24_000.0).unwrap()
            );
        }
    }

    #[test]
    fn seq_position_seek_loop_und_mehrere_umlaeufe_nutzen_dieselbe_uhr() {
        let (mut planner, _) = live_plan();
        planner.seek(MusicalTime::ticks(4800)).unwrap();
        let anchor = planner.position_anchor_frame().unwrap();
        assert_eq!(
            anchor, 24_000,
            "Seek hinter Loopende normalisiert wie der Planer"
        );
        let mut payload = CallbackPayload::with_capacity(32);
        planner.plan_block(9000, 4096, &mut payload).unwrap();
        assert_eq!(
            planner.position_after_frames(anchor, 0).unwrap(),
            (MusicalTime::ticks(960), 0)
        );
        assert_eq!(
            planner.position_after_frames(anchor, 72_000).unwrap(),
            (MusicalTime::ZERO, 1)
        );
        assert_eq!(
            planner
                .position_after_frames(anchor, 3 * 96_000 + 24_000)
                .unwrap(),
            (MusicalTime::ticks(1920), 3)
        );
        assert!(
            planner.position_after_frames(anchor, u64::MAX).is_ok(),
            "Loopaddition laeuft nicht ueber"
        );
    }

    #[test]
    fn fruehe_freigabe_laesst_zukuenftigen_anfang_stehen_und_neue_epoche_vergisst_altversatz() {
        let (mut steuer, mut empf, _, stand) = rohe_testzeitlinie(EREIGNISSE_PRO_PAKET);
        empf.transportkontrolle_einschalten();
        let erste = installiere_testplan(&mut steuer);
        steuer.fuelle(1, &stand);
        let e1 = erste.recv().unwrap().unwrap();
        for _ in 0..32 {
            empf.beginne_block(512);
        }
        empf.transport_freigeben(0, e1);
        empf.beginne_block(256);
        for i in 0..256 {
            empf.wende_an(i, |_, _, _, _| {});
        }
        assert!(stand.start_bindungen[0].lies().unwrap().geraeteframe > 0);
        let anfang = stand.geraeteframe.load(Ordering::Acquire) + 1024;
        let (planner, target) = live_plan();
        let (tx, rx) = mpsc::sync_channel(1);
        steuer.installiere(
            planner,
            EreignisRouting::neu(&[(target, Stimme::Kick)]).unwrap(),
            anfang,
            tx,
        );
        // Alte Besitzpakete müssen erst aus dem Callback zurück, bevor der
        // begrenzte Pool den neuen Vorlauf vollständig füllen kann.
        empf.beginne_block(0);
        steuer.fuelle(1, &stand);
        let e2 = rx.recv().unwrap().unwrap();
        assert_ne!(e1, e2);
        empf.transport_freigeben(0, e2);
        let bindung = stand.start_bindungen[0].lies().unwrap();
        assert_eq!(bindung.epoche, e2);
        assert_eq!(bindung.geraeteframe, 0);
        for _ in 0..4 {
            empf.beginne_block(256);
            let mut events = 0;
            for i in 0..256 {
                empf.wende_an(i, |_, _, e, _| {
                    if matches!(
                        e.kind,
                        CallbackEventKind::NoteOn | CallbackEventKind::TriggerOn
                    ) {
                        events += 1;
                    }
                });
            }
            steuer.melde_position(&stand);
            assert_eq!(events, 0);
            assert!(stand.standbild().positionen[0].is_none());
        }
        empf.beginne_block(256);
        let mut toene = 0;
        for i in 0..256 {
            empf.wende_an(i, |_, _, e, _| {
                if matches!(
                    e.kind,
                    CallbackEventKind::NoteOn | CallbackEventKind::TriggerOn
                ) {
                    assert_eq!(i, 0);
                    toene += 1;
                }
            });
        }
        steuer.melde_position(&stand);
        assert!(toene > 0);
        assert_eq!(
            stand.standbild().positionen[0].unwrap().geraeteframe,
            anfang
        );
        assert_eq!(
            stand.standbild().positionen[0].unwrap().position,
            MusicalTime::ZERO
        );
        assert_eq!(stand.standbild().spaete_ereignisse, 0);
    }

    #[test]
    fn seq_position_falsche_epoche_sperre_und_stop_verbergen_alten_kopf() {
        let (mut steuer, mut empfaenger, _, stand) = rohe_testzeitlinie(EREIGNISSE_PRO_PAKET);
        empfaenger.transportkontrolle_einschalten();
        let empf = installiere_testplan(&mut steuer);
        steuer.fuelle(1, &stand);
        let epoche = empf.recv().unwrap().unwrap();
        empfaenger.beginne_block(1);
        steuer.melde_position(&stand);
        assert!(
            stand.standbild().positionen[0].is_none(),
            "unfreigegebene Epoche"
        );
        empfaenger.transport_freigeben(0, epoche + 1);
        empfaenger.beginne_block(1);
        steuer.melde_position(&stand);
        assert!(
            stand.standbild().positionen[0].is_none(),
            "falsche Freigabe"
        );
        empfaenger.transport_freigeben(0, epoche);
        empfaenger.beginne_block(1);
        steuer.melde_position(&stand);
        assert!(stand.standbild().positionen[0].is_some());
        empfaenger.transport_sperren(0);
        assert!(
            stand.standbild().positionen[0].is_none(),
            "Sperre wirkt ohne weiteren Planungslauf"
        );
        empfaenger.transport_freigeben(0, epoche);
        empfaenger.beginne_block(1);
        steuer.melde_position(&stand);
        assert!(stand.standbild().positionen[0].is_some());
        steuer.deaktiviere();
        assert!(
            stand.standbild().positionen[0].is_none(),
            "Stop verwirft Position sofort"
        );
    }

    #[test]
    fn seq_position_neue_installation_und_planungsfehler_nutzen_keinen_alten_satz() {
        let (mut steuer, mut empfaenger, _, stand) = rohe_testzeitlinie(EREIGNISSE_PRO_PAKET);
        let empf = installiere_testplan(&mut steuer);
        steuer.fuelle(1, &stand);
        let alt = empf.recv().unwrap().unwrap();
        empfaenger.beginne_block(1);
        steuer.melde_position(&stand);
        assert!(stand.standbild().positionen[0].is_some());
        let empf = installiere_testplan(&mut steuer);
        assert!(
            stand.standbild().positionen[0].is_none(),
            "Vorfuellphase der neuen Installation"
        );
        empfaenger.beginne_block(1);
        steuer.fuelle(1, &stand);
        let neu = empf.recv().unwrap().unwrap();
        assert_ne!(alt, neu);
        assert!(
            stand.standbild().positionen[0].is_none(),
            "alter Callbacksatz gilt nicht fuer neuen Plan"
        );
        empfaenger.beginne_block(1);
        steuer.melde_position(&stand);
        assert_eq!(
            stand.standbild().positionen[0].unwrap().zeitlinien_epoche,
            neu
        );

        let empf = installiere_testplan(&mut steuer);
        empfaenger.beginne_block(1);
        steuer.sammle();
        for paket in &mut steuer.frei {
            paket.payload = CallbackPayload::with_capacity(0);
        }
        steuer.fuelle(1, &stand);
        assert!(empf.recv().unwrap().is_err());
        assert!(stand.standbild().positionen[0].is_none());
        assert_eq!(stand.standbild().planungsfehler, 1);
    }

    #[test]
    fn seq_position_adressen_streamwechsel_pause_und_kollidierender_satz() {
        const KREIS: Kreisstand = Kreisstand {
            von_tick: 3_840,
            bis_tick: 7_680,
            runde: 2,
        };
        let stand = EreignisStand::neu(73);
        for (index, epoche) in [(0, 3), (16, 9)] {
            stand.planstatus[index].store(planstatus_aktiv(epoche), Ordering::Release);
            let wert = PositionsWert {
                epoche,
                geraeteframe: 99,
                position: MusicalTime::ticks(123),
                umlauf: 4,
                durchlauf: 6,
                kreis: Some(KREIS),
            };
            stand.callback_positionen[index].setze(wert);
            stand.positionen[index].setze(wert);
        }
        let bild = stand.standbild();
        assert_eq!(bild.positionen[0].unwrap().adresse, 0);
        assert_eq!(bild.positionen[16].unwrap().adresse, 255);
        assert_eq!(bild.positionen[16].unwrap().stream_epoche, 73);
        assert_eq!(bild.positionen[16].unwrap().umlauf, 4);
        assert_eq!(bild.positionen[16].unwrap().durchlauf, 6);
        assert_eq!(bild.positionen[16].unwrap().kreis, Some(KREIS));
        assert!(bild.positionen[1].is_none());
        stand.positionen[0].stand.fetch_add(1, Ordering::AcqRel);
        assert!(
            stand.standbild().positionen[0].is_none(),
            "Schreibphase wird ausgelassen"
        );
        assert!(
            EreignisStand::neu(74)
                .standbild()
                .positionen
                .iter()
                .all(Option::is_none)
        );
        stand.dienst_beendet.store(true, Ordering::Release);
        assert!(stand.standbild().positionen.iter().all(Option::is_none));
        let raw = json!({"bpm":120,"laeuft":false,"muster":[[true],[],[],[]]});
        let projekt = migration::migrate(&raw, "seq-position-pause").unwrap();
        let mut plan = compile_project(&projekt, RATE).unwrap();
        let planner = BlockPlanner::new(plan.global_sequencer.take().unwrap()).unwrap();
        assert!(
            planner.position_anchor_frame().is_none(),
            "angehaltener Plan meldet keinen laufenden Kopf"
        );
    }

    #[test]
    fn audio_variable_hostbloecke_treffen_absoluten_frame_genau_einmal() {
        let mut leitung = TestLeitung::neu();
        let (planner, target) = live_plan();
        leitung
            .dienst
            .as_ref()
            .unwrap()
            .aktiviere(0, planner, &[(target, Stimme::Kick)])
            .unwrap();
        assert!(leitung.stand.standbild().vorgefuellte_pakete >= MINDEST_VORLAUF as u64);

        let mut treffer = Vec::new();
        // Genau die drei garantiert vorgefuellten 512er Pakete verbrauchen.
        // Der Test simuliert die Hostcallbacks ohne reale Zeit; mehr Frames
        // duerften den separaten Plannerthread legitim ueberholen.
        for frames in [128usize, 480, 512, 416] {
            let empfaenger = leitung.empfaenger.as_mut().unwrap();
            empfaenger.beginne_block(frames);
            let block_start = empfaenger.block_start;
            for offset in 0..frames as u32 {
                empfaenger.wende_an(offset, |_, _, event, ziel| {
                    if event.kind == CallbackEventKind::TriggerOn {
                        treffer.push((block_start + u64::from(offset), ziel.stimme));
                    }
                });
            }
            assert_eq!(
                leitung.stand.standbild().plan_unterlaeufe,
                0,
                "der lueckenlos gedeckte Hostblock {block_start}..{} darf keinen Unterlauf melden",
                block_start + frames as u64
            );
        }
        assert_eq!(treffer, vec![(1_024, Some(Stimme::Kick))]);
        assert_eq!(leitung.stand.standbild().plan_unterlaeufe, 0);
        leitung.herunterfahren();
    }

    #[test]
    fn audio_vorfuellen_ueberlebt_callback_zwischen_jedem_push() {
        let (mut steuer, mut empfaenger, planstatus, stand) =
            rohe_testzeitlinie(EREIGNISSE_PRO_PAKET);
        let (mut planner, target) = live_plan();
        let routing = EreignisRouting::neu(&[(target, Stimme::Kick)]).unwrap();
        let epoche = 7;
        let start = 2_048u64;
        steuer.naechste_epoche = epoche;
        planstatus.store(planstatus_vorfuellen(epoche), Ordering::Release);
        steuer.aktiv_ab.store(start, Ordering::Release);

        for paket_index in 0..MINDEST_VORLAUF {
            let mut paket = steuer.frei.pop().unwrap();
            planner
                .plan_block(
                    start + paket_index as u64 * u64::from(PLAN_FRAMES),
                    PLAN_FRAMES,
                    &mut paket.payload,
                )
                .unwrap();
            paket.stream_epoche = 1;
            paket.zeitlinien_epoche = epoche;
            paket.routing = routing;
            steuer.bereit.push(paket).unwrap();

            // Erzwingt ein Rennen: Der Hardwarecallback liegt zwischen Push 1/2 und 2/3.
            // Vorfuellpakete bleiben gebunden, erzeugen aber vor der atomaren Freigabe kein
            // Ereignis.
            empfaenger.beginne_block(128);
            let mut ereignisse = 0;
            for offset in 0..128 {
                empfaenger.wende_an(offset, |_, _, _, _| ereignisse += 1);
            }
            assert_eq!(ereignisse, 0);
            assert_eq!(stand.standbild().plan_unterlaeufe, 0);
            assert!(planstatus_ist_vorfuellen(
                planstatus.load(Ordering::Acquire)
            ));
        }

        planstatus.store(planstatus_aktiv(epoche), Ordering::Release);
        empfaenger.beginne_block(1_664);
        for offset in 0..1_664 {
            empfaenger.wende_an(offset, |_, _, _, _| {});
        }
        empfaenger.beginne_block(512);
        let mut trigger = 0;
        for offset in 0..512 {
            empfaenger.wende_an(offset, |_, _, event, _| {
                if event.kind == CallbackEventKind::TriggerOn {
                    trigger += 1;
                }
            });
        }
        assert_eq!(trigger, 1);
        assert_eq!(stand.standbild().plan_unterlaeufe, 0);
        drop(empfaenger);
        drop(steuer);
    }

    #[test]
    fn audio_statussnapshot_gilt_bis_zum_letzten_sample_des_hostblocks() {
        let (mut steuer, mut empfaenger, status, stand) = rohe_testzeitlinie(EREIGNISSE_PRO_PAKET);
        let antwort = installiere_testplan(&mut steuer);
        assert!(steuer.fuelle(1, &stand));
        assert!(
            antwort
                .recv_timeout(Duration::from_secs(1))
                .unwrap()
                .is_ok()
        );

        // beginne_block bindet e1. Eine unmittelbar danach publizierte e2
        // darf weder den vorbereiteten e1-Trigger verdraengen noch vor dem
        // Reset des Folgeblocks angewendet werden.
        empfaenger.beginne_block(1);
        let e1 = planstatus_epoche(status.load(Ordering::Acquire));
        status.store(planstatus_aktiv(e1.wrapping_add(1)), Ordering::Release);
        let mut trigger = 0;
        empfaenger.wende_an(0, |_, _, event, _| {
            trigger += usize::from(event.kind == CallbackEventKind::TriggerOn);
        });
        assert_eq!(
            trigger, 1,
            "e1 muss seinen bereits begonnenen Block beenden"
        );
        assert_eq!(reset_im_naechsten_block(&mut empfaenger), 1);
        assert_eq!(reset_im_naechsten_block(&mut empfaenger), 0);
        drop(empfaenger);
        drop(steuer);
    }

    #[test]
    fn audio_voller_altplan_blockiert_ersatz_vorlauf_nicht() {
        let (mut steuer, mut empfaenger, status, stand) = rohe_testzeitlinie(EREIGNISSE_PRO_PAKET);
        let antwort_e1 = installiere_testplan(&mut steuer);
        assert!(steuer.fuelle(1, &stand));
        assert!(
            antwort_e1
                .recv_timeout(Duration::from_secs(1))
                .unwrap()
                .is_ok()
        );
        assert_eq!(steuer.bereit.slots(), 0, "e1 muss den Ready-Ring fuellen");

        // Einen e1-Block beobachten, danach e2 auf VORFUELLEN setzen. Der
        // Callback gibt alte Pakete zurueck, behandelt e2 aber nicht als
        // aktive/resetpflichtige Epoche.
        empfaenger.beginne_block(1);
        let antwort_e2 = installiere_testplan(&mut steuer);
        assert!(planstatus_ist_vorfuellen(status.load(Ordering::Acquire)));
        assert_eq!(reset_im_naechsten_block(&mut empfaenger), 1);
        assert_eq!(stand.standbild().plan_unterlaeufe, 0);

        assert!(steuer.fuelle(1, &stand));
        assert!(
            antwort_e2
                .recv_timeout(Duration::from_secs(1))
                .unwrap()
                .is_ok()
        );
        assert!(planstatus_ist_aktiv(status.load(Ordering::Acquire)));
        assert_eq!(reset_im_naechsten_block(&mut empfaenger), 0);
        assert_eq!(stand.standbild().plan_unterlaeufe, 0);
        drop(empfaenger);
        drop(steuer);
    }

    #[test]
    fn audio_deaktivierung_planersatz_und_planfehler_reset_genau_einmal() {
        // Explizite Deaktivierung.
        let (mut steuer, mut empfaenger, _status, stand) = rohe_testzeitlinie(EREIGNISSE_PRO_PAKET);
        let antwort = installiere_testplan(&mut steuer);
        assert!(steuer.fuelle(1, &stand));
        assert!(
            antwort
                .recv_timeout(Duration::from_secs(1))
                .unwrap()
                .is_ok()
        );
        assert_eq!(reset_im_naechsten_block(&mut empfaenger), 0);
        steuer.deaktiviere();
        assert_eq!(reset_im_naechsten_block(&mut empfaenger), 1);
        assert_eq!(reset_im_naechsten_block(&mut empfaenger), 0);
        drop(empfaenger);
        drop(steuer);

        // Planersatz: Die neue Vorfuellepoche beendet die alte, ohne deren
        // eventuell in der Zukunft liegendes Note-Off abzuwarten.
        let (mut steuer, mut empfaenger, _status, stand) = rohe_testzeitlinie(EREIGNISSE_PRO_PAKET);
        let antwort = installiere_testplan(&mut steuer);
        assert!(steuer.fuelle(1, &stand));
        assert!(
            antwort
                .recv_timeout(Duration::from_secs(1))
                .unwrap()
                .is_ok()
        );
        assert_eq!(reset_im_naechsten_block(&mut empfaenger), 0);
        let neue_antwort = installiere_testplan(&mut steuer);
        assert_eq!(reset_im_naechsten_block(&mut empfaenger), 1);
        assert_eq!(reset_im_naechsten_block(&mut empfaenger), 0);
        assert!(steuer.sammle());
        for paket in &mut steuer.frei {
            paket.payload = CallbackPayload::with_capacity(0);
        }
        assert!(!steuer.fuelle(1, &stand));
        assert!(
            neue_antwort
                .recv_timeout(Duration::from_secs(1))
                .unwrap()
                .is_err()
        );
        assert_eq!(
            reset_im_naechsten_block(&mut empfaenger),
            0,
            "Fehler waehrend e2-Vorfuellen darf den bereits gesendeten e1-Reset nicht verdoppeln"
        );
        drop(empfaenger);
        drop(steuer);

        // Planverlust: Ein zu kleiner vorallokierter Payload erzwingt den
        // echten CapacityExceeded-Pfad nach bereits sichtbarer Epoche.
        let (mut steuer, mut empfaenger, status, stand) = rohe_testzeitlinie(0);
        let antwort = installiere_testplan(&mut steuer);
        let epoche = steuer.naechste_epoche;
        status.store(planstatus_aktiv(epoche), Ordering::Release);
        assert_eq!(reset_im_naechsten_block(&mut empfaenger), 0);
        assert!(!steuer.fuelle(1, &stand));
        assert!(
            antwort
                .recv_timeout(Duration::from_secs(1))
                .unwrap()
                .is_err()
        );
        assert_eq!(stand.standbild().planungsfehler, 1);
        assert_eq!(reset_im_naechsten_block(&mut empfaenger), 1);
        assert_eq!(reset_im_naechsten_block(&mut empfaenger), 0);
        drop(empfaenger);
        drop(steuer);
    }

    #[test]
    fn audio_512er_grenze_wird_weder_ausgelassen_noch_doppelt_angewendet() {
        let mut leitung = TestLeitung::neu();
        let (planner, target) = live_plan();
        leitung
            .dienst
            .as_ref()
            .unwrap()
            .aktiviere(0, planner, &[(target, Stimme::Kick)])
            .unwrap();
        let mut treffer = Vec::new();
        for frames in [512usize, 512, 512] {
            let empfaenger = leitung.empfaenger.as_mut().unwrap();
            empfaenger.beginne_block(frames);
            let block_start = empfaenger.block_start;
            for offset in 0..frames as u32 {
                empfaenger.wende_an(offset, |_, _, event, _| {
                    if event.kind == CallbackEventKind::TriggerOn {
                        treffer.push(block_start + u64::from(offset));
                    }
                });
            }
        }
        assert_eq!(treffer, vec![1_024]);
        leitung.herunterfahren();
    }

    /// Ein Ereignis weckt nur die Kanaele, die es beruehren kann: die globale Zeitlinie keinen, eine
    /// Deckzeitlinie ihren eigenen, eine Fahrt auf Fader oder Send den gebundenen - und nur in Bloecken mit Ereignis.
    #[test]
    fn ein_ereignis_beruehrt_nur_sein_deck_und_gebundene_kanaele() {
        let maske = |adresse: u8, ziel: Option<AutomationsZiel>| {
            let mut leitung = TestLeitung::neu();
            let (planner, target) = if adresse == u8::MAX {
                global_plan()
            } else {
                live_plan()
            };
            let mut routing = EreignisRouting::neu(&[(target, Stimme::Kick)]).unwrap();
            if let Some(ziel) = ziel {
                routing = routing
                    .binde_parameter_an(ParameterHandle(9), target, ziel)
                    .unwrap();
            }
            leitung
                .dienst
                .as_ref()
                .unwrap()
                .aktiviere_mit_routing(adresse, planner, routing, 0)
                .unwrap();
            let empfaenger = leitung.empfaenger.as_mut().unwrap();
            let mut mit_ereignis = None;
            // Der Anschlag liegt bei Frame 1024, also im dritten Block.
            for _ in 0..3 {
                empfaenger.beginne_block(512);
                let beruehrt = empfaenger.beruehrte_kanaele();
                if empfaenger.hat_ereignisse() {
                    mit_ereignis = Some(beruehrt);
                } else {
                    assert_eq!(beruehrt, 0, "ohne Ereignis ist kein Kanal beruehrt");
                }
                for offset in 0..512 {
                    empfaenger.wende_an(offset, |_, _, _, _| {});
                }
            }
            leitung.herunterfahren();
            mit_ereignis.expect("der Plan schlaegt an")
        };
        assert_eq!(maske(u8::MAX, None), 0, "der globale Sequenzer");
        assert_eq!(maske(0, None), 0b1, "Deck A");
        assert_eq!(maske(2, None), 0b100, "Deck C");
        assert_eq!(
            maske(u8::MAX, Some(AutomationsZiel::KanalFader { deck: 5 })),
            0b10_0000,
            "eine globale Fahrt auf den Fader von Deck F"
        );
        assert_eq!(
            maske(1, Some(AutomationsZiel::KanalSend { deck: 3 })),
            0b1010,
            "Deck B mit einer Fahrt auf den Send von Deck D"
        );
        // Kontrolle: Eine Bindung an eine Stimme ist kein Kanal.
        assert_eq!(maske(u8::MAX, Some(AutomationsZiel::StimmeGain)), 0);

        // Endet das Paket im Block, zaehlt auch, was das folgende bewegen kann; reicht es darueber hinaus, nicht.
        for (frames, erwartet) in [(960usize, 0b1_0001u16), (480, 0b1)] {
            let (mut steuer, mut empfaenger, planstatus, stand) =
                rohe_testzeitlinie(EREIGNISSE_PRO_PAKET);
            let (mut planner, target) = live_plan();
            for (start, kanaele) in [(0, 0u16), (u64::from(PLAN_FRAMES), 1 << 4)] {
                let mut paket = PlanPaket::leer(0);
                planner
                    .plan_block(start, PLAN_FRAMES, &mut paket.payload)
                    .unwrap();
                paket.stream_epoche = stand.stream_epoche;
                paket.zeitlinien_epoche = 1;
                paket.kanaele = kanaele;
                paket.routing = EreignisRouting::neu(&[(target, Stimme::Kick)]).unwrap();
                assert!(steuer.bereit.push(paket).is_ok());
            }
            steuer.aktiv_ab.store(0, Ordering::Release);
            planstatus.store(planstatus_aktiv(1), Ordering::Release);
            empfaenger.beginne_block(frames);
            assert!(empfaenger.hat_ereignisse());
            assert_eq!(
                empfaenger.beruehrte_kanaele(),
                erwartet,
                "Block aus {frames} Frames"
            );
        }
    }

    /// Kommt ein Planpaket erst mitten im Block an, gilt kein Kanal als unberuehrt. Der Frameweg nimmt es noch in
    /// diesem Block; seine Faderfahrt traefe sonst einen Kanal, der steht oder dessen Teilblock schon gerechnet ist.
    #[test]
    fn ein_paket_mitten_im_block_weckt_vorsorglich_alle_kanaele() {
        for (frames, erwartet) in [(960usize, u16::MAX), (512, 0b1)] {
            let (mut steuer, mut empfaenger, planstatus, stand) =
                rohe_testzeitlinie(EREIGNISSE_PRO_PAKET);
            let (mut planner, target) = live_plan();
            let mut paket = |start: u64, kanaele: u16| {
                let mut paket = PlanPaket::leer(0);
                planner
                    .plan_block(start, PLAN_FRAMES, &mut paket.payload)
                    .unwrap();
                paket.stream_epoche = stand.stream_epoche;
                paket.zeitlinien_epoche = 1;
                paket.kanaele = kanaele;
                paket.routing = EreignisRouting::neu(&[(target, Stimme::Kick)]).unwrap();
                paket
            };
            assert!(steuer.bereit.push(paket(0, 0)).is_ok());
            steuer.aktiv_ab.store(0, Ordering::Release);
            planstatus.store(planstatus_aktiv(1), Ordering::Release);
            empfaenger.beginne_block(frames);
            assert!(empfaenger.hat_ereignisse());
            assert_eq!(empfaenger.beruehrte_kanaele(), erwartet, "{frames} Frames");
            // Der Planungsfaden kommt nach, waehrend der Block schon rechnet.
            for offset in 0..frames as u32 {
                if offset == 300 {
                    assert!(
                        steuer
                            .bereit
                            .push(paket(u64::from(PLAN_FRAMES), 1 << 4))
                            .is_ok()
                    );
                }
                empfaenger.wende_an(offset, |_, _, _, _| {});
            }
            let genommen = empfaenger.zeitlinien[0]
                .aktuell
                .as_ref()
                .is_some_and(|paket| paket.kanaele == 1 << 4);
            assert_eq!(
                genommen,
                frames > PLAN_FRAMES as usize,
                "das spaete Paket spielt genau dann in diesem Block, wenn der Plan nicht reichte"
            );
        }
    }

    #[test]
    fn audio_exakter_offset_ist_im_echten_mixerblock_hoerbar() {
        let mut leitung = TestLeitung::neu();
        let (planner, target) = global_plan();
        leitung
            .dienst
            .as_ref()
            .unwrap()
            .aktiviere(u8::MAX, planner, &[(target, Stimme::Kick)])
            .unwrap();
        let mut mixer = crate::audio::Mixer::neu(RATE as f32);

        let mut vorlauf = vec![0.0f32; 960 * 2];
        let empfaenger = leitung.empfaenger.as_mut().unwrap();
        empfaenger.beginne_block(960);
        mixer.rendere_mit_bussen_ereignissen(&mut vorlauf, 2, None, None, Some(empfaenger));
        assert!(vorlauf.iter().all(|sample| *sample == 0.0));

        let mut block = vec![0.0f32; 480 * 2];
        let empfaenger = leitung.empfaenger.as_mut().unwrap();
        empfaenger.beginne_block(480);
        mixer.rendere_mit_bussen_ereignissen(&mut block, 2, None, None, Some(empfaenger));
        let offset = 64usize;
        assert!(block[..offset * 2].iter().all(|sample| *sample == 0.0));
        assert!(
            block[offset * 2..]
                .iter()
                .any(|sample| sample.abs() > 1.0e-6),
            "der Trigger am absoluten Frame 1024 muss im zweiten Hostblock klingen"
        );
        leitung.herunterfahren();
    }

    #[test]
    fn audio_fremde_stream_epoche_kann_nie_erklingen() {
        let stand = Arc::new(EreignisStand::neu(77));
        let (mut bereit_tx, bereit_rx) = RingBuffer::new(2);
        let (rueck_tx, mut rueck_rx) = RingBuffer::new(2);
        let (park_tx, _park_rx) = RingBuffer::new(1);
        let planstatus = Arc::new(AtomicU64::new(planstatus_aktiv(3)));
        let aktiv_ab = Arc::new(AtomicU64::new(0));
        let (mut planner, target) = live_plan();
        let mut paket = PlanPaket::leer(0);
        planner
            .plan_block(0, PLAN_FRAMES, &mut paket.payload)
            .unwrap();
        paket.stream_epoche = 76;
        paket.zeitlinien_epoche = 3;
        paket.routing = EreignisRouting::neu(&[(target, Stimme::Kick)]).unwrap();
        bereit_tx.push(paket).unwrap();

        let zeitlinie = AudioZeitlinie {
            adresse: 0,
            bereit: bereit_rx,
            ruecklauf: rueck_tx,
            park_ring: park_tx,
            planstatus,
            aktiv_ab,
            aktuell: None,
            ereignis_index: 0,
            parkplatz: None,
            letzte_aktive_epoche: 0,
            block_status: PLANSTATUS_INAKTIV,
            unterlauf_in_diesem_block: false,
        };
        let mut empfaenger = EreignisEmpfaenger {
            freigegebene_epochen: None,
            zeitlinien: vec![zeitlinie],
            stand,
            block_start: 0,
            block_frames: 0,
            block_versatz: [0; ZEITLINIEN],
            ereignis_zeitlinien: [0; ZEITLINIEN],
            ereignis_anzahl: 0,
            reset_zeitlinien: [0; ZEITLINIEN],
            reset_anzahl: 0,
            aktive_zeitlinien: [0; ZEITLINIEN],
            aktive_anzahl: 0,
        };
        empfaenger.beginne_block(usize::try_from(PLAN_FRAMES).unwrap());
        let mut angewendet = 0;
        for offset in 0..PLAN_FRAMES {
            empfaenger.wende_an(offset, |_, _, _, _| angewendet += 1);
        }
        assert_eq!(angewendet, 0);
        assert!(
            rueck_rx.pop().is_ok(),
            "fremdes Paket muss zur Steuerseite zurueck"
        );
    }

    #[test]
    fn audio_voller_return_ring_nutzt_ring_und_lokalen_parkplatz() {
        let stand = EreignisStand::neu(1);
        let (_bereit_tx, bereit_rx) = RingBuffer::new(1);
        let (rueck_tx, mut rueck_rx) = RingBuffer::new(1);
        let (park_tx, mut park_rx) = RingBuffer::new(1);
        let mut zeitlinie = AudioZeitlinie {
            adresse: 0,
            bereit: bereit_rx,
            ruecklauf: rueck_tx,
            park_ring: park_tx,
            planstatus: Arc::new(AtomicU64::new(PLANSTATUS_INAKTIV)),
            aktiv_ab: Arc::new(AtomicU64::new(u64::MAX)),
            aktuell: None,
            ereignis_index: 0,
            parkplatz: None,
            letzte_aktive_epoche: 0,
            block_status: PLANSTATUS_INAKTIV,
            unterlauf_in_diesem_block: false,
        };
        zeitlinie.gib_zurueck(PlanPaket::leer(0), &stand);
        zeitlinie.gib_zurueck(PlanPaket::leer(0), &stand);
        zeitlinie.gib_zurueck(PlanPaket::leer(0), &stand);
        assert!(zeitlinie.parkplatz.is_some());
        let erstes = rueck_rx.pop().unwrap();
        zeitlinie.leere_parkplatz(&stand);
        let drittes = rueck_rx.pop().unwrap();
        let zweites = park_rx.pop().unwrap();
        assert_eq!(erstes.payload.capacity(), EREIGNISSE_PRO_PAKET);
        assert_eq!(zweites.payload.capacity(), EREIGNISSE_PRO_PAKET);
        assert_eq!(drittes.payload.capacity(), EREIGNISSE_PRO_PAKET);
        assert_eq!(stand.standbild().rueckgabe_parkierungen, 2);
    }

    #[test]
    fn audio_echter_callbackpfad_alloziert_und_freigibt_nichts() {
        use crate::haufenzaehler;

        let stand = Arc::new(EreignisStand::neu(1));
        let (mut bereit_tx, bereit_rx) = RingBuffer::new(3);
        let (rueck_tx, mut rueck_rx) = RingBuffer::new(1);
        let (park_tx, mut park_rx) = RingBuffer::new(1);
        let planstatus = Arc::new(AtomicU64::new(planstatus_aktiv(7)));
        let aktiv_ab = Arc::new(AtomicU64::new(0));
        let (mut planner, target) = global_plan();
        let routing = EreignisRouting::neu(&[(target, Stimme::Kick)]).unwrap();

        // Drei Nutzlasten reichen ueber zwei Plangrenzen. Ruecklauf und
        // Ruecklaufparkplatz fassen je nur eine: Beim dritten Ruecklauf muss
        // der Callback das Paket in seiner eigenen Notablage behalten.
        for start in [0, u64::from(PLAN_FRAMES), 2 * u64::from(PLAN_FRAMES)] {
            let mut paket = PlanPaket::leer(u8::MAX);
            planner
                .plan_block(start, PLAN_FRAMES, &mut paket.payload)
                .unwrap();
            paket.stream_epoche = 1;
            paket.zeitlinien_epoche = 7;
            paket.routing = routing;
            bereit_tx.push(paket).unwrap();
        }

        let zeitlinie = AudioZeitlinie {
            adresse: u8::MAX,
            bereit: bereit_rx,
            ruecklauf: rueck_tx,
            park_ring: park_tx,
            planstatus,
            aktiv_ab,
            aktuell: None,
            ereignis_index: 0,
            parkplatz: None,
            letzte_aktive_epoche: 0,
            block_status: PLANSTATUS_INAKTIV,
            unterlauf_in_diesem_block: false,
        };
        let mut empfaenger = EreignisEmpfaenger {
            freigegebene_epochen: None,
            zeitlinien: vec![zeitlinie],
            stand: Arc::clone(&stand),
            block_start: 0,
            block_frames: 0,
            block_versatz: [0; ZEITLINIEN],
            ereignis_zeitlinien: [0; ZEITLINIEN],
            ereignis_anzahl: 0,
            reset_zeitlinien: [0; ZEITLINIEN],
            reset_anzahl: 0,
            aktive_zeitlinien: [0; ZEITLINIEN],
            aktive_anzahl: 0,
        };
        let mut mixer = crate::audio::Mixer::neu(RATE as f32);
        let mut puffer = vec![0.0f32; 512 * 2];

        // Mixer-DSP und threadlokalen Messzaehler vor der Messung wecken.
        mixer.rendere_mit_bussen_ereignissen(&mut puffer[..2], 2, None, None, None);
        haufenzaehler::nullen();

        let mut hoerbar = false;
        for frames in [480usize, 128, 512, 416, 1] {
            let block = &mut puffer[..frames * 2];
            block.fill(0.0);
            empfaenger.beginne_block(frames);
            mixer.rendere_mit_bussen_ereignissen(block, 2, None, None, Some(&mut empfaenger));
            hoerbar |= block.iter().any(|sample| sample.abs() > 1.0e-6);
        }

        let allokationen = haufenzaehler::rufe();
        let bytes = haufenzaehler::gezaehlt();
        let freigaben = haufenzaehler::freigegeben();
        let parkierungen = stand.standbild().rueckgabe_parkierungen;
        let hatte_lokalen_parkbesitz = empfaenger.zeitlinien[0].parkplatz.is_some();

        // Ab hier liegt die Messung fest. Die manuell absichtlich gefuellten
        // Rueckwege werden vor Assertions geleert, damit selbst ein Panic nie
        // im Destruktor auf einen Test-Consumer warten kann.
        while rueck_rx.pop().is_ok() {}
        while park_rx.pop().is_ok() {}
        empfaenger.zeitlinien[0].leere_parkplatz(&stand);
        while rueck_rx.pop().is_ok() {}
        assert_eq!(
            allokationen, 0,
            "echter Callbackpfad: {allokationen} Anforderungen, {bytes} Byte"
        );
        assert_eq!(bytes, 0);
        assert_eq!(
            freigaben, 0,
            "echter Callbackpfad gab {freigaben} Byte frei"
        );
        assert!(hoerbar, "das vorgeplante Ereignis muss im Mixer ankommen");
        assert_eq!(parkierungen, 2);
        assert!(
            hatte_lokalen_parkbesitz,
            "das dritte Paket muss bei vollen Ruecklaufringen im Callback gebunden bleiben"
        );
    }

    #[test]
    fn audio_unterlauf_zaehlt_genau_einmal_je_aktivem_hostblock() {
        let stand = Arc::new(EreignisStand::neu(1));
        let (_bereit_tx, bereit_rx) = RingBuffer::new(1);
        let (rueck_tx, _rueck_rx) = RingBuffer::new(1);
        let (park_tx, _park_rx) = RingBuffer::new(1);
        let planstatus = Arc::new(AtomicU64::new(planstatus_aktiv(4)));
        let aktiv_ab = Arc::new(AtomicU64::new(0));
        let zeitlinie = AudioZeitlinie {
            adresse: 0,
            bereit: bereit_rx,
            ruecklauf: rueck_tx,
            park_ring: park_tx,
            planstatus: Arc::clone(&planstatus),
            aktiv_ab,
            aktuell: None,
            ereignis_index: 0,
            parkplatz: None,
            letzte_aktive_epoche: 0,
            block_status: PLANSTATUS_INAKTIV,
            unterlauf_in_diesem_block: false,
        };
        let mut empfaenger = EreignisEmpfaenger {
            freigegebene_epochen: None,
            zeitlinien: vec![zeitlinie],
            stand: Arc::clone(&stand),
            block_start: 0,
            block_frames: 0,
            block_versatz: [0; ZEITLINIEN],
            ereignis_zeitlinien: [0; ZEITLINIEN],
            ereignis_anzahl: 0,
            reset_zeitlinien: [0; ZEITLINIEN],
            reset_anzahl: 0,
            aktive_zeitlinien: [0; ZEITLINIEN],
            aktive_anzahl: 0,
        };

        empfaenger.beginne_block(128);
        for offset in 0..128 {
            empfaenger.wende_an(offset, |_, _, _, _| {});
        }
        assert_eq!(stand.standbild().plan_unterlaeufe, 1);

        empfaenger.beginne_block(480);
        for offset in 0..480 {
            empfaenger.wende_an(offset, |_, _, _, _| {});
        }
        assert_eq!(stand.standbild().plan_unterlaeufe, 2);

        planstatus.store(PLANSTATUS_INAKTIV, Ordering::Release);
        empfaenger.beginne_block(960);
        assert_eq!(
            stand.standbild().plan_unterlaeufe,
            2,
            "eine inaktive Zeitlinie darf keinen Planunterlauf melden"
        );
    }

    #[test]
    fn audio_unbekannter_automationshandle_bleibt_ungebunden() {
        let target = ObjectHandle(4);
        let gain = ParameterHandle(2);
        let fremd = ParameterHandle(3);
        let routing = EreignisRouting::neu(&[(target, Stimme::Bass)])
            .unwrap()
            .binde_parameter(gain, AutomationsZiel::StimmeGain)
            .unwrap();
        assert_eq!(routing.stimme(target), Some(Stimme::Bass));
        assert_eq!(
            routing.automationsziel(gain, target),
            Some(AutomationsZiel::StimmeGain)
        );
        assert_eq!(routing.automationsziel(fremd, target), None);
    }

    /// Zweiunddreissig Ziele gehen, das dreiunddreissigste nicht.
    ///
    /// Das Routing ist das Array, in dem die Decke im Ereignisweg steht. Die Grenzfälle
    /// 17, 32, 33 und 64 finden ihre Stimme; ein 65. Ziel wird als `ZuVieleRouten`
    /// abgewiesen, bevor ein Paket entsteht — nicht still abgeschnitten.
    #[test]
    fn routing_traegt_vierundsechzig_stimmen_und_weist_die_fuenfundsechzigste_ab() {
        let routen: Vec<(ObjectHandle, Stimme)> = (0..MAX_STIMMEN)
            .map(|i| (ObjectHandle(100 + i as u32), Stimme::von_index(i)))
            .collect();
        assert_eq!(routen.len(), 64, "die Decke ist 64 Stimmen");
        let routing = EreignisRouting::neu(&routen).expect("64 Ziele passen");
        for nummer in [1usize, 16, 17, 31, 32, 33, 63, 64] {
            assert_eq!(
                routing.stimme(ObjectHandle(100 + nummer as u32 - 1)),
                Some(Stimme::von_index(nummer - 1)),
                "Spur {nummer}"
            );
        }
        let mut zu_viele = routen.clone();
        zu_viele.push((ObjectHandle(999), Stimme::Kick));
        assert!(matches!(
            EreignisRouting::neu(&zu_viele),
            Err(EreignisFehler::ZuVieleRouten)
        ));
    }

    /// Zwei Decks, dieselbe Spur namens `fader`.
    ///
    /// Der Parameterhandle kommt aus dem Namen und ist fuer beide
    /// derselbe; erst das Ziel des Ereignisses trennt sie. Ohne die
    /// Zielbindung landeten beide Fahrten auf demselben Kanal.
    #[test]
    fn kanalbindung_trennt_zwei_decks_an_demselben_parameternamen() {
        let deck_a = ObjectHandle(7);
        let deck_b = ObjectHandle(8);
        let fader = ParameterHandle(1);
        let gain = ParameterHandle(2);
        let routing = EreignisRouting::neu(&[])
            .unwrap()
            .binde_parameter(gain, AutomationsZiel::StimmeGain)
            .unwrap()
            .binde_parameter_an(fader, deck_a, AutomationsZiel::KanalFader { deck: 0 })
            .unwrap()
            .binde_parameter_an(fader, deck_b, AutomationsZiel::KanalSend { deck: 1 })
            .unwrap();
        assert_eq!(
            routing.automationsziel(fader, deck_a),
            Some(AutomationsZiel::KanalFader { deck: 0 })
        );
        assert_eq!(
            routing.automationsziel(fader, deck_b),
            Some(AutomationsZiel::KanalSend { deck: 1 })
        );
        // Kontrolle: ein drittes Ziel hat keine Kanalbindung - und weil
        // `fader` nirgends frei gebunden ist, bewegt es nichts.
        assert_eq!(routing.automationsziel(fader, ObjectHandle(9)), None);
        // Die freie Bindung gilt dagegen weiter fuer jedes Ziel.
        assert_eq!(
            routing.automationsziel(gain, ObjectHandle(9)),
            Some(AutomationsZiel::StimmeGain)
        );
        // Und dasselbe Paar zweimal ist ein Fehler, nicht ein Ueberschreiben.
        assert!(
            routing
                .binde_parameter_an(fader, deck_a, AutomationsZiel::KanalFader { deck: 0 })
                .is_err()
        );
    }

    #[test]
    fn audio_planungsdienst_wird_vor_und_nach_streamende_gejoint() {
        let mut a = TestLeitung::neu();
        let stand_a = Arc::clone(&a.stand);
        a.herunterfahren();
        assert!(stand_a.standbild().dienst_beendet);

        // AudioHandle faellt zuerst; der Dienst wartet gebunden auf den
        // nachfolgenden Stream-Drop und wird danach gejoint.
        //
        // Die Aussage "der Drop wartet nicht auf das laufende Audiogeraet" haengt an
        // keiner Uhr: Solange der Empfaenger lebt, setzt niemand `audio_beendet`; ein
        // Drop, der auf das Geraet wartete, kaeme also nie zurueck (Frist 10 s statt
        // Haenger), und ein Drop, der den Dienst selbst joint, liesse keinen Griff in der
        // Ablage.
        let mut dauern = Vec::new();
        for _ in 0..3 {
            dauern.push(dienst_drop_bei_laufendem_geraet());
        }
        let kuerzeste = dauern.iter().min().copied().unwrap();
        assert!(
            kuerzeste < Duration::from_millis(50),
            "Handle-Drop darf nicht auf das laufende Audiogeraet warten: \
             in keinem von drei Laeufen unter 50 ms ({dauern:?})"
        );
    }

    /// Ein Lauf von `audio_planungsdienst_wird_vor_und_nach_streamende_gejoint`
    /// bei laufendem Stream: Gibt die Dauer des Drops (im Faden gemessen) zurueck
    /// und prueft die uhrfreien Aussagen.
    fn dienst_drop_bei_laufendem_geraet() -> Duration {
        let beenden = Arc::new(AtomicBool::new(false));
        let aufbau = starte(Arc::clone(&beenden)).unwrap();
        let stand_b = Arc::clone(aufbau.dienst.stand());
        let audio_beendet = Arc::clone(&aufbau.audio_beendet);
        let thread_ablage = Arc::clone(&aufbau.thread_ablage);
        let dienst = aufbau.dienst;
        let (fertig_tx, fertig_rx) = mpsc::channel();
        let dienst_drop = std::thread::spawn(move || {
            let beginn = std::time::Instant::now();
            drop(dienst);
            let _ = fertig_tx.send(beginn.elapsed());
        });
        let ergebnis = fertig_rx.recv_timeout(Duration::from_secs(10));
        // Griff in der Ablage, Dienst laeuft: beides vor dem Ende des Streams lesen.
        let griff_abgelegt = thread_ablage
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
            .is_some();
        let dienst_lief = !stand_b.standbild().dienst_beendet;
        // Erst jetzt faellt der Stream - auch im Fehlerfall, damit ein
        // wartender Drop zurueckkommt und der Test nicht haengt.
        drop(aufbau.empfaenger);
        audio_ist_beendet(&audio_beendet, &beenden, &thread_ablage);
        dienst_drop.join().unwrap();
        let dauer = ergebnis.unwrap_or_else(|_| {
            panic!(
                "Handle-Drop kam nach 10 s nicht zurueck, solange der Stream lebte: \
                 er wartet auf das laufende Audiogeraet"
            )
        });
        assert!(
            griff_abgelegt,
            "der Drop hat den Planungsdienst nicht in die Ablage gelegt (selbst gejoint?)"
        );
        assert!(dienst_lief, "der Dienst endete vor dem Stream");
        assert!(stand_b.standbild().dienst_beendet);
        dauer
    }
    /// Reale Patternnoten durch echte Planpakete, neu gebundene Handles und
    /// Mixer/Kanal/Cue/Booth. Audio-Dateiclipstart hat hier selbst kein PCM;
    /// diese Probe behauptet darum keine Dateiclip-/Exportgleichheit.
    #[test]
    fn entkoppelte_patternquelle_hat_identisches_geroutetes_pcm() {
        use crate::commands::{AudioBefehl, SeqBefehl, Seqadresse};
        use crate::deck::DeckId;
        use crate::projekt::bearbeitung::{Strukturwunsch, strukturieren};
        use crate::projekt::navigation::Instanzschritt;
        use crate::projekt::{ClipContent, MusicalTime, ObjectId, TrackContent};
        fn skaliere(t: &mut MusicalTime) {
            *t = MusicalTime::from_quarters(t.quarters() / 128.0).unwrap();
        }
        let mut p = crate::projekt::navigation::tests::testprojekt();
        for a in &mut p.arrangements {
            skaliere(&mut a.length);
            for marker in &mut a.markers {
                skaliere(&mut marker.at);
            }
            for region in &mut a.regions {
                skaliere(&mut region.start);
                skaliere(&mut region.end);
            }
        }
        for c in &mut p.clips {
            skaliere(&mut c.start);
            skaliere(&mut c.duration);
            match &mut c.content {
                ClipContent::Arrangement { offset, .. } | ClipContent::Pattern { offset, .. } => {
                    skaliere(offset)
                }
                _ => {}
            }
        }
        for pattern in &mut p.patterns {
            skaliere(&mut pattern.length);
            for n in &mut pattern.notes {
                skaliere(&mut n.start);
                skaliere(&mut n.duration);
                if let Some(original) = &mut n.original_start {
                    skaliere(original);
                }
            }
            // Mehr simultane Toene als der begrenzte Stimmenpool: Die ID-
            // Reihenfolge darf beim Kopieren das Voice-Stealing nicht kippen.
            let template = pattern.notes[0].clone();
            for index in 0..12 {
                let mut n = template.clone();
                n.id = ObjectId(format!("pcm-note:{index:02}"));
                n.pitch = 48 + index;
                n.velocity = 55 + index * 4;
                pattern.notes.push(n);
            }
        }
        let mut getrennt = p.clone();
        strukturieren(
            &mut getrennt,
            &Strukturwunsch::Entkoppeln {
                pfad: vec![
                    Instanzschritt {
                        clip: ObjectId("aussen".into()),
                        wiederholung: 1,
                    },
                    Instanzschritt {
                        clip: ObjectId("gruppe".into()),
                        wiederholung: 0,
                    },
                ],
            },
        )
        .unwrap();

        fn pcm(p: &crate::projekt::Project, bloecke: &[usize]) -> (Vec<f32>, Vec<f32>, Vec<f32>) {
            let plan = compile_project(p, RATE).unwrap();
            let binds: Vec<_> = p
                .tracks
                .iter()
                .filter(|t| matches!(t.content, TrackContent::Instrument { .. }))
                .map(|t| (plan.registry.handle(&t.id).unwrap(), Stimme::Bass))
                .collect();
            let routing = EreignisRouting::neu(&binds).unwrap();
            let mut planner = BlockPlanner::new(plan.global_arrangement).unwrap();
            let (mut steuer, mut empfaenger, status, stand) =
                rohe_testzeitlinie(EREIGNISSE_PRO_PAKET);
            steuer.adresse = u8::MAX;
            empfaenger.zeitlinien[0].adresse = u8::MAX;
            steuer.aktiv_ab.store(0, Ordering::Release);
            for index in 0..3 {
                let mut paket = steuer.frei.pop().unwrap();
                let start = index as u64 * u64::from(PLAN_FRAMES);
                planner
                    .plan_block(start, PLAN_FRAMES, &mut paket.payload)
                    .unwrap();
                paket.adresse = u8::MAX;
                paket.stream_epoche = 1;
                paket.zeitlinien_epoche = 7;
                paket.routing = routing;
                steuer.bereit.push(paket).unwrap();
            }
            status.store(planstatus_aktiv(7), Ordering::Release);
            let mut mixer = crate::audio::Mixer::neu(RATE as f32);
            mixer.cue_einschalten();
            mixer.booth_einschalten();
            for befehl in [
                SeqBefehl::Ziel(Some(DeckId::A)).an(Seqadresse::Global),
                AudioBefehl::DeckGainDb(DeckId::A, -3.0),
                AudioBefehl::MasterGainDb(-6.0),
                AudioBefehl::Crossfader { a: 0.25, b: 0.75 },
                AudioBefehl::Pfl(DeckId::A, true),
            ] {
                let _ = mixer.befehl(befehl);
            }
            let mut master = Vec::new();
            let mut cue = Vec::new();
            let mut booth = Vec::new();
            for &frames in bloecke {
                let mut m = vec![0.0; frames * 2];
                let mut c = vec![0.0; frames * 2];
                let mut b = vec![0.0; frames * 2];
                empfaenger.beginne_block(frames);
                mixer.rendere_mit_bussen_ereignissen(
                    &mut m,
                    2,
                    Some(&mut c),
                    Some(&mut b),
                    Some(&mut empfaenger),
                );
                master.extend(m);
                cue.extend(c);
                booth.extend(b);
            }
            let unterlaeufe = stand.standbild().plan_unterlaeufe;
            drop(empfaenger);
            drop(steuer);
            assert_eq!(unterlaeufe, 0);
            (master, cue, booth)
        }
        for bloecke in [
            &[128, 480, 512, 416][..],
            &[1024, 512][..],
            &[64, 257, 1000, 215][..],
        ] {
            let vorher = pcm(&p, bloecke);
            let nachher = pcm(&getrennt, bloecke);
            for (weg, a, b) in [
                ("Master", &vorher.0, &nachher.0),
                ("Cue", &vorher.1, &nachher.1),
                ("Booth", &vorher.2, &nachher.2),
            ] {
                assert!(
                    a.iter().any(|x| x.abs() > 1.0e-6),
                    "{weg} muss tatsaechlich hoerbares Referenz-PCM enthalten"
                );
                assert!(a.iter().all(|x| x.is_finite()));
                assert_eq!(
                    a, b,
                    "{weg}: neues Pattern/Trackbinding muss Sample fuer Sample gleich bleiben bei {bloecke:?}"
                );
            }
        }
    }
    #[test]
    fn priorisierter_seqstop_haelt_und_alte_freigabe_neuer_plan_erklingt() {
        use crate::audio::callback::{AudioCallback, Aufnahmeabgriff};
        use crate::audio::eingang::Mithoerring;
        use crate::audio::engine::Abfall;
        use crate::audio::sendespeicher::Sendekern;
        use crate::audio::telemetrie::Telemetrie;
        use crate::commands::{AudioBefehl, SeqBefehl, Seqadresse};
        let (mut steuer, mut empfaenger, _status, stand) = rohe_testzeitlinie(EREIGNISSE_PRO_PAKET);
        steuer.adresse = u8::MAX;
        empfaenger.zeitlinien[0].adresse = u8::MAX;
        let (tx, rx) = RingBuffer::<AudioBefehl>::new(64);
        let kern = Sendekern::neu(tx, true);
        let transport = kern.transport_empfaenger().unwrap();
        let (muell_tx, _muell_rx) = RingBuffer::<Abfall>::new(4);
        let (_mithoer_tx, mithoer_rx) = RingBuffer::<Mithoerring>::new(2);
        let (auf_tx, _auf_rx) = RingBuffer::<f32>::new(1024);
        let tele = Arc::new(Telemetrie::default());
        let mut cb = AudioCallback::neu(
            RATE as f32,
            2,
            rx,
            muell_tx,
            mithoer_rx,
            Arc::clone(&tele),
            None,
            Aufnahmeabgriff {
                puffer: auf_tx,
                an: Arc::new(AtomicBool::new(false)),
                grenze: Arc::new(super::super::AufnahmeGrenze::default()),
                verworfen: Arc::new(AtomicU64::new(0)),
            },
        )
        .mit_ereignissen(empfaenger)
        .mit_transport(transport);
        let alt = kern.reserviere_planauftrag().unwrap();
        let (planner, target) = global_plan();
        let (antwort, empf) = mpsc::sync_channel(1);
        steuer.installiere(
            planner,
            EreignisRouting::neu(&[(target, Stimme::Kick)]).unwrap(),
            0,
            antwort,
        );
        assert!(steuer.fuelle(1, &stand));
        let epoche_alt = empf.recv().unwrap().unwrap();
        assert_eq!(
            kern.sende(SeqBefehl::Stop.an(Seqadresse::Global), 1),
            Some(true)
        );
        // Der alte Auftrag endet erst nach dem Stop. Seine Freigabe ist ungueltig.
        assert!(kern.plan_freigeben(u8::MAX, epoche_alt, alt));
        let mut block = [0.0f32; 512 * 2];
        crate::haufenzaehler::nullen();
        cb.fuelle(&mut block);
        let allokationen = crate::haufenzaehler::rufe();
        let freigaben = crate::haufenzaehler::freigegeben();
        assert_eq!((allokationen, freigaben), (0, 0));
        assert!(
            block.iter().all(|s| *s == 0.0),
            "alter Trigger darf nicht erklingen"
        );
        assert!(!tele.seq_laeuft.load(Ordering::Relaxed));
        assert_eq!(stand.standbild().plan_unterlaeufe, 0);

        let neu = kern.reserviere_planauftrag().unwrap();
        let (planner, target) = global_plan();
        let (antwort, empf) = mpsc::sync_channel(1);
        steuer.installiere(
            planner,
            EreignisRouting::neu(&[(target, Stimme::Kick)]).unwrap(),
            1024,
            antwort,
        );
        // Vorfuellsnapshot raeumt die alte, volle Epoche sicher zur Steuerseite.
        cb.fuelle(&mut block);
        assert!(steuer.sammle());
        assert!(steuer.fuelle(1, &stand));
        let epoche_neu = empf.recv().unwrap().unwrap();
        assert_ne!(epoche_alt, epoche_neu);
        assert!(kern.plan_freigeben(u8::MAX, epoche_neu, neu));
        cb.fuelle(&mut block);
        assert!(
            block.iter().any(|s| s.abs() > 1e-5),
            "neuer expliziter Plan startet echtes Instrument-PCM"
        );
        assert_eq!(stand.standbild().plan_unterlaeufe, 0);
        drop(cb);
        drop(steuer);
    }

    #[test]
    fn planungsdienst_ignoriert_verspaetete_aktivierung_und_deaktivierung() {
        let (steuer, empfaenger, status, stand) = rohe_testzeitlinie(EREIGNISSE_PRO_PAKET);
        let mut zeitlinien = vec![steuer];
        let (antwort, empf) = mpsc::sync_channel(1);
        bearbeite_befehl(
            DienstBefehl::Deaktiviere {
                adresse: 0,
                nummer: 9,
                antwort,
            },
            &mut zeitlinien,
            &stand,
        );
        assert!(empf.recv().unwrap().is_ok());
        let (planner, target) = live_plan();
        let (antwort, empf) = mpsc::sync_channel(1);
        bearbeite_befehl(
            DienstBefehl::Aktiviere(Box::new(Aktivierung {
                adresse: 0,
                nummer: 8,
                planner,
                routing: EreignisRouting::neu(&[(target, Stimme::Kick)]).unwrap(),
                antwort,
                nahtlos: None,
            })),
            &mut zeitlinien,
            &stand,
        );
        assert!(matches!(
            empf.recv().unwrap(),
            Err(EreignisFehler::Ueberholt)
        ));
        assert_eq!(status.load(Ordering::Acquire), PLANSTATUS_INAKTIV);
        let (planner, target) = live_plan();
        let (antwort, empf) = mpsc::sync_channel(1);
        bearbeite_befehl(
            DienstBefehl::Aktiviere(Box::new(Aktivierung {
                adresse: 0,
                nummer: 10,
                planner,
                routing: EreignisRouting::neu(&[(target, Stimme::Kick)]).unwrap(),
                antwort,
                nahtlos: None,
            })),
            &mut zeitlinien,
            &stand,
        );
        let vorlauf = status.load(Ordering::Acquire);
        assert!(planstatus_ist_vorfuellen(vorlauf));
        let (antwort, stopempf) = mpsc::sync_channel(1);
        bearbeite_befehl(
            DienstBefehl::Deaktiviere {
                adresse: 0,
                nummer: 9,
                antwort,
            },
            &mut zeitlinien,
            &stand,
        );
        assert!(matches!(
            stopempf.recv().unwrap(),
            Err(EreignisFehler::Ueberholt)
        ));
        assert_eq!(
            status.load(Ordering::Acquire),
            vorlauf,
            "alter Stop darf neueren Plan nicht zerstoeren"
        );
        assert!(zeitlinien[0].fuelle(1, &stand));
        assert!(empf.recv().unwrap().is_ok());
        drop(empfaenger);
        drop(zeitlinien);
    }

    /// Die erste Haelfte zuruecknehmen: Der Auftrag, der eine Zeitlinie installiert und nie freigegeben hat,
    /// nimmt sie wieder weg — der Dienst haelt danach nichts mehr an der Adresse. Kontrollen: Eine fremde
    /// Nummer nimmt nichts weg, und nach einer neueren Aktivierung gehoert die Adresse dieser — der alte Auftrag
    /// bekommt `Ueberholt`, der neue Plan bleibt stehen. Die Auftragsnummer der Adresse aendert das Verwerfen
    /// nicht: Ein Auftrag, der spaeter reserviert hat, wird nicht ueberholt.
    #[test]
    fn verwerfen_nimmt_nur_die_eigene_vorbereitete_zeitlinie_weg() {
        let (steuer, empfaenger, status, stand) = rohe_testzeitlinie(EREIGNISSE_PRO_PAKET);
        let mut zeitlinien = vec![steuer];
        let aktiviere = |zeitlinien: &mut Vec<SteuerZeitlinie>, nummer: u64| {
            let (planner, target) = live_plan();
            let (antwort, empf) = mpsc::sync_channel(1);
            bearbeite_befehl(
                DienstBefehl::Aktiviere(Box::new(Aktivierung {
                    adresse: 0,
                    nummer,
                    planner,
                    routing: EreignisRouting::neu(&[(target, Stimme::Kick)]).unwrap(),
                    antwort,
                    nahtlos: None,
                })),
                zeitlinien,
                &stand,
            );
            empf
        };
        let verwirf = |zeitlinien: &mut Vec<SteuerZeitlinie>, nummer: u64| {
            let (antwort, empf) = mpsc::sync_channel(1);
            bearbeite_befehl(
                DienstBefehl::Verwirf {
                    adresse: 0,
                    nummer,
                    antwort,
                },
                zeitlinien,
                &stand,
            );
            empf.recv().unwrap()
        };

        let _erste = aktiviere(&mut zeitlinien, 5);
        let vorlauf = status.load(Ordering::Acquire);
        assert!(planstatus_ist_vorfuellen(vorlauf));
        assert!(matches!(
            verwirf(&mut zeitlinien, 4),
            Err(EreignisFehler::Ueberholt)
        ));
        assert_eq!(
            status.load(Ordering::Acquire),
            vorlauf,
            "eine fremde Nummer nimmt nichts weg"
        );
        assert!(verwirf(&mut zeitlinien, 5).is_ok());
        assert_eq!(status.load(Ordering::Acquire), PLANSTATUS_INAKTIV);
        assert!(zeitlinien[0].aktiv.is_none());
        assert_eq!(
            zeitlinien[0].letzter_auftrag, 5,
            "das Verwerfen traegt keine neue Nummer ein"
        );

        // Ein Auftrag, der nach dem verworfenen reserviert hat, kommt ungehindert an ...
        let _zweite = aktiviere(&mut zeitlinien, 6);
        let neuer_vorlauf = status.load(Ordering::Acquire);
        assert!(planstatus_ist_vorfuellen(neuer_vorlauf));
        // ... und der alte Auftrag nimmt ihm nichts weg.
        assert!(matches!(
            verwirf(&mut zeitlinien, 5),
            Err(EreignisFehler::Ueberholt)
        ));
        assert_eq!(status.load(Ordering::Acquire), neuer_vorlauf);
        assert!(zeitlinien[0].aktiv.is_some());
        drop(empfaenger);
        drop(zeitlinien);
    }

    /// Das Projekt der Tauschtests bei 120 BPM und einem Takt: Kick auf den
    /// Vierteln, wahlweise ein Basston von Viertel 1 bis 3,5 und wahlweise
    /// ein zusaetzlicher Kick auf 3,25.
    ///
    /// Die Kennung der Zusatznote sortiert direkt vor die des Basstons.
    /// Mit ihr verschieben sich dessen Handle und alle dahinter um eins -
    /// der Fall, an dem ein Tausch ohne Kennungen eine fremde Stimme traefe.
    fn tauschprojekt(mit_bass: bool, mit_zusatz: bool) -> crate::projekt::Project {
        use crate::projekt::ObjectId;
        let viertel = |v: f64| MusicalTime::from_quarters(v).unwrap();
        let mut kick = vec![false; 16];
        for schritt in [0, 4, 8, 12] {
            kick[schritt] = true;
        }
        let mut bass = vec![false; 16];
        bass[4] = mit_bass;
        let raw = json!({
            "bpm": 120.0,
            "laeuft": true,
            "stimmen": 4,
            "muster": [kick, [], [], bass]
        });
        let mut projekt = migration::migrate(&raw, "tausch-nahtlos").unwrap();
        let global = projekt.global_sequencer.as_ref().unwrap();
        let (spuren, muster_id) = (
            global.track_ids.clone(),
            global.state.playing_pattern_id.clone(),
        );
        let muster = projekt
            .patterns
            .iter_mut()
            .find(|muster| muster.id == muster_id)
            .unwrap();
        if mit_bass {
            let ton = muster
                .notes
                .iter_mut()
                .find(|note| note.track_id == spuren[3])
                .expect("der Bass-Schritt ist eine Note auf der vierten Spur");
            ton.id = ObjectId("tausch-bass".into());
            ton.duration = viertel(2.5);
        }
        if mit_zusatz {
            let mut zusatz = muster
                .notes
                .iter()
                .find(|note| note.track_id == spuren[0])
                .unwrap()
                .clone();
            zusatz.id = ObjectId("tausch-bas".into());
            zusatz.start = viertel(3.25);
            zusatz.original_start = None;
            muster.notes.push(zusatz);
        }
        projekt
    }

    /// Planer samt Kennungen, Routing (Spur i auf Stimme i) und der Handle
    /// der Bass-Spur in diesem Kompilat.
    fn tauschplan(
        projekt: &crate::projekt::Project,
    ) -> (BlockPlanner, EreignisRouting, ObjectHandle) {
        let mut plan = compile_project(projekt, RATE).unwrap();
        let spuren = &projekt.global_sequencer.as_ref().unwrap().track_ids;
        let routen: Vec<_> = spuren
            .iter()
            .enumerate()
            .map(|(i, id)| (plan.registry.handle(id).unwrap(), Stimme::von_index(i)))
            .collect();
        let bass = plan.registry.handle(&spuren[3]).unwrap();
        let routing = EreignisRouting::neu(&routen).unwrap();
        let mut planner = BlockPlanner::new(plan.global_sequencer.take().unwrap()).unwrap();
        planner.merke_kennungen(Arc::new(plan.registry));
        (planner, routing, bass)
    }

    /// Das Tauschprojekt mit einer Gerätebahn (Filter der Bass-Spur, 300 → 3000 Hz über Viertel 0 bis 3,5) und einer
    /// Pegelbahn (0,5 auf Viertel 0, 0,25 auf Viertel 0,25) im klingenden Muster, beide ein- oder ausgeschaltet.
    fn bahnprojekt(an: bool) -> crate::projekt::Project {
        use crate::projekt::{AutomationLane, AutomationMode, AutomationPoint, ObjectId};
        let mut projekt = tauschprojekt(false, false);
        let global = projekt.global_sequencer.as_ref().unwrap();
        let spur = global.track_ids[3].clone();
        let muster_id = global.state.playing_pattern_id.clone();
        let bahn = |id: &str, parameter: &str, punkte: &[(f64, f64)]| AutomationLane {
            id: ObjectId(id.into()),
            target_id: spur.clone(),
            effect_id: None,
            parameter: parameter.into(),
            enabled: an,
            mode: AutomationMode::Read,
            points: punkte
                .iter()
                .enumerate()
                .map(|(k, &(viertel, value))| AutomationPoint {
                    id: ObjectId(format!("{id}:{k}")),
                    at: MusicalTime::from_quarters(viertel).unwrap(),
                    value,
                    curve: "linear".into(),
                })
                .collect(),
            rhythmus: None,
        };
        let fahrt = bahn(
            "probe:filter",
            "filter.baseHz",
            &[(0.0, 300.0), (3.5, 3000.0)],
        );
        let pegel = bahn("probe:pegel", "linearGain", &[(0.0, 0.5), (0.25, 0.25)]);
        let muster = projekt
            .patterns
            .iter_mut()
            .find(|m| m.id == muster_id)
            .unwrap();
        muster
            .automation_ids
            .extend([fahrt.id.clone(), pegel.id.clone()]);
        projekt.automation.extend([fahrt, pegel]);
        projekt
    }

    /// Der Übergabepunkt der Bahntests: mitten in der Strecke der Gerätebahn, hinter dem letzten Pegelpunkt.
    const TAUSCH_B: u64 = 28_672;

    /// Plant den alten Plan bis [`TAUSCH_B`], übernimmt seinen Lauf und gibt die Fahrten und Automationspunkte des
    /// ersten Blocks des Nachfolgers (Offset und Daten) samt der Zahl seiner Freigaben zurück.
    fn p5_tausch(alt_an: bool, neu_an: bool) -> (Vec<(u32, CallbackData)>, usize) {
        let (mut alt, _, _) = tauschplan(&bahnprojekt(alt_an));
        let mut payload = CallbackPayload::with_capacity(EREIGNISSE_PRO_PAKET);
        let mut frame = 0;
        while frame < TAUSCH_B {
            alt.plan_block(frame, PLAN_FRAMES, &mut payload).unwrap();
            frame += u64::from(PLAN_FRAMES);
        }
        let (mut neu, _, _) = tauschplan(&bahnprojekt(neu_an));
        assert!(matches!(neu.uebernimm_lauf(&mut alt), Ok(true)));
        let freigaben = neu.tausch_freigaben().len();
        neu.plan_block(TAUSCH_B, PLAN_FRAMES, &mut payload).unwrap();
        let bahnen = payload
            .events()
            .iter()
            .filter(|e| {
                matches!(
                    e.data,
                    CallbackData::Fahrt { .. } | CallbackData::Automation { .. }
                )
            })
            .map(|e| (e.sample_offset, e.data))
            .collect();
        (bahnen, freigaben)
    }

    /// Trägt der neue Plan eine Bahn wieder (Rückgängig), holt er ihre Strecke am Übergabepunkt auf, statt bis zu ihrem nächsten Punkt zu warten,
    /// und eine Pegelbahn ihren letzten Punkt. Kontrolle: Ohne geänderte Bahn ist der erste Block des Nachfolgers Ereignis für Ereignis der
    /// des ungestörten Plans.
    #[test]
    fn nahtloser_tausch_gleicht_die_bahnen_ab() {
        use crate::projekt::planung::{FAHRT_FREI, FAHRT_LINEAR};
        // Beide Bahnen gehen aus: je eine Freigabe am Übergabepunkt.
        let (aus, freigaben) = p5_tausch(true, false);
        assert_eq!(aus.len(), 2, "{aus:?}");
        assert!(
            aus.iter().all(
                |e| matches!(e, (0, CallbackData::Fahrt { kurve, .. }) if *kurve == FAHRT_FREI)
            ),
            "{aus:?}"
        );
        assert_eq!(
            freigaben, 2,
            "die Freigaben nennen ihr Ziel für die Bindung"
        );
        // Die Bahn geht wieder an: Strecke ab dem erreichten Anteil und der letzte Pegelpunkt, am Offset 0.
        let (an, freigaben) = p5_tausch(false, true);
        assert_eq!(freigaben, 0);
        let strecke = an.iter().find_map(|(offset, daten)| match daten {
            CallbackData::Fahrt {
                kurve, frames, t0, ..
            } if *kurve == FAHRT_LINEAR => Some((*offset, *frames, *t0)),
            _ => None,
        });
        let (offset, frames, t0) = strecke.expect("die Strecke wird aufgeholt");
        assert_eq!(offset, 0, "am Übergabepunkt, nicht am nächsten Punkt");
        assert_eq!(
            frames,
            84_000 - TAUSCH_B as u32,
            "die Restdauer der Strecke"
        );
        assert!((t0 - TAUSCH_B as f32 / 84_000.0).abs() < 1e-5, "{t0}");
        assert!(
            an.iter().any(|(offset, daten)| *offset == 0
                && matches!(daten, CallbackData::Automation { value, .. } if *value == 0.25)),
            "der letzte Pegelpunkt: {an:?}"
        );
        // Kontrolle: ohne geänderte Bahn nichts Zusätzliches.
        let (gleich, freigaben) = p5_tausch(true, true);
        assert_eq!(freigaben, 0);
        let (mut ungestoert, _, _) = tauschplan(&bahnprojekt(true));
        let mut payload = CallbackPayload::with_capacity(EREIGNISSE_PRO_PAKET);
        let mut frame = 0;
        while frame <= TAUSCH_B {
            ungestoert
                .plan_block(frame, PLAN_FRAMES, &mut payload)
                .unwrap();
            frame += u64::from(PLAN_FRAMES);
        }
        let soll: Vec<(u32, CallbackData)> = payload
            .events()
            .iter()
            .filter(|e| {
                matches!(
                    e.data,
                    CallbackData::Fahrt { .. } | CallbackData::Automation { .. }
                )
            })
            .map(|e| (e.sample_offset, e.data))
            .collect();
        assert_eq!(gleich, soll, "derselbe Block wie ohne Tausch");
        assert!(p5_tausch(false, false).0.is_empty());
    }

    #[test]
    fn ein_start_mitten_im_stueck_holt_den_pegel_nach() {
        let am_anfang = |an: bool, viertel: f64| -> Vec<f32> {
            let (mut planner, _, _) = tauschplan(&bahnprojekt(an));
            planner
                .seek(MusicalTime::from_quarters(viertel).unwrap())
                .unwrap();
            let mut payload = CallbackPayload::with_capacity(EREIGNISSE_PRO_PAKET);
            planner.plan_block(0, PLAN_FRAMES, &mut payload).unwrap();
            payload
                .events()
                .iter()
                .filter_map(|e| match e.data {
                    CallbackData::Automation { value, .. } if e.sample_offset == 0 => Some(value),
                    _ => None,
                })
                .collect()
        };
        for (viertel, soll) in [(0.125, 0.5), (0.25, 0.25), (1.0, 0.25), (3.0, 0.25)] {
            assert_eq!(
                am_anfang(true, viertel),
                [soll],
                "Start bei Viertel {viertel}"
            );
        }
        assert!(am_anfang(false, 1.0).is_empty(), "Kontrolle");
    }

    #[test]
    fn tausch_bindet_das_ziel_einer_freigabe() {
        let (mut steuer, mut empf, _, stand) = rohe_testzeitlinie(EREIGNISSE_PRO_PAKET);
        empf.transportkontrolle_einschalten();
        let filter = |projekt: &crate::projekt::Project| {
            compile_project(projekt, RATE)
                .unwrap()
                .registry
                .parameter_handle("filter.baseHz")
                .unwrap()
        };
        let ziel = AutomationsZiel::GeraetParam {
            index: 5,
            log: true,
            stufen: false,
        };
        let alt_projekt = bahnprojekt(true);
        let (planner, routing, bass) = tauschplan(&alt_projekt);
        let routing = routing
            .binde_parameter_an(filter(&alt_projekt), bass, ziel)
            .unwrap();
        let (tx, rx) = mpsc::sync_channel(1);
        steuer.installiere(planner, routing, 0, tx);
        steuer.fuelle(1, &stand);
        let epoche = rx.recv().unwrap().unwrap();
        empf.transport_freigeben(0, epoche);
        empf.beginne_block(256);
        for i in 0..256 {
            empf.wende_an(i, |_, _, _, _| {});
        }
        let neu_projekt = bahnprojekt(false);
        let (planner, routing_neu, bass_neu) = tauschplan(&neu_projekt);
        let filter_neu = filter(&neu_projekt);
        assert!(
            routing_neu.automationsziel(filter_neu, bass_neu).is_none(),
            "Kontrolle: das neue Routing kennt das Ziel nicht"
        );
        assert_eq!(
            steuer.uebernimm_nahtlos(planner, routing_neu, &stand).ok(),
            Some(epoche)
        );
        let aktiv = steuer.aktiv.as_ref().expect("aktiv");
        assert_eq!(
            aktiv.planner.tausch_freigaben().len(),
            2,
            "der Nachfolger gibt die Strecke und den Pegel frei"
        );
        assert_eq!(
            aktiv.routing.automationsziel(filter_neu, bass_neu),
            Some(ziel),
            "und ihr Ziel ist gebunden"
        );
    }

    #[test]
    fn versetzter_anfang_und_nahtloser_tempo_oder_laengenwechsel_behalten_dieselbe_musikalische_uhr()
     {
        fn lauf(wartebloecke: usize, tempo: bool) -> Vec<(MusicalTime, u64)> {
            let (mut steuer, mut empf, _, stand) = rohe_testzeitlinie(EREIGNISSE_PRO_PAKET);
            empf.transportkontrolle_einschalten();
            let projekt = tauschprojekt(false, false);
            let (planner, routing, _) = tauschplan(&projekt);
            let (tx, rx) = mpsc::sync_channel(1);
            steuer.installiere(planner, routing, 0, tx);
            steuer.fuelle(1, &stand);
            let epoche = rx.recv().unwrap().unwrap();
            for _ in 0..wartebloecke {
                empf.beginne_block(256);
            }
            empf.transport_freigeben(0, epoche);
            let mut positionen = Vec::new();
            for block in 0..160 {
                if block == 60 {
                    let mut neu = projekt.clone();
                    if tempo {
                        neu.tempo = crate::projekt::TempoMap::constant(150.0);
                        neu.global_sequencer.as_mut().unwrap().state.tempo_bpm = 150.0;
                    } else {
                        let id = neu
                            .global_sequencer
                            .as_ref()
                            .unwrap()
                            .state
                            .playing_pattern_id
                            .clone();
                        neu.patterns.iter_mut().find(|p| p.id == id).unwrap().length =
                            MusicalTime::from_quarters(8.0).unwrap();
                    }
                    let (planner, routing, _) = tauschplan(&neu);
                    assert_eq!(
                        steuer.uebernimm_nahtlos(planner, routing, &stand).ok(),
                        Some(epoche)
                    );
                }
                steuer.fuelle(1, &stand);
                empf.beginne_block(256);
                for i in 0..256 {
                    empf.wende_an(i, |_, _, _, _| {});
                }
                steuer.melde_position(&stand);
                let p = stand.standbild().positionen[0].unwrap();
                positionen.push((p.position, p.umlauf));
            }
            assert_eq!(stand.standbild().spaete_ereignisse, 0);
            assert_eq!(stand.standbild().plan_unterlaeufe, 0);
            positionen
        }
        for tempo in [false, true] {
            assert_eq!(lauf(0, tempo), lauf(64, tempo));
        }
    }

    /// Der gemeldete Durchlauf laeuft ueber einen Tausch weiter, auch wenn `umlauf` mit einer anderen Uhr neu
    /// beginnt: Nach ihm zeigt die Oberflaeche die Runde, die gerade klingt. Takt zu 96 000 Frames, der Tausch auf 150
    /// BPM nach anderthalb Durchlaeufen.
    #[test]
    fn der_gemeldete_durchlauf_ueberlebt_einen_tempotausch() {
        let (mut steuer, mut empf, _, stand) = rohe_testzeitlinie(EREIGNISSE_PRO_PAKET);
        empf.transportkontrolle_einschalten();
        let projekt = tauschprojekt(false, false);
        let (planner, routing, _) = tauschplan(&projekt);
        let (tx, rx) = mpsc::sync_channel(1);
        steuer.installiere(planner, routing, 0, tx);
        steuer.fuelle(1, &stand);
        let epoche = rx.recv().unwrap().unwrap();
        empf.transport_freigeben(0, epoche);
        let mut gemeldet = Vec::new();
        for block in 0..600 {
            if block == 300 {
                let mut neu = projekt.clone();
                neu.tempo = crate::projekt::TempoMap::constant(150.0);
                neu.global_sequencer.as_mut().unwrap().state.tempo_bpm = 150.0;
                let (planner, routing, _) = tauschplan(&neu);
                assert_eq!(
                    steuer.uebernimm_nahtlos(planner, routing, &stand).ok(),
                    Some(epoche)
                );
            }
            steuer.fuelle(1, &stand);
            empf.beginne_block(480);
            for i in 0..480 {
                empf.wende_an(i, |_, _, _, _| {});
            }
            steuer.melde_position(&stand);
            let p = stand.standbild().positionen[0].unwrap();
            gemeldet.push((p.durchlauf, p.umlauf));
        }
        assert!(
            gemeldet
                .windows(2)
                .all(|w| w[1].0 == w[0].0 || w[1].0 == w[0].0 + 1),
            "der Durchlauf steigt um eins oder steht"
        );
        assert_eq!(gemeldet[0], (0, 0));
        assert_eq!(
            gemeldet.last(),
            Some(&(3, 2)),
            "vier Runden sind angefangen; Kontrolle: `umlauf` begann am Tausch neu"
        );
    }

    /// Die Lage kommt mit den Ereignissen: 480er Bloecke gegen Pakete zu 512 Frames, der Anfang einmal sofort und
    /// einmal drei Bloecke spaeter, zweimal ueber das Schleifenende. In jedem Block nennt der Anker den Schlag, an
    /// dem dieser Block wirklich steht - ohne den Umweg ueber die Positionsmeldung des Plandienstes.
    #[test]
    fn jeder_block_kennt_seinen_schlag_im_lauf() {
        for wartebloecke in [0, 3] {
            let (mut steuer, mut empf, _, stand) = rohe_testzeitlinie(EREIGNISSE_PRO_PAKET);
            empf.transportkontrolle_einschalten();
            let (planner, routing, _) = tauschplan(&tauschprojekt(true, false));
            let (tx, rx) = mpsc::sync_channel(1);
            steuer.installiere(planner, routing, 0, tx);
            steuer.fuelle(1, &stand);
            let epoche = rx.recv().unwrap().unwrap();
            for _ in 0..wartebloecke {
                empf.beginne_block(480);
            }
            empf.transport_freigeben(0, epoche);
            for block in 0..450u32 {
                steuer.fuelle(1, &stand);
                empf.beginne_block(480);
                let mut lagen = Vec::new();
                empf.fuer_jede_lage(|adresse, e, frame, anker| {
                    lagen.push((adresse, e, frame, anker));
                });
                let [(adresse, e, frame, Some((schlag, ab)))] = lagen[..] else {
                    panic!("Block {block}: genau ein Sequenzer mit Anker, nicht {lagen:?}");
                };
                assert_eq!((adresse, e), (0, epoche));
                let lage = schlag + (frame as f64 - ab as f64) / 24_000.0;
                let soll = f64::from(block) * 480.0 / 24_000.0;
                assert!(
                    (lage - soll).abs() < 1e-9,
                    "Warten {wartebloecke}, Block {block}: Schlag {lage} statt {soll}"
                );
                for i in 0..480 {
                    empf.wende_an(i, |_, _, _, _| {});
                }
            }
            assert_eq!(stand.standbild().plan_unterlaeufe, 0);
        }
    }

    #[derive(Debug, Clone, Copy, PartialEq)]
    enum Tauschart {
        Keiner,
        Nahtlos,
        Ersetzen,
        /// Der neue wartet auf die naechste Eins.
        AufDerEins,
        /// Kein neuer Plan: Die Stelle zwischen zwei Ticks kreist.
        Kreis(i64, i64),
    }

    /// Rendert `frames` Frames in 256er-Hostbloecken durch den echten Mixer. Nach
    /// `tausch_nach` Frames wechselt der Plan von `erst` auf `dann`. Planungsdienst und
    /// Callback sind die echten; nur der Takt zwischen beiden ist hier von Hand, damit
    /// der Lauf Sample fuer Sample wiederholbar ist.
    fn rendere_mit_tausch(
        erst: &crate::projekt::Project,
        dann: &crate::projekt::Project,
        art: Tauschart,
        tausch_nach: u64,
        frames: u64,
    ) -> Vec<f32> {
        const HOST: usize = 256;
        let (mut steuer, mut empfaenger, _, stand) = rohe_testzeitlinie(EREIGNISSE_PRO_PAKET);
        steuer.adresse = u8::MAX;
        empfaenger.zeitlinien[0].adresse = u8::MAX;
        let (planner, routing, _) = tauschplan(erst);
        let (antwort, _empfang) = mpsc::sync_channel(1);
        steuer.installiere(planner, routing, 0, antwort);
        let mut mixer = crate::audio::Mixer::neu(RATE as f32);
        let mut pcm = Vec::with_capacity(frames as usize * 2);
        let mut gerendert = 0u64;
        let mut getauscht = art == Tauschart::Keiner;
        while gerendert < frames {
            if !getauscht && gerendert >= tausch_nach {
                let (mut planner, routing, _) = tauschplan(dann);
                match art {
                    Tauschart::Nahtlos => {
                        let epoche = steuer.aktiv.as_ref().unwrap().epoche;
                        let uebernommen = steuer.uebernimm_nahtlos(planner, routing, &stand);
                        assert_eq!(
                            uebernommen.ok(),
                            Some(epoche),
                            "ein klingender Plan muss sich nahtlos uebernehmen lassen - in seiner Epoche"
                        );
                    }
                    Tauschart::Ersetzen => {
                        let start = aufrunden_planframe(gerendert + 2 * u64::from(PLAN_FRAMES));
                        let viertel = start as f64 / f64::from(RATE) * 2.0;
                        planner
                            .seek(MusicalTime::from_quarters(viertel).unwrap())
                            .unwrap();
                        let (antwort, _empfang) = mpsc::sync_channel(1);
                        steuer.installiere(planner, routing, start, antwort);
                    }
                    Tauschart::AufDerEins => {
                        let (ende, _) = tokio::sync::oneshot::channel();
                        let art = Warteart::Neu {
                            kennung: 1,
                            takte: 1,
                            ende,
                        };
                        let antwort = steuer.nimm_warteauftrag(planner, routing, 0, art, &stand);
                        assert!(matches!(antwort, Warteantwort::Wartet { .. }));
                    }
                    Tauschart::Kreis(von, bis) => {
                        steuer.setze_kreis(Some((von, bis))).unwrap();
                    }
                    Tauschart::Keiner => {}
                }
                getauscht = true;
            }
            steuer.fuelle(1, &stand);
            let mut block = vec![0.0f32; HOST * 2];
            empfaenger.beginne_block(HOST);
            mixer.rendere_mit_bussen_ereignissen(&mut block, 2, None, None, Some(&mut empfaenger));
            pcm.extend(block);
            gerendert += HOST as u64;
        }
        assert!(getauscht, "der Tausch hat nicht stattgefunden");
        let bild = stand.standbild();
        drop(empfaenger);
        drop(steuer);
        if art != Tauschart::Ersetzen {
            assert_eq!(
                bild.plan_unterlaeufe, 0,
                "{art:?}: der Plan hatte eine Luecke"
            );
            assert_eq!(
                bild.spaete_ereignisse, 0,
                "{art:?}: Ereignisse kamen zu spaet"
            );
        }
        pcm
    }

    /// Der erste Frame, an dem zwei Laeufe auseinandergehen.
    fn erste_abweichung(a: &[f32], b: &[f32]) -> Option<usize> {
        assert_eq!(a.len(), b.len());
        a.iter()
            .zip(b)
            .position(|(x, y)| x != y)
            .map(|sample| sample / 2)
    }

    /// Wer im Lauf eine Note setzt, hoert den neuen Plan so, als haette er von Anfang
    /// an gespielt - Sample fuer Sample.
    ///
    /// Der Tausch faellt 640 Frames vor den Kick auf dem dritten Viertel, waehrend ein
    /// Basston und der Ausklang des zweiten Kicks klingen.
    #[test]
    fn tausch_nahtlos_klingt_wie_der_neue_plan_von_anfang_an() {
        const FRAMES: u64 = 144_000;
        const TAUSCH: u64 = 47_360;
        let alt = tauschprojekt(true, false);
        let neu = tauschprojekt(true, true);
        // Vorbedingung: Die neue Note verschiebt den Handle der Bass-Spur
        // oder ihrer Note - sonst pruefte der Test die Kennungen nicht.
        let ton = crate::projekt::ObjectId("tausch-bass".into());
        assert_ne!(
            compile_project(&alt, RATE)
                .unwrap()
                .registry
                .handle(&ton)
                .unwrap(),
            compile_project(&neu, RATE)
                .unwrap()
                .registry
                .handle(&ton)
                .unwrap(),
            "die Zusatznote muss die Handles hinter ihr verschieben"
        );

        let nur_alt = rendere_mit_tausch(&alt, &alt, Tauschart::Keiner, 0, FRAMES);
        let soll = rendere_mit_tausch(&neu, &neu, Tauschart::Keiner, 0, FRAMES);
        assert!(soll.iter().any(|sample| sample.abs() > 1.0e-3));
        let note_ab = erste_abweichung(&nur_alt, &soll)
            .expect("Kontrolle: die eine Note mehr muss im PCM zu finden sein");
        assert!(
            note_ab as u64 > TAUSCH + (PAKETE_PRO_ZEITLINIE as u64) * u64::from(PLAN_FRAMES),
            "die Zusatznote liegt hinter dem Uebergabepunkt, nicht davor (Frame {note_ab})"
        );

        let ersetzt = rendere_mit_tausch(&alt, &neu, Tauschart::Ersetzen, TAUSCH, FRAMES);
        let bruch = erste_abweichung(&ersetzt, &soll)
            .expect("das blosse Ersetzen muss am Tausch vom Soll abgehen");
        let anders = ersetzt
            .as_chunks::<2>()
            .0
            .iter()
            .zip(soll.as_chunks::<2>().0.iter())
            .filter(|(x, y)| x != y)
            .count();
        assert!(
            (bruch as u64) >= TAUSCH && (bruch as u64) < note_ab as u64,
            "der Bruch beim Ersetzen liegt am Tausch (Frame {bruch}), nicht an der neuen Note"
        );

        let nahtlos = rendere_mit_tausch(&alt, &neu, Tauschart::Nahtlos, TAUSCH, FRAMES);
        let gleich = erste_abweichung(&nahtlos, &soll);
        eprintln!(
            "tausch bei Frame {TAUSCH}: ersetzen bricht bei Frame {bruch} und weicht in {anders} von {FRAMES} Frames ab; nahtlos erste Abweichung {gleich:?}; die neue Note beginnt bei Frame {note_ab}"
        );
        assert_eq!(
            gleich, None,
            "der nahtlose Tausch muss klingen wie der neue Plan von Anfang an"
        );
    }

    /// Stops der zum Tausch klingenden Instanzen.
    #[test]
    fn tausch_nahtlos_beendet_klingende_noten_unter_ihrer_alten_identitaet() {
        const TAUSCH: u64 = 28_672;
        const TAKT: u64 = 96_000;
        type Stop = (u64, EventIdentity);
        fn ist_start(kind: CallbackEventKind) -> bool {
            matches!(
                kind,
                CallbackEventKind::NoteOn | CallbackEventKind::TriggerOn
            )
        }
        fn ist_stop(kind: CallbackEventKind) -> bool {
            matches!(
                kind,
                CallbackEventKind::NoteOff | CallbackEventKind::TriggerOff
            )
        }
        /// Plant `[von, bis)` und gibt die Stops und die Zahl der Resets.
        fn plane(
            planner: &mut BlockPlanner,
            von: u64,
            bis: u64,
            klingend: &mut Vec<(EventIdentity, ObjectHandle)>,
        ) -> (Vec<Stop>, usize) {
            let mut payload = CallbackPayload::with_capacity(EREIGNISSE_PRO_PAKET);
            let (mut stops, mut resets) = (Vec::new(), 0);
            let mut frame = von;
            while frame < bis {
                planner
                    .plan_block(frame, PLAN_FRAMES, &mut payload)
                    .unwrap();
                for event in payload.events() {
                    let am = frame + u64::from(event.sample_offset);
                    if ist_start(event.kind) {
                        klingend.push((event.identity, event.target));
                    } else if ist_stop(event.kind) {
                        klingend.retain(|(identity, _)| *identity != event.identity);
                        stops.push((am, event.identity));
                    } else if event.kind == CallbackEventKind::TransportReset && am < TAKT {
                        resets += 1;
                    }
                }
                frame += u64::from(PLAN_FRAMES);
            }
            (stops, resets)
        }
        let ende = TAKT / u64::from(PLAN_FRAMES) * u64::from(PLAN_FRAMES);
        let alt_projekt = tauschprojekt(true, false);

        // Das Soll: der alte Plan, ungestoert.
        let (mut ungestoert, _, _) = tauschplan(&alt_projekt);
        let mut klingend = Vec::new();
        plane(&mut ungestoert, 0, TAUSCH, &mut klingend);
        let am_tausch: Vec<EventIdentity> =
            klingend.iter().map(|(identity, _)| *identity).collect();
        assert!(
            !am_tausch.is_empty(),
            "am Tausch muss etwas klingen, sonst prueft der Test nichts"
        );
        let (soll, _) = plane(&mut ungestoert, TAUSCH, ende, &mut klingend);
        let soll: Vec<Stop> = soll
            .into_iter()
            .filter(|(_, identity)| am_tausch.contains(identity))
            .collect();
        assert!(
            !soll.is_empty(),
            "mindestens der Basston endet vor dem Taktende"
        );

        // (a) Der Nachfolger hat eine Note mehr und damit andere Handles.
        let (mut alt, _, _) = tauschplan(&alt_projekt);
        let mut klingend = Vec::new();
        plane(&mut alt, 0, TAUSCH, &mut klingend);
        let (mut neu, _, _) = tauschplan(&tauschprojekt(true, true));
        assert!(matches!(neu.uebernimm_lauf(&mut alt), Ok(true)));
        let (stops, resets) = plane(&mut neu, TAUSCH, ende, &mut Vec::new());
        let alte: Vec<Stop> = stops
            .iter()
            .copied()
            .filter(|(_, identity)| am_tausch.contains(identity))
            .collect();
        assert_eq!(
            alte, soll,
            "jeder Stop einmal, am Frame und unter der Identitaet von vorher"
        );
        assert_eq!(resets, 0, "kein Reset vor dem Taktende");

        // (b) Im Nachfolger ist der Basston geloescht: Er endet am
        // Uebergabepunkt mit einem Notenende; der Kick endet wie geplant.
        let (mut alt, _, bass_alt) = tauschplan(&alt_projekt);
        let mut klingend = Vec::new();
        plane(&mut alt, 0, TAUSCH, &mut klingend);
        let ton = klingend
            .iter()
            .find(|(_, ziel)| *ziel == bass_alt)
            .map(|(identity, _)| *identity)
            .expect("der Basston klingt am Tausch");
        let (mut ohne, _, _) = tauschplan(&tauschprojekt(false, false));
        assert!(matches!(ohne.uebernimm_lauf(&mut alt), Ok(true)));
        let (stops, resets) = plane(&mut ohne, TAUSCH, ende, &mut Vec::new());
        assert_eq!(resets, 0, "auch eine geloeschte Note braucht keinen Reset");
        assert_eq!(
            stops
                .iter()
                .filter(|(_, identity)| *identity == ton)
                .count(),
            1,
            "der geloeschte Ton endet genau einmal"
        );
        assert!(
            stops.contains(&(TAUSCH, ton)),
            "und zwar am Uebergabepunkt: {stops:?}"
        );
        for uebrige in soll.iter().filter(|(_, identity)| *identity != ton) {
            assert!(
                stops.contains(uebrige),
                "was sonst klang, endet, wo es immer endete: {uebrige:?}"
            );
        }
    }

    /// Ein Wechsel im Lauf setzt ein, was dort liegt. Kontrollen: Klingt er schon, kommt kein zweiter Anschlag; am
    /// Schleifenpunkt auch nicht.
    #[test]
    fn ein_wechsel_im_lauf_setzt_liegende_toene_ein() {
        // Der Ton liegt von Viertel 1 bis 3,5; getauscht wird auf Viertel 1,19.
        const TAUSCH: u32 = 28_672;
        const ENDE: u32 = 84_000 - TAUSCH;
        let mut payload = CallbackPayload::with_capacity(EREIGNISSE_PRO_PAKET);
        for (vorher_bass, soll) in [(false, 1), (true, 0)] {
            let (mut alt, _, _) = tauschplan(&tauschprojekt(vorher_bass, false));
            alt.plan_block(0, TAUSCH, &mut payload).unwrap();
            let (mut neu, _, bass) = tauschplan(&tauschprojekt(true, true));
            assert!(neu.uebernimm_lauf(&mut alt).unwrap(), "dieselbe Uhr");
            neu.plan_block(u64::from(TAUSCH), ENDE + 64, &mut payload)
                .unwrap();
            let ein: Vec<_> = payload
                .events()
                .iter()
                .filter(|e| e.kind == CallbackEventKind::NoteOn && e.target == bass)
                .copied()
                .collect();
            assert_eq!(ein.len(), soll, "vorher mit Bass: {vorher_bass}");
            assert!(ein.iter().all(|e| e.sample_offset == 0));
            let aus: Vec<_> = payload
                .events()
                .iter()
                .filter(|e| e.kind == CallbackEventKind::NoteOff && e.sample_offset == ENDE)
                .collect();
            assert_eq!(aus.len(), 1, "der Ton endet genau einmal");
            assert!(ein.iter().all(|e| e.identity == aus[0].identity));
            // Ueber den Schleifenpunkt: Der naechste Anschlag des Basses ist der geplante auf Viertel 1.
            neu.plan_block(84_064, 96_000 + 24_000 - 84_064, &mut payload)
                .unwrap();
            assert!(
                !payload
                    .events()
                    .iter()
                    .any(|e| e.kind == CallbackEventKind::NoteOn && e.target == bass)
            );
        }
    }

    /// Bekommt ein klingender Ton im Lauf eine andere Hoehe, wechselt er sofort: Der alte endet am Uebergabepunkt unter
    /// seiner alten Identitaet und Hoehe, der neue setzt im selben Frame ein, und sein Ende findet ihn.
    #[test]
    fn ein_liegender_ton_wechselt_im_lauf_sofort_die_hoehe() {
        use crate::projekt::planung::CallbackNoteMode;
        // Der Ton liegt von Viertel 1 bis 3,5; getauscht wird auf Viertel 1,19.
        const TAUSCH: u32 = 28_672;
        const ENDE: u32 = 84_000 - TAUSCH;
        for hoeher in [0u8, 3] {
            let mut payload = CallbackPayload::with_capacity(EREIGNISSE_PRO_PAKET);
            let (mut alt, _, bass_alt) = tauschplan(&tauschprojekt(true, false));
            alt.plan_block(0, TAUSCH, &mut payload).unwrap();
            let alter = payload
                .events()
                .iter()
                .find(|e| e.kind == CallbackEventKind::NoteOn && e.target == bass_alt)
                .copied()
                .expect("der Basston klingt am Tausch");
            let CallbackData::Note { pitch: tief, .. } = alter.data else {
                panic!("ein Anschlag traegt eine Note: {alter:?}");
            };
            // Dieselbe Note, drei Halbtoene hoeher und leiser; dazu eine neue, die alle Handles verschiebt.
            let mut projekt = tauschprojekt(true, true);
            for muster in &mut projekt.patterns {
                for note in muster.notes.iter_mut() {
                    if note.id.0 == "tausch-bass" {
                        note.pitch += hoeher;
                        note.velocity = 64;
                    }
                }
            }
            let (mut neu, _, bass) = tauschplan(&projekt);
            assert!(neu.uebernimm_lauf(&mut alt).unwrap(), "dieselbe Uhr");
            neu.plan_block(u64::from(TAUSCH), ENDE + 64, &mut payload)
                .unwrap();
            let am_bass = |art: CallbackEventKind| -> Vec<(usize, CallbackEvent)> {
                payload
                    .events()
                    .iter()
                    .copied()
                    .enumerate()
                    .filter(|(_, e)| {
                        e.kind == art && (e.target == bass || e.identity == alter.identity)
                    })
                    .collect()
            };
            let ein = am_bass(CallbackEventKind::NoteOn);
            let aus = am_bass(CallbackEventKind::NoteOff);
            if hoeher == 0 {
                assert!(ein.is_empty(), "Kontrolle: kein zweiter Anschlag: {ein:?}");
                assert_eq!(aus.len(), 1);
                assert_eq!(aus[0].1.identity, alter.identity);
                assert_eq!(aus[0].1.sample_offset, ENDE);
                continue;
            }
            assert_eq!((ein.len(), aus.len()), (1, 2), "{ein:?} {aus:?}");
            // Der alte: am Uebergabepunkt, unter der Identitaet und auf der Hoehe, unter der ihn der Callback kennt.
            assert_eq!(aus[0].1.identity, alter.identity);
            assert_eq!(aus[0].1.sample_offset, 0);
            assert!(matches!(aus[0].1.data, CallbackData::Note { pitch, .. } if pitch == tief));
            // Der neue: gleich dahinter, als liegender Ton, und sein Ende findet ihn.
            assert!(aus[0].0 < ein[0].0, "erst loslassen, dann einsetzen");
            assert_eq!(ein[0].1.sample_offset, 0);
            let CallbackData::Note { pitch, mode, .. } = ein[0].1.data else {
                panic!("ein Anschlag traegt eine Note");
            };
            assert_eq!((pitch, mode), (tief + hoeher, CallbackNoteMode::Liegend));
            assert_eq!(aus[1].1.identity, ein[0].1.identity);
            assert_eq!(aus[1].1.sample_offset, ENDE);
        }
    }

    /// Der Weg durch den Planungsthread: Uebernommen wird nur ein Lauf, den
    /// der Callback wirklich spielt - dann bleibt die Epoche. Sonst ist der
    /// Wunsch eine gewoehnliche Aktivierung mit neuer Epoche.
    ///
    /// Nicht geprueft ist hier der Fall, in dem ein Plan veroeffentlicht, aber von
    /// keinem Callback gespielt ist.
    #[test]
    fn tausch_nahtlos_ueber_den_dienst_behaelt_die_epoche_und_faellt_sonst_zurueck() {
        let mut leitung = TestLeitung::neu();
        let projekt = tauschprojekt(true, false);
        let dienst = leitung.dienst.as_ref().unwrap();

        // Nichts installiert: kein Lauf.
        let (planner, routing, _) = tauschplan(&projekt);
        let (erste, uebernommen) = dienst
            .aktiviere_nahtlos(u8::MAX, planner, routing, 0)
            .unwrap();
        assert!(!uebernommen);

        // Ein Hostblock mit dieser Epoche - jetzt klingt sie.
        leitung.empfaenger.as_mut().unwrap().beginne_block(64);
        let (planner, routing, _) = tauschplan(&tauschprojekt(true, true));
        let (zweite, uebernommen) = dienst
            .aktiviere_nahtlos(u8::MAX, planner, routing, 0)
            .unwrap();
        assert!(uebernommen, "ein klingender Plan wird fortgesetzt");
        assert_eq!(zweite, erste, "in seiner Epoche");
        assert!(leitung.stand.plant(u8::MAX));
        leitung.herunterfahren();
    }

    // --- Muster wechseln auf der Eins ----------------------------

    /// Ein Takt und ein Viertel bei 120 BPM und 48 kHz.
    const TAKT: u64 = 96_000;
    const VIERTEL: u64 = TAKT / 4;

    type Grenzmelder = tokio::sync::oneshot::Receiver<()>;

    /// Ein Muster aus `takte` Takten mit einem Kick auf jedem Viertel. Seine Tonhoehe sagt, wer er ist: `ton` plus
    /// Viertel. `lang` ist ein Basston der Hoehe 20 mit Anfang und Dauer in Vierteln.
    fn taktprojekt(takte: u32, ton: u8, lang: Option<(f64, f64)>) -> crate::projekt::Project {
        use crate::projekt::ObjectId;
        let viertel = |v: f64| MusicalTime::from_quarters(v).unwrap();
        let mut projekt = tauschprojekt(lang.is_some(), false);
        let global = projekt.global_sequencer.as_ref().unwrap();
        let kickspur = global.track_ids[0].clone();
        let muster_id = global.state.playing_pattern_id.clone();
        let muster = projekt
            .patterns
            .iter_mut()
            .find(|m| m.id == muster_id)
            .unwrap();
        muster.length = viertel(f64::from(takte) * 4.0);
        let vorlage = muster
            .notes
            .iter()
            .find(|n| n.track_id == kickspur)
            .unwrap()
            .clone();
        muster.notes.retain(|n| n.track_id != kickspur);
        for v in 0..takte * 4 {
            let mut kick = vorlage.clone();
            kick.id = ObjectId(format!("takt-kick-{v:02}"));
            kick.start = viertel(f64::from(v));
            kick.original_start = None;
            kick.pitch = ton + v as u8;
            muster.notes.push(kick);
        }
        if let Some((ab, dauer)) = lang {
            let bass = muster
                .notes
                .iter_mut()
                .find(|n| n.id.0 == "tausch-bass")
                .unwrap();
            bass.start = viertel(ab);
            bass.original_start = None;
            bass.duration = viertel(dauer);
            bass.pitch = 20;
        }
        projekt
    }

    /// Dasselbe Projekt mit einem Kick mehr, auf Viertel 3,5.
    fn mit_zusatz(projekt: &crate::projekt::Project, ton: u8) -> crate::projekt::Project {
        let mut projekt = projekt.clone();
        let id = projekt
            .global_sequencer
            .as_ref()
            .unwrap()
            .state
            .playing_pattern_id
            .clone();
        let muster = projekt.patterns.iter_mut().find(|m| m.id == id).unwrap();
        let mut kick = muster.notes[0].clone();
        kick.id = crate::projekt::ObjectId("takt-zusatz".into());
        kick.start = MusicalTime::from_quarters(3.5).unwrap();
        kick.pitch = ton;
        muster.notes.push(kick);
        projekt
    }

    /// Die Anschlaege eines [`taktprojekt`], das bei `von` mit Takt 1 beginnt, bis vor `bis`.
    fn kicks(takte: u64, ton: u8, von: u64, bis: u64) -> Vec<(u64, u8)> {
        (0..)
            .map(|v| (von + v * VIERTEL, ton + (v % (takte * 4)) as u8))
            .take_while(|(frame, _)| *frame < bis)
            .collect()
    }

    /// Ein Anschlag (`an`) oder ein Ende, wie es der Callback bekommt. `frame` zaehlt ab dem Laufbeginn.
    #[derive(Debug, Clone, Copy, PartialEq)]
    struct Gehoert {
        frame: u64,
        an: bool,
        kennung: EventIdentity,
        ton: u8,
    }

    #[derive(Debug, Clone, Copy)]
    struct Blockstand {
        ab: u64,
        /// Die gemeldete Stelle in Vierteln ab Takt 1 des klingenden Musters; NaN, wenn nichts klingt.
        stelle: f64,
        /// Die Runde des klingenden Musters.
        runde: u64,
        wartet: Option<(u64, f64)>,
        /// Der Schlag im Lauf am Anfang des Blocks; NaN ohne Anker.
        lage: f64,
        /// Die Takte, die hier kreisen.
        kreis: Option<Kreisstand>,
    }

    /// Ab welchem Frame welche Stelle kreist, in Vierteln; `None`: keine mehr.
    type Kreisbefehl = (u64, Option<(i64, i64)>);

    /// Planungsdienst und Callback von Hand, mit den Befehlen des Dienstes.
    struct Wechselbank {
        steuer: SteuerZeitlinie,
        empf: EreignisEmpfaenger,
        stand: Arc<EreignisStand>,
        epoche: u32,
        nummer: u64,
        block: u64,
        frame: u64,
        gehoert: Vec<Gehoert>,
        bloecke: Vec<Blockstand>,
    }

    impl Wechselbank {
        fn neu(projekt: &crate::projekt::Project, block: u64) -> Self {
            let (mut steuer, mut empf, _, stand) = rohe_testzeitlinie(EREIGNISSE_PRO_PAKET);
            empf.transportkontrolle_einschalten();
            let (planner, routing, _) = tauschplan(projekt);
            let (tx, rx) = mpsc::sync_channel(1);
            steuer.installiere(planner, routing, 0, tx);
            steuer.fuelle(1, &stand);
            let epoche = rx.recv().unwrap().unwrap();
            empf.transport_freigeben(0, epoche);
            Self {
                steuer,
                empf,
                stand,
                epoche,
                nummer: 0,
                block,
                frame: 0,
                gehoert: Vec::new(),
                bloecke: Vec::new(),
            }
        }

        fn spiele_bis(&mut self, bis: u64) {
            while self.frame < bis {
                let frames = self.block.min(bis - self.frame);
                self.steuer.fuelle(1, &self.stand);
                self.empf.beginne_block(frames as usize);
                let ab = self.frame;
                let mut lage = f64::NAN;
                self.empf.fuer_jede_lage(|_, _, frame, anker| {
                    if let Some((schlag, seit)) = anker {
                        lage = schlag + (frame as f64 - seit as f64) / VIERTEL as f64;
                    }
                });
                let gehoert = &mut self.gehoert;
                for i in 0..frames as u32 {
                    self.empf.wende_an(i, |_, _, e, _| {
                        let an = matches!(
                            e.kind,
                            CallbackEventKind::NoteOn | CallbackEventKind::TriggerOn
                        );
                        let aus = matches!(
                            e.kind,
                            CallbackEventKind::NoteOff | CallbackEventKind::TriggerOff
                        );
                        // Der Schlag vor der Stelle, den die Naht eines Kreises nachholt, ist kein neuer: Der Callback
                        // spielt ihn nur, wenn eine lange Aufnahme an ihm haengt.
                        if let CallbackData::Note { pitch, mode, .. } = e.data
                            && mode != crate::projekt::planung::CallbackNoteMode::Naht
                            && (an || aus)
                        {
                            gehoert.push(Gehoert {
                                frame: ab + u64::from(i),
                                an,
                                kennung: e.identity,
                                ton: pitch,
                            });
                        }
                    });
                }
                self.steuer.melde_position(&self.stand);
                self.steuer.melde_wartenden(&self.stand);
                self.bloecke.push(Blockstand {
                    ab,
                    stelle: self.stand.standbild().positionen[0]
                        .map_or(f64::NAN, |p| p.position.quarters()),
                    runde: self.stand.standbild().positionen[0].map_or(0, |p| p.durchlauf),
                    wartet: self.stand.wartender(0),
                    lage,
                    kreis: self.stand.standbild().positionen[0].and_then(|p| p.kreis),
                });
                self.frame += frames;
            }
        }

        fn befehl(&mut self, befehl: DienstBefehl) {
            bearbeite_befehl(befehl, std::slice::from_mut(&mut self.steuer), &self.stand);
        }

        /// Ein Auftrag fuer die Taktgrenze, unter der naechsten Nummer.
        fn warte(&mut self, projekt: &crate::projekt::Project, art: Warteart) -> Warteantwort {
            self.nummer += 1;
            let (planner, routing, _) = tauschplan(projekt);
            let (antwort, empfang) = mpsc::sync_channel(1);
            let nummer = self.nummer;
            self.befehl(DienstBefehl::Warte(Box::new(Warteauftrag {
                adresse: 0,
                nummer,
                planner,
                routing,
                art,
                antwort,
            })));
            empfang.recv().unwrap().unwrap()
        }

        /// Ein Auftrag mit `wechselTakte`: seine Kennung, der Rest in Takten und der Melder seiner Grenze.
        fn stelle_an(
            &mut self,
            projekt: &crate::projekt::Project,
            takte: u8,
        ) -> (u64, f64, Grenzmelder) {
            let kennung = self.nummer + 1;
            let (ende, gehoert) = tokio::sync::oneshot::channel();
            let art = Warteart::Neu {
                kennung,
                takte,
                ende,
            };
            let Warteantwort::Wartet { epoche, rest_takte } = self.warte(projekt, art) else {
                panic!("ueber einem klingenden Plan muss der Auftrag warten");
            };
            assert_eq!(epoche, self.epoche, "der klingende bleibt in seiner Epoche");
            (kennung, rest_takte, gehoert)
        }

        /// Ein Auftrag ohne `wechselTakte`: nahtlos und sofort.
        fn tausche(&mut self, projekt: &crate::projekt::Project) {
            self.nummer += 1;
            let (planner, routing, _) = tauschplan(projekt);
            let (antwort, empfang) = mpsc::sync_channel(1);
            let uebernommen = Arc::new(AtomicBool::new(false));
            let nummer = self.nummer;
            self.befehl(DienstBefehl::Aktiviere(Box::new(Aktivierung {
                adresse: 0,
                nummer,
                planner,
                routing,
                antwort,
                nahtlos: Some(Arc::clone(&uebernommen)),
            })));
            assert_eq!(empfang.recv().unwrap().ok(), Some(self.epoche));
            assert!(uebernommen.load(Ordering::Acquire));
        }

        /// Laesst eine Stelle kreisen, in Vierteln, oder mit `None` das Stueck weiterlaufen. Zurueck kommt der Frame, ab
        /// dem es gilt.
        fn kreise(&mut self, stelle: Option<(i64, i64)>) -> u64 {
            let (antwort, empfang) = mpsc::sync_channel(1);
            let ab = self.cursor();
            self.befehl(DienstBefehl::Kreis {
                adresse: 0,
                bereich: stelle.map(|(von, bis)| (von * 960, bis * 960)),
                antwort,
            });
            empfang.recv().unwrap().unwrap();
            ab
        }

        /// Gemeldet wird, was gerade klingt: In jedem Block ist die Stelle die des letzten Schlags aus `soll` (Kicks ab
        /// Ton 30), der Kreis steht genau so lange im Bericht, wie er gilt, seine Runde zaehlt jede Umkehr, und die Lage im
        /// Takt laeuft durch, als waere nichts gewesen.
        fn pruefe_kreis(&self, soll: &[(u64, u8)], befehle: &[Kreisbefehl]) {
            for b in &self.bloecke {
                let ab = b.ab;
                let letzter = soll.iter().rposition(|(frame, _)| *frame <= ab).unwrap();
                let (frame, ton) = soll[letzter];
                let stelle = f64::from(ton - 30) + (ab - frame) as f64 / VIERTEL as f64;
                assert!(
                    (b.stelle - stelle).abs() < 1e-3,
                    "Block ab {ab}: Viertel {} statt {stelle}",
                    b.stelle
                );
                assert!(
                    (b.lage - ab as f64 / VIERTEL as f64).abs() < 1e-9,
                    "Block ab {ab}: Schlag {} im Lauf",
                    b.lage
                );
                let gilt = befehle.iter().rev().find(|(seit, _)| *seit <= ab);
                let Some((seit, Some((von, bis)))) = gilt.copied() else {
                    assert_eq!(b.kreis, None, "Block ab {ab}");
                    continue;
                };
                let umkehren = soll[..=letzter]
                    .windows(2)
                    .filter(|w| w[1].0 >= seit)
                    .filter(|w| i64::from(w[0].1) - 29 == bis && i64::from(w[1].1) - 30 == von)
                    .count();
                let stand = Kreisstand {
                    von_tick: von * 960,
                    bis_tick: bis * 960,
                    runde: umkehren as u64,
                };
                assert_eq!(b.kreis, Some(stand), "Block ab {ab}");
            }
        }

        /// Der erste Frame, der noch in keinem Paket steht.
        fn cursor(&self) -> u64 {
            self.steuer.aktiv.as_ref().unwrap().naechster_frame
        }

        fn schlaege(&self) -> Vec<(u64, u8)> {
            self.gehoert
                .iter()
                .filter(|g| g.an)
                .map(|g| (g.frame, g.ton))
                .collect()
        }

        /// Angeschlagen und nie beendet.
        fn haengende(&self) -> Vec<Gehoert> {
            let endet = |g: &Gehoert| {
                self.gehoert
                    .iter()
                    .any(|e| !e.an && e.kennung == g.kennung && e.frame >= g.frame)
            };
            self.gehoert
                .iter()
                .filter(|g| g.an && !endet(g))
                .copied()
                .collect()
        }

        /// Jede gemeldete Stelle ist die des Musters, das in diesem Block klingt, und seine Runden zaehlen ab seiner Eins.
        fn pruefe_stellen(&self, takte_alt: u64, takte_neu: u64, grenze: u64) {
            for b in &self.bloecke {
                let (seit, laenge) = if b.ab < grenze {
                    (b.ab, takte_alt * TAKT)
                } else {
                    (b.ab - grenze, takte_neu * TAKT)
                };
                let soll = (seit % laenge) as f64 / VIERTEL as f64;
                assert_eq!(b.runde, seit / laenge, "Block ab {}: Runde", b.ab);
                assert!(
                    (b.stelle - soll).abs() < 1e-3,
                    "Block ab {}: Viertel {} statt {soll} (Grenze {grenze})",
                    b.ab,
                    b.stelle
                );
            }
        }

        fn ohne_luecke(&self) {
            let bild = self.stand.standbild();
            assert_eq!(
                (
                    bild.plan_unterlaeufe,
                    bild.spaete_ereignisse,
                    bild.planungsfehler
                ),
                (0, 0, 0)
            );
        }
    }

    /// Auf das Sample genau: Vor der Grenze schlaegt nur das alte Muster, ab ihr nur das neue, und dessen erster
    /// Schlag liegt genau darauf - bei Bloecken kleiner und groesser als ein Paket, fuer Auftraege mitten im Takt, kurz
    /// vor der Eins und genau auf ihr. Steht die naechste Eins schon im Ring, gilt die danach. Der Rest zaehlt in jedem
    /// Block richtig herunter, und die gemeldete Stelle ist immer die des Musters, das klingt.
    #[test]
    fn der_wechsel_trifft_die_eins_auf_das_sample() {
        let (alt, neu) = (taktprojekt(1, 30, None), taktprojekt(1, 80, None));
        let (mut naechste, mut danach) = (0, 0);
        for block in [64, 480, 512, 1_024] {
            for auftrag in [1_000, 47_360, 90_000, 91_000, 93_000, 95_950, TAKT] {
                let fall = format!("Block {block}, Auftrag bei {auftrag}");
                let mut bank = Wechselbank::neu(&alt, block);
                bank.spiele_bis(auftrag);
                let grenze = bank.cursor().div_ceil(TAKT) * TAKT;
                if grenze == TAKT {
                    naechste += 1;
                } else {
                    assert_eq!(grenze, 2 * TAKT, "{fall}");
                    danach += 1;
                }
                let letzter = bank.bloecke.last().unwrap().ab;
                let (kennung, rest, mut melder) = bank.stelle_an(&neu, 1);
                let takte = |frames: u64| frames as f64 / TAKT as f64;
                assert!((rest - takte(grenze - letzter)).abs() < 1e-9, "{fall}");

                bank.spiele_bis(grenze + TAKT + 1_000);
                let mut soll = kicks(1, 30, 0, grenze);
                soll.extend(kicks(1, 80, grenze, bank.frame));
                assert_eq!(bank.schlaege(), soll, "{fall}");
                for b in bank.bloecke.iter().filter(|b| b.ab >= auftrag) {
                    let ab = b.ab;
                    match b.wartet {
                        Some((wer, rest)) => {
                            assert!(ab < grenze, "{fall}: ab {ab} wartet noch jemand");
                            assert_eq!(wer, kennung);
                            assert!((rest - takte(grenze - ab)).abs() < 1e-9, "{fall}, ab {ab}");
                        }
                        None => assert!(ab >= grenze, "{fall}: ab {ab} wartet niemand mehr"),
                    }
                }
                bank.pruefe_stellen(1, 1, grenze);
                bank.ohne_luecke();
                assert_eq!(
                    melder.try_recv(),
                    Ok(()),
                    "{fall}: die Grenze war zu hoeren"
                );
            }
        }
        assert!(
            naechste > 0 && danach > 0,
            "beide Faelle muessen vorkommen: {naechste} und {danach}"
        );
    }

    #[test]
    fn das_neue_muster_beginnt_bei_seinem_takt_1() {
        for (takte_alt, takte_neu, auftrag, grenze) in [
            (2, 1, 30_000, TAKT),
            (2, 3, TAKT + 30_000, 2 * TAKT),
            (4, 3, 2 * TAKT + 30_000, 3 * TAKT),
            (1, 2, 30_000, TAKT),
        ] {
            let mut bank = Wechselbank::neu(&taktprojekt(takte_alt, 30, None), 480);
            bank.spiele_bis(auftrag);
            bank.stelle_an(&taktprojekt(takte_neu, 80, None), 1);
            let (takte_alt, takte_neu) = (u64::from(takte_alt), u64::from(takte_neu));
            bank.spiele_bis(grenze + (takte_neu + 1) * TAKT);
            let mut soll = kicks(takte_alt, 30, 0, grenze);
            soll.extend(kicks(takte_neu, 80, grenze, bank.frame));
            assert_eq!(bank.schlaege(), soll, "{takte_alt} auf {takte_neu} Takte");
            bank.pruefe_stellen(takte_alt, takte_neu, grenze);
            bank.ohne_luecke();
        }
    }

    /// Ein krummes Tempo: Bei 133 BPM ist ein Takt keine ganze Zahl Frames. Der Wechsel liegt auf dem Frame, auf dem
    /// der Schlag des alten Musters laege, auch im zweiten Durchgang.
    #[test]
    fn bei_krummem_tempo_liegt_der_wechsel_auf_dem_schlag_des_alten() {
        let bei = |ton| {
            let mut p = taktprojekt(3, ton, None);
            p.tempo = crate::projekt::TempoMap::constant(133.0);
            p.global_sequencer.as_mut().unwrap().state.tempo_bpm = 133.0;
            p
        };
        let (alt, neu) = (bei(30), bei(80));
        let mut ungestoert = Wechselbank::neu(&alt, 480);
        ungestoert.spiele_bis(600_000);
        let ungestoert = ungestoert.schlaege();
        let einsen: Vec<u64> = ungestoert
            .iter()
            .filter(|(_, ton)| (ton - 30) % 4 == 0)
            .map(|(frame, _)| *frame)
            .collect();
        assert_ne!(einsen[1] * 3, einsen[3], "Vorbedingung: krumme Takte");
        for takt in [0, 1, 2, 4] {
            let mut bank = Wechselbank::neu(&alt, 480);
            bank.spiele_bis(einsen[takt] + 20_000);
            bank.stelle_an(&neu, 1);
            let grenze = einsen[takt + 1];
            bank.spiele_bis(grenze + 50_000);
            let (vorher, nachher): (Vec<_>, Vec<_>) = bank
                .schlaege()
                .into_iter()
                .partition(|(frame, _)| *frame < grenze);
            let soll: Vec<_> = ungestoert
                .iter()
                .copied()
                .filter(|(frame, _)| *frame < grenze)
                .collect();
            assert_eq!(vorher, soll, "bis zur Grenze der alte, unveraendert");
            assert_eq!(nachher[0], (grenze, 80), "auf ihr der neue");
            assert!(nachher.iter().all(|(_, ton)| *ton >= 80));
            bank.ohne_luecke();
        }
    }

    /// Nichts haengt: Ein Basston, der ueber die Grenze hinausreicht, endet genau auf ihr, einmal und unter seiner
    /// Kennung.
    #[test]
    fn eine_lange_note_endet_auf_der_grenze() {
        let alt = taktprojekt(2, 30, Some((2.0, 4.0)));
        let neu = taktprojekt(1, 80, Some((1.0, 2.5)));
        for wechselt in [false, true] {
            let mut bank = Wechselbank::neu(&alt, 480);
            bank.spiele_bis(60_000);
            let bass = *bank.gehoert.iter().find(|g| g.an && g.ton == 20).unwrap();
            assert_eq!(bass.frame, 2 * VIERTEL);
            assert_eq!(bank.haengende(), [bass], "er klingt beim Auftrag");
            if wechselt {
                bank.stelle_an(&neu, 1);
            }
            bank.spiele_bis(TAKT + 3 * VIERTEL + 22_000);
            let enden: Vec<u64> = bank
                .gehoert
                .iter()
                .filter(|g| !g.an && g.kennung == bass.kennung)
                .map(|g| g.frame)
                .collect();
            assert_eq!(enden, [if wechselt { TAKT } else { 6 * VIERTEL }]);
            let haengt = bank.haengende();
            assert!(
                haengt.is_empty(),
                "am Ende des Takts klingt noch {haengt:?}"
            );
            bank.ohne_luecke();
        }
    }

    /// Der letzte gilt: Ein neuer Auftrag ersetzt den wartenden; der verworfene klingt nie und meldet keine Grenze.
    /// Schon der Empfang des neuen nimmt den alten weg - und nur einen aelteren.
    #[test]
    fn ein_neuer_auftrag_ersetzt_den_wartenden() {
        let mut bank = Wechselbank::neu(&taktprojekt(1, 30, None), 480);
        bank.spiele_bis(20_000);
        let (erste, _, mut erster) = bank.stelle_an(&taktprojekt(1, 60, None), 1);
        bank.befehl(DienstBefehl::VerwirfWartenden {
            adresse: 0,
            vor: erste,
        });
        assert_eq!(erster.try_recv(), Err(TryRecvError::Empty), "nicht aelter");
        bank.spiele_bis(50_000);
        let (zweite, _, mut zweiter) = bank.stelle_an(&taktprojekt(1, 80, None), 1);
        assert_eq!(erster.try_recv(), Err(TryRecvError::Closed), "ersetzt");
        bank.spiele_bis(2 * TAKT);
        let mut soll = kicks(1, 30, 0, TAKT);
        soll.extend(kicks(1, 80, TAKT, 2 * TAKT));
        assert_eq!(bank.schlaege(), soll);
        assert_eq!(zweiter.try_recv(), Ok(()));
        let wer = |ab: u64| {
            let b = bank.bloecke.iter().find(|b| b.ab >= ab).unwrap();
            b.wartet.map(|(kennung, _)| kennung)
        };
        assert_eq!(
            (wer(20_000), wer(50_000), wer(TAKT)),
            (Some(erste), Some(zweite), None)
        );

        // Der Empfang eines dritten Auftrags, der danach scheitert: Hier wartet niemand mehr, der klingende laeuft weiter.
        let (dritte, _, mut dritter) = bank.stelle_an(&taktprojekt(1, 60, None), 1);
        bank.befehl(DienstBefehl::VerwirfWartenden {
            adresse: 0,
            vor: dritte + 1,
        });
        assert_eq!(dritter.try_recv(), Err(TryRecvError::Closed));
        bank.spiele_bis(4 * TAKT);
        soll.extend(kicks(1, 80, 2 * TAKT, 4 * TAKT));
        assert_eq!(bank.schlaege(), soll);
        bank.ohne_luecke();
    }

    /// Abbrechen heisst: das klingende Muster noch einmal, ohne `wechselTakte`. Der wartende faellt, und es klingt
    /// weiter, als waere nichts gewesen. Ein anderes Muster ohne `wechselTakte` klingt sofort, mitten im Takt, und raeumt
    /// den wartenden ebenso weg.
    #[test]
    fn ein_auftrag_ohne_warten_wirkt_sofort_und_raeumt_den_wartenden_weg() {
        let alt = taktprojekt(1, 30, None);
        let mut bank = Wechselbank::neu(&alt, 480);
        bank.spiele_bis(20_000);
        let (_, _, mut melder) = bank.stelle_an(&taktprojekt(1, 80, None), 1);
        bank.spiele_bis(50_000);
        bank.tausche(&alt);
        assert_eq!(melder.try_recv(), Err(TryRecvError::Closed));
        bank.spiele_bis(TAKT + 10_000);
        assert_eq!(bank.schlaege(), kicks(1, 30, 0, bank.frame));
        assert!(
            bank.bloecke
                .iter()
                .all(|b| b.wartet.is_some() == (20_000..50_000).contains(&b.ab)),
            "gewartet wurde nur vom Auftrag bis zum Abbruch"
        );

        bank.stelle_an(&taktprojekt(1, 80, None), 1);
        bank.tausche(&taktprojekt(1, 60, None));
        bank.spiele_bis(3 * TAKT);
        let mut soll = kicks(1, 30, 0, TAKT + 10_000);
        soll.extend(kicks(1, 60, TAKT, 3 * TAKT).into_iter().skip(1));
        assert_eq!(bank.schlaege(), soll, "an derselben Stelle weiter, sofort");
        bank.ohne_luecke();
    }

    /// Der Stopp verwirft den wartenden. Und wo nichts klingt, wartet niemand: Der Auftrag kommt unberuehrt zurueck
    /// und wird eine gewoehnliche Aktivierung.
    #[test]
    fn der_stopp_verwirft_den_wartenden() {
        let neu = taktprojekt(1, 80, None);
        let mut bank = Wechselbank::neu(&taktprojekt(1, 30, None), 480);
        bank.spiele_bis(20_000);
        let (_, _, mut melder) = bank.stelle_an(&neu, 1);
        bank.spiele_bis(50_000);
        let (antwort, empfang) = mpsc::sync_channel(1);
        bank.nummer += 1;
        let nummer = bank.nummer;
        bank.befehl(DienstBefehl::Deaktiviere {
            adresse: 0,
            nummer,
            antwort,
        });
        assert!(empfang.recv().unwrap().is_ok());
        assert_eq!(melder.try_recv(), Err(TryRecvError::Closed));
        bank.spiele_bis(2 * TAKT);
        assert_eq!(bank.schlaege(), kicks(1, 30, 0, 50_000));
        assert!(
            bank.bloecke
                .iter()
                .all(|b| b.wartet.is_some() == (20_000..50_000).contains(&b.ab))
        );
        let (ende, _melder) = tokio::sync::oneshot::channel();
        let art = Warteart::Neu {
            kennung: 99,
            takte: 1,
            ende,
        };
        assert!(matches!(bank.warte(&neu, art), Warteantwort::KeinLauf(_)));
        assert_eq!(
            bank.steuer.letzter_auftrag, nummer,
            "die Auftragsnummer ist nicht verbraucht"
        );
    }

    /// Zwei Wechsel hintereinander: Der zweite Auftrag kommt, als der erste schon im Ring steht, aber noch nicht zu
    /// hoeren ist. Bis zur Grenze wartet er fuer den, der zuhoert, weiter; der zweite zaehlt ab seinem Takt 1.
    #[test]
    fn ein_zweiter_wechsel_zaehlt_ab_der_grenze_des_ersten() {
        let mut bank = Wechselbank::neu(&taktprojekt(1, 30, None), 480);
        bank.spiele_bis(20_000);
        let (erste, _, mut erster) = bank.stelle_an(&taktprojekt(2, 60, None), 1);
        bank.spiele_bis(TAKT - 1_000);
        assert!(bank.cursor() > TAKT, "Vorbedingung: er steht schon im Ring");
        let wer = |bank: &Wechselbank| bank.bloecke.last().unwrap().wartet.map(|(k, _)| k);
        assert_eq!(wer(&bank), Some(erste));
        assert_eq!(erster.try_recv(), Err(TryRecvError::Empty));

        let (zweite, rest, mut zweiter) = bank.stelle_an(&taktprojekt(1, 80, None), 1);
        assert!((1.0..1.1).contains(&rest), "bis zur uebernaechsten: {rest}");
        bank.spiele_bis(TAKT + 1_000);
        assert_eq!(erster.try_recv(), Ok(()), "der erste klingt jetzt");
        assert_eq!(wer(&bank), Some(zweite));
        bank.spiele_bis(3 * TAKT);
        let mut soll = kicks(1, 30, 0, TAKT);
        soll.extend(kicks(2, 60, TAKT, 2 * TAKT));
        soll.extend(kicks(1, 80, 2 * TAKT, 3 * TAKT));
        assert_eq!(bank.schlaege(), soll);
        assert_eq!(zweiter.try_recv(), Ok(()));
        assert!(bank.steuer.aktiv.as_ref().unwrap().vorgaenger.is_empty());
        bank.ohne_luecke();
    }

    /// Schreiben im Warten: Der klingende und der wartende Plan bekommen neuen Inhalt. Der eine klingt sofort mit der
    /// Aenderung, der andere ab der Grenze, und die Grenze bleibt.
    #[test]
    fn schreiben_im_warten_aendert_beide_plaene_und_verschiebt_nichts() {
        let (alt, neu) = (taktprojekt(1, 30, None), taktprojekt(1, 80, None));
        let mut bank = Wechselbank::neu(&alt, 480);
        bank.spiele_bis(20_000);
        let (wartet, _, mut melder) = bank.stelle_an(&neu, 1);
        let epoche = bank.epoche;
        assert!(matches!(
            bank.warte(&mit_zusatz(&alt, 70), Warteart::Klingend { wartet }),
            Warteantwort::Sofort { epoche: e } if e == epoche
        ));
        assert!(matches!(
            bank.warte(&mit_zusatz(&neu, 71), Warteart::Wartend { wartet }),
            Warteantwort::Wartet { epoche: e, .. } if e == epoche
        ));
        assert!(
            matches!(
                bank.warte(&alt, Warteart::Klingend { wartet: wartet + 9 }),
                Warteantwort::Vorbei
            ),
            "ein Plan neben einem anderen Wartenden faellt"
        );
        bank.spiele_bis(TAKT - 1_000);
        assert_eq!(melder.try_recv(), Err(TryRecvError::Empty));

        // Eingesetzt, aber noch nicht zu hoeren.
        assert!(bank.cursor() > TAKT);
        assert!(matches!(
            bank.warte(&alt, Warteart::Klingend { wartet }),
            Warteantwort::Vorbei
        ));
        assert!(matches!(
            bank.warte(&mit_zusatz(&neu, 72), Warteart::Wartend { wartet }),
            Warteantwort::Sofort { epoche: e } if e == epoche
        ));
        bank.spiele_bis(2 * TAKT + 1_000);
        assert_eq!(melder.try_recv(), Ok(()));

        let mit = |mut schlaege: Vec<(u64, u8)>, zusatz: (u64, u8)| {
            schlaege.push(zusatz);
            schlaege.sort_unstable();
            schlaege
        };
        let mut soll = mit(kicks(1, 30, 0, TAKT), (84_000, 70));
        soll.extend(mit(
            kicks(1, 80, TAKT, 2 * TAKT + 1_000),
            (TAKT + 84_000, 72),
        ));
        assert_eq!(bank.schlaege(), soll);

        // Ein Tausch ohne Wartenden davor: Der naechste Auftrag gilt dem klingenden allein.
        bank.tausche(&neu);
        assert!(
            matches!(
                bank.warte(&alt, Warteart::Wartend { wartet }),
                Warteantwort::Vorbei
            ),
            "nach einem sofortigen Tausch gehoert der Lauf nicht mehr dem alten Auftrag"
        );
        bank.ohne_luecke();
    }

    /// Ein Durchgang, der nicht aufgeht: Sechs Takte bei `wechselTakte` 4. Gewechselt wird auf Takt 5 oder am Ende des
    /// Durchgangs - dort beginnt das alte Muster ohnehin neu -, und der naechste Durchgang zaehlt wieder ab eins.
    #[test]
    fn sechs_takte_bei_vier_wechseln_spaetestens_am_ende_des_durchgangs() {
        let (alt, neu) = (taktprojekt(6, 30, None), taktprojekt(1, 80, None));
        for (auftrag, grenze) in [
            (TAKT / 2, 4 * TAKT),
            (4 * TAKT + TAKT / 2, 6 * TAKT),
            (6 * TAKT + TAKT / 2, 10 * TAKT),
        ] {
            let mut bank = Wechselbank::neu(&alt, 1_024);
            bank.spiele_bis(auftrag);
            bank.stelle_an(&neu, 4);
            bank.spiele_bis(grenze + TAKT / 2);
            let mut soll = kicks(6, 30, 0, grenze);
            soll.extend(kicks(1, 80, grenze, bank.frame));
            assert_eq!(bank.schlaege(), soll, "Auftrag bei {auftrag}");
            bank.pruefe_stellen(6, 1, grenze);
            bank.ohne_luecke();
        }
    }

    // --- Gewaehlte Takte kreisen ---------------------------------

    /// Welche Kicks eines [`taktprojekt`] mit Ton 30 zu hoeren sein muessen, Schlag fuer Schlag aus der Regel gerechnet: In
    /// der Stelle laeuft der Kopf durch und kehrt an ihrem Ende um; weniger als einen Takt davor laeuft er hinein; von
    /// anderswo springt er auf denselben Schlag im Takt.
    fn kreiskicks(takte: i64, befehle: &[Kreisbefehl], bis: u64) -> Vec<(u64, u8)> {
        let (mut viertel, mut frame) = (0i64, 0u64);
        let mut soll = Vec::new();
        while frame < bis {
            let gilt = befehle.iter().rev().find(|(ab, _)| *ab <= frame);
            if let Some((_, Some((von, ende)))) = gilt.copied() {
                let laeuft_hinein = viertel < von && von - viertel < 4;
                if viertel == ende {
                    viertel = von;
                } else if !(von..ende).contains(&viertel) && !laeuft_hinein {
                    let im_takt = (viertel - von).rem_euclid(4);
                    viertel = if von + im_takt < ende {
                        von + im_takt
                    } else {
                        von + (viertel - von).rem_euclid(ende - von)
                    };
                }
            }
            if viertel == takte * 4 {
                viertel = 0;
            }
            soll.push((frame, 30 + viertel as u8));
            viertel += 1;
            frame += VIERTEL;
        }
        soll
    }

    /// Gewaehlte Takte kreisen, auf das Sample genau. Jeder Schlag jedes Umlaufs liegt, wo die Regel ihn haben will:
    /// aus der Ferne, kurz davor, mitten darin und von dahinter; ueber einen neuen Kreis im laufenden; und nach dem
    /// Ausschalten laeuft das Stueck weiter, wo der Kopf steht. Gemeldete Stelle, Runde und Lage stimmen in jedem Block,
    /// bei Bloecken kleiner und groesser als ein Paket.
    #[test]
    fn gewaehlte_takte_kreisen_auf_das_sample() {
        let faelle: [&[Kreisbefehl]; 8] = [
            // Takt 5 bis 8, waehrend Takt 1 laeuft: sofort hinein, auf denselben Schlag im Takt.
            &[(1_000, Some((16, 32))), (10 * TAKT + 30_000, None)],
            // Weniger als ein Takt davor: Er laeuft hinein.
            &[(TAKT + 30_000, Some((8, 16))), (6 * TAKT + 1_000, None)],
            // Genau ein Takt davor: Er springt.
            &[(TAKT - 10_000, Some((8, 16))), (6 * TAKT, None)],
            // Mitten darin, ein einzelner Takt.
            &[(30_000, Some((0, 4))), (5 * TAKT + 50_000, None)],
            // Von dahinter, und ein Kreis, der kuerzer ist als ein Takt.
            &[(3 * TAKT + 30_000, Some((4, 6))), (5 * TAKT, None)],
            // Zwei Schlaege ueber einen Taktstrich.
            &[(2 * TAKT + 1_000, Some((11, 13))), (4 * TAKT, None)],
            // Im letzten Schlag der Folge.
            &[
                (7 * TAKT + 80_000, Some((8, 16))),
                (10 * TAKT + 30_000, None),
            ],
            // Ein neuer Kreis im laufenden, enger und dann woanders.
            &[
                (1_000, Some((16, 32))),
                (3 * TAKT + 30_000, Some((16, 20))),
                (6 * TAKT + 50_000, Some((4, 12))),
                (9 * TAKT + 70_000, None),
            ],
        ];
        let projekt = taktprojekt(8, 30, None);
        for block in [64, 480, 512, 1_024] {
            for fall in faelle {
                let mut bank = Wechselbank::neu(&projekt, block);
                let mut befehle = Vec::new();
                for &(auftrag, stelle) in fall {
                    bank.spiele_bis(auftrag);
                    befehle.push((bank.kreise(stelle), stelle));
                }
                bank.spiele_bis(bank.frame + 2 * TAKT + 5_000);
                let soll = kreiskicks(8, &befehle, bank.frame);
                assert_eq!(bank.schlaege(), soll, "Block {block}, {fall:?}");
                bank.pruefe_kreis(&soll, &befehle);
                bank.ohne_luecke();
            }
        }
    }

    /// Ein liegender Ton klingt in jedem Umlauf: Er beginnt vor der Stelle und endet mitten in ihr. An jeder Naht setzt
    /// er ein und endet, wo er immer endet. Ein Ton, der ueber ihr Ende hinausreicht, endet dort mit einem Notenende.
    #[test]
    fn ein_liegender_ton_setzt_an_jeder_naht_ein() {
        // Es kreist Takt 2, Viertel 4 bis 8.
        for (ton, soll) in [
            (
                (3.0, 3.0),
                &[(3, 1), (6, 0), (8, 1), (10, 0), (12, 1), (14, 0)][..],
            ),
            (
                (7.0, 3.0),
                &[(7, 1), (8, 0), (11, 1), (12, 0), (15, 1), (16, 0)][..],
            ),
        ] {
            let mut bank = Wechselbank::neu(&taktprojekt(4, 30, Some(ton)), 480);
            bank.kreise(Some((4, 8)));
            bank.spiele_bis(4 * TAKT - 5_000);
            let bass: Vec<(u64, u8)> = bank
                .gehoert
                .iter()
                .filter(|g| g.ton == 20)
                .inspect(|g| assert_eq!(g.frame % VIERTEL, 0))
                .map(|g| (g.frame / VIERTEL, u8::from(g.an)))
                .collect();
            let bisher: Vec<(u64, u8)> = soll.iter().copied().filter(|(v, _)| *v < 16).collect();
            assert_eq!(bass, bisher, "Ton {ton:?}");
            bank.ohne_luecke();
        }
    }

    /// Eine Fahrt steht in jedem Umlauf, wo sie an dieser Stelle steht, und der Pegel auch: Was die Naht aufholt, ist
    /// Wert fuer Wert, was ein Start genau dort aufholt. Kontrolle: Am Anfang des Musters beginnt dieselbe Fahrt bei 0,
    /// hier mitten in der Strecke.
    #[test]
    fn eine_fahrt_steht_an_jeder_naht_an_ihrer_stelle() {
        const PAKET: u32 = 4_800;
        let bahnen = |payload: &CallbackPayload| -> Vec<CallbackData> {
            payload
                .events()
                .iter()
                .filter(|e| e.sample_offset == 0)
                .map(|e| e.data)
                .filter(|d| {
                    matches!(
                        d,
                        CallbackData::Fahrt { .. } | CallbackData::Automation { .. }
                    )
                })
                .collect()
        };
        let mut payload = CallbackPayload::with_capacity(EREIGNISSE_PRO_PAKET);
        let (mut start, _, _) = tauschplan(&bahnprojekt(true));
        start.seek(MusicalTime::ticks(1_920)).unwrap();
        start.plan_block(0, PAKET, &mut payload).unwrap();
        let soll = bahnen(&payload);
        assert_eq!(soll.len(), 2, "Filter und Pegel: {soll:?}");
        assert!(
            soll.iter().any(
                |d| matches!(d, CallbackData::Fahrt { t0, .. } if (t0 - 2.0 / 3.5).abs() < 1e-3)
            ),
            "Kontrolle: mitten in der Strecke, {soll:?}"
        );

        let (mut planner, _, _) = tauschplan(&bahnprojekt(true));
        assert!(planner.setze_kreis(Some((1_920, 3_840))).unwrap());
        let (mut gesprungen, mut naehte) = (false, 0);
        for paket in 0..100u64 {
            let ab = paket * u64::from(PAKET);
            let bericht = planner.plan_block(ab, PAKET, &mut payload).unwrap();
            if gesprungen {
                assert_eq!(bahnen(&payload), soll, "Paket {paket}");
                // Der Callback erfaehrt, wie lang der Kreis ist: zwei Schlaege. Was laenger klingt, endet dort.
                let grund = payload.events().iter().find_map(|e| match e.data {
                    CallbackData::Reset { reason } => Some(reason),
                    _ => None,
                });
                assert_eq!(grund, Some(ResetReason::Kreis { frames: 48_000 }));
                naehte += 1;
            }
            gesprungen = bericht.gesprungen;
        }
        assert!(naehte >= 5, "nur {naehte} Naehte");
    }

    /// Eine Aenderung im Kreis beendet ihn nicht: Eine Note mehr klingt ab dem Tausch in jedem Umlauf, und mit einem
    /// anderen Tempo laeuft er im neuen weiter - auch wenn der Tausch genau zwischen den Sprung und das Paket dahinter
    /// faellt. Seine Runde zaehlt weiter.
    #[test]
    fn eine_aenderung_laesst_den_kreis_laufen() {
        let projekt = taktprojekt(4, 30, None);
        for an_der_naht in [false, true] {
            // Es kreist Takt 1: dieselben Schlaege wie ein Muster aus einem Takt.
            let im_kreis = || {
                let mut bank = Wechselbank::neu(&projekt, 512);
                bank.kreise(Some((0, 4)));
                bank.spiele_bis(2 * TAKT + 10_000);
                while an_der_naht && !bank.cursor().is_multiple_of(TAKT) {
                    bank.spiele_bis(bank.frame + 512);
                }
                let tausch = bank.cursor();
                assert_eq!(tausch.is_multiple_of(TAKT), an_der_naht, "Vorbedingung");
                (bank, tausch)
            };

            let (mut bank, tausch) = im_kreis();
            bank.tausche(&mit_zusatz(&projekt, 80));
            bank.spiele_bis(6 * TAKT + 5_000);
            let mut soll = kicks(1, 30, 0, bank.frame);
            let zusatz = (0..6).map(|takt| (takt * TAKT + 84_000, 80));
            soll.extend(zusatz.filter(|(frame, _)| *frame >= tausch));
            soll.sort_unstable();
            assert_eq!(bank.schlaege(), soll, "an der Naht: {an_der_naht}");
            let kreis = bank.bloecke.last().unwrap().kreis.unwrap();
            assert_eq!((kreis.von_tick, kreis.bis_tick, kreis.runde), (0, 3_840, 6));
            bank.ohne_luecke();

            // 100 BPM: ein Viertel sind 28 800 Frames.
            let mut langsamer = taktprojekt(4, 30, None);
            langsamer.tempo = crate::projekt::TempoMap::constant(100.0);
            let global = langsamer.global_sequencer.as_mut().unwrap();
            global.state.tempo_bpm = 100.0;
            let (mut bank, tausch) = im_kreis();
            bank.tausche(&langsamer);
            bank.spiele_bis(tausch + 10 * 28_800);
            let neue: Vec<_> = bank
                .schlaege()
                .into_iter()
                .filter(|(frame, _)| *frame >= tausch)
                .collect();
            let viertel = tausch as f64 / VIERTEL as f64;
            let erster = tausch as f64 + (viertel.ceil() - viertel) * 28_800.0;
            assert!((neue[0].0 as f64 - erster).abs() <= 1.0, "{neue:?}");
            if an_der_naht {
                assert_eq!(neue[0], (tausch, 30), "der erste Schlag faellt nicht aus");
            }
            for paar in neue.windows(2) {
                assert_eq!(paar[1].0 - paar[0].0, 28_800);
                assert_eq!((paar[1].1 - 30) % 4, (paar[0].1 - 29) % 4);
            }
            assert!(neue.len() >= 9 && neue.iter().all(|(_, ton)| *ton < 34));
            assert!(bank.bloecke.last().unwrap().kreis.unwrap().runde >= 4);
            bank.ohne_luecke();
        }

        let mut bank = Wechselbank::neu(&projekt, 512);
        bank.kreise(Some((8, 12)));
        bank.spiele_bis(TAKT);
        assert!(bank.bloecke.last().unwrap().kreis.is_some());
        bank.tausche(&taktprojekt(2, 30, None));
        bank.spiele_bis(4 * TAKT);
        assert_eq!(bank.bloecke.last().unwrap().kreis, None);
        assert!(bank.schlaege().last().unwrap().1 < 38, "zwei Takte, rund");
        bank.ohne_luecke();
    }

    /// Ein Musterwechsel kommt auch im Kreis an: Der Auftrag wartet auf acht Takte, die es im Kreis nie gibt; der neue
    /// setzt an der naechsten Naht ein, bei seinem Takt 1 und ohne Kreis.
    #[test]
    fn ein_wartendes_muster_setzt_spaetestens_an_der_naht_ein() {
        const NAHT: u64 = 3 * TAKT;
        let mut bank = Wechselbank::neu(&taktprojekt(8, 30, None), 480);
        let ab = bank.kreise(Some((4, 8)));
        bank.spiele_bis(2 * TAKT + 30_000);
        let letzter = bank.bloecke.last().unwrap().ab;
        let (_, rest, _) = bank.stelle_an(&taktprojekt(1, 80, None), 8);
        assert!((rest - (NAHT - letzter) as f64 / TAKT as f64).abs() < 1e-9);
        bank.spiele_bis(NAHT + 2 * TAKT);
        let mut soll = kreiskicks(8, &[(ab, Some((4, 8)))], NAHT);
        soll.extend(kicks(1, 80, NAHT, bank.frame));
        assert_eq!(bank.schlaege(), soll);
        for b in &bank.bloecke {
            assert_eq!(b.kreis.is_some(), (ab..NAHT).contains(&b.ab), "ab {}", b.ab);
        }
        bank.ohne_luecke();
    }

    /// An der Naht kommt viel zusammen: 100 Toene enden, 100 laegen dort, und auf dem ersten Schlag beginnen
    /// 100. So viel fasst kein Paket. Der Lauf reisst nicht ab, kein Kick und kein Anschlag der Stelle fehlt; es fehlen nur
    ///      liegende Toene.
    #[test]
    fn an_der_naht_faellt_der_lauf_nicht_aus() {
        use crate::projekt::ObjectId;
        let mut projekt = taktprojekt(4, 30, Some((3.0, 3.0)));
        let bass = ObjectId("tausch-bass".into());
        let muster = projekt
            .patterns
            .iter_mut()
            .find(|m| m.notes.iter().any(|n| n.id == bass))
            .unwrap();
        let vorlage = muster.notes.iter().find(|n| n.id == bass).unwrap().clone();
        muster.notes.retain(|n| n.id != bass);
        // Es kreist Takt 2: 100 Toene davor beginnend, 100 auf seiner Eins, 100 ueber sein Ende hinaus.
        for (gruppe, ab) in [(0u8, 3.0), (1, 4.0), (2, 7.0)] {
            for i in 0..100 {
                let mut ton = vorlage.clone();
                ton.id = ObjectId(format!("viel-{gruppe}-{i:03}"));
                ton.start = MusicalTime::from_quarters(ab).unwrap();
                ton.duration = MusicalTime::from_quarters(1.5).unwrap();
                ton.pitch = 10 + gruppe;
                muster.notes.push(ton);
            }
        }
        let mut bank = Wechselbank::neu(&projekt, 480);
        let ab = bank.kreise(Some((4, 8)));
        bank.spiele_bis(4 * TAKT + 5_000);
        let soll = kreiskicks(4, &[(ab, Some((4, 8)))], bank.frame);
        let mut kicks = bank.schlaege();
        kicks.retain(|(_, ton)| *ton >= 30);
        assert_eq!(kicks, soll);
        let auf_der_eins = |naht: u64| {
            let schlaege = bank.schlaege();
            schlaege.iter().filter(|s| **s == (naht, 11)).count()
        };
        assert_eq!(
            [TAKT, 2 * TAKT, 3 * TAKT, 4 * TAKT].map(auf_der_eins),
            [100; 4]
        );
        bank.ohne_luecke();
    }

    /// Durch den Planungsdienst: Wo nichts laeuft, kreist nichts, und das Loesen ist dort kein Fehler. Was nicht geht, sagt
    /// ein Satz.
    #[test]
    fn ueber_den_dienst_kreist_nur_was_laeuft() {
        let mut leitung = TestLeitung::neu();
        let dienst = leitung.dienst.as_ref().unwrap();
        let satz = |bereich| {
            dienst
                .setze_kreis(u8::MAX, bereich)
                .map_err(|e| e.to_string())
        };
        assert_eq!(
            satz(Some((0, 960))),
            Err("Hier läuft gerade nichts".to_string())
        );
        assert_eq!(satz(None), Ok(()));
        let (planner, routing, _) = tauschplan(&tauschprojekt(true, false));
        dienst
            .aktiviere_nahtlos(u8::MAX, planner, routing, 0)
            .unwrap();
        assert_eq!(satz(Some((0, 960))), Ok(()));
        assert_eq!(
            satz(Some((0, 3_841))),
            Err("Diese Takte laufen gerade nicht".to_string())
        );
        assert_eq!(satz(None), Ok(()));
        assert!(matches!(
            dienst.setze_kreis(99, None),
            Err(EreignisFehler::Adresse(99))
        ));
        leitung.herunterfahren();
    }

    /// Dasselbe Muster mit den genannten Stellen (Anfang und Laenge in Vierteln) hintereinander ausgeschrieben.
    fn ausgeschrieben(
        projekt: &crate::projekt::Project,
        stellen: &[(f64, f64)],
    ) -> crate::projekt::Project {
        let mut projekt = projekt.clone();
        let global = projekt.global_sequencer.as_ref().unwrap();
        let id = global.state.playing_pattern_id.clone();
        let muster = projekt.patterns.iter_mut().find(|m| m.id == id).unwrap();
        let noten = std::mem::take(&mut muster.notes);
        let mut ziel = 0.0;
        for (nummer, &(ab, laenge)) in stellen.iter().enumerate() {
            for note in &noten {
                let start = note.start.quarters();
                if (ab..ab + laenge).contains(&start) {
                    let mut kopie = note.clone();
                    kopie.id = crate::projekt::ObjectId(format!("{}-{nummer}", note.id.0));
                    kopie.start = MusicalTime::from_quarters(ziel + start - ab).unwrap();
                    kopie.original_start = None;
                    muster.notes.push(kopie);
                }
            }
            ziel += laenge;
        }
        muster.length = MusicalTime::from_quarters(ziel).unwrap();
        projekt
    }

    /// Die Naht ist nicht zu hoeren, am PCM des echten Mixers: Takt 5 bis 8 im Kreis klingen Sample fuer Sample wie ein
    /// Muster, in dem dieselben Takte hintereinander ausgeschrieben stehen - der Einstieg aus Takt 1, zwei Naehte, der
    /// Ausklang von Kick und Bass ueber sie hinweg. Bei 128 BPM ist ein Schlag kein Vielfaches eines Pakets. Kontrollen:
    /// Um einen Frame verschoben ist es ein anderer Klang; an der Naht klingt etwas.
    #[test]
    fn die_naht_klingt_wie_ausgeschrieben() {
        const SCHLAG: u64 = 22_500;
        const FRAMES: u64 = 39 * SCHLAG + 20_000;
        // Der Bass klingt bis an die Naht. Ohne Kick auf der Zwei von Takt 1 und der Vier von Takt 5 klingt es im Kreis
        // anders als davor: Die Trommel ueberhoert ihre Tonhoehe.
        let mut stueck = taktprojekt(8, 30, Some((30.0, 2.0)));
        let stille = [1.0, 19.0].map(|v| MusicalTime::from_quarters(v).unwrap());
        for muster in &mut stueck.patterns {
            muster.notes.retain(|note| !stille.contains(&note.start));
        }
        stueck.tempo = crate::projekt::TempoMap::constant(128.0);
        stueck.global_sequencer.as_mut().unwrap().state.tempo_bpm = 128.0;
        // Aus Schlag 1 springt der Lauf auf den zweiten Schlag von Takt 5; danach zweimal ueber die Naht.
        let soll = ausgeschrieben(
            &stueck,
            &[(0.0, 1.0), (17.0, 15.0), (16.0, 16.0), (16.0, 8.0)],
        );
        let kreis = Tauschart::Kreis(16 * 960, 32 * 960);
        let im_kreis = rendere_mit_tausch(&stueck, &stueck, kreis, 5_000, FRAMES);
        let geschrieben = rendere_mit_tausch(&soll, &soll, Tauschart::Keiner, 0, FRAMES);
        assert_eq!(erste_abweichung(&im_kreis, &geschrieben), None);

        for naht in [16 * SCHLAG, 32 * SCHLAG] {
            let ab = naht as usize * 2;
            let laut = |teil: &[f32]| teil.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!(laut(&im_kreis[ab - 64..ab]) > 1e-4, "Naht {naht}: davor");
            assert!(laut(&im_kreis[ab..ab + 960]) > 1e-2, "Naht {naht}: danach");
            assert_ne!(
                im_kreis[ab..ab + 960],
                geschrieben[ab + 2..ab + 962],
                "Kontrolle: ein Frame daneben"
            );
        }
        let ohne = rendere_mit_tausch(&stueck, &stueck, Tauschart::Keiner, 0, 3 * SCHLAG);
        let ab = erste_abweichung(&ohne, &im_kreis[..ohne.len()])
            .expect("Kontrolle: der Kreis spielt andere Schlaege") as u64;
        assert!(
            (SCHLAG..SCHLAG + 480).contains(&ab),
            "bis zum Einstieg dasselbe, nicht bis Frame {ab}"
        );
    }

    /// Zu hoeren ist nur der Wechsel, am PCM des echten Mixers. Wechselt das Muster auf der Eins zu sich selbst, ist
    /// der Lauf Sample fuer Sample seine Schleife: Das kurze Paket vor der Grenze und der andere Plan dahinter aendern
    /// nichts.
    #[test]
    fn bis_zur_grenze_klingt_es_bitgleich_wie_der_alte() {
        const FRAMES: u64 = 3 * TAKT;
        const AUFTRAG: u64 = 47_360;
        let alt = tauschprojekt(true, false);
        let mut ohne_eins = tauschprojekt(true, false);
        for muster in &mut ohne_eins.patterns {
            muster.notes.retain(|n| n.start != MusicalTime::ZERO);
        }
        let schleife = rendere_mit_tausch(&alt, &alt, Tauschart::Keiner, 0, FRAMES);
        let zu_sich = rendere_mit_tausch(&alt, &alt, Tauschart::AufDerEins, AUFTRAG, FRAMES);
        assert_eq!(erste_abweichung(&schleife, &zu_sich), None);
        let anders = rendere_mit_tausch(&alt, &ohne_eins, Tauschart::AufDerEins, AUFTRAG, FRAMES);
        let ab = erste_abweichung(&schleife, &anders).expect("Kontrolle: der Kick fehlt") as u64;
        assert!(
            (TAKT..TAKT + 480).contains(&ab),
            "die erste Abweichung liegt auf der Grenze, nicht bei Frame {ab}"
        );
    }

    /// Der Weg durch den Planungsfaden: Ueber nichts Klingendem wartet niemand, und die Nummer bleibt frei. Ueber einem
    /// klingenden Plan steht der Wartende im Stand, bis ihn der Empfang eines neueren Auftrags wegnimmt.
    #[test]
    fn ueber_den_dienst_wartet_nur_wer_etwas_klingendes_vor_sich_hat() {
        let mut leitung = TestLeitung::neu();
        let projekt = tauschprojekt(true, false);
        let dienst = leitung.dienst.as_ref().unwrap();
        let neu = |kennung| {
            let (ende, melder) = tokio::sync::oneshot::channel();
            let art = Warteart::Neu {
                kennung,
                takte: 1,
                ende,
            };
            (art, melder)
        };
        let (planner, routing, _) = tauschplan(&projekt);
        let (art, _) = neu(1);
        let Ok(Warteantwort::KeinLauf(zurueck)) = dienst.warte(u8::MAX, planner, routing, 1, art)
        else {
            panic!("an einer leeren Adresse wartet niemand");
        };
        let (planner, routing) = *zurueck;
        let (epoche, uebernommen) = dienst
            .aktiviere_nahtlos(u8::MAX, planner, routing, 1)
            .unwrap();
        assert!(!uebernommen);

        leitung.empfaenger.as_mut().unwrap().beginne_block(64);
        let (planner, routing, _) = tauschplan(&projekt);
        let (art, mut melder) = neu(2);
        assert!(matches!(
            dienst.warte(u8::MAX, planner, routing, 2, art),
            Ok(Warteantwort::Wartet { epoche: e, .. }) if e == epoche
        ));
        let stand = Arc::clone(&leitung.stand);
        let bald = |soll: Option<u64>| {
            let frist = std::time::Instant::now() + Duration::from_secs(5);
            while stand.wartender(u8::MAX).map(|(kennung, _)| kennung) != soll {
                assert!(std::time::Instant::now() < frist, "nie {soll:?} im Stand");
                std::thread::sleep(Duration::from_millis(1));
            }
        };
        bald(Some(2));
        dienst.verwirf_wartenden(u8::MAX, 3);
        bald(None);
        assert_eq!(melder.try_recv(), Err(TryRecvError::Closed));
        leitung.herunterfahren();
    }

    /// Ein Projekt mit einem Audioclip auf der globalen Arrangementzeitlinie: ab Takt 0, Quellstart 0,25 s, Clipgain
    /// −6 dB, Format bekannt. Dazu das Fenster als synthetische Quelle.
    fn audioclip_plan() -> (
        BlockPlanner,
        ObjectHandle,
        u64,
        crate::decode::GeteilterTrack,
        f32,
    ) {
        use crate::projekt::{ClipContent, MusicalTime, SourceFormat, SourceTime};
        let mut projekt = migration::migrate(
            &json!({
                "v": 2,
                "tempo": 120.0,
                "spuren": [{ "name": "A" }],
                "clips": [
                    { "id": "eins", "pfad": "a.wav", "spur": 0, "startTakt": 1.0, "laengeTakte": 1.0 }
                ]
            }),
            "audioclip",
        )
        .unwrap();
        projekt.sources[0].format = Some(SourceFormat {
            sample_rate: RATE,
            channels: 2,
            frames: Some(400_000),
        });
        if let ClipContent::Audio { source_start, .. } = &mut projekt.clips[0].content {
            *source_start = SourceTime(0.25);
        }
        projekt.clips[0].start = MusicalTime::ZERO;
        projekt.clips[0].gain_db = -6.0;
        let plan = compile_project(&projekt, RATE).unwrap();
        assert!(plan.global_sequencer.is_none());
        assert_eq!(plan.resource_windows.len(), 1);
        let fenster = plan.resource_windows[0].clone();
        assert_eq!(fenster.deck_address, u8::MAX);
        let von = (fenster.source_start.0 * f64::from(RATE)).round() as u64;
        assert_eq!(von, 12_000);
        let frames = 96_000usize;
        let mut pcm = Vec::with_capacity(frames * 2);
        for n in 0..frames {
            let x = ((von as usize + n) as f32 * 0.013).sin() * 0.5;
            pcm.push(x);
            pcm.push(-0.5 * x);
        }
        let track = Arc::new(crate::decode::TrackPuffer::fuer_test(
            pcm.into_boxed_slice(),
            2,
            RATE,
            frames,
        ));
        let gain = 10.0f32.powf(-6.0f64 as f32 / 20.0);
        (
            BlockPlanner::new(plan.global_arrangement).unwrap(),
            fenster.source,
            von,
            track,
            gain,
        )
    }

    /// Rendert `bloecke` Hostblöcke zu 480 Frames und gibt die Summe vor dem Master zurück.
    fn rendere_vor_master(
        leitung: &mut TestLeitung,
        mixer: &mut crate::audio::Mixer,
        bloecke: usize,
    ) -> Vec<[f32; 2]> {
        use crate::audio::referenz::abgriff::{Abgriffstelle, Rekorder};
        mixer.abgriff = Some(Box::new(Rekorder::neu(2, bloecke * 480)));
        for _ in 0..bloecke {
            let mut block = vec![0.0f32; 480 * 2];
            let empfaenger = leitung.empfaenger.as_mut().unwrap();
            empfaenger.beginne_block(480);
            mixer.rendere_mit_bussen_ereignissen(&mut block, 2, None, None, Some(empfaenger));
        }
        mixer
            .abgriff
            .take()
            .unwrap()
            .summe(Abgriffstelle::VorMaster)
            .to_vec()
    }

    /// Offline-Render-Vergleich am echten Mixer: Der Audioclip der globalen Arrangementzeitlinie klingt aus seiner
    /// gebundenen Bank — ab dem Frame seines `ClipStart` Sample für Sample die Quelle ab ihrem Startframe mal
    /// Clipgain, an der Summe vor dem Master. Kontrolle: Dieselbe Bank mit einer fremden Epoche bleibt stumm (ein
    /// Kompilat bindet nie die Quelle eines anderen).
    #[test]
    fn audioclip_der_arrangementzeitlinie_klingt_im_mixer_aus_seiner_bank() {
        use crate::audio::{ClipFenster, ZeitlinienClipbank};
        use crate::commands::AudioBefehl;

        for fremde_epoche in [false, true] {
            let (planner, source, von, track, gain) = audioclip_plan();
            let mut leitung = TestLeitung::neu();
            let epoche = leitung
                .dienst
                .as_ref()
                .unwrap()
                .aktiviere_mit_routing(u8::MAX, planner, EreignisRouting::neu(&[]).unwrap(), 0)
                .unwrap();
            let mut mixer = crate::audio::Mixer::neu(RATE as f32);
            let bank_epoche = if fremde_epoche {
                epoche.wrapping_add(1)
            } else {
                epoche
            };
            let bank = ZeitlinienClipbank::neu(
                u8::MAX,
                bank_epoche,
                vec![ClipFenster::fuer_test(source, von, Arc::clone(&track))],
            )
            .unwrap();
            assert!(
                mixer
                    .befehl(AudioBefehl::ZeitlinienClips(u8::MAX, Some(Box::new(bank))))
                    .is_none(),
                "die erste Bank verdrängt nichts"
            );
            let summe = rendere_vor_master(&mut leitung, &mut mixer, 12);
            let erster = summe.iter().position(|f| f[0] != 0.0 || f[1] != 0.0);
            if fremde_epoche {
                assert_eq!(erster, None, "Kontrolle: fremde Epoche, kein Ton");
                leitung.herunterfahren();
                continue;
            }
            // Derselbe absolute Frame wie die Note in `audio_exakter_offset_ist_im_echten_mixerblock_hoerbar`:
            // Takt 0 der Zeitlinie liegt bei Geräteframe 1024.
            let erster = erster.expect("der Clip klingt");
            assert_eq!(erster, 1024, "der Clip beginnt am Frame seines ClipStart");
            let n_max = summe.len() - erster;
            assert!(n_max > 4_000);
            for n in 0..n_max {
                let (l, r) = track.frame(n);
                assert_eq!(
                    summe[erster + n],
                    [l * gain, r * gain],
                    "Frame {n} nach dem Start: Quelle ab Quellframe {von} mal Clipgain"
                );
            }
            leitung.herunterfahren();
        }
    }

    /// Der Clip aus [`audioclip_plan`], aber eine Viertel lang (24 000 Frames) und wahlweise mit Blenden (1/8 Viertel
    /// S-Kurve ein, 1/16 equal power aus), nur mit der Mindesthülle (5 ms) oder ganz ohne, und mit Warp-Dehnung 1,06
    /// (der Bounce dehnt nur bis ±8 %, `dehnung_sauber`).
    fn fade_warp_projekt(fade: Option<bool>, warp: bool) -> crate::projekt::Project {
        use crate::projekt::{ClipContent, MusicalTime, SourceFormat, SourceTime};
        let mut p = migration::migrate(
            &json!({
                "v": 2,
                "tempo": 120.0,
                "spuren": [{ "name": "A" }],
                "clips": [
                    { "id": "eins", "pfad": "a.wav", "spur": 0, "startTakt": 1.0, "laengeTakte": 1.0 }
                ]
            }),
            "fade-warp",
        )
        .unwrap();
        p.sources[0].format = Some(SourceFormat {
            sample_rate: RATE,
            channels: 2,
            frames: Some(96_000),
        });
        let c = &mut p.clips[0];
        c.start = MusicalTime::ZERO;
        c.duration = MusicalTime::from_quarters(1.0).unwrap();
        c.gain_db = -6.0;
        if let ClipContent::Audio {
            source_start,
            source_duration,
            warp: w,
            ..
        } = &mut c.content
        {
            *source_start = SourceTime(0.25);
            *source_duration = SourceTime(0.5);
            if warp {
                w.enabled = true;
                w.ratio = 1.06;
                w.preserve_pitch = true;
                *source_duration = SourceTime(0.5 / 1.06);
            }
        }
        match fade {
            Some(true) => {
                c.fades.fade_in = MusicalTime::from_quarters(0.125).unwrap();
                c.fades.fade_out = MusicalTime::from_quarters(0.0625).unwrap();
                c.fades.in_curve = "sKurve".into();
                c.fades.out_curve = "equalPower".into();
            }
            Some(false) => {}
            None => c.fades.minimum_ms = 0.0,
        }
        p
    }

    /// Clipfades und Warp, Offline-Render-Vergleich gegen den Bounce. Dasselbe Arrangement zweimal: als Bounce
    /// (`schnitt::arrangement::rendere` mit den Abschnitten aus `audio_abschnitte`, der gedehnte Clip aus derselben
    /// WSOLA wie `ws::quellbasis_mit_fassung`) und als globale Arrangementzeitlinie am echten Mixer mit echter
    /// Leitung, die Bank gebaut wie im Steuerpfad (`server::zeitlinienbank_fuer_test`). Verglichen wird ab dem Frame
    /// des `ClipStart` (1024) Frame für Frame bis hinter das Clipende.
    #[test]
    fn clipfades_und_warp_klingen_wie_der_bounce_desselben_arrangements() {
        use crate::audio::{ClipFenster, ZeitlinienClipbank};
        use crate::commands::AudioBefehl;
        use crate::schnitt::arrangement::{AudioBereit, audio_abschnitte};
        use crate::schnitt_spieler::Quellbasis;

        let n_quelle = 96_000usize;
        let mut pcm = Vec::with_capacity(n_quelle * 2);
        for n in 0..n_quelle {
            let x = (n as f32 * 0.013).sin() * 0.5 + (n as f32 * 0.0031).sin() * 0.2;
            pcm.push(x);
            pcm.push(-0.5 * x);
        }
        let quelle: crate::decode::GeteilterTrack = Arc::new(
            crate::decode::TrackPuffer::fuer_test(pcm.into_boxed_slice(), 2, RATE, n_quelle),
        );
        let dehne = |d: f64| -> crate::decode::GeteilterTrack {
            Arc::new(crate::schnitt_warp::dehne_mit_abbruch(&quelle, d, || false).unwrap())
        };

        // Die Zeitlinie am echten Mixer, mit der Bank aus `bank`.
        let zeitlinie = |p: &crate::projekt::Project,
                         bank: &dyn Fn(u32) -> ZeitlinienClipbank,
                         frames: usize|
         -> Vec<[f32; 2]> {
            let plan = compile_project(p, RATE).unwrap();
            let planner = BlockPlanner::new(plan.global_arrangement).unwrap();
            let mut leitung = TestLeitung::neu();
            let epoche = leitung
                .dienst
                .as_ref()
                .unwrap()
                .aktiviere_mit_routing(u8::MAX, planner, EreignisRouting::neu(&[]).unwrap(), 0)
                .unwrap();
            let mut mixer = crate::audio::Mixer::neu(RATE as f32);
            assert!(
                mixer
                    .befehl(AudioBefehl::ZeitlinienClips(
                        u8::MAX,
                        Some(Box::new(bank(epoche)))
                    ))
                    .is_none()
            );
            let summe =
                rendere_vor_master(&mut leitung, &mut mixer, (1024 + frames).div_ceil(480) + 1);
            leitung.herunterfahren();
            summe
        };
        // Der Bounce desselben Arrangements: die Summe der Root-Stems.
        let bounce = |p: &crate::projekt::Project| -> Vec<[f32; 2]> {
            let audio = audio_abschnitte(p, RATE)
                .unwrap()
                .into_iter()
                .map(|a| {
                    let basis = if crate::schnitt_warp::dehnung_sauber(a.clip.dehnung) != 1.0 {
                        Quellbasis::Voll(dehne(a.clip.dehnung))
                    } else {
                        Quellbasis::Voll(Arc::clone(&quelle))
                    };
                    AudioBereit::binde(a, basis, RATE)
                })
                .collect();
            let plan = crate::projekt::planung::compile_arrangement_pattern_plan(p, RATE).unwrap();
            let pack = crate::schnitt::arrangement::rendere(
                p.clone(),
                plan,
                &[],
                audio,
                &[],
                false,
                &mut || false,
            )
            .unwrap();
            (0..pack.frames)
                .map(|n| {
                    pack.stems.iter().fold([0.0f32; 2], |s, stem| {
                        let (l, r) = stem.pcm.frame(n);
                        [s[0] + l, s[1] + r]
                    })
                })
                .collect()
        };
        // Größte Abweichung ab Frame 1024 über die Länge des Bounce plus 480 Frames dahinter (dort muss die
        // Zeitlinie still sein wie der Bounce).
        let abstand = |zl: &[[f32; 2]], b: &[[f32; 2]]| -> f32 {
            let mut max = 0.0f32;
            for n in 0..(b.len() + 480) {
                let soll = b.get(n).copied().unwrap_or([0.0, 0.0]);
                let ist = zl[1024 + n];
                max = max
                    .max((ist[0] - soll[0]).abs())
                    .max((ist[1] - soll[1]).abs());
            }
            max
        };
        let alte_bank = |p: &crate::projekt::Project| {
            let plan = compile_project(p, RATE).unwrap();
            let f = plan.resource_windows[0].clone();
            let r = f64::from(RATE);
            let von = (f.source_start.0 * r).floor() as u64;
            let bis = ((f.source_end.0 * r).ceil() as u64).min(n_quelle as u64);
            let mut pcm = Vec::new();
            for i in von..bis {
                let (l, rechts) = quelle.frame(i as usize);
                pcm.push(l);
                pcm.push(rechts);
            }
            let track: crate::decode::GeteilterTrack =
                Arc::new(crate::decode::TrackPuffer::fuer_test(
                    pcm.into_boxed_slice(),
                    2,
                    RATE,
                    (bis - von) as usize,
                ));
            move |epoche: u32| {
                ZeitlinienClipbank::neu(
                    u8::MAX,
                    epoche,
                    vec![ClipFenster::fuer_test(f.source, von, Arc::clone(&track))],
                )
                .unwrap()
            }
        };

        for (fall, fade, warp) in [
            ("Blende und Warp", Some(true), true),
            ("nur Blende", Some(true), false),
            ("nur Warp, Mindesthülle", Some(false), true),
            ("Mindesthülle", Some(false), false),
        ] {
            let p = fade_warp_projekt(fade, warp);
            let b = bounce(&p);
            assert!(b.len() >= 24_000, "{fall}: Bounce {} Frames", b.len());
            let neu = zeitlinie(
                &p,
                &|e| {
                    crate::server::zeitlinienbank_fuer_test(&p, RATE, u8::MAX, e, &quelle, &dehne)
                        .unwrap()
                },
                b.len() + 480,
            );
            let a_neu = abstand(&neu, &b);
            let spitze = b.iter().fold(0.0f32, |m, f| m.max(f[0].abs()));
            eprintln!(
                "{fall}: Zeitlinie gegen Bounce max. Abweichung {a_neu:e} (Spitze {spitze:.3}, {} Frames)",
                b.len()
            );
            assert!(spitze > 0.1, "{fall}: der Bounce klingt");
            assert!(a_neu <= 1e-6, "{fall}: Abweichung {a_neu:e}");
            if fade == Some(true) || warp {
                let alt = zeitlinie(&p, &alte_bank(&p), b.len() + 480);
                let a_alt = abstand(&alt, &b);
                eprintln!("{fall}: Vergleichsbank gegen Bounce {a_alt:e}");
                assert!(
                    a_alt > 0.01,
                    "{fall}: die Kontrolle muss abweichen ({a_alt:e})"
                );
            }
        }

        let p = fade_warp_projekt(None, false);
        let neu = zeitlinie(
            &p,
            &|e| {
                crate::server::zeitlinienbank_fuer_test(&p, RATE, u8::MAX, e, &quelle, &dehne)
                    .unwrap()
            },
            24_960,
        );
        let alt = zeitlinie(&p, &alte_bank(&p), 24_960);
        assert_eq!(neu.len(), alt.len());
        let mut klingt = 0usize;
        for (n, (a, b)) in neu.iter().zip(&alt).enumerate() {
            assert_eq!(
                a, b,
                "Frame {n}: ohne Blende und Warp bitgleich zur Vergleichsbank"
            );
            klingt += usize::from(a[0] != 0.0);
        }
        assert!(klingt > 20_000, "die Kontrolle klingt ({klingt} Frames)");
    }

    /// Ein Audioclip für [`zeitlinie_klingt_wie_der_bounce_bei_dehnung_versatz_rate_und_ueberlappung`]: Lage und
    /// Länge in Vierteln, Quellstart, Zeitversatz, Polarität, Warp-Verhältnis (1 = aus) und Blenden (1/8 Viertel
    /// S-Kurve ein, 1/16 equal power aus; sonst nur die Mindesthülle).
    #[derive(Clone, Copy)]
    struct BounceClip {
        start_q: f64,
        dauer_q: f64,
        quelle_start_s: f64,
        versatz_ms: f64,
        polaritaet: bool,
        ratio: f64,
        blende: bool,
    }

    const SCHLICHT: BounceClip = BounceClip {
        start_q: 0.0,
        dauer_q: 1.0,
        quelle_start_s: 0.25,
        versatz_ms: 0.0,
        polaritaet: false,
        ratio: 1.0,
        blende: false,
    };

    /// Ein Projekt mit einer Spur und den Clips `clips` auf derselben Quelle `a.wav` (Rate `quellrate`, 2 s), −6 dB.
    fn bounce_projekt(quellrate: u32, clips: &[BounceClip]) -> crate::projekt::Project {
        use crate::projekt::{ClipContent, MusicalTime, SourceFormat, SourceTime};
        let liste: Vec<_> = (0..clips.len())
            .map(|i| {
                json!({ "id": format!("c{i}"), "pfad": "a.wav", "spur": 0, "startTakt": 1.0 + i as f64,
                        "laengeTakte": 1.0 })
            })
            .collect();
        let mut p = migration::migrate(
            &json!({ "v": 2, "tempo": 120.0, "spuren": [{ "name": "A" }], "clips": liste }),
            "bounce-projekt",
        )
        .unwrap();
        assert_eq!(p.sources.len(), 1, "eine Quelle für alle Clips");
        p.sources[0].format = Some(SourceFormat {
            sample_rate: quellrate,
            channels: 2,
            frames: Some(u64::from(quellrate) * 2),
        });
        for (c, b) in p.clips.iter_mut().zip(clips) {
            c.start = MusicalTime::from_quarters(b.start_q).unwrap();
            c.duration = MusicalTime::from_quarters(b.dauer_q).unwrap();
            c.gain_db = -6.0;
            c.offset_ms = b.versatz_ms;
            c.polarity = b.polaritaet;
            if let ClipContent::Audio {
                source_start,
                source_duration,
                warp: w,
                ..
            } = &mut c.content
            {
                *source_start = SourceTime(b.quelle_start_s);
                // Wie `import_cut`: Projektsekunden durch das Verhältnis (120 bpm: ein Viertel = 0,5 s).
                *source_duration = SourceTime(b.dauer_q * 0.5 / b.ratio);
                if b.ratio != 1.0 {
                    w.enabled = true;
                    w.ratio = b.ratio;
                    w.preserve_pitch = true;
                }
            }
            if b.blende {
                c.fades.fade_in = MusicalTime::from_quarters(0.125).unwrap();
                c.fades.fade_out = MusicalTime::from_quarters(0.0625).unwrap();
                c.fades.in_curve = "sKurve".into();
                c.fades.out_curve = "equalPower".into();
            }
        }
        p
    }

    /// Je Punkt ein Offline-Render-Vergleich am echten Mixer mit echter Leitung gegen `schnitt::arrangement::rendere`
    /// desselben Arrangements (Summe der Root-Stems), die Bank gebaut wie im Steuerpfad
    /// (`server::zeitlinienbank_fuer_test`: dieselbe Planarbeit, dieselbe Rechnung der eigenen Fenster wie
    /// `lade_eigen`), verglichen ab dem Frame des ersten `ClipStart` bis 480 Frames hinter das Ende des Bounce:
    ///
    /// 1. Warp 1,25 liegt über ±8 % — der Bounce spielt ungedehnt die ganze Viertel (24 000 Frames).
    /// 2. Zeitversatz und Polarität eines ungedehnten Clips (`quellstart_mit_versatz`, `wirksamer_pegel`), auch über den
    ///    Dateianfang hinaus (dort Stille wie im Bounce).
    #[test]
    fn zeitlinie_klingt_wie_der_bounce_bei_dehnung_versatz_rate_und_ueberlappung() {
        use crate::audio::{
            ClipEinstieg, ClipFenster, ClipHuelle, ClipInstanz, ZeitlinienClipbank,
        };
        use crate::commands::AudioBefehl;
        use crate::schnitt::arrangement::{AudioBereit, audio_abschnitte};
        use crate::schnitt_spieler::Quellbasis;

        // Zwei Sekunden je Quellrate; mit einem Anteil nahe 7,7 kHz (bei 44,1 kHz), an dem lineare Interpolation
        // sichtbar falsch wird.
        let quelle_mit = |rate: u32| -> crate::decode::GeteilterTrack {
            let n_quelle = rate as usize * 2;
            let mut pcm = Vec::with_capacity(n_quelle * 2);
            for n in 0..n_quelle {
                let x = (n as f32 * 0.013).sin() * 0.5
                    + (n as f32 * 0.0031).sin() * 0.2
                    + (n as f32 * 1.1).sin() * 0.15;
                pcm.push(x);
                pcm.push(-0.5 * x);
            }
            Arc::new(crate::decode::TrackPuffer::fuer_test(
                pcm.into_boxed_slice(),
                2,
                rate,
                n_quelle,
            ))
        };
        let zeitlinie = |p: &crate::projekt::Project,
                         bank: &dyn Fn(u32) -> ZeitlinienClipbank,
                         frames: usize|
         -> Vec<[f32; 2]> {
            let plan = compile_project(p, RATE).unwrap();
            let planner = BlockPlanner::new(plan.global_arrangement).unwrap();
            let mut leitung = TestLeitung::neu();
            let epoche = leitung
                .dienst
                .as_ref()
                .unwrap()
                .aktiviere_mit_routing(u8::MAX, planner, EreignisRouting::neu(&[]).unwrap(), 0)
                .unwrap();
            let mut mixer = crate::audio::Mixer::neu(RATE as f32);
            assert!(
                mixer
                    .befehl(AudioBefehl::ZeitlinienClips(
                        u8::MAX,
                        Some(Box::new(bank(epoche)))
                    ))
                    .is_none()
            );
            let summe =
                rendere_vor_master(&mut leitung, &mut mixer, (1024 + frames).div_ceil(480) + 1);
            leitung.herunterfahren();
            summe
        };
        let bounce = |p: &crate::projekt::Project,
                      quelle: &crate::decode::GeteilterTrack|
         -> Vec<[f32; 2]> {
            let audio = audio_abschnitte(p, RATE)
                .unwrap()
                .into_iter()
                .map(|a| {
                    let basis = if crate::schnitt_warp::dehnung_sauber(a.clip.dehnung) != 1.0 {
                        Quellbasis::Voll(Arc::new(
                            crate::schnitt_warp::dehne_mit_abbruch(quelle, a.clip.dehnung, || {
                                false
                            })
                            .unwrap(),
                        ))
                    } else {
                        Quellbasis::Voll(Arc::clone(quelle))
                    };
                    AudioBereit::binde(a, basis, RATE)
                })
                .collect();
            let plan = crate::projekt::planung::compile_arrangement_pattern_plan(p, RATE).unwrap();
            let pack = crate::schnitt::arrangement::rendere(
                p.clone(),
                plan,
                &[],
                audio,
                &[],
                false,
                &mut || false,
            )
            .unwrap();
            (0..pack.frames)
                .map(|n| {
                    pack.stems.iter().fold([0.0f32; 2], |s, stem| {
                        let (l, r) = stem.pcm.frame(n);
                        [s[0] + l, s[1] + r]
                    })
                })
                .collect()
        };
        let abstand = |zl: &[[f32; 2]], b: &[[f32; 2]]| -> (f32, usize) {
            let (mut max, mut anders) = (0.0f32, 0usize);
            for n in 0..(b.len() + 480) {
                let soll = b.get(n).copied().unwrap_or([0.0, 0.0]);
                let ist = zl[1024 + n];
                let d = (ist[0] - soll[0]).abs().max((ist[1] - soll[1]).abs());
                max = max.max(d);
                anders += usize::from(ist != soll);
            }
            (max, anders)
        };
        let bank_vorher = |p: &crate::projekt::Project,
                           quelle: &crate::decode::GeteilterTrack,
                           mit_huelle: bool| {
            let plan = compile_project(p, RATE).unwrap();
            let abschnitte = audio_abschnitte(p, RATE).unwrap();
            let r = f64::from(quelle.abtastrate());
            let fenster: Vec<_> = plan
                .resource_windows
                .iter()
                .map(|f| {
                    let von = (f.source_start.0 * r).floor() as u64;
                    let bis = ((f.source_end.0 * r).ceil() as u64).min(quelle.frames() as u64);
                    let mut pcm = Vec::new();
                    for i in von..bis {
                        let (l, rechts) = quelle.frame(i as usize);
                        pcm.push(l);
                        pcm.push(rechts);
                    }
                    let track: crate::decode::GeteilterTrack =
                        Arc::new(crate::decode::TrackPuffer::fuer_test(
                            pcm.into_boxed_slice(),
                            2,
                            quelle.abtastrate(),
                            (bis - von) as usize,
                        ));
                    (f.clone(), von, track)
                })
                .collect();
            let instanzen: Vec<_> = fenster
                .iter()
                .zip(&abschnitte)
                .map(|((f, _, _), a)| {
                    let (anfang, laenge, ein, aus) = a.huelle();
                    ClipInstanz {
                        container: f.clip,
                        occurrence: f.occurrence,
                        huelle: Some(ClipHuelle {
                            ab: (f.start_frame as i64 - anfang).max(0) as usize,
                            laenge,
                            ein,
                            aus,
                        }),
                        einstieg: ClipEinstieg::Quelle,
                        pegel: None,
                    }
                })
                .collect();
            move |epoche: u32| {
                let bank = ZeitlinienClipbank::neu(
                    u8::MAX,
                    epoche,
                    fenster
                        .iter()
                        .map(|(f, von, t)| ClipFenster::fuer_test(f.source, *von, Arc::clone(t)))
                        .collect(),
                )
                .unwrap();
                if mit_huelle {
                    bank.mit_instanzen(instanzen.clone()).unwrap()
                } else {
                    bank
                }
            }
        };

        let versetzt = BounceClip {
            versatz_ms: 7.3,
            polaritaet: true,
            blende: true,
            ..SCHLICHT
        };
        let ueber_den_anfang = BounceClip {
            quelle_start_s: 0.01,
            versatz_ms: 60.0,
            ..SCHLICHT
        };
        let ueberlappend = [
            SCHLICHT,
            BounceClip {
                start_q: 0.75,
                quelle_start_s: 1.0,
                ..SCHLICHT
            },
        ];
        let faelle: [(&str, u32, Vec<BounceClip>, Option<bool>); 6] = [
            (
                "1 Warp 1,25 über ±8 %",
                RATE,
                vec![BounceClip {
                    ratio: 1.25,
                    ..SCHLICHT
                }],
                Some(true),
            ),
            (
                "2a Versatz 7,3 ms, Polarität, Blende",
                RATE,
                vec![versetzt],
                Some(true),
            ),
            (
                "2b Versatz über den Dateianfang",
                RATE,
                vec![ueber_den_anfang],
                Some(true),
            ),
            (
                "3a Quelle 44,1 kHz",
                44_100,
                vec![BounceClip {
                    blende: true,
                    ..SCHLICHT
                }],
                Some(true),
            ),
            (
                "3b Quelle 44,1 kHz, Warp 1,06",
                44_100,
                vec![BounceClip {
                    ratio: 1.06,
                    blende: true,
                    ..SCHLICHT
                }],
                None,
            ),
            (
                "4 Überlappung zweier Clips",
                RATE,
                ueberlappend.to_vec(),
                Some(false),
            ),
        ];
        for (fall, quellrate, clips, gegen) in faelle {
            let quelle = quelle_mit(quellrate);
            let p = bounce_projekt(quellrate, &clips);
            let b = bounce(&p, &quelle);
            let spitze = b.iter().fold(0.0f32, |m, f| m.max(f[0].abs()));
            assert!(spitze > 0.1, "{fall}: der Bounce klingt");
            let dehne = |d: f64| -> crate::decode::GeteilterTrack {
                Arc::new(crate::schnitt_warp::dehne_mit_abbruch(&quelle, d, || false).unwrap())
            };
            let neu = zeitlinie(
                &p,
                &|e| {
                    crate::server::zeitlinienbank_fuer_test(&p, RATE, u8::MAX, e, &quelle, &dehne)
                        .unwrap()
                },
                b.len() + 480,
            );
            let (a_neu, n_neu) = abstand(&neu, &b);
            let klingend = b.iter().filter(|f| f[0] != 0.0).count();
            eprintln!(
                "{fall}: Zeitlinie gegen Bounce max. Abweichung {a_neu:e}, {n_neu} Frames anders \
                 (Bounce {} Frames, davon {klingend} klingend, Spitze {spitze:.3})",
                b.len()
            );
            if n_neu > 0 {
                let erste = (0..b.len()).find(|&n| neu[1024 + n] != b[n]);
                let letzte = (0..b.len()).rev().find(|&n| neu[1024 + n] != b[n]);
                eprintln!("{fall}: anders von {erste:?} bis {letzte:?}");
                for n in [0usize, 100, 12_000, 18_100, 23_000, 30_000, 41_000] {
                    eprintln!(
                        "  Frame {n}: Zeitlinie {:?} Bounce {:?}",
                        neu[1024 + n],
                        b.get(n)
                    );
                }
                for a in audio_abschnitte(&p, RATE).unwrap() {
                    let (anf, len, ein, aus) = a.huelle();
                    eprintln!(
                        "  Abschnitt start {} laenge {} quelle {} | Huelle {anf} {len} ein {} aus {}",
                        a.clip.start, a.clip.laenge, a.clip.quelle_start_s, ein.n, aus.n
                    );
                }
                for f in compile_project(&p, RATE).unwrap().resource_windows {
                    // Der Start dieses Fensters allein an einem frischen Clipspieler mit derselben Bank.
                    let mut c = crate::audio::zeitlinienclips::ZeitlinienClips::neu(RATE as f32);
                    c.setze_bank(Some(Box::new(
                        crate::server::zeitlinienbank_fuer_test(
                            &p,
                            RATE,
                            u8::MAX,
                            7,
                            &quelle,
                            &dehne,
                        )
                        .unwrap(),
                    )));
                    c.beginne_block(7);
                    let id = EventIdentity {
                        container: f.clip,
                        event: f.clip,
                        occurrence: f.occurrence,
                        loop_iteration: 0,
                        sub_index: 0,
                        reserved: 0,
                    };
                    let r = f64::from(quellrate);
                    c.starte(id, f.source, (f.source_start.0 * r).round() as u64, 0.5, 0);
                    let s: Vec<_> = (0..200).map(|_| c.naechstes().0).collect();
                    eprintln!(
                        "  Start allein: Zaehler {:?}, Frame 150 {}",
                        c.zaehler(),
                        s[150]
                    );
                    eprintln!(
                        "  Fenster clip {:?} occ {} frames {}..{} quelle {}..{}",
                        f.clip,
                        f.occurrence,
                        f.start_frame,
                        f.end_frame,
                        f.source_start.0,
                        f.source_end.0
                    );
                }
            }
            if fall.starts_with('4') {
                // Benannte Grenze: Nur bis zum zweiten `ClipStart` (Frame 18 000) ist die Zeitlinie hier
                // Bit für Bit der Bounce.
                let erste = (0..b.len()).find(|&n| neu[1024 + n] != b[n]);
                assert!(
                    erste.is_none_or(|n| n > 18_000),
                    "{fall}: bis zum zweiten ClipStart bitgleich ({erste:?})"
                );
            } else {
                assert_eq!(n_neu, 0, "{fall}: bitgleich (max. {a_neu:e})");
            }
            if let Some(mit_huelle) = gegen {
                let alt = zeitlinie(&p, &bank_vorher(&p, &quelle, mit_huelle), b.len() + 480);
                let (a_alt, n_alt) = abstand(&alt, &b);
                eprintln!(
                    "{fall}: Kontrolle Bank {} gegen Bounce {a_alt:e}, {n_alt} Frames anders",
                    if mit_huelle {
                        "mit Hüllen"
                    } else {
                        "ohne Hüllen"
                    }
                );
                assert!(
                    a_alt > 0.01,
                    "{fall}: die Kontrolle muss abweichen ({a_alt:e})"
                );
            }
            if fall.starts_with('4') {
                // Die Überblendkanten liegen wirklich im Vergleich: Der vordere Clip blendet über die Überlappung aus,
                // der hintere ein (beide länger als die Mindesthülle von 240 Frames).
                let a = audio_abschnitte(&p, RATE).unwrap();
                let kanten: Vec<_> = a.iter().map(|x| (x.huelle().2.n, x.huelle().3.n)).collect();
                eprintln!("{fall}: Kanten (ein, aus) je Abschnitt {kanten:?}");
                assert!(kanten[0].1 > 240 && kanten[1].0 > 240, "{kanten:?}");
            }
        }
    }

    /// Zwei Audioclips auf der globalen Arrangementzeitlinie: „eins“ klingt von Frame 0 bis 96 000, „zwei“ beginnt bei
    /// 48 000 — kurz hinter dem Tausch (47 360), sein Start steht also noch als Paket des Vorgängers im Ring. Der
    /// Nachfolger hat einen dritten Clip „aaa“ weit hinter dem Ausschnitt: Seine Kennung sortiert vor die anderen und
    /// verschiebt deren Handles und Fensterplätze. Die Bank des Nachfolgers geht wie in `ws.rs` vor dem Tausch
    /// hinaus.
    #[test]
    fn nahtloser_tausch_behaelt_klingende_audioclips() {
        use crate::audio::ZeitlinienClipbank;
        use crate::commands::AudioBefehl;
        use crate::projekt::{ClipContent, MusicalTime, SourceFormat, SourceTime};

        let n_quelle = 192_000usize;
        let mut pcm = Vec::with_capacity(n_quelle * 2);
        for n in 0..n_quelle {
            let x = (n as f32 * 0.011).sin() * 0.4 + (n as f32 * 0.0027).sin() * 0.2;
            pcm.push(x);
            pcm.push(-0.5 * x);
        }
        let quelle: crate::decode::GeteilterTrack = Arc::new(
            crate::decode::TrackPuffer::fuer_test(pcm.into_boxed_slice(), 2, RATE, n_quelle),
        );
        let dehne = |d: f64| -> crate::decode::GeteilterTrack {
            Arc::new(crate::schnitt_warp::dehne_mit_abbruch(&quelle, d, || false).unwrap())
        };
        // Kennung, Start und Länge in Vierteln, Quellstart in Sekunden; 120 bpm: ein Viertel = 24 000 Frames. „zzz“
        // (Viertel 24) steht in beiden: dieselbe Arrangementlänge.
        const GRUND: [(&str, f64, f64, f64); 3] = [
            ("eins", 0.0, 4.0, 0.25),
            ("zwei", 2.0, 2.0, 0.5),
            ("zzz", 24.0, 1.0, 0.0),
        ];
        const MEHR: [&str; 6] = ["aaa", "bbb", "ccc", "ddd", "eee", "fff"];
        let projekt = |mehr: bool| -> crate::projekt::Project {
            let mut liste: Vec<(&str, f64, f64, f64)> = GRUND.to_vec();
            if mehr {
                for (i, name) in MEHR.iter().enumerate() {
                    liste.push((name, 8.0 + 2.0 * i as f64, 1.0, 0.0));
                }
            }
            let clips: Vec<_> = liste
                .iter()
                .enumerate()
                // Dieselbe Lage schon im Dokument: Die Migration bemisst daraus das Arrangementende.
                .map(|(i, (name, start, laenge, _))| {
                    json!({ "id": name, "pfad": "a.wav", "spur": i % 2, "startTakt": 1.0 + start / 4.0, "laengeTakte": laenge / 4.0 })
                })
                .collect();
            let mut p = migration::migrate(
                &json!({ "v": 2, "tempo": 120.0, "spuren": [{ "name": "A" }, { "name": "B" }], "clips": clips }),
                "tausch",
            )
            .unwrap();
            for s in &mut p.sources {
                s.format = Some(SourceFormat {
                    sample_rate: RATE,
                    channels: 2,
                    frames: Some(n_quelle as u64),
                });
            }
            let geometrie: Vec<_> = liste
                .iter()
                .enumerate()
                .map(|(i, &(name, start, laenge, q0))| {
                    let id = migration::cut_clip_id(&p, &json!({ "id": name }), i);
                    (id, start, laenge, q0)
                })
                .collect();
            for c in &mut p.clips {
                let (_, start, laenge, q0) = geometrie
                    .iter()
                    .find(|(id, ..)| *id == c.id)
                    .expect("jeder Clip hat seine Geometrie")
                    .clone();
                c.start = MusicalTime::from_quarters(start).unwrap();
                c.duration = MusicalTime::from_quarters(laenge).unwrap();
                if let ClipContent::Audio {
                    source_start,
                    source_duration,
                    ..
                } = &mut c.content
                {
                    *source_start = SourceTime(q0);
                    *source_duration = SourceTime(laenge * 0.5);
                }
            }
            p
        };
        let (pa, pb) = (projekt(false), projekt(true));
        let handle = |p: &crate::projekt::Project, name: &str| {
            let plan = compile_project(p, RATE).unwrap();
            let id = migration::cut_clip_id(p, &json!({ "id": name }), 0);
            plan.registry.handle(&id).unwrap()
        };
        assert!(
            handle(&pa, "eins") != handle(&pb, "eins")
                || handle(&pa, "zwei") != handle(&pb, "zwei"),
            "die zusätzlichen Clips müssen die Handles verschieben"
        );
        let planer = |p: &crate::projekt::Project| {
            let plan = compile_project(p, RATE).unwrap();
            let mut planner = BlockPlanner::new(plan.global_arrangement).unwrap();
            planner.merke_kennungen(Arc::new(plan.registry));
            planner
        };

        const HOST: usize = 256;
        const TAUSCH: u64 = 47_360;
        const FRAMES: u64 = 110_080;
        // 0: kein Tausch · 1: nahtlos mit Bank · 2: nahtlos, die Bank wird geräumt
        let rendere = |art: u8| -> Vec<f32> {
            let (mut steuer, mut empfaenger, _, stand) = rohe_testzeitlinie(EREIGNISSE_PRO_PAKET);
            steuer.adresse = u8::MAX;
            empfaenger.zeitlinien[0].adresse = u8::MAX;
            let (antwort, _empfang) = mpsc::sync_channel(1);
            steuer.installiere(planer(&pa), EreignisRouting::neu(&[]).unwrap(), 0, antwort);
            steuer.aktiv.as_mut().unwrap().auftrag = 1;
            let epoche = steuer.aktiv.as_ref().unwrap().epoche;
            let mut mixer = crate::audio::Mixer::neu(RATE as f32);
            let bank = crate::server::zeitlinienbank_fuer_test(
                &pa,
                RATE,
                u8::MAX,
                epoche,
                &quelle,
                &dehne,
            )
            .unwrap()
            .mit_auftrag(1);
            assert!(
                mixer
                    .befehl(AudioBefehl::ZeitlinienClips(u8::MAX, Some(Box::new(bank))))
                    .is_none()
            );
            let mut pcm = Vec::with_capacity(FRAMES as usize * 2);
            let mut gerendert = 0u64;
            let mut getauscht = art == 0;
            while gerendert < FRAMES {
                if !getauscht && gerendert >= TAUSCH {
                    let neu: Option<Box<ZeitlinienClipbank>> = (art == 1).then(|| {
                        Box::new(
                            crate::server::zeitlinienbank_fuer_tausch_test(
                                &pb,
                                RATE,
                                u8::MAX,
                                2,
                                &quelle,
                                &dehne,
                            )
                            .unwrap(),
                        )
                    });
                    // Wie `ws.rs`: die Bank (oder das Räumen) vor dem Tausch.
                    let _ = mixer.befehl(AudioBefehl::ZeitlinienClips(u8::MAX, neu));
                    let ok = steuer
                        .uebernimm_nahtlos(planer(&pb), EreignisRouting::neu(&[]).unwrap(), &stand)
                        .is_ok();
                    assert!(ok, "der klingende Plan muss sich nahtlos übernehmen lassen");
                    steuer.aktiv.as_mut().unwrap().auftrag = 2;
                    getauscht = true;
                }
                steuer.fuelle(1, &stand);
                let mut block = vec![0.0f32; HOST * 2];
                empfaenger.beginne_block(HOST);
                mixer.rendere_mit_bussen_ereignissen(
                    &mut block,
                    2,
                    None,
                    None,
                    Some(&mut empfaenger),
                );
                pcm.extend(block);
                gerendert += HOST as u64;
            }
            assert!(getauscht);
            let bild = stand.standbild();
            assert_eq!(bild.plan_unterlaeufe, 0, "Art {art}: Lücke im Plan");
            assert_eq!(bild.spaete_ereignisse, 0, "Art {art}: Ereignisse zu spät");
            pcm
        };
        let soll = rendere(0);
        let spitze = |von: usize, bis: usize| {
            soll[von * 2..bis * 2]
                .iter()
                .fold(0.0f32, |m, x| m.max(x.abs()))
        };
        assert!(spitze(10_000, 40_000) > 0.1, "„eins“ klingt vor dem Tausch");
        assert!(
            spitze(60_000, 90_000) > 0.1,
            "beide klingen nach dem Tausch"
        );
        let ist = rendere(1);
        let erste = soll.iter().zip(&ist).position(|(a, b)| a != b);
        assert_eq!(
            erste, None,
            "der nahtlose Tausch muss klingen wie kein Tausch (erste Abweichung bei Sample {erste:?})"
        );
        let vorher = rendere(2);
        let anders = soll.iter().zip(&vorher).filter(|(a, b)| a != b).count();
        eprintln!(
            "nahtlos mit Bank 0 von {} Samples anders; mit geräumter Bank {anders} anders",
            soll.len()
        );
        assert!(
            anders > 50_000,
            "die Kontrolle (Bank geräumt) muss abweichen ({anders})"
        );
    }

    /// Wie [`audioclip_plan`], aber der Clip liegt auf einer Spur des Decks A, das das Arrangement
    /// führt. Der Übersetzer legt das Fenster mit der Deckadresse 0 an.
    fn deck_audioclip_plan() -> (
        BlockPlanner,
        ObjectHandle,
        u64,
        crate::decode::GeteilterTrack,
        f32,
    ) {
        use crate::projekt::{ClipContent, MusicalTime, SourceFormat, SourceTime, TransportOwner};
        let mut projekt = migration::migrate(
            &json!({
                "schnitt": {
                    "v": 2,
                    "tempo": 120.0,
                    "spuren": [{ "name": "A" }],
                    "clips": [
                        { "id": "eins", "pfad": "a.wav", "spur": 0, "startTakt": 1.0, "laengeTakte": 1.0 }
                    ]
                },
                "decks": [{ "deck": "a" }]
            }),
            "deckclip",
        )
        .unwrap();
        projekt.sources[0].format = Some(SourceFormat {
            sample_rate: RATE,
            channels: 2,
            frames: Some(400_000),
        });
        if let ClipContent::Audio { source_start, .. } = &mut projekt.clips[0].content {
            *source_start = SourceTime(0.25);
        }
        projekt.clips[0].start = MusicalTime::ZERO;
        projekt.clips[0].gain_db = -6.0;
        projekt.decks[0].transport.owner = TransportOwner::Arrangement;
        // Ein Deck startet seine Zeitlinie nur, wenn sein Transport spielt — die Aktivierung setzt das sonst über
        // `setze_transport`; hier steht es im Projekt wie die globale Arrangementzeitlinie, die immer spielt.
        projekt.decks[0].transport.playing = true;
        projekt.tracks[0].deck_id = Some(projekt.decks[0].id.clone());
        // Beidseitig: Das Deck listet die Spur, die Spur nennt das Deck (`validation.rs`).
        let spur = projekt.tracks[0].id.clone();
        projekt.decks[0].track_ids.push(spur);
        let plan = compile_project(&projekt, RATE).unwrap();
        let fenster: Vec<_> = plan
            .resource_windows
            .iter()
            .filter(|f| f.deck_address == 0)
            .cloned()
            .collect();
        assert_eq!(fenster.len(), 1, "das Fenster trägt die Deckadresse");
        assert!(
            plan.resource_windows.iter().all(|f| f.deck_address == 0),
            "die globale Zeitlinie bekommt den Clip des Decks nicht"
        );
        let fenster = fenster[0].clone();
        let von = (fenster.source_start.0 * f64::from(RATE)).round() as u64;
        let frames = 96_000usize;
        let mut pcm = Vec::with_capacity(frames * 2);
        for n in 0..frames {
            let x = ((von as usize + n) as f32 * 0.013).sin() * 0.5;
            pcm.push(x);
            pcm.push(-0.5 * x);
        }
        let track = Arc::new(crate::decode::TrackPuffer::fuer_test(
            pcm.into_boxed_slice(),
            2,
            RATE,
            frames,
        ));
        let index = plan.decks.iter().position(|d| d.deck_address == 0).unwrap();
        let mut decks = plan.decks;
        let deckplan = decks.swap_remove(index);
        assert_eq!(deckplan.owner, TransportOwner::Arrangement);
        (
            BlockPlanner::new(deckplan).unwrap(),
            fenster.source,
            von,
            track,
            10.0f32.powf(-6.0f64 as f32 / 20.0),
        )
    }

    /// Eine aufgezeichnete Stereospur.
    type Spur = Vec<[f32; 2]>;

    /// Rendert und gibt `(vor Kanalfx Kanal 0, nach Fader Kanal 0, Summe vor Master)` zurück.
    fn rendere_kanal_null(
        leitung: &mut TestLeitung,
        mixer: &mut crate::audio::Mixer,
        bloecke: usize,
    ) -> (Spur, Spur, Spur) {
        use crate::audio::referenz::abgriff::{Abgriffstelle, Rekorder};
        mixer.abgriff = Some(Box::new(Rekorder::neu(2, bloecke * 480)));
        for _ in 0..bloecke {
            let mut block = vec![0.0f32; 480 * 2];
            let empfaenger = leitung.empfaenger.as_mut().unwrap();
            empfaenger.beginne_block(480);
            mixer.rendere_mit_bussen_ereignissen(&mut block, 2, None, None, Some(empfaenger));
        }
        let r = mixer.abgriff.take().unwrap();
        (
            r.kanal(Abgriffstelle::VorKanalfx, 0).to_vec(),
            r.kanal(Abgriffstelle::NachFader, 0).to_vec(),
            r.summe(Abgriffstelle::VorMaster).to_vec(),
        )
    }

    /// Deckzeitlinien binden. Der Audioclip der Arrangementzeitlinie von Deck A klingt aus seiner Bank (Adresse 0)
    /// im Kanal A — vor dem Insert Sample für Sample die Quelle ab ihrem Startframe mal Clipgain, ab dem Frame
    /// seines `ClipStart`. Trim und Kanalfader wirken auf ihn (ein Clip in der Summe sähe keinen der beiden).
    #[test]
    fn audioclip_der_deckzeitlinie_klingt_im_kanal_seines_decks() {
        use crate::audio::{ClipFenster, ZeitlinienClipbank};
        use crate::commands::AudioBefehl;
        use crate::deck::DeckId;

        // (Fall, fremde Epoche, Trim dB, Fader dB)
        for (fall, fremd, trim, fader) in [
            ("gebunden", false, 0.0f32, 0.0f32),
            ("fremde Epoche", true, 0.0, 0.0),
            ("Trim -6 dB", false, -6.0, 0.0),
            ("Fader -96 dB", false, 0.0, -96.0),
        ] {
            let (planner, source, von, track, gain) = deck_audioclip_plan();
            let mut leitung = TestLeitung::neu();
            let epoche = leitung
                .dienst
                .as_ref()
                .unwrap()
                .aktiviere_mit_routing(0, planner, EreignisRouting::neu(&[]).unwrap(), 0)
                .unwrap();
            let mut mixer = crate::audio::Mixer::neu(RATE as f32);
            if trim != 0.0 {
                assert!(
                    mixer
                        .befehl(AudioBefehl::DeckTrimDb(DeckId::A, trim))
                        .is_none()
                );
            }
            if fader != 0.0 {
                assert!(
                    mixer
                        .befehl(AudioBefehl::DeckGainDb(DeckId::A, fader))
                        .is_none()
                );
            }
            let bank_epoche = if fremd {
                epoche.wrapping_add(1)
            } else {
                epoche
            };
            let bank = ZeitlinienClipbank::neu(
                0,
                bank_epoche,
                vec![ClipFenster::fuer_test(source, von, Arc::clone(&track))],
            )
            .unwrap();
            // Eine Bank mit fremder Adresse wird nie gesetzt: Sie kommt sofort als Abfall zurück.
            let falsch = ZeitlinienClipbank::neu(
                0,
                bank_epoche,
                vec![ClipFenster::fuer_test(source, von, Arc::clone(&track))],
            )
            .unwrap();
            assert!(
                mixer
                    .befehl(AudioBefehl::ZeitlinienClips(1, Some(Box::new(falsch))))
                    .is_some(),
                "{fall}: Adresse und Bank passen nicht — sofort in den Abfall"
            );
            assert!(
                mixer
                    .befehl(AudioBefehl::ZeitlinienClips(0, Some(Box::new(bank))))
                    .is_none(),
                "{fall}: die erste Bank verdrängt nichts"
            );
            let (vor, nach, summe) = rendere_kanal_null(&mut leitung, &mut mixer, 12);
            let erster = vor.iter().position(|f| f[0] != 0.0 || f[1] != 0.0);
            if fremd {
                assert_eq!(erster, None, "Kontrolle {fall}: kein Ton im Kanal");
                assert!(
                    summe.iter().all(|f| f == &[0.0, 0.0]),
                    "und keiner in der Summe"
                );
                leitung.herunterfahren();
                continue;
            }
            let erster = erster.expect("der Clip klingt im Kanal");
            assert_eq!(
                erster, 1024,
                "{fall}: der Clip beginnt am Frame seines ClipStart"
            );
            let n_max = vor.len() - erster;
            assert!(n_max > 4_000);
            if trim == 0.0 && fader == 0.0 {
                for n in 0..n_max {
                    let (l, r) = track.frame(n);
                    let soll = [l * gain, r * gain];
                    let ist = vor[erster + n];
                    assert!(
                        (ist[0] - soll[0]).abs() <= 1e-6 && (ist[1] - soll[1]).abs() <= 1e-6,
                        "{fall}, Frame {n}: vor dem Insert {ist:?} statt {soll:?}"
                    );
                }
                assert!(
                    summe[erster..].iter().any(|f| f[0].abs() > 0.05),
                    "{fall}: der Kanal geht in die Summe"
                );
            }
            // Spät im Lauf, wenn jede Rampe steht: das Verhältnis zur Quelle mal Clipgain.
            let verhaeltnis = |spur: &[[f32; 2]]| {
                let (mut z, mut q) = (0.0f64, 0.0f64);
                for n in (n_max - 2_000)..n_max {
                    let (l, _) = track.frame(n);
                    z += f64::from(spur[erster + n][0]) * f64::from(l * gain);
                    q += f64::from(l * gain).powi(2);
                }
                z / q
            };
            if trim != 0.0 {
                let v = verhaeltnis(&vor);
                assert!(
                    (v - 0.5012).abs() < 0.01,
                    "{fall}: Trim wirkt auf den Clip, Faktor {v}"
                );
            }
            if fader != 0.0 {
                let v_vor = verhaeltnis(&vor);
                let v_nach = verhaeltnis(&nach);
                assert!(
                    (v_vor - 1.0).abs() < 1e-3,
                    "{fall}: vor dem Fader unverändert, {v_vor}"
                );
                assert!(
                    v_nach.abs() < 1e-3,
                    "{fall}: der Fader nimmt den Clip weg, {v_nach}"
                );
            }
            // Räumen wie nach `seqZeitlinieStopp`.
            if trim == 0.0 && fader == 0.0 {
                assert!(
                    mixer
                        .befehl(AudioBefehl::ZeitlinienClips(0, None))
                        .is_none(),
                    "die abgelöste Bank wartet in `vorige`, solange eine Stimme aus ihr liest"
                );
                assert!(
                    mixer.zeitlinien_clips_abfall().is_none(),
                    "vor dem Ausblenden geht nichts hinaus"
                );
                let (vor, _, _) = rendere_kanal_null(&mut leitung, &mut mixer, 1);
                assert!(
                    vor[200..].iter().all(|f| f == &[0.0, 0.0]),
                    "nach 2 ms Ausblendung ist der Kanal still"
                );
                assert_eq!(
                    Arc::strong_count(&track),
                    2,
                    "die Bank hält den Puffer noch"
                );
                let abfall = mixer
                    .zeitlinien_clips_abfall()
                    .expect("die Bank geht in den Abfall");
                drop(abfall); // auf dem Steuerpfad
                assert_eq!(
                    Arc::strong_count(&track),
                    1,
                    "der Puffer ist frei, keine Stimme hält ihn"
                );
            }
            leitung.herunterfahren();
        }
    }

    /// Ein stehender Plan, dessen Pakete leer und lückenlos sind.
    fn stehender_plan() -> BlockPlanner {
        let raw = json!({"bpm": 120, "laeuft": false, "muster": [[true], [], [], []]});
        let projekt = migration::migrate(&raw, "stand").unwrap();
        let mut plan = compile_project(&projekt, RATE).unwrap();
        BlockPlanner::new(plan.global_sequencer.take().unwrap()).unwrap()
    }

    /// Ein stehender oder ein laufender Plan, von Hand getaktet: je Hostblock einmal füllen, einmal rufen. Gibt
    /// Unterläufe, späte Ereignisse, angewendete Ereignisse und gefüllte Pakete zurück.
    fn lauf_von_hand(steht: bool, bloecke: &[usize], frames: u64) -> (u64, u64, usize, u64) {
        let (mut steuer, mut empfaenger, _, stand) = rohe_testzeitlinie(EREIGNISSE_PRO_PAKET);
        let (planner, routing) = if steht {
            (stehender_plan(), EreignisRouting::neu(&[]).unwrap())
        } else {
            let (planner, routing, _) = tauschplan(&tauschprojekt(true, true));
            (planner, routing)
        };
        let (antwort, _empfang) = mpsc::sync_channel(1);
        steuer.installiere(planner, routing, 0, antwort);
        let mut angewendet = 0usize;
        let mut gerendert = 0u64;
        let mut runde = 0usize;
        while gerendert < frames {
            steuer.fuelle(1, &stand);
            let host = bloecke[runde % bloecke.len()];
            runde += 1;
            empfaenger.beginne_block(host);
            for offset in 0..host as u32 {
                empfaenger.wende_an(offset, |_, _, _, _| angewendet += 1);
            }
            gerendert += host as u64;
        }
        let bild = stand.standbild();
        drop(empfaenger);
        drop(steuer);
        (
            bild.plan_unterlaeufe,
            bild.spaete_ereignisse,
            angewendet,
            bild.vorgefuellte_pakete,
        )
    }

    /// Ein Paketwechsel mitten im Hostblock ist kein Planunterlauf.
    ///
    /// Pakete sind 512 Frames lang, der Host ruft mit 480: In 14 von 16 Blöcken endet ein Paket im Blockinneren.
    #[test]
    fn paketwechsel_im_hostblock_ist_kein_planunterlauf() {
        const FRAMES: u64 = 96_000;
        for steht in [true, false] {
            for bloecke in [
                &[480usize][..],
                &[441][..],
                &[1024][..],
                &[128][..],
                &[480, 128, 1024, 441, 1][..],
            ] {
                let (unterlaeufe, spaet, angewendet, pakete) =
                    lauf_von_hand(steht, bloecke, FRAMES);
                assert_eq!(
                    unterlaeufe, 0,
                    "steht={steht}, Hostblöcke {bloecke:?}: lückenlos gedeckte Blöcke melden keinen Unterlauf"
                );
                assert_eq!(spaet, 0, "steht={steht}, Hostblöcke {bloecke:?}");
                // Kontrolle: Der Lauf hat wirklich Pakete gewechselt, sonst belegte die Null nichts.
                assert!(
                    pakete >= FRAMES / u64::from(PLAN_FRAMES),
                    "steht={steht}, Hostblöcke {bloecke:?}: nur {pakete} Pakete gefüllt"
                );
                assert_eq!(
                    angewendet == 0,
                    steht,
                    "steht={steht}, Hostblöcke {bloecke:?}: {angewendet} Ereignisse angewendet"
                );
            }
        }
    }

    /// Kontrolle: Der echte Unterlauf bleibt gezählt, genau einer je Hostblock.
    #[test]
    fn leerer_ring_zaehlt_ab_dem_ersten_ungedeckten_hostblock() {
        let (mut steuer, mut empfaenger, _, stand) = rohe_testzeitlinie(EREIGNISSE_PRO_PAKET);
        let (antwort, _empfang) = mpsc::sync_channel(1);
        steuer.installiere(
            stehender_plan(),
            EreignisRouting::neu(&[]).unwrap(),
            0,
            antwort,
        );
        assert!(steuer.fuelle(1, &stand));
        assert_eq!(
            stand.standbild().vorgefuellte_pakete,
            PAKETE_PRO_ZEITLINIE as u64
        );
        for block in 0..12u64 {
            empfaenger.beginne_block(480);
            for offset in 0..480 {
                empfaenger.wende_an(offset, |_, _, _, _| {});
            }
            assert_eq!(
                stand.standbild().plan_unterlaeufe,
                block.saturating_sub(7),
                "Hostblock {block}: gedeckt sind die Frames 0 bis 4096"
            );
        }
        drop(empfaenger);
        drop(steuer);
    }

    /// Derselbe Unterlauf zählt auch in einem Block mit Ereignis: Endet das Paket im Hostblock und der Ring
    /// hat kein Folgepaket, fehlt dem Rest des Blocks der Plan. Mit Folgepaket zählt nichts.
    #[test]
    fn unterlauf_am_paketende_zaehlt_auch_im_block_mit_ereignis() {
        for pakete in [1u64, 2] {
            let (mut steuer, mut empfaenger, planstatus, stand) =
                rohe_testzeitlinie(EREIGNISSE_PRO_PAKET);
            let (mut planner, target) = live_plan();
            let routing = EreignisRouting::neu(&[(target, Stimme::Kick)]).unwrap();
            for index in 0..pakete {
                let mut paket = steuer.frei.pop().unwrap();
                planner
                    .plan_block(
                        index * u64::from(PLAN_FRAMES),
                        PLAN_FRAMES,
                        &mut paket.payload,
                    )
                    .unwrap();
                paket.stream_epoche = 1;
                paket.zeitlinien_epoche = 7;
                paket.routing = routing;
                steuer.bereit.push(paket).unwrap();
            }
            steuer.aktiv_ab.store(0, Ordering::Release);
            planstatus.store(planstatus_aktiv(7), Ordering::Release);

            // Der Trigger liegt auf Frame 0, das erste Paket endet bei 512 - mitten im Hostblock zu 600 Frames.
            empfaenger.beginne_block(600);
            let mut trigger = 0;
            for offset in 0..600 {
                empfaenger.wende_an(offset, |_, _, event, _| {
                    trigger += usize::from(event.kind == CallbackEventKind::TriggerOn);
                });
            }
            assert_eq!(
                trigger, 1,
                "{pakete} Pakete: der Trigger auf Frame 0 klingt"
            );
            assert_eq!(
                stand.standbild().plan_unterlaeufe,
                u64::from(pakete == 1),
                "{pakete} Pakete: ohne Folgepaket fehlt der Plan ab Frame 512, mit ihm nicht"
            );
            assert_eq!(stand.standbild().spaete_ereignisse, 0);
            drop(empfaenger);
            drop(steuer);
        }
    }

    /// Und eine echte Lücke zwischen zwei Paketen bleibt eine: Das Folgepaket beginnt 512 Frames hinter dem
    /// Ende seines Vorgängers. Die Deckungsmarke steht am Ende des Vorgängers, nicht am Blockanfang - sie
    /// verschluckt die Lücke nicht.
    #[test]
    fn luecke_zwischen_zwei_paketen_bleibt_ein_planunterlauf() {
        let (mut steuer, mut empfaenger, planstatus, stand) =
            rohe_testzeitlinie(EREIGNISSE_PRO_PAKET);
        let mut planner = stehender_plan();
        for start in [0u64, 1_024] {
            let mut paket = steuer.frei.pop().unwrap();
            planner
                .plan_block(start, PLAN_FRAMES, &mut paket.payload)
                .unwrap();
            paket.stream_epoche = 1;
            paket.zeitlinien_epoche = 7;
            steuer.bereit.push(paket).unwrap();
        }
        steuer.aktiv_ab.store(0, Ordering::Release);
        planstatus.store(planstatus_aktiv(7), Ordering::Release);
        for soll in 0..4u64 {
            empfaenger.beginne_block(480);
            for offset in 0..480 {
                empfaenger.wende_an(offset, |_, _, _, _| {});
            }
            assert_eq!(stand.standbild().plan_unterlaeufe, soll, "Hostblock {soll}");
        }
        drop(empfaenger);
        drop(steuer);
    }
}
