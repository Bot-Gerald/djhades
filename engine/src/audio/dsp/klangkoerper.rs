//! Klangkörper: Sechs gestimmte Saiten klingen auf den Tönen eines Akkords nach, angeregt von dem, was auf der Spur spielt.
//! Im Projekt `resonator`.
//!
//! Weg: Mitte des Tons → Hochpass 180 Hz (Kick und Bass bleiben draussen) → Tiefpass der Helle → Phasen streuen →
//! sechs Schleifen → auf links und rechts verteilt → Ausgleich der Lautheit → Mischung.
//!
//! Schleife: `o[n] = x[n] + g · y[n]`; zu hören ist nur `g · y`, den Anschlag bringt das Trockene. `y` ist der Ring,
//! `rate/f − 1` Frames früher zwischen vier Stützen gelesen (Lagrange dritter Ordnung, die Stelle zwischen der zweiten und
//! dritten: dort ist ihr Betrag nie über eins), danach die Dämpfung `a·v[n] + (1 − 2a)·v[n−1] + a·v[n−2]`.

use super::Glaetter;
use super::bewegung::{Zweipol, raeume, rein};
use super::mixkern::beschrieben;
use super::spureffekt::{Rampe, Spureffekt, mischung};
use crate::projekt::spureffekte::Spurwerte;
use std::f32::consts::SQRT_2;
use std::f64::consts::TAU;

const KONTROLLTAKT: u32 = 16;
const TAU_MS: f32 = 12.0;
/// Der Ausgleich folgt dem Nachklang langsamer: Eine gekürzte Saite muss erst leiser sein, ehe er sie hebt.
const PEGEL_MS: f32 = 60.0;
const SAITEN: usize = 6;
/// Hier liegt der Grundton C bei Lage null (MIDI).
const TIEFES_C: f64 = 48.0;
/// Halbtöne der Saiten über dem Grundton, in der Reihenfolge der Wahl `chord`.
static AKKORDE: [[f64; SAITEN]; 6] = [
    [0.0, 7.0, 12.0, 15.0, 19.0, 24.0],
    [0.0, 7.0, 12.0, 16.0, 19.0, 24.0],
    [0.0, 7.0, 12.0, 19.0, 24.0, 31.0],
    [0.0, 12.0, 12.0, 24.0, 24.0, 36.0],
    [0.0, 5.0, 12.0, 17.0, 24.0, 29.0],
    [0.0, 7.0, 10.0, 15.0, 19.0, 22.0],
];
/// Tiefer als diese Frequenz (Hz) liest keine Saite; danach richtet sich der Ring.
const TIEFSTE_HZ: usize = 32;
const HOCHPASS_HZ: f32 = 180.0;
/// Der Tiefpass der Helle: ganz dunkel 1 kHz, ganz hell das Zwanzigfache. Dazu die Dämpfung in der Schleife.
const HELLE_VON_HZ: f32 = 1_000.0;
const HELLE_WEITE: f32 = 20.0;
const DAEMPFUNG: f32 = 0.25;
/// Der Allpass vor den Saiten: Länge und Rückführung.
const STREUUNG_S: f32 = 0.0043;
const STREUUNG: f32 = 0.6;
const WECHSEL_S: f32 = 0.015;
/// Der Fühler der Lautheit, und wie schnell der Nachklang ihm folgt.
const FUEHLER_S: f32 = 0.010;
const ZUG_MS: f32 = 30.0;
/// Nach dem Stopp fallen die Saiten in dieser Zeit um 60 dB, und so lange gilt das.
const STOPP_T60_S: f64 = 0.06;
const STOPP_S: f32 = 0.2;
/// Darunter klingt nichts mehr.
const STILL: f32 = 1.0e-6;
/// Der Bezugston des Ausgleichs: so viele Stellen im halben Oktavabstand ab dem Hochpass.
const STELLEN: usize = 12;
/// Der Messwert je Saite: 15 Stufen zu 4 dB, die oberste bei 0 dBFS; null heisst still.
const STUFE_DB: f32 = 4.0;
const STUFEN: f32 = 15.0;
const HUELLE_S: f32 = 0.03;

/// Wo eine Saite liest: ganze Frames und die Gewichte der vier Stützen, die älteste zuerst.
#[derive(Clone, Copy, Default)]
struct Stelle {
    frames: usize,
    gewichte: [f32; 4],
}

impl Stelle {
    fn neu(weg: f64) -> Self {
        let weg = weg.max(2.0);
        let ganz = weg.floor() - 1.0;
        let q = weg - ganz;
        let [a, b, c] = [q - 1.0, q - 2.0, q - 3.0];
        Self {
            frames: ganz as usize,
            gewichte: [
                q * a * b / 6.0,
                -q * a * c / 2.0,
                q * b * c / 2.0,
                -a * b * c / 6.0,
            ]
            .map(|w| w as f32),
        }
    }

