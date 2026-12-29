//! Lautheit nach ITU-R BS.1770 — K-Gewichtung, Gating, integriert.
//!
//! Analyse-Pfad. Läuft offline auf einem Worker-Thread, nie im Audio-Callback.
//! Gerechnet wird in `f64`, alloziert wird nur beim Anlegen des Messers.
//!
//! ## Woher jede Zahl in dieser Datei stammt
//!
//! Aus der Empfehlung selbst, Stand BS.1770-5 (11/2023) — derselbe
//! Text, aus dem schon `audio/truepeak.rs` seinen Annex 2 hat:
//! <https://www.itu.int/dms_pubrec/itu-r/rec/bs/R-REC-BS.1770-5-202311-I!!PDF-E.pdf>

use crate::audio::dsp::{StereoMessung, StereoStand};
use crate::audio::truepeak::TruePeak4x;
use crate::decode::TrackPuffer;

/// Länge eines Gating-Blocks in Sekunden — BS.1770-5, S. 6: `Tg = 400 ms`.
pub const BLOCK_S: f64 = 0.400;

/// Die Vier ist die 75-%-Überlappung (BS.1770-5, S. 6: „The overlap of
/// each gating block shall be 75 % of the gating block duration"):
/// `1 / (1 − 0,75)`. Daraus folgt der Schritt von 100 ms, und genau so ist
/// diese Datei gebaut — sie summiert Teilstücke und addiert je vier davon.
pub const TEILE_JE_BLOCK: usize = 4;

/// Wie viele Teilstücke das Kurzzeitfenster lang ist — 3 s (EBU Tech 3341).
pub const TEILE_JE_KURZZEIT: usize = 30;

/// Das absolute Gate in LUFS — BS.1770-5, Gleichung (6): `Γa = −70 LKFS`.
pub const GATE_ABSOLUT_LUFS: f64 = -70.0;

/// Der Abstand des relativen Gates in LU — BS.1770-5, Gleichung (6): „−10".
pub const GATE_RELATIV_LU: f64 = -10.0;

/// Die Konstante aus Gleichung (2). Sie hebt die K-Gewichtung bei 997 Hz auf.
pub const OFFSET_LUFS: f64 = -0.691;

/// Eckfrequenz des Kuhschwanzes in Hertz.
const S1_F0_HZ: f64 = 1681.974450955533;
/// Güte des Kuhschwanzes.
const S1_Q: f64 = 0.7071752369554196;
/// Hub des Kuhschwanzes in Dezibel.
const S1_HUB_DB: f64 = 3.999843853973347;
/// Der Exponent, mit dem der Bandfaktor aus dem Hub entsteht (`Vb = Vh^x`).
///
/// Er ist kein runder Wert und darf keiner werden. Genau dieser Exponent
/// macht aus der bilinearen Kuhschwanzformel die Zahlen der Tabelle 1; mit
/// dem „schönen" 0,5 stünde in der letzten Stelle etwas anderes, und der
/// Vergleichstest fiele.
const S1_VB_EXPONENT: f64 = 0.4996667741545416;

/// Eckfrequenz des RLB-Hochpasses in Hertz.
const S2_F0_HZ: f64 = 38.13547087602444;
/// Güte des RLB-Hochpasses.
const S2_Q: f64 = 0.5003270373238773;

/// Unter welchem Betrag ein Filterzustand als ausgeklungen gilt.
///
/// Warum es die Grenze gibt: Ein rekursives Filter fällt bei digitaler Stille nicht auf null, es
/// klingt exponentiell aus — bis in den subnormalen Zahlenbereich unter 2,2e-308, wo die Rundung den
/// Zustand festhält und jede Rechnung damit ein Vielfaches kostet.
///
/// Der Aufrufer prüft je Teilstück von 100 ms.
pub(crate) const ZUSTAND_BODEN: f64 = 1e-30;

/// Ein Biquad in der kanonischen Direktform II — zwei Zustände, sonst nichts.
#[derive(Debug, Clone, Copy)]
pub(crate) struct Biquad {
    b: [f64; 3],
    a: [f64; 2],
    z1: f64,
    z2: f64,
}

impl Biquad {
    pub(crate) const fn neu(b: [f64; 3], a: [f64; 2]) -> Self {
        Self {
            b,
            a,
            z1: 0.0,
            z2: 0.0,
        }
    }

    /// Kanonische Direktform II: erst der Rückkopplungszweig, dann der Vorwärtszweig, beide an
    /// denselben zwei Verzögerungen — das Signalflussbild 3 der Empfehlung, nicht eine dazu äquivalente
    /// Form. Die Zwischengrösse `v` ist der Ausgang des Rückkopplungszweigs.
    #[inline]
    pub(crate) fn schritt(&mut self, x: f64) -> f64 {
        let v = x - self.a[0] * self.z1 - self.a[1] * self.z2;
        let y = self.b[0] * v + self.b[1] * self.z1 + self.b[2] * self.z2;
        self.z2 = self.z1;
        self.z1 = v;
        y
    }

    /// Setzt einen ausgeklungenen Zustand auf exakt null — der Denormal-Schutz des Dauerstroms.
    ///
    /// Nur wenn beide Verzögerungen unter [`ZUSTAND_BODEN`] liegen: Ein einzelner Nulldurchgang
    /// unter einem laufenden Signal ist kein Ausklingen. [`Self::schritt`] ruft das nicht — der
    /// Offline-Messer rechnet ohne diesen Schutz.
    #[inline]
    pub(crate) fn beruhige(&mut self) {
        if self.z1.abs() < ZUSTAND_BODEN && self.z2.abs() < ZUSTAND_BODEN {
            self.z1 = 0.0;
            self.z2 = 0.0;
        }
    }

    /// Ob beide Verzögerungen exakt null sind — nur Tests.
    #[cfg(test)]
    pub(crate) fn ruht(&self) -> bool {
        self.z1 == 0.0 && self.z2 == 0.0
    }
}

/// Bilineare Kuhschwanzform: `K = tan(π f₀ / fs)`, `Vh = 10^(Hub/20)`,
/// `Vb = Vh^x`. Bei 48 kHz ergibt das Tabelle 1 der Empfehlung — der Test
/// daneben rechnet es nach.
fn shelf_koeffizienten(rate: f64) -> ([f64; 3], [f64; 2]) {
    let k = (std::f64::consts::PI * S1_F0_HZ / rate).tan();
    let vh = 10.0_f64.powf(S1_HUB_DB / 20.0);
    let vb = vh.powf(S1_VB_EXPONENT);
    let nenner = 1.0 + k / S1_Q + k * k;
    (
        [
            (vh + vb * k / S1_Q + k * k) / nenner,
            2.0 * (k * k - vh) / nenner,
            (vh - vb * k / S1_Q + k * k) / nenner,
        ],
        [
            2.0 * (k * k - 1.0) / nenner,
            (1.0 - k / S1_Q + k * k) / nenner,
        ],
    )
}

/// Der Zähler ist `[1, −2, 1]` und wird nicht normiert. So steht er in
/// Tabelle 2, und so bleibt er: Die übliche normierte Hochpassform hätte
/// dort `(1+cos ω₀)/2 / (1+α)` und wäre um 0,004 dB leiser — eine
/// Abweichung, die niemand hört und die trotzdem nicht die Empfehlung wäre.
fn hochpass_koeffizienten(rate: f64) -> ([f64; 3], [f64; 2]) {
    let k = (std::f64::consts::PI * S2_F0_HZ / rate).tan();
    let nenner = 1.0 + k / S2_Q + k * k;
    (
        [1.0, -2.0, 1.0],
        [
            2.0 * (k * k - 1.0) / nenner,
            (1.0 - k / S2_Q + k * k) / nenner,
        ],
    )
}

/// Die K-Gewichtung eines Kanals: Kuhschwanz, dann RLB-Hochpass.
#[derive(Debug, Clone, Copy)]
struct KGewichtung {
    shelf: Biquad,
    hochpass: Biquad,
}

