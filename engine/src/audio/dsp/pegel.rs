//! Pegelmessung: Spitze und Effektivwert.
//!
//! Echtzeit-Zone.
//!
//! Die Engine liefert lineare Werte. Die Umrechnung in Dezibel macht die
//! Oberfläche — das spart `log10` im Hotpath und hält das Protokoll dumm.

/// Kurz genug, um Rhythmus zu zeigen, lang genug, dass man den Ausschlag sieht.
const TAU_SPITZE_ABFALL_MS: f32 = 300.0;

/// Zeitkonstante der Effektivwertanzeige. 65 ms entsprechen grob dem Verhalten
/// eines VU-Meters.
const TAU_RMS_MS: f32 = 65.0;

/// Misst Spitze und Effektivwert eines Signals.
#[derive(Debug, Clone)]
pub struct Pegelmesser {
    /// Angezeigter Spitzenwert, fällt mit der Zeit ab.
    spitze: f32,
    spitze_gehalten: f32,
    /// Geglätteter Effektivwert.
    rms: f32,
    /// Abfallkoeffizient der Spitze pro Sample.
    abfall: f32,
    /// Glättungskoeffizient des Effektivwerts pro Sample.
    rms_koeffizient: f32,
}

impl Pegelmesser {
    pub fn neu(abtastrate: f32) -> Self {
        Self {
            spitze: 0.0,
            spitze_gehalten: 0.0,
            rms: 0.0,
            abfall: koeffizient(abtastrate, TAU_SPITZE_ABFALL_MS),
            rms_koeffizient: koeffizient(abtastrate, TAU_RMS_MS),
        }
    }

    /// Nimmt einen Block auf.
    ///
    /// `quadratsumme` wird vom Aufrufer in f64 geführt: über viele Samples driftet
    /// eine f32-Akkumulation merklich.
    pub fn block(&mut self, block_spitze: f32, quadratsumme: f64, frames: usize) {
        // Spitze: sofort hoch, langsam runter. So sieht man den Ausschlag.
        if block_spitze > self.spitze {
            self.spitze = block_spitze;
        } else {
            // Der Abfall gilt pro Sample, hier über den ganzen Block angewandt.
            let faktor = (1.0 - self.abfall).powi(frames as i32);
            self.spitze *= faktor;
        }
        if block_spitze > self.spitze_gehalten {
            self.spitze_gehalten = block_spitze;
        }

        let effektiv = if frames > 0 {
            (quadratsumme / frames as f64).sqrt() as f32
        } else {
            0.0
        };
        // Der Koeffizient gilt pro Sample, angewandt wird er einmal pro Block.
        // Ohne die Umrechnung glättet der Filter um den Faktor `frames` zu träge —
        // bei 480er Blöcken wären aus 65 ms rund 31 Sekunden geworden.
        let k = 1.0 - (1.0 - self.rms_koeffizient).powi(frames as i32);
        self.rms += (effektiv - self.rms) * k;

        // Denormal-Schutz: ausklingende Anzeigen laufen sonst in subnormale Zahlen und
        // kosten CPU, obwohl längst Stille herrscht.
        if self.spitze.is_subnormal() {
            self.spitze = 0.0;
        }
        if self.rms.is_subnormal() {
            self.rms = 0.0;
        }
    }

    /// Aktueller Spitzenwert, linear.
    pub fn spitze(&self) -> f32 {
        self.spitze
    }

    /// Wird vor der Begrenzung gemessen.
    pub fn gehalten(&self) -> f32 {
        self.spitze_gehalten
    }

    /// Setzt die gehaltene Spitze zurück — das Quittieren der Clip-Anzeige.
    pub fn gehalten_zuruecksetzen(&mut self) {
        self.spitze_gehalten = 0.0;
    }

    /// Aktueller Effektivwert, linear.
    pub fn rms(&self) -> f32 {
        self.rms
    }
}

