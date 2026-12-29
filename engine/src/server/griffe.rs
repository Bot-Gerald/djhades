//! Die Griffe im Steuerpfad: woher der Takt kommt, wer einen Griff hält und was im Bericht steht.
//!
//! Der Klang entsteht in `audio/dsp/griffe.rs`. Hier wird nur gefragt und gemerkt; nichts davon läuft im Callback.

use std::sync::atomic::{AtomicU32, Ordering};

use serde::Serialize;

use super::state::AppState;
use crate::audio::{AudioHandle, GRIFFE, Griff, GriffOrt};
use crate::commands::AudioBefehl;
use crate::deck::DeckId;

/// Welche Sitzung welchen Griff hält, 0: niemand (oder ein Aufrufer ohne Sitzung).
#[derive(Debug)]
pub struct Griffhalter([[AtomicU32; GRIFFE]; 2]);

impl Griffhalter {
    pub fn neu() -> Self {
        Self([const { [const { AtomicU32::new(0) }; GRIFFE] }; 2])
    }

    /// Erst rufen, wenn der Befehl im Ring liegt.
    pub fn setze(&self, ort: GriffOrt, griff: Griff, an: bool) {
        let sitzung = match (an, super::urheber::jetzt()) {
            (true, super::urheber::Urheber::Sitzung(s)) => s,
            _ => 0,
        };
        self.0[ort.index()][griff as usize].store(sitzung, Ordering::SeqCst);
    }

    /// Was diese Sitzung hält — für das Loslassen beim Verbindungsabriss.
    pub fn gehalten_von(&self, sitzung: u32) -> Vec<(GriffOrt, Griff)> {
        if sitzung == 0 {
            return Vec::new();
        }
        GriffOrt::ALLE
            .into_iter()
            .flat_map(|ort| Griff::ALLE.into_iter().map(move |griff| (ort, griff)))
            .filter(|(ort, griff)| {
                self.0[ort.index()][*griff as usize].load(Ordering::SeqCst) == sitzung
            })
            .collect()
    }
}

/// Die Griffe, die gerade gehalten (oder für den nächsten Schlag bestellt) sind, je Ort.
#[derive(Debug, Clone, Default, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct GriffBericht {
    pub studio: Vec<Griff>,
    pub pult: Vec<Griff>,
    /// Wo der Drop steht, nur solange ihn jemand hält oder er landet.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub studio_drop: Option<DropBericht>,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub pult_drop: Option<DropBericht>,
}

/// Der Drop an einem Ort, für die Anzeige.
#[derive(Debug, Clone, PartialEq, Serialize)]
#[serde(rename_all = "camelCase")]
pub struct DropBericht {
    pub schlaege: f32,
    pub schlag_s: f32,
    #[serde(skip_serializing_if = "Option::is_none")]
    pub eins_s: Option<f32>,
}

impl GriffBericht {
    pub fn ist_leer(&self) -> bool {
        self.studio.is_empty() && self.pult.is_empty()
    }

    pub fn aus(handle: &AudioHandle) -> Self {
        Self {
            studio: gehalten(handle, GriffOrt::Studio),
            pult: gehalten(handle, GriffOrt::Pult),
            studio_drop: dropbericht(handle, GriffOrt::Studio),
            pult_drop: dropbericht(handle, GriffOrt::Pult),
        }
    }
}

fn dropbericht(handle: &AudioHandle, ort: GriffOrt) -> Option<DropBericht> {
    let t = handle.telemetrie();
    if t.griffe[ort.index()].load(Ordering::Relaxed) >> (Griff::Drop as u32) & 1 == 0 {
        return None;
    }
    let [schlaege, schlag_s, eins_s] =
        [0, 1, 2].map(|i| f32::from_bits(t.drop[ort.index()][i].load(Ordering::Relaxed)));
    // Die Maske steht einen Augenblick vor den Werten: Ein Schlag ohne Länge ist noch keiner.
    (schlaege.is_finite() && schlag_s > 0.0).then(|| DropBericht {
        schlaege,
        schlag_s,
        eins_s: eins_s.is_finite().then_some(eins_s),
    })
}

fn gehalten(handle: &AudioHandle, ort: GriffOrt) -> Vec<Griff> {
    let maske = handle.telemetrie().griffe[ort.index()].load(Ordering::Relaxed);
    Griff::ALLE
        .into_iter()
        .filter(|g| maske >> (*g as u32) & 1 != 0)
        .collect()
}

