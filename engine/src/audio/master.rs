//! Die Master-Kette: alles, was am Summenpunkt sitzt.
//!
//! Echtzeit-Zone.
//!
//! ## Warum ein eigenes Modul
//!
//! `Mixer::rendere` ist die eine Funktion, die jeder anfasst, der etwas am Klang
//! ändert. Lägen Master-Isolator, Master-Filter und Limiter dort als lose Felder,
//! wüchse sie um ein Dutzend Zeilen. Hier liegt die ganze Kette hinter zwei
//! Methoden; in `rendere` stehen davon zwei Zeilen.

use super::dsp::{Band, Filterart, Glaetter, Isolator, Sweep, db_zu_linear, klemme, soft_clip};
use super::oversampling::{
    EINSCHWING_FRAMES as OVERSAMPLING_EINSCHWING_FRAMES,
    LATENZ_FRAMES as OVERSAMPLING_LATENZ_FRAMES, Oversampling4x,
};
use super::truepeak::{TruePeak4x, TruePeakWerte};

/// Zeitkonstante der Master-Bänder — dieselbe wie am Deck.
const TAU_EQ_MS: f32 = 12.0;

/// Höchste Anhebung eines Master-Bandes in Dezibel.
///
/// Neun und nicht sechs wie am Deck: Große Club-Mixer fahren am Master-Isolator +9
/// dB. Nach unten geht es im Isolator-Modus bis zur exakten Null — `knopf_zu_gain`
/// mit `isolator = true` ist quadratisch und erreicht den Anschlag wirklich.
pub const MASTER_BOOST_DB: f32 = 9.0;

/// Die Kette säubert sich selbst, statt vom `Mixer` einmal je Block gerufen zu
/// werden. Zwei Gründe: In `rendere` bleiben damit die zwei Zeilen, und niemand
/// kann den Aufruf vergessen. 480 Frames sind 10 ms bei 48 kHz, eine übliche
/// Blockperiode — also die Rate, die ein Aufruf je Block hätte.
const SAUBER_ALLE: usize = 480;

/// Zeitkonstante der Blende zwischen unbehandelter und isolierter Summe.
///
/// Dieselben 10 ms wie in `dsp/sweep.rs` und aus demselben Grund. Kürzer knackt,
/// länger fühlt sich der Regler träge an.
const TAU_BLENDE_MS: f32 = 10.0;

/// Look-ahead des Limiters in Millisekunden.
pub const LIMITER_LOOKAHEAD_MS: f32 = 1.5;

/// Die grösste Verzögerungsleitung, die je gebraucht wird.
///
/// 1,5 ms bei 192 kHz sind 288 Frames. Ein festes Feld und kein `Vec`: So gibt es
/// im ganzen Modul keinen Heap — auch nicht in `neu`.
pub(super) const MAX_LOOKAHEAD_FRAMES: usize = 288;

/// Die Decke des Limiters: −1,0 dBFS.
const DECKE: f32 = 0.891;

/// Die wählbaren Stufen in Dezibel unter der Decke, wie an einem Club-Mixer.
///
/// Wer 15 wählt, begrenzt bei −16,0 dBFS — das ist kein Schutz mehr, sondern ein
/// Deckel, und genau dafür ist die Stufe da.
pub const LIMITER_STUFEN_DB: [f32; 6] = [0.0, 3.0, 6.0, 9.0, 12.0, 15.0];

/// Zeitkonstante des Anstiegs — wie schnell der Limiter zufasst.
///
/// Ein Drittel des Look-aheads. Der Sinn der Verzögerungsleitung ist, dass die
/// Absenkung fertig ist, bevor die Spitze am Ausgang ankommt: Nach 1,5 ms sind drei
/// Zeitkonstanten vergangen, der Gain steht bei 95 % seines Ziels.
const TAU_ATTACK_MS: f32 = LIMITER_LOOKAHEAD_MS / 3.0;

const TAU_RELEASE_MS: f32 = 100.0;

/// Wie viele Frames die Verzögerungsleitung bei dieser Rate hat.
///
/// Eine Funktion und keine Zahl an zwei Stellen: Der Statusbericht rechnet die
/// sichtbare Latenz aus derselben Formel, mit der die Leitung angelegt
/// wird. Zwei Stellen mit derselben Rundung laufen sonst auseinander.
pub fn lookahead_frames(abtastrate: f32) -> usize {
    if !abtastrate.is_finite() || abtastrate <= 0.0 {
        return 1;
    }
    ((abtastrate * LIMITER_LOOKAHEAD_MS / 1000.0).round() as usize).clamp(1, MAX_LOOKAHEAD_FRAMES)
}

/// Wie viel Latenz der eingeschaltete Limiter bei dieser Rate wirklich
/// hinzufügt, in Millisekunden.
///
/// Gerechnet aus den Frames, nicht aus der Konstante. Bei 44,1 kHz sind 1,5 ms
/// 66,15 Frames; gerundet werden 66 daraus, und das sind 1,497 ms.
pub fn limiter_latenz_ms(abtastrate: f32) -> f32 {
    if !abtastrate.is_finite() || abtastrate <= 0.0 {
        return 0.0;
    }
    lookahead_frames(abtastrate) as f32 / abtastrate * 1000.0
}

/// Look-ahead-Limiter, ausschließlich für den Legacy-Klang älterer Projekte.
///
/// ```text
/// peak    = max(|L|,|R|)                     unverzögert
/// desired = if peak > decke { decke/peak } else { 1.0 }
/// g      += (desired − g) * a_attack         wenn desired < g  (schnell)
/// g      += (desired − g) * a_release        sonst             (100 ms)
/// out     = verzoegerung.lies() * g
/// out     = klemme(out)                      immer, als Netz
/// ```
///
/// Der Trick steht in der ersten Zeile: Gemessen wird das Signal, das noch
/// nicht am Ausgang ist. Bis es dort ankommt, hat der Gain sein Ziel fast
/// erreicht — daher der Name.
#[derive(Debug)]
struct Limiter {
    /// Die Verzögerungsleitung, verschachtelt (links, rechts) je Frame.
    /// In `neu` angelegt, im Callback nur beschrieben und gelesen.
    leitung: [f32; 2 * MAX_LOOKAHEAD_FRAMES],
    laenge: usize,
    /// Schreibstelle in Frames. Was dort steht, ist das älteste — also das,
    /// was jetzt heraus muss.
    schreib: usize,
    /// Der laufende Gain. 1,0 heisst: Der Limiter greift gerade nicht ein.
    g: f32,
    a_attack: f32,
    a_release: f32,
    /// Überblendung zwischen trockenem und begrenztem Weg, 0…1.
    ///
    /// Ohne sie klickt jedes Umschalten: Beim Einschalten spränge der Ausgang auf 0,0,
    /// dann kämen 72 Samples digitale Stille, dann spränge er zurück.
    blende: Glaetter,
    /// Gewählte Stufe. 0 ist aus; dann läuft nur noch die Leitung mit,
    /// und der Ausgang ist der unverzögerte Eingang.
    stufe: u8,
    /// Die Decke dieser Stufe als linearer Faktor.
    decke: f32,
}

impl Limiter {
    fn neu(abtastrate: f32) -> Self {
        Self {
            leitung: [0.0; 2 * MAX_LOOKAHEAD_FRAMES],
            laenge: lookahead_frames(abtastrate),
            schreib: 0,
            g: 1.0,
            a_attack: koeffizient(abtastrate, TAU_ATTACK_MS),
            a_release: koeffizient(abtastrate, TAU_RELEASE_MS),
            blende: Glaetter::neu(abtastrate, TAU_BLENDE_MS, 0.0),
            stufe: 0,
            decke: DECKE,
        }
    }

    /// Wählt die Stufe. 0 ist aus.
    ///
    /// Umgeschaltet wird über die Blende, nicht mit einem Sprung.
    fn setze(&mut self, stufe: u8) {
        let stufe = stufe.min(LIMITER_STUFEN_DB.len() as u8);
        if stufe == self.stufe {
            return;
        }
        let ganz_aus = self.blende.wert() == 0.0;
        self.stufe = stufe;
        self.blende.setze_ziel(if stufe == 0 { 0.0 } else { 1.0 });
        if stufe == 0 {
            return;
        }
        // `db_zu_linear` ist ein `powf` — je Umschaltung, nicht je Sample.
        self.decke = DECKE * db_zu_linear(-LIMITER_STUFEN_DB[stufe as usize - 1]);
        if ganz_aus {
            self.g = 1.0;
        }
    }

    /// Ein Frame.
    #[inline]
    fn schritt(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        // Die Leitung läuft immer mit, auch im Aus-Zustand. Zwei Speicherzugriffe je
        // Frame — dafür steht beim Einschalten die echte Vorgeschichte darin und nicht
        // Stille.
        let i = self.schreib * 2;
        let (alt_l, alt_r) = (self.leitung[i], self.leitung[i + 1]);
        self.leitung[i] = links;
        self.leitung[i + 1] = rechts;
        self.schreib += 1;
        if self.schreib >= self.laenge {
            self.schreib = 0;
        }

        let blende = self.blende.naechstes();
        if blende <= 0.0 {
            // Und der Gain geht auf 1,0 zurück, sobald die Blende wirklich unten ist.
            self.g = 1.0;
            // Aus heisst wirklich aus: unverzögert, ungeregelt, bitgleich.
            return (links, rechts);
        }

        // Die Spitze des unverzögerten Signals — das ist der Look-ahead.
        let spitze = links.abs().max(rechts.abs());
        // Ein NaN käme aus einem Fehler weiter vorn; es dürfte den Gain nicht
        // dauerhaft vergiften. `is_finite` ist billiger als jede Reparatur.
        let ziel = if spitze.is_finite() && spitze > self.decke {
            self.decke / spitze
        } else {
            1.0
        };
        let a = if ziel < self.g {
            self.a_attack
        } else {
            self.a_release
        };
        self.g += (ziel - self.g) * a;

        // Die Klemme ist das Netz: Ein Look-ahead von 1,5 ms fängt fast jede
        // Spitze, aber fast ist am Ausgang zu wenig.
        let (nass_l, nass_r) = (klemme(alt_l * self.g), klemme(alt_r * self.g));
        (
            links + (nass_l - links) * blende,
            rechts + (nass_r - rechts) * blende,
        )
    }

