//! Sprechen: Vokale im Takt auf jeder Spur. Im Projekt `vowel`.
//!
//! Am Anfang des Wegs steht eine Weiche bei 200 Hz (Linkwitz-Riley 4. Ordnung, tief +
//! hoch = Allpass).

use super::bewegung::{GROSS, Zweipol, raeume};
use super::spureffekt::{Spureffekt, Taktlage};
use super::{Glaetter, db_zu_linear};
use crate::projekt::spureffekte::Spurwerte;
use crate::projekt::spurtafeln::{VOKALE, VOKALSCHRITTE};
use core::f32::consts::{PI, SQRT_2};

const TRENN_HZ: f32 = 200.0;
/// Kontrolltakt des Gleitens, der Koeffizienten und der Säuberung.
const KONTROLLTAKT: u32 = 16;
const TAU_MS: f32 = 12.0;
/// So nah am Vokal (in Oktaven und in Dezibel) ist er erreicht.
const NAH: f32 = 1.0e-4;
/// Höher steht kein Formant, und davor wird er leiser (Anteile der Abtastrate).
const OBEN: f32 = 0.45;
const OBEN_BLENDE: f32 = 0.05;
/// „Deutlich“: ganz links sind die Bänder zwei Oktaven breiter als in der Stimme, ganz rechts so schmal wie dort und um so
/// viel angehoben.
const WEIT_OKTAVEN: f32 = 2.0;
const DEUTLICH_DB: f32 = 6.0;

const FORMANTEN: usize = 5;
/// Mitte in Hertz, Pegel in Dezibel und Breite in Hertz je Formant, dazu der Ausgleich der Lautheit in Dezibel.
type Vokal = ([f32; FORMANTEN], [f32; FORMANTEN], [f32; FORMANTEN], f32);
/// Die Stimme, in der Reihenfolge von [`VOKALE`]. Dieselben Zahlen zeichnet `ui/js/spureffekt-rechnen.js`.
#[rustfmt::skip]
const STIMME: [Vokal; VOKALE.len()] = [
    ([650.0, 1080.0, 2650.0, 2900.0, 3250.0], [0.0, -6.0, -7.0, -8.0, -22.0], [80.0, 90.0, 120.0, 130.0, 140.0], 5.0),
    ([400.0, 1700.0, 2600.0, 3200.0, 3580.0], [0.0, -14.0, -12.0, -14.0, -20.0], [70.0, 80.0, 100.0, 120.0, 120.0], 4.5),
    ([290.0, 1870.0, 2800.0, 3250.0, 3540.0], [0.0, -15.0, -18.0, -20.0, -30.0], [40.0, 90.0, 100.0, 120.0, 120.0], 5.5),
    ([400.0, 800.0, 2600.0, 2800.0, 3000.0], [0.0, -10.0, -12.0, -12.0, -26.0], [70.0, 80.0, 100.0, 130.0, 135.0], 4.0),
    ([350.0, 600.0, 2700.0, 2900.0, 3300.0], [0.0, -20.0, -17.0, -14.0, -26.0], [40.0, 60.0, 100.0, 120.0, 120.0], 5.5),
];

/// Was ein Vokal den Bandpässen sagt: Mitte und Breite als Zweierlogarithmus, Pegel in Dezibel samt Ausgleich.
type Gestalt = [[f32; FORMANTEN]; 3];
/// Je Formant die drei Koeffizienten des Filters und sein Pegel.
type Koeffizienten = [[f32; FORMANTEN]; 4];

fn gestalt((hz, db, breite, ausgleich): &Vokal) -> Gestalt {
    [
        hz.map(f32::log2),
        breite.map(f32::log2),
        db.map(|d| d + ausgleich),
    ]
}

pub(crate) struct Sprechen {
    rate: f32,
    vokale: [Gestalt; VOKALE.len()],
    folge: [u8; VOKALSCHRITTE],
    schritt_schlaege: f64,
    lage: Taktlage,

    /// Der Mund, wie er gerade steht, und welchen Teil seines Wegs er je Kontrolltakt geht.
    mund: Gestalt,
    anteil: f32,
    kehle: Glaetter,
    deutlich: Glaetter,
    mix: Glaetter,

    /// Koeffizienten an diesem Frame, ihr Weg je Frame und wo sie zum nächsten Kontrolltakt stehen.
    koeff: Koeffizienten,
    weg: Koeffizienten,
    ziel: Koeffizienten,
    bewegt: bool,

