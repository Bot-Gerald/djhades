//! Drum-Stimmen und synthetische Percussion.
//!
//! Echtzeit-Zone.
//!
//! Synthetisiert, nicht gesampelt — dann gibt es nichts zu laden, nichts zu
//! lizenzieren und nichts, was im Callback auf eine Datei warten könnte.
//!
//! Beim erneuten Anschlag wird nur die Hüllkurve neu gestartet, nicht der
//! Oszillator.

use crate::audio::dsp::{Svf, SvfKoeffizienten};

/// Grundlautstärke einer Stimme.
///
/// Acht Stimmen mit Faktor eins summieren sich auf 18 dB über Vollaussteuerung. Ein
/// knappes Viertel je Stimme lässt Luft für dichte Muster.
const STIMM_GAIN: f32 = 0.25;

/// Kleine, kopierbare Klangformung fuer die festen Stimmenzustaende.
///
/// Die trockene Stellung ist ein bitgleicher Bypass. Laufende Aenderungen fahren
/// mit 5 ms Zeitkonstante nach; in Ruhe darf das Ziel sofort stehen.
#[derive(Debug, Clone, Copy)]
pub(super) struct Druck {
    wert: f32,
    ziel: f32,
    koeffizient: f32,
}

impl Druck {
    pub(super) fn neu(abtastrate: f32) -> Self {
        Self {
            wert: 0.0,
            ziel: 0.0,
            koeffizient: 1.0 - (-1.0 / (0.005 * abtastrate)).exp(),
        }
    }

    pub(super) fn setze(&mut self, wert: f32, ruht: bool) {
        if !wert.is_finite() {
            return;
        }
        self.ziel = wert.clamp(0.0, 1.0);
        if ruht {
            self.wert = self.ziel;
        }
    }

    #[inline]
    pub(super) fn forme(&mut self, x: f32) -> f32 {
        if self.wert != self.ziel {
            self.wert += (self.ziel - self.wert) * self.koeffizient;
            if (self.wert - self.ziel).abs() < 1e-5 {
                self.wert = self.ziel;
            }
        }
        if self.wert == 0.0 {
            return x;
        }
        let k = 8.0 * self.wert;
        // Filter koennen schon vor dem Stimmenpegel ueber 1 liegen. Kein Eingangs-Clamp:
        // Es spränge bei noch so kleinem Druck von x > 1 sofort auf 1.
        x * (1.0 + k) / (1.0 + k * x.abs())
    }
}

/// Tonregler in Halbtoenen; einmal je Befehl, niemals je Sample.
fn ton_faktor(halbtoene: f32) -> f32 {
    2.0f32.powf(halbtoene.clamp(-12.0, 12.0) / 12.0)
}

/// Ein Rauschgenerator ohne Allokation und ohne Zufallsquelle.
///
/// Bewusst deterministisch: Zwei Läufe erzeugen dieselben Zahlen, und ein
/// Messunterschied ist damit immer eine echte Änderung — nie das Rauschen.
///
/// Ein zweiter Zufall daneben wäre eine zweite Quelle für dieselbe Sache — deshalb
/// `pub(super)` statt einer Kopie im Nachbarmodul.
#[derive(Debug, Clone, Copy)]
pub(super) struct Rauschen {
    zustand: u32,
}

impl Rauschen {
    pub(super) fn neu(saat: u32) -> Self {
        Self { zustand: saat | 1 }
    }

    #[inline]
    pub(super) fn naechstes(&mut self) -> f32 {
        // Xorshift32 — drei Schiebeoperationen, kein Multiplizieren, keine
        // Tabelle. Für Rauschen völlig ausreichend.
        self.zustand ^= self.zustand << 13;
        self.zustand ^= self.zustand >> 17;
        self.zustand ^= self.zustand << 5;
        (self.zustand as f32 / u32::MAX as f32) * 2.0 - 1.0
    }
}

/// `pub(super)`: Der Sub in `instrumente.rs` benutzt genau diese Kurve. Eine Kopie
/// daneben wäre eine zweite Wahrheit über dasselbe Verhalten — derselbe Grund, aus
/// dem schon `Rauschen` geteilt wird.
#[derive(Debug, Clone, Copy)]
pub(super) struct Huelle {
    wert: f32,
    faktor: f32,
}

impl Huelle {
    /// `t60` ist die Zeit, in der die Kurve um 60 dB fällt.
    pub(super) fn neu(abtastrate: f32, t60_s: f32) -> Self {
        let mut h = Self {
            wert: 0.0,
            faktor: 0.0,
        };
        h.setze_t60(abtastrate, t60_s);
        h
    }

