//! Der Drop: halten spannt, loslassen landet auf der nächsten Eins.
//!
//! Echtzeit-Zone. Aller Speicher (der Hall) entsteht in [`Spannung::neu`]; danach wird nur gerechnet.
//!
//! Halten: Der Bass ist in 20 ms weg, der Hochpass steigt über vier Takte weiter. Im zweiten Takt friert der Beat zum
//! Wirbel ein (Viertel, Achtel, Sechzehntel; die Scheibe liest `Griffe::zeit` wie beim Stottern), er wird höher und lauter,
//! Rauschen geht auf, der Raum wächst.

use super::{
    Beiwert, DropStand, Filter, Frosthall, Halt, Raster, Ring, TAKT, geraeumt, misch, weich,
};
use std::f32::consts::PI;

/// Nach frühestens so vielen Schlägen ist die Fahrt oben, immer auf einer Eins. Wer bis einen halben Schlag vor der Eins drückt,
/// meint diese: Es sind vier Takte.
const AUFBAU: f64 = 12.5;
const FRIST: f64 = 1.0 / 16.0;
const RUCK: f64 = 0.3;
/// Der Weg in die Stille.
const ZU_MS: f32 = 6.0;
/// So lange vor der Eins geht es wieder auf: Der Anschlag der Kick bleibt ganz.
const AUF_MS: f32 = 2.0;
/// So lange klingt der Einschlag.
const EINSCHLAG_S: f32 = 1.4;
/// Der Ton darin setzt nach der Kick ein, fällt und ist dann weg.
const TON_AB_S: f32 = 0.04;
const TON_S: f32 = 0.5;
const TON_VON: f32 = 55.0;
const TON_BIS: f32 = 42.0;

