//! Die Klangkette einer Schnitt-Spur: Isolator und Filter.
//!
//! Analyse-Pfad und Renderer-Thread — nicht der Callback. Der Abspielkopf im Callback lernt nichts über den Schnitt;
//! er liest fertige Blöcke aus dem Ring. Gerechnet wird hier, auf dem Renderer-Thread (`schnitt_renderer.rs`) und im
//! Bounce (`schnitt.rs`). Weil der Renderer dem Callback vorauslaufen muss, gilt für [`Spurzug::schritt`] trotzdem:
//! keine Allokation, kein Lock, kein I/O.

use crate::audio::dsp::{
    Filterart, Isolator, MAX_BOOST_DB, MIN_EQ_DB, Modus, Q_MAX, Q_MIN, Q_NEUTRAL, Sweep,
    abbildung_fuer, knopf_zu_gain,
};

/// Wie lange vor einem Sprung mitgerechnet und weggeworfen wird.
///
/// Der Isolator trennt bei 250 Hz; eine LR4-Stufe dort ist nach wenigen
/// Millisekunden abgeklungen, der `Sweep` schneller. 200 ms sind ein Vielfaches
/// davon und decken zugleich das Einrasten der 10-ms-Blende des Sweeps (rund 92 ms)
/// mit ab.
pub const VORLAUF_MS: f64 = 200.0;

/// Der Vorlauf in Frames bei dieser Abtastrate.
pub fn vorlauf_frames(abtastrate: u32) -> usize {
    ((VORLAUF_MS / 1000.0) * f64::from(abtastrate)).round() as usize
}

/// Die Kette einer Spur, wie sie im Modell steht — reine Zahlen.
///
/// `Default` heisst neutral, und das ist die tragende Eigenschaft. Deshalb
/// steht die Vorgabe der Bänder bei 0,5 und nicht bei `f32::default()` — 0,5
/// ist die Mitte des Reglers, 0,0 wäre ein Kill.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Kette {
    /// Die drei Bandregler, 0…1, in der Reihenfolge Tief, Mitte, Hoch.
    /// 0,5 ist neutral, 0 ist das echte Kill (Isolator-Kennlinie).
    pub baender: [f32; 3],
    /// Welchen Filter der eine Regler bedient.
    pub filter_art: Filterart,
    /// Die Reglerstellung des Filters, −1…+1. 0 ist bei
    /// [`Filterart::Sweep`] die Totzone und damit neutral.
    pub filter: f32,
    /// Die Güte des Filters, [`Q_MIN`]…[`Q_MAX`].
    pub resonanz: f32,
}

impl Default for Kette {
    fn default() -> Self {
        Self {
            baender: [0.5; 3],
            filter_art: Filterart::Sweep,
            filter: 0.0,
            resonanz: Q_NEUTRAL,
        }
    }
}

impl Kette {
    /// Die drei fertigen Bandfaktoren.
    ///
    /// Isolator-Kennlinie, wie an der Sequenzer-Stimme und am Deck: quadratisch
    /// nach unten bis zur exakten Null, linear in Dezibel nach oben bis
    /// [`MAX_BOOST_DB`]. Die Rechnung steht im Projekt genau einmal, in `dsp/eq.rs`.
    pub fn gains(&self) -> [f32; 3] {
        [
            knopf_zu_gain(self.baender[0], true, MAX_BOOST_DB, MIN_EQ_DB),
            knopf_zu_gain(self.baender[1], true, MAX_BOOST_DB, MIN_EQ_DB),
            knopf_zu_gain(self.baender[2], true, MAX_BOOST_DB, MIN_EQ_DB),
        ]
    }

    /// Ob diese Kette übersprungen wird.
    ///
    /// Der Vergleich ist exakt, wie in `sequenzer/kanalzug.rs`:
    /// `knopf_zu_gain(0.5, …)` gibt `10f32.powf(0.0)` zurück, also exakt
    /// 1,0. Eine Toleranz hiesse, dass ein leiser Schnitt stillschweigend
    /// verschluckt wird.
    pub fn umgangen(&self) -> bool {
        let g = self.gains();
        g.iter().all(|x| *x == 1.0) && abbildung_fuer(self.filter_art, self.filter).0 == Modus::Aus
    }

    /// Dieselbe Kette, aber mit geheilten Zahlen.
    ///
    /// Repariert, nicht abgelehnt — dieselbe Haltung wie bei
    /// `db_zu_linear_bounce` und `pan_gains`: Ein kaputtes Feld in einer
    /// von Hand veränderten Datei soll eine Spur nicht verstummen lassen
    /// und den Bounce nicht anhalten. Unsinn steht in der Mitte.
    pub fn geheilt(&self) -> Self {
        let band = |u: f32| {
            if u.is_finite() {
                u.clamp(0.0, 1.0)
            } else {
                0.5
            }
        };
        Self {
            baender: [
                band(self.baender[0]),
                band(self.baender[1]),
                band(self.baender[2]),
            ],
            filter_art: self.filter_art,
            filter: if self.filter.is_finite() {
                self.filter.clamp(-1.0, 1.0)
            } else {
                0.0
            },
            resonanz: if self.resonanz.is_finite() {
                self.resonanz.clamp(Q_MIN, Q_MAX)
            } else {
                Q_NEUTRAL
            },
        }
    }
}

/// Der Zustand einer Spurkette: zwei Isolatoren und ein Filter.
///
/// Zwei Isolatoren, weil `dsp::Isolator` mono ist und ein geteilter Zustand
/// einen Kanal in den anderen übersprechen liesse (`dsp/eq.rs`). Der
/// `Sweep` ist von Haus aus zweikanalig.
#[derive(Debug, Clone)]
pub struct Spurzug {
    eq_l: Isolator,
    eq_r: Isolator,
    filter: Sweep,
    gains: [f32; 3],
    filter_aktiv: bool,
    live: ZugLive,
    live_an: bool,
}

/// Größen der Live-Schicht: Faktor links, Faktor rechts und die drei Bänder sind Pegel und laufen in dB; die
/// Reglerstellung des Filters und seine Güte laufen linear — die Grenzfrequenz hängt exponentiell an der Stellung
/// (`sweep::abbildung`), sie gleitet also in Oktaven.
const LIVE_GROESSEN: usize = 7;
/// Die ersten so vielen Größen sind Pegel.
const LIVE_PEGEL: usize = 5;
/// Wo Filterstellung und Güte stehen.
const LIVE_FILTER: usize = 5;
const LIVE_GUETE: usize = 6;
/// Kontrolltakt in Frames: alle so viele Frames eine Stützstelle, dazwischen eine Gerade — derselbe Takt wie die
/// Fahrten und die Live-Rampen der Geräte und Effekte.
const LIVE_TAKT: u32 = 64;
/// Ein Pegel bei oder unter dieser Lage ist zu (null).
const LIVE_DB_BODEN: f32 = -100.0;
/// So viele Abschnitte merkt sich ein Zug für eine Wechselstelle: mehr, als der Renderer Blöcke im Pool hat (24), und
/// ein Block beginnt höchstens einen.
const LIVE_ABSCHNITTE: usize = 24;

