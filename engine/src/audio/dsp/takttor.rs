//! Takttor: ein Vollsignal-Insert, der ein stehendes Signal im Takt öffnet und schliesst — aus einem langen Akkord wird
//! ein treibender Rhythmus. Im Projekt `gate`, in der Oberfläche „Takttor“.
//!
//! Rechnung je Frame: `pegel = 1 − tiefe · (1 − h)`; `h` ist die Hülle, 0 (zu) bis 1 (ganz offen). Bei Tiefe 0 und
//! Glanz 0 ist der Faktor genau eins und der Filter aus: Der Ausgang ist der Eingang, Bit für Bit.
//!
//! Hülle: Es gibt nur ein Ziel und den Weg dorthin (`3t² − 2t³`, die weiche Flanke einer halben Kosinuswelle auf ein
//! halbes Prozent genau).

use super::{Glaetter, Svf, SvfKoeffizienten};
use crate::projekt::effekt_parameter::{TOR_SCHRITTE_MAX, TakttorEffektParameter};

/// Wo der Tiefpass bei offenem Tor steht.
const HELL_HZ: f32 = 17_000.0;
/// Etwas Biss an der Ecke, ohne zu pfeifen.
const GLANZ_Q: f32 = 0.9;
/// Zeitkonstante von Tiefe und Glanz.
const TAU_MS: f32 = 10.0;
/// Kontrolltakt des Tiefpasses, solange er sich bewegt.
const FILTERTAKT: u32 = 4;
/// Ohne Bindung schliesst ein Schritt spätestens hier: Zwei volle Schritte nebeneinander bleiben zwei Schläge.
const LAENGE_MAX: f64 = 0.92;
/// Leiser als −180 dB ist Stille.
const WINZIG: f32 = 1.0e-9;

/// Die Kennung eines Schritts im Ring: Platz, Höhe und Länge in Prozent, Bindung — 20 Bit, in `f32` exakt.
pub(crate) fn schritt_kode(index: usize, level: f64, length: f64, tie: bool) -> f32 {
    let prozent = |x: f64| (x.clamp(0.0, 1.0) * 100.0).round() as u32;
    (((index as u32 & 31) << 15) | (prozent(level) << 8) | (prozent(length) << 1) | u32::from(tie))
        as f32
}

/// Die Umkehrung von [`schritt_kode`]; `None` für alles, was kein solcher Kode ist.
pub(crate) fn schritt_aus_kode(kode: f64) -> Option<(usize, f64, f64, bool)> {
    if !(0.0..1_048_576.0).contains(&kode) || kode.fract() != 0.0 {
        return None;
    }
    let k = kode as u32;
    let (hoehe, laenge) = ((k >> 8) & 127, (k >> 1) & 127);
    (hoehe <= 100 && laenge <= 100).then_some((
        (k >> 15) as usize,
        f64::from(hoehe) / 100.0,
        f64::from(laenge) / 100.0,
        k & 1 == 1,
    ))
}

#[derive(Clone, Copy, Default)]
struct Schritt {
    hoehe: f32,
    laenge: f64,
    bindung: bool,
}

/// Ein Weg von `a` nach `b` in `dauer` Frames.
#[derive(Clone, Copy)]
struct Huelle {
    a: f32,
    b: f32,
    lauf: u32,
    dauer: u32,
}

impl Huelle {
    #[inline]
    fn wert(&self) -> f32 {
        if self.lauf >= self.dauer {
            return self.b;
        }
        let t = self.lauf as f32 / self.dauer as f32;
        self.a + (self.b - self.a) * t * t * (3.0 - 2.0 * t)
    }

    #[inline]
    fn bewegt(&self) -> bool {
        self.lauf < self.dauer
    }

    /// Ein neues Ziel; der Weg beginnt am heutigen Wert.
    #[inline]
    fn nach(&mut self, ziel: f32, dauer: u32) {
        if ziel != self.b {
            *self = Self {
                a: self.wert(),
                b: ziel,
                lauf: 0,
                dauer: dauer.max(1),
            };
        }
    }
}

