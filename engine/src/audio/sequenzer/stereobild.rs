//! Echtzeit-Zone.
//!
//! Das Stereobild der Spur sitzt hinter ihrem Kanalzug und ihrer Effektfolge, vor ihrem Fader — dieselbe Stelle,
//! an der der kanonische Kanal des Arrangements seine Balance anlegt (`arrangementkanal.rs`, `l * gain *
//! balance.0`). Der Send in das Effektpaar greift dahinter ab: Ein Hall folgt der Stimme, die ihn auslöst.
//!
//! ## Ein Gesetz, nicht zwei
//!
//! Die Breite dreht an der Seite, die ein Klang mitbringt; die Weite gibt einem Klang ohne Seite eine ([`Weite`]).

use super::super::dsp::Glaetter;
use super::weite::Weite;
use super::{MAX_STIMMEN, mono_aus};

/// Wie schnell Pan und Breite ihrem Ziel folgen, in Millisekunden.
///
/// Dieselben zwölf wie der Fader einer Stimme (`TAU_STIMME_MS`) und ihr Send: satt
/// einsetzen, aber nicht knacken.
const TAU_BILD_MS: f32 = 12.0;

/// Die grösste Breite: Die Seite doppelt so laut wie im Original.
pub const BREITE_MAX: f32 = 2.0;

/// Was ein Frame einer gestellten Spur braucht: Breite, Faktor links, Faktor rechts, Weite.
pub type Bildwerte = [f32; 4];

/// Die Werte der Vorgabe — Breite 1, beide Faktoren 1, Weite 0.
const NEUTRAL: Bildwerte = [1.0, 1.0, 1.0, 0.0];

/// Pan, Breite und Weite aller Spuren eines Sequenzers.
#[derive(Debug)]
pub struct Stereobild {
    breite: [Glaetter; MAX_STIMMEN],
    links: [Glaetter; MAX_STIMMEN],
    rechts: [Glaetter; MAX_STIMMEN],
    weite: [Glaetter; MAX_STIMMEN],
    /// Die Leitungen, aus denen die Weite ihre Seite holt.
    kern: Weite,
    /// Wohin die vier Rampen einer Spur laufen.
    ///
    /// Gemerkt, weil [`Glaetter`] sein Ziel nicht herausgibt — dieselbe zweite
    /// Kopie wie `ziel` in `stimmenfx.rs` und `eq_ziel` in `kanalzug.rs`, aus
    /// demselben Grund.
    ziel: [Bildwerte; MAX_STIMMEN],
    /// Ein Bit je Spur, die von der Vorgabe abweicht oder noch zu ihr
    /// zurückfährt. Der eine Vergleich je Spur und Frame.
    gestellt: u64,
}

impl Stereobild {
    /// Alle Spuren in der Mitte, unverbreitert.
    pub fn neu(abtastrate: f32) -> Self {
        Self {
            breite: std::array::from_fn(|_| Glaetter::neu(abtastrate, TAU_BILD_MS, 1.0)),
            links: std::array::from_fn(|_| Glaetter::neu(abtastrate, TAU_BILD_MS, 1.0)),
            rechts: std::array::from_fn(|_| Glaetter::neu(abtastrate, TAU_BILD_MS, 1.0)),
            weite: std::array::from_fn(|_| Glaetter::neu(abtastrate, TAU_BILD_MS, 0.0)),
            kern: Weite::neu(abtastrate),
            ziel: [NEUTRAL; MAX_STIMMEN],
            gestellt: 0,
        }
    }

    /// Stellt den Pan einer Spur, −1 (links) … 0 (Mitte) … +1 (rechts).
    ///
    /// `sofort` setzt ohne Rampe — für eine Spur, die gerade nicht mitläuft: Niemand
    /// zöge ihren Glätter, und die Rampe liefe erst beim nächsten Ton hörbar los.
    pub fn setze_pan(&mut self, spur: usize, pan: f32, sofort: bool) {
        let (Some(ziel), Some(links), Some(rechts)) = (
            self.ziel.get_mut(spur),
            self.links.get_mut(spur),
            self.rechts.get_mut(spur),
        ) else {
            return;
        };
        let (gl, gr) = crate::schnitt::pan_gains(pan);
        ziel[1] = gl;
        ziel[2] = gr;
        if sofort {
            links.setze_sofort(gl);
            rechts.setze_sofort(gr);
        } else {
            links.setze_ziel(gl);
            rechts.setze_ziel(gr);
        }
        self.gestellt |= 1u64 << spur;
    }