pub(super) struct Ausgabe {
    pub signal: [f32; 2],
    pub gelandet: bool,
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Landung {
    /// Die Hand hält.
    Nein,
    /// Losgelassen. Das Ziel steht erst im nächsten Frame fest: Dann gilt der eben gelesene Takt.
    Bestellt,
    Auf {
        still: u64,
        eins: u64,
    },
}

/// Der Einschlag überlebt den Griff: Er klingt auf dem Original aus, auch wenn schon wieder gedrückt ist.
#[derive(Debug, Clone, Copy)]
struct Einschlag {
    lebt: bool,
    k: u32,
    ton: Ton,
    /// Die Drehung auf die Phase der Kick.
    drehung: [f32; 2],
    becken: f32,
    /// Darüber geht die Summe nicht: die Spitze der Musik.
    decke: f32,
    /// Beim Abbruch blendet er aus.
    aus: f32,
    aus_schritt: f32,
}

/// Der Ton des Einschlags: ein fallender Sinus, der nur auffüllt, was die Tiefen der Musik unter ihm frei lassen.
#[derive(Debug, Clone, Copy)]
struct Ton {
    k: u32,
    phase: f32,
    hz: f32,
    /// So laut wird er höchstens, und so weit füllt er auf.
    pegel: f32,
    decke: f32,
    tief: f32,
    huelle: f32,
}

const TON: Ton = Ton {
    k: 0,
    phase: 0.0,
    hz: TON_VON,
    pegel: 0.0,
    decke: 0.0,
    tief: 0.0,
    huelle: 0.0,
};

const KEIN_EINSCHLAG: Einschlag = Einschlag {
    lebt: false,
    k: 0,
    ton: TON,
    drehung: [1.0, 0.0],
    becken: 0.0,
    decke: 1.0,
    aus: 1.0,
    aus_schritt: 0.0,
};

/// Ein Trommelschlag des Wirbels, von Frame zu Frame weitergerechnet.
#[derive(Debug, Clone, Copy)]
struct Trommel {
    /// Der wievielte Hieb welcher Länge (in Schlägen).
    hieb: f64,
    teil: f64,
    pegel: f32,
    ton: f32,
    /// So viel höher setzt er an.
    knick: f32,
    phase: f32,
}

/// So schnell verklingen Schlag, Ton und Knick, in Sekunden.
const TROMMEL_S: [f32; 3] = [0.045, 0.05, 0.008];

#[derive(Debug, Clone, Copy, Default)]
struct Stand {
    hoch: [Beiwert; 2],
    band: Beiwert,
    fell: Beiwert,
    becken: [Beiwert; 2],
    musik: f32,
    rauschen: f32,
    schlag: f32,
    schlag_hz: f32,
    breite: f32,
    raum: f32,
}

#[derive(Debug)]
pub(super) struct Spannung {
    rate: f32,
    /// Die Fahrt steigt von `von` (bei `seit`) auf 1 (bei `voll`).
    von: f32,
    seit: u64,
    voll: f64,
    /// 0: Original, dann Viertel, Achtel, Sechzehntel, beim Landen Zweiunddreißigstel. Und wo die nächste beginnt.
    stufe: u8,
    naechste: u64,
    landung: Landung,
    /// Das Tor in die Stille, 1: offen.
    offen: f32,
    stand: Stand,
    hoch: [Filter; 2],
    band: Filter,
    fell: Filter,
    becken: [Filter; 2],
    /// Mittlere Leistung der Musik über einen Takt.
    laut: f32,
    /// Dasselbe über eine knappe Drittelsekunde, daneben die dünne Musik.
    kurz: [f32; 2],
    verlust: f32,
    gemessen: u32,
    hall: Frosthall,
    /// So viele Frames braucht der Hall noch, bis er leer ist.
    hall_rest: u32,
    zufall: u64,
    trommel: Trommel,
    /// Je Frame bleibt so viel vom Trommelschlag (`TROMMEL_S`).
    bleibt: [f32; 3],
    /// Die Spitze der Musik: die lauteste Stelle der letzten ein bis zwei Takte. Eine Pause im Stück macht den Drop nicht leiser.
    spitze: f32,
    takt_jetzt: f32,
    takt_davor: f32,
    takt_rest: u32,
    kick_ab: u64,
    kick_ton: Ton,
    kick: [f32; 2],
    einschlag: Einschlag,
}

impl Spannung {
    pub(super) fn neu(rate: f32) -> Self {
        Self {
            rate,
            von: 0.0,
            seit: 0,
            voll: 1.0,
            stufe: 0,
            naechste: u64::MAX,
            landung: Landung::Nein,
            offen: 1.0,
            stand: Stand::default(),
            hoch: [Filter::default(); 2],
            band: Filter::default(),
            fell: Filter::default(),
            becken: [Filter::default(); 2],
            laut: 0.0,
            kurz: [0.0; 2],
            verlust: 1.0,
            gemessen: 0,
            hall: Frosthall::neu(rate),
            hall_rest: 0,
            zufall: 0x9E37_79B9_7F4A_7C15,
            trommel: Trommel {
                hieb: f64::NAN,
                teil: 0.0,
                pegel: 0.0,
                ton: 0.0,
                knick: 0.0,
                phase: 0.0,
            },
            bleibt: TROMMEL_S.map(|s| (-1.0 / (s * rate)).exp()),
            spitze: 0.0,
            takt_jetzt: 0.0,
            takt_davor: 0.0,
            takt_rest: 0,
            kick_ab: 0,
            kick_ton: TON,
            kick: [0.0; 2],
            einschlag: KEIN_EINSCHLAG,
        }
    }

    /// Nichts klingt mehr nach.
    #[inline]
    pub(super) fn ruht(&self) -> bool {
        !self.einschlag.lebt && self.hall_rest == 0
    }

    /// Die Länge der Scheibe in Schlägen, `None`: Das Original läuft.
    pub(super) fn scheibe(&self) -> Option<f64> {
        (self.stufe > 0).then(|| 2.0 / f64::from(1u32 << self.stufe))
    }

