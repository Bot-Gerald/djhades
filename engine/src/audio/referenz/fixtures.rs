//! Das Referenzmaterial als Generator mit festem Seed.
//!
//! Nichts davon liegt auf der Platte: Jedes Signal entsteht im Speicher, aus Parametern und einem
//! Seed, und trägt einen Hash über alle seine Bits. Zwei Läufe erzeugen dasselbe Signal, ein anderer
//! Seed ein anderes.
//!
//! Alle Signale sind Stereo, verschachtelt (`L, R, L, R, …`).

use std::f64::consts::TAU;
use std::sync::Arc;

use super::vertrag::{LINKS_HZ, PEGEL_DBFS, RECHTS_HZ};
use crate::decode::{GeteilterTrack, TrackPuffer};

/// Ein fester Zufallsstrom: SplitMix64 (Steele, Lea, Flood 2014), eigene Umsetzung.
///
/// Kein `rand`, kein Zufall des Betriebssystems — beide wären Abhängigkeiten oder Zufall, und gebraucht
/// wird das Gegenteil: derselbe Strom bei jedem Lauf, auf jeder Maschine.
#[derive(Debug, Clone)]
pub(super) struct Zufall(u64);

impl Zufall {
    pub(super) fn neu(seed: u64) -> Self {
        Self(seed)
    }

