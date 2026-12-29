//! Der wahlfreie Leser des Wandlers: Deck, Schnittspieler und Export holen sich ihr Fenster aus einer Quelle,
//! die sie an beliebiger Stelle lesen. Der Sequenzer-Clip ist kein Nutzer: Seine Wandlung läuft im
//! Steuerpfad.
//!
//! Läuft im Audio-Callback (Deck) und im Renderer (Spieler, Export).
//!
//! Zwei Teile in einem Modul, und der zweite gehört nicht in den Callback: [`RENDER`] und
//! [`mit_render_lesekopf`] (ein Lesekopf je Renderthread, in einer `RefCell`, die bei verschachteltem Leihen
//! panikt) sowie [`Lesekopf::neu`], [`Lesekopf::mit_kern`] und [`Lesekopf::kern_bereitstellen`] (bauen,
//! allokieren — `mit_kern` legt Ring und Koeffizientenpuffer an, gerufen in `Deck::neu`) sind Sache des
//! Steuer-, Renderer- und Exportthreads. Der Callback ruft nur `lies`, `lies_fest`, `lies_bank`, `halb` und
//! `vergessen`.

use std::cell::RefCell;
use std::sync::Arc;

use super::bank::Bank;
use super::wandler::{Kern, SKALA_MIN, Stufe, halb_gedehnt_stufe, kern_fuer, skalarprodukt};

/// Reserve im Ring über der längsten Fensterlänge.
const RING_RESERVE: usize = 8;

/// Die kleinste Skala (stärkste Dehnung), die Schnittspieler und Export zulassen: 8 : 1
/// (384 kHz auf 48 kHz). Darüber dehnt der Kern nicht weiter — es bleibt bei höchstens 960 Taps.
pub const SKALA_MIN_RENDER: f64 = 0.125;

/// Ein ungültiger Schritt (NaN, ≤ 0, unendlich) ist 1.
pub fn skala_fest(schritt: f64) -> f64 {
    if schritt > 1.0 && schritt.is_finite() {
        1.0 / schritt
    } else {
        1.0
    }
}

/// Wie weit der Lesekopf von Schnittspieler und Export um eine Quellstelle nach beiden Seiten
/// liest, wenn je Ausgabeframe `schritt` Quellframes vergehen (Offlinestufe, geklemmt auf
/// [`SKALA_MIN_RENDER`]): `⌈H/skala⌉`, bei gleicher Rate nur der eine Frame der Stelle. Wer Blöcke
/// anfordert (`schnitt_spieler::Quelle::benoetigte_bloecke`), muss um diese Zahl über die Stelle
/// hinausplanen — ohne den Kern zu bauen.
pub fn reichweite_fest(schritt: f64) -> usize {
    if schritt == 1.0 {
        return 1;
    }
    halb_gedehnt_stufe(Stufe::Offline, skala_fest(schritt).max(SKALA_MIN_RENDER))
}

thread_local! {
    /// Der Lesekopf dieses Threads für Schnittspieler und Export (Stufe Offline, Dehnung bis
    /// [`SKALA_MIN_RENDER`]). Beide rechnen im Renderer- oder Export-Thread, nie im Callback; ein Lesekopf je
    /// Thread spart ihnen den Zustand in ihren Signaturen und die Ringe (rund 32 KB) je Fenster.
    static RENDER: RefCell<Lesekopf> =
        RefCell::new(Lesekopf::neu(Stufe::Offline, SKALA_MIN_RENDER));
}

/// Leiht dem Aufrufer den Lesekopf dieses Threads (Offlinestufe) für eine Quelle: Der Ring beginnt
/// leer (`vergessen`), denn die Frames, die ein früherer Aufruf darin ließ, gehören einer anderen Quelle
/// — dieselben absoluten Indizes, andere Daten. Der Aufrufer liest dann fortlaufend, im Mittel einen
/// Quellframe je Ausgabeframe aus seiner Quelle.
///
/// `schritt` ist das Verhältnis von Quell- zu Ausgabeframes dieser Quelle (dasselbe, das der Aufrufer
/// an [`Lesekopf::lies_fest`] gibt).
pub fn mit_render_lesekopf<R>(schritt: f64, f: impl FnOnce(&mut Lesekopf) -> R) -> R {
    RENDER.with(|zelle| {
        let mut kopf = zelle.borrow_mut();
        kopf.vergessen();
        kopf.kern_fuer_schritt(schritt);
        f(&mut kopf)
    })
}

