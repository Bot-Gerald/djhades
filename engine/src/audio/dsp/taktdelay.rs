//! Taktdelay: Stereo- und Ping-Pong-Delay im Tempo, Filter in der Rückkopplung. Zweiter Return des
//! Sequenzers neben dem Clubhall.
//!
//! Echtzeit-Zone. Die Puffer entstehen in [`Taktdelay::neu`] und werden dort beschrieben.
//!
//! ## Signalfluss
//! ```text
//! Stereo:    L -> [Leitung A] -> Hochpass -> Tiefpass -> a -> links,  a * fb -> Begrenzer -> zurück in A
//!            R -> [Leitung B] -> Hochpass -> Tiefpass -> b -> rechts, b * fb -> Begrenzer -> zurück in B
//! Ping-Pong: (L+R)/2 -> [Leitung A] -> ... -> a -> links,  a * fb -> Begrenzer -> in B
//!                       [Leitung B] -> ... -> b -> rechts, b * fb -> Begrenzer -> zurück in A
//! ```
//! Die Filter liegen hinter dem Lesekopf: Schon die erste Wiederholung ist gefiltert, jede weitere um
//! dieselbe Stufe mehr (6 dB/Okt je Durchlauf, wie ein Bandecho).

use super::mixkern::{Einpol, Glatt, Leitung, Regler, db_zu_lin};

/// Längste Verzögerung in Sekunden (zwei Schläge bei 60 BPM).
const MAX_SEKUNDEN: f32 = 2.0;
/// Dauer der Überblendung zwischen zwei Leseköpfen in Millisekunden.
const BLENDE_MS: f32 = 30.0;
/// Alle wie viele Frames die Filterkoeffizienten nachgezogen werden.
const TAKT: u32 = 32;
/// Bis zu diesem Betrag ist der Begrenzer der Schleife exakt linear.
const KNIE: f32 = 0.75;

/// Die Reglertafel (Kennung, Bereich, Vorgabe, Einheit). `delay.mode`: 0 Stereo, 1 Ping-Pong.
pub const DELAY_REGLER: [Regler; 7] = [
    Regler {
        kennung: "delay.timeBeats",
        min: 0.0625,
        max: 2.0,
        vorgabe: 0.75,
        einheit: "Schlag",
    },
    Regler {
        kennung: "delay.mode",
        min: 0.0,
        max: 1.0,
        vorgabe: 1.0,
        einheit: "",
    },
    Regler {
        kennung: "delay.feedback",
        min: 0.0,
        max: 0.95,
        vorgabe: 0.35,
        einheit: "",
    },
    Regler {
        kennung: "delay.fbHighPassHz",
        min: 20.0,
        max: 2_000.0,
        vorgabe: 400.0,
        einheit: "Hz",
    },
    Regler {
        kennung: "delay.fbLowPassHz",
        min: 500.0,
        max: 20_000.0,
        vorgabe: 5_000.0,
        einheit: "Hz",
    },
    Regler {
        kennung: "delay.width",
        min: 0.0,
        max: 1.0,
        vorgabe: 1.0,
        einheit: "",
    },
    Regler {
        kennung: "delay.levelDb",
        min: -60.0,
        max: 6.0,
        vorgabe: 0.0,
        einheit: "dB",
    },
];

/// Weiche Begrenzung der Schleife: linear bis [`KNIE`], darüber tanh-förmig gegen 1.
#[inline]
fn begrenze(x: f32) -> f32 {
    let a = x.abs();
    if a <= KNIE {
        x
    } else {
        let rest = 1.0 - KNIE;
        (KNIE + rest * ((a - KNIE) / rest).tanh()).copysign(x)
    }
}

/// Das Delay.
#[derive(Debug)]
pub struct Taktdelay {
    fs: f32,
    leitung: [Leitung; 2],
    bpm: f32,
    beats: f32,
    zeit: usize,
    alt: usize,
    blende_rest: u32,
    blende_gesamt: u32,
    wunsch: Option<usize>,
    pingpong: bool,
    fb: Glatt,
    hp_hz: Glatt,
    tp_hz: Glatt,
    g_hp: f32,
    g_tp: f32,
    hp: [Einpol; 2],
    tp: [Einpol; 2],
    breite: Glatt,
    pegel: Glatt,
    takt: u32,
    koeff_faellig: bool,
    stille: u32,
    stille_grenze: u32,
}

