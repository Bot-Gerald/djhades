//! Eine Planzeile in Geräterate.
//!
//! Der Gruppenstart verlangt Dateien in der Rate des Geräts: Nur dann sind Datei-
//! und Geräteframes dieselben, und alle Mitglieder laufen an derselben Uhr ohne
//! eigenen Ratenwandler. Sequenzer-Renders und Stems schreibt die Engine aber fest
//! in 48 kHz (`BEAT_RATE`).
//!
//! Hier wird eine solche Datei beim Übertragen stromweise in die Geräterate
//! gewandelt: derselbe Offline-Kern wie der Export, 8192 Frames je Block, ohne
//! Vollpuffer. Gelesen werden die WAV-Formate, die die Engine selbst schreibt und
//! die ein Sampler liefert: PCM 16/24/32 Bit und IEEE-Float 32 Bit, mono oder
//! stereo.

use std::fs::File;
use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

/// Frames je Leseblock.
const BLOCK: usize = 8192;

/// Was im Kopf einer WAV steht und für das Lesen zählt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(super) struct WavKopf {
    pub format: u16,
    pub kanaele: u16,
    pub rate: u32,
    pub bits: u16,
    pub daten_ab: u64,
    pub frames: u64,
}

fn u16_le(b: &[u8]) -> u16 {
    u16::from_le_bytes([b[0], b[1]])
}
fn u32_le(b: &[u8]) -> u32 {
    u32::from_le_bytes([b[0], b[1], b[2], b[3]])
}

/// Fremde Blöcke werden übersprungen.
pub(super) fn lies_kopf(datei: &mut File) -> Result<WavKopf, String> {
    let laenge = datei.metadata().map_err(|e| e.to_string())?.len();
    let mut riff = [0u8; 12];
    datei
        .read_exact(&mut riff)
        .map_err(|_| "Keine WAV-Datei: Kopf fehlt".to_string())?;
    if &riff[..4] != b"RIFF" || &riff[8..12] != b"WAVE" {
        return Err("Nur WAV-Dateien lassen sich in Geräterate wandeln".into());
    }
    let mut fmt: Option<(u16, u16, u32, u16)> = None;
    let mut pos = 12u64;
    loop {
        let mut kopf = [0u8; 8];
        datei
            .read_exact(&mut kopf)
            .map_err(|_| "WAV ohne data-Block".to_string())?;
        pos += 8;
        let id = &kopf[..4];
        let groesse = u64::from(u32_le(&kopf[4..8]));
        if id == b"fmt " {
            if groesse < 16 {
                return Err("WAV-fmt-Block ist zu kurz".into());
            }
            let mut f = vec![0u8; groesse.min(64) as usize];
            datei.read_exact(&mut f).map_err(|e| e.to_string())?;
            let mut format = u16_le(&f[0..2]);
            // WAVE_FORMAT_EXTENSIBLE: Das Unterformat steht in den ersten zwei
            // Bytes der GUID ab Byte 24.
            if format == 0xFFFE && f.len() >= 26 {
                format = u16_le(&f[24..26]);
            }
            fmt = Some((
                format,
                u16_le(&f[2..4]),
                u32_le(&f[4..8]),
                u16_le(&f[14..16]),
            ));
            let rest = groesse + (groesse & 1) - f.len() as u64;
            datei
                .seek(SeekFrom::Current(rest as i64))
                .map_err(|e| e.to_string())?;
            pos += groesse + (groesse & 1);
            continue;
        }
        if id == b"data" {
            let (format, kanaele, rate, bits) = fmt.ok_or("WAV: data vor fmt")?;
            if !matches!((format, bits), (1, 16 | 24 | 32) | (3, 32))
                || !matches!(kanaele, 1 | 2)
                || rate == 0
            {
                return Err(format!(
                    "WAV-Format {format} mit {bits} Bit und {kanaele} Kanälen lässt sich nicht wandeln"
                ));
            }
            // Ein Schreiber, der abbrach, hinterlässt eine zu große Angabe:
            // gelesen wird höchstens, was in der Datei steht.
            let bytes = groesse.min(laenge.saturating_sub(pos));
            let breite = u64::from(kanaele) * u64::from(bits / 8);
            return Ok(WavKopf {
                format,
                kanaele,
                rate,
                bits,
                daten_ab: pos,
                frames: bytes / breite,
            });
        }
        let weiter = groesse + (groesse & 1);
        datei
            .seek(SeekFrom::Current(weiter as i64))
            .map_err(|e| e.to_string())?;
        pos += weiter;
        if pos >= laenge {
            return Err("WAV ohne data-Block".into());
        }
    }
}

