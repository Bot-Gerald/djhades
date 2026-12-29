use super::ereignis::{
    CallbackClipKind, CallbackData, CallbackEventKind, CallbackNoteMode, FAHRT_EXPONENTIELL,
    FAHRT_FREI, FAHRT_GEHALTEN, FAHRT_LINEAR, GLOBAL_ADDRESS, ObjectHandle, ParameterHandle,
};
use super::kettenfahrt::{Gliedlinien, kettenbahnen};
use super::kettenpausen::{Durchgang, Gliedpausen};
use super::silben::Silbenreihe;
use super::wurf::{Rundenzaehler, Wurf, entscheiden};
use super::zeitindex::{TempoIndex, add, from_units, min_time, sub, units};
use super::{MusicalRange, PlanningError};
use crate::projekt::notenblatt::kennungskopf;
use crate::projekt::{
    Arrangement, AutomationLane, ChainPause, ChainSweep, Clip, ClipContent, MAX_NESTING_DEPTH,
    MusicalTime, Note, NoteMode, Noten, ObjectId, PPQ, Pattern, Project, ProjectDeck, RatchetShape,
    SequencerState, Shuffle, SourceMode, SourceTime, TempoMap, Track, TrackContent, TransportOwner,
    mustertempo,
};

// Gleichzeitige Klammern sind strukturell geordnet, niemals nach zufaelligen
// Objektkennungen: Note aus, Blatt aus, innere Gruppen aus, aeussere Gruppen
// aus, Tempo und Klang des Musters, Steuerwerte, aeussere Gruppen an, innere
// Gruppen an, Blatt an, Note an.
const ORDER_STOP: u8 = 0;
const ORDER_CLIP_STOP: u8 = 1;
const ORDER_GROUP_STOP: u8 = 2;
/// Tempo je Muster: vor allem, was im neuen Fenster beginnt.
const ORDER_TEMPO: u8 = ORDER_GROUP_STOP + MAX_NESTING_DEPTH as u8;
/// Klang je Muster: hinter der Freigabe der Fahrten des alten Fensters (`ORDER_STOP`), vor neuen
/// Fahrten und Pegelbahnen (`ORDER_AUTOMATION`) und vor den Noten — der erste Ton eines Musters
/// hört seinen Satz, eine Fahrt auf demselben Regler liegt darüber.
const ORDER_KLANG: u8 = ORDER_TEMPO + 1;
const ORDER_AUTOMATION: u8 = ORDER_KLANG + 1;
const ORDER_PATTERN: u8 = ORDER_AUTOMATION + 1;
const ORDER_GROUP_START: u8 = ORDER_PATTERN + 1;
const ORDER_CLIP_START: u8 = ORDER_GROUP_START + MAX_NESTING_DEPTH as u8;
const ORDER_START: u8 = ORDER_CLIP_START + 1;

/// Wo eine Kennung des Projekts steht. Die Kennungen der Noten bleiben in ihren Blättern: Die Tafel ordnet sie, statt
/// sie zu kopieren.
#[derive(Debug, Clone, Copy)]
enum Ort {
    Rest(u32),
    Note { blatt: u32, note: u32 },
}

fn kennung_an<'a>(rest: &'a [ObjectId], blaetter: &'a [Noten], ort: Ort) -> &'a ObjectId {
    match ort {
        Ort::Rest(platz) => &rest[platz as usize],
        Ort::Note { blatt, note } => &blaetter[blatt as usize][note as usize].id,
    }
}

#[derive(Debug, Clone)]
pub struct IdRegistry {
    /// Alle Kennungen des Projekts, geordnet und je einmal: Der Platz ist der Handle.
    orte: Vec<Ort>,
    rest: Vec<ObjectId>,
    /// Geteilt mit dem Projekt, nicht kopiert.
    blaetter: Vec<Noten>,
    /// Je Blatt der Handle jeder Note, in Notenfolge: Wer ein Muster übersetzt, sucht keine Note mehr nach ihrer Kennung.
    griffe: Vec<Vec<ObjectHandle>>,
    parameters: Vec<String>,
    /// Spurkennung → Rang in der Besitzerliste (globaler Sequenzer, dann Decks), nach
    /// Kennung sortiert. Gleichzeitige Ereignisse gleicher Ordnung stehen in diesem
    /// Rang: Hat geschlossen hinter Hat offen.
    spurrang: Vec<(ObjectId, u16)>,
}

impl IdRegistry {
    fn from_project(project: &Project) -> Result<Self, PlanningError> {
        let mut rest = vec![
            project.id.clone(),
            project.root_arrangement_id.clone(),
            project.master.id.clone(),
        ];
        rest.extend(project.decks.iter().map(|value| value.id.clone()));
        rest.extend(project.sources.iter().map(|value| value.id.clone()));
        rest.extend(project.tracks.iter().map(|value| value.id.clone()));
        rest.extend(project.patterns.iter().map(|value| value.id.clone()));
        rest.extend(project.clips.iter().map(|value| value.id.clone()));
        rest.extend(project.arrangements.iter().map(|value| value.id.clone()));
        rest.extend(project.automation.iter().map(|value| value.id.clone()));
        rest.extend(
            project
                .automation
                .iter()
                .flat_map(|lane| lane.points.iter().map(|value| value.id.clone())),
        );
        if let Some(global) = &project.global_sequencer {
            rest.push(global.id.clone());
        }
        rest.sort();
        rest.dedup();
        let blaetter: Vec<Noten> = project.patterns.iter().map(|p| p.notes.clone()).collect();
        let gesamt = rest.len() + blaetter.iter().map(|blatt| blatt.len()).sum::<usize>();
        if gesamt >= ObjectHandle::UNBOUND.0 as usize {
            return Err(PlanningError::TooManyEvents);
        }
        // Lauter geordnete Läufe: die übrigen Kennungen und je Blatt seine fertige Folge. Die stabile Sortierung der
        // Standardbibliothek erkennt sie und mischt nur.
        let mut folge: Vec<(u64, Ort)> = Vec::with_capacity(gesamt);
        folge.extend(
            rest.iter()
                .enumerate()
                .map(|(platz, id)| (kennungskopf(id), Ort::Rest(platz as u32))),
        );
        for (blatt, noten) in blaetter.iter().enumerate() {
            let blatt = blatt as u32;
            folge.extend(
                noten
                    .folge()
                    .iter()
                    .map(|&(kopf, note)| (kopf, Ort::Note { blatt, note })),
            );
        }
        folge.sort_by(|(kopf_a, a), (kopf_b, b)| {
            kopf_a.cmp(kopf_b).then_with(|| {
                kennung_an(&rest, &blaetter, *a).cmp(kennung_an(&rest, &blaetter, *b))
            })
        });
        let mut griffe: Vec<Vec<ObjectHandle>> = blaetter
            .iter()
            .map(|blatt| vec![ObjectHandle::UNBOUND; blatt.len()])
            .collect();
        let mut orte: Vec<Ort> = Vec::with_capacity(folge.len());
        let mut letzte: Option<(u64, Ort)> = None;
        for (kopf, ort) in folge {
            let neu = letzte.is_none_or(|(k, o)| {
                k != kopf || kennung_an(&rest, &blaetter, o) != kennung_an(&rest, &blaetter, ort)
            });
            if neu {
                orte.push(ort);
                letzte = Some((kopf, ort));
            }
            if let Ort::Note { blatt, note } = ort {
                griffe[blatt as usize][note as usize] = ObjectHandle(orte.len() as u32 - 1);
            }
        }

        let mut parameters: Vec<_> = project
            .automation
            .iter()
            .flat_map(|lane| [lane.parameter.clone(), super::bindung::bahnname(lane)])
            .chain(super::kettenfahrt::regler(project).cloned())
            .collect();
        parameters.sort();
        parameters.dedup();
        if parameters.len() > usize::from(u16::MAX) {
            return Err(PlanningError::TooManyEvents);
        }
        let mut spurrang: Vec<(ObjectId, u16)> = Vec::new();
        let besitzer = project
            .global_sequencer
            .iter()
            .map(|g| &g.track_ids)
            .chain(project.decks.iter().map(|d| &d.track_ids));
        for id in besitzer.flatten() {
            if !spurrang.iter().any(|(bekannt, _)| bekannt == id) {
                let rang = u16::try_from(spurrang.len()).unwrap_or(u16::MAX);
                spurrang.push((id.clone(), rang));
            }
        }
        spurrang.sort();
        Ok(Self {
            orte,
            rest,
            blaetter,
            griffe,
            parameters,
            spurrang,
        })
    }

    /// Der Rang einer Spur in der Besitzerliste; eine Spur ohne Besitzer steht hinten.
    fn spurrang(&self, id: &ObjectId) -> u16 {
        self.spurrang
            .binary_search_by(|(kandidat, _)| kandidat.cmp(id))
            .map_or(u16::MAX, |i| self.spurrang[i].1)
    }

    pub fn handle(&self, id: &ObjectId) -> Result<ObjectHandle, PlanningError> {
        self.orte
            .binary_search_by(|ort| kennung_an(&self.rest, &self.blaetter, *ort).cmp(id))
            .map(|index| ObjectHandle(index as u32))
            .map_err(|_| PlanningError::MissingObject(id.0.clone()))
    }

    /// Die Handles aller Noten eines Blatts, in Notenfolge.
    fn blattgriffe(&self, noten: &Noten) -> Option<&[ObjectHandle]> {
        let blatt = self.blaetter.iter().position(|b| b.teilt(noten))?;
        Some(&self.griffe[blatt])
    }

    /// Der Rueckweg von [`Self::handle`]: die stabile Kennung hinter einem Handle
    /// dieses Kompilats.
    ///
    /// Handles sind Plaetze in der sortierten Kennungsliste - eine neue Note
    /// verschiebt also die Handles aller Kennungen hinter ihr. Wer eine klingende
    /// Instanz ueber einen Plantausch hinweg wiederfinden will, geht deshalb ueber die
    /// Kennung: alter Handle -> Kennung -> neuer Handle.
    pub(crate) fn kennung(&self, handle: ObjectHandle) -> Option<&ObjectId> {
        self.orte
            .get(handle.0 as usize)
            .map(|ort| kennung_an(&self.rest, &self.blaetter, *ort))
    }

    /// Der Handle eines Automationsnamens. `pub`, weil `server/ws.rs` beim Aktivieren
    /// einer Zeitlinie genau die Parameter bindet, die das Modell kennt (`linearGain`,
    /// `bassFilter`).
    pub fn parameter_handle(&self, parameter: &str) -> Result<ParameterHandle, PlanningError> {
        self.parameters
            .binary_search_by(|candidate| candidate.as_str().cmp(parameter))
            .map(|index| ParameterHandle(index as u16))
            .map_err(|_| PlanningError::MissingObject(parameter.into()))
    }

    /// Der Rückweg von [`Self::parameter_handle`]: der Name hinter einem Parameterhandle dieses Kompilats. Ein
    /// nahtloser Plantausch vergleicht Bahnen über Spur und Namen, nicht über Handles, die nur in ihrem Kompilat
    /// gelten. Nur auf dem Steuerpfad.
    pub(crate) fn parameter_name(&self, handle: ParameterHandle) -> Option<&str> {
        self.parameters
            .get(usize::from(handle.0))
            .map(String::as_str)
    }
}

/// Der Musterplatz eines Musters: 1 + Platz in `patternIds` seines Besitzers — des globalen Sequenzers oder eines Decks
/// —, wie das Pult zählt; 0 ohne Besitzer, wenn der Besitzer es nicht führt oder der Platz nicht in ein `u16` passt.
/// Fahrten, Punkte seiner Bahnen und sein Musterwechsel tragen ihn (`CallbackEvent::muster`).
fn musterplatz(project: &Project, pattern: &Pattern) -> u16 {
    let Some(owner) = pattern.owner_id.as_ref() else {
        return 0;
    };
    let liste = project
        .global_sequencer
        .as_ref()
        .filter(|g| &g.id == owner)
        .map(|g| &g.state.pattern_ids)
        .or_else(|| {
            project
                .decks
                .iter()
                .find(|d| &d.id == owner)
                .and_then(|d| d.sequencer.as_ref())
                .map(|s| &s.pattern_ids)
        });
    liste
        .and_then(|ids| ids.iter().position(|id| id == &pattern.id))
        .and_then(|i| u16::try_from(i + 1).ok())
        .unwrap_or(0)
}

/// Zeitplan und Callback tragen anschliessend nur den `source`-Handle.
#[derive(Debug, Clone, PartialEq)]
pub struct ResourceWindowRequest {
    pub deck_address: u8,
    pub clip: ObjectHandle,
    pub source: ObjectHandle,
    pub source_start: SourceTime,
    pub source_end: SourceTime,
    pub source_format_known: bool,
    /// Die Instanz des `ClipStart` (ohne Schleifendurchlauf) und die Frames von
    /// `ClipStart` und `ClipStop` auf der Zeitlinie: Daran findet der Steuerpfad Hülle
    /// und Warp-Einstieg desselben Clips im Bounce.
    pub occurrence: u32,
    pub start_frame: u64,
    pub end_frame: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord)]
pub(super) struct StaticIdentity {
    pub container: ObjectHandle,
    pub event: ObjectHandle,
    pub occurrence: u32,
    pub sub_index: u16,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct EventTemplate {
    pub identity: StaticIdentity,
    pub target: ObjectHandle,
    pub kind: CallbackEventKind,
    pub data: CallbackData,
    /// Der Musterplatz des Fensters: ab 1 bei Fahrten, Punkten einer Musterbahn und Musterwechseln eines Musters mit
    /// Besitzer, sonst 0. Nicht Teil der Identität und der Ordnung.
    pub muster: u16,
    /// Anschlag und Ende einer Note mit Chance oder Runde: Der Planer fragt den Wurf in jedem Durchlauf neu. Nur in
    /// einem Plan mit Schleife; überall sonst ist beim Übersetzen entschieden, was klingt.
    pub wurf: Option<Wurf>,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct UnframedEvent {
    pub at: MusicalTime,
    /// Das Ende einer Strecke, sonst gleich `at`. Daraus rechnet
    /// [`TimelinePlan::reindex`] die Dauer in Frames, an derselben Tempouhr wie den
    /// Anfang.
    pub ende: MusicalTime,
    pub order: u8,
    /// Rang der Spur bei Noten ([`IdRegistry::spurrang`]), sonst 0; ordnet gleichzeitige
    /// Ereignisse gleicher Ordnung vor der Kennung.
    pub rang: u16,
    /// Schlag eines Flams: sein Abstand hängt an Millisekunden, also erst an der Tempouhr. `ende` ist dann das Notenende.
    pub flam: Option<Flamschlag>,
    pub template: EventTemplate,
}

/// Der `schlag`-te von `schlaege` Schlägen, je `ms` nach dem vorigen.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Flamschlag {
    schlag: u8,
    schlaege: u8,
    ms: u8,
}

impl Flamschlag {
    /// Frames hinter dem Notenanfang. In einer Note, die kürzer ist als der Flam, rücken die Schläge gleichmäßig
    /// zusammen: Der letzte bleibt vor dem Notenende, sonst hinge er.
    fn frames(self, note_frames: u64, sample_rate: u32) -> u64 {
        let abstand = u64::from(self.ms) * u64::from(sample_rate) / 1000;
        let platz = note_frames.saturating_sub(1) / u64::from(self.schlaege.max(2) - 1);
        u64::from(self.schlag) * abstand.min(platz)
    }

