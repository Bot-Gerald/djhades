//! Frequenzschieber: verschiebt jede Frequenz um denselben Betrag in Hertz. Im Projekt `frequencyShifter`.
//!
//! Weg: Ein Paar von Allpassketten ([`Viertelpaar`]) macht aus dem Ton zwei gleich laute, die über das ganze Band
//! eine Viertelschwingung auseinanderliegen, `i` und `q`. Mit einem Zeiger der Frequenz `f` multipliziert bleibt genau ein
//! Seitenband: `i·cos φ − q·sin φ` liegt um `f` höher, mit negativem `f` tiefer. „Beide“ lässt das zweite Glied weg.

use super::Glaetter;
use super::allpasspaar::Viertelpaar;
use super::bewegung::{Zweipol, raeume, rein};
use super::leitung::{Leitung, Lesekopf};
use super::spureffekt::Spureffekt;
use crate::projekt::spureffekte::Spurwerte;
use std::f64::consts::TAU;

const KONTROLLTAKT: u32 = 16;
const TAU_MS: f32 = 12.0;
const FEIN_HZ: f32 = 10.0;
const WEIT_HZ: f32 = 2_000.0;
/// So nah an der Mitte steht die Verschiebung ganz still.
const TOTGANG: f32 = 0.004;
const LEITUNG_S: f32 = 0.5;
const HOCHPASS_HZ: f32 = 60.0;
const TIEFPASS_HZ: f32 = 14_000.0;
/// So lange ohne Eingang hält die Schleife, danach klingt sie aus.
const LOSLASSEN_S: f32 = 40.0;
const AUSKLANG: f32 = 0.8;

pub(crate) struct Frequenzschieber {
    rate: f32,
    weit: bool,
    /// Vorzeichen der Verschiebung je Seite; bei „beide“ fällt das zweite Glied weg.
    richtung: [f32; 2],
    glieder: [f32; 2],

    /// Wohin Griff und Schwebung wollen.
    soll: [f32; 2],
    /// Stellung des Griffs, Schwebung, Anteil des Effekts (0, solange er neutral steht).
    stellung: Glaetter,
    schwebung: Glaetter,
    wirkt: Glaetter,

    paar: Viertelpaar,
    /// Je Seite: die Phase am Taktbeginn, was nach einem Neuanfang noch auszugleichen ist, Zeiger und Drehung je Frame.
    phase: [u32; 2],
    versatz: [i32; 2],
    zeiger: [[f32; 2]; 2],
    drehung: [[f32; 2]; 2],

    leitung: Leitung,
    kopf: Lesekopf,
    ort: f64,
    ort_schritt: f64,
    ort_ziel: f64,
    rueck_soll: f32,
    rueck: Glaetter,
    hochpass: Zweipol,
    tiefpass: Zweipol,
    filter_z: [[[f32; 2]; 2]; 2],
    /// Der vorige Wert der Grenze und seine Wurzel.
    davor: [[f32; 2]; 2],

    mix: Glaetter,
    takt: u32,
    stumm: usize,
    loslassen: usize,
    leer: bool,
}

