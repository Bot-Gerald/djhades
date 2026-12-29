//! Echtzeit-Zone. Eine feste Tafel aus [`RUHEN_MAX`] Einträgen, `Copy`, rund 2,6 KiB je Sequenzer; keine
//! Allokation, kein Lock, kein I/O, keine Panik — jeder Zugriff über `get`/`get_mut` oder eine Bitmaske, deren Bits
//! unter 64 liegen.
//!
//! Lässt die Hand einen Regler los, dessen Bahn die folgende Tat im Muster ausschaltet, darf der Plan, der noch läuft,
//! diese Bahn nicht wieder einführen, bis der neue Plan ohne sie läuft — sonst kehrte der Ton zurück, den die Hand eben
//! überstimmt hat. Ein Eintrag gilt einem Regler einer Spur (oder ihrem Pegel) in einem Muster — dem Musterplatz,
//! den Fahrten und Punkte des Plans tragen (`CallbackEvent::muster`) — und einem Plan, dem Auftrag seiner Pakete.
//! Verworfen werden nur Ereignisse, die in allen dreien passen: Die Fahrt eines anderen Musters auf demselben Regler
//! läuft weiter.

use super::MAX_STIMMEN;

/// So viele Ruhen trägt ein Sequenzer zugleich; ein Gruppenregler über zwölf Rollen braucht zwölf. Ist die Tafel voll,
/// weicht der Eintrag mit der kürzesten Frist.
pub const RUHEN_MAX: usize = 64;

/// Der Index des Pegels einer Spur (kein Platz einer Reglertafel, die höchstens 48 Plätze hat).
pub const PEGEL: u8 = u8::MAX;

/// Der Platz hinter den Spuren: der Clubfilter des Sequenzers, der keiner Spur gehört.
pub const CLUBFILTER: u8 = MAX_STIMMEN as u8;
/// Die Plätze der Schnellprüfung: alle Spuren und der Clubfilter.
const PLAETZE: usize = MAX_STIMMEN + 1;

/// So lange ruht eine Bahn höchstens: die Zeit, bis die Tat geschrieben ist und der neue Plan läuft (rund 0,4 bis 0,6
/// s), mit Reserve für eine Schlange. Gleich lang wie die Frist der Hand.
pub const FRIST_S: f64 = 8.0;

/// Kein Fenster: weder bekannt noch gebunden.
const KEIN_FENSTER: u64 = u64::MAX;

/// Woher ein Ereignis des Plans stammt: Musterplatz, Plan (Auftrag der Pakete) und Lage seines Fensters.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Herkunft {
    pub muster: u16,
    pub auftrag: u64,
    pub lage: u64,
}

impl Herkunft {
    /// Ohne Plan (Tests, Labor): kein Muster, kein Auftrag, keine Lage.
    pub const KEINE: Self = Self {
        muster: 0,
        auftrag: 0,
        lage: KEIN_FENSTER,
    };

    /// Die Lage eines Fensters aus Auftritt und Umlauf (`EventIdentity::occurrence`, `loop_iteration`).
    #[inline]
    pub fn lage(occurrence: u32, loop_iteration: u32) -> u64 {
        (u64::from(occurrence) << 32) | u64::from(loop_iteration)
    }
}

/// Ein ruhender Regler (oder Pegel) einer Spur in einem Muster.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
struct Ruhe {
    spur: u8,
    index: u8,
    muster: u16,
    /// Der Plan, dessen Ereignisse verworfen werden.
    auftrag: u64,
    /// Das Ende der Frist auf der Uhr der Ruhen.
    bis: u64,
    /// Die Lage des Fensters, dem die Ruhe gilt; [`KEIN_FENSTER`], solange es noch nicht begonnen hat.
    fenster: u64,
}

const LEER: Ruhe = Ruhe {
    spur: 0,
    index: 0,
    muster: 0,
    auftrag: 0,
    bis: 0,
    fenster: KEIN_FENSTER,
};

