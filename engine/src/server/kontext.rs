//! Lesender Wiederanlauf einer Oberfläche, ausschließlich Steuerpfad.

use super::protocol::Event;
use super::state::AppState;

pub(super) fn lesen(state: &AppState, id: u32) -> Event {
    // Der Watchgriff wird vor dem Lesen abonniert. Das ist ein aktueller Stand,
    // kein alter Snapshot aus dem Browser und kein erneutes Ausführen von Befehlen.
    let zeitlinien = state.seq_zeitlinien_abonnieren();
    let mut ereignisse: Vec<Event> = zeitlinien
        .borrow()
        .iter()
        .flatten()
        .cloned()
        .map(|mut e| {
            if let Event::SeqZeitlinie { id, session_id, .. } = &mut e {
                *id = 0;
                *session_id = None;
            }
            e
        })
        .collect();
    ereignisse.extend(
        state
            .track_infos()
            .into_iter()
            .map(|(deck, track)| Event::TrackLoaded { id: 0, deck, track }),
    );
    // Der normale Status enthält auch leere Decks, Geräte und laufende Exportjobs. Er
    // bleibt optional, wie im Statuspfad ohne Audiohandle.
    if let Some(status) = state.status() {
        ereignisse.push(status.zu_ereignis());
    }
    Event::Kontext { id, ereignisse }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn lesebefehl_ist_additiv_und_behaelt_seine_nummer() {
        let befehl: super::super::protocol::Command =
            serde_json::from_str(r#"{"type":"kontextLesen","id":71}"#).unwrap();
        assert_eq!(befehl.id(), 71);
        assert_eq!(super::super::protocol::PROTOCOL_VERSION, 5);
    }

    #[test]
    fn wiederholtes_lesen_aendert_weder_tracks_noch_projektbindungen() {
        let state = AppState::mit_audio("127.0.0.1:7998", None, None, true).unwrap();
        let vorher = state.track_stand();
        let erster = serde_json::to_value(lesen(&state, 71)).unwrap();
        let zweiter = serde_json::to_value(lesen(&state, 71)).unwrap();
        assert_eq!(erster, zweiter);
        assert_eq!(erster["type"], "kontext");
        assert_eq!(erster["id"], 71);
        assert_eq!(state.track_stand(), vorher);
    }

    #[test]
    fn trackinfo_wird_ohne_erneutes_laden_nachgeliefert() {
        use super::super::protocol::TrackInfo;
        use crate::deck::DeckId;

        let state = AppState::mit_audio("127.0.0.1:7998", None, None, true).unwrap();
        state.setze_track_info(
            DeckId::B,
            Some(TrackInfo {
                generation: 4,
                tempo_quelle: None,
                name: "Bass.wav".into(),
                dauer_s: 1.0,
                abtastrate: 48000,
                kanaele: 2,
                frames: 48000,
                enc_delay: 0,
                enc_padding: 0,
                ladedauer_ms: 1,
                speicher_mib: 0.0,
                wellenform_url: "/wellenform/b?v=4".into(),
                wellenform_stride: 480,
                wellenform_buckets: 100,
                wellenform_ms: 1,
                analyse: None,
                analyse_fenster_s: None,
                dekodier_hinweis: None,
            }),
        );
        let vorher = state.track_stand();
        let antwort = serde_json::to_value(lesen(&state, 72)).unwrap();
        let t = &antwort["ereignisse"][0];
        assert_eq!(t["type"], "trackLoaded");
        assert_eq!(t["deck"], "b");
        assert_eq!(t["id"], 0);
        assert_eq!(t["track"]["generation"], 4);
        assert_eq!(t["track"]["name"], "Bass.wav");
        assert_eq!(state.track_stand(), vorher);
    }

    #[test]
    fn projektbindung_behaelt_quellrevision_aber_keine_fremde_befehlsquittung() {
        let state = AppState::mit_audio("127.0.0.1:7998", None, None, true).unwrap();
        state.melde_seq_zeitlinie(
            Event::SeqZeitlinie {
                id: 13,
                transport_revision: 0,
                session_id: None,
                projekt: None,
                revision: Some("r3".into()),
                muster: Some("m2".into()),
                stream_epoche: 9,
                zeitlinien_epoche: Some(2),
                aktiv: true,
                spielend: true,
                adresse: 255,
                quelle: "globalSequencer",
                spuren: 2,
                ereignisse: 8,
                stand: super::super::protocol::EreignisStatus {
                    stream_epoche: 9,
                    geraeteframe: 0,
                    plan_unterlaeufe: 0,
                    spaete_ereignisse: 0,
                    rueckgabe_parkierungen: 0,
                    planungsfehler: 0,
                    vorgefuellte_pakete: 3,
                    dienst_beendet: false,
                },
                folgen: false,
                hinweise: Vec::new(),
                wartend: None,
                wartet: false,
                rest_takte: None,
            },
            42,
            Some("Set".into()),
        );
        let antwort = serde_json::to_value(lesen(&state, 73)).unwrap();
        let b = &antwort["ereignisse"][0];
        assert_eq!(b["projekt"], "Set");
        assert_eq!(b["revision"], "r3");
        assert_eq!(b["muster"], "m2");
        assert_eq!(b["transportRevision"], 1);
        assert_eq!(b["id"], 0);
        assert!(b.get("sessionId").is_none());
        let watch = state.seq_zeitlinien_abonnieren();
        assert!(matches!(
            &watch.borrow()[0],
            Some(Event::SeqZeitlinie {
                id: 13,
                session_id: Some(42),
                ..
            })
        ));
    }
}
