//! Der Sendespeicher der Steuerseite.
//!
//! Steuerpfad. Der Callback holt hoechstens 32 normale Befehle und
//! hoechstens 32 besitzfreie Haltepakete aus einer getrennten Prioritaetsspur.
//!
//! Wozu. Ein Regler, den jemand schnell zieht — oder ein Sturm von Werten —, füllt den Befehlsring.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, AtomicUsize, Ordering};
use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

use super::transport::{
    self, Befehlsordnung, Halt, PRIORITAETSPLAETZE, Prioritaet, Prioritaetsart, TransportEmpfaenger,
};
use rtrb::{Producer, RingBuffer};
use tracing::{error, info};

use super::reglermessung::{ReglerMarke, ReglerMessung, ReglerQuittung};
use super::telemetrie::jetzt_ns;
use super::{darf_reserve_nutzen, transport_reserve};
use crate::commands::{
    AudioBefehl, Befehlsart, FILTER_SCHLUESSEL_ZAHL, SCHLUESSEL_ZAHL, Schluessel,
};

/// Drei Sweep-Klassen je Filter, mit erstem und letztem Wert.
const FILTER_WARTEN_MAX: usize = FILTER_SCHLUESSEL_ZAHL * 6;

struct WartenderWert {
    schluessel: Schluessel,
    befehl: AudioBefehl,
    klasse: Option<(u8, bool)>,
    regler: Option<ReglerMarke>,
}

/// Der Takt, in dem der Faden den Speicher leert, solange etwas darin liegt — ein Wunsch, keine Zusage.
///
/// Der Schlaf (`park_timeout`) ist auf Windows gröber als die Anfrage, solange niemand die Systemuhr feiner
/// stellt. Der Endwert kommt also nach höchstens einem wirklichen Takt plus der Zeit, die der Ring zum Abfluss
/// braucht; eine Schranke von 5 ms gilt nirgends.
const TAKT: Duration = Duration::from_millis(5);

/// Wie lange der Faden schläft, wenn nichts im Speicher liegt. Er wird geweckt, sobald etwas hineinkommt; die Frist
/// dient dem Blick auf das Ende des Handles.
const RUHE: Duration = Duration::from_millis(250);

/// Höchstens eine Zeile je Sekunde im Laufprotokoll.
const ZEILE_ALLE: Duration = Duration::from_secs(1);

/// Ab wie vielen Befehlen im Ring ein absoluter Wert in den Speicher geht statt in den Ring: ein 256stel der
/// Kapazität (beim echten Ring 64), bei kleinen Ringen der Tests mindestens vier.
///
/// Zur Marke kommen hoechstens 207 wartende Werte. Die 271 normalen Befehle ergeben bei 21 ms keine
/// Stopfrist unter 100 ms.
pub(crate) fn marke(kapazitaet: usize) -> usize {
    (kapazitaet / 256).max(4)
}

/// 207 vorgeplante Plätze: 105 absolute Endwerte plus höchstens 102 Filterwerte.
fn vorrat() -> usize {
    #[cfg(test)]
    if crate::ressourcen::mutanten::aktiv("speicher_ohne_vorrat") {
        return 0;
    }
    SCHLUESSEL_ZAHL - FILTER_SCHLUESSEL_ZAHL + FILTER_WARTEN_MAX
}

/// Der Sendeweg unter einer Sperre: der Ring und daneben die Werte, die noch nicht hineinmussten.
pub(super) struct Sender {
    /// Der Erzeuger-Griff des Befehlsrings. Single-Producer: Nur wer die Sperre hält, schreibt.
    pub(super) ring: Producer<AudioBefehl>,
    /// Absolute Endwerte und geschützte Filterklassenfolge; vorn die älteste Aktualisierung.
    speicher: VecDeque<WartenderWert>,
    marke: usize,
    ordnung: Producer<Befehlsordnung>,
    prioritaet: Producer<Prioritaet>,
    empfaenger: Option<TransportEmpfaenger>,
    geordnet: bool,
    naechste_nummer: u64,
    zug_beginn_ns: u64,
    regler: Arc<ReglerMessung>,
    regler_aktuell: Option<ReglerMarke>,
}

impl Sender {
    fn plaetze(&self) -> usize {
        if self.geordnet {
            self.ring.slots().min(self.ordnung.slots())
        } else {
            self.ring.slots()
        }
    }

    fn nummer(&mut self) -> Option<u64> {
        self.naechste_nummer = self.naechste_nummer.checked_add(1)?;
        Some(self.naechste_nummer)
    }

    /// Vorpruefung und beide Pushes unter dem einzigen Producentenschloss.
    fn reihe(&mut self, befehl: AudioBefehl) -> Result<(), AudioBefehl> {
        self.reihe_mit_regler(befehl, None)
    }

    fn reihe_mit_regler(
        &mut self,
        befehl: AudioBefehl,
        regler: Option<ReglerMarke>,
    ) -> Result<(), AudioBefehl> {
        if !self.geordnet {
            return self.ring.push(befehl).map_err(|rtrb::PushError::Full(b)| b);
        }
        if self.plaetze() == 0 {
            return Err(befehl);
        }
        let Some(nummer) = self.nummer() else {
            return Err(befehl);
        };
        let _ = self.ordnung.push(Befehlsordnung {
            nummer,
            ziel: transport::ziel(&befehl),
            planfreigabe: None,
            gesendet_ns: transport::ziel(&befehl).map(|_| self.zug_beginn_ns),
            regler,
        });
        // Nur dieser Producer schreibt; der Consumer kann ausschliesslich Platz schaffen.
        self.ring.push(befehl).map_err(|rtrb::PushError::Full(b)| b)
    }

    fn halte_priorisiert(
        &mut self,
        halt: Halt,
        deckmarke: Option<(crate::deck::DeckId, u64)>,
    ) -> bool {
        if self.prioritaet.slots() == 0 {
            return false;
        }
        let Some(nummer) = self.nummer() else {
            return false;
        };
        self.prioritaet
            .push(Prioritaet {
                nummer,
                art: Prioritaetsart::Halt(halt),
                gesendet_ns: self.zug_beginn_ns,
                deckmarke,
            })
            .is_ok()
    }

    fn kapazitaet(&self) -> usize {
        self.ring.buffer().capacity()
    }

    fn stau(&self) -> usize {
        self.kapazitaet().saturating_sub(self.ring.slots())
    }

    /// Wie viele Plätze dieser Befehl nicht belegen darf: null für das Anhalten, sonst die Reserve.
    fn reserve_fuer(&self, befehl: &AudioBefehl) -> usize {
        if darf_reserve_nutzen(befehl) {
            0
        } else {
            transport_reserve(self.kapazitaet())
        }
    }

    /// Legt einen Befehl in den Ring. Gibt `false` zurück, wenn er nicht hineinpasste; der Aufrufer zählt ihn dann
    /// als verworfen.
    ///
    /// Jeder sechzehnte Befehl bekommt eine Zeitmarke vorweg.
    fn schiebe(&mut self, befehl: AudioBefehl, nummer: u64) -> bool {
        if self.geordnet
            && let Some(halt) = Halt::aus_befehl(&befehl)
        {
            return self.halte_priorisiert(halt, None);
        }
        if self.naechste_nummer.checked_add(2).is_none() {
            return false;
        }
        let reserve = self.reserve_fuer(&befehl);
        if self.plaetze() <= reserve {
            return false;
        }
        if nummer.is_multiple_of(16) && self.plaetze() >= 2 + reserve {
            let _ = self.reihe(AudioBefehl::Zeitmarke(jetzt_ns()));
        }
        self.reihe_mit_regler(befehl, self.regler_aktuell).is_ok()
    }

