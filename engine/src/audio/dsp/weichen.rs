//! „Weichen“: Ein Rückweg wird leiser, solange eine gewählte Spur singt oder spielt.
//!
//! Echtzeit-Zone. Kein Puffer, kein Haufen, `Copy`.
//!
//! Der Ducker (`ducker.rs`) hört auf den Anschlag einer Spur und zeichnet danach eine Kurve. Bei der Kick reicht
//! das; eine Stimme aber dauert, solange sie dauert, und ihr Anschlag sagt darüber nichts.

use super::ducker::DuckZiel;
use super::mixkern::Regler;

/// Die Reglertafel. Die ersten drei sind die Tiefen der Rückwege in der Reihenfolge von `MixReturn`.
pub const WEICH_REGLER: [Regler; 5] = [
    Regler {
        kennung: "weich.raumDb",
        min: 0.0,
        max: 24.0,
        vorgabe: 0.0,
        einheit: "dB",
    },
    Regler {
        kennung: "weich.delayDb",
        min: 0.0,
        max: 24.0,
        vorgabe: 0.0,
        einheit: "dB",
    },
    Regler {
        kennung: "weich.glanzDb",
        min: 0.0,
        max: 24.0,
        vorgabe: 0.0,
        einheit: "dB",
    },
    Regler {
        kennung: "weich.anstiegMs",
        min: 1.0,
        max: 200.0,
        vorgabe: 20.0,
        einheit: "ms",
    },
    Regler {
        kennung: "weich.rueckkehrMs",
        min: 50.0,
        max: 3_000.0,
        vorgabe: 400.0,
        einheit: "ms",
    },
];

const WEGE: usize = 3;
/// Mittelung der Leistung: kurz genug für eine Silbe, lang genug für die Welle einer tiefen Stimme.
const MITTEL_MS: f64 = 10.0;
/// Unter dieser Amplitude (−46 dBFS) gilt eine führende Spur als still …
const UNTEN: f32 = 0.005;
/// … und ab hier (−28 dBFS) als voll da.
const OBEN: f32 = 0.04;
/// Ab hier gilt das Mittel als null (−120 dBFS) und die Höhe als offen (Rest unter 0,001 dB).
const STILL_LEISTUNG: f32 = 1e-12;
const STILL_HOEHE: f32 = 1e-4;

/// Die Höhe und die Tiefen der drei Rückwege; eines je Sequenzer.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Weichen {
    fs: f32,
    /// Ein Bit je Spur, auf die gehört wird.
    fuehrt: u64,
    /// Die Leistung der führenden Spuren in diesem Frame.
    leistung: f32,
    mittel: f32,
    mittel_k: f32,
    anstieg_k: f32,
    rueckkehr_k: f32,
    hoehe: f32,
    ziele: [DuckZiel; WEGE],
}

impl Weichen {
    /// Keine Spur führt, jede Tiefe null, die Zeiten auf der Vorgabe.
    pub fn neu(abtastrate: f32) -> Self {
        let fs = abtastrate.max(8_000.0);
        Self {
            fs,
            fuehrt: 0,
            leistung: 0.0,
            mittel: 0.0,
            mittel_k: (1.0 - (-1_000.0 / (MITTEL_MS * f64::from(fs))).exp()) as f32,
            anstieg_k: bis_90_prozent(fs, WEICH_REGLER[3].vorgabe),
            rueckkehr_k: bis_90_prozent(fs, WEICH_REGLER[4].vorgabe),
            hoehe: 0.0,
            ziele: [DuckZiel::neu(fs); WEGE],
        }
    }

    /// Stellt einen Regler der [`WEICH_REGLER`]-Tafel. `false`: unbekannte Kennung oder kein Wert.
    pub fn setze(&mut self, kennung: &str, wert: f32) -> bool {
        if !wert.is_finite() {
            return false;
        }
        let Some(i) = WEICH_REGLER.iter().position(|r| r.kennung == kennung) else {
            return false;
        };
        let wert = wert.clamp(WEICH_REGLER[i].min, WEICH_REGLER[i].max);
        match i {
            3 => self.anstieg_k = bis_90_prozent(self.fs, wert),
            4 => self.rueckkehr_k = bis_90_prozent(self.fs, wert),
            _ => {
                if let Some(ziel) = self.ziele.get_mut(i) {
                    ziel.setze_tiefe_db(wert);
                }
            }
        }
        true
    }