/// Die Ruhen eines Sequenzers. Belegung als Bitmaske, dazu eine Schnellprüfung je Spur: Ohne Ruhe kostet ein Ereignis
/// des Plans einen Bitvergleich.
#[derive(Debug, Clone, Copy)]
pub struct Ruhen {
    eintraege: [Ruhe; RUHEN_MAX],
    belegt: u64,
    /// Bit `i` von `fahrt[s]`: Auf Spur `s` ruht Regler `i` in irgendeinem Muster.
    fahrt: [u64; PLAETZE],
    /// Bit `s`: Auf Spur `s` ruht eine Pegelbahn.
    pegel: u64,
    /// Bit `i` von `uebergabe[s]`: Die nächste Strecke dieses Reglers beginnt mit der Übergabe von der Zeile.
    uebergabe: [u64; PLAETZE],
    /// Die Uhr der Fristen in Frames; der Mixer stellt sie je Block weiter.
    uhr: u64,
    fenster_muster: u16,
    fenster_lage: u64,
    /// Der Auftrag der Pakete, deren Ereignisse zuletzt ankamen (0 = noch keiner).
    auftrag: u64,
}

impl Default for Ruhen {
    fn default() -> Self {
        Self::neu()
    }
}

/// Das Bit eines Reglers; ein Index ab 64 (auch [`PEGEL`]) hat keins.
#[inline]
fn reglerbit(index: u8) -> u64 {
    1u64.checked_shl(u32::from(index)).unwrap_or(0)
}

/// Das Bit einer Spur; Spuren ab 64 gibt es nicht.
#[inline]
fn spurbit(spur: u8) -> u64 {
    1u64.checked_shl(u32::from(spur)).unwrap_or(0)
}

impl Ruhen {
    pub const fn neu() -> Self {
        Self {
            eintraege: [LEER; RUHEN_MAX],
            belegt: 0,
            fahrt: [0; PLAETZE],
            pegel: 0,
            uebergabe: [0; PLAETZE],
            uhr: 0,
            fenster_muster: 0,
            fenster_lage: KEIN_FENSTER,
            auftrag: 0,
        }
    }

    /// Die Uhr der Fristen um einen Block weiter — auch in der Stille. Echtzeit: eine Addition.
    #[inline]
    pub fn vor(&mut self, frames: u32) {
        self.uhr = self.uhr.wrapping_add(u64::from(frames));
    }

    /// Ob überhaupt etwas ruht.
    #[cfg_attr(not(test), allow(dead_code))]
    #[inline]
    pub fn leer(&self) -> bool {
        self.belegt == 0
    }

    /// Ruht auf Spur `spur` der Regler `index` (oder mit [`PEGEL`] der Pegel) in irgendeinem Muster? Ein Bitvergleich.
    #[inline]
    pub fn ruht(&self, spur: u8, index: u8) -> bool {
        if index == PEGEL {
            self.pegel & spurbit(spur) != 0
        } else {
            self.fahrt
                .get(usize::from(spur))
                .is_some_and(|r| r & reglerbit(index) != 0)
        }
    }

    #[inline]
    pub fn klingendes_muster(&self) -> Option<u16> {
        (self.fenster_lage != KEIN_FENSTER && self.fenster_muster != 0)
            .then_some(self.fenster_muster)
    }

    /// Klingt gerade ein Fenster des Musters `muster`? `None`, wenn kein Musterwechsel bekannt ist.
    #[inline]
    pub fn klingt(&self, muster: u16) -> Option<bool> {
        self.klingendes_muster().map(|m| m == muster)
    }

    /// Ist der Auftrag ein anderer als zuletzt, läuft ein neuer Plan: Jede Ruhe eines anderen Plans endet. 0
    /// (kein Paket) ändert nichts. Echtzeit: ein Vergleich, beim Wechsel höchstens [`RUHEN_MAX`] Einträge.
    #[inline]
    pub fn sieh_auftrag(&mut self, auftrag: u64) {
        if auftrag == 0 || auftrag == self.auftrag {
            return;
        }
        self.auftrag = auftrag;
        let mut m = self.belegt;
        while m != 0 {
            let k = m.trailing_zeros() as usize;
            m &= m - 1;
            if self.eintraege.get(k).is_some_and(|r| r.auftrag != auftrag) {
                self.beende(k);
            }
        }
    }

