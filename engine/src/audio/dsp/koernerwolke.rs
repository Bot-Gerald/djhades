//! Körnerwolke: zerlegt, was hereinkam, in kurze Körner und streut sie über die letzten Sekunden. Im Projekt `grainCloud`.
//!
//! Weg: Der Eingang läuft auf eine Leitung von fünf Sekunden. Alle `Länge / Dichte` Frames (um die Hälfte gestreut)
//! beginnt ein Korn: Es liest ab einer zufälligen Stelle hinter dem Schreibkopf, vorwärts oder rückwärts, schneller oder
//! langsamer, unter dem Fenster `(1 − t²)²`. Höchstens [`KOERNER`] klingen zugleich, alle vorab angelegt.

use super::Glaetter;
use super::allpasspaar::{Allpasskette, HALBBAND_FEIN};
use super::bewegung::rein;
use super::leitung::Leitung;
use super::spureffekt::{Spureffekt, Taktlage, mischung};
use crate::projekt::spureffekte::Spurwerte;

const KOERNER: usize = 24;
/// Zwei Sekunden Streuung, dazu ein Korn von einer halben, das viermal so schnell rückwärts läuft.
const SPEICHER_S: f32 = 5.0;
/// So viele Frames bleibt ein Korn vom Schreibkopf weg: das Fenster der gröbsten Fassung.
const RAND: f64 = 20.0;
const LOSLASSEN_S: f32 = 40.0;
/// In so vielen Frames blendet der Schreibkopf aus und ein, wenn er anhält.
const BLENDE: f32 = 128.0;
const SAAT: u32 = 0x5eed_c10d;
/// So schnell ist ein Korn im Takt da, und so lange gilt ein Rasterpunkt nach einem Sprung noch.
const ANLAUF_S: f32 = 0.002;
const NACHZUEGLER_S: f64 = 0.015;

#[derive(Clone, Copy, Default)]
struct Korn {
    klingt: bool,
    /// Liest dem Schreibkopf hinterher: Der darf nicht anhalten, solange es klingt.
    folgt: bool,
    /// Frames hinter dem zuletzt geschriebenen, und was es je Frame liest; rückwärts ist negativ.
    abstand: f64,
    tempo: f64,
    /// Frames, bis es anfängt.
    warte: u32,
    /// Ort im Fenster: der Scheitel bei 0, die Enden bei −1/`kanten[0]` und `ende` = 1/`kanten[1]`. Frei sind beide Kanten
    /// 1, im Takt ist eine kurz.
    t: f32,
    dt: f32,
    kanten: [f32; 2],
    ende: f32,
    pegel: [f32; 2],
    fassung: usize,
}

struct Stelle {
    ort: f64,
    warte: u32,
    kanten: [f32; 2],
    dt: f32,
    /// Wie viele Körner so im Mittel zugleich klingen: danach richtet sich der Pegel.
    dichte: f32,
}

pub(crate) struct Koernerwolke {
    rate: f32,
    /// Raster der Tonhöhe: frei, Oktaven, Quinten.
    raster: usize,

    // Werte für das nächste Korn
    laenge: f32,
    dichte: f32,
    streuung: f32,
    halbtoene: f32,
    weite: f32,
    rueckwaerts: f32,
    breite: f32,
    halten: bool,

    /// Ganz, halbe und viertel Rate; die Zustände dazwischen.
    fassungen: [Leitung; 3],
    ab: [Allpasskette<3>; 2],
    vorher: [[f32; 2]; 2],
    zaehler: usize,

    koerner: [Korn; KOERNER],
    bis: f32,
    zufall: u32,

    // Im Takt
    lage: Taktlage,
    /// Schläge zwischen zwei Rasterpunkten, 0 = frei gestreut.
    gitter: f64,
    punkt: f64,
    zuletzt: f64,

    anker: Option<f64>,
    anker_lage: Taktlage,
    schreibt: f32,

    trocken: Glaetter,
    nass: Glaetter,
    /// Frames in Folge, in denen nichts hereinkam.
    stumm: usize,
    loslassen: usize,
    leer: bool,
}

