//! Ein kanonischer Klangstand: erwartete Datei + lokale Sicht, niemals implizit speichern.
use super::{
    AppState,
    protocol::{SchnittKanonisch, SchnittKanonischeHand},
};
use crate::ressourcen::broker::Erzeugt;
use crate::ressourcen::{
    Absicht, Bedarf, Jobklasse, Quellschluessel, RessourcenLeihe, Ressourcenart,
    Ressourcenschluessel,
};
use crate::schnitt::arrangement::{ArrangementPack, AudioBereit};
use crate::schnitt::gruppenbus::KanonischeHand;
use std::path::PathBuf;
use std::sync::Arc;
use std::sync::atomic::{AtomicU64, Ordering};
static JOB: AtomicU64 = AtomicU64::new(0);
mod stream;
pub(super) enum LiveBereit {
    Pack(RessourcenLeihe<ArrangementPack>),
    Audio(stream::LiveAudio),
}

fn haende_vom_draht(
    p: &crate::projekt::Project,
    haende: &[SchnittKanonischeHand],
) -> Result<Vec<KanonischeHand>, String> {
    let root = p
        .arrangements
        .iter()
        .find(|a| a.id == p.root_arrangement_id)
        .ok_or("Root-Arrangement fehlt für die Hand")?;
    let spuren = root
        .track_ids
        .iter()
        .filter_map(|id| p.tracks.iter().find(|t| &t.id == id))
        .filter(|t| {
            t.deck_id.is_none() && matches!(&t.content, crate::projekt::TrackContent::Audio)
        })
        .collect::<Vec<_>>();
    if haende.len() > spuren.len() {
        return Err("Mehr Hände als Root-Audiospuren".into());
    }
    let uhr = crate::projekt::schnittuhr::SchnittUhr::neu(p.tempo.0[0].bpm, Some(&p.tempo))?;
    let mut gesehen = std::collections::HashSet::new();
    haende
        .iter()
        .map(|h| {
            let t = spuren
                .get(h.spur)
                .ok_or("Die Hand gehört zu keiner Root-Audiospur")?;
            if !gesehen.insert(h.spur) {
                return Err("Mehrere Hände gehören zu derselben Spur".into());
            }
            if crate::schnitt::ist_eingefroren(p, &t.id) {
                return Err("Eine eingefrorene Spur erhält keine Hand".into());
            }
            if !p.automation.iter().any(|a| {
                a.enabled
                    && !a.points.is_empty()
                    && a.target_id == t.id
                    && a.parameter == "spurPegel"
            }) {
                return Err("Die Hand braucht eine aktive Pegelfahrt".into());
            }
            let hand =
                crate::schnitt::PegelHand::neu(h.hand.wert, h.hand.von_takt, h.hand.bis_takt)?;
            let hand = crate::schnitt::PegelHand::neu(
                f64::from(hand.wert),
                uhr.referenztakt(hand.von)?,
                hand.bis.map(|b| uhr.referenztakt(b)).transpose()?,
            )?;
            Ok(KanonischeHand {
                track: t.id.clone(),
                hand,
            })
        })
        .collect()
}

pub(super) struct ArrangementAbsicht {
    pub klasse: Jobklasse,
    pub bereich: String,
    pub generation: u64,
    pub rate: u32,
    /// Rohe musikalische Auswahl; None fuer Live und reine Samplevorbereitung.
    pub quell_bereich: Option<crate::schnitt::Bereich>,
    pub abbruch: Arc<dyn Fn() -> bool + Send + Sync>,
}
pub(super) async fn bereite(
    state: &Arc<AppState>,
    stand: SchnittKanonisch,
    absicht: ArrangementAbsicht,
    fahne: bool,
) -> Result<RessourcenLeihe<ArrangementPack>, String> {
    match bereite_intern(state, stand, absicht, fahne, false).await? {
        LiveBereit::Pack(pack) => Ok(pack),
        LiveBereit::Audio(_) => {
            Err("Offline-Arrangement wurde unerwartet als Liveplan vorbereitet".into())
        }
    }
}