    /// Ein Fenster beginnt (Musterwechsel des Plans): Musterplatz und Lage. Echtzeit: höchstens [`RUHEN_MAX`]
    /// Einträge.
    pub fn fenster(&mut self, muster: u16, lage: u64) {
        self.fenster_muster = muster;
        self.fenster_lage = lage;
        let mut m = self.belegt;
        while m != 0 {
            let k = m.trailing_zeros() as usize;
            m &= m - 1;
            let Some(r) = self.eintraege.get(k).copied() else {
                continue;
            };
            if r.muster == muster {
                if let Some(e) = self.eintraege.get_mut(k) {
                    e.fenster = lage;
                }
            } else if r.fenster != KEIN_FENSTER {
                self.beende(k);
            }
        }
    }

    /// Legt eine Ruhe an: Regler `index` (oder [`PEGEL`]) der Spur `spur` im Muster `muster`, für den Plan, dessen
    /// Ereignisse zuletzt ankamen, mit eigener Frist `frist` (Frames). `im_fenster`: Das Muster klingt, die Ruhe gilt
    /// dem laufenden Fenster; sonst dem nächsten Fenster des Musters. Dieselbe Ruhe wird erneuert; ist die Tafel voll,
    /// weicht die mit der kürzesten Frist.
    pub fn setze(&mut self, spur: u8, index: u8, muster: u16, im_fenster: bool, frist: u64) {
        let neu = Ruhe {
            spur,
            index,
            muster,
            auftrag: self.auftrag,
            bis: self.uhr.saturating_add(frist),
            fenster: if im_fenster {
                self.fenster_lage
            } else {
                KEIN_FENSTER
            },
        };
        let k = match self.finde(spur, index, muster) {
            Some(k) => k,
            None if self.belegt != u64::MAX => (!self.belegt).trailing_zeros() as usize,
            None => {
                let k = self.kuerzeste_frist();
                self.beende(k);
                k
            }
        };
        let Some(e) = self.eintraege.get_mut(k) else {
            return;
        };
        *e = neu;
        self.belegt |= 1u64 << (k & 63);
        if index == PEGEL {
            self.pegel |= spurbit(spur);
        } else if let Some(r) = self.fahrt.get_mut(usize::from(spur)) {
            *r |= reglerbit(index);
            if let Some(u) = self.uebergabe.get_mut(usize::from(spur)) {
                *u &= !reglerbit(index);
            }
        }
    }

    /// Soll ein Ereignis des Plans auf Regler `index` (oder [`PEGEL`]) der Spur `spur` verworfen werden? Ja, wenn eine
    /// Ruhe desselben Musters und Plans es deckt — auch die Freigabe an dessen Fensterende: Kommt danach dasselbe Muster
    /// wieder, ruht die Bahn weiter. Nebenbei endet, was an diesem Ereignis endet: eine abgelaufene Frist, die Ruhe
    /// eines anderen Plans, die eines Musters, dem ein anderes folgt.
    pub fn verwirft(&mut self, spur: u8, index: u8, h: Herkunft) -> bool {
        if !self.ruht(spur, index) {
            return false;
        }
        let mut verwerfen = false;
        let mut m = self.belegt;
        while m != 0 {
            let k = m.trailing_zeros() as usize;
            m &= m - 1;
            let Some(r) = self.eintraege.get(k).copied() else {
                continue;
            };
            if r.spur != spur || r.index != index {
                continue;
            }
            let fenster_zu = r.fenster != KEIN_FENSTER && h.muster != r.muster;
            let anderer_plan = h.auftrag != 0 && h.auftrag != r.auftrag;
            if self.uhr >= r.bis || anderer_plan || fenster_zu {
                self.beende(k);
                continue;
            }
            if h.muster != r.muster || h.auftrag != r.auftrag {
                continue;
            }
            verwerfen = true;
            if let Some(e) = self.eintraege.get_mut(k) {
                e.fenster = h.lage;
            }
        }
        verwerfen
    }

    /// Der Satz eines Musters hat die Zeile einer Spur an einer Musterkante neu gesetzt (Klang je Muster, im selben Frame
    /// vor der Fahrt des neuen Musters): Für die Regler, die er überschrieben hat, wartet keine Übergabe mehr. Die Fahrt
    /// des neuen Musters beginnt wie an jeder Kante. `behalten`: die Regler, die der Satz nicht anfasste (die Hand).
    #[inline]
    pub fn vergiss_uebergabe(&mut self, spur: u8, behalten: u64) {
        if let Some(u) = self.uebergabe.get_mut(usize::from(spur)) {
            *u &= behalten;
        }
    }

