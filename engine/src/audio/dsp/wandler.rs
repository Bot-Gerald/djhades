//! Bandbegrenzter Abtastratenwandler: Kaiser-gefensterter Sinc, polyphas.
//!
//! Läuft im Audio-Callback (Deck) und im Renderer (Schnittspieler, Export). Alle Tabellen und Ringe entstehen beim Aufbau ([`Kern::neu`],
//! [`Wandler::fuer_raten`], [`Wandler::variabel`]); danach wird nur gelesen und in vorab angelegte Ringe geschrieben.
//!
//! ## Warum ein eigener Kern
//!
//! Eine Interpolation mit einem Polynomkern (linear, Catmull-Rom) hat als Frequenzgang die Fourier-Transformierte des Kerns, und die ist für
//! Musik zu schlecht: Der Dreieckskern der linearen Interpolation hat bei 18 kHz auf 48 kHz −4,22 dB und das erste Bild (30 kHz) nur bei
//! −13,1 dB; Catmull-Rom −2,32 dB und −12,9 dB.

use std::f64::consts::PI;
use std::sync::{Arc, OnceLock};

// ── Entwurf ─────────────────────────────────────────────────────────────────────────

/// Der Durchlass reicht bis hierher: 0,9 der Nyquistfrequenz (0,5 Zyklen je Eingangsframe).
const DURCHLASS: f64 = 0.45;
/// Der Sperrbereich beginnt hier: bei der Nyquistfrequenz selbst.
const SPERRBEREICH: f64 = 0.5;
/// Die Grenzfrequenz des Sinc: Mitte des Übergangs, der Halbwertspunkt (−6 dB).
const GRENZE: f64 = 0.5 * (DURCHLASS + SPERRBEREICH);

/// Das Hörband des Decks: Unterhalb davon darf kein Faltprodukt über −90 dBFS liegen.
pub const HOERBAND_HZ: f64 = 20_000.0;
/// Die kleinste Schrittweite, die der variable Wandler annimmt (64-fache Überabtastung).
const SCHRITT_MIN: f64 = 1.0 / 64.0;
/// Die größte Schrittweite, für die ein variabler Wandler gebaut wird (Abwärtswandlung 64 : 1).
const SCHRITT_MAX: f64 = 64.0;
/// Die kleinste Skala des gedehnten Kerns — das Spiegelbild der größten Schrittweite
/// ([`SCHRITT_MAX`]): Die Fensterbreite wächst mit `1 / Skala`, und der Aufrufer im Callback deckelt
/// die Kosten je Aufruf mit seiner eigenen, engeren Grenze (das Deck: `schritt_max`).
pub const SKALA_MIN: f64 = 1.0 / SCHRITT_MAX;
/// So viele Koeffizienten darf eine exakte Bank höchstens haben (8 MB). Darüber rechnet der Wandler
/// variabel mit dem exakten Schritt. Das trifft nur Raten mit großem Nenner `b` des gekürzten
/// Verhältnisses `a/b`: Die Echtzeitstufe (120 Taps) fällt ab `b > 16 666` zurück, zum Beispiel 44
/// 100 → 48 001 Hz (`b = 48 001`).
pub const BANK_MAX_ZAHLEN: usize = 2_000_000;
/// Reserve im Ring über der längsten Fensterlänge.
const RING_RESERVE: usize = 8;

/// Die Sperrdämpfung in dB, die Kaisers Formel für `breite` Taps und den Übergang von 0,9 bis 1,0
/// Nyquist vorhersagt.
pub fn kaiser_daempfung_db(breite: usize) -> f64 {
    2.285 * (breite as f64 - 1.0) * 2.0 * PI * (SPERRBEREICH - DURCHLASS) + 7.95
}

/// Kaisers Beta für eine Sperrdämpfung von `a_db` Dezibel (Oppenheim/Schafer, S. 475 f.).
pub fn kaiser_beta(a_db: f64) -> f64 {
    if a_db > 50.0 {
        0.1102 * (a_db - 8.7)
    } else if a_db > 21.0 {
        0.5842 * (a_db - 21.0).powf(0.4) + 0.07886 * (a_db - 21.0)
    } else {
        0.0
    }
}

/// Die modifizierte Besselfunktion nullter Ordnung, `I0(x) = Σ ((x/2)^k / k!)²` (Abramowitz/Stegun
/// 9.6.12). Die Reihe konvergiert für die Beta dieses Moduls (bis 13) in unter 50 Gliedern.
pub fn bessel_i0(x: f64) -> f64 {
    let viertel = (x / 2.0) * (x / 2.0);
    let mut glied = 1.0;
    let mut summe = 1.0;
    for k in 1..200 {
        glied *= viertel / (f64::from(k) * f64::from(k));
        summe += glied;
        if glied < 1e-17 * summe {
            break;
        }
    }
    summe
}

/// Die Schwelle der Schrittweite, ab der der variable Wandler seinen Kern dehnt: Bis hierher
/// faltet kein Quellanteil unter `hoerband_hz` zurück. `schwelle = 2 · (1 − hoerband / rate)`, nie
/// unter 1: Bei einer Rate unter `2 · hoerband` (40 kHz bei 20 kHz) faltet jedes `schritt > 1` das
/// Quell-Nyquist-Band ins Hörband — dann gilt die volle Dehnung `1 / schritt` ab 1. Bei 20 kHz: 1,1667
/// für 48 kHz, 1,093 für 44,1 kHz, 1,583 für 96 kHz.
pub fn schwelle(ziel_rate: u32, hoerband_hz: f64) -> f64 {
    if ziel_rate == 0 {
        return 1.0;
    }
    (2.0 * (1.0 - hoerband_hz / f64::from(ziel_rate))).max(1.0)
}

/// Wie gut der Wandler sein soll — und wie teuer er dafür sein darf. Die Vorschau nennt ihre Stufe
/// ([`Stufe::name`]).
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Stufe {
    /// Deck, Schnittspieler, Vorschau: 120 Taps, 93,46 dB Sperrdämpfung (gemessen; die Formel sagt 93,4).
    Echtzeit,
    /// Export: 160 Taps, 121,6 dB Sperrdämpfung (gemessen; die Formel sagt 122,1), eine feinere Tabelle.
    Offline,
}

impl Stufe {
    /// Die Zahl der Taps bei Skala 1 — ein Vielfaches von 8 (Skalarprodukt in Achterblöcken).
    pub const fn breite(self) -> usize {
        match self {
            Self::Echtzeit => 120,
            Self::Offline => 160,
        }
    }

    /// Phasen je Eingangsframe in der Tabelle des variablen Wandlers.
    pub const fn phasen(self) -> usize {
        match self {
            Self::Echtzeit => 512,
            Self::Offline => 2048,
        }
    }

    pub const fn name(self) -> &'static str {
        match self {
            Self::Echtzeit => "Echtzeit",
            Self::Offline => "Offline",
        }
    }
}

// ── Der Kern ────────────────────────────────────────────────────────────────────────

/// Der Prototyp-Tiefpass als Tabellen: unveränderlich nach dem Bau, über [`Arc`] zwischen allen
/// Decks und Wandlern geteilt.
#[derive(Debug)]
pub struct Kern {
    stufe: Stufe,
    breite: usize,
    halb: usize,
    phasen: usize,
    beta: f64,
    i0_beta: f64,
    /// `(phasen + 1)` Zeilen zu je `breite` Koeffizienten: Zeile `k` gilt bei dem Bruchteil
    /// `k / phasen`, jede Zeile ist auf die Summe 1 normiert, Zeile `phasen − k` ist Zeile `k`
    /// rückwärts (bitgleich, der Prototyp ist gerade).
    zeilen: Box<[f32]>,
    /// Der rechte Flügel des Prototyps als Paare `[Wert, Differenz zum nächsten]` bei `i / phasen`
    /// Frames (Smith: die Tabelle der Differenzen macht die lineare Interpolation zu einer
    /// Multiplikation und einer Addition): die Tabelle des gedehnten Pfads. Ab `i = halb · phasen`
    /// steht null (hinter dem Fenster), und noch `4 · phasen + 8` Einträge darüber hinaus — so braucht
    /// der gedehnte Pfad keine Fallunterscheidung je Tap, auch für die Taps, die das auf ein Vielfaches
    /// von 8 aufgerundete Fenster über `halb / skala` hinaus mitnimmt.
    halbpaare: Box<[[f32; 2]]>,
    /// Die vier Skalarprodukte des Zeilenpfads (zwei Zeilen mal zwei Kanäle) in einem Durchgang, beim Bau
    /// nach der CPU gewählt ([`zeilen_vier_waehlen`]): AVX, sonst SSE. Jede Fassung summiert in denselben acht
    /// Teilsummen und vereinigt sie in derselben Reihenfolge wie [`skalarprodukt`] — das Ergebnis ist Bit für
    /// Bit das von vier einzelnen Aufrufen.
    zeilen_vier: ZeilenVier,
}

impl Kern {
    /// Baut die Tabellen der Stufe. Allokiert — im Steuer-Pfad oder beim Laden, nie im Callback.
    pub fn neu(stufe: Stufe) -> Self {
        let breite = stufe.breite();
        let halb = breite / 2;
        let phasen = stufe.phasen();
        let beta = kaiser_beta(kaiser_daempfung_db(breite));
        let mut kern = Self {
            stufe,
            breite,
            halb,
            phasen,
            beta,
            i0_beta: bessel_i0(beta),
            zeilen: Box::default(),
            halbpaare: Box::default(),
            zeilen_vier: zeilen_vier_waehlen(),
        };
        // Die Halbtabelle: Wert und Differenz zum nächsten Eintrag; ab `halb · phasen` null.
        let ende = halb * phasen;
        let tab: Vec<f32> = (0..=ende)
            .map(|i| kern.prototyp(i as f64 / phasen as f64) as f32)
            .collect();
        let mut paare = vec![[0.0f32; 2]; ende + 4 * phasen + 8];
        for (i, paar) in paare.iter_mut().enumerate().take(ende) {
            *paar = [tab[i], tab[i + 1] - tab[i]];
        }
        kern.halbpaare = paare.into_boxed_slice();
        // Die erste Hälfte der Zeilen wird gerechnet, die zweite ist sie rückwärts.
        let mut zeilen = vec![0.0f32; (phasen + 1) * breite];
        for k in 0..=phasen / 2 {
            kern.zeile_berechnen(
                k as f64 / phasen as f64,
                1.0,
                &mut zeilen[k * breite..(k + 1) * breite],
            );
        }
        for k in phasen / 2 + 1..=phasen {
            let quelle = (phasen - k) * breite;
            for j in 0..breite {
                zeilen[k * breite + j] = zeilen[quelle + breite - 1 - j];
            }
        }
        kern.zeilen = zeilen.into_boxed_slice();
        kern
    }

    /// Tatsächliche Tabellen und Wertlayout; ausschließlich Haushaltsbilanz im Producer.
    pub fn heap_bytes(&self) -> usize {
        self.zeilen.len() * size_of::<f32>()
            + self.halbpaare.len() * size_of::<[f32; 2]>()
            + size_of::<Self>()
    }

    pub fn stufe(&self) -> Stufe {
        self.stufe
    }

    /// Die Zahl der Taps bei Skala 1.
    pub fn breite(&self) -> usize {
        self.breite
    }

    /// Die halbe Breite `H` — der Vorlauf in Eingangsframes bei Skala 1.
    pub fn halb(&self) -> usize {
        self.halb
    }

    /// Kaisers Beta dieser Stufe.
    pub fn beta(&self) -> f64 {
        self.beta
    }

    /// Der Prototyp bei `u` Eingangsframes (Skala 1), in `f64`: Sinc mal Kaiser-Fenster.
    pub fn prototyp(&self, u: f64) -> f64 {
        let au = u.abs();
        if au > self.halb as f64 {
            return 0.0;
        }
        let t = au / self.halb as f64;
        let fenster = bessel_i0(self.beta * (1.0 - t * t).max(0.0).sqrt()) / self.i0_beta;
        let x = 2.0 * GRENZE * au;
        let sinc = if x < 1e-12 {
            1.0
        } else {
            (PI * x).sin() / (PI * x)
        };
        2.0 * GRENZE * sinc * fenster
    }

