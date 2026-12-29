//! Der Messrunner der Referenzaufnahme.
//!
//! Alles hier liest nur: Nullrest, Spitze, True-Peak, Effektivwert, Spektrum, Verzögerung,
//! erwartete Stille und Ereigniszahl. Eine Verzögerung wird erkannt, nie still
//! wegkorrigiert — [`versatz_erkennen`] sagt, wie groß sie ist; ob sie so sein darf,
//! entscheidet der Aufrufer gegen den bekannten Wert.
//!
//! Gerechnet wird in `f64`; die Dezibel-Umrechnung ist die eine des Projekts
//! (`analyze::lautheit::db_aus_linear`, −120 für Stille), nicht eine zweite.

use std::ops::Range;

use super::abgriff::Frame;
// Die vorhandene eigene FFT des Projekts (`analyze/fft.rs`, Radix-2, f64).
use crate::analyze::fft;
use crate::analyze::lautheit::db_aus_linear;
use crate::audio::truepeak::{TAPS_PRO_PHASE, TruePeak4x, TruePeakWerte};

/// Dezibel aus einem linearen Betrag; Stille ergibt −120.
pub(super) fn dbfs(linear: f64) -> f64 {
    db_aus_linear(linear)
}

/// Verhältnis zweier Beträge in dB (`a` gegen `b`).
pub(super) fn verhaeltnis_db(a: f64, b: f64) -> f64 {
    db_aus_linear(a / b.max(f64::MIN_POSITIVE))
}

/// Größter Betrag. Ein `NaN` im Signal ergibt `NaN` — es verschwindet nicht hinter einem
/// `f64::max`, das die Zahl bevorzugt.
pub(super) fn max_abs(x: &[f32]) -> f64 {
    let mut m = 0.0f64;
    for &s in x {
        let betrag = f64::from(s).abs();
        if betrag.is_nan() {
            return f64::NAN;
        }
        if betrag > m {
            m = betrag;
        }
    }
    m
}

/// Das schlechtere von zwei Maßen (das größere); ein `NaN` gewinnt immer.
pub(super) fn schlimmer(a: f64, b: f64) -> f64 {
    if a.is_nan() || b.is_nan() {
        f64::NAN
    } else {
        a.max(b)
    }
}

/// Effektivwert, in `f64` aufsummiert (eine `f32`-Summe driftet über viele Samples).
pub(super) fn rms(x: &[f32]) -> f64 {
    if x.is_empty() {
        return 0.0;
    }
    (x.iter().map(|&s| f64::from(s) * f64::from(s)).sum::<f64>() / x.len() as f64).sqrt()
}

/// Effektivwert in dBFS.
pub(super) fn rms_dbfs(x: &[f32]) -> f64 {
    dbfs(rms(x))
}

/// Ein `-0,0` wird zu `+0,0`: Beide sind dieselbe Zahl, und ein Bitvergleich soll
/// Unterschiede im Wert finden, nicht im Vorzeichen der Null.
fn norm(x: f32) -> f32 {
    x + 0.0
}

#[derive(Debug, Clone)]
pub(super) struct Differenz {
    pub(super) laenge_ist: usize,
    pub(super) laenge_soll: usize,
    /// Größter Betragsfehler.
    pub(super) max_fehler: f64,
    /// Wo er auftrat (Index im verglichenen Bereich).
    pub(super) max_bei: usize,
    /// Effektivwert des Rests in dBFS.
    pub(super) rms_rest_dbfs: f64,
    /// Jedes Bit gleich (bis auf das Vorzeichen der Null).
    pub(super) bitgleich: bool,
    /// Der erste Index mit ungleichen Bits.
    pub(super) erste_abweichung: Option<usize>,
}

impl Differenz {
    /// Länge gleich und Rest innerhalb von `max_fehler` und `rms_dbfs`.
    pub(super) fn innerhalb(&self, max_fehler: f64, rms_dbfs: f64) -> bool {
        self.laenge_ist == self.laenge_soll
            && (self.bitgleich || (self.max_fehler <= max_fehler && self.rms_rest_dbfs <= rms_dbfs))
    }
}

