//! Latenzfreie, allocationfreie DSP-Bausteine fuer sortierbare Schnitt-Inserts.
//!
//! Der Gruppenbus ruft diese Setter je Frame mit dem Wert einer Klangbahn und am Bahnende mit dem Basiswert
//! (`schnitt/gruppenbus.rs`). Hart gesetzt wäre das ein Klick in Render und Export, und bei einer Bahn je Frame ein
//! `tan()` oder `powf()`. Darum setzt ein Setter nur das Ziel eines [`Glaetter`]; die abgeleiteten Grössen folgen im
//! [`KONTROLLTAKT`] aus dem geglätteten Wert, das Make-up als reiner Faktor je Abtastwert. Ein Bahnende ist damit
//! eine Rampe, ohne dass der Gruppenbus etwas davon weiss.

use super::{Glaetter, Svf, SvfKoeffizienten, soft_clip};
use crate::projekt::effekt_parameter::{
    FilterEffektModus, FilterEffektParameter, KompressorEffektParameter, SaettigungsEffektParameter,
};

/// Wie oft ein gleitender Parameter seine abgeleiteten Grössen neu rechnet: alle acht Frames (bei 48 kHz alle
/// 0,17 ms). Je Abtastwert wäre jede Neuberechnung ein `tan()` oder `powf()`; seltener gäbe gröbere Stufen.
const KONTROLLTAKT: u32 = 8;

/// Die Zeitkonstante, mit der ein Parameter seinem Ziel folgt: zehn Millisekunden. Eine Bahn kommt damit um rund zehn
/// Millisekunden verzögert an, ein Sprung wird eine Rampe; je Kontrolltakt legt der Parameter höchstens 1,7 % seines
/// Restwegs zurück.
const TAU_PARAMETER_MS: f32 = 10.0;

/// Ein Glätter, der im Kontrolltakt geführt wird.
fn kontroll_glaetter(rate: f32, start: f32) -> Glaetter {
    Glaetter::neu(rate.max(1.0) / KONTROLLTAKT as f32, TAU_PARAMETER_MS, start)
}

/// Der Takt, in dem gleitende Parameter nachgezogen werden.
#[derive(Debug, Default)]
struct Kontrolltakt {
    rest: u32,
    gleitet: bool,
}

impl Kontrolltakt {
    /// Ob in diesem Frame nachgezogen wird. Ohne gleitenden Parameter nie; der erste Frame nach dem Einrasten zieht
    /// beim nächsten Gleiten sofort.
    #[inline]
    fn faellig(&mut self) -> bool {
        if !self.gleitet {
            return false;
        }
        if self.rest == 0 {
            self.rest = KONTROLLTAKT - 1;
            true
        } else {
            self.rest -= 1;
            false
        }
    }
}

pub(crate) struct InsertFilter {
    links: Svf,
    rechts: Svf,
    koeffizienten: SvfKoeffizienten,
    rate: f32,
    mode: FilterEffektModus,
    /// Die zuletzt gelieferten Werte — für die Frage, ob sich etwas ändert, und als exakter Endpunkt der Rampe.
    cutoff_hz: f64,
    resonance_q: f64,
    /// Die Grenzfrequenz als Exponent zur Basis zwei, geglättet: Frequenz wird in Oktaven gehört.
    cutoff_log2: Glaetter,
    guete: Glaetter,
    takt: Kontrolltakt,
}

impl InsertFilter {
    /// Die Koeffizienten zu Art, Rate, Grenzfrequenz und Güte — die eine Formel für Bau und Rampe.
    fn koeffizienten(mode: FilterEffektModus, rate: f32, cutoff: f32, q: f32) -> SvfKoeffizienten {
        let cutoff = cutoff.min(0.49 * rate);
        match mode {
            FilterEffektModus::Lowpass => SvfKoeffizienten::tiefpass(rate, cutoff, q),
            FilterEffektModus::Highpass => SvfKoeffizienten::hochpass(rate, cutoff, q),
            FilterEffektModus::Bandpass => SvfKoeffizienten::bandpass_normiert(rate, cutoff, q),
        }
    }

    pub(crate) fn neu(rate: u32, parameter: &FilterEffektParameter) -> Self {
        let rate = rate as f32;
        let cutoff = parameter.cutoff_hz as f32;
        let q = parameter.resonance_q as f32;
        Self {
            links: Svf::neu(),
            rechts: Svf::neu(),
            koeffizienten: Self::koeffizienten(parameter.mode, rate, cutoff, q),
            rate,
            mode: parameter.mode,
            cutoff_hz: parameter.cutoff_hz,
            resonance_q: parameter.resonance_q,
            cutoff_log2: kontroll_glaetter(rate, cutoff.max(1.0).log2()),
            guete: kontroll_glaetter(rate, q),
            takt: Kontrolltakt::default(),
        }
    }

    /// Setzt das Ziel von Grenzfrequenz oder Güte; der Filter gleitet im Kontrolltakt dorthin. Die
    /// Filterhistorie bleibt kontinuierlich, ersetzt werden nur die Koeffizienten.
    pub(crate) fn parameter(&mut self, name: &str, wert: f64) {
        match name {
            "cutoffHz" if self.cutoff_hz != wert => {
                self.cutoff_hz = wert;
                self.cutoff_log2.setze_ziel((wert as f32).max(1.0).log2());
            }
            "resonanceQ" if self.resonance_q != wert => {
                self.resonance_q = wert;
                self.guete.setze_ziel(wert as f32);
            }
            _ => return,
        }
        self.takt.gleitet = true;
    }

    /// Ein Kontrollschritt: beide Glätter einen Takt weiter, die Koeffizienten aus dem geglätteten Wert.
    ///
    /// Eingerastet ist der Endpunkt der gelieferte Wert selbst: `2^(log2 x)` träfe `x` nicht Bit für Bit, und nach
    /// der Rampe sollen die Koeffizienten genau die eines frischen Baus mit diesen Werten sein.
    #[inline]
    fn ziehe_nach(&mut self) {
        let log2 = self.cutoff_log2.naechstes();
        let q = self.guete.naechstes();
        let cutoff_steht = self.cutoff_log2.ruht();
        let cutoff = if cutoff_steht {
            self.cutoff_hz as f32
        } else {
            log2.exp2()
        };
        self.koeffizienten = Self::koeffizienten(self.mode, self.rate, cutoff, q);
        if cutoff_steht && self.guete.ruht() {
            self.takt.gleitet = false;
        }
    }

    #[inline]
    pub(crate) fn schritt(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        if self.takt.faellig() {
            self.ziehe_nach();
        }
        Svf::schritt_stereo(
            &mut self.links,
            &mut self.rechts,
            links,
            rechts,
            &self.koeffizienten,
            &self.koeffizienten,
        )
    }

    pub(crate) fn ruht(&self) -> bool {
        !self.takt.gleitet && self.links.ist_still() && self.rechts.ist_still()
    }

    #[inline]
    pub(crate) fn saeubere(&mut self) {
        self.links.saeubere();
        self.rechts.saeubere();
    }

    #[cfg(test)]
    pub(crate) fn test_zustand(&self) -> [f32; 4] {
        let [a, b] = self.links.werte();
        let [c, d] = self.rechts.werte();
        [a, b, c, d]
    }
}

/// Pegelausgleich der Wärme für 0 bis 24 dB Drive in Schritten von 1 dB: Ein Sinus mit Spitze 0,35 behält hinter der
/// Kennlinie seinen Effektivwert. Nachgerechnet in `der_ausgleich_der_waerme_ist_nachgerechnet`.
static WAERME_AUSGLEICH: [f32; 25] = [
    1.013788, 0.906774, 0.811819, 0.727677, 0.653248, 0.587568, 0.529804, 0.479243, 0.435295,
    0.397501, 0.365548, 0.339314, 0.318942, 0.304871, 0.295251, 0.287924, 0.282093, 0.277331,
    0.273373, 0.270041, 0.267207, 0.264778, 0.262685, 0.26087, 0.259292,
];

