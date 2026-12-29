//! Der Kanal einer Spur: Reglerzeile mit Fahrten und Hand, dann Isolator, Verzerrer, Spurpegel, Pan, Pumpen, Fader und die Anteile in Raum
//! und Echo.
//!
//! Reihenfolge und Gleitzeiten sind die der Engine (`engine/src/audio/arrangementkanal.rs`, dahinter `Wege::spur` in
//! `engine/src/audio/sequenzer/mod.rs`): Jeder Faktor gleitet in 12 ms, und was gerade schweigt, steht sofort auf seinem neuen Pegel.
//!
//! [`Spur::kanal`], [`Spur::ruhe`] und alles, was der Lauf ruft, rechnet ohne Allokation. Verzerrer, Isolator und Fahrtenbank entstehen
//! beim Umstellen.

use crate::audio::dsp::{Bandfaktoren, DistortionChain, DuckZiel, Glaetter, Isolator};
use crate::audio::geraete::{
    self, GERAET_PARAM_MAX, GeraeteStimme, bausteine::splitmix32, kokytos_gut::Schnipselgut,
};
use crate::audio::sequenzer::fahrten::Fahrten;
use crate::studio::BLOCK;
use std::sync::Arc;

pub type Zeile = [f32; GERAET_PARAM_MAX];

/// Wie schnell Pegel, Pan und Anteile gleiten (`TAU_STIMME_MS`, `TAU_BILD_MS` und `TAU_SEND_MS` der Engine).
const TAU_MS: f32 = 12.0;

/// Ein Stück Stereo, jede Seite für sich: So rechnet der Übersetzer mehrere Frames nebeneinander.
#[derive(Clone, Copy)]
pub struct Seiten {
    pub l: [f32; BLOCK],
    pub r: [f32; BLOCK],
}

impl Seiten {
    pub const STILL: Self = Self {
        l: [0.0; BLOCK],
        r: [0.0; BLOCK],
    };

    pub fn leere(&mut self, ab: usize, bis: usize) {
        self.l[ab..bis].fill(0.0);
        self.r[ab..bis].fill(0.0);
    }
}

/// Wohin ein Kanal führt.
pub struct Wege<'a> {
    pub summe: &'a mut Seiten,
    pub raum: &'a mut Seiten,
    pub echo: &'a mut Seiten,
}

pub struct Spur {
    pub art: Option<GeraeteStimme>,
    /// Die Regler ohne die Fahrten darüber.
    pub werte: Zeile,
    /// Wohin die Hand will; [`Spur::gleite`] führt die Werte in rund 30 ms dorthin, damit kein Regler knistert.
    wohin: Zeile,
    pub gleitet: u64,
    pub neu: bool,
    pub fahrten: Option<Box<Fahrten>>,
    pub hand: u64,
    /// Der Anfang ihres Zufalls ([`Studio::setze_saat`](crate::studio::Studio::setze_saat)); 0: Er läuft einfach weiter.
    pub saat_anfang: u32,
    pub saat: u32,
    pub anschlaege: u32,
    pub letzte: usize,
    pub stumm: bool,
    pub gruppe: u8,
    pub gut: Option<Arc<Schnipselgut>>,

    grund: f32,
    pegel: Glaetter,
    pegel_faehrt: bool,
    pegel_hand: bool,
    pan: [Glaetter; 2],
    pub duck: DuckZiel,
    /// Der Fader des Mischers als Faktor, und ob das Tor offen ist.
    fader: f32,
    tor: bool,
    zug: Glaetter,
    raum: Glaetter,
    echo: Glaetter,
    /// Der Isolator (links, rechts) mit seinen drei Faktoren; `None`: neutral, dann wird er nicht gerechnet.
    eq: Option<Box<([Isolator; 2], [f32; 3])>>,
    kette: Option<Box<DistortionChain>>,
    /// War der letzte Frame vor dem Kanal still? Dann gilt ein Pegel sofort, statt zu gleiten.
    still: bool,
}

/// dB nach linear wie `db_zu_linear_bounce` der Engine; ab −60 dB ist es still.
fn faktor(db: f32) -> f32 {
    if db <= -60.0 {
        0.0
    } else {
        10f32.powf(db.min(12.0) / 20.0)
    }
}

/// Gibt einem Glätter ein Ziel; wer schweigt, steht sofort dort.
fn stelle(g: &mut Glaetter, ziel: f32, sofort: bool) {
    if sofort {
        g.setze_sofort(ziel);
    } else {
        g.setze_ziel(ziel);
    }
}

