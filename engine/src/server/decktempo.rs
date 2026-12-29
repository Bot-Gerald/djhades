//! Ausdrueckliche Tempoquelle eines geladenen Decks, getrennt von der Analyse.

use serde::{Deserialize, Serialize};

use super::protocol::{AnalyseInfo, ErrorCode, Event};
use super::state::AppState;
use crate::commands::AudioBefehl;
use crate::deck::DeckId;

#[derive(Debug, Clone, Copy, Default, Deserialize, Serialize, PartialEq, Eq)]
#[serde(rename_all = "camelCase")]
pub enum Tempoart {
    #[default]
    Manuell,
    Tap,
    /// Aus dem Projekt einer Übergabe: gewusst, nicht geschätzt. Nur die Engine vergibt sie.
    #[serde(skip_deserializing)]
    Projekt,
}

#[derive(Debug, Clone, Copy, Serialize, PartialEq)]
#[serde(rename_all = "camelCase")]
pub struct DeckTempo {
    pub art: Tempoart,
    pub bpm: f64,
    pub anchor_s: f64,
}

impl DeckTempo {
    /// `None` stellt die unveraenderte Originalanalyse wieder her.
    pub fn pruefe(
        bpm: Option<f64>,
        anchor_s: f64,
        dauer_s: f64,
        art: Tempoart,
    ) -> Result<Option<Self>, &'static str> {
        let Some(bpm) = bpm else { return Ok(None) };
        if !bpm.is_finite() || !(20.0..=400.0).contains(&bpm) {
            return Err("Das Quelltempo muss zwischen 20 und 400 BPM liegen");
        }
        if !dauer_s.is_finite() || dauer_s <= 0.0 {
            return Err("Dieses Deck hat keinen abspielbaren Track");
        }
        if !anchor_s.is_finite() || anchor_s < 0.0 || anchor_s >= dauer_s {
            return Err("Der erste Schlag muss innerhalb des Tracks liegen");
        }
        Ok(Some(Self { art, bpm, anchor_s }))
    }

    pub fn raster(self) -> (f64, f64) {
        (self.anchor_s, 60.0 / self.bpm)
    }
}

/// Der gleiche Ursprung wie beim Laden; ein manueller Takt erfindet keine
/// Analyse-Konfidenz, Tonart oder erkannte Beats.
pub fn analyseraster(analyse: Option<&AnalyseInfo>) -> Option<(f64, f64)> {
    let a = analyse?;
    if !a.staerke.is_finite() || a.staerke < 0.12 {
        return None;
    }
    let grid = crate::analyze::Beatgrid {
        anchor_s: a.anchor_s,
        interval_s: a.interval_s,
        beats_per_bar: a.beats_per_bar,
        downbeat_index: a.downbeat_index,
    };
    Some((grid.downbeat_s()?, a.interval_s))
}

