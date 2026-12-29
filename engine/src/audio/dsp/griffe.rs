//! Die Griffe: Live-Effekte, die wirken, solange man sie hält — immer im Takt.
//!
//! Echtzeit-Zone. Aller Speicher (Ringspeicher, Hall) entsteht in [`Griffe::neu`] und wird dort beschrieben; danach wird nur gerechnet:
//! keine Allokation, kein Lock, kein I/O, jeder Zugriff maskiert.
//!
//! ## Die feste Reihenfolge
//!
//! `Zeitgriff → Echo-Wurf → Zerlegen → Tauchgang → Höhenflug → Takttor → Drop`; das Tor steht hinten, damit es auch den stehenden Hall des
//! Höhenflugs im Takt öffnet, und der Drop ganz am Ende, damit in seiner Stille auch der schweigt. Sein Wirbel ist eine Scheibe wie beim
//! Stottern (`griffe/drop.rs`).

mod drop;

use std::f32::consts::PI;

use super::mixkern::beschrieben;
use serde::{Deserialize, Serialize};

pub const GRIFFE: usize = 15;
pub const ZUGLEICH: usize = 3;
/// Wie viele Muster das Takttor kennt (am Pult gezählt 1 bis 8).
pub const TORMUSTER: usize = 8;
/// Jeder Übergang: Drücken, Loslassen, Wechsel des Zeitgriffs.
const BLENDE_MS: f32 = 8.0;
/// Die Naht einer wiederholten Scheibe.
const NAHT_MS: f32 = 4.0;
/// Schläge je Takt.
const TAKT: f64 = 4.0;
/// Länge des Ringspeichers, höchstens.
const RING_SEKUNDEN: f32 = 8.0;
/// So viele Echo-Würfe klingen zugleich aus: Wer schnell hintereinander wirft, schneidet keinem hörbar den Schwanz ab.
const WUERFE: usize = 4;
/// Über so viele Frames blendet eine Lesestelle an der Lücke im Ring zum Original.
const LUECKENRAND: f32 = 128.0;

/// Ein Griff. Die Nummer ist die Stelle in der Statusmaske.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[repr(u8)]
pub enum Griff {
    /// Der laufende Schlag wiederholt sich.
    Stottern4,
    Stottern8,
    Stottern16,
    Stottern32,
    /// Achteltriole: drei je Schlag.
    Stottern8t,
    /// Sechzehnteltriole: sechs je Schlag.
    Stottern16t,
    /// Das Band läuft aus und steht auf einem Sechzehntel.
    Bandstopp,
    /// Das Band läuft an und liegt danach einen Schlag später genau im Takt.
    Anlauf,
    /// Je zwei Schläge rückwärts.
    Rueckwaerts,
    /// Sechzehn Schritte je Takt auf und zu, acht Muster.
    Takttor,
    /// Gröbere Abtastung und weniger Stufen, bandbegrenzt.
    Zerlegen,
    Hoehenflug,
    Tauchgang,
    /// Der letzte Schlag fliegt als Echo weiter, das Original schweigt.
    Echowurf,
    /// Halten spannt über vier Takte; landen macht einen Schlag Stille und schlägt auf der nächsten Eins ein.
    Drop,
}

impl Griff {
    pub const ALLE: [Griff; GRIFFE] = [
        Griff::Stottern4,
        Griff::Stottern8,
        Griff::Stottern16,
        Griff::Stottern32,
        Griff::Stottern8t,
        Griff::Stottern16t,
        Griff::Bandstopp,
        Griff::Anlauf,
        Griff::Rueckwaerts,
        Griff::Takttor,
        Griff::Zerlegen,
        Griff::Hoehenflug,
        Griff::Tauchgang,
        Griff::Echowurf,
        Griff::Drop,
    ];

    /// Die Länge der wiederholten Scheibe in Schlägen, `None` für alles außer Stottern.
    fn scheibe(self) -> Option<f64> {
        Some(match self {
            Griff::Stottern4 => 1.0,
            Griff::Stottern8 => 0.5,
            Griff::Stottern16 => 0.25,
            Griff::Stottern32 => 0.125,
            Griff::Stottern8t => 1.0 / 3.0,
            Griff::Stottern16t => 1.0 / 6.0,
            _ => return None,
        })
    }

    fn ist_zeitgriff(self) -> bool {
        self.scheibe().is_some()
            || matches!(self, Griff::Bandstopp | Griff::Anlauf | Griff::Rueckwaerts)
    }
}

/// Wo der Griff sitzt: in der Summe des Sequenzers oder in der Summe des Pults (vor Summenregler und Limiter).
#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
#[repr(u8)]
pub enum GriffOrt {
    Studio,
    Pult,
}

impl GriffOrt {
    pub const ALLE: [GriffOrt; 2] = [GriffOrt::Studio, GriffOrt::Pult];

    pub fn index(self) -> usize {
        self as usize
    }
}

/// Wann ein Griff einsetzt.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum GriffStart {
    /// Mit dem Finger. Gerechnet wird trotzdem im Raster.
    #[default]
    Sofort,
    /// Auf dem nächsten Schlag.
    Schlag,
    /// Auf der nächsten Eins.
    Takt,
}

#[derive(Debug, Clone, Copy, PartialEq)]
pub struct GriffDruck {
    pub griff: Griff,
    /// 0 bis 1.
    pub staerke: f32,
    /// Muster des Takttors, 0 bis 7.
    pub muster: u8,
    pub start: GriffStart,
    /// Nach so vielen Schlägen löst der Griff sich selbst, auf den Frame genau.
    pub schlaege: f32,
}

/// Wo ein gehaltener oder landender Drop steht, für die Anzeige.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct DropStand {
    /// Ab 16 ist die Spannung voll; er zählt weiter im Takt.
    pub schlaege: f32,
    /// Ein Schlag in Sekunden.
    pub schlag_s: f32,
    pub eins_s: Option<f32>,
}

/// Der Takt, in dem gerechnet wird.
#[derive(Debug, Clone, Copy)]
struct Raster {
    eins: f64,
    schlag: f64,
    /// Schläge bis zur nächsten Eins: vier, unter 60 BPM acht halbe ([`Griffe::setze_takt`]).
    takt: f64,
}

impl Raster {
    fn lage(&self, t: u64) -> f64 {
        (t as f64 - self.eins) / self.schlag
    }

    /// Der ideale Frame einer Lage.
    fn frame(&self, lage: f64) -> f64 {
        self.eins + lage * self.schlag
    }

    /// Die nächste Grenze im Raster `teil` (in Schlägen), frühestens `frueh` Schläge nach `t`.
    fn naechste(&self, t: u64, teil: f64, frueh: f64) -> f64 {
        // Das kleine Minus: Wer genau auf der Grenze steht, meint diese und nicht die nächste.
        self.frame(((self.lage(t) + frueh) / teil - 1e-6).ceil() * teil)
    }
}

/// Sanfte Blende aus einem linearen Anteil.
#[inline]
fn weich(x: f32) -> f32 {
    x * x * (3.0 - 2.0 * x)
}

#[inline]
fn misch(a: [f32; 2], b: [f32; 2], w: f32) -> [f32; 2] {
    [a[0] + (b[0] - a[0]) * w, a[1] + (b[1] - a[1]) * w]
}

/// Unter diesem Betrag gilt ein Zustand als ausgeklungen.
const STILL: f32 = 1e-18;

#[inline]
fn geraeumt(x: f32) -> f32 {
    if x.abs() < STILL { 0.0 } else { x }
}

