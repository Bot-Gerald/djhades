//! Tantalos (`tensionstring`, Geräteart `stringbass`): ein Bass aus einer gespannten Saite.
//!
//! Die Saite. Eine angerissene Saite wird länger, solange sie ausschlägt, und mit der Länge steigt ihre Spannung: Der
//! Ton schnellt hoch und fällt zurück, je härter gespielt, desto weiter (Kirchhoff 1883, Carrier 1945). Gerechnet wird sie
//! in ihren Eigenschwingungen (Moden) `qₖ`:
//!
//! `q̈ₖ + 2σₖ·q̇ₖ + ω²k²(1 + Bk² + βg·S)·qₖ = 0`, `S = Σ k²·qₖ²`

use super::bausteine::toward_faktor;
use super::faecher::{Einzug, Faecher, ZUSTAND_WERTE_MAX};
use super::phlegethon::{HALBBAND, allpass};
use super::trommeln::Werte;
use super::vierer::V4;
use super::{Innen, Takt};

/// Plätze der Tafel `tensionstring` (`tantalos_katalog.rs`).
const SPANNUNG: usize = 0;
const ZUPFSTELLE: usize = 1;
const NACHLASS: usize = 2;
const NACHSCHWINGEN: usize = 3;
const HALTEN: usize = 4;
const FILTER_HZ: usize = 5;
const RESONANZ: usize = 6;
const DRIVE: usize = 7;
const FEDERN: usize = 8;
const FEDER_TAKT: usize = 9;
const BREITE: usize = 10;

/// So viele Moden trägt die Saite, in Vierern gerechnet.
const N: usize = 64;
/// Frames zwischen zwei Steuerwerten; dazwischen laufen die Gewichte auf Geraden.
const STEUERTAKT: u32 = 32;
/// Steife der Saite.
const STEIFE: f32 = 3.0e-5;
/// Um so viel schneller klingt Mode `k` aus: `σₖ = σ₀(1 + 0,005·k²)`.
const HOEHENVERLUST: f32 = 0.005;
/// Ab dieser Mode ist der Anriss weich, bei Anschlag 100.
const WEICH_AB: f32 = 36.0;
/// Halbe Breite des Anrisses in Sekunden (acht Frames bei 48 kHz).
const ANRISS_S: f32 = 8.0 / 48_000.0;
/// Höchste Frequenz einer Mode als Teil der halben Abtastrate.
const MODEN_BIS: f32 = 0.5;
/// Nach dem Loslassen: Zeit bis −60 dB.
const LOSLASSEN_S: f32 = 0.09;
/// Bindung: Zeitkonstante des Gleitens.
const GLEITEN_S: f64 = 0.015;
/// Glättung der Regler unter der Hand.
const GLATT_S: f64 = 0.008;
/// Feder: Rest je Umlauf, Hub am Filter in Oktaven, am Abgriff und am Ton in Halbtönen.
const FEDER_REST: f32 = 0.55;
const FEDER_OKT: f32 = 3.0;
const FEDER_TON: f32 = 0.5;
const ABGRIFF: f32 = 0.4;
const FEDER_ABGRIFF: f32 = -0.18;
/// Zwei Abgriffe links und rechts der Mitte, so weit auseinander bei Breite 1, erst ab dieser Mode: Grundton und Oktave
/// bleiben in der Mitte.
const SPREIZUNG: f32 = 0.09;
/// Der Anriss sitzt in der Mitte, die Breite geht dahinter auf: Zeitkonstante in Sekunden.
const BREIT_NACH_S: f32 = 0.012;
const BREIT_AB: usize = 2;
/// Obertöne gegen den Grundton: Er trägt.
const OBERTON: f32 = 0.76;
/// `1/Q²` jeder Hälfte des Filters (zusammen 24 dB je Oktave) bei Resonanz 0 (ohne Spitze) und 1 (Spitze +24 dB).
const RESONANZ_AUS: f32 = 2.0;
const RESONANZ_VOLL: f32 = 0.065;
/// Grundton vor der Kennlinie und sauber dahinter: Der Druck im Tief hängt nicht am Drive.
const GRUND_VORN: f32 = 1.0;
const GRUND: f32 = 1.0;
/// Ein harter Anschlag öffnet das Filter: Oktaven zwischen Grundstärke und doppelter Stärke.
const HART_OKT: f32 = 1.2;
/// Und er kommt lauter an, auch hinter der Kennlinie: Hochzahl der Stärke.
const HART_PEGEL: f32 = 0.4;
/// Eingangspegel der Kennlinie bei 0 dB Drive.
const EINGANG: f32 = 0.55;
/// Tiefe Töne lauter, hohe leiser: so viele Oktaven Pegel je Oktave Ton, gerechnet um Note 36.
const LAGE: f32 = 0.2;
/// Gleichspannungssperre.
const SPERRE_HZ: f32 = 10.0;
/// Pegel am Ausgang.
const AUSGANG: f32 = 0.36;
/// Unter diesem Nachlass ist die Zusatzspannung null, unter dieser Energie ruht die Saite.
const NACHLASS_NULL: f32 = 1e-4;
const STILL: f32 = 1e-9;
/// Kleinste Beträge der Moden (Denormals).
const KLEIN: f32 = 1e-15;

