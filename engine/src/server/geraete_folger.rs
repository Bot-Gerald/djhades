//! Der Folger: was nach einem Schreiben eines gebundenen Projekts geschieht.
//!
//! Er läuft nach jedem erfolgreichen Schreiben, gleich aus welcher Sitzung (Oberfläche, zweiter Tab, MCP),
//! gebündelt mit [`BUENDELN`] Nachlauf, und wendet Gerätewerte an.
//!
//! Hat sich an einer klingenden Gerätestimme ein Wert, der Pegel oder die Saat geändert (Tat `geraetWerte`,
//! `geraetPreset`, Zurück, Vor), geht ein `GeraetSatz` an die gebundene Zeitlinie, und `seqGeraetWerte` sagt es
//! allen Sitzungen. Trägt das Projekt einen Klang je Muster, geht statt der Sätze nur die Tafel mit `sofort`;
//! `seqGeraetWerte` nennt dann weiter den Grundklang.

use std::path::Path;
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Map, json};
use tokio::sync::broadcast;

use super::seq_klangladen::{Geraeteklang, besitzer, besitzerspuren, geraeteklang, saetze_aus};
use super::slices;
use super::spielwahl::{Dateiwahl, Spielwahl};
use crate::audio::Stimme;
use crate::commands::{SEQ_ADRESSEN, SeqBefehl, Seqadresse};
use crate::deck::DeckId;
use crate::projekt::geraete::material::{Aufnahme, aufnahme_der_spur, braucht_stimme};
use crate::projekt::{ObjectId, Project};
use crate::server::protocol::{ErrorCode, Event, Stimmwahl};
use crate::server::state::AppState;

/// Nachlauf nach einem Schreiben: Schreibt eine Oberfläche mehrere Taten kurz
/// hintereinander, plant die Engine einmal.
pub(in crate::server) const BUENDELN: Duration = Duration::from_millis(30);

/// Eine Spur, deren Gerät eine Aufnahme liest, und welche es zuletzt bekam.
#[derive(Debug, Clone, PartialEq)]
pub(in crate::server) struct Geraetematerial {
    pub(in crate::server) stimme: Stimme,
    pub(in crate::server) spur: ObjectId,
    pub(in crate::server) aufnahme: Option<Aufnahme>,
    /// Die wievielte Bestellung des Folgers sie brachte; 0: das Klangladen. Zwei gleiche Wünsche bleiben so zwei: Der
    /// Abbruch des ersten nimmt den zweiten nicht zurück.
    pub(in crate::server) bestellung: u64,
}

#[derive(Default)]
struct Bestand {
    /// Wie viele Aufnahmen der Folger bisher bestellt hat, an allen Adressen zusammen.
    bestellungen: u64,
    /// Je Adresse das Projekt, dem die Zeitlinie folgt.
    folgen: [Option<String>; SEQ_ADRESSEN],
    geladen: [Vec<Geraeteklang>; SEQ_ADRESSEN],
    /// Je Adresse die Aufnahmen der Geräte, die eine lesen.
    material: [Vec<Geraetematerial>; SEQ_ADRESSEN],
    /// Je Adresse das Projekt (Name, `editRevision`), aus dem der zuletzt
    /// erfolgreich geladene Klang stammt. Ein gescheitertes Klangladen ändert sie
    /// nicht.
    herkunft: [Option<(String, u64)>; SEQ_ADRESSEN],
    /// Je Adresse die Sätze desselben Klangladens über Spuren, die ohne ihre Datei schweigen. Sie gelten, bis wieder ein
    /// Klang geladen ist.
    stille: [Vec<String>; SEQ_ADRESSEN],
    busse: [Option<crate::projekt::seqmix::Busse>; SEQ_ADRESSEN],
    /// Je Adresse die Musterwahl, die ein Befehl genannt hat und die Datei des Projekts noch nicht trägt.
    ///
    /// Solange hier jemand auf seine Eins wartet, steht darin fest, was klingt: Die Datei nennt dann meist schon das
    /// wartende Muster.
    wahl: [Option<Wahlmerker>; SEQ_ADRESSEN],
    /// Je Adresse die Aufträge, die auf eine Taktgrenze warten. Es gilt höchstens der letzte.
    wartend: [Vec<Wartestand>; SEQ_ADRESSEN],
}

impl Bestand {
    /// Der Auftrag, der an dieser Adresse gerade wartet.
    fn wartender(&mut self, index: usize) -> Option<&mut Wartestand> {
        self.wartend
            .get_mut(index)?
            .last_mut()
            .filter(|w| !w.abgeloest)
    }
}

/// Ein Auftrag, der auf eine Taktgrenze wartet.
struct Wartestand {
    /// Die Nummer seines Auftrags; unter ihr kennt ihn auch der Planungsdienst.
    kennung: u64,
    projekt: String,
    /// Seine Wahl, solange die Datei sie nicht trägt: Ab der Grenze ist sie die offene Wahl der Adresse. `None`: Ab der
    /// Grenze gilt die Datei.
    wahl: Option<Wahlmerker>,
    /// Was er spielt, festgehalten bei der ersten Übersetzung.
    fest: Option<Spielwahl>,
    abgeloest: bool,
    unmoeglich: bool,
    /// `None`: Der Planungsdienst hat ihn noch nicht.
    danach: Option<Danach>,
}

/// Was gilt, sobald ein Wartender zu hören ist.
pub(in crate::server) struct Danach {
    /// Die Meldung seines Plans, wie sie ohne Warten hinausgegangen wäre.
    pub(in crate::server) ereignis: Event,
    /// Das übersetzte Modell für den Projektkontext.
    pub(in crate::server) quelle: Arc<Project>,
}

/// Eine Musterwahl, die noch nicht in der Datei steht.
struct Wahlmerker {
    projekt: String,
    wahl: Spielwahl,
    /// Bewegt sich die Datei danach, hat jemand nach dieser Wahl gewählt (die eigene Sicherung oder ein Agent),
    /// und die Datei gilt.
    datei: Option<Dateiwahl>,
}

pub(in crate::server) struct Folger {
    gestartet: AtomicBool,
    bestand: Mutex<Bestand>,
    ereignisse: broadcast::Sender<Event>,
}

impl Default for Folger {
    fn default() -> Self {
        Self {
            gestartet: AtomicBool::new(false),
            bestand: Mutex::default(),
            ereignisse: broadcast::channel(64).0,
        }
    }
}

