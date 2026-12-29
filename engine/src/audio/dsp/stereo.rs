//! Stereo-Messung am finalen Master und Mono nur für den Geräte-Monitor. Echtzeit:
//! feste Felder, keine Allokation, kein Lock, kein I/O.
//!
//! Die Einordnung (Dual-Mono, praktisch mono, einseitig, gegenphasig, Stereo)
//! rechnet der Steuerpfad aus diesem Stand (`analyze::stereobild`), nicht der
//! Callback.

#[derive(Debug, Default, Clone, Copy, PartialEq)]
pub struct StereoStand {
    pub spitze_links: f32,
    pub spitze_rechts: f32,
    pub rms_links: f32,
    pub rms_rechts: f32,
    /// Normiertes Kreuzprodukt: +1 gleich, -1 gegenphasig; ohne Energie undefiniert.
    pub korrelation: Option<f32>,
    pub frames: u32,
    /// Effektivwert der Mitte (L+R)/2.
    pub mitte_rms: f32,
    /// Effektivwert der Seite (L−R)/2.
    pub seite_rms: f32,
    pub kanaele_gleich: bool,
}

#[derive(Debug, Default)]
pub struct StereoMessung {
    spitze: [f32; 2],
    quadrate: [f64; 2],
    kreuz: f64,
    /// Σ(L−R)², in `f64` gesammelt. Null genau dann, wenn L == R in jedem Frame:
    /// Die Differenz ungleicher endlicher `f32` und ihr Quadrat unterlaufen
    /// in `f64` nicht zu null. +0 und -0 gelten als derselbe Signalwert.
    seite: f64,
    frames: u32,
}

impl StereoMessung {
    pub fn leeren(&mut self) {
        *self = Self::default();
    }

    pub fn stille(&mut self, frames: usize) {
        self.leeren();
        self.frames = u32::try_from(frames).unwrap_or(u32::MAX);
    }

    #[inline]
    pub fn nimm(&mut self, links: f32, rechts: f32) {
        self.spitze[0] = self.spitze[0].max(links.abs());
        self.spitze[1] = self.spitze[1].max(rechts.abs());
        self.quadrate[0] += f64::from(links) * f64::from(links);
        self.quadrate[1] += f64::from(rechts) * f64::from(rechts);
        self.kreuz += f64::from(links) * f64::from(rechts);
        let differenz = f64::from(links) - f64::from(rechts);
        self.seite += differenz * differenz;
        self.frames = self.frames.saturating_add(1);
    }

    /// Einmal pro Statusblock; die Quadrate werden in f64 gesammelt.
    pub fn stand(&self) -> StereoStand {
        let divisor = f64::from(self.frames.max(1));
        let nenner = (self.quadrate[0] * self.quadrate[1]).sqrt();
        let korrelation = if nenner > 0.0 && nenner.is_finite() && self.kreuz.is_finite() {
            Some((self.kreuz / nenner).clamp(-1.0, 1.0) as f32)
        } else {
            None
        };
        // Σ((L−R)/2)² und Σ((L+R)/2)² = (ΣL² + ΣR²)/2 − Σ((L−R)/2)².
        let seite = self.seite * 0.25;
        let mitte = ((self.quadrate[0] + self.quadrate[1]) * 0.5 - seite).max(0.0);
        StereoStand {
            spitze_links: self.spitze[0],
            spitze_rechts: self.spitze[1],
            rms_links: (self.quadrate[0] / divisor).sqrt() as f32,
            rms_rechts: (self.quadrate[1] / divisor).sqrt() as f32,
            korrelation,
            frames: self.frames,
            mitte_rms: (mitte / divisor).sqrt() as f32,
            seite_rms: (seite / divisor).sqrt() as f32,
            kanaele_gleich: self.frames > 0 && self.seite == 0.0,
        }
    }
}

/// Der Geräte-Monitor wird erst hinter Aufnahme und allen Export-Abgriffen gefaltet.
pub struct MonoVorschau {
    anteil: f64,
    start: f64,
    ziel: f64,
    rampe_frames: u32,
    fortschritt: u32,
    an: bool,
}

impl MonoVorschau {
    pub fn neu(rate: f32) -> Self {
        Self {
            anteil: 0.0,
            start: 0.0,
            ziel: 0.0,
            rampe_frames: (f64::from(rate) * 0.005).round().max(1.0) as u32,
            fortschritt: 0,
            an: false,
        }
    }