    /// Die Koeffizienten für den Bruchteil `frac` und die Skala `skala` (1 bei Skala 1, sonst
    /// kleiner), in `f64` gerechnet, auf die Summe 1 normiert. `aus.len()` ist die Zahl der Taps;
    /// der Tap `j` liegt bei `j − aus.len()/2 + 1 − frac` Frames von der Stelle.
    fn zeile_berechnen(&self, frac: f64, skala: f64, aus: &mut [f32]) {
        let halb = (aus.len() / 2) as f64;
        let werte: Vec<f64> = (0..aus.len())
            .map(|j| self.prototyp((j as f64 - halb + 1.0 - frac) * skala))
            .collect();
        let summe: f64 = werte.iter().sum();
        let faktor = if summe.abs() > 1e-12 {
            1.0 / summe
        } else {
            1.0
        };
        for (a, w) in aus.iter_mut().zip(&werte) {
            *a = (w * faktor) as f32;
        }
    }

    /// Zeilenpfad (Skala 1): der bandbegrenzt interpolierte Wert an der Stelle `ganz + frac`.
    /// `fenster` sind genau [`Kern::breite`] Frames eines Kanals, der erste bei Index
    /// `ganz − H + 1`; `frac` liegt in `[0, 1)`.
    ///
    /// Zwei Skalarprodukte (die beiden Nachbarzeilen der Tabelle) und eine lineare Interpolation.
    #[inline]
    pub fn zeilen(&self, fenster: &[f32], frac: f64) -> f32 {
        // Der Aufrufer im Callback verlässt sich nicht auf seine Rechnung.
        let frac = bruchteil_sauber(frac);
        let p = frac * self.phasen as f64;
        let i = (p as usize).min(self.phasen - 1);
        let eta = (p - i as f64) as f32;
        let w = self.breite;
        let a = skalarprodukt(&self.zeilen[i * w..(i + 1) * w], fenster);
        let b = skalarprodukt(&self.zeilen[(i + 1) * w..(i + 2) * w], fenster);
        a + eta * (b - a)
    }

    /// Zeilenpfad für beide Kanäle: Bit für Bit `(self.zeilen(links, frac), self.zeilen(rechts, frac))`,
    /// aber die beiden Zeilen werden einmal gelesen und die vier Skalarprodukte in einem Durchgang
    /// gebildet ([`Kern::zeilen_vier`]).
    ///
    /// Allokiert nicht, sperrt nicht, panikfrei.
    #[inline]
    pub fn zeilen_stereo(&self, links: &[f32], rechts: &[f32], frac: f64) -> (f32, f32) {
        let w = self.breite;
        let (Some(l), Some(r)) = (links.get(..w), rechts.get(..w)) else {
            return (self.zeilen(links, frac), self.zeilen(rechts, frac));
        };
        // Dieselbe Rechnung wie in `zeilen`: Bruchteil säubern, Zeile und Interpolationsfaktor.
        let frac_sauber = bruchteil_sauber(frac);
        let p = frac_sauber * self.phasen as f64;
        let i = (p as usize).min(self.phasen - 1);
        let eta = (p - i as f64) as f32;
        // Die Tabelle hat `(phasen + 1) · breite` Werte (Invariante des Baus, `Kern::neu`), und `i` ist höchstens
        // `phasen − 1`: Beide Zeilen liegen immer darin. Fehlt eine trotzdem, ist die Invariante gebrochen — dann
        // Stille.
        let (Some(za), Some(zb)) = (
            self.zeilen.get(i * w..(i + 1) * w),
            self.zeilen.get((i + 1) * w..(i + 2) * w),
        ) else {
            return (0.0, 0.0);
        };
        // Alle vier Folgen haben genau `w` Werte, und `w` (120 oder 160) ist ein Vielfaches von 8; die
        // Fassungen lesen ohnehin nie über die kürzeste der vier Folgen hinaus.
        let [al, bl, ar, br] = unsafe { (self.zeilen_vier)(za, zb, l, r) };
        (al + eta * (bl - al), ar + eta * (br - ar))
    }

    /// Die halbe Fensterbreite bei der Skala `skala` (≤ 1): `⌈H / skala⌉`, auf ein Vielfaches von 4
    /// aufgerundet, damit die Fensterlänge `2 · halb` ein Vielfaches von 8 ist. Bei Skala 1 gleich `H`.
    pub fn halb_gedehnt(&self, skala: f64) -> usize {
        halb_gedehnt_stufe(self.stufe, skala)
    }

    /// Gedehnter Pfad (Skala < 1, siehe [`schwelle`]): schreibt die Koeffizienten des um `1/skala`
    /// gedehnten Kerns für den Bruchteil `frac` nach `aus` (mindestens `2 · halb_gedehnt(skala)`
    /// Werte; der Rest bleibt unberührt) und gibt ihre Summe zurück. Der Wert eines Kanals ist
    /// `skalarprodukt(&aus[..2·hd], fenster) / summe`; die Summe normiert, damit die
    /// Gleichspannungsverstärkung bei jeder Phase genau 1 ist.
    ///
    /// Je Tap ein Tabellenabruf mit linearer Interpolation (Schrittweite `skala · phasen`, Smith:
    /// `ρ·L`).
    pub fn koeffizienten(&self, frac: f64, skala: f64, aus: &mut [f32]) -> f32 {
        // Fensterbreite und Schrittweite der Tabelle aus derselben geklemmten Skala.
        let skala = skala_sauber(skala);
        let hd = self.halb_gedehnt(skala);
        let Some(fenster) = aus.get_mut(..2 * hd) else {
            return 0.0;
        };
        // Die Tabellenposition eines Taps ist `Abstand · skala · phasen`; sie wächst von Tap zu Tap um
        // `skala · phasen` (Smith: Schrittweite `ρ·L`). Als Q32.32 geführt kostet jeder Tap eine
        // ganzzahlige Addition und keine Fließkommarechnung (Zeitregister aus Index und Interpolations-
        // faktor, wie bei Smith).
        let schritt = skala * self.phasen as f64;
        let frac = bruchteil_sauber(frac);
        let s = (schritt * Q32) as u64;
        let paare = &*self.halbpaare;
        let (links, rechts) = fenster.split_at_mut(hd);
        // Linker Flügel: Tap `hd − 1 − m` liegt `frac + m` Frames links der Stelle …
        let mut u = (frac * schritt * Q32) as u64;
        for c in links.iter_mut().rev() {
            *c = tabellenwert(paare, u);
            u = u.wrapping_add(s);
        }
        // … rechter Flügel: Tap `hd + m` liegt `1 − frac + m` Frames rechts davon.
        let mut u = ((1.0 - frac) * schritt * Q32) as u64;
        for c in rechts.iter_mut() {
            *c = tabellenwert(paare, u);
            u = u.wrapping_add(s);
        }
        // Die Summe in acht unabhängigen Teilsummen.
        summe_von(fenster)
    }
}

/// 2³²: die Eins des Q32.32-Zeitregisters im gedehnten Pfad.
const Q32: f64 = 4_294_967_296.0;

/// Ein Bruchteil in `[0, 1]`: ein NaN gilt als 0, alles andere wird geklemmt (`f64::clamp` ließe ein
/// NaN stehen). Auch die Bank (`bank.rs`) klemmt ihren Bruchteil so.
#[inline(always)]
pub(super) fn bruchteil_sauber(frac: f64) -> f64 {
    if frac.is_nan() {
        0.0
    } else {
        frac.clamp(0.0, 1.0)
    }
}

/// Die Skala des gedehnten Kerns, geklemmt auf `[`[`SKALA_MIN`]`, 1]`. Ein NaN und ein Wert ≤ 0 gelten
/// als ungedehnt (1): eine ungültige Skala darf nie die teuerste Fensterbreite wählen.
#[inline(always)]
fn skala_sauber(skala: f64) -> f64 {
    if skala > 0.0 {
        skala.clamp(SKALA_MIN, 1.0)
    } else {
        1.0
    }
}

/// Die halbe Fensterbreite einer Stufe bei der Skala `skala` — dieselbe Rechnung wie
/// [`Kern::halb_gedehnt`], ohne den Kern zu kennen: `⌈H / skala⌉`, auf ein Vielfaches von 4 aufgerundet.
/// Wer Blöcke plant (der Schnittspieler: welche Streamblöcke ein Fenster berührt), braucht die Breite
/// vor dem ersten Aufruf des Kerns, und den Bau der Tabelle (die Offlinestufe: rund 100 ms) soll
/// die Planung nicht bezahlen.
pub fn halb_gedehnt_stufe(stufe: Stufe, skala: f64) -> usize {
    let halb = stufe.breite() / 2;
    let skala = skala_sauber(skala);
    if skala >= 1.0 {
        return halb;
    }
    let hd = (halb as f64 / skala).ceil() as usize;
    (2 * hd).next_multiple_of(8) / 2
}

/// Der Kern einer Stufe, einmal je Prozess gebaut und nie freigegeben: Deck, Schnittspieler und Export
/// teilen sich dieselbe Tabelle (die Echtzeitstufe rund 0,5 MB, die Offlinestufe rund 2,7 MB).
///
/// Allokiert beim ersten Aufruf je Stufe — im Steuerpfad (`Deck::neu`, `Quelle::binde_basis`) oder im
/// Renderer-Thread, nie im Audio-Callback.
pub fn kern_fuer(stufe: Stufe) -> Arc<Kern> {
    static ECHTZEIT: OnceLock<Arc<Kern>> = OnceLock::new();
    static OFFLINE: OnceLock<Arc<Kern>> = OnceLock::new();
    let zelle = match stufe {
        Stufe::Echtzeit => &ECHTZEIT,
        Stufe::Offline => &OFFLINE,
    };
    Arc::clone(zelle.get_or_init(|| Arc::new(Kern::neu(stufe))))
}

/// Der Tabellenwert an der Q32.32-Position `u`: Index in den oberen, Interpolationsfaktor in den
/// unteren 32 Bit. Der Index wird gedeckelt — hinter dem Fenster steht ohnehin null.
#[inline(always)]
fn tabellenwert(paare: &[[f32; 2]], u: u64) -> f32 {
    let i = ((u >> 32) as usize).min(paare.len() - 1);
    let eta = (u as u32) as f32 * (1.0 / 4_294_967_296.0);
    let p = paare[i];
    p[0] + eta * p[1]
}

/// Die Summe einer Folge, deren Länge ein Vielfaches von 8 ist (acht Teilsummen, feste Reihenfolge).
#[inline]
fn summe_von(a: &[f32]) -> f32 {
    let mut acc = [0.0f32; 8];
    let (bloecke, _) = a.as_chunks::<8>();
    for x in bloecke {
        for (s, &p) in acc.iter_mut().zip(x) {
            *s += p;
        }
    }
    ((acc[0] + acc[4]) + (acc[1] + acc[5])) + ((acc[2] + acc[6]) + (acc[3] + acc[7]))
}

/// Das Skalarprodukt zweier Folgen, deren Länge ein Vielfaches von 8 ist (die kürzere bestimmt die
/// Länge). Acht unabhängige Summen (vektorisierbar), am Ende in fester Reihenfolge vereinigt: Das
/// Ergebnis hängt nicht davon ab, wie ein Aufrufer seine Blöcke zuschneidet.
#[inline]
pub fn skalarprodukt(a: &[f32], b: &[f32]) -> f32 {
    let mut acc = [0.0f32; 8];
    let (bloecke_a, _) = a.as_chunks::<8>();
    let (bloecke_b, _) = b.as_chunks::<8>();
    for (x, y) in bloecke_a.iter().zip(bloecke_b) {
        for ((s, &p), &q) in acc.iter_mut().zip(x).zip(y) {
            *s += p * q;
        }
    }
    ((acc[0] + acc[4]) + (acc[1] + acc[5])) + ((acc[2] + acc[6]) + (acc[3] + acc[7]))
}

/// Die vier Skalarprodukte des Zeilenpfads: `[a·l, b·l, a·r, b·r]`. Alle vier Folgen gleich lang, ein Vielfaches
/// von 8 — das sichert [`Kern::zeilen_stereo`] zu. Die Fassungen verlassen sich für den Speicher nicht darauf.
type ZeilenVier = unsafe fn(&[f32], &[f32], &[f32], &[f32]) -> [f32; 4];

/// Wählt die Fassung für diese CPU — einmal, beim Bau des Kerns (im Steuerpfad), nie im Callback.
fn zeilen_vier_waehlen() -> ZeilenVier {
    #[cfg(target_arch = "x86_64")]
    {
        if std::is_x86_feature_detected!("avx") {
            zeilen_vier_avx
        } else {
            zeilen_vier_sse
        }
    }
    #[cfg(not(target_arch = "x86_64"))]
    {
        zeilen_vier_skalar_aufruf
    }
}