impl Folger {
    fn bestand(&self) -> std::sync::MutexGuard<'_, Bestand> {
        self.bestand.lock().unwrap_or_else(|p| p.into_inner())
    }

    /// Die `seqGeraetWerte`-Ereignisse für eine Verbindung.
    pub(in crate::server) fn abonnieren(&self) -> broadcast::Receiver<Event> {
        self.ereignisse.subscribe()
    }

    /// Nach einer erfolgreichen Aktivierung: folgt die Adresse `projekt` oder nicht.
    pub(in crate::server) fn setze_folgen(&self, index: usize, projekt: Option<String>) {
        if let Some(platz) = self.bestand().folgen.get_mut(index) {
            *platz = projekt;
        }
    }

    pub(in crate::server) fn folgt(&self, index: usize) -> Option<String> {
        self.bestand().folgen.get(index).cloned().flatten()
    }

    /// Die Wahl des jüngsten Befehls an dieser Adresse. Ein Befehl ohne Wahl löscht sie: Er meint den
    /// Dateistand.
    pub(in crate::server) fn merke_wahl(
        &self,
        index: usize,
        projekt: &str,
        wahl: Option<Spielwahl>,
    ) {
        let mut bestand = self.bestand();
        // Wer sofort wirkt, löst ab, was noch auf seine Eins wartet.
        for w in bestand.wartend.get_mut(index).into_iter().flatten() {
            w.abgeloest = true;
        }
        if let Some(platz) = bestand.wahl.get_mut(index) {
            *platz = wahl.map(|wahl| Wahlmerker {
                projekt: projekt.to_string(),
                wahl,
                datei: None,
            });
        }
    }

    /// Ein Auftrag für die nächste Taktgrenze, beim Empfang. Er löst ab, wer hier schon wartet. `klingt` ist das
    /// Projekt und die Wahl, die gerade zu hören sind.
    pub(in crate::server) fn stelle_an(
        &self,
        index: usize,
        kennung: u64,
        projekt: &str,
        wahl: Option<Spielwahl>,
        klingt: (String, Option<Spielwahl>),
    ) {
        let mut bestand = self.bestand();
        let Bestand {
            wahl: offen,
            wartend,
            ..
        } = &mut *bestand;
        let (Some(platz), Some(liste)) = (offen.get_mut(index), wartend.get_mut(index)) else {
            return;
        };
        let (name, spielt) = klingt;
        if platz.as_ref().is_none_or(|m| m.projekt != name) {
            *platz = spielt.map(|wahl| Wahlmerker {
                projekt: name,
                wahl,
                datei: None,
            });
        }
        for w in liste.iter_mut() {
            w.abgeloest = true;
        }
        liste.push(Wartestand {
            kennung,
            projekt: projekt.to_string(),
            wahl: wahl.map(|wahl| Wahlmerker {
                projekt: projekt.to_string(),
                wahl,
                datei: None,
            }),
            fest: None,
            abgeloest: false,
            unmoeglich: false,
            danach: None,
        });
    }

    /// Wer an dieser Adresse wartet (seine Kennung) und ob der Planungsdienst ihn schon hat.
    pub(in crate::server) fn wartet(&self, index: usize) -> Option<(u64, bool)> {
        self.bestand()
            .wartender(index)
            .map(|w| (w.kennung, w.danach.is_some()))
    }

    /// Wer an dieser Adresse beim Planungsdienst auf seine Eins wartet: Kennung und Muster (`None`: eine Kette).
    pub(in crate::server) fn wartend(&self, index: usize) -> Option<(u64, Option<String>)> {
        let mut bestand = self.bestand();
        let w = bestand.wartender(index)?;
        match &w.danach.as_ref()?.ereignis {
            Event::SeqZeitlinie { muster, .. } => Some((w.kennung, muster.clone())),
            _ => None,
        }
    }

    pub(in crate::server) fn steht_noch_aus(&self, index: usize, kennung: u64) -> bool {
        self.bestand()
            .wartend
            .get(index)
            .is_some_and(|liste| liste.iter().any(|w| w.kennung == kennung))
    }

    /// Die Wahl eines wartenden Auftrags in sein geladenes Modell. Beim ersten Mal wird sie festgehalten, wie sie ist:
    /// Was danach in die Datei geschrieben wird, ändert seine Noten, nicht sein Muster. War seine Grenze schon zu hören,
    /// ist er der klingende, und es gilt [`Self::wahl_anwenden`].
    pub(in crate::server) fn wartewahl_anwenden(
        &self,
        index: usize,
        kennung: u64,
        name: &str,
        projekt: &mut Project,
        deck: Option<DeckId>,
    ) -> Result<(), String> {
        let mut bestand = self.bestand();
        let Some(w) = bestand
            .wartend
            .get_mut(index)
            .and_then(|liste| liste.iter_mut().find(|w| w.kennung == kennung))
        else {
            drop(bestand);
            return self.wahl_anwenden(index, name, projekt, deck);
        };
        if let Some(merker) = w.wahl.as_mut().filter(|m| m.datei.is_none()) {
            merker.datei = Dateiwahl::aus(projekt, deck);
        }
        let wahl = w
            .fest
            .as_ref()
            .or(w.wahl.as_ref().map(|merker| &merker.wahl));
        let ergebnis = wahl.map_or(Ok(()), |wahl| wahl.anwenden(projekt, deck));
        w.unmoeglich = ergebnis.is_err();
        if ergebnis.is_ok() && w.fest.is_none() {
            w.fest = Spielwahl::aus_modell(projekt, deck);
        }
        ergebnis
    }

    /// Der Planungsdienst hat ihn, oder er hat ihn mit neuem Inhalt.
    pub(in crate::server) fn merke_danach(
        &self,
        index: usize,
        kennung: u64,
        danach: Danach,
    ) -> Option<Danach> {
        let mut bestand = self.bestand();
        let platz = bestand
            .wartend
            .get_mut(index)
            .and_then(|liste| liste.iter_mut().find(|w| w.kennung == kennung));
        match platz {
            Some(w) => {
                w.danach = Some(danach);
                None
            }
            None => Some(danach),
        }
    }

    /// Dieser Auftrag wartet nicht.
    pub(in crate::server) fn wartet_nicht(&self, index: usize, kennung: u64, sofort: bool) {
        let mut bestand = self.bestand();
        let Bestand { wahl, wartend, .. } = &mut *bestand;
        let (Some(platz), Some(liste)) = (wahl.get_mut(index), wartend.get_mut(index)) else {
            return;
        };
        let Some(i) = liste.iter().position(|w| w.kennung == kennung) else {
            return;
        };
        let fort = liste.remove(i);
        if sofort && !fort.abgeloest {
            *platz = fort.wahl;
        }
    }

    /// Der Stopp: Hier wartet niemand mehr. Was gewartet hat, bleibt gewählt und klingt mit dem nächsten Start.
    pub(in crate::server) fn warten_beenden(&self, index: usize) {
        let mut bestand = self.bestand();
        let Some(w) = bestand.wartender(index) else {
            return;
        };
        w.abgeloest = true;
        let wahl = w.wahl.take();
        bestand.wahl[index] = wahl;
    }

    /// Der Planungsdienst ist diesen Auftrag los. `klingt`: Die Zeitlinie spielt noch. Zurück kommt, was ab der
    /// Grenze gilt.
    pub(in crate::server) fn warten_zu_ende(
        &self,
        index: usize,
        kennung: u64,
        gehoert: bool,
        klingt: bool,
    ) -> Option<(String, Danach)> {
        let mut bestand = self.bestand();
        let Bestand { wahl, wartend, .. } = &mut *bestand;
        let (platz, liste) = (wahl.get_mut(index)?, wartend.get_mut(index)?);
        let i = liste.iter().position(|w| w.kennung == kennung)?;
        let fort = liste.remove(i);
        let der_naechste_wartet = liste.last().is_some_and(|w| !w.abgeloest);
        if gehoert && der_naechste_wartet {
            // Er klingt, und schon wartet der Nächste: Bis zu dessen Eins steht fest, was er spielt.
            *platz = fort.fest.map(|wahl| Wahlmerker {
                projekt: fort.projekt.clone(),
                wahl,
                datei: None,
            });
        } else if !fort.abgeloest && (gehoert || !klingt) {
            // Ab hier gilt seine Wahl wie jede andere: offen, bis die Datei sie trägt.
            *platz = fort.wahl;
        }
        let danach = fort.danach.filter(|_| gehoert)?;
        Some((fort.projekt, danach))
    }

    fn wartender_ist_unmoeglich(&self, index: usize, kennung: u64) -> bool {
        self.bestand()
            .wartender(index)
            .is_some_and(|w| w.kennung == kennung && w.unmoeglich)
    }

    /// Eine Schreibung, die nur Werte änderte, rückt auch die Revision des Wartenden nach (wie
    /// `AppState::seq_revision_nachziehen` die des klingenden).
    fn wartende_revision_nachziehen(&self, index: usize, name: &str, schritte: &[(&str, &str)]) {
        let mut bestand = self.bestand();
        for w in bestand.wartend.get_mut(index).into_iter().flatten() {
            if w.projekt != name {
                continue;
            }
            if let Some(Danach {
                ereignis:
                    Event::SeqZeitlinie {
                        revision: Some(revision),
                        ..
                    },
                ..
            }) = &mut w.danach
            {
                for (vorher, nachher) in schritte {
                    if revision == vorher {
                        *revision = (*nachher).to_string();
                    }
                }
            }
        }
    }

    /// Der eine Weg der Wahl in ein geladenes Modell: Jede Übersetzung — der Befehl selbst, die Neuplanung
    /// nach einem Schreiben, `seqStart`, das Klangladen — geht hier durch und nimmt die jüngste Wahl. Ohne
    /// offene Wahl geschieht nichts; dann gilt der Dateistand.
    pub(in crate::server) fn wahl_anwenden(
        &self,
        index: usize,
        name: &str,
        projekt: &mut crate::projekt::Project,
        deck: Option<DeckId>,
    ) -> Result<(), String> {
        let wahl = {
            let mut bestand = self.bestand();
            let Some(merker) = bestand
                .wahl
                .get_mut(index)
                .and_then(|platz| platz.as_mut())
                .filter(|m| m.projekt == name)
            else {
                return Ok(());
            };
            if merker.datei.is_none() {
                merker.datei = Dateiwahl::aus(projekt, deck);
            }
            merker.wahl.clone()
        };
        wahl.anwenden(projekt, deck)
    }

    /// Nimmt genau diese Wahl zurück (gesichert oder abgesagt); eine jüngere bleibt. Eine jüngere vergleicht sich
    /// danach neu mit der Datei: Bewegt hat sie eben die ältere.
    ///
    /// Wartet hier jemand auf seine Eins, ist seine Wahl die jüngste, und nur sie ist gemeint.
    pub(in crate::server) fn vergiss_wahl(&self, index: usize, projekt: &str, wahl: &Spielwahl) {
        let mut bestand = self.bestand();
        let platz = if bestand.wartender(index).is_some() {
            bestand.wartender(index).map(|w| &mut w.wahl)
        } else {
            bestand.wahl.get_mut(index)
        };
        if let Some(platz) = platz
            && let Some(merker) = platz.as_mut().filter(|m| m.projekt == projekt)
        {
            if merker.wahl == *wahl {
                *platz = None;
            } else {
                merker.datei = None;
            }
        }
    }

    /// Nach einem Schreiben von `name`.
    ///
    /// Wartet an der Adresse jemand auf seine Eins, wird seine Wahl verglichen. Der klingende Plan bleibt bei dem, was er
    /// spielt; für ihn gilt die Datei erst ab der Grenze wieder.
    fn wahl_abgleichen(&self, name: &str, projekt: &crate::projekt::Project) {
        let mut bestand = self.bestand();
        let Bestand { wahl, wartend, .. } = &mut *bestand;
        for (index, (klingend, liste)) in wahl.iter_mut().zip(wartend).enumerate() {
            let platz = match liste.last_mut().filter(|w| !w.abgeloest) {
                Some(w) => &mut w.wahl,
                None => klingend,
            };
            let Some(merker) = platz.as_mut().filter(|m| m.projekt == name) else {
                continue;
            };
            let deck = deck_des_index(index);
            let jetzt = Dateiwahl::aus(projekt, deck);
            let bewegt = merker.datei.is_some() && merker.datei != jetzt;
            if bewegt || !merker.wahl.noch_offen(projekt, deck) {
                *platz = None;
            } else {
                merker.datei = jetzt;
            }
        }
    }

    /// Ob an irgendeiner Adresse eine Wahl für dieses Projekt offen ist.
    fn hat_wahl(&self, name: &str) -> bool {
        let bestand = self.bestand();
        let wartende = bestand.wartend.iter().flatten();
        bestand
            .wahl
            .iter()
            .flatten()
            .chain(wartende.filter_map(|w| w.wahl.as_ref()))
            .any(|m| m.projekt == name)
    }

    /// Die offene Wahl einer Adresse, für die Proben.
    #[cfg(test)]
    pub(in crate::server) fn offene_wahl(&self, index: usize) -> Option<Spielwahl> {
        self.bestand().wahl[index].as_ref().map(|m| m.wahl.clone())
    }

    /// Beim Klangladen: welche Gerätestimmen an der Adresse jetzt klingen.
    pub(in crate::server) fn merke_geladen(&self, index: usize, geladen: Vec<Geraeteklang>) {
        if let Some(platz) = self.bestand().geladen.get_mut(index) {
            *platz = geladen;
        }
    }

    /// Beim Klangladen: welche Aufnahme jedes Gerät an der Adresse jetzt liest.
    pub(in crate::server) fn merke_material(&self, index: usize, material: Vec<Geraetematerial>) {
        if let Some(platz) = self.bestand().material.get_mut(index) {
            *platz = material;
        }
    }

    pub(in crate::server) fn material(&self, index: usize) -> Vec<Geraetematerial> {
        self.bestand()
            .material
            .get(index)
            .cloned()
            .unwrap_or_default()
    }

    /// Bestellt eine Aufnahme und gibt dem Wunsch seine Nummer.
    fn bestelle_aufnahme(&self, index: usize, wunsch: &mut Geraetematerial) {
        let mut bestand = self.bestand();
        bestand.bestellungen += 1;
        wunsch.bestellung = bestand.bestellungen;
        let platz = bestand.material.get_mut(index).and_then(|l| {
            l.iter_mut()
                .find(|m| m.stimme == wunsch.stimme && m.spur == wunsch.spur)
        });
        if let Some(platz) = platz {
            platz.clone_from(wunsch);
        }
    }

    /// Ob diese Wahl noch die jüngste ist.
    fn wuenscht_noch(&self, index: usize, wunsch: &Geraetematerial) -> bool {
        self.bestand()
            .material
            .get(index)
            .is_some_and(|l| l.contains(wunsch))
    }

    /// Eine jüngere bleibt.
    fn vergiss_aufnahme(&self, index: usize, wunsch: &Geraetematerial) {
        let mut bestand = self.bestand();
        let platz = bestand
            .material
            .get_mut(index)
            .and_then(|l| l.iter_mut().find(|m| *m == wunsch));
        if let Some(platz) = platz {
            platz.aufnahme = None;
        }
    }

    /// Nach einem erfolgreichen Klangladen: aus welchem Projekt (Name, `editRevision`)
    /// der Klang der Adresse stammt.
    pub(in crate::server) fn merke_herkunft(&self, index: usize, herkunft: Option<(String, u64)>) {
        if let Some(platz) = self.bestand().herkunft.get_mut(index) {
            *platz = herkunft;
        }
    }

    pub(in crate::server) fn binde_abzug(&self, index: usize, projekt: &str, edit_revision: u64) {
        if let Some(platz) = self.bestand().herkunft.get_mut(index)
            && platz.is_none()
        {
            *platz = Some((projekt.to_string(), edit_revision));
        }
    }

    /// Aus welchem Projekt der Klang der Adresse stammt; `None` vor dem ersten
    /// erfolgreichen Klangladen dieses Laufs.
    pub(in crate::server) fn herkunft(&self, index: usize) -> Option<(String, u64)> {
        self.bestand().herkunft.get(index).cloned().flatten()
    }

    /// Nach einem erfolgreichen Klangladen.
    pub(in crate::server) fn merke_stille(&self, index: usize, saetze: Vec<String>) {
        if let Some(platz) = self.bestand().stille.get_mut(index) {
            *platz = saetze;
        }
    }

    /// Die Sätze über die stillen Spuren dieser Adresse, solange ihr Klang aus `projekt` stammt.
    pub(in crate::server) fn stille(&self, index: usize, projekt: &str) -> Vec<String> {
        let bestand = self.bestand();
        let stammt = bestand
            .herkunft
            .get(index)
            .and_then(Option::as_ref)
            .is_some_and(|(name, _)| name == projekt);
        match bestand.stille.get(index) {
            Some(saetze) if stammt => saetze.clone(),
            _ => Vec::new(),
        }
    }

    /// Der Satz des letzten Klangladens über die stille Spur `nr` (gezählt ab 1), gleich aus welchem Projekt.
    pub(in crate::server) fn stiller_satz(&self, index: usize, nr: usize) -> Option<String> {
        let kopf = format!("Spur {nr}: ");
        self.bestand()
            .stille
            .get(index)?
            .iter()
            .find(|s| s.starts_with(&kopf))
            .cloned()
    }

    /// Beim Klangladen: die Busse, die jetzt an der Adresse gelten.
    pub(in crate::server) fn merke_busse(
        &self,
        index: usize,
        busse: Option<crate::projekt::seqmix::Busse>,
    ) {
        if let Some(platz) = self.bestand().busse.get_mut(index) {
            *platz = busse;
        }
    }

    /// Die Busse einer Adresse aus dem letzten Klangladen; `None` vor dem ersten.
    pub(in crate::server) fn busse(&self, index: usize) -> Option<crate::projekt::seqmix::Busse> {
        self.bestand().busse.get(index).cloned().flatten()
    }

    pub(in crate::server) fn geladen(&self, index: usize) -> Vec<Geraeteklang> {
        self.bestand()
            .geladen
            .get(index)
            .cloned()
            .unwrap_or_default()
    }

    /// Startet den Wächter einmal je Zustand. Ohne Laufzeit (ein Test ohne tokio)
    /// geschieht nichts.
    pub(in crate::server) fn starte(&self, state: &Arc<AppState>) {
        let Ok(laufzeit) = tokio::runtime::Handle::try_current() else {
            return;
        };
        if self.gestartet.swap(true, Ordering::AcqRel) {
            return;
        }
        let schwach = Arc::downgrade(state);
        let mut signal = super::super::projekte::geschrieben_abonnieren();
        let mut stand = super::super::projekte::geschrieben_stand();
        laufzeit.spawn(async move {
            while signal.changed().await.is_ok() {
                tokio::time::sleep(BUENDELN).await;
                let Some(state) = schwach.upgrade() else {
                    break;
                };
                let (jetzt, neue) = super::super::projekte::geschrieben_seit(stand);
                stand = jetzt;
                // Ein Projekt, das in diesem Bündel nur Werte geschrieben bekam, plant nicht neu; seine Schritte
                // (von welcher Revision auf welche) rücken eine gebundene Zeitlinie nach.
                let nur_werte: Vec<Werteschritt> = neue
                    .iter()
                    .filter(|m| {
                        neue.iter()
                            .filter(|n| n.name == m.name)
                            .all(|n| n.nur_werte)
                    })
                    .map(|m| Werteschritt {
                        name: m.name.clone(),
                        vorher: m.vorher.clone(),
                        nachher: m.revision.clone(),
                        nur_wahl: m.nur_wahl,
                    })
                    .collect();
                // Eine gesicherte Musterwahl braucht kein Gedächtnis mehr; eine jüngere bleibt offen.
                for m in &neue {
                    if let Some((index, wahl)) = &m.wahl {
                        state.geraete_folger.vergiss_wahl(*index, &m.name, wahl);
                    }
                }
                let geschrieben: Vec<(String, Option<u32>)> =
                    neue.into_iter().map(|m| (m.name, m.sitzung)).collect();
                if !geschrieben.is_empty() {
                    let ordner = super::super::projekte::ordner();
                    nach_schreiben_mit(&state, &ordner, &geschrieben, &nur_werte).await;
                }
            }
        });
    }
}

/// Was an dieser Adresse gerade klingt: das Projekt und seine Wahl. `None`: Es spielt nichts. Ohne Wahl spielt ein
/// Arrangement; das fragt kein Muster.
pub(in crate::server) fn klingende_wahl(
    state: &AppState,
    index: usize,
) -> Option<(String, Option<Spielwahl>)> {
    let staende = state.seq_zeitlinien_abonnieren();
    let staende = staende.borrow();
    match staende.get(index)?.as_ref()? {
        Event::SeqZeitlinie {
            aktiv: true,
            spielend: true,
            projekt: Some(name),
            muster,
            quelle,
            ..
        } => {
            let sequenzer = matches!(*quelle, "globalSequencer" | "deckSequenzer");
            let wahl = Spielwahl::neu(muster.clone(), Some(muster.is_none()));
            Some((name.clone(), wahl.filter(|_| sequenzer)))
        }
        _ => None,
    }
}

/// Das Deck zum Platz einer Adresse (Gegenstück zu `Seqadresse::index`): 0 ist
/// der globale Sequenzer.
fn deck_des_index(index: usize) -> Option<DeckId> {
    index
        .checked_sub(1)
        .and_then(|i| u8::try_from(i).ok())
        .and_then(DeckId::neu)
}

/// Eine Schreibung, die nur Werte änderte: von welcher Revision (`vorher`, das geprüfte `erwartet` der Tat) auf
/// welche.
#[derive(Debug, Clone)]
pub(in crate::server) struct Werteschritt {
    pub(in crate::server) name: String,
    pub(in crate::server) vorher: Option<String>,
    pub(in crate::server) nachher: String,
    /// Die Schreibung änderte nur die Musterwahl: kein Gerätewert, kein neuer Plan.
    pub(in crate::server) nur_wahl: bool,
}

