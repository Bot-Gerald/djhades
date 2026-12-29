//! Dichte: hebt nur das Leise, in drei Bändern; Spitzen bleiben, wo sie sind. Im Projekt `density`.
//!
//! Hub: Je Band folgt ein Fühler den Spitzen: sofort hinauf, kurz halten, langsam zurück. Liegt er unter seiner Schwelle,
//! steigt das Band um zwei Drittel des Abstands, höchstens 18 dB (Aufwärtskompression 3: 1). Unter −72 dBFS steigt nichts,
//! bis −54 dBFS kommt der Hub dazu: Rauschen bleibt unten.

use super::Glaetter;
use super::bewegung::{Zweipol, raeume, rein};
use super::spureffekt::{Rampe, Spureffekt};
use crate::projekt::spureffekte::Spurwerte;
use std::f32::consts::{LN_10, SQRT_2};

const TAKT: usize = 8;
/// Zweierpotenz.
const VORLAUF: usize = 2 * TAKT;
const TAU_MS: f32 = 12.0;
const TRENNUNG_HZ: [f32; 2] = [200.0, 2_500.0];
/// Je Band: Tiefen, Mitten, Höhen.
const SCHWELLE_DB: [f32; 3] = [-22.0, -24.0, -30.0];
const HALTEN_MS: [f32; 3] = [22.0, 4.0, 2.0];
const LOSLASSEN_MS: [f32; 3] = [60.0, 40.0, 25.0];
const HEBEN: f32 = 2.0 / 3.0;
const HUB_DB: f32 = 18.0;
const BODEN_DB: f32 = -72.0;
const BODEN_WEITE_DB: f32 = 18.0;
/// So steht ein Fühler, der nichts hört.
const LEER_DB: f32 = -90.0;

/// Um wie viel ein Band bei diesem Pegel steigt, in dB, bei voller Stärke.
fn kennlinie(schwelle: f32, pegel: f32) -> f32 {
    let hub = ((schwelle - pegel) * HEBEN).clamp(0.0, HUB_DB);
    hub * ((pegel - BODEN_DB) / BODEN_WEITE_DB).clamp(0.0, 1.0)
}

struct Bandhub {
    schwelle: f32,
    halten: u32,
    spitze: f32,
    /// Der Fühler in dBFS.
    pegel: f32,
    haelt: u32,
    loslassen: f32,
    /// Stärke mal Anteil dieses Bandes.
    anteil: Glaetter,
}

/// Was die Leitung je Frame trägt, je Seite: Eingang, dann Tief und Band der unteren und der oberen Trennung.
type Zeile = [[f32; 2]; 5];

pub(crate) struct Dichte {
    rate: f32,
    staerke: f32,
    /// Anteil von Tiefen, Mitten und Höhen.
    anteile: [f32; 3],
    trennung: [Zweipol; 2],
    filter_z: [[[f32; 2]; 2]; 2],
    baender: [Bandhub; 3],
    /// Was zum Eingang dazukommt: von Tief, Band und Hoch unten, dann von Band und Hoch oben.
    dazu: [Rampe; 5],
    leitung: [Zeile; VORLAUF],
    platz: usize,
    mix: Glaetter,
    takt: usize,
    laut: bool,
    still: usize,
    leer: bool,
}

impl Dichte {
    pub(crate) fn neu(rate: u32, w: &Spurwerte) -> Self {
        let fs = (rate as f32).max(8_000.0);
        let takt = fs / TAKT as f32;
        let mut s = Self {
            rate: fs,
            staerke: w.zahl("amount"),
            anteile: [w.zahl("lowLift"), 1.0, w.zahl("highLift")],
            trennung: TRENNUNG_HZ.map(|hz| Zweipol::neu(fs, hz)),
            filter_z: [[[0.0; 2]; 2]; 2],
            baender: std::array::from_fn(|b| Bandhub {
                schwelle: SCHWELLE_DB[b],
                halten: (HALTEN_MS[b] * 0.001 * takt).round() as u32,
                spitze: 0.0,
                pegel: LEER_DB,
                haelt: 0,
                loslassen: 1.0,
                anteil: Glaetter::neu(takt, TAU_MS, 0.0),
            }),
            dazu: [Rampe::default(); 5],
            leitung: [[[0.0; 2]; 5]; VORLAUF],
            platz: 0,
            mix: Glaetter::neu(fs, TAU_MS, w.mix()),
            takt: 0,
            laut: false,
            still: 0,
            leer: true,
        };
        s.stelle_tempo(w.zahl("speed"));
        s.stelle_anteile();
        s
    }