/// Ein Wert in Rechenlage: Pegel in dB (der Boden bei −100 dB), Filterstellung und Güte, wie sie sind.
#[inline]
fn live_lage(i: usize, wert: f32) -> f32 {
    if i < LIVE_PEGEL {
        20.0 * wert.max(1e-5).log10()
    } else {
        wert
    }
}

/// Zurück aus der Rechenlage.
#[inline]
fn live_aus_lage(i: usize, lage: f32) -> f32 {
    if i >= LIVE_PEGEL {
        lage
    } else if lage <= LIVE_DB_BODEN {
        0.0
    } else {
        10f32.powf(lage / 20.0)
    }
}

/// Die Rampe der Live-Schicht: alle Größen eines Zugs auf einmal, vom erreichten Wert zum neuen.
///
/// ```text
/// dauer = clamp(5/4 · abstand, min, max)      abstand = Frames seit dem vorigen Wert (lauf)
/// lage  = a + (b − a) · lauf / dauer          in Rechenlage: Pegel in dB, Filter linear
/// ```
///
/// Alle [`LIVE_TAKT`] Frames eine Stützstelle aus der Rechenlage, dazwischen eine Gerade im Wert — je Frame eine
/// Addition je Größe. Ab `lauf >= dauer` gilt exakt der gelieferte Wert.
#[derive(Debug, Clone, Copy)]
struct LiveRampe {
    /// Anfang und Ziel in Rechenlage.
    a: [f32; LIVE_GROESSEN],
    b: [f32; LIVE_GROESSEN],
    /// Der Wert beim Start (die erste Stützstelle) und der gelieferte Wert (die letzte), beide wörtlich.
    start: [f32; LIVE_GROESSEN],
    ziel: [f32; LIVE_GROESSEN],
    /// Der Wert des laufenden Frames und sein Zuwachs je Frame bis zur nächsten Stützstelle.
    wert: [f32; LIVE_GROESSEN],
    schritt: [f32; LIVE_GROESSEN],
    lauf: u32,
    dauer: u32,
    /// Frames bis zur nächsten Stützstelle; 0: Der nächste Frame rechnet eine.
    bis: u32,
    /// Frames, die die Rampe noch am Anfang steht.
    warte: u32,
}

impl LiveRampe {
    /// Eine stehende Rampe auf `wert`; ihr Abstand gilt als unendlich (der nächste Wert bekommt die längste Rampe).
    fn steht(wert: [f32; LIVE_GROESSEN]) -> Self {
        let mut a = [0.0; LIVE_GROESSEN];
        for (i, x) in a.iter_mut().enumerate() {
            *x = live_lage(i, wert[i]);
        }
        Self {
            a,
            b: a,
            start: wert,
            ziel: wert,
            wert,
            schritt: [0.0; LIVE_GROESSEN],
            lauf: u32::MAX,
            dauer: 0,
            bis: 0,
            warte: 0,
        }
    }

    /// Ein neuer Wert. Derselbe Wert Bit für Bit (ohne Wartezeit) lässt die laufende Rampe laufen und gibt `false`;
    /// sonst beginnt eine neue Rampe am erreichten Wert, nach `warte` Frames Stillstand, und die Antwort ist `true`.
    fn ziel(&mut self, ziel: [f32; LIVE_GROESSEN], min: u32, max: u32, warte: u32) -> bool {
        if warte == 0
            && ziel
                .iter()
                .zip(&self.ziel)
                .all(|(x, y)| x.to_bits() == y.to_bits())
        {
            return false;
        }
        // `max` und `min` statt `clamp`: keine Zusicherung, die bei vertauschten Grenzen hielte.
        let dauer = self.lauf.saturating_add(self.lauf / 4).max(min).min(max);
        let mut a = [0.0; LIVE_GROESSEN];
        let mut b = [0.0; LIVE_GROESSEN];
        for (i, (x, y)) in a.iter_mut().zip(b.iter_mut()).enumerate() {
            *x = live_lage(i, self.wert[i]);
            *y = live_lage(i, ziel[i]);
        }
        *self = Self {
            a,
            b,
            start: self.wert,
            ziel,
            wert: self.wert,
            schritt: [0.0; LIVE_GROESSEN],
            lauf: 0,
            dauer,
            bis: 0,
            warte,
        };
        true
    }

    /// Der Wert an einer Stützstelle (`lauf` ein Vielfaches des Takts oder das Ende), aus der Rechenlage.
    fn an_stuetze(&self, lauf: u32) -> [f32; LIVE_GROESSEN] {
        if lauf >= self.dauer {
            return self.ziel;
        }
        if lauf == 0 {
            return self.start;
        }
        let t = lauf as f32 / self.dauer as f32;
        let mut aus = [0.0; LIVE_GROESSEN];
        for (i, x) in aus.iter_mut().enumerate() {
            *x = live_aus_lage(i, self.a[i] + (self.b[i] - self.a[i]) * t);
        }
        aus
    }

    /// Der Wert, den die Rampe bei `lauf` ausgibt: auf der Geraden zwischen der Stützstelle davor und der danach.
    fn wert_bei(&self, lauf: u32) -> [f32; LIVE_GROESSEN] {
        if lauf >= self.dauer {
            return self.ziel;
        }
        let s0 = lauf - lauf % LIVE_TAKT;
        let s1 = s0.saturating_add(LIVE_TAKT).min(self.dauer);
        let (v0, v1) = (self.an_stuetze(s0), self.an_stuetze(s1));
        let f = (lauf - s0) as f32 / (s1 - s0).max(1) as f32;
        let mut aus = v0;
        for ((x, a), b) in aus.iter_mut().zip(v0).zip(v1) {
            *x = a + (b - a) * f;
        }
        aus
    }

    /// Die nächste Stützstelle: Zuwachs und Abstand bis dorthin. Gibt Filterstellung und Güte des laufenden Frames.
    fn stuetze(&mut self) -> (f32, f32) {
        if self.lauf >= self.dauer {
            self.wert = self.ziel;
            self.schritt = [0.0; LIVE_GROESSEN];
            self.bis = LIVE_TAKT;
        } else {
            let naechste = self.lauf.saturating_add(LIVE_TAKT).min(self.dauer);
            let n = naechste - self.lauf;
            let z = self.an_stuetze(naechste);
            for ((s, w), z) in self.schritt.iter_mut().zip(self.wert).zip(z) {
                *s = (z - w) / n as f32;
            }
            self.bis = n;
        }
        (self.wert[LIVE_FILTER], self.wert[LIVE_GUETE])
    }