    pub fn setze(&mut self, an: bool) {
        if self.an == an {
            return;
        }
        self.an = an;
        self.start = self.anteil;
        self.ziel = if an { 1.0 } else { 0.0 };
        self.fortschritt = 0;
    }

    pub fn an(&self) -> bool {
        self.an
    }

    pub fn verarbeite(&mut self, aus: &mut [f32], kanaele: usize) {
        if kanaele < 2 || (self.anteil == 0.0 && self.ziel == 0.0) {
            return;
        }
        for frame in aus.chunks_exact_mut(kanaele) {
            if self.fortschritt < self.rampe_frames {
                self.fortschritt += 1;
                if self.fortschritt == self.rampe_frames {
                    self.anteil = self.ziel;
                } else {
                    let t = f64::from(self.fortschritt) / f64::from(self.rampe_frames);
                    self.anteil = self.start * (1.0 - t) + self.ziel * t;
                }
            }
            // Konvexe Mischung in f64 bleibt auch für endliche Float32-Extremwerte endlich.
            let links = f64::from(frame[0]);
            let rechts = f64::from(frame[1]);
            let mono = (links + rechts) * 0.5;
            let stereo = 1.0 - self.anteil;
            frame[0] = (links * stereo + mono * self.anteil) as f32;
            frame[1] = (rechts * stereo + mono * self.anteil) as f32;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn messung_und_telemetrie_bleiben_ohne_haufenaufruf() {
        use crate::haufenzaehler::{freigegeben, gezaehlt, nullen, rufe};
        let telemetry = crate::audio::telemetrie::StereoTelemetrie::default();
        let mut meter = StereoMessung::default();
        for (left, right) in [(0.4, 0.4), (0.4, 0.0), (0.4, -0.4), (0.4, 0.2)] {
            nullen();
            meter.leeren();
            for _ in 0..960 {
                meter.nimm(std::hint::black_box(left), std::hint::black_box(right));
            }
            let measured = meter.stand();
            telemetry.setze(measured);
            let received = telemetry.lies();
            let heap = (gezaehlt(), rufe(), freigegeben());
            assert_eq!(heap, (0, 0, 0));
            assert_eq!(received, Some(measured));
            assert!(measured.rms_links > 0.0, "gemessenes Signal statt Stille");
        }
        // Kontrolle des Messgeraets: echte Allokation und Freigabe zaehlen.
        nullen();
        let allocation = std::hint::black_box(vec![1u8; 128]);
        drop(allocation);
        assert!(gezaehlt() >= 128 && rufe() > 0 && freigegeben() >= 128);
    }

    #[test]
    fn mitte_gegenphase_und_einseitiges_signal_sind_unterscheidbar() {
        for (rechts, erwartet) in [(1.0, 1.0), (-1.0, -1.0)] {
            let mut m = StereoMessung::default();
            for n in 0..480 {
                let x = (n as f32 * 0.1).sin() * 0.5;
                m.nimm(x, x * rechts);
            }
            let stand = m.stand();
            assert!((stand.korrelation.expect("Energie") - erwartet).abs() < 1e-6);
            assert!((stand.rms_links - stand.rms_rechts).abs() < 1e-6);
        }
        for (l, r) in [(0.0, 0.0), (0.5, 0.0), (0.0, 0.5)] {
            let mut m = StereoMessung::default();
            m.nimm(l, r);
            let stand = m.stand();
            assert!(stand.korrelation.is_none());
            assert_eq!(stand.spitze_links, l);
            assert_eq!(stand.spitze_rechts, r);
        }
    }

    /// Bitgleiche Kanäle haben genau null Seite; schon ein einziges abweichendes Sample
    /// (ein ulp) macht sie ungleich. Mitte und Seite teilen die Leistung: einseitig je
    /// die Hälfte, gegenphasig nur Seite.
    #[test]
    fn seitenenergie_null_heisst_bitgleich_und_ein_ulp_zaehlt() {
        let mut m = StereoMessung::default();
        for n in 0..480 {
            let x = (n as f32 * 0.07).sin() * 0.4;
            m.nimm(x, x);
        }
        let gleich = m.stand();
        assert!(gleich.kanaele_gleich);
        assert_eq!(gleich.seite_rms, 0.0);
        assert!((gleich.mitte_rms - gleich.rms_links).abs() < 1e-7);

        let mut m = StereoMessung::default();
        for n in 0..480 {
            let x = (n as f32 * 0.07).sin() * 0.4;
            let r = if n == 200 {
                f32::from_bits(x.to_bits() + 1)
            } else {
                x
            };
            m.nimm(x, r);
        }
        let fast = m.stand();
        assert!(
            !fast.kanaele_gleich,
            "ein ulp Unterschied ist nicht bitgleich"
        );
        assert!(fast.seite_rms > 0.0);

        let mut einseitig = StereoMessung::default();
        let mut gegen = StereoMessung::default();
        for n in 0..480 {
            let x = (n as f32 * 0.07).sin() * 0.4;
            einseitig.nimm(x, 0.0);
            gegen.nimm(x, -x);
        }
        let e = einseitig.stand();
        assert!((e.mitte_rms - e.seite_rms).abs() < 1e-7);
        let g = gegen.stand();
        assert_eq!(g.mitte_rms, 0.0);
        assert!((g.seite_rms - g.rms_links).abs() < 1e-7);

        let mut still = StereoMessung::default();
        still.stille(480);
        assert!(still.stand().kanaele_gleich && still.stand().rms_links == 0.0);
    }

    #[test]
    fn mono_faltet_nur_das_masterpaar_und_die_vorgabe_ist_bitgleich() {
        let mut m = MonoVorschau::neu(48_000.0);
        let mut aus = [0.5, -0.5, 0.2, 0.3, 0.4, 0.6];
        let davor = aus;
        m.verarbeite(&mut aus, 6);
        assert_eq!(aus, davor);
        m.setze(true);
        let mut frames: Vec<f32> = (0..4_800).flat_map(|_| davor).collect();
        m.verarbeite(&mut frames, 6);
        let ende = &frames[frames.len() - 6..];
        assert_eq!(ende[..2], [0.0, 0.0], "Gegenphase muss in Mono schweigen");
        assert_eq!(
            ende[2..],
            davor[2..],
            "Cue und Booth dürfen sich nicht ändern"
        );
        m.setze(false);
        let mut wieder: Vec<f32> = (0..4_800).flat_map(|_| davor).collect();
        m.verarbeite(&mut wieder, 6);
        assert_eq!(&wieder[wieder.len() - 6..], &davor);
    }
    #[test]
    fn monomonitor_erreicht_sein_ziel_in_fuenf_ms_ueber_blockgrenzen() {
        for rate in [44_100.0f32, 48_000.0, 96_000.0] {
            let n = (f64::from(rate) * 0.005).round() as usize;
            let mut mono = MonoVorschau::neu(rate);
            mono.setze(true);
            let mut vorgang = vec![0.5f32; (n - 1) * 2];
            for paar in vorgang.as_chunks_mut::<2>().0 {
                paar[1] = -0.5;
            }
            for block in vorgang.chunks_mut(14) {
                mono.verarbeite(block, 2);
            }
            assert!(vorgang[vorgang.len() - 2] > 0.0);
            let mut letzte = [0.5, -0.5];
            mono.verarbeite(&mut letzte, 2);
            assert_eq!(letzte, [0.0, 0.0]);
            mono.setze(false);
            let mut zurueck: Vec<f32> = (0..n).flat_map(|_| [0.5, -0.5]).collect();
            for block in zurueck.chunks_mut(22) {
                mono.verarbeite(block, 2);
            }
            assert_eq!(&zurueck[zurueck.len() - 2..], &[0.5, -0.5]);
        }
    }

    #[test]
    fn monowechsel_haelt_endliche_float_extremwerte_endlich() {
        let mut m = MonoVorschau::neu(48_000.0);
        for an in [true, false, true] {
            m.setze(an);
            let paare = [
                [f32::MAX, -f32::MAX],
                [-f32::MAX, f32::MAX],
                [f32::MAX, f32::MAX],
                [-f32::MAX, -f32::MAX],
            ];
            for n in 0..4_800 {
                let mut frame = paare[n % paare.len()];
                m.verarbeite(&mut frame, 2);
                assert!(frame.iter().all(|x| x.is_finite()), "Frame {n}: {frame:?}");
            }
        }
    }
}
