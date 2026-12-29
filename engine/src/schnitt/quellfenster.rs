//! Begrenzt ungedehnte Exportquellen auf den Inhalt des Clips samt Wandler-Rand.
//! Quellpositionen bleiben absolut: weder Rundung noch Clip-Hüllkurve verschieben sich.
use super::{Clip, Quellenbestand, Quellenmass, SchnittFehler};
use crate::decode::{GeteilterTrack, TrackPuffer};
use crate::ressourcen::pcm_stream::PcmQuelle;
use std::sync::Arc;

pub(super) struct Exportquelle {
    pcm: GeteilterTrack,
    anfang: usize,
    frames: usize,
}

impl Exportquelle {
    pub(super) fn ausschnitt(pcm: GeteilterTrack, anfang: usize, frames: usize) -> Self {
        Self {
            pcm,
            anfang,
            frames,
        }
    }
    pub(super) fn voll(pcm: GeteilterTrack) -> Self {
        let frames = pcm.frames();
        Self {
            pcm,
            anfang: 0,
            frames,
        }
    }

    pub(super) fn frames(&self) -> usize {
        self.frames
    }
    pub(super) fn abtastrate(&self) -> u32 {
        self.pcm.abtastrate()
    }
    pub(super) fn frame(&self, index: usize) -> (f32, f32) {
        index
            .checked_sub(self.anfang)
            .map_or((0.0, 0.0), |i| self.pcm.frame(i))
    }
}

/// Nur ohne WSOLA/lokalen Warp: deren Kontext bleibt weiterhin die ganze Quelle.
/// Dieselbe Geometrie wird vor der Allokation budgetiert und danach geladen.
pub(super) fn fenster(
    clip: &Clip,
    mass: Quellenmass,
    sekunden_je_takt: f64,
    zielrate: u32,
) -> Option<(u64, u64)> {
    if crate::schnitt_warp::dehnung_sauber(clip.dehnung) != 1.0
        || clip.lokaler_warp.is_some()
        || !clip.quelle_start_s.is_finite()
        || !clip.laenge_takte.is_finite()
        || mass.abtastrate == 0
        || zielrate == 0
    {
        return None;
    }
    let rate = f64::from(mass.abtastrate);
    let schritt = rate / f64::from(zielrate);
    let rand = crate::audio::dsp::reichweite_fest(schritt) as u64 + 2;
    let von = (clip.quelle_start_s * rate).floor().max(0.0) as u64;
    // Ausgabegeometrie rundet auf Frames; ein zusätzlicher Ausgabeframe schützt den Rand.
    let bis = ((clip.quelle_start_s + clip.laenge_takte.max(0.0) * sekunden_je_takt) * rate
        + schritt)
        .ceil()
        .max(0.0) as u64;
    let von = von.saturating_sub(rand).min(mass.frames);
    let bis = bis.saturating_add(rand).min(mass.frames).max(von);
    let laenge = bis - von;
    let voll_bytes = mass
        .frames
        .saturating_mul(u64::from(mass.kanaele))
        .saturating_mul(4);
    let fenster_bytes = laenge.saturating_mul(8);
    // Die Blockdecoder-Reserve darf keinen Export verdrängen, der ohne sie möglich ist.
    // Der Fensterweg gilt nur, wenn der Bereich einschließlich seiner Arbeit weniger
    // braucht.
    if fenster_bytes
        .saturating_mul(2)
        .saturating_add(crate::ressourcen::pcm_stream::PCM_BLOCK_ARBEIT_MAX_BYTES)
        >= voll_bytes.saturating_mul(2)
    {
        return None;
    }
    Some((von, laenge))
}