    /// Schiebt Werte aus dem Speicher in den Ring: der Reihe nach, solange Platz ist (mehr als die Reserve) und —
    /// mit `unter_marke` — der Stau unter der Marke liegt. Gibt zurück, wie viele hineingingen. Ein Wert, der nicht
    /// passt, bleibt vorn liegen.
    fn entleere(&mut self, unter_marke: bool) -> usize {
        let reserve = transport_reserve(self.kapazitaet());
        let mut weg = 0;
        while !self.speicher.is_empty() {
            if unter_marke && self.stau() >= self.marke {
                break;
            }
            if self.plaetze() <= reserve {
                break;
            }
            let Some(wartend) = self.speicher.pop_front() else {
                break;
            };
            match self.reihe_mit_regler(wartend.befehl, wartend.regler) {
                Ok(()) => weg += 1,
                Err(zurueck) => {
                    self.speicher.push_front(WartenderWert {
                        befehl: zurueck,
                        ..wartend
                    });
                    break;
                }
            }
        }
        weg
    }

    /// Ein absoluter Wert: in den Ring, solange nichts staut — sonst in den Speicher, wo er den älteren Wert
    /// desselben Schlüssels ersetzt.
    ///
    /// Wartet derselbe Schlüssel schon im Speicher, ersetzt der neue Wert ihn — auch bei freiem Ring. Ein Weg
    /// direkt in den Ring brächte ihn vor den älteren, der danach aus dem Speicher käme und gewönne.
    fn sende_absolut(
        &mut self,
        befehl: AudioBefehl,
        schluessel: Schluessel,
        nummer: u64,
        erlaubt: bool,
        zusammengefasst: &AtomicU64,
    ) -> bool {
        #[cfg(test)]
        if crate::ressourcen::mutanten::aktiv("speicher_aus") {
            return self.schiebe(befehl, nummer);
        }
        // Ohne laufenden Takt gibt es keine Endwertgarantie — dann ist jeder Wert ein Ereignis. Ein Wert, der an
        // ihm vorbeiginge, würde vom älteren desselben Schlüssels überholt, sobald der aus dem Speicher käme.
        if !erlaubt {
            #[cfg(test)]
            if crate::ressourcen::mutanten::aktiv("erlaubt_ohne_barriere") {
                return self.schiebe(befehl, nummer);
            }
            return self.sende_mit_barriere(befehl, nummer);
        }
        if let Some(stelle) = self
            .speicher
            .iter()
            .position(|w| w.schluessel == schluessel)
        {
            if let Some(alt) = self.speicher.remove(stelle)
                && let Some(m) = alt.regler
            {
                self.regler.ersetzt(m, self.regler_aktuell, jetzt_ns());
            }
            self.speicher.push_back(WartenderWert {
                schluessel,
                befehl,
                klasse: None,
                regler: self.regler_aktuell,
            });
            zusammengefasst.fetch_add(1, Ordering::Relaxed);
            return true;
        }
        if self.stau() < self.marke {
            return self.schiebe(befehl, nummer);
        }
        self.speicher.push_back(WartenderWert {
            schluessel,
            befehl,
            klasse: None,
            regler: self.regler_aktuell,
        });
        true
    }

    /// Wie beim absoluten Wert, aber ein Klassenanfang bleibt bestehen. Nur der jüngste
    /// Endwert derselben Klasse ist ersetzbar. Unterschiedliche Klassen bleiben in
    /// ihrer Sendereihenfolge.
    fn sende_mit_klasse(
        &mut self,
        befehl: AudioBefehl,
        schluessel: Schluessel,
        klasse: u8,
        nummer: u64,
        erlaubt: bool,
        zusammengefasst: &AtomicU64,
    ) -> bool {
        if !erlaubt {
            return self.sende_mit_barriere(befehl, nummer);
        }
        let letzte = self
            .speicher
            .iter()
            .rposition(|w| w.schluessel == schluessel);
        if let Some(stelle) = letzte
            && self.speicher[stelle].klasse == Some((klasse, false))
        {
            if let Some(alt) = self.speicher.remove(stelle)
                && let Some(m) = alt.regler
            {
                self.regler.ersetzt(m, self.regler_aktuell, jetzt_ns());
            }
            self.speicher.push_back(WartenderWert {
                schluessel,
                befehl,
                klasse: Some((klasse, false)),
                regler: self.regler_aktuell,
            });
            zusammengefasst.fetch_add(1, Ordering::Relaxed);
            return true;
        }
        if letzte.is_none() && self.stau() < self.marke {
            return self.schiebe(befehl, nummer);
        }
        if self.speicher.iter().filter(|w| w.klasse.is_some()).count() >= FILTER_WARTEN_MAX {
            return false;
        }
        let eintritt = letzte.is_none_or(|stelle| {
            self.speicher[stelle]
                .klasse
                .is_none_or(|(alte, _)| alte != klasse)
        });
        self.speicher.push_back(WartenderWert {
            schluessel,
            befehl,
            klasse: Some((klasse, eintritt)),
            regler: self.regler_aktuell,
        });
        true
    }

    /// Ein Ereignis oder eine Transaktion: erst die Barriere, dann der Befehl.
    fn sende_mit_barriere(&mut self, befehl: AudioBefehl, nummer: u64) -> bool {
        #[cfg(test)]
        if crate::ressourcen::mutanten::aktiv("barriere_aus") {
            return self.schiebe(befehl, nummer);
        }
        if self.speicher.is_empty() {
            return self.schiebe(befehl, nummer);
        }
        // Jeder Wert braucht mehr freie Plätze als die Reserve, der Befehl mehr als seine eigene.
        let reserve_werte = transport_reserve(self.kapazitaet());
        let reserve_befehl = self.reserve_fuer(&befehl);
        let noetig = self.speicher.len() + reserve_werte.max(reserve_befehl + 1);
        let abweisen = !darf_reserve_nutzen(&befehl);
        #[cfg(test)]
        let abweisen = if crate::ressourcen::mutanten::aktiv("barriere_reserve_null") {
            reserve_befehl > 0
        } else {
            abweisen
        };
        if self.plaetze() >= noetig {
            self.entleere(false);
        } else if abweisen {
            // Kein Platz für die Werte und den Befehl: wie bei vollem Ring abgewiesen, die Werte bleiben liegen.
            return false;
        }
        // Das Anhalten geht auch dann hinein, wenn für die Barriere kein Platz mehr ist.
        self.schiebe(befehl, nummer)
    }

    /// Ein Stapel, vollständig oder gar nicht — mit der Barriere davor (jeder Befehl des Stapels ist hier ein
    /// Ereignis, ohne Zusammenfassen: Die Befehle eines Stapels gehören zusammen).
    fn sende_alle(&mut self, befehle: Vec<AudioBefehl>, erster: u64) -> bool {
        if self.geordnet {
            return self.sende_alle_geordnet(befehle, erster);
        }
        self.sende_alle_fifo(befehle, erster)
    }

