//! Die Metallbank: Cowbell, Becken und Hats von Kerberos und Hypnos.
//!
//! Sechs Rechtecke aus Tabellen zu 4096 Punkten mit linearer Interpolation. Die Tabellen rechnet
//! der Steuerpfad einmal je Abtastrate ([`Metalltabellen::fuer`], beim Bau des Sequenzers); der
//! Callback liest sie nur. Die Rechtecke haben das Tastverhältnis ihrer Bauart und darum auch
//! gerade Teiltöne.
//!
//! Jede Metallstimme rechnet beim Anschlag ihre Phasen aus dem absoluten Frame `n`, `φ_k = inc_k
//! · n (mod 2³²)`, und läuft danach fort: Zwei Metallstimmen gleicher Stimmung hören Frame für
//! Frame dieselbe Quelle, ohne dass eine Bank dauerhaft mitläuft.

use std::sync::{Mutex, PoisonError};

use super::Innen;
use super::bausteine::{
    Abklingen, Biquad, Einpol, Filterart, Hoehenausgleich, Kennlinie, Lebenszeit,
};

/// Punkte je Tabelle.
pub const TABELLE: usize = 4096;
/// Die oberen zwölf Bits der Phase wählen den Tabellenpunkt.
const PUNKT_SCHIEBEN: u32 = 32 - 12;
/// Der Rest der Phase als Anteil zwischen zwei Punkten.
const ANTEIL: f32 = 1.0 / (1u32 << PUNKT_SCHIEBEN) as f32;
/// Die sechs Rechtecke der Bauart Kerberos in Hz: vier feste, zwei abgleichbare.
pub const FREQUENZEN: [f64; 6] = [205.3, 369.6, 304.4, 522.7, 800.0, 540.0];
/// Die sechs Rechtecke der Bauart Hypnos in Hz.
pub const FREQUENZEN_HYPNOS: [f64; 6] = [245.0, 306.0, 365.0, 415.0, 437.0, 619.0];
/// Anteil der Periode im oberen Zustand, Bauart Kerberos.
pub const TAST_KERBEROS: f64 = 0.4798;
/// Die Tastverhältnisse der Bauart Hypnos je Rechteck.
pub const TAST_HYPNOS: [f64; 6] = [0.47, 0.55, 0.44, 0.52, 0.58, 0.45];
/// Teiltöne bis knapp unter dieser Grenze, je Stufe gerechnet.
const GRENZE: f64 = 0.45;
/// Halbtonstufen je Bauart: −12 bis +12.
pub const STUFEN: usize = 25;
/// Bauarten mit eigenem Tabellensatz.
const BAUARTEN: usize = 2;
/// Die Cowbell hört nur die beiden letzten Rechtecke.
const COWBELL_AB: usize = 4;
/// Ausgangspegel von Hat und Becken: +6 dB; der Presetpegel stellt danach den Platz in der
/// Pegeltafel ein.
const METALL_PEGEL: f32 = 2.0;
/// So viele Frames laufen die Bandpässe vor dem Schlag (1 ms bei 48 kHz).
const VORLAUF: u64 = 48;
/// Kehrwerte der Rechteckzahl ab `von` (Mittel der Bank).
const MITTEL: [f32; 6] = [1.0 / 6.0, 1.0 / 5.0, 1.0 / 4.0, 1.0 / 3.0, 1.0 / 2.0, 1.0];

/// Die Bauart der Metallstimmen (`metal.circuit`).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Bauart {
    Kerberos,
    Hypnos,
}

impl Bauart {
    /// Aus dem Reglerwert: ab 0,5 Hypnos.
    #[inline]
    pub fn von_wert(wert: f32) -> Self {
        if wert >= 0.5 {
            Self::Hypnos
        } else {
            Self::Kerberos
        }
    }

    fn index(self) -> usize {
        match self {
            Self::Kerberos => 0,
            Self::Hypnos => 1,
        }
    }

