//! Nachprüfung nach RecStop; der Steuerpfad wartet nur auf das Writerende.
use super::protocol::Event;
use super::state::AppState;
use crate::aufnahme::{Pruefauftrag, pruefe_geschlossen};
use crate::ressourcen::{Bedarf, Jobklasse};

pub(super) fn starte(state: &AppState, aufnahme_id: u64, auftraege: Vec<Pruefauftrag>) {
    let meldungen = state.exporte().clone();
    let haushalt = state.ressourcen().clone();
    let runtime = match tokio::runtime::Handle::try_current() {
        Ok(runtime) => runtime,
        Err(e) => {
            for auftrag in auftraege {
                meldungen.melde_an_alle(ereignis(
                    aufnahme_id,
                    &auftrag,
                    Err(format!("Aufnahmeprüfung nicht gestartet: {e}")),
                ));
            }
            return;
        }
    };
    runtime.spawn(async move {
        for auftrag in auftraege {
            let datei = auftrag
                .dateien
                .first()
                .map(|p| p.display().to_string())
                .unwrap_or_default();
            let bedarf = Bedarf {
                klasse: Jobklasse::Analyse,
                cpu_einheiten: 1,
                io_einheiten: 1,
                bytes_spitze: 16 * 1024 * 1024,
                bytes_ergebnis_max: 0,
                ergebnis: None,
                absicht: None,
            };
            let ergebnis = haushalt
                .ausfuehren(bedarf, move |schein| {
                    Ok::<_, String>(pruefe_geschlossen(&auftrag, &mut || {
                        schein.soll_abbrechen()
                    }))
                })
                .await
                .map_err(|e| format!("Aufnahmeprüfung nicht abgeschlossen: {e}"))
                .and_then(|e| e);
            meldungen.melde_an_alle(befund(aufnahme_id, datei, ergebnis));
        }
    });
}

fn ereignis(aufnahme_id: u64, auftrag: &Pruefauftrag, ergebnis: Result<u64, String>) -> Event {
    let datei = auftrag
        .dateien
        .first()
        .map(|p| p.display().to_string())
        .unwrap_or_default();
    befund(aufnahme_id, datei, ergebnis)
}

fn befund(aufnahme_id: u64, datei: String, ergebnis: Result<u64, String>) -> Event {
    let (ok, frames, grund) = match ergebnis {
        Ok(frames) => (true, Some(frames), None),
        Err(grund) => (false, None, Some(grund)),
    };
    Event::AufnahmeGeprueft {
        aufnahme_id,
        datei,
        ok,
        grund,
        frames,
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn aufnahmepruefung_draht_ist_additiv_und_nennt_fehler_oder_frames() {
        let gut = serde_json::to_value(befund(42, "take.wav".into(), Ok(960))).unwrap();
        assert_eq!(
            gut,
            serde_json::json!({"type":"aufnahmeGeprueft", "aufnahmeId":42, "datei":"take.wav", "ok":true, "frames":960})
        );
        let schlecht =
            serde_json::to_value(befund(42, "take.wav".into(), Err("abgeschnitten".into())))
                .unwrap();
        assert_eq!(schlecht["ok"], false);
        assert_eq!(schlecht["grund"], "abgeschnitten");
        assert!(schlecht.get("frames").is_none());
        assert_eq!(super::super::PROTOCOL_VERSION, 5);
    }
}
