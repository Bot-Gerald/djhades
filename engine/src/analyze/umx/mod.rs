//! UMX-HQ-Inferenz auf der CPU. Ausschliesslich Offline-Analyse.
//!
//! ## Ein Netz je Ziel und Auftrag
//!
//! Jedes Netz wird genau einmal geladen und rechnet alle Bloecke. Erst danach
//! folgen Wiener-Masken und Overlap-Add, Frame fuer Frame.
mod hash;
pub mod model;
mod network;
mod signal;
#[cfg(test)]
mod tests;

use signal::{Complex, HOP, WIDTH};
use std::borrow::Cow;

pub const RATE: u32 = 44_100;
pub const WORK_BYTES: u64 = 192 * 1024 * 1024;
pub const MAX_SECONDS: u64 = 20;
pub const MAX_FRAMES: u64 = 960_000;
pub const PROFILE: &str = "cpu-block128-context32-wiener2-diagonal";
const CORE: usize = 128;
const CONTEXT: usize = 32;
/// Werte der 43 Tensoren eines geladenen Netzes, aufgerundet auf die Dateigroesse.
const NETWORK_BYTES: u64 = 35_615_442;
/// Fuer kleine Zwischenstaende, Decoder, Writer und Allokatorreste.
const RESERVE_BYTES: u64 = 24 * 1024 * 1024;

/// Schaetzt die Betraege eines Ziels fuer einen Block (Zeit x Kanal x Frequenz).
trait Estimator {
    fn estimate(
        &self,
        magnitudes: &[f32],
        cancel: &mut dyn FnMut() -> bool,
    ) -> Result<Vec<f32>, String>;
}

/// Laedt den Schaetzer eines Ziels (0 vocals, 1 drums, 2 bass, 3 other).
type Loader<'a> =
    dyn FnMut(usize, &mut dyn FnMut() -> bool) -> Result<Box<dyn Estimator>, String> + 'a;

pub fn separate(
    pcm: &[f32],
    rate: u32,
    models: &mut model::Models,
    cancel: &mut dyn FnMut() -> bool,
) -> Result<[Vec<f32>; 4], String> {
    separate_with(
        pcm,
        rate,
        &mut |target, cancel| Ok(Box::new(models.load(target, cancel)?) as Box<dyn Estimator>),
        cancel,
    )
}

