//! Ein gespeicherter Ausschnitt der ORIGINALquelle für ein Sampler-Pad.
//!
//! Steuerpfad: PCM und Blenden entstehen einmal im budgetierten Ladejob.
//! Callback, Muster-Render und Gerätewechsel lesen denselben Originalratenpuffer.

use serde::{Deserialize, Serialize};

use crate::decode::{SEQUENZER_CLIP_PCM_BYTES_MAX, TrackPuffer};
use crate::ressourcen::pcm_stream::{PcmQuelle, Quelleninfo};
use crate::schnitt::{Kante, Kurve, huellwert};

/// Alle Grenzen liegen in Frames der Originalquelle, nicht in Geräteframes.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Deserialize, Serialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct SampleAusschnitt {
    pub abtastrate: u32,
    pub anfang: u64,
    pub laenge: u64,
    pub einblend_frames: u64,
    pub ausblend_frames: u64,
    pub einblend_kurve: Kurve,
    pub ausblend_kurve: Kurve,
}

impl SampleAusschnitt {
    /// Eine fehlerhafte Grenze wird abgewiesen, niemals still auf die ganze Datei ersetzt.
    pub fn pruefe(&self, info: Quelleninfo) -> Result<(), String> {
        if self.abtastrate == 0 || self.abtastrate != info.abtastrate {
            return Err("Die Abtastrate des Ausschnitts passt nicht zur Originalquelle".into());
        }
        let ende = self
            .anfang
            .checked_add(self.laenge)
            .filter(|_| self.laenge > 0)
            .ok_or("Der Ausschnitt hat keine gültige Länge")?;
        if info.frames.is_none_or(|frames| ende > frames) {
            return Err("Der Ausschnitt liegt außerhalb der Originalquelle".into());
        }
        if self
            .einblend_frames
            .checked_add(self.ausblend_frames)
            .is_none_or(|summe| summe > self.laenge)
        {
            return Err("Die Blenden sind zusammen länger als der Ausschnitt".into());
        }
        let bytes = self
            .laenge
            .checked_mul(2 * size_of::<f32>() as u64)
            .ok_or("Der Ausschnitt ist zu groß")?;
        if bytes > SEQUENZER_CLIP_PCM_BYTES_MAX as u64 {
            return Err(
                "Der Ausschnitt benötigt mehr als 12 MiB PCM; einen kürzeren Ausschnitt wählen"
                    .into(),
            );
        }
        Ok(())
    }

    /// Der Cache unterscheidet Ursprung, Länge, Rate und beide Blenden.
    pub fn parameter_digest(self) -> u64 {
        let kurve = |k| match k {
            Kurve::Linear => 0,
            Kurve::EqualPower => 1,
            Kurve::SKurve => 2,
        };
        let mut hash = 0xcbf2_9ce4_8422_2325u64;
        for teil in [
            u64::from(self.abtastrate),
            self.anfang,
            self.laenge,
            self.einblend_frames,
            self.ausblend_frames,
            kurve(self.einblend_kurve),
            kurve(self.ausblend_kurve),
        ] {
            for byte in teil.to_le_bytes() {
                hash ^= u64::from(byte);
                hash = hash.wrapping_mul(0x100_0000_01b3);
            }
        }
        hash
    }

    /// Nur in einem Worker mit PCM- und I/O-Reservierung rufen.
    pub fn dekodiere(
        self,
        quelle: &PcmQuelle,
        soll_abbrechen: &mut dyn FnMut() -> bool,
    ) -> Result<TrackPuffer, String> {
        self.pruefe(quelle.info())?;
        // Testtor im realen budgetierten Slicejob: Quelle bereits gehalten, PCM noch ungelesen.
        #[cfg(test)]
        crate::ressourcen::haltepunkt::an_der_datei(quelle.pfad());
        let pcm = quelle
            .ausschnitt_dekodieren(
                self.anfang,
                self.laenge,
                SEQUENZER_CLIP_PCM_BYTES_MAX,
                soll_abbrechen,
            )
            .map_err(|e| e.to_string())?;
        self.mit_blenden(pcm, soll_abbrechen)
    }