    fn sende_alle_geordnet(&mut self, befehle: Vec<AudioBefehl>, erster: u64) -> bool {
        let mut dringend = 0usize;
        let mut normal = 0usize;
        let mut i = 0;
        while i < befehle.len() {
            if let Some(halt) = Halt::aus_befehl(&befehle[i]) {
                dringend += 1;
                if let Some(AudioBefehl::DeckTransportMarke(d, _)) = befehle.get(i + 1)
                    && halt.ziel() == Some(transport::TransportZiel::Deck(*d))
                {
                    i += 1;
                }
            } else {
                normal += 1;
            }
            i += 1;
        }
        let reserve = if normal == 0 {
            0
        } else {
            transport_reserve(self.kapazitaet())
        };
        let barriere = if normal == 0 { 0 } else { self.speicher.len() };
        let ticketbedarf = befehle.len().saturating_mul(2).saturating_add(barriere) as u64;
        if self.prioritaet.slots() < dringend
            || self.plaetze() < normal + barriere + reserve
            || self.naechste_nummer.checked_add(ticketbedarf).is_none()
        {
            return false;
        }
        if barriere > 0 {
            self.entleere(false);
        }
        let mut iter = befehle.into_iter().peekable();
        let mut i = 0u64;
        while let Some(befehl) = iter.next() {
            if let Some(halt) = Halt::aus_befehl(&befehl) {
                let deckmarke = match iter.peek() {
                    Some(AudioBefehl::DeckTransportMarke(d, n))
                        if halt.ziel() == Some(transport::TransportZiel::Deck(*d)) =>
                    {
                        Some((*d, *n))
                    }
                    _ => None,
                };
                if deckmarke.is_some() {
                    let _ = iter.next();
                    i += 1;
                }
                let _ = self.halte_priorisiert(halt, deckmarke);
            } else {
                if erster.wrapping_add(i).is_multiple_of(16)
                    && self.plaetze() > iter.len() + reserve
                {
                    let _ = self.reihe(AudioBefehl::Zeitmarke(jetzt_ns()));
                }
                let _ = self.reihe(befehl);
            }
            i += 1;
        }
        true
    }

    fn sende_alle_fifo(&mut self, befehle: Vec<AudioBefehl>, erster: u64) -> bool {
        // Die Reserve: Ein Stapel, der mehr als Anhalten enthält, lässt sie frei.
        let nur_anhalten = befehle.iter().all(darf_reserve_nutzen);
        let reserve = if nur_anhalten {
            0
        } else {
            transport_reserve(self.kapazitaet())
        };
        let barriere_aus = {
            #[cfg(test)]
            {
                crate::ressourcen::mutanten::aktiv("barriere_aus")
            }
            #[cfg(not(test))]
            {
                false
            }
        };
        if !self.speicher.is_empty() && !barriere_aus {
            let reserve_werte = transport_reserve(self.kapazitaet());
            let noetig = self.speicher.len() + reserve_werte.max(befehle.len() + reserve);
            // Wie bei einem einzelnen Befehl: Ein Stapel, der mehr als Anhalten enthält, wird abgewiesen, wenn für die
            // Werte und ihn kein Platz ist — nach seiner Art, nicht nach der Grösse der Reserve.
            let abweisen = !nur_anhalten;
            #[cfg(test)]
            let abweisen = if crate::ressourcen::mutanten::aktiv("barriere_reserve_null") {
                reserve > 0
            } else {
                abweisen
            };
            if self.plaetze() >= noetig {
                self.entleere(false);
            } else if abweisen || self.plaetze() < befehle.len() {
                return false;
            }
        }
        // Nur die Befehle entscheiden, ob der Stapel passt. Die Zeitmarken sind Diagnose und dürfen
        // wegfallen.
        if self.plaetze() < befehle.len() + reserve {
            return false;
        }
        let gesamt = befehle.len();
        for (i, befehl) in befehle.into_iter().enumerate() {
            if erster
                .wrapping_add(u64::try_from(i).unwrap_or(u64::MAX))
                .is_multiple_of(16)
                // Platz für die Marke und für diesen und alle folgenden Befehle — und für die Reserve.
                && self.plaetze() > gesamt - i + reserve
            {
                let _ = self.reihe(AudioBefehl::Zeitmarke(jetzt_ns()));
            }
            // Durch die Platzprüfung oben und den einzigen Producer unter dieser Sperre scheitert kein Befehlspush:
            // Marken nehmen nur Plätze über dem Bedarf der Befehle.
            let _ = self.reihe(befehl);
        }
        true
    }
}

/// Die Plätze, die ein Stapel aus `anzahl` Befehlen samt seiner Planfreigabe braucht: der Stapel, das, was
/// im Speicher davor wartet, höchstens eine Zeitmarke je sechzehn Befehle und der eine Träger der Freigabe —
/// alles über der Transportreserve. Eine Rechnung für den Zug und für den Blick davor.
fn zug_bedarf(sender: &Sender, anzahl: usize) -> usize {
    sender.speicher.len() + anzahl + (anzahl / 16 + 1) + 1 + transport_reserve(sender.kapazitaet())
}

/// Alles, was zum Senden gehört: der Weg unter seiner Sperre, die Zähler daneben (lesbar ohne Sperre) und der
/// Wecker des Takts.
pub(super) struct Sendekern {
    pub(super) sender: Mutex<Sender>,
    /// Der Takt fragt zuerst hier, ohne die Sperre zu nehmen.
    pub(super) gespeichert: AtomicUsize,
    pub(super) zusammengefasst: AtomicU64,
    hoechstens: AtomicUsize,
    /// Die Marke, wie sie im Sender steht — für die Zeile im Protokoll.
    marke: usize,
    /// Ob der Speicher benutzt werden darf: erst, wenn der Takt läuft.
    erlaubt: AtomicBool,
    wecker: OnceLock<std::thread::Thread>,
    pub(super) regler: Arc<ReglerMessung>,
}

impl Sendekern {
    /// `erlaubt` heisst: Der Speicher darf benutzt werden. Im Betrieb steigt es erst, wenn der Takt läuft (im Faden
    /// selbst, [`takt_faden`]), und fällt, wenn er endet ([`TaktEnde`]); die Tests stellen es von Anfang an und
    /// fahren den Takt von Hand ([`Sendekern::takt`]).
    pub(super) fn neu(ring: Producer<AudioBefehl>, erlaubt: bool) -> Self {
        // LazyClock bereits hier im Steuerpfad initialisieren, vor play().
        let _ = jetzt_ns();
        let marke = marke(ring.buffer().capacity());
        let regler = Arc::new(ReglerMessung::neu());
        let (ordnung, ordnung_rx) = RingBuffer::new(ring.buffer().capacity());
        let (prioritaet, prioritaet_rx) = RingBuffer::new(PRIORITAETSPLAETZE);
        Self {
            sender: Mutex::new(Sender {
                ring,
                // Der Platz kommt im Voraus: 105 absolute Endwerte plus 102 Filterwerte.
                // Die 122 Schlüssel bestimmen die feste Grundmenge; beliebige weitere
                // Klassenläufe werden bei Überlast abgewiesen, nicht unbegrenzt angehängt.
                speicher: VecDeque::with_capacity(vorrat()),
                marke,
                ordnung,
                prioritaet,
                empfaenger: Some(TransportEmpfaenger {
                    ordnung: ordnung_rx,
                    prioritaet: prioritaet_rx,
                    regler: Arc::clone(&regler),
                }),
                geordnet: false,
                naechste_nummer: 0,
                zug_beginn_ns: 0,
                regler: Arc::clone(&regler),
                regler_aktuell: None,
            }),
            gespeichert: AtomicUsize::new(0),
            zusammengefasst: AtomicU64::new(0),
            hoechstens: AtomicUsize::new(0),
            marke,
            erlaubt: AtomicBool::new(erlaubt),
            wecker: OnceLock::new(),
            regler,
        }
    }

