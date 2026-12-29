//! Empusa (`phasepoly`, Geräteart `phasesynth`): Ein Ton eines Synths aus Phasenmodulation, stereo.
//!
//! Die Schwingung. Ein Sinus, dessen Phase zwei Wellen verbiegen, der Körper und der Zahn:
//!
//! `y = sin(φ + 2β·sin(φ + β·sin φ) + I·Z(rφ))`, `Z(θ) = sin(θ + s·sin(θ + s·sin θ))`
//!
//! Eine echte Rückführung (`y = sin(φ + β·y)`) kippt über 1 ins Rauschen; die geschachtelte Form hat zu jedem Wert ein
//! endliches Spektrum.

use super::bausteine::splitmix32;
use super::faecher::{Einzug, Faecher, ZUSTAND_WERTE_MAX};
use super::phlegethon::HALBBAND;
use super::trommeln::Werte;
use super::vierer::{I4, V4};
use super::{Innen, Takt};

/// Plätze der Tafel `phasepoly` (`empusa_katalog.rs`).
pub const ZAHN: usize = 0;
pub const KOERPER: usize = 1;
pub const RAUHEIT: usize = 2;
pub const BREITE: usize = 3;
pub const BISS: usize = 4;
pub const BISSZEIT: usize = 5;
pub const NACHBISS: usize = 6;
pub const ABFALL: usize = 7;
pub const SCHUSS: usize = 8;
pub const GLEITEN: usize = 9;
pub const FILTER_HZ: usize = 10;
pub const RESONANZ: usize = 11;

/// Frames je Takt, Werte je Takt bei doppelter Rate, dieselben in Vierern.
const TAKT: usize = 16;
const WERTE: usize = 2 * TAKT;
const BLOECKE: usize = WERTE / 4;
const SCHRITTE: [f32; 4] = [1.0, 2.0, 3.0, 4.0];
/// Ab dieser Rate rechnet das Gerät ohne Überabtastung.
const RATE_HOCH: f32 = 64_000.0;
/// Bis hierhin soll nichts zurückfalten.
const HOERBAR_HZ: f32 = 20_500.0;

/// Die Zähne in halben Umläufen des Trägers: 1/2, 1, 1 1/2, 2, 2 1/2, 3, 3 1/2, 4, dann ganze bis 16.
pub(super) const ZAEHNE: [u32; 18] = [
    1, 2, 3, 4, 5, 6, 7, 8, 10, 12, 14, 16, 18, 20, 22, 24, 28, 32,
];
/// Zweierlogarithmus der Verhältnisse.
pub(super) const ZAHN_OKT: [f32; 18] = [
    -1.0,
    0.0,
    0.584_962_5,
    1.0,
    1.321_928_1,
    1.584_962_5,
    1.807_354_9,
    2.0,
    2.321_928,
    2.584_962_5,
    2.807_355,
    3.0,
    3.169_925,
    core::f32::consts::LOG2_10,
    3.459_431_6,
    3.584_962_5,
    3.807_355,
    4.0,
];
/// So viel des Wegs zwischen zwei Zähnen steht an jedem Ende rein: Eine Fahrt verweilt auf jedem und blendet kurz hinüber. Knopf
/// und Bild landen von selbst auf einem Zahn (`rasten` in `geraet-front-empusa.js`).
const RASTE: f32 = 0.35;

/// Bahnen: die Mitte und zwei Paare. Verstimmung (auf ±1), Ort im Bild.
const BAHNEN: usize = 5;
const VERSATZ: [f32; BAHNEN] = [0.0, -1.0, 0.96, -0.44, 0.47];
const ORT: [f32; BAHNEN] = [0.0, -1.0, 1.0, 0.55, -0.55];
/// Verstimmung der äußeren Bahnen bei voller Breite, in Cent.
const CENT: f32 = 26.0;

/// Biss bei voller Reglerstellung, als Phasenhub in Radiant am Ton c¹ mit Zahn 1.
const BISS_MAX: f32 = 32.0;
/// Körper und Rauheit bei voller Reglerstellung.
const KOERPER_MAX: f32 = 1.2;
const RAUHEIT_MAX: f32 = 1.1;
/// Ein höherer Zahn biegt schneller: Hochzahl, mit der der Hub dafür sinkt.
const ZAHN_AUSGLEICH: f32 = -0.6;
/// Tiefe Töne brauchen mehr Hub, um bis in die Mitten zu beißen: Hochzahl über der Tonhöhe.
const LAGE_AUSGLEICH: f32 = -0.35;
/// Anschlag: Hochzahl für Biss und Pegel.
const HART_BISS: f32 = 1.3;
const HART_PEGEL: f32 = 0.9;
/// Zweite und weitere Bisse zwischen den Schlägen.
const ZWISCHEN: f32 = 0.8;
/// Nach so vielen Takten liegt jede Stufe des Nachbisses wieder auf der Eins, auch die punktierten Achtel.
const RUNDE: f64 = 3.0;
/// Knapp unter der Hälfte, damit eine Note genau zwischen zwei Bissen den nächsten sicher bekommt.
const NACH_AB: f64 = 0.45;
/// So viel vom Biss bleibt stehen, solange der Ton klingt: Der Zahn färbt ihn weiter.
const BISS_REST: f32 = 0.1;

/// Weiter öffnet das Filter nie: Was darüber liegt, hört keiner, und die Kennlinie dahinter faltete es zurück.
pub(super) const OBEN_HZ: f32 = 17_000.0;
/// Der Riss öffnet das Filter um so viele Oktaven; der Tiefpass folgt dem Ton um diesen Teil.
const RISS_OKT: f32 = 2.4;
const TONFOLGE: f32 = 0.4;
/// Güte der ersten Stufe (Butterworth) und Kehrwert der Güte der zweiten bei Resonanz 0 und 1.
const STUFE1_K: f32 = 1.847_759;
const RESONANZ_AUS: f32 = 0.765_366_9;
const RESONANZ_VOLL: f32 = 0.075;

/// Unter dem ersten Ton steht der Grundton ganz für sich in der Mitte, über dem zweiten schwärmt er mit den Bahnen.
const UNTEN_TON: f32 = 43.0;
const MITTEN_TON: f32 = 55.0;
/// Pegel dieses Grundtons gegen eine Bahn.
const DRUCK: f32 = 1.0;

/// Aussteuerung der Kennlinie hinter dem Filter bei Rauheit 0 und 1.
const DRIVE_GLATT: f32 = 0.3;
const DRIVE_RAU: f32 = 1.6;

/// So lange öffnet der Riss, so lange der Ton.
const RISS_AUF_S: f32 = 0.001_33;
const TON_AUF_S: f32 = 0.001;
/// Glättung der Regler unter der Hand.
const GLATT_S: f32 = 0.006;
/// Ganz rechts steht der Biss, und ganz rechts steht der Ton: die oberen Enden der Regler in Sekunden.
pub(super) const BISSZEIT_MAX: f32 = 4.0;
pub(super) const ABFALL_MAX: f32 = 8.0;
/// Der Schuss fällt doppelt so schnell wie der Biss, in diesen Grenzen: So lange ist der Ton zu seiner Note unterwegs.
const SCHUSS_S: [f32; 2] = [0.012, 0.15];
/// Ausklang nach dem Loslassen: ein Viertel des Abfalls, in diesen Grenzen (Zeitkonstante).
const LOS_S: [f32; 2] = [0.012, 0.07];
/// Ende eines Tons: −80 dB.
const ENDE: f32 = 1.0e-4;
/// Unter diesem Ton klingt auf einer Spur nur einer aus: Der nächste räumt den losgelassenen mit dieser Zeitkonstante weg, nach
/// 28 ms ist er unter −60 dB.
const TIEF_BIS: f32 = 50.0;
const RAEUMEN_S: f32 = 0.004;
/// Pegel am Ausgang.
const AUSGANG: f32 = 0.3;
const KLEIN: f32 = 1.0e-15;

