//! Dauerunabhängiger Liveplan für eindeutig flache kanonische Audioflächen.
//! Komplexe oder nicht vollständig abbildbare Semantik bleibt beim Arrangementpack.
use super::ArrangementAbsicht;
use crate::projekt::planung::PatternPreviewPlan;
use crate::projekt::{ClipContent, FilterKind, Project, RoutePort, TrackContent};
use crate::schnitt::arrangement::AudioAbschnitt;
use crate::schnitt_spieler::{Abspielliste, Quellbasis, Quelle};
use std::collections::HashMap;
use std::path::PathBuf;
use std::sync::Arc;

pub(crate) struct LiveAudio {
    pub liste: Abspielliste,
    pub quellen: Vec<Quelle>,
    pub basen: HashMap<(PathBuf, u64), Quellbasis>,
    pub tempo: crate::projekt::TempoMap,
    /// Je Spur der Liste die eingebrannte Lage für die Live-Tafel.
    pub basis: Vec<crate::schnitt_live::SpurBasis>,
}

/// Die Basis der Live-Tafel für den flachen Liveplan: dieselben Root-Spuren in derselben Reihenfolge wie [`liste`]
/// (`Abspielclip::spur` ist ihre Stelle). Der flache Weg verlangt eine neutrale Kette und keine Automation — darum
/// nehmen alle Spuren Isolator und Filter live an, und keine hat eine Pegelfahrt für die Hand.
pub(super) fn basis(p: &Project) -> Vec<crate::schnitt_live::SpurBasis> {
    let Some(root) = p
        .arrangements
        .iter()
        .find(|a| a.id == p.root_arrangement_id)
    else {
        return Vec::new();
    };
    root.track_ids
        .iter()
        .enumerate()
        .map(|(spur, id)| {
            let kanal = p.tracks.iter().find(|t| &t.id == id).map(|t| &t.channel);
            crate::schnitt_live::SpurBasis {
                spur: Some(spur),
                gain: kanal.map_or(1.0, |c| {
                    crate::schnitt::db_zu_linear_bounce(c.gain_db as f32)
                }),
                pan: kanal.map_or(0.0, |c| c.pan as f32),
                kette: crate::schnitt_kette::Kette::default(),
                // Der flache Weg nimmt nur Spuren ohne Effekt und mit neutraler Kette (`liste`).
                kette_gesperrt: None,
                hat_bahn: false,
                gesperrt: None,
            }
        })
        .collect()
}