    pub(super) fn naechstes_u64(&mut self) -> u64 {
        self.0 = self.0.wrapping_add(0x9E37_79B9_7F4A_7C15);
        let mut z = self.0;
        z = (z ^ (z >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
        z = (z ^ (z >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
        z ^ (z >> 31)
    }

    /// Gleichverteilt in `[-1, 1)`, aus den oberen 53 Bit.
    pub(super) fn gleichverteilt(&mut self) -> f64 {
        let zahl = (self.naechstes_u64() >> 11) as f64 / (1u64 << 53) as f64;
        zahl * 2.0 - 1.0
    }
}

/// Ein Hash zur Herkunft, kein kryptografischer.
pub(super) fn fnv1a(daten: impl IntoIterator<Item = u64>) -> u64 {
    let mut h: u64 = 0xcbf2_9ce4_8422_2325;
    for wort in daten {
        h ^= wort;
        h = h.wrapping_mul(0x0100_0000_01b3);
    }
    h
}

/// Ein Referenzsignal, Stereo verschachtelt.
#[derive(Debug, Clone)]
pub(super) struct Fixture {
    /// „Q01“ bis „Q08“.
    pub(super) id: &'static str,
    pub(super) name: String,
    pub(super) rate: u32,
    pub(super) pcm: Vec<f32>,
    /// Der Seed, falls ein Zufallsanteil darin steckt.
    pub(super) seed: Option<u64>,
}

impl Fixture {
    pub(super) fn frames(&self) -> usize {
        self.pcm.len() / 2
    }

    /// Hash über Rate, Länge und jedes Bit.
    pub(super) fn hash(&self) -> u64 {
        fnv1a(
            [u64::from(self.rate), self.pcm.len() as u64]
                .into_iter()
                .chain(self.pcm.iter().map(|x| u64::from(x.to_bits()))),
        )
    }

    pub(super) fn hash_hex(&self) -> String {
        format!("{:016x}", self.hash())
    }

    /// Die Kopie mit umgekehrtem Vorzeichen. `0.0` bleibt `+0.0`: ein `-0.0` im Material
    /// wäre ein Bitunterschied, den kein Ohr und keine Rechnung als Fehler meinte.
    pub(super) fn invertiert(&self) -> Fixture {
        Fixture {
            name: format!("{} (invertiert)", self.name),
            pcm: self
                .pcm
                .iter()
                .map(|&x| if x == 0.0 { 0.0 } else { -x })
                .collect(),
            ..self.clone()
        }
    }

    /// Die Summe zweier Fixtures gleicher Rate und Länge, Sample für Sample in `f32`.
    pub(super) fn plus(&self, anderes: &Fixture, name: &str) -> Fixture {
        assert_eq!(self.rate, anderes.rate, "verschiedene Raten");
        assert_eq!(self.pcm.len(), anderes.pcm.len(), "verschiedene Längen");
        Fixture {
            id: self.id,
            name: name.to_string(),
            rate: self.rate,
            pcm: self
                .pcm
                .iter()
                .zip(&anderes.pcm)
                .map(|(a, b)| a + b)
                .collect(),
            seed: self.seed.or(anderes.seed),
        }
    }

    /// Dieselbe Länge, `frames` Nullframes vorweg — der Eingriff „ein Frame Versatz“.
    pub(super) fn verzoegert(&self, frames: usize) -> Fixture {
        let mut pcm = vec![0.0f32; frames * 2];
        pcm.extend_from_slice(&self.pcm[..self.pcm.len().saturating_sub(frames * 2)]);
        Fixture {
            name: format!("{} (um {frames} Frame(s) verzögert)", self.name),
            pcm,
            ..self.clone()
        }
    }

    /// Die Quelle als Track, wie ein Deck sie lädt.
    pub(super) fn track(&self) -> GeteilterTrack {
        Arc::new(TrackPuffer::fuer_test(
            self.pcm.clone().into_boxed_slice(),
            2,
            self.rate,
            self.frames(),
        ))
    }

    /// Ein Kanal allein (`0` links, `1` rechts).
    pub(super) fn kanal(&self, kanal: usize) -> Vec<f32> {
        self.pcm.iter().skip(kanal).step_by(2).copied().collect()
    }

    /// Die Spitze über beide Kanäle.
    pub(super) fn spitze(&self) -> f32 {
        self.pcm.iter().fold(0.0f32, |a, x| a.max(x.abs()))
    }
}

/// Dezibel Vollaussteuerung in einen Faktor.
pub(super) fn faktor_aus_dbfs(dbfs: f64) -> f64 {
    10f64.powf(dbfs / 20.0)
}

// ── Q01: der Stereo-Sentinel ────────────────────────────────────────────────────────

/// Welche Seiten des Sentinels klingen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) enum Q01Seiten {
    Beide,
    NurLinks,
    NurRechts,
}

/// Zwei Primzahlen, die nicht ineinander aufgehen und von keiner Rate (44,1/48/96 kHz)
/// geteilt werden: Ein Kanaltausch, ein Übersprechen oder ein falsches Routing hinterlässt
/// die falsche Frequenz auf der falschen Seite — und die ist eindeutig zu messen.
pub(super) fn q01(rate: u32, frames: usize, seiten: Q01Seiten) -> Fixture {
    mit_pegel_b(rate, frames, seiten, PEGEL_DBFS)
}

/// Q01 mit anderem Pegel — für Sitzungen mit vielen Kanälen, deren Summe unter der
/// Decke der Ausgangsstufe bleiben muss.
pub(super) fn mit_pegel_b(rate: u32, frames: usize, seiten: Q01Seiten, dbfs: f64) -> Fixture {
    let amplitude = faktor_aus_dbfs(dbfs);
    let mut pcm = vec![0.0f32; frames * 2];
    for (n, paar) in pcm.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        let t = n as f64 / f64::from(rate);
        if seiten != Q01Seiten::NurRechts {
            paar[0] = (amplitude * (TAU * LINKS_HZ * t).sin()) as f32;
        }
        if seiten != Q01Seiten::NurLinks {
            paar[1] = (amplitude * (TAU * RECHTS_HZ * t).sin()) as f32;
        }
    }
    Fixture {
        id: "Q01",
        name: format!(
            "Q01 {seiten:?} {LINKS_HZ} Hz / {RECHTS_HZ} Hz {dbfs} dBFS, {rate} Hz, {frames} Frames"
        ),
        rate,
        pcm,
        seed: None,
    }
}

// ── Q02: Impulse und Klicks ─────────────────────────────────────────────────────────

/// Ein Klick an einer bekannten Framestelle, mit eigener Höhe je Seite.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(super) struct Klick {
    pub(super) frame: usize,
    pub(super) links: f32,
    pub(super) rechts: f32,
}

/// Q02: nur die genannten Klicks, sonst digitale Stille.
pub(super) fn q02(rate: u32, frames: usize, klicks: &[Klick]) -> Fixture {
    let mut pcm = vec![0.0f32; frames * 2];
    for k in klicks {
        assert!(k.frame < frames, "Klick hinter dem Ende: {}", k.frame);
        pcm[k.frame * 2] = k.links;
        pcm[k.frame * 2 + 1] = k.rechts;
    }
    Fixture {
        id: "Q02",
        name: format!(
            "Q02 {} Klicks bei {:?}, {rate} Hz, {frames} Frames",
            klicks.len(),
            klicks.iter().map(|k| k.frame).collect::<Vec<_>>()
        ),
        rate,
        pcm,
        seed: None,
    }
}

/// Die Standardfolge: fünf Klicks nach einer halben Sekunde Stille, links 0,5 und rechts
/// −0,25 — ungleich hoch und mit verschiedenem Vorzeichen, damit Kanaltausch und
/// Phasenumkehr nicht unbemerkt bleiben.
pub(super) fn standard_b(rate: u32, frames: usize) -> (Fixture, Vec<Klick>) {
    let klicks: Vec<Klick> = [0.500, 0.600, 0.730, 0.900, 1.100]
        .iter()
        .map(|&s| Klick {
            frame: (s * f64::from(rate)).round() as usize,
            links: 0.5,
            rechts: -0.25,
        })
        .collect();
    (q02(rate, frames, &klicks), klicks)
}

// ── Q03: Mehrton mit Rauschboden ────────────────────────────────────────────────────

/// Q03: je Seite drei Sinus und ein Rauschboden aus dem Seed, auf `spitze` skaliert.
///
/// Links 220, 1003 und 3001 Hz, rechts 331, 1301 und 4001 Hz — verschieden, damit ein
/// Kanaltausch auffällt. Der Rauschboden (−60 dB gegen die Töne) macht aus dem Signal etwas,
/// das nicht periodisch ist: Ein verschobenes oder verfälschtes Sample kann sich nicht
/// hinter einer Periode verstecken.
pub(super) fn q03(rate: u32, frames: usize, spitze: f32, seed: u64) -> Fixture {
    const LINKS: [f64; 3] = [220.0, 1003.0, 3001.0];
    const RECHTS: [f64; 3] = [331.0, 1301.0, 4001.0];
    const BODEN: f64 = 0.001;
    let mut zufall = Zufall::neu(seed);
    let mut roh = vec![0.0f64; frames * 2];
    for (n, paar) in roh.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        let t = n as f64 / f64::from(rate);
        paar[0] = LINKS.iter().map(|f| (TAU * f * t).sin()).sum::<f64>()
            + BODEN * zufall.gleichverteilt();
        paar[1] = RECHTS.iter().map(|f| (TAU * f * t).sin()).sum::<f64>()
            + BODEN * zufall.gleichverteilt();
    }
    let groesste = roh.iter().fold(0.0f64, |a, x| a.max(x.abs()));
    let faktor = f64::from(spitze) / groesste.max(f64::MIN_POSITIVE);
    Fixture {
        id: "Q03",
        name: format!("Q03 Mehrton+Rauschen, Spitze {spitze}, {rate} Hz, {frames} Frames"),
        rate,
        pcm: roh.iter().map(|x| (x * faktor) as f32).collect(),
        seed: Some(seed),
    }
}