    /// Stellt die Breite einer Spur, 0 (mono) … 1 (unberührt) … [`BREITE_MAX`].
    pub fn setze_breite(&mut self, spur: usize, breite: f32, sofort: bool) {
        let (Some(ziel), Some(glaetter)) = (self.ziel.get_mut(spur), self.breite.get_mut(spur))
        else {
            return;
        };
        let b = if breite.is_finite() { breite } else { 1.0 }.clamp(0.0, BREITE_MAX);
        ziel[0] = b;
        if sofort {
            glaetter.setze_sofort(b);
        } else {
            glaetter.setze_ziel(b);
        }
        self.gestellt |= 1u64 << spur;
    }

    /// Stellt die Weite einer Spur, 0 (aus) … 1: Ein Klang mit gleichen Seiten bekommt eine Seite, links plus rechts bleibt
    /// gleich.
    pub fn setze_weite(&mut self, spur: usize, weite: f32, sofort: bool) {
        let (Some(ziel), Some(glaetter)) = (self.ziel.get_mut(spur), self.weite.get_mut(spur))
        else {
            return;
        };
        let w = if weite.is_finite() { weite } else { 0.0 }.clamp(0.0, 1.0);
        ziel[3] = w;
        if sofort {
            glaetter.setze_sofort(w);
        } else {
            glaetter.setze_ziel(w);
        }
        self.gestellt |= 1u64 << spur;
    }

    /// Ob die Weite dieser Spur noch nachklingt: So lange ruht die Spur nicht.
    #[inline]
    pub fn klingt(&self, spur: usize) -> bool {
        self.kern.klingt(spur)
    }

    /// Ob für diese Spur etwas zu rechnen ist.
    #[inline]
    pub fn gestellt(&self, spur: usize) -> bool {
        self.gestellt & 1u64.checked_shl(spur as u32).unwrap_or(0) != 0
    }

    /// Zieht die vier Rampen einer gestellten Spur und gibt ihre Werte.
    ///
    /// Einmal je Frame, auch wenn die Spur gerade schweigt — wie ihr
    /// Fader: Eine Rampe, die nur unter Ton liefe, begänne beim nächsten
    /// Anschlag hörbar von vorn. Steht danach alles exakt auf der Vorgabe,
    /// fällt das Bit, und die Spur kostet wieder nichts.
    #[inline]
    pub fn naechstes(&mut self, spur: usize) -> Bildwerte {
        let (Some(breite), Some(links), Some(rechts), Some(weite), Some(ziel)) = (
            self.breite.get_mut(spur),
            self.links.get_mut(spur),
            self.rechts.get_mut(spur),
            self.weite.get_mut(spur),
            self.ziel.get(spur),
        ) else {
            return NEUTRAL;
        };
        let werte = [
            breite.naechstes(),
            links.naechstes(),
            rechts.naechstes(),
            weite.naechstes(),
        ];
        // Der Glätter rastet auf sein Ziel ein (`dsp/gain.rs`); der Vergleich ist darum exakt.
        if *ziel == NEUTRAL && werte == NEUTRAL {
            self.gestellt &= !(1u64 << spur);
        }
        werte
    }

    /// Legt Breite und Pan an ein Frame.
    ///
    /// Reine Rechnung ohne Zustand. Breite 1 lässt die Seiten unberührt,
    /// Breite 0 gibt auf beiden dieselbe Zahl (die Mitte), und die Faktoren
    /// der Mitte sind exakt 1 — `x * 1.0` ist `x`, auch für `-0.0`.
    #[inline]
    pub fn anwenden(werte: Bildwerte, l: f32, r: f32) -> (f32, f32) {
        let [b, gl, gr, _] = werte;
        let (l, r) = if b == 1.0 {
            (l, r)
        } else {
            let mitte = (l + r) * 0.5;
            if b == 0.0 {
                (mitte, mitte)
            } else {
                let seite = (l - r) * 0.5 * b;
                (mitte + seite, mitte - seite)
            }
        };
        (l * gl, r * gr)
    }