/// Vergleicht zwei Signale Wert für Wert.
pub(super) fn differenz(ist: &[f32], soll: &[f32]) -> Differenz {
    let n = ist.len().min(soll.len());
    let mut max_fehler = 0.0f64;
    let mut max_bei = 0usize;
    let mut quadrate = 0.0f64;
    let mut erste_abweichung = None;
    for (i, (&a, &b)) in ist[..n].iter().zip(&soll[..n]).enumerate() {
        let fehler = (f64::from(a) - f64::from(b)).abs();
        if fehler > max_fehler || (fehler.is_nan() && !max_fehler.is_nan()) {
            max_fehler = fehler;
            max_bei = i;
        }
        quadrate += fehler * fehler;
        if erste_abweichung.is_none() && norm(a).to_bits() != norm(b).to_bits() {
            erste_abweichung = Some(i);
        }
    }
    let rms_rest = if n == 0 {
        0.0
    } else {
        (quadrate / n as f64).sqrt()
    };
    Differenz {
        laenge_ist: ist.len(),
        laenge_soll: soll.len(),
        max_fehler,
        max_bei,
        rms_rest_dbfs: dbfs(rms_rest),
        bitgleich: erste_abweichung.is_none() && ist.len() == soll.len(),
        erste_abweichung,
    }
}

/// Vergleicht `ist` mit `soll`, das um `versatz` Frames später erscheint: Es gilt
/// `ist[n] == soll[n - versatz]`.
pub(super) fn differenz_mit_versatz(ist: &[f32], soll: &[f32], versatz: usize) -> Differenz {
    let n = soll
        .len()
        .saturating_sub(versatz)
        .min(ist.len().saturating_sub(versatz));
    let mut d = differenz(&ist[versatz..versatz + n], &soll[..n]);
    // Die Längen sind die der ganzen Signale, nicht die des verglichenen Stücks.
    d.laenge_ist = ist.len();
    d.laenge_soll = soll.len();
    d
}

/// Die Summe mehrerer Spuren in dieser Reihenfolge, in `f32`: `0 + s0 + s1 + …` — die
/// Reihenfolge, in der die Mischschleife addiert. Nur dann ist die Referenzsumme bitgleich
/// möglich; eine `f64`-Summe ist die schärfere Frage nach dem Betragsfehler.
pub(super) fn summe_f32(spuren: &[&[f32]]) -> Vec<f32> {
    let n = spuren.iter().map(|s| s.len()).min().unwrap_or(0);
    (0..n)
        .map(|i| {
            let mut s = 0.0f32;
            for spur in spuren {
                s += spur[i];
            }
            s
        })
        .collect()
}

/// Eine Seite aus einer Frameliste (`0` links, `1` rechts).
pub(super) fn seite(frames: &[Frame], kanal: usize) -> Vec<f32> {
    frames.iter().map(|f| f[kanal]).collect()
}

/// Eine Frameliste verschachtelt.
pub(super) fn verschachtelt(frames: &[Frame]) -> Vec<f32> {
    frames.iter().flat_map(|f| *f).collect()
}

/// Ein Kanal aus einem verschachtelten Puffer.
pub(super) fn kanal_aus(puffer: &[f32], kanaele: usize, kanal: usize) -> Vec<f32> {
    puffer
        .iter()
        .skip(kanal)
        .step_by(kanaele)
        .copied()
        .collect()
}

/// Spitze und True-Peak (4-fach überabgetastet, ITU-R BS.1770-5 Annex 2) eines Stereosignals
/// — mit dem vorhandenen Messzweig `audio/truepeak.rs`, nicht mit einem zweiten.
pub(super) fn true_peak(links: &[f32], rechts: &[f32]) -> TruePeakWerte {
    let mut t = TruePeak4x::default();
    for (&l, &r) in links.iter().zip(rechts) {
        t.schritt(l, r);
    }
    // Den FIR-Schwanz leeren, sonst fehlt der letzte Rekonstruktionspunkt.
    t.stille(TAPS_PRO_PHASE);
    t.auslesen()
}