    /// Genau einmal, im Steuerpfad vor dem ersten Streamcallback.
    pub(super) fn transport_empfaenger(&self) -> Option<TransportEmpfaenger> {
        let mut sender = self.sender.lock().ok()?;
        if sender.stau() != 0 || !sender.speicher.is_empty() {
            return None;
        }
        let empfaenger = sender.empfaenger.take()?;
        sender.geordnet = true;
        Some(empfaenger)
    }

    pub(super) fn reserviere_planauftrag(&self) -> Option<u64> {
        self.sender.lock().ok()?.nummer()
    }

    pub(super) fn plan_freigeben(&self, adresse: u8, epoche: u32, nummer: u64) -> bool {
        let Ok(mut sender) = self.sender.lock() else {
            return false;
        };
        let reserve = transport_reserve(sender.kapazitaet());
        if sender.plaetze() <= sender.speicher.len() + reserve {
            return false;
        }
        sender.entleere(false);
        // Bleibt hinter bereits angenommenen Quell-/Klangauftraegen. Stop laeuft
        // unabhaengig daran vorbei; seine neuere Nummer verwirft alte Freigaben.
        let _ = sender.ordnung.push(Befehlsordnung {
            nummer,
            ziel: None,
            planfreigabe: Some((adresse, epoche)),
            gesendet_ns: None,
            regler: None,
        });
        sender.ring.push(AudioBefehl::Zeitmarke(0)).is_ok()
    }

    /// Ein Klangstapel und die Freigabe seines Plans — beides oder nichts, unter einer Producer-Sperre. `None`
    /// heisst: Die Sperre ist vergiftet.
    ///
    /// Hier wird der Platz für beides vor dem ersten Push geprüft — der Stapel, das, was im Speicher davor
    /// wartet, höchstens eine Zeitmarke je sechzehn Befehle und der eine Träger der Freigabe, alles über der
    /// Reserve.
    pub(super) fn sende_alle_mit_planfreigabe(
        &self,
        befehle: Vec<AudioBefehl>,
        erster: u64,
        adresse: u8,
        epoche: u32,
        nummer: u64,
    ) -> Option<bool> {
        let zug_beginn_ns = jetzt_ns();
        let mut sender = self.sender.lock().ok()?;
        sender.zug_beginn_ns = zug_beginn_ns;
        if befehle.is_empty() || sender.plaetze() < zug_bedarf(&sender, befehle.len()) {
            return Some(false);
        }
        if !sender.sende_alle(befehle, erster) {
            self.melde(&sender);
            return Some(false);
        }
        // Hinter dem ganzen Stapel: Der Callback verarbeitet den Klang, bevor der erste Ton des Plans fällt.
        let _ = sender.ordnung.push(Befehlsordnung {
            nummer,
            ziel: None,
            planfreigabe: Some((adresse, epoche)),
            gesendet_ns: None,
            regler: None,
        });
        let frei = sender.ring.push(AudioBefehl::Zeitmarke(0)).is_ok();
        self.melde(&sender);
        Some(frei)
    }

    /// Der Blick vor der Installation: Ob ein Stapel aus `anzahl` Befehlen samt seiner Planfreigabe jetzt
    /// in den Ring passte — dieselbe Rechnung wie [`Self::sende_alle_mit_planfreigabe`]. `None` heisst: Die Sperre
    /// ist vergiftet.
    pub(super) fn platz_fuer_planfreigabe(&self, anzahl: usize) -> Option<bool> {
        let sender = self.sender.lock().ok()?;
        Some(anzahl != 0 && sender.plaetze() >= zug_bedarf(&sender, anzahl))
    }

    /// Ein bereits reservierter Vorhoerauftrag behält seine Ticketnummer,
    /// auch wenn Rendern und Quellenbindung erst nach einem Stop fertig werden.
    pub(super) fn vorschau_setzen(
        &self,
        spieler: Option<Box<super::DateivorschauSpieler>>,
        nummer: u64,
    ) -> bool {
        let Ok(mut sender) = self.sender.lock() else {
            return false;
        };
        let reserve = transport_reserve(sender.kapazitaet());
        if !sender.geordnet
            || nummer == 0
            || nummer > sender.naechste_nummer
            || sender.plaetze() <= sender.speicher.len() + reserve
        {
            return false;
        }
        sender.entleere(false);
        let _ = sender.ordnung.push(Befehlsordnung {
            nummer,
            ziel: None,
            planfreigabe: None,
            gesendet_ns: None,
            regler: None,
        });
        sender
            .ring
            .push(AudioBefehl::DateivorschauSetzen(spieler))
            .is_ok()
    }

    /// Copy-Stop sofort; derselbe Bezug darf später den gebundenen Besitz räumen.
    pub(super) fn vorschau_sperren(&self) -> Option<u64> {
        let gesendet_ns = jetzt_ns();
        let mut sender = self.sender.lock().ok()?;
        if !sender.geordnet || sender.prioritaet.slots() == 0 {
            return None;
        }
        let nummer = sender.nummer()?;
        sender
            .prioritaet
            .push(Prioritaet {
                nummer,
                gesendet_ns,
                art: Prioritaetsart::Halt(Halt::DateivorschauStop),
                deckmarke: None,
            })
            .ok()?;
        Some(nummer)
    }

    /// Annahme des dringenden Halts vor der Wartezeit im Planungsdienst.
    pub(super) fn plan_sperren(&self, adresse: u8) -> Option<u64> {
        let zug_beginn_ns = jetzt_ns();
        let mut sender = self.sender.lock().ok()?;
        if sender.prioritaet.slots() == 0 {
            return None;
        }
        let nummer = sender.nummer()?;
        sender
            .prioritaet
            .push(Prioritaet {
                nummer,
                art: Prioritaetsart::Halt(Halt::PlanSperre(adresse)),
                gesendet_ns: zug_beginn_ns,
                deckmarke: None,
            })
            .ok()?;
        Some(nummer)
    }

    /// Weckt den Takt — er schläft, solange nichts im Speicher liegt.
    pub(super) fn wecken(&self) {
        if let Some(faden) = self.wecker.get() {
            faden.unpark();
        }
    }

    /// Nach jedem Zug unter der Sperre: den Stand des Speichers melden.
    fn melde(&self, sender: &Sender) {
        let n = sender.speicher.len();
        self.gespeichert.store(n, Ordering::Relaxed);
        self.hoechstens.fetch_max(n, Ordering::Relaxed);
    }

    /// Ein einzelner Befehl.
    pub(super) fn sende(&self, befehl: AudioBefehl, nummer: u64) -> Option<bool> {
        self.sende_mit_beleg(befehl, nummer).map(|(ok, _)| ok)
    }

    #[cfg(test)]
    pub(super) fn reglermessung_beginnen(&self, stream: u64) -> bool {
        let Ok(sender) = self.sender.lock() else {
            return false;
        };
        sender.geordnet && self.regler.beginnen(stream)
    }

