//! Eigenes Open-Unmix-Evaluationsnetz, Tensorlayout Zeit x Kanal x Frequenz.
//!
//! Die Tensoren werden einmal je Block nachgeschlagen statt je Element, und die
//! Matrixprodukte laufen ueber Kacheln aus [`TILE`] Frames, damit jede
//! Gewichtszeile fuer mehrere Frames aus dem Cache kommt.
use std::collections::BTreeMap;

pub(super) struct Tensor {
    pub shape: Vec<usize>,
    pub values: Vec<f32>,
}

pub(super) struct Network {
    pub tensors: BTreeMap<String, Tensor>,
    pub bins: usize,
    pub input_bins: usize,
    pub hidden: usize,
}

/// So viele Frames teilen sich eine Gewichtszeile.
const TILE: usize = 8;

pub(super) fn dot(a: &[f32], b: &[f32]) -> f32 {
    // Feste Summationsfolge; kein FMA. Acht unabhaengige Bahnen fuer die CPU.
    let mut sums = [0.0f32; 8];
    let (left, left_rest) = a.as_chunks::<8>();
    let (right, right_rest) = b.as_chunks::<8>();
    for (x, y) in left.iter().zip(right) {
        for lane in 0..8 {
            sums[lane] += x[lane] * y[lane];
        }
    }
    let mut value = sums.into_iter().sum::<f32>();
    for (x, y) in left_rest.iter().zip(right_rest) {
        value += x * y;
    }
    value
}

/// `outputs[t][r] = dot(zeile r, inputs[t])` fuer alle Frames, in Kacheln.
fn linear_frames(
    weights: &[f32],
    inputs: &[f32],
    input_len: usize,
    outputs: &mut [f32],
    output_len: usize,
) {
    let frames = inputs.len() / input_len;
    for tile in (0..frames).step_by(TILE) {
        let end = (tile + TILE).min(frames);
        for (r, row) in weights.chunks_exact(input_len).take(output_len).enumerate() {
            for t in tile..end {
                outputs[t * output_len + r] = dot(row, &inputs[t * input_len..(t + 1) * input_len]);
            }
        }
    }
}

struct Norm<'a> {
    weight: &'a [f32],
    bias: &'a [f32],
    mean: &'a [f32],
    var: &'a [f32],
}

impl Norm<'_> {
    fn apply(&self, values: &mut [f32]) {
        for (i, value) in values.iter_mut().enumerate() {
            *value = (*value - self.mean[i]) / (self.var[i] + 1e-5).sqrt() * self.weight[i]
                + self.bias[i];
        }
    }
}

struct Lstm<'a> {
    wi: &'a [f32],
    wh: &'a [f32],
    bi: &'a [f32],
    bh: &'a [f32],
}

