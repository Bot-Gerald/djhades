//! Der Kreis: Takte der laufenden Folge, die rundlaufen, solange jemand an ihnen arbeitet.
//!
//! Er lebt nur im Planungsfaden. Plan, Projekt, Render und Einfrieren kennen ihn nicht, und für den Callback ist seine Naht ein
//! Schleifenpunkt: Der Planer läuft bis ans Ende der Stelle, stellt seinen Cursor an ihren Anfang und schickt am nächsten
//! Paketanfang den Reset ([`ResetReason::Kreis`]), dahinter alles, was am Anfang der Stelle schon läuft — Klang, Fahrten,
//! liegende Töne. Die Lage im Takt läuft dabei durch: Kein Takttor und kein Wobbel springt.

use std::collections::BTreeSet;

use super::super::compiler::IndexedEvent;
use super::super::ereignis::{CallbackData, CallbackEventKind, CallbackNoteMode, ResetReason};
use super::super::zeitindex::{FrameRange, MusicalRange, from_units, units};
use super::{
    BlockPlanner, PlanningError, TICKS_JE_TAKT, Taktgrenze, aufholen_an, liegende_toene, liegerest,
};
use crate::projekt::{MusicalTime, ObjectId, PPQ};

/// Kürzer als ein Schlag wäre es ein Ton und kein Kreis.
const KUERZESTER_KREIS: i64 = PPQ as i64;
/// Liegt die Stelle ab dem nächsten Schlag weniger als einen Takt voraus, läuft der Kopf in sie hinein; von weiter weg und von
/// dahinter springt er auf diesem Schlag.
const ANLAUF_TICKS: i64 = TICKS_JE_TAKT;
/// Notenenden und Aufholen zusammen am Anfang eines Umlaufs. Ein Paket fasst 256 Ereignisse; der Rest gehört dem, was an
/// der Stelle selbst beginnt. Reicht es nicht, setzen die ältesten liegenden Töne nicht ein.
const NAHT_EREIGNISSE: usize = 192;
/// So kurz wird ein Paket, dessen Ereignisse an der Naht nicht passen ([`BlockPlanner::entlaste`]).
const KUERZESTES_PAKET: u32 = 64;

/// Welche Takte kreisen und zum wievielten Mal, für den Statusbericht.
#[derive(Debug, Clone, Copy, PartialEq, Eq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Kreisstand {
    pub von_tick: i64,
    pub bis_tick: i64,
    /// Wie oft der Lauf schon vom Ende an den Anfang gesprungen ist; 0: Er kommt erst hin oder läuft zum ersten Mal durch.
    pub runde: u64,
}

#[derive(Debug)]
pub(super) struct Kreis {
    von: MusicalTime,
    bis: MusicalTime,
    range: FrameRange,
    runde: u64,
    ziel: MusicalTime,
    /// Der Plan ändert sich nicht, also genügt es, das einmal zu suchen.
    aufholen: Vec<IndexedEvent>,
}

impl Kreis {
    pub(super) fn ziel(&self) -> MusicalTime {
        self.ziel
    }

    /// Der Reset, den seine Sprünge schicken.
    fn grund(&self) -> ResetReason {
        let frames = u32::try_from(self.range.end - self.range.start).unwrap_or(u32::MAX);
        ResetReason::Kreis { frames }
    }

    /// Wohin der Lauf an `stelle` springt: vom Ende an den Anfang, von anderswo auf denselben Schlag im Takt. Ist der Kreis
    /// dafür zu kurz, zählt dieser Schlag in seinen Runden.
    fn einstieg(&self, stelle: MusicalTime) -> Result<MusicalTime, PlanningError> {
        if stelle == self.bis {
            return Ok(self.von);
        }
        let (von, bis) = (units(self.von), units(self.bis));
        let weg = units(stelle) - von;
        let im_takt = weg.rem_euclid(units(MusicalTime::ticks(TICKS_JE_TAKT)));
        from_units(if von + im_takt < bis {
            von + im_takt
        } else {
            von + weg.rem_euclid(bis - von)
        })
    }
}

/// Ein Sprung in den Kreis oder an seinen Anfang zurück.
pub(super) struct Sprung {
    ab: MusicalTime,
    ziel: MusicalTime,
    frame: u64,
    /// Vom Ende an den Anfang: Das ist eine Runde.
    herum: bool,
    aufholen: Vec<IndexedEvent>,
}

fn ist_ton(event: &IndexedEvent) -> bool {
    matches!(event.template.data, CallbackData::Note { .. })
}

impl BlockPlanner {
    /// Lässt die Takte zwischen zwei Ticks der Folge kreisen, oder mit `None` das Stück wieder weiterlaufen: von da, wo der
    /// Kopf steht. `Ok(false)`, wenn sich nichts ändert. Nur Steuerpfad.
    pub(crate) fn setze_kreis(
        &mut self,
        bereich: Option<(i64, i64)>,
    ) -> Result<bool, PlanningError> {
        let Some((von, bis)) = bereich else {
            return Ok(self.kreis.take().is_some());
        };
        if self
            .kreisstand()
            .is_some_and(|k| (k.von_tick, k.bis_tick) == (von, bis))
        {
            return Ok(false);
        }
        self.kreis = Some(self.kreis_zwischen(von, bis)?);
        Ok(true)
    }

