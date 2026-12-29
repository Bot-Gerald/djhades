//! The shared saved project for decks and production. Runtime DSP state stays
//! in the existing engine; this document owns identities and musical intent.

pub mod ablage;
/// Der Unterschied zweier Stände für die Quittung von Zurück und Vor.
pub(crate) mod aenderung;
/// Automation als reine Rechnung: Wert zur Zeit, drei Kurven, Aufzeichnung nach
/// Touch/Latch/Write und die sichtbare Zuständigkeit je Spur.
pub mod automation;
/// Der gemeinsame Bearbeitungsdienst: Historie, Undo und Redo auf dem kanonischen
/// Projekt. Gerufen von `server/projekte.rs`.
pub mod bearbeitung;
#[cfg(test)]
mod clip_eigenschaften_tests;
pub mod effekt_parameter;
/// Die Hades-Beatgeräte im Projekt: `extensions.beatgeraete` und die fünf Taten
/// `geraet*`.
pub mod geraete;
/// Der Klangvertrag des Live-Sequenzers: je Spur korrigieren statt das Projekt
/// abzulehnen.
pub mod klangvertrag;
pub mod migration;
/// Welches Tempo gilt: das eigene eines Musters oder das Grundtempo seines Sequenzers.
pub(crate) mod mustertempo;
pub mod navigation;
pub mod noten;
pub(crate) mod notenblatt;
pub mod paket;
/// Pegel, Lautheitsziel, Polaritaet, Zeitlage und Tonhoehe als reine Rechnung —
/// dazu die vier Taten, die sie am Clip festmachen.
pub mod pegel;
pub mod planung;
mod projekttext;
pub(crate) mod schnittuhr;
#[cfg(test)]
mod seq32_tests;
pub(crate) mod seq_freeze;
pub mod seqmix;
pub mod spureffekte;
/// Reine Daten; der MCP-Adapter bindet dieselbe Datei ein und liest daraus auch Hilfe und Agentengrenze.
#[allow(dead_code, reason = "Hilfe und Agentengrenze liest nur der Adapter")]
pub mod spurtafeln;
pub mod staende;
#[cfg(test)]
mod startprojekte_tests;
/// Musikalisches Timing: Quantisierung, Swing, Humanize und Groove-Vorlagen als
/// reine Funktionen auf Notenlisten.
pub mod timing;
mod validation;
pub mod zeit;
#[cfg(test)]
mod zufall_tests;

pub use crate::audio::master::Mastermodus as MasterMode;
pub use notenblatt::Noten;
use serde::{Deserialize, Serialize};
use serde_json::Value;
use std::collections::BTreeMap;
pub use zeit::{MusicalTime, PPQ, SourceTime, TempoMap};

pub const SCHEMA: &str = "hades-project";
/// Die Grundversion des Dokuments — die, die jeder Leser versteht.
pub const SCHEMA_VERSION: u32 = 3;
/// Die höchste Version, die diese Engine liest und schreibt.
///
/// Alle Versionen ab 3 sind dasselbe Modell.
pub const SCHEMA_VERSION_MAX: u32 = 9;
/// Eine gezeichnete Kick. Pakete mit dieser Version sind ausgeliefert: Was danach dazukommt, hebt auf
/// [`SCHEMA_VERSION_MAX`].
pub const SCHEMA_VERSION_8: u32 = 8;
/// Die Silbe einer Note und der Chor als Kehle von Kokytos. Ebenso ausgeliefert.
pub const SCHEMA_VERSION_7: u32 = 7;
/// Fahrten im Ablauf und die Weite einer Spur. Ebenso ausgeliefert.
pub const SCHEMA_VERSION_6: u32 = 6;
/// Chance und Runde einer Note, späte Effekte und Stufen. Ebenso ausgeliefert.
pub const SCHEMA_VERSION_5: u32 = 5;
/// Breite Sequenzer und Freeze-Quellen.
pub const SCHEMA_VERSION_BREIT: u32 = 4;
/// Wie viele Instrumentenspuren je Besitzer ein Leser von Version 3 annimmt.
pub const STIMMEN_SCHEMA_3: usize = 32;
pub type Parameters = BTreeMap<String, Value>;

/// Wie viele Spuren ein einzelnes Arrangement trägt (aussen wie innen).
///
/// Die Grenzen dieses Blocks sind Zusagen, keine Bremsen.
///
/// Eine Länge steht ausdrücklich nicht dabei.
pub const MAX_TRACKS_PER_ARRANGEMENT: usize = 64;

/// Wie viele Clips ein Projekt zusammen trägt — über alle Arrangements.
pub const MAX_CLIPS: usize = 8192;

/// 0 heisst „nur das Hauptarrangement". Vier Ebenen darunter sind die
/// Zusage; die fünfte wird abgewiesen, statt beim Entfalten zu wachsen.
pub const MAX_NESTING_DEPTH: u32 = 4;

#[derive(Debug, Clone, PartialEq, Eq, PartialOrd, Ord, Hash, Serialize, Deserialize)]
#[serde(transparent)]
pub struct ObjectId(pub String);

impl ObjectId {
    /// Ob die Kennung die Form hat, die jede Prüfung voraussetzt.
    pub fn valid(&self) -> bool {
        !self.0.is_empty()
            && self.0.len() <= 200
            && self
                .0
                .bytes()
                .all(|b| b.is_ascii_alphanumeric() || b"-_:./".contains(&b))
    }
}