impl Koernerwolke {
    pub(crate) fn neu(rate: u32, bpm: f64, w: &Spurwerte) -> Self {
        let fs = (rate as f32).max(8_000.0);
        let speicher = (SPEICHER_S * fs) as usize;
        let [trocken, nass] = mischung(w.mix());
        let lage = Taktlage::neu(fs, bpm);
        Self {
            rate: fs,
            raster: w.wahl("pitchMode"),
            laenge: w.zahl("grainMs") * fs / 1_000.0,
            dichte: w.zahl("density"),
            streuung: w.zahl("scatterMs") * fs / 1_000.0,
            halbtoene: w.zahl("pitchSemis"),
            weite: w.zahl("pitchSpread"),
            rueckwaerts: w.zahl("reverse"),
            breite: w.zahl("width"),
            halten: w.zahl("hold") >= 0.5,
            fassungen: [speicher, speicher / 2, speicher / 4].map(Leitung::neu),
            ab: [Allpasskette::neu(); 2],
            vorher: [[0.0; 2]; 2],
            zaehler: 0,
            koerner: [Korn::default(); KOERNER],
            bis: 0.0,
            zufall: SAAT,
            lage,
            gitter: gitter(w.zahl("gridBeats")),
            punkt: 0.0,
            zuletzt: f64::NAN,
            anker: None,
            anker_lage: lage,
            schreibt: 1.0,
            trocken: Glaetter::neu(fs, 12.0, trocken),
            nass: Glaetter::neu(fs, 12.0, nass),
            stumm: 0,
            loslassen: (LOSLASSEN_S * fs) as usize,
            leer: true,
        }
    }

    /// Fester Zufall, 0 bis 1.
    fn wurf(&mut self) -> f32 {
        self.zufall ^= self.zufall << 13;
        self.zufall ^= self.zufall >> 17;
        self.zufall ^= self.zufall << 5;
        (self.zufall >> 8) as f32 / 16_777_216.0
    }

    /// Jedes Korn würfelt gleich oft: Ein Regler ändert sein Korn, nicht die Folge der übrigen.
    fn wuerfle(&mut self) -> [f32; 5] {
        [(); 5].map(|()| self.wurf())
    }

    /// Der nächste Rasterpunkt. Zwei Frames Spiel: Der eben erreichte ist bis auf Rundung schon da.
    fn raste(&mut self) {
        let je_frame = self.lage.je_frame();
        let anlauf = f64::from(ANLAUF_S * self.rate);
        let hier = self.lage.schlaege() + (anlauf + 2.0) * je_frame;
        self.punkt = (hier / self.gitter).floor() + 1.0;
        self.zaehle();
    }

    fn zaehle(&mut self) {
        let fern = (self.punkt * self.gitter - self.lage.schlaege()) / self.lage.je_frame();
        self.bis = (fern - f64::from(ANLAUF_S * self.rate)) as f32;
    }

    /// Nach einem Sprung oder einer Ruhe: Ein Punkt, der gerade erst vorbei ist, klingt noch, aber nie zweimal.
    fn steige_ein(&mut self) {
        let (hier, je_frame) = (self.lage.schlaege(), self.lage.je_frame());
        let eben = ((hier + 2.0 * je_frame) / self.gitter).floor();
        let vorbei = (hier - eben * self.gitter) / je_frame;
        if vorbei < NACHZUEGLER_S * f64::from(self.rate) && eben != self.zuletzt {
            self.punkt = eben;
            self.bis = 0.0;
        } else {
            self.raste();
        }
    }

    /// Ein Rasterpunkt mit null, einem oder zwei Körnern. Seine Nummer bestimmt den Zufall: Dieselbe Stelle im Stück klingt
    /// immer gleich.
    fn schlage(&mut self) {
        self.zufall = (SAAT ^ (self.punkt as i64 as u32).wrapping_mul(0x9e37_79b9)).max(1);
        self.zuletzt = self.punkt;
        let viele = 0.5 * self.dichte.sqrt();
        for schon in [0.0, 1.0] {
            let wuerfe = self.wuerfle();
            if wuerfe[0] < viele - schon {
                self.beginne(wuerfe);
            }
        }
        self.raste();
    }

