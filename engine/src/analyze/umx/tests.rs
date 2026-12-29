use super::network::{Network, Tensor};
use super::signal::{Scratch, add_frame, frame_spectrum, wiener};
use super::*;

fn fixture(value: &serde_json::Value) -> Network {
    let tensors = value["tensors"]
        .as_object()
        .unwrap()
        .iter()
        .map(|(name, tensor)| {
            (
                name.clone(),
                Tensor {
                    shape: tensor["shape"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|v| v.as_u64().unwrap() as usize)
                        .collect(),
                    values: tensor["values"]
                        .as_array()
                        .unwrap()
                        .iter()
                        .map(|v| v.as_f64().unwrap() as f32)
                        .collect(),
                },
            )
        })
        .collect();
    Network {
        tensors,
        bins: 2,
        input_bins: 1,
        hidden: 2,
    }
}

#[test]
fn umxhq_kleinnetz_bitgenau_und_dreischichtige_bilstm_referenz() {
    let fixtures: serde_json::Value =
        serde_json::from_str(include_str!("../../../../proben/umx/kleinnetz.json")).unwrap();
    for value in fixtures.as_array().unwrap() {
        let network = fixture(value);
        network.validate().unwrap();
        let input: Vec<f32> = value["input"]
            .as_array()
            .unwrap()
            .iter()
            .map(|v| v.as_f64().unwrap() as f32)
            .collect();
        let output = network.infer(&input, &mut || false).unwrap();
        for (i, actual) in output.iter().enumerate() {
            let expected = value["expected"][i].as_f64().unwrap() as f32;
            if value["name"] == "exact" {
                assert_eq!(
                    actual.to_bits(),
                    value["expectedBits"][i].as_u64().unwrap() as u32,
                    "Sample {i}"
                );
            } else {
                // libm-tanh/exp duerfen plattformabhaengig um wenige ULP abweichen.
                assert!(
                    (actual - expected).abs() <= 3e-6 * expected.abs().max(1.0),
                    "Sample {i}: {actual} statt {expected}"
                );
            }
        }
        assert!(network.infer(&input, &mut || true).is_err());
    }
}

#[test]
fn umxhq_beschaedigtes_netz_ist_keine_inferenz() {
    let values: serde_json::Value =
        serde_json::from_str(include_str!("../../../../proben/umx/kleinnetz.json")).unwrap();
    let mut network = fixture(&values[0]);
    network
        .tensors
        .get_mut("lstm.weight_hh_l2_reverse")
        .unwrap()
        .shape[0] = 99;
    assert!(network.validate().is_err());
    let mut network = fixture(&values[0]);
    network.tensors.get_mut("bn3.running_var").unwrap().values[0] = -1.0;
    assert!(network.validate().is_err());
}

#[test]
fn umxhq_ohne_gewichte_ein_satz_und_keine_rechnung() {
    let folder = crate::testordner::Testordner::neu("umxhq-fehlt");
    let error = model::Models::open(folder.pfad(), &mut || false)
        .err()
        .unwrap();
    assert!(error.starts_with("nicht verfügbar:"));
    assert_eq!(std::fs::read_dir(folder.pfad()).unwrap().count(), 0);
}

// ── Ziel aussen, Netz einmal, Kacheln bitgleich

/// Schaetzer, dessen Ergebnis von der Lage im Block abhaengt: Ein falscher
/// Ausschnitt (Kontext statt Kern) gaebe andere Masken und fiele auf.
struct Positional {
    scale: f32,
    calls: std::rc::Rc<std::cell::Cell<usize>>,
}

impl Estimator for Positional {
    fn estimate(
        &self,
        magnitudes: &[f32],
        cancel: &mut dyn FnMut() -> bool,
    ) -> Result<Vec<f32>, String> {
        if cancel() {
            return Err("abgebrochen".into());
        }
        self.calls.set(self.calls.get() + 1);
        Ok(magnitudes
            .as_chunks::<WIDTH>()
            .0
            .iter()
            .enumerate()
            .flat_map(|(t, frame)| {
                let factor = self.scale * (1.0 + 0.01 * t as f32);
                frame.iter().map(move |v| v * factor)
            })
            .collect())
    }
}