pub(super) async fn bereite_live(
    state: &Arc<AppState>,
    stand: SchnittKanonisch,
    absicht: ArrangementAbsicht,
) -> Result<LiveBereit, String> {
    bereite_intern(state, stand, absicht, false, true).await
}

async fn bereite_intern(
    state: &Arc<AppState>,
    stand: SchnittKanonisch,
    absicht: ArrangementAbsicht,
    fahne: bool,
    live: bool,
) -> Result<LiveBereit, String> {
    if !super::projekte::name_erlaubt(&stand.projekt) {
        return Err("Projektname ist nicht erlaubt".into());
    }
    if (absicht.abbruch)() {
        return Err("Arrangementauftrag ist bereits ersetzt".into());
    }
    let nummer = JOB
        .fetch_update(Ordering::AcqRel, Ordering::Acquire, |n| n.checked_add(1))
        .map_err(|_| "Arrangementauftragsnummern sind erschöpft")?
        + 1;
    let abbruch = Arc::clone(&absicht.abbruch);
    let rate = absicht.rate;
    let generation = absicht.generation;
    let bereich = absicht.bereich.clone();
    let quell_bereich = absicht.quell_bereich;
    let renderkontext = crate::ressourcen::renderherkunft::Renderkontext {
        projekt: stand.projekt.clone(),
        revision: stand.revision.clone(),
        edit_revision: stand.edit_revision,
        spur_id: None,
        datei: None,
    };
    let (projekt,plan,abschnitte,haende,peak,result_max,live_liste)=state.ressourcen().ausfuehren(Bedarf {
        klasse:Jobklasse::ProjektIo,cpu_einheiten:1,io_einheiten:1,
        bytes_spitze:crate::schnitt::EXPORT_JOB_MAX_BYTES,bytes_ergebnis_max:0,ergebnis:None,
        absicht:Some(Absicht {bereich:format!("{bereich}:projekt"),generation}),
    },move |schein| {
        if schein.soll_abbrechen()||abbruch(){return Err("Arrangementvorbereitung abgebrochen".to_string());}
        let stand_datei=super::projekte::lies_kanonisch_in(&super::projekte::ordner(),&stand.projekt)?.ok_or("Projekt gibt es nicht")?;
        if stand_datei.revision!=stand.revision || stand.revision=="neu" {return Err("Projektdateifassung hat sich geändert; Ansicht neu laden".into());}
        let mut p=stand_datei.projekt;
        if p.edit_revision!=stand.edit_revision {return Err("Gespeicherter Projektstand hat sich geändert; Ansicht neu laden".into());}
        if stand.sicht.get("v").and_then(serde_json::Value::as_u64)!=Some(2) {return Err("Kanonischer Klangstand braucht eine vollständige Schnitt-v2-Sicht".into());}
        crate::projekt::migration::merge_cut_v2(&mut p,&stand.sicht,&stand.projekt)?;
        let haende=haende_vom_draht(&p,&stand.haende)?;
        // Die Modell-/Planreserve ist hart begrenzt, einschließlich der lokalen Sicht.
        // Diese Bytezahl entsteht noch im Projekt-I/O-Job, vor jeder PCM-/FX-Allokation.
        let modell=serde_json::to_vec(&p).map_err(|e|e.to_string())?;
        if modell.len()>4*1024*1024 {return Err("Arrangementmodell überschreitet die 32-MiB-Arbeitsreserve; kleinere Teilprojekte wählen".into());}
        drop(modell);
        let mut plan=crate::projekt::planung::compile_arrangement_pattern_plan(&p,rate).map_err(|e|e.to_string())?;
        crate::schnitt::arrangement::begrenze_eingang(&p,&mut plan,quell_bereich)?;
        let abschnitte=crate::schnitt::arrangement::audio_abschnitte(&p,rate)?;
        let live_liste=if live {stream::liste(&p,&plan,&abschnitte,&haende)?.map(|l|(l,stream::basis(&p)))} else {None};
        // Ein flacher Liveplan hält Quellen und Metadaten, keine dauerlangen Root-Stems.
        // Für komplexe Projekte und alle Offline-Aufträge gilt das volle Budget.
        let (peak,result_max)=if live_liste.is_some() {(0,0)}
            else {crate::schnitt::arrangement::arbeitsbedarf(&p,&plan,fahne)?};
        if schein.soll_abbrechen()||abbruch(){return Err("Arrangementvorbereitung abgebrochen".into());}
        Ok((p,plan,abschnitte,haende,peak,result_max,live_liste))
    }).await.map_err(|e|e.to_string())?;
    if let Some((liste, basis)) = live_liste {
        return stream::quellen(state, liste, projekt.tempo, &absicht)
            .await
            .map(|mut audio| {
                audio.basis = basis;
                LiveBereit::Audio(audio)
            });
    }
    let mut samples = Vec::new();
    let mut sample_herkunft = Vec::new();
    for (index, track) in plan.tracks.iter().enumerate() {
        if matches!(&track.content,crate::projekt::TrackContent::Instrument {instrument} if instrument.sample_source_id.is_some())
        {
            let (lease, quelle) = super::mustervorhoeren::sample_mit_herkunft(
                state, &projekt, track, &absicht, index,
            )
            .await?;
            samples.push((track.id.clone(), lease));
            sample_herkunft.push((track.id.clone(), quelle));
        }
    }
    let peak = super::sampler_worker::arbeitsbytes(&samples, rate, peak)?;
    let mut audio = Vec::with_capacity(abschnitte.len());
    let mut quellen: std::collections::HashMap<
        (PathBuf, u64),
        (
            crate::schnitt_spieler::Quellbasis,
            crate::ressourcen::dateifassung::Dateifassung,
        ),
    > = std::collections::HashMap::new();
    for mut abschnitt in abschnitte {
        if (absicht.abbruch)() {
            return Err("Arrangementauftrag ersetzt".into());
        }
        let pfad = if abschnitt.clip.pfad.is_absolute() {
            abschnitt.clip.pfad.clone()
        } else {
            super::projekte::ordner().join(&abschnitt.clip.pfad)
        };
        let pfad = super::ws::pfad_erlaubt(&pfad, state)?;
        let key = (
            pfad.clone(),
            crate::schnitt_warp::quellschluessel(
                abschnitt.clip.dehnung,
                abschnitt.clip.lokaler_warp.as_deref(),
            ),
        );
        let basis = if let Some(b) = quellen.get(&key) {
            b.clone()
        } else {
            let b = super::ws::quellbasis_mit_fassung(
                state,
                pfad.clone(),
                abschnitt.clip.dehnung,
                abschnitt.clip.lokaler_warp.clone(),
                absicht.klasse,
                Arc::clone(&absicht.abbruch),
            )
            .await?;
            quellen.insert(key, b.clone());
            b
        };
        abschnitt.clip.pfad = pfad;
        let mut h = crate::ressourcen::renderherkunft::Renderherkunft::default();
        for id in &abschnitt.source_ids {
            h.aufnehmen(crate::ressourcen::renderherkunft::Renderquelle::aus(
                Some(id.clone()),
                &basis.1,
            ))?;
        }
        let mut bereit = AudioBereit::binde(abschnitt, basis.0, rate);
        bereit.render_herkunft = Some(h);
        audio.push(bereit);
    }
    // Der Broker kann eine Probe nicht teilen, deren ganze Quellen-/Kanal-/Notensemantik
    // nicht im Schlüssel steht. Pro Auftrag daher ein eindeutig adressierter Ergebnispack.
    let reserve =
        crate::schnitt::arrangement::herkunft_reserve(&projekt, &plan, &audio, &sample_herkunft)?;
    let peak = peak
        .checked_add(reserve)
        .ok_or("Renderherkunft ist zu gross")?;
    let result_max = result_max
        .checked_add(reserve)
        .ok_or("Renderherkunft ist zu gross")?;
    if peak > crate::schnitt::EXPORT_JOB_MAX_BYTES {
        return Err("Renderherkunft ueberschreitet das Arrangementbudget".into());
    }
    let arbeits_abbruch = Arc::clone(&absicht.abbruch);
    let anfrage = state.ressourcen().anfordern_haltend(
        quellen,
        Bedarf {
            klasse: absicht.klasse,
            cpu_einheiten: 1,
            io_einheiten: 1,
            bytes_spitze: peak,
            bytes_ergebnis_max: result_max,
            ergebnis: Some(Ressourcenschluessel {
                quelle: Quellschluessel {
                    algorithmus: "hades-arrangement-job".into(),
                    fingerprint: format!("{}-{nummer}", std::process::id()),
                    decoder_revision: 1,
                },
                art: Ressourcenart::Arrangement,
                verfahrens_revision: 1,
                parameter_digest: nummer,
            }),
            absicht: Some(Absicht {
                bereich: format!("{}:pcm", absicht.bereich),
                generation: absicht.generation,
            }),
        },
        move |schein| {
            // sample-Leases gehören zur Closure; der oben mitgeführte Halter allein
            // ersetzt keine tatsächlichen Samplegriffe des Renderers.
            let pcm_samples = super::sampler_worker::vorbereiten(&samples, rate, &mut || {
                schein.soll_abbrechen() || arbeits_abbruch()
            })?;
            let mut pack = crate::schnitt::arrangement::rendere_mit_herkunft(
                projekt,
                plan,
                &pcm_samples,
                audio,
                &haende,
                fahne,
                &sample_herkunft,
                true,
                &mut || schein.soll_abbrechen() || arbeits_abbruch(),
            )?;
            pack.renderkontext = Some(renderkontext);
            let bytes = pack.bytes();
            Ok::<_, String>(Erzeugt::neu(pack, bytes))
        },
    );
    super::deck_stream::warte_mit_abbruch(anfrage, &|| (absicht.abbruch)())
        .await
        .map(LiveBereit::Pack)
        .map_err(|e| e.to_string())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::{AutomationLane, AutomationMode, AutomationPoint, MusicalTime, ObjectId};
    fn projekt() -> crate::projekt::Project {
        let mut p = crate::projekt::migration::migrate(
            &serde_json::json!({
                "v":2,"tempo":120.0,"spuren":[{},{}],"clips":[]
            }),
            "hand-binden",
        )
        .unwrap();
        p.arrangements[0].length = MusicalTime::ticks(3840);
        let ziel = p.arrangements[0].track_ids[1].clone();
        p.automation.push(AutomationLane {
            id: ObjectId("hand-fahrt".into()),
            target_id: ziel,
            effect_id: None,
            rhythmus: None,
            parameter: "spurPegel".into(),
            enabled: true,
            mode: AutomationMode::Read,
            points: vec![AutomationPoint {
                id: ObjectId("hand-punkt".into()),
                at: MusicalTime::ZERO,
                value: 0.2,
                curve: "linear".into(),
            }],
        });
        p
    }
    #[tokio::test]
    async fn sample_und_warp_tragen_die_gelesene_eingangsfassung_weiter() {
        let o = std::env::temp_dir().join(format!(
            "hades-renderlease-{}-{}",
            std::process::id(),
            std::time::SystemTime::now()
                .duration_since(std::time::UNIX_EPOCH)
                .unwrap()
                .as_nanos()
        ));
        std::fs::create_dir(&o).unwrap();
        let path = o.join("sample.wav");
        let mut writer = crate::aufnahme::WavSchreiber::neu(&path, 48000, 2).unwrap();
        writer.schreibe(&vec![0.125; 4800 * 2]).unwrap();
        writer.sichere().unwrap();
        drop(writer);
        let mut p = projekt();
        let vorlage = crate::projekt::navigation::tests::testprojekt();
        let mut source = vorlage.sources[0].clone();
        source.id = crate::projekt::ObjectId("sample-quelle".into());
        source.location = path.to_string_lossy().into_owned();
        let mut track = vorlage
            .tracks
            .into_iter()
            .find(|t| matches!(&t.content, crate::projekt::TrackContent::Instrument { .. }))
            .unwrap();
        track.id = crate::projekt::ObjectId("sample-spur".into());
        if let crate::projekt::TrackContent::Instrument { instrument } = &mut track.content {
            instrument.sample_source_id = Some(source.id.clone());
        }
        p.arrangements[0].track_ids.push(track.id.clone());
        p.sources.push(source.clone());
        p.tracks.push(track.clone());
        p.validate().unwrap();
        let state = AppState::mit_audio("127.0.0.1:7800", None, None, false).unwrap();
        state.erlaube_wurzel(o.to_path_buf());
        let absicht = ArrangementAbsicht {
            klasse: Jobklasse::Export,
            bereich: format!("renderlease-{}", o.display()),
            generation: 1,
            rate: 48000,
            quell_bereich: None,
            abbruch: Arc::new(|| false),
        };
        let (sample, meta) =
            super::super::mustervorhoeren::sample_mit_herkunft(&state, &p, &track, &absicht, 0)
                .await
                .unwrap();
        assert_eq!(meta.source_id.as_deref(), Some(source.id.0.as_str()));
        let (warp, warp_fassung) = super::super::ws::quellbasis_mit_fassung(
            &state,
            path.clone(),
            1.01,
            None,
            Jobklasse::Export,
            Arc::new(|| false),
        )
        .await
        .unwrap();
        let (block, block_fassung) = super::super::ws::quellbasis_mit_fassung(
            &state,
            path.clone(),
            1.0,
            None,
            Jobklasse::Export,
            Arc::new(|| false),
        )
        .await
        .unwrap();
        let a = meta.fassung.lesen().unwrap();
        assert!(a.dieselbe_generation(&warp_fassung));
        assert!(a.dieselbe_generation(&block_fassung));
        assert!(matches!(&warp, crate::schnitt_spieler::Quellbasis::Warp(_)));
        assert!(matches!(
            &block,
            crate::schnitt_spieler::Quellbasis::Blockweise(_)
        ));
        drop(sample);
        drop(warp);
        drop(block);
        let mut writer = crate::aufnahme::WavSchreiber::neu(&path, 48000, 2).unwrap();
        writer.schreibe(&vec![0.25; 4800 * 2]).unwrap();
        writer.sichere().unwrap();
        drop(writer);
        let b =
            crate::ressourcen::quellanker::Quellenhaltung::nehmen(&path, &mut || false).unwrap();
        assert!(!a.dieselbe_generation(b.fassung()));
        assert!(a.dieselbe_generation(&meta.fassung.lesen().unwrap()));
        drop(b);
        drop(state);
        let _ = std::fs::remove_dir_all(o);
    }
    fn hand() -> SchnittKanonischeHand {
        SchnittKanonischeHand {
            spur: 1,
            hand: super::super::protocol::SchnittHand {
                wert: 0.6,
                von_takt: 0.125,
                bis_takt: Some(0.5),
            },
        }
    }
    #[test]
    fn hand_draht_bindet_schnittindex_und_echte_tempokarte() {
        let mut p = projekt();
        p.tempo.0.push(crate::projekt::zeit::TempoPoint {
            at: MusicalTime::ticks(960),
            bpm: 60.0,
        });
        let mut instrument = crate::projekt::navigation::tests::testprojekt()
            .tracks
            .into_iter()
            .find(|t| matches!(&t.content, crate::projekt::TrackContent::Instrument { .. }))
            .unwrap();
        instrument.id = ObjectId("verborgenes-instrument".into());
        p.arrangements[0].track_ids.insert(0, instrument.id.clone());
        p.tracks.push(instrument);
        p.validate().unwrap();
        let gebunden = haende_vom_draht(&p, &[hand()]).unwrap();
        assert_eq!(gebunden.len(), 1);
        assert_eq!(gebunden[0].track, p.arrangements[0].track_ids[2]);
        assert_eq!(gebunden[0].hand.von, 0.125);
        assert_eq!(gebunden[0].hand.bis, Some(0.75));
    }
    #[test]
    fn hand_draht_weist_fremde_doppelte_und_ungueltige_strecken_ab() {
        let p = projekt();
        assert!(haende_vom_draht(&p, &[hand(), hand()]).is_err());
        for (spur, wert, von, bis) in [
            (99, 0.6, 0.0, None),
            (0, 0.6, 0.0, None),
            (1, f64::NAN, 0.0, None),
            (1, 0.6, -1.0, None),
            (1, 0.6, 0.5, Some(0.5)),
            (1, 0.6, 0.0, Some(f64::INFINITY)),
        ] {
            let h = SchnittKanonischeHand {
                spur,
                hand: super::super::protocol::SchnittHand {
                    wert,
                    von_takt: von,
                    bis_takt: bis,
                },
            };
            assert!(
                haende_vom_draht(&p, &[h]).is_err(),
                "spur={spur},wert={wert},von={von},bis={bis:?}"
            );
        }
        let mut offen = hand();
        offen.hand.bis_takt = None;
        assert_eq!(haende_vom_draht(&p, &[offen]).unwrap()[0].hand.bis, None);
        let mut geklemmt = hand();
        geklemmt.hand.wert = 12.0;
        assert_eq!(haende_vom_draht(&p, &[geklemmt]).unwrap()[0].hand.wert, 1.0);
    }
    #[test]
    fn hand_bleibt_nach_rootklon_an_dessen_freier_fahrt() {
        let mut p = projekt();
        let geteilt = p.arrangements[0].track_ids[1].clone();
        p.arrangements.push(crate::projekt::Arrangement {
            id: ObjectId("geteiltes-innen".into()),
            name: "Innen".into(),
            length: MusicalTime::ticks(3840),
            track_ids: vec![geteilt.clone()],
            markers: Vec::new(),
            regions: Vec::new(),
        });
        let sicht = crate::projekt::migration::export_cut_v2(&p).unwrap();
        crate::projekt::migration::merge_cut_v2(&mut p, &sicht, "hand-binden").unwrap();
        p.validate().unwrap();
        let gebunden =
            haende_vom_draht(&p, &[hand()]).expect("Die geklonte Rootspur behält ihre Fahrt");
        assert_ne!(gebunden[0].track, geteilt);
        let innen = p
            .automation
            .iter()
            .find(|a| a.target_id == geteilt)
            .unwrap();
        let root = p
            .automation
            .iter()
            .find(|a| a.target_id == gebunden[0].track)
            .unwrap();
        assert_ne!(innen.id, root.id);
        assert_ne!(innen.points[0].id, root.points[0].id);
        assert_eq!(innen.points[0].value, root.points[0].value);
        let anzahl = p.automation.len();
        let sicht = crate::projekt::migration::export_cut_v2(&p).unwrap();
        crate::projekt::migration::merge_cut_v2(&mut p, &sicht, "hand-binden").unwrap();
        assert_eq!(
            p.automation.len(),
            anzahl,
            "Weiteres Sichern erzeugt keine weiteren Bahnkopien"
        );
        assert!(p.automation.iter().any(|a| a.target_id == geteilt));
        assert!(
            p.automation
                .iter()
                .any(|a| a.target_id == gebunden[0].track)
        );
    }
}