    /// Wo ein Korn im Takt liest: auf dem Scheitel seines Fensters genau an einem früheren Rasterpunkt. Vorwärts liegt der
    /// Scheitel am Anfang, rückwärts am Ende; dort wartet das Korn, bis er auf den nächsten Punkt fällt. `naechste` ist der
    /// kleinste erlaubte Abstand.
    fn im_raster(
        &self,
        laenge: f32,
        tempo: f32,
        zurueck: bool,
        stelle: f32,
        naechste: f64,
    ) -> Stelle {
        let anlauf = (ANLAUF_S * self.rate).min(0.5 * laenge);
        let rest = laenge - anlauf;
        let steil = rest / anlauf.max(1.0e-3);
        let schritt = self.gitter / self.lage.je_frame();
        let bis_punkt = (self.punkt * self.gitter - self.lage.schlaege()) / self.lage.je_frame();
        // Der Rasterpunkt vor dem, der gerade dran ist; eingefroren zählt das Raster vom Augenblick des Drückens.
        let (letzter, raster) = match self.anker {
            None => (schritt - bis_punkt, schritt),
            Some(a) => {
                let u = self.anker_lage.schlaege() / self.gitter;
                let schritt = self.gitter / self.anker_lage.je_frame();
                (a + (u - u.floor()) * schritt, schritt)
            }
        };
        let (scheitel, warte, hinaus) = if zurueck {
            let fern = f64::from(rest) - bis_punkt;
            let warte = (fern / schritt).ceil().max(1.0) * schritt - fern;
            (-f64::from(tempo * rest), warte, f64::from(tempo * laenge))
        } else {
            (f64::from(tempo) * bis_punkt, 0.0, 0.0)
        };
        // Wer wartet, liest erst, wenn der Schreibkopf weiter ist; eingefroren steht er.
        let (naechste, letztes) = match self.anker {
            None => (naechste - warte, f64::from(SPEICHER_S * self.rate)),
            Some(_) => {
                let [ganz, ..] = &self.fassungen;
                (naechste, ganz.gueltig() as f64)
            }
        };
        let letztes = letztes.min(f64::from(SPEICHER_S * self.rate)) - RAND - hinaus;
        let schritte = |abstand: f64| (abstand - letzter - scheitel) / raster;
        let mut mindestens = schritte(naechste).ceil();
        if self.anker.is_none() && !zurueck {
            // Der Schlag, der gerade klingt, ist kein früherer: Zwei Millisekunden später klänge er doppelt.
            mindestens = mindestens.max(0.0);
        }
        let weite = (f64::from(self.streuung) / raster).round() + 1.0;
        let k = (mindestens + (f64::from(stelle) * weite).floor())
            .min(schritte(letztes).floor())
            .max(mindestens);
        Stelle {
            // Reicht das Eingefrorene für keinen Rasterpunkt, geht lückenlos vor genau.
            ort: (letzter + scheitel + k * raster).min(letztes).max(naechste),
            warte: warte as u32,
            kanten: if zurueck { [1.0, steil] } else { [steil, 1.0] },
            dt: 1.0 / rest.max(1.0),
            dichte: 0.5 * self.dichte.sqrt() * laenge / schritt as f32,
        }
    }