/// Nachbisse je Takt je Stufe: aus, Viertel, punktierte Achtel, Achtel, Achteltriole, Sechzehntel, Sechzehnteltriole,
/// Zweiunddreißigstel.
pub(super) const NACHBISS_JE_TAKT: [f32; 8] = [0.0, 4.0, 16.0 / 3.0, 8.0, 12.0, 16.0, 24.0, 32.0];

// Geglättete Regler.
const Z_ZAHN: usize = 0; // Platz in `ZAEHNE`, mit Bruchteil
const Z_KOERPER: usize = 1;
const Z_RAUHEIT: usize = 2;
const Z_BREITE: usize = 3;
const Z_BISS: usize = 4;
const Z_SCHUSS: usize = 5;
const Z_OKT: usize = 6;
const Z_RESONANZ: usize = 7;
const ZIELE: usize = 8;

// Was am Ende eines Takts gilt; dazwischen läuft es gerade.
const S_F: usize = 0; // Umläufe des Trägers je Wert
const S_KOERPER: usize = 1; // in Umläufen der Phase, wie Biss und Rauheit
const S_BISS_A: usize = 2;
const S_BISS_B: usize = 3;
const S_RAUHEIT: usize = 4;
const S_REST: usize = 5; // Grundton, der aus jeder Bahn geht
const S_DRUCK: usize = 6; // und der, der in der Mitte steht
const S_BREITE: usize = 7;
const S_G: usize = 8; // Filter
const S_K: usize = 9;
const S_DRIVE: usize = 10;
const S_HINTER: usize = 11;
const S_AMP: usize = 12;
const STAND: usize = 13;

// Stufen eines Tons.
const RUHE: u8 = 0;
const KLINGT: u8 = 1;
const LOSGELASSEN: u8 = 2;
const LETZTER: u8 = 3;

/// Ein Ton von Empusa.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Empusa {
    fs: f32,
    innen: f32,
    /// Höchste erlaubte Frequenz in Umläufen je Wert.
    oben: f32,
    /// Frames je Musiktakt; ohne Tempo gelten 120 Schläge.
    musiktakt: f32,
    ziel: [f32; ZIELE],
    c_glatt: f32,
    ton: f32,
    ton_ziel: f32,
    c_gleit: f32,
    /// Der Riss, sein Schritt je Takt beim Öffnen und sein Rest je Takt danach.
    riss: f32,
    hub: f32,
    c_riss: f32,
    /// Was vom Schuss noch da ist, und sein Rest je Takt.
    schuss: f32,
    c_schuss: f32,
    amp: f32,
    /// Bis hierhin öffnet der Ton mit dem Riss.
    bis: f32,
    c_ab: f32,
    c_los: f32,
    /// Was der Anschlag tut: Pegel, Biss.
    pegel: f32,
    hart: f32,
    nach_je_takt: f32,
    lage: f64,
    seit: f64,
    saat: u32,
    /// Für die Anzeige: Hub des Bisses in Radiant, Filter in Hertz.
    hub_jetzt: f32,
    filter_hz: f32,
    stufe: u8,
    /// Nächster Frame im Puffer; [`TAKT`] heißt: neuer Takt nötig.
    stelle: u8,
    /// Takte, die der Riss noch öffnet.
    auf: u8,
    schiesst: bool,
    gleitet: bool,
    #[cfg(test)]
    steht: bool,
    einzug: Einzug,
}

/// Der Zustand eines Tons in der Leitung seines Stimmenplatzes.
struct Speicher<'a> {
    /// Der fertige Takt, links und rechts abwechselnd.
    puffer: &'a mut [f32; 2 * TAKT],
    /// Je Bahn die Phase über zwei Umläufe des Trägers, als Bitmuster.
    phase: &'a mut [f32; BAHNEN],
    ist: &'a mut [f32; ZIELE],
    stand: &'a mut [f32; STAND],
    /// Wo der Zahn gerade steht.
    zahn: &'a mut [f32; 1],
    /// Pegel je Bahn links und rechts am Ende des vorigen Takts, dahinter die Breite, für die sie gelten.
    pegel: &'a mut [f32; 2 * BAHNEN + 1],
    filter: &'a mut [f32; 8],
    warten: &'a mut [f32; 4],
    /// Letzte Eingänge der Kennlinie und ihre Wurzeln.
    kennlinie: &'a mut [f32; 8],
    halbband: &'a mut [f32; 12],
}

/// So viele Werte der Leitung benutzt ein Ton.
pub const PLATZ: usize = 2 * TAKT + BAHNEN + ZIELE + STAND + 1 + (2 * BAHNEN + 1) + 8 + 4 + 8 + 12;
const _: () = assert!(PLATZ <= ZUSTAND_WERTE_MAX);

impl<'a> Speicher<'a> {
    #[inline]
    fn neu(leitung: &'a mut [f32]) -> Option<Self> {
        let mut f = Faecher::neu(leitung);
        Some(Self {
            puffer: f.nimm()?,
            phase: f.nimm()?,
            ist: f.nimm()?,
            stand: f.nimm()?,
            zahn: f.nimm()?,
            pegel: f.nimm()?,
            filter: f.nimm()?,
            warten: f.nimm()?,
            kennlinie: f.nimm()?,
            halbband: f.nimm()?,
        })
    }

    fn leere(&mut self) {
        self.filter.fill(0.0);
        self.warten.fill(0.0);
        self.halbband.fill(0.0);
        *self.kennlinie = [0.0, 0.0, 0.0, 0.0, 1.0, 1.0, 1.0, 1.0];
    }
}

/// Eine Größe, die im Takt gerade läuft, vier Werte nebeneinander.
#[derive(Clone, Copy)]
struct Rampe {
    wert: V4,
    mehr: V4,
}

impl Rampe {
    #[inline(always)]
    fn neu(a: f32, b: f32, werte: usize) -> Self {
        let d = (b - a) / werte as f32;
        Self {
            wert: V4::gleich(a) + V4::gleich(d) * V4::von(&SCHRITTE),
            mehr: V4::gleich(4.0 * d),
        }
    }

    #[inline(always)]
    fn weiter(&mut self) -> V4 {
        let w = self.wert;
        self.wert = w + self.mehr;
        w
    }

    /// Alle Vierer eines Takts.
    #[inline(always)]
    fn alle(a: f32, b: f32, werte: usize) -> [V4; BLOECKE] {
        let mut r = Self::neu(a, b, werte);
        core::array::from_fn(|_| r.weiter())
    }
}

