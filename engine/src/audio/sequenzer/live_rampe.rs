//! Live-Werte der Geräteregler gleiten über den Abstand der Werte.
//!
//! Echtzeit-Zone. Eine feste Bank aus [`LIVE_RAMPEN_MAX`] Plätzen, `Copy`, rund 1 KiB je Sequenzer; keine
//! Allokation, kein Lock, kein I/O, keine Panic (jeder Zugriff über `get`/`get_mut` oder Bitmasken unter
//! [`LIVE_RAMPEN_MAX`]). Ohne laufende Rampe kostet ein Frame einen Vergleich.

/// Plätze der Bank: zwei Hände an je einem Knopf und ein Gruppenregler über zwölf Rollen passen mit Reserve.
pub const LIVE_RAMPEN_MAX: usize = 32;

/// Der Kontrolltakt in Frames (wie `fahrten::KONTROLLTAKT`).
pub const KONTROLLTAKT: u32 = 64;

/// Kürzeste und längste Rampe in Sekunden: der erwartete Abstand eines Werts je Bild bei 60 Hz (mit Reserve gegen
/// ein verspätetes Bild) bis 30 Werte je Sekunde.
pub const RAMPE_MIN_S: f32 = 0.030;
pub const RAMPE_MAX_S: f32 = 0.040;

/// So lange nach dem letzten Wert bleibt ein Platz belegt, damit der nächste Wert seinen Abstand kennt. Danach ist
/// der Zug vorbei, der Platz wird frei.
pub const NACHLAUF_S: f32 = 0.100;

#[derive(Debug, Clone, Copy, PartialEq)]
struct Rampe {
    spur: u8,
    index: u8,
    log: bool,
    /// Anfang und Ziel in Rechenlage (bei `log` in Oktaven).
    a: f32,
    b: f32,
    ziel: f32,
    /// Dauer dieser Rampe und Frames seit ihrem Wert.
    dauer: u32,
    lauf: u32,
    vorig: u32,
    wert: f32,
}

const LEER: Rampe = Rampe {
    spur: 0,
    index: 0,
    log: false,
    a: 0.0,
    b: 0.0,
    ziel: 0.0,
    dauer: 0,
    lauf: 0,
    vorig: 0,
    wert: 0.0,
};

impl Rampe {
    #[inline]
    fn wert_bei(&self, lauf: u32) -> f32 {
        if self.dauer == 0 || lauf >= self.dauer {
            return self.ziel;
        }
        let t = lauf as f32 / self.dauer as f32;
        let w = self.a + (self.b - self.a) * t;
        if self.log { w.exp2() } else { w }
    }
}

/// Der Wert in Rechenlage: Oktaven für logarithmisch geführte Regler (die Tafel hält sie über 0).
#[inline]
fn rechenlage(wert: f32, log: bool) -> f32 {
    if log {
        wert.max(f32::MIN_POSITIVE).log2()
    } else {
        wert
    }
}

/// Die Bank eines Sequenzers.
#[derive(Debug, Clone, Copy)]
pub struct LiveRampen {
    plaetze: [Rampe; LIVE_RAMPEN_MAX],
    /// Bit i: Platz i gehört einem Regler (rampend oder im Nachlauf).
    belegt: u32,
    /// Bit i: Platz i rampt noch.
    laufend: u32,
    /// Grenzen in Frames, aus der Abtastrate.
    min: u32,
    max: u32,
    nachlauf: u32,
}

impl LiveRampen {
    pub fn neu(abtastrate: f32) -> Self {
        let frames = |s: f32| ((s * abtastrate.max(1.0)).round() as u32).max(1);
        Self {
            plaetze: [LEER; LIVE_RAMPEN_MAX],
            belegt: 0,
            laufend: 0,
            min: frames(RAMPE_MIN_S),
            max: frames(RAMPE_MAX_S),
            nachlauf: frames(NACHLAUF_S),
        }
    }

    /// Ob die Bank etwas zählt (eine Rampe läuft oder ein Platz wartet im Nachlauf). Ohne Live-Wert der einzige
    /// Vergleich je Frame.
    #[inline]
    pub fn laeuft(&self) -> bool {
        self.belegt != 0
    }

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

