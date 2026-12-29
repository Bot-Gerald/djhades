//! Die Schnittstelle der Spureffekte: Der Kanal kennt nur sie. Eine neue Art braucht:
//!
//! ihre Tafel in `projekt::spurtafeln`, eine Variante in `EffectKind`, je eine Zeile in
//! `projekt::spureffekte::spurtafel` und in [`baue_spureffekt`], und den Kern mit diesem Trait. Prüfung, Live-Werte,
//! Fahrten, Automation und Werkzeugschema lesen die Tafel. Die Oberfläche: `ui/js/spureffekte.js`.
//!
//! Ein Spureffekt mischt selbst: `mix` kommt als Regler wie jeder andere.

use super::bandecho::Bandecho;
use super::clubfilter::Clubfilter;
use super::frequenzschieber::Frequenzschieber;
use super::koernerwolke::Koernerwolke;
use super::sprechen::Sprechen;
use super::verstaerker::Verstaerker;
use super::{dichte::Dichte, klangkoerper::Klangkoerper};
use crate::projekt::spureffekte::Spurwerte;
use crate::projekt::{Effect, EffectKind};

pub(crate) trait Spureffekt: Send {
    /// Ein Regler nach seinem Schlüssel im Projekt, dazu `mix`. Fremde Schlüssel und nicht endliche Werte ändern
    /// nichts. Im Callback erlaubt.
    fn parameter(&mut self, name: &str, wert: f64);
    /// Ein Frame, trocken hinein, gemischt heraus.
    fn schritt(&mut self, links: f32, rechts: f32) -> (f32, f32);
    /// Ob nichts mehr klingt.
    fn ruht(&self) -> bool;
    /// Ob sein Inhalt steht („Halten“).
    fn steht(&self) -> bool {
        false
    }
    fn tempo(&mut self, _bpm: f64) {}
    /// Ein neuer Lauf des Stücks beginnt; freie Schwingungen fangen vorn an, wie im Render.
    fn lauf_beginnt(&mut self) {}
    /// Das Stück wird angehalten. Fahnen klingen aus wie am Mischpult; wer sonst einen Akkord stehen liesse, dämpft ihn.
    fn lauf_endet(&mut self) {}
    /// Wo das Stück steht, in Schlägen seit seinem Anfang. Dazwischen zählt selbst, wer im Takt läuft ([`Taktlage`]).
    /// Im Callback erlaubt.
    fn schlaglage(&mut self, _schlaege: f64) {}
    /// Was er in diesem Augenblick tut, für die Live-Ansicht: eine Zahl, deren Bedeutung die Art kennt; `NaN`,
    /// wenn es nichts zu zeigen gibt.
    fn jetzt(&self) -> f32 {
        f32::NAN
    }
}

/// Die Lage im Takt am nächsten Frame. Sie läuft auch in der Ruhe weiter: Im Render kommt sie nur einmal.
#[derive(Debug, Clone, Copy)]
pub(super) struct Taktlage {
    schlaege: f64,
    je_frame: f64,
    rate: f64,
}

impl Taktlage {
    pub(super) fn neu(rate: f32, bpm: f64) -> Self {
        let mut s = Self {
            schlaege: 0.0,
            je_frame: 2.0 / f64::from(rate),
            rate: f64::from(rate),
        };
        s.tempo(bpm);
        s
    }

    pub(super) fn tempo(&mut self, bpm: f64) {
        if bpm.is_finite() && bpm > 0.0 {
            self.je_frame = bpm / 60.0 / self.rate;
        }
    }

    pub(super) fn beginne(&mut self) {
        self.schlaege = 0.0;
    }

    /// Wahr nach einem Sprung. Kleine Abweichungen (Rundung) bleiben unberührt.
    pub(super) fn setze(&mut self, schlaege: f64) -> bool {
        let springt =
            schlaege.is_finite() && (schlaege - self.schlaege).abs() > 0.5 * self.je_frame;
        if springt {
            self.schlaege = schlaege;
        }
        springt
    }

    #[inline(always)]
    pub(super) fn weiter(&mut self) {
        self.schlaege += self.je_frame;
    }

    pub(super) fn schlaege(&self) -> f64 {
        self.schlaege
    }

    pub(super) fn je_frame(&self) -> f64 {
        self.je_frame
    }

    /// Wie weit ein Umlauf von `dauer` Schlägen ist, in 2³² Teilen.
    pub(super) fn umlauf(&self, dauer: f64) -> u32 {
        let u = self.schlaege / dauer;
        ((u - u.floor()) * 4_294_967_296.0) as u32
    }
}

#[derive(Debug, Clone, Copy, Default)]
pub(super) struct Rampe {
    pub(super) wert: f32,
    pub(super) schritt: f32,
    ziel: f32,
}

impl Rampe {
    /// Der vorige Weg ist zu Ende, sein Rundungsrest entfällt: Angekommen steht der Wert genau auf dem Ziel.
    #[inline]
    pub(super) fn nach(&mut self, ziel: f32, anteil: f32, sofort: bool) {
        self.wert = if sofort { ziel } else { self.ziel };
        self.schritt = (ziel - self.wert) * anteil;
        self.ziel = ziel;
    }

