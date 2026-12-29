//! Zustandsbehafteter Blockplaner. Er laeuft vor dem Audiocallback.

use std::collections::{BTreeMap, BTreeSet};
use std::sync::Arc;

use super::PlanningError;
use super::bindung::PEGELBAHNEN;
use super::compiler::{EventTemplate, IdRegistry, IndexedEvent, StaticIdentity, TimelinePlan};
use super::ereignis::{
    CallbackData, CallbackEvent, CallbackEventKind, CallbackNoteMode, CallbackPayload,
    EventIdentity, FAHRT_FREI, ObjectHandle, ParameterHandle, ResetReason,
};
use super::zeitindex::{FrameRange, TempoIndex, from_units, units};
use crate::projekt::{MusicalTime, ObjectId};

mod kreis;
pub use kreis::Kreisstand;

/// Auch eine extrem kurze Loop darf den Planungsthread nicht unbeschraenkt in
/// einem einzelnen Callback festhalten. Normale musikalische Loops erreichen
/// diese Grenze nicht; 64 Wraps pro Hardwareblock waeren bereits ein Ton.
pub const MAX_LOOP_WRAPS_PER_BLOCK: usize = 64;
const MAX_SPANS: usize = MAX_LOOP_WRAPS_PER_BLOCK + 1;

#[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
pub struct QueryStats {
    pub index_comparisons: usize,
    pub indexed_events_examined: usize,
    pub emitted_events: usize,
    pub active_instances: usize,
    pub loop_wraps: usize,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct BlockReport {
    pub project_frame_before: u64,
    pub project_frame_after: u64,
    pub generation: u32,
    pub gesprungen: bool,
    pub stats: QueryStats,
}

/// Ein Takt sind vier Viertel, wie bei `abTakt` und `schnittSpielen`.
const TICKS_JE_TAKT: i64 = 4 * crate::projekt::PPQ as i64;

/// So lang muss ein Ton an der Einstiegsstelle noch dauern, damit er dort einsetzt: ein Sechzehntel. Was kuerzer
/// ist, liegt nicht, sondern hoert gerade auf, und waere nur ein Stummel neben dem Raster.
const LIEGEREST_TICKS: i64 = TICKS_JE_TAKT / 16;
/// Hoechstens so viele Toene setzen an einer Stelle zugleich ein, die juengsten: So viele Stimmen hat der Sequenzer, und
/// ein Paket fasst 256 Ereignisse. Ein Start darf nie daran scheitern, dass zu viel liegt.
const LIEGEND_MAX: usize = 64;

/// Die Stelle, an der ein wartender Plan den klingenden abloest.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct Taktgrenze {
    /// So viele Frames plant der klingende von hier aus noch; 0: Er steht auf der Grenze.
    pub(crate) frames: u64,
    /// Dieselbe Stelle musikalisch, in seinem Durchgang.
    stelle: MusicalTime,
}

#[derive(Debug, Clone, Copy)]
struct Span {
    start: u64,
    end: u64,
    sample_offset: u32,
    loop_iteration: u32,
    durchlauf: u32,
    reset_after: bool,
}

const EMPTY_SPAN: Span = Span {
    start: 0,
    end: 0,
    sample_offset: 0,
    loop_iteration: 0,
    durchlauf: 0,
    reset_after: false,
};

#[derive(Debug, Clone, Copy)]
struct EventRange {
    start: usize,
    end: usize,
}

const EMPTY_RANGE: EventRange = EventRange { start: 0, end: 0 };

#[derive(Debug, Clone, Copy)]
struct ActiveStop {
    target: ObjectHandle,
    kind: CallbackEventKind,
    data: CallbackData,
}

/// Hält Cursor und aktive Instanzen genau einer Deck- oder globalen Zeitlinie.
/// Ansichtswechsel rufen keine Methode an diesem Typ auf und koennen deshalb
/// weder `owner` noch den laufenden Zustand veraendern.
#[derive(Debug)]
pub struct BlockPlanner {
    timeline: TimelinePlan,
    project_frame: u64,
    loop_range: Option<FrameRange>,
    loop_iteration: u32,
    /// Die Schlaege, die der Lauf vor diesem Umlauf schon gespielt hat. `loop_iteration` taugt dafuer nicht: Sie ist
    /// ein Raum fuer Identitaeten und springt bei einer nahtlosen Uebernahme.
    lauf_basis: f64,
    durchlauf: u32,
    generation: u32,
    playing: bool,
    pending_reset: Option<ResetReason>,
    active: BTreeMap<EventIdentity, ActiveStop>,
    /// Nahtlose Uebernahme: Instanzen des Vorgaengerplans, deren Ende dieser Plan
    /// unter einer neuen Identitaet plant. Links die Identitaet, die das
    /// Stop-Ereignis hier bekaeme, rechts die, unter der die Stimme im Callback klingt -
    /// der Stop geht mit der rechten hinaus. Leer ausser zwischen einer Uebernahme und
    /// dem naechsten Reset.
    uebernommen: Vec<(EventIdentity, EventIdentity)>,
    waisen: Vec<EventIdentity>,
    /// Die Kennungen hinter den Handles dieses Plans. Handles sind Plaetze in einer
    /// sortierten Liste und gelten nur in ihrem Kompilat; ein Nachfolger findet die
    /// klingenden Instanzen dieses Plans ueber die Kennung wieder. `None`, wenn niemand
    /// sie hinterlegt hat - dann beendet ein Nachfolger sie am Uebergabepunkt.
    kennungen: Option<Arc<IdRegistry>>,
    /// Aufholen nach einem Sprung: die Strecken der Geraetebahnen, die an der Startstelle
    /// schon laufen oder stehen, zugeschnitten auf diese Stelle. Sie gehen im naechsten
    /// gespielten Block bei Offset 0 hinaus, hinter dem Reset und vor allen Ereignissen der
    /// Stelle - so wie der Offline-Weg dieselbe Stelle ueber `lo` zuschneidet. Leer, solange
    /// niemand springt.
    aufholen: Vec<IndexedEvent>,
    /// Freigaben am Uebergabepunkt eines nahtlosen Tauschs: Ziele, auf denen der Vorgaenger an der Stelle eine
    /// Strecke fuehrte und dieser Plan keine. `uebernimm_lauf` legt ihre Freigaben in `aufholen`. Leer ausser
    /// direkt nach einem Tausch.
    tausch_freigaben: Vec<TauschFreigabe>,
    /// Die Takte, die rundlaufen. `None`: Das Stück läuft wie immer.
    kreis: Option<kreis::Kreis>,
}

