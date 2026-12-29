//! Innenwerte eines Geräts: was der Klang in diesem Augenblick rechnet.
//!
//! Das Live-Bild einer Spur trägt die Rechenwerte der zuletzt angeschlagenen Stimme ihres Geräts. Eine Kurve in der
//! Oberfläche zeigt damit, wo der Ton gerade steht, statt die Reglerstellung zu wiederholen: die Filterfrequenz nach
//! Hülle, Akzent, LFO und Tonfolge, den Stand beider Hüllen, die klingende Tonhöhe im Gleiten.
//!
//! Was ein Gerät nicht hat, ist `NaN`, nie erfunden. Ebenso alles, solange keine Stimme klingt.

use super::kokytos_gut::Schnipselgut;
use super::{GeraeteZustand, Modell};

/// Die Rechenwerte einer klingenden Stimme und die Anschläge ihrer Spur.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Innen {
    /// Die Grenzfrequenz des Filters in Hz.
    pub filter_hz: f32,
    /// Stand der Lautstärkehülle, 0 bis 1.
    pub huelle: f32,
    /// Stand der Filterhülle, 0 bis 1; bei Styx die Lage in der Fahrt.
    pub filterhuelle: f32,
    /// Wert des LFO, −1 bis 1.
    pub lfo: f32,
    /// Die klingende Tonhöhe in Hz.
    pub ton_hz: f32,
    /// Zählt auch, wenn das Gerät sonst nichts nennt.
    pub anschlaege: u32,
    pub seit_s: f32,
    pub eigen: [f32; 3],
}

impl Innen {
    /// Nichts vorhanden.
    pub const NICHTS: Self = Self {
        filter_hz: f32::NAN,
        huelle: f32::NAN,
        filterhuelle: f32::NAN,
        lfo: f32::NAN,
        ton_hz: f32::NAN,
        anschlaege: 0,
        seit_s: f32::NAN,
        eigen: [f32::NAN; 3],
    };

    /// Ob gerade eine Stimme klingt.
    pub fn klingt(&self) -> bool {
        self.seit_s.is_finite()
    }

    /// Hülle und LFO in ihren Grenzen, und statt einer unendlichen Frequenz keine.
    fn bereinigt(mut self) -> Self {
        for hz in [&mut self.filter_hz, &mut self.ton_hz] {
            if !hz.is_finite() {
                *hz = f32::NAN;
            }
        }
        self.huelle = self.huelle.clamp(0.0, 1.0);
        self.filterhuelle = self.filterhuelle.clamp(0.0, 1.0);
        self.lfo = self.lfo.clamp(-1.0, 1.0);
        self
    }
}

impl GeraeteZustand {
    /// Wie [`Self::innen`], dazu die Leitung der Stimme und die Aufnahme ihrer Spur: Hekate misst ihre drei Chöre in der
    /// Leitung, die Klangbänke ihre Spieler, Kokytos liest seine Stelle an der Aufnahme.
    pub fn innen_aus(&self, leitung: &[f32], gut: Option<&Schnipselgut>) -> Innen {
        if self.ruht() {
            return Innen::NICHTS;
        }
        match &self.modell {
            Modell::Hekate(h) => h.innen(leitung).bereinigt(),
            Modell::Kokytos(k) => k.innen(leitung, gut).bereinigt(),
            Modell::Probenspiel(p) => p.innen_aus(leitung).bereinigt(),
            _ => self.innen(),
        }
    }