/// Eine Phase, vier Werte nebeneinander; ihr Zuwachs wächst je Wert um `d`. Ganze Zahlen, darum bleibt ein Vielfaches
/// der Phase für immer genau ihr Vielfaches.
#[derive(Clone, Copy)]
struct Lauf {
    phase: I4,
    schritt: I4,
    mehr: I4,
    mehr_phase: I4,
}

impl Lauf {
    #[inline(always)]
    fn neu(phase: u32, schritt: u32, d: u32) -> Self {
        let s: [u32; 4] = core::array::from_fn(|i| schritt.wrapping_add(d.wrapping_mul(i as u32)));
        let p1 = phase.wrapping_add(s[0]);
        let p2 = p1.wrapping_add(s[1]);
        Self {
            phase: I4::von(&[phase, p1, p2, p2.wrapping_add(s[2])]),
            schritt: I4::von(&s),
            mehr: I4::gleich(d.wrapping_mul(4)),
            mehr_phase: I4::gleich(d.wrapping_mul(6)),
        }
    }

    /// Gibt die nächsten vier Phasen. Vier Zuwächse ab `s` sind `4·s + 6·d`.
    #[inline(always)]
    fn weiter(&mut self) -> I4 {
        let p = self.phase;
        self.phase = p.plus(self.schritt.links(2)).plus(self.mehr_phase);
        self.schritt = self.schritt.plus(self.mehr);
        p
    }
}

/// `sin(2π·v)` auf dem Viertelumlauf −0,25 … 0,25; Fehler höchstens 6e−7 (−125 dB), gleichmäßig verteilt.
#[inline(always)]
fn viertel4(v: V4) -> V4 {
    let g = V4::gleich;
    let q = v * v;
    v * (g(6.283_164) + q * (g(-41.337_143) + q * (g(81.340_77) + q * g(-70.993_43))))
}

/// Eine ganzzahlige Phase als Zahl von −0,5 bis 0,5, um ein Viertel versetzt: So ist ihr Sinus ein Kosinus, also gerade.
#[inline(always)]
fn versetzt(phase: I4) -> V4 {
    phase.plus(I4::gleich(0xC000_0000)).zahl() * V4::gleich(1.0 / 4_294_967_296.0)
}

/// Der Sinus einer Phase aus [`versetzt`].
#[inline(always)]
fn sinus4(x: V4) -> V4 {
    viertel4(V4::gleich(0.25) - x.betrag())
}

/// Dasselbe nach einer Verschiebung: erst zurück auf einen Umlauf (Runden über die Mantisse, für jedes |x| unter 2²²).
#[inline(always)]
fn sinus4_weit(x: V4) -> V4 {
    let m = V4::gleich(12_582_912.0);
    sinus4(x - ((x + m) - m))
}

/// Eine Sinusstufe über alle Vierer: `a = sin(x)`.
///
/// Stufe für Stufe über den ganzen Takt und alle Bahnen: Ein Sinus wartet auf den vor ihm, die Vierer daneben warten auf
/// keinen. Eine kleine Schleife für alle, sonst rollt der Übersetzer jede Fassung aus, und der Befehlsspeicher läuft über.
#[inline(never)]
fn stufe(a: &mut [V4], x: &[V4]) {
    for (a, x) in a.iter_mut().zip(x) {
        *a = sinus4(*x);
    }
}

/// `a = sin(x + s·a)`.
#[inline(never)]
fn stufe_auf(a: &mut [V4], x: &[V4], s: &[V4]) {
    for ((a, x), s) in a.iter_mut().zip(x).zip(s) {
        *a = sinus4_weit(*x + *s * *a);
    }
}

/// `a = sin(x + s·a + weg)`.
#[inline(never)]
fn stufe_mit(a: &mut [V4], x: &[V4], s: &[V4], weg: &[V4]) {
    for (((a, x), s), weg) in a.iter_mut().zip(x).zip(s).zip(weg) {
        *a = sinus4_weit(*x + *s * *a + *weg);
    }
}

/// `sin(θ + s·sin(θ + s·sin θ))`; ohne Rauheit nur der Sinus.
#[inline(always)]
fn zahnform<const N: usize>(x: &[V4; N], s: &[V4; N], rau: bool) -> [V4; N] {
    let mut a = [V4::gleich(0.0); N];
    stufe(&mut a, x);
    if rau {
        stufe_auf(&mut a, x, s);
        stufe_auf(&mut a, x, s);
    }
    a
}

/// Die verbogene Schwingung und der reine Grundton ihres Trägers.
#[inline(always)]
fn schwingung<const N: usize>(x: &[V4; N], k: &[V4; N], weg: &[V4; N]) -> ([V4; N], [V4; N]) {
    let mut grund = [V4::gleich(0.0); N];
    stufe(&mut grund, x);
    let mut y = grund;
    stufe_auf(&mut y, x, k);
    stufe_mit(&mut y, x, &k.map(|k| k + k), weg);
    (y, grund)
}

/// `sin(2π·x)` für |x| unter 2²².
#[inline]
fn sinus(x: f32) -> f32 {
    sinus4_weit(V4::gleich(x - 0.25)).feld()[0]
}

#[inline]
fn hertz(ton: f32) -> f32 {
    440.0 * hoch2((ton - 69.0) * (1.0 / 12.0))
}

/// Glättungsbeiwert je Takt für eine Zeitkonstante in Sekunden.
#[inline]
fn beiwert(fs: f32, tau: f32) -> f32 {
    if tau <= 0.0 {
        1.0
    } else {
        -(-(TAKT as f32) / (fs * tau)).exp_m1()
    }
}

/// Was von einer Hülle je Takt bleibt, die in `s` Sekunden auf ein Zehntel fällt. Am oberen Ende `max` steht sie, und kurz davor
/// fällt sie schon langsamer, als `s` sagt: Bei drei Vierteln von `max` dauert es anderthalb Mal so lang, bei sieben Achteln 2,4-mal.
#[inline]
fn rest_je_takt(fs: f32, s: f32, max: f32) -> f32 {
    let x = (s / max).clamp(0.0, 1.0);
    let x2 = x * x;
    (-core::f32::consts::LN_10 * TAKT as f32 * (1.0 - x2 * x2) / (fs * s.max(1.0e-3))).exp()
}

/// Weicher Übergang 0 bis 1 mit stehenden Enden.
#[inline]
fn rasten(x: f32) -> f32 {
    let x = ((x - RASTE) / (1.0 - 2.0 * RASTE)).clamp(0.0, 1.0);
    x * x * (3.0 - 2.0 * x)
}

/// 2 hoch x für |x| < 120, auf 2e−7 genau und auf jedem Rechner mit denselben Bits.
#[inline]
fn hoch2(x: f32) -> f32 {
    const MITTE: f32 = 12_582_912.0;
    let ganz = (x + MITTE) - MITTE;
    let f = x - ganz;
    let p = 1.0
        + f * (core::f32::consts::LN_2
            + f * (0.240_226_5
                + f * (0.055_504_11
                    + f * (0.009_618_129 + f * (0.001_333_356 + f * 0.000_154_035_3)))));
    let e = (ganz as i32).clamp(-126, 127);
    f32::from_bits(((e + 127) as u32) << 23) * p
}