impl BlockPlanner {
    pub fn new(timeline: TimelinePlan) -> Result<Self, PlanningError> {
        let mut project_frame = timeline.frame_at(timeline.initial_position)?;
        let loop_range = timeline
            .default_loop
            .map(|range| timeline.clock.frame_range(range))
            .transpose()?;
        if let Some(range) = loop_range {
            project_frame = normalize_loop_frame(project_frame, range);
        }
        let mut aufholen = aufholen_an(&timeline.events, project_frame);
        let rest = liegerest(&timeline.clock, project_frame)?;
        aufholen.extend(liegende_toene(
            &timeline.events,
            project_frame,
            rest,
            &BTreeSet::new(),
        ));
        Ok(Self {
            playing: timeline.initial_playing,
            timeline,
            project_frame,
            loop_range,
            loop_iteration: 0,
            lauf_basis: 0.0,
            durchlauf: 0,
            generation: 1,
            pending_reset: None,
            active: BTreeMap::new(),
            uebernommen: Vec::new(),
            waisen: Vec::new(),
            kennungen: None,
            aufholen,
            tausch_freigaben: Vec::new(),
            kreis: None,
        })
    }

    /// Die Freigaben des letzten nahtlosen Tauschs. Nur Steuerpfad.
    pub(crate) fn tausch_freigaben(&self) -> &[TauschFreigabe] {
        &self.tausch_freigaben
    }

    /// Hinterlegt die Kennungen des Kompilats, aus dem dieser Plan stammt. Der Griff
    /// faellt mit dem Planer - auf dem Steuerpfad.
    pub(crate) fn merke_kennungen(&mut self, kennungen: Arc<IdRegistry>) {
        self.kennungen = Some(kennungen);
    }

    /// Ob dieser Plan Ereignisse erzeugt. Der Planungsdienst fragt es vor einer
    /// nahtlosen Uebernahme: Nur ein spielender Plan hat einen Lauf, den ein Nachfolger
    /// fortsetzen koennte.
    pub(crate) fn spielt(&self) -> bool {
        self.playing
    }

    /// Setzt den Lauf des Vorgaengers fort - der Kern des nahtlosen Plantauschs.
    /// Nur auf dem Steuerpfad, nie im Callback.
    ///
    /// Der Aufrufer (der Planungsdienst) gibt `alt` genau an der Stelle ab, bis zu der
    /// dessen Pakete schon im Ring liegen.
    pub(crate) fn uebernimm_lauf(&mut self, alt: &mut BlockPlanner) -> Result<bool, PlanningError> {
        let gleiche_uhr =
            self.timeline.clock == alt.timeline.clock && self.loop_range == alt.loop_range;
        let kreis = self.kreis_nach_tausch(alt);
        let naht = alt.steht_an_der_naht();
        let frame = if gleiche_uhr {
            alt.project_frame
        } else if naht && let Some(kreis) = &kreis {
            // Genau die Stelle, an die der Kreis gesprungen ist.
            self.timeline.frame_at(kreis.ziel())?
        } else {
            let position = alt.timeline.clock.musical_at_frame(alt.project_frame)?;
            let frame = self.timeline.frame_at(position)?;
            match self.loop_range {
                Some(range) => normalize_loop_frame(frame, range),
                None => frame,
            }
        };
        let lauf_basis = if gleiche_uhr {
            alt.lauf_basis
        } else {
            self.basis_nach_tausch(alt, alt.lage()? - self.schlag_an(frame)?)
        };
        let weiter = self.spielt_weiter(alt);
        let rest = liegerest(&self.timeline.clock, frame)?;
        let an_der_naht = naht.then(|| self.aufholen_an_der_naht(frame)).transpose()?;
        // Ab hier faellt nichts mehr.
        self.project_frame = frame;
        self.lauf_basis = lauf_basis;
        self.durchlauf = if weiter { alt.durchlauf } else { 0 };
        self.generation = alt.generation;
        self.loop_iteration = alt.loop_iteration.wrapping_add(1);
        self.pending_reset = alt.pending_reset.take();
        self.kreis = kreis;
        self.active = std::mem::take(&mut alt.active);
        self.uebernommen.clear();
        self.waisen.clear();
        // Ein eigener Sprung ist aufgehoben (siehe oben). Uebernimmt dieser Plan einen ausstehenden Sprung
        // des Vorgaengers, holt er dessen Stelle aus seinen eigenen Bahnen auf.
        let sprung = self.pending_reset == Some(ResetReason::Seek);
        self.aufholen = if let Some(alles) = an_der_naht {
            alles
        } else if sprung {
            aufholen_an(&self.timeline.events, frame)
        } else {
            fenster_an(&self.timeline.events, frame).collect()
        };
        // Die Bahnen, die dieser Plan an der Stelle anders fuehrt als der Vorgaenger: hinter dem Klang, wie beim
        // Aufholen nach einem Sprung. Mit ausstehendem Reset raeumt dieser die Bank ohnehin, und ein Sprung holt
        // alles auf.
        self.tausch_freigaben.clear();
        if self.pending_reset.is_none() {
            let (strecken, freigaben) = bahnen_im_tausch(alt, self, frame);
            self.aufholen.extend(strecken);
            self.tausch_freigaben = freigaben;
        }
        if self.pending_reset.is_some() {
            // Der Reset am Paketanfang beendet ohnehin jede Instanz. Gehoert er zu einem Sprung, setzen die Toene, die
            // dort liegen, hinter ihm ein; am Schleifenpunkt liegt keiner.
            if sprung {
                self.aufholen.extend(liegende_toene(
                    &self.timeline.events,
                    frame,
                    rest,
                    &BTreeSet::new(),
                ));
            }
            return Ok(gleiche_uhr && weiter);
        }
        let (alte_kennungen, neue_kennungen) =
            (alt.kennungen.as_deref(), self.kennungen.as_deref());
        let uebersetze = |handle: ObjectHandle| {
            let kennung = alte_kennungen?.kennung(handle)?;
            neue_kennungen?.handle(kennung).ok()
        };
        let grenze = self.loop_range.map_or(u64::MAX, |range| range.end);
        let ab = lower_bound(&self.timeline.events, frame, &mut QueryStats::default());
        let mut klingt = BTreeSet::new();
        for (alte, klingend) in &self.active {
            let ziel = match (uebersetze(alte.container), uebersetze(alte.event)) {
                (Some(container), Some(event)) => Some(StaticIdentity {
                    container,
                    event,
                    occurrence: alte.occurrence,
                    sub_index: alte.sub_index,
                }),
                _ => None,
            };
            // Das erste Ereignis dieser Identitaet ab der Uebergabestelle
            // entscheidet: ein Stop im Umlauf (Fall 1), ein Stop am oder
            // hinter dem Schleifenende (Fall 2), alles andere (Fall 3).
            let mut stop_im_umlauf = false;
            let mut stop_am_ende = false;
            if let Some(ziel) = ziel {
                for event in &self.timeline.events[ab..] {
                    let stop = is_stop(event.template.kind);
                    if event.template.identity != ziel
                        || !(stop || stop_for(event.template).is_some())
                    {
                        continue;
                    }
                    // Dieselbe Note auf einer anderen Hoehe ist ein anderer Ton (Fall 3): Sonst saenge der Chor nach
                    // einem Akkordwechsel den alten bis zu dessen Ende weiter.
                    if tonhoehe(event.template.data) != tonhoehe(klingend.data) {
                        break;
                    }
                    if event.frame < grenze {
                        stop_im_umlauf = stop;
                    } else {
                        stop_am_ende = stop;
                    }
                    break;
                }
            }
            if let Some(ziel) = ziel
                && (stop_im_umlauf || stop_am_ende)
            {
                klingt.insert(ziel);
            }
            match (ziel, stop_im_umlauf, stop_am_ende) {
                (Some(ziel), true, _) => self.uebernommen.push((
                    EventIdentity {
                        container: ziel.container,
                        event: ziel.event,
                        occurrence: ziel.occurrence,
                        loop_iteration: self.loop_iteration,
                        sub_index: ziel.sub_index,
                        reserved: 0,
                    },
                    *alte,
                )),
                (Some(_), false, true) => {}
                _ => self.waisen.push(*alte),
            }
        }
        // Ein Einzelschlag klingt ueber sein Notenende hinaus und steht darum nicht in `active`: Was der Vorgaenger in
        // diesem Umlauf schon angeschlagen hat, laeuft noch und setzt nicht noch einmal ein.
        let bisher = lower_bound(
            &alt.timeline.events,
            alt.project_frame,
            &mut QueryStats::default(),
        );
        klingt.extend(
            alt.timeline.events[..bisher]
                .iter()
                .filter(|event| event.template.kind == CallbackEventKind::TriggerOn)
                .filter_map(|event| {
                    let alte = event.template.identity;
                    Some(StaticIdentity {
                        container: uebersetze(alte.container)?,
                        event: uebersetze(alte.event)?,
                        ..alte
                    })
                }),
        );
        // Was dieser Plan an der Stelle haelt und der Vorgaenger nicht, setzt jetzt ein. Was schon klingt, klingt weiter.
        self.aufholen
            .extend(liegende_toene(&self.timeline.events, frame, rest, &klingt));
        Ok(gleiche_uhr && weiter)
    }