    fn frequenzen(self) -> &'static [f64; 6] {
        match self {
            Self::Kerberos => &FREQUENZEN,
            Self::Hypnos => &FREQUENZEN_HYPNOS,
        }
    }

    fn tast(self, k: usize) -> f64 {
        match self {
            Self::Kerberos => TAST_KERBEROS,
            Self::Hypnos => TAST_HYPNOS[k % 6],
        }
    }
}

/// Die Wellen beider Bauarten für eine Abtastrate: je Bauart und Halbtonstufe sechs Rechtecke, je
/// mit einem Schutzpunkt am Ende, damit die Interpolation nie umlaufen muss.
pub struct Metalltabellen {
    abtastrate: f32,
    wellen: Box<[[f32; TABELLE + 1]]>,
}

impl core::fmt::Debug for Metalltabellen {
    fn fmt(&self, f: &mut core::fmt::Formatter<'_>) -> core::fmt::Result {
        f.debug_struct("Metalltabellen")
            .field("abtastrate", &self.abtastrate)
            .finish_non_exhaustive()
    }
}

/// Die einmal gerechneten Tabellen je Abtastrate. Es gibt nur wenige Raten im Leben eines
/// Prozesses.
static REGISTER: Mutex<Vec<&'static Metalltabellen>> = Mutex::new(Vec::new());

/// Der Index der ersten von sechs Wellen einer Bauart und Halbtonstufe in [`Metalltabellen::wellen`].
#[inline]
fn wellenanfang(bauart: Bauart, stufe: usize) -> usize {
    (bauart.index() * STUFEN + stufe.min(STUFEN - 1)) * 6
}

/// Die Halbtonstufe für eine Stimmung in Halbtönen: `⌈ht⌉` (ein Hauch darüber zählt nicht), so dass
/// jeder Teilton der Tabelle bei der gespielten Stimmung unter `0,45 · Fs` liegt.
#[inline]
fn stufe_fuer(halbtoene: f32) -> usize {
    let ht = if halbtoene.is_finite() {
        halbtoene
    } else {
        0.0
    };
    let h = (ht - 1e-4).ceil().clamp(-12.0, 12.0);
    (h + 12.0) as usize
}

