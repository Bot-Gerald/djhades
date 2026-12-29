//! Die Fahrtenbank: stetige Reglerfahrten auf Gerätestimmen.
//!
//! Echtzeit-Zone. Eine feste Bank aus [`FAHRTEN_MAX`] Plätzen, `Copy`,
//! rund 1,4 KiB je Sequenzer; keine Allokation, kein Lock, kein I/O, keine
//! Panic (jeder Zugriff über `get`/`get_mut` oder über eine Bitmaske, deren
//! Bits unter [`FAHRTEN_MAX`] liegen).
//!
//! Der Plan liefert je Stützpunktpaar einer Musterbahn eine Strecke (`CallbackData::Fahrt`):
//! Anfangs- und Endwert, Kurve, Dauer in Frames und den Ausschnitt `t0..t1` der Strecke, den
//! dieses Ereignis fährt. Die Bank rechnet daraus den Reglerwert im Kontrolltakt von 64 Frames,
//! gezählt ab dem Frame des Ereignisses — damit hängt kein Wert von der Blockgrösse des
//! Callbacks ab.

use crate::projekt::planung::{FAHRT_EXPONENTIELL, FAHRT_GEHALTEN};

/// Plätze der Bank: so viele eingeschaltete Gerätebahnen erlaubt die Validierung je
/// Muster.
pub const FAHRTEN_MAX: usize = 32;

pub const KONTROLLTAKT: u32 = 64;

/// Krümmung der exponentiellen Kurve, wie `projekt::automation::EXP_KRUEMMUNG`.
const EXP_KRUEMMUNG: f32 = 4.0;
/// `e^4 − 1`, der Nenner der normierten Exponentialrampe (53,598150033144236).
const EXP_NENNER: f32 = 53.598_15;

/// Eine laufende oder stehende Strecke auf einem Regler einer Spur.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Strecke {
    spur: u8,
    index: u8,
    kurve: u8,
    log: bool,
    stufen: bool,
    /// Anfang und Ende in Rechenlage (bei `log` in Oktaven, also `log2`).
    a: f32,
    b: f32,
    /// Der Endwert, wie er im Dokument steht: Er gilt exakt bei `t ≥ 1`.
    bis: f32,
    t0: f32,
    t1: f32,
    frames: u32,
    lauf: u32,
    /// Der Wert, den die Bank dem Regler gerade gibt.
    wert: f32,
    /// Die Übergabe von der Hand. Gilt nur, solange das Bit des Platzes in
    /// `einblendend` steht.
    blende_lauf: u32,
    blende_dauer: u32,
    muster: u16,
}

const LEER: Strecke = Strecke {
    spur: 0,
    index: 0,
    kurve: 0,
    log: false,
    stufen: false,
    a: 0.0,
    b: 0.0,
    bis: 0.0,
    t0: 0.0,
    t1: 0.0,
    frames: 0,
    lauf: 0,
    wert: 0.0,
    blende_lauf: 0,
    blende_dauer: 0,
    muster: 0,
};

impl Strecke {
    /// Der Wert beim Anteil `t` der ganzen Strecke.
    #[inline]
    fn wert_bei(&self, t: f32) -> f32 {
        let w = if t >= 1.0 {
            self.bis
        } else {
            let t = t.max(0.0);
            let form = match self.kurve {
                FAHRT_GEHALTEN => 0.0,
                FAHRT_EXPONENTIELL => (EXP_KRUEMMUNG * t).exp_m1() / EXP_NENNER,
                _ => t,
            };
            let w = self.a + (self.b - self.a) * form;
            if self.log { w.exp2() } else { w }
        };
        if self.stufen { w.round() } else { w }
    }

    /// Der Anteil der ganzen Strecke nach `lauf` Frames dieses Ausschnitts.
    #[inline]
    fn anteil(&self) -> f32 {
        if self.frames == 0 || self.lauf >= self.frames {
            return self.t1;
        }
        // In f64: `lauf / frames` bleibt auch bei Strecken über Minuten exakt genug.
        let r = f64::from(self.lauf) / f64::from(self.frames);
        (f64::from(self.t0) + f64::from(self.t1 - self.t0) * r) as f32
    }