/// Der Ringspeicher: hört immer mit, `t` ist die Uhr.
#[derive(Debug)]
struct Ring {
    puffer: Vec<[f32; 2]>,
    maske: usize,
    /// Der Frame, der gerade gerechnet wird.
    t: u64,
    /// Davor steht nichts, was hierher gehört.
    gueltig_ab: u64,
    /// Bis hier hat der Ring gestanden: Keine neue Scheibe beginnt davor.
    luecke_bis: u64,
    /// Eine gehaltene Scheibe wäre sonst überschrieben worden: Der Ring schreibt gerade nicht.
    steht: bool,
}

impl Ring {
    fn neu(abtastrate: f32) -> Self {
        // Die größte Zweierpotenz, die nicht über acht Sekunden geht (48 kHz: 5,5 s).
        let hoechstens = (abtastrate.max(8_000.0) * RING_SEKUNDEN) as usize;
        let n = (hoechstens / 2 + 1).next_power_of_two();
        Self {
            puffer: beschrieben(n, [0.0; 2]),
            maske: n - 1,
            t: n as u64,
            gueltig_ab: n as u64,
            luecke_bis: 0,
            steht: false,
        }
    }

    /// Ein kranker Frame wird als Stille abgelegt: Sonst läse ihn später ein Echo und bliebe krank.
    #[inline]
    fn schreibe(&mut self, x: [f32; 2]) {
        let i = self.t as usize & self.maske;
        if let Some(p) = self.puffer.get_mut(i) {
            *p = if x[0].is_finite() && x[1].is_finite() {
                x
            } else {
                [0.0; 2]
            };
        }
    }

    /// Was an `pos` liegt, soweit es dort hingehört: In die Lücke hat der Ring nicht geschrieben, dort bleibt das
    /// Original. Ohne Lücke steht hier ein Vergleich, und kein Bit ändert sich.
    #[inline]
    fn oder(&self, original: [f32; 2], gelesen: [f32; 2], pos: u64) -> [f32; 2] {
        let da = pos.saturating_sub(self.luecke_bis) as f32 / LUECKENRAND;
        if da >= 1.0 {
            gelesen
        } else {
            misch(original, gelesen, da)
        }
    }

    /// Der Frame `pos`; Stille, wo nichts steht.
    #[inline]
    fn lies(&self, pos: u64) -> [f32; 2] {
        if pos < self.gueltig_ab || pos > self.t {
            return [0.0; 2];
        }
        self.puffer
            .get(pos as usize & self.maske)
            .copied()
            .unwrap_or([0.0; 2])
    }

    /// Zwischen den Frames: kubisch nach Catmull und Rom.
    #[inline]
    fn lies_zwischen(&self, pos: f64) -> [f32; 2] {
        let i = pos.floor();
        let x = (pos - i) as f32;
        let i = i as u64;
        let (a, b, c, d) = (
            self.lies(i.saturating_sub(1)),
            self.lies(i),
            self.lies(i + 1),
            self.lies(i + 2),
        );
        let mut aus = [0.0; 2];
        for k in 0..2 {
            let m = c[k] - a[k];
            aus[k] = b[k]
                + 0.5
                    * x
                    * (m + x
                        * (2.0 * a[k] - 5.0 * b[k] + 4.0 * c[k] - d[k]
                            + x * (3.0 * (b[k] - c[k]) + d[k] - a[k])));
        }
        aus
    }
}

#[derive(Debug, Clone, Copy)]
enum Lesart {
    /// Das Original.
    Original,
    /// Die Scheibe ab `start`, Runde für Runde.
    Scheibe {
        basis: f64,
        laenge: f64,
        start: u64,
        runde: u32,
        letzte: u64,
        naechste: u64,
        rueckwaerts: bool,
        /// Um so viel schneller liest sie: 1, außer beim Wirbel des Drops.
        tempo: f64,
    },
    /// Rückwärts ab `von`, bis zur nächsten Grenze.
    Rueck {
        von: u64,
        alt_von: Option<u64>,
        naechste: f64,
        laenge: f64,
    },
    /// Das Band: eine Lesestelle mit eigenem Tempo.
    Band {
        pos: f64,
        seit: u64,
        dauer: f64,
        anlauf: bool,
    },
}

#[derive(Debug, Clone, Copy, PartialEq)]
enum Wunsch {
    Original,
    Griff(Griff, bool),
    Veraltet,
}

/// Der Zustand eines Griffs.
#[derive(Debug, Clone, Copy)]
struct Halt {
    an: bool,
    /// Linear 0 bis 1; `weich` macht die Kurve.
    blende: f32,
    /// Geglättet.
    staerke: f32,
    staerke_ziel: f32,
    /// Reihenfolge der Drücke.
    nummer: u32,
    gedrueckt: u64,
    seit: u64,
    /// Wo die Fahrt ankommt (Höhenflug, Tauchgang).
    bis: f64,
    start: GriffStart,
    ab: Option<u64>,
    ende: Option<u64>,
    schlaege: f32,
    muster: u8,
}

const LEERER_HALT: Halt = Halt {
    an: false,
    blende: 0.0,
    staerke: 1.0,
    staerke_ziel: 1.0,
    nummer: 0,
    gedrueckt: 0,
    seit: 0,
    bis: 0.0,
    start: GriffStart::Sofort,
    ab: None,
    ende: None,
    schlaege: 0.0,
    muster: 0,
};

/// Die acht Muster des Tors: sechzehn Schritte mit Pegel, dazu wie lange ein Schritt offen steht. Ein voller Schritt
/// (1.0) hängt am nächsten.
const TORE: [([f32; 16], f32); TORMUSTER] = [
    // 1 Achtel: auf, zu.
    (
        [
            1., 0., 1., 0., 1., 0., 1., 0., 1., 0., 1., 0., 1., 0., 1., 0.,
        ],
        1.0,
    ),
    // 2 Sechzehntel, kurz.
    ([1.0; 16], 0.55),
    // 3 Offbeat: die Eins jedes Schlags bleibt frei.
    (
        [
            0., 0., 1., 1., 0., 0., 1., 1., 0., 0., 1., 1., 0., 0., 1., 1.,
        ],
        1.0,
    ),
    // 4 Galopp: das zweite Sechzehntel fehlt.
    (
        [
            1., 0., 1., 1., 1., 0., 1., 1., 1., 0., 1., 1., 1., 0., 1., 1.,
        ],
        0.7,
    ),
    // 5 Drei gegen vier.
    (
        [
            1., 1., 0., 1., 1., 0., 1., 1., 0., 1., 1., 0., 1., 1., 0., 1.,
        ],
        0.8,
    ),
    // 6 Pumpen: steigt über den Schlag.
    (
        [
            0., 0.35, 0.7, 1., 0., 0.35, 0.7, 1., 0., 0.35, 0.7, 1., 0., 0.35, 0.7, 1.,
        ],
        1.0,
    ),
    // 7 Trance: der klassische Lauf mit Lücken.
    (
        [
            1., 0., 1., 1., 0., 1., 1., 0., 1., 0., 1., 1., 0., 1., 0.6, 1.,
        ],
        0.75,
    ),
    // 8 Anrollen: Viertel, Achtel, Sechzehntel.
    (
        [
            1., 1., 0., 0., 1., 1., 0., 0., 1., 0., 1., 0., 1., 0.7, 0.85, 1.,
        ],
        0.8,
    ),
];