pub(crate) struct Takttor {
    rate: f32,
    schritte: [Schritt; TOR_SCHRITTE_MAX],
    anzahl: usize,
    schritt_schlaege: f64,
    lage: f64,
    je_frame: f64,
    auf: u32,
    zu: u32,
    tiefe: Glaetter,
    glanz: Glaetter,
    huelle: Huelle,
    /// Die Stimme, deren Anschläge das Tor öffnen; ohne sie gelten die Schritte.
    quelle: Option<u8>,
    halte_schlaege: f64,
    /// So viele Frames bleibt das Tor nach dem letzten Anschlag offen.
    haelt: u32,
    filter: [Svf; 2],
    koeffizienten: SvfKoeffizienten,
    filtertakt: u32,
    leer: bool,
}

impl Takttor {
    pub(crate) fn neu(rate: u32, bpm: f64, p: &TakttorEffektParameter) -> Self {
        let fs = rate.max(1) as f32;
        let mut schritte = [Schritt::default(); TOR_SCHRITTE_MAX];
        for (ziel, s) in schritte.iter_mut().zip(&p.steps) {
            *ziel = Schritt {
                hoehe: s.level as f32,
                laenge: s.length,
                bindung: s.tie,
            };
        }
        let mut tor = Self {
            rate: fs,
            schritte,
            anzahl: usize::from(p.step_count).clamp(1, TOR_SCHRITTE_MAX),
            schritt_schlaege: p.step_beats.max(0.0625),
            lage: 0.0,
            je_frame: bpm / 60.0 / f64::from(fs),
            auf: Self::frames(fs, p.open_ms),
            zu: Self::frames(fs, p.close_ms),
            tiefe: Glaetter::neu(fs, TAU_MS, p.depth as f32),
            glanz: Glaetter::neu(fs, TAU_MS, p.gloss as f32),
            huelle: Huelle {
                a: 0.0,
                b: 0.0,
                lauf: 1,
                dauer: 1,
            },
            quelle: p.source_voice,
            halte_schlaege: p.hold_beats,
            haelt: 0,
            filter: [Svf::neu(), Svf::neu()],
            koeffizienten: SvfKoeffizienten::tiefpass(fs, HELL_HZ, GLANZ_Q),
            filtertakt: 0,
            leer: true,
        };
        // Ohne aufgelöste Stimme (die Spur gibt es hier nicht) bleibt das Tor auf seinen Schritten.
        tor.stelle_huelle();
        tor
    }

    fn frames(rate: f32, ms: f64) -> u32 {
        ((ms as f32 * 0.001 * rate).round() as u32).max(1)
    }

    /// Setzt ein Ziel; jeder Wert gleitet oder gilt ab dem nächsten Schritt. Im Callback erlaubt.
    pub(crate) fn parameter(&mut self, name: &str, wert: f64) {
        if !wert.is_finite() {
            return;
        }
        match name {
            "depth" => self.tiefe.setze_ziel(wert.clamp(0.0, 1.0) as f32),
            "gloss" => self.glanz.setze_ziel(wert.clamp(0.0, 4.0) as f32),
            "openMs" => self.auf = Self::frames(self.rate, wert.clamp(1.0, 20.0)),
            "closeMs" => self.zu = Self::frames(self.rate, wert.clamp(5.0, 200.0)),
            "holdBeats" => self.halte_schlaege = wert.clamp(0.0625, 4.0),
            "stepBeats" => self.schritt_schlaege = wert.clamp(0.0625, 4.0),
            "stepCount" => self.anzahl = (wert as usize).clamp(1, TOR_SCHRITTE_MAX),
            "step" => {
                if let Some((index, hoehe, laenge, bindung)) = schritt_aus_kode(wert)
                    && let Some(s) = self.schritte.get_mut(index)
                {
                    *s = Schritt {
                        hoehe: hoehe as f32,
                        laenge,
                        bindung,
                    };
                }
            }
            _ => {}
        }
    }

    pub(crate) fn tempo(&mut self, bpm: f64) {
        if bpm.is_finite() && bpm > 0.0 {
            self.je_frame = bpm / 60.0 / f64::from(self.rate);
        }
    }

    pub(crate) fn lauf_beginnt(&mut self) {
        self.haelt = 0;
        self.lage = 0.0;
        if self.leer {
            self.stelle_huelle();
        }
    }