pub(super) fn lade(
    bestand: &Quellenbestand,
    clip: &Clip,
    sekunden_je_takt: f64,
    zielrate: u32,
    max_bytes: usize,
    abbruch: &mut dyn FnMut() -> bool,
) -> Result<Exportquelle, SchnittFehler> {
    let haltung = bestand
        .haltung(&clip.pfad)
        .ok_or_else(|| SchnittFehler::Quelleninfo {
            pfad: clip.pfad.clone(),
            grund: "die Quelle wird vom Export nicht gehalten".into(),
        })?;
    let fehler = |e: crate::ressourcen::pcm_stream::Streamfehler| {
        if matches!(e, crate::ressourcen::pcm_stream::Streamfehler::Abgebrochen) {
            SchnittFehler::Abgebrochen
        } else {
            SchnittFehler::Quelleninfo {
                pfad: clip.pfad.clone(),
                grund: e.to_string(),
            }
        }
    };
    let quelle = PcmQuelle::aus_haltung(haltung, abbruch)
        .map_err(fehler)?
        .mit_anker(Arc::clone(haltung.anker()));
    // Dieselbe negative Quellenfassungsprobe wie am Volldecode-Weg.
    #[cfg(test)]
    let quelle = if super::MUTANT_PFAD_NEU_OEFFNEN.with(std::cell::Cell::get) {
        PcmQuelle::dateifassung_im_worker(&clip.pfad, abbruch).map_err(fehler)?
    } else {
        quelle
    };
    let info = quelle.info();
    let frames = info.frames.ok_or_else(|| SchnittFehler::Quelleninfo {
        pfad: clip.pfad.clone(),
        grund: "keine endliche Quellenlänge".into(),
    })?;
    let mass = Quellenmass {
        frames,
        kanaele: info.kanaele,
        abtastrate: info.abtastrate,
    };
    // Das Preflight wählt die volle Grenze, wenn der Fensterweg global keine Arbeit spart.
    // Passt die ganze Quelle hinein, wird sie ganz dekodiert.
    let voll_bytes = frames
        .saturating_mul(u64::from(info.kanaele))
        .saturating_mul(4);
    if voll_bytes <= max_bytes as u64 {
        return bestand
            .lade(&clip.pfad, max_bytes)
            .map(Arc::new)
            .map(Exportquelle::voll);
    }
    let Some((anfang, laenge)) = fenster(clip, mass, sekunden_je_takt, zielrate) else {
        return bestand
            .lade(&clip.pfad, max_bytes)
            .map(Arc::new)
            .map(Exportquelle::voll);
    };
    let pcm = if laenge == 0 {
        Vec::new()
    } else {
        quelle
            .ausschnitt_dekodieren(anfang, laenge, max_bytes, abbruch)
            .map_err(fehler)?
    };
    Ok(Exportquelle {
        pcm: Arc::new(TrackPuffer::aus_samples(
            pcm.into_boxed_slice(),
            2,
            info.abtastrate,
            laenge as usize,
        )),
        anfang: anfang as usize,
        frames: frames as usize,
    })
}

#[cfg(test)]
mod tests {
    use super::super::{Auftrag, Format, Mass, Stufe, Wahl};
    use super::*;

    fn auftrag(pfad: std::path::PathBuf) -> Auftrag {
        Auftrag {
            tempo: 120.0,
            abtastrate: 48_000,
            clips: vec![Clip {
                pfad,
                start_takt: 0.0,
                laenge_takte: 2.0,
                quelle_start_s: 123.456789,
                gain: 1.0,
                spur: 0,
                einblend_takte: 0.0,
                ausblend_takte: 0.0,
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung: 1.0,
                lokaler_warp: None,
            }],
            spuren: Vec::new(),
            master_db: 0.0,
        }
    }

    #[test]
    fn vier_sekunden_aus_250_sekunden_passen_ins_exportbudget() {
        let a = auftrag("referenz.mp3".into());
        let masse = std::collections::HashMap::from([(
            a.clips[0].pfad.clone(),
            Quellenmass {
                frames: 250 * 48_000,
                kanaele: 2,
                abtastrate: 48_000,
            },
        )]);
        let budget = super::super::pruefe_exportbudget(&a, Wahl::GANZ, Format::Wav, &masse, false)
            .expect("vier Sekunden dürfen nicht die ganze 250-Sekunden-Quelle budgetieren");
        assert!(budget.quelle_max_bytes < 2 * 1024 * 1024);
        // Tempo-Dehnung bleibt ein ehrlicher Vollpufferpfad und muss weiter abweisen.
        let mut warp = a;
        warp.clips[0].dehnung = 1.04;
        assert!(matches!(
            super::super::pruefe_exportbudget(&warp, Wahl::GANZ, Format::Wav, &masse, false),
            Err(SchnittFehler::Speicherbudget { .. })
        ));
    }

