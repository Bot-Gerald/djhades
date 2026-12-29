//! Der Kanalzug als Block.
//!
//! Echtzeit-Zone.
//!
//! Die Mischschleife rechnet Frame für Frame und in jedem Frame alle Kanäle: Deck lesen, Trim, drei Bandfaktoren, die
//! Blende des Isolators, der Isolator, Filter, Insert-Slot, Effektfolge, Pegel vor dem Fader, Fader, Pegel dahinter,
//! Crossfader und Send. Jeder dieser Bausteine lädt dabei je Frame seinen Zustand aus dem Speicher und schreibt ihn
//! zurück, jeder Glätter prüft je Frame, ob er steht, jeder umgangene Baustein prüft je Frame, ob er umgangen ist.
//!
//! Der Blockweg rechnet einen Kanal stattdessen Stufe für Stufe über einen Teilblock von höchstens [`TEIL`] Frames:
//! erst das Deck für alle Frames, dann der Trim für alle, dann der Isolator für alle …

use super::{Blockpegel, Mixer};
use crate::audio::dsp::{Bandfaktoren, Glaetter, Isolator};
use crate::deck::MAX_KANAELE;

/// Frames je Teilblock. 480 Frames sind drei volle Teilblöcke und einer zu 96, 1024 sind acht.
pub(super) const TEIL: usize = 128;

/// Die Felder des Blockwegs: beim Bau des Mischers angelegt (Steuerpfad), im Callback nur beschrieben und gelesen.
#[derive(Debug)]
pub(super) struct Kanalblock {
    /// Je Kanal und Frame des Teilblocks: `[l·x, r·x, l·x·s, r·x·s]` — die Summanden der Mischschleife.
    aus: Box<[[f32; 4]]>,
    /// Je Kanal und Frame der Wert vor dem Fader (hinter Insert und Effektfolge): der Cue-Abgriff. Nur beschrieben,
    /// wo der Cue den Kanal hört.
    vor: Box<[[f32; 2]]>,
    l: Box<[f32; TEIL]>,
    r: Box<[f32; TEIL]>,
    iso_l: Box<[f32; TEIL]>,
    iso_r: Box<[f32; TEIL]>,
    baender: Box<[[f32; 3]; TEIL]>,
    blende: Box<[f32; TEIL]>,
}

impl Kanalblock {
    /// Allokiert — nur beim Bau des Mischers, nie im Callback.
    pub(super) fn neu() -> Self {
        Self {
            aus: vec![[0.0; 4]; MAX_KANAELE * TEIL].into_boxed_slice(),
            vor: vec![[0.0; 2]; MAX_KANAELE * TEIL].into_boxed_slice(),
            l: Box::new([0.0; TEIL]),
            r: Box::new([0.0; TEIL]),
            iso_l: Box::new([0.0; TEIL]),
            iso_r: Box::new([0.0; TEIL]),
            baender: Box::new([[0.0; 3]; TEIL]),
            blende: Box::new([0.0; TEIL]),
        }
    }

    /// Die Summanden des Kanals `i` im Frame `j` des Teilblocks. Außerhalb (nie im Betrieb) Nullen statt eines Panics.
    #[inline]
    pub(super) fn wert(&self, i: usize, j: usize) -> [f32; 4] {
        self.aus.get(i * TEIL + j).copied().unwrap_or([0.0; 4])
    }

    /// Der Cue-Abgriff des Kanals `i` im Frame `j` des Teilblocks.
    #[inline]
    pub(super) fn vor(&self, i: usize, j: usize) -> [f32; 2] {
        self.vor.get(i * TEIL + j).copied().unwrap_or([0.0; 2])
    }
}

/// `x · g` für einen Teilblock beider Kanäle, mit dem Glätter `g` je Frame — steht er, einmal gefragt.
#[inline]
fn mal_glaetter(g: &mut Glaetter, l: &mut [f32], r: &mut [f32]) {
    match g.konstant() {
        Some(t) => {
            for (a, b) in l.iter_mut().zip(r.iter_mut()) {
                *a *= t;
                *b *= t;
            }
        }
        None => {
            for (a, b) in l.iter_mut().zip(r.iter_mut()) {
                let t = g.naechstes();
                *a *= t;
                *b *= t;
            }
        }
    }
}