/// Ein Zustandsvariablenfilter nach der Trapezregel (Zavalishin): `g = tan(π·f/fs)`, `k = 1/Q`.
#[derive(Debug, Clone, Copy, Default)]
struct Filter {
    a: [f32; 2],
    b: [f32; 2],
}

#[derive(Debug, Clone, Copy, Default)]
struct Beiwert {
    g: f32,
    k: f32,
    nenner: f32,
}

impl Beiwert {
    fn neu(hz: f32, guete: f32, rate: f32) -> Self {
        let g = (PI * (hz / rate).clamp(1e-5, 0.49)).tan();
        let k = 1.0 / guete.max(0.3);
        Self {
            g,
            k,
            nenner: 1.0 / (1.0 + g * (g + k)),
        }
    }
}

impl Filter {
    /// (Tiefpass, Hochpass).
    #[inline]
    fn schritt(&mut self, x: [f32; 2], w: Beiwert) -> ([f32; 2], [f32; 2]) {
        let mut tief = [0.0; 2];
        let mut hoch = [0.0; 2];
        for i in 0..2 {
            let h = (x[i] - self.a[i] * (w.g + w.k) - self.b[i]) * w.nenner;
            let v = w.g * h;
            let band = v + self.a[i];
            self.a[i] = band + v;
            let v = w.g * band;
            tief[i] = v + self.b[i];
            self.b[i] = tief[i] + v;
            hoch[i] = h;
        }
        (tief, hoch)
    }

    /// Der Bandpass, in der Mitte Eins.
    #[inline]
    fn band(&mut self, x: [f32; 2], w: Beiwert) -> [f32; 2] {
        let (tief, hoch) = self.schritt(x, w);
        [x[0] - tief[0] - hoch[0], x[1] - tief[1] - hoch[1]]
    }

    fn leeren(&mut self) {
        *self = Self::default();
    }

    fn raeume(&mut self) {
        for z in self.a.iter_mut().chain(&mut self.b) {
            *z = geraeumt(*z);
        }
    }
}

/// Grundlängen der acht Leitungen bei 48 kHz (Primzahlen, 61 bis 123 ms).
const LEITUNGEN: [f32; 8] = [
    2939.0, 3259.0, 3623.0, 4021.0, 4463.0, 4951.0, 5393.0, 5903.0,
];
/// Die Streuer davor, je Seite drei.
const STREUER: [[f32; 3]; 2] = [[151.0, 401.0, 1087.0], [173.0, 443.0, 1009.0]];

/// Eine Leitung fester Länge.
#[derive(Debug)]
struct Leitung {
    puffer: Vec<f32>,
    i: usize,
}

impl Leitung {
    fn neu(laenge: f32) -> Self {
        Self {
            puffer: beschrieben((laenge as usize).max(1), 0.0),
            i: 0,
        }
    }

    #[inline]
    fn lies(&self) -> f32 {
        self.puffer.get(self.i).copied().unwrap_or(0.0)
    }

    #[inline]
    fn schreibe(&mut self, x: f32) {
        if let Some(p) = self.puffer.get_mut(self.i) {
            *p = geraeumt(x);
        }
        self.i += 1;
        if self.i >= self.puffer.len() {
            self.i = 0;
        }
    }
}

/// Der Hall des Höhenflugs: acht verkoppelte Leitungen, die ganz einfrieren können (verlustfreie Kopplung, Dämpfung
/// aus, Eingang zu).
#[derive(Debug)]
struct Frosthall {
    leitungen: [Leitung; 8],
    streuer: [[Leitung; 3]; 2],
    daempfer: [f32; 8],
    pegel: f32,
}

impl Frosthall {
    fn neu(abtastrate: f32) -> Self {
        let m = abtastrate / 48_000.0;
        Self {
            leitungen: std::array::from_fn(|i| Leitung::neu(LEITUNGEN[i] * m)),
            streuer: std::array::from_fn(|s| {
                std::array::from_fn(|i| Leitung::neu(STREUER[s][i] * m))
            }),
            daempfer: [0.0; 8],
            pegel: 0.0,
        }
    }

    fn ruht(&self) -> bool {
        self.pegel < 2e-5
    }

    /// `eis` 0: Hall mit `halten` je Umlauf; 1: eingefroren.
    #[inline]
    fn schritt(&mut self, x: [f32; 2], halten: f32, eis: f32) -> [f32; 2] {
        let mut ein = x;
        for (seite, wert) in self.streuer.iter_mut().zip(&mut ein) {
            for leitung in seite {
                let alt = leitung.lies();
                let v = *wert - 0.6 * alt;
                leitung.schreibe(v);
                *wert = alt + 0.6 * v;
            }
        }
        let mut werte = [0.0f32; 8];
        for (w, l) in werte.iter_mut().zip(&self.leitungen) {
            *w = l.lies();
        }
        // Householder: verlustfrei, jede Leitung hört jede.
        let summe = werte.iter().sum::<f32>() * 0.25;
        let g = halten + (1.0 - halten) * eis;
        // Die Dämpfung nimmt Höhen weg.
        let d = 0.42 * (1.0 - eis);
        for (i, ((l, w), z)) in self
            .leitungen
            .iter_mut()
            .zip(&werte)
            .zip(&mut self.daempfer)
            .enumerate()
        {
            let r = w - summe;
            *z = r + (*z - r) * d;
            l.schreibe(*z * g + ein[i & 1] * 0.5);
        }
        let aus = [
            (werte[0] - werte[2] + werte[4] - werte[6]) * 0.5,
            (werte[1] - werte[3] + werte[5] - werte[7]) * 0.5,
        ];
        self.pegel = [aus[0], aus[1], ein[0], ein[1]]
            .iter()
            .fold(self.pegel * 0.9998, |m, x| m.max(x.abs()));
        aus
    }
}

/// Ein fliegendes Echo: ein Fenster des Rings, das alle drei Viertelschläge leiser wiederkommt.
#[derive(Debug, Clone, Copy)]
struct Wurf {
    lebt: bool,
    /// Hält noch (sonst klingt es aus).
    haelt: bool,
    ende: u64,
    laenge: f64,
    abstand: f64,
    huelle: f32,
    oben: f32,
    unten: f32,
    dunkel: [f32; 2],
    duenn: [f32; 2],
}

const LEERER_WURF: Wurf = Wurf {
    lebt: false,
    haelt: false,
    ende: 0,
    laenge: 1.0,
    abstand: 1.0,
    huelle: 0.0,
    oben: 1.0,
    unten: 0.0,
    dunkel: [0.0; 2],
    duenn: [0.0; 2],
};

/// Der Zustand des Zerlegers.
#[derive(Debug, Clone, Copy, Default)]
struct Zerleger {
    vor: [Filter; 2],
    halt: [f32; 2],
    /// Der vorige Wert, noch nicht ausgegeben: Die Korrektur einer Stufe reicht einen Frame zurück.
    offen: [f32; 2],
    phase: f32,
    weite: f32,
    stufen: f32,
    beiwert: Beiwert,
}

/// Alle Griffe eines Orts.
#[derive(Debug)]
pub struct Griffe {
    rate: f32,
    /// Ob gerechnet werden muss: ein gehaltener, geplanter oder ausklingender Griff.
    aktiv: bool,
    ring: Ring,
    raster: Raster,
    /// Ein Raster, dessen Bezug ein Geräteframe ist; aufgelöst im ersten Frame des nächsten Blocks.
    raster_offen: Option<(u64, f64, f64)>,
    halte: [Halt; GRIFFE],
    zaehler: u32,
    /// Lineare Schrittweite der Blende je Frame.
    schritt: f32,
    naht: u64,
    gleiten: f32,

