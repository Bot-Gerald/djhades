//! Drei-Band-Isolator mit echtem Kill.
//!
//! Echtzeit-Zone.
//!
//! Warum kein gewöhnlicher EQ aus Kuhschwanz und Glocke? Weil der kein Kill
//! kann. Ein Shelving-Filter mit Verstärkung null hat keine gültigen Koeffizienten
//! — je nach Formel kommt Totalstille oder `NaN` heraus, nicht ein stummes Band.

use super::gain::Glaetter;
use super::svf::{KoeffPaar, Svf, SvfKoeffizienten, SvfPaar};

/// Untere Trennfrequenz: Bass gegen Mitten — die Vorgabe.
pub const TRENNUNG_1_HZ: f32 = 250.0;

/// Obere Trennfrequenz: Mitten gegen Höhen — die Vorgabe.
///
/// Einstellbar, aus demselben Grund wie [`TRENNUNG_1_HZ`].
pub const TRENNUNG_2_HZ: f32 = 2500.0;

/// Zeitkonstante der Blende beim Wechsel einer Trennfrequenz.
///
/// Dieselben zehn Millisekunden, mit denen `dsp/sweep.rs` seinen Typwechsel
/// einfährt.
const TAU_BLENDE_MS: f32 = 10.0;

/// Butterworth. Zwei davon kaskadiert ergeben Linkwitz-Riley vierter Ordnung.
const Q: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// Höchste Anhebung eines Bandes in Dezibel — die Vorgabe.
pub const MAX_BOOST_DB: f32 = 6.0;

/// Tiefste Absenkung im weichen Modus — die Vorgabe.
///
/// Entspricht der Kurve verbreiteter Club-Mixer. Einstellbar, aus demselben Grund wie
/// [`MAX_BOOST_DB`].
pub const MIN_EQ_DB: f32 = -26.0;

/// Welches der drei Bänder gemeint ist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Band {
    Tief,
    Mitte,
    Hoch,
}

impl Band {
    /// Index in Feldern der Länge 3.
    #[inline]
    pub fn index(self) -> usize {
        match self {
            Band::Tief => 0,
            Band::Mitte => 1,
            Band::Hoch => 2,
        }
    }

    /// Alle drei, zum Durchlaufen. Nur im Test gebraucht — der Mixer spricht die Bänder
    /// einzeln an.
    #[cfg(test)]
    pub fn alle() -> [Band; 3] {
        [Band::Tief, Band::Mitte, Band::Hoch]
    }
}

/// Die neun Filter eines Kanals samt ihren fünf Koeffizientensätzen.
///
/// Ein eigener Typ, weil beim Wechsel einer Trennfrequenz zwei davon
/// nebeneinander laufen: der alte, der ausgeblendet wird, und der neue, der
/// einfährt.
///
/// Je Weichenstufe ein Paar aus Tiefpass und Hochpass: `s1a` sind
/// `lp1a`/`hp1a`, `s1b` sind `lp1b`/`hp1b`, `s2a` und `s2b` dasselbe für die zweite
/// Weiche; `k1` und `k2` ihre Koeffizienten nebeneinander.
#[derive(Debug, Clone, Copy)]
struct Kern {
    // Erste Weiche, je zwei Stufen: (Tiefpass, Hochpass).
    s1a: SvfPaar,
    s1b: SvfPaar,
    // Zweite Weiche, auf dem oberen Rest.
    s2a: SvfPaar,
    s2b: SvfPaar,
    /// Die Phasenkorrektur auf dem Bassband.
    ap2: Svf,

    /// (`c_lp1`, `c_hp1`) nebeneinander.
    k1: KoeffPaar,
    /// (`c_lp2`, `c_hp2`) nebeneinander.
    k2: KoeffPaar,
    c_ap2: SvfKoeffizienten,
}

impl Kern {
    fn neu(abtastrate: f32, tief_hz: f32, hoch_hz: f32) -> Self {
        Self {
            s1a: SvfPaar::default(),
            s1b: SvfPaar::default(),
            s2a: SvfPaar::default(),
            s2b: SvfPaar::default(),
            ap2: Svf::neu(),
            k1: KoeffPaar::aus(
                &SvfKoeffizienten::tiefpass(abtastrate, tief_hz, Q),
                &SvfKoeffizienten::hochpass(abtastrate, tief_hz, Q),
            ),
            k2: KoeffPaar::aus(
                &SvfKoeffizienten::tiefpass(abtastrate, hoch_hz, Q),
                &SvfKoeffizienten::hochpass(abtastrate, hoch_hz, Q),
            ),
            c_ap2: SvfKoeffizienten::allpass(abtastrate, hoch_hz, Q),
        }
    }

    /// Rechnet die fünf Koeffizientensätze neu. Der Filterzustand bleibt,
    /// wo er ist — er wird nicht geleert.
    ///
    /// Fünf `tan()`, und zwar je Befehl einmal, nicht je Sample.
    fn setze_trennung(&mut self, abtastrate: f32, tief_hz: f32, hoch_hz: f32) {
        self.k1 = KoeffPaar::aus(
            &SvfKoeffizienten::tiefpass(abtastrate, tief_hz, Q),
            &SvfKoeffizienten::hochpass(abtastrate, tief_hz, Q),
        );
        self.k2 = KoeffPaar::aus(
            &SvfKoeffizienten::tiefpass(abtastrate, hoch_hz, Q),
            &SvfKoeffizienten::hochpass(abtastrate, hoch_hz, Q),
        );
        self.c_ap2 = SvfKoeffizienten::allpass(abtastrate, hoch_hz, Q);
    }

    /// Ein Sample durch alle drei Bänder und wieder zusammen.
    ///
    /// Die Gains kommen bereits gerampt herein — im Callback wird nichts umgerechnet
    /// und nichts gesprungen.
    #[inline]
    fn schritt(&mut self, x: f32, g_tief: f32, g_mitte: f32, g_hoch: f32) -> f32 {
        // Erste Weiche.
        let l1 = self
            .s1b
            .schritt_a(self.s1a.schritt_a(x, &self.k1), &self.k1);
        let h1 = self
            .s1b
            .schritt_b(self.s1a.schritt_b(x, &self.k1), &self.k1);

        // Das Bassband hat nur eine Weiche durchlaufen, die anderen beiden gleich zwei.
        // Der Allpass holt die fehlende Phasendrehung nach — ohne ihn bliebe bei 250 Hz
        // eine Delle von 0,086 dB stehen.
        let tief = self.ap2.schritt(l1, &self.c_ap2);

        // Zweite Weiche auf dem Rest.
        let mitte = self
            .s2b
            .schritt_a(self.s2a.schritt_a(h1, &self.k2), &self.k2);
        let hoch = self
            .s2b
            .schritt_b(self.s2a.schritt_b(h1, &self.k2), &self.k2);

        g_tief * tief + g_mitte * mitte + g_hoch * hoch
    }

    #[inline(always)]
    fn schritt_stereo(
        links: &mut Self,
        rechts: &mut Self,
        x_l: f32,
        x_r: f32,
        g_tief: f32,
        g_mitte: f32,
        g_hoch: f32,
    ) -> (f32, f32) {
        // Der Ausgang einer Stufe ist ohne Umordnen der Eingang der naechsten.
        let [l1a_l, h1a_l, l1a_r, h1a_r] = SvfPaar::schritt_stereo(
            &mut links.s1a,
            &mut rechts.s1a,
            &links.k1,
            &rechts.k1,
            [x_l, x_l, x_r, x_r],
        );
        let [l1_l, h1_l, l1_r, h1_r] = SvfPaar::schritt_stereo(
            &mut links.s1b,
            &mut rechts.s1b,
            &links.k1,
            &rechts.k1,
            [l1a_l, h1a_l, l1a_r, h1a_r],
        );
        let (tief_l, tief_r) = Svf::schritt_stereo(
            &mut links.ap2,
            &mut rechts.ap2,
            l1_l,
            l1_r,
            &links.c_ap2,
            &rechts.c_ap2,
        );
        let [l2a_l, h2a_l, l2a_r, h2a_r] = SvfPaar::schritt_stereo(
            &mut links.s2a,
            &mut rechts.s2a,
            &links.k2,
            &rechts.k2,
            [h1_l, h1_l, h1_r, h1_r],
        );
        let [mitte_l, hoch_l, mitte_r, hoch_r] = SvfPaar::schritt_stereo(
            &mut links.s2b,
            &mut rechts.s2b,
            &links.k2,
            &rechts.k2,
            [l2a_l, h2a_l, l2a_r, h2a_r],
        );
        (
            g_tief * tief_l + g_mitte * mitte_l + g_hoch * hoch_l,
            g_tief * tief_r + g_mitte * mitte_r + g_hoch * hoch_r,
        )
    }