    /// Der Wert während der Übergabe von der Hand `hand`; am Ende, bei Stufen und ohne
    /// endliche Hand der Wert der Fahrt.
    #[inline]
    fn gemischt(&self, hand: f32) -> f32 {
        if self.stufen || !hand.is_finite() || self.blende_lauf >= self.blende_dauer {
            return self.wert;
        }
        // Im Frame des Loslassens exakt die Hand: kein Bit Unterschied zu dem, was die Instanz schon hat.
        if self.blende_lauf == 0 {
            return hand;
        }
        let u = self.blende_lauf as f32 / self.blende_dauer as f32;
        if self.log {
            let h = hand.max(f32::MIN_POSITIVE).log2();
            let f = self.wert.max(f32::MIN_POSITIVE).log2();
            (h + (f - h) * u).exp2()
        } else {
            hand + (self.wert - hand) * u
        }
    }
}

/// Die Bank eines Sequenzers. Belegung und Lauf als Bitmasken: Ohne Fahrt
/// kostet ein Frame genau einen Vergleich ([`Self::laeuft`]).
#[derive(Debug, Clone, Copy)]
pub struct Fahrten {
    plaetze: [Strecke; FAHRTEN_MAX],
    /// Bit i: Platz i trägt eine Strecke (laufend oder stehend).
    belegt: u32,
    /// Bit i: Platz i fährt noch (stehende Strecken halten nur ihren Endwert).
    laufend: u32,
    /// Bit i: Platz i blendet von der Hand ein.
    einblendend: u32,
    verworfen: u32,
    /// Zwischen zwei Kontrolltakten ändert sich kein Wert: So viele Frames sind vergangen, die noch in keinem `lauf`
    /// stehen, und beim wievielten die nächste Strecke an der Reihe ist.
    offen: u32,
    faellig: u32,
}

impl Default for Fahrten {
    fn default() -> Self {
        Self::neu()
    }
}

/// Das Bit einer Spur in der Rückgabemaske; Spuren ab 64 gibt es nicht.
#[inline]
fn spurbit(spur: u8) -> u64 {
    1u64.checked_shl(u32::from(spur)).unwrap_or(0)
}

impl Fahrten {
    pub const fn neu() -> Self {
        Self {
            plaetze: [LEER; FAHRTEN_MAX],
            belegt: 0,
            laufend: 0,
            einblendend: 0,
            verworfen: 0,
            offen: 0,
            faellig: 0,
        }
    }

    /// Trägt die offenen Frames nach; der nächste Schritt sieht wieder nach jeder Strecke. Vor jeder Änderung der Bank.
    #[inline]
    fn trage_nach(&mut self) {
        let n = core::mem::take(&mut self.offen);
        self.faellig = 0;
        let mut m = self.laufend;
        while n > 0 && m != 0 {
            let i = m.trailing_zeros() as usize;
            m &= m - 1;
            if let Some(s) = self.plaetze.get_mut(i) {
                s.lauf = s.lauf.saturating_add(n);
            }
        }
    }

    /// Ob eine Strecke noch fährt oder von der Hand einblendet. Ohne Fahrt der
    /// einzige Vergleich je Frame.
    #[inline]
    pub fn laeuft(&self) -> bool {
        (self.laufend | self.einblendend) != 0
    }

    /// Ob die Bank nichts trägt, auch keinen stehenden Endwert.
    #[inline]
    pub fn leer(&self) -> bool {
        self.belegt == 0
    }

    /// Zahl der an einer vollen Bank abgewiesenen Fahrten.
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn verworfen(&self) -> u32 {
        self.verworfen
    }

    /// Der Platz einer Spur und eines Reglers, falls belegt.
    #[inline]
    fn platz_von(&self, spur: u8, index: u8) -> Option<usize> {
        let mut m = self.belegt;
        while m != 0 {
            let i = m.trailing_zeros() as usize;
            m &= m - 1;
            if let Some(p) = self.plaetze.get(i)
                && p.spur == spur
                && p.index == index
            {
                return Some(i);
            }
        }
        None
    }