/// Multipliziert ein Stück mit einem Glätter, Frame für Frame.
#[inline]
fn mal(g: &mut Glaetter, stueck: &mut [f32]) {
    if stueck.is_empty() {
        return;
    }
    match g.konstant() {
        Some(k) => {
            for x in stueck {
                *x *= k;
            }
        }
        None => {
            for x in stueck {
                *x *= g.naechstes();
            }
        }
    }
}

/// Zieht einen Glätter `n` Frames weiter, ohne dass jemand zuhört.
#[inline]
fn weiter(g: &mut Glaetter, n: usize) {
    for _ in 0..n {
        if g.fest().is_some() {
            return;
        }
        g.naechstes();
    }
}

impl Spur {
    pub fn neu(nr: usize, fs: f32) -> Self {
        let g = |wert| Glaetter::neu(fs, TAU_MS, wert);
        Self {
            art: None,
            werte: [0.0; GERAET_PARAM_MAX],
            wohin: [0.0; GERAET_PARAM_MAX],
            gleitet: 0,
            neu: false,
            fahrten: None,
            hand: 0,
            saat_anfang: 0,
            saat: splitmix32(0x4B45_5242 ^ nr as u32),
            anschlaege: 0,
            letzte: usize::MAX,
            stumm: false,
            gruppe: 0,
            gut: None,
            grund: 0.0,
            pegel: g(0.0),
            pegel_faehrt: false,
            pegel_hand: false,
            pan: [g(1.0), g(1.0)],
            duck: DuckZiel::neu(fs),
            fader: 1.0,
            tor: true,
            zug: g(1.0),
            raum: g(0.0),
            echo: g(0.0),
            eq: None,
            kette: None,
            still: true,
        }
    }

    /// Eine andere Klangart auf der Spur, mit ihren Vorgaben. Effekte, Fahrten und Zufall der alten gehen mit ihr.
    pub fn belege(&mut self, art: Option<GeraeteStimme>) {
        self.art = art;
        self.werte = art.map_or([0.0; GERAET_PARAM_MAX], geraete::vorgaben);
        self.wohin = self.werte;
        self.gleitet = 0;
        self.gut = None;
        self.gruppe = 0;
        self.stumm = false;
        self.saat_anfang = 0;
        self.eq = None;
        self.kette = None;
        self.fahrten = None;
        self.hand = 0;
        self.loese_pegelfahrt();
        self.setze_tor(true);
    }

    // ── Regler, Fahrten und Hand ───────────────────────────────────────────

