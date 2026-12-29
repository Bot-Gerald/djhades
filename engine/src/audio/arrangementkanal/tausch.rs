//! Eine Kette wird umgebaut und klingt dabei weiter.
//!
//! Was bleibt, findet eine gewichtete längste gemeinsame Teilfolge: Beim Umstellen behält ein Echo seinen Platz und seine Schleife, danach ein
//! Filter; der Rest wandert. Muss ein Filter oder Tor doch wandern, kommt es erst am neuen Platz an (erste Hälfte) und geht dann am alten
//! (zweite) — sonst stünde der Ton in der Mitte halb offen.
//!
//! Die Ausnahme ist [`laege_offen`]: Der Inhalt des Echos ist aufgenommen, bevor er durch das Filter ging. Zöge der Kern um, klänge dieser
//! Inhalt offen heraus, lauter als alles davor.
use super::{Effekt, KanonischerKanal, effekt_ruht, saeubere_effekt, schritt_effekt};
use crate::audio::effektfolge::{EFFEKT_LIVE_PARAMETER, MAX_KANAL_EFFEKTE};

/// So viele Kerne haben je Kette zum Ausklingen Platz.
const FAHNEN_MAX: usize = 12;
/// So viele klingen ungekürzt aus; ältere enden in [`UEBERHOLT_S`], damit viele Umbauten hintereinander nicht viel kosten.
const FAHNEN_LANG: usize = 4;
/// Länge des Übergangs in Sekunden.
const UEBERGANG_S: f32 = 0.010;
/// Wie lange ein Kern höchstens ausklingt, und wie viel davon er am Ende leiser wird: mit Gedächtnis (Echo, Hall,
/// Bandecho, Schieber, Wolke) und ohne. Eine Rückkopplung über eins oder ein Halten hörte sonst nie auf.
const LANG_S: (f32, f32) = (6.0, 2.0);
const KURZ_S: (f32, f32) = (0.25, 0.05);
/// Klingt derselbe Effekt schon aus und geht noch einmal, endet seine ältere Fahne so schnell.
const UEBERHOLT_S: f32 = 0.05;
/// Alle so viele Frames wird nachgesehen, ob ein Kern ausgeklungen ist (Zweierpotenz).
const NACHSEHEN: u32 = 64;

/// Gewichte der Teilfolge: wer eher bleibt. Acht Plätze mal 15 passen in ein Byte.
const BLEIBT_MIT_FAHNE: u8 = 15;
const BLEIBT_FILTER: u8 = 12;
const BLEIBT: u8 = 10;
const ANDERER_BAU: u8 = 4;

type Tafel = [[u8; MAX_KANAL_EFFEKTE + 1]; MAX_KANAL_EFFEKTE + 1];

/// Was ein Effekt der neuen Kette im Übergang tut.
#[derive(Clone, Copy, Default, PartialEq, Eq, Debug)]
enum Rolle {
    #[default]
    Bleibt,
    Kommt,
    /// In der ersten Hälfte; an seinem alten Platz geht er in der zweiten.
    KommtZuerst,
    Zurueck,
    Ersetzt,
}

/// Wohin ein Effekt der alten Kette geht; die Zahl ist ein Platz der neuen.
#[derive(Clone, Copy, PartialEq, Eq, Debug)]
enum Verbleib {
    Bleibt(usize),
    Abgeloest(usize),
    Geht(usize),
    GehtDanach(usize),
}

impl Verbleib {
    fn platz(self) -> usize {
        match self {
            Self::Bleibt(j) | Self::Abgeloest(j) | Self::Geht(j) | Self::GehtDanach(j) => j,
        }
    }
}

/// Wie lange ein Nachklang noch dauert: erst voll, am Ende leiser.
#[derive(Clone, Copy)]
struct Ausgang {
    pegel: f32,
    rest: u32,
    ende: u32,
    fall: f32,
}

impl Ausgang {
    fn neu((dauer, ende): (u32, u32)) -> Self {
        Self {
            pegel: 1.0,
            rest: dauer.max(1),
            ende: ende.max(1),
            fall: 1.0 / ende.max(1) as f32,
        }
    }

