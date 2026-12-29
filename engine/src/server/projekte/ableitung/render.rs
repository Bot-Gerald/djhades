//! Begrenzter Worker: derselbe Decoder und Kanalzug wie Vorschau/Export.
use super::types::Plan;
use crate::audio::arrangementkanal::KanonischerKanal;
use crate::ressourcen::quellanker::Quellenhaltung;
use crate::ressourcen::wellenfenster::{ANALYSE_FENSTER_FRAMES_MAX, analyse_fenster_ab};

pub(super) const ARBEIT_BYTES: u64 = 192 * 1024 * 1024;

/// Der Sockel jeder Ableitung: Dokumentkopien und Decoderhaltung, bemessen an der
/// Dateigrenze eines Projekts (`ablage::MAX_PROJECT_BYTES`, 64 MiB). Derselbe Posten
/// steht in [`budget`].
pub(super) const DOKUMENT_BYTES: u64 = crate::projekt::ablage::MAX_PROJECT_BYTES;

/// Was reines Planen im Haushalt haelt: Es liest das kanonische Projekt, nimmt die
/// Quellenhaltung und bestimmt Rate, Kanalzahl und Fassung — aber kein
/// Eingangsfenster, keine Ausgabe, keine DSP-Kette.
pub(super) const PLANEN_BYTES: u64 = DOKUMENT_BYTES;

/// Der Haushaltsbedarf eines Auftrags, bevor er laeuft.
///
/// Planen braucht [`PLANEN_BYTES`]. Rendern braucht das [`budget`] des mitgeschickten,
/// bestaetigten Plans — ohne Doppelarbeit, denn das ist dieselbe Rechnung, die der
/// Worker danach ohnehin anstellt.
pub(super) fn bedarf(w: &serde_json::Value) -> u64 {
    if w["tat"] == "ableitungPlanen" {
        return PLANEN_BYTES;
    }
    w.get("plan")
        .cloned()
        .and_then(|v| serde_json::from_value::<Plan>(v).ok())
        .and_then(|plan| budget(&plan).ok())
        .map_or(PLANEN_BYTES, |bytes| bytes.max(PLANEN_BYTES))
}

/// Prueft die Grenzen eines Plans und gibt seinen Speicherbedarf in Bytes zurueck.
pub(super) fn budget(plan: &Plan) -> Result<u64, String> {
    let inhalt = plan
        .bis_frame
        .checked_sub(plan.von_frame)
        .ok_or("Ungueltige Framegrenzen")?;
    if inhalt == 0
        || inhalt > ANALYSE_FENSTER_FRAMES_MAX
        || !(8_000..=192_000).contains(&plan.rate)
        || plan.kanaele == 0
    {
        return Err("Ableitung braucht 1 bis 4320000 Originalframes bei 8 bis 192 kHz".into());
    }
    if plan.frames < inhalt
        || plan.frames > inhalt + u64::from(plan.rate) * 10
        || plan.optionen.einblend_frames > plan.frames
        || plan.optionen.ausblend_frames > plan.frames
    {
        return Err("Fahne oder Blenden liegen ausserhalb der Ableitung".into());
    }
    // Eingangsfenster, Ausgabe, Decoderpakete, zwei DSP-Ketten (Nassdifferenz), Dokumentkopien.
    // Hall ist kleiner als der konservativ angesetzte Zweirsekunden-Stereoring.
    let fx = plan.kanal.effects.len() as u64;
    let bytes = inhalt * 8
        + plan.frames * 8
        + fx * (u64::from(plan.rate) * 2 * 8 + 65_536) * 2
        + DOKUMENT_BYTES;
    if bytes > ARBEIT_BYTES {
        return Err(format!(
            "Ableitung braucht {} MiB; Grenze 192 MiB, Bereich oder Effektzahl reduzieren",
            bytes.div_ceil(1024 * 1024)
        ));
    }
    Ok(bytes)
}