    #[inline(always)]
    fn lies(&self, ring: &[f32], platz: usize, maske: usize) -> f32 {
        let ab = platz.wrapping_sub(self.frames + 3) & maske;
        let Some(x) = ring
            .get(ab..ab + 4)
            .and_then(|f| <&[f32; 4]>::try_from(f).ok())
        else {
            return 0.0;
        };
        let w = &self.gewichte;
        (x[0] * w[0] + x[1] * w[1]) + (x[2] * w[2] + x[3] * w[3])
    }
}

/// Ein Wert, der im Kontrolltakt gleitet und dazwischen gerade läuft.
struct Gleiter {
    glatt: Glaetter,
    weg: Rampe,
}

impl Gleiter {
    fn neu(takt: f32, tau_ms: f32) -> Self {
        Self {
            glatt: Glaetter::neu(takt, tau_ms, 0.0),
            weg: Rampe::default(),
        }
    }

    fn stelle(&mut self, ziel: f32, sofort: bool) {
        if sofort {
            self.glatt.setze_sofort(ziel);
            self.weg.nach(ziel, 0.0, true);
        } else {
            self.glatt.setze_ziel(ziel);
        }
    }

    fn takt(&mut self) {
        self.weg
            .nach(self.glatt.naechstes(), 1.0 / KONTROLLTAKT as f32, false);
    }

    #[inline(always)]
    fn naechstes(&mut self) -> f32 {
        self.weg.wert += self.weg.schritt;
        self.weg.wert
    }
}

struct Lage {
    platz: usize,
    maske: usize,
    /// Die Dämpfung: Gewicht der beiden äusseren Frames und des mittleren.
    aussen: f32,
    innen: f32,
    /// Anteil der neuen Lesestelle, solange die Töne wechseln.
    blende: Option<f32>,
}

struct Saite {
    /// Die ersten vier Plätze stehen hinten noch einmal.
    ring: Box<[f32]>,
    lese: Stelle,
    neu: Stelle,
    davor: [f32; 2],
    g: Gleiter,
    hz: f64,
    /// `cos` der Grundfrequenz: die Dämpfung bei ihr.
    kosinus: f64,
    /// Was von ihr zu hören ist, vor dem Ausgleich.
    spitze: f32,
    huelle: f32,
}

impl Saite {
    /// Regt die Saite mit `x` an und gibt ihren Nachklang.
    #[inline(always)]
    fn schritt(&mut self, x: f32, lage: &Lage) -> f32 {
        let mut v = self.lese.lies(&self.ring, lage.platz, lage.maske);
        if let Some(b) = lage.blende {
            v += b * (self.neu.lies(&self.ring, lage.platz, lage.maske) - v);
        }
        let y = lage.aussen * (v + self.davor[1]) + lage.innen * self.davor[0];
        self.davor = [v, self.davor[0]];
        let nach = self.g.naechstes() * y;
        let o = rein(x + nach);
        if let Some(z) = self.ring.get_mut(lage.platz) {
            *z = o;
        }
        if lage.platz < 4
            && let Some(z) = self.ring.get_mut(lage.maske + 1 + lage.platz)
        {
            *z = o;
        }
        self.spitze = self.spitze.max(nach.abs());
        nach
    }
}

pub(crate) struct Klangkoerper {
    rate: f32,
    grundton: f64,
    akkord: &'static [f64; SAITEN],
    /// Lage in Halbtönen, Verstimmung in Cent, Nachklang in Sekunden.
    lage: f64,
    cent: f64,
    nachklang: f64,
    helle: f32,

    saiten: [Saite; SAITEN],
    platz: usize,
    maske: usize,
    wechselt: bool,
    blende: f32,
    blende_je: f32,
    toene_neu: bool,
    werte_neu: bool,

    daempfung: Gleiter,
    oeffnung: Gleiter,
    pegel: Gleiter,
    /// Anteil auf der näheren und auf der ferneren Seite.
    seiten: [Gleiter; 2],
    hochpass: Zweipol,
    hoch_z: [[f32; 2]; 2],
    tief: f32,
    streuung: Box<[f32]>,
    streu_platz: usize,
    /// Die grösste Anregung im laufenden Kontrolltakt.
    anregung: f32,
    /// Frequenz und Kosinus je Stelle des Bezugstons.
    stellen: [[f32; 2]; STELLEN],

    /// Leistung der Anregung und des Nachklangs; der Bezug fällt von der Anregung so langsam wie die Saiten.
    leistung: [f32; 2],
    fuehler: f32,
    bezug: f32,
    bezug_je: f32,
    zug: Gleiter,