/// Umläufe der Feder je Takt je Stufe: Viertel, punktierte Achtel, Achtel, Achteltriole, Sechzehntel, Sechzehnteltriole,
/// Zweiunddreißigstel.
pub(super) const FEDER_JE_TAKT: [f32; 7] = [4.0, 16.0 / 3.0, 8.0, 12.0, 16.0, 24.0, 32.0];

/// `k²` und `k²(1 + Bk²)` je Mode.
const QUADRATE: ([f32; N], [f32; N]) = {
    let (mut a, mut b) = ([0.0; N], [0.0; N]);
    let mut i = 0;
    while i < N {
        let k = (i + 1) as f32;
        a[i] = k * k;
        b[i] = k * k * (1.0 + STEIFE * k * k);
        i += 1;
    }
    (a, b)
};

/// Die Fächer des Tons in der Leitung seines Platzes.
struct Saite<'a> {
    /// Ausschlag und Schritt je Mode.
    q: &'a mut [f32; N],
    p: &'a mut [f32; N],
    /// `AₖKₖ`, `Aₖk²` und `Bₖ` des Steuertakts.
    ak: &'a mut [f32; N],
    aq: &'a mut [f32; N],
    b: &'a mut [f32; N],
    /// Gewicht am Abgriff und sein Schritt je Frame.
    w: &'a mut [f32; N],
    dw: &'a mut [f32; N],
    /// Dasselbe für den halben Unterschied der beiden Abgriffe.
    u: &'a mut [f32; N],
    du: &'a mut [f32; N],
    /// Form des Anrisses, Ausschlag je Mode bei Anschlag 100.
    e: &'a mut [f32; N],
}
const _: () = assert!(10 * N <= ZUSTAND_WERTE_MAX);

impl<'a> Saite<'a> {
    #[inline]
    fn aus(leitung: &'a mut [f32]) -> Option<Self> {
        let mut f = Faecher::neu(leitung);
        Some(Self {
            q: f.nimm()?,
            p: f.nimm()?,
            ak: f.nimm()?,
            aq: f.nimm()?,
            b: f.nimm()?,
            w: f.nimm()?,
            dw: f.nimm()?,
            u: f.nimm()?,
            du: f.nimm()?,
            e: f.nimm()?,
        })
    }
}

