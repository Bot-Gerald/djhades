//! Stereo-LOD lebt ausschließlich im tatsächlichen bereits admittierten Renderjob.
use crate::decode::GeteilterTrack;
use crate::projekt::ObjectId;
use std::sync::Arc;

/// Erst alle gleichzeitig gehaltenen Zusätze addieren, dann die größte serielle
/// Bauspitze oder den tatsächlichen Rendererpeak. Kein Summieren von exklusiven Phasen.
pub fn arbeitsbytes(
    samples: &[(ObjectId, GeteilterTrack)],
    rate: u32,
    render_peak: u64,
) -> Result<u64, String> {
    let mut resident = 0u64;
    let mut bau_extra = 0u64;
    for (i, (_, track)) in samples.iter().enumerate() {
        if samples[..i]
            .iter()
            .any(|(_, vorher)| Arc::ptr_eq(track, vorher))
        {
            continue;
        }
        let (bytes, peak) = track.sampler_stereo_arbeitsgrenzen(rate)?;
        resident = resident
            .checked_add(bytes)
            .ok_or("Stereo-Samplerarbeit läuft über")?;
        bau_extra = bau_extra.max(
            peak.checked_sub(bytes)
                .ok_or("Stereo-Samplerpeak unterschreitet seine gehaltenen Bytes")?,
        );
    }
    let metadata = samples
        .iter()
        .try_fold(0u64, |n, (id, _)| {
            n.checked_add((size_of::<(ObjectId, GeteilterTrack)>() + id.0.len()) as u64)
        })
        .ok_or("Stereo-Samplerkennungen laufen über")?;
    resident
        .checked_add(render_peak.max(bau_extra))
        .and_then(|n| n.checked_add(metadata))
        .ok_or_else(|| "Stereo-Samplerarbeit läuft über".into())
}

/// Aufruf IN der Brokerclosure, vor Mixer-/Clipaufbau und dem ersten Sample.
/// Gleicher Basiszeiger benutzt genau einen Workerzusatz, auch auf mehreren Spuren.
pub fn vorbereiten(
    samples: &[(ObjectId, GeteilterTrack)],
    rate: u32,
    abbruch: &mut dyn FnMut() -> bool,
) -> Result<Vec<(ObjectId, GeteilterTrack)>, String> {
    let mut worker: Vec<(ObjectId, GeteilterTrack)> = Vec::with_capacity(samples.len());
    for (i, (id, track)) in samples.iter().enumerate() {
        if abbruch() {
            return Err("Stereo-Samplerjob ersetzt".into());
        }
        let vorbereitet = if let Some(vorher) = samples[..i]
            .iter()
            .position(|(_, basis)| Arc::ptr_eq(track, basis))
        {
            Arc::clone(&worker[vorher].1)
        } else {
            let (max, _) = track.sampler_stereo_arbeitsgrenzen(rate)?;
            let result = track.sampler_stereo_fuer_rate(rate, abbruch)?;
            if result.sampler_worker_bytes() as u64 > max {
                return Err("Stereo-Samplerzusatz überschreitet seine vorherige Reserve".into());
            }
            result
        };
        if !vorbereitet.sampler_worker_bereit(rate) {
            return Err("Stereo-Samplerzielrate wurde nicht vor dem Rendern vorbereitet".into());
        }
        worker.push((id.clone(), vorbereitet));
    }
    Ok(worker)
}