/// Die Referenz: genau vier Aufrufe von [`skalarprodukt`].
#[cfg(any(test, not(target_arch = "x86_64")))]
fn zeilen_vier_skalar(a: &[f32], b: &[f32], l: &[f32], r: &[f32]) -> [f32; 4] {
    [
        skalarprodukt(a, l),
        skalarprodukt(b, l),
        skalarprodukt(a, r),
        skalarprodukt(b, r),
    ]
}

#[cfg(not(target_arch = "x86_64"))]
unsafe fn zeilen_vier_skalar_aufruf(a: &[f32], b: &[f32], l: &[f32], r: &[f32]) -> [f32; 4] {
    zeilen_vier_skalar(a, b, l, r)
}

/// SSE (x86_64-Basis): je Produkt zwei Register — die Teilsummen 0 bis 3 und 4 bis 7 von [`skalarprodukt`].
#[cfg(target_arch = "x86_64")]
unsafe fn zeilen_vier_sse(a: &[f32], b: &[f32], l: &[f32], r: &[f32]) -> [f32; 4] {
    use std::arch::x86_64::{
        __m128, _mm_add_ps, _mm_loadu_ps, _mm_mul_ps, _mm_setzero_ps, _mm_storeu_ps,
    };
    // SAFETY: `n` ist die kürzeste der vier Längen, auf ein Vielfaches von 8 abgerundet; jede Ladung liest
    // `j..j + 4` mit `j + 8 <= n`, also nie über eine der vier Folgen hinaus — auch wenn ein Aufrufer verschieden
    // lange übergibt. Unausgerichtete Ladungen, keine Ausrichtungsvoraussetzung.
    unsafe {
        let n = a.len().min(b.len()).min(l.len()).min(r.len()) / 8 * 8;
        let mut s = [_mm_setzero_ps(); 8];
        let mut j = 0;
        while j < n {
            let a0 = _mm_loadu_ps(a.as_ptr().add(j));
            let a1 = _mm_loadu_ps(a.as_ptr().add(j + 4));
            let b0 = _mm_loadu_ps(b.as_ptr().add(j));
            let b1 = _mm_loadu_ps(b.as_ptr().add(j + 4));
            let l0 = _mm_loadu_ps(l.as_ptr().add(j));
            let l1 = _mm_loadu_ps(l.as_ptr().add(j + 4));
            let r0 = _mm_loadu_ps(r.as_ptr().add(j));
            let r1 = _mm_loadu_ps(r.as_ptr().add(j + 4));
            s[0] = _mm_add_ps(s[0], _mm_mul_ps(a0, l0));
            s[1] = _mm_add_ps(s[1], _mm_mul_ps(a1, l1));
            s[2] = _mm_add_ps(s[2], _mm_mul_ps(b0, l0));
            s[3] = _mm_add_ps(s[3], _mm_mul_ps(b1, l1));
            s[4] = _mm_add_ps(s[4], _mm_mul_ps(a0, r0));
            s[5] = _mm_add_ps(s[5], _mm_mul_ps(a1, r1));
            s[6] = _mm_add_ps(s[6], _mm_mul_ps(b0, r0));
            s[7] = _mm_add_ps(s[7], _mm_mul_ps(b1, r1));
            j += 8;
        }
        // Teilsumme k plus k + 4, dann ((0 + 1) + (2 + 3)) — die Vereinigung von `skalarprodukt`.
        let vereinige = |lo: __m128, hi: __m128| {
            let mut t = [0.0f32; 4];
            _mm_storeu_ps(t.as_mut_ptr(), _mm_add_ps(lo, hi));
            (t[0] + t[1]) + (t[2] + t[3])
        };
        [
            vereinige(s[0], s[1]),
            vereinige(s[2], s[3]),
            vereinige(s[4], s[5]),
            vereinige(s[6], s[7]),
        ]
    }
}

/// AVX: je Produkt ein Register mit allen acht Teilsummen von [`skalarprodukt`]. Kein FMA (AVX allein bringt es
/// nicht mit, und eine FMA rundete anders), dieselbe Vereinigung — Bit für Bit wie die SSE-Fassung.
#[cfg(target_arch = "x86_64")]
#[target_feature(enable = "avx")]
unsafe fn zeilen_vier_avx(a: &[f32], b: &[f32], l: &[f32], r: &[f32]) -> [f32; 4] {
    use std::arch::x86_64::{
        _mm_add_ps, _mm_storeu_ps, _mm256_add_ps, _mm256_castps256_ps128, _mm256_extractf128_ps,
        _mm256_loadu_ps, _mm256_mul_ps, _mm256_setzero_ps,
    };
    // SAFETY: Nur nach der Prüfung auf AVX gewählt (`zeilen_vier_waehlen`). `n` ist die kürzeste der vier Längen,
    // auf ein Vielfaches von 8 abgerundet; jede Ladung liest `j..j + 8` mit `j + 8 <= n`, also nie über eine der
    // vier Folgen hinaus.
    unsafe {
        let n = a.len().min(b.len()).min(l.len()).min(r.len()) / 8 * 8;
        let mut al = _mm256_setzero_ps();
        let mut bl = _mm256_setzero_ps();
        let mut ar = _mm256_setzero_ps();
        let mut br = _mm256_setzero_ps();
        let mut j = 0;
        while j < n {
            let aa = _mm256_loadu_ps(a.as_ptr().add(j));
            let bb = _mm256_loadu_ps(b.as_ptr().add(j));
            let ll = _mm256_loadu_ps(l.as_ptr().add(j));
            let rr = _mm256_loadu_ps(r.as_ptr().add(j));
            al = _mm256_add_ps(al, _mm256_mul_ps(aa, ll));
            bl = _mm256_add_ps(bl, _mm256_mul_ps(bb, ll));
            ar = _mm256_add_ps(ar, _mm256_mul_ps(aa, rr));
            br = _mm256_add_ps(br, _mm256_mul_ps(bb, rr));
            j += 8;
        }
        // Ohne Closure: Eine Closure erbte die AVX-Freigabe dieser Funktion nicht sicher.
        let mut t = [[0.0f32; 4]; 4];
        for (ziel, x) in t.iter_mut().zip([al, bl, ar, br]) {
            _mm_storeu_ps(
                ziel.as_mut_ptr(),
                _mm_add_ps(_mm256_castps256_ps128(x), _mm256_extractf128_ps::<1>(x)),
            );
        }
        [
            (t[0][0] + t[0][1]) + (t[0][2] + t[0][3]),
            (t[1][0] + t[1][1]) + (t[1][2] + t[1][3]),
            (t[2][0] + t[2][1]) + (t[2][2] + t[2][3]),
            (t[3][0] + t[3][1]) + (t[3][2] + t[3][3]),
        ]
    }
}

/// Der größte gemeinsame Teiler.
fn ggt(mut a: u64, mut b: u64) -> u64 {
    while b != 0 {
        (a, b) = (b, a % b);
    }
    a
}

/// Wie viele Ausgabeframes ein Strom von `frames_ein` Frames bei `von` → `nach` Hz ergibt:
/// `⌈frames_ein · nach / von⌉` — genau die Zahl der Ausgabeframes `k` mit `k · von/nach < frames_ein`.
///
/// Gleiche und ungültige Raten (eine ist null) reichen durch — so entscheidet es auch
/// [`Wandler::fuer_raten`]: Die Länge ist dann die der Eingabe.
pub fn ausgabelaenge(von: u32, nach: u32, frames_ein: u64) -> u64 {
    if von == 0 || nach == 0 || von == nach {
        return frames_ein;
    }
    let zaehler = u128::from(frames_ein) * u128::from(nach);
    zaehler.div_ceil(u128::from(von)) as u64
}

// ── Die exakte Bank ─────────────────────────────────────────────────────────────────

/// Die Polyphasenbank eines rationalen Verhältnisses: `phasen` Zeilen zu je `breite` Koeffizienten.
#[derive(Debug)]
struct Bank {
    zeilen: Box<[f32]>,
    breite: usize,
    halb: usize,
    /// `b`: die Zahl der Phasen; der Schritt `a/b` Eingangsframes je Ausgabeframe.
    phasen: u64,
    schritt_ganz: u64,
    schritt_rest: u64,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Modus {
    Durchreichen,
    Fest,
    Variabel,
}

/// Der Wandler eines Stroms: `kanaele` verschachtelte Kanäle, beliebige Blockgrößen, Zustand über
/// Blockgrenzen ohne Sprung.
#[derive(Debug)]
pub struct Wandler {
    kern: Arc<Kern>,
    kanaele: usize,
    modus: Modus,
    bank: Option<Bank>,
    /// Ein Ring je Kanal, doppelt geschrieben: `ring[kanal · 2·kap + (m mod kap)]` und `… + kap`.
    ring: Box<[f32]>,
    kap: usize,
    n_ein: u64,
    /// Die ganze Stelle der nächsten Ausgabe in Eingangsframes (`⌊t⌋`) …
    ganz: i64,
    /// … und ihr Bruchteil: fest als Zähler in `[0, phasen)`, variabel als `f64`.
    zaehler: u64,
    frac: f64,
    /// Die halbe Fensterbreite der nächsten Ausgabe: der Vorlauf in Eingangsframes.
    vorlauf: usize,
    /// Variabel: Frames je Ausgabeframe, die Grenzen dafür, die Schwelle der Dehnung und die Skala.
    schritt: f64,
    schritt_max: f64,
    schwelle: f64,
    skala: f64,
    /// Variabel, gedehnt: die Koeffizienten der aktuellen Ausgabe (für alle Kanäle).
    koeff: Box<[f32]>,
    /// Gesetzt von [`Wandler::abschliessen`]: die Zahl der echten Eingangsframes.
    ende: Option<u64>,
}

impl Wandler {
    /// Ein Wandler für das feste Verhältnis `von` → `nach` Hz. Gleiche Raten: bitgleiches
    /// Durchreichen. Sonst die exakte Bank — oder, wenn sie [`BANK_MAX_ZAHLEN`] überschritte, ein
    /// variabler Wandler mit dem exakten Schritt `von/nach` und voller Dehnung (der feste Fall
    /// gilt streng).
    pub fn fuer_raten(kern: Arc<Kern>, kanaele: usize, von: u32, nach: u32) -> Self {
        let kanaele = kanaele.max(1);
        if von == 0 || nach == 0 || von == nach {
            return Self::geruest(kern, kanaele, Modus::Durchreichen, 0, None);
        }
        let g = ggt(u64::from(von), u64::from(nach));
        let a = u64::from(von) / g;
        let b = u64::from(nach) / g;
        // Geklemmt wie überall ([`SKALA_MIN`]): Ein Verhältnis über 64 : 1 dehnt nicht weiter.
        let skala = skala_sauber(b as f64 / a as f64);
        let halb = kern.halb_gedehnt(skala);
        let breite = 2 * halb;
        if (b as usize).saturating_mul(breite) > BANK_MAX_ZAHLEN {
            let hoerband = f64::from(nach) / 2.0;
            return Self::variabel(
                kern,
                kanaele,
                nach,
                f64::from(von) / f64::from(nach),
                SCHRITT_MAX,
                hoerband,
            );
        }
        let mut zeilen = vec![0.0f32; b as usize * breite];
        for (rho, zeile) in zeilen.chunks_exact_mut(breite).enumerate() {
            kern.zeile_berechnen(rho as f64 / b as f64, skala, zeile);
        }
        let bank = Bank {
            zeilen: zeilen.into_boxed_slice(),
            breite,
            halb,
            phasen: b,
            schritt_ganz: a / b,
            schritt_rest: a % b,
        };
        let mut w = Self::geruest(
            kern,
            kanaele,
            Modus::Fest,
            breite + RING_RESERVE,
            Some(bank),
        );
        w.vorlauf = halb;
        w
    }

    /// Ein variabler Wandler für ein Gerät mit `ziel_rate` Hz: `schritt` Eingangsframes je
    /// Ausgabeframe (Quellrate · Tempo / Zielrate), später mit [`Wandler::setze_schritt`]
    /// veränderbar bis höchstens `schritt_max` (bestimmt die Größe von Ring und Koeffizienten).
    /// Allokiert.
    pub fn variabel(
        kern: Arc<Kern>,
        kanaele: usize,
        ziel_rate: u32,
        schritt: f64,
        schritt_max: f64,
        hoerband_hz: f64,
    ) -> Self {
        let kanaele = kanaele.max(1);
        let schritt_max = if schritt_max.is_finite() {
            schritt_max.clamp(1.0, SCHRITT_MAX)
        } else {
            1.0
        };
        let schwelle = schwelle(ziel_rate, hoerband_hz);
        let skala_min = if schritt_max > schwelle {
            schwelle / schritt_max
        } else {
            1.0
        };
        let hd_max = kern.halb_gedehnt(skala_min);
        let kap = 2 * hd_max + RING_RESERVE;
        let mut w = Self::geruest(kern, kanaele, Modus::Variabel, kap, None);
        w.koeff = vec![0.0; 2 * hd_max].into_boxed_slice();
        w.schritt_max = schritt_max;
        w.schwelle = schwelle;
        w.setze_schritt(schritt);
        w
    }