    /// Ob dieser Plan ein Muster weiterspielt, das auch der Vorgaenger spielt. Wer im Lauf ein anderes waehlt, hoert
    /// dessen erste Runde. Ohne Kennungen und ohne Muster geht es weiter.
    fn spielt_weiter(&self, alt: &BlockPlanner) -> bool {
        let (Some(alte), Some(neue)) = (alt.kennungen.as_deref(), self.kennungen.as_deref()) else {
            return true;
        };
        let vorher: BTreeSet<ObjectHandle> = gespielte_muster(&alt.timeline.events).collect();
        vorher.is_empty()
            || gespielte_muster(&self.timeline.events)
                .filter_map(|handle| alte.handle(neue.kennung(handle)?).ok())
                .any(|handle| vorher.contains(&handle))
    }

    /// Wo ein Durchgang dieses Plans beginnt: am Anfang seiner Schleife, ohne Schleife am Anfang des Stuecks.
    fn anfang(&self) -> MusicalTime {
        self.timeline
            .default_loop
            .map_or(MusicalTime::ZERO, |schleife| schleife.start)
    }

    /// Die naechste Taktgrenze dieses Laufs: das naechste Vielfache von `takte` Takten ab dem Beginn des
    /// Durchgangs, spaetestens dessen Ende - dort finge er ohnehin neu an.
    ///
    /// Gezaehlt wird ab dem Cursor, also ab dem ersten Frame, der noch in keinem Paket steht. Steht der Cursor genau
    /// darauf, sind es 0 Frames.
    pub(crate) fn naechste_grenze(&self, takte: u8) -> Result<Taktgrenze, PlanningError> {
        let grenze = self.rastergrenze(i64::from(takte.max(1)) * TICKS_JE_TAKT)?;
        Ok(match self.naechster_sprung()? {
            Some(sprung) if sprung.frames < grenze.frames => sprung,
            _ => grenze,
        })
    }

    /// Das naechste Vielfache von `raster` Ticks, ohne Ruecksicht auf einen Kreis.
    fn rastergrenze(&self, raster: i64) -> Result<Taktgrenze, PlanningError> {
        let anfang = self.anfang();
        if matches!(
            self.pending_reset,
            Some(ResetReason::Loop | ResetReason::Kreis { .. })
        ) {
            // Der Durchgang ist am Ende des letzten Pakets zu Ende gegangen: Der Cursor steht auf der Grenze. Nach dem
            // Sprung eines Kreises steht er mitten in der Folge.
            return Ok(Taktgrenze {
                frames: 0,
                stelle: if self.steht_an_der_naht() {
                    MusicalTime::ticks(self.ganzer_tick(self.project_frame)?)
                } else {
                    anfang
                },
            });
        }
        let schritt = units(MusicalTime::ticks(raster));
        let hier = self.timeline.clock.musical_at_frame(self.project_frame)?;
        // Der Frame entscheidet, nicht die zurueckgerechnete Zeit: Sie liegt bis zu einem halben Frame daneben.
        let mut vielfaches = ((units(hier) - units(anfang)).max(0) / schritt).max(1);
        let (frame, stelle) = loop {
            let stelle = from_units(units(anfang) + vielfaches * schritt)?;
            let frame = self.timeline.frame_at(stelle)?;
            if frame >= self.project_frame {
                break (frame, stelle);
            }
            vielfaches += 1;
        };
        match (self.loop_range, self.timeline.default_loop) {
            (Some(range), Some(schleife)) if frame >= range.end => Ok(Taktgrenze {
                frames: range.end - self.project_frame,
                stelle: schleife.end,
            }),
            _ => Ok(Taktgrenze {
                frames: frame - self.project_frame,
                stelle,
            }),
        }
    }

    /// Wie viele Frames ein Takt am Anfang dieses Plans dauert; der Sequenzer hat nur ein Tempo. `None`, wenn die Uhr
    /// ihn nicht ausdruecken kann.
    pub(crate) fn takt_frames(&self) -> Option<f64> {
        let anfang = self.anfang();
        let ende = from_units(units(anfang) + units(MusicalTime::ticks(TICKS_JE_TAKT))).ok()?;
        let clock = &self.timeline.clock;
        let sekunden = clock.seconds_at(ende).ok()? - clock.seconds_at(anfang).ok()?;
        let frames = sekunden * f64::from(clock.sample_rate());
        (frames > 0.0).then_some(frames)
    }