    /// Ein Block durch beide Kanäle: Frame für Frame genau [`Kern::schritt_stereo`] — dieselben Lanes, dieselben
    /// Stufen, dieselbe Mischung der Bänder —, nur bleiben Zustände und Koeffizienten über den Block in Registern
    /// ([`super::svf::Lanes4`]). `faktoren` sagt, ob und womit der Ausgang gemischt wird; bei [`Bandfaktoren::Ohne`]
    /// werden nur die Zustände fortgeschrieben (der Aufrufer braucht den Ausgang nicht: Die Blende des Isolators steht auf
    /// null). Gerechnet werden so viele Frames, wie `x_l`, `x_r` und — wo es sie gibt — Ausgang und Faktoren gemeinsam
    /// haben.
    #[cfg(target_arch = "x86_64")]
    #[inline]
    fn block_stereo(
        links: &mut Self,
        rechts: &mut Self,
        x_l: &[f32],
        x_r: &[f32],
        faktoren: Bandfaktoren<'_>,
        aus_l: &mut [f32],
        aus_r: &mut [f32],
    ) {
        use super::svf::Lanes4;
        use std::arch::x86_64::{
            __m128, _mm_add_ps, _mm_and_ps, _mm_castsi128_ps, _mm_cvtss_f32, _mm_movehl_ps,
            _mm_mul_ps, _mm_set1_ps, _mm_setr_epi32, _mm_setr_ps, _mm_shuffle_ps,
        };
        let mut s1a = Lanes4::paar(&links.s1a, &rechts.s1a, &links.k1, &rechts.k1);
        let mut s1b = Lanes4::paar(&links.s1b, &rechts.s1b, &links.k1, &rechts.k1);
        let mut s2a = Lanes4::paar(&links.s2a, &rechts.s2a, &links.k2, &rechts.k2);
        let mut s2b = Lanes4::paar(&links.s2b, &rechts.s2b, &links.k2, &rechts.k2);
        let mut ap = Lanes4::allpass(&links.ap2, &rechts.ap2, &links.c_ap2, &rechts.c_ap2);
        // SAFETY: SSE und SSE2 gehoeren zur x86_64-Basis; reine Registerrechnung (Maske, Umordnen, Grundrechnen), kein
        // Speicherzugriff ueber Zeiger. Gelesen und geschrieben wird nur ueber Slices mit Grenzpruefung (`zip`).
        unsafe {
            // Lanes 0 und 2 (L, R) des Tiefpassausgangs gehen in den Allpass, 1 und 3 bleiben null.
            let maske = _mm_castsi128_ps(_mm_setr_epi32(-1, 0, -1, 0));
            // Eine Stufe der Weiche je Frame; der Ausgang ist [Tief des Allpasses, (Mitte, Hoch) der zweiten Weiche].
            let mut frame = |xl: f32, xr: f32| {
                let v0 = _mm_setr_ps(xl, xl, xr, xr);
                // [l1a_l, h1a_l, l1a_r, h1a_r] -> [l1_l, h1_l, l1_r, h1_r]
                let y1b = s1b.schritt(s1a.schritt(v0));
                // [tief_l, 0, tief_r, 0]
                let tief = ap.schritt(_mm_and_ps(y1b, maske));
                // [h1_l, h1_l, h1_r, h1_r] -> [mitte_l, hoch_l, mitte_r, hoch_r]
                let h = _mm_shuffle_ps::<0b11_11_01_01>(y1b, y1b);
                let mitte_hoch = s2b.schritt(s2a.schritt(h));
                (tief, mitte_hoch)
            };
            let mische = |tief: __m128, mitte_hoch: __m128, g: [f32; 3]| -> (f32, f32) {
                // g_tief * tief + g_mitte * mitte + g_hoch * hoch, in dieser Klammerung je Kanal (Lanes 0 und 2).
                let hoch = _mm_shuffle_ps::<0b11_11_01_01>(mitte_hoch, mitte_hoch);
                let aus = _mm_add_ps(
                    _mm_add_ps(
                        _mm_mul_ps(_mm_set1_ps(g[0]), tief),
                        _mm_mul_ps(_mm_set1_ps(g[1]), mitte_hoch),
                    ),
                    _mm_mul_ps(_mm_set1_ps(g[2]), hoch),
                );
                (_mm_cvtss_f32(aus), _mm_cvtss_f32(_mm_movehl_ps(aus, aus)))
            };
            match faktoren {
                Bandfaktoren::Ohne => {
                    for (&xl, &xr) in x_l.iter().zip(x_r) {
                        let _ = frame(xl, xr);
                    }
                }
                Bandfaktoren::Fest(g) => {
                    for (((&xl, &xr), al), ar) in x_l.iter().zip(x_r).zip(aus_l).zip(aus_r) {
                        let (tief, mitte_hoch) = frame(xl, xr);
                        (*al, *ar) = mische(tief, mitte_hoch, g);
                    }
                }
                Bandfaktoren::JeFrame(je) => {
                    for ((((&xl, &xr), al), ar), &g) in
                        x_l.iter().zip(x_r).zip(aus_l).zip(aus_r).zip(je)
                    {
                        let (tief, mitte_hoch) = frame(xl, xr);
                        (*al, *ar) = mische(tief, mitte_hoch, g);
                    }
                }
            }
        }
        s1a.paar_zurueck(&mut links.s1a, &mut rechts.s1a);
        s1b.paar_zurueck(&mut links.s1b, &mut rechts.s1b);
        s2a.paar_zurueck(&mut links.s2a, &mut rechts.s2a);
        s2b.paar_zurueck(&mut links.s2b, &mut rechts.s2b);
        ap.allpass_zurueck(&mut links.ap2, &mut rechts.ap2);
    }

    /// Dasselbe ohne x86_64: Frame für Frame [`Kern::schritt_stereo`].
    #[cfg(not(target_arch = "x86_64"))]
    #[inline]
    fn block_stereo(
        links: &mut Self,
        rechts: &mut Self,
        x_l: &[f32],
        x_r: &[f32],
        faktoren: Bandfaktoren<'_>,
        aus_l: &mut [f32],
        aus_r: &mut [f32],
    ) {
        match faktoren {
            Bandfaktoren::Ohne => {
                for (&xl, &xr) in x_l.iter().zip(x_r) {
                    let _ = Self::schritt_stereo(links, rechts, xl, xr, 1.0, 1.0, 1.0);
                }
            }
            Bandfaktoren::Fest(g) => {
                for (((&xl, &xr), al), ar) in x_l.iter().zip(x_r).zip(aus_l).zip(aus_r) {
                    (*al, *ar) = Self::schritt_stereo(links, rechts, xl, xr, g[0], g[1], g[2]);
                }
            }
            Bandfaktoren::JeFrame(je) => {
                for ((((&xl, &xr), al), ar), &g) in
                    x_l.iter().zip(x_r).zip(aus_l).zip(aus_r).zip(je)
                {
                    (*al, *ar) = Self::schritt_stereo(links, rechts, xl, xr, g[0], g[1], g[2]);
                }
            }
        }
    }

    /// Ob alle neun Filter ausgeklungen sind.
    fn ruht(&self) -> bool {
        self.s1a.ist_still()
            && self.s1b.ist_still()
            && self.s2a.ist_still()
            && self.s2b.ist_still()
            && self.ap2.ist_still()
    }

    /// Leert alle neun Filter.
    fn leere(&mut self) {
        for paar in [&mut self.s1a, &mut self.s1b, &mut self.s2a, &mut self.s2b] {
            *paar = SvfPaar::default();
        }
        self.ap2.zuruecksetzen();
    }

    /// Räumt Denormals aus allen neun Zuständen.
    #[inline]
    fn saeubere(&mut self) {
        for paar in [&mut self.s1a, &mut self.s1b, &mut self.s2a, &mut self.s2b] {
            paar.saeubere();
        }
        self.ap2.saeubere();
    }
}

