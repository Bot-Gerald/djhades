//! Blockweiser Transfer vor dem Master, mit genauem musikalischem Ende. Dies ist
//! ein Offline-Worker, kein Audio-Callback.
use super::*;

pub(crate) fn transfer_bytes(plan: &PatternPreviewPlan) -> Result<u64, String> {
    let effects = plan
        .tracks
        .iter()
        .flat_map(|t| &t.channel.effects)
        .filter(|e| e.enabled && !e.bypassed && e.mix > 0.0)
        .count() as u64;
    if effects > 32 {
        return Err("Mehr als 32 aktive Instrumenteffekte".into());
    }
    let events = plan.timeline.event_count() as u64;
    effects
        .checked_mul(u64::from(plan.sample_rate) * 8 * 8)
        .and_then(|n| {
            n.checked_add(events * size_of::<crate::projekt::planung::CallbackEvent>() as u64 * 2)
        })
        .and_then(|n| n.checked_add(32 * 1024 * 1024))
        .ok_or_else(|| "Transferarbeitsbedarf überläuft".into())
}

pub(crate) fn stream_transfer(
    mut plan: PatternPreviewPlan,
    samples: &[(ObjectId, GeteilterTrack)],
    abort: &mut dyn FnMut() -> bool,
    output: &mut dyn FnMut(&[f32]) -> Result<(), String>,
) -> Result<(), String> {
    if plan.frames == 0 || plan.tracks.len() > crate::audio::MAX_STIMMEN {
        return Err(
            "Transfer braucht einen nichtleeren Bereich innerhalb der Stimmenkapazität".into(),
        );
    }
    let end = plan
        .vorlauf_frames
        .checked_add(plan.frames)
        .ok_or("Transferbereich überläuft")?;
    // Der Transfer greift nach dem Spurkanal ab, vor den Bussen des Sequenzers.
    let (mut mixer, routing, mut mix) = bereite_stimmen(&mut plan, samples, false, false)?;
    let mut payload = CallbackPayload::with_capacity(plan.timeline.event_count().max(1));
    let mut block = [0.0f32; 960];
    for _ in 0..(plan.sample_rate as usize * 2 / 5).div_ceil(480) {
        if abort() {
            return Err("Transfer abgebrochen".into());
        }
        mixer.rendere_pattern_roh(&mut block, &payload, routing, &mut mix);
    }
    mix.beginne_zeitlinie();
    let mut planner = BlockPlanner::new(plan.timeline).map_err(|e| e.to_string())?;
    let gain = 10.0f64.powf(plan.gain_db / 20.0) as f32;
    let mut frame = 0u64;
    while frame < end {
        if abort() {
            return Err("Transfer abgebrochen".into());
        }
        let n = (end - frame).min(480) as usize;
        planner
            .plan_block(frame, n as u32, &mut payload)
            .map_err(|e| e.to_string())?;
        mixer.rendere_pattern_roh(&mut block[..n * 2], &payload, routing, &mut mix);
        if mix.mix_fehler {
            return Err("Transfernote hat keinen vorbereiteten Instanzmix".into());
        }
        let skip = plan.vorlauf_frames.saturating_sub(frame).min(n as u64) as usize;
        if skip < n {
            for value in &mut block[skip * 2..n * 2] {
                *value *= gain;
            }
            output(&block[skip * 2..n * 2])?;
        }
        frame += n as u64;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn transfer_streamt_160_takte_ohne_pcm_vollpuffer_und_ohne_kuerzung() {
        let p = crate::projekt::migration::migrate(
            &serde_json::json!({"sequenzer":{
                "bpm":200.0,"laeuft":true,"muster":[[true],[],[],[]]
            }}),
            "transfer-lang",
        )
        .unwrap();
        let kurz = crate::projekt::planung::compile_sequencer_render_laenge(
            &p,
            None,
            crate::projekt::planung::Renderlaenge::Takte(1),
            8_000,
        )
        .unwrap();
        let plan = crate::projekt::planung::compile_sequencer_render_laenge(
            &p,
            None,
            crate::projekt::planung::Renderlaenge::Takte(160),
            8_000,
        )
        .unwrap();
        let expected = plan.frames;
        let gegenprobe = crate::projekt::planung::compile_sequencer_render_laenge(
            &p,
            None,
            crate::projekt::planung::Renderlaenge::Takte(160),
            8_000,
        )
        .unwrap();
        let pcm_zuwachs = (expected - kurz.frames) * 8;
        // Der Mixer braucht unabhängig von der Länge rund 20 MB Initialisierung. Gemessen
        // wird deshalb der Zuwachs von einem auf 160 Takte.
        let messen = |plan, sammeln| {
            let mut frames = 0;
            let mut max_block = 0;
            let mut pcm = Vec::new();
            crate::haufenzaehler::nullen();
            stream_transfer(plan, &[], &mut || false, &mut |block| {
                frames += block.len() as u64 / 2;
                max_block = max_block.max(block.len());
                if sammeln {
                    pcm.extend_from_slice(block);
                }
                Ok(())
            })
            .unwrap();
            let genommen = crate::haufenzaehler::gezaehlt();
            std::hint::black_box(&pcm);
            (genommen, frames, max_block)
        };
        let (basis, _, _) = messen(kurz, false);
        let (genommen, frames, max_block) = messen(plan, false);
        assert_eq!(expected, 1_536_000);
        assert_eq!(frames, expected);
        assert!(max_block <= 960);
        assert!(
            genommen.saturating_sub(basis) < pcm_zuwachs / 4,
            "kurz {basis}, lang {genommen} Bytes vom Haufen gegen {pcm_zuwachs} Bytes PCM-Zuwachs"
        );
        // Kontrolle: Ein echter, zusätzlich gesammelter PCM-Vollpuffer muss
        // genau dieselbe Grenze reißen; keine gelockerte Nullmessung.
        let (mit_vollpuffer, _, _) = messen(gegenprobe, true);
        assert!(mit_vollpuffer.saturating_sub(basis) >= pcm_zuwachs / 4);
    }
}
