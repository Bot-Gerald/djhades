//! Eine schnelle Fouriertransformation, Radix-2 nach Cooley-Tukey.
//!
//! Analyse-Pfad. Offline, nie im Callback.
//!
//! Warum selbst geschrieben? Weil es unter hundert Zeilen sind und die
//! Aufnahmeprüfung für Abhängigkeiten damit klar ausgeht.

/// Transformiert in-place. `re` und `im` müssen gleich lang und die Länge muss
/// eine Zweierpotenz sein; andernfalls passiert nichts.
///
/// Vorwärtstransformation ohne Normierung, wie üblich: `ifft(fft(x)) = N·x`.
pub fn fft(re: &mut [f64], im: &mut [f64]) {
    let n = re.len();
    if n != im.len() || n < 2 || !n.is_power_of_two() {
        return;
    }

    // Bit-Umkehr-Permutation. Ohne sie käme das Ergebnis in verdrehter
    // Reihenfolge heraus.
    let mut ziel = 0usize;
    for quelle in 1..n {
        let mut bit = n >> 1;
        while ziel & bit != 0 {
            ziel ^= bit;
            bit >>= 1;
        }
        ziel |= bit;
        if quelle < ziel {
            re.swap(quelle, ziel);
            im.swap(quelle, ziel);
        }
    }

    // Schmetterlinge, Stufe für Stufe: Paare, Vierer, Achter …
    let mut laenge = 2usize;
    while laenge <= n {
        // Der Drehfaktor der Stufe: e^(−2πi/laenge).
        let winkel = -2.0 * std::f64::consts::PI / laenge as f64;
        let (w_re, w_im) = (winkel.cos(), winkel.sin());
        let halb = laenge / 2;

        for block in (0..n).step_by(laenge) {
            // Der Drehfaktor wird je Block durch Multiplikation fortgeschrieben.
            // Über 14 Stufen bleibt der Fehler klein genug; die Prüfung gegen
            // die direkte Transformation belegt das.
            let (mut d_re, mut d_im) = (1.0f64, 0.0f64);
            for k in 0..halb {
                let i = block + k;
                let j = i + halb;

                let t_re = re[j] * d_re - im[j] * d_im;
                let t_im = re[j] * d_im + im[j] * d_re;

                re[j] = re[i] - t_re;
                im[j] = im[i] - t_im;
                re[i] += t_re;
                im[i] += t_im;

                let neu_re = d_re * w_re - d_im * w_im;
                d_im = d_re * w_im + d_im * w_re;
                d_re = neu_re;
            }
        }
        laenge <<= 1;
    }
}