    /// Derselbe Abstand in musikalischer Zeit, für die Pausen der Kette: `note` ist die Länge der Note, `je_ms`
    /// sind die Subticks einer Millisekunde.
    pub(super) fn subticks(self, note: i128, je_ms: f64) -> i128 {
        let abstand = (f64::from(self.ms) * je_ms).round() as i128;
        let platz = note / i128::from(self.schlaege.max(2) - 1);
        i128::from(self.schlag) * abstand.min(platz)
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct IndexedEvent {
    pub frame: u64,
    pub order: u8,
    pub rang: u16,
    pub template: EventTemplate,
}

/// Die Ordnung des Plans in musikalischer Zeit.
fn planfolge(event: &UnframedEvent) -> (MusicalTime, u8, u16, StaticIdentity) {
    (
        event.at,
        event.order,
        sortierrang(event.rang),
        event.template.identity,
    )
}

/// Der Rang im Sortierschlüssel.
fn sortierrang(rang: u16) -> u16 {
    #[cfg(test)]
    if crate::ressourcen::mutanten::aktiv("ohne_spurrang") {
        return 0;
    }
    rang
}

/// Der Startzustand einer Zeitlinie - alles, was nicht aus den Ereignissen
/// folgt.
///
/// Ein Wertepaket und keine sieben einzelnen Parameter: Sie sind
/// gleichartig, stehen an jeder Aufrufstelle in derselben Reihenfolge, und
/// genau so etwas laesst sich vertauschen, ohne dass der Uebersetzer etwas
/// merkt (dieselbe Begruendung wie bei `schnittRendern` in `server/ws.rs`).
#[derive(Debug, Clone, Copy)]
pub(super) struct Startzustand {
    pub deck_address: u8,
    pub owner: TransportOwner,
    pub initial_playing: bool,
    pub initial_position: MusicalTime,
    pub default_loop: Option<MusicalRange>,
}

#[derive(Debug, Clone)]
pub struct TimelinePlan {
    pub deck_address: u8,
    pub owner: TransportOwner,
    pub initial_playing: bool,
    pub initial_position: MusicalTime,
    pub default_loop: Option<MusicalRange>,
    pub(super) clock: TempoIndex,
    pub(super) unframed: Vec<UnframedEvent>,
    pub(super) events: Vec<IndexedEvent>,
}

impl TimelinePlan {
    fn new(
        start: Startzustand,
        tempo: &TempoMap,
        sample_rate: u32,
        mut unframed: Vec<UnframedEvent>,
    ) -> Result<Self, PlanningError> {
        unframed.sort_by_key(planfolge);
        let clock = TempoIndex::new(tempo, sample_rate)?;
        let mut result = Self {
            deck_address: start.deck_address,
            owner: start.owner,
            initial_playing: start.initial_playing,
            initial_position: start.initial_position,
            default_loop: start.default_loop,
            clock,
            unframed,
            events: Vec::new(),
        };
        result.reindex()?;
        Ok(result)
    }

    pub fn event_count(&self) -> usize {
        self.events.len()
    }

    pub fn frame_at(&self, position: MusicalTime) -> Result<u64, PlanningError> {
        self.clock.frame_at(position)
    }

    fn reindex(&mut self) -> Result<(), PlanningError> {
        let mut indexed = Vec::with_capacity(self.unframed.len());
        for event in &self.unframed {
            let mut frame = self.clock.frame_at(event.at)?;
            if let Some(flam) = event.flam {
                let ende = self.clock.frame_at(event.ende)?;
                frame += flam.frames(ende.saturating_sub(frame), self.clock.sample_rate());
            }
            let mut template = event.template;
            // Eine Strecke bekommt ihre Dauer an derselben Uhr: Ende minus Anfang in Frames.
            // Länger als u32 (rund 24 h bei 48 kHz) wird gekappt.
            if let CallbackData::Fahrt { kurve, frames, .. } = &mut template.data
                && *kurve != FAHRT_FREI
                && event.ende > event.at
            {
                let ende = self.clock.frame_at(event.ende)?;
                *frames = u32::try_from(ende.saturating_sub(frame)).unwrap_or(u32::MAX);
            }
            indexed.push(IndexedEvent {
                frame,
                order: event.order,
                rang: event.rang,
                template,
            });
        }
        indexed.sort_by_key(|event| {
            (
                event.frame,
                event.order,
                sortierrang(event.rang),
                event.template.identity,
            )
        });
        self.events = indexed;
        Ok(())
    }
}

#[derive(Debug, Clone)]
pub struct ProjectPlan {
    pub project_id: ObjectId,
    pub project_revision: u64,
    pub registry: IdRegistry,
    pub decks: Vec<TimelinePlan>,
    pub global_sequencer: Option<TimelinePlan>,
    pub global_arrangement: TimelinePlan,
    pub resource_windows: Vec<ResourceWindowRequest>,
    pub notices: Vec<String>,
}

pub fn compile_project(project: &Project, sample_rate: u32) -> Result<ProjectPlan, PlanningError> {
    project.validate().map_err(PlanningError::InvalidProject)?;
    let registry = IdRegistry::from_project(project)?;
    let mut resources = Vec::new();
    let mut notices = Vec::new();
    let mut decks = Vec::with_capacity(project.decks.len());

    for deck in &project.decks {
        let plan = match deck.transport.owner {
            TransportOwner::Live => compile_live_deck(project, deck, &registry, sample_rate)?,
            TransportOwner::Arrangement => compile_arrangement(
                project,
                Some(deck),
                &registry,
                sample_rate,
                &mut resources,
                &mut notices,
            )?,
        };
        decks.push(plan);
    }

    let global_sequencer = project
        .global_sequencer
        .as_ref()
        .map(|global| {
            compile_live_state(
                project,
                &global.id,
                GLOBAL_ADDRESS,
                &global.state,
                MusicalTime::ZERO,
                &registry,
                sample_rate,
            )
        })
        .transpose()?;
    let global_arrangement = compile_arrangement(
        project,
        None,
        &registry,
        sample_rate,
        &mut resources,
        &mut notices,
    )?;

    Ok(ProjectPlan {
        project_id: project.id.clone(),
        project_revision: project.edit_revision,
        registry,
        decks,
        global_sequencer,
        global_arrangement,
        resource_windows: resources,
        notices,
    })
}

/// Ein einzelnes explizites Muster mit realen Instrumentspuren. Kein Deckindex-Fallback.
#[derive(Debug)]
pub(crate) struct PatternPreviewPlan {
    pub timeline: TimelinePlan,
    pub registry: IdRegistry,
    pub tracks: Vec<Track>,
    pub automation: Vec<AutomationLane>,
    #[cfg(test)]
    pub range: MusicalRange,
    pub frames: u64,
    pub vorlauf_frames: u64,
    /// Die Datei schließt in sich: Der Vorlauf ist die Fassung davor, ihr Ausklang liegt darum schon am Anfang, und
    /// hinter dem letzten Frame kommt keiner mehr.
    pub nahtlos: bool,
    pub sample_rate: u32,
    /// Tempo am tatsächlichen Ursprung; Wechsel sind relative PCM-Frames ab dort.
    pub tempo_bpm: f64,
    pub tempo_verlauf: Vec<(u64, f64)>,
    pub gain_db: f64,
    pub mix_noten: Vec<PatternNotenMix>,
    pub bus_adressen: Vec<InstrumentBusAdresse>,
    pub arrangement_automation: Vec<ArrangementAutomation>,
    /// Die Beatgeräte des Projekts: Der Offline-Zwilling liest daraus Gerät und Spursaat
    /// jeder Gerätespur, über denselben Kern wie das Klangladen
    /// (`projekt::geraete::spurklang`). `None`: Das Projekt kennt kein Gerät.
    pub geraete: Option<crate::projekt::geraete::Beatgeraete>,
    pub busse: Option<crate::projekt::seqmix::Busse>,
    /// Klang je Muster für die Spuren dieses Plans (`tracks`, nach Kennung): die Tafel ohne Pegel und je Platz
    /// und Stimme der Pegel für den kanonischen Kanal. `None` ohne `extensions.musterKlang` und im Arrangement (dort
    /// klingt der Grundklang).
    pub muster_klang: Option<crate::projekt::geraete::musterklang::RenderKlang>,
}

/// Das Klang-Ereignis am Anfang eines Musterfensters, nur wenn `plaetze` (die
/// Musterliste des globalen Sequenzers bei eigenem Klang je Muster) das Muster kennt.
fn klang_am_fenster(
    events: &mut Vec<UnframedEvent>,
    plaetze: Option<&[ObjectId]>,
    at: MusicalTime,
    owner: ObjectHandle,
    pattern_id: &ObjectId,
    pattern_handle: ObjectHandle,
    occurrence: u32,
) {
    let Some(platz) =
        plaetze.and_then(|p| crate::projekt::geraete::musterklang::platz_von(p, pattern_id))
    else {
        return;
    };
    push(
        events,
        at,
        ORDER_KLANG,
        StaticIdentity {
            container: owner,
            event: pattern_handle,
            occurrence,
            sub_index: 0,
        },
        owner,
        CallbackEventKind::PatternSwitch,
        CallbackData::Klang { platz },
    );
}

/// Der Klang je Muster eines Offline-Plans, als Absage mit Satz, wenn der Teilbaum nicht lesbar ist.
fn render_klang(
    project: &Project,
    tracks: &[Track],
) -> Result<Option<crate::projekt::geraete::musterklang::RenderKlang>, PlanningError> {
    crate::projekt::geraete::musterklang::render_klang(project, tracks)
        .map_err(PlanningError::InvalidProject)
}

/// Die Beatgeräte des Projekts für den Plan. Ein unlesbarer Teilbaum ist eine Absage mit
/// Satz, wie beim Klangladen: Still mit Vorgaben rechnen wäre eine Lüge über den Klang.
fn beatgeraete(
    project: &Project,
) -> Result<Option<crate::projekt::geraete::Beatgeraete>, PlanningError> {
    crate::projekt::geraete::lesen(project).map_err(PlanningError::InvalidProject)
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) struct InstrumentBusAdresse {
    pub track: ObjectId,
    pub pfad: Vec<crate::projekt::navigation::Instanzschritt>,
}
#[derive(Debug, Clone)]
pub(crate) struct ArrangementPunkt {
    pub at: MusicalTime,
    pub wert: f64,
    pub kurve: crate::projekt::automation::Kurve,
}
#[derive(Debug, Clone)]
pub(crate) struct ArrangementAutomation {
    pub track: ObjectId,
    pub effect_id: Option<ObjectId>,
    pub rhythmisch: bool,
    pub pfad: Vec<crate::projekt::navigation::Instanzschritt>,
    pub parameter: String,
    pub anfang: MusicalTime,
    pub ende: MusicalTime,
    pub punkte: Vec<ArrangementPunkt>,
}
#[derive(Debug, Clone, Copy)]
pub(crate) struct PatternHuelle {
    pub start_frame: i64,
    pub frames: u64,
    pub ein: crate::schnitt::Kante,
    pub aus: crate::schnitt::Kante,
}
#[derive(Debug, Clone)]
pub(crate) struct PatternNotenMix {
    pub identity: super::ereignis::EventIdentity,
    pub gain: f32,
    pub bus: usize,
    pub huellen: Vec<PatternHuelle>,
}
fn pattern_huelle(
    clock: &TempoIndex,
    rate: u32,
    clip: &Clip,
    roh_start: MusicalTime,
    duration: MusicalTime,
) -> Result<PatternHuelle, PlanningError> {
    let start = clock.frame_im_kontext(roh_start)?;
    let end = clock.frame_im_kontext(add(roh_start, duration)?)?;
    let floor = (f64::from(rate) * clip.fades.minimum_ms / 1000.0).round() as u64;
    let curve = |name: &str| match name {
        "equalPower" => crate::schnitt::Kurve::EqualPower,
        "sKurve" => crate::schnitt::Kurve::SKurve,
        _ => crate::schnitt::Kurve::Linear,
    };
    let n_in = clock
        .frame_im_kontext(add(roh_start, min_time(clip.fades.fade_in, duration))?)?
        .saturating_sub(start) as u64;
    let n_in = n_in.max(floor);
    let n_out = end.saturating_sub(clock.frame_im_kontext(sub(
        add(roh_start, duration)?,
        min_time(clip.fades.fade_out, duration),
    )?)?) as u64;
    let n_out = n_out.max(floor);
    let length = end.saturating_sub(start) as u64;
    let total = n_in.saturating_add(n_out);
    let bound = |n: u64| {
        if total > length {
            ((u128::from(n) * u128::from(length)) / u128::from(total)) as u64
        } else {
            n
        }
    };
    Ok(PatternHuelle {
        start_frame: start,
        frames: length,
        ein: crate::schnitt::Kante {
            art: curve(&clip.fades.in_curve),
            n: bound(n_in) as usize,
        },
        aus: crate::schnitt::Kante {
            art: curve(&clip.fades.out_curve),
            n: bound(n_out) as usize,
        },
    })
}

/// Bereich ist bei Quellen lokale Musterzeit, bei Instanzen globale Projektzeit.
/// Instanzoffset, Loopphase, Gruppenfenster und Projekt-Tempo bleiben produktiv identisch.
pub(crate) fn compile_pattern_preview(
    project: &Project,
    ziel: &crate::projekt::noten::Notenziel,
    bereich: Option<MusicalRange>,
    sample_rate: u32,
) -> Result<PatternPreviewPlan, PlanningError> {
    project.validate().map_err(PlanningError::InvalidProject)?;
    let pattern = pattern(project, &ziel.muster)?;
    let registry = IdRegistry::from_project(project)?;
    let mut events = Vec::new();
    let tempo;
    let fenster;
    let auswahl;
    let gain_db;
    if let Some(instanz) = &ziel.instanz {
        let sicht = crate::projekt::navigation::ebene(project, &instanz.pfad)
            .map_err(PlanningError::InvalidProject)?;
        let clip = sicht.clips.iter().find(|c| c.clip.id == instanz.clip && matches!(&c.clip.content, ClipContent::Pattern {pattern_id,..} if pattern_id == &ziel.muster)).ok_or_else(|| PlanningError::InvalidProject("Muster und Clip gehören nicht zur gewählten Instanz".into()))?;
        let sichtbar = clip.globales_fenster.as_ref().ok_or_else(|| {
            PlanningError::InvalidProject(
                "Diese Clipinstanz hat keinen sichtbaren Vorhörbereich".into(),
            )
        })?;
        auswahl = MusicalRange::new(sichtbar.start, sichtbar.ende)?;
        let original = project
            .clips
            .iter()
            .find(|c| c.id == clip.clip.id)
            .ok_or_else(|| PlanningError::MissingObject(clip.clip.id.0.clone()))?;
        let pattern_sektionen = bereite_patternsektionen(project)?;
        let (head, section_duration) = pattern_sektion(project, &pattern_sektionen, original);
        let section_start = add(head.start, sicht.global_versatz)?;
        let section_end = add(section_start, section_duration)?;
        let (von, bis) =
            sicht
                .globales_fenster
                .as_ref()
                .map_or((section_start, section_end), |f| {
                    (
                        max_time(section_start, f.start),
                        min_time(section_end, f.ende),
                    )
                });
        fenster = MusicalRange::new(von, bis)?;
        tempo = project.tempo.clone();
        let mut summe = clip.clip.gain_db;
        for schritt in &instanz.pfad {
            let gruppe = project
                .clips
                .iter()
                .find(|c| c.id == schritt.clip)
                .ok_or_else(|| PlanningError::MissingObject(schritt.clip.0.clone()))?;
            summe += gruppe.gain_db;
        }
        gain_db = summe;
        let spur = track(project, &clip.clip.track_id)?;
        let mut entfaltung = Entfaltung {
            project,
            registry: &registry,
            address: GLOBAL_ADDRESS,
            mode: SourceMode::Sequencer,
            clock: TempoIndex::new(&tempo, sample_rate)?,
            instanzen: 0,
            pattern_sektionen,
            mix_noten: None,
            bus_adressen: Vec::new(),
            arrangement_automation: Vec::new(),
            rhythmus_punkte: 0,
            sample_rate,
        };
        if spur.enabled {
            entfalte_clip(
                &mut entfaltung,
                head,
                spur,
                Einbettung {
                    verschiebung: sicht.global_versatz,
                    fenster: Some((fenster.start, fenster.end)),
                    tiefe: instanz.pfad.len() as u32,
                    pfad: Vec::new(),
                },
                &mut events,
                &mut Vec::new(),
                &mut Vec::new(),
            )?;
        }
    } else {
        fenster = MusicalRange::new(MusicalTime::ZERO, pattern.length)?;
        auswahl = fenster;
        // Klang je Muster: Das Vorhören eines Musters klingt mit seinem Satz.
        if let Some(global) = project.global_sequencer.as_ref() {
            klang_am_fenster(
                &mut events,
                crate::projekt::geraete::musterklang::klangplaetze(project, &global.id),
                MusicalTime::ZERO,
                registry.handle(&global.id)?,
                &pattern.id,
                registry.handle(&pattern.id)?,
                0,
            );
        }
        let bpm = pattern
            .owner_id
            .as_ref()
            .and_then(|id| {
                project
                    .decks
                    .iter()
                    .find(|d| &d.id == id)
                    .and_then(|d| d.sequencer.as_ref())
                    .or_else(|| {
                        project
                            .global_sequencer
                            .as_ref()
                            .filter(|g| &g.id == id)
                            .map(|g| &g.state)
                    })
            })
            .map(|state| mustertempo::von(state, pattern))
            .unwrap_or_else(|| project.tempo.0.first().map_or(120.0, |p| p.bpm));
        tempo = TempoMap::constant(bpm);
        gain_db = 0.0;
        append_pattern_window(
            project,
            &registry,
            pattern,
            registry.handle(&pattern.id)?,
            MusicalTime::ZERO,
            pattern.length,
            MusicalTime::ZERO,
            (fenster.start, fenster.end),
            0,
            &mut events,
        )?;
        // Ein Durchgang für sich ist die erste Runde.
        entscheiden(&mut events, 0, 0);
    }
    let range = bereich.unwrap_or(auswahl);
    if range.start < auswahl.start || range.end > auswahl.end || range.end <= range.start {
        return Err(PlanningError::InvalidTime(
            "Vorhörbereich liegt außerhalb der ausgewählten Quelle oder Instanz".into(),
        ));
    }
    let mut tracks = Vec::new();
    for note in &pattern.notes {
        if tracks.iter().any(|t: &Track| t.id == note.track_id) {
            continue;
        }
        let t = track(project, &note.track_id)?;
        if !matches!(t.content, TrackContent::Instrument { .. }) {
            return Err(PlanningError::InvalidProject(format!(
                "Notenspur {} ist kein Instrument",
                t.name
            )));
        }
        tracks.push(t.clone());
    }
    // Stimmen werden stabil aus tatsächlichen Track-IDs gebunden, nie aus der Position im Projekt.
    tracks.sort_by(|a, b| a.id.cmp(&b.id));
    let automation = pattern
        .automation_ids
        .iter()
        .map(|id| automation(project, id).cloned())
        .collect::<Result<Vec<_>, _>>()?;
    // Ausklangereignisse am Bereichsende bleiben; neue Anschläge danach nicht.
    for event in &mut events {
        if matches!(
            event.template.kind,
            CallbackEventKind::NoteOff | CallbackEventKind::TriggerOff
        ) && event.at > range.end
        {
            event.at = range.end;
        }
    }
    events.retain(|event| {
        event.at < range.end
            || (event.at == range.end
                && matches!(
                    event.template.kind,
                    CallbackEventKind::NoteOff
                        | CallbackEventKind::TriggerOff
                        | CallbackEventKind::ClipStop
                ))
    });
    let mut timeline = TimelinePlan::new(
        Startzustand {
            deck_address: GLOBAL_ADDRESS,
            owner: TransportOwner::Arrangement,
            initial_playing: true,
            initial_position: fenster.start,
            default_loop: None,
        },
        &tempo,
        sample_rate,
        events,
    )?;
    let start_frame = timeline.frame_at(range.start)?;
    let vorlauf_frames = start_frame
        .checked_sub(timeline.frame_at(fenster.start)?)
        .ok_or(PlanningError::FrameOverflow)?;
    let frames = timeline
        .frame_at(range.end)?
        .checked_sub(start_frame)
        .filter(|n| *n > 0)
        .ok_or(PlanningError::FrameOverflow)?;
    let origin_frame = timeline.frame_at(fenster.start)?;
    let tempo_bpm = tempo
        .0
        .iter()
        .rev()
        .find(|p| p.at <= fenster.start)
        .map_or(120.0, |p| p.bpm);
    let tempo_verlauf = tempo
        .0
        .iter()
        .filter(|p| p.at > fenster.start && p.at <= range.end)
        .map(|p| {
            Ok((
                timeline
                    .frame_at(p.at)?
                    .checked_sub(origin_frame)
                    .ok_or(PlanningError::FrameOverflow)?,
                p.bpm,
            ))
        })
        .collect::<Result<Vec<_>, PlanningError>>()?;
    // Ein begrenzter Bereich endet musikalisch exakt; keine versteckte Loop über das Fenster.
    timeline.default_loop = None;
    let muster_klang = if ziel.instanz.is_none() {
        render_klang(project, &tracks)?
    } else {
        None
    };
    Ok(PatternPreviewPlan {
        timeline,
        registry,
        tracks,
        automation,
        #[cfg(test)]
        range,
        frames,
        vorlauf_frames,
        nahtlos: false,
        sample_rate,
        tempo_bpm,
        tempo_verlauf,
        gain_db,
        mix_noten: Vec::new(),
        bus_adressen: Vec::new(),
        arrangement_automation: Vec::new(),
        geraete: beatgeraete(project)?,
        // Vorhören eines Musters (auch Freeze und Vorschau) bleibt vor den Bussen des Sequenzers.
        busse: None,
        muster_klang,
    })
}

/// Ein Takt des Sequenzers: vier Viertel. Das Raster hat sechzehn Sechzehntel je
/// Takt, die Piano Roll und der MCP-Adapter zählen ebenso (`TICKS_JE_TAKT` = 3840).
/// Die Taktarten des Projekts (`meters`) liest die Planung nicht.
pub(super) const TAKT_TICKS: i64 = 4 * PPQ as i64;

/// Wie lang ein Sequenzer-Render wird — eine von zwei Grössen, nie beide vermischt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Renderlaenge {
    /// So oft läuft die ganze Folge: die Kette, wenn sie an ist, sonst das
    /// spielende Muster.
    Durchlaeufe(u32),
    /// So viele musikalische Takte zu vier Vierteln, ab Takt 1. Die Folge
    /// läuft dafür weiter und endet genau am Taktende, auch mitten in einem
    /// Muster.
    Takte(u32),
}

/// Das Mass der Folge eines Sequenzers — gelesen, bevor etwas übersetzt wird.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct Sequenzmass {
    /// Die Länge eines Durchlaufs: die Kettenglieder mal ihren
    /// Wiederholungen, sonst die Länge des spielenden Musters.
    pub durchlauf: MusicalTime,
    /// Das Tempo der Folge — das einzige, in dem gerendert wird ([`folgentempo`]).
    pub tempo_bpm: f64,
    /// Ob die Kette gerechnet wird (an und nicht leer).
    pub kette: bool,
}

impl Sequenzmass {
    /// Wie viele Takte ein Durchlauf hat — gebrochen, wenn die Folge nicht im
    /// Takt aufgeht.
    pub(crate) fn takte_je_durchlauf(&self) -> f64 {
        self.durchlauf.quarters() / 4.0
    }

    /// Ob `takte` Takte genau `durchlaeufe` Durchläufe sind — in Subticks
    /// verglichen, nicht in gerundeten Kommazahlen.
    pub(crate) fn deckt_sich(&self, takte: u32, durchlaeufe: u32) -> bool {
        let takt = units(MusicalTime::ticks(TAKT_TICKS)).checked_mul(i128::from(takte));
        let folge = units(self.durchlauf).checked_mul(i128::from(durchlaeufe));
        takt.is_some() && takt == folge
    }
}

/// Besitzer und Stand des Sequenzers an einer Adresse — global (`None`) oder
/// ein Deck; keine Projektion auf einen zweiten, erfundenen Besitzer.
fn sequenzer_an(
    project: &Project,
    deck: Option<u8>,
) -> Result<(&ObjectId, &SequencerState), PlanningError> {
    match deck {
        None => project.global_sequencer.as_ref().map(|s| (&s.id, &s.state)),
        Some(address) => project
            .decks
            .iter()
            .find(|d| d.address == address)
            .and_then(|d| d.sequencer.as_ref().map(|s| (&d.id, s))),
    }
    .ok_or_else(|| {
        PlanningError::InvalidProject("Das Projekt hat an dieser Adresse keinen Sequenzer".into())
    })
}

/// Ein Glied der Folge, die ein Sequenzer spielt.
struct Glied<'a> {
    muster: &'a Pattern,
    repeats: u32,
    /// Wo einzelne Spuren schweigen. Leer, wenn die Kette aus ist: Pausen gehören ihr, nicht dem Muster.
    pausen: &'a [ChainPause],
    /// Die Fahrten dieses Teils, aus demselben Grund leer.
    linien: &'a [ChainSweep],
}

/// Die Folge eines Durchlaufs, für den Live-Plan und jeden Render: die Kette, wenn sie an ist, sonst das spielende
/// Muster einmal.
fn folge_von<'a>(
    project: &'a Project,
    state: &'a SequencerState,
) -> Result<Vec<Glied<'a>>, PlanningError> {
    if state.chain_enabled && !state.chain.is_empty() {
        state
            .chain
            .iter()
            .map(|part| {
                Ok(Glied {
                    muster: pattern(project, &part.pattern_id)?,
                    repeats: part.repeats,
                    pausen: &part.pauses,
                    linien: &part.sweeps,
                })
            })
            .collect::<Result<_, PlanningError>>()
    } else {
        Ok(vec![Glied {
            muster: pattern(project, &state.playing_pattern_id)?,
            repeats: 1,
            pausen: &[],
            linien: &[],
        }])
    }
}

/// Das Tempo dieser Folge, für den Live-Plan und jeden Render: das eigene ihrer Muster, sonst das Grundtempo des
/// Sequenzers.
fn folgentempo(project: &Project, state: &SequencerState) -> Result<f64, PlanningError> {
    mustertempo::folge(project, state).map_err(PlanningError::InvalidProject)
}

/// Die Länge eines Durchlaufs, in Subticks summiert.
fn durchlauf_laenge(folge: &[Glied]) -> Result<MusicalTime, PlanningError> {
    let mut summe: i128 = 0;
    for glied in folge {
        summe = units(glied.muster.length)
            .checked_mul(i128::from(glied.repeats))
            .and_then(|n| n.checked_add(summe))
            .ok_or(PlanningError::FrameOverflow)?;
    }
    from_units(summe)
}

/// Das Mass der Folge an einer Adresse: wie lang ein Durchlauf ist, in welchem
/// Tempo, ob mit Kette.
pub(crate) fn sequenz_mass(
    project: &Project,
    deck: Option<u8>,
) -> Result<Sequenzmass, PlanningError> {
    let (_, state) = sequenzer_an(project, deck)?;
    let folge = folge_von(project, state)?;
    Ok(Sequenzmass {
        durchlauf: durchlauf_laenge(&folge)?,
        tempo_bpm: folgentempo(project, state)?,
        kette: state.chain_enabled && !state.chain.is_empty(),
    })
}

/// Wo ein Render dieser Länge endet, ab Takt 1 gezählt.
pub(crate) fn sequenz_ende(
    mass: &Sequenzmass,
    laenge: Renderlaenge,
) -> Result<MusicalTime, PlanningError> {
    let takt = units(MusicalTime::ticks(TAKT_TICKS));
    let einheiten = match laenge {
        Renderlaenge::Durchlaeufe(n) => units(mass.durchlauf).checked_mul(i128::from(n)),
        Renderlaenge::Takte(t) => takt.checked_mul(i128::from(t)),
    }
    .ok_or(PlanningError::FrameOverflow)?;
    from_units(einheiten)
}