impl Frequenzschieber {
    pub(crate) fn neu(rate: u32, w: &Spurwerte) -> Self {
        let fs = (rate as f32).max(8_000.0);
        let takt = fs / KONTROLLTAKT as f32;
        let (richtung, glieder) = match w.wahl("sideband") {
            0 => ([1.0, 1.0], [1.0, 1.0]),
            1 => ([-1.0, -1.0], [1.0, 1.0]),
            // Zwei Seitenbänder teilen sich die Leistung: um 3 dB angehoben ist es gleich laut.
            2 => ([1.0, 1.0], [std::f32::consts::SQRT_2, 0.0]),
            _ => ([1.0, -1.0], [1.0, 1.0]),
        };
        let mut s = Self {
            rate: fs,
            weit: w.wahl("range") == 1,
            richtung,
            glieder,
            soll: [w.zahl("shift"), w.zahl("spreadHz")],
            stellung: Glaetter::neu(takt, TAU_MS, w.zahl("shift")),
            schwebung: Glaetter::neu(takt, TAU_MS, w.zahl("spreadHz")),
            wirkt: Glaetter::neu(fs, 4.0, 0.0),
            paar: Viertelpaar::neu(),
            phase: [0; 2],
            versatz: [0; 2],
            zeiger: [[1.0, 0.0]; 2],
            drehung: [[1.0, 0.0]; 2],
            leitung: Leitung::neu((LEITUNG_S * fs) as usize),
            kopf: Lesekopf::neu(fs, KONTROLLTAKT),
            ort: 0.0,
            ort_schritt: 0.0,
            ort_ziel: 0.0,
            rueck_soll: w.zahl("feedback"),
            rueck: Glaetter::neu(fs, TAU_MS, w.zahl("feedback")),
            hochpass: Zweipol::neu(fs, HOCHPASS_HZ),
            tiefpass: Zweipol::neu(fs, TIEFPASS_HZ),
            filter_z: [[[0.0; 2]; 2]; 2],
            davor: [[0.0; 2], [1.0; 2]],
            mix: Glaetter::neu(fs, TAU_MS, w.mix()),
            takt: 0,
            stumm: 0,
            loslassen: (LOSLASSEN_S * fs) as usize,
            leer: true,
        };
        s.stelle_zeit(w.zahl("loopMs"));
        s.stelle_wirkung();
        s
    }

    fn stelle_zeit(&mut self, ms: f32) {
        let frames = f64::from(ms.clamp(1.0, 500.0)) * f64::from(self.rate) / 1_000.0;
        self.kopf.stelle(frames, self.leer);
        if self.leer {
            self.ort_ziel = frames;
        }
    }

    /// Neutral oder nicht: Beim Wechsel blendet der Effekt ein oder aus.
    fn stelle_wirkung(&mut self) {
        let [stellung, schwebung] = self.soll;
        let neutral = stellung.abs() < TOTGANG && schwebung <= 0.0 && self.rueck_soll <= 0.0;
        let ziel = if neutral { 0.0 } else { 1.0 };
        if self.leer {
            self.wirkt.setze_sofort(ziel);
        } else {
            self.wirkt.setze_ziel(ziel);
        }
    }

    /// Verschiebung in Hertz je Seite.
    fn frequenzen(&self) -> [f64; 2] {
        let p = self.stellung.wert();
        let hz = if p.abs() < TOTGANG {
            0.0
        } else if self.weit {
            WEIT_HZ * p * p.abs()
        } else {
            FEIN_HZ * p
        };
        let halb = 0.5 * self.schwebung.wert();
        [
            f64::from(self.richtung[0] * hz - halb),
            f64::from(self.richtung[1] * hz + halb),
        ]
    }

    /// Wahr, wenn nichts mehr klingt.
    fn kontrolle(&mut self) -> bool {
        self.stellung.naechstes();
        self.schwebung.naechstes();
        self.rueck.setze_ziel(if self.stumm > self.loslassen {
            self.rueck_soll.min(AUSKLANG)
        } else {
            self.rueck_soll
        });

        // Die Zeiger: am Taktbeginn genau auf der Phase, dazwischen gedreht.
        let takt = f64::from(KONTROLLTAKT);
        for (c, hz) in self.frequenzen().into_iter().enumerate() {
            let anteil = hz / f64::from(self.rate);
            let schritt = (anteil * takt * 4_294_967_296.0) as i64 as u32;
            let weg = self.versatz[c] / 8;
            let winkel =
                |p: u32, v: i32| f64::from(p.wrapping_add(v as u32)) * TAU / 4_294_967_296.0;
            let (s, k) = winkel(self.phase[c], self.versatz[c]).sin_cos();
            self.zeiger[c] = [k as f32, s as f32];
            let je_frame = anteil - f64::from(weg) / 4_294_967_296.0 / takt;
            let (s, k) = (je_frame * TAU).sin_cos();
            self.drehung[c] = [k as f32, s as f32];
            self.phase[c] = self.phase[c].wrapping_add(schritt);
            self.versatz[c] -= weg;
            if weg == 0 {
                self.versatz[c] = 0;
            }
        }

        let abstand = self.kopf.naechstes();
        self.ort = self.ort_ziel;
        self.ort_ziel = abstand;
        self.ort_schritt = (self.ort_ziel - self.ort) / takt;

        let mut leer = self.paar.raeume();
        for z in &mut self.filter_z {
            leer &= raeume(z);
        }
        leer && self.leitung.still() > abstand as usize + 2 * KONTROLLTAKT as usize
            && self.kopf.steht()
            && self.versatz == [0; 2]
            && [
                &self.stellung,
                &self.schwebung,
                &self.wirkt,
                &self.rueck,
                &self.mix,
            ]
            .iter()
            .all(|g| g.fest().is_some())
    }