/// One-Pole-Koeffizient für eine Zeitkonstante: `a = 1 − e^(−1/(fs·tau))`.
fn koeffizient(abtastrate: f32, tau_ms: f32) -> f32 {
    let sr = abtastrate.max(1.0);
    let tau_s = tau_ms.max(0.01) / 1000.0;
    (1.0 - (-1.0 / (tau_s * sr)).exp()).clamp(1e-9, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    /// Speist einen konstanten Pegel für die angegebene Dauer ein.
    fn speise(m: &mut Pegelmesser, pegel: f32, sekunden: f32) {
        let frames = 480; // 10 ms Blöcke
        let bloecke = ((SR * sekunden) / frames as f32) as usize;
        for _ in 0..bloecke {
            let qs = f64::from(pegel) * f64::from(pegel) * frames as f64;
            m.block(pegel.abs(), qs, frames);
        }
    }

    #[test]
    fn beginnt_bei_null() {
        let m = Pegelmesser::neu(SR);
        assert_eq!(m.spitze(), 0.0);
        assert_eq!(m.rms(), 0.0);
        assert_eq!(m.gehalten(), 0.0);
    }

    #[test]
    fn spitze_springt_sofort_hoch() {
        let mut m = Pegelmesser::neu(SR);
        m.block(0.8, 0.0, 480);
        assert!(
            (m.spitze() - 0.8).abs() < 1e-6,
            "Spitze muss sofort folgen, war {}",
            m.spitze()
        );
    }

    #[test]
    fn spitze_faellt_danach_ab() {
        let mut m = Pegelmesser::neu(SR);
        m.block(1.0, 0.0, 480);
        let hoch = m.spitze();
        speise(&mut m, 0.0, 0.5);
        assert!(
            m.spitze() < hoch * 0.3,
            "Spitze fiel zu langsam: {}",
            m.spitze()
        );
    }

    #[test]
    fn gehaltene_spitze_bleibt_stehen() {
        let mut m = Pegelmesser::neu(SR);
        m.block(0.9, 0.0, 480);
        speise(&mut m, 0.0, 1.0);
        assert!(
            (m.gehalten() - 0.9).abs() < 1e-6,
            "gehaltene Spitze war {}",
            m.gehalten()
        );
    }

    #[test]
    fn rms_naehert_sich_dem_eingespeisten_pegel() {
        // Bei konstantem Gleichwert 0,5 muss der Effektivwert gegen 0,5 laufen.
        let mut m = Pegelmesser::neu(SR);
        speise(&mut m, 0.5, 1.0);
        assert!(
            (m.rms() - 0.5).abs() < 0.02,
            "Effektivwert war {} statt ~0,5",
            m.rms()
        );
    }

    #[test]
    fn rms_eines_sinus_ist_amplitude_durch_wurzel_zwei() {
        // Der Lehrbuchwert: RMS = A / sqrt(2) = 0,7071 * A.
        let mut m = Pegelmesser::neu(SR);
        let frames = 480;
        for block in 0..300 {
            let mut qs = 0.0f64;
            let mut spitze = 0.0f32;
            for i in 0..frames {
                let n = block * frames + i;
                let s = (std::f32::consts::TAU * 100.0 * n as f32 / SR).sin();
                qs += f64::from(s) * f64::from(s);
                spitze = spitze.max(s.abs());
            }
            m.block(spitze, qs, frames);
        }
        let erwartet = 1.0 / 2.0f32.sqrt();
        assert!(
            (m.rms() - erwartet).abs() < 0.02,
            "Effektivwert war {} statt ~{erwartet}",
            m.rms()
        );
    }

    #[test]
    fn klingt_sauber_auf_null_aus() {
        let mut m = Pegelmesser::neu(SR);
        speise(&mut m, 1.0, 0.2);
        speise(&mut m, 0.0, 5.0);
        assert!(
            !m.spitze().is_subnormal(),
            "subnormale Spitze: {:e}",
            m.spitze()
        );
        assert!(
            !m.rms().is_subnormal(),
            "subnormaler Effektivwert: {:e}",
            m.rms()
        );
        assert!(m.spitze() < 1e-6 && m.rms() < 1e-6, "nicht ausgeklungen");
    }

    #[test]
    fn leerer_block_stuerzt_nicht_ab() {
        let mut m = Pegelmesser::neu(SR);
        m.block(0.0, 0.0, 0);
        assert!(m.rms().is_finite());
    }
}