    /// Startet eine Strecke ohne Musterplatz (Tests und Labor): [`Self::starte_von`] mit 0.
    #[cfg_attr(not(test), allow(dead_code))]
    #[allow(clippy::too_many_arguments)]
    pub fn starte(
        &mut self,
        spur: u8,
        index: u8,
        log: bool,
        stufen: bool,
        kurve: u8,
        frames: u32,
        von: f32,
        bis: f32,
        t0: f32,
        t1: f32,
    ) -> u64 {
        self.starte_von(spur, index, log, stufen, kurve, frames, von, bis, t0, t1, 0)
    }

    /// Startet eine Strecke; dasselbe Ziel auf derselben Spur ersetzt seinen Platz.
    /// `muster`: der Musterplatz des Fensters.
    #[allow(clippy::too_many_arguments)]
    pub fn starte_von(
        &mut self,
        spur: u8,
        index: u8,
        log: bool,
        stufen: bool,
        kurve: u8,
        frames: u32,
        von: f32,
        bis: f32,
        t0: f32,
        t1: f32,
        muster: u16,
    ) -> u64 {
        if !(von.is_finite() && bis.is_finite() && t0.is_finite() && t1.is_finite()) {
            return 0;
        }
        self.trage_nach();
        let i = match self.platz_von(spur, index) {
            Some(i) => i,
            None => {
                let frei = !self.belegt;
                if frei == 0 {
                    self.verworfen = self.verworfen.saturating_add(1);
                    return 0;
                }
                let i = frei.trailing_zeros() as usize;
                // Ein neuer Platz erbt keine Übergabe eines früheren Reglers.
                self.einblendend &= !(1 << i);
                i
            }
        };
        // Oktaven nur bei positiven Werten; die Tafel hält jeden log-Regler über 0.
        let (a, b) = if log {
            (
                von.max(f32::MIN_POSITIVE).log2(),
                bis.max(f32::MIN_POSITIVE).log2(),
            )
        } else {
            (von, bis)
        };
        let mut s = Strecke {
            spur,
            index,
            kurve,
            log,
            stufen,
            a,
            b,
            bis,
            t0: t0.clamp(0.0, 1.0),
            t1: t1.clamp(0.0, 1.0),
            frames,
            lauf: 0,
            wert: 0.0,
            blende_lauf: 0,
            blende_dauer: 0,
            muster,
        };
        s.wert = s.wert_bei(s.anteil());
        let Some(platz) = self.plaetze.get_mut(i) else {
            return 0;
        };
        // Die nächste Strecke desselben Reglers setzt eine laufende Übergabe fort: Sie gehört dem Regler, nicht der
        // Strecke.
        s.blende_lauf = platz.blende_lauf;
        s.blende_dauer = platz.blende_dauer;
        *platz = s;
        self.belegt |= 1 << i;
        if frames > 0 {
            self.laufend |= 1 << i;
        } else {
            self.laufend &= !(1 << i);
        }
        spurbit(spur)
    }

    /// Gibt ein Ziel frei: Der Regler der Spur gilt wieder.
    pub fn gib_frei(&mut self, spur: u8, index: u8) -> u64 {
        self.trage_nach();
        let Some(i) = self.platz_von(spur, index) else {
            return 0;
        };
        self.belegt &= !(1 << i);
        self.laufend &= !(1 << i);
        self.einblendend &= !(1 << i);
        spurbit(spur)
    }

    /// Räumt die Bank (Transportreset bei Stopp, Sprung und Schleifenpunkt).
    pub fn reset(&mut self) -> u64 {
        let mut maske = 0;
        let mut m = self.belegt;
        while m != 0 {
            let i = m.trailing_zeros() as usize;
            m &= m - 1;
            if let Some(p) = self.plaetze.get(i) {
                maske |= spurbit(p.spur);
            }
        }
        self.belegt = 0;
        self.laufend = 0;
        self.einblendend = 0;
        self.offen = 0;
        self.faellig = 0;
        maske
    }