    /// Breite, Pan und Weite an einem Frame der Spur.
    ///
    /// Die Seite der Weite kommt aus der Mitte vor dem Pan und liegt auf beiden Seiten mit demselben Betrag, dem
    /// kleineren der zwei Panfaktoren.
    #[inline]
    pub fn legen(&mut self, spur: usize, werte: Bildwerte, l: f32, r: f32) -> (f32, f32) {
        let (links, rechts) = Self::anwenden(werte, l, r);
        let [_, gl, gr, weite] = werte;
        if weite == 0.0 {
            // Eben zugedreht: Was noch in den Leitungen steht, soll beim nächsten Aufdrehen nicht mitklingen.
            self.kern.leere(spur);
            return (links, rechts);
        }
        let seite = self.kern.seite(spur, mono_aus(l, r)) * weite * gl.min(gr);
        (links + seite, rechts - seite)
    }

    /// Ob die Rampen dieser Spur an ihrem Ziel stehen — für die Mischmaske.
    #[inline]
    pub fn rampen_ruhen(&self, spur: usize) -> bool {
        match (
            self.breite.get(spur),
            self.links.get(spur),
            self.rechts.get(spur),
            self.weite.get(spur),
        ) {
            (Some(b), Some(l), Some(r), Some(w)) => b.ruht() && l.ruht() && r.ruht() && w.ruht(),
            _ => true,
        }
    }

    /// Ob bis zur Ausklanggrenze keine Rampe mehr läuft und keine Weite nachklingt — für
    /// [`super::Sequenzer::ruht`].
    ///
    /// Nur bis zur Grenze, wie bei den Fadern: Eine Spur darüber zieht
    /// niemand, und ein Glätter, den niemand zieht, käme nie an. Darum setzt
    /// [`Self::stimme_weg`] ihre Rampen sofort ans Ziel.
    pub fn ruht_bis(&self, grenze: usize) -> bool {
        if self.kern.klingt_bis(grenze) {
            return false;
        }
        let mut bits = self.gestellt;
        while bits != 0 {
            let i = bits.trailing_zeros() as usize;
            bits &= bits - 1;
            if i < grenze && !self.rampen_ruhen(i) {
                return false;
            }
        }
        true
    }

