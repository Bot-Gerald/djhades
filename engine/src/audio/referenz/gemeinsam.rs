//! Vier Dateien brauchen dieselben Handgriffe: Frames aus Sekunden, beide Seiten einer
//! Abgriffsspur, den Kopf eines Ergebnisses, den Nachweis „ehrlicher Lauf“, ein Setup mit `n`
//! spielenden Kanälen und ein Stück Rechnen mit komplexen Zahlen für die analytische
//! Übertragungsfunktion des Isolators. Sie stehen hier einmal, statt in jeder Datei; `tests.rs`,
//! `clip.rs`, `automation.rs`, `naht.rs`, `export.rs` und `rate.rs` tragen eigene Fassungen.

use std::f64::consts::{PI, SQRT_2};
use std::ops::{Add, Div, Mul, Sub};

use super::abgriff::{Abgriffstelle, Frame};
use super::ergebnis::Ergebnis;
use super::fixtures::Fixture;
use super::messung::{differenz, differenz_mit_versatz, erwartete_stille, schlimmer, seite};
use super::sitzung::{Aufbau, Aufnahme, Blockplan, deck_spielt, kanaele_setzen};
use super::vertrag::{NULL_MAX_FEHLER, NULL_RMS_REST_DBFS};
use crate::commands::AudioBefehl;

// ── Zeit und Abgriffe ───────────────────────────────────────────────────────────────

pub(super) fn frames_aus(rate: u32, sekunden: f64) -> usize {
    (f64::from(rate) * sekunden).round() as usize
}

/// Beide Seiten einer Abgriffsspur.
pub(super) fn beide(spur: &[Frame]) -> (Vec<f32>, Vec<f32>) {
    (seite(spur, 0), seite(spur, 1))
}

pub(super) fn pipeline(aufbau: Aufbau) -> String {
    format!(
        "SUMME-CB-G{}-TRANSPARENT-{}",
        aufbau.geraet_kanaele, aufbau.rate
    )
}

pub(super) fn neuer_fall(test_id: &'static str, fall: &str, aufbau: Aufbau) -> Ergebnis {
    Ergebnis::neu(test_id, fall, &pipeline(aufbau)).bereich("SUMME")
}

/// Der Kopf jedes Ergebnisses: Rate, Gerät, Blockplan, Länge, tatsächliche Blockverteilung.
pub(super) fn kopf(e: &mut Ergebnis, a: &Aufnahme, plan: &Blockplan, kanaele: usize) {
    e.lauf(
        a.aufbau.rate,
        a.aufbau.geraet_kanaele,
        kanaele,
        plan.name(),
        a.frames,
        &a.bloecke,
    );
    for (frame, name) in &a.ereignisse {
        e.ereignis(*frame, name);
    }
}

/// War es ein ehrlicher Lauf des Produktionswegs?
pub(super) fn pruefe_ehrlichen_lauf(e: &mut Ergebnis, a: &Aufnahme) {
    e.pruefe_wahr(
        "rekorder_hat_jeden_frame_und_alle_spuren_sind_gleich_lang",
        a.rekorder.frames() == a.frames && a.rekorder.pruefe_laengen().is_ok(),
        &format!(
            "Rekorder {} Frames, Lauf {} Frames; {:?}",
            a.rekorder.frames(),
            a.frames,
            a.rekorder.pruefe_laengen().err()
        ),
    );
    e.pruefe_gleich(
        "callbacks_gleich_bloecke",
        a.callbacks as f64,
        a.bloecke.len() as f64,
        "",
    );
    e.pruefe_gleich(
        "nicht_endliche_werte_im_geraetepuffer",
        a.nicht_endlich as f64,
        0.0,
        "",
    );
    e.pruefe_gleich(
        "aufnahme_verworfen",
        a.aufnahme_verworfen as f64,
        0.0,
        "Samples",
    );
    let (nl, nr) = beide(a.rekorder.summe(Abgriffstelle::NachMaster));
    let (gl, gr) = a.master();
    e.pruefe_wahr(
        "geraetepuffer_ist_nach_master_bitgleich",
        differenz(&gl, &nl).bitgleich && differenz(&gr, &nr).bitgleich,
        "Gerätekanal 1/2 gegen den Abgriff nach der Ausgangsstufe",
    );
}

