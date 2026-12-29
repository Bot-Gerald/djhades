//! Eine Bank je Skalenstufe für den gedehnten Pfad des Wandlerkerns.
//!
//! [`Bank::werte_sampler`] und [`BankTabelle::waehle`] laufen im Audio-Callback. Alles, was allokiert, entsteht
//! beim Aufbau ([`Bank::neu`], [`bank_tabelle`] — im Steuerpfad, beim Bau des ersten Decks); der Callback liest
//! nur ([`bank_tabelle_falls_gebaut`] baut nie).
//!
//! ## Wozu
//!
//! Der gedehnte Pfad des Kerns ([`Kern::koeffizienten`]) rechnet je Ausgabeframe und Deck `2 · hd` Koeffizienten
//! neu: ein Tabellenabruf mit Interpolation je Tap, gestreut über rund 500 KB — das ist kein Vektorcode.
//!
//! Eine Bank rechnet die Koeffizienten vorab: `P + 1` Zeilen zu je `2 · hd` Werten, Zeile `k` gilt bei dem
//! Bruchteil `k / P` und ist auf die Summe 1 normiert — dieselbe Rechnung wie [`Kern::koeffizienten`], an `P + 1`
//! Rasterpunkten ausgewertet.

use std::sync::OnceLock;

#[cfg(test)]
use super::wandler::skalarprodukt;
use super::wandler::{Kern, Stufe, bruchteil_sauber, kern_fuer};

/// Stufen je Oktave der Leiter.
pub const STUFEN_JE_OKTAVE: u32 = 16;
/// Die kleinste Skala der Tabelle: vier zu eins, wie `DECK_SKALA_MIN` des Decks (192 kHz auf 48 kHz).
pub const BANK_SKALA_MIN: f64 = 0.25;
/// Wie weit eine Stufe unter der gewünschten Skala liegen darf, wenn das Deck ein reiner Ratenwandler ist
/// (Tempo 1,0 oder Key-Lock): 1 % — mehr senkt den Rand des Nutzbands über 0,1 dB.
pub const TOLERANZ_RATE: f64 = 0.01;
/// … und beim Varispeed (Tempo ≠ 1, kein Key-Lock): 5 %. Dort gilt kein Pegelvertrag am Rand des Nutzbands (die
/// Frequenzen wandern mit dem Tempo), nur die 20-kHz-Regel, und die ist bei jeder Stufe nach unten erfüllt.
/// Größer als der Schritt der Leiter (4,4 %), damit es immer eine Stufe gibt.
pub const TOLERANZ_VARISPEED: f64 = 0.05;
/// Die Raten, deren Verhältnisse als exakte Stufen in der Tabelle stehen.
const STANDARD_RATEN: [u32; 6] = [44_100, 48_000, 88_200, 96_000, 176_400, 192_000];
/// Die Gleichheit zweier Skalen (Leiter gegen Verhältnis).
const GLEICH: f64 = 1e-9;

/// Wie viele Phasen (Zeilen) eine Bank der Skala `skala` bekommt: 256 über 0,6, darunter 128.
pub const fn phasen_fuer(skala: f64) -> usize {
    if skala > 0.6 { 256 } else { 128 }
}

/// Die Koeffizienten des um `1 / skala` gedehnten Kerns für `P + 1` Bruchteile.
pub struct Bank {
    skala: f64,
    /// Die halbe Fensterbreite `⌈60 / skala⌉`, auf ein Vielfaches von 4 aufgerundet (siehe
    /// [`Kern::halb_gedehnt`]).
    hd: usize,
    /// `2 · hd` — ein Vielfaches von 8.
    breite: usize,
    phasen: usize,
    /// `(phasen + 1)` Zeilen zu je `breite` Koeffizienten, jede auf die Summe 1 normiert.
    zeilen: Box<[f32]>,
    sampler_mono: SamplerMonoKern,
    sampler_mono_paar: Option<SamplerMonoPaarKern>,
    sampler_stereo: SamplerStereoKern,
}

/// Von Hand: Die Zeilen tragen Zehntausende Werte, und ein Deck mit einer Bank schriebe sie bei jedem `{:?}` aus.
impl std::fmt::Debug for Bank {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Bank")
            .field("skala", &self.skala)
            .field("breite", &self.breite)
            .field("phasen", &self.phasen)
            .finish_non_exhaustive()
    }
}

impl Bank {
    /// Baut die Bank für `skala` (geklemmt auf `[BANK_SKALA_MIN, 1]`). Allokiert und rechnet — im
    /// Steuerpfad, nie im Callback.
    pub fn neu(kern: &Kern, skala: f64) -> Self {
        let skala = if skala > 0.0 {
            skala.clamp(BANK_SKALA_MIN, 1.0)
        } else {
            1.0
        };
        let phasen = phasen_fuer(skala);
        let hd = kern.halb_gedehnt(skala);
        let breite = 2 * hd;
        let mut zeilen = vec![0.0f32; (phasen + 1) * breite];
        let mut koeffizienten = vec![0.0f32; breite];
        for (k, zeile) in zeilen.chunks_exact_mut(breite).enumerate() {
            let summe = kern.koeffizienten(k as f64 / phasen as f64, skala, &mut koeffizienten);
            let kehrwert = if summe.abs() > 1e-12 {
                1.0 / summe
            } else {
                0.0
            };
            for (z, c) in zeile.iter_mut().zip(&koeffizienten) {
                *z = c * kehrwert;
            }
        }
        Self {
            skala,
            hd,
            breite,
            phasen,
            zeilen: zeilen.into_boxed_slice(),
            sampler_mono: SamplerMonoPfad::sse2().kern,
            sampler_mono_paar: None,
            sampler_stereo: stereo_kern_bereitstellen(),
        }
    }

    /// Producer: gleiche Koeffizienten, vorab geprüfter unveränderlicher Mono-Kernel.
    pub fn neu_sampler(kern: &Kern, skala: f64, pfad: SamplerMonoPfad) -> Self {
        let mut bank = Self::neu(kern, skala);
        bank.sampler_mono = pfad.fuer_breite(bank.breite);
        bank.sampler_mono_paar = pfad.paar_fuer_breite(bank.breite);
        bank
    }

    /// Sampler: interpoliert denselben Satz und summiert L/R gemeinsam, ohne Scratchdurchgang.
    #[inline]
    pub fn werte_sampler(&self, links: &[f32], rechts: &[f32], frac: f64) -> (f32, f32) {
        let w = self.breite;
        if links.len() < w || rechts.len() < w {
            return (0.0, 0.0);
        }
        let p = bruchteil_sauber(frac) * self.phasen as f64;
        let i = (p as usize).min(self.phasen - 1);
        let eta = (p - i as f64) as f32;
        let (Some(a), Some(b)) = (
            self.zeilen.get(i * w..(i + 1) * w),
            self.zeilen.get((i + 1) * w..(i + 2) * w),
        ) else {
            return (0.0, 0.0);
        };
        // SAFETY: Der Producer hat den Kernel nach CPU/OS-Faehigkeit gebunden.
        // Alle vier Slices tragen mindestens w Werte; w ist durch8 teilbar.
        unsafe { (self.sampler_stereo)(a, b, links, rechts, eta) }
    }

    /// Referenz fuer alle Zielarchitekturen, gleiche acht Teilsummen und Operationsreihenfolge.
    #[cfg(test)]
    pub fn werte_sampler_scalar(&self, links: &[f32], rechts: &[f32], frac: f64) -> (f32, f32) {
        let w = self.breite;
        if links.len() < w || rechts.len() < w {
            return (0.0, 0.0);
        }
        let p = bruchteil_sauber(frac) * self.phasen as f64;
        let i = (p as usize).min(self.phasen - 1);
        let eta = (p - i as f64) as f32;
        let (Some(a), Some(b)) = (
            self.zeilen.get(i * w..(i + 1) * w),
            self.zeilen.get((i + 1) * w..(i + 2) * w),
        ) else {
            return (0.0, 0.0);
        };
        stereo_scalar(a, b, links, rechts, eta)
    }

    /// Mono fuer den tatsächlichen Clipcallback: L/R vor der einen Faltung zusammenführen.
    /// Kein weiteres PCM, keine temporäre Koeffizientenzeile. Unity umgeht die Bank im Leser.
    #[inline]
    #[cfg(test)]
    pub fn wert_sampler_mono(&self, links: &[f32], rechts: &[f32], frac: f64) -> f32 {
        let w = self.breite;
        if links.len() < w || rechts.len() < w {
            return 0.0;
        }
        let p = bruchteil_sauber(frac) * self.phasen as f64;
        let i = (p as usize).min(self.phasen - 1);
        let eta = (p - i as f64) as f32;
        let (Some(a), Some(b)) = (
            self.zeilen.get(i * w..(i + 1) * w),
            self.zeilen.get((i + 1) * w..(i + 2) * w),
        ) else {
            return 0.0;
        };
        #[cfg(target_arch = "x86_64")]
        {
            unsafe { mono_sse(a, b, links, rechts, eta) }
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            mono_scalar(a, b, links, rechts, eta)
        }
    }
    #[cfg(test)]
    pub fn wert_sampler_mono_scalar(&self, links: &[f32], rechts: &[f32], frac: f64) -> f32 {
        let w = self.breite;
        if links.len() < w || rechts.len() < w {
            return 0.0;
        }
        let p = bruchteil_sauber(frac) * self.phasen as f64;
        let i = (p as usize).min(self.phasen - 1);
        let eta = (p - i as f64) as f32;
        let (Some(a), Some(b)) = (
            self.zeilen.get(i * w..(i + 1) * w),
            self.zeilen.get((i + 1) * w..(i + 2) * w),
        ) else {
            return 0.0;
        };
        mono_scalar(a, b, links, rechts, eta)
    }