    wunsch: Wunsch,
    /// Der Wunsch, den `jetzt` erfüllt.
    gelesen: Wunsch,
    jetzt: Lesart,
    alt: Lesart,
    tiefe_jetzt: f32,
    tiefe_alt: f32,
    wechsel: f32,

    tor: f32,
    zerleger: Zerleger,
    tief: [Filter; 2],
    tief_wert: [Beiwert; 2],
    tief_pegel: f32,
    hoch: [Filter; 2],
    hoch_wert: [Beiwert; 2],
    eis: f32,
    hall: Frosthall,
    wuerfe: [Wurf; WUERFE],
    wurf: usize,
    drop: drop::Spannung,
}

impl Griffe {
    /// Steuerpfad: legt den Ringspeicher und den Hall an und beschreibt jede Seite.
    pub fn neu(abtastrate: f32) -> Self {
        let rate = abtastrate.max(8_000.0);
        let ring = Ring::neu(rate);
        Self {
            rate,
            aktiv: false,
            raster: Raster {
                eins: ring.t as f64,
                schlag: f64::from(rate) * 60.0 / 128.0,
                takt: TAKT,
            },
            ring,
            raster_offen: None,
            halte: [LEERER_HALT; GRIFFE],
            zaehler: 0,
            schritt: 1000.0 / (BLENDE_MS * rate),
            naht: (NAHT_MS * rate / 1000.0) as u64,
            gleiten: 1.0 - (-1000.0 / (12.0 * rate)).exp(),
            wunsch: Wunsch::Original,
            gelesen: Wunsch::Original,
            jetzt: Lesart::Original,
            alt: Lesart::Original,
            tiefe_jetzt: 0.0,
            tiefe_alt: 0.0,
            wechsel: 1.0,
            tor: 1.0,
            zerleger: Zerleger::default(),
            tief: [Filter::default(); 2],
            tief_wert: [Beiwert::default(); 2],
            tief_pegel: 1.0,
            hoch: [Filter::default(); 2],
            hoch_wert: [Beiwert::default(); 2],
            eis: 0.0,
            hall: Frosthall::neu(rate),
            wuerfe: [LEERER_WURF; WUERFE],
            wurf: 0,
            drop: drop::Spannung::neu(rate),
        }
    }

    /// Ob nichts gehalten, geplant oder am Ausklingen ist.
    #[inline]
    pub fn ruht(&self) -> bool {
        !self.aktiv
    }

    /// Welche Griffe gehalten sind, ein Bit je Nummer. Geplante zählen mit.
    pub fn maske(&self) -> u16 {
        self.halte
            .iter()
            .enumerate()
            .filter(|(_, h)| h.an || h.ab.is_some())
            .fold(0, |m, (i, _)| m | 1 << i)
    }

    /// Der Drop, solange ihn jemand hält oder er landet.
    pub fn dropstand(&self) -> Option<DropStand> {
        self.halte[Griff::Drop as usize]
            .an
            .then(|| self.drop.stand(self.raster, self.ring.t))
    }

    /// Stellt den Takt: Der nächste Frame liegt `lage` Schläge hinter einer Eins, ein Schlag dauert
    /// `schlag_frames`.
    pub fn setze_takt(&mut self, lage: f64, schlag_frames: f64) {
        if !(lage.is_finite() && schlag_frames.is_finite() && schlag_frames >= 64.0) {
            return;
        }
        // Ein Schlag länger als eine Sekunde (unter 60 BPM) passte nicht zweimal in den Ring: halbieren.
        let (mut schlag, mut takt) = (schlag_frames, TAKT);
        let mut lage = lage.rem_euclid(TAKT);
        while schlag > f64::from(self.rate) * 1.01 {
            schlag *= 0.5;
            takt *= 2.0;
            lage *= 2.0;
        }
        self.raster = Raster {
            eins: self.ring.t as f64 - lage * schlag,
            schlag,
            takt,
        };
        self.raster_offen = None;
    }

    /// Dasselbe mit der Schlagdauer in Sekunden.
    pub fn setze_takt_sekunden(&mut self, lage: f64, schlag_s: f64) {
        self.setze_takt(lage, schlag_s * f64::from(self.rate));
    }

    /// Dasselbe mit einem Geräteframe als Bezug.
    pub fn setze_takt_bei(&mut self, frame: u64, lage: f64, schlag_frames: f64) {
        self.raster_offen = Some((frame, lage, schlag_frames));
        // Ohne Griff läse sonst niemand den offenen Bezug; mit dem nächsten Druck gilt er.
    }

    /// Am ersten Frame eines Blocks: löst einen offenen Bezug auf. Ein Vergleich.
    #[inline]
    pub fn beginne_block(&mut self, geraeteframe: u64) {
        if let Some((frame, lage, schlag)) = self.raster_offen.take()
            && schlag > 0.0
        {
            let seit = geraeteframe as f64 - frame as f64;
            self.setze_takt(lage + seit / schlag, schlag);
            for i in 0..GRIFFE {
                let t = self.ring.t;
                let h = self.halte[i];
                if h.gedrueckt == t && (h.an || h.ab.is_some()) {
                    self.halte[i].ab = self.einsatz(h.start, t);
                    self.beginne(i, t);
                }
            }
        }
    }

    /// Ein Druck. Ein gehaltener Griff bekommt nur Stärke und Muster neu; er setzt nicht neu ein.
    ///
    /// Der Drop setzt immer mit dem Finger ein.
    pub fn druecke(&mut self, druck: GriffDruck) {
        let i = druck.griff as usize;
        let staerke = if druck.staerke.is_finite() {
            druck.staerke.clamp(0.0, 1.0)
        } else {
            1.0
        };
        let muster = druck.muster.min(TORMUSTER as u8 - 1);
        let t = self.ring.t;
        let ist_drop = druck.griff == Griff::Drop;
        let Some(h) = self.halte.get_mut(i) else {
            return;
        };
        if ist_drop && druck.start == GriffStart::Takt {
            if h.an {
                self.drop.lande();
            }
            return;
        }
        h.staerke_ziel = staerke;
        h.muster = muster;
        if h.an {
            if ist_drop {
                self.drop.halte_weiter(self.raster, t);
            }
            return;
        }
        // Mehr als drei zugleich: Der älteste geht.
        let offen = |h: &Halt| h.an || h.ab.is_some();
        if !offen(h)
            && self.halte.iter().filter(|h| offen(h)).count() >= ZUGLEICH
            && let Some((alt, _)) = self
                .halte
                .iter()
                .enumerate()
                .filter(|(_, h)| offen(h))
                .min_by_key(|(_, h)| h.nummer)
        {
            self.loese_nummer(alt);
        }
        self.zaehler = self.zaehler.wrapping_add(1);
        let start = if ist_drop {
            GriffStart::Sofort
        } else {
            druck.start
        };
        let ab = self.einsatz(start, t);
        let h = &mut self.halte[i];
        h.nummer = self.zaehler;
        h.gedrueckt = t;
        h.start = start;
        h.ab = ab;
        h.ende = None;
        h.schlaege = if druck.schlaege.is_finite() {
            druck.schlaege.clamp(0.0, 256.0)
        } else {
            0.0
        };
        if h.blende <= 0.0 {
            h.staerke = staerke;
        }
        self.aktiv = true;
        if ab.is_none() {
            self.beginne(i, t);
        }
    }