    /// Setzt an der Taktgrenze ein: Der Lauf des Vorgaengers endet hier, dieser Plan beginnt bei seinem Takt 1.
    ///
    /// Das ist genau das, was zwischen zwei Gliedern einer Kette und am Ende jedes Durchgangs geschieht, und darum auch
    /// derselbe Weg: ein ausstehender Schleifen-Reset. Er beendet am ersten Frame jede offene Note des Vorgaengers mit
    /// ihrem Notenende (unter ihrer alten Identitaet) und raeumt seine Fahrten; der Ausklang bleibt, und die Lage im
    /// Takt laeuft durch.
    pub(crate) fn uebernimm_an_grenze(
        &mut self,
        alt: &mut BlockPlanner,
        grenze: Taktgrenze,
    ) -> Result<(), PlanningError> {
        let anfang = self.anfang();
        let frame = match self.loop_range {
            Some(range) => range.start,
            None => self.timeline.frame_at(anfang)?,
        };
        // Ab hier faellt nichts mehr.
        self.project_frame = frame;
        self.lauf_basis = alt.lauf_basis + grenze.stelle.quarters() - anfang.quarters();
        self.generation = alt.generation;
        self.loop_iteration = alt.loop_iteration.wrapping_add(1);
        // Aus einem Kreis nimmt der Neue auch keine lange Aufnahme mit.
        self.pending_reset = Some(alt.umkehrgrund().unwrap_or(ResetReason::Loop));
        self.active = std::mem::take(&mut alt.active);
        self.uebernommen.clear();
        self.waisen.clear();
        self.tausch_freigaben.clear();
        self.aufholen = aufholen_an(&self.timeline.events, frame);
        Ok(())
    }

    /// `#[cfg(test)]`: Zwei Beobachter ohne Wirkung. Sie beantworten
    /// die Fragen, die die Tests darunter stellen - wo steht der Cursor,
    /// wie viele Instanzen klingen. Auf der Leitung steht stattdessen der
    /// Geraeteframe des Callbacks (`status.ereignisse`).
    #[cfg(test)]
    pub fn project_frame(&self) -> u64 {
        self.project_frame
    }

    #[cfg(test)]
    pub fn active_instances(&self) -> usize {
        self.active.len()
    }

    pub fn seek(&mut self, position: MusicalTime) -> Result<(), PlanningError> {
        let mut frame = self.timeline.frame_at(position)?;
        if let Some(range) = self.loop_range {
            frame = normalize_loop_frame(frame, range);
        }
        let rest = liegerest(&self.timeline.clock, frame)?;
        self.project_frame = frame;
        self.loop_iteration = 0;
        self.lauf_basis = 0.0;
        self.durchlauf = 0;
        self.mark_reset(ResetReason::Seek);
        // Der Reset leert die Fahrtenbank; was an der Stelle schon faehrt, kommt hinter ihm neu - und davor Tempo
        // und Klang des Musters an der Stelle, zuletzt die Toene, die dort liegen.
        self.aufholen = aufholen_an(&self.timeline.events, frame);
        self.aufholen.extend(liegende_toene(
            &self.timeline.events,
            frame,
            rest,
            &BTreeSet::new(),
        ));
        Ok(())
    }

    /// Die Basis des Laufs hinter einem Tausch. `roh` haelt die Lage ohne Sprung und ist darum ein Vielfaches der
    /// alten Musterlaenge. Ist das neue Muster anders lang, wird sie auf ein Vielfaches der neuen abgerundet.
    fn basis_nach_tausch(&self, alt: &BlockPlanner, roh: f64) -> f64 {
        let laenge = |plan: &BlockPlanner| {
            plan.timeline
                .default_loop
                .map(|l| l.end.quarters() - l.start.quarters())
                .filter(|l| *l > 0.0)
        };
        match (laenge(alt), laenge(self)) {
            (Some(vorher), Some(jetzt)) if (vorher - jetzt).abs() >= 1e-6 => {
                ((roh + 1e-3) / jetzt).floor() * jetzt
            }
            _ => roh,
        }
    }

    /// Der Schlag im Stueck an einem Projektframe.
    fn schlag_an(&self, frame: u64) -> Result<f64, PlanningError> {
        Ok(self.timeline.clock.musical_at_frame(frame)?.quarters())
    }

    /// Wo der Lauf steht: der Schlag im Stueck, hinter allem, was die Schleife schon gespielt hat. Ein Start mitten im
    /// Stueck beginnt also dort, nicht bei null.
    fn lage(&self) -> Result<f64, PlanningError> {
        Ok(self.lauf_basis + self.schlag_an(self.project_frame)?)
    }

    /// Der Durchlauf an der Stelle des Planungscursors. Zusammen mit [`Self::position_anchor_frame`] aufnehmen:
    /// Von dort an zaehlt [`Self::position_after_frames`] weiter.
    pub(crate) fn durchlauf(&self) -> u32 {
        self.durchlauf
    }

    /// Vor dem Vorfuellen nach einem eventuellen Seek aufnehmen. Der spaeter
    /// vorauslaufende Planungscursor ist keine abgespielte Position.
    pub(crate) fn position_anchor_frame(&self) -> Option<u64> {
        self.playing.then_some(self.project_frame)
    }

    /// Ein bestaetigter Geraeteframe relativ zum Aktivierungsanker. Benutzt
    /// dieselbe Uhr und denselben Loop wie plan_block, ohne den Planercursor
    /// zu bewegen. Die Umrechnung laeuft ausschliesslich auf dem Steuerthread.
    pub(crate) fn position_after_frames(
        &self,
        anchor_frame: u64,
        elapsed_frames: u64,
    ) -> Result<(MusicalTime, u64), PlanningError> {
        let (frame, iteration) = match self.loop_range {
            Some(range) => {
                let anchor = normalize_loop_frame(anchor_frame, range) - range.start;
                let length = u128::from(range.end - range.start);
                let elapsed = u128::from(anchor) + u128::from(elapsed_frames);
                (
                    range.start + (elapsed % length) as u64,
                    (elapsed / length) as u64,
                )
            }
            None => (
                anchor_frame
                    .checked_add(elapsed_frames)
                    .ok_or(PlanningError::FrameOverflow)?,
                0,
            ),
        };
        Ok((self.timeline.clock.musical_at_frame(frame)?, iteration))
    }