/// Ein Hann-Fenster der Länge `n`: `0,5·(1 − cos(2πk/(n−1)))`.
///
/// Ohne Fenster erzeugt jeder Ton, der nicht genau auf einen Bin fällt, breite
/// Ausläufer über das ganze Spektrum — und das Chroma wäre Matsch.
pub fn hann(n: usize) -> Vec<f64> {
    if n < 2 {
        return vec![1.0; n];
    }
    (0..n)
        .map(|k| 0.5 * (1.0 - (2.0 * std::f64::consts::PI * k as f64 / (n - 1) as f64).cos()))
        .collect()
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Direkte Fouriertransformation. Langsam, aber offensichtlich richtig —
    /// genau deshalb taugt sie als Referenz für die schnelle.
    fn dft(re: &[f64], im: &[f64]) -> (Vec<f64>, Vec<f64>) {
        let n = re.len();
        let mut ar = vec![0.0; n];
        let mut ai = vec![0.0; n];
        for (k, (zr, zi)) in ar.iter_mut().zip(ai.iter_mut()).enumerate() {
            for t in 0..n {
                let w = -2.0 * std::f64::consts::PI * (k * t) as f64 / n as f64;
                let (c, s) = (w.cos(), w.sin());
                *zr += re[t] * c - im[t] * s;
                *zi += re[t] * s + im[t] * c;
            }
        }
        (ar, ai)
    }

    #[test]
    fn stimmt_mit_der_direkten_transformation_ueberein() {
        // Ein deterministisches, aber unregelmässiges Signal — an einem
        // glatten Sinus könnte sich ein Vorzeichenfehler verstecken.
        let n = 256;
        let mut re: Vec<f64> = (0..n)
            .map(|i| ((i * 37 % 101) as f64 / 50.0) - 1.0)
            .collect();
        let mut im = vec![0.0; n];
        let (soll_re, soll_im) = dft(&re, &im);

        fft(&mut re, &mut im);

        for k in 0..n {
            assert!(
                (re[k] - soll_re[k]).abs() < 1e-9,
                "Bin {k} real: {} statt {}",
                re[k],
                soll_re[k]
            );
            assert!((im[k] - soll_im[k]).abs() < 1e-9, "Bin {k} imaginär");
        }
    }

    #[test]
    fn impuls_ergibt_ein_flaches_spektrum() {
        let n = 64;
        let mut re = vec![0.0; n];
        let mut im = vec![0.0; n];
        re[0] = 1.0;
        fft(&mut re, &mut im);
        for k in 0..n {
            assert!((re[k] - 1.0).abs() < 1e-12, "Bin {k}: {}", re[k]);
            assert!(im[k].abs() < 1e-12);
        }
    }

    #[test]
    fn gleichanteil_landet_nur_in_bin_null() {
        let n = 128;
        let mut re = vec![1.0; n];
        let mut im = vec![0.0; n];
        fft(&mut re, &mut im);
        assert!((re[0] - n as f64).abs() < 1e-9, "Bin 0: {}", re[0]);
        for k in 1..n {
            let betrag = re[k].hypot(im[k]);
            assert!(betrag < 1e-9, "Bin {k} hätte still sein müssen: {betrag}");
        }
    }

    #[test]
    fn ein_sinus_trifft_genau_seinen_bin() {
        let n = 1024;
        let bin = 37;
        let mut re: Vec<f64> = (0..n)
            .map(|t| (2.0 * std::f64::consts::PI * bin as f64 * t as f64 / n as f64).sin())
            .collect();
        let mut im = vec![0.0; n];
        fft(&mut re, &mut im);

        let betrag = |k: usize| re[k].hypot(im[k]);
        // Ein reeller Sinus erscheint bei k und bei N−k, je mit N/2.
        assert!(
            (betrag(bin) - n as f64 / 2.0).abs() < 1e-6,
            "{}",
            betrag(bin)
        );
        assert!((betrag(n - bin) - n as f64 / 2.0).abs() < 1e-6);
        for k in 0..n {
            if k != bin && k != n - bin {
                assert!(betrag(k) < 1e-6, "Bin {k} sollte leer sein: {}", betrag(k));
            }
        }
    }

    #[test]
    fn parseval_stimmt() {
        // Energieerhaltung: sum|x|² = (1/N)·sum|X|². Fällt jeder Skalierungs-
        // fehler sofort auf.
        let n = 512;
        let re0: Vec<f64> = (0..n)
            .map(|i| ((i * 17 % 53) as f64 / 26.0) - 1.0)
            .collect();
        let energie_zeit: f64 = re0.iter().map(|x| x * x).sum();

        let mut re = re0.clone();
        let mut im = vec![0.0; n];
        fft(&mut re, &mut im);
        let energie_frequenz: f64 = re
            .iter()
            .zip(im.iter())
            .map(|(a, b)| a * a + b * b)
            .sum::<f64>()
            / n as f64;

        assert!(
            (energie_zeit - energie_frequenz).abs() < 1e-6,
            "{energie_zeit} gegen {energie_frequenz}"
        );
    }

    #[test]
    fn unpassende_laengen_werden_stillschweigend_ignoriert() {
        // Keine Panik im Analyse-Pfad: eine falsche Länge darf den Import
        // nicht abbrechen.
        let mut re = vec![1.0, 2.0, 3.0];
        let mut im = vec![0.0, 0.0, 0.0];
        fft(&mut re, &mut im);
        assert_eq!(re, vec![1.0, 2.0, 3.0], "keine Zweierpotenz: unverändert");

        let mut a = vec![1.0, 2.0];
        let mut b = vec![0.0];
        fft(&mut a, &mut b);
        assert_eq!(a, vec![1.0, 2.0], "ungleiche Längen: unverändert");
    }

    #[test]
    fn hann_beginnt_und_endet_bei_null() {
        let w = hann(64);
        assert!(w[0].abs() < 1e-12);
        assert!(w[63].abs() < 1e-12);
        assert!((w[32] - 1.0).abs() < 0.01, "Mitte: {}", w[32]);
        // Symmetrisch.
        for k in 0..32 {
            assert!((w[k] - w[63 - k]).abs() < 1e-12, "unsymmetrisch bei {k}");
        }
    }
}