    /// Ein Frame: die Pegel dieses Frames (Faktor links, rechts, drei Bänder) und — an einer Stützstelle — Stellung und
    /// Güte des Filters, auf die der Aufrufer ihn stellt.
    #[inline]
    fn naechstes(&mut self) -> ([f32; LIVE_PEGEL], Option<(f32, f32)>) {
        if self.warte > 0 {
            self.warte -= 1;
            return (self.pegel(), None);
        }
        let filter = if self.bis == 0 {
            Some(self.stuetze())
        } else {
            None
        };
        let aus = self.pegel();
        for (w, s) in self.wert.iter_mut().zip(self.schritt) {
            *w += s;
        }
        self.lauf = self.lauf.saturating_add(1);
        self.bis = self.bis.saturating_sub(1);
        if self.bis == 0 && self.lauf >= self.dauer {
            self.wert = self.ziel;
        }
        (aus, filter)
    }

    #[inline]
    fn pegel(&self) -> [f32; LIVE_PEGEL] {
        [
            self.wert[0],
            self.wert[1],
            self.wert[2],
            self.wert[3],
            self.wert[4],
        ]
    }
}

#[derive(Debug, Clone, Copy)]
struct LiveAbschnitt {
    ab: u64,
    rampe: LiveRampe,
}

/// Fest: ein Ring ohne Allokation.
#[derive(Debug, Clone)]
struct LiveGeschichte {
    abschnitte: [LiveAbschnitt; LIVE_ABSCHNITTE],
    n: usize,
    kopf: usize,
}

impl LiveGeschichte {
    fn leer() -> Self {
        let ruhe = LiveAbschnitt {
            ab: 0,
            rampe: LiveRampe::steht([0.0; LIVE_GROESSEN]),
        };
        Self {
            abschnitte: [ruhe; LIVE_ABSCHNITTE],
            n: 0,
            kopf: 0,
        }
    }

    fn leere(&mut self) {
        self.n = 0;
    }

    /// Ab `ab` gilt `rampe` (ihr Zustand an genau diesem Frame).
    fn merke(&mut self, ab: u64, rampe: LiveRampe) {
        if let Some(a) = self.abschnitte.get_mut(self.kopf) {
            *a = LiveAbschnitt { ab, rampe };
        }
        self.kopf = (self.kopf + 1) % LIVE_ABSCHNITTE;
        self.n = (self.n + 1).min(LIVE_ABSCHNITTE);
    }

    /// `None`, wenn keiner die Stelle trägt (vor dem ältesten, oder nach einer Naht geleert).
    fn lage_bei(&self, stelle: u64) -> Option<[f32; LIVE_GROESSEN]> {
        for k in 1..=self.n {
            let i = (self.kopf + LIVE_ABSCHNITTE - k) % LIVE_ABSCHNITTE;
            let a = self.abschnitte.get(i)?;
            if a.ab <= stelle {
                let n = u32::try_from(stelle - a.ab).unwrap_or(u32::MAX);
                return Some(a.rampe.wert_bei(a.rampe.lauf.saturating_add(n)));
            }
        }
        None
    }
}

/// Was die Hand an einer Spur führt: eine Rampe über alle Größen und ihre jüngste Geschichte.
#[derive(Debug, Clone)]
struct ZugLive {
    rampe: LiveRampe,
    geschichte: LiveGeschichte,
    filter_gestellt: (f32, f32),
    ohne_bahn: bool,
    /// Ob der Isolator rechnet. Ein Zug, den erst die Hand angelegt hat und dessen Bänder neutral stehen, lässt ihn
    /// aus — wie der Bounce eine neutrale Kette überspringt (`Kette::umgangen`): Ein reiner Pegelzug ändert so den Pegel
    /// und sonst kein Bit. Einmal eingeschaltet, bleibt er an (kein Phasensprung, wenn ein Band zurück auf neutral fährt).
    eq_aktiv: bool,
}

impl ZugLive {
    /// Die ruhende Schicht eines Zugs, den noch keine Hand angefasst hat: neutral, ohne Wirkung (`live_an` ist aus).
    fn ruhend() -> Self {
        Self {
            rampe: LiveRampe::steht([1.0, 1.0, 1.0, 1.0, 1.0, 0.0, Q_NEUTRAL]),
            geschichte: LiveGeschichte::leer(),
            filter_gestellt: (0.0, Q_NEUTRAL),
            ohne_bahn: false,
            eq_aktiv: false,
        }
    }
}

#[derive(Debug, Clone, Copy)]
enum LiveEinstieg {
    /// Direkt nach einem Neubau ohne bekannte Lage (Sprung, neuer Plan): sofort am Ziel — dort blendet der Spieler.
    Sofort,
    /// Ein neuer Wert im Lauf: Die Rampe gleitet vom erreichten Wert zum neuen.
    Gleiten { min: u32, max: u32 },
    /// Eine Live-Epoche desselben Plans.
    Uebernahme {
        lage: [f32; LIVE_GROESSEN],
        eq_aktiv: bool,
        min: u32,
        max: u32,
        warte: u32,
    },
}

/// Die Lage, die eine Basis-Kette ohne Hand hat: Faktor 1, ihre Bänder, ihr Filter.
fn live_basis(kette: &Kette) -> [f32; LIVE_GROESSEN] {
    let k = kette.geheilt();
    let g = k.gains();
    [1.0, 1.0, g[0], g[1], g[2], k.filter, k.resonanz]
}

/// Kürzeste und längste Rampe in Frames: mindestens 30 ms wie die Live-Rampen der Geräte und Effekte, höchstens 5/4
/// eines Blocks, wenigstens aber 40 ms. Der Renderer liest die Tafel je Block (2 048 Frames, 42,7 ms bei 48 kHz): Das
/// ist der kürzeste Abstand zweier Werte, und eine Rampe von 40 ms stünde dort am Ende jedes Blocks still.
fn live_grenzen(abtastrate: u32) -> (u32, u32) {
    let frames = |s: f32| ((s * abtastrate.max(1) as f32).round() as u32).max(1);
    let block = u32::try_from(crate::audio::schnitt::BLOCK_FRAMES).unwrap_or(u32::MAX);
    let min = frames(0.030);
    let max = frames(0.040).max(block.saturating_add(block / 4)).max(min);
    (min, max)
}