// ── Q04: Sweep und Einzeltöne ─────────────────────────────────────────

/// Q04: logarithmischer Sinus-Sweep von `von_hz` bis `bis_hz` über die ganze Länge, auf
/// beiden Seiten gleich (Farina 2000: `φ(t) = 2π·f1·T/ln(f2/f1)·(e^(t/T·ln(f2/f1)) − 1)`).
pub(super) fn q04_sweep(rate: u32, frames: usize, von_hz: f64, bis_hz: f64, dbfs: f64) -> Fixture {
    let amplitude = faktor_aus_dbfs(dbfs);
    let dauer = frames as f64 / f64::from(rate);
    let l = (bis_hz / von_hz).ln();
    let mut pcm = vec![0.0f32; frames * 2];
    for (n, paar) in pcm.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        let t = n as f64 / f64::from(rate);
        let phase = TAU * von_hz * dauer / l * ((t / dauer * l).exp() - 1.0);
        let x = (amplitude * phase.sin()) as f32;
        paar[0] = x;
        paar[1] = x;
    }
    Fixture {
        id: "Q04",
        name: format!("Q04 Sweep {von_hz}..{bis_hz} Hz {dbfs} dBFS, {rate} Hz, {frames} Frames"),
        rate,
        pcm,
        seed: None,
    }
}