    weiche: Zweipol,
    weiche_z: [[[f32; 2]; 2]; 2],
    /// Je Seite die beiden Zustände der fünf Bandpässe.
    z: [[[f32; FORMANTEN]; 2]; 2],
    takt: u32,
    laut: bool,
    leer: bool,
}

impl Sprechen {
    pub(crate) fn neu(rate: u32, bpm: f64, w: &Spurwerte) -> Self {
        let fs = (rate as f32).max(8_000.0);
        let takt = fs / KONTROLLTAKT as f32;
        let mut folge = [0; VOKALSCHRITTE];
        for (platz, zeichen) in folge.iter_mut().zip(w.folge("vowels").bytes()) {
            *platz = VOKALE.bytes().position(|v| v == zeichen).unwrap_or(0) as u8;
        }
        let vokale = STIMME.each_ref().map(gestalt);
        let mut s = Self {
            rate: fs,
            vokale,
            folge,
            schritt_schlaege: f64::from(w.zahl("stepBeats")),
            lage: Taktlage::neu(fs, bpm),
            mund: vokale[0],
            anteil: 1.0,
            kehle: Glaetter::neu(takt, TAU_MS, w.zahl("throat")),
            deutlich: Glaetter::neu(takt, TAU_MS, w.zahl("clarity")),
            mix: Glaetter::neu(fs, TAU_MS, w.mix()),
            koeff: Koeffizienten::default(),
            weg: Koeffizienten::default(),
            ziel: Koeffizienten::default(),
            bewegt: false,
            weiche: Zweipol::neu(fs, TRENN_HZ),
            weiche_z: [[[0.0; 2]; 2]; 2],
            z: [[[0.0; FORMANTEN]; 2]; 2],
            takt: 0,
            laut: false,
            leer: true,
        };
        s.stelle_gleiten(w.zahl("glideMs"));
        s
    }

    fn stelle_gleiten(&mut self, ms: f32) {
        let frames = ms.clamp(1.0, 200.0) * 0.001 * self.rate;
        self.anteil = 1.0 - (-(KONTROLLTAKT as f32) / frames).exp();
    }

    /// Der Vokal am nächsten Frame.
    #[inline]
    fn vokal(&self) -> usize {
        let gleich = self.lage.schlaege() + self.lage.je_frame();
        let schritt = (gleich / self.schritt_schlaege).floor();
        let platz = schritt.rem_euclid(VOKALSCHRITTE as f64) as usize;
        self.folge.get(platz).copied().map_or(0, usize::from)
    }

    /// Nach einer Pause steht der Mund sofort richtig.
    fn erwache(&mut self) {
        self.leer = false;
        self.takt = 0;
        if let Some(v) = self.vokale.get(self.vokal()) {
            self.mund = *v;
        }
        self.ziel = self.koeffizienten();
        self.koeff = self.ziel;
        self.bewegt = false;
    }