/// Alle Tensorbezuege eines Laufs, einmal aufgeloest.
struct Weights<'a> {
    input_mean: &'a [f32],
    input_scale: &'a [f32],
    output_mean: &'a [f32],
    output_scale: &'a [f32],
    fc1: &'a [f32],
    fc2: &'a [f32],
    fc3: &'a [f32],
    bn: [Norm<'a>; 3],
    lstm: [[Lstm<'a>; 2]; 3],
}

impl Network {
    pub fn validate(&self) -> Result<(), String> {
        let h = self.hidden;
        if h == 0 || !h.is_multiple_of(2) || self.input_bins == 0 || self.input_bins > self.bins {
            return Err("Ungueltige Netzdimensionen".into());
        }
        let mut expected = BTreeMap::new();
        for (name, shape) in [
            ("input_mean", vec![self.input_bins]),
            ("input_scale", vec![self.input_bins]),
            ("output_mean", vec![self.bins]),
            ("output_scale", vec![self.bins]),
            ("fc1.weight", vec![h, 2 * self.input_bins]),
            ("fc2.weight", vec![h, 2 * h]),
            ("fc3.weight", vec![2 * self.bins, h]),
        ] {
            expected.insert(name.to_string(), shape);
        }
        for (name, size) in [("bn1", h), ("bn2", h), ("bn3", self.bins * 2)] {
            for suffix in ["weight", "bias", "running_mean", "running_var"] {
                expected.insert(format!("{name}.{suffix}"), vec![size]);
            }
        }
        for layer in 0..3 {
            for direction in ["", "_reverse"] {
                for (kind, shape) in [
                    ("weight_ih", vec![2 * h, h]),
                    ("weight_hh", vec![2 * h, h / 2]),
                    ("bias_ih", vec![2 * h]),
                    ("bias_hh", vec![2 * h]),
                ] {
                    expected.insert(format!("lstm.{kind}_l{layer}{direction}"), shape);
                }
            }
        }
        if expected.len() != self.tensors.len() {
            return Err("Unerwartete Tensoranzahl".into());
        }
        for (name, shape) in expected {
            let tensor = self
                .tensors
                .get(&name)
                .ok_or_else(|| format!("Tensor fehlt: {name}"))?;
            if tensor.shape != shape
                || tensor.values.len() != shape.iter().product::<usize>()
                || tensor.values.iter().any(|v| !v.is_finite())
                || (name.ends_with("running_var") && tensor.values.iter().any(|v| *v < 0.0))
            {
                return Err(format!("Tensor ungueltig: {name}"));
            }
        }
        Ok(())
    }

    fn weights(&self) -> Result<Weights<'_>, String> {
        let get = |name: &str| -> Result<&[f32], String> {
            self.tensors
                .get(name)
                .map(|tensor| tensor.values.as_slice())
                .ok_or_else(|| format!("Tensor fehlt: {name}"))
        };
        let norm = |name: &str| -> Result<Norm<'_>, String> {
            Ok(Norm {
                weight: get(&format!("{name}.weight"))?,
                bias: get(&format!("{name}.bias"))?,
                mean: get(&format!("{name}.running_mean"))?,
                var: get(&format!("{name}.running_var"))?,
            })
        };
        let lstm = |layer: usize, suffix: &str| -> Result<Lstm<'_>, String> {
            Ok(Lstm {
                wi: get(&format!("lstm.weight_ih_l{layer}{suffix}"))?,
                wh: get(&format!("lstm.weight_hh_l{layer}{suffix}"))?,
                bi: get(&format!("lstm.bias_ih_l{layer}{suffix}"))?,
                bh: get(&format!("lstm.bias_hh_l{layer}{suffix}"))?,
            })
        };
        Ok(Weights {
            input_mean: get("input_mean")?,
            input_scale: get("input_scale")?,
            output_mean: get("output_mean")?,
            output_scale: get("output_scale")?,
            fc1: get("fc1.weight")?,
            fc2: get("fc2.weight")?,
            fc3: get("fc3.weight")?,
            bn: [norm("bn1")?, norm("bn2")?, norm("bn3")?],
            lstm: [
                [lstm(0, "")?, lstm(0, "_reverse")?],
                [lstm(1, "")?, lstm(1, "_reverse")?],
                [lstm(2, "")?, lstm(2, "_reverse")?],
            ],
        })
    }

    pub fn infer(
        &self,
        magnitudes: &[f32],
        cancel: &mut dyn FnMut() -> bool,
    ) -> Result<Vec<f32>, String> {
        let width = self.bins * 2;
        if magnitudes.is_empty() || !magnitudes.len().is_multiple_of(width) {
            return Err("Ungueltiges Spektrum".into());
        }
        let w = self.weights()?;
        let frames = magnitudes.len() / width;
        let h = self.hidden;
        let d = h / 2;
        let input_width = self.input_bins * 2;
        let mut input = vec![0.0f32; frames * input_width];
        for t in 0..frames {
            if cancel() {
                return Err("abgebrochen".into());
            }
            for c in 0..2 {
                for b in 0..self.input_bins {
                    input[t * input_width + c * self.input_bins + b] =
                        (magnitudes[t * width + c * self.bins + b] + w.input_mean[b])
                            * w.input_scale[b];
                }
            }
        }
        let mut encoded = vec![0.0f32; frames * h];
        linear_frames(w.fc1, &input, input_width, &mut encoded, h);
        drop(input);
        for row in encoded.chunks_exact_mut(h) {
            w.bn[0].apply(row);
            for value in row {
                *value = value.tanh();
            }
        }
        let mut sequence = encoded.clone();
        // Eingangsprojektion aller Frames vorab: weight_ih * x_t ist von der Rekursion
        // unabhaengig.
        let mut projection = vec![0.0f32; frames * 4 * d];
        for layer in &w.lstm {
            let mut next = vec![0.0f32; frames * h];
            for (direction, lstm) in layer.iter().enumerate() {
                if cancel() {
                    return Err("abgebrochen".into());
                }
                linear_frames(lstm.wi, &sequence, h, &mut projection, 4 * d);
                let mut cell = vec![0.0f32; d];
                let mut hidden = vec![0.0f32; d];
                let mut gates = vec![0.0f32; 4 * d];
                for step in 0..frames {
                    if cancel() {
                        return Err("abgebrochen".into());
                    }
                    let t = if direction == 0 {
                        step
                    } else {
                        frames - 1 - step
                    };
                    let projected = &projection[t * 4 * d..(t + 1) * 4 * d];
                    for (j, gate) in gates.iter_mut().enumerate() {
                        *gate = projected[j]
                            + dot(&lstm.wh[j * d..(j + 1) * d], &hidden)
                            + lstm.bi[j]
                            + lstm.bh[j];
                    }
                    // PyTorch-Gatereihenfolge i, f, g, o. Eval: kein Dropout.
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
        drop(projection);
        let mut joined = vec![0.0f32; frames * 2 * h];
        for t in 0..frames {
            joined[t * 2 * h..t * 2 * h + h].copy_from_slice(&encoded[t * h..(t + 1) * h]);
            joined[t * 2 * h + h..(t + 1) * 2 * h].copy_from_slice(&sequence[t * h..(t + 1) * h]);
        }
        drop(sequence);
        drop(encoded);
        let mut middle = vec![0.0f32; frames * h];
        linear_frames(w.fc2, &joined, 2 * h, &mut middle, h);
        drop(joined);
        for row in middle.chunks_exact_mut(h) {
            w.bn[1].apply(row);
            for value in row {
                *value = value.max(0.0);
            }
        }
        let mut result = vec![0.0f32; magnitudes.len()];
        linear_frames(w.fc3, &middle, h, &mut result, width);
        for t in 0..frames {
            if cancel() {
                return Err("abgebrochen".into());
            }
            let row = &mut result[t * width..(t + 1) * width];
            w.bn[2].apply(row);
            for (i, value) in row.iter_mut().enumerate() {
                let b = i % self.bins;
                *value = (*value * w.output_scale[b] + w.output_mean[b]).max(0.0)
                    * magnitudes[t * width + i];
            }
        }
        if result.iter().any(|v| !v.is_finite()) {
            return Err("Das Modell liefert ungueltige Werte".into());
        }
        Ok(result)
    }
}

impl super::Estimator for Network {
    fn estimate(
        &self,
        magnitudes: &[f32],
        cancel: &mut dyn FnMut() -> bool,
    ) -> Result<Vec<f32>, String> {
        self.infer(magnitudes, cancel)
    }
}