    /// Wann ein Druck einsetzt, `None`: jetzt.
    fn einsatz(&self, start: GriffStart, t: u64) -> Option<u64> {
        let teil = match start {
            GriffStart::Sofort => return None,
            GriffStart::Schlag => 1.0,
            GriffStart::Takt => self.raster.takt,
        };
        Some(self.raster.naechste(t, teil, 0.0).round() as u64)
    }

    pub fn loese(&mut self, griff: Griff) {
        self.loese_nummer(griff as usize);
    }

    pub fn loese_alle(&mut self) {
        for i in 0..GRIFFE {
            self.loese_nummer(i);
        }
    }

    fn loese_nummer(&mut self, i: usize) {
        let Some(h) = self.halte.get_mut(i) else {
            return;
        };
        h.ab = None;
        h.ende = None;
        if i == Griff::Drop as usize {
            self.drop.brich_ab(self.schritt);
        }
        if !h.an {
            return;
        }
        h.an = false;
        if i == Griff::Echowurf as usize {
            for w in &mut self.wuerfe {
                w.haelt = false;
            }
        }
        self.wunsch = self.wunsch_jetzt();
    }

    /// Der Griff setzt ein.
    fn beginne(&mut self, i: usize, t: u64) {
        let raster = self.raster;
        let Some(h) = self.halte.get_mut(i) else {
            return;
        };
        if h.ab.is_some_and(|ab| ab > t) {
            return;
        }
        if i == Griff::Echowurf as usize && !h.an {
            // Nach langem Stottern hat der Ring eine Lücke. Der Wurf wartet, bis wieder ein ganzer Schlag da ist; so
            // lange läuft das Original.
            let da = if self.ring.steht {
                t + 1
            } else {
                self.ring.luecke_bis
            };
            let ab = da + raster.schlag.ceil() as u64 + self.naht;
            if da > 0 && ab > t {
                h.ab = Some(ab);
                return;
            }
        }
        let erneut = h.an;
        h.ab = None;
        h.an = true;
        h.seit = t;
        // Die Fahrt kommt auf einer Eins an, frühestens nach zwei Schlägen.
        h.bis = raster.naechste(t, raster.takt, 2.0);
        h.ende = (h.schlaege > 0.0)
            .then(|| (t as f64 + f64::from(h.schlaege) * raster.schlag).round() as u64);
        let frisch = h.blende <= 0.0;
        match Griff::ALLE[i] {
            Griff::Takttor if frisch => self.tor = 1.0,
            Griff::Zerlegen if frisch => self.zerleger = Zerleger::default(),
            Griff::Tauchgang if frisch => self.tief.iter_mut().for_each(Filter::leeren),
            Griff::Hoehenflug if frisch => self.hoch.iter_mut().for_each(Filter::leeren),
            Griff::Drop => self.drop.beginne(&self.ring, raster, t),
            Griff::Echowurf => {
                if !erneut {
                    self.wurf = (self.wurf + 1) % WUERFE;
                }
                if let Some(w) = self.wuerfe.get_mut(self.wurf) {
                    *w = Wurf {
                        lebt: true,
                        haelt: true,
                        ende: t,
                        laenge: raster.schlag,
                        abstand: raster.schlag * 0.75,
                        ..LEERER_WURF
                    };
                }
            }
            _ => {}
        }
        if erneut && Griff::ALLE[i].ist_zeitgriff() {
            // Neuer Takt im selben Frame: die Lesart noch einmal bauen. Was klingt, bleibt stehen — `zeit` blendet es aus.
            self.gelesen = Wunsch::Veraltet;
        }
        self.wunsch = self.wunsch_jetzt();
    }

    fn wunsch_jetzt(&self) -> Wunsch {
        let rueck = self.halte[Griff::Rueckwaerts as usize].an;
        let letzter = Griff::ALLE
            .iter()
            .zip(&self.halte)
            .filter(|(g, h)| h.an && (g.ist_zeitgriff() || self.wirbelt(**g)))
            // Rückwärts allein zählt nur, wenn kein anderer Zeitgriff gehalten ist: Mit Stottern dreht es die Scheibe.
            .max_by_key(|(g, h)| (**g != Griff::Rueckwaerts, h.nummer));
        match letzter {
            Some((g, _)) => Wunsch::Griff(*g, rueck && g.scheibe().is_some()),
            None => Wunsch::Original,
        }
    }

    /// Ob der Drop gerade eine Scheibe spielt.
    fn wirbelt(&self, griff: Griff) -> bool {
        griff == Griff::Drop && self.drop.scheibe().is_some()
    }

    /// Der Wirbel des Drops: Seine Scheibe beginnt immer mit dem Anschlag des laufenden Schlags, so kurz sie auch ist.
    fn wirbel(&self, teil: f64, t: u64) -> Lesart {
        let r = self.raster;
        let laenge = teil * r.schlag;
        // Ein Schlag beginnt auf einem gerundeten Frame: Der gehört schon ihm.
        let lage = r.lage(t) + 0.51 / r.schlag;
        let schlag = r.frame(lage.floor());
        let feld = r.frame((lage / teil).floor() * teil);
        let da = self.ring.gueltig_ab.max(self.ring.luecke_bis);
        let fehlt = (schlag.round() as u64) < da.saturating_sub(self.naht);
        let start = if fehlt { schlag + r.schlag } else { schlag };
        let (basis, runde, letzte) = if fehlt {
            (start, 0, start)
        } else {
            (feld - 2.0 * laenge, 2, feld)
        };
        Lesart::Scheibe {
            basis,
            laenge,
            start: start.round() as u64,
            runde,
            letzte: letzte.round() as u64,
            naechste: (letzte + laenge).round() as u64,
            rueckwaerts: false,
            tempo: self.drop.hoehe(t),
        }
    }

    /// Baut die Lesart eines Wunschs ab Frame `t`.
    fn lesart(&self, wunsch: Wunsch, t: u64) -> Lesart {
        let r = self.raster;
        let Wunsch::Griff(griff, rueckwaerts) = wunsch else {
            return Lesart::Original;
        };
        if griff == Griff::Drop {
            return match self.drop.scheibe() {
                Some(teil) => self.wirbel(teil, t),
                None => Lesart::Original,
            };
        }
        let staerke = f64::from(self.halte[griff as usize].staerke_ziel);
        if let Some(teil) = griff.scheibe() {
            let laenge = teil * r.schlag;
            let mut basis = r.frame((r.lage(t) / teil + 1e-6).floor() * teil);
            // Die Scheibe muss im Ring stehen; fehlt ihr Anfang, nimmt sie die nächste.
            let da = self.ring.gueltig_ab.max(self.ring.luecke_bis);
            while (basis.round() as u64) < da.saturating_sub(self.naht) {
                basis += laenge;
            }
            let start = basis.round() as u64;
            return Lesart::Scheibe {
                basis,
                laenge,
                start,
                runde: 0,
                letzte: start,
                naechste: (basis + laenge).round() as u64,
                rueckwaerts,
                tempo: 1.0,
            };
        }
        match griff {
            Griff::Rueckwaerts => Lesart::Rueck {
                von: t,
                alt_von: None,
                naechste: r.naechste(t, 2.0, 0.05),
                laenge: 2.0 * r.schlag,
            },
            Griff::Bandstopp => Lesart::Band {
                pos: t as f64 - 2.0,
                seit: t,
                // Zwei Schläge bei Stärke 0, einen halben bei 1 — und der Stillstand liegt auf einem Sechzehntel.
                dauer: (r.naechste(t, 0.25, 2.0 - 1.5 * staerke) - t as f64).max(1.0),
                anlauf: false,
            },
            Griff::Anlauf => {
                let dauer = (r.naechste(t, 0.25, 1.75 - 1.25 * staerke) - t as f64)
                    .clamp(1.0, 1.95 * r.schlag);
                Lesart::Band {
                    // Nach `dauer` ist die Hälfte davon gespielt; danach liegt das Band genau einen Schlag zurück.
                    pos: t as f64 + 0.5 * (dauer + 1.0) - r.schlag.round(),
                    seit: t,
                    dauer,
                    anlauf: true,
                }
            }
            _ => Lesart::Original,
        }
    }