/// `tan(x)` für 0 ≤ x ≤ 0,68, Fehler unter 2e−4.
#[inline]
fn tangens(x: f32) -> f32 {
    let q = x * x;
    x * (1.0
        + q * (0.333_333_34
            + q * (0.133_333_34 + q * (0.053_968_254 + q * (0.021_869_488 + q * 0.009_5)))))
}

/// Der Platz eines Verhältnisses unter den Zähnen, mit Bruchteil.
#[inline]
pub(super) fn zahnplatz(r: f32) -> f32 {
    let m = 2.0 * r;
    for (i, p) in ZAEHNE.windows(2).enumerate() {
        let (a, b) = (p[0] as f32, p[1] as f32);
        if m < b {
            return i as f32 + ((m / a).log2() / (b / a).log2()).max(0.0);
        }
    }
    (ZAEHNE.len() - 1) as f32
}

/// Die Form eines Takts, für alle Bahnen dieselbe.
struct Form {
    koerper: [V4; BLOECKE],
    biss_a: [V4; BLOECKE],
    biss_b: [V4; BLOECKE],
    rauheit: [V4; BLOECKE],
    rest: [V4; BLOECKE],
    /// Der Zahn in halben Umläufen und sein Nachbar.
    zahn: [u32; 2],
    /// Ob der Zahn rau ist und ob der Nachbar mitklingt.
    rau: bool,
    zwei: bool,
}

/// Was eine Bahn durch einen Takt trägt: Phase über zwei Umläufe, ihr Zuwachs je Wert und dessen Wachstum, der Pegel links
/// und rechts am Anfang und am Ende.
#[derive(Clone, Copy)]
struct Bahn {
    phase: u32,
    schritt: u32,
    d: u32,
    g: [[f32; 2]; 2],
}

/// `N / 8` Bahnen gemeinsam durch einen Takt. Nebeneinander stehen alle Vierer aller Bahnen: Je mehr, desto weniger wartet
/// ein Sinus auf den vor ihm.
#[inline(always)]
fn schwarm<const N: usize>(
    (links, rechts): (&mut [V4; BLOECKE], &mut [V4; BLOECKE]),
    form: &Form,
    bahnen: &[Bahn],
    werte: usize,
) {
    let laeufe = |m: u32| {
        let mut x = [V4::gleich(0.0); N];
        for (x, b) in x.as_chunks_mut::<BLOECKE>().0.iter_mut().zip(bahnen) {
            let mut l = Lauf::neu(
                b.phase.wrapping_mul(m),
                b.schritt.wrapping_mul(m),
                b.d.wrapping_mul(m),
            );
            for x in x {
                *x = versetzt(l.weiter());
            }
        }
        x
    };
    let alle = |f: &[V4; BLOECKE]| core::array::from_fn::<V4, N, _>(|i| f[i % BLOECKE]);
    let [ma, mb] = form.zahn;
    let rauheit = alle(&form.rauheit);
    let mut weg = zahnform(&laeufe(ma), &rauheit, form.rau);
    for (i, w) in weg.iter_mut().enumerate() {
        *w = *w * form.biss_a[i % BLOECKE];
    }
    if form.zwei {
        let b = zahnform(&laeufe(mb), &rauheit, form.rau);
        for (i, (w, b)) in weg.iter_mut().zip(b).enumerate() {
            *w = *w + b * form.biss_b[i % BLOECKE];
        }
    }
    let (y, grund) = schwingung(&laeufe(2), &alle(&form.koerper), &weg);
    let (y, grund) = (y.as_chunks::<BLOECKE>().0, grund.as_chunks::<BLOECKE>().0);
    for ((y, grund), b) in y.iter().zip(grund).zip(bahnen) {
        let [[la, ra], [lb, rb]] = b.g;
        let (mut gl, mut gr) = (Rampe::neu(la, lb, werte), Rampe::neu(ra, rb, werte));
        for i in 0..BLOECKE {
            let y = y[i] - form.rest[i] * grund[i];
            links[i] = links[i] + y * gl.weiter();
            rechts[i] = rechts[i] + y * gr.weiter();
        }
    }
}

impl Empusa {
    /// Ein Ton in Ruhe; `saat` verteilt die Startphasen der Bahnen.
    pub fn neu(abtastrate: f32, saat: u32) -> Self {
        let fs = abtastrate.max(8_000.0);
        let innen = if fs < RATE_HOCH { 2.0 * fs } else { fs };
        Self {
            fs,
            innen,
            oben: (innen - HOERBAR_HZ.min(0.45 * fs)) / innen,
            musiktakt: 2.0 * fs,
            ziel: [0.0; ZIELE],
            c_glatt: beiwert(fs, GLATT_S),
            ton: 60.0,
            ton_ziel: 60.0,
            c_gleit: 1.0,
            riss: 0.0,
            hub: 0.0,
            c_riss: 0.0,
            schuss: 0.0,
            c_schuss: 0.0,
            amp: 0.0,
            bis: 1.0,
            c_ab: 1.0,
            c_los: 0.0,
            pegel: 1.0,
            hart: 1.0,
            nach_je_takt: 0.0,
            lage: 0.0,
            seit: 0.0,
            saat,
            hub_jetzt: 0.0,
            filter_hz: 0.0,
            stufe: RUHE,
            stelle: TAKT as u8,
            auf: 0,
            schiesst: true,
            gleitet: false,
            #[cfg(test)]
            steht: false,
            einzug: Einzug::FRISCH,
        }
    }

    /// Alle Regler. Echtzeit-fest: rund zehn Exponentialfunktionen und Logarithmen, nur wenn sich der Block ändert.
    pub fn setze_werte(&mut self, w: &Werte) {
        let biss = w[BISS];
        self.ziel = [
            zahnplatz(w[ZAHN]),
            w[KOERPER] * KOERPER_MAX,
            w[RAUHEIT] * RAUHEIT_MAX,
            w[BREITE],
            BISS_MAX * biss * biss,
            w[SCHUSS],
            w[FILTER_HZ].max(16.0).log2(),
            RESONANZ_AUS * (RESONANZ_VOLL / RESONANZ_AUS).powf(w[RESONANZ]),
        ];
        let fs = self.fs;
        self.c_riss = rest_je_takt(fs, w[BISSZEIT], BISSZEIT_MAX);
        let schuss = (0.5 * w[BISSZEIT]).clamp(SCHUSS_S[0], SCHUSS_S[1]);
        self.c_schuss = rest_je_takt(fs, schuss, f32::INFINITY);
        self.c_ab = rest_je_takt(fs, w[ABFALL], ABFALL_MAX);
        if self.stufe != LOSGELASSEN {
            let los = (0.25 * w[ABFALL] / core::f32::consts::LN_10).clamp(LOS_S[0], LOS_S[1]);
            self.c_los = 1.0 - beiwert(fs, los);
        }
        self.c_gleit = beiwert(fs, w[GLEITEN] * (1.0 / 3.0));
        self.gleitet = w[GLEITEN] > 0.0;
        let stufe = w[NACHBISS].max(0.0) as usize;
        self.nach_je_takt = NACHBISS_JE_TAKT[stufe.min(NACHBISS_JE_TAKT.len() - 1)];
    }

    /// Das Tempo des Sequenzers für den Nachbiss. Seine Lage zählt hier nicht: Wechselt das Tempo, läuft sie von selbst weiter.
    #[inline]
    pub fn tempo(&mut self, takt: Takt) {
        if takt.frames.is_finite() && takt.frames > 0.0 {
            self.musiktakt = takt.frames;
        }
    }