    fn geruest(
        kern: Arc<Kern>,
        kanaele: usize,
        modus: Modus,
        kap: usize,
        bank: Option<Bank>,
    ) -> Self {
        let halb = kern.halb();
        let kap = kap.max(1);
        Self {
            kern,
            kanaele,
            modus,
            bank,
            ring: vec![0.0; kanaele * 2 * kap].into_boxed_slice(),
            kap,
            n_ein: 0,
            ganz: 0,
            zaehler: 0,
            frac: 0.0,
            vorlauf: halb,
            schritt: 1.0,
            schritt_max: 1.0,
            schwelle: 1.0,
            skala: 1.0,
            koeff: Box::default(),
            ende: None,
        }
    }

    pub fn kanaele(&self) -> usize {
        self.kanaele
    }

    pub fn kern(&self) -> &Arc<Kern> {
        &self.kern
    }

    /// Ob der Wandler die Frames nur durchreicht (gleiche Raten).
    pub fn reicht_durch(&self) -> bool {
        self.modus == Modus::Durchreichen
    }

    /// Die Skala des Kerns: 1 ungedehnt, darunter gedehnt (nur variabel; fest und durchgereicht
    /// melden 1 — die Dehnung der festen Bank steckt in ihren Zeilen).
    pub fn skala(&self) -> f64 {
        self.skala
    }

    /// Ob der variable Wandler gerade mit gedehntem Kern rechnet (der teure Pfad).
    pub fn gedehnt(&self) -> bool {
        self.modus == Modus::Variabel && self.skala < 1.0
    }

    /// Wie viele Eingangsframes der Wandler vor dem ersten Ausgabeframe braucht — die Latenz des
    /// Stroms. Die Ausgabe ist trotzdem zeitrichtig (Ausgabeframe `k` = Signal bei `k·a/b`).
    pub fn vorlauf_frames(&self) -> usize {
        match self.modus {
            Modus::Durchreichen => 0,
            Modus::Fest | Modus::Variabel => self.vorlauf,
        }
    }

    /// Setzt die Schrittweite eines variablen Wandlers (Frames je Ausgabeframe). Ein nicht
    /// endlicher oder nicht positiver Wert lässt sie stehen; sonst wird sie auf `[1/64,
    /// schritt_max]` geklemmt. Das Zeitregister läuft stetig weiter — kein Sprung.
    pub fn setze_schritt(&mut self, schritt: f64) {
        if self.modus != Modus::Variabel || !schritt.is_finite() || schritt <= 0.0 {
            return;
        }
        self.schritt = schritt.clamp(SCHRITT_MIN, self.schritt_max);
        self.skala = if self.schritt > self.schwelle {
            self.schwelle / self.schritt
        } else {
            1.0
        };
        self.vorlauf = self.kern.halb_gedehnt(self.skala);
    }

    /// Beginnt von vorn: Ring leer, Zeit null. Kein Allokieren.
    pub fn zuruecksetzen(&mut self) {
        self.ring.fill(0.0);
        self.n_ein = 0;
        self.ganz = 0;
        self.zaehler = 0;
        self.frac = 0.0;
        self.ende = None;
    }

    /// Ob schon alle Eingangsframes da sind, die der nächste Ausgabeframe braucht.
    #[inline]
    fn kann_erzeugen(&self) -> bool {
        self.ganz + (self.vorlauf as i64) < self.n_ein as i64
    }

    /// Das Fenster von `len` Frames ab dem absoluten Eingangsindex `start` für einen Kanal. Ein
    /// Index vor dem Anfang des Stroms liest die Stille, mit der der Ring beginnt.
    #[inline]
    fn fenster(&self, kanal: usize, start: i64, len: usize) -> &[f32] {
        let slot = start.rem_euclid(self.kap as i64) as usize;
        let basis = kanal * 2 * self.kap;
        self.ring
            .get(basis + slot..basis + slot + len)
            .unwrap_or(&[])
    }

    /// Nimmt einen Eingangsframe auf (`kanaele` Werte).
    #[inline]
    fn schiebe(&mut self, frame: &[f32]) {
        let slot = (self.n_ein % self.kap as u64) as usize;
        for (kanal, &v) in frame.iter().enumerate() {
            let basis = kanal * 2 * self.kap;
            self.ring[basis + slot] = v;
            self.ring[basis + slot + self.kap] = v;
        }
        self.n_ein += 1;
    }

    /// Nimmt einen Frame Stille auf.
    #[inline]
    fn schiebe_stille(&mut self) {
        let slot = (self.n_ein % self.kap as u64) as usize;
        for kanal in 0..self.kanaele {
            let basis = kanal * 2 * self.kap;
            self.ring[basis + slot] = 0.0;
            self.ring[basis + slot + self.kap] = 0.0;
        }
        self.n_ein += 1;
    }

    /// Rechnet einen Ausgabeframe (`kanaele` Werte) und rückt das Zeitregister vor.
    #[inline]
    fn erzeuge(&mut self, aus: &mut [f32]) {
        match self.modus {
            Modus::Durchreichen => {}
            Modus::Fest => {
                if let Some(bank) = &self.bank {
                    let start = self.ganz - bank.halb as i64 + 1;
                    let zeile = &bank.zeilen[self.zaehler as usize * bank.breite..][..bank.breite];
                    for (kanal, o) in aus.iter_mut().enumerate() {
                        *o = skalarprodukt(zeile, self.fenster(kanal, start, bank.breite));
                    }
                }
                self.weiter_fest();
            }
            Modus::Variabel => {
                let hd = self.vorlauf;
                let start = self.ganz - hd as i64 + 1;
                let len = 2 * hd;
                if self.skala >= 1.0 {
                    for (kanal, o) in aus.iter_mut().enumerate() {
                        *o = self.kern.zeilen(self.fenster(kanal, start, len), self.frac);
                    }
                } else {
                    // Die Koeffizienten einmal für alle Kanäle, dann je Kanal ein Skalarprodukt.
                    let summe =
                        self.kern
                            .koeffizienten(self.frac, self.skala, &mut self.koeff[..len]);
                    let inv = if summe.abs() > 1e-12 {
                        1.0 / summe
                    } else {
                        0.0
                    };
                    for (kanal, o) in aus.iter_mut().enumerate() {
                        *o = skalarprodukt(&self.koeff[..len], self.fenster(kanal, start, len))
                            * inv;
                    }
                }
                self.frac += self.schritt;
                let k = self.frac.floor();
                self.ganz += k as i64;
                self.frac -= k;
            }
        }
    }

    #[inline]
    fn weiter_fest(&mut self) {
        let Some(bank) = &self.bank else { return };
        let (b, ganz, rest) = (bank.phasen, bank.schritt_ganz, bank.schritt_rest);
        self.ganz += ganz as i64;
        self.zaehler += rest;
        if self.zaehler >= b {
            self.zaehler -= b;
            self.ganz += 1;
        }
    }

    /// Verarbeitet verschachtelte Frames: liest aus `ein`, schreibt nach `aus`, und gibt `(verbrauchte
    /// Eingangsframes, erzeugte Ausgabeframes)` zurück. Die Arbeit hört auf, wenn der Eingang
    /// verbraucht oder der Ausgang voll ist — wer noch Eingang übrig hat, ruft mit dem Rest und
    /// einem leeren Ausgang erneut. Nach [`Wandler::abschliessen`] nimmt er nichts mehr an und gibt
    /// `(0, 0)` zurück.
    pub fn verarbeite(&mut self, ein: &[f32], aus: &mut [f32]) -> (usize, usize) {
        let k = self.kanaele;
        let ein_frames = ein.len() / k;
        let aus_frames = aus.len() / k;
        if self.ende.is_some() {
            // Der Strom ist abgeschlossen (`abschliessen`): kein Eingang mehr, bis `zuruecksetzen`
            // neu beginnt — die Stille am Ende gehört nicht dem nächsten Strom, und ein
            // durchgereichter Strom hat ebenso ein Ende wie ein gewandelter.
            return (0, 0);
        }
        if self.modus == Modus::Durchreichen {
            let n = ein_frames.min(aus_frames);
            aus[..n * k].copy_from_slice(&ein[..n * k]);
            self.n_ein += n as u64;
            return (n, n);
        }
        let mut verbraucht = 0;
        let mut erzeugt = 0;
        loop {
            if self.kann_erzeugen() {
                if erzeugt == aus_frames {
                    break;
                }
                self.erzeuge(&mut aus[erzeugt * k..(erzeugt + 1) * k]);
                erzeugt += 1;
            } else if verbraucht < ein_frames {
                self.schiebe(&ein[verbraucht * k..(verbraucht + 1) * k]);
                verbraucht += 1;
            } else {
                break;
            }
        }
        (verbraucht, erzeugt)
    }

