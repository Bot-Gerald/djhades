use super::AppState;
use super::protocol::{DateivorschauBericht, ErrorCode, Event};
use crate::audio::masterauftrag::MasterSchnappschuss;
use crate::audio::{
    DATEIVORSCHAU_MAX_BYTES, DateivorschauSpieler, DateivorschauStatus, EreignisAuftrag,
};
use crate::decode::TrackPuffer;
use crate::projekt::ObjectId;
use crate::ressourcen::broker::Erzeugt;
use crate::ressourcen::{
    Absicht, Bedarf, Jobklasse, Laufschein, Quellschluessel, RessourcenLeihe, Ressourcenart,
    Ressourcenschluessel,
};
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};

static JOBNUMMER: AtomicU64 = AtomicU64::new(0);
fn neue_nummer() -> Result<u64, String> {
    JOBNUMMER
        .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_add(1))
        .map(|n| n + 1)
        .map_err(|_| "Vorhörauftragsnummern sind erschöpft".into())
}
#[derive(Debug, Clone, Copy)]
pub(crate) struct VorhoerAbsicht {
    pub generation: u64,
    pub job_nummer: u64,
    pub abtastrate: u32,
    pub ereignis_auftrag: EreignisAuftrag,
    /// Eine neue Fassung dessen, was gerade klingt: an derselben Stelle weiter statt von vorn.
    pub fortsetzen: bool,
    /// Aus dem Studio vorgehört: Dann gilt dessen Hörpegel.
    pub studio: bool,
}
impl VorhoerAbsicht {
    pub fn auftrag_id(self) -> ObjectId {
        ObjectId(format!(
            "vorhoeren:{}:{}",
            std::process::id(),
            self.job_nummer
        ))
    }
}
#[derive(Debug, Default)]
pub(super) struct VorhoerSpiegel {
    generation: u64,
    angenommen: Option<Angenommen>,
    aufraeum_nummer: u64,
}
#[derive(Debug)]
struct Angenommen {
    absicht: VorhoerAbsicht,
    name: String,
    master_auftrag: Option<MasterSchnappschuss>,
    status: Arc<DateivorschauStatus>,
}