    /// Ändert die Falldauer, ohne die laufende Kurve anzufassen.
    ///
    /// Hier wird nur der Faktor neu gerechnet.
    pub(super) fn setze_t60(&mut self, abtastrate: f32, t60_s: f32) {
        self.faktor = 10f32.powf(-3.0 / (t60_s.max(1e-4) * abtastrate));
    }

    #[inline]
    pub(super) fn anschlag(&mut self, staerke: f32) {
        self.wert = staerke;
    }

    #[inline]
    pub(super) fn naechstes(&mut self) -> f32 {
        let w = self.wert;
        self.wert *= self.faktor;
        // Denormal-Schutz: eine ausklingende Hüllkurve läuft sonst in subnormale Zahlen
        // und kostet CPU, obwohl längst Stille herrscht.
        if self.wert.is_subnormal() {
            self.wert = 0.0;
        }
        w
    }

    #[inline]
    pub(super) fn ruht(&self) -> bool {
        self.wert < 1e-6
    }
}

/// Die Basstrommel.
///
/// Sinus mit fallender Tonhöhe: von 180 Hz in 6 ms hinunter auf 50 Hz, während die
/// Lautstärke über 550 ms ausklingt. Ein einfaches Modell statt eines Resonators;
/// für einen Beat unter einem laufenden Track reicht es.
#[derive(Debug, Clone, Copy)]
pub struct Kick {
    abtastrate: f32,
    phase: f32,
    frequenz: f32,
    pitch_koeffizient: f32,
    huelle: Huelle,
    ton: f32,
    end_hz: f32,
    druck: Druck,
}

/// Startfrequenz des Tonhöhenabfalls.
const KICK_START_HZ: f32 = 180.0;
/// Endfrequenz.
const KICK_END_HZ: f32 = 50.0;
/// Kurz — das ist der Punch, kein Sweep.
const KICK_TAU_S: f32 = 0.006;
const KICK_T60_S: f32 = 0.55;

impl Kick {
    pub fn neu(abtastrate: f32) -> Self {
        Self {
            abtastrate,
            phase: 0.0,
            frequenz: KICK_END_HZ,
            pitch_koeffizient: 1.0 - (-1.0 / (KICK_TAU_S * abtastrate)).exp(),
            huelle: Huelle::neu(abtastrate, KICK_T60_S),
            ton: 1.0,
            end_hz: KICK_END_HZ,
            druck: Druck::neu(abtastrate),
        }
    }

    pub fn anschlag(&mut self, staerke: f32) {
        // Die Tonhöhe springt zurück nach oben, die Phase bleibt stehen.
        self.frequenz = KICK_START_HZ * self.ton;
        self.end_hz = KICK_END_HZ * self.ton;
        self.huelle.anschlag(staerke);
    }

    #[inline]
    pub fn naechstes(&mut self) -> f32 {
        if self.huelle.ruht() {
            return 0.0;
        }
        self.frequenz += (self.end_hz - self.frequenz) * self.pitch_koeffizient;
        self.phase += std::f32::consts::TAU * self.frequenz / self.abtastrate;
        if self.phase > std::f32::consts::TAU {
            self.phase -= std::f32::consts::TAU;
        }
        self.druck.forme(self.phase.sin()) * self.huelle.naechstes() * STIMM_GAIN
    }

    /// Tonlage gilt ab dem naechsten Anschlag; die laufende Phase bleibt.
    pub fn setze_ton(&mut self, wert: f32) {
        if wert.is_finite() {
            self.ton = ton_faktor(wert);
        }
    }

    pub fn setze_dauer(&mut self, wert: f32) {
        if wert.is_finite() {
            self.huelle
                .setze_t60(self.abtastrate, KICK_T60_S * wert.clamp(0.25, 4.0));
        }
    }

    pub fn setze_druck(&mut self, wert: f32) {
        self.druck.setze(wert, self.ruht());
    }

    pub fn ruht(&self) -> bool {
        self.huelle.ruht()
    }
}

/// Die Schnarrtrommel.
///
/// Zwei abklingende Sinusmoden bei 180 und 330 Hz für den Körper, dazu gefiltertes
/// Rauschen für den Teppich. Gemischt 35 zu 65 zugunsten des Rauschens.
#[derive(Debug, Clone, Copy)]
pub struct Snare {
    abtastrate: f32,
    phase1: f32,
    phase2: f32,
    ton1: Huelle,
    ton2: Huelle,
    rausch_huelle: Huelle,
    rauschen: Rauschen,
    filter: Svf,
    koeffizienten: SvfKoeffizienten,
    ton: f32,
    ton_aktuell: f32,
    dt1: f32,
    dt2: f32,
    druck: Druck,
}