    pub fn plan_block(
        &mut self,
        device_start_frame: u64,
        frames: u32,
        payload: &mut CallbackPayload,
    ) -> Result<BlockReport, PlanningError> {
        let before = self.project_frame;
        let mut stats = QueryStats::default();
        let mut spans = [EMPTY_SPAN; MAX_SPANS];
        let (span_count, after, deferred_wrap) = if self.playing && frames > 0 {
            self.make_spans(frames, &mut spans)?
        } else {
            (0, self.project_frame, false)
        };
        let mut ranges = [EMPTY_RANGE; MAX_SPANS];
        for index in 0..span_count {
            let span = spans[index];
            let start = lower_bound(&self.timeline.events, span.start, &mut stats);
            let end = lower_bound(&self.timeline.events, span.end, &mut stats);
            ranges[index] = EventRange { start, end };
            stats.indexed_events_examined += end - start;
            if span.reset_after {
                stats.loop_wraps += 1;
            }
        }

        let required = self.required_capacity(&spans, &ranges, span_count)?;
        // Aufgeholt wird im ersten gespielten Block; ohne Spanne bleibt es stehen.
        let aufholen = if span_count > 0 {
            self.aufholen.len()
        } else {
            0
        };
        let required = required
            .checked_add(aufholen)
            .ok_or(PlanningError::TooManyEvents)?;
        let lage = (span_count > 0).then(|| self.lage()).transpose()?;
        // Endet dieses Paket an der Naht des Kreises, springt der Cursor hinter ihm.
        let sprung = match self.naechster_sprung()? {
            Some(s) if span_count > 0 && s.frames == u64::from(frames) => {
                self.sprung_an(s.stelle)?
            }
            _ => None,
        };
        payload.begin(device_start_frame, frames, self.generation, lage, required)?;

        if let Some(reason) = self.pending_reset.take() {
            emit_reset(
                &mut self.active,
                payload,
                self.timeline.deck_address,
                0,
                reason,
            );
            self.uebernommen.clear();
            self.waisen.clear();
        } else {
            // Im Normalfall ist die Liste leer und die Schleife kostet nichts.
            for alte in self.waisen.drain(..) {
                if let Some(stop) = self.active.remove(&alte) {
                    payload.push(CallbackEvent {
                        identity: alte,
                        data: stop.data,
                        sample_offset: 0,
                        target: stop.target,
                        kind: stop.kind,
                        deck_address: self.timeline.deck_address,
                        muster: 0,
                    });
                }
            }
        }

        if aufholen > 0 {
            let iteration = spans[0].loop_iteration;
            for event in self.aufholen.drain(..) {
                emit_template(
                    &mut self.active,
                    &mut self.uebernommen,
                    payload,
                    self.timeline.deck_address,
                    &event,
                    0,
                    iteration,
                    spans[0].durchlauf,
                );
            }
        }

        for index in 0..span_count {
            let span = spans[index];
            let range = ranges[index];
            for event in &self.timeline.events[range.start..range.end] {
                let offset64 = u64::from(span.sample_offset) + event.frame - span.start;
                let offset = u32::try_from(offset64).map_err(|_| PlanningError::FrameOverflow)?;
                emit_template(
                    &mut self.active,
                    &mut self.uebernommen,
                    payload,
                    self.timeline.deck_address,
                    event,
                    offset,
                    span.loop_iteration,
                    span.durchlauf,
                );
            }
            if span.reset_after {
                let offset = span
                    .sample_offset
                    .checked_add((span.end - span.start) as u32)
                    .ok_or(PlanningError::FrameOverflow)?;
                emit_reset(
                    &mut self.active,
                    payload,
                    self.timeline.deck_address,
                    offset,
                    ResetReason::Loop,
                );
                self.uebernommen.clear();
            }
        }

        self.project_frame = after;
        let umlaeufe = stats.loop_wraps + usize::from(deferred_wrap);
        self.durchlauf = self.durchlauf.wrapping_add(umlaeufe as u32);
        if umlaeufe > 0
            && let Some(schleife) = self.timeline.default_loop
        {
            self.lauf_basis +=
                umlaeufe as f64 * (schleife.end.quarters() - schleife.start.quarters());
        }
        if deferred_wrap {
            self.loop_iteration = self.loop_iteration.wrapping_add(1);
            self.pending_reset = Some(ResetReason::Loop);
        } else if span_count > 0 {
            self.loop_iteration = spans[span_count - 1].loop_iteration;
            if spans[span_count - 1].reset_after {
                self.loop_iteration = self.loop_iteration.wrapping_add(1);
            }
        }
        let gesprungen = sprung.is_some();
        if let Some(sprung) = sprung {
            self.springe(sprung, deferred_wrap);
        }
        stats.emitted_events = payload.events().len();
        stats.active_instances = self.active.len();
        Ok(BlockReport {
            project_frame_before: before,
            project_frame_after: self.project_frame,
            generation: self.generation,
            gesprungen,
            stats,
        })
    }

    fn required_capacity(
        &self,
        spans: &[Span; MAX_SPANS],
        ranges: &[EventRange; MAX_SPANS],
        span_count: usize,
    ) -> Result<usize, PlanningError> {
        let mut active = self.active.clone();
        let mut required = 0usize;
        if self.pending_reset.is_some() {
            required = required
                .checked_add(active.len() + 1)
                .ok_or(PlanningError::TooManyEvents)?;
            active.clear();
        } else {
            // Die Stops der Waisen einer nahtlosen Uebernahme.
            required = required
                .checked_add(self.waisen.len())
                .ok_or(PlanningError::TooManyEvents)?;
            for alte in &self.waisen {
                active.remove(alte);
            }
        }
        // Ein liegender Ton braucht am Schleifenende seinen Stop wie jeder andere.
        if span_count > 0 {
            for event in &self.aufholen {
                simulate(&mut active, event.template, spans[0].loop_iteration);
            }
        }
        for index in 0..span_count {
            let span = spans[index];
            let range = ranges[index];
            for event in &self.timeline.events[range.start..range.end] {
                required = required
                    .checked_add(1)
                    .ok_or(PlanningError::TooManyEvents)?;
                simulate(&mut active, event.template, span.loop_iteration);
            }
            if span.reset_after {
                required = required
                    .checked_add(active.len() + 1)
                    .ok_or(PlanningError::TooManyEvents)?;
                active.clear();
            }
        }
        Ok(required)
    }

    fn make_spans(
        &self,
        frames: u32,
        output: &mut [Span; MAX_SPANS],
    ) -> Result<(usize, u64, bool), PlanningError> {
        let Some(loop_range) = self.loop_range else {
            let end = self
                .project_frame
                .checked_add(u64::from(frames))
                .ok_or(PlanningError::FrameOverflow)?;
            output[0] = Span {
                start: self.project_frame,
                end,
                sample_offset: 0,
                loop_iteration: self.loop_iteration,
                durchlauf: self.durchlauf,
                reset_after: false,
            };
            return Ok((1, end, false));
        };

        let mut count = 0usize;
        let mut remaining = u64::from(frames);
        let mut offset = 0u32;
        let mut current = normalize_loop_frame(self.project_frame, loop_range);
        let mut iteration = self.loop_iteration;
        let mut durchlauf = self.durchlauf;
        let mut deferred_wrap = false;
        while remaining > 0 {
            if count == MAX_SPANS {
                return Err(PlanningError::TooManyLoopWraps {
                    limit: MAX_LOOP_WRAPS_PER_BLOCK,
                });
            }
            let available = loop_range.end - current;
            let take = remaining.min(available);
            let reaches_end = take == available;
            let reset_after = reaches_end && remaining > take;
            output[count] = Span {
                start: current,
                end: current + take,
                sample_offset: offset,
                loop_iteration: iteration,
                durchlauf,
                reset_after,
            };
            count += 1;
            remaining -= take;
            offset = offset
                .checked_add(take as u32)
                .ok_or(PlanningError::FrameOverflow)?;
            current += take;
            if reaches_end {
                current = loop_range.start;
                if remaining > 0 {
                    iteration = iteration.wrapping_add(1);
                    durchlauf = durchlauf.wrapping_add(1);
                } else {
                    deferred_wrap = true;
                }
            }
        }
        Ok((count, current, deferred_wrap))
    }

    fn mark_reset(&mut self, reason: ResetReason) {
        self.generation = self.generation.wrapping_add(1).max(1);
        self.pending_reset = Some(reason);
    }
}

