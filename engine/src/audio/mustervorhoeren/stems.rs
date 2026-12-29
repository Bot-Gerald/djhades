//! Ein Lauf, viele Abgriffe: Referenz, Einzelspuren, Kanalreturns, Sendeingang und Gruppen eines
//! Sequenzer-Stemexports aus einem Render. Offline-Worker, nie Callback.
//!
//! Die Stimmen klingen in jedem Abgriff gleich; verschieden ist nur, was hinter den Kanälen
//! zusammengezählt wird. Darum laufen Stimmen und Kanäle nur einmal: je Stimme der volle Kanal und —
//! wo er additive Echo-/Hall-Sends rechnet — ein trockener daneben, und je Frame wird jeder Abgriff
//! aus diesen Kanalausgängen summiert, in derselben Reihenfolge wie die Summe im Mix. Das ist Sample
//! für Sample dasselbe wie ein Einzellauf je Abgriff (Test unten), nur einmal statt N-mal gerechnet.

use super::super::MIX_RUECKWEGE;
use super::super::arrangementkanal::{KanonischerKanal, effekt_aktiv};
use super::*;

/// Ein Abgriff: welche Spuren mit welchem Gewicht hineingehen, trocken oder durch den vollen Kanal.
#[derive(Debug, Clone, PartialEq)]
pub(crate) struct Abgriff {
    /// `(Spurindex im Plan, Gewicht)`, streng aufsteigend nach Index — dieselbe Additionsreihenfolge
    /// wie die Summe im Mix, darum Sample für Sample dieselbe Zahl.
    pub glieder: Vec<(usize, f32)>,
    /// Durch den Kanal ohne additive Echo-/Hall-Sends (die trockene Projektion); sonst der volle Kanal.
    pub trocken: bool,
}

/// Wo die Spuren abgegriffen werden.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) enum Abgriffsort {
    /// Das Instrument allein, vor dem Spurkanal.
    Instrument,
    /// Hinter den Inserts, vor Fader und Balance.
    VorFader,
    /// Hinter dem Spurkanal, vor den Bussen des Sequenzers.
    NachKanal,
    /// Hinter dem Mixer: Breite, Pan, Pumpen und Zug sind drin. Hinter den Spuren stehen als weitere Quellen die
    /// [`MIX_RUECKWEGE`](super::super::MIX_RUECKWEGE) Rückwege und zuletzt die Summe, wie der Beat sie rechnet.
    Mixer,
}

/// Der Zustand der Abgriffe im Stimmenmix ([`StereoInstrumentMix`]).
pub(super) struct Abgriffe {
    liste: Vec<Abgriff>,
    ort: Abgriffsort,
    /// Je Stimme ein trockener Kanal — nur, wo der volle Kanal wirklich additive Sends rechnet;
    /// sonst gleicht der trockene dem vollen Bit für Bit, und der volle wird mitbenutzt.
    trocken: Vec<Option<KanonischerKanal>>,
    nass_frame: Vec<(f32, f32)>,
    trocken_frame: Vec<(f32, f32)>,
}

impl Abgriffe {
    fn neu(
        plan: &PatternPreviewPlan,
        liste: Vec<Abgriff>,
        ort: Abgriffsort,
    ) -> Result<Self, String> {
        let im_mixer = ort == Abgriffsort::Mixer;
        let spuren = plan.tracks.len() + if im_mixer { MIX_RUECKWEGE + 1 } else { 0 };
        for abgriff in &liste {
            if abgriff
                .glieder
                .iter()
                .any(|(i, g)| *i >= spuren || !g.is_finite())
                || !abgriff.glieder.windows(2).all(|w| w[0].0 < w[1].0)
            {
                return Err("Stem-Abgriff nennt eine unbekannte oder doppelte Spur".into());
            }
        }
        let trocken = plan
            .tracks
            .iter()
            .map(|t| {
                let sends = t.channel.effects.iter().any(|e| {
                    !e.kind.ist_vollsignal_insert() && effekt_aktiv(&t.channel, e, || false)
                });
                // Im Mixer gehören Echo und Hall des Kanals zur Spur: Es gibt nur den vollen Kanal.
                if !sends || im_mixer {
                    return Ok(None);
                }
                // Derselbe Kanal wie die trockene Projektion des Einzellaufs: nur die Vollsignal-Inserts.
                let mut kanal = t.channel.clone();
                kanal.effects.retain(|e| e.kind.ist_vollsignal_insert());
                super::loese_torquellen(&mut kanal, &plan.tracks);
                KanonischerKanal::neu(&kanal, plan.sample_rate, plan.tempo_bpm).map(Some)
            })
            .collect::<Result<Vec<_>, String>>()?;
        Ok(Self {
            liste,
            ort,
            trocken,
            nass_frame: vec![(0.0, 0.0); spuren],
            trocken_frame: vec![(0.0, 0.0); spuren],
        })
    }