    /// Der Griff setzt ein. Kommt der Takt erst danach an, geschieht es im selben Frame noch einmal: Dann bleibt ein Loslassen, das
    /// schon bestellt ist, bestellt.
    pub(super) fn beginne(&mut self, ring: &Ring, raster: Raster, t: u64) {
        if self.seit != t {
            self.landung = Landung::Nein;
        }
        self.von = 0.0;
        self.seit = t;
        self.voll = raster.naechste(t, TAKT, AUFBAU);
        self.stufe = 0;
        self.naechste = self.wechsel(raster);
        self.offen = 1.0;
        self.hoch.iter_mut().for_each(Filter::leeren);
        self.band.leeren();
        self.fell.leeren();
        self.gemessen = 0;
        self.kurz = [0.0; 2];
        self.verlust = 1.0;
        self.stand.musik = 1.0;
        // Wie laut ist die Musik? Jeder 64. Frame des letzten Takts genügt.
        let n = (TAKT * raster.schlag) as u64 / 64;
        let (mut spitze, mut leistung) = (0.0f32, 0.0f32);
        for i in 1..=n {
            let x = ring.lies(t.saturating_sub(64 * i));
            spitze = spitze.max(x[0].abs()).max(x[1].abs());
            leistung += 0.5 * (x[0] * x[0] + x[1] * x[1]);
        }
        self.laut = leistung / n.max(1) as f32;
        self.spitze = spitze;
        self.takt_davor = spitze;
        self.takt_jetzt = 0.0;
        self.takt_rest = (TAKT * raster.schlag) as u32;
        // Die letzte Eins, deren Kick schon ganz im Ring steht.
        let ganz = f64::from((TON_AB_S + TON_S) * self.rate) / raster.schlag;
        let eins = ((raster.lage(t) - ganz) / TAKT).floor() * TAKT;
        self.kick_ab = raster.frame(eins).max(0.0).round() as u64;
        self.kick_ton = self.ton(1.0);
        self.kick = [0.0; 2];
    }

    /// So stark ist der Einschlag: an der Spitze der Musik gemessen, aber nie mehr als zehn Dezibel über ihrer mittleren Stärke. Auf
    /// einem leisen Akkord mit scharfem Anschlag schlüge er sonst alles tot.
    fn wucht(&self) -> f32 {
        self.spitze.min(3.2 * self.laut.sqrt())
    }

    fn ton(&self, staerke: f32) -> Ton {
        Ton {
            pegel: 0.75 * self.wucht() * staerke,
            decke: 0.95 * self.spitze,
            ..TON
        }
    }

    /// Die Hand lässt los.
    pub(super) fn lande(&mut self) {
        if self.landung == Landung::Nein {
            self.landung = Landung::Bestellt;
        }
    }

    /// Die Hand greift vor der Eins wieder zu: Die Spannung steigt weiter, wo sie steht, in Sechzehnteln.
    pub(super) fn halte_weiter(&mut self, raster: Raster, t: u64) {
        if let Landung::Auf { .. } = self.landung {
            let p = self.fahrt(t);
            self.von = p;
            self.seit = t;
            self.voll = raster.naechste(t, TAKT, f64::from(1.0 - p) * AUFBAU);
            self.stufe = 2;
            self.naechste = t;
        }
        self.landung = Landung::Nein;
    }

    /// Wo die nächste Stufe des Wirbels beginnt: die drei letzten Takte vor dem Gipfel, jeder auf seiner Eins.
    fn wechsel(&self, raster: Raster) -> u64 {
        let takte = 3.0 - f64::from(self.stufe.min(3));
        (self.voll - takte * TAKT * raster.schlag).round() as u64
    }

    /// Sofort und ohne Einschlag; einer, der schon klingt, blendet mit aus.
    pub(super) fn brich_ab(&mut self, schritt: f32) {
        self.landung = Landung::Nein;
        self.einschlag.aus_schritt = schritt;
    }