    /// Ein Live-Wert für den Regler `index` der Spur `spur`; `jetzt` ist der Wert, den ihre Zeile gerade trägt.
    /// `false` heisst: Die Bank nimmt ihn nicht (voll, nicht endlich, ohne Änderung).
    pub fn ziel(&mut self, spur: u8, index: u8, log: bool, jetzt: f32, ziel: f32) -> bool {
        if !(jetzt.is_finite() && ziel.is_finite()) {
            return false;
        }
        let (i, abstand, vorig) = match self.platz_von(spur, index) {
            Some(i) => {
                let Some(p) = self.plaetze.get(i) else {
                    return false;
                };
                // Dasselbe Ziel noch einmal (Nachzügler, Wiederholung nach `ueberlastet`): Die Rampe läuft weiter.
                if p.ziel.to_bits() == ziel.to_bits() {
                    return true;
                }
                // Zwei Werte im selben Block (oder enger als ein Kontrolltakt) sind kein Abstand: Der vorige gilt.
                let abstand = if p.lauf < KONTROLLTAKT {
                    p.vorig
                } else {
                    p.lauf
                };
                (i, Some(abstand), p.vorig)
            }
            None => {
                if jetzt.to_bits() == ziel.to_bits() {
                    return false;
                }
                let frei = !self.belegt;
                if frei == 0 {
                    return false;
                }
                (frei.trailing_zeros() as usize, None, 0)
            }
        };
        let dauer = match abstand {
            // Der grössere der beiden letzten Abstände. `max` und `min` statt `clamp`: Im Callback keine
            // Zusicherung, die bei vertauschten Grenzen hielte.
            Some(a) => {
                let a = a.max(vorig);
                a.saturating_add(a / 4).max(self.min).min(self.max)
            }
            None => self.min,
        };
        let Some(p) = self.plaetze.get_mut(i) else {
            return false;
        };
        *p = Rampe {
            spur,
            index,
            log,
            a: rechenlage(jetzt, log),
            b: rechenlage(ziel, log),
            ziel,
            dauer,
            lauf: 0,
            vorig: abstand.unwrap_or(0),
            wert: jetzt,
        };
        self.belegt |= 1 << i;
        self.laufend |= 1 << i;
        true
    }

    /// Die Regler der Spur, denen gerade ein Live-Wert gehört (Bit je Regler, auch im Nachlauf). Ohne Live-Wert ein
    /// Vergleich.
    #[inline]
    pub fn regler_der_spur(&self, spur: u8) -> u64 {
        let mut regler = 0u64;
        let mut m = self.belegt;
        while m != 0 {
            let i = m.trailing_zeros() as usize;
            m &= m - 1;
            if let Some(p) = self.plaetze.get(i)
                && p.spur == spur
            {
                regler |= 1u64.checked_shl(u32::from(p.index)).unwrap_or(0);
            }
        }
        regler
    }

    /// So lange übergibt die Hand an eine Fahrt: die längste Rampe, in Frames.
    #[inline]
    pub fn uebergabe_frames(&self) -> u32 {
        self.max
    }

    /// Ein Frame: zählt jeden Platz weiter, schreibt im Kontrolltakt neue Werte in `zeilen` (Spur → Reglerzeile) und
    /// gibt die Maske der Spuren zurück, deren Wert sich geändert hat. Ein Platz ohne Wert seit [`NACHLAUF_S`] wird frei.
    #[inline]
    pub fn schritt<const N: usize>(&mut self, zeilen: &mut [[f32; N]]) -> u64 {
        let mut maske = 0u64;
        let mut m = self.belegt;
        while m != 0 {
            let i = m.trailing_zeros() as usize;
            m &= m - 1;
            let bit = 1u32 << i;
            let Some(p) = self.plaetze.get_mut(i) else {
                continue;
            };
            p.lauf = p.lauf.saturating_add(1);
            if self.laufend & bit != 0 {
                let ende = p.lauf >= p.dauer;
                if ende || p.lauf.is_multiple_of(KONTROLLTAKT) {
                    let neu = p.wert_bei(p.lauf);
                    if neu.to_bits() != p.wert.to_bits()
                        && let Some(platz) = zeilen
                            .get_mut(usize::from(p.spur))
                            .and_then(|z| z.get_mut(usize::from(p.index)))
                    {
                        p.wert = neu;
                        *platz = neu;
                        maske |= 1u64.checked_shl(u32::from(p.spur)).unwrap_or(0);
                    }
                }
                if ende {
                    self.laufend &= !bit;
                }
            } else if p.lauf >= self.nachlauf {
                self.belegt &= !bit;
            }
        }
        maske
    }