    trocken: Glaetter,
    nass: Glaetter,
    takt: u32,
    /// So lange klingt schon keine Saite mehr, in Frames.
    ruhig: usize,
    /// So viele Kontrolltakte dämpft der Stopp noch.
    stopp: u32,
    huelle_je: f32,
    leer: bool,
}

impl Klangkoerper {
    pub(crate) fn neu(rate: u32, w: &Spurwerte) -> Self {
        let fs = (rate as f32).max(8_000.0);
        let takt = fs / KONTROLLTAKT as f32;
        let laenge = (fs as usize / TIEFSTE_HZ + 8).next_power_of_two();
        let gleiter = || Gleiter::neu(takt, TAU_MS);
        let [trocken, nass] = mischung(w.mix());
        let mut s = Self {
            rate: fs,
            grundton: TIEFES_C + w.wahl("root") as f64,
            akkord: AKKORDE.get(w.wahl("chord")).unwrap_or(&AKKORDE[0]),
            lage: f64::from(w.zahl("pitchSemis")),
            cent: f64::from(w.zahl("detuneCents")),
            nachklang: f64::from(w.zahl("decayS")),
            helle: w.zahl("bright"),
            saiten: std::array::from_fn(|_| Saite {
                ring: beschrieben(laenge + 4, 0.0f32).into_boxed_slice(),
                lese: Stelle::default(),
                neu: Stelle::default(),
                davor: [0.0; 2],
                g: gleiter(),
                hz: 100.0,
                kosinus: 1.0,
                spitze: 0.0,
                huelle: 0.0,
            }),
            platz: 0,
            maske: laenge - 1,
            wechselt: false,
            blende: 0.0,
            blende_je: 1.0 / (WECHSEL_S * fs),
            toene_neu: false,
            werte_neu: false,
            daempfung: gleiter(),
            oeffnung: gleiter(),
            pegel: Gleiter::neu(takt, PEGEL_MS),
            seiten: [gleiter(), gleiter()],
            hochpass: Zweipol::neu(fs, HOCHPASS_HZ),
            hoch_z: [[0.0; 2]; 2],
            tief: 0.0,
            streuung: beschrieben((STREUUNG_S * fs).round() as usize, 0.0f32).into_boxed_slice(),
            streu_platz: 0,
            anregung: 0.0,
            stellen: std::array::from_fn(|j| {
                let hz = HOCHPASS_HZ * (0.5 * j as f32 + 0.25).exp2();
                [hz, (TAU as f32 * (hz / fs).min(0.5)).cos()]
            }),
            leistung: [0.0; 2],
            fuehler: 1.0 - (-1.0 / (FUEHLER_S * fs)).exp(),
            bezug: 0.0,
            bezug_je: 1.0,
            zug: Gleiter::neu(takt, ZUG_MS),
            trocken: Glaetter::neu(fs, TAU_MS, trocken),
            nass: Glaetter::neu(fs, TAU_MS, nass),
            takt: 0,
            ruhig: 0,
            stopp: 0,
            huelle_je: (-1.0 / (HUELLE_S * takt)).exp(),
            leer: true,
        };
        s.verteile(w.zahl("width"));
        s.zug.stelle(1.0, true);
        s.wache_auf();
        s.leer = true;
        s
    }

    /// Aus der Ruhe gelten alle Regler sofort.
    fn wache_auf(&mut self) {
        self.stimme();
        for s in &mut self.saiten {
            s.lese = s.neu;
        }
        self.wechselt = false;
        self.rechne(true);
        self.leer = false;
        self.takt = 0;
        self.ruhig = 0;
    }

    /// Alles auf null: Der nächste Ton klingt wie der erste.
    fn schlafe(&mut self) {
        for s in &mut self.saiten {
            s.ring.fill(0.0);
            s.davor = [0.0; 2];
            s.huelle = 0.0;
        }
        self.hoch_z = [[0.0; 2]; 2];
        self.tief = 0.0;
        self.streuung.fill(0.0);
        self.streu_platz = 0;
        self.leistung = [0.0; 2];
        self.bezug = 0.0;
        self.zug.stelle(1.0, true);
        self.stopp = 0;
        self.leer = true;
    }

    /// Die Töne der Saiten; gerade Saiten eine Spur tiefer und links, ungerade höher und rechts.
    fn stimme(&mut self) {
        self.toene_neu = false;
        self.werte_neu = true;
        let rate = f64::from(self.rate);
        for (i, (s, halb)) in self.saiten.iter_mut().zip(self.akkord).enumerate() {
            let seite = if i.is_multiple_of(2) { -0.5 } else { 0.5 };
            let ton = self.grundton + halb + self.lage + seite * self.cent / 100.0;
            s.hz = 440.0 * ((ton - 69.0) / 12.0).exp2();
            s.kosinus = (TAU * (s.hz / rate).min(0.5)).cos();
            s.neu = Stelle::neu(rate / s.hz - 1.0);
        }
    }