/// Der bestehende kanonische Mapper liefert Zeit, Nahtketten, Hüllen und Quellenlage.
/// Hier werden ausschließlich seine bereits geprüften Root-Audioclips gebunden.
pub(super) fn liste(
    p: &Project,
    plan: &PatternPreviewPlan,
    audio: &[AudioAbschnitt],
    haende: &[crate::schnitt::gruppenbus::KanonischeHand],
) -> Result<Option<Abspielliste>, String> {
    if p.arrangements.len() != 1
        || p.global_sequencer.is_some()
        || !p.patterns.is_empty()
        || !p.automation.is_empty()
        || !haende.is_empty()
        || !plan.arrangement_automation.is_empty()
    {
        return Ok(None);
    }
    let root = p.arrangements.first().ok_or("Root-Arrangement fehlt")?;
    if root.id != p.root_arrangement_id || root.track_ids.len() != p.tracks.len() {
        return Ok(None);
    }
    let mut tracks = Vec::with_capacity(root.track_ids.len());
    for id in &root.track_ids {
        let t = p
            .tracks
            .iter()
            .find(|t| &t.id == id)
            .ok_or("Rootspur fehlt")?;
        if !t.enabled || t.deck_id.is_some() || !matches!(t.content, TrackContent::Audio) {
            return Ok(None);
        }
        // Der einfache Renderer erhält nur Fader/Balance/Mute/Solo. Jede aktive
        // zusätzliche Stufe bleibt beim gemeinsamen kanonischen Kanalgraph.
        if t.channel.trim_db != 0.0
            || t.channel.eq != [0.5; 3]
            || t.channel.filter.position != 0.0
            || t.channel.filter.kind != FilterKind::Sweep
            || !t.channel.effects.is_empty()
        {
            return Ok(None);
        }
        tracks.push(t);
    }
    // Die separaten Deck→Master-Routen gehören zum Pult, nicht zum Arrangement.
    // Root-Audio hat dagegen genau eine neutrale direkte Ausgangsroute und keinen Eingang.
    let root_route = |r: &&crate::projekt::Route| matches!(&r.from, RoutePort::Track(id) if root.track_ids.contains(id));
    if p.routes.iter().filter(root_route).count() != tracks.len()
        || p.routes
            .iter()
            .any(|r| matches!(&r.to, RoutePort::Track(id) if root.track_ids.contains(id)))
        || tracks.iter().any(|t| {
            p.routes
                .iter()
                .filter(|r| {
                    r.from == RoutePort::Track(t.id.clone())
                        && r.to == RoutePort::Master(p.master.id.clone())
                        && r.enabled
                        && !r.pre_fader
                        && r.gain_db == 0.0
                })
                .count()
                != 1
        })
    {
        return Ok(None);
    }
    if p.clips.iter().any(|c| {
        c.arrangement_id != root.id
            || !c.processing.is_empty()
            || c.pitch_semitones != 0.0
            || !matches!(&c.content, ClipContent::Audio {warp, ..} if !warp.enabled)
    }) {
        return Ok(None);
    }
    let solo = tracks.iter().any(|t| t.channel.solo);
    let mut clips = Vec::with_capacity(audio.len());
    for a in audio {
        let Some(mut clip) = a.flacher_live_clip() else {
            return Ok(None);
        };
        let spur = tracks
            .iter()
            .position(|t| t.id == a.adresse.track)
            .ok_or("Live-Audiospur fehlt")?;
        let c = &tracks[spur].channel;
        if c.mute || (solo && !c.solo) {
            continue;
        }
        clip.spur = spur;
        clip.gain *= crate::schnitt::db_zu_linear_bounce(c.gain_db as f32);
        (clip.gl, clip.gr) = crate::schnitt::pan_gains(c.pan as f32);
        clips.push(clip);
    }
    let tempo = p.tempo.0.first().ok_or("Projekttempo fehlt")?.bpm;
    Ok(Some(Abspielliste {
        frames: usize::try_from(plan.frames).map_err(|_| "Arrangement ist zu lang")?,
        je_takt: crate::schnitt::samples_je_takt(tempo, plan.sample_rate)
            .ok_or("Ungültiges Live-Tempo")?,
        abtastrate: plan.sample_rate,
        clips,
        ketten: vec![Default::default(); tracks.len()],
        bahnen: vec![None; tracks.len()],
    }))
}