    /// Ein Frame. Zählt jede laufende Strecke weiter und rechnet ihren Wert
    /// im Kontrolltakt neu; am Ende steht exakt der Endwert. Gibt die Maske
    /// der Spuren zurück, deren Wert sich in diesem Frame geändert hat.
    #[inline]
    pub fn schritt(&mut self) -> u64 {
        self.offen += 1;
        if self.offen < self.faellig {
            return 0;
        }
        let vergangen = core::mem::take(&mut self.offen);
        let mut faellig = KONTROLLTAKT;
        let mut maske = 0;
        let mut m = self.laufend;
        while m != 0 {
            let i = m.trailing_zeros() as usize;
            m &= m - 1;
            let Some(s) = self.plaetze.get_mut(i) else {
                continue;
            };
            s.lauf = s.lauf.saturating_add(vergangen);
            let ende = s.lauf >= s.frames;
            faellig = faellig
                .min(KONTROLLTAKT - s.lauf % KONTROLLTAKT)
                .min(s.frames.saturating_sub(s.lauf).max(1));
            if ende || s.lauf.is_multiple_of(KONTROLLTAKT) {
                let neu = s.wert_bei(s.anteil());
                if neu != s.wert {
                    s.wert = neu;
                    maske |= spurbit(s.spur);
                }
            }
            if ende {
                self.laufend &= !(1 << i);
            }
        }
        // Die Übergaben von der Hand im selben Kontrolltakt; ohne Hand läuft diese Schleife nie. Ihr Stand wird auch
        // zwischen den Takten gelesen: Solange eine läuft, zählt jeder Frame.
        self.faellig = if self.einblendend == 0 { faellig } else { 1 };
        let mut e = self.einblendend;
        while e != 0 {
            let i = e.trailing_zeros() as usize;
            e &= e - 1;
            let Some(s) = self.plaetze.get_mut(i) else {
                continue;
            };
            s.blende_lauf = s.blende_lauf.saturating_add(1);
            let ende = s.blende_lauf >= s.blende_dauer;
            if ende || s.blende_lauf.is_multiple_of(KONTROLLTAKT) {
                maske |= spurbit(s.spur);
            }
            if ende {
                self.einblendend &= !(1 << i);
            }
        }
        maske
    }

    /// Legt die Werte der Strecken einer Spur über ihre Reglerzeile.
    /// Höchstens [`FAHRTEN_MAX`] Vergleiche; ohne Strecke sofort zurück.
    #[cfg_attr(not(test), allow(dead_code))]
    #[inline]
    pub fn ueberlagere(&self, spur: u8, zeile: &mut [f32]) {
        self.ueberlagere_ausser(spur, zeile, 0);
    }

    /// Wie [`Self::ueberlagere`], ausser an den Reglern, deren Bit in `gehalten` steht: Dort greift die Hand, und die
    /// Fahrt ruht, bis sie loslässt. Ein Regler, den die Hand eben losgelassen hat, bekommt die Übergabe aus Zeile
    /// und Fahrt. Zurück kommen die Regler, die gerade eine Fahrt führt (Bit je Regler).
    #[inline]
    pub fn ueberlagere_ausser(&self, spur: u8, zeile: &mut [f32], gehalten: u64) -> u64 {
        let mut gefuehrt = 0u64;
        let mut m = self.belegt;
        while m != 0 {
            let i = m.trailing_zeros() as usize;
            m &= m - 1;
            if let Some(p) = self.plaetze.get(i)
                && p.spur == spur
                && (gehalten >> u32::from(p.index).min(63)) & 1 == 0
                && let Some(platz) = zeile.get_mut(usize::from(p.index))
            {
                *platz = if self.einblendend & (1 << i) != 0 {
                    p.gemischt(*platz)
                } else {
                    p.wert
                };
                gefuehrt |= 1u64.checked_shl(u32::from(p.index)).unwrap_or(0);
            }
        }
        gefuehrt
    }