    /// Das nächste Korn.
    fn beginne(&mut self, [abstand, stelle, hoehe, richtung, seite]: [f32; 5]) {
        let weite = self.weite;
        let versatz = match self.raster {
            0 => 12.0 * weite * weite * (2.0 * hoehe - 1.0),
            raster => {
                // Der Wurf sagt zugleich, ob es springt und wohin.
                let ziele: &[f32] = if raster == 1 {
                    &[-12.0, 12.0]
                } else {
                    &[-12.0, -5.0, 7.0, 12.0]
                };
                let platz = hoehe / weite.max(1.0e-6) * ziele.len() as f32;
                ziele.get(platz as usize).copied().unwrap_or(0.0)
            }
        };
        let halbtoene = self.halbtoene + versatz;
        let tempo = (halbtoene / 12.0).exp2().clamp(0.25, 4.0);
        let zurueck = richtung < self.rueckwaerts;
        let im_takt = self.gitter > 0.0;
        let (mut laenge, mut streuung) = (self.laenge, self.streuung);
        if let Some(a) = self.anker {
            // Reicht es nicht, wird das Korn kürzer, statt ein Loch zu lesen; im Takt bleibt dabei ein Rasterschritt
            // frei, damit seine Stelle rasten kann.
            let [ganz, ..] = &self.fassungen;
            let da = (ganz.gueltig() as f64 - a - 2.0 * RAND).max(1.0) as f32;
            if im_takt {
                let schritt = (self.gitter / self.anker_lage.je_frame()) as f32;
                laenge = laenge.min((da - schritt).max(0.25 * da) / tempo);
            } else if tempo * laenge + streuung > da {
                let teil = da / (tempo * laenge + streuung);
                laenge *= teil;
                streuung *= teil;
            }
        }
        if !im_takt {
            self.bis += (laenge / self.dichte * (0.5 + abstand)).max(1.0);
        }
        let weg = f64::from(tempo * laenge);
        // Vorwärts darf es den Schreibkopf nie einholen, eingefroren nie den Augenblick des Drückens.
        let vorlauf = match self.anker {
            _ if zurueck => 0.0,
            Some(_) => weg,
            None => (weg - f64::from(laenge)).max(0.0),
        };
        let naechste = RAND + self.anker.unwrap_or(0.0) + vorlauf;
        let Stelle {
            ort,
            warte,
            kanten,
            dt,
            dichte,
        } = if im_takt {
            self.im_raster(laenge, tempo, zurueck, stelle, naechste)
        } else {
            Stelle {
                ort: naechste + f64::from(stelle * streuung),
                warte: 0,
                kanten: [1.0; 2],
                dt: 2.0 * (1.0 / laenge.max(1.0)),
                dichte: self.dichte,
            }
        };
        let Some(korn) = self.koerner.iter_mut().find(|k| !k.klingt) else {
            return;
        };
        let eng = (1.0 - self.rueckwaerts)
            / (1.0 + (streuung / self.rate * 125.0).powi(2))
            / (1.0 + (2.0 * halbtoene).powi(2));
        let leistung = 0.406 * dichte;
        let gleich = 0.533 * dichte;
        let pegel = 1.0
            / (leistung + eng * (gleich * gleich - leistung))
                .max(1.0)
                .sqrt();
        let p = self.breite * (2.0 * seite - 1.0);
        *korn = Korn {
            klingt: true,
            folgt: self.anker.is_none(),
            abstand: ort,
            tempo: f64::from(if zurueck { -tempo } else { tempo }),
            warte,
            t: -1.0 / kanten[0],
            dt,
            kanten,
            ende: 1.0 / kanten[1],
            pegel: [1.0 - p, 1.0 + p].map(|x| pegel * x.max(0.0).sqrt()),
            fassung: if tempo <= 1.4 {
                0
            } else if tempo <= 2.4 {
                1
            } else {
                2
            },
        };
    }

    /// Schreibt in alle drei Fassungen; gibt zurück, wie weit der Schreibkopf rückte. Eingefroren steht er.
    fn schreibe(&mut self, x: [f32; 2]) -> f64 {
        let will = self.halten && self.stumm <= self.loslassen;
        if !will {
            self.anker = None;
        } else if self.anker.is_none() {
            // Erst wenn die Streuung gefüllt ist und darin etwas klingt; im Takt mindestens zwei Rasterschritte.
            let mut weit = (self.streuung + self.laenge) as usize;
            if self.gitter > 0.0 {
                let zwei = (2.0 * self.gitter / self.lage.je_frame()) as usize;
                weit = weit.max(zwei.min((0.8 * SPEICHER_S * self.rate) as usize));
            }
            let [ganz, ..] = &self.fassungen;
            if ganz.gueltig() > weit && ganz.still() < weit {
                self.anker = Some(0.0);
                self.anker_lage = self.lage;
            }
        }
        let anhalten = self.anker.is_some() && !self.koerner.iter().any(|k| k.klingt && k.folgt);
        if anhalten && self.schreibt == 0.0 {
            return 0.0;
        }
        let schritt = if anhalten { -1.0 } else { 1.0 } / BLENDE;
        self.schreibt = (self.schreibt + schritt).clamp(0.0, 1.0);
        let x = x.map(|x| rein(x * self.schreibt));
        if let Some(a) = &mut self.anker {
            *a += 1.0;
        }

        let [ganz, halb, viertel] = &mut self.fassungen;
        ganz.schreibe(x);
        if self.zaehler & 1 == 0 {
            self.vorher[0] = x;
        } else {
            let h = self.ab[0]
                .hinunter(&HALBBAND_FEIN, [self.vorher[0], x])
                .map(rein);
            halb.schreibe(h);
            if self.zaehler & 2 == 0 {
                self.vorher[1] = h;
            } else {
                viertel.schreibe(
                    self.ab[1]
                        .hinunter(&HALBBAND_FEIN, [self.vorher[1], h])
                        .map(rein),
                );
            }
        }
        self.zaehler = (self.zaehler + 1) & 3;
        1.0
    }