    fn regler(&self, platz: usize) -> Option<&'static geraete::ParamDef> {
        geraete::tafel(self.art?).get(platz)
    }

    pub fn setze_wert(&mut self, platz: usize, wert: f32) {
        if let Some(w) = self.werte.get_mut(platz)
            && wert.is_finite()
        {
            *w = wert;
            self.wohin[platz] = wert;
            self.gleitet &= !(1 << platz);
            self.neu = true;
        }
    }

    /// Ein Regler unter der Hand: Stetige Werte gleiten, Stufen springen sofort. Führt ihn gerade eine Fahrt, nimmt die Hand ihn ihr ab und
    /// beginnt dort, wo er zu hören ist (`setze_geraet_griff` der Engine); ihr Wert bleibt auch nach dem Loslassen stehen.
    pub fn ziehe(&mut self, platz: usize, wert: f32) {
        let Some(p) = self.regler(platz) else { return };
        let bit = 1u64 << platz;
        if self.hand & bit == 0
            && let Some(f) = &self.fahrten
            && let Some(w) = f.wert_ueber(0, platz as u8, self.werte[platz])
        {
            self.werte[platz] = w;
            self.hand |= bit;
        }
        if p.kurve == geraete::Kurve::Stufen || !wert.is_finite() {
            self.setze_wert(platz, wert);
            return;
        }
        self.wohin[platz] = wert;
        self.gleitet |= bit;
    }

    /// Die Hand lässt den Regler los, und seine Fahrt blendet in `dauer` Frames wieder ein.
    pub fn gib_zurueck(&mut self, platz: usize, dauer: u32) {
        let bit = 1u64.checked_shl(platz as u32).unwrap_or(0);
        if self.hand & bit == 0 {
            return;
        }
        self.hand &= !bit;
        self.gleitet &= !bit;
        if let Some(f) = &mut self.fahrten {
            f.blende_ein(0, platz as u8, dauer);
        }
        self.neu = true;
    }

    /// Einmal je Block: jeder gezogene Regler ein Stück weiter, logarithmische in Oktaven. `weit`: der Anteil des Wegs.
    pub fn gleite(&mut self, weit: f32) {
        let Some(art) = self.art else { return };
        let mut offen = self.gleitet;
        while offen != 0 {
            let i = offen.trailing_zeros() as usize;
            offen &= offen - 1;
            let (ist, soll) = (self.werte[i], self.wohin[i]);
            let p = &geraete::tafel(art)[i];
            let spanne = (p.max - p.min) as f32;
            let neu = if p.kurve == geraete::Kurve::Log && ist > 0.0 && soll > 0.0 {
                ist * (soll / ist).powf(weit)
            } else {
                ist + (soll - ist) * weit
            };
            let da = (soll - neu).abs() <= spanne * 2e-4
                || (p.kurve == geraete::Kurve::Log && neu > 0.0 && (soll / neu - 1.0).abs() < 1e-3);
            self.werte[i] = if da { soll } else { neu };
            if da {
                self.gleitet &= !(1 << i);
            }
        }
        self.neu = true;
    }

    /// Die Regler, wie sie gerade klingen: die Zeile, darüber die Fahrten, außer wo die Hand greift. Dazu die Regler, die gerade die Hand
    /// führt.
    pub fn zeile(&self) -> (Zeile, u64) {
        let mut zeile = self.werte;
        let mut hand = self.hand | self.gleitet;
        if let Some(f) = &self.fahrten {
            hand &= !f.ueberlagere_ausser(0, &mut zeile, self.hand);
        }
        (zeile, hand)
    }

    // ── Pegel ──────────────────────────────────────────────────────────────

    /// Pegel in dB, Pan −1 bis 1, Anteil in Raum und Echo (0 bis 1), Tiefe des Pumpens in dB, Fader des Mischers in dB. Ein anderer Pegel
    /// unter einer Pegelfahrt kommt von der Hand, und sie behält ihn.
    pub fn setze_zug(&mut self, [pegel_db, pan, raum, echo, duck_db, fader_db]: [f32; 6]) {
        let still = self.still && self.kanal_ruht();
        let grund = faktor(pegel_db);
        if grund != self.grund {
            self.grund = grund;
            self.pegel_hand |= self.pegel_faehrt;
            self.pegel_faehrt = false;
            stelle(&mut self.pegel, grund, still);
        }
        let p = pan.clamp(-1.0, 1.0);
        stelle(&mut self.pan[0], (1.0 - p).min(1.0), still);
        stelle(&mut self.pan[1], (1.0 + p).min(1.0), still);
        stelle(&mut self.raum, raum.clamp(0.0, 1.0), still);
        stelle(&mut self.echo, echo.clamp(0.0, 1.0), still);
        self.duck.setze_tiefe_db(duck_db);
        self.fader = faktor(fader_db);
        self.setze_tor(self.tor);
    }

    /// Das Tor: zu schweigt die Spur, spielt aber weiter, und ihr Schlag löst das Pumpen weiter aus.
    pub fn setze_tor(&mut self, offen: bool) {
        self.tor = offen;
        let ziel = if offen { self.fader } else { 0.0 };
        stelle(&mut self.zug, ziel, self.still);
    }

    /// Ein Punkt einer Pegelfahrt.
    pub fn fahre_pegel(&mut self, wert: f32) {
        if !self.pegel_hand {
            self.pegel_faehrt = true;
            let still = self.still && self.kanal_ruht();
            stelle(&mut self.pegel, wert.clamp(0.0, 4.0), still);
        }
    }

    /// Hier fährt den Pegel niemand: Es gilt der Pegel der Spur.
    pub fn pegel_auf_grund(&mut self) {
        if self.pegel_faehrt {
            self.pegel_faehrt = false;
            let still = self.still && self.kanal_ruht();
            stelle(&mut self.pegel, self.grund, still);
        }
    }

    /// Die Hand gibt den Pegel an seine Fahrt zurück, die gerade auf `wert` steht.
    pub fn gib_pegel_zurueck(&mut self, wert: Option<f32>) {
        if std::mem::take(&mut self.pegel_hand)
            && let Some(wert) = wert
        {
            self.fahre_pegel(wert);
        }
    }

    pub fn loese_pegelfahrt(&mut self) {
        self.pegel_hand = false;
        self.pegel_auf_grund();
    }

    // ── Effekte der Spur ───────────────────────────────────────────────────

    /// Drei Faktoren für Tiefen, Mitten und Höhen (Trennung bei 250 und 2500 Hz); alle drei auf eins heißt: kein Isolator.
    pub fn setze_eq(&mut self, faktoren: [f32; 3], fs: f32) {
        self.eq = (faktoren != [1.0; 3]).then(|| match self.eq.take() {
            Some(mut eq) => {
                eq.1 = faktoren;
                eq
            }
            None => Box::new(([Isolator::neu(fs), Isolator::neu(fs)], faktoren)),
        });
    }

    pub fn setze_kette(&mut self, kette: Option<DistortionChain>) {
        self.kette = kette.map(Box::new);
    }

    pub fn setze_kettenwert(&mut self, platz: usize, wert: f32) {
        if let Some(k) = &mut self.kette {
            k.setze(platz, wert);
        }
    }

    // ── Rechnen ────────────────────────────────────────────────────────────

    /// Ob Isolator und Verzerrer ausgeklungen sind.
    pub fn kanal_ruht(&self) -> bool {
        self.eq
            .as_deref()
            .is_none_or(|eq| eq.0.iter().all(Isolator::ruht))
            && self.kette.as_deref().is_none_or(DistortionChain::ruht)
    }

    /// Echtzeit: `ton` von Frame `ab` bis `bis` durch den Kanal und auf seine Wege. `hoehe` ist die Kurve des Pumpens.
    pub fn kanal(
        &mut self,
        ton: &mut Seiten,
        hoehe: &[f32; BLOCK],
        ab: usize,
        bis: usize,
        wege: Wege<'_>,
    ) -> f32 {
        if ab >= bis {
            return 0.0;
        }
        self.still = ton.l[bis - 1] == 0.0 && ton.r[bis - 1] == 0.0;
        if let Some(eq) = self.eq.as_deref_mut() {
            let ([links, rechts], f) = eq;
            let ein = *ton;
            if !Isolator::block_stereo(
                links,
                rechts,
                &ein.l[ab..bis],
                &ein.r[ab..bis],
                Bandfaktoren::Fest(*f),
                &mut ton.l[ab..bis],
                &mut ton.r[ab..bis],
            ) {
                for i in ab..bis {
                    (ton.l[i], ton.r[i]) = Isolator::schritt_stereo(
                        links, rechts, ein.l[i], ein.r[i], f[0], f[1], f[2],
                    );
                }
            }
        }
        if let Some(k) = self.kette.as_deref_mut() {
            for i in ab..bis {
                (ton.l[i], ton.r[i]) = k.schritt(ton.l[i], ton.r[i]);
            }
        }
        let mut f = [1.0f32; BLOCK];
        let f = &mut f[ab..bis];
        mal(&mut self.pegel, f);
        if self.duck.aktiv() {
            // Eine Tiefe, die noch gleitet, gleitet wie am Pult nur weiter, solange die Spur klingt.
            let ton = ton.l[ab..bis].iter().zip(&ton.r[ab..bis]);
            for ((f, h), (l, r)) in f.iter_mut().zip(&hoehe[ab..bis]).zip(ton) {
                if *l * *f != 0.0 || *r * *f != 0.0 {
                    *f *= self.duck.gewinn(*h);
                }
            }
        }
        mal(&mut self.zug, f);
        let mut spitze = 0.0f32;
        for (seite, pan) in [(&mut ton.l, 0), (&mut ton.r, 1)] {
            let seite = &mut seite[ab..bis];
            for (x, f) in seite.iter_mut().zip(f.iter()) {
                *x *= f;
            }
            mal(&mut self.pan[pan], seite);
            for x in seite.iter() {
                spitze = spitze.max(x.abs());
            }
        }
        let dazu = |weg: &mut Seiten, f: &[f32]| {
            for (ziel, ton) in [(&mut weg.l, &ton.l), (&mut weg.r, &ton.r)] {
                for ((z, x), f) in ziel[ab..bis].iter_mut().zip(&ton[ab..bis]).zip(f) {
                    *z += x * f;
                }
            }
        };
        dazu(wege.summe, &[1.0; BLOCK]);
        for (g, weg) in [(&mut self.raum, wege.raum), (&mut self.echo, wege.echo)] {
            if g.fest() != Some(0.0) {
                let mut f = [1.0f32; BLOCK];
                mal(g, &mut f[ab..bis]);
                dazu(weg, &f[ab..bis]);
            }
        }
        spitze
    }

    /// Echtzeit: `n` Frames, in denen die Spur schweigt. Was gleitet, gleitet weiter.
    pub fn ruhe(&mut self, n: usize) {
        self.still = true;
        let [links, rechts] = &mut self.pan;
        for g in [
            &mut self.pegel,
            &mut self.zug,
            links,
            rechts,
            &mut self.raum,
            &mut self.echo,
        ] {
            weiter(g, n);
        }
    }

    /// Einmal je Block gegen Denormals.
    pub fn saeubere(&mut self) {
        if let Some(eq) = &mut self.eq {
            eq.0.iter_mut().for_each(Isolator::saeubere);
        }
        if let Some(k) = &mut self.kette {
            k.saeubere();
        }
    }
}