fn normalize_loop_frame(frame: u64, range: FrameRange) -> u64 {
    if frame >= range.start && frame < range.end {
        frame
    } else {
        range.start + frame.saturating_sub(range.start) % (range.end - range.start)
    }
}

fn aufholen_an(events: &[IndexedEvent], frame: u64) -> Vec<IndexedEvent> {
    let mut aufholen: Vec<IndexedEvent> = fenster_an(events, frame).collect();
    aufholen.extend(fahrten_an(events, frame));
    aufholen
}

fn liegerest(clock: &TempoIndex, frame: u64) -> Result<u64, PlanningError> {
    let hier = units(clock.musical_at_frame(frame)?);
    let bis = from_units(hier + units(MusicalTime::ticks(LIEGEREST_TICKS)))?;
    Ok(clock.frame_at(bis)?.saturating_sub(frame).max(1))
}

/// Liegende Toene: jede Gate-Note, die vor `frame` begonnen hat und dort noch mindestens `rest` Frames dauert, als
/// Anschlag auf `frame` gelegt, in der Reihenfolge ihrer Anfaenge. Sie behaelt ihre Identitaet: Ihr Ende steht schon im
/// Plan und findet sie darunter. Wie lange sie schon liegt, steht in `vor`.
fn liegende_toene(
    events: &[IndexedEvent],
    frame: u64,
    rest: u64,
    klingt: &BTreeSet<StaticIdentity>,
) -> Vec<IndexedEvent> {
    let grenze = lower_bound(events, frame, &mut QueryStats::default());
    let mut offen: BTreeMap<StaticIdentity, (usize, IndexedEvent)> = BTreeMap::new();
    let mut einzeln: BTreeMap<ObjectHandle, Vec<(usize, IndexedEvent)>> = BTreeMap::new();
    for (platz, event) in events[..grenze].iter().enumerate() {
        match event.template.kind {
            CallbackEventKind::NoteOn => {
                offen.insert(event.template.identity, (platz, *event));
            }
            CallbackEventKind::NoteOff => {
                offen.remove(&event.template.identity);
            }
            CallbackEventKind::TriggerOn => {
                let letzte = einzeln.entry(event.template.target).or_default();
                letzte.retain(|(_, schlag)| schlag.frame == event.frame);
                letzte.push((platz, *event));
            }
            _ => {}
        }
    }
    let mut liegend = Vec::with_capacity(offen.len());
    for event in &events[grenze..] {
        if offen.is_empty() {
            break;
        }
        if event.template.kind == CallbackEventKind::NoteOff
            && let Some(ton) = offen.remove(&event.template.identity)
            && event.frame - frame >= rest
        {
            liegend.push(ton);
        }
    }
    liegend.retain(|(_, ton)| !klingt.contains(&ton.template.identity));
    liegend.sort_unstable_by_key(|(platz, _)| *platz);
    let aelteste = liegend.len().saturating_sub(LIEGEND_MAX);
    liegend.drain(..aelteste);
    let mut schlaege: Vec<_> = einzeln
        .into_values()
        .flatten()
        .filter(|(_, schlag)| !klingt.contains(&schlag.template.identity))
        .collect();
    schlaege.sort_unstable_by_key(|(platz, _)| *platz);
    let aelteste = (liegend.len() + schlaege.len()).saturating_sub(LIEGEND_MAX);
    liegend.extend(schlaege.into_iter().skip(aelteste));
    liegend.sort_unstable_by_key(|(platz, _)| *platz);
    liegend
        .into_iter()
        .map(|(_, mut ton)| {
            let her = u32::try_from(frame - ton.frame).unwrap_or(u32::MAX);
            ton.frame = frame;
            if let CallbackData::Note { mode, vor, .. } = &mut ton.template.data {
                *mode = CallbackNoteMode::Liegend;
                *vor = her;
            }
            ton
        })
        .collect()
}

/// Tempo und Klang aufholen, in dieser Reihenfolge: was am Anfang des Musterfensters gestellt wird, in dem die Stelle
/// liegt. Nur Steuerpfad.
fn fenster_an(events: &[IndexedEvent], frame: u64) -> impl Iterator<Item = IndexedEvent> {
    let tempo = fensterwert_an(events, frame, |d| matches!(d, CallbackData::Tempo { .. }));
    let klang = fensterwert_an(events, frame, |d| matches!(d, CallbackData::Klang { .. }));
    tempo.into_iter().chain(klang)
}

/// Das letzte Ereignis dieser Art vor `frame`, auf `frame` gelegt. Liegt an `frame` selbst eines
/// (Fensteranfang), bestimmt es sich dort, und nichts ist aufzuholen. Ohne eigenen Klang oder
/// eigenes Tempo je Muster hat der Plan keines: `None`.
fn fensterwert_an(
    events: &[IndexedEvent],
    frame: u64,
    art: impl Fn(&CallbackData) -> bool,
) -> Option<IndexedEvent> {
    let ist = |event: &IndexedEvent| art(&event.template.data);
    let mut stats = QueryStats::default();
    let grenze = lower_bound(events, frame, &mut stats);
    if events[grenze..]
        .iter()
        .take_while(|e| e.frame == frame)
        .any(ist)
    {
        return None;
    }
    let mut letztes = *events[..grenze].iter().rev().find(|e| ist(e))?;
    letztes.frame = frame;
    Some(letztes)
}

/// Aufholen: je Geraetebahn (Ziel und Parameter) die letzte Strecke vor `frame`, zugeschnitten auf `frame`. Eine
/// Strecke, die dort noch faehrt, beginnt bei `frame` mit dem Anteil `t0`, den sie an dieser Stelle erreicht hat, und der
/// Restdauer; eine schon beendete steht auf ihrem Endwert (`frames` 0, `t0 = t1`). Eine Freigabe als letzte Strecke
/// laesst den Regler der Spur gelten - nichts aufzuholen.
fn fahrten_an(events: &[IndexedEvent], frame: u64) -> Vec<IndexedEvent> {
    let schluessel = |event: &IndexedEvent| -> Option<(ObjectHandle, ParameterHandle)> {
        match event.template.data {
            CallbackData::Fahrt { parameter, .. } => Some((event.template.target, parameter)),
            CallbackData::Automation { parameter, .. } if event.template.muster != 0 => {
                Some((event.template.target, parameter))
            }
            _ => None,
        }
    };
    let mut stats = QueryStats::default();
    let grenze = lower_bound(events, frame, &mut stats);
    let mut letzte: Vec<IndexedEvent> = Vec::new();
    for event in &events[..grenze] {
        let Some(bahn) = schluessel(event) else {
            continue;
        };
        match letzte.iter().position(|e| schluessel(e) == Some(bahn)) {
            Some(platz) => letzte[platz] = *event,
            None => letzte.push(*event),
        }
    }
    if letzte.is_empty() {
        return letzte;
    }
    for event in events[grenze..].iter().take_while(|e| e.frame == frame) {
        if let Some(bahn) = schluessel(event) {
            letzte.retain(|e| schluessel(e) != Some(bahn));
        }
    }
    letzte.retain_mut(|event| zuschneiden(event, frame));
    letzte
}