    /// Schleifen, Helle und Ausgleich aus den Reglern.
    fn rechne(&mut self, sofort: bool) {
        self.werte_neu = false;
        let t60 = if self.stopp > 0 {
            self.nachklang.min(STOPP_T60_S)
        } else {
            self.nachklang
        };
        let daempfung = DAEMPFUNG * (1.0 - self.helle);
        let hz = (HELLE_VON_HZ * HELLE_WEITE.powf(self.helle)).min(0.45 * self.rate);
        let oeffnung = 1.0 - (-(TAU as f32) * hz / self.rate).exp();
        let mut schleifen = [0.0; SAITEN];
        for (g, s) in schleifen.iter_mut().zip(&mut self.saiten) {
            let fall = (-3.0 * std::f64::consts::LN_10 / (s.hz * t60)).exp();
            let betrag = 1.0 - 2.0 * f64::from(daempfung) * (1.0 - s.kosinus);
            *g = (fall / betrag).min(fall.sqrt()) as f32;
            s.g.stelle(*g, sofort);
        }
        self.daempfung.stelle(daempfung, sofort);
        self.oeffnung.stelle(oeffnung, sofort);
        // Der Stopp macht die Saiten kürzer, nicht lauter.
        if self.stopp == 0 {
            let pegel = self.ausgleich(&schleifen, daempfung, oeffnung);
            self.pegel.stelle(pegel, sofort);
        }
        let je_takt = f64::from(KONTROLLTAKT) / f64::from(self.rate);
        self.bezug_je = (-6.0 * std::f64::consts::LN_10 * je_takt / t60).exp() as f32;
    }

    /// Mit diesem Pegel klingen die Saiten im Mittel so laut wie ihre Anregung, wenn die je Oktave gleich viel Leistung
    /// hat. Unter seinem Grundton hebt ein Kamm nichts: dort steht `1 + (g·H)²` im Nenner.
    fn ausgleich(&self, schleifen: &[f32; SAITEN], daempfung: f32, oeffnung: f32) -> f32 {
        let rest = 1.0 - oeffnung;
        let mut summe = 0.0;
        for &[hz, k] in &self.stellen {
            let h = 1.0 - 2.0 * daempfung * (1.0 - k);
            let tief = oeffnung * oeffnung / (1.0 - 2.0 * rest * k + rest * rest);
            for (g, s) in schleifen.iter().zip(&self.saiten) {
                let gh = g * h * g * h;
                let darunter = hz < 0.75 * s.hz as f32;
                summe += 0.5 * tief * gh / if darunter { 1.0 + gh } else { 1.0 - gh };
            }
        }
        (STELLEN as f32 / summe).sqrt()
    }

    /// Breite 0: beide Seiten gleich. Breite 1: gerade Saiten fast ganz links, ungerade fast ganz rechts.
    fn verteile(&mut self, breite: f32) {
        let winkel = (0.5 - 0.4 * breite.clamp(0.0, 1.0)) * std::f32::consts::FRAC_PI_2;
        let [nah, fern] = &mut self.seiten;
        nah.stelle(winkel.cos(), self.leer);
        fern.stelle(winkel.sin(), self.leer);
    }

    /// Der Allpass vor den Saiten.
    #[inline(always)]
    fn streue(&mut self, x: f32) -> f32 {
        let Some(z) = self.streuung.get_mut(self.streu_platz) else {
            return x;
        };
        let alt = *z;
        let neu = rein(x + STREUUNG * alt);
        *z = neu;
        self.streu_platz += 1;
        if self.streu_platz == self.streuung.len() {
            self.streu_platz = 0;
        }
        alt - STREUUNG * neu
    }

