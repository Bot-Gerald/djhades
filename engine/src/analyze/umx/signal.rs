//! Periodische Hann-STFT, Wiener-Leistungsmasken und normiertes Overlap-Add.
use super::super::fft::fft;

pub(super) const FFT: usize = 4096;
pub(super) const HOP: usize = 1024;
pub(super) const BINS: usize = FFT / 2 + 1;
pub(super) const WIDTH: usize = 2 * BINS;
/// Taps des Offline-Resamplers: 32 je Seite.
pub(super) const TAPS: usize = 64;
/// Hoechstens so viele Phasen werden vorab gerechnet (64 Taps x 8 Byte x 4096 =
/// 2 MiB). Darueber rechnet der Resampler jede Gewichtung direkt — mit derselben
/// Funktion und demselben Bruchteil, also bitgleich zur Tabelle.
pub(super) const TABLE_PHASES_MAX: usize = 4096;

#[derive(Clone, Copy, Default)]
pub(super) struct Complex {
    pub re: f64,
    pub im: f64,
}

/// Rechenpuffer einer Transformation: einmal je Lauf statt je Frame.
pub(super) struct Scratch {
    re: Vec<f64>,
    im: Vec<f64>,
}

impl Scratch {
    pub(super) fn new() -> Self {
        Self {
            re: vec![0.0; FFT],
            im: vec![0.0; FFT],
        }
    }
}

fn reflect(position: isize, length: usize) -> usize {
    if length < 2 {
        return 0;
    }
    let period = (2 * (length - 1)) as isize;
    let pos = position.rem_euclid(period) as usize;
    if pos < length {
        pos
    } else {
        period as usize - pos
    }
}

pub(super) fn window() -> Vec<f64> {
    (0..FFT)
        .map(|i| 0.5 - 0.5 * (std::f64::consts::TAU * i as f64 / FFT as f64).cos())
        .collect()
}

/// Das komplexe Spektrum eines Frames, beide Kanaele (Kanal x Frequenz).
pub(super) fn frame_spectrum(
    pcm: &[f32],
    frame: usize,
    window: &[f64],
    out: &mut [Complex],
    scratch: &mut Scratch,
) {
    for channel in 0..2 {
        for (i, w) in window.iter().enumerate().take(FFT) {
            let pos = (frame * HOP + i) as isize - (FFT / 2) as isize;
            scratch.re[i] = f64::from(pcm[reflect(pos, pcm.len() / 2) * 2 + channel]) * w;
            scratch.im[i] = 0.0;
        }
        fft(&mut scratch.re, &mut scratch.im);
        for bin in 0..BINS {
            out[channel * BINS + bin] = Complex {
                re: scratch.re[bin],
                im: scratch.im[bin],
            };
        }
    }
}

/// Die Betraege aller Frames (Zeit x Kanal x Frequenz) als `f32` — die Eingabe
/// der Netze. Einmal je Auftrag gerechnet und von allen vier Netzen gelesen.
pub(super) fn magnitudes(
    pcm: &[f32],
    frames: usize,
    window: &[f64],
    cancel: &mut dyn FnMut() -> bool,
) -> Result<Vec<f32>, String> {
    let mut result = Vec::new();
    result
        .try_reserve_exact(frames * WIDTH)
        .map_err(|_| "Kein Speicher fuer das Spektrum".to_string())?;
    let mut spectrum = vec![Complex::default(); WIDTH];
    let mut scratch = Scratch::new();
    for frame in 0..frames {
        if cancel() {
            return Err("abgebrochen".into());
        }
        frame_spectrum(pcm, frame, window, &mut spectrum, &mut scratch);
        result.extend(spectrum.iter().map(|v| v.re.hypot(v.im) as f32));
    }
    Ok(result)
}

/// Generalisierter Wienerfilter mit diagonaler Kanal-Kovarianz, Potenz 2. Stille
/// hat vier gleiche Masken; die Summe ist immer eins. Keine iterative raeumliche
/// EM-Verfeinerung.
pub(super) fn wiener(values: [f32; 4]) -> [f64; 4] {
    let powers = values.map(|v| f64::from(v).powi(2));
    let total: f64 = powers.iter().sum();
    if total <= f64::MIN_POSITIVE {
        [0.25; 4]
    } else {
        powers.map(|v| v / total)
    }
}

pub(super) fn add_frame(
    spectrum: &[Complex],
    frame: usize,
    destination: &mut [f32],
    normalizer: Option<&mut [f64]>,
    window: &[f64],
    scratch: &mut Scratch,
) {
    let (re, im) = (&mut scratch.re, &mut scratch.im);
    for channel in 0..2 {
        // Jeder der FFT Plaetze wird hier neu gesetzt: kein Rest des Vorgaengers.
        for bin in 0..BINS {
            re[bin] = spectrum[channel * BINS + bin].re;
            im[bin] = -spectrum[channel * BINS + bin].im;
        }
        for bin in 1..BINS - 1 {
            re[FFT - bin] = re[bin];
            im[FFT - bin] = -im[bin];
        }
        fft(re, im);
        for i in 0..FFT {
            let pos = (frame * HOP + i) as isize - (FFT / 2) as isize;
            if pos >= 0 && (pos as usize) < destination.len() / 2 {
                destination[pos as usize * 2 + channel] += (re[i] / FFT as f64 * window[i]) as f32;
            }
        }
    }
    if let Some(normalizer) = normalizer {
        for (i, w) in window.iter().enumerate() {
            let pos = (frame * HOP + i) as isize - (FFT / 2) as isize;
            if pos >= 0 && (pos as usize) < normalizer.len() {
                normalizer[pos as usize] += w * w;
            }
        }
    }
}