    /// Er endet in höchstens `frames`, vom heutigen Pegel aus.
    fn kuerze(&mut self, frames: u32) {
        self.rest = self.rest.min(frames.max(1));
        self.ende = self.rest.saturating_add(1);
        self.fall = self.pegel / self.rest.max(1) as f32;
    }

    /// Der Pegel dieses Frames.
    #[inline]
    fn schritt(&mut self) -> f32 {
        let pegel = self.pegel;
        self.rest = self.rest.saturating_sub(1);
        if self.rest == 0 {
            self.pegel = 0.0;
        } else if self.rest < self.ende {
            self.pegel = (self.pegel - self.fall).max(0.0);
        }
        pegel
    }
}

/// Ein Kern, der ausklingt.
struct Fahne {
    effekt: Effekt,
    /// Vor welchem Effekt der Kette er dazukommt; ihre Länge heisst: hinter dem letzten.
    platz: usize,
    /// Abgelöst statt entfernt: Er hört den Ton vor seinem Nachfolger.
    abgeloest: bool,
    /// Er geht erst in der zweiten Hälfte.
    danach: bool,
    /// Sein Eingang blendet im laufenden Übergang erst aus.
    geht: bool,
    ausgang: Ausgang,
    fertig: bool,
}

impl Fahne {
    fn neu(effekt: Effekt, platz: usize, dauer: (u32, u32)) -> Self {
        Self {
            effekt,
            platz,
            abgeloest: false,
            danach: false,
            geht: true,
            ausgang: Ausgang::neu(dauer),
            fertig: false,
        }
    }

    /// Der Ton hinter dieser Stelle. `jetzt` ist der Ton davor, `davor` der Ton vor dem Effekt davor (den hört ein
    /// abgelöster Kern).
    #[inline]
    fn schritt(&mut self, jetzt: (f32, f32), davor: (f32, f32), a: f32) -> (f32, f32) {
        let a = if self.danach {
            (2.0 * a - 1.0).max(0.0)
        } else {
            a
        };
        let (ein, trocken) = if !self.geht {
            ((0.0, 0.0), 1.0)
        } else if self.abgeloest {
            ((davor.0 * (1.0 - a), davor.1 * (1.0 - a)), 1.0)
        } else {
            ((jetzt.0 * (1.0 - a), jetzt.1 * (1.0 - a)), a)
        };
        let nass = schritt_effekt(&mut self.effekt, ein.0, ein.1, &[]);
        let pegel = self.ausgang.schritt();
        (
            jetzt.0 * trocken + nass.0 * pegel,
            jetzt.1 * trocken + nass.1 * pegel,
        )
    }
}

/// Eine Kette, die als Ganzes neben ihrer Nachfolgerin ausklingt.
#[derive(Clone, Copy)]
struct Abgang {
    /// Wie viel vom Eingang schon die Nachfolgerin hört; sie selbst hört den Rest.
    anteil: f32,
    ausgang: Ausgang,
    eilt: bool,
    fertig: bool,
}

/// Der Übergang einer Kette: was gerade kommt, geht und ausklingt.
pub(crate) struct Wandel {
    anteil: f32,
    je_frame: f32,
    rollen: [Rolle; MAX_KANAL_EFFEKTE],
    fahnen: Vec<Fahne>,
    lang: (u32, u32),
    kurz: (u32, u32),
    ueberholt: u32,
    uhr: u32,
    laeuft: bool,
    abgang: Option<Abgang>,
}

impl Wandel {
    /// Steuerpfad: reserviert den Platz für die Fahnen.
    pub(crate) fn neu(rate: u32) -> Self {
        let frames = |s: f32| ((s * rate.max(1) as f32) as u32).max(1);
        Self {
            anteil: 1.0,
            je_frame: 1.0 / (rate.max(1) as f32 * UEBERGANG_S),
            rollen: [Rolle::Bleibt; MAX_KANAL_EFFEKTE],
            fahnen: Vec::with_capacity(FAHNEN_MAX),
            lang: (frames(LANG_S.0), frames(LANG_S.1)),
            kurz: (frames(KURZ_S.0), frames(KURZ_S.1)),
            ueberholt: frames(UEBERHOLT_S),
            uhr: 0,
            laeuft: false,
            abgang: None,
        }
    }