    /// Ob auf eine Spur gehört wird. Führt danach keine mehr, kehren die Rückwege in ihrer Zeit zurück.
    pub fn setze_fuehrung(&mut self, spur: usize, an: bool) {
        let Some(bit) = 1u64.checked_shl(spur as u32) else {
            return;
        };
        if an {
            self.fuehrt |= bit;
        } else {
            self.fuehrt &= !bit;
        }
    }

    /// Der Ausgang einer Spur, wie er in die Summe geht. Führt sie nicht, ist es ein Bit-Test.
    #[inline]
    pub fn hoere(&mut self, spur: usize, links: f32, rechts: f32) {
        if self.fuehrt & (1u64 << (spur as u32 & 63)) != 0 {
            self.leistung += 0.5 * (links * links + rechts * rechts);
        }
    }

    /// Einmal je Frame, nach allen Spuren und vor den Rückwegen.
    #[inline]
    pub fn schritt(&mut self) {
        let leistung = std::mem::take(&mut self.leistung);
        // Ein kaputter Frame zählt als Stille. Im Mittel bliebe er für immer, und jeder weichende Rückweg wäre stumm.
        let leistung = if leistung.is_finite() { leistung } else { 0.0 };
        if leistung == 0.0 && self.mittel == 0.0 && self.hoehe == 0.0 {
            return;
        }
        self.mittel += (leistung - self.mittel) * self.mittel_k;
        if self.mittel < STILL_LEISTUNG {
            self.mittel = 0.0;
        }
        let da = ((self.mittel.sqrt() - UNTEN) * (1.0 / (OBEN - UNTEN))).clamp(0.0, 1.0);
        let k = if da > self.hoehe {
            self.anstieg_k
        } else {
            self.rueckkehr_k
        };
        self.hoehe += (da - self.hoehe) * k;
        if da == 0.0 && self.hoehe < STILL_HOEHE {
            self.hoehe = 0.0;
        }
    }

    /// Ein Rückweg, so leise wie die Höhe es will. Mit Tiefe 0 kommen dieselben Bits heraus.
    #[inline]
    pub fn weiche(&mut self, weg: usize, links: f32, rechts: f32) -> (f32, f32) {
        match self.ziele.get_mut(weg) {
            Some(ziel) if ziel.aktiv() => {
                let g = ziel.gewinn(self.hoehe);
                (links * g, rechts * g)
            }
            _ => (links, rechts),
        }
    }

    /// Die Höhe dieses Frames, 0 offen bis 1 ganz gewichen (Anzeige).
    #[inline]
    pub fn hoehe(&self) -> f32 {
        self.hoehe
    }

    /// Nichts mehr unterwegs: Die Höhe steht offen auf exakt null.
    pub fn ruht(&self) -> bool {
        self.mittel == 0.0 && self.hoehe == 0.0
    }
}