    pub(super) fn stand(&self, raster: Raster, t: u64) -> DropStand {
        // Der Gipfel liegt auf einer Eins: Von ihm aus rückwärts zählen die vier Takte. Beim Landen liegt er woanders, dort gilt
        // die Lage im Takt.
        let schlaege = match self.landung {
            Landung::Nein if self.voll > t as f64 => {
                4.0 * TAKT - (self.voll - t as f64) / raster.schlag
            }
            _ => 4.0 * TAKT + raster.lage(t).rem_euclid(TAKT),
        };
        DropStand {
            schlaege: schlaege as f32,
            schlag_s: raster.schlag as f32 / self.rate,
            eins_s: match self.landung {
                Landung::Auf { eins, .. } => Some(eins.saturating_sub(t) as f32 / self.rate),
                _ => None,
            },
        }
    }

    /// Wie weit die Fahrt ist, 0 bis 1.
    pub(super) fn fahrt(&self, t: u64) -> f32 {
        let weg = t.saturating_sub(self.seit) as f64 / (self.voll - self.seit as f64).max(1.0);
        self.von + (1.0 - self.von) * weg.min(1.0) as f32
    }

    /// Um so viel schneller liest der Wirbel seine Scheibe: Ab den Achteln steigt er bis zur Oktave.
    pub(super) fn hoehe(&self, t: u64) -> f64 {
        if self.stufe < 2 {
            return 1.0;
        }
        let p = f64::from(self.fahrt(t));
        ((2.0 * p - 1.0).clamp(0.0, 1.0)).powf(1.3).exp2()
    }

    /// Vor allem anderen in jedem Frame, solange der Griff steht: Beginnt hier eine neue Stufe des Wirbels?
    #[inline]
    pub(super) fn schalte(&mut self, raster: Raster, t: u64) -> bool {
        if self.landung == Landung::Bestellt {
            return self.ziele(raster, t);
        }
        if let Landung::Auf { still, .. } = self.landung {
            // In der Stille geht der Wirbel, damit auf der Eins das Original steht.
            let jetzt = self.stufe > 0 && t >= still;
            if jetzt {
                self.stufe = 0;
            }
            return jetzt;
        }
        if t < self.naechste {
            return false;
        }
        self.stufe = (self.stufe + 1).min(3);
        self.naechste = if self.stufe < 3 {
            self.wechsel(raster)
        } else {
            u64::MAX
        };
        true
    }

    /// Losgelassen: Wo liegt die Eins, und ab wann ist es still?
    fn ziele(&mut self, raster: Raster, t: u64) -> bool {
        let eins = raster.naechste(t, raster.takt, FRIST);
        let zu = f64::from(ZU_MS * self.rate / 1000.0);
        let still = (eins - raster.schlag).max(t as f64 + zu);
        self.landung = Landung::Auf {
            still: still.round() as u64,
            eins: eins.round() as u64,
        };
        let p = self.fahrt(t);
        self.von = p;
        self.seit = t;
        self.naechste = u64::MAX;
        if still - t as f64 >= RUCK * raster.schlag {
            self.voll = still;
            self.stufe = 4;
            return true;
        }
        self.voll = f64::INFINITY;
        false
    }

    #[inline]
    fn rauschen(&mut self) -> [f32; 2] {
        // xorshift64: zwei Hälften, zwei Seiten.
        let mut z = self.zufall;
        z ^= z << 13;
        z ^= z >> 7;
        z ^= z << 17;
        self.zufall = z;
        let f = |x: u32| x as i32 as f32 * (1.0 / 2_147_483_648.0);
        [f(z as u32), f((z >> 32) as u32)]
    }

