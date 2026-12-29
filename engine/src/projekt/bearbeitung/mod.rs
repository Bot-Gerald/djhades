//! Der gemeinsame Bearbeitungsdienst des Projektmodells.
//!
//! Der Dienst besitzt das Projekt *nicht*.
//!
//! Eine Operation ist: bestimmte Objekte des Dokuments werden auf diesen
//! Stand gesetzt. Die Noten eines Musters, die Punkte einer Automationsspur,
//! ganze Clips, Spuren, Arrangements, Quellen, Muster und Automationsspuren
//! (`Struktur`) und die Kopfwerte des Dokuments (`Feld`: Tempo, Master, Mixer,
//! Routing, Sequenzer, Decks, ...). Gemerkt wird dabei nie ein Projekt,
//! sondern der Unterschied: je Operation das Objekt, wie es danach aussieht,
//! und wie es davor aussah.

mod chronik;
/// Fahrten eines Musters setzen und wegnehmen.
pub(crate) mod fahrt;
/// Die Schritte des Agenten liegen im Verlauf des Fensters.
mod geteilt;
mod kopie;
mod marke;
mod pfad;
mod struktur;
/// Der Verlauf eines Fensters überlebt sein Neuladen.
mod uebernahme;
/// Die Musterwahl steht neben dem Verlauf.
mod wahl;

pub(crate) use chronik::{Nummern, merke_geholten_stand, stand_dort, stand_zu};
pub(crate) use geteilt::teile_fach;
pub(crate) use kopie::{muster_kopieren, schleifen_mitnehmen};
pub use pfad::Glied;
pub use struktur::{Abschnittswunsch, Strukturwunsch, strukturieren};
use uebernahme::Tafel;
#[cfg(test)]
pub(crate) use uebernahme::heutige_sitzung;
pub(crate) use uebernahme::{kennung_gilt, verbinde, verfalle};
pub(crate) use wahl::wahl_heilen;

use super::{
    Arrangement, AutomationLane, AutomationMode, AutomationPoint, Clip, Note, ObjectId, Pattern,
    Project, Source, Track,
};
use serde::{Deserialize, Serialize};
use std::collections::VecDeque;
use std::collections::{HashMap, HashSet};
use std::sync::{Arc, Mutex, OnceLock};

/// Wie viel Historie ein Projekt und eine Sitzung zusammen wiegen duerfen.
///
/// 16 MiB. Laeuft es voll, fallen die aeltesten Eintraege heraus.
pub const VERLAUF_BUDGET_BYTES: usize = 16 * 1024 * 1024;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum EditErrorCode {
    /// Es liegt nichts zum Zuruecknehmen (oder Wiederholen) bereit.
    HistoryEmpty,
    /// Bei der Engine liegt ein anderer Stand, als die Historie erwartet.
    RevisionConflict,
    MissingObject,
    /// Die Tat passt nicht auf das, worauf sie zeigt — eine Grenze, ein beschnittener
    /// Abschnitt, eine leere Auswahl.
    NotApplicable,
    /// Jemand hat ein Objekt veraendert, das dieser Schritt nennt: Er liesse sich nur
    /// bewegen, indem diese Aenderung ueberschrieben wuerde — also wird er nicht
    /// bewegt, und der Aufrufer sagt es. 409, wie jeder Konflikt.
    ObjectChanged,
}

/// Die Fehlerantwort. Sie traegt beide Revisionen, damit die Oberflaeche
/// „aktualisieren und noch einmal" anbieten kann, ohne Text zu deuten.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct EditError {
    pub code: EditErrorCode,
    pub message: String,
    pub expected_revision: Option<String>,
    pub current_revision: Option<String>,
}

impl EditError {
    pub(super) fn neu(code: EditErrorCode, message: impl Into<String>) -> Self {
        Self {
            code,
            message: message.into(),
            expected_revision: None,
            current_revision: None,
        }
    }
}

impl std::fmt::Display for EditError {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.write_str(&self.message)
    }
}

/// Eine Operation: die Noten eines Musters werden auf diese Liste gesetzt.
///
/// Warum das Muster und nicht die einzelne Note die Einheit ist. Der Aufrufer
/// schickt ein ganzes Dokument (`PUT format=kanonisch`).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(tag = "art", rename_all = "camelCase")]
pub enum EditOperation {
    /// Die Noten eines Musters werden auf diese Liste gesetzt.
    Noten { pattern: ObjectId, notes: Vec<Note> },
    /// Einzelne Noten eines Musters: Die Noten mit den Kennungen in `weg` verschwinden, die Noten
    /// in `setzen` stehen danach an ihrem Platz — geänderte wie neue. Alle übrigen Noten bleiben, in
    /// ihrer Reihenfolge.
    ///
    /// So wiegt ein Griff an einer Note im Verlauf nur diese Note.
    NotenTeil {
        pattern: ObjectId,
        #[serde(default)]
        weg: Vec<ObjectId>,
        #[serde(default)]
        setzen: Vec<NotenPlatz>,
        danach: u64,
    },
    /// Die Punkte einer vorhandenen Automationsspur werden auf diese Liste gesetzt.
    ///
    /// Eine Spur wiegt Kilobytes.
    ///
    /// Nur Punkte, nicht die Spur selbst.
    Automation {
        lane: ObjectId,
        points: Vec<AutomationPoint>,
    },
    /// Ein Modus ist ein Wort; der Schritt wiegt nichts.
    AutomationModus {
        lane: ObjectId,
        mode: AutomationMode,
    },
    /// Groove eines vorhandenen Musters. Ohne sie trüge ein Dreh am Schwung das ganze Muster in den Verlauf.
    MusterGroove {
        pattern: ObjectId,
        groove: super::Groove,
    },
    /// Das eigene Tempo eines vorhandenen Musters, aus demselben Grund; `None`: Es spielt im Grundtempo.
    MusterTempo { pattern: ObjectId, bpm: Option<f64> },
    /// Warum ganze Objekte und keine Feldunterschiede. Gruppieren
    /// bewegt eine Handvoll Clips und legt ein Arrangement an; ein Clip
    /// wiegt ein paar hundert Bytes, ein Projekt mit 4096 Clips wiegt
    /// Megabytes. Der Schritt bleibt damit klein, auch wenn das Dokument
    /// gross ist — dieselbe Zusage wie beim Muster oben.
    Struktur(Box<Strukturschritt>),
    /// Ein Wert im Kopf des Dokuments wird auf diesen Stand gesetzt: `pfad[0]` ist ein Kopffeld ([`FELDER`]) oder
    /// `extensions`, danach folgen Schlüssel und Kennungen ([`Glied`], höchstens [`pfad::PFAD_TIEFE_MAX`], in den
    /// Teilbäumen der Geräte acht). `wert` ist der ganze Wert dort — `None`, wenn er fehlt (ein fehlender Schlüssel
    /// ist etwas anderes als ein JSON-`null`).
    ///
    /// Das ist der Ausgang fuer alles, was die Schnittflaeche beim Sichern nebenbei aendert: das Tempo, den Master,
    /// das Routing.
    Feld {
        pfad: Vec<Glied>,
        wert: Option<serde_json::Value>,
    },
    /// Die Reihenfolge einer Kennungsliste am Pfad: die Kennungen, wie sie danach
    /// stehen. Nur dort, wo Anhaengen und Entfernen die Reihenfolge nicht von selbst
    /// ergeben (ein Eintrag kehrt in die Mitte zurück, jemand ordnet um); ein Eintrag,
    /// den die Folge nicht nennt, bleibt an seiner Stelle.
    Folge {
        pfad: Vec<Glied>,
        kennungen: Vec<String>,
    },
}

/// Eine Note und ihr Platz in der Notenliste danach.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct NotenPlatz {
    pub index: usize,
    pub note: Note,
}

/// Wendet eine [`EditOperation::NotenTeil`] auf eine Notenliste an — in einem
/// Durchgang: Die genannten Noten (weg und gesetzt) gehen heraus, die übrigen
/// behalten ihre Reihenfolge, die gesetzten kommen an ihren Platz. Ein Platz
/// hinter dem Ende hängt an; eine Kennung, die es nicht gibt, ist schon weg.
fn noten_teil_anwenden(notes: &mut Vec<Note>, weg: &[ObjectId], setzen: &[NotenPlatz]) {
    let genannt: HashSet<&ObjectId> = weg
        .iter()
        .chain(setzen.iter().map(|platz| &platz.note.id))
        .collect();
    let mut bleiben = std::mem::take(notes)
        .into_iter()
        .filter(|n| !genannt.contains(&n.id));
    let mut plaetze: Vec<&NotenPlatz> = setzen.iter().collect();
    plaetze.sort_by_key(|platz| platz.index);
    let mut plaetze = plaetze.into_iter().peekable();
    let mut neu = Vec::new();
    loop {
        match plaetze.peek() {
            Some(platz) if platz.index <= neu.len() => {
                neu.push(platz.note.clone());
                plaetze.next();
            }
            _ => match bleiben.next() {
                Some(note) => neu.push(note),
                None => {
                    neu.extend(plaetze.map(|platz| platz.note.clone()));
                    break;
                }
            },
        }
    }
    *notes = neu;
}

/// Was sich von `von` nach `nach` an einzelnen Noten ändert: die Kennungen, die
/// verschwinden, und die Noten, die neu sind oder anders aussehen, mit ihrem
/// Platz in `nach`. `None`, wenn eine Kennung in einer der Listen doppelt steht —
/// dann ist „die Note mit dieser Kennung“ keine eindeutige Beschreibung.
fn noten_teil_von(von: &[Note], nach: &[Note]) -> Option<(Vec<ObjectId>, Vec<NotenPlatz>)> {
    let mut vorher: HashMap<&ObjectId, &Note> = HashMap::with_capacity(von.len());
    for note in von {
        if vorher.insert(&note.id, note).is_some() {
            return None;
        }
    }
    let mut da: HashSet<&ObjectId> = HashSet::with_capacity(nach.len());
    let mut setzen = Vec::new();
    for (index, note) in nach.iter().enumerate() {
        if !da.insert(&note.id) {
            return None;
        }
        if vorher.get(&note.id).is_none_or(|alt| *alt != note) {
            setzen.push(NotenPlatz {
                index,
                note: note.clone(),
            });
        }
    }
    let weg = von
        .iter()
        .filter(|note| !da.contains(&note.id))
        .map(|note| note.id.clone())
        .collect();
    Some((weg, setzen))
}

/// Der Notenschritt eines Musters von `alt` nach `neu`, hin und zurück: als
/// [`EditOperation::NotenTeil`], wenn er exakt ist und weniger Noten nennt als die beiden
/// ganzen Listen — sonst als ganze Liste ([`EditOperation::Noten`]).
///
/// Exakt heisst: In beide Richtungen angewandt ergibt er genau die Liste der
/// anderen Seite, Reihenfolge eingeschlossen. Das prüft die Funktion selbst; ordnet
/// jemand die unberührten Noten um, gilt die ganze Liste.
fn noten_schritt(pattern: &ObjectId, alt: &[Note], neu: &[Note]) -> (EditOperation, EditOperation) {
    let teil = || -> Option<(EditOperation, EditOperation)> {
        let (weg_hin, setzen_hin) = noten_teil_von(alt, neu)?;
        let (weg_zurueck, setzen_zurueck) = noten_teil_von(neu, alt)?;
        let genannt = weg_hin.len() + setzen_hin.len() + weg_zurueck.len() + setzen_zurueck.len();
        if genannt >= alt.len() + neu.len() {
            return None;
        }
        let mut probe = alt.to_vec();
        noten_teil_anwenden(&mut probe, &weg_hin, &setzen_hin);
        if probe != neu {
            return None;
        }
        let mut probe = neu.to_vec();
        noten_teil_anwenden(&mut probe, &weg_zurueck, &setzen_zurueck);
        if probe != alt {
            return None;
        }
        Some((
            EditOperation::NotenTeil {
                pattern: pattern.clone(),
                weg: weg_hin,
                setzen: setzen_hin,
                danach: noten_fingerabdruck(neu),
            },
            EditOperation::NotenTeil {
                pattern: pattern.clone(),
                weg: weg_zurueck,
                setzen: setzen_zurueck,
                danach: noten_fingerabdruck(alt),
            },
        ))
    };
    teil().unwrap_or_else(|| {
        (
            EditOperation::Noten {
                pattern: pattern.clone(),
                notes: neu.to_vec(),
            },
            EditOperation::Noten {
                pattern: pattern.clone(),
                notes: alt.to_vec(),
            },
        )
    })
}

/// Der Fingerabdruck einer ganzen Notenliste, Reihenfolge eingeschlossen — die
/// Vorbedingung eines Teilschritts, ohne die Liste zu tragen. Die Historie lebt nur im
/// Speicher dieses Prozesses; `DefaultHasher::new()` ist darin stabil.
///
/// Jedes Feld der Note geht ein, und der Compiler wacht darüber: Die Note wird
/// vollständig zerlegt.
fn noten_fingerabdruck(notes: &[Note]) -> u64 {
    use std::hash::{Hash, Hasher};
    let mut h = std::collections::hash_map::DefaultHasher::new();
    notes.len().hash(&mut h);
    for note in notes {
        let Note {
            id,
            track_id,
            start,
            duration,
            pitch,
            velocity,
            release_velocity,
            mode,
            ratchet,
            original_start,
            ratchet_shape,
            flam,
            chance,
            runde,
            silbe,
        } = note;
        id.hash(&mut h);
        track_id.hash(&mut h);
        (start.tick, start.sub_tick, duration.tick, duration.sub_tick).hash(&mut h);
        (pitch, velocity, release_velocity, ratchet).hash(&mut h);
        matches!(mode, super::NoteMode::OneShot).hash(&mut h);
        original_start.map(|t| (t.tick, t.sub_tick)).hash(&mut h);
        (ratchet_shape, flam, chance, runde, silbe).hash(&mut h);
    }
    h.finish()
}

/// Ob eine Notenliste die Wirkung einer [`EditOperation::NotenTeil`] schon trägt:
/// Keine Note aus `weg` ist da, jede aus `setzen` ist da und sieht so aus.
fn noten_teil_getragen(notes: &[Note], weg: &[ObjectId], setzen: &[NotenPlatz]) -> bool {
    let da: HashMap<&ObjectId, &Note> = notes.iter().map(|n| (&n.id, n)).collect();
    weg.iter().all(|id| !da.contains_key(id))
        && setzen
            .iter()
            .all(|platz| da.get(&platz.note.id).is_some_and(|n| **n == platz.note))
}

/// Dieselben Noten, gleich in welcher Folge: Geordnet wird beim Planen nach der Zeit, die Stelle in der Liste sagt nichts.
fn noten_gleich(ist: &[Note], soll: &[Note]) -> bool {
    if ist == soll {
        return true;
    }
    let da: HashMap<&ObjectId, &Note> = ist.iter().map(|n| (&n.id, n)).collect();
    ist.len() == soll.len()
        && da.len() == soll.len()
        && soll
            .iter()
            .all(|note| da.get(&note.id).is_some_and(|n| **n == *note))
}

/// Ob die Notenlisten, die diese Operationen nennen, genau die sind, die sie hinterlassen haben, Reihenfolge
/// eingeschlossen. Dann gelten auch ihre Plätze noch.
fn unberuehrt(project: &Project, operations: &[EditOperation]) -> bool {
    let muster = |id: &ObjectId| project.patterns.iter().find(|p| &p.id == id);
    operations.iter().all(|operation| match operation {
        EditOperation::Noten { pattern, notes } => {
            muster(pattern).is_some_and(|m| &m.notes == notes)
        }
        EditOperation::NotenTeil {
            pattern, danach, ..
        } => muster(pattern).is_some_and(|m| noten_fingerabdruck(&m.notes) == *danach),
        EditOperation::Struktur(schritt) => schritt
            .muster
            .iter()
            .all(|soll| muster(&soll.id).is_some_and(|m| m.notes == soll.notes)),
        _ => true,
    })
}

/// Nennt das Muster.
fn doppelt<'p>(project: &'p Project, operations: &[EditOperation]) -> Option<&'p str> {
    fn ort(note: &Note) -> (&ObjectId, crate::projekt::MusicalTime, u8) {
        (&note.track_id, note.start, note.pitch)
    }
    operations.iter().find_map(|operation| {
        let EditOperation::NotenTeil {
            pattern,
            weg,
            setzen,
            ..
        } = operation
        else {
            return None;
        };
        let muster = project.patterns.iter().find(|p| &p.id == pattern)?;
        let genannt: HashSet<&ObjectId> = weg
            .iter()
            .chain(setzen.iter().map(|platz| &platz.note.id))
            .collect();
        let dort: HashSet<_> = muster
            .notes
            .iter()
            .filter(|n| !genannt.contains(&n.id))
            .map(ort)
            .collect();
        setzen
            .iter()
            .any(|platz| dort.contains(&ort(&platz.note)))
            .then_some(muster.name.as_str())
    })
}

/// Die Kopfwerte des Dokuments, die der Dienst als [`EditOperation::Feld`] kennt —
/// die Namen, wie sie im Dokument stehen.
///
/// Nicht dabei, und das ist Absicht: `name`, `ppq`, `rootArrangementId` (und
/// was ein Dokument sonst an Kennung traegt). `extensions` steht nicht in der
/// Liste und ist trotzdem bekannt: je Erweiterungsschlüssel als eigener Pfad, nie
/// als Ganzes.
pub const FELDER: [&str; 10] = [
    "tempo",
    "meters",
    "decks",
    "globalSequencer",
    "routes",
    "mixer",
    "sync",
    "master",
    "devicePreferences",
    "analyses",
];

/// Die Reihenfolge innerhalb von `Project::arrangements`, `tracks`, `clips`,
/// `sources`, `patterns` und `automation` trägt keine Bedeutung — die sichtbare
/// Spurfolge steht in `Arrangement::track_ids`, die der Muster im Sequenzer.
/// Darum darf [`apply`] neue Objekte hinten anhängen, und [`wertgleich`]
/// (und [`inhalt`]) vergleicht diese Listen als Mengen. Das ist keine
/// Bequemlichkeit: Ein Schreiben der Schnittfläche hängt ihre Audiospuren
/// hinten an die Liste, ohne dass sich an ihnen etwas ändert — ein Vergleich
/// nach Reihenfolge fände nach jedem Zurücknehmen einen Unterschied, den es
/// fachlich nicht gibt.
#[derive(Debug, Clone, Default, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct Strukturschritt {
    pub arrangements_weg: Vec<ObjectId>,
    pub arrangements: Vec<Arrangement>,
    pub spuren_weg: Vec<ObjectId>,
    pub spuren: Vec<Track>,
    pub clips_weg: Vec<ObjectId>,
    pub clips: Vec<Clip>,
    /// Quellen, die verschwinden.
    ///
    /// Warum die Quellen mit dazugehören. Eine spektral gedämpfte Fassung ist eine
    /// neue Quelle (`SourceOrigin::Derived`), und der Clip zeigt danach auf sie.
    #[serde(default)]
    pub quellen_weg: Vec<ObjectId>,
    /// Quellen, die so aussehen sollen — neue eingeschlossen.
    #[serde(default)]
    pub quellen: Vec<Source>,
    /// Muster, die verschwinden.
    ///
    /// Warum auch Muster ganz. Die Noten eines vorhandenen Musters gehen als eigene
    /// Operation (`Noten`); kommt aber ein Muster dazu oder aendert sich ausser den
    /// Noten etwas an ihm (Laenge, Groove, Besitzer), ist das ein ganzes Objekt wie ein
    /// Clip.
    #[serde(default)]
    pub muster_weg: Vec<ObjectId>,
    /// Muster, die so aussehen sollen — neue eingeschlossen.
    #[serde(default)]
    pub muster: Vec<Pattern>,
    /// Automationsspuren, die verschwinden.
    ///
    /// Die Punkte und der Modus einer vorhandenen Spur gehen als eigene
    /// Operationen; eine neue Spur (der erste Punkt der Bahn) oder eine,
    /// deren Ziel oder Parameter sich aendert, ist ein ganzes Objekt.
    #[serde(default)]
    pub automation_weg: Vec<ObjectId>,
    /// Automationsspuren, die so aussehen sollen — neue eingeschlossen.
    #[serde(default)]
    pub automation: Vec<AutomationLane>,
}

impl Strukturschritt {
    fn leer(&self) -> bool {
        self.arrangements_weg.is_empty()
            && self.arrangements.is_empty()
            && self.spuren_weg.is_empty()
            && self.spuren.is_empty()
            && self.clips_weg.is_empty()
            && self.clips.is_empty()
            && self.quellen_weg.is_empty()
            && self.quellen.is_empty()
            && self.muster_weg.is_empty()
            && self.muster.is_empty()
            && self.automation_weg.is_empty()
            && self.automation.is_empty()
    }

    /// Wovon dieser Schritt handelt — fuer die Anzeige des Verlaufs.
    ///
    /// Clips, Arrangements und Quellen sind der Schnitt. Kommen nur Muster oder
    /// Automationsspuren dazu (die erste Note legt auch eine Spur an), handelt der
    /// Schritt von ihnen.
    fn art(&self) -> &'static str {
        let schnitt = !(self.arrangements_weg.is_empty()
            && self.arrangements.is_empty()
            && self.clips_weg.is_empty()
            && self.clips.is_empty()
            && self.quellen_weg.is_empty()
            && self.quellen.is_empty());
        if schnitt {
            "schnitt"
        } else if !(self.muster_weg.is_empty() && self.muster.is_empty()) {
            "noten"
        } else if !(self.automation_weg.is_empty() && self.automation.is_empty()) {
            "automation"
        } else {
            "schnitt"
        }
    }
}

/// Eine Transaktion: der Weg hin und der Weg zurueck.
#[derive(Debug, Clone, PartialEq)]
pub struct Transaction {
    pub forward: Vec<EditOperation>,
    pub backward: Vec<EditOperation>,
}