    /// Die Rechenwerte dieses Zustands; [`Innen::NICHTS`], wenn er ruht. Anschläge und Alter trägt der Sequenzer ein.
    pub fn innen(&self) -> Innen {
        if self.ruht() {
            return Innen::NICHTS;
        }
        let fs = self.abtastrate;
        match &self.modell {
            Modell::Kick(k) => k.innen(),
            Modell::Fell(f) => f.innen(),
            Modell::Clap(c) => c.innen(),
            Modell::Hat(h) => h.innen(),
            Modell::Becken(b) => b.innen(),
            Modell::Cowbell(c) => c.innen(),
            Modell::Charon(c) => c.innen(fs),
            Modell::Lethe(l) => l.innen(fs),
            Modell::ThKick(k) => k.innen(),
            Modell::ThGrollen(r) => r.innen(),
            Modell::ThSnare(s) => s.innen(),
            Modell::ThTom(t) => t.innen(),
            Modell::ThRim(r) => r.innen(),
            Modell::ThClap(c) => c.innen(),
            Modell::ThBlech(b) => b.innen(),
            Modell::Makaria(e) => e.innen(fs),
            Modell::StyxRausch(m) => m.innen(fs),
            Modell::StyxTon(m) => m.innen(fs),
            Modell::StyxSchlag(m) => m.innen(fs),
            Modell::Probenspiel(p) => p.innen(),
            Modell::Wellentafel(p) => p.innen(),
            Modell::Tantalos(t) => t.innen(),
            Modell::Empusa(e) => e.innen(),
            // Ein neues Modell nennt nichts, bis es hier steht; `jede_geraetestimme_nennt_ihre_huelle` findet es.
            _ => Innen::NICHTS,
        }
        .bereinigt()
    }
}

#[cfg(test)]
mod tests {
    use super::super::*;
    use super::Innen;

    const FS: f32 = 48_000.0;

    /// Schlägt eine Stimme mit den Vorgaben ihrer Tafel und den genannten Reglern an und gibt die Innenwerte am Ende
    /// jedes Blocks von 480 Frames.
    fn lauf(stimme: GeraeteStimme, note: u8, regler: &[(&str, f32)], bloecke: usize) -> Vec<Innen> {
        let mut werte = vorgaben(stimme);
        for (kennung, wert) in regler {
            werte[usize::from(param_index(stimme, kennung).expect(kennung))] = *wert;
        }
        let quelle = Metallquelle {
            frame: 0,
            takt: Takt::OHNE,
            tabellen: Some(metallbank::Metalltabellen::fuer(FS)),
            thanatos: Some(thanatos_tafeln()),
        };
        // Der Pool gibt jeder Stimme eine Leitung; Phlegethon klingt nur mit ihr und mit gerechneten Tafeln.
        wellentafeln_bereiten();
        let mut leitung = vec![0.0; LEITUNG_VORAB];
        let mut zustand = GeraeteZustand::neu(stimme, FS);
        assert_eq!(zustand.innen().anschlaege, 0);
        assert!(zustand.innen().huelle.is_nan(), "{stimme:?} ruht");
        zustand.anschlag(note, 100, &werte, 7, quelle);
        (0..bloecke)
            .map(|_| {
                for _ in 0..480 {
                    zustand.naechstes_stereo_mit(&mut leitung);
                }
                zustand.innen()
            })
            .collect()
    }

    /// Kein Gerät schweigt, während es klingt, und keines nennt etwas außerhalb seiner Grenzen. Die Klangbankstimme
    /// ruht ohne Bank; sie prüft `probenspiel_tests.rs`.
    #[test]
    fn jede_geraetestimme_nennt_ihre_huelle() {
        for stimme in GeraeteStimme::ALLE {
            let innen = lauf(stimme, 36, &[], 4);
            // Hekate und Kokytos nennen ihre Werte nur mit Leitung und Aufnahme (`innen_aus`); sie prüft ihr eigenes Modul.
            // Das Register der Bänke gilt für den ganzen Prozess: Hat ein anderer Test eine Prüfbank gewünscht, klingt sie.
            if matches!(
                stimme,
                GeraeteStimme::BankPoly | GeraeteStimme::TuttiPoly | GeraeteStimme::SlicePoly
            ) {
                let huelle = innen[1].huelle;
                assert!(huelle.is_nan() || (0.0..=1.0).contains(&huelle));
                continue;
            }
            for (i, w) in innen.iter().enumerate().take(2) {
                assert!(
                    (0.0..=1.0).contains(&w.huelle),
                    "{stimme:?}, Block {i}: {w:?}"
                );
                assert!(
                    w.huelle > 0.0 || stimme == GeraeteStimme::FxSweep,
                    "{stimme:?}: {w:?}"
                );
                for hz in [w.filter_hz, w.ton_hz] {
                    assert!(
                        hz.is_nan() || (1.0..24_000.0).contains(&hz),
                        "{stimme:?}: {w:?}"
                    );
                }
                assert!(
                    !(w.filterhuelle.abs() > 1.0 || w.lfo.abs() > 1.0),
                    "{stimme:?}: {w:?}"
                );
            }
        }
    }