    /// Die Koeffizienten zur heutigen Stellung.
    #[allow(
        clippy::needless_range_loop,
        reason = "sieben gleich lange Felder laufen gemeinsam"
    )]
    fn koeffizienten(&self) -> Koeffizienten {
        let (kehle, deutlich) = (self.kehle.wert() / 12.0, self.deutlich.wert());
        let [mitte, breite, db] = &self.mund;
        let oben = OBEN * self.rate;
        let mut k = Koeffizienten::default();
        for i in 0..FORMANTEN {
            let hz = (mitte[i] + kehle).exp2();
            let hoerbar = ((oben - hz) / (OBEN_BLENDE * self.rate)).clamp(0.0, 1.0);
            let hz = hz.min(oben);
            let g = (PI * hz / self.rate).tan();
            let r = (breite[i] + WEIT_OKTAVEN * (1.0 - deutlich)).exp2() / hz;
            let a1 = 1.0 / (1.0 + g * (g + r));
            k[0][i] = a1;
            k[1][i] = g * a1;
            k[2][i] = g * g * a1;
            // Der Bandausgang hat die Spitze 1/r.
            k[3][i] = hoerbar * r * db_zu_linear(db[i] + DEUTLICH_DB * deutlich);
        }
        k
    }

    /// Räumt, gleitet und stellt den Weg der nächsten sechzehn Frames. Wahr, wenn nichts mehr klingt.
    fn kontrolle(&mut self) -> bool {
        let mut leer = !self.laut;
        self.laut = false;
        for z in &mut self.weiche_z {
            leer &= raeume(z);
        }
        for z in &mut self.z {
            leer &= raeume(z);
        }

        let regler_stehen = self.kehle.fest().is_some() && self.deutlich.fest().is_some();
        self.kehle.naechstes();
        self.deutlich.naechstes();
        let vorher = self.mund;
        if let Some(v) = self.vokale.get(self.vokal()) {
            for (x, ziel) in self.mund.iter_mut().flatten().zip(v.iter().flatten()) {
                *x += (ziel - *x) * self.anteil;
                if (ziel - *x).abs() < NAH {
                    *x = *ziel;
                }
            }
        }

        // Der vorige Weg ist zu Ende: genau auf sein Ziel, ohne Rundungsrest.
        self.koeff = self.ziel;
        self.bewegt = !regler_stehen || vorher != self.mund;
        if self.bewegt {
            self.ziel = self.koeffizienten();
            let je_frame = 1.0 / KONTROLLTAKT as f32;
            for ((weg, ziel), hier) in self
                .weg
                .iter_mut()
                .flatten()
                .zip(self.ziel.iter().flatten())
                .zip(self.koeff.iter().flatten())
            {
                *weg = (ziel - hier) * je_frame;
            }
        }
        leer && regler_stehen && self.mix.fest().is_some()
    }

    /// Fünf Bandpässe nebeneinander, eine Seite.
    #[inline(always)]
    #[allow(
        clippy::needless_range_loop,
        reason = "Koeffizienten und Zustände laufen gemeinsam über gleich lange Felder"
    )]
    fn sprich(k: &Koeffizienten, z: &mut [[f32; FORMANTEN]; 2], x: f32) -> f32 {
        let mut summe = 0.0;
        for i in 0..FORMANTEN {
            let v3 = x - z[1][i];
            let v1 = k[0][i] * z[0][i] + k[1][i] * v3;
            let v2 = z[1][i] + k[1][i] * z[0][i] + k[2][i] * v3;
            z[0][i] = 2.0 * v1 - z[0][i];
            z[1][i] = 2.0 * v2 - z[1][i];
            summe += k[3][i] * v1;
        }
        summe
    }
}

impl Spureffekt for Sprechen {
    fn parameter(&mut self, name: &str, wert: f64) {
        if !wert.is_finite() {
            return;
        }
        let wert = wert as f32;
        let (glaetter, wert) = match name {
            "throat" => (&mut self.kehle, wert.clamp(-12.0, 12.0)),
            "clarity" => (&mut self.deutlich, wert.clamp(0.0, 1.0)),
            "mix" => (&mut self.mix, wert.clamp(0.0, 1.0)),
            "glideMs" => return self.stelle_gleiten(wert),
            "stepBeats" => {
                self.schritt_schlaege = f64::from(wert).clamp(0.0625, 4.0);
                return;
            }
            _ => return,
        };
        if self.leer {
            glaetter.setze_sofort(wert);
        } else {
            glaetter.setze_ziel(wert);
        }
    }

    fn schritt(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        // Auch NaN ist nicht kleiner: Was keine Zahl ist, gilt als Stille.
        let x = [links, rechts].map(|x| if x.abs() < GROSS { x } else { 0.0 });
        let still = x == [0.0; 2];
        if self.leer {
            if still {
                self.lage.weiter();
                return (0.0, 0.0);
            }
            self.erwache();
        }
        self.laut |= !still;
        if self.takt == 0 {
            self.takt = KONTROLLTAKT;
            self.leer = self.kontrolle();
        }
        self.takt -= 1;
        self.lage.weiter();
        if self.leer {
            return (0.0, 0.0);
        }

        let (band, tief) = self.weiche.schritt(&mut self.weiche_z[0], x);
        let (_, tief) = self.weiche.schritt(&mut self.weiche_z[1], tief);
        let mix = self.mix.naechstes();
        let [links, rechts] = [0, 1].map(|c| {
            let hoch = x[c] - 2.0 * SQRT_2 * band[c] - tief[c];
            let mund = Self::sprich(&self.koeff, &mut self.z[c], hoch);
            tief[c] + hoch + mix * (mund - hoch)
        });
        if self.bewegt {
            for (k, weg) in self
                .koeff
                .iter_mut()
                .flatten()
                .zip(self.weg.iter().flatten())
            {
                *k += weg;
            }
        }
        (links, rechts)
    }

    fn ruht(&self) -> bool {
        self.leer
    }

    fn tempo(&mut self, bpm: f64) {
        self.lage.tempo(bpm);
    }

    fn lauf_beginnt(&mut self) {
        self.lage.beginne();
    }

    fn schlaglage(&mut self, schlaege: f64) {
        self.lage.setze(schlaege);
    }

    fn jetzt(&self) -> f32 {
        (self.lage.schlaege() / self.schritt_schlaege).rem_euclid(VOKALSCHRITTE as f64) as f32
    }
}