    /// Eine Spur ist weggenommen worden: Ihre Rampen stehen sofort am Ziel.
    ///
    /// Nicht auf der Vorgabe — Pan, Breite und Weite bleiben Eigenschaften der Spur und gelten
    /// wieder, wenn sie zurückkommt; lädt danach ein anderes Stück, stellt dessen Klangladen
    /// den Platz in die Mitte (`Busse::seq_befehle`).
    pub fn stimme_weg(&mut self, spur: usize) {
        let (Some(breite), Some(links), Some(rechts), Some(weite), Some(ziel)) = (
            self.breite.get_mut(spur),
            self.links.get_mut(spur),
            self.rechts.get_mut(spur),
            self.weite.get_mut(spur),
            self.ziel.get(spur),
        ) else {
            return;
        };
        breite.setze_sofort(ziel[0]);
        links.setze_sofort(ziel[1]);
        rechts.setze_sofort(ziel[2]);
        weite.setze_sofort(ziel[3]);
        if ziel[3] == 0.0 {
            // Ohne Weite zieht niemand mehr an ihren Leitungen; ein Rest darin hielte die Ruhe für immer auf.
            self.kern.leere(spur);
        }
        if *ziel == NEUTRAL {
            self.gestellt &= !(1u64 << spur);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const SR: f32 = 48_000.0;

    /// Die Vorgabe steht nicht in der Maske: Es wird nichts gerechnet.
    #[test]
    fn die_vorgabe_ist_nicht_gestellt() {
        let bild = Stereobild::neu(SR);
        for i in 0..MAX_STIMMEN {
            assert!(!bild.gestellt(i), "Spur {i}");
        }
        assert!(bild.ruht_bis(MAX_STIMMEN));
    }

    /// Pan 0 gibt exakt `(1, 1)` — und ein Signal bleibt Bit für Bit, auch `-0.0`.
    #[test]
    fn die_mitte_aendert_kein_bit() {
        for (l, r) in [(0.25f32, 0.25f32), (-0.0, -0.0), (0.3, -0.7), (1e-30, 3.5)] {
            let (al, ar) = Stereobild::anwenden(NEUTRAL, l, r);
            assert_eq!(al.to_bits(), l.to_bits());
            assert_eq!(ar.to_bits(), r.to_bits());
        }
    }

    /// Dasselbe Gesetz wie der Arrangementkanal: `schnitt::pan_gains`.
    #[test]
    fn der_pan_ist_das_gesetz_des_arrangements() {
        let mut bild = Stereobild::neu(SR);
        for p in [-1.0f32, -0.5, -0.25, 0.25, 0.5, 1.0] {
            bild.setze_pan(3, p, true);
            let [b, gl, gr, _] = bild.naechstes(3);
            let (el, er) = crate::schnitt::pan_gains(p);
            assert_eq!(b, 1.0);
            assert_eq!(
                (gl.to_bits(), gr.to_bits()),
                (el.to_bits(), er.to_bits()),
                "Pan {p}"
            );
        }
        // Ganz links schweigt die rechte Seite exakt.
        bild.setze_pan(3, -1.0, true);
        let (l, r) = Stereobild::anwenden(bild.naechstes(3), 0.5, 0.5);
        assert_eq!((l, r), (0.5, 0.0));
    }

    #[test]
    fn die_breite_dreht_nur_an_der_seite() {
        let (l, r) = (0.8f32, -0.2f32);
        let mitte = (l + r) * 0.5;
        let (ml, mr) = Stereobild::anwenden([0.0, 1.0, 1.0, 0.0], l, r);
        assert_eq!(ml.to_bits(), mr.to_bits(), "Breite 0 ist mono");
        assert_eq!(ml, mitte);
        let (wl, wr) = Stereobild::anwenden([2.0, 1.0, 1.0, 0.0], l, r);
        assert!(
            ((wl - wr) - 2.0 * (l - r)).abs() < 1e-6,
            "die Seite ist doppelt"
        );
        assert!(((wl + wr) * 0.5 - mitte).abs() < 1e-6, "die Mitte bleibt");
        // Eine Monostimme hat keine Seite: Jede Breite lässt sie mono.
        let (xl, xr) = Stereobild::anwenden([2.0, 1.0, 1.0, 0.0], 0.4, 0.4);
        assert_eq!((xl, xr), (0.4, 0.4));
    }

    /// Die Rampe springt nicht, kommt exakt an, und zurück auf der Vorgabe fällt das Bit.
    #[test]
    fn die_rampe_kommt_an_und_gibt_die_spur_wieder_frei() {
        let mut bild = Stereobild::neu(SR);
        bild.setze_pan(0, 1.0, false);
        assert!(bild.gestellt(0));
        let erster = bild.naechstes(0);
        assert!(
            erster[1] < 1.0 && erster[1] > 0.99,
            "kein Sprung: {erster:?}"
        );
        assert!(!bild.ruht_bis(1), "die Rampe laeuft");
        for _ in 0..SR as usize {
            let _ = bild.naechstes(0);
        }
        assert_eq!(
            bild.naechstes(0),
            [1.0, 0.0, 1.0, 0.0],
            "ganz rechts, exakt"
        );
        assert!(bild.ruht_bis(1));
        assert!(bild.gestellt(0), "ein stehender Pan bleibt gestellt");

        bild.setze_pan(0, 0.0, false);
        for _ in 0..SR as usize {
            let _ = bild.naechstes(0);
        }
        assert!(
            !bild.gestellt(0),
            "zurueck in der Mitte kostet die Spur nichts mehr"
        );
    }

    /// Die Falle der weggenommenen Stimme: Eine laufende Rampe, die niemand
    /// mehr zieht, darf die Ruhe nicht für immer verhindern.
    #[test]
    fn eine_weggenommene_spur_haelt_die_ruhe_nicht_auf() {
        let mut bild = Stereobild::neu(SR);
        bild.setze_pan(7, -1.0, false);
        let _ = bild.naechstes(7);
        assert!(
            !bild.ruht_bis(8),
            "Kontrolle: mit laufender Rampe ruht es nicht"
        );
        bild.stimme_weg(7);
        assert!(bild.ruht_bis(8));
        assert_eq!(
            bild.naechstes(7),
            [1.0, 1.0, 0.0, 0.0],
            "und der Pan gilt weiter"
        );
    }

    #[test]
    fn die_weite_laesst_links_plus_rechts_stehen() {
        let mut saat = 3u32;
        let mut ton = move || {
            saat = saat.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            saat as f32 / u32::MAX as f32 - 0.5
        };
        for (pan, breite) in [(0.0f32, 1.0f32), (0.4, 1.0), (-0.7, 0.5), (1.0, 1.0)] {
            let mut bild = Stereobild::neu(SR);
            bild.setze_pan(2, pan, true);
            bild.setze_breite(2, breite, true);
            bild.setze_weite(2, 0.8, true);
            let mut seite = 0.0f32;
            for _ in 0..9_600 {
                let x = ton();
                let werte = bild.naechstes(2);
                let (l, r) = bild.legen(2, werte, x, x);
                let (ol, or) = Stereobild::anwenden(werte, x, x);
                assert!(
                    ((l + r) - (ol + or)).abs() < 1.0e-6,
                    "Pan {pan}: Mono ändert sich"
                );
                seite = seite.max(((l - r) - (ol - or)).abs());
            }
            if pan.abs() == 1.0 {
                assert_eq!(seite, 0.0, "ganz außen ein Punkt");
            } else {
                assert!(seite > 0.05, "Kontrolle: Pan {pan} geht auf ({seite})");
            }
        }
    }

    #[test]
    fn eine_geschlossene_weite_ist_wieder_die_vorgabe() {
        let mut bild = Stereobild::neu(SR);
        bild.setze_weite(4, 0.6, false);
        for n in 0..4_800 {
            let werte = bild.naechstes(4);
            let _ = bild.legen(4, werte, if n < 100 { 0.5 } else { 0.0 }, 0.0);
        }
        assert!(
            bild.klingt(4) && !bild.ruht_bis(5),
            "Kontrolle: die Fahne läuft"
        );
        assert!(bild.ruht_bis(4), "die Spuren davor geht sie nichts an");
        bild.setze_weite(4, 0.0, false);
        let mut frames = 0;
        while bild.gestellt(4) {
            let werte = bild.naechstes(4);
            let _ = bild.legen(4, werte, 0.25, 0.25);
            frames += 1;
            assert!(frames < SR as usize, "die Rampe kommt nicht an");
        }
        assert!(!bild.klingt(4) && bild.ruht_bis(5));
        let (l, r) = bild.legen(4, NEUTRAL, 0.25, 0.25);
        assert_eq!(
            (l.to_bits(), r.to_bits()),
            (0.25f32.to_bits(), 0.25f32.to_bits())
        );
        // Mitten im Schließen weggenommen: Niemand zieht mehr an der Rampe, und die Ruhe kommt trotzdem.
        bild.setze_weite(4, 1.0, true);
        let werte = bild.naechstes(4);
        let _ = bild.legen(4, werte, 0.5, 0.5);
        bild.setze_weite(4, 0.0, false);
        bild.stimme_weg(4);
        assert!(!bild.klingt(4) && bild.ruht_bis(5));
    }

    /// Unsinn stürzt nicht und stellt nichts Schiefes: NaN ist die Vorgabe, die
    /// Breite ist geklemmt, eine Spur jenseits der Decke wird übergangen.
    #[test]
    fn unsinn_wird_abgefangen() {
        let mut bild = Stereobild::neu(SR);
        bild.setze_pan(1, f32::NAN, true);
        bild.setze_breite(1, f32::INFINITY, true);
        assert_eq!(bild.naechstes(1), NEUTRAL);
        bild.setze_breite(1, 7.0, true);
        assert_eq!(bild.naechstes(1)[0], BREITE_MAX);
        bild.setze_pan(MAX_STIMMEN + 3, 1.0, true);
        bild.setze_breite(MAX_STIMMEN + 3, 0.0, true);
        bild.setze_weite(MAX_STIMMEN + 3, 1.0, true);
        bild.setze_weite(1, f32::NAN, true);
        assert_eq!(bild.naechstes(1)[3], 0.0);
        assert!(!bild.gestellt(MAX_STIMMEN + 3));
        assert_eq!(bild.naechstes(MAX_STIMMEN + 3), NEUTRAL);
        bild.stimme_weg(MAX_STIMMEN + 3);
    }
}