    fn stelle_tempo(&mut self, tempo: f32) {
        let tempo = tempo.clamp(0.25, 4.0);
        for (b, ms) in self.baender.iter_mut().zip(LOSLASSEN_MS) {
            let frames = 0.001 * ms / tempo * self.rate;
            b.loslassen = 1.0 - (-(TAKT as f32) / frames).exp();
        }
    }

    fn stelle_anteile(&mut self) {
        for (b, anteil) in self.baender.iter_mut().zip(self.anteile) {
            let ziel = self.staerke * anteil;
            if self.leer {
                b.anteil.setze_sofort(ziel);
            } else {
                b.anteil.setze_ziel(ziel);
            }
        }
    }

    /// Alle acht Frames; wahr, wenn nichts mehr klingt.
    fn kontrolle(&mut self) -> bool {
        // Je Band die Wurzel seiner Verstärkung.
        let mut wurzeln = [1.0f32; 3];
        for (b, wurzel) in self.baender.iter_mut().zip(&mut wurzeln) {
            let pegel = 20.0 * (b.spitze + 1.0e-9).log10();
            b.spitze = 0.0;
            if pegel >= b.pegel {
                b.pegel = pegel;
                b.haelt = b.halten;
            } else if b.haelt > 0 {
                b.haelt -= 1;
            } else {
                b.pegel += b.loslassen * (pegel.max(LEER_DB) - b.pegel);
            }
            let db = b.anteil.naechstes() * kennlinie(b.schwelle, b.pegel);
            *wurzel = (db * LN_10 / 40.0).exp();
        }
        let [u, m, o] = wurzeln;
        let ziele = [
            u * u - 1.0,
            u * m - 1.0,
            m * m - 1.0,
            m * o - m * m,
            o * o - m * m,
        ];
        for (g, ziel) in self.dazu.iter_mut().zip(ziele) {
            g.nach(ziel, 1.0 / TAKT as f32, false);
        }
        let mut leer = true;
        for z in &mut self.filter_z {
            leer &= raeume(z);
        }
        self.still = if leer && !self.laut {
            self.still + TAKT
        } else {
            0
        };
        self.laut = false;
        self.still > VORLAUF
    }

    fn schlafe(&mut self) {
        for b in &mut self.baender {
            b.pegel = LEER_DB;
            b.haelt = 0;
        }
        self.dazu = [Rampe::default(); 5];
        self.leitung = [[[0.0; 2]; 5]; VORLAUF];
        self.still = 0;
        self.leer = true;
    }
}

impl Spureffekt for Dichte {
    fn parameter(&mut self, name: &str, wert: f64) {
        if !wert.is_finite() {
            return;
        }
        let wert = wert as f32;
        match name {
            "amount" => self.staerke = wert.clamp(0.0, 1.0),
            "lowLift" => self.anteile[0] = wert.clamp(0.0, 1.0),
            "highLift" => self.anteile[2] = wert.clamp(0.0, 1.0),
            "speed" => return self.stelle_tempo(wert),
            "mix" => {
                let wert = wert.clamp(0.0, 1.0);
                if self.leer {
                    self.mix.setze_sofort(wert);
                } else {
                    self.mix.setze_ziel(wert);
                }
                return;
            }
            _ => return,
        }
        self.stelle_anteile();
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
        }
        if self.takt == 0 {
            if self.kontrolle() && stille {
                self.schlafe();
                return (0.0, 0.0);
            }
            self.takt = TAKT;
        }
        self.takt -= 1;
        self.laut |= !stille;

        let [unten, oben] = &mut self.filter_z;
        let (bu, tu) = self.trennung[0].schritt(unten, x);
        let (bo, to) = self.trennung[1].schritt(oben, x);
        let (bu, bo) = (bu.map(|b| SQRT_2 * b), bo.map(|b| SQRT_2 * b));
        let mut spitzen = [0.0f32; 3];
        for c in 0..2 {
            let baender = [tu[c], to[c] - tu[c] - bu[c], x[c] - to[c] - bo[c]];
            for (s, b) in spitzen.iter_mut().zip(baender) {
                *s = s.max(b.abs());
            }
        }
        for (b, spitze) in self.baender.iter_mut().zip(spitzen) {
            b.spitze = b.spitze.max(spitze);
        }