/// Wie viele Schritte je Stapel in der Liste des sichtbaren Verlaufs stehen. Die
/// Tiefe nennen `undo_groups` und `redo_groups` immer ganz; die Liste zeigt die
/// neuesten — eine Antwort, die jeden der Hunderte Schritte einzeln nennt,
/// waere die Anzeige nicht wert.
pub const VERLAUF_LISTE_MAX: usize = 100;

/// Ein Schritt in der Liste des sichtbaren Verlaufs.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct StepInfo {
    pub label: String,
    /// Wovon er handelt: `noten`, `automation`, `schnitt`, `projekt` oder `gemischt`.
    pub kind: String,
}

/// Der gemessene Stand einer Historie.
#[derive(Debug, Clone, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub struct HistoryStats {
    pub budget_bytes: usize,
    pub used_bytes: usize,
    pub undo_groups: usize,
    pub redo_groups: usize,
    pub undo_label: Option<String>,
    /// Und was der naechste Wiederholen-Schritt wieder taete.
    pub redo_label: Option<String>,
    /// Die gueltigen Schritte, aelteste zuerst — bis zu [`VERLAUF_LISTE_MAX`] der neuesten.
    pub undo_steps: Vec<StepInfo>,
    /// Die zurueckgenommenen Schritte in der Reihenfolge, in der sie wieder
    /// vorgefahren wuerden (der naechste zuerst).
    pub redo_steps: Vec<StepInfo>,
}

impl HistoryStats {
    fn leer() -> Self {
        Self {
            budget_bytes: VERLAUF_BUDGET_BYTES,
            used_bytes: 0,
            undo_groups: 0,
            redo_groups: 0,
            undo_label: None,
            redo_label: None,
            undo_steps: Vec::new(),
            redo_steps: Vec::new(),
        }
    }
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Recorded {
    /// Die Aenderung ist bekannt und liegt als Rueckgaengig-Schritt bereit.
    Gemerkt(HistoryStats),
    Nichts(HistoryStats),
    /// Der Dienst kennt diese Aenderung nicht; alles Gemerkte ist verworfen.
    /// `grund` nennt, woran es liegt (die Felder, die er nicht kennt).
    Unbekannt {
        verworfen: usize,
        grund: String,
    },
    /// Die Aenderung ist bekannt, passt aber allein nicht ins Budget.
    ZuGross(HistoryStats),
}

/// In welche Richtung ein Plan laeuft.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Direction {
    Undo,
    Redo,
}

impl Direction {
    pub fn wort(self) -> &'static str {
        match self {
            Self::Undo => "rueckgaengig",
            Self::Redo => "wiederholen",
        }
    }
}

/// Was zu tun ist, um einen Schritt zurueck (oder wieder vor) zu gehen.
///
/// Geplant und vollzogen sind zwei Schritte, weil zwischen ihnen die
/// Platte liegt: [`plan`] fasst die Historie nicht an, der Aufrufer schreibt,
/// und erst [`committed`] verschiebt den Eintrag. Ein gescheitertes
/// Schreiben laesst damit Datei und Historie beide unveraendert.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub label: String,
    pub operations: Vec<EditOperation>,
    schritt: Arc<Entry>,
    verschoben: bool,
    /// Was statt seiner auf den anderen Stapel geht: derselbe Schritt, auf dem Stand von jetzt gemessen.
    als: Option<Arc<Entry>>,
    /// Ein Gast fährt seinen Schritt im Verlauf eines Fensters: Geht er nicht, bleibt er dort liegen ([`geteilt`]).
    pub(crate) bleibt: bool,
}

/// Ein Eintrag der Historie — Vorwaerts, Inverses und sein gemessenes Gewicht.
#[derive(Debug, Clone, PartialEq, Serialize)]
struct Entry {
    label: String,
    /// Wovon der Schritt handelt (siehe [`art`]) — fuer die Anzeige.
    kind: &'static str,
    forward: Vec<EditOperation>,
    backward: Vec<EditOperation>,
    #[serde(skip)]
    bytes: usize,
    /// Die Sitzung, die ihn als Gast in dieses Fach gelegt hat ([`geteilt`]); `None`: der, dem es gehört.
    #[serde(skip)]
    gast: Option<u32>,
}

impl Entry {
    fn gemessen(
        label: String,
        kind: &'static str,
        forward: Vec<EditOperation>,
        backward: Vec<EditOperation>,
    ) -> Self {
        let mut entry = Self {
            label,
            kind,
            forward,
            backward,
            bytes: 0,
            gast: None,
        };
        entry.bytes = serde_json::to_vec(&entry).map_or(usize::MAX, |b| b.len());
        entry
    }

    fn von_gast(mut self, gast: Option<u32>) -> Self {
        self.gast = gast;
        self
    }

    fn info(&self) -> StepInfo {
        StepInfo {
            label: self.label.clone(),
            kind: self.kind.to_string(),
        }
    }
}

/// Die Schritte sind geteilt: Dieselben stehen in der [`chronik`].
#[derive(Debug, Default)]
struct History {
    undo: VecDeque<Arc<Entry>>,
    redo: VecDeque<Arc<Entry>>,
    /// Die Revision, von der diese Historie glaubt, dass sie in der Datei steht.
    revision: String,
    /// Die Bearbeitungsnummer, auf der der oberste Schritt ein geholter Stand ist ([`merke_geholten_stand`]).
    geholt: Option<u64>,
}

impl History {
    fn bytes(&self) -> usize {
        self.undo.iter().chain(&self.redo).map(|e| e.bytes).sum()
    }

    fn stapel(&self, richtung: Direction) -> &VecDeque<Arc<Entry>> {
        match richtung {
            Direction::Undo => &self.undo,
            Direction::Redo => &self.redo,
        }
    }

    /// Nimmt diesen Schritt von seinem Stapel und legt `als` auf den anderen. `false`: Er liegt nicht hier.
    fn bewege(&mut self, schritt: &Arc<Entry>, als: &Arc<Entry>, richtung: Direction) -> bool {
        let (von, nach) = match richtung {
            Direction::Undo => (&mut self.undo, &mut self.redo),
            Direction::Redo => (&mut self.redo, &mut self.undo),
        };
        let stelle = von.iter().rposition(|e| Arc::ptr_eq(e, schritt));
        if stelle.and_then(|i| von.remove(i)).is_none() {
            return false;
        }
        nach.push_back(Arc::clone(als));
        true
    }

    /// Der Stand dieses Fachs; mit `gast` nur, was diese Sitzung hineingelegt hat.
    fn stats_von(&self, gast: Option<u32>) -> HistoryStats {
        let gehoert = |e: &&Arc<Entry>| gast.is_none() || e.gast == gast;
        let undo: Vec<&Arc<Entry>> = self.undo.iter().filter(gehoert).collect();
        let redo: Vec<&Arc<Entry>> = self.redo.iter().filter(gehoert).collect();
        let uebersprungen = undo.len().saturating_sub(VERLAUF_LISTE_MAX);
        HistoryStats {
            budget_bytes: VERLAUF_BUDGET_BYTES,
            used_bytes: self.bytes(),
            undo_groups: undo.len(),
            redo_groups: redo.len(),
            undo_label: undo.last().map(|e| e.label.clone()),
            redo_label: redo.last().map(|e| e.label.clone()),
            undo_steps: undo.iter().skip(uebersprungen).map(|e| e.info()).collect(),
            // Der naechste Schritt zum Wiederholen liegt hinten im Stapel.
            redo_steps: redo
                .iter()
                .rev()
                .take(VERLAUF_LISTE_MAX)
                .map(|e| e.info())
                .collect(),
        }
    }
}

/// Projekt und Sitzung: Zwei offene Oberflaechen teilen sich keinen
/// Rueckgaengig-Stapel. Wer keine Sitzung nennt, landet im sitzungslosen Fach.
/// Gebaut wird ein Schluessel nur in [`Tafel::fach`].
type Key = (String, Option<u32>);

static TAFEL: OnceLock<Mutex<Tafel>> = OnceLock::new();

fn tafel() -> std::sync::MutexGuard<'static, Tafel> {
    TAFEL
        .get_or_init(|| Mutex::new(Tafel::default()))
        .lock()
        .unwrap_or_else(|e| e.into_inner())
}

/// Ob zwei Dokumente wertgleich sind — die laufende Nummer und das
/// Herkunftsprotokoll ausgenommen.
///
/// `edit_revision` zaehlt jede Bearbeitung mit und steigt auch beim Zuruecknehmen.
/// Ein Vergleich, der sie einschlosse, faende nach jedem Rueckgaengig einen
/// Unterschied, den es fachlich nicht gibt.
fn wertgleich(a: &Project, b: &Project) -> bool {
    a == b || json_gleich(&inhalt(a), &inhalt(b))
}

/// Gleicht in `probe` an `ziel` an, was [`normiert`] auf beiden Seiten ohnehin gleichmacht (laufende Nummer,
/// Schemaversion, Herkunftsprotokoll). Am Ergebnis von [`wertgleich`] ändert das nichts — aber sein schneller Weg `==`
/// trifft dann.
fn angleichen(probe: &mut Project, ziel: &Project) {
    probe.edit_revision = ziel.edit_revision;
    probe.schema_version = ziel.schema_version;
    if probe.legacy != ziel.legacy {
        probe.legacy.clone_from(&ziel.legacy);
    }
}

/// Ob zwei JSON-Werte dasselbe sagen — Zahlen als Zahlen, nicht als
/// Darstellung.
///
/// `serde_json` unterscheidet `1.0` (Kommazahl) von `1` (ganze Zahl), und seine
/// Gleichheit tut es auch. Ein Dokument, das durch die Oberflaeche geht
/// (`JSON.parse`, dann `JSON.stringify`), verliert aber jedes `.0`.
fn json_gleich(a: &serde_json::Value, b: &serde_json::Value) -> bool {
    use serde_json::Value;
    match (a, b) {
        (Value::Number(x), Value::Number(y)) => x == y || x.as_f64() == y.as_f64(),
        (Value::Array(x), Value::Array(y)) => {
            x.len() == y.len()
                && x.iter()
                    .zip(y)
                    .all(|(links, rechts)| json_gleich(links, rechts))
        }
        (Value::Object(x), Value::Object(y)) => {
            x.len() == y.len()
                && x.iter().all(|(schluessel, links)| {
                    y.get(schluessel)
                        .is_some_and(|rechts| json_gleich(links, rechts))
                })
        }
        _ => a == b,
    }
}

/// Ob zwei Objekte desselben Typs dasselbe sagen: gleich, oder als Dokument
/// gleich (siehe [`json_gleich`]). Der schnelle Weg ist `==`; nur wenn der
/// verneint, wird serialisiert — also nur an den wenigen Objekten, die sich
/// wirklich unterscheiden koennten. Auch die Freeze-Prüfung fragt so.
pub(crate) fn objekt_gleich<T: PartialEq + Serialize>(a: &T, b: &T) -> bool {
    a == b
        || match (serde_json::to_value(a), serde_json::to_value(b)) {
            (Ok(links), Ok(rechts)) => json_gleich(&links, &rechts),
            _ => false,
        }
}

/// Dasselbe Dokument ohne laufende Nummer und Herkunftsprotokoll und mit
/// sortierten Objektlisten (siehe [`Strukturschritt`]: Die Reihenfolge
/// innerhalb dieser Listen traegt keine Bedeutung).
///
/// Und ohne Schemaversion: Sie folgt beim Schreiben aus dem Inhalt
/// (`Project::noetige_schema_version`) — ein Dokument, das durch die
/// 33. Spur Version 4 wird, hat sich in genau dieser Spur geaendert, nicht
///     zusaetzlich in einem Feld, das der Dienst nicht kennt.
fn normiert(p: &Project) -> Project {
    let mut n = p.clone();
    n.edit_revision = 0;
    n.schema_version = super::SCHEMA_VERSION;
    n.legacy.clear();
    n.arrangements
        .sort_by(|links, rechts| links.id.cmp(&rechts.id));
    n.tracks.sort_by(|links, rechts| links.id.cmp(&rechts.id));
    n.clips.sort_by(|links, rechts| links.id.cmp(&rechts.id));
    n.sources.sort_by(|links, rechts| links.id.cmp(&rechts.id));
    n.patterns.sort_by(|links, rechts| links.id.cmp(&rechts.id));
    n.automation
        .sort_by(|links, rechts| links.id.cmp(&rechts.id));
    n
}

/// Der Inhalt eines Dokuments nach der Gleichheit des Dienstes, als JSON:
/// ohne laufende Nummer und Herkunftsprotokoll, die Objektlisten nach Kennung
/// sortiert. Zwei Staende mit demselben Inhalt klingen und zeigen dasselbe.
///
/// Die Tests und die Proben fragen so — nicht nach den Bytes der Datei, die ein
/// Zuruecknehmen nie wiederherstellt: Nummer und Herkunft zaehlen jede Bearbeitung
/// mit, und ein Schreiben der Schnittflaeche haengt ihre Audiospuren hinten an die
/// Liste, ohne dass sich an ihnen etwas aendert.
pub(crate) fn inhalt(p: &Project) -> serde_json::Value {
    serde_json::to_value(normiert(p)).unwrap_or_default()
}

/// Setzt oder entfernt, was die Operationen nennen.
///
/// Die Feld- und Folgeoperationen laufen gesammelt am Ende ([`pfad::anwenden`]):
/// Sie betreffen nur Kopfwerte und Erweiterungen, die Objektoperationen nur
/// Muster, Spuren, Clips und ihre Geschwister — keine Reihenfolge zwischen beiden
/// aendert das Ergebnis, und so geht jedes Kopffeld nur einmal durch JSON.
pub fn apply(project: &mut Project, operations: &[EditOperation]) -> Result<(), EditError> {
    let mut pfade: Vec<&EditOperation> = Vec::new();
    for operation in operations {
        match operation {
            EditOperation::Noten { pattern, notes } => {
                let Some(ziel) = project.patterns.iter_mut().find(|p| &p.id == pattern) else {
                    return Err(EditError::neu(
                        EditErrorCode::MissingObject,
                        format!(
                            "Das Muster {} gibt es nicht mehr - diese Bearbeitung laesst sich nicht anwenden",
                            pattern.0
                        ),
                    ));
                };
                ziel.notes = notes.clone().into();
            }
            EditOperation::NotenTeil {
                pattern,
                weg,
                setzen,
                ..
            } => {
                let Some(ziel) = project.patterns.iter_mut().find(|p| &p.id == pattern) else {
                    return Err(EditError::neu(
                        EditErrorCode::MissingObject,
                        format!(
                            "Das Muster {} gibt es nicht mehr - diese Bearbeitung laesst sich nicht anwenden",
                            pattern.0
                        ),
                    ));
                };
                noten_teil_anwenden(&mut ziel.notes, weg, setzen);
            }
            EditOperation::Automation { lane, points } => {
                let Some(ziel) = project.automation.iter_mut().find(|l| &l.id == lane) else {
                    return Err(EditError::neu(
                        EditErrorCode::MissingObject,
                        format!(
                            "Die Automationsspur {} gibt es nicht mehr - diese Bearbeitung laesst sich nicht anwenden",
                            lane.0
                        ),
                    ));
                };
                ziel.points.clone_from(points);
            }
            EditOperation::AutomationModus { lane, mode } => {
                let Some(ziel) = project.automation.iter_mut().find(|l| &l.id == lane) else {
                    return Err(EditError::neu(
                        EditErrorCode::MissingObject,
                        format!(
                            "Die Automationsspur {} gibt es nicht mehr - ihr Modus laesst sich nicht setzen",
                            lane.0
                        ),
                    ));
                };
                ziel.mode = *mode;
            }
            EditOperation::MusterGroove { pattern, groove } => {
                let Some(ziel) = project.patterns.iter_mut().find(|p| &p.id == pattern) else {
                    return Err(EditError::neu(
                        EditErrorCode::MissingObject,
                        format!(
                            "Das Muster {} gibt es nicht mehr - sein Schwung laesst sich nicht setzen",
                            pattern.0
                        ),
                    ));
                };
                ziel.groove.clone_from(groove);
            }
            EditOperation::MusterTempo { pattern, bpm } => {
                let Some(ziel) = project.patterns.iter_mut().find(|p| &p.id == pattern) else {
                    return Err(EditError::neu(
                        EditErrorCode::MissingObject,
                        format!(
                            "Das Muster {} gibt es nicht mehr - sein Tempo laesst sich nicht setzen",
                            pattern.0
                        ),
                    ));
                };
                ziel.tempo_bpm = *bpm;
            }
            EditOperation::Struktur(schritt) => {
                project
                    .arrangements
                    .retain(|a| !schritt.arrangements_weg.contains(&a.id));
                project
                    .tracks
                    .retain(|t| !schritt.spuren_weg.contains(&t.id));
                project.clips.retain(|c| !schritt.clips_weg.contains(&c.id));
                project
                    .sources
                    .retain(|q| !schritt.quellen_weg.contains(&q.id));
                project
                    .patterns
                    .retain(|m| !schritt.muster_weg.contains(&m.id));
                project
                    .automation
                    .retain(|l| !schritt.automation_weg.contains(&l.id));
                for quelle in &schritt.quellen {
                    setze(&mut project.sources, quelle, |q| &q.id);
                }
                for arrangement in &schritt.arrangements {
                    setze(&mut project.arrangements, arrangement, |a| &a.id);
                }
                for spur in &schritt.spuren {
                    setze(&mut project.tracks, spur, |t| &t.id);
                }
                for clip in &schritt.clips {
                    setze(&mut project.clips, clip, |c| &c.id);
                }
                for muster in &schritt.muster {
                    setze(&mut project.patterns, muster, |m| &m.id);
                }
                for spur in &schritt.automation {
                    setze(&mut project.automation, spur, |l| &l.id);
                }
            }
            EditOperation::Feld { .. } | EditOperation::Folge { .. } => pfade.push(operation),
        }
    }
    if pfade.is_empty() {
        return Ok(());
    }
    pfad::anwenden(project, &pfade)
}

/// Ersetzt das Objekt mit dieser Kennung — oder hängt es hinten an.
fn setze<T: Clone>(liste: &mut Vec<T>, neu: &T, kennung: fn(&T) -> &ObjectId) {
    match liste.iter_mut().find(|alt| kennung(alt) == kennung(neu)) {
        Some(alt) => alt.clone_from(neu),
        None => liste.push(neu.clone()),
    }
}

/// Ob sich an diesem Muster nur Noten, Groove und Tempo geaendert haben — dann genuegen
/// die kleinen Operationen `Noten`, `MusterGroove` und `MusterTempo`; sonst ist es ein ganzes Objekt (Struktur).
fn nur_noten(alt: &Pattern, neu: &Pattern) -> bool {
    let mut probe = alt.clone();
    probe.notes.clone_from(&neu.notes);
    probe.groove.clone_from(&neu.groove);
    probe.tempo_bpm = neu.tempo_bpm;
    objekt_gleich(&probe, neu)
}

/// Dasselbe fuer eine Automationsspur: Aendern sich nur Punkte und Modus,
/// genuegen `Automation` und `AutomationModus`.
fn nur_punkte_und_modus(alt: &AutomationLane, neu: &AutomationLane) -> bool {
    let mut probe = alt.clone();
    probe.points.clone_from(&neu.points);
    probe.mode = neu.mode;
    objekt_gleich(&probe, neu)
}

/// Der Unterschied zweier Staende als Transaktion — oder der Grund, warum
/// der Dienst ihn nicht ausdruecken kann.
///
/// Alles, was ein kanonisches Dokument aendern kann, ist eine Operation (siehe Kopf
/// der Datei): die Noten eines Musters, die Punkte und der Modus einer
/// Automationsspur, ganze Objekte (Clips, Spuren, Arrangements, Quellen, Muster,
/// Automationsspuren), die Kopfwerte ([`FELDER`]) und jede Erweiterung — beide als
/// Pfade, so fein wie [`pfad`] es erlaubt. Ein `Err` nennt, was uebrig bleibt —
/// `name`, `ppq`, `rootArrangementId` —, damit der Aufrufer es sagen kann, statt
/// eine Halbwahrheit in die Historie zu legen.
pub fn difference(old: &Project, new: &Project) -> Result<Transaction, String> {
    let mut forward = Vec::new();
    let mut backward = Vec::new();
    for pattern in &new.patterns {
        let Some(before) = old.patterns.iter().find(|p| p.id == pattern.id) else {
            continue;
        };
        if (before.notes == pattern.notes
            && before.groove == pattern.groove
            && before.tempo_bpm == pattern.tempo_bpm)
            || !nur_noten(before, pattern)
        {
            continue;
        }
        if before.tempo_bpm != pattern.tempo_bpm {
            forward.push(EditOperation::MusterTempo {
                pattern: pattern.id.clone(),
                bpm: pattern.tempo_bpm,
            });
            backward.push(EditOperation::MusterTempo {
                pattern: pattern.id.clone(),
                bpm: before.tempo_bpm,
            });
        }
        if before.groove != pattern.groove {
            forward.push(EditOperation::MusterGroove {
                pattern: pattern.id.clone(),
                groove: pattern.groove.clone(),
            });
            backward.push(EditOperation::MusterGroove {
                pattern: pattern.id.clone(),
                groove: before.groove.clone(),
            });
        }
        if before.notes == pattern.notes {
            continue;
        }
        // Die einzelnen Noten, wo das exakt geht — sonst die ganze Liste.
        let (hin, zurueck) = noten_schritt(&pattern.id, &before.notes, &pattern.notes);
        forward.push(hin);
        backward.push(zurueck);
    }
    for lane in &new.automation {
        let Some(before) = old.automation.iter().find(|l| l.id == lane.id) else {
            continue;
        };
        if !nur_punkte_und_modus(before, lane) {
            continue;
        }
        if before.mode != lane.mode {
            forward.push(EditOperation::AutomationModus {
                lane: lane.id.clone(),
                mode: lane.mode,
            });
            backward.push(EditOperation::AutomationModus {
                lane: lane.id.clone(),
                mode: before.mode,
            });
        }
        if before.points == lane.points {
            continue;
        }
        forward.push(EditOperation::Automation {
            lane: lane.id.clone(),
            points: lane.points.clone(),
        });
        backward.push(EditOperation::Automation {
            lane: lane.id.clone(),
            points: before.points.clone(),
        });
    }
    let hin_struktur = strukturunterschied(old, new);
    let zurueck_struktur = strukturunterschied(new, old);
    if !hin_struktur.leer() {
        forward.push(EditOperation::Struktur(Box::new(hin_struktur)));
        backward.insert(0, EditOperation::Struktur(Box::new(zurueck_struktur)));
    }
    // Die Kopfwerte: jedes Feld, das anders aussieht — so fein zerlegt, wie `pfad` es
    // erlaubt. Erst der schnelle Vergleich, dann die Übersetzung nur der Felder, die
    // sich unterscheiden könnten.
    for feld in FELDER {
        if pfad::kopffeld_gleich(old, new, feld) {
            continue;
        }
        let vorher = pfad::kopffeld_lesen(old, feld)?;
        let nachher = pfad::kopffeld_lesen(new, feld)?;
        let mut weg = vec![Glied::Schluessel(feld.to_string())];
        pfad::zerlege(
            &mut weg,
            Some(&vorher),
            Some(&nachher),
            &mut forward,
            &mut backward,
        );
    }
    // Die Erweiterungen: je Schlüssel, ohne das Dokument zu übersetzen (sie sind schon
    // JSON).
    let schluessel: std::collections::BTreeSet<&String> =
        old.extensions.keys().chain(new.extensions.keys()).collect();
    for k in schluessel {
        let mut weg = vec![
            Glied::Schluessel(pfad::ERWEITERUNGEN.to_string()),
            Glied::Schluessel(k.clone()),
        ];
        pfad::zerlege(
            &mut weg,
            old.extensions.get(k),
            new.extensions.get(k),
            &mut forward,
            &mut backward,
        );
    }
    let mut hin = old.clone();
    apply(&mut hin, &forward).map_err(|e| e.message)?;
    angleichen(&mut hin, new);
    if !wertgleich(&hin, new) {
        return Err(unterschied_grund(&hin, new));
    }
    let mut zurueck = new.clone();
    apply(&mut zurueck, &backward).map_err(|e| e.message)?;
    angleichen(&mut zurueck, old);
    if !wertgleich(&zurueck, old) {
        return Err(unterschied_grund(&zurueck, old));
    }
    Ok(Transaction { forward, backward })
}