/// Eine Tantalos-Instanz: ein Ton je Spur.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Tantalos {
    fs: f32,
    /// Frames je Takt; ohne Tempo gelten 120 Schläge.
    takt: f32,
    /// Die Note, der Abstand des Gleitens in Halbtönen und der Anschlag (1 bei Grundstärke 100).
    note: f32,
    ab: f32,
    anschlag: f32,
    /// Geglättet und ihre Ziele: Filter (log₂ Hz), Drive (linear), Federn, `1/Q²` jeder Filterhälfte, Breite.
    glatt: [f32; 5],
    ziel: [f32; 5],
    /// Dämpfung der Mode 1 je Sekunde, Halten, Zusatzspannung `β` bei Anschlag 100, die Dehnung des Anrisses, auf die sie
    /// sich bezieht, und der Nachlass als Faktor je Frame.
    sigma: f32,
    halten: f32,
    spannung: f32,
    dehnung: f32,
    c_nachlass: f32,
    /// Zupfstelle für den nächsten Anriss.
    zupf: f32,
    /// Umläufe der Feder je Takt, ihre Lage und ihr Rest.
    feder_je_takt: f32,
    feder_u: f32,
    /// Stand der Zusatzspannung (1 am Anriss) und `θ²β/2`.
    g: f32,
    c2: f32,
    /// Ausschlag der Mode 1 am Anriss und jetzt, der gemessene Zug in Halbtönen.
    start: f32,
    stand: f32,
    zug: f32,
    /// Drive: die letzten drei Werte der Saite, der letzte Eingang der Kennlinie mit seiner Wurzel, das Halbband zurück
    /// auf die Rate des Geräts; Gleichspannungssperre: letzter Ein- und Ausgang.
    vorher: [f32; 3],
    kennlinie: [f32; 2],
    halbband: [f32; 5],
    sperre: [f32; 2],
    /// Pegel vor und hinter der Kennlinie, des sauberen Grundtons und der Seiten, und ihr Schritt je Frame.
    pegel: [f32; 4],
    pegel_schritt: [f32; 4],
    filter_hz: f32,
    bis_steuer: u32,
    anriss: u32,
    /// Wie viele Vierer von Moden unter der Grenze liegen.
    vierer: u8,
    einzug: Einzug,
    gebunden: bool,
    gate: bool,
    lebt: bool,
}

impl Tantalos {
    /// Eine stille Instanz bei der Rate `fs`.
    pub fn neu(fs: f32) -> Self {
        Self {
            fs: fs.max(1.0),
            takt: 2.0 * fs.max(1.0),
            note: 33.0,
            ab: 0.0,
            anschlag: 1.0,
            glatt: [9.0, 1.0, 0.0, 1.0, 0.0],
            ziel: [9.0, 1.0, 0.0, 1.0, 0.0],
            sigma: 1.0,
            halten: 0.0,
            spannung: 0.0,
            dehnung: 1.0,
            c_nachlass: 0.0,
            zupf: 0.18,
            feder_je_takt: 16.0,
            feder_u: 0.0,
            g: 0.0,
            c2: 0.0,
            start: 1.0,
            stand: 0.0,
            zug: 0.0,
            vorher: [0.0; 3],
            kennlinie: [0.0, 1.0],
            halbband: [0.0; 5],
            sperre: [0.0; 2],
            pegel: [0.0; 4],
            pegel_schritt: [0.0; 4],
            filter_hz: 0.0,
            bis_steuer: 0,
            anriss: 0,
            vierer: 0,
            einzug: Einzug::FRISCH,
            gebunden: false,
            gate: false,
            lebt: false,
        }
    }

    /// Übernimmt den Reglerblock. Die Zupfstelle gilt ab dem nächsten Anriss, alles andere sofort.
    /// Echtzeit-fest: zwei Exponentialfunktionen, ein Logarithmus, ein `exp_m1`.
    pub fn setze_werte(&mut self, werte: &Werte) {
        self.ziel = [
            werte[FILTER_HZ].max(1.0).log2(),
            10f32.powf(werte[DRIVE] / 20.0),
            werte[FEDERN],
            RESONANZ_AUS * (RESONANZ_VOLL / RESONANZ_AUS).powf(werte[RESONANZ]),
            werte[BREITE],
        ];
        self.sigma = 6.908 / werte[NACHSCHWINGEN].max(0.01);
        self.halten = werte[HALTEN];
        // Der Anriss gibt der Saite Schwung, keinen Ausschlag: Gespannt schwingt sie um `√F` enger. Damit der Ton um die
        // Halbtöne des Reglers hochschnellt (`F` mal so viel Spannung), ist `β` darum `F² − F`.
        let f = (werte[SPANNUNG] / 6.0).exp2();
        self.spannung = f * f - f;
        self.c_nachlass = toward_faktor(f64::from(self.fs), f64::from(werte[NACHLASS])) as f32;
        self.zupf = werte[ZUPFSTELLE];
        let stufe = werte[FEDER_TAKT].round().clamp(0.0, 6.0) as usize;
        self.feder_je_takt = FEDER_JE_TAKT[stufe.min(6)];
    }