    /// Ob nichts mehr in der Leitung steckt, die Blende steht und der Gain
    /// wieder oben ist.
    ///
    /// Alle drei müssen stimmen, bevor `Mixer::rendere` abkürzen darf.
    ///
    /// Die Leitung zählt auch im Aus-Zustand mit, obwohl der Ausgang sie dann gar
    /// nicht liest.
    fn ruht(&self) -> bool {
        (self.g - 1.0).abs() < 1e-4
            && self.blende.ruht()
            && self.leitung[..self.laenge * 2].iter().all(|x| *x == 0.0)
    }
}

/// Der One-Pole-Koeffizient zu einer Zeitkonstante, wie in `dsp/gain.rs`.
///
/// Nicht von dort geborgt, weil er dort privat ist — und drei Zeilen sind
/// billiger als eine Öffnung, die andere dann auch benutzen.
fn koeffizient(abtastrate: f32, tau_ms: f32) -> f32 {
    let tau_s = tau_ms / 1000.0;
    if !abtastrate.is_finite() || abtastrate <= 0.0 || tau_s <= 0.0 {
        return 1.0;
    }
    1.0 - (-1.0 / (tau_s * abtastrate)).exp()
}

#[cfg(test)]
mod ausgang_tests {
    use super::*;
    use std::f32::consts::TAU;

    fn neu(rate: f32, modus: Mastermodus) -> Masterausgang {
        let mut a = Masterausgang::neu(rate);
        a.setze(modus, 1.0);
        a
    }

    fn signal(n: usize, rate: f32) -> f32 {
        let t = n as f32 / rate;
        0.20 * (TAU * 55.0 * t).sin()
            + 0.13 * (TAU * 220.0 * t).sin()
            + 0.11 * (TAU * 1_703.0 * t).sin()
    }

    #[test]
    fn transparent_ist_die_verzoegerte_referenz_bei_drei_raten_und_blockgroessen() {
        for rate in [44_100.0, 48_000.0, 96_000.0] {
            for block in [128, 480, 1024] {
                let mut a = neu(rate, Mastermodus::Transparent);
                let delay = lookahead_frames(rate);
                for n in 0..12_000 {
                    let x = signal(n, rate);
                    let aus = a.schritt(x, -x * 0.37);
                    let soll = if n < delay {
                        0.0
                    } else {
                        signal(n - delay, rate)
                    };
                    assert!(
                        (aus.0 - soll).abs() <= 1e-6,
                        "rate={rate}, block={block}, frame={n}"
                    );
                    assert!((aus.1 + soll * 0.37).abs() <= 1e-6);
                    if n % block == block - 1 {
                        let m = a.blockende(block);
                        assert_eq!(m.reduktion, 0.0);
                        assert!(m.vor_peak <= 0.44 && m.nach_peak <= 0.44);
                    }
                }
            }
        }
    }

    /// Die gemeldete Latenz ist die gemessene Verzögerung der
    /// Ausgangsstufe — in jedem Modus und auf jeder Stufe.
    ///
    /// Der Impuls ist 0,1 und liegt damit unter jeder Decke dieser Stufen
    /// (die tiefste ist −16 dBFS, also 0,1585): Kein Glied regelt, die
    /// gemessene Verschiebung gehört allein der Verzögerungsleitung.
    ///
    /// Kontrolle: Der Lauf muss beide Antworten wirklich hervorbringen.
    #[test]
    fn gemeldete_ausgangslatenz_ist_die_gemessene_verzoegerung() {
        /// Wie viele Frames später als sein Eingang der Impuls am Ausgang
        /// ansteht.
        fn verzoegerung_frames(rate: f32, modus: Mastermodus, stufe: u8) -> usize {
            let mut a = Masterausgang::neu(rate);
            a.setze(modus, 1.0);
            a.setze_limiter(stufe);
            // Einschwingen in Stille. Die Blende des Legacy-Limiters gleitet mit 10 ms, und
            // erst danach ist der Weg der, den die Anzeige beschreibt.
            for n in 0..(rate * 0.25) as usize {
                assert_eq!(
                    a.schritt(0.0, 0.0),
                    (0.0, 0.0),
                    "rate={rate}, modus={modus:?}, stufe={stufe}, frame={n}"
                );
            }
            let grenze = lookahead_frames(rate) * 3 + 16;
            for n in 0..grenze {
                let x = if n == 0 { 0.1 } else { 0.0 };
                let (l, r) = a.schritt(x, -x);
                if l.abs() > 1e-4 {
                    assert!(
                        (r + l).abs() < 1e-6,
                        "die beiden Kanäle müssen zusammen ankommen: {l} / {r}"
                    );
                    return n;
                }
            }
            panic!("rate={rate}, modus={modus:?}, stufe={stufe}: nach {grenze} Frames kam nichts");
        }

        for rate in [44_100.0_f32, 48_000.0, 96_000.0] {
            let leitung = lookahead_frames(rate);
            let mut gesehen = std::collections::BTreeSet::new();
            for modus in [
                Mastermodus::Transparent,
                Mastermodus::Saturator,
                Mastermodus::Clipper,
                Mastermodus::Legacy,
            ] {
                for stufe in [0_u8, 1, 3, 6] {
                    let gemessen = verzoegerung_frames(rate, modus, stufe);
                    gesehen.insert(gemessen);

                    let gemeldet_ms = ausgang_latenz_ms(rate, modus, stufe);
                    let gemeldet_frames = (gemeldet_ms / 1000.0 * rate).round() as usize;
                    assert_eq!(
                        gemessen, gemeldet_frames,
                        "rate={rate}, modus={modus:?}, stufe={stufe}: gemessen {gemessen} Frames, \
                         gemeldet {gemeldet_ms} ms = {gemeldet_frames} Frames"
                    );

                    // Die Standardqualität darf nichts draufschlagen — nur
                    // 4x tut das, und das ist nicht die Vorgabe.
                    assert_eq!(
                        ausgang_latenz_mit_qualitaet_ms(
                            rate,
                            modus,
                            stufe,
                            Masterqualitaet::Standard
                        ),
                        gemeldet_ms,
                        "rate={rate}, modus={modus:?}, stufe={stufe}"
                    );

                    let erwartet = if modus == Mastermodus::Legacy && stufe == 0 {
                        0
                    } else {
                        leitung
                    };
                    assert_eq!(
                        gemessen, erwartet,
                        "rate={rate}, modus={modus:?}, stufe={stufe}"
                    );
                }
            }
            assert_eq!(
                gesehen,
                std::collections::BTreeSet::from([0, leitung]),
                "rate={rate}: die Messung muss beide Antworten hervorbringen, \
                 sonst belegt ihre Übereinstimmung nichts"
            );
        }
    }

    #[test]
    fn peak_hold_haelt_jeden_impuls_bis_zur_ausgabe_stereogekoppelt() {
        for rate in [44_100.0, 48_000.0, 96_000.0] {
            let delay = lookahead_frames(rate);
            for offset in [0, 1, delay - 1, delay, delay + 1, 3 * delay] {
                for amplitude in [2.0, -4.0, 32.0, 1_000_000.0] {
                    let mut a = neu(rate, Mastermodus::Transparent);
                    for n in 0..offset + delay + 3 {
                        let x = if n == offset { amplitude } else { 0.0 };
                        let y = a.schritt(x, -0.25 * x);
                        if n == offset + delay {
                            assert!(
                                (y.0.abs() - DECKE).abs() < 1e-6,
                                "rate={rate}, frame={n}, peak={}",
                                y.0
                            );
                            assert!((y.1 + y.0 * 0.25).abs() < 1e-6);
                        } else {
                            assert_eq!(y, (0.0, 0.0));
                        }
                    }
                }
            }
        }
    }

    #[test]
    fn fenstermaximum_stimmt_mit_unabhaengiger_vollsuche_auch_beim_zaehlerueberlauf() {
        for rate in [44_100.0, 48_000.0, 96_000.0, 192_000.0] {
            let mut s = Spitzenschutz::neu(rate);
            s.zeit = u64::MAX - 6;
            let mut referenz = std::collections::VecDeque::new();
            let mut zufall = 17_u32;
            for n in 0..5_000 {
                zufall = zufall.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let peak = match n % 5 {
                    0 => n as f32,
                    1 => 5_000.0 - n as f32,
                    _ => (zufall & 0xffff) as f32,
                };
                referenz.push_back(peak);
                if referenz.len() > s.laenge + 1 {
                    referenz.pop_front();
                }
                let erwartet = referenz.iter().copied().fold(0.0_f32, f32::max);
                assert_eq!(s.fensterspitze(peak), erwartet);
                assert!(s.anzahl <= s.laenge + 1);
            }
        }
    }

    #[test]
    fn release_beginnt_nach_der_spitze_und_erholt_sich_mit_100_ms() {
        let rate = 48_000.0;
        let mut a = neu(rate, Mastermodus::Transparent);
        let delay = lookahead_frames(rate);
        for n in 0..=delay {
            a.schritt(if n == 0 { 4.0 } else { 0.0 }, 0.0);
        }
        let start = a.schutz.gain;
        assert!((start - DECKE / 4.0).abs() < 1e-6);
        let mut vorher = start;
        for _ in 0..4_800 {
            a.schritt(0.0, 0.0);
            assert!(a.schutz.gain >= vorher && a.schutz.gain <= 1.0);
            vorher = a.schutz.gain;
        }
        let erwartet = 1.0 - (1.0 - start) * (-1.0_f32).exp();
        assert!((a.schutz.gain - erwartet).abs() < 0.001);
        for _ in 0..48_000 {
            a.schritt(0.0, 0.0);
        }
        assert!(a.ruht());
    }