/// Wie viele Frames ein Render bis `ende` trägt, ohne Ausklang — mit derselben
/// Uhr, die [`compile_sequencer_render_laenge`] baut (konstantes Tempo der
/// Folge). So steht die Länge fest, bevor ein Ereignis entsteht.
pub(crate) fn sequenz_frames(
    mass: &Sequenzmass,
    ende: MusicalTime,
    sample_rate: u32,
) -> Result<u64, PlanningError> {
    let uhr = TempoIndex::new(&TempoMap::constant(mass.tempo_bpm), sample_rate)?;
    uhr.frame_at(ende)?
        .checked_sub(uhr.frame_at(MusicalTime::ZERO)?)
        .ok_or(PlanningError::FrameOverflow)
}

/// Der globale Sequenzer eines Projekts, `umlaeufe` ganze Durchläufe.
#[cfg(test)]
pub(crate) fn compile_sequencer_render(
    project: &Project,
    umlaeufe: u32,
    sample_rate: u32,
) -> Result<PatternPreviewPlan, PlanningError> {
    compile_sequencer_render_at(project, None, umlaeufe, sample_rate)
}

/// Derselbe Plan für eine explizite Deckadresse, `umlaeufe` ganze Durchläufe — wie
/// oben die Kurzform der Proben.
#[cfg(test)]
pub(crate) fn compile_sequencer_render_at(
    project: &Project,
    deck: Option<u8>,
    umlaeufe: u32,
    sample_rate: u32,
) -> Result<PatternPreviewPlan, PlanningError> {
    compile_sequencer_render_laenge(
        project,
        deck,
        Renderlaenge::Durchlaeufe(umlaeufe),
        sample_rate,
    )
}

/// Der Sequenzer an einer Adresse — global oder ein Deck — als endliche Zeitlinie zum Offline-Rechnen.
///
/// Dieselbe Folge wie [`compile_live_state`] — die Kette, wenn sie an ist, sonst das spielende Muster — und
/// dieselben Notenereignisse aus [`append_pattern_window`], nur hintereinander statt in einer Schleife. Der
/// Echtzeitweg wiederholt seine Zeitlinie über `default_loop`; ein Render braucht ein Ende, hinter dem der Ausklang
/// liegt.
pub(crate) fn compile_sequencer_render_laenge(
    project: &Project,
    deck: Option<u8>,
    laenge: Renderlaenge,
    sample_rate: u32,
) -> Result<PatternPreviewPlan, PlanningError> {
    compile_sequencer_render_mit(project, deck, laenge, false, sample_rate)
}

/// Dieselbe Folge als Datei, die in sich schließt: `durchlaeufe` ganze Durchläufe, und davor dieselbe Fassung so oft,
/// dass der längste Ausklang hineinpasst. Gerechnet wird alles, geschrieben nur die letzte. Weil jede Fassung Ton für
/// Ton gleich ist, auch bei Noten mit Chance oder Runde, trägt der Anfang der Datei genau den Ausklang ihres Endes.
pub(crate) fn compile_sequencer_render_nahtlos(
    project: &Project,
    deck: Option<u8>,
    durchlaeufe: u32,
    sample_rate: u32,
) -> Result<PatternPreviewPlan, PlanningError> {
    compile_sequencer_render_mit(
        project,
        deck,
        Renderlaenge::Durchlaeufe(durchlaeufe),
        true,
        sample_rate,
    )
}

/// Wie viele Durchläufe vor einer nahtlosen Datei gerechnet werden: ganze Fassungen zu `fassung` Durchläufen, zusammen
/// mindestens so lang wie der längste Ausklang eines Exports. Ganze Fassungen, weil die Datei sonst mitten in einer
/// Figur über mehrere Runden begänne.
fn naht_vorlauf(mass: &Sequenzmass, fassung: u32) -> Result<u32, PlanningError> {
    let fassung_s = mass.durchlauf.quarters() * f64::from(fassung) * 60.0 / mass.tempo_bpm;
    let fassungen = (crate::schnitt::FAHNE_MAX_S / fassung_s).ceil().max(1.0);
    if !fassungen.is_finite() || fassungen >= f64::from(u32::MAX) {
        return Err(PlanningError::TooManyEvents);
    }
    fassung
        .checked_mul(fassungen as u32)
        .ok_or(PlanningError::TooManyEvents)
}

fn compile_sequencer_render_mit(
    project: &Project,
    deck: Option<u8>,
    laenge: Renderlaenge,
    nahtlos: bool,
    sample_rate: u32,
) -> Result<PatternPreviewPlan, PlanningError> {
    project.validate().map_err(PlanningError::InvalidProject)?;
    let (owner_id, state) = sequenzer_an(project, deck)?;
    if matches!(
        laenge,
        Renderlaenge::Durchlaeufe(0) | Renderlaenge::Takte(0)
    ) {
        return Err(PlanningError::InvalidTime(
            "Ein Render braucht mindestens einen Durchlauf oder einen Takt".into(),
        ));
    }
    let folge = folge_von(project, state)?;
    let mass = Sequenzmass {
        durchlauf: durchlauf_laenge(&folge)?,
        tempo_bpm: folgentempo(project, state)?,
        kette: state.chain_enabled && !state.chain.is_empty(),
    };
    if mass.durchlauf <= MusicalTime::ZERO {
        return Err(PlanningError::InvalidTime(
            "Die Folge des Sequenzers hat keine Länge".into(),
        ));
    }
    // Eine nahtlose Datei beginnt hinter ihrem Vorlauf; sonst ist `beginn` null und alles wie immer.
    let fassung = match laenge {
        Renderlaenge::Durchlaeufe(n) if nahtlos => n,
        _ => 0,
    };
    let vorlauf = if fassung > 0 {
        naht_vorlauf(&mass, fassung)?
    } else {
        0
    };
    let beginn = sequenz_ende(&mass, Renderlaenge::Durchlaeufe(vorlauf))?;
    let ende = add(beginn, sequenz_ende(&mass, laenge)?)?;
    let registry = IdRegistry::from_project(project)?;
    let owner = registry.handle(owner_id)?;
    // Klang je Muster: dasselbe Ereignis am Fensteranfang wie live (`compile_live_state`).
    let klangplaetze = crate::projekt::geraete::musterklang::klangplaetze(project, owner_id);
    // Je Glied einmal aufgelöst, auch wenn der Render mehrere Durchläufe lang ist.
    let pausen: Vec<Option<Gliedpausen>> = folge
        .iter()
        .map(|glied| Gliedpausen::neu(glied.pausen, &registry, mass.tempo_bpm))
        .collect();
    let linien = folge
        .iter()
        .map(|glied| Gliedlinien::neu(glied.linien, owner_id, &glied.muster.id, &registry))
        .collect::<Result<Vec<_>, _>>()?;
    let mut events = Vec::new();
    let mut base = MusicalTime::ZERO;
    let mut occurrence = 0u32;
    let frische_runden = || Rundenzaehler::neu(folge.iter().map(|g| (&g.muster.id, g.repeats)));
    let mut runden = frische_runden();
    let mut durchlauf = 0u32;
    // Durchlauf um Durchlauf, bis das Ende erreicht ist. Jeder Durchlauf rückt
    // um seine Länge vor, und die ist grösser als null: Die Schleife endet.
    'folge: while base < ende {
        // Jede Fassung einer nahtlosen Datei beginnt bei Runde eins: Der Vorlauf ist Ton für Ton dieselbe.
        if fassung > 0 && durchlauf.is_multiple_of(fassung) {
            runden = frische_runden();
        }
        durchlauf = durchlauf.saturating_add(1);
        for ((glied, pausen), linien) in folge.iter().zip(&pausen).zip(&linien) {
            let muster = glied.muster;
            let gliedanfang = base;
            if let Some(linien) = linien {
                let laenge = durchlauf_laenge(std::slice::from_ref(glied))?;
                linien.anhaengen(&registry, laenge, (base, ende), occurrence, &mut events)?;
            }
            for _ in 0..glied.repeats {
                if base >= ende {
                    break 'folge;
                }
                let end = add(base, muster.length)?;
                let ab_runde = events.len();
                let hoerbar = (base, min_time(end, ende));
                let lage = Durchgang {
                    glied: gliedanfang,
                    von: base,
                    bis: end,
                };
                klang_am_fenster(
                    &mut events,
                    klangplaetze,
                    base,
                    owner,
                    &muster.id,
                    registry.handle(&muster.id)?,
                    occurrence,
                );
                if let Some(pausen) = pausen.as_ref().filter(|p| p.trifft(lage)) {
                    // Die Noten bis ans Ende des Musters, nicht des Renders: Ob eine nach der Pause wieder einsetzt,
                    // entscheidet wie live ihre ganze Länge. Gekappt wird danach.
                    let ab = events.len();
                    append_noten_window(
                        &registry,
                        muster,
                        owner,
                        MusicalTime::ZERO,
                        muster.length,
                        base,
                        (base, end),
                        occurrence,
                        &mut events,
                    )?;
                    pausen.anwenden(&mut events, ab, lage, hoerbar.1)?;
                    append_bahnen_window(
                        project,
                        &registry,
                        muster,
                        owner,
                        MusicalTime::ZERO,
                        muster.length,
                        base,
                        hoerbar,
                        occurrence,
                        &mut events,
                    )?;
                } else {
                    append_pattern_window(
                        project,
                        &registry,
                        muster,
                        owner,
                        MusicalTime::ZERO,
                        muster.length,
                        base,
                        hoerbar,
                        occurrence,
                        &mut events,
                    )?;
                }
                if let Some(linien) = linien {
                    let mut runde = events.split_off(ab_runde);
                    runde.retain(|e| !linien.verdraengt(e));
                    events.append(&mut runde);
                }
                // Der Render legt die Runden hintereinander; live zählt der Planer dieselben.
                entscheiden(&mut events, ab_runde, runden.naechste(&muster.id).0);
                base = end;
                occurrence = occurrence
                    .checked_add(1)
                    .ok_or(PlanningError::TooManyEvents)?;
            }
        }
    }
    // Hinter dem letzten Takt gibt niemand einen Pegel oder den Clubfilter frei: Was ausklingt, bleibt so leise und so
    // dumpf, wie die Bahn aufhört. Live hält der Stopp beide genauso.
    events.retain(|e| {
        e.at < ende
            || !matches!(e.template.data, CallbackData::Fahrt { kurve: FAHRT_FREI, parameter, .. }
            if registry.parameter_name(parameter).is_some_and(|name| {
                super::PEGELBAHNEN.contains(&name) || crate::audio::clubfahrt_platz(name).is_some()
            }))
    });
    let mut tracks: Vec<Track> = Vec::new();
    let mut automation_lanes: Vec<AutomationLane> = Vec::new();
    for muster in folge.iter().map(|glied| glied.muster) {
        for note in &muster.notes {
            if tracks.iter().any(|t| t.id == note.track_id) {
                continue;
            }
            let t = track(project, &note.track_id)?;
            if !matches!(t.content, TrackContent::Instrument { .. }) {
                return Err(PlanningError::InvalidProject(format!(
                    "Notenspur {} ist kein Instrument",
                    t.name
                )));
            }
            tracks.push(t.clone());
        }
        for id in &muster.automation_ids {
            if automation_lanes.iter().any(|l| &l.id == id) {
                continue;
            }
            automation_lanes.push(automation(project, id)?.clone());
        }
    }
    automation_lanes.extend(kettenbahnen(project, deck));
    // Dieselbe Bindung wie beim Vorhören: nach Track-ID, nie nach Position.
    tracks.sort_by(|a, b| a.id.cmp(&b.id));
    // Die Busse des Sequenzers für genau diese Spurfolge. Spurwerte gehen nach Kennung, die Folge hier ist
    // nach Kennung sortiert.
    let busse = {
        let spuren: Vec<&Track> = tracks.iter().collect();
        let besitzer: &[ObjectId] = match deck {
            None => project.global_sequencer.as_ref().map(|s| &s.track_ids),
            Some(d) => project
                .decks
                .iter()
                .find(|x| x.address == d)
                .map(|x| &x.track_ids),
        }
        .map_or(&[], Vec::as_slice);
        crate::projekt::seqmix::busse(project, state, besitzer, &spuren)
            .map_err(PlanningError::InvalidProject)?
    };
    let tempo = TempoMap::constant(mass.tempo_bpm);
    let mut timeline = TimelinePlan::new(
        Startzustand {
            deck_address: GLOBAL_ADDRESS,
            owner: TransportOwner::Arrangement,
            initial_playing: true,
            initial_position: MusicalTime::ZERO,
            default_loop: None,
        },
        &tempo,
        sample_rate,
        events,
    )?;
    // Die Länge ist das gewünschte Ende, nicht das letzte angefangene Muster: Bei
    // Takten kann das Fenster davor enden.
    let anfang = timeline.frame_at(beginn)?;
    let frames = timeline
        .frame_at(ende)?
        .checked_sub(anfang)
        .filter(|n| *n > 0)
        .ok_or(PlanningError::FrameOverflow)?;
    let vorlauf_frames = anfang
        .checked_sub(timeline.frame_at(MusicalTime::ZERO)?)
        .ok_or(PlanningError::FrameOverflow)?;
    // Ein Render endet; die Wiederholung steht schon in den Ereignissen.
    timeline.default_loop = None;
    // Die Tafel für genau diese Spurfolge (nach Kennung, nur Spuren mit Noten) — nie die des Live-Wegs.
    let muster_klang = if klangplaetze.is_some() {
        render_klang(project, &tracks)?
    } else {
        None
    };
    Ok(PatternPreviewPlan {
        timeline,
        registry,
        tracks,
        automation: automation_lanes,
        #[cfg(test)]
        range: MusicalRange::new(beginn, ende)?,
        frames,
        vorlauf_frames,
        nahtlos: fassung > 0,
        sample_rate,
        tempo_bpm: mass.tempo_bpm,
        tempo_verlauf: Vec::new(),
        // Der Hörpegel gehört dem Hörer: Weder eine Datei noch eine Übergabe trägt den Regler, der im Projekt steht.
        gain_db: 0.0,
        mix_noten: Vec::new(),
        bus_adressen: Vec::new(),
        arrangement_automation: Vec::new(),
        geraete: beatgeraete(project)?,
        busse: Some(busse),
        muster_klang,
    })
}

/// Alle echten Arrangementnoten in einem Sequenzer.
pub(crate) fn compile_arrangement_pattern_plan(
    project: &Project,
    sample_rate: u32,
) -> Result<PatternPreviewPlan, PlanningError> {
    project.validate().map_err(PlanningError::InvalidProject)?;
    let registry = IdRegistry::from_project(project)?;
    let (timeline, mut mix_noten, bus_adressen, arrangement_automation) =
        compile_arrangement_arbeit(
            project,
            None,
            &registry,
            sample_rate,
            &mut Vec::new(),
            &mut Vec::new(),
            true,
        )?;
    let end = arrangement(project, &project.root_arrangement_id)?.length;
    let mut tracks = Vec::new();
    for t in &project.tracks {
        if matches!(&t.content, TrackContent::Instrument { .. }) {
            let handle = registry.handle(&t.id)?;
            if timeline.events.iter().any(|e| {
                e.template.target == handle
                    && matches!(
                        e.template.kind,
                        CallbackEventKind::NoteOn | CallbackEventKind::TriggerOn
                    )
            }) {
                tracks.push(t.clone());
            }
        }
    }
    tracks.sort_by(|a, b| a.id.cmp(&b.id));
    // Alle Kanalstufen und Automationswerte werden im gemeinsamen Busgraph angewendet.
    let automation = Vec::new();
    let tempo_bpm = project.tempo.0.first().map_or(120.0, |p| p.bpm);
    let tempo_verlauf = project
        .tempo
        .0
        .iter()
        .filter(|p| p.at > MusicalTime::ZERO && p.at <= end)
        .map(|p| Ok((timeline.frame_at(p.at)?, p.bpm)))
        .collect::<Result<Vec<_>, PlanningError>>()?;
    let frames = timeline.frame_at(end)?;
    mix_noten.sort_by_key(|n| n.identity);
    Ok(PatternPreviewPlan {
        timeline,
        registry,
        tracks,
        automation,
        #[cfg(test)]
        range: MusicalRange::new(MusicalTime::ZERO, end)?,
        frames,
        vorlauf_frames: 0,
        nahtlos: false,
        sample_rate,
        tempo_bpm,
        tempo_verlauf,
        gain_db: 0.0,
        mix_noten,
        bus_adressen,
        arrangement_automation,
        geraete: beatgeraete(project)?,
        // Das Arrangement mischt im Gruppenbus, nicht im Sequenzer.
        busse: None,
        // Das Arrangement klingt im Grundklang: kein Klang-Ereignis, keine Tafel.
        muster_klang: None,
    })
}

fn compile_live_deck(
    project: &Project,
    deck: &ProjectDeck,
    registry: &IdRegistry,
    sample_rate: u32,
) -> Result<TimelinePlan, PlanningError> {
    let ruhend = Startzustand {
        deck_address: deck.address,
        owner: TransportOwner::Live,
        initial_playing: false,
        initial_position: deck.transport.musical_position,
        default_loop: None,
    };
    let Some(state) = deck.sequencer.as_ref() else {
        return TimelinePlan::new(ruhend, &TempoMap::constant(120.0), sample_rate, Vec::new());
    };
    if deck.source_mode == SourceMode::Audio {
        return TimelinePlan::new(
            ruhend,
            &TempoMap::constant(state.tempo_bpm),
            sample_rate,
            Vec::new(),
        );
    }
    compile_live_state(
        project,
        &deck.id,
        deck.address,
        state,
        deck.transport.musical_position,
        registry,
        sample_rate,
    )
}

#[allow(clippy::too_many_arguments)]
fn compile_live_state(
    project: &Project,
    owner_id: &ObjectId,
    address: u8,
    state: &SequencerState,
    requested_position: MusicalTime,
    registry: &IdRegistry,
    sample_rate: u32,
) -> Result<TimelinePlan, PlanningError> {
    let folge = folge_von(project, state)?;
    let tempo_bpm = folgentempo(project, state)?;
    let owner = registry.handle(owner_id)?;
    // Klang je Muster: nur der globale Sequenzer, nur mit `extensions.musterKlang`.
    let klangplaetze = crate::projekt::geraete::musterklang::klangplaetze(project, owner_id);
    // Tempo je Muster: nur wenn eines von ihnen ein eigenes trägt. Ein Projekt ohne das Feld bekommt denselben Plan wie immer,
    // und wer sein Tempo von Hand oder an ein Deck angleicht, behält es über jeden Durchgang.
    let fenstertempo = mustertempo::traegt_eigenes(project, state).then_some(tempo_bpm);
    let mut events = Vec::new();
    let mut base = MusicalTime::ZERO;
    let mut occurrence = 0u32;
    // Jedes Muster der Folge einmal: Ein weiterer Durchgang ist dasselbe Fenster, nur später.
    let mut fenster: Vec<(&ObjectId, Vec<UnframedEvent>)> = Vec::new();
    let mut runden = Rundenzaehler::neu(folge.iter().map(|g| (&g.muster.id, g.repeats)));
    for glied in &folge {
        let (pattern, repeats) = (glied.muster, glied.repeats);
        if repeats == 0 {
            continue;
        }
        let pausen = Gliedpausen::neu(glied.pausen, registry, tempo_bpm);
        let linien = Gliedlinien::neu(glied.linien, owner_id, &pattern.id, registry)?;
        let gliedanfang = base;
        if let Some(linien) = &linien {
            let laenge = durchlauf_laenge(std::slice::from_ref(glied))?;
            let ausgabe = (base, add(base, laenge)?);
            linien.anhaengen(registry, laenge, ausgabe, occurrence, &mut events)?;
        }
        let platz = match fenster.iter().position(|(id, _)| *id == &pattern.id) {
            Some(platz) => platz,
            None => {
                fenster.push((
                    &pattern.id,
                    musterfenster(
                        project,
                        registry,
                        pattern,
                        owner,
                        klangplaetze,
                        fenstertempo,
                    )?,
                ));
                fenster.len() - 1
            }
        };
        for _ in 0..repeats {
            let (vorkommen, je_durchlauf) = runden.naechste(&pattern.id);
            let ab = events.len();
            events.reserve(fenster[platz].1.len());
            for vorlage in &fenster[platz].1 {
                // Das Fenster dient jedem Teil, der dieses Muster spielt; verdrängt wird nur in diesem.
                if linien.as_ref().is_some_and(|l| l.verdraengt(vorlage)) {
                    continue;
                }
                let mut event = *vorlage;
                event.at = add(base, event.at)?;
                event.ende = add(base, event.ende)?;
                event.template.identity.occurrence = occurrence;
                event.template.wurf = event
                    .template
                    .wurf
                    .map(|w| w.gelegt(vorkommen, je_durchlauf));
                events.push(event);
            }
            let lage = Durchgang {
                glied: gliedanfang,
                von: base,
                bis: add(base, pattern.length)?,
            };
            if let Some(pausen) = pausen.as_ref().filter(|p| p.trifft(lage)) {
                pausen.anwenden(&mut events, ab, lage, lage.bis)?;
            }
            base = lage.bis;
            occurrence = occurrence
                .checked_add(1)
                .ok_or(PlanningError::TooManyEvents)?;
        }
    }
    let default_loop = MusicalRange::new(MusicalTime::ZERO, base)?;
    let initial_position = from_units(units(requested_position).rem_euclid(units(base)))?;
    TimelinePlan::new(
        Startzustand {
            deck_address: address,
            owner: TransportOwner::Live,
            initial_playing: state.playing,
            initial_position,
            default_loop: Some(default_loop),
        },
        &TempoMap::constant(tempo_bpm),
        sample_rate,
        events,
    )
}