    /// Das Tempo des Sequenzers für die Feder.
    #[inline]
    pub fn tempo(&mut self, takt: Takt) {
        if takt.frames.is_finite() && takt.frames > 0.0 {
            self.takt = takt.frames;
        }
    }

    /// Reißt eine frische Saite an. Die Leitung sieht erst der nächste Frame.
    pub fn anschlag(&mut self, note: u8, velocity: u8, werte: &Werte, takt: Takt) {
        self.setze_werte(werte);
        self.tempo(takt);
        self.glatt = self.ziel;
        self.note = f32::from(note);
        self.ab = 0.0;
        self.reisse_an(velocity, false);
    }

    /// Bindet eine überlappende Note: Die Saite schwingt weiter, der Ton gleitet, jede Mode bekommt den Ausschlag eines
    /// frischen Anrisses zurück. Neu gespannt wird sie nicht, sonst schnellte der Ton hoch, statt zu gleiten.
    pub fn binde(&mut self, note: u8, velocity: u8, werte: &Werte, takt: Takt) {
        self.setze_werte(werte);
        self.tempo(takt);
        self.ab += self.note - f32::from(note);
        self.note = f32::from(note);
        self.reisse_an(velocity, true);
    }

    fn reisse_an(&mut self, velocity: u8, gebunden: bool) {
        self.anschlag = f32::from(velocity.max(1)) / 100.0;
        self.gebunden = gebunden && self.lebt;
        // Gebunden wird nicht gezupft: Spannung und Feder laufen weiter, der Ton gleitet von Note zu Note.
        if !self.gebunden {
            self.g = 1.0;
            self.feder_u = 0.0;
        }
        self.anriss = 0;
        self.bis_steuer = 0;
        self.gate = true;
        self.lebt = true;
    }

    /// Die Hand legt sich auf die Saite.
    pub fn loslassen(&mut self) {
        self.gate = false;
    }

    /// Ob nichts mehr klingt.
    #[inline]
    pub fn ruht(&self) -> bool {
        !self.lebt
    }

    /// Innenwerte: Ausschlag der Saite, klingender Ton, Filter nach der Feder, die Auslenkung der Feder als LFO.
    pub fn innen(&self) -> Innen {
        Innen {
            filter_hz: self.filter_hz,
            huelle: self.stand / self.start.max(1e-6),
            lfo: self.auslenkung(),
            ton_hz: self.grundton() * (self.zug / 12.0).exp2(),
            eigen: [
                self.ab + FEDER_TON * self.auslenkung() + self.zug,
                self.anschlag,
                f32::NAN,
            ],
            ..Innen::NICHTS
        }
    }

    /// Die Feder in diesem Augenblick, −1 bis 1.
    #[inline]
    fn feder(&self) -> f32 {
        FEDER_REST.powf(self.feder_u) * (core::f32::consts::TAU * self.feder_u).cos()
    }

    /// Wie weit die Feder gerade auslenkt: mit dem Regler und dem Anschlag.
    #[inline]
    fn auslenkung(&self) -> f32 {
        self.glatt[2] * self.anschlag * self.feder()
    }

    /// Die Tonhöhe ohne den Zug der Spannung, in Hz.
    #[inline]
    fn grundton(&self) -> f32 {
        440.0 * ((self.note + self.ab + FEDER_TON * self.auslenkung() - 69.0) / 12.0).exp2()
    }