    /// Ein bereits im Producer gemischter Mono-LOD-Kanal, gemeinsame eine Faltung.
    #[inline]
    pub fn wert_sampler_mono_vorbereitet(&self, mono: &[f32], frac: f64) -> f32 {
        let w = self.breite;
        if mono.len() < w {
            return 0.0;
        }
        let p = bruchteil_sauber(frac) * self.phasen as f64;
        let i = (p as usize).min(self.phasen - 1);
        let eta = (p - i as f64) as f32;
        let (Some(a), Some(b)) = (
            self.zeilen.get(i * w..(i + 1) * w),
            self.zeilen.get((i + 1) * w..(i + 2) * w),
        ) else {
            return 0.0;
        };
        // SAFETY: Producer selected a supported kernel; all three w-slices checked above.
        unsafe { (self.sampler_mono)(a, b, mono, eta) }
    }
    /// Zwei kurzlebige geliehene Fenster; der Besitzer bleibt der gehaltene Track.
    #[inline]
    pub(crate) fn sampler_mono_fenster<'a>(
        &'a self,
        mono: &'a [f32],
        frac: f64,
    ) -> Option<SamplerMonoFenster<'a>> {
        let w = self.breite;
        if mono.len() < w {
            return None;
        }
        let p = bruchteil_sauber(frac) * self.phasen as f64;
        let i = (p as usize).min(self.phasen - 1);
        let eta = (p - i as f64) as f32;
        let (Some(a), Some(b)) = (
            self.zeilen.get(i * w..(i + 1) * w),
            self.zeilen.get((i + 1) * w..(i + 2) * w),
        ) else {
            return None;
        };
        Some(SamplerMonoFenster {
            a,
            b,
            mono: &mono[..w],
            eta,
            einzeln: self.sampler_mono,
            paar: self.sampler_mono_paar,
        })
    }
    #[cfg(test)]
    pub fn wert_sampler_mono_vorbereitet_scalar(&self, mono: &[f32], frac: f64) -> f32 {
        let w = self.breite;
        if mono.len() < w {
            return 0.0;
        }
        let p = bruchteil_sauber(frac) * self.phasen as f64;
        let i = (p as usize).min(self.phasen - 1);
        let eta = (p - i as f64) as f32;
        let (Some(a), Some(b)) = (
            self.zeilen.get(i * w..(i + 1) * w),
            self.zeilen.get((i + 1) * w..(i + 2) * w),
        ) else {
            return 0.0;
        };
        mono_vorbereitet_scalar(a, b, mono, eta)
    }
    /// Die Skala, für die diese Bank gerechnet ist — nur für Tests und Messläufe (der Betrieb liest das Feld in
    /// [`BankTabelle::waehle`] selbst; ein Getter ohne Aufrufer wäre toter Code).
    #[cfg(test)]
    pub fn skala(&self) -> f64 {
        self.skala
    }

    /// Die halbe Fensterbreite: so weit liest der Lesekopf um eine Stelle nach beiden Seiten.
    pub fn hd(&self) -> usize {
        self.hd
    }

    /// Tatsächliche unveränderliche Tabellenbytes; nur Producer-/Haushaltsbilanz.
    pub fn coefficient_bytes(&self) -> usize {
        self.zeilen.len() * size_of::<f32>()
    }

    /// Die Zahl der Taps (`2 · hd`).
    pub fn breite(&self) -> usize {
        self.breite
    }

    /// Die Zahl der Phasen (Zeilen ohne die Schlusszeile) — nur für Tests und Messläufe.
    #[cfg(test)]
    pub fn phasen(&self) -> usize {
        self.phasen
    }

    /// Der Speicher der Zeilen in Bytes — nur für Tests und Messläufe.
    #[cfg(test)]
    pub fn bytes(&self) -> usize {
        self.zeilen.len() * size_of::<f32>()
    }

    /// Der Wert beider Kanäle an dem Bruchteil `frac` (`[0, 1)`; ein NaN gilt als 0, alles andere wird
    /// geklemmt): Die Koeffizienten der beiden Nachbarzeilen werden in `scratch` (mindestens `breite` Werte)
    /// gemischt, danach je Kanal ein Skalarprodukt. `links` und `rechts` sind genau die `breite` Frames ab
    /// `ganz − hd + 1`.
    ///
    /// Die Mischung `a + η · (b − a)` und das Skalarprodukt rechnen in fester Reihenfolge (acht Teilsummen): das
    /// Ergebnis hängt nicht davon ab, wie ein Aufrufer seine Blöcke zuschneidet.
    #[cfg(test)]
    #[inline]
    pub fn werte(
        &self,
        links: &[f32],
        rechts: &[f32],
        frac: f64,
        scratch: &mut [f32],
    ) -> (f32, f32) {
        let w = self.breite;
        let p = bruchteil_sauber(frac) * self.phasen as f64;
        let i = (p as usize).min(self.phasen - 1);
        let eta = (p - i as f64) as f32;
        let (Some(a), Some(b), Some(c)) = (
            self.zeilen.get(i * w..(i + 1) * w),
            self.zeilen.get((i + 1) * w..(i + 2) * w),
            scratch.get_mut(..w),
        ) else {
            // Unerreichbar im Betrieb: `i` ist auf `phasen − 1` geklemmt, die Tabelle hat `phasen + 1` Zeilen,
            // und der Kratzpuffer des Lesekopfs ist so breit wie sein Ring.
            return zeile_fehlt();
        };
        for ((c, &a), &b) in c.iter_mut().zip(a).zip(b) {
            *c = a + eta * (b - a);
        }
        (skalarprodukt(c, links), skalarprodukt(c, rechts))
    }
}

/// Alle Banken einer Stufe, nach Skala absteigend geordnet.
#[derive(Debug)]
pub struct BankTabelle {
    banken: Box<[Bank]>,
}

impl BankTabelle {
    /// Baut die Leiter und die exakten Verhältnisse. Allokiert und rechnet (36 Banken).
    fn bauen(kern: &Kern) -> Self {
        let mut skalen: Vec<f64> = (1..=2 * STUFEN_JE_OKTAVE)
            .map(|k| 2f64.powf(-f64::from(k) / f64::from(STUFEN_JE_OKTAVE)))
            .collect();
        for geraet in STANDARD_RATEN {
            for quelle in STANDARD_RATEN {
                let verhaeltnis = f64::from(geraet) / f64::from(quelle);
                if (BANK_SKALA_MIN..1.0).contains(&verhaeltnis)
                    && !skalen.iter().any(|s| (s - verhaeltnis).abs() < GLEICH)
                {
                    skalen.push(verhaeltnis);
                }
            }
        }
        skalen.sort_by(|a, b| b.total_cmp(a));
        Self {
            banken: skalen.into_iter().map(|s| Bank::neu(kern, s)).collect(),
        }
    }

    /// Die Banken, absteigend nach Skala — nur für Tests und Messläufe.
    #[cfg(test)]
    pub fn banken(&self) -> &[Bank] {
        &self.banken
    }

    /// Der Speicher aller Zeilen in Bytes — nur für Tests und Messläufe.
    #[cfg(test)]
    pub fn bytes(&self) -> usize {
        self.banken.iter().map(Bank::bytes).sum()
    }

    /// Die Bank für die gewünschte Skala: die größte Stufe, die nicht darüber liegt, und nur, wenn sie
    /// höchstens `toleranz` (Bruchteil der Skala) darunter liegt. `None` heißt: keine Bank — das Deck rechnet
    /// über den Gather-Pfad (Skala ab 1 und Unsinn ebenso). Skalen unter [`BANK_SKALA_MIN`] gelten als
    /// [`BANK_SKALA_MIN`], so klemmt auch der Lesekopf.
    pub fn waehle(&self, skala: f64, toleranz: f64) -> Option<&Bank> {
        if skala.is_nan() || skala <= 0.0 || skala >= 1.0 {
            return None;
        }
        let skala = skala.max(BANK_SKALA_MIN);
        // Der erste Eintrag, der nicht über `skala` liegt (die Tabelle ist absteigend geordnet).
        let i = self.banken.partition_point(|b| b.skala > skala + GLEICH);
        let bank = self.banken.get(i)?;
        (bank.skala >= skala * (1.0 - toleranz)).then_some(bank)
    }
}

static TABELLE: OnceLock<BankTabelle> = OnceLock::new();

/// Kalt und nie eingesetzt.
///
/// Der Zähler steht nur im Test-Build.
#[cfg(test)]
#[cold]
#[inline(never)]
fn zeile_fehlt() -> (f32, f32) {
    // `Relaxed` genügt: Der Zähler veröffentlicht keinen anderen Speicher, niemand schließt aus seinem Wert auf
    // einen weiteren Zustand, und die Probe liest nur die Differenz zweier Stände.
    #[cfg(test)]
    ZEILE_FEHLT.fetch_add(1, std::sync::atomic::Ordering::Relaxed);
    (0.0, 0.0)
}

#[cfg(test)]
static ZEILE_FEHLT: std::sync::atomic::AtomicU64 = std::sync::atomic::AtomicU64::new(0);

/// Der Stand von [`ZEILE_FEHLT`] — für Tests und Messläufe.
#[cfg(test)]
pub(crate) fn zeile_fehlt_zaehler() -> u64 {
    ZEILE_FEHLT.load(std::sync::atomic::Ordering::Relaxed)
}

#[cfg(test)]
thread_local! {
    /// Im Test-Build: schaltet die Tabelle für die Decks dieses Threads ab. Andere Tests, die
    /// nebenher laufen, merken davon nichts.
    static TABELLE_AUS: std::cell::Cell<bool> = const { std::cell::Cell::new(false) };
}

/// Stellt den Schalter [`TABELLE_AUS`] dieses Threads (nur im Test-Build).
#[cfg(test)]
pub(crate) fn bank_tabelle_ausschalten(aus: bool) {
    TABELLE_AUS.with(|z| z.set(aus));
}

/// Die Tabelle der Echtzeitstufe, einmal je Prozess gebaut und nie freigegeben. Der erste Aufruf allokiert und
/// rechnet einige Millisekunden — im Steuerpfad (`Deck::neu`), nie im Callback; dort gilt
/// [`bank_tabelle_falls_gebaut`].
pub fn bank_tabelle() -> &'static BankTabelle {
    TABELLE.get_or_init(|| BankTabelle::bauen(&kern_fuer(Stufe::Echtzeit)))
}