    /// Nach einem Satz (Preset, Tat, Laden) auf `spur`: Trägt die neue Zeile an einem rampenden Regler dessen Ziel,
    /// rampt er weiter (die Zeile bekommt seinen erreichten Wert zurück, statt zu springen); trägt sie etwas anderes,
    /// gilt der Satz und die Rampe endet. Ein Regler, dessen Bit in `gehalten` steht, gehört der Hand. Mit `gehalten =
    /// 0` gilt der Satz überall.
    pub fn nach_satz<const N: usize>(&mut self, spur: u8, zeile: &mut [f32; N], gehalten: u64) {
        let mut m = self.belegt;
        while m != 0 {
            let i = m.trailing_zeros() as usize;
            m &= m - 1;
            let bit = 1u32 << i;
            let Some(p) = self.plaetze.get(i) else {
                continue;
            };
            if p.spur != spur
                || 1u64
                    .checked_shl(u32::from(p.index))
                    .is_some_and(|b| gehalten & b != 0)
            {
                continue;
            }
            let Some(platz) = zeile.get_mut(usize::from(p.index)) else {
                continue;
            };
            if self.laufend & bit != 0 && platz.to_bits() == p.ziel.to_bits() {
                *platz = p.wert;
            } else {
                self.belegt &= !bit;
                self.laufend &= !bit;
            }
        }
    }

    /// Beendet die Rampe eines Reglers (die Zeile behält, was sie trägt): Griff an einer Fahrt, Sprung.
    pub fn verwirf(&mut self, spur: u8, index: u8) {
        if let Some(i) = self.platz_von(spur, index) {
            self.belegt &= !(1 << i);
            self.laufend &= !(1 << i);
        }
    }

    /// Beendet alle Rampen einer Spur (ein Klangwechsel setzt ihre Zeile neu).
    pub fn verwirf_spur(&mut self, spur: u8) {
        let mut m = self.belegt;
        while m != 0 {
            let i = m.trailing_zeros() as usize;
            m &= m - 1;
            if self.plaetze.get(i).is_some_and(|p| p.spur == spur) {
                self.belegt &= !(1 << i);
                self.laufend &= !(1 << i);
            }
        }
    }

