//! Kleiner, vorallokierbarer Vertrag zwischen Planungs- und Audiothread.
//!
//! In diesem Modul stehen absichtlich weder `String` noch Projektobjekte in einem
//! Callbackereignis. Der Audiothread liest danach nur noch feste Zahlenwerte.

use super::PlanningError;

/// Deck A bis P verwenden 0 bis 15. 255 bezeichnet den globalen Sequenzer.
pub const GLOBAL_ADDRESS: u8 = u8::MAX;

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct ObjectHandle(pub u32);

impl ObjectHandle {
    pub const UNBOUND: Self = Self(u32::MAX);
}

#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(transparent)]
pub struct ParameterHandle(pub u16);

/// Eine Wiedergabeinstanz bleibt auch bei zwei Clips desselben Patterns eindeutig.
#[derive(Debug, Clone, Copy, PartialEq, Eq, PartialOrd, Ord, Hash)]
#[repr(C)]
pub struct EventIdentity {
    pub container: ObjectHandle,
    pub event: ObjectHandle,
    /// Wiederholung innerhalb eines Clips oder einer Patternkette.
    pub occurrence: u32,
    /// Durchlauf einer Transportloop.
    pub loop_iteration: u32,
    /// Ratchet-Teilanschlag derselben Note.
    pub sub_index: u16,
    pub reserved: u16,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum CallbackEventKind {
    NoteOn,
    NoteOff,
    TriggerOn,
    TriggerOff,
    ClipStart,
    ClipStop,
    Automation,
    PatternSwitch,
    TransportReset,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum CallbackNoteMode {
    Gate,
    OneShot,
    /// Eine Note, die an der Einstiegsstelle schon liegt: Jemand startet, springt oder wechselt das Muster mitten in
    /// ihr. Sie setzt dort ein, wenn der Klang ihrer Spur einen Ton hält (`Sequenzer::haelt_ton`) oder eine Aufnahme
    /// spielt, die an der Stelle noch läuft. Als `TriggerOn` ist es ein Einzelschlag; den holt nur eine Aufnahme nach.
    Liegend,
    /// Ein Einzelschlag vor dem Anfang eines Kreises, an dessen Naht nachgeholt: Wie bei [`Self::Liegend`] setzt nur eine
    /// lange Aufnahme ein. Seine Gruppe schneidet er nicht.
    Naht,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum CallbackClipKind {
    Audio,
    Pattern,
    Automation,
    Arrangement,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
#[repr(u8)]
pub enum ResetReason {
    Seek,
    Loop,
    Stop,
    /// Ein Sprung in einen Kreis oder an seinen Anfang zurück: ein Schleifenpunkt, an dem dazu jede Aufnahme endet, die
    /// mindestens so lang ist wie er. Sie läge sonst in der nächsten Runde über sich selbst.
    Kreis {
        /// Wie lang er ist, in Geräteframes.
        frames: u32,
    },
}

/// Kurven einer [`CallbackData::Fahrt`], dieselben drei wie
/// `projekt::automation::Kurve`. Zahlen statt Enum, damit das Ereignis klein und
/// ohne Abhängigkeit auf den Projektteil bleibt.
pub const FAHRT_LINEAR: u8 = 0;
pub const FAHRT_GEHALTEN: u8 = 1;
pub const FAHRT_EXPONENTIELL: u8 = 2;
/// Keine Strecke: Das Ziel wird freigegeben, der Reglerwert der Spur gilt wieder.
pub const FAHRT_FREI: u8 = u8::MAX;

/// Varianten bleiben Copy und enthalten keine indirekten Daten.
#[derive(Debug, Clone, Copy, PartialEq)]
pub enum CallbackData {
    Note {
        pitch: u8,
        velocity: u8,
        release_velocity: u8,
        mode: CallbackNoteMode,
        vor: u32,
        /// Welche Silbe der Aufnahme der Ton singt, ab 1; 0: Das Gerät entscheidet wie ohne Silben.
        silbe: u8,
        /// Wie lang der Ton gedacht ist, in Ticks: Eine gesungene Silbe schließt mit ihrem Auslaut, wenn die Note endet.
        laenge: u32,
    },
    Clip {
        kind: CallbackClipKind,
        resource: ObjectHandle,
        source_frame: u64,
        gain: f32,
    },
    Automation {
        parameter: ParameterHandle,
        value: f32,
    },
    /// Eine Strecke zwischen zwei Stützpunkten einer Musterbahn auf einen
    /// Geräteregler. Der Callback fährt sie selbst im Kontrolltakt
    /// (`audio/sequenzer/fahrten.rs`); der Plan trägt nur Anfang und Ende.
    ///
    /// `von`/`bis` sind die Werte der ganzen Strecke (linker und rechter Punkt),
    /// `t0`/`t1` der Anteil, den dieses Ereignis davon fährt — ein Musterfenster kann
    /// eine Strecke anschneiden, und eine angeschnittene exponentielle Strecke ist
    /// keine neue exponentielle Strecke.
    Fahrt {
        parameter: ParameterHandle,
        kurve: u8,
        frames: u32,
        von: f32,
        bis: f32,
        t0: f32,
        t1: f32,
    },
    Pattern {
        pattern: ObjectHandle,
    },
    /// Tempo je Muster: Am Anfang jedes Musterfensters stellt der Sequenzer sein Tempo, noch vor dem Klang. Danach
    /// laufen Taktdelay, Ausweichen, Inserts und Geräte im Takt so schnell wie der Plan. Nur im Live-Plan und nur, wenn
    /// ein Muster dieses Sequenzers ein eigenes Tempo trägt; ein Render kennt sein Tempo vor dem ersten Frame.
    Tempo {
        bpm: f64,
    },
    /// Klang je Muster: Am Anfang jedes Musterfensters setzt der Sequenzer den Klangsatz des
    /// Musterplatzes `platz` (Index in `patternIds` des Besitzers) aus seiner Tafel. Nur im Plan des globalen
    /// Sequenzers und nur, wenn das Projekt `extensions.musterKlang` trägt; Art `PatternSwitch`.
    Klang {
        platz: u8,
    },
    Reset {
        reason: ResetReason,
    },
}

/// Der Payload nennt den absoluten Geraetestart, das Ereignis den Offset im
/// aktuellen Block.
#[derive(Debug, Clone, Copy, PartialEq)]
#[repr(C)]
pub struct CallbackEvent {
    pub data: CallbackData,
    pub identity: EventIdentity,
    pub sample_offset: u32,
    pub target: ObjectHandle,
    pub kind: CallbackEventKind,
    pub deck_address: u8,
    /// Der Musterplatz des Fensters, aus dem eine Fahrt, ein Punkt einer Musterbahn oder ein Musterwechsel stammt:
    /// 1 + Platz des Musters in `patternIds` seines Besitzers, wie das Pult zählt; 0, wenn das Ereignis keinem Muster
    /// eines Besitzers gehört. Daran erkennt der Sequenzer die Bahn des Musters, die die Hand beim Loslassen
    /// ausgeschaltet hat (`audio/sequenzer/ruhe.rs`).
    pub muster: u16,
}

// Der Vertrag ist eine Uebersetzungsbedingung und nicht nur eine Messung im
// Test: spaetere Felder duerfen ein Ringelement nicht unbemerkt vergroessern.
const _: () = assert!(std::mem::size_of::<CallbackEvent>() <= 64);

/// Der Besitzer legt die maximale Ereigniszahl beim Streamaufbau fest. Ein
/// Block darf die Kapazitaet nicht still vergroessern: bei zu kleiner Planung
/// wird vor jeder Zustandsaenderung ein eindeutiger Fehler geliefert.
#[derive(Debug)]
pub struct CallbackPayload {
    device_start_frame: u64,
    frames: u32,
    generation: u32,
    /// Wo der Lauf am ersten Frame des Pakets steht, in Schlaegen. Ueber eine Schleife laeuft die Zahl weiter,
    /// wie im Render, der die Durchlaeufe hintereinanderlegt. `None`, solange nichts spielt.
    lage: Option<f64>,
    events: Vec<CallbackEvent>,
}

impl CallbackPayload {
    pub fn with_capacity(capacity: usize) -> Self {
        Self {
            device_start_frame: 0,
            frames: 0,
            generation: 0,
            lage: None,
            events: Vec::with_capacity(capacity),
        }
    }

    /// `#[cfg(test)]`: Die Kapazitaet steht beim Bau fest
    /// (`EREIGNISSE_PRO_PAKET`); im Betrieb fragt sie niemand nach. Die
    /// Tests pruefen damit, dass ein zu kleiner Plan absagt, statt still zu
    /// wachsen.
    #[cfg(test)]
    pub fn capacity(&self) -> usize {
        self.events.capacity()
    }

    pub fn events(&self) -> &[CallbackEvent] {
        &self.events
    }

    pub fn device_start_frame(&self) -> u64 {
        self.device_start_frame
    }

    pub fn frames(&self) -> u32 {
        self.frames
    }

    pub fn generation(&self) -> u32 {
        self.generation
    }

    /// Der Schlag am ersten Frame ([`Self::lage`], das Feld): die eine Taktlage fuer Takttor, Bewegungen und Geraete,
    /// live wie im Render.
    pub fn lage(&self) -> Option<f64> {
        self.lage
    }

    /// `#[cfg(test)]`: Der Callback rechnet den Geraeteframe selbst aus
    /// Blockanfang und Offset (`AudioZeitlinie::wende_frame`); diese
    /// Kurzform ist die Zusicherung der Tests, dass beide Wege dieselbe
    /// Zahl ergeben.
    #[cfg(test)]
    pub fn event_device_frame(&self, event: &CallbackEvent) -> Option<u64> {
        self.device_start_frame
            .checked_add(u64::from(event.sample_offset))
    }

    pub(super) fn begin(
        &mut self,
        device_start_frame: u64,
        frames: u32,
        generation: u32,
        lage: Option<f64>,
        required: usize,
    ) -> Result<(), PlanningError> {
        self.events.clear();
        if required > self.events.capacity() {
            return Err(PlanningError::CapacityExceeded {
                required,
                capacity: self.events.capacity(),
            });
        }
        self.device_start_frame = device_start_frame;
        self.frames = frames;
        self.generation = generation;
        self.lage = lage;
        Ok(())
    }

    pub(super) fn push(&mut self, event: CallbackEvent) {
        debug_assert!(self.events.len() < self.events.capacity());
        self.events.push(event);
    }
}
