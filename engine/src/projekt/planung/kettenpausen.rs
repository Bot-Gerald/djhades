//! Pausen in der Kette: welche Spuren wo schweigen, und was das aus den Noten eines Durchgangs macht.
//!
//! Die eine Stelle für alle Wege durch die Kette. Der Live-Plan und der Datei-Export übersetzen einen Durchgang wie
//! immer und reichen seine Noten hier durch; darum können sie nicht auseinanderlaufen. Gerechnet wird in Subticks, ohne
//! Abtastrate. Ein Glied ohne Pausen kommt hier nie vorbei.

use super::PlanningError;
use super::compiler::{IdRegistry, TAKT_TICKS, UnframedEvent};
use super::ereignis::{CallbackEventKind, ObjectHandle};
use super::zeitindex::{from_units, min_time, units};
use crate::projekt::{ChainPause, MusicalTime, ObjectId, PPQ};
use std::collections::BTreeMap;

/// So viele Schläge hat eine Note höchstens (`validation.rs`: Wirbel bis vier, Flam bis drei). Die Neueinsätze zählen
/// ihre Unterkennung dahinter weiter.
const SCHLAEGE_JE_NOTE: i128 = 4;

/// Von (einschließlich) bis (ausschließlich), in Subticks.
type Strecke = (i128, i128);

/// Wo ein Durchgang auf der Zeitlinie liegt.
#[derive(Debug, Clone, Copy)]
pub(super) struct Durchgang {
    /// Anfang des Kettenglieds: Von dort zählen seine Pausen, über alle Wiederholungen hinweg.
    pub glied: MusicalTime,
    pub von: MusicalTime,
    pub bis: MusicalTime,
}

/// Die Pausen eines Kettenglieds, nach Spuren aufgelöst.
#[derive(Debug)]
pub(super) struct Gliedpausen {
    /// Je Spur ihre Pausen ab dem Gliedanfang, aufsteigend; was sich überlappt oder berührt, ist eine. Nach Handle
    /// geordnet.
    spuren: Vec<(ObjectHandle, Vec<Strecke>)>,
    /// Subticks einer Millisekunde: In Millisekunden liegen die Schläge eines Flams auseinander.
    je_ms: f64,
}

impl Gliedpausen {
    /// `None`, wenn hier nie eine Spur des Projekts schweigt.
    pub(super) fn neu(pausen: &[ChainPause], registry: &IdRegistry, bpm: f64) -> Option<Self> {
        let mut je_spur: BTreeMap<&ObjectId, Vec<Strecke>> = BTreeMap::new();
        for pause in pausen {
            for id in &pause.track_ids {
                je_spur
                    .entry(id)
                    .or_default()
                    .push((units(pause.from), units(pause.to)));
            }
        }
        // Eine Spur, die es nicht (mehr) gibt, hat auch keine Noten: überlesen, kein Fehler.
        let mut spuren: Vec<(ObjectHandle, Vec<Strecke>)> = je_spur
            .into_iter()
            .filter_map(|(id, strecken)| Some((registry.handle(id).ok()?, verschmolzen(strecken))))
            .collect();
        if spuren.is_empty() {
            return None;
        }
        spuren.sort_unstable_by_key(|(spur, _)| *spur);
        let viertel = units(MusicalTime::ticks(i64::from(PPQ))) as f64;
        Some(Self {
            spuren,
            je_ms: viertel * bpm / 60_000.0,
        })
    }

    /// Ob in diesen Durchgang eine Pause fällt. Sonst bleibt er, wie er ist.
    pub(super) fn trifft(&self, lage: Durchgang) -> bool {
        let glied = units(lage.glied);
        let (von, bis) = (units(lage.von) - glied, units(lage.bis) - glied);
        self.spuren
            .iter()
            .flat_map(|(_, strecken)| strecken)
            .any(|&(ab, zu)| ab < bis && zu > von)
    }