/// Der zweite Teil des ehrlichen Laufs: Der Ausgang ist die um die Leitung verzögerte Summe, und die
/// Masterstufe hat nicht geregelt (keine Absenkung, keine Schutzübersteuerung). Das gilt nur, solange
/// nichts zwischen Summe und Ausgang etwas ändern soll (Summenregler, Limiter, Farbmodus).
pub(super) fn pruefe_ausgang_ist_verzoegerte_summe(e: &mut Ergebnis, a: &Aufnahme) {
    let leitung = a.aufbau.leitung();
    e.pruefe_max("limiter_reduktion_max", f64::from(a.reduktion_max), 0.0, "");
    let (vor_l, vor_r) = beide(a.rekorder.summe(Abgriffstelle::VorMaster));
    let (nach_l, nach_r) = beide(a.rekorder.summe(Abgriffstelle::NachMaster));
    // Davor ist es still: Die Leitung ist noch leer.
    let still = schlimmer(
        erwartete_stille(&nach_l, 0..leitung, NULL_RMS_REST_DBFS).dbfs,
        erwartete_stille(&nach_r, 0..leitung, NULL_RMS_REST_DBFS).dbfs,
    );
    e.pruefe_max("vor_der_leitung_stille", still, NULL_RMS_REST_DBFS, "dBFS");
    let dl = differenz_mit_versatz(&nach_l, &vor_l, leitung);
    let dr = differenz_mit_versatz(&nach_r, &vor_r, leitung);
    e.pruefe_max(
        "nach_master_gegen_vor_master_max_fehler",
        schlimmer(dl.max_fehler, dr.max_fehler),
        NULL_MAX_FEHLER,
        "",
    );
    e.protokoll(
        "nach_master_gegen_vor_master_bitgleich",
        f64::from(u8::from(dl.bitgleich && dr.bitgleich)),
        "",
    );
}

/// Setup für `n` Kanäle: Kanalzahl, dann je Kanal laden, Fader auf 0 dB, spielen.
pub(super) fn setup_kanaele(quellen: &[&Fixture]) -> Vec<AudioBefehl> {
    let mut setup = vec![kanaele_setzen(quellen.len())];
    for (i, q) in quellen.iter().enumerate() {
        setup.extend(deck_spielt(i, q));
    }
    setup
}

/// Der größte Schritt zwischen zwei Nachbarframes in `x[von..bis]` — der Klick-Messer
/// („kein Sprung, keine Kante ohne vereinbarte Hülle“).
pub(super) fn groesster_schritt(x: &[f32], von: usize, bis: usize) -> f64 {
    let bis = bis.min(x.len());
    x[von..bis]
        .windows(2)
        .map(|w| (f64::from(w[1]) - f64::from(w[0])).abs())
        .fold(0.0, f64::max)
}

// ── Komplexe Zahlen und die Übertragungsfunktion des Isolators ──────────────────────

/// Eine komplexe Zahl, nur mit dem, was die Übertragungsfunktion braucht. Kein Crate dafür.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Komplex {
    pub(super) re: f64,
    pub(super) im: f64,
}

impl Komplex {
    pub(super) const fn neu(re: f64, im: f64) -> Self {
        Self { re, im }
    }

    pub(super) const EINS: Self = Self::neu(1.0, 0.0);

    pub(super) fn betrag(self) -> f64 {
        self.re.hypot(self.im)
    }

    /// Phase in Grad, −180 bis +180.
    pub(super) fn phase_grad(self) -> f64 {
        self.im.atan2(self.re).to_degrees()
    }

    /// Betrag in dB (Stille ergibt −600, damit der Logarithmus nicht entgleist).
    pub(super) fn db(self) -> f64 {
        20.0 * self.betrag().max(1e-30).log10()
    }
}

impl Add for Komplex {
    type Output = Self;
    fn add(self, o: Self) -> Self {
        Self::neu(self.re + o.re, self.im + o.im)
    }
}

impl Sub for Komplex {
    type Output = Self;
    fn sub(self, o: Self) -> Self {
        Self::neu(self.re - o.re, self.im - o.im)
    }
}