/// Was nach dem Schreiben der genannten Projekte (Name, schreibende Sitzung) an jeder
/// gebundenen Adresse geschieht. Zurück kommen die Ereignisse, die hinausgingen.
#[cfg_attr(not(test), allow(dead_code))]
pub(in crate::server) async fn nach_schreiben(
    state: &Arc<AppState>,
    ordner: &Path,
    geschrieben: &[(String, Option<u32>)],
) -> Vec<Event> {
    nach_schreiben_mit(state, ordner, geschrieben, &[]).await
}

/// Wie [`nach_schreiben`]; die Projekte in `nur_werte` bekamen nur Gerätewerte geschrieben (Taten `geraetWerte`,
/// `geraetPreset`).
///
/// Die Bindung rückt nach. Der Folger meldet die gebundene Zeitlinie mit der neuen Revision, gleichen Epochen und
/// gleichem Plan an alle Sitzungen — nur, wenn sie genau auf dem Stand vor der Tat spielte (sonst wäre die Revision
/// eine Behauptung über einen Plan, der nicht klingt).
pub(in crate::server) async fn nach_schreiben_mit(
    state: &Arc<AppState>,
    ordner: &Path,
    geschrieben: &[(String, Option<u32>)],
    nur_werte: &[Werteschritt],
) -> Vec<Event> {
    let staende: Vec<Option<Event>> = state.seq_zeitlinien_abonnieren().borrow().to_vec();
    let mut ereignisse = Vec::new();
    // Zuerst die offenen Musterwahlen: Die Neuplanung unten soll schon wissen, ob die Datei wieder gilt.
    for (name, _) in geschrieben {
        if !state.geraete_folger.hat_wahl(name) {
            continue;
        }
        let (o, n) = (ordner.to_path_buf(), name.clone());
        let projekt = tokio::task::spawn_blocking(move || {
            super::super::projekte::geschriebenes_projekt_in(&o, &n)
        })
        .await
        .ok()
        .flatten();
        if let Some(projekt) = projekt {
            state.geraete_folger.wahl_abgleichen(name, &projekt);
        }
    }
    // Eine reine Musterwahl fasst keinen Gerätewert an.
    let nur_die_wahl = |name: &str| {
        let mut schritte = nur_werte.iter().filter(|w| w.name == name).peekable();
        schritte.peek().is_some() && schritte.all(|w| w.nur_wahl)
    };
    for index in 0..SEQ_ADRESSEN {
        let gebunden = match staende.get(index) {
            Some(Some(Event::SeqZeitlinie {
                aktiv: true,
                projekt: Some(name),
                spielend,
                ..
            })) => Some((name.as_str(), *spielend)),
            _ => None,
        };
        let deck = deck_des_index(index);
        // Gerätewerte: an jeder Adresse, deren geladener Klang aus dem geschriebenen
        // Projekt stammt — gleich, ob die Zeitlinie spielt, steht oder angehalten ist.
        // Ohne Herkunft (vor dem ersten Klangladen dieses Laufs) gilt die gebundene
        // Zeitlinie.
        let herkunft = state.geraete_folger.herkunft(index).map(|(name, _)| name);
        let klangprojekt = herkunft.as_deref().or(gebunden.map(|(name, _)| name));
        if let Some(name) = klangprojekt
            && let Some((_, sitzung)) = geschrieben.iter().rev().find(|(n, _)| n == name)
            && !nur_die_wahl(name)
        {
            // Lesen und Rechnen nicht auf einem Kernfaden der Laufzeit.
            let (st, o, n, s) = (
                Arc::clone(state),
                ordner.to_path_buf(),
                name.to_string(),
                *sitzung,
            );
            let neu = tokio::task::spawn_blocking(move || {
                wende_busse_an(&st, &o, index, deck, &n);
                wende_geraete_an(&st, &o, index, deck, &n, s)
            })
            .await
            .unwrap_or_default();
            ereignisse.extend(neu);
            wende_material_an(state, ordner, index, deck, name).await;
        }
        let Some((name, spielend)) = gebunden else {
            continue;
        };
        if !geschrieben.iter().any(|(n, _)| n == name) {
            continue;
        }
        warte_auf_annahme(state, index).await;
        if nur_werte.iter().any(|w| w.name == name) {
            let schritte: Vec<(&str, &str)> = nur_werte
                .iter()
                .filter(|w| w.name == name)
                .filter_map(|w| Some((w.vorher.as_deref()?, w.nachher.as_str())))
                .collect();
            state
                .geraete_folger
                .wartende_revision_nachziehen(index, name, &schritte);
            ereignisse.extend(state.seq_revision_nachziehen(index, name, &schritte));
            continue;
        }
        if spielend && state.geraete_folger.folgt(index).as_deref() == Some(name) {
            ereignisse.extend(plane_neu(state, index, deck, name, 0, 0).await);
        }
    }
    ereignisse
}

/// Wie oft [`plane_neu`] neu ansetzt, wenn ihm eine Taktgrenze oder ein neuer Auftrag dazwischenkam.
const PLANUNGSANLAEUFE: usize = 4;

/// Plant eine spielende Adresse nahtlos neu und meldet es.
///
/// Wartet dort ein Muster auf seine Eins, sind es zwei Pläne: der klingende mit der Wahl, die er spielt, und der
/// wartende mit seiner. Beide tragen danach den Stand der Datei; keiner geht verloren, und keiner klingt vor der Zeit.
pub(super) async fn plane_neu(
    state: &Arc<AppState>,
    index: usize,
    deck: Option<DeckId>,
    name: &str,
    id: u32,
    sitzung: u32,
) -> Option<Event> {
    let mut gemeldet = None;
    for anlauf in 0..PLANUNGSANLAEUFE {
        warte_auf_annahme(state, index).await;
        let wartet = state.geraete_folger.wartet(index).map(|(k, _)| k);
        if anlauf > 0 && wartet.is_none() && gemeldet.is_some() {
            break;
        }
        // Zwischen dem Schreiben und hier kann jemand gestoppt oder ein anderes Projekt geholt haben.
        if klingende_wahl(state, index).is_none_or(|(spielt, _)| spielt != name) {
            break;
        }
        let auftrag = |einsatz| {
            super::reserviere_zeitlinienauftrag(state).map(|mut a| {
                a.spielen = Some(true);
                a.nahtlos = true;
                a.einsatz = einsatz;
                a
            })
        };
        let plane =
            |auftrag| super::aktiviere_zeitlinie(state, id, name.to_string(), deck, None, auftrag);
        let Some(wartet) = wartet else {
            let sofort = auftrag(super::Einsatz::Sofort);
            // Kam zwischen der Frage und der Nummer ein Druck, der wartet, trägt er die kleinere: Dieser Plan nähme ihn weg.
            if state.geraete_folger.wartet(index).is_some() {
                continue;
            }
            let a = plane(sofort).await;
            let ueberholt = verworfen(&a);
            gemeldet = Some(state.melde_seq_zeitlinie(a, sitzung, Some(name.to_string())));
            // Überholt hat ihn vielleicht einer, der jetzt wartet: Der hat dem klingenden nichts gebracht.
            if ueberholt && state.geraete_folger.wartet(index).is_some() {
                continue;
            }
            break;
        };
        let a = plane(auftrag(super::Einsatz::Klingend { wartet })).await;
        if verworfen(&a) {
            gemeldet = Some(a);
            continue;
        }
        // Eine Absage (sein Muster ist gelöscht) lässt den klingenden Plan stehen, wie er ist.
        gemeldet = state.melde_im_warten(a, sitzung, name, wartet).or(gemeldet);
        let auftrag = auftrag(super::Einsatz::Wartend { wartet });
        let nummer = auftrag.as_ref().ok().map(|a| a.audio);
        let b = plane(auftrag).await;
        match &b {
            Event::SeqZeitlinie { wartet: true, .. } => {}
            Event::SeqZeitlinie { .. } => {
                gemeldet = Some(state.melde_seq_zeitlinie(b, sitzung, Some(name.to_string())));
            }
            _ if verworfen(&b) => continue,
            _ => {
                if state.geraete_folger.wartender_ist_unmoeglich(index, wartet)
                    && let Some(nummer) = nummer
                    && let Some(audio) = state.audio().as_ref()
                {
                    audio.verwirf_wartende_ereignisplanung(super::ereignisadresse(deck), nummer);
                }
            }
        }
        break;
    }
    gemeldet
}

fn verworfen(ereignis: &Event) -> bool {
    matches!(
        ereignis,
        Event::Error {
            code: ErrorCode::Verworfen,
            ..
        }
    )
}