/// Klemmt ein Paar Trennfrequenzen auf das, was ein Filter tragen kann.
///
/// Die eigentlichen Bedienbereiche (80…500 und 1500…8000 Hz) prüft der
/// Steuerpfad in `server/ws.rs` und weist ab, was daneben liegt. Hier steht
/// nur die harte Grenze: Ein `tan()` jenseits von Nyquist entgleist, und ein
/// `NaN` aus einem verirrten Befehl vergiftete den ganzen Kanal.
fn haltbar(abtastrate: f32, tief_hz: f32, hoch_hz: f32) -> (f32, f32) {
    let obergrenze = (abtastrate * 0.45).max(40.0);
    let tief = if tief_hz.is_finite() {
        tief_hz.clamp(20.0, obergrenze)
    } else {
        TRENNUNG_1_HZ
    };
    let hoch = if hoch_hz.is_finite() {
        hoch_hz.clamp(20.0, obergrenze)
    } else {
        TRENNUNG_2_HZ
    };
    // Eine obere Trennung unter der unteren wäre keine Weiche mehr, sondern
    // ein Mittenband mit negativer Breite.
    (tief, hoch.max(tief * 1.05))
}

/// Womit [`Isolator::block_stereo`] die drei Bänder je Frame wieder zusammenmischt.
#[derive(Debug, Clone, Copy)]
pub enum Bandfaktoren<'a> {
    /// Gar nicht: Nur die Zustände laufen weiter. Der Aufrufer braucht den Ausgang nicht — die Blende des Isolators
    /// steht auf null, und der Eingang geht bitgleich an der Weiche vorbei.
    Ohne,
    /// Mit denselben drei Faktoren (tief, mitte, hoch) in jedem Frame: Die Glätter der Bänder stehen.
    Fest([f32; 3]),
    /// Mit drei Faktoren je Frame.
    JeFrame(&'a [[f32; 3]]),
}

/// Ein Drei-Band-Isolator für einen Kanal.
///
/// Zwei davon je Deck, für links und rechts. Der Zustand darf nicht geteilt
/// werden — sonst überspricht ein Kanal in den anderen.
#[derive(Debug, Clone)]
pub struct Isolator {
    /// Der Kern, der zählt.
    jetzt: Kern,
    /// Der Kern von vor dem letzten Wechsel. Er läuft nur mit, solange
    /// geblendet wird — danach kostet er kein einziges Sample.
    vorher: Kern,
    /// 0 = ganz der alte Kern, 1 = ganz der neue.
    blende: Glaetter,
    /// Ob `vorher` überhaupt noch mitgerechnet wird.
    blendet: bool,
    abtastrate: f32,
    tief_hz: f32,
    hoch_hz: f32,
    /// Nur Tests: `ruht()` fragt die Überblendung nicht.
    #[cfg(test)]
    pub(crate) ruht_ohne_blende: bool,
}

impl Isolator {
    pub fn neu(abtastrate: f32) -> Self {
        let kern = Kern::neu(abtastrate, TRENNUNG_1_HZ, TRENNUNG_2_HZ);
        Self {
            jetzt: kern,
            vorher: kern,
            blende: Glaetter::neu(abtastrate, TAU_BLENDE_MS, 1.0),
            blendet: false,
            abtastrate,
            tief_hz: TRENNUNG_1_HZ,
            hoch_hz: TRENNUNG_2_HZ,
            #[cfg(test)]
            ruht_ohne_blende: false,
        }
    }

    /// Setzt beide Trennfrequenzen.
    ///
    /// Ein bloßer Tausch der Koeffizienten wäre ein Sprung mitten im Signal, darum wird
    /// überblendet. Die Frequenz wird nicht gerampt: Ein gleitender Übergang führte die
    /// Trennstelle hörbar durch den Bereich dazwischen.
    pub fn setze_trennung(&mut self, tief_hz: f32, hoch_hz: f32) {
        let (tief, hoch) = haltbar(self.abtastrate, tief_hz, hoch_hz);
        // Ein Befehl, der nichts ändert, darf auch nichts blenden: Die Oberfläche schickt
        // beim Verbinden für jedes Deck den geltenden Wert, und das ist meistens der, der
        // schon steht.
        if (tief - self.tief_hz).abs() < 0.01 && (hoch - self.hoch_hz).abs() < 0.01 {
            return;
        }
        self.tief_hz = tief;
        self.hoch_hz = hoch;
        self.vorher = self.jetzt;
        self.jetzt.setze_trennung(self.abtastrate, tief, hoch);
        self.blende.setze_sofort(0.0);
        self.blende.setze_ziel(1.0);
        self.blendet = true;
    }

    /// Ein Sample durch alle drei Bänder und wieder zusammen.
    ///
    /// Die Gains kommen bereits gerampt herein — im Callback wird nichts umgerechnet
    /// und nichts gesprungen.
    #[inline]
    pub fn schritt(&mut self, x: f32, g_tief: f32, g_mitte: f32, g_hoch: f32) -> f32 {
        let neu = self.jetzt.schritt(x, g_tief, g_mitte, g_hoch);
        if !self.blendet {
            return neu;
        }
        let alt = self.vorher.schritt(x, g_tief, g_mitte, g_hoch);
        let b = self.blende.naechstes();
        // Der Glätter rastet auf sein Ziel ein, sobald der Rest unhörbar
        // ist (`dsp/gain.rs`). Genau dann ist `b` exakt 1,0, der Ausgang also
        // exakt der neue Kern — und der alte darf aufhören zu rechnen.
        if self.blende.ruht() {
            self.blendet = false;
        }
        alt + (neu - alt) * b
    }

    #[inline]
    pub fn schritt_stereo(
        links: &mut Self,
        rechts: &mut Self,
        x_l: f32,
        x_r: f32,
        g_tief: f32,
        g_mitte: f32,
        g_hoch: f32,
    ) -> (f32, f32) {
        // Einseitige Trennwechsel gehen den Einzelkanalweg.
        if links.blendet != rechts.blendet {
            return (
                links.schritt(x_l, g_tief, g_mitte, g_hoch),
                rechts.schritt(x_r, g_tief, g_mitte, g_hoch),
            );
        }
        let (neu_l, neu_r) = Kern::schritt_stereo(
            &mut links.jetzt,
            &mut rechts.jetzt,
            x_l,
            x_r,
            g_tief,
            g_mitte,
            g_hoch,
        );
        if !links.blendet {
            return (neu_l, neu_r);
        }
        let (alt_l, alt_r) = Kern::schritt_stereo(
            &mut links.vorher,
            &mut rechts.vorher,
            x_l,
            x_r,
            g_tief,
            g_mitte,
            g_hoch,
        );
        let b_l = links.blende.naechstes();
        let b_r = rechts.blende.naechstes();
        if links.blende.ruht() {
            links.blendet = false;
        }
        if rechts.blende.ruht() {
            rechts.blendet = false;
        }
        (alt_l + (neu_l - alt_l) * b_l, alt_r + (neu_r - alt_r) * b_r)
    }

    /// Ein Block durch beide Kanäle: Frame für Frame dasselbe wie [`Isolator::schritt_stereo`] — dieselben Zustände
    /// danach, derselbe Ausgang —, mit Zuständen und Koeffizienten in Registern statt je Frame aus dem Speicher. Gilt
    /// nur, solange keine Seite einen Wechsel der Trennfrequenzen überblendet: Dann gibt es `false` zurück, ändert
    /// nichts, und der Aufrufer rechnet Frame für Frame.
    ///
    /// Callback: keine Allokation, kein Lock, kein Panic — Slices mit `zip`, Register, ein Rückschreiben je Block.
    #[inline]
    pub fn block_stereo(
        links: &mut Self,
        rechts: &mut Self,
        x_l: &[f32],
        x_r: &[f32],
        faktoren: Bandfaktoren<'_>,
        aus_l: &mut [f32],
        aus_r: &mut [f32],
    ) -> bool {
        if links.blendet || rechts.blendet {
            return false;
        }
        Kern::block_stereo(
            &mut links.jetzt,
            &mut rechts.jetzt,
            x_l,
            x_r,
            faktoren,
            aus_l,
            aus_r,
        );
        true
    }