impl Metalltabellen {
    /// Die Tabellen dieser Abtastrate. Nur im Steuerpfad (sperrt und rechnet beim ersten Ruf je
    /// Rate rund 4,9 MB: zwei Bauarten, 25 Stufen, sechs Rechtecke).
    pub fn fuer(abtastrate: f32) -> &'static Self {
        let abtastrate = abtastrate.max(1.0);
        let mut register = REGISTER.lock().unwrap_or_else(PoisonError::into_inner);
        if let Some(t) = register
            .iter()
            .find(|t| t.abtastrate.to_bits() == abtastrate.to_bits())
        {
            return t;
        }
        let neu: &'static Self = Box::leak(Box::new(Self::rechne(abtastrate)));
        register.push(neu);
        neu
    }

    /// Rechnet die Tabellen: je Rechteck mit Tastverhältnis `D` die Reihe
    /// `Σ (4/(nπ)) · sin(nπD) · cos(n·φ − nπD)` über alle `n` mit `n · f < 0,45 · Fs`, ohne
    /// Gleichanteil. `cos(nθ)` entsteht je Punkt aus der Rekursion `cos((n+1)θ) = 2cos θ · cos(nθ)
    /// − cos((n−1)θ)`, statt je Teilton eine Winkelfunktion zu rufen.
    fn rechne(abtastrate: f32) -> Self {
        let fs = f64::from(abtastrate);
        let mut wellen: Box<[[f32; TABELLE + 1]]> =
            vec![[0.0f32; TABELLE + 1]; BAUARTEN * STUFEN * 6].into_boxed_slice();
        let mut faktoren: Vec<f64> = Vec::new();
        for bauart in [Bauart::Kerberos, Bauart::Hypnos] {
            for stufe in 0..STUFEN {
                let stimmung = ((stufe as f64 - 12.0) / 12.0).exp2();
                for (k, f) in bauart.frequenzen().iter().enumerate() {
                    let f = f * stimmung;
                    let d = bauart.tast(k);
                    faktoren.clear();
                    let mut n = 1.0f64;
                    while n * f < GRENZE * fs {
                        faktoren.push(
                            4.0 / (core::f64::consts::PI * n)
                                * (core::f64::consts::PI * n * d).sin(),
                        );
                        n += 1.0;
                    }
                    let welle = &mut wellen[wellenanfang(bauart, stufe) + k];
                    for (i, punkt) in welle.iter_mut().enumerate().take(TABELLE) {
                        let theta =
                            2.0 * core::f64::consts::PI * (i as f64 / TABELLE as f64 - 0.5 * d);
                        let c1 = theta.cos();
                        let (mut c_vor, mut c) = (1.0f64, c1);
                        let mut summe = 0.0f64;
                        for a in &faktoren {
                            summe += a * c;
                            let c_nach = 2.0 * c1 * c - c_vor;
                            c_vor = c;
                            c = c_nach;
                        }
                        *punkt = summe as f32;
                    }
                    welle[TABELLE] = welle[0];
                }
            }
        }
        Self { abtastrate, wellen }
    }

    pub fn abtastrate(&self) -> f32 {
        self.abtastrate
    }

    /// Ein Wert der Welle `welle` bei Phase `phase` (2³² = eine Periode).
    /// Echtzeit-fest: zwei Lesezugriffe in festen Grenzen; eine unbekannte Welle ist still.
    #[inline]
    fn lies(&self, welle: usize, phase: u32) -> f32 {
        let Some(w) = self.wellen.get(welle) else {
            return 0.0;
        };
        let i = (phase >> PUNKT_SCHIEBEN) as usize & (TABELLE - 1);
        let anteil = (phase & ((1 << PUNKT_SCHIEBEN) - 1)) as f32 * ANTEIL;
        let a = w[i];
        a + (w[i + 1] - a) * anteil
    }

    /// Ein Tabellenwert für die Prüfvektoren: Bauart, Halbtonstufe (−12…12), Rechteck `k`.
    #[cfg(test)]
    pub fn wert(&self, bauart: Bauart, halbtoene: i32, k: usize, phase: u32) -> f32 {
        self.lies(
            wellenanfang(bauart, stufe_fuer(halbtoene as f32)) + k % 6,
            phase,
        )
    }

    /// Die Referenz ohne Tabelle, für den Prüfvektor: dieselbe Reihe in `f64` bei Phase `phase`.
    #[cfg(test)]
    pub fn referenz(&self, bauart: Bauart, halbtoene: i32, k: usize, phase: u32) -> f64 {
        let fs = f64::from(self.abtastrate);
        let f = bauart.frequenzen()[k % 6] * (f64::from(halbtoene) / 12.0).exp2();
        let d = bauart.tast(k);
        let phi = f64::from(phase) / 4_294_967_296.0;
        let mut summe = 0.0;
        let mut n = 1.0f64;
        while n * f < GRENZE * fs {
            summe += 4.0 / (core::f64::consts::PI * n)
                * (core::f64::consts::PI * n * d).sin()
                * (2.0 * core::f64::consts::PI * n * (phi - 0.5 * d)).cos();
            n += 1.0;
        }
        summe
    }

    /// Der höchste Teilton einer Welle (für die Prüfvektoren): `n_max · f`.
    #[cfg(test)]
    pub fn hoechster_teilton(&self, bauart: Bauart, halbtoene: i32, k: usize) -> f64 {
        let fs = f64::from(self.abtastrate);
        let f = bauart.frequenzen()[k % 6] * (f64::from(halbtoene) / 12.0).exp2();
        let mut n = 1.0f64;
        while (n + 1.0) * f < GRENZE * fs {
            n += 1.0;
        }
        n * f
    }
}

/// Die Rechtecke einer Metallstimme.
#[derive(Debug, Clone, Copy)]
pub struct Bank {
    tabellen: &'static Metalltabellen,
    /// Erste der sechs Wellen dieser Bauart und Halbtonstufe.
    welle: u32,
    phase: [u32; 6],
    schritt: [u32; 6],
    von: u8,
}

impl PartialEq for Bank {
    fn eq(&self, other: &Self) -> bool {
        core::ptr::eq(self.tabellen, other.tabellen)
            && self.welle == other.welle
            && self.phase == other.phase
            && self.schritt == other.schritt
            && self.von == other.von
    }
}