    #[test]
    fn begrenzter_decode_klingt_wie_volldecode_auch_mit_ratenwandler() {
        use std::io::{Seek, SeekFrom, Write};
        let ordner = crate::testordner::Testordner::neu("export-quellfenster");
        for rate in [44_100u32, 48_000, 96_000] {
            let pfad = ordner.join(format!("quelle-{rate}.wav"));
            let pcm: Vec<f32> = (0..rate * 2)
                .flat_map(|n| {
                    let v = (f64::from(n) * 0.137).sin() as f32 * 0.5;
                    [v, -v * 0.7]
                })
                .collect();
            super::super::schreibe_wav(&pfad, &pcm, rate).unwrap();
            // Lange Quelle, kurzer Inhalt: sparse WAV mit bekanntem Ton in den ersten 2 s.
            let data_bytes = u64::from(rate) * 80 * 8;
            let mut datei = std::fs::OpenOptions::new().write(true).open(&pfad).unwrap();
            datei.set_len(44 + data_bytes).unwrap();
            datei.seek(SeekFrom::Start(4)).unwrap();
            datei
                .write_all(&((36 + data_bytes) as u32).to_le_bytes())
                .unwrap();
            datei.seek(SeekFrom::Start(40)).unwrap();
            datei.write_all(&(data_bytes as u32).to_le_bytes()).unwrap();
            drop(datei);
            let mut a = auftrag(pfad.clone());
            a.clips[0].quelle_start_s = 0.123456789;
            a.clips[0].laenge_takte = 0.3;
            let bestand = Quellenbestand::halte(&a, &mut || false).unwrap();
            let fenster = lade(&bestand, &a.clips[0], 2.0, 48_000, 1024 * 1024, &mut || {
                false
            })
            .unwrap();
            let voll = Exportquelle::voll(Arc::new(crate::decode::lade(&pfad).unwrap()));
            assert!(fenster.pcm.bytes() < voll.pcm.bytes());
            let frames = 28_800;
            let mass = Mass {
                je_takt: 96_000.0,
                ziel_rate: 48_000,
                huelle: 240,
                versatz: 0,
            };
            let kanten = (
                super::super::Kante {
                    n: 240,
                    art: super::super::Kurve::Linear,
                },
                super::super::Kante {
                    n: 240,
                    art: super::super::Kurve::Linear,
                },
            );
            let mut original = vec![0.0; frames * 2];
            let mut ausschnitt = original.clone();
            for (ziel, quelle) in [(&mut original, &voll), (&mut ausschnitt, &fenster)] {
                super::super::mische_clip(
                    ziel,
                    frames,
                    &a.clips[0],
                    quelle,
                    mass,
                    Stufe::NEUTRAL,
                    None,
                    kanten,
                    None,
                    &mut || false,
                )
                .unwrap();
            }
            assert_eq!(
                original, ausschnitt,
                "Quellrate {rate}: gleicher Klang samt Wandler-Rändern"
            );
        }
    }

    #[test]
    fn fenster_behaelt_absolute_quellpositionen() {
        let pcm = Arc::new(TrackPuffer::aus_samples(
            vec![0.25, -0.5, 0.75, -1.0].into_boxed_slice(),
            2,
            48_000,
            2,
        ));
        let quelle = Exportquelle {
            pcm,
            anfang: 1000,
            frames: 12_000_000,
        };
        assert_eq!(quelle.frames(), 12_000_000);
        assert_eq!(quelle.frame(999), (0.0, 0.0));
        assert_eq!(quelle.frame(1000), (0.25, -0.5));
        assert_eq!(quelle.frame(1001), (0.75, -1.0));
        assert_eq!(quelle.frame(1002), (0.0, 0.0));
    }
}