impl Spurzug {
    /// Baut den Zug einer Kette und schwingt seine Glätter mit Stille ein.
    ///
    /// Läuft nicht im Callback: beim Bounce einmal je Spur, im Renderer
    /// bei jedem neuen Plan und bei jedem Sprung.
    pub fn neu(kette: &Kette, abtastrate: f32) -> Self {
        let k = kette.geheilt();
        let mut filter = Sweep::neu(abtastrate);
        filter.setze_art(k.filter_art);
        filter.stelle(k.filter, k.resonanz);
        let filter_aktiv = abbildung_fuer(k.filter_art, k.filter).0 != Modus::Aus;
        // Einschwingen mit Stille. Der Filterzustand bleibt dabei exakt null; was sich
        // bewegt, sind allein die Glätter für Blende, Eckfrequenz und Resonanzausgleich.
        let deckel = abtastrate.max(1.0) as usize;
        for _ in 0..deckel {
            if filter.ruht() {
                break;
            }
            let _ = filter.schritt(0.0, 0.0);
        }
        Self {
            eq_l: Isolator::neu(abtastrate),
            eq_r: Isolator::neu(abtastrate),
            filter,
            gains: k.gains(),
            filter_aktiv,
            live: ZugLive::ruhend(),
            live_an: false,
        }
    }

    /// Ob die Pegelfahrt des Plans für diese Spur schweigt, weil die Hand führt.
    pub fn ohne_bahn(&self) -> bool {
        self.live_an && self.live.ohne_bahn
    }

    fn ist_live(&self) -> bool {
        self.live_an
    }

    /// Legt einen Live-Stand über den Zug, ab dem Frame `ab`: sofort, gleitend oder von einer übernommenen Lage
    /// ([`LiveEinstieg`]), und merkt sich den Abschnitt. Renderer-Faden, nie Callback; keine Allokation.
    ///
    /// `basis`: die Lage ohne Hand — von dort gleitet der erste Griff an einem Zug.
    fn setze_live(
        &mut self,
        s: &crate::schnitt_live::LiveStand,
        einstieg: LiveEinstieg,
        basis: [f32; LIVE_GROESSEN],
        eq_vorher: bool,
        ab: u64,
    ) {
        let k = s.kette.geheilt();
        let gains = k.gains();
        let ziel = [
            s.faktor_l, s.faktor_r, gains[0], gains[1], gains[2], k.filter, k.resonanz,
        ];
        if !self.live_an {
            // Erster Griff an diesem Zug: die Schicht an Ort und Stelle, auf der Basis, ohne Allokation.
            self.live.rampe = LiveRampe::steht(basis);
            self.live.geschichte.leere();
            self.live.filter_gestellt = (basis[LIVE_FILTER], basis[LIVE_GUETE]);
            self.live.eq_aktiv = eq_vorher;
            self.live_an = true;
        }
        let l = &mut self.live;
        let neu = match einstieg {
            LiveEinstieg::Sofort => {
                l.rampe = LiveRampe::steht(ziel);
                true
            }
            LiveEinstieg::Gleiten { min, max } => l.rampe.ziel(ziel, min, max, 0),
            LiveEinstieg::Uebernahme {
                lage,
                eq_aktiv,
                min,
                max,
                warte,
            } => {
                l.rampe = LiveRampe::steht(lage);
                l.rampe.ziel(ziel, min, max, warte);
                l.eq_aktiv |= eq_aktiv;
                true
            }
        };
        if neu {
            // Der Abschnitt beschreibt die Rampe an ihrem ersten hörbaren Frame: eine Wartezeit (der Vorlauf) liegt
            // davor.
            let mut ab_hier = l.rampe;
            ab_hier.warte = 0;
            l.geschichte.merke(ab, ab_hier);
        }
        l.eq_aktiv |= gains != [1.0; 3];
        l.ohne_bahn = s.ohne_bahn;
        let (u, q) = (l.rampe.wert[LIVE_FILTER], l.rampe.wert[LIVE_GUETE]);
        l.filter_gestellt = (u, q);
        self.filter.setze_art(k.filter_art);
        self.filter.stelle(u, q);
        self.filter_aktiv = true;
    }

    /// Die Lage, die dieser Zug bei `stelle` ausgab oder ausgibt; `None` ohne Hand oder ohne Abschnitt, der die
    /// Stelle trägt.
    fn lage_bei(&self, stelle: u64) -> Option<[f32; LIVE_GROESSEN]> {
        if !self.live_an {
            return None;
        }
        self.live.geschichte.lage_bei(stelle)
    }

    /// Die Fläche springt an der Naht einer Schleife zurück nach `ab`: Die Rampe läuft weiter, aber die alten
    /// Abschnitte sprechen von anderen Frames. Ab hier gilt nur noch der laufende Zustand.
    fn live_naht(&mut self, ab: u64) {
        if self.live_an {
            self.live.geschichte.leere();
            self.live.geschichte.merke(ab, self.live.rampe);
        }
    }

    /// Ein Frame durch Isolator und Filter — in dieser Reihenfolge.
    ///
    /// Dieselbe Reihenfolge wie im Kanalzug des Decks und in
    /// `sequenzer/kanalzug.rs`: erst die drei Bänder, dann der Sweep.
    ///
    /// Kein `Vec`, kein `Box`, kein Lock — der Renderer muss dem
    /// Callback vorauslaufen.
    #[inline]
    pub fn schritt(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        if self.live_an {
            let z = &mut self.live;
            let ([fl, fr, gt, gm, gh], filter) = z.rampe.naechstes();
            if let Some((u, q)) = filter
                && (u.to_bits() != z.filter_gestellt.0.to_bits()
                    || q.to_bits() != z.filter_gestellt.1.to_bits())
            {
                z.filter_gestellt = (u, q);
                self.filter.stelle(u, q);
            }
            let (l, r) = if z.eq_aktiv {
                (
                    self.eq_l.schritt(links, gt, gm, gh),
                    self.eq_r.schritt(rechts, gt, gm, gh),
                )
            } else {
                (links, rechts)
            };
            let (l, r) = if self.filter_aktiv {
                self.filter.schritt(l, r)
            } else {
                (l, r)
            };
            return (l * fl, r * fr);
        }
        let [gt, gm, gh] = self.gains;
        let l = self.eq_l.schritt(links, gt, gm, gh);
        let r = self.eq_r.schritt(rechts, gt, gm, gh);
        if self.filter_aktiv {
            self.filter.schritt(l, r)
        } else {
            // `Sweep::schritt` gäbe bei `Modus::Aus` und leerer Blende dasselbe zurück.
            (l, r)
        }
    }
}