        let zeile = [x, tu, bu, to, bo];
        self.platz = (self.platz + 1) & (VORLAUF - 1);
        let [x, tu, bu, to, bo] = match self.leitung.get_mut(self.platz) {
            Some(platz) => std::mem::replace(platz, zeile),
            None => zeile,
        };
        let mix = self.mix.naechstes();
        let mut g = [0.0f32; 5];
        for (g, weg) in g.iter_mut().zip(&mut self.dazu) {
            weg.wert += weg.schritt;
            *g = mix * weg.wert;
        }
        let aus = [0, 1].map(|c| {
            let unten = g[0] * tu[c] + g[1] * bu[c] + g[2] * (x[c] - tu[c] - bu[c]);
            let oben = g[3] * bo[c] + g[4] * (x[c] - to[c] - bo[c]);
            x[c] + (unten + oben)
        });
        (aus[0], aus[1])
    }

    fn ruht(&self) -> bool {
        self.leer
    }

    /// Wo die drei Fühler stehen, je acht Bit von −90 bis 0 dBFS, die Tiefen zuunterst: als ganze Zahl genau in `f32`.
    fn jetzt(&self) -> f32 {
        let wort = self.baender.iter().rev().fold(0u32, |wort, b| {
            let anteil = ((b.pegel - LEER_DB) / -LEER_DB).clamp(0.0, 1.0);
            (wort << 8) | (anteil * 255.0).round() as u32
        });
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
    use crate::projekt::EffectKind::Density;

    fn sinus(hz: f64, n: usize) -> f32 {
        (std::f64::consts::TAU * hz * n as f64 / f64::from(RATE)).sin() as f32
    }

    fn linear(db: f32) -> f32 {
        10.0f32.powf(db / 20.0)
    }

    /// Um wie viel dB ein stehender Ton lauter herauskommt.
    fn hub(e: &mut dyn Spureffekt, ton: &mut dyn FnMut(usize) -> f32) -> f32 {
        let (mut ein, mut aus) = (0.0, 0.0);
        for n in 0..RATE as usize {
            let x = ton(n);
            let y = e.schritt(x, x).0;
            if n >= RATE as usize / 2 {
                ein += x * x;
                aus += y * y;
            }
        }
        10.0 * (aus / ein).log10()
    }

    /// Ohne Stärke kommt der Eingang Bit für Bit heraus, nur 16 Frames später; ohne Mischung ebenso.
    #[test]
    fn ohne_staerke_nur_spaeter() {
        for (mix, staerke) in [(1.0, 0.0), (0.0, 1.0)] {
            let mut e = bau(Density, mix, &[("amount", staerke), ("lowLift", 1.0)], &[]);
            let mut r = Rauschen(99);
            let ton: Vec<(f32, f32)> = (0..9_000)
                .map(|n| {
                    let laut = if n % 3_000 < 900 { 0.6 } else { 0.01 };
                    (laut * r.wert(), laut * r.wert())
                })
                .collect();
            for (n, &(l, rechts)) in ton.iter().enumerate() {
                let aus = e.schritt(l, rechts);
                let soll = n.checked_sub(VORLAUF).map_or((0.0, 0.0), |k| ton[k]);
                assert_eq!(aus, soll, "Mix {mix}, Frame {n}");
            }
        }
    }

    /// Lautes bleibt, Leises steigt nach der Kennlinie, der Rauschgrund bleibt unten; Tiefen erst mit ihrem Regler.
    #[test]
    fn nur_das_leise_steigt() {
        let voll = |zahlen: &[(&str, f64)]| {
            let mut alle = vec![("amount", 1.0)];
            alle.extend_from_slice(zahlen);
            bau(Density, 1.0, &alle, &[])
        };
        for db in [-3.0, -12.0, -20.0] {
            let mehr = hub(&mut *voll(&[]), &mut |n| linear(db) * sinus(800.0, n));
            assert!(mehr.abs() < 0.6, "{db} dBFS: {mehr:.2} dB");
        }
        for db in [-36.0, -42.0, -50.0] {
            let mehr = hub(&mut *voll(&[]), &mut |n| linear(db) * sinus(800.0, n));
            let soll = kennlinie(SCHWELLE_DB[1], db);
            assert!(
                (mehr - soll).abs() < 2.0,
                "{db} dBFS: {mehr:.1} statt {soll:.1}"
            );
        }
        let mut r = Rauschen(5);
        let grund = hub(&mut *voll(&[]), &mut |_| linear(-84.0) * r.wert());
        assert!(grund.abs() < 0.5, "{grund:.2} dB");
        for db in [-12.0, -34.0, -46.0] {
            let bass = |regler: f64| {
                hub(&mut *voll(&[("lowLift", regler)]), &mut |n| {
                    linear(db) * sinus(48.0, n)
                })
            };
            assert!(bass(0.0).abs() < 0.6, "{db} dBFS: {:.2} dB", bass(0.0));
            let soll = kennlinie(SCHWELLE_DB[0], db);
            assert!(
                (bass(1.0) - soll).abs() < 1.0,
                "{db} dBFS: {:.2} dB",
                bass(1.0)
            );
        }
    }

    /// Ein Schlag aus einer leisen Fahne: Der Hub ist weg, bevor er herauskommt. Die Fahne selbst steigt.
    #[test]
    fn ein_schlag_schiesst_nicht_ueber() {
        for hz in [90.0, 700.0, 9_000.0] {
            let mut e = bau(Density, 1.0, &[("amount", 1.0), ("lowLift", 1.0)], &[]);
            let (mut spitze, mut fahne) = (0.0f32, 0.0f32);
            for n in 0..30_000 {
                let laut = if n < 24_000 { linear(-46.0) } else { 0.5 };
                let y = e.schritt(laut * sinus(hz, n), laut * sinus(hz, n)).0;
                if n < 23_000 {
                    fahne = if n > 12_000 { fahne.max(y.abs()) } else { 0.0 };
                } else {
                    spitze = spitze.max(y.abs());
                }
            }
            assert!(spitze < 0.5 * linear(2.0), "{hz} Hz: {spitze}");
            assert!(fahne > linear(-40.0), "{hz} Hz: {fahne}");
        }
    }

    #[test]
    fn regler_wechseln_ohne_knack() {
        for (name, wert) in [
            ("amount", 0.0),
            ("amount", 1.0),
            ("highLift", 0.0),
            ("lowLift", 1.0),
            ("speed", 4.0),
            ("mix", 0.0),
        ] {
            let mut e = bau(Density, 1.0, &[], &[]);
            let ton = |n: usize| linear(-44.0) * (sinus(300.0, n) + 0.3 * sinus(5_000.0, n));
            let (ruhig, sprung) = groesster_schritt(&mut *e, &ton, &|e| e.parameter(name, wert));
            assert!(
                sprung < 1.2 * ruhig,
                "{name} {wert}: {sprung} statt {ruhig}"
            );
        }
    }

    #[test]
    fn ruhe_ist_dieselbe_live_und_im_render() {
        ruhe_ist_bitgleich(
            &|| bau(Density, 0.8, &[("lowLift", 0.6)], &[]),
            &[
                ("amount", 1.0),
                ("speed", 0.25),
                ("highLift", 0.2),
                ("mix", 0.4),
            ],
            6_000,
        );
    }

    #[test]
    fn haelt_jeden_unsinn_aus() {
        haelt_extreme_aus(Density, &[], 3.0);
    }

    /// Der Messwert nennt je Band den Fühler: Ein Ton von 800 Hz mit −30 dBFS steht in den Mitten am höchsten, 1,6 dB
    /// tiefer als am Eingang. So viel lassen die beiden Trennungen dort liegen: |H₂₀₀ + T₂₅₀₀ − 1| = 0,828.
    #[test]
    fn messwert_nennt_die_drei_fuehler() {
        let mut e = bau(Density, 1.0, &[], &[]);
        assert_eq!(e.jetzt(), 0.0);
        for n in 0..24_000 {
            let x = linear(-30.0) * sinus(800.0, n);
            e.schritt(x, x);
        }
        let wort = e.jetzt() as u32;
        let db = [0, 8, 16].map(|b| ((wort >> b) & 255) as f32 * 90.0 / 255.0 - 90.0);
        assert!((db[1] + 31.64).abs() < 0.5, "{db:?}");
        assert!(db[0] < db[1] - 10.0 && db[2] < db[1] - 6.0, "{db:?}");
    }

    #[test]
    #[ignore = "Messung von Hand"]
    fn kosten() {
        let mut e = bau(Density, 1.0, &[], &[]);
        miss_kosten("Dichte", &mut *e);
        groesster_block("Dichte", &mut *e, &["amount", "speed", "highLift"]);
    }
}