/// Welche Teile des Dokuments zwei Staende noch unterscheiden, nachdem alle
/// Operationen gespielt sind — in einem Satz, mit den Namen der Felder.
fn unterschied_grund(a: &Project, b: &Project) -> String {
    let links = inhalt(a);
    let rechts = inhalt(b);
    let namen: Vec<String> = links
        .as_object()
        .into_iter()
        .flatten()
        .filter(|(feld, wert)| {
            !rechts
                .get(feld.as_str())
                .is_some_and(|andere| json_gleich(andere, wert))
        })
        .map(|(feld, _)| feld.clone())
        .collect();
    format!(
        "Der Verlauf kennt diese Änderung nicht ({}) – sie lässt sich nicht zurücknehmen",
        namen.join(", ")
    )
}

/// Der Unterschied von `alt` nach `neu` an Arrangements, Spuren, Clips,
/// Quellen, Mustern und Automationsspuren.
///
/// Ein Muster, an dem sich nur die Noten geaendert haben, steht hier nicht
/// (dafuer gibt es `Noten`); ebenso eine Automationsspur, an der sich nur Punkte
/// und Modus geaendert haben.
fn strukturunterschied(alt: &Project, neu: &Project) -> Strukturschritt {
    fn weg<T>(alt: &[T], neu: &[T], kennung: fn(&T) -> &ObjectId) -> Vec<ObjectId> {
        alt.iter()
            .map(kennung)
            .filter(|id| !neu.iter().any(|x| kennung(x) == *id))
            .cloned()
            .collect()
    }
    fn neue<T: Clone + PartialEq + Serialize>(
        alt: &[T],
        neu: &[T],
        kennung: fn(&T) -> &ObjectId,
    ) -> Vec<T> {
        neu.iter()
            .filter(|x| {
                alt.iter()
                    .find(|a| kennung(a) == kennung(x))
                    .is_none_or(|a| !objekt_gleich(a, x))
            })
            .cloned()
            .collect()
    }
    Strukturschritt {
        arrangements_weg: weg(&alt.arrangements, &neu.arrangements, |a| &a.id),
        arrangements: neue(&alt.arrangements, &neu.arrangements, |a| &a.id),
        spuren_weg: weg(&alt.tracks, &neu.tracks, |t| &t.id),
        spuren: neue(&alt.tracks, &neu.tracks, |t| &t.id),
        clips_weg: weg(&alt.clips, &neu.clips, |c| &c.id),
        clips: neue(&alt.clips, &neu.clips, |c| &c.id),
        quellen_weg: weg(&alt.sources, &neu.sources, |q| &q.id),
        quellen: neue(&alt.sources, &neu.sources, |q| &q.id),
        muster_weg: weg(&alt.patterns, &neu.patterns, |m| &m.id),
        muster: neu
            .patterns
            .iter()
            .filter(|m| match alt.patterns.iter().find(|a| a.id == m.id) {
                None => true,
                // Der billige Vergleich zuerst: Haben sich nur Noten geändert — der Regelfall —, verneint
                // er schon, und kein Muster geht dafür durch JSON.
                Some(vorher) => !nur_noten(vorher, m) && !objekt_gleich(vorher, m),
            })
            .cloned()
            .collect(),
        automation_weg: weg(&alt.automation, &neu.automation, |l| &l.id),
        automation: neu
            .automation
            .iter()
            .filter(|l| match alt.automation.iter().find(|a| a.id == l.id) {
                None => true,
                Some(vorher) => !nur_punkte_und_modus(vorher, l) && !objekt_gleich(vorher, l),
            })
            .cloned()
            .collect(),
    }
}

/// Wie ein Kopfwert in der Marke heisst — der Name des Kopffelds. Pfade in
/// Erweiterungen benennt [`pfad::wort`].
fn feld_wort(name: &str) -> &str {
    match name {
        "tempo" => "Tempo",
        "meters" => "Taktart",
        "decks" => "Decks",
        "globalSequencer" => "Sequenzer",
        "routes" => "Routing",
        "mixer" => "Mixer",
        "sync" => "Sync",
        "master" => "Master",
        "devicePreferences" => "Geräteeinstellungen",
        "analyses" => "Analysen",
        anderes => anderes,
    }
}

/// Wovon ein Schritt handelt — fuer die Anzeige des Verlaufs: `noten`,
/// `automation`, `schnitt`, `projekt` (nur Kopfwerte) oder `gemischt`.
///
/// Die Kopfwerte zaehlen nicht mit, solange etwas anderes da ist: Ein
/// Schnitt, der nebenbei das Tempo mitschreibt, ist ein Schnitt.
fn art(transaction: &Transaction) -> &'static str {
    let mut arten: Vec<&'static str> = Vec::new();
    for operation in &transaction.forward {
        let a = match operation {
            EditOperation::Noten { .. }
            | EditOperation::NotenTeil { .. }
            | EditOperation::MusterGroove { .. }
            | EditOperation::MusterTempo { .. } => "noten",
            EditOperation::Automation { .. } | EditOperation::AutomationModus { .. } => {
                "automation"
            }
            EditOperation::Struktur(schritt) => schritt.art(),
            EditOperation::Feld { .. } | EditOperation::Folge { .. } => continue,
        };
        if !arten.contains(&a) {
            arten.push(a);
        }
    }
    match arten.as_slice() {
        [] => "projekt",
        [eine] => eine,
        _ => "gemischt",
    }
}

/// Traegt eine erfolgreich geschriebene Aenderung in die Historie ein.
///
/// `revision` ist der Stand, der jetzt in der Datei liegt. Er wird fuer
/// alle Sitzungen dieses Projekts nachgezogen: Die Datei ist fuer alle
/// dieselbe, auch wenn jede ihren eigenen Stapel hat.
#[cfg(test)]
pub fn record(
    name: &str,
    session: Option<u32>,
    old: &Project,
    new: &Project,
    revision: &str,
) -> Recorded {
    record_mit_titel(name, session, old, new, revision, None)
}

/// Die Engine sieht bei einer Tat (Gruppieren, Pegel, Tonhöhe rendern, Einfrieren,
/// Quantisieren) nicht nur zwei Stände des Dokuments: Sie hat die Tat selbst
/// gerechnet und kennt ihren Satz („2 Clips gruppiert“). Ohne ihn bildete
/// `marke.rs` die Marke aus dem Unterschied der Stände und zählte die Teile auf
/// („Clip hinzugefügt, 2 Clips geändert, Abschnitt angelegt“). Ein leerer Titel
/// gilt als keiner.
pub fn record_mit_titel(
    name: &str,
    session: Option<u32>,
    old: &Project,
    new: &Project,
    revision: &str,
    titel: Option<&str>,
) -> Recorded {
    let transaction = match difference(old, new) {
        Ok(transaction) => wahl::ohne_wahl(transaction),
        Err(grund) => {
            let verworfen = vergiss(name);
            return Recorded::Unbekannt { verworfen, grund };
        }
    };
    merke(
        name,
        session,
        Nummern::von(old, new),
        transaction,
        revision,
        titel,
    )
}

/// Legt einen geschriebenen Schritt auf den Stapel seiner Sitzung und in die [`chronik`].
fn merke(
    name: &str,
    session: Option<u32>,
    nummern: Nummern,
    transaction: Transaction,
    revision: &str,
    titel: Option<&str>,
) -> Recorded {
    let mut wache = tafel();
    let tafel = &mut *wache;
    tafel.revision_setzen(name, revision);
    let gast = tafel.gast(name, session);
    let marke = geteilt::satz(marke_fuer(&transaction, titel), gast);
    let art = art(&transaction);
    let eintrag = Entry::gemessen(marke, art, transaction.forward, transaction.backward);
    let eintrag = Arc::new(eintrag.von_gast(gast));
    let fach = tafel.fach(name, session);
    let history = tafel.faecher.entry(fach).or_insert_with(|| History {
        revision: revision.to_string(),
        ..History::default()
    });
    if eintrag.forward.is_empty() {
        tafel.chronik.schreibe(name, nummern, None);
        return Recorded::Nichts(history.stats_von(gast));
    }
    if eintrag.bytes > VERLAUF_BUDGET_BYTES {
        // Der eines Gasts nimmt dem Fenster nichts weg: Dessen Schritte pruefen ihre Objekte selbst.
        if gast.is_none() {
            history.redo.clear();
            history.undo.clear();
        }
        tafel.chronik.bruch(name);
        return Recorded::ZuGross(history.stats_von(gast));
    }
    // Ein neuer Schritt beendet den Weg nach vorn - wie in jedem Editor. Der eines Gasts nur seinen eigenen.
    if gast.is_none() {
        history.redo.clear();
    } else {
        history.redo.retain(|e| e.gast != gast);
    }
    let getan = Some((Arc::clone(&eintrag), false));
    tafel.chronik.schreibe(name, nummern, getan);
    history.undo.push_back(eintrag);
    while history.bytes() > VERLAUF_BUDGET_BYTES && history.undo.len() > 1 {
        history.undo.pop_front();
    }
    Recorded::Gemerkt(history.stats_von(gast))
}

/// Die Marke eines Schritts: der Satz der Tat, wenn eine genannt ist — sonst das,
/// was die Operation an den Objekten getan hat (`marke.rs`).
fn marke_fuer(transaction: &Transaction, titel: Option<&str>) -> String {
    titel
        .map(str::trim)
        .filter(|titel| !titel.is_empty())
        .map_or_else(|| marke::marke(transaction), str::to_string)
}

/// Was ein Schritt ergäbe, bevor er geschrieben wird — der Trockenlauf.
///
/// Dieselbe Rechnung wie [`record`], aber ohne die Historie anzufassen.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Vorab {
    /// Der Schritt läge danach als Rückgängig-Schritt bereit — mit dieser Marke.
    Gemerkt { marke: String },
    /// Es gäbe nichts zu merken (derselbe Stand).
    Nichts,
    /// Der Dienst kennt diese Änderung nicht. `grund` nennt, woran es liegt.
    Unbekannt { grund: String, verloren: usize },
    /// Der Schritt passt allein nicht ins Budget.
    ZuGross { verloren: usize },
}

/// Rechnet [`Vorab`] — siehe dort. `titel` wie bei [`record_mit_titel`].
pub fn vorab(
    name: &str,
    session: Option<u32>,
    old: &Project,
    new: &Project,
    titel: Option<&str>,
) -> Vorab {
    let transaction = match difference(old, new) {
        Ok(transaction) => wahl::ohne_wahl(transaction),
        Err(grund) => {
            return Vorab::Unbekannt {
                grund,
                verloren: schritte_aller(name),
            };
        }
    };
    if transaction.forward.is_empty() {
        return Vorab::Nichts;
    }
    let gast = tafel().gast(name, session);
    let marke = geteilt::satz(marke_fuer(&transaction, titel), gast);
    let eintrag = Entry::gemessen(
        marke.clone(),
        art(&transaction),
        transaction.forward,
        transaction.backward,
    );
    if eintrag.bytes > VERLAUF_BUDGET_BYTES {
        return Vorab::ZuGross {
            verloren: schritte_der(name, session),
        };
    }
    Vorab::Gemerkt { marke }
}

/// Wie viele Schritte dieses Projekt in allen Sitzungen hat — so viel wirft
/// [`vergiss`] weg.
pub fn schritte_aller(name: &str) -> usize {
    tafel()
        .faecher
        .iter()
        .filter(|(schluessel, _)| schluessel.0 == name)
        .map(|(_, history)| history.undo.len() + history.redo.len())
        .sum()
}

/// Auch ein umbenanntes/gelöschtes Projekt kann im RAM noch rücknehmbare Quellen halten.
/// Der Aufräumer darf seine Bestandsaufnahme deshalb nicht aus Dateinamen ableiten.
pub(crate) fn projekte_mit_verlauf() -> Vec<String> {
    let mut namen: Vec<_> = tafel()
        .faecher
        .iter()
        .filter(|(_, history)| !history.undo.is_empty() || !history.redo.is_empty())
        .map(|((name, _), _)| name.clone())
        .collect();
    namen.sort();
    namen.dedup();
    namen
}

/// Wie viele Schritte ein zu grosser Schritt dieser Sitzung aus dem Verlauf naehme: alle ihres Fachs, als Gast keinen.
fn schritte_der(name: &str, session: Option<u32>) -> usize {
    let tafel = tafel();
    if tafel.gast(name, session).is_some() {
        return 0;
    }
    tafel
        .faecher
        .get(&tafel.fach(name, session))
        .map_or(0, |history| history.undo.len() + history.redo.len())
}

/// Die Datei trägt eine neue Revision, ohne dass etwas zurückzunehmen wäre: Die Schritte aller Sitzungen bleiben und
/// gelten ab hier für diese Revision.
pub(crate) fn revision_nachziehen(name: &str, revision: &str) {
    tafel().revision_setzen(name, revision);
}

impl Tafel {
    /// Die Datei traegt jetzt diese Revision: Das gilt fuer alle Sitzungen dieses Projekts.
    fn revision_setzen(&mut self, name: &str, revision: &str) {
        for (schluessel, history) in &mut self.faecher {
            if schluessel.0 == name {
                history.revision = revision.to_string();
            }
        }
        self.gesehen.insert(name.to_string(), revision.to_string());
    }
}

/// Gerufen, wenn ein Schreibweg das Dokument veraendert hat, den der Dienst nicht
/// deuten kann (Legacy-Schnitt, Rastersicht, ein fremdes Werkzeug).
pub fn vergiss(name: &str) -> usize {
    let mut tafel = tafel();
    let schluessel: Vec<Key> = tafel
        .faecher
        .keys()
        .filter(|k| k.0 == name)
        .cloned()
        .collect::<HashSet<_>>()
        .into_iter()
        .collect();
    let mut verworfen = 0;
    for k in schluessel {
        if let Some(history) = tafel.faecher.remove(&k) {
            verworfen += history.undo.len() + history.redo.len();
        }
    }
    tafel.chronik.bruch(name);
    verworfen
}

/// Wirft die Historien einer Sitzung in allen Projekten weg, wenn ihre Verbindung endet.
pub fn vergiss_sitzung(session: u32) -> usize {
    tafel().vergiss(session)
}

/// Wie viele Schlüssel (Projekt, Sitzung) die Tafel gerade hält — für die Kontrolle von [`vergiss_sitzung`].
#[cfg(test)]
pub(crate) fn schluessel_der_sitzung(session: u32) -> usize {
    tafel()
        .faecher
        .keys()
        .filter(|(_, sitzung)| *sitzung == Some(session))
        .count()
}

/// Der gemessene Stand einer Historie — fuer die zwei Knoepfe.
pub fn stats(name: &str, session: Option<u32>) -> HistoryStats {
    tafel().stats(name, session)
}

/// Ob der Stand die Wirkung dieser Operationen schon traegt: Die Objekte, die
/// sie nennen, sehen so aus, wie die Operationen sie setzen wuerden. Das ist die
/// Vorbedingung eines Schrittes.
///
/// `Err` nennt, was abweicht — Objekt fuer Objekt, damit die Absage sagen kann,
/// worin der Konflikt besteht.
fn traegt(project: &Project, operations: &[EditOperation]) -> Result<(), String> {
    /// Eine Objektliste des Dokuments gegen die Objekte, die ein Strukturschritt nennt.
    fn liste<T: PartialEq + Serialize>(
        ist: &[T],
        kennung: fn(&T) -> &ObjectId,
        benenne: &dyn Fn(&T) -> String,
        weg: &[ObjectId],
        soll: &[T],
        was: &str,
        abweichend: &mut Vec<String>,
    ) {
        for id in weg {
            if let Some(vorhanden) = ist.iter().find(|x| kennung(x) == id) {
                abweichend.push(wie(was, &benenne(vorhanden)));
            }
        }
        for gesetzt in soll {
            match ist.iter().find(|x| kennung(x) == kennung(gesetzt)) {
                Some(vorhanden) if objekt_gleich(vorhanden, gesetzt) => {}
                Some(vorhanden) => abweichend.push(wie(was, &benenne(vorhanden))),
                None => abweichend.push(wie(was, &benenne(gesetzt))),
            }
        }
    }
    let mut abweichend: Vec<String> = Vec::new();
    // Ein Kopffeld wird nur übersetzt, wenn ein Pfad es nennt — und dann einmal.
    let mut kopf: std::collections::BTreeMap<&'static str, serde_json::Value> =
        std::collections::BTreeMap::new();
    for operation in operations {
        match operation {
            EditOperation::Noten { pattern, notes } => {
                match project.patterns.iter().find(|p| &p.id == pattern) {
                    Some(muster) if noten_gleich(&muster.notes, notes) => {}
                    Some(muster) => abweichend.push(wie("die Noten des Musters", &muster.name)),
                    None => abweichend.push("ein Muster, das es nicht mehr gibt".to_string()),
                }
            }
            EditOperation::NotenTeil {
                pattern,
                weg,
                setzen,
                ..
            } => match project.patterns.iter().find(|p| &p.id == pattern) {
                Some(muster) if noten_teil_getragen(&muster.notes, weg, setzen) => {}
                Some(muster) => abweichend.push(wie("die Noten des Musters", &muster.name)),
                None => abweichend.push("ein Muster, das es nicht mehr gibt".to_string()),
            },
            EditOperation::Automation { lane, points } => {
                match project.automation.iter().find(|l| &l.id == lane) {
                    Some(spur) if &spur.points == points => {}
                    Some(spur) => {
                        abweichend.push(wie("die Punkte der Bahn", &bahn_name(project, spur)))
                    }
                    None => abweichend.push("eine Bahn, die es nicht mehr gibt".to_string()),
                }
            }
            EditOperation::AutomationModus { lane, mode } => {
                match project.automation.iter().find(|l| &l.id == lane) {
                    Some(spur) if &spur.mode == mode => {}
                    Some(spur) => {
                        abweichend.push(wie("der Modus der Bahn", &bahn_name(project, spur)))
                    }
                    None => abweichend.push("eine Bahn, die es nicht mehr gibt".to_string()),
                }
            }
            EditOperation::MusterGroove { pattern, groove } => {
                match project.patterns.iter().find(|p| &p.id == pattern) {
                    Some(muster) if &muster.groove == groove => {}
                    Some(muster) => abweichend.push(wie("der Schwung des Musters", &muster.name)),
                    None => abweichend.push("ein Muster, das es nicht mehr gibt".to_string()),
                }
            }
            EditOperation::MusterTempo { pattern, bpm } => {
                match project.patterns.iter().find(|p| &p.id == pattern) {
                    Some(muster) if &muster.tempo_bpm == bpm => {}
                    Some(muster) => abweichend.push(wie("das Tempo des Musters", &muster.name)),
                    None => abweichend.push("ein Muster, das es nicht mehr gibt".to_string()),
                }
            }
            EditOperation::Struktur(schritt) => {
                liste(
                    &project.arrangements,
                    |a| &a.id,
                    &|a| a.name.clone(),
                    &schritt.arrangements_weg,
                    &schritt.arrangements,
                    "der Abschnitt",
                    &mut abweichend,
                );
                liste(
                    &project.tracks,
                    |t| &t.id,
                    &|t| t.name.clone(),
                    &schritt.spuren_weg,
                    &schritt.spuren,
                    "die Spur",
                    &mut abweichend,
                );
                liste(
                    &project.clips,
                    |c| &c.id,
                    &|c| c.name.clone(),
                    &schritt.clips_weg,
                    &schritt.clips,
                    "der Clip",
                    &mut abweichend,
                );
                liste(
                    &project.sources,
                    |q| &q.id,
                    &|q| q.name.clone(),
                    &schritt.quellen_weg,
                    &schritt.quellen,
                    "die Quelle",
                    &mut abweichend,
                );
                // Ein Muster, in dem nur die Folge der Notenliste anders ist, ist dasselbe Muster.
                let muster: Vec<Pattern> = schritt
                    .muster
                    .iter()
                    .map(|soll| {
                        let mut soll = soll.clone();
                        let ist = project.patterns.iter().find(|m| m.id == soll.id);
                        if let Some(ist) = ist.filter(|m| noten_gleich(&m.notes, &soll.notes)) {
                            soll.notes = ist.notes.clone();
                        }
                        soll
                    })
                    .collect();
                liste(
                    &project.patterns,
                    |m| &m.id,
                    &|m| m.name.clone(),
                    &schritt.muster_weg,
                    &muster,
                    "das Muster",
                    &mut abweichend,
                );
                liste(
                    &project.automation,
                    |l| &l.id,
                    &|l| bahn_name(project, l),
                    &schritt.automation_weg,
                    &schritt.automation,
                    "die Bahn",
                    &mut abweichend,
                );
            }
            EditOperation::Feld { pfad: weg, .. } if wahl::wahlfeld(weg).is_some() => {}
            EditOperation::Feld { pfad: weg, wert } => {
                pfad::kopf_vorbereiten(project, &mut kopf, weg);
                let traegt = match (pfad::lies(project, &kopf, weg), wert) {
                    (None, None) => true,
                    (Some(ist), Some(soll)) => json_gleich(ist, soll),
                    _ => false,
                };
                let wort = pfad::wort(weg);
                if !traegt && !abweichend.contains(&wort) {
                    abweichend.push(wort);
                }
            }
            EditOperation::Folge {
                pfad: weg,
                kennungen,
            } => {
                pfad::kopf_vorbereiten(project, &mut kopf, weg);
                let wort = pfad::wort(weg);
                if !pfad::traegt_folge(pfad::lies(project, &kopf, weg), kennungen)
                    && !abweichend.contains(&wort)
                {
                    abweichend.push(wort);
                }
            }
        }
    }
    if abweichend.is_empty() {
        return Ok(());
    }
    // Eine Absage, die zehn Objekte aufzaehlt, liest niemand — fuenf, dann die Zahl.
    const GENANNT: usize = 5;
    let mehr = abweichend.len().saturating_sub(GENANNT);
    abweichend.truncate(GENANNT);
    let text = if mehr > 0 {
        format!("{} und {mehr} weitere", abweichend.join(", "))
    } else {
        aufzaehlen(&abweichend)
    };
    Err(text)
}

