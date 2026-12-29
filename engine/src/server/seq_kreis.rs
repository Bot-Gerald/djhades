//! `seqKreis`: Takte der klingenden Zeitlinie laufen rund, solange jemand an ihnen arbeitet.
//!
//! Kein Audiobefehl: Der Kreis lebt im Planungsfaden, und der Callback sieht nur einen Schleifenpunkt mehr.

use super::protocol::{ErrorCode, Event};
use super::state::AppState;
use super::ws::fehler;

/// `von` und `bis` in Ticks ab dem Anfang der Folge; fehlen beide, läuft das Stück weiter.
pub(super) fn setze(
    state: &AppState,
    id: u32,
    adresse: u8,
    von: Option<i64>,
    bis: Option<i64>,
) -> Event {
    if von.is_some() != bis.is_some() {
        let satz = "Ein Kreis braucht Anfang und Ende".to_string();
        return fehler(id, ErrorCode::BadRequest, satz);
    }
    let griff = state.audio();
    let Some(audio) = griff.as_ref() else {
        let satz = state.audio_fehler.clone();
        let satz = satz.unwrap_or_else(|| "Audio-Ausgabe läuft nicht".to_string());
        return fehler(id, ErrorCode::KeinAudio, satz);
    };
    match audio.setze_kreis(adresse, von.zip(bis)) {
        Ok(()) => Event::Ok { id },
        Err(grund) => fehler(id, ErrorCode::BadRequest, grund.to_string()),
    }
}