/// Alle Ketten einer Fläche samt Kratzpuffer.
///
/// Nur die aktiven stehen darin.
#[derive(Debug)]
pub struct Ketten {
    /// `(Spurnummer, Zug)`, aufsteigend nach Spurnummer.
    zuege: Vec<(usize, Spurzug)>,
    /// Der Mix einer Spur, bevor er durch ihre Kette geht. Einmal
    /// angelegt und für jede Spur wiederbenutzt.
    kratz: Vec<f32>,
    ketten: Vec<Kette>,
    abtastrate: u32,
    live_version: Option<u64>,
    /// Je Live-Spur die Lage an der Wechselstelle einer Live-Epoche desselben Plans, aus der Geschichte der Züge vor
    /// dem Neubau ([`Ketten::uebernimm`]); gilt für den nächsten Neubau, bis ein anderer Plan oder Sprung kommt.
    uebernahme: Vec<LiveUebernahme>,
}

#[derive(Debug, Clone, Copy)]
struct LiveUebernahme {
    spur: usize,
    lage: [f32; LIVE_GROESSEN],
    eq_aktiv: bool,
}

impl Ketten {
    /// Baut die Ketten einer Spurliste. `frames` ist die grösste Fensterlänge,
    /// die je gerechnet wird — der Kratzpuffer wird einmal dafür angelegt.
    pub fn neu(spuren: &[Kette], abtastrate: u32, frames: usize) -> Self {
        let mut s = Self {
            zuege: Vec::with_capacity(spuren.len()),
            kratz: vec![0.0; frames * 2],
            ketten: spuren.to_vec(),
            abtastrate,
            live_version: None,
            uebernahme: Vec::with_capacity(spuren.len()),
        };
        s.setze_zurueck();
        s
    }

    /// Übernimmt eine neue Spurliste. Der Kratzpuffer bleibt liegen.
    ///
    /// Der Renderer bekommt bei jeder Änderung an der Fläche einen neuen Plan — beim
    /// Ziehen eines Clips mehrmals in der Sekunde.
    pub fn setze(&mut self, spuren: &[Kette], abtastrate: u32) {
        self.ketten.clear();
        self.ketten.extend_from_slice(spuren);
        self.abtastrate = abtastrate;
        // Live-Züge kommen in `live` dazu, je Spur höchstens einer: Die Kapazität dafür wächst hier, einmal je
        // Plan, und nicht in `live` beim ersten Griff.
        self.zuege.reserve(self.ketten.len());
        self.setze_zurueck();
    }

    /// Wirft alle Zustände weg und baut sie neu — vor jedem Vorlauf.
    ///
    /// Die Kapazität bleibt. `clear` statt `Vec::new`: Der Renderer
    /// ruft das bei jedem Sprung, und eine Allokation je Sprung wäre auf
    /// dem Thread, der dem Callback vorauslaufen muss, genau die Sorte
    /// Überraschung, die man nicht sucht.
    pub fn setze_zurueck(&mut self) {
        self.zuege.clear();
        self.live_version = None;
        let rate = self.abtastrate as f32;
        for (i, k) in self.ketten.iter().enumerate() {
            if !k.umgangen() {
                self.zuege.push((i, Spurzug::neu(k, rate)));
            }
        }
    }

    /// Legt die Live-Tafel des laufenden Plans über die Züge. Renderer-Faden, vor jedem Block und nach jedem
    /// Neubau; ohne neue Version (und ohne Hand im kanonischen Weg) tut es nichts.
    ///
    /// Eine Spur, die die Hand anfasst, bekommt einen Zug (falls sie noch keinen hat) und rechnet ab da im zweiten
    /// Durchgang von `rendere_fenster`.
    pub fn live(
        &mut self,
        tafel: &crate::schnitt_live::LiveTafel,
        frame: u64,
        vorlauf: Option<u32>,
    ) {
        if tafel.anzahl() == 0 {
            return;
        }
        let version = tafel.version();
        let frisch = self.live_version.is_none();
        if !frisch && self.live_version == Some(version) && !tafel.je_block() {
            return;
        }
        self.live_version = Some(version);
        if frisch {
            // Einmal je Neubau: Platz für einen Zug je Spur der Tafel und für ihre Übernahmen, damit weder ein Griff
            // noch eine Wechselstelle im Renderfaden alloziert (im Pack-Weg trägt die Liste keine Ketten, `setze`
            // reserviert dort nichts).
            self.zuege.reserve(tafel.anzahl());
            self.uebernahme.reserve(tafel.anzahl());
        }
        let rate = self.abtastrate as f32;
        let (min, max) = live_grenzen(self.abtastrate);
        for i in 0..tafel.anzahl() {
            let pos = self.zuege.iter().position(|(s, _)| *s == i);
            let basis_kette = self.ketten.get(i).copied().unwrap_or_default();
            let ueber = if frisch {
                self.uebernahme.iter().find(|u| u.spur == i).copied()
            } else {
                None
            };
            let stand = match tafel.stand(i, frame) {
                Some(s) => s,
                None => {
                    let war_live = pos.is_some_and(|p| self.zuege[p].1.ist_live());
                    if !war_live && ueber.is_none() {
                        continue;
                    }
                    crate::schnitt_live::LiveStand {
                        faktor_l: 1.0,
                        faktor_r: 1.0,
                        kette: basis_kette,
                        ohne_bahn: false,
                    }
                }
            };
            let einstieg = match (frisch, ueber) {
                (true, Some(u)) => LiveEinstieg::Uebernahme {
                    lage: u.lage,
                    eq_aktiv: u.eq_aktiv,
                    min,
                    max,
                    warte: vorlauf.unwrap_or(0),
                },
                (true, None) => LiveEinstieg::Sofort,
                (false, _) => LiveEinstieg::Gleiten { min, max },
            };
            let basis = live_basis(&basis_kette);
            match pos {
                Some(p) => self.zuege[p]
                    .1
                    .setze_live(&stand, einstieg, basis, true, frame),
                None => {
                    // Der neue Zug schwingt dort ein, wo die Rampe beginnt: am Ziel, auf der Basis oder auf der
                    // übernommenen Lage (die Bänder führt ohnehin die Rampe).
                    let start = match einstieg {
                        LiveEinstieg::Sofort => stand.kette,
                        LiveEinstieg::Gleiten { .. } => basis_kette,
                        LiveEinstieg::Uebernahme { lage, .. } => Kette {
                            filter: lage[LIVE_FILTER],
                            resonanz: lage[LIVE_GUETE],
                            ..stand.kette
                        },
                    };
                    let mut zug = Spurzug::neu(&start, rate);
                    zug.setze_live(&stand, einstieg, basis, false, frame);
                    // Aufsteigend nach Spurnummer, wie `setze_zurueck` sie legt (dieselbe Summenreihenfolge).
                    let an = self
                        .zuege
                        .iter()
                        .position(|(s, _)| *s > i)
                        .unwrap_or(self.zuege.len());
                    self.zuege.insert(an, (i, zug));
                }
            }
        }
    }