/// Ein Durchgang eines Musters am Anfang der Zeitlinie: sein Tempo, sein Klang, sein Wechsel, seine Noten und seine Bahnen,
/// geordnet wie der Plan. [`compile_live_state`] legt ihn an jede Stelle der Folge, an der das Muster steht.
fn musterfenster(
    project: &Project,
    registry: &IdRegistry,
    pattern: &Pattern,
    owner: ObjectHandle,
    klangplaetze: Option<&[ObjectId]>,
    fenstertempo: Option<f64>,
) -> Result<Vec<UnframedEvent>, PlanningError> {
    let pattern_handle = registry.handle(&pattern.id)?;
    let mut events = Vec::new();
    if let Some(bpm) = fenstertempo {
        push(
            &mut events,
            MusicalTime::ZERO,
            ORDER_TEMPO,
            StaticIdentity {
                container: owner,
                event: pattern_handle,
                occurrence: 0,
                sub_index: 0,
            },
            owner,
            CallbackEventKind::PatternSwitch,
            CallbackData::Tempo { bpm },
        );
    }
    klang_am_fenster(
        &mut events,
        klangplaetze,
        MusicalTime::ZERO,
        owner,
        &pattern.id,
        pattern_handle,
        0,
    );
    push(
        &mut events,
        MusicalTime::ZERO,
        ORDER_PATTERN,
        StaticIdentity {
            container: owner,
            event: pattern_handle,
            occurrence: 0,
            sub_index: 0,
        },
        owner,
        CallbackEventKind::PatternSwitch,
        CallbackData::Pattern {
            pattern: pattern_handle,
        },
    );
    // Der Musterwechsel nennt seinen Platz: Daran weiß der Sequenzer, welches Fenster klingt und wann das Fenster
    // einer ruhenden Bahn endet.
    if let Some(wechsel) = events.last_mut() {
        wechsel.template.muster = musterplatz(project, pattern);
    }
    noten_am_fenster(registry, pattern, owner, &mut events)?;
    append_bahnen_window(
        project,
        registry,
        pattern,
        owner,
        MusicalTime::ZERO,
        pattern.length,
        MusicalTime::ZERO,
        (MusicalTime::ZERO, pattern.length),
        0,
        &mut events,
    )?;
    // Vorab geordnet: Die Sortierung des Plans findet dann je Durchgang einen fertigen Lauf vor.
    events.sort_by_key(planfolge);
    Ok(events)
}

/// Die Noten eines Musters, übersetzt, aber noch an keinem Platz.
///
/// Sie hängen allein am Blatt, an der Länge des Musters und an seinem Schwung, der die Noten verschiebt. Was vom übrigen
/// Projekt kommt — Handles, Besitzer, Rang der Spur und Saat —, steht nicht darin: `identity.event` ist der Platz der Note im
/// Blatt, `target` der Platz der Spur in `spuren`, und [`noten_am_fenster`] löst beides bei jedem Plan neu auf.
#[derive(Debug)]
pub(crate) struct Musterkompilat {
    laenge: MusicalTime,
    schwung: Option<Shuffle>,
    spuren: Vec<ObjectId>,
    ereignisse: Vec<UnframedEvent>,
}

impl Musterkompilat {
    fn neu(
        noten: &Noten,
        laenge: MusicalTime,
        schwung: Option<&Shuffle>,
    ) -> Result<Self, PlanningError> {
        let mut spuren: Vec<ObjectId> = Vec::new();
        let mut ereignisse = Vec::with_capacity(noten.len() * 2);
        let silben = Silbenreihe::von(noten);
        for (platz, note) in noten.iter().enumerate() {
            if note.start < MusicalTime::ZERO || note.start >= laenge {
                continue;
            }
            let spur = match spuren.iter().rposition(|id| *id == note.track_id) {
                Some(spur) => spur,
                None => {
                    spuren.push(note.track_id.clone());
                    spuren.len() - 1
                }
            };
            let zeiten = notenzeiten(schwung, laenge, note)?;
            append_note(
                note,
                Notenplatz {
                    note: ObjectHandle(platz as u32),
                    spur: ObjectHandle(spur as u32),
                    rang: 0,
                    wurf: Wurf::von(note),
                    silbe: silben.fuer(note),
                },
                zeiten,
                ObjectHandle(0),
                zeiten.start,
                (MusicalTime::ZERO, laenge),
                0,
                &mut ereignisse,
            )?;
        }
        Ok(Self {
            laenge,
            schwung: schwung.cloned(),
            spuren,
            ereignisse,
        })
    }
}

/// Setzt die Noten eines Musters aus seinem [`Musterkompilat`] an den Anfang der Zeitlinie.
fn noten_am_fenster(
    registry: &IdRegistry,
    pattern: &Pattern,
    owner: ObjectHandle,
    events: &mut Vec<UnframedEvent>,
) -> Result<(), PlanningError> {
    let schwung = schwung_von(pattern);
    let kompilat = pattern.notes.kompilat(
        |k| {
            (k.laenge == pattern.length || laenge_egal())
                && (k.schwung.as_ref() == schwung || schwung_egal())
        },
        || Musterkompilat::neu(&pattern.notes, pattern.length, schwung),
    )?;
    let spuren = kompilat
        .spuren
        .iter()
        .map(|id| Ok((registry.handle(id)?, registry.spurrang(id))))
        .collect::<Result<Vec<_>, PlanningError>>()?;
    let griffe = registry.blattgriffe(&pattern.notes);
    events.reserve(kompilat.ereignisse.len());
    for vorlage in &kompilat.ereignisse {
        let mut event = *vorlage;
        let platz = event.template.identity.event.0 as usize;
        event.template.identity.event = match griffe {
            Some(griffe) => griffe[platz],
            None => registry.handle(&pattern.notes[platz].id)?,
        };
        event.template.identity.container = owner;
        (event.template.target, event.rang) = spuren[event.template.target.0 as usize];
        event.template.wurf = event.template.wurf.map(|w| w.gesaet(pattern.groove.seed));
        events.push(event);
    }
    Ok(())
}

/// Kontrolle im Testbau: ein Musterkompilat, das die Länge des Musters nicht im Schlüssel trägt.
#[cfg(test)]
fn laenge_egal() -> bool {
    kompilat_tests::LAENGE_EGAL.get()
}
#[cfg(not(test))]
fn laenge_egal() -> bool {
    false
}

/// Dieselbe Kontrolle für den Schwung.
#[cfg(test)]
fn schwung_egal() -> bool {
    kompilat_tests::SCHWUNG_EGAL.get()
}
#[cfg(not(test))]
fn schwung_egal() -> bool {
    false
}

/// Wo ein Clip in der Zeit des äußersten Arrangements liegt.
///
/// `verschiebung` wird auf `clip.start` addiert; innerhalb eines
/// Unterarrangements ist das der Anfang des Gruppenclips minus dessen
/// Versatz und darf daher rechnerisch negativ werden. `fenster` ist der
/// hörbare Ausschnitt, den die Gruppe darüber vorgibt — `None` heisst „kein
/// äußerer Schnitt", also das Hauptarrangement selbst.
#[derive(Debug, Clone)]
struct Einbettung {
    verschiebung: MusicalTime,
    fenster: Option<(MusicalTime, MusicalTime)>,
    /// 0 = Hauptarrangement.
    tiefe: u32,
    pfad: Vec<crate::projekt::navigation::Instanzschritt>,
}

impl Einbettung {
    const WURZEL: Self = Self {
        verschiebung: MusicalTime::ZERO,
        fenster: None,
        tiefe: 0,
        pfad: Vec::new(),
    };
}

/// Alles, was beim Entfalten eines Arrangements unverändert durchgereicht wird.
struct Entfaltung<'a> {
    project: &'a Project,
    registry: &'a IdRegistry,
    address: u8,
    mode: SourceMode,
    clock: TempoIndex,
    /// Eine laufende Nummer für jedes Fenster innerhalb einer Gruppe.
    ///
    /// Zwei Wiederholungen desselben Unterarrangements enthalten denselben Clip und
    /// damit denselben Container-Handle; ohne eigene Nummer trügen ihre Anfangs- und
    /// Endereignisse dieselbe Identität, und der Spieler paart in `active` das falsche
    /// Paar.
    instanzen: u32,
    pattern_sektionen: PatternSektionen,
    mix_noten: Option<Vec<PatternNotenMix>>,
    bus_adressen: Vec<InstrumentBusAdresse>,
    arrangement_automation: Vec<ArrangementAutomation>,
    rhythmus_punkte: usize,
    sample_rate: u32,
}

impl Entfaltung<'_> {
    fn nummer(&mut self, tiefe: u32, lokal: u32) -> Result<u32, PlanningError> {
        if tiefe == 0 {
            return Ok(lokal);
        }
        let nummer = self.instanzen;
        self.instanzen = self
            .instanzen
            .checked_add(1)
            .ok_or(PlanningError::TooManyEvents)?;
        Ok(nummer)
    }

    fn erlaubt(&self, content: &ClipContent) -> bool {
        match content {
            ClipContent::Audio { .. } => self.mode != SourceMode::Sequencer,
            ClipContent::Pattern { .. } => self.mode != SourceMode::Audio,
            _ => true,
        }
    }

    /// Projektsekunden zwischen zwei musikalischen Zeiten — für den
    /// Quellversatz eines Clips, dem die Gruppe vorn etwas abschneidet.
    fn sekunden(&self, von: MusicalTime, bis: MusicalTime) -> Result<f64, PlanningError> {
        Ok(self.clock.sekunden_im_kontext(bis)? - self.clock.sekunden_im_kontext(von)?)
    }
}

fn max_time(a: MusicalTime, b: MusicalTime) -> MusicalTime {
    if a >= b { a } else { b }
}

fn compile_arrangement(
    project: &Project,
    deck: Option<&ProjectDeck>,
    registry: &IdRegistry,
    sample_rate: u32,
    resources: &mut Vec<ResourceWindowRequest>,
    notices: &mut Vec<String>,
) -> Result<TimelinePlan, PlanningError> {
    compile_arrangement_arbeit(
        project,
        deck,
        registry,
        sample_rate,
        resources,
        notices,
        false,
    )
    .map(|(plan, _, _, _)| plan)
}

type ArrangementKompilat = (
    TimelinePlan,
    Vec<PatternNotenMix>,
    Vec<InstrumentBusAdresse>,
    Vec<ArrangementAutomation>,
);

fn compile_arrangement_arbeit(
    project: &Project,
    deck: Option<&ProjectDeck>,
    registry: &IdRegistry,
    sample_rate: u32,
    resources: &mut Vec<ResourceWindowRequest>,
    notices: &mut Vec<String>,
    erfasse_mix: bool,
) -> Result<ArrangementKompilat, PlanningError> {
    let root = project
        .arrangements
        .iter()
        .find(|arrangement| arrangement.id == project.root_arrangement_id)
        .ok_or_else(|| PlanningError::MissingObject(project.root_arrangement_id.0.clone()))?;
    let address = deck.map_or(GLOBAL_ADDRESS, |value| value.address);
    let mut entfaltung = Entfaltung {
        project,
        registry,
        address,
        mode: deck.map_or(SourceMode::Layered, |value| value.source_mode),
        clock: TempoIndex::new(&project.tempo, sample_rate)?,
        instanzen: 0,
        pattern_sektionen: bereite_patternsektionen(project)?,
        mix_noten: erfasse_mix.then(Vec::new),
        bus_adressen: Vec::new(),
        arrangement_automation: Vec::new(),
        rhythmus_punkte: 0,
        sample_rate,
    };
    let mut events = Vec::new();

    for clip in project
        .clips
        .iter()
        .filter(|clip| clip.arrangement_id == root.id)
    {
        let track = track(project, &clip.track_id)?;
        let belongs = match deck {
            Some(deck) => track.deck_id.as_ref() == Some(&deck.id),
            None => erfasse_mix || track.deck_id.is_none(),
        };
        if !belongs || !track.enabled {
            continue;
        }
        entfalte_clip(
            &mut entfaltung,
            clip,
            track,
            Einbettung::WURZEL,
            &mut events,
            resources,
            notices,
        )?;
    }

    let timeline = TimelinePlan::new(
        Startzustand {
            deck_address: address,
            owner: TransportOwner::Arrangement,
            initial_playing: deck.is_none_or(|value| value.transport.playing),
            initial_position: deck
                .map_or(MusicalTime::ZERO, |value| value.transport.musical_position),
            default_loop: None,
        },
        &project.tempo,
        sample_rate,
        events,
    )?;
    Ok((
        timeline,
        entfaltung.mix_noten.take().unwrap_or_default(),
        entfaltung.bus_adressen,
        entfaltung.arrangement_automation,
    ))
}

/// Zwei direkt benachbarte Fenster sind eine laufende musikalische Quelle,
/// wenn Quelle, Spur und Quellphase nahtlos fortgesetzt werden. Die Clips
/// behalten ihre eigenen Metadaten; die Noteidentität endet nicht am Schnitt.
fn pattern_fortgesetzt(a: &Clip, b: &Clip) -> Result<bool, PlanningError> {
    if a.muted
        || b.muted
        || a.arrangement_id != b.arrangement_id
        || a.track_id != b.track_id
        || add(a.start, a.duration)? != b.start
        || a.gain_db != b.gain_db
        || a.polarity != b.polarity
        || a.offset_ms != b.offset_ms
        || a.pitch_semitones != b.pitch_semitones
        || a.pitch_mode != b.pitch_mode
        || a.fades.fade_out != MusicalTime::ZERO
        || b.fades.fade_in != MusicalTime::ZERO
        || a.processing.len() != b.processing.len()
    {
        return Ok(false);
    }
    if !a.processing.iter().zip(&b.processing).all(|(a, b)| {
        a.kind == b.kind
            && a.enabled == b.enabled
            && a.parameters == b.parameters
            && a.source_range == b.source_range
            && a.frequency_range_hz == b.frequency_range_hz
            && a.result_source_id == b.result_source_id
    }) {
        return Ok(false);
    }
    let (
        ClipContent::Pattern {
            pattern_id: pa,
            offset: oa,
            loop_length: la,
            phase: pha,
        },
        ClipContent::Pattern {
            pattern_id: pb,
            offset: ob,
            loop_length: lb,
            phase: phb,
        },
    ) = (&a.content, &b.content)
    else {
        return Ok(false);
    };
    if pa != pb || la != lb {
        return Ok(false);
    }
    match la {
        Some(length) => Ok(oa == ob
            && from_units((units(*pha) + units(a.duration)).rem_euclid(units(*length)))? == *phb),
        None => Ok(add(*oa, a.duration)? == *ob),
    }
}
type PatternSektionen = std::collections::BTreeMap<ObjectId, (usize, MusicalTime)>;
/// Einmaliger Steuerpfadindex. Jede Kette wird nur einmal verfolgt; parallele
/// passende Vorgänger/Nachfolger sind ausdrücklich keine eindeutige Fortsetzung.
fn bereite_patternsektionen(p: &Project) -> Result<PatternSektionen, PlanningError> {
    use std::collections::{BTreeMap, BTreeSet};
    type Kante = (ObjectId, ObjectId, MusicalTime);
    let mut starts: BTreeMap<Kante, Vec<usize>> = BTreeMap::new();
    let mut ends: BTreeMap<Kante, Vec<usize>> = BTreeMap::new();
    let indices: Vec<_> = p
        .clips
        .iter()
        .enumerate()
        .filter(|(_, c)| matches!(&c.content, ClipContent::Pattern { .. }))
        .map(|(i, _)| i)
        .collect();
    for &i in &indices {
        let c = &p.clips[i];
        starts
            .entry((c.arrangement_id.clone(), c.track_id.clone(), c.start))
            .or_default()
            .push(i);
        ends.entry((
            c.arrangement_id.clone(),
            c.track_id.clone(),
            add(c.start, c.duration)?,
        ))
        .or_default()
        .push(i);
    }
    let mut next = BTreeMap::new();
    let mut prev = BTreeMap::new();
    for &i in &indices {
        let c = &p.clips[i];
        let mut candidate = None;
        let mut multiple = false;
        if let Some(list) = starts.get(&(
            c.arrangement_id.clone(),
            c.track_id.clone(),
            add(c.start, c.duration)?,
        )) {
            for &j in list {
                if pattern_fortgesetzt(c, &p.clips[j])? {
                    if candidate.is_some() {
                        multiple = true;
                        break;
                    }
                    candidate = Some(j);
                }
            }
        }
        if let Some(j) = candidate.filter(|_| !multiple) {
            next.insert(i, j);
        }
        candidate = None;
        multiple = false;
        if let Some(list) = ends.get(&(c.arrangement_id.clone(), c.track_id.clone(), c.start)) {
            for &j in list {
                if pattern_fortgesetzt(&p.clips[j], c)? {
                    if candidate.is_some() {
                        multiple = true;
                        break;
                    }
                    candidate = Some(j);
                }
            }
        }
        if let Some(j) = candidate.filter(|_| !multiple) {
            prev.insert(i, j);
        }
    }
    let mutual: BTreeMap<_, _> = next
        .into_iter()
        .filter(|(i, j)| prev.get(j) == Some(i))
        .collect();
    let incoming: BTreeSet<_> = mutual.values().copied().collect();
    let mut index = PatternSektionen::new();
    for &head in &indices {
        if incoming.contains(&head) {
            continue;
        }
        let mut chain = vec![head];
        let mut tail = head;
        while let Some(&j) = mutual.get(&tail) {
            chain.push(j);
            tail = j;
        }
        let duration = sub(
            add(p.clips[tail].start, p.clips[tail].duration)?,
            p.clips[head].start,
        )?;
        for i in chain {
            index.insert(p.clips[i].id.clone(), (head, duration));
        }
    }
    Ok(index)
}
fn pattern_sektion<'a>(
    project: &'a Project,
    index: &PatternSektionen,
    clip: &'a Clip,
) -> (&'a Clip, MusicalTime) {
    index
        .get(&clip.id)
        .map_or((clip, clip.duration), |(i, d)| (&project.clips[*i], *d))
}
#[allow(clippy::too_many_arguments)]
fn erfasse_automation(
    entfaltung: &mut Entfaltung<'_>,
    lane: &AutomationLane,
    pfad: &[crate::projekt::navigation::Instanzschritt],
    window_start: MusicalTime,
    window_length: MusicalTime,
    output_start: MusicalTime,
    ausgabe: (MusicalTime, MusicalTime),
) -> Result<(), PlanningError> {
    if entfaltung.mix_noten.is_none() || !lane.enabled || lane.points.is_empty() {
        return Ok(());
    }
    let end = add(output_start, window_length)?;
    let anfang = max_time(output_start, ausgabe.0);
    let ende = min_time(end, ausgabe.1);
    if ende <= anfang {
        return Ok(());
    }
    let rhythmisch = lane
        .rhythmus
        .as_ref()
        .is_some_and(|rhythmus| rhythmus.tiefe > 0.0);
    let punkt_limit = if rhythmisch {
        262_144usize.saturating_sub(entfaltung.rhythmus_punkte)
    } else {
        usize::MAX
    };
    let punkte = crate::projekt::automation::instanzpunkte(
        lane,
        window_start,
        window_length,
        output_start,
        anfang,
        ende,
        punkt_limit,
    )
    .map_err(PlanningError::InvalidProject)?;
    if rhythmisch {
        entfaltung.rhythmus_punkte = entfaltung
            .rhythmus_punkte
            .checked_add(punkte.len())
            .filter(|count| *count <= 262_144)
            .ok_or_else(|| {
                PlanningError::InvalidProject(
                    "Rhythmusautomation ueberschreitet 262144 Stuetzpunkte je Plan".into(),
                )
            })?;
    }
    entfaltung
        .arrangement_automation
        .push(ArrangementAutomation {
            track: lane.target_id.clone(),
            effect_id: lane.effect_id.clone(),
            rhythmisch,
            pfad: pfad.to_vec(),
            parameter: lane.parameter.clone(),
            anfang,
            ende,
            punkte,
        });
    Ok(())
}