/// Schneidet eine Strecke auf `frame` zu: Faehrt sie dort noch, beginnt sie bei `frame` mit dem Anteil `t0`, den sie
/// erreicht hat, und der Restdauer; eine schon beendete steht auf ihrem Endwert (`frames` 0, `t0 = t1`). Ein
/// Punktwert gilt dort unveraendert. `false` fuer eine Freigabe und alles andere.
fn zuschneiden(event: &mut IndexedEvent, frame: u64) -> bool {
    let anfang = event.frame;
    if matches!(event.template.data, CallbackData::Automation { .. }) {
        event.frame = frame;
        return true;
    }
    let CallbackData::Fahrt {
        kurve,
        frames,
        t0,
        t1,
        ..
    } = &mut event.template.data
    else {
        return false;
    };
    if *kurve == FAHRT_FREI {
        return false;
    }
    let ende = anfang.saturating_add(u64::from(*frames));
    if *frames > 0 && ende > frame {
        let anteil = (frame - anfang) as f64 / f64::from(*frames);
        *t0 = (f64::from(*t0) + (f64::from(*t1) - f64::from(*t0)) * anteil) as f32;
        *frames = (ende - frame) as u32;
    } else {
        *t0 = *t1;
        *frames = 0;
    }
    event.frame = frame;
    true
}

/// Eine Freigabe am Uebergabepunkt eines nahtlosen Tauschs: das Ziel in den Handles des neuen Plans und in denen des
/// Vorgaengers.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct TauschFreigabe {
    pub ziel: ObjectHandle,
    pub parameter: ParameterHandle,
    pub ziel_alt: ObjectHandle,
    pub parameter_alt: ParameterHandle,
}

/// Was eine Geraete- oder Pegelbahn an einer Stelle tut.
#[derive(Debug, Clone, Copy)]
enum Bahnstand {
    /// Eine Strecke, zugeschnitten auf die Stelle, oder der letzte Punkt einer Pegelbahn, auf die Stelle gelegt.
    Ereignis(IndexedEvent),
    /// Eine Freigabe: Der Regler der Spur gilt.
    Frei,
}

impl Bahnstand {
    /// Ob zwei Staende dasselbe tun — ohne Handles, Identitaet und Musterplatz, die nur in ihrem Kompilat gelten. Zahlen
    /// Bit fuer Bit: Dieselbe Bahn an derselben Stelle ergibt dieselben Bits.
    fn gleich(&self, anderer: &Self) -> bool {
        match (self, anderer) {
            (Self::Frei, Self::Frei) => true,
            (Self::Ereignis(a), Self::Ereignis(b)) => match (a.template.data, b.template.data) {
                (
                    CallbackData::Fahrt {
                        kurve: k1,
                        frames: f1,
                        von: v1,
                        bis: b1,
                        t0: s1,
                        t1: e1,
                        ..
                    },
                    CallbackData::Fahrt {
                        kurve: k2,
                        frames: f2,
                        von: v2,
                        bis: b2,
                        t0: s2,
                        t1: e2,
                        ..
                    },
                ) => {
                    k1 == k2
                        && f1 == f2
                        && [v1, b1, s1, e1].map(f32::to_bits) == [v2, b2, s2, e2].map(f32::to_bits)
                }
                (
                    CallbackData::Automation { value: w1, .. },
                    CallbackData::Automation { value: w2, .. },
                ) => w1.to_bits() == w2.to_bits(),
                _ => false,
            },
            _ => false,
        }
    }
}

/// Der Schluessel einer Bahn ueber Kompilate hinweg: Kennung des Ziels und Name des Reglers.
type Bahnschluessel = (ObjectId, String);

/// Was jede Geraete- und Pegelbahn an `frame` tut: das letzte Ereignis vor `frame` — eine Strecke zugeschnitten wie
/// beim Aufholen, der Punkt einer Pegelbahn auf `frame` gelegt, oder eine Freigabe —, mit den Handles dieses Kompilats.
/// Dazu die Bahnen, die AN `frame` ein Ereignis haben: Die bestimmt der Plan dort selbst. Nur Steuerpfad.
#[allow(clippy::type_complexity)]
fn bahnstaende(
    events: &[IndexedEvent],
    frame: u64,
    kennungen: &IdRegistry,
) -> (
    BTreeMap<Bahnschluessel, (ObjectHandle, ParameterHandle, Bahnstand)>,
    Vec<Bahnschluessel>,
) {
    let schluessel = |event: &IndexedEvent| -> Option<(ObjectHandle, ParameterHandle)> {
        match event.template.data {
            CallbackData::Fahrt { parameter, .. } => Some((event.template.target, parameter)),
            CallbackData::Automation { parameter, .. }
                if kennungen
                    .parameter_name(parameter)
                    .is_some_and(|name| PEGELBAHNEN.contains(&name)) =>
            {
                Some((event.template.target, parameter))
            }
            _ => None,
        }
    };
    let name = |(ziel, parameter): (ObjectHandle, ParameterHandle)| -> Option<Bahnschluessel> {
        Some((
            kennungen.kennung(ziel)?.clone(),
            kennungen.parameter_name(parameter)?.to_owned(),
        ))
    };
    let mut stats = QueryStats::default();
    let grenze = lower_bound(events, frame, &mut stats);
    let mut letzte: BTreeMap<(ObjectHandle, ParameterHandle), IndexedEvent> = BTreeMap::new();
    for event in &events[..grenze] {
        if let Some(bahn) = schluessel(event) {
            letzte.insert(bahn, *event);
        }
    }
    let mut staende = BTreeMap::new();
    for (bahn, mut event) in letzte {
        let Some(n) = name(bahn) else {
            continue;
        };
        let stand = if zuschneiden(&mut event, frame) {
            Bahnstand::Ereignis(event)
        } else {
            Bahnstand::Frei
        };
        staende.insert(n, (bahn.0, bahn.1, stand));
    }
    let selbst = events[grenze..]
        .iter()
        .take_while(|e| e.frame == frame)
        .filter_map(|e| schluessel(e).and_then(&name))
        .collect();
    (staende, selbst)
}