    /// Ein neuer Ton. Die Leitung sieht erst der nächste Frame.
    pub fn anschlag(&mut self, note: u8, velocity: u8, w: &Werte, takt: Takt) {
        self.setze_werte(w);
        self.tempo(takt);
        self.ton_ziel = f32::from(note);
        self.ton = self.ton_ziel;
        self.schiesst = true;
        self.stufe = KLINGT;
        self.schlage(velocity, takt);
    }

    /// Bindet eine überlappende Note: Der Ton gleitet hinüber und beißt neu, ohne Schuss.
    pub fn binde(&mut self, note: u8, velocity: u8, w: &Werte, takt: Takt) {
        self.setze_werte(w);
        self.tempo(takt);
        self.ton_ziel = f32::from(note);
        self.schiesst = false;
        self.stufe = KLINGT;
        self.schlage(velocity, takt);
    }

    fn schlage(&mut self, velocity: u8, takt: Takt) {
        let v = f32::from(velocity.clamp(1, 127)) * 0.01;
        self.pegel = v.powf(HART_PEGEL);
        self.hart = v.powf(HART_BISS);
        // Der Nachbiss hält sich ans Stück, nicht an die Taste. Ohne Tempo ist die Lage null.
        self.lage = takt.lage.rem_euclid(RUNDE);
        self.seit = 0.0;
        self.reisse(1.0);
    }

    /// Reißt Biss und Ton auf bis `bis`; was schon höher steht, bleibt.
    #[inline]
    fn reisse(&mut self, bis: f32) {
        // Mindestens drei Takte: Der erste Aufruf von `huellen` zählt schon einen ab, und mit einem einzigen bliebe der Ton bei
        // 8 und 16 kHz (Kopfhörer im Freisprechen) ganz still. Ab 31 kHz sind es ohnehin so viele.
        self.auf = (RISS_AUF_S * self.fs / TAKT as f32).round().max(3.0) as u8;
        self.bis = bis;
        if self.schiesst {
            self.schuss = bis;
        }
        self.hub = (bis - self.riss).max(0.0) / f32::from(self.auf);
    }

    /// Gate zu.
    #[inline]
    pub fn loslassen(&mut self) {
        if self.stufe == KLINGT {
            self.stufe = LOSGELASSEN;
        }
    }

    #[inline]
    pub fn ruht(&self) -> bool {
        self.stufe == RUHE && usize::from(self.stelle) >= TAKT
    }

    /// Ob dieser Ton so tief liegt, dass unter ihm kein anderer ausklingen soll.
    #[inline]
    pub fn daempft(&self) -> bool {
        self.ton_ziel < TIEF_BIS
    }

    /// Ein neuer tiefer Ton der Spur: Liegt dieser auch unten und ist losgelassen, macht er Platz.
    #[inline]
    pub fn daempfe(&mut self) {
        if self.stufe == LOSGELASSEN && self.ton_ziel < TIEF_BIS {
            self.c_los = self.c_los.min(1.0 - beiwert(self.fs, RAEUMEN_S));
        }
    }

    /// Ob ein neuer Ton in diesen gleitet, solange er gehalten ist.
    #[inline]
    pub fn gleitet(&self) -> bool {
        self.gleitet && self.stufe == KLINGT
    }

    fn verstumme(&mut self) {
        self.stufe = RUHE;
        self.stelle = TAKT as u8;
    }

    /// Hält den Riss, wo er steht: für die Messung stehender Spektren.
    #[cfg(test)]
    pub fn halte_riss(&mut self) {
        self.steht = true;
    }

    /// Innenwerte: Filter mit dem Riss, Lautstärke, der Riss, der klingende Ton; eigen: Hub des Bisses in Radiant,
    /// die Stärke des Anschlags (1 bei 100) und wie weit der Ton über seiner Note liegt, in Halbtönen.
    pub fn innen(&self) -> Innen {
        let ton = self.hoehe(self.ziel[Z_SCHUSS]);
        Innen {
            filter_hz: self.filter_hz,
            huelle: self.amp,
            filterhuelle: self.riss,
            ton_hz: hertz(ton),
            eigen: [self.hub_jetzt, self.hart, ton - self.ton_ziel],
            ..Innen::NICHTS
        }
    }

    /// Die klingende Tonhöhe, mit dem Gleiten und dem Rest des Schusses.
    #[inline]
    fn hoehe(&self, schuss: f32) -> f32 {
        self.ton + schuss * self.schuss
    }

    /// Das nächste Frame. Echtzeit-Zone.
    #[inline]
    pub fn naechstes_stereo(&mut self, leitung: &mut [f32]) -> (f32, f32) {
        if usize::from(self.stelle) >= TAKT {
            if self.stufe == RUHE {
                return (0.0, 0.0);
            }
            self.takt(leitung);
        }
        let i = 2 * usize::from(self.stelle);
        if i >= 2 * TAKT {
            return (0.0, 0.0);
        }
        let (Some(l), Some(r)) = (leitung.get(i), leitung.get(i + 1)) else {
            return (0.0, 0.0);
        };
        self.stelle += 1;
        (*l, *r)
    }

    /// Wie weit der Biss gehen darf, wenn über dem Träger noch `frei` Ordnungen des Zahns Platz haben. Gezählt sind die
    /// Ordnungen über −65 dB: Ein Zahn mit Hub `I` und Rauheit `s` trägt rund `4 + 9s + 2s² + 1,25·I·(1 + 1,1s + s²)`, unter
    /// `I = 1` weniger; der Körper `3 + 13β`.
    #[inline]
    fn deckel(frei: f32, s: f32) -> f32 {
        let fest = 4.0 + s * (9.0 + 2.0 * s);
        let je = 1.25 * (1.0 + s * (1.1 + s));
        let hub = (frei - fest) / je;
        if hub >= 1.0 {
            hub
        } else {
            // Je Halbierung des Hubs fällt 0,6 bis 1,5 Ordnungen weg.
            hoch2(((frei - fest - je) / (0.6 + 0.9 * s)).max(-20.0))
        }
    }