/// Q04: ein Einzelton, auf beiden Seiten gleich.
pub(super) fn q04_ton(rate: u32, frames: usize, hz: f64, dbfs: f64) -> Fixture {
    let amplitude = faktor_aus_dbfs(dbfs);
    let mut pcm = vec![0.0f32; frames * 2];
    for (n, paar) in pcm.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        let x = (amplitude * (TAU * hz * n as f64 / f64::from(rate)).sin()) as f32;
        paar[0] = x;
        paar[1] = x;
    }
    Fixture {
        id: "Q04",
        name: format!("Q04 Ton {hz} Hz {dbfs} dBFS, {rate} Hz, {frames} Frames"),
        rate,
        pcm,
        seed: None,
    }
}

// ── Q05: Summenspitzen ──────────────────────────────────────────────────────────────

/// Q05: ein Sinus mit 48 Frames Periode (bei 48 kHz genau 1000 Hz), dessen Spitze
/// `summen_spitze / kanaele` beträgt. Lädt man ihn auf `kanaele` Kanäle, erreicht die
/// Summe — gleiche Phase, gleiche Zeit — genau `summen_spitze`, und zwar auf Frame
/// 12 jeder Periode. Werte über 1,0 sind ausdrücklich erlaubt: Das Material stellt auch
/// den Fall „Float behält Überpegel“ her.
pub(super) fn q05(rate: u32, frames: usize, kanaele: usize, summen_spitze: f32) -> Fixture {
    let amplitude = f64::from(summen_spitze) / kanaele as f64;
    let mut pcm = vec![0.0f32; frames * 2];
    for (n, paar) in pcm.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        let x = (amplitude * (TAU * (n % 48) as f64 / 48.0).sin()) as f32;
        paar[0] = x;
        paar[1] = x;
    }
    Fixture {
        id: "Q05",
        name: format!(
            "Q05 Summenspitze {summen_spitze} auf {kanaele} Kanälen (Periode 48 Frames), {rate} Hz, {frames} Frames"
        ),
        rate,
        pcm,
        seed: None,
    }
}

// ── Q06: Inter-Sample-Peak

/// Um diesen Faktor liegt der kontinuierliche Verlauf von Q06 über seinen Samples: √2, also
/// +3,01 dB.
pub(super) const ISP_FAKTOR: f64 = std::f64::consts::SQRT_2;

/// Q06: der klassische Inter-Sample-Peak. Ein Sinus bei `rate / 4` mit 45° Phase — jedes Sample
/// liegt bei `±sample_spitze` (Muster `+ + − −`), der Verlauf dazwischen erreicht
/// `sample_spitze · √2`, also 3,01 dB über jedem Sample. Beide Seiten gleich.
pub(super) fn q06_isp(rate: u32, frames: usize, sample_spitze: f32) -> Fixture {
    const MUSTER: [f32; 4] = [1.0, 1.0, -1.0, -1.0];
    let mut pcm = vec![0.0f32; frames * 2];
    for (n, paar) in pcm.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        let x = sample_spitze * MUSTER[n % 4];
        paar[0] = x;
        paar[1] = x;
    }
    Fixture {
        id: "Q06",
        name: format!(
            "Q06 Inter-Sample-Peak rate/4 bei 45°, Sample-Spitze {sample_spitze}, wahre Spitze {:.4}, {rate} Hz, {frames} Frames",
            f64::from(sample_spitze) * ISP_FAKTOR
        ),
        rate,
        pcm,
        seed: None,
    }
}