impl KGewichtung {
    fn neu(rate: f64) -> Self {
        let (b1, a1) = shelf_koeffizienten(rate);
        let (b2, a2) = hochpass_koeffizienten(rate);
        Self {
            shelf: Biquad::neu(b1, a1),
            hochpass: Biquad::neu(b2, a2),
        }
    }

    #[inline]
    fn schritt(&mut self, x: f64) -> f64 {
        self.hochpass.schritt(self.shelf.schritt(x))
    }

    /// Der Denormal-Schutz beider Stufen ([`Biquad::beruhige`]). Nur der Dauerstrom ruft das.
    fn beruhige(&mut self) {
        self.shelf.beruhige();
        self.hochpass.beruhige();
    }
}

/// Eine Lautheitszahl ohne ihren Messbereich ist wertlos: −14 LUFS über zwanzig
/// Sekunden Intro und −14 LUFS über den ganzen Track sind zwei verschiedene
/// Aussagen.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Messbereich {
    /// Erster gemessener Frame, gezählt ab Dateianfang.
    pub von_frame: u64,
    /// Erster Frame hinter dem Bereich.
    pub bis_frame: u64,
    pub abtastrate: u32,
}

impl Messbereich {
    /// Wie lang der Bereich ist, in Sekunden. Null bei unbrauchbarer Rate.
    pub fn sekunden(&self) -> f64 {
        if self.abtastrate == 0 {
            return 0.0;
        }
        self.bis_frame.saturating_sub(self.von_frame) as f64 / f64::from(self.abtastrate)
    }
}

/// Das Ergebnis einer Lautheitsmessung.
///
/// `None` heisst „nicht messbar", nicht „still". Eine Fläche ohne einen
/// einzigen Block über dem absoluten Gate hat keine integrierte Lautheit —
/// −70 hinzuschreiben wäre eine Zahl, die die Empfehlung nicht kennt, und
/// sie liefe in jede Normalisierungsrechnung als scheinbar gültiger Wert.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Lautheit {
    /// Integriert, zweistufig gegatet — BS.1770-5, Gleichung (7).
    pub integriert_lufs: Option<f64>,
    /// Die lauteste 400-ms-Messung, ungegatet (EBU Tech 3341, „M").
    pub momentan_max_lufs: Option<f64>,
    /// Die lauteste 3-s-Messung, ungegatet (EBU Tech 3341, „S").
    pub kurzzeit_max_lufs: Option<f64>,
    /// Die Spitze der Rekonstruktion, in dBTP — aus [`TruePeak4x`].
    pub true_peak_dbtp: f64,
    /// Die Spitze der Abtastwerte, in dBFS.
    pub sample_peak_dbfs: f64,
    pub bereich: Messbereich,
    pub bloecke: usize,
    pub bloecke_gezaehlt: usize,
    /// Stereo- und Kanalidentität desselben Bereichs. `None`, wo nur gemessen wird, was
    /// zur Lautheit gehört (das Ohr).
    pub stereo: Option<StereoStand>,
}

/// Dezibel aus einem linearen Spitzenwert.
///
/// −120 für alles, was nicht positiv und endlich ist. Stille bekommt
/// damit eine endliche Anzeige statt `-inf`, und eine kaputte Datei
/// vergiftet keine Rechnung. Dieselbe Zahl und derselbe Grund wie in
/// `audio/truepeak.rs`, wo der Zwilling als `#[cfg(test)]` steht.
pub fn db_aus_linear(wert: f64) -> f64 {
    if wert.is_finite() && wert > 0.0 {
        20.0 * wert.log10()
    } else {
        -120.0
    }
}

/// Lautheit aus einer Blockleistung — Gleichung (2) für einen Summanden.
fn lufs_aus_z(z: f64) -> f64 {
    if z > 0.0 && z.is_finite() {
        OFFSET_LUFS + 10.0 * z.log10()
    } else {
        f64::NEG_INFINITY
    }
}

/// Der Messer. Frame für Frame füttern, offline am Ende
/// [`fertig_mit_abbruch`](Self::fertig_mit_abbruch).
///
/// Streaming und kein Puffer über den ganzen Bereich.
#[derive(Debug)]
pub struct Lautheitsmesser {
    rate: u32,
    /// Wie viele Frames ein Teilstück von 100 ms lang ist.
    teil_frames: usize,
    k: [KGewichtung; 2],
    true_peak: TruePeak4x,
    /// Die laufende Quadratsumme des angefangenen Teilstücks.
    teil_summe: f64,
    teil_gefuellt: usize,
    /// Die fertigen Teilstücke, jeweils als Quadratsumme beider Kanäle.
    teile: Vec<f64>,
    von_frame: u64,
    frames: u64,
}

impl Lautheitsmesser {
    /// Ein Messer für diese Rate, der bei diesem Frame zu zählen beginnt.
    ///
    /// `von_frame` verändert nichts an der Rechnung — er steht nur im
    /// Ergebnis, damit der [`Messbereich`] die Wahrheit sagt.
    pub fn neu(rate: u32, von_frame: u64) -> Self {
        let r = if rate == 0 { 48_000 } else { rate };
        let teil_frames =
            ((f64::from(r) * BLOCK_S / TEILE_JE_BLOCK as f64).round() as usize).max(1);
        Self {
            rate: r,
            teil_frames,
            k: [
                KGewichtung::neu(f64::from(r)),
                KGewichtung::neu(f64::from(r)),
            ],
            true_peak: TruePeak4x::default(),
            teil_summe: 0.0,
            teil_gefuellt: 0,
            teile: Vec::new(),
            von_frame,
            frames: 0,
        }
    }

    /// Ein Frame. Nicht endliche Werte zählen als Null — dieselbe Vorsicht
    /// wie in `samples.rs`: Eine kaputte Datei darf die Messung nicht
    /// unendlich machen.
    pub fn schritt(&mut self, links: f32, rechts: f32) {
        self.true_peak.schritt(links, rechts);
        let l = if links.is_finite() {
            f64::from(links)
        } else {
            0.0
        };
        let r = if rechts.is_finite() {
            f64::from(rechts)
        } else {
            0.0
        };
        let yl = self.k[0].schritt(l);
        let yr = self.k[1].schritt(r);
        // Gᴸ = Gᴿ = 1,0 (Tabelle 3) — die Multiplikation stünde hier und
        // ist genau deshalb nicht da: Sie wäre `* 1.0`.
        self.teil_summe += yl * yl + yr * yr;
        self.teil_gefuellt += 1;
        self.frames += 1;
        if self.teil_gefuellt == self.teil_frames {
            self.teile.push(self.teil_summe);
            self.teil_summe = 0.0;
            self.teil_gefuellt = 0;
        }
    }

    /// Die Leistung `z` des Gating-Blocks, der beim Teilstück `j` beginnt.
    fn z_block(&self, j: usize) -> f64 {
        let summe: f64 = self.teile[j..j + TEILE_JE_BLOCK].iter().sum();
        summe / (TEILE_JE_BLOCK * self.teil_frames) as f64
    }