    /// Einmal je Kontrolltakt; wahr, wenn nichts mehr klingt.
    fn kontrolle(&mut self) -> bool {
        // Der Akkord klingt Sekunden weiter, wenn die Anregung längst still ist: Was von ihr bleibt, wird null, ehe es
        // subnormal wird.
        raeume(&mut self.hoch_z);
        self.tief = rein(self.tief);
        for l in &mut self.leistung {
            if *l < 1.0e-20 {
                *l = 0.0;
            }
        }

        if self.stopp > 0 {
            self.stopp -= 1;
            self.werte_neu |= self.stopp == 0;
        }
        if self.wechselt && self.blende >= 1.0 {
            for s in &mut self.saiten {
                s.lese = s.neu;
            }
            self.wechselt = false;
        }
        if self.toene_neu && !self.wechselt {
            self.stimme();
            self.wechselt = true;
            self.blende = 0.0;
        }
        if self.werte_neu {
            self.rechne(false);
        }

        // Nie lauter als die Anregung: Beide fallen nach einem Schlag gleich schnell, dann ändert sich hier nichts.
        self.bezug = (self.bezug * self.bezug_je).max(self.leistung[0]);
        let anteil = (self.bezug + 1.0e-12) / (self.leistung[1] + 1.0e-12);
        self.zug.stelle(anteil.sqrt().min(1.0), false);

        let [nah, fern] = &mut self.seiten;
        for g in [
            &mut self.daempfung,
            &mut self.oeffnung,
            &mut self.pegel,
            &mut self.zug,
            nah,
            fern,
        ] {
            g.takt();
        }
        let mut spitze = std::mem::take(&mut self.anregung);
        for s in &mut self.saiten {
            s.g.takt();
            s.huelle = s.spitze.max(s.huelle * self.huelle_je);
            spitze = spitze.max(s.spitze);
            s.spitze = 0.0;
        }
        self.ruhig = if spitze < STILL {
            self.ruhig.saturating_add(KONTROLLTAKT as usize)
        } else {
            0
        };
        // Länger als jede Schleife.
        self.ruhig > self.maske
    }
}

impl Spureffekt for Klangkoerper {
    fn parameter(&mut self, name: &str, wert: f64) {
        if !wert.is_finite() {
            return;
        }
        match name {
            "pitchSemis" => {
                self.lage = wert.clamp(-24.0, 24.0);
                self.toene_neu = true;
            }
            "detuneCents" => {
                self.cent = wert.clamp(0.0, 30.0);
                self.toene_neu = true;
            }
            "decayS" => {
                self.nachklang = wert.clamp(0.05, 4.0);
                self.werte_neu = true;
            }
            "bright" => {
                self.helle = wert.clamp(0.0, 1.0) as f32;
                self.werte_neu = true;
            }
            "width" => self.verteile(wert as f32),
            "mix" => {
                let [trocken, nass] = mischung(wert as f32);
                for (g, ziel) in [(&mut self.trocken, trocken), (&mut self.nass, nass)] {
                    if self.leer {
                        g.setze_sofort(ziel);
                    } else {
                        g.setze_ziel(ziel);
                    }
                }
            }
            _ => {}
        }
    }

    #[inline]
    fn schritt(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        let x = [rein(links), rein(rechts)];
        let stille = x == [0.0; 2];
        if self.leer {
            if stille {
                return (0.0, 0.0);
            }
            self.wache_auf();
        }
        if self.takt == 0 {
            if self.kontrolle() && stille {
                self.schlafe();
                return (0.0, 0.0);
            }
            self.takt = KONTROLLTAKT;
        }
        self.takt -= 1;

        let mitte = 0.5 * (x[0] + x[1]);
        let (band, tief) = self.hochpass.schritt(&mut self.hoch_z, [mitte, 0.0]);
        let hoch = mitte - SQRT_2 * band[0] - tief[0];
        self.leistung[0] += self.fuehler * (hoch * hoch - self.leistung[0]);
        self.tief += self.oeffnung.naechstes() * (hoch - self.tief);
        let an = self.streue(self.tief);
        self.anregung = self.anregung.max(an.abs());

        self.platz = (self.platz + 1) & self.maske;
        let aussen = self.daempfung.naechstes();
        let lage = Lage {
            platz: self.platz,
            maske: self.maske,
            aussen,
            innen: 1.0 - 2.0 * aussen,
            blende: if self.wechselt {
                self.blende = (self.blende + self.blende_je).min(1.0);
                Some(self.blende)
            } else {
                None
            },
        };
        let (mut gerade, mut ungerade) = (0.0, 0.0);
        for [a, b] in self.saiten.as_chunks_mut::<2>().0 {
            gerade += a.schritt(an, &lage);
            ungerade += b.schritt(an, &lage);
        }
        let pegel = self.pegel.naechstes();
        let [nah, fern] = [0, 1].map(|c| pegel * self.seiten[c].naechstes());
        let klang = [
            nah * gerade + fern * ungerade,
            fern * gerade + nah * ungerade,
        ];
        let laut = 0.5 * (klang[0] * klang[0] + klang[1] * klang[1]);
        self.leistung[1] += self.fuehler * (laut - self.leistung[1]);

        let trocken = self.trocken.naechstes();
        let nass = self.nass.naechstes() * self.zug.naechstes();
        if nass == 0.0 {
            return (trocken * x[0], trocken * x[1]);
        }
        (
            trocken * x[0] + nass * klang[0],
            trocken * x[1] + nass * klang[1],
        )
    }