/// Die Vergleichsrechnung: Bloecke aussen, je Block alle vier Schaetzer, je Block
/// das komplexe Spektrum mit Kontext.
fn block_reference(pcm: &[f32], rate: u32, estimators: &[Positional; 4]) -> [Vec<f32>; 4] {
    let frames = (pcm.len() / 2 * RATE as usize).div_ceil(rate as usize);
    let input = signal::resample(pcm, rate, RATE, frames, &mut || false).unwrap();
    let mut outputs: [Vec<f32>; 4] = std::array::from_fn(|_| vec![0.0; input.len()]);
    let mut normalizer = vec![0.0; frames];
    let window = signal::window();
    let total = frames / HOP + 1;
    let mut scratch = Scratch::new();
    for start in (0..total).step_by(CORE) {
        let first = start.saturating_sub(CONTEXT);
        let end = (start + CORE + CONTEXT).min(total);
        let mut spectrum = vec![Complex::default(); (end - first) * WIDTH];
        for t in first..end {
            frame_spectrum(
                &input,
                t,
                &window,
                &mut spectrum[(t - first) * WIDTH..(t - first + 1) * WIDTH],
                &mut scratch,
            );
        }
        let magnitude: Vec<f32> = spectrum.iter().map(|v| v.re.hypot(v.im) as f32).collect();
        let estimates: Vec<Vec<f32>> = estimators
            .iter()
            .map(|e| e.estimate(&magnitude, &mut || false).unwrap())
            .collect();
        let mut separated: [Vec<Complex>; 4] =
            std::array::from_fn(|_| vec![Complex::default(); WIDTH]);
        for frame in start..(start + CORE).min(total) {
            let base = (frame - first) * WIDTH;
            for (i, bin) in spectrum[base..base + WIDTH].iter().enumerate() {
                let weights = wiener(std::array::from_fn(|s| estimates[s][base + i]));
                for s in 0..4 {
                    separated[s][i] = Complex {
                        re: bin.re * weights[s],
                        im: bin.im * weights[s],
                    };
                }
            }
            for s in 0..4 {
                add_frame(
                    &separated[s],
                    frame,
                    &mut outputs[s],
                    if s == 0 { Some(&mut normalizer) } else { None },
                    &window,
                    &mut scratch,
                );
            }
        }
    }
    for output in &mut outputs {
        for (i, value) in output.iter_mut().enumerate() {
            *value /= normalizer[i / 2] as f32;
        }
        if rate != RATE {
            *output = signal::resample(output, RATE, rate, pcm.len() / 2, &mut || false).unwrap();
        }
    }
    for (i, original) in pcm.iter().enumerate() {
        outputs[3][i] = *original - ((outputs[0][i] + outputs[1][i]) + outputs[2][i]);
    }
    outputs
}

fn stereo_ton(frames: usize, rate: u32) -> Vec<f32> {
    (0..frames)
        .flat_map(|i| {
            let t = i as f64 / f64::from(rate);
            [
                (0.3 * (std::f64::consts::TAU * 220.0 * t).sin()
                    + 0.1 * (std::f64::consts::TAU * 3300.0 * t).sin()) as f32,
                (0.2 * (std::f64::consts::TAU * 440.0 * t).cos()) as f32,
            ]
        })
        .collect()
}

fn estimators(calls: &std::rc::Rc<std::cell::Cell<usize>>) -> [Positional; 4] {
    std::array::from_fn(|s| Positional {
        scale: (s + 1) as f32,
        calls: calls.clone(),
    })
}