fn gcd(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// Die 64 Gewichte zu einem Bruchteil und ihre Summe. Tap `k` liegt beim
/// Abstand `k - 31 - bruchteil` vom Zielpunkt (32 Taps je Seite).
fn taps(fraction: f64, cutoff: f64, weights: &mut [f64; TAPS]) -> f64 {
    let mut norm = 0.0;
    for (k, weight) in weights.iter_mut().enumerate() {
        let distance = (k as isize - 31) as f64 - fraction;
        let phase = std::f64::consts::PI * distance * cutoff;
        let sinc = if phase.abs() < 1e-12 {
            1.0
        } else {
            phase.sin() / phase
        };
        *weight = cutoff * sinc * (0.5 + 0.5 * (std::f64::consts::PI * distance / 32.0).cos());
        norm += *weight;
    }
    norm
}

/// Begrenzter, fensternder Sinc-Resampler: 32 Taps je Seite, Anti-Alias-Cutoff.
/// Kein Einfluss auf den Live-Resampler.
///
/// Die Lage jedes Zielframes wird ganzzahlig gerechnet (`frame * from = mitte * to +
/// rest`), und die Gewichte haengen nur am Rest.
pub(super) fn resample(
    pcm: &[f32],
    from: u32,
    to: u32,
    frames: usize,
    cancel: &mut dyn FnMut() -> bool,
) -> Result<Vec<f32>, String> {
    resample_limited(pcm, from, to, frames, TABLE_PHASES_MAX, cancel)
}

fn resample_limited(
    pcm: &[f32],
    from: u32,
    to: u32,
    frames: usize,
    table_limit: usize,
    cancel: &mut dyn FnMut() -> bool,
) -> Result<Vec<f32>, String> {
    if from == to && frames == pcm.len() / 2 {
        return Ok(pcm.to_vec());
    }
    let length = pcm.len() / 2;
    let cutoff = (f64::from(to) / f64::from(from)).min(1.0) * 0.95;
    let (from, to) = (u64::from(from), u64::from(to));
    let step = gcd(from, to);
    let phases = (to / step) as usize;
    let table: Option<Vec<([f64; TAPS], f64)>> = (phases <= table_limit).then(|| {
        (0..phases as u64)
            .map(|phase| {
                let mut weights = [0.0; TAPS];
                // Derselbe Ausdruck wie im direkten Weg: Rest / Zielrate.
                let norm = taps((phase * step) as f64 / to as f64, cutoff, &mut weights);
                (weights, norm)
            })
            .collect()
    });
    let mut result = vec![0.0; frames * 2];
    let mut direct = [0.0; TAPS];
    for frame in 0..frames {
        if frame.is_multiple_of(4096) && cancel() {
            return Err("abgebrochen".into());
        }
        let position = frame as u64 * from;
        let center = (position / to) as isize;
        let rest = position % to;
        let (weights, norm) = match &table {
            Some(table) => {
                let (weights, norm) = &table[(rest / step) as usize];
                (weights, *norm)
            }
            None => {
                let norm = taps(rest as f64 / to as f64, cutoff, &mut direct);
                (&direct, norm)
            }
        };
        let mut sum = [0.0; 2];
        for (k, weight) in weights.iter().enumerate() {
            let index = reflect(center + k as isize - 31, length);
            for (c, value) in sum.iter_mut().enumerate() {
                *value += f64::from(pcm[index * 2 + c]) * weight;
            }
        }
        for c in 0..2 {
            result[frame * 2 + c] = (sum[c] / norm) as f32;
        }
    }
    Ok(result)
}

/// Bytes der Polyphasentabelle fuer ein Ratenpaar (0 ohne Tabelle).
pub(super) fn table_bytes(from: u32, to: u32) -> u64 {
    if from == to {
        return 0;
    }
    let phases = u64::from(to) / gcd(u64::from(from), u64::from(to));
    if phases as usize > TABLE_PHASES_MAX {
        0
    } else {
        phases * (TAPS as u64 + 1) * 8
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn stereo_impuls_und_letzter_frame_ueberleben_stft_istft() {
        let mut pcm = vec![0.0; 12003 * 2];
        pcm[0] = 0.5;
        pcm[3] = -0.25;
        pcm[24004] = 0.125;
        let frames = pcm.len() / 2 / HOP + 1;
        let window = window();
        let mut scratch = Scratch::new();
        let mut spectrum = vec![Complex::default(); WIDTH];
        let mut output = vec![0.0; pcm.len()];
        let mut norm = vec![0.0; pcm.len() / 2];
        for t in 0..frames {
            frame_spectrum(&pcm, t, &window, &mut spectrum, &mut scratch);
            add_frame(
                &spectrum,
                t,
                &mut output,
                Some(&mut norm),
                &window,
                &mut scratch,
            );
        }
        for i in 0..pcm.len() {
            assert!(
                (output[i] / norm[i / 2] as f32 - pcm[i]).abs() < 1e-6,
                "Sample {i}"
            );
        }
    }
    #[test]
    fn wiener_referenz_ist_exakt_und_rekombiniert() {
        assert_eq!(wiener([1.0, 2.0, 2.0, 1.0]), [0.1, 0.4, 0.4, 0.1]);
        assert_eq!(wiener([0.0; 4]), [0.25; 4]);
        assert_eq!(wiener([0.0, 3.0, 0.0, 0.0]), [0.0, 1.0, 0.0, 0.0]);
    }
    #[test]
    fn resampling_erhaelt_stereo_gleichanteil_und_abbruch() {
        let pcm: Vec<f32> = (0..5000).flat_map(|_| [0.5, -0.25]).collect();
        let output = resample(&pcm, 48000, 44100, 4594, &mut || false).unwrap();
        for pair in output.as_chunks::<2>().0 {
            assert!((pair[0] - 0.5).abs() < 1e-6);
            assert!((pair[1] + 0.25).abs() < 1e-6);
        }
        assert!(resample(&pcm, 48000, 44100, 4594, &mut || true).is_err());
    }

    /// Vergleichsresampler ohne Tabelle: sin/cos je Tap und Frame, Lage als f64.
    fn reference(pcm: &[f32], from: u32, to: u32, frames: usize) -> Vec<f32> {
        let mut result = vec![0.0; frames * 2];
        let cutoff = (f64::from(to) / f64::from(from)).min(1.0) * 0.95;
        for frame in 0..frames {
            let position = frame as f64 * f64::from(from) / f64::from(to);
            let center = position.floor() as isize;
            let mut sum = [0.0; 2];
            let mut norm = 0.0;
            for offset in -31..=32 {
                let index = center + offset;
                let distance = index as f64 - position;
                let phase = std::f64::consts::PI * distance * cutoff;
                let sinc = if phase.abs() < 1e-12 {
                    1.0
                } else {
                    phase.sin() / phase
                };
                let weight =
                    cutoff * sinc * (0.5 + 0.5 * (std::f64::consts::PI * distance / 32.0).cos());
                let index = reflect(index, pcm.len() / 2);
                for (c, value) in sum.iter_mut().enumerate() {
                    *value += f64::from(pcm[index * 2 + c]) * weight;
                }
                norm += weight;
            }
            for c in 0..2 {
                result[frame * 2 + c] = (sum[c] / norm) as f32;
            }
        }
        result
    }

    /// Tabelle und direkter Weg sind bitgleich, und beide weichen vom
    /// Vergleichsresampler nur in der Rundung der Lage ab — fuer alle zugelassenen
    /// Raten, hin und zurueck, auch fuer ein Paar ohne Tabelle (44 099 Hz).
    #[test]
    fn polyphasentabelle_ist_bitgleich_zum_direkten_weg_und_nah_am_alten() {
        let quelle: Vec<f32> = (0..6000)
            .flat_map(|i| {
                let t = i as f64 / 48000.0;
                [
                    (0.4 * (std::f64::consts::TAU * 997.0 * t).sin()) as f32,
                    (0.3 * (std::f64::consts::TAU * 3001.0 * t).cos() + 0.01) as f32,
                ]
            })
            .collect();
        for (from, to) in [
            (48000, 44100),
            (44100, 48000),
            (96000, 44100),
            (44100, 96000),
            (32000, 44100),
            (8000, 44100),
            (192000, 44100),
            (44099, 44100),
        ] {
            let frames = (quelle.len() / 2 * to as usize).div_ceil(from as usize);
            let tabelle = resample(&quelle, from, to, frames, &mut || false).unwrap();
            let direkt = resample_limited(&quelle, from, to, frames, 0, &mut || false).unwrap();
            assert_eq!(
                tabelle.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
                direkt.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
                "{from} -> {to}"
            );
            let alt = reference(&quelle, from, to, frames);
            let abweichung = tabelle
                .iter()
                .zip(&alt)
                .map(|(a, b)| (a - b).abs())
                .fold(0.0f32, f32::max);
            assert!(abweichung < 1e-6, "{from} -> {to}: {abweichung}");
        }
        assert_eq!(table_bytes(48000, 44100), 147 * 65 * 8);
        assert_eq!(
            table_bytes(44099, 44100),
            0,
            "ueber der Grenze ohne Tabelle"
        );
        assert_eq!(table_bytes(44100, 44100), 0);
    }
}