fn separate_with(
    pcm: &[f32],
    rate: u32,
    load: &mut Loader<'_>,
    cancel: &mut dyn FnMut() -> bool,
) -> Result<[Vec<f32>; 4], String> {
    if pcm.is_empty()
        || !pcm.len().is_multiple_of(2)
        || !(8000..=192000).contains(&rate)
        || pcm.len() / 2 > MAX_SECONDS as usize * rate as usize
        || pcm.len() > 2 * MAX_FRAMES as usize
        || pcm.iter().any(|v| !v.is_finite())
    {
        return Err("Ungueltiges Audiofenster fuer UMX-HQ".into());
    }
    if cancel() {
        return Err("abgebrochen".into());
    }
    let frames = (pcm.len() / 2 * RATE as usize).div_ceil(rate as usize);
    // Bei 44,1 kHz keine Kopie des Originals: Es ist schon die Arbeitsrate.
    let input: Cow<[f32]> = if rate == RATE {
        Cow::Borrowed(pcm)
    } else {
        Cow::Owned(signal::resample(pcm, rate, RATE, frames, cancel)?)
    };
    let window = signal::window();
    let total = frames / HOP + 1;
    let magnitudes = signal::magnitudes(&input, total, &window, cancel)?;
    let mut estimates: Vec<Vec<f32>> = Vec::with_capacity(4);
    for target in 0..4 {
        if cancel() {
            return Err("abgebrochen".into());
        }
        let network = load(target, cancel)?;
        let mut estimate = Vec::new();
        estimate
            .try_reserve_exact(total * WIDTH)
            .map_err(|_| "Kein Speicher fuer die Schaetzung".to_string())?;
        estimate.resize(total * WIDTH, 0.0f32);
        for start in (0..total).step_by(CORE) {
            if cancel() {
                return Err("abgebrochen".into());
            }
            let first = start.saturating_sub(CONTEXT);
            let end = (start + CORE + CONTEXT).min(total);
            let core_end = (start + CORE).min(total);
            let block = network.estimate(&magnitudes[first * WIDTH..end * WIDTH], cancel)?;
            if block.len() != (end - first) * WIDTH {
                return Err("Ungueltige Schaetzung".into());
            }
            // Kontext wird gerechnet, aber nur die zentralen Frames zaehlen.
            estimate[start * WIDTH..core_end * WIDTH]
                .copy_from_slice(&block[(start - first) * WIDTH..(core_end - first) * WIDTH]);
        }
        // Erst freigeben, dann das naechste laden: nur ein Netz resident.
        drop(network);
        estimates.push(estimate);
    }
    drop(magnitudes);
    let mut outputs: [Vec<f32>; 4] = std::array::from_fn(|_| vec![0.0; input.len()]);
    let mut normalizer = vec![0.0; frames];
    let mut scratch = signal::Scratch::new();
    let mut spectrum = vec![Complex::default(); WIDTH];
    let mut separated: [Vec<Complex>; 4] = std::array::from_fn(|_| vec![Complex::default(); WIDTH]);
    for frame in 0..total {
        if cancel() {
            return Err("abgebrochen".into());
        }
        signal::frame_spectrum(&input, frame, &window, &mut spectrum, &mut scratch);
        let base = frame * WIDTH;
        for i in 0..WIDTH {
            let weights = signal::wiener(std::array::from_fn(|s| estimates[s][base + i]));
            for s in 0..4 {
                separated[s][i] = Complex {
                    re: spectrum[i].re * weights[s],
                    im: spectrum[i].im * weights[s],
                };
            }
        }
        for s in 0..4 {
            signal::add_frame(
                &separated[s],
                frame,
                &mut outputs[s],
                if s == 0 { Some(&mut normalizer) } else { None },
                &window,
                &mut scratch,
            );
        }
    }
    drop(estimates);
    for output in &mut outputs {
        for (i, value) in output.iter_mut().enumerate() {
            *value /= normalizer[i / 2] as f32;
        }
        if rate != RATE {
            *output = signal::resample(output, RATE, rate, pcm.len() / 2, cancel)?;
        }
    }
    // Der Resampling-/Rundungsrest gehoert definiert zu "other". Kein Limiter:
    // alle vier Spuren rekonstruieren die unveraenderte Originalmischung.
    for (i, original) in pcm.iter().enumerate() {
        outputs[3][i] = *original - ((outputs[0][i] + outputs[1][i]) + outputs[2][i]);
    }
    if outputs.iter().flatten().any(|v| !v.is_finite()) {
        return Err("Ungueltiges Trennergebnis".into());
    }
    Ok(outputs)
}

/// Rechnung, kein Messwert: der groesste gleichzeitige Pufferbedarf eines Auftrags
/// — Original-PCM des Aufrufers, Arbeitskopie bei 44,1 kHz, Betraege, vier
/// gepufferte Schaetzungen, ein Netz, Blockzwischenstaende, Ausgaenge, Normierung,
/// Rueckwandlung und Polyphasentabelle, dazu die feste Reserve.
pub fn work_bytes(source_frames: u64, rate: u32) -> u64 {
    let rate = rate.max(1);
    let source = source_frames;
    let frames = (source * u64::from(RATE)).div_ceil(u64::from(rate));
    let total = frames / HOP as u64 + 1;
    let pcm = source * 8;
    let input = if rate == RATE { 0 } else { frames * 8 };
    let matrix = total * WIDTH as u64 * 4;
    let table = signal::table_bytes(rate, RATE).max(signal::table_bytes(RATE, rate));
    let networks = pcm + input + matrix + 4 * matrix + NETWORK_BYTES + block_bytes() + table;
    let outputs = 4 * frames * 8;
    let normalizer = frames * 8;
    let scratch = 6 * WIDTH as u64 * 16 + 2 * signal::FFT as u64 * 8;
    let wiener = pcm + input + 4 * matrix + outputs + normalizer + scratch;
    let back = if rate == RATE { 0 } else { source * 8 };
    let returning = pcm + input + outputs + normalizer + back + table;
    networks.max(wiener).max(returning) + RESERVE_BYTES
}

/// Alle Zwischenstaende eines Netzlaufs ueber einen Block von 192 Frames,
/// als waeren sie gleichzeitig da: Eingang, Encoder, Sequenz, naechste Schicht,
/// Eingangsprojektion, Verbund, Mitte und Ergebnis.
fn block_bytes() -> u64 {
    let frames = (CORE + 2 * CONTEXT) as u64;
    let hidden = 512u64;
    let input = 2 * 1487;
    frames
        * 4
        * (input + hidden + hidden + hidden + 2 * hidden + 2 * hidden + hidden + WIDTH as u64)
}