    fn ruht(&self) -> bool {
        self.leer
    }

    fn lauf_beginnt(&mut self) {
        if self.stopp > 0 {
            self.stopp = 0;
            self.werte_neu = true;
        }
    }

    fn lauf_endet(&mut self) {
        if !self.leer {
            self.stopp = (STOPP_S * self.rate) as u32 / KONTROLLTAKT;
            self.werte_neu = true;
        }
    }

    /// Der Pegel jeder Saite im Nachklang, je vier Bit, die tiefste zuunterst: als ganze Zahl unter 2²⁴ genau in `f32`.
    fn jetzt(&self) -> f32 {
        let fach = self.pegel.weg.wert * self.zug.weg.wert;
        let mut wort = 0u32;
        for s in self.saiten.iter().rev() {
            let db = 20.0 * (s.huelle * fach + 1.0e-9).log10();
            let stufe = (db / STUFE_DB + STUFEN).round().clamp(0.0, STUFEN);
            wort = (wort << 4) | stufe as u32;
        }
        wort as f32
    }
}

#[cfg(test)]
mod tests {
    use super::super::spureffekt::probe::{
        RATE, Rauschen, bau, groesster_block, groesster_schritt, haelt_extreme_aus, miss_kosten,
        ruhe_ist_bitgleich,
    };
    use super::*;
    use crate::projekt::EffectKind::Resonator;
    use crate::projekt::spureffekte::effekt_fuer_test;

    fn kern(zahlen: &[(&str, f64)], wahlen: &[(&str, &str)]) -> Klangkoerper {
        let effekt = effekt_fuer_test(Resonator, 1.0, zahlen, wahlen);
        Klangkoerper::neu(RATE, &Spurwerte::neu(&effekt).unwrap())
    }

    fn sinus(hz: f64, n: usize) -> f32 {
        (TAU * hz * n as f64 / f64::from(RATE)).sin() as f32
    }

    fn db(leistung: f64) -> f64 {
        10.0 * (leistung + 1.0e-20).log10()
    }

    /// Mittlere Leistung am Ausgang (beide Seiten) und des Tons, ab der zweiten Sekunde.
    fn leistungen(e: &mut dyn Spureffekt, ton: &mut dyn FnMut(usize) -> f32) -> (f64, f64) {
        let (mut nass, mut trocken) = (0.0, 0.0);
        for n in 0..3 * RATE as usize {
            let x = ton(n);
            let (l, r) = e.schritt(x, x);
            if n >= RATE as usize {
                nass += 0.5 * f64::from(l * l + r * r);
                trocken += f64::from(x * x);
            }
        }
        (nass, trocken)
    }

    /// Betrag und Phase bei `hz` in einem Fenster ab `von`.
    fn bei(y: &[f32], hz: f64, von: usize, laenge: usize) -> (f64, f64) {
        let (mut re, mut im) = (0.0, 0.0);
        for (i, x) in y[von..von + laenge].iter().enumerate() {
            let fenster = 0.5 - 0.5 * (TAU * i as f64 / laenge as f64).cos();
            let (s, c) = (TAU * hz * (von + i) as f64 / f64::from(RATE)).sin_cos();
            re += fenster * f64::from(*x) * c;
            im -= fenster * f64::from(*x) * s;
        }
        (db(re * re + im * im), im.atan2(re))
    }

    /// Jede Saite trifft ihren Ton auf ein Zehntel Cent und fällt in der eingestellten Zeit um 60 dB.
    #[test]
    fn jede_saite_stimmt_und_klingt_so_lange_wie_eingestellt() {
        for (lage, nachklang) in [(0.0, 1.2), (12.0, 0.6), (0.0, 4.0)] {
            let mut e = kern(
                &[
                    ("pitchSemis", lage),
                    ("decayS", nachklang),
                    ("detuneCents", 0.0),
                ],
                &[("root", "d")],
            );
            let mut toene: [Vec<f32>; SAITEN] = std::array::from_fn(|_| Vec::new());
            for n in 0..72_000 {
                let x = if n == 0 { 1.0 } else { 0.0 };
                e.schritt(x, x);
                for (y, s) in toene.iter_mut().zip(&e.saiten) {
                    y.push(s.ring[e.platz]);
                }
            }
            for ((y, s), halb) in toene.iter().zip(&e.saiten).zip(AKKORDE[0]) {
                let soll = 440.0 * ((50.0 + halb + lage - 69.0) / 12.0f64).exp2();
                assert!((s.hz / soll - 1.0).abs() < 1.0e-9);
                // Ab hier ist die gestreute Anregung vorbei, und die Saite schwingt frei.
                let ((a, p), (_, q)) = (bei(y, soll, 6_000, 8_192), bei(y, soll, 6_300, 8_192));
                let dreh = (q - p + 1.5 * TAU).rem_euclid(TAU) - 0.5 * TAU;
                let cent = 1_200.0 * (1.0 + dreh / TAU / (300.0 / f64::from(RATE)) / soll).log2();
                assert!(cent.abs() < 0.1, "{soll:.0} Hz: {cent:.2} Cent");
                let weg = 24_000;
                let t60 =
                    60.0 * weg as f64 / f64::from(RATE) / (a - bei(y, soll, 6_000 + weg, 8_192).0);
                assert!(
                    (t60 / nachklang - 1.0).abs() < 0.05 || soll > 1_000.0,
                    "{soll:.0} Hz: {t60:.2} s"
                );
            }
        }
    }