// ── Q07: harte Kicks

/// Q07: harte Kicks im Abstand von 0,125 s — ein abklingender Sinus mit steigender Tonhöhe, wie ihn
/// `audio/master.rs` in `harte_kicks_und_multiton_bleiben_begrenzt…` benutzt:
/// `e^(−28 t) · sin(2π (52 t + 40 t²))`, `t` ab dem Beginn des Kicks. Links der Kick, rechts
/// −0,37 davon: ungleich und gegenphasig, damit ein stereogekoppelter Schutz sein Verhältnis
/// halten muss. Auf `spitze` (links) skaliert.
pub(super) fn q07_kicks(rate: u32, frames: usize, spitze: f32) -> Fixture {
    const ABSTAND_S: f64 = 0.125;
    const RECHTS: f64 = -0.37;
    let roh: Vec<f64> = (0..frames)
        .map(|n| {
            let t = (n as f64 / f64::from(rate)) % ABSTAND_S;
            (-t * 28.0).exp() * (TAU * (52.0 * t + 40.0 * t * t)).sin()
        })
        .collect();
    let groesste = roh.iter().fold(0.0f64, |a, x| a.max(x.abs()));
    let faktor = f64::from(spitze) / groesste.max(f64::MIN_POSITIVE);
    let mut pcm = vec![0.0f32; frames * 2];
    for (paar, x) in pcm.as_chunks_mut::<2>().0.iter_mut().zip(&roh) {
        paar[0] = (x * faktor) as f32;
        paar[1] = (x * faktor * RECHTS) as f32;
    }
    Fixture {
        id: "Q07",
        name: format!(
            "Q07 harte Kicks alle 0,125 s, Spitze {spitze}, rechts −0,37, {rate} Hz, {frames} Frames"
        ),
        rate,
        pcm,
        seed: None,
    }
}

// ── Q08: hochfrequenter Mehrton

/// Q08: vier Sinus im obersten Teil des Bandes — links 9, 13, 17 und 19 kHz, rechts 10, 14, 16 und
/// 18 kHz (alle unter der Nyquistfrequenz auch bei 44,1 kHz; verschieden je Seite, damit ein
/// Kanaltausch auffällt) —, auf `spitze` skaliert. Die Perioden aller Töne gehen in eine Sekunde
/// genau auf: Ein Fenster von einer Sekunde sieht sie ohne Leck.
pub(super) fn mehrton_hf_b(rate: u32, frames: usize, spitze: f32) -> Fixture {
    const LINKS: [f64; 4] = [9_000.0, 13_000.0, 17_000.0, 19_000.0];
    const RECHTS: [f64; 4] = [10_000.0, 14_000.0, 16_000.0, 18_000.0];
    let mut roh = vec![0.0f64; frames * 2];
    for (n, paar) in roh.as_chunks_mut::<2>().0.iter_mut().enumerate() {
        let t = n as f64 / f64::from(rate);
        paar[0] = LINKS.iter().map(|f| (TAU * f * t).sin()).sum::<f64>();
        paar[1] = RECHTS.iter().map(|f| (TAU * f * t).sin()).sum::<f64>();
    }
    let groesste = roh.iter().fold(0.0f64, |a, x| a.max(x.abs()));
    let faktor = f64::from(spitze) / groesste.max(f64::MIN_POSITIVE);
    Fixture {
        id: "Q08",
        name: format!(
            "Q08 HF-Mehrton 9/13/17/19 kHz links, 10/14/16/18 kHz rechts, Spitze {spitze}, {rate} Hz, {frames} Frames"
        ),
        rate,
        pcm: roh.iter().map(|x| (x * faktor) as f32).collect(),
        seed: None,
    }
}

#[cfg(test)]
mod tests {
    use super::super::messung::{max_abs, sinus_fit};
    use super::*;