/// Wie [`true_peak`], aber ohne den FIR-Schwanz zu leeren — genau das, was ein laufender
/// Messzweig sieht, der nie ein Ende hat (die Ausgangsstufe der Masterkette, deren Anzeige gegen
/// den Abgriff gehalten wird).
///
/// Der Schwanz ist für eine Datei richtig, denn sie hört auf.
pub(super) fn true_peak_kausal(links: &[f32], rechts: &[f32]) -> TruePeakWerte {
    let mut t = TruePeak4x::default();
    for (&l, &r) in links.iter().zip(rechts) {
        t.schritt(l, r);
    }
    t.auslesen()
}

// ── Spektrum ────────────────────────────────────────────────────────────────────────

/// Das Amplitudenspektrum eines Fensters: Je Bin die Amplitude eines Sinus, der genau
/// dort liegt (Hann-Fenster, auf dessen Fenstersumme normiert).
#[derive(Debug, Clone)]
pub(super) struct Spektrum {
    pub(super) rate: f64,
    /// Fensterlänge (Zweierpotenz).
    pub(super) n: usize,
    /// `n / 2 + 1` Bins, von 0 Hz bis zur Nyquistfrequenz.
    pub(super) amplitude: Vec<f64>,
}

impl Spektrum {
    pub(super) fn bin_hz(&self) -> f64 {
        self.rate / self.n as f64
    }

    /// Der Bin mit der größten Amplitude (ohne Gleichanteil).
    pub(super) fn spitze(&self) -> (usize, f64) {
        self.amplitude
            .iter()
            .enumerate()
            .skip(1)
            .fold((0, 0.0), |a, (k, &x)| if x > a.1 { (k, x) } else { a })
    }

    /// Frequenz des Spitzenbins, mit parabolischer Verfeinerung über die Nachbarn.
    pub(super) fn spitze_hz(&self) -> f64 {
        let (k, _) = self.spitze();
        if k == 0 || k + 1 >= self.amplitude.len() {
            return k as f64 * self.bin_hz();
        }
        let (a, b, c) = (
            self.amplitude[k - 1],
            self.amplitude[k],
            self.amplitude[k + 1],
        );
        let nenner = a - 2.0 * b + c;
        let delta = if nenner.abs() < f64::MIN_POSITIVE {
            0.0
        } else {
            0.5 * (a - c) / nenner
        };
        (k as f64 + delta) * self.bin_hz()
    }

    /// Die größte Amplitude in `±halbbreite` Bins um `hz`.
    pub(super) fn amplitude_bei(&self, hz: f64, halbbreite: usize) -> f64 {
        let mitte = (hz / self.bin_hz()).round() as usize;
        let von = mitte.saturating_sub(halbbreite);
        let bis = (mitte + halbbreite + 1).min(self.amplitude.len());
        self.amplitude[von.min(bis)..bis]
            .iter()
            .fold(0.0, |a, &x| a.max(x))
    }

    /// Der stärkste Fremdton: die größte Amplitude außerhalb der genannten Frequenzen
    /// (je `±halbbreite` Bins, ohne Gleichanteil) und die Frequenz ihres Bins. Alias, Bild,
    /// Oberwelle — was immer am lautesten neben dem Nutzton steht.
    pub(super) fn groesster_fremdton(&self, erlaubt_hz: &[f64], halbbreite: usize) -> (f64, f64) {
        let mut beste = (0.0, 0.0);
        for (k, &x) in self.amplitude.iter().enumerate().skip(1) {
            let nah = erlaubt_hz.iter().any(|&hz| {
                let mitte = (hz / self.bin_hz()).round() as usize;
                k.abs_diff(mitte) <= halbbreite
            });
            if !nah && x > beste.0 {
                beste = (x, k as f64 * self.bin_hz());
            }
        }
        beste
    }

    /// Der Effektivwert aller Bins außerhalb der genannten Frequenzen (je `±halbbreite`
    /// Bins), als Amplitude. Was hier steht, ist weder Nutzton noch dessen Fensterleck:
    /// Rauschen, Verzerrung, Alias, fremde Töne.
    pub(super) fn rest_ausser(&self, erlaubt_hz: &[f64], halbbreite: usize) -> f64 {
        let mut summe = 0.0;
        for (k, &x) in self.amplitude.iter().enumerate().skip(1) {
            let nah = erlaubt_hz.iter().any(|&hz| {
                let mitte = (hz / self.bin_hz()).round() as usize;
                k.abs_diff(mitte) <= halbbreite
            });
            if !nah {
                // Eine Amplitude entspricht einem Sinus mit Effektivwert a/√2.
                summe += x * x / 2.0;
            }
        }
        summe.sqrt()
    }
}