    #[test]
    fn harte_kicks_und_multiton_bleiben_begrenzt_und_unabhaengig_vom_block() {
        for rate in [44_100.0, 48_000.0, 96_000.0] {
            for modus in [
                Mastermodus::Transparent,
                Mastermodus::Saturator,
                Mastermodus::Clipper,
            ] {
                let mut a = neu(rate, modus);
                let mut b = neu(rate, modus);
                a.setze(modus, 8.0);
                b.setze(modus, 8.0);
                let mut max_peak = 0.0_f32;
                for n in 0..24_000 {
                    let t = n as f32 / rate;
                    let kick_t = t % 0.125;
                    let x = 6.0
                        * (-kick_t * 28.0).exp()
                        * (TAU * (52.0 * kick_t + 40.0 * kick_t * kick_t)).sin()
                        + 1.5 * signal(n, rate);
                    let ya = a.schritt(x, -x * 0.37);
                    let yb = b.schritt(x, -x * 0.37);
                    assert_eq!(ya, yb, "DSP ist unabhängig von der Messblockgröße");
                    assert!(ya.0.is_finite() && ya.1.is_finite());
                    assert!(ya.0.abs().max(ya.1.abs()) <= DECKE + 1e-6);
                    if modus == Mastermodus::Transparent {
                        assert!((ya.1 + ya.0 * 0.37).abs() < 1e-6);
                    }
                    max_peak = max_peak.max(ya.0.abs()).max(ya.1.abs());
                    if n % 128 == 127 {
                        a.blockende(128);
                    }
                    if n % 1024 == 1023 {
                        b.blockende(1024);
                    }
                }
                assert!(max_peak > 0.85, "der Schutz erhält hörbaren Pegel");
            }
        }
    }

    #[test]
    fn modus_drive_und_threshold_gleiten_bei_laufendem_signal() {
        let mut a = neu(48_000.0, Mastermodus::Transparent);
        for _ in 0..8_000 {
            a.schritt(0.4, -0.2);
        }
        let mut vorher = a.schritt(0.4, -0.2).0;
        for (modus, drive, stufe) in [
            (Mastermodus::Saturator, 15.848_932, 0),
            (Mastermodus::Clipper, 2.0, 0),
            (Mastermodus::Transparent, 1.0, 3),
            (Mastermodus::Legacy, 1.0, 0),
            (Mastermodus::Transparent, 1.0, 0),
        ] {
            a.setze(modus, drive);
            a.setze_limiter(stufe);
            for _ in 0..8_000 {
                let y = a.schritt(0.4, -0.2).0;
                assert!(
                    (y - vorher).abs() < 0.025,
                    "Modus-/Drive-Schritt: {}",
                    (y - vorher).abs()
                );
                vorher = y;
            }
        }
        assert!((vorher - 0.4).abs() < 1e-4);
    }

    #[test]
    fn legacy_bewahrt_den_bisherigen_klang_sample_fuer_sample() {
        let mut alt = Limiter::neu(48_000.0);
        let mut neu = Masterausgang::neu(48_000.0);
        for n in 0..20_000 {
            if n % 4_000 == 0 {
                let stufe = [0, 1, 3, 0, 6][n / 4_000];
                alt.setze(stufe);
                neu.setze_limiter(stufe);
            }
            let x = 6.0 * signal(n, 48_000.0);
            let vorher = alt.schritt(x, -x * 0.37);
            let erwartet = (klemme(soft_clip(vorher.0)), klemme(soft_clip(vorher.1)));
            let jetzt = neu.schritt(x, -x * 0.37);
            assert_eq!(
                (jetzt.0.to_bits(), jetzt.1.to_bits()),
                (erwartet.0.to_bits(), erwartet.1.to_bits())
            );
        }
    }

    #[test]
    fn messwerte_erfassen_vor_nach_und_reduktion_ohne_lesenden_verbrauch() {
        let mut a = neu(48_000.0, Mastermodus::Transparent);
        let delay = lookahead_frames(48_000.0);
        let mut peak = 0.0_f32;
        for n in 0..=delay {
            let y = a.schritt(if n == 0 { 4.0 } else { 0.0 }, 0.0);
            peak = peak.max(y.0.abs());
        }
        let m = a.blockende(delay + 1);
        assert_eq!(m.vor_peak, 4.0);
        assert_eq!(m.nach_peak, peak);
        assert!((m.reduktion - (1.0 - DECKE / 4.0)).abs() < 1e-6);
        // Stille-Schnellpfad: keine schritt-Aufrufe, dennoch zeitlicher Abfall.
        let still = a.blockende(14_400);
        assert_eq!(still.vor_peak, 0.0);
        assert_eq!(still.nach_peak, 0.0);
        assert!((still.reduktion - m.reduktion * (-1.0_f32).exp()).abs() < 0.001);
    }

    #[test]
    fn true_peak_misst_den_finalen_stereoausgang_und_trennt_sample_peak() {
        let mut a = neu(48_000.0, Mastermodus::Transparent);
        for n in 0..4096 {
            // fs/4 mit 45 Grad Versatz: Die Samples bleiben deutlich unter
            // dem kontinuierlichen Scheitel und belegen den Messort hinter
            // Schutz und Moduswahl.
            let x = 0.8 * (TAU * 0.25 * n as f32 + TAU / 8.0).sin();
            a.schritt(x, -x * 0.25);
        }
        let m = a.blockende(4096);
        assert_eq!(m.true_peak_block.sample_peak[0], f64::from(m.nach_peak));
        assert!(m.true_peak_block.true_peak[0] > m.true_peak_block.sample_peak[0] * 1.3);
        assert!(
            (m.true_peak_block.true_peak[1] / m.true_peak_block.true_peak[0] - 0.25).abs() < 1e-12
        );
        assert_eq!(m.true_peak_gehalten, m.true_peak_block);
    }

    #[test]
    fn true_peak_block_hold_und_quittieren_haben_getrennte_lebenszeiten() {
        let mut a = neu(48_000.0, Mastermodus::Transparent);
        let mut referenz = neu(48_000.0, Mastermodus::Transparent);
        for n in 0..1024 {
            let x = signal(n, 48_000.0);
            assert_eq!(a.schritt(x, -x * 0.37), referenz.schritt(x, -x * 0.37));
        }
        let erster_block = a.blockende(1024);
        let referenz_block = referenz.blockende(1024);
        assert_eq!(erster_block.true_peak_block, referenz_block.true_peak_block);

        let leerer_block = a.blockende(0);
        assert_eq!(leerer_block.true_peak_block, TruePeakWerte::default());
        assert_eq!(
            leerer_block.true_peak_gehalten,
            erster_block.true_peak_gehalten
        );

        a.quittiere();
        assert_eq!(a.true_peak.auslesen(), TruePeakWerte::default());
        for n in 1024..1040 {
            let x = signal(n, 48_000.0);
            assert_eq!(a.schritt(x, -x * 0.37), referenz.schritt(x, -x * 0.37));
        }
        assert_eq!(
            a.blockende(16).true_peak_block,
            referenz.blockende(16).true_peak_block
        );
    }

    #[test]
    fn true_peak_blockende_fuehrt_fehlende_frames_als_stille_nach() {
        use super::super::truepeak::TAPS_PRO_PHASE;

        let mut schnellpfad = neu(48_000.0, Mastermodus::Legacy);
        let mut referenz = neu(48_000.0, Mastermodus::Legacy);
        for x in [0.72, -0.31, 0.18] {
            assert_eq!(
                schnellpfad.schritt(x, -x * 0.4),
                referenz.schritt(x, -x * 0.4)
            );
        }
        for _ in 0..TAPS_PRO_PHASE {
            referenz.schritt(0.0, 0.0);
        }

        let frames = 3 + TAPS_PRO_PHASE;
        let automatisch = schnellpfad.blockende(frames);
        let ausdruecklich = referenz.blockende(frames);
        assert_eq!(automatisch.true_peak_block, ausdruecklich.true_peak_block);
        assert_eq!(
            automatisch.true_peak_gehalten,
            ausdruecklich.true_peak_gehalten
        );
        assert!(schnellpfad.true_peak.ruht());
        assert!(referenz.true_peak.ruht());
    }

    #[test]
    fn true_peak_zaehlt_gerenderte_nullframes_ohne_doppelte_stille() {
        use super::super::truepeak::TAPS_PRO_PHASE;

        let mut a = neu(48_000.0, Mastermodus::Legacy);
        a.schritt(0.75, -0.25);
        a.blockende(1);

        let halber_nachlauf = TAPS_PRO_PHASE / 2;
        for _ in 0..halber_nachlauf {
            a.schritt(0.0, 0.0);
        }
        a.blockende(halber_nachlauf);
        assert!(
            !a.true_peak.ruht(),
            "blockende darf bereits gerenderte Nullframes nicht erneut einspeisen"
        );

        for _ in halber_nachlauf..TAPS_PRO_PHASE {
            a.schritt(0.0, 0.0);
        }
        a.blockende(TAPS_PRO_PHASE - halber_nachlauf);
        assert!(a.true_peak.ruht());
    }

    #[test]
    fn true_peak_reiner_stilleblock_erfasst_und_leert_den_fir_nachlauf() {
        use super::super::truepeak::TAPS_PRO_PHASE;

        let mut a = neu(48_000.0, Mastermodus::Legacy);
        a.schritt(0.75, -0.25);
        a.blockende(1);
        assert!(!a.true_peak.ruht());

        let stille = a.blockende(TAPS_PRO_PHASE);
        assert_eq!(stille.true_peak_block.sample_peak, [0.0, 0.0]);
        assert!(stille.true_peak_block.true_peak[0] > 0.0);
        assert!(stille.true_peak_block.true_peak[1] > 0.0);
        assert!(a.true_peak.ruht());
    }