    /// Wahr, wenn nichts mehr klingt und nichts Klingendes mehr zu lesen ist.
    fn ausgeklungen(&mut self) -> bool {
        for a in &mut self.ab {
            a.raeume();
        }
        // So weit zurück reicht jedes Korn, das jetzt noch beginnen oder klingen kann.
        let weit = (SPEICHER_S * self.rate) as usize - 2 * RAND as usize;
        self.anker.is_none()
            && self.schreibt == 1.0
            && self
                .fassungen
                .iter()
                .zip([1, 2, 4])
                .all(|(f, n)| f.still() > weit / n)
            && self.trocken.fest().is_some()
            && self.nass.fest().is_some()
    }

    fn ruhe(&mut self) {
        self.fassungen.iter_mut().for_each(Leitung::leere);
        self.ab = [Allpasskette::neu(); 2];
        self.vorher = [[0.0; 2]; 2];
        self.zaehler = 0;
        self.koerner = [Korn::default(); KOERNER];
        self.leer = true;
    }
}

impl Spureffekt for Koernerwolke {
    fn parameter(&mut self, name: &str, wert: f64) {
        if !wert.is_finite() {
            return;
        }
        let wert = wert as f32;
        let frames = self.rate / 1_000.0;
        match name {
            "grainMs" | "density" => {
                if name == "density" {
                    self.dichte = wert.clamp(0.25, 16.0);
                } else {
                    self.laenge = wert.clamp(10.0, 500.0) * frames;
                }
                // Wer aus den Tropfen heraus dreht, wartet nicht auf den nächsten.
                if self.gitter == 0.0 {
                    self.bis = self.bis.min(1.5 * self.laenge / self.dichte);
                }
            }
            "gridBeats" => {
                self.gitter = gitter(wert);
                if self.gitter > 0.0 {
                    self.raste();
                } else {
                    self.bis = self.bis.min(1.5 * self.laenge / self.dichte);
                }
            }
            "scatterMs" => self.streuung = wert.clamp(0.0, 2_000.0) * frames,
            "pitchSemis" => self.halbtoene = wert.clamp(-24.0, 24.0),
            "pitchSpread" => self.weite = wert.clamp(0.0, 1.0),
            "reverse" => self.rueckwaerts = wert.clamp(0.0, 1.0),
            "width" => self.breite = wert.clamp(0.0, 1.0),
            "hold" => self.halten = wert >= 0.5,
            "mix" => {
                let [trocken, nass] = mischung(wert);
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
        let y = self.frame(links, rechts);
        self.lage.weiter();
        y
    }

    fn steht(&self) -> bool {
        self.halten
    }

    fn ruht(&self) -> bool {
        self.leer
    }

    fn tempo(&mut self, bpm: f64) {
        self.lage.tempo(bpm);
        if self.gitter > 0.0 {
            self.zaehle();
        }
    }

    fn lauf_beginnt(&mut self) {
        self.zufall = SAAT;
        self.zuletzt = f64::NAN;
        self.lage.beginne();
        if self.gitter > 0.0 {
            self.steige_ein();
        }
    }

    fn schlaglage(&mut self, schlaege: f64) {
        if self.lage.setze(schlaege) && self.gitter > 0.0 {
            self.steige_ein();
        }
    }
}

impl Koernerwolke {
    #[inline]
    fn frame(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        let x = [rein(links), rein(rechts)];
        let stille = x == [0.0; 2];
        if self.leer {
            if stille {
                return (0.0, 0.0);
            }
            self.leer = false;
            self.stumm = 0;
            self.bis = 0.0;
            if self.gitter > 0.0 {
                self.steige_ein();
            }
        }
        self.stumm = if stille {
            self.stumm.saturating_add(1)
        } else {
            0
        };
        if stille && self.stumm.is_multiple_of(64) && self.ausgeklungen() {
            self.ruhe();
            return (0.0, 0.0);
        }

        let vor = self.schreibe(x);
        self.bis -= 1.0;
        if self.bis <= 0.0 {
            if self.gitter > 0.0 {
                self.schlage();
            } else {
                let wuerfe = self.wuerfle();
                self.beginne(wuerfe);
            }
        }
        let mut wolke = [0.0f32; 2];
        for k in self.koerner.iter_mut().filter(|k| k.klingt) {
            if k.warte > 0 {
                k.warte -= 1;
                k.abstand += vor;
                continue;
            }
            k.t += k.dt;
            if k.t >= k.ende {
                k.klingt = false;
                continue;
            }
            k.abstand += vor - k.tempo;
            // Die gröberen Fassungen stehen auf ihrem letzten Wert, bis zwei oder vier Frames voll sind.
            let (grob, rest) = match k.fassung {
                0 => (1.0, 0),
                1 => (0.5, self.zaehler & 1),
                _ => (0.25, self.zaehler),
            };
            let Some(fassung) = self.fassungen.get(k.fassung) else {
                continue;
            };
            let y = fassung.lies(((k.abstand - rest as f64) * grob).max(3.0));
            let t = k.t * if k.t < 0.0 { k.kanten[0] } else { k.kanten[1] };
            let f = 1.0 - t * t;
            let f = f * f;
            wolke[0] += f * k.pegel[0] * y[0];
            wolke[1] += f * k.pegel[1] * y[1];
        }
        let (trocken, nass) = (self.trocken.naechstes(), self.nass.naechstes());
        (
            trocken * x[0] + nass * wolke[0],
            trocken * x[1] + nass * wolke[1],
        )
    }
}

/// Der Rasterabstand in Schlägen, auf ein Sechsundneunzigstel genau: So ist eine Triole auch nach tausend Takten eine.
fn gitter(schlaege: f32) -> f64 {
    (f64::from(schlaege.clamp(0.0, 1.0)) * 96.0).round() / 96.0
}

#[cfg(test)]
mod tests {
    use super::super::spureffekt::probe::{
        RATE, Rauschen, bau, groesster_schritt, haelt_extreme_aus, miss_kosten, ruhe_ist_bitgleich,
    };
    use super::*;
    use crate::projekt::EffectKind::GrainCloud;
    use std::f64::consts::TAU;

    fn sinus(hz: f64, n: usize) -> f32 {
        (TAU * hz * n as f64 / f64::from(RATE)).sin() as f32
    }

    /// Betrag bei `hz` (samt der Breite, die das Fenster der Körner gibt), in dB. Mit Fenster: Die harten Kanten eines
    /// Ausschnitts streuen sonst so viel, dass neben einem lauten Ton nach 50 dB nichts mehr zu sehen ist.
    fn band(y: &[f32], hz: f64, breit: f64) -> f64 {
        let mut summe = 0.0;
        for k in -8..=8 {
            let f = hz + f64::from(k) * breit / 8.0;
            let (mut re, mut im) = (0.0, 0.0);
            for (n, x) in y.iter().enumerate() {
                let w = TAU * f * n as f64 / f64::from(RATE);
                let x = f64::from(*x)
                    * (std::f64::consts::PI * n as f64 / y.len() as f64)
                        .sin()
                        .powi(4);
                re += x * w.cos();
                im += x * w.sin();
            }
            summe += re * re + im * im;
        }
        10.0 * (summe + 1.0e-12).log10()
    }

    fn effektiv(y: &[f32]) -> f32 {
        (y.iter().map(|y| y * y).sum::<f32>() / y.len() as f32).sqrt()
    }

    fn nass(
        e: &mut dyn Spureffekt,
        ton: &dyn Fn(usize) -> f32,
        von: usize,
        bis: usize,
    ) -> Vec<f32> {
        (0..bis)
            .map(|n| e.schritt(ton(n), ton(n)).0)
            .skip(von)
            .collect()
    }

    /// Eine Oktave höher klingt der Ton doppelt so hoch, und was über die halbe Rate käme, fehlt, statt zurückzufalten.
    #[test]
    fn tonhoehe_ohne_spiegeltoene() {
        let halb = |halbtoene: f64| {
            bau(
                GrainCloud,
                1.0,
                &[("pitchSemis", halbtoene), ("reverse", 0.0), ("width", 0.0)],
                &[],
            )
        };
        for (halbtoene, hz, soll) in [
            (12.0, 1_000.0, 2_000.0),
            (-12.0, 1_000.0, 500.0),
            (24.0, 900.0, 3_600.0),
        ] {
            let y = nass(
                &mut *halb(halbtoene),
                &|n| 0.5 * sinus(hz, n),
                48_000,
                96_000,
            );
            assert!(
                band(&y, soll, 24.0) > band(&y, hz, 24.0) + 50.0,
                "{halbtoene}"
            );
        }
        // 15 kHz eine Oktave höher wären 30 kHz, gespiegelt 18 kHz.
        let laut = nass(
            &mut *halb(0.0),
            &|n| 0.5 * sinus(15_000.0, n),
            48_000,
            96_000,
        );
        let hoch = nass(
            &mut *halb(12.0),
            &|n| 0.5 * sinus(15_000.0, n),
            48_000,
            96_000,
        );
        assert!(
            effektiv(&hoch) < 0.001 * effektiv(&laut),
            "{}",
            effektiv(&hoch)
        );
    }

    /// Wolke und Eingang sind gleich laut, dicht und locker, verstreut und eng.
    #[test]
    fn so_laut_wie_der_eingang() {
        for (dichte, streuung) in [
            (2.5, 400.0),
            (6.0, 400.0),
            (16.0, 1_000.0),
            (4.0, 0.0),
            (12.0, 0.0),
        ] {
            let mut e = bau(
                GrainCloud,
                1.0,
                &[
                    ("density", dichte),
                    ("scatterMs", streuung),
                    ("reverse", 0.0),
                    ("width", 0.0),
                ],
                &[],
            );
            let mut r = Rauschen(0x1111_2222);
            let ein: Vec<f32> = (0..192_000).map(|_| 0.3 * r.wert()).collect();
            let y = nass(&mut *e, &|n| ein[n], 96_000, 192_000);
            let db = 20.0 * (effektiv(&y) / effektiv(&ein)).log10();
            assert!(
                db.abs() < 2.0,
                "Dichte {dichte}, Streuung {streuung}: {db} dB"
            );
        }
    }

    #[test]
    fn eingefroren_bleibt_der_klang_stehen() {
        let mut e = bau(
            GrainCloud,
            1.0,
            &[("scatterMs", 500.0), ("reverse", 0.0), ("width", 0.0)],
            &[],
        );
        nass(&mut *e, &|n| 0.4 * sinus(440.0, n), 0, 96_000);
        e.parameter("hold", 1.0);
        let y = nass(&mut *e, &|n| 0.4 * sinus(1_300.0, n), 48_000, 192_000);
        assert!(band(&y, 440.0, 24.0) > band(&y, 1_300.0, 24.0) + 60.0);
        // Stille danach: Es bleibt, und nach dem Lösen klingt es aus.
        let y = nass(&mut *e, &|_| 0.0, 0, 480_000);
        assert!(effektiv(&y[432_000..]) > 0.1);
        e.parameter("hold", 0.0);
        nass(&mut *e, &|_| 0.0, 0, 400_000);
        assert!(e.ruht());
    }

    /// Früh eingefroren und hoch gestimmt: Kein Korn liest vor den Anfang. Die leisesten 10 ms sind so laut wie mit vollem
    /// Speicher. Im Takt laufen alle vorwärts: Ein Korn, das auf den nächsten Schlag zuschwillt, lässt davor Luft.
    #[test]
    fn frueh_eingefroren_ohne_loecher() {
        let leiseste = |vorlauf: usize, gitter: f64| {
            let mut e = bau(
                GrainCloud,
                1.0,
                &[
                    ("grainMs", 300.0),
                    ("scatterMs", 100.0),
                    ("density", 12.0),
                    ("pitchSemis", 24.0),
                    ("width", 0.0),
                    ("reverse", if gitter > 0.0 { 0.0 } else { 0.2 }),
                    ("gridBeats", gitter),
                ],
                &[],
            );
            let mut r = Rauschen(0x3333_4444);
            for _ in 0..vorlauf {
                let x = 0.3 * r.wert();
                e.schritt(x, x);
            }
            e.parameter("hold", 1.0);
            let y = nass(&mut *e, &|_| 0.0, 48_000, 192_000);
            let fenster = y.as_chunks::<480>().0.iter().map(|f| effektiv(f));
            fenster.fold(f32::MAX, f32::min) / effektiv(&y)
        };
        for (vorlauf, gitter) in [(19_400, 0.0), (240_000, 0.0), (19_400, 0.125)] {
            let l = leiseste(vorlauf, gitter);
            assert!(l > 0.2, "nach {vorlauf} Frames, Raster {gitter}: {l}");
        }
    }

    /// Im Takt: Anschläge auf Sechzehnteln kommen wieder auf Sechzehnteln, auch eine Oktave höher, rückwärts und gestreut,
    /// nie dazwischen. Davor schwieg die Spur, und die Wolke schlief.
    #[test]
    fn koerner_fallen_auf_den_schlag() {
        // 128 BPM: ein Sechzehntel sind 5 625 Frames.
        const SCHRITT: usize = 5_625;
        for (halbtoene, rueckwaerts, streuung) in [
            (0.0, 0.0, 0.0),
            (12.0, 0.0, 0.0),
            (0.0, 1.0, 0.0),
            (0.0, 0.0, 500.0),
        ] {
            let mut e = bau(
                GrainCloud,
                1.0,
                &[
                    ("gridBeats", 0.25),
                    ("grainMs", 60.0),
                    ("scatterMs", streuung),
                    ("pitchSemis", halbtoene),
                    ("reverse", rueckwaerts),
                    ("width", 0.0),
                ],
                &[],
            );
            let anschlag = 8 * SCHRITT;
            let mut laut = Vec::new();
            for n in 0..20 * SCHRITT {
                let x = if n >= anschlag && n % SCHRITT < 48 {
                    0.4 * sinus(1_000.0, n % SCHRITT)
                } else {
                    0.0
                };
                let y = e.schritt(x, x).0;
                if y.abs() > 0.2 {
                    laut.push(n);
                }
            }
            assert!(!laut.is_empty(), "{halbtoene} {rueckwaerts} {streuung}");
            for n in laut {
                assert!(n > anschlag + SCHRITT / 2, "nicht vorher: {n}");
                let ab = ((n + SCHRITT / 2) % SCHRITT) as i64 - (SCHRITT / 2) as i64;
                assert!((-60..=60).contains(&ab), "{halbtoene} {rueckwaerts}: {ab}");
            }
        }
    }

    #[test]
    fn ruhe_ist_bitgleich_ohne_und_mit_gerechneten_pausen() {
        ruhe_ist_bitgleich(
            &|| {
                bau(
                    GrainCloud,
                    0.5,
                    &[("pitchSpread", 0.6)],
                    &[("pitchMode", "fifths")],
                )
            },
            &[
                ("grainMs", 30.0),
                ("density", 9.0),
                ("pitchSemis", 12.0),
                ("mix", 0.9),
            ],
            6 * RATE as usize,
        );
        ruhe_ist_bitgleich(
            &|| bau(GrainCloud, 0.5, &[("gridBeats", 0.125)], &[]),
            &[("gridBeats", 0.25), ("density", 9.0), ("reverse", 0.5)],
            6 * RATE as usize,
        );
    }

    #[test]
    fn sechzig_sekunden_an_den_anschlaegen() {
        for raster in ["free", "fifths"] {
            haelt_extreme_aus(GrainCloud, &[("pitchMode", raster)], 6.0);
        }
    }

    #[test]
    fn regler_springen_ohne_knack() {
        for (name, bis) in [
            ("grainMs", 10.0),
            ("density", 16.0),
            ("scatterMs", 2_000.0),
            ("pitchSemis", -24.0),
            ("reverse", 1.0),
            ("width", 0.0),
            ("hold", 1.0),
            ("mix", 1.0),
            ("gridBeats", 0.25),
        ] {
            let mut e = bau(GrainCloud, 0.5, &[], &[]);
            let (ruhig, sprung) = groesster_schritt(&mut *e, &|n| 0.3 * sinus(200.0, n), &|e| {
                e.parameter(name, bis)
            });
            // Die Wolke schwankt selbst im Pegel; ein Knack wäre ein Vielfaches davon.
            assert!(
                sprung < 2.0 * ruhig + 0.005,
                "{name}: {sprung} statt {ruhig}"
            );
        }
    }

    #[test]
    #[ignore = "Messung: cargo test --profile probe kosten -- --ignored --nocapture"]
    fn kosten() {
        for (wort, dichte) in [("Vorgabe", 4.0), ("dicht", 16.0)] {
            miss_kosten(
                &format!("Körnerwolke {wort}"),
                &mut *bau(GrainCloud, 0.5, &[("density", dichte)], &[]),
            );
        }
    }
}