/// Das Spektrum der ersten `n` Samples (`n` eine Zweierpotenz, `x` mindestens so lang).
pub(super) fn spektrum(x: &[f32], rate: f64, n: usize) -> Spektrum {
    assert!(
        n.is_power_of_two() && n >= 4,
        "Fensterlänge keine Zweierpotenz: {n}"
    );
    assert!(
        x.len() >= n,
        "Signal kürzer als das Fenster: {} < {n}",
        x.len()
    );
    let fenster = fft::hann(n);
    let summe_fenster: f64 = fenster.iter().sum();
    let mut re: Vec<f64> = x[..n]
        .iter()
        .zip(&fenster)
        .map(|(&s, w)| f64::from(s) * w)
        .collect();
    let mut im = vec![0.0f64; n];
    fft::fft(&mut re, &mut im);
    // Ein Sinus der Amplitude A ergibt im gefensterten Betragsspektrum A · Σw / 2.
    let amplitude = (0..=n / 2)
        .map(|k| 2.0 * re[k].hypot(im[k]) / summe_fenster)
        .collect();
    Spektrum { rate, n, amplitude }
}

/// Amplitude und Phase eines Sinus bekannter Frequenz, im Sinne der kleinsten Quadrate:
/// `x[n] ≈ A · sin(2π f n / rate + φ)`. Exakt für ein reines Signal beliebiger Länge —
/// anders als ein Fenster-FFT-Bin braucht sie weder ganze Perioden noch verschätzt sie sich
/// um den Scalloping-Verlust.
pub(super) fn sinus_fit(x: &[f32], hz: f64, rate: f64) -> (f64, f64) {
    let w = std::f64::consts::TAU * hz / rate;
    let (mut ss, mut cc, mut sc, mut xs, mut xc) = (0.0, 0.0, 0.0, 0.0, 0.0);
    for (n, &s) in x.iter().enumerate() {
        let (sn, cs) = (w * n as f64).sin_cos();
        let s = f64::from(s);
        ss += sn * sn;
        cc += cs * cs;
        sc += sn * cs;
        xs += s * sn;
        xc += s * cs;
    }
    let det = ss * cc - sc * sc;
    if det.abs() < f64::MIN_POSITIVE {
        return (0.0, 0.0);
    }
    let a = (xs * cc - xc * sc) / det;
    let b = (xc * ss - xs * sc) / det;
    (a.hypot(b), b.atan2(a))
}

// ── Verzögerung ─────────────────────────────────────────────────────────────────────

/// Der erste Index, an dem der Betrag über `schwelle` liegt.
pub(super) fn erster_ausschlag(x: &[f32], schwelle: f32) -> Option<usize> {
    x.iter().position(|s| s.abs() > schwelle)
}

/// Erkennt einen Versatz zwischen `ist` und `soll` durch Kreuzkorrelation — nur zum
/// Erkennen. Liefert `(versatz, normierte Korrelation)`; bei `versatz = d` gilt
/// `ist[n] ≈ soll[n − d]`, `ist` ist also `d` Frames später.
///
/// Verglichen wird, was beide Seiten für jeden Versatz gemeinsam haben; gesucht wird in
/// `−max_versatz ..= max_versatz`.
pub(super) fn versatz_erkennen(
    ist: &[f32],
    soll: &[f32],
    max_versatz: usize,
) -> Option<(isize, f64)> {
    let n = ist.len().min(soll.len());
    if n == 0 {
        return None;
    }
    let mut beste: Option<(isize, f64)> = None;
    for d in -(max_versatz as isize)..=(max_versatz as isize) {
        let mut summe = 0.0f64;
        let (mut e_ist, mut e_soll) = (0.0f64, 0.0f64);
        for (i, &ist_i) in ist[..n].iter().enumerate() {
            let j = i as isize - d;
            if j < 0 || j as usize >= n {
                continue;
            }
            let (a, b) = (f64::from(ist_i), f64::from(soll[j as usize]));
            summe += a * b;
            e_ist += a * a;
            e_soll += b * b;
        }
        let norm = (e_ist * e_soll).sqrt();
        if norm <= 0.0 {
            continue;
        }
        let r = summe / norm;
        if beste.is_none_or(|(_, b)| r > b) {
            beste = Some((d, r));
        }
    }
    beste
}