/// Kurze Steuertransaktion im gleichen Schloss wie Laden, Sync und
/// Geraetewechsel. Die Analyse und die unveraenderte Audiodatei bleiben erhalten.
pub fn setze(
    state: &AppState,
    id: u32,
    deck: DeckId,
    quelle_version: u64,
    bpm: Option<f64>,
    anchor_s: f64,
    art: Tempoart,
) -> Event {
    let fehler = |code, message: &str| Event::Error {
        id: Some(id),
        code,
        message: message.to_string(),
    };
    state.in_audio_spiegel_folge(|| {
        if deck.index() >= state.aktive_kanaele() {
            return fehler(ErrorCode::BadRequest, "Dieses Deck ist nicht aktiv");
        }
        let Some(mut info) = state.track_info(deck) else {
            return fehler(
                ErrorCode::BadRequest,
                "Zuerst einen Track in dieses Deck laden",
            );
        };
        // Die geladene Quelle ist die Identitaet. Die Lade-ABSICHT zaehlt
        // auch bei fehlgeschlagenen Versuchen hoch; sie darf den weiterhin
        // sichtbaren alten Track danach nicht dauerhaft unbedienbar machen.
        if quelle_version != info.generation {
            return fehler(
                ErrorCode::Verworfen,
                "Der Track wurde inzwischen gewechselt. Tempoanzeige erneut oeffnen.",
            );
        }
        let quelle = match DeckTempo::pruefe(bpm, anchor_s, info.dauer_s, art) {
            Ok(q) => q,
            Err(text) => return fehler(ErrorCode::BadRequest, text),
        };
        let grid = quelle
            .map(DeckTempo::raster)
            .or_else(|| analyseraster(info.analyse.as_ref()));
        // Nur ein alter Nudge oder eine ausdrueckliche Kopplung braucht einen
        // Pitchbefehl. Sonst darf verzoegerte Telemetrie einen gerade erst
        // eingereihten Hand-Pitch nicht mit dem vorigen Wert ueberschreiben.
        let mut pitch = state.sync_grundpitch(deck);
        let ziel = state.mischung().tempo_bpm;
        if state.folgt_tempo(deck) && ziel > 0.0 {
            match super::ws::kopplung_mit_beatgrid(deck, grid, ziel) {
                super::ws::Kopplung::Faktor(faktor) => pitch = Some(faktor),
                super::ws::Kopplung::ZuWeit(text) => return fehler(ErrorCode::BadRequest, &text),
                super::ws::Kopplung::Aussen => {}
            }
        } else if state.sync_dauer(deck)
            && let Some(master) = state.sync_master().filter(|m| *m != deck)
            && let Some(masterlage) = state.beatlage_fuer_tempo(master)
            && let Some((anker_s, intervall_s)) = grid
        {
            let neue_lage = super::sync::Beatlage {
                position_s: 0.0,
                anker_s,
                intervall_s,
                pitch: pitch.unwrap_or_else(|| state.deck_pitch(deck)),
            };
            pitch = match super::sync::tempo_faktor(&masterlage, &neue_lage) {
                Ok(faktor) => Some(faktor),
                Err(e) => return fehler(ErrorCode::BadRequest, e.klartext()),
            };
        }
        let griff = state.audio();
        let Some(audio) = griff.as_ref() else {
            return fehler(ErrorCode::KeinAudio, "Audio-Ausgabe laeuft nicht");
        };
        // Einheitlich F -> A -> B. Die Spiegelfolge hält den geladenen Inhalt während der
        // Vorbereitung stabil; eine neue Ladeabsicht darf bis zur kurzen Sendetransaktion
        // entstehen.
        let _belegung = state.deck_belegung(deck);
        if pitch.is_some_and(|p| !audio.sende(AudioBefehl::DeckPitch(deck, p))) {
            return fehler(
                ErrorCode::Ueberlastet,
                "Befehlspuffer voll, Tempoquelle nicht uebernommen",
            );
        }
        if let Some(pitch) = pitch {
            state.setze_deck_pitch_ziel(deck, pitch);
        }
        state.beende_korrektur(deck);
        state.setze_beatgrid(deck, grid);
        info.tempo_quelle = quelle;
        state.setze_track_info(deck, Some(info.clone()));
        Event::TrackLoaded {
            id,
            deck,
            track: info,
        }
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn nur_die_engine_nennt_ein_tempo_aus_dem_projekt() {
        assert_eq!(
            serde_json::to_string(&Tempoart::Projekt).unwrap(),
            r#""projekt""#
        );
        assert!(serde_json::from_str::<Tempoart>(r#""projekt""#).is_err());
        assert_eq!(
            serde_json::from_str::<Tempoart>(r#""tap""#).unwrap(),
            Tempoart::Tap
        );
    }

    #[test]
    fn manuelle_und_getappte_quellen_bilden_denselben_zeitvertrag() {
        for art in [Tempoart::Manuell, Tempoart::Tap] {
            for bpm in [20.0, 128.0, 175.0, 400.0] {
                let q = DeckTempo::pruefe(Some(bpm), 0.125, 16.0, art)
                    .unwrap()
                    .unwrap();
                assert_eq!(q.art, art);
                assert_eq!(q.raster(), (0.125, 60.0 / bpm));
            }
        }
    }

    #[test]
    fn quelle_lehnt_unendliche_werte_und_anker_ausserhalb_ab() {
        for bpm in [f64::NAN, f64::INFINITY, -1.0, 0.0, 19.99, 400.01] {
            assert!(DeckTempo::pruefe(Some(bpm), 0.0, 16.0, Tempoart::Manuell).is_err());
        }
        for anker in [f64::NAN, f64::INFINITY, -0.001, 16.0, 17.0] {
            assert!(DeckTempo::pruefe(Some(120.0), anker, 16.0, Tempoart::Tap).is_err());
        }
        assert!(DeckTempo::pruefe(Some(120.0), 0.0, 0.0, Tempoart::Tap).is_err());
    }

    #[test]
    fn analyse_wiederherstellen_erfindet_kein_tempo() {
        assert_eq!(DeckTempo::pruefe(None, 0.0, 16.0, Tempoart::Tap), Ok(None));
        assert_eq!(analyseraster(None), None);
    }

    #[test]
    fn analyseraster_bewahrt_den_echten_gefalteten_downbeat() {
        let mut a = AnalyseInfo {
            bpm: 120.0,
            bpm_gefaltet: 120.0,
            anchor_s: -16.25,
            interval_s: 0.5,
            beats_per_bar: 4,
            downbeat_index: 1,
            oktav_kandidaten: [60.0, 240.0],
            residuen_ms: 0.0,
            beats: 32,
            nicht_konstant: false,
            staerke: 0.8,
            oktav_verdacht: false,
            tonart: None,
            dauer_ms: 0,
        };
        assert_eq!(analyseraster(Some(&a)), Some((0.25, 0.5)));
        a.anchor_s = 101.75;
        assert_eq!(analyseraster(Some(&a)), Some((0.25, 0.5)));
        for staerke in [f64::NAN, f64::INFINITY, 0.0, 0.119] {
            a.staerke = staerke;
            assert_eq!(analyseraster(Some(&a)), None);
        }
        a.staerke = 0.12;
        for interval in [f64::NAN, f64::INFINITY, 0.0, -0.5] {
            a.interval_s = interval;
            assert_eq!(analyseraster(Some(&a)), None);
        }
        a.interval_s = 0.5;
        a.anchor_s = f64::NAN;
        assert_eq!(analyseraster(Some(&a)), None);
    }
}