/// Wie ein Objekt in der Absage heisst: „der Clip „Kick“". Ein Objekt ohne Namen heisst nur „der
/// Clip": Eine Kennung sagt dem Leser nichts, und der Satz soll ihn nicht raten lassen.
fn wie(was: &str, name: &str) -> String {
    if name.is_empty() {
        was.to_string()
    } else {
        format!("{was} „{name}“")
    }
}

/// „a“, „a und b“, „a, b und c“.
fn aufzaehlen(teile: &[String]) -> String {
    match teile.split_last() {
        None => String::new(),
        Some((letztes, [])) => letztes.clone(),
        Some((letztes, vorn)) => format!("{} und {letztes}", vorn.join(", ")),
    }
}

/// Der Parameter heisst im Dokument `spurPegel`, `kanalFader` oder `send` — Namen fuer den Rechner;
/// ein Satz, der „Automationsspur spurPegel“ sagt, benennt der Leserin nicht, welche Bahn gemeint ist.
/// Ein unbekannter Parameter (eine kuenftige Bahn) bleibt unter seinem Namen sichtbar, ein verlorenes
/// Ziel unter der Beschriftung allein.
fn bahn_name(project: &Project, bahn: &AutomationLane) -> String {
    let spur = || {
        project
            .tracks
            .iter()
            .find(|t| t.id == bahn.target_id)
            .map(|t| t.name.as_str())
    };
    let deck = || {
        project
            .decks
            .iter()
            .find(|d| d.id == bahn.target_id)
            .map(|d| d.name.as_str())
    };
    let (was, ziel) = match bahn.parameter.as_str() {
        "spurPegel" => ("Pegel", spur()),
        "kanalFader" => ("Kanalfader", deck()),
        "send" => ("Send", deck()),
        anderer => return anderer.to_string(),
    };
    match ziel {
        Some(name) if !name.is_empty() => format!("{was} von {name}"),
        _ => was.to_string(),
    }
}

/// Was zu tun ist, um einen Schritt zurueck (oder wieder vor) zu gehen.
///
/// Fasst die Historie nicht an. `current` ist die Revision, die der
/// Aufrufer gerade gelesen hat; stimmt sie nicht mit der ueberein, auf der
/// die Historie steht, hat jemand anders hinter dem Ruecken des Dienstes
/// geschrieben — dann wird nichts geplant, sondern abgesagt.
pub fn plan(
    name: &str,
    session: Option<u32>,
    direction: Direction,
    current: &str,
    project: &Project,
) -> Result<Plan, EditError> {
    let tafel = tafel();
    let stelle = tafel.stelle(name, session, direction);
    let fach = tafel.fach(name, session);
    let fach = stelle.as_ref().map_or(&fach, |(fach, _)| fach);
    let Some(history) = tafel.faecher.get(fach) else {
        return Err(EditError::neu(
            EditErrorCode::HistoryEmpty,
            "Für dieses Projekt ist in dieser Sitzung nichts gemerkt",
        ));
    };
    if history.revision != current {
        let mut fehler = EditError::neu(
            EditErrorCode::RevisionConflict,
            "Bei der Engine liegt ein anderer Stand als der gemerkte – erst neu holen",
        );
        fehler.expected_revision = Some(history.revision.clone());
        fehler.current_revision = Some(current.to_string());
        return Err(fehler);
    }
    let stapel = history.stapel(direction);
    let Some(eintrag) = stelle.as_ref().and_then(|(_, i)| stapel.get(*i)) else {
        let gast = tafel.gast(name, session).is_some();
        return Err(EditError::neu(
            EditErrorCode::HistoryEmpty,
            match direction {
                Direction::Undo if gast && !stapel.is_empty() => {
                    "Von dir ist hier nichts zum Zurücknehmen da. Was im Verlauf liegt, hat der Mensch getan; das nimmt nur er zurück"
                }
                Direction::Undo => "Es ist nichts zum Zurücknehmen da",
                Direction::Redo => "Es ist nichts zum Wiederholen da",
            },
        ));
    };
    let (operations, voraussetzung) = match direction {
        Direction::Undo => (eintrag.backward.clone(), &eintrag.forward),
        Direction::Redo => (eintrag.forward.clone(), &eintrag.backward),
    };
    let verschoben = !unberuehrt(project, voraussetzung);
    let bleibt = eintrag.gast.is_some() && eintrag.gast == session;
    let geht = traegt(project, voraussetzung).and_then(|()| {
        let dort = verschoben.then(|| doppelt(project, &operations)).flatten();
        dort.map_or(Ok(()), |muster| Err(wie("die Noten des Musters", muster)))
    });
    if let Err(abweichend) = geht {
        return Err(EditError::neu(
            EditErrorCode::ObjectChanged,
            format!(
                "Der Schritt „{}“ lässt sich nicht {} – seither wurde verändert: {abweichend}. {}",
                eintrag.label,
                match direction {
                    Direction::Undo => "zurücknehmen",
                    Direction::Redo => "wiederholen",
                },
                if bleibt {
                    "Nichts ist geschrieben, und er bleibt im Verlauf: Strg + Z im Studio nimmt der Reihe nach \
                     zurück, erst das Spätere, dann ihn."
                } else {
                    "Der Schritt wird verworfen, nichts ist geschrieben."
                }
            ),
        ));
    }
    Ok(Plan {
        label: eintrag.label.clone(),
        operations,
        schritt: Arc::clone(eintrag),
        verschoben,
        als: None,
        bleibt,
    })
}

/// Auf dem anderen Stapel und in der [`chronik`] steht dann, was sich auf diesem Stand wirklich geändert hat: So führt jeder
/// Weg wieder genau zurück. `alt` und `neu` sind der Stand vor und nach dem Fahren.
pub(crate) fn nachgemessen(
    mut plan: Plan,
    direction: Direction,
    alt: &Project,
    neu: &Project,
) -> Plan {
    if plan.verschoben {
        let (ohne, mit) = match direction {
            Direction::Undo => (neu, alt),
            Direction::Redo => (alt, neu),
        };
        let weg = difference(ohne, mit).ok().map(wahl::ohne_wahl);
        plan.als = weg.filter(|weg| !weg.forward.is_empty()).map(|weg| {
            let schritt = &plan.schritt;
            let eintrag = Entry::gemessen(
                schritt.label.clone(),
                schritt.kind,
                weg.forward,
                weg.backward,
            );
            Arc::new(eintrag.von_gast(schritt.gast))
        });
    }
    plan
}

/// Wirft den obersten Schritt eines Stapels weg — den, an dem [`plan`] mit `ObjectChanged` gescheitert ist.
///
/// Er laesst sich nie mehr bewegen: Das Objekt, das er nennt, hat sich geaendert, und es wird sich nicht von selbst
/// zurueckaendern. Der Dienst sagt es (die Absage nennt den Schritt) und gibt seine Marke zurueck.
pub fn verwerfe(name: &str, session: Option<u32>, direction: Direction) -> Option<String> {
    let mut tafel = tafel();
    let (fach, stelle) = tafel.stelle(name, session, direction)?;
    let history = tafel.faecher.get_mut(&fach)?;
    let stapel = match direction {
        Direction::Undo => &mut history.undo,
        Direction::Redo => &mut history.redo,
    };
    let gast = stapel.get(stelle)?.gast;
    if gast.is_some() && gast == session {
        return None;
    }
    stapel.remove(stelle).map(|eintrag| eintrag.label.clone())
}

pub(crate) fn verwerfe_geplanten(name: &str, plan: &Plan) {
    if plan.bleibt {
        return;
    }
    let mut tafel = tafel();
    for (_, history) in tafel.faecher.iter_mut().filter(|(k, _)| k.0 == name) {
        history.undo.retain(|e| !Arc::ptr_eq(e, &plan.schritt));
        history.redo.retain(|e| !Arc::ptr_eq(e, &plan.schritt));
    }
}

/// Der geplante Schritt ist geschrieben — jetzt wandert der Eintrag.
///
/// `revision` ist der neue Stand der Datei. Er gilt wieder fuer alle Sitzungen
/// dieses Projekts.
pub(crate) fn vollzogen(
    name: &str,
    session: Option<u32>,
    direction: Direction,
    revision: &str,
    nummern: Nummern,
    plan: &Plan,
) -> HistoryStats {
    let mut wache = tafel();
    let tafel = &mut *wache;
    tafel.revision_setzen(name, revision);
    let als = plan.als.as_ref().unwrap_or(&plan.schritt);
    if tafel.bewege(name, &plan.schritt, als, direction) {
        let bewegt = (Arc::clone(als), direction == Direction::Undo);
        tafel.chronik.schreibe(name, nummern, Some(bewegt));
    } else {
        tafel.chronik.bruch(name);
    }
    tafel.stats(name, session)
}