    pub(super) fn reglermessung_start_own(&self, stream: u64, sitzung: u32) -> bool {
        let Ok(sender) = self.sender.lock() else {
            return false;
        };
        sitzung > 0 && sender.geordnet && self.regler.beginnen_mit_besitzer(stream, sitzung)
    }
    pub(super) fn reglermessung_ende_own(&self, stream: u64, sitzung: u32) -> bool {
        let Ok(_sender) = self.sender.lock() else {
            return false;
        };
        if !self.regler.gehoert(stream, sitzung) {
            return false;
        }
        self.regler.beenden();
        true
    }
    pub(super) fn reglermessung_abbruch_own(&self, sitzung: u32) {
        if let Ok(_sender) = self.sender.lock() {
            self.regler.abbrechen(sitzung);
        }
    }

    /// Beleg einer normalen Einzelannahme. Keine Restore-/Stapelqualifikation.
    pub(super) fn sende_mit_beleg(
        &self,
        befehl: AudioBefehl,
        nummer: u64,
    ) -> Option<(bool, Option<ReglerQuittung>)> {
        self.sende_mit_own_beleg(befehl, nummer, None)
    }
    pub(super) fn sende_mit_own_beleg(
        &self,
        befehl: AudioBefehl,
        nummer: u64,
        own: Option<(u32, u32)>,
    ) -> Option<(bool, Option<ReglerQuittung>)> {
        self.sende_mit_ticket(befehl, nummer, own, None)
    }
    pub(super) fn sende_produkt(
        &self,
        befehl: AudioBefehl,
        nummer: u64,
        stream: u64,
        sitzung: u32,
        id: u32,
    ) -> Option<(bool, Option<ReglerQuittung>)> {
        self.sende_mit_ticket(befehl, nummer, None, Some((stream, sitzung, id)))
    }
    pub(super) fn produkt_hole(
        &self,
        stream: u64,
        sitzung: u32,
    ) -> Vec<super::reglerprodukt::ReglerProduktZeile> {
        let Ok(_sender) = self.sender.lock() else {
            return Vec::new();
        };
        self.regler.produkt_hole(stream, sitzung)
    }
    pub(super) fn produkt_verbindung_ende(&self, sitzung: u32) {
        let Ok(_sender) = self.sender.lock() else {
            return;
        };
        self.regler.produkt_verbindung_ende(sitzung);
    }
    fn sende_mit_ticket(
        &self,
        befehl: AudioBefehl,
        nummer: u64,
        own: Option<(u32, u32)>,
        produkt: Option<(u64, u32, u32)>,
    ) -> Option<(bool, Option<ReglerQuittung>)> {
        let zug_beginn_ns = jetzt_ns();
        let art = befehl.art();
        let mut sender = match self.sender.lock() {
            Ok(sender) => sender,
            Err(_) => {
                self.regler.fehler_vor_annahme();
                return None;
            }
        };
        let marke = if let Some((stream, sitzung, id)) = produkt {
            if !sender.geordnet {
                return Some((false, None));
            }
            let schluessel = match art {
                Befehlsart::Absolut(s) | Befehlsart::AbsolutMitKlasse(s, _) => s.messcode(),
                _ => u32::MAX,
            };
            let Some(m) =
                self.regler
                    .produkt_vormerken(stream, sitzung, id, schluessel, zug_beginn_ns)
            else {
                return Some((false, None));
            };
            Some(m)
        } else {
            match art {
                Befehlsart::Absolut(s) | Befehlsart::AbsolutMitKlasse(s, _) if sender.geordnet => {
                    self.regler
                        .vormerken_mit_own(s.messcode(), nummer, zug_beginn_ns, own)
                }
                _ => None,
            }
        };
        sender.regler_aktuell = marke;
        sender.zug_beginn_ns = zug_beginn_ns;
        let war_leer = sender.speicher.is_empty();
        let erlaubt = self.erlaubt.load(Ordering::Acquire);
        let angenommen = if sender.geordnet
            && let Some(halt) = Halt::aus_befehl(&befehl)
        {
            sender.halte_priorisiert(halt, None)
        } else {
            match art {
                Befehlsart::Absolut(schluessel) => {
                    sender.sende_absolut(befehl, schluessel, nummer, erlaubt, &self.zusammengefasst)
                }
                Befehlsart::AbsolutMitKlasse(schluessel, klasse) => sender.sende_mit_klasse(
                    befehl,
                    schluessel,
                    klasse,
                    nummer,
                    erlaubt,
                    &self.zusammengefasst,
                ),
                Befehlsart::Diagnose => sender.schiebe(befehl, nummer),
                Befehlsart::Ereignis | Befehlsart::Transaktion => {
                    sender.sende_mit_barriere(befehl, nummer)
                }
            }
        };
        sender.regler_aktuell = None;
        if !angenommen && let Some(m) = marke {
            self.regler.abgewiesen(m, jetzt_ns());
        }
        let quittung = marke.and_then(|m| self.regler.quittung(m));
        self.melde(&sender);
        if war_leer && !sender.speicher.is_empty() {
            self.wecken();
        }
        Some((angenommen, quittung))
    }

    /// Ein Stapel, vollständig oder gar nicht. `None` heisst: Die Sperre ist vergiftet.
    pub(super) fn sende_alle(&self, befehle: Vec<AudioBefehl>, erster: u64) -> Option<bool> {
        let zug_beginn_ns = jetzt_ns();
        let mut sender = self.sender.lock().ok()?;
        sender.zug_beginn_ns = zug_beginn_ns;
        let angenommen = sender.sende_alle(befehle, erster);
        self.melde(&sender);
        Some(angenommen)
    }

    /// Exakter Annahmebeleg eines besitzfreien Schnittpakets, unter derselben Producer-Sperre.
    pub(super) fn sende_schnitt(&self, befehle: Vec<AudioBefehl>, erster: u64) -> Option<u64> {
        if befehle.is_empty() || !befehle.iter().all(transport::ist_schnittbefehl) {
            return None;
        }
        let zug_beginn_ns = jetzt_ns();
        let mut sender = self.sender.lock().ok()?;
        if !sender.geordnet {
            // Die gerätelosen Ringfixtures haben ausdrücklich keinen Callback. Null bedeutet
            // dort nur Queueannahme und kann niemals PCM bestätigen.
            #[cfg(test)]
            {
                return sender.sende_alle_fifo(befehle, erster).then_some(0);
            }
            #[cfg(not(test))]
            {
                return None;
            }
        }
        sender.zug_beginn_ns = zug_beginn_ns;
        let angenommen = sender.sende_alle(befehle, erster);
        self.melde(&sender);
        angenommen.then_some(sender.naechste_nummer)
    }

    /// Ein Takt: leert den Speicher, soweit der Stau unter der Marke liegt. Gibt zurück, wie viele Werte hineingingen.
    /// Der Faden ruft ihn alle [`TAKT`]; die Tests rufen ihn von Hand.
    pub(super) fn takt(&self) -> usize {
        let Ok(mut sender) = self.sender.lock() else {
            return 0;
        };
        let weg = sender.entleere(true);
        self.melde(&sender);
        weg
    }