/// Der Beiwert eines Einpols, der nach `ms` neunzig Prozent des Wegs hinter sich hat.
fn bis_90_prozent(fs: f32, ms: f32) -> f32 {
    let frames = f64::from(fs) * f64::from(ms) * 0.001;
    (-(-std::f64::consts::LN_10 / frames.max(1.0)).exp_m1()) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    /// `ms` lang eine Spur mit dieser Amplitude; gibt den Gewinn des ersten Rückwegs je Frame.
    fn lauf(w: &mut Weichen, ms: usize, amplitude: f32) -> Vec<f32> {
        (0..ms * 48)
            .map(|n| {
                let x = amplitude * (n as f32 * 0.06).sin();
                w.hoere(3, x, x);
                w.schritt();
                w.weiche(0, 1.0, 1.0).0
            })
            .collect()
    }

    fn db(g: f32) -> f32 {
        20.0 * g.max(1e-9).log10()
    }

    /// Ein kaputter Frame auf der führenden Spur (keine Zahl, unendlich, oder so groß, dass seine Leistung
    /// überläuft) macht keinen Rückweg stumm: Danach kehrt alles in seiner Zeit zurück, bis auf exakt eins.
    #[test]
    fn ein_kaputter_frame_laesst_die_rueckwege_klingen() {
        for krank in [f32::NAN, f32::INFINITY, 1e30] {
            let mut w = Weichen::neu(RATE);
            w.setze("weich.raumDb", 12.0);
            w.setze_fuehrung(3, true);
            let _ = lauf(&mut w, 200, 0.3);
            w.hoere(3, krank, 0.0);
            w.schritt();
            let danach = lauf(&mut w, 4_000, 0.0);
            assert!(danach.iter().all(|g| *g > 0.2 && *g <= 1.0), "{krank}");
            assert!(w.ruht() && danach.last() == Some(&1.0), "{krank}");
        }
    }

    /// Anstieg und Rückkehr treffen ihre Zeiten: neunzig Prozent des Wegs nach der gestellten Zeit (plus dem
    /// Mittel von 10 ms), danach die ganze Tiefe, und nach dem Verstummen zurück auf exakt eins. Kontrolle:
    /// eine Spur, die nicht führt, ändert nichts.
    #[test]
    fn die_zeiten_stimmen_und_danach_steht_es_wieder_offen() {
        let mut w = Weichen::neu(RATE);
        assert!(w.setze("weich.raumDb", 12.0) && w.setze("weich.anstiegMs", 50.0));
        assert!(w.setze("weich.rueckkehrMs", 500.0) && !w.setze("weich.gibtsNicht", 1.0));
        let stumm = lauf(&mut w, 200, 0.3);
        assert!(stumm[2_400..].iter().all(|g| *g == 1.0), "Kontrolle");
        w.setze_fuehrung(3, true);
        let an = lauf(&mut w, 600, 0.3);
        let voll = db(*an.last().unwrap());
        assert!((voll + 12.0).abs() < 0.1, "volle Tiefe: {voll:.2} dB");
        let tiefe = 1.0 - 10f32.powf(-12.0 / 20.0);
        let weg = |g: f32| (1.0 - g) / tiefe;
        let da = an.iter().position(|g| weg(*g) >= 0.9).unwrap() as f32 / 48.0;
        assert!((45.0..75.0).contains(&da), "Anstieg {da:.1} ms");
        let ab = lauf(&mut w, 600, 0.0);
        let zurueck = ab.iter().position(|g| weg(*g) <= 0.1).unwrap() as f32 / 48.0;
        assert!(
            (490.0..580.0).contains(&zurueck),
            "Rückkehr {zurueck:.1} ms"
        );
        let _ = lauf(&mut w, 6_000, 0.0);
        assert!(w.ruht(), "danach ruht es");
        assert_eq!(w.weiche(0, 0.7, -0.7), (0.7, -0.7), "und steht auf eins");
    }

    /// Rauschen einer leisen Aufnahme (−52 dBFS) bewegt nichts, eine leise Silbe (−26 dBFS) die ganze Tiefe.
    #[test]
    fn leises_rauschen_zaehlt_nicht_eine_leise_silbe_schon() {
        let mut w = Weichen::neu(RATE);
        w.setze("weich.raumDb", 9.0);
        w.setze_fuehrung(3, true);
        let rauschen = lauf(&mut w, 1_000, 0.0025 * std::f32::consts::SQRT_2);
        assert!(rauschen.iter().all(|g| *g == 1.0));
        let silbe = lauf(&mut w, 1_000, 0.05 * std::f32::consts::SQRT_2);
        assert!((db(*silbe.last().unwrap()) + 9.0).abs() < 0.1);
    }

    /// Kein Knick: Auch mit dem kürzesten Anstieg ändert sich der Gewinn je Frame um höchstens fünf Prozent, und nie
    /// verlässt er den Bereich zwischen der ganzen Tiefe und eins.
    #[test]
    fn der_gewinn_springt_nicht() {
        let mut w = Weichen::neu(RATE);
        w.setze("weich.raumDb", 24.0);
        w.setze("weich.anstiegMs", 1.0);
        w.setze_fuehrung(3, true);
        let mut g = lauf(&mut w, 100, 1.0);
        g.extend(lauf(&mut w, 100, 0.0));
        g.extend(lauf(&mut w, 100, 1.0));
        let schritt = g
            .windows(2)
            .map(|p| (p[1] - p[0]).abs())
            .fold(0.0f32, f32::max);
        assert!(schritt < 0.05, "grösster Schritt {schritt}");
        assert!(g.iter().all(|g| (0.06..=1.0).contains(g)));
    }
}