    #[test]
    fn true_peak_fir_nachlauf_ist_teil_des_ruhezustands() {
        use super::super::truepeak::TAPS_PRO_PHASE;

        let mut a = neu(48_000.0, Mastermodus::Transparent);
        assert!(a.ruht());
        a.true_peak.schritt(0.5, -0.25);
        assert!(!a.ruht());
        for _ in 0..TAPS_PRO_PHASE {
            a.true_peak.schritt(0.0, 0.0);
        }
        assert!(a.ruht());
    }

    #[test]
    fn ungueltige_samples_und_extreme_endliche_pegel_bleiben_begrenzt() {
        let mut a = neu(48_000.0, Mastermodus::Transparent);
        for x in [
            f32::NAN,
            f32::INFINITY,
            f32::NEG_INFINITY,
            f32::MAX,
            -f32::MAX,
        ] {
            let y = a.schritt(x, -x);
            assert!(y.0.is_finite() && y.1.is_finite());
            assert!(y.0.abs().max(y.1.abs()) <= DECKE);
        }
        for _ in 0..96_000 {
            let y = a.schritt(0.0, 0.0);
            assert!(y.0.is_finite() && y.1.is_finite());
            assert!(y.0.abs().max(y.1.abs()) <= DECKE);
        }
        assert!(a.ruht());
    }

    #[test]
    fn qualitaetswechsel_schaltet_nur_in_digitaler_stille_um() {
        let rate = 48_000.0;
        let mut a = Masterausgang::neu(rate);
        a.setze_mit_qualitaet(Mastermodus::Saturator, 3.0, Masterqualitaet::Standard);
        for _ in 0..2_000 {
            a.schritt(0.35, -0.2);
        }

        a.setze_mit_qualitaet(Mastermodus::Clipper, 3.0, Masterqualitaet::Oversampled4x);
        assert!(a.qualitaetswechsel_laeuft());
        assert_eq!(a.wechsel_ziel.modus, Mastermodus::Clipper);
        assert_eq!(
            a.wechsel_ziel.qualitaet,
            Masterqualitaet::Oversampled4x,
            "Sollwert ist bereits angenommen"
        );
        assert_eq!(
            a.qualitaet(),
            Masterqualitaet::Standard,
            "Istwert bleibt bis zum stummen Umschaltpunkt alt"
        );
        let mut vorher = a.schritt(0.35, -0.2).0;
        let waehrend = a.blockende(1);
        assert_eq!(waehrend.modus, Mastermodus::Saturator);
        assert_eq!(waehrend.qualitaet, Masterqualitaet::Standard);
        assert!(waehrend.qualitaetswechsel_laeuft);
        assert!(!waehrend.oversampling_aktiv);
        let mut umgeschaltet = false;
        let mut stille_frames = 0usize;
        for _ in 0..3_000 {
            let vorherige_qualitaet = a.qualitaet;
            let y = a.schritt(0.35, -0.2).0;
            if a.qualitaet != vorherige_qualitaet {
                assert_eq!(a.qualitaets_gain, 0.0);
                assert_eq!(a.qualitaet, Masterqualitaet::Oversampled4x);
                umgeschaltet = true;
            }
            if umgeschaltet && a.qualitaets_gain == 0.0 {
                stille_frames += 1;
            }
            assert!(
                (y - vorher).abs() < 0.01,
                "kein Sample-Sprung beim 1x/4x-Wechsel: {} -> {}, gain={}, phase={:?}, qualitaet={:?}",
                vorher,
                y,
                a.qualitaets_gain,
                a.qualitaetsphase,
                a.qualitaet,
            );
            vorher = y;
        }
        assert!(umgeschaltet);
        assert!(stille_frames >= OVERSAMPLING_LATENZ_FRAMES);
        assert_eq!(a.qualitaet(), Masterqualitaet::Oversampled4x);
        assert!(!a.qualitaetswechsel_laeuft());
        assert_eq!(a.qualitaets_gain, 1.0);
        let bestaetigt = a.blockende(3_000);
        assert_eq!(bestaetigt.modus, Mastermodus::Clipper);
        assert_eq!(bestaetigt.qualitaet, Masterqualitaet::Oversampled4x);
        assert!(!bestaetigt.qualitaetswechsel_laeuft);
        assert!(bestaetigt.oversampling_aktiv);

        // Gegenrichtung: Auch 4x -> 1x darf erst am Nullpunkt umstellen.
        a.setze_mit_qualitaet(Mastermodus::Saturator, 2.0, Masterqualitaet::Standard);
        let mut zurueck = false;
        for _ in 0..3_000 {
            let vorherige_qualitaet = a.qualitaet;
            a.schritt(0.35, -0.2);
            if a.qualitaet != vorherige_qualitaet {
                assert_eq!(a.qualitaets_gain, 0.0);
                zurueck = true;
            }
        }
        assert!(zurueck);
        assert_eq!(a.qualitaet(), Masterqualitaet::Standard);
        assert!(!a.qualitaetswechsel_laeuft());
    }

    #[test]
    fn integrierter_4x_saturator_reduziert_alias_um_mindestens_20_db() {
        fn amplitude(samples: &[f32], norm_frequenz: f64) -> f64 {
            let mut re = 0.0;
            let mut im = 0.0;
            for (n, &x) in samples.iter().enumerate() {
                let phase = std::f64::consts::TAU * norm_frequenz * n as f64;
                re += f64::from(x) * phase.cos();
                im += f64::from(x) * phase.sin();
            }
            (re * re + im * im).sqrt() * 2.0 / samples.len() as f64
        }

        let mut standard = Masterausgang::neu(48_000.0);
        let mut vierfach = Masterausgang::neu(48_000.0);
        standard.setze_mit_qualitaet(Mastermodus::Saturator, 3.0, Masterqualitaet::Standard);
        vierfach.setze_mit_qualitaet(Mastermodus::Saturator, 3.0, Masterqualitaet::Oversampled4x);
        let mut eins = Vec::with_capacity(4_096);
        let mut vier = Vec::with_capacity(4_096);
        for n in 0..5_120 {
            let x = 0.8 * (std::f32::consts::TAU * (3.0 / 16.0) * n as f32).sin();
            let y1 = standard.schritt(x, x).0;
            let y4 = vierfach.schritt(x, x).0;
            if n >= 1_024 {
                eins.push(y1);
                vier.push(y4);
            }
        }
        let grund = 3.0 / 16.0;
        let alias = 7.0 / 16.0;
        let eins_db = 20.0 * (amplitude(&eins, alias) / amplitude(&eins, grund)).log10();
        let vier_db = 20.0 * (amplitude(&vier, alias) / amplitude(&vier, grund)).log10();
        println!(
            "integrierter Saturator: 1x={eins_db:.2} dBc, 4x={vier_db:.2} dBc, Verbesserung={:.2} dB",
            eins_db - vier_db
        );
        assert!(eins_db - vier_db >= 20.0);
        assert!(amplitude(&vier, grund) > 0.1);
    }

    #[test]
    fn samplepfad_und_qualitaetswechsel_allozieren_und_freigeben_nichts() {
        let mut a = Masterausgang::neu(48_000.0);
        a.setze_mit_qualitaet(Mastermodus::Clipper, 4.0, Masterqualitaet::Standard);
        for _ in 0..1_000 {
            a.schritt(0.4, -0.2);
        }
        crate::haufenzaehler::nullen();
        a.setze_mit_qualitaet(Mastermodus::Clipper, 4.0, Masterqualitaet::Oversampled4x);
        for n in 0..2_000 {
            let x = (std::f32::consts::TAU * 997.0 * n as f32 / 48_000.0).sin() * 0.4;
            std::hint::black_box(a.schritt(x, -x * 0.5));
        }
        let allokationen = crate::haufenzaehler::rufe();
        let bytes = crate::haufenzaehler::gezaehlt();
        let freigegeben = crate::haufenzaehler::freigegeben();
        println!(
            "Echtzeitpfad: {allokationen} Allokationen, {bytes} Byte, {freigegeben} Freigaben"
        );
        assert_eq!(
            allokationen, 0,
            "{allokationen} Heap-Anforderungen, {bytes} Byte"
        );
        assert_eq!(bytes, 0);
        assert_eq!(freigegeben, 0);
    }

    #[test]
    #[ignore = "gezielte Laufzeitmessung ohne parallele Builds"]
    fn master_ausgang_laufzeit_drei_stereoausgaenge() {
        let rate = 48_000.0;
        let frames = 480;
        let periode_us = frames as f64 / f64::from(rate) * 1e6;
        println!(
            "Drei Stereo-Ausgangsstufen Master/Cue/Booth, 48 kHz, 480 Frames, {}",
            std::env::var("PROCESSOR_IDENTIFIER").unwrap_or_default()
        );
        for (modus, qualitaet) in [
            (Mastermodus::Transparent, Masterqualitaet::Standard),
            (Mastermodus::Saturator, Masterqualitaet::Standard),
            (Mastermodus::Clipper, Masterqualitaet::Standard),
            (Mastermodus::Legacy, Masterqualitaet::Standard),
            (Mastermodus::Saturator, Masterqualitaet::Oversampled4x),
            (Mastermodus::Clipper, Masterqualitaet::Oversampled4x),
        ] {
            let mut ausgaenge: [Masterausgang; 3] = std::array::from_fn(|_| {
                let mut a = Masterausgang::neu(rate);
                a.setze_mit_qualitaet(modus, 1.0, qualitaet);
                a
            });
            let eingang: Vec<_> = (0..frames).map(|n| 4.0 * signal(n, rate)).collect();
            let mut zeiten = Vec::with_capacity(300);
            for block in 0..320 {
                let start = std::time::Instant::now();
                for &x in &eingang {
                    for a in &mut ausgaenge {
                        std::hint::black_box(a.schritt(x, -x * 0.37));
                    }
                }
                for a in &mut ausgaenge {
                    std::hint::black_box(a.blockende(frames));
                }
                if block >= 20 {
                    zeiten.push(start.elapsed().as_secs_f64() * 1e6);
                }
            }
            zeiten.sort_by(f64::total_cmp);
            let p95 = zeiten[zeiten.len() * 95 / 100];
            println!(
                "{modus:?}/{qualitaet:?}: p50={:.1} us, p95={p95:.1} us ({:.2}% der 10-ms-Periode), max={:.1} us",
                zeiten[150],
                p95 / periode_us * 100.0,
                zeiten[299]
            );
            assert!(
                p95 < periode_us * 0.2,
                "die drei Ausgangsstufen erhalten zusammen höchstens 20% der Callbackperiode"
            );
        }
    }