// ── Stille und Ereignisse ───────────────────────────────────────────────────────────

/// Ergebnis der Prüfung „hier muss Stille sein“.
#[derive(Debug, Clone)]
pub(super) struct Stille {
    pub(super) dbfs: f64,
    pub(super) ok: bool,
}

/// Prüft, dass im `bereich` nichts über `grenze_dbfs` liegt.
pub(super) fn erwartete_stille(x: &[f32], bereich: Range<usize>, grenze_dbfs: f64) -> Stille {
    let m = max_abs(&x[bereich]);
    let pegel = dbfs(m);
    Stille {
        dbfs: pegel,
        ok: pegel <= grenze_dbfs,
    }
}

/// Die Frames, an denen ein Ereignis beginnt. Für Klicks und Kicks.
pub(super) fn ereignisse(x: &[f32], schwelle: f32, totzeit: usize) -> Vec<usize> {
    let mut gefunden = Vec::new();
    let mut ruhig = totzeit;
    for (i, s) in x.iter().enumerate() {
        if s.abs() > schwelle {
            if ruhig >= totzeit {
                gefunden.push(i);
            }
            ruhig = 0;
        } else {
            ruhig = ruhig.saturating_add(1);
        }
    }
    gefunden
}

#[cfg(test)]
mod tests {
    use super::super::fixtures::{Klick, Q01Seiten, q01, q02, q03};
    use super::*;

    #[test]
    fn nullrest_findet_den_kleinsten_unterschied_und_kennt_den_gleichen_fall() {
        let a = [0.0f32, 0.25, -0.5, 0.125];
        let gleich = differenz(&a, &a);
        assert!(gleich.bitgleich);
        assert_eq!(gleich.max_fehler, 0.0);
        assert_eq!(gleich.rms_rest_dbfs, -120.0);
        assert!(gleich.innerhalb(1e-6, -110.0));

        // Ein einziges verändertes Bit im letzten Wert.
        let mut b = a;
        b[3] = f32::from_bits(b[3].to_bits() + 1);
        let d = differenz(&a, &b);
        assert!(!d.bitgleich);
        assert_eq!(d.erste_abweichung, Some(3));
        assert_eq!(d.max_bei, 3);
        assert!(d.max_fehler > 0.0 && d.max_fehler < 1e-6);
        // Das ist kein Bitgleich mehr, liegt aber innerhalb des Vertrags.
        assert!(d.innerhalb(1e-6, -110.0));
        // Ein Fehler von 1e-4 liegt außerhalb — der Melder schlägt an.
        b[3] += 1e-4;
        assert!(!differenz(&a, &b).innerhalb(1e-6, -110.0));
    }

    /// Ein negatives Null ist dieselbe Zahl wie die positive.
    #[test]
    fn minus_null_ist_kein_unterschied() {
        assert!(differenz(&[0.0], &[-0.0]).bitgleich);
    }

    #[test]
    fn eine_andere_laenge_ist_nie_bitgleich() {
        let d = differenz(&[1.0, 2.0, 3.0], &[1.0, 2.0]);
        assert!(!d.bitgleich && !d.innerhalb(1e-6, -110.0));
    }

    #[test]
    fn mit_bekanntem_versatz_wird_gegen_das_verzoegerte_soll_verglichen() {
        let soll: Vec<f32> = (0..100).map(|i| (i as f32 * 0.37).sin()).collect();
        let mut ist = vec![0.0f32; 7];
        ist.extend_from_slice(&soll[..93]);
        assert!(differenz_mit_versatz(&ist, &soll, 7).bitgleich);
        // Ein falscher Versatz wird gefunden.
        assert!(!differenz_mit_versatz(&ist, &soll, 6).innerhalb(1e-6, -110.0));
    }