    /// `Err(wartend)` heisst, die Sperre ist vergiftet. Der Aufrufer schreibt für beide Fälle einen eigenen Text.
    ///
    /// `erlaubt` fällt vor der Sperre: Ein Sender, der sie danach bekommt, sieht `false` und speichert nichts
    /// mehr.
    pub(super) fn takt_beendet(&self) -> Result<usize, usize> {
        self.erlaubt.store(false, Ordering::Release);
        #[cfg(test)]
        if crate::ressourcen::mutanten::aktiv("takt_beendet_panikt") {
            drop(self.sender.lock().expect("Mutante: vergiftete Sperre"));
        }
        let Ok(mut sender) = self.sender.lock() else {
            return Err(self.gespeichert.load(Ordering::Relaxed));
        };
        sender.entleere(false);
        self.melde(&sender);
        Ok(sender.speicher.len())
    }

    /// Wie viele Werte im Speicher liegen und wie viel Platz er hat — nur Tests.
    #[cfg(test)]
    pub(super) fn speicher_stand(&self) -> (usize, usize) {
        let sender = self.sender.lock().expect("Sender nicht vergiftet");
        (sender.speicher.len(), sender.speicher.capacity())
    }

    /// Höchstens eine je Sekunde.
    fn schreibe_zeile(&self, gemeldet: &mut u64, letzte: &mut Option<Instant>) {
        let jetzt = self.zusammengefasst.load(Ordering::Relaxed);
        if jetzt <= *gemeldet || letzte.is_some_and(|t| t.elapsed() < ZEILE_ALLE) {
            return;
        }
        let hoechstens = self.hoechstens.swap(0, Ordering::Relaxed);
        info!(
            neu = jetzt - *gemeldet,
            zusammengefasst = jetzt,
            hoechstens_gespeichert = hoechstens,
            marke = self.marke,
            "Sendespeicher: Reglerwerte zusammengefasst — der Befehlsring blieb unter der Marke, jeder Endwert ging hinein"
        );
        *gemeldet = jetzt;
        *letzte = Some(Instant::now());
    }
}

/// Der Faden des Takts: schläft, solange nichts im Speicher liegt, und leert ihn sonst alle [`TAKT`].
fn takt_schleife(kern: &Sendekern, beenden: &AtomicBool) {
    let mut gemeldet = 0u64;
    let mut letzte: Option<Instant> = None;
    while !beenden.load(Ordering::Relaxed) {
        if kern.gespeichert.load(Ordering::Relaxed) == 0 {
            kern.schreibe_zeile(&mut gemeldet, &mut letzte);
            std::thread::park_timeout(RUHE);
            continue;
        }
        kern.takt();
        std::thread::park_timeout(TAKT);
    }
}

/// Ohne ihn bliebe `erlaubt` wahr, und wartende Werte kämen nur noch an der nächsten Barriere an — ein Endwert
/// ginge ohne Meldung verloren.
struct TaktEnde<'a> {
    kern: &'a Sendekern,
}

impl Drop for TaktEnde<'_> {
    fn drop(&mut self) {
        #[cfg(test)]
        if crate::ressourcen::mutanten::aktiv("waechter_aus") {
            return;
        }
        // Zwei Ausgänge, zwei Texte: Ein gestorbener Takt ist ein Fehler, ein beendeter nicht — dieses `drop` läuft
        // auch beim Fall des Handles —, eine vergiftete Sperre ist in beiden Fällen einer.
        let gestorben = std::thread::panicking();
        match self.kern.takt_beendet() {
            Ok(uebrig) if gestorben => error!(
                uebrig,
                "Sendetakt gestorben — der Sendespeicher ist aus, die wartenden Werte gingen in den Ring \
                 (was nicht hineinpasste, geht mit dem nächsten Befehl hinein)"
            ),
            Ok(_) => {}
            Err(wartend) => error!(
                wartend,
                gestorben,
                "Sendetakt endet bei vergifteter Sperre — der Sendespeicher ist aus und wurde NICHT geleert: die \
                 wartenden Werte bleiben liegen, und jeder weitere Befehl meldet die vergiftete Sperre"
            ),
        }
    }
}

/// Der Körper des Fadens: Der Speicher darf benutzt werden, solange der Takt lebt — `erlaubt` steigt hier, im
/// Faden selbst, und fällt im Wächter. Beides im selben Faden: Es gibt kein Fenster, in dem ein Takt, der sofort
/// stirbt, den Speicher einschaltet, nachdem sein Wächter ihn ausgestellt hat.
fn takt_faden(kern: &Sendekern, beenden: &AtomicBool, koerper: fn(&Sendekern, &AtomicBool)) {
    let _wache = TaktEnde { kern };
    #[cfg(test)]
    if crate::ressourcen::mutanten::aktiv("takt_ohne_erlaubt") {
        koerper(kern, beenden);
        return;
    }
    kern.erlaubt.store(true, Ordering::Release);
    koerper(kern, beenden);
}

/// Startet den Faden samt Wächter. `koerper` ist der Takt ([`takt_schleife`]); die Tests geben einen, der stirbt.
pub(super) fn starte_faden(
    kern: &Arc<Sendekern>,
    beenden: &Arc<AtomicBool>,
    koerper: fn(&Sendekern, &AtomicBool),
) -> std::io::Result<std::thread::JoinHandle<()>> {
    let fuer_faden = Arc::clone(kern);
    let beenden_faden = Arc::clone(beenden);
    std::thread::Builder::new()
        .name("hades-sendetakt".into())
        .spawn(move || takt_faden(&fuer_faden, &beenden_faden, koerper))
}

/// Startet den Takt. Der Speicher wird vom Faden selbst erlaubt ([`takt_faden`]), sobald er läuft. Scheitert der
/// Faden, bleibt der Speicher aus.
pub(super) fn starte_takt(kern: &Arc<Sendekern>, beenden: &Arc<AtomicBool>) -> bool {
    match starte_faden(kern, beenden, takt_schleife) {
        Ok(griff) => {
            let _ = kern.wecker.set(griff.thread().clone());
            true
        }
        Err(fehler) => {
            error!(%fehler, "Sendetakt liess sich nicht starten — Reglerwerte gehen ohne Zusammenfassen in den Ring");
            false
        }
    }
}

/// Die Tests, die nur hier stehen können. Die übrigen Tests des Speichers stehen in `audio/mod.rs`.
#[cfg(test)]
mod tests {
    use super::*;
    use crate::deck::DeckId;
    use rtrb::RingBuffer;
    use std::panic::{AssertUnwindSafe, catch_unwind};

    /// Ein Kern mit einem Ring von `kapazitaet` Plätzen. Der Leser geht mit zurück: Er hält den Ring am Leben und
    /// ist der Callback, den der Test spielt.
    fn kern_mit_ring(
        kapazitaet: usize,
        erlaubt: bool,
    ) -> (Arc<Sendekern>, rtrb::Consumer<AudioBefehl>) {
        let (sender, leser) = RingBuffer::<AudioBefehl>::new(kapazitaet);
        (Arc::new(Sendekern::neu(sender, erlaubt)), leser)
    }

    /// Staut den Ring bis zur Marke — direkt in den Ring, am Zähler der Marken vorbei. Ab hier geht ein absoluter
    /// Wert in den Speicher, und der Takt kann ihn nicht ausleeren, solange nichts abfliesst.
    fn stauen(kern: &Sendekern) {
        let mut sender = kern.sender.lock().expect("Sender nicht vergiftet");
        while sender.stau() < sender.marke {
            sender
                .ring
                .push(AudioBefehl::TestTon(false))
                .expect("es war noch Platz");
        }
    }

    /// Holt alles aus dem Ring, was der Callback holen würde.
    fn leeren(leser: &mut rtrb::Consumer<AudioBefehl>) -> Vec<AudioBefehl> {
        let mut alle = Vec::new();
        while let Ok(b) = leser.pop() {
            alle.push(b);
        }
        alle
    }