    pub(crate) fn kreisstand(&self) -> Option<Kreisstand> {
        self.kreis.as_ref().map(|kreis| Kreisstand {
            von_tick: kreis.von.tick,
            bis_tick: kreis.bis.tick,
            runde: kreis.runde,
        })
    }

    fn kreis_zwischen(&self, von: i64, bis: i64) -> Result<Kreis, PlanningError> {
        let absage = |satz: &str| PlanningError::InvalidLoop(satz.into());
        let folge = self
            .timeline
            .default_loop
            .ok_or_else(|| absage("Hier läuft kein Muster, das kreisen könnte"))?;
        if bis.saturating_sub(von) < KUERZESTER_KREIS {
            return Err(absage("Ein Kreis ist mindestens einen Schlag lang"));
        }
        let (von, bis) = (MusicalTime::ticks(von), MusicalTime::ticks(bis));
        if von < folge.start || bis > folge.end {
            return Err(absage("Diese Takte laufen gerade nicht"));
        }
        let range = self
            .timeline
            .clock
            .frame_range(MusicalRange::new(von, bis)?)?;
        Ok(Kreis {
            von,
            bis,
            range,
            runde: 0,
            ziel: von,
            aufholen: self.aufholen_an_der_naht(range.start)?,
        })
    }

    /// Alles, was an `frame` schon läuft, für einen Sprung dorthin: Klang, Fahrten, liegende Töne.
    pub(super) fn aufholen_an_der_naht(
        &self,
        frame: u64,
    ) -> Result<Vec<IndexedEvent>, PlanningError> {
        let events = &self.timeline.events;
        let rest = liegerest(&self.timeline.clock, frame)?;
        let mut aufholen = aufholen_an(events, frame);
        aufholen.extend(liegende_toene(events, frame, rest, &BTreeSet::new()));
        for event in &mut aufholen {
            if event.template.kind == CallbackEventKind::TriggerOn
                && let CallbackData::Note { mode, .. } = &mut event.template.data
            {
                *mode = CallbackNoteMode::Naht;
            }
        }
        Ok(aufholen)
    }

    /// Der Kreis des Vorgängers in diesem Plan: dieselben Takte, solange dort dasselbe Muster an derselben Stelle steht und
    /// die Folge noch so weit reicht. Sonst fällt er, und der Lauf geht ohne ihn weiter.
    pub(super) fn kreis_nach_tausch(&self, alt: &BlockPlanner) -> Option<Kreis> {
        let bisher = alt.kreis.as_ref()?;
        let mut kreis = self.kreis_zwischen(bisher.von.tick, bisher.bis.tick).ok()?;
        if self.fenster_vor(kreis.range.start) != alt.fenster_vor(bisher.range.start) {
            return None;
        }
        kreis.runde = bisher.runde;
        kreis.ziel = bisher.ziel;
        Some(kreis)
    }

    /// Der ganze Tick an `frame`: Muster und Kreise beginnen auf einem, und die Rückrechnung aus Frames liegt weit unter einem
    /// halben daneben.
    pub(super) fn ganzer_tick(&self, frame: u64) -> Result<i64, PlanningError> {
        let zeit = self.timeline.clock.musical_at_frame(frame)?;
        Ok((zeit.quarters() * f64::from(PPQ)).round() as i64)
    }

    /// `None` ohne Kennungen.
    fn fenster_vor(&self, frame: u64) -> Option<(ObjectId, i64)> {
        let kennungen = self.kennungen.as_deref()?;
        let (muster, ab) = self
            .timeline
            .events
            .iter()
            .take_while(|event| event.frame <= frame)
            .filter_map(|event| match event.template.data {
                CallbackData::Pattern { pattern } => Some((pattern, event.frame)),
                _ => None,
            })
            .last()?;
        Some((
            kennungen.kennung(muster)?.clone(),
            self.ganzer_tick(ab).ok()?,
        ))
    }

    /// Wo der Lauf das nächste Mal springt; `None` ohne Kreis.
    ///
    /// Steht der Kopf in der Stelle oder kurz davor ([`ANLAUF_TICKS`]), läuft er durch bis an ihr Ende. Von weiter weg und von
    /// dahinter springt er auf dem nächsten Schlag; steht er schon auf ihm, sind es 0 Frames.
    pub(crate) fn naechster_sprung(&self) -> Result<Option<Taktgrenze>, PlanningError> {
        let Some(kreis) = self.kreis.as_ref() else {
            return Ok(None);
        };
        let hier = self.project_frame;
        let am_ende = Taktgrenze {
            frames: kreis.range.end.saturating_sub(hier),
            stelle: kreis.bis,
        };
        if (kreis.range.start..kreis.range.end).contains(&hier) {
            return Ok(Some(am_ende));
        }
        let schlag = self.rastergrenze(i64::from(PPQ))?;
        let anlauf = units(kreis.von) - units(schlag.stelle);
        if hier < kreis.range.start && anlauf < units(MusicalTime::ticks(ANLAUF_TICKS)) {
            return Ok(Some(am_ende));
        }
        Ok(Some(schlag))
    }