    /// Ob ein Übergang läuft oder noch etwas ausklingt; sonst geht der Frame den geraden Weg der Kette.
    #[inline]
    pub(crate) fn laeuft(&self) -> bool {
        self.laeuft
    }

    /// Ob die 10 ms des Übergangs noch laufen. So lange beginnt kein zweiter.
    #[inline]
    pub(crate) fn im_uebergang(&self) -> bool {
        self.anteil < 1.0
    }

    /// Die erste Kette: Alles kommt dazu. `still`: Der Eingang ist sicher stumm, dann gilt sie sofort.
    pub(crate) fn beginne(&mut self, kanal: &KanonischerKanal, still: bool) {
        self.rollen = [Rolle::Kommt; MAX_KANAL_EFFEKTE];
        self.anteil = if still || kanal.effekte.is_empty() {
            1.0
        } else {
            0.0
        };
        self.laeuft = self.anteil < 1.0;
    }

    /// Diese Kette klingt als Ganzes aus, während ihre Nachfolgerin schon läuft ([`laege_offen`]).
    pub(crate) fn geht_ganz(&mut self) {
        self.abgang = Some(Abgang {
            anteil: 0.0,
            ausgang: Ausgang::neu(self.lang),
            eilt: false,
            fertig: false,
        });
    }

    /// Ob sie das noch tut; danach rechnet in ihr nichts mehr.
    #[inline]
    pub(crate) fn klingt_daneben(&self) -> bool {
        self.abgang.is_some_and(|g| !g.fertig)
    }

    #[inline]
    pub(crate) fn haelt_auf(&self) -> bool {
        self.abgang.is_some_and(|g| g.eilt || g.anteil < 1.0)
    }

    pub(crate) fn eile(&mut self) {
        let frames = self.ueberholt;
        if let Some(g) = &mut self.abgang {
            g.eilt = true;
            g.ausgang.kuerze(frames);
        }
    }

    /// Ein Frame dieser ausklingenden Kette: ihr Ton, und wie viel vom Eingang die Nachfolgerin hört.
    pub(crate) fn schritt_daneben(
        &mut self,
        kanal: &mut KanonischerKanal,
        l: f32,
        r: f32,
    ) -> ((f32, f32), f32) {
        let Some(mut g) = self.abgang else {
            return ((0.0, 0.0), 1.0);
        };
        let a = g.anteil;
        let nass = self.schritt(kanal, l * (1.0 - a), r * (1.0 - a), |_, _| {});
        let pegel = g.ausgang.schritt();
        let rest = g.ausgang.rest;
        g.anteil = (a + self.je_frame).min(1.0);
        g.fertig = rest == 0
            || (a >= 1.0 && rest.is_multiple_of(NACHSEHEN) && !self.laeuft && kanal.ruht());
        self.abgang = Some(g);
        ((nass.0 * pegel, nass.1 * pegel), a)
    }