    /// Die Filterfrequenz folgt der Hülle und den Reglern. Lethe: vom Grundton des Filters `Oktaven · Hülle` nach
    /// oben, in jedem Augenblick; ohne Oktaven steht sie auf dem Regler.
    #[test]
    fn lethes_filter_folgt_huelle_und_reglern() {
        let regler = |oktaven| {
            [
                ("filter.baseHz", 200.0),
                ("lethe.envOctaves", oktaven),
                ("filter.keyTrack", 0.0),
                ("lethe.accent", 0.0),
                ("lethe.lfoFilter", 0.0),
                ("lethe.decaySeconds", 0.4),
                ("lethe.sustain", 0.0),
            ]
        };
        let still = lauf(GeraeteStimme::MonoOta, 45, &regler(0.0), 20);
        assert!(
            still
                .iter()
                .all(|w| (w.filter_hz / 200.0 - 1.0).abs() < 0.01)
        );
        let offen = lauf(GeraeteStimme::MonoOta, 45, &regler(4.0), 20);
        let je_huelle = |w: &Innen| (w.filter_hz / 200.0).log2() / w.filterhuelle;
        let oktaven = je_huelle(&offen[0]);
        assert!(
            (1.0..=4.0).contains(&oktaven),
            "{oktaven} Oktaven bei voller Hülle"
        );
        for (vorher, w) in offen.iter().zip(&offen[1..]) {
            assert!(w.filterhuelle < vorher.filterhuelle && w.filter_hz < vorher.filter_hz);
            assert!((je_huelle(w) - oktaven).abs() < 0.01, "{w:?}");
        }
        let halb = lauf(GeraeteStimme::MonoOta, 45, &regler(2.0), 1);
        assert!(
            (je_huelle(&halb[0]) / oktaven - 0.5).abs() < 0.01,
            "halbe Tiefe"
        );
    }

    /// Lethes LFO: Der genannte Wert ist der, um den Filter und Ton gerade verschoben sind.
    #[test]
    fn lethes_lfo_zeigt_was_er_verschiebt() {
        let w = lauf(
            GeraeteStimme::MonoOta,
            57,
            &[
                ("filter.baseHz", 800.0),
                ("lethe.envOctaves", 0.0),
                ("filter.keyTrack", 0.0),
                ("lethe.accent", 0.0),
                ("lethe.lfoWave", 0.0),
                ("lethe.lfoRateHz", 5.0),
                ("lethe.lfoFilter", 1.0),
                ("lethe.lfoPitch", 2.0),
                ("lethe.pitchEnvSemitones", 0.0),
                ("lethe.tuneSemitones", 0.0),
                ("lethe.sustain", 1.0),
            ],
            60,
        );
        let tief = w.iter().fold(f32::MAX, |a, w| a.min(w.lfo));
        let hoch = w.iter().fold(f32::MIN, |a, w| a.max(w.lfo));
        assert!(tief < -0.9 && hoch > 0.9, "{tief} bis {hoch}");
        for w in &w[4..] {
            assert!(((w.filter_hz / 800.0).log2() - w.lfo).abs() < 0.02, "{w:?}");
            let halbtoene = 12.0 * (w.ton_hz / 220.0).log2();
            assert!((halbtoene - 2.0 * w.lfo).abs() < 0.02, "{w:?}");
        }
    }