    /// Von Stottern zu Stottern: Die neue Lesart übernimmt den Anfang der klingenden Scheibe, das Raster ist ihres.
    /// `None`, wenn nichts zu erben ist.
    fn erbe(&self, neu: Lesart, t: u64) -> Option<Lesart> {
        let (
            Lesart::Scheibe {
                start: alt_start,
                runde: 1..,
                ..
            },
            Lesart::Scheibe {
                laenge,
                rueckwaerts,
                tempo,
                ..
            },
        ) = (self.jetzt, neu)
        else {
            return None;
        };
        let r = self.raster;
        let teil = laenge / r.schlag;
        let feld = r.frame((r.lage(t) / teil + 1e-6).floor() * teil);
        let letzte = feld.round() as u64;
        (alt_start <= letzte && letzte <= t).then(|| Lesart::Scheibe {
            basis: feld - 2.0 * laenge,
            laenge,
            start: alt_start,
            runde: 2,
            letzte,
            naechste: (feld + laenge).round() as u64,
            rueckwaerts,
            tempo,
        })
    }

    /// Ein Frame.
    #[inline]
    pub fn schritt(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        if self.aktiv {
            return self.rechne(links, rechts);
        }
        self.ring.schreibe([links, rechts]);
        self.ring.t += 1;
        (links, rechts)
    }

    /// Die Quelle ruht, `frames` lang kommt nichts: Die Uhr läuft weiter, die Vergangenheit ist Stille.
    #[inline]
    pub fn stille(&mut self, frames: usize) {
        self.ring.t += frames as u64;
        self.ring.gueltig_ab = self.ring.t;
    }

    fn rechne(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        let t = self.ring.t;
        let mut lebt = false;
        // Was in diesem Frame beginnt oder endet, auf den Frame genau.
        for i in 0..GRIFFE {
            let h = self.halte[i];
            if h.ab.is_some_and(|ab| t >= ab) {
                self.beginne(i, t);
            }
            if h.ende.is_some_and(|e| t >= e) {
                if i == Griff::Drop as usize {
                    self.halte[i].ende = None;
                    self.drop.lande();
                } else {
                    self.loese_nummer(i);
                }
            }
            let schritt = self.schritt;
            let gleiten = self.gleiten;
            let h = &mut self.halte[i];
            h.blende = if h.an {
                (h.blende + schritt).min(1.0)
            } else {
                (h.blende - schritt).max(0.0)
            };
            h.staerke += (h.staerke_ziel - h.staerke) * gleiten;
            lebt |= h.an || h.ab.is_some() || h.blende > 0.0;
        }

        if self.halte[Griff::Drop as usize].an && self.drop.schalte(self.raster, t) {
            // Eine andere Stufe des Wirbels: die Scheibe neu bauen. `erbe` behält den Anschlag.
            self.wunsch = self.wunsch_jetzt();
            if matches!(self.wunsch, Wunsch::Griff(Griff::Drop, _)) {
                self.gelesen = Wunsch::Veraltet;
            }
        }

        // Ein kranker Eingang darf Filter und Hall nicht vergiften.
        let original = if links.is_finite() && rechts.is_finite() {
            [links, rechts]
        } else {
            [0.0; 2]
        };
        // Der Ring hört mit, solange er damit keine gehaltene Scheibe überschreibt.
        let steht = match self.jetzt {
            Lesart::Scheibe { start, .. } => {
                t.saturating_sub(start) as usize + self.naht as usize + 8 > self.ring.maske
            }
            _ => false,
        };
        if !steht {
            self.ring.schreibe(original);
        }
        self.ring.steht = steht;

        let mut x = self.zeit(original, t);
        if !(x[0].is_finite() && x[1].is_finite()) {
            x = original;
        }
        lebt |= self.wechsel < 1.0
            || self.wunsch != Wunsch::Original
            || self.gelesen != Wunsch::Original;
        x = self.echo(x, t, &mut lebt);
        x = self.zerlegen(x);
        x = self.tauchgang(x, t);
        x = self.hoehenflug(x, t, &mut lebt);
        x = self.takttor(x, t);
        x = self.abwurf(x, original, t, &mut lebt);
        if t & 63 == 0 {
            self.raeume();
        }

        self.ring.t += 1;
        self.aktiv = lebt;
        (x[0], x[1])
    }

    /// Kein Filter, Dämpfer oder Glätter rechnet mit subnormalen Resten weiter: Ein Griff, den jemand über Stille hält,
    /// kostete sonst ein Vielfaches.
    fn raeume(&mut self) {
        let filter = self.tief.iter_mut().chain(&mut self.hoch);
        filter
            .chain(&mut self.zerleger.vor)
            .for_each(Filter::raeume);
        for w in &mut self.wuerfe {
            for z in w.dunkel.iter_mut().chain(&mut w.duenn) {
                *z = geraeumt(*z);
            }
        }
        for z in &mut self.hall.daempfer {
            *z = geraeumt(*z);
        }
        self.hall.pegel = geraeumt(self.hall.pegel);
        for h in &mut self.halte {
            h.staerke = geraeumt(h.staerke);
        }
        self.eis = geraeumt(self.eis);
        self.drop.raeume();
    }

    /// Stottern, Bandstopp, Anlauf, Rückwärts.
    #[inline]
    fn zeit(&mut self, original: [f32; 2], t: u64) -> [f32; 2] {
        // Ein Wechsel erst, wenn der vorige zu Ende geblendet ist: So liest nie mehr als ein altes Bild mit.
        if self.wechsel >= 1.0 {
            if self.ring.luecke_bis > self.ring.gueltig_ab {
                self.ring.gueltig_ab = self.ring.luecke_bis;
            }
            if self.gelesen != self.wunsch {
                let neu = self.lesart(self.wunsch, t);
                let geerbt = self.erbe(neu, t);
                if self.ring.steht && geerbt.is_none() {
                    // Die alte Scheibe gibt den Ring frei.
                    self.ring.luecke_bis = t + 1;
                }
                self.alt = self.jetzt;
                self.tiefe_alt = self.tiefe_jetzt;
                self.jetzt = geerbt.unwrap_or(neu);
                self.gelesen = self.wunsch;
                self.wechsel = 0.0;
            }
        }
        if let Wunsch::Griff(g, _) = self.gelesen {
            self.tiefe_jetzt = match g {
                Griff::Drop => 1.0,
                g => self.halte[g as usize].staerke,
            };
        }
        if self.wechsel >= 1.0 && matches!(self.jetzt, Lesart::Original) {
            return original;
        }
        if let Lesart::Scheibe {
            tempo, naechste, ..
        } = &mut self.jetzt
            && t >= *naechste
            && matches!(self.gelesen, Wunsch::Griff(Griff::Drop, _))
        {
            // Der Wirbel steigt von Hieb zu Hieb.
            *tempo = self.drop.hoehe(t);
        }
        let naht = self.naht;
        let neu = lies(&self.ring, &mut self.jetzt, original, t, naht);
        let neu = misch(original, neu, tiefe(&self.jetzt, self.tiefe_jetzt));
        if self.wechsel >= 1.0 {
            return neu;
        }
        let alt = lies(&self.ring, &mut self.alt, original, t, naht);
        let alt = misch(original, alt, tiefe(&self.alt, self.tiefe_alt));
        self.wechsel = (self.wechsel + self.schritt).min(1.0);
        misch(alt, neu, weich(self.wechsel))
    }

