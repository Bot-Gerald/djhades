//! Breite aus einem Klang, der auf beiden Seiten dasselbe spielt: der Rechenkern.
//!
//! Echtzeit-Zone. Die Leitungen entstehen einmal in [`Weite::neu`] (Steuerpfad), für alle Spuren zugleich.
//!
//! ## Was gerechnet wird
//!
//! Aus der Mitte `m` der Spur entsteht eine Seite `s`, und die Spur klingt links als `m + s`, rechts als `m − s`. Links
//! plus rechts bleibt damit `2 · m`, gleich was `s` ist: In Mono fehlt nichts und kommt nichts dazu.

use super::MAX_STIMMEN;

const STUFEN: usize = 4;
/// Ihre Laufzeiten in Frames bei 48 kHz; andere Raten anteilig. Mit [`KOPPLUNG`] und [`ECKE_HZ`] so gewählt: Neun Zehntel der
/// Seite sind nach 9 ms da, eine Hat steht im Mittel auf 0,2 dB in der Mitte, eine pfeifende Säurelinie auf 1,2 dB.
const LAUFZEIT: [f32; STUFEN] = [14.0, 80.0, 95.0, 113.0];
const KOPPLUNG: [f32; STUFEN] = [0.55, 0.4, 0.45, 0.35];
/// Unter dieser Ecke bleibt der Klang in der Mitte (zwei Hochpässe erster Ordnung).
const ECKE_HZ: f32 = 450.0;
/// Die Seite bei voller Weite, im Verhältnis zur Mitte.
const VOLL: f32 = 0.7;
/// Darunter zählt ein Wert als Stille; darüber und unter [`LAUT`] als Ton. Was keins von beidem ist, kommt nicht in die
/// Leitungen: Ein einziger ungültiger Wert bliebe dort für immer stehen.
const STILL: f32 = 1.0e-9;
const LAUT: f32 = 1.0e6;
/// Darunter steht in einer Leitung nur noch, was der Prozessor langsam rechnet: −400 dB.
const WINZIG: f32 = 1.0e-20;
/// So lange klingen die Leitungen nach dem letzten Ton nach, in Sekunden: Am Ende liegt der Rest unter −200 dB.
const FAHNE_S: f32 = 0.1;

#[derive(Debug, Clone, Copy, Default)]
struct Spurstand {
    tief: [f32; 2],
    /// Der wievielte Frame es ist; läuft um.
    frame: usize,
    /// Frames, bis die Fahne durch ist.
    rest: u32,
}

/// Die Leitungen aller Spuren eines Sequenzers.
#[derive(Debug)]
pub(super) struct Weite {
    /// Je Spur ein Ring aus [`Self::ringlaenge`] Frames.
    ringe: Box<[[f32; STUFEN]]>,
    stand: [Spurstand; MAX_STIMMEN],
    laufzeit: [usize; STUFEN],
    /// Eine Zweierpotenz über der längsten Laufzeit: Der Umlauf ist eine Maske, kein Vergleich.
    ringlaenge: usize,
    /// Der Anteil, um den ein Hochpass je Frame nachzieht.
    ecke: f32,
    /// [`VOLL`], geteilt durch das, was die zwei Hochpässe ganz oben wegnehmen: Die Seite ist bei jeder Rate gleich stark.
    voll: f32,
    fahne: u32,
    /// Ein Bit je Spur, deren Leitungen nicht leer sind.
    klingt: u64,
}

impl Weite {
    /// Alle Leitungen leer. Steuerpfad: Hier wird alloziert.
    pub fn neu(abtastrate: f32) -> Self {
        let rate = abtastrate.max(1.0);
        let laufzeit = LAUFZEIT.map(|f| ((f * rate / 48_000.0).round() as usize).max(1));
        let ringlaenge = (laufzeit.into_iter().max().unwrap_or(0) + 1).next_power_of_two();
        let ecke = 1.0 - (-std::f32::consts::TAU * ECKE_HZ / rate).exp();
        Self {
            ringe: vec![[0.0; STUFEN]; ringlaenge * MAX_STIMMEN].into_boxed_slice(),
            stand: [Spurstand::default(); MAX_STIMMEN],
            laufzeit,
            ringlaenge,
            ecke,
            voll: VOLL * ((2.0 - ecke) / (2.0 - 2.0 * ecke)).powi(2),
            fahne: (FAHNE_S * rate) as u32,
            klingt: 0,
        }
    }