    /// Das nächste Frame: Mitte und halber Unterschied der Seiten. Rechts ist ihre Summe, links ihre Differenz (links liest
    /// näher am Steg, wie im Bild der Oberfläche); in Mono bleibt genau die Mitte.
    #[inline]
    pub fn naechstes(&mut self, leitung: &mut [f32]) -> (f32, f32) {
        if !self.lebt {
            return (0.0, 0.0);
        }
        let Some(mut s) = Saite::aus(leitung) else {
            self.lebt = false;
            return (0.0, 0.0);
        };
        if self.einzug.zieht_ein() {
            s.q.fill(0.0);
            s.p.fill(0.0);
            s.w.fill(0.0);
            s.dw.fill(0.0);
            s.u.fill(0.0);
            s.du.fill(0.0);
        }
        if self.bis_steuer == 0 {
            self.steuere(&mut s);
            self.bis_steuer = STEUERTAKT;
        }
        self.bis_steuer -= 1;
        let kraft = self.kraft();
        let (x, seite) = self.schwinge(&mut s, kraft);
        if !x.is_finite() {
            self.lebt = false;
            return (0.0, 0.0);
        }
        self.g -= self.g * self.c_nachlass;
        if self.g < NACHLASS_NULL {
            self.g = 0.0;
        }
        let [vor, _, grund, breit] = self.pegel;
        let mitte = self.verzerre(x, grund * s.q[0]);
        // Dieselbe Kennlinie hält auch die Seiten zurück: Sie wachsen nie über die Mitte hinaus.
        let (v, u) = (self.kennlinie[0], vor * seite);
        (mitte, breit * seite / (1.0 + v * v + u * u).sqrt())
    }

    /// Der Anriss als kurzer weicher Stoß: So viel der Form bekommt die Saite in diesem Frame.
    #[inline]
    fn kraft(&mut self) -> f32 {
        let breite = (ANRISS_S * self.fs).round().max(2.0);
        let n = self.anriss as f32;
        self.anriss = self.anriss.saturating_add(1);
        if n >= breite || self.gebunden {
            return 0.0;
        }
        (1.0 - (core::f32::consts::TAU * (n + 0.5) / breite).cos()) / breite * self.anschlag
    }

    /// Alle Moden einen Frame weiter; gibt die Saite am Abgriff und den halben Unterschied der Seiten.
    #[inline]
    fn schwinge(&mut self, s: &mut Saite, kraft: f32) -> (f32, f32) {
        let vierer = usize::from(self.vierer);
        let c2 = self.c2 * self.g;
        let stoss = V4::gleich(kraft);
        let null = V4::gleich(0.0);
        let mut lambda = null;
        // Zuerst der Schritt ohne Zusatzspannung; aus zwei Summen folgt, wie weit sie ihn zurückhält.
        let moden =
            s.q.as_chunks::<4>()
                .0
                .iter()
                .zip(s.p.as_chunks_mut::<4>().0);
        let werte = s.ak.as_chunks::<4>().0.iter().zip(s.b.as_chunks::<4>().0);
        if c2 > 0.0 {
            let (mut e1, mut e2) = (null, null);
            let mehr =
                s.e.as_chunks::<4>()
                    .0
                    .iter()
                    .zip(QUADRATE.0.as_chunks::<4>().0);
            let mehr = mehr.zip(s.aq.as_chunks::<4>().0);
            for (((q, p), (ak, b)), ((e, kq), aq)) in moden.zip(werte).zip(mehr).take(vierer) {
                let (q, alt) = (V4::von(q), V4::von(p));
                let y = V4::von(b) * alt - V4::von(ak) * q + stoss * V4::von(e);
                let c = V4::von(kq) * q;
                e1 = e1 + c * (q + q - alt + y);
                e2 = e2 + V4::von(aq) * q * c;
                *p = y.feld();
            }
            lambda = V4::gleich(c2 * summe(e1) / (1.0 + c2 * summe(e2)));
        } else {
            for (((q, p), (ak, b)), e) in moden.zip(werte).zip(s.e.as_chunks::<4>().0).take(vierer)
            {
                let y = V4::von(b) * V4::von(p) - V4::von(ak) * V4::von(q) + stoss * V4::von(e);
                *p = y.feld();
            }
        }
        let (mut aus, mut seite) = (null, null);
        let moden =
            s.q.as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(s.p.as_chunks_mut::<4>().0);
        let mitte =
            s.w.as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(s.dw.as_chunks::<4>().0);
        let breit =
            s.u.as_chunks_mut::<4>()
                .0
                .iter_mut()
                .zip(s.du.as_chunks::<4>().0);
        let griffe = mitte.zip(breit).zip(s.aq.as_chunks::<4>().0);
        for ((q, p), (((w, dw), (u, du)), aq)) in moden.zip(griffe).take(vierer) {
            let alt = V4::von(q);
            let schritt = V4::von(p) - lambda * V4::von(aq) * alt;
            let neu = alt + schritt;
            let (gewicht, weite) = (V4::von(w), V4::von(u));
            aus = aus + gewicht * neu;
            seite = seite + weite * neu;
            *p = schritt.feld();
            *q = neu.feld();
            *w = (gewicht + V4::von(dw)).feld();
            *u = (weite + V4::von(du)).feld();
        }
        (summe(aus), summe(seite))
    }