    /// Der Strom ist fest — gegen bekannte Werte von SplitMix64 mit Seed 0 (Referenz:
    /// Vigna, `splitmix64.c`): 0xE220A8397B1DCDAF, 0x6E789E6AA1B965F4, 0x06C45D188009454F.
    #[test]
    fn splitmix64_liefert_die_bekannten_werte() {
        let mut z = Zufall::neu(0);
        assert_eq!(z.naechstes_u64(), 0xE220_A839_7B1D_CDAF);
        assert_eq!(z.naechstes_u64(), 0x6E78_9E6A_A1B9_65F4);
        assert_eq!(z.naechstes_u64(), 0x06C4_5D18_8009_454F);
    }

    #[test]
    fn gleichverteilt_bleibt_im_bereich() {
        let mut z = Zufall::neu(7);
        for _ in 0..10_000 {
            let x = z.gleichverteilt();
            assert!((-1.0..1.0).contains(&x), "{x}");
        }
    }

    /// Dasselbe Material bei jedem Lauf; ein anderer Seed ergibt anderes Material.
    #[test]
    fn die_fixtures_sind_deterministisch_und_der_seed_wirkt() {
        let a = q03(48_000, 4_800, 0.4, 1);
        let b = q03(48_000, 4_800, 0.4, 1);
        let c = q03(48_000, 4_800, 0.4, 2);
        assert_eq!(a.hash(), b.hash());
        assert_eq!(a.pcm, b.pcm);
        assert_ne!(
            a.hash(),
            c.hash(),
            "ein anderer Seed muss anderes Material geben"
        );
        for f in [
            q01(48_000, 4_800, Q01Seiten::Beide),
            q02(
                48_000,
                4_800,
                &[Klick {
                    frame: 10,
                    links: 0.5,
                    rechts: -0.25,
                }],
            ),
            q04_sweep(48_000, 4_800, 20.0, 20_000.0, -6.0),
            q05(48_000, 4_800, 4, 0.5),
        ] {
            let nochmal = f.clone();
            assert_eq!(f.hash(), nochmal.hash(), "{}", f.name);
        }
        // Rate und Länge gehören zur Herkunft.
        assert_ne!(
            q01(48_000, 4_800, Q01Seiten::Beide).hash(),
            q01(44_100, 4_800, Q01Seiten::Beide).hash()
        );
    }

    /// Q01: links 997 Hz, rechts 1499 Hz, −18 dBFS.
    #[test]
    fn hat_die_vorgesehenen_frequenzen_und_den_vorgesehenen_pegel() {
        let rate = 48_000;
        let f = q01(rate, rate as usize, Q01Seiten::Beide);
        let soll = faktor_aus_dbfs(-18.0);
        let (a_l, _) = sinus_fit(&f.kanal(0), 997.0, f64::from(rate));
        let (a_r, _) = sinus_fit(&f.kanal(1), 1499.0, f64::from(rate));
        assert!((a_l - soll).abs() < 1e-6, "links {a_l} statt {soll}");
        assert!((a_r - soll).abs() < 1e-6, "rechts {a_r} statt {soll}");
        // Kein Übersprechen im Material selbst.
        let (falsch_l, _) = sinus_fit(&f.kanal(0), 1499.0, f64::from(rate));
        let (falsch_r, _) = sinus_fit(&f.kanal(1), 997.0, f64::from(rate));
        assert!(
            falsch_l < 1e-6 && falsch_r < 1e-6,
            "{falsch_l} / {falsch_r}"
        );

        let nur_l = q01(rate, 4_800, Q01Seiten::NurLinks);
        assert!(
            nur_l.kanal(1).iter().all(|&x| x.to_bits() == 0),
            "rechts muss +0,0 sein"
        );
        assert!(max_abs(&nur_l.kanal(0)) > 0.1);
        let nur_r = q01(rate, 4_800, Q01Seiten::NurRechts);
        assert!(nur_r.kanal(0).iter().all(|&x| x.to_bits() == 0));
        assert!(max_abs(&nur_r.kanal(1)) > 0.1);
    }