    /// Alle Akkorde und Lagen klingen an einem breiten Ton etwa gleich laut, und so laut wie er selbst über 180 Hz.
    #[test]
    fn akkord_und_lage_aendern_die_lautheit_kaum() {
        let mut laut = Vec::new();
        for akkord in ["minor", "major", "fifth", "octaves", "fourth", "minor7"] {
            for lage in [-12.0, 0.0, 12.0] {
                let mut e = kern(&[("pitchSemis", lage)], &[("chord", akkord)]);
                let mut r = Rauschen(0x1234_5678);
                // Gleiche Leistung je Oktave: drei Tiefpässe, um je drei Oktaven versetzt.
                let mut z = [0.0f32; 3];
                let (nass, trocken) = leistungen(&mut e, &mut |_| {
                    let x = r.wert();
                    for (z, k) in z.iter_mut().zip([0.5, 0.06, 0.008]) {
                        *z += k * (x - *z);
                    }
                    0.2 * z[0] + 0.55 * z[1] + 1.6 * z[2]
                });
                laut.push(db(nass) - db(trocken));
            }
        }
        let (klein, gross) = laut
            .iter()
            .fold((f64::MAX, f64::MIN), |(k, g), x| (k.min(*x), g.max(*x)));
        assert!(
            gross - klein < 1.5 && gross < 0.5 && klein > -3.0,
            "{laut:?}"
        );
    }

    /// Ein Ton genau auf seiner Saite schaukelt sich auf und bleibt doch so laut wie die Anregung. Ein Bass von 50 Hz
    /// regt nichts an.
    #[test]
    fn ein_treffer_wird_nicht_laut_und_der_bass_bleibt_draussen() {
        for hz in [293.66, 440.0, 587.33] {
            let mut e = kern(&[("detuneCents", 0.0), ("decayS", 3.0)], &[("root", "d")]);
            let (nass, trocken) = leistungen(&mut e, &mut |n| 0.3 * sinus(hz, n));
            let mehr = db(nass) - db(trocken);
            assert!(mehr < 1.0 && mehr > -6.0, "{hz} Hz: {mehr:.1} dB");
        }
        let mut e = kern(&[], &[]);
        let (nass, trocken) = leistungen(&mut e, &mut |n| 0.5 * sinus(50.0, n));
        assert!(db(nass) - db(trocken) < -20.0);
    }

    /// Eine Säge genau auf ihrer Saite: Die gestreuten Phasen halten die Spitzen klein. Kontrolle: ohne den Allpass liegen
    /// sie über zwei Dezibel höher.
    #[test]
    fn gestreute_phasen_halten_die_spitzen_klein() {
        let ueber_dem_mittel = |streut: bool| {
            let mut e = kern(&[("detuneCents", 0.0)], &[("root", "d")]);
            if !streut {
                e.streuung = Box::default();
            }
            let (mut spitze, mut summe) = (0.0f32, 0.0);
            for n in 0..48_000 {
                let x = 0.8 * (0.5 - (293.66 * n as f64 / f64::from(RATE)).fract() as f32);
                let (l, r) = e.schritt(x, x);
                if n >= 24_000 {
                    spitze = spitze.max(l.abs()).max(r.abs());
                    summe += 0.5 * f64::from(l * l + r * r);
                }
            }
            20.0 * f64::from(spitze).log10() - db(summe / 24_000.0)
        };
        let (mit, ohne) = (ueber_dem_mittel(true), ueber_dem_mittel(false));
        assert!(mit < 8.0 && ohne > mit + 2.0, "{mit:.1} statt {ohne:.1} dB");
    }