    /// Ein Frame hinter allen anderen Griffen. `x` ist, was sie daraus gemacht haben.
    #[inline]
    pub(super) fn schritt(
        &mut self,
        x: [f32; 2],
        original: [f32; 2],
        ring: &Ring,
        raster: Raster,
        h: &Halt,
        t: u64,
    ) -> Ausgabe {
        let mut gelandet = false;
        let mut aus = x;
        if h.blende > 0.0 {
            self.miss_spitze(original, raster);
            self.hoere_kick(ring);
            match self.landung {
                Landung::Auf { eins, .. } if t >= eins => {
                    self.landung = Landung::Nein;
                    self.schlage_ein(h.staerke);
                    gelandet = true;
                }
                _ => aus = misch(x, self.halte(x, original, raster, h, t), weich(h.blende)),
            }
        } else if self.hall_rest > 0 {
            // Der Raum läuft unhörbar leer, sonst fände der nächste Druck seinen Rest.
            self.leere_hall();
        }
        if self.einschlag.lebt {
            aus = self.klinge(aus);
        }
        Ausgabe {
            signal: aus,
            gelandet,
        }
    }

    /// Die Musik läuft weiter und sagt, wie laut sie ist; ist sie zu Ende, schweigt nach höchstens zwei Takten auch der Drop.
    #[inline]
    fn miss_spitze(&mut self, x: [f32; 2], raster: Raster) {
        self.takt_jetzt = self.takt_jetzt.max(x[0].abs()).max(x[1].abs());
        if self.takt_rest == 0 {
            self.takt_davor = self.takt_jetzt;
            self.takt_jetzt = 0.0;
            self.takt_rest = (TAKT * raster.schlag) as u32;
        } else {
            self.takt_rest -= 1;
        }
        let ziel = self.takt_jetzt.max(self.takt_davor);
        self.spitze = if ziel >= self.spitze {
            ziel
        } else {
            self.spitze + (ziel - self.spitze) * (20.0 / self.rate)
        };
    }

    fn leere_hall(&mut self) {
        self.hall.schritt([0.0; 2], 0.0, 0.0);
        self.hall_rest = self.hall_rest.saturating_sub(1);
    }

    /// Die gehaltene Hand: dünne Musik, Rauschen, Raum, und vor der Eins die Stille.
    #[inline]
    fn halte(
        &mut self,
        x: [f32; 2],
        original: [f32; 2],
        raster: Raster,
        h: &Halt,
        t: u64,
    ) -> [f32; 2] {
        let zu = ZU_MS * self.rate / 1000.0;
        match self.landung {
            Landung::Auf { still, eins } if t >= still => {
                self.offen = 0.0;
                self.leere_hall();
                // Das Original geht zwei Millisekunden vor der Eins auf.
                let auf = 1.0 - (eins - t) as f32 * 1000.0 / (AUF_MS * self.rate);
                let g = weich(auf.clamp(0.0, 1.0));
                return [x[0] * g, x[1] * g];
            }
            Landung::Auf { still, .. } if (still - t) as f32 <= zu => {
                self.offen = self.offen.min((still - t) as f32 / zu);
            }
            _ => self.offen = (self.offen + 1.0 / zu).min(1.0),
        }
        let offen = weich(self.offen);
        if t & 15 == 0 || t == self.seit {
            self.stelle(h, raster, t);
        }
        let s = self.stand;
        let (_, y) = self.hoch[0].schritt(x, s.hoch[0]);
        let (_, y) = self.hoch[1].schritt(y, s.hoch[1]);
        self.vergleiche(original, y, raster);
        let y = [y[0] * s.musik, y[1] * s.musik];

        // Das Rauschen: eine Fläche, die aufgeht und im Schlag atmet, dazu das Fell des Wirbels.
        let r = self.rauschen();
        let (mitte, seite) = (0.5 * (r[0] + r[1]), 0.5 * (r[0] - r[1]) * s.breite);
        let r = [mitte + seite, mitte - seite];
        let band = self.band.band(r, s.band);
        let fell = self.fell.band(r, s.fell);
        let (huelle, ton) = self.trommle(raster, raster.lage(t));
        let g = s.rauschen;
        let f = s.schlag * huelle;
        let z = [
            band[0] * g + (fell[0] * 1.6 + ton) * f,
            band[1] * g + (fell[1] * 1.6 + ton) * f,
        ];

        let hall = self
            .hall
            .schritt([(y[0] + z[0]) * s.raum, (y[1] + z[1]) * s.raum], 0.74, 0.0);
        // Die längste Leitung ist 123 ms lang; danach steht nur noch ein Hauch in den Streuern.
        self.hall_rest = (0.3 * self.rate) as u32;
        let decke = 0.92 * self.spitze.max(1e-6);
        [
            saettige(y[0] + z[0] + hall[0], decke) * offen,
            saettige(y[1] + z[1] + hall[1], decke) * offen,
        ]
    }