impl Snare {
    pub fn neu(abtastrate: f32) -> Self {
        Self {
            abtastrate,
            phase1: 0.0,
            phase2: 0.0,
            ton1: Huelle::neu(abtastrate, 0.18),
            ton2: Huelle::neu(abtastrate, 0.12),
            rausch_huelle: Huelle::neu(abtastrate, 0.20),
            rauschen: Rauschen::neu(0x5EED_1234),
            filter: Svf::neu(),
            koeffizienten: SvfKoeffizienten::bandpass(abtastrate, 3000.0, 0.7),
            ton: 1.0,
            ton_aktuell: 1.0,
            dt1: std::f32::consts::TAU * 180.0 / abtastrate,
            dt2: std::f32::consts::TAU * 330.0 / abtastrate,
            druck: Druck::neu(abtastrate),
        }
    }

    pub fn anschlag(&mut self, staerke: f32) {
        if self.ton != self.ton_aktuell {
            self.ton_aktuell = self.ton;
            self.dt1 = std::f32::consts::TAU * 180.0 * self.ton / self.abtastrate;
            self.dt2 = std::f32::consts::TAU * 330.0 * self.ton / self.abtastrate;
            self.koeffizienten = SvfKoeffizienten::bandpass(
                self.abtastrate,
                (3000.0 * self.ton).min(self.abtastrate * 0.4),
                0.7,
            );
        }
        self.ton1.anschlag(staerke);
        self.ton2.anschlag(staerke);
        self.rausch_huelle.anschlag(staerke);
    }

    #[inline]
    pub fn naechstes(&mut self) -> f32 {
        if self.ruht() {
            return 0.0;
        }
        self.phase1 += self.dt1;
        self.phase2 += self.dt2;
        if self.phase1 > std::f32::consts::TAU {
            self.phase1 -= std::f32::consts::TAU;
        }
        if self.phase2 > std::f32::consts::TAU {
            self.phase2 -= std::f32::consts::TAU;
        }
        let ton = 0.6 * self.phase1.sin() * self.ton1.naechstes()
            + 0.4 * self.phase2.sin() * self.ton2.naechstes();
        let rausch = self
            .filter
            .schritt(self.rauschen.naechstes(), &self.koeffizienten)
            * self.rausch_huelle.naechstes();
        self.druck.forme(0.35 * ton + 0.65 * rausch) * STIMM_GAIN
    }

    pub fn setze_ton(&mut self, wert: f32) {
        if wert.is_finite() {
            self.ton = ton_faktor(wert);
        }
    }

    pub fn setze_dauer(&mut self, wert: f32) {
        if !wert.is_finite() {
            return;
        }
        let f = wert.clamp(0.25, 4.0);
        self.ton1.setze_t60(self.abtastrate, 0.18 * f);
        self.ton2.setze_t60(self.abtastrate, 0.12 * f);
        self.rausch_huelle.setze_t60(self.abtastrate, 0.20 * f);
    }

    pub fn setze_druck(&mut self, wert: f32) {
        self.druck.setze(wert, self.ruht());
    }

    pub fn ruht(&self) -> bool {
        self.ton1.ruht() && self.ton2.ruht() && self.rausch_huelle.ruht()
    }

    pub fn saeubere(&mut self) {
        self.filter.saeubere();
    }
}

/// Das Becken.
///
/// Rauschen durch einen Bandpass bei 9 kHz und einen Hochpass bei 7 kHz.
#[derive(Debug, Clone, Copy)]
pub struct HiHat {
    rauschen: Rauschen,
    huelle: Huelle,
    band: Svf,
    hoch: Svf,
    c_band: SvfKoeffizienten,
    c_hoch: SvfKoeffizienten,
    abtastrate: f32,
    basis_t60: f32,
    ton: f32,
    ton_aktuell: f32,
    druck: Druck,
}

impl HiHat {
    /// `offen` bestimmt die Nachklingzeit: 50 ms geschlossen, 450 ms offen.
    pub fn neu(abtastrate: f32, offen: bool) -> Self {
        Self {
            rauschen: Rauschen::neu(0xC0FF_EE01),
            huelle: Huelle::neu(abtastrate, if offen { 0.45 } else { 0.05 }),
            band: Svf::neu(),
            hoch: Svf::neu(),
            c_band: SvfKoeffizienten::bandpass(abtastrate, 9000.0, 1.2),
            c_hoch: SvfKoeffizienten::hochpass(abtastrate, 7000.0, std::f32::consts::FRAC_1_SQRT_2),
            abtastrate,
            basis_t60: if offen { 0.45 } else { 0.05 },
            ton: 1.0,
            ton_aktuell: 1.0,
            druck: Druck::neu(abtastrate),
        }
    }