    pub fn ziel_von(&self, spur: u8, index: u8) -> Option<f32> {
        self.platz_von(spur, index)
            .filter(|&i| self.laufend & (1 << i) != 0)
            .and_then(|i| self.plaetze.get(i))
            .map(|p| p.ziel)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f32 = 48_000.0;

    /// Spielt Live-Werte `(frame, wert)` auf Spur 0, Regler 0 in Blöcken der Grösse `block` und zeichnet je Frame die
    /// Zeile auf. Werte greifen am Anfang ihres Frames, wie ein Ringbefehl vor dem Block.
    fn fahre(werte: &[(u32, f32)], n: u32, block: u32, log: bool, start: f32) -> Vec<f32> {
        let mut bank = LiveRampen::neu(FS);
        let mut zeilen = [[start; 4]; 2];
        let mut aus = Vec::with_capacity(n as usize);
        let mut frame = 0;
        while frame < n {
            let ende = (frame + block).min(n);
            for f in frame..ende {
                for &(at, w) in werte {
                    if at == f && !bank.ziel(0, 0, log, zeilen[0][0], w) {
                        zeilen[0][0] = w;
                    }
                }
                bank.schritt(&mut zeilen);
                aus.push(zeilen[0][0]);
            }
            frame = ende;
        }
        aus
    }

    #[test]
    fn blockweise_wie_am_stueck() {
        let werte: Vec<(u32, f32)> = (0..30)
            .map(|k| (k * 1_600, 200.0 * (1.1f32).powi(k as i32)))
            .collect();
        let am_stueck = fahre(&werte, 60_000, 60_000, true, 200.0);
        for block in [128, 480, 1024] {
            let b = fahre(&werte, 60_000, block, true, 200.0);
            assert!(
                am_stueck
                    .iter()
                    .zip(&b)
                    .all(|(x, y)| x.to_bits() == y.to_bits()),
                "Block {block}"
            );
        }
    }

    #[test]
    fn ziel_exakt_und_ohne_wert_nichts() {
        let v = fahre(&[(0, 1000.0)], 4_000, 480, true, 250.0);
        assert_eq!(v[0], 250.0, "der erste Kontrolltakt kommt nach 64 Frames");
        assert!(v[100] > 250.0 && v[100] < 1000.0);
        assert_eq!(v[1_439], 1000.0, "nach 30 ms exakt das Ziel");
        // Kontrolle: ohne Wert bleibt die Zeile Bit für Bit.
        let w = fahre(&[], 4_000, 480, true, 250.0);
        assert!(w.iter().all(|x| x.to_bits() == 250.0f32.to_bits()));
    }

    #[test]
    fn die_regler_der_spur_gehoeren_der_hand_bis_zum_nachlauf() {
        let mut bank = LiveRampen::neu(FS);
        let mut z = [[0.0f32; 48]; 3];
        assert_eq!(bank.regler_der_spur(0), 0);
        assert!(bank.ziel(0, 1, false, 0.0, 1.0));
        assert!(bank.ziel(0, 47, false, 0.0, 1.0));
        assert!(bank.ziel(2, 5, false, 0.0, 1.0));
        assert_eq!(bank.regler_der_spur(0), 1 << 1 | 1 << 47);
        assert_eq!(bank.regler_der_spur(1), 0);
        assert_eq!(bank.regler_der_spur(2), 1 << 5);
        bank.verwirf(0, 47);
        assert_eq!(bank.regler_der_spur(0), 1 << 1);
        for _ in 0..(1_440 + 4_800) {
            bank.schritt(&mut z);
        }
        assert_eq!(
            bank.regler_der_spur(0),
            0,
            "nach dem Nachlauf ist die Hand weg"
        );
    }

    #[test]
    fn dauer_folgt_dem_abstand_in_grenzen() {
        let mut bank = LiveRampen::neu(FS);
        let mut z = [[0.0f32; 4]; 1];
        assert!(bank.ziel(0, 1, false, 0.0, 1.0));
        for _ in 0..1_600 {
            bank.schritt(&mut z);
        }
        assert!(bank.ziel(0, 1, false, z[0][1], 2.0));
        assert_eq!(
            bank.plaetze[0].dauer, 1_920,
            "1600 Frames Abstand → 40 ms (5/4 · 33 ms, gekappt)"
        );
        for _ in 0..400 {
            bank.schritt(&mut z);
        }
        assert!(bank.ziel(0, 1, false, z[0][1], 3.0));
        assert_eq!(
            bank.plaetze[0].dauer, 1_920,
            "ein kurzer Abstand nach einem langen: der grössere der beiden letzten zählt"
        );
        for _ in 0..400 {
            bank.schritt(&mut z);
        }
        assert!(bank.ziel(0, 1, false, z[0][1], 4.0));
        assert_eq!(bank.plaetze[0].dauer, 1_440, "zwei kurze Abstände → 30 ms");
        // Nach dem Nachlauf ist der Platz frei.
        for _ in 0..(1_440 + 4_800) {
            bank.schritt(&mut z);
        }
        assert!(!bank.laeuft());
        assert_eq!(z[0][1], 4.0);
    }

    /// Ein zweiter Wert im selben Callback-Block (Abstand 0) ergibt keine 30-ms-Rampe, sondern übernimmt den
    /// vorigen Abstand. Kontrolle: derselbe Wert einen Block später hat seinen eigenen Abstand.
    #[test]
    fn zwei_werte_im_selben_block_ergeben_keine_kurze_rampe() {
        let mut bank = LiveRampen::neu(FS);
        let mut z = [[100.0f32; 4]; 1];
        assert!(bank.ziel(0, 0, true, 100.0, 200.0));
        for _ in 0..1_600 {
            bank.schritt(&mut z);
        }
        assert!(bank.ziel(0, 0, true, z[0][0], 300.0));
        assert!(bank.ziel(0, 0, true, z[0][0], 400.0), "im selben Block");
        assert_eq!(
            bank.plaetze[0].dauer, 1_920,
            "Abstand 0 zählt nicht: 5/4 · 1600, gekappt"
        );
        assert_eq!(bank.plaetze[0].vorig, 1_600);
        for _ in 0..480 {
            bank.schritt(&mut z);
        }
        assert!(bank.ziel(0, 0, true, z[0][0], 500.0));
        assert_eq!(
            bank.plaetze[0].vorig, 480,
            "einen Block später: eigener Abstand"
        );
        assert_eq!(
            bank.plaetze[0].dauer, 1_920,
            "der grössere der beiden letzten"
        );
    }

    /// Werte im Takt von Block 1024 (30 je Sekunde kommen im Wechsel nach 21,3 und 42,7 ms).
    #[test]
    fn block_1024_ohne_langen_stillstand() {
        let block = 1_024u32;
        let werte: Vec<(u32, f32)> = (0..30u32)
            .map(|k| {
                let n = (f64::from(k) * f64::from(FS) / 30.0).round() as u32;
                (n.div_ceil(block) * block, 200.0 * 1.08f32.powi(k as i32))
            })
            .collect();
        let v = fahre(&werte, 48_000, block, true, 200.0);
        let (mut lauf, mut laengster) = (0u32, 0u32);
        for k in 4_096..44_000 {
            if v[k].to_bits() == v[k - 1].to_bits() {
                lauf += 1;
                laengster = laengster.max(lauf);
            } else {
                lauf = 0;
            }
        }
        assert!(
            laengster <= 200,
            "{laengster} Frames still (128 bis zum Wert, 64 bis zu seinem ersten Takt)"
        );
    }

    #[test]
    fn satz_mit_ziel_rampt_weiter_satz_mit_anderem_wert_gewinnt() {
        let mut bank = LiveRampen::neu(FS);
        let mut z = [[100.0f32; 4]; 1];
        assert!(bank.ziel(0, 2, true, 100.0, 800.0));
        for _ in 0..640 {
            bank.schritt(&mut z);
        }
        let erreicht = z[0][2];
        let mut zeile = [0.0f32; 4];
        zeile[2] = 800.0;
        bank.nach_satz(0, &mut zeile, 0);
        assert_eq!(zeile[2], erreicht, "das Ziel im Satz: weiter rampen");
        // Ein gehaltener Regler: Die Zeile stellt der Aufrufer zurück, die Rampe läuft weiter.
        zeile[2] = 500.0;
        bank.nach_satz(0, &mut zeile, 1 << 2);
        assert_eq!(
            zeile[2], 500.0,
            "gehalten: nach_satz fasst die Zeile nicht an"
        );
        assert_eq!(
            bank.ziel_von(0, 2),
            Some(800.0),
            "gehalten: die Rampe bleibt"
        );
        bank.nach_satz(0, &mut zeile, 0);
        assert_eq!(zeile[2], 500.0, "ein anderer Wert: der Satz gilt");
        assert_eq!(bank.ziel_von(0, 2), None);
    }

    #[test]
    fn volle_bank_weist_ab_statt_zu_verdraengen() {
        let mut bank = LiveRampen::neu(FS);
        for spur in 0..LIVE_RAMPEN_MAX as u8 {
            assert!(bank.ziel(spur, 0, false, 0.0, 1.0));
        }
        assert!(!bank.ziel(40, 0, false, 0.0, 1.0));
        assert!(
            bank.ziel(3, 0, false, 0.5, 2.0),
            "ein belegter Regler nimmt neue Ziele"
        );
    }
}