/// Ein Sample aus den Rohbytes als `f32`.
fn sample(kopf: &WavKopf, b: &[u8]) -> f32 {
    match (kopf.format, kopf.bits) {
        (3, _) => f32::from_le_bytes([b[0], b[1], b[2], b[3]]),
        (_, 16) => f32::from(i16::from_le_bytes([b[0], b[1]])) / 32_768.0,
        (_, 24) => {
            let v = i32::from_le_bytes([0, b[0], b[1], b[2]]) >> 8;
            v as f32 / 8_388_608.0
        }
        _ => i32::from_le_bytes([b[0], b[1], b[2], b[3]]) as f32 / 2_147_483_648.0,
    }
}

#[derive(Debug, Clone, PartialEq)]
pub(super) struct Gewandelt {
    pub rate_ein: u32,
    pub frames_ein: u64,
    pub frames_aus: u64,
    /// Die Endprüfung der gewandelten Datei vor ihrer Veröffentlichung: vollständig dekodiert, genau
    /// `frames_aus` Frames in der Zielrate.
    pub endpruefung: crate::schnitt::endpruefung::Endpruefung,
}

/// Die Länge in der Zielrate: `round(Frames · nach / von)` — dieselbe Regel
/// wie `schnitt::wandle_rate`.
pub(super) fn frames_in(frames: u64, von: u32, nach: u32) -> u64 {
    if von == nach || von == 0 {
        return frames;
    }
    ((u128::from(frames) * u128::from(nach) * 2 + u128::from(von)) / (u128::from(von) * 2)) as u64
}