    fn mit_blenden(
        self,
        mut pcm: Vec<f32>,
        soll_abbrechen: &mut dyn FnMut() -> bool,
    ) -> Result<TrackPuffer, String> {
        let frames = usize::try_from(self.laenge).map_err(|_| "Der Ausschnitt ist zu groß")?;
        if pcm.len() != frames.saturating_mul(2) {
            return Err("Die Quelle hat den Ausschnitt nicht vollständig geliefert".into());
        }
        let ein = Kante {
            art: self.einblend_kurve,
            n: self.einblend_frames as usize,
        };
        let aus = Kante {
            art: self.ausblend_kurve,
            n: self.ausblend_frames as usize,
        };
        for (n, paar) in pcm.as_chunks_mut::<2>().0.iter_mut().enumerate() {
            if n.is_multiple_of(4_096) && soll_abbrechen() {
                return Err("Ausschnittwahl wurde ersetzt".into());
            }
            let gain = huellwert(n, frames, ein, aus);
            // Derselbe Hüllwert an L und R; danach kommt keine weitere Start-/Endhülle dazu.
            paar[0] *= gain;
            paar[1] *= gain;
        }
        Ok(TrackPuffer::aus_samples(
            pcm.into_boxed_slice(),
            2,
            self.abtastrate,
            frames,
        ))
    }
}

#[cfg(test)]
mod tests {
    use super::super::Clip;
    use super::*;
    use std::sync::Arc;

    fn wahl() -> SampleAusschnitt {
        SampleAusschnitt {
            abtastrate: 48_000,
            anfang: 97,
            laenge: 1_000,
            einblend_frames: 200,
            ausblend_frames: 200,
            einblend_kurve: Kurve::SKurve,
            ausblend_kurve: Kurve::Linear,
        }
    }

    #[test]
    fn grenzen_rate_und_blenden_werden_vor_dem_decode_geprueft() {
        let info = Quelleninfo {
            abtastrate: 48_000,
            kanaele: 2,
            frames: Some(2_000),
        };
        assert!(wahl().pruefe(info).is_ok());
        for ungueltig in [
            SampleAusschnitt {
                abtastrate: 44_100,
                ..wahl()
            },
            SampleAusschnitt {
                laenge: 0,
                ..wahl()
            },
            SampleAusschnitt {
                anfang: u64::MAX,
                ..wahl()
            },
            SampleAusschnitt {
                anfang: 1_500,
                ..wahl()
            },
            SampleAusschnitt {
                einblend_frames: 900,
                ..wahl()
            },
        ] {
            assert!(ungueltig.pruefe(info).is_err(), "{ungueltig:?}");
        }
    }

    #[test]
    fn dieselbe_blende_wie_im_schnitt_und_keine_doppelte_huelle_am_pad() {
        let wahl = wahl();
        let quell_pcm = vec![0.5; wahl.laenge as usize * 2];
        let puffer = Arc::new(wahl.mit_blenden(quell_pcm, &mut || false).unwrap());
        let mut clip = Clip::default();
        assert!(clip.setze(Some(Arc::clone(&puffer)), 48_000.0).is_none());
        clip.anschlag(1.0, 1.0);
        for n in 0..wahl.laenge as usize {
            let erwartet = huellwert(
                n,
                wahl.laenge as usize,
                Kante {
                    art: wahl.einblend_kurve,
                    n: 200,
                },
                Kante {
                    art: wahl.ausblend_kurve,
                    n: 200,
                },
            ) * 0.5;
            assert_eq!(clip.naechstes().to_bits(), erwartet.to_bits(), "Frame {n}");
        }
        assert_eq!(clip.naechstes(), 0.0);
        assert!(clip.ruht());
    }