fn entfalte_patternsektion(
    entfaltung: &mut Entfaltung<'_>,
    clip: &Clip,
    lage: Einbettung,
    events: &mut Vec<UnframedEvent>,
) -> Result<(), PlanningError> {
    let (head, duration) = pattern_sektion(entfaltung.project, &entfaltung.pattern_sektionen, clip);
    if head.id != clip.id {
        return Ok(());
    }
    let ClipContent::Pattern {
        pattern_id,
        offset,
        loop_length,
        phase,
    } = &head.content
    else {
        return Ok(());
    };
    let roh_start = add(head.start, lage.verschiebung)?;
    let roh_ende = add(roh_start, duration)?;
    let (start, ende) = match lage.fenster {
        None => (max_time(roh_start, MusicalTime::ZERO), roh_ende),
        Some((von, bis)) => (
            max_time(max_time(roh_start, von), MusicalTime::ZERO),
            min_time(roh_ende, bis),
        ),
    };
    if ende <= start {
        return Ok(());
    }
    let pattern = pattern(entfaltung.project, pattern_id)?;
    let window = loop_length.unwrap_or(sub(pattern.length, *offset)?);
    let container = entfaltung.registry.handle(&head.id)?;
    let event_anfang = events.len();
    let mut local = sub(MusicalTime::ZERO, *phase)?;
    let mut zyklus = 0u32;
    loop {
        let cycle_start = add(roh_start, local)?;
        if cycle_start >= ende {
            break;
        }
        let audible_end = min_time(add(cycle_start, window)?, ende);
        if audible_end > start {
            let occurrence = entfaltung.nummer(lage.tiefe, zyklus)?;
            let ab = events.len();
            for id in &pattern.automation_ids {
                let lane = automation(entfaltung.project, id)?;
                erfasse_automation(
                    entfaltung,
                    lane,
                    &lage.pfad,
                    *offset,
                    window,
                    cycle_start,
                    (start, audible_end),
                )?;
            }
            append_pattern_window(
                entfaltung.project,
                entfaltung.registry,
                pattern,
                container,
                *offset,
                window,
                cycle_start,
                (start, audible_end),
                occurrence,
                events,
            )?;
            // Im Lied hat jede Stelle ihre Runde: Sie zählt im Clip, ab seinem Anfang.
            entscheiden(events, ab, zyklus);
        }
        if loop_length.is_none() {
            break;
        }
        local = add(local, window)?;
        zyklus = zyklus.checked_add(1).ok_or(PlanningError::TooManyEvents)?;
    }
    if entfaltung.mix_noten.is_some() {
        let mut huellen = Vec::new();
        // Der Abschnitt benutzt nur seine äußeren Kanten, nie eine neue Splitkante.
        let mut section = head.clone();
        section.duration = duration;
        if let Some(tail) = entfaltung.project.clips.iter().find(|c| {
            c.arrangement_id == head.arrangement_id
                && c.track_id == head.track_id
                && add(c.start, c.duration).ok() == add(head.start, duration).ok()
                && entfaltung.pattern_sektionen.get(&c.id)
                    == entfaltung.pattern_sektionen.get(&head.id)
        }) {
            section.fades.fade_out = tail.fades.fade_out;
            section.fades.out_curve = tail.fades.out_curve.clone();
        }
        huellen.push(pattern_huelle(
            &entfaltung.clock,
            entfaltung.sample_rate,
            &section,
            roh_start,
            duration,
        )?);
        let gain =
            (10.0f64).powf(head.gain_db / 20.0) as f32 * if head.polarity { -1.0 } else { 1.0 };
        if !gain.is_finite() {
            return Err(PlanningError::InvalidProject(
                "Arrangementpegel überschreitet den endlichen Audiobereich".into(),
            ));
        }
        for event in &events[event_anfang..] {
            if matches!(
                event.template.kind,
                CallbackEventKind::NoteOn | CallbackEventKind::TriggerOn
            ) {
                let i = event.template.identity;
                let track = entfaltung
                    .registry
                    .kennung(event.template.target)
                    .ok_or_else(|| {
                        PlanningError::InvalidProject("Notenziel fehlt im Register".into())
                    })?
                    .clone();
                let adresse = InstrumentBusAdresse {
                    track,
                    pfad: lage.pfad.clone(),
                };
                let bus = if let Some(index) =
                    entfaltung.bus_adressen.iter().position(|a| a == &adresse)
                {
                    index
                } else {
                    let index = entfaltung.bus_adressen.len();
                    entfaltung.bus_adressen.push(adresse);
                    index
                };
                let mix = entfaltung
                    .mix_noten
                    .as_mut()
                    .ok_or_else(|| PlanningError::InvalidProject("Instanzmix fehlt".into()))?;
                mix.push(PatternNotenMix {
                    identity: super::ereignis::EventIdentity {
                        container: i.container,
                        event: i.event,
                        occurrence: i.occurrence,
                        loop_iteration: 0,
                        sub_index: i.sub_index,
                        reserved: 0,
                    },
                    gain,
                    bus,
                    huellen: huellen.clone(),
                });
            }
        }
    }
    Ok(())
}

/// Ein Clip wird zu Ereignissen — und ein Gruppenclip zu den Ereignissen seines
/// Inhalts.
///
/// Der Gruppenclip behält seine eigene Klammer.
fn entfalte_clip(
    entfaltung: &mut Entfaltung<'_>,
    clip: &Clip,
    track: &Track,
    lage: Einbettung,
    events: &mut Vec<UnframedEvent>,
    resources: &mut Vec<ResourceWindowRequest>,
    notices: &mut Vec<String>,
) -> Result<(), PlanningError> {
    if clip.muted || clip.is_frozen_original() || !entfaltung.erlaubt(&clip.content) {
        return Ok(());
    }
    if matches!(&clip.content, ClipContent::Pattern { .. }) {
        entfalte_patternsektion(entfaltung, clip, lage.clone(), events)?;
    }
    let roh_start = add(clip.start, lage.verschiebung)?;
    let roh_ende = add(roh_start, clip.duration)?;
    let (start, ende) = match lage.fenster {
        None => (max_time(roh_start, MusicalTime::ZERO), roh_ende),
        Some((von, bis)) => (
            max_time(max_time(roh_start, von), MusicalTime::ZERO),
            min_time(roh_ende, bis),
        ),
    };
    if ende <= start {
        return Ok(());
    }

    if let ClipContent::Arrangement {
        arrangement_id,
        offset,
        repeats,
    } = &clip.content
    {
        return entfalte_gruppe(
            entfaltung,
            clip,
            track,
            lage,
            (roh_start, start, ende),
            (arrangement_id, *offset, *repeats),
            events,
            resources,
            notices,
        );
    }

    let clip_handle = entfaltung.registry.handle(&clip.id)?;
    let track_handle = entfaltung.registry.handle(&track.id)?;
    // Die Identität vor dem Inhalt: Das Fenster eines Audioclips nennt seine Instanz.
    let identity = StaticIdentity {
        container: clip_handle,
        event: clip_handle,
        occurrence: entfaltung.nummer(lage.tiefe, 0)?,
        sub_index: 0,
    };
    // Was die Gruppe vorn abschneidet, muss die Quelle mitgehen: sonst
    // begönne ein getrimmter Clip wieder bei seinem eigenen Anfang.
    let kopf_s = if start > roh_start {
        entfaltung.sekunden(roh_start, start)?
    } else {
        0.0
    };
    let (kind, resource, source_frame) = match &clip.content {
        ClipContent::Audio {
            source_id,
            source_start,
            source_duration,
            warp,
        } => {
            let source = entfaltung
                .project
                .sources
                .iter()
                .find(|source| &source.id == source_id)
                .ok_or_else(|| PlanningError::MissingObject(source_id.0.clone()))?;
            let source_handle = entfaltung.registry.handle(source_id)?;
            // `import_cut` legt `source_duration = Projektsekunden / ratio` an; derselbe Faktor rechnet den
            // Kopfschnitt in Quellzeit um. Dieselbe Regel wie der Bounce: gedehnt wird nur bis ±8 %
            // (`dehnung_sauber`); darüber spielt der Bounce die Quelle ungedehnt, und das Fenster darf nicht mit dem
            // rohen Verhältnis kürzer werden.
            let ratio_roh = if warp.enabled && warp.ratio > 0.0 {
                warp.ratio
            } else {
                1.0
            };
            let ratio = if warp.enabled {
                crate::schnitt_warp::dehnung_sauber(warp.ratio)
            } else {
                1.0
            };
            let sekunden_erweitert = |at: MusicalTime| -> Result<f64, String> {
                if at < MusicalTime::ZERO {
                    let bpm = entfaltung.project.tempo.0.first().map_or(120.0, |p| p.bpm);
                    Ok(at.quarters() * 60.0 / bpm)
                } else {
                    entfaltung.clock.seconds_at(at).map_err(|e| e.to_string())
                }
            };
            let ur_start = if let Some(kontext) = &warp.context {
                if let Some(phase) = kontext.phase_takt {
                    kontext
                        .pruefe_struktur()
                        .map_err(PlanningError::InvalidProject)?;
                    sub(
                        roh_start,
                        MusicalTime::from_quarters(phase * 4.0)
                            .map_err(PlanningError::InvalidTime)?,
                    )?
                } else {
                    let ursprung = kontext
                        .uhrursprung_takt(roh_start.quarters() / 4.0, source_start.0, |takt| {
                            sekunden_erweitert(MusicalTime::from_quarters(takt * 4.0)?)
                        })
                        .map_err(PlanningError::InvalidProject)?;
                    MusicalTime::from_quarters(ursprung * 4.0)
                        .map_err(PlanningError::InvalidTime)?
                }
            } else {
                roh_start
            };
            let ur_start_s = sekunden_erweitert(ur_start).map_err(PlanningError::InvalidTime)?;
            let map = crate::schnitt_warp::aus_kanonisch_mit_zeiten(
                warp,
                source_start.0,
                source_duration.0,
                clip.duration,
                |takt| {
                    let lokal = MusicalTime::from_quarters(takt * 4.0)?;
                    let global = add(ur_start, lokal).map_err(|e| e.to_string())?;
                    Ok(sekunden_erweitert(global)? - ur_start_s)
                },
            )
            .map_err(PlanningError::InvalidProject)?;
            if let (Some(m), Some(kontext)) = (&map, &warp.context)
                && kontext.phase_takt.is_some()
            {
                let phase_s =
                    sekunden_erweitert(roh_start).map_err(PlanningError::InvalidTime)? - ur_start_s;
                let erwartet = m.quellzeit(kontext.punkte[0].quelle_s * ratio_roh + phase_s);
                if !erwartet.is_finite() || (erwartet - source_start.0).abs() > 1e-8 {
                    return Err(PlanningError::InvalidProject(
                        "Warp-Phase und Quellstart passen nicht zusammen".into(),
                    ));
                }
            }
            let aus_anfang = map.as_ref().map(|m| m.ausgabezeit(source_start.0));
            let hoerbar_s = entfaltung.sekunden(start, ende)?;
            let quelle_start = SourceTime(map.as_ref().map_or_else(
                || source_start.0 + kopf_s / ratio,
                |m| m.quellzeit(aus_anfang.unwrap_or(0.0) + kopf_s),
            ));
            let quelle_ende = SourceTime(map.as_ref().map_or_else(
                || (quelle_start.0 + hoerbar_s / ratio).min(source_start.0 + source_duration.0),
                |m| {
                    m.quellzeit(aus_anfang.unwrap_or(0.0) + kopf_s + hoerbar_s)
                        .min(source_start.0 + source_duration.0)
                },
            ));
            let source_frame = source
                .format
                .as_ref()
                .map(|format| (quelle_start.0 * f64::from(format.sample_rate)).round() as u64)
                .unwrap_or(0);
            resources.push(ResourceWindowRequest {
                deck_address: entfaltung.address,
                clip: clip_handle,
                source: source_handle,
                source_start: quelle_start,
                source_end: quelle_ende,
                source_format_known: source.format.is_some(),
                occurrence: identity.occurrence,
                start_frame: entfaltung.clock.frame_at(start)?,
                end_frame: entfaltung.clock.frame_at(ende)?,
            });
            (CallbackClipKind::Audio, source_handle, source_frame)
        }
        ClipContent::Pattern { pattern_id, .. } => (
            CallbackClipKind::Pattern,
            entfaltung.registry.handle(pattern_id)?,
            0,
        ),
        ClipContent::Automation { automation_id, .. } => (
            CallbackClipKind::Automation,
            entfaltung.registry.handle(automation_id)?,
            0,
        ),
        ClipContent::Arrangement { .. } => unreachable!("oben behandelt"),
    };
    push(
        events,
        start,
        ORDER_CLIP_START,
        identity,
        track_handle,
        CallbackEventKind::ClipStart,
        CallbackData::Clip {
            kind,
            resource,
            source_frame,
            gain: 10.0f32.powf(clip.gain_db as f32 / 20.0),
        },
    );
    push(
        events,
        ende,
        ORDER_CLIP_STOP,
        identity,
        track_handle,
        CallbackEventKind::ClipStop,
        CallbackData::Clip {
            kind,
            resource,
            source_frame,
            gain: 0.0,
        },
    );

    match &clip.content {
        ClipContent::Pattern { .. } => {}
        ClipContent::Automation {
            automation_id,
            offset,
        } => {
            let lane = automation(entfaltung.project, automation_id)?;
            let occurrence = entfaltung.nummer(lage.tiefe, 0)?;
            erfasse_automation(
                entfaltung,
                lane,
                &lage.pfad,
                *offset,
                clip.duration,
                roh_start,
                (start, ende),
            )?;
            // Der Randwert kommt aus der echten Kurve; die kontinuierliche Busauswertung
            // behaelt alle Punkte.
            let quellanfang = add(*offset, sub(start, roh_start)?)?;
            if lane.enabled
                && !lane.points.iter().any(|p| p.at == quellanfang)
                && let Some(value) =
                    crate::projekt::automation::wert_zur_zeit(&lane.points, quellanfang)
            {
                push(
                    events,
                    start,
                    ORDER_AUTOMATION,
                    StaticIdentity {
                        container: clip_handle,
                        event: clip_handle,
                        occurrence,
                        sub_index: 1,
                    },
                    entfaltung.registry.handle(&lane.target_id)?,
                    CallbackEventKind::Automation,
                    CallbackData::Automation {
                        parameter: entfaltung.registry.parameter_handle(&lane.parameter)?,
                        value: value as f32,
                    },
                );
            }
            append_automation_window(
                entfaltung.registry,
                lane,
                clip_handle,
                *offset,
                clip.duration,
                roh_start,
                (start, ende),
                occurrence,
                0,
                events,
            )?;
        }
        _ => {}
    }
    Ok(())
}

/// Ein Gruppenclip wird zu den Ereignissen seines Unterarrangements.
///
/// Die Abbildung: Wiederholung `r` bildet die innere Zeit `t` auf
/// `roh_start + r * Länge − Versatz + t` ab. Mit Versatz 0 und einer
/// Wiederholung — dem, was „Gruppieren" anlegt — ist das genau die flache
/// Lage; das Tempo bleibt dabei das des Projekts, weil ein
/// Unterarrangement keine eigene Tempokarte trägt.
#[allow(clippy::too_many_arguments)]
fn entfalte_gruppe(
    entfaltung: &mut Entfaltung<'_>,
    clip: &Clip,
    spur: &Track,
    lage: Einbettung,
    zeiten: (MusicalTime, MusicalTime, MusicalTime),
    inhalt: (&ObjectId, MusicalTime, u32),
    events: &mut Vec<UnframedEvent>,
    resources: &mut Vec<ResourceWindowRequest>,
    notices: &mut Vec<String>,
) -> Result<(), PlanningError> {
    let (roh_start, start, ende) = zeiten;
    let (arrangement_id, offset, repeats) = inhalt;
    if lage.tiefe >= MAX_NESTING_DEPTH {
        return Err(PlanningError::InvalidProject(format!(
            "Clip {} liegt tiefer als {MAX_NESTING_DEPTH} Ebenen verschachtelt",
            clip.id.0
        )));
    }
    let nested = arrangement(entfaltung.project, arrangement_id)?;
    let clip_handle = entfaltung.registry.handle(&clip.id)?;
    let track_handle = entfaltung.registry.handle(&spur.id)?;
    let arrangement_handle = entfaltung.registry.handle(arrangement_id)?;
    let identity = StaticIdentity {
        container: clip_handle,
        event: clip_handle,
        occurrence: entfaltung.nummer(lage.tiefe, 0)?,
        sub_index: 0,
    };
    let klammer = CallbackData::Clip {
        kind: CallbackClipKind::Arrangement,
        resource: arrangement_handle,
        source_frame: 0,
        gain: 10.0f32.powf(clip.gain_db as f32 / 20.0),
    };
    push(
        events,
        start,
        ORDER_GROUP_START + lage.tiefe as u8,
        identity,
        track_handle,
        CallbackEventKind::ClipStart,
        klammer,
    );
    push(
        events,
        ende,
        ORDER_GROUP_STOP + (MAX_NESTING_DEPTH - 1 - lage.tiefe) as u8,
        identity,
        track_handle,
        CallbackEventKind::ClipStop,
        CallbackData::Clip {
            kind: CallbackClipKind::Arrangement,
            resource: arrangement_handle,
            source_frame: 0,
            gain: 0.0,
        },
    );

    let innen: Vec<&Clip> = entfaltung
        .project
        .clips
        .iter()
        .filter(|inner| &inner.arrangement_id == arrangement_id)
        .collect();
    for wiederholung in 0..repeats {
        let basis = from_units(
            units(roh_start)
                .checked_add(
                    units(nested.length)
                        .checked_mul(i128::from(wiederholung))
                        .ok_or(PlanningError::FrameOverflow)?,
                )
                .ok_or(PlanningError::FrameOverflow)?,
        )?;
        let verschiebung = sub(basis, offset)?;
        let mut pfad = lage.pfad.clone();
        pfad.push(crate::projekt::navigation::Instanzschritt {
            clip: clip.id.clone(),
            wiederholung,
        });
        for inner in &innen {
            let inner_track = track(entfaltung.project, &inner.track_id)?;
            if !inner_track.enabled {
                continue;
            }
            entfalte_clip(
                entfaltung,
                inner,
                inner_track,
                Einbettung {
                    verschiebung,
                    fenster: Some((start, ende)),
                    tiefe: lage.tiefe + 1,
                    pfad: pfad.clone(),
                },
                events,
                resources,
                notices,
            )?;
        }
    }
    Ok(())
}

/// `ausgabe` ist das hörbare Fenster `(Boden, Decke)`.
///
/// Der Boden ist dabei: Schneidet eine Gruppe ihrem Inhalt vorn etwas ab, fällt
/// alles davor weg.
#[allow(clippy::too_many_arguments)]
fn append_pattern_window(
    project: &Project,
    registry: &IdRegistry,
    pattern: &Pattern,
    container: ObjectHandle,
    window_start: MusicalTime,
    window_length: MusicalTime,
    output_start: MusicalTime,
    ausgabe: (MusicalTime, MusicalTime),
    occurrence: u32,
    events: &mut Vec<UnframedEvent>,
) -> Result<(), PlanningError> {
    append_noten_window(
        registry,
        pattern,
        container,
        window_start,
        window_length,
        output_start,
        ausgabe,
        occurrence,
        events,
    )?;
    append_bahnen_window(
        project,
        registry,
        pattern,
        container,
        window_start,
        window_length,
        output_start,
        ausgabe,
        occurrence,
        events,
    )
}

/// Die Noten eines Musterfensters, ohne seine Bahnen.
#[allow(clippy::too_many_arguments)]
fn append_noten_window(
    registry: &IdRegistry,
    pattern: &Pattern,
    container: ObjectHandle,
    window_start: MusicalTime,
    window_length: MusicalTime,
    output_start: MusicalTime,
    ausgabe: (MusicalTime, MusicalTime),
    occurrence: u32,
    events: &mut Vec<UnframedEvent>,
) -> Result<(), PlanningError> {
    let window_end = add(window_start, window_length)?;
    let schwung = schwung_von(pattern);
    let griffe = registry.blattgriffe(&pattern.notes);
    let silben = Silbenreihe::von(&pattern.notes);
    // Die Spuren des Fensters, je einmal aufgelöst.
    let mut spuren: Vec<(&ObjectId, ObjectHandle, u16)> = Vec::new();
    for (platz, note) in pattern.notes.iter().enumerate() {
        if note.start < window_start || note.start >= window_end {
            continue;
        }
        // Geschwungen wird die Stelle im Muster, nicht die im Lied: Ein Clip, der mitten im Paar anfängt, schwingt
        // wie sein Muster. Das Fenster entscheidet weiter über die notierte Stelle.
        let zeiten = notenzeiten(schwung, pattern.length, note)?;
        let at = add(output_start, sub(zeiten.start, window_start)?)?;
        if at >= ausgabe.1 || at < ausgabe.0 {
            continue;
        }
        let bekannt = spuren.iter().rev().find(|(id, ..)| *id == &note.track_id);
        let (spur, rang) = match bekannt {
            Some((_, spur, rang)) => (*spur, *rang),
            None => {
                let spur = registry.handle(&note.track_id)?;
                let rang = registry.spurrang(&note.track_id);
                spuren.push((&note.track_id, spur, rang));
                (spur, rang)
            }
        };
        let ziel = Notenplatz {
            note: match griffe {
                Some(griffe) => griffe[platz],
                None => registry.handle(&note.id)?,
            },
            spur,
            rang,
            wurf: Wurf::von(note).map(|w| w.gesaet(pattern.groove.seed)),
            silbe: silben.fuer(note),
        };
        append_note(
            note, ziel, zeiten, container, at, ausgabe, occurrence, events,
        )?;
    }
    Ok(())
}

/// Die Bahnen eines Musterfensters: Strecken auf Geräteregler, Punkte auf alles übrige.
#[allow(clippy::too_many_arguments)]
fn append_bahnen_window(
    project: &Project,
    registry: &IdRegistry,
    pattern: &Pattern,
    container: ObjectHandle,
    window_start: MusicalTime,
    window_length: MusicalTime,
    output_start: MusicalTime,
    ausgabe: (MusicalTime, MusicalTime),
    occurrence: u32,
    events: &mut Vec<UnframedEvent>,
) -> Result<(), PlanningError> {
    // Fahrten und Punkte der Bahnen nennen den Platz ihres Musters.
    let muster = if pattern.automation_ids.is_empty() {
        0
    } else {
        musterplatz(project, pattern)
    };
    for automation_id in &pattern.automation_ids {
        let lane = automation(project, automation_id)?;
        // Ein Effektregler einer Sequenzerspur fährt wie ein Geräteregler; den einer Schnittspur führt der
        // Gruppenbus.
        let fx_fahrt = lane.effect_id.is_some()
            && project.tracks.iter().any(|t| {
                t.id == lane.target_id
                    && matches!(t.content, crate::projekt::TrackContent::Instrument { .. })
            });
        if fx_fahrt || lane.effect_id.is_none() && super::ist_geraeteregler(&lane.parameter) {
            append_fahrt_window(
                registry,
                lane,
                container,
                window_start,
                window_length,
                output_start,
                ausgabe,
                occurrence,
                muster,
                events,
            )?;
            continue;
        }
        append_automation_window(
            registry,
            lane,
            container,
            window_start,
            window_length,
            output_start,
            ausgabe,
            occurrence,
            muster,
            events,
        )?;
        if lane.effect_id.is_none() && super::PEGELBAHNEN.contains(&lane.parameter.as_str()) {
            append_pegelrand(
                registry,
                lane,
                container,
                window_start,
                window_length,
                output_start,
                ausgabe,
                occurrence,
                muster,
                events,
            )?;
        }
    }
    Ok(())
}

/// Unter welchen Zahlen eine Note im Plan steht: ihr Handle, der Handle ihrer Spur und deren Rang — oder, im
/// [`Musterkompilat`], die Plätze, die dafür stehen.
#[derive(Debug, Clone, Copy)]
struct Notenplatz {
    note: ObjectHandle,
    spur: ObjectHandle,
    rang: u16,
    /// Worüber in jeder Runde gewürfelt wird.
    wurf: Option<Wurf>,
    /// Die Silbe, die sie singt, ab 1; 0: keine.
    silbe: u8,
}