/// [`vollzogen`] mit der nächsten Nummer und dem Schritt, der dran ist, fuer die Tests ohne Datei.
#[cfg(test)]
pub fn committed(
    name: &str,
    session: Option<u32>,
    direction: Direction,
    revision: &str,
) -> HistoryStats {
    let (vor, plan) = {
        let tafel = tafel();
        let (fach, i) = tafel.stelle(name, session, direction).expect("ein Schritt");
        let schritt = Arc::clone(&tafel.faecher[&fach].stapel(direction)[i]);
        let plan = Plan {
            label: schritt.label.clone(),
            operations: Vec::new(),
            schritt,
            verschoben: false,
            als: None,
            bleibt: false,
        };
        (tafel.chronik.steht_auf(name).unwrap_or(0), plan)
    };
    let nummern = Nummern { vor, nach: vor + 1 };
    vollzogen(name, session, direction, revision, nummern, &plan)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::{
        Instrument, MusicalTime, NoteMode, Parameters, Pattern, Route, RoutePort, Track,
        TrackContent, VoiceMode,
    };
    use serde_json::{Value, json};

    #[test]
    fn angleichen_aendert_das_urteil_von_wertgleich_nicht() {
        let a = projekt(2);
        let mut b = a.clone();
        b.edit_revision += 1;
        assert!(a != b, "ohne Angleichen verfehlt der schnelle Weg");
        assert!(wertgleich(&a, &b));
        let mut probe = a.clone();
        angleichen(&mut probe, &b);
        assert!(probe == b, "nach dem Angleichen trifft der schnelle Weg");
        assert!(wertgleich(&probe, &b));
        let mut c = b.clone();
        c.extensions.insert("angleichenProbe".into(), json!(1));
        let mut probe = a.clone();
        angleichen(&mut probe, &c);
        assert!(
            !wertgleich(&probe, &c),
            "Kontrolle: ein echter Unterschied bleibt"
        );
        // Und `difference` drückt denselben Unterschied weiter in beide Richtungen aus.
        let t = difference(&a, &c).expect("ausdrückbar");
        assert!(!t.forward.is_empty() && !t.backward.is_empty());
    }

    /// Ein Projekt mit einer Spur und einem Muster — dem, was die Piano-Roll
    /// anlegt. Es ist gueltig; jeder Test prueft das einmal mit.
    fn projekt(noten: usize) -> Project {
        let mut p = Project::with_id(ObjectId("test".into()), "Test".into());
        let spur = ObjectId("test:spur".into());
        p.tracks.push(Track {
            id: spur.clone(),
            name: "Piano-Roll".into(),
            enabled: true,
            deck_id: None,
            color: 4,
            height: 110.0,
            // Eine Note braucht eine Instrumentenspur (`validation.rs`,
            // `fn note`) — genau die, die die Piano-Roll anlegt.
            content: TrackContent::Instrument {
                instrument: Instrument {
                    name: "bass".into(),
                    sample_source_id: None,
                    root_note: 36,
                    voice_mode: VoiceMode::Poly,
                    note_mode: NoteMode::Gate,
                    voice_limit: 8,
                    glide_ms: 0.0,
                    choke_group: 0,
                    parameters: Parameters::new(),
                },
            },
            channel: crate::projekt::ChannelSettings::default(),
        });
        p.patterns.push(Pattern {
            id: ObjectId("test:muster".into()),
            name: "Piano-Roll".into(),
            owner_id: None,
            length: MusicalTime::ticks(3840),
            notes: (0..noten).map(|i| note(&spur, i)).collect(),
            groove: crate::projekt::Groove::default(),
            automation_ids: Vec::new(),
            tempo_bpm: None,
        });
        p.validate().expect("Testprojekt ist gueltig");
        p
    }

    fn note(spur: &ObjectId, i: usize) -> Note {
        Note {
            id: ObjectId(format!("test:note:n{i}")),
            track_id: spur.clone(),
            start: MusicalTime::ticks(240 * i as i64),
            duration: MusicalTime::ticks(240),
            pitch: 60 + u8::try_from(i).unwrap_or(0),
            velocity: 100,
            release_velocity: 0,
            mode: NoteMode::Gate,
            ratchet: 1,
            original_start: None,
            ratchet_shape: None,
            flam: None,
            chance: None,
            runde: None,
            silbe: None,
        }
    }

    const BUDGET_DAMALS: usize = 4 * 1024 * 1024;

    /// Jeder Test bekommt seinen eigenen Projektnamen: Die Tafel ist
    /// prozessweit, und `cargo test` laeuft nebenlaeufig.
    fn name(was: &str) -> String {
        format!("probe-{was}")
    }

    #[test]
    fn seq_arbeitsplatz_klang_undo_erhaelt_noten_und_fremde_extensions() {
        let projektname = name("seq-arbeitsplatz-klang");
        let mut alt = projekt(2);
        alt.extensions
            .insert("fremd".into(), serde_json::json!({"bleibt": [1, 2]}));
        alt.extensions.insert(
            "seqArbeitsplatz".into(),
            serde_json::json!({
                "kanalzug": {"seqStimmeGainDb": [-6.0, 0.0]}, "adresse": "global"
            }),
        );
        let mut mit_note = alt.clone();
        mit_note.patterns[0].notes[0].pitch = 48;
        assert!(matches!(
            record(&projektname, Some(7), &alt, &mit_note, "r1"),
            Recorded::Gemerkt(_)
        ));
        let mut klang = mit_note.clone();
        klang.extensions.get_mut("seqArbeitsplatz").unwrap()["kanalzug"]["seqStimmeGainDb"][0] =
            serde_json::json!(-12.0);
        let Recorded::Gemerkt(stand) = record(&projektname, Some(7), &mit_note, &klang, "r2")
        else {
            panic!("der bekannte Kanalzug muss gemerkt werden");
        };
        assert_eq!(
            stand.undo_groups, 2,
            "die vorherige Notenbearbeitung bleibt erhalten"
        );
        assert!(
            stand
                .undo_label
                .as_deref()
                .unwrap()
                .contains("Sequenzerklang")
        );
        let undo = plan(&projektname, Some(7), Direction::Undo, "r2", &klang).unwrap();
        apply(&mut klang, &undo.operations).unwrap();
        assert!(wertgleich(&klang, &mit_note));
        assert_eq!(klang.patterns[0].notes[0].pitch, 48);
        let stand = committed(&projektname, Some(7), Direction::Undo, "r3");
        assert_eq!((stand.undo_groups, stand.redo_groups), (1, 1));
        let redo = plan(&projektname, Some(7), Direction::Redo, "r3", &klang).unwrap();
        apply(&mut klang, &redo.operations).unwrap();
        assert_eq!(
            klang.extensions["seqArbeitsplatz"]["kanalzug"]["seqStimmeGainDb"][0],
            -12.0
        );
        assert_eq!(klang.extensions["fremd"], alt.extensions["fremd"]);
        vergiss(&projektname);
    }

    #[test]
    fn seq_arbeitsplatz_hinzufuegen_entfernen_und_null_sind_exakt_ruecknehmbar() {
        let mut ohne = projekt(1);
        ohne.extensions
            .insert("fremd".into(), serde_json::json!("bleibt"));
        let mut mit_null = ohne.clone();
        mit_null
            .extensions
            .insert("seqArbeitsplatz".into(), serde_json::Value::Null);
        let mut mit_klang = ohne.clone();
        mit_klang.extensions.insert(
            "seqArbeitsplatz".into(),
            serde_json::json!({"kanalzug": {"seqFader": 0.7}}),
        );
        for (vorher, nachher) in [
            (&ohne, &mit_null),
            (&mit_null, &mit_klang),
            (&mit_klang, &ohne),
        ] {
            let delta = difference(vorher, nachher).unwrap();
            assert_eq!(delta.forward.len(), 1);
            let mut stand = vorher.clone();
            apply(&mut stand, &delta.forward).unwrap();
            assert_eq!(&stand, nachher);
            apply(&mut stand, &delta.backward).unwrap();
            assert_eq!(&stand, vorher);
        }
    }

    /// Jede Erweiterung ist eine Operation — und ein Pfad, der auf nichts Bekanntes zeigt, wird weiter
    /// abgewiesen, ohne etwas zu setzen.
    #[test]
    fn fremde_extensions_sind_bekannt_und_unbekannte_pfade_werden_abgewiesen() {
        let alt = projekt(1);
        let mut fremd = alt.clone();
        fremd.extensions.insert(
            "seqArbeitsplatz".into(),
            serde_json::json!({"kanalzug": {}}),
        );
        fremd
            .extensions
            .insert("unbekannt".into(), serde_json::json!(1));
        let delta = difference(&alt, &fremd).expect("jede Erweiterung ist bekannt");
        let mut hin = alt.clone();
        apply(&mut hin, &delta.forward).unwrap();
        assert_eq!(hin, fremd);
        apply(&mut hin, &delta.backward).unwrap();
        assert_eq!(hin, alt);
        let schluessel = |k: &str| Glied::Schluessel(k.into());
        for pfad in [
            vec![schluessel("extensions")],
            vec![schluessel("name")],
            vec![
                schluessel("extensions"),
                schluessel("fehlt"),
                schluessel("x"),
            ],
            vec![
                schluessel("extensions"),
                schluessel("seqArbeitsplatz"),
                schluessel("kanalzug"),
            ],
        ] {
            let mut stand = alt.clone();
            let fehler = apply(
                &mut stand,
                &[EditOperation::Feld {
                    pfad: pfad.clone(),
                    wert: Some(serde_json::json!({})),
                }],
            )
            .unwrap_err();
            assert_eq!(fehler.code, EditErrorCode::NotApplicable, "{pfad:?}");
            assert_eq!(stand, alt, "nichts gesetzt: {pfad:?}");
        }
    }

    #[test]
    fn opake_erweiterung_rechnet_den_ganzen_wert_ins_budget() {
        let projektname = name("erweiterung-budget");
        let mut alt = projekt(1);
        alt.extensions.insert(
            "opakeDaten".into(),
            json!({
                "text":"x".repeat(VERLAUF_BUDGET_BYTES / 2), "rating":1
            }),
        );
        let mut neu = alt.clone();
        neu.extensions.get_mut("opakeDaten").unwrap()["rating"] = json!(2);
        assert_eq!(
            vorab(&projektname, Some(1), &alt, &neu, None),
            Vorab::ZuGross { verloren: 0 }
        );
        assert!(matches!(
            record(&projektname, Some(1), &alt, &neu, "r1"),
            Recorded::ZuGross(_)
        ));
        assert_eq!(stats(&projektname, Some(1)).undo_groups, 0);
        vergiss(&projektname);
    }

    /// Ein Teilbaum `musterKlang` wie in einem großen Stück: acht Muster, vier Geräte mit je drei Spuren und
    /// vollem Reglerblatt.
    fn klang_je_muster() -> Value {
        let karte = |n: usize, eintrag: &dyn Fn(usize) -> (String, Value)| {
            Value::Object((0..n).map(eintrag).collect())
        };
        let muster = karte(8, &|m| {
            let geraete = karte(4, &|g| {
                let spuren = karte(3, &|s| {
                    let werte = karte(64, &|i| (format!("regler.{i:02}"), json!(m * 100 + i)));
                    (
                        format!("spur:{g}:{s}"),
                        json!({"werte": werte, "pegelDb": -6.0}),
                    )
                });
                (
                    format!("geraet:{g}"),
                    json!({"preset": {"quelle": "werk", "kennung": "a", "geaendert": false},
                        "spuren": spuren}),
                )
            });
            (format!("muster:{m}"), json!({"geraete": geraete}))
        });
        json!({"version": 1, "muster": muster})
    }

    /// Stellt einen Regler im Teilbaum.
    fn regler(p: &Project, ort: &str, wert: usize) -> Project {
        let mut q = p.clone();
        let klang = q.extensions.get_mut("musterKlang").expect("Teilbaum");
        *klang.pointer_mut(ort).expect("Regler") = json!(wert);
        q
    }

    /// Zweihundert Reglerzüge nehmen keinen älteren Schritt weg.
    #[test]
    fn zweihundert_reglerzuege_behalten_die_geloeschte_note() {
        const ZUEGE: usize = 200;
        let projektname = name("musterklang-200");
        let mut anfang = projekt(4);
        anfang
            .extensions
            .insert("musterKlang".into(), klang_je_muster());
        let ganz = serde_json::to_vec(&anfang.extensions["musterKlang"])
            .expect("darstellbar")
            .len();
        assert!(
            ganz * 2 * ZUEGE > VERLAUF_BUDGET_BYTES,
            "Kontrolle: ganz kopiert sprengten die Züge den Verlauf ({ganz} Byte je Teilbaum)"
        );
        let mut stand = anfang.clone();
        stand.patterns[0].notes.remove(1);
        assert!(matches!(
            record(&projektname, Some(1), &anfang, &stand, "r"),
            Recorded::Gemerkt(_)
        ));
        for zug in 0..ZUEGE {
            let (g, s) = (zug % 4, zug % 3);
            let ort = format!(
                "/muster/muster:{}/geraete/geraet:{g}/spuren/spur:{g}:{s}/werte/regler.{:02}",
                zug % 8,
                zug % 64
            );
            let neu = regler(&stand, &ort, 1000 + zug);
            let Recorded::Gemerkt(verlauf) = record(&projektname, Some(1), &stand, &neu, "r")
            else {
                panic!("Zug {zug} ist kein Schritt");
            };
            assert_eq!(verlauf.undo_groups, zug + 2, "Zug {zug} nahm Schritte weg");
            stand = neu;
        }
        for schritt in 0..=ZUEGE {
            let zurueck = plan(&projektname, Some(1), Direction::Undo, "r", &stand)
                .unwrap_or_else(|e| panic!("Schritt {schritt}: {}", e.message));
            apply(&mut stand, &zurueck.operations).expect("anwendbar");
            committed(&projektname, Some(1), Direction::Undo, "r");
        }
        assert_eq!(stand, anfang, "alles zurück, auch die Note");
        vergiss(&projektname);
    }

    /// Ein Muster bekommt seinen eigenen Klang, ein zweites übernimmt ihn, das erste gibt ihn wieder ab, dann das
    /// letzte: Jeder Schritt geht einzeln und genau zurück und wieder vor — auch der, mit dem der Teilbaum erst
    /// entsteht, und der, mit dem er ganz verschwindet.
    #[test]
    fn musterklang_an_uebernommen_und_aus_geht_genau_zurueck() {
        let projektname = name("musterklang-anaus");
        let klang = klang_je_muster();
        let satz = |m: &str| klang["muster"][m].clone();
        let mit = |muster: Value| {
            let mut p = projekt(1);
            p.extensions.insert(
                "musterKlang".into(),
                json!({"version": 1, "muster": muster}),
            );
            p
        };
        let staende = [
            projekt(1),
            mit(json!({"a": satz("muster:0")})),
            mit(json!({"a": satz("muster:0"), "b": satz("muster:0")})),
            mit(json!({"b": satz("muster:0")})),
            projekt(1),
        ];
        for paar in staende.windows(2) {
            assert!(matches!(
                record(&projektname, None, &paar[0], &paar[1], "r"),
                Recorded::Gemerkt(_)
            ));
        }
        let mut stand = staende[staende.len() - 1].clone();
        for (richtung, folge) in [
            (Direction::Undo, [3usize, 2, 1, 0]),
            (Direction::Redo, [1, 2, 3, 4]),
        ] {
            for ziel in folge {
                let schritt = plan(&projektname, None, richtung, "r", &stand).expect("geht");
                apply(&mut stand, &schritt.operations).expect("anwendbar");
                committed(&projektname, None, richtung, "r");
                assert_eq!(stand, staende[ziel], "{richtung:?} auf Stand {ziel}");
            }
        }
        vergiss(&projektname);
    }

    /// Zwei Fenster an verschiedenen Mustern oder Geräten stören einander nicht: Das Zurück des einen lässt den
    /// Griff des anderen stehen. Kontrolle: dieselbe Spur im selben Muster ist ein Konflikt, und der Satz nennt
    /// den Ort in Worten.
    #[test]
    fn zwei_sitzungen_an_verschiedenen_geraetespuren_stoeren_einander_nicht() {
        let projektname = name("musterklang-zwei");
        let mut anfang = projekt(1);
        anfang
            .extensions
            .insert("musterKlang".into(), klang_je_muster());
        anfang.extensions.insert(
            "beatgeraete".into(),
            json!({"version": 1, "liste": [
                {"id": "geraet:0", "preset": {"kennung": "a", "geaendert": false}},
                {"id": "geraet:1", "preset": {"kennung": "b", "geaendert": false}}]}),
        );
        let gedreht = |p: &Project, geraet: usize| {
            let mut q = p.clone();
            q.extensions.get_mut("beatgeraete").expect("Geräte")["liste"][geraet]["preset"]["geaendert"] =
                json!(true);
            q
        };
        let ort = |m: usize, s: usize, r: usize| {
            format!("/muster/muster:{m}/geraete/geraet:0/spuren/spur:0:{s}/werte/regler.{r:02}")
        };
        let eins = regler(&gedreht(&anfang, 0), &ort(0, 0, 0), 5000);
        record(&projektname, Some(1), &anfang, &eins, "r");
        let zwei = regler(&gedreht(&eins, 1), &ort(1, 1, 0), 6000);
        record(&projektname, Some(2), &eins, &zwei, "r");
        let schritt = plan(&projektname, Some(1), Direction::Undo, "r", &zwei)
            .unwrap_or_else(|e| panic!("kein Konflikt erwartet: {}", e.message));
        let mut zurueck = zwei.clone();
        apply(&mut zurueck, &schritt.operations).expect("anwendbar");
        assert_eq!(
            zurueck,
            regler(&gedreht(&anfang, 1), &ort(1, 1, 0), 6000),
            "der Griff der anderen Sitzung bleibt"
        );

        let drei = regler(&zwei, &ort(0, 0, 1), 7000);
        record(&projektname, Some(2), &zwei, &drei, "r");
        let absage = plan(&projektname, Some(1), Direction::Undo, "r", &drei)
            .expect_err("dieselbe Spur im selben Muster ist ein Konflikt");
        assert_eq!(absage.code, EditErrorCode::ObjectChanged);
        assert!(
            absage.message.contains("Klang des Musters"),
            "{}",
            absage.message
        );
        vergiss(&projektname);
    }

    #[test]
    fn seq_arbeitsplatz_vorbedingung_prueft_nur_den_bekannten_eintrag() {
        let projektname = name("seq-arbeitsplatz-konflikt");
        let alt = projekt(1);
        let mut neu = alt.clone();
        neu.extensions.insert(
            "seqArbeitsplatz".into(),
            serde_json::json!({"kanalzug": {"seqFader": 0.8}}),
        );
        assert!(matches!(
            record(&projektname, None, &alt, &neu, "r1"),
            Recorded::Gemerkt(_)
        ));
        neu.extensions
            .insert("fremd".into(), serde_json::json!({"spaeter": true}));
        let undo = plan(&projektname, None, Direction::Undo, "r1", &neu).unwrap();
        let mut zurueck = neu.clone();
        apply(&mut zurueck, &undo.operations).unwrap();
        assert!(!zurueck.extensions.contains_key("seqArbeitsplatz"));
        assert_eq!(zurueck.extensions["fremd"], neu.extensions["fremd"]);
        neu.extensions.get_mut("seqArbeitsplatz").unwrap()["kanalzug"]["seqFader"] =
            serde_json::json!(0.5);
        let fehler = plan(&projektname, None, Direction::Undo, "r1", &neu).unwrap_err();
        assert_eq!(fehler.code, EditErrorCode::ObjectChanged);
        assert!(fehler.message.contains("Sequenzerklang"));
        vergiss(&projektname);
    }

    /// Ein Sequenzerprojekt wie aus der Oberfläche: der globale Sequenzer mit vier
    /// Stimmen und acht Mustern (das erste mit Noten), Routen und Hauptarrangement.
    fn sequenzerprojekt(identitaet: &str) -> Project {
        // Acht Plätze zu je vier Stimmen; im ersten spielt jede Stimme einen Schlag.
        let mut alle = vec![vec![vec![false; 16]; 4]; 8];
        for stimme in 0..4 {
            alle[0][stimme][stimme * 4] = true;
        }
        let p = crate::projekt::migration::migrate(
            &json!({"sequenzer":{"stimmen":4,"bpm":120,"musterAlle":alle}}),
            identitaet,
        )
        .expect("Sequenzerprojekt");
        p.validate().expect("das Sequenzerprojekt ist gueltig");
        p
    }

    fn muster_id(p: &Project, platz: usize) -> ObjectId {
        p.global_sequencer
            .as_ref()
            .expect("Sequenzer")
            .state
            .pattern_ids[platz]
            .clone()
    }

    fn muster_mut<'a>(p: &'a mut Project, id: &ObjectId) -> &'a mut Pattern {
        p.patterns.iter_mut().find(|m| &m.id == id).expect("Muster")
    }

    /// Eine Karte mit einem Schlüssel, der erst zur Laufzeit feststeht.
    fn karte(schluessel: &str, wert: Value) -> Value {
        let mut k = serde_json::Map::new();
        k.insert(schluessel.into(), wert);
        Value::Object(k)
    }

    #[test]
    fn welle2_griffe_sind_schritte_und_gehen_exakt_zurueck() {
        type Tat = fn(&mut Project);
        let taten: [(&str, Tat); 8] = [
            ("Musterbewertung", |p| {
                let ziel = muster_id(p, 1);
                p.extensions
                    .insert("variantRatings".into(), karte(&ziel.0, json!(4)));
            }),
            ("Fassungsbewertung", |p| {
                let id = p.id.0.clone();
                p.extensions.insert(
                    "variantFamily".into(),
                    json!({"id":id,"root":{"project":"Welle2","id":id,"revision":null},
                        "parent":null,"kind":"final","rating":5}),
                );
            }),
            ("Exportnachtrag", |p| {
                let familie = p.extensions.get_mut("variantFamily").expect("Familie");
                familie["exports"] = json!([{"path":"C:/beats/welle2.wav","name":"welle2",
                    "source":{"project":"Welle2","revision":"r3","address":"global"},"durationS":8.0}]);
            }),
            ("Vollkopie", |p| {
                let (quelle_id, ziel_id) = (muster_id(p, 0), muster_id(p, 1));
                let quelle = p
                    .patterns
                    .iter()
                    .find(|m| m.id == quelle_id)
                    .expect("Quelle")
                    .clone();
                let ziel = muster_mut(p, &ziel_id);
                ziel.notes = quelle
                    .notes
                    .iter()
                    .map(|n| Note {
                        id: ObjectId(format!("{}:kopie", n.id.0)),
                        ..n.clone()
                    })
                    .collect();
                ziel.length = quelle.length;
                ziel.name = format!("{} Kopie", quelle.name);
                ziel.groove = quelle.groove.clone();
                let spuren: Vec<Value> = p
                    .global_sequencer
                    .as_ref()
                    .expect("Sequenzer")
                    .track_ids
                    .iter()
                    .map(|t| json!(t.0))
                    .collect();
                let klang = p
                    .extensions
                    .entry("patternSounds".into())
                    .or_insert_with(|| json!({}));
                klang[ziel_id.0.as_str()] = Value::Array(spuren);
                if let Some(Value::Object(bewertungen)) = p.extensions.get_mut("variantRatings") {
                    bewertungen.remove(&ziel_id.0);
                }
            }),
            ("Klang abzweigen", |p| {
                let muster = muster_id(p, 0);
                let quelle = muster_mut(p, &muster).notes[0].track_id.clone();
                let neu = ObjectId(format!("{}:zweig", quelle.0));
                let mut spur = p
                    .tracks
                    .iter()
                    .find(|t| t.id == quelle)
                    .expect("Spur")
                    .clone();
                spur.id = neu.clone();
                spur.name = format!("{} · Zweig", spur.name);
                let routen: Vec<Route> = p
                    .routes
                    .iter()
                    .filter(|r| r.from == RoutePort::Track(quelle.clone()))
                    .cloned()
                    .collect();
                for (i, mut route) in routen.into_iter().enumerate() {
                    route.id = ObjectId(format!("{}:route:{i}", neu.0));
                    route.from = RoutePort::Track(neu.clone());
                    p.routes.push(route);
                }
                for arrangement in &mut p.arrangements {
                    if arrangement.track_ids.contains(&quelle) {
                        arrangement.track_ids.push(neu.clone());
                    }
                }
                p.global_sequencer
                    .as_mut()
                    .expect("Sequenzer")
                    .track_ids
                    .push(neu.clone());
                for note in &mut muster_mut(p, &muster).notes {
                    if note.track_id == quelle {
                        note.track_id = neu.clone();
                    }
                }
                p.tracks.push(spur);
                let klang = p
                    .extensions
                    .entry("patternSounds".into())
                    .or_insert_with(|| json!({}));
                klang[muster.0.as_str()] = json!([neu.0]);
            }),
            ("Spurrolle", |p| {
                let spur = p.global_sequencer.as_ref().expect("Sequenzer").track_ids[0].clone();
                p.extensions
                    .insert("seqRoles".into(), karte(&spur.0, json!("Haupttöne")));
            }),
            ("Reviewrunde", |p| {
                p.extensions.insert(
                    "reviewRounds".into(),
                    json!([{"runde":"r1","status":"offen","frage":"Trägt der Drop?","umfang":"Takt 1-8",
                        "vorschau":{"fassung":1,"a":{"pfad":"a.wav"},"b":{"pfad":"b.wav"}},
                        "antwort":null,"nutzerbewertung":null}]),
                );
            }),
            ("Reviewantwort", |p| {
                let runden = p.extensions.get_mut("reviewRounds").expect("Runden");
                runden[0]["antwort"] = json!({"text":"Ja","art":"messbefundOderBegruendung"});
                runden[0]["status"] = json!("beantwortet");
            }),
        ];

        let projektname = name("welle2-griffe");
        let start = sequenzerprojekt("welle2-griffe");
        // Sitzung 2: ein älterer Schritt an einer Stelle, die keiner der Griffe berührt.
        let mut stand = start.clone();
        stand.master.channel.gain_db = -3.0;
        let mut revision = 1;
        assert!(matches!(
            record(&projektname, Some(2), &start, &stand, "r1"),
            Recorded::Gemerkt(_)
        ));
        let mut staende = vec![stand.clone()];
        for (was, tat) in taten.iter() {
            let mut neu = stand.clone();
            tat(&mut neu);
            neu.edit_revision += 1;
            neu.validate().unwrap_or_else(|e| panic!("{was}: {e}"));
            revision += 1;
            let gemerkt = record(&projektname, Some(1), &stand, &neu, &format!("r{revision}"));
            assert!(
                matches!(gemerkt, Recorded::Gemerkt(_)),
                "{was}: {gemerkt:?}"
            );
            staende.push(neu.clone());
            stand = neu;
        }
        assert_eq!(stats(&projektname, Some(1)).undo_groups, taten.len());
        assert_eq!(
            stats(&projektname, Some(2)).undo_groups,
            1,
            "Sitzung 2 behält ihren Schritt"
        );

        // Alles zurück: Jeder Schritt trifft seinen Vorgänger exakt.
        let mut aktuell = stand.clone();
        for i in (0..taten.len()).rev() {
            let schritt = plan(
                &projektname,
                Some(1),
                Direction::Undo,
                &format!("r{revision}"),
                &aktuell,
            )
            .unwrap_or_else(|e| panic!("{}: {}", taten[i].0, e.message));
            apply(&mut aktuell, &schritt.operations).expect("anwendbar");
            assert_eq!(
                inhalt(&aktuell),
                inhalt(&staende[i]),
                "zurück: {}",
                taten[i].0
            );
            revision += 1;
            committed(
                &projektname,
                Some(1),
                Direction::Undo,
                &format!("r{revision}"),
            );
        }
        // Und wieder vor.
        for i in 0..taten.len() {
            let schritt = plan(
                &projektname,
                Some(1),
                Direction::Redo,
                &format!("r{revision}"),
                &aktuell,
            )
            .unwrap_or_else(|e| panic!("{}: {}", taten[i].0, e.message));
            apply(&mut aktuell, &schritt.operations).expect("anwendbar");
            assert_eq!(
                inhalt(&aktuell),
                inhalt(&staende[i + 1]),
                "vor: {}",
                taten[i].0
            );
            revision += 1;
            committed(
                &projektname,
                Some(1),
                Direction::Redo,
                &format!("r{revision}"),
            );
        }
        // Sitzung 2 nimmt ihren Schritt weiter zurück.
        let schritt = plan(
            &projektname,
            Some(2),
            Direction::Undo,
            &format!("r{revision}"),
            &aktuell,
        )
        .expect("Sitzung 2 kann zurücknehmen");
        apply(&mut aktuell, &schritt.operations).expect("anwendbar");
        assert_eq!(aktuell.master.channel.gain_db, start.master.channel.gain_db);
        vergiss(&projektname);
    }

    /// Ein Bankeintrag, wie `seqBankSichern` ihn anlegt: ein Muster mit 64 Noten.
    fn bankeintrag(p: &Project, i: usize) -> Value {
        let mut muster = p
            .patterns
            .iter()
            .find(|m| m.id == muster_id(p, 0))
            .expect("Muster")
            .clone();
        let spur = muster.notes[0].track_id.clone();
        muster.notes = (0..64).map(|n| note(&spur, n)).collect();
        json!({"id":format!("bank:{i}"),"name":format!("Fassung {i}"),
            "ownerId":p.global_sequencer.as_ref().expect("Sequenzer").id.0,
            "favorite":false,"pattern":muster,"automation":[]})
    }

    #[test]
    fn musterbank_mit_200_eintraegen_haelt_schritte_klein() {
        let projektname = name("musterbank-200");
        let mut alt = sequenzerprojekt("musterbank-200");
        let bank: Vec<Value> = (0..200).map(|i| bankeintrag(&alt, i)).collect();
        let bank_bytes = serde_json::to_vec(&bank).expect("darstellbar").len();
        assert!(
            bank_bytes * 2 > BUDGET_DAMALS,
            "die Kontrolle: ganz kopiert sprengte die Bank das Budget ({bank_bytes} Bytes)"
        );
        let nullen = vec![0.0f64; 16];
        alt.extensions.insert(
            "seqArbeitsplatz".into(),
            json!({"adresse":"global","kanalzug":{"seqStimmeGainDb":nullen.clone(),"seqStimmeSend":nullen},
                "spielweisenGespeichert":true}),
        );
        alt.extensions.insert("seqPatternBank".into(), json!(bank));
        let mut staende = vec![alt.clone()];
        type Action = fn(&mut Project);
        let griffe: [(&str, Action); 4] = [
            ("Note", |p| {
                let id = muster_id(p, 0);
                muster_mut(p, &id).notes[0].velocity = 64;
            }),
            ("Kanalzug", |p| {
                p.extensions.get_mut("seqArbeitsplatz").expect("Platz")["kanalzug"]["seqStimmeGainDb"]
                    [0] = json!(-6.0);
            }),
            ("Favorit", |p| {
                p.extensions.get_mut("seqPatternBank").expect("Bank")[100]["favorite"] =
                    json!(true);
            }),
            ("Sichern", |p| {
                let eintrag = bankeintrag(p, 200);
                p.extensions
                    .get_mut("seqPatternBank")
                    .expect("Bank")
                    .as_array_mut()
                    .expect("Bank")
                    .push(eintrag);
            }),
        ];
        let mut vorher_bytes = 0;
        for (i, (was, griff)) in griffe.iter().enumerate() {
            let mut neu = staende[i].clone();
            griff(&mut neu);
            let Recorded::Gemerkt(stand) = record(
                &projektname,
                None,
                &staende[i],
                &neu,
                &format!("r{}", i + 1),
            ) else {
                panic!("{was}: der Griff ist bekannt");
            };
            let schritt = stand.used_bytes - vorher_bytes;
            vorher_bytes = stand.used_bytes;
            assert_eq!(stand.undo_groups, i + 1, "{was}: ältere Schritte bleiben");
            let grenze = if *was == "Sichern" || *was == "Favorit" {
                // Ein Eintrag mit 64 Noten, hin und zurück.
                64 * 1024
            } else {
                4 * 1024
            };
            assert!(
                schritt < grenze,
                "{was}: der Schritt wiegt {schritt} Bytes (Grenze {grenze})"
            );
            staende.push(neu);
        }
        assert!(
            vorher_bytes < 128 * 1024,
            "der ganze Verlauf wiegt {vorher_bytes} Bytes"
        );
        let mut aktuell = staende[griffe.len()].clone();
        let mut revision = griffe.len();
        for i in (0..griffe.len()).rev() {
            let schritt = plan(
                &projektname,
                None,
                Direction::Undo,
                &format!("r{revision}"),
                &aktuell,
            )
            .expect("Plan");
            apply(&mut aktuell, &schritt.operations).expect("anwendbar");
            assert_eq!(inhalt(&aktuell), inhalt(&staende[i]), "{}", griffe[i].0);
            revision += 1;
            committed(&projektname, None, Direction::Undo, &format!("r{revision}"));
        }
        vergiss(&projektname);
    }

    /// „Spur angelegt“ überlebt eine Musterwahl und einen Deckgriff: Der Schritt
    /// nennt die Spurliste des Besitzers, die eine Route und das Hauptarrangement.
    #[test]
    fn spur_anlegen_ueberlebt_musterwahl_und_deckgriff() {
        let projektname = name("spur-anlegen-grenze");
        let alt = sequenzerprojekt("spur-anlegen-grenze");
        // Die Tat von `spurAnlegen` (server/projekte/transaktionen.rs): Spur, Besitzerliste,
        // Hauptarrangement, Route zum Besitzer.
        let mut neu = alt.clone();
        let besitzer = neu.global_sequencer.as_ref().expect("Sequenzer").id.clone();
        let mut spur = neu.tracks[0].clone();
        spur.id = ObjectId("transaktion:1:spur".into());
        spur.name = "Neue Stimme".into();
        neu.global_sequencer
            .as_mut()
            .expect("Sequenzer")
            .track_ids
            .push(spur.id.clone());
        let wurzel = neu.root_arrangement_id.clone();
        if let Some(a) = neu.arrangements.iter_mut().find(|a| a.id == wurzel) {
            a.track_ids.push(spur.id.clone());
        }
        neu.routes.push(Route {
            id: ObjectId("transaktion:1:route".into()),
            from: RoutePort::Track(spur.id.clone()),
            to: RoutePort::GlobalSequencer(besitzer),
            gain_db: 0.0,
            enabled: true,
            pre_fader: false,
        });
        neu.tracks.push(spur);
        neu.validate().expect("gueltig");
        let Recorded::Gemerkt(stand) = record(&projektname, Some(1), &alt, &neu, "r1") else {
            panic!("Spur angelegt ist bekannt");
        };
        assert!(stand.used_bytes < 8 * 1024, "{} Bytes", stand.used_bytes);

        // Sitzung 2: eine Musterwahl, ein Decktempo und eine weitere Route.
        let mut spaeter = neu.clone();
        let zweites = muster_id(&spaeter, 1);
        let zustand = &mut spaeter.global_sequencer.as_mut().expect("Sequenzer").state;
        zustand.selected_pattern_id = zweites.clone();
        zustand.playing_pattern_id = zweites.clone();
        spaeter.decks[1].transport.pitch_ratio = 1.05;
        // Eine vorhandene Route (nicht die neue) bekommt einen anderen Pegel.
        spaeter.routes[0].gain_db = -6.0;
        let fremde_route = spaeter.routes[0].id.clone();
        spaeter.validate().expect("gueltig");
        assert!(matches!(
            record(&projektname, Some(2), &neu, &spaeter, "r2"),
            Recorded::Gemerkt(_)
        ));

        let schritt = plan(&projektname, Some(1), Direction::Undo, "r2", &spaeter)
            .expect("die Musterwahl berührt den Schritt nicht");
        let mut zurueck = spaeter.clone();
        apply(&mut zurueck, &schritt.operations).expect("anwendbar");
        zurueck.validate().expect("gueltig");
        assert!(
            !zurueck
                .tracks
                .iter()
                .any(|t| t.id.0 == "transaktion:1:spur")
        );
        assert!(
            !zurueck
                .routes
                .iter()
                .any(|r| r.id.0 == "transaktion:1:route")
        );
        let zustand = &zurueck.global_sequencer.as_ref().expect("Sequenzer").state;
        assert_eq!(
            zustand.selected_pattern_id, zweites,
            "die Musterwahl bleibt"
        );
        assert_eq!(
            zurueck.decks[1].transport.pitch_ratio, 1.05,
            "das Decktempo bleibt"
        );
        assert!(
            zurueck
                .routes
                .iter()
                .any(|r| r.id == fremde_route && r.gain_db == -6.0),
            "der fremde Routenpegel bleibt"
        );

        // Kontrolle: Ändert Sitzung 2 die Spurliste selbst, ist es ein Konflikt.
        let mut liste = neu.clone();
        liste
            .global_sequencer
            .as_mut()
            .expect("Sequenzer")
            .track_ids
            .swap(0, 1);
        let tafel = name("spur-anlegen-grenze-b");
        assert!(matches!(
            record(&tafel, Some(1), &alt, &neu, "r1"),
            Recorded::Gemerkt(_)
        ));
        let fehler = plan(&tafel, Some(1), Direction::Undo, "r1", &liste)
            .expect_err("die Spurliste wurde seither geändert");
        assert_eq!(fehler.code, EditErrorCode::ObjectChanged);
        assert!(fehler.message.contains("Sequenzer"), "{}", fehler.message);
        vergiss(&projektname);
        vergiss(&tafel);
    }

    /// Eine Quelle mit Ort und Herkunft — mehr braucht der Dienst nicht.
    fn quelle(
        id: &str,
        ort: &str,
        herkunft: crate::projekt::SourceOrigin,
    ) -> crate::projekt::Source {
        crate::projekt::Source {
            id: ObjectId(id.into()),
            name: id.into(),
            location: ort.into(),
            previous_locations: Vec::new(),
            format: None,
            fingerprint: None,
            beatgrid: None,
            origin: herkunft,
        }
    }

    /// Ein Audioclip, der auf eine Quelle zeigt.
    fn audio_clip(id: &str, quell_id: &str, arrangement: &ObjectId, spur: &ObjectId) -> Clip {
        Clip {
            muted: false,
            color: None,
            id: ObjectId(id.into()),
            name: id.into(),
            arrangement_id: arrangement.clone(),
            track_id: spur.clone(),
            start: MusicalTime::ZERO,
            duration: MusicalTime::ticks(3840),
            gain_db: 0.0,
            fades: crate::projekt::Fades::default(),
            content: crate::projekt::ClipContent::Audio {
                source_id: ObjectId(quell_id.into()),
                source_start: crate::projekt::SourceTime(0.0),
                source_duration: crate::projekt::SourceTime(2.0),
                warp: crate::projekt::Warp::default(),
            },
            processing: Vec::new(),
            polarity: false,
            offset_ms: 0.0,
            pitch_semitones: 0.0,
            pitch_mode: crate::projekt::PitchMode::default(),
        }
    }

    /// Die Quelle eines Clips wechseln ist ein Schritt.
    ///
    /// Die spektrale Daempfung schreibt eine neue, abgeleitete Datei und
    /// legt den Clip darauf. Beides zusammen — ein Eintrag mehr in
    /// `sources` und ein anderes `sourceId` im Clip — muss der Dienst als
    /// eine Tat kennen, sonst kaeme das Dokument als „unbekannt"
    /// zurueck und die ganze Historie waere verworfen.
    #[test]
    fn clip_quelle_wechseln_ist_ein_schritt_zurueck() {
        let projektname = name("quelle-wechseln");
        let mut alt = projekt(1);
        let arrangement = alt.root_arrangement_id.clone();
        let spur = alt.tracks[0].id.clone();
        alt.sources.push(quelle(
            "test:quelle:original",
            "C:/musik/original.wav",
            crate::projekt::SourceOrigin::Imported,
        ));
        alt.clips.push(audio_clip(
            "test:clip",
            "test:quelle:original",
            &arrangement,
            &spur,
        ));

        let mut neu = alt.clone();
        neu.sources.push(quelle(
            "test:quelle:abgeleitet",
            "C:/daten/schnitte/abgeleitet/original-spektrum-0.wav",
            crate::projekt::SourceOrigin::Derived {
                source_ids: vec![ObjectId("test:quelle:original".into())],
                operation: "spektrale Daempfung".into(),
                parameters: Parameters::new(),
                provider: None,
            },
        ));
        if let crate::projekt::ClipContent::Audio { source_id, .. } = &mut neu.clips[0].content {
            *source_id = ObjectId("test:quelle:abgeleitet".into());
        }

        let transaktion = difference(&alt, &neu).expect("der Dienst kennt den Quellenwechsel");
        let mut hin = alt.clone();
        apply(&mut hin, &transaktion.forward).expect("hin");
        assert!(wertgleich(&hin, &neu), "der Weg hin trifft das Dokument");
        let mut zurueck = neu.clone();
        apply(&mut zurueck, &transaktion.backward).expect("zurueck");
        assert!(
            wertgleich(&zurueck, &alt),
            "der Weg zurueck legt den Clip auf die Originalquelle"
        );

        // Und derselbe Weg ueber die Historie, wie ihn die Route geht.
        assert!(matches!(
            record(&projektname, None, &alt, &neu, "r1"),
            Recorded::Gemerkt(_)
        ));
        let schritt =
            plan(&projektname, None, Direction::Undo, "r1", &neu).expect("ein Schritt liegt da");
        let mut stand = neu.clone();
        apply(&mut stand, &schritt.operations).expect("rueckgaengig");
        assert!(wertgleich(&stand, &alt));
        // Die abgeleitete Quelle ist danach auch aus dem Dokument heraus —
        // die Datei bleibt auf der Platte, der Eintrag nicht im Projekt.
        assert!(
            !stand
                .sources
                .iter()
                .any(|q| q.id.0 == "test:quelle:abgeleitet"),
            "die abgeleitete Quelle steht noch im Dokument"
        );
        vergiss(&projektname);
    }

    /// Die Oberflaechengeste (ein ganzes Dokument) und der Dienstaufruf
    /// (die Operation) enden auf demselben Dokument.
    #[test]
    fn ui_and_structured_request_use_the_same_edit_path() {
        let alt = projekt(3);
        let mut neu = alt.clone();
        neu.patterns[0].notes.remove(1);

        let transaktion = difference(&alt, &neu).expect("eine Notenaenderung ist bekannt");
        let mut ueber_dienst = alt.clone();
        apply(&mut ueber_dienst, &transaktion.forward).expect("anwendbar");
        assert!(wertgleich(&ueber_dienst, &neu));
        assert_eq!(transaktion.forward.len(), 1);
        let EditOperation::NotenTeil { weg, setzen, .. } = &transaktion.backward[0] else {
            panic!("eine Notenoperation");
        };
        assert!(weg.is_empty());
        assert_eq!(setzen.len(), 1);
        assert_eq!(setzen[0].index, 1);
        assert_eq!(setzen[0].note, alt.patterns[0].notes[1]);
    }

    /// Ein Muster mit so vielen Noten, dass seine ganze Liste allein 2 MiB übersteigt.
    fn grosses_muster(noten: usize) -> Project {
        let mut p = projekt(1);
        let vorlage = p.patterns[0].notes[0].clone();
        p.patterns[0].notes = (0..noten)
            .map(|i| {
                let mut n = vorlage.clone();
                n.id = ObjectId(format!(
                    "test:note:gross:{i:06}:kennung-wie-im-echten-projekt"
                ));
                n.start = MusicalTime::ticks((i as i64 % 16) * 240);
                n.pitch = 24 + (i % 72) as u8;
                n
            })
            .collect();
        p
    }

    #[test]
    fn a_notengriff_an_einem_grossen_muster_wiegt_eine_note() {
        let projektname = name("gross");
        let alt = grosses_muster(20_000);
        let mut neu = alt.clone();
        neu.patterns[0].notes[12_345].pitch = 99;
        neu.patterns[0].notes.remove(7);
        let mut dazu = alt.patterns[0].notes[0].clone();
        dazu.id = ObjectId("test:note:gross:neu".into());
        dazu.velocity = 5;
        neu.patterns[0].notes.insert(500, dazu);

        let ganze_liste = Entry::gemessen(
            "Kontrolle".into(),
            "noten",
            vec![EditOperation::Noten {
                pattern: alt.patterns[0].id.clone(),
                notes: neu.patterns[0].notes.to_vec(),
            }],
            vec![EditOperation::Noten {
                pattern: alt.patterns[0].id.clone(),
                notes: alt.patterns[0].notes.to_vec(),
            }],
        );
        assert!(
            ganze_liste.bytes > BUDGET_DAMALS,
            "Kontrolle: als ganze Liste wäre der Schritt {} Byte, mehr als der Verlauf",
            ganze_liste.bytes
        );

        let Recorded::Gemerkt(stand) = record(&projektname, Some(3), &alt, &neu, "r1") else {
            panic!("der Griff wird ein Schritt");
        };
        assert_eq!(stand.undo_groups, 1);
        assert!(
            stand.used_bytes < 4 * 1024,
            "ein Griff an drei Noten wiegt {} Byte",
            stand.used_bytes
        );
        assert_eq!(
            stand.undo_label.as_deref(),
            Some("Note gesetzt, Note gelöscht, Note verschoben")
        );

        let rueckweg = plan(&projektname, Some(3), Direction::Undo, "r1", &neu).expect("Plan");
        let mut zurueck = neu.clone();
        apply(&mut zurueck, &rueckweg.operations).expect("anwendbar");
        assert_eq!(
            zurueck.patterns[0].notes, alt.patterns[0].notes,
            "Reihenfolge eingeschlossen"
        );
        committed(&projektname, Some(3), Direction::Undo, "r2");

        let hinweg = plan(&projektname, Some(3), Direction::Redo, "r2", &zurueck).expect("Plan");
        let mut vor = zurueck.clone();
        apply(&mut vor, &hinweg.operations).expect("anwendbar");
        assert_eq!(vor.patterns[0].notes, neu.patterns[0].notes);
        vergiss(&projektname);
    }

    /// Ordnet jemand die unberührten Noten um, beschreibt nur die ganze Liste den Schritt exakt. Eine
    /// doppelte Kennung ebenso.
    #[test]
    fn a_umgeordnete_noten_bleiben_eine_ganze_liste() {
        let alt = projekt(4);
        let mut neu = alt.clone();
        neu.patterns[0].notes.swap(0, 3);
        neu.patterns[0].notes[1].velocity = 7;
        let t = difference(&alt, &neu).expect("bekannt");
        assert!(matches!(&t.forward[0], EditOperation::Noten { notes, .. } if notes.len() == 4));
        let mut zurueck = neu.clone();
        apply(&mut zurueck, &t.backward).unwrap();
        assert_eq!(zurueck.patterns[0].notes, alt.patterns[0].notes);

        let mut doppelt = alt.clone();
        let erste = doppelt.patterns[0].notes[0].clone();
        doppelt.patterns[0].notes.push(erste);
        assert!(noten_teil_von(&doppelt.patterns[0].notes, &alt.patterns[0].notes).is_none());
    }

    /// Ein Teilschritt prüft die Noten, die er nennt, und sonst keine.
    #[test]
    fn a_teilschritt_prueft_nur_seine_noten() {
        let alt = grosses_muster(50);
        let mut neu = alt.clone();
        neu.patterns[0].notes[10].velocity = 11;
        let t = difference(&alt, &neu).unwrap();
        assert!(
            matches!(&t.forward[0], EditOperation::NotenTeil { setzen, weg, .. } if setzen.len() == 1 && weg.is_empty())
        );
        assert!(traegt(&neu, &t.forward).is_ok(), "unverändert geht es");
        assert!(unberuehrt(&neu, &t.forward));
        let mut andere = neu.clone();
        andere.patterns[0].notes[20].velocity = 22;
        let mut umgestellt = neu.clone();
        umgestellt.patterns[0].notes.swap(0, 1);
        for (stand, was) in [(&andere, "eine andere Note"), (&umgestellt, "die Folge")] {
            assert!(traegt(stand, &t.forward).is_ok(), "{was} stört nicht");
            assert!(!unberuehrt(stand, &t.forward), "{was}: neu messen");
        }
        let mut seine = neu.clone();
        seine.patterns[0].notes[10].pitch += 1;
        assert!(traegt(&seine, &t.forward).is_err(), "seine Note");
        seine.patterns[0].notes.remove(10);
        assert!(traegt(&seine, &t.forward).is_err(), "seine Note fehlt");
        // Die ganze Liste prüft jede Note, aber nicht ihre Folge.
        let ganz = [EditOperation::Noten {
            pattern: neu.patterns[0].id.clone(),
            notes: neu.patterns[0].notes.to_vec(),
        }];
        assert!(traegt(&umgestellt, &ganz).is_ok());
        assert!(traegt(&andere, &ganz).is_err());
        // Ebenso ein ganzes Muster, das ein Schritt angelegt oder kopiert hat.
        let mut leer = neu.clone();
        leer.patterns.clear();
        let angelegt = difference(&leer, &neu).unwrap().forward;
        assert!(traegt(&umgestellt, &angelegt).is_ok());
        assert!(!unberuehrt(&umgestellt, &angelegt), "aber neu messen");
        assert!(traegt(&andere, &angelegt).is_err());
    }

    /// Loeschen, zuruecknehmen, wieder vor.
    #[test]
    fn delete_undo_and_redo_reach_the_same_document() {
        let projektname = name("undo");
        let alt = projekt(3);
        let mut neu = alt.clone();
        neu.patterns[0].notes.remove(1);

        let gemerkt = record(&projektname, Some(7), &alt, &neu, "rev-neu");
        let Recorded::Gemerkt(stand) = gemerkt else {
            panic!("die Aenderung ist bekannt: {gemerkt:?}");
        };
        assert_eq!(stand.undo_groups, 1);
        assert_eq!(stand.redo_groups, 0);
        assert!(stand.used_bytes > 0 && stand.used_bytes < stand.budget_bytes);

        let zurueck_plan =
            plan(&projektname, Some(7), Direction::Undo, "rev-neu", &neu).expect("Plan");
        let mut zurueck = neu.clone();
        apply(&mut zurueck, &zurueck_plan.operations).expect("anwendbar");
        zurueck.edit_revision += 1;
        assert!(wertgleich(&zurueck, &alt), "rueckgaengig = der alte Stand");
        let stand = committed(&projektname, Some(7), Direction::Undo, "rev-alt");
        assert_eq!((stand.undo_groups, stand.redo_groups), (0, 1));

        let vor_plan =
            plan(&projektname, Some(7), Direction::Redo, "rev-alt", &zurueck).expect("Plan");
        let mut vor = zurueck.clone();
        apply(&mut vor, &vor_plan.operations).expect("anwendbar");
        assert!(wertgleich(&vor, &neu), "wiederholen = der neue Stand");
        let stand = committed(&projektname, Some(7), Direction::Redo, "rev-neu");
        assert_eq!((stand.undo_groups, stand.redo_groups), (1, 0));
        vergiss(&projektname);
    }

    /// Eine Aenderung, die der Dienst nicht ausdruecken kann, wird nicht
    /// stillschweigend als „nichts passiert" verbucht: Sie raeumt die
    /// Historie ab — und nennt, woran es liegt.
    ///
    /// Unbekannt sind Name, Teilung und Hauptarrangement. Erweiterungen sind bekannt.
    #[test]
    fn unknown_change_is_reported_and_clears_the_history() {
        let projektname = name("unbekannt");
        let alt = projekt(2);
        let mut mit_note = alt.clone();
        mit_note.patterns[0].notes.pop();
        assert!(matches!(
            record(&projektname, None, &alt, &mit_note, "r1"),
            Recorded::Gemerkt(_)
        ));

        let mut fremd = mit_note.clone();
        fremd.name = "Anders".into();
        let grund = difference(&mit_note, &fremd).expect_err("ein Name ist keine Operation");
        assert!(grund.contains("name"), "der Grund nennt das Feld: {grund}");
        let Recorded::Unbekannt { verworfen, grund } =
            record(&projektname, None, &mit_note, &fremd, "r2")
        else {
            panic!("ein neuer Name ist unbekannt");
        };
        assert_eq!(verworfen, 1);
        assert!(grund.contains("name"), "{grund}");
        assert_eq!(stats(&projektname, None).undo_groups, 0);

        // Kontrolle: Mixer und ein zusaetzliches Muster sind bekannt.
        let mut mixer = mit_note.clone();
        mixer.mixer.crossfader = 0.5;
        assert!(
            difference(&mit_note, &mixer).is_ok(),
            "der Mixer ist ein Kopfwert"
        );
        let mut plus = mit_note.clone();
        plus.patterns.push(Pattern {
            id: ObjectId("test:muster2".into()),
            ..mit_note.patterns[0].clone()
        });
        assert!(
            difference(&mit_note, &plus).is_ok(),
            "ein Muster ist ein Objekt"
        );
        vergiss(&projektname);
    }

    /// Dieselbe Datei zweimal geschrieben, ohne dass sich eine Note bewegt:
    /// Das ist bekannt, aber kein Schritt.
    #[test]
    fn identical_write_is_known_but_not_a_step() {
        let projektname = name("nichts");
        let alt = projekt(2);
        let stand = record(&projektname, None, &alt, &alt.clone(), "r1");
        assert!(matches!(stand, Recorded::Nichts(_)), "{stand:?}");
        assert_eq!(stats(&projektname, None).undo_groups, 0);
        vergiss(&projektname);
    }

    /// Die Historie misst Operationen, nicht Projekte: Ein grosses Projekt
    /// und eine kleine Geste ergeben einen kleinen Eintrag.
    #[test]
    fn history_budget_measures_diffs_instead_of_project_snapshots() {
        let projektname = name("budget");
        let mut alt = projekt(1);
        // Ein Projekt, das deutlich schwerer wiegt als die Geste darin.
        for i in 0..200 {
            alt.sources.push(crate::projekt::Source {
                id: ObjectId(format!("test:quelle:{i}")),
                name: format!("Quelle {i} mit einem langen Namen fuer das Gewicht"),
                location: format!("C:/musik/sehr/tiefer/pfad/nummer/{i}/datei.wav"),
                previous_locations: Vec::new(),
                format: None,
                fingerprint: None,
                beatgrid: None,
                origin: crate::projekt::SourceOrigin::Imported,
            });
        }
        alt.validate().expect("gueltig");
        let mut neu = alt.clone();
        neu.patterns[0].notes[0].velocity = 64;

        let Recorded::Gemerkt(stand) = record(&projektname, None, &alt, &neu, "r1") else {
            panic!("bekannt");
        };
        let projekt_bytes = serde_json::to_vec(&alt).expect("darstellbar").len();
        assert!(
            stand.used_bytes * 10 < projekt_bytes,
            "Eintrag {} Bytes gegen Projekt {} Bytes",
            stand.used_bytes,
            projekt_bytes
        );
        vergiss(&projektname);
    }

    /// Ein fremder Stand bei der Engine wird abgesagt, nicht ueberschrieben.
    #[test]
    fn stale_revision_is_machine_readable() {
        let projektname = name("veraltet");
        let alt = projekt(2);
        let mut neu = alt.clone();
        neu.patterns[0].notes.pop();
        assert!(matches!(
            record(&projektname, None, &alt, &neu, "r1"),
            Recorded::Gemerkt(_)
        ));
        let fehler = plan(&projektname, None, Direction::Undo, "fremd", &neu).expect_err("Absage");
        assert_eq!(fehler.code, EditErrorCode::RevisionConflict);
        assert_eq!(fehler.expected_revision.as_deref(), Some("r1"));
        assert_eq!(fehler.current_revision.as_deref(), Some("fremd"));
        // Kontrolle: mit der richtigen Revision geht derselbe Griff durch.
        assert!(plan(&projektname, None, Direction::Undo, "r1", &neu).is_ok());
        vergiss(&projektname);
    }

    /// Ohne Eintrag gibt es keinen Plan — und das sagt der Dienst so.
    #[test]
    fn empty_history_is_reported() {
        let projektname = name("leer");
        let fehler =
            plan(&projektname, None, Direction::Undo, "r1", &projekt(1)).expect_err("Absage");
        assert_eq!(fehler.code, EditErrorCode::HistoryEmpty);
        assert_eq!(stats(&projektname, None).undo_groups, 0);
    }

    /// Zwei Sitzungen, zwei Stapel — und eine Datei.
    #[test]
    fn history_is_kept_per_project_and_session() {
        let projektname = name("sitzungen");
        let alt = projekt(3);
        let mut eins = alt.clone();
        eins.patterns[0].notes.pop();
        assert!(matches!(
            record(&projektname, Some(1), &alt, &eins, "r1"),
            Recorded::Gemerkt(_)
        ));
        let mut zwei = eins.clone();
        zwei.patterns[0].notes[0].pitch = 72;
        assert!(matches!(
            record(&projektname, Some(2), &eins, &zwei, "r2"),
            Recorded::Gemerkt(_)
        ));
        assert_eq!(stats(&projektname, Some(1)).undo_groups, 1);
        assert_eq!(stats(&projektname, Some(2)).undo_groups, 1);
        // Die Revision gilt fuer beide: Die Datei ist dieselbe — Sitzung 1 weiss von
        // Sitzung 2s Schreiben und bekommt keinen Revisionskonflikt. Und Sitzung 2 hat
        // eine andere Note geaendert: Der Schritt nimmt nur seine zurueck und laesst
        // ihre stehen.
        let rueck = plan(&projektname, Some(1), Direction::Undo, "r2", &zwei)
            .expect("eine andere Note stoert nicht");
        let mut zurueck = zwei.clone();
        apply(&mut zurueck, &rueck.operations).expect("anwendbar");
        assert_eq!(zurueck.patterns[0].notes.len(), 3);
        assert_eq!(zurueck.patterns[0].notes[0].pitch, 72);
        assert_eq!(vergiss(&projektname), 2);
    }

    /// Strg+Z im neuen Fenster nimmt beide zurück, auch nach dem dritten Neuladen. Kontrolle: Eine Sitzung, die nicht
    /// dieses Fenster ist, findet nichts.
    #[test]
    fn nach_dem_neuladen_nimmt_das_fenster_beide_schritte_zurueck() {
        let projektname = name("neuladen");
        let kennung = "probe-neuladen";
        let sitzungen = [770_001, 770_002, 770_003, 770_004];
        assert!(!verbinde(kennung, sitzungen[0]), "zum ersten Mal da");
        let alt = projekt(3);
        let mut eins = alt.clone();
        eins.patterns[0].notes[0].pitch = 72;
        assert!(matches!(
            record(&projektname, Some(sitzungen[0]), &alt, &eins, "r1"),
            Recorded::Gemerkt(_)
        ));
        for neu in &sitzungen[1..] {
            assert!(verbinde(kennung, *neu), "dasselbe Fenster");
        }
        let jetzt = Some(sitzungen[3]);
        assert_eq!(stats(&projektname, jetzt).undo_groups, 1);

        let mut zwei = eins.clone();
        zwei.patterns[0].notes[1].pitch = 74;
        let Recorded::Gemerkt(stand) = record(&projektname, Some(sitzungen[0]), &eins, &zwei, "r2")
        else {
            panic!("das späte Schreiben ist ein Schritt");
        };
        assert_eq!(stand.undo_groups, 2, "im Fach des Fensters, nicht daneben");
        assert_eq!(schluessel_der_sitzung(sitzungen[0]), 0);
        assert_eq!(heutige_sitzung(sitzungen[0]), sitzungen[3]);
        assert_eq!(
            plan(&projektname, Some(770_099), Direction::Undo, "r2", &zwei)
                .expect_err("ein fremdes Fenster")
                .code,
            EditErrorCode::HistoryEmpty
        );

        let mut stand = zwei.clone();
        for (vorher, nachher) in [("r2", "r3"), ("r3", "r4")] {
            let schritt = plan(&projektname, jetzt, Direction::Undo, vorher, &stand).unwrap();
            apply(&mut stand, &schritt.operations).unwrap();
            committed(&projektname, jetzt, Direction::Undo, nachher);
        }
        assert!(wertgleich(&stand, &alt), "beide Griffe sind zurück");
        assert_eq!(verfalle(kennung, sitzungen[0]), None, "längst wieder da");
        assert_eq!(verfalle(kennung, sitzungen[3]), Some(2));
        assert_eq!(stats(&projektname, jetzt), HistoryStats::leer());
    }

    /// Ein Schnittprojekt mit zwei Audioclips auf zwei Spuren.
    fn schnittprojekt(name: &str) -> Project {
        crate::projekt::migration::migrate(
            &serde_json::json!({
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

    #[test]
    fn gruppieren_ist_ein_undo_schritt() {
        let projektname = name("gruppe");
        let alt = schnittprojekt("probe-undo");
        let mut neu = alt.clone();
        let clips: Vec<ObjectId> = neu.clips.iter().map(|clip| clip.id.clone()).collect();
        strukturieren(
            &mut neu,
            &Strukturwunsch::Gruppieren {
                clips,
                name: "Teil".into(),
            },
        )
        .expect("gruppieren");
        assert_eq!(neu.arrangements.len(), 2, "ein Unterarrangement kam dazu");

        let Recorded::Gemerkt(stand) = record(&projektname, Some(3), &alt, &neu, "r1") else {
            panic!("die Strukturaenderung ist bekannt");
        };
        assert_eq!(stand.undo_groups, 1);
        assert!(stand.used_bytes > 0 && stand.used_bytes < stand.budget_bytes);

        let zurueck = plan(&projektname, Some(3), Direction::Undo, "r1", &neu).expect("Plan");
        let mut zurueck_projekt = neu.clone();
        apply(&mut zurueck_projekt, &zurueck.operations).expect("anwendbar");
        zurueck_projekt.edit_revision = alt.edit_revision;
        assert!(
            wertgleich(&zurueck_projekt, &alt),
            "rueckgaengig ergibt wieder das flache Projekt"
        );
        zurueck_projekt.validate().expect("und es ist gueltig");
        committed(&projektname, Some(3), Direction::Undo, "r0");

        let vor = plan(
            &projektname,
            Some(3),
            Direction::Redo,
            "r0",
            &zurueck_projekt,
        )
        .expect("Plan");
        let mut vor_projekt = zurueck_projekt.clone();
        apply(&mut vor_projekt, &vor.operations).expect("anwendbar");
        assert!(
            wertgleich(&vor_projekt, &neu),
            "wiederholen legt sie wieder an"
        );
        vor_projekt.validate().expect("und das ist gueltig");
        vergiss(&projektname);
    }

    /// Verknuepft und eigenstaendig verhalten sich verschieden — genau so,
    /// wie die beiden Taten heissen.
    #[test]
    fn verknuepft_teilt_den_inhalt_die_kopie_nicht() {
        let mut projekt = schnittprojekt("varianten");
        let clips: Vec<ObjectId> = projekt.clips.iter().map(|clip| clip.id.clone()).collect();
        strukturieren(
            &mut projekt,
            &Strukturwunsch::Gruppieren {
                clips,
                name: "Teil".into(),
            },
        )
        .expect("gruppieren");
        let gruppe = projekt
            .clips
            .iter()
            .find(|clip| {
                matches!(
                    clip.content,
                    crate::projekt::ClipContent::Arrangement { .. }
                )
            })
            .map(|clip| clip.id.clone())
            .expect("Gruppenclip");
        let innere_clips = |p: &Project, arrangement: &ObjectId| -> usize {
            p.clips
                .iter()
                .filter(|clip| &clip.arrangement_id == arrangement)
                .count()
        };

        let mut verknuepft = projekt.clone();
        strukturieren(
            &mut verknuepft,
            &Strukturwunsch::Verknuepfen {
                clip: gruppe.clone(),
                start: crate::projekt::MusicalTime::ticks(3840 * 4),
            },
        )
        .expect("verknuepfen");
        assert_eq!(
            verknuepft.arrangements.len(),
            2,
            "verknuepft legt kein zweites Arrangement an"
        );

        let mut kopiert = projekt;
        strukturieren(
            &mut kopiert,
            &Strukturwunsch::Kopieren {
                clip: gruppe,
                start: crate::projekt::MusicalTime::ticks(3840 * 4),
            },
        )
        .expect("kopieren");
        assert_eq!(kopiert.arrangements.len(), 3, "die Kopie ist eigenstaendig");
        let kopie = kopiert
            .arrangements
            .iter()
            .find(|a| a.name.ends_with("(Kopie)"))
            .map(|a| a.id.clone())
            .expect("Kopie");
        assert_eq!(innere_clips(&kopiert, &kopie), 2, "mit eigenem Inhalt");
    }

    /// Eine Automationsspur auf dem ersten Deck, mit zwei Punkten.
    fn mit_automation(p: &mut Project) -> ObjectId {
        let lane = ObjectId("test:auto:fader".into());
        let ziel = p.decks[0].id.clone();
        p.automation.push(crate::projekt::AutomationLane {
            id: lane.clone(),
            target_id: ziel,
            effect_id: None,
            rhythmus: None,
            parameter: "kanalFader".into(),
            enabled: true,
            mode: crate::projekt::AutomationMode::Touch,
            points: vec![
                AutomationPoint {
                    id: ObjectId("test:auto:p0".into()),
                    at: MusicalTime::ZERO,
                    value: 0.0,
                    curve: "linear".into(),
                },
                AutomationPoint {
                    id: ObjectId("test:auto:p1".into()),
                    at: MusicalTime::ticks(3840),
                    value: 1.0,
                    curve: "linear".into(),
                },
            ],
        });
        p.validate().expect("Projekt mit Automation ist gueltig");
        lane
    }

    /// Eine Automationsfahrt ist ein Rueckgaengig-Schritt.
    #[test]
    fn automationspunkte_sind_ein_rueckgaengig_schritt() {
        let projektname = name("automation");
        let mut alt = projekt(1);
        let lane = mit_automation(&mut alt);

        // Die Fahrt: aus zwei Punkten werden drei, der erste wandert.
        let mut neu = alt.clone();
        let punkte = &mut neu.automation[0].points;
        punkte[0].value = 0.25;
        punkte.insert(
            1,
            AutomationPoint {
                id: ObjectId("test:auto:p-neu".into()),
                at: MusicalTime::ticks(1920),
                value: 0.9,
                curve: "exponentiell".into(),
            },
        );
        neu.edit_revision += 1;
        neu.validate().expect("gueltig");

        let Recorded::Gemerkt(stand) = record(&projektname, None, &alt, &neu, "r1") else {
            panic!("der Dienst muss diese Aenderung kennen");
        };
        assert_eq!(stand.undo_groups, 1);
        assert_eq!(
            stand.undo_label.as_deref(),
            Some("Automationspunkt gesetzt, Automationspunkt verschoben")
        );

        let rueckweg = plan(&projektname, None, Direction::Undo, "r1", &neu).expect("Plan");
        let mut zurueck = neu.clone();
        apply(&mut zurueck, &rueckweg.operations).expect("anwendbar");
        assert_eq!(zurueck.automation[0].points, alt.automation[0].points);

        // Und wieder vor.
        committed(&projektname, None, Direction::Undo, "r2");
        let hinweg = plan(&projektname, None, Direction::Redo, "r2", &zurueck).expect("Plan");
        let mut vor = zurueck.clone();
        apply(&mut vor, &hinweg.operations).expect("anwendbar");
        assert_eq!(vor.automation[0].points, neu.automation[0].points);

        let mut ohne = alt.clone();
        ohne.automation.clear();
        let fehler = apply(
            &mut ohne,
            &[EditOperation::Automation {
                lane: lane.clone(),
                points: Vec::new(),
            }],
        )
        .expect_err("Absage");
        assert_eq!(fehler.code, EditErrorCode::MissingObject);
        assert!(fehler.message.contains(&lane.0));
        vergiss(&projektname);
    }

    /// Der Aufzeichnungsmodus einer Spur ist ein Rueckgaengig-Schritt.
    #[test]
    fn automationsmodus_ist_ein_rueckgaengig_schritt() {
        let projektname = name("automation-modus");
        let mut alt = projekt(1);
        let _lane = mit_automation(&mut alt);
        let vorher = alt.automation[0].mode;
        assert_eq!(vorher, crate::projekt::AutomationMode::Touch);

        let mut neu = alt.clone();
        neu.automation[0].mode = crate::projekt::AutomationMode::Write;
        neu.edit_revision += 1;
        neu.validate().expect("gueltig");

        let Recorded::Gemerkt(stand) = record(&projektname, None, &alt, &neu, "r1") else {
            panic!("der Dienst muss einen Moduswechsel kennen");
        };
        assert_eq!(stand.undo_groups, 1);
        assert_eq!(
            stand.undo_label.as_deref(),
            Some("Automationsmodus geändert")
        );

        let rueckweg = plan(&projektname, None, Direction::Undo, "r1", &neu).expect("Plan");
        let mut zurueck = neu.clone();
        apply(&mut zurueck, &rueckweg.operations).expect("anwendbar");
        assert_eq!(zurueck.automation[0].mode, vorher);
        // Kontrolle: die Punkte hat der Schritt nicht angefasst.
        assert_eq!(zurueck.automation[0].points, alt.automation[0].points);
        vergiss(&projektname);
    }

    /// Eine neue Spur ist ein Schritt wie jeder andere — und zurueck ist
    /// sie wieder weg.
    ///
    /// Eine ganze Automationsspur ist ein Objekt wie ein Clip.
    #[test]
    fn eine_neue_automationsspur_ist_ein_schritt_und_zurueck_ist_sie_weg() {
        let projektname = name("automation-neu");
        let alt = projekt(1);
        let mut neu = alt.clone();
        mit_automation(&mut neu);
        let Recorded::Gemerkt(stand) = record(&projektname, None, &alt, &neu, "r1") else {
            panic!("eine neue Spur ist bekannt");
        };
        assert_eq!(stand.undo_groups, 1);
        assert_eq!(
            stand.undo_label.as_deref(),
            Some("2 Automationspunkte gesetzt")
        );
        assert_eq!(stand.undo_steps[0].kind, "automation");

        let rueckweg = plan(&projektname, None, Direction::Undo, "r1", &neu).expect("Plan");
        let mut zurueck = neu.clone();
        apply(&mut zurueck, &rueckweg.operations).expect("anwendbar");
        assert!(zurueck.automation.is_empty(), "die Spur ist wieder weg");
        assert!(wertgleich(&zurueck, &alt));

        committed(&projektname, None, Direction::Undo, "r2");
        let hinweg = plan(&projektname, None, Direction::Redo, "r2", &zurueck).expect("Plan");
        let mut vor = zurueck.clone();
        apply(&mut vor, &hinweg.operations).expect("anwendbar");
        assert!(wertgleich(&vor, &neu), "und mit Wiederholen wieder da");
        vergiss(&projektname);
    }

    #[test]
    fn missing_pattern_is_named() {
        let mut p = projekt(1);
        let fehler = apply(
            &mut p,
            &[EditOperation::Noten {
                pattern: ObjectId("test:weg".into()),
                notes: Vec::new(),
            }],
        )
        .expect_err("Absage");
        assert_eq!(fehler.code, EditErrorCode::MissingObject);
        assert!(fehler.message.contains("test:weg"));
    }

    /// Dasselbe Projekt mit einem zweiten Muster — fuer die Faelle, in
    /// denen zwei Sitzungen an verschiedenen Objekten arbeiten.
    fn zwei_muster(noten: usize) -> Project {
        let mut p = projekt(noten);
        let mut zweites = p.patterns[0].clone();
        zweites.id = ObjectId("test:muster2".into());
        zweites.name = "Zweites".into();
        for note in &mut zweites.notes {
            note.id = ObjectId(format!("{}:z", note.id.0));
        }
        p.patterns.push(zweites);
        p
    }

    /// Das Tempo, der Master und der Mixer sind Operationen, keine Gruende,
    /// die Historie abzuraeumen — und sie gehen zurueck wie jede andere.
    #[test]
    fn kopfwerte_sind_operationen_und_gehen_zurueck() {
        let projektname = name("kopfwerte");
        let alt = projekt(2);
        let mut neu = alt.clone();
        neu.tempo.0[0].bpm = 133.0;
        neu.master.channel.gain_db = -4.5;
        neu.mixer.crossfader = 0.25;
        neu.edit_revision += 1;

        let Recorded::Gemerkt(stand) = record(&projektname, None, &alt, &neu, "r1") else {
            panic!("Tempo, Master und Mixer sind bekannt");
        };
        assert_eq!(stand.undo_groups, 1);
        let marke = stand.undo_label.clone().expect("eine Marke");
        for wort in ["Tempo", "Master", "Mixer"] {
            assert!(marke.contains(wort), "{wort} fehlt in der Marke: {marke}");
        }
        // In der Reihenfolge der Kopfwerte des Dokuments (`FELDER`), richtig verbunden und gebeugt.
        assert_eq!(marke, "Tempo, Mixer und Master geändert");
        assert_eq!(stand.undo_steps[0].kind, "projekt");

        let rueck = plan(&projektname, None, Direction::Undo, "r1", &neu).expect("Plan");
        let mut zurueck = neu.clone();
        apply(&mut zurueck, &rueck.operations).expect("anwendbar");
        assert!(
            wertgleich(&zurueck, &alt),
            "alle drei Werte sind wie vorher"
        );
        assert_eq!(zurueck.tempo.0[0].bpm, alt.tempo.0[0].bpm);
        vergiss(&projektname);
    }

    /// Das Herkunftsprotokoll und die laufende Nummer zaehlen nicht: Ein
    /// Schreiben, das nur sie bewegt, ist kein Schritt — eines, das eine
    /// Note bewegt, ist genau einer.
    #[test]
    fn das_herkunftsprotokoll_zaehlt_nicht() {
        let projektname = name("herkunft");
        let alt = projekt(2);
        let mut nur_protokoll = alt.clone();
        nur_protokoll.legacy.push(crate::projekt::LegacyDocument {
            kind: "schnitt-v2-merge".into(),
            identity: "test".into(),
            content: serde_json::json!({ "v": 2 }),
            notices: Vec::new(),
        });
        nur_protokoll.edit_revision += 1;
        assert!(wertgleich(&alt, &nur_protokoll));
        let stand = record(&projektname, None, &alt, &nur_protokoll, "r1");
        assert!(matches!(stand, Recorded::Nichts(_)), "{stand:?}");

        // Kontrolle: Mit einer bewegten Note ist es ein Schritt — das Protokoll bleibt draussen.
        let mut mit_note = nur_protokoll.clone();
        mit_note.patterns[0].notes.pop();
        let Recorded::Gemerkt(stand) = record(&projektname, None, &alt, &mit_note, "r2") else {
            panic!("die Note ist bekannt");
        };
        assert_eq!(stand.undo_groups, 1);
        vergiss(&projektname);
    }

    /// `JSON.stringify` schreibt aus der `1.0`, die die Engine in eine Parameterliste legte, eine
    /// `1`; `serde_json` unterscheidet beide (`Float(1.0)` und `PosInt(1)`).
    #[test]
    fn eine_andere_darstellung_derselben_zahl_ist_kein_unterschied() {
        let projektname = name("zahlendarstellung");
        let mut alt = projekt(2);
        alt.tracks[0]
            .channel
            .legacy_parameters
            .insert("farbe".into(), serde_json::json!(1.0));
        let mut ueber_die_oberflaeche = alt.clone();
        ueber_die_oberflaeche.tracks[0]
            .channel
            .legacy_parameters
            .insert("farbe".into(), serde_json::json!(1));
        // Die Kontrolle der Kontrolle: Ohne die Regel waeren beide Staende verschieden.
        assert_ne!(
            alt, ueber_die_oberflaeche,
            "serde_json unterscheidet 1.0 und 1 — sonst beweist dieser Test nichts"
        );
        assert!(wertgleich(&alt, &ueber_die_oberflaeche));
        let stand = record(&projektname, None, &alt, &ueber_die_oberflaeche, "r1");
        assert!(
            matches!(stand, Recorded::Nichts(_)),
            "die Darstellung einer Zahl ist kein Schritt: {stand:?}"
        );

        // Kontrolle: Ein echter Unterschied (eine andere Zahl) ist ein Schritt.
        let mut anders = ueber_die_oberflaeche.clone();
        anders.tracks[0]
            .channel
            .legacy_parameters
            .insert("farbe".into(), serde_json::json!(2));
        let Recorded::Gemerkt(stand) = record(&projektname, None, &alt, &anders, "r2") else {
            panic!("1 gegen 2 ist ein Unterschied");
        };
        assert_eq!(stand.undo_groups, 1);

        // Und die Vorbedingung des Zurueknehmens nimmt die Darstellung nicht als fremde Aenderung:
        // Der Schritt hinterliess die `2`, und eine `2.0` ist dieselbe Zahl.
        let mut neu_geschrieben = anders.clone();
        neu_geschrieben.tracks[0]
            .channel
            .legacy_parameters
            .insert("farbe".into(), serde_json::json!(2.0));
        plan(&projektname, None, Direction::Undo, "r2", &neu_geschrieben)
            .expect("2 und 2.0 sind dieselbe Zahl: kein Konflikt");
        vergiss(&projektname);
    }

    /// Die erste Note eines Projekts legt eine Spur und ein Muster an — und
    /// das ist ein Schritt, nicht der Anlass, alles Gemerkte zu verlieren.
    #[test]
    fn ein_neues_muster_mit_spur_ist_ein_schritt() {
        let projektname = name("erstes-muster");
        let leer = Project::with_id(ObjectId("test".into()), "Test".into());
        let mit_muster = projekt(2);
        let Recorded::Gemerkt(stand) = record(&projektname, None, &leer, &mit_muster, "r1") else {
            panic!("Spur und Muster sind Objekte");
        };
        assert_eq!(stand.undo_steps[0].kind, "noten");
        // Spur, Muster und Sequenzer sind die Folge der ersten Note, nicht die Handlung (marke.rs).
        let marke = stand.undo_label.unwrap();
        assert_eq!(marke, "2 Noten gesetzt");

        let rueck = plan(&projektname, None, Direction::Undo, "r1", &mit_muster).expect("Plan");
        let mut zurueck = mit_muster.clone();
        apply(&mut zurueck, &rueck.operations).expect("anwendbar");
        assert!(zurueck.patterns.is_empty() && zurueck.tracks.is_empty());
        assert!(wertgleich(&zurueck, &leer));
        vergiss(&projektname);
    }

    /// Die Vorbedingung eines Schrittes: Hat eine andere Sitzung ein Objekt veraendert,
    /// das der Schritt nennt, gibt es einen Konflikt; hat sie ein anderes veraendert,
    /// geht der Schritt durch und laesst ihre Aenderung stehen.
    #[test]
    fn zuruecknehmen_prueft_die_objekte_des_schrittes() {
        let projektname = name("vorbedingung");
        let alt = zwei_muster(3);
        let mut eins = alt.clone();
        eins.patterns[0].notes.remove(0); // Sitzung 1: eine Note weg im ersten Muster
        assert!(matches!(
            record(&projektname, Some(1), &alt, &eins, "r1"),
            Recorded::Gemerkt(_)
        ));

        // Sitzung 2 arbeitet im zweiten Muster: unabhaengig.
        let mut zwei = eins.clone();
        zwei.patterns[1].notes[0].velocity = 55;
        assert!(matches!(
            record(&projektname, Some(2), &eins, &zwei, "r2"),
            Recorded::Gemerkt(_)
        ));
        let rueck = plan(&projektname, Some(1), Direction::Undo, "r2", &zwei)
            .expect("ein anderes Muster stoert nicht");
        let mut zurueck = zwei.clone();
        apply(&mut zurueck, &rueck.operations).expect("anwendbar");
        assert_eq!(zurueck.patterns[0].notes.len(), 3, "As Note ist wieder da");
        assert_eq!(
            zurueck.patterns[1].notes[0].velocity, 55,
            "Bs Aenderung bleibt"
        );

        // Und im selben Muster an einer anderen Note: Der Schritt nimmt nur seine zurueck.
        let mut drei = eins.clone();
        drei.patterns[0].notes[0].velocity = 77;
        let tafel_name = name("vorbedingung-b");
        assert!(matches!(
            record(&tafel_name, Some(1), &alt, &eins, "r1"),
            Recorded::Gemerkt(_)
        ));
        assert!(matches!(
            record(&tafel_name, Some(2), &eins, &drei, "r2"),
            Recorded::Gemerkt(_)
        ));
        let rueck = plan(&tafel_name, Some(1), Direction::Undo, "r2", &drei)
            .expect("eine andere Note im selben Muster stoert nicht");
        let mut zurueck = drei.clone();
        apply(&mut zurueck, &rueck.operations).expect("anwendbar");
        let anschlaege =
            |p: &Project| -> Vec<u8> { p.patterns[0].notes.iter().map(|n| n.velocity).collect() };
        assert_eq!(zurueck.patterns[0].notes.len(), 3, "As Note ist wieder da");
        assert_eq!(anschlaege(&zurueck)[1], 77, "Bs Aenderung bleibt");

        // Kontrolle: Sitzung 2 fasst dieselbe Note an - sie setzt die geloeschte wieder.
        let mut vier = drei.clone();
        let mut wieder = alt.patterns[0].notes[0].clone();
        wieder.velocity = 33;
        vier.patterns[0].notes.push(wieder);
        assert!(matches!(
            record(&tafel_name, Some(2), &drei, &vier, "r3"),
            Recorded::Gemerkt(_)
        ));
        let fehler = plan(&tafel_name, Some(1), Direction::Undo, "r3", &vier)
            .expect_err("dieselbe Note: ein Konflikt");
        assert_eq!(fehler.code, EditErrorCode::ObjectChanged);
        assert!(
            fehler
                .message
                .contains("die Noten des Musters „Piano-Roll“"),
            "die Absage nennt das Muster beim Namen, nicht bei der Kennung: {}",
            fehler.message
        );
        // Der Satz ist deutsch gesetzt: Umlaute, Anführungszeichen, ein Schlusspunkt, und die Marke
        // des Schrittes steht darin so, wie die Verlaufsliste sie zeigt.
        assert_eq!(
            fehler.message,
            "Der Schritt „Note gelöscht“ lässt sich nicht zurücknehmen – seither wurde verändert: \
             die Noten des Musters „Piano-Roll“. Der Schritt wird verworfen, nichts ist geschrieben."
        );
        // Die Absage hat nichts angefasst, und der Schritt ist noch da ...
        assert_eq!(stats(&tafel_name, Some(1)).undo_groups, 1);
        // ... bis ihn der Aufrufer verwirft — dann ist er weg, mit seiner Marke.
        let marke = verwerfe(&tafel_name, Some(1), Direction::Undo).expect("der oberste Schritt");
        assert_eq!(marke, "Note gelöscht");
        assert_eq!(stats(&tafel_name, Some(1)).undo_groups, 0);
        assert_eq!(verwerfe(&tafel_name, Some(1), Direction::Undo), None);
        vergiss(&projektname);
        vergiss(&tafel_name);
    }

    /// Wiederholen prueft dasselbe in die andere Richtung: Hat jemand das
    /// Objekt nach dem Zuruecknehmen veraendert, gibt es keinen Weg vor.
    #[test]
    fn wiederholen_prueft_die_objekte_des_schrittes() {
        let projektname = name("vorbedingung-vor");
        let alt = projekt(3);
        let mut neu = alt.clone();
        neu.patterns[0].notes.remove(0);
        assert!(matches!(
            record(&projektname, None, &alt, &neu, "r1"),
            Recorded::Gemerkt(_)
        ));
        let rueck = plan(&projektname, None, Direction::Undo, "r1", &neu).expect("Plan");
        let mut zurueck = neu.clone();
        apply(&mut zurueck, &rueck.operations).expect("anwendbar");
        committed(&projektname, None, Direction::Undo, "r2");

        let mut fremd = zurueck.clone();
        fremd.patterns[0].notes[0].pitch = 90;
        let fehler = plan(&projektname, None, Direction::Redo, "r2", &fremd)
            .expect_err("die Note ist nicht mehr, wie sie vor dem Schritt war");
        assert_eq!(fehler.code, EditErrorCode::ObjectChanged);
        // Kontrolle: Unveraendert geht es, und eine andere Note stoert nicht.
        assert!(plan(&projektname, None, Direction::Redo, "r2", &zurueck).is_ok());
        let mut daneben = zurueck.clone();
        daneben.patterns[0].notes[1].pitch = 90;
        assert!(plan(&projektname, None, Direction::Redo, "r2", &daneben).is_ok());
        vergiss(&projektname);
    }

    /// Der sichtbare Verlauf: aelteste zuerst, der naechste Schritt zum Wiederholen
    /// vorn — und gekuerzt auf die neuesten, waehrend die Tiefe ganz bleibt.
    #[test]
    fn der_verlauf_ist_chronologisch_und_gekuerzt() {
        let projektname = name("sichtbar");
        let mut stand = projekt(3);
        for runde in 0..(VERLAUF_LISTE_MAX + 5) {
            let mut naechster = stand.clone();
            naechster.patterns[0].notes[0].velocity = 20 + u8::try_from(runde % 100).unwrap();
            assert!(matches!(
                record(&projektname, None, &stand, &naechster, "r"),
                Recorded::Gemerkt(_)
            ));
            stand = naechster;
        }
        let s = stats(&projektname, None);
        assert_eq!(s.undo_groups, VERLAUF_LISTE_MAX + 5, "die Tiefe nennt alle");
        assert_eq!(
            s.undo_steps.len(),
            VERLAUF_LISTE_MAX,
            "die Liste nur die neuesten"
        );
        assert!(s.undo_steps.iter().all(|schritt| schritt.kind == "noten"));
        assert_eq!(s.redo_steps.len(), 0);

        // Zwei Schritte zurueck: Sie stehen in der Reihenfolge, in der sie wieder vorgefahren wuerden.
        let mut aktuell = stand.clone();
        for _ in 0..2 {
            let rueck = plan(&projektname, None, Direction::Undo, "r", &aktuell).expect("Plan");
            apply(&mut aktuell, &rueck.operations).expect("anwendbar");
            committed(&projektname, None, Direction::Undo, "r");
        }
        let s = stats(&projektname, None);
        assert_eq!(s.redo_groups, 2);
        assert_eq!(s.redo_steps.len(), 2);
        assert_eq!(
            s.undo_steps.len(),
            VERLAUF_LISTE_MAX,
            "die Liste bleibt gekuerzt"
        );
        vergiss(&projektname);
    }

    /// Wovon ein Schritt handelt — die Anzeige des Verlaufs stuetzt sich darauf.
    #[test]
    fn die_art_eines_schrittes() {
        let projektname = name("art");
        // Ein Schnitt: ein Clip wandert; nebenbei steht das Tempo anders.
        let alt = schnittprojekt("probe-art");
        let mut neu = alt.clone();
        neu.clips[0].start = MusicalTime::ticks(3840 * 3);
        neu.tempo.0[0].bpm = 99.0;
        let Recorded::Gemerkt(s) = record(&projektname, None, &alt, &neu, "r1") else {
            panic!("ein Clip und das Tempo sind bekannt");
        };
        assert_eq!(
            s.undo_steps[0].kind, "schnitt",
            "das Tempo zaehlt nicht mit, solange etwas anderes da ist"
        );
        let marke = s.undo_label.unwrap();
        assert_eq!(marke, "Clip verschoben, Tempo geändert");

        // Eine Note dazu: gemischt.
        let mut beides = neu.clone();
        beides.patterns.push(Pattern {
            id: ObjectId("test:muster3".into()),
            name: "Drittes".into(),
            owner_id: None,
            length: MusicalTime::ticks(3840),
            notes: Vec::new().into(),
            groove: crate::projekt::Groove::default(),
            automation_ids: Vec::new(),
            tempo_bpm: None,
        });
        beides.tracks.push(projekt(0).tracks.remove(0));
        let Recorded::Gemerkt(s) = record(&projektname, None, &neu, &beides, "r2") else {
            panic!("ein neues Muster ist bekannt");
        };
        assert_eq!(s.undo_steps[1].kind, "noten");
        // Ein neues Muster ohne Noten ist ein angelegtes Muster; die Spur dazu ist die Folge.
        assert_eq!(s.undo_label.as_deref(), Some("Muster angelegt"));
        vergiss(&projektname);
    }

    /// Die Absage nennt die Bahn beim Anzeigenamen — „Pegel von Spur 1“, „Kanalfader von
    /// Deck A“ —, nie den Parameter des Dokuments (`spurPegel`, `kanalFader`) und nie eine Kennung.
    #[test]
    fn der_konfliktsatz_nennt_die_bahn_beim_anzeigenamen() {
        for (parameter, erwartet) in [
            ("spurPegel", "Pegel von Spur 1"),
            ("kanalFader", "Kanalfader von Deck A"),
        ] {
            let projektname = name(&format!("bahnname-{parameter}"));
            let mut alt = projekt(1);
            alt.tracks[0].name = "Spur 1".into();
            let ziel = if parameter == "spurPegel" {
                alt.tracks[0].id.clone()
            } else {
                alt.decks[0].id.clone()
            };
            let punkt = |kennung: &str, tick: i64, wert: f64| AutomationPoint {
                id: ObjectId(kennung.into()),
                at: MusicalTime::ticks(tick),
                value: wert,
                curve: "linear".into(),
            };
            alt.automation.push(crate::projekt::AutomationLane {
                id: ObjectId("test:auto:bahn".into()),
                target_id: ziel,
                effect_id: None,
                rhythmus: None,
                parameter: parameter.into(),
                enabled: true,
                mode: crate::projekt::AutomationMode::Touch,
                points: vec![punkt("test:auto:p0", 0, 0.5)],
            });
            alt.validate().expect("gueltig");
            // Sitzung 1 setzt einen zweiten Punkt, Sitzung 2 verschiebt danach den ersten.
            let mut eins = alt.clone();
            eins.automation[0]
                .points
                .push(punkt("test:auto:p1", 960, 0.8));
            assert!(matches!(
                record(&projektname, Some(1), &alt, &eins, "r1"),
                Recorded::Gemerkt(_)
            ));
            let mut zwei = eins.clone();
            zwei.automation[0].points[0].value = 0.1;
            assert!(matches!(
                record(&projektname, Some(2), &eins, &zwei, "r2"),
                Recorded::Gemerkt(_)
            ));
            let fehler = plan(&projektname, Some(1), Direction::Undo, "r2", &zwei)
                .expect_err("dieselbe Bahn, ein anderer Punkt: ein Konflikt");
            assert_eq!(fehler.code, EditErrorCode::ObjectChanged);
            assert!(
                fehler
                    .message
                    .contains(&format!("die Punkte der Bahn „{erwartet}“")),
                "die Absage nennt die Bahn bei ihrem Anzeigenamen: {}",
                fehler.message
            );
            assert!(
                !fehler.message.contains(parameter) && !fehler.message.contains("test:"),
                "weder der Parameter des Dokuments noch eine Kennung steht im Satz: {}",
                fehler.message
            );
            vergiss(&projektname);
        }
    }

    /// Ein Kopfwert, den die Liste nicht kennt, wird abgewiesen, statt irgendetwas zu setzen.
    #[test]
    fn ein_unbekanntes_feld_wird_abgewiesen() {
        let mut p = projekt(1);
        let fehler = apply(
            &mut p,
            &[EditOperation::Feld {
                pfad: vec![Glied::Schluessel("name".into())],
                wert: Some(serde_json::json!("Anders")),
            }],
        )
        .expect_err("Name steht nicht in der Liste");
        assert_eq!(fehler.code, EditErrorCode::NotApplicable);
        assert_eq!(p.name, "Test", "und nichts wurde gesetzt");
        // Kontrolle: Ein Feld der Liste mit einem Wert, der nicht passt, sagt es ebenso.
        let vorher = p.clone();
        let fehler = apply(
            &mut p,
            &[EditOperation::Feld {
                pfad: vec![Glied::Schluessel("tempo".into())],
                wert: Some(serde_json::json!("kein Tempo")),
            }],
        )
        .expect_err("ein Text ist keine Tempokarte");
        assert_eq!(fehler.code, EditErrorCode::NotApplicable);
        assert_eq!(p, vorher, "und auch hier wurde nichts gesetzt");
    }

    /// Mit Titel steht der Satz der Tat in der Verlaufsliste; ohne Titel — und mit einem
    /// leeren — bleibt es die Marke aus der Operation.
    #[test]
    fn der_titel_einer_tat_ist_die_marke() {
        let projektname = name("titel");
        let alt = projekt(2);
        let mut neu = alt.clone();
        neu.patterns[0].notes.pop();

        // Ohne Titel: was die Operation getan hat.
        assert!(matches!(
            record(&projektname, None, &alt, &neu, "r1"),
            Recorded::Gemerkt(_)
        ));
        assert_eq!(
            stats(&projektname, None).undo_label.as_deref(),
            Some("Note gelöscht")
        );
        vergiss(&projektname);

        // Mit Titel: der Satz der Tat.
        assert!(matches!(
            record_mit_titel(
                &projektname,
                None,
                &alt,
                &neu,
                "r1",
                Some("2 Clips gruppiert")
            ),
            Recorded::Gemerkt(_)
        ));
        let stand = stats(&projektname, None);
        assert_eq!(stand.undo_label.as_deref(), Some("2 Clips gruppiert"));
        assert_eq!(stand.undo_steps[0].label, "2 Clips gruppiert");
        vergiss(&projektname);

        // Ein leerer Titel gilt als keiner (die Marke ist nie leer).
        for leer in ["", "   "] {
            assert!(matches!(
                record_mit_titel(&projektname, None, &alt, &neu, "r1", Some(leer)),
                Recorded::Gemerkt(_)
            ));
            assert_eq!(
                stats(&projektname, None).undo_label.as_deref(),
                Some("Note gelöscht"),
                "{leer:?}"
            );
            vergiss(&projektname);
        }
    }

    /// Der Trockenlauf rechnet wie `record` und fasst nichts an: Er sagt `gemerkt`, `nichts`,
    /// `unbekannt` und `zuGross`.
    #[test]
    fn vorab_sagt_wie_record_und_fasst_die_historie_nicht_an() {
        let projektname = name("vorab");
        let alt = projekt(3);
        let mut mit_note = alt.clone();
        mit_note.patterns[0].notes.pop();
        assert!(matches!(
            record(&projektname, None, &alt, &mit_note, "r1"),
            Recorded::Gemerkt(_)
        ));
        let davor = stats(&projektname, None);

        // gemerkt, mit der Marke; nichts verloren.
        let mut weniger = mit_note.clone();
        weniger.patterns[0].notes.pop();
        assert_eq!(
            vorab(&projektname, None, &mit_note, &weniger, None),
            Vorab::Gemerkt {
                marke: "Note gelöscht".into()
            }
        );
        // Mit Titel trägt die Vorhersage den Satz der Tat — wie danach die Historie.
        assert_eq!(
            vorab(&projektname, None, &mit_note, &weniger, Some("Quantisiert")),
            Vorab::Gemerkt {
                marke: "Quantisiert".into()
            }
        );
        // nichts.
        assert_eq!(
            vorab(&projektname, None, &mit_note, &mit_note.clone(), None),
            Vorab::Nichts
        );
        // unbekannt: der Name ist keine Operation.
        let mut fremd = mit_note.clone();
        fremd.name = "Anders".into();
        let Vorab::Unbekannt { grund, verloren } =
            vorab(&projektname, None, &mit_note, &fremd, None)
        else {
            panic!("ein neuer Name ist unbekannt");
        };
        assert!(grund.contains("name"), "{grund}");
        assert_eq!(verloren, 1);

        // Nichts davon hat die Historie berührt.
        assert_eq!(stats(&projektname, None), davor);

        // Kontrolle: Dieselbe Änderung wirklich geschrieben verwirft genau so viel.
        let Recorded::Unbekannt {
            verworfen,
            grund: danach,
        } = record(&projektname, None, &mit_note, &fremd, "r2")
        else {
            panic!("ein neuer Name ist unbekannt");
        };
        assert_eq!(verworfen, verloren, "die Ansage stimmte");
        assert_eq!(danach, grund, "und der Grund auch");
        vergiss(&projektname);
    }

    /// Ein Schritt, der allein über das Budget geht, ist `zuGross`.
    #[test]
    fn vorab_nennt_einen_zu_grossen_schritt() {
        let projektname = name("vorab-gross");
        // Ein Muster mit so vielen Noten, dass seine Operation (alle Noten, vor und zurück)
        // das Budget sprengt: Bei rund 200 Byte je Note und Richtung passen gut 40 000 hinein.
        const NOTEN: i64 = 60_000;
        let mut alt = projekt(1);
        let spur = alt.tracks[0].id.clone();
        alt.patterns[0].length = MusicalTime::ticks(240 * NOTEN);
        alt.patterns[0].notes = (0..NOTEN)
            .map(|i| Note {
                id: ObjectId(format!("test:note:g{i}")),
                track_id: spur.clone(),
                start: MusicalTime::ticks(240 * i),
                duration: MusicalTime::ticks(240),
                pitch: 60,
                velocity: 100,
                release_velocity: 0,
                mode: NoteMode::Gate,
                ratchet: 1,
                original_start: None,
                ratchet_shape: None,
                flam: None,
                chance: None,
                runde: None,
                silbe: None,
            })
            .collect();
        alt.validate().expect("das grosse Muster ist gültig");
        let mut neu = alt.clone();
        // Zu gross bleibt einer, der alle Noten ändert — jede steht dann in beiden Richtungen ganz da.
        for note in &mut neu.patterns[0].notes {
            note.velocity = 64;
        }

        assert_eq!(
            vorab(&projektname, None, &alt, &neu, None),
            Vorab::ZuGross { verloren: 0 }
        );
        assert!(matches!(
            record(&projektname, None, &alt, &neu, "r1"),
            Recorded::ZuGross(_)
        ));
        vergiss(&projektname);
    }
}