    /// Vor dem Neubau einer Live-Epoche desselben Plans: je Live-Spur die Lage merken, die ihr Zug an der
    /// Wechselstelle `ab` ausgab oder ausgibt. Der Zug der neuen Epoche beginnt dort und gleitet zum neuen Wert, statt
    /// zu springen. Renderer-Faden: keine Allokation (die Kapazität legt `live` einmal je Neubau an).
    pub fn uebernimm(&mut self, ab: u64) {
        // Ohne Live-Zug hat ein abgebrochener Vorlauf die Züge schon geleert: Dann gilt die noch nicht angelegte
        // Übernahme weiter.
        if !self.zuege.iter().any(|(_, z)| z.ist_live()) {
            return;
        }
        self.uebernahme.clear();
        for (spur, zug) in &self.zuege {
            let Some(lage) = zug.lage_bei(ab) else {
                continue;
            };
            if self.uebernahme.len() < self.uebernahme.capacity() {
                self.uebernahme.push(LiveUebernahme {
                    spur: *spur,
                    lage,
                    eq_aktiv: zug.live.eq_aktiv,
                });
            }
        }
    }

    /// Ein anderer Plan, ein Sprung oder der fertige Vorlauf: Keine Lage wird mehr übernommen.
    pub fn uebernahme_verwerfen(&mut self) {
        self.uebernahme.clear();
    }

    /// Die Naht einer Schleife: Der Renderer rechnet ab `ab` weiter, die Rampen laufen durch.
    pub fn naht(&mut self, ab: u64) {
        for (_, zug) in &mut self.zuege {
            zug.live_naht(ab);
        }
    }

    /// Die Rate, mit der diese Züge gebaut sind.
    pub fn abtastrate(&self) -> u32 {
        self.abtastrate
    }

    /// Ob überhaupt eine Kette rechnet.
    pub fn leer(&self) -> bool {
        self.zuege.is_empty()
    }

    /// Ob diese Spur durch eine Kette läuft.
    pub fn hat(&self, spur: usize) -> bool {
        self.zuege.iter().any(|(i, _)| *i == spur)
    }