    /// Wartet auf eine Bedingung, nie auf eine Dauer: Die Frist von fünf Sekunden ist nur die Grenze, hinter der
    /// der Test aufgibt — sie wird nirgends gemessen.
    fn warte_bis(bedingung: impl Fn() -> bool) -> bool {
        let frist = Instant::now() + Duration::from_secs(5);
        while Instant::now() < frist {
            if bedingung() {
                return true;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        bedingung()
    }

    fn ist_wert(b: &AudioBefehl, db: f32) -> bool {
        matches!(b, AudioBefehl::DeckGainDb(d, w) if *d == DeckId::A && *w == db)
    }

    /// Ring mit 256 Plätzen, Reserve 1, Stapel aus acht Befehlen. Der eine Zug sagt dort ab und schreibt nichts.
    /// Kontrolle: Bei elf freien Plätzen (acht Befehle, eine mögliche Zeitmarke, die Freigabe, die Reserve)
    /// steht alles im Ring, die Freigabe als Letztes.
    #[test]
    fn stapel_und_planfreigabe_passen_zusammen_oder_gar_nicht() {
        let stapel =
            || -> Vec<AudioBefehl> { (0..8).map(|_| AudioBefehl::TestTon(true)).collect() };
        let belegt = |frei: usize| {
            let (kern, leser) = kern_mit_ring(256, false);
            {
                let mut sender = kern.sender.lock().expect("Sender nicht vergiftet");
                for _ in 0..256 - frei {
                    sender
                        .ring
                        .push(AudioBefehl::TestTon(false))
                        .expect("es war noch Platz");
                }
            }
            (kern, leser)
        };
        let neue = |leser: &mut rtrb::Consumer<AudioBefehl>| -> Vec<AudioBefehl> {
            leeren(leser)
                .into_iter()
                .filter(|b| !matches!(b, AudioBefehl::TestTon(false)))
                .collect()
        };

        // Der Mangel: zwei Züge bei neun freien Plätzen.
        let (kern, mut leser) = belegt(9);
        assert_eq!(kern.sende_alle(stapel(), 1), Some(true));
        assert!(
            !kern.plan_freigeben(255, 7, 3),
            "die Freigabe passt nach dem Stapel nicht mehr"
        );
        assert_eq!(
            neue(&mut leser).len(),
            8,
            "der Stapel steht trotzdem im Ring"
        );

        // Ein Zug an derselben Stelle: Absage, nichts im Ring.
        let (kern, mut leser) = belegt(9);
        assert_eq!(
            kern.sende_alle_mit_planfreigabe(stapel(), 1, 255, 7, 3),
            Some(false)
        );
        assert!(
            neue(&mut leser).is_empty(),
            "kein Befehl ohne seine Freigabe"
        );

        // Kontrolle: Mit Platz für beides steht beides da, die Freigabe hinter dem Stapel.
        let (kern, mut leser) = belegt(11);
        assert_eq!(
            kern.sende_alle_mit_planfreigabe(stapel(), 1, 255, 7, 3),
            Some(true)
        );
        let alle = neue(&mut leser);
        assert_eq!(
            alle.iter()
                .filter(|b| matches!(b, AudioBefehl::TestTon(true)))
                .count(),
            8
        );
        assert!(matches!(alle.last(), Some(AudioBefehl::Zeitmarke(0))));
    }

    /// Ein Faden hält die Sperre und stirbt; danach: `takt_beendet()` unter `catch_unwind` ohne Panic, `Err(1)` (der
    /// Wert wartet weiter), der Speicher ausgestellt, `sende()` gibt `None`.
    #[test]
    fn eine_vergiftete_sperre_laesst_den_takt_ohne_panic_enden_und_leert_nichts() {
        let (kern, _leser) = kern_mit_ring(4_096, true);
        stauen(&kern);
        assert_eq!(
            kern.sende(AudioBefehl::DeckGainDb(DeckId::A, -6.0), 1),
            Some(true)
        );
        assert_eq!(
            kern.gespeichert.load(Ordering::Relaxed),
            1,
            "der Wert wartet"
        );

        let fuer_faden = Arc::clone(&kern);
        let tod = std::thread::spawn(move || {
            let _sperre = fuer_faden.sender.lock().expect("noch nicht vergiftet");
            panic!("Absicht des Tests: ein Faden stirbt, während er die Sperre hält");
        });
        assert!(
            tod.join().is_err(),
            "der Faden ist an seinem Panic gestorben"
        );
        assert!(kern.sender.is_poisoned(), "die Sperre ist vergiftet");

        let ende = catch_unwind(AssertUnwindSafe(|| kern.takt_beendet()));
        assert_eq!(
            ende.expect("takt_beendet paniert bei vergifteter Sperre nicht"),
            Err(1),
            "nichts wurde geleert: ein Wert wartet weiter (Err, nicht Ok)"
        );
        assert!(
            !kern.erlaubt.load(Ordering::Acquire),
            "der Speicher ist ausgestellt"
        );
        assert_eq!(
            kern.sende(AudioBefehl::DeckGainDb(DeckId::A, -9.0), 2),
            None,
            "jeder weitere Befehl meldet die vergiftete Sperre"
        );
        assert_eq!(
            kern.gespeichert.load(Ordering::Relaxed),
            1,
            "der Zähler sagt die Wahrheit: Nichts ging in den Ring"
        );
    }

    /// Der Kern beginnt wie im Betrieb mit `erlaubt = false`; `starte_faden` mit `takt_schleife` ist der Weg von
    /// `starte_takt`.
    ///
    /// `erlaubt` steigt im Faden selbst.
    #[test]
    fn der_takt_faden_erlaubt_den_speicher_leert_ihn_und_stellt_ihn_beim_ende_aus() {
        let (kern, mut leser) = kern_mit_ring(4_096, false);
        let beenden = Arc::new(AtomicBool::new(false));
        let faden =
            starte_faden(&kern, &beenden, takt_schleife).expect("der Faden lässt sich starten");

        assert!(
            warte_bis(|| kern.erlaubt.load(Ordering::Acquire)),
            "der Faden hat den Speicher nicht erlaubt"
        );

        stauen(&kern);
        assert_eq!(
            kern.sende(AudioBefehl::DeckGainDb(DeckId::A, -6.0), 1),
            Some(true)
        );
        assert_eq!(
            kern.gespeichert.load(Ordering::Relaxed),
            1,
            "über der Marke wartet der Wert im Speicher"
        );

        // Der Callback holt (hier der Test), der Takt schiebt den Wert nach, sobald der Stau unter der Marke liegt.
        let mut geholt = Vec::new();
        let frist = Instant::now() + Duration::from_secs(5);
        while kern.gespeichert.load(Ordering::Relaxed) != 0 && Instant::now() < frist {
            geholt.extend(leeren(&mut leser));
            std::thread::sleep(Duration::from_millis(2));
        }
        geholt.extend(leeren(&mut leser));
        assert_eq!(
            kern.gespeichert.load(Ordering::Relaxed),
            0,
            "der Takt hat den Wert von selbst in den Ring geschoben"
        );
        assert!(
            geholt.iter().any(|b| ist_wert(b, -6.0)),
            "und er ist angekommen: {geholt:?}"
        );

        // Das normale Ende: noch einmal stauen, noch ein Wert im Speicher, dann `beenden`.
        stauen(&kern);
        assert_eq!(
            kern.sende(AudioBefehl::DeckGainDb(DeckId::A, -9.0), 2),
            Some(true)
        );
        assert_eq!(kern.gespeichert.load(Ordering::Relaxed), 1);
        beenden.store(true, Ordering::Relaxed);
        faden.thread().unpark();
        faden.join().expect("der Faden endet ohne Panic");

        assert!(
            !kern.erlaubt.load(Ordering::Acquire),
            "der Wächter hat den Speicher ausgestellt"
        );
        assert_eq!(
            kern.gespeichert.load(Ordering::Relaxed),
            0,
            "und einmal geleert"
        );
        assert!(
            leeren(&mut leser).iter().any(|b| ist_wert(b, -9.0)),
            "der wartende Wert liegt im Ring"
        );
    }

    #[test]
    fn starte_takt_setzt_den_wecker_und_der_faden_endet_mit_dem_handle() {
        let (kern, _leser) = kern_mit_ring(4_096, false);
        let beenden = Arc::new(AtomicBool::new(false));
        assert!(starte_takt(&kern, &beenden), "der Faden lässt sich starten");
        assert!(kern.wecker.get().is_some(), "der Wecker ist gesetzt");
        assert!(
            warte_bis(|| kern.erlaubt.load(Ordering::Acquire)),
            "der Faden hat den Speicher nicht erlaubt"
        );
        beenden.store(true, Ordering::Relaxed);
        kern.wecken();
        assert!(
            warte_bis(|| !kern.erlaubt.load(Ordering::Acquire)),
            "mit dem Ende des Fadens stellt der Wächter den Speicher aus"
        );
    }
    #[test]
    fn filterzug_behaelt_den_ersten_und_letzten_wert_jeder_klasse() {
        let (kern, mut leser) = kern_mit_ring(16_384, true);
        stauen(&kern);
        for (i, u) in [-0.5, -0.4, -0.3, -0.2, -0.1, 0.0, 0.1, 0.2, 0.3, 0.4, 0.5]
            .into_iter()
            .enumerate()
        {
            assert_eq!(
                kern.sende(AudioBefehl::DeckFilter(DeckId::A, u, 0.7), i as u64 + 1),
                Some(true)
            );
        }
        assert_eq!(kern.gespeichert.load(Ordering::Relaxed), 5);
        assert_eq!(
            kern.sende(AudioBefehl::DeckStop(DeckId::A), 100),
            Some(true)
        );
        let gesehen: Vec<_> = leeren(&mut leser)
            .into_iter()
            .filter_map(|b| match b {
                AudioBefehl::DeckFilter(_, u, _) => Some(u),
                _ => None,
            })
            .collect();
        assert_eq!(gesehen, vec![-0.5, -0.1, 0.0, 0.1, 0.5]);
        assert_eq!(kern.zusammengefasst.load(Ordering::Relaxed), 6);
    }

    #[test]
    fn beliebige_klassenwechsel_sind_begrenzt_und_stop_bleibt_erreichbar() {
        let (kern, mut leser) = kern_mit_ring(16_384, true);
        stauen(&kern);
        let mut angenommen = Vec::new();
        let mut abgewiesen = 0;
        for i in 0..20_000u64 {
            let u = if i % 2 == 0 { -0.5 } else { 0.5 };
            if kern.sende(AudioBefehl::DeckFilter(DeckId::A, u, 0.7), i + 1) == Some(true) {
                angenommen.push(u);
            } else {
                abgewiesen += 1;
            }
        }
        assert_eq!(angenommen.len(), FILTER_WARTEN_MAX);
        assert!(abgewiesen > 0, "Überlast wird ausdrücklich abgewiesen");
        let sender = kern.sender.lock().unwrap();
        assert_eq!(sender.speicher.len(), FILTER_WARTEN_MAX);
        assert!(sender.speicher.capacity() >= vorrat());
        assert_eq!(
            sender.stau(),
            marke(16_384),
            "der Filtersturm füllt keinen 16k-Ring"
        );
        drop(sender);
        assert_eq!(
            kern.sende(AudioBefehl::DeckStop(DeckId::A), 30_000),
            Some(true)
        );
        let alle = leeren(&mut leser);
        assert!(matches!(alle.last(), Some(AudioBefehl::DeckStop(_))));
        assert!(alle.len() <= marke(16_384) + FILTER_WARTEN_MAX + 2);
        let gesehen: Vec<_> = alle
            .into_iter()
            .filter_map(|b| match b {
                AudioBefehl::DeckFilter(_, u, _) => Some(u),
                _ => None,
            })
            .collect();
        assert_eq!(
            gesehen, angenommen,
            "kein akzeptierter Klassenübergang fehlt"
        );
    }

    #[test]
    fn filterartwechsel_ist_barriere_und_masterart_ist_teil_der_klasse() {
        use crate::audio::dsp::Filterart;
        let (kern, mut leser) = kern_mit_ring(16_384, true);
        stauen(&kern);
        assert_eq!(
            kern.sende(AudioBefehl::DeckFilter(DeckId::A, -0.5, 0.7), 1),
            Some(true)
        );
        assert_eq!(
            kern.sende(AudioBefehl::DeckFilter(DeckId::A, -0.2, 0.7), 2),
            Some(true)
        );
        assert_eq!(
            kern.sende(AudioBefehl::DeckFilterTyp(DeckId::A, Filterart::Band), 3),
            Some(true)
        );
        assert_eq!(
            kern.sende(AudioBefehl::DeckFilter(DeckId::A, 0.5, 0.7), 4),
            Some(true)
        );
        assert_eq!(
            kern.sende(AudioBefehl::MasterFilter(Filterart::Tief, -0.5, 0.7), 5),
            Some(true)
        );
        assert_eq!(
            kern.sende(AudioBefehl::MasterFilter(Filterart::Sweep, -0.5, 0.7), 6),
            Some(true)
        );
        assert_eq!(kern.sende(AudioBefehl::DeckStop(DeckId::A), 7), Some(true));
        let alle: Vec<_> = leeren(&mut leser)
            .into_iter()
            .filter(|b| !matches!(b, AudioBefehl::TestTon(_) | AudioBefehl::Zeitmarke(_)))
            .collect();
        assert!(matches!(alle.as_slice(), [
            AudioBefehl::DeckFilter(_, a, _), AudioBefehl::DeckFilter(_, b, _),
            AudioBefehl::DeckFilterTyp(_, Filterart::Band), AudioBefehl::DeckFilter(_, c, _),
            AudioBefehl::MasterFilter(Filterart::Tief, _, _),
            AudioBefehl::MasterFilter(Filterart::Sweep, _, _), AudioBefehl::DeckStop(_),
        ] if *a == -0.5 && *b == -0.2 && *c == 0.5));
    }

    #[test]
    fn messzusatz_hat_begrenzte_transport_und_speicherplaetze() {
        assert!(std::mem::size_of::<Option<super::super::reglermessung::ReglerMarke>>() <= 8);
        assert_eq!(vorrat(), 207);
        println!(
            "transportmetadaten={} wartenderwert={} sender={} sendekern={} vorrat={}",
            std::mem::size_of::<Befehlsordnung>(),
            std::mem::size_of::<WartenderWert>(),
            std::mem::size_of::<Sender>(),
            std::mem::size_of::<Sendekern>(),
            vorrat()
        );
    }
}