    /// Misst Musik und dünne Musik gegeneinander, ab dem ersten Frame richtig.
    #[inline]
    fn vergleiche(&mut self, voll: [f32; 2], duenn: [f32; 2], raster: Raster) {
        let leistung = |x: [f32; 2]| 0.5 * (x[0] * x[0] + x[1] * x[1]);
        self.laut += (leistung(voll) - self.laut) / (TAKT * raster.schlag) as f32;
        self.gemessen = self.gemessen.saturating_add(1);
        let k = (1.0 / self.gemessen as f32).max(3.5 / self.rate);
        for (l, x) in self.kurz.iter_mut().zip([voll, duenn]) {
            *l += (leistung(x) - *l) * k;
        }
    }

    /// Je Hieb des Wirbels ein Trommelschlag: seine Hüllkurve samt Betonung und sein Ton.
    #[inline]
    fn trommle(&mut self, raster: Raster, lage: f64) -> (f32, f32) {
        let Some(teil) = self.scheibe() else {
            return (0.0, 0.0);
        };
        let hiebe = lage / teil + 1e-6;
        let hieb = hiebe.floor();
        let laenge = (teil * raster.schlag) as f32 / self.rate;
        let anteil = (hiebe - hieb) as f32;
        let (seit, rest) = (anteil * laenge, (1.0 - anteil) * laenge);
        let hz = 2.0 * PI * self.stand.schlag_hz;
        let d = &mut self.trommel;
        if hieb != d.hieb || teil != d.teil {
            // Meist genau am Anfang; wechselt die Länge mitten im Hieb, steigt er dort ein.
            const BETONT: [f32; 8] = [1.0, 0.5, 0.66, 0.5, 0.8, 0.5, 0.66, 0.5];
            let feld = (lage.rem_euclid(1.0) * 8.0 + 0.01) as usize & 7;
            let [pegel, ton, knick] = TROMMEL_S.map(|s| (-seit / s).exp());
            *d = Trommel {
                hieb,
                teil,
                pegel: BETONT[feld] * pegel,
                ton,
                knick,
                phase: hz * (seit + 1.5 * TROMMEL_S[2] * (1.0 - knick)),
            };
        }
        let huelle = d.pegel * (seit / 0.0005).min(1.0) * (rest / 0.002).min(1.0);
        let ton = 0.8 * d.phase.sin() * d.ton;
        d.phase += hz * (1.0 + 1.5 * d.knick) / self.rate;
        if d.phase > PI {
            d.phase -= 2.0 * PI;
        }
        d.pegel *= self.bleibt[0];
        d.ton *= self.bleibt[1];
        d.knick *= self.bleibt[2];
        (huelle, ton)
    }