    /// Löst `alt` ab. Was bleibt, zieht mit seinem Zustand nach `neu`, was geht, wird hier zur Fahne, und ältere
    /// Fahnen ziehen mit um. Ist der Eingang stumm und `alt` ausgeklungen, ruft es niemand: Dann gilt `neu`, wie es
    /// gebaut ist.
    pub(crate) fn uebernimm(
        &mut self,
        neu: &mut KanonischerKanal,
        alt: &mut KanonischerKanal,
        vorher: &mut Wandel,
    ) {
        let m = alt.effekte.len().min(MAX_KANAL_EFFEKTE);
        let n = neu.effekte.len().min(MAX_KANAL_EFFEKTE);
        let (verbleib, mut rollen) = ordne_zu(&alt.effekte, &neu.effekte, m, n);
        let zieht = |i: usize| match verbleib.get(i) {
            Some(Verbleib::Bleibt(j)) => Some(*j),
            _ => None,
        };

        // Was bleibt, tauscht den Kasten; die Rampen einer Hand laufen an ihrem neuen Platz weiter.
        for i in 0..m {
            if let Some(j) = zieht(i)
                && let (Some(a), Some(b)) = (alt.effekte.get_mut(i), neu.effekte.get_mut(j))
            {
                std::mem::swap(a, b);
            }
        }
        neu.rampen = alt.rampen.umgezogen(zieht);
        // Klingt ein Effekt gerade noch aus und kommt wieder, nimmt er seinen alten Kern.
        for (j, rolle) in rollen.iter_mut().enumerate().take(n) {
            if *rolle != Rolle::Kommt {
                continue;
            }
            let Some(kommt) = neu.effekte.get_mut(j) else {
                continue;
            };
            if let Some(f) = vorher
                .fahnen
                .iter_mut()
                .find(|f| !f.fertig && f.ausgang.pegel == 1.0 && derselbe(&f.effekt, kommt))
            {
                std::mem::swap(&mut f.effekt, kommt);
                f.fertig = true;
                *rolle = Rolle::Zurueck;
                let soll = f.effekt.basis;
                gleiche_an(neu, j, &soll);
            }
        }
        if neu.bpm.to_bits() != alt.bpm.to_bits() {
            let bpm = neu.bpm;
            neu.tempo(bpm);
        }
        // Der umgezogene Kern steht auf den alten Werten; die gespeicherten der neuen Kette liegen jetzt im alten Kasten.
        for i in 0..m {
            if let Some(j) = zieht(i)
                && let Some(soll) = alt.effekte.get(i).map(|e| e.basis)
            {
                gleiche_an(neu, j, &soll);
            }
        }

        self.nimm_fahnen(alt, vorher, &verbleib, (m, n));
        let wechselt = self.fahnen.iter().any(|f| f.geht)
            || rollen.iter().take(n).any(|r| *r != Rolle::Bleibt);
        self.rollen = rollen;
        self.anteil = if wechselt { 0.0 } else { 1.0 };
        self.laeuft = wechselt || !self.fahnen.is_empty();
    }

    /// Die älteren Fahnen und die Kerne, die gehen, in der Reihenfolge der alten Kette — so klingt der erste Frame genau
    /// wie der letzte davor.
    fn nimm_fahnen(
        &mut self,
        alt: &mut KanonischerKanal,
        vorher: &mut Wandel,
        verbleib: &[Verbleib; MAX_KANAL_EFFEKTE],
        (m, n): (usize, usize),
    ) {
        let geht = verbleib
            .iter()
            .take(m)
            .filter(|v| !matches!(v, Verbleib::Bleibt(_)))
            .count();
        let platz_da = self.fahnen.capacity().min(FAHNEN_MAX);
        let klingen = vorher.fahnen.iter().filter(|f| !f.fertig).count();
        for _ in platz_da..klingen + geht {
            // Mehr, als Platz haben: Die älteste endet hier.
            let aelteste = vorher.fahnen.iter_mut().filter(|f| !f.fertig);
            if let Some(f) = aelteste.min_by_key(|f| f.ausgang.rest) {
                f.fertig = true;
            }
        }
        let mut entfernt = 0;
        for p in 0..=m {
            let hier = verbleib.get(p).filter(|_| p < m).copied();
            // Erst, was vor diesem Platz schon ausklingt, dann sein eigener Effekt, wenn er geht.
            let mut k = 0;
            while let Some(f) = vorher.fahnen.get(k) {
                if f.fertig || f.platz != p {
                    k += 1;
                    continue;
                }
                let mut f = vorher.fahnen.remove(k);
                f.platz = hier.map_or(n, Verbleib::platz);
                f.geht = false;
                self.fahnen.push(f);
            }
            let (platz, abgeloest, danach) = match hier {
                Some(Verbleib::Geht(j)) => (j, false, false),
                Some(Verbleib::GehtDanach(j)) => (j, false, true),
                Some(Verbleib::Abgeloest(j)) => (j + 1, true, false),
                Some(Verbleib::Bleibt(_)) | None => continue,
            };
            let quelle = p - entfernt;
            if self.fahnen.len() >= platz_da || quelle >= alt.effekte.len() {
                break;
            }
            let effekt = alt.effekte.remove(quelle);
            entfernt += 1;
            let dauer = if effekt.fahne { self.lang } else { self.kurz };
            self.fahnen.push(Fahne {
                abgeloest,
                danach,
                ..Fahne::neu(effekt, platz, dauer)
            });
        }
        let ueberholt = self.ueberholt;
        for i in 0..self.fahnen.len() {
            let geht = self.fahnen.get(i).filter(|f| f.geht);
            let Some(kurz) = geht.map(|f| f.effekt.kurz) else {
                continue;
            };
            let aeltere = self.fahnen.iter_mut().filter(|f| !f.geht);
            for f in aeltere.filter(|f| f.effekt.kurz == kurz) {
                f.ausgang.kuerze(ueberholt);
            }
        }
        let lange = |f: &&mut Fahne| f.ausgang.rest > ueberholt;
        let viele = self.fahnen.iter_mut().filter(lange).count();
        for _ in FAHNEN_LANG..viele {
            let aeltere = self.fahnen.iter_mut().filter(|f| !f.geht);
            if let Some(f) = aeltere.filter(lange).min_by_key(|f| f.ausgang.rest) {
                f.ausgang.kuerze(ueberholt);
            }
        }
    }