    pub(super) fn trocken_kanal(&mut self, index: usize) -> Option<&mut KanonischerKanal> {
        self.trocken.get_mut(index).and_then(Option::as_mut)
    }

    pub(super) fn saeubere(&mut self) {
        for kanal in self.trocken.iter_mut().flatten() {
            kanal.saeubere();
        }
    }
}

impl StereoInstrumentMix {
    /// Ein Frame aller Abgriffe ([`Mixer::rendere_pattern_abgriffe`]): je Stimme der volle und der
    /// trockene Kanal, dann je Abgriff seine Glieder — mit demselben Sequenzerpegel wie die Summe.
    pub(crate) fn naechste_abgriffe(
        &mut self,
        seq: &mut super::super::sequenzer::Sequenzer,
        pegel: f32,
        ziel: &mut [Vec<f32>],
    ) {
        self.schritt_vor_den_kanaelen();
        let Some(a) = self.abgriffe.as_mut() else {
            return;
        };
        if a.ort == Abgriffsort::Mixer {
            // Derselbe Weg wie der Beat (`StereoInstrumentMix::naechstes` mit den Bussen), nur einzeln mitgeschrieben.
            for (index, (s, &(l, r))) in self.stimmen.iter_mut().zip(&self.bus_frame).enumerate() {
                let kanal = s.kanal.schritt(l, r);
                self.kanal_frame[index] = if s.stumm { (0.0, 0.0) } else { kanal };
            }
            let (einzeln, rest) = a.nass_frame.split_at_mut(self.kanal_frame.len());
            let (rueckwege, summe) = rest.split_at_mut(MIX_RUECKWEGE);
            summe[0] = seq.busse_nach_kanal_einzeln(&self.kanal_frame, einzeln, rueckwege);
        } else {
            let vor_fader = a.ort == Abgriffsort::VorFader;
            for (index, (s, &(l, r))) in self.stimmen.iter_mut().zip(&self.bus_frame).enumerate() {
                let nass = if vor_fader {
                    s.kanal.schritt_vor_fader(l, r)
                } else {
                    s.kanal.schritt(l, r)
                };
                let trocken = match a.trocken.get_mut(index).and_then(Option::as_mut) {
                    Some(kanal) if vor_fader => kanal.schritt_vor_fader(l, r),
                    Some(kanal) => kanal.schritt(l, r),
                    None => nass,
                };
                let (nass, trocken) = if a.ort == Abgriffsort::Instrument {
                    ((l, r), (l, r))
                } else {
                    (nass, trocken)
                };
                a.nass_frame[index] = nass;
                a.trocken_frame[index] = trocken;
            }
        }
        for (abgriff, aus) in a.liste.iter().zip(ziel.iter_mut()) {
            let quelle = if abgriff.trocken {
                &a.trocken_frame
            } else {
                &a.nass_frame
            };
            let mut summe = (0.0f32, 0.0f32);
            for &(i, gewicht) in &abgriff.glieder {
                // Hinter den Spuren stehen im Mixer die Rückwege und die Summe: Sie haben keine Stimme und kein Stumm.
                if self.stimmen.get(i).is_none_or(|s| !s.stumm) {
                    summe.0 += quelle[i].0 * gewicht;
                    summe.1 += quelle[i].1 * gewicht;
                }
            }
            aus.push(summe.0 * pegel);
            aus.push(summe.1 * pegel);
        }
    }
}