/// Wandelt `quelle` stromweise nach `nach` Hz in eine Stereo-Float-WAV unter
/// `ziel`. Atomar über den gemeinsamen Schreibweg: Ein Abbruch hinterlässt
/// keine halbe Datei.
pub(super) fn wandle(
    quelle: &Path,
    ziel: &Path,
    nach: u32,
    abbruch: &mut dyn FnMut() -> bool,
) -> Result<Gewandelt, String> {
    let mut datei = File::open(quelle).map_err(|e| format!("Quelle nicht lesbar: {e}"))?;
    let kopf = lies_kopf(&mut datei)?;
    if kopf.rate == nach {
        return Err("Die Quelle hat schon Geräterate".into());
    }
    datei
        .seek(SeekFrom::Start(kopf.daten_ab))
        .map_err(|e| e.to_string())?;
    let soll = frames_in(kopf.frames, kopf.rate, nach);
    let breite = usize::from(kopf.kanaele) * usize::from(kopf.bits / 8);
    let mut abbruch = abbruch;
    crate::ressourcen::schreibweg::schreiben_mit_wahl_mit_abbruch(
        ziel,
        false,
        &mut abbruch,
        |temp, abbruch| {
            let mut schreiber =
                crate::aufnahme::WavSchreiber::neu(temp, nach, 2).map_err(|e| e.to_string())?;
            let mut strom = crate::audio::dsp::Wandler::fuer_raten(
                crate::audio::dsp::kern_fuer(crate::audio::dsp::Stufe::Offline),
                2,
                kopf.rate,
                nach,
            );
            let mut roh = vec![0u8; BLOCK * breite];
            let mut ein = vec![0.0f32; BLOCK * 2];
            let kapazitaet =
                crate::audio::dsp::ausgabelaenge(kopf.rate, nach, BLOCK as u64) as usize + 64;
            let mut aus = vec![0.0f32; kapazitaet * 2];
            let mut gelesen = 0u64;
            let mut geschrieben = 0u64;
            let schreibe = |schreiber: &mut crate::aufnahme::WavSchreiber,
                            daten: &[f32],
                            geschrieben: &mut u64|
             -> Result<(), String> {
                let frames = (daten.len() / 2) as u64;
                let nimm = frames.min(soll - *geschrieben) as usize;
                if nimm > 0 {
                    schreiber
                        .schreibe(&daten[..nimm * 2])
                        .map_err(|e| e.to_string())?;
                    *geschrieben += nimm as u64;
                }
                Ok(())
            };
            while gelesen < kopf.frames {
                if (abbruch)() {
                    return Err("Wandlung abgebrochen".to_string());
                }
                let n = (kopf.frames - gelesen).min(BLOCK as u64) as usize;
                datei
                    .read_exact(&mut roh[..n * breite])
                    .map_err(|e| format!("Quelle nicht lesbar: {e}"))?;
                let bps = usize::from(kopf.bits / 8);
                for f in 0..n {
                    let basis = f * breite;
                    let l = sample(&kopf, &roh[basis..basis + bps]);
                    let r = if kopf.kanaele == 2 {
                        sample(&kopf, &roh[basis + bps..basis + 2 * bps])
                    } else {
                        l
                    };
                    ein[f * 2] = l;
                    ein[f * 2 + 1] = r;
                }
                let mut ab = 0usize;
                while ab < n {
                    let (verbraucht, erzeugt) = strom.verarbeite(&ein[ab * 2..n * 2], &mut aus);
                    schreibe(&mut schreiber, &aus[..erzeugt * 2], &mut geschrieben)?;
                    if verbraucht == 0 && erzeugt == 0 {
                        return Err("Wandler kommt nicht voran".to_string());
                    }
                    ab += verbraucht;
                }
                gelesen += n as u64;
            }
            for _ in 0..64 {
                let erzeugt = strom.abschliessen(&mut aus);
                if erzeugt == 0 {
                    break;
                }
                schreibe(&mut schreiber, &aus[..erzeugt * 2], &mut geschrieben)?;
            }
            // Fehlt am Ende ein Frame (der Strom rundet anders als `round`),
            // wird mit Stille aufgefüllt: Die Länge ist Teil der Zusage.
            while geschrieben < soll {
                let n = (soll - geschrieben).min(BLOCK as u64) as usize;
                aus[..n * 2].fill(0.0);
                schreibe(&mut schreiber, &aus[..n * 2], &mut geschrieben)?;
            }
            schreiber.sichere().map_err(|e| e.to_string())?;
            drop(schreiber);
            // Die Endprüfung nach dem Schließen, vor dem Veröffentlichen — derselbe Ort wie in
            // `seq_transfer::execute`: Eine abgeschnittene Wandlung wird nie die Übergabedatei
            // eines Decks; der Schreibweg räumt die Temp weg.
            let endpruefung = crate::muster::endpruefung_vor_veroeffentlichung_in_rate(
                temp,
                ziel,
                geschrieben,
                nach,
                abbruch,
            )
            .map_err(|e| {
                if abbruch() {
                    "Wandlung abgebrochen".to_string()
                } else {
                    e
                }
            })?;
            Ok(Gewandelt {
                rate_ein: kopf.rate,
                frames_ein: kopf.frames,
                frames_aus: geschrieben,
                endpruefung,
            })
        },
        |e| e.to_string(),
        || "Wandlung abgebrochen".to_string(),
        |p, e| tracing::warn!(pfad = %p.display(), fehler = %e, "Wandlungsrest nicht entfernt"),
    )
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schreibe_wav(pfad: &Path, rate: u32, kanaele: u16, bits: u16, format: u16, frames: usize) {
        let breite = usize::from(kanaele) * usize::from(bits / 8);
        let mut b = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&((36 + 12 + frames * breite) as u32).to_le_bytes());
        b.extend_from_slice(b"WAVE");
        // Ein fremder Block vor fmt: muss übersprungen werden.
        b.extend_from_slice(b"JUNK");
        b.extend_from_slice(&3u32.to_le_bytes());
        b.extend_from_slice(&[0, 0, 0, 0]);
        b.extend_from_slice(b"fmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&format.to_le_bytes());
        b.extend_from_slice(&kanaele.to_le_bytes());
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&(rate * breite as u32).to_le_bytes());
        b.extend_from_slice(&(breite as u16).to_le_bytes());
        b.extend_from_slice(&bits.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&((frames * breite) as u32).to_le_bytes());
        for i in 0..frames {
            let x = (std::f64::consts::TAU * 440.0 * i as f64 / f64::from(rate)).sin() * 0.5;
            for _ in 0..kanaele {
                match (format, bits) {
                    (3, _) => b.extend_from_slice(&(x as f32).to_le_bytes()),
                    (_, 16) => b.extend_from_slice(&((x * 32767.0) as i16).to_le_bytes()),
                    _ => b.extend_from_slice(&((x * 8_388_607.0) as i32).to_le_bytes()[..3]),
                }
            }
        }
        std::fs::write(pfad, b).unwrap();
    }

    fn lies_float(pfad: &Path) -> (u32, Vec<f32>) {
        let mut d = File::open(pfad).unwrap();
        let k = lies_kopf(&mut d).unwrap();
        assert_eq!((k.format, k.kanaele, k.bits), (3, 2, 32));
        d.seek(SeekFrom::Start(k.daten_ab)).unwrap();
        let mut roh = Vec::new();
        d.read_to_end(&mut roh).unwrap();
        (
            k.rate,
            roh.as_chunks::<4>()
                .0
                .iter()
                .map(|c| f32::from_le_bytes([c[0], c[1], c[2], c[3]]))
                .collect(),
        )
    }

    #[test]
    fn probe_48k_float_wird_framegenau_zu_44k1() {
        let o = crate::testordner::Testordner::neu("deckplan-wandeln");
        let quelle = o.join("stem.wav");
        let ziel = o.join("stem-44100.wav");
        // Zwei Sekunden bei 120 BPM = vier Schläge: 96 000 → 88 200 Frames.
        schreibe_wav(&quelle, 48_000, 2, 32, 3, 96_000);
        let g = wandle(&quelle, &ziel, 44_100, &mut || false).unwrap();
        assert_eq!(
            (g.rate_ein, g.frames_ein, g.frames_aus),
            (48_000, 96_000, 88_200)
        );
        // Die Endprüfung vor der Veröffentlichung trägt die Soll-Frames in der Zielrate.
        assert_eq!(
            (
                g.endpruefung.frames,
                g.endpruefung.abtastrate,
                g.endpruefung.kanaele
            ),
            (88_200, 44_100, 2)
        );
        assert!(g.endpruefung.dekodiert);
        let (rate, pcm) = lies_float(&ziel);
        assert_eq!(rate, 44_100);
        assert_eq!(pcm.len(), 88_200 * 2);
        // Der Ton ist derselbe: 440 Hz, Spitze nahe 0,5, keine Stille.
        let spitze = pcm.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!((spitze - 0.5).abs() < 0.02, "Spitze {spitze}");
        let nulldurchgaenge = pcm
            .as_chunks::<2>()
            .0
            .iter()
            .map(|f| f[0])
            .collect::<Vec<_>>()
            .windows(2)
            .filter(|w| w[0] < 0.0 && w[1] >= 0.0)
            .count();
        assert!((878..=882).contains(&nulldurchgaenge), "{nulldurchgaenge}");
    }

    #[test]
    fn mono_und_pcm24_werden_gelesen_fremdes_sagt_ab() {
        let o = crate::testordner::Testordner::neu("deckplan-wandeln-pcm");
        for (bits, kanaele) in [(16u16, 1u16), (24, 2)] {
            let quelle = o.join(format!("q{bits}.wav"));
            let ziel = o.join(format!("z{bits}.wav"));
            schreibe_wav(&quelle, 44_100, kanaele, bits, 1, 44_100);
            let g = wandle(&quelle, &ziel, 48_000, &mut || false).unwrap();
            assert_eq!(g.frames_aus, 48_000);
            let (_, pcm) = lies_float(&ziel);
            let spitze = pcm.iter().fold(0.0f32, |m, x| m.max(x.abs()));
            assert!((spitze - 0.5).abs() < 0.02, "{bits} Bit: Spitze {spitze}");
        }
        let fremd = o.join("fremd.mp3");
        std::fs::write(&fremd, b"ID3\x04\x00\x00\x00\x00\x00\x00").unwrap();
        assert!(wandle(&fremd, &o.join("x.wav"), 44_100, &mut || false).is_err());
        // Gleiche Rate: nichts zu wandeln, keine Datei.
        let gleich = o.join("gleich.wav");
        schreibe_wav(&gleich, 44_100, 2, 32, 3, 100);
        assert!(wandle(&gleich, &o.join("y.wav"), 44_100, &mut || false).is_err());
        assert!(!o.join("y.wav").exists());
    }

    #[test]
    fn abbruch_hinterlaesst_keine_datei() {
        let o = crate::testordner::Testordner::neu("deckplan-wandeln-abbruch");
        let quelle = o.join("lang.wav");
        let ziel = o.join("lang-44100.wav");
        schreibe_wav(&quelle, 48_000, 2, 32, 3, 48_000 * 3);
        let mut n = 0;
        let mut abbruch = || {
            n += 1;
            n > 3
        };
        assert!(wandle(&quelle, &ziel, 44_100, &mut abbruch).is_err());
        assert!(!ziel.exists());
        let reste = std::fs::read_dir(o.pfad()).unwrap().count();
        assert_eq!(reste, 1, "nur die Quelle bleibt");
    }

    #[test]
    fn laengenregel_rundet_wie_der_offline_wandler() {
        assert_eq!(frames_in(96_000, 48_000, 44_100), 88_200);
        assert_eq!(frames_in(362_835, 48_000, 44_100), 333_355);
        assert_eq!(frames_in(5, 44_100, 44_100), 5);
        assert_eq!(frames_in(u64::MAX / 4, 48_000, 96_000), (u64::MAX / 4) * 2);
    }
}
