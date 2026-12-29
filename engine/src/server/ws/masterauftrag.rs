use super::super::protocol::MasterAuswahl;
use super::{Command, ErrorCode, Event, fehler};
use crate::audio::masterauftrag::{MasterQuelle, MasterSchnappschuss};
use crate::projekt::ObjectId;
use crate::ressourcen::{Bedarf, Jobklasse};
use crate::server::AppState;
use std::sync::Arc;

fn kennung(id: u32) -> ObjectId {
    use std::sync::atomic::{AtomicU64, Ordering};
    static NUMMER: AtomicU64 = AtomicU64::new(0);
    ObjectId(format!(
        "masterauftrag:{}:{}:{}",
        std::process::id(),
        id,
        NUMMER.fetch_add(1, Ordering::Relaxed)
    ))
}
/// Nur kleine akzeptierte Masterspiegel, keine Dekodierung/Sequenzerkopie beim Klick.
pub(in crate::server) fn aktuelles_pult(
    state: &AppState,
    id: u32,
    name: String,
) -> Result<MasterSchnappschuss, String> {
    state.in_audio_spiegel_folge(|| {
        MasterSchnappschuss::aus_befehlen(
            kennung(id),
            name,
            MasterQuelle::AktuellesPult,
            super::super::geraetewechsel::masterbefehle(&state.mischung(), &state.effekt()),
        )
    })
}
pub(super) async fn auswahl(
    state: &Arc<AppState>,
    id: u32,
    name: String,
    auswahl: MasterAuswahl,
) -> Event {
    let auftrag = match auswahl {
        MasterAuswahl::AktuellesPult => aktuelles_pult(state, id, name),
        MasterAuswahl::Projektmaster {
            projekt,
            erwartete_revision,
            tempo_bpm,
        } => state
            .ressourcen()
            .ausfuehren(
                Bedarf {
                    klasse: Jobklasse::ProjektIo,
                    cpu_einheiten: 1,
                    io_einheiten: 1,
                    bytes_spitze: 192 * 1024 * 1024,
                    bytes_ergebnis_max: 0,
                    ergebnis: None,
                    absicht: None,
                },
                move |schein| {
                    if schein.soll_abbrechen() {
                        return Err("Masterauftrag abgebrochen".to_string());
                    }
                    let p = super::super::projekte::lies_masterprojekt_mit_revision_in(
                        &super::super::projekte::ordner(),
                        &projekt,
                        &erwartete_revision,
                    )?;
                    if schein.soll_abbrechen() {
                        return Err("Masterauftrag abgebrochen".to_string());
                    }
                    MasterSchnappschuss::aus_projekt(&p, kennung(id), name, tempo_bpm)
                },
            )
            .await
            .map_err(|e| e.to_string()),
    };
    match auftrag {
        Ok(auftrag) => Event::SchnittMasterAuftrag { id, auftrag },
        Err(e) => fehler(id, ErrorCode::BadRequest, e),
    }
}
/// Vor tokio::spawn. Ein vorhandener gespeicherter Auftrag wird nicht durch neue Handbewegungen ersetzt.
pub(super) fn fuer_render(
    state: &AppState,
    befehl: &Command,
) -> Result<Option<MasterSchnappschuss>, String> {
    let Command::SchnittRendern {
        id,
        name,
        ziel,
        master_auftrag,
        ..
    } = befehl
    else {
        return Err("kein SchnittRendern".into());
    };
    match (ziel, master_auftrag) {
        (crate::schnitt::Renderziel::Schnittmix, None) => Ok(None),
        (crate::schnitt::Renderziel::Schnittmix, Some(_)) => {
            Err("Schnittmix und Masterauftrag widersprechen einander".into())
        }
        (crate::schnitt::Renderziel::Mastermix, Some(a)) => {
            a.pruefe()?;
            Ok(Some(a.clone()))
        }
        (crate::schnitt::Renderziel::Mastermix, None) => aktuelles_pult(
            state,
            *id,
            format!(
                "{} – Aktuelles Pult",
                name.chars().take(150).collect::<String>()
            ),
        )
        .map(Some),
    }
}
/// Projektmaster ist derselbe kanonische Summenregler wie Cutv2.masterDb: nur einmal anwenden.
pub(super) fn schnittpegel(master_auftrag: Option<&MasterSchnappschuss>, master_db: f32) -> f32 {
    if master_auftrag.is_some_and(|a| matches!(a.quelle, MasterQuelle::Projektmaster { .. })) {
        0.0
    } else {
        master_db
    }
}