    /// Ein gestimmter Ausschnitt endet darum so weich wie der ungestimmte - kein Sprung
    /// am Ende.
    #[test]
    fn die_ausklinghuelle_bleibt_bei_gestimmtem_clip_wirksam() {
        use super::super::clip_tonfaktor;

        // Der groesste Schritt zwischen zwei Ausgabeframes, vom ersten Wert
        // (gegen die Stille davor) bis zur Stille nach dem letzten.
        let groesster_sprung = |w: SampleAusschnitt, halbtoene: f32| {
            let pcm = vec![0.5; w.laenge as usize * 2];
            let puffer = Arc::new(w.mit_blenden(pcm, &mut || false).unwrap());
            let mut clip = Clip::default();
            assert!(clip.setze(Some(puffer), 48_000.0).is_none());
            clip.setze_stimmung(clip_tonfaktor(halbtoene));
            clip.anschlag(1.0, 1.0);
            let (mut vorher, mut sprung, mut frames) = (0.0_f32, 0.0_f32, 0_usize);
            loop {
                let wert = clip.naechstes();
                sprung = sprung.max((wert - vorher).abs());
                vorher = wert;
                frames += 1;
                if clip.ruht() {
                    assert_eq!(wert, 0.0, "nach dem Ende ist Stille");
                    return (sprung, frames);
                }
            }
        };

        for halbtoene in [-24.0_f32, -12.0, -0.5, 0.0, 7.0, 12.0, 24.0] {
            let faktor = clip_tonfaktor(halbtoene) as f32;
            let (sprung, frames) = groesster_sprung(wahl(), halbtoene);
            // Die steilste Stelle beider Blenden. Das Doppelte als Grenze.
            let grenze = 0.5 / 200.0 * 1.5 * faktor * 2.0;
            assert!(
                sprung <= grenze,
                "{halbtoene} Halbtoene: groesster Sprung {sprung}, erlaubt {grenze}"
            );
            // Plus der eine Ruf, der das Ende feststellt, und das Aufrunden.
            let erwartet = (1_000.0 / faktor).round() as usize;
            assert!(
                frames.abs_diff(erwartet) <= 3,
                "{halbtoene} Halbtoene: {frames} Frames statt {erwartet}"
            );
        }

        // Die Kontrolle: Ohne Blenden springt derselbe Ausschnitt am Anfang
        // und am Ende um den vollen Pegel - das Messgeraet sieht einen Klick.
        let hart = SampleAusschnitt {
            einblend_frames: 0,
            ausblend_frames: 0,
            ..wahl()
        };
        let (sprung, _) = groesster_sprung(hart, 12.0);
        assert!(
            sprung > 0.4,
            "ohne Blenden muesste der Sprung 0,5 sein, war {sprung}"
        );
    }

    #[test]
    fn alle_sliceparameter_trennen_den_pcm_cache() {
        let w = wahl();
        for andere in [
            SampleAusschnitt {
                anfang: w.anfang + 1,
                ..w
            },
            SampleAusschnitt {
                laenge: w.laenge + 1,
                ..w
            },
            SampleAusschnitt {
                abtastrate: 44_100,
                ..w
            },
            SampleAusschnitt {
                einblend_frames: 201,
                ..w
            },
            SampleAusschnitt {
                ausblend_frames: 201,
                ..w
            },
            SampleAusschnitt {
                einblend_kurve: Kurve::Linear,
                ..w
            },
            SampleAusschnitt {
                ausblend_kurve: Kurve::EqualPower,
                ..w
            },
        ] {
            assert_ne!(w.parameter_digest(), andere.parameter_digest());
        }
    }
    #[tokio::test(flavor = "multi_thread", worker_threads = 2)]
    async fn kleiner_slice_aus_grosser_datei_beginnt_am_originalframe() {
        let ordner = crate::testordner::Testordner::neu("sample-ausschnitt-gross");
        let pfad = ordner.join("original.wav");
        let mut writer = crate::aufnahme::WavSchreiber::neu_mit_bits(&pfad, 48_000, 2, 16).unwrap();
        // 1,64 Mio Frames: der Volldecode wäre >12 MiB, der angeforderte Slice nur 4000 Byte.
        let mut block = vec![0.0f32; 4_096 * 2];
        for nr in 0..400usize {
            for (n, paar) in block.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                let frame = nr * 4_096 + n;
                paar[0] = (frame % 97) as f32 / 128.0;
                paar[1] = -((frame % 53) as f32) / 128.0;
            }
            writer.schreibe(&block).unwrap();
        }
        writer.sichere().unwrap();
        drop(writer);
        assert!(
            crate::decode::lade_begrenzt(&pfad, SEQUENZER_CLIP_PCM_BYTES_MAX).is_err(),
            "Kontrolle: die ganze Originaldatei muss die Clipgrenze überschreiten"
        );
        let quelle = PcmQuelle::dateifassung(pfad).await.unwrap();
        let w = SampleAusschnitt {
            abtastrate: 48_000,
            anfang: 1_600_123,
            laenge: 500,
            einblend_frames: 0,
            ausblend_frames: 0,
            einblend_kurve: Kurve::Linear,
            ausblend_kurve: Kurve::Linear,
        };
        let puffer = w.dekodiere(&quelle, &mut || false).unwrap();
        assert_eq!(puffer.frames(), 500);
        for n in 0..500 {
            let original = w.anfang as usize + n;
            assert_eq!(
                puffer.frame(n),
                (
                    (original % 97) as f32 / 128.0,
                    -((original % 53) as f32) / 128.0
                ),
                "Originalframe {original}"
            );
        }
        assert!(
            w.dekodiere(&quelle, &mut || true).is_err(),
            "eine ersetzte Wahl darf kein PCM publizieren"
        );
    }
}