    pub fn anschlag(&mut self, staerke: f32) {
        if self.ton != self.ton_aktuell {
            self.ton_aktuell = self.ton;
            self.c_band = SvfKoeffizienten::bandpass(
                self.abtastrate,
                (9000.0 * self.ton).min(self.abtastrate * 0.4),
                1.2,
            );
            self.c_hoch = SvfKoeffizienten::hochpass(
                self.abtastrate,
                (7000.0 * self.ton).min(self.abtastrate * 0.4),
                std::f32::consts::FRAC_1_SQRT_2,
            );
        }
        self.huelle.anschlag(staerke);
    }

    #[inline]
    pub fn naechstes(&mut self) -> f32 {
        if self.huelle.ruht() {
            return 0.0;
        }
        let x = self.rauschen.naechstes();
        let y = self
            .hoch
            .schritt(self.band.schritt(x, &self.c_band), &self.c_hoch);
        self.druck.forme(y) * self.huelle.naechstes() * STIMM_GAIN
    }

    pub fn setze_ton(&mut self, wert: f32) {
        if wert.is_finite() {
            self.ton = ton_faktor(wert);
        }
    }

    pub fn setze_dauer(&mut self, wert: f32) {
        if wert.is_finite() {
            self.huelle
                .setze_t60(self.abtastrate, self.basis_t60 * wert.clamp(0.25, 4.0));
        }
    }

    pub fn setze_druck(&mut self, wert: f32) {
        self.druck.setze(wert, self.ruht());
    }

    pub fn ruht(&self) -> bool {
        self.huelle.ruht()
    }

    pub fn saeubere(&mut self) {
        self.band.saeubere();
        self.hoch.saeubere();
    }
}

/// Sechs eigenstaendige Anregungen, gemeinsamer fester Zustandsvorrat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Percussionart {
    Clap,
    Tom,
    Rim,
    Cowbell,
    MetalHat,
    Noise,
}

/// Keine Samples, Tabellen oder FX-Puffer: hoechstens sechs Oszillatoren,
/// zwei Filter und zwei Huellen. Phasen/Filter bleiben beim Retrigger stehen.
#[derive(Debug, Clone, Copy)]
pub struct Percussion {
    art: Percussionart,
    abtastrate: f32,
    ton: f32,
    ton_aktuell: f32,
    phase: [f32; 6],
    dt: [f32; 6],
    huelle: Huelle,
    kurz: Huelle,
    rauschen: Rauschen,
    band: Svf,
    hoch: Svf,
    c_band: SvfKoeffizienten,
    c_hoch: SvfKoeffizienten,
    druck: Druck,
    /// Nur die Clap besitzt zwei folgende Bursts; kein Event-Container.
    folge: u8,
    bis_burst: u32,
    burst_abstand: u32,
    staerke: f32,
}

impl Percussion {
    pub(super) fn neu(art: Percussionart, abtastrate: f32) -> Self {
        let mut p = Self {
            art,
            abtastrate,
            ton: 1.0,
            ton_aktuell: 1.0,
            phase: [0.0; 6],
            dt: [0.0; 6],
            huelle: Huelle::neu(abtastrate, Self::t60(art)),
            kurz: Huelle::neu(abtastrate, Self::kurz_t60(art)),
            rauschen: Rauschen::neu(0xA1CE_73D9),
            band: Svf::neu(),
            hoch: Svf::neu(),
            c_band: SvfKoeffizienten::bandpass(abtastrate, 1200.0, 0.8),
            c_hoch: SvfKoeffizienten::hochpass(abtastrate, 350.0, 0.7),
            druck: Druck::neu(abtastrate),
            folge: 0,
            bis_burst: 0,
            burst_abstand: (abtastrate * 0.010).max(1.0) as u32,
            staerke: 0.0,
        };
        p.stimme();
        p
    }

    fn t60(art: Percussionart) -> f32 {
        match art {
            Percussionart::Clap => 0.25,
            Percussionart::Tom => 0.35,
            Percussionart::Rim => 0.065,
            Percussionart::Cowbell => 0.20,
            Percussionart::MetalHat => 0.10,
            Percussionart::Noise => 0.60,
        }
    }

