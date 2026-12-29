//! Ein Sequenzer-Clip auf die Rate des Geräts.
//!
//! Steuerpfad, nicht Echtzeit. Die Funktion läuft im Lade-Befehl (`ws::lade_clip`), nie im
//! Callback: Der Wandlerkern allokiert (Tabelle, Ausgabepuffer), und die Rechnung braucht Zeit (rund
//! 0,1 s für zwölf MiB). Der Callback bekommt danach einen fertigen Puffer, dessen Rate die des Geräts
//! ist — [`super::Clip::setze`] rechnet dann `basis = 1,0`, und [`super::Clip::naechstes`] liest bei
//! Tonfaktor 1 genau auf den Gitterpunkten: ohne Interpolation, ohne Rechnung, ohne Allokation.
//!
//! ## Warum
//!
//! Hier läuft dieselbe Wandlung wie im Export und im Schnittspieler: der bandbegrenzte Kern der Offlinestufe.

use crate::audio::dsp::{Stufe, Wandler, ausgabelaenge, kern_fuer};
use crate::decode::{SEQUENZER_CLIP_PCM_BYTES_MAX, TrackPuffer};

/// Bringt `puffer` auf `geraete_rate`. `None`, wenn es nichts zu tun gibt oder das Ergebnis die Grenze
/// des Sequenzer-Clips überschritte — dann gilt das Original (siehe die Moduldoku).
///
/// Allokiert und rechnet: nur im Steuerpfad rufen, nie im Callback.
pub fn clip_fuer_geraet(puffer: &TrackPuffer, geraete_rate: u32) -> Option<TrackPuffer> {
    let von = puffer.abtastrate();
    let frames = puffer.frames();
    if von == 0 || geraete_rate == 0 || von == geraete_rate || frames == 0 {
        return None;
    }
    let frames_aus = ausgabelaenge(von, geraete_rate, frames as u64);
    let bytes = frames_aus.saturating_mul(size_of::<f32>() as u64);
    if bytes > SEQUENZER_CLIP_PCM_BYTES_MAX as u64 {
        return None;
    }
    // Dieselbe Mischung wie im Callback (`Clip::naechstes`), Frame für Frame in f32.
    let mono: Vec<f32> = (0..frames)
        .map(|i| {
            let (links, rechts) = puffer.frame(i);
            (links + rechts) * 0.5
        })
        .collect();
    let mut strom = Wandler::fuer_raten(kern_fuer(Stufe::Offline), 1, von, geraete_rate);
    let mut aus = vec![0.0f32; frames_aus as usize];
    let (_, erzeugt) = strom.verarbeite(&mono, &mut aus);
    let spuelung = strom.abschliessen(&mut aus[erzeugt..]);
    // Wie `schnitt::wandle_rate`: `round(Frames · nach / von)`; der Strom liefert höchstens ein Frame mehr.
    let soll = ((frames as f64) * f64::from(geraete_rate) / f64::from(von)).round() as usize;
    let laenge = soll.min(erzeugt + spuelung);
    if laenge == 0 {
        return None;
    }
    aus.truncate(laenge);
    Some(TrackPuffer::aus_samples(
        aus.into_boxed_slice(),
        1,
        geraete_rate,
        laenge,
    ))
}

#[cfg(test)]
mod tests {
    use super::super::Clip;
    use super::*;
    use crate::haufenzaehler;
    use std::sync::Arc;

    /// Ein Stereo-Sinus: links `hz`, rechts dasselbe — `frames` Frames bei `rate`.
    fn sinus(frames: usize, rate: u32, hz: f64) -> TrackPuffer {
        let mut pcm = Vec::with_capacity(frames * 2);
        for n in 0..frames {
            let x = (0.5 * (std::f64::consts::TAU * hz * n as f64 / f64::from(rate)).sin()) as f32;
            pcm.push(x);
            pcm.push(x);
        }
        TrackPuffer::aus_samples(pcm.into_boxed_slice(), 2, rate, frames)
    }

    /// Gleiche, ungültige und leere Fälle geben `None`: Der Aufrufer nimmt das Original, bitgleich.
    #[test]
    fn nichts_zu_tun_gibt_none() {
        let t = sinus(1_000, 48_000, 440.0);
        assert!(clip_fuer_geraet(&t, 48_000).is_none(), "gleiche Rate");
        assert!(clip_fuer_geraet(&t, 0).is_none(), "ungültige Geräterate");
        let leer = TrackPuffer::aus_samples(Box::new([]), 2, 44_100, 0);
        assert!(clip_fuer_geraet(&leer, 48_000).is_none(), "leerer Clip");
        let ohne_rate = TrackPuffer::aus_samples(vec![0.0; 8].into_boxed_slice(), 2, 0, 4);
        assert!(
            clip_fuer_geraet(&ohne_rate, 48_000).is_none(),
            "ungültige Dateirate"
        );
        // Kontrolle: Mit anderer Rate rechnet sie.
        assert!(clip_fuer_geraet(&sinus(1_000, 44_100, 440.0), 48_000).is_some());
    }