    /// Ein Frame durch die Kette samt allem, was kommt, geht und ausklingt. `hinter` bekommt den Ton hinter jedem Effekt der
    /// Kette, die Plätze ab 1 gezählt.
    pub(crate) fn schritt(
        &mut self,
        kanal: &mut KanonischerKanal,
        l: f32,
        r: f32,
        mut hinter: impl FnMut(usize, (f32, f32)),
    ) -> (f32, f32) {
        if !self.laeuft {
            return kanal.schritt_mit_ohr(l, r, &[], hinter);
        }
        let a = self.anteil;
        kanal.ziehe_rampen();
        let (mut davor, mut jetzt) = ((l, r), (l, r));
        for platz in 0..=kanal.effekte.len() {
            for f in &mut self.fahnen {
                if f.platz == platz && !f.fertig {
                    jetzt = f.schritt(jetzt, davor, a);
                }
            }
            let Some(e) = kanal.effekte.get_mut(platz) else {
                break;
            };
            davor = jetzt;
            let rolle = if a < 1.0 {
                self.rollen.get(platz).copied().unwrap_or_default()
            } else {
                Rolle::Bleibt
            };
            jetzt = match rolle {
                Rolle::Bleibt => schritt_effekt(e, davor.0, davor.1, &[]),
                Rolle::Kommt => blende(davor, schritt_effekt(e, davor.0, davor.1, &[]), a),
                Rolle::KommtZuerst => blende(
                    davor,
                    schritt_effekt(e, davor.0, davor.1, &[]),
                    (2.0 * a).min(1.0),
                ),
                Rolle::Zurueck => {
                    let nass = schritt_effekt(e, davor.0 * a, davor.1 * a, &[]);
                    (davor.0 * (1.0 - a) + nass.0, davor.1 * (1.0 - a) + nass.1)
                }
                Rolle::Ersetzt => {
                    let nass = schritt_effekt(e, davor.0, davor.1, &[]);
                    (nass.0 * a, nass.1 * a)
                }
            };
            hinter(platz + 1, jetzt);
        }
        self.uhr = self.uhr.wrapping_add(1);
        if a < 1.0 {
            self.anteil = (a + self.je_frame).min(1.0);
            if self.anteil >= 1.0 {
                for f in &mut self.fahnen {
                    f.geht = false;
                }
                self.raeume_auf();
            }
        } else if self.uhr.is_multiple_of(NACHSEHEN) {
            self.raeume_auf();
        }
        jetzt
    }