    fn kurz_t60(art: Percussionart) -> f32 {
        match art {
            Percussionart::Clap => 0.004,
            Percussionart::Tom => 0.045,
            Percussionart::Rim => 0.006,
            Percussionart::Cowbell | Percussionart::MetalHat => 0.020,
            Percussionart::Noise => 0.012,
        }
    }

    /// Konstanten nur bei Bau/Tonwechsel rechnen, nie je Sample.
    fn stimme(&mut self) {
        self.ton_aktuell = self.ton;
        let hz = match self.art {
            Percussionart::Tom => [125.0, 207.0, 0.0, 0.0, 0.0, 0.0],
            Percussionart::Rim => [790.0, 1800.0, 0.0, 0.0, 0.0, 0.0],
            Percussionart::Cowbell => [540.0, 845.0, 0.0, 0.0, 0.0, 0.0],
            // Drei inharmonische Sinuspaare: die Produkte tragen Summe und
            // Differenz. Selbst +12 Halbtoene bleiben bei 44.1 kHz unter Nyquist.
            Percussionart::MetalHat => [210.0, 3200.0, 470.0, 4100.0, 690.0, 5200.0],
            Percussionart::Clap | Percussionart::Noise => [0.0; 6],
        };
        if self.art == Percussionart::MetalHat {
            // Die Ringmodulation erzeugt Summenfrequenzen. Nur wenn eine
            // Paarsumme zu hoch ist, beide Partner gemeinsam absenken;
            // eine pauschale Einzelgrenze verstimmte dieselbe Hat je Rate.
            for (dt, hz) in self
                .dt
                .as_chunks_mut::<2>()
                .0
                .iter_mut()
                .zip(hz.as_chunks::<2>().0)
            {
                let summe = hz.iter().sum::<f32>() * self.ton;
                let faktor = (self.abtastrate * 0.45 / summe).min(1.0);
                for (dt, hz) in dt.iter_mut().zip(hz) {
                    *dt = hz * self.ton * faktor / self.abtastrate;
                }
            }
        } else {
            for (dt, hz) in self.dt.iter_mut().zip(hz) {
                *dt = (hz * self.ton).min(self.abtastrate * 0.19) / self.abtastrate;
            }
        }
        let (band_hz, hoch_hz) = match self.art {
            Percussionart::Clap => (1200.0, 350.0),
            Percussionart::Cowbell => (1400.0, 250.0),
            Percussionart::MetalHat => (8000.0, 4000.0),
            Percussionart::Noise => (7000.0, 180.0),
            Percussionart::Tom | Percussionart::Rim => (2000.0, 40.0),
        };
        let band_hz = (band_hz * self.ton).min(self.abtastrate * 0.4);
        let hoch_hz = (hoch_hz * self.ton).min(self.abtastrate * 0.4);
        self.c_band = if self.art == Percussionart::Noise {
            SvfKoeffizienten::tiefpass(self.abtastrate, band_hz, 0.7)
        } else {
            SvfKoeffizienten::bandpass(self.abtastrate, band_hz, 0.8)
        };
        self.c_hoch = SvfKoeffizienten::hochpass(self.abtastrate, hoch_hz, 0.7);
    }

    pub fn anschlag(&mut self, staerke: f32) {
        if !staerke.is_finite() {
            return;
        }
        self.staerke = staerke.clamp(0.0, 1.0);
        if self.ton != self.ton_aktuell {
            self.stimme();
        }
        if self.art == Percussionart::Clap {
            // Drei kurze Rauschbursts, erst beim dritten beginnt die Fahne.
            self.kurz.anschlag(self.staerke);
            self.folge = 2;
            self.bis_burst = self.burst_abstand;
        } else {
            self.huelle.anschlag(self.staerke);
            self.kurz.anschlag(1.0);
        }
    }