    /// Alle sechzehn Frames: wohin die Fahrt die Regler stellt.
    fn stelle(&mut self, h: &Halt, raster: Raster, t: u64) {
        let p = self.fahrt(t);
        let staerke = h.staerke;
        let db = |x: f32| 10f32.powf(x / 20.0);
        // In 20 ms auf 200 Hz, dann in Ruhe auf 800; zum Gipfel hin singt er.
        let seit = t.saturating_sub(h.seit) as f32 / (0.02 * self.rate);
        let hz = 25.0 * 8f32.powf(seit.min(1.0)) * 4f32.powf(p);
        // Ist die Spannung voll und die Hand hält weiter, holt das Rauschen mit jedem Takt neu aus. So steht nichts, und man hört,
        // wann die Eins kommt.
        let lage = raster.lage(t);
        let takt = if self.landung == Landung::Nein && p > 0.9999 {
            (lage.rem_euclid(TAKT) / TAKT) as f32
        } else {
            1.0
        };
        // Mit jedem Schlag atmet es.
        let atem = 1.0 - 0.6 * (-7.0 * lage.rem_euclid(1.0) as f32).exp();
        // Der Ausgleich: Der Hochpass nimmt jedem Stück anders viel. Die dünne Musik soll überall sieben, am Gipfel gut fünf Dezibel
        // unter der vollen liegen; den Rest der Steigerung tragen Fell und Rauschen.
        let oben = if self.stufe == 0 {
            self.kurz[0]
        } else {
            self.laut
        };
        if oben > 0.01 * self.laut {
            self.verlust = (oben / self.kurz[1].max(1e-12)).sqrt();
        }
        let mindestens = 1.0 - 0.65 * (4.0 * p - 1.0).clamp(0.0, 1.0);
        let ziel = (db(-7.0 + 1.8 * p) * self.verlust).clamp(mindestens, 4.0);
        let voll = self.laut.sqrt().min(self.spitze);
        let musik = self.stand.musik + (ziel - self.stand.musik) * 0.004;
        self.stand = Stand {
            hoch: [
                Beiwert::neu(hz, 0.541, self.rate),
                Beiwert::neu(hz, 1.307 + 2.0 * p, self.rate),
            ],
            band: Beiwert::neu(
                500.0 * 16f32.powf(p) * 2f32.powf(takt - 1.0),
                0.8,
                self.rate,
            ),
            fell: Beiwert::neu(1_100.0 * 2.6f32.powf(p), 0.6, self.rate),
            becken: self.stand.becken,
            musik,
            rauschen: voll * staerke * db(-22.0 + 21.8 * p) * (0.5 + 0.5 * takt) * atem,
            // Zweiunddreißigstel sind doppelt so viele: Jeder ist dafür leiser.
            schlag: voll
                * staerke
                * db(-15.0 + 17.3 * p)
                * if self.stufe == 4 { 0.75 } else { 1.0 },
            schlag_hz: 180.0 * 2f32.powf(p),
            breite: 0.2 + 1.1 * p,
            raum: 0.42 * p * p,
        };
    }

    /// Während die Hand hält: Wie liegt die letzte Kick zu dem Ton, der gleich einschlägt?
    #[inline]
    fn hoere_kick(&mut self, ring: &Ring) {
        if self.kick_ton.vorbei(self.rate) {
            return;
        }
        let x = ring.lies(self.kick_ab + u64::from(self.kick_ton.k));
        let m = 0.5 * (x[0] + x[1]);
        let (s, c) = self.kick_ton.schritt(m, self.rate);
        self.kick[0] += m * c;
        self.kick[1] += m * s;
    }

    /// Die Eins.
    fn schlage_ein(&mut self, staerke: f32) {
        let betrag = self.kick[0].hypot(self.kick[1]);
        self.einschlag = Einschlag {
            lebt: self.spitze > 1e-5,
            drehung: if betrag > 1e-6 {
                [self.kick[1] / betrag, self.kick[0] / betrag]
            } else {
                [1.0, 0.0]
            },
            ton: self.ton(staerke),
            becken: 0.95 * self.wucht() * staerke,
            decke: self.spitze,
            ..KEIN_EINSCHLAG
        };
        self.becken.iter_mut().for_each(Filter::leeren);
    }