    /// Der Musterplatz der Strecke, die einen Regler gerade führt; `None`, wenn keine ihn führt. Höchstens 32
    /// Vergleiche.
    pub fn muster_von(&self, spur: u8, index: u8) -> Option<u16> {
        self.platz_von(spur, index)
            .and_then(|i| self.plaetze.get(i))
            .map(|p| p.muster)
    }

    /// Der Wert, den die Bank einem Regler gerade gibt (Tests und Labor).
    #[cfg_attr(not(test), allow(dead_code))]
    pub fn wert(&self, spur: u8, index: u8) -> Option<f32> {
        self.platz_von(spur, index)
            .and_then(|i| self.plaetze.get(i))
            .map(|p| p.wert)
    }

    /// Der Wert, den die Überlagerung einem Regler gibt, dessen Zeile `hand` trägt: der Wert der Fahrt, während einer
    /// Übergabe die Mischung. Die Stelle, an der die Hand eine Fahrt übernimmt. `None` ohne Fahrt.
    pub fn wert_ueber(&self, spur: u8, index: u8, hand: f32) -> Option<f32> {
        let i = self.platz_von(spur, index)?;
        let p = self.plaetze.get(i)?;
        Some(if self.einblendend & (1 << i) != 0 {
            p.gemischt(hand)
        } else {
            p.wert
        })
    }

    /// Die Hand lässt einen Regler los, den eine Fahrt führt: Die Fahrt blendet über `dauer` Frames von der Zeile
    /// ein, statt zu springen. Maske der Spur, falls eine Fahrt den Regler führt; ein Regler mit Stufen gilt sofort.
    pub fn blende_ein(&mut self, spur: u8, index: u8, dauer: u32) -> u64 {
        self.trage_nach();
        let Some(i) = self.platz_von(spur, index) else {
            return 0;
        };
        let Some(p) = self.plaetze.get_mut(i) else {
            return 0;
        };
        if !p.stufen {
            p.blende_lauf = 0;
            p.blende_dauer = dauer.max(1);
            self.einblendend |= 1 << i;
        }
        spurbit(spur)
    }