impl Bank {
    /// Die Bank der Bauart Kerberos im Zustand des absoluten Frames `frame`, die Stimmung als Faktor
    /// auf alle Rechtecke (für die Prüfvektoren; die Stimmen nehmen [`Bank::mit_bauart`]).
    #[cfg(test)]
    pub fn neu(
        tabellen: &'static Metalltabellen,
        stimmfaktor: f32,
        von: usize,
        frame: u64,
    ) -> Self {
        let halbtoene = 12.0 * stimmfaktor.max(1e-6).log2();
        Self::mit_bauart(tabellen, Bauart::Kerberos, halbtoene, von, frame)
    }

    /// Die Bank einer Bauart und Stimmung (Halbtöne) im Zustand des absoluten Frames `frame`:
    /// Phase `inc · n` in `u32`, die Tabellen der Stufe `⌈Stimmung⌉`.
    pub fn mit_bauart(
        tabellen: &'static Metalltabellen,
        bauart: Bauart,
        halbtoene: f32,
        von: usize,
        frame: u64,
    ) -> Self {
        let fs = f64::from(tabellen.abtastrate);
        let von = von.min(5);
        let stimmfaktor = f64::from(halbtoene.clamp(-12.0, 12.0) / 12.0).exp2();
        let mut schritt = [0u32; 6];
        let mut phase = [0u32; 6];
        for k in von..6 {
            let f = bauart.frequenzen()[k] * stimmfaktor;
            // Unter der halben Abtastrate bleibt das unter 2³¹.
            let inc = (f / fs * 4_294_967_296.0)
                .round()
                .clamp(0.0, 2_147_483_647.0) as u32;
            schritt[k] = inc;
            // inc · n mod 2³² hängt nur von n mod 2³² ab.
            phase[k] = inc.wrapping_mul(frame as u32);
        }
        Self {
            tabellen,
            welle: wellenanfang(bauart, stufe_fuer(halbtoene)) as u32,
            phase,
            schritt,
            von: von as u8,
        }
    }

    /// Das Mittel der Rechtecke in diesem Frame; danach eine Phase weiter.
    #[inline]
    pub fn naechstes(&mut self) -> f32 {
        let von = usize::from(self.von).min(5);
        let mut summe = 0.0;
        for k in von..6 {
            summe += self.tabellen.lies(self.welle as usize + k, self.phase[k]);
            self.phase[k] = self.phase[k].wrapping_add(self.schritt[k]);
        }
        summe * MITTEL[von]
    }
}

/// Der Frame, an dem eine Stimme mit Vorlauf ihre Bank beginnt, und die Zahl der Vorlaufframes.
#[inline]
fn vorlauf(frame: u64) -> (u64, u32) {
    let v = VORLAUF.min(frame);
    (frame - v, v as u32)
}

#[derive(Debug, Clone, Copy, Default, PartialEq)]
struct Zerfall {
    e: f32,
    r: f32,
}

impl Zerfall {
    fn neu(abtastrate: f32, t60: f32, hoehe: f32) -> Self {
        Self {
            e: hoehe,
            r: super::bausteine::abklingfaktor(f64::from(abtastrate), f64::from(t60)) as f32,
        }
    }

    #[inline]
    fn naechstes(&mut self) -> f32 {
        let a = self.e;
        self.e *= self.r;
        a
    }

    /// Eine neue Abklingzeit im Ausklang, gerechnet wie in [`Self::neu`]; der Pegel bleibt stetig.
    fn neue_zeit(&mut self, abtastrate: f32, t60: f32) {
        if t60 > 0.0 {
            self.r = super::bausteine::abklingfaktor(f64::from(abtastrate), f64::from(t60)) as f32;
        }
    }

    fn saeubere(&mut self) {
        if self.e.abs() < 1e-20 {
            self.e = 0.0;
        }
    }
}

/// `2^(Halbtöne/12)`.
#[inline]
fn stimmfaktor(halbtoene: f32) -> f32 {
    (halbtoene / 12.0).exp2()
}