    /// Das Ergebnis. Ein angefangener Block am Ende fällt weg —
    /// BS.1770-5, S. 6: „Incomplete gating blocks at the end of the
    /// measurement interval are not used."
    #[cfg(test)]
    pub fn fertig(&self) -> Lautheit {
        let bereich = Messbereich {
            von_frame: self.von_frame,
            bis_frame: self.von_frame + self.frames,
            abtastrate: self.rate,
        };
        let peak = self.true_peak.auslesen();
        let tp = peak.true_peak[0].max(peak.true_peak[1]);
        let sp = peak.sample_peak[0].max(peak.sample_peak[1]);
        let leer = Lautheit {
            integriert_lufs: None,
            momentan_max_lufs: None,
            kurzzeit_max_lufs: None,
            true_peak_dbtp: db_aus_linear(tp),
            sample_peak_dbfs: db_aus_linear(sp),
            bereich,
            bloecke: 0,
            bloecke_gezaehlt: 0,
            stereo: None,
        };
        if self.teile.len() < TEILE_JE_BLOCK {
            return leer;
        }
        let bloecke = self.teile.len() - TEILE_JE_BLOCK + 1;
        let z: Vec<f64> = (0..bloecke).map(|j| self.z_block(j)).collect();
        let l: Vec<f64> = z.iter().map(|z| lufs_aus_z(*z)).collect();

        // Momentan ist genau dieser 400-ms-Block, ungegatet.
        let momentan = l
            .iter()
            .copied()
            .filter(|x| x.is_finite())
            .fold(f64::NEG_INFINITY, f64::max);

        // Kurzzeit: dreissig Teilstücke, derselbe Schritt von 100 ms.
        let mut kurzzeit = f64::NEG_INFINITY;
        if self.teile.len() >= TEILE_JE_KURZZEIT {
            for j in 0..=self.teile.len() - TEILE_JE_KURZZEIT {
                let summe: f64 = self.teile[j..j + TEILE_JE_KURZZEIT].iter().sum();
                let wert = lufs_aus_z(summe / (TEILE_JE_KURZZEIT * self.teil_frames) as f64);
                if wert.is_finite() && wert > kurzzeit {
                    kurzzeit = wert;
                }
            }
        }

        let ueber_absolut: Vec<usize> =
            (0..bloecke).filter(|j| l[*j] > GATE_ABSOLUT_LUFS).collect();
        if ueber_absolut.is_empty() {
            return Lautheit {
                momentan_max_lufs: momentan.is_finite().then_some(momentan),
                kurzzeit_max_lufs: kurzzeit.is_finite().then_some(kurzzeit),
                bloecke,
                ..leer
            };
        }
        let mittel = |auswahl: &[usize]| -> f64 {
            auswahl.iter().map(|j| z[*j]).sum::<f64>() / auswahl.len() as f64
        };
        let relativ = lufs_aus_z(mittel(&ueber_absolut)) + GATE_RELATIV_LU;
        let gezaehlt: Vec<usize> = ueber_absolut
            .into_iter()
            .filter(|j| l[*j] > relativ)
            .collect();
        let integriert = (!gezaehlt.is_empty()).then(|| lufs_aus_z(mittel(&gezaehlt)));
        Lautheit {
            integriert_lufs: integriert.filter(|x| x.is_finite()),
            momentan_max_lufs: momentan.is_finite().then_some(momentan),
            kurzzeit_max_lufs: kurzzeit.is_finite().then_some(kurzzeit),
            bloecke,
            bloecke_gezaehlt: gezaehlt.len(),
            ..leer
        }
    }

    /// Der Offline-Abschluss mit Abbruchfrage; Filter und Gate rechnen wie ohne sie.
    pub(crate) fn fertig_mit_abbruch(
        &self,
        soll_abbrechen: &mut dyn FnMut() -> bool,
    ) -> Result<Lautheit, super::Abgebrochen> {
        super::pruefe_abbruch(soll_abbrechen)?;
        let bereich = Messbereich {
            von_frame: self.von_frame,
            bis_frame: self.von_frame + self.frames,
            abtastrate: self.rate,
        };
        let peak = self.true_peak.auslesen();
        let tp = peak.true_peak[0].max(peak.true_peak[1]);
        let sp = peak.sample_peak[0].max(peak.sample_peak[1]);
        let leer = Lautheit {
            integriert_lufs: None,
            momentan_max_lufs: None,
            kurzzeit_max_lufs: None,
            true_peak_dbtp: db_aus_linear(tp),
            sample_peak_dbfs: db_aus_linear(sp),
            bereich,
            bloecke: 0,
            bloecke_gezaehlt: 0,
            stereo: None,
        };
        if self.teile.len() < TEILE_JE_BLOCK {
            return Ok(leer);
        }
        let bloecke = self.teile.len() - TEILE_JE_BLOCK + 1;
        let z: Vec<f64> = (0..bloecke)
            .map(|j| {
                if j % 256 == 0 {
                    super::pruefe_abbruch(soll_abbrechen)?;
                }
                Ok(self.z_block(j))
            })
            .collect::<Result<_, super::Abgebrochen>>()?;
        let l: Vec<f64> = z
            .iter()
            .enumerate()
            .map(|(j, z)| {
                if j % 256 == 0 {
                    super::pruefe_abbruch(soll_abbrechen)?;
                }
                Ok(lufs_aus_z(*z))
            })
            .collect::<Result<_, super::Abgebrochen>>()?;

        // Momentan ist genau dieser 400-ms-Block, ungegatet.
        let momentan = l
            .iter()
            .copied()
            .filter(|x| x.is_finite())
            .fold(f64::NEG_INFINITY, f64::max);

        // Kurzzeit: dreissig Teilstücke, derselbe Schritt von 100 ms.
        let mut kurzzeit = f64::NEG_INFINITY;
        if self.teile.len() >= TEILE_JE_KURZZEIT {
            for j in 0..=self.teile.len() - TEILE_JE_KURZZEIT {
                if j % 256 == 0 {
                    super::pruefe_abbruch(soll_abbrechen)?;
                }
                let summe: f64 = self.teile[j..j + TEILE_JE_KURZZEIT].iter().sum();
                let wert = lufs_aus_z(summe / (TEILE_JE_KURZZEIT * self.teil_frames) as f64);
                if wert.is_finite() && wert > kurzzeit {
                    kurzzeit = wert;
                }
            }
        }

        super::pruefe_abbruch(soll_abbrechen)?;
        let ueber_absolut: Vec<usize> =
            (0..bloecke).filter(|j| l[*j] > GATE_ABSOLUT_LUFS).collect();
        if ueber_absolut.is_empty() {
            return Ok(Lautheit {
                momentan_max_lufs: momentan.is_finite().then_some(momentan),
                kurzzeit_max_lufs: kurzzeit.is_finite().then_some(kurzzeit),
                bloecke,
                ..leer
            });
        }
        let mittel = |auswahl: &[usize]| -> f64 {
            auswahl.iter().map(|j| z[*j]).sum::<f64>() / auswahl.len() as f64
        };
        super::pruefe_abbruch(soll_abbrechen)?;
        let relativ = lufs_aus_z(mittel(&ueber_absolut)) + GATE_RELATIV_LU;
        let gezaehlt: Vec<usize> = ueber_absolut
            .into_iter()
            .filter(|j| l[*j] > relativ)
            .collect();
        let integriert = (!gezaehlt.is_empty()).then(|| lufs_aus_z(mittel(&gezaehlt)));
        super::pruefe_abbruch(soll_abbrechen)?;
        Ok(Lautheit {
            integriert_lufs: integriert.filter(|x| x.is_finite()),
            momentan_max_lufs: momentan.is_finite().then_some(momentan),
            kurzzeit_max_lufs: kurzzeit.is_finite().then_some(kurzzeit),
            bloecke,
            bloecke_gezaehlt: gezaehlt.len(),
            ..leer
        })
    }
}

/// Die laufende Lautheit: Momentan (400 ms) und Kurzzeit (3 s), gleitend.
///
/// Dieselbe K-Gewichtung und dieselbe Gleichung (2) wie der [`Lautheitsmesser`] — aber mit festem
/// Speicher: ein Ring aus [`TEILE_JE_KURZZEIT`] Teilsummen statt einer Liste, die mit der Laufzeit wächst.
/// Der Messer daneben merkt sich jedes Teilstück (richtig für eine Datei mit Ende, falsch für einen Strom
/// ohne) und rechnet den True Peak mit, den der Status der Engine schon trägt.
#[derive(Debug, Clone)]
pub struct SlidingLoudness {
    /// Wie viele Frames ein Teilstück von 100 ms lang ist.
    part_frames: usize,
    k: [KGewichtung; 2],
    /// Die laufende K-gewichtete Quadratsumme des angefangenen Teilstücks.
    part_sum: f64,
    part_filled: usize,
    /// Die letzten fertigen Teilstücke als Ring.
    parts: [f64; TEILE_JE_KURZZEIT],
    /// Wohin das nächste fertige Teilstück geschrieben wird.
    next: usize,
    /// Wie viele Plätze des Rings gültig sind (höchstens [`TEILE_JE_KURZZEIT`]).
    filled: usize,
}