/// Was der Einlauf höchstens an Arbeitsspeicher braucht — unabhängig von der Musikdauer: der
/// Vorrat des Beat-Stroms (Ereignisse, Effektwerke, Fahne), je Abgriff ein Block, die trockenen
/// Kanäle (ohne Echo-/Hallwerke, die fallen dort gerade weg) und ein gemeinsamer Return (ein Werk,
/// 8 s Stereo).
pub(crate) fn arbeitsbytes_abgriffe(
    plan: &PatternPreviewPlan,
    abgriffe: usize,
) -> Result<u64, String> {
    let je_abgriff = 480u64 * 2 * size_of::<f32>() as u64;
    arbeitsbytes_stream(plan)?
        .checked_add(
            (abgriffe as u64)
                .checked_mul(je_abgriff)
                .ok_or("Stemexport hat zu viele Abgriffe")?,
        )
        .and_then(|n| n.checked_add(u64::from(plan.sample_rate) * 8 * 8))
        .and_then(|n| n.checked_add(plan.tracks.len() as u64 * 64 * 1024))
        .ok_or_else(|| "Stem-Arbeitsbedarf ist zu groß".into())
}

/// Rechnet den Plan einmal und gibt Block für Block (höchstens 480 Frames) alle Abgriffe hinaus,
/// je Abgriff verschränktes Stereo; dahinter `tail_frames` Ausklang, ohne Kürzung (die Tailregel
/// des Exports entscheidet). Dieselben Blockgrenzen, derselbe Einschwingvorlauf und derselbe Pegel
/// wie der Einzellauf ([`rendere_stem`]) — darum Sample für Sample dieselben Zahlen.
type AbgriffAusgabe<'a> = dyn FnMut(&[Vec<f32>]) -> Result<(), String> + 'a;