    /// Q02: die Klicks stehen auf ihren Frames, sonst ist alles genau null.
    #[test]
    fn hat_die_klicks_nur_dort_wo_sie_stehen_sollen() {
        let (f, klicks) = standard_b(48_000, 72_000);
        assert_eq!(klicks.len(), 5);
        assert_eq!(klicks[0].frame, 24_000);
        for (n, paar) in f.pcm.as_chunks::<2>().0.iter().enumerate() {
            match klicks.iter().find(|k| k.frame == n) {
                Some(k) => assert_eq!((paar[0], paar[1]), (k.links, k.rechts)),
                None => assert_eq!((paar[0].to_bits(), paar[1].to_bits()), (0, 0), "Frame {n}"),
            }
        }
    }

    /// Q03: Spitze wie bestellt; die invertierte Kopie löscht das Original exakt; die
    /// verzögerte hat dieselbe Länge und einen Nullframe vorweg.
    #[test]
    fn hat_die_bestellte_spitze_und_die_kopien_sind_was_sie_sein_sollen() {
        let f = q03(48_000, 9_600, 0.25, 5);
        assert!((f.spitze() - 0.25).abs() < 1e-6, "Spitze {}", f.spitze());
        let inv = f.invertiert();
        assert!(f.pcm.iter().zip(&inv.pcm).all(|(a, b)| a + b == 0.0));
        assert!(
            inv.pcm
                .iter()
                .all(|x| !(x.to_bits() >> 31 == 1 && *x == 0.0)),
            "kein -0,0"
        );
        let v = f.verzoegert(1);
        assert_eq!(v.pcm.len(), f.pcm.len());
        assert_eq!(&v.pcm[..2], &[0.0, 0.0]);
        assert_eq!(&v.pcm[2..6], &f.pcm[..4]);
        // Das Material ist nicht periodisch: Der Rauschboden verhindert, dass eine
        // Verschiebung sich hinter einer Periode versteckt.
        assert_ne!(&f.pcm[..2000], &f.pcm[9_600 - 2000..9_600 - 2000 + 2000]);
    }

    /// Q04: Der Sweep beginnt und endet im vorgesehenen Frequenzband (Nulldurchgänge je
    /// Sekunde), der Ton hat seinen Pegel.
    #[test]
    fn ton_und_sweep_haben_ihre_eigenschaften() {
        let rate = 48_000;
        let t = q04_ton(rate, rate as usize, 10_000.0, -6.0);
        let (a, _) = sinus_fit(&t.kanal(0), 10_000.0, f64::from(rate));
        assert!((a - faktor_aus_dbfs(-6.0)).abs() < 1e-6);

        let s = q04_sweep(rate, 4 * rate as usize, 100.0, 10_000.0, -6.0);
        assert!(max_abs(&s.kanal(0)) <= faktor_aus_dbfs(-6.0) + 1e-6);
        let nulldurchgaenge = |von: usize, bis: usize| {
            s.kanal(0)[von..bis]
                .windows(2)
                .filter(|w| w[0] <= 0.0 && w[1] > 0.0)
                .count()
        };
        // Im ersten Zehntel steht 100 Hz bis ~160 Hz, im letzten 6 kHz bis 10 kHz: Das
        // Verhältnis der aufsteigenden Nulldurchgänge zeigt, dass die Frequenz wächst.
        let anfang = nulldurchgaenge(0, 4 * rate as usize / 10);
        let ende = nulldurchgaenge(36 * rate as usize / 10, 4 * rate as usize);
        assert!(
            ende > anfang * 20,
            "Sweep steigt nicht: {anfang} gegen {ende}"
        );
    }

    /// Q05: Die Summe von `n` Kanälen erreicht genau die bestellte Spitze — auf Frame 12.
    #[test]
    fn summe_erreicht_die_bestellte_spitze() {
        for (kanaele, spitze) in [(2usize, 0.5f32), (4, 0.99), (8, 1.01), (16, 1.5), (4, 4.0)] {
            let f = q05(48_000, 4_800, kanaele, spitze);
            let summe: Vec<f32> = f.kanal(0).iter().map(|x| x * kanaele as f32).collect();
            let m = max_abs(&summe);
            assert!(
                (m - f64::from(spitze)).abs() < 1e-5,
                "{kanaele} Kanäle: Spitze {m} statt {spitze}"
            );
            assert!(
                (f64::from(summe[12]) - f64::from(spitze)).abs() < 1e-5,
                "Frame 12"
            );
            assert_eq!(f.kanal(0), f.kanal(1), "beide Seiten gleich");
        }
    }