pub(super) async fn vorhoeren(
    state: &Arc<AppState>,
    befehl: Command,
    a: super::super::vorhoeren::VorhoerAbsicht,
) -> Event {
    let Command::SchnittVorhoeren {
        id,
        name,
        tempo,
        tempo_karte,
        kanonisch,
        clips,
        mut spuren,
        master_db,
        bereich,
        fahne,
        master_auftrag,
        fortsetzen,
        studio,
    } = befehl
    else {
        return fehler(0, ErrorCode::BadRequest, "kein SchnittVorhoeren".into());
    };
    let a = super::super::vorhoeren::VorhoerAbsicht {
        fortsetzen,
        studio,
        ..a
    };
    if name.trim().is_empty() || name.len() > 200 || name.chars().any(char::is_control) {
        return fehler(
            id,
            ErrorCode::BadRequest,
            "Vorhören braucht einen sichtbaren Namen bis 200 Bytes".into(),
        );
    }
    if let Some(master) = &master_auftrag
        && let Err(e) = master.pruefe()
    {
        return fehler(id, ErrorCode::BadRequest, e);
    }
    if let Some(stand) = kanonisch {
        let abbruchzustand = Arc::clone(state);
        let pack = match super::super::arrangement_audio::bereite(
            state,
            stand,
            super::super::arrangement_audio::ArrangementAbsicht {
                klasse: crate::ressourcen::Jobklasse::HoerbaresVorladen,
                bereich: "dateivorschau:arrangement".into(),
                generation: a.generation,
                rate: a.abtastrate,
                quell_bereich: bereich.map(|b| crate::schnitt::Bereich {
                    von_takt: b.von_takt,
                    bis_takt: b.bis_takt,
                }),
                abbruch: Arc::new(move || {
                    super::super::vorhoeren::pruefe(&abbruchzustand, a).is_err()
                }),
            },
            fahne,
        )
        .await
        {
            Ok(p) => p,
            Err(e) => return fehler(id, ErrorCode::LadeFehler, e),
        };
        let tempo = pack.tempo.0[0].bpm;
        let uhr = match crate::projekt::schnittuhr::SchnittUhr::neu(tempo, Some(&pack.tempo)) {
            Ok(u) => u,
            Err(e) => return fehler(id, ErrorCode::BadRequest, e),
        };
        let bereich = match bereich
            .map(|b| {
                Ok::<_, String>(crate::schnitt::Bereich {
                    von_takt: uhr.referenztakt(b.von_takt)?,
                    bis_takt: uhr.referenztakt(b.bis_takt)?,
                })
            })
            .transpose()
        {
            Ok(b) => b,
            Err(e) => return fehler(id, ErrorCode::BadRequest, e),
        };
        let master = match master_auftrag
            .as_ref()
            .map(MasterSchnappschuss::mastermix)
            .transpose()
        {
            Ok(m) => m,
            Err(e) => return fehler(id, ErrorCode::BadRequest, e),
        };
        let auftrag = crate::schnitt::Auftrag {
            tempo,
            abtastrate: a.abtastrate,
            clips: Vec::new(),
            spuren: Vec::new(),
            master_db: schnittpegel(master_auftrag.as_ref(), master_db),
        };
        let leihe = super::super::vorhoeren::bereite_pcm(state, a, move |schein| {
            let mix = crate::schnitt::rendere_arrangement_vorhoeren(
                &pack,
                &auftrag,
                bereich,
                fahne,
                master.as_ref(),
                &mut || schein.soll_abbrechen(),
            )
            .map_err(|e| e.to_string())?;
            Ok(crate::decode::TrackPuffer::aus_samples(
                mix.pcm.into_boxed_slice(),
                2,
                a.abtastrate,
                mix.frames,
            ))
        })
        .await;
        return match leihe {
            Ok(l) => super::super::vorhoeren::uebernehme(state, id, a, l, name, master_auftrag),
            Err(e) => fehler(id, ErrorCode::LadeFehler, e),
        };
    }
    let uhr = match crate::projekt::schnittuhr::SchnittUhr::neu(tempo, tempo_karte.as_ref()) {
        Ok(u) => u,
        Err(e) => return fehler(id, ErrorCode::BadRequest, e),
    };
    if let Err(e) = super::schnittzeit::spuren(&mut spuren, &uhr) {
        return fehler(id, ErrorCode::BadRequest, e);
    }
    let spuren = match super::schnitt_spuren_vom_draht(spuren) {
        Ok(s) => s,
        Err(e) => return fehler(id, ErrorCode::BadRequest, e),
    };
    let pfade = match super::schnitt_pfade_pruefen(&clips, &spuren, state) {
        Ok(p) => p,
        Err(e) => return fehler(id, ErrorCode::BadRequest, e),
    };
    let clips = match super::schnitt_clips_mit_uhr(clips, pfade, &uhr) {
        Ok(c) => c,
        Err(e) => return fehler(id, ErrorCode::BadRequest, e),
    };
    let auftrag = crate::schnitt::Auftrag {
        tempo,
        abtastrate: a.abtastrate,
        clips,
        spuren,
        master_db: schnittpegel(master_auftrag.as_ref(), master_db),
    };
    let bereich = match bereich
        .map(|b| {
            Ok::<_, String>(crate::schnitt::Bereich {
                von_takt: uhr.referenztakt(b.von_takt)?,
                bis_takt: uhr.referenztakt(b.bis_takt)?,
            })
        })
        .transpose()
    {
        Ok(b) => b,
        Err(e) => return fehler(id, ErrorCode::BadRequest, e),
    };
    let master = match master_auftrag
        .as_ref()
        .map(MasterSchnappschuss::mastermix)
        .transpose()
    {
        Ok(m) => m,
        Err(e) => return fehler(id, ErrorCode::BadRequest, e),
    };
    let leihe = super::super::vorhoeren::bereite_pcm(state, a, move |schein| {
        let mix = crate::schnitt::rendere_vorhoeren(
            &auftrag,
            bereich,
            fahne,
            master.as_ref(),
            &mut || schein.soll_abbrechen(),
        )
        .map_err(|e| e.to_string())?;
        Ok(crate::decode::TrackPuffer::aus_samples(
            mix.pcm.into_boxed_slice(),
            2,
            a.abtastrate,
            mix.frames,
        ))
    })
    .await;
    match leihe {
        Ok(leihe) => super::super::vorhoeren::uebernehme(state, id, a, leihe, name, master_auftrag),
        Err(e) => fehler(id, ErrorCode::LadeFehler, e),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn masteraufnahme_ist_angenommener_stand_vor_callback_und_bleibt_eingefroren() {
        let (state, _empfaenger) = super::super::tests::zustand_mit_ring(128);
        assert!(matches!(
            super::super::beantworte(
                &state,
                Command::SetMasterGain {
                    id: 1,
                    gain_db: -6.0
                }
            ),
            Event::Ok { .. }
        ));
        let a = aktuelles_pult(&state, 2, "Pult vor Export".into()).unwrap();
        assert_eq!(
            a.zustand.gain_db, -6.0,
            "accepted Spiegel, nicht wartende Callbacktelemetrie"
        );
        assert!(matches!(
            super::super::beantworte(
                &state,
                Command::SetMasterGain {
                    id: 3,
                    gain_db: -12.0
                }
            ),
            Event::Ok { .. }
        ));
        let neu = aktuelles_pult(&state, 4, "Neuer Pultstand".into()).unwrap();
        assert_eq!(neu.zustand.gain_db, -12.0);
        assert_eq!(a.zustand.gain_db, -6.0);
        let mut p = crate::projekt::Project::with_id(ObjectId("pegel".into()), "Pegel".into());
        p.master.channel.gain_db = -6.0;
        let projekt = MasterSchnappschuss::aus_projekt(
            &p,
            ObjectId("projektmaster".into()),
            "Projektmaster".into(),
            120.0,
        )
        .unwrap();
        assert_eq!(
            schnittpegel(Some(&projekt), -6.0),
            0.0,
            "Projektregler steckt bereits im Snapshot"
        );
        assert_eq!(
            schnittpegel(Some(&a), -6.0),
            -6.0,
            "Pult und Schnittregler sind zwei ausdrücklich verschiedene Stufen"
        );
        assert_eq!(schnittpegel(None, -6.0), -6.0);
    }
}