impl SlidingLoudness {
    pub fn new(rate: u32) -> Self {
        let r = if rate == 0 { 48_000 } else { rate };
        let part_frames =
            ((f64::from(r) * BLOCK_S / TEILE_JE_BLOCK as f64).round() as usize).max(1);
        Self {
            part_frames,
            k: [
                KGewichtung::neu(f64::from(r)),
                KGewichtung::neu(f64::from(r)),
            ],
            part_sum: 0.0,
            part_filled: 0,
            parts: [0.0; TEILE_JE_KURZZEIT],
            next: 0,
            filled: 0,
        }
    }

    /// Wie viele Frames ein Teilstück lang ist — der Takt, in dem der Aufrufer seine eigenen Fenster führt.
    pub fn part_frames(&self) -> usize {
        self.part_frames
    }

    /// Ein Frame.
    ///
    /// Nicht endliche Werte zählen als Null, wie im [`Lautheitsmesser`].
    pub fn step(&mut self, left: f32, right: f32) -> bool {
        let l = if left.is_finite() {
            f64::from(left)
        } else {
            0.0
        };
        let r = if right.is_finite() {
            f64::from(right)
        } else {
            0.0
        };
        let yl = self.k[0].schritt(l);
        let yr = self.k[1].schritt(r);
        self.part_sum += yl * yl + yr * yr;
        self.part_filled += 1;
        if self.part_filled < self.part_frames {
            return false;
        }
        self.parts[self.next] = self.part_sum;
        self.next = (self.next + 1) % TEILE_JE_KURZZEIT;
        self.filled = (self.filled + 1).min(TEILE_JE_KURZZEIT);
        self.part_sum = 0.0;
        self.part_filled = 0;
        for k in &mut self.k {
            k.beruhige();
        }
        true
    }

    /// Ob das Momentanfenster voll ist.
    ///
    /// Erst dann ist „keine Zahl" eine Aussage: Ein volles Fenster ohne Lautheit ist still, ein
    /// unvolles ist nur noch nicht gemessen.
    pub fn momentary_ready(&self) -> bool {
        self.filled >= TEILE_JE_BLOCK
    }

    /// Ob das zuletzt abgeschlossene Teilstück für sich unter dem absoluten Gate lag. Daran zählt das
    /// Ohr, seit wann es still ist: Das Fenster von 400 ms wird erst still, wenn der Ton fast ganz
    /// hinausgelaufen ist. `false`, solange noch keines fertig ist.
    pub fn last_part_is_silent(&self) -> bool {
        if self.filled == 0 {
            return false;
        }
        let last = (self.next + TEILE_JE_KURZZEIT - 1) % TEILE_JE_KURZZEIT;
        lufs_aus_z(self.parts[last] / self.part_frames as f64) < GATE_ABSOLUT_LUFS
    }

    /// Verwirft das Fenster — nach einer Lücke im Strom.
    ///
    /// Die Filterzustände bleiben: Sie klingen in wenigen Millisekunden ein, und ein Sprung auf null wäre
    /// selbst ein Klick im Messwert.
    pub fn clear_window(&mut self) {
        self.part_sum = 0.0;
        self.part_filled = 0;
        self.filled = 0;
        self.next = 0;
    }

    /// Die mittlere K-gewichtete Leistung über die letzten `n` Teilstücke, sofern so viele da sind.
    fn window_power(&self, n: usize) -> Option<f64> {
        if self.filled < n {
            return None;
        }
        let mut sum = 0.0;
        for back in 1..=n {
            // `next` zeigt hinter das jüngste Teilstück; rückwärts im Ring.
            let i = (self.next + TEILE_JE_KURZZEIT - back) % TEILE_JE_KURZZEIT;
            sum += self.parts[i];
        }
        Some(sum / (n * self.part_frames) as f64)
    }

    /// Die Lautheit über die letzten `n` Teilstücke. `None` vor dem vollen Fenster und unter dem
    /// absoluten Gate — der Grund steht am Kopf dieser Struktur.
    fn window_lufs(&self, n: usize) -> Option<f64> {
        let lufs = lufs_aus_z(self.window_power(n)?);
        // `>=` und nicht `is_finite`: −∞ und NaN fallen am Vergleich, und eine Zahl unter dem Gate auch.
        (lufs >= GATE_ABSOLUT_LUFS).then_some(lufs)
    }

    /// Momentan: die letzten 400 ms (EBU Tech 3341, „M").
    pub fn momentary_lufs(&self) -> Option<f64> {
        self.window_lufs(TEILE_JE_BLOCK)
    }

    /// Kurzzeit: die letzten 3 s (EBU Tech 3341, „S").
    pub fn short_term_lufs(&self) -> Option<f64> {
        self.window_lufs(TEILE_JE_KURZZEIT)
    }
}

/// Misst einen ausdrücklich genannten Bereich eines dekodierten Tracks.
///
/// Der Weg, den die Route `/schnitt-lautheit` geht. Die Schleife steht hier
/// und nicht dort, weil sie zum Messer gehört: Wer über `frame()` liest,
/// muss die Grenzen auf die Pufferlänge klemmen, und das ist eine Regel des
/// Messbereichs, keine der Route.
#[cfg(test)]
pub fn aus_track(puffer: &TrackPuffer, von_frame: u64, bis_frame: u64) -> Lautheit {
    let frames = puffer.frames() as u64;
    let bis = bis_frame.min(frames);
    let von = von_frame.min(bis);
    let mut messer = Lautheitsmesser::neu(puffer.abtastrate(), von);
    let mut stereo = StereoMessung::default();
    for i in von..bis {
        let (l, r) = puffer.frame(i as usize);
        messer.schritt(l, r);
        stereo.nimm(l, r);
    }
    Lautheit {
        stereo: Some(stereo.stand()),
        ..messer.fertig()
    }
}