    /// Die Lage im Takt aus der Zeitlinie, einmal je Block. Kleine Abweichungen (Rundung) bleiben unberührt. Bei einem
    /// Sprung gilt die neue Lage sofort; die Hülle folgt weich — nur wenn nichts klingt, steht sie gleich richtig (eine
    /// ruhende Spur rechnet der Sequenzer nicht, der Render dagegen jeden Frame).
    pub(crate) fn schlaglage(&mut self, schlaege: f64) {
        if !schlaege.is_finite() {
            return;
        }
        let frames = (schlaege - self.lage) / self.je_frame.max(1.0e-12);
        if frames.abs() <= 0.5 {
            return;
        }
        self.lage = schlaege;
        if self.quelle.is_some() {
            let vorbei = if frames > 0.0 {
                frames.min(f64::from(u32::MAX)) as u32
            } else {
                u32::MAX
            };
            self.haelt = self.haelt.saturating_sub(vorbei);
            if self.leer {
                if self.haelt == 0 {
                    self.huelle.nach(0.0, 1);
                }
                self.huelle.lauf = self.huelle.lauf.saturating_add(vorbei);
            }
        } else if self.leer {
            self.stelle_huelle();
        }
    }

    /// Ein Anschlag der Stimme `stimme`: Ist sie die Quelle, geht das Tor auf.
    #[inline]
    pub(crate) fn anschlag(&mut self, stimme: usize, staerke: u8) {
        if self.quelle.map(usize::from) != Some(stimme) {
            return;
        }
        self.haelt = (self.halte_schlaege / self.je_frame.max(1.0e-12)).clamp(1.0, 1.0e9) as u32;
        let hoehe = (f32::from(staerke) / 100.0).clamp(0.25, 1.0);
        self.huelle.nach(hoehe, self.auf);
    }

    /// Schritt und Lage darin (0 bis 1) an der heutigen Stelle.
    #[inline]
    fn stelle(&self) -> (usize, f64) {
        let s = self.lage / self.schritt_schlaege;
        let ganz = s.floor();
        let index = (ganz as i64).rem_euclid(self.anzahl as i64) as usize;
        (index, s - ganz)
    }

    #[inline]
    fn schritt_an(&self, index: usize) -> Schritt {
        self.schritte.get(index).copied().unwrap_or_default()
    }

    /// Das Ziel der Hülle an der heutigen Stelle.
    #[inline]
    fn ziel(&self) -> f32 {
        let (index, bruch) = self.stelle();
        let s = self.schritt_an(index);
        if s.bindung || bruch < s.laenge.min(LAENGE_MAX) {
            s.hoehe
        } else {
            0.0
        }
    }

    /// Stellt die Hülle so, als wäre sie bis hierher gelaufen. Nur bei Stille.
    fn stelle_huelle(&mut self) {
        if self.quelle.is_some() {
            return;
        }
        let (index, bruch) = self.stelle();
        let s = self.schritt_an(index);
        let vor = self.schritt_an((index + self.anzahl - 1) % self.anzahl.max(1));
        let je_schritt = self.schritt_schlaege / self.je_frame.max(1.0e-12);
        let ende = s.laenge.min(LAENGE_MAX);
        let offen = s.bindung || bruch < ende;
        let (a, b, seit) = if offen {
            (if vor.bindung { vor.hoehe } else { 0.0 }, s.hoehe, bruch)
        } else {
            (s.hoehe, 0.0, bruch - ende)
        };
        self.huelle = Huelle {
            a,
            b,
            lauf: (seit * je_schritt).clamp(0.0, 1.0e9) as u32,
            dauer: if b > a { self.auf } else { self.zu },
        };
    }

    /// Wie viel es in diesem Augenblick durchlässt, 0 bis 1. Einmal je Block.
    pub(crate) fn offen(&self) -> f32 {
        1.0 - self.tiefe.wert() * (1.0 - self.huelle.wert())
    }