/// Ab hier gilt ein Deck als zu hören: −60 dBFS in der Summe.
const HOERBAR: f32 = 0.001;

/// Der Takt, in dem ein Druck an diesem Ort rechnet — ein Befehl, der vor dem Druck in den Ring geht.
///
/// Am Pult gilt das laufende Deck mit Beatgrid, das man hört: der Taktgeber, solange er selbst zu hören ist, sonst das lauteste
/// hinter Fader und Crossfader. Ein Deck, das nur im Kopfhörer läuft, zählt erst, wenn die Summe schweigt.
pub fn takt(state: &AppState, ort: GriffOrt, griff: Griff) -> Option<AudioBefehl> {
    let klingt = |handle: &AudioHandle| {
        handle.telemetrie().griffe[ort.index()].load(Ordering::Relaxed) >> (griff as u32) & 1 != 0
    };
    if state.audio().as_ref().is_none_or(klingt) {
        return None;
    }
    takt_jetzt(state, ort)
}

/// Der Takt von jetzt, auch wenn ein Griff schon klingt: Der Drop liest ihn beim Loslassen noch einmal, denn in vier Takten kann
/// das Stück schneller geworden oder neu gestartet sein.
pub fn takt_jetzt(state: &AppState, ort: GriffOrt) -> Option<AudioBefehl> {
    let frei = AudioBefehl::GriffTaktFrei {
        ort,
        bpm: state.loop_zeitbasis().1 as f32,
    };
    let sync_master = state.sync_master();
    // Vor dem Griff der Ausgabe gelesen, wie das Gesamttempo darüber: Unter ihm wartet niemand auf ein anderes Schloss als nötig.
    let kanal_des_stuecks = state.mischung().seq_ziel.and_then(DeckId::neu);
    let audio = state.audio();
    let handle = audio.as_ref()?;
    let t = handle.telemetrie();
    let zeitlinie = handle
        .ereignisstand()
        .and_then(|s| s.positionen.last().copied().flatten());
    if ort == GriffOrt::Pult {
        let laeuft = |d: &DeckId| t.decks[d.index()].laeuft.load(Ordering::Relaxed);
        // Der Pegel ist hinter dem Fader gemessen, aber vor dem Crossfader.
        let hoerbar = |d: DeckId| {
            let deck = &t.decks[d.index()];
            deck.spitze() * deck.kanal_wirksam().map_or(1.0, |(_, xfade, _)| xfade)
        };
        // Ein Kanal, der das Stück führt, spielt das Stück und nicht seinen Titel: Sein Pegel ist der des Stücks.
        let mit_stueck = kanal_des_stuecks
            .filter(|_| zeitlinie.is_some() || t.seq_laeuft.load(Ordering::Relaxed));
        let mut wahl: Option<(f32, DeckId, (f64, f64))> = None;
        for d in sync_master.into_iter().chain(DeckId::alle()).filter(laeuft) {
            if mit_stueck == Some(d) {
                continue;
            }
            let Some(grid) = state.beatgrid(d) else {
                continue;
            };
            let mut laut = hoerbar(d);
            if laut > HOERBAR && sync_master == Some(d) {
                laut = f32::INFINITY;
            }
            // Bei Gleichstand gilt das erste, also auch in der Stille der Taktgeber.
            if wahl.is_none_or(|(bisher, ..)| laut > bisher) {
                wahl = Some((laut, d, grid));
            }
        }
        // Lauter als jeder Titel gibt das Stück den Takt, mit der Eins seiner eigenen Zeitlinie (unten).
        let stueck = mit_stueck.map_or(0.0, hoerbar);
        if let Some((laut, deck, (anker_s, intervall_s))) = wahl
            && (stueck <= HOERBAR || laut >= stueck)
        {
            return Some(AudioBefehl::GriffTaktDeck {
                ort,
                deck,
                anker_s: anker_s as f32,
                intervall_s: intervall_s as f32,
            });
        }
    }
    let rate = f64::from(t.abtastrate.load(Ordering::Relaxed));
    let bpm = f64::from(t.seq_bpm());
    if bpm.is_finite()
        && bpm > 0.0
        && rate > 0.0
        && let Some(p) = zeitlinie
    {
        return Some(AudioBefehl::GriffTaktFrame {
            ort,
            frame: p.geraeteframe,
            lage: p.position.quarters().rem_euclid(4.0) as f32,
            schlag_frames: (rate * 60.0 / bpm) as f32,
        });
    }
    if t.seq_laeuft.load(Ordering::Relaxed) {
        return Some(AudioBefehl::GriffTaktSequenzer(ort));
    }
    Some(frei)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Am Pult gibt den Takt, was man hört.
    #[test]
    fn griff_takt_am_pult_kommt_von_dem_deck_das_man_hoert() {
        let (s, _ring) = super::super::ws::tests::zustand_mit_ring(4);
        let (a, b) = (DeckId::A, DeckId::B);
        s.setze_beatgrid(a, Some((0.1, 0.5)));
        s.setze_beatgrid(b, Some((0.2, 0.5)));
        let stelle = |d: DeckId, laeuft: bool, spitze: f32, xfade: f32| {
            let audio = s.audio();
            let deck = &audio.as_ref().expect("Ausgabe").telemetrie().decks[d.index()];
            deck.laeuft.store(laeuft, Ordering::Relaxed);
            deck.setze_pegel(spitze, spitze, spitze);
            deck.setze_kanal_wirksam(1.0, xfade, 0.0);
        };
        let taktgeber = || match takt_jetzt(&s, GriffOrt::Pult) {
            Some(AudioBefehl::GriffTaktDeck { deck, .. }) => Some(deck),
            _ => None,
        };
        stelle(a, true, 0.8, 0.0);
        stelle(b, true, 0.3, 1.0);
        assert_eq!(taktgeber(), Some(b), "A läuft nur im Kopfhörer");
        stelle(a, true, 0.8, 1.0);
        assert_eq!(taktgeber(), Some(a), "beide in der Summe: das lautere");
        s.setze_sync_master(Some(b));
        assert_eq!(taktgeber(), Some(b), "der Taktgeber geht vor");
        stelle(b, true, 0.3, 0.0);
        assert_eq!(taktgeber(), Some(a), "aber nur, solange man ihn hört");
        stelle(a, true, 0.0, 1.0);
        assert_eq!(taktgeber(), Some(b), "in der Stille wieder er");
        stelle(b, false, 0.0, 1.0);
        assert_eq!(taktgeber(), Some(a), "ein stehendes Deck gibt keinen Takt");
    }

    /// Liegt das Stück auf einem Kanal, gibt es den Takt, solange man es lauter hört als jeden Titel. Ohne das schlüge ein Drop am
    /// Pult auf der Eins eines Titels ein, der längst weggeblendet ist.
    #[test]
    fn griff_takt_am_pult_kommt_vom_stueck_auf_dem_kanal_den_man_hoert() {
        let (s, _ring) = super::super::ws::tests::zustand_mit_ring(4);
        let (a, b) = (DeckId::A, DeckId::B);
        s.setze_beatgrid(a, Some((0.1, 0.5)));
        s.spiegle(|m| m.seq_ziel = Some(b.index() as u8));
        let stelle = |d: DeckId, laeuft: bool, spitze: f32, xfade: f32| {
            let audio = s.audio();
            let deck = &audio.as_ref().expect("Ausgabe").telemetrie().decks[d.index()];
            deck.laeuft.store(laeuft, Ordering::Relaxed);
            deck.setze_pegel(spitze, spitze, spitze);
            deck.setze_kanal_wirksam(1.0, xfade, 0.0);
        };
        let sequenzer = |an: bool| {
            let audio = s.audio();
            let t = audio.as_ref().expect("Ausgabe").telemetrie();
            t.seq_laeuft.store(an, Ordering::Relaxed);
        };
        let vom_deck = || {
            matches!(
                takt_jetzt(&s, GriffOrt::Pult),
                Some(AudioBefehl::GriffTaktDeck { .. })
            )
        };
        // Der Titel auf A läuft weggeblendet, zu hören ist das Stück auf B.
        stelle(a, true, 0.8, 0.0);
        stelle(b, false, 0.6, 1.0);
        sequenzer(true);
        assert!(matches!(
            takt_jetzt(&s, GriffOrt::Pult),
            Some(AudioBefehl::GriffTaktSequenzer(GriffOrt::Pult))
        ));
        // Der Titel ist lauter: Dann gilt seine Eins.
        stelle(a, true, 0.8, 1.0);
        assert!(vom_deck());
        // Das Stück steht, sein Hall klingt noch: Auch dann gilt der Titel.
        stelle(a, true, 0.8, 0.0);
        sequenzer(false);
        assert!(vom_deck());
    }
}
