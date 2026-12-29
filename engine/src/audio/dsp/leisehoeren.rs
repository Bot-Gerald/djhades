//! „Satt“: Leise gehört behält die Kick ihren Bauch.
//!
//! Echtzeit-Zone.
//!
//! Wird es leiser, verliert das Ohr zuerst die Tiefe: 20 dB leiser fehlen bei 50 Hz rund 8 dB gegenüber 1 kHz (ISO 226).
//! Diese Stufe gibt sie zurück, gerechnet allein aus der Stellung des Reglers, nie aus dem Signal: Sie pumpt nicht, und ein
//! Drop bleibt ein Drop. Sie sitzt hinter dem Hörpegel des Studios; kein Render und kein Deck geht hindurch.

use super::{Glaetter, db_zu_linear};

/// Ecke in Hertz, und wie viele Dezibel das Regal je dB unter 0 zurückgibt.
///
/// Zusammen rund zwei Drittel der Normkurve, bei −12 dB über 100 Hz eher die Hälfte: Bei −30 dB sind es 8,1 dB bei 50 Hz, 3,4 bei 200 Hz und 0,3 bei 1 kHz. Die ganze
/// Kurve gälte, wenn 0 dB die gewohnte Lautstärke wäre; so laut hört niemand.
const REGALE: [(f32, f32); 2] = [(60.0, 0.187), (200.0, 0.14)];
#[cfg(test)]
const JE_DB_HOECHSTENS: f32 = REGALE[0].1 + REGALE[1].1;
const TIEFE_MAX_DB: f32 = 40.0;
/// So weich gleiten die Anteile, wenn der Regler oder die Taste sich bewegt.
const GLEITEN_MS: f32 = 12.0;

#[derive(Debug)]
struct Regal {
    je_db: f32,
    beiwert: f32,
    /// `g − 1`: wie viel vom Tiefpass dazukommt.
    anteil: Glaetter,
    stand: [f32; 2],
}

#[derive(Debug)]
pub struct Satt {
    an: bool,
    regler_db: f32,
    /// Falsch, solange die Stufe aus und ausgeglitten ist: Dann geht der Ton Bit für Bit hindurch.
    wach: bool,
    regale: [Regal; 2],
}

impl Satt {
    pub fn neu(abtastrate: f32) -> Self {
        Self {
            an: false,
            regler_db: 0.0,
            wach: false,
            regale: REGALE.map(|(ecke, je_db)| Regal {
                je_db,
                beiwert: 1.0 - (-std::f32::consts::TAU * ecke / abtastrate.max(1.0)).exp(),
                anteil: Glaetter::neu(abtastrate, GLEITEN_MS, 0.0),
                stand: [0.0; 2],
            }),
        }
    }

    pub fn setze(&mut self, an: bool) {
        self.an = an;
        self.stelle();
    }

    /// Wo der Hörpegel steht, in Dezibel. Über 0 gibt es nichts zurückzugeben.
    pub fn setze_regler(&mut self, db: f32) {
        if db.is_finite() {
            self.regler_db = db;
            self.stelle();
        }
    }

    fn stelle(&mut self) {
        let tiefe = if self.an {
            (-self.regler_db).clamp(0.0, TIEFE_MAX_DB)
        } else {
            0.0
        };
        for r in &mut self.regale {
            r.anteil.setze_ziel(db_zu_linear(r.je_db * tiefe) - 1.0);
        }
        self.wach |= self.an;
    }

    #[inline]
    pub fn schritt(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        if !self.wach {
            return (links, rechts);
        }
        let mut aus = [links, rechts];
        let mut klingt = self.an;
        for r in &mut self.regale {
            let anteil = r.anteil.naechstes();
            klingt |= anteil != 0.0;
            for (x, stand) in aus.iter_mut().zip(&mut r.stand) {
                *stand += (*x - *stand) * r.beiwert;
                *x += *stand * anteil;
            }
        }
        if !klingt {
            self.wach = false;
            for r in &mut self.regale {
                r.stand = [0.0; 2];
            }
        }
        let [links, rechts] = aus;
        (links, rechts)
    }

    /// Einmal je Block: Subnormales und Krankes aus den Tiefpässen.
    pub fn saeubere(&mut self) {
        for stand in self.regale.iter_mut().flat_map(|r| &mut r.stand) {
            if !stand.is_finite() || stand.abs() < 1.0e-20 {
                *stand = 0.0;
            }
        }
    }