    /// Macht aus den Noten eines Durchgangs die hörbaren.
    ///
    /// `events[ab..]` sind die Ereignisse genau dieses Durchgangs. Seine Noten enden spätestens mit ihm, sind aber noch
    /// nicht am Ende des Plans gekappt: Das ist `decke`, und ob eine Note nach der Pause wieder einsetzt,
    /// entscheidet ihre ganze Länge und nicht, wo ein Render aufhört.
    pub(super) fn anwenden(
        &self,
        events: &mut Vec<UnframedEvent>,
        ab: usize,
        lage: Durchgang,
        decke: MusicalTime,
    ) -> Result<(), PlanningError> {
        let mut fenster = events.split_off(ab);
        let glied = units(lage.glied);
        let anfang = units(lage.von) - glied;
        let takt = units(MusicalTime::ticks(TAKT_TICKS));
        // Anschlag und Ende eines Schlags finden über ihre Kennung zueinander, nicht über ihren Platz.
        let mut noten: Vec<(ObjectHandle, u16, usize)> = fenster
            .iter()
            .enumerate()
            .filter(|(_, e)| ist_anschlag(e.template.kind) || ist_ende(e.template.kind))
            .map(|(platz, e)| {
                let id = e.template.identity;
                (id.event, id.sub_index, platz)
            })
            .collect();
        noten.sort_unstable();
        let mut weg = vec![false; fenster.len()];
        let mut neu: Vec<UnframedEvent> = Vec::new();
        for schlag in noten.chunk_by(|a, b| (a.0, a.1) == (b.0, b.1)) {
            let finde = |gesucht: fn(CallbackEventKind) -> bool| {
                schlag
                    .iter()
                    .map(|&(_, _, platz)| platz)
                    .find(|&platz| gesucht(fenster[platz].template.kind))
            };
            let (an, aus) = (finde(ist_anschlag), finde(ist_ende));
            let Some(an) = an else {
                continue;
            };
            let anschlag = fenster[an];
            let von = self.stelle(&anschlag) - glied;
            let bis = aus.map_or(von, |aus| self.stelle(&fenster[aus]) - glied);
            let stille = self.stille(anschlag.template.target);
            if !stille.iter().any(|pause| beruehrt(von, bis, pause)) {
                // Keine Pause trifft sie: gekappt wie jede andere Note (`append_note`).
                for platz in [Some(an), aus].into_iter().flatten() {
                    weg[platz] = anschlag.at >= decke;
                    let e = &mut fenster[platz];
                    e.at = min_time(e.at, decke);
                    e.ende = min_time(e.ende, decke);
                }
                continue;
            }
            for platz in [Some(an), aus].into_iter().flatten() {
                weg[platz] = true;
            }
            let einmal = anschlag.template.kind == CallbackEventKind::TriggerOn;
            let mut nummer: i128 = 0;
            for (a, b) in hoerbare_stuecke(von, bis, stille, einmal, takt) {
                let start = from_units(glied + a)?;
                let ende = min_time(from_units(glied + b)?, decke);
                if start >= decke {
                    break;
                }
                if a == von {
                    weg[an] = false;
                    if let Some(aus) = aus {
                        weg[aus] = false;
                        setze_auf(&mut fenster[aus], ende);
                    }
                    continue;
                }
                let Some(aus) = aus else {
                    break;
                };
                // Der Neueinsatz braucht eine eigene Kennung, sonst fände das Ende der ersten Hälfte die zweite. Der
                // Takt zählt mit, damit sie beim Weitermalen dieselbe bleibt: Eine Pause weiter vorn verschöbe eine
                // blosse Zählung, und die klingende Fläche risse beim Plantausch ab.
                nummer = (nummer + 1).max(1 + (a - anfang) / takt);
                let unter = i128::from(anschlag.template.identity.sub_index);
                let Ok(unter) = u16::try_from(unter + SCHLAEGE_JE_NOTE * nummer) else {
                    break;
                };
                for (vorlage, at) in [(an, start), (aus, ende)] {
                    let mut e = fenster[vorlage];
                    setze_auf(&mut e, at);
                    e.template.identity.sub_index = unter;
                    neu.push(e);
                }
            }
        }
        let mut weg = weg.into_iter();
        fenster.retain(|_| !weg.next().unwrap_or(false));
        events.append(&mut fenster);
        events.append(&mut neu);
        Ok(())
    }