#[test]
fn umxhq_ziel_aussen_ist_bitgleich_zur_blockschleife() {
    // 3,2 s bei 48 kHz: 138 Spektralframes, also zwei Bloecke mit Kontext an
    // der Naht, dazu Hin- und Rueckwandlung.
    for (frames, rate) in [(153_600, 48_000), (141_120, 44_100)] {
        let pcm = stereo_ton(frames, rate);
        let calls = std::rc::Rc::new(std::cell::Cell::new(0));
        let reference = block_reference(&pcm, rate, &estimators(&calls));
        let mut loads = 0;
        let fresh = std::rc::Rc::new(std::cell::Cell::new(0));
        let mut load = |target: usize, _: &mut dyn FnMut() -> bool| {
            loads += 1;
            Ok(Box::new(Positional {
                scale: (target + 1) as f32,
                calls: fresh.clone(),
            }) as Box<dyn Estimator>)
        };
        let stems = separate_with(&pcm, rate, &mut load, &mut || false).unwrap();
        assert_eq!(loads, 4, "jedes Ziel genau einmal geladen ({rate} Hz)");
        assert_eq!(
            fresh.get(),
            calls.get(),
            "gleich viele Blockrechnungen wie die Blockschleife"
        );
        for s in 0..4 {
            assert_eq!(stems[s].len(), pcm.len());
            assert!(
                stems[s]
                    .iter()
                    .zip(&reference[s])
                    .all(|(a, b)| a.to_bits() == b.to_bits()),
                "Stem {s} bei {rate} Hz weicht von der Blockschleife ab"
            );
        }
    }
}

/// Konstante Masken: Schaetzer s liefert (s+1) mal den Betrag, also Maske
/// (s+1)^2 / 30. Bei 44,1 kHz (ohne Wandlung) ist jeder Stem diese Maske mal
/// das Original — bis auf die STFT-Rundung. Rekombination exakt.
#[test]
fn umxhq_konstante_masken_teilen_das_original_im_festen_verhaeltnis() {
    let pcm = stereo_ton(100_000, 44_100);
    let mut load = |target: usize, _: &mut dyn FnMut() -> bool| {
        let factor = (target + 1) as f32;
        struct Constant(f32);
        impl Estimator for Constant {
            fn estimate(
                &self,
                magnitudes: &[f32],
                _: &mut dyn FnMut() -> bool,
            ) -> Result<Vec<f32>, String> {
                Ok(magnitudes.iter().map(|v| v * self.0).collect())
            }
        }
        Ok(Box::new(Constant(factor)) as Box<dyn Estimator>)
    };
    let stems = separate_with(&pcm, 44_100, &mut load, &mut || false).unwrap();
    for (s, stem) in stems.iter().enumerate().take(3) {
        let mask = ((s + 1) * (s + 1)) as f32 / 30.0;
        let error = stem
            .iter()
            .zip(&pcm)
            .map(|(a, b)| (a - mask * b).abs())
            .fold(0.0f32, f32::max);
        assert!(error < 1e-5, "Stem {s}: {error}");
    }
    for i in 0..pcm.len() {
        let sum = ((stems[0][i] + stems[1][i]) + stems[2][i]) + stems[3][i];
        assert!((sum - pcm[i]).abs() <= 1e-6, "Sample {i}");
    }
}

/// Ein Abbruch waehrend des ersten Netzes laedt kein weiteres: Der Schaetzer
/// des Ziels 0 setzt den Abbruchwunsch, und vor dem naechsten Laden wird gefragt.
#[test]
fn umxhq_abbruch_laedt_kein_weiteres_netz() {
    struct Stopping(std::rc::Rc<std::cell::Cell<bool>>);
    impl Estimator for Stopping {
        fn estimate(
            &self,
            magnitudes: &[f32],
            _: &mut dyn FnMut() -> bool,
        ) -> Result<Vec<f32>, String> {
            self.0.set(true);
            Ok(magnitudes.to_vec())
        }
    }
    let pcm = stereo_ton(50_000, 44_100);
    let stop = std::rc::Rc::new(std::cell::Cell::new(false));
    let mut loads = 0;
    let mut load = |_: usize, _: &mut dyn FnMut() -> bool| {
        loads += 1;
        Ok(Box::new(Stopping(stop.clone())) as Box<dyn Estimator>)
    };
    let result = separate_with(&pcm, 44_100, &mut load, &mut || stop.get());
    assert_eq!(result.err().as_deref(), Some("abgebrochen"));
    assert_eq!(loads, 1, "nach dem Abbruch wird kein weiteres Netz geladen");
}