    #[test]
    fn spitze_rms_und_dbfs() {
        let x = [0.5f32, -0.5, 0.5, -0.5];
        assert_eq!(max_abs(&x), 0.5);
        assert!((rms(&x) - 0.5).abs() < 1e-12);
        assert!((rms_dbfs(&x) + 6.0206).abs() < 1e-3);
        // Ein NaN verschwindet nicht.
        assert!(max_abs(&[0.1, f32::NAN, 0.2]).is_nan());
        assert!(schlimmer(1.0, f64::NAN).is_nan());
        assert_eq!(schlimmer(1.0, 2.0), 2.0);
        assert_eq!(rms(&[]), 0.0);
        assert_eq!(dbfs(0.0), -120.0);
        assert!((verhaeltnis_db(2.0, 1.0) - 6.0206).abs() < 1e-3);
    }

    #[test]
    fn die_summe_addiert_in_der_reihenfolge_der_mischschleife() {
        let a = [1.0f32, 2.0];
        let b = [0.5f32, 0.25];
        let c = [0.125f32, 0.0];
        assert_eq!(summe_f32(&[&a, &b, &c]), vec![1.625, 2.25]);
        assert!(summe_f32(&[]).is_empty());
    }

    #[test]
    fn die_verschachtelung_ist_umkehrbar() {
        let frames: Vec<Frame> = vec![[1.0, -1.0], [2.0, -2.0]];
        let v = verschachtelt(&frames);
        assert_eq!(v, vec![1.0, -1.0, 2.0, -2.0]);
        assert_eq!(kanal_aus(&v, 2, 0), seite(&frames, 0));
        assert_eq!(kanal_aus(&v, 2, 1), seite(&frames, 1));
    }

    /// Der Sinusfit findet Amplitude und Phase exakt — auch über eine Länge ohne ganze
    /// Perioden, und er findet nichts, wo nichts ist.
    #[test]
    fn der_sinusfit_misst_amplitude_und_phase_und_findet_nichts_in_der_stille() {
        let rate = 48_000.0;
        let x: Vec<f32> = (0..12_345)
            .map(|n| (0.25 * (std::f64::consts::TAU * 997.0 * n as f64 / rate + 0.7).sin()) as f32)
            .collect();
        let (a, phi) = sinus_fit(&x, 997.0, rate);
        assert!((a - 0.25).abs() < 1e-6, "{a}");
        assert!((phi - 0.7).abs() < 1e-5, "{phi}");
        let (a_falsch, _) = sinus_fit(&x, 1499.0, rate);
        assert!(a_falsch < 1e-3, "{a_falsch}");
        assert_eq!(sinus_fit(&vec![0.0; 1000], 997.0, rate).0, 0.0);
        assert_eq!(sinus_fit(&[], 997.0, rate), (0.0, 0.0));
    }

    /// Die FFT des Projekts trifft die Sentinel-Frequenzen und ordnet sie ihrer Seite zu.
    #[test]
    fn das_spektrum_ordnet_die_sentinels_ihrer_seite_zu() {
        let rate = 48_000.0;
        let f = q01(48_000, 16_384, Q01Seiten::Beide);
        let l = spektrum(&f.kanal(0), rate, 16_384);
        let r = spektrum(&f.kanal(1), rate, 16_384);
        assert!(
            (l.spitze_hz() - 997.0).abs() < 1.0,
            "links {}",
            l.spitze_hz()
        );
        assert!(
            (r.spitze_hz() - 1499.0).abs() < 1.0,
            "rechts {}",
            r.spitze_hz()
        );
        // Die Amplitude ist die des Sinus (Scalloping bis −1,4 dB: 997 Hz liegt nicht auf
        // einem Bin), und das Material hat sonst nichts.
        let soll = 10f64.powf(-18.0 / 20.0);
        assert!(
            l.spitze().1 > soll * 0.84 && l.spitze().1 < soll * 1.01,
            "{}",
            l.spitze().1
        );
        assert!(
            l.amplitude_bei(1499.0, 3) < 1e-4,
            "links hat nichts bei 1499 Hz"
        );
        // Außerhalb der Hauptkeule und ihrer nächsten Nebenkeulen (±40 Bins ≈ ±117 Hz) liegt
        // nichts mehr als der Rest des Fensterlecks.
        assert!(
            l.rest_ausser(&[997.0], 40) < 1e-5,
            "{}",
            l.rest_ausser(&[997.0], 40)
        );
    }