    /// Kleine eigene Signale, ausdrücklich erst beim gezielten Export.
    /// Vier RMS-angeglichene Stereo-WAVs (48 kHz, 16 Bit, je 2 s) und Kennwerte.
    #[test]
    #[ignore = "erzeugt auf ausdrücklichen Aufruf synthetische Hörreferenzen"]
    fn schreibe_master_referenzdateien() {
        use std::io::Write;
        let stamp = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .unwrap()
            .as_millis();
        let ziel = std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
            .join("../target/proben")
            .join(format!("master-referenz-{stamp}"));
        std::fs::create_dir_all(&ziel).unwrap();
        let rate = 48_000_u32;
        let frames = rate as usize * 2;
        let mut bericht = String::from(
            "Eigene synthetische Referenz, 48 kHz/16 Bit Stereo, 2 s.\nAlle Dateien auf Stereo-RMS 0.12 angeglichen; gleicher Abhörpegel.\nPeakwerte sind Sample-Peaks. Keine True-Peak-/Aliasfreiheitszusage.\n",
        );
        for (name, modus) in [
            ("transparent", Mastermodus::Transparent),
            ("saturator", Mastermodus::Saturator),
            ("clipper", Mastermodus::Clipper),
            ("legacy", Mastermodus::Legacy),
        ] {
            let mut a = neu(rate as f32, modus);
            a.setze(modus, 4.0);
            let mut werte = Vec::with_capacity(frames * 2);
            let mut peak = 0.0_f32;
            for n in 0..frames {
                let t = n as f32 / rate as f32;
                let kt = t % 0.125;
                let x = 2.4 * (-kt * 30.0).exp() * (TAU * (55.0 * kt + 25.0 * kt * kt)).sin()
                    + signal(n, rate as f32);
                let (l, r) = a.schritt(x, x * 0.75);
                peak = peak.max(l.abs()).max(r.abs());
                werte.extend([l, r]);
            }
            let rms = (werte.iter().map(|x| f64::from(*x).powi(2)).sum::<f64>()
                / werte.len() as f64)
                .sqrt();
            let faktor = 0.12 / rms;
            assert!(f64::from(peak) * faktor < 1.0);
            let bytes = werte.len() as u32 * 2;
            let mut f = std::fs::OpenOptions::new()
                .write(true)
                .create_new(true)
                .open(ziel.join(format!("{name}.wav")))
                .unwrap();
            f.write_all(b"RIFF").unwrap();
            f.write_all(&(36 + bytes).to_le_bytes()).unwrap();
            f.write_all(b"WAVEfmt ").unwrap();
            f.write_all(&16_u32.to_le_bytes()).unwrap();
            f.write_all(&1_u16.to_le_bytes()).unwrap();
            f.write_all(&2_u16.to_le_bytes()).unwrap();
            f.write_all(&rate.to_le_bytes()).unwrap();
            f.write_all(&(rate * 4).to_le_bytes()).unwrap();
            f.write_all(&4_u16.to_le_bytes()).unwrap();
            f.write_all(&16_u16.to_le_bytes()).unwrap();
            f.write_all(b"data").unwrap();
            f.write_all(&bytes.to_le_bytes()).unwrap();
            // Ein gepufferter Schreibzugriff pro Datei, ausschließlich im Offline-Test.
            let pcm: Vec<u8> = werte
                .iter()
                .flat_map(|x| ((f64::from(*x) * faktor * 32767.0).round() as i16).to_le_bytes())
                .collect();
            f.write_all(&pcm).unwrap();
            bericht.push_str(&format!(
                "{name}: pre-normalize peak={peak:.6}, RMS={rms:.6}, match-gain={faktor:.6}\n"
            ));
        }
        bericht.push_str("Hoere bei gleichem leisen Startpegel: Kick-Attack, Bassnachlauf, hohe Textur; dann bewusst zwischen Transparent und den Farbmodi vergleichen. Numerische RMS-Gleichheit ersetzt keinen subjektiven oder LUFS-Lautheitsabgleich.\n");
        std::fs::write(ziel.join("HOEREN.txt"), bericht).unwrap();
        println!("Referenzen: {}", ziel.display());
    }
}

/// Klangentscheidung am Ausgang. Drei Betriebsarten teilen dieselbe Verzögerung.
/// Legacy hat seinen eigenen Limiter samt kubischer Kennlinie.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Mastermodus {
    #[default]
    Transparent,
    Saturator,
    Clipper,
    Legacy,
}

/// Rechenqualitaet der bewusst nichtlinearen Master-Farbmodi.
///
/// `Standard` ist die rueckwaertskompatible Vorgabe. `Oversampled4x` wirkt
/// ausschliesslich auf Saturator und Clipper; Signalweg und Latenz von Transparent
/// und Legacy aendern sich nicht.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default, serde::Serialize, serde::Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Masterqualitaet {
    #[default]
    Standard,
    Oversampled4x,
}

impl Masterqualitaet {
    #[inline]
    fn ist_aktiv(self, modus: Mastermodus) -> bool {
        self == Self::Oversampled4x
            && matches!(modus, Mastermodus::Saturator | Mastermodus::Clipper)
    }
}

/// Latenz des eingeschwungenen Ausgangsmodus; Quelle für die Statusanzeige.
pub fn ausgang_latenz_ms(rate: f32, modus: Mastermodus, limiter_stufe: u8) -> f32 {
    if modus != Mastermodus::Legacy || limiter_stufe > 0 {
        limiter_latenz_ms(rate)
    } else {
        0.0
    }
}

/// Zusaetzliche Latenz der optionalen Klangformung, ohne den Sample-Schutz.
pub fn oversampling_latenz_ms(rate: f32, modus: Mastermodus, qualitaet: Masterqualitaet) -> f32 {
    if qualitaet.ist_aktiv(modus) && rate.is_finite() && rate > 0.0 {
        OVERSAMPLING_LATENZ_FRAMES as f32 / rate * 1000.0
    } else {
        0.0
    }
}

/// Gesamte eingeschwungene DSP-Latenz der Ausgangsstufe.
pub fn ausgang_latenz_mit_qualitaet_ms(
    rate: f32,
    modus: Mastermodus,
    limiter_stufe: u8,
    qualitaet: Masterqualitaet,
) -> f32 {
    ausgang_latenz_ms(rate, modus, limiter_stufe) + oversampling_latenz_ms(rate, modus, qualitaet)
}

/// Lineare Sample-/True-Peaks und stärkste Schutzabsenkung eines Audioblocks.
/// `reduktion` ist 1 − Gain; der Steuerthread berechnet daraus die dB-Anzeige.
/// `true_peak_block` gehört nur zum beendeten Block.
#[derive(Debug, Default, Clone, Copy)]
pub struct Mastermessung {
    pub vor_peak: f32,
    pub nach_peak: f32,
    pub reduktion: f32,
    pub true_peak_block: TruePeakWerte,
    pub true_peak_gehalten: TruePeakWerte,
    /// Tatsaechlich im Callback wirksamer Wert, nicht der Sollwert des
    /// Steuerpfads. Waehrend des Ausblendens bleibt der alte Wert stehen.
    pub modus: Mastermodus,
    pub qualitaet: Masterqualitaet,
    pub qualitaetswechsel_laeuft: bool,
    pub oversampling_aktiv: bool,
}

const PEAK_PLATZ: usize = MAX_LOOKAHEAD_FRAMES + 1;

/// Peak-Hold über das vollständige Fenster [Ausgabesample, neuestes Sample].
/// Eine monotone, fest allozierte Deque ersetzt die Suche über alle Samples:
/// Jeder Eintrag wird einmal aufgenommen und einmal entfernt. Selbst der
/// einzelne Worst Case ist durch PEAK_PLATZ begrenzt, unabhängig vom Block.
#[derive(Debug)]
struct Spitzenschutz {
    leitung: [[f32; 2]; MAX_LOOKAHEAD_FRAMES],
    laenge: usize,
    schreib: usize,
    zeit: u64,
    spitzen: [f32; PEAK_PLATZ],
    zeiten: [u64; PEAK_PLATZ],
    anfang: usize,
    anzahl: usize,
    gain: f32,
    attack_schritt: f32,
    release: f32,
    decke: Glaetter,
}

impl Spitzenschutz {
    fn neu(rate: f32) -> Self {
        Self {
            leitung: [[0.0; 2]; MAX_LOOKAHEAD_FRAMES],
            laenge: lookahead_frames(rate),
            schreib: 0,
            zeit: 0,
            spitzen: [0.0; PEAK_PLATZ],
            zeiten: [0; PEAK_PLATZ],
            anfang: 0,
            anzahl: 0,
            gain: 1.0,
            attack_schritt: 0.0,
            release: koeffizient(rate, TAU_RELEASE_MS),
            decke: Glaetter::neu(rate, TAU_BLENDE_MS, DECKE),
        }
    }