#[cfg(test)]
thread_local! {
    static KERN_RUFE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Setzt den Rufzähler dieses Threads zurück.
#[cfg(test)]
pub(crate) fn kern_rufe_nullen() {
    KERN_RUFE.with(|c| c.set(0));
}

#[cfg(test)]
pub(crate) fn kern_rufe() -> u32 {
    KERN_RUFE.with(std::cell::Cell::get)
}

#[cfg(test)]
thread_local! {
    static BANK_RUFE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Setzt den Bankzähler dieses Threads zurück.
#[cfg(test)]
pub(crate) fn bank_rufe_nullen() {
    BANK_RUFE.with(|c| c.set(0));
}

#[cfg(test)]
pub(crate) fn bank_rufe() -> u32 {
    BANK_RUFE.with(std::cell::Cell::get)
}

/// Ein Leser über eine wahlfreie Stereoquelle. Siehe die Moduldoku.
///
/// `Debug` von Hand: Ring und Kern tragen Zehntausende Werte, und ein Deck mit zwei Leseköpfen
/// schriebe sie bei jedem `{:?}` aus.
pub struct Lesekopf {
    stufe: Stufe,
    /// Der Kern. Das Deck (Callback) bekommt ihn beim Bau ([`Lesekopf::mit_kern`]); Schnittspieler
    /// und Export holen ihn, bevor sie rechnen ([`Lesekopf::kern_bereitstellen`], gerufen von
    /// [`mit_render_lesekopf`] bei ungleicher Rate) — so kostet ein Clip mit gleicher Rate, der nur
    /// durchreicht, nie den Bau der Tabelle (die Offlinestufe braucht rund 100 ms). Ohne Kern gibt
    /// [`Lesekopf::lies`] `None`: gebaut wird nie im Lesen.
    kern: Option<Arc<Kern>>,
    /// `[linker Ring | rechter Ring]`, jeder `2 · kap` lang und doppelt geschrieben: Das Frame `i`
    /// steht bei `i mod kap` und bei `i mod kap + kap`, so ist jedes Fenster bis `kap` Frames
    /// zusammenhängend.
    ring: Box<[f32]>,
    /// Eine Zweierpotenz: `i mod kap` ist dann `i & (kap − 1)` — auch für negative `i` genau `rem_euclid`
    /// —, und der Lesekopf zahlt je neuem Frame und je Lesung keine 64-Bit-Division. Der Ring ist kein
    /// Zustand des Klangs; eine größere Kapazität hält nur mehr Geschichte.
    kap: usize,
    /// Im Ring gültig sind die absoluten Frameindizes `[von, bis)`. Leer, wenn `bis <= von`.
    von: i64,
    bis: i64,
    /// Die Koeffizienten des gedehnten Pfads (für beide Kanäle, einmal je Ausgabeframe).
    koeff: Box<[f32]>,
    /// Die kleinste Skala, für die Ring und Koeffizienten Platz haben.
    skala_min: f64,
}

impl std::fmt::Debug for Lesekopf {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        f.debug_struct("Lesekopf")
            .field("stufe", &self.stufe)
            .field("kap", &self.kap)
            .field("von", &self.von)
            .field("bis", &self.bis)
            .field("skala_min", &self.skala_min)
            .finish_non_exhaustive()
    }
}

impl Lesekopf {
    /// Baut einen Lesekopf der Stufe `stufe`, dessen Platz für Skalen bis `skala_min` hinunter
    /// reicht (stärkste Dehnung; [`SKALA_MIN`] ist die absolute Grenze, 1 heißt nur ungedehnt).
    /// Allokiert, und ohne Kern: Er kommt mit [`Lesekopf::kern_bereitstellen`], ehe gerechnet
    /// wird (ein ungleiches Verhältnis braucht ihn, gleiche Rate nie). Nie im Callback — dort:
    /// [`Lesekopf::mit_kern`].
    pub fn neu(stufe: Stufe, skala_min: f64) -> Self {
        Self::bauen(stufe, None, skala_min)
    }

    /// Holt den Kern, falls dieser Lesekopf noch keinen hat: der erste Aufruf je Prozess und Stufe
    /// baut die Tabelle ([`kern_fuer`]), alle weiteren teilen sie. Allokiert beim ersten Aufruf und
    /// gehört nie in den Callback — der Weg dort ist [`Lesekopf::mit_kern`] beim Bau.
    pub fn kern_bereitstellen(&mut self) {
        if self.kern.is_none() {
            self.kern = Some(kern_fuer(self.stufe));
        }
    }

    /// Holt den Kern, wenn das Verhältnis `schritt` (Quell- zu Ausgabeframes) ihn braucht: bei
    /// gleicher Rate (`schritt` genau 1) reicht der Lesekopf durch und braucht ihn nie, bei jedem
    /// anderen Wert — auch einem NaN, das er ungedehnt rechnet — rechnet er mit ihm. Der Weg von
    /// Spieler und Export ([`mit_render_lesekopf`]); gehört wie [`Lesekopf::kern_bereitstellen`] nie in
    /// den Callback.
    pub fn kern_fuer_schritt(&mut self, schritt: f64) {
        if schritt != 1.0 {
            self.kern_bereitstellen();
        }
    }

    /// Ob der Lesekopf rechnen kann (einen Kern hat) — für die Tests, die belegen, dass der Bau des
    /// Decks ihn mitgibt.
    #[cfg(test)]
    pub(crate) fn hat_kern(&self) -> bool {
        self.kern.is_some()
    }

    /// Wie [`Lesekopf::neu`], mit einem fertigen Kern: Der Lesekopf braucht danach nie etwas
    /// zu bauen — der Weg des Decks, dessen Lesekopf im Callback läuft.
    pub fn mit_kern(kern: Arc<Kern>, skala_min: f64) -> Self {
        Self::bauen(kern.stufe(), Some(kern), skala_min)
    }

    fn bauen(stufe: Stufe, kern: Option<Arc<Kern>>, skala_min: f64) -> Self {
        let skala_min = if skala_min > 0.0 {
            skala_min.clamp(SKALA_MIN, 1.0)
        } else {
            1.0
        };
        let laenge_max = 2 * halb_gedehnt_stufe(stufe, skala_min);
        let kap = (laenge_max + RING_RESERVE).next_power_of_two();
        Self {
            stufe,
            kern,
            ring: vec![0.0; 4 * kap].into_boxed_slice(),
            kap,
            von: 0,
            bis: 0,
            koeff: vec![0.0; laenge_max].into_boxed_slice(),
            skala_min,
        }
    }

    /// Die kleinste Skala, die dieser Lesekopf zulässt — nur für die Tests (im Betrieb klemmt `lies`
    /// selbst darauf).
    #[cfg(test)]
    pub fn skala_min(&self) -> f64 {
        self.skala_min
    }

    /// Die halbe Fensterbreite bei der Skala `skala` — so weit reicht der Lesekopf um eine Stelle
    /// nach beiden Seiten (`⌈H/skala⌉`, geklemmt auf `skala_min`). Wer Blöcke anfordert
    /// (der Schnittspieler), braucht diese Zahl.
    pub fn halb(&self, skala: f64) -> usize {
        halb_gedehnt_stufe(self.stufe, self.skala_sauber(skala))
    }

    /// Vergisst das Fenster: Die nächste Stelle beginnt den Ring neu. Kein Allokieren. Gerufen, wo
    /// die Quelle wechselt (Laden, ein neuer Clip) — ein Sprung innerhalb derselben Quelle braucht
    /// es nicht, den erkennt `lies` selbst.
    pub fn vergessen(&mut self) {
        self.von = 0;
        self.bis = 0;
    }

    /// Vergisst nur die Frames ab dem absoluten Index `index`; was davor im Ring steht, bleibt gültig, und die
    /// nächste Lesung holt den Rest neu aus der Quelle. Kein Allokieren. Der Weg des Decks, wenn eine Schleife
    /// eingeschaltet wird, ohne dass der Zeiger springt: Was vor der Schleife steht, ist die Geschichte des
    /// Ausgangs und hält ihn stetig.
    pub fn vergessen_ab(&mut self, index: i64) {
        if self.bis > index {
            self.bis = index.max(self.von);
        }
    }

    /// Die geklemmte Skala: ungültig (NaN, ≤ 0) heißt ungedehnt, sonst höchstens `skala_min`
    /// hinunter und höchstens 1.
    #[inline]
    fn skala_sauber(&self, skala: f64) -> f64 {
        if skala > 0.0 {
            skala.clamp(self.skala_min, 1.0)
        } else {
            1.0
        }
    }

    /// Der Wert an der Stelle `ganz + frac` (`frac` in `[0, 1)`; ein NaN gilt als 0), Stereo.
    ///
    /// `skala` 1 ist der Zeilenpfad (zwei Zeilen, eine Interpolation); darunter wird der Kern um
    /// `1/skala` gedehnt (siehe [`super::schwelle`] für die Wahl im Deck). `frame(i)` liefert das
    /// Frame `i` der Quelle — Stille außerhalb der Quelle ist Sache des Aufrufers — oder `None`
    /// bei einer Lücke; dann ist auch das Ergebnis `None`.
    #[inline]
    pub fn lies<F>(&mut self, ganz: i64, frac: f64, skala: f64, mut frame: F) -> Option<(f32, f32)>
    where
        F: FnMut(i64) -> Option<(f32, f32)>,
    {
        // Ohne Kern: keine Lesung aus der Quelle und kein Bau — eine Lücke.
        self.kern.as_ref()?;
        let skala = self.skala_sauber(skala);
        let hd = halb_gedehnt_stufe(self.stufe, skala);
        let len = 2 * hd;
        // Der erste Tap liegt bei `ganz − hd + 1`, hinter dem letzten steht `ganz + hd + 1`.
        let a = ganz.saturating_sub(hd as i64).saturating_add(1);
        let b = a.saturating_add(len as i64);
        if !self.decke(a, b, &mut frame) {
            return None;
        }
        // Der Kern ist da (oben geprüft); `?` fängt nur den Fall, den es hier nicht gibt, ohne Panic.
        let kern = self.kern.as_deref()?;
        #[cfg(test)]
        KERN_RUFE.with(|c| c.set(c.get() + 1));
        let slot = self.slot(a);
        let (ring_l, ring_r) = self.ring.split_at(2 * self.kap);
        let (links, rechts) = (&ring_l[slot..slot + len], &ring_r[slot..slot + len]);
        if skala >= 1.0 {
            // Beide Kanäle in einem Durchgang, Bit für Bit wie zweimal `zeilen`.
            Some(kern.zeilen_stereo(links, rechts, frac))
        } else {
            // Die Koeffizienten einmal für beide Kanäle, dann je Kanal ein Skalarprodukt (wie im
            // Strom: `Wandler::erzeuge`).
            let summe = kern.koeffizienten(frac, skala, &mut self.koeff[..len]);
            let inv = if summe.abs() > 1e-12 {
                1.0 / summe
            } else {
                0.0
            };
            Some((
                skalarprodukt(&self.koeff[..len], links) * inv,
                skalarprodukt(&self.koeff[..len], rechts) * inv,
            ))
        }
    }

    /// Für ein festes Verhältnis (Schnittspieler und Export): Der Wert an der
    /// Quellstelle `pos` (in Frames, nicht gerundet), wenn je Ausgabeframe `schritt` Quellframes
    /// vergehen.
    ///
    /// * Gleiche Rate (`schritt == 1`): bitgleiches Durchreichen. Die Startstelle eines Clips
    ///   (`quelle_start_s · rate`, selten ganz) wird dafür auf das nächste ganze Frame gerundet —
    ///   höchstens ein halbes Frame (10 µs bei 48 kHz) Zeitfehler für den ganzen Clip, statt jedes
    ///   Frame durch eine Teilframe-Interpolation zu ziehen (die klänge nach einem Tiefpass und
    ///   kostete den ganzen Kern).
    #[inline]
    pub fn lies_fest<F>(&mut self, pos: f64, schritt: f64, mut frame: F) -> Option<(f32, f32)>
    where
        F: FnMut(i64) -> Option<(f32, f32)>,
    {
        if !pos.is_finite() {
            return None;
        }
        if schritt == 1.0 {
            return frame(pos.round() as i64);
        }
        let ganz = pos.floor();
        self.lies(ganz as i64, pos - ganz, skala_fest(schritt), frame)
    }

    /// Der Wert an der Stelle `ganz + frac` aus einer Bank: wie [`Lesekopf::lies`] im gedehnten Pfad,
    /// nur dass die Koeffizienten vorgerechnet sind ([`Bank`]) statt je Ausgabeframe aus der Tabelle des
    /// Kerns geholt zu werden. Derselbe Ring, dieselben Lücken (`None`), dieselbe Stille außerhalb der
    /// Quelle als Sache des Aufrufers.
    ///
    /// Braucht keinen Kern: Die Bank ist selbst die Tabelle.
    #[inline]
    pub fn lies_bank<F>(
        &mut self,
        bank: &Bank,
        ganz: i64,
        frac: f64,
        mut frame: F,
    ) -> Option<(f32, f32)>
    where
        F: FnMut(i64) -> Option<(f32, f32)>,
    {
        let len = bank.breite();
        if len > self.koeff.len() {
            return None;
        }
        let a = ganz.saturating_sub(bank.hd() as i64).saturating_add(1);
        let b = a.saturating_add(len as i64);
        if !self.decke(a, b, &mut frame) {
            return None;
        }
        #[cfg(test)]
        BANK_RUFE.with(|c| c.set(c.get() + 1));
        let slot = self.slot(a);
        let (ring_l, ring_r) = self.ring.split_at(2 * self.kap);
        Some(bank.werte_sampler(&ring_l[slot..slot + len], &ring_r[slot..slot + len], frac))
    }

    /// Der Platz des absoluten Frames `i` im Ring: `i mod kap` mit der Zweierpotenz `kap` als Maske — für jedes
    /// `i` (auch negativ) dasselbe wie `i.rem_euclid(kap)`, ohne Division.
    #[inline(always)]
    fn slot(&self, i: i64) -> usize {
        (i & (self.kap as i64 - 1)) as usize
    }

    /// Sorgt dafür, dass `[a, b)` im Ring steht. `false`, wenn die Quelle für ein Frame `None`
    /// gibt; der Ring bleibt dann bis dorthin gültig.
    #[inline]
    fn decke<F>(&mut self, a: i64, b: i64, frame: &mut F) -> bool
    where
        F: FnMut(i64) -> Option<(f32, f32)>,
    {
        if a >= self.von && b <= self.bis {
            return true;
        }
        // Schließt das Fenster nicht an den Ring an (leer, ein Sprung zurück oder weit voraus),
        // beginnt der Ring bei `a` neu.
        if self.bis <= self.von || a < self.von || a > self.bis {
            self.von = a;
            self.bis = a;
        }
        let kap = self.kap as i64;
        let mut i = self.bis;
        while i < b {
            let Some((l, r)) = frame(i) else {
                return false;
            };
            let slot = self.slot(i);
            self.ring[slot] = l;
            self.ring[slot + self.kap] = l;
            self.ring[2 * self.kap + slot] = r;
            self.ring[3 * self.kap + slot] = r;
            i += 1;
            self.bis = i;
            // Der Ring trägt höchstens `kap` Frames.
            if self.bis - self.von > kap {
                self.von = self.bis - kap;
            }
        }
        true
    }
}

#[cfg(test)]
mod tests {
    use super::super::bank::bank_tabelle;
    use super::super::wandler::{HOERBAND_HZ, Stufe, Wandler, schwelle};
    use super::*;
    use crate::haufenzaehler;
    use std::f64::consts::PI;
    use std::sync::OnceLock;

    fn kern() -> Arc<Kern> {
        static K: OnceLock<Arc<Kern>> = OnceLock::new();
        Arc::clone(K.get_or_init(|| Arc::new(Kern::neu(Stufe::Echtzeit))))
    }

    /// Eine Quelle mit festem Zufallsinhalt (SplitMix64), stereo, `n` Frames.
    fn quelle(n: usize, seed: u64) -> Vec<(f32, f32)> {
        let mut z = seed;
        let mut naechstes = || {
            z = z.wrapping_add(0x9E37_79B9_7F4A_7C15);
            let mut x = z;
            x = (x ^ (x >> 30)).wrapping_mul(0xBF58_476D_1CE4_E5B9);
            x = (x ^ (x >> 27)).wrapping_mul(0x94D0_49BB_1331_11EB);
            x ^= x >> 31;
            ((x >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0) as f32 * 0.5
        };
        (0..n).map(|_| (naechstes(), naechstes())).collect()
    }

    /// Die Quelle als Funktion: Stille außerhalb, wie der Aufrufer es liefert.
    fn lies_aus(q: &[(f32, f32)]) -> impl FnMut(i64) -> Option<(f32, f32)> + '_ {
        move |i| {
            if i < 0 || i as usize >= q.len() {
                Some((0.0, 0.0))
            } else {
                Some(q[i as usize])
            }
        }
    }

    fn bits(w: (f32, f32)) -> (u32, u32) {
        (w.0.to_bits(), w.1.to_bits())
    }

    #[test]
    fn der_ringplatz_per_maske_ist_rem_euclid() {
        for (stufe, skala_min, kap_soll) in [
            (Stufe::Echtzeit, 0.25, 512usize),
            (Stufe::Echtzeit, 1.0, 128),
            (Stufe::Offline, SKALA_MIN_RENDER, 2048),
        ] {
            let kopf = Lesekopf::neu(stufe, skala_min);
            assert_eq!(kopf.kap, kap_soll, "{stufe:?} {skala_min}");
            assert!(kopf.kap.is_power_of_two());
            assert!(kopf.kap >= 2 * halb_gedehnt_stufe(stufe, skala_min) + RING_RESERVE);
            let kap = kopf.kap as i64;
            let mut werte: Vec<i64> = (-3_000..3_000).collect();
            werte.extend([
                i64::MIN,
                i64::MIN + 1,
                i64::MAX,
                i64::MAX - 1,
                -kap,
                kap,
                -kap - 1,
                kap + 1,
            ]);
            for i in werte {
                assert_eq!(kopf.slot(i), i.rem_euclid(kap) as usize, "i = {i}");
            }
        }
        let alt_kap = 488i64;
        let abweichend = (-1_000i64..1_000)
            .filter(|&i| (i & (alt_kap - 1)) != i.rem_euclid(alt_kap))
            .count();
        assert!(
            abweichend > 500,
            "die Maske braucht die Zweierpotenz: {abweichend}"
        );
    }

    /// Der Ring ändert nichts am Ergebnis: Ein Lesekopf, der fortlaufend liest (Ring warm, das
    /// Fenster wandert), und einer, der für jede Stelle neu beginnt, liefern Bit für Bit dasselbe —
    /// ungedehnt, gedehnt, auf- und abwärts, mit Sprüngen dazwischen.
    #[test]
    fn der_ring_aendert_nichts_am_ergebnis() {
        let q = quelle(6_000, 7);
        for (schritt, skala) in [
            (0.919, 1.0),
            (1.1, 1.0),
            (1.3, 0.897),
            (2.0, 0.5),
            (3.7, 0.3),
        ] {
            let mut warm = Lesekopf::mit_kern(kern(), 0.25);
            let mut pos = 100.0f64;
            let mut rest = 0;
            for n in 0..800 {
                // Alle 97 Stellen ein Sprung (vor und zurück), sonst fortlaufend.
                if n % 97 == 96 {
                    pos = if n % 2 == 0 {
                        pos - 2_000.0
                    } else {
                        pos + 1_500.0
                    };
                    rest += 1;
                }
                let ganz = pos.floor();
                let frac = pos - ganz;
                let a = warm.lies(ganz as i64, frac, skala, lies_aus(&q));
                let mut kalt = Lesekopf::mit_kern(kern(), 0.25);
                let b = kalt.lies(ganz as i64, frac, skala, lies_aus(&q));
                assert_eq!(
                    a.map(bits),
                    b.map(bits),
                    "Schritt {schritt}, Stelle {pos} (n = {n})"
                );
                pos += schritt;
            }
            assert!(rest > 4, "der Test muss springen");
        }
    }

    /// `vergessen_ab` lässt den Anfang des Rings stehen und holt den Rest neu. Eine Quelle, die ab Frame 1 000
    /// eine andere ist als davor, wird an der Stelle 990 gelesen: Frames vor 1 000 kommen aus dem warmen Ring (die erste
    /// Quelle), alle ab 1 000 frisch aus der zweiten — das Ergebnis ist Bit für Bit das eines frischen Kopfes über der
    /// gemischten Quelle. Kontrolle: Ganz aus der zweiten Quelle ist es ein anderer Wert; und liegt der Index vor
    /// dem Ring, ist er leer (die Lesung beginnt neu).
    #[test]
    fn vergessen_ab_laesst_den_anfang_stehen_und_holt_den_rest_neu() {
        let a = quelle(2_000, 5);
        let b = quelle(2_000, 6);
        let gemischt: Vec<(f32, f32)> = (0..2_000)
            .map(|i| if i < 1_000 { a[i] } else { b[i] })
            .collect();
        let mut kopf = Lesekopf::mit_kern(kern(), 0.25);
        assert!(kopf.lies(990, 0.25, 1.0, lies_aus(&a)).is_some());
        kopf.vergessen_ab(1_000);
        let ist = kopf.lies(990, 0.25, 1.0, lies_aus(&b));
        let mut frisch = Lesekopf::mit_kern(kern(), 0.25);
        let soll = frisch.lies(990, 0.25, 1.0, lies_aus(&gemischt));
        assert_eq!(ist.map(bits), soll.map(bits));
        let mut ganz_b = Lesekopf::mit_kern(kern(), 0.25);
        let aus_b = ganz_b.lies(990, 0.25, 1.0, lies_aus(&b));
        assert_ne!(
            ist.map(bits),
            aus_b.map(bits),
            "der Anfang des Rings muss stehen geblieben sein"
        );
        // Vor dem Ring: leer, die nächste Lesung beginnt neu und liest alles aus der zweiten Quelle.
        let mut leer = Lesekopf::mit_kern(kern(), 0.25);
        assert!(leer.lies(990, 0.25, 1.0, lies_aus(&a)).is_some());
        leer.vergessen_ab(-5);
        assert_eq!(
            leer.lies(990, 0.25, 1.0, lies_aus(&b)).map(bits),
            aus_b.map(bits)
        );
        // Hinter dem Ring: nichts geschieht.
        let mut weit = Lesekopf::mit_kern(kern(), 0.25);
        assert!(weit.lies(990, 0.25, 1.0, lies_aus(&a)).is_some());
        weit.vergessen_ab(1_000_000);
        let (von, bis) = (weit.von, weit.bis);
        assert!(bis > von, "ein Index weit dahinter lässt den Ring stehen");
    }

    /// Dieselbe Rechnung wie der Strom: Der Lesekopf an den Stellen `k · schritt` liefert Bit
    /// für Bit die Ausgabe von `Wandler::variabel` (derselbe Kern, dieselbe Operationsfolge) — im
    /// Zeilenpfad und gedehnt. Der Strom hat `H` Frames Vorlauf, der Lesekopf nicht; verglichen
    /// werden die Ausgabeframes ab dem ersten, für den der Strom das volle Fenster hat.
    #[test]
    fn der_lesekopf_rechnet_wie_der_strom_bit_fuer_bit() {
        let n = 4_000usize;
        let q = quelle(n, 11);
        let mut ein = Vec::with_capacity(2 * n);
        for (l, r) in &q {
            ein.push(*l);
            ein.push(*r);
        }
        for schritt in [0.92, 1.1, 1.31, 1.9] {
            let mut strom = Wandler::variabel(kern(), 2, 48_000, schritt, 4.0, HOERBAND_HZ);
            let skala = strom.skala();
            let mut aus = vec![0.0f32; 2 * (n * 3)];
            let (_, e) = strom.verarbeite(&ein, &mut aus);
            let mut kopf = Lesekopf::mit_kern(kern(), 0.25);
            // Die Stelle des Stroms läuft als `ganz + frac` mit derselben Akkumulation.
            let (mut ganz, mut frac) = (0i64, 0.0f64);
            for k in 0..e {
                let w = kopf
                    .lies(ganz, frac, skala, lies_aus(&q))
                    .expect("keine Lücke");
                assert_eq!(
                    (w.0.to_bits(), w.1.to_bits()),
                    (aus[2 * k].to_bits(), aus[2 * k + 1].to_bits()),
                    "Schritt {schritt}, Ausgabeframe {k}"
                );
                frac += schritt;
                let s = frac.floor();
                ganz += s as i64;
                frac -= s;
            }
            assert!(e > 2_000, "Schritt {schritt}: nur {e} Frames verglichen");
        }
    }

    /// Eine Lücke gibt `None`, lässt den Ring gültig, und der nächste Aufruf holt nach.
    #[test]
    fn eine_luecke_gibt_none_und_der_naechste_aufruf_holt_nach() {
        let q = quelle(1_000, 3);
        let mut kopf = Lesekopf::mit_kern(kern(), 1.0);
        let fehlt_ab = std::cell::Cell::new(Some(520i64));
        let mut mit_loch = |i: i64| -> Option<(f32, f32)> {
            if fehlt_ab.get().is_some_and(|f| i >= f) {
                None
            } else {
                lies_aus(&q)(i)
            }
        };
        // Die Stelle 500 braucht Frames bis 560: 520 fehlt.
        assert!(kopf.lies(500, 0.25, 1.0, &mut mit_loch).is_none());
        assert!(
            kopf.lies(400, 0.25, 1.0, &mut mit_loch).is_some(),
            "davor ist alles da"
        );
        fehlt_ab.set(None);
        let a = kopf.lies(500, 0.25, 1.0, &mut mit_loch);
        let b = Lesekopf::mit_kern(kern(), 1.0).lies(500, 0.25, 1.0, lies_aus(&q));
        assert!(a.is_some());
        assert_eq!(a.map(bits), b.map(bits));
    }

    /// Gleiche Rate: bitgleiches Durchreichen — an einer ganzen Stelle, bei Rundungsrauschen am
    /// Bruchteil und auch bei einem echten Bruchteil (die Startstelle rundet auf das nächste ganze
    /// Frame); der Kern wird nie gerufen. Ungleiche Rate rechnet ihn, auch an einer ganzen Stelle.
    #[test]
    fn gleiche_rate_reicht_bitgleich_durch() {
        let q = quelle(500, 5);
        let mut kopf = Lesekopf::mit_kern(kern(), 0.25);
        kern_rufe_nullen();
        for (pos, frame) in [
            (10.0f64, 10usize),
            (10.0 + 2e-12, 10),
            (11.0 - 3e-12, 11),
            (123.0, 123),
            (0.0, 0),
            (100.37, 100),
            (100.62, 101),
        ] {
            let ist = kopf.lies_fest(pos, 1.0, lies_aus(&q)).expect("Quelle da");
            assert_eq!(bits(ist), bits(q[frame]), "Stelle {pos}");
        }
        assert_eq!(kern_rufe(), 0, "gleiche Rate rechnet keinen Kern");
        // Ungleiche Rate ist nie Durchreichen, auch an einer ganzen Stelle.
        let _ = kopf.lies_fest(100.0, 0.919, lies_aus(&q));
        assert_eq!(kern_rufe(), 1);
        let _ = kopf.lies_fest(100.0, 1.0001, lies_aus(&q));
        assert_eq!(kern_rufe(), 2);
    }

    /// Das Ergebnis ist die bandbegrenzte Interpolation: ein Sinus im Durchlass kommt an
    /// seiner Stelle an (Fehler wie beim Strom, < 1e-4) — auf- und abwärts, ungedehnt und gedehnt.
    #[test]
    fn der_lesekopf_trifft_das_signal_an_seiner_stelle() {
        for (f, schritt) in [(0.31, 0.919), (0.21, 1.088), (0.12, 2.0), (0.4, 0.5)] {
            let n = 3_000usize;
            let q: Vec<(f32, f32)> = (0..n)
                .map(|i| {
                    let s = (0.5 * (2.0 * PI * f * i as f64 + 0.7).sin()) as f32;
                    (s, -s)
                })
                .collect();
            let mut kopf = Lesekopf::mit_kern(kern(), SKALA_MIN_RENDER);
            let mut schlimmster = 0.0f64;
            for k in 400..1_000 {
                let pos = k as f64 * schritt;
                let w = kopf.lies_fest(pos, schritt, lies_aus(&q)).expect("Quelle");
                let soll = 0.5 * (2.0 * PI * f * pos + 0.7).sin();
                schlimmster = schlimmster.max((f64::from(w.0) - soll).abs());
                schlimmster = schlimmster.max((f64::from(w.1) + soll).abs());
            }
            assert!(
                schlimmster < 1e-4,
                "{f} Zyklen/Frame, Schritt {schritt}: Fehler {schlimmster:.2e}"
            );
        }
    }

    /// Ein NaN-Bruchteil und eine ungültige Skala geben einen endlichen Wert; eine nicht endliche
    /// Stelle gibt `None`. Kein Panic, auch bei absurden Stellen.
    #[test]
    fn ungueltige_eingaben_panikt_nicht_und_geben_endliche_werte() {
        let q = quelle(800, 9);
        let mut kopf = Lesekopf::mit_kern(kern(), 0.25);
        for (frac, skala) in [
            (f64::NAN, 1.0),
            (0.4, f64::NAN),
            (0.4, -1.0),
            (0.4, 1e-30),
            (7.0, 0.5),
        ] {
            let w = kopf
                .lies(400, frac, skala, lies_aus(&q))
                .expect("Quelle da");
            assert!(
                w.0.is_finite() && w.1.is_finite(),
                "Bruchteil {frac}, Skala {skala}"
            );
        }
        assert!(kopf.lies_fest(f64::NAN, 1.0, lies_aus(&q)).is_none());
        assert!(kopf.lies_fest(f64::INFINITY, 0.9, lies_aus(&q)).is_none());
        // Absurde, aber endliche Stellen (weit außerhalb der Quelle): Stille, kein Panic.
        for pos in [-1e15, 1e15, 9.0e18, -9.0e18] {
            let _ = kopf.lies_fest(pos, 0.919, lies_aus(&q));
        }
    }

    /// Die kleinste Skala des Lesekopfs begrenzt die Fensterbreite: Skalen darunter rechnen mit
    /// `skala_min` (kein Überlauf des Rings, keine längere Rechnung).
    #[test]
    fn die_dehnung_hoert_bei_der_grenze_des_lesekopfs_auf() {
        let q = quelle(4_000, 13);
        let mut eng = Lesekopf::mit_kern(kern(), 0.25);
        let mut weit = Lesekopf::mit_kern(kern(), 0.05);
        assert_eq!(eng.halb(0.01), eng.halb(0.25), "die Grenze klemmt");
        assert!(weit.halb(0.05) > eng.halb(0.25));
        // Bei der Grenze rechnen beide gleich; darunter rechnet `eng` weiter mit 0,25.
        let a = eng.lies(2_000, 0.3, 0.01, lies_aus(&q)).expect("Quelle");
        let b = Lesekopf::mit_kern(kern(), 0.25)
            .lies(2_000, 0.3, 0.25, lies_aus(&q))
            .expect("Quelle");
        assert_eq!(bits(a), bits(b));
        let _ = weit.lies(2_000, 0.3, 0.05, lies_aus(&q)).expect("Quelle");
    }

    /// Keine Allokation im Lauf: Nach dem Bau holt `lies` nichts vom Haufen — ungedehnt,
    /// gedehnt, mit Sprüngen und `lies_fest`. Kontrolle: Der Bau selbst allokiert.
    #[test]
    fn im_lauf_wird_nichts_alloziert() {
        let q = quelle(5_000, 17);
        let mut kopf = Lesekopf::mit_kern(kern(), 0.25);
        haufenzaehler::nullen();
        let mut pos = 50.0f64;
        let mut summe = 0.0f32;
        for n in 0..3_000 {
            if n % 500 == 499 {
                pos -= 800.0;
            }
            let schritt = if n < 1_000 { 0.919 } else { 2.2 };
            let skala = if n < 1_000 { 1.0 } else { 0.45 };
            let ganz = pos.floor();
            if let Some(w) = kopf.lies(ganz as i64, pos - ganz, skala, lies_aus(&q)) {
                summe += w.0;
            }
            if let Some(w) = kopf.lies_fest(pos, schritt, lies_aus(&q)) {
                summe += w.1;
            }
            pos += schritt;
        }
        std::hint::black_box(summe);
        kopf.vergessen();
        assert_eq!(
            (haufenzaehler::rufe(), haufenzaehler::freigegeben()),
            (0, 0),
            "der Lesekopf hat im Lauf den Haufen berührt"
        );
        haufenzaehler::nullen();
        let _ = Lesekopf::mit_kern(kern(), 0.25);
        assert!(
            haufenzaehler::rufe() > 0,
            "das Messgerät sieht den Bau nicht"
        );
    }

    /// Die Reichweite für die Blockplanung (`reichweite_fest`) ist genau die halbe Fensterbreite, die
    /// der Lesekopf dann liest — ohne den Kern zu bauen: gleiche Rate 1; aufwärts die halbe Breite der
    /// Offlinestufe (80); abwärts `⌈80/skala⌉` auf ein Vielfaches von 4; bei absurdem Schritt die Grenze.
    #[test]
    fn die_reichweite_fuer_die_blockplanung_ist_die_halbe_fensterbreite() {
        assert_eq!(reichweite_fest(1.0), 1);
        assert_eq!(reichweite_fest(0.919), 80);
        assert_eq!(reichweite_fest(f64::NAN), 80);
        assert_eq!(reichweite_fest(2.0), 160);
        assert_eq!(reichweite_fest(1e9), 640, "die Grenze 1/8: 80 / 0,125");
        // Und der Lesekopf liest genau so weit.
        let q = quelle(2_000, 23);
        let mut gelesen = std::collections::BTreeSet::new();
        let mut kopf = Lesekopf::mit_kern(kern(), SKALA_MIN_RENDER);
        let _ = kopf.lies_fest(1_000.0, 2.0, |i| {
            gelesen.insert(i);
            lies_aus(&q)(i)
        });
        // Echtzeitstufe: halbe Breite 60, bei Skala 0,5 → 120.
        assert_eq!(kopf.halb(skala_fest(2.0)), 120);
        assert_eq!(gelesen.iter().next().copied(), Some(1_000 - 119));
        assert_eq!(gelesen.iter().next_back().copied(), Some(1_000 + 120));
    }

    /// Gleiche Rate braucht ihn nie: Ein Clip, der nur durchreicht, zahlt nie den Bau der Tabelle (die
    /// Offlinestufe braucht rund 100 ms).
    #[test]
    fn ohne_kern_gibt_lies_none_und_baut_nichts_der_kern_kommt_vorher() {
        let q = quelle(2_000, 19);
        // Gleiche Rate rechnet keinen Kern und braucht keinen: bitgleiches Durchreichen, auch ohne.
        let mut offline = Lesekopf::neu(Stufe::Offline, SKALA_MIN_RENDER);
        for pos in [10.0, 500.4, 1_999.9] {
            assert!(offline.lies_fest(pos, 1.0, lies_aus(&q)).is_some());
        }
        assert!(!offline.hat_kern(), "gleiche Rate hat den Kern gebaut");
        // Echtzeit ohne Kern: `None`, keine Lesung aus der Quelle, kein Kern danach.
        let mut faul = Lesekopf::neu(Stufe::Echtzeit, 0.25);
        assert!(!faul.hat_kern());
        let gerufen = std::cell::Cell::new(0u32);
        let ohne = faul.lies_fest(1_000.37, 0.919, |i| {
            gerufen.set(gerufen.get() + 1);
            lies_aus(&q)(i)
        });
        assert!(ohne.is_none(), "ohne Kern gibt es keinen Wert");
        assert_eq!(
            gerufen.get(),
            0,
            "ohne Kern wird nichts aus der Quelle gelesen"
        );
        assert!(!faul.hat_kern(), "`lies` hat den Kern gebaut");
        assert!(faul.lies(1_000, 0.37, 1.0, lies_aus(&q)).is_none());
        // Mit dem Kern vor dem Rechnen: dasselbe Ergebnis wie `mit_kern`.
        faul.kern_bereitstellen();
        assert!(faul.hat_kern());
        let a = faul.lies_fest(1_000.37, 0.919, lies_aus(&q));
        let b = Lesekopf::mit_kern(kern(), 0.25).lies_fest(1_000.37, 0.919, lies_aus(&q));
        assert!(a.is_some());
        assert_eq!(a.map(bits), b.map(bits));
    }

    /// Der Renderkopf bekommt seinen Kern, wo das Verhältnis ihn braucht, und nur dort: Bei
    /// gleicher Rate (`schritt` = 1) nicht, bei jedem anderen — auch einem NaN, das der Lesekopf dann
    /// ungedehnt rechnet — vor dem ersten Rechnen. Geprüft an frischen Köpfen (die Zelle des Threads
    /// kann von einem früheren Test auf demselben Thread schon einen haben); `mit_render_lesekopf` selbst
    /// rechnet danach, wie es soll.
    #[test]
    fn der_renderkopf_bekommt_seinen_kern_bei_ungleicher_rate_vor_dem_rechnen() {
        let q = quelle(2_000, 29);
        let mut kopf = Lesekopf::neu(Stufe::Echtzeit, 0.25);
        kopf.kern_fuer_schritt(1.0);
        assert!(!kopf.hat_kern(), "gleiche Rate braucht den Kern nicht");
        for schritt in [0.919, 1.0001, 2.0, f64::NAN] {
            let mut k = Lesekopf::neu(Stufe::Echtzeit, 0.25);
            k.kern_fuer_schritt(schritt);
            assert!(k.hat_kern(), "Schritt {schritt} braucht den Kern");
            assert!(k.lies_fest(100.0, schritt, lies_aus(&q)).is_some());
        }
        // Die Leihe rechnet in beiden Fällen: bitgleiches Durchreichen und bandbegrenzter Wert.
        mit_render_lesekopf(1.0, |kopf| {
            assert_eq!(
                kopf.lies_fest(100.0, 1.0, lies_aus(&q)).map(bits),
                Some(bits(q[100]))
            );
        });
        mit_render_lesekopf(0.919, |kopf| {
            assert!(
                kopf.hat_kern(),
                "ungleiche Rate: der Kern ist da, ehe gerechnet wird"
            );
            assert!(kopf.lies_fest(100.0, 0.919, lies_aus(&q)).is_some());
        });
    }

    /// Die Schwelle der 20-kHz-Regel im Deck bleibt eine Sache des Aufrufers.
    #[test]
    fn die_skala_des_decks_passt_in_den_lesekopf() {
        let s = schwelle(48_000, HOERBAND_HZ);
        let skala = s / 1.6;
        let kopf = Lesekopf::mit_kern(kern(), 0.25);
        assert!(skala > kopf.skala_min());
        assert!(kopf.halb(skala) <= kopf.halb(kopf.skala_min()));
    }

    // ── Die Bank

    /// Das Fenster einer Bank um die Stelle `ganz`, von Hand aus der Quelle gelesen (Stille außerhalb): die
    /// Referenz von `lies_bank`, ohne Ring.
    fn bank_fenster(q: &[(f32, f32)], bank: &Bank, ganz: i64) -> (Vec<f32>, Vec<f32>) {
        let a = ganz - bank.hd() as i64 + 1;
        (0..bank.breite() as i64)
            .map(|j| lies_aus(q)(a + j).unwrap_or((0.0, 0.0)))
            .unzip()
    }

    /// `lies_bank` rechnet die Bank, und der Ring ändert nichts am Ergebnis: Ein Lesekopf, der fortlaufend
    /// liest (Ring warm, das Fenster wandert), und einer, der für jede Stelle neu beginnt, liefern Bit für Bit
    /// dasselbe — und beide das, was `Bank::werte` auf dem von Hand gelesenen Fenster ergibt. Mit Sprüngen in
    /// beide Richtungen, für drei Stufen der Tabelle.
    #[test]
    fn lies_bank_rechnet_die_bank_und_der_ring_aendert_nichts() {
        let tabelle = bank_tabelle();
        let q = quelle(8_000, 7);
        for (skala, schritt) in [(0.5, 2.0), (2f64.powf(-1.0 / 16.0), 1.2), (0.25, 4.0)] {
            let bank = tabelle.waehle(skala, 0.0).expect("Stufe der Leiter");
            let mut scratch = vec![0.0f32; bank.breite()];
            let mut warm = Lesekopf::mit_kern(kern(), 0.25);
            let mut pos = 300.0f64;
            let mut spruenge = 0;
            for n in 0..800 {
                if n % 97 == 96 {
                    pos = if n % 2 == 0 {
                        pos - 2_000.0
                    } else {
                        pos + 1_500.0
                    };
                    spruenge += 1;
                }
                let ganz = pos.floor();
                let frac = pos - ganz;
                let a = warm.lies_bank(bank, ganz as i64, frac, lies_aus(&q));
                let mut kalt = Lesekopf::mit_kern(kern(), 0.25);
                let b = kalt.lies_bank(bank, ganz as i64, frac, lies_aus(&q));
                let (links, rechts) = bank_fenster(&q, bank, ganz as i64);
                let c = bank.werte(&links, &rechts, frac, &mut scratch);
                assert_eq!(a.map(bits), b.map(bits), "Skala {skala}, Stelle {pos}");
                assert_eq!(a.map(bits), Some(bits(c)), "Skala {skala}, Stelle {pos}");
                pos += schritt;
            }
            assert!(spruenge > 4, "der Test muss springen");
        }
    }

    /// Die Bank braucht keinen Kern, gibt bei einer Lücke `None` und lässt den Ring gültig (der nächste
    /// Aufruf holt nach) — und eine Bank, die breiter ist als Ring und Koeffizientenpuffer dieses Lesekopfs,
    /// gibt `None`, statt außerhalb zu rechnen.
    #[test]
    fn lies_bank_braucht_keinen_kern_gibt_bei_luecke_none_und_lehnt_eine_zu_breite_bank_ab() {
        let tabelle = bank_tabelle();
        let bank = tabelle.waehle(0.5, 0.0).expect("Bank");
        let q = quelle(2_000, 3);
        // Ohne Kern (der Weg `Lesekopf::neu`): rechnet trotzdem.
        let mut ohne = Lesekopf::neu(Stufe::Echtzeit, 0.25);
        assert!(!ohne.hat_kern());
        assert!(ohne.lies_bank(bank, 500, 0.25, lies_aus(&q)).is_some());
        assert!(!ohne.hat_kern(), "die Bank hat den Kern gebaut");
        // Eine Lücke: Frame 700 fehlt, das Fenster um 650 reicht bis 770.
        let mut kopf = Lesekopf::mit_kern(kern(), 0.25);
        let fehlt = std::cell::Cell::new(Some(700i64));
        let mut mit_loch = |i: i64| -> Option<(f32, f32)> {
            if fehlt.get().is_some_and(|f| i >= f) {
                None
            } else {
                lies_aus(&q)(i)
            }
        };
        assert!(kopf.lies_bank(bank, 650, 0.25, &mut mit_loch).is_none());
        assert!(
            kopf.lies_bank(bank, 500, 0.25, &mut mit_loch).is_some(),
            "davor ist alles da"
        );
        fehlt.set(None);
        let a = kopf.lies_bank(bank, 650, 0.25, &mut mit_loch);
        let b = Lesekopf::mit_kern(kern(), 0.25).lies_bank(bank, 650, 0.25, lies_aus(&q));
        assert!(a.is_some());
        assert_eq!(a.map(bits), b.map(bits));
        // Zu breit: Dieser Lesekopf hat Platz für 120 Taps (Skala 1), die Bank braucht 240.
        let mut eng = Lesekopf::mit_kern(kern(), 1.0);
        assert!(eng.lies_bank(bank, 500, 0.25, lies_aus(&q)).is_none());
    }

    /// Keine Allokation im Lauf: `lies_bank` holt nichts vom Haufen — mit Sprüngen und über mehrere
    /// Stufen.
    #[test]
    fn lies_bank_im_lauf_alloziert_nicht_und_ruft_den_kern_nie() {
        let tabelle = bank_tabelle();
        let q = quelle(6_000, 17);
        let mut kopf = Lesekopf::mit_kern(kern(), 0.25);
        kern_rufe_nullen();
        bank_rufe_nullen();
        haufenzaehler::nullen();
        let mut pos = 60.0f64;
        let mut summe = 0.0f32;
        for n in 0..3_000 {
            if n % 500 == 499 {
                pos -= 800.0;
            }
            let skala = [0.5, 2f64.powf(-1.0 / 16.0), 0.25][(n / 1_000) % 3];
            let bank = tabelle.waehle(skala, 0.0).expect("Stufe");
            let ganz = pos.floor();
            if let Some(w) = kopf.lies_bank(bank, ganz as i64, pos - ganz, lies_aus(&q)) {
                summe += w.0 + w.1;
            }
            pos += 1.7;
        }
        std::hint::black_box(summe);
        assert_eq!(
            (haufenzaehler::rufe(), haufenzaehler::freigegeben()),
            (0, 0),
            "lies_bank hat im Lauf den Haufen berührt"
        );
        assert_eq!(bank_rufe(), 3_000, "jede Stelle ist ein Bankruf");
        assert_eq!(kern_rufe(), 0, "die Bank ruft den Kern nie");
        haufenzaehler::nullen();
        let _ = Bank::neu(&kern(), 0.5);
        assert!(
            haufenzaehler::rufe() > 0,
            "das Messgerät sieht den Bau nicht"
        );
    }
}