    #[inline]
    pub(crate) fn schritt(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        self.leer = links.abs() < WINZIG && rechts.abs() < WINZIG;
        let ziel = if self.quelle.is_some() {
            if self.haelt > 0 {
                self.haelt -= 1;
                self.huelle.b
            } else {
                0.0
            }
        } else {
            self.ziel()
        };
        let dauer = if ziel > self.huelle.b {
            self.auf
        } else {
            self.zu
        };
        self.huelle.nach(ziel, dauer);
        let bewegt = self.huelle.bewegt();
        if bewegt {
            self.huelle.lauf += 1;
        }
        self.lage += self.je_frame;
        let h = self.huelle.wert();
        let tiefe = self.tiefe.naechstes();
        let glanz_bewegt = !self.glanz.ruht();
        let glanz = self.glanz.naechstes();
        let pegel = 1.0 - tiefe * (1.0 - h);
        let (mut l, mut r) = (links * pegel, rechts * pegel);
        if glanz > 0.0 {
            if self.filtertakt == 0 || (bewegt || glanz_bewegt) {
                if self.filtertakt.is_multiple_of(FILTERTAKT) {
                    let fc = HELL_HZ.min(0.45 * self.rate) * (-glanz * (1.0 - h)).exp2();
                    self.koeffizienten = SvfKoeffizienten::tiefpass(self.rate, fc, GLANZ_Q);
                }
                self.filtertakt = (self.filtertakt % 1_024) + 1;
            }
            let (fl, fr) = self.filter.split_at_mut(1);
            if let (Some(a), Some(b)) = (fl.first_mut(), fr.first_mut()) {
                let nass =
                    Svf::schritt_stereo(a, b, l, r, &self.koeffizienten, &self.koeffizienten);
                // Nahe null blendet der Filter weich weg; genau null ist er aus dem Weg.
                let anteil = (glanz * 4.0).min(1.0);
                l += anteil * (nass.0 - l);
                r += anteil * (nass.1 - r);
            }
        } else if self.filtertakt != 0 {
            self.filter = [Svf::neu(), Svf::neu()];
            self.filtertakt = 0;
        }
        (l, r)
    }

    /// Ohne Eingang kommt nichts heraus; der Filter klingt in Mikrosekunden aus. Die Regler gleiten weiter, sobald die
    /// Spur wieder rechnet.
    pub(crate) fn ruht(&self) -> bool {
        self.filter.iter().all(Svf::ist_still) && self.tiefe.ruht() && self.glanz.ruht()
    }