/// Bereits beim Befehlseingang; Geräte- und Stopreihenfolge werden nicht im Worker neu erfunden.
pub(crate) fn reserviere(state: &AppState) -> Result<VorhoerAbsicht, String> {
    state.in_audio_spiegel_folge(|| {
        let griff = state.audio();
        let audio = griff.as_ref().ok_or("Audio-Ausgabe läuft nicht")?;
        let ereignis_auftrag = audio
            .reserviere_ereignisauftrag()
            .map_err(|e| e.to_string())?;
        // Der Abbruchzaun muss vor dem neuen Job liegen. Der Broker merkt
        // den alten Ergebnisschlüssel auch nach dessen Workerende; dieselbe
        // Generation mit einem neuen Schlüssel ist zu Recht unvereinbar.
        let abbruch_generation = neue_nummer()?;
        let generation = neue_nummer()?;
        state
            .dateivorschau
            .lock()
            .map_err(|_| "Vorhörzustand nicht lesbar")?
            .generation = generation;
        let _ = state.ressourcen().absicht_verwerfen(Absicht {
            bereich: "dateivorschau".into(),
            generation: abbruch_generation,
        });
        Ok(VorhoerAbsicht {
            generation,
            job_nummer: generation,
            abtastrate: audio.abtastrate,
            ereignis_auftrag,
            fortsetzen: false,
            studio: false,
        })
    })
}
pub(crate) fn pruefe(state: &AppState, a: VorhoerAbsicht) -> Result<(), String> {
    if state
        .dateivorschau
        .lock()
        .map_err(|_| "Vorhörzustand nicht lesbar")?
        .generation
        != a.generation
    {
        return Err("Vorhörauftrag wurde durch eine neuere Auswahl oder Stop ersetzt".into());
    }
    let griff = state.audio();
    let audio = griff.as_ref().ok_or("Audio-Ausgabe läuft nicht")?;
    audio
        .pruefe_ereignisauftrag(a.ereignis_auftrag)
        .map_err(|e| e.to_string())?;
    if audio.abtastrate != a.abtastrate {
        return Err("Audiogerät wurde während des Vorhörens gewechselt".into());
    }
    Ok(())
}
/// Unikat je Auftrag: keine Cachegleichheit ohne vollständige Instrument-/Quell-/Mastersemantik.
pub(crate) async fn bereite_pcm<F>(
    state: &Arc<AppState>,
    a: VorhoerAbsicht,
    arbeit: F,
) -> Result<RessourcenLeihe<crate::audio::GeprueftesVorhoerPcm>, String>
where
    F: FnOnce(&Laufschein) -> Result<TrackPuffer, String> + Send + 'static,
{
    bereite_pcm_mit_spitze(state, a, crate::schnitt::EXPORT_JOB_MAX_BYTES, arbeit).await
}
pub(crate) async fn bereite_pcm_mit_spitze<F>(
    state: &Arc<AppState>,
    a: VorhoerAbsicht,
    bytes_spitze: u64,
    arbeit: F,
) -> Result<RessourcenLeihe<crate::audio::GeprueftesVorhoerPcm>, String>
where
    F: FnOnce(&Laufschein) -> Result<TrackPuffer, String> + Send + 'static,
{
    if bytes_spitze < DATEIVORSCHAU_MAX_BYTES as u64 {
        return Err("Vorhörspitze ist kleiner als das Ergebnisbudget".into());
    }
    pruefe(state, a)?;
    let leihe = state
        .ressourcen()
        .anfordern(
            Bedarf {
                klasse: Jobklasse::HoerbaresVorladen,
                cpu_einheiten: 1,
                io_einheiten: 1,
                bytes_spitze,
                bytes_ergebnis_max: DATEIVORSCHAU_MAX_BYTES as u64,
                ergebnis: Some(Ressourcenschluessel {
                    quelle: Quellschluessel {
                        algorithmus: "hades-preview-job".into(),
                        fingerprint: format!("{}-{}", std::process::id(), a.job_nummer),
                        decoder_revision: 1,
                    },
                    art: Ressourcenart::PcmFenster,
                    verfahrens_revision: 1,
                    parameter_digest: a.job_nummer,
                }),
                absicht: Some(Absicht {
                    bereich: "dateivorschau".into(),
                    generation: a.generation,
                }),
            },
            move |schein| {
                let pcm = arbeit(schein)?;
                let bytes = pcm.bytes() as u64;
                if pcm.abtastrate() != a.abtastrate
                    || pcm.kanaele() != 2
                    || bytes > DATEIVORSCHAU_MAX_BYTES as u64
                {
                    return Err(
                        "Vorhörjob lieferte ein ungültiges oder zu großes Ergebnis".to_string()
                    );
                }
                let pcm =
                    crate::audio::GeprueftesVorhoerPcm::pruefe(pcm, a.abtastrate, &mut || {
                        schein.soll_abbrechen()
                    })?;
                let bytes = pcm.bytes() as u64;
                Ok::<_, String>(Erzeugt::neu(pcm, bytes))
            },
        )
        .await
        .map_err(|e| e.to_string())?;
    pruefe(state, a)?;
    Ok(leihe)
}
pub(crate) fn uebernehme(
    state: &AppState,
    id: u32,
    a: VorhoerAbsicht,
    leihe: RessourcenLeihe<crate::audio::GeprueftesVorhoerPcm>,
    name: String,
    master_auftrag: Option<MasterSchnappschuss>,
) -> Event {
    if name.trim().is_empty() || name.len() > 200 || name.chars().any(char::is_control) {
        return super::ws::fehler(
            id,
            ErrorCode::BadRequest,
            "Vorhören braucht einen sichtbaren Namen bis 200 Bytes".into(),
        );
    }
    let spieler = match DateivorschauSpieler::aus_leihe(leihe, a.abtastrate) {
        Ok(s) if a.fortsetzen => s.folgend(),
        Ok(s) => s,
        Err(e) => return super::ws::fehler(id, ErrorCode::BadRequest, e),
    };
    let spieler = if a.studio {
        spieler.im_studio()
    } else {
        spieler
    };
    state.in_audio_spiegel_folge(|| {
        if let Err(e) = pruefe(state, a) {
            return super::ws::fehler(id, ErrorCode::Verworfen, e);
        }
        let griff = state.audio();
        let Some(audio) = griff.as_ref() else {
            return super::ws::fehler(id, ErrorCode::KeinAudio, "Audio-Ausgabe läuft nicht".into());
        };
        let status =
            match audio.starte_dateivorschau_mit_nummer(Box::new(spieler), a.ereignis_auftrag) {
                Ok(status) => status,
                Err(e) => return super::ws::fehler(id, ErrorCode::Ueberlastet, e.to_string()),
            };
        let antwort = Event::DateivorschauBereit {
            id,
            auftrag_id: a.auftrag_id(),
            name: name.clone(),
            frames: status.frames,
            abtastrate: status.abtastrate,
            master_auftrag: master_auftrag.clone(),
        };
        state
            .dateivorschau
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .angenommen = Some(Angenommen {
            absicht: a,
            name,
            master_auftrag,
            status,
        });
        antwort
    })
}
pub(crate) fn stop(state: &Arc<AppState>, id: u32) -> Event {
    state.in_audio_spiegel_folge(|| {
        let griff = state.audio();
        let Some(audio) = griff.as_ref() else {
            return super::ws::fehler(id, ErrorCode::KeinAudio, "Audio-Ausgabe läuft nicht".into());
        };
        let ticket = match audio.stoppe_dateivorschau_geordnet() {
            Ok(t) => t,
            Err(e) => return super::ws::fehler(id, ErrorCode::Ueberlastet, e.to_string()),
        };
        let generation = match neue_nummer() {
            Ok(n) => n,
            Err(e) => return super::ws::fehler(id, ErrorCode::Ueberlastet, e),
        };
        state
            .dateivorschau
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .generation = generation;
        let _ = state.ressourcen().absicht_verwerfen(Absicht {
            bereich: "dateivorschau".into(),
            generation,
        });
        // Copy-Stop ist angenommen. Besitz bei Stau mit demselben Ticket später räumen;
        // ein verspätetes Cleanup kann dadurch keine neuere Vorschau entfernen.
        state
            .dateivorschau
            .lock()
            .unwrap_or_else(|e| e.into_inner())
            .aufraeum_nummer = generation;
        if audio.entferne_dateivorschau_mit_nummer(ticket).is_err() {
            let schwach = Arc::downgrade(state);
            tokio::spawn(async move {
                loop {
                    let Some(state) = schwach.upgrade() else {
                        break;
                    };
                    let weiter = state.in_audio_spiegel_folge(|| {
                        if state
                            .dateivorschau
                            .lock()
                            .unwrap_or_else(|e| e.into_inner())
                            .aufraeum_nummer
                            != generation
                        {
                            return false;
                        }
                        let griff = state.audio();
                        let Some(audio) = griff.as_ref() else {
                            return false;
                        };
                        if audio.pruefe_ereignisauftrag(ticket).is_err() {
                            return false;
                        }
                        audio.entferne_dateivorschau_mit_nummer(ticket).is_err()
                    });
                    if !weiter {
                        break;
                    }
                    drop(state);
                    tokio::time::sleep(std::time::Duration::from_millis(20)).await;
                }
            });
        }
        Event::Ok { id }
    })
}
pub(crate) fn bericht(
    state: &AppState,
    audio: &crate::audio::AudioHandle,
) -> Option<DateivorschauBericht> {
    let stand = state.dateivorschau.lock().ok()?;
    let a = stand.angenommen.as_ref()?;
    audio
        .pruefe_ereignisauftrag(a.absicht.ereignis_auftrag)
        .ok()?;
    let gemessen = a.status.lies()?;
    Some(DateivorschauBericht {
        auftrag_id: a.absicht.auftrag_id(),
        name: a.name.clone(),
        master_auftrag_id: a.master_auftrag.as_ref().map(|m| m.id.clone()),
        position: gemessen.position,
        frames: a.status.frames,
        abtastrate: a.status.abtastrate,
        fertig: gemessen.fertig,
        ausgabe_aktiv: gemessen.ausgabe_aktiv,
        angewendet: gemessen.angewendet,
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    #[tokio::test]
    async fn stop_und_neue_auswahl_verwerfen_alte_budgetierte_vorhoerjobs() {
        let (state, _ring) = super::super::ws::tests::zustand_mit_ring(128);
        let mut transport_lesen = state
            .audio()
            .as_ref()
            .unwrap()
            .aktiviere_transport_fuer_test();
        let alt = reserviere(&state).unwrap();
        let neu = reserviere(&state).unwrap();
        assert!(pruefe(&state, alt).is_err());
        assert!(pruefe(&state, neu).is_ok());
        let leihe = bereite_pcm(&state, neu, move |_| {
            Ok(TrackPuffer::aus_samples(
                vec![0.25; 64].into_boxed_slice(),
                2,
                neu.abtastrate,
                32,
            ))
        })
        .await
        .unwrap();
        let stopantwort = stop(&state, 51);
        assert!(matches!(stopantwort, Event::Ok { .. }), "{stopantwort:?}");
        assert_eq!(
            transport_lesen(),
            1,
            "Ein echter priorisierter Copy-Stop wurde veröffentlicht"
        );
        let verworfen = uebernehme(&state, 52, neu, leihe, "Alter Job".into(), None);
        assert!(matches!(
            verworfen,
            Event::Error {
                code: ErrorCode::Verworfen,
                ..
            }
        ));
        let frisch = reserviere(&state).unwrap();
        let leihe = bereite_pcm(&state, frisch, move |_| {
            Ok(TrackPuffer::aus_samples(
                vec![0.125; 64].into_boxed_slice(),
                2,
                frisch.abtastrate,
                32,
            ))
        })
        .await
        .unwrap();
        let antwort = uebernehme(&state, 53, frisch, leihe, "Frischer Job".into(), None);
        assert!(
            matches!(antwort,Event::DateivorschauBereit{auftrag_id,..} if auftrag_id==frisch.auftrag_id())
        );
        let bericht = {
            let griff = state.audio();
            bericht(&state, griff.as_ref().unwrap()).unwrap()
        };
        assert!(
            !bericht.angewendet,
            "Queueannahme wird nicht als Callbackstart ausgegeben"
        );
        assert_eq!(bericht.position, 0);
        assert_eq!(bericht.auftrag_id, frisch.auftrag_id());
        // Auch eine zweite Auswahl ohne Stop muss ihren eigenen budgetierten
        // Puffer bekommen; ein alter Cache-Schlüssel darf sie nicht sperren.
        let nochmals = reserviere(&state).unwrap();
        assert!(pruefe(&state, frisch).is_err());
        let leihe = bereite_pcm(&state, nochmals, move |_| {
            Ok(TrackPuffer::aus_samples(
                vec![0.375; 64].into_boxed_slice(),
                2,
                nochmals.abtastrate,
                32,
            ))
        })
        .await
        .unwrap();
        let antwort = uebernehme(&state, 54, nochmals, leihe, "Weitere Auswahl".into(), None);
        assert!(
            matches!(antwort, Event::DateivorschauBereit { auftrag_id, .. } if auftrag_id == nochmals.auftrag_id())
        );
        let griff = state.audio();
        assert_eq!(
            super::bericht(&state, griff.as_ref().unwrap())
                .unwrap()
                .auftrag_id,
            nochmals.auftrag_id()
        );
    }
}