impl Taktdelay {
    /// Ein Delay mit den Vorgaben der Reglertafel bei 140 BPM, still. Steuerpfad (alloziert).
    pub fn neu(abtastrate: f32) -> Self {
        let fs = abtastrate.max(8_000.0);
        let max = (MAX_SEKUNDEN * fs) as usize + 8;
        let v = |i: usize| DELAY_REGLER[i].vorgabe;
        let mut delay = Self {
            fs,
            leitung: [Leitung::neu(max), Leitung::neu(max)],
            bpm: 140.0,
            beats: v(0),
            zeit: 1,
            alt: 1,
            blende_rest: 0,
            blende_gesamt: ((BLENDE_MS * 0.001 * fs) as u32).max(1),
            wunsch: None,
            pingpong: v(1) >= 0.5,
            fb: Glatt::neu(fs, 20.0, 1, v(2)),
            hp_hz: Glatt::neu(fs, 60.0, TAKT, v(3)),
            tp_hz: Glatt::neu(fs, 60.0, TAKT, v(4)),
            g_hp: Einpol::koeff(fs, v(3)),
            g_tp: Einpol::koeff(fs, v(4)),
            hp: [Einpol::default(); 2],
            tp: [Einpol::default(); 2],
            breite: Glatt::neu(fs, 20.0, 1, v(5)),
            pegel: Glatt::neu(fs, 20.0, 1, db_zu_lin(v(6))),
            takt: 0,
            koeff_faellig: true,
            stille: u32::MAX / 2,
            stille_grenze: (max as u32) * 2,
        };
        delay.zeit = delay.frames();
        delay.alt = delay.zeit;
        delay
    }

    /// Die Verzögerung in Frames aus Schlägen und Tempo, begrenzt auf die Leitung.
    fn frames(&self) -> usize {
        let max = self.leitung[0]
            .reichweite()
            .min((MAX_SEKUNDEN * self.fs) as usize);
        let sekunden = self.beats * 60.0 / self.bpm;
        ((sekunden * self.fs).round() as usize).clamp(1, max)
    }

    /// Neue Zeit: blendet über, wenn sich etwas ändert; aus der Stille sofort.
    fn neue_zeit(&mut self) {
        let neu = self.frames();
        if self.blende_rest > 0 {
            self.wunsch = Some(neu);
            return;
        }
        if neu == self.zeit {
            return;
        }
        if self.still() {
            self.zeit = neu;
            self.alt = neu;
            return;
        }
        self.alt = self.zeit;
        self.zeit = neu;
        self.blende_rest = self.blende_gesamt;
    }

    /// Das Tempo des Sequenzers (BPM, 20 bis 400). Echtzeitfest; einmal je Tempowechsel rufen.
    pub fn setze_tempo(&mut self, bpm: f32) {
        if bpm.is_finite() && (20.0..=400.0).contains(&bpm) && bpm != self.bpm {
            self.bpm = bpm;
            self.neue_zeit();
        }
    }

    /// Stellt einen Regler der [`DELAY_REGLER`]-Tafel. `false`: unbekannte Kennung oder kein Wert.
    pub fn setze(&mut self, kennung: &str, wert: f32) -> bool {
        if !wert.is_finite() {
            return false;
        }
        match kennung {
            "delay.timeBeats" => {
                let beats = wert.clamp(0.0625, 2.0);
                if beats != self.beats {
                    self.beats = beats;
                    self.neue_zeit();
                }
            }
            "delay.mode" => self.pingpong = wert >= 0.5,
            "delay.feedback" => self.fb.setze(wert.clamp(0.0, 0.95)),
            "delay.fbHighPassHz" => self.hp_hz.setze(wert.clamp(20.0, 2_000.0)),
            "delay.fbLowPassHz" => self.tp_hz.setze(wert.clamp(500.0, 20_000.0)),
            "delay.width" => self.breite.setze(wert.clamp(0.0, 1.0)),
            "delay.levelDb" => self.pegel.setze(if wert <= -60.0 {
                0.0
            } else {
                db_zu_lin(wert.min(6.0))
            }),
            _ => return false,
        }
        self.koeff_faellig = true;
        true
    }

    #[inline]
    fn kontrolle(&mut self) {
        let bewegt = !(self.hp_hz.ruht() && self.tp_hz.ruht());
        if bewegt {
            self.hp_hz.naechstes();
            self.tp_hz.naechstes();
        }
        if bewegt || self.koeff_faellig {
            self.g_hp = Einpol::koeff(self.fs, self.hp_hz.wert());
            self.g_tp = Einpol::koeff(self.fs, self.tp_hz.wert());
            self.koeff_faellig = false;
        }
    }