/// Der Rückgriff des Höhenausgleichs hinter dem Mittel zweier Nachbarn: Es nähme bei einem Viertel der Abtastrate 3 dB,
/// so bleiben es 0,3 dB, und bei einem Drittel 0,7 statt 6 dB.
const WAERME_HOEHEN: f32 = 0.6;

/// Die Kennlinie [`soft_clip`], gemittelt über den Weg von `u` nach `v`: Stammfunktions-Antialiasing erster Ordnung. Die
/// Stammfunktion ist `x²/2 − x⁴/27`, ab 1,5 `|x| − 0,5625`. Bis zur Kante geht die Teilung durch `v − u` auf; dahinter
/// stehen Zähler und Nenner aus Differenzen, die für sich genau sind.
#[inline]
fn gemittelt(u: f32, v: f32) -> f32 {
    let (a, b) = (u.clamp(-1.5, 1.5), v.clamp(-1.5, 1.5));
    let innen = (a + b) * (0.5 - (a * a + b * b) * (1.0 / 27.0));
    if (a == u && b == v) || a == b {
        return innen;
    }
    (innen * (b - a) + (v.abs() - b.abs()) - (u.abs() - a.abs())) / (v - u)
}

pub(crate) struct InsertSaturation {
    drive: f32,
    anteil: f32,
    drive_db: f64,
    /// Der Drive in dB, geglättet im Kontrolltakt.
    drive_glatt: Glaetter,
    takt: Kontrolltakt,
    /// Fassung 2: ohne Spiegel und mit gehaltenem Pegel.
    zwei: bool,
    /// Der Pegelausgleich zum Drive (nur Fassung 2).
    ausgleich: f32,
    /// Je Seite der letzte Wert vor der Kennlinie und der letzte hinter dem Höhenausgleich (nur Fassung 2).
    zustand: [[f32; 2]; 2],
}

impl InsertSaturation {
    /// Der Pegelausgleich bei `db`, linear zwischen den Tafelwerten.
    fn ausgleich_bei(db: f32) -> f32 {
        let pos = db.clamp(0.0, 24.0);
        let i = (pos as usize).min(23);
        let a = WAERME_AUSGLEICH.get(i).copied().unwrap_or(1.0);
        let b = WAERME_AUSGLEICH.get(i + 1).copied().unwrap_or(a);
        a + (b - a) * (pos - i as f32)
    }

    /// Drive und Anteil aus dB — die eine Formel für Bau und Rampe. Der Anteil beginnt bei 0 dB exakt bei null. So ist
    /// der Neutralpunkt bitgleich und der Knick bleibt fuer kleine Drives stetig.
    fn drive_und_anteil(drive_db: f32) -> (f32, f32) {
        let drive = 10.0f32.powf(drive_db / 20.0);
        (drive, (1.0 - 1.0 / drive).clamp(0.0, 1.0))
    }

    pub(crate) fn neu(rate: u32, parameter: &SaettigungsEffektParameter) -> Self {
        let (drive, anteil) = Self::drive_und_anteil(parameter.drive_db as f32);
        Self {
            drive,
            anteil,
            drive_db: parameter.drive_db,
            drive_glatt: kontroll_glaetter(rate as f32, parameter.drive_db as f32),
            takt: Kontrolltakt::default(),
            zwei: parameter.fassung == Some(2),
            ausgleich: Self::ausgleich_bei(parameter.drive_db as f32),
            zustand: [[0.0; 2]; 2],
        }
    }

    /// Setzt das Ziel des Drives; die Sättigung gleitet im Kontrolltakt dorthin.
    pub(crate) fn parameter(&mut self, name: &str, wert: f64) {
        if name == "driveDb" && self.drive_db != wert {
            self.drive_db = wert;
            self.drive_glatt.setze_ziel(wert as f32);
            self.takt.gleitet = true;
        }
    }

    #[inline]
    fn ziehe_nach(&mut self) {
        let db = self.drive_glatt.naechstes();
        (self.drive, self.anteil) = Self::drive_und_anteil(db);
        self.ausgleich = Self::ausgleich_bei(db);
        if self.drive_glatt.ruht() {
            self.takt.gleitet = false;
        }
    }

    /// Eine Seite in Fassung 2. Der trockene Anteil bleibt unverzögert.
    #[inline]
    fn sample_zwei(&self, [vor, hoch]: &mut [f32; 2], x: f32) -> f32 {
        let v = x * self.drive;
        *hoch = (1.0 + WAERME_HOEHEN) * gemittelt(*vor, v) - WAERME_HOEHEN * *hoch;
        *vor = v;
        if self.anteil == 0.0 {
            return x;
        }
        x + self.anteil * (self.ausgleich * *hoch - x)
    }

    #[inline]
    fn sample(&self, sample: f32) -> f32 {
        if self.anteil == 0.0 {
            return sample;
        }
        let driven = soft_clip(sample * self.drive);
        sample + self.anteil * (driven - sample)
    }

    #[inline]
    pub(crate) fn schritt(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        if self.takt.faellig() {
            self.ziehe_nach();
        }
        if self.zwei {
            let [mut l, mut r] = self.zustand;
            let aus = (
                self.sample_zwei(&mut l, links),
                self.sample_zwei(&mut r, rechts),
            );
            self.zustand = [l, r];
            return aus;
        }
        (self.sample(links), self.sample(rechts))
    }

    /// Ruht, solange kein Drive gleitet und in Fassung 2 nichts nachklingt.
    pub(crate) fn ruht(&self) -> bool {
        !self.takt.gleitet && self.zustand == [[0.0; 2]; 2]
    }

    /// Einmal je Block: Ausgeklungenes und alles, was keine Zahl ist, wird null.
    pub(crate) fn saeubere(&mut self) {
        for z in self.zustand.as_flattened_mut() {
            if !z.is_finite() || z.abs() < 1e-30 {
                *z = 0.0;
            }
        }
    }
}

/// `20 · log10(2)`, Dezibel je Verdopplung: `20 · log10(x) = DB_JE_OKTAVE · log2(x)`.
const DB_JE_OKTAVE: f32 = 20.0 * std::f32::consts::LOG10_2;
/// `log2(10) / 20`: `10^(dB/20) = 2^(dB · LOG2_10_DURCH_20)`.
const LOG2_10_DURCH_20: f32 = std::f32::consts::LOG2_10 / 20.0;