    #[inline]
    fn fensterspitze(&mut self, peak: f32) -> f32 {
        while self.anzahl > 0
            && self.zeit.wrapping_sub(self.zeiten[self.anfang]) > self.laenge as u64
        {
            self.anfang = (self.anfang + 1) % PEAK_PLATZ;
            self.anzahl -= 1;
        }
        while self.anzahl > 0 {
            let hinten = (self.anfang + self.anzahl - 1) % PEAK_PLATZ;
            if self.spitzen[hinten] > peak {
                break;
            }
            self.anzahl -= 1;
        }
        let hinten = (self.anfang + self.anzahl) % PEAK_PLATZ;
        self.spitzen[hinten] = peak;
        self.zeiten[hinten] = self.zeit;
        self.anzahl += 1;
        self.zeit = self.zeit.wrapping_add(1);
        self.spitzen[self.anfang]
    }

    #[inline]
    fn schritt(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        let alt = self.leitung[self.schreib];
        self.leitung[self.schreib] = [links, rechts];
        self.schreib = (self.schreib + 1) % self.laenge;
        let peak = self.fensterspitze(links.abs().max(rechts.abs()));
        let decke = self.decke.naechstes();
        let ziel = if peak > decke { decke / peak } else { 1.0 };
        if ziel < self.gain {
            // Die Rampe erreicht eine neu erkannte Spitze spätestens nach D Schritten. Eine
            // spätere, höhere Spitze verlängert die bereits begonnene Rampe nicht.
            self.attack_schritt = self
                .attack_schritt
                .max((self.gain - ziel) / self.laenge as f32);
            self.gain = (self.gain - self.attack_schritt).max(ziel);
        } else {
            self.attack_schritt = 0.0;
            let vorher = self.gain;
            self.gain += (ziel - self.gain) * self.release;
            // Bei sehr kleinen Resten kann die f32-Addition auf demselben
            // Wert stehen bleiben. Dann ist die Hüllkurve numerisch am Ziel;
            // ohne dieses Einrasten hielte sie den Mixer dauerhaft wach.
            if ziel == 1.0 && (1.0 - self.gain < 1e-4 || self.gain == vorher) {
                self.gain = 1.0;
            }
        }
        // Auch Rundung, ein sinkender Threshold und ein extrem großer
        // endlicher Eingang erhalten dieselbe stereogekoppelte Schutzregel.
        let aus_peak = alt[0].abs().max(alt[1].abs());
        if aus_peak > decke {
            self.gain = self.gain.min(decke / aus_peak);
        }
        (
            (alt[0] * self.gain).clamp(-decke, decke),
            (alt[1] * self.gain).clamp(-decke, decke),
        )
    }

    fn ruht(&self) -> bool {
        self.gain == 1.0
            && self.decke.ruht()
            && self.leitung[..self.laenge].iter().all(|x| *x == [0.0, 0.0])
    }
}

/// Vollständige Ausgangsstufe, auch für getrennte Cue-/Booth-Ausgänge nutzbar.
/// Keine Allokation, Sperre oder transzendente Funktion im Samplepfad. Dauer einer
/// Seite des Qualitaetswechsels.
const QUALITAETS_BLENDE_MS: f32 = 10.0;

fn qualitaets_blend_frames(rate: f32) -> usize {
    if !rate.is_finite() || rate <= 0.0 {
        return 1;
    }
    ((rate * QUALITAETS_BLENDE_MS / 1000.0).round() as usize).max(1)
}

#[inline]
fn soft_clip_f64(x: f64) -> f64 {
    const SKALA: f64 = 1.5;
    let y = x / SKALA;
    if y <= -1.0 {
        -1.0
    } else if y >= 1.0 {
        1.0
    } else {
        SKALA * (y - y * y * y / 3.0)
    }
}

#[derive(Debug, Clone, Copy)]
struct Ausgangsziel {
    modus: Mastermodus,
    drive: f32,
    qualitaet: Masterqualitaet,
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Qualitaetsphase {
    Stabil,
    Ausblenden,
    Vorwaermen,
    Einblenden,
}

/// Vollstaendige Ausgangsstufe fuer Master, Cue und Booth.
/// Keine Allokation, Sperre oder transzendente Funktion im Samplepfad.
#[derive(Debug)]
pub struct Masterausgang {
    legacy: Limiter,
    schutz: Spitzenschutz,
    legacy_anteil: Glaetter,
    saturator_anteil: Glaetter,
    clipper_anteil: Glaetter,
    drive: Glaetter,
    /// Fest allozierter 4x-FIR. Er wird nur in der gewaehlten Qualitaetsstufe
    /// gerechnet und beim Topologiewechsel in digitaler Stille geleert.
    oversampling: Oversampling4x,
    modus: Mastermodus,
    qualitaet: Masterqualitaet,
    wechsel_ziel: Ausgangsziel,
    qualitaetsphase: Qualitaetsphase,
    qualitaets_gain: f32,
    qualitaets_schritt: f32,
    vorwaerm_frames: usize,
    /// Rein lesender Messzweig hinter dem tatsächlich gewählten Ausgang.
    true_peak: TruePeak4x,
    /// Bereits durch [`Masterausgang::schritt`] geführte Frames des laufenden
    /// Callbackblocks. Der Stille-Schnellpfad reicht nur die fehlende Zeit an
    /// den True-Peak-FIR weiter; tatsächlich gerenderte Nullframes zählen mit.
    schritte_im_block: usize,
    gelaufen: bool,
    block: Mastermessung,
    anzeige_reduktion: f32,
    anzeige_abfall: f32,
}

impl Masterausgang {
    /// Kompatibler Initialzustand. Die Projektvorgabe wählt ausdrücklich
    /// Transparent; ein gespeicherter Altstand wählt ausdrücklich Legacy.
    pub fn neu(rate: f32) -> Self {
        Self {
            legacy: Limiter::neu(rate),
            schutz: Spitzenschutz::neu(rate),
            legacy_anteil: Glaetter::neu(rate, TAU_BLENDE_MS, 1.0),
            saturator_anteil: Glaetter::neu(rate, TAU_BLENDE_MS, 0.0),
            clipper_anteil: Glaetter::neu(rate, TAU_BLENDE_MS, 0.0),
            drive: Glaetter::neu(rate, TAU_BLENDE_MS, 1.0),
            oversampling: Oversampling4x::default(),
            modus: Mastermodus::Legacy,
            qualitaet: Masterqualitaet::Standard,
            wechsel_ziel: Ausgangsziel {
                modus: Mastermodus::Legacy,
                drive: 1.0,
                qualitaet: Masterqualitaet::Standard,
            },
            qualitaetsphase: Qualitaetsphase::Stabil,
            qualitaets_gain: 1.0,
            qualitaets_schritt: 1.0 / qualitaets_blend_frames(rate) as f32,
            vorwaerm_frames: 0,
            true_peak: TruePeak4x::default(),
            schritte_im_block: 0,
            gelaufen: false,
            block: Mastermessung::default(),
            anzeige_reduktion: 0.0,
            anzeige_abfall: 1.0 - koeffizient(rate, 300.0),
        }
    }

    /// Drive ist ein bereits umgerechneter linearer Faktor (0 bis +24 dB).
    /// Transparent erhält seinen Originalpegel. Modus und Drive gleiten beim
    /// Spielen mit 10 ms Zeitkonstante; beim Projektstart stehen sie sofort.
    #[cfg(test)]
    pub fn setze(&mut self, modus: Mastermodus, drive: f32) {
        self.setze_mit_qualitaet(modus, drive, Masterqualitaet::Standard);
    }

    /// Setzt Modus, Drive und Qualitaet als einen atomaren Audio-Befehl.
    ///
    /// Ein Wechsel zwischen dem direkten und dem 64 Frames verzoegerten 4x-Pfad mischt
    /// die beiden Pfade nie. Die Stufe blendet zunaechst auf Null, leert und waermt
    /// dort den FIR vor und blendet erst danach wieder ein.
    pub fn setze_mit_qualitaet(
        &mut self,
        modus: Mastermodus,
        drive: f32,
        qualitaet: Masterqualitaet,
    ) {
        self.fordere_ausgang(modus, drive, qualitaet, false);
    }

    /// Dasselbe fuer einen derzeit unverbundenen Cue-/Booth-Weg. Weil dort
    /// kein Sample hoerbar ist, darf der feste FIR unmittelbar zurueckgesetzt
    /// und die neue Topologie ohne eine tote Uebergangsrampe gesetzt werden.
    pub fn setze_mit_qualitaet_sofort(
        &mut self,
        modus: Mastermodus,
        drive: f32,
        qualitaet: Masterqualitaet,
    ) {
        self.fordere_ausgang(modus, drive, qualitaet, true);
    }

    fn fordere_ausgang(
        &mut self,
        modus: Mastermodus,
        drive: f32,
        qualitaet: Masterqualitaet,
        sofort: bool,
    ) {
        if !drive.is_finite() {
            return;
        }
        let ziel = Ausgangsziel {
            modus,
            drive: drive.clamp(1.0, 15.848_932),
            qualitaet,
        };

        if sofort || !self.gelaufen {
            self.uebernehme_ziel(ziel, true);
            self.oversampling.zuruecksetzen();
            self.qualitaetsphase = Qualitaetsphase::Stabil;
            self.qualitaets_gain = 1.0;
            self.vorwaerm_frames = 0;
            return;
        }

        let aktiv_vierfach = self.qualitaet.ist_aktiv(self.modus);
        let ziel_vierfach = ziel.qualitaet.ist_aktiv(ziel.modus);
        if aktiv_vierfach == ziel_vierfach {
            self.uebernehme_ziel(ziel, false);
            if self.qualitaetsphase == Qualitaetsphase::Ausblenden {
                self.qualitaetsphase = Qualitaetsphase::Einblenden;
            }
            return;
        }

        self.wechsel_ziel = ziel;
        self.qualitaetsphase = Qualitaetsphase::Ausblenden;
    }