    #[inline]
    pub fn naechstes(&mut self) -> f32 {
        if self.ruht() {
            return 0.0;
        }
        if self.folge > 0 {
            if self.bis_burst == 0 {
                self.kurz.anschlag(self.staerke);
                self.folge -= 1;
                self.bis_burst = self.burst_abstand;
                if self.folge == 0 {
                    self.huelle.anschlag(self.staerke);
                }
            }
            self.bis_burst = self.bis_burst.saturating_sub(1);
        }
        let kurz = self.kurz.naechstes();
        let huelle = self.huelle.naechstes();
        let anzahl = match self.art {
            Percussionart::Tom | Percussionart::Rim | Percussionart::Cowbell => 2,
            Percussionart::MetalHat => 6,
            Percussionart::Clap | Percussionart::Noise => 0,
        };
        let pitch = if self.art == Percussionart::Tom {
            1.0 + 0.7 * kurz
        } else {
            1.0
        };
        let mut w = [0.0; 6];
        for ((phase, dt), w) in self
            .phase
            .iter_mut()
            .zip(self.dt)
            .zip(w.iter_mut())
            .take(anzahl)
        {
            let dt = dt * pitch;
            *phase += dt;
            if *phase >= 1.0 {
                *phase -= 1.0;
            }
            *w = if self.art == Percussionart::Cowbell {
                // Zwei PolyBLEP-Rechtecke; keine rohen Sprungoszillatoren.
                let versetzt = if *phase < 0.5 {
                    *phase + 0.5
                } else {
                    *phase - 0.5
                };
                (if *phase < 0.5 { 1.0 } else { -1.0 }) + super::synth::poly_blep(*phase, dt)
                    - super::synth::poly_blep(versetzt, dt)
            } else {
                (*phase * std::f32::consts::TAU).sin()
            };
        }
        let x = match self.art {
            Percussionart::Clap => {
                let x = self.rauschen.naechstes();
                self.hoch
                    .schritt(self.band.schritt(x, &self.c_band), &self.c_hoch)
                    * (0.75 * kurz + 0.45 * huelle)
            }
            Percussionart::Tom => (0.85 * w[0] + 0.15 * w[1] * kurz) * huelle,
            Percussionart::Rim => (0.65 * w[0] + 0.35 * w[1]) * huelle,
            Percussionart::Cowbell => {
                let x = 0.55 * w[0] + 0.45 * w[1];
                self.band.schritt(x, &self.c_band) * huelle
            }
            Percussionart::MetalHat => {
                let x = (w[0] * w[1] + w[2] * w[3] + w[4] * w[5]) / 3.0;
                self.hoch
                    .schritt(self.band.schritt(x, &self.c_band), &self.c_hoch)
                    * huelle
            }
            Percussionart::Noise => {
                let x = self.rauschen.naechstes();
                self.hoch
                    .schritt(self.band.schritt(x, &self.c_band), &self.c_hoch)
                    * (1.0 - kurz)
                    * huelle
            }
        };
        self.druck.forme(x) * STIMM_GAIN
    }

    pub fn ruht(&self) -> bool {
        self.folge == 0
            && self.huelle.ruht()
            && (self.art != Percussionart::Clap || self.kurz.ruht())
    }

    pub fn saeubere(&mut self) {
        self.band.saeubere();
        self.hoch.saeubere();
    }

    pub fn setze_ton(&mut self, wert: f32) {
        if wert.is_finite() {
            self.ton = ton_faktor(wert);
        }
    }

    pub fn setze_dauer(&mut self, wert: f32) {
        if wert.is_finite() {
            self.huelle
                .setze_t60(self.abtastrate, Self::t60(self.art) * wert.clamp(0.25, 4.0));
        }
    }