/// Spitze und Quadratsumme eines Teilblocks in den Blockpegel des Kanals `i` — Frame für Frame dieselbe Rechnung wie
/// `Blockpegel::nimm`, in derselben Reihenfolge.
#[inline]
fn pegel(p: &mut Blockpegel, i: usize, l: &[f32], r: &[f32]) {
    let (Some(spitze_ref), Some(quadrate_ref)) = (p.spitze.get_mut(i), p.quadrate.get_mut(i))
    else {
        return;
    };
    let mut spitze_max = *spitze_ref;
    let mut quadrate = *quadrate_ref;
    for (&a, &b) in l.iter().zip(r) {
        let spitze = a.abs().max(b.abs());
        if spitze > spitze_max {
            spitze_max = spitze;
        }
        quadrate += (f64::from(a) * f64::from(a) + f64::from(b) * f64::from(b)) * 0.5;
    }
    *spitze_ref = spitze_max;
    *quadrate_ref = quadrate;
}

impl Mixer {
    /// Welche Kanäle diesen Block über den Blockweg rechnen — einmal je Block (siehe Moduldoku). `beruehrt`: die
    /// Kanäle, an denen ein Ereignis dieses Blocks etwas setzen kann; nur sie rechnen Frame für Frame.
    #[inline]
    pub(super) fn kanalblock_maske(&self, stehend: u16, beruehrt: u16) -> u16 {
        #[cfg(test)]
        if self.kanalblock_aus {
            return 0;
        }
        let mut maske = 0u16;
        for i in 0..self.aktive_kanaele.min(16) {
            let ziel = |z: Option<u8>| z.is_some_and(|z| usize::from(z) == i);
            if ((stehend | beruehrt) >> i) & 1 != 0
                || self.sequenzer_deck[i].is_some()
                || !self.seq_deck_anteil[i].ruht()
                || ziel(self.seq_ziel_kanal)
                || ziel(self.seq_ziel)
                || !self
                    .deck_clips
                    .get(i)
                    .is_none_or(super::super::zeitlinienclips::ZeitlinienClips::ruht)
                || !self.transfer_taps.route_leer(i)
            {
                continue;
            }
            maske |= 1u16 << i;
        }
        maske
    }

    /// Rechnet den nächsten Teilblock (`frames` ≤ [`TEIL`], mindestens 1) aller Kanäle der `maske` und trägt ihre Pegel
    /// ein. `cue`: Ob der Cue-Bus rechnet — dann legt jeder Kanal mit PFL seinen Wert vor dem Fader bereit.
    pub(super) fn kanalbloecke_rechnen(
        &mut self,
        maske: u16,
        frames: usize,
        cue: bool,
        vor_fader: &mut Blockpegel,
        nach_fader: &mut Blockpegel,
    ) {
        let n = frames.min(TEIL);
        if n == 0 {
            return;
        }
        #[cfg(test)]
        {
            self.kanalbloecke_gerechnet += u64::from(maske.count_ones());
        }
        let mut rest = maske;
        while rest != 0 {
            let i = rest.trailing_zeros() as usize;
            rest &= rest - 1;
            if i < MAX_KANAELE {
                self.kanal_als_block(i, n, cue, vor_fader, nach_fader);
            }
        }
    }

    /// Ein Kanal, ein Teilblock: Stufe für Stufe dieselben Rufe wie in der Mischschleife (siehe Moduldoku). Die Stufen
    /// stehen als eigene Funktionen da, damit die Zerlegung (`zerlegung.rs`, nur Tests) genau diesen Code misst.
    #[inline]
    fn kanal_als_block(
        &mut self,
        i: usize,
        n: usize,
        cue: bool,
        vor_fader: &mut Blockpegel,
        nach_fader: &mut Blockpegel,
    ) {
        self.kb_lesen(i, n);
        self.kb_trim(i, n);
        self.kb_isolator(i, n);
        self.kb_filter(i, n);
        self.kb_insert(i, n);
        self.kb_pegel_vor(i, n, cue, vor_fader);
        self.kb_fader(i, n);
        self.kb_pegel_nach(i, n, nach_fader);
        self.kb_summanden(i, n);
    }

    /// Das Deck: im reinen Durchreichen in einem Zug ([`crate::deck::Deck::frames_durchreichen`]), sonst über den Kern
    /// ohne die Prüfungen je Frame ([`crate::deck::Deck::frames_lesen`]), und was dann noch fehlt (ein Wrap, das Ende,
    /// eine Blende, Key-Lock, ein Strom) Frame für Frame. Deckclip und Transfer geben in diesem Kanal ihren Eingang
    /// zurück (Bedingung der Maske).
    #[inline]
    pub(super) fn kb_lesen(&mut self, i: usize, n: usize) {
        let kb = &mut self.kanalblock;
        let (l, r) = (&mut kb.l[..n], &mut kb.r[..n]);
        let deck = &mut self.decks[i];
        let fertig = if deck.frames_durchreichen(l, r) {
            n
        } else {
            deck.frames_lesen(l, r)
        };
        for (a, b) in l.iter_mut().zip(r.iter_mut()).skip(fertig) {
            (*a, *b) = deck.naechster_frame();
        }
    }