    /// Das Ergebnis ist Mono, hat die Geräterate und `round(Frames · nach / von)` Frames — für Aufwärts
    /// und Abwärts, Stereo und Mono.
    #[test]
    fn das_ergebnis_ist_mono_in_geraeterate_und_hat_die_erwartete_laenge() {
        for (von, nach, frames) in [
            (44_100u32, 48_000u32, 22_050usize),
            (96_000, 48_000, 96_000),
            (48_000, 96_000, 10_000),
            (44_100, 96_000, 12_345),
        ] {
            for kanaele in [1u16, 2] {
                let stereo = sinus(frames, von, 1_000.0);
                let t = if kanaele == 2 {
                    stereo
                } else {
                    let mono: Vec<f32> = (0..frames).map(|i| stereo.frame(i).0).collect();
                    TrackPuffer::aus_samples(mono.into_boxed_slice(), 1, von, frames)
                };
                let aus = clip_fuer_geraet(&t, nach).expect("gewandelt");
                let soll = (frames as f64 * f64::from(nach) / f64::from(von)).round() as usize;
                assert_eq!(aus.kanaele(), 1, "{von} → {nach}, {kanaele} Kanäle");
                assert_eq!(aus.abtastrate(), nach);
                assert_eq!(aus.frames(), soll, "{von} → {nach}: Länge");
                assert!(
                    (0..aus.frames()).any(|i| aus.frame(i).0.abs() > 0.3),
                    "{von} → {nach}: Es klingt nichts"
                );
            }
        }
    }

    /// Ein Stereoclip mit zwei gleichen Kanälen und derselbe Clip als Mono geben Bit für Bit dasselbe
    /// Ergebnis: Die Mischung `(l + r) · 0,5` ist für `l == r` exakt `l`.
    #[test]
    fn stereo_mit_gleichen_kanaelen_und_mono_geben_dasselbe() {
        let stereo = sinus(8_000, 44_100, 3_000.0);
        let mono: Vec<f32> = (0..stereo.frames()).map(|i| stereo.frame(i).0).collect();
        let mono = TrackPuffer::aus_samples(mono.into_boxed_slice(), 1, 44_100, stereo.frames());
        let a = clip_fuer_geraet(&stereo, 48_000).expect("Stereo");
        let b = clip_fuer_geraet(&mono, 48_000).expect("Mono");
        assert_eq!(a.frames(), b.frames());
        let abweichend =
            (0..a.frames()).position(|i| a.frame(i).0.to_bits() != b.frame(i).0.to_bits());
        assert_eq!(abweichend, None);
    }

    /// Die Grenze gilt dem Ergebnis, nicht der Quelle: Ein Clip knapp unter der Grenze, dessen gewandelte
    /// Fassung sie überschritte, bleibt linear (`None`); ein kleinerer bekommt seine Wandlung. Kontrolle
    /// in der Mitte: Dieselbe Quelle mit der kleineren Zielrate passt.
    #[test]
    fn die_grenze_gilt_dem_ergebnis() {
        // 1,45 Mio Stereo-Frames bei 44,1 kHz sind 11,1 MiB — unter der Grenze der Quelle von 12 MiB.
        let frames = 1_450_000usize;
        let gross = TrackPuffer::aus_samples(
            vec![0.0f32; frames * 2].into_boxed_slice(),
            2,
            44_100,
            frames,
        );
        assert!(
            gross.bytes() <= SEQUENZER_CLIP_PCM_BYTES_MAX,
            "Voraussetzung"
        );
        // Mono, auf 96 kHz: 1,45 Mio · 96/44,1 · 4 Byte = 12,6 MiB — über der Grenze.
        assert!(
            clip_fuer_geraet(&gross, 96_000).is_none(),
            "ein Ergebnis über der Grenze bleibt dem Original überlassen"
        );
        // Auf 48 kHz: 6,3 MB — passt.
        let ok = clip_fuer_geraet(&gross, 48_000).expect("48 kHz passt");
        assert!(ok.bytes() <= SEQUENZER_CLIP_PCM_BYTES_MAX);
    }

    /// Im Callback entsteht nichts: Ein gewandelter Clip wird aufgelegt, angeschlagen und gespielt;
    /// `Clip::setze`, `anschlag` und `naechstes` berühren den Haufen nicht — und bei gleicher Rate und
    /// Tonfaktor 1 liest der Clip genau auf den Gitterpunkten (`basis` 1,0): Der Ausgang ist Frame für Frame
    /// der Puffer selbst. Kontrolle: Die Wandlung selbst allokiert (der Zähler sieht sie).
    #[test]
    fn ein_gewandelter_clip_spielt_ohne_allokation_und_liest_auf_dem_gitter() {
        let original = sinus(20_000, 44_100, 1_000.0);
        haufenzaehler::nullen();
        let gewandelt = clip_fuer_geraet(&original, 48_000).expect("gewandelt");
        assert!(
            haufenzaehler::rufe() > 0,
            "das Messgerät sieht die Wandlung nicht"
        );
        let puffer = Arc::new(gewandelt);
        let mut clip = Clip::default();
        haufenzaehler::nullen();
        let verdraengt = clip.setze(Some(Arc::clone(&puffer)), 48_000.0);
        clip.anschlag(1.0, 1.0);
        haufenzaehler::nullen();
        let mut gelesen = 0usize;
        let mut abweichung = 0.0f32;
        while !clip.ruht() && gelesen + 1 < puffer.frames() {
            let wert = clip.naechstes();
            // Der Ausgang des Clips ist der Puffer selbst (Gitter, kein Bruch).
            abweichung = abweichung.max((wert - puffer.frame(gelesen).0).abs());
            gelesen += 1;
        }
        assert_eq!(
            (haufenzaehler::rufe(), haufenzaehler::freigegeben()),
            (0, 0),
            "das Spielen hat den Haufen berührt"
        );
        assert!(verdraengt.is_none());
        assert!(gelesen > 19_000, "der Clip lief nur {gelesen} Frames");
        assert_eq!(abweichung, 0.0, "kein Frame darf interpoliert sein");
    }
}