    /// Die Spurnummern mit Kette, aufsteigend — die Reihenfolge, in der
    /// Bounce und Spieler summieren müssen.
    ///
    /// Nur für Tests. Im Betrieb fragt niemand danach: Der Renderer summiert über
    /// [`Ketten::teile`], und der Bounce hat seine eigene Liste.
    #[cfg(test)]
    pub fn spuren(&self) -> impl Iterator<Item = usize> + '_ {
        self.zuege.iter().map(|(i, _)| *i)
    }

    /// Zerlegt sich in seine Teile, damit ein Aufrufer Kratzpuffer und Zug
    /// gleichzeitig ausleihen kann.
    ///
    /// Das ist kein Kunstgriff, sondern die einzige Form, in der
    /// `rendere_fenster` beides braucht: erst in den Kratzpuffer mischen,
    /// dann ihn durch den Zug schicken. Zwei getrennte `&mut self`-Methoden
    /// gäben denselben Code mit einer Kopie dazwischen.
    pub fn teile(&mut self, frames: usize) -> (&mut [(usize, Spurzug)], &mut [f32]) {
        if self.kratz.len() < frames * 2 {
            self.kratz.resize(frames * 2, 0.0);
        }
        (&mut self.zuege, &mut self.kratz[..frames * 2])
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f32 = 48_000.0;

    /// Die Vorgabe ist neutral — und das ist die tragende Zusicherung.
    #[test]
    fn die_vorgabe_wird_umgangen() {
        let k = Kette::default();
        assert!(k.umgangen(), "die Vorgabe rechnet mit");
        assert_eq!(k.gains(), [1.0, 1.0, 1.0], "und zwar exakt 1,0");
        // Kontrolle: ein einziger Schnitt schaltet sie ein.
        let mut k2 = k;
        k2.baender[0] = 0.4;
        assert!(
            !k2.umgangen(),
            "ein Schnitt hat die Kette NICHT eingeschaltet"
        );
        // Auch die Totzone des Filters zaehlt als neutral - eine feste Art nicht.
        let mut k3 = k;
        k3.filter = 0.01;
        assert!(k3.umgangen(), "0,01 liegt in der Totzone");
        k3.filter = 0.5;
        assert!(!k3.umgangen(), "0,5 ist ein halb zugezogener Hochpass");
        let mut k4 = k;
        k4.filter_art = Filterart::Tief;
        assert!(
            !k4.umgangen(),
            "ein reiner Tiefpass hat keine neutrale Stellung"
        );
    }

    /// Unsinn steht in der Mitte, statt die Spur zu verstummen.
    #[test]
    fn unsinn_wird_geheilt() {
        let k = Kette {
            baender: [f32::NAN, -3.0, 7.0],
            filter_art: Filterart::Sweep,
            filter: f32::INFINITY,
            resonanz: f32::NAN,
        }
        .geheilt();
        assert_eq!(k.baender, [0.5, 0.0, 1.0]);
        assert_eq!(k.filter, 0.0);
        assert_eq!(k.resonanz, Q_NEUTRAL);
    }

    /// Ein frischer Zug ist eingeschwungen: Sein Filter ruht, bevor das
    /// erste Sample kommt. Ohne das trüge jeder Vorlauf eine Rampe mit.
    #[test]
    fn ein_frischer_zug_ist_eingeschwungen() {
        let kette = Kette {
            filter: -0.8,
            ..Kette::default()
        };
        let zug = Spurzug::neu(&kette, FS);
        assert!(zug.filter.ruht(), "die Blende des Sweeps rampt noch");
        assert!(zug.filter_aktiv);
    }

    /// Zwei Züge derselben Kette rechnen Bit für Bit dasselbe — die
    /// Bedingung dafür, dass Bounce und Spieler zusammenfinden.
    #[test]
    fn zwei_zuege_derselben_kette_sind_gleich() {
        let kette = Kette {
            baender: [0.2, 0.5, 0.8],
            filter_art: Filterart::Tief,
            filter: 0.1,
            resonanz: 1.4,
        };
        let mut a = Spurzug::neu(&kette, FS);
        let mut b = Spurzug::neu(&kette, FS);
        let mut z: u32 = 0x1234_5678;
        let mut unterschied = false;
        for _ in 0..5_000 {
            z = z.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let x = ((z >> 8) as f32 / 8_388_608.0) - 1.0;
            let (al, ar) = a.schritt(x, -x);
            let (bl, br) = b.schritt(x, -x);
            assert_eq!(al.to_bits(), bl.to_bits());
            assert_eq!(ar.to_bits(), br.to_bits());
            if (al - x).abs() > 1e-6 {
                unterschied = true;
            }
        }
        // Kontrolle: Der Zug tut ueberhaupt etwas - zwei Durchleitungen
        // waeren auch gleich.
        assert!(unterschied, "der Zug hat gar nicht gefiltert");
    }

    /// Nur die eingestellten Spuren bekommen einen Zug.
    #[test]
    fn nur_aktive_spuren_stehen_in_den_ketten() {
        let neutral = Kette::default();
        let aktiv = Kette {
            baender: [0.0, 0.5, 0.5],
            ..Kette::default()
        };
        let k = Ketten::neu(&[neutral, aktiv, neutral, aktiv], 48_000, 64);
        assert_eq!(k.spuren().collect::<Vec<_>>(), vec![1, 3]);
        assert!(!k.leer());
        assert!(k.hat(1) && !k.hat(2));
        let leer = Ketten::neu(&[neutral, neutral], 48_000, 64);
        assert!(leer.leer(), "eine Flaeche ohne Kette haelt keinen Zustand");
    }

    /// Eine Tafel mit einer Spur ohne Kette und ohne Fahrt; die Hand stellt nur den Pegel.
    fn tafel_b() -> crate::schnitt_live::LiveTafel {
        crate::schnitt_live::LiveTafel::neu(
            vec![crate::schnitt_live::SpurBasis {
                spur: Some(0),
                gain: 1.0,
                pan: 0.0,
                kette: Kette::default(),
                kette_gesperrt: None,
                hat_bahn: false,
                gesperrt: None,
            }],
            None,
        )
    }

    fn pegel_c(tafel: &crate::schnitt_live::LiveTafel, gain: f32) {
        let w = crate::schnitt_live::LiveWerte {
            gain: Some(gain),
            ..Default::default()
        };
        tafel.schreibe(0, &w).unwrap();
    }

    /// `n` Frames Gleichspannung durch den Zug der Spur 0: der hörbare Faktor je Frame.
    fn frames_b(ketten: &mut Ketten, n: usize, aus: &mut Vec<f32>) {
        let (zuege, _) = ketten.teile(n);
        let (_, zug) = zuege.iter_mut().find(|(s, _)| *s == 0).unwrap();
        for _ in 0..n {
            aus.push(zug.schritt(1.0, 1.0).0);
        }
    }

    /// Grösster durch mittleren Schritt des Pegels in dB, Schritt je Frame.
    fn treppe_b(aus: &[f32]) -> f32 {
        let db: Vec<f32> = aus.iter().map(|x| 20.0 * x.log10()).collect();
        let schritte: Vec<f32> = db.windows(2).map(|w| (w[1] - w[0]).abs()).collect();
        let mittel = schritte.iter().sum::<f32>() / schritte.len() as f32;
        schritte.iter().copied().fold(0.0, f32::max) / mittel
    }

    /// Ein Zug von 1,0 auf 0,01 (−40 dB) steht nach der halben Dauer bei −20 dB (0,1), nicht bei 0,505 wie eine
    /// Gerade im Wert; die Filterstellung von −0,6 nach 0,6 steht in der Mitte bei 0 (die Grenzfrequenz läuft so in
    /// Oktaven); am Ende gilt Bit für Bit der gelieferte Wert. Die Dauer ist 5/4 des Abstands, geklemmt auf die
    /// Grenzen.
    #[test]
    fn rampe_pegel_in_db_filter_linear_ende_exakt() {
        let (min, max) = live_grenzen(48_000);
        assert_eq!(
            (min, max),
            (1_440, 2_560),
            "30 ms und 5/4 eines Blocks bei 48 kHz"
        );
        assert_eq!(
            live_grenzen(96_000),
            (2_880, 3_840),
            "dort sind 40 ms länger als 5/4 Block"
        );
        let mut r = LiveRampe::steht([1.0, 1.0, 1.0, 1.0, 1.0, -0.6, 1.0]);
        let ziel = [0.01, 0.01, 1.0, 0.5, 1.0, 0.6, 2.0];
        assert!(r.ziel(ziel, min, max, 0));
        assert_eq!(r.dauer, max, "ohne vorigen Wert die längste Rampe");
        for _ in 0..1_280 {
            r.naechstes();
        }
        let ([fl, _, _, gm, _], _) = r.naechstes();
        assert!((20.0 * fl.log10() + 20.0).abs() < 0.01, "Mitte in dB: {fl}");
        assert!((gm - 0.5f32.sqrt()).abs() < 1e-3, "das Band ebenso: {gm}");
        assert!(r.wert[LIVE_FILTER].abs() < 1e-3, "die Stellung linear");
        for _ in 1_281..max {
            r.naechstes();
        }
        assert!(
            r.wert
                .iter()
                .zip(ziel)
                .all(|(a, b)| a.to_bits() == b.to_bits()),
            "am Ende exakt das Ziel"
        );
        // Der Abstand bestimmt die Dauer: zwei Werte im Abstand eines Blocks — 5/4 davon; ein knapper — die Untergrenze.
        let mut r = LiveRampe::steht([1.0; LIVE_GROESSEN]);
        r.ziel([0.5; LIVE_GROESSEN], min, max, 0);
        for _ in 0..2_048 {
            r.naechstes();
        }
        r.ziel([0.25; LIVE_GROESSEN], min, max, 0);
        assert_eq!(r.dauer, 2_560);
        for _ in 0..500 {
            r.naechstes();
        }
        r.ziel([0.125; LIVE_GROESSEN], min, max, 0);
        assert_eq!(r.dauer, min);
        // Derselbe Wert noch einmal: Die Rampe läuft weiter.
        assert!(!r.ziel([0.125; LIVE_GROESSEN], min, max, 0));
    }

    /// Der Renderer liest die Tafel je Block; ein Pegelzug in 30 Werten klingt mit der Rampe gleichmässig (grösster
    /// Schritt höchstens das Doppelte des mittleren). Kontrolle: Setzt jeder Block seinen Wert sofort (wie nach einem
    /// Neubau), steht der Pegel zwischen den Sprüngen still — eine Treppe.
    #[test]
    fn werte_je_block_gleiten_ohne_treppe() {
        let zug = |sofort: bool| {
            let tafel = tafel_b();
            let mut ketten = Ketten::neu(&[Kette::default()], 48_000, 2_048);
            let mut aus = Vec::new();
            for n in 0..30u64 {
                pegel_c(&tafel, 10f32.powf(-0.8 * n as f32 / 20.0));
                if sofort {
                    ketten.setze_zurueck();
                }
                ketten.live(&tafel, n * 2_048, None);
                frames_b(&mut ketten, 2_048, &mut aus);
            }
            treppe_b(&aus[3 * 2_048..])
        };
        let rampe = zug(false);
        assert!(rampe < 2.0, "mit Rampe: Treppe {rampe}");
        let stufen = zug(true);
        assert!(
            stufen > 100.0,
            "Kontrolle: sofort gesetzt treppt es ({stufen})"
        );
    }

    /// Eine Live-Epoche desselben Plans baut die Züge neu. Mit [`Ketten::uebernimm`] beginnt der neue Zug an der Stelle
    /// mit dem Faktor, den der alte dort ausgab, steht über den Vorlauf und gleitet dann. Kontrolle: Ohne Übernahme
    /// springt er dort auf den neuen Wert.
    #[test]
    fn wechselstelle_uebernimmt_die_lage() {
        const STELLE: u64 = 3_300;
        let lauf = |uebernehmen: bool| {
            let tafel = tafel_b();
            let mut ketten = Ketten::neu(&[Kette::default()], 48_000, 2_048);
            let mut aus = Vec::new();
            pegel_c(&tafel, 1.0);
            ketten.live(&tafel, 0, None);
            frames_b(&mut ketten, 2_048, &mut aus);
            pegel_c(&tafel, 0.25);
            ketten.live(&tafel, 2_048, None);
            frames_b(&mut ketten, 2_048, &mut aus);
            ketten.live(&tafel, 4_096, None);
            frames_b(&mut ketten, 2_048, &mut aus);
            let alt = aus[STELLE as usize];
            assert!(
                alt > 0.3 && alt < 0.9,
                "die Rampe läuft an der Stelle noch: {alt}"
            );
            // Die Live-Epoche: übernehmen (oder nicht), neu bauen, Vorlauf, ab der Stelle weiter.
            if uebernehmen {
                ketten.uebernimm(STELLE);
            } else {
                ketten.uebernahme_verwerfen();
            }
            ketten.setze(&[Kette::default()], 48_000);
            pegel_c(&tafel, 0.1);
            ketten.live(&tafel, STELLE, Some(9_600));
            let mut vorlauf = Vec::new();
            frames_b(&mut ketten, 9_600, &mut vorlauf);
            let mut danach = Vec::new();
            frames_b(&mut ketten, 2_048, &mut danach);
            (alt, vorlauf, danach)
        };
        let (alt, vorlauf, danach) = lauf(true);
        assert!(
            vorlauf.iter().all(|x| (x - alt).abs() < 1e-5 * alt),
            "der Vorlauf steht auf der übernommenen Lage"
        );
        assert!(
            (danach[0] - alt).abs() < 1e-5 * alt,
            "kein Sprung: {} gegen {alt}",
            danach[0]
        );
        assert!(
            danach[1] < danach[0] && danach[2_047] < alt,
            "und von dort gleitet er zum neuen Wert"
        );
        let (alt, _, danach) = lauf(false);
        assert!(
            (danach[0] - 0.1).abs() < 1e-6 && alt - danach[0] > 0.2,
            "Kontrolle: ohne Übernahme springt er von {alt} auf {}",
            danach[0]
        );
    }

    /// Bricht der Vorlauf einer Live-Epoche ab, sind die Züge danach geleert; die nächste Live-Epoche findet keinen, und
    /// die gemerkte Lage gilt weiter, statt dass die Spur auf den neuen Wert springt.
    #[test]
    fn abgebrochener_vorlauf_behaelt_die_uebernahme() {
        let tafel = tafel_b();
        let mut ketten = Ketten::neu(&[Kette::default()], 48_000, 2_048);
        let mut aus = Vec::new();
        pegel_c(&tafel, 1.0);
        ketten.live(&tafel, 0, None);
        frames_b(&mut ketten, 2_048, &mut aus);
        pegel_c(&tafel, 0.25);
        ketten.live(&tafel, 2_048, None);
        frames_b(&mut ketten, 2_048, &mut aus);
        let alt = aus[3_300];
        ketten.uebernimm(3_300);
        ketten.setze(&[Kette::default()], 48_000);
        ketten.live(&tafel, 3_300, Some(100));
        // Der Vorlauf bricht ab (eine dringende Absicht): leere Züge, dann die nächste Live-Epoche.
        ketten.setze_zurueck();
        ketten.uebernimm(3_400);
        ketten.setze(&[Kette::default()], 48_000);
        pegel_c(&tafel, 0.1);
        ketten.live(&tafel, 3_400, Some(0));
        let mut danach = Vec::new();
        frames_b(&mut ketten, 2, &mut danach);
        assert!(
            (danach[0] - alt).abs() < 1e-5 * alt,
            "die gemerkte Lage gilt weiter: {} gegen {alt}",
            danach[0]
        );
    }

    /// Nach dem Rücksprung einer Schleife gilt ab ihrem Anfang der Zustand, mit dem der Zug weiterläuft.
    #[test]
    fn naht_verankert_die_laufende_rampe() {
        fn zug(k: &Ketten) -> &Spurzug {
            &k.zuege.iter().find(|(s, _)| *s == 0).unwrap().1
        }
        let tafel = tafel_b();
        let mut ketten = Ketten::neu(&[Kette::default()], 48_000, 2_048);
        let mut aus = Vec::new();
        pegel_c(&tafel, 1.0);
        ketten.live(&tafel, 10_000, None);
        frames_b(&mut ketten, 2_048, &mut aus);
        pegel_c(&tafel, 0.25);
        ketten.live(&tafel, 12_048, None);
        frames_b(&mut ketten, 1_000, &mut aus);
        assert!(
            zug(&ketten).lage_bei(100).is_none(),
            "Kontrolle: vor der Naht trägt kein Abschnitt die Stelle 100"
        );
        ketten.naht(0);
        let lage = zug(&ketten).lage_bei(100).unwrap();
        let mut weiter = Vec::new();
        frames_b(&mut ketten, 101, &mut weiter);
        assert!(
            (lage[0] - weiter[100]).abs() < 1e-5,
            "{} gegen {}",
            lage[0],
            weiter[100]
        );
        assert!(
            lage[0] > 0.25 && lage[0] < 1.0,
            "mitten in der Rampe: {}",
            lage[0]
        );
        assert_eq!(
            zug(&ketten).live.geschichte.n,
            1,
            "nach der Naht nur der laufende Abschnitt"
        );
    }
}