    /// Drive bei doppelter Rate: Der Zwischenwert ist die Kurve dritten Grades durch vier Werte der Saite, die Kennlinie
    /// `v/√(1 + v²)` steht als Mittel über jeden halben Schritt (ihre Stammfunktion ist die Wurzel, der Quotient kürzt sich
    /// ohne Division durch null), zurück geht es durch das Halbband. Danach die Gleichspannungssperre.
    #[inline]
    fn verzerre(&mut self, x: f32, sauber: f32) -> f32 {
        let [c, b, a] = self.vorher;
        self.vorher = [x, c, b];
        let mitte = 0.0625 * (9.0 * (b + c) - (a + x));
        let [vor, hinter, grund, breit] = self.pegel;
        let [a1, a2, a3, a4] = self.pegel_schritt;
        self.pegel = [vor + a1, hinter + a2, grund + a3, breit + a4];
        let [mut v, mut w] = self.kennlinie;
        let mut halb = [0.0f32; 2];
        for (y, x) in halb.iter_mut().zip([mitte, c]) {
            let (v1, w1) = (v, w);
            v = vor * x;
            w = (1.0 + v * v).sqrt();
            *y = (v1 + v) / (w1 + w);
        }
        self.kennlinie = [v, w];
        let [mut hinten, mut vorn] = halb;
        for i in [0, 2, 4] {
            vorn = allpass(&mut self.halbband[i], HALBBAND[i], vorn);
        }
        for i in [1, 3] {
            hinten = allpass(&mut self.halbband[i], HALBBAND[i], hinten);
        }
        let y = 0.5 * hinter * (hinten + vorn) + sauber;
        let [x1, y1] = self.sperre;
        let z = y - x1 + (1.0 - core::f32::consts::TAU * SPERRE_HZ / self.fs) * y1;
        self.sperre = [y, if z.abs() < KLEIN { 0.0 } else { z }];
        z
    }