    /// Kein neues Ziel: Der Wert steht genau auf dem letzten.
    #[inline]
    pub(super) fn halte(&mut self) {
        self.wert = self.ziel;
        self.schritt = 0.0;
    }
}

/// Trocken und nass: bis zur Hälfte kommt der Effekt dazu, danach geht das Trockene zurück.
pub(super) fn mischung(m: f32) -> [f32; 2] {
    let m = m.clamp(0.0, 1.0);
    [(2.0 - 2.0 * m).min(1.0), (2.0 * m).min(1.0)]
}

/// Baut den Effekt (die einzige Stelle mit Allokation).
pub(crate) fn baue_spureffekt(
    effect: &Effect,
    rate: u32,
    bpm: f64,
) -> Result<Box<dyn Spureffekt>, String> {
    let werte = Spurwerte::neu(effect)?;
    Ok(match effect.kind {
        EffectKind::ClubFilter => Box::new(Clubfilter::neu(rate, bpm, &werte)),
        EffectKind::TapeEcho => Box::new(Bandecho::neu(rate, bpm, &werte)),
        EffectKind::Amplifier => Box::new(Verstaerker::neu(rate, &werte)),
        EffectKind::FrequencyShifter => Box::new(Frequenzschieber::neu(rate, &werte)),
        EffectKind::GrainCloud => Box::new(Koernerwolke::neu(rate, bpm, &werte)),
        EffectKind::Vowel => Box::new(Sprechen::neu(rate, bpm, &werte)),
        EffectKind::Resonator => Box::new(Klangkoerper::neu(rate, &werte)),
        EffectKind::Density => Box::new(Dichte::neu(rate, &werte)),
        _ => return Err("Diese Art ist kein Spureffekt".into()),
    })
}

/// Die Proben, die jeder Spureffekt bestehen muss.
#[cfg(test)]
pub(super) mod probe {
    use super::*;
    use crate::haufenzaehler;
    use crate::projekt::spureffekte::{effekt_fuer_test, spurtafel};
    use crate::projekt::spurtafeln::Reglerart;

    pub(crate) const RATE: u32 = 48_000;

    pub(crate) fn bau(
        kind: EffectKind,
        mix: f64,
        zahlen: &[(&str, f64)],
        wahlen: &[(&str, &str)],
    ) -> Box<dyn Spureffekt> {
        baue_spureffekt(&effekt_fuer_test(kind, mix, zahlen, wahlen), RATE, 128.0).unwrap()
    }

    /// Fester Zufall, −1 bis 1.
    pub(crate) struct Rauschen(pub(crate) u32);
    impl Rauschen {
        pub(crate) fn wert(&mut self) -> f32 {
            self.0 ^= self.0 << 13;
            self.0 ^= self.0 >> 17;
            self.0 ^= self.0 << 5;
            self.0 as i32 as f32 / 2_147_483_648.0
        }
    }

    fn bits(x: (f32, f32)) -> [u32; 2] {
        [x.0.to_bits(), x.1.to_bits()]
    }

    /// Übersprungene Ruhe und jeder Frame klingen Bit für Bit gleich — samt Reglern, die in der Pause springen, und
    /// zwei Läufen nacheinander.
    pub(crate) fn ruhe_ist_bitgleich(
        neu: &dyn Fn() -> Box<dyn Spureffekt>,
        pause: &[(&str, f64)],
        frames_bis_ruhe: usize,
    ) {
        let (mut live, mut render) = (neu(), neu());
        for lauf in 0..2 {
            live.lauf_beginnt();
            render.lauf_beginnt();
            let mut r = Rauschen(0x1357_9bdf);
            for n in 0..9_000 {
                let ton = (n as f32 * 0.031).sin() * 0.4 + 0.1 * r.wert();
                let (a, b) = (
                    live.schritt(ton, -0.5 * ton),
                    render.schritt(ton, -0.5 * ton),
                );
                assert_eq!(bits(a), bits(b), "Lauf {lauf}, Frame {n}");
            }
            let mut n = 0;
            while !live.ruht() {
                assert_eq!(bits(live.schritt(0.0, 0.0)), bits(render.schritt(0.0, 0.0)));
                n += 1;
                assert!(n < frames_bis_ruhe, "kommt nicht zur Ruhe");
            }
            // Live übersprungen, im Render gerechnet: dort bleibt es bei genau null.
            for _ in 0..5_000 {
                assert_eq!(render.schritt(0.0, 0.0), (0.0, 0.0));
            }
            for &(name, wert) in pause {
                live.parameter(name, wert);
                render.parameter(name, wert);
            }
        }
    }

