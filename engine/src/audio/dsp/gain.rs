//! Lautstärke: Umrechnung und knackfreies Nachfahren.
//!
//! Echtzeit-Zone.

/// Ab hier gilt ein Pegel als Stille. −120 dB liegt weit unter allem Hörbaren.
pub const STILLE_DB: f32 = -120.0;

/// Dezibel in linearen Faktor. `STILLE_DB` und darunter ergibt exakt 0.
#[inline]
pub fn db_zu_linear(db: f32) -> f32 {
    if db <= STILLE_DB {
        0.0
    } else {
        10.0_f32.powf(db / 20.0)
    }
}

/// Fährt einen Wert exponentiell auf sein Ziel zu, statt zu springen.
///
/// Ein direkter Sprung erzeugt einen hörbaren Knack (Zipper-Noise).
#[derive(Debug, Clone)]
pub struct Glaetter {
    aktuell: f32,
    ziel: f32,
    koeffizient: f32,
    /// Steht der Glätter exakt? Jede Stelle, die `aktuell`, `ziel` oder `koeffizient` schreibt, setzt ihn neu.
    steht: bool,
    #[cfg(test)]
    einrasten_aus: bool,
}

/// Die Bedingung des schnellen Wegs in [`Glaetter::naechstes`].
#[inline(always)]
fn steht_exakt(aktuell: f32, ziel: f32, koeffizient: f32) -> bool {
    aktuell == ziel && ziel.is_finite() && !ziel.is_subnormal() && koeffizient.is_finite()
}

impl Glaetter {
    /// Neuer Glätter mit Startwert und Zeitkonstante in Millisekunden.
    pub fn neu(abtastrate: f32, tau_ms: f32, start: f32) -> Self {
        let koeffizient = koeffizient(abtastrate, tau_ms);
        Self {
            aktuell: start,
            ziel: start,
            koeffizient,
            steht: steht_exakt(start, start, koeffizient),
            #[cfg(test)]
            einrasten_aus: false,
        }
    }

    /// Setzt das Ziel. Der Wert wird darauf zubewegt, nicht dorthin gesetzt.
    ///
    /// Dasselbe Ziel Bit für Bit ändert nichts — auch nicht an `steht`; viele Rufer setzen es je Sample.
    #[inline]
    pub fn setze_ziel(&mut self, ziel: f32) {
        if ziel.to_bits() == self.ziel.to_bits() {
            return;
        }
        self.ziel = ziel;
        self.steht = steht_exakt(self.aktuell, ziel, self.koeffizient);
    }

    /// Setzt Ziel und aktuellen Wert — ohne Rampe.
    ///
    /// Der Ausnahmefall. Gebraucht wird er, wenn die Rampe selbst schaden
    /// würde: Springt eine Filter-Eckfrequenz von 20 kHz auf 20 Hz, führte
    /// ein gleitender Übergang sie durch den ganzen hörbaren Bereich — ein
    /// deutliches Zwitschern, obwohl beide Endpunkte still sind.
    #[inline]
    pub fn setze_sofort(&mut self, wert: f32) {
        self.ziel = wert;
        self.aktuell = wert;
        self.steht = steht_exakt(wert, wert, self.koeffizient);
    }

    /// Nächster Wert.
    #[inline]
    pub fn naechstes(&mut self) -> f32 {
        // Nur exakt ruhende normale Werte/Null; alle anderen Faelle rechnen den vollen Schritt. Die Bedingung steht
        // in `steht` (gerechnet, wo sich der Zustand aendert) und spart vier Pruefungen je Sample.
        if self.steht {
            // Wie beim Einrasten: das Ziel bestimmt auch +/-0. Danach gilt die Bedingung weiter.
            self.aktuell = self.ziel;
            return self.aktuell;
        }
        let vorher = self.aktuell;
        self.aktuell += (self.ziel - self.aktuell) * self.koeffizient;

        // Auf das Ziel einrasten, sobald der Rest unhörbar ist.
        //
        // Ohne das kommt der Glätter nie exakt an: der Zuwachs ist irgendwann kleiner als
        // ein halbes ULP von `f32`, die Addition ändert nichts mehr, und ein winziger Rest
        // bleibt für immer stehen.
        if nah_genug(self.aktuell, self.ziel)
            || (self.aktuell == vorher && self.zuwachs_darf_einrasten())
        {
            // Bei hohen Raten kann f32 vor der Ruheschwelle stagnieren. Ein
            // mathematisch positiver Zuwachs, der weggerundet wird, rastet ein.
            self.aktuell = self.ziel;
        }

        // Denormal-Schutz: beim Ausklingen gegen null wird der Wert subnormal und kostet
        // je nach CPU 30-200 Taktzyklen pro Rechnung. Ein Vergleich pro Sample ist
        // billiger als diese Strafe.
        if self.aktuell.is_subnormal() {
            self.aktuell = 0.0;
        }
        self.steht = steht_exakt(self.aktuell, self.ziel, self.koeffizient);
        self.aktuell
    }