    /// Ob nichts mehr gleitet und nichts nachklingt.
    pub fn ruht(&self) -> bool {
        !self.wach
            || self
                .regale
                .iter()
                .all(|r| r.anteil.ruht() && r.stand.iter().all(|s| s.abs() < 1.0e-6))
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const RATE: f32 = 48_000.0;

    fn sinus(hz: f32, frames: usize) -> impl Iterator<Item = f32> {
        (0..frames).map(move |n| {
            (std::f64::consts::TAU * f64::from(hz) * n as f64 / 48_000.0).sin() as f32
        })
    }

    fn verstaerkung_db(satt: &mut Satt, hz: f32) -> f64 {
        let (mut ein, mut aus) = (0.0f64, 0.0f64);
        for (n, x) in sinus(hz, 48_000).enumerate() {
            let (l, r) = satt.schritt(x, x);
            assert_eq!(l, r, "beide Seiten gleich");
            if n >= 24_000 {
                ein += f64::from(x).powi(2);
                aus += f64::from(l).powi(2);
            }
        }
        10.0 * (aus / ein).log10()
    }

    fn satt(regler_db: f32) -> Satt {
        let mut s = Satt::neu(RATE);
        s.setze_regler(regler_db);
        s.setze(true);
        s
    }

    /// Aus ist aus: Bit für Bit, auch bei leisem Regler. Und nach dem Ausschalten kommt die Stufe genau dorthin zurück.
    #[test]
    fn aus_ist_bitgleich_und_nach_dem_ausschalten_wieder() {
        let mut s = Satt::neu(RATE);
        s.setze_regler(-30.0);
        for x in sinus(50.0, 4_800) {
            let (l, r) = s.schritt(x, -0.5 * x);
            assert_eq!(
                (l.to_bits(), r.to_bits()),
                (x.to_bits(), (-0.5 * x).to_bits())
            );
        }
        assert!(s.ruht());
        s.setze(true);
        let lauter = sinus(50.0, 4_800).any(|x| (s.schritt(x, x).0 - x).abs() > 0.5);
        assert!(lauter, "Kontrolle: an ändert sie den Ton");
        s.setze(false);
        for x in sinus(50.0, 9_600) {
            let _ = s.schritt(x, x);
        }
        for x in sinus(50.0, 480) {
            assert_eq!(s.schritt(x, x).0.to_bits(), x.to_bits());
        }
        assert!(s.ruht());
    }

    /// Die Kurve: zwei Drittel dessen, was das Ohr nach ISO 226 verliert, oben unverändert.
    #[test]
    fn die_tiefe_kommt_nach_der_hoerkurve_zurueck() {
        for (regler, hz, soll) in [
            (-30.0, 50.0, 8.1),
            (-30.0, 100.0, 5.9),
            (-30.0, 200.0, 3.4),
            (-30.0, 1_000.0, 0.3),
            (-30.0, 8_000.0, 0.0),
            (-12.0, 50.0, 3.1),
            (0.0, 50.0, 0.0),
        ] {
            let ist = verstaerkung_db(&mut satt(regler), hz);
            assert!(
                (ist - soll).abs() < 0.3,
                "{regler} dB bei {hz} Hz: {ist:.2} statt {soll} dB"
            );
        }
    }

    /// Leiser gestellt ist immer leiser.
    #[test]
    fn leiser_gestellt_wird_es_nie_lauter() {
        let mut vorher = f64::INFINITY;
        for regler in [0.0f32, -3.0, -6.0, -12.0, -24.0, -40.0, -60.0] {
            let bass = f64::from(regler) + verstaerkung_db(&mut satt(regler), 20.0);
            assert!(bass < vorher, "{regler} dB: {bass:.2} nach {vorher:.2}");
            assert!(
                bass <= f64::from(regler * (1.0 - JE_DB_HOECHSTENS)) + 0.1
                    || regler < -TIEFE_MAX_DB
            );
            vorher = bass;
        }
        let (tief, tiefer) = (
            verstaerkung_db(&mut satt(-40.0), 50.0),
            verstaerkung_db(&mut satt(-60.0), 50.0),
        );
        assert!((tief - tiefer).abs() < 1e-6);
    }

    /// Weder die Taste noch der Regler knackt: Kein Schritt ist nennenswert größer als der steilste des Tons selbst.
    #[test]
    fn taste_und_regler_gleiten() {
        let mut s = Satt::neu(RATE);
        s.setze_regler(-30.0);
        let mut letzter = 0.0f32;
        let mut groesster = 0.0f32;
        for (n, x) in sinus(50.0, 48_000).enumerate() {
            match n {
                10_000 => s.setze(true),
                20_000 => s.setze_regler(-6.0),
                30_000 => s.setze_regler(-36.0),
                40_000 => s.setze(false),
                _ => {}
            }
            let y = s.schritt(x, x).0;
            groesster = groesster.max((y - letzter).abs());
            letzter = y;
        }
        // Steilster Schritt des Tons bei der größten Anhebung (rund 9,8 dB): 2π · 50 / 48000 · 3,1 = 0,020.
        assert!(groesster < 0.024, "größter Schritt {groesster}");
    }

    #[test]
    fn krankes_vergiftet_die_stufe_nicht_und_nichts_wird_reserviert() {
        let mut s = satt(-30.0);
        crate::haufenzaehler::nullen();
        let _ = s.schritt(f32::NAN, f32::INFINITY);
        s.saeubere();
        s.setze_regler(f32::NAN);
        for x in sinus(50.0, 4_800) {
            let (l, r) = s.schritt(x, x);
            assert!(l.is_finite() && r.is_finite());
        }
        s.saeubere();
        assert_eq!(
            (
                crate::haufenzaehler::rufe(),
                crate::haufenzaehler::freigegeben()
            ),
            (0, 0)
        );
    }
}