/// Treiber der VCA-Kennlinien von Hat und Becken: Bei Anschlag 100 erreichen die Bandpässe der Bauart
/// Kerberos (Spitzen um 0,26 bei 7,1 kHz und 0,39 bei 3,44 kHz) das Knie. Die Anschlagspitze der
/// geschlossenen Hat wird im Mittel über acht Lagen der Bank um 0,7 dB gestaucht, ein Akzent um 2,1 dB;
/// ohne Vorlauf der Bandpässe (Schlag bei Frame 0) um 1,9 und 5,3 dB.
const VCA_TREIBER: f32 = 4.4;
const HAT_TREIBER: f32 = VCA_TREIBER;
const BECKEN_TREIBER: f32 = VCA_TREIBER;
const HAT_HYPNOS_HOCHPASS: f32 = 0.25;

/// Die Hat, offen wie geschlossen. Indizes: 0 Akzent, 1 Metall (HT), 2 Abklingen, 3 Bauart
/// (verborgen).
///
/// Kerberos: das hohe Band `BP(m, 7100, 2,5)` durch den VCA (Hülle, Kennlinie) und danach den Hochpass
/// `HP(5700, 0,7)`.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Hat {
    bank: Bank,
    bp: Biquad,
    hp: Biquad,
    huelle: Abklingen,
    kennlinie: Kennlinie,
    ausgleich: Hoehenausgleich,
    hypnos: bool,
    /// Das Abklingen, wie es gerade gilt.
    t60: f32,
}

impl Hat {
    pub fn neu(
        fs: f32,
        werte: &super::trommeln::Werte,
        g: f32,
        tabellen: &'static Metalltabellen,
        frame: u64,
    ) -> Self {
        let bauart = Bauart::von_wert(werte[3]);
        let hypnos = bauart == Bauart::Hypnos;
        let (start, v) = vorlauf(frame);
        let mut z = Self {
            bank: Bank::mit_bauart(tabellen, bauart, werte[1], 0, start),
            bp: if hypnos {
                Biquad::neu(Filterart::Bandpass, fs, 7120.0, 6.0)
            } else {
                Biquad::neu(Filterart::Bandpass, fs, 7100.0, 2.5)
            },
            hp: if hypnos {
                Biquad::neu(Filterart::Hochpass, fs, 7000.0, 0.7)
            } else {
                Biquad::neu(Filterart::Hochpass, fs, 5700.0, 0.7)
            },
            huelle: Abklingen::starte(fs, werte[2], METALL_PEGEL * HAT_TREIBER * g),
            kennlinie: Kennlinie::default(),
            ausgleich: Hoehenausgleich::default(),
            hypnos,
            t60: werte[2],
        };
        // Vorlauf: die Filter vor dem VCA schwingen ein, die Bank steht danach genau bei `frame`.
        for _ in 0..v {
            let m = z.ausgleich.naechstes(z.bank.naechstes());
            let _ = z.bp.naechstes(m);
            if hypnos {
                let _ = z.hp.naechstes(m);
            }
        }
        z
    }

    /// Innenwerte.
    pub fn innen(&self) -> Innen {
        Innen {
            huelle: self.huelle.huelle(),
            ..Innen::NICHTS
        }
    }

    #[inline]
    pub fn lebt(&self) -> bool {
        self.huelle.lebt()
    }

    /// Live-Werte im Ausklang: Das Abklingen wirkt auf den klingenden Schlag, Metall und Bauart bleiben am
    /// Anschlag. Gleiche Werte aendern kein Bit. Echtzeit-fest.
    pub fn setze_werte(&mut self, fs: f32, werte: &super::trommeln::Werte) {
        let neu = werte[2];
        if neu != self.t60 && neu > 0.0 && self.t60 > 0.0 {
            self.huelle.neue_zeit(fs, self.t60, neu);
            self.t60 = neu;
        }
    }