#[cfg(test)]
mod tests {
    use super::super::spureffekt::probe::{self, RATE, bau};
    use super::*;
    use crate::projekt::EffectKind;
    use crate::projekt::spureffekte::effekt_fuer_test;

    fn mund(vokale: &str, mix: f64, zahlen: &[(&str, f64)]) -> Box<dyn Spureffekt> {
        bau(EffectKind::Vowel, mix, zahlen, &[("vowels", vokale)])
    }

    fn immer(vokal: char) -> String {
        std::iter::repeat_n(vokal, VOKALSCHRITTE).collect()
    }

    /// Eine Säge bei 110 Hz.
    fn saege(n: usize) -> f32 {
        (n as f32 * 110.0 / RATE as f32).fract() - 0.5
    }

    fn pegel_db(e: &mut dyn Spureffekt, hz: f32) -> f32 {
        let ton = |n: usize| 0.5 * (std::f32::consts::TAU * hz * n as f32 / RATE as f32).sin();
        let mut summe = [0.0f64; 2];
        for n in 0..24_000 {
            let (x, y) = (ton(n), e.schritt(ton(n), ton(n)).0);
            if n >= 12_000 {
                summe[0] += f64::from(x * x);
                summe[1] += f64::from(y * y);
            }
        }
        10.0 * (summe[1] / summe[0]).log10() as f32
    }

    /// Jeder Vokal steht dort, wo die Tafel ihn hinlegt: laut auf den ersten beiden Formanten (auf dem zweiten kommt die
    /// Flanke des ersten dazu) und lauter als 45 Hz daneben, leise in der Lücke dazwischen oder dahinter. Eine Oktave Kehle
    /// schiebt ihn mit.
    #[test]
    fn vokale_stehen_auf_ihren_formanten() {
        for (vokal, luecke) in VOKALE
            .chars()
            .zip([1_700.0, 1_200.0, 900.0, 1_500.0, 1_300.0])
        {
            let bei = |hz: f32, kehle: f64| {
                pegel_db(
                    mund(&immer(vokal), 1.0, &[("clarity", 1.0), ("throat", kehle)]).as_mut(),
                    hz,
                )
            };
            let (hz, db, _, ausgleich) = STIMME[VOKALE.find(vokal).unwrap()];
            for f in 0..2 {
                let soll = db[f] + ausgleich + DEUTLICH_DB;
                let ist = bei(hz[f], 0.0);
                assert!(
                    ist > soll - 1.5 && ist < soll + 4.0,
                    "{vokal}, F{}: {ist} statt {soll}",
                    f + 1
                );
                assert!(
                    ist > bei(luecke, 0.0) + 6.0,
                    "{vokal}: die Lücke bei {luecke} Hz ist zu laut"
                );
                for neben in [hz[f] - 45.0, hz[f] + 45.0] {
                    assert!(
                        ist > bei(neben, 0.0) + 0.3,
                        "{vokal}: F{} steht näher bei {neben} Hz",
                        f + 1
                    );
                }
            }
            let hoch = bei(2.0 * hz[0], 12.0);
            assert!((hoch - bei(hz[0], 0.0)).abs() < 1.5, "{vokal}: {hoch}");
        }
    }

    /// Unter 200 Hz ändert auch der voll gemischte Mund nichts.
    #[test]
    fn der_bass_bleibt_trocken() {
        for vokal in VOKALE.chars() {
            for (hz, grenze) in [(41.0, 0.15), (55.0, 0.15), (82.0, 0.5)] {
                let db = pegel_db(mund(&immer(vokal), 1.0, &[]).as_mut(), hz);
                assert!(db.abs() < grenze, "{vokal} bei {hz} Hz: {db} dB");
            }
        }
    }

    /// Welcher Vokal gilt, sagt die Lage im Stück, auch nach einem Sprung und genau auf der Kante eines Schritts.
    #[test]
    fn die_folge_haengt_an_der_lage() {
        let folge = "aeiouoieaaeeiiou";
        let e = effekt_fuer_test(EffectKind::Vowel, 0.7, &[], &[("vowels", folge)]);
        let werte = Spurwerte::neu(&e).unwrap();
        let soll = |schritt: usize| {
            VOKALE
                .find(char::from(folge.as_bytes()[schritt % VOKALSCHRITTE]))
                .unwrap()
        };
        for bpm in [60.0, 128.0, 142.0, 174.3] {
            let mut s = Sprechen::neu(RATE, bpm, &werte);
            for schritt in 0..40 {
                let kante = schritt as f64 * 0.25;
                s.schlaglage(kante);
                assert_eq!(s.vokal(), soll(schritt), "{bpm} BPM, Schritt {schritt}");
                s.schlaglage(kante + 0.25 - 2.0 * s.lage.je_frame());
                assert_eq!(s.vokal(), soll(schritt), "{bpm} BPM, Ende von {schritt}");
                // Die Live-Ansicht zeigt denselben Schritt.
                assert_eq!(s.jetzt() as usize, schritt % VOKALSCHRITTE);
            }
            // Vor dem Anfang (Einschwingen) steht das Ende der Folge.
            s.schlaglage(-0.1);
            assert_eq!(s.vokal(), soll(VOKALSCHRITTE - 1));
        }
    }