    fn raeume_auf(&mut self) {
        let mut klingt = false;
        for f in &mut self.fahnen {
            if !f.fertig && (f.ausgang.rest == 0 || effekt_ruht(&f.effekt)) {
                f.fertig = true;
            }
            klingt |= !f.fertig;
        }
        self.laeuft = klingt || self.anteil < 1.0;
    }

    /// Einmal je Block, wie [`KanonischerKanal::saeubere`].
    pub(crate) fn saeubere(&mut self) {
        for f in &mut self.fahnen {
            if !f.fertig {
                saeubere_effekt(&mut f.effekt);
            }
        }
    }

    #[cfg(test)]
    pub(crate) fn test_klingen_aus(&self) -> usize {
        self.fahnen.iter().filter(|f| !f.fertig).count()
    }
}

/// Trocken nach nass. Ein neutraler Effekt macht dabei auch aus -0.0 kein +0.0.
#[inline]
fn blende(trocken: (f32, f32), nass: (f32, f32), a: f32) -> (f32, f32) {
    let seite = |t: f32, n: f32| {
        if n.to_bits() == t.to_bits() {
            t
        } else {
            t + a * (n - t)
        }
    };
    (seite(trocken.0, nass.0), seite(trocken.1, nass.1))
}

/// Derselbe Effekt in derselben Bauart: Sein Kern kann weiterlaufen.
fn derselbe(a: &Effekt, b: &Effekt) -> bool {
    a.bau == b.bau && gleiche_kennung(a, b)
}

#[inline]
fn gleiche_kennung(a: &Effekt, b: &Effekt) -> bool {
    a.kurz == b.kurz && a.id == b.id
}

/// Fällt das Filter nur weg, ist der Ton ohnehin offen. Ein Echo, das seine Schleife gerade hält, zieht trotzdem um:
/// Sonst wäre die Schleife weg.
pub(crate) fn laege_offen(alt: &KanonischerKanal, neu: &KanonischerKanal) -> bool {
    let haelt_nur = |hier: &[Effekt], dort: &[Effekt]| {
        hier.iter()
            .any(|e| e.haelt && !dort.iter().any(|d| gleiche_kennung(e, d)))
    };
    alt.effekte.iter().enumerate().any(|(i, e)| {
        let bleibt = |n: &Effekt| derselbe(e, n);
        let Some(j) = neu
            .effekte
            .iter()
            .position(bleibt)
            .filter(|_| e.fahne && !e.steht())
        else {
            return false;
        };
        let (davor, dahinter) = (alt.effekte.get(..i), alt.effekte.get(i + 1..));
        let (jetzt_davor, jetzt_dahinter) = (neu.effekte.get(..j), neu.effekte.get(j + 1..));
        haelt_nur(
            dahinter.unwrap_or_default(),
            jetzt_dahinter.unwrap_or_default(),
        ) && haelt_nur(jetzt_davor.unwrap_or_default(), davor.unwrap_or_default())
    })
}

#[inline]
fn lies(w: &Tafel, i: usize, j: usize) -> u8 {
    w.get(i).and_then(|z| z.get(j)).copied().unwrap_or(0)
}