    #[inline]
    pub fn naechstes(&mut self) -> f32 {
        if !self.huelle.lebt() {
            return 0.0;
        }
        let m = self.ausgleich.naechstes(self.bank.naechstes());
        let e = self.huelle.naechstes();
        if self.hypnos {
            let x = self.bp.naechstes(m) + HAT_HYPNOS_HOCHPASS * self.hp.naechstes(m);
            self.kennlinie.naechstes(x * e) * (1.0 / HAT_TREIBER)
        } else {
            let v = self.kennlinie.naechstes(self.bp.naechstes(m) * e);
            self.hp.naechstes(v) * (1.0 / HAT_TREIBER)
        }
    }

    pub fn saeubere(&mut self) {
        self.bp.saeubere();
        self.hp.saeubere();
        self.kennlinie.saeubere();
        self.ausgleich.saeubere();
    }
}

/// Indizes: 0 Akzent, 1 Metall (HT), 2 Farbe, 3 Abklingen (Faktor), 4 Bauart (verborgen).
///
/// Kerberos: das tiefe Band `BP(3440, 2,1)` klingt am längsten (`1,55 s · d`, Hochpass 2 kHz), das
/// hohe `BP(7100, 2,5)` mittel (`0,82 s · d`, Hochpass 5 kHz) und ein drittes Mal kurz (`0,164 s ·
/// d`) durch einen Hochpass dritter Ordnung mit Überhöhung bei 10,5 kHz.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Becken {
    bank: Bank,
    bp_tief: Biquad,
    bp_hoch: Biquad,
    hp_tief: Einpol,
    hp_hoch: Einpol,
    hp_spitze: Biquad,
    hp_spitze1: Einpol,
    zerfall: [Zerfall; 3],
    kennlinie: [Kennlinie; 3],
    /// Ein Höhenausgleich an der Bank für alle drei VCAs: Bandpässe und Ausgleich sind linear.
    ausgleich: Hoehenausgleich,
    /// Vorwert des Differenzierers.
    vorher: f32,
    /// Verstärkung des Differenzierers; 0 heisst: kein Differenzierer.
    diff: f32,
    leben: Lebenszeit,
    /// Der Abklingregler, wie er gerade gilt.
    d: f32,
    bauart: Bauart,
}

/// Abklingzeiten der drei Beckenzweige je Einheit des Reglers, Bauart Kerberos und Hypnos (dieselben Zahlen wie in
/// [`Becken::neu`]).
const BECKEN_ZEITEN_KERBEROS: [f32; 3] = [1.55, 0.82, 0.164];
const BECKEN_ZEITEN_HYPNOS: [f32; 3] = [1.4, 0.9, 0.06];

