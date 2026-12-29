//! Dateirender mit derselben Ereignisleitung wie die begrenzte Vorhörung.
use super::*;

/// Der PCM-Arbeitsvorrat ist unabhängig von Musikdauer und Vorgeschichte.
/// Zeitlinie und Payload bleiben begrenzt und werden doppelt gezählt.
pub(crate) fn arbeitsbytes_stream(plan: &PatternPreviewPlan) -> Result<u64, String> {
    let effects = plan
        .tracks
        .iter()
        .map(|t| {
            t.channel
                .effects
                .iter()
                .filter(|e| super::super::arrangementkanal::effekt_aktiv(&t.channel, e, || false))
                .count() as u64
        })
        .sum::<u64>();
    if effects > 32 {
        return Err("Mehr als 32 Instrument-Effekte überschreiten den Renderbereich".into());
    }
    (plan.timeline.event_count() as u64)
        .checked_mul(2 * size_of::<crate::projekt::planung::CallbackEvent>() as u64)
        .and_then(|n| n.checked_add(effects * u64::from(plan.sample_rate) * 8 * 8))
        .and_then(|n| n.checked_add(u64::from(plan.sample_rate) * FAHNE_MAX_S * 8))
        .and_then(|n| n.checked_add(32 * 1024 * 1024 + 1024 * 1024))
        .ok_or_else(|| "Render-Arbeitsbedarf ist zu groß".into())
}

const NAHT_S: f64 = 0.01;

/// Die Naht einer Datei, die in sich schließt.
///
/// Nach dem Vorlauf ist jeder Nachklang eingeschwungen, Ende und Anfang passen zusammen. Was aber über Anschläge hinweg
/// weiterschwingt (die Phase des einfachen Kicks, eine freie Bewegung), steht am Ende anders als am Anfang: Dort spränge
/// die Welle bei jedem Umlauf.
pub(super) struct Naht {
    vor: Vec<[f32; 2]>,
    anfang: u64,
    ende: u64,
    laenge: u64,
}

impl Naht {
    pub(super) fn neu(vorlauf_frames: u64, frames: u64, abtastrate: u32) -> Self {
        let laenge = ((NAHT_S * f64::from(abtastrate)) as u64)
            .min(vorlauf_frames)
            .min(frames);
        Self {
            vor: Vec::with_capacity(laenge as usize),
            anfang: vorlauf_frames,
            ende: vorlauf_frames + frames,
            laenge,
        }
    }

    /// Ein gerechneter Block ab Frame `von`, gezählt ab dem Beginn des Vorlaufs.
    pub(super) fn fuehre(&mut self, von: u64, block: &mut [f32]) {
        for (f, frame) in (von..).zip(block.as_chunks_mut::<2>().0) {
            if f < self.anfang {
                if f + self.laenge >= self.anfang {
                    self.vor.push(*frame);
                }
                continue;
            }
            let Some(k) = (f + self.laenge).checked_sub(self.ende) else {
                continue;
            };
            let Some(vorher) = self.vor.get(k as usize) else {
                continue;
            };
            let anteil = (k + 1) as f64 / self.laenge as f64;
            let g = 0.5 - 0.5 * (std::f64::consts::PI * anteil).cos();
            for (wert, ziel) in frame.iter_mut().zip(vorher) {
                *wert += ((f64::from(*ziel) - f64::from(*wert)) * g) as f32;
            }
        }
    }
}