    #[inline]
    fn echo(&mut self, x: [f32; 2], t: u64, lebt: &mut bool) -> [f32; 2] {
        let h = self.halte[Griff::Echowurf as usize];
        if h.blende <= 0.0 && !self.wuerfe.iter().any(|w| w.lebt) {
            return x;
        }
        let trocken = 1.0 - weich(h.blende);
        let mut aus = [x[0] * trocken, x[1] * trocken];
        let rate = self.rate;
        // Je Wiederholung bleibt so viel übrig.
        let bleibt = 0.5 + 0.36 * h.staerke;
        for w in self.wuerfe.iter_mut().filter(|w| w.lebt) {
            // Halten: voll auf. Losgelassen: über rund einen halben Schlag weg.
            if w.haelt {
                w.huelle = (w.huelle + self.schritt).min(1.0);
            } else {
                w.huelle *= 1.0 - 4.0 / (w.laenge as f32);
            }
            let alter = t.saturating_sub(w.ende) as f64;
            // Der Ring reicht nicht ewig.
            let rest = 1.0 - (alter + w.laenge) as f32 / (self.ring.maske as f32 * 0.97);
            let mut summe = [0.0f32; 2];
            let mut hoechstens = 0.0f32;
            // Höchstens zwei Wiederholungen überlappen (Abstand drei Viertel, Länge vier Viertel), dazu die Ränder.
            let erste = ((alter - self.naht as f64) / w.abstand).ceil().max(1.0) as u32;
            for k in erste..erste + 3 {
                let pos = t as f64 - (f64::from(k) * w.abstand).round();
                // Lage im Fenster, mit Rändern davor und dahinter.
                let bis = w.ende as f64 - pos;
                let seit = w.laenge - bis;
                let rand = self.naht as f64;
                if bis <= -rand || seit <= -rand {
                    continue;
                }
                let fenster = weich((((bis + rand) / rand).min(1.0)) as f32)
                    * weich((((seit + rand) / rand).min(1.0)) as f32);
                let pegel = bleibt.powi(k as i32);
                hoechstens = hoechstens.max(pegel);
                let s = self.ring.lies(pos as u64);
                // Hin und her, ohne die Mitte zu verlieren.
                let (l, r) = if k & 1 == 0 { (1.0, 0.55) } else { (0.55, 1.0) };
                summe[0] += s[0] * fenster * pegel * l;
                summe[1] += s[1] * fenster * pegel * r;
            }
            // Mit jeder Runde dünner und dunkler: Das Echo entfernt sich.
            if t & 15 == 0 || alter == 0.0 {
                let runden = (alter / w.abstand) as f32;
                let hz = (9_000.0 * 0.86f32.powf(runden)).max(900.0);
                w.oben = 1.0 - (-2.0 * PI * hz / rate).exp();
                w.unten = 1.0 - (-2.0 * PI * (90.0 + 60.0 * runden).min(700.0) / rate).exp();
            }
            let huelle = w.huelle * rest.clamp(0.0, 0.1) * 10.0;
            for i in 0..2 {
                w.dunkel[i] += (summe[i] - w.dunkel[i]) * w.oben;
                w.duenn[i] += (w.dunkel[i] - w.duenn[i]) * w.unten;
                aus[i] += (w.dunkel[i] - w.duenn[i]) * huelle * 1.15;
            }
            if rest <= 0.0
                || (!w.haelt && w.huelle < 1e-4)
                || (hoechstens > 0.0 && hoechstens < 5e-5)
            {
                w.lebt = false;
            }
            *lebt |= w.lebt;
        }
        aus
    }

    #[inline]
    fn takttor(&mut self, x: [f32; 2], t: u64) -> [f32; 2] {
        let h = self.halte[Griff::Takttor as usize];
        if h.blende <= 0.0 {
            return x;
        }
        let (stufen, offen) = &TORE[usize::from(h.muster) % TORMUSTER];
        let pegel = |frame: u64| -> f32 {
            let schritt = (self.raster.lage(frame) * 4.0 + 1e-6).rem_euclid(16.0);
            let i = schritt as usize & 15;
            if (schritt - i as f64) as f32 <= *offen {
                stufen[i]
            } else {
                0.0
            }
        };
        // Auf in 3 ms, und zwar vor dem Schritt fertig: Der Anschlag bleibt ganz. Zu in 8 ms.
        let auf = 1000.0 / (3.0 * self.rate);
        let ziel = pegel(t).max(pegel(t + (1.0 / auf) as u64));
        self.tor = if ziel > self.tor {
            (self.tor + auf).min(ziel)
        } else {
            (self.tor - self.schritt).max(ziel)
        };
        let g = 1.0 - h.staerke * weich(h.blende) * (1.0 - weich(self.tor));
        [x[0] * g, x[1] * g]
    }

    #[inline]
    fn zerlegen(&mut self, x: [f32; 2]) -> [f32; 2] {
        let h = self.halte[Griff::Zerlegen as usize];
        if h.blende <= 0.0 {
            return x;
        }
        let z = &mut self.zerleger;
        if z.weite == 0.0 || self.ring.t & 15 == 0 {
            // 24 kHz bei Stärke 0 bis 2,2 kHz bei 1; 12 bis 4,5 Bit.
            let grob = 24_000.0 * (2_200.0f32 / 24_000.0).powf(h.staerke);
            z.weite = (grob / self.rate).min(1.0);
            z.stufen = 2f32.powf(11.0 - 7.5 * h.staerke);
            // Vor der groben Abtastung weg, was sie nicht fassen kann.
            z.beiwert = Beiwert::neu(grob * 0.42, 0.72, self.rate);
        }
        let (tief, _) = z.vor[0].schritt(x, z.beiwert);
        let (tief, _) = z.vor[1].schritt(tief, z.beiwert);
        z.phase += z.weite;
        let mut aus = z.offen;
        if z.phase >= 1.0 {
            z.phase -= 1.0;
            // Wie lange der Sprung schon her ist, in Frames: Seine Ecke wird mit zwei Punkten bandbegrenzt.
            let a = (z.phase / z.weite).clamp(0.0, 1.0);
            for i in 0..2 {
                let neu = (tief[i] * z.stufen).round() / z.stufen;
                let sprung = neu - z.halt[i];
                z.halt[i] = neu;
                aus[i] += sprung * a * a * 0.5;
                z.offen[i] = neu - sprung * (1.0 - a) * (1.0 - a) * 0.5;
            }
        } else {
            z.offen = z.halt;
        }
        misch(x, aus, weich(h.blende))
    }

    /// Wie weit die Fahrt ist, 0 bis 1.
    #[inline]
    fn fahrt(h: &Halt, t: u64) -> f32 {
        ((t.saturating_sub(h.seit)) as f64 / (h.bis - h.seit as f64).max(1.0)).min(1.0) as f32
    }