    /// Ein Frame des Einschlags auf dem Original.
    #[inline]
    fn klinge(&mut self, x: [f32; 2]) -> [f32; 2] {
        let r = self.rauschen();
        let e = &mut self.einschlag;
        let s = e.k as f32 / self.rate;
        if s >= EINSCHLAG_S || e.aus <= 0.0 {
            e.lebt = false;
            return x;
        }
        // Das Becken: Rauschen ab 3 kHz, das von oben her stumpf wird. Erst der Schlag, dann das lange Ausklingen.
        if e.k & 15 == 0 {
            let oben = 6_500.0 + 11_500.0 * (-s / 0.35).exp();
            self.stand.becken = [
                Beiwert::neu(3_000.0, 0.72, self.rate),
                Beiwert::neu(oben, 0.6, self.rate),
            ];
        }
        let (_, z) = self.becken[0].schritt(r, self.stand.becken[0]);
        let (z, _) = self.becken[1].schritt(z, self.stand.becken[1]);
        let rest = 1.0 - s / EINSCHLAG_S;
        let huelle_becken = 0.55 * (-s / 0.05).exp() + 0.45 * (-s / 0.45).exp();
        let becken = e.becken * huelle_becken * rest * e.aus;
        let (sin, cos) = e.ton.schritt(0.5 * (x[0] + x[1]), self.rate);
        let ton = (sin * e.drehung[0] + cos * e.drehung[1]) * e.aus;
        e.aus -= e.aus_schritt;
        e.k += 1;
        let mut aus = x;
        for i in 0..2 {
            // Er macht die Musik voller, nicht höher.
            let decke = e.decke.max(x[i].abs());
            aus[i] = (x[i] + ton + z[i] * becken).clamp(-decke, decke);
        }
        aus
    }

    /// Nichts rechnet mit subnormalen Resten weiter.
    pub(super) fn raeume(&mut self) {
        let filter = self.hoch.iter_mut().chain(&mut self.becken);
        filter
            .chain([&mut self.band, &mut self.fell])
            .for_each(Filter::raeume);
        for z in &mut self.hall.daempfer {
            *z = geraeumt(*z);
        }
        self.hall.pegel = geraeumt(self.hall.pegel);
        self.spitze = geraeumt(self.spitze);
        self.laut = geraeumt(self.laut);
        self.kurz = self.kurz.map(geraeumt);
        for ton in [&mut self.kick_ton, &mut self.einschlag.ton] {
            ton.tief = geraeumt(ton.tief);
            ton.huelle = geraeumt(ton.huelle);
        }
    }
}

impl Ton {
    fn vorbei(&self, rate: f32) -> bool {
        self.k as f32 >= (TON_AB_S + TON_S) * rate
    }

    /// Ein Frame über der Musik `m`: Sinus und Kosinus samt Hüllkurve.
    #[inline]
    fn schritt(&mut self, m: f32, rate: f32) -> (f32, f32) {
        self.tief += (m - self.tief) * (2.0 * PI * 160.0 / rate);
        self.huelle = self
            .tief
            .abs()
            .max(self.huelle * (1.0 - 1.0 / (0.06 * rate)));
        let s = self.k as f32 / rate - TON_AB_S;
        self.k += 1;
        if !(0.0..TON_S).contains(&s) {
            return (0.0, 0.0);
        }
        let rest = 1.0 - s / TON_S;
        let g =
            (self.decke - self.huelle).clamp(0.0, self.pegel) * (s / 0.01).min(1.0) * rest * rest;
        let (sin, cos) = self.phase.sin_cos();
        self.phase += 2.0 * PI * self.hz / rate;
        if self.phase > PI {
            self.phase -= 2.0 * PI;
        }
        self.hz *= 1.0 + (TON_BIS / TON_VON).ln() / (TON_S * rate);
        (sin * g, cos * g)
    }
}

/// Gerade bis nahe an die Decke, darüber nie: verdichtet den Wirbel, statt ihn abzuschneiden.
#[inline]
fn saettige(x: f32, decke: f32) -> f32 {
    let u = (x / decke).clamp(-1.5, 1.5);
    decke * (u - u * u * u * (4.0 / 27.0))
}

#[cfg(test)]
#[path = "drop_tests.rs"]
mod tests;