pub fn aus_track_mit_abbruch(
    puffer: &TrackPuffer,
    von_frame: u64,
    bis_frame: u64,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Lautheit, super::Abgebrochen> {
    super::pruefe_abbruch(soll_abbrechen)?;
    let frames = puffer.frames() as u64;
    let bis = bis_frame.min(frames);
    let von = von_frame.min(bis);
    let mut messer = Lautheitsmesser::neu(puffer.abtastrate(), von);
    // Dieselben Frames, ein Durchgang — Lautheit und Kanalidentität gehören zu genau
    // demselben Bereich.
    let mut stereo = StereoMessung::default();
    for i in von..bis {
        if (i - von).is_multiple_of(4096) {
            super::pruefe_abbruch(soll_abbrechen)?;
        }
        let (l, r) = puffer.frame(i as usize);
        messer.schritt(l, r);
        stereo.nimm(l, r);
    }
    Ok(Lautheit {
        stereo: Some(stereo.stand()),
        ..messer.fertig_mit_abbruch(soll_abbrechen)?
    })
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::f64::consts::TAU;

    fn lautheit_bits(wert: Lautheit) -> ([Option<u64>; 3], [u64; 2], Messbereich, [usize; 2]) {
        (
            [
                wert.integriert_lufs.map(f64::to_bits),
                wert.momentan_max_lufs.map(f64::to_bits),
                wert.kurzzeit_max_lufs.map(f64::to_bits),
            ],
            [
                wert.true_peak_dbtp.to_bits(),
                wert.sample_peak_dbfs.to_bits(),
            ],
            wert.bereich,
            [wert.bloecke, wert.bloecke_gezaehlt],
        )
    }

    #[test]
    fn lautheit_cancel_im_framefluss_und_false_bitgleich() {
        let pcm = ton(-23.0, 4.0, 48_000, 1000.0, true);
        let frames = pcm.len() / 2;
        let p = TrackPuffer::fuer_test(pcm.into_boxed_slice(), 2, 48_000, frames);
        let mut checks = 0;
        assert_eq!(
            aus_track_mit_abbruch(&p, 100, frames as u64, &mut || {
                checks += 1;
                checks == 4
            }),
            Err(super::super::Abgebrochen)
        );
        assert_eq!(
            checks, 4,
            "Eingang und 8192 echte Frames vor dem inneren Abbruch"
        );
        for (von, bis) in [
            (0, frames as u64),
            (100, 80_000),
            (100, 200),
            (frames as u64 + 5, frames as u64 + 100),
        ] {
            let alt = aus_track(&p, von, bis);
            let neu = aus_track_mit_abbruch(&p, von, bis, &mut || false).unwrap();
            assert_eq!(lautheit_bits(neu), lautheit_bits(alt));
        }
        assert_eq!(
            aus_track_mit_abbruch(&p, 100, 100, &mut || true),
            Err(super::super::Abgebrochen)
        );
    }

    /// Der Bereich, über den die Lautheit gemessen wird, trägt seine Kanalidentität mit
    /// — Dual-Mono heisst Dual-Mono, ein Kanal allein heisst einseitig, und der Bereich
    /// selbst entscheidet (ab 100).
    #[test]
    fn der_bereich_traegt_seine_kanalidentitaet() {
        use crate::analyze::stereobild::{Kanalbild, kanalbild};
        for (stereo, erwartet) in [(true, Kanalbild::DualMono), (false, Kanalbild::NurLinks)] {
            let pcm = ton(-23.0, 2.0, 48_000, 997.0, stereo);
            let frames = pcm.len() / 2;
            let p = TrackPuffer::fuer_test(pcm.into_boxed_slice(), 2, 48_000, frames);
            let m = aus_track_mit_abbruch(&p, 100, frames as u64, &mut || false).unwrap();
            let s = m.stereo.expect("der Bereich ist gemessen");
            assert_eq!(s.frames as usize, frames - 100);
            assert_eq!(kanalbild(&s), erwartet);
            assert_eq!(aus_track(&p, 100, frames as u64).stereo, Some(s));
        }
    }

    #[test]
    fn lautheitsabschluss_cancel_nach_blockarbeit_und_false_bitgleich() {
        for rate in [44_100, 48_000, 96_000] {
            for pcm in [ton(-23.0, 4.0, rate, 997.0, true), stille(4.0, rate)] {
                let mut messer = Lautheitsmesser::neu(rate, 17);
                for frame in pcm.as_chunks::<2>().0 {
                    messer.schritt(frame[0], frame[1]);
                }
                let alt = messer.fertig();
                assert!(alt.bloecke > 0);
                let mut checks = 0;
                assert_eq!(
                    messer.fertig_mit_abbruch(&mut || {
                        checks += 1;
                        checks == 3
                    }),
                    Err(super::super::Abgebrochen)
                );
                assert_eq!(
                    checks, 3,
                    "Blockleistungen berechnet; LUFS-Stufe abgebrochen"
                );
                let neu = messer.fertig_mit_abbruch(&mut || false).unwrap();
                assert_eq!(lautheit_bits(neu), lautheit_bits(alt));
            }
        }
    }

    /// Tabelle 1 der Empfehlung, Ziffer für Ziffer abgeschrieben.
    const TABELLE_1_B: [f64; 3] = [1.53512485958697, -2.69169618940638, 1.19839281085285];
    const TABELLE_1_A: [f64; 2] = [-1.69065929318241, 0.73248077421585];
    /// Tabelle 2 der Empfehlung.
    const TABELLE_2_B: [f64; 3] = [1.0, -2.0, 1.0];
    const TABELLE_2_A: [f64; 2] = [-1.99004745483398, 0.99007225036621];

    /// Ein Sinus mit gegebener Spitzenamplitude in dBFS, stereo.
    ///
    /// Spitze und nicht Effektivwert — so misst EBU Tech 3341 („per-channel
    /// peak level"), und so ist die Empfehlung kalibriert („0 dB FS sine").
    fn ton(db_spitze: f64, sekunden: f64, rate: u32, hz: f64, stereo: bool) -> Vec<f32> {
        let n = (sekunden * f64::from(rate)).round() as usize;
        let a = 10.0_f64.powf(db_spitze / 20.0);
        let mut pcm = Vec::with_capacity(n * 2);
        for i in 0..n {
            let x = (a * (TAU * hz * i as f64 / f64::from(rate)).sin()) as f32;
            pcm.push(x);
            pcm.push(if stereo { x } else { 0.0 });
        }
        pcm
    }

    fn stille(sekunden: f64, rate: u32) -> Vec<f32> {
        vec![0.0; ((sekunden * f64::from(rate)).round() as usize) * 2]
    }

    /// Misst einen verschachtelten Stereopuffer — der kurze Weg für die
    /// Tests. `aus_track` liest aus einem `TrackPuffer` und deutet
    /// `von_frame` als Stelle in ihm; hier ist er nur die Zahl, die im
    /// Messbereich stehen soll (Test 8 misst genau das).
    fn miss(pcm: &[f32], rate: u32, von_frame: u64) -> Lautheit {
        let mut messer = Lautheitsmesser::neu(rate, von_frame);
        for i in 0..pcm.len() / 2 {
            messer.schritt(pcm[i * 2], pcm[i * 2 + 1]);
        }
        messer.fertig()
    }

    /// (1) Die Koeffizienten sind die der Empfehlung — und das ist der
    /// Test, der die ganze Datei trägt.
    ///
    /// Hier stehen Prototypparameter und keine abgeschriebene Tabelle (siehe
    /// Modulkopf). Ohne diesen Vergleich wäre das eine Behauptung.
    #[test]
    fn die_prototypen_ergeben_bei_48_khz_die_tabellen_der_empfehlung() {
        let (b1, a1) = shelf_koeffizienten(48_000.0);
        for i in 0..3 {
            assert!(
                (b1[i] - TABELLE_1_B[i]).abs() < 1e-12,
                "Tabelle 1, b{i}: {} gegen {}",
                b1[i],
                TABELLE_1_B[i]
            );
        }
        for i in 0..2 {
            assert!(
                (a1[i] - TABELLE_1_A[i]).abs() < 1e-12,
                "Tabelle 1, a{}: {} gegen {}",
                i + 1,
                a1[i],
                TABELLE_1_A[i]
            );
        }
        let (b2, a2) = hochpass_koeffizienten(48_000.0);
        assert_eq!(b2, TABELLE_2_B, "Tabelle 2 nennt den Zaehler exakt");
        for i in 0..2 {
            assert!(
                (a2[i] - TABELLE_2_A[i]).abs() < 1e-12,
                "Tabelle 2, a{}: {} gegen {}",
                i + 1,
                a2[i],
                TABELLE_2_A[i]
            );
        }
        // Kontrolle: Bei 44,1 kHz sind es andere Zahlen. Wer die
        // Tabelle abgeschrieben haette, faende hier dieselben.
        let (b44, _) = shelf_koeffizienten(44_100.0);
        assert!(
            (b44[0] - TABELLE_1_B[0]).abs() > 1e-6,
            "bei 44,1 kHz muss der Kuhschwanz anders gebaut sein"
        );
    }

    /// (2) Die Kalibrieraussage der Empfehlung, S. 7: 0 dBFS, 997 Hz, auf
    /// einen Kanal ergibt −3,01 LKFS.
    #[test]
    fn ein_null_dbfs_ton_auf_einem_kanal_ergibt_minus_drei_komma_null_eins() {
        for rate in [44_100, 48_000, 96_000] {
            let pcm = ton(0.0, 5.0, rate, 997.0, false);
            let m = miss(&pcm, rate, 0);
            let ist = m.integriert_lufs.expect("messbar");
            assert!(
                (ist + 3.01).abs() < 0.1,
                "{rate} Hz: {ist:.4} LUFS statt −3,01"
            );
        }
    }

    /// (3) EBU Tech 3341, Tabelle 1, Fall 1 und 2. Ein Stereoton mit
    /// Spitze −23 dBFS liest −23,0 LUFS; mit −33 liest er −33,0.
    #[test]
    fn ebu_faelle_eins_und_zwei_stereo_sinus() {
        for rate in [44_100, 48_000] {
            for soll in [-23.0, -33.0] {
                let pcm = ton(soll, 20.0, rate, 1000.0, true);
                let m = miss(&pcm, rate, 0);
                let i = m.integriert_lufs.expect("messbar");
                let mo = m.momentan_max_lufs.expect("messbar");
                let s = m.kurzzeit_max_lufs.expect("messbar");
                assert!((i - soll).abs() < 0.1, "{rate} Hz: I={i:.4} statt {soll}");
                assert!((mo - soll).abs() < 0.1, "{rate} Hz: M={mo:.4} statt {soll}");
                assert!((s - soll).abs() < 0.1, "{rate} Hz: S={s:.4} statt {soll}");
            }
        }
    }

    /// (4) EBU Tech 3341, Fälle 3, 4 und 5 — das Gating.
    ///
    /// Fall 3 prüft das relative Gate (die −36-dB-Enden fallen heraus),
    /// Fall 4 zusätzlich das absolute (die −72-dB-Enden), Fall 5 die
    /// Grenze, an der das relative Gate gerade noch nicht greift. Alle drei
    /// müssen −23,0 LUFS ergeben.
    #[test]
    fn ebu_faelle_drei_bis_fuenf_belegen_beide_gates() {
        let rate = 48_000;
        let mut drei = ton(-36.0, 10.0, rate, 1000.0, true);
        drei.extend(ton(-23.0, 60.0, rate, 1000.0, true));
        drei.extend(ton(-36.0, 10.0, rate, 1000.0, true));
        let i = miss(&drei, rate, 0).integriert_lufs.expect("messbar");
        assert!((i + 23.0).abs() < 0.1, "Fall 3: {i:.4}");

        let mut vier = ton(-72.0, 10.0, rate, 1000.0, true);
        vier.extend(drei.iter().copied());
        vier.extend(ton(-72.0, 10.0, rate, 1000.0, true));
        let i = miss(&vier, rate, 0).integriert_lufs.expect("messbar");
        assert!((i + 23.0).abs() < 0.1, "Fall 4: {i:.4}");

        let mut fuenf = ton(-26.0, 20.0, rate, 1000.0, true);
        fuenf.extend(ton(-20.0, 20.1, rate, 1000.0, true));
        fuenf.extend(ton(-26.0, 20.0, rate, 1000.0, true));
        let i = miss(&fuenf, rate, 0).integriert_lufs.expect("messbar");
        assert!((i + 23.0).abs() < 0.1, "Fall 5: {i:.4}");
    }

    /// (5) Stille hat keine Lautheit — und sagt das, statt −70 zu
    /// behaupten.
    #[test]
    fn stille_liefert_keine_integrierte_lautheit() {
        let rate = 48_000;
        let pcm = stille(5.0, rate);
        let m = miss(&pcm, rate, 0);
        assert_eq!(m.integriert_lufs, None);
        assert_eq!(m.bloecke_gezaehlt, 0);
        assert!(m.bloecke > 0, "Blöcke gab es, sie lagen nur unter dem Gate");
        assert_eq!(m.sample_peak_dbfs, -120.0);
        // Kontrolle: Derselbe Bereich mit Ton liefert sehr wohl eine Zahl.
        let laut = miss(&ton(-23.0, 5.0, rate, 1000.0, true), rate, 0);
        assert!(laut.integriert_lufs.is_some());
        assert_eq!(laut.bloecke_gezaehlt, laut.bloecke);
    }

    /// (6) Ein einzelner lauter Knall unter lauter Stille wird gegatet.
    ///
    /// Die Kontrolle zu (5): Hier gibt es Blöcke über dem absoluten Gate,
    /// und trotzdem müssen die stillen herausfallen — sonst zöge die Stille
    /// das Ergebnis nach unten.
    #[test]
    fn das_relative_gate_wirft_die_stillen_bloecke_heraus() {
        let rate = 48_000;
        let mut pcm = stille(10.0, rate);
        pcm.extend(ton(-20.0, 10.0, rate, 1000.0, true));
        pcm.extend(stille(10.0, rate));
        let m = miss(&pcm, rate, 0);
        let i = m.integriert_lufs.expect("messbar");
        assert!((i + 20.0).abs() < 0.2, "{i:.4} statt rund −20");
        assert!(
            m.bloecke_gezaehlt * 2 < m.bloecke,
            "{} von {} Bloecken gezaehlt - die Stille muss draussen sein",
            m.bloecke_gezaehlt,
            m.bloecke
        );
    }

    /// (7) Ein angefangener Block am Ende fällt weg (S. 6).
    ///
    /// 0,45 s sind vier Teilstücke und ein halbes: genau ein vollständiger
    /// Gating-Block.
    #[test]
    fn unvollstaendige_bloecke_am_ende_zaehlen_nicht() {
        let rate = 48_000;
        assert_eq!(
            miss(&ton(-20.0, 0.45, rate, 1000.0, true), rate, 0).bloecke,
            1
        );
        assert_eq!(
            miss(&ton(-20.0, 0.35, rate, 1000.0, true), rate, 0).bloecke,
            0
        );
        // Ein Block mehr je 100 ms — die Überlappung ist 75 %, nicht 0 %.
        assert_eq!(
            miss(&ton(-20.0, 0.55, rate, 1000.0, true), rate, 0).bloecke,
            2
        );
    }

    /// (8) Der Messbereich steht in der Antwort, und er stimmt.
    #[test]
    fn der_messbereich_beschreibt_genau_das_gemessene() {
        let rate = 44_100;
        let pcm = ton(-20.0, 2.0, rate, 1000.0, true);
        let m = miss(&pcm, rate, 88_200);
        assert_eq!(m.bereich.von_frame, 88_200);
        assert_eq!(m.bereich.bis_frame, 88_200 + 88_200);
        assert_eq!(m.bereich.abtastrate, rate);
        assert!((m.bereich.sekunden() - 2.0).abs() < 1e-9);
    }

    /// (9) Die True-Peak-Messung ist die des Masters und keine zweite.
    ///
    /// Ein Sinus bei fs/4 mit 45° Phase hat einen Abtastspitzenwert von
    /// −3 dBFS und eine Rekonstruktionsspitze von 0 dBTP — derselbe Fall,
    /// den `audio/truepeak.rs` prüft. Hier zählt nur, dass beide Zahlen
    /// getrennt herauskommen und die Reihenfolge stimmt.
    #[test]
    fn true_peak_liegt_ueber_dem_sample_peak_und_kommt_aus_dem_master() {
        let rate = 48_000;
        let mut pcm = Vec::new();
        for n in 0..(rate as usize) {
            let x = (TAU * n as f64 / 4.0 + std::f64::consts::FRAC_PI_4).sin() as f32;
            pcm.push(x);
            pcm.push(x);
        }
        let m = miss(&pcm, rate, 0);
        assert!(m.sample_peak_dbfs < -2.99, "{}", m.sample_peak_dbfs);
        assert!(m.true_peak_dbtp > -0.2, "{}", m.true_peak_dbtp);
        assert!(m.true_peak_dbtp > m.sample_peak_dbfs);
        // Kontrolle gegen den Master: dieselbe Reihe direkt durch
        // `TruePeak4x` muss dieselbe Zahl ergeben — sonst misst hier eine
        // zweite Rekonstruktion mit.
        let mut direkt = TruePeak4x::default();
        for i in 0..pcm.len() / 2 {
            direkt.schritt(pcm[i * 2], pcm[i * 2 + 1]);
        }
        assert_eq!(
            db_aus_linear(direkt.auslesen().true_peak[0]),
            m.true_peak_dbtp
        );
    }

    /// (10) Ein Pegelzuschlag verschiebt die Lautheit um genau so viel.
    ///
    /// Die Eigenschaft, auf der die ganze Normalisierung von
    /// `projekt/pegel.rs` ruht: `LUFS(g·x) = LUFS(x) + 20 log₁₀ g`. Steht
    /// sie nicht, ist jeder Vorschlag „Gain = Ziel − Messwert" falsch.
    #[test]
    fn ein_gain_verschiebt_die_lautheit_um_denselben_betrag() {
        let rate = 48_000;
        let mut pcm = ton(-24.0, 3.0, rate, 220.0, true);
        pcm.extend(ton(-30.0, 3.0, rate, 880.0, true));
        let vorher = miss(&pcm, rate, 0).integriert_lufs.expect("messbar");
        for db in [-6.0_f64, 3.5, 12.0] {
            let g = 10.0_f64.powf(db / 20.0) as f32;
            let laut: Vec<f32> = pcm.iter().map(|x| x * g).collect();
            let nachher = miss(&laut, rate, 0).integriert_lufs.expect("messbar");
            assert!(
                (nachher - vorher - db).abs() < 0.01,
                "{db} dB: {vorher:.4} -> {nachher:.4}"
            );
        }
    }

    /// (11) Kaputte Abtastwerte machen die Messung nicht unendlich.
    #[test]
    fn nan_und_unendlich_zaehlen_als_null() {
        let rate = 48_000;
        let mut pcm = ton(-20.0, 1.0, rate, 1000.0, true);
        pcm[100] = f32::NAN;
        pcm[101] = f32::INFINITY;
        pcm[4000] = f32::NEG_INFINITY;
        let m = miss(&pcm, rate, 0);
        assert!(m.integriert_lufs.expect("messbar").is_finite());
        assert!(m.true_peak_dbtp.is_finite());
    }

    // ── Die laufende Lautheit des Ohrs

    fn slide(pcm: &[f32], rate: u32) -> SlidingLoudness {
        let mut s = SlidingLoudness::new(rate);
        for frame in pcm.as_chunks::<2>().0 {
            s.step(frame[0], frame[1]);
        }
        s
    }

    /// (12) Die Norm, laufend gemessen: Ein Stereo-Sinus von 1 kHz mit −23 dBFS Spitze ist −23,0 LUFS
    /// (EBU Tech 3341, Fall 1) — momentan wie Kurzzeit, bei jeder Rate. Kontrolle: 6 dB leiser ist 6,0 tiefer;
    /// ein Messer, der immer −23 sagte, fiele hier.
    #[test]
    fn die_laufende_lautheit_trifft_die_norm_bei_jeder_rate() {
        for rate in [44_100u32, 48_000, 96_000] {
            let s = slide(&ton(-23.0, 4.0, rate, 1000.0, true), rate);
            let m = s.momentary_lufs().expect("momentan messbar");
            let k = s.short_term_lufs().expect("kurzzeit messbar");
            assert!((m + 23.0).abs() < 0.1, "{rate} Hz momentan: {m:.3}");
            assert!((k + 23.0).abs() < 0.1, "{rate} Hz kurzzeit: {k:.3}");

            let leiser = slide(&ton(-29.0, 4.0, rate, 1000.0, true), rate);
            let m2 = leiser.momentary_lufs().expect("momentan messbar");
            let k2 = leiser.short_term_lufs().expect("kurzzeit messbar");
            assert!(
                (m - m2 - 6.0).abs() < 0.01,
                "{rate} Hz: {m:.3} gegen {m2:.3}"
            );
            assert!(
                (k - k2 - 6.0).abs() < 0.01,
                "{rate} Hz: {k:.3} gegen {k2:.3}"
            );
        }
    }

    /// (13) Derselbe Messer wie offline. Über einen stationären Ton ist der lauteste Momentan- und
    /// Kurzzeitwert des [`Lautheitsmesser`] genau der, den das gleitende Fenster am Ende zeigt — beide
    /// summieren dieselben Teilstücke.
    #[test]
    fn die_laufende_lautheit_ist_der_offline_messer_am_fensterende() {
        let rate = 48_000;
        let pcm = ton(-18.0, 4.0, rate, 440.0, true);
        let offline = miss(&pcm, rate, 0);
        let s = slide(&pcm, rate);
        let m = s.momentary_lufs().expect("messbar");
        let k = s.short_term_lufs().expect("messbar");
        assert!((m - offline.momentan_max_lufs.expect("messbar")).abs() < 1e-6);
        assert!((k - offline.kurzzeit_max_lufs.expect("messbar")).abs() < 1e-6);

        let mut gemischt = pcm.clone();
        gemischt.extend(ton(-40.0, 1.0, rate, 440.0, true));
        let offline = miss(&gemischt, rate, 0);
        let s = slide(&gemischt, rate);
        assert!(
            offline.momentan_max_lufs.expect("messbar") - s.momentary_lufs().expect("messbar")
                > 10.0,
            "nach dem Pegelsprung zeigt das Fenster den leisen Schluss, das Maximum den lauten Anfang"
        );
    }

    /// (14) Kein Wert vor dem vollen Fenster, keiner bei Stille, keiner über eine Lücke.
    #[test]
    fn die_laufende_lautheit_sagt_none_statt_einer_erfundenen_zahl() {
        let rate = 48_000;
        let mut s = SlidingLoudness::new(rate);
        let pcm = ton(-20.0, 3.5, rate, 1000.0, true);
        let teil = s.part_frames();
        assert_eq!(teil, 4_800);
        let mut fertig = 0;
        for (n, frame) in pcm.as_chunks::<2>().0.iter().enumerate() {
            if s.step(frame[0], frame[1]) {
                fertig += 1;
                assert_eq!((n + 1) % teil, 0, "ein Teilstück endet auf seiner Grenze");
            }
            if fertig < TEILE_JE_BLOCK {
                assert!(s.momentary_lufs().is_none(), "nach {fertig} Teilstücken");
            }
            if fertig < TEILE_JE_KURZZEIT {
                assert!(s.short_term_lufs().is_none(), "nach {fertig} Teilstücken");
            }
        }
        assert_eq!(fertig, 35);
        assert!(s.momentary_lufs().is_some());
        assert!(s.short_term_lufs().is_some());

        s.clear_window();
        assert!(
            s.momentary_lufs().is_none(),
            "nach einer Lücke gilt kein altes Fenster"
        );
        assert!(s.short_term_lufs().is_none());

        let still = slide(&stille(4.0, rate), rate);
        assert!(
            still.momentary_lufs().is_none(),
            "Stille hat keine Lautheit"
        );
        assert!(still.short_term_lufs().is_none());
        // „Keine Zahl" bei vollem Fenster ist eine Aussage, bei unvollem keine.
        assert!(still.momentary_ready() && still.last_part_is_silent());
        let frisch = SlidingLoudness::new(rate);
        assert!(!frisch.momentary_ready() && !frisch.last_part_is_silent());
    }

    /// Stille als verschachtelte Nullen, Frame für Frame in einen laufenden Messer.
    fn schweige(s: &mut SlidingLoudness, teilstuecke: usize) {
        for _ in 0..teilstuecke * s.part_frames() {
            s.step(0.0, 0.0);
        }
    }

    /// (15) Nach dem Ton kommt Stille, keine Zahl.
    ///
    /// Kontrolle: Die rohe Fensterleistung ist in diesen Teilstücken nicht null. Ohne das Gate stünde
    /// dort eine Zahl; der Test zählt, wie oft, und verlangt mindestens einmal.
    #[test]
    fn nach_dem_ton_kommt_keine_zahl_aus_der_filterfahne() {
        for rate in [44_100u32, 48_000, 96_000] {
            let mut s = slide(&ton(-12.04, 4.0, rate, 1000.0, true), rate);
            let laut = s.momentary_lufs().expect("im Ton messbar");
            assert!((laut + 12.04).abs() < 0.1, "{rate} Hz: {laut:.2}");
            assert!(s.short_term_lufs().is_some());
            assert!(!s.last_part_is_silent());

            let mut still_ab = None;
            let mut fahne_ohne_gate = 0;
            let mut tiefste_fahne = 0.0f64;
            for teilstueck in 1..=60 {
                schweige(&mut s, 1);
                let roh = lufs_aus_z(s.window_power(TEILE_JE_BLOCK).expect("volles Fenster"));
                match s.momentary_lufs() {
                    Some(lufs) => {
                        assert!(
                            lufs >= GATE_ABSOLUT_LUFS,
                            "{rate} Hz: {lufs} unter dem Gate"
                        );
                        assert!(
                            still_ab.is_none(),
                            "{rate} Hz: nach der Stille kam in Teilstück {teilstueck} wieder {lufs}"
                        );
                    }
                    None => {
                        if still_ab.is_none() {
                            still_ab = Some(teilstueck);
                        }
                        if roh.is_finite() {
                            fahne_ohne_gate += 1;
                            tiefste_fahne = tiefste_fahne.min(roh);
                        }
                    }
                }
                if let Some(kurz) = s.short_term_lufs() {
                    assert!(kurz >= GATE_ABSOLUT_LUFS, "{rate} Hz Kurzzeit: {kurz}");
                }
            }
            // Vier Teilstücke Ton laufen hinaus, das fünfte Fenster trägt nur noch die Fahne.
            assert_eq!(still_ab, Some(5), "{rate} Hz");
            assert!(
                fahne_ohne_gate >= 1 && tiefste_fahne < -200.0,
                "{rate} Hz: die Kontrolle fand keine Fahne ({fahne_ohne_gate} Teilstücke, tiefste {tiefste_fahne})"
            );
            assert!(
                s.short_term_lufs().is_none(),
                "{rate} Hz: sechs Sekunden Null"
            );
            assert!(s.momentary_ready() && s.last_part_is_silent());
        }
    }

    /// Das Gate trennt: −80 dBFS Spitze hat keine Lautheit, −60 dBFS hat eine. Kontrolle zur Zeile
    /// darüber — ein Messer, der unter −70 immer `None` sagte, weil er nie etwas misst, fiele am Ton.
    #[test]
    fn unter_dem_gate_gibt_es_keine_lautheit_darueber_schon() {
        let rate = 48_000;
        let unter = slide(&ton(-80.0, 4.0, rate, 1000.0, true), rate);
        assert!(unter.momentary_lufs().is_none() && unter.short_term_lufs().is_none());
        assert!(unter.momentary_ready() && unter.last_part_is_silent());
        let ueber = slide(&ton(-60.0, 4.0, rate, 1000.0, true), rate);
        let m = ueber.momentary_lufs().expect("über dem Gate messbar");
        assert!((m + 60.0).abs() < 0.1, "{m:.2}");
        assert!(!ueber.last_part_is_silent());
    }

    /// (16) Der Denormal-Schutz. Nach einem Ton und acht Sekunden digitaler Null stehen alle
    /// Filterzustände des Dauerstroms auf exakt null.
    ///
    /// Kontrolle, und zugleich der Beleg, dass der Offline-Messer unberührt ist: Dieselben Frames
    /// durch den [`Lautheitsmesser`] lassen dessen Hochpass im subnormalen Bereich eingefroren zurück.
    #[test]
    fn der_dauerstrom_friert_nicht_subnormal_ein_und_der_offline_messer_bleibt_unberuehrt() {
        let rate = 48_000;
        let mut pcm = ton(-12.04, 4.0, rate, 1000.0, true);
        pcm.extend(stille(8.0, rate));

        let dauer = slide(&pcm, rate);
        for k in &dauer.k {
            assert!(k.shelf.ruht(), "Kuhschwanz: {:?}", k.shelf);
            assert!(k.hochpass.ruht(), "Hochpass: {:?}", k.hochpass);
        }

        let mut offline = Lautheitsmesser::neu(rate, 0);
        for frame in pcm.as_chunks::<2>().0 {
            offline.schritt(frame[0], frame[1]);
        }
        for k in &offline.k {
            let z = k.hochpass.z1;
            assert!(
                z != 0.0 && z.abs() < f64::MIN_POSITIVE,
                "der Offline-Messer trägt nicht mehr den eingefrorenen subnormalen Zustand: {z:e}"
            );
        }

        let ton_allein = ton(-12.04, 3.0, rate, 1000.0, true);
        let dauer = slide(&ton_allein, rate);
        let mut offline = Lautheitsmesser::neu(rate, 0);
        for frame in ton_allein.as_chunks::<2>().0 {
            offline.schritt(frame[0], frame[1]);
        }
        assert_eq!(offline.teile.len(), TEILE_JE_KURZZEIT);
        for (i, teil) in offline.teile.iter().enumerate() {
            assert_eq!(dauer.parts[i].to_bits(), teil.to_bits(), "Teilstück {i}");
        }
    }

    /// Die Rekurrenz der Empfehlung, hier noch einmal von Hand hingeschrieben (kanonische Direktform
    /// II, erst Kuhschwanz, dann Hochpass, ohne jeden Schutz), ergibt über Ton, lange Stille und wieder
    /// Ton dieselben Teilsummen und nach der Stille denselben Zustand — auf das Bit.
    ///
    /// Kontrolle: Ein einziger vertauschter Koeffizient in der Handrechnung trennt die beiden.
    #[test]
    fn der_offline_messer_rechnet_bit_fuer_bit_die_ungeschuetzte_rekurrenz() {
        let rate = 44_100u32;
        let teil_frames = Lautheitsmesser::neu(rate, 0).teil_frames;
        // (Teilsummen, Hochpass-Zustand z1 des linken Kanals) der Handrechnung.
        let von_hand = |pcm: &[f32], vertauscht: bool| -> (Vec<u64>, u64) {
            let (b1, a1) = shelf_koeffizienten(f64::from(rate));
            let (b2, mut a2) = hochpass_koeffizienten(f64::from(rate));
            if vertauscht {
                a2.swap(0, 1);
            }
            let mut z = [[0.0f64; 4]; 2];
            let (mut teile, mut summe, mut gefuellt) = (Vec::new(), 0.0f64, 0usize);
            for frame in pcm.as_chunks::<2>().0 {
                let mut y = [0.0f64; 2];
                for (kanal, wert) in frame.iter().enumerate() {
                    let z = &mut z[kanal];
                    let v1 = f64::from(*wert) - a1[0] * z[0] - a1[1] * z[1];
                    let y1 = b1[0] * v1 + b1[1] * z[0] + b1[2] * z[1];
                    z[1] = z[0];
                    z[0] = v1;
                    let v2 = y1 - a2[0] * z[2] - a2[1] * z[3];
                    y[kanal] = b2[0] * v2 + b2[1] * z[2] + b2[2] * z[3];
                    z[3] = z[2];
                    z[2] = v2;
                }
                summe += y[0] * y[0] + y[1] * y[1];
                gefuellt += 1;
                if gefuellt == teil_frames {
                    teile.push(summe.to_bits());
                    summe = 0.0;
                    gefuellt = 0;
                }
            }
            (teile, z[0][2].to_bits())
        };
        let messe = |pcm: &[f32]| -> (Vec<u64>, u64) {
            let mut messer = Lautheitsmesser::neu(rate, 0);
            for frame in pcm.as_chunks::<2>().0 {
                messer.schritt(frame[0], frame[1]);
            }
            (
                messer.teile.iter().map(|t| t.to_bits()).collect(),
                messer.k[0].hochpass.z1.to_bits(),
            )
        };

        // Nach Ton und acht Sekunden Null: der Zustand selbst, samt seinem subnormalen Rest.
        let mut bis_stille = ton(-18.0, 1.0, rate, 440.0, true);
        bis_stille.extend(stille(8.0, rate));
        assert_eq!(messe(&bis_stille), von_hand(&bis_stille, false));
        assert_ne!(
            messe(&bis_stille).1,
            0.0f64.to_bits(),
            "der Rest ist nicht null"
        );

        // Und weiter in den nächsten Ton, einseitig und bei anderer Frequenz.
        let mut weiter = bis_stille.clone();
        weiter.extend(ton(-30.0, 1.0, rate, 3000.0, false));
        let (teile, zustand) = messe(&weiter);
        assert_eq!(teile.len(), 100);
        assert_eq!((teile.clone(), zustand), von_hand(&weiter, false));
        assert_ne!((teile, zustand), von_hand(&weiter, true));
    }
}