/// Das Vergleichsnetz ohne Kacheln: Namen je Element nachschlagen, jede Zeile je
/// Frame, die Projektion im Gate-Ausdruck. Referenz fuer die Kacheln.
fn old_dot(a: &[f32], b: &[f32]) -> f32 {
    let mut sums = [0.0f32; 8];
    let end = a.len() / 8 * 8;
    for i in (0..end).step_by(8) {
        for (lane, sum) in sums.iter_mut().enumerate() {
            *sum += a[i + lane] * b[i + lane];
        }
    }
    let mut value = sums.into_iter().sum::<f32>();
    for i in end..a.len() {
        value += a[i] * b[i];
    }
    value
}

fn old_infer(n: &Network, magnitudes: &[f32]) -> Vec<f32> {
    let v = |name: &str| n.tensors[name].values.as_slice();
    let linear = |name: &str, input: &[f32], output: &mut [f32]| {
        let weights = v(&format!("{name}.weight"));
        for (value, row) in output.iter_mut().zip(weights.chunks_exact(input.len())) {
            *value = old_dot(row, input);
        }
    };
    let norm = |name: &str, values: &mut [f32]| {
        let (w, b) = (v(&format!("{name}.weight")), v(&format!("{name}.bias")));
        let (m, var) = (
            v(&format!("{name}.running_mean")),
            v(&format!("{name}.running_var")),
        );
        for (i, value) in values.iter_mut().enumerate() {
            *value = (*value - m[i]) / (var[i] + 1e-5).sqrt() * w[i] + b[i];
        }
    };
    let width = n.bins * 2;
    let frames = magnitudes.len() / width;
    let h = n.hidden;
    let mut encoded = vec![0.0; frames * h];
    let mut input = vec![0.0; n.input_bins * 2];
    for t in 0..frames {
        for c in 0..2 {
            for b in 0..n.input_bins {
                input[c * n.input_bins + b] = (magnitudes[t * width + c * n.bins + b]
                    + v("input_mean")[b])
                    * v("input_scale")[b];
            }
        }
        let row = &mut encoded[t * h..(t + 1) * h];
        linear("fc1", &input, row);
        norm("bn1", row);
        for value in row {
            *value = value.tanh();
        }
    }
    let mut sequence = encoded.clone();
    for layer in 0..3 {
        let mut next = vec![0.0; frames * h];
        for (direction, suffix) in ["", "_reverse"].into_iter().enumerate() {
            let d = h / 2;
            let wi = v(&format!("lstm.weight_ih_l{layer}{suffix}"));
            let wh = v(&format!("lstm.weight_hh_l{layer}{suffix}"));
            let bi = v(&format!("lstm.bias_ih_l{layer}{suffix}"));
            let bh = v(&format!("lstm.bias_hh_l{layer}{suffix}"));
            let mut cell = vec![0.0f32; d];
            let mut hidden = vec![0.0f32; d];
            let mut gates = vec![0.0f32; 4 * d];
            for step in 0..frames {
                let t = if direction == 0 {
                    step
                } else {
                    frames - 1 - step
                };
                for (j, gate) in gates.iter_mut().enumerate() {
                    *gate = old_dot(&wi[j * h..(j + 1) * h], &sequence[t * h..(t + 1) * h])
                        + old_dot(&wh[j * d..(j + 1) * d], &hidden)
                        + bi[j]
                        + bh[j];
                }
                for j in 0..d {
                    let sigmoid = |x: f32| 1.0 / (1.0 + (-x).exp());
                    cell[j] = sigmoid(gates[d + j]) * cell[j]
                        + sigmoid(gates[j]) * gates[2 * d + j].tanh();
                    hidden[j] = sigmoid(gates[3 * d + j]) * cell[j].tanh();
                    next[t * h + direction * d + j] = hidden[j];
                }
            }
        }
        sequence = next;
    }
    let mut result = vec![0.0; magnitudes.len()];
    let mut joined = vec![0.0; h * 2];
    let mut middle = vec![0.0; h];
    for t in 0..frames {
        joined[..h].copy_from_slice(&encoded[t * h..(t + 1) * h]);
        joined[h..].copy_from_slice(&sequence[t * h..(t + 1) * h]);
        linear("fc2", &joined, &mut middle);
        norm("bn2", &mut middle);
        for value in &mut middle {
            *value = value.max(0.0);
        }
        let row = &mut result[t * width..(t + 1) * width];
        linear("fc3", &middle, row);
        norm("bn3", row);
        for (i, value) in row.iter_mut().enumerate() {
            let b = i % n.bins;
            *value = (*value * v("output_scale")[b] + v("output_mean")[b]).max(0.0)
                * magnitudes[t * width + i];
        }
    }
    result
}