    /// Der Trim.
    #[inline]
    pub(super) fn kb_trim(&mut self, i: usize, n: usize) {
        let kb = &mut self.kanalblock;
        mal_glaetter(&mut self.trim[i], &mut kb.l[..n], &mut kb.r[..n]);
    }

    /// Die drei Bandfaktoren, die Blende und der Isolator: Gerechnet wird er immer, die Blende wählt.
    #[inline]
    pub(super) fn kb_isolator(&mut self, i: usize, n: usize) {
        let kb = &mut self.kanalblock;
        let (l, r) = (&mut kb.l[..n], &mut kb.r[..n]);
        let [eq_links, eq_rechts] = &mut self.eq[i];
        let [g_tief, g_mitte, g_hoch] = &mut self.eq_gain[i];
        let eq_blende = &mut self.eq_blende[i];
        // Erst die Faktoren und die Blende jedes Frames - fest, wo die Glätter stehen. Je Frame zieht die Mischschleife
        // die drei Bänder, setzt das Ziel der Blende aus ihnen und zieht die Blende; dieselben Schritte hier.
        let (fest_g, fest_b) =
            if g_tief.fest().is_some() && g_mitte.fest().is_some() && g_hoch.fest().is_some() {
                let g = [
                    g_tief.konstant().unwrap_or(1.0),
                    g_mitte.konstant().unwrap_or(1.0),
                    g_hoch.konstant().unwrap_or(1.0),
                ];
                let neutral = g[0] == 1.0 && g[1] == 1.0 && g[2] == 1.0;
                eq_blende.setze_ziel(if neutral { 0.0 } else { 1.0 });
                let b = eq_blende.konstant();
                if b.is_none() {
                    for blende in kb.blende[..n].iter_mut() {
                        *blende = eq_blende.naechstes();
                    }
                }
                (Some(g), b)
            } else {
                for (g, blende) in kb.baender[..n].iter_mut().zip(kb.blende[..n].iter_mut()) {
                    let t = g_tief.naechstes();
                    let m = g_mitte.naechstes();
                    let h = g_hoch.naechstes();
                    let neutral = t == 1.0 && m == 1.0 && h == 1.0;
                    eq_blende.setze_ziel(if neutral { 0.0 } else { 1.0 });
                    *blende = eq_blende.naechstes();
                    *g = [t, m, h];
                }
                (None, None)
            };
        // Dann der Isolator. Steht die Blende auf null, braucht niemand seinen Ausgang: nur die Zustände.
        let faktoren = match fest_g {
            _ if fest_b.is_some_and(|b| b <= 0.0) => Bandfaktoren::Ohne,
            Some(g) => Bandfaktoren::Fest(g),
            None => Bandfaktoren::JeFrame(&kb.baender[..n]),
        };
        #[cfg(test)]
        if self.kanalblock_mutant & 1 != 0 && matches!(faktoren, Bandfaktoren::Ohne) {
            return;
        }
        if !Isolator::block_stereo(
            eq_links,
            eq_rechts,
            l,
            r,
            faktoren,
            &mut kb.iso_l[..n],
            &mut kb.iso_r[..n],
        ) {
            // Ein Trennwechsel blendet (eine Seite oder beide): Frame für Frame über den Einzelschritt.
            for j in 0..n {
                let g = fest_g.unwrap_or(kb.baender[j]);
                (kb.iso_l[j], kb.iso_r[j]) =
                    Isolator::schritt_stereo(eq_links, eq_rechts, l[j], r[j], g[0], g[1], g[2]);
            }
        }
        // Zuletzt die Wahl, Frame für Frame wie in der Mischschleife: bei 0 der Eingang, bei 1 die Weiche.
        let waehle = |b: f32, roh: (f32, f32), iso: (f32, f32)| -> (f32, f32) {
            if b <= 0.0 {
                roh
            } else if b >= 1.0 {
                iso
            } else {
                (roh.0 + (iso.0 - roh.0) * b, roh.1 + (iso.1 - roh.1) * b)
            }
        };
        match fest_b {
            Some(b) if b <= 0.0 => {}
            Some(b) if b >= 1.0 => {
                l.copy_from_slice(&kb.iso_l[..n]);
                r.copy_from_slice(&kb.iso_r[..n]);
            }
            _ => {
                for j in 0..n {
                    let b = fest_b.unwrap_or(kb.blende[j]);
                    (l[j], r[j]) = waehle(b, (l[j], r[j]), (kb.iso_l[j], kb.iso_r[j]));
                }
            }
        }
    }