    /// Alle Größen am Ende eines Takts. `zahn`: Stelle zwischen zwei Zähnen, `zelle`: der untere.
    fn stand(&self, ist: &[f32; ZIELE], zahn: f32, zelle: usize) -> ([f32; STAND], [f32; 2]) {
        const RUND: f32 = 1.0 / core::f32::consts::TAU;
        let mut s = [0.0f32; STAND];
        let ton = self.hoehe(ist[Z_SCHUSS]);
        let hz = hertz(ton);
        let f = (hz / self.innen).clamp(1.0e-6, 0.22);
        s[S_F] = f;

        // Körper, Zahn, Biss.
        let (a, b) = (0.5 * ZAEHNE[zelle] as f32, 0.5 * ZAEHNE[zelle + 1] as f32);
        let weg = zahn - zelle as f32;
        let x = rasten(weg);
        let r_hoch = if x > 0.0 { b } else { a };
        let beta = ist[Z_KOERPER].min(((self.oben / f - 5.0) * (1.0 / 13.0)).max(0.0));
        // So viele Ordnungen des Zahns haben über dem Träger Platz. Wird es eng, geht zuerst die Rauheit: Der Biss bleibt.
        let platz = self.oben / (f * (1.0 + 0.016 * ist[Z_BREITE]));
        let frei = (platz - 4.0 - 13.0 * beta) / r_hoch;
        let rau = ist[Z_RAUHEIT].min(((0.6 * frei - 4.0) * (1.0 / 11.0)).max(0.0));
        // Tiefe Töne und tiefe Zähne brauchen mehr Hub, damit es überall gleich beißt.
        let okt = ZAHN_OKT[zelle] + (ZAHN_OKT[zelle + 1] - ZAHN_OKT[zelle]) * weg;
        let last = hoch2(LAGE_AUSGLEICH * (ton - 60.0) * (1.0 / 12.0) + ZAHN_AUSGLEICH * okt);
        // Oben hält der Biss einen Augenblick, dann fällt er.
        let riss = BISS_REST + (1.0 - BISS_REST) * self.riss * (2.0 - self.riss);
        let biss = (ist[Z_BISS] * riss * self.hart * last).min(Self::deckel(frei, rau));
        s[S_KOERPER] = beta * RUND;
        s[S_RAUHEIT] = rau * RUND;
        s[S_BISS_A] = biss * (1.0 - x) * RUND;
        s[S_BISS_B] = biss * x * RUND;

        // Grundton.
        let unten = ((MITTEN_TON - ton) * (1.0 / (MITTEN_TON - UNTEN_TON))).clamp(0.0, 1.0);
        if unten > 0.0 {
            let zaehne = [ZAEHNE[zelle], ZAEHNE[zelle + 1]];
            let ordnungen = 1.0 + 3.0 + 13.0 * beta + r_hoch * biss * (1.0 + rau * (1.0 + rau));
            let genau = ((180.0 - ordnungen) * (1.0 / 60.0)).clamp(0.0, 1.0);
            s[S_REST] = unten * genau * grundanteil(&s, zaehne, ordnungen);
            s[S_DRUCK] = unten * DRUCK;
        }
        s[S_BREITE] = ist[Z_BREITE];

        // Filter.
        let ruhe = ist[Z_OKT] + TONFOLGE * (ton - 48.0) * (1.0 / 12.0);
        let okt = ruhe + RISS_OKT * self.riss * self.hart;
        let filter_hz = hoch2(okt.clamp(4.5, 15.0)).min(OBEN_HZ).min(0.43 * self.fs);
        s[S_G] = tangens(core::f32::consts::PI * filter_hz / self.innen);
        // Ab 9 kHz wird die Resonanz zahm: Ganz oben pfiffe sie nur noch in die Kennlinie.
        let zahm = |okt: f32| {
            ist[Z_RESONANZ] + (RESONANZ_AUS - ist[Z_RESONANZ]) * (okt - 13.1).clamp(0.0, 1.0)
        };
        s[S_K] = zahm(okt);

        // Kennlinie: Der Pegel dahinter hält die Lautheit.
        let rauh = ist[Z_RAUHEIT] * (1.0 / RAUHEIT_MAX);
        let drive = DRIVE_GLATT + (DRIVE_RAU - DRIVE_GLATT) * rauh * rauh;
        // Eine Spitze von 20 dB hebt nur um die Hälfte: Der Rest geht vor der Kennlinie weg, sonst übersteuert die Resonanz.
        s[S_DRIVE] = drive * (s[S_K] * (1.0 / RESONANZ_AUS)).sqrt();
        // Macht der Regler sie zahm, fällt auch diese Absenkung weg. Der Riss zählt dabei nicht mit: Sein Schub gehört zum
        // Anschlag.
        let ausgleich = (ist[Z_RESONANZ] / zahm(ruhe)).sqrt();
        s[S_HINTER] = (1.0 + 0.7 * drive * drive).sqrt() / drive * ausgleich;
        s[S_AMP] = self.amp * self.pegel * AUSGANG;
        (s, [biss, filter_hz])
    }

    /// Hüllen einen Takt weiter: Nachbiss, Riss, Lautstärke, Gleiten.
    fn huellen(&mut self) {
        // Gezählt wird immer: Wer den Nachbiss mitten im Ton einschaltet, trifft dasselbe Raster.
        let beisst_nach = self.nach_je_takt > 0.0 && self.stufe == KLINGT;
        let je = f64::from(self.nach_je_takt);
        let schritt = TAKT as f64 / f64::from(self.musiktakt);
        let vorher = (self.lage * je).floor();
        self.lage += schritt;
        self.seit += schritt;
        let biss = (self.lage * je).floor();
        if beisst_nach && biss > vorher && self.seit * je >= NACH_AB {
            let schlag = biss * 4.0 / je;
            let auf_eins = (schlag - schlag.round()).abs() < 0.01;
            self.reisse(if auf_eins { 1.0 } else { ZWISCHEN });
        }
        if self.lage >= RUNDE {
            self.lage %= RUNDE;
        }
        if self.auf > 0 {
            self.auf -= 1;
            self.riss = (self.riss + self.hub).min(1.0);
        } else {
            #[cfg(test)]
            let c = if self.steht { 1.0 } else { self.c_riss };
            #[cfg(not(test))]
            let c = self.c_riss;
            self.riss *= c;
            if self.riss < 1.0e-6 {
                self.riss = 0.0;
            }
        }
        self.schuss *= self.c_schuss;
        if self.schuss < 1.0e-4 {
            self.schuss = 0.0;
        }
        match self.stufe {
            KLINGT if self.amp < self.bis && self.auf > 0 => {
                self.amp = (self.amp + TAKT as f32 / (TON_AUF_S * self.fs)).min(self.bis);
            }
            KLINGT => self.amp *= self.c_ab,
            LOSGELASSEN => self.amp *= self.c_los,
            _ => self.amp = 0.0,
        }
        if self.amp < ENDE && self.auf == 0 {
            self.amp = 0.0;
            // Eine gehaltene Note, die im Takt neu beißt, wartet still auf den nächsten Biss.
            if !beisst_nach {
                self.stufe = LETZTER;
            }
        }
        self.ton += self.c_gleit * (self.ton_ziel - self.ton);
    }

