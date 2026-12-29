//! Tonhöhe und Notenvorschläge aus Audio — monophon, nach YIN.
//!
//! Analyse-Pfad. Offline, nie im Callback. Alloziert nach Belieben, dekodiert nichts
//! selbst: Der Aufrufer reicht den Puffer herein.
//!
//! ## Was hier entsteht und was es nicht ist
//!
//! Aus einem Monosignal wird eine Liste von Vorschlägen: Einsatz, Dauer, Tonhöhe
//! als MIDI-Zahl, Anschlagstärke und eine gemessene Unsicherheit.

use super::onset::{self, Onset, Slicewahl};
use crate::decode::TrackPuffer;

/// Die Rahmenlänge in Samples — 2048 bei 44,1 und 48 kHz.
///
/// Die Hälfte davon ist das Integrationsfenster `W` des Aufsatzes, die
/// andere Hälfte der Platz für die Verschiebung `τ`. Ein Rahmen von 2048
/// Samples deckt bei 44,1 kHz 46,4 ms ab und trägt damit bei 55 Hz noch zwei
/// volle Perioden.
pub const FENSTER: usize = 2048;

/// Das Integrationsfenster `W` aus Gl. 6 — und zugleich das grösste `τ`.
const W: usize = FENSTER / 2;

/// Der Vorschub zwischen zwei Rahmen: 5,8 ms bei 44,1 kHz.
pub const HOP: usize = 256;

/// Die absolute Schwelle, am oberen Ende des üblichen Bereichs: Sie lässt einen
/// leicht verrauschten Ton noch als stimmhaft durch. Was dabei an Aperiodizität
/// hereinkommt, geht nicht verloren — es steht als Unsicherheit an der Note.
pub const SCHWELLE_VORGABE: f32 = 0.15;

/// Die tiefste gesuchte Tonhöhe: A1. Tiefer als der tiefste Ton eines
/// Basses, und `τ` bleibt mit 802 Samples bei 44,1 kHz unter `W`.
pub const MIN_HZ_VORGABE: f64 = 55.0;

/// Die höchste gesuchte Tonhöhe: gut zwei Oktaven über dem Kammerton.
pub const MAX_HZ_VORGABE: f64 = 2000.0;

/// Kürzer ist keine Note, sondern ein Rutscher.
pub const MINDEST_DAUER_S: f64 = 0.040;

/// Wie breit die Hüllkurve für die Einsatzsuche misst: 4 ms.
const HUELLE_FENSTER_S: f64 = 0.004;

/// In welchen Schritten sie dabei wandert — und damit die Auflösung des
/// gemeldeten Einsatzes: 1 ms.
const HUELLE_HOP_S: f64 = 0.001;

/// Ab welchem Bruchteil des Notenpegels der Ton als begonnen gilt.
///
/// Ein Zehntel sind −20 dB unter dem Pegel der Note. Tiefer anzusetzen hiesse,
/// den Ausklang des Vorgängers mitzunehmen; höher, den Anstieg abzuschneiden.
const EINSATZ_ANTEIL: f64 = 0.1;

/// Über so viel Zeit wird die Anschlagstärke gemessen.
const VELOCITY_FENSTER_S: f64 = 0.020;

/// Der Pegel, der auf Anschlagstärke 1 abgebildet wird.
///
/// −60 dBFS ist dieselbe Untergrenze, mit der die Wellenform ihre Dezibel-Kennlinie
/// zeichnet.
const VELOCITY_DB_MIN: f64 = -60.0;

/// Unter dieser Leistung im Integrationsfenster ist ein Rahmen still.
///
/// Nicht „leise" — still. Ohne diese Schranke teilt die Mittelnormierung
/// null durch null, und aus digitaler Stille käme eine Tonhöhe heraus.
/// −80 dBFS entsprechen bei 16 Bit dem Abstand zur Auflösungsgrenze.
const STILLE_LEISTUNG: f64 = 1.0e-8;

/// Alle so viele Rahmen wird nach dem Abbruch gefragt.
///
/// Weitere Fragen innerhalb eines Rahmens betreffen denselben Auftrag zwischen den
/// FFT- und Summenphasen.
const ABBRUCH_ALLE: usize = 32;

/// Derselbe Auftrag wird auch innerhalb der linearen Rechenphasen gefragt.
/// Eine vollständige FFT mit Fenster Punkten bleibt unteilbar.
fn pruefe_inneren_abbruch(i: usize, abbrechen: &mut dyn FnMut() -> bool) -> Option<()> {
    if i.is_multiple_of(512) && abbrechen() {
        None
    } else {
        Some(())
    }
}

/// Womit die Tonhöhensuche eingestellt wird.
///
/// Vier Zahlen und nicht vierzehn. Fensterlänge und Vorschub sind
/// Verfahren und keine Bedienung — sie stehen als Konstanten oben.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tonhoehenwahl {
    pub schwelle: f32,
    /// Die tiefste gesuchte Tonhöhe in Hertz.
    pub min_hz: f64,
    /// Die höchste gesuchte Tonhöhe in Hertz.
    pub max_hz: f64,
    /// Kürzere Läufe werden verworfen.
    pub mindest_dauer_s: f64,
}

impl Default for Tonhoehenwahl {
    fn default() -> Self {
        Self {
            schwelle: SCHWELLE_VORGABE,
            min_hz: MIN_HZ_VORGABE,
            max_hz: MAX_HZ_VORGABE,
            mindest_dauer_s: MINDEST_DAUER_S,
        }
    }
}