    /// Der Wert, den jeder weitere Schritt gäbe, wenn der Glätter steht: `Some(ziel)` genau dann, wenn
    /// [`Glaetter::naechstes`] den schnellen Weg nähme. Liest nur.
    #[inline]
    pub fn fest(&self) -> Option<f32> {
        self.steht.then_some(self.ziel)
    }

    /// `n ≥ 1` Schritte eines stehenden Glätters in einem: Steht er, gibt jeder Schritt das Ziel und setzt `aktuell`
    /// darauf — danach steht er weiter. Hier geschieht das einmal, und der Aufrufer nimmt den Wert für den ganzen Block:
    /// Bit für Bit dasselbe wie `n` Rufe von [`Glaetter::naechstes`]. Steht er nicht, ändert sich nichts, und der
    /// Aufrufer rechnet Schritt für Schritt.
    #[inline]
    pub fn konstant(&mut self) -> Option<f32> {
        if self.steht {
            self.aktuell = self.ziel;
            Some(self.aktuell)
        } else {
            None
        }
    }

    #[cfg(test)]
    fn naechstes_original_fuer_test(&mut self) -> f32 {
        let vorher = self.aktuell;
        self.aktuell += (self.ziel - self.aktuell) * self.koeffizient;

        // Auf das Ziel einrasten, sobald der Rest unhörbar ist.
        //
        // Ohne das kommt der Glätter nie exakt an: der Zuwachs ist irgendwann kleiner als
        // ein halbes ULP von `f32`, die Addition ändert nichts mehr, und ein winziger Rest
        // bleibt für immer stehen.
        if nah_genug(self.aktuell, self.ziel)
            || (self.aktuell == vorher && self.zuwachs_darf_einrasten())
        {
            // Bei hohen Raten kann f32 vor der Ruheschwelle stagnieren. Ein
            // mathematisch positiver Zuwachs, der weggerundet wird, rastet ein.
            self.aktuell = self.ziel;
        }

        // Denormal-Schutz: beim Ausklingen gegen null wird der Wert subnormal und kostet
        // je nach CPU 30-200 Taktzyklen pro Rechnung. Ein Vergleich pro Sample ist
        // billiger als diese Strafe.
        if self.aktuell.is_subnormal() {
            self.aktuell = 0.0;
        }
        self.steht = steht_exakt(self.aktuell, self.ziel, self.koeffizient);
        self.aktuell
    }

    #[inline]
    fn zuwachs_darf_einrasten(&self) -> bool {
        #[cfg(test)]
        if self.einrasten_aus {
            return false;
        }
        true
    }

    /// Aktueller Wert, ohne ihn weiterzubewegen.
    #[inline]
    pub fn wert(&self) -> f32 {
        self.aktuell
    }

    /// Nur lesende Diagnose des wirklich verwendeten f32-Zustands.
    pub(crate) fn beleg_bits(&self) -> [u32; 3] {
        [
            self.aktuell.to_bits(),
            self.ziel.to_bits(),
            self.koeffizient.to_bits(),
        ]
    }

    /// Derselbe Schritt auf einer lokalen Kopie; kein Audiozustand wird bewegt.
    pub(crate) fn beleg_naechster(bits: [u32; 3]) -> [u32; 3] {
        let (aktuell, ziel, koeffizient) = (
            f32::from_bits(bits[0]),
            f32::from_bits(bits[1]),
            f32::from_bits(bits[2]),
        );
        let mut kopie = Self {
            aktuell,
            ziel,
            koeffizient,
            steht: steht_exakt(aktuell, ziel, koeffizient),
            #[cfg(test)]
            einrasten_aus: false,
        };
        kopie.naechstes();
        kopie.beleg_bits()
    }