    /// Rechnet die nächsten sechzehn Frames in den Taktpuffer.
    fn takt(&mut self, leitung: &mut [f32]) {
        let Some(mut s) = Speicher::neu(leitung) else {
            self.verstumme();
            return;
        };
        let doppelt = self.innen > self.fs;
        let werte = if doppelt { WERTE } else { TAKT };
        let hoechster = ZAEHNE.len() - 2;

        if self.einzug.zieht_ein() {
            s.leere();
            *s.ist = self.ziel;
            s.zahn[0] = self.ziel[Z_ZAHN];
            let zelle = (s.zahn[0] as usize).min(hoechster);
            *s.stand = self.stand(s.ist, s.zahn[0], zelle).0;
            // Die Mitte beginnt immer bei null, die Paare verstreut: Der Anriss sitzt, der Schwarm lebt.
            let mut saat = self.saat;
            for (i, p) in s.phase.iter_mut().enumerate() {
                saat = splitmix32(saat);
                *p = f32::from_bits(if i == 0 { 0 } else { saat });
            }
            *s.pegel = gewichte(s.ist[Z_BREITE]);
        }

        for (i, z) in s.ist.iter_mut().zip(&self.ziel) {
            let d = z - *i;
            *i = if d.abs() < 1.0e-5 {
                *z
            } else {
                *i + self.c_glatt * d
            };
        }
        self.huellen();

        let (von, soll) = (s.zahn[0], s.ist[Z_ZAHN]);
        let zelle = if soll >= von {
            von.floor()
        } else {
            von.ceil() - 1.0
        };
        let zelle = zelle.clamp(0.0, hoechster as f32);
        // Kein `clamp`: Eine Grenze, die keine Zahl ist, bräche dort den Tonfaden ab. So bleibt der Wunsch stehen.
        s.zahn[0] = soll.max(zelle).min(zelle + 1.0);
        let zelle = zelle as usize;

        let mut alt = *s.stand;
        let (neu, sicht) = self.stand(s.ist, s.zahn[0], zelle);
        *s.stand = neu;
        [self.hub_jetzt, self.filter_hz] = sicht;
        // Am Übergang zweier Zähne heißt derselbe Zahn einmal B und einmal A.
        let x = rasten((von - zelle as f32).clamp(0.0, 1.0));
        let biss = alt[S_BISS_A] + alt[S_BISS_B];
        (alt[S_BISS_A], alt[S_BISS_B]) = (biss * (1.0 - x), biss * x);

        let mut klang = [[V4::gleich(0.0); BLOECKE]; 3];
        self.bahnen(&mut s, &alt, &neu, zelle, &mut klang, werte);
        self.weg(&mut s, &alt, &neu, &klang, werte);

        if self.stufe == LETZTER {
            self.stufe = RUHE;
        }
        // Ein ungültiger Wert färbt die Summe; jeder gültige bleibt weit unter ihrer Grenze.
        let mut summe = V4::gleich(0.0);
        for x in s.puffer.as_chunks::<4>().0 {
            summe = summe + V4::von(x).betrag();
        }
        if summe.feld().iter().all(|x| x.is_finite()) {
            self.stelle = 0;
        } else {
            self.verstumme();
        }
    }

    /// Alle Bahnen und der reine Grundton der tiefen Lage.
    fn bahnen(
        &self,
        s: &mut Speicher,
        alt: &[f32; STAND],
        neu: &[f32; STAND],
        zelle: usize,
        [links, rechts, druck]: &mut [[V4; BLOECKE]; 3],
        werte: usize,
    ) {
        let bloecke = werte / 4;
        let rampe = |i: usize| Rampe::alle(alt[i], neu[i], werte);
        let form = Form {
            koerper: rampe(S_KOERPER),
            biss_a: rampe(S_BISS_A),
            biss_b: rampe(S_BISS_B),
            rauheit: rampe(S_RAUHEIT),
            rest: rampe(S_REST),
            zahn: [ZAEHNE[zelle], ZAEHNE[zelle + 1]],
            rau: alt[S_RAUHEIT] > 0.0 || neu[S_RAUHEIT] > 0.0,
            zwei: alt[S_BISS_B] > 0.0 || neu[S_BISS_B] > 0.0,
        };
        let breit = alt[S_BREITE] > 0.0 || neu[S_BREITE] > 0.0;
        let vorher = *s.pegel;
        if vorher[2 * BAHNEN] != neu[S_BREITE] {
            *s.pegel = gewichte(neu[S_BREITE]);
        }
        let n = werte as u32;
        let bahn: [Bahn; BAHNEN] = core::array::from_fn(|i| {
            // Die halbe Trägerfrequenz: Eine Phase zählt zwei Umläufe.
            let schritt = |s: &[f32; STAND]| {
                let x = VERSATZ[i] * CENT * s[S_BREITE] * (core::f32::consts::LN_2 / 1200.0);
                (0.5 * s[S_F] * (1.0 + x * (1.0 + 0.5 * x)) * 4_294_967_296.0) as u32
            };
            let (a, b) = (schritt(alt), schritt(neu));
            let d = ((i64::from(b) - i64::from(a)) / werte as i64) as i32 as u32;
            let phase = s.phase[i].to_bits();
            s.phase[i] = f32::from_bits(
                phase
                    .wrapping_add(a.wrapping_mul(n))
                    .wrapping_add(d.wrapping_mul(n * (n - 1) / 2)),
            );
            Bahn {
                phase,
                schritt: a,
                d,
                g: [&vorher, &*s.pegel].map(|p| [p[2 * i], p[2 * i + 1]]),
            }
        });
        if alt[S_DRUCK] > 0.0 || neu[S_DRUCK] > 0.0 {
            let b = bahn[0];
            let mut p = Lauf::neu(
                b.phase.wrapping_mul(2),
                b.schritt.wrapping_mul(2),
                b.d.wrapping_mul(2),
            );
            let mut g = Rampe::neu(alt[S_DRUCK], neu[S_DRUCK], werte);
            for x in druck.iter_mut().take(bloecke) {
                *x = g.weiter() * sinus4(versetzt(p.weiter()));
            }
        }
        let aus = (links, rechts);
        if breit {
            schwarm::<{ BAHNEN * BLOECKE }>(aus, &form, &bahn, werte);
        } else {
            schwarm::<BLOECKE>(aus, &form, &bahn[..1], werte);
        }
    }