impl Tonhoehenwahl {
    /// Nimmt entgegen, was aus dem Netz kommt, und macht daraus eine
    /// brauchbare Wahl.
    ///
    /// Unsinn wird zur Vorgabe, nicht zum Fehler — dieselbe Richtung wie
    /// bei [`Slicewahl::sauber`]: Ein kaputtes Feld soll den Vorschlag nicht
    /// scheitern lassen.
    #[must_use]
    pub fn sauber(self) -> Self {
        let vorgabe = Self::default();
        let schwelle = if self.schwelle.is_finite() {
            self.schwelle.clamp(0.01, 0.9)
        } else {
            vorgabe.schwelle
        };
        let min = if self.min_hz.is_finite() {
            self.min_hz.clamp(20.0, 1000.0)
        } else {
            vorgabe.min_hz
        };
        let max = if self.max_hz.is_finite() {
            self.max_hz.clamp(min * 2.0, 8000.0)
        } else {
            vorgabe.max_hz
        };
        let dauer = if self.mindest_dauer_s.is_finite() {
            self.mindest_dauer_s.clamp(0.005, 2.0)
        } else {
            vorgabe.mindest_dauer_s
        };
        Self {
            schwelle,
            min_hz: min,
            max_hz: max,
            mindest_dauer_s: dauer,
        }
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Rahmen {
    /// Das erste Sample des Rahmens, gezählt ab Anfang des Ausschnitts.
    ///
    /// Der Anfang und nicht die Mitte. Ein Rahmen deckt 46 ms ab; ihn
    /// auf seine Mitte zu beziehen hiesse, den Einsatz einer Note um 23 ms
    /// nach hinten zu verschieben — und genau dieser Einsatz wird gemessen.
    pub frame: u64,
    /// Die geschätzte Grundfrequenz, oder `0.0` bei stimmlos.
    pub hz: f64,
    /// `d'(τ*)` an der gewählten Senke, 0…1. Klein heisst periodisch.
    pub aperiodizitaet: f64,
    /// Effektivwert des Integrationsfensters, linear.
    pub rms: f32,
}

impl Rahmen {
    /// Ob dieser Rahmen als stimmhaft gilt.
    #[must_use]
    pub fn stimmhaft(&self) -> bool {
        self.hz > 0.0
    }
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Notenvorschlag {
    /// Erstes Frame der Note, ab Anfang des Ausschnitts.
    pub start_frame: u64,
    /// Dauer in Frames.
    pub dauer_frames: u64,
    /// Die Tonhöhe als MIDI-Zahl, 0…127.
    pub midi: u8,
    /// Die Anschlagstärke, 1…127.
    pub velocity: u8,
    /// Gemessen: die mittlere Aperiodizität der Rahmen dieser Note, 0…1.
    ///
    /// Sie ist die Unsicherheit und nicht ihr Gegenteil: Ein Rauschen hat
    /// hohe Aperiodizität und ist unsicher, ein reiner Sinus hat beinahe
    /// keine und ist sicher. Die Sicherheit ist `1 − unsicherheit`.
    pub unsicherheit: f64,
    /// Gemessen: wie weit die gemittelte Frequenz vom Halbton abweicht,
    /// in Cent. Positiv heisst zu hoch.
    pub cent: f64,
    /// Gemessen: der Onset-Detektor sieht innerhalb dieser Note einen Anschlag —
    /// dieselbe Liste, aus der die Slices der Schnittseite entstehen. Ein Ton ohne
    /// belegten Anschlag ist eher ein Ausschnitt aus etwas Längerem als ein eigener
    /// Einsatz.
    pub anschlag_belegt: bool,
    pub dauer_gekappt: bool,
    pub rahmen: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Notenbefund {
    /// Die Vorschläge, aufsteigend nach Einsatz.
    pub noten: Vec<Notenvorschlag>,
    /// Alle Anschläge des Ausschnitts in Frames — der Groove.
    ///
    /// Sie stehen neben den Noten und nicht in ihnen: Eine Trommelspur hat
    /// keine Tonhöhe und trotzdem ein Gefühl, und genau das ist die Liste,
    /// die `projekt/timing.rs` als Groove-Vorlage annimmt.
    pub einsaetze: Vec<u64>,
    pub rahmen: usize,
    pub stimmhaft: usize,
    /// Spitzenbedarf dieses Laufs in Byte — siehe [`arbeitsbedarf_bytes`].
    pub arbeit_bytes: u64,
}

/// Der Spitzenbedarf eines Laufs über `frames` Samples, in Byte.
///
/// Gerechnet und nicht geraten, und beide Seiten lesen dieselbe Formel:
/// [`analysiere`] gibt sie als `arbeit_bytes` zurück, der Test hält sie gegen das
/// Budget (32 MiB bei 60 s). Drei Monokopien, weil der Onset-Detektor zwei davon
/// selbst hält (`onset::berechne` legt eine Monokopie und einen gleich langen
/// Arbeitspuffer an, `slice_vorschlaege` danach eine zweite Monokopie — die erste
/// ist da schon frei); dazu die neun Bandzeilen des Detektors und die Rahmenfolge
/// dieses Moduls.
#[must_use]
pub fn arbeitsbedarf_bytes(frames: usize, rahmen: usize) -> u64 {
    let mono = (frames as u64).saturating_mul(4);
    let baender = (frames.div_ceil(onset::HOP) as u64)
        .saturating_mul(9)
        .saturating_mul(4);
    let folge = (rahmen as u64).saturating_mul(size_of::<Rahmen>() as u64);
    // Die zehn Zahlenreihen des Arbeitsraums, alle in `f64`.
    let raum = (7 * FENSTER + 3 * W + 6) as u64 * 8;
    mono.saturating_mul(3)
        .saturating_add(baender)
        .saturating_add(folge)
        .saturating_add(raum)
}

#[must_use]
pub fn rahmenzahl(frames: usize) -> usize {
    if frames < FENSTER {
        0
    } else {
        (frames - FENSTER) / HOP + 1
    }
}

/// Die Arbeitspuffer eines Laufs.
///
/// Sie liegen in einer eigenen Struktur, damit sie einmal entstehen und
/// nicht je Rahmen: 10336 Rahmen wären sonst hunderttausend Allokationen.
/// Und sie stehen zusammen, weil eine Schätzfunktion mit acht Parametern
/// keine Schnittstelle mehr ist, sondern eine Liste.
struct Arbeitsraum {
    a_re: Vec<f64>,
    a_im: Vec<f64>,
    b_re: Vec<f64>,
    b_im: Vec<f64>,
    c_re: Vec<f64>,
    c_im: Vec<f64>,
    /// Die Differenzfunktion `d(τ)` aus Gl. 6.
    d: Vec<f64>,
    /// Die kumulativ mittelnormierte `d'(τ)` aus Gl. 8.
    dp: Vec<f64>,
    /// Die Kreuzkorrelation `r(τ)`.
    korr: Vec<f64>,
    /// Präfixsumme der Quadrate über den Rahmen.
    leistung: Vec<f64>,
}

impl Arbeitsraum {
    fn neu() -> Self {
        Self {
            a_re: vec![0.0; FENSTER],
            a_im: vec![0.0; FENSTER],
            b_re: vec![0.0; FENSTER],
            b_im: vec![0.0; FENSTER],
            c_re: vec![0.0; FENSTER],
            c_im: vec![0.0; FENSTER],
            d: vec![0.0; W + 2],
            dp: vec![0.0; W + 2],
            korr: vec![0.0; W + 1],
            leistung: vec![0.0; FENSTER + 1],
        }
    }

    /// Die Kreuzkorrelation `r(τ) = Σ_{j=0}^{W−1} x[j]·x[j+τ]` für
    /// `τ = 0 … W`, über FFT.
    ///
    /// `x` ist genau [`FENSTER`] Samples lang. Der vordere Halbteil geht als
    /// `a` hinein (der Rest null), der ganze Rahmen als `b`; gerechnet wird
    /// `conj(A)·B` und davon die reelle Rücktransformation.
    #[cfg(test)]
    fn korrelation(&mut self, x: &[f32]) {
        for (i, wert) in x.iter().enumerate() {
            let v = f64::from(*wert);
            self.b_re[i] = v;
            self.b_im[i] = 0.0;
            self.a_re[i] = if i < W { v } else { 0.0 };
            self.a_im[i] = 0.0;
        }
        super::fft::fft(&mut self.a_re, &mut self.a_im);
        super::fft::fft(&mut self.b_re, &mut self.b_im);
        // conj(A)·B, und die Rücktransformation als `conj(fft(conj(X)))/N`.
        // Gebraucht wird nur der Realteil, also bleibt das abschliessende
        // Konjugieren weg.
        for (((cr, ci), (ar, ai)), (br, bi)) in self
            .c_re
            .iter_mut()
            .zip(self.c_im.iter_mut())
            .zip(self.a_re.iter().zip(self.a_im.iter()))
            .zip(self.b_re.iter().zip(self.b_im.iter()))
        {
            *cr = ar * br + ai * bi;
            *ci = -(ar * bi - ai * br);
        }
        super::fft::fft(&mut self.c_re, &mut self.c_im);
        let n = FENSTER as f64;
        for (tau, wert) in self.korr.iter_mut().enumerate() {
            *wert = self.c_re[tau] / n;
        }
    }
    fn korrelation_mit_abbruch(
        &mut self,
        x: &[f32],
        abbrechen: &mut dyn FnMut() -> bool,
    ) -> Option<()> {
        pruefe_inneren_abbruch(0, abbrechen)?;
        for (i, wert) in x.iter().enumerate() {
            pruefe_inneren_abbruch(i, abbrechen)?;
            let v = f64::from(*wert);
            self.b_re[i] = v;
            self.b_im[i] = 0.0;
            self.a_re[i] = if i < W { v } else { 0.0 };
            self.a_im[i] = 0.0;
        }
        pruefe_inneren_abbruch(0, abbrechen)?;
        super::fft::fft(&mut self.a_re, &mut self.a_im);
        pruefe_inneren_abbruch(0, abbrechen)?;
        super::fft::fft(&mut self.b_re, &mut self.b_im);
        pruefe_inneren_abbruch(0, abbrechen)?;
        // conj(A)·B, und die Rücktransformation als `conj(fft(conj(X)))/N`.
        // Gebraucht wird nur der Realteil, also bleibt das abschliessende
        // Konjugieren weg.
        for (i, (((cr, ci), (ar, ai)), (br, bi))) in self
            .c_re
            .iter_mut()
            .zip(self.c_im.iter_mut())
            .zip(self.a_re.iter().zip(self.a_im.iter()))
            .zip(self.b_re.iter().zip(self.b_im.iter()))
            .enumerate()
        {
            pruefe_inneren_abbruch(i, abbrechen)?;
            *cr = ar * br + ai * bi;
            *ci = -(ar * bi - ai * br);
        }
        pruefe_inneren_abbruch(0, abbrechen)?;
        super::fft::fft(&mut self.c_re, &mut self.c_im);
        pruefe_inneren_abbruch(0, abbrechen)?;
        let n = FENSTER as f64;
        for (tau, wert) in self.korr.iter_mut().enumerate() {
            pruefe_inneren_abbruch(tau, abbrechen)?;
            *wert = self.c_re[tau] / n;
        }
        Some(())
    }
}

/// Die kleinste und grösste Verschiebung, die zu dieser Wahl gehört.
fn tau_bereich(rate: u32, wahl: Tonhoehenwahl) -> Option<(usize, usize)> {
    if rate == 0 {
        return None;
    }
    let fs = f64::from(rate);
    let min = (fs / wahl.max_hz).floor().max(2.0) as usize;
    let max = ((fs / wahl.min_hz).ceil() as usize).min(W);
    if min + 2 >= max {
        None
    } else {
        Some((min, max))
    }
}

/// YIN über einen Rahmen. Gibt `(hz, aperiodizität, rms)`.
///
/// `hz` ist `0.0`, wenn der Rahmen still ist oder keine Senke unter der Schwelle
/// liegt.
#[cfg(test)]
fn rahmen_schaetzen(
    x: &[f32],
    rate: u32,
    wahl: Tonhoehenwahl,
    raum: &mut Arbeitsraum,
) -> (f64, f64, f32) {
    let Some((tau_min, tau_max)) = tau_bereich(rate, wahl) else {
        return (0.0, 1.0, 0.0);
    };

    // Präfixsumme der Quadrate: `ps[k] = Σ_{j<k} x[j]²`.
    let mut ps = 0.0f64;
    for (i, wert) in x.iter().enumerate() {
        raum.leistung[i] = ps;
        ps += f64::from(*wert) * f64::from(*wert);
    }
    raum.leistung[FENSTER] = ps;
    let p0 = raum.leistung[W];
    let rms = (p0 / W as f64).sqrt() as f32;
    if p0 <= STILLE_LEISTUNG {
        return (0.0, 1.0, rms);
    }

    raum.korrelation(x);

    raum.d[0] = 0.0;
    for tau in 1..=tau_max {
        let p_tau = raum.leistung[tau + W] - raum.leistung[tau];
        raum.d[tau] = (p0 + p_tau - 2.0 * raum.korr[tau]).max(0.0);
    }

    raum.dp[0] = 1.0;
    let mut summe = 0.0f64;
    for tau in 1..=tau_max {
        summe += raum.d[tau];
        raum.dp[tau] = if summe > 0.0 {
            raum.d[tau] * tau as f64 / summe
        } else {
            1.0
        };
    }
    let dp = &raum.dp;

    let schwelle = f64::from(wahl.schwelle);
    let mut gewaehlt: Option<usize> = None;
    let mut tau = tau_min;
    while tau <= tau_max {
        if dp[tau] < schwelle {
            while tau < tau_max && dp[tau + 1] < dp[tau] {
                tau += 1;
            }
            gewaehlt = Some(tau);
            break;
        }
        tau += 1;
    }

    let Some(tau) = gewaehlt else {
        // Keine Senke unter der Schwelle: stimmlos.
        let mut kleinste = 1.0f64;
        for wert in dp.iter().take(tau_max + 1).skip(tau_min) {
            if *wert < kleinste {
                kleinste = *wert;
            }
        }
        return (0.0, kleinste.clamp(0.0, 1.0), rms);
    };

    let genau = if tau > 0 && tau < tau_max {
        let links = dp[tau - 1];
        let mitte = dp[tau];
        let rechts = dp[tau + 1];
        let nenner = links - 2.0 * mitte + rechts;
        if nenner.abs() > f64::EPSILON {
            tau as f64 + 0.5 * (links - rechts) / nenner
        } else {
            tau as f64
        }
    } else {
        tau as f64
    };

    if genau <= 0.0 {
        return (0.0, dp[tau].clamp(0.0, 1.0), rms);
    }
    (f64::from(rate) / genau, dp[tau].clamp(0.0, 1.0), rms)
}

fn rahmen_schaetzen_mit_abbruch(
    x: &[f32],
    rate: u32,
    wahl: Tonhoehenwahl,
    raum: &mut Arbeitsraum,
    abbrechen: &mut dyn FnMut() -> bool,
) -> Option<(f64, f64, f32)> {
    pruefe_inneren_abbruch(0, abbrechen)?;
    let Some((tau_min, tau_max)) = tau_bereich(rate, wahl) else {
        return Some((0.0, 1.0, 0.0));
    };

    // Präfixsumme der Quadrate: `ps[k] = Σ_{j<k} x[j]²`.
    let mut ps = 0.0f64;
    for (i, wert) in x.iter().enumerate() {
        pruefe_inneren_abbruch(i, abbrechen)?;
        raum.leistung[i] = ps;
        ps += f64::from(*wert) * f64::from(*wert);
    }
    raum.leistung[FENSTER] = ps;
    let p0 = raum.leistung[W];
    let rms = (p0 / W as f64).sqrt() as f32;
    if p0 <= STILLE_LEISTUNG {
        return Some((0.0, 1.0, rms));
    }

    raum.korrelation_mit_abbruch(x, abbrechen)?;

    raum.d[0] = 0.0;
    pruefe_inneren_abbruch(0, abbrechen)?;
    for tau in 1..=tau_max {
        pruefe_inneren_abbruch(tau, abbrechen)?;
        let p_tau = raum.leistung[tau + W] - raum.leistung[tau];
        raum.d[tau] = (p0 + p_tau - 2.0 * raum.korr[tau]).max(0.0);
    }

    raum.dp[0] = 1.0;
    let mut summe = 0.0f64;
    pruefe_inneren_abbruch(0, abbrechen)?;
    for tau in 1..=tau_max {
        pruefe_inneren_abbruch(tau, abbrechen)?;
        summe += raum.d[tau];
        raum.dp[tau] = if summe > 0.0 {
            raum.d[tau] * tau as f64 / summe
        } else {
            1.0
        };
    }
    let dp = &raum.dp;

    let schwelle = f64::from(wahl.schwelle);
    let mut gewaehlt: Option<usize> = None;
    let mut tau = tau_min;
    pruefe_inneren_abbruch(0, abbrechen)?;
    while tau <= tau_max {
        pruefe_inneren_abbruch(tau, abbrechen)?;
        if dp[tau] < schwelle {
            while tau < tau_max && dp[tau + 1] < dp[tau] {
                pruefe_inneren_abbruch(tau, abbrechen)?;
                tau += 1;
            }
            gewaehlt = Some(tau);
            break;
        }
        tau += 1;
    }

    let Some(tau) = gewaehlt else {
        // Keine Senke unter der Schwelle: stimmlos.
        let mut kleinste = 1.0f64;
        for (i, wert) in dp.iter().take(tau_max + 1).skip(tau_min).enumerate() {
            pruefe_inneren_abbruch(i, abbrechen)?;
            if *wert < kleinste {
                kleinste = *wert;
            }
        }
        return Some((0.0, kleinste.clamp(0.0, 1.0), rms));
    };

    let genau = if tau > 0 && tau < tau_max {
        let links = dp[tau - 1];
        let mitte = dp[tau];
        let rechts = dp[tau + 1];
        let nenner = links - 2.0 * mitte + rechts;
        if nenner.abs() > f64::EPSILON {
            tau as f64 + 0.5 * (links - rechts) / nenner
        } else {
            tau as f64
        }
    } else {
        tau as f64
    };

    if genau <= 0.0 {
        return Some((0.0, dp[tau].clamp(0.0, 1.0), rms));
    }
    Some((f64::from(rate) / genau, dp[tau].clamp(0.0, 1.0), rms))
}

/// Die Rahmenfolge eines Monosignals. `None` heisst: abgebrochen.
///
/// Reine Rechnung über einer Zahlenreihe — kein Puffer, kein Decoder, keine Datei.
pub fn rahmen_folge(
    mono: &[f32],
    rate: u32,
    wahl: Tonhoehenwahl,
    abbrechen: &mut dyn FnMut() -> bool,
) -> Option<Vec<Rahmen>> {
    let wahl = wahl.sauber();
    let anzahl = rahmenzahl(mono.len());
    if anzahl == 0 || tau_bereich(rate, wahl).is_none() {
        return Some(Vec::new());
    }
    let mut raum = Arbeitsraum::neu();
    let mut heraus = Vec::with_capacity(anzahl);
    for i in 0..anzahl {
        if i % ABBRUCH_ALLE == 0 && abbrechen() {
            return None;
        }
        let von = i * HOP;
        let (hz, aperiodizitaet, rms) = rahmen_schaetzen_mit_abbruch(
            &mono[von..von + FENSTER],
            rate,
            wahl,
            &mut raum,
            abbrechen,
        )?;
        heraus.push(Rahmen {
            frame: von as u64,
            hz,
            aperiodizitaet,
            rms,
        });
    }
    Some(heraus)
}

#[cfg(test)]
fn rahmen_folge_vor_innerem_abbruch(
    mono: &[f32],
    rate: u32,
    wahl: Tonhoehenwahl,
    abbrechen: &mut dyn FnMut() -> bool,
) -> Option<Vec<Rahmen>> {
    let wahl = wahl.sauber();
    let anzahl = rahmenzahl(mono.len());
    if anzahl == 0 || tau_bereich(rate, wahl).is_none() {
        return Some(Vec::new());
    }
    let mut raum = Arbeitsraum::neu();
    let mut heraus = Vec::with_capacity(anzahl);
    for i in 0..anzahl {
        if i % ABBRUCH_ALLE == 0 && abbrechen() {
            return None;
        }
        let von = i * HOP;
        let (hz, aperiodizitaet, rms) =
            rahmen_schaetzen(&mono[von..von + FENSTER], rate, wahl, &mut raum);
        heraus.push(Rahmen {
            frame: von as u64,
            hz,
            aperiodizitaet,
            rms,
        });
    }
    Some(heraus)
}

/// Die MIDI-Zahl einer Frequenz, gebrochen. `69` ist der Kammerton.
#[must_use]
pub fn midi_aus_hz(hz: f64) -> f64 {
    if hz <= 0.0 {
        return 0.0;
    }
    69.0 + 12.0 * (hz / 440.0).log2()
}

/// Der Effektivwert über ein Fenster ab `von`.
#[cfg(test)]
fn rms_ab(mono: &[f32], von: usize, laenge: usize) -> f64 {
    let bis = (von + laenge).min(mono.len());
    if bis <= von {
        return 0.0;
    }
    let mut summe = 0.0f64;
    for wert in &mono[von..bis] {
        summe += f64::from(*wert) * f64::from(*wert);
    }
    (summe / (bis - von) as f64).sqrt()
}

fn rms_ab_mit_abbruch(
    mono: &[f32],
    von: usize,
    laenge: usize,
    abbrechen: &mut dyn FnMut() -> bool,
) -> Option<f64> {
    pruefe_inneren_abbruch(0, abbrechen)?;
    let bis = (von + laenge).min(mono.len());
    if bis <= von {
        return Some(0.0);
    }
    let mut summe = 0.0f64;
    for (i, wert) in mono[von..bis].iter().enumerate() {
        pruefe_inneren_abbruch(i, abbrechen)?;
        summe += f64::from(*wert) * f64::from(*wert);
    }
    Some((summe / (bis - von) as f64).sqrt())
}

/// Die Anschlagstärke aus einem Effektivwert — 1…127 über eine Dezibel-Kennlinie.
///
/// `0` kommt nicht vor: Eine Note mit Anschlagstärke 0 ist im MIDI-Sinn ein
/// Loslassen, und die Piano-Roll klemmt aus demselben Grund auf 1.
#[must_use]
pub fn velocity_aus_rms(rms: f64) -> u8 {
    if !rms.is_finite() || rms <= 0.0 {
        return 1;
    }
    let db = 20.0 * rms.log10();
    let anteil = ((db - VELOCITY_DB_MIN) / -VELOCITY_DB_MIN).clamp(0.0, 1.0);
    ((anteil * 127.0).round() as i64).clamp(1, 127) as u8
}

/// Ein Lauf zusammenhängender Rahmen gleicher Halbtonklasse.
struct Lauf {
    von: usize,
    bis: usize,
    midi: i64,
}

/// Teilt die Rahmenfolge in Läufe.
#[cfg(test)]
fn laeufe(rahmen: &[Rahmen]) -> Vec<Lauf> {
    let mut heraus: Vec<Lauf> = Vec::new();
    for (i, r) in rahmen.iter().enumerate() {
        if !r.stimmhaft() {
            continue;
        }
        let midi = midi_aus_hz(r.hz).round() as i64;
        if !(0..=127).contains(&midi) {
            continue;
        }
        match heraus.last_mut() {
            Some(letzter) if letzter.midi == midi && letzter.bis + 1 == i => {
                letzter.bis = i;
            }
            _ => heraus.push(Lauf {
                von: i,
                bis: i,
                midi,
            }),
        }
    }
    heraus
}

fn laeufe_mit_abbruch(rahmen: &[Rahmen], abbrechen: &mut dyn FnMut() -> bool) -> Option<Vec<Lauf>> {
    pruefe_inneren_abbruch(0, abbrechen)?;
    let mut heraus: Vec<Lauf> = Vec::new();
    for (i, r) in rahmen.iter().enumerate() {
        pruefe_inneren_abbruch(i, abbrechen)?;
        if !r.stimmhaft() {
            continue;
        }
        let midi = midi_aus_hz(r.hz).round() as i64;
        if !(0..=127).contains(&midi) {
            continue;
        }
        match heraus.last_mut() {
            Some(letzter) if letzter.midi == midi && letzter.bis + 1 == i => {
                letzter.bis = i;
            }
            _ => heraus.push(Lauf {
                von: i,
                bis: i,
                midi,
            }),
        }
    }
    Some(heraus)
}

/// Ob der Onset-Detektor innerhalb dieser Note einen Anschlag sieht.
#[cfg(test)]
fn anschlag_belegt(onsets: &[Onset], von: u64, bis: u64) -> bool {
    onsets.iter().any(|o| o.frame >= von && o.frame < bis)
}

fn anschlag_belegt_mit_abbruch(
    onsets: &[Onset],
    von: u64,
    bis: u64,
    abbrechen: &mut dyn FnMut() -> bool,
) -> Option<bool> {
    pruefe_inneren_abbruch(0, abbrechen)?;
    for (i, o) in onsets.iter().enumerate() {
        pruefe_inneren_abbruch(i, abbrechen)?;
        if o.frame >= von && o.frame < bis {
            return Some(true);
        }
    }
    Some(false)
}

/// Schärft den Einsatz einer Note im Signal nach.
///
/// ## Warum nicht mit `attacke_suchen` aus dem Onset-Detektor
///
/// Weil der für Anschläge gebaut ist und nicht für stehende Töne: Er sucht das
/// Betragsmaximum eines Fensters und läuft von dort zurück, solange `|x| > 5 % der
/// Spitze`.
///
/// Bei einer Trommel endet dieser Rücklauf am Fuss der Attacke; bei einem gehaltenen
/// Sinus endet er am nächsten Nulldurchgang vor irgendeiner Spitze — und der liegt
/// mitten im Ton.
#[cfg(test)]
fn einsatz_im_signal(mono: &[f32], roh: usize, rate: u32) -> usize {
    if rate == 0 || mono.is_empty() {
        return roh;
    }
    let fs = f64::from(rate);
    let breite = ((HUELLE_FENSTER_S * fs).round() as usize).max(4);
    let schritt = ((HUELLE_HOP_S * fs).round() as usize).max(1);
    let von = roh.saturating_sub(FENSTER);
    let bis = (roh + FENSTER).min(mono.len().saturating_sub(breite));
    if bis <= von {
        return roh;
    }

    // Erst der Bezugspegel: der lauteste Punkt ab dem Rasterwert.
    //
    // Ab dem Rasterwert und nicht ab dem Suchanfang: Davor liegt der Vorgänger.
    let mut bezug = 0.0f64;
    let mut bei_bezug = roh.clamp(von, bis);
    let mut p = bei_bezug;
    while p <= bis {
        let wert = rms_ab(mono, p, breite);
        if wert > bezug {
            bezug = wert;
            bei_bezug = p;
        }
        p += schritt;
    }
    if bezug <= 0.0 {
        return roh;
    }

    let schwelle = EINSATZ_ANTEIL * bezug;
    let mut letzte_stille: Option<usize> = None;
    let mut q = von;
    while q <= bei_bezug {
        if rms_ab(mono, q, breite) < schwelle {
            letzte_stille = Some(q);
        }
        q += schritt;
    }
    match letzte_stille {
        Some(q) => (q + schritt).min(bei_bezug),
        None => roh,
    }
}

fn einsatz_im_signal_mit_abbruch(
    mono: &[f32],
    roh: usize,
    rate: u32,
    abbrechen: &mut dyn FnMut() -> bool,
) -> Option<usize> {
    pruefe_inneren_abbruch(0, abbrechen)?;
    if rate == 0 || mono.is_empty() {
        return Some(roh);
    }
    let fs = f64::from(rate);
    let breite = ((HUELLE_FENSTER_S * fs).round() as usize).max(4);
    let schritt = ((HUELLE_HOP_S * fs).round() as usize).max(1);
    let von = roh.saturating_sub(FENSTER);
    let bis = (roh + FENSTER).min(mono.len().saturating_sub(breite));
    if bis <= von {
        return Some(roh);
    }

    // Erst der Bezugspegel: der lauteste Punkt ab dem Rasterwert.
    //
    // Ab dem Rasterwert und nicht ab dem Suchanfang: Davor liegt der Vorgänger.
    let mut bezug = 0.0f64;
    let mut bei_bezug = roh.clamp(von, bis);
    let mut p = bei_bezug;
    while p <= bis {
        let wert = rms_ab_mit_abbruch(mono, p, breite, abbrechen)?;
        if wert > bezug {
            bezug = wert;
            bei_bezug = p;
        }
        p += schritt;
    }
    if bezug <= 0.0 {
        return Some(roh);
    }

    let schwelle = EINSATZ_ANTEIL * bezug;
    let mut letzte_stille: Option<usize> = None;
    let mut q = von;
    while q <= bei_bezug {
        if rms_ab_mit_abbruch(mono, q, breite, abbrechen)? < schwelle {
            letzte_stille = Some(q);
        }
        q += schritt;
    }
    Some(match letzte_stille {
        Some(q) => (q + schritt).min(bei_bezug),
        None => roh,
    })
}

/// Macht aus Läufen Noten — mit Einsatzverfeinerung, Velocity und Unsicherheit.
///
/// `mono` und `onsets` beziehen sich auf denselben Ausschnitt wie `rahmen`.
#[cfg(test)]
fn noten_aus_rahmen_vor_innerem_abbruch(
    rahmen: &[Rahmen],
    mono: &[f32],
    rate: u32,
    wahl: Tonhoehenwahl,
    onsets: &[Onset],
) -> Vec<Notenvorschlag> {
    let wahl = wahl.sauber();
    if rate == 0 {
        return Vec::new();
    }
    let fs = f64::from(rate);
    let mindest = (wahl.mindest_dauer_s * fs).round() as u64;
    let velocity_fenster = (VELOCITY_FENSTER_S * fs).round() as usize;

    let alle = laeufe(rahmen);
    let mut roh: Vec<Notenvorschlag> = Vec::with_capacity(alle.len());
    for lauf in &alle {
        let erster = rahmen[lauf.von];
        let letzter = rahmen[lauf.bis];
        // Das Ende ist der Anfang des letzten Rahmens plus seine Länge. Ein Rahmen
        // sagt etwas über die 46 ms, die er abdeckt.
        let ende = letzter.frame + FENSTER as u64;
        let start_roh = erster.frame as usize;
        let start = einsatz_im_signal(mono, start_roh, rate) as u64;
        if ende <= start {
            continue;
        }
        let belegt = anschlag_belegt(onsets, start, ende);

        let teil = &rahmen[lauf.von..=lauf.bis];
        let zahl = teil.len() as f64;
        let unsicherheit =
            (teil.iter().map(|r| r.aperiodizitaet).sum::<f64>() / zahl).clamp(0.0, 1.0);
        let mittel_midi = teil.iter().map(|r| midi_aus_hz(r.hz)).sum::<f64>() / zahl;
        let cent = (mittel_midi - lauf.midi as f64) * 100.0;
        let velocity = velocity_aus_rms(rms_ab(mono, start as usize, velocity_fenster));

        roh.push(Notenvorschlag {
            start_frame: start,
            dauer_frames: ende - start,
            midi: lauf.midi as u8,
            velocity,
            unsicherheit,
            cent,
            anschlag_belegt: belegt,
            dauer_gekappt: false,
            rahmen: teil.len() as u32,
        });
    }

    // Erst kappen, dann die Kurzen wegwerfen. Andersherum verlängerte
    // eine verworfene Note ihren Vorgänger bis in die übernächste hinein.
    roh.sort_by_key(|n| n.start_frame);
    for i in 0..roh.len().saturating_sub(1) {
        let naechster = roh[i + 1].start_frame;
        let n = &mut roh[i];
        if n.start_frame + n.dauer_frames > naechster && naechster > n.start_frame {
            n.dauer_frames = naechster - n.start_frame;
            n.dauer_gekappt = true;
        }
    }
    roh.retain(|n| n.dauer_frames >= mindest);
    roh
}

/// Hülle ohne Abbruch, nur für die Tests des Kerns.
#[cfg(test)]
pub fn noten_aus_rahmen(
    rahmen: &[Rahmen],
    mono: &[f32],
    rate: u32,
    wahl: Tonhoehenwahl,
    onsets: &[Onset],
) -> Vec<Notenvorschlag> {
    // Die konstante Closure kann niemals None erzeugen.
    noten_aus_rahmen_mit_abbruch(rahmen, mono, rate, wahl, onsets, &mut || false)
        .unwrap_or_default()
}

fn noten_aus_rahmen_mit_abbruch(
    rahmen: &[Rahmen],
    mono: &[f32],
    rate: u32,
    wahl: Tonhoehenwahl,
    onsets: &[Onset],
    abbrechen: &mut dyn FnMut() -> bool,
) -> Option<Vec<Notenvorschlag>> {
    pruefe_inneren_abbruch(0, abbrechen)?;
    let wahl = wahl.sauber();
    if rate == 0 {
        return Some(Vec::new());
    }
    let fs = f64::from(rate);
    let mindest = (wahl.mindest_dauer_s * fs).round() as u64;
    let velocity_fenster = (VELOCITY_FENSTER_S * fs).round() as usize;

    let alle = laeufe_mit_abbruch(rahmen, abbrechen)?;
    let mut roh: Vec<Notenvorschlag> = Vec::with_capacity(alle.len());
    for (i, lauf) in alle.iter().enumerate() {
        pruefe_inneren_abbruch(i, abbrechen)?;
        let erster = rahmen[lauf.von];
        let letzter = rahmen[lauf.bis];
        // Das Ende ist der Anfang des letzten Rahmens plus seine Länge. Ein Rahmen
        // sagt etwas über die 46 ms, die er abdeckt.
        let ende = letzter.frame + FENSTER as u64;
        let start_roh = erster.frame as usize;
        let start = einsatz_im_signal_mit_abbruch(mono, start_roh, rate, abbrechen)? as u64;
        if ende <= start {
            continue;
        }
        let belegt = anschlag_belegt_mit_abbruch(onsets, start, ende, abbrechen)?;

        let teil = &rahmen[lauf.von..=lauf.bis];
        let zahl = teil.len() as f64;
        let unsicherheit = (teil
            .iter()
            .enumerate()
            .map(|(i, r)| {
                pruefe_inneren_abbruch(i, abbrechen)?;
                Some(r.aperiodizitaet)
            })
            .sum::<Option<f64>>()?
            / zahl)
            .clamp(0.0, 1.0);
        let mittel_midi = teil
            .iter()
            .enumerate()
            .map(|(i, r)| {
                pruefe_inneren_abbruch(i, abbrechen)?;
                Some(midi_aus_hz(r.hz))
            })
            .sum::<Option<f64>>()?
            / zahl;
        let cent = (mittel_midi - lauf.midi as f64) * 100.0;
        let velocity = velocity_aus_rms(rms_ab_mit_abbruch(
            mono,
            start as usize,
            velocity_fenster,
            abbrechen,
        )?);

        roh.push(Notenvorschlag {
            start_frame: start,
            dauer_frames: ende - start,
            midi: lauf.midi as u8,
            velocity,
            unsicherheit,
            cent,
            anschlag_belegt: belegt,
            dauer_gekappt: false,
            rahmen: teil.len() as u32,
        });
    }

    // Erst kappen, dann die Kurzen wegwerfen. Andersherum verlängerte eine
    // verworfene Note ihren Vorgänger bis in die übernächste hinein.
    pruefe_inneren_abbruch(0, abbrechen)?;
    roh.sort_by_key(|n| n.start_frame);
    pruefe_inneren_abbruch(0, abbrechen)?;
    for i in 0..roh.len().saturating_sub(1) {
        pruefe_inneren_abbruch(i, abbrechen)?;
        let naechster = roh[i + 1].start_frame;
        let n = &mut roh[i];
        if n.start_frame + n.dauer_frames > naechster && naechster > n.start_frame {
            n.dauer_frames = naechster - n.start_frame;
            n.dauer_gekappt = true;
        }
    }
    // Gleiche stabile Auswahl wie retain; der nächste Quellplatz bleibt unberührt.
    let mut behalten = 0;
    for i in 0..roh.len() {
        pruefe_inneren_abbruch(i, abbrechen)?;
        if roh[i].dauer_frames >= mindest {
            roh[behalten] = roh[i];
            behalten += 1;
        }
    }
    roh.truncate(behalten);
    Some(roh)
}

/// Der ganze Weg über einen Monoausschnitt: Onsets, Rahmen, Noten.
///
/// `None` heisst: abgebrochen. Der Puffer muss einkanalig sein — zwei Kanäle
/// wären eine zweite Monomischung neben der, die der Aufrufer schon gemacht
/// hat, und damit eine dritte Kopie im Speicher.
pub fn analysiere(
    puffer: &TrackPuffer,
    wahl: Tonhoehenwahl,
    abbrechen: &mut dyn FnMut() -> bool,
) -> Option<Notenbefund> {
    let wahl = wahl.sauber();
    let rate = puffer.abtastrate();
    let frames = puffer.frames();

    let onsets =
        onset::slice_vorschlaege_mit_abbruch(puffer, Slicewahl::default(), abbrechen).ok()?;
    if abbrechen() {
        return None;
    }

    let mut mono = Vec::with_capacity(frames);
    for i in 0..frames {
        if i % 4096 == 0 && abbrechen() {
            return None;
        }
        let (l, r) = puffer.frame(i);
        let m = (l + r) * 0.5;
        mono.push(if m.is_finite() { m } else { 0.0 });
    }

    let rahmen = rahmen_folge(&mono, rate, wahl, abbrechen)?;
    let stimmhaft = rahmen
        .iter()
        .enumerate()
        .map(|(i, r)| {
            pruefe_inneren_abbruch(i, abbrechen)?;
            Some(usize::from(r.stimmhaft()))
        })
        .sum::<Option<usize>>()?;
    let noten = noten_aus_rahmen_mit_abbruch(&rahmen, &mono, rate, wahl, &onsets, abbrechen)?;

    Some(Notenbefund {
        noten,
        einsaetze: onsets
            .iter()
            .enumerate()
            .map(|(i, o)| {
                pruefe_inneren_abbruch(i, abbrechen)?;
                Some(o.frame)
            })
            .collect::<Option<Vec<_>>>()?,
        rahmen: rahmen.len(),
        stimmhaft,
        arbeit_bytes: arbeitsbedarf_bytes(frames, rahmen.len()),
    })
}

#[cfg(test)]
fn analysiere_vor_innerem_abbruch(
    puffer: &TrackPuffer,
    wahl: Tonhoehenwahl,
    abbrechen: &mut dyn FnMut() -> bool,
) -> Option<Notenbefund> {
    let wahl = wahl.sauber();
    let rate = puffer.abtastrate();
    let frames = puffer.frames();

    let onsets = onset::slice_vorschlaege(puffer, Slicewahl::default());
    if abbrechen() {
        return None;
    }

    let mut mono = Vec::with_capacity(frames);
    for i in 0..frames {
        let (l, r) = puffer.frame(i);
        let m = (l + r) * 0.5;
        mono.push(if m.is_finite() { m } else { 0.0 });
    }

    let rahmen = rahmen_folge_vor_innerem_abbruch(&mono, rate, wahl, abbrechen)?;
    let stimmhaft = rahmen.iter().filter(|r| r.stimmhaft()).count();
    let noten = noten_aus_rahmen_vor_innerem_abbruch(&rahmen, &mono, rate, wahl, &onsets);

    Some(Notenbefund {
        noten,
        einsaetze: onsets.iter().map(|o| o.frame).collect(),
        rahmen: rahmen.len(),
        stimmhaft,
        arbeit_bytes: arbeitsbedarf_bytes(frames, rahmen.len()),
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn raum_bits(alt: &Arbeitsraum, neu: &Arbeitsraum) {
        for (a, n) in [
            (&alt.a_re, &neu.a_re),
            (&alt.a_im, &neu.a_im),
            (&alt.b_re, &neu.b_re),
            (&alt.b_im, &neu.b_im),
            (&alt.c_re, &neu.c_re),
            (&alt.c_im, &neu.c_im),
            (&alt.d, &neu.d),
            (&alt.dp, &neu.dp),
            (&alt.korr, &neu.korr),
            (&alt.leistung, &neu.leistung),
        ] {
            assert_eq!(n.len(), a.len());
            for (n, a) in n.iter().zip(a) {
                assert_eq!(n.to_bits(), a.to_bits());
            }
        }
    }

    fn noten_bits(alt: &[Notenvorschlag], neu: &[Notenvorschlag]) {
        assert_eq!(neu, alt);
        for (n, a) in neu.iter().zip(alt) {
            assert_eq!(n.cent.to_bits(), a.cent.to_bits());
            assert_eq!(n.unsicherheit.to_bits(), a.unsicherheit.to_bits());
        }
    }

    #[test]
    fn yin_false_bleibt_in_allen_arbeitspuffern_bitgleich() {
        let mut zustand = 0x2545_F491_4F6C_DD1Du64;
        let rauschen: Vec<f32> = (0..FENSTER)
            .map(|_| {
                zustand ^= zustand << 13;
                zustand ^= zustand >> 7;
                zustand ^= zustand << 17;
                0.4 * (((zustand >> 40) as f32 / 8_388_608.0) - 1.0)
            })
            .collect();
        for mono in [
            sinus(440.0, 0.2, 0.5),
            saegezahn(110.0, 0.2, 0.6),
            rauschen,
            vec![0.0; FENSTER],
        ] {
            for rate in [RATE, 44_100, 48_000, 0] {
                let mut a = Arbeitsraum::neu();
                let mut n = Arbeitsraum::neu();
                let alt =
                    rahmen_schaetzen(&mono[..FENSTER], rate, Tonhoehenwahl::default(), &mut a);
                let neu = rahmen_schaetzen_mit_abbruch(
                    &mono[..FENSTER],
                    rate,
                    Tonhoehenwahl::default(),
                    &mut n,
                    &mut nie(),
                )
                .unwrap();
                assert_eq!(neu.0.to_bits(), alt.0.to_bits());
                assert_eq!(neu.1.to_bits(), alt.1.to_bits());
                assert_eq!(neu.2.to_bits(), alt.2.to_bits());
                raum_bits(&a, &n);
            }
        }
    }

    #[test]
    fn korrelation_stoppt_nach_der_ersten_echten_fft() {
        let mono = sinus(440.0, 0.2, 0.5);
        let x = &mono[..FENSTER];
        let mut erwartete_re: Vec<_> = x
            .iter()
            .enumerate()
            .map(|(i, v)| if i < W { f64::from(*v) } else { 0.0 })
            .collect();
        let mut erwartete_im = vec![0.0; FENSTER];
        super::super::fft::fft(&mut erwartete_re, &mut erwartete_im);
        let mut raum = Arbeitsraum::neu();
        raum.c_re.fill(123.0);
        raum.c_im.fill(321.0);
        raum.korr.fill(456.0);
        let mut checks = 0;
        let stop = raum.korrelation_mit_abbruch(x, &mut || {
            checks += 1;
            checks == 7
        });
        // Entry, vier Kopiechecks, vor FFT(A), nach FFT(A): FFT(B) und FFT(C) entfallen.
        assert!(stop.is_none());
        assert_eq!(checks, 7);
        for (i, sample) in x.iter().enumerate() {
            assert_eq!(raum.a_re[i].to_bits(), erwartete_re[i].to_bits());
            assert_eq!(raum.a_im[i].to_bits(), erwartete_im[i].to_bits());
            assert_eq!(raum.b_re[i].to_bits(), f64::from(*sample).to_bits());
            assert_eq!(raum.b_im[i].to_bits(), 0.0f64.to_bits());
        }
        assert!(raum.c_re.iter().all(|v| *v == 123.0));
        assert!(raum.c_im.iter().all(|v| *v == 321.0));
        assert!(raum.korr.iter().all(|v| *v == 456.0));
        // Gegenfall: derselbe Kern ohne Abbruch überschreibt das spätere Ergebnis.
        raum.korrelation(x);
        assert!(raum.korr.iter().any(|v| *v != 456.0));
    }

    #[test]
    fn einzelrahmen_reicht_closure_in_die_innere_praefixsumme() {
        let mono = sinus(440.0, 0.2, 0.5);
        let einzel = &mono[..FENSTER];
        let mut alt_checks = 0;
        assert!(
            rahmen_folge_vor_innerem_abbruch(einzel, RATE, Tonhoehenwahl::default(), &mut || {
                alt_checks += 1;
                alt_checks == 4
            })
            .is_some()
        );
        assert_eq!(
            alt_checks, 1,
            "Original fragt nur vor diesem einzigen Rahmen"
        );
        let mut checks = 0;
        let stop = rahmen_folge(einzel, RATE, Tonhoehenwahl::default(), &mut || {
            checks += 1;
            checks == 4
        });
        // Äußeres i0, YIN-Eintritt, Prefix i0, Prefix i512.
        assert!(stop.is_none());
        assert_eq!(checks, 4);
    }

    #[test]
    fn noten_false_bleiben_bitgleich_zum_echten_original() {
        let mut mono = Vec::new();
        for halbton in [0.0, 4.0, 7.0] {
            let mut ton = sinus(220.0 * 2f64.powf(halbton / 12.0), 0.20, 0.5);
            huelle(&mut ton, RATE);
            mono.extend(ton);
            mono.extend(std::iter::repeat_n(0.0, (0.05 * f64::from(RATE)) as usize));
        }
        let alte_rahmen =
            rahmen_folge_vor_innerem_abbruch(&mono, RATE, Tonhoehenwahl::default(), &mut nie())
                .unwrap();
        let neue_rahmen = rahmen_folge(&mono, RATE, Tonhoehenwahl::default(), &mut nie()).unwrap();
        assert_eq!(alte_rahmen.len(), neue_rahmen.len());
        for (a, n) in alte_rahmen.iter().zip(&neue_rahmen) {
            assert_eq!(n.frame, a.frame);
            assert_eq!(n.hz.to_bits(), a.hz.to_bits());
            assert_eq!(n.aperiodizitaet.to_bits(), a.aperiodizitaet.to_bits());
            assert_eq!(n.rms.to_bits(), a.rms.to_bits());
        }
        let quelle = puffer(mono.clone());
        let onsets = onset::slice_vorschlaege(&quelle, Slicewahl::default());
        let alt = noten_aus_rahmen_vor_innerem_abbruch(
            &alte_rahmen,
            &mono,
            RATE,
            Tonhoehenwahl::default(),
            &onsets,
        );
        assert_eq!(alt.len(), 3, "die echte Phrase muss drei Noten enthalten");
        let neu = noten_aus_rahmen_mit_abbruch(
            &neue_rahmen,
            &mono,
            RATE,
            Tonhoehenwahl::default(),
            &onsets,
            &mut nie(),
        )
        .unwrap();
        noten_bits(&alt, &neu);
        noten_bits(
            &alt,
            &noten_aus_rahmen(&neue_rahmen, &mono, RATE, Tonhoehenwahl::default(), &onsets),
        );
        let gesamt = analysiere(&quelle, Tonhoehenwahl::default(), &mut nie()).unwrap();
        noten_bits(&alt, &gesamt.noten);
    }

    #[test]
    fn noten_stoppen_im_inneren_laufscan() {
        let rahmen: Vec<_> = (0..4096)
            .map(|i| Rahmen {
                frame: (i * HOP) as u64,
                hz: 440.0,
                aperiodizitaet: 0.001,
                rms: 0.5,
            })
            .collect();
        let alt =
            noten_aus_rahmen_vor_innerem_abbruch(&rahmen, &[], RATE, Tonhoehenwahl::default(), &[]);
        assert_eq!(alt.len(), 1, "Original muss die durchgehende Note liefern");
        let mut checks = 0;
        let stop = noten_aus_rahmen_mit_abbruch(
            &rahmen,
            &[],
            RATE,
            Tonhoehenwahl::default(),
            &[],
            &mut || {
                checks += 1;
                checks == 4
            },
        );
        // Noteneintritt, Laufeintritt, Lauf i0, Lauf i512.
        assert!(stop.is_none());
        assert_eq!(checks, 4);
    }

    #[test]
    fn noten_reichen_closure_bis_in_die_lange_onsetliste() {
        let rahmen = [Rahmen {
            frame: 0,
            hz: 440.0,
            aperiodizitaet: 0.001,
            rms: 0.5,
        }];
        let onsets: Vec<_> = (0..4096)
            .map(|i| Onset {
                frame: 100_000 + i,
                staerke: 1,
            })
            .collect();
        let alt = noten_aus_rahmen_vor_innerem_abbruch(
            &rahmen,
            &[],
            RATE,
            Tonhoehenwahl::default(),
            &onsets,
        );
        assert_eq!(alt.len(), 1);
        assert!(!alt[0].anschlag_belegt);
        let mut checks = 0;
        let stop = noten_aus_rahmen_mit_abbruch(
            &rahmen,
            &[],
            RATE,
            Tonhoehenwahl::default(),
            &onsets,
            &mut || {
                checks += 1;
                checks == 8
            },
        );
        // Noten, Laufentry/i0, Note i0, Einsatzentry, Anschlagentry/i0/i512.
        assert!(stop.is_none());
        assert_eq!(checks, 8);
    }

    #[test]
    fn einsatz_reicht_closure_in_den_rms_innerloop() {
        let mono = vec![0.25; 32_768];
        let alt = einsatz_im_signal(&mono, 2048, 192_000);
        let neu = einsatz_im_signal_mit_abbruch(&mono, 2048, 192_000, &mut nie()).unwrap();
        assert_eq!(neu, alt);
        for v in [vec![], vec![-0.0; 1024], vec![0.25; 1024]] {
            let a = rms_ab(&v, 0, v.len());
            let n = rms_ab_mit_abbruch(&v, 0, v.len(), &mut nie()).unwrap();
            assert_eq!(n.to_bits(), a.to_bits());
        }
        let mut checks = 0;
        let stop = einsatz_im_signal_mit_abbruch(&mono, 2048, 192_000, &mut || {
            checks += 1;
            checks == 4
        });
        // Einsatzentry, RMSentry, RMS i0, RMS i512 im 768-Samplefenster.
        assert!(stop.is_none());
        assert_eq!(checks, 4);
    }

    #[test]
    fn tonhoehenanalyse_reicht_abbruch_bis_onsets_und_mono_weiter() {
        let p = puffer(sinus(440.0, 1.0, 0.5));
        let mut alt_checks = 0;
        let alt = analysiere_vor_innerem_abbruch(&p, Tonhoehenwahl::default(), &mut || {
            alt_checks += 1;
            false
        })
        .expect("Originale Tonhoehenanalyse");
        let mut neu_checks = 0;
        let neu = analysiere(&p, Tonhoehenwahl::default(), &mut || {
            neu_checks += 1;
            false
        })
        .expect("Tonhoehenanalyse ohne Abbruch");
        assert!(
            neu_checks > alt_checks + 2 * p.frames().div_ceil(4096),
            "die innere Onsetarbeit muss die eigene Abbruchclosure beobachten"
        );
        assert_eq!(neu, alt);
        for (n, a) in neu.noten.iter().zip(&alt.noten) {
            assert_eq!(n.cent.to_bits(), a.cent.to_bits());
            assert_eq!(n.unsicherheit.to_bits(), a.unsicherheit.to_bits());
        }
        let mut checks = 0;
        let abgebrochen = analysiere(&p, Tonhoehenwahl::default(), &mut || {
            checks += 1;
            checks == 4
        });
        assert!(abgebrochen.is_none());
        assert_eq!(
            checks, 4,
            "die lange Onsetvorarbeit kehrt am inneren Abbruch zurueck"
        );
        assert!(analysiere(&p, Tonhoehenwahl::default(), &mut || true).is_none());
    }

    use std::f64::consts::TAU;

    /// Die Rate der Proben: ein Viertel weniger als 44,1 kHz, damit ein Test
    /// im Debugbau in Sekunden fertig ist. `τ_min` ist dabei 11, `τ_max` 1024
    /// — dasselbe Verhältnis wie im Betrieb.
    const RATE: u32 = 22_050;

    fn nie() -> impl FnMut() -> bool {
        || false
    }

    /// Ein reiner Sinus.
    fn sinus(hz: f64, sekunden: f64, amplitude: f32) -> Vec<f32> {
        let n = (sekunden * f64::from(RATE)).round() as usize;
        (0..n)
            .map(|i| (amplitude as f64 * (TAU * hz * i as f64 / f64::from(RATE)).sin()) as f32)
            .collect()
    }

    /// Ein bandbegrenzter Sägezahn: alle Harmonischen bis knapp unter
    /// Nyquist, Amplitude `1/k`.
    ///
    /// Bandbegrenzt und nicht naiv, und das ist der Punkt des Tests: Ein
    /// naiver Sägezahn faltet seine Obertöne an Nyquist auf Frequenzen
    /// zurück, die keine Vielfachen der Grundfrequenz mehr sind — dann
    /// misst der Test das Aliasing und nicht den Oktavfehler.
    fn saegezahn(hz: f64, sekunden: f64, amplitude: f32) -> Vec<f32> {
        let n = (sekunden * f64::from(RATE)).round() as usize;
        let k_max = ((0.45 * f64::from(RATE)) / hz).floor() as usize;
        (0..n)
            .map(|i| {
                let t = i as f64 / f64::from(RATE);
                let mut wert = 0.0f64;
                for k in 1..=k_max.max(1) {
                    wert += (TAU * hz * k as f64 * t).sin() / k as f64;
                }
                (f64::from(amplitude) * wert * 0.5) as f32
            })
            .collect()
    }

    /// Eine Hüllkurve mit kurzem Anschlag und Ausklang — sonst hat der
    /// Onset-Detektor nichts zu finden.
    fn huelle(signal: &mut [f32], rate: u32) {
        let anstieg = (0.005 * f64::from(rate)) as usize;
        let n = signal.len();
        for (i, wert) in signal.iter_mut().enumerate() {
            let a = if i < anstieg {
                i as f32 / anstieg.max(1) as f32
            } else {
                1.0
            };
            let rest = n - i;
            let b = if rest < anstieg {
                rest as f32 / anstieg.max(1) as f32
            } else {
                1.0
            };
            *wert *= a * b;
        }
    }

    fn puffer(mono: Vec<f32>) -> TrackPuffer {
        let frames = mono.len();
        TrackPuffer::fuer_test(mono.into_boxed_slice(), 1, RATE, frames)
    }

    #[test]
    fn sinus_440_wird_zu_midi_69() {
        let mono = sinus(440.0, 1.0, 0.5);
        let rahmen = rahmen_folge(&mono, RATE, Tonhoehenwahl::default(), &mut nie()).unwrap();
        assert!(rahmen.len() > 50, "zu wenige Rahmen: {}", rahmen.len());
        let mitte = rahmen[rahmen.len() / 2];
        assert!(mitte.stimmhaft(), "Sinus gilt als stimmlos");
        let cent = (midi_aus_hz(mitte.hz) - 69.0) * 100.0;
        assert!(
            cent.abs() < 10.0,
            "Tonhoehenfehler {cent:.2} Cent bei {} Hz",
            mitte.hz
        );
        assert!(
            mitte.aperiodizitaet < 0.05,
            "reiner Sinus mit Aperiodizitaet {}",
            mitte.aperiodizitaet
        );
    }

    #[test]
    fn saegezahn_110_hat_keinen_oktavfehler() {
        let mono = saegezahn(110.0, 1.0, 0.6);
        let rahmen = rahmen_folge(&mono, RATE, Tonhoehenwahl::default(), &mut nie()).unwrap();
        let stimmhaft: Vec<_> = rahmen.iter().filter(|r| r.stimmhaft()).collect();
        assert!(stimmhaft.len() > 40, "zu wenige stimmhafte Rahmen");
        for r in &stimmhaft {
            let midi = midi_aus_hz(r.hz);
            assert!(
                (midi - 45.0).abs() < 0.1,
                "Oktav- oder Halbtonfehler: {} Hz ergibt MIDI {midi:.2}",
                r.hz
            );
        }
        let mitte = stimmhaft[stimmhaft.len() / 2];
        let cent = (midi_aus_hz(mitte.hz) - 45.0) * 100.0;
        assert!(cent.abs() < 10.0, "Tonhoehenfehler {cent:.2} Cent");
    }

    #[test]
    fn acht_saegezahn_noten_ohne_einen_oktavfehler() {
        // Acht Halbtöne aufwärts ab A2 — jeder mit vollem Obertonspektrum,
        // also acht Gelegenheiten für den Griff zur falschen Oktave.
        let mut mono: Vec<f32> = Vec::new();
        let mut erwartet: Vec<i64> = Vec::new();
        for halbton in 0..8i64 {
            let hz = 110.0 * 2f64.powf(halbton as f64 / 12.0);
            let mut ton = saegezahn(hz, 0.20, 0.6);
            huelle(&mut ton, RATE);
            mono.extend_from_slice(&ton);
            mono.extend(std::iter::repeat_n(
                0.0f32,
                (0.05 * f64::from(RATE)) as usize,
            ));
            erwartet.push(45 + halbton);
        }
        let befund = analysiere(&puffer(mono), Tonhoehenwahl::default(), &mut nie()).unwrap();
        assert_eq!(
            befund.noten.len(),
            8,
            "erwartet acht Noten, gefunden {:?}",
            befund.noten.iter().map(|n| n.midi).collect::<Vec<_>>()
        );
        let mut oktavfehler = 0;
        for (note, soll) in befund.noten.iter().zip(erwartet.iter()) {
            let ist = i64::from(note.midi);
            if (ist - soll).abs() % 12 == 0 && ist != *soll {
                oktavfehler += 1;
            }
            assert_eq!(ist, *soll, "Note {ist} statt {soll}");
        }
        assert_eq!(oktavfehler, 0, "Oktavfehler bei acht Noten");
    }

    #[test]
    fn achtelphrase_trifft_ihre_einsaetze() {
        // 120 BPM, Achtel: alle 0,25 s ein Ton von 0,20 s.
        let schlag = 0.25;
        let mut mono: Vec<f32> = Vec::new();
        for halbton in 0..8i64 {
            let hz = 220.0 * 2f64.powf(halbton as f64 / 12.0);
            let mut ton = sinus(hz, 0.20, 0.5);
            huelle(&mut ton, RATE);
            mono.extend_from_slice(&ton);
            mono.extend(std::iter::repeat_n(
                0.0f32,
                ((schlag - 0.20) * f64::from(RATE)) as usize,
            ));
        }
        let befund = analysiere(&puffer(mono), Tonhoehenwahl::default(), &mut nie()).unwrap();
        assert_eq!(befund.noten.len(), 8, "erwartet acht Noten");
        for (i, note) in befund.noten.iter().enumerate() {
            let soll = i as f64 * schlag;
            let ist = note.start_frame as f64 / f64::from(RATE);
            let fehler_ms = (ist - soll).abs() * 1000.0;
            assert!(
                fehler_ms < 10.0,
                "Note {i}: Einsatzfehler {fehler_ms:.2} ms (soll {soll:.3} s, ist {ist:.3} s)"
            );
            assert_eq!(i64::from(note.midi), 57 + i as i64, "Tonhoehe der Note {i}");
        }
        // Sieben und nicht acht, und das ist richtig so. Die Onset-Kurve vergleicht
        // jedes Fenster mit dem von vor zwei Fenstern; der Anschlag bei Frame 0 hat keinen
        // Vorgänger, an dem etwas steigen könnte.
        assert_eq!(befund.einsaetze.len(), 7, "Groove: Anschlaege");
        assert!(
            !befund.noten[0].anschlag_belegt,
            "der Anschlag bei Frame 0 kann nicht belegt sein"
        );
        for note in &befund.noten[1..] {
            assert!(
                note.anschlag_belegt,
                "Note bei {} ohne belegten Anschlag",
                note.start_frame
            );
        }
    }

    #[test]
    fn glissando_steigt_in_stufen() {
        // Zwei Sekunden von 220 Hz auf 440 Hz — eine Oktave.
        //
        // Zwei und nicht eine: Ein Rahmen deckt 93 ms ab; bei einer Sekunde wandert die
        // Frequenz darin um einen halben Halbton, und die Rundung des ersten Rahmens hinge
        // am Zufall statt am Verfahren.
        let n = (2.0 * f64::from(RATE)) as usize;
        let mut phase = 0.0f64;
        let mono: Vec<f32> = (0..n)
            .map(|i| {
                let hz = 220.0 * 2f64.powf(i as f64 / n as f64);
                phase += TAU * hz / f64::from(RATE);
                (0.5 * phase.sin()) as f32
            })
            .collect();
        let rahmen = rahmen_folge(&mono, RATE, Tonhoehenwahl::default(), &mut nie()).unwrap();
        let stufen: Vec<i64> = laeufe(&rahmen).iter().map(|l| l.midi).collect();
        assert!(
            stufen.len() >= 8,
            "ein Glissando ueber eine Oktave gibt mindestens acht Stufen, hier {stufen:?}"
        );
        for paar in stufen.windows(2) {
            assert!(
                paar[1] > paar[0],
                "Stufen steigen nicht monoton: {stufen:?}"
            );
        }
        assert_eq!(stufen[0], 57, "Anfang bei A3");
        // Der letzte Rahmen endet am Dateiende und deckt die letzten 93 ms
        // ab — er kann also bei A4 oder einen Halbton darunter liegen. Mehr
        // zu verlangen hiesse, die Fensterlänge wegzudiskutieren.
        assert!(
            *stufen.last().unwrap() >= 68,
            "Ende bei {} statt nahe A4",
            stufen.last().unwrap()
        );
    }

    #[test]
    fn stille_ergibt_keine_note() {
        let mono = vec![0.0f32; (1.0 * f64::from(RATE)) as usize];
        let befund = analysiere(&puffer(mono), Tonhoehenwahl::default(), &mut nie()).unwrap();
        assert_eq!(befund.noten.len(), 0, "Stille ergibt Noten");
        assert_eq!(befund.stimmhaft, 0, "Stille gilt als stimmhaft");
        assert!(befund.rahmen > 0, "gar nicht gerechnet");
    }

    #[test]
    fn rauschen_ist_unsicher() {
        // Ein einfacher, reproduzierbarer Zufall — kein Crate dafür.
        let mut zustand = 0x2545_F491_4F6C_DD1Du64;
        let mut wuerfel = || {
            zustand ^= zustand << 13;
            zustand ^= zustand >> 7;
            zustand ^= zustand << 17;
            ((zustand >> 40) as f32 / 8_388_608.0) - 1.0
        };
        let n = (1.0 * f64::from(RATE)) as usize;
        let mono: Vec<f32> = (0..n).map(|_| 0.4 * wuerfel()).collect();
        let rahmen = rahmen_folge(&mono, RATE, Tonhoehenwahl::default(), &mut nie()).unwrap();
        let stimmhaft: Vec<_> = rahmen.iter().filter(|r| r.stimmhaft()).collect();
        let anteil = stimmhaft.len() as f64 / rahmen.len() as f64;
        assert!(
            anteil < 0.25,
            "Rauschen gilt zu {:.0} % als stimmhaft",
            anteil * 100.0
        );
        let mittel =
            rahmen.iter().map(|r| r.aperiodizitaet).sum::<f64>() / rahmen.len().max(1) as f64;
        assert!(
            mittel > 0.3,
            "Rauschen hat nur Aperiodizitaet {mittel:.3} — das waere zu sicher"
        );
    }

    #[test]
    fn abbruch_nach_n_rahmen() {
        let mono = sinus(440.0, 1.0, 0.5);
        let mut gefragt = 0usize;
        let mut abbrechen = || {
            gefragt += 1;
            gefragt > 2
        };
        let ergebnis = rahmen_folge(&mono, RATE, Tonhoehenwahl::default(), &mut abbrechen);
        assert!(ergebnis.is_none(), "Abbruch nicht befolgt");
        // Die dritte Frage liegt innerhalb des ersten Rahmens.
        assert_eq!(gefragt, 3, "Abbruch kam zu spaet oder zu frueh");
    }

    #[test]
    fn speicher_bleibt_unter_dem_budget() {
        // 60 s bei 44,1 kHz bleiben unter dem Budget.
        let frames = 60 * 44_100usize;
        let bedarf = arbeitsbedarf_bytes(frames, rahmenzahl(frames));
        assert!(
            bedarf < 32 * 1024 * 1024,
            "Spitzenbedarf {bedarf} Byte ueber dem Budget von 32 MiB"
        );
        // Und die Kontrolle: bei 240 s ist er es nicht mehr — die Zahl misst
        // also wirklich die Laenge und nicht sich selbst.
        let viel = 240 * 44_100usize;
        assert!(
            arbeitsbedarf_bytes(viel, rahmenzahl(viel)) > 32 * 1024 * 1024,
            "die Formel waechst nicht mit der Laenge"
        );
    }

    #[test]
    fn velocity_kennlinie_trifft_ihre_eckpunkte() {
        assert_eq!(velocity_aus_rms(1.0), 127, "Vollaussteuerung");
        assert_eq!(velocity_aus_rms(0.0), 1, "Stille");
        // −30 dBFS sind die Haelfte der Kennlinie.
        let rms = 10f64.powf(-30.0 / 20.0);
        assert_eq!(velocity_aus_rms(rms), 64);
    }

    #[test]
    fn wahl_faengt_unsinn_ab() {
        let w = Tonhoehenwahl {
            schwelle: f32::NAN,
            min_hz: -5.0,
            max_hz: f64::INFINITY,
            mindest_dauer_s: 0.0,
        }
        .sauber();
        assert_eq!(w.schwelle, SCHWELLE_VORGABE);
        assert_eq!(w.min_hz, 20.0);
        assert_eq!(w.max_hz, MAX_HZ_VORGABE);
        assert_eq!(w.mindest_dauer_s, 0.005);
    }
}