/// Ein Mixer, Planer und StereoInstrumentMix über die gesamte Fassung.
/// Die Ausgabegrenzen ändern keine DSP-Blockgrenze; der Fahnenvorrat bleibt 10 s.
pub(crate) fn rendere_roh_stream(
    mut plan: PatternPreviewPlan,
    samples: &[(ObjectId, GeteilterTrack)],
    soll_abbrechen: &mut dyn FnMut() -> bool,
    ausgabe: &mut dyn FnMut(&[f32]) -> Result<(), String>,
) -> Result<(), String> {
    let _ = arbeitsbytes_stream(&plan)?;
    if plan.frames == 0 {
        return Err("Renderbereich ist leer".into());
    }
    let total = plan
        .frames
        .checked_add(plan.vorlauf_frames)
        .ok_or("Renderlänge überläuft")?;
    // Durch die Busse des Sequenzers, wie `rendere_roh`: Stück und Strom bleiben bitgleich.
    let (mut mixer, routing, mut stimmenmix) = bereite_stimmen(&mut plan, samples, false, true)?;
    let mut payload = CallbackPayload::with_capacity(plan.timeline.event_count().max(1));
    let mut block = [0.0f32; 480 * 2];
    for _ in 0..(plan.sample_rate as usize * 2 / 5).div_ceil(480) {
        if soll_abbrechen() {
            return Err("Render abgebrochen".into());
        }
        mixer.rendere_pattern_roh(&mut block, &payload, routing, &mut stimmenmix);
    }
    stimmenmix.beginne_zeitlinie();
    let mut planner = BlockPlanner::new(plan.timeline).map_err(|e| e.to_string())?;
    let faktor = (10.0f64).powf(plan.gain_db / 20.0) as f32;
    let mut naht = plan
        .nahtlos
        .then(|| Naht::neu(plan.vorlauf_frames, plan.frames, plan.sample_rate));
    let mut frame = 0u64;
    while frame < total {
        if soll_abbrechen() {
            return Err("Render abgebrochen".into());
        }
        let n = (total - frame).min(480) as usize;
        planner
            .plan_block(frame, n as u32, &mut payload)
            .map_err(|e| e.to_string())?;
        mixer.rendere_pattern_roh(&mut block[..n * 2], &payload, routing, &mut stimmenmix);
        for wert in &mut block[..n * 2] {
            *wert *= faktor;
        }
        if let Some(naht) = &mut naht {
            naht.fuehre(frame, &mut block[..n * 2]);
        }
        // Vorgeschichte beeinflusst den Zustand, geht aber nicht in die Datei.
        let weg = plan.vorlauf_frames.saturating_sub(frame).min(n as u64) as usize;
        if weg < n {
            ausgabe(&block[weg * 2..n * 2])?;
        }
        frame += n as u64;
    }
    if stimmenmix.mix_fehler {
        return Err("Arrangementnoten haben keinen passenden vorbereiteten Instanzmix".into());
    }
    // Nahtlos: Der Ausklang liegt aus dem Vorlauf schon am Anfang der Datei.
    if plan.nahtlos {
        return Ok(());
    }
    let fahnen_frames = plan.sample_rate as usize * FAHNE_MAX_S as usize;
    let mut fahne = Vec::with_capacity(fahnen_frames * 2);
    while fahne.len() / 2 < fahnen_frames {
        if soll_abbrechen() {
            return Err("Render abgebrochen".into());
        }
        let n = 480.min(fahnen_frames - fahne.len() / 2);
        planner
            .plan_block(total + fahne.len() as u64 / 2, n as u32, &mut payload)
            .map_err(|e| e.to_string())?;
        mixer.rendere_pattern_roh(&mut block[..n * 2], &payload, routing, &mut stimmenmix);
        for wert in &mut block[..n * 2] {
            *wert *= faktor;
        }
        fahne.extend_from_slice(&block[..n * 2]);
        if mixer.pattern_ruht() && stimmenmix.ruht() {
            break;
        }
    }
    // Greift der Deckel mitten im Klang, endet die Datei weich.
    let behalten = crate::schnitt::fahne_ausblenden(&mut fahne, plan.sample_rate);
    for block in fahne[..behalten * 2].chunks(480 * 2) {
        if soll_abbrechen() {
            return Err("Render abgebrochen".into());
        }
        ausgabe(block)?;
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eine Schleife springt nicht, auch wenn ein Ton über die Naht schwingt und am Ende anders steht als am Anfang.
    /// Kontrolle: dieselbe Welle ohne die Blende. Und wo Ende und Anfang schon zusammenpassen, bleibt alles Bit für Bit.
    #[test]
    fn nahtlos_schliesst_auch_bei_freier_phase() {
        const VOR: u64 = 4_800;
        const FRAMES: u64 = 9_600;
        const BLENDE: usize = 480;
        let welle = |hz: f64| -> Vec<f32> {
            (0..VOR + FRAMES)
                .flat_map(|f| {
                    let x = (std::f64::consts::TAU * hz * f as f64 / 48_000.0).sin() as f32;
                    [x, -0.5 * x]
                })
                .collect()
        };
        // In Blöcken, die weder auf den Anfang noch auf das Ende fallen.
        let durch = |roh: &[f32]| -> Vec<f32> {
            let mut aus = roh.to_vec();
            let mut naht = Naht::neu(VOR, FRAMES, 48_000);
            let mut von = 0u64;
            for block in aus.chunks_mut(2 * 470) {
                naht.fuehre(von, block);
                von += block.len() as u64 / 2;
            }
            aus.split_off(VOR as usize * 2)
        };
        let sprung = |datei: &[f32]| (datei[0] - datei[datei.len() - 2]).abs();
        let steigung = |hz: f64| (std::f64::consts::TAU * hz / 48_000.0) as f32;

        // 52,5 Hz sind 5,25 Perioden Vorlauf und 10,5 je Datei: Der Anfang liegt auf einem Berg, das Ende im Tal.
        let frei = 52.5;
        let roh = welle(frei);
        let ohne = roh[VOR as usize * 2..].to_vec();
        let mit = durch(&roh);
        assert_eq!(mit.len(), FRAMES as usize * 2);
        assert!(
            sprung(&ohne) > 0.5,
            "Kontrolle: ohne Blende springt die Welle um {}",
            sprung(&ohne)
        );
        assert!(
            sprung(&mit) < 2.0 * steigung(frei),
            "mit Blende bleibt ein gewöhnlicher Schritt: {}",
            sprung(&mit)
        );
        let vorher = mit.len() - 2 * BLENDE;
        assert!(
            mit[..vorher] == ohne[..vorher],
            "davor bleibt alles, wie es ist"
        );

        // Acht Perioden je 4800 Frames: Vorlauf und Datei schließen von selbst.
        let glatt = welle(80.0);
        let mit = durch(&glatt);
        let ohne = &glatt[VOR as usize * 2..];
        let groesste = mit
            .iter()
            .zip(ohne)
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(groesste < 1e-6, "Gleiches bleibt gleich: {groesste}");
    }

    #[test]
    fn pattern_stream_ist_bitgleich_mit_automation_und_effektfahne() {
        use crate::projekt::noten::Notenziel;
        use crate::projekt::planung::compile_pattern_preview;
        let mut p = crate::projekt::navigation::tests::testprojekt();
        p.automation[0].points[0].value = 0.9;
        let mut punkt = p.automation[0].points[0].clone();
        punkt.id = ObjectId("stream-automation-ende".into());
        punkt.at = crate::projekt::MusicalTime::ticks(1600);
        punkt.value = 0.13;
        p.automation[0].points.push(punkt);
        let ziel = Notenziel {
            muster: ObjectId("muster".into()),
            instanz: None,
        };
        for effekt in [
            crate::projekt::EffectKind::Echo,
            crate::projekt::EffectKind::Hall,
        ] {
            let track = p
                .tracks
                .iter_mut()
                .find(|t| t.id.0 == "instrument")
                .unwrap();
            if let TrackContent::Instrument { instrument } = &mut track.content {
                instrument.name = "kick".into();
            }
            track.channel.effect_send = 1.0;
            // Dieselbe Effektvorlage wie die kanonischen Renderproben.
            track.channel.effects = vec![crate::projekt::Effect {
                id: ObjectId("stream-effekt".into()),
                kind: effekt,
                enabled: true,
                bypassed: false,
                mix: 0.8,
                beats: 0.25,
                length: 0.6,
                damping: 0.2,
                parameters: crate::projekt::Parameters::new(),
            }];
            let plan = || compile_pattern_preview(&p, &ziel, None, 48_000).unwrap();
            let ganz = rendere_roh(plan(), &[], &mut || false).unwrap();
            let mut gestueckelt = Vec::new();
            rendere_roh_stream(plan(), &[], &mut || false, &mut |block| {
                gestueckelt.extend_from_slice(block);
                Ok(())
            })
            .unwrap();
            assert_eq!(
                ganz.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
                gestueckelt.iter().map(|x| x.to_bits()).collect::<Vec<_>>()
            );
            assert!(ganz.iter().any(|x| x.abs() > 0.01));
        }
    }
}