/// Wo eine Note klingt: Anfang im Muster, Dauer und der Raum, in dem ihr Wirbel liegt.
#[derive(Debug, Clone, Copy)]
struct Notenzeiten {
    start: MusicalTime,
    dauer: MusicalTime,
    wirbel: MusicalTime,
}

/// Der eingeschaltete Schwung eines Musters; ausgeschaltet zählt er wie keiner.
fn schwung_von(pattern: &Pattern) -> Option<&Shuffle> {
    pattern.groove.shuffle.as_ref().filter(|s| s.on)
}

/// Verbiegt Anfang und Ende gemeinsam. Damit bleiben gebundene Töne gebunden, und ein Wirbel füllt genau den Platz, den
/// der Schwung seinem Schritt lässt.
fn notenzeiten(
    schwung: Option<&Shuffle>,
    laenge: MusicalTime,
    note: &Note,
) -> Result<Notenzeiten, PlanningError> {
    let schritt = MusicalTime::ticks(i64::from(PPQ / 4));
    let gerade = Notenzeiten {
        start: note.start,
        dauer: note.duration,
        wirbel: min_time(note.duration, schritt),
    };
    let Some(schwung) = schwung else {
        return Ok(gerade);
    };
    // Zehntausendstel statt Gleitkomma: Dieselbe Stelle ergibt in jedem Durchlauf dieselben Subticks.
    let staerke = schwung.tracks.get(&note.track_id.0).copied().unwrap_or(1.0);
    let lage = 5_000 + ((schwung.amount - 0.5) * staerke * 10_000.0).round() as i128;
    // Wer triolisch schreibt, schwingt schon.
    let triole =
        note.start.sub_tick == 0 && note.start.tick % 80 == 0 && note.start.tick % 240 != 0;
    if lage == 5_000 || triole {
        return Ok(gerade);
    }
    let bieg = |t: MusicalTime| from_units(geschwungen(units(t), schwung, lage, laenge));
    let start = bieg(note.start)?;
    Ok(Notenzeiten {
        start,
        dauer: sub(bieg(add(note.start, note.duration)?)?, start)?,
        wirbel: sub(bieg(add(note.start, gerade.wirbel)?)?, start)?,
    })
}

/// Die erste Hälfte jedes Notenpaars wird auf `lage` gedehnt, die zweite auf den Rest gestaucht. Die Paargrenzen bleiben
/// stehen, also wandert nichts über das Musterende.
fn geschwungen(t: i128, schwung: &Shuffle, lage: i128, laenge: MusicalTime) -> i128 {
    let halb = units(MusicalTime::ticks(schwung.grid.ticks()));
    let paar = 2 * halb;
    let anfang = t.div_euclid(paar) * paar;
    let laenge = units(laenge);
    // Ein halbes Paar am Ende eines ungeraden Musters hat keine zweite Hälfte.
    if anfang < laenge && anfang + paar > laenge {
        return t;
    }
    let innen = t - anfang;
    anfang
        + if innen < halb {
            innen * 2 * lage / 10_000
        } else {
            (paar * lage + (innen - halb) * 2 * (10_000 - lage)) / 10_000
        }
}

/// Stärke eines Teilschlags: im Wirbel nach seinem Verlauf, im Flam wächst sie zum letzten Schlag.
fn teilstaerke(note: &Note, schlag: u32, schlaege: u32) -> u8 {
    const LEISE: f32 = 0.35;
    let weg = schlag as f32 / (schlaege.max(2) - 1) as f32;
    let anteil = match (note.ratchet > 1, note.ratchet_shape) {
        _ if schlaege < 2 => 1.0,
        (false, _) => 0.55 + 0.45 * weg,
        (true, None) => 1.0,
        (true, Some(RatchetShape::Rising)) => LEISE + (1.0 - LEISE) * weg,
        (true, Some(RatchetShape::Falling)) => 1.0 - (1.0 - LEISE) * weg,
    };
    ((f32::from(note.velocity) * anteil).round() as u8).clamp(1, 127)
}

/// Die Ereignisse einer Note — die einzige Stelle, an der eine Note zu Anschlag und Freigabe wird.
#[allow(clippy::too_many_arguments)]
fn append_note(
    note: &Note,
    ziel: Notenplatz,
    zeiten: Notenzeiten,
    container: ObjectHandle,
    at: MusicalTime,
    ausgabe: (MusicalTime, MusicalTime),
    occurrence: u32,
    events: &mut Vec<UnframedEvent>,
) -> Result<(), PlanningError> {
    let (floor, boundary) = ausgabe;
    if at >= boundary || at < floor {
        return Ok(());
    }
    let flam = note.flam.filter(|_| note.ratchet <= 1);
    let count = flam.map_or(u32::from(note.ratchet.max(1)), |f| u32::from(f.strokes));
    let start_units = units(at);
    // Die Schläge eines Flams liegen musikalisch auf einer Stelle; ihren Abstand setzt `reindex`.
    let window_units = if flam.is_some() {
        0
    } else {
        units(zeiten.wirbel)
    };
    let full_end = min_time(add(at, zeiten.dauer)?, boundary);
    for sub_index in 0..count {
        let trigger_units = start_units + window_units * i128::from(sub_index) / i128::from(count);
        let trigger_at = from_units(trigger_units)?;
        if trigger_at >= boundary {
            break;
        }
        let next = if sub_index + 1 < count {
            from_units(start_units + window_units * i128::from(sub_index + 1) / i128::from(count))?
        } else {
            full_end
        };
        let off_at = min_time(next, full_end);
        let (on, off, mode) = match note.mode {
            NoteMode::Gate => (
                CallbackEventKind::NoteOn,
                CallbackEventKind::NoteOff,
                CallbackNoteMode::Gate,
            ),
            NoteMode::OneShot => (
                CallbackEventKind::TriggerOn,
                CallbackEventKind::TriggerOff,
                CallbackNoteMode::OneShot,
            ),
        };
        let identity = StaticIdentity {
            container,
            event: ziel.note,
            occurrence,
            sub_index: sub_index as u16,
        };
        let data = CallbackData::Note {
            pitch: note.pitch,
            velocity: teilstaerke(note, sub_index, count),
            release_velocity: note.release_velocity,
            mode,
            vor: 0,
            silbe: ziel.silbe,
            laenge: u32::try_from(sub(off_at, trigger_at)?.tick).unwrap_or(0),
        };
        let vorher = events.len();
        push(
            events,
            trigger_at,
            ORDER_START,
            identity,
            ziel.spur,
            on,
            data,
        );
        if off_at > trigger_at || flam.is_some() {
            push(events, off_at, ORDER_STOP, identity, ziel.spur, off, data);
        }
        // Die Schläge eines Wirbels teilen einen Wurf, und ein Ende gehört zu seinem Anschlag.
        for e in &mut events[vorher..] {
            e.rang = ziel.rang;
            e.template.wurf = ziel.wurf;
        }
        if let Some(f) = flam {
            // Anschlag und Ende eines Schlags; das Ende des letzten ist das der Note.
            for (e, schlag) in events[vorher..].iter_mut().zip(sub_index..) {
                if schlag < count {
                    e.ende = full_end;
                    e.flam = Some(Flamschlag {
                        schlag: schlag as u8,
                        schlaege: count as u8,
                        ms: f.ms,
                    });
                }
            }
        }
    }
    Ok(())
}

#[allow(clippy::too_many_arguments)]
fn append_automation_window(
    registry: &IdRegistry,
    lane: &AutomationLane,
    container: ObjectHandle,
    window_start: MusicalTime,
    window_length: MusicalTime,
    output_start: MusicalTime,
    ausgabe: (MusicalTime, MusicalTime),
    occurrence: u32,
    muster: u16,
    events: &mut Vec<UnframedEvent>,
) -> Result<(), PlanningError> {
    if !lane.enabled || lane.effect_id.is_some() {
        return Ok(());
    }
    let window_end = add(window_start, window_length)?;
    let target = registry.handle(&lane.target_id)?;
    let parameter = registry.parameter_handle(&lane.parameter)?;
    for point in &lane.points {
        if point.at < window_start || point.at >= window_end {
            continue;
        }
        let at = add(output_start, sub(point.at, window_start)?)?;
        if at >= ausgabe.1 || at < ausgabe.0 {
            continue;
        }
        push(
            events,
            at,
            ORDER_AUTOMATION,
            StaticIdentity {
                container,
                event: registry.handle(&point.id)?,
                occurrence,
                sub_index: 0,
            },
            target,
            CallbackEventKind::Automation,
            CallbackData::Automation {
                parameter,
                value: point.value as f32,
            },
        );
        // Der Platz des Musters: Daran erkennt der Sequenzer die Pegelbahn, die die Hand beim Loslassen ausgeschaltet
        // hat. Ein Automationsclip des Arrangements trägt 0.
        if let Some(punkt) = events.last_mut() {
            punkt.template.muster = muster;
        }
    }
    Ok(())
}

/// Das hörbare Stück eines Fensters in Musterzeit, `[lo, hi)`: die Ausgabegrenzen `ausgabe` hineingerechnet. `None`,
/// wenn nichts davon zu hören ist.
fn hoerbares_stueck(
    window_start: MusicalTime,
    window_length: MusicalTime,
    output_start: MusicalTime,
    ausgabe: (MusicalTime, MusicalTime),
) -> Result<Option<(MusicalTime, MusicalTime)>, PlanningError> {
    let (boden, decke) = ausgabe;
    if decke <= output_start {
        return Ok(None);
    }
    let lo = if boden > output_start {
        add(window_start, sub(boden, output_start)?)?
    } else {
        window_start
    };
    let bis_decke = sub(decke, output_start)?;
    let hi = if bis_decke >= window_length {
        add(window_start, window_length)?
    } else {
        add(window_start, bis_decke)?
    };
    Ok((lo < hi).then_some((lo, hi)))
}

/// Die Ränder einer Pegelbahn im Fenster ihres Musters, zu ihren Punkten dazu:
///
/// - Am Ende die Freigabe: Danach gilt wieder der Pegel der Spur, wie bei einem Geräteregler
///   ([`append_fahrt_window`]).
/// - Am angeschnittenen Anfang der Wert, der dort schon gilt: der letzte Punkt davor.
#[allow(clippy::too_many_arguments)]
fn append_pegelrand(
    registry: &IdRegistry,
    lane: &AutomationLane,
    container: ObjectHandle,
    window_start: MusicalTime,
    window_length: MusicalTime,
    output_start: MusicalTime,
    ausgabe: (MusicalTime, MusicalTime),
    occurrence: u32,
    muster: u16,
    events: &mut Vec<UnframedEvent>,
) -> Result<(), PlanningError> {
    let Some(erster) = lane.points.first().filter(|_| lane.enabled) else {
        return Ok(());
    };
    let Some((lo, hi)) = hoerbares_stueck(window_start, window_length, output_start, ausgabe)?
    else {
        return Ok(());
    };
    let target = registry.handle(&lane.target_id)?;
    let parameter = registry.parameter_handle(&lane.parameter)?;
    let mut rand = |t: MusicalTime,
                    order: u8,
                    punkt: &ObjectId,
                    sub_index: u16,
                    data: CallbackData|
     -> Result<(), PlanningError> {
        push(
            events,
            add(output_start, sub(t, window_start)?)?,
            order,
            StaticIdentity {
                container,
                event: registry.handle(punkt)?,
                occurrence,
                sub_index,
            },
            target,
            CallbackEventKind::Automation,
            data,
        );
        if let Some(neu) = events.last_mut() {
            neu.template.muster = muster;
        }
        Ok(())
    };
    if let Some(davor) = lane.points.iter().rev().find(|p| p.at <= lo)
        && davor.at < lo
    {
        rand(
            lo,
            ORDER_AUTOMATION,
            &davor.id,
            1,
            CallbackData::Automation {
                parameter,
                value: davor.value as f32,
            },
        )?;
    }
    rand(
        hi,
        ORDER_STOP,
        &erster.id,
        3,
        CallbackData::Fahrt {
            parameter,
            kurve: FAHRT_FREI,
            frames: 0,
            von: 0.0,
            bis: 0.0,
            t0: 0.0,
            t1: 0.0,
        },
    )
}

/// Die Kurve des linken Punkts als Zahl der Fahrt.
fn fahrtkurve(wort: &str) -> u8 {
    match crate::projekt::automation::Kurve::aus(wort) {
        crate::projekt::automation::Kurve::Linear => FAHRT_LINEAR,
        crate::projekt::automation::Kurve::Gehalten => FAHRT_GEHALTEN,
        crate::projekt::automation::Kurve::Exponentiell => FAHRT_EXPONENTIELL,
    }
}

/// Eine Musterbahn auf einen Geräteregler als Strecken.
///
/// Statt eines Punktwerts je Stützpunkt entsteht je Paar benachbarter Punkte eine
/// `Fahrt`, beschnitten auf das Fenster; der Callback fährt sie im Kontrolltakt
/// (`audio/sequenzer/fahrten.rs`).
#[allow(clippy::too_many_arguments)]
pub(super) fn append_fahrt_window(
    registry: &IdRegistry,
    lane: &AutomationLane,
    container: ObjectHandle,
    window_start: MusicalTime,
    window_length: MusicalTime,
    output_start: MusicalTime,
    ausgabe: (MusicalTime, MusicalTime),
    occurrence: u32,
    muster: u16,
    events: &mut Vec<UnframedEvent>,
) -> Result<(), PlanningError> {
    let (Some(erster), Some(letzter)) = (lane.points.first(), lane.points.last()) else {
        return Ok(());
    };
    if !lane.enabled {
        return Ok(());
    }
    let Some((lo, hi)) = hoerbares_stueck(window_start, window_length, output_start, ausgabe)?
    else {
        return Ok(());
    };
    let target = registry.handle(&lane.target_id)?;
    let parameter = registry.parameter_handle(&super::bindung::bahnname(lane))?;
    let abbild = |t: MusicalTime| -> Result<MusicalTime, PlanningError> {
        add(output_start, sub(t, window_start)?)
    };
    let identitaet = |punkt: &ObjectId, sub_index: u16| -> Result<StaticIdentity, PlanningError> {
        Ok(StaticIdentity {
            container,
            event: registry.handle(punkt)?,
            occurrence,
            sub_index,
        })
    };
    let mut strecke = |anfang: MusicalTime,
                       ende: MusicalTime,
                       order: u8,
                       identity: StaticIdentity,
                       data: CallbackData|
     -> Result<(), PlanningError> {
        let at = abbild(anfang)?;
        events.push(UnframedEvent {
            at,
            ende: abbild(ende)?,
            order,
            rang: 0,
            flam: None,
            template: EventTemplate {
                identity,
                target,
                kind: CallbackEventKind::Automation,
                data,
                muster,
                wurf: None,
            },
        });
        Ok(())
    };
    let stehend = |wert: f64| CallbackData::Fahrt {
        parameter,
        kurve: FAHRT_LINEAR,
        frames: 0,
        von: wert as f32,
        bis: wert as f32,
        t0: 1.0,
        t1: 1.0,
    };
    // Vor dem ersten Punkt: dessen Wert. Hinter dem letzten: dessen Wert.
    if lo < erster.at {
        strecke(
            lo,
            lo,
            ORDER_AUTOMATION,
            identitaet(&erster.id, 1)?,
            stehend(erster.value),
        )?;
    } else if lo >= letzter.at {
        strecke(
            lo,
            lo,
            ORDER_AUTOMATION,
            identitaet(&letzter.id, 2)?,
            stehend(letzter.value),
        )?;
    }
    // Je Paar benachbarter Punkte die Strecke, beschnitten auf [lo, hi).
    for paar in lane.points.windows(2) {
        let (a, b) = (&paar[0], &paar[1]);
        let anfang = max_time(a.at, lo);
        let ende = min_time(b.at, hi);
        if anfang >= ende {
            continue;
        }
        // t0/t1 als Anteil der ganzen Strecke, in Subticks gerechnet.
        let spanne = (units(b.at) - units(a.at)) as f64;
        let anteil = |t: MusicalTime| -> f32 {
            if spanne <= 0.0 {
                1.0
            } else {
                ((units(t) - units(a.at)) as f64 / spanne).clamp(0.0, 1.0) as f32
            }
        };
        strecke(
            anfang,
            ende,
            ORDER_AUTOMATION,
            identitaet(&a.id, 0)?,
            CallbackData::Fahrt {
                parameter,
                kurve: fahrtkurve(&a.curve),
                frames: 0,
                von: a.value as f32,
                bis: b.value as f32,
                t0: anteil(anfang),
                t1: anteil(ende),
            },
        )?;
    }
    // Die Freigabe am Ende des hörbaren Fensters (vor jeder Strecke desselben Frames).
    strecke(
        hi,
        hi,
        ORDER_STOP,
        identitaet(&erster.id, 3)?,
        CallbackData::Fahrt {
            parameter,
            kurve: FAHRT_FREI,
            frames: 0,
            von: 0.0,
            bis: 0.0,
            t0: 0.0,
            t1: 0.0,
        },
    )
}

fn push(
    events: &mut Vec<UnframedEvent>,
    at: MusicalTime,
    order: u8,
    identity: StaticIdentity,
    target: ObjectHandle,
    kind: CallbackEventKind,
    data: CallbackData,
) {
    events.push(UnframedEvent {
        at,
        ende: at,
        order,
        rang: 0,
        flam: None,
        template: EventTemplate {
            identity,
            target,
            kind,
            data,
            muster: 0,
            wurf: None,
        },
    });
}

fn pattern<'a>(project: &'a Project, id: &ObjectId) -> Result<&'a Pattern, PlanningError> {
    project
        .patterns
        .iter()
        .find(|value| &value.id == id)
        .ok_or_else(|| PlanningError::MissingObject(id.0.clone()))
}

fn arrangement<'a>(project: &'a Project, id: &ObjectId) -> Result<&'a Arrangement, PlanningError> {
    project
        .arrangements
        .iter()
        .find(|value| &value.id == id)
        .ok_or_else(|| PlanningError::MissingObject(id.0.clone()))
}

fn track<'a>(project: &'a Project, id: &ObjectId) -> Result<&'a Track, PlanningError> {
    project
        .tracks
        .iter()
        .find(|value| &value.id == id)
        .ok_or_else(|| PlanningError::MissingObject(id.0.clone()))
}

fn automation<'a>(
    project: &'a Project,
    id: &ObjectId,
) -> Result<&'a AutomationLane, PlanningError> {
    project
        .automation
        .iter()
        .find(|value| &value.id == id)
        .ok_or_else(|| PlanningError::MissingObject(id.0.clone()))
}