    /// Der Steuertakt: Regler, Gleiten, Feder, Dämpfung, Moden und Gewichte.
    fn steuere(&mut self, s: &mut Saite) {
        let frisch = self.anriss == 0;
        let fs = self.fs;
        let schritt = STEUERTAKT as f32;
        let takt_faktor =
            |tau: f64| (toward_faktor(f64::from(fs), tau / f64::from(STEUERTAKT))) as f32;
        let c_glatt = takt_faktor(GLATT_S);
        for (g, z) in self.glatt.iter_mut().zip(self.ziel) {
            *g += (z - *g) * c_glatt;
        }
        if !frisch {
            self.ab -= self.ab * takt_faktor(GLEITEN_S);
            if self.ab.abs() < 1e-5 {
                self.ab = 0.0;
            }
            self.feder_u += self.feder_je_takt * schritt / self.takt;
        }
        let hz = self.grundton();
        let theta = core::f32::consts::TAU * hz / fs;
        let theta2 = theta * theta;
        let (kq, kb) = &QUADRATE;

        if frisch {
            self.forme_anriss(s, theta2);
        }
        let bis = usize::from(self.vierer) * 4;

        // Halten: Fällt der Grundton auf seinen Boden, hört die Dämpfung auf. Zugeführt wird nie etwas.
        let omega1 = theta.max(1e-6);
        let stand2 = s.q[0] * s.q[0] + (s.p[0] / omega1).powi(2);
        self.stand = stand2.sqrt();
        let boden = (self.halten * self.start).powi(2);
        let d = if !self.gate || boden <= 0.0 || frisch {
            1.0
        } else {
            ((stand2 - boden) / (0.5 * boden)).clamp(0.0, 1.0)
        };
        let sigma0 = if self.gate {
            self.sigma
        } else {
            self.sigma.max(6.908 / LOSLASSEN_S)
        };
        let ds = d * sigma0 / fs;
        // Gespannt trägt derselbe Schwung weniger Ausschlag.
        let straff = (-self.zug / 6.0).exp2();
        let mut energie = 0.0f32;
        let mut dehnung = 0.0f32;
        #[allow(
            clippy::needless_range_loop,
            reason = "eine Schleife über sechs Fächer derselben Mode"
        )]
        for i in 0..N {
            let x = theta2 * kb[i];
            let k = zwei_minus_zwei_cos(x);
            let sk = ds * (1.0 + HOEHENVERLUST * kq[i]);
            let a = 1.0 / (1.0 + sk);
            s.ak[i] = a * k;
            s.aq[i] = a * kq[i];
            s.b[i] = a * (1.0 - sk);
            if s.q[i].abs() < KLEIN {
                s.q[i] = 0.0;
            }
            if s.p[i].abs() < KLEIN {
                s.p[i] = 0.0;
            }
            energie += s.q[i] * s.q[i] + s.p[i] * s.p[i] / x.max(1e-9);
            // Das Mittel über den vorigen und den nächsten Wert zählt jede Mode mit cos Ω.
            dehnung += kq[i]
                * (1.0 - 0.5 * k)
                * (s.q[i] * s.q[i] + straff * s.p[i] * s.p[i] / x.max(1e-9));
        }
        let beta = self.spannung / self.dehnung;
        self.c2 = 0.5 * theta2 * beta;
        self.zug = 6.0 * (1.0 + beta * self.g * 0.5 * dehnung).log2();
        if !frisch && energie < STILL {
            self.lebt = false;
        }

        // Gewichte am Abgriff: die Saite an der Stelle x, je Mode mit dem Betrag des Filters.
        let z = self.auslenkung();
        self.filter_hz = (self.glatt[0] + FEDER_OKT * z + HART_OKT * (self.anschlag - 1.0))
            .exp2()
            .clamp(30.0, 0.45 * fs);
        let r2 = (hz * (self.zug / 12.0).exp2() / self.filter_hz).powi(2);
        let x = ABGRIFF + FEDER_ABGRIFF * z;
        let doppelt = 2.0 * (core::f32::consts::PI * x).cos();
        let (mut vor, mut sinus) = (0.0f32, (core::f32::consts::PI * x).sin());
        // Zwei Abgriffe bei x ± δ: Ihr halber Unterschied ist cos(kπx)·sin(kπδ).
        let auf = if self.gebunden {
            1.0
        } else {
            1.0 - (-(self.anriss as f32) / (BREIT_NACH_S * fs)).exp()
        };
        let delta = core::f32::consts::PI * SPREIZUNG * self.glatt[4] * auf;
        let (weit, mut cos_vor, mut cosinus) = (2.0 * delta.cos(), 1.0f32, 0.5 * doppelt);
        let (mut sin_vor, mut sin_delta) = (0.0f32, delta.sin());
        #[allow(
            clippy::needless_range_loop,
            reason = "eine Schleife über drei Fächer derselben Mode"
        )]
        for i in 0..N {
            let r = r2 * kq[i];
            let betrag = 1.0 / ((1.0 - r) * (1.0 - r) + r * self.glatt[3]);
            let ziel = if i >= bis {
                0.0
            } else if i == 0 {
                // Der Grundton steht: Kein Filter und kein Abgriff nimmt oder gibt ihm etwas.
                GRUND_VORN
            } else {
                OBERTON * sinus * betrag
            };
            let breit = if i >= bis || i < BREIT_AB {
                0.0
            } else {
                OBERTON * cosinus * sin_delta * betrag
            };
            if frisch && !self.gebunden {
                (s.w[i], s.u[i]) = (ziel, breit);
                (s.dw[i], s.du[i]) = (0.0, 0.0);
            } else {
                s.dw[i] = (ziel - s.w[i]) / schritt;
                s.du[i] = (breit - s.u[i]) / schritt;
            }
            (vor, sinus) = (sinus, doppelt * sinus - vor);
            (cos_vor, cosinus) = (cosinus, doppelt * cosinus - cos_vor);
            (sin_vor, sin_delta) = (sin_delta, weit * sin_delta - sin_vor);
        }

        let g = EINGANG * self.glatt[1];
        let lage = (LAGE * (36.0 - self.note - self.ab) / 12.0).exp2();
        let aus = AUSGANG * lage;
        let ziel = [
            g,
            aus * self.anschlag.powf(HART_PEGEL) * (1.0 + 0.7 * g * g).sqrt() / g,
            GRUND * aus,
            aus * self.anschlag.powf(HART_PEGEL),
        ];
        if frisch && !self.gebunden {
            (self.pegel, self.pegel_schritt) = (ziel, [0.0; 4]);
        } else {
            self.pegel_schritt = [0, 1, 2, 3].map(|i| (ziel[i] - self.pegel[i]) / schritt);
        }
    }

    /// Form des Anrisses an der Zupfstelle, höchste Mode und die Zusatzspannung dazu.
    fn forme_anriss(&mut self, s: &mut Saite, theta2: f32) {
        let (kq, kb) = &QUADRATE;
        let pi_z = core::f32::consts::PI * self.zupf;
        let doppelt = 2.0 * pi_z.cos();
        let (mut vor, mut sinus) = (0.0f32, pi_z.sin());
        // Der Grundton jeder Zupfstelle ist gleich stark.
        let gleich = 1.0 / pi_z.sin().max(1e-3);
        let hart = WEICH_AB * (0.6 + 0.4 * self.anschlag);
        let mut form = [0.0f32; N];
        for i in 0..N {
            let k = (i + 1) as f32;
            form[i] = gleich * sinus / (k * (1.0 + kq[i] / (hart * hart)));
            (vor, sinus) = (sinus, doppelt * sinus - vor);
        }
        // Moden, die auch gespannt unter der Grenze bleiben.
        let hinauf = (-self.ab / 6.0).exp2().max(1.0);
        let grenze = (MODEN_BIS * core::f32::consts::PI).powi(2)
            / (theta2 * hinauf * (0.5 + (0.25 + self.spannung * self.anschlag.powi(2)).sqrt()));
        let mut bis = 0;
        while bis < N && kb[bis] < grenze {
            bis += 1;
        }
        self.vierer = (bis.div_ceil(4)).clamp(1, N / 4) as u8;
        // Angerissen wird nur, was unter der Grenze liegt, mindestens der Grundton. Der Rest des letzten Vierers läge sonst
        // über der halben Abtastrate: Dort schaukelt sich die Rechnung auf, und sehr hohe Noten knallten oder verstummten.
        let erregt = bis.max(1);
        let dehnung: f32 = (0..erregt)
            .map(|i| kq[i] * (1.0 - 0.5 * zwei_minus_zwei_cos(theta2 * kb[i])) * form[i] * form[i])
            .sum();
        self.dehnung = (0.5 * dehnung).max(1e-6);
        self.start = form[0] * self.anschlag;
        #[allow(
            clippy::needless_range_loop,
            reason = "eine Schleife über vier Fächer derselben Mode"
        )]
        for i in 0..N {
            let omega = (theta2 * kb[i]).sqrt();
            let a = if i < erregt { form[i] } else { 0.0 };
            s.e[i] = a * omega;
            if a == 0.0 {
                (s.q[i], s.p[i]) = (0.0, 0.0);
            } else if self.gebunden {
                // Jede Mode zurück auf den Ausschlag eines frischen Anrisses, in ihrer Richtung: nie weniger, nie mehr.
                let ziel = a * self.anschlag;
                let jetzt = s.p[i] / omega;
                let neu = (ziel * ziel - s.q[i] * s.q[i]).max(jetzt * jetzt).sqrt();
                s.p[i] = (neu * omega).copysign(if s.p[i] == 0.0 { a } else { s.p[i] });
            } else {
                s.q[i] = 0.0;
                s.p[i] = 0.0;
            }
        }
    }
}

/// `2 − 2cos Ω` als Reihe in `x = Ω²`, auf 1e-7 genau bis `Ω = π/2`.
#[inline(always)]
fn zwei_minus_zwei_cos(x: f32) -> f32 {
    x * (1.0 - x / 12.0 * (1.0 - x / 30.0 * (1.0 - x / 56.0 * (1.0 - x / 90.0))))
}

#[inline(always)]
fn summe(x: V4) -> f32 {
    let f = x.feld();
    f[0] + f[1] + f[2] + f[3]
}