    /// Charon: Filter und Hauptverlauf fallen gemeinsam; mit weniger Hülle öffnet er weniger weit.
    #[test]
    fn charons_filter_folgt_seinem_hauptverlauf() {
        let mit = |oktaven| {
            lauf(
                GeraeteStimme::AcidLadder,
                45,
                &[("filter.baseHz", 300.0), ("acid.envOctaves", oktaven)],
                12,
            )
        };
        let (weit, eng) = (mit(4.0), mit(1.0));
        for (vorher, w) in weit.iter().zip(&weit[1..]) {
            assert!(w.filterhuelle < vorher.filterhuelle && w.filter_hz < vorher.filter_hz);
        }
        assert!(weit[0].filter_hz > 2.0 * eng[0].filter_hz, "{:?}", weit[0]);
    }

    /// Makaria: Die Filterhülle hebt den Tiefpass, und er fällt mit ihr.
    #[test]
    fn elysions_filter_folgt_seiner_huelle() {
        let w = lauf(
            GeraeteStimme::SupersawPoly,
            57,
            &[
                ("filter.baseHz", 400.0),
                ("elysion.envOctaves", 3.0),
                ("elysion.filterAttackSeconds", 0.001),
                ("elysion.filterDecaySeconds", 0.3),
                ("elysion.filterSustain", 0.0),
            ],
            16,
        );
        for (vorher, w) in w[1..].iter().zip(&w[2..]) {
            assert!(w.filterhuelle < vorher.filterhuelle && w.filter_hz < vorher.filter_hz);
        }
        assert!(w[1].filter_hz > 1.5 * w[15].filter_hz, "{:?}", w[1]);
    }

    /// Wer eine Tonhöhe spielt, nennt die klingende: eine Oktave höher gespielt, doppelt so hoch.
    #[test]
    fn die_tonhoehe_ist_die_gespielte() {
        for stimme in GeraeteStimme::ALLE {
            if !stimme.merkmale().tonhoehe || stimme == GeraeteStimme::BankPoly {
                continue;
            }
            let ton = |note| lauf(stimme, note, &[], 3)[2].ton_hz;
            let (tief, hoch) = (ton(45), ton(57));
            if tief.is_nan() {
                assert!(hoch.is_nan(), "{stimme:?}");
                continue;
            }
            assert!(
                (hoch / tief - 2.0).abs() < 0.05,
                "{stimme:?}: {tief} und {hoch}"
            );
        }
        let regler = [
            ("lethe.tuneSemitones", 0.0),
            ("lethe.lfoPitch", 0.0),
            ("lethe.pitchEnvSemitones", 0.0),
        ];
        let ton = lauf(GeraeteStimme::MonoOta, 57, &regler, 1)[0].ton_hz;
        assert!((ton - 220.0).abs() < 0.5, "{ton}");
    }

    /// Eine Kick fällt: Hülle und Tonhöhe sinken. Eine Fahrt steigt: Ihre Lage geht von vorn nach hinten.
    #[test]
    fn eine_kick_faellt_und_eine_fahrt_laeuft() {
        for kick in [GeraeteStimme::DrumKick, GeraeteStimme::VcoKick] {
            let w = lauf(kick, 36, &[], 12);
            assert!(w[0].ton_hz > w[11].ton_hz, "{kick:?}: {:?}", w[0]);
            assert!(w[1].huelle > w[11].huelle, "{kick:?}");
        }
        let w = lauf(GeraeteStimme::FxSweep, 36, &[("styx.timeSeconds", 1.0)], 50);
        for (vorher, w) in w.iter().zip(&w[1..]) {
            assert!(w.filterhuelle > vorher.filterhuelle, "{w:?}");
        }
        assert!((w[49].filterhuelle - 0.5).abs() < 0.05, "{:?}", w[49]);
    }
}