pub(super) fn rechnen(
    plan: &Plan,
    quelle: &Quellenhaltung,
    abbruch: &mut dyn FnMut() -> bool,
    fortschritt: &mut dyn FnMut(u64),
) -> Result<Vec<f32>, String> {
    budget(plan)?;
    let inhalt = (plan.bis_frame - plan.von_frame) as usize;
    let puffer = analyse_fenster_ab(quelle, plan.von_frame, inhalt as u64, abbruch)
        .map_err(|e| e.to_string())?;
    if puffer.frames() != inhalt {
        return Err("Die Quelle deckt den bestaetigten Originalframebereich nicht ab".into());
    }
    let mut kanal = KanonischerKanal::neu(&plan.kanal, plan.rate, plan.bpm)?;
    let mut trocken = if plan.optionen.nur_nass {
        let mut basis = plan.kanal.clone();
        basis.effects.retain(|e| {
            !matches!(
                e.kind,
                crate::projekt::EffectKind::Hall | crate::projekt::EffectKind::Echo
            )
        });
        Some(KanonischerKanal::neu(&basis, plan.rate, plan.bpm)?)
    } else {
        None
    };
    let mut pcm = Vec::new();
    pcm.try_reserve_exact(plan.frames as usize * 2)
        .map_err(|_| "Kein Speicher fuer die Ableitung")?;
    for n in 0..plan.frames as usize {
        if n % 2048 == 0 {
            if abbruch() {
                return Err("Ableitung abgebrochen".into());
            }
            fortschritt(n as u64);
        }
        let (l, r) = if n < inhalt {
            puffer.frame(n)
        } else {
            (0.0, 0.0)
        };
        let (l, r) = (l * plan.clip_gain, r * plan.clip_gain);
        let (mut l, mut r) = kanal.schritt(l, r);
        if let Some(trocken) = &mut trocken {
            let dry = if n < inhalt {
                puffer.frame(n)
            } else {
                (0.0, 0.0)
            };
            let dry = trocken.schritt(dry.0 * plan.clip_gain, dry.1 * plan.clip_gain);
            l -= dry.0;
            r -= dry.1;
        }
        if !l.is_finite() || !r.is_finite() {
            return Err("Ableitung hat einen nicht endlichen Pegel".into());
        }
        pcm.extend_from_slice(&[l, r]);
    }
    nachbereiten(&mut pcm, &plan.optionen, abbruch)?;
    fortschritt(plan.frames);
    Ok(pcm)
}

pub(super) fn nachbereiten(
    pcm: &mut [f32],
    optionen: &super::types::Optionen,
    abbruch: &mut dyn FnMut() -> bool,
) -> Result<(), String> {
    if !pcm.len().is_multiple_of(2) {
        return Err("Unvollstaendiger Stereoframe".into());
    }
    let frames = pcm.len() / 2;
    if optionen.rueckwaerts {
        for n in 0..frames / 2 {
            if n % 2048 == 0 && abbruch() {
                return Err("Ableitung abgebrochen".into());
            }
            pcm.swap(n * 2, (frames - 1 - n) * 2);
            pcm.swap(n * 2 + 1, (frames - 1 - n) * 2 + 1);
        }
    }
    for (n, frame) in pcm.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        if n % 2048 == 0 && abbruch() {
            return Err("Ableitung abgebrochen".into());
        }
        let ein = if optionen.einblend_frames > 0 {
            (n as f64 / optionen.einblend_frames.saturating_sub(1).max(1) as f64).min(1.0)
        } else {
            1.0
        };
        let aus = if optionen.ausblend_frames > 0 {
            ((frames - 1 - n) as f64 / optionen.ausblend_frames.saturating_sub(1).max(1) as f64)
                .min(1.0)
        } else {
            1.0
        };
        let gain = ein.min(aus) as f32;
        if gain != 1.0 {
            frame[0] *= gain;
            frame[1] *= gain;
        }
    }
    Ok(())
}