impl Becken {
    pub fn neu(
        fs: f32,
        werte: &super::trommeln::Werte,
        g: f32,
        tabellen: &'static Metalltabellen,
        frame: u64,
    ) -> Self {
        let bauart = Bauart::von_wert(werte[4]);
        let farbe = werte[2];
        let d = werte[3];
        let w_tief = (2.0 * (1.0 - farbe)).min(1.0);
        let w_spitze = (2.0 * farbe).min(1.0);
        let h = METALL_PEGEL * BECKEN_TREIBER * g;
        let (start, v) = vorlauf(frame);
        let tief_klingt = w_tief > 0.0;
        let mut z = match bauart {
            Bauart::Kerberos => Self {
                bank: Bank::mit_bauart(tabellen, bauart, werte[1], 0, start),
                bp_tief: Biquad::neu(Filterart::Bandpass, fs, 3440.0, 2.1),
                bp_hoch: Biquad::neu(Filterart::Bandpass, fs, 7100.0, 2.5),
                hp_tief: Einpol::neu(fs, 2000.0),
                hp_hoch: Einpol::neu(fs, 5000.0),
                hp_spitze: Biquad::neu(Filterart::Hochpass, fs, 10_500.0, 1.2),
                hp_spitze1: Einpol::neu(fs, 10_500.0),
                zerfall: [
                    Zerfall::neu(fs, BECKEN_ZEITEN_KERBEROS[0] * d, h * 0.65 * w_tief),
                    Zerfall::neu(fs, BECKEN_ZEITEN_KERBEROS[1] * d, h),
                    Zerfall::neu(fs, BECKEN_ZEITEN_KERBEROS[2] * d, h * w_spitze),
                ],
                kennlinie: [Kennlinie::default(); 3],
                ausgleich: Hoehenausgleich::default(),
                vorher: 0.0,
                // |H(f)| = 2 sin(πf/Fs), normiert auf 1 bei 7,1 kHz.
                diff: (0.5 / (core::f64::consts::PI * 7100.0 / f64::from(fs)).sin()) as f32,
                leben: Lebenszeit::neu(fs, d * if tief_klingt { 1.55 } else { 0.82 }),
                d,
                bauart,
            },
            Bauart::Hypnos => Self {
                bank: Bank::mit_bauart(tabellen, bauart, werte[1], 0, start),
                bp_tief: Biquad::neu(Filterart::Bandpass, fs, 3450.0, 6.0),
                bp_hoch: Biquad::neu(Filterart::Bandpass, fs, 7120.0, 6.0),
                hp_tief: Einpol::default(),
                hp_hoch: Einpol::default(),
                hp_spitze: Biquad::durchlass(),
                hp_spitze1: Einpol::default(),
                zerfall: [
                    Zerfall::neu(fs, BECKEN_ZEITEN_HYPNOS[0] * d, h * 0.6 * w_tief),
                    Zerfall::neu(fs, BECKEN_ZEITEN_HYPNOS[1] * d, h * 0.5),
                    Zerfall::neu(fs, BECKEN_ZEITEN_HYPNOS[2] * d, h * w_spitze),
                ],
                kennlinie: [Kennlinie::default(); 3],
                ausgleich: Hoehenausgleich::default(),
                vorher: 0.0,
                diff: 0.0,
                leben: Lebenszeit::neu(fs, d * if tief_klingt { 1.4 } else { 0.9 }),
                d,
                bauart,
            },
        };
        if g == 0.0 {
            z.leben = Lebenszeit::default();
        }
        for _ in 0..v {
            let m = z.ausgleich.naechstes(z.bank.naechstes());
            let _ = z.bp_tief.naechstes(m);
            let _ = z.bp_hoch.naechstes(m);
        }
        z
    }

    pub fn innen(&self) -> Innen {
        let [tief, hoch, _] = &self.zerfall;
        let zweig = if tief.e > 0.0 { tief } else { hoch };
        Innen {
            huelle: self.leben.huelle(zweig.r),
            ..Innen::NICHTS
        }
    }

    #[inline]
    pub fn lebt(&self) -> bool {
        self.leben.lebt()
    }

    #[inline]
    fn zeiten(bauart: Bauart) -> [f32; 3] {
        match bauart {
            Bauart::Kerberos => BECKEN_ZEITEN_KERBEROS,
            Bauart::Hypnos => BECKEN_ZEITEN_HYPNOS,
        }
    }

    /// Echtzeit-fest: drei `exp`.
    pub fn setze_werte(&mut self, fs: f32, werte: &super::trommeln::Werte) {
        let neu = werte[3];
        if neu == self.d || !self.leben.lebt() || !(neu > 0.0 && self.d > 0.0) {
            return;
        }
        for (z, zeit) in self.zerfall.iter_mut().zip(Self::zeiten(self.bauart)) {
            z.neue_zeit(fs, zeit * neu);
        }
        self.leben.dehne_hinter(0, neu / self.d);
        self.d = neu;
    }

    #[inline]
    pub fn naechstes(&mut self) -> f32 {
        if !self.leben.lebt() {
            return 0.0;
        }
        let m = self.ausgleich.naechstes(self.bank.naechstes());
        let tief = self.bp_tief.naechstes(m);
        let hoch = self.bp_hoch.naechstes(m);
        let [k1, k2, k3] = &mut self.kennlinie;
        let [e1, e2, e3] = &mut self.zerfall;
        let a = self.hp_tief.hochpass(k1.naechstes(tief * e1.naechstes()));
        let b = self.hp_hoch.hochpass(k2.naechstes(hoch * e2.naechstes()));
        let c = self.hp_spitze1.hochpass(
            self.hp_spitze
                .naechstes(k3.naechstes(hoch * e3.naechstes())),
        );
        let summe = (a + b + c) * (1.0 / BECKEN_TREIBER);
        let aus = if self.diff != 0.0 {
            let y = (summe - self.vorher) * self.diff;
            self.vorher = summe;
            y
        } else {
            summe
        };
        let f = self.leben.faktor();
        self.leben.schritt();
        aus * f
    }