/// Wer in welcher Kette zusammengehört: die gewichtete längste gemeinsame Teilfolge über höchstens acht mal acht Paare.
fn ordne_zu(
    alt: &[Effekt],
    neu: &[Effekt],
    m: usize,
    n: usize,
) -> ([Verbleib; MAX_KANAL_EFFEKTE], [Rolle; MAX_KANAL_EFFEKTE]) {
    let paar = |i: usize, j: usize| match (alt.get(i), neu.get(j)) {
        (Some(a), Some(b)) if a.kurz == b.kurz && a.id == b.id => {
            if a.bau != b.bau {
                ANDERER_BAU
            } else if a.fahne {
                BLEIBT_MIT_FAHNE
            } else if a.haelt {
                BLEIBT_FILTER
            } else {
                BLEIBT
            }
        }
        _ => 0,
    };
    let mut w: Tafel = [[0; MAX_KANAL_EFFEKTE + 1]; MAX_KANAL_EFFEKTE + 1];
    for i in (0..m).rev() {
        for j in (0..n).rev() {
            let p = paar(i, j);
            let mit = if p == 0 {
                0
            } else {
                p + lies(&w, i + 1, j + 1)
            };
            let bester = mit.max(lies(&w, i + 1, j)).max(lies(&w, i, j + 1));
            if let Some(feld) = w.get_mut(i).and_then(|z| z.get_mut(j)) {
                *feld = bester;
            }
        }
    }
    let mut verbleib = [Verbleib::Geht(n); MAX_KANAL_EFFEKTE];
    let mut rollen = [Rolle::Kommt; MAX_KANAL_EFFEKTE];
    let (mut i, mut j) = (0, 0);
    while i < m {
        let p = if j < n { paar(i, j) } else { 0 };
        let wohin = if p != 0 && lies(&w, i, j) == p + lies(&w, i + 1, j + 1) {
            let bleibt = p != ANDERER_BAU;
            if let Some(rolle) = rollen.get_mut(j) {
                *rolle = if bleibt {
                    Rolle::Bleibt
                } else {
                    Rolle::Ersetzt
                };
            }
            j += 1;
            if bleibt {
                Verbleib::Bleibt(j - 1)
            } else {
                Verbleib::Abgeloest(j - 1)
            }
        } else if j >= n || lies(&w, i + 1, j) >= lies(&w, i, j + 1) {
            Verbleib::Geht(j)
        } else {
            j += 1;
            continue;
        };
        if let Some(feld) = verbleib.get_mut(i) {
            *feld = wohin;
        }
        i += 1;
    }
    // Ein Filter oder Tor, das umzieht, kommt erst am neuen Platz an und geht dann am alten.
    for (a, feld) in alt.iter().zip(verbleib.iter_mut()).take(m) {
        if let Verbleib::Geht(j) = *feld
            && a.haelt
            && let Some(rolle) = neu
                .iter()
                .zip(rollen.iter_mut())
                .take(n)
                .find(|(b, r)| **r == Rolle::Kommt && derselbe(a, b))
                .map(|(_, r)| r)
        {
            *rolle = Rolle::KommtZuerst;
            *feld = Verbleib::GehtDanach(j);
        }
    }
    // Und wer an einer Stelle kommt, löst den ab, der dort geht: Ein ausgetauschter Effekt klingt nie trocken. Gepaart
    // wird von hinten, damit die gehenden ihre Reihenfolge behalten.
    let mut luecke = (usize::MAX, 0);
    for feld in verbleib.iter_mut().take(m).rev() {
        match *feld {
            Verbleib::Geht(j) => {
                if luecke.0 != j {
                    let kommt = rollen.iter().take(n).skip(j);
                    luecke = (j, j + kommt.take_while(|r| **r == Rolle::Kommt).count());
                }
                if luecke.1 > j
                    && let Some(rolle) = rollen.get_mut(luecke.1 - 1)
                {
                    luecke.1 -= 1;
                    *rolle = Rolle::Ersetzt;
                    *feld = Verbleib::Abgeloest(luecke.1);
                }
            }
            Verbleib::GehtDanach(j) => luecke = (j, j),
            Verbleib::Bleibt(_) | Verbleib::Abgeloest(_) => luecke = (usize::MAX, 0),
        }
    }
    (verbleib, rollen)
}

/// Stellt den Effekt an `platz` auf die gespeicherten Werte `soll`, wo sie von seinen abweichen — geglättet wie jede Tat.
fn gleiche_an(
    kanal: &mut KanonischerKanal,
    platz: usize,
    soll: &[f32; EFFEKT_LIVE_PARAMETER.len()],
) {
    for (k, wert) in soll.iter().enumerate() {
        let gilt = kanal
            .effekte
            .get(platz)
            .and_then(|e| e.basis.get(k))
            .copied();
        if wert.is_finite() && gilt.is_some_and(|g| g.to_bits() != wert.to_bits()) {
            kanal.effekt_live(platz, k as u8, *wert, false);
        }
    }
}