    /// Ein Frame: Send-Summe hinein, nur die Wiederholungen heraus.
    #[inline]
    pub fn schritt(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        // Der Eingang bleibt endlich (wie in `hall.rs`). Nicht Endliches zählt als Stille; für jeden
        // endlichen Eingang ändert sich kein Bit.
        let links = if links.is_finite() { links } else { 0.0 };
        let rechts = if rechts.is_finite() { rechts } else { 0.0 };
        if self.takt == 0 {
            self.kontrolle();
        }
        self.takt += 1;
        if self.takt >= TAKT {
            self.takt = 0;
        }
        // Lesen, bei laufender Blende aus zwei Köpfen
        let mut gelesen = [0.0f32; 2];
        if self.blende_rest > 0 {
            let p = 1.0 - self.blende_rest as f32 / self.blende_gesamt as f32;
            let w = p * p * (3.0 - 2.0 * p);
            for (c, g) in gelesen.iter_mut().enumerate() {
                let neu = self.leitung[c].lies(self.zeit);
                let alt = self.leitung[c].lies(self.alt);
                *g = alt + (neu - alt) * w;
            }
            self.blende_rest -= 1;
            if self.blende_rest == 0 {
                self.alt = self.zeit;
                if let Some(w) = self.wunsch.take()
                    && w != self.zeit
                {
                    self.zeit = w;
                    self.blende_rest = self.blende_gesamt;
                }
            }
        } else {
            for (c, g) in gelesen.iter_mut().enumerate() {
                *g = self.leitung[c].lies(self.zeit);
            }
        }
        // Filter hinter dem Lesekopf
        let mut nass = [0.0f32; 2];
        for (c, n) in nass.iter_mut().enumerate() {
            let h = self.hp[c].hochpass(self.g_hp, gelesen[c]);
            *n = self.tp[c].tiefpass(self.g_tp, h);
        }
        // Rückkopplung und Schreiben
        let fb = self.fb.naechstes();
        if self.pingpong {
            self.leitung[0].schreibe(begrenze(0.5 * (links + rechts) + fb * nass[1]));
            self.leitung[1].schreibe(begrenze(fb * nass[0]));
        } else {
            self.leitung[0].schreibe(begrenze(links + fb * nass[0]));
            self.leitung[1].schreibe(begrenze(rechts + fb * nass[1]));
        }
        // Breite und Pegel
        let breite = self.breite.naechstes();
        let m = 0.5 * (nass[0] + nass[1]);
        let s = 0.5 * (nass[0] - nass[1]) * breite;
        let g = self.pegel.naechstes();
        let aus_l = (m + s) * g;
        let aus_r = (m - s) * g;
        if links.abs() < 1e-7 && rechts.abs() < 1e-7 && nass[0].abs() < 1e-7 && nass[1].abs() < 1e-7
        {
            self.stille = self.stille.saturating_add(1);
        } else {
            self.stille = 0;
        }
        (aus_l, aus_r)
    }

    /// Einmal je Block: Zustände von Denormals säubern (die Leitungen säubern beim Schreiben).
    pub fn saeubere(&mut self) {
        for f in self.hp.iter_mut().chain(self.tp.iter_mut()) {
            f.saeubere();
        }
    }

    fn still(&self) -> bool {
        self.stille > self.stille_grenze
    }

    /// Ausgeklungen und keine Rampe oder Blende läuft: Der Aufrufer darf das Delay überspringen.
    pub fn ruht(&self) -> bool {
        self.still()
            && self.blende_rest == 0
            && self.fb.ruht()
            && self.hp_hz.ruht()
            && self.tp_hz.ruht()
            && self.breite.ruht()
            && self.pegel.ruht()
    }

    /// Zustand null, Rampen am Ziel, ohne Allokation. Nur Tests (Vertrag `ruht` nach `leeren`): Der
    /// Sequenzer leert Raum, Delay und Kurve nicht — ihre Fahne klingt nach Stopp aus wie die des
    /// Effektpaars.
    #[cfg(test)]
    pub fn leeren(&mut self) {
        for leitung in &mut self.leitung {
            leitung.leeren();
        }
        for f in self.hp.iter_mut().chain(self.tp.iter_mut()) {
            f.leeren();
        }
        if let Some(w) = self.wunsch.take() {
            self.zeit = w;
        }
        self.alt = self.zeit;
        self.blende_rest = 0;
        for g in [
            &mut self.fb,
            &mut self.hp_hz,
            &mut self.tp_hz,
            &mut self.breite,
            &mut self.pegel,
        ] {
            g.einrasten();
        }
        self.koeff_faellig = true;
        self.takt = 0;
        self.stille = u32::MAX / 2;
    }
}