    /// 60 Sekunden mit Rauschen, Pausen und Reglern, die zehnmal je Sekunde von Anschlag zu Anschlag springen: endlich,
    /// begrenzt, ohne einen Griff an den Haufen. Dazu Unsinn am Eingang.
    pub(crate) fn haelt_extreme_aus(kind: EffectKind, wahlen: &[(&str, &str)], grenze: f32) {
        let tafel = spurtafel(kind).unwrap();
        let mut e = bau(kind, 1.0, &[], wahlen);
        let mut r = Rauschen(0x0bad_cafe);
        haufenzaehler::nullen();
        let mut spitze = 0.0f32;
        for n in 0..60 * RATE as usize {
            if n % 4_800 == 0 {
                for regler in tafel.regler {
                    let wert = match (regler.art, r.wert()) {
                        // Schalter bleiben meist offen, damit etwas klingt.
                        (Reglerart::Schalter, z) => f64::from(u8::from(z > 0.7)),
                        (_, z) if z > 0.3 => regler.max,
                        (_, z) if z < -0.3 => regler.min,
                        _ => regler.vorgabe,
                    };
                    e.parameter(regler.name, wert);
                }
                e.parameter("mix", f64::from(r.wert().abs()));
            }
            let an = n % 96_000 < 72_000;
            let (mut l, mut rechts) = if an { (r.wert(), r.wert()) } else { (0.0, 0.0) };
            if n % 50_021 == 7 {
                (l, rechts) = (f32::NAN, f32::INFINITY);
            }
            let (a, b) = e.schritt(l, rechts);
            assert!(a.is_finite() && b.is_finite(), "{kind:?}, Frame {n}");
            spitze = spitze.max(a.abs()).max(b.abs());
        }
        assert_eq!(haufenzaehler::rufe(), 0, "{kind:?} greift an den Haufen");
        assert_eq!(haufenzaehler::freigegeben(), 0);
        assert!(spitze < grenze, "{kind:?}: Spitze {spitze}");
    }

    /// Der grösste Schritt von Frame zu Frame: eingeschwungen vor und nach der `tat`, und in der Zehntelsekunde nach
    /// ihr.
    pub(crate) fn groesster_schritt(
        e: &mut dyn Spureffekt,
        ton: &dyn Fn(usize) -> f32,
        tat: &dyn Fn(&mut dyn Spureffekt),
    ) -> (f32, f32) {
        let mut vor = 0.0;
        let (mut ruhig, mut sprung) = (0.0f32, 0.0f32);
        for n in 0..72_000 {
            if n == 48_000 {
                tat(e);
            }
            let x = ton(n);
            let y = e.schritt(x, x).0;
            let d = (y - vor).abs();
            vor = y;
            if (24_000..48_000).contains(&n) || n >= 60_000 {
                ruhig = ruhig.max(d);
            } else if (48_000..52_800).contains(&n) {
                sprung = sprung.max(d);
            }
        }
        (ruhig, sprung)
    }

    /// Der teuerste Block von 480 Frames, während die genannten Regler in jedem Block springen und Ton und Pause
    /// wechseln (nur von Hand: `--ignored --nocapture`).
    pub(crate) fn groesster_block(name: &str, e: &mut dyn Spureffekt, regler: &[&str]) {
        let mut r = Rauschen(0x3ade_68b1);
        let mut dauern: Vec<f64> = (0..4_000)
            .map(|block| {
                let laut = if block % 40 < 30 { 0.3 } else { 0.0 };
                let ein: Vec<f32> = (0..480).map(|_| laut * r.wert()).collect();
                let start = std::time::Instant::now();
                for name in regler {
                    e.parameter(name, f64::from(r.wert().abs()));
                }
                let mut summe = 0.0;
                for &x in &ein {
                    let (a, b) = e.schritt(x, -x);
                    summe += a + b;
                }
                assert!(summe.is_finite());
                start.elapsed().as_secs_f64() * 1.0e6
            })
            .collect();
        dauern.sort_by(f64::total_cmp);
        let stelle = |anteil: f64| dauern[(anteil * (dauern.len() - 1) as f64) as usize];
        println!(
            "BLOCK {name}: Mitte {:.1} us, 99 % unter {:.1} us, groesster {:.1} us von 10000 us",
            stelle(0.5),
            stelle(0.99),
            stelle(1.0)
        );
    }

    /// Nanosekunden je Frame (nur von Hand: `--ignored --nocapture`).
    pub(crate) fn miss_kosten(name: &str, e: &mut dyn Spureffekt) {
        // Erst derselbe Ton auf beiden Seiten, dann zwei verschiedene.
        for (wie, breit) in [("gleiche Seiten", 0.0), ("zwei Seiten", 1.0f32)] {
            let mut r = Rauschen(0x2545_f491);
            let ein: Vec<(f32, f32)> = (0..48_000)
                .map(|_| (0.3 * r.wert(), 0.3 * r.wert()))
                .map(|(l, r)| (l, l + breit * (r - l)))
                .collect();
            let mut beste = f64::MAX;
            for _ in 0..8 {
                let start = std::time::Instant::now();
                let mut summe = 0.0;
                for &(l, r) in &ein {
                    let (a, b) = e.schritt(l, r);
                    summe += a + b;
                }
                assert!(summe.is_finite());
                beste = beste.min(start.elapsed().as_nanos() as f64 / ein.len() as f64);
            }
            println!(
                "KOSTEN {name}, {wie}: {beste:.0} ns je Frame, 16 Spuren {:.1} % von 48 kHz",
                beste * 16.0 / 208.33
            );
        }
    }
}