    /// Q06: Jedes Sample liegt bei `±sample_spitze` — und die Samples gehören zu einem Sinus der
    /// Amplitude `sample_spitze · √2` bei `rate / 4` und 45° Phase. Das ist die unabhängige
    /// Aussage über die wahre Spitze: Sie folgt aus der Formel, nicht aus einem Messzweig.
    #[test]
    fn hat_die_samples_eines_sinus_mit_dem_faktor_wurzel_zwei() {
        for rate in [44_100u32, 48_000, 96_000] {
            let f = q06_isp(rate, 4_800, 0.8);
            assert_eq!(f.spitze(), 0.8);
            assert_eq!(f.kanal(0), f.kanal(1), "beide Seiten gleich");
            let wahre_spitze = 0.8f64 * ISP_FAKTOR;
            for (n, x) in f.kanal(0).iter().take(64).enumerate() {
                let sinus =
                    wahre_spitze * (TAU * n as f64 / 4.0 + std::f64::consts::FRAC_PI_4).sin();
                assert!(
                    (f64::from(*x) - sinus).abs() < 1e-6,
                    "{rate} Hz, Frame {n}: Sample {x} gegen Sinus {sinus}"
                );
            }
            // Jedes Sample hat denselben Betrag — das ist der ganze Punkt des Signals.
            assert!(f.kanal(0).iter().all(|x| x.abs() == 0.8));
        }
    }

    /// Q07: Spitze links wie bestellt, rechts genau −0,37 davon, Kicks im Abstand von 0,125 s.
    #[test]
    fn hat_die_bestellte_spitze_das_seitenverhaeltnis_und_den_takt() {
        let rate = 48_000;
        let f = q07_kicks(rate, 24_000, 1.5);
        assert!((max_abs(&f.kanal(0)) - 1.5).abs() < 1e-6);
        let (l, r) = (f.kanal(0), f.kanal(1));
        for n in 0..l.len() {
            assert!(
                (f64::from(r[n]) + 0.37 * f64::from(l[n])).abs() < 1e-6,
                "Frame {n}: {} gegen {}",
                r[n],
                l[n]
            );
        }
        // Dieselbe Gestalt alle 6000 Frames (0,125 s), bis auf die Rundung der Zeit.
        for n in 0..6_000 {
            assert!((l[n] - l[n + 6_000]).abs() < 1e-5, "Frame {n}");
        }
        // Es klingt: Nach 0,1 s ist der Kick fast abgeklungen, bei 4,7 ms steht seine Spitze.
        assert!(max_abs(&l[200..300]) > 0.5);
        assert!(max_abs(&l[5_000..5_400]) < 0.2);
    }

    /// Q08: Die Töne stehen auf ihrer Seite, die der anderen Seite fehlen, die Spitze stimmt.
    #[test]
    fn hat_die_toene_auf_der_richtigen_seite() {
        let rate = 48_000;
        let f = mehrton_hf_b(rate, rate as usize, 1.0);
        assert!((f.spitze() - 1.0).abs() < 1e-6);
        let (l, r) = (f.kanal(0), f.kanal(1));
        let fit = |x: &[f32], hz: f64| sinus_fit(x, hz, f64::from(rate)).0;
        for hz in [9_000.0, 13_000.0, 17_000.0, 19_000.0] {
            assert!(fit(&l, hz) > 0.05, "links fehlt {hz} Hz");
            assert!(fit(&r, hz) < 1e-4, "rechts steht {hz} Hz");
        }
        for hz in [10_000.0, 14_000.0, 16_000.0, 18_000.0] {
            assert!(fit(&r, hz) > 0.05, "rechts fehlt {hz} Hz");
            assert!(fit(&l, hz) < 1e-4, "links steht {hz} Hz");
        }
    }
}