    /// Die Hand greift wieder: eine laufende Übergabe dieses Reglers endet (die Hand führt).
    pub fn beende_blende(&mut self, spur: u8, index: u8) {
        self.trage_nach();
        if let Some(i) = self.platz_von(spur, index) {
            self.einblendend &= !(1 << i);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::planung::FAHRT_LINEAR;

    /// Ein Ereignis an einem Frame: (frame, spur, index, log, kurve, frames, von, bis, t0, t1).
    type Ev = (u32, u8, u8, bool, u8, u32, f32, f32, f32, f32);

    /// Fährt die Bank über `n` Frames in Blöcken der Grösse `block` und
    /// zeichnet je Frame den Wert von (Spur 0, Regler 0) auf. Ereignisse
    /// greifen am Anfang ihres Frames, wie `wende_ereignis_an` vor dem Frame.
    fn fahre(evs: &[Ev], n: u32, block: u32) -> Vec<f32> {
        let mut bank = Fahrten::neu();
        let mut aus = Vec::with_capacity(n as usize);
        let mut frame = 0;
        while frame < n {
            let ende = (frame + block).min(n);
            for f in frame..ende {
                for &(at, spur, index, log, kurve, frames, von, bis, t0, t1) in evs {
                    if at == f {
                        bank.starte(spur, index, log, false, kurve, frames, von, bis, t0, t1);
                    }
                }
                bank.schritt();
                aus.push(bank.wert(0, 0).unwrap_or(f32::NAN));
            }
            frame = ende;
        }
        aus
    }

    fn gleich(a: &[f32], b: &[f32]) -> bool {
        a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
    }

    #[test]
    fn blockweise_128_480_1024_gleich_am_stueck() {
        let evs: Vec<Ev> = vec![
            (0, 0, 0, true, FAHRT_LINEAR, 20_000, 300.0, 6000.0, 0.0, 1.0),
            (
                20_000,
                0,
                0,
                true,
                FAHRT_EXPONENTIELL,
                7_777,
                6000.0,
                200.0,
                0.25,
                0.9,
            ),
            (30_001, 0, 0, false, FAHRT_GEHALTEN, 999, 0.3, 0.9, 0.0, 1.0),
        ];
        let am_stueck = fahre(&evs, 40_000, 40_000);
        for block in [128, 480, 1024] {
            assert!(
                gleich(&am_stueck, &fahre(&evs, 40_000, block)),
                "Block {block}"
            );
        }
    }

    /// Wer nur nachsieht, wenn eine Strecke an der Reihe ist, verpasst nichts: dieselben Werte und dieselben Meldungen
    /// im selben Frame wie eine Bank, die in jedem Frame jede Strecke zählt, auch wenn zwischendurch Strecken kommen und
    /// gehen und eine Hand loslässt. Kontrolle: Es gibt Meldungen, und die meisten Frames haben keine.
    #[test]
    fn nachsehen_im_takt_wie_in_jedem_frame() {
        let (mut bank, mut genau) = (Fahrten::neu(), Fahrten::neu());
        let mut meldungen = 0;
        for f in 0..40_000u32 {
            for b in [&mut bank, &mut genau] {
                if f % 1_237 == 5 {
                    let i = (f / 1_237 % 7) as u8;
                    let frames = 150 + f % 3_001;
                    b.starte(
                        i,
                        1,
                        i.is_multiple_of(2),
                        false,
                        i % 3,
                        frames,
                        200.0,
                        900.0,
                        0.0,
                        1.0,
                    );
                }
                if f % 5_003 == 777 {
                    b.blende_ein((f / 5_003 % 7) as u8, 1, 1_920);
                }
                if f % 7_001 == 6_000 {
                    b.gib_frei((f / 7_001 % 7) as u8, 1);
                }
            }
            genau.trage_nach();
            let (a, b) = (bank.schritt(), genau.schritt());
            assert_eq!(a, b, "Frame {f}");
            for spur in 0..7 {
                let [x, y] =
                    [&bank, &genau].map(|b| b.wert_ueber(spur, 1, 440.0).map(f32::to_bits));
                assert_eq!(x, y, "Frame {f}, Spur {spur}");
            }
            meldungen += u32::from(a != 0);
        }
        assert!((200..20_000).contains(&meldungen), "Kontrolle: {meldungen}");
    }

    #[test]
    fn wert_nur_im_kontrolltakt_und_exakt_am_ende() {
        let v = fahre(
            &[(0, 0, 0, false, FAHRT_LINEAR, 1000, 0.0, 1.0, 0.0, 1.0)],
            1100,
            1100,
        );
        // Frame 0: Start bei 0; Frames 0..63 bleiben, erst lauf = 64 rechnet neu.
        assert_eq!(v[0], 0.0);
        assert_eq!(v[62], 0.0);
        assert!((v[63] - 0.064).abs() < 1e-6, "{}", v[63]);
        assert_eq!(v[999], 1.0);
        assert_eq!(v[1099], 1.0);
    }

    #[test]
    fn logarithmisch_heisst_in_oktaven() {
        let v = fahre(
            &[(0, 0, 0, true, FAHRT_LINEAR, 6400, 300.0, 6000.0, 0.0, 1.0)],
            6400,
            6400,
        );
        // Halbe Strecke: geometrische Mitte sqrt(300 · 6000) = 1341,64 Hz.
        assert!((v[3199] - 1341.64).abs() < 0.1, "{}", v[3199]);
        assert_eq!(v[6399], 6000.0);
    }

    #[test]
    fn exponentiell_beginnt_langsam_und_trifft_beide_enden() {
        let v = fahre(
            &[(0, 0, 0, false, FAHRT_EXPONENTIELL, 6400, 0.0, 1.0, 0.0, 1.0)],
            6400,
            6400,
        );
        let halb = (2.0f32).exp_m1() / EXP_NENNER;
        assert!((v[3199] - halb).abs() < 1e-5, "{} gegen {halb}", v[3199]);
        assert!(v[3199] < 0.5);
        assert_eq!(v[0], 0.0);
        assert_eq!(v[6399], 1.0);
    }

    #[test]
    fn gehalten_springt_erst_am_ende() {
        let v = fahre(
            &[(0, 0, 0, false, FAHRT_GEHALTEN, 640, 0.2, 0.8, 0.0, 1.0)],
            700,
            700,
        );
        assert!(v[..639].iter().all(|&x| x == 0.2));
        assert_eq!(v[639], 0.8);
    }

    #[test]
    fn angeschnittene_strecke_faehrt_ihren_ausschnitt() {
        // Die zweite Hälfte einer linearen Strecke 0 → 1: von 0,5 bis 1.
        let v = fahre(
            &[(0, 0, 0, false, FAHRT_LINEAR, 640, 0.0, 1.0, 0.5, 1.0)],
            640,
            640,
        );
        assert_eq!(v[0], 0.5);
        assert_eq!(v[639], 1.0);
        // Nur bis t1 = 0,75: Endwert ist der Kurvenwert dort, nicht `bis`.
        let w = fahre(
            &[(0, 0, 0, false, FAHRT_LINEAR, 640, 0.0, 1.0, 0.0, 0.75)],
            700,
            700,
        );
        assert_eq!(w[699], 0.75);
    }

    #[test]
    fn ohne_dauer_steht_der_wert_sofort() {
        let mut bank = Fahrten::neu();
        let m = bank.starte(3, 7, true, false, FAHRT_LINEAR, 0, 440.0, 440.0, 1.0, 1.0);
        assert_eq!(m, 1 << 3);
        assert!(!bank.laeuft());
        assert!(!bank.leer());
        assert_eq!(bank.wert(3, 7), Some(440.0));
        let mut zeile = [0.0f32; 32];
        bank.ueberlagere(3, &mut zeile);
        assert_eq!(zeile[7], 440.0);
        let mut fremd = [1.0f32; 32];
        bank.ueberlagere(2, &mut fremd);
        assert!(fremd.iter().all(|&x| x == 1.0));
    }

    #[test]
    fn stufen_werden_gerundet() {
        let mut bank = Fahrten::neu();
        bank.starte(0, 0, false, true, FAHRT_LINEAR, 0, 0.0, 3.0, 0.4, 0.4);
        assert_eq!(bank.wert(0, 0), Some(1.0));
    }

    #[test]
    fn freigabe_und_reset_raeumen_und_melden_ihre_spuren() {
        let mut bank = Fahrten::neu();
        bank.starte(1, 2, false, false, FAHRT_LINEAR, 100, 0.0, 1.0, 0.0, 1.0);
        bank.starte(5, 2, false, false, FAHRT_LINEAR, 100, 0.0, 1.0, 0.0, 1.0);
        assert_eq!(bank.gib_frei(9, 2), 0);
        assert_eq!(bank.gib_frei(1, 2), 1 << 1);
        assert_eq!(bank.wert(1, 2), None);
        assert!(bank.laeuft());
        assert_eq!(bank.reset(), 1 << 5);
        assert!(bank.leer() && !bank.laeuft());
    }

    #[test]
    fn dasselbe_ziel_ersetzt_seinen_platz_und_volle_bank_verdraengt_nichts() {
        let mut bank = Fahrten::neu();
        for spur in 0..FAHRTEN_MAX as u8 {
            assert_ne!(
                bank.starte(spur, 0, false, false, FAHRT_LINEAR, 0, 1.0, 1.0, 1.0, 1.0),
                0
            );
        }
        // Ersetzen geht auch an der vollen Bank.
        assert_ne!(
            bank.starte(4, 0, false, false, FAHRT_LINEAR, 0, 2.0, 2.0, 1.0, 1.0),
            0
        );
        assert_eq!(bank.wert(4, 0), Some(2.0));
        // Ein 33. Ziel wird abgewiesen und gezählt; niemand wird verdrängt.
        assert_eq!(
            bank.starte(40, 0, false, false, FAHRT_LINEAR, 0, 9.0, 9.0, 1.0, 1.0),
            0
        );
        assert_eq!(bank.verworfen(), 1);
        assert_eq!(bank.wert(0, 0), Some(1.0));
        assert_eq!(bank.wert(40, 0), None);
    }

    #[test]
    fn uebergabe_von_der_hand_blendet_in_oktaven_ein() {
        const DAUER: u32 = 1_920;
        let mut bank = Fahrten::neu();
        bank.starte(
            2,
            5,
            true,
            false,
            FAHRT_LINEAR,
            0,
            16_000.0,
            16_000.0,
            1.0,
            1.0,
        );
        let hand = 125.0f32;
        let ueber = |b: &Fahrten| {
            let mut z = [hand; 8];
            b.ueberlagere_ausser(2, &mut z, 0);
            z[5]
        };
        assert_eq!(ueber(&bank), 16_000.0, "Kontrolle: ohne Übergabe die Fahrt");
        assert_eq!(bank.blende_ein(2, 5, DAUER), 1 << 2);
        assert!(bank.laeuft(), "eine Übergabe zählt wie eine laufende Fahrt");
        assert_eq!(ueber(&bank), hand, "beim Loslassen exakt die Hand");
        // Was eine Instanz bekommt: den Wert bei jeder Meldung (Kontrolltakt).
        let mut spur = vec![ueber(&bank)];
        let mut mitte = f32::NAN;
        for n in 1..=DAUER {
            if bank.schritt() != 0 {
                spur.push(ueber(&bank));
            }
            if n == DAUER / 2 {
                mitte = ueber(&bank);
            }
        }
        assert_eq!(
            *spur.last().expect("Spur"),
            16_000.0,
            "am Ende exakt die Fahrt"
        );
        assert!(!bank.laeuft(), "danach ruht die Bank");
        assert_eq!(
            spur.len() as u32,
            1 + DAUER / KONTROLLTAKT,
            "eine Meldung je Kontrolltakt"
        );
        assert!(
            (mitte / (hand * 16_000.0).sqrt() - 1.0).abs() < 1e-3,
            "{mitte}"
        );
        let groesster = spur
            .windows(2)
            .map(|w| (w[1].log2() - w[0].log2()).abs())
            .fold(0.0f32, f32::max);
        let abstand = (16_000.0f32 / hand).log2();
        assert!(
            groesster <= abstand * KONTROLLTAKT as f32 / DAUER as f32 + 1e-4,
            "{groesster} Oktaven in einem Takt"
        );
        // Eine neue Strecke desselben Reglers setzt die Übergabe fort; Freigabe und Reset räumen sie.
        bank.starte(
            2,
            5,
            true,
            false,
            FAHRT_LINEAR,
            0,
            16_000.0,
            16_000.0,
            1.0,
            1.0,
        );
        bank.blende_ein(2, 5, DAUER);
        for _ in 0..100 {
            bank.schritt();
        }
        bank.starte(
            2,
            5,
            true,
            false,
            FAHRT_LINEAR,
            0,
            8_000.0,
            8_000.0,
            1.0,
            1.0,
        );
        assert!(ueber(&bank) < 8_000.0, "die Übergabe läuft weiter");
        assert_eq!(bank.wert_ueber(2, 5, hand), Some(ueber(&bank)));
        bank.beende_blende(2, 5);
        assert_eq!(
            ueber(&bank),
            8_000.0,
            "die Hand greift wieder: keine Übergabe"
        );
        bank.blende_ein(2, 5, DAUER);
        bank.gib_frei(2, 5);
        bank.starte(
            2,
            5,
            true,
            false,
            FAHRT_LINEAR,
            0,
            8_000.0,
            8_000.0,
            1.0,
            1.0,
        );
        assert_eq!(ueber(&bank), 8_000.0, "nach der Freigabe keine Übergabe");
        bank.blende_ein(2, 5, DAUER);
        bank.reset();
        assert!(!bank.laeuft() && bank.leer());
    }

    #[test]
    fn nicht_endliche_zahlen_werden_nicht_angenommen() {
        let mut bank = Fahrten::neu();
        assert_eq!(
            bank.starte(
                0,
                0,
                false,
                false,
                FAHRT_LINEAR,
                10,
                f32::NAN,
                1.0,
                0.0,
                1.0
            ),
            0
        );
        assert!(bank.leer());
    }
}