    /// Ob das Ziel praktisch erreicht ist.
    pub fn ruht(&self) -> bool {
        nah_genug(self.aktuell, self.ziel)
    }

    /// Nur Tests: setzt den Koeffizienten von Hand (auch ungültig) — und mit ihm den Merker `steht`, der davon abhängt.
    #[cfg(test)]
    fn setze_koeffizient_fuer_test(&mut self, koeffizient: f32) {
        self.koeffizient = koeffizient;
        self.steht = steht_exakt(self.aktuell, self.ziel, koeffizient);
    }
}

/// Die Schranke ist relativ, weil der Glätter sowohl Lautstärken (0 bis 1)
/// als auch Frequenzen (bis 20000) führt. Eine feste absolute Schranke wäre für
/// das eine zu grob und für das andere unerreichbar.
#[inline]
fn nah_genug(a: f32, b: f32) -> bool {
    (a - b).abs() <= 1e-4 * b.abs().max(1.0)
}

/// Koeffizient des One-Pole-Filters für eine Zeitkonstante.
fn koeffizient(abtastrate: f32, tau_ms: f32) -> f32 {
    let sr = abtastrate.max(1.0);
    let tau_s = (tau_ms.max(0.01)) / 1000.0;
    let k = 1.0 - (-1.0 / (tau_s * sr)).exp();
    // Auf einen gutartigen Bereich begrenzen: 1.0 wäre ein sofortiger Sprung,
    // 0.0 würde nie ankommen. Beides wollen wir nicht.
    k.clamp(1e-6, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    /// `konstant` ist `n ≥ 1` Schritte: Für stehende Glätter (auch −0,0 gegen +0,0, das Ziel gewinnt) gibt `konstant`
    /// den Wert, den jeder Schritt gäbe, und hinterlässt denselben Zustand wie ein bis hundert Schritte; `fest` liest
    /// dasselbe, ohne etwas zu ändern. Kontrolle: Ein rampender Glätter steht nicht — `fest` und `konstant` sagen
    /// `None` und ändern nichts.
    #[test]
    fn konstant_ist_n_schritte_eines_stehenden_glaetters() {
        let stehende = || {
            let mut a = Glaetter::neu(48_000.0, 10.0, 0.7);
            let mut b = Glaetter::neu(48_000.0, 10.0, 0.0);
            b.aktuell = -0.0;
            b.steht = steht_exakt(b.aktuell, b.ziel, b.koeffizient);
            let mut c = Glaetter::neu(48_000.0, 2.0, 1.0);
            c.setze_ziel(0.25);
            for _ in 0..20_000 {
                let _ = c.naechstes();
            }
            [a.clone(), b, c, {
                a.setze_sofort(1.0);
                a
            }]
        };
        for g in stehende() {
            assert!(g.steht, "{g:?}");
            for n in [1usize, 2, 7, 100] {
                let mut einzeln = g.clone();
                let werte: Vec<u32> = (0..n).map(|_| einzeln.naechstes().to_bits()).collect();
                let mut block = g.clone();
                assert_eq!(block.fest().map(f32::to_bits), Some(werte[0]));
                let wert = block.konstant().expect("steht");
                assert!(werte.iter().all(|&w| w == wert.to_bits()));
                assert_eq!(format!("{einzeln:?}"), format!("{block:?}"));
            }
        }
        let mut rampe = Glaetter::neu(48_000.0, 10.0, 0.0);
        rampe.setze_ziel(1.0);
        let vorher = format!("{rampe:?}");
        assert_eq!(rampe.fest(), None);
        assert_eq!(rampe.konstant(), None);
        assert_eq!(format!("{rampe:?}"), vorher);
    }

    #[test]
    fn sofort_setzen_ueberspringt_die_rampe() {
        let mut g = Glaetter::neu(48_000.0, 10.0, 1.0);
        g.setze_sofort(0.25);
        assert_eq!(g.wert(), 0.25, "der Wert muss sofort dort stehen");
        assert!(g.ruht(), "und es darf nichts mehr nachlaufen");
        assert_eq!(g.naechstes(), 0.25);
    }

    const SR: f32 = 48_000.0;

    #[test]
    fn dezibel_umrechnung() {
        assert!((db_zu_linear(0.0) - 1.0).abs() < 1e-6);
        assert!((db_zu_linear(-6.0) - 0.501_187).abs() < 1e-4);
        assert!((db_zu_linear(-20.0) - 0.1).abs() < 1e-6);
        assert_eq!(db_zu_linear(STILLE_DB), 0.0);
        assert_eq!(db_zu_linear(-200.0), 0.0);
    }

    #[test]
    fn springt_nicht_sondern_gleitet() {
        let mut g = Glaetter::neu(SR, 10.0, 0.0);
        g.setze_ziel(1.0);
        let erster = g.naechstes();
        assert!(
            erster > 0.0 && erster < 0.01,
            "erster Schritt war ein Sprung: {erster}"
        );
    }

    #[test]
    fn erreicht_das_ziel_nach_etwa_fuenf_tau() {
        // Ein One-Pole ist nach 5 Zeitkonstanten auf > 99 % des Ziels.
        let tau_ms = 10.0;
        let mut g = Glaetter::neu(SR, tau_ms, 0.0);
        g.setze_ziel(1.0);
        let samples = (SR * (tau_ms / 1000.0) * 5.0) as usize;
        for _ in 0..samples {
            g.naechstes();
        }
        assert!(g.wert() > 0.99, "nach 5 tau erst bei {}", g.wert());
    }

    #[test]
    fn schrittweite_bleibt_unhoerbar_klein() {
        // Das ist die eigentliche Zusicherung: kein einzelner Schritt darf
        // gross genug sein, um zu knacken.
        let mut g = Glaetter::neu(SR, 10.0, 0.0);
        g.setze_ziel(1.0);
        let mut vorher = g.wert();
        for _ in 0..(SR as usize) {
            let jetzt = g.naechstes();
            assert!(
                (jetzt - vorher).abs() < 0.01,
                "Sprung von {vorher} auf {jetzt}"
            );
            vorher = jetzt;
        }
    }

    #[test]
    fn klingt_sauber_auf_null_aus() {
        let mut g = Glaetter::neu(SR, 5.0, 1.0);
        g.setze_ziel(0.0);
        for _ in 0..(SR as usize) {
            let w = g.naechstes();
            assert!(!w.is_subnormal(), "subnormaler Wert im Ausklang: {w:e}");
        }
        assert_eq!(
            g.wert(),
            0.0,
            "muss exakt auf 0 landen, nicht knapp daneben"
        );
    }

    #[test]
    fn ruht_erkennt_das_ende_der_rampe() {
        let mut g = Glaetter::neu(SR, 1.0, 0.0);
        assert!(g.ruht());
        g.setze_ziel(1.0);
        assert!(!g.ruht());
        for _ in 0..(SR as usize) {
            g.naechstes();
        }
        assert!(g.ruht());
    }
    #[test]
    fn der_glaetter_rastet_auch_bei_hohen_raten_ein() {
        let rampen = [
            (0.0, 1.0),
            (1.0, 0.0),
            (0.0, 0.5),
            (0.5, 1.0),
            (1.0, 0.25),
            (0.25, 1.0),
            (0.0, 0.9),
            (0.2, 0.8),
            (1.0, 0.001),
        ];
        for rate in [
            48_000.0f32,
            96_000.0,
            192_000.0,
            352_800.0,
            384_000.0,
            768_000.0,
        ] {
            let mut stagnierende_rampen = 0;
            for (start, ziel) in rampen {
                let mut neu = Glaetter::neu(rate, 10.0, start);
                let mut alt = neu.clone();
                alt.einrasten_aus = true;
                neu.setze_ziel(ziel);
                alt.setze_ziel(ziel);
                for _ in 0..(0.4 * rate) as usize {
                    let n = neu.naechstes();
                    let a = alt.naechstes();
                    if rate <= 192_000.0 {
                        assert_eq!(
                            n.to_bits(),
                            a.to_bits(),
                            "{rate} Hz: übliche Rate verändert"
                        );
                    }
                }
                assert!(
                    neu.ruht(),
                    "{rate} Hz, {start} -> {ziel}: Rampe bleibt wach"
                );
                stagnierende_rampen += usize::from(!alt.ruht());
            }
            eprintln!("Glätter {rate} Hz: {stagnierende_rampen} stagnierende Rampen im Mutanten");
            if rate >= 352_800.0 {
                assert!(
                    stagnierende_rampen > 0,
                    "Kontrolle sieht die Stagnation nicht"
                );
            }
        }
    }

    #[test]
    fn der_merker_steht_aendert_keinen_schritt() {
        fn originalschritt(z: &mut (f32, f32, f32)) -> f32 {
            let (aktuell, ziel, koeff) = *z;
            if aktuell == ziel && ziel.is_finite() && !ziel.is_subnormal() && koeff.is_finite() {
                z.0 = ziel;
                return z.0;
            }
            let vorher = z.0;
            z.0 += (z.1 - z.0) * z.2;
            if nah_genug(z.0, z.1) || z.0 == vorher {
                z.0 = z.1;
            }
            if z.0.is_subnormal() {
                z.0 = 0.0;
            }
            z.0
        }
        let ziele = [
            0.0,
            -0.0,
            1.0,
            0.5,
            -0.25,
            f32::from_bits(1),
            -f32::from_bits(3),
            f32::MIN_POSITIVE,
            f32::INFINITY,
            f32::NAN,
            1.0e-3,
            0.999_9,
        ];
        let mut zufall = 0x1234_5678_9abc_def1u64;
        let mut naechste = move || {
            zufall ^= zufall << 13;
            zufall ^= zufall >> 7;
            zufall ^= zufall << 17;
            zufall
        };
        let mut abweichend = 0usize;
        let mut gegenprobe = 0usize;
        for rate in [48_000.0f32, 192_000.0] {
            let mut g = Glaetter::neu(rate, 2.0, 0.0);
            let mut referenz = (g.aktuell, g.ziel, g.koeffizient);
            let mut mutant = g.clone();
            for _ in 0..200_000 {
                let r = naechste();
                match r % 16 {
                    0 => {
                        let w = ziele[(r >> 8) as usize % ziele.len()];
                        g.setze_sofort(w);
                        mutant.setze_sofort(w);
                        referenz = (w, w, referenz.2);
                    }
                    1..=3 => {
                        let w = ziele[(r >> 8) as usize % ziele.len()];
                        g.setze_ziel(w);
                        mutant.ziel = w;
                        referenz.1 = w;
                    }
                    _ => {
                        let a = g.naechstes();
                        let b = originalschritt(&mut referenz);
                        let c = mutant.naechstes();
                        let gleich = |x: f32, y: f32| {
                            (x.is_nan() && y.is_nan()) || x.to_bits() == y.to_bits()
                        };
                        if !gleich(a, b)
                            || !gleich(g.aktuell, referenz.0)
                            || !gleich(g.ziel, referenz.1)
                        {
                            abweichend += 1;
                        }
                        gegenprobe += usize::from(!gleich(c, b));
                    }
                }
            }
        }
        assert_eq!(abweichend, 0, "der Merker aendert {abweichend} Schritte");
        assert!(
            gegenprobe > 100,
            "die Kontrolle sieht den veralteten Merker nicht: {gegenprobe}"
        );
    }

    #[test]
    fn exakt_ruhender_glaetter_bleibt_gegen_originalschritt_bitgleich() {
        fn vergleiche(neu: &mut Glaetter, original: &mut Glaetter) {
            let erwartet = original.naechstes_original_fuer_test();
            let wirklich = neu.naechstes();
            assert_eq!(wirklich.to_bits(), erwartet.to_bits(), "Ausgabebits");
            assert_eq!(neu.beleg_bits(), original.beleg_bits(), "ganzer Zustand");
        }

        let klein = f32::from_bits(1);
        let groesster_subnormal = f32::from_bits(f32::MIN_POSITIVE.to_bits() - 1);
        let werte = [
            0.0,
            -0.0,
            1.0,
            -1.0,
            0.25,
            -7.5,
            f32::MAX,
            -f32::MAX,
            f32::MIN_POSITIVE,
            -f32::MIN_POSITIVE,
            klein,
            -klein,
            groesster_subnormal,
            -groesster_subnormal,
        ];
        // Exakt eingerastete Werte, einschliesslich des Denormal-Gegenfalls.
        for wert in werte {
            let mut neu = Glaetter::neu(SR, 10.0, wert);
            let mut original = neu.clone();
            for _ in 0..16 {
                vergleiche(&mut neu, &mut original);
            }
        }
        // Gleiche numerische Nullen muessen das Vorzeichen des Ziels erhalten.
        for start in [0.0, -0.0] {
            for ziel in [0.0, -0.0] {
                let mut neu = Glaetter::neu(SR, 10.0, start);
                neu.setze_ziel(ziel);
                let mut original = neu.clone();
                vergleiche(&mut neu, &mut original);
                assert_eq!(neu.wert().to_bits(), ziel.to_bits());
            }
        }
        // Echte laufende Rampen und erneute Zielwechsel; kein ruht()-Shortcut.
        for rate in [48_000.0, 96_000.0, 192_000.0, 768_000.0] {
            let mut neu = Glaetter::neu(rate, 10.0, 0.0);
            let mut original = neu.clone();
            for ziel in [1.0, 0.25, -0.5, 0.0, 1.0] {
                neu.setze_ziel(ziel);
                original.setze_ziel(ziel);
                for _ in 0..4096 {
                    vergleiche(&mut neu, &mut original);
                }
            }
        }
        // Die relative Ruheschwelle ist gerade noch nicht der genaue Zielwert.
        let mut neu = Glaetter::neu(SR, 10.0, 0.999_95);
        neu.setze_ziel(1.0);
        assert!(neu.ruht());
        assert_ne!(neu.wert().to_bits(), 1.0_f32.to_bits());
        let mut original = neu.clone();
        vergleiche(&mut neu, &mut original);
        assert_eq!(neu.wert().to_bits(), 1.0_f32.to_bits());

        let nan = f32::from_bits(0x7fc0_1234);
        let negativ_nan = f32::from_bits(0xffc0_4321);
        // Auch aus Diagnosebits rekonstruierte ungueltige Koeffizienten und nichtendliche
        // Zustaende gehen durch den vollen Schritt.
        for (start, ziel) in [
            (0.0, 0.0),
            (-0.0, 0.0),
            (1.0, 1.0),
            (-1.0, -1.0),
            (f32::MIN_POSITIVE, f32::MIN_POSITIVE),
            (klein, klein),
            (klein, f32::MIN_POSITIVE),
            (f32::MIN_POSITIVE, klein),
            (0.0, f32::INFINITY),
            (f32::INFINITY, f32::INFINITY),
            (f32::NEG_INFINITY, f32::NEG_INFINITY),
            (f32::INFINITY, f32::NEG_INFINITY),
            (f32::INFINITY, 0.0),
            (nan, 1.0),
            (1.0, nan),
            (nan, negativ_nan),
        ] {
            for koeff in [
                0.0,
                -0.0,
                -1.0,
                1.0,
                2.0,
                klein,
                f32::MAX,
                f32::INFINITY,
                f32::NEG_INFINITY,
                nan,
                negativ_nan,
            ] {
                let mut neu = Glaetter::neu(SR, 10.0, start);
                neu.setze_ziel(ziel);
                neu.setze_koeffizient_fuer_test(koeff);
                let mut original = neu.clone();
                for _ in 0..8 {
                    vergleiche(&mut neu, &mut original);
                }
            }
        }
        // Bei hoher Rate stagniert dieser echte Koeffizient ausserhalb der Nahschwelle.
        // Der Stagnationsschutz muss einrasten.
        for einrasten_aus in [false, true] {
            let mut neu = Glaetter::neu(768_000.0, 10.0, 0.999_8);
            neu.setze_ziel(1.0);
            neu.einrasten_aus = einrasten_aus;
            assert!(!neu.ruht());
            let vor = neu.wert();
            let ohne_einrasten = vor + (neu.ziel - vor) * neu.koeffizient;
            assert_eq!(ohne_einrasten.to_bits(), vor.to_bits());
            let mut original = neu.clone();
            for _ in 0..16 {
                vergleiche(&mut neu, &mut original);
            }
            assert_eq!(
                neu.wert().to_bits(),
                (if einrasten_aus { vor } else { 1.0 }).to_bits()
            );
        }
    }
}