macro_rules! document_type {
    // Mit `default` davor leitet der Typ zusätzlich `Default` ab.
    //
    // Der Arm steht zuerst, und das ist kein Zufall: `default` ist ein
    // gültiger Bezeichner, der untere Arm würde ihn als Typnamen nehmen.
    (default $name:ident { $($(#[$feld_attr:meta])* $field:ident: $ty:ty),* $(,)? }) => {
        #[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub struct $name { $($(#[$feld_attr])* pub $field: $ty),* }
    };
    ($name:ident { $($(#[$feld_attr:meta])* $field:ident: $ty:ty),* $(,)? }) => {
        #[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
        #[serde(rename_all = "camelCase")]
        pub struct $name { $($(#[$feld_attr])* pub $field: $ty),* }
    };
}

document_type!(Project {
    schema: String,
    schema_version: u32,
    id: ObjectId,
    name: String,
    edit_revision: u64,
    ppq: u32,
    tempo: TempoMap,
    meters: Vec<Meter>,
    decks: Vec<ProjectDeck>,
    global_sequencer: Option<GlobalSequencer>,
    sources: Vec<Source>,
    tracks: Vec<Track>,
    patterns: Vec<Pattern>,
    clips: Vec<Clip>,
    arrangements: Vec<Arrangement>,
    root_arrangement_id: ObjectId,
    routes: Vec<Route>,
    automation: Vec<AutomationLane>,
    mixer: MixerSettings,
    sync: SyncSettings,
    master: MasterSettings,
    device_preferences: Parameters,
    analyses: Vec<Analysis>,
    legacy: Vec<LegacyDocument>,
    extensions: Parameters,
});

document_type!(Meter {
    at: MusicalTime,
    numerator: u8,
    denominator: u8
});

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum SourceMode {
    Audio,
    Sequencer,
    Layered,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TransportOwner {
    Live,
    Arrangement,
}

document_type!(ProjectDeck {
    id: ObjectId,
    address: u8,
    name: String,
    enabled: bool,
    source_mode: SourceMode,
    source_id: Option<ObjectId>,
    track_ids: Vec<ObjectId>,
    sequencer: Option<SequencerState>,
    channel: ChannelSettings,
    transport: TransportState,
    tempo_source: DeckTempoSource,
});

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum TempoSourceKind {
    Auto,
    Manuell,
    Tap,
}
document_type!(DeckTempoSource { kind: TempoSourceKind, bpm: Option<f64>, anchor: SourceTime });
impl Default for DeckTempoSource {
    fn default() -> Self {
        Self {
            kind: TempoSourceKind::Auto,
            bpm: None,
            anchor: SourceTime(0.0),
        }
    }
}
document_type!(GlobalSequencer { id: ObjectId, track_ids: Vec<ObjectId>, state: SequencerState });

document_type!(TransportState {
    owner: TransportOwner,
    playing: bool,
    source_position: SourceTime,
    musical_position: MusicalTime,
    pitch_ratio: f64,
    loop_range: Option<SourceRange>,
    loop_enabled: bool,
    cue: Option<SourceTime>,
    hotcues: Vec<Option<SourceTime>>,
    keylock: bool,
    follows_global_tempo: bool,
    sync_hold: bool,
});

impl Default for TransportState {
    fn default() -> Self {
        Self {
            owner: TransportOwner::Live,
            playing: false,
            source_position: SourceTime(0.0),
            musical_position: MusicalTime::ZERO,
            pitch_ratio: 1.0,
            loop_range: None,
            loop_enabled: false,
            cue: None,
            hotcues: Vec::new(),
            keylock: false,
            follows_global_tempo: false,
            sync_hold: false,
        }
    }
}

document_type!(SequencerState {
    pattern_ids: Vec<ObjectId>,
    selected_pattern_id: ObjectId,
    playing_pattern_id: ObjectId,
    chain: Vec<PatternRepeat>,
    chain_enabled: bool,
    tempo_bpm: f64,
    playing: bool,
    gain_db: f64,
    groove: Groove,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    mix: Option<seqmix::SeqMix>,
});

// Ein Glied der Kette: welches Muster, wie oft, wie der Teil heißt, wo einzelne Spuren schweigen und welche Fahrten
// ihm gehören.
document_type!(PatternRepeat {
    pattern_id: ObjectId,
    repeats: u32,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    name: Option<String>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    pauses: Vec<ChainPause>,
    #[serde(default, skip_serializing_if = "Vec::is_empty")]
    sweeps: Vec<ChainSweep>,
});

// Die genannten Spuren schweigen von `from` (einschließlich) bis `to` (ausschließlich). Gezählt wird ab dem Anfang des
// Glieds über alle seine Wiederholungen hinweg.
document_type!(ChainPause {
    track_ids: Vec<ObjectId>,
    from: MusicalTime,
    to: MusicalTime,
});

// Eine Fahrt, die einem Teil des Stücks gehört und nicht seinem Muster: heute die Regler des Clubfilters. Die Punkte
// zählen wie eine Pause ab dem Anfang des Glieds, über alle seine Wiederholungen hinweg.
document_type!(ChainSweep {
    parameter: String,
    points: Vec<ChainSweepPoint>,
});

document_type!(ChainSweepPoint {
    at: MusicalTime,
    value: f64,
    curve: String,
});

impl PatternRepeat {
    /// So oft läuft ein Muster höchstens hintereinander.
    pub const REPEATS_MAX: u32 = 64;
    /// So lang darf der Name eines Teils sein, in Zeichen.
    pub const NAME_MAX: usize = 120;
    /// So viele Pausen trägt ein Glied höchstens.
    pub const PAUSES_MAX: usize = 256;

    pub fn new(pattern_id: ObjectId, repeats: u32) -> Self {
        Self {
            pattern_id,
            repeats,
            name: None,
            pauses: Vec::new(),
            sweeps: Vec::new(),
        }
    }

    /// Prüft Name und Pausen. Ein `to` hinter dem Ende des Glieds und eine Spur, die es nicht gibt, sind kein
    /// Fehler: Ein Muster wird später gekürzt, eine Spur später gelöscht, und daran darf keine Datei unlesbar werden.
    pub fn check_name_and_pauses(&self) -> Result<(), String> {
        if self
            .name
            .as_ref()
            .is_some_and(|name| name.chars().count() > Self::NAME_MAX)
        {
            return Err(format!(
                "Der Name eines Kettenglieds hat höchstens {} Zeichen",
                Self::NAME_MAX
            ));
        }
        if self.pauses.len() > Self::PAUSES_MAX {
            return Err(format!(
                "Ein Kettenglied trägt höchstens {} Pausen",
                Self::PAUSES_MAX
            ));
        }
        if self.pauses.iter().any(|pause| {
            !pause.from.valid()
                || !pause.to.valid()
                || pause.from < MusicalTime::ZERO
                || pause.to <= pause.from
        }) {
            return Err(
                "Eine Pause der Kette beginnt nicht vor null und endet hinter ihrem Anfang".into(),
            );
        }
        Ok(())
    }

    /// Prüft die Fahrten eines Teils. Ein Punkt hinter dem Ende des Glieds ist kein Fehler, aus demselben Grund wie
    /// bei einer Pause; zu hören ist er nicht.
    pub fn check_sweeps(&self) -> Result<(), String> {
        for (platz, fahrt) in self.sweeps.iter().enumerate() {
            let regler = &fahrt.parameter;
            let Some((min, max)) = crate::audio::clubfahrt_bereich(regler) else {
                return Err(format!(
                    "Im Stück fährt nur der Clubfilter, nicht „{regler}“"
                ));
            };
            if self.sweeps[..platz].iter().any(|f| f.parameter == *regler) {
                return Err(format!("Ein Kettenglied fährt {regler} nur einmal"));
            }
            if !(1..=planung::FAHRT_PUNKTE_MAX).contains(&fahrt.points.len()) {
                return Err(format!(
                    "Eine Fahrt im Stück hat 1 bis {} Punkte",
                    planung::FAHRT_PUNKTE_MAX
                ));
            }
            let mut davor = None;
            for punkt in &fahrt.points {
                if !punkt.at.valid()
                    || punkt.at < MusicalTime::ZERO
                    || davor.is_some_and(|t| t >= punkt.at)
                {
                    return Err(
                        "Die Punkte einer Fahrt im Stück stehen ab null in aufsteigender Zeit"
                            .into(),
                    );
                }
                // Auch NaN liegt in keinem Bereich.
                if !(min..=max).contains(&punkt.value) {
                    return Err(format!(
                        "Ein Punkt der Fahrt auf {regler} liegt nicht zwischen {min} und {max}"
                    ));
                }
                davor = Some(punkt.at);
            }
        }
        Ok(())
    }
}

impl SequencerState {
    /// Ob ein Leser von Schemaversion 4 Kette und Mix ganz versteht.
    fn kennt_version_4(&self) -> bool {
        self.chain
            .iter()
            .all(|part| part.name.is_none() && part.pauses.is_empty())
            && self
                .mix
                .as_ref()
                .is_none_or(seqmix::SeqMix::kennt_version_4)
    }

    /// So viele Glieder hat eine Kette höchstens. Das prüft, wer sie schreibt (`ketteSetzen`), nicht das Lesen: Eine
    /// längere Kette aus einer Datei bleibt lesbar.
    pub const CHAIN_MAX: usize = 64;

    /// Nimmt entfernte Spuren aus den Pausen der Kette. Eine Pause, die danach keine Spur mehr nennt, geht mit.
    pub fn forget_paused_tracks(&mut self, removed: &[ObjectId]) {
        for part in &mut self.chain {
            part.pauses.retain_mut(|pause| {
                pause.track_ids.retain(|id| !removed.contains(id));
                !pause.track_ids.is_empty()
            });
        }
    }
}

document_type!(Groove {
    swing: f64,
    humanize_ms: f64,
    humanize_velocity: f64,
    seed: u64,
    // Der Schwung, den der Planer liest.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    shuffle: Option<Shuffle>,
});

document_type!(Shuffle {
    on: bool,
    /// Lage der zweiten Hälfte im Notenpaar: 0,5 ist gerade, 2/3 triolisch, 0,75 punktiert.
    amount: f64,
    grid: ShuffleGrid,
    /// Wie stark eine Spur mitschwingt, 0 (gerade) bis 1 (voll). Eine Spur, die hier fehlt, schwingt voll mit.
    #[serde(default, skip_serializing_if = "BTreeMap::is_empty")]
    tracks: BTreeMap<String, f64>,
});

/// Worauf der Schwung liegt: jede zweite Sechzehntel oder jede zweite Achtel wandert.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ShuffleGrid {
    Sixteenth,
    Eighth,
}

impl ShuffleGrid {
    /// Ein halbes Notenpaar in Ticks.
    pub fn ticks(self) -> i64 {
        match self {
            Self::Sixteenth => i64::from(PPQ) / 4,
            Self::Eighth => i64::from(PPQ) / 2,
        }
    }
}

impl Shuffle {
    pub const AMOUNT: std::ops::RangeInclusive<f64> = 0.5..=0.75;

    pub fn validate(&self) -> Result<(), String> {
        if !Self::AMOUNT.contains(&self.amount) {
            return Err("Der Schwung liegt zwischen 50 und 75 Prozent".into());
        }
        if self.tracks.values().any(|v| !(0.0..=1.0).contains(v)) {
            return Err("Der Schwunganteil einer Spur liegt zwischen 0 und 1".into());
        }
        Ok(())
    }
}

impl Default for Groove {
    fn default() -> Self {
        Self {
            swing: 0.5,
            humanize_ms: 0.0,
            humanize_velocity: 0.0,
            seed: 0,
            shuffle: None,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum FilterKind {
    Sweep,
    Lp,
    Hp,
    Bp,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CrossfaderCurve {
    Mix,
    Club,
    Cut,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "lowercase")]
pub enum CrossfaderAssignment {
    A,
    B,
    Durch,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EffectKind {
    Echo,
    Hall,
    Filter,
    Saturation,
    Compressor,
    /// Die Verzerrerkette, in der Oberfläche „Verzerrer“: Split am Körper, Biss, 2× überabgetastete weiche und
    /// harte Stufe, Glanz, Straffung.
    DistortionChain,
    /// „Bewegung“: Chorus, Ensemble, Phaser, Flanger und Schweben hinter einer Weiche bei 120 Hz, die Tiefen bleiben
    /// stehen. Welche Bewegung es ist, sagt `parameters.mode`. Sie mischt selbst mit gleicher Leistung: 0,5 heisst
    /// trocken und nass gleich laut.
    Movement,
    /// „Takttor“: öffnet und schliesst das ganze Signal in bis zu 32 Schritten oder an den Anschlägen einer anderen
    /// Spur, auf Wunsch samt Tiefpass.
    Gate,
    /// „Clubfilter“: ein Regler von zu bis offen, links Tiefpass, rechts Hochpass, mit Biss und Resonanz.
    ClubFilter,
    /// „Bandecho“: Bandschleife mit gleitendem Lesekopf, Leiern, Sättigung, Ping-Pong und Halten.
    TapeEcho,
    /// „Verstärker“: Vorstufen, Klangregelung, Endstufe und Lautsprecherbox für jede Spur.
    Amplifier,
    /// „Frequenzschieber“: alle Frequenzen um denselben Betrag in Hertz, mit Schleife ohne Ende steigend.
    FrequencyShifter,
    /// „Körnerwolke“: der Klang der letzten Sekunden in kurzen Körnern, gestreut und verstimmt.
    GrainCloud,
    /// „Sprechen“: Vokale im Takt, sechzehn Schritte; unter 200 Hz bleibt alles trocken.
    Vowel,
    /// „Klangkörper“: sechs gestimmte Saiten klingen auf den Tönen eines Akkords nach.
    Resonator,
    /// „Dichte“: hebt nur das Leise, in drei Bändern; Spitzen bleiben.
    Density,
}

impl EffectKind {
    /// Echo und Hall bleiben additive Sends. Alle anderen Arten verarbeiten das ganze
    /// Signal an ihrer geordneten Position im Schnittkanal.
    pub fn ist_vollsignal_insert(self) -> bool {
        !matches!(self, Self::Echo | Self::Hall)
    }

    /// Die Arten, die auch auf einer Sequenzerspur stehen dürfen: alle Inserts. Live (`effektfolge.rs`) und im
    /// Render rechnet derselbe Kanal (`arrangementkanal.rs`).
    pub fn darf_auf_stimmen(self) -> bool {
        self.ist_vollsignal_insert()
    }

    /// Die Arten, die ein Leser von Schemaversion 4 kennt. Diese Liste wächst nie wieder: Eine neue Art fehlt hier, und
    /// ihr Dokument wird Version 5. Sonst hielte ein älteres Paket die Datei für beschädigt.
    fn kennt_version_4(self) -> bool {
        matches!(
            self,
            Self::Echo
                | Self::Hall
                | Self::Filter
                | Self::Saturation
                | Self::Compressor
                | Self::DistortionChain
                | Self::Movement
                | Self::Gate
                | Self::ClubFilter
                | Self::TapeEcho
                | Self::Amplifier
                | Self::FrequencyShifter
                | Self::GrainCloud
        )
    }

    /// Mix einer neu angelegten Instanz.
    pub fn vorgabe_mix(self) -> f64 {
        match self {
            Self::DistortionChain => 0.8,
            Self::Movement => 0.5,
            k if k.ist_vollsignal_insert() => spureffekte::spurtafel(k).map_or(1.0, |t| t.mix),
            _ => 0.5,
        }
    }
}

document_type!(FilterSettings {
    position: f64,
    resonance: f64,
    kind: FilterKind,
    crossover_hz: [f64; 2],
    boost_db: f64,
    cut_db: f64,
});

impl Default for FilterSettings {
    fn default() -> Self {
        Self {
            position: 0.0,
            resonance: 0.707,
            kind: FilterKind::Sweep,
            crossover_hz: [250.0, 2_500.0],
            boost_db: 6.0,
            cut_db: -26.0,
        }
    }
}

document_type!(ChannelSettings {
    gain_db: f64,
    trim_db: f64,
    pan: f64,
    mute: bool,
    solo: bool,
    eq: [f64; 3],
    isolator: bool,
    filter: FilterSettings,
    effect_send: f64,
    pfl: bool,
    crossfader_assignment: CrossfaderAssignment,
    effects: Vec<Effect>,
    legacy_parameters: Parameters,
});

impl Default for ChannelSettings {
    fn default() -> Self {
        Self {
            gain_db: 0.0,
            trim_db: 0.0,
            pan: 0.0,
            mute: false,
            solo: false,
            eq: [0.5; 3],
            isolator: true,
            filter: FilterSettings::default(),
            effect_send: 1.0,
            pfl: false,
            crossfader_assignment: CrossfaderAssignment::Durch,
            effects: Vec::new(),
            legacy_parameters: Parameters::new(),
        }
    }
}

impl ChannelSettings {
    /// Ohne Kennzeichen behalten alte Dateien ihren Sendfaktor.
    pub fn effekt_send_faktor(&self) -> f64 {
        if self
            .legacy_parameters
            .get("lv2SerialEffects")
            .and_then(serde_json::Value::as_bool)
            == Some(true)
        {
            1.0
        } else {
            self.effect_send
        }
    }
}

document_type!(Effect {
    id: ObjectId,
    kind: EffectKind,
    enabled: bool,
    bypassed: bool,
    mix: f64,
    beats: f64,
    length: f64,
    damping: f64,
    parameters: Parameters
});

impl Effect {
    /// Ob ein Leser von Schemaversion 4 diesen Effekt annimmt. Ein Regler, der nach seiner Art dazukam, ist ihm fremd,
    /// und an einem fremden Schlüssel scheitert dort das ganze Projekt.
    fn kennt_version_4(&self) -> bool {
        self.kind.kennt_version_4()
            && spureffekte::spurtafel(self.kind).is_none_or(|tafel| {
                tafel
                    .regler
                    .iter()
                    .all(|r| !r.spaeter || !self.parameters.contains_key(r.name))
            })
    }
}

document_type!(MixerSettings {
    crossfader: f64,
    curve: CrossfaderCurve,
    curve_value: Option<f64>,
    cut_in: [f64; 2],
    hamster: bool,
    cue_mix: f64,
    cue_gain_db: f64,
    booth_gain_db: f64,
    test_tone_hz: f64,
    test_tone_gain_db: f64,
    sequencer_target_deck: Option<u8>,
    master_effect: Option<Effect>,
    sequencer_effect: Option<Effect>,
});

impl Default for MixerSettings {
    fn default() -> Self {
        Self {
            crossfader: 0.0,
            curve: CrossfaderCurve::Mix,
            curve_value: None,
            cut_in: [0.0, 0.0],
            hamster: false,
            cue_mix: 0.5,
            cue_gain_db: -6.0,
            booth_gain_db: -6.0,
            test_tone_hz: 440.0,
            test_tone_gain_db: -18.0,
            sequencer_target_deck: None,
            master_effect: None,
            sequencer_effect: None,
        }
    }
}

// Ohne Master-Deck und ohne gekoppeltes Tempo — beides `None`, und damit
// genau das, was `Default` ableitet. Ein `///` davor bliebe wirkungslos:
// `document_type!` reicht keine Attribute an den Typ durch.
document_type!(default SyncSettings {
    master_deck_id: Option<ObjectId>,
    coupled_tempo_bpm: Option<f64>,
});

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum MasterQuality {
    Standard,
    Oversampled4x,
}

document_type!(MasterSettings {
    id: ObjectId,
    mode: MasterMode,
    drive_db: f64,
    channel: ChannelSettings,
    limiter: LimiterSettings,
    quality: MasterQuality
});
document_type!(LimiterSettings { level: u8 });

document_type!(Source {
    id: ObjectId,
    name: String,
    location: String,
    previous_locations: Vec<String>,
    format: Option<SourceFormat>,
    fingerprint: Option<Fingerprint>,
    beatgrid: Option<Beatgrid>,
    origin: SourceOrigin,
});

document_type!(SourceFormat {
    sample_rate: u32,
    channels: u16,
    frames: Option<u64>
});
document_type!(Fingerprint {
    algorithm: String,
    value: String
});
document_type!(Beatgrid {
    anchor: SourceTime,
    interval_seconds: f64,
    beats_per_bar: u8
});

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum SourceOrigin {
    Imported,
    /// Intern erzeugtes Audio ohne Ursprungsdatei, etwa ein Synth-Freeze.
    Generated {
        operation: String,
        parameters: Parameters,
    },
    Recorded {
        device: Option<String>,
    },
    Derived {
        source_ids: Vec<ObjectId>,
        operation: String,
        parameters: Parameters,
        provider: Option<Provider>,
    },
}

document_type!(Provider { name: String, version: String, model: Option<String>, license: String, license_url: Option<String> });
document_type!(SourceRange {
    start: SourceTime,
    end: SourceTime
});

document_type!(Track {
    id: ObjectId,
    name: String,
    enabled: bool,
    deck_id: Option<ObjectId>,
    color: u32,
    height: f64,
    content: TrackContent,
    channel: ChannelSettings,
});

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", rename_all = "camelCase")]
pub enum TrackContent {
    Audio,
    Instrument { instrument: Instrument },
    Automation,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum VoiceMode {
    MonoRetrigger,
    Legato,
    Poly,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum NoteMode {
    Gate,
    OneShot,
}

document_type!(Instrument {
    name: String,
    sample_source_id: Option<ObjectId>,
    root_note: u8,
    voice_mode: VoiceMode,
    note_mode: NoteMode,
    voice_limit: u16,
    glide_ms: f64,
    choke_group: u8,
    parameters: Parameters,
});

document_type!(Pattern {
    id: ObjectId,
    name: String,
    owner_id: Option<ObjectId>,
    length: MusicalTime,
    notes: Noten,
    groove: Groove,
    automation_ids: Vec<ObjectId>,
    /// Das eigene Tempo dieses Musters in BPM. Gelesen wird es über [`mustertempo`].
    #[serde(default, skip_serializing_if = "Option::is_none")]
    tempo_bpm: Option<f64>,
});

document_type!(Note {
    id: ObjectId,
    track_id: ObjectId,
    start: MusicalTime,
    duration: MusicalTime,
    pitch: u8,
    velocity: u8,
    release_velocity: u8,
    mode: NoteMode,
    ratchet: u8,
    original_start: Option<MusicalTime>,
    /// Verlauf der Stärke über die Schläge eines Wirbels (`ratchet` ab 2). Fehlt er, sind alle gleich stark.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    ratchet_shape: Option<RatchetShape>,
    /// Flam: zwei oder drei dichte Schläge mit festem Abstand in Millisekunden. Wirkt bei `ratchet` 1.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    flam: Option<Flam>,
    /// Wie wahrscheinlich die Note klingt, in Prozent. Fehlt das Feld, klingt sie immer.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    chance: Option<u8>,
    /// In welcher Runde die Note klingt. Fehlt das Feld, in jeder.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    runde: Option<Rundenwahl>,
    /// Welche Silbe der Aufnahme diese Note singt, gezählt ab 1 wie am Pult. Fehlt das Feld, singt sie die ihrer Nachbarin
    /// (`planung/silben.rs`), und trägt auf der Spur keine Note eine, gilt der Regler des Geräts.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    silbe: Option<u8>,
});

impl Note {
    /// Ob diese Note nicht in jeder Runde klingt.
    pub fn hat_zufall(&self) -> bool {
        self.chance.is_some() || self.runde.is_some()
    }
}

/// Runde `a` von je `b`: „2 von 4“ klingt in der zweiten, sechsten und zehnten Runde. Gezählt wird ab 1 wie am Pult.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Rundenwahl {
    pub a: u8,
    pub b: u8,
}

impl Rundenwahl {
    /// Der längste Kreis: acht Runden eines Takts sind zwei Phrasen, danach hört niemand mehr einen Kreis.
    pub const HOECHSTENS: u8 = 8;

    pub fn gueltig(self) -> bool {
        self.a >= 1 && self.a <= self.b && self.b <= Self::HOECHSTENS
    }
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum RatchetShape {
    Rising,
    Falling,
}

/// Der Abstand hängt am Ohr und nicht am Tempo, darum Millisekunden und keine Ticks. Der erste Schlag liegt auf der
/// Note, der letzte trägt ihre volle Stärke.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Hash, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Flam {
    pub strokes: u8,
    pub ms: u8,
}

document_type!(Clip {
    id: ObjectId,
    name: String,
    /// Stumm behaelt Lage, Pegel und Quelle; fehlend bleibt der Clip hoerbar.
    #[serde(default, skip_serializing_if = "clip_is_audible")]
    muted: bool,
    /// Eigene Palettenfarbe; ohne Wert erbt der Clip die Spurfarbe.
    #[serde(default, skip_serializing_if = "Option::is_none")]
    color: Option<u32>,
    arrangement_id: ObjectId,
    track_id: ObjectId,
    start: MusicalTime,
    duration: MusicalTime,
    gain_db: f64,
    fades: Fades,
    content: ClipContent,
    processing: Vec<Processing>,
    /// Phasenumkehr.
    ///
    /// Sie steht hier als eigenes Feld und nicht als negatives `gain_db`:
    /// Dezibel haben kein Vorzeichen, und ein Pegelregler, der bei −∞
    /// umschlägt, wäre eine Falle. Zwei Basslayer übereinander sind der
    /// ganze Anlass — ein Haken, dessen Wirkung man hört, bevor man sie
    /// erklären kann.
    #[serde(default)]
    polarity: bool,
    /// Zeitlage in Millisekunden — wohin der *Inhalt* im Clipfenster
    /// rückt, nicht wohin der Clip auf der Fläche rückt.
    ///
    /// Positiv heisst später. Der Clip bleibt, wo er liegt, und behält seine Hüllkurve;
    /// verschoben wird, was aus der Quelle gelesen wird.
    #[serde(default)]
    offset_ms: f64,
    /// Tonhöhenversatz in Halbtönen. `0,0` heisst: nichts tun.
    #[serde(default)]
    pitch_semitones: f64,
    /// Ob der Tonhöhenversatz die Geschwindigkeit oder die Dauer mitnimmt.
    ///
    /// Bei `0,0` Halbtönen sind beide dasselbe: nichts.
    #[serde(default)]
    pitch_mode: PitchMode,
});

impl Clip {
    /// Der Stem ersetzt dieses Original unabhängig von dessen Inhalt.
    pub(crate) fn is_frozen_original(&self) -> bool {
        self.processing
            .iter()
            .any(|p| p.kind == ProcessingKind::Freeze && p.enabled)
    }
}

fn clip_is_audible(muted: &bool) -> bool {
    !*muted
}

/// Kein `bool`. „Dauer halten: ja/nein" liesse offen, was denn statt
/// dessen geschieht, und die beiden Wege sind verschiedene Rechnungen mit
/// verschiedenen Kosten und verschiedenen Artefakten — das gehört in zwei
/// benannte Werte, nicht in eine Verneinung.
#[derive(Debug, Clone, Copy, Default, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum PitchMode {
    /// Wie ein Sampler: schneller heisst höher und kürzer.
    #[default]
    Speed,
    /// Die Dauer bleibt; die Tonhöhe wandert allein (Zeitdehner).
    PreserveDuration,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(
    tag = "kind",
    rename_all = "camelCase",
    rename_all_fields = "camelCase"
)]
pub enum ClipContent {
    Audio {
        source_id: ObjectId,
        source_start: SourceTime,
        source_duration: SourceTime,
        warp: Warp,
    },
    Pattern {
        pattern_id: ObjectId,
        offset: MusicalTime,
        loop_length: Option<MusicalTime>,
        /// Phase innerhalb der unveränderten Pattern-Loopsektion; Fronttrim verschiebt nur diese Phase.
        #[serde(default)]
        phase: MusicalTime,
    },
    Arrangement {
        arrangement_id: ObjectId,
        offset: MusicalTime,
        repeats: u32,
    },
    Automation {
        automation_id: ObjectId,
        /// Musikalischer Anfang dieses Fensters in der unveraenderten Quellbahn.
        #[serde(default)]
        offset: MusicalTime,
    },
}

document_type!(Fades {
    fade_in: MusicalTime,
    fade_out: MusicalTime,
    in_curve: String,
    out_curve: String,
    minimum_ms: f64
});
impl Default for Fades {
    fn default() -> Self {
        Self {
            fade_in: MusicalTime::ZERO,
            fade_out: MusicalTime::ZERO,
            in_curve: "auto".into(),
            out_curve: "auto".into(),
            minimum_ms: 5.0,
        }
    }
}

document_type!(Warp { enabled: bool, preserve_pitch: bool, ratio: f64, markers: Vec<WarpMarker>,
    #[serde(default, skip_serializing_if = "Option::is_none")] context: Option<crate::schnitt_warp::WarpKontext> });
impl Default for Warp {
    fn default() -> Self {
        Self {
            enabled: false,
            preserve_pitch: true,
            ratio: 1.0,
            markers: Vec::new(),
            context: None,
        }
    }
}
document_type!(WarpMarker {
    id: ObjectId,
    source: SourceTime,
    position: MusicalTime
});

document_type!(Arrangement { id: ObjectId, name: String, length: MusicalTime, track_ids: Vec<ObjectId>, markers: Vec<Marker>, regions: Vec<Region> });
document_type!(Marker {
    id: ObjectId,
    name: String,
    at: MusicalTime
});
document_type!(Region {
    id: ObjectId,
    name: String,
    start: MusicalTime,
    end: MusicalTime
});

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "kind", content = "id", rename_all = "camelCase")]
pub enum RoutePort {
    Track(ObjectId),
    Deck(ObjectId),
    GlobalSequencer(ObjectId),
    Master(ObjectId),
    Cue,
    Booth,
    Hardware(String),
}
document_type!(Route {
    id: ObjectId,
    from: RoutePort,
    to: RoutePort,
    gain_db: f64,
    enabled: bool,
    pre_fader: bool
});

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AutomationMode {
    Read,
    Touch,
    Latch,
    Write,
}

/// In einer Fahrt und im Klang je Muster prüft ein Leser von Schemaversion 4 den Bereich, und an einer Stufe, die er nicht
/// kennt, scheitert dort das ganze Projekt. Die Liste ist geschlossen: Leser von Version 5 kennen genau diese drei.
const STUFEN_VERSION_5: &[(&str, f64)] = &[
    ("lethe.phaseMode", 4.0),
    ("phlegethon.lfo1Wave", 5.0),
    ("phlegethon.lfo2Wave", 5.0),
];
/// Dasselbe für Leser von Version 6.
const STUFEN_VERSION_7: &[(&str, f64)] = &[("slice.stretch", 3.0)];
/// Dasselbe für Leser von Version 7. Geschlossen: Wer einem vorhandenen Regler Stufen oder Weg gibt, legt die Liste der
/// nächsten Version an, je mit der letzten Stufe, die ein Leser der Version davor kennt. Dazu gehört, was ein ganz neuer
/// Schalter umlegt, je mit der Stellung, in der er nichts tut: Eine gezeichnete Kick führe dort die Fahrt aus ihren
/// Reglern, und sein Klangsichern ließe die Punkte weg.
const STUFEN_VERSION_8: &[(&str, f64)] = &[("vcokick.curveMode", 0.0)];

document_type!(AutomationLane {
    id: ObjectId,
    target_id: ObjectId,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    effect_id: Option<ObjectId>,
    parameter: String,
    enabled: bool,
    mode: AutomationMode,
    points: Vec<AutomationPoint>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    rhythmus: Option<AutomationRhythmus>,
});

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct AutomationRhythmus {
    pub periode: MusicalTime,
    pub tiefe: f64,
    #[serde(deserialize_with = "rhythmus_phase_lesen")]
    pub phase: f64,
    pub form: AutomationRhythmusForm,
}

fn rhythmus_phase_lesen<'de, D>(deserializer: D) -> Result<f64, D::Error>
where
    D: serde::Deserializer<'de>,
{
    let phase = f64::deserialize(deserializer)?;
    Ok(if phase == 1.0 { 0.0 } else { phase })
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AutomationRhythmusForm {
    Sinus,
    Dreieck,
    Saege,
    Rechteck,
}

document_type!(AutomationPoint {
    id: ObjectId,
    at: MusicalTime,
    value: f64,
    curve: String
});

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum ProcessingKind {
    Gain,
    Normalize,
    EqMatch,
    PitchShift,
    TimeStretch,
    SpectralGain,
    Freeze,
    Bounce,
    Separation,
}
document_type!(Processing { id: ObjectId, kind: ProcessingKind, enabled: bool, parameters: Parameters, source_range: Option<SourceRange>, frequency_range_hz: Option<[f64; 2]>, result_source_id: Option<ObjectId> });

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum AnalysisKind {
    Loudness,
    Spectrum,
    Pitch,
    Transcription,
    Groove,
    Separation,
}
document_type!(Analysis { id: ObjectId, kind: AnalysisKind, source_ids: Vec<ObjectId>, result_source_ids: Vec<ObjectId>, based_on_revision: u64, provider: Option<Provider>, source_regions: Vec<SourceRange>, note_candidates: Vec<Note>, confidence: Option<f64>, values: Parameters });

document_type!(LegacyDocument { kind: String, identity: String, content: Value, notices: Vec<String> });

impl Project {
    /// Ein vollständiges Projekt aus einer schon bekannten Kennung.
    pub fn with_id(id: ObjectId, name: String) -> Self {
        let root = ObjectId(format!("{}:arrangement:root", id.0));
        let master = ObjectId(format!("{}:master", id.0));
        let decks = (0..16)
            .map(|address| {
                let channel = ChannelSettings {
                    // A links, B rechts, alle weiteren am Crossfader vorbei
                    // — genau die Vorgabe des Pults.
                    crossfader_assignment: match address {
                        0 => CrossfaderAssignment::A,
                        1 => CrossfaderAssignment::B,
                        _ => CrossfaderAssignment::Durch,
                    },
                    ..ChannelSettings::default()
                };
                ProjectDeck {
                    id: ObjectId(format!("{}:deck:{address}", id.0)),
                    address,
                    name: format!("Deck {}", char::from(b'A' + address)),
                    enabled: address < 2,
                    source_mode: SourceMode::Audio,
                    source_id: None,
                    track_ids: Vec::new(),
                    sequencer: None,
                    channel,
                    transport: TransportState::default(),
                    tempo_source: DeckTempoSource::default(),
                }
            })
            .collect();
        let routes = (0..16)
            .map(|address| Route {
                id: ObjectId(format!("{}:route:deck:{address}", id.0)),
                from: RoutePort::Deck(ObjectId(format!("{}:deck:{address}", id.0))),
                to: RoutePort::Master(master.clone()),
                gain_db: 0.0,
                enabled: true,
                pre_fader: false,
            })
            .collect();
        Self {
            schema: SCHEMA.into(),
            schema_version: SCHEMA_VERSION,
            id,
            name,
            edit_revision: 0,
            ppq: PPQ,
            tempo: TempoMap::constant(120.0),
            meters: vec![Meter {
                at: MusicalTime::ZERO,
                numerator: 4,
                denominator: 4,
            }],
            decks,
            global_sequencer: None,
            sources: Vec::new(),
            tracks: Vec::new(),
            patterns: Vec::new(),
            clips: Vec::new(),
            arrangements: vec![Arrangement {
                id: root.clone(),
                name: "Arrangement".into(),
                length: MusicalTime::ZERO,
                track_ids: Vec::new(),
                markers: Vec::new(),
                regions: Vec::new(),
            }],
            root_arrangement_id: root,
            routes,
            automation: Vec::new(),
            mixer: MixerSettings::default(),
            sync: SyncSettings::default(),
            master: MasterSettings {
                id: master,
                mode: MasterMode::Transparent,
                drive_db: 0.0,
                channel: ChannelSettings::default(),
                limiter: LimiterSettings { level: 0 },
                quality: MasterQuality::Standard,
            },
            device_preferences: Parameters::new(),
            analyses: Vec::new(),
            legacy: Vec::new(),
            extensions: Parameters::new(),
        }
    }

    pub fn validate(&self) -> Result<(), String> {
        validation::validate(self)
    }

    /// Alle Effekte des Dokuments, gleich wo sie stehen.
    fn effekte(&self) -> impl Iterator<Item = &Effect> {
        self.tracks
            .iter()
            .map(|t| &t.channel)
            .chain(self.decks.iter().map(|d| &d.channel))
            .chain(std::iter::once(&self.master.channel))
            .flat_map(|kanal| &kanal.effects)
            .chain(&self.mixer.master_effect)
            .chain(&self.mixer.sequencer_effect)
    }

    /// Ob eine Fahrt oder der Klang eines Musters eine Stufe jenseits dieser Liste nennt, an der ein älterer Leser scheitert.
    fn hat_spaete_stufe(&self, stufen: &[(&str, f64)]) -> bool {
        stufen.iter().any(|&(regler, letzte)| {
            self.automation
                .iter()
                .any(|l| l.parameter == regler && l.points.iter().any(|p| p.value > letzte))
                || geraete::musterklang::werte_von(self, regler).any(|wert| wert > letzte)
        })
    }

    /// Ob eine Spur selbst einen Regler jenseits dieser Liste stellt.
    fn hat_spaete_stufe_am_geraet(&self, stufen: &[(&str, f64)]) -> bool {
        self.tracks.iter().any(|t| {
            let TrackContent::Instrument { instrument } = &t.content else {
                return false;
            };
            stufen.iter().any(|&(regler, letzte)| {
                let wert = instrument.parameters.get(regler).and_then(Value::as_f64);
                wert.is_some_and(|wert| wert > letzte)
            })
        })
    }

    /// Ob eine Fahrt einen Effektregler bewegt, der nach seiner Art dazukam. Am Effekt selbst muss er dafür nicht stehen,
    /// und ein Leser von Schemaversion 4 weist mit der Bahn das ganze Projekt ab.
    fn faehrt_spaeten_effektregler(&self) -> bool {
        self.automation.iter().any(|l| {
            l.effect_id.as_ref().is_some_and(|id| {
                self.effekte().any(|e| {
                    &e.id == id
                        && spureffekte::vorgabe_wenn_er_fehlt(e.kind, &l.parameter).is_some()
                })
            })
        })
    }

    fn braucht_version_5(&self) -> bool {
        let global = self.global_sequencer.iter().map(|g| &g.state);
        let decks = self.decks.iter().filter_map(|d| d.sequencer.as_ref());
        self.patterns.iter().any(|m| m.notes.befund().zufall)
            || self.effekte().any(|e| !e.kennt_version_4())
            || global.chain(decks).any(|s| !s.kennt_version_4())
            || self.hat_spaete_stufe(STUFEN_VERSION_5)
            || self.faehrt_spaeten_effektregler()
    }

    /// Was seit den Paketen an Feldern, Stufen oder solchen Schaltern dazukommt, fragt hier nach, nie weiter unten.
    fn braucht_version_9(&self) -> bool {
        self.patterns.iter().any(|m| m.tempo_bpm.is_some())
    }

    /// Geschlossen.
    fn braucht_version_8(&self) -> bool {
        self.hat_spaete_stufe(STUFEN_VERSION_8) || self.hat_spaete_stufe_am_geraet(STUFEN_VERSION_8)
    }

    /// Geschlossen.
    fn braucht_version_7(&self) -> bool {
        self.hat_spaete_stufe(STUFEN_VERSION_7)
            || self.patterns.iter().any(|m| m.notes.befund().silben)
    }

    /// Ob ein Leser von Version 5 beim Laden etwas verlöre: Fahrten im Ablauf und die Weite. Geschlossen.
    fn braucht_version_6(&self) -> bool {
        let global = self.global_sequencer.iter().map(|g| &g.state);
        let mut alle = global.chain(self.decks.iter().filter_map(|d| d.sequencer.as_ref()));
        alle.any(|s| {
            s.chain.iter().any(|glied| !glied.sweeps.is_empty())
                || s.mix.as_ref().is_some_and(|m| !m.kennt_version_5())
        })
    }

    /// Die kleinste Schemaversion, die diesen Inhalt trägt.
    pub fn noetige_schema_version(&self) -> u32 {
        if self.braucht_version_9() {
            return SCHEMA_VERSION_MAX;
        }
        if self.braucht_version_8() {
            return SCHEMA_VERSION_8;
        }
        if self.braucht_version_7() {
            return SCHEMA_VERSION_7;
        }
        if self.braucht_version_6() {
            return SCHEMA_VERSION_6;
        }
        if self.braucht_version_5() {
            return SCHEMA_VERSION_5;
        }
        let instrumente = |ids: &[ObjectId]| {
            ids.iter()
                .filter(|id| {
                    self.tracks.iter().any(|t| {
                        &t.id == *id && matches!(t.content, TrackContent::Instrument { .. })
                    })
                })
                .count()
        };
        let breit = self
            .global_sequencer
            .iter()
            .map(|g| instrumente(&g.track_ids))
            .chain(
                self.decks
                    .iter()
                    .filter(|d| d.sequencer.is_some())
                    .map(|d| instrumente(&d.track_ids)),
            )
            .any(|n| n > STIMMEN_SCHEMA_3);
        if breit || seq_freeze::hat_freeze(self) {
            SCHEMA_VERSION_BREIT
        } else {
            SCHEMA_VERSION
        }
    }
}