    /// Der Filter: in der Mittelstellung ein Zug, sonst Frame für Frame. Dahinter liegt der Abgriff `vor_kanalfx`.
    #[inline]
    pub(super) fn kb_filter(&mut self, i: usize, n: usize) {
        let kb = &mut self.kanalblock;
        let (l, r) = (&mut kb.l[..n], &mut kb.r[..n]);
        if !self.filter[i].durchlass_block(n) {
            for (a, b) in l.iter_mut().zip(r.iter_mut()) {
                (*a, *b) = self.filter[i].schritt(*a, *b);
            }
        }
        #[cfg(test)]
        if let Some(rekorder) = self.abgriff.as_deref_mut() {
            for (&a, &b) in l.iter().zip(r.iter()) {
                rekorder.nimm(super::Abgriffstelle::VorKanalfx, i, a, b);
            }
        }
    }

    /// Insert-Slot und Effektfolge: umgangen und ausgeklungen nicht gerufen.
    #[inline]
    pub(super) fn kb_insert(&mut self, i: usize, n: usize) {
        let kb = &mut self.kanalblock;
        let (l, r) = (&mut kb.l[..n], &mut kb.r[..n]);
        if !self.kanalfx[i].durchlass() {
            for (a, b) in l.iter_mut().zip(r.iter_mut()) {
                (*a, *b) = self.kanalfx[i].schritt(*a, *b);
            }
        }
        if !self.effektfolgen[i].durchlass() {
            for (a, b) in l.iter_mut().zip(r.iter_mut()) {
                (*a, *b) = self.effektfolgen[i].schritt(*a, *b);
            }
        }
    }

    /// Der Pegel vor dem Fader und an derselben Stelle der Cue-Abgriff.
    #[inline]
    pub(super) fn kb_pegel_vor(
        &mut self,
        i: usize,
        n: usize,
        cue: bool,
        vor_fader: &mut Blockpegel,
    ) {
        let kb = &mut self.kanalblock;
        let (l, r) = (&kb.l[..n], &kb.r[..n]);
        pegel(vor_fader, i, l, r);
        if cue && self.pfl[i] {
            let vor = kb.vor.get_mut(i * TEIL..i * TEIL + n).unwrap_or_default();
            for ((v, &a), &b) in vor.iter_mut().zip(l.iter()).zip(r.iter()) {
                *v = [a, b];
            }
        }
    }

    /// Der Kanalfader.
    #[inline]
    pub(super) fn kb_fader(&mut self, i: usize, n: usize) {
        let kb = &mut self.kanalblock;
        mal_glaetter(&mut self.fader[i], &mut kb.l[..n], &mut kb.r[..n]);
    }

    /// Der Pegel hinter dem Fader.
    #[inline]
    pub(super) fn kb_pegel_nach(&mut self, i: usize, n: usize, nach_fader: &mut Blockpegel) {
        let kb = &self.kanalblock;
        pegel(nach_fader, i, &kb.l[..n], &kb.r[..n]);
    }

    /// Crossfader und Send: die Summanden der Mischschleife. Dahinter liegt der Abgriff `nach_fader`.
    #[inline]
    pub(super) fn kb_summanden(&mut self, i: usize, n: usize) {
        let kb = &mut self.kanalblock;
        let x_fest = self.xfade[i].konstant();
        let s_fest = self.deck_send[i].konstant();
        let aus = kb.aus.get_mut(i * TEIL..i * TEIL + n).unwrap_or_default();
        for ((o, &a), &b) in aus.iter_mut().zip(kb.l[..n].iter()).zip(kb.r[..n].iter()) {
            let x = match x_fest {
                Some(x) => x,
                None => self.xfade[i].naechstes(),
            };
            let (lx, rx) = (a * x, b * x);
            let s = match s_fest {
                Some(s) => s,
                None => self.deck_send[i].naechstes(),
            };
            *o = [lx, rx, lx * s, rx * s];
            #[cfg(test)]
            if self.kanalblock_mutant & 2 != 0 {
                *o = [lx, rx, a * (x * s), b * (x * s)];
            }
        }
        #[cfg(test)]
        if let Some(rekorder) = self.abgriff.as_deref_mut() {
            for o in aus.iter() {
                rekorder.nimm(super::Abgriffstelle::NachFader, i, o[0], o[1]);
            }
        }
    }
}