    /// Nimmt die Übergabe eines Reglers nach einer Ruhe: `true`, wenn die nächste Strecke dort von der Zeile
    /// einblenden soll; danach ist das Bit weg. Echtzeit: ein Bit.
    #[inline]
    pub fn nimm_uebergabe(&mut self, spur: u8, index: u8) -> bool {
        let bit = reglerbit(index);
        match self.uebergabe.get_mut(usize::from(spur)) {
            Some(u) if *u & bit != 0 => {
                *u &= !bit;
                true
            }
            _ => false,
        }
    }

    /// Stopp und Start eines Laufs: Keine Ruhe überdauert sie, keine Übergabe wartet, und kein Fenster klingt.
    /// Echtzeit: zwei Füllungen von 64 Wörtern.
    pub fn beende_alle(&mut self) {
        self.belegt = 0;
        self.fahrt.fill(0);
        self.pegel = 0;
        self.uebergabe.fill(0);
        self.fenster_lage = KEIN_FENSTER;
    }

    /// Die Spur wechselt ihre Gerätestimme: Derselbe Platz ist ein anderer Regler — ihre Ruhen und Übergaben enden,
    /// der Pegel ruht weiter. Echtzeit: höchstens [`RUHEN_MAX`] Einträge.
    pub fn beende_spur(&mut self, spur: u8) {
        if let Some(u) = self.uebergabe.get_mut(usize::from(spur)) {
            *u = 0;
        }
        if self.fahrt.get(usize::from(spur)).is_none_or(|r| *r == 0) {
            return;
        }
        let mut m = self.belegt;
        while m != 0 {
            let k = m.trailing_zeros() as usize;
            m &= m - 1;
            if self
                .eintraege
                .get(k)
                .is_some_and(|r| r.spur == spur && r.index != PEGEL)
            {
                self.belegt &= !(1u64 << k);
            }
        }
        if let Some(r) = self.fahrt.get_mut(usize::from(spur)) {
            *r = 0;
        }
    }

    /// Der Eintrag für dasselbe Ziel im selben Muster.
    fn finde(&self, spur: u8, index: u8, muster: u16) -> Option<usize> {
        let mut m = self.belegt;
        while m != 0 {
            let k = m.trailing_zeros() as usize;
            m &= m - 1;
            if self
                .eintraege
                .get(k)
                .is_some_and(|r| r.spur == spur && r.index == index && r.muster == muster)
            {
                return Some(k);
            }
        }
        None
    }

    /// Der Eintrag mit der kürzesten Frist (nur bei voller Tafel gefragt).
    fn kuerzeste_frist(&self) -> usize {
        let mut beste = 0;
        let mut bis = u64::MAX;
        for (k, r) in self.eintraege.iter().enumerate() {
            if r.bis < bis {
                bis = r.bis;
                beste = k;
            }
        }
        beste
    }