/// Bahnen im nahtlosen Tausch. Was der neue Plan an der Uebergabestelle anders fuehrt als der alte, geht am
/// Uebergabepunkt hinaus: eine Strecke oder ein Pegelpunkt, die der neue Plan dort traegt und der alte nicht so — eine
/// Bahn, die Rueckgaengig wieder eingeschaltet hat, klingt sofort statt erst an ihrem naechsten Punkt.
fn bahnen_im_tausch(
    alt: &BlockPlanner,
    neu: &BlockPlanner,
    frame: u64,
) -> (Vec<IndexedEvent>, Vec<TauschFreigabe>) {
    let (Some(k_alt), Some(k_neu)) = (alt.kennungen.as_deref(), neu.kennungen.as_deref()) else {
        return (Vec::new(), Vec::new());
    };
    let (alte, _) = bahnstaende(&alt.timeline.events, alt.project_frame, k_alt);
    let (neue, selbst) = bahnstaende(&neu.timeline.events, frame, k_neu);
    let mut aufholen = Vec::new();
    let mut freigaben = Vec::new();
    for (bahn, (_, _, stand)) in &neue {
        let Bahnstand::Ereignis(event) = stand else {
            continue;
        };
        if selbst.contains(bahn) || alte.get(bahn).is_some_and(|(_, _, a)| a.gleich(stand)) {
            continue;
        }
        aufholen.push(*event);
    }
    for (bahn, (ziel_alt, parameter_alt, stand)) in &alte {
        let Bahnstand::Ereignis(event) = stand else {
            continue;
        };
        if selbst.contains(bahn) || matches!(neue.get(bahn), Some((_, _, Bahnstand::Ereignis(_)))) {
            continue;
        }
        let (Ok(ziel), Ok(parameter)) = (k_neu.handle(&bahn.0), k_neu.parameter_handle(&bahn.1))
        else {
            continue;
        };
        aufholen.push(IndexedEvent {
            frame,
            order: 0,
            rang: 0,
            template: EventTemplate {
                identity: StaticIdentity {
                    container: ObjectHandle::UNBOUND,
                    event: ObjectHandle::UNBOUND,
                    occurrence: 0,
                    sub_index: 3,
                },
                target: ziel,
                kind: CallbackEventKind::Automation,
                data: CallbackData::Fahrt {
                    parameter,
                    kurve: FAHRT_FREI,
                    frames: 0,
                    von: 0.0,
                    bis: 0.0,
                    t0: 0.0,
                    t1: 0.0,
                },
                muster: event.template.muster,
                wurf: None,
            },
        });
        freigaben.push(TauschFreigabe {
            ziel,
            parameter,
            ziel_alt: *ziel_alt,
            parameter_alt: *parameter_alt,
        });
    }
    (aufholen, freigaben)
}

/// Die Muster, die ein Plan spielt, je Fenster einmal.
fn gespielte_muster(events: &[IndexedEvent]) -> impl Iterator<Item = ObjectHandle> {
    events.iter().filter_map(|event| match event.template.data {
        CallbackData::Pattern { pattern } => Some(pattern),
        _ => None,
    })
}

fn lower_bound(events: &[IndexedEvent], frame: u64, stats: &mut QueryStats) -> usize {
    let mut left = 0usize;
    let mut right = events.len();
    while left < right {
        stats.index_comparisons += 1;
        let middle = left + (right - left) / 2;
        if events[middle].frame < frame {
            left = middle + 1;
        } else {
            right = middle;
        }
    }
    left
}

fn identity(template: EventTemplate, loop_iteration: u32) -> EventIdentity {
    EventIdentity {
        container: template.identity.container,
        event: template.identity.event,
        occurrence: template.identity.occurrence,
        loop_iteration,
        sub_index: template.identity.sub_index,
        reserved: 0,
    }
}

fn stop_for(template: EventTemplate) -> Option<ActiveStop> {
    let kind = match template.kind {
        CallbackEventKind::NoteOn => CallbackEventKind::NoteOff,
        CallbackEventKind::TriggerOn => CallbackEventKind::TriggerOff,
        CallbackEventKind::ClipStart => CallbackEventKind::ClipStop,
        _ => return None,
    };
    Some(ActiveStop {
        target: template.target,
        kind,
        data: template.data,
    })
}

/// Die Hoehe eines Notenereignisses; ein Clip hat keine.
fn tonhoehe(data: CallbackData) -> Option<u8> {
    match data {
        CallbackData::Note { pitch, .. } => Some(pitch),
        _ => None,
    }
}

fn is_stop(kind: CallbackEventKind) -> bool {
    matches!(
        kind,
        CallbackEventKind::NoteOff | CallbackEventKind::TriggerOff | CallbackEventKind::ClipStop
    )
}

fn simulate(
    active: &mut BTreeMap<EventIdentity, ActiveStop>,
    template: EventTemplate,
    loop_iteration: u32,
) {
    let identity = identity(template, loop_iteration);
    if let Some(stop) = stop_for(template) {
        active.insert(identity, stop);
    } else if is_stop(template.kind) {
        active.remove(&identity);
    }
}

#[allow(clippy::too_many_arguments)]
fn emit_template(
    active: &mut BTreeMap<EventIdentity, ActiveStop>,
    uebernommen: &mut Vec<(EventIdentity, EventIdentity)>,
    payload: &mut CallbackPayload,
    address: u8,
    event: &IndexedEvent,
    sample_offset: u32,
    loop_iteration: u32,
    durchlauf: u32,
) {
    let wurf = event.template.wurf;
    let mut identity = identity(event.template, loop_iteration);
    if is_stop(event.template.kind) {
        // Nahtlose Uebernahme: Beendet dieser Stop eine Instanz des Vorgaengerplans, geht
        // er unter deren Identitaet hinaus - nur unter ihr kennt der Callback die Stimme.
        if !uebernommen.is_empty()
            && let Some(platz) = uebernommen.iter().position(|(neu, _)| *neu == identity)
        {
            identity = uebernommen.swap_remove(platz).1;
        }
        let klang = active.remove(&identity).is_some();
        // Fiel der Anschlag aus, gibt es nichts zu beenden. Gefragt wird die klingende Note, nicht noch einmal der
        // Wurf: Beginnt der Lauf mitten in ihr, hat sie auch bei einem Treffer nie angefangen.
        if wurf.is_some() && !klang {
            return;
        }
    } else if wurf.is_some_and(|w| !w.trifft(durchlauf)) {
        return;
    }
    payload.push(CallbackEvent {
        identity,
        data: event.template.data,
        sample_offset,
        target: event.template.target,
        kind: event.template.kind,
        deck_address: address,
        muster: event.template.muster,
    });
    if let Some(stop) = stop_for(event.template) {
        active.insert(identity, stop);
    }
}

fn emit_reset(
    active: &mut BTreeMap<EventIdentity, ActiveStop>,
    payload: &mut CallbackPayload,
    address: u8,
    sample_offset: u32,
    reason: ResetReason,
) {
    for (identity, stop) in active.iter() {
        payload.push(CallbackEvent {
            identity: *identity,
            data: stop.data,
            sample_offset,
            target: stop.target,
            kind: stop.kind,
            deck_address: address,
            muster: 0,
        });
    }
    active.clear();
    payload.push(CallbackEvent {
        identity: EventIdentity {
            container: ObjectHandle::UNBOUND,
            event: ObjectHandle::UNBOUND,
            occurrence: 0,
            loop_iteration: 0,
            sub_index: 0,
            reserved: 0,
        },
        data: CallbackData::Reset { reason },
        sample_offset,
        target: ObjectHandle::UNBOUND,
        kind: CallbackEventKind::TransportReset,
        deck_address: address,
        muster: 0,
    });
}