    /// Kontrolle des Spektrums: Es muss auch einen falschen Inhalt anzeigen.
    #[test]
    fn das_spektrum_zeigt_einen_vertauschten_kanal() {
        let f = q01(48_000, 16_384, Q01Seiten::Beide);
        let vertauscht = spektrum(&f.kanal(1), 48_000.0, 16_384);
        assert!((vertauscht.spitze_hz() - 997.0).abs() > 100.0);
    }

    /// Ein bekannter Versatz wird erkannt — mit Vorzeichen — und ein fehlender auch.
    #[test]
    fn der_versatz_wird_erkannt_nie_korrigiert() {
        let f = q03(48_000, 4_000, 0.4, 3);
        let links = f.kanal(0);
        for d in [0usize, 1, 72, 5] {
            let mut ist = vec![0.0f32; d];
            ist.extend_from_slice(&links[..links.len() - d]);
            let (versatz, r) = versatz_erkennen(&ist, &links, 100).expect("Treffer");
            assert_eq!(versatz, d as isize, "Versatz {d}");
            assert!(r > 0.9, "Korrelation {r}");
        }
        // Eine vorauseilende Kopie ergibt ein negatives Vorzeichen.
        let mut voraus = links[3..].to_vec();
        voraus.extend_from_slice(&[0.0; 3]);
        assert_eq!(versatz_erkennen(&voraus, &links, 10).unwrap().0, -3);
        assert!(versatz_erkennen(&[], &[], 3).is_none());
        // Stille hat keinen Versatz.
        assert!(versatz_erkennen(&[0.0; 50], &[0.0; 50], 3).is_none());
    }

    #[test]
    fn der_erste_ausschlag_steht_dort_wo_er_steht() {
        let mut x = vec![0.0f32; 100];
        x[37] = 0.5;
        assert_eq!(erster_ausschlag(&x, 0.1), Some(37));
        assert_eq!(erster_ausschlag(&x, 0.6), None);
    }

    #[test]
    fn erwartete_stille_kennt_den_guten_und_den_schlechten_fall() {
        let mut x = vec![0.0f32; 1000];
        assert!(erwartete_stille(&x, 0..1000, -110.0).ok);
        x[500] = 1e-5; // −100 dBFS
        let s = erwartete_stille(&x, 0..1000, -110.0);
        assert!(!s.ok && (s.dbfs - -100.0).abs() < 0.01, "{s:?}");
        // Außerhalb des geprüften Bereichs darf etwas stehen.
        assert!(erwartete_stille(&x, 0..400, -110.0).ok);
    }

    /// Klicks werden gezählt und an ihrem Frame gefunden — mit Totzeit, damit ein
    /// Ausschwingen kein zweites Ereignis ergibt.
    #[test]
    fn ereignisse_werden_gezaehlt_und_verortet() {
        let klicks = [
            Klick {
                frame: 100,
                links: 0.5,
                rechts: -0.25,
            },
            Klick {
                frame: 400,
                links: 0.5,
                rechts: -0.25,
            },
            Klick {
                frame: 401,
                links: 0.4,
                rechts: -0.2,
            },
            Klick {
                frame: 900,
                links: 0.5,
                rechts: -0.25,
            },
        ];
        let f = q02(48_000, 1_200, &klicks);
        assert_eq!(ereignisse(&f.kanal(0), 0.1, 50), vec![100, 400, 900]);
        assert_eq!(ereignisse(&f.kanal(1), 0.1, 50), vec![100, 400, 900]);
        assert!(ereignisse(&[0.0; 100], 0.1, 10).is_empty());
    }

    /// True-Peak: Der Messzweig des Projekts, über zwei Seiten, mit der Stelle des Maximums.
    #[test]
    fn true_peak_liest_den_vorhandenen_messzweig() {
        let l = vec![0.0f32, 0.5, -0.8, 0.1, 0.0];
        let r = vec![0.0f32; 5];
        let w = true_peak(&l, &r);
        assert!((w.sample_peak[0] - 0.8).abs() < 1e-6);
        assert!(w.true_peak[0] >= w.sample_peak[0]);
        assert_eq!(w.sample_peak[1], 0.0);
        assert_eq!(w.ungueltige_samples, 0);
    }
}