    /// Beendet Eintrag `k`: Die Schnellprüfung folgt den übrigen Einträgen; auf einem Regler beginnt die nächste
    /// Strecke mit der Übergabe von der Zeile.
    fn beende(&mut self, k: usize) {
        let Some(r) = self.eintraege.get(k).copied() else {
            return;
        };
        let bit = 1u64.checked_shl(k as u32).unwrap_or(0);
        if self.belegt & bit == 0 {
            return;
        }
        self.belegt &= !bit;
        let noch = {
            let mut m = self.belegt;
            let mut gefunden = false;
            while m != 0 {
                let j = m.trailing_zeros() as usize;
                m &= m - 1;
                if self
                    .eintraege
                    .get(j)
                    .is_some_and(|x| x.spur == r.spur && x.index == r.index)
                {
                    gefunden = true;
                    break;
                }
            }
            gefunden
        };
        if r.index == PEGEL {
            if !noch {
                self.pegel &= !spurbit(r.spur);
            }
            return;
        }
        if !noch && let Some(f) = self.fahrt.get_mut(usize::from(r.spur)) {
            *f &= !reglerbit(r.index);
        }
        if let Some(u) = self.uebergabe.get_mut(usize::from(r.spur)) {
            *u |= reglerbit(r.index);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FRIST: u64 = 384_000;

    fn von(muster: u16, auftrag: u64, lage: u64) -> Herkunft {
        Herkunft {
            muster,
            auftrag,
            lage,
        }
    }

    /// Bahngenau: Die Ruhe des Musters 2 verwirft nur dessen Ereignisse; ein Ereignis des Musters 3 auf demselben
    /// Regler gilt und beendet die Ruhe (das Fenster von Muster 2 ist vorbei). Kontrolle: dasselbe Ereignis von
    /// Muster 2 wird verworfen.
    #[test]
    fn nur_das_muster_der_ruhe_wird_verworfen() {
        let mut r = Ruhen::neu();
        r.sieh_auftrag(7);
        r.fenster(2, Herkunft::lage(1, 0));
        r.setze(4, 5, 2, true, FRIST);
        assert!(r.ruht(4, 5) && !r.ruht(4, 6) && !r.ruht(3, 5));
        assert!(
            r.verwirft(4, 5, von(2, 7, Herkunft::lage(1, 0))),
            "Kontrolle: die eigene Bahn ruht"
        );
        assert!(
            !r.verwirft(4, 5, von(3, 7, Herkunft::lage(2, 0))),
            "die Fahrt eines anderen Musters gilt"
        );
        assert!(!r.ruht(4, 5), "und das Fenster der Ruhe ist vorbei");
        assert!(
            r.nimm_uebergabe(4, 5) && !r.nimm_uebergabe(4, 5),
            "die nächste Strecke blendet einmal von der Zeile ein"
        );
    }

    /// Die Ruhe hält über die Schleife: Freigabe am Fensterende, neues Fenster und neuer Umlauf desselben Musters
    /// verwerfen weiter — der alte Plan trägt die Bahn dort noch, bis der neue läuft. Sie endet erst am Fenster eines
    /// anderen Musters. Wartet sie auf ihr Muster, bindet dessen erstes Ereignis das Fenster.
    #[test]
    fn die_ruhe_haelt_ueber_die_schleife_und_endet_am_anderen_muster() {
        let w1 = Herkunft::lage(0, 0);
        let w2 = Herkunft::lage(0, 1);
        // Freigabe am Fensterende, dann dasselbe Muster von vorn: Regler und Pegel ruhen weiter.
        let mut r = Ruhen::neu();
        r.fenster(2, w1);
        r.setze(0, 3, 2, true, FRIST);
        r.setze(0, PEGEL, 2, true, FRIST);
        assert!(
            r.verwirft(0, 3, von(2, 0, w1)),
            "die Freigabe wird verworfen"
        );
        assert!(
            r.verwirft(0, 3, von(2, 0, w2)) && r.verwirft(0, PEGEL, von(2, 0, w2)),
            "die Schleife führt die ausgeschaltete Bahn nicht wieder ein"
        );
        r.fenster(2, w2);
        assert!(
            r.ruht(0, 3) && r.ruht(0, PEGEL),
            "auch der Fensteranfang nicht"
        );
        assert!(r.verwirft(0, 3, von(2, 0, w2)));
        assert!(
            !r.nimm_uebergabe(0, 3),
            "solange sie ruht, wartet keine Übergabe"
        );
        // Kontrolle: ein anderes Muster.
        assert!(!r.verwirft(0, 3, von(3, 0, Herkunft::lage(1, 1))));
        assert!(!r.ruht(0, 3) && r.nimm_uebergabe(0, 3));
        r.fenster(3, Herkunft::lage(1, 1));
        assert!(
            !r.ruht(0, PEGEL),
            "der Musterwechsel beendet auch den Pegel"
        );
        // Musterwechsel (die Pegelbahn hat keine Freigabe).
        let mut r = Ruhen::neu();
        r.fenster(2, w1);
        r.setze(0, PEGEL, 2, true, FRIST);
        r.fenster(2, w1);
        assert!(r.ruht(0, PEGEL), "dasselbe Fenster: weiter");
        r.fenster(3, w2);
        assert!(!r.ruht(0, PEGEL), "ein anderes Fenster beendet sie");
        // Wartet auf ihr Muster (es klingt beim Loslassen nicht).
        let mut r = Ruhen::neu();
        r.fenster(3, w1);
        r.setze(0, 3, 2, false, FRIST);
        assert!(
            !r.verwirft(0, 3, von(3, 0, w1)),
            "das klingende Muster gilt"
        );
        assert!(r.ruht(0, 3), "die Ruhe wartet");
        r.fenster(2, w2);
        assert!(
            r.verwirft(0, 3, von(2, 0, w2)),
            "ihr Muster kommt: verworfen"
        );
        r.fenster(3, Herkunft::lage(2, 0));
        assert!(!r.ruht(0, 3), "bis ein anderes Muster beginnt");
    }

    /// Eine Frist je Ruhe: Ein späteres Loslassen an einem anderen Regler verlängert die frühere nicht. Die Uhr läuft
    /// mit `vor` (je Block), nicht mit dem Rechnen. Kontrolle: vor ihrem Ende verwirft die Ruhe.
    #[test]
    fn jede_ruhe_hat_ihre_frist() {
        let mut r = Ruhen::neu();
        r.setze(0, 1, 2, false, 100);
        r.vor(60);
        r.setze(0, 2, 2, false, 100);
        assert!(
            r.verwirft(0, 1, von(2, 0, Herkunft::lage(0, 0))),
            "Kontrolle: in der Frist"
        );
        r.vor(40);
        assert!(
            !r.verwirft(0, 1, von(2, 0, Herkunft::lage(0, 0))),
            "die erste Frist ist abgelaufen"
        );
        assert!(
            r.verwirft(0, 2, von(2, 0, Herkunft::lage(0, 0))),
            "die zweite läuft noch"
        );
        r.vor(60);
        assert!(!r.verwirft(0, 2, von(2, 0, Herkunft::lage(0, 0))));
    }

    /// Ein neuer Plan beendet jede Ruhe des alten (nach Rückgängig klingt die Bahn sofort); Stopp und Laufstart ebenso.
    /// Kontrolle: derselbe Plan verwirft weiter.
    #[test]
    fn neuer_plan_stopp_und_laufstart_beenden_die_ruhe() {
        let mut r = Ruhen::neu();
        r.sieh_auftrag(7);
        r.setze(1, 4, 2, false, FRIST);
        r.sieh_auftrag(7);
        assert!(
            r.verwirft(1, 4, von(2, 7, Herkunft::lage(0, 0))),
            "Kontrolle: derselbe Plan"
        );
        r.sieh_auftrag(8);
        assert!(!r.ruht(1, 4), "ein neuer Plan läuft");
        assert!(!r.verwirft(1, 4, von(2, 8, Herkunft::lage(0, 1))));
        r.setze(1, 4, 2, false, FRIST);
        r.setze(1, PEGEL, 2, false, FRIST);
        r.beende_alle();
        assert!(r.leer() && !r.ruht(1, 4) && !r.ruht(1, PEGEL));
        assert!(!r.nimm_uebergabe(1, 4), "Stopp: keine Übergabe wartet");
        assert_eq!(r.klingendes_muster(), None);
    }

    /// Eine volle Tafel verdrängt die Ruhe mit der kürzesten Frist; dieselbe Ruhe wird erneuert, nicht verdoppelt; der
    /// Wechsel der Gerätestimme beendet die Regler einer Spur, nicht ihren Pegel.
    #[test]
    fn volle_tafel_erneuern_und_spurwechsel() {
        let mut r = Ruhen::neu();
        for k in 0..RUHEN_MAX as u8 {
            r.setze(k, 0, 1, false, FRIST + u64::from(k));
        }
        r.setze(0, 1, 1, false, FRIST * 2);
        assert!(!r.ruht(0, 0), "die kürzeste Frist weicht");
        assert!(r.ruht(0, 1) && r.ruht(1, 0));
        r.setze(1, 0, 1, false, FRIST * 3);
        assert_eq!(
            r.belegt.count_ones() as usize,
            RUHEN_MAX,
            "erneuert, nicht verdoppelt"
        );
        let mut r = Ruhen::neu();
        r.setze(2, 7, 1, false, FRIST);
        r.setze(2, PEGEL, 1, false, FRIST);
        r.beende_spur(2);
        assert!(!r.ruht(2, 7) && r.ruht(2, PEGEL));
    }
}