/// Die Tabelle, falls sie schon gebaut ist — baut nie. Der Weg des Callbacks.
pub fn bank_tabelle_falls_gebaut() -> Option<&'static BankTabelle> {
    #[cfg(test)]
    if TABELLE_AUS.with(std::cell::Cell::get) {
        return None;
    }
    TABELLE.get()
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::haufenzaehler;
    use std::sync::Arc;

    fn kern() -> Arc<Kern> {
        kern_fuer(Stufe::Echtzeit)
    }

    /// Rauschen mit festem Seed (SplitMix64), ohne Abhängigkeit.
    fn rauschen(n: usize, seed: u64) -> Vec<f32> {
        let mut z = seed;
        (0..n)
            .map(|_| {
                z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
                let mut x = z;
                x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
                x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
                x ^= x >> 31;
                ((x >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0) as f32 * 0.5
            })
            .collect()
    }

    /// Der Gather-Pfad mit exakter Skala: die Referenz der Bank.
    fn gather(kern: &Kern, fenster: &[f32], frac: f64, skala: f64) -> f32 {
        let mut koeff = vec![0.0f32; 2 * kern.halb_gedehnt(skala)];
        let summe = kern.koeffizienten(frac, skala, &mut koeff);
        skalarprodukt(&koeff, fenster) / summe
    }

    /// Jede Zeile hat die Gleichspannungsverstärkung 1 — bei jeder Phase, wie der Gather-Pfad.
    #[test]
    fn jede_zeile_hat_die_summe_eins() {
        for skala in [0.9576, 0.6, 0.5, 0.25] {
            let b = Bank::neu(&kern(), skala);
            for (k, zeile) in b.zeilen.chunks_exact(b.breite).enumerate() {
                let summe: f64 = zeile.iter().map(|&x| f64::from(x)).sum();
                assert!(
                    (summe - 1.0).abs() < 3e-6,
                    "Skala {skala}, Zeile {k}: Summe {summe}"
                );
            }
        }
    }

    /// Die Bank trifft den Gather-Pfad bis auf den Fehler der linearen Zeileninterpolation: an jeder Stufe
    /// der Tabelle, mit Rauschen als Eingang (volle Bandbreite, der schlechteste Fall), größter Betragsfehler
    /// gegen den Effektivwert des Signals.
    #[test]
    fn die_bank_trifft_den_gather_pfad_an_jeder_stufe() {
        let tabelle = bank_tabelle();
        let eingang = rauschen(4_000, 7);
        let rms = (eingang.iter().map(|&x| f64::from(x).powi(2)).sum::<f64>()
            / eingang.len() as f64)
            .sqrt();
        let mut zufall = rauschen(400, 11).into_iter();
        let mut schlechteste = f64::NEG_INFINITY;
        for b in tabelle.banken() {
            let mut scratch = vec![0.0f32; b.breite()];
            let mut groesster = 0.0f64;
            for _ in 0..60 {
                let frac = f64::from(zufall.next().unwrap_or(0.0) + 0.5).clamp(0.0, 0.999_999);
                let start = 1_000usize;
                let fenster = &eingang[start..start + b.breite()];
                let soll = f64::from(gather(&kern(), fenster, frac, b.skala()));
                let (ist, _) = b.werte(fenster, fenster, frac, &mut scratch);
                groesster = groesster.max((f64::from(ist) - soll).abs());
            }
            let db = 20.0 * (groesster / rms).log10();
            schlechteste = schlechteste.max(db);
            assert!(
                db < -90.0,
                "Skala {:.4} (P = {}): Abweichung {db:.1} dB gegen den Gather-Pfad",
                b.skala(),
                b.phasen()
            );
        }
        eprintln!("schlechteste Abweichung der Bank gegen den Gather-Pfad: {schlechteste:.1} dB");
    }

    /// Die Tabelle ist absteigend geordnet, ohne Duplikate, und trägt die Leiter und die Verhältnisse der
    /// Standardraten.
    #[test]
    fn die_tabelle_ist_geordnet_ohne_duplikate_und_traegt_die_raten() {
        let tabelle = bank_tabelle();
        let skalen: Vec<f64> = tabelle.banken().iter().map(Bank::skala).collect();
        assert!(
            skalen.windows(2).all(|p| p[0] > p[1] + GLEICH),
            "geordnet und ohne Duplikate"
        );
        assert!(skalen.iter().all(|&s| (BANK_SKALA_MIN..1.0).contains(&s)));
        let enthaelt = |s: f64| skalen.iter().any(|x| (x - s).abs() < GLEICH);
        // Die Leiter: Anfang, Mitte, Ende — und die Oktaven genau.
        assert!(enthaelt(2f64.powf(-1.0 / 16.0)));
        assert!(enthaelt(0.5));
        assert!(enthaelt(0.25));
        // Die Verhältnisse der Standardraten, die nicht auf der Leiter liegen: 48 → 44,1, 96 → 44,1,
        // 88,2 → 48 und 176,4 → 48 kHz.
        for (geraet, quelle) in [
            (44_100.0, 48_000.0),
            (44_100.0, 96_000.0),
            (48_000.0, 88_200.0),
            (48_000.0, 176_400.0),
        ] {
            assert!(enthaelt(geraet / quelle), "{quelle} → {geraet}");
        }
        assert_eq!(
            skalen.len(),
            32 + 4,
            "32 Stufen der Leiter und vier exakte Verhältnisse"
        );
        assert!(
            tabelle.bytes() < 12 * 1024 * 1024,
            "{} KiB",
            tabelle.bytes() / 1024
        );
        eprintln!(
            "Bank-Tabelle: {} Banken, {} KiB (Phasen {} bis {})",
            skalen.len(),
            tabelle.bytes() / 1024,
            tabelle.banken().iter().map(Bank::phasen).min().unwrap_or(0),
            tabelle.banken().iter().map(Bank::phasen).max().unwrap_or(0)
        );
    }

    /// `waehle`: die größte Stufe unter der Skala, nur innerhalb der Toleranz; ab 1 und bei Unsinn keine.
    #[test]
    fn waehle_folgt_der_leiter_und_der_toleranz() {
        let t = bank_tabelle();
        // Ab Skala 1: Zeilenpfad oder Durchreichen, keine Bank. Unsinn auch nicht.
        for s in [
            1.0,
            1.5,
            f64::INFINITY,
            f64::NAN,
            0.0,
            -0.5,
            f64::NEG_INFINITY,
        ] {
            assert!(t.waehle(s, TOLERANZ_VARISPEED).is_none(), "Skala {s}");
        }
        // Auf einer Stufe: genau sie, auch bei Toleranz null.
        for s in [0.5, 0.25, 2f64.powf(-3.0 / 16.0), 0.918_75] {
            let b = t
                .waehle(s, 0.0)
                .unwrap_or_else(|| panic!("Skala {s}: keine Bank"));
            assert!(
                (b.skala() - s).abs() < GLEICH,
                "Skala {s} gab {}",
                b.skala()
            );
        }
        // Zwischen zwei Stufen: die untere, wenn die Toleranz reicht — nie die obere.
        let s = 0.95; // Leiter: 0,9576 darüber, 0,9170 darunter (−3,5 %)
        assert!(
            t.waehle(s, TOLERANZ_RATE).is_none(),
            "1 % reichen für −3,5 % nicht"
        );
        let b = t.waehle(s, TOLERANZ_VARISPEED).expect("5 % reichen");
        assert!(b.skala() <= s && b.skala() > 0.91, "{}", b.skala());
        // Unter dem Minimum: die kleinste Stufe (so klemmt auch der Lesekopf).
        assert!((t.waehle(0.2, 0.0).expect("0,25").skala() - 0.25).abs() < GLEICH);
        // Über viele Skalen: nie über der gewünschten, nie weiter darunter als die Toleranz — und mit 5 %
        // gibt es für jede Skala der Leiter-Spanne eine Bank.
        let mut s = 0.99;
        while s > 0.26 {
            let b = t
                .waehle(s, TOLERANZ_VARISPEED)
                .unwrap_or_else(|| panic!("Skala {s}: keine Bank"));
            assert!(
                b.skala() <= s + GLEICH && b.skala() >= s * (1.0 - TOLERANZ_VARISPEED),
                "{s}"
            );
            s *= 0.987;
        }
    }

    /// Panikfrei: ein NaN-Bruchteil, ein Bruchteil außerhalb von [0, 1], zu kurze Fenster, ein zu kurzer
    /// Scratch — alles gibt einen Wert, im letzten Fall Stille.
    #[test]
    fn werte_ist_panikfrei_und_klemmt_den_bruchteil() {
        let b = Bank::neu(&kern(), 0.5);
        let f = rauschen(b.breite(), 3);
        let mut scratch = vec![0.0f32; b.breite()];
        let eins = b.werte(&f, &f, 1.0, &mut scratch);
        let null = b.werte(&f, &f, 0.0, &mut scratch);
        assert_ne!(
            eins.0.to_bits(),
            null.0.to_bits(),
            "Kontrolle: Null und Eins sind verschieden"
        );
        for (frac, soll) in [
            (f64::NAN, null),
            (-1e30, null),
            (f64::NEG_INFINITY, null),
            (7.0, eins),
            (f64::INFINITY, eins),
        ] {
            let ist = b.werte(&f, &f, frac, &mut scratch);
            assert_eq!(ist.0.to_bits(), soll.0.to_bits(), "Bruchteil {frac}");
        }
        // Die Stille ist gezählt. Der Zähler ist prozessweit, und kein anderer Test kürzt seinen
        // Kratzpuffer — gelesen wird darum die Differenz, und sie muss mindestens eins sein; die
        // beiden Aufrufe darunter (zu kurze Fenster, leere Fenster) rechnen mit vollem Kratzpuffer
        // und lassen ihn stehen.
        let vorher = zeile_fehlt_zaehler();
        assert_eq!(
            b.werte(&f, &f, 0.3, &mut [0.0; 3]),
            (0.0, 0.0),
            "zu kurzer Scratch"
        );
        assert!(
            zeile_fehlt_zaehler() > vorher,
            "ein zu kurzer Kratzpuffer gibt Stille, und die Stille wird gezählt"
        );
        let vorher = zeile_fehlt_zaehler();
        let _ = b.werte(&f[..5], &f[..5], 0.3, &mut scratch);
        let _ = b.werte(&[], &[], 0.3, &mut scratch);
        assert_eq!(
            zeile_fehlt_zaehler(),
            vorher,
            "Kontrolle: Die geordneten Aufrufe zählen nichts"
        );
    }

    /// Eine Bank ist keine Näherung ihrer Zeilen, sondern ihre Zeilen: An den Rasterpunkten ist der Wert
    /// genau das Skalarprodukt mit der Zeile (die Mischung mit `η = 0` ändert nichts).
    #[test]
    fn an_den_rasterpunkten_ist_der_wert_das_skalarprodukt_mit_der_zeile() {
        let b = Bank::neu(&kern(), 0.4);
        let f = rauschen(b.breite(), 9);
        let mut scratch = vec![0.0f32; b.breite()];
        for k in [0usize, 1, 17, 64, 100] {
            let frac = k as f64 / b.phasen() as f64;
            let zeile = &b.zeilen[k * b.breite..(k + 1) * b.breite];
            let (l, r) = b.werte(&f, &f, frac, &mut scratch);
            assert_eq!(l.to_bits(), skalarprodukt(zeile, &f).to_bits(), "Zeile {k}");
            assert_eq!(l.to_bits(), r.to_bits());
        }
    }

    /// Keine Allokation im Lauf: `werte` und `waehle` holen nichts vom Haufen und geben nichts zurück.
    /// Kontrolle: Der Bau einer Bank allokiert, der Zähler sieht es.
    #[test]
    fn werte_und_waehle_allokieren_nicht() {
        let tabelle = bank_tabelle();
        let b = tabelle.waehle(0.5, TOLERANZ_RATE).expect("Bank");
        let f = rauschen(b.breite(), 5);
        let mut scratch = vec![0.0f32; b.breite()];
        haufenzaehler::nullen();
        let mut summe = 0.0f32;
        for k in 0..2_000 {
            let frac = f64::from(k % 997) / 997.0;
            let (l, r) = b.werte(&f, &f, frac, &mut scratch);
            summe += l + r;
            let skala = 0.3 + f64::from(k % 61) / 100.0;
            if let Some(w) = tabelle.waehle(skala, TOLERANZ_VARISPEED) {
                summe += w.skala() as f32;
            }
        }
        std::hint::black_box(summe);
        assert_eq!(
            (haufenzaehler::rufe(), haufenzaehler::freigegeben()),
            (0, 0),
            "die Bank hat im Lauf den Haufen berührt"
        );
        haufenzaehler::nullen();
        let _ = Bank::neu(&kern(), 0.5);
        assert!(
            haufenzaehler::rufe() > 0,
            "das Messgerät sieht den Bau nicht"
        );
    }
    fn sampler_referenz_bruchteile(phasen: usize) -> [f64; 10] {
        let p = phasen as f64;
        [
            0.0,
            1.0 / p,
            17.0 / p,
            17.5 / p,
            0.537,
            1.0 - f64::EPSILON,
            1.0,
            f64::NAN,
            f64::NEG_INFINITY,
            f64::INFINITY,
        ]
    }

    /// Gleiche echte Bankzeilen/Fenster: Produkt, direktes SSE und unter CPU/OS-Guard AVX
    /// falten beide Kanaele bitgleich zu Scalar und vorhandenem Scratchpfad.
    #[test]
    fn sampler_stereo_trifft_scalar_und_scratch_bei_gleichen_phasen() {
        for (skala, breite) in [(1.0, 120), (0.9, 136), (0.5, 240), (0.25, 480)] {
            let bank = Bank::neu_sampler(&kern(), skala, SamplerMonoPfad::sse2());
            assert_eq!(bank.breite(), breite);
            let links = rauschen(breite + 1, 731);
            let rechts = rauschen(breite + 3, 947);
            // Unterschiedliche, nicht auf SIMD-Lanebreite ausgerichtete Starts.
            let l = &links[1..];
            let r = &rechts[3..];
            let mut scratch = vec![0.0; breite];
            #[cfg(target_arch = "x86_64")]
            let mut bank_sse = Bank::neu_sampler(&kern(), skala, SamplerMonoPfad::sse2());
            #[cfg(target_arch = "x86_64")]
            {
                bank_sse.sampler_stereo = stereo_sse;
            }
            #[cfg(target_arch = "x86_64")]
            let bank_avx = if std::is_x86_feature_detected!("avx") {
                let mut avx = Bank::neu_sampler(&kern(), skala, SamplerMonoPfad::sse2());
                avx.sampler_stereo = stereo_avx;
                Some(avx)
            } else {
                eprintln!("AVX nicht unterstuetzt: kein Stereo-AVX-Ausfuehrungsnachweis.");
                None
            };
            for frac in sampler_referenz_bruchteile(bank.phasen()) {
                let ist = bank.werte_sampler(l, r, frac);
                let scalar = bank.werte_sampler_scalar(l, r, frac);
                let original = bank.werte(l, r, frac, &mut scratch);
                assert_eq!(
                    (ist.0.to_bits(), ist.1.to_bits()),
                    (scalar.0.to_bits(), scalar.1.to_bits()),
                    "Stereo/Scalar: Breite {breite}, Bruchteil {frac}"
                );
                assert_eq!(
                    (ist.0.to_bits(), ist.1.to_bits()),
                    (original.0.to_bits(), original.1.to_bits()),
                    "Stereo/Scratch: Breite {breite}, Bruchteil {frac}"
                );
                #[cfg(target_arch = "x86_64")]
                for (name, pfad) in [("SSE", Some(&bank_sse)), ("AVX", bank_avx.as_ref())] {
                    let Some(pfad) = pfad else { continue };
                    let direkt = pfad.werte_sampler(l, r, frac);
                    let bits = (direkt.0.to_bits(), direkt.1.to_bits());
                    assert_eq!(
                        bits,
                        (scalar.0.to_bits(), scalar.1.to_bits()),
                        "Stereo/{name}/Scalar: Breite {breite}, Bruchteil {frac}"
                    );
                    assert_eq!(
                        bits,
                        (original.0.to_bits(), original.1.to_bits()),
                        "Stereo/{name}/Scratch: Breite {breite}, Bruchteil {frac}"
                    );
                    assert_eq!(
                        bits,
                        (ist.0.to_bits(), ist.1.to_bits()),
                        "Stereo/{name}/Produkt: Breite {breite}, Bruchteil {frac}"
                    );
                }
            }
            // Das Orakel muss echte Kanal- und Phasenunterschiede sehen.
            let null = bank.werte_sampler_scalar(l, r, 0.0);
            let zwischen = bank.werte_sampler_scalar(l, r, 0.537);
            assert_ne!(null.0.to_bits(), null.1.to_bits());
            assert_ne!(null.0.to_bits(), zwischen.0.to_bits());
            for (l, r) in [(&l[..breite - 1], r), (l, &r[..breite - 1])] {
                assert_eq!(bank.werte_sampler(l, r, 0.537), (0.0, 0.0));
                assert_eq!(bank.werte_sampler_scalar(l, r, 0.537), (0.0, 0.0));
                #[cfg(target_arch = "x86_64")]
                for (name, pfad) in [("SSE", Some(&bank_sse)), ("AVX", bank_avx.as_ref())] {
                    let Some(pfad) = pfad else { continue };
                    assert_eq!(
                        pfad.werte_sampler(l, r, 0.537),
                        (0.0, 0.0),
                        "Stereo/{name}/zu kurzes Fenster: Breite {breite}"
                    );
                }
            }
        }
    }

    /// Per-Tap-Mono und tatsächlich vorbereitete Mono-Fenster haben getrennte
    /// Scalarorakel: keine Gleichsetzung ihrer unterschiedlichen Rundungsreihenfolge.
    #[test]
    fn sampler_mono_sse_trifft_seine_scalarreferenzen_und_rasterwerte() {
        for (skala, breite) in [(1.0, 120), (0.9, 136), (0.5, 240), (0.25, 480)] {
            let bank = Bank::neu_sampler(&kern(), skala, SamplerMonoPfad::sse2());
            assert_eq!(bank.breite(), breite);
            let l = rauschen(breite, 1051);
            let r = rauschen(breite, 1259);
            // Exakte Producerreihenfolge aus SampleStufe::aus_track, kein f64-Mix.
            let mono: Vec<f32> = l.iter().zip(&r).map(|(&l, &r)| (l + r) * 0.5).collect();
            for frac in sampler_referenz_bruchteile(bank.phasen()) {
                assert_eq!(
                    bank.wert_sampler_mono(&l, &r, frac).to_bits(),
                    bank.wert_sampler_mono_scalar(&l, &r, frac).to_bits(),
                    "Per-Tap-Mono: Breite {breite}, Bruchteil {frac}"
                );
                assert_eq!(
                    bank.wert_sampler_mono_vorbereitet(&mono, frac).to_bits(),
                    bank.wert_sampler_mono_vorbereitet_scalar(&mono, frac)
                        .to_bits(),
                    "Vorbereitetes Mono: Breite {breite}, Bruchteil {frac}"
                );
            }
            // Unabhängiges vorhandenes Skalarprodukt auf den echten Rasterzeilen.
            for k in [0usize, 1, 17] {
                let frac = k as f64 / bank.phasen() as f64;
                let zeile = &bank.zeilen[k * breite..(k + 1) * breite];
                let soll = skalarprodukt(zeile, &mono);
                assert_eq!(
                    bank.wert_sampler_mono_vorbereitet(&mono, frac).to_bits(),
                    soll.to_bits()
                );
                assert_eq!(
                    bank.wert_sampler_mono_vorbereitet_scalar(&mono, frac)
                        .to_bits(),
                    soll.to_bits()
                );
            }
            let gegenphase: Vec<f32> = l.iter().map(|&x| -x).collect();
            let stille: Vec<f32> = l
                .iter()
                .zip(&gegenphase)
                .map(|(&l, &r)| (l + r) * 0.5)
                .collect();
            assert!(stille.iter().all(|&x| x == 0.0));
            for frac in [0.0, 0.537, 1.0] {
                assert_eq!(bank.wert_sampler_mono(&l, &gegenphase, frac), 0.0);
                assert_eq!(bank.wert_sampler_mono_scalar(&l, &gegenphase, frac), 0.0);
                assert_eq!(bank.wert_sampler_mono_vorbereitet(&stille, frac), 0.0);
                assert_eq!(
                    bank.wert_sampler_mono_vorbereitet_scalar(&stille, frac),
                    0.0
                );
            }
            assert_ne!(
                bank.wert_sampler_mono_vorbereitet_scalar(&mono, 0.0)
                    .to_bits(),
                bank.wert_sampler_mono_vorbereitet_scalar(&mono, 0.537)
                    .to_bits()
            );
            assert_eq!(bank.wert_sampler_mono(&l[..breite - 1], &r, 0.537), 0.0);
            assert_eq!(
                bank.wert_sampler_mono_scalar(&l, &r[..breite - 1], 0.537),
                0.0
            );
            assert_eq!(
                bank.wert_sampler_mono_vorbereitet(&mono[..breite - 1], 0.537),
                0.0
            );
            assert_eq!(
                bank.wert_sampler_mono_vorbereitet_scalar(&mono[..breite - 1], 0.537),
                0.0
            );
        }
    }

    /// Alle 16 festen AVX-Dispatchbreiten und zwei echte dynamische Rückfälle,
    /// immer dieselben Bankzeilen/Phasen und dieselbe Scalar-/SSE-Reihenfolge.
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn sampler_mono_avx_dispatch_trifft_scalar_und_sse_fuer_alle_breiten() {
        if !std::is_x86_feature_detected!("avx") {
            eprintln!("AVX nicht unterstützt: kein AVX-Ausführungsnachweis aus diesem Test.");
            return;
        }
        // Private Featurebindung ausschließlich nach der echten CPU-/OS-Prüfung.
        let avx = SamplerMonoPfad::aus_faehigkeit(true);
        assert!(avx.avx);
        for breite in (120usize..=240).step_by(8).chain([248, 480]) {
            // Zwei Taps Abstand zur Rundungsgrenze; keine empfindliche ceil-Grenze.
            let skala = if breite == 120 {
                1.0
            } else {
                120.0 / (breite - 2) as f64
            };
            let bank_avx = Bank::neu_sampler(&kern(), skala, avx);
            let bank_sse = Bank::neu_sampler(&kern(), skala, SamplerMonoPfad::sse2());
            assert_eq!(bank_avx.breite(), breite);
            assert_eq!(bank_sse.breite(), breite);
            assert_eq!(bank_avx.phasen(), bank_sse.phasen());
            assert_eq!(bank_avx.zeilen, bank_sse.zeilen);
            let pcm = rauschen(breite + 1, 1447 + breite as u64);
            let mono = &pcm[1..];
            for frac in sampler_referenz_bruchteile(bank_avx.phasen()) {
                let scalar = bank_avx.wert_sampler_mono_vorbereitet_scalar(mono, frac);
                assert_eq!(
                    bank_avx.wert_sampler_mono_vorbereitet(mono, frac).to_bits(),
                    scalar.to_bits(),
                    "AVX/Scalar: Breite {breite}, Bruchteil {frac}"
                );
                assert_eq!(
                    bank_sse.wert_sampler_mono_vorbereitet(mono, frac).to_bits(),
                    scalar.to_bits(),
                    "SSE/Scalar: Breite {breite}, Bruchteil {frac}"
                );
            }
            // Ein fehlender letzter 8er-Block muss auch ohne Rauschprefix auffallen.
            let mut ende = vec![0.0; breite];
            ende[breite - 8..].copy_from_slice(&[
                0.5, -0.25, 0.125, -0.0625, 0.375, -0.1875, 0.09375, -0.03125,
            ]);
            let frac = 17.0 / bank_avx.phasen() as f64;
            let soll = bank_avx.wert_sampler_mono_vorbereitet_scalar(&ende, frac);
            assert_ne!(
                soll, 0.0,
                "Letzter 8er-Block muss einen echten Beitrag tragen: {breite}"
            );
            assert_eq!(
                bank_avx
                    .wert_sampler_mono_vorbereitet(&ende, frac)
                    .to_bits(),
                soll.to_bits()
            );
            assert_eq!(
                bank_sse
                    .wert_sampler_mono_vorbereitet(&ende, frac)
                    .to_bits(),
                soll.to_bits()
            );
            assert_eq!(
                bank_avx.wert_sampler_mono_vorbereitet(&mono[..breite - 1], frac),
                0.0
            );
        }
    }
}