/// Ein Zufallsnetz mit allen 43 Tensoren in kleinen Massen (Lauflaengen, die
/// weder durch 8 noch durch die Kachel teilbar sind).
fn random_network(bins: usize, input_bins: usize, hidden: usize, seed: u64) -> Network {
    let mut state = seed;
    let mut next = || {
        state = state
            .wrapping_mul(6364136223846793005)
            .wrapping_add(1442695040888963407);
        ((state >> 40) as f32 / (1u64 << 24) as f32) - 0.5
    };
    let h = hidden;
    let mut shapes: Vec<(String, Vec<usize>)> = vec![
        ("input_mean".into(), vec![input_bins]),
        ("input_scale".into(), vec![input_bins]),
        ("output_mean".into(), vec![bins]),
        ("output_scale".into(), vec![bins]),
        ("fc1.weight".into(), vec![h, 2 * input_bins]),
        ("fc2.weight".into(), vec![h, 2 * h]),
        ("fc3.weight".into(), vec![2 * bins, h]),
    ];
    for (name, size) in [("bn1", h), ("bn2", h), ("bn3", 2 * bins)] {
        for suffix in ["weight", "bias", "running_mean", "running_var"] {
            shapes.push((format!("{name}.{suffix}"), vec![size]));
        }
    }
    for layer in 0..3 {
        for direction in ["", "_reverse"] {
            shapes.push((
                format!("lstm.weight_ih_l{layer}{direction}"),
                vec![2 * h, h],
            ));
            shapes.push((
                format!("lstm.weight_hh_l{layer}{direction}"),
                vec![2 * h, h / 2],
            ));
            shapes.push((format!("lstm.bias_ih_l{layer}{direction}"), vec![2 * h]));
            shapes.push((format!("lstm.bias_hh_l{layer}{direction}"), vec![2 * h]));
        }
    }
    let tensors = shapes
        .into_iter()
        .map(|(name, shape)| {
            let count = shape.iter().product();
            let positive = name.ends_with("running_var");
            let values = (0..count)
                .map(|_| {
                    let x = next();
                    if positive { x + 0.75 } else { x }
                })
                .collect();
            (name, Tensor { shape, values })
        })
        .collect();
    Network {
        tensors,
        bins,
        input_bins,
        hidden,
    }
}