pub(super) async fn quellen(
    state: &Arc<super::super::AppState>,
    mut liste: Abspielliste,
    tempo: crate::projekt::TempoMap,
    absicht: &ArrangementAbsicht,
) -> Result<LiveAudio, String> {
    let mut basen = HashMap::new();
    let neutral = crate::schnitt_warp::quellschluessel(1.0, None);
    for c in &mut liste.clips {
        if (absicht.abbruch)() {
            return Err("Live-Audioauftrag ersetzt".into());
        }
        let pfad = if c.pfad.is_absolute() {
            c.pfad.clone()
        } else {
            super::super::projekte::ordner().join(&c.pfad)
        };
        let pfad = super::super::ws::pfad_erlaubt(&pfad, state)?;
        let key = (pfad.clone(), neutral);
        if let std::collections::hash_map::Entry::Vacant(e) = basen.entry(key) {
            let (basis, _) = super::super::ws::quellbasis_mit_fassung(
                state,
                pfad.clone(),
                1.0,
                None,
                absicht.klasse,
                Arc::clone(&absicht.abbruch),
            )
            .await?;
            e.insert(basis);
        }
        c.pfad = pfad;
    }
    let quellen = liste
        .clips
        .iter()
        .map(|c| {
            Quelle::binde_basis(
                c,
                basen[&(c.pfad.clone(), neutral)].clone(),
                liste.abtastrate,
            )
        })
        .collect();
    Ok(LiveAudio {
        liste,
        quellen,
        basen,
        tempo,
        basis: Vec::new(),
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::{MusicalTime, ObjectId};
    use crate::ressourcen::Jobklasse;
    use crate::ressourcen::broker::Laufzeitbroker;
    use crate::ressourcen::pcm_stream::{PcmQuelle, block_anfordern_mit};
    use crate::ressourcen::quellanker::Quellenhaltung;
    use crate::schnitt::arrangement::{AudioBereit, arbeitsbedarf, audio_abschnitte};

    fn projekt(spuren: usize, sekunden: f64) -> Project {
        crate::projekt::migration::migrate(
            &serde_json::json!({
                "v":2,"tempo":120.0,"spuren":vec![serde_json::json!({});spuren],
                "clips":[{"id":"lang-a","pfad":"lang-a.wav","spur":0,"startTakt":0,
                    "laengeTakte":sekunden/2.0,"dauerS":sekunden},
                    {"id":"lang-b","pfad":"lang-b.wav","spur":1,"startTakt":0,
                    "laengeTakte":sekunden/2.0,"dauerS":sekunden}]
            }),
            "live-audio",
        )
        .unwrap()
    }
    fn metadata(p: &Project) -> (PatternPreviewPlan, Vec<AudioAbschnitt>) {
        (
            crate::projekt::planung::compile_arrangement_pattern_plan(p, 48000).unwrap(),
            audio_abschnitte(p, 48000).unwrap(),
        )
    }
    #[test]
    fn lange_mehrspurmetadaten_brauchen_keine_dauerlangen_rootpuffer() {
        for (spuren, sekunden) in [(4, 180.0), (2, 300.0), (8, 120.0), (32, 7200.0)] {
            let p = projekt(spuren, sekunden);
            let (plan, audio) = metadata(&p);
            let alt = arbeitsbedarf(&p, &plan, false)
                .expect_err("Gegenfall muss das Packbudget überschreiten");
            assert!(alt.contains("192 MiB"), "{alt}");
            let liste = liste(&p, &plan, &audio, &[])
                .unwrap()
                .expect("Flache Audiofläche darf streamen");
            assert_eq!(liste.frames, plan.frames as usize);
            assert_eq!(liste.clips.len(), 2);
            assert_eq!(liste.ketten.len(), spuren);
            assert_eq!(liste.bahnen.len(), spuren);
            assert!(
                liste
                    .clips
                    .iter()
                    .all(|c| c.dehnung == 1.0 && c.lokaler_warp.is_none())
            );
        }
    }
    #[test]
    fn live_audio_bewahrt_tatsaechliche_spurfolge_pegel_balance_stumm_und_solo() {
        let mut p = projekt(2, 0.25);
        p.arrangements[0].track_ids.reverse();
        p.tracks[0].channel.gain_db = -6.0;
        p.tracks[0].channel.pan = -0.4;
        let (plan, audio) = metadata(&p);
        let l = liste(&p, &plan, &audio, &[]).unwrap().unwrap();
        let a = l
            .clips
            .iter()
            .find(|c| c.pfad.as_path() == std::path::Path::new("lang-a.wav"))
            .unwrap();
        assert_eq!(a.spur, 1);
        assert_eq!(a.gl, 1.0);
        assert_eq!(a.gr, 0.6);
        assert!((a.gain - crate::schnitt::db_zu_linear_bounce(-6.0)).abs() < 1e-6);
        p.tracks[0].channel.mute = true;
        let (plan, audio) = metadata(&p);
        let l = liste(&p, &plan, &audio, &[]).unwrap().unwrap();
        assert_eq!(l.clips.len(), 1);
        assert_eq!(l.clips[0].pfad, PathBuf::from("lang-b.wav"));
        p.tracks[0].channel.mute = false;
        p.tracks[0].channel.solo = true;
        let (plan, audio) = metadata(&p);
        let l = liste(&p, &plan, &audio, &[]).unwrap().unwrap();
        assert_eq!(l.clips.len(), 1);
        assert_eq!(l.clips[0].pfad, PathBuf::from("lang-a.wav"));
    }
    #[test]
    fn komplexe_und_unvollstaendig_abbildbare_semantik_bleibt_beim_pack() {
        let basis = projekt(2, 0.25);
        let mut varianten = Vec::new();
        let mut p = basis.clone();
        p.tracks[0].channel.trim_db = 1.0;
        varianten.push(p);
        let mut p = basis.clone();
        p.tracks[0].channel.eq[0] = 0.7;
        varianten.push(p);
        let mut p = basis.clone();
        p.tracks[0].channel.filter.position = 0.4;
        varianten.push(p);
        let mut p = basis.clone();
        p.tracks[0].channel.filter.kind = FilterKind::Lp;
        varianten.push(p);
        let mut p = basis.clone();
        p.tracks[0].channel.effects.push(crate::projekt::Effect {
            id: ObjectId("echo".into()),
            kind: crate::projekt::EffectKind::Echo,
            enabled: true,
            bypassed: false,
            mix: 0.2,
            beats: 1.0,
            length: 0.3,
            damping: 0.5,
            parameters: Default::default(),
        });
        varianten.push(p);
        let mut p = basis.clone();
        p.tracks[0].enabled = false;
        varianten.push(p);
        let mut p = basis.clone();
        p.clips[0].pitch_semitones = 1.0;
        varianten.push(p);
        let mut p = basis.clone();
        p.routes
            .iter_mut()
            .find(|r| matches!(r.from, RoutePort::Track(_)))
            .unwrap()
            .gain_db = 1.0;
        varianten.push(p);
        let mut p = basis.clone();
        p.clips[0].processing.push(crate::projekt::Processing {
            id: ObjectId("freeze".into()),
            kind: crate::projekt::ProcessingKind::Freeze,
            enabled: true,
            parameters: Default::default(),
            source_range: None,
            frequency_range_hz: None,
            result_source_id: None,
        });
        varianten.push(p);
        let mut p = basis.clone();
        if let ClipContent::Audio { warp, .. } = &mut p.clips[0].content {
            warp.enabled = true;
        }
        varianten.push(p);
        let mut p = basis.clone();
        let mut innen = p.arrangements[0].clone();
        innen.id = ObjectId("innen".into());
        innen.track_ids.clear();
        p.arrangements.push(innen);
        varianten.push(p);
        let mut p = basis.clone();
        p.automation.push(crate::projekt::AutomationLane {
            id: ObjectId("fahrt".into()),
            target_id: p.tracks[0].id.clone(),
            effect_id: None,
            rhythmus: None,
            parameter: "spurPegel".into(),
            enabled: true,
            mode: crate::projekt::AutomationMode::Read,
            points: vec![crate::projekt::AutomationPoint {
                id: ObjectId("punkt".into()),
                at: MusicalTime::ZERO,
                value: 0.5,
                curve: "linear".into(),
            }],
        });
        varianten.push(p);
        for p in varianten {
            let (plan, audio) = metadata(&p);
            assert!(liste(&p, &plan, &audio, &[]).unwrap().is_none());
        }
        let p = crate::projekt::navigation::tests::testprojekt();
        let (plan, audio) = metadata(&p);
        assert!(
            liste(&p, &plan, &audio, &[]).unwrap().is_none(),
            "Gruppen/Muster dürfen nicht verschwinden"
        );
        let (plan, mut audio) = metadata(&basis);
        audio[0].clip.start += 1;
        assert!(
            liste(&basis, &plan, &audio, &[]).unwrap().is_none(),
            "Beschnitt darf keine neue Hüllkante erfinden"
        );
    }
    #[test]
    fn neutrale_teilung_bleibt_eine_kanonische_nahtkette() {
        let mut p = projekt(2, 4.0);
        p.clips.retain(|c| c.track_id == p.tracks[0].id);
        let (plan, audio) = metadata(&p);
        let ganz = liste(&p, &plan, &audio, &[]).unwrap().unwrap();
        let original = p.clips[0].clone();
        let mut rechts = original.clone();
        p.clips[0].duration = MusicalTime::ticks(3840);
        if let ClipContent::Audio {
            source_duration, ..
        } = &mut p.clips[0].content
        {
            source_duration.0 = 2.0;
        }
        rechts.id = ObjectId("rechts".into());
        rechts.start = MusicalTime::ticks(3840);
        rechts.duration = MusicalTime::ticks(3840);
        if let ClipContent::Audio {
            source_start,
            source_duration,
            ..
        } = &mut rechts.content
        {
            source_start.0 = 2.0;
            source_duration.0 = 2.0;
        }
        p.clips.push(rechts);
        let (plan, audio) = metadata(&p);
        let geteilt = liste(&p, &plan, &audio, &[]).unwrap().unwrap();
        assert_eq!(
            ganz, geteilt,
            "Bestehender kanonischer Kettenmapper bleibt zuständig"
        );
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn echte_gehaltene_pcm_bloecke_klingen_wie_der_bisherige_kanonische_pack() {
        let ordner = crate::testordner::Testordner::neu("stream-paritaet");
        let mut p = projekt(2, 0.25);
        for (j, s) in p.sources.iter_mut().enumerate() {
            let path = ordner.join(format!("quelle-{j}.wav"));
            let pcm = (0..12000)
                .flat_map(|i| {
                    let t = i as f32;
                    [
                        (t * (0.073 + j as f32 * 0.017)).sin() * 0.15,
                        (t * 0.091).cos() * 0.08,
                    ]
                })
                .collect::<Vec<_>>();
            let mut w = crate::aufnahme::WavSchreiber::neu(&path, 48000, 2).unwrap();
            w.schreibe(&pcm).unwrap();
            w.sichere().unwrap();
            drop(w);
            s.location = path.to_string_lossy().into_owned();
        }
        p.tracks[0].channel.gain_db = -3.0;
        p.tracks[0].channel.pan = 0.25;
        p.clips[1].polarity = true;
        p.clips[1].offset_ms = 1.0;
        let (plan, audio) = metadata(&p);
        let l = liste(&p, &plan, &audio, &[]).unwrap().unwrap();
        let broker = Laufzeitbroker::speicherschonend();
        let mut bases = HashMap::new();
        for s in &p.sources {
            let h = Quellenhaltung::nehmen(PathBuf::from(&s.location).as_path(), &mut || false)
                .unwrap();
            let q = PcmQuelle::aus_haltung(&h, &mut || false)
                .unwrap()
                .mit_anker(Arc::clone(h.anker()));
            bases.insert(PathBuf::from(&s.location), Quellbasis::Blockweise(q));
        }
        let mut qs = Vec::new();
        let mut vorhalte = Vec::new();
        for c in &l.clips {
            let b = bases[&c.pfad].clone();
            let block = block_anfordern_mit(
                &broker,
                b.pcm_quelle().unwrap().clone(),
                0,
                Jobklasse::HoerbaresVorladen,
                None,
            )
            .await
            .unwrap();
            qs.push(Quelle::binde_basis(c, b, 48000));
            vorhalte.push(vec![block]);
        }
        let mut pcm = vec![0.0; l.frames * 2];
        let mut ketten = crate::schnitt_kette::Ketten::neu(&l.ketten, 48000, 0);
        let aktive = (0..l.clips.len()).collect::<Vec<_>>();
        crate::schnitt_spieler::rendere_fenster_vorgehalten(
            &l,
            &qs,
            &aktive,
            &vorhalte,
            0,
            &mut pcm,
            &mut ketten,
        );
        assert!(
            pcm.iter().any(|v| v.abs() > 0.01),
            "Keine Gleichheit stummer Puffer zählen"
        );
        let bereit = audio
            .into_iter()
            .map(|a| {
                let b = bases[&a.clip.pfad].clone();
                AudioBereit::binde(a, b, 48000)
            })
            .collect();
        let pack =
            crate::schnitt::arrangement::rendere(p, plan, &[], bereit, &[], false, &mut || false)
                .unwrap();
        let auftrag = crate::schnitt::Auftrag {
            tempo: 120.0,
            abtastrate: 48000,
            clips: Vec::new(),
            spuren: Vec::new(),
            master_db: 0.0,
        };
        let alt = crate::schnitt::rendere_arrangement_vorhoeren(
            &pack,
            &auftrag,
            None,
            false,
            None,
            &mut || false,
        )
        .unwrap();
        assert_eq!(pcm.len(), alt.pcm.len());
        let max = pcm
            .iter()
            .zip(alt.pcm)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(
            max <= 1e-6,
            "Streaming verändert kanonisches Stereo-PCM um {max}"
        );
    }
}