    /// Nach dem Stopp ist nach einer Viertelsekunde Ruhe. Kontrolle: ohne Stopp klingt der Akkord noch eine Sekunde.
    #[test]
    fn nach_dem_stopp_klingt_nichts_nach() {
        for stopp in [true, false] {
            let mut e = bau(Resonator, 1.0, &[("decayS", 4.0)], &[]);
            let mut r = Rauschen(7);
            for _ in 0..24_000 {
                let x = 0.4 * r.wert();
                e.schritt(x, x);
            }
            if stopp {
                e.lauf_endet();
            }
            let frames = if stopp { 12_000 } else { 48_000 };
            for _ in 0..frames {
                e.schritt(0.0, 0.0);
            }
            assert_eq!(e.ruht(), stopp);
            // Der nächste Lauf klingt wieder so lange wie eingestellt.
            e.lauf_beginnt();
            for n in 0..48_000 {
                let x = if n < 480 { r.wert() } else { 0.0 };
                e.schritt(x, x);
            }
            assert!(!e.ruht());
        }
    }

    /// Der Akkord klingt Sekunden, die Anregung ist nach Millisekunden vorbei: Ihre Reste stehen auf null und zerfallen
    /// nicht bis in die subnormalen Zahlen. Kontrolle: gleich nach dem letzten Ton stehen sie noch nicht dort.
    #[test]
    fn die_anregung_verklingt_auf_null() {
        let mut e = kern(&[("decayS", 4.0)], &[]);
        let mut r = Rauschen(11);
        let reste = |e: &Klangkoerper| {
            let [band, tief] = e.hoch_z;
            [band[0], tief[0], e.tief, e.leistung[0]]
        };
        for n in 0..48_000 {
            let x = if n < 24_000 { 0.4 * r.wert() } else { 0.0 };
            e.schritt(x, x);
            if n == 24_000 {
                assert!(reste(&e).iter().all(|z| *z != 0.0));
            }
        }
        assert!(!e.ruht());
        assert_eq!(reste(&e), [0.0; 4]);
    }

    #[test]
    fn regler_und_toene_wechseln_ohne_knack() {
        for (name, wert) in [
            ("pitchSemis", 12.0),
            ("pitchSemis", -7.0),
            ("detuneCents", 30.0),
            ("decayS", 0.05),
            ("decayS", 4.0),
            ("bright", 0.0),
            ("bright", 1.0),
            ("width", 0.0),
            ("mix", 0.0),
        ] {
            let mut e = bau(Resonator, 0.8, &[], &[("root", "d")]);
            let ton = |n: usize| 0.3 * sinus(293.66, n) + 0.1 * sinus(440.0, n);
            let (ruhig, sprung) = groesster_schritt(&mut *e, &ton, &|e| e.parameter(name, wert));
            assert!(
                sprung < 1.8 * ruhig,
                "{name} {wert}: {sprung} statt {ruhig}"
            );
        }
    }

    #[test]
    fn ruhe_ist_dieselbe_live_und_im_render() {
        for akkord in ["minor", "octaves"] {
            ruhe_ist_bitgleich(
                &|| bau(Resonator, 0.6, &[], &[("chord", akkord), ("root", "a")]),
                &[
                    ("pitchSemis", 7.0),
                    ("decayS", 0.3),
                    ("bright", 0.9),
                    ("width", 1.0),
                    ("mix", 0.9),
                ],
                200_000,
            );
        }
    }

    #[test]
    fn haelt_jeden_unsinn_aus() {
        haelt_extreme_aus(Resonator, &[("chord", "octaves"), ("root", "h")], 8.0);
    }

    /// Der Messwert nennt je Saite vier Bit; am lautesten ist die, deren Ton gespielt wird.
    #[test]
    fn messwert_zeigt_die_klingende_saite() {
        let mut e = kern(&[("detuneCents", 0.0)], &[("root", "d")]);
        assert_eq!(e.jetzt(), 0.0);
        for n in 0..24_000 {
            let x = 0.3 * sinus(349.23, n);
            e.schritt(x, x);
        }
        let wort = e.jetzt() as u32;
        assert!(wort < 1 << 24 && wort as f32 == e.jetzt());
        let stufen: Vec<u32> = (0..SAITEN).map(|i| (wort >> (4 * i)) & 15).collect();
        let laut = stufen.iter().max().unwrap();
        assert!(stufen[3] == *laut && *laut >= 10, "{stufen:?}");
        assert!(stufen[4] + 3 < stufen[3], "{stufen:?}");
    }

    #[test]
    #[ignore = "Messung von Hand"]
    fn kosten() {
        let mut e = bau(Resonator, 0.5, &[], &[]);
        miss_kosten("Klangkoerper", &mut *e);
        groesster_block("Klangkoerper", &mut *e, &["pitchSemis", "decayS", "bright"]);
    }
}