    /// Vokale und Regler wechseln ohne Knack: Der grösste Schritt danach ist kaum grösser als der im Stand.
    #[test]
    fn wechsel_ohne_knack() {
        let lang = [("stepBeats", 4.0), ("glideMs", 1.0)];
        for folge in ["aaaaaaaaiiiiiiii", "uuuuuuuueeeeeeee"] {
            let mut e = mund(folge, 1.0, &lang);
            let (ruhig, sprung) =
                probe::groesster_schritt(e.as_mut(), &saege, &|e| e.schlaglage(33.0));
            assert!(sprung < 1.15 * ruhig, "{folge}: {sprung} statt {ruhig}");
        }
        for (name, wert) in [("throat", 12.0), ("clarity", 1.0), ("mix", 0.0)] {
            let mut e = mund(&immer('o'), 1.0, &[("throat", -12.0), ("clarity", 0.0)]);
            let (ruhig, sprung) =
                probe::groesster_schritt(e.as_mut(), &saege, &|e| e.parameter(name, wert));
            assert!(sprung < 1.15 * ruhig, "{name}: {sprung} statt {ruhig}");
        }
    }

    #[test]
    fn ruhe_und_extreme() {
        probe::ruhe_ist_bitgleich(
            &|| mund("aeiouaeiouaeioua", 0.7, &[("throat", -3.0)]),
            &[
                ("throat", 5.0),
                ("clarity", 1.0),
                ("glideMs", 90.0),
                ("mix", 0.4),
            ],
            48_000,
        );
        probe::haelt_extreme_aus(EffectKind::Vowel, &[("vowels", "uiaeouiaoeuiaeio")], 6.0);
    }

    /// Der Sequenzer überspringt die ruhende Spur und nennt die Lage je Block und am Anschlag, der Render rechnet jeden
    /// Frame: Bit für Bit derselbe Ton. Kontrolle: ohne die Lage am Anschlag nicht.
    #[test]
    fn uebersprungen_klingt_wie_gerechnet() {
        let je = 142.0 / 60.0 / f64::from(RATE);
        let lauf = |live: bool, am_anschlag: bool| {
            let mut e = mund("aeiouoieaaeeiiou", 0.7, &[]);
            e.tempo(142.0);
            let mut aus = Vec::new();
            for n in 0..120_000usize {
                if n % 480 == 0 {
                    e.schlaglage(n as f64 * je);
                }
                // Töne von 0,1 s auf jedem dritten Sechzehntel, dazwischen Ruhe.
                let schritt = (3.0 * 0.25 / je).round() as usize;
                let im_ton = n % schritt < 4_800;
                if live && am_anschlag && n % schritt == 0 {
                    e.schlaglage(n as f64 * je);
                }
                let x = if im_ton { saege(n) } else { 0.0 };
                aus.push(if live && !im_ton && e.ruht() {
                    0
                } else {
                    e.schritt(x, x).0.to_bits()
                });
            }
            aus
        };
        let render = lauf(false, false);
        assert!(render == lauf(true, true), "live klingt anders");
        assert!(
            render != lauf(true, false),
            "die Kontrolle merkt den Unterschied nicht"
        );
    }

    /// Nur von Hand (`--ignored --nocapture`): Nanosekunden je Frame und der teuerste Block.
    #[test]
    #[ignore = "Messung, kein Test"]
    fn kosten() {
        probe::miss_kosten("Sprechen steht", mund(&immer('a'), 0.7, &[]).as_mut());
        let mut gleitet = mund(
            "aeiouaeiouaeioua",
            0.7,
            &[("stepBeats", 0.0625), ("glideMs", 60.0)],
        );
        probe::miss_kosten("Sprechen gleitet", gleitet.as_mut());
        probe::groesster_block("Sprechen", gleitet.as_mut(), &["throat", "clarity", "mix"]);
    }
}