    /// Wann ein Ereignis geschieht. Die Schläge eines Flams stehen alle auf der Note und klingen Millisekunden
    /// auseinander; jeder zählt nach seiner eigenen Zeit.
    fn stelle(&self, e: &UnframedEvent) -> i128 {
        let at = units(e.at);
        e.flam.map_or(at, |flam| {
            at + flam.subticks(units(e.ende) - at, self.je_ms)
        })
    }

    fn stille(&self, spur: ObjectHandle) -> &[Strecke] {
        self.spuren
            .binary_search_by_key(&spur, |(spur, _)| *spur)
            .map_or(&[], |platz| self.spuren[platz].1.as_slice())
    }
}

fn ist_anschlag(kind: CallbackEventKind) -> bool {
    matches!(
        kind,
        CallbackEventKind::NoteOn | CallbackEventKind::TriggerOn
    )
}

fn ist_ende(kind: CallbackEventKind) -> bool {
    matches!(
        kind,
        CallbackEventKind::NoteOff | CallbackEventKind::TriggerOff
    )
}

/// Legt ein Ereignis auf eine feste Stelle.
fn setze_auf(e: &mut UnframedEvent, at: MusicalTime) {
    e.at = at;
    e.ende = at;
    e.flam = None;
}

/// Aufsteigend und überschneidungsfrei; Pausen, die aneinanderstoßen, werden eine.
fn verschmolzen(mut strecken: Vec<Strecke>) -> Vec<Strecke> {
    strecken.sort_unstable();
    let mut ganz: Vec<Strecke> = Vec::with_capacity(strecken.len());
    for (ab, zu) in strecken {
        match ganz.last_mut() {
            Some(letzte) if ab <= letzte.1 => letzte.1 = letzte.1.max(zu),
            _ => ganz.push((ab, zu)),
        }
    }
    ganz
}

/// Auch eine Note ohne Länge liegt irgendwo: Sie zählt als ihr Anschlag.
fn beruehrt(von: i128, bis: i128, &(ab, zu): &Strecke) -> bool {
    ab < bis.max(von + 1) && zu > von
}

/// Was von einer Note zwischen `von` und `bis` hörbar bleibt. Ein Stück, das bei `von` beginnt, ist ihr eigener
/// Anschlag; jedes andere ist ein Neueinsatz am Ende einer Pause.
///
/// Setzt sie in einer Pause ein, fällt sie weg; beginnt sie davor, endet sie am Anfang der Pause.
fn hoerbare_stuecke(
    von: i128,
    bis: i128,
    stille: &[Strecke],
    einmal: bool,
    takt: i128,
) -> Vec<Strecke> {
    // Unter einem Tick ist nichts mehr zu hören, und Anschlag und Ende könnten auf denselben Frame fallen: Dort steht das
    // Ende vor dem Anschlag, und der Ton hinge.
    let kleinstes = units(MusicalTime::ticks(1));
    let mut stuecke = Vec::new();
    let mut offen = Some(von);
    for &(ab, zu) in stille.iter().filter(|pause| beruehrt(von, bis, pause)) {
        if let Some(anfang) = offen
            && ab - anfang >= kleinstes
        {
            stuecke.push((anfang, ab));
            if einmal {
                return stuecke;
            }
        }
        offen = (bis - zu >= takt).then_some(zu);
    }
    if let Some(anfang) = offen {
        stuecke.push((anfang, bis));
    }
    stuecke
}

#[cfg(test)]
#[path = "kettenpausen_tests.rs"]
mod tests;