    fn uebernehme_ziel(&mut self, ziel: Ausgangsziel, sofort: bool) {
        self.modus = ziel.modus;
        self.qualitaet = ziel.qualitaet;
        for (rampe, ziel) in [
            (
                &mut self.legacy_anteil,
                if ziel.modus == Mastermodus::Legacy {
                    1.0
                } else {
                    0.0
                },
            ),
            (
                &mut self.saturator_anteil,
                if ziel.modus == Mastermodus::Saturator {
                    1.0
                } else {
                    0.0
                },
            ),
            (
                &mut self.clipper_anteil,
                if ziel.modus == Mastermodus::Clipper {
                    1.0
                } else {
                    0.0
                },
            ),
            (&mut self.drive, ziel.drive),
        ] {
            if sofort {
                rampe.setze_sofort(ziel);
            } else {
                rampe.setze_ziel(ziel);
            }
        }
    }

    /// Ein begrenzter Kontrollschritt je Audioframe. Er verwendet nur feste
    /// Felder und einfache Arithmetik. Der eigentliche FIR-Warmup geschieht
    /// anschliessend im normalen Signalpfad, waehrend `qualitaets_gain` null
    /// ist.
    #[inline]
    fn qualitaets_kontrolle(&mut self) {
        match self.qualitaetsphase {
            Qualitaetsphase::Stabil => {
                self.qualitaets_gain = 1.0;
            }
            Qualitaetsphase::Ausblenden => {
                self.qualitaets_gain = (self.qualitaets_gain - self.qualitaets_schritt).max(0.0);
                if self.qualitaets_gain == 0.0 {
                    self.uebernehme_ziel(self.wechsel_ziel, true);
                    self.oversampling.zuruecksetzen();
                    // Dieser Frame wird direkt nach dieser Methode bereits durch die neue Topologie
                    // gefuehrt und zaehlt als erster des vollstaendigen FIR- plus
                    // Schutz-Einschwingbereichs. Nicht nur die beiden FIRs, auch die nachgeschaltete
                    // Schutzleitung muss den neuen Verlauf vollstaendig tragen.
                    self.vorwaerm_frames =
                        (OVERSAMPLING_EINSCHWING_FRAMES + self.schutz.laenge).saturating_sub(1);
                    self.qualitaetsphase = if self.vorwaerm_frames == 0 {
                        Qualitaetsphase::Einblenden
                    } else {
                        Qualitaetsphase::Vorwaermen
                    };
                }
            }
            Qualitaetsphase::Vorwaermen => {
                self.qualitaets_gain = 0.0;
                self.vorwaerm_frames = self.vorwaerm_frames.saturating_sub(1);
                if self.vorwaerm_frames == 0 {
                    self.qualitaetsphase = Qualitaetsphase::Einblenden;
                }
            }
            Qualitaetsphase::Einblenden => {
                self.qualitaets_gain = (self.qualitaets_gain + self.qualitaets_schritt).min(1.0);
                if self.qualitaets_gain == 1.0 {
                    self.qualitaetsphase = Qualitaetsphase::Stabil;
                }
            }
        }
    }

    /// Legacy: 0 = Bypass. Übrige Modi: 0/1 = Grundschutz −1 dBFS, höhere Stufen senken
    /// die Sample-Peak-Decke um weitere 3 bis 15 dB.
    pub fn setze_limiter(&mut self, stufe: u8) {
        self.legacy.setze(stufe);
        let index = stufe.saturating_sub(1).min(5) as usize;
        let decke = DECKE * db_zu_linear(-LIMITER_STUFEN_DB[index]);
        if self.gelaufen {
            self.schutz.decke.setze_ziel(decke);
        } else {
            self.schutz.decke.setze_sofort(decke);
        }
    }

    #[inline]
    pub fn schritt(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        self.gelaufen = true;
        self.qualitaets_kontrolle();
        let l = if links.is_finite() { links } else { 0.0 };
        let r = if rechts.is_finite() { rechts } else { 0.0 };
        self.block.vor_peak = self.block.vor_peak.max(l.abs()).max(r.abs());
        let drive = self.drive.naechstes();
        let sat = self.saturator_anteil.naechstes();
        let clip = self.clipper_anteil.naechstes();
        let trocken = (1.0 - sat - clip).max(0.0);
        let gefaerbt = if self.qualitaet.ist_aktiv(self.modus) {
            self.oversampling.schritt(l, r, |links, rechts| {
                let faerbe = |x: f64| {
                    let mut y = x * f64::from(trocken);
                    if sat > 0.0 {
                        y += soft_clip_f64(x * f64::from(drive)) * f64::from(sat);
                    }
                    if clip > 0.0 {
                        y += (x * f64::from(drive)).clamp(-f64::from(DECKE), f64::from(DECKE))
                            * f64::from(clip);
                    }
                    y
                };
                (faerbe(links), faerbe(rechts))
            })
        } else {
            let faerbe = |x: f32| {
                let mut y = x * trocken;
                if sat > 0.0 {
                    y += soft_clip(x * drive) * sat;
                }
                if clip > 0.0 {
                    y += (x * drive).clamp(-DECKE, DECKE) * clip;
                }
                y
            };
            (faerbe(l), faerbe(r))
        };
        let neu = self.schutz.schritt(gefaerbt.0, gefaerbt.1);
        let alt = self.legacy.schritt(l, r);
        let alt_anteil = self.legacy_anteil.naechstes();
        // Endpunkte direkt zurückgeben: Legacy bleibt bitgleich und
        // Transparent bleibt unter seiner Decke exakt verzögertes Original.
        let aus = if alt_anteil == 0.0 {
            neu
        } else {
            let alt = (klemme(soft_clip(alt.0)), klemme(soft_clip(alt.1)));
            if alt_anteil == 1.0 {
                alt
            } else {
                (
                    neu.0 + (alt.0 - neu.0) * alt_anteil,
                    neu.1 + (alt.1 - neu.1) * alt_anteil,
                )
            }
        };
        let aus = (aus.0 * self.qualitaets_gain, aus.1 * self.qualitaets_gain);
        let legacy_gr = (1.0 - self.legacy.g) * self.legacy.blende.wert();
        let gr = (1.0 - self.schutz.gain) * (1.0 - alt_anteil) + legacy_gr * alt_anteil;
        self.block.reduktion = self.block.reduktion.max(gr.clamp(0.0, 1.0));
        self.block.nach_peak = self.block.nach_peak.max(aus.0.abs()).max(aus.1.abs());
        // Ausschließlich den final gewählten Ausgang messen.
        self.true_peak.schritt(aus.0, aus.1);
        self.schritte_im_block = self.schritte_im_block.saturating_add(1);
        aus
    }

    /// Einmal je Callbackblock, einschließlich des Stille-Schnellpfads. Die Anzeige
    /// fällt mit 300 ms zurück; die DSP-Zustände bleiben davon unberührt, und alle
    /// Leser erhalten denselben veröffentlichten Wert. Nach dem tatsächlichen Schritt:
    /// dieselbe Slotadresse, deren PCM der Spitzenschutz gerade
    /// ausgegeben/überschrieben hat.
    pub(crate) fn herkunft_weg(&self) -> super::herkunft::MasterHerkunftWeg {
        let stabil = matches!(self.qualitaetsphase, Qualitaetsphase::Stabil)
            && self.qualitaets_gain == 1.0
            && self.qualitaet == Masterqualitaet::Standard;
        let farblos = self.saturator_anteil.wert() == 0.0 && self.clipper_anteil.wert() == 0.0;
        super::herkunft::MasterHerkunftWeg {
            schutz_slot: if self.schutz.schreib == 0 {
                self.schutz.laenge.saturating_sub(1)
            } else {
                self.schutz.schreib - 1
            },
            neutraler_schutz_eingang: stabil && farblos,
            transparent: stabil
                && farblos
                && self.modus == Mastermodus::Transparent
                && self.legacy_anteil.wert() == 0.0,
            direkt: stabil
                && self.modus == Mastermodus::Legacy
                && self.legacy_anteil.wert() == 1.0
                && self.legacy.blende.wert() == 0.0
                && self.legacy.blende.ruht(),
        }
    }

    pub fn blockende(&mut self, frames: usize) -> Mastermessung {
        let gerenderte_frames = std::mem::take(&mut self.schritte_im_block);
        self.true_peak
            .stille(frames.saturating_sub(gerenderte_frames));
        self.anzeige_reduktion = self.block.reduktion.max(
            self.anzeige_reduktion
                * self
                    .anzeige_abfall
                    .powi(frames.min(i32::MAX as usize) as i32),
        );
        if self.anzeige_reduktion < 1e-6 {
            self.anzeige_reduktion = 0.0;
        }
        let mut messung = std::mem::take(&mut self.block);
        messung.reduktion = self.anzeige_reduktion;
        messung.true_peak_block = self.true_peak.blockende();
        messung.true_peak_gehalten = self.true_peak.auslesen();
        messung.modus = self.modus;
        messung.qualitaet = self.qualitaet;
        messung.qualitaetswechsel_laeuft = self.qualitaetswechsel_laeuft();
        messung.oversampling_aktiv = self.qualitaet.ist_aktiv(self.modus);
        messung
    }

    /// Quittiert nur die gehaltene Anzeige. Blockmessung und FIR-Verlauf
    /// bleiben erhalten, sodass mitten im Ton kein Rekonstruktionssprung
    /// entsteht.
    pub fn quittiere(&mut self) {
        self.true_peak.quittiere();
    }