    /// Das Ende des Stroms: schiebt Stille nach, bis jeder Ausgabeframe, dessen Stelle noch im
    /// Signal liegt, erzeugt ist. Gibt die Zahl der erzeugten Frames zurück; ist `aus` zu klein, ruft
    /// man mit neuem Platz erneut — der Wandler merkt sich das Ende. Danach nimmt er keinen Eingang
    /// mehr an, bis [`Wandler::zuruecksetzen`] ihn neu beginnt.
    pub fn abschliessen(&mut self, aus: &mut [f32]) -> usize {
        if self.modus == Modus::Durchreichen {
            self.ende.get_or_insert(self.n_ein);
            return 0;
        }
        let k = self.kanaele;
        let aus_frames = aus.len() / k;
        let ende = *self.ende.get_or_insert(self.n_ein);
        let mut erzeugt = 0;
        while self.ganz < ende as i64 {
            if self.kann_erzeugen() {
                if erzeugt == aus_frames {
                    break;
                }
                self.erzeuge(&mut aus[erzeugt * k..(erzeugt + 1) * k]);
                erzeugt += 1;
            } else {
                self.schiebe_stille();
            }
        }
        erzeugt
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::haufenzaehler;
    use std::sync::OnceLock;

    fn echtzeit() -> Arc<Kern> {
        static K: OnceLock<Arc<Kern>> = OnceLock::new();
        Arc::clone(K.get_or_init(|| Arc::new(Kern::neu(Stufe::Echtzeit))))
    }

    fn offline() -> Arc<Kern> {
        static K: OnceLock<Arc<Kern>> = OnceLock::new();
        Arc::clone(K.get_or_init(|| Arc::new(Kern::neu(Stufe::Offline))))
    }

    /// Ein fester Zufallsstrom für Rauschen (SplitMix64) — ohne Abhängigkeit, derselbe bei jedem Lauf.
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

    /// Ein Sinus bei f Zyklen je Eingangsframe, `n` Frames, Amplitude 0,5, Phase `phi`.
    fn sinus(n: usize, f: f64, phi: f64) -> Vec<f32> {
        (0..n)
            .map(|i| (0.5 * (2.0 * PI * f * i as f64 + phi).sin()) as f32)
            .collect()
    }

    /// Der Wert eines Kanals im gedehnten Pfad, über die Koeffizienten (nur Tests allokieren).
    fn gedehnt(kern: &Kern, fenster: &[f32], frac: f64, skala: f64) -> f32 {
        let mut koeff = vec![0.0f32; 2 * kern.halb_gedehnt(skala)];
        let summe = kern.koeffizienten(frac, skala, &mut koeff);
        skalarprodukt(&koeff, fenster) / summe
    }

    // ── Entwurf ─────────────────────────────────────────────────────────────────────

    /// Tafelwerte der Besselfunktion (Abramowitz/Stegun, Tabelle 9.8), mit 50 Stellen nachgerechnet.
    #[test]
    fn bessel_i0_trifft_die_tafelwerte() {
        for (x, soll) in [
            (0.0, 1.0),
            (1.0, 1.266_065_877_752_008_4),
            (2.0, 2.279_585_302_336_067_3),
            (5.0, 27.239_871_823_604_446),
            (10.0, 2_815.716_628_466_254_4),
        ] {
            let ist = bessel_i0(x);
            assert!(
                ((ist - soll) / soll).abs() < 1e-14,
                "I0({x}) = {ist}, erwartet {soll}"
            );
        }
    }

    /// Die Entwurfsformeln stehen wörtlich in der Literatur (Kaiser; Oppenheim/Schafer): Beta für
    /// 90 dB ist 0,1102 · 81,3; für 40 dB die Wurzelformel; die Dämpfung aus der Breite ist die
    /// Umkehrung der Längenformel.
    #[test]
    fn die_entwurfsformeln_sind_die_der_literatur() {
        assert!((kaiser_beta(90.0) - 8.959_26).abs() < 1e-5);
        let b40 = 0.5842 * 19.0f64.powf(0.4) + 0.07886 * 19.0;
        assert!((kaiser_beta(40.0) - b40).abs() < 1e-12);
        assert_eq!(kaiser_beta(10.0), 0.0);
        // N − 1 = (A − 7,95) / (2,285 · Δω)
        let a = kaiser_daempfung_db(120);
        let n_minus_1 = (a - 7.95) / (2.285 * 2.0 * PI * 0.05);
        assert!((n_minus_1 - 119.0).abs() < 1e-9);
    }

    #[test]
    fn die_stufen_tragen_den_entworfenen_kern() {
        for (stufe, a, beta) in [
            (Stufe::Echtzeit, 93.37, 9.331),
            (Stufe::Offline, 122.09, 12.495),
        ] {
            assert_eq!(
                stufe.breite() % 8,
                0,
                "{}: Breite kein Vielfaches von 8",
                stufe.name()
            );
            let ist = kaiser_daempfung_db(stufe.breite());
            assert!((ist - a).abs() < 0.01, "{}: A = {ist}", stufe.name());
            let kern = if stufe == Stufe::Echtzeit {
                echtzeit()
            } else {
                offline()
            };
            assert!((kern.beta() - beta).abs() < 0.001, "{}: β", stufe.name());
            assert_eq!(kern.stufe(), stufe);
        }
    }

    #[test]
    fn die_schwelle_liegt_dort_wo_das_tiefste_faltprodukt_20_khz_erreicht() {
        for (rate, soll) in [
            (48_000u32, 1.166_666_7),
            (44_100, 1.092_970_5),
            (96_000, 1.583_333_3),
        ] {
            let s = schwelle(rate, HOERBAND_HZ);
            assert!((s - soll).abs() < 1e-6, "{rate}: {s}");
            let tiefstes = f64::from(rate) * (1.0 - s / 2.0);
            assert!((tiefstes - HOERBAND_HZ).abs() < 1e-6, "{rate}: {tiefstes}");
        }
        // Ein Gerät unter 40 kHz hat sein ganzes Band im Hörbereich: nie unter 1 (volle Dehnung).
        assert_eq!(schwelle(22_050, HOERBAND_HZ), 1.0);
        assert_eq!(schwelle(48_000, 24_000.0), 1.0);
        assert_eq!(schwelle(0, HOERBAND_HZ), 1.0);
        assert_eq!(schwelle(48_000, f64::NAN), 1.0);
    }

    // ── Der Kern ────────────────────────────────────────────────────────────────────

    /// Jede Zeile hat die Gleichspannungsverstärkung 1 — und die Zeilen sind gespiegelt: `k` und
    /// `L − k` sind dasselbe Fenster rückwärts (der Prototyp ist gerade), bitgleich.
    #[test]
    fn jede_zeile_hat_die_summe_eins_und_die_zeilen_sind_gespiegelt() {
        let kern = echtzeit();
        let w = kern.breite();
        let l = kern.phasen;
        for k in (0..=l).step_by(7).chain([l]) {
            let zeile = &kern.zeilen[k * w..(k + 1) * w];
            let summe: f64 = zeile.iter().map(|&x| f64::from(x)).sum();
            assert!((summe - 1.0).abs() < 2e-7, "Zeile {k}: Summe {summe}");
            let gespiegelt = &kern.zeilen[(l - k) * w..(l - k + 1) * w];
            for j in 0..w {
                assert_eq!(
                    zeile[j].to_bits(),
                    gespiegelt[w - 1 - j].to_bits(),
                    "Zeile {k} gegen {} bei Tap {j}",
                    l - k
                );
            }
        }
    }

    /// Der Frequenzgang des Prototyps, als Riemann-Summe über die Tabelle (gerader Kern):
    /// `H(f) = Σ h(i/L) · cos(2π f i/L) / L`. `f` in Zyklen je Eingangsframe (0,5 = Nyquist).
    fn frequenzgang(kern: &Kern, f: f64, schritt: usize) -> f64 {
        let l = kern.phasen as f64;
        let mut s = f64::from(kern.halbpaare[0][0]);
        for i in (schritt..kern.halb * kern.phasen + 1).step_by(schritt) {
            s += 2.0 * f64::from(kern.halbpaare[i][0]) * (2.0 * PI * f * i as f64 / l).cos();
        }
        s * schritt as f64 / l
    }

    fn db(x: f64) -> f64 {
        20.0 * x.abs().max(1e-30).log10()
    }

    /// Der Entwurf hält, was er verspricht: Durchlass bis 0,9 Nyquist auf ±0,01 dB (Grenze 0,1
    /// dB), Halbwertspunkt bei 0,475, Sperrbereich ab Nyquist besser als die entworfene Dämpfung. Am
    /// Frequenzgang des Kerns gemessen, nicht an der Formel.
    #[test]
    fn die_stufen_halten_durchlass_und_sperrbereich() {
        for (kern, grenze_db, schritt) in [(echtzeit(), 92.0, 1usize), (offline(), 120.0, 4)] {
            let name = kern.stufe().name();
            // Durchlass 0 … 0,45.
            let schlimmster = (0..=90)
                .map(|i| db(frequenzgang(&kern, f64::from(i) * 0.005, schritt)).abs())
                .fold(0.0, f64::max);
            assert!(schlimmster < 0.01, "{name}: Durchlass ±{schlimmster:.5} dB");
            // Halbwertspunkt.
            let mitte = db(frequenzgang(&kern, GRENZE, schritt));
            assert!(
                (mitte + 6.02).abs() < 0.05,
                "{name}: bei 0,475 {mitte:.2} dB"
            );
            // Sperrbereich: fein im Übergang (die Seitenzipfel sind schmal), grob dahinter.
            let mut schlechtester = f64::NEG_INFINITY;
            let fein = (0..400).map(|i| 0.5 + f64::from(i) * 0.0005);
            let mittel = (0..260).map(|i| 0.7 + f64::from(i) * 0.005);
            let grob = (0..40).map(|i| 2.0 + f64::from(i) * 0.1);
            for f in fein.chain(mittel).chain(grob) {
                schlechtester = schlechtester.max(db(frequenzgang(&kern, f, schritt)));
            }
            assert!(
                schlechtester < -grenze_db,
                "{name}: Sperrbereich nur {:.2} dB",
                -schlechtester
            );
        }
    }

    #[test]
    fn zeilen_stereo_rechnet_bitgleich_wie_zweimal_zeilen() {
        let gleich = |a: f32, b: f32| (a.is_nan() && b.is_nan()) || a.to_bits() == b.to_bits();
        let mut geprueft = 0usize;
        for kern in [echtzeit(), offline()] {
            let w = kern.breite();
            for seed in 0..40u64 {
                let links = rauschen(w + 8, 100 + seed);
                let rechts = rauschen(w + 8, 900 + seed);
                let bruch = rauschen(64, 7 + seed);
                let mut fracs: Vec<f64> = bruch.iter().map(|b| f64::from(b.abs())).collect();
                fracs.extend([
                    0.0,
                    -0.0,
                    1.0,
                    0.999_999_999,
                    1.5,
                    -0.25,
                    f64::NAN,
                    147.0 / 160.0,
                ]);
                for frac in fracs {
                    for laenge in [w, w + 8, w - 8] {
                        let (l, r) = (&links[..laenge], &rechts[..laenge]);
                        let (a, b) = kern.zeilen_stereo(l, r, frac);
                        assert!(gleich(a, kern.zeilen(l, frac)), "links w={w} frac={frac}");
                        assert!(gleich(b, kern.zeilen(r, frac)), "rechts w={w} frac={frac}");
                        geprueft += 1;
                    }
                }
                // Jede Fassung, die diese Maschine ausführen kann, gegen die Referenz.
                #[cfg(target_arch = "x86_64")]
                {
                    let za = &kern.zeilen[3 * w..4 * w];
                    let zb = &kern.zeilen[4 * w..5 * w];
                    let soll = zeilen_vier_skalar(za, zb, &links[..w], &rechts[..w]);
                    // SAFETY: vier Folgen der Länge w, ein Vielfaches von 8; AVX nur nach der Prüfung.
                    let sse = unsafe { zeilen_vier_sse(za, zb, &links[..w], &rechts[..w]) };
                    for k in 0..4 {
                        assert!(gleich(soll[k], sse[k]), "SSE Produkt {k}");
                    }
                    if std::is_x86_feature_detected!("avx") {
                        let avx = unsafe { zeilen_vier_avx(za, zb, &links[..w], &rechts[..w]) };
                        for k in 0..4 {
                            assert!(gleich(soll[k], avx[k]), "AVX Produkt {k}");
                        }
                    }
                }
            }
        }
        assert_eq!(geprueft, 2 * 40 * 72 * 3);
    }

    /// Die Kontrolle dazu: Der Bitvergleich findet eine andere Summationsfolge (eine einzige laufende Summe
    /// statt acht Teilsummen) — sie liegt nur Rundungen daneben, und genau die muss er sehen. Fände er sie
    /// nicht, wäre „bitgleich“ oben kein Beleg.
    #[test]
    fn zeilen_vier_vergleich_findet_eine_andere_summationsfolge() {
        let kern = echtzeit();
        let w = kern.breite();
        let mut abweichend = 0;
        for seed in 0..50u64 {
            let a = rauschen(w, 3_000 + seed);
            let l = rauschen(w, 5_000 + seed);
            let acht = skalarprodukt(&a, &l);
            let eine: f32 = a.iter().zip(&l).fold(0.0, |s, (x, y)| s + x * y);
            assert!((acht - eine).abs() < 1e-4, "dieselbe Groesse");
            abweichend += usize::from(acht.to_bits() != eine.to_bits());
        }
        assert!(
            abweichend > 10,
            "nur {abweichend} von 50 unterscheiden sich"
        );
    }

    /// Der zweite Rückfall von `zeilen_stereo` gibt Stille, keinen Panic. Erreichbar ist er nur, wenn die Tabelle
    /// kürzer ist als `(phasen + 1) · breite` — hier wird diese Invariante absichtlich gebrochen: Die letzte Zeile
    /// fehlt. Ein Bruchteil kurz vor 1 braucht die Zeilen `phasen − 1` und `phasen`.
    #[test]
    fn zeilen_stereo_gibt_bei_gebrochener_tabelle_stille_statt_panik() {
        let mut kern = Kern::neu(Stufe::Echtzeit);
        let w = kern.breite();
        let ohne_letzte_zeile = kern.zeilen[..kern.phasen * w].to_vec();
        kern.zeilen = ohne_letzte_zeile.into_boxed_slice();
        let fenster = rauschen(w, 77);
        assert_eq!(
            kern.zeilen_stereo(&fenster, &fenster, 0.999_999),
            (0.0, 0.0)
        );
        assert_eq!(kern.zeilen_stereo(&fenster, &fenster, 1.0), (0.0, 0.0));
        let (links, rechts) = kern.zeilen_stereo(&fenster, &fenster, 0.25);
        assert!(
            links != 0.0 && links.to_bits() == rechts.to_bits(),
            "Kontrolle: mit beiden Zeilen wird gerechnet ({links}, {rechts})"
        );
    }

    /// Die Vierfach-Skalarprodukte lesen nie über die kürzeste Folge hinaus. Hier liegt hinter der kurzen Folge
    /// noch Rauschen aus demselben Vektor.
    #[cfg(target_arch = "x86_64")]
    #[test]
    fn zeilen_vier_lesen_nur_die_gemeinsame_laenge() {
        let kern = echtzeit();
        let w = kern.breite();
        let za = &kern.zeilen[3 * w..4 * w];
        let zb = &kern.zeilen[4 * w..5 * w];
        let links = rauschen(w + 8, 41);
        let rechts = rauschen(w + 8, 43);
        let kurz = w - 8;
        let soll = zeilen_vier_skalar(&za[..kurz], &zb[..kurz], &links[..kurz], &rechts[..kurz]);
        // SAFETY: SSE gehört zur x86_64-Basis; die Fassung liest nur die gemeinsame Länge der vier Folgen.
        let sse = unsafe { zeilen_vier_sse(za, zb, &links[..kurz], &rechts[..w]) };
        for k in 0..4 {
            assert_eq!(soll[k].to_bits(), sse[k].to_bits(), "SSE Produkt {k}");
        }
        if std::is_x86_feature_detected!("avx") {
            // SAFETY: AVX ist eben geprüft; die Fassung liest nur die gemeinsame Länge.
            let avx = unsafe { zeilen_vier_avx(za, zb, &links[..kurz], &rechts[..w]) };
            for k in 0..4 {
                assert_eq!(soll[k].to_bits(), avx[k].to_bits(), "AVX Produkt {k}");
            }
        }
    }

    /// Der Zeilenpfad trifft den exakten Wert: Die lineare Interpolation zwischen den Zeilen hat
    /// höchstens den Tabellenfehler (Smith: `π²/(24 L²)` je Koeffizient).
    #[test]
    fn die_zeileninterpolation_trifft_den_exakten_wert() {
        for (kern, grenze) in [(echtzeit(), 1e-5f64), (offline(), 5e-7)] {
            let w = kern.breite();
            let eingang = rauschen(w, 11);
            let mut schlimmster = 0.0f64;
            let mut zufall = rauschen(200, 5).into_iter();
            for _ in 0..100 {
                let frac = f64::from(zufall.next().unwrap_or(0.0)).abs() * 1.99;
                let frac = frac.fract();
                let ist = f64::from(kern.zeilen(&eingang, frac));
                // Exakt: der Prototyp an jedem Tap, auf die Summe 1 normiert.
                let werte: Vec<f64> = (0..w)
                    .map(|j| kern.prototyp(j as f64 - (w / 2) as f64 + 1.0 - frac))
                    .collect();
                let summe: f64 = werte.iter().sum();
                let soll: f64 = werte
                    .iter()
                    .zip(&eingang)
                    .map(|(c, &x)| c / summe * f64::from(x))
                    .sum();
                schlimmster = schlimmster.max((ist - soll).abs());
            }
            assert!(
                schlimmster < grenze,
                "{}: größter Fehler {schlimmster:.2e}",
                kern.stufe().name()
            );
        }
    }

    /// Der gedehnte Pfad mit Skala 1 ist derselbe Kern wie der Zeilenpfad (beide nähern denselben
    /// Prototyp; sie unterscheiden sich um den Tabellenfehler).
    #[test]
    fn gedehnt_mit_skala_eins_ist_der_zeilenpfad() {
        let kern = echtzeit();
        let w = kern.breite();
        let eingang = rauschen(w, 3);
        for frac in [0.0, 0.1, 0.37, 0.5, 0.93] {
            let a = kern.zeilen(&eingang, frac);
            let b = gedehnt(&kern, &eingang, frac, 1.0);
            assert!((a - b).abs() < 2e-5, "frac {frac}: {a} gegen {b}");
        }
    }

    /// Die Dehnung verlegt den Sperrbereich: Ein Sinus über der gedehnten Grenze (`0,5 · skala`) wird
    /// gedämpft, einer unter dem gedehnten Durchlass (`0,45 · skala`) nicht. Gemessen als Amplitude der
    /// Antwort an einer Stelle: zwei Eingänge um eine Viertelperiode versetzt ergeben
    /// `√(a² + b²)`, unabhängig davon, wo auf der Welle die Stelle liegt.
    #[test]
    fn der_gedehnte_kern_daempft_ueber_seiner_skalierten_grenze() {
        let kern = echtzeit();
        let skala = 0.8;
        let n = 2 * kern.halb_gedehnt(skala);
        let antwort = |f: f64| -> f64 {
            let a = f64::from(gedehnt(&kern, &sinus(n, f, 0.0), 0.37, skala));
            let b = f64::from(gedehnt(&kern, &sinus(n, f, PI / 2.0), 0.37, skala));
            (a * a + b * b).sqrt() / 0.5
        };
        // Darunter (0,3 < 0,45 · 0,8 = 0,36): voller Pegel; darüber (0,45 > 0,5 · 0,8 = 0,4): fast nichts.
        let unten = antwort(0.3);
        let oben = antwort(0.45);
        assert!((unten - 1.0).abs() < 0.01, "unter der Grenze {unten:.4}");
        assert!(oben < 1e-3, "über der Grenze noch {oben:.2e}");
    }

    /// Ein zu kurzes Fenster gibt keinen Panic, sondern einen Wert aus dem, was da ist.
    #[test]
    fn ein_zu_kurzes_fenster_panikt_nicht() {
        let kern = echtzeit();
        let mut klein = [0.0f32; 3];
        assert_eq!(kern.koeffizienten(0.3, 0.5, &mut klein), 0.0);
        let _ = kern.zeilen(&[0.5; 3], 0.3);
        let _ = kern.zeilen(&[], 0.999_999_999);
        let mut gross = vec![0.0f32; 400];
        let _ = kern.koeffizienten(f64::NAN, 0.5, &mut gross);
        let _ = kern.koeffizienten(0.5, f64::NAN, &mut gross);
        let _ = kern.koeffizienten(0.5, -1.0, &mut gross);
    }

    /// Ungeklemmt ergäbe ein NaN-Bruchteil einen NaN-Wert, ein Bruchteil über 1 oder unter
    /// 0 eine Extrapolation über die Zeilen hinaus.
    #[test]
    fn der_zeilenpfad_klemmt_den_bruchteil_wie_der_gedehnte_pfad() {
        for kern in [echtzeit(), offline()] {
            let eingang = rauschen(kern.breite(), 41);
            let soll_null = kern.zeilen(&eingang, 0.0);
            let soll_eins = kern.zeilen(&eingang, 1.0);
            assert!(soll_null.is_finite() && soll_eins.is_finite());
            // Kontrolle des Maßes: Null und Eins sind verschiedene Werte, sonst prüfte der Rest nichts.
            assert_ne!(soll_null.to_bits(), soll_eins.to_bits());
            for (frac, soll) in [
                (f64::NAN, soll_null),
                (-0.5, soll_null),
                (-1e30, soll_null),
                (f64::NEG_INFINITY, soll_null),
                (2.0, soll_eins),
                (1e30, soll_eins),
                (f64::INFINITY, soll_eins),
            ] {
                let ist = kern.zeilen(&eingang, frac);
                assert_eq!(
                    ist.to_bits(),
                    soll.to_bits(),
                    "{}: Bruchteil {frac}",
                    kern.stufe().name()
                );
            }
        }
    }

    /// Eine winzige Skala darf weder eine Fensterbreite jenseits aller Puffer ergeben noch `2 ·
    /// hd` überlaufen lassen (im Testprofil ein Panic), und `koeffizienten` rechnet mit derselben
    /// geklemmten Skala wie `halb_gedehnt`.
    #[test]
    fn die_skala_wird_wie_der_schritt_geklemmt() {
        let kern = echtzeit();
        let grenze = kern.halb_gedehnt(SKALA_MIN);
        assert_eq!(grenze, 3_840, "H / (1/64) = 60 · 64");
        for winzig in [1e-6, 1e-12, 1e-300, f64::MIN_POSITIVE, 5e-324] {
            assert_eq!(kern.halb_gedehnt(winzig), grenze, "Skala {winzig:e}");
        }
        for ungedehnt in [
            1.0,
            1.5,
            1e9,
            f64::INFINITY,
            f64::NAN,
            0.0,
            -0.5,
            f64::NEG_INFINITY,
        ] {
            assert_eq!(
                kern.halb_gedehnt(ungedehnt),
                kern.halb(),
                "Skala {ungedehnt}"
            );
        }
        // `koeffizienten` nimmt dieselbe geklemmte Skala: Breite und Werte gleich denen bei 1/64.
        let mut gross = vec![0.0f32; 2 * grenze];
        let mut gleich = vec![0.0f32; 2 * grenze];
        let s1 = kern.koeffizienten(0.3, SKALA_MIN, &mut gross);
        for winzig in [1e-9, 1e-300] {
            gleich.fill(7.0);
            let s2 = kern.koeffizienten(0.3, winzig, &mut gleich);
            assert_eq!(s1.to_bits(), s2.to_bits(), "Summe bei Skala {winzig:e}");
            assert_eq!(gross, gleich, "Koeffizienten bei Skala {winzig:e}");
        }
        // Und für NaN / ≤ 0: ungedehnt, genau der Wert bei Skala 1.
        let mut a = vec![0.0f32; 2 * kern.halb()];
        let mut b = vec![0.0f32; 2 * kern.halb()];
        let s_eins = kern.koeffizienten(0.3, 1.0, &mut a);
        for ungueltig in [f64::NAN, 0.0, -1.0] {
            b.fill(7.0);
            let s = kern.koeffizienten(0.3, ungueltig, &mut b);
            assert_eq!(s.to_bits(), s_eins.to_bits(), "Summe bei Skala {ungueltig}");
            assert_eq!(a, b);
        }
    }

    // ── Der Strom ───────────────────────────────────────────────────────────────────

    /// Gleiche Raten: Die Frames gehen Bit für Bit durch.
    #[test]
    fn gleiche_raten_gehen_bitgleich_durch() {
        let mut w = Wandler::fuer_raten(echtzeit(), 2, 48_000, 48_000);
        assert!(w.reicht_durch());
        assert_eq!(w.vorlauf_frames(), 0);
        let ein = rauschen(2 * 1000, 1);
        let mut aus = vec![0.0f32; ein.len()];
        let (v, e) = w.verarbeite(&ein, &mut aus);
        assert_eq!((v, e), (1000, 1000));
        assert_eq!(
            ein.iter().map(|x| x.to_bits()).collect::<Vec<_>>(),
            aus.iter().map(|x| x.to_bits()).collect::<Vec<_>>()
        );
    }

    /// Die Länge ist `⌈Frames · nach / von⌉` — für die Ratenpaare der Matrix und krumme Längen.
    #[test]
    fn die_ausgabelaenge_ist_die_aufgerundete_verhaeltniszahl() {
        assert_eq!(ausgabelaenge(44_100, 48_000, 44_100), 48_000);
        assert_eq!(ausgabelaenge(48_000, 44_100, 48_000), 44_100);
        assert_eq!(ausgabelaenge(96_000, 48_000, 1), 1);
        assert_eq!(ausgabelaenge(44_100, 48_000, 1001), 1090);
        for (von, nach) in [
            (44_100u32, 48_000u32),
            (48_000, 44_100),
            (96_000, 44_100),
            (44_100, 96_000),
            (48_000, 96_000),
            (96_000, 48_000),
            (22_050, 48_000),
        ] {
            for n in [1usize, 2, 7, 100, 999, 4_410] {
                let mut w = Wandler::fuer_raten(echtzeit(), 1, von, nach);
                let ein = rauschen(n, 9);
                let mut aus = vec![0.0f32; ausgabelaenge(von, nach, n as u64) as usize + 16];
                let (v, e1) = w.verarbeite(&ein, &mut aus);
                assert_eq!(v, n);
                let e2 = w.abschliessen(&mut aus[e1..]);
                assert_eq!(
                    (e1 + e2) as u64,
                    ausgabelaenge(von, nach, n as u64),
                    "{von} → {nach}, {n} Frames"
                );
            }
        }
    }

    /// Nach `abschliessen` ist der Strom zu: kein Eingang mehr, kein weiterer Ausgang, der Zustand bleibt
    /// stehen — bis `zuruecksetzen` neu beginnt.
    #[test]
    fn nach_dem_ende_nimmt_der_wandler_keinen_eingang_mehr_an() {
        for (von, nach) in [(44_100u32, 48_000u32), (96_000, 48_000)] {
            let n = 3_000usize;
            let ein = rauschen(2 * n, 17);
            let laenge = ausgabelaenge(von, nach, n as u64) as usize;
            let mut w = Wandler::fuer_raten(echtzeit(), 2, von, nach);
            let mut aus = vec![0.0f32; 2 * (laenge + 64)];
            let (v, e1) = w.verarbeite(&ein, &mut aus);
            assert_eq!(v, n);
            let e2 = w.abschliessen(&mut aus[2 * e1..]);
            assert_eq!(e1 + e2, laenge, "{von} → {nach}");
            // Nach dem Ende: nichts nimmt er an, nichts gibt er her, ein zweites Ende bleibt leer.
            let (v2, e3) = w.verarbeite(&ein[..2 * 100], &mut aus);
            assert_eq!((v2, e3), (0, 0), "{von} → {nach}: Eingang nach dem Ende");
            assert_eq!(w.abschliessen(&mut aus), 0, "{von} → {nach}: zweites Ende");
            // Kontrolle: `zuruecksetzen` beginnt neu, danach nimmt er wieder an.
            w.zuruecksetzen();
            let (v3, _) = w.verarbeite(&ein[..2 * 100], &mut aus);
            assert_eq!(v3, 100, "{von} → {nach}: nach dem Zurücksetzen");
        }
    }

    /// Schickt `ein` in Stücken von `stueck` Frames durch den Wandler, mit einem Ausgabepuffer von
    /// `aus_frames` Frames je Aufruf (Eingang und Ausgang in Stücken, wie ein Block-Aufrufer). Gibt
    /// die ganze Ausgabe und die Zahl der verbrauchten Frames zurück.
    fn in_stuecken(
        w: &mut Wandler,
        ein: &[f32],
        stueck: usize,
        aus_frames: usize,
    ) -> (Vec<f32>, usize) {
        let k = w.kanaele();
        let mut alles = Vec::new();
        let mut aus = vec![0.0f32; aus_frames * k];
        let mut verbraucht = 0;
        for teil in ein.chunks(stueck.max(1) * k) {
            let mut rest = teil;
            while rest.len() >= k {
                let (v, e) = w.verarbeite(rest, &mut aus);
                alles.extend_from_slice(&aus[..e * k]);
                verbraucht += v;
                rest = &rest[v * k..];
                if v == 0 && e == 0 {
                    break;
                }
            }
        }
        (alles, verbraucht)
    }

    fn als_bits(v: &[f32]) -> Vec<u32> {
        v.iter().map(|x| x.to_bits()).collect()
    }

    #[test]
    fn gleiche_raten_schliessen_ab_und_nehmen_danach_nichts_mehr_an() {
        for kanaele in [1usize, 2, 3] {
            let mut w = Wandler::fuer_raten(echtzeit(), kanaele, 48_000, 48_000);
            assert!(w.reicht_durch());
            let ein = rauschen(kanaele * 100, 41);
            let mut aus = vec![0.0f32; kanaele * 300];
            assert_eq!(w.verarbeite(&ein, &mut aus), (100, 100), "{kanaele} Kanäle");
            // Das Ende: Es ist nichts zu spülen, und danach ist der Strom zu.
            assert_eq!(
                w.abschliessen(&mut aus),
                0,
                "{kanaele} Kanäle: nichts zu spülen"
            );
            assert_eq!(
                w.verarbeite(&ein, &mut aus),
                (0, 0),
                "{kanaele} Kanäle: Eingang nach dem Ende"
            );
            assert_eq!(
                w.abschliessen(&mut aus),
                0,
                "{kanaele} Kanäle: ein zweites Ende bleibt leer"
            );
            // Kontrolle: `zuruecksetzen` beginnt neu, danach nimmt er wieder an und gibt es aus.
            w.zuruecksetzen();
            let (v, e) = w.verarbeite(&ein[..kanaele * 10], &mut aus);
            assert_eq!((v, e), (10, 10), "{kanaele} Kanäle: nach dem Zurücksetzen");
            assert_eq!(
                als_bits(&aus[..kanaele * 10]),
                als_bits(&ein[..kanaele * 10]),
                "{kanaele} Kanäle: und es geht bitgleich durch"
            );
        }
    }

    /// Wie lang die Ausgabe ist, sagt `ausgabelaenge` — auch für gleiche Raten und für die
    /// ungültigen Raten (null), die `fuer_raten` ebenfalls durchreicht: Wer seinen Puffer danach
    /// bemisst, bekommt sonst weniger, als der Wandler ausgibt.
    #[test]
    fn die_ausgabelaenge_stimmt_auch_bei_gleichen_und_ungueltigen_raten() {
        for (von, nach) in [
            (48_000u32, 48_000u32),
            (44_100, 44_100),
            (0, 48_000),
            (48_000, 0),
            (0, 0),
        ] {
            for n in [0usize, 1, 7, 480, 4_999] {
                let mut w = Wandler::fuer_raten(echtzeit(), 2, von, nach);
                assert!(w.reicht_durch(), "{von} → {nach} reicht durch");
                let ein = rauschen(2 * n, 51);
                let mut aus = vec![0.0f32; 2 * (n + 8)];
                let (v, e1) = w.verarbeite(&ein, &mut aus);
                let e2 = w.abschliessen(&mut aus[2 * e1..]);
                assert_eq!(v, n, "{von} → {nach}, {n} Frames: verbraucht");
                assert_eq!(
                    (e1 + e2) as u64,
                    ausgabelaenge(von, nach, n as u64),
                    "{von} → {nach}, {n} Frames: die Länge, die `ausgabelaenge` nennt"
                );
            }
        }
    }

    /// Stücke, Kapazität, Zurücksetzen und Wiederverwendung bei gleicher Rate: Leere, einzelne
    /// und mehrere Eingabestücke und jede Größe des Ausgabepuffers (auch ein einziger Frame) ergeben
    /// dieselbe Ausgabe Bit für Bit — den Eingang; ein angebrochener Frame am Ende bleibt liegen; ein
    /// zurückgesetzter Wandler gleicht einem frischen. Dazu die Kontrolle des Maßes: ein verlorener
    /// Frame fällt auf.
    #[test]
    fn gleiche_raten_stuecke_kapazitaet_und_wiederverwendung() {
        let n = 5_000usize;
        let ein = rauschen(2 * n, 61);
        let soll = als_bits(&ein);
        for stueck in [1usize, 2, 7, 31, 128, 480, 1_000, 5_000, 9_999] {
            for aus_frames in [1usize, 2, 64, 480, 8_192] {
                let mut w = Wandler::fuer_raten(echtzeit(), 2, 48_000, 48_000);
                let (aus, v) = in_stuecken(&mut w, &ein, stueck, aus_frames);
                assert_eq!(v, n, "Stück {stueck}, Puffer {aus_frames}: verbraucht");
                assert_eq!(als_bits(&aus), soll, "Stück {stueck}, Puffer {aus_frames}");
                // Das Ende ist leer, und danach ist der Strom zu.
                let mut rest = vec![0.0f32; 16];
                assert_eq!(w.abschliessen(&mut rest), 0);
                assert_eq!(in_stuecken(&mut w, &ein[..20], 4, 4).0.len(), 0);
                // Zurücksetzen und wiederverwenden: Es gleicht einem frischen Wandler.
                w.zuruecksetzen();
                let (nochmal, _) = in_stuecken(&mut w, &ein, stueck, aus_frames);
                assert_eq!(als_bits(&nochmal), soll, "wiederverwendet, Stück {stueck}");
            }
        }
        // Leere Eingabe und leerer Ausgang: kein Fortschritt, kein Panic.
        let mut w = Wandler::fuer_raten(echtzeit(), 2, 48_000, 48_000);
        let mut aus = vec![0.0f32; 8];
        assert_eq!(w.verarbeite(&[], &mut aus), (0, 0), "leerer Eingang");
        assert_eq!(w.verarbeite(&ein[..8], &mut []), (0, 0), "leerer Ausgang");
        // Ein einzelner Frame, und ein angebrochener dahinter bleibt liegen (zwei Kanäle: 5 Werte).
        assert_eq!(
            w.verarbeite(&ein[..5], &mut aus),
            (2, 2),
            "zwei ganze Frames, einer angebrochen"
        );
        assert_eq!(als_bits(&aus[..4]), als_bits(&ein[..4]));
        assert_eq!(
            w.verarbeite(&ein[..2], &mut aus),
            (1, 1),
            "ein einzelner Frame"
        );
        // Kontrolle des Maßes: ein verlorener Frame wäre aufgefallen.
        let (mut kurz, _) = in_stuecken(
            &mut Wandler::fuer_raten(echtzeit(), 2, 48_000, 48_000),
            &ein,
            480,
            480,
        );
        kurz.drain(2 * 100..2 * 101);
        assert_ne!(als_bits(&kurz), soll, "das Maß sieht einen fehlenden Frame");
    }

    /// Die Zeit stimmt: Der Ausgabeframe `k` ist das Signal bei `k·von/nach` Eingangsframes. Fest
    /// und variabel (mit voller Dehnung, wie der feste Fall), Echtzeit und Offline, aufwärts und
    /// abwärts.
    #[test]
    fn der_ausgabeframe_ist_das_signal_an_seiner_stelle() {
        // (von, nach, f in Zyklen je Eingangsframe — im Durchlass des Wandlers)
        let faelle: [(u32, u32, f64); 6] = [
            (44_100, 48_000, 0.31),
            (48_000, 44_100, 0.21),
            (96_000, 48_000, 0.12),
            (48_000, 96_000, 0.41),
            (44_100, 96_000, 0.40),
            (96_000, 44_100, 0.15),
        ];
        for (kern, grenze) in [(echtzeit(), 1e-4), (offline(), 5e-6)] {
            for (von, nach, f) in faelle {
                let n = 8_000usize;
                let ein = sinus(n, f, 0.7);
                let schritt = f64::from(von) / f64::from(nach);
                for modus in 0..2 {
                    let mut w = if modus == 0 {
                        Wandler::fuer_raten(Arc::clone(&kern), 1, von, nach)
                    } else {
                        Wandler::variabel(
                            Arc::clone(&kern),
                            1,
                            nach,
                            schritt,
                            8.0,
                            f64::from(nach) / 2.0,
                        )
                    };
                    let mut aus = vec![0.0f32; ausgabelaenge(von, nach, n as u64) as usize + 8];
                    let (_, e1) = w.verarbeite(&ein, &mut aus);
                    let e2 = w.abschliessen(&mut aus[e1..]);
                    let anzahl = e1 + e2;
                    // Der Rand: Das Fenster reicht `H` Frames (bei Abwärtswandlung `H · schritt`
                    // Eingangsframes) in die Stille vor und hinter dem Strom.
                    let rand = (kern.halb() as f64 / schritt.min(1.0)).ceil() as usize + 4;
                    let mut schlimmster = 0.0f64;
                    for (i, &y) in aus[rand..anzahl - rand].iter().enumerate() {
                        let t = (rand + i) as f64 * schritt;
                        let soll = 0.5 * (2.0 * PI * f * t + 0.7).sin();
                        schlimmster = schlimmster.max((f64::from(y) - soll).abs());
                    }
                    assert!(
                        schlimmster < grenze,
                        "{} {von} → {nach} Hz, {}: größter Fehler {schlimmster:.2e}",
                        kern.stufe().name(),
                        if modus == 0 { "fest" } else { "variabel" }
                    );
                }
            }
        }
    }

    type Bau = Box<dyn Fn() -> Wandler>;

    /// Alle Blockzuschnitte ergeben dasselbe Bit für Bit: 1, 31, 127, 128, 480, 1024 Frames, Eingang
    /// und Ausgang in Stücken. Fest (exakte Bank), variabel (Zeilenpfad) und variabel gedehnt.
    #[test]
    fn blockweise_wie_am_stueck() {
        let n = 5_000usize;
        let ein = rauschen(2 * n, 21);
        let faelle: Vec<(&str, Bau)> = vec![
            (
                "fest 44100→48000",
                Box::new(|| Wandler::fuer_raten(echtzeit(), 2, 44_100, 48_000)),
            ),
            (
                "fest 96000→44100",
                Box::new(|| Wandler::fuer_raten(echtzeit(), 2, 96_000, 44_100)),
            ),
            (
                "fest 48000→96000",
                Box::new(|| Wandler::fuer_raten(echtzeit(), 2, 48_000, 96_000)),
            ),
            (
                "variabel ungedehnt 0,92",
                Box::new(|| Wandler::variabel(echtzeit(), 2, 48_000, 0.92, 4.0, HOERBAND_HZ)),
            ),
            (
                "variabel ungedehnt 1,10",
                Box::new(|| Wandler::variabel(echtzeit(), 2, 48_000, 1.10, 4.0, HOERBAND_HZ)),
            ),
            (
                "variabel gedehnt 1,31",
                Box::new(|| Wandler::variabel(echtzeit(), 2, 48_000, 1.31, 4.0, HOERBAND_HZ)),
            ),
        ];
        for (name, bau) in &faelle {
            // Am Stück.
            let mut w = bau();
            let mut ganz = vec![0.0f32; 2 * (n * 3 + 64)];
            let (_, e1) = w.verarbeite(&ein, &mut ganz);
            let e2 = w.abschliessen(&mut ganz[2 * e1..]);
            let soll = &ganz[..2 * (e1 + e2)];
            for block in [1usize, 31, 127, 128, 480, 1024] {
                let mut w = bau();
                let mut aus: Vec<f32> = Vec::new();
                let mut stueck = vec![0.0f32; 2 * (block * 3 + 8)];
                for teil in ein.chunks(2 * block) {
                    let mut rest = teil;
                    loop {
                        let (v, e) = w.verarbeite(rest, &mut stueck);
                        aus.extend_from_slice(&stueck[..2 * e]);
                        rest = &rest[2 * v..];
                        if rest.is_empty() && e < stueck.len() / 2 {
                            break;
                        }
                    }
                }
                loop {
                    let e = w.abschliessen(&mut stueck);
                    aus.extend_from_slice(&stueck[..2 * e]);
                    if e < stueck.len() / 2 {
                        break;
                    }
                }
                assert_eq!(aus.len(), soll.len(), "{name}, Block {block}: Länge");
                let abweichung = aus
                    .iter()
                    .zip(soll)
                    .position(|(a, b)| a.to_bits() != b.to_bits());
                assert_eq!(abweichung, None, "{name}, Block {block}: weicht ab");
            }
        }
    }

    /// Die Dehnung beginnt an der Schwelle, und zwar stetig: knapp darunter ungedehnt (Skala 1),
    /// knapp darüber gedehnt mit einer Skala knapp unter 1 — kein Sprung des Frequenzgangs, wenn der
    /// Pitch die Schwelle überfährt. Und sie wächst mit dem Schritt.
    #[test]
    fn die_dehnung_beginnt_stetig_an_der_schwelle() {
        let s = schwelle(48_000, HOERBAND_HZ);
        let mut w = Wandler::variabel(echtzeit(), 1, 48_000, 1.0, 4.0, HOERBAND_HZ);
        w.setze_schritt(s * 0.99);
        assert!(!w.gedehnt());
        assert_eq!(w.skala(), 1.0);
        w.setze_schritt(s);
        assert!(!w.gedehnt(), "genau auf der Schwelle: noch ungedehnt");
        w.setze_schritt(s * 1.01);
        assert!(w.gedehnt(), "knapp darüber: gedehnt");
        assert!(
            (w.skala() - 1.0 / 1.01).abs() < 1e-12 && w.skala() > 0.98,
            "stetig: Skala {}",
            w.skala()
        );
        let mut vorher = 1.0;
        for schritt in [1.2, 1.4, 1.8, 2.5, 4.0] {
            w.setze_schritt(schritt);
            assert!(w.skala() < vorher, "die Dehnung wächst mit dem Schritt");
            assert!((w.skala() - s / schritt).abs() < 1e-12);
            vorher = w.skala();
        }
        // Über `schritt_max` wird geklemmt; die Skala gehört zum geklemmten Schritt.
        w.setze_schritt(100.0);
        assert!((w.skala() - s / 4.0).abs() < 1e-12);
        // Nicht endliche und nicht positive Werte lassen den Schritt stehen.
        for boese in [f64::NAN, f64::INFINITY, 0.0, -1.0] {
            w.setze_schritt(boese);
            assert!((w.skala() - s / 4.0).abs() < 1e-12);
        }
        // Ein fester Wandler hat keine Dehnung und ignoriert `setze_schritt`.
        let mut f = Wandler::fuer_raten(echtzeit(), 1, 96_000, 48_000);
        f.setze_schritt(3.0);
        assert!(!f.gedehnt());
    }

    /// Eine laufende Schrittweite klickt nicht: Während der Pitch gleitet — durch die Schwelle
    /// hindurch —, bleibt der größte Sprung zwischen Nachbarframes bei dem eines Sinus.
    #[test]
    fn ein_gleitender_pitch_klickt_nicht() {
        let n = 20_000usize;
        let f = 0.05; // 2400 Hz bei 48 kHz: Ein Sinus, dessen Steigung bekannt ist.
        let ein = sinus(n, f, 0.0);
        let mut w = Wandler::variabel(echtzeit(), 1, 48_000, 1.0, 4.0, HOERBAND_HZ);
        let mut aus = Vec::new();
        let mut stueck = vec![0.0f32; 64];
        for (i, teil) in ein.chunks(64).enumerate() {
            // Der Schritt gleitet von 0,92 über die Schwelle (1,1667) bis 1,25 — in den gedehnten Pfad.
            w.setze_schritt(0.92 + 0.33 * (i as f64 / 300.0).min(1.0));
            let mut rest = teil;
            loop {
                let (v, e) = w.verarbeite(rest, &mut stueck);
                aus.extend_from_slice(&stueck[..e]);
                rest = &rest[v..];
                if rest.is_empty() && e < stueck.len() {
                    break;
                }
            }
        }
        assert!(w.gedehnt(), "der Lauf muss die Schwelle überfahren haben");
        // Höchste Steigung: 0,5 · 2π · f · schritt (der Schritt wächst bis 1,25).
        let erlaubt = 0.5 * 2.0 * PI * f * 1.25 * 1.1;
        let rand = 200;
        let schlimmster = aus[rand..aus.len() - rand]
            .windows(2)
            .map(|p| f64::from((p[1] - p[0]).abs()))
            .fold(0.0, f64::max);
        assert!(
            schlimmster < erlaubt,
            "größter Sprung {schlimmster:.4}, erlaubt {erlaubt:.4}"
        );
    }

    /// Keine Allokation im Lauf: Nach dem Bau holt `verarbeite` und `abschliessen` nichts vom
    /// Haufen und gibt nichts zurück — in jedem Betriebsfall. Kontrolle: Der Bau selbst
    /// allokiert, das Messgerät sieht es.
    #[test]
    fn im_lauf_wird_nichts_alloziert() {
        let ein = rauschen(2 * 4_000, 33);
        let mut aus = vec![0.0f32; 2 * 6_000];
        for (name, mut w) in [
            ("fest", Wandler::fuer_raten(echtzeit(), 2, 44_100, 48_000)),
            (
                "fest abwärts",
                Wandler::fuer_raten(echtzeit(), 2, 96_000, 48_000),
            ),
            (
                "variabel",
                Wandler::variabel(echtzeit(), 2, 48_000, 0.95, 2.0, HOERBAND_HZ),
            ),
            (
                "variabel gedehnt",
                Wandler::variabel(echtzeit(), 2, 48_000, 1.5, 2.0, HOERBAND_HZ),
            ),
            (
                "durchreichen",
                Wandler::fuer_raten(echtzeit(), 2, 48_000, 48_000),
            ),
        ] {
            haufenzaehler::nullen();
            let (v, e) = w.verarbeite(&ein, &mut aus);
            w.setze_schritt(1.2);
            let _ = w.abschliessen(&mut aus[2 * e..]);
            w.zuruecksetzen();
            let rufe = haufenzaehler::rufe();
            let frei = haufenzaehler::freigegeben();
            assert_eq!((rufe, frei), (0, 0), "{name}: Haufen im Lauf ({v} Frames)");
        }
        haufenzaehler::nullen();
        let _ = Wandler::fuer_raten(echtzeit(), 2, 44_100, 48_000);
        assert!(
            haufenzaehler::rufe() > 0,
            "das Messgerät sieht den Bau nicht"
        );
    }

    /// Ein NaN im Eingang vergiftet den Wandler nicht dauerhaft: Er ist ein FIR, der Wert steht nur
    /// so lange im Fenster, wie er dort liegt.
    #[test]
    fn ein_nan_im_eingang_wirkt_nur_solange_er_im_fenster_steht() {
        let mut ein = sinus(2_000, 0.1, 0.0);
        ein[500] = f32::NAN;
        let mut w = Wandler::fuer_raten(echtzeit(), 1, 44_100, 48_000);
        let mut aus = vec![0.0f32; 3_000];
        let (_, e1) = w.verarbeite(&ein, &mut aus);
        let e2 = w.abschliessen(&mut aus[e1..]);
        let anzahl = e1 + e2;
        let nan: Vec<usize> = (0..anzahl).filter(|&k| !aus[k].is_finite()).collect();
        assert!(!nan.is_empty(), "das NaN muss ankommen (Messfehler sonst)");
        assert!(
            nan.last().copied().unwrap_or(0) - nan[0] <= 2 * Stufe::Echtzeit.breite(),
            "das NaN bleibt über sein Fenster hinaus stehen: {nan:?}"
        );
        assert!(aus[anzahl - 100].is_finite(), "am Ende ist es vorbei");
    }

    fn messe(name: &str, mut w: Wandler, frames: usize) -> String {
        let ein = rauschen(2 * frames, 77);
        let mut aus = vec![0.0f32; 2 * (frames * 3 + 64)];
        // Warmlaufen, dann messen.
        let _ = w.verarbeite(&ein[..2 * 2_000], &mut aus);
        let t0 = std::time::Instant::now();
        let (_, e) = w.verarbeite(&ein[2 * 2_000..], &mut aus);
        let dauer = t0.elapsed();
        std::hint::black_box(&aus);
        let ns = dauer.as_secs_f64() * 1e9 / (e as f64 * 2.0);
        // 16 Decks stereo in einer 10-ms-Periode (480 Frames): 15 360 Kanalframes.
        let anteil = ns * 15_360.0 / 10_000_000.0 * 100.0;
        format!(
            "{name:<46} {ns:8.1} ns je Ausgabeframe und Kanal, 16 Decks stereo: {anteil:6.2} % der Periode"
        )
    }

    /// Wie teuer ist ein Ausgabeframe? Testprofil (`opt-level 1`, keine Vektorisierung): obere
    /// Schranke, nicht der Wert der Release-Binary.
    #[test]
    #[ignore = "Nur messen: druckt die Kosten je Betriebsfall, mit --ignored --nocapture"]
    fn messlauf_kosten_je_ausgabeframe() {
        let frames = 100_000usize;
        let k = echtzeit();
        let kaskade = {
            // Quelle 96 kHz auf einem 48-kHz-Gerät mit Tempo 1,04: feste Bank, dann variabel nahe 1.
            let mut erste = Wandler::fuer_raten(Arc::clone(&k), 2, 96_000, 48_000);
            let mut zweite = Wandler::variabel(Arc::clone(&k), 2, 48_000, 1.04, 2.0, HOERBAND_HZ);
            let ein = rauschen(2 * frames * 2, 5);
            let mut mitte = vec![0.0f32; 2 * (frames + 64)];
            let mut aus = vec![0.0f32; 2 * (frames + 64)];
            let _ = erste.verarbeite(&ein[..2 * 4_000], &mut mitte);
            let t0 = std::time::Instant::now();
            let (_, m) = erste.verarbeite(&ein[2 * 4_000..], &mut mitte);
            let (_, e) = zweite.verarbeite(&mitte[..2 * m], &mut aus);
            let dauer = t0.elapsed();
            std::hint::black_box(&aus);
            let ns = dauer.as_secs_f64() * 1e9 / (e as f64 * 2.0);
            format!(
                "{:<46} {ns:8.1} ns je Ausgabeframe und Kanal, 16 Decks stereo: {:6.2} % der Periode",
                "Kaskade 96k→48k fest + variabel 1,04",
                ns * 15_360.0 / 10_000_000.0 * 100.0
            )
        };
        let zeilen = [
            messe(
                "fest 44100→48000 (120 Taps)",
                Wandler::fuer_raten(Arc::clone(&k), 2, 44_100, 48_000),
                frames,
            ),
            messe(
                "fest 96000→48000 (240 Taps)",
                Wandler::fuer_raten(Arc::clone(&k), 2, 96_000, 48_000),
                frames * 2,
            ),
            messe(
                "variabel ungedehnt 0,92 (2 Zeilen)",
                Wandler::variabel(Arc::clone(&k), 2, 48_000, 0.92, 4.0, HOERBAND_HZ),
                frames,
            ),
            messe(
                "variabel ungedehnt 1,10 (2 Zeilen)",
                Wandler::variabel(Arc::clone(&k), 2, 48_000, 1.10, 4.0, HOERBAND_HZ),
                frames,
            ),
            messe(
                "variabel gedehnt 1,25 (Skala 0,93)",
                Wandler::variabel(Arc::clone(&k), 2, 48_000, 1.25, 4.0, HOERBAND_HZ),
                frames,
            ),
            messe(
                "variabel gedehnt 2,08 (96k, Tempo 1,04)",
                Wandler::variabel(Arc::clone(&k), 2, 48_000, 2.08, 4.0, HOERBAND_HZ),
                frames * 2,
            ),
            kaskade,
        ];
        println!(
            "Kosten des Wandlers im Testprofil (Echtzeitstufe):\n{}",
            zeilen.join("\n")
        );
    }
}