    /// Was in die Leitung geht: Hochpass, Tiefpass, weiche Grenze.
    #[inline(always)]
    fn zaehme(&mut self, x: [f32; 2]) -> [f32; 2] {
        let (band, tief) = self.hochpass.schritt(&mut self.filter_z[0], x);
        let hoch = [0, 1].map(|c| x[c] - std::f32::consts::SQRT_2 * band[c] - tief[c]);
        let (_, x) = self.tiefpass.schritt(&mut self.filter_z[1], hoch);
        let s = x.map(|x| (1.0 + x * x).sqrt());
        let y = [0, 1].map(|c| (x[c] + self.davor[0][c]) / (s[c] + self.davor[1][c]));
        self.davor = [x, s];
        y.map(rein)
    }
}

impl Spureffekt for Frequenzschieber {
    fn parameter(&mut self, name: &str, wert: f64) {
        if !wert.is_finite() {
            return;
        }
        let wert = wert as f32;
        let leer = self.leer;
        let setze = |g: &mut Glaetter, wert: f32| {
            if leer {
                g.setze_sofort(wert);
            } else {
                g.setze_ziel(wert);
            }
        };
        match name {
            "shift" => {
                self.soll[0] = wert.clamp(-1.0, 1.0);
                setze(&mut self.stellung, self.soll[0]);
            }
            "spreadHz" => {
                self.soll[1] = wert.clamp(0.0, 10.0);
                setze(&mut self.schwebung, self.soll[1]);
            }
            "feedback" => {
                self.rueck_soll = wert.clamp(0.0, 1.2);
                setze(&mut self.rueck, self.rueck_soll);
            }
            "loopMs" => return self.stelle_zeit(wert),
            "mix" => return setze(&mut self.mix, wert.clamp(0.0, 1.0)),
            _ => return,
        }
        self.stelle_wirkung();
    }

    #[inline]
    fn schritt(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        let x = [rein(links), rein(rechts)];
        let stille = x == [0.0; 2];
        if self.leer {
            if stille {
                return (0.0, 0.0);
            }
            self.leer = false;
            self.takt = 0;
            self.stumm = 0;
        }
        if self.takt == 0 {
            if self.kontrolle() && stille {
                self.leer = true;
                self.leitung.leere();
                self.paar = Viertelpaar::neu();
                self.davor = [[0.0; 2], [1.0; 2]];
                return (0.0, 0.0);
            }
            self.takt = KONTROLLTAKT;
        }
        self.takt -= 1;
        self.stumm = if stille {
            self.stumm.saturating_add(1)
        } else {
            0
        };

        self.ort += self.ort_schritt;
        let rueck = self.rueck.naechstes();
        let ein = if rueck > 0.0 {
            let y = self.leitung.lies(self.ort - 1.0);
            [x[0] + rueck * y[0], x[1] + rueck * y[1]]
        } else {
            x
        };
        let [i, q] = self.paar.schritt(ein);
        let mut w = [0.0f32; 2];
        for c in 0..2 {
            let ([k, s], [dk, ds]) = (self.zeiger[c], self.drehung[c]);
            w[c] = self.glieder[0] * i[c] * k - self.glieder[1] * q[c] * s;
            self.zeiger[c] = [k * dk - s * ds, s * dk + k * ds];
        }
        let zurueck = if rueck > 0.0 {
            self.zaehme(w)
        } else {
            [0.0; 2]
        };
        self.leitung.schreibe(zurueck);

        let mix = self.mix.naechstes() * self.wirkt.naechstes();
        if mix == 0.0 {
            return (links, rechts);
        }
        (
            (1.0 - mix) * x[0] + mix * w[0],
            (1.0 - mix) * x[1] + mix * w[1],
        )
    }