#[test]
fn umxhq_kacheln_und_vorab_aufgeloeste_tensoren_sind_bitgleich_zum_alten_netz() {
    for (seed, frames) in [(1, 1), (2, 7), (3, 8), (4, 19), (5, 41)] {
        let network = random_network(13, 11, 18, seed);
        network.validate().unwrap();
        let mut state = seed * 977;
        let magnitudes: Vec<f32> = (0..frames * 26)
            .map(|_| {
                state = state
                    .wrapping_mul(2862933555777941757)
                    .wrapping_add(3037000493);
                (state >> 41) as f32 / (1u64 << 23) as f32
            })
            .collect();
        let neu = network.infer(&magnitudes, &mut || false).unwrap();
        let alt = old_infer(&network, &magnitudes);
        assert_eq!(
            neu.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            alt.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            "Saat {seed}, {frames} Frames"
        );
    }
}

#[test]
fn umxhq_speicherrechnung_bleibt_unter_dem_joblimit() {
    let mut worst = 0;
    for rate in [
        8_000u32, 11_025, 22_050, 32_000, 44_100, 48_000, 88_200, 96_000, 192_000,
    ] {
        let frames = MAX_FRAMES.min(u64::from(rate) * MAX_SECONDS);
        let bytes = work_bytes(frames, rate);
        assert!(
            bytes <= WORK_BYTES,
            "{rate} Hz: {bytes} Byte ueber {WORK_BYTES}"
        );
        worst = worst.max(bytes);
    }
    // 48 kHz, 20 s ist der groesste Fall: 960 000 Quell- und 882 000 Arbeitsframes.
    assert_eq!(worst, work_bytes(960_000, 48_000));
    assert_eq!(worst, 154_827_010);
    assert!(worst < 160 * 1024 * 1024, "{worst}");
}

#[test]
#[ignore = "Echte UMX-HQ-Gewichte und ruhiges CPU-Messfenster erforderlich"]
fn umxhq_messung_einer_audiominute() {
    let started = std::time::Instant::now();
    let mut models = model::Models::open(&model::directory(), &mut || false).unwrap();
    let mut max_error = 0.0f32;
    for part in 0..3 {
        let pcm: Vec<f32> = (0..20 * RATE as usize)
            .flat_map(|i| {
                let t = (i + part * 20 * RATE as usize) as f64 / f64::from(RATE);
                [
                    (0.25 * (std::f64::consts::TAU * 220.0 * t).sin()) as f32,
                    (0.125 * (std::f64::consts::TAU * 440.0 * t).sin()) as f32,
                ]
            })
            .collect();
        let stems = separate(&pcm, RATE, &mut models, &mut || false).unwrap();
        assert!(stems.iter().all(|stem| stem.len() == pcm.len()));
        for i in 0..pcm.len() {
            let sum = ((stems[0][i] + stems[1][i]) + stems[2][i]) + stems[3][i];
            max_error = max_error.max((pcm[i] - sum).abs());
        }
    }
    assert!(max_error < 1e-6);
    println!(
        "UMXHQ_AUDIOSEKUNDEN=60 UMXHQ_DAUER_MS={} UMXHQ_BUDGET_BYTES={} UMXHQ_REKOMBINATION_MAX={max_error}",
        started.elapsed().as_millis(),
        WORK_BYTES
    );
}

/// Dieselbe Messung mit einer 48-kHz-Quelle (Hin- und Rueckwandlung), ein
/// Fenster von 20 s — der groesste Fall der Speicherrechnung.
#[test]
#[ignore = "Echte UMX-HQ-Gewichte erforderlich"]
fn umxhq_messung_zwanzig_sekunden_bei_48_khz() {
    let started = std::time::Instant::now();
    let mut models = model::Models::open(&model::directory(), &mut || false).unwrap();
    let pcm = stereo_ton(960_000, 48_000);
    let stems = separate(&pcm, 48_000, &mut models, &mut || false).unwrap();
    assert!(stems.iter().all(|stem| stem.len() == pcm.len()));
    println!(
        "UMXHQ_48K_AUDIOSEKUNDEN=20 UMXHQ_48K_DAUER_MS={} UMXHQ_48K_RECHNUNG_BYTES={}",
        started.elapsed().as_millis(),
        work_bytes(960_000, 48_000)
    );
}