    /// Der im Audiopfad bereits wirksame Qualitaetswert. Waehrend des
    /// Ausblendens bleibt hier der alte Wert stehen; erst bei Gain null wird
    /// der neue Wert sichtbar.
    /// Der Statusbericht liest die Qualität aus der Telemetrie
    /// (`Mastermessung::qualitaet`); direkt gefragt wird die Stufe nur in den
    /// Proben.
    #[cfg(test)]
    pub fn qualitaet(&self) -> Masterqualitaet {
        self.qualitaet
    }

    pub fn qualitaetswechsel_laeuft(&self) -> bool {
        self.qualitaetsphase != Qualitaetsphase::Stabil
    }

    pub fn ruht(&self) -> bool {
        self.legacy.ruht()
            && self.schutz.ruht()
            && self.legacy_anteil.ruht()
            && self.saturator_anteil.ruht()
            && self.clipper_anteil.ruht()
            && self.drive.ruht()
            && self.qualitaetsphase == Qualitaetsphase::Stabil
            && self.oversampling.ruht()
            && self.true_peak.ruht()
    }
}

/// Alles, was am Summenpunkt sitzt.
#[derive(Debug)]
pub struct Masterkette {
    /// Ein Isolator für links und einer für rechts. Getrennte Zustände — ein
    /// geteilter würde die Kanäle ineinander übersprechen.
    eq: [Isolator; 2],
    /// Die drei gerampten Bandfaktoren. Die Kennlinie rechnet der Steuerpfad.
    eq_gain: [Glaetter; 3],
    /// Der Master-Filter. Ein Objekt, es hält beide Kanäle selbst — seine
    /// Eckfrequenz ist für links und rechts dieselbe.
    ///
    /// Derselbe `Sweep` wie am Deck, mit demselben Typ- und Güte-Bild.
    filter: Sweep,
    /// Überblendung zwischen unbehandelter und isolierter Summe, 0…1.
    ///
    /// Null heisst: Der Eingang geht bitgleich durch. Der Kopfkommentar
    /// dieses Moduls sagt, warum es sie gibt.
    blende: Glaetter,
    /// Der ausdrücklich gewählte Ausgangsklang samt Sample-Peak-Schutz.
    ausgang: Masterausgang,
    /// Zählt bis [`SAUBER_ALLE`], dann werden die Filterzustände gesäubert.
    seit_saeuberung: usize,
}

impl Masterkette {
    /// Baut die Kette. Läuft im Steuer-Thread, nicht im Callback.
    pub fn neu(abtastrate: f32) -> Self {
        Self {
            // `from_fn` und kein Feld-Literal.
            eq: std::array::from_fn(|_| Isolator::neu(abtastrate)),
            // `from_fn`, weil `Glaetter` absichtlich nicht `Copy` ist — ein
            // versehentlich kopierter Glätter schleppte seinen Rampenzustand
            // mit. Startwert 1,0: alle drei Bänder neutral.
            eq_gain: std::array::from_fn(|_| Glaetter::neu(abtastrate, TAU_EQ_MS, 1.0)),
            filter: Sweep::neu(abtastrate),
            blende: Glaetter::neu(abtastrate, TAU_BLENDE_MS, 0.0),
            ausgang: Masterausgang::neu(abtastrate),
            seit_saeuberung: 0,
        }
    }

    /// Setzt einen Bandfaktor. Der Wert kommt fertig gerechnet aus dem Steuerpfad —
    /// hier wird nur noch gerampt.
    ///
    /// Geklemmt wird trotzdem, wie am Deck: Die Alternative wäre ein
    /// unendlicher Faktor im Callback.
    pub fn setze_eq(&mut self, band: Band, gain: f32) {
        // Zuerst auf endlich prüfen, dann klemmen. `f32::clamp` lässt NaN durch — es
        // ist weder kleiner noch grösser als die Grenzen —, und ein NaN im Bandfaktor
        // vergiftet die Weiche dauerhaft: Ab dem ersten NaN gibt sie NaN aus.
        if !gain.is_finite() {
            return;
        }
        // 2,82 ist +9 dB, der obere Anschlag dieses Isolators. Die Grenze
        // liegt darüber, damit ein künftiger Reglerbereich sie nicht
        // stillschweigend abschneidet.
        self.eq_gain[band.index()].setze_ziel(gain.clamp(0.0, 4.0));
    }

    /// Stellt den Master-Filter: Art, Reglerstellung und Güte.
    ///
    /// Erst die Art, dann die Stellung — dieselbe Reihenfolge, die
    /// `geraetewechsel::mischungsbefehle` für die Decks fährt: So deutet ein frisch
    /// umgestellter Filter die Reglerstellung gleich richtig, statt sie zweimal zu
    /// deuten. `Sweep::setze_art` kehrt bei unveränderter Art sofort zurück, kostet
    /// also nichts.
    pub fn setze_filter(&mut self, art: Filterart, stellung: f32, guete: f32) {
        if !stellung.is_finite() || !guete.is_finite() {
            return;
        }
        self.filter.setze_art(art);
        self.filter.stelle(stellung, guete);
    }

    /// Isolator und Filter, ein Frame.
    ///
    /// Steht in `rendere` als eine Zeile, direkt hinter der Deck-Schleife und vor
    /// dem Effekt-Slot.
    #[inline]
    pub fn vor_effekt(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        // Die Denormal-Säuberung gehört an den Anfang eines „Blocks" und
        // nicht mitten hinein — dieselbe Stelle, an der `Mixer::rendere` sie
        // für die Deck-Filter macht.
        self.seit_saeuberung += 1;
        if self.seit_saeuberung >= SAUBER_ALLE {
            self.seit_saeuberung = 0;
            for iso in self.eq.iter_mut() {
                iso.saeubere();
            }
            self.filter.saeubere();
        }

        // Die drei Bandfaktoren einmal je Frame rampen — nicht je Kanal,
        // sonst liefe der linke doppelt so schnell wie der rechte.
        let g_tief = self.eq_gain[Band::Tief.index()].naechstes();
        let g_mitte = self.eq_gain[Band::Mitte.index()].naechstes();
        let g_hoch = self.eq_gain[Band::Hoch.index()].naechstes();

        // Neutral heisst: alle drei Faktoren stehen auf exakt 1,0. Dann
        // gleitet die Blende auf null, und der Eingang geht bitgleich durch.
        let neutral = g_tief == 1.0 && g_mitte == 1.0 && g_hoch == 1.0;
        self.blende.setze_ziel(if neutral { 0.0 } else { 1.0 });
        let blende = self.blende.naechstes();

        // Gerechnet wird immer — die Zustände bleiben warm, auch solange die Blende null ist. Nur so gibt es beim ersten
        // Reglerzug keinen kalten Filter.
        let [eq_links, eq_rechts] = &mut self.eq;
        let (l, r) =
            Isolator::schritt_stereo(eq_links, eq_rechts, links, rechts, g_tief, g_mitte, g_hoch);
        let (iso_l, iso_r) = if blende <= 0.0 {
            (links, rechts)
        } else {
            (links + (l - links) * blende, rechts + (r - rechts) * blende)
        };

        // Der Filter hinter dem Isolator. In der Totzone gibt `Sweep::schritt` seinen
        // Eingang bitgleich zurück — die Vorgabe kostet also nichts als den Aufruf.
        self.filter.schritt(iso_l, iso_r)
    }

    pub(crate) fn herkunft_vor_effekt_neutral(&self) -> bool {
        self.eq_gain.iter().all(|g| g.wert() == 1.0 && g.ruht())
            && self.blende.wert() == 0.0
            && self.blende.ruht()
            && self.filter.herkunft_durchlass()
    }

    pub(crate) fn herkunft_weg(&self) -> super::herkunft::MasterHerkunftWeg {
        self.ausgang.herkunft_weg()
    }

    /// Wählt die Limiter-Stufe. 0 ist aus, 1 bis 6 sind 0/3/6/9/12/15 dB unter der
    /// Decke.
    pub fn setze_limiter(&mut self, stufe: u8) {
        self.ausgang.setze_limiter(stufe);
    }

    pub fn setze_ausgang_mit_qualitaet(
        &mut self,
        modus: Mastermodus,
        drive: f32,
        qualitaet: Masterqualitaet,
    ) {
        self.ausgang.setze_mit_qualitaet(modus, drive, qualitaet);
    }

    #[inline]
    pub fn ausgang(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        self.ausgang.schritt(links, rechts)
    }

    pub fn ausgang_blockende(&mut self, frames: usize) -> Mastermessung {
        self.ausgang.blockende(frames)
    }

    pub fn ausgang_quittiere(&mut self) {
        self.ausgang.quittiere();
    }

    /// Wie `Ausgangsstufe::qualitaet`: im Betrieb kommen beide Zahlen aus der
    /// Telemetrie des Blocks, hier fragen nur die Proben die Kette direkt.
    #[cfg(test)]
    pub fn ausgangsqualitaet(&self) -> Masterqualitaet {
        self.ausgang.qualitaet()
    }

    #[cfg(test)]
    pub fn ausgangsqualitaet_wechselt(&self) -> bool {
        self.ausgang.qualitaetswechsel_laeuft()
    }

    /// Ob die Kette auf Stille Stille gibt und nichts mehr nachklingt.
    ///
    /// Dieselbe Frage wie bei `Sweep::ruht` und aus demselben Grund: Bei Ruhe
    /// steigt `Mixer::rendere` aus, bevor ein einziges `naechstes()` gelaufen
    /// ist. Eine laufende Rampe stünde dann ein und gliete beim nächsten Ton
    /// hörbar los.
    pub fn ruht(&self) -> bool {
        self.eq.iter().all(Isolator::ruht)
            && self.eq_gain.iter().all(Glaetter::ruht)
            && self.blende.ruht()
            && self.filter.ruht()
            && self.ausgang.ruht()
    }
}