/// Wartet, bis der Planungsdienst den jüngsten Auftrag für eine Taktgrenze hat, höchstens fünf Sekunden. Solange er
/// übersetzt wird, gäbe es sonst nur den klingenden Plan, und ein Auftrag dahinter überholte ihn.
async fn warte_auf_annahme(state: &AppState, index: usize) {
    for _ in 0..500 {
        if !matches!(state.geraete_folger.wartet(index), Some((_, false))) {
            return;
        }
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}

/// Der Zustand wird nur schwach gehalten: Endet die Engine, fällt der Melder mit dem Planungsdienst.
pub(super) async fn begleite_wartenden(
    state: std::sync::Weak<AppState>,
    index: usize,
    kennung: u64,
    ende: tokio::sync::oneshot::Receiver<()>,
) {
    let gehoert = ende.await.is_ok();
    if let Some(state) = state.upgrade() {
        state.wartender_zu_ende(index, kennung, gehoert);
    }
}

/// Zieht die Busse einer Adresse nach: Sends, Pan, Breite, Zugpegel, Stumm und Solo, Rückwege, Pumpen und Summe des
/// eben geschriebenen Projekts, soweit sie sich vom zuletzt geladenen oder gesendeten Stand unterscheiden. Ohne
/// Klangladen gibt es keinen Stand, und ein Projekt, dessen Spuren den Platz gewechselt haben, gilt erst mit dem
/// nächsten Klangladen.
fn wende_busse_an(state: &AppState, ordner: &Path, index: usize, deck: Option<DeckId>, name: &str) {
    let Some(alt) = state.geraete_folger.busse(index) else {
        return;
    };
    let Some(projekt) = super::super::projekte::geschriebenes_projekt_in(ordner, name) else {
        return;
    };
    let projekt: &crate::projekt::Project = &projekt;
    let (Ok(seq), Ok(spuren)) = (besitzer(projekt, deck), besitzerspuren(projekt, deck)) else {
        return;
    };
    let ids: Vec<crate::projekt::ObjectId> = spuren.iter().map(|t| t.id.clone()).collect();
    let neu = match crate::projekt::seqmix::busse(projekt, seq, &ids, &spuren) {
        Ok(neu) => neu,
        Err(grund) => {
            tracing::warn!(name, "Mix nicht nachgezogen: {grund}");
            return;
        }
    };
    let Some(befehle) = neu.unterschied(&alt).filter(|b| !b.is_empty()) else {
        return;
    };
    let adresse = match deck {
        None => Seqadresse::Global,
        Some(d) => Seqadresse::Deck(d),
    };
    let gesendet = {
        let griff = state.audio();
        let Some(audio) = griff.as_ref() else {
            return;
        };
        audio.sende_alle(befehle.into_iter().map(|b| b.an(adresse)).collect())
    };
    if !gesendet {
        tracing::warn!(name, "Mix nicht nachgezogen: Befehlsring voll");
        return;
    }
    // Send A steht auch im Mischungsspiegel, aus dem das Studio seinen Klang sichert.
    state.spiegle_seq_mischung(adresse, |m| {
        for (ziel, send) in m.seq_stimme_send.iter_mut().zip(neu.sends_a()) {
            *ziel = send;
        }
    });
    state
        .geraete_folger
        .merke_busse(index, Some(neu.mit_effektpaar_von(&alt)));
}

/// Lädt nach, was sich an den Aufnahmen der Geräte geändert hat: eine neue Datei, ein anderes Fenster, gezogene
/// Grenzen. Angewendet wird nur auf eine Spur, die noch auf ihrer Stimme sitzt. Das Lesen läuft auf eigenen
/// Aufgaben, damit eine große Datei keinen Gerätewert aufhält; die Merkstelle lässt nur die jüngste Wahl gelten.
pub(super) async fn wende_material_an(
    state: &Arc<AppState>,
    ordner: &Path,
    index: usize,
    deck: Option<DeckId>,
    name: &str,
) {
    let geladen = state.geraete_folger.material(index);
    if geladen.is_empty() {
        return;
    }
    let (o, n) = (ordner.to_path_buf(), name.to_string());
    let gelesen = tokio::task::spawn_blocking(move || {
        let projekt = super::super::projekte::geschriebenes_projekt_in(&o, &n)?;
        let projekt: &crate::projekt::Project = &projekt;
        let spuren = besitzerspuren(projekt, deck).ok()?;
        let tafel = match deck {
            None => super::klang_tafel_live(projekt).ok().flatten(),
            Some(_) => None,
        };
        let liste: Vec<(Geraetematerial, bool, bool)> = geladen
            .into_iter()
            .filter_map(|alt| {
                let track = spuren
                    .get(alt.stimme.index())
                    .filter(|t| t.id == alt.spur)?;
                let aufnahme = aufnahme_der_spur(&projekt.sources, track);
                let neu = aufnahme != alt.aufnahme;
                let stimme = braucht_stimme(
                    track,
                    tafel.as_ref().map(|t| (t, alt.stimme)),
                    &projekt.automation,
                );
                Some((Geraetematerial { aufnahme, ..alt }, neu, stimme))
            })
            .collect();
        Some(liste)
    })
    .await;
    let Ok(Some(liste)) = gelesen else {
        return;
    };
    let adresse = match deck {
        None => Seqadresse::Global,
        Some(d) => Seqadresse::Deck(d),
    };
    for (mut wunsch, neu, stimme) in liste {
        if !neu {
            let tracks = state.seq(adresse).seq_clip_tracks();
            if stimme
                && let Some(track) = &tracks[wunsch.stimme.index()]
                && let Some(gut) = track.schnipselgut()
            {
                crate::audio::geraete::kokytos_gut::wuensche_stimme(gut);
            }
            continue;
        }
        let generation = state.seq(adresse).seq_clip_generation(wunsch.stimme);
        state.geraete_folger.bestelle_aufnahme(index, &mut wunsch);
        let state = Arc::clone(state);
        tokio::spawn(async move {
            match tausche_aufnahme(&state, adresse, &wunsch, stimme, generation).await {
                Ok(true) => {}
                Ok(false) => state.geraete_folger.vergiss_aufnahme(index, &wunsch),
                Err(grund) => {
                    tracing::warn!("Aufnahme nicht nachgeladen: {grund}");
                    state.geraete_folger.vergiss_aufnahme(index, &wunsch);
                }
            }
        });
    }
}

/// Lädt die Aufnahme und tauscht den Clip der Stimme; ohne Aufnahme nimmt sie den Clip heraus. Eine Datei, die sich nicht
/// lesen lässt, macht das Gerät still: Weiterspielen hieße, etwas anderes zu spielen, als im Projekt steht.
async fn tausche_aufnahme(
    state: &Arc<AppState>,
    adresse: Seqadresse,
    wunsch: &Geraetematerial,
    braucht_stimme: bool,
    generation: u64,
) -> Result<bool, String> {
    let stimme = wunsch.stimme;
    let ueberholt = || {
        state.seq(adresse).seq_clip_generation(stimme) != generation
            || !state.geraete_folger.wuenscht_noch(adresse.index(), wunsch)
    };
    let fehler = match &wunsch.aufnahme {
        None => None,
        Some(aufnahme) => {
            let vorbereitet = slices::bereite_aufnahme_vor(
                state,
                0,
                adresse,
                stimme,
                aufnahme,
                braucht_stimme,
                slices::Clipauftrag::nachladen(generation, wunsch.bestellung),
            )
            .await;
            match vorbereitet {
                _ if ueberholt() => return Ok(false),
                Ok(clip) => {
                    let e = slices::uebernehme_clip(state, 0, adresse, stimme, clip, generation);
                    return match e {
                        Event::Error { message, .. } => Err(message),
                        _ => Ok(true),
                    };
                }
                Err(e) if e.liegt_an_der_datei() => Some(e.satz().to_string()),
                Err(e) => return Err(e.satz().to_string()),
            }
        }
    };
    let gewechselt = state.in_audio_spiegel_folge(|| {
        if ueberholt() {
            return Ok(false);
        }
        let griff = state.audio();
        let gesendet = griff
            .as_ref()
            .is_some_and(|audio| audio.sende(SeqBefehl::Clip(stimme, None).an(adresse)));
        if !gesendet {
            return Err("Befehlspuffer voll oder keine Audio-Ausgabe".to_string());
        }
        state.seq(adresse).setze_seq_clip(stimme, None);
        Ok(true)
    })?;
    fehler.map_or(Ok(gewechselt), Err)
}

/// Wendet geänderte Gerätewerte an einer Adresse an: ein Satz je Gerät in den Ring,
/// ein `seqGeraetWerte` je geänderter Stimme an alle Sitzungen.
fn wende_geraete_an(
    state: &AppState,
    ordner: &Path,
    index: usize,
    deck: Option<DeckId>,
    name: &str,
    sitzung: Option<u32>,
) -> Vec<Event> {
    let geladen = state.geraete_folger.bestand().geladen[index].clone();
    if geladen.is_empty() {
        return Vec::new();
    }
    let Some(projekt) = super::super::projekte::geschriebenes_projekt_in(ordner, name) else {
        return Vec::new();
    };
    let projekt: &crate::projekt::Project = &projekt;
    let Ok(spuren) = besitzerspuren(projekt, deck) else {
        return Vec::new();
    };
    // Die erste Note einer Spur holt ihre Aufnahmen, die letzte gibt sie her.
    let bedarf = crate::projekt::geraete::bankbedarf::bankbedarf(projekt, &spuren, deck.is_none());
    crate::audio::klangbank::lade_fuer(index, &bedarf, true);
    crate::audio::klangbank::setze_bedarf(index, &bedarf);
    let geraete = crate::projekt::geraete::lesen(projekt).ok().flatten();
    // Klang je Muster: Die Tafel geht nach jedem Schreiben mit (`sofort`): Der klingende Platz gilt dann gleich mit
    // seinem neuen Satz, und ein geänderter Grundklang trifft ein Muster mit eigenem Klang nicht. Nur am globalen
    // Sequenzer, nur wenn jede geladene Gerätestimme noch auf ihrer Spur steht (sonst erst nach dem nächsten
    // Klangladen).
    let passt = geladen.iter().all(|alt| {
        spuren
            .get(alt.eintrag.stimme.index())
            .is_some_and(|t| t.id == alt.spur)
    });
    let tafel = if deck.is_none() && passt {
        match super::klang_tafel_live(projekt) {
            Ok(tafel) => tafel.map(|mut t| {
                t.sofort = true;
                t
            }),
            Err((_, grund)) => {
                tracing::warn!(name, "Klang je Muster nicht angewendet: {grund}");
                None
            }
        }
    } else {
        None
    };
    let mut neu = Vec::new();
    // Je Eintrag in `neu`: Hat sich die Saat geändert? Die fasst die Tafel nicht an.
    let mut saat_neu = Vec::new();
    for alt in &geladen {
        let stimme = alt.eintrag.stimme;
        let Some(track) = spuren.get(stimme.index()) else {
            continue;
        };
        if track.id != alt.spur {
            continue;
        }
        let Ok(Some(jetzt)) = geraeteklang(geraete.as_ref(), track, stimme) else {
            continue;
        };
        if jetzt.eintrag.art == alt.eintrag.art && jetzt != *alt {
            saat_neu.push(jetzt.eintrag.saat != alt.eintrag.saat);
            neu.push(jetzt);
        }
    }
    if neu.is_empty() && tafel.is_none() {
        return Vec::new();
    }
    let adresse = match deck {
        None => Seqadresse::Global,
        Some(d) => Seqadresse::Deck(d),
    };
    // Klang je Muster: Geht eine Tafel, tauscht sie allein den Klang — ihr Platz trägt für ein Muster ohne eigenen
    // Klang den neuen Grundklang.
    let saetze = saetze_aus(
        neu.iter()
            .zip(&saat_neu)
            .filter(|(_, saat)| tafel.is_none() || **saat)
            .map(|(k, _)| (k.geraet.as_deref(), k.eintrag)),
    );
    let gesendet = {
        let griff = state.audio();
        let Some(audio) = griff.as_ref() else {
            return Vec::new();
        };
        let mut befehle: Vec<_> = saetze
            .into_iter()
            .map(|satz| SeqBefehl::GeraetSatz(Box::new(satz)).an(adresse))
            .collect();
        // Hinter einem Satz für eine neue Saat: Ein Muster mit eigenem Klang behält ihn.
        befehle.extend(tafel.map(|t| SeqBefehl::KlangTafel(Some(Box::new(t))).an(adresse)));
        audio.sende_alle(befehle)
    };
    if !gesendet {
        tracing::warn!(name, "Gerätewerte nicht angewendet: Befehlsring voll");
        return Vec::new();
    }
    {
        let mut b = state.geraete_folger.bestand();
        for k in &neu {
            if let Some(alt) = b.geladen[index]
                .iter_mut()
                .find(|a| a.eintrag.stimme == k.eintrag.stimme)
            {
                *alt = k.clone();
            }
        }
    }
    // Der Pegel steht auch im Mischungsspiegel: Aus ihm sichert das Studio seinen
    // Klang, und ein Gerätewechsel stellt ihn daraus wieder her. Ohne diese Zeilen
    // schriebe der nächste Studio-Regler den alten Pegel zurück.
    state.spiegle_seq_mischung(adresse, |m| {
        for k in &neu {
            if let Some(db) = k.eintrag.pegel_db
                && let Some(ziel) = m.seq_stimme_gain_db.get_mut(k.eintrag.stimme.index())
            {
                *ziel = db.clamp(crate::audio::STIMME_MIN_DB, crate::audio::STIMME_MAX_DB);
            }
        }
    });
    let mut ereignisse = Vec::new();
    for k in neu {
        let mut werte = Map::new();
        for (p, wert) in crate::audio::geraete::tafel(k.eintrag.art)
            .iter()
            .zip(k.eintrag.werte)
        {
            werte.insert(p.kennung.into(), json!(wert));
        }
        let ereignis = Event::SeqGeraetWerte {
            seq_deck: deck,
            stimme: Stimmwahl::from(k.eintrag.stimme),
            werte,
            pegel_db: k.eintrag.pegel_db.unwrap_or(0.0),
            quelle: "projekt",
            gestellt_von: sitzung,
        };
        let _ = state.geraete_folger.ereignisse.send(ereignis.clone());
        ereignisse.push(ereignis);
    }
    ereignisse
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::commands::AudioBefehl;
    use crate::server::protocol::{Command, EreignisStatus};

    fn stand() -> EreignisStatus {
        EreignisStatus {
            stream_epoche: 1,
            geraeteframe: 0,
            plan_unterlaeufe: 0,
            spaete_ereignisse: 0,
            rueckgabe_parkierungen: 0,
            planungsfehler: 0,
            vorgefuellte_pakete: 3,
            dienst_beendet: false,
        }
    }

    /// Ein Sequenzerprojekt mit den vier festen Spuren und einem Charon dahinter.
    fn projekt_mit_charon(name: &str) -> (crate::projekt::Project, String) {
        let mut p = crate::projekt::migration::migrate(
            &json!({"bpm":120.0,"laeuft":false,"stimmen":4,"muster":[[true],[],[],[true]]}),
            name,
        )
        .unwrap();
        let e = crate::projekt::geraete::tat(
            &mut p,
            &json!({"tat":"geraetAnlegen","art":"acidbass","besitzer":"global"}),
            0x0000_0c4a,
        )
        .expect("Charon angelegt");
        let id = e.felder["geraet"]["id"].as_str().unwrap().to_string();
        (p, id)
    }

    fn saetze(ring: &mut rtrb::Consumer<AudioBefehl>) -> Vec<crate::audio::geraete::GeraeteSatz> {
        let mut aus = Vec::new();
        while let Ok(b) = ring.pop() {
            if let AudioBefehl::Seq(_, SeqBefehl::GeraetSatz(s)) = b {
                aus.push(*s);
            }
        }
        aus
    }

    fn resonanz(satz: &crate::audio::geraete::GeraeteSatz) -> f32 {
        let i = crate::audio::geraete::param_index(
            crate::audio::geraete::GeraeteStimme::AcidLadder,
            "filter.resonance",
        )
        .unwrap();
        satz.gueltige()[0].werte[usize::from(i)]
    }

    /// Sätze und Tafeln aus dem Ring.
    fn saetze_und_tafeln(
        ring: &mut rtrb::Consumer<AudioBefehl>,
    ) -> (
        Vec<crate::audio::geraete::GeraeteSatz>,
        Vec<crate::audio::geraete::KlangTafel>,
    ) {
        let (mut saetze, mut tafeln) = (Vec::new(), Vec::new());
        while let Ok(b) = ring.pop() {
            match b {
                AudioBefehl::Seq(_, SeqBefehl::GeraetSatz(s)) => saetze.push(*s),
                AudioBefehl::Seq(_, SeqBefehl::KlangTafel(Some(t))) => tafeln.push(*t),
                _ => {}
            }
        }
        (saetze, tafeln)
    }

    /// Die Resonanz des Charons im Platz `platz` einer Tafel.
    fn resonanz_im_platz(tafel: &crate::audio::geraete::KlangTafel, platz: u8) -> f32 {
        let art = crate::audio::geraete::GeraeteStimme::AcidLadder;
        let i = crate::audio::geraete::param_index(art, "filter.resonance").unwrap();
        tafel
            .platz(platz)
            .expect("der Platz")
            .gueltige()
            .iter()
            .find(|e| e.art == art)
            .expect("der Charon im Platz")
            .werte[usize::from(i)]
    }

    /// Eine geschriebene Note holt die Klangbank ihrer Spur, ohne dass jemand das Stück neu lädt.
    #[test]
    fn die_erste_note_holt_ihre_klangbank() {
        use crate::audio::klangbank::{BankKennung, WUNSCHZETTEL};
        let o = crate::testordner::Testordner::neu("geraete-folger-klangbank");
        let (s, _ring) = super::super::tests::zustand_mit_ring(4096);
        let (mut p, _) = projekt_mit_charon("FolgerKlangbank");
        let gitarre = json!({"tat":"geraetAnlegen","art":"guitar","besitzer":"global"});
        crate::projekt::geraete::tat(&mut p, &gitarre, 0x2451_0c4a).expect("Gitarre angelegt");
        let spur = p.tracks.last().expect("Gerätespur").id.clone();
        let m = p.patterns.iter_mut().find(|m| !m.notes.is_empty());
        let notes = &mut m.expect("ein Muster mit Noten").notes;
        let mut note = notes[0].clone();
        (note.id, note.track_id) = (ObjectId("note:gitarre".into()), spur);
        notes.push(note);
        super::super::super::projekte::anlegen_fuer_test(&o, "FolgerKlangbank", &p);

        let b = crate::projekt::geraete::lesen(&p).unwrap();
        let geladen = besitzerspuren(&p, None)
            .unwrap()
            .iter()
            .enumerate()
            .filter_map(|(i, t)| geraeteklang(b.as_ref(), t, Stimme::von_index(i)).unwrap())
            .collect();
        s.geraete_folger.merke_geladen(0, geladen);
        WUNSCHZETTEL.take();
        wende_geraete_an(&s, &o, 0, None, "FolgerKlangbank", None);
        assert!(WUNSCHZETTEL.take().hat(BankKennung::Gitarre));
    }

    #[tokio::test]
    async fn mit_klang_je_muster_geht_nur_die_tafel() {
        let name = "FolgerMusterKlang";
        let o = crate::testordner::Testordner::neu("geraete-folger-musterklang");
        let (s, mut ring) = super::super::tests::zustand_mit_ring(4096);
        let mut alle = vec![vec![vec![false; 16]; 4]; 8];
        alle[0][0][0] = true;
        let mut p = crate::projekt::migration::migrate(
            &json!({"sequenzer":{"stimmen":4,"bpm":120,"musterAlle":alle}}),
            name,
        )
        .unwrap();
        let e = crate::projekt::geraete::tat(
            &mut p,
            &json!({"tat":"geraetAnlegen","art":"acidbass","besitzer":"global"}),
            0x1955_0f01,
        )
        .expect("Charon angelegt");
        let geraet = e.felder["geraet"]["id"].as_str().unwrap().to_string();
        let m2 = p.global_sequencer.as_ref().unwrap().state.pattern_ids[1]
            .0
            .clone();
        crate::projekt::geraete::tat(
            &mut p,
            &json!({"tat":"musterKlang","muster":m2,"an":true}),
            0,
        )
        .expect("eigener Klang für Muster 2");
        let revision = super::super::super::projekte::anlegen_fuer_test(&o, name, &p);
        let spuren = besitzerspuren(&p, None).unwrap();
        let b = crate::projekt::geraete::lesen(&p).unwrap();
        let geladen: Vec<_> = spuren
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                geraeteklang(b.as_ref(), t, crate::audio::Stimme::von_index(i)).unwrap()
            })
            .collect();
        assert_eq!(geladen.len(), 1, "der Charon auf Stimme 5");
        let vorher =
            resonanz(&saetze_aus(geladen.iter().map(|k| (k.geraet.as_deref(), k.eintrag)))[0]);
        s.geraete_folger.merke_geladen(0, geladen);
        s.geraete_folger
            .merke_herkunft(0, Some((name.into(), p.edit_revision)));
        let geschrieben = [(name.to_string(), Some(7))];
        let tat = |wunsch: serde_json::Value, erwartet: &str| {
            let antwort = super::super::super::projekte::bearbeiten_fuer_test(
                &o,
                name,
                &wunsch,
                erwartet,
                Some(7),
            );
            assert!(
                antwort.status().is_success(),
                "{wunsch}: {}",
                antwort.status()
            );
            super::super::super::projekte::lies_kanonisch_in(&o, name)
                .unwrap()
                .unwrap()
                .revision
        };

        // Grundklang: kein Satz, eine Tafel; Muster 2 behält seinen Klang, Muster 1 klingt im neuen Grundklang.
        let revision = tat(
            json!({"tat":"geraetWerte","geraet":geraet,"werte":{"bass":{"filter.resonance":0.3}}}),
            &revision,
        );
        let e = nach_schreiben(&s, &o, &geschrieben).await;
        let (saetze, tafeln) = saetze_und_tafeln(&mut ring);
        assert!(saetze.is_empty(), "kein Satz an alle");
        assert_eq!(tafeln.len(), 1, "eine Tafel");
        assert!(tafeln[0].sofort, "die Tafel gilt sofort");
        assert!((resonanz_im_platz(&tafeln[0], 0) - 0.3).abs() < 1e-6);
        assert!((resonanz_im_platz(&tafeln[0], 1) - vorher).abs() < 1e-6);
        assert_eq!(e.len(), 1, "seqGeraetWerte nennt den Grundklang: {e:?}");

        let revision = tat(
            json!({"tat":"geraetWerte","geraet":geraet,"muster":m2,
                "werte":{"bass":{"filter.resonance":0.8}}}),
            &revision,
        );
        let e = nach_schreiben(&s, &o, &geschrieben).await;
        let (saetze, tafeln) = saetze_und_tafeln(&mut ring);
        assert!(saetze.is_empty());
        assert_eq!(tafeln.len(), 1);
        assert!((resonanz_im_platz(&tafeln[0], 1) - 0.8).abs() < 1e-6);
        assert!((resonanz_im_platz(&tafeln[0], 0) - 0.3).abs() < 1e-6);
        assert!(e.is_empty(), "{e:?}");

        // Kontrolle: Ohne Teilbaum geht wieder der Satz und keine Tafel.
        let revision = tat(
            json!({"tat":"musterKlang","muster":m2,"aus":true}),
            &revision,
        );
        let _ = tat(
            json!({"tat":"geraetWerte","geraet":geraet,"werte":{"bass":{"filter.resonance":0.5}}}),
            &revision,
        );
        let e = nach_schreiben(&s, &o, &geschrieben).await;
        let (saetze, tafeln) = saetze_und_tafeln(&mut ring);
        assert_eq!(saetze.len(), 1, "ohne Teilbaum der Satz, keine Tafel");
        assert!(tafeln.is_empty());
        assert!((resonanz(&saetze[0]) - 0.5).abs() < 1e-6);
        assert_eq!(e.len(), 1);
        crate::projekt::bearbeitung::vergiss(name);
    }

    #[tokio::test]
    async fn zurueck_ueber_geraetwerte_sendet_einen_satz() {
        let name = "FolgerGeraetWerte";
        let o = crate::testordner::Testordner::neu("geraete-folger-werte");
        let (s, mut ring) = super::super::tests::zustand_mit_ring(4096);
        let (p, geraet) = projekt_mit_charon(name);
        let revision = super::super::super::projekte::anlegen_fuer_test(&o, name, &p);
        // Der Ladeweg merkt die Gerätestimmen (Test daneben in seq_klangladen); hier
        // nachgestellt aus derselben Funktion, dazu die Bindung an das Projekt.
        let spuren = besitzerspuren(&p, None).unwrap();
        let b = crate::projekt::geraete::lesen(&p).unwrap();
        let geladen: Vec<_> = spuren
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                geraeteklang(b.as_ref(), t, crate::audio::Stimme::von_index(i)).unwrap()
            })
            .collect();
        assert_eq!(geladen.len(), 1, "der Charon auf Stimme 5");
        assert_eq!(geladen[0].eintrag.stimme.index(), 4);
        s.geraete_folger.merke_geladen(0, geladen);
        s.melde_seq_zeitlinie(
            Event::SeqZeitlinie {
                id: 1,
                transport_revision: 0,
                session_id: None,
                projekt: None,
                revision: Some(revision.clone()),
                muster: None,
                stream_epoche: 1,
                zeitlinien_epoche: Some(3),
                aktiv: true,
                spielend: false,
                adresse: 255,
                quelle: "globalSequencer",
                spuren: 5,
                ereignisse: 4,
                stand: stand(),
                folgen: false,
                hinweise: Vec::new(),
                wartend: None,
                wartet: false,
                rest_takte: None,
            },
            9,
            Some(name.into()),
        );
        let lies = |antwort: axum::response::Response| async move {
            let bytes = axum::body::to_bytes(antwort.into_body(), usize::MAX)
                .await
                .unwrap();
            serde_json::from_slice::<serde_json::Value>(&bytes).unwrap()
        };
        let geschrieben = [(name.to_string(), Some(7))];

        let q = lies(super::super::super::projekte::bearbeiten_fuer_test(
            &o,
            name,
            &json!({"tat":"geraetWerte","geraet":geraet,"werte":{"bass":{"filter.resonance":0.5}}}),
            &revision,
            Some(7),
        ))
        .await;
        let revision = q["revision"].as_str().unwrap().to_string();
        let e = nach_schreiben(&s, &o, &geschrieben).await;
        assert_eq!(e.len(), 1);
        let j = serde_json::to_value(&e[0]).unwrap();
        assert_eq!(j["type"], "seqGeraetWerte");
        assert_eq!(j["stimme"], 4);
        assert_eq!(j["quelle"], "projekt");
        assert_eq!(j["gestelltVon"], 7);
        assert!((j["werte"]["filter.resonance"].as_f64().unwrap() - 0.5).abs() < 1e-6);
        let s1 = saetze(&mut ring);
        assert_eq!(s1.len(), 1, "ein Satz für den Charon");
        assert_eq!(s1[0].gueltige().len(), 1);
        assert_eq!(resonanz(&s1[0]), 0.5);
        assert_eq!(
            s1[0].gueltige()[0].saat,
            crate::projekt::geraete::spursaat(&geraet, 0)
        );

        // Zurück über den Schritt: wieder ein Satz, jetzt mit dem Wert des Presets.
        let q = lies(super::super::super::projekte::bearbeiten_fuer_test(
            &o,
            name,
            &json!({"tat":"rueckgaengig"}),
            &revision,
            Some(7),
        ))
        .await;
        assert_eq!(q["tat"], "rueckgaengig", "{q}");
        let revision = q["revision"].as_str().unwrap().to_string();
        let e = nach_schreiben(&s, &o, &geschrieben).await;
        assert_eq!(e.len(), 1);
        let s2 = saetze(&mut ring);
        assert_eq!(s2.len(), 1, "Zurück sendet einen Satz");
        // Der Wert des ersten Werkspresets „Club Mitte“ (Resonanz 0,55).
        assert!((resonanz(&s2[0]) - 0.55).abs() < 1e-6);

        // Kontrollen: nichts geändert, ein anderes Projekt.
        assert!(nach_schreiben(&s, &o, &geschrieben).await.is_empty());
        assert!(saetze(&mut ring).is_empty());
        let _ = super::super::super::projekte::bearbeiten_fuer_test(
            &o,
            name,
            &json!({"tat":"geraetWerte","geraet":geraet,"werte":{"bass":{"filter.resonance":0.3}}}),
            &revision,
            Some(7),
        );
        assert!(
            nach_schreiben(&s, &o, &[("Anderes".to_string(), None)])
                .await
                .is_empty()
        );
        assert!(saetze(&mut ring).is_empty());
        // Trägt die Stimme beim Laden eine andere Spur, wird nichts angewendet.
        let mut fremd = s.geraete_folger.geladen(0);
        fremd[0].spur = crate::projekt::ObjectId("track:andere".into());
        s.geraete_folger.merke_geladen(0, fremd);
        assert!(nach_schreiben(&s, &o, &geschrieben).await.is_empty());
        assert!(saetze(&mut ring).is_empty());
        crate::projekt::bearbeitung::vergiss(name);
    }

    /// Eine andere Grenze liest dieselbe Welle (der klingende Ton reißt nicht ab), eine fehlende Datei macht nur das
    /// Gerät still.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn aufnahme_grenze_und_zurueck_laden_nach() {
        let name = "FolgerAufnahme";
        let o = crate::testordner::Testordner::neu("geraete-folger-aufnahme");
        let schreibe = |datei: &str, hz: f32| {
            let pfad = o.join(datei);
            let mut w = crate::aufnahme::WavSchreiber::neu_mit_bits(&pfad, 48_000, 2, 32).unwrap();
            let ton: Vec<f32> = (0..48_000)
                .flat_map(|i| {
                    let x = 0.4 * (std::f32::consts::TAU * hz * i as f32 / 48_000.0).sin();
                    [x, x]
                })
                .collect();
            w.schreibe(&ton).unwrap();
            w.sichere().unwrap();
            pfad.to_string_lossy().into_owned()
        };
        let (ruf, antwort) = (schreibe("ruf.wav", 220.0), schreibe("antwort.wav", 330.0));
        let (s, mut ring) = super::super::tests::zustand_mit_ring(4096);
        s.erlaube_wurzel(o.to_path_buf());
        let mut p = crate::projekt::migration::migrate(
            &json!({"bpm":120.0,"laeuft":false,"stimmen":4,"muster":[[true],[],[],[]]}),
            name,
        )
        .unwrap();
        let e = crate::projekt::geraete::tat(
            &mut p,
            &json!({"tat":"geraetAnlegen","art":"slicer","besitzer":"global"}),
            0x2126_0001,
        )
        .expect("Kokytos angelegt");
        let geraet = e.felder["geraet"]["id"].as_str().unwrap().to_string();
        let mut revision = super::super::super::projekte::anlegen_fuer_test(&o, name, &p);
        // Der Ladeweg merkt die Spuren, deren Gerät eine Aufnahme liest; hier nachgestellt, noch ohne Aufnahme.
        let spuren = besitzerspuren(&p, None).unwrap();
        let i = spuren
            .iter()
            .position(|t| t.id.0 == format!("{geraet}:schnipsel"))
            .unwrap();
        let stimme = Stimme::von_index(i);
        s.geraete_folger.merke_material(
            0,
            vec![Geraetematerial {
                stimme,
                spur: spuren[i].id.clone(),
                aufnahme: None,
                bestellung: 0,
            }],
        );
        s.geraete_folger
            .merke_herkunft(0, Some((name.into(), p.edit_revision)));

        let quelle = |pfad: &str| json!({"pfad":pfad,"rate":48_000,"kanaele":2,"frames":48_000});
        let mit = |feld: &str, wert: serde_json::Value| {
            let mut tat = json!({"tat":"geraetMaterial","geraet":geraet});
            tat[feld] = wert;
            tat
        };
        let mut erste = mit("quelle", quelle(&ruf));
        erste["teile"] = json!(4);
        let fehlt = o.join("weg.wav").to_string_lossy().into_owned();
        // Je Schritt die Tat und wie viele Schnipsel der Clip danach hat; 0 heißt: kein Clip.
        let schritte = [
            (erste, 4),
            (mit("schnipsel", json!([0, 9_000, 24_000])), 3),
            (json!({"tat":"rueckgaengig"}), 4),
            (mit("quelle", quelle(&antwort)), 1),
            // Kontrolle: Ein Schreiben, das die Aufnahme nicht anfasst, tauscht nichts.
            (
                json!({"tat":"geraetWerte","geraet":geraet,
                    "werte":{"schnipsel":{"slice.crush":0.4}}}),
                1,
            ),
            (mit("quelle", quelle(&fehlt)), 0),
            (mit("quelle", quelle(&ruf)), 1),
            (mit("quelle", json!(null)), 0),
        ];
        let mut clips = Vec::new();
        for (tat, soll) in schritte {
            let r = super::super::super::projekte::bearbeiten_fuer_test(
                &o,
                name,
                &tat,
                &revision,
                Some(7),
            );
            assert!(r.status().is_success(), "{tat}: {}", r.status());
            revision = super::super::super::projekte::lies_kanonisch_in(&o, name)
                .unwrap()
                .unwrap()
                .revision;
            nach_schreiben(&s, &o, &[(name.to_string(), Some(7))]).await;
            let mut da = None;
            for _ in 0..500 {
                da = s.seq(Seqadresse::Global).seq_clip_tracks()[i].clone();
                let n = da.as_ref().map_or(0, |t| {
                    t.schnipselgut().unwrap().material().schnipsel().len()
                });
                if n == soll {
                    break;
                }
                da = None;
                tokio::time::sleep(Duration::from_millis(10)).await;
            }
            assert_eq!(da.is_some(), soll > 0, "{tat} kam nicht an");
            clips.push(da);
            // Unter der Hand geht die gezogene Grenze gleich in den Ring; Spiegel und Projekt bleiben, bis die Tat kommt.
            let ziehen = json!({"type":"seqGeraetSchnipsel","id":9,"stimme":i,"schnipsel":[0, 9_500, 24_000]});
            let a = super::super::beantworte(&s, serde_json::from_value(ziehen).unwrap());
            if soll > 0 {
                assert!(matches!(a, Event::Ok { id: 9 }), "{a:?}");
            } else {
                assert!(matches!(a, Event::Error { id: Some(9), .. }), "{a:?}");
            }
            let jetzt = s.seq(Seqadresse::Global).seq_clip_tracks()[i].clone();
            assert_eq!(
                jetzt.map(|t| Arc::as_ptr(&t)),
                clips.last().unwrap().as_ref().map(Arc::as_ptr)
            );
        }
        let kennung = |k: usize| {
            let clip = clips[k].as_ref().unwrap();
            clip.schnipselgut().unwrap().material().kennung
        };
        assert_eq!(kennung(0), kennung(1), "dieselbe Welle");
        assert_eq!(kennung(0), kennung(2));
        assert_ne!(kennung(0), kennung(3), "eine andere Datei");
        assert!(Arc::ptr_eq(
            clips[3].as_ref().unwrap(),
            clips[4].as_ref().unwrap()
        ));
        let mut gesendet = Vec::new();
        while let Ok(b) = ring.pop() {
            if let crate::commands::AudioBefehl::Seq(_, SeqBefehl::Clip(z, c)) = b {
                assert_eq!(z, stimme);
                gesendet.push(c.map_or(0, |t| {
                    t.schnipselgut().unwrap().material().schnipsel()[0].ende
                }));
            }
        }
        // Je Schritt das Ende des ersten Schnipsels (0: kein Clip), dahinter der Zug mit 9 500.
        let teil = 12_000 - 72;
        let zug = 9_500;
        assert_eq!(
            gesendet,
            [
                teil, zug, 9_000, zug, teil, zug, 48_000, zug, zug, 0, 48_000, zug, 0
            ]
        );
        crate::projekt::bearbeitung::vergiss(name);
    }

    #[tokio::test]
    async fn folgen_plant_nach_notenaendern_neu() {
        let name = format!("folgen-{}", std::process::id());
        let ordner = super::super::super::projekte::ordner();
        let (s, _ring, _planung) = super::super::tests::zustand_mit_planung(4096);
        let (p, _) = projekt_mit_charon(&name);
        let muster = p
            .global_sequencer
            .as_ref()
            .unwrap()
            .state
            .selected_pattern_id
            .clone();
        let revision = super::super::super::projekte::anlegen_fuer_test(&ordner, &name, &p);
        let auftrag = super::super::reserviere_zeitlinienauftrag(&s).map(|mut a| {
            a.spielen = Some(true);
            a
        });
        let a = super::super::aktiviere_zeitlinie(&s, 1, name.clone(), None, None, auftrag).await;
        let Event::SeqZeitlinie {
            aktiv: true,
            zeitlinien_epoche: Some(epoche),
            ..
        } = a
        else {
            panic!("die Zeitlinie aktiviert: {a:?}");
        };
        s.geraete_folger.setze_folgen(0, Some(name.clone()));
        let a = s.melde_seq_zeitlinie(a, 7, Some(name.clone()));
        let j = serde_json::to_value(&a).unwrap();
        assert_eq!(j["folgen"], true, "die Quittung trägt folgen");
        assert_eq!(j["revision"], revision.as_str());

        let mut note = p
            .patterns
            .iter()
            .find(|m| m.id == muster)
            .and_then(|m| m.notes.first())
            .expect("das Muster trägt Noten")
            .clone();
        note.id = crate::projekt::ObjectId("note:folgen".into());
        note.start = crate::projekt::MusicalTime::ticks(480);
        let note = serde_json::to_value(&note).unwrap();
        let tat = json!({"tat":"notenAendern","ziel":{"muster":muster.0},"geltung":"quelle",
            "setzen":[note]});
        let antwort = super::super::super::projekte::bearbeiten_fuer_test(
            &ordner,
            &name,
            &tat,
            &revision,
            Some(7),
        );
        let status = antwort.status();
        let bytes = axum::body::to_bytes(antwort.into_body(), usize::MAX)
            .await
            .unwrap();
        let q: serde_json::Value = serde_json::from_slice(&bytes).unwrap_or_default();
        assert!(
            status.is_success(),
            "{status} {}",
            String::from_utf8_lossy(&bytes)
        );
        let neu = q["revision"].as_str().unwrap().to_string();
        assert_ne!(neu, revision);
        let e = nach_schreiben(&s, &ordner, &[(name.clone(), Some(7))]).await;
        let j: Vec<serde_json::Value> =
            e.iter().map(|e| serde_json::to_value(e).unwrap()).collect();
        // Genau ein Planungsauftrag (Nummer 0, der Folger) für die gebundene Adresse. Mit
        // Callback trägt die Quittung den neuen Stand der Datei und folgen.
        assert_eq!(j.len(), 1, "ein Planungsauftrag: {j:?}");
        assert_eq!(j[0]["id"], 0);
        match j[0]["type"].as_str() {
            Some("seqZeitlinie") => {
                assert_eq!(
                    j[0]["revision"],
                    neu.as_str(),
                    "auf dem neuen Stand der Datei"
                );
                assert_eq!(j[0]["folgen"], true);
                assert_eq!(j[0]["zeitlinienEpoche"], epoche, "nahtlos: dieselbe Epoche");
            }
            Some("error") => assert!(
                j[0]["message"].as_str().unwrap().contains("Planungsdienst"),
                "{j:?}"
            ),
            _ => panic!("unerwartet: {j:?}"),
        }

        // Steht die Zeitlinie, plant niemand: Der nächste Start liest die Datei.
        let setze_spielend = |wert: bool| {
            let mut stand = s.seq_zeitlinien_abonnieren().borrow()[0].clone().unwrap();
            if let Event::SeqZeitlinie { spielend, .. } = &mut stand {
                *spielend = wert;
            }
            s.melde_seq_zeitlinie(stand, 7, Some(name.clone()));
        };
        setze_spielend(false);
        assert!(
            nach_schreiben(&s, &ordner, &[(name.clone(), Some(7))])
                .await
                .is_empty(),
            "eine stehende Zeitlinie wird nicht geplant"
        );
        setze_spielend(true);

        // Kontrolle: ohne folgen plant der Folger nicht.
        s.geraete_folger.setze_folgen(0, None);
        let tat = json!({"tat":"notenAendern","ziel":{"muster":muster.0},"geltung":"quelle",
            "weg":["note:folgen"]});
        let antwort = super::super::super::projekte::bearbeiten_fuer_test(
            &ordner,
            &name,
            &tat,
            &neu,
            Some(7),
        );
        assert!(antwort.status().is_success());
        let e = nach_schreiben(&s, &ordner, &[(name.clone(), Some(7))]).await;
        assert!(e.is_empty(), "ohne folgen keine Planung: {e:?}");
        // Die nächste Meldung der Bindung trägt kein folgen mehr.
        setze_spielend(true);
        let gebunden = s.seq_zeitlinien_abonnieren().borrow()[0].clone();
        let j = serde_json::to_value(&gebunden).unwrap();
        assert!(
            j.get("folgen").is_none(),
            "ohne folgen trägt die Meldung kein folgen: {j}"
        );
        crate::projekt::bearbeitung::vergiss(&name);
        for endung in ["projekt.json", "projekt.json.previous", "projekt.json.lock"] {
            let _ = std::fs::remove_file(ordner.join(format!("{name}.{endung}")));
        }
    }

    /// Steht die Zeitlinie (nie gebunden, angehalten), wirkt ein Gerätewert trotzdem,
    /// sobald der geladene Klang aus diesem Projekt stammt; der Pegel steht danach auch
    /// im Spiegel, aus dem das Studio seinen Klang sichert.
    #[tokio::test]
    async fn im_stand_wirkt_ein_geraetewert_und_der_pegel_steht_im_spiegel() {
        let name = "FolgerImStand";
        let o = crate::testordner::Testordner::neu("geraete-folger-stand");
        let (s, mut ring) = super::super::tests::zustand_mit_ring(4096);
        let (p, geraet) = projekt_mit_charon(name);
        let revision = super::super::super::projekte::anlegen_fuer_test(&o, name, &p);
        let spuren = besitzerspuren(&p, None).unwrap();
        let b = crate::projekt::geraete::lesen(&p).unwrap();
        let geladen: Vec<_> = spuren
            .iter()
            .enumerate()
            .filter_map(|(i, t)| {
                geraeteklang(b.as_ref(), t, crate::audio::Stimme::von_index(i)).unwrap()
            })
            .collect();
        assert_eq!(geladen.len(), 1, "der Charon auf Stimme 5");
        s.geraete_folger.merke_geladen(0, geladen);
        // Keine Zeitlinie gemeldet: der Stand vor dem ersten Start oder nach Stopp.
        let antwort = super::super::super::projekte::bearbeiten_fuer_test(
            &o,
            name,
            &json!({"tat":"geraetWerte","geraet":geraet,"pegelDb":{"bass":-14.0}}),
            &revision,
            Some(7),
        );
        assert!(antwort.status().is_success(), "{}", antwort.status());
        let geschrieben = [(name.to_string(), Some(7))];
        assert!(nach_schreiben(&s, &o, &geschrieben).await.is_empty());
        assert!(saetze(&mut ring).is_empty());
        // Kontrolle 2: Der Klang stammt aus einem anderen Projekt.
        s.geraete_folger
            .merke_herkunft(0, Some(("Anderes".into(), 1)));
        assert!(nach_schreiben(&s, &o, &geschrieben).await.is_empty());
        assert!(saetze(&mut ring).is_empty());
        // Der Klang stammt aus diesem Projekt: ein Satz, obwohl nichts läuft.
        s.geraete_folger
            .merke_herkunft(0, Some((name.into(), p.edit_revision)));
        let e = nach_schreiben(&s, &o, &geschrieben).await;
        assert_eq!(e.len(), 1, "{e:?}");
        let s1 = saetze(&mut ring);
        assert_eq!(s1.len(), 1, "ein Satz für den Charon");
        assert_eq!(s1[0].gueltige()[0].pegel_db, Some(-14.0));
        // Der Pegel steht im Spiegel und damit im Abzug des Studios.
        assert_eq!(
            s.seq_mischung(Seqadresse::Global).seq_stimme_gain_db[4],
            -14.0
        );
        let abzug = crate::server::seq_projekt::projekt_aus_spiegel(
            &s,
            Seqadresse::Global,
            "Abzug",
            "abzug",
        )
        .unwrap();
        assert_eq!(abzug.tracks[4].channel.gain_db, -14.0);
        crate::projekt::bearbeitung::vergiss(name);
    }

    /// Die gebundene Zeitlinie, wie sie die Aktivierung meldet: spielend, Epochen 1 und 3, auf `revision`.
    fn binde(s: &AppState, name: &str, revision: &str) -> Event {
        s.melde_seq_zeitlinie(
            Event::SeqZeitlinie {
                id: 1,
                transport_revision: 0,
                session_id: None,
                projekt: None,
                revision: Some(revision.to_string()),
                muster: None,
                stream_epoche: 1,
                zeitlinien_epoche: Some(3),
                aktiv: true,
                spielend: true,
                adresse: 255,
                quelle: "globalSequencer",
                spuren: 5,
                ereignisse: 4,
                stand: stand(),
                folgen: true,
                hinweise: Vec::new(),
                wartend: None,
                wartet: false,
                rest_takte: None,
            },
            9,
            Some(name.into()),
        )
    }

    fn gebunden(s: &AppState) -> serde_json::Value {
        serde_json::to_value(s.seq_zeitlinien_abonnieren().borrow()[0].clone()).unwrap()
    }

    #[tokio::test]
    async fn live_ansicht_die_bindung_rueckt_nach_einer_werte_tat_nach() {
        let name = "FolgerLiveAnsicht";
        let o = crate::testordner::Testordner::neu("geraete-folger-live-ansicht");
        let (s, _ring) = super::super::tests::zustand_mit_ring(4096);
        let (p, geraet) = projekt_mit_charon(name);
        let a = super::super::super::projekte::anlegen_fuer_test(&o, name, &p);
        let tat = |wert: f64, erwartet: &str| {
            let antwort = super::super::super::projekte::bearbeiten_fuer_test(
                &o,
                name,
                &json!({"tat":"geraetWerte","geraet":geraet,"werte":{"bass":{"filter.resonance":wert}}}),
                erwartet,
                Some(7),
            );
            assert!(antwort.status().is_success(), "{}", antwort.status());
            super::super::super::projekte::lies_kanonisch_in(&o, name)
                .unwrap()
                .unwrap()
                .revision
        };
        let geschrieben = [(name.to_string(), Some(7))];
        let schritt = |vorher: &str, nachher: &str| Werteschritt {
            name: name.to_string(),
            vorher: Some(vorher.to_string()),
            nachher: nachher.to_string(),
            nur_wahl: false,
        };

        binde(&s, name, &a);
        let b = tat(0.4, &a);
        assert_ne!(a, b);
        let e = nach_schreiben(&s, &o, &geschrieben).await;
        assert!(e.is_empty(), "{e:?}");
        assert_eq!(gebunden(&s)["revision"], a.as_str(), "der alte Mangel");

        // Mit dem Schritt A → B: die Bindung rückt nach, alles andere bleibt.
        let vorher = gebunden(&s);
        let e = nach_schreiben_mit(&s, &o, &geschrieben, &[schritt(&a, &b)]).await;
        assert_eq!(e.len(), 1, "{e:?}");
        let j = serde_json::to_value(&e[0]).unwrap();
        assert_eq!(j["type"], "seqZeitlinie");
        assert_eq!(j["revision"], b.as_str());
        assert_eq!(j["id"], 0);
        assert_eq!(
            j["sessionId"], 0,
            "an alle, auch an die schreibende Sitzung"
        );
        assert_eq!(
            j["transportRevision"],
            vorher["transportRevision"].as_u64().unwrap() + 1
        );
        for feld in [
            "streamEpoche",
            "zeitlinienEpoche",
            "aktiv",
            "spielend",
            "muster",
            "quelle",
            "projekt",
            "ereignisse",
            "folgen",
        ] {
            assert_eq!(j[feld], vorher[feld], "{feld} bleibt");
        }
        assert_eq!(gebunden(&s)["revision"], b.as_str(), "der Stand für alle");

        // Zwei Taten in einem Bündel (B → C → D): die Kette rückt bis D.
        let c = tat(0.5, &b);
        let d = tat(0.6, &c);
        let e = nach_schreiben_mit(&s, &o, &geschrieben, &[schritt(&b, &c), schritt(&c, &d)]).await;
        assert_eq!(e.len(), 1);
        assert_eq!(gebunden(&s)["revision"], d.as_str());

        // Kontrollen: derselbe Schritt noch einmal, ein anderes Projekt, eine Bindung auf fremdem Stand.
        let stand_vorher = gebunden(&s);
        assert!(
            nach_schreiben_mit(&s, &o, &geschrieben, &[schritt(&c, &d)])
                .await
                .is_empty()
        );
        assert!(
            nach_schreiben_mit(
                &s,
                &o,
                &[("Anderes".to_string(), Some(7))],
                &[Werteschritt {
                    name: "Anderes".into(),
                    vorher: Some(d.clone()),
                    nachher: "sha256:anders".into(),
                    nur_wahl: false,
                }],
            )
            .await
            .is_empty()
        );
        assert_eq!(gebunden(&s), stand_vorher, "nichts verändert");
        binde(&s, name, "sha256:fremd");
        let f = tat(0.7, &d);
        assert!(
            nach_schreiben_mit(&s, &o, &geschrieben, &[schritt(&d, &f)])
                .await
                .is_empty()
        );
        assert_eq!(gebunden(&s)["revision"], "sha256:fremd");
        crate::projekt::bearbeitung::vergiss(name);
    }

    /// Acht Muster am globalen Sequenzer, je mit einer Note.
    fn projekt_mit_acht_mustern(
        name: &str,
    ) -> (crate::projekt::Project, Vec<crate::projekt::ObjectId>) {
        let mut alle = vec![vec![vec![false; 16]; 4]; 8];
        for muster in &mut alle {
            muster[0][0] = true;
        }
        let p = crate::projekt::migration::migrate(
            &json!({"sequenzer":{"stimmen":4,"bpm":120,"musterAlle":alle}}),
            name,
        )
        .unwrap();
        let ids = p
            .global_sequencer
            .as_ref()
            .unwrap()
            .state
            .pattern_ids
            .clone();
        (p, ids)
    }

    /// Die Musterwahl überlebt jede Neuplanung, bis die Datei sie trägt. Zwischen Klick und Sicherung plant die
    /// Engine nach jedem Notengriff aus der Datei neu, und die nennt noch das alte Muster. Kontrolle: Ohne
    /// Gedächtnis springt der Lauf dorthin zurück.
    #[tokio::test]
    async fn die_musterwahl_ueberlebt_die_neuplanung_bis_die_datei_sie_traegt() {
        use super::super::super::projekte::{
            anlegen_fuer_test, bearbeiten_fuer_test, geschrieben_seit, lies_kanonisch_in,
        };
        let name = "FolgerMusterwahl";
        let o = crate::testordner::Testordner::neu("geraete-folger-musterwahl");
        let (s, mut ring) = super::super::tests::zustand_mit_ring(4096);
        let (p, ids) = projekt_mit_acht_mustern(name);
        let mut revision = anlegen_fuer_test(&o, name, &p);
        // Was jede Übersetzung tut: laden, dann die offene Wahl anwenden.
        let klingt = || {
            let mut q = lies_kanonisch_in(&o, name).unwrap().unwrap().projekt;
            s.geraete_folger
                .wahl_anwenden(0, name, &mut q, None)
                .expect("anwendbar");
            q.global_sequencer.unwrap().state.playing_pattern_id
        };
        let wahl = |i: usize| Spielwahl::neu(Some(ids[i].0.clone()), Some(false)).unwrap();
        let tat = |wunsch: serde_json::Value, erwartet: &str| {
            let antwort = bearbeiten_fuer_test(&o, name, &wunsch, erwartet, Some(7));
            assert!(antwort.status().is_success(), "{wunsch}");
            lies_kanonisch_in(&o, name).unwrap().unwrap().revision
        };
        let geschrieben = [(name.to_string(), Some(7))];
        assert_eq!(klingt(), ids[0]);

        s.geraete_folger.merke_wahl(0, name, Some(wahl(2)));
        assert_eq!(
            klingt(),
            ids[2],
            "der Befehl gilt, die Datei nennt noch Muster 1"
        );
        let mut note = serde_json::to_value(&p.patterns[0].notes[0]).unwrap();
        note["pitch"] = json!(41);
        revision = tat(
            json!({"tat":"notenAendern","ziel":{"muster":ids[0]},"geltung":"quelle","setzen":[note]}),
            &revision,
        );
        nach_schreiben(&s, &o, &geschrieben).await;
        assert_eq!(klingt(), ids[2], "ein Notengriff springt nicht zurück");
        s.geraete_folger.vergiss_wahl(0, name, &wahl(2));
        assert_eq!(
            klingt(),
            ids[0],
            "Kontrolle: ohne Gedächtnis das alte Muster"
        );

        // Weitergeklickt, während die ältere Wahl gesichert wird: Die jüngere bleibt offen und klingt weiter.
        s.geraete_folger.merke_wahl(0, name, Some(wahl(2)));
        let _ = klingt();
        s.geraete_folger.merke_wahl(0, name, Some(wahl(4)));
        for (i, danach_offen) in [(2, true), (4, false)] {
            binde(&s, name, &revision);
            while ring.pop().is_ok() {}
            let (marke, _) = geschrieben_seit(0);
            let vorher = revision.clone();
            revision = tat(
                json!({"tat":"musterWahl","gewaehlt":ids[i],"spielt":ids[i],"kette":false}),
                &revision,
            );
            // Was der Wächter mit der Meldung tut (die anderer Tests laufen nebenher durch dieselbe Liste).
            let (_, neue) = geschrieben_seit(marke);
            let m = neue.iter().find(|m| m.name == name).expect("gemeldet");
            assert!(m.nur_wahl && m.nur_werte, "{m:?}");
            assert_eq!(m.wahl, Some((0, wahl(i))));
            assert_eq!(m.vorher.as_deref(), Some(vorher.as_str()));
            s.geraete_folger.vergiss_wahl(0, name, &wahl(i));
            let schritt = Werteschritt {
                name: name.into(),
                vorher: m.vorher.clone(),
                nachher: m.revision.clone(),
                nur_wahl: true,
            };
            let e = nach_schreiben_mit(&s, &o, &geschrieben, &[schritt]).await;
            assert_eq!(e.len(), 1, "nur die nachgerückte Bindung, kein neuer Plan");
            assert_eq!(gebunden(&s)["revision"], revision.as_str());
            assert!(ring.pop().is_err(), "kein Befehl an den Callback");
            assert_eq!(s.geraete_folger.offene_wahl(0).is_some(), danach_offen);
            assert_eq!(klingt(), ids[4], "nach der Sicherung von Muster {}", i + 1);
        }
        crate::projekt::bearbeitung::vergiss(name);
    }

    /// Stellt jemand die Datei selbst um (ein Agent, ein zweiter Tab), während eine Wahl offen ist, gilt seine: Er hat
    /// danach gewählt. Kontrolle: Ein Schreiben, das die Wahl der Datei nicht anfasst, ändert nichts. Und eine Wahl
    /// auf ein gelöschtes Muster hält nichts fest.
    #[tokio::test]
    async fn eine_juengere_wahl_in_der_datei_loest_die_offene_ab() {
        use super::super::super::projekte::{
            anlegen_fuer_test, lies_kanonisch_in, schreibe_fuer_test,
        };
        let name = "FolgerMusterwahlAgent";
        let o = crate::testordner::Testordner::neu("geraete-folger-musterwahl-agent");
        let (s, _ring) = super::super::tests::zustand_mit_ring(4096);
        let (mut p, ids) = projekt_mit_acht_mustern(name);
        let mut revision = anlegen_fuer_test(&o, name, &p);
        let geschrieben = [(name.to_string(), None)];
        let geplant = || {
            let mut q = lies_kanonisch_in(&o, name).unwrap().unwrap().projekt;
            s.geraete_folger
                .wahl_anwenden(0, name, &mut q, None)
                .map(|()| q.global_sequencer.unwrap().state.playing_pattern_id)
        };
        let wahl = |i: usize| Spielwahl::neu(Some(ids[i].0.clone()), None);

        s.geraete_folger.merke_wahl(0, name, wahl(1));
        assert_eq!(geplant().unwrap(), ids[1]);
        p.edit_revision += 1;
        p.patterns[0].notes[0].velocity = 90;
        revision = schreibe_fuer_test(&o, name, &p, &revision);
        nach_schreiben(&s, &o, &geschrieben).await;
        assert_eq!(
            geplant().unwrap(),
            ids[1],
            "Kontrolle: die Wahl der Datei steht unbewegt"
        );
        p.edit_revision += 1;
        p.global_sequencer
            .as_mut()
            .unwrap()
            .state
            .playing_pattern_id = ids[6].clone();
        revision = schreibe_fuer_test(&o, name, &p, &revision);
        nach_schreiben(&s, &o, &geschrieben).await;
        assert_eq!(geplant().unwrap(), ids[6], "der Agent hat danach gewählt");

        s.geraete_folger
            .merke_wahl(0, name, Spielwahl::neu(Some("muster:fort".into()), None));
        assert!(geplant().is_err(), "der Befehl selbst sagt ab");
        p.edit_revision += 1;
        schreibe_fuer_test(&o, name, &p, &revision);
        nach_schreiben(&s, &o, &geschrieben).await;
        assert_eq!(geplant().unwrap(), ids[6], "und hält danach nichts fest");
    }

    #[test]
    fn der_folger_bekommt_das_geschriebene_projekt_ohne_die_datei_zu_lesen() {
        use super::super::super::projekte::{anlegen_fuer_test, geschriebenes_projekt_in};
        use crate::projekt::ablage::plattenarbeit;
        let name = "FolgerGeschrieben";
        let o = crate::testordner::Testordner::neu("geraete-folger-geschrieben");
        let (p, _) = projekt_mit_charon(name);
        let _ = anlegen_fuer_test(&o, name, &p);
        let gelesen = |was: &str, soll: usize| {
            let vorher = plattenarbeit::stand();
            let projekt = geschriebenes_projekt_in(&o, name).unwrap();
            let ist = plattenarbeit::stand().seit(vorher).gelesen;
            assert_eq!(ist, soll, "{was}");
            projekt
        };
        let modell = gelesen("nach dem Schreiben", 0);
        assert!(Arc::ptr_eq(&modell, &gelesen("noch einmal", 0)));

        let pfad = o.join(format!("{name}.projekt.json"));
        let bytes = std::fs::read(&pfad).unwrap();
        std::fs::write(&pfad, &bytes).unwrap();
        assert!(Arc::ptr_eq(
            &modell,
            &gelesen("dieselben Bytes, neu geschrieben", 1)
        ));

        let mut anders = (*modell).clone();
        anders.edit_revision = modell.edit_revision + 41;
        std::fs::write(&pfad, serde_json::to_string(&anders).unwrap()).unwrap();
        let neu = gelesen("ein fremder Stand", 1);
        assert_eq!(neu.edit_revision, modell.edit_revision + 41);
    }

    /// Ein Takt bei 120 BPM und 48 kHz.
    const TAKT: u64 = 96_000;
    /// Wo der erste Lauf eines frischen Planungsdienstes beginnt: zwei Pakete hinter seinem ersten Frame.
    const LAUFBEGINN: u64 = 1_024;

    /// Die Engine ohne Gerät, aber mit laufendem Planungsdienst und einem Callback von Hand, dazu ein Projekt in ihrem
    /// Ordner. Seine acht Muster nennen sich mit der Tonhöhe: Muster 1 schlägt auf der Eins die 40 an, Muster 2 die 41 …
    struct Wechselstudio {
        planung: crate::audio::PlanungImTest,
        _ring: rtrb::Consumer<AudioBefehl>,
        s: Arc<AppState>,
        ordner: std::path::PathBuf,
        name: String,
        projekt: Project,
        ids: Vec<ObjectId>,
        revision: String,
        auftraege: u32,
    }

    impl Wechselstudio {
        fn neu(name: &str) -> Self {
            let name = format!("{name}-{}", std::process::id());
            let ordner = super::super::super::projekte::ordner();
            let (s, ring, planung) = super::super::tests::zustand_mit_planung(4096);
            let (mut projekt, ids) = projekt_mit_acht_mustern(&name);
            for (i, id) in ids.iter().enumerate() {
                let muster = projekt.patterns.iter_mut().find(|m| m.id == *id).unwrap();
                muster.notes[0].pitch = 40 + i as u8;
            }
            let revision =
                super::super::super::projekte::anlegen_fuer_test(&ordner, &name, &projekt);
            // Der geladene Klang stammt schon aus diesem Projekt; sonst lüde die erste Aktivierung ihn nach.
            let herkunft = (name.clone(), projekt.edit_revision);
            s.geraete_folger.merke_herkunft(0, Some(herkunft));
            Self {
                planung,
                _ring: ring,
                s,
                ordner,
                name,
                projekt,
                ids,
                revision,
                auftraege: 0,
            }
        }

        /// Der Druck auf die Kachel des Musters `i` (ab 0), wie ihn die Oberfläche schickt.
        async fn druecke(&mut self, i: usize, wechsel_takte: Option<u32>) -> serde_json::Value {
            let befehl = self.druck(i, wechsel_takte);
            let arbeit = super::super::nimm_aktivierung(&self.s, 7, befehl).expect("angenommen");
            serde_json::to_value(arbeit.await).unwrap()
        }

        /// Der Start nach einem Stopp: Der Callback läuft dabei weiter, wie am Gerät, und gibt die Pakete des alten Laufs
        /// zurück.
        async fn starte_im_lauf(&mut self, i: usize) -> serde_json::Value {
            let befehl = self.druck(i, None);
            let arbeit = super::super::nimm_aktivierung(&self.s, 7, befehl).expect("angenommen");
            let mut arbeit = std::pin::pin!(arbeit);
            loop {
                tokio::select! {
                    antwort = &mut arbeit => return serde_json::to_value(antwort).unwrap(),
                    () = tokio::time::sleep(Duration::from_millis(1)) => self.planung.ein_block(),
                }
            }
        }

        fn druck(&mut self, i: usize, wechsel_takte: Option<u32>) -> Command {
            self.auftraege += 1;
            Command::SeqZeitlinieAktivieren {
                id: self.auftraege,
                projekt: self.name.clone(),
                seq_deck: None,
                ab_takt: None,
                klang_laden: false,
                spielen: Some(true),
                nahtlos: true,
                folgen: true,
                muster: Some(self.ids[i].0.clone()),
                kette: Some(false),
                schwung: None,
                stueck: None,
                wechsel_takte,
            }
        }

        /// Ein Kick mehr in Muster `i`, auf einem Viertel und mit eigener Tonhöhe.
        fn kick(&self, i: usize, viertel: i64, ton: u8) -> serde_json::Value {
            let muster = &self.ids[i];
            let quelle = self.projekt.patterns.iter().find(|m| m.id == *muster);
            let mut note = quelle.unwrap().notes[0].clone();
            note.id = ObjectId(format!("note:musterwechsel-{ton}"));
            note.start = crate::projekt::MusicalTime::ticks(viertel * 960);
            note.original_start = None;
            note.pitch = ton;
            json!({"tat":"notenAendern","ziel":{"muster":muster},"geltung":"quelle","setzen":[note]})
        }

        /// Schreibt in die Datei und wartet, bis der Wächter des Folgers damit fertig ist: Der klingende und der wartende
        /// Plan stehen auf dem neuen Stand.
        async fn schreibe(&mut self, tat: serde_json::Value) {
            use super::super::super::projekte::{bearbeiten_fuer_test, lies_kanonisch_in};
            let a = bearbeiten_fuer_test(&self.ordner, &self.name, &tat, &self.revision, Some(7));
            assert!(a.status().is_success(), "{tat}");
            let gelesen = lies_kanonisch_in(&self.ordner, &self.name);
            self.revision = gelesen.unwrap().unwrap().revision;
            self.bald("der Folger hat beide Pläne erneuert", |w| {
                let wartender = w.s.geraete_folger.bestand().wartender(0).map(|w| {
                    w.danach.as_ref().and_then(|d| match &d.ereignis {
                        Event::SeqZeitlinie { revision, .. } => revision.clone(),
                        _ => None,
                    })
                });
                w.stand()["revision"] == w.revision.as_str()
                    && wartender.is_none_or(|r| r.as_deref() == Some(w.revision.as_str()))
            })
            .await;
        }

        /// Der Stand der Adresse, wie ihn jede Sitzung sieht.
        fn stand(&self) -> serde_json::Value {
            gebunden(&self.s)
        }

        async fn bald(&self, was: &str, fertig: impl Fn(&Self) -> bool) {
            for _ in 0..1_000 {
                if fertig(self) {
                    return;
                }
                tokio::time::sleep(Duration::from_millis(5)).await;
            }
            panic!("nie: {was}; Stand {}", self.stand());
        }

        /// Die Grenze ist gehört, und der Begleiter hat sie eingetragen.
        async fn grenze_gemeldet(&self) {
            self.bald("die Grenze ist eingetragen", |w| {
                w.stand()["wartend"].is_null() && w.s.geraete_folger.wartet(0).is_none()
            })
            .await;
        }
    }

    impl Drop for Wechselstudio {
        fn drop(&mut self) {
            crate::projekt::bearbeitung::vergiss(&self.name);
            for endung in ["projekt.json", "projekt.json.previous", "projekt.json.lock"] {
                let _ = std::fs::remove_file(self.ordner.join(format!("{}.{endung}", self.name)));
            }
        }
    }

    /// Die Datei ist schneller als die Grenze: Die Oberfläche sichert die Musterwahl 350 ms nach dem Druck. Der klingende
    /// Plan bleibt trotzdem bei seinem Muster und der wartende bei dem seinen, auch wenn der Folger danach beide neu plant:
    /// Eine Note im alten und eine im neuen Muster klingen je dort, wo sie hingehören. Bis zur Grenze nennt der Stand das alte
    /// und wer wartet, danach das neue, und ab da gilt wieder die Datei.
    #[tokio::test]
    async fn im_warten_bleibt_jeder_plan_bei_seinem_muster_und_traegt_die_aenderung() {
        let mut w = Wechselstudio::neu("musterwechsel-warten");
        let (alt, neu) = (w.ids[0].0.clone(), w.ids[1].0.clone());
        let j = w.druecke(0, Some(1)).await;
        assert_eq!(j["type"], "seqZeitlinie", "{j}");
        assert!(
            j.get("wartet").is_none() && j["wartend"].is_null(),
            "vor dem ersten Ton gibt es keinen Takt, auf den sich warten liesse: {j}"
        );
        let mut gehoert = w.planung.spiele_bis(30_000);

        let j = w.druecke(1, Some(1)).await;
        assert_eq!(j["id"], 2, "{j}");
        assert_eq!((&j["wartet"], &j["folgen"]), (&json!(true), &json!(true)));
        assert_eq!(j["muster"], alt.as_str(), "es klingt noch das alte");
        assert_eq!(j["wartend"]["muster"], neu.as_str());
        assert_eq!(j["wartend"]["restTakte"], j["restTakte"]);
        let soll = (LAUFBEGINN + TAKT - 29_952) as f64 / TAKT as f64;
        let rest = j["restTakte"].as_f64().unwrap();
        assert!(
            (rest - soll).abs() < 0.002,
            "noch {rest} statt {soll} Takte"
        );
        let stand = w.stand();
        assert_eq!(stand["wartend"]["muster"], neu.as_str());
        assert!(
            stand.get("wartet").is_none() && stand.get("restTakte").is_none(),
            "das sagt nur die Antwort: {stand}"
        );

        w.schreibe(json!({"tat":"musterWahl","gewaehlt":neu,"spielt":neu,"kette":false}))
            .await;
        w.schreibe(w.kick(0, 2, 50)).await;
        w.schreibe(w.kick(1, 2, 51)).await;
        let stand = w.stand();
        assert_eq!(stand["muster"], alt.as_str(), "{stand}");
        assert_eq!(stand["wartend"]["muster"], neu.as_str(), "{stand}");

        gehoert.extend(w.planung.spiele_bis(LAUFBEGINN + 2 * TAKT - 500));
        assert_eq!(
            gehoert,
            [
                (LAUFBEGINN, 40),
                (LAUFBEGINN + TAKT / 2, 50),
                (LAUFBEGINN + TAKT, 41),
                (LAUFBEGINN + TAKT + TAKT / 2, 51),
            ]
        );
        w.grenze_gemeldet().await;
        let stand = w.stand();
        assert_eq!(stand["muster"], neu.as_str(), "{stand}");
        assert_eq!(stand["revision"], w.revision.as_str());
        assert_eq!((&stand["id"], &stand["sessionId"]), (&json!(0), &json!(0)));
        assert!(
            w.s.geraete_folger.offene_wahl(0).is_none(),
            "die Datei trägt die Wahl: Ab hier gilt sie"
        );

        w.schreibe(w.kick(1, 3, 52)).await;
        assert_eq!(
            w.planung.spiele_bis(LAUFBEGINN + 3 * TAKT - 500),
            [
                (LAUFBEGINN + 2 * TAKT, 41),
                (LAUFBEGINN + 2 * TAKT + TAKT / 2, 51),
                (LAUFBEGINN + 2 * TAKT + 3 * TAKT / 4, 52),
            ]
        );
    }

    /// Ersetzen, abbrechen, stoppen, durch denselben Empfang wie auf der Leitung. Und eine Wahl, die niemand sichert:
    /// Nach der Grenze springt eine Neuplanung nicht auf das Muster der Datei zurück.
    #[tokio::test]
    async fn ersetzen_abbrechen_und_stoppen_raeumen_den_wartenden_weg() {
        let mut w = Wechselstudio::neu("musterwechsel-abbruch");
        w.druecke(0, None).await;
        let mut gehoert = w.planung.spiele_bis(20_000);
        w.druecke(1, Some(1)).await;
        let j = w.druecke(2, Some(1)).await;
        assert_eq!(
            j["wartend"]["muster"],
            w.ids[2].0.as_str(),
            "der letzte gilt"
        );

        // Abbrechen heißt: das klingende noch einmal, ohne wechselTakte.
        let j = w.druecke(0, None).await;
        assert!(j.get("wartet").is_none() && j["wartend"].is_null(), "{j}");
        assert_eq!(j["muster"], w.ids[0].0.as_str());
        gehoert.extend(w.planung.spiele_bis(LAUFBEGINN + TAKT + 20_000));
        assert_eq!(gehoert, [(LAUFBEGINN, 40), (LAUFBEGINN + TAKT, 40)]);

        // Ungesichert über die Grenze: Die Datei nennt weiter Muster 1.
        w.druecke(1, Some(1)).await;
        let gehoert = w.planung.spiele_bis(LAUFBEGINN + 2 * TAKT + 20_000);
        assert_eq!(gehoert, [(LAUFBEGINN + 2 * TAKT, 41)]);
        w.grenze_gemeldet().await;
        w.schreibe(w.kick(0, 2, 50)).await;
        assert_eq!(w.stand()["muster"], w.ids[1].0.as_str());
        let gehoert = w.planung.spiele_bis(LAUFBEGINN + 3 * TAKT + 20_000);
        assert_eq!(gehoert, [(LAUFBEGINN + 3 * TAKT, 41)]);

        // Der Stopp: Es klingt nichts mehr, auch nicht das wartende, und es bleibt gewählt.
        let j = w.druecke(3, Some(1)).await;
        assert_eq!(j["wartet"], true, "{j}");
        let stopp = Command::SeqZeitlinieStopp {
            id: 99,
            seq_deck: None,
        };
        let halt = super::super::beantworte(&w.s, stopp);
        let halt = serde_json::to_value(w.s.melde_seq_zeitlinie(halt, 7, None)).unwrap();
        assert_eq!(
            (&halt["aktiv"], &halt["wartend"]),
            (&json!(false), &json!(null))
        );
        assert!(w.planung.spiele_bis(LAUFBEGINN + 5 * TAKT).is_empty());
        assert!(w.s.geraete_folger.wartet(0).is_none());
        let gewaehlt = w.s.geraete_folger.offene_wahl(0).unwrap();
        assert_eq!(
            Some(gewaehlt),
            Spielwahl::neu(Some(w.ids[3].0.clone()), Some(false))
        );
    }

    /// Der Stopp behält die Wahl, auch neben einem schnellen Begleiter: Fällt der Melder, wacht der Begleiter auf einem
    /// anderen Faden auf. Zwanzigmal warten und stoppen, jedes Mal bleibt das wartende Muster gewählt.
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn der_stopp_behaelt_die_wahl_auch_neben_dem_begleiter() {
        let mut w = Wechselstudio::neu("musterwechsel-wettlauf");
        let gewaehlt = Spielwahl::neu(Some(w.ids[3].0.clone()), Some(false));
        for runde in 0..20_u64 {
            let j = w.starte_im_lauf(0).await;
            assert_eq!(j["type"], "seqZeitlinie", "Runde {runde}: {j}");
            w.planung.spiele_bis(20_000 + runde * TAKT);
            let j = w.druecke(3, Some(1)).await;
            assert_eq!(j["wartet"], true, "Runde {runde}: {j}");
            let stopp = Command::SeqZeitlinieStopp {
                id: 99,
                seq_deck: None,
            };
            let halt = super::super::beantworte(&w.s, stopp);
            w.s.melde_seq_zeitlinie(halt, 7, None);
            assert_eq!(w.s.geraete_folger.offene_wahl(0), gewaehlt, "Runde {runde}");
        }
    }

    /// Warum die Reihenfolge im Stopp zählt: Meldet sich der Begleiter zuerst, während der Stand noch „spielend“ sagt, ist
    /// die Wahl mit dem Eintrag fort. Erst beenden, dann den Dienst: Sie bleibt, gleich was er danach meldet.
    #[test]
    fn erst_beenden_dann_faellt_der_melder() {
        let wahl = |muster: &str| Spielwahl::neu(Some(muster.into()), Some(false));
        let folger = || {
            let f = Folger::default();
            f.stelle_an(0, 7, "stueck", wahl("neu"), ("stueck".into(), wahl("alt")));
            f
        };
        let verkehrt = folger();
        assert!(verkehrt.warten_zu_ende(0, 7, false, true).is_none());
        verkehrt.warten_beenden(0);
        assert_eq!(verkehrt.offene_wahl(0), wahl("alt"), "Kontrolle");
        let richtig = folger();
        richtig.warten_beenden(0);
        assert!(richtig.warten_zu_ende(0, 7, false, true).is_none());
        assert_eq!(richtig.offene_wahl(0), wahl("neu"));
    }

    /// Ein anderer Wert als 0, 1, 2, 4, 8, 16 wird mit einem Satz abgewiesen, und es wartet niemand.
    #[tokio::test]
    async fn ein_ungueltiges_wechseltakte_sagt_ab() {
        let (s, _ring, _planung) = super::super::tests::zustand_mit_planung(64);
        for takte in [3, 5, 32] {
            let befehl = json!({"type":"seqZeitlinieAktivieren","id":5,"projekt":"x","nahtlos":true,
                "wechselTakte":takte});
            let befehl = serde_json::from_value(befehl).unwrap();
            let Err(absage) = super::super::nimm_aktivierung(&s, 7, befehl) else {
                panic!("{takte} Takte wurden angenommen");
            };
            let j = serde_json::to_value(absage).unwrap();
            assert_eq!((&j["type"], &j["id"]), (&json!("error"), &json!(5)));
            assert_eq!(
                j["message"],
                format!("wechselTakte ist 0, 1, 2, 4, 8 oder 16, nicht {takte}")
            );
        }
        assert!(s.geraete_folger.wartet(0).is_none());
    }
}