pub(crate) fn rendere_abgriffe_stream(
    mut plan: PatternPreviewPlan,
    samples: &[(ObjectId, GeteilterTrack)],
    liste: Vec<Abgriff>,
    ort: Abgriffsort,
    tail_frames: usize,
    abbruch: &mut dyn FnMut() -> bool,
    ausgabe: &mut AbgriffAusgabe<'_>,
) -> Result<(), String> {
    let _ = arbeitsbytes_abgriffe(&plan, liste.len())?;
    if plan.frames == 0 {
        return Err("Renderbereich ist leer".into());
    }
    if tail_frames > plan.sample_rate as usize * FAHNE_MAX_S as usize {
        return Err("Stem-Ausklang überschreitet zehn Sekunden".into());
    }
    let total = plan
        .frames
        .checked_add(plan.vorlauf_frames)
        .ok_or("Renderlänge überläuft")?;
    let ende = total
        .checked_add(tail_frames as u64)
        .ok_or("Renderlänge überläuft")?;
    // Der Spurklang bleibt vor den Bussen des Sequenzers; „Wie im Mixer“ geht hindurch.
    let im_mixer = ort == Abgriffsort::Mixer;
    let (mut mixer, routing, mut mix) = bereite_stimmen(&mut plan, samples, false, im_mixer)?;
    if im_mixer {
        if !mix.mit_seqbussen() {
            return Err("Der Plan trägt keinen Mixer".into());
        }
        mixer.trenne_pattern_rueckwege();
    }
    let anzahl = liste.len();
    mix.abgriffe = Some(Box::new(Abgriffe::neu(&plan, liste, ort)?));
    let mut abgriffe: Vec<Vec<f32>> = (0..anzahl).map(|_| Vec::with_capacity(480 * 2)).collect();
    let mut payload = CallbackPayload::with_capacity(plan.timeline.event_count().max(1));
    // Dasselbe Einschwingen der Klang-/Pegelrampen wie im Einzellauf — auch die trockenen Kanäle.
    for _ in 0..(plan.sample_rate as usize * 2 / 5).div_ceil(480) {
        if abbruch() {
            return Err("Stemexport abgebrochen".into());
        }
        for a in &mut abgriffe {
            a.clear();
        }
        mixer.rendere_pattern_abgriffe(480, &payload, routing, &mut mix, &mut abgriffe);
    }
    mix.beginne_zeitlinie();
    let mut planner = BlockPlanner::new(plan.timeline).map_err(|e| e.to_string())?;
    let faktor = (10.0f64).powf(plan.gain_db / 20.0) as f32;
    let mut frame = 0u64;
    while frame < ende {
        if abbruch() {
            return Err("Stemexport abgebrochen".into());
        }
        if frame == total && mix.mix_fehler {
            return Err("Arrangementnoten haben keinen passenden vorbereiteten Instanzmix".into());
        }
        // Erst die Musik bis `total`, dann der Ausklang — beide im 480er-Raster ab ihrem Anfang.
        let grenze = if frame < total { total } else { ende };
        let n = (grenze - frame).min(480) as usize;
        planner
            .plan_block(frame, n as u32, &mut payload)
            .map_err(|e| e.to_string())?;
        for a in &mut abgriffe {
            a.clear();
        }
        mixer.rendere_pattern_abgriffe(n, &payload, routing, &mut mix, &mut abgriffe);
        for a in &mut abgriffe {
            for wert in a.iter_mut() {
                *wert *= faktor;
            }
        }
        // Vorgeschichte beeinflusst den Zustand, geht aber in keine Datei.
        let weg = plan.vorlauf_frames.saturating_sub(frame).min(n as u64) as usize;
        if weg > 0 {
            for a in &mut abgriffe {
                a.drain(..weg * 2);
            }
        }
        if weg < n {
            ausgabe(&abgriffe)?;
        }
        frame += n as u64;
    }
    if total == ende && mix.mix_fehler {
        return Err("Arrangementnoten haben keinen passenden vorbereiteten Instanzmix".into());
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::planung::{Renderlaenge, compile_sequencer_render_laenge};

    /// Ein Studioprojekt mit vier klingenden Spuren, Echo-Send auf zwei, einem Hall dahinter und
    /// verschiedenen Fadern — alles, was eine Projektion vom Mix unterscheiden kann.
    fn projekt() -> crate::projekt::Project {
        let schritte = |an: &[usize]| (0..16).map(|s| an.contains(&s)).collect::<Vec<bool>>();
        let mut p = crate::projekt::migration::migrate(
            &serde_json::json!({"sequenzer":{
                "bpm": 124.0, "laeuft": true, "gainDb": 0.0,
                "muster": [
                    schritte(&[0, 4, 8, 12]),
                    schritte(&[4, 12]),
                    schritte(&[1, 3, 5, 7, 9, 11, 13, 15]),
                    schritte(&[2, 6, 10]),
                ]
            }}),
            "einlauf",
        )
        .unwrap();
        p.mixer.sequencer_effect = None;
        let echo = crate::projekt::Effect {
            id: crate::projekt::ObjectId("einlauf-echo".into()),
            kind: crate::projekt::EffectKind::Echo,
            enabled: true,
            bypassed: false,
            mix: 0.6,
            beats: 0.375,
            length: 0.5,
            damping: 0.2,
            parameters: crate::projekt::Parameters::new(),
        };
        // Die Spuren der Folge, in der Reihenfolge des Plans.
        let ids: Vec<_> = plan(&p).tracks.iter().map(|t| t.id.clone()).collect();
        for (n, id) in ids.iter().enumerate() {
            let t = p.tracks.iter_mut().find(|t| &t.id == id).unwrap();
            t.channel.effects.clear();
            t.channel.effect_send = 0.0;
            t.channel.gain_db = -1.5 * n as f64;
            t.channel.pan = [-0.4, 0.2, 0.0, 0.5][n % 4];
            if n == 1 || n == 2 {
                t.channel.effect_send = 0.7;
                let mut e = echo.clone();
                e.id = crate::projekt::ObjectId(format!("einlauf-echo-{n}"));
                t.channel.effects.push(e);
                let mut hall = echo.clone();
                hall.id = crate::projekt::ObjectId(format!("einlauf-hall-{n}"));
                hall.kind = crate::projekt::EffectKind::Hall;
                t.channel.effects.push(hall);
            }
        }
        p
    }

    fn plan(p: &crate::projekt::Project) -> PatternPreviewPlan {
        compile_sequencer_render_laenge(p, None, Renderlaenge::Durchlaeufe(2), 48_000).unwrap()
    }

    fn einlauf(
        p: &crate::projekt::Project,
        liste: Vec<Abgriff>,
        (vor_kanal, vor_fader): (bool, bool),
        tail: usize,
    ) -> Vec<Vec<f32>> {
        let ort = match (vor_kanal, vor_fader) {
            (true, _) => Abgriffsort::Instrument,
            (_, true) => Abgriffsort::VorFader,
            _ => Abgriffsort::NachKanal,
        };
        let mut aus = vec![Vec::new(); liste.len()];
        rendere_abgriffe_stream(
            plan(p),
            &[],
            liste,
            ort,
            tail,
            &mut || false,
            &mut |block| {
                for (ziel, quelle) in aus.iter_mut().zip(block) {
                    ziel.extend_from_slice(quelle);
                }
                Ok(())
            },
        )
        .unwrap();
        aus
    }

    fn bits(pcm: &[f32]) -> Vec<u32> {
        pcm.iter().map(|x| x.to_bits()).collect()
    }

    /// Der Einlauf gleicht den Einzelläufen: Referenz, jede trockene Einzelspur, jede volle
    /// Spur mit Send, der gewichtete Sendeingang und eine Gruppe — jeder Abgriff Sample für
    /// Sample gleich dem eigenen Lauf über `rendere_stem`, in allen drei Abgriffsarten (nach
    /// Kanal, vor Fader, Instrument).
    #[test]
    fn einlauf_ist_bitgleich_mit_dem_einzellauf_je_projektion() {
        let p = projekt();
        let spuren = plan(&p).tracks.len();
        assert!(spuren >= 4);
        let tail = 24_000;
        for (vor_kanal, vor_fader) in [(false, false), (false, true), (true, false)] {
            let alle: Vec<_> = (0..spuren).map(|i| (i, 1.0)).collect();
            let mut liste = vec![Abgriff {
                glieder: alle.clone(),
                trocken: false,
            }];
            let mut erwartet = vec![StemSignal {
                tracks: None,
                before_channel: vor_kanal,
                before_fader: vor_fader,
                dry: false,
                send_mix: false,
                tail_frames: tail,
            }];
            let ids: Vec<_> = plan(&p).tracks.iter().map(|t| t.id.clone()).collect();
            for (i, id) in ids.iter().enumerate() {
                for trocken in [true, false] {
                    liste.push(Abgriff {
                        glieder: vec![(i, 1.0)],
                        trocken,
                    });
                    erwartet.push(StemSignal {
                        tracks: Some(vec![id.clone()]),
                        before_channel: vor_kanal,
                        before_fader: vor_fader,
                        dry: trocken,
                        send_mix: false,
                        tail_frames: tail,
                    });
                }
            }
            let sends: Vec<_> = plan(&p)
                .tracks
                .iter()
                .enumerate()
                .map(|(i, t)| (i, t.channel.effect_send as f32))
                .collect();
            liste.push(Abgriff {
                glieder: sends,
                trocken: false,
            });
            erwartet.push(StemSignal {
                tracks: None,
                before_channel: vor_kanal,
                before_fader: vor_fader,
                dry: false,
                send_mix: true,
                tail_frames: tail,
            });
            liste.push(Abgriff {
                glieder: vec![(0, 1.0), (2, 1.0)],
                trocken: true,
            });
            erwartet.push(StemSignal {
                tracks: Some(vec![ids[0].clone(), ids[2].clone()]),
                before_channel: vor_kanal,
                before_fader: vor_fader,
                dry: true,
                send_mix: false,
                tail_frames: tail,
            });
            let neu = einlauf(&p, liste, (vor_kanal, vor_fader), tail);
            for (k, signal) in erwartet.iter().enumerate() {
                let alt = rendere_stem(plan(&p), &[], signal, &mut || false).unwrap();
                assert_eq!(alt.len(), neu[k].len(), "Abgriff {k}, Länge");
                assert_eq!(
                    bits(&alt),
                    bits(&neu[k]),
                    "Abgriff {k} ({vor_kanal}, {vor_fader}) weicht vom Einzellauf ab"
                );
            }
            assert!(
                neu[0].iter().any(|x| x.abs() > 0.01),
                "Kontrolle: die Referenz klingt"
            );
            // Kontrolle: die trockene und die volle Projektion einer Spur MIT Send unterscheiden
            // sich (sonst prüfte der Vergleich die Sends nicht); ohne Kanal fällt der Unterschied weg.
            // Referenz an 0, danach je Spur trocken/voll: zweite Spur an 3/4.
            let (trocken, voll) = (&neu[3], &neu[4]);
            let abstand = trocken
                .iter()
                .zip(voll.iter())
                .map(|(a, b)| (a - b).abs())
                .fold(0.0f32, f32::max);
            if vor_kanal {
                assert_eq!(abstand, 0.0);
            } else {
                assert!(abstand > 0.001, "Send wirkt: {abstand}");
            }
        }
    }

    /// Eine Fahrt auf einen Effektregler läuft auch in den Stems: der Drive einer Sättigung von 0 auf 24 dB über
    /// das Muster.
    #[test]
    fn effektfahrt_laeuft_auch_in_den_stems() {
        use crate::projekt::{
            AutomationLane, AutomationMode, AutomationPoint, Effect, EffectKind, MusicalTime,
            ObjectId,
        };
        let mut ohne = projekt();
        let spur = plan(&ohne).tracks[3].id.clone();
        let fx = ObjectId("stem-fahrt-fx".into());
        ohne.tracks
            .iter_mut()
            .find(|t| t.id == spur)
            .unwrap()
            .channel
            .effects
            .push(Effect {
                id: fx.clone(),
                kind: EffectKind::Saturation,
                enabled: true,
                bypassed: false,
                mix: 1.0,
                beats: 1.0,
                length: 0.5,
                damping: 0.5,
                parameters: crate::projekt::effekt_parameter::default_effekt_parameter(
                    EffectKind::Saturation,
                ),
            });
        let mut mit = ohne.clone();
        let muster_id = mit
            .global_sequencer
            .as_ref()
            .unwrap()
            .state
            .playing_pattern_id
            .clone();
        let muster = mit.patterns.iter_mut().find(|m| m.id == muster_id).unwrap();
        let bahn = ObjectId("stem-fahrt".into());
        muster.automation_ids.push(bahn.clone());
        let punkt = |nr: u32, at: MusicalTime, value: f64| AutomationPoint {
            id: ObjectId(format!("stem-fahrt-p{nr}")),
            at,
            value,
            curve: "linear".into(),
        };
        let punkte = vec![
            punkt(0, MusicalTime::ZERO, 0.0),
            punkt(1, muster.length, 24.0),
        ];
        mit.automation.push(AutomationLane {
            id: bahn,
            target_id: spur.clone(),
            effect_id: Some(fx),
            parameter: "driveDb".into(),
            enabled: true,
            mode: AutomationMode::Read,
            points: punkte,
            rhythmus: None,
        });
        mit.validate().unwrap();
        let abgriff = || {
            vec![Abgriff {
                glieder: vec![(3, 1.0)],
                trocken: false,
            }]
        };
        let neu = einlauf(&mit, abgriff(), (false, false), 9_600);
        let signal = StemSignal {
            tracks: Some(vec![spur]),
            before_channel: false,
            before_fader: false,
            dry: false,
            send_mix: false,
            tail_frames: 9_600,
        };
        let alt = rendere_stem(plan(&mit), &[], &signal, &mut || false).unwrap();
        assert_eq!(bits(&alt), bits(&neu[0]), "Stem und Einzellauf");
        let gerade = einlauf(&ohne, abgriff(), (false, false), 9_600);
        let abstand = |a: &[f32], b: &[f32]| {
            a.iter()
                .zip(b)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0f32, f32::max)
        };
        let wirkung = abstand(&neu[0], &gerade[0]);
        assert!(
            wirkung > 0.01,
            "Kontrolle: Die Fahrt muss zu hören sein ({wirkung})"
        );
    }

    /// Summe der Stems = Mix, bitgleich: Ohne Sends und mit Pegel 0 dB ergibt die Summe der
    /// trockenen Einzelspuren in Spurreihenfolge (f32) Bit für Bit die Referenz — dieselbe
    /// Additionsfolge wie der Mix. Kontrolle: ein vertauschter Pegel einer Spur fällt auf.
    #[test]
    fn summe_der_einzelspuren_ist_bitgleich_der_referenz() {
        let mut p = projekt();
        for t in &mut p.tracks {
            t.channel.effect_send = 0.0;
        }
        let spuren = plan(&p).tracks.len();
        let mut liste = vec![Abgriff {
            glieder: (0..spuren).map(|i| (i, 1.0)).collect(),
            trocken: false,
        }];
        for i in 0..spuren {
            liste.push(Abgriff {
                glieder: vec![(i, 1.0)],
                trocken: true,
            });
        }
        let neu = einlauf(&p, liste, (false, false), 9_600);
        let referenz = &neu[0];
        let mut summe = vec![0.0f32; referenz.len()];
        for stem in &neu[1..] {
            for (s, x) in summe.iter_mut().zip(stem) {
                *s += *x;
            }
        }
        assert_eq!(
            bits(referenz),
            bits(&summe),
            "Summe der Stems = Mix, Bit für Bit"
        );
        assert!(referenz.iter().any(|x| x.abs() > 0.01));
        let mut falsch = summe.clone();
        for (f, x) in falsch.iter_mut().zip(&neu[2]) {
            *f += *x * 0.001;
        }
        assert_ne!(
            bits(referenz),
            bits(&falsch),
            "Kontrolle erkennt einen falschen Stem"
        );
    }

    #[test]
    fn arbeitsvorrat_haengt_nicht_an_der_dauer() {
        let p = projekt();
        let kurz =
            compile_sequencer_render_laenge(&p, None, Renderlaenge::Takte(1), 48_000).unwrap();
        let lang =
            compile_sequencer_render_laenge(&p, None, Renderlaenge::Takte(160), 48_000).unwrap();
        assert!(
            lang.frames * 8 > 64 * 1024 * 1024,
            "160 Takte sprengen einen Vorrat von 64 MiB"
        );
        let a = arbeitsbytes_abgriffe(&kurz, 40).unwrap();
        let b = arbeitsbytes_abgriffe(&lang, 40).unwrap();
        // Nur die Ereignisliste wächst mit, nicht das PCM.
        assert!(b - a < 8 * 1024 * 1024, "{a} gegen {b}");
        assert!(b < 192 * 1024 * 1024);
        let mut frames = 0u64;
        rendere_abgriffe_stream(
            lang,
            &[],
            vec![Abgriff {
                glieder: vec![(0, 1.0)],
                trocken: true,
            }],
            Abgriffsort::NachKanal,
            0,
            &mut || false,
            &mut |block| {
                frames += block[0].len() as u64 / 2;
                Ok(())
            },
        )
        .unwrap();
        let erwartet = compile_sequencer_render_laenge(&p, None, Renderlaenge::Takte(160), 48_000)
            .unwrap()
            .frames;
        assert_eq!(frames, erwartet, "alle 160 Takte, nichts abgeschnitten");
    }
}