    /// Ob alle Filter ausgeklungen sind.
    ///
    /// Wird gebraucht, damit das Rendern nicht abgekürzt wird, solange der
    /// EQ noch etwas ausgibt. Sonst schneidet ein `fill(0.0)` den Ausklang ab
    /// — genau der Knackser, den man beim Stoppen eines Decks hört.
    pub fn ruht(&self) -> bool {
        #[cfg(test)]
        if self.ruht_ohne_blende {
            return self.jetzt.ruht() && (!self.blendet || self.vorher.ruht());
        }
        !self.blendet && self.jetzt.ruht()
    }

    /// Leert alle Filter: für einen Aufrufer, der die Weiche eine Weile übersprungen hat und sie neu einblendet. Was noch
    /// in ihnen steht, gehört zu einem Ton von vorhin. Callback-fest: Zuweisungen.
    pub fn leere(&mut self) {
        self.jetzt.leere();
        self.blendet = false;
    }

    /// Einmal je Block: räumt Denormals aus allen Zuständen.
    #[inline]
    pub fn saeubere(&mut self) {
        self.jetzt.saeubere();
        if self.blendet {
            self.vorher.saeubere();
        }
    }
}

/// Übersetzt eine Reglerstellung in einen Verstärkungsfaktor.
///
/// `u` läuft von 0 (ganz unten) über 0,5 (Mitte, neutral) bis 1 (ganz oben).
pub fn knopf_zu_gain(u: f32, isolator: bool, boost_db: f32, cut_db: f32) -> f32 {
    let u = if u.is_finite() {
        u.clamp(0.0, 1.0)
    } else {
        0.5
    };
    if u >= 0.5 {
        let db = boost_db * (u - 0.5) / 0.5;
        10f32.powf(db / 20.0)
    } else if isolator {
        // Quadratisch: erreicht die Null am Anschlag wirklich, statt sich ihr
        // nur zu nähern. Genau das kann ein Shelving-Filter nicht.
        let t = 2.0 * u;
        t * t
    } else {
        let db = cut_db * (0.5 - u) / 0.5;
        10f32.powf(db / 20.0)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f32 = 44_100.0;

    /// Der Block ist der Stereoschritt, Bit für Bit: Rauschen mit Ton, links und rechts verschieden, durch zwei
    /// Isolatorpaare — eines Frame für Frame über [`Isolator::schritt_stereo`], eines in Blöcken über
    /// [`Isolator::block_stereo`] (Blöcke von 1 bis 200 Frames, mit festen, je Frame wechselnden und ohne Faktoren).
    /// Verglichen werden jeder Ausgang, der gebraucht wird, und danach alle Zustände. Dazu: Mit einer überblendenden
    /// Seite lehnt der Block ab und ändert nichts.
    #[test]
    fn isolator_block_ist_bitgleich_zum_stereoschritt() {
        let mut z = 0x2545_F491_4F6C_DD1Du64;
        let mut zufall = move || {
            z ^= z << 13;
            z ^= z >> 7;
            z ^= z << 17;
            (z >> 40) as f32 / (1u64 << 24) as f32 * 2.0 - 1.0
        };
        let n = 6_000;
        let ein_l: Vec<f32> = (0..n)
            .map(|i| 0.3 * zufall() + 0.4 * (i as f32 * 0.031).sin())
            .collect();
        let ein_r: Vec<f32> = (0..n)
            .map(|i| 0.2 * zufall() + 0.5 * (i as f32 * 0.017).cos())
            .collect();
        let faktoren_je: Vec<[f32; 3]> = (0..n)
            .map(|i| {
                let t = i as f32 / n as f32;
                [0.2 + t, 1.0 - 0.5 * t, 1.3 * t]
            })
            .collect();
        let bits = |v: &[f32]| v.iter().map(|x| x.to_bits()).collect::<Vec<u32>>();
        let lauf = |modus: u8, hoch_ulp: bool| -> (Vec<u32>, String) {
            let mut bezug = [Isolator::neu(FS), Isolator::neu(FS)];
            let mut block = [Isolator::neu(FS), Isolator::neu(FS)];
            let mut aus_bezug = Vec::new();
            let mut aus_block = Vec::new();
            let mut i = 0usize;
            let mut laenge = 1usize;
            while i < n {
                let m = laenge.min(n - i);
                laenge = laenge % 200 + 37;
                let fest = [0.7f32, 1.0, 1.4];
                let faktoren = match modus {
                    0 => Bandfaktoren::Ohne,
                    1 => Bandfaktoren::Fest(fest),
                    _ => Bandfaktoren::JeFrame(&faktoren_je[i..i + m]),
                };
                let mut al = vec![0.0f32; m];
                let mut ar = vec![0.0f32; m];
                let [bl, br] = &mut block;
                assert!(Isolator::block_stereo(
                    bl,
                    br,
                    &ein_l[i..i + m],
                    &ein_r[i..i + m],
                    faktoren,
                    &mut al,
                    &mut ar,
                ));
                for j in 0..m {
                    let mut g = if modus == 2 { faktoren_je[i + j] } else { fest };
                    if hoch_ulp {
                        g[2] = f32::from_bits(g[2].to_bits() + 1);
                    }
                    let [xl, xr] = &mut bezug;
                    let (l, r) = Isolator::schritt_stereo(
                        xl,
                        xr,
                        ein_l[i + j],
                        ein_r[i + j],
                        g[0],
                        g[1],
                        g[2],
                    );
                    if modus != 0 {
                        aus_bezug.extend([l, r]);
                        aus_block.extend([al[j], ar[j]]);
                    }
                }
                i += m;
            }
            let gleich = bits(&aus_bezug) == bits(&aus_block);
            let stand_bezug = format!("{:?}", bezug);
            let stand_block = format!("{:?}", block);
            (
                vec![u32::from(gleich), u32::from(stand_bezug == stand_block)],
                stand_block,
            )
        };
        for modus in 0..3u8 {
            let (gleich, _) = lauf(modus, false);
            assert_eq!(gleich, vec![1, 1], "Modus {modus}: Ausgang, Zustand");
        }
        // Kontrolle: ein ULP im Faktor des Hochbands des Bezugs — der Ausgang unterscheidet sich (die Zustände nicht,
        // sie hängen an keinem Faktor).
        let (gegen, _) = lauf(1, true);
        assert_eq!(gegen, vec![0, 1], "die Kontrolle sieht das eine Bit nicht");

        // Mit einer überblendenden Seite (Trennwechsel) lehnt der Block ab und ändert keinen Zustand.
        let mut l = Isolator::neu(FS);
        let mut r = Isolator::neu(FS);
        l.setze_trennung(120.0, 6000.0);
        let vorher = format!("{l:?}{r:?}");
        let (mut al, mut ar) = ([0.0f32; 4], [0.0f32; 4]);
        assert!(!Isolator::block_stereo(
            &mut l,
            &mut r,
            &[0.5; 4],
            &[0.5; 4],
            Bandfaktoren::Fest([1.0, 1.0, 1.0]),
            &mut al,
            &mut ar,
        ));
        assert_eq!(format!("{l:?}{r:?}"), vorher);
    }

    /// Misst die Verstärkung eines Isolators bei einer Frequenz, in Dezibel.
    fn magnitude_db(g: [f32; 3], hz: f32) -> f32 {
        let mut iso = Isolator::neu(FS);
        let perioden = FS / hz;
        let einschwingen = ((perioden * 60.0) as usize).max(30_000);
        let messen = ((perioden * 20.0) as usize).max(4_000);

        let mut phase = 0.0f32;
        let schritt = std::f32::consts::TAU * hz / FS;
        for _ in 0..einschwingen {
            let _ = iso.schritt(phase.sin(), g[0], g[1], g[2]);
            phase += schritt;
        }
        let mut spitze = 0.0f32;
        for _ in 0..messen {
            let y = iso.schritt(phase.sin(), g[0], g[1], g[2]);
            spitze = spitze.max(y.abs());
            phase += schritt;
        }
        20.0 * spitze.log10()
    }

    #[test]
    fn neutrale_stellung_ist_ueberall_durchsichtig() {
        // Stehen alle drei Regler in der Mitte, ist der Betrag über das ganze Spektrum
        // flach — das kann ein Verbund aus Kuhschwänzen nicht. Durchsichtig ist die Summe
        // nur im Betrag, nicht in der Phase.
        for hz in [30.0, 100.0, 250.0, 600.0, 1200.0, 2500.0, 5000.0, 12000.0] {
            let db = magnitude_db([1.0, 1.0, 1.0], hz);
            assert!(
                db.abs() < 0.15,
                "bei {hz} Hz: {db:.4} dB — die Summe ist nicht flach"
            );
        }
    }

    #[test]
    fn bass_kill_daempft_wie_berechnet() {
        // Referenzwerte. Die Toleranz ist grosszügig, weil hier über die Spitze eines
        // Sinus gemessen wird und nicht analytisch.
        for (hz, soll, toleranz) in [
            (30.0, -73.67, 6.0),
            (60.0, -49.62, 3.0),
            (125.0, -24.61, 1.5),
        ] {
            let db = magnitude_db([0.0, 1.0, 1.0], hz);
            assert!(
                (db - soll).abs() < toleranz,
                "bei {hz} Hz: {db:.2} dB statt {soll:.2} dB"
            );
        }
    }

    #[test]
    fn am_trennpunkt_bleiben_sechs_dezibel() {
        // Kennzeichen einer Linkwitz-Riley-Weiche.
        let db = magnitude_db([0.0, 1.0, 1.0], TRENNUNG_1_HZ);
        assert!(
            (db + 6.02).abs() < 0.6,
            "bei 250 Hz: {db:.2} dB statt −6,02"
        );
    }

    #[test]
    fn jedes_band_laesst_sich_einzeln_stummschalten() {
        // Kill wirkt dort, wo das Band liegt — und nur dort.
        let tief_aus = magnitude_db([0.0, 1.0, 1.0], 60.0);
        let tief_an = magnitude_db([1.0, 1.0, 1.0], 60.0);
        assert!(tief_an - tief_aus > 40.0, "Bass-Kill wirkte nicht");

        let hoch_aus = magnitude_db([1.0, 1.0, 0.0], 10_000.0);
        let hoch_an = magnitude_db([1.0, 1.0, 1.0], 10_000.0);
        assert!(hoch_an - hoch_aus > 40.0, "Höhen-Kill wirkte nicht");
    }

    #[test]
    fn alles_stumm_ergibt_stille() {
        let mut iso = Isolator::neu(FS);
        for i in 0..10_000 {
            let x = (i as f32 * 0.01).sin();
            let y = iso.schritt(x, 0.0, 0.0, 0.0);
            assert_eq!(y, 0.0, "bei Sample {i} kam {y} heraus");
        }
    }

    #[test]
    fn bandindizes_sind_lueckenlos() {
        for (i, b) in Band::alle().into_iter().enumerate() {
            assert_eq!(b.index(), i);
        }
    }

    #[test]
    fn knopfkurve_trifft_die_referenzwerte() {
        // Zahlen.
        assert!(
            (knopf_zu_gain(0.5, true, MAX_BOOST_DB, MIN_EQ_DB) - 1.0).abs() < 1e-6,
            "Mitte = 0 dB"
        );
        assert!(
            (knopf_zu_gain(1.0, true, MAX_BOOST_DB, MIN_EQ_DB) - 1.995_262).abs() < 1e-4,
            "+6 dB"
        );
        assert_eq!(
            knopf_zu_gain(0.0, true, MAX_BOOST_DB, MIN_EQ_DB),
            0.0,
            "Isolator-Anschlag ist echtes Kill"
        );
        // Quadratisch: u=0,25 ergibt (2·0,25)² = exakt 0,25. Nicht zu verwechseln mit
        // 0,251189 aus der Referenztabelle — das ist der Faktor für glatte −12,00 dB.
        let g = knopf_zu_gain(0.25, true, MAX_BOOST_DB, MIN_EQ_DB);
        assert!((g - 0.25).abs() < 1e-6, "war {g}");
        let db = 20.0 * g.log10();
        assert!((db + 12.041).abs() < 0.01, "das sind {db:.3} dB");
        // Im weichen Modus bleibt am Anschlag −26 dB stehen, kein Kill.
        assert!(
            (knopf_zu_gain(0.0, false, MAX_BOOST_DB, MIN_EQ_DB) - 0.050_119).abs() < 1e-5,
            "−26 dB"
        );
        assert!(
            knopf_zu_gain(0.0, false, MAX_BOOST_DB, MIN_EQ_DB) > 0.0,
            "EQ-Modus killt nicht"
        );
    }

    #[test]
    fn kennlinie_folgt_ihren_grenzen() {
        // Der kleinste hörbare Schritt der Stufe, als Zahl: Boost von 6 auf
        // 10 macht den oberen Anschlag um vier Dezibel lauter.
        let zehn = knopf_zu_gain(1.0, true, 10.0, MIN_EQ_DB);
        assert!(
            (zehn - 10f32.powf(10.0 / 20.0)).abs() < 1e-4,
            "oberer Anschlag mit Boost 10: {zehn}"
        );
        // Und mit der Vorgabe sind es exakt +6 dB.
        let sechs = knopf_zu_gain(1.0, true, MAX_BOOST_DB, MIN_EQ_DB);
        assert!(
            (sechs - 1.995_262).abs() < 1e-4,
            "Boost 6 bleibt +6 dB: {sechs}"
        );

        // Der Cut gilt im EQ-Modus, und dort trifft er seine Zahl.
        let tief = knopf_zu_gain(0.0, false, MAX_BOOST_DB, -40.0);
        assert!(
            (tief - 10f32.powf(-40.0 / 20.0)).abs() < 1e-6,
            "unterer Anschlag mit Cut −40: {tief}"
        );

        // Im Isolator-Modus hat er dort nichts zu suchen: Der untere Ast ist
        // quadratisch und trifft die exakte Null, egal was in `cut_db`
        // steht. Eine Zahl, die ein Kill begrenzt, wäre kein Kill.
        for cut in [-6.0, -26.0, -60.0] {
            assert_eq!(
                knopf_zu_gain(0.0, true, MAX_BOOST_DB, cut),
                0.0,
                "Isolator-Kill mit cut_db = {cut}"
            );
        }

        // Die Mitte ist der Angelpunkt beider Äste und bleibt neutral,
        // gleich wie weit die Enden gespreizt sind.
        for (boost, cut) in [(0.0, -6.0), (12.0, -60.0)] {
            for isolator in [true, false] {
                let g = knopf_zu_gain(0.5, isolator, boost, cut);
                assert!((g - 1.0).abs() < 1e-6, "Mitte bei {boost}/{cut}: {g}");
            }
        }
    }

    #[test]
    fn knopfkurve_ist_monoton_und_endlich() {
        // Über den ganzen erlaubten Bereich der Grenzen, nicht nur über die
        // Vorgabe: Eine Kurve, die bei Boost 0 die Monotonie verliert, wäre
        // eine Kurve, die man einstellen kann und nicht darf.
        for (boost, cut) in [(MAX_BOOST_DB, MIN_EQ_DB), (0.0, -6.0), (12.0, -60.0)] {
            for isolator in [true, false] {
                let mut vorher = -1.0f32;
                for i in 0..=100 {
                    let g = knopf_zu_gain(i as f32 / 100.0, isolator, boost, cut);
                    assert!(g.is_finite() && g >= 0.0, "bei {i} ({boost}/{cut}): {g}");
                    assert!(g >= vorher - 1e-6, "nicht monoton bei {i} ({boost}/{cut})");
                    vorher = g;
                }
            }
        }
    }

    #[test]
    fn unsinnige_reglerstellung_entgleist_nicht() {
        for u in [f32::NAN, f32::INFINITY, -5.0, 99.0] {
            for isolator in [true, false] {
                let g = knopf_zu_gain(u, isolator, MAX_BOOST_DB, MIN_EQ_DB);
                assert!(g.is_finite() && (0.0..=2.0).contains(&g), "bei {u}: {g}");
            }
        }
    }

    #[test]
    fn klingt_sauber_auf_null_aus() {
        let mut iso = Isolator::neu(FS);
        for i in 0..1000 {
            let _ = iso.schritt(if i == 0 { 1.0 } else { 0.0 }, 1.0, 1.0, 1.0);
        }
        for _ in 0..200_000 {
            let _ = iso.schritt(0.0, 1.0, 1.0, 1.0);
        }
        iso.saeubere();
        let y = iso.schritt(0.0, 1.0, 1.0, 1.0);
        assert!(!y.is_subnormal(), "subnormale Ausgabe {y:e}");
        assert!(y.abs() < 1e-6, "nicht ausgeklungen: {y:e}");
    }

    #[test]
    fn ruht_erst_wenn_wirklich_ausgeklungen() {
        let mut iso = Isolator::neu(FS);
        assert!(iso.ruht(), "frisch gebaut ist nichts zu tun");
        let _ = iso.schritt(1.0, 1.0, 1.0, 1.0);
        assert!(!iso.ruht(), "direkt nach einem Impuls klingt es noch aus");
        for _ in 0..20_000 {
            let _ = iso.schritt(0.0, 1.0, 1.0, 1.0);
        }
        assert!(iso.ruht(), "nach 0,45 s muss es still sein");
    }

    #[test]
    fn eine_trennung_im_stand_laesst_den_isolator_nicht_ruhen_solange_er_blendet() {
        // Ein „ruht“, das die Überblendung nicht fragt, ließe sie unter einem Überspringen
        // einfrieren.
        let mut iso = Isolator::neu(FS);
        assert!(iso.ruht(), "Kontrolle: frisch gebaut ruht er");
        iso.setze_trennung(120.0, 6000.0);
        assert!(
            !iso.ruht(),
            "die Überblendung läuft noch — auch wenn alle Filter still stehen"
        );
        for _ in 0..20_000 {
            let _ = iso.schritt(0.0, 1.0, 1.0, 1.0);
        }
        assert!(
            iso.ruht(),
            "nach 0,45 s ist die Überblendung unten und der Isolator still"
        );

        let mut alt = Isolator::neu(FS);
        alt.ruht_ohne_blende = true;
        alt.setze_trennung(120.0, 6000.0);
        assert!(
            alt.ruht(),
            "die Mutante ohne die Frage nach der Überblendung muss mitten in ihr ruhen"
        );
    }

    /// Misst die Verstärkung analytisch statt über die Spitze eines Sinus.
    ///
    /// [`magnitude_db`] darüber nimmt das grösste Sample — das trifft die wahre
    /// Spitze nur annähernd, und darum steht dort eine Toleranz von 0,15 dB. Für die
    /// Zusicherung (die Summe der drei Bänder ist flach) ist das zu grob.
    fn magnitude_db_genau(iso: &mut Isolator, hz: f32) -> f32 {
        let schritt = std::f64::consts::TAU * hz as f64 / FS as f64;
        let mut phase = 0.0f64;
        // Einschwingen: die längste Zeitkonstante ist die der tiefsten
        // Weiche, und 0,5 s sind ein Vielfaches davon.
        for _ in 0..(FS as usize / 2) {
            let _ = iso.schritt(phase.sin() as f32, 1.0, 1.0, 1.0);
            phase += schritt;
        }
        let n = 200_000usize;
        let (mut a, mut b) = (0.0f64, 0.0f64);
        for _ in 0..n {
            let y = iso.schritt(phase.sin() as f32, 1.0, 1.0, 1.0) as f64;
            a += y * phase.sin();
            b += y * phase.cos();
            phase += schritt;
        }
        let amplitude = 2.0 / n as f64 * (a * a + b * b).sqrt();
        (20.0 * amplitude.log10()) as f32
    }

    const PROBEN_HZ: [f32; 11] = [
        30.0, 60.0, 100.0, 250.0, 400.0, 800.0, 1500.0, 2500.0, 5000.0, 8000.0, 12000.0,
    ];

    #[test]
    fn die_vorgabe_klingt_wie_vorher() {
        // Ein Befehl mit den Vorgabewerten darf keine Blende auslösen — die Oberfläche
        // schickt beim Verbinden für jedes Deck den geltenden Wert, und das ist meistens
        // dieser.
        //
        // Bitgleich, nicht „nahe dran“: Beide Ströme werden Sample für
        // Sample verglichen.
        let mut alt = Isolator::neu(FS);
        let mut neu = Isolator::neu(FS);
        neu.setze_trennung(TRENNUNG_1_HZ, TRENNUNG_2_HZ);
        let mut phase = 0.0f32;
        let schritt = std::f32::consts::TAU * 440.0 / FS;
        for i in 0..20_000 {
            let x = phase.sin();
            phase += schritt;
            let a = alt.schritt(x, 1.0, 0.5, 2.0);
            let b = neu.schritt(x, 1.0, 0.5, 2.0);
            assert_eq!(a.to_bits(), b.to_bits(), "Sample {i}: {a} statt {b}");
        }
    }

    #[test]
    fn die_summe_bleibt_flach_auch_bei_120_und_6000() {
        // Die Zusicherung hängt nicht an den Zahlen 250 und 2500, sondern an der Bauform
        // der Weiche. Genau das muss gelten, wenn die Zahlen einstellbar werden — sonst
        // hätte man einen Regler gebaut, der die Flachheit verstellt.
        for hz in PROBEN_HZ {
            let mut iso = Isolator::neu(FS);
            iso.setze_trennung(120.0, 6000.0);
            // Die Blende erst auslaufen lassen: Während sie fährt, ist der
            // Ausgang eine Mischung aus alter und neuer Weiche.
            for _ in 0..(FS as usize / 2) {
                let _ = iso.schritt(0.0, 1.0, 1.0, 1.0);
            }
            let db = magnitude_db_genau(&mut iso, hz);
            assert!(
                db.abs() < 0.01,
                "bei {hz} Hz: {db:.5} dB — die Summe ist bei 120/6000 nicht flach"
            );
        }
    }

    #[test]
    fn die_weiche_wandert_wirklich() {
        // Der kleinste hörbare Schritt dieser Stufe, als Zahl.
        fn kill_bei(trennung: f32) -> f32 {
            let mut iso = Isolator::neu(FS);
            iso.setze_trennung(trennung, TRENNUNG_2_HZ);
            let mut phase = 0.0f32;
            let schritt = std::f32::consts::TAU * 60.0 / FS;
            for _ in 0..60_000 {
                let _ = iso.schritt(phase.sin(), 0.0, 1.0, 1.0);
                phase += schritt;
            }
            let mut spitze = 0.0f32;
            for _ in 0..8_000 {
                let y = iso.schritt(phase.sin(), 0.0, 1.0, 1.0);
                spitze = spitze.max(y.abs());
                phase += schritt;
            }
            20.0 * spitze.log10()
        }

        let unten = kill_bei(80.0);
        let oben = kill_bei(500.0);
        // Die Kontrolle zuerst: Ein Isolator, der bei jeder Einstellung
        // alles wegnimmt, bestünde die eigentliche Prüfung auch.
        assert!(
            unten > -20.0,
            "Kontrolle: bei Trennung 80 Hz muss der 60-Hz-Ton stehen bleiben,              gemessen {unten:.2} dB"
        );
        assert!(
            unten - oben > 30.0,
            "die Weiche wandert nicht: Kill bei 80 Hz {unten:.2} dB,              bei 500 Hz {oben:.2} dB"
        );
    }

    #[test]
    fn ein_sprung_der_trennung_knackt_nicht() {
        // Die Falle, die den Blendenaufwand rechtfertigt.
        //
        // Gemessen wird die grösste Differenz zweier Nachbarsamples — mit und ohne
        // Wechsel.
        fn groesster_schritt(wechsel: bool) -> f32 {
            let mut iso = Isolator::neu(FS);
            let mut phase = 0.0f32;
            let schritt = std::f32::consts::TAU * 200.0 / FS;
            let mut vorher = 0.0f32;
            for _ in 0..20_000 {
                vorher = iso.schritt(phase.sin(), 1.0, 1.0, 1.0);
                phase += schritt;
            }
            if wechsel {
                iso.setze_trennung(120.0, 2500.0);
            }
            let mut groesster = 0.0f32;
            for _ in 0..20_000 {
                let y = iso.schritt(phase.sin(), 1.0, 1.0, 1.0);
                groesster = groesster.max((y - vorher).abs());
                vorher = y;
                phase += schritt;
            }
            groesster
        }

        let ruhig = groesster_schritt(false);
        let mit = groesster_schritt(true);
        assert!(
            mit <= ruhig * 1.05,
            "Sprung beim Wechsel 250 -> 120: {mit:.6} gegen {ruhig:.6} ohne Wechsel"
        );
    }

    #[test]
    fn unsinnige_trennung_entgleist_nicht() {
        // Was der Steuerpfad abweist, kommt hier gar nicht an — aber ein
        // `tan()` jenseits von Nyquist oder ein `NaN` aus einem verirrten
        // Befehl vergiftete den ganzen Kanal, und darum klemmt `haltbar`.
        for (t, h) in [
            (f32::NAN, 2500.0),
            (250.0, f32::INFINITY),
            (-5.0, 1.0),
            (30_000.0, 40_000.0),
            (4000.0, 100.0),
        ] {
            let mut iso = Isolator::neu(FS);
            iso.setze_trennung(t, h);
            let mut phase = 0.0f32;
            for i in 0..5_000 {
                let y = iso.schritt(phase.sin(), 1.0, 1.0, 1.0);
                assert!(y.is_finite(), "bei {t}/{h}, Sample {i}: {y}");
                phase += 0.05;
            }
        }
    }

    #[test]
    fn stereo_isolator_bleibt_bitgleich_bei_asymmetrischen_trennwechseln() {
        let mut kanalvertauschung_erkannt = false;
        let mut blendenwege = [false; 3];
        for rate in [8_000.0, 44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            for variante in 0..3 {
                let mut alt_l = Isolator::neu(rate);
                let mut alt_r = Isolator::neu(rate);
                let mut neu_l = alt_l.clone();
                let mut neu_r = alt_r.clone();
                for n in 0..24_000 {
                    if n == 512 || n == 8_000 || n == 16_000 {
                        let tief = if n == 8_000 { 120.0 } else { 470.0 };
                        if variante != 1 {
                            alt_l.setze_trennung(tief, 7_000.0);
                            neu_l.setze_trennung(tief, 7_000.0);
                        }
                        if variante != 2 {
                            alt_r.setze_trennung(520.0 - tief, 1_800.0);
                            neu_r.setze_trennung(520.0 - tief, 1_800.0);
                        }
                    }
                    let weg = if alt_l.blendet != alt_r.blendet {
                        1
                    } else if alt_l.blendet {
                        2
                    } else {
                        0
                    };
                    blendenwege[weg] = true;
                    let (x_l, x_r) = if n >= 18_000 {
                        (0.0, -0.0)
                    } else {
                        (
                            (n as f32 * 0.043).sin() * 0.25,
                            (n as f32 * 0.071).cos() * -0.3,
                        )
                    };
                    let g = if n % 911 < 450 {
                        [1.0, 1.0, 1.0]
                    } else {
                        [0.0, 0.4, 1.7]
                    };
                    let a = (
                        alt_l.schritt(x_l, g[0], g[1], g[2]),
                        alt_r.schritt(x_r, g[0], g[1], g[2]),
                    );
                    let b = Isolator::schritt_stereo(
                        &mut neu_l, &mut neu_r, x_l, x_r, g[0], g[1], g[2],
                    );
                    assert_eq!(a.0.to_bits(), b.0.to_bits(), "L {rate}/{variante}/{n}");
                    assert_eq!(a.1.to_bits(), b.1.to_bits(), "R {rate}/{variante}/{n}");
                    assert_eq!(alt_l.ruht(), neu_l.ruht());
                    assert_eq!(alt_r.ruht(), neu_r.ruht());
                    assert_eq!(alt_l.blendet, neu_l.blendet);
                    assert_eq!(alt_r.blendet, neu_r.blendet);
                    kanalvertauschung_erkannt |= a.0.to_bits() != b.1.to_bits();
                    if n % 128 == 0 {
                        alt_l.saeubere();
                        alt_r.saeubere();
                        neu_l.saeubere();
                        neu_r.saeubere();
                    }
                }
            }
        }
        assert!(
            blendenwege.into_iter().all(|gesehen| gesehen),
            "Alle drei Blendenwege müssen geprüft sein"
        );
        assert!(
            kanalvertauschung_erkannt,
            "Ein vertauschter Stereokanal muss auffallen"
        );
    }

    #[test]
    fn nan_im_eingang_vergiftet_den_zustand_nicht_dauerhaft() {
        let mut iso = Isolator::neu(FS);
        let _ = iso.schritt(f32::NAN, 1.0, 1.0, 1.0);
        iso.saeubere();
        let y = iso.schritt(1.0, 1.0, 1.0, 1.0);
        assert!(y.is_finite(), "Zustand blieb vergiftet: {y}");
    }

    #[derive(Clone, Copy)]
    struct AltKern {
        lp1a: Svf,
        lp1b: Svf,
        hp1a: Svf,
        hp1b: Svf,
        lp2a: Svf,
        lp2b: Svf,
        hp2a: Svf,
        hp2b: Svf,
        ap2: Svf,
        c_lp1: SvfKoeffizienten,
        c_hp1: SvfKoeffizienten,
        c_lp2: SvfKoeffizienten,
        c_hp2: SvfKoeffizienten,
        c_ap2: SvfKoeffizienten,
    }

    impl AltKern {
        fn neu(abtastrate: f32, tief_hz: f32, hoch_hz: f32) -> Self {
            Self {
                lp1a: Svf::neu(),
                lp1b: Svf::neu(),
                hp1a: Svf::neu(),
                hp1b: Svf::neu(),
                lp2a: Svf::neu(),
                lp2b: Svf::neu(),
                hp2a: Svf::neu(),
                hp2b: Svf::neu(),
                ap2: Svf::neu(),
                c_lp1: SvfKoeffizienten::tiefpass(abtastrate, tief_hz, Q),
                c_hp1: SvfKoeffizienten::hochpass(abtastrate, tief_hz, Q),
                c_lp2: SvfKoeffizienten::tiefpass(abtastrate, hoch_hz, Q),
                c_hp2: SvfKoeffizienten::hochpass(abtastrate, hoch_hz, Q),
                c_ap2: SvfKoeffizienten::allpass(abtastrate, hoch_hz, Q),
            }
        }

        fn setze_trennung(&mut self, abtastrate: f32, tief_hz: f32, hoch_hz: f32) {
            self.c_lp1 = SvfKoeffizienten::tiefpass(abtastrate, tief_hz, Q);
            self.c_hp1 = SvfKoeffizienten::hochpass(abtastrate, tief_hz, Q);
            self.c_lp2 = SvfKoeffizienten::tiefpass(abtastrate, hoch_hz, Q);
            self.c_hp2 = SvfKoeffizienten::hochpass(abtastrate, hoch_hz, Q);
            self.c_ap2 = SvfKoeffizienten::allpass(abtastrate, hoch_hz, Q);
        }

        fn schritt(&mut self, x: f32, g_tief: f32, g_mitte: f32, g_hoch: f32) -> f32 {
            let l1 = self
                .lp1b
                .schritt(self.lp1a.schritt(x, &self.c_lp1), &self.c_lp1);
            let h1 = self
                .hp1b
                .schritt(self.hp1a.schritt(x, &self.c_hp1), &self.c_hp1);
            let tief = self.ap2.schritt(l1, &self.c_ap2);
            let mitte = self
                .lp2b
                .schritt(self.lp2a.schritt(h1, &self.c_lp2), &self.c_lp2);
            let hoch = self
                .hp2b
                .schritt(self.hp2a.schritt(h1, &self.c_hp2), &self.c_hp2);
            g_tief * tief + g_mitte * mitte + g_hoch * hoch
        }

        #[allow(clippy::too_many_arguments)]
        fn schritt_stereo(
            links: &mut Self,
            rechts: &mut Self,
            x_l: f32,
            x_r: f32,
            g_tief: f32,
            g_mitte: f32,
            g_hoch: f32,
            vertauscht: bool,
        ) -> (f32, f32) {
            let [l1a_l, l1a_r, h1a_l, h1a_r] = Svf::schritt_vier(
                [
                    &mut links.lp1a,
                    &mut rechts.lp1a,
                    &mut links.hp1a,
                    &mut rechts.hp1a,
                ],
                [x_l, x_r, x_l, x_r],
                [&links.c_lp1, &rechts.c_lp1, &links.c_hp1, &rechts.c_hp1],
            );
            let [l1_l, l1_r, h1_l, h1_r] = Svf::schritt_vier(
                [
                    &mut links.lp1b,
                    &mut rechts.lp1b,
                    &mut links.hp1b,
                    &mut rechts.hp1b,
                ],
                [l1a_l, l1a_r, h1a_l, h1a_r],
                [&links.c_lp1, &rechts.c_lp1, &links.c_hp1, &rechts.c_hp1],
            );
            let (tief_l, tief_r) = Svf::schritt_stereo(
                &mut links.ap2,
                &mut rechts.ap2,
                l1_l,
                l1_r,
                &links.c_ap2,
                &rechts.c_ap2,
            );
            let [l2a_l, l2a_r, h2a_l, h2a_r] = Svf::schritt_vier(
                [
                    &mut links.lp2a,
                    &mut rechts.lp2a,
                    &mut links.hp2a,
                    &mut rechts.hp2a,
                ],
                [h1_l, h1_r, h1_l, h1_r],
                [&links.c_lp2, &rechts.c_lp2, &links.c_hp2, &rechts.c_hp2],
            );
            let [mitte_l, mitte_r, hoch_l, hoch_r] = Svf::schritt_vier(
                [
                    &mut links.lp2b,
                    &mut rechts.lp2b,
                    &mut links.hp2b,
                    &mut rechts.hp2b,
                ],
                [l2a_l, l2a_r, h2a_l, h2a_r],
                [&links.c_lp2, &rechts.c_lp2, &links.c_hp2, &rechts.c_hp2],
            );
            let (g_mitte, g_hoch) = if vertauscht {
                (g_hoch, g_mitte)
            } else {
                (g_mitte, g_hoch)
            };
            (
                g_tief * tief_l + g_mitte * mitte_l + g_hoch * hoch_l,
                g_tief * tief_r + g_mitte * mitte_r + g_hoch * hoch_r,
            )
        }

        fn ruht(&self) -> bool {
            [
                &self.lp1a, &self.lp1b, &self.hp1a, &self.hp1b, &self.lp2a, &self.lp2b, &self.hp2a,
                &self.hp2b, &self.ap2,
            ]
            .iter()
            .all(|f| f.ist_still())
        }

        fn saeubere(&mut self) {
            for f in [
                &mut self.lp1a,
                &mut self.lp1b,
                &mut self.hp1a,
                &mut self.hp1b,
                &mut self.lp2a,
                &mut self.lp2b,
                &mut self.hp2a,
                &mut self.hp2b,
                &mut self.ap2,
            ] {
                f.saeubere();
            }
        }
    }

    /// Fährt den Kern und seine Referenz gegeneinander (mono links, mono rechts, stereo) und zählt die
    /// Abweichungen.
    fn abweichungen_gegen_alt(vertauscht: bool) -> (usize, usize) {
        let mut abweichend = 0usize;
        let mut verglichen = 0usize;
        let mut zufall = 0x2545_f491_4f6c_dd1du64;
        let mut rausch = move || {
            zufall ^= zufall << 13;
            zufall ^= zufall >> 7;
            zufall ^= zufall << 17;
            ((zufall >> 40) as f32 / (1u64 << 24) as f32) * 2.0 - 1.0
        };
        for rate in [44_100.0f32, 48_000.0, 96_000.0] {
            let mut alt = [AltKern::neu(rate, TRENNUNG_1_HZ, TRENNUNG_2_HZ); 2];
            let mut neu = [Kern::neu(rate, TRENNUNG_1_HZ, TRENNUNG_2_HZ); 2];
            let mut alt_mono = alt;
            let mut neu_mono = neu;
            for n in 0..12_000usize {
                // Trennwechsel: beide Kanäle, dann nur einer (die Koeffizienten von L und R unterscheiden sich).
                if n == 3_000 {
                    for k in alt.iter_mut().chain(alt_mono.iter_mut()) {
                        k.setze_trennung(rate, 120.0, 6_000.0);
                    }
                    for k in neu.iter_mut().chain(neu_mono.iter_mut()) {
                        k.setze_trennung(rate, 120.0, 6_000.0);
                    }
                }
                if n == 7_000 {
                    alt[1].setze_trennung(rate, 400.0, 1_800.0);
                    neu[1].setze_trennung(rate, 400.0, 1_800.0);
                    alt_mono[1].setze_trennung(rate, 400.0, 1_800.0);
                    neu_mono[1].setze_trennung(rate, 400.0, 1_800.0);
                }
                let x_l = rausch() * 0.8 + (n as f32 * 0.013).sin() * 0.2;
                let x_r = rausch() * 0.5;
                let g = match (n / 1_000) % 4 {
                    0 => [1.0, 1.0, 1.0],
                    1 => [0.0, 1.3, 0.25],
                    2 => [1.9952, 0.0, 1.0],
                    _ => [0.5, 0.7, 0.0],
                };
                let (al, ar) = {
                    let [l, r] = &mut alt;
                    AltKern::schritt_stereo(l, r, x_l, x_r, g[0], g[1], g[2], vertauscht)
                };
                let (nl, nr) = {
                    let [l, r] = &mut neu;
                    Kern::schritt_stereo(l, r, x_l, x_r, g[0], g[1], g[2])
                };
                let mono_alt = (
                    alt_mono[0].schritt(x_l, g[0], g[1], g[2]),
                    alt_mono[1].schritt(x_r, g[0], g[1], g[2]),
                );
                let mono_neu = (
                    neu_mono[0].schritt(x_l, g[0], g[1], g[2]),
                    neu_mono[1].schritt(x_r, g[0], g[1], g[2]),
                );
                for (a, b) in [
                    (al, nl),
                    (ar, nr),
                    (mono_alt.0, mono_neu.0),
                    (mono_alt.1, mono_neu.1),
                ] {
                    verglichen += 1;
                    if a.to_bits() != b.to_bits() {
                        abweichend += 1;
                    }
                }
                for (a, b) in alt.iter().chain(&alt_mono).zip(neu.iter().chain(&neu_mono)) {
                    abweichend += usize::from(a.ruht() != b.ruht());
                }
                if n % 128 == 0 {
                    for k in alt.iter_mut().chain(alt_mono.iter_mut()) {
                        k.saeubere();
                    }
                    for k in neu.iter_mut().chain(neu_mono.iter_mut()) {
                        k.saeubere();
                    }
                }
            }
            // Ausklingen bis zur Ruhe: Auch `ruht` muss an derselben Stelle umschlagen.
            for _ in 0..48_000 {
                let (al, ar) = {
                    let [l, r] = &mut alt;
                    AltKern::schritt_stereo(l, r, 0.0, 0.0, 1.0, 1.0, 1.0, vertauscht)
                };
                let (nl, nr) = {
                    let [l, r] = &mut neu;
                    Kern::schritt_stereo(l, r, 0.0, 0.0, 1.0, 1.0, 1.0)
                };
                verglichen += 2;
                abweichend += usize::from(al.to_bits() != nl.to_bits());
                abweichend += usize::from(ar.to_bits() != nr.to_bits());
                for (a, b) in alt.iter_mut().zip(neu.iter_mut()) {
                    abweichend += usize::from(a.ruht() != b.ruht());
                    a.saeubere();
                    b.saeubere();
                }
            }
            assert!(neu[0].ruht() && neu[1].ruht(), "der Kern klingt aus");
        }
        (abweichend, verglichen)
    }

    #[test]
    fn isolator_paare_rechnen_bitgleich_wie_die_neun_einzelfilter() {
        let (abweichend, verglichen) = abweichungen_gegen_alt(false);
        assert!(verglichen > 3 * 12_000 * 4);
        assert_eq!(
            abweichend, 0,
            "{abweichend} von {verglichen} Werten weichen ab"
        );
    }

    /// Die Kontrolle dazu: Derselbe Vergleich gegen eine Referenz mit gekreuzten Bändern (Mitte und Höhe vertauscht)
    /// findet Abweichungen. Bestünde er auch so, prüfte er nichts.
    #[test]
    fn isolator_vergleich_findet_gekreuzte_baender() {
        let (abweichend, verglichen) = abweichungen_gegen_alt(true);
        assert!(
            abweichend > verglichen / 20,
            "nur {abweichend} von {verglichen}"
        );
    }
}