    /// Ob die Leitungen dieser Spur noch etwas tragen.
    #[inline]
    pub fn klingt(&self, spur: usize) -> bool {
        self.klingt & bit(spur) != 0
    }

    /// Ob unter den ersten `n` Spuren eine noch etwas trägt.
    pub fn klingt_bis(&self, n: usize) -> bool {
        let maske = u64::MAX
            .checked_shr(u64::BITS.saturating_sub(n.min(MAX_STIMMEN) as u32))
            .unwrap_or(0);
        self.klingt & maske != 0
    }

    /// Leert die Leitungen einer Spur. Ohne Inhalt ein Vergleich, sonst 4 KB Nullen (bei 48 kHz).
    #[inline]
    pub fn leere(&mut self, spur: usize) {
        if !self.klingt(spur) {
            return;
        }
        self.klingt &= !bit(spur);
        if let Some(stand) = self.stand.get_mut(spur) {
            *stand = Spurstand::default();
        }
        let ab = spur * self.ringlaenge;
        if let Some(ring) = self.ringe.get_mut(ab..ab + self.ringlaenge) {
            ring.fill([0.0; STUFEN]);
        }
    }

    /// Ein Frame: aus der Mitte der Spur ihre Seite bei voller Weite.
    #[inline]
    pub fn seite(&mut self, spur: usize, mitte: f32) -> f32 {
        let Some(stand) = self.stand.get_mut(spur) else {
            return 0.0;
        };
        let mut x = if (STILL..LAUT).contains(&mitte.abs()) {
            stand.rest = self.fahne;
            self.klingt |= bit(spur);
            mitte
        } else {
            stand.rest = stand.rest.saturating_sub(1);
            if stand.rest == 0 {
                self.leere(spur);
                return 0.0;
            }
            0.0
        };
        for tief in &mut stand.tief {
            *tief += (x - *tief) * self.ecke;
            if tief.abs() < STILL {
                *tief = 0.0;
            }
            x -= *tief;
        }
        let ab = spur * self.ringlaenge;
        let Some(ring) = self.ringe.get_mut(ab..ab + self.ringlaenge) else {
            return 0.0;
        };
        let maske = ring.len().wrapping_sub(1);
        let mut hinein = [0.0f32; STUFEN];
        for (i, neu) in hinein.iter_mut().enumerate() {
            // Ein Allpass in einer Leitung: `w = x + c·z`, `y = z − c·w`; `z` ist, was vor seiner Laufzeit hineinging.
            let vorher = stand.frame.wrapping_sub(self.laufzeit[i]) & maske;
            let alt = ring.get(vorher).map_or(0.0, |frame| frame[i]);
            *neu = x + KOPPLUNG[i] * alt;
            if neu.abs() < WINZIG {
                *neu = 0.0;
            }
            x = alt - KOPPLUNG[i] * *neu;
        }
        if let Some(platz) = ring.get_mut(stand.frame & maske) {
            *platz = hinein;
        }
        stand.frame = stand.frame.wrapping_add(1);
        x * self.voll
    }
}