    #[inline]
    fn tauchgang(&mut self, x: [f32; 2], t: u64) -> [f32; 2] {
        let h = self.halte[Griff::Tauchgang as usize];
        if h.blende <= 0.0 {
            return x;
        }
        if t & 15 == 0 || t == h.seit {
            let p = Self::fahrt(&h, t);
            let unten = 1_100.0 * (130.0f32 / 1_100.0).powf(h.staerke);
            let hz = 17_000.0 * (unten / 17_000.0).powf(p);
            let guete = 0.72 + 3.6 * h.staerke * p;
            self.tief_wert = [
                Beiwert::neu(hz, 0.72, self.rate),
                Beiwert::neu(hz, guete, self.rate),
            ];
            // Die Resonanz bringt Pegel mit; was sie bringt, geht vorn wieder weg.
            self.tief_pegel = 1.0 / (1.0 + 0.3 * (guete - 0.72));
        }
        let x_ein = [x[0] * self.tief_pegel, x[1] * self.tief_pegel];
        let (y, _) = self.tief[0].schritt(x_ein, self.tief_wert[0]);
        let (y, _) = self.tief[1].schritt(y, self.tief_wert[1]);
        misch(x, y, weich(h.blende))
    }

    #[inline]
    fn hoehenflug(&mut self, x: [f32; 2], t: u64, lebt: &mut bool) -> [f32; 2] {
        let h = self.halte[Griff::Hoehenflug as usize];
        let hallt = !self.hall.ruht();
        if h.blende <= 0.0 && !hallt {
            self.eis = 0.0;
            return x;
        }
        let mut aus = x;
        let mut in_den_hall = [0.0; 2];
        if h.blende > 0.0 {
            let p = Self::fahrt(&h, t);
            if t & 15 == 0 || t == h.seit {
                let oben = 700.0 * (5_200.0f32 / 700.0).powf(h.staerke);
                let hz = 25.0 * (oben / 25.0).powf(p);
                self.hoch_wert = [
                    Beiwert::neu(hz, 0.72, self.rate),
                    Beiwert::neu(hz, 0.95, self.rate),
                ];
            }
            let (_, y) = self.hoch[0].schritt(x, self.hoch_wert[0]);
            let (_, y) = self.hoch[1].schritt(y, self.hoch_wert[1]);
            let w = weich(h.blende);
            aus = misch(x, y, w);
            // Der Hall füllt sich mit der Fahrt und friert im letzten Drittel ein; dann nimmt er nichts mehr an.
            let kalt = if h.an {
                ((p - 0.62) / 0.36).clamp(0.0, 1.0)
            } else {
                0.0
            };
            self.eis += (kalt - self.eis) * self.gleiten;
            let send = h.staerke * w * (0.25 + 0.75 * p) * (1.0 - self.eis);
            in_den_hall = [y[0] * send, y[1] * send];
        } else {
            self.eis -= self.eis * self.gleiten;
        }
        // Rund zwei Sekunden Nachhall; mit dem Eis steht er.
        let hall = self.hall.schritt(in_den_hall, 0.74, self.eis);
        *lebt |= !self.hall.ruht();
        [aus[0] + hall[0], aus[1] + hall[1]]
    }

    #[inline]
    fn abwurf(&mut self, x: [f32; 2], original: [f32; 2], t: u64, lebt: &mut bool) -> [f32; 2] {
        let i = Griff::Drop as usize;
        let h = self.halte[i];
        if h.blende <= 0.0 && self.drop.ruht() {
            return x;
        }
        let aus = self
            .drop
            .schritt(x, original, &self.ring, self.raster, &h, t);
        if aus.gelandet {
            // Hart auf dem Frame der Eins: Dort steht schon das Original.
            self.halte[i].an = false;
            self.halte[i].blende = 0.0;
        }
        *lebt |= !self.drop.ruht();
        aus.signal
    }
}

/// Das Band klingt ganz oder gar nicht: Seine Stärke ist die Dauer. Bei Scheibe und Rückwärts ist sie der Anteil.
#[inline]
fn tiefe(lesart: &Lesart, staerke: f32) -> f32 {
    match lesart {
        Lesart::Band { .. } | Lesart::Original => 1.0,
        _ => staerke,
    }
}

/// Ein Frame einer Lesart.
#[inline]
fn lies(ring: &Ring, lesart: &mut Lesart, original: [f32; 2], t: u64, naht: u64) -> [f32; 2] {
    match lesart {
        Lesart::Original => original,
        Lesart::Scheibe {
            basis,
            laenge,
            start,
            runde,
            letzte,
            naechste,
            rueckwaerts,
            tempo,
        } => {
            if t >= *naechste {
                *runde += 1;
                *letzte = *naechste;
                *naechste = (*basis + f64::from(*runde + 1) * *laenge).round() as u64;
            }
            let k = t.saturating_sub(*letzte);
            if *rueckwaerts {
                if *runde == 0 {
                    return original;
                }
                let ende = *start + laenge.round() as u64 - 1;
                let neu = ring.lies(ende.saturating_sub(k));
                if k >= naht {
                    return neu;
                }
                // Hier liegt die Naht hinter der Grenze: Rückwärts sitzt der Anschlag am Ende.
                let alt = if *runde == 1 {
                    original
                } else {
                    ring.lies(start.saturating_sub(1 + k))
                };
                return misch(alt, neu, weich((k + 1) as f32 / (naht + 1) as f32));
            }
            let hier = if *runde == 0 {
                original
            } else if *tempo == 1.0 {
                ring.lies(*start + k)
            } else {
                ring.lies_zwischen(*start as f64 + k as f64 * *tempo)
            };
            let bis = naechste.saturating_sub(t);
            if bis > naht {
                return hier;
            }
            // Vor der Grenze blendet schon ein, was im Ring vor der Scheibe steht: Der Anschlag kommt ungeschnitten.
            let vor = ring.lies(start.saturating_sub(bis));
            misch(hier, vor, weich(1.0 - bis as f32 / (naht + 1) as f32))
        }
        Lesart::Rueck {
            von,
            alt_von,
            naechste,
            laenge,
        } => {
            if t as f64 >= *naechste {
                *alt_von = Some(*von);
                *von = naechste.round() as u64;
                *naechste += *laenge;
            }
            let ab = |von: u64| {
                let pos = (2 * von).saturating_sub(t + 1);
                ring.oder(original, ring.lies(pos), pos)
            };
            let neu = ab(*von);
            let k = t.saturating_sub(*von);
            match alt_von {
                Some(a) if k < naht => {
                    misch(ab(*a), neu, weich((k + 1) as f32 / (naht + 1) as f32))
                }
                _ => neu,
            }
        }
        Lesart::Band {
            pos,
            seit,
            dauer,
            anlauf,
        } => {
            let p = (t.saturating_sub(*seit) as f64 / *dauer).min(1.0);
            let tempo = if *anlauf { p } else { 1.0 - p };
            // Ein stehendes Band gibt nichts: Unter einem Achtel des Tempos blendet es aus.
            let pegel = weich(((tempo * 8.0) as f32).min(1.0));
            let y = if pegel > 0.0 {
                ring.lies_zwischen(*pos)
            } else {
                [0.0; 2]
            };
            let wo = *pos as u64;
            *pos += tempo;
            ring.oder(original, [y[0] * pegel, y[1] * pegel], wo)
        }
    }
}

#[cfg(test)]
#[path = "griffe_tests.rs"]
mod tests;