    fn ruht(&self) -> bool {
        self.leer
    }

    /// Die Zeiger fangen vorn an, wie im Render. Klingt noch etwas, gleiten sie dorthin.
    fn lauf_beginnt(&mut self) {
        for c in 0..2 {
            self.versatz[c] = if self.leer {
                0
            } else {
                self.versatz[c].wrapping_add(self.phase[c] as i32)
            };
            self.phase[c] = 0;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::spureffekt::probe::{
        RATE, bau, groesster_schritt, haelt_extreme_aus, miss_kosten, ruhe_ist_bitgleich,
    };
    use super::*;
    use crate::projekt::EffectKind::FrequencyShifter;

    fn sinus(hz: f64, n: usize) -> f32 {
        (TAU * hz * n as f64 / f64::from(RATE)).sin() as f32
    }

    /// Betrag bei `hz` über die letzte volle Sekunde, in dB gegen den Eingang mit Höhe 1.
    fn linie(y: &[f32], hz: f64) -> f64 {
        let y = &y[y.len() - RATE as usize..];
        let (mut re, mut im) = (0.0, 0.0);
        for (n, y) in y.iter().enumerate() {
            let w = TAU * hz * n as f64 / f64::from(RATE);
            re += f64::from(*y) * w.cos();
            im += f64::from(*y) * w.sin();
        }
        20.0 * (2.0 * re.hypot(im) / y.len() as f64 + 1.0e-9).log10()
    }

    fn klang(e: &mut dyn Spureffekt, hz: f64, hoch: f32) -> [Vec<f32>; 2] {
        let mut aus = [Vec::new(), Vec::new()];
        for n in 0..2 * RATE as usize {
            let x = hoch * sinus(hz, n);
            let (l, r) = e.schritt(x, x);
            aus[0].push(l / hoch);
            aus[1].push(r / hoch);
        }
        aus
    }

    /// Jeder Ton wandert um denselben Betrag, das andere Seitenband bleibt 60 dB darunter; gegenläufig geht rechts nach
    /// unten, und „beide“ gibt beide.
    #[test]
    fn verschiebt_jeden_ton_um_denselben_betrag() {
        // Weit, halber Weg: 500 Hz.
        for hz in [700.0, 3_000.0, 9_000.0] {
            for (band, erwartet) in [
                ("up", [[0.0, -60.0], [0.0, -60.0]]),
                ("down", [[-60.0, 0.0], [-60.0, 0.0]]),
                ("opposed", [[0.0, -60.0], [-60.0, 0.0]]),
                ("both", [[-3.0, -3.0], [-3.0, -3.0]]),
            ] {
                let mut e = bau(
                    FrequencyShifter,
                    1.0,
                    &[("shift", 0.5), ("feedback", 0.0), ("spreadHz", 0.0)],
                    &[("range", "wide"), ("sideband", band)],
                );
                for (y, soll) in klang(&mut *e, hz, 0.5).iter().zip(erwartet) {
                    for (ist, soll) in [linie(y, hz + 500.0), linie(y, hz - 500.0)]
                        .into_iter()
                        .zip(soll)
                    {
                        let passt = if soll == -60.0 {
                            ist < soll
                        } else {
                            (ist - soll).abs() < 0.1
                        };
                        assert!(passt, "{band}, {hz} Hz: {ist} statt {soll}");
                    }
                }
            }
        }
    }

    /// Mit Rückkopplung steigt der Ton in gleichen Schritten weiter: 0,7 sind 3,1 dB je Stufe. Gemessen wird leise; laut
    /// drückt die Begrenzung in der Schleife die oberen Stufen, so soll es sein.
    #[test]
    fn rueckkopplung_baut_eine_treppe() {
        let mut e = bau(
            FrequencyShifter,
            1.0,
            &[
                ("shift", 0.5),
                ("feedback", 0.7),
                ("loopMs", 20.0),
                ("spreadHz", 0.0),
            ],
            &[("range", "wide")],
        );
        let [y, _] = klang(&mut *e, 1_000.0, 0.02);
        let stufen = [1.0, 2.0, 3.0, 4.0].map(|k| linie(&y, 1_000.0 + 500.0 * k));
        for (a, b) in stufen.iter().zip(&stufen[1..]) {
            assert!((a - b - 3.1).abs() < 0.2, "{stufen:?}");
        }
        assert!(linie(&y, 500.0) < -50.0);
    }

    /// Ohne Verschiebung, Schwebung und Rückkopplung: Bit für Bit der Eingang, auch nach einer Fahrt dorthin.
    #[test]
    fn neutral_ist_bitgleich() {
        let still = [("shift", 0.0), ("feedback", 0.0), ("spreadHz", 0.0)];
        let mut e = bau(FrequencyShifter, 0.5, &still, &[]);
        for n in 0..4_000 {
            let (a, b) = (0.3 * sinus(441.0, n), -0.2 * sinus(97.0, n));
            assert_eq!(e.schritt(a, b), (a, b));
        }
        e.parameter("shift", 0.7);
        for n in 0..4_000 {
            e.schritt(0.3 * sinus(441.0, n), 0.0);
        }
        e.parameter("shift", 0.0);
        for n in 0..8_000 {
            let a = 0.3 * sinus(441.0, n);
            let y = e.schritt(a, a);
            assert!(n < 6_000 || y == (a, a));
        }
    }

    #[test]
    fn ruhe_ist_bitgleich_ohne_und_mit_gerechneten_pausen() {
        for (band, rueck) in [("up", 0.0), ("opposed", 0.6)] {
            ruhe_ist_bitgleich(
                &|| {
                    bau(
                        FrequencyShifter,
                        0.5,
                        &[("shift", 0.3), ("feedback", rueck), ("loopMs", 5.0)],
                        &[("sideband", band)],
                    )
                },
                &[
                    ("shift", -0.8),
                    ("loopMs", 40.0),
                    ("spreadHz", 3.0),
                    ("mix", 1.0),
                ],
                6 * RATE as usize,
            );
        }
    }

    #[test]
    fn sechzig_sekunden_an_den_anschlaegen() {
        for band in ["up", "both"] {
            haelt_extreme_aus(
                FrequencyShifter,
                &[("range", "wide"), ("sideband", band)],
                6.0,
            );
        }
    }

    #[test]
    fn regler_springen_ohne_knack() {
        for (name, bis) in [
            ("shift", -1.0),
            ("spreadHz", 10.0),
            ("feedback", 0.9),
            ("loopMs", 300.0),
            ("mix", 1.0),
        ] {
            let mut e = bau(
                FrequencyShifter,
                0.5,
                &[("shift", 0.4), ("feedback", 0.4)],
                &[],
            );
            let (ruhig, sprung) = groesster_schritt(&mut *e, &|n| 0.3 * sinus(200.0, n), &|e| {
                e.parameter(name, bis);
            });
            // Beim Fahren der Zeit steigt der Ton bis zu einer Oktave: doppelt so steil ist kein Knack.
            let platz = if name == "loopMs" { 2.0 } else { 1.5 };
            assert!(
                sprung < platz * ruhig + 0.003,
                "{name}: {sprung} statt {ruhig}"
            );
        }
    }

    #[test]
    #[ignore = "Messung: cargo test --profile probe kosten -- --ignored --nocapture"]
    fn kosten() {
        for (wort, rueck) in [("ohne Schleife", 0.0), ("mit Schleife", 0.6)] {
            let mut e = bau(
                FrequencyShifter,
                0.5,
                &[("shift", 0.4), ("feedback", rueck)],
                &[],
            );
            miss_kosten(&format!("Frequenzschieber {wort}"), &mut *e);
        }
    }
}