    pub fn setze_druck(&mut self, wert: f32) {
        self.druck.setze(wert, self.ruht());
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f32 = 48_000.0;

    #[test]
    fn klangpalette_metalhat_bleibt_bei_ueblichen_raten_gleich_gestimmt() {
        let erwartet = [420.0, 6400.0, 940.0, 8200.0, 1380.0, 10400.0];
        for fs in [44_100.0, 48_000.0, 96_000.0] {
            let mut p = Percussion::neu(Percussionart::MetalHat, fs);
            p.setze_ton(12.0);
            p.anschlag(1.0);
            for (dt, hz) in p.dt.iter().zip(erwartet) {
                assert!((dt * fs - hz).abs() < 0.002, "{fs}: {} statt {hz}", dt * fs);
            }
        }
        // Bei niedriger Rate muss das ganze Paar unter Nyquist bleiben,
        // sein Frequenzverhaeltnis darf sich dabei nicht veraendern.
        let fs = 22_050.0;
        let mut p = Percussion::neu(Percussionart::MetalHat, fs);
        p.setze_ton(12.0);
        p.anschlag(1.0);
        for (dt, hz) in
            p.dt.as_chunks::<2>()
                .0
                .iter()
                .zip(erwartet.as_chunks::<2>().0)
        {
            assert!((dt[0] + dt[1]) <= 0.450_001);
            assert!((dt[0] / dt[1] - hz[0] / hz[1]).abs() < 1e-6);
        }
    }

    #[test]
    fn klangpalette_druck_faehrt_im_laufenden_ton_ohne_sprung() {
        let mut d = Druck::neu(FS);
        assert_eq!(d.forme(0.25), 0.25);
        d.setze(1.0, false);
        let erster = d.forme(0.25);
        assert!(erster > 0.25 && erster < 0.26, "Reglersprung: {erster}");
        for _ in 0..4800 {
            d.forme(0.25);
        }
        assert_eq!(d.forme(0.25), 0.75);
        d.setze(0.0, false);
        assert!(d.forme(0.25) > 0.74, "Bypass schneidet Rampe ab");
        for _ in 0..4800 {
            d.forme(0.25);
        }
        assert_eq!(d.forme(0.25).to_bits(), 0.25f32.to_bits());
    }

    #[test]
    fn klangpalette_druckrampe_bleibt_auch_ueber_vollpegel_stetig() {
        // Der Bassfilter erreicht vor Stimmenpegel/Huelle regulaer > 1.
        for x in [-1.5f32, 1.5] {
            let mut d = Druck::neu(FS);
            let mut vorher = d.forme(x);
            assert_eq!(vorher, x);
            for ziel in [1.0, 0.0] {
                d.setze(ziel, false);
                for _ in 0..4800 {
                    let jetzt = d.forme(x);
                    assert!(jetzt.is_finite() && jetzt.abs() <= x.abs());
                    assert!(
                        (jetzt - vorher).abs() < 0.025,
                        "Druckziel {ziel}: {vorher} -> {jetzt}"
                    );
                    vorher = jetzt;
                }
            }
            assert_eq!(d.forme(x).to_bits(), x.to_bits());
        }
    }

    /// Rendert eine Stimme und gibt die Spitze zurück.
    fn spitze(werte: &[f32]) -> f32 {
        werte.iter().fold(0.0f32, |m, &x| m.max(x.abs()))
    }

    fn rendere<F: FnMut() -> f32>(mut f: F, n: usize) -> Vec<f32> {
        (0..n).map(|_| f()).collect()
    }

    #[test]
    fn stimmen_sind_vor_dem_anschlag_still() {
        let mut k = Kick::neu(FS);
        let mut s = Snare::neu(FS);
        let mut h = HiHat::neu(FS, false);
        assert!(k.ruht() && s.ruht() && h.ruht());
        for _ in 0..1000 {
            assert_eq!(k.naechstes(), 0.0);
            assert_eq!(s.naechstes(), 0.0);
            assert_eq!(h.naechstes(), 0.0);
        }
    }

    #[test]
    fn kick_klingt_und_verstummt_wieder() {
        let mut k = Kick::neu(FS);
        k.anschlag(1.0);
        let anfang = rendere(|| k.naechstes(), 4_800); // 100 ms
        assert!(spitze(&anfang) > 0.1, "zu leise: {}", spitze(&anfang));

        // Nach vier Sekunden muss Ruhe sein.
        let _ = rendere(|| k.naechstes(), (FS * 4.0) as usize);
        assert!(k.ruht(), "der Kick klingt zu lange nach");
    }

    #[test]
    fn kick_faellt_in_der_tonhoehe() {
        // Der Punch entsteht durch den Abfall von 180 auf 50 Hz. Messbar über
        // die Nulldurchgänge: am Anfang deutlich mehr als am Ende.
        let mut k = Kick::neu(FS);
        k.anschlag(1.0);
        let werte = rendere(|| k.naechstes(), 9_600); // 200 ms

        let zaehle = |bereich: &[f32]| {
            bereich
                .windows(2)
                .filter(|w| (w[0] < 0.0) != (w[1] < 0.0))
                .count()
        };
        let frueh = zaehle(&werte[0..2_400]);
        let spaet = zaehle(&werte[7_200..9_600]);
        assert!(
            frueh > spaet,
            "Tonhöhe fällt nicht: {frueh} Nulldurchgänge früh, {spaet} spät"
        );
    }

    #[test]
    fn snare_hat_ton_und_rauschen() {
        let mut s = Snare::neu(FS);
        s.anschlag(1.0);
        let werte = rendere(|| s.naechstes(), 4_800);
        assert!(spitze(&werte) > 0.05, "zu leise: {}", spitze(&werte));
        let _ = rendere(|| s.naechstes(), (FS * 3.0) as usize);
        assert!(s.ruht());
    }

    #[test]
    fn offene_hihat_klingt_laenger_als_geschlossene() {
        let mut zu = HiHat::neu(FS, false);
        let mut auf = HiHat::neu(FS, true);
        zu.anschlag(1.0);
        auf.anschlag(1.0);
        // Nach 200 ms ist die geschlossene längst weg, die offene noch da.
        let _ = rendere(|| zu.naechstes(), 9_600);
        let _ = rendere(|| auf.naechstes(), 9_600);
        assert!(zu.ruht(), "geschlossene HiHat klingt zu lange");
        assert!(!auf.ruht(), "offene HiHat klingt zu kurz");
    }

    #[test]
    fn erneuter_anschlag_setzt_nur_die_huellkurve_zurueck() {
        // Kein Maschinengewehr-Klicken: die Phase läuft weiter, nur die
        // Lautstärke springt.
        let mut k = Kick::neu(FS);
        k.anschlag(1.0);
        let _ = rendere(|| k.naechstes(), 2_400);
        let vor = k.phase;
        k.anschlag(1.0);
        assert_eq!(k.phase, vor, "die Phase darf nicht zurückspringen");
    }

    #[test]
    fn nichts_uebersteuert_bei_vollem_anschlag() {
        // Alle drei gleichzeitig dürfen zusammen unter 1,0 bleiben.
        let mut k = Kick::neu(FS);
        let mut s = Snare::neu(FS);
        let mut h = HiHat::neu(FS, true);
        k.anschlag(1.0);
        s.anschlag(1.0);
        h.anschlag(1.0);
        let werte = rendere(|| k.naechstes() + s.naechstes() + h.naechstes(), 9_600);
        assert!(
            spitze(&werte) < 1.0,
            "drei Stimmen zusammen übersteuern: {}",
            spitze(&werte)
        );
    }

    #[test]
    fn rauschen_ist_deterministisch() {
        let mut a = Rauschen::neu(42);
        let mut b = Rauschen::neu(42);
        for _ in 0..1000 {
            assert_eq!(a.naechstes(), b.naechstes());
        }
    }

    #[test]
    fn rauschen_bleibt_im_bereich() {
        let mut r = Rauschen::neu(7);
        for _ in 0..100_000 {
            let x = r.naechstes();
            assert!((-1.0..=1.0).contains(&x), "ausserhalb: {x}");
        }
    }

    #[test]
    fn huelle_faellt_wie_ihre_t60_zeit_verspricht() {
        let mut h = Huelle::neu(FS, 0.5);
        h.anschlag(1.0);
        let mut letzter = 1.0;
        for _ in 0..(FS * 0.5) as usize {
            letzter = h.naechstes();
        }
        assert!(
            (letzter - 0.001).abs() < 0.0002,
            "nach T60 stand {letzter} statt 0,001"
        );
    }

    /// `setze_t60` behält den Wert und ändert nur die Falldauer.
    ///
    /// Die Zusicherung, auf der `Sub::setze_tiefe` und `EPiano::setze_abklingen`
    /// stehen.
    #[test]
    fn setze_t60_behaelt_den_wert_und_aendert_die_kurve() {
        let mut h = Huelle::neu(FS, 0.5);
        h.anschlag(1.0);
        // Eine Zehntelsekunde: die Kurve steht auf 10^(-0,6) = 0,251.
        for _ in 0..(FS * 0.1) as usize {
            h.naechstes();
        }
        let vor_dem_griff = h.naechstes();
        assert!(
            (vor_dem_griff - 0.251).abs() < 0.005,
            "Vorbedingung verrutscht: {vor_dem_griff} statt 0,251"
        );

        h.setze_t60(FS, 2.0);

        // (1) Der Wert bleibt stehen — ein Sample später darf er nur um den
        //     neuen, sehr flachen Faktor kleiner sein.
        let nach_dem_griff = h.naechstes();
        assert!(
            nach_dem_griff > vor_dem_griff * 0.999,
            "der Griff hat die laufende Kurve gestoert ({vor_dem_griff} -> {nach_dem_griff})"
        );

        // (2) Und die neue Falldauer gilt: nach weiteren 2,0 s stünde die
        //     alte Kurve bei 0,251/1000, die neue bei 0,251/1000 erst nach
        //     2 s ab hier — gemessen wird gegen den neuen Wert.
        for _ in 0..(FS * 2.0) as usize {
            h.naechstes();
        }
        let ende = h.naechstes();
        let erwartet = f64::from(nach_dem_griff) * 0.001;
        assert!(
            (f64::from(ende) - erwartet).abs() < erwartet * 0.02,
            "die neue T60 ist nicht angekommen: {ende} statt {erwartet}"
        );
    }
}