    pub fn saeubere(&mut self) {
        self.bp_tief.saeubere();
        self.bp_hoch.saeubere();
        self.hp_tief.saeubere();
        self.hp_hoch.saeubere();
        self.hp_spitze.saeubere();
        self.hp_spitze1.saeubere();
        for z in &mut self.zerfall {
            z.saeubere();
        }
        for k in &mut self.kennlinie {
            k.saeubere();
        }
        self.ausgleich.saeubere();
        if self.vorher.abs() < 1e-20 {
            self.vorher = 0.0;
        }
    }
}

/// Die Cowbell: `c` = Mittel der Rechtecke 5 und 6 (Bauart Kerberos), `g · BP(c,
/// 760, 1,4) · (0,62 · E(55 ms · d) + 0,38 · E(490 ms · d))`. Ihre Stimmung ist
/// ihre eigene (`drum.tuneSemitones`): Sie rechnet ihre zwei Rechtecke selbst und
/// verstimmt darum keine Hat. Indizes: 0 Akzent, 1 Stimmung (HT), 2 Abklingen
/// (Faktor).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Cowbell {
    bank: Bank,
    bp: Biquad,
    h1: Abklingen,
    h2: Abklingen,
    /// Der Abklingregler, wie er gerade gilt.
    d: f32,
}

/// Abklingzeiten der beiden Huellen der Cowbell je Einheit des Reglers (dieselben Zahlen wie in [`Cowbell::neu`]).
const COWBELL_ZEITEN: [f32; 2] = [0.055, 0.490];

impl Cowbell {
    pub fn neu(
        fs: f32,
        werte: &super::trommeln::Werte,
        g: f32,
        tabellen: &'static Metalltabellen,
        frame: u64,
    ) -> Self {
        let d = werte[2];
        let (start, v) = vorlauf(frame);
        let mut z = Self {
            bank: Bank::mit_bauart(tabellen, Bauart::Kerberos, werte[1], COWBELL_AB, start),
            bp: Biquad::neu(Filterart::Bandpass, fs, 760.0, 1.4),
            h1: Abklingen::starte(fs, COWBELL_ZEITEN[0] * d, g * 0.62),
            h2: Abklingen::starte(fs, COWBELL_ZEITEN[1] * d, g * 0.38),
            d,
        };
        for _ in 0..v {
            let c = z.bank.naechstes();
            let _ = z.bp.naechstes(c);
        }
        z
    }

    /// Innenwerte.
    pub fn innen(&self) -> Innen {
        Innen {
            huelle: self.h1.huelle().max(self.h2.huelle()),
            ..Innen::NICHTS
        }
    }

    #[inline]
    pub fn lebt(&self) -> bool {
        self.h1.lebt() || self.h2.lebt()
    }

    /// Live-Werte im Ausklang: Das Abklingen wirkt auf beide Huellen des klingenden Schlags; die Stimmung
    /// bleibt am Anschlag. Echtzeit-fest.
    pub fn setze_werte(&mut self, fs: f32, werte: &super::trommeln::Werte) {
        let neu = werte[2];
        if neu == self.d || !(neu > 0.0 && self.d > 0.0) {
            return;
        }
        self.h1
            .neue_zeit(fs, COWBELL_ZEITEN[0] * self.d, COWBELL_ZEITEN[0] * neu);
        self.h2
            .neue_zeit(fs, COWBELL_ZEITEN[1] * self.d, COWBELL_ZEITEN[1] * neu);
        self.d = neu;
    }

    #[inline]
    pub fn naechstes(&mut self) -> f32 {
        if !self.lebt() {
            return 0.0;
        }
        let c = self.bank.naechstes();
        self.bp.naechstes(c) * (self.h1.naechstes() + self.h2.naechstes())
    }

    pub fn saeubere(&mut self) {
        self.bp.saeubere();
    }
}