#[cfg(test)]
thread_local! {
    static KOMPRESSOR_HEISS: std::cell::Cell<u64> = const { std::cell::Cell::new(0) };
    static HUELLE_BEI_RATIO_EINS_EINFRIEREN: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Die Werte eines Kompressors, wie sie zuletzt gesetzt wurden. Die Bindung der
/// Sidechain trägt der Kanal (`verbinde_sidechain`).
#[derive(Debug, Clone, Copy)]
struct KompressorWerte {
    threshold_dbfs: f64,
    ratio: f64,
    attack_ms: f64,
    release_ms: f64,
    knee_db: f64,
    makeup_db: f64,
}

pub(crate) struct InsertCompressor {
    schwelle_db: f32,
    kniegroesse_db: f32,
    /// `0` heisst Ratio 1: kein Kompressor, nur das Make-up.
    steigung: f32,
    /// `steigung / (2 · Knie)`: der Faktor der Parabel im weichen Knie, 0 ohne Knie.
    knie_faktor: f32,
    /// Die Hülle, bis zu der nichts reduziert wird, linear: `10^((Schwelle − Knie/2)/20)`, beim Bau gerechnet.
    /// Darunter ist der Gain genau das Make-up, ohne Logarithmus und ohne Potenz.
    ruhe_bis: f32,
    attack: f32,
    release: f32,
    makeup: f32,
    huellkurve: f32,
    rate: f32,
    werte: KompressorWerte,
    /// Geglättet im Kontrolltakt: Schwelle und Knie in dB, und die Steigung statt der Ratio — die Reduktion ist
    /// linear in der Steigung, die Ratio dagegen wäre nahe 1 viel zu steil (von 1 auf 1,3 schon ein Viertel des
    /// Wegs zu Ratio 20).
    schwelle_glatt: Glaetter,
    knie_glatt: Glaetter,
    steigung_glatt: Glaetter,
    /// Das Make-up, linear und je Abtastwert geglättet: ein reiner Faktor, ohne `powf` im Takt und ohne Stufen.
    makeup_glatt: Glaetter,
    takt: Kontrolltakt,
}

impl InsertCompressor {
    #[cfg(test)]
    pub(crate) fn heisse_schritte() -> u64 {
        KOMPRESSOR_HEISS.with(std::cell::Cell::get)
    }
    /// Ruht die Hülle und gleitet nichts mehr.
    pub(crate) fn ruht(&self) -> bool {
        !self.takt.gleitet && self.huellkurve == 0.0
    }

    pub(crate) fn neu(rate: u32, parameter: &KompressorEffektParameter) -> Self {
        let rate = (rate as f32).max(1.0);
        let koeffizient = |millisekunden: f64| (-1.0 / (millisekunden as f32 * 0.001 * rate)).exp();
        let schwelle_db = parameter.threshold_dbfs as f32;
        let ratio = parameter.ratio as f32;
        let kniegroesse_db = parameter.knee_db as f32;
        let steigung = 1.0 - 1.0 / ratio;
        let makeup = 10.0f32.powf(parameter.makeup_db as f32 / 20.0);
        Self {
            schwelle_db,
            kniegroesse_db,
            steigung,
            knie_faktor: Self::knie_faktor(steigung, kniegroesse_db),
            ruhe_bis: Self::ruhe_bis(schwelle_db, kniegroesse_db),
            attack: koeffizient(parameter.attack_ms),
            release: koeffizient(parameter.release_ms),
            makeup,
            huellkurve: 0.0,
            rate,
            werte: KompressorWerte {
                threshold_dbfs: parameter.threshold_dbfs,
                ratio: parameter.ratio,
                attack_ms: parameter.attack_ms,
                release_ms: parameter.release_ms,
                knee_db: parameter.knee_db,
                makeup_db: parameter.makeup_db,
            },
            schwelle_glatt: kontroll_glaetter(rate, schwelle_db),
            knie_glatt: kontroll_glaetter(rate, kniegroesse_db),
            steigung_glatt: kontroll_glaetter(rate, steigung),
            makeup_glatt: Glaetter::neu(rate, TAU_PARAMETER_MS, makeup),
            takt: Kontrolltakt::default(),
        }
    }

    /// Die eine Formel für den Faktor der Parabel im weichen Knie — Bau und Rampe.
    #[inline]
    fn knie_faktor(steigung: f32, kniegroesse_db: f32) -> f32 {
        if kniegroesse_db == 0.0 {
            0.0
        } else {
            steigung / (2.0 * kniegroesse_db)
        }
    }

    /// Die eine Formel für die lineare Hülle, bis zu der nichts reduziert wird — Bau und Rampe.
    #[inline]
    fn ruhe_bis(schwelle_db: f32, kniegroesse_db: f32) -> f32 {
        10.0f32.powf((schwelle_db - 0.5 * kniegroesse_db) / 20.0)
    }

    /// Setzt das Ziel eines Parameters. Schwelle, Ratio, Knie und Make-up gleiten; Attack und Release sind
    /// Zeitkonstanten der Hülle — ihr Wechsel springt nicht im Ausgang, er ändert nur, wie schnell die Hülle folgt —
    /// und gelten sofort. Die Detektorhülle bleibt erhalten.
    pub(crate) fn parameter(&mut self, name: &str, wert: f64) {
        let w = &mut self.werte;
        match name {
            "thresholdDbfs" if w.threshold_dbfs != wert => {
                w.threshold_dbfs = wert;
                self.schwelle_glatt.setze_ziel(wert as f32);
            }
            "ratio" if w.ratio != wert => {
                w.ratio = wert;
                self.steigung_glatt.setze_ziel(1.0 - 1.0 / wert as f32);
            }
            "kneeDb" if w.knee_db != wert => {
                w.knee_db = wert;
                self.knie_glatt.setze_ziel(wert as f32);
            }
            "makeupDb" if w.makeup_db != wert => {
                w.makeup_db = wert;
                self.makeup_glatt
                    .setze_ziel(10.0f32.powf(wert as f32 / 20.0));
            }
            "attackMs" if w.attack_ms != wert => {
                w.attack_ms = wert;
                self.attack = (-1.0 / (wert as f32 * 0.001 * self.rate)).exp();
                return;
            }
            "releaseMs" if w.release_ms != wert => {
                w.release_ms = wert;
                self.release = (-1.0 / (wert as f32 * 0.001 * self.rate)).exp();
                return;
            }
            _ => return,
        }
        self.takt.gleitet = true;
    }

    /// Ein Kontrollschritt der Kennlinie: Schwelle, Knie und Steigung einen Takt weiter, die Vorberechnungen aus den
    /// geglätteten Werten. Eingerastet sind es die gelieferten Werte mit den Formeln des Baus.
    #[inline]
    fn ziehe_nach(&mut self) {
        self.schwelle_db = self.schwelle_glatt.naechstes();
        self.kniegroesse_db = self.knie_glatt.naechstes();
        self.steigung = self.steigung_glatt.naechstes();
        self.knie_faktor = Self::knie_faktor(self.steigung, self.kniegroesse_db);
        self.ruhe_bis = Self::ruhe_bis(self.schwelle_db, self.kniegroesse_db);
        if self.schwelle_glatt.ruht()
            && self.knie_glatt.ruht()
            && self.steigung_glatt.ruht()
            && self.makeup_glatt.ruht()
        {
            self.takt.gleitet = false;
        }
    }

    /// Der Pegel, den sein Fühler in diesem Augenblick sieht, in dBFS, mindestens −120: die Stelle auf der Kennlinie, an
    /// der er gerade arbeitet. Einmal je Block.
    pub(crate) fn fuehler_db(&self) -> f32 {
        (DB_JE_OKTAVE * self.huellkurve.log2()).max(-120.0)
    }

    #[inline]
    fn reduzierung_db(&self, pegel_db: f32) -> f32 {
        let ueber = pegel_db - self.schwelle_db;
        let halbes_knie = self.kniegroesse_db * 0.5;
        if self.kniegroesse_db == 0.0 || ueber >= halbes_knie {
            ueber.max(0.0) * self.steigung
        } else if ueber <= -halbes_knie {
            0.0
        } else {
            let x = ueber + halbes_knie;
            x * x * self.knie_faktor
        }
    }

    #[inline]
    pub(crate) fn schritt(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        self.schritt_mit_detektor(links, rechts, (links, rechts))
    }

    #[inline]
    pub(crate) fn schritt_mit_detektor(
        &mut self,
        links: f32,
        rechts: f32,
        key: (f32, f32),
    ) -> (f32, f32) {
        // Erst nachziehen, dann aussteigen: Sonst fröre eine Rampe, die von Ratio 1 aus beginnt, im frühen Ausstieg
        // ein. Das Make-up je Abtastwert, die Kennlinie im Kontrolltakt.
        if self.takt.gleitet {
            self.makeup = self.makeup_glatt.naechstes();
            if self.takt.faellig() {
                self.ziehe_nach();
            }
        }
        // `steigung == 0` ist Ratio 1 (`1 − 1/1` ist exakt null).
        if self.steigung == 0.0 {
            #[cfg(test)]
            let einfrieren = HUELLE_BEI_RATIO_EINS_EINFRIEREN.with(std::cell::Cell::get);
            #[cfg(not(test))]
            let einfrieren = false;
            if !self.takt.gleitet && !einfrieren {
                self.huellkurve = 0.0;
            }
            if self.makeup == 1.0 {
                return (links, rechts);
            }
            return (links * self.makeup, rechts * self.makeup);
        }
        let detektor = key.0.abs().max(key.1.abs());
        let rate = if detektor > self.huellkurve {
            self.attack
        } else {
            self.release
        };
        self.huellkurve = rate * self.huellkurve + (1.0 - rate) * detektor;
        // Denormal-Schutz: Im Ausklang fällt die Hülle mit dem Release-Faktor und bleibt sonst auf einem subnormalen Wert
        // stehen (in f32 nachgerechnet: 3,4e-44 nach 200 000 Nullen bei 1 ms Release), der jede weitere Rechnung verteuert,
        // obwohl längst Stille herrscht. Kein FTZ/DAZ, wie überall im Projekt.
        if self.huellkurve < 1.0e-30 {
            self.huellkurve = 0.0;
        }
        // Unter dem Knie wird nichts reduziert.
        if self.huellkurve <= self.ruhe_bis {
            return (links * self.makeup, rechts * self.makeup);
        }
        #[cfg(test)]
        KOMPRESSOR_HEISS.with(|c| c.set(c.get().saturating_add(1)));
        let pegel_db = DB_JE_OKTAVE * self.huellkurve.log2();
        let gain = (-self.reduzierung_db(pegel_db) * LOG2_10_DURCH_20).exp2() * self.makeup;
        (links * gain, rechts * gain)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f32::consts::TAU;

    fn peak_db(mode: FilterEffektModus, hz: f32) -> f32 {
        let parameter = FilterEffektParameter {
            mode,
            cutoff_hz: 1_000.0,
            resonance_q: std::f64::consts::FRAC_1_SQRT_2,
        };
        let mut filter = InsertFilter::neu(48_000, &parameter);
        let phase_step = TAU * hz / 48_000.0;
        let mut phase = 0.0f32;
        let mut peak = 0.0f32;
        for frame in 0..24_000 {
            let sample = phase.sin();
            let output = filter.schritt(sample, sample).0;
            if frame >= 12_000 {
                peak = peak.max(output.abs());
            }
            phase += phase_step;
        }
        20.0 * peak.log10()
    }

    #[test]
    fn filterinsert_misst_tief_und_hochpass_aus_dem_svf() {
        assert!(peak_db(FilterEffektModus::Lowpass, 100.0) > -1.0);
        assert!(peak_db(FilterEffektModus::Lowpass, 8_000.0) < -30.0);
        assert!(peak_db(FilterEffektModus::Highpass, 100.0) < -30.0);
        assert!(peak_db(FilterEffektModus::Highpass, 8_000.0) > -1.0);
    }

    fn waerme(drive_db: f64, fassung: Option<u8>) -> InsertSaturation {
        InsertSaturation::neu(48_000, &SaettigungsEffektParameter { drive_db, fassung })
    }

    #[test]
    fn der_ausgleich_der_waerme_ist_nachgerechnet() {
        let sinus = |i: usize| 0.35 * (std::f64::consts::TAU * i as f64 / 20_000.0).sin();
        let kennlinie = |v: f64| {
            if v.abs() >= 1.5 {
                v.signum()
            } else {
                v - 4.0 * v * v * v / 27.0
            }
        };
        let quadrat =
            |f: &dyn Fn(f64) -> f64| (0..20_000).map(|i| f(sinus(i)).powi(2)).sum::<f64>();
        for (db, tafel) in WAERME_AUSGLEICH.iter().enumerate() {
            let drive = 10f64.powf(db as f64 / 20.0);
            let soll = (quadrat(&|s| s) / quadrat(&|s| kennlinie(drive * s))).sqrt();
            assert!(
                (f64::from(*tafel) - soll).abs() < 2e-6,
                "{db} dB: {tafel} gegen {soll}"
            );
        }
    }

    /// Fassung 2 gegen Fassung 1: Derselbe Ton bleibt beim Aufdrehen gleich laut, und die Obertöne 11 und 13 eines
    /// Tons von 3530 Hz, die bei 48 kHz nach 9170 und 2110 Hz zurückspiegeln, liegen mindestens 12 dB tiefer.
    /// Kontrolle: Fassung 1 wird im selben Lauf über 6 dB lauter.
    #[test]
    fn die_neue_waerme_haelt_den_pegel_und_spiegelt_weniger() {
        const N: usize = 4_800;
        let lauf = |fassung| {
            let mut w = waerme(24.0, fassung);
            let y: Vec<f64> = (0..3 * N)
                .map(|n| {
                    let x = 0.35 * (std::f64::consts::TAU * 353.0 * n as f64 / N as f64).sin();
                    f64::from(w.schritt(x as f32, 0.0).0)
                })
                .skip(2 * N)
                .collect();
            let linie = |k: usize| {
                let (mut re, mut im) = (0.0, 0.0);
                for (n, v) in y.iter().enumerate() {
                    let p = std::f64::consts::TAU * ((k * n) % N) as f64 / N as f64;
                    re += v * p.cos();
                    im += v * p.sin();
                }
                (re * re + im * im).sqrt()
            };
            let pegel =
                (y.iter().map(|v| v * v).sum::<f64>() / N as f64 / (0.35f64 * 0.35 / 2.0)).sqrt();
            (
                20.0 * pegel.log10(),
                20.0 * ((linie(917) + linie(211)) / linie(353)).log10(),
            )
        };
        let (alt, neu) = (lauf(None), lauf(Some(2)));
        println!(
            "Waerme 24 dB: Pegel {:.1} / {:.1} dB, Spiegel {:.1} / {:.1} dB",
            alt.0, neu.0, alt.1, neu.1
        );
        assert!(neu.0.abs() < 1.0 && alt.0 > 6.0, "Pegel {alt:?} {neu:?}");
        assert!(neu.1 < alt.1 - 12.0, "Spiegel {alt:?} {neu:?}");
    }

    /// Fassung 2: neutral Bit für Bit, danach still und in Ruhe; ein kaputter Wert ist nach dem Räumen fort. Fassung 1
    /// steht ausgeschrieben für die fehlende.
    #[test]
    fn die_neue_waerme_ist_neutral_bitgleich_und_kommt_zur_ruhe() {
        let (mut neutral, mut an) = (waerme(0.0, Some(2)), waerme(18.0, Some(2)));
        let (mut eins, mut alt) = (waerme(18.0, Some(1)), waerme(18.0, None));
        for n in 0..4_800 {
            let x = 1.3 * (n as f32 * 0.21).sin();
            assert_eq!(neutral.schritt(x, -x), (x, -x));
            assert_eq!(eins.schritt(x, -x), alt.schritt(x, -x));
            let y = an.schritt(x, -x);
            assert!(y.0 == -y.1 && y.0.abs() < 1.5, "{y:?}");
        }
        assert!(alt.ruht() && !an.ruht());
        let _ = an.schritt(f32::NAN, f32::INFINITY);
        an.saeubere();
        for _ in 0..200 {
            let _ = an.schritt(0.0, 0.0);
        }
        an.saeubere();
        assert!(an.ruht() && an.schritt(0.0, 0.0) == (0.0, 0.0));
    }

    #[test]
    fn saettigung_ist_bei_null_bitgleich_und_drive_ist_stetig() {
        let mut neutral = waerme(0.0, None);
        let mut leicht = waerme(0.001, None);
        for sample in [-1.5, -0.7, -0.125, 0.0, 0.125, 0.7, 1.5] {
            assert_eq!(
                neutral.schritt(sample, -sample).0.to_bits(),
                sample.to_bits()
            );
            assert_eq!(
                neutral.schritt(sample, -sample).1.to_bits(),
                (-sample).to_bits()
            );
            assert!((leicht.schritt(sample, 0.0).0 - sample).abs() < 0.001);
        }
        let mut stark = waerme(18.0, None);
        assert!(stark.schritt(2.0, -2.0).0 < 2.0);
        assert_eq!(stark.schritt(0.25, 0.0).1.to_bits(), 0.0f32.to_bits());
    }

    #[test]
    fn saettigung_erzeugt_am_sinus_messbare_dritte_oberschwingung() {
        const FRAMES: usize = 24_000;
        const GRUNDTON: usize = 500;
        let mut saettigung = waerme(18.0, None);
        let mut grundton = 0.0f64;
        let mut dritte_oberschwingung = 0.0f64;
        let mut stereo_unabhaengig = true;
        for frame in 0..FRAMES {
            let phase = std::f64::consts::TAU * GRUNDTON as f64 * frame as f64 / FRAMES as f64;
            let input_links = (0.35 * phase.sin()) as f32;
            let input_rechts = (0.23 * (phase + 0.4).sin()) as f32;
            let (links, rechts) = saettigung.schritt(input_links, input_rechts);
            grundton += f64::from(links) * phase.sin();
            dritte_oberschwingung += f64::from(links) * (3.0 * phase).sin();
            let links_solo = saettigung.schritt(input_links, 0.0).0;
            let rechts_solo = saettigung.schritt(0.0, input_rechts).1;
            stereo_unabhaengig &= links.to_bits() == links_solo.to_bits()
                && rechts.to_bits() == rechts_solo.to_bits();
        }
        let grundton = 2.0 * grundton / FRAMES as f64;
        let dritte_oberschwingung = 2.0 * dritte_oberschwingung / FRAMES as f64;
        assert!(grundton > 0.35, "der Grundton muss erhalten bleiben");
        assert!(
            dritte_oberschwingung.abs() > 0.01,
            "der Clip muss Obertoene erzeugen"
        );
        assert!(
            stereo_unabhaengig,
            "die Kanaele werden unabhaengig verarbeitet"
        );
    }

    #[test]
    fn kompressor_ist_neutral_bei_ratio_eins_und_verknuepft_den_stereo_detektor() {
        let basis = KompressorEffektParameter {
            sidechain_track_id: None,
            threshold_dbfs: -18.0,
            ratio: 1.0,
            attack_ms: 10.0,
            release_ms: 100.0,
            knee_db: 6.0,
            makeup_db: 0.0,
        };
        let mut neutral = InsertCompressor::neu(48_000, &basis);
        for (l, r) in [(0.5, -0.25), (0.0, -0.0), (-1.5, 0.125)] {
            let output = neutral.schritt(l, r);
            assert_eq!(
                (output.0.to_bits(), output.1.to_bits()),
                (l.to_bits(), r.to_bits())
            );
        }

        let mut parameter = basis;
        parameter.ratio = 8.0;
        parameter.attack_ms = 0.1;
        parameter.release_ms = 2000.0;
        let mut linked = InsertCompressor::neu(48_000, &parameter);
        let mut solo = InsertCompressor::neu(48_000, &parameter);
        for _ in 0..1000 {
            linked.schritt(1.0, 0.0);
            solo.schritt(0.0, 0.0);
        }
        let linked_right = linked.schritt(0.0, 0.1).1;
        let solo_right = solo.schritt(0.0, 0.1).1;
        assert!(linked_right < solo_right * 0.5);
    }

    #[test]
    fn kompressor_klangbahn_erhaelt_huelle_und_erneuert_vorberechnungen() {
        let basis = KompressorEffektParameter {
            sidechain_track_id: Some(crate::projekt::ObjectId("track:key".into())),
            threshold_dbfs: -18.0,
            ratio: 4.0,
            attack_ms: 0.1,
            release_ms: 100.0,
            knee_db: 6.0,
            makeup_db: 0.0,
        };
        assert!(
            !std::mem::needs_drop::<InsertCompressor>(),
            "der Kompressor trägt ein Heapfeld"
        );
        for (name, wert) in [
            ("thresholdDbfs", -40.0),
            ("ratio", 16.0),
            ("kneeDb", 0.0),
            ("kneeDb", 24.0),
            ("makeupDb", 9.0),
        ] {
            let mut gefahren = InsertCompressor::neu(48_000, &basis);
            for _ in 0..100 {
                gefahren.schritt_mit_detektor(0.1, -0.05, (0.5, 0.0));
            }
            let huelle = gefahren.huellkurve;
            assert!(huelle > 0.0);
            gefahren.parameter(name, wert);
            assert_eq!(
                gefahren.huellkurve, huelle,
                "{name}: keine Zustandsloeschung"
            );
            let mut parameter = basis.clone();
            match name {
                "thresholdDbfs" => parameter.threshold_dbfs = wert,
                "ratio" => parameter.ratio = wert,
                "kneeDb" => parameter.knee_db = wert,
                "makeupDb" => parameter.makeup_db = wert,
                _ => unreachable!(),
            }
            // Der Parameter gleitet. Nach der Rampe (zehn Zeitkonstanten und mehr) stehen die Vorberechnungen Bit
            // für Bit dort, wo ein frischer Bau mit den neuen Werten sie hätte.
            for _ in 0..12_000 {
                gefahren.schritt_mit_detektor(0.1, -0.05, (0.1, 0.0));
            }
            let mut referenz = InsertCompressor::neu(48_000, &parameter);
            assert!(
                !gefahren.takt.gleitet,
                "{name}: die Rampe ist nicht eingerastet"
            );
            for (feld, a, b) in [
                ("Schwelle", gefahren.schwelle_db, referenz.schwelle_db),
                ("Knie", gefahren.kniegroesse_db, referenz.kniegroesse_db),
                ("Steigung", gefahren.steigung, referenz.steigung),
                ("Kniefaktor", gefahren.knie_faktor, referenz.knie_faktor),
                ("Ruhegrenze", gefahren.ruhe_bis, referenz.ruhe_bis),
                ("Make-up", gefahren.makeup, referenz.makeup),
            ] {
                assert_eq!(
                    a.to_bits(),
                    b.to_bits(),
                    "{name}={wert}: {feld} {a} statt {b}"
                );
            }
            // Frischer Aufbau mit neuen Parametern und derselben laufenden Huelle.
            referenz.huellkurve = gefahren.huellkurve;
            for frame in 0..4_800 {
                let key = if frame < 2_400 { 0.1 } else { 0.5 };
                assert_eq!(
                    gefahren.schritt_mit_detektor(0.1, -0.05, (key, 0.0)),
                    referenz.schritt_mit_detektor(0.1, -0.05, (key, 0.0)),
                    "{name}={wert}, Frame {frame}"
                );
            }
        }
    }

    #[test]
    fn kompressor_knie_attack_und_release_wirken_auf_den_verlauf() {
        let mut hard = KompressorEffektParameter {
            sidechain_track_id: None,
            threshold_dbfs: -20.0,
            ratio: 4.0,
            attack_ms: 0.1,
            release_ms: 100.0,
            knee_db: 0.0,
            makeup_db: 0.0,
        };
        let mut weich = hard.clone();
        weich.knee_db = 12.0;
        let harter_kompressor = InsertCompressor::neu(48_000, &hard);
        let weicher_kompressor = InsertCompressor::neu(48_000, &weich);
        let erwartete_werte = [
            (-28.0, 0.0, 0.0),
            (-26.0, 0.0, 0.0),
            (-20.0, 0.0, 1.125),
            (-14.0, 4.5, 4.5),
            (-8.0, 9.0, 9.0),
        ];
        for (pegel_db, hart_db, weich_db) in erwartete_werte {
            let gemessen_hart = harter_kompressor.reduzierung_db(pegel_db);
            let gemessen_weich = weicher_kompressor.reduzierung_db(pegel_db);
            assert!(
                (gemessen_hart - hart_db).abs() < 1.0e-4,
                "hart bei {pegel_db} dBFS"
            );
            assert!(
                (gemessen_weich - weich_db).abs() < 1.0e-4,
                "weich bei {pegel_db} dBFS"
            );
        }

        hard.knee_db = 0.0;
        hard.attack_ms = 0.1;
        let langsam = KompressorEffektParameter {
            attack_ms: 200.0,
            ..hard.clone()
        };
        let mut schnell = InsertCompressor::neu(48_000, &hard);
        let mut langsam = InsertCompressor::neu(48_000, &langsam);
        for _ in 0..12 {
            schnell.schritt(1.0, 1.0);
            langsam.schritt(1.0, 1.0);
        }
        let schneller_ausgang = schnell.schritt(1.0, 1.0).0;
        let langsamer_ausgang = langsam.schritt(1.0, 1.0).0;
        assert!(
            schneller_ausgang < langsamer_ausgang,
            "Attack wirkt auf kurze Transienten"
        );

        hard.attack_ms = 0.1;
        hard.release_ms = 1.0;
        let langsam_release = KompressorEffektParameter {
            release_ms: 2_000.0,
            ..hard.clone()
        };
        let mut schnell = InsertCompressor::neu(48_000, &hard);
        let mut langsam = InsertCompressor::neu(48_000, &langsam_release);
        for _ in 0..1000 {
            schnell.schritt(1.0, 1.0);
            langsam.schritt(1.0, 1.0);
        }
        let mut schneller_ausgang = 0.0;
        let mut langsamer_ausgang = 0.0;
        for _ in 0..48 {
            schneller_ausgang = schnell.schritt(0.2, 0.2).0;
            langsamer_ausgang = langsam.schritt(0.2, 0.2).0;
        }
        assert!(
            schneller_ausgang > langsamer_ausgang,
            "Release stellt den Gain-Verlauf wieder her"
        );
    }

    /// Kein subnormaler Zustand nach dem Ausklingen, nach dem Muster von `eq.rs` (`klingt_sauber_auf_null_aus`):
    /// Impuls, 200 000 Nullen, einmal säubern.
    #[test]
    fn filterinsert_klingt_sauber_auf_null_aus() {
        let mut vorher_subnormal = 0usize;
        for mode in [
            FilterEffektModus::Lowpass,
            FilterEffektModus::Highpass,
            FilterEffektModus::Bandpass,
        ] {
            for cutoff_hz in [20.0, 1_000.0] {
                let mut filter = InsertFilter::neu(
                    48_000,
                    &FilterEffektParameter {
                        mode,
                        cutoff_hz,
                        resonance_q: std::f64::consts::FRAC_1_SQRT_2,
                    },
                );
                let _ = filter.schritt(1.0, -1.0);
                for _ in 0..200_000 {
                    let _ = filter.schritt(0.0, 0.0);
                }
                if filter.test_zustand().iter().any(|z| z.is_subnormal()) {
                    vorher_subnormal += 1;
                }
                filter.saeubere();
                for wert in filter.test_zustand() {
                    assert!(
                        !wert.is_subnormal(),
                        "{mode:?} bei {cutoff_hz} Hz: subnormaler Zustand {wert:e}"
                    );
                }
                let (links, rechts) = filter.schritt(0.0, 0.0);
                for y in [links, rechts] {
                    assert!(
                        !y.is_subnormal(),
                        "{mode:?} bei {cutoff_hz} Hz: subnormale Ausgabe {y:e}"
                    );
                    assert!(
                        y.abs() < 1e-6,
                        "{mode:?} bei {cutoff_hz} Hz: nicht ausgeklungen {y:e}"
                    );
                }
            }
        }
        assert!(
            vorher_subnormal > 0,
            "Kontrolle: kein Fall stand vor dem Säubern subnormal — der Test misst nichts"
        );
    }

    /// Die Hülle des Kompressors fällt im Ausklang nicht in den subnormalen Bereich.
    #[test]
    fn kompressor_huelle_klingt_sauber_auf_null_aus() {
        for release_ms in [1.0, 5.0] {
            let mut kompressor = InsertCompressor::neu(
                48_000,
                &KompressorEffektParameter {
                    sidechain_track_id: None,
                    threshold_dbfs: -24.0,
                    ratio: 4.0,
                    attack_ms: 0.1,
                    release_ms,
                    knee_db: 6.0,
                    makeup_db: 0.0,
                },
            );
            let _ = kompressor.schritt(1.0, -1.0);
            for _ in 0..200_000 {
                let _ = kompressor.schritt(0.0, 0.0);
            }
            assert!(
                !kompressor.huellkurve.is_subnormal(),
                "Release {release_ms} ms: subnormale Hülle {:e}",
                kompressor.huellkurve
            );
            assert_eq!(
                kompressor.huellkurve, 0.0,
                "Release {release_ms} ms: die Hülle rastet auf null"
            );
            let (links, rechts) = kompressor.schritt(0.0, 0.0);
            assert!(!links.is_subnormal() && !rechts.is_subnormal());
        }
    }

    /// Die ausgeschriebene Rechnung (`log10` und `powf` je Abtastwert) — die Referenz für den Test darunter.
    fn gain_vorher(kompressor: &InsertCompressor, huelle: f32) -> f32 {
        let pegel_db = if huelle > 1.0e-20 {
            20.0 * huelle.log10()
        } else {
            -400.0
        };
        10.0f32.powf(-kompressor.reduzierung_db(pegel_db) / 20.0) * kompressor.makeup
    }

    #[test]
    fn kompressor_rechnet_unter_dem_knie_ohne_potenz_und_darueber_wie_vorher() {
        let mut unter = 0usize;
        let mut ueber = 0usize;
        for (threshold_dbfs, knee_db, ratio, makeup_db) in [
            (-12.0, 6.0, 4.0, 0.0),
            (-30.0, 0.0, 20.0, 6.0),
            (-20.0, 12.0, 2.0, -3.0),
        ] {
            let mut kompressor = InsertCompressor::neu(
                48_000,
                &KompressorEffektParameter {
                    sidechain_track_id: None,
                    threshold_dbfs,
                    ratio,
                    attack_ms: 0.1,
                    release_ms: 50.0,
                    knee_db,
                    makeup_db,
                },
            );
            for i in 0..4_800 {
                let x = 0.001 * 1_000.0f32.powf(i as f32 / 4_800.0) * (i as f32 * 0.05).sin();
                let (links, rechts) = kompressor.schritt(x, -x);
                if kompressor.huellkurve <= kompressor.ruhe_bis {
                    assert_eq!(
                        (links.to_bits(), rechts.to_bits()),
                        (
                            (x * kompressor.makeup).to_bits(),
                            (-x * kompressor.makeup).to_bits()
                        ),
                        "Schwelle {threshold_dbfs}, Knie {knee_db}: unter dem Knie nur Make-up (Abtastwert {i})"
                    );
                    unter += 1;
                } else {
                    let soll = x * gain_vorher(&kompressor, kompressor.huellkurve);
                    assert!(
                        (links - soll).abs() <= 1e-5 * soll.abs() + 1e-9,
                        "Schwelle {threshold_dbfs}, Knie {knee_db}, Abtastwert {i}: {links} statt {soll}"
                    );
                    ueber += 1;
                }
            }
        }
        assert!(
            unter > 1_000 && ueber > 1_000,
            "beide Wege müssen gefahren sein: {unter} unter, {ueber} über dem Knie"
        );
    }

    /// Der Eingang der Sprungproben: 0,5 Gleichspannung und ein leiser 30-Hz-Sinus — ruhig genug, dass sein grösster
    /// eigener Schritt (rund 2e-4) neben der Schwelle nicht zählt, und laut genug, dass der Kompressor arbeitet.
    fn sprung_eingang(n: usize) -> f32 {
        0.5 + 0.05 * (std::f32::consts::TAU * 30.0 * n as f32 / 48_000.0).sin()
    }

    /// Grösster Schritt zwischen zwei Ausgangswerten nach einem Parametersprung bei Frame 24 000.
    fn sprungprobe(
        glatt: &mut dyn FnMut(usize) -> f32,
        sofort: &mut dyn FnMut(usize) -> f32,
        y_vorher: f32,
    ) -> (f32, f32) {
        let (mut g_vor, mut s_vor) = (y_vorher, y_vorher);
        let (mut g_max, mut s_max) = (0.0f32, 0.0f32);
        for n in 24_000..36_000 {
            let g = glatt(n);
            g_max = g_max.max((g - g_vor).abs());
            g_vor = g;
            let s = sofort(n);
            s_max = s_max.max((s - s_vor).abs());
            s_vor = s;
        }
        (g_max, s_max)
    }

    fn sprung_kompressor(start: &KompressorEffektParameter, name: &str, wert: f64) -> (f32, f32) {
        let mut ziel = start.clone();
        match name {
            "thresholdDbfs" => ziel.threshold_dbfs = wert,
            "ratio" => ziel.ratio = wert,
            "kneeDb" => ziel.knee_db = wert,
            "makeupDb" => ziel.makeup_db = wert,
            _ => unreachable!(),
        }
        let mut glatt = InsertCompressor::neu(48_000, start);
        let mut y = 0.0;
        for n in 0..24_000 {
            y = glatt.schritt(sprung_eingang(n), sprung_eingang(n)).0;
        }
        let mut sofort = InsertCompressor::neu(48_000, &ziel);
        sofort.huellkurve = glatt.huellkurve;
        glatt.parameter(name, wert);
        sprungprobe(
            &mut |n| glatt.schritt(sprung_eingang(n), sprung_eingang(n)).0,
            &mut |n| sofort.schritt(sprung_eingang(n), sprung_eingang(n)).0,
            y,
        )
    }

    /// Ein Parametersprung springt nicht im Ausgang. Schwelle, Ratio, Knie und Make-up des Kompressors und der Drive
    /// der Sättigung, je ein grosser Sprung unter Ton: Kein Schritt zwischen zwei Abtastwerten ist grösser als 0,03
    /// (−30 dBFS).
    #[test]
    fn parametersprung_springt_nicht_im_ausgang() {
        const SCHWELLE: f32 = 0.03;
        let kompressor = |threshold_dbfs, ratio, knee_db| KompressorEffektParameter {
            sidechain_track_id: None,
            threshold_dbfs,
            ratio,
            attack_ms: 0.1,
            release_ms: 100.0,
            knee_db,
            makeup_db: 0.0,
        };
        let mut faelle = Vec::new();
        for (start, name, wert) in [
            (kompressor(-12.0, 4.0, 6.0), "thresholdDbfs", -40.0),
            (kompressor(-30.0, 2.0, 6.0), "ratio", 20.0),
            (kompressor(-6.0, 4.0, 0.0), "kneeDb", 24.0),
            (kompressor(-12.0, 4.0, 6.0), "makeupDb", 12.0),
        ] {
            let (glatt, sofort) = sprung_kompressor(&start, name, wert);
            faelle.push((name, glatt, sofort));
        }
        let mut glatt = waerme(0.0, None);
        let mut y = 0.0;
        for n in 0..24_000 {
            y = glatt.schritt(sprung_eingang(n), sprung_eingang(n)).0;
        }
        let mut sofort = waerme(24.0, None);
        glatt.parameter("driveDb", 24.0);
        let (g, s) = sprungprobe(
            &mut |n| glatt.schritt(sprung_eingang(n), sprung_eingang(n)).0,
            &mut |n| sofort.schritt(sprung_eingang(n), sprung_eingang(n)).0,
            y,
        );
        faelle.push(("driveDb", g, s));
        let (mut glatt, mut sofort) = (waerme(0.0, Some(2)), waerme(24.0, Some(2)));
        for n in 0..24_000 {
            y = glatt.schritt(sprung_eingang(n), sprung_eingang(n)).0;
        }
        glatt.parameter("driveDb", 24.0);
        let (g, _) = sprungprobe(
            &mut |n| glatt.schritt(sprung_eingang(n), sprung_eingang(n)).0,
            &mut |n| sofort.schritt(sprung_eingang(n), sprung_eingang(n)).0,
            y,
        );
        assert!(
            g < SCHWELLE,
            "driveDb in Fassung 2: grösster Schritt {g} über {SCHWELLE}"
        );
        for (name, glatt, sofort) in faelle {
            eprintln!("{name}: grösster Schritt geglättet {glatt:.5}, sofort {sofort:.5}");
            assert!(
                glatt < SCHWELLE,
                "{name}: grösster Schritt {glatt} über {SCHWELLE}"
            );
            assert!(
                sofort > SCHWELLE,
                "Kontrolle {name}: die sofortige Übernahme sprang nur um {sofort}"
            );
        }
    }

    /// Am Filter: Grenzfrequenz und Güte gleiten im Kontrolltakt und rasten Bit für Bit ein. Der erste Kontrolltakt nach
    /// dem Setzen bewegt die Koeffizienten, aber nicht bis ans Ziel; nach der Rampe sind sie genau die eines frischen
    /// Baus mit den neuen Werten. (Ein Ausgangssprung lässt sich am Filter schlecht als Kontrolle messen: Der TPT-SVF
    /// hält seinen Zustand stetig, und ein schneller Sinus hat eigene Schritte über jeder brauchbaren Schwelle — darum
    /// hier die Koeffizienten selbst.)
    #[test]
    fn filterparameter_gleiten_und_rasten_bitgleich_ein() {
        let q = std::f64::consts::FRAC_1_SQRT_2;
        for (mode, start_hz, start_q, name, wert) in [
            (FilterEffektModus::Lowpass, 20_000.0, q, "cutoffHz", 200.0),
            (FilterEffektModus::Highpass, 50.0, q, "cutoffHz", 5_000.0),
            (FilterEffektModus::Bandpass, 1_000.0, 0.5, "resonanceQ", 4.0),
        ] {
            let start = FilterEffektParameter {
                mode,
                cutoff_hz: start_hz,
                resonance_q: start_q,
            };
            let mut ziel = start.clone();
            match name {
                "cutoffHz" => ziel.cutoff_hz = wert,
                _ => ziel.resonance_q = wert,
            }
            let mut f = InsertFilter::neu(48_000, &start);
            let vorher = format!("{:?}", f.koeffizienten);
            let am_ziel = format!("{:?}", InsertFilter::neu(48_000, &ziel).koeffizienten);
            assert_ne!(
                vorher, am_ziel,
                "Kontrolle: Start und Ziel unterscheiden sich"
            );
            f.parameter(name, wert);
            let _ = f.schritt(0.1, 0.1);
            let erster = format!("{:?}", f.koeffizienten);
            assert_ne!(
                erster, vorher,
                "{name}: der erste Kontrolltakt bewegt nichts"
            );
            assert_ne!(
                erster, am_ziel,
                "{name}: der erste Kontrolltakt springt ans Ziel"
            );
            assert!(!f.ruht(), "{name}: ein gleitender Filter hält wach");
            for _ in 0..12_000 {
                let _ = f.schritt(0.1, 0.1);
            }
            assert!(!f.takt.gleitet, "{name}: die Rampe ist nicht eingerastet");
            assert_eq!(
                format!("{:?}", f.koeffizienten),
                am_ziel,
                "{name}: nicht bitgleich eingerastet"
            );
        }
    }

    /// Dasselbe am Signal: Auch der Rückfall einer Bahn auf ihren Basiswert gleitet.
    /// Zwei identisch eingeschwungene Filter unterscheiden sich nur darin, ob der neue
    /// Wert durch den Setter oder sofort in die Koeffizienten gelangt.
    #[test]
    fn filter_sprung_und_bahnende_bleiben_unter_der_signalschwelle() {
        const SCHWELLE: f32 = 0.03;
        for (name, start_hz, start_q, ziel_hz, ziel_q) in [
            ("cutoffHz", 20_000.0, 0.707, 200.0, 0.707),
            ("resonanceQ", 110.0, 0.5, 110.0, 4.0),
        ] {
            let basis = FilterEffektParameter {
                mode: FilterEffektModus::Lowpass,
                cutoff_hz: start_hz,
                resonance_q: start_q,
            };
            let mut glatt = InsertFilter::neu(48_000, &basis);
            let mut sofort = InsertFilter::neu(48_000, &basis);
            let input = |n: usize| 0.2 * (TAU * 110.0 * n as f32 / 48_000.0).sin();
            let mut vorher = 0.0;
            for n in 0..24_109 {
                vorher = glatt.schritt(input(n), input(n)).0;
                sofort.schritt(input(n), input(n));
            }
            let (mut g_vor, mut s_vor) = (vorher, vorher);
            let (mut g_max, mut s_max) = (0.0f32, 0.0f32);
            for (beginn, hz, q) in [(24_109, ziel_hz, ziel_q), (36_109, start_hz, start_q)] {
                glatt.parameter(name, if name == "cutoffHz" { hz } else { q });
                sofort.koeffizienten =
                    InsertFilter::koeffizienten(basis.mode, 48_000.0, hz as f32, q as f32);
                for n in beginn..beginn + 12_000 {
                    let g = glatt.schritt(input(n), input(n)).0;
                    let s = sofort.schritt(input(n), input(n)).0;
                    assert!(g.is_finite() && s.is_finite());
                    g_max = g_max.max((g - g_vor).abs());
                    s_max = s_max.max((s - s_vor).abs());
                    g_vor = g;
                    s_vor = s;
                }
            }
            eprintln!("Filter {name}: glatt={g_max:e} sofort={s_max:e}");
            assert!(g_max < SCHWELLE, "{name}: {g_max} über {SCHWELLE}");
            // Nicht jeder SVF-Parametersprung erzeugt eine Stufe; die feste
            // Ausgangsschwelle gilt auch für solche zustandsstetigen Fälle.
        }
    }

    /// Ohne Setter ändert sich nichts: Ein Baustein, dessen Parameter nie gesetzt werden — der Live-Callback —, rechnet
    /// Bit für Bit wie ein frisch gebauter, und `ruht` folgt allein seinem Zustand. Und ein Setter mit dem Wert, der
    /// schon gilt, startet keine Rampe.
    #[test]
    fn ohne_neuen_wert_gleitet_nichts() {
        let parameter = KompressorEffektParameter {
            sidechain_track_id: None,
            threshold_dbfs: -20.0,
            ratio: 4.0,
            attack_ms: 1.0,
            release_ms: 50.0,
            knee_db: 6.0,
            makeup_db: 3.0,
        };
        let mut a = InsertCompressor::neu(48_000, &parameter);
        let mut b = InsertCompressor::neu(48_000, &parameter);
        b.parameter("ratio", 4.0);
        b.parameter("makeupDb", 3.0);
        assert!(!b.takt.gleitet, "derselbe Wert startet eine Rampe");
        for n in 0..4_800 {
            let x = sprung_eingang(n) * if n % 960 < 480 { 1.0 } else { 0.1 };
            assert_eq!(a.schritt(x, -x), b.schritt(x, -x), "Frame {n}");
        }
        let mut f = InsertFilter::neu(
            48_000,
            &FilterEffektParameter {
                mode: FilterEffektModus::Lowpass,
                cutoff_hz: 800.0,
                resonance_q: 1.0,
            },
        );
        f.parameter("cutoffHz", 800.0);
        f.parameter("resonanceQ", 1.0);
        assert!(!f.takt.gleitet && f.ruht());
        let mut s = waerme(6.0, None);
        s.parameter("driveDb", 6.0);
        assert!(s.ruht());
    }

    /// Unter Ton (laut genug, dass die Hülle steht) gleitet die Ratio von 4 auf 1, danach kommt Stille. `ruht()` wird
    /// wahr, und die Hülle steht auf null wie bei einem frisch gebauten Kompressor mit Ratio 1 — dessen Ausgang ist
    /// danach Bit für Bit derselbe. Kontrolle (Hülle eingefroren): `ruht()` bleibt falsch.
    #[test]
    fn kompressor_findet_nach_ratio_eins_in_die_ruhe() {
        let laut = KompressorEffektParameter {
            sidechain_track_id: None,
            threshold_dbfs: -30.0,
            ratio: 4.0,
            attack_ms: 1.0,
            release_ms: 50.0,
            knee_db: 6.0,
            makeup_db: 0.0,
        };
        for gegenprobe in [false, true] {
            HUELLE_BEI_RATIO_EINS_EINFRIEREN.with(|c| c.set(gegenprobe));
            let mut k = InsertCompressor::neu(48_000, &laut);
            for n in 0..9_600 {
                let _ = k.schritt(sprung_eingang(n), -sprung_eingang(n));
            }
            assert!(k.huellkurve > 0.0, "die Hülle steht unter Ton");
            k.parameter("ratio", 1.0);
            for n in 9_600..19_200 {
                let _ = k.schritt(sprung_eingang(n), -sprung_eingang(n));
            }
            assert!(!k.takt.gleitet, "die Ratio ist auf 1 eingerastet");
            for _ in 0..48_000 {
                let _ = k.schritt(0.0, 0.0);
            }
            if gegenprobe {
                assert!(
                    !k.ruht(),
                    "Kontrolle: mit eingefrorener Hülle ruht der Kompressor nie"
                );
            } else {
                assert!(k.ruht(), "nach Ratio 1 und Stille ruht der Kompressor");
                let mut frisch = InsertCompressor::neu(
                    48_000,
                    &KompressorEffektParameter {
                        ratio: 1.0,
                        ..laut.clone()
                    },
                );
                for n in 0..4_800 {
                    let x = sprung_eingang(n);
                    assert_eq!(k.schritt(x, -x), frisch.schritt(x, -x), "Frame {n}");
                }
            }
        }
        HUELLE_BEI_RATIO_EINS_EINFRIEREN.with(|c| c.set(false));
    }
}