impl Mul for Komplex {
    type Output = Self;
    fn mul(self, o: Self) -> Self {
        Self::neu(
            self.re * o.re - self.im * o.im,
            self.re * o.im + self.im * o.re,
        )
    }
}

impl Mul<f64> for Komplex {
    type Output = Self;
    fn mul(self, k: f64) -> Self {
        Self::neu(self.re * k, self.im * k)
    }
}

impl Div for Komplex {
    type Output = Self;
    fn div(self, o: Self) -> Self {
        let n = o.re * o.re + o.im * o.im;
        Self::neu(
            (self.re * o.re + self.im * o.im) / n,
            (self.im * o.re - self.re * o.im) / n,
        )
    }
}

// Die Weichenstufen. Ein TPT-Zustandsvariablenfilter (Zavalishin/Simper) ist genau die
// Bilinearabbildung seines analogen Vorbilds, mit `g = tan(π·fc/fs)` als Vorverzerrung: Bei der
// Frequenz `f` sieht der analoge Prototyp die normierte Frequenz `w = tan(π·f/fs) / g`.

fn nenner(w: f64) -> Komplex {
    Komplex::neu(1.0 - w * w, SQRT_2 * w)
}

fn tp2(w: f64) -> Komplex {
    Komplex::EINS / nenner(w)
}

fn hp2(w: f64) -> Komplex {
    Komplex::neu(-w * w, 0.0) / nenner(w)
}

fn ap2(w: f64) -> Komplex {
    Komplex::neu(1.0 - w * w, -SQRT_2 * w) / nenner(w)
}

fn quadrat(z: Komplex) -> Komplex {
    z * z
}

/// Die normierte Frequenz der Bilinearabbildung.
fn normiert(rate: f64, fc: f64, hz: f64) -> f64 {
    (PI * hz / rate).tan() / (PI * fc / rate).tan()
}

/// Die analytische Übertragungsfunktion des Drei-Band-Isolators bei `hz`:
/// Linkwitz-Riley vierter Ordnung (zwei Weichenstufen im Quadrat) an zwei Trennstellen, der
/// Allpass der oberen Trennstelle auf dem Bassband, drei Bandfaktoren `g = [tief, mitte, hoch]`.
///
/// ```text
/// H = g_t · AP(f2) · LP4(f1)  +  HP4(f1) · ( g_m · LP4(f2)  +  g_h · HP4(f2) )
/// ```
///
/// Bei neutralen Faktoren ist `LP4 + HP4` ein Allpass zweiter Ordnung, und das Ganze ist
/// `AP(f1) · AP(f2)`: im Betrag flach, in der Phase aber um bis zu 720° gedreht.
pub(super) fn isolator_uebertragung(
    rate: f64,
    tief_hz: f64,
    hoch_hz: f64,
    g: [f64; 3],
    hz: f64,
) -> Komplex {
    let w1 = normiert(rate, tief_hz, hz);
    let w2 = normiert(rate, hoch_hz, hz);
    let tp1 = quadrat(tp2(w1));
    let hp1 = quadrat(hp2(w1));
    let tp_h = quadrat(tp2(w2));
    let hp_h = quadrat(hp2(w2));
    ap2(w2) * tp1 * g[0] + hp1 * (tp_h * g[1] + hp_h * g[2])
}

/// Der neutrale Isolator, direkt als Produkt zweier Allpässe geschrieben — die Probe auf die
/// obige Algebra (`isolator_uebertragung` mit drei Einsen muss dasselbe ergeben).
pub(super) fn neutraler_allpass(rate: f64, tief_hz: f64, hoch_hz: f64, hz: f64) -> Komplex {
    ap2(normiert(rate, tief_hz, hz)) * ap2(normiert(rate, hoch_hz, hz))
}

/// Die Gruppenlaufzeit in Frames bei `hz`, aus der Phase der Übertragungsfunktion
/// (numerische Ableitung über ±`delta_hz`; die Phasendifferenz kommt aus dem Quotienten, damit
/// kein Phasensprung dazwischenfunkt).
pub(super) fn gruppenlaufzeit_frames(
    rate: f64,
    h: impl Fn(f64) -> Komplex,
    hz: f64,
    delta_hz: f64,
) -> f64 {
    let quotient = h(hz + delta_hz) / h(hz - delta_hz);
    let dphi = quotient.im.atan2(quotient.re);
    -dphi / (2.0 * PI * 2.0 * delta_hz) * rate
}