/// Unveraenderliche Stereo-Kernelwahl; nur beim Bankbau im Producer.
type SamplerStereoKern = unsafe fn(&[f32], &[f32], &[f32], &[f32], f32) -> (f32, f32);

fn stereo_kern_bereitstellen() -> SamplerStereoKern {
    #[cfg(target_arch = "x86_64")]
    {
        if std::is_x86_feature_detected!("avx") {
            stereo_avx
        } else {
            stereo_sse
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        stereo_scalar_aufruf
    }
}

#[cfg(not(target_arch = "x86_64"))]
unsafe fn stereo_scalar_aufruf(a: &[f32], b: &[f32], l: &[f32], r: &[f32], eta: f32) -> (f32, f32) {
    stereo_scalar(a, b, l, r, eta)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx")]
unsafe fn stereo_avx(a: &[f32], b: &[f32], l: &[f32], r: &[f32], eta: f32) -> (f32, f32) {
    use std::arch::x86_64::{
        _mm_add_ps, _mm_storeu_ps, _mm256_add_ps, _mm256_castps256_ps128, _mm256_extractf128_ps,
        _mm256_loadu_ps, _mm256_mul_ps, _mm256_set1_ps, _mm256_setzero_ps, _mm256_sub_ps,
    };
    // SAFETY: privater Producerdispatch nach CPU/OS-AVX-Pruefung; kein AVX2/FMA.
    // Bank prueft volle w-Slices, w ist durch8 teilbar; loadu bleibt in j..j+8.
    // Je Kanal dieselben acht f32-Teilsummen und dieselbe Reduktion wie stereo_sse.
    unsafe {
        let eta = _mm256_set1_ps(eta);
        let mut ll = _mm256_setzero_ps();
        let mut rr = ll;
        let mut j = 0;
        while j < a.len() {
            let aa = _mm256_loadu_ps(a.as_ptr().add(j));
            let bb = _mm256_loadu_ps(b.as_ptr().add(j));
            let c = _mm256_add_ps(aa, _mm256_mul_ps(eta, _mm256_sub_ps(bb, aa)));
            ll = _mm256_add_ps(ll, _mm256_mul_ps(c, _mm256_loadu_ps(l.as_ptr().add(j))));
            rr = _mm256_add_ps(rr, _mm256_mul_ps(c, _mm256_loadu_ps(r.as_ptr().add(j))));
            j += 8;
        }
        let mut la = [0.0f32; 4];
        let mut ra = [0.0f32; 4];
        _mm_storeu_ps(
            la.as_mut_ptr(),
            _mm_add_ps(_mm256_castps256_ps128(ll), _mm256_extractf128_ps::<1>(ll)),
        );
        _mm_storeu_ps(
            ra.as_mut_ptr(),
            _mm_add_ps(_mm256_castps256_ps128(rr), _mm256_extractf128_ps::<1>(rr)),
        );
        (
            (la[0] + la[1]) + (la[2] + la[3]),
            (ra[0] + ra[1]) + (ra[2] + ra[3]),
        )
    }
}

#[cfg(any(test, not(target_arch = "x86_64")))]
fn stereo_scalar(a: &[f32], b: &[f32], l: &[f32], r: &[f32], eta: f32) -> (f32, f32) {
    let mut al = [0.0f32; 8];
    let mut ar = [0.0f32; 8];
    for (((a, b), l), r) in a
        .as_chunks::<8>()
        .0
        .iter()
        .zip(b.as_chunks::<8>().0)
        .zip(l.as_chunks::<8>().0)
        .zip(r.as_chunks::<8>().0)
    {
        for n in 0..8 {
            let c = a[n] + eta * (b[n] - a[n]);
            al[n] += c * l[n];
            ar[n] += c * r[n];
        }
    }
    let sum = |x: [f32; 8]| ((x[0] + x[4]) + (x[1] + x[5])) + ((x[2] + x[6]) + (x[3] + x[7]));
    (sum(al), sum(ar))
}

#[cfg(target_arch = "x86_64")]
#[inline]
unsafe fn stereo_sse(a: &[f32], b: &[f32], l: &[f32], r: &[f32], eta: f32) -> (f32, f32) {
    use std::arch::x86_64::{
        _mm_add_ps, _mm_loadu_ps, _mm_mul_ps, _mm_set1_ps, _mm_setzero_ps, _mm_storeu_ps,
        _mm_sub_ps,
    };
    // SAFETY: Aufrufer garantiert gleich grosse Bankzeilen, lange Kanalfenster und8er-Breite.
    // Unausgerichtete Loads/Stores sind fuer alle Box-/Slicepositionen gueltig.
    unsafe {
        let eta = _mm_set1_ps(eta);
        let mut l0 = _mm_setzero_ps();
        let mut l1 = l0;
        let mut r0 = l0;
        let mut r1 = l0;
        let mut j = 0;
        while j < a.len() {
            let a0 = _mm_loadu_ps(a.as_ptr().add(j));
            let b0 = _mm_loadu_ps(b.as_ptr().add(j));
            let c0 = _mm_add_ps(a0, _mm_mul_ps(eta, _mm_sub_ps(b0, a0)));
            let a1 = _mm_loadu_ps(a.as_ptr().add(j + 4));
            let b1 = _mm_loadu_ps(b.as_ptr().add(j + 4));
            let c1 = _mm_add_ps(a1, _mm_mul_ps(eta, _mm_sub_ps(b1, a1)));
            l0 = _mm_add_ps(l0, _mm_mul_ps(c0, _mm_loadu_ps(l.as_ptr().add(j))));
            r0 = _mm_add_ps(r0, _mm_mul_ps(c0, _mm_loadu_ps(r.as_ptr().add(j))));
            l1 = _mm_add_ps(l1, _mm_mul_ps(c1, _mm_loadu_ps(l.as_ptr().add(j + 4))));
            r1 = _mm_add_ps(r1, _mm_mul_ps(c1, _mm_loadu_ps(r.as_ptr().add(j + 4))));
            j += 8;
        }
        let mut la = [0.0; 4];
        let mut ra = [0.0; 4];
        _mm_storeu_ps(la.as_mut_ptr(), _mm_add_ps(l0, l1));
        _mm_storeu_ps(ra.as_mut_ptr(), _mm_add_ps(r0, r1));
        (
            (la[0] + la[1]) + (la[2] + la[3]),
            (ra[0] + ra[1]) + (ra[2] + ra[3]),
        )
    }
}

#[cfg(test)]
fn mono_scalar(a: &[f32], b: &[f32], l: &[f32], r: &[f32], eta: f32) -> f32 {
    let mut acc = [0.0f32; 8];
    for (((a, b), l), r) in a
        .as_chunks::<8>()
        .0
        .iter()
        .zip(b.as_chunks::<8>().0)
        .zip(l.as_chunks::<8>().0)
        .zip(r.as_chunks::<8>().0)
    {
        for n in 0..8 {
            let c = a[n] + eta * (b[n] - a[n]);
            acc[n] += c * ((l[n] + r[n]) * 0.5);
        }
    }
    ((acc[0] + acc[4]) + (acc[1] + acc[5])) + ((acc[2] + acc[6]) + (acc[3] + acc[7]))
}
#[cfg(target_arch = "x86_64")]
#[inline]
#[cfg(test)]
unsafe fn mono_sse(a: &[f32], b: &[f32], l: &[f32], r: &[f32], eta: f32) -> f32 {
    use std::arch::x86_64::{
        _mm_add_ps, _mm_loadu_ps, _mm_mul_ps, _mm_set1_ps, _mm_setzero_ps, _mm_storeu_ps,
        _mm_sub_ps,
    };
    // SAFETY: Aufrufer prüft volle Fenster; a/b sind w lang, w ist durch8 teilbar.
    // SSE ist x86_64-Basis; loadu liest nur vollständig geprüfte 4er-Bereiche.
    unsafe {
        let eta = _mm_set1_ps(eta);
        let half = _mm_set1_ps(0.5);
        let mut acc0 = _mm_setzero_ps();
        let mut acc1 = acc0;
        let mut j = 0;
        while j < a.len() {
            let a0 = _mm_loadu_ps(a.as_ptr().add(j));
            let b0 = _mm_loadu_ps(b.as_ptr().add(j));
            let c0 = _mm_add_ps(a0, _mm_mul_ps(eta, _mm_sub_ps(b0, a0)));
            let x0 = _mm_mul_ps(
                half,
                _mm_add_ps(
                    _mm_loadu_ps(l.as_ptr().add(j)),
                    _mm_loadu_ps(r.as_ptr().add(j)),
                ),
            );
            let a1 = _mm_loadu_ps(a.as_ptr().add(j + 4));
            let b1 = _mm_loadu_ps(b.as_ptr().add(j + 4));
            let c1 = _mm_add_ps(a1, _mm_mul_ps(eta, _mm_sub_ps(b1, a1)));
            let x1 = _mm_mul_ps(
                half,
                _mm_add_ps(
                    _mm_loadu_ps(l.as_ptr().add(j + 4)),
                    _mm_loadu_ps(r.as_ptr().add(j + 4)),
                ),
            );
            acc0 = _mm_add_ps(acc0, _mm_mul_ps(c0, x0));
            acc1 = _mm_add_ps(acc1, _mm_mul_ps(c1, x1));
            j += 8;
        }
        let mut acc = [0.0; 4];
        _mm_storeu_ps(acc.as_mut_ptr(), _mm_add_ps(acc0, acc1));
        (acc[0] + acc[1]) + (acc[2] + acc[3])
    }
}

#[cfg(any(test, not(target_arch = "x86_64")))]
fn mono_vorbereitet_scalar(a: &[f32], b: &[f32], mono: &[f32], eta: f32) -> f32 {
    let mut acc_a = [0.0f32; 8];
    let mut acc_b = [0.0f32; 8];
    if eta == 0.0 {
        for (a, m) in a.as_chunks::<8>().0.iter().zip(mono.as_chunks::<8>().0) {
            for n in 0..8 {
                acc_a[n] += a[n] * m[n];
            }
        }
        return dualphase_summe(acc_a);
    }
    for ((a, b), m) in a
        .as_chunks::<8>()
        .0
        .iter()
        .zip(b.as_chunks::<8>().0)
        .zip(mono.as_chunks::<8>().0)
    {
        for n in 0..8 {
            let sample = m[n];
            acc_a[n] += a[n] * sample;
            acc_b[n] += b[n] * sample;
        }
    }
    dualphase_interpolation(dualphase_summe(acc_a), dualphase_summe(acc_b), eta)
}
#[cfg(target_arch = "x86_64")]
#[inline]
unsafe fn mono_vorbereitet_sse(a: &[f32], b: &[f32], m: &[f32], eta: f32) -> f32 {
    use std::arch::x86_64::{_mm_add_ps, _mm_loadu_ps, _mm_mul_ps, _mm_setzero_ps, _mm_storeu_ps};
    // SAFETY: unveränderlicher Producerdispatch, geprüfte w-Slices, w durch8 teilbar.
    // Beide Phasen haben je acht Akkumulatoren und dieselbe Reduktion.
    unsafe {
        let mut a0 = _mm_setzero_ps();
        let mut a1 = a0;
        let mut b0 = a0;
        let mut b1 = a0;
        let mut j = 0;
        if eta == 0.0 {
            while j < a.len() {
                let m0 = _mm_loadu_ps(m.as_ptr().add(j));
                let m1 = _mm_loadu_ps(m.as_ptr().add(j + 4));
                a0 = _mm_add_ps(a0, _mm_mul_ps(_mm_loadu_ps(a.as_ptr().add(j)), m0));
                a1 = _mm_add_ps(a1, _mm_mul_ps(_mm_loadu_ps(a.as_ptr().add(j + 4)), m1));
                j += 8;
            }
            let mut lanes = [0.0f32; 4];
            _mm_storeu_ps(lanes.as_mut_ptr(), _mm_add_ps(a0, a1));
            return (lanes[0] + lanes[1]) + (lanes[2] + lanes[3]);
        }
        while j < a.len() {
            let m0 = _mm_loadu_ps(m.as_ptr().add(j));
            let m1 = _mm_loadu_ps(m.as_ptr().add(j + 4));
            a0 = _mm_add_ps(a0, _mm_mul_ps(_mm_loadu_ps(a.as_ptr().add(j)), m0));
            b0 = _mm_add_ps(b0, _mm_mul_ps(_mm_loadu_ps(b.as_ptr().add(j)), m0));
            a1 = _mm_add_ps(a1, _mm_mul_ps(_mm_loadu_ps(a.as_ptr().add(j + 4)), m1));
            b1 = _mm_add_ps(b1, _mm_mul_ps(_mm_loadu_ps(b.as_ptr().add(j + 4)), m1));
            j += 8;
        }
        let mut la = [0.0f32; 4];
        let mut lb = [0.0f32; 4];
        _mm_storeu_ps(la.as_mut_ptr(), _mm_add_ps(a0, a1));
        _mm_storeu_ps(lb.as_mut_ptr(), _mm_add_ps(b0, b1));
        dualphase_interpolation(
            (la[0] + la[1]) + (la[2] + la[3]),
            (lb[0] + lb[1]) + (lb[2] + lb[3]),
            eta,
        )
    }
}

/// Unveränderliche Kernelwahl; ausschließlich Producer konstruiert sie.
type SamplerMonoKern = unsafe fn(&[f32], &[f32], &[f32], f32) -> f32;
#[derive(Clone, Copy)]
pub struct SamplerMonoPfad {
    kern: SamplerMonoKern,
    #[cfg_attr(not(target_arch = "x86_64"), allow(dead_code))]
    avx: bool,
}
impl SamplerMonoPfad {
    fn fuer_breite(self, breite: usize) -> SamplerMonoKern {
        #[cfg(target_arch = "x86_64")]
        if self.avx {
            return feste_avx_breite(breite);
        }
        #[cfg(not(target_arch = "x86_64"))]
        let _ = breite;
        self.kern
    }
    fn paar_fuer_breite(self, breite: usize) -> Option<SamplerMonoPaarKern> {
        #[cfg(target_arch = "x86_64")]
        if self.avx {
            return match breite {
                120 => Some(mono_avx_paar_120),
                128 => Some(mono_avx_paar_128),
                136 => Some(mono_avx_paar_136),
                144 => Some(mono_avx_paar_144),
                152 => Some(mono_avx_paar_152),
                160 => Some(mono_avx_paar_160),
                168 => Some(mono_avx_paar_168),
                176 => Some(mono_avx_paar_176),
                184 => Some(mono_avx_paar_184),
                192 => Some(mono_avx_paar_192),
                200 => Some(mono_avx_paar_200),
                208 => Some(mono_avx_paar_208),
                216 => Some(mono_avx_paar_216),
                224 => Some(mono_avx_paar_224),
                232 => Some(mono_avx_paar_232),
                240 => Some(mono_avx_paar_240),
                _ => None,
            };
        }
        #[cfg(not(target_arch = "x86_64"))]
        let _ = breite;
        None
    }
    pub fn sse2() -> Self {
        #[cfg(target_arch = "x86_64")]
        {
            Self {
                kern: mono_vorbereitet_sse,
                avx: false,
            }
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            Self {
                kern: mono_vorbereitet_scalar_aufruf,
                avx: false,
            }
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    pub fn scalar() -> Self {
        Self {
            kern: mono_vorbereitet_scalar_aufruf,
            avx: false,
        }
    }
    #[cfg_attr(not(target_arch = "x86_64"), allow(dead_code, unused_variables))]
    fn aus_faehigkeit(avx: bool) -> Self {
        #[cfg(target_arch = "x86_64")]
        if avx {
            return Self {
                kern: mono_vorbereitet_avx,
                avx: true,
            };
        }
        Self::sse2()
    }
    /// Feature-/OS-Abfrage nur vor dem unveränderlichen Bankbau, niemals beim Lesen.
    pub fn bereitstellen() -> Self {
        #[cfg(target_arch = "x86_64")]
        {
            Self::aus_faehigkeit(std::is_x86_feature_detected!("avx"))
        }
        #[cfg(not(target_arch = "x86_64"))]
        {
            Self::scalar()
        }
    }
}
#[cfg(not(target_arch = "x86_64"))]
unsafe fn mono_vorbereitet_scalar_aufruf(a: &[f32], b: &[f32], mono: &[f32], eta: f32) -> f32 {
    mono_vorbereitet_scalar(a, b, mono, eta)
}

#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx")]
unsafe fn mono_vorbereitet_avx(a: &[f32], b: &[f32], m: &[f32], eta: f32) -> f32 {
    use std::arch::x86_64::{
        _mm_add_ps, _mm_storeu_ps, _mm256_add_ps, _mm256_castps256_ps128, _mm256_extractf128_ps,
        _mm256_loadu_ps, _mm256_mul_ps, _mm256_setzero_ps,
    };
    // SAFETY: ausschließlich privater Producerdispatch nach CPU/OS-AVX-Prüfung.
    // Kein AVX2, FMA oder globaler AVX-Target; vollständige w-Slices, 8er-Breite.
    unsafe {
        let mut aa = _mm256_setzero_ps();
        let mut bb = aa;
        let mut j = 0;
        if eta == 0.0 {
            while j < a.len() {
                aa = _mm256_add_ps(
                    aa,
                    _mm256_mul_ps(
                        _mm256_loadu_ps(a.as_ptr().add(j)),
                        _mm256_loadu_ps(m.as_ptr().add(j)),
                    ),
                );
                j += 8;
            }
            let mut lanes = [0.0f32; 4];
            _mm_storeu_ps(
                lanes.as_mut_ptr(),
                _mm_add_ps(_mm256_castps256_ps128(aa), _mm256_extractf128_ps::<1>(aa)),
            );
            return (lanes[0] + lanes[1]) + (lanes[2] + lanes[3]);
        }
        while j < a.len() {
            let sample = _mm256_loadu_ps(m.as_ptr().add(j));
            aa = _mm256_add_ps(
                aa,
                _mm256_mul_ps(_mm256_loadu_ps(a.as_ptr().add(j)), sample),
            );
            bb = _mm256_add_ps(
                bb,
                _mm256_mul_ps(_mm256_loadu_ps(b.as_ptr().add(j)), sample),
            );
            j += 8;
        }
        let mut la = [0.0f32; 4];
        let mut lb = [0.0f32; 4];
        _mm_storeu_ps(
            la.as_mut_ptr(),
            _mm_add_ps(_mm256_castps256_ps128(aa), _mm256_extractf128_ps::<1>(aa)),
        );
        _mm_storeu_ps(
            lb.as_mut_ptr(),
            _mm_add_ps(_mm256_castps256_ps128(bb), _mm256_extractf128_ps::<1>(bb)),
        );
        dualphase_interpolation(
            (la[0] + la[1]) + (la[2] + la[3]),
            (lb[0] + lb[1]) + (lb[2] + lb[3]),
            eta,
        )
    }
}

/// Stack-only descriptor; private construction has checked every complete w-slice.
#[derive(Clone, Copy)]
pub(crate) struct SamplerMonoFenster<'a> {
    a: &'a [f32],
    b: &'a [f32],
    mono: &'a [f32],
    eta: f32,
    einzeln: SamplerMonoKern,
    paar: Option<SamplerMonoPaarKern>,
}
type SamplerMonoPaarKern = unsafe fn(&SamplerMonoFenster<'_>, &SamplerMonoFenster<'_>) -> [f32; 2];
impl SamplerMonoFenster<'_> {
    /// Reuse the checked rows, phase and producer-bound original unary kernel.
    #[inline]
    pub(crate) fn wert(&self) -> f32 {
        // SAFETY: private construction checked all complete w-slices and CPU/OS binding.
        unsafe { (self.einzeln)(self.a, self.b, self.mono, self.eta) }
    }

    #[inline]
    pub(crate) fn paar(&self, other: &Self) -> Option<[f32; 2]> {
        let (Some(k), Some(j)) = (self.paar, other.paar) else {
            return None;
        };
        if self.a.len() != other.a.len() || !std::ptr::fn_addr_eq(k, j) {
            return None;
        }
        // SAFETY: same producer-bound CPU/OS-qualified width, both full windows checked.
        Some(unsafe { k(self, other) })
    }
}

#[cfg(target_arch = "x86_64")]
macro_rules! feste_avx_paar_bank {
    ($name:ident; $($offset:literal),+ $(,)?) => {
        #[target_feature(enable = "avx")]
        unsafe fn $name(x: &SamplerMonoFenster<'_>, y: &SamplerMonoFenster<'_>) -> [f32; 2] {
            use std::arch::x86_64::{_mm256_setzero_ps, _mm256_loadu_ps, _mm256_add_ps, _mm256_mul_ps, _mm256_castps256_ps128, _mm256_extractf128_ps, _mm_storeu_ps, _mm_add_ps};
            // SAFETY: the immutable producer bound this exact width after CPU/OS AVX checks.
            // Each voice retains eight ordered partials. No FMA, tap elision, or sample bypass.
            unsafe {
                let mut xa = _mm256_setzero_ps(); let mut xb = xa;
                let mut ya = xa; let mut yb = xa;
                // Literal booleans remove the unused B-phase loads/arithmetic at compile time.
                // eta==+/-0 must ignore phase B exactly as the original unary kernel does.
                macro_rules! accumulate {
                    ($xb:literal, $yb:literal) => {{
                        $(
                            let xm = _mm256_loadu_ps(x.mono.as_ptr().add($offset));
                            let ym = _mm256_loadu_ps(y.mono.as_ptr().add($offset));
                            xa = _mm256_add_ps(xa, _mm256_mul_ps(_mm256_loadu_ps(x.a.as_ptr().add($offset)), xm));
                            ya = _mm256_add_ps(ya, _mm256_mul_ps(_mm256_loadu_ps(y.a.as_ptr().add($offset)), ym));
                            if $xb { xb = _mm256_add_ps(xb, _mm256_mul_ps(_mm256_loadu_ps(x.b.as_ptr().add($offset)), xm)); }
                            if $yb { yb = _mm256_add_ps(yb, _mm256_mul_ps(_mm256_loadu_ps(y.b.as_ptr().add($offset)), ym)); }
                        )+
                    }};
                }
                match (x.eta == 0.0, y.eta == 0.0) {
                    (true, true) => accumulate!(false, false),
                    (true, false) => accumulate!(false, true),
                    (false, true) => accumulate!(true, false),
                    (false, false) => accumulate!(true, true),
                }
                macro_rules! reduce {
                    ($v:expr) => {{
                        let mut lanes = [0.0f32; 4];
                        _mm_storeu_ps(lanes.as_mut_ptr(), _mm_add_ps(_mm256_castps256_ps128($v), _mm256_extractf128_ps::<1>($v)));
                        (lanes[0] + lanes[1]) + (lanes[2] + lanes[3])
                    }};
                }
                let a = reduce!(xa); let b = reduce!(ya);
                [if x.eta == 0.0 { a } else { dualphase_interpolation(a, reduce!(xb), x.eta) },
                 if y.eta == 0.0 { b } else { dualphase_interpolation(b, reduce!(yb), y.eta) }]
            }
        }
    };
}
#[cfg(target_arch = "x86_64")]
feste_avx_paar_bank!(mono_avx_paar_120; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112);
#[cfg(target_arch = "x86_64")]
feste_avx_paar_bank!(mono_avx_paar_128; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120);
#[cfg(target_arch = "x86_64")]
feste_avx_paar_bank!(mono_avx_paar_136; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128);
#[cfg(target_arch = "x86_64")]
feste_avx_paar_bank!(mono_avx_paar_144; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136);
#[cfg(target_arch = "x86_64")]
feste_avx_paar_bank!(mono_avx_paar_152; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136, 144);
#[cfg(target_arch = "x86_64")]
feste_avx_paar_bank!(mono_avx_paar_160; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136, 144, 152);
#[cfg(target_arch = "x86_64")]
feste_avx_paar_bank!(mono_avx_paar_168; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136, 144, 152, 160);
#[cfg(target_arch = "x86_64")]
feste_avx_paar_bank!(mono_avx_paar_176; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136, 144, 152, 160, 168);
#[cfg(target_arch = "x86_64")]
feste_avx_paar_bank!(mono_avx_paar_184; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136, 144, 152, 160, 168, 176);
#[cfg(target_arch = "x86_64")]
feste_avx_paar_bank!(mono_avx_paar_192; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136, 144, 152, 160, 168, 176, 184);
#[cfg(target_arch = "x86_64")]
feste_avx_paar_bank!(mono_avx_paar_200; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136, 144, 152, 160, 168, 176, 184, 192);
#[cfg(target_arch = "x86_64")]
feste_avx_paar_bank!(mono_avx_paar_208; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136, 144, 152, 160, 168, 176, 184, 192, 200);
#[cfg(target_arch = "x86_64")]
feste_avx_paar_bank!(mono_avx_paar_216; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136, 144, 152, 160, 168, 176, 184, 192, 200, 208);
#[cfg(target_arch = "x86_64")]
feste_avx_paar_bank!(mono_avx_paar_224; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136, 144, 152, 160, 168, 176, 184, 192, 200, 208, 216);
#[cfg(target_arch = "x86_64")]
feste_avx_paar_bank!(mono_avx_paar_232; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136, 144, 152, 160, 168, 176, 184, 192, 200, 208, 216, 224);
#[cfg(target_arch = "x86_64")]
feste_avx_paar_bank!(mono_avx_paar_240; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136, 144, 152, 160, 168, 176, 184, 192, 200, 208, 216, 224, 232);

/// Gleiche f32-Lanereduktion wie die qualifizierte perTap-Referenz.
#[inline]
#[cfg(any(test, not(target_arch = "x86_64")))]
fn dualphase_summe(x: [f32; 8]) -> f32 {
    ((x[0] + x[4]) + (x[1] + x[5])) + ((x[2] + x[6]) + (x[3] + x[7]))
}
/// Interpolation nach den beiden Dotprodukten. f64 verhindert weitere f32-Rundungen
/// zwischen den zwei reduzierten Phasenwerten.
#[inline]
fn dualphase_interpolation(a: f32, b: f32, eta: f32) -> f32 {
    (f64::from(a) + f64::from(eta) * (f64::from(b) - f64::from(a))) as f32
}

#[cfg(target_arch = "x86_64")]
macro_rules! feste_avx_bank {
    ($name:ident; $($offset:literal),+ $(,)?) => {
        #[target_feature(enable="avx")]
        unsafe fn $name(a:&[f32],b:&[f32],m:&[f32],eta:f32)->f32 {
            use std::arch::x86_64::{_mm256_setzero_ps,_mm256_loadu_ps,_mm256_add_ps,_mm256_mul_ps,_mm256_castps256_ps128,_mm256_extractf128_ps,_mm_storeu_ps,_mm_add_ps};
            // SAFETY: ausschliesslich Producerbindung fuer genau diese Bankbreite.
            // Bank prueft alle Slices vor dem Aufruf; offset+8 liegt in der Breite.
            // Private AVX-Auswahl prueft CPU/OS vor Bankbau. Keine FMA/AVX2-Baseline.
            unsafe {
                let mut aa=_mm256_setzero_ps();let mut bb=aa;
                if eta==0.0 {
                    $(aa=_mm256_add_ps(aa,_mm256_mul_ps(_mm256_loadu_ps(a.as_ptr().add($offset)),_mm256_loadu_ps(m.as_ptr().add($offset))));)+
                    let mut lanes=[0.0f32;4];
                    _mm_storeu_ps(lanes.as_mut_ptr(),_mm_add_ps(_mm256_castps256_ps128(aa),_mm256_extractf128_ps::<1>(aa)));
                    return (lanes[0]+lanes[1])+(lanes[2]+lanes[3]);
                }
                $(
                    let sample=_mm256_loadu_ps(m.as_ptr().add($offset));
                    aa=_mm256_add_ps(aa,_mm256_mul_ps(_mm256_loadu_ps(a.as_ptr().add($offset)),sample));
                    bb=_mm256_add_ps(bb,_mm256_mul_ps(_mm256_loadu_ps(b.as_ptr().add($offset)),sample));
                )+
                let mut la=[0.0f32;4];let mut lb=[0.0f32;4];
                _mm_storeu_ps(la.as_mut_ptr(),_mm_add_ps(_mm256_castps256_ps128(aa),_mm256_extractf128_ps::<1>(aa)));
                _mm_storeu_ps(lb.as_mut_ptr(),_mm_add_ps(_mm256_castps256_ps128(bb),_mm256_extractf128_ps::<1>(bb)));
                dualphase_interpolation((la[0]+la[1])+(la[2]+la[3]),(lb[0]+lb[1])+(lb[2]+lb[3]),eta)
            }
        }
    };
}

#[cfg(target_arch = "x86_64")]
feste_avx_bank!(mono_avx_120; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112);
#[cfg(target_arch = "x86_64")]
feste_avx_bank!(mono_avx_128; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120);
#[cfg(target_arch = "x86_64")]
feste_avx_bank!(mono_avx_136; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128);
#[cfg(target_arch = "x86_64")]
feste_avx_bank!(mono_avx_144; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136);
#[cfg(target_arch = "x86_64")]
feste_avx_bank!(mono_avx_152; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136, 144);
#[cfg(target_arch = "x86_64")]
feste_avx_bank!(mono_avx_160; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136, 144, 152);
#[cfg(target_arch = "x86_64")]
feste_avx_bank!(mono_avx_168; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136, 144, 152, 160);
#[cfg(target_arch = "x86_64")]
feste_avx_bank!(mono_avx_176; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136, 144, 152, 160, 168);
#[cfg(target_arch = "x86_64")]
feste_avx_bank!(mono_avx_184; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136, 144, 152, 160, 168, 176);
#[cfg(target_arch = "x86_64")]
feste_avx_bank!(mono_avx_192; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136, 144, 152, 160, 168, 176, 184);
#[cfg(target_arch = "x86_64")]
feste_avx_bank!(mono_avx_200; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136, 144, 152, 160, 168, 176, 184, 192);
#[cfg(target_arch = "x86_64")]
feste_avx_bank!(mono_avx_208; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136, 144, 152, 160, 168, 176, 184, 192, 200);
#[cfg(target_arch = "x86_64")]
feste_avx_bank!(mono_avx_216; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136, 144, 152, 160, 168, 176, 184, 192, 200, 208);
#[cfg(target_arch = "x86_64")]
feste_avx_bank!(mono_avx_224; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136, 144, 152, 160, 168, 176, 184, 192, 200, 208, 216);
#[cfg(target_arch = "x86_64")]
feste_avx_bank!(mono_avx_232; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136, 144, 152, 160, 168, 176, 184, 192, 200, 208, 216, 224);
#[cfg(target_arch = "x86_64")]
feste_avx_bank!(mono_avx_240; 0, 8, 16, 24, 32, 40, 48, 56, 64, 72, 80, 88, 96, 104, 112, 120, 128, 136, 144, 152, 160, 168, 176, 184, 192, 200, 208, 216, 224, 232);

#[cfg(target_arch = "x86_64")]
fn feste_avx_breite(breite: usize) -> SamplerMonoKern {
    match breite {
        120 => mono_avx_120,
        128 => mono_avx_128,
        136 => mono_avx_136,
        144 => mono_avx_144,
        152 => mono_avx_152,
        160 => mono_avx_160,
        168 => mono_avx_168,
        176 => mono_avx_176,
        184 => mono_avx_184,
        192 => mono_avx_192,
        200 => mono_avx_200,
        208 => mono_avx_208,
        216 => mono_avx_216,
        224 => mono_avx_224,
        232 => mono_avx_232,
        240 => mono_avx_240,
        _ => mono_vorbereitet_avx,
    }
}

#[cfg(test)]
mod zwei_stimmen_tests {
    use super::*;

    #[test]
    fn sampler_mono_paare_behalten_null_mischphasen_und_originalbits() {
        let kern = Kern::neu(Stufe::Echtzeit);
        let pfad = SamplerMonoPfad::bereitstellen();
        let mut paare = 0;
        for k in 0..=96 {
            let skala = 2f64.powf(-(k as f64) / 96.0);
            let bank = Bank::neu_sampler(&kern, skala, pfad);
            let rueckfall = Bank::neu_sampler(&kern, skala, SamplerMonoPfad::aus_faehigkeit(false));
            let w = bank.breite();
            let x: Vec<f32> = (0..w + 1)
                .map(|n| match n % 11 {
                    0 => 0.0,
                    1 => -0.0,
                    2 => f32::from_bits(1),
                    _ => ((n * 17 % 97) as f32 - 48.0) / 128.0,
                })
                .collect();
            let y: Vec<f32> = (0..w + 1)
                .map(|n| ((n * 29 % 103) as f32 - 51.0) / 64.0)
                .collect();
            let fracs = [
                0.0,
                -0.0,
                1.0 / bank.phasen() as f64,
                0.5 / bank.phasen() as f64,
                0.537,
                1.0 - f64::EPSILON,
                f64::NAN,
                f64::INFINITY,
            ];
            for fx in fracs {
                for fy in fracs {
                    let a = bank.sampler_mono_fenster(&x[1..], fx).unwrap();
                    let b = bank.sampler_mono_fenster(&y[1..], fy).unwrap();
                    let expected = [
                        bank.wert_sampler_mono_vorbereitet(&x[1..], fx),
                        bank.wert_sampler_mono_vorbereitet(&y[1..], fy),
                    ];
                    assert_eq!(a.wert().to_bits(), expected[0].to_bits());
                    assert_eq!(b.wert().to_bits(), expected[1].to_bits());
                    let fallback = rueckfall.sampler_mono_fenster(&x[1..], fx).unwrap();
                    assert_eq!(fallback.wert().to_bits(), expected[0].to_bits());
                    for (i, (m, f)) in [(&x[1..], fx), (&y[1..], fy)].into_iter().enumerate() {
                        assert_eq!(
                            expected[i].to_bits(),
                            bank.wert_sampler_mono_vorbereitet_scalar(m, f).to_bits()
                        );
                        assert_eq!(
                            expected[i].to_bits(),
                            rueckfall.wert_sampler_mono_vorbereitet(m, f).to_bits()
                        );
                    }
                    if let Some(actual) = a.paar(&b) {
                        paare += 1;
                        assert_eq!(actual.map(f32::to_bits), expected.map(f32::to_bits));
                        assert_eq!(
                            b.paar(&a).unwrap().map(f32::to_bits),
                            [expected[1], expected[0]].map(f32::to_bits)
                        );
                    }
                    assert!(
                        rueckfall
                            .sampler_mono_fenster(&x[1..], fx)
                            .unwrap()
                            .paar(&b)
                            .is_none()
                    );
                }
            }
            assert!(bank.sampler_mono_fenster(&x[..w - 1], 0.5).is_none());
            if bank.sampler_mono_paar.is_some() {
                let mut a = bank.sampler_mono_fenster(&x[1..], 0.0).unwrap();
                let mut b = bank.sampler_mono_fenster(&y[1..], 0.0).unwrap();
                let nan = vec![f32::from_bits(0x7fc01234); w];
                let expected = [
                    bank.wert_sampler_mono_vorbereitet(&x[1..], 0.0),
                    bank.wert_sampler_mono_vorbereitet(&y[1..], 0.0),
                ];
                a.eta = -0.0;
                a.b = &nan;
                b.b = &nan;
                assert_eq!(
                    a.paar(&b).unwrap().map(f32::to_bits),
                    expected.map(f32::to_bits),
                    "phase B must not poison either zero phase"
                );
                for special in [
                    0.0,
                    -0.0,
                    f32::from_bits(1),
                    -f32::from_bits(1),
                    f32::INFINITY,
                    f32::NEG_INFINITY,
                    f32::from_bits(0x7fc01234),
                ] {
                    let m = vec![special; w];
                    let x = bank.sampler_mono_fenster(&m, 0.537).unwrap();
                    let y = bank.sampler_mono_fenster(&m, 0.0).unwrap();
                    let values = x.paar(&y).unwrap();
                    assert_eq!(
                        values[0].to_bits(),
                        bank.wert_sampler_mono_vorbereitet(&m, 0.537).to_bits()
                    );
                    assert_eq!(
                        values[1].to_bits(),
                        bank.wert_sampler_mono_vorbereitet(&m, 0.0).to_bits()
                    );
                }
                // Prepared unary must preserve the same special-value bits too.
                for special in [
                    0.0,
                    -0.0,
                    f32::from_bits(1),
                    f32::INFINITY,
                    f32::NEG_INFINITY,
                    f32::from_bits(0x7fc01234),
                ] {
                    let m = vec![special; w];
                    for frac in [0.0, -0.0, 0.537] {
                        for q in [&bank, &rueckfall] {
                            assert_eq!(
                                q.sampler_mono_fenster(&m, frac).unwrap().wert().to_bits(),
                                q.wert_sampler_mono_vorbereitet(&m, frac).to_bits()
                            );
                        }
                    }
                }
                let mut endtaps = vec![0.0f32; w];
                endtaps[w - 8..].fill(1.0);
                let x = bank.sampler_mono_fenster(&endtaps, 0.537).unwrap();
                let y = bank.sampler_mono_fenster(&endtaps, 0.231).unwrap();
                let values = x.paar(&y).unwrap();
                assert_eq!(
                    values[0].to_bits(),
                    bank.wert_sampler_mono_vorbereitet(&endtaps, 0.537)
                        .to_bits()
                );
                assert_eq!(
                    values[1].to_bits(),
                    bank.wert_sampler_mono_vorbereitet(&endtaps, 0.231)
                        .to_bits()
                );
                assert!(
                    values.iter().any(|v| *v != 0.0),
                    "fixture must detect a lost final eight taps"
                );
            }
        }
        #[cfg(target_arch = "x86_64")]
        if std::is_x86_feature_detected!("avx") {
            assert!(paare > 0);
        }
        #[cfg(not(target_arch = "x86_64"))]
        assert_eq!(paare, 0);
    }
}