    /// Filter, Kennlinie, Grundton, Lautstärke, zurück auf die Rate des Geräts.
    fn weg(
        &self,
        s: &mut Speicher,
        alt: &[f32; STAND],
        neu: &[f32; STAND],
        [links, rechts, druck]: &[[V4; BLOECKE]; 3],
        werte: usize,
    ) {
        let g4 = V4::gleich;
        let vier =
            |x: &[f32], i: usize| V4::von(&[x[4 * i], x[4 * i + 1], x[4 * i + 2], x[4 * i + 3]]);
        let mut z = [vier(s.filter, 0), vier(s.filter, 1)];
        let mut warten = V4::von(s.warten);
        let (mut v1, mut w1) = (vier(s.kennlinie, 0), vier(s.kennlinie, 1));
        let mut halb = [
            vier(s.halbband, 0),
            vier(s.halbband, 1),
            vier(s.halbband, 2),
        ];
        let [h0, h1, h2, h3, h4] = HALBBAND;
        let hk = [
            V4::von(&[h0, h0, h1, h1]),
            V4::von(&[h2, h2, h3, h3]),
            V4::von(&[h4, h4, 1.0, 1.0]),
        ];
        let doppelt = self.innen > self.fs;
        let mut vor = Rampe::neu(alt[S_DRIVE], neu[S_DRIVE], werte);
        let mut hinter = Rampe::neu(alt[S_HINTER], neu[S_HINTER], werte);
        let mut amp = Rampe::neu(alt[S_AMP], neu[S_AMP], werte);

        let bloecke = werte / 4;
        // Filter: beide Stufen nebeneinander, die zweite rechnet einen Wert später. So geht beides in einem Zug.
        let mut klang = [[g4(0.0); 2]; BLOECKE];
        for (i, klang) in klang.iter_mut().enumerate().take(bloecke) {
            // Die Beiwerte gelten je vier Werte.
            let t = (4 * i + 2) as f32 / werte as f32;
            let g = g4(alt[S_G] + (neu[S_G] - alt[S_G]) * t);
            let k = alt[S_K] + (neu[S_K] - alt[S_K]) * t;
            let k = V4::von(&[STUFE1_K, STUFE1_K, k, k]);
            // Trapezform (Zavalishin), nach dem nächsten Zustand aufgelöst: zwei Rechnungen Tiefe statt fünf.
            let eins = g4(1.0);
            let a1 = eins.durch(eins + g * (g + k));
            let a2 = g * a1;
            let a3 = g * a2;
            let (b2, b3) = (a2 + a2, a3 + a3);
            let (m1, m2, h) = (a1 + a1 - eins, eins - b3, eins - a3);
            let mut stufen = |x: V4| {
                let [z1, z2] = z;
                z = [(m1 * z1 - b2 * z2) + b2 * x, (b2 * z1 + m2 * z2) + b3 * x];
                (a2 * z1 + h * z2) + a3 * x
            };
            for (klang, x) in klang.iter_mut().zip(V4::verschraenkt(links[i], rechts[i])) {
                let y0 = stufen(V4::unten(x, warten));
                let y1 = stufen(V4::naht(x, y0));
                warten = y1;
                *klang = V4::oben(y0, y1);
            }
        }
        // Kennlinie x/√(1 + x²) als Mittel über jeden Schritt (der Quotient geht ohne Division durch null auf), dahinter der
        // Grundton und die Lautstärke.
        for (i, klang) in klang.iter_mut().enumerate().take(bloecke) {
            let doppelt = |x: V4| V4::verschraenkt(x, x);
            let (vor, hinter) = (doppelt(vor.weiter()), doppelt(hinter.weiter()));
            let (unten, amp) = (doppelt(druck[i]), doppelt(amp.weiter()));
            for j in 0..2 {
                let v = klang[j] * vor[j];
                let w = (g4(1.0) + v * v).wurzel();
                let y = (V4::naht(v1, v) + v).durch(V4::naht(w1, w) + w) * hinter[j];
                (v1, w1) = (v, w);
                klang[j] = (y + unten[j]) * amp[j];
            }
        }
        // Zurück auf die Rate des Geräts: zwei Allpassketten nebeneinander, vorn der jüngere Wert, hinten der ältere.
        let paare = klang.as_flattened();
        for (i, aus) in s.puffer.as_chunks_mut::<4>().0.iter_mut().enumerate() {
            if doppelt {
                let mut frame = |y: V4| {
                    let mut x = V4::naht(y, y);
                    for (z, c) in halb.iter_mut().zip(hk) {
                        let y = c * x + *z;
                        *z = x - c * y;
                        x = y;
                    }
                    x + V4::oben(x, x)
                };
                let (a, b) = (frame(paare[2 * i]), frame(paare[2 * i + 1]));
                *aus = (V4::unten(a, b) * g4(0.5)).feld();
            } else {
                *aus = paare[i].feld();
            }
        }
        let rein = |x: V4| x.feld().map(|x| if x.abs() < KLEIN { 0.0 } else { x });
        for (i, z) in z.into_iter().enumerate() {
            s.filter[4 * i..4 * i + 4].copy_from_slice(&rein(z));
        }
        *s.warten = rein(warten);
        s.kennlinie[..4].copy_from_slice(&rein(v1));
        s.kennlinie[4..].copy_from_slice(&w1.feld());
        for (i, z) in halb.into_iter().enumerate() {
            s.halbband[4 * i..4 * i + 4].copy_from_slice(&rein(z));
        }
    }

    #[inline]
    pub fn gewicht(&self) -> u8 {
        super::katalog::gewicht_aus_ns(if self.ziel[Z_BREITE] > 0.0 { 117 } else { 48 })
    }
}

/// Pegel jeder Bahn links und rechts bei der Breite `b`: gleiche Leistung über alle Bahnen, die Mitte trägt. Die Seiten
/// stehen immer außen; mit der Breite werden sie lauter und verstimmen sich weiter.
fn gewichte(b: f32) -> [f32; 2 * BAHNEN + 1] {
    // Leistung aller vier Seitenbahnen: null bei schmal, drei Viertel bei voller Breite.
    let seite = 0.75 * b * (2.0 - b);
    let mut g = [0.0; 2 * BAHNEN + 1];
    for (i, ort) in ORT.iter().enumerate() {
        let teil = if i == 0 { 1.0 - seite } else { 0.25 * seite };
        let pegel = (2.0 * teil).sqrt();
        let x = 0.125 * (1.0 + ort);
        g[2 * i] = pegel * sinus(0.25 - x);
        g[2 * i + 1] = pegel * sinus(x);
    }
    g[2 * BAHNEN] = b;
    g
}

/// Wie viel reiner Grundton in der verbogenen Schwingung steckt: ihr Mittel mal `2·sin φ` über einen Umlauf. Sie ist
/// ungerade, darum genügt der halbe; mit einem halben Zahn dauert er doppelt so lang. `ordnungen`: wie viele Teiltöne sie
/// trägt; mehr Stützstellen als das machen das Mittel genau.
#[inline]
fn grundanteil(s: &[f32; STAND], zahn: [u32; 2], ordnungen: f32) -> f32 {
    let halbe = (zahn[0] % 2 == 1 && s[S_BISS_A] > 0.0) || (zahn[1] % 2 == 1 && s[S_BISS_B] > 0.0);
    // 32 Stützstellen je halbem Umlauf des Trägers, bei vielen Teiltönen 64.
    let fein = ordnungen > 60.0;
    let um: u32 = if fein { 1 << 24 } else { 2 << 24 };
    let gruppen = (1 + u32::from(fein)) * (1 + u32::from(halbe));
    let summe: f32 = (0..gruppen)
        .map(|i| grundsumme(s, zahn, um / 2 + i * 32 * um, um))
        .sum();
    summe / (16 * gruppen) as f32
}

/// Die Summe von `y·sin φ` über 32 Stützstellen: ab der Phase `ab` (über zwei Umläufe) im Abstand `um`.
#[inline(never)]
fn grundsumme(s: &[f32; STAND], zahn: [u32; 2], ab: u32, um: u32) -> f32 {
    let alle = |i: usize| [V4::gleich(s[i]); BLOECKE];
    let lauf = |m: u32| {
        let mut l = Lauf::neu(m.wrapping_mul(ab), m.wrapping_mul(um), 0);
        core::array::from_fn::<V4, BLOECKE, _>(|_| versetzt(l.weiter()))
    };
    let (rauheit, rau) = (alle(S_RAUHEIT), s[S_RAUHEIT] > 0.0);
    let (a, b) = (V4::gleich(s[S_BISS_A]), V4::gleich(s[S_BISS_B]));
    let mut weg = zahnform(&lauf(zahn[0]), &rauheit, rau).map(|z| z * a);
    if s[S_BISS_B] > 0.0 {
        for (w, z) in weg.iter_mut().zip(zahnform(&lauf(zahn[1]), &rauheit, rau)) {
            *w = *w + z * b;
        }
    }
    let (y, grund) = schwingung(&lauf(2), &alle(S_KOERPER), &weg);
    let mut summe = V4::gleich(0.0);
    for (y, g) in y.iter().zip(grund) {
        summe = summe + *y * g;
    }
    summe.feld().iter().sum()
}