#[inline]
fn bit(spur: usize) -> u64 {
    1u64.checked_shl(spur as u32).unwrap_or(0)
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    /// Rauschen mit fester Saat, −1 bis 1.
    fn rauschen(saat: &mut u32) -> f32 {
        *saat = saat.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
        *saat as f32 / u32::MAX as f32 * 2.0 - 1.0
    }

    /// Solange die Fahne ausklingt, steht in keiner Leitung etwas Subnormales.
    #[test]
    fn eine_fahne_rechnet_nie_mit_subnormalen_zahlen() {
        let mut weite = Weite::neu(SR);
        let mut saat = 7;
        for _ in 0..4_800 {
            let _ = weite.seite(3, rauschen(&mut saat));
        }
        for n in 0..weite.fahne - 1 {
            let _ = weite.seite(3, 0.0);
            assert!(
                !weite.ringe.iter().flatten().any(|x| x.is_subnormal()),
                "{n} Frames nach dem Ton"
            );
        }
    }

    /// Der Pegel der Seite zu einem stehenden Ton, eingeschwungen, im Verhältnis zur Mitte.
    fn gang(rate: f32, hz: f32) -> f32 {
        let mut weite = Weite::neu(rate);
        let schritt = f64::from(std::f32::consts::TAU * hz / rate);
        let ton = |n: usize| (schritt * n as f64).sin() as f32;
        let (warm, lang) = (rate as usize / 2, rate as usize / 2);
        for n in 0..warm {
            let _ = weite.seite(5, ton(n));
        }
        let (mut aus, mut ein) = (0.0f64, 0.0f64);
        for n in warm..warm + lang {
            aus += f64::from(weite.seite(5, ton(n)).powi(2));
            ein += f64::from(ton(n).powi(2));
        }
        (aus / ein).sqrt() as f32
    }

    /// Jede Höhe gleich laut, die Tiefen bleiben in der Mitte: Ab 3 kHz trägt die Seite auf 0,4 dB denselben Anteil, auch bei
    /// anderen Raten; bei 60 Hz ist sie mindestens 24 dB schwächer. Kontrolle: Ein Kammfilter fiele hier durch, denn er
    /// löschte jede zweite dieser Frequenzen.
    #[test]
    fn die_hoehen_tragen_gleich_und_die_tiefen_bleiben_in_der_mitte() {
        for rate in [44_100.0f32, 48_000.0, 96_000.0] {
            for hz in [3_000.0f32, 4_321.0, 7_000.0, 9_999.0, 14_000.0] {
                let g = gang(rate, hz);
                assert!(
                    (0.96..=1.01).contains(&(g / VOLL)),
                    "{rate} Hz, Ton {hz}: {g}"
                );
            }
            let tief = gang(rate, 60.0);
            assert!(tief < VOLL * 0.063, "{rate} Hz, 60 Hz: {tief}");
        }
    }

    /// Die Fahne endet, und danach ist nichts mehr da: Ein Schlag klingt höchstens [`FAHNE_S`] nach, zuletzt unter
    /// −140 dB, und der nächste klingt Bit für Bit wie der erste. Kontrolle: Kurz nach dem Schlag klingt es noch.
    #[test]
    fn nach_der_fahne_ist_die_leitung_leer_und_der_naechste_schlag_derselbe() {
        let mut weite = Weite::neu(SR);
        let schlag = |weite: &mut Weite| {
            let mut saat = 7;
            let mut aus: Vec<f32> = (0..480)
                .map(|_| weite.seite(3, rauschen(&mut saat)))
                .collect();
            aus.extend((0..weite.fahne).map(|_| weite.seite(3, 0.0)));
            aus
        };
        assert!(!weite.klingt(3));
        let erster = schlag(&mut weite);
        assert!(!weite.klingt(3) && !weite.klingt_bis(MAX_STIMMEN));
        assert!(weite.ringe.iter().all(|frame| *frame == [0.0; STUFEN]));
        let laut = erster.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        let ende = erster[erster.len() - 481..erster.len() - 1]
            .iter()
            .fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(
            laut > 0.1 && ende < laut * 1.0e-7,
            "Spitze {laut}, am Ende {ende}"
        );
        assert!(
            erster[480..960].iter().any(|x| x.abs() > 0.01),
            "Kontrolle: kurz danach klingt es"
        );
        let zweiter = schlag(&mut weite);
        assert!(
            erster
                .iter()
                .zip(&zweiter)
                .all(|(a, b)| a.to_bits() == b.to_bits()),
            "derselbe Schlag klingt zweimal gleich"
        );
    }

    /// Eine Spur hört die andere nicht, und Unsinn bleibt nicht hängen: Nach einem ungültigen Wert klingt es weiter wie ohne
    /// ihn. Kontrolle: Ein gültiger Wert an derselben Stelle ändert die Seite.
    #[test]
    fn spuren_sind_getrennt_und_ein_ungueltiger_wert_bleibt_nicht_haengen() {
        let lauf = |wert: Option<f32>| {
            let mut weite = Weite::neu(SR);
            let mut saat = 11;
            (0..4_800)
                .map(|n| {
                    let x = rauschen(&mut saat);
                    let _ = weite.seite(8, -x);
                    let _ = weite.seite(MAX_STIMMEN, x);
                    match wert {
                        Some(w) if n == 100 => weite.seite(9, w),
                        _ => weite.seite(9, if n == 100 { 0.0 } else { x }),
                    }
                })
                .collect::<Vec<f32>>()
        };
        let sauber = lauf(None);
        assert!(sauber.iter().any(|x| x.abs() > 0.1));
        for unsinn in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY, 1.0e30] {
            assert_eq!(lauf(Some(unsinn)), sauber, "{unsinn}");
        }
        assert_ne!(lauf(Some(0.5)), sauber, "Kontrolle");
    }
}