#[cfg(test)]
#[path = "kompilat_tests.rs"]
mod kompilat_tests;

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::bearbeitung::{Strukturwunsch, strukturieren};
    use crate::projekt::migration;
    use serde_json::json;

    const RATE: u32 = 48_000;

    /// Starts am selben Frame in Spurreihenfolge: Hat offen und Hat geschlossen
    /// eines Kerberos schlagen am selben Frame an; die geschlossene liegt im Rack hinter
    /// der offenen und muss darum auch im Plan hinter ihr stehen, damit sie die offene
    /// abwürgt.
    #[test]
    fn starts_am_selben_frame_stehen_in_spurreihenfolge() {
        let mut p = migration::migrate(
            &json!({"bpm":120.0,"laeuft":true,"stimmen":4,"muster":[[true],[],[],[true]]}),
            "spurfolge",
        )
        .unwrap();
        let e = crate::projekt::geraete::tat(
            &mut p,
            &json!({"tat":"geraetAnlegen","art":"analogdrums","besitzer":"global"}),
            0x4f2a_9c1e,
        )
        .unwrap();
        let spur = |rolle: &str| {
            ObjectId(
                e.felder["spuren"]
                    .as_array()
                    .unwrap()
                    .iter()
                    .find(|s| s["name"] == rolle)
                    .and_then(|s| s["id"].as_str())
                    .unwrap_or_else(|| panic!("Spur {rolle}"))
                    .into(),
            )
        };
        let (offen, zu) = (spur("Hat offen"), spur("Hat geschlossen"));
        let muster = p
            .global_sequencer
            .as_ref()
            .unwrap()
            .state
            .selected_pattern_id
            .clone();
        let m = p.patterns.iter_mut().find(|m| m.id == muster).unwrap();
        let vorlage = m.notes[0].clone();
        for (id, track) in [("note:a-zu", &zu), ("note:z-offen", &offen)] {
            let mut n = vorlage.clone();
            n.id = ObjectId(id.into());
            n.track_id = track.clone();
            n.start = MusicalTime::ticks(0);
            n.pitch = 36;
            m.notes.push(n);
        }
        let plan = compile_project(&p, RATE).unwrap();
        let reg = &plan.registry;
        let (h_offen, h_zu) = (reg.handle(&offen).unwrap(), reg.handle(&zu).unwrap());
        let seq = plan.global_sequencer.as_ref().unwrap();
        let reihe: Vec<ObjectHandle> = seq
            .events
            .iter()
            .filter(|ev| ev.frame == 0 && ev.order == ORDER_START)
            .map(|ev| ev.template.target)
            .filter(|t| *t == h_offen || *t == h_zu)
            .collect();
        assert_eq!(reihe, [h_offen, h_zu], "Hat offen vor Hat geschlossen");
        // Und die alten Spuren davor, in ihrer Reihenfolge.
        let spuren = &p.global_sequencer.as_ref().unwrap().track_ids;
        let rang = |t: ObjectHandle| {
            spuren
                .iter()
                .position(|id| reg.handle(id).unwrap() == t)
                .unwrap()
        };
        let alle: Vec<usize> = seq
            .events
            .iter()
            .filter(|ev| ev.frame == 0 && ev.order == ORDER_START)
            .map(|ev| rang(ev.template.target))
            .collect();
        let mut sortiert = alle.clone();
        sortiert.sort();
        assert_eq!(alle, sortiert, "alle Starts am Frame 0 in Spurreihenfolge");
    }

    /// Acht Sechzehntel auf einer Spur, 120 BPM: ein Schritt ist genau 6000 Frames lang.
    fn sechzehntel(name: &str, tempo: f64, aendern: impl Fn(usize, &mut Note)) -> Project {
        let mut p = migration::migrate(
            &json!({"bpm":tempo,"laeuft":true,"stimmen":4,
                "muster":[[true,true,true,true,true,true,true,true],[],[],[]]}),
            name,
        )
        .unwrap();
        let muster = p.patterns.iter_mut().find(|m| !m.notes.is_empty()).unwrap();
        for (i, note) in muster.notes.iter_mut().enumerate() {
            note.mode = NoteMode::Gate;
            aendern(i, note);
        }
        p
    }

    fn schwinge(p: &mut Project, an: bool, amount: f64, grid: crate::projekt::ShuffleGrid) {
        for m in &mut p.patterns {
            m.groove.shuffle = Some(Shuffle {
                on: an,
                amount,
                grid,
                tracks: Default::default(),
            });
        }
    }

    /// Frame und Stärke jedes Anschlags (oder Endes) der Kick.
    fn anschlaege(p: &Project, order: u8) -> Vec<(u64, u8)> {
        compile_project(p, RATE)
            .unwrap()
            .global_sequencer
            .unwrap()
            .events
            .iter()
            .filter(|e| e.order == order)
            .filter_map(|e| match e.template.data {
                CallbackData::Note { velocity, .. } => Some((e.frame, velocity)),
                _ => None,
            })
            .collect()
    }

    fn frames(p: &Project, order: u8) -> Vec<u64> {
        anschlaege(p, order).into_iter().map(|(f, _)| f).collect()
    }

    #[test]
    fn schwung_verschiebt_jede_zweite_stelle_und_haelt_die_toene_gebunden() {
        use crate::projekt::ShuffleGrid::{Eighth, Sixteenth};
        let gerade = sechzehntel("schwung-stelle", 120.0, |_, _| {});
        let mut p = gerade.clone();
        schwinge(&mut p, true, 0.75, Sixteenth);
        let starts = frames(&p, ORDER_START);
        assert_eq!(
            starts,
            [0, 9000, 12000, 21000, 24000, 33000, 36000, 45000],
            "75 % rücken jede zweite Sechzehntel auf drei Viertel des Paars"
        );
        // Jeder Ton endet, wo der nächste anfängt: Was gebunden notiert ist, klingt gebunden.
        assert_eq!(frames(&p, ORDER_STOP)[..7], starts[1..]);
        schwinge(&mut p, true, 0.75, Eighth);
        assert_eq!(
            frames(&p, ORDER_START)[..5],
            [0, 9000, 18000, 21000, 24000],
            "auf Achteln wandert die Zählzeit und, und die Sechzehntel dazwischen gehen mit"
        );

        let alles = |p: &Project| {
            compile_project(p, RATE)
                .unwrap()
                .global_sequencer
                .unwrap()
                .events
        };
        let vorher = alles(&gerade);
        for (an, amount) in [(false, 0.75), (true, 0.5)] {
            schwinge(&mut p, an, amount, Sixteenth);
            assert_eq!(alles(&p), vorher, "an={an} amount={amount}");
        }
        let mut alt = gerade.clone();
        for m in &mut alt.patterns {
            m.groove.swing = 0.7;
        }
        assert_eq!(alles(&alt), vorher, "gespeicherte Altwerte bleiben stumm");
        let text = serde_json::to_string(&gerade).unwrap();
        for feld in ["shuffle", "ratchetShape", "flam"] {
            assert!(
                !text.contains(feld),
                "{feld} steht erst da, wenn es gesetzt ist"
            );
        }
    }

    #[test]
    fn schwung_folgt_der_stelle_im_muster_der_spur_und_laesst_triolen() {
        use crate::projekt::ShuffleGrid::Sixteenth;
        // Nur die sechste Sechzehntel: Sie ist die erste Note der Liste und trotzdem eine ungerade Stelle.
        let mut p = sechzehntel("schwung-luecke", 120.0, |_, _| {});
        for m in &mut p.patterns {
            m.notes.retain(|n| n.start == MusicalTime::ticks(5 * 240));
        }
        schwinge(&mut p, true, 0.75, Sixteenth);
        assert_eq!(frames(&p, ORDER_START), [33_000]);
        let spur = p
            .patterns
            .iter()
            .find_map(|m| m.notes.first())
            .unwrap()
            .track_id
            .0
            .clone();
        for (anteil, frame) in [(0.0, 30_000), (0.5, 31_500)] {
            for m in &mut p.patterns {
                let s = m.groove.shuffle.as_mut().unwrap();
                s.tracks.insert(spur.clone(), anteil);
            }
            assert_eq!(frames(&p, ORDER_START), [frame], "Spuranteil {anteil}");
        }

        let mut triolen = sechzehntel("schwung-triole", 120.0, |i, n| {
            n.start = MusicalTime::ticks(i as i64 * 160);
            n.duration = MusicalTime::ticks(160);
        });
        let gerade = frames(&triolen, ORDER_START);
        schwinge(&mut triolen, true, 0.75, Sixteenth);
        assert_eq!(frames(&triolen, ORDER_START), gerade);
    }

    #[test]
    fn schwung_flam_haelt_millisekunden_und_der_wirbel_seinen_verlauf() {
        use crate::projekt::{Flam, ShuffleGrid::Sixteenth};
        for tempo in [120.0, 174.0] {
            let p = sechzehntel("schwung-flam", tempo, |_, n| {
                n.velocity = 120;
                n.flam = (n.start.tick == 0).then_some(Flam { strokes: 3, ms: 20 });
            });
            let starts = anschlaege(&p, ORDER_START);
            assert_eq!(
                starts[..3],
                [(0, 66), (960, 93), (1920, 120)],
                "20 ms bei {tempo} BPM"
            );
            // Kein Schlag bleibt hängen: So viele Enden wie Anschläge, jedes hinter seinem Anschlag.
            let enden = frames(&p, ORDER_STOP);
            assert_eq!(enden.len(), starts.len());
            assert_eq!(enden[..2], [960, 1920]);
        }
        // Eine Note, die kürzer ist als ihr Flam, rückt ihn zusammen.
        let kurz = sechzehntel("schwung-flam-kurz", 120.0, |_, n| {
            n.duration = MusicalTime::ticks(10);
            n.flam = Some(Flam { strokes: 3, ms: 60 });
        });
        assert_eq!(frames(&kurz, ORDER_START)[..3], [0, 124, 248]);
        assert_eq!(frames(&kurz, ORDER_STOP)[..3], [124, 248, 250]);

        let wirbel = |shape| {
            let mut p = sechzehntel("schwung-wirbel", 120.0, |_, n| {
                n.velocity = 120;
                n.ratchet = 3;
                n.ratchet_shape = shape;
            });
            schwinge(&mut p, true, 0.75, Sixteenth);
            anschlaege(&p, ORDER_START)[..6].to_vec()
        };
        assert_eq!(
            wirbel(None),
            [
                (0, 120),
                (3000, 120),
                (6000, 120),
                (9000, 120),
                (10_000, 120),
                (11_000, 120)
            ],
            "der Wirbel füllt den Platz, den der Schwung seinem Schritt lässt"
        );
        let staerken = |v: Vec<(u64, u8)>| v[..3].iter().map(|x| x.1).collect::<Vec<_>>();
        assert_eq!(staerken(wirbel(Some(RatchetShape::Rising))), [42, 81, 120]);
        assert_eq!(staerken(wirbel(Some(RatchetShape::Falling))), [120, 81, 42]);
    }

    /// Zwei Audioclips auf zwei Spuren — flach, wie die Schnittseite sie legt.
    fn flaches_projekt(name: &str) -> Project {
        migration::migrate(
            &json!({
                "v": 2,
                "tempo": 120.0,
                "spuren": [{ "name": "A" }, { "name": "B" }],
                "clips": [
                    { "id": "eins", "pfad": "a.wav", "spur": 0, "startTakt": 1.0, "laengeTakte": 2.0 },
                    { "id": "zwei", "pfad": "b.wav", "spur": 1, "startTakt": 2.0, "laengeTakte": 1.0 }
                ]
            }),
            name,
        )
        .expect("Testprojekt")
    }

    /// Was klingt: alles ausser der Klammer des Gruppenclips, mit dem Frame,
    /// der Art und der Quelle dahinter. Handles wandern beim Gruppieren
    /// (ein Arrangement und ein Clip kommen dazu), Kennungen nicht.
    fn klang(plan: &TimelinePlan, registry: &IdRegistry) -> Vec<(u64, u8, String, String)> {
        plan.events
            .iter()
            .filter(|event| {
                !matches!(
                    event.template.data,
                    CallbackData::Clip {
                        kind: CallbackClipKind::Arrangement,
                        ..
                    }
                )
            })
            .map(|event| {
                let quelle = match event.template.data {
                    CallbackData::Clip { resource, .. } => {
                        registry.kennung(resource).unwrap().0.clone()
                    }
                    _ => String::new(),
                };
                (
                    event.frame,
                    event.order,
                    format!("{:?}", event.template.kind),
                    quelle,
                )
            })
            .collect()
    }

    fn gruppiere(projekt: &mut Project, name: &str) {
        let clips: Vec<ObjectId> = projekt.clips.iter().map(|clip| clip.id.clone()).collect();
        strukturieren(
            projekt,
            &Strukturwunsch::Gruppieren {
                clips,
                name: name.into(),
            },
        )
        .expect("gruppieren");
    }

    #[test]
    fn gruppiert_klingt_wie_flach() {
        let flach = flaches_projekt("flach");
        let mut gruppiert = flach.clone();
        gruppiere(&mut gruppiert, "Teil A");

        let plan_flach = compile_project(&flach, RATE).expect("flach uebersetzbar");
        let plan_gruppe = compile_project(&gruppiert, RATE).expect("gruppiert uebersetzbar");
        let links = klang(&plan_flach.global_arrangement, &plan_flach.registry);
        let rechts = klang(&plan_gruppe.global_arrangement, &plan_gruppe.registry);
        assert_eq!(links.len(), 4, "zwei Clips, Anfang und Ende");
        assert_eq!(links, rechts, "Gruppieren aendert nicht, was klingt");

        // Kontrolle: Die Klammer des Gruppenclips ist da, und nur sie.
        assert_eq!(
            plan_gruppe.global_arrangement.event_count()
                - plan_flach.global_arrangement.event_count(),
            2
        );
        // Kontrolle 2: Ein verschobener Abschnitt klingt eben nicht gleich.
        let mut verschoben = gruppiert.clone();
        let gruppe = verschoben
            .clips
            .iter()
            .find(|clip| matches!(clip.content, ClipContent::Arrangement { .. }))
            .map(|clip| clip.id.clone())
            .expect("Gruppenclip");
        strukturieren(
            &mut verschoben,
            &Strukturwunsch::Trimmen {
                clip: gruppe,
                start: MusicalTime::ticks(3840 * 2),
                duration: MusicalTime::ticks(3840),
            },
        )
        .expect("trimmen");
        let plan_trim = compile_project(&verschoben, RATE).expect("uebersetzbar");
        assert_ne!(
            links,
            klang(&plan_trim.global_arrangement, &plan_trim.registry)
        );
    }

    /// Aeusseres Trimmen veraendert den Ausschnitt: Der Abschnitt faengt
    /// spaeter an, sein Inhalt laeuft an derselben Stelle weiter, und die
    /// Audioquelle springt um genau den abgeschnittenen Kopf.
    #[test]
    fn trimmen_verschiebt_den_quellzeiger() {
        let mut projekt = flaches_projekt("trim");
        gruppiere(&mut projekt, "Teil");
        let gruppe = projekt
            .clips
            .iter()
            .find(|clip| matches!(clip.content, ClipContent::Arrangement { .. }))
            .map(|clip| clip.id.clone())
            .expect("Gruppenclip");
        // Ein Takt spaeter anfangen: 4 Viertel bei 120 BPM sind 2,0 s.
        strukturieren(
            &mut projekt,
            &Strukturwunsch::Trimmen {
                clip: gruppe,
                start: MusicalTime::ticks(3840 * 2),
                duration: MusicalTime::ticks(3840),
            },
        )
        .expect("trimmen");
        let plan = compile_project(&projekt, RATE).expect("uebersetzbar");
        let fenster: Vec<&ResourceWindowRequest> = plan
            .resource_windows
            .iter()
            .filter(|fenster| fenster.source_start.0 > 0.0)
            .collect();
        assert_eq!(fenster.len(), 1, "genau ein Clip wird vorn beschnitten");
        assert!(
            (fenster[0].source_start.0 - 2.0).abs() < 1e-6,
            "Quellzeiger {:.6} s statt 2,0 s",
            fenster[0].source_start.0
        );
    }

    /// Zwei Wiederholungen ergeben denselben Inhalt zweimal — und keine
    /// zwei Ereignisse mit derselben Identitaet.
    #[test]
    fn wiederholung_verdoppelt_und_bleibt_unterscheidbar() {
        let mut projekt = flaches_projekt("wiederholung");
        gruppiere(&mut projekt, "Teil");
        let einfach = compile_project(&projekt, RATE).expect("uebersetzbar");
        let vorher = klang(&einfach.global_arrangement, &einfach.registry).len();

        for clip in &mut projekt.clips {
            if let ClipContent::Arrangement { repeats, .. } = &mut clip.content {
                *repeats = 2;
            }
            if matches!(clip.content, ClipContent::Arrangement { .. }) {
                clip.duration = MusicalTime::ticks(3840 * 4);
            }
        }
        if let Some(root) = projekt
            .arrangements
            .iter_mut()
            .find(|a| a.id == projekt.root_arrangement_id)
        {
            root.length = MusicalTime::ticks(3840 * 5);
        }
        projekt.validate().expect("gueltig");
        let doppelt = compile_project(&projekt, RATE).expect("uebersetzbar");
        let nachher = klang(&doppelt.global_arrangement, &doppelt.registry);
        assert_eq!(nachher.len(), vorher * 2);

        // Anfang und Ende teilen sich eine Identitaet — das ist ihr Zweck.
        // Zwei ANFAENGE mit derselben waeren der Fehler, den die laufende
        // Instanznummer verhindert.
        let mut anfaenge: Vec<StaticIdentity> = doppelt
            .global_arrangement
            .events
            .iter()
            .filter(|event| event.template.kind == CallbackEventKind::ClipStart)
            .map(|event| event.template.identity)
            .collect();
        let gesamt = anfaenge.len();
        assert_eq!(
            gesamt, 5,
            "zwei Wiederholungen mal zwei Clips plus eine Klammer"
        );
        anfaenge.sort();
        anfaenge.dedup();
        assert_eq!(
            anfaenge.len(),
            gesamt,
            "jeder Anfang hat seine eigene Identitaet"
        );
    }
    #[test]
    fn lokaler_warp_rechnet_den_gruppenkopfschnitt_mit_dem_render_mapper() {
        let mut p = flaches_projekt("gruppenmapper");
        if let ClipContent::Audio { warp, .. } = &mut p.clips[0].content {
            warp.enabled = true;
            warp.context = Some(crate::schnitt_warp::WarpKontext {
                punkte: vec![
                    crate::schnitt_warp::WarpPunkt {
                        quelle_s: 0.0,
                        takt: 0.0,
                    },
                    crate::schnitt_warp::WarpPunkt {
                        quelle_s: 2.1,
                        takt: 1.0,
                    },
                    crate::schnitt_warp::WarpPunkt {
                        quelle_s: 4.0,
                        takt: 2.0,
                    },
                ],

                phase_takt: Some(0.0),
            });
        }
        gruppiere(&mut p, "Warpgruppe");
        let gruppe = p
            .clips
            .iter()
            .find(|c| matches!(c.content, ClipContent::Arrangement { .. }))
            .unwrap()
            .id
            .clone();
        strukturieren(
            &mut p,
            &Strukturwunsch::Trimmen {
                clip: gruppe,
                start: MusicalTime::ticks(3840 * 2),
                duration: MusicalTime::ticks(3840),
            },
        )
        .unwrap();
        let plan = compile_project(&p, RATE).unwrap();
        let w = plan
            .resource_windows
            .iter()
            .find(|w| w.source_start.0 > 0.0)
            .unwrap();
        assert!(
            (w.source_start.0 - 2.1).abs() < 1e-9,
            "Marker statt alter globaler ratio: {}",
            w.source_start.0
        );
        assert!((w.source_end.0 - 4.0).abs() < 1e-9);
    }
    #[test]
    fn lokaler_warp_nach_tempowechsel_wird_am_tatsaechlichen_instanztempo_geprueft() {
        let mut p = flaches_projekt("tempo-instanz");
        p.tempo.0[0].bpm = 90.0;
        p.tempo.0.push(crate::projekt::zeit::TempoPoint {
            at: MusicalTime::ticks(3840 * 4),
            bpm: 120.0,
        });
        p.clips[0].start = MusicalTime::ticks(3840 * 4);
        p.arrangements[0].length = MusicalTime::ticks(3840 * 6);
        let context = crate::schnitt_warp::WarpKontext {
            punkte: vec![
                crate::schnitt_warp::WarpPunkt {
                    quelle_s: 0.0,
                    takt: 0.0,
                },
                crate::schnitt_warp::WarpPunkt {
                    quelle_s: 2.1,
                    takt: 1.0,
                },
                crate::schnitt_warp::WarpPunkt {
                    quelle_s: 4.0,
                    takt: 2.0,
                },
            ],

            phase_takt: Some(0.0),
        };
        if let ClipContent::Audio { warp, .. } = &mut p.clips[0].content {
            warp.enabled = true;
            warp.context = Some(context.clone());
        }
        assert!(
            crate::schnitt_warp::WarpAbbildung::neu(&context, 90.0, 1.0).is_err(),
            "Kontrolle: geratenes erstes Projekttempo weist diesen gültigen Instanzwarp ab"
        );
        let plan = compile_project(&p, RATE).expect("der Clip klingt nach dem Wechsel bei 120 BPM");
        assert_eq!(plan.resource_windows.len(), 2);
    }
    #[test]
    fn lokaler_warp_split_nach_innerem_tempowechsel_behaelt_den_urspruenglichen_mapper() {
        use crate::schnitt_warp::{WarpAbbildung, WarpKontext, WarpPunkt};
        let mut p = flaches_projekt("inneres-tempo-split");
        p.clips[0].start = MusicalTime::ZERO;
        p.tempo.0.push(crate::projekt::zeit::TempoPoint {
            at: MusicalTime::ticks(3840),
            bpm: 110.0,
        });
        let uhr =
            crate::projekt::schnittuhr::SchnittUhr::neu(p.tempo.0[0].bpm, Some(&p.tempo)).unwrap();
        let context = WarpKontext {
            phase_takt: Some(0.0),
            punkte: vec![
                WarpPunkt {
                    quelle_s: 0.0,
                    takt: 0.0,
                },
                WarpPunkt {
                    quelle_s: 4.0,
                    takt: 2.0,
                },
            ],
        };
        let zeit = |takt: f64| uhr.sekunden(takt);
        assert_eq!(
            zeit(-0.5).unwrap(),
            -120.0 / p.tempo.0[0].bpm,
            "Kontextursprung setzt erstes Tempo linear fort"
        );
        let map = WarpAbbildung::neu_mit_zeiten(&context, 1.0, zeit).unwrap();
        let original = p.clips[0].clone();
        p.clips.remove(0);
        let grenzen = [0.0, 0.75, 1.25, 2.0];
        for n in 0..3 {
            let von = grenzen[n];
            let bis = grenzen[n + 1];
            let mut c = original.clone();
            c.id = ObjectId(format!("inneres-stueck-{n}"));
            c.start = MusicalTime::from_quarters(von * 4.0).unwrap();
            c.duration = MusicalTime::from_quarters((bis - von) * 4.0).unwrap();
            let qvon = map.quellzeit(zeit(von).unwrap());
            let qbis = map.quellzeit(zeit(bis).unwrap());
            if let ClipContent::Audio {
                source_start,
                source_duration,
                warp,
                ..
            } = &mut c.content
            {
                *source_start = SourceTime(qvon);
                *source_duration = SourceTime(qbis - qvon);
                warp.enabled = true;
                let mut k = context.clone();
                k.phase_takt = Some(von);
                warp.context = Some(k);
            }
            p.clips.push(c);
        }
        let mut manipuliert = p.clone();
        let mitte = manipuliert
            .clips
            .iter()
            .position(|c| c.id.0 == "inneres-stueck-1")
            .unwrap();
        if let ClipContent::Audio { warp, .. } = &mut manipuliert.clips[mitte].content {
            warp.context.as_mut().unwrap().phase_takt = Some(0.77);
        }
        assert!(
            compile_project(&manipuliert, RATE).is_err(),
            "eine geänderte Phase darf denselben Quellstart nicht still verschieben"
        );
        let plan = compile_project(&p, RATE).unwrap();
        let mittlere_id = ObjectId("inneres-stueck-1".into());
        let handle = plan.registry.handle(&mittlere_id).unwrap();
        let w = plan
            .resource_windows
            .iter()
            .find(|w| w.clip == handle)
            .unwrap();
        let erwartet = map.quellzeit(zeit(1.25).unwrap());
        assert!(
            (w.source_end.0 - erwartet).abs() < 1e-9,
            "phasenfester Mapper nach Split: {} gegen {}",
            w.source_end.0,
            erwartet
        );
        let q = map.quellzeit(zeit(0.75).unwrap());
        let falsch = context.takt_an_quelle(q).unwrap();
        assert!(
            (falsch - 0.75).abs() > 0.02,
            "Kontrolle: Quelle→Takt wäre hier falsch"
        );
        let mut alt = context.clone();
        alt.phase_takt = None;
        let ursprung = alt.uhrursprung_takt(0.75, q, zeit).unwrap();
        assert!(
            ursprung.abs() < 1e-9,
            "Altformat invertiert dieselbe echte Clock"
        );
        for c in &mut p.clips {
            if let ClipContent::Audio { warp, .. } = &mut c.content
                && let Some(k) = &mut warp.context
            {
                k.phase_takt = None;
            }
        }
        let altplan = compile_project(&p, RATE).unwrap();
        let handle = altplan.registry.handle(&mittlere_id).unwrap();
        let altw = altplan
            .resource_windows
            .iter()
            .find(|w| w.clip == handle)
            .unwrap();
        assert!(
            (altw.source_end.0 - erwartet).abs() < 1e-8,
            "Legacy ist keine lineare Quellinferenz"
        );
    }

    #[test]
    fn gleichzeitige_klammern_sind_parent_kind_gerecht_trotz_umgekehrter_ids() {
        let mut p = crate::projekt::navigation::tests::testprojekt();
        p.clips[0].id = ObjectId("z-parent".into());
        p.clips[0].start = MusicalTime::ZERO;
        p.clips[0].duration = MusicalTime::ticks(2400);
        p.clips[0].content = ClipContent::Arrangement {
            arrangement_id: ObjectId("mitte".into()),
            offset: MusicalTime::ZERO,
            repeats: 1,
        };
        p.clips[1].id = ObjectId("a-child".into());
        p.clips[1].start = MusicalTime::ZERO;
        p.clips[1].content = ClipContent::Arrangement {
            arrangement_id: ObjectId("innen".into()),
            offset: MusicalTime::ZERO,
            repeats: 1,
        };
        p.clips[3].start = MusicalTime::ZERO;
        p.clips[3].duration = MusicalTime::ticks(2400);
        p.patterns[0].notes[0].start = MusicalTime::ZERO;
        p.patterns[0].notes[0].duration = MusicalTime::ticks(2400);
        let plan = compile_project(&p, RATE).unwrap();
        let beschreibe = |event: &IndexedEvent| -> String {
            match event.template.data {
                CallbackData::Clip {
                    kind: CallbackClipKind::Arrangement,
                    resource,
                    ..
                } => format!(
                    "{:?}:{}",
                    event.template.kind,
                    plan.registry.kennung(resource).unwrap().0
                ),
                CallbackData::Clip {
                    kind: CallbackClipKind::Pattern,
                    ..
                } => format!("{:?}:pattern", event.template.kind),
                _ => format!("{:?}", event.template.kind),
            }
        };
        let starts: Vec<_> = plan
            .global_arrangement
            .events
            .iter()
            .filter(|e| e.frame == 0 && !matches!(e.template.kind, CallbackEventKind::Automation))
            .map(beschreibe)
            .collect();
        assert_eq!(
            starts,
            [
                "ClipStart:mitte",
                "ClipStart:innen",
                "ClipStart:pattern",
                "NoteOn"
            ]
        );
        let ende = plan
            .global_arrangement
            .frame_at(MusicalTime::ticks(2400))
            .unwrap();
        let stops: Vec<_> = plan
            .global_arrangement
            .events
            .iter()
            // Die Pegelbahn des Musters gibt hier ihre Spur frei.
            .filter(|e| {
                e.frame == ende && !matches!(e.template.kind, CallbackEventKind::Automation)
            })
            .map(beschreibe)
            .collect();
        assert_eq!(
            stops,
            [
                "NoteOff",
                "ClipStop:pattern",
                "ClipStop:innen",
                "ClipStop:mitte"
            ]
        );
    }

    #[test]
    fn vorhoerplan_verwendet_loopphase_gruppenfenster_und_tempo_unveraendert() {
        use crate::projekt::navigation::{self, Instanzschritt};
        use crate::projekt::noten::{Noteninstanz, Notenziel};
        let mut p = navigation::tests::testprojekt();
        let clip = p
            .clips
            .iter_mut()
            .find(|c| c.id.0 == "patternclip")
            .unwrap();
        let ClipContent::Pattern {
            loop_length, phase, ..
        } = &mut clip.content
        else {
            panic!()
        };
        *loop_length = Some(MusicalTime::ticks(480));
        *phase = MusicalTime::ticks(60);
        p.tempo.0.push(crate::projekt::zeit::TempoPoint {
            at: MusicalTime::ticks(1000),
            bpm: 90.0,
        });
        let ziel = Notenziel {
            muster: ObjectId("muster".into()),
            instanz: Some(Noteninstanz {
                pfad: vec![
                    Instanzschritt {
                        clip: ObjectId("aussen".into()),
                        wiederholung: 0,
                    },
                    Instanzschritt {
                        clip: ObjectId("gruppe".into()),
                        wiederholung: 0,
                    },
                ],
                clip: ObjectId("patternclip".into()),
            }),
        };
        let daten = serde_json::to_vec(&p).unwrap();
        let preview = compile_pattern_preview(&p, &ziel, None, 48_000).unwrap();
        // Außenclip beginnt bei 1000; die innere Gruppe bei 900 und das
        // rohe Blatt bei 800. Der tatsächliche Schnittboden ist max=1000.
        assert_eq!(preview.range.start, MusicalTime::ticks(1000));
        assert_eq!(preview.tracks[0].id.0, "instrument");
        assert_eq!(
            preview.tracks[0],
            p.tracks
                .iter()
                .find(|t| t.id.0 == "instrument")
                .unwrap()
                .clone()
        );
        let voll = compile_project(&p, 48_000).unwrap();
        let start = preview.timeline.frame_at(preview.range.start).unwrap();
        let frames = u32::try_from(preview.frames).unwrap();
        let mut a = super::super::BlockPlanner::new(preview.timeline).unwrap();
        let mut b = super::super::BlockPlanner::new(voll.global_arrangement).unwrap();
        b.seek(MusicalTime::ticks(1000)).unwrap();
        let mut pa = super::super::CallbackPayload::with_capacity(128);
        let mut pb = super::super::CallbackPayload::with_capacity(128);
        a.plan_block(0, frames, &mut pa).unwrap();
        b.plan_block(0, frames, &mut pb).unwrap();
        let note = voll.registry.handle(&ObjectId("note".into())).unwrap();
        let notes = |p: &super::super::CallbackPayload| {
            p.events()
                .iter()
                .filter(|e| {
                    e.identity.event == note
                        && matches!(
                            e.kind,
                            CallbackEventKind::NoteOn | CallbackEventKind::NoteOff
                        )
                })
                .map(|e| (e.sample_offset, e.kind, e.data))
                .collect::<Vec<_>>()
        };
        let echt = notes(&pa);
        assert!(!echt.is_empty());
        assert_eq!(echt, notes(&pb));
        let an = pa
            .events()
            .iter()
            .find(|e| e.kind == CallbackEventKind::NoteOn)
            .unwrap();
        let erwartung = TempoIndex::new(&p.tempo, 48_000)
            .unwrap()
            .frame_at(MusicalTime::ticks(1345))
            .unwrap();
        assert_eq!(u64::from(an.sample_offset), erwartung - start);
        assert!(
            echt.iter().any(|e| e.1 == CallbackEventKind::NoteOff),
            "echtes NoteOff im Phasenfenster"
        );
        assert_eq!(
            serde_json::to_vec(&p).unwrap(),
            daten,
            "Vorhören verändert keinen Dokument-/Undo-/Transportstand"
        );
    }
    #[test]
    fn vorhoerplan_weist_falsche_instanz_und_zu_grossen_bereich_ab() {
        use crate::projekt::noten::{Noteninstanz, Notenziel};
        let p = crate::projekt::navigation::tests::testprojekt();
        let mut ziel = Notenziel {
            muster: ObjectId("muster".into()),
            instanz: Some(Noteninstanz {
                pfad: Vec::new(),
                clip: ObjectId("patternclip".into()),
            }),
        };
        assert!(compile_pattern_preview(&p, &ziel, None, 48_000).is_err());
        ziel.instanz = None;
        assert!(
            compile_pattern_preview(
                &p,
                &ziel,
                Some(MusicalRange::new(MusicalTime::ZERO, MusicalTime::ticks(2401)).unwrap()),
                48_000
            )
            .is_err()
        );
        let quelle = compile_pattern_preview(&p, &ziel, None, 48_000).unwrap();
        assert_eq!(quelle.range.end, MusicalTime::ticks(2400));
        assert!(quelle.frames > 0);
    }
    #[test]
    fn stumme_patternhaelfte_wird_keine_fortgesetzte_hoerbare_sektion() {
        let mut p = crate::projekt::navigation::tests::testprojekt();
        let i = p
            .clips
            .iter()
            .position(|clip| clip.id.0 == "patternclip")
            .unwrap();
        p.clips[i].duration = MusicalTime::ticks(500);
        let mut rechts = p.clips[i].clone();
        rechts.id = ObjectId("rechte-haelfte".into());
        rechts.start = MusicalTime::ticks(600);
        if let ClipContent::Pattern { offset, .. } = &mut rechts.content {
            *offset = MusicalTime::ticks(500);
        }
        p.clips.push(rechts);
        let j = p.clips.len() - 1;
        let index = bereite_patternsektionen(&p).unwrap();
        assert_eq!(pattern_sektion(&p, &index, &p.clips[j]).0.id, p.clips[i].id);
        p.clips[i].muted = true;
        let index = bereite_patternsektionen(&p).unwrap();
        assert_eq!(
            pattern_sektion(&p, &index, &p.clips[j]).0.id,
            p.clips[j].id,
            "Die hoerbare rechte Haelfte darf nicht vom stummen Kopf verschluckt werden"
        );
        p.clips[i].muted = false;
        p.clips[j].muted = true;
        let index = bereite_patternsektionen(&p).unwrap();
        assert_eq!(
            pattern_sektion(&p, &index, &p.clips[i]).1,
            MusicalTime::ticks(500),
            "Die hoerbare linke Haelfte darf nicht in die stumme rechte hineinreichen"
        );
    }

    #[test]
    fn geraetebahn_wird_strecken_mit_freigabe_und_alte_namen_bleiben_punkte() {
        use crate::projekt::{AutomationMode, AutomationPoint};
        let mut p = migration::migrate(
            &json!({"bpm":120.0,"laeuft":false,"stimmen":4,"muster":[[true],[],[],[true]]}),
            "bahnfahrt-compiler",
        )
        .unwrap();
        let global = p.global_sequencer.as_mut().unwrap();
        global.state.chain_enabled = false;
        let spur = global.track_ids[3].clone();
        let sequenzer = global.id.clone();
        let muster_id = global.state.playing_pattern_id.clone();
        let muster = p.patterns.iter_mut().find(|m| m.id == muster_id).unwrap();
        let laenge = muster.length.tick;
        assert!(laenge > 0 && laenge % 4 == 0);
        let bahn = |id: &str, parameter: &str, punkte: &[(i64, f64, &str)]| AutomationLane {
            id: ObjectId(id.into()),
            target_id: spur.clone(),
            effect_id: None,
            parameter: parameter.into(),
            enabled: true,
            mode: AutomationMode::Read,
            points: punkte
                .iter()
                .enumerate()
                .map(|(i, &(tick, value, curve))| AutomationPoint {
                    id: ObjectId(format!("{id}:{i}")),
                    at: MusicalTime::ticks(tick),
                    value,
                    curve: curve.into(),
                })
                .collect(),
            rhythmus: None,
        };
        let fahrt = bahn(
            "bahnfahrt:fahrt",
            "filter.baseHz",
            &[
                (laenge / 4, 300.0, "exponentiell"),
                (laenge * 3 / 4, 3000.0, "linear"),
            ],
        );
        let alt = bahn("bahnfahrt:alt", "linearGain", &[(0, 0.4375, "linear")]);
        let club = AutomationLane {
            target_id: sequenzer,
            ..bahn(
                "bahnfahrt:club",
                "clubfilter.position",
                &[(0, -0.7, "linear")],
            )
        };
        muster
            .automation_ids
            .extend([fahrt.id.clone(), alt.id.clone(), club.id.clone()]);
        p.automation.extend([fahrt, alt, club]);
        let plan = compile_sequencer_render(&p, 2, RATE).unwrap();
        let tl = &plan.timeline;
        let frame = |tick: i64| tl.frame_at(MusicalTime::ticks(tick)).unwrap();
        let von = |name: &str| -> Vec<_> {
            let handle = plan.registry.parameter_handle(name).unwrap();
            tl.events
                .iter()
                .filter_map(|e| match e.template.data {
                    CallbackData::Fahrt {
                        parameter,
                        kurve,
                        frames,
                        von,
                        bis,
                        t0,
                        t1,
                    } if parameter == handle => Some((e.frame, kurve, frames, von, bis, t0, t1)),
                    _ => None,
                })
                .collect()
        };
        let fahrten = von("filter.baseHz");
        for durchlauf in 0..2i64 {
            let o = durchlauf * laenge;
            assert!(
                fahrten.contains(&(frame(o), FAHRT_LINEAR, 0, 300.0, 300.0, 1.0, 1.0)),
                "Durchlauf {durchlauf}: stehender Anfangswert fehlt: {fahrten:?}"
            );
            let dauer = (frame(o + laenge * 3 / 4) - frame(o + laenge / 4)) as u32;
            assert!(
                fahrten.contains(&(
                    frame(o + laenge / 4),
                    FAHRT_EXPONENTIELL,
                    dauer,
                    300.0,
                    3000.0,
                    0.0,
                    1.0
                )),
                "Durchlauf {durchlauf}: Strecke fehlt: {fahrten:?}"
            );
        }
        // Die Freigabe am Ende des ersten Durchlaufs steht vor dem Anfangswert des zweiten.
        let grenze = frame(laenge);
        let an_der_grenze: Vec<u8> = fahrten
            .iter()
            .filter(|f| f.0 == grenze)
            .map(|f| f.1)
            .collect();
        assert_eq!(an_der_grenze, vec![FAHRT_FREI, FAHRT_LINEAR], "{fahrten:?}");
        // Die alte Bahn bleibt ein Punktwert je Durchlauf.
        let punkte = tl
            .events
            .iter()
            .filter(|e| matches!(e.template.data, CallbackData::Automation { value, .. } if value == 0.4375))
            .count();
        assert_eq!(punkte, 2, "linearGain bleibt Punktwerte");
        // Pegel und Clubfilter werden zwischen den Durchläufen frei, hinter dem Stück nicht: Was ausklingt, bleibt so
        // leise und so dumpf, wie es endet. Kontrolle: Der Regler des Geräts gibt auch dort frei.
        let freigaben = |name: &str| -> Vec<u64> {
            von(name)
                .iter()
                .filter(|f| f.1 == FAHRT_FREI)
                .map(|f| f.0)
                .collect()
        };
        assert_eq!(freigaben("linearGain"), [grenze]);
        assert_eq!(freigaben("clubfilter.position"), [grenze]);
        assert_eq!(freigaben("filter.baseHz"), [grenze, frame(2 * laenge)]);

        // Aufholen nach einem Sprung: Ein Start mitten in der Strecke (bei 1/2 des Musters) bekommt sie hinter dem
        // Reset bei Offset 0, zugeschnitten auf die Stelle - wie der Offline-Weg sie über `lo` zuschneidet. Hinter
        // ihrem Ende (7/8) steht der Endwert.
        let filter = plan.registry.parameter_handle("filter.baseHz").unwrap();
        let gesprungen = |tick: i64| -> Vec<(u32, u8, u32, f32, f32, f32, f32)> {
            let mut planer = super::super::BlockPlanner::new(tl.clone()).unwrap();
            planer.seek(MusicalTime::ticks(tick)).unwrap();
            let mut payload = super::super::CallbackPayload::with_capacity(256);
            planer.plan_block(0, 64, &mut payload).unwrap();
            let ereignisse = payload.events();
            assert_eq!(
                ereignisse[0].kind,
                CallbackEventKind::TransportReset,
                "Reset zuerst"
            );
            ereignisse
                .iter()
                .filter_map(|e| match e.data {
                    CallbackData::Fahrt {
                        parameter,
                        kurve,
                        frames,
                        von,
                        bis,
                        t0,
                        t1,
                    } if parameter == filter => {
                        Some((e.sample_offset, kurve, frames, von, bis, t0, t1))
                    }
                    _ => None,
                })
                .collect()
        };
        let mitte = gesprungen(laenge / 2);
        assert_eq!(mitte.len(), 1, "{mitte:?}");
        let (offset, kurve, frames, von, bis, t0, t1) = mitte[0];
        let erwartet = |tick: i64| {
            (frame(tick) - frame(laenge / 4)) as f32
                / (frame(laenge * 3 / 4) - frame(laenge / 4)) as f32
        };
        assert_eq!(
            (offset, kurve, von, bis, t1),
            (0, FAHRT_EXPONENTIELL, 300.0, 3000.0, 1.0)
        );
        assert_eq!(frames as u64, frame(laenge * 3 / 4) - frame(laenge / 2));
        assert!((t0 - erwartet(laenge / 2)).abs() < 1e-6, "t0 {t0}");
        let dahinter = gesprungen(laenge * 7 / 8);
        assert_eq!(
            dahinter,
            vec![(0, FAHRT_EXPONENTIELL, 0, 300.0, 3000.0, 1.0, 1.0)],
            "hinter dem Ende steht der Endwert"
        );
        let davor = gesprungen(laenge / 8);
        assert_eq!(
            davor,
            vec![(0, FAHRT_LINEAR, 0, 300.0, 300.0, 1.0, 1.0)],
            "vor dem ersten Punkt steht dessen Wert"
        );
        let grenze = gesprungen(laenge);
        assert_eq!(
            grenze.iter().map(|f| f.1).collect::<Vec<_>>(),
            vec![FAHRT_FREI, FAHRT_LINEAR],
            "am Fensteranfang nichts aufgeholt: {grenze:?}"
        );
    }

    #[test]
    fn fahrten_und_musterwechsel_tragen_den_musterplatz() {
        use crate::projekt::{AutomationMode, AutomationPoint};
        use std::collections::BTreeSet;
        let projekt = || {
            let mut p = migration::migrate(
                &json!({"bpm":120.0,"laeuft":true,"stimmen":4,"muster":[[true],[],[],[true]]}),
                "musterplatz",
            )
            .unwrap();
            let global = p.global_sequencer.as_mut().unwrap();
            global.state.chain_enabled = false;
            let spur = global.track_ids[3].clone();
            let muster_id = global.state.playing_pattern_id.clone();
            let platz = global
                .state
                .pattern_ids
                .iter()
                .position(|id| id == &muster_id)
                .expect("das klingende Muster steht in der Liste");
            let muster = p.patterns.iter_mut().find(|m| m.id == muster_id).unwrap();
            let laenge = muster.length.tick;
            let bahn = |id: &str, parameter: &str, werte: [f64; 2]| AutomationLane {
                id: ObjectId(id.into()),
                target_id: spur.clone(),
                effect_id: None,
                parameter: parameter.into(),
                enabled: true,
                mode: AutomationMode::Read,
                points: [(0, werte[0]), (laenge / 2, werte[1])]
                    .iter()
                    .enumerate()
                    .map(|(k, &(tick, value))| AutomationPoint {
                        id: ObjectId(format!("{id}:{k}")),
                        at: MusicalTime::ticks(tick),
                        value,
                        curve: "linear".into(),
                    })
                    .collect(),
                rhythmus: None,
            };
            let fahrt = bahn("probe:fahrt", "filter.baseHz", [300.0, 3000.0]);
            let pegel = bahn("probe:pegel", "linearGain", [0.5, 0.25]);
            muster
                .automation_ids
                .extend([fahrt.id.clone(), pegel.id.clone()]);
            p.automation.extend([fahrt, pegel]);
            (p, muster_id, u16::try_from(platz + 1).unwrap())
        };
        let marken = |p: &Project| {
            let plan = compile_project(p, RATE).unwrap();
            let tl = plan.global_sequencer.expect("globaler Sequenzer");
            let mut fahrten = BTreeSet::new();
            let mut punkte = BTreeSet::new();
            let mut wechsel = BTreeSet::new();
            let mut noten = BTreeSet::new();
            for e in &tl.events {
                let m = e.template.muster;
                match (e.template.kind, e.template.data) {
                    (_, CallbackData::Fahrt { .. }) => fahrten.insert(m),
                    (_, CallbackData::Automation { .. }) => punkte.insert(m),
                    (CallbackEventKind::PatternSwitch, CallbackData::Pattern { .. }) => {
                        wechsel.insert(m)
                    }
                    (_, CallbackData::Note { .. }) => noten.insert(m),
                    _ => false,
                };
            }
            (fahrten, punkte, wechsel, noten)
        };
        let (p, muster_id, platz) = projekt();
        assert_ne!(platz, 0);
        let (fahrten, punkte, wechsel, noten) = marken(&p);
        assert_eq!(fahrten, BTreeSet::from([platz]), "Fahrten tragen den Platz");
        assert_eq!(
            punkte,
            BTreeSet::from([platz]),
            "Punkte der Pegelbahn ebenso"
        );
        assert_eq!(wechsel, BTreeSet::from([platz]), "und der Musterwechsel");
        assert_eq!(noten, BTreeSet::from([0]), "Noten tragen keinen");
        // Kontrolle: ohne Besitzer oder ausserhalb der Liste kein Platz.
        let muster = p.patterns.iter().find(|m| m.id == muster_id).unwrap();
        assert_eq!(musterplatz(&p, muster), platz);
        let mut fremd = muster.clone();
        fremd.owner_id = None;
        assert_eq!(musterplatz(&p, &fremd), 0);
        fremd.owner_id = muster.owner_id.clone();
        fremd.id = ObjectId("probe:nicht-in-der-liste".into());
        assert_eq!(musterplatz(&p, &fremd), 0);
    }
}