/// Der Frequenzgang einer Impulsantwort: `H[k] = FFT(h)[k] / amplitude` für `k = 0 ..= N/2`. Die
/// Länge muss eine Zweierpotenz sein. Die Antwort beginnt auf Index 0 mit dem Impuls selbst.
pub(super) fn frequenzgang(h: &[f32], amplitude: f64) -> Vec<Komplex> {
    let n = h.len();
    assert!(n.is_power_of_two(), "Fensterlänge keine Zweierpotenz: {n}");
    let mut re: Vec<f64> = h.iter().map(|&x| f64::from(x)).collect();
    let mut im = vec![0.0f64; n];
    crate::analyze::fft::fft(&mut re, &mut im);
    (0..=n / 2)
        .map(|k| Komplex::neu(re[k] / amplitude, im[k] / amplitude))
        .collect()
}

/// Die Frequenz des `k`-ten Bins.
pub(super) fn bin_hz(rate: u32, n: usize, k: usize) -> f64 {
    k as f64 * f64::from(rate) / n as f64
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Die Algebra stimmt: Drei Einsen sind der Allpass-Verbund, in jedem Bin.
    #[test]
    fn die_neutrale_uebertragung_ist_ein_allpass_im_betrag_eins() {
        for hz in [30.0, 100.0, 250.0, 600.0, 1000.0, 2500.0, 8000.0, 15000.0] {
            let h = isolator_uebertragung(48_000.0, 250.0, 2500.0, [1.0; 3], hz);
            let a = neutraler_allpass(48_000.0, 250.0, 2500.0, hz);
            assert!((h - a).betrag() < 1e-12, "bei {hz} Hz: {h:?} gegen {a:?}");
            assert!((h.betrag() - 1.0).abs() < 1e-12, "Betrag bei {hz} Hz");
        }
    }

    #[test]
    fn die_phase_bei_1003_hz_ist_der_befund_aus() {
        let h = neutraler_allpass(48_000.0, 250.0, 2500.0, 1003.0);
        assert!((h.phase_grad() - (-26.4)).abs() < 0.6, "{}", h.phase_grad());
    }

    /// Die Gruppenlaufzeit der Allpässe bei sehr tiefen Frequenzen: `2·√2/ω0` je Stufe — hier
    /// gerechnet statt behauptet. Bei 5 Hz sind die Glieder zweiter Ordnung (`1 + Ω²` im Zähler)
    /// noch unter einem Tausendstel; bei 30 Hz wären es schon 1,4 % und mehr als ein Frame.
    #[test]
    fn die_gruppenlaufzeit_bei_tiefen_frequenzen_ist_die_der_zwei_allpaesse() {
        let rate = 48_000.0;
        let soll_s = 2.0 * SQRT_2 * (1.0 / (2.0 * PI * 250.0) + 1.0 / (2.0 * PI * 2500.0));
        let ist = gruppenlaufzeit_frames(
            rate,
            |hz| neutraler_allpass(rate, 250.0, 2500.0, hz),
            5.0,
            1.0,
        );
        assert!(
            (ist - soll_s * rate).abs() < 0.2,
            "ist {ist:.3} Frames, soll {:.3}",
            soll_s * rate
        );
    }

    /// Die Frequenzgang-Messung findet einen bekannten Gang: ein Impuls ist überall eins, ein um
    /// drei Frames verzögerter hat die Phase `−2π·f·3/fs`.
    #[test]
    fn der_frequenzgang_eines_impulses_ist_eins_und_eine_verzoegerung_dreht_die_phase() {
        let mut h = vec![0.0f32; 1024];
        h[0] = 0.25;
        for z in frequenzgang(&h, 0.25) {
            assert!((z - Komplex::EINS).betrag() < 1e-12);
        }
        let mut h = vec![0.0f32; 1024];
        h[3] = 0.25;
        let g = frequenzgang(&h, 0.25);
        let k = 40;
        let soll = -2.0 * PI * k as f64 * 3.0 / 1024.0;
        let ist = g[k].im.atan2(g[k].re);
        assert!((ist - soll).abs() < 1e-9, "{ist} gegen {soll}");
    }
}