    /// Springt, wenn der Cursor schon auf der Stelle steht, an der er springen muss (0 Frames).
    pub(crate) fn springe_am_cursor(&mut self) -> Result<bool, PlanningError> {
        let Some(sprung) = self.naechster_sprung()?.filter(|s| s.frames == 0) else {
            return Ok(false);
        };
        if let Some(sprung) = self.sprung_an(sprung.stelle)? {
            self.springe(sprung, false);
        }
        Ok(true)
    }

    /// Der Sprung, den der Lauf an `stelle` macht, fertig gerechnet.
    pub(super) fn sprung_an(&self, stelle: MusicalTime) -> Result<Option<Sprung>, PlanningError> {
        let Some(kreis) = self.kreis.as_ref() else {
            return Ok(None);
        };
        let ziel = kreis.einstieg(stelle)?;
        let (frame, aufholen) = if ziel == kreis.von {
            (kreis.range.start, kreis.aufholen.clone())
        } else {
            let frame = self.timeline.frame_at(ziel)?;
            (frame, self.aufholen_an_der_naht(frame)?)
        };
        Ok(Some(Sprung {
            ab: stelle,
            herum: stelle == kreis.bis,
            ziel,
            frame,
            aufholen,
        }))
    }

    /// Der Cursor springt. Derselbe Schleifen-Reset wie am Ende eines Durchgangs, und jeder Umlauf ist einer: Noten mit
    /// Chance oder Runde würfeln neu. `umbruch`: Mit dem Ende der Folge steht er schon wieder an ihrem Anfang.
    pub(super) fn springe(&mut self, sprung: Sprung, umbruch: bool) {
        let anfang = self.anfang();
        let ab = if umbruch { anfang } else { sprung.ab };
        let mut grund = ResetReason::Loop;
        if let Some(kreis) = self.kreis.as_mut() {
            kreis.runde += u64::from(sprung.herum);
            kreis.ziel = sprung.ziel;
            // Kreist die ganze Folge, bleibt es ihr gewöhnlicher Umlauf.
            if !umbruch || sprung.ziel != anfang {
                grund = kreis.grund();
            }
        }
        self.project_frame = sprung.frame;
        // Der Schlag im Lauf bleibt, wo er ist: Was der Cursor zurückspringt, kommt auf die Basis.
        self.lauf_basis += ab.quarters() - sprung.ziel.quarters();
        // Fällt der Sprung auf das Ende der Folge, hat ihr Umlauf schon gezählt.
        if self.pending_reset.is_none() {
            self.durchlauf = self.durchlauf.wrapping_add(1);
            self.loop_iteration = self.loop_iteration.wrapping_add(1);
        }
        // Ein Start oder Sprung, der noch aussteht, beendet mehr als eine Naht.
        if self.pending_reset != Some(ResetReason::Seek) {
            self.pending_reset = Some(grund);
        }
        self.aufholen = sprung.aufholen;
        let toene = self.aufholen.iter().filter(|e| ist_ton(e)).count();
        let bahnen = self.aufholen.len() - toene;
        let platz = NAHT_EREIGNISSE.saturating_sub(self.active.len() + bahnen);
        let mut zu_viel = toene.saturating_sub(platz);
        self.aufholen.retain(|event| {
            let faellt = zu_viel > 0 && ist_ton(event);
            zu_viel -= usize::from(faellt);
            !faellt
        });
    }

    /// Ob am Cursor der Reset eines Kreissprungs aussteht.
    pub(super) fn steht_an_der_naht(&self) -> bool {
        matches!(self.pending_reset, Some(ResetReason::Kreis { .. }))
    }

    /// Womit ein Muster beginnt, das an der Naht dieses Laufs übernimmt; `None` ohne Kreis.
    pub(super) fn umkehrgrund(&self) -> Option<ResetReason> {
        self.kreis.as_ref().map(Kreis::grund)
    }

    /// Passt ein Paket nicht in seine Kapazität, wird es kürzer; reicht auch das kürzeste nicht, setzen die liegenden Töne
    /// nicht ein. `false`, wenn nichts mehr zu holen ist — und ohne Kreis: Dann bleibt der Fehler ein Fehler.
    pub(crate) fn entlaste(&mut self, laenge: &mut u32) -> bool {
        if self.kreis.is_none() {
            return false;
        }
        if *laenge > KUERZESTES_PAKET {
            *laenge = (*laenge / 2).max(KUERZESTES_PAKET);
            return true;
        }
        let vorher = self.aufholen.len();
        self.aufholen.retain(|event| !ist_ton(event));
        self.aufholen.len() < vorher
    }
}