    #[inline]
    pub(crate) fn saeubere(&mut self) {
        for f in &mut self.filter {
            f.saeubere();
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::effekt_parameter::TakttorSchritt;

    const FS: u32 = 48_000;

    fn werte() -> TakttorEffektParameter {
        TakttorEffektParameter {
            steps: (0..16)
                .map(|i| TakttorSchritt {
                    level: if i % 2 == 0 { 1.0 } else { 0.0 },
                    length: 0.6,
                    tie: false,
                })
                .collect(),
            step_count: 16,
            step_beats: 0.25,
            depth: 1.0,
            open_ms: 3.0,
            close_ms: 12.0,
            gloss: 0.0,
            hold_beats: 0.25,
            source_track_id: None,
            source_voice: None,
        }
    }

    /// Der Schrittkode reist verlustfrei durch `f32`; Unsinn ist keiner.
    #[test]
    fn schrittkode_haelt_jeden_schritt() {
        for (i, h, l, t) in [
            (0, 0.0, 0.05, false),
            (31, 1.0, 1.0, true),
            (13, 0.37, 0.6, true),
        ] {
            let k = f64::from(schritt_kode(i, h, l, t));
            assert_eq!(schritt_aus_kode(k), Some((i, h, l, t)));
        }
        assert_eq!(schritt_aus_kode(0.5), None);
        assert_eq!(schritt_aus_kode(-1.0), None);
        assert_eq!(schritt_aus_kode(f64::from(127u32 << 8)), None);
    }

    /// Tiefe 0 ist Bit für Bit der Eingang; bei Tiefe 1 steht der zu geschlossene Schritt auf genau null, der offene
    /// auf dem Eingang. Die Flanke beginnt am Schritt.
    #[test]
    fn tiefe_null_ist_bitgleich_und_das_tor_oeffnet_auf_dem_schritt() {
        let ton = |i: usize| (i as f32 * 0.07).sin() * 0.7;
        let mut p = werte();
        p.depth = 0.0;
        let mut offen = Takttor::neu(FS, 120.0, &p);
        for i in 0..20_000 {
            let x = ton(i);
            let (l, r) = offen.schritt(x, -x);
            assert_eq!((l.to_bits(), r.to_bits()), (x.to_bits(), (-x).to_bits()));
        }
        // 120 BPM: ein Sechzehntel sind 6000 Frames, offen bis 3600.
        let mut tor = Takttor::neu(FS, 120.0, &werte());
        let y: Vec<f32> = (0..24_000).map(|_| tor.schritt(1.0, 1.0).0).collect();
        assert_eq!(y[2_000], 1.0);
        assert_eq!(y[8_000], 0.0);
        assert_eq!(y[11_990], 0.0);
        assert!(y[12_010] > 0.0 && y[12_200] == 1.0);
        assert_eq!(y[3_590], 1.0);
        assert!(y[3_700] < 1.0 && y[4_300] == 0.0);
    }

    /// Kein Sprung, was auch geschieht: Schritte, Transportsprung, Reglerfahrt, neue Schritte. Sieben Schritte laufen
    /// gegen den Takt.
    #[test]
    fn kein_sprung_und_ungerade_laengen_laufen_gegen_den_takt() {
        let mut p = werte();
        p.step_count = 7;
        p.gloss = 3.0;
        let mut tor = Takttor::neu(FS, 128.0, &p);
        let mut alt = tor.schritt(1.0, 1.0).0;
        for i in 1..200_000usize {
            if i % 7_001 == 0 {
                tor.schlaglage((i as f64) * 0.37 % 64.0);
            }
            if i % 9_001 == 0 {
                tor.parameter("depth", (i % 5) as f64 / 4.0);
                tor.parameter("gloss", (i % 3) as f64);
                tor.parameter(
                    "step",
                    f64::from(schritt_kode(i % 32, 0.5, 0.4, i % 2 == 0)),
                );
                tor.parameter("stepCount", (1 + i % 32) as f64);
            }
            let y = tor.schritt(1.0, 1.0).0;
            assert!((y - alt).abs() < 0.032, "{i}: Sprung {}", y - alt);
            alt = y;
        }
        let mut sieben = Takttor::neu(FS, 120.0, &{
            let mut p = werte();
            p.step_count = 7;
            p
        });
        let y: Vec<f32> = (0..60_000).map(|_| sieben.schritt(1.0, 1.0).0).collect();
        assert_eq!((y[6 * 6_000 + 1_000], y[7 * 6_000 + 1_000]), (1.0, 1.0));
        assert_eq!(y[8 * 6_000 + 1_000], 0.0);
    }

    /// Die andere Spur schaltet: ohne Anschlag zu, nach einem Anschlag der Quelle offen für die Haltezeit; ein Anschlag
    /// einer fremden Stimme ändert nichts.
    #[test]
    fn anschlaege_einer_anderen_spur_oeffnen_das_tor() {
        let mut p = werte();
        p.source_voice = Some(4);
        let mut tor = Takttor::neu(FS, 120.0, &p);
        for _ in 0..1_000 {
            assert_eq!(tor.schritt(1.0, 1.0).0, 0.0);
        }
        tor.anschlag(3, 127);
        assert_eq!(tor.schritt(1.0, 1.0).0, 0.0);
        tor.anschlag(4, 127);
        let y: Vec<f32> = (0..12_000).map(|_| tor.schritt(1.0, 1.0).0).collect();
        assert_eq!(y[1_000], 1.0);
        assert_eq!(y[5_900], 1.0);
        assert_eq!(y[7_000], 0.0);
    }

    /// Eine ruhende Spur rechnet live nicht, der Render schon: Danach klingt beides gleich.
    #[test]
    fn uebersprungene_stille_und_jeder_frame_klingen_gleich() {
        let (mut live, mut render) = (
            Takttor::neu(FS, 120.0, &werte()),
            Takttor::neu(FS, 120.0, &werte()),
        );
        let je = 120.0 / 60.0 / f64::from(FS);
        for _ in 0..15_000 {
            let _ = render.schritt(0.0, 0.0);
        }
        live.schlaglage(15_000.0 * je);
        for i in 0..40_000 {
            let (a, b) = (live.schritt(1.0, 1.0).0, render.schritt(1.0, 1.0).0);
            assert!((a - b).abs() < 0.02, "{i}: {a} gegen {b}");
        }
    }
}
