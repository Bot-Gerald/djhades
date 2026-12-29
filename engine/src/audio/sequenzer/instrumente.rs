//! Sub und Acid, zwei Bässe neben dem `Bass` aus `synth.rs`. Echtzeit-Zone. Beide
//! bedienen sich aus den vorhandenen Bausteinen.

use super::stimmen::Huelle;
use super::synth::{Adsr, poly_blep};
use crate::audio::dsp::{Svf, SvfKoeffizienten};

/// Grundlautstärke. Dieselbe wie bei den Drum-Stimmen und beim Bass — acht
/// Stimmen mit Faktor eins summierten sich auf 18 dB über Vollaussteuerung.
pub(super) const STIMM_GAIN: f32 = 0.25;

/// Tonumfang freier MIDI-Noten. Legacy-Schritte klemmen vor dem Instrument.
pub(super) const MIN_NOTE: u8 = 0;
pub(super) const MAX_NOTE: u8 = 127;

/// Die Frequenz einer MIDI-Note. `440 · 2^((n−69)/12)`.
///
/// Einmal je Note gerechnet, nicht je Sample.
#[inline]
pub(super) fn frequenz(note: u8) -> f32 {
    440.0 * 2f32.powf((f32::from(note) - 69.0) / 12.0)
}

// ── Sub — Sinus mit Hüllkurve ───────────────────────────────────────

/// Ausklingzeit des Sub in Sekunden.
const SUB_T60_S: f32 = 0.35;

/// Der billigste Klang: ein Sinus.
///
/// Ein Sinus hat genau eine Spektrallinie bei f₀; solange f₀ unter der halben
/// Abtastrate liegt, gibt es nichts, was zurückfalten könnte.
#[derive(Debug, Clone, Copy)]
pub struct Sub {
    abtastrate: f32,
    /// Die Phase in Radiant, `0..TAU`.
    phase: f32,
    /// Der Phasenzuwachs je Sample. In `setze_note` gerechnet, nicht je
    /// Sample — das ist der eine `powf`.
    dphi: f32,
    note: u8,
    huelle: Huelle,
    /// Anteil der Oktave darüber, 0…1.
    ///
    /// Steht er auf 0, wird der zweite `sin` übersprungen; dann kostet
    /// der Klang genau eine Sinusberechnung. Die doppelte Phase ist
    /// dieselbe Zahl mal zwei — das spart den zweiten Phasenzähler, nicht
    /// den zweiten `sin`.
    oktave: f32,
}

impl Sub {
    pub fn neu(abtastrate: f32) -> Self {
        let note = 36; // C2, rund 65 Hz — dieselbe Vorgabe wie der Bass.
        let mut s = Self {
            abtastrate,
            phase: 0.0,
            dphi: 0.0,
            note,
            huelle: Huelle::neu(abtastrate, SUB_T60_S),
            oktave: 0.0,
        };
        s.setze_note(note);
        s
    }

    pub fn setze_note(&mut self, note: u8) {
        self.note = note.clamp(MIN_NOTE, MAX_NOTE);
        self.dphi = std::f32::consts::TAU * frequenz(self.note) / self.abtastrate.max(1.0);
    }

    #[inline]
    pub fn skaliere_tonhoehe(&mut self, faktor: f32) {
        if faktor.is_finite() && faktor > 0.0 {
            self.dphi = (self.dphi * faktor).clamp(0.0, std::f32::consts::PI);
        }
    }

    pub fn note(&self) -> u8 {
        self.note
    }

    /// Der Regler tötet keinen klingenden Ton.
    pub fn setze_tiefe(&mut self, t60_s: f32) {
        self.huelle
            .setze_t60(self.abtastrate, t60_s.clamp(0.05, 2.0));
    }

    /// Der Anteil der Oktave darüber, 0…1.
    pub fn setze_oktave(&mut self, anteil: f32) {
        self.oktave = anteil.clamp(0.0, 1.0);
    }

    /// Schlägt an. Die Phase bleibt stehen, nur die Hüllkurve springt — dieselbe
    /// Regel wie bei Kick und Snare, und aus demselben Grund: Ein zurückgesetzter
    /// Oszillator klickt bei jedem Schlag.
    pub fn anschlag_mit_staerke(&mut self, staerke: f32) {
        self.huelle.anschlag(staerke.clamp(0.0, 1.0));
    }

    #[inline]
    pub fn naechstes(&mut self) -> f32 {
        if self.huelle.ruht() {
            return 0.0;
        }
        self.phase += self.dphi;
        if self.phase >= std::f32::consts::TAU {
            self.phase -= std::f32::consts::TAU;
        }
        let grund = self.phase.sin();
        let welle = if self.oktave > 0.0 {
            // Geteilt durch `1 + oktave`, damit die Spitze nicht mit dem Regler wächst:
            // Zwei Sinus mit Faktor eins kämen auf 2,0, und acht solche Stimmen sprengten die
            // Summe.
            let zweite = (2.0 * self.phase).sin();
            (grund + self.oktave * zweite) / (1.0 + self.oktave)
        } else {
            grund
        };
        welle * self.huelle.naechstes() * STIMM_GAIN
    }

    pub fn ruht(&self) -> bool {
        self.huelle.ruht()
    }
}

// ── Acid — der Bass-Klang mit einer Hüllkurve auf dem Filter ────────

/// Alle 64 Samples und nicht je Sample: `tan()` in [`SvfKoeffizienten::tiefpass`] ist die teuerste Zeile im ganzen
/// Klang. Dazwischen wandern die Koeffizienten gerade zum nächsten Wert.
const ACID_INTERVALL: u32 = 64;

/// Wie weit der Filter beim Anschlag aufreisst, als Zuschlag auf den Ruhefaktor.
/// Ausklingzeit des Sub in Sekunden.
const ACID_HOEHE: f32 = 4.0;
const ACID_T60_S: f32 = 0.20;
/// Die Güte. Deutlich über der des Bass (1,4) — das ist der Klang.
const ACID_GUETE: f32 = 4.0;
/// Wo der Filter zur Ruhe kommt. 1,0 ist die Lage des gebauten Bass.
const ACID_RUHE: f32 = 1.0;

/// Wie weit der Filter herunter- und hinaufgezogen werden darf. Dieselben
/// Grenzen wie beim Bass — darunter klingt es nicht dumpf, sondern weg.
const FAKTOR_MIN: f32 = 0.25;
const FAKTOR_MAX: f32 = 8.0;

/// Wo der Filter relativ zur Note sitzt, wie beim Bass.
const FILTER_VIELFACHES: f32 = 6.0;

/// Keine Nachbildung einer Acid-Maschine.
#[derive(Debug, Clone, Copy)]
pub struct Acid {
    abtastrate: f32,
    /// Die Phase in `[0, 1)` — die Form, die [`poly_blep`] erwartet.
    phase: f32,
    /// Phasenzuwachs je Sample, in `setze_note` gerechnet.
    dt: f32,
    note: u8,
    huelle: Adsr,
    filter: Svf,
    koeffizienten: SvfKoeffizienten,
    /// Wo die Koeffizienten am Ende des Intervalls stehen, und ihr Weg je Sample dorthin.
    koeff_ziel: SvfKoeffizienten,
    koeff_schritt: [f32; 3],
    /// Der laufende Filterfaktor — das, was die Hüllkurve bewegt.
    faktor: f32,
    /// Wohin er zurückfällt.
    ruhe: f32,
    hoehe: f32,
    /// Der Abfall je [`ACID_INTERVALL`] Samples.
    abfall: f32,
    guete: f32,
    zaehler: u32,
    haltedauer: u32,
    rest: u32,
    staerke: f32,
}

/// Nach `t60` ist der Abstand zum Ruhewert auf ein Tausendstel gefallen —
/// dieselbe Definition wie bei [`Huelle`], nur grobkörniger abgetastet.
fn abfall_je_schritt(abtastrate: f32, t60_s: f32, intervall: u32) -> f32 {
    let schritte = (t60_s.max(1e-3) * abtastrate / intervall.max(1) as f32).max(1.0);
    1.0 - 10f32.powf(-3.0 / schritte)
}

impl Acid {
    pub fn neu(abtastrate: f32) -> Self {
        let note = 36;
        let mut a = Self {
            abtastrate,
            phase: 0.0,
            dt: 0.0,
            note,
            // Dieselbe Hüllkurve wie der Bass: kurzer Anstieg, mittlerer
            // Abfall, halbes Halten, kurzer Ausklang.
            huelle: Adsr::neu(abtastrate, 0.005, 0.12, 0.4, 0.08),
            filter: Svf::neu(),
            koeffizienten: SvfKoeffizienten::tiefpass(abtastrate, 400.0, ACID_GUETE),
            koeff_ziel: SvfKoeffizienten::tiefpass(abtastrate, 400.0, ACID_GUETE),
            koeff_schritt: [0.0; 3],
            faktor: ACID_RUHE,
            ruhe: ACID_RUHE,
            hoehe: ACID_HOEHE,
            abfall: abfall_je_schritt(abtastrate, ACID_T60_S, ACID_INTERVALL),
            guete: ACID_GUETE,
            zaehler: 0,
            haltedauer: (abtastrate * 0.06) as u32,
            rest: 0,
            staerke: 1.0,
        };
        a.setze_note(note);
        a
    }

    pub fn setze_note(&mut self, note: u8) {
        self.note = note.clamp(MIN_NOTE, MAX_NOTE);
        self.dt = frequenz(self.note) / self.abtastrate.max(1.0);
        self.aktualisiere_filter();
    }

    #[inline]
    pub fn skaliere_tonhoehe(&mut self, faktor: f32) {
        if faktor.is_finite() && faktor > 0.0 {
            self.dt = (self.dt * faktor).clamp(0.0, 0.5);
        }
    }

    pub fn note(&self) -> u8 {
        self.note
    }

    pub fn setze_hoehe(&mut self, hoehe: f32) {
        self.hoehe = hoehe.clamp(0.0, FAKTOR_MAX);
    }

    pub fn setze_abfall(&mut self, t60_s: f32) {
        self.abfall = abfall_je_schritt(self.abtastrate, t60_s.clamp(0.02, 2.0), ACID_INTERVALL);
    }

    /// Die Güte des Filters, 0,7…8,0. Das ist der Regler, der aus einem
    /// Bass einen Acid macht.
    pub fn setze_guete(&mut self, guete: f32) {
        let neu = guete.clamp(0.7, 8.0);
        if (neu - self.guete).abs() < 1e-4 {
            return;
        }
        self.guete = neu;
        self.aktualisiere_filter();
    }

    /// Wohin der Filter zur Ruhe kommt.
    ///
    /// Das ist der Griff, an dem die Automation zieht — und zwar am RUHEwert, nicht
    /// am laufenden. Andernfalls kämpften zwei Hüllkurven um dieselbe Zahl.
    pub fn setze_filter_faktor(&mut self, faktor: f32) {
        self.ruhe = faktor.clamp(FAKTOR_MIN, FAKTOR_MAX);
    }

    /// Die Koeffizienten aus Note, Faktor und Güte. Reine Mathematik.
    #[inline]
    fn filter_jetzt(&self) -> SvfKoeffizienten {
        let hz = frequenz(self.note);
        SvfKoeffizienten::tiefpass(
            self.abtastrate,
            (hz * FILTER_VIELFACHES * self.faktor).min(self.abtastrate * 0.45),
            self.guete,
        )
    }

    /// Stellt den Filter sofort, ohne Weg.
    #[inline]
    fn aktualisiere_filter(&mut self) {
        self.koeff_ziel = self.filter_jetzt();
        self.koeffizienten = self.koeff_ziel;
        self.koeff_schritt = [0.0; 3];
    }

    /// Schlägt an: Die Filterhüllkurve springt nach oben, die Phase bleibt.
    pub fn anschlag_mit_staerke(&mut self, samples: u32, staerke: f32) {
        self.staerke = staerke.clamp(0.0, 1.0);
        self.huelle.anschlag();
        self.rest = if samples > 0 {
            samples
        } else {
            self.haltedauer
        };
        self.faktor = (self.ruhe + self.hoehe).clamp(FAKTOR_MIN, FAKTOR_MAX);
        // Sofort anlegen: Ein Anschlag, dessen Filter erst 64 Samples
        // später aufmacht, klingt am Anfang dumpf — genau dort, wo der
        // Biss sitzt.
        self.aktualisiere_filter();
        // Der Weg zum ersten Wert der Kurve beginnt im ersten Sample: So läuft das Filter der Hüllkurve nicht nach.
        self.zaehler = ACID_INTERVALL - 1;
    }

    #[inline]
    pub fn naechstes(&mut self) -> f32 {
        // `HALTEN` zaehlt nicht herunter - dieselbe Regel wie beim Bass, und aus demselben
        // Grund.
        if self.rest > 0 && self.rest != super::klang::HALTEN {
            self.rest -= 1;
            if self.rest == 0 {
                self.huelle.loslassen();
            }
        }
        if self.huelle.ruht() {
            return 0.0;
        }

        // Die Filterhüllkurve, alle 64 Samples ein neues Ziel; dazwischen wandert der Filter dorthin.
        self.zaehler += 1;
        if self.zaehler >= ACID_INTERVALL {
            self.zaehler = 0;
            let vorher = self.faktor;
            self.faktor += (self.ruhe - self.faktor) * self.abfall;
            // Nur rechnen, wenn sich etwas bewegt: `tan()` ist teuer, und am
            // Ende der Kurve steht der Faktor still.
            // Das erreichte Ziel gilt genau: So sammelt sich im Weg kein Rundungsrest.
            self.koeffizienten = self.koeff_ziel;
            if (self.faktor - vorher).abs() > 1e-5 {
                self.koeff_ziel = self.filter_jetzt();
                self.koeff_schritt = self
                    .koeffizienten
                    .schritt_nach(&self.koeff_ziel, ACID_INTERVALL as f32);
            } else {
                self.koeff_schritt = [0.0; 3];
            }
        }
        self.koeffizienten.geh(&self.koeff_schritt);

        self.phase += self.dt;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        let saege = 2.0 * self.phase - 1.0 - poly_blep(self.phase, self.dt);

        self.filter.schritt(saege, &self.koeffizienten)
            * self.huelle.naechstes()
            * self.staerke
            * STIMM_GAIN
    }

    /// Lässt den gehaltenen Ton los.
    ///
    /// Und nimmt ihm die Restlaufzeit.
    pub fn loslassen(&mut self) {
        self.rest = 0;
        self.huelle.loslassen();
    }

    pub fn ruht(&self) -> bool {
        self.huelle.ruht()
    }

    pub fn saeubere(&mut self) {
        self.filter.saeubere();
    }

    /// Wo die Filterhüllkurve gerade steht. Nur in Tests — im Betrieb
    /// interessiert der Klang, nicht die Zahl dahinter.
    #[cfg(test)]
    fn faktor(&self) -> f32 {
        self.faktor
    }
}
#[cfg(test)]
mod tests {
    use super::*;

    const FS: f32 = 48_000.0;

    fn rendere<F: FnMut() -> f32>(mut f: F, n: usize) -> Vec<f32> {
        (0..n).map(|_| f()).collect()
    }

    fn spitze(w: &[f32]) -> f32 {
        w.iter().fold(0.0f32, |m, &x| m.max(x.abs()))
    }

    /// Die Energie bei einer Frequenz, nach Goertzel.
    ///
    /// Eine eigene Messung und kein Griff in `analyze::fft`: Das Modul
    /// ist dort privat, und es aufzumachen, nur damit ein Test hineinsieht,
    /// hiesse die Sichtbarkeit nach dem Test zu richten. Goertzel ist
    /// fünfzehn Zeilen und misst genau das, wonach hier gefragt wird — die
    /// Energie bei einer Frequenz.
    fn energie_bei(w: &[f32], hz: f32, fs: f32) -> f64 {
        let k = f64::from(hz) / f64::from(fs);
        let koeff = 2.0 * (std::f64::consts::TAU * k).cos();
        let (mut s1, mut s2) = (0.0f64, 0.0f64);
        for &x in w {
            let s0 = f64::from(x) + koeff * s1 - s2;
            s2 = s1;
            s1 = s0;
        }
        (s1 * s1 + s2 * s2 - koeff * s1 * s2).max(0.0)
    }

    // ── Sub ──────────────────────────────────────────────────────────────

    /// Der Sub ist Sample für Sample ein Sinus mal seiner Hüllkurve.
    #[test]
    fn sub_ist_ein_reiner_sinus() {
        let note = 48u8; // C3, rund 130 Hz
        let mut s = Sub::neu(FS);
        s.setze_note(note);
        s.anschlag_mit_staerke(1.0);
        let gemessen = rendere(|| s.naechstes(), 4_800);

        // Der Vergleich: derselbe Phasenzuwachs, dieselbe Huellkurve.
        let dphi = std::f32::consts::TAU * frequenz(note) / FS;
        let mut h = Huelle::neu(FS, SUB_T60_S);
        h.anschlag(1.0);
        let mut phase = 0.0f32;
        let ideal: Vec<f32> = (0..4_800)
            .map(|_| {
                phase += dphi;
                if phase >= std::f32::consts::TAU {
                    phase -= std::f32::consts::TAU;
                }
                phase.sin() * h.naechstes() * STIMM_GAIN
            })
            .collect();

        let groesste = gemessen
            .iter()
            .zip(ideal.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(
            groesste < 1e-6,
            "der Sub weicht vom reinen Sinus ab: groesste Abweichung {groesste}"
        );

        // Die Kontrolle: Derselbe Vergleich gegen einen Saegezahn muss
        // scheitern. Ohne sie bewiese die Null oben nur, dass zwei
        // Rechnungen gleich sind - auch zwei falsche waeren das.
        let mut phase2 = 0.0f32;
        let mut h2 = Huelle::neu(FS, SUB_T60_S);
        h2.anschlag(1.0);
        let saege: Vec<f32> = (0..4_800)
            .map(|_| {
                phase2 += dphi / std::f32::consts::TAU;
                if phase2 >= 1.0 {
                    phase2 -= 1.0;
                }
                (2.0 * phase2 - 1.0) * h2.naechstes() * STIMM_GAIN
            })
            .collect();
        let anders = gemessen
            .iter()
            .zip(saege.iter())
            .map(|(a, b)| (a - b).abs())
            .fold(0.0f32, f32::max);
        assert!(
            anders > 0.01,
            "die Kontrolle misst nichts: auch ein Saegezahn gilt als Sinus ({anders})"
        );
    }

    #[test]
    fn sub_klingt_und_verstummt() {
        let mut s = Sub::neu(FS);
        assert!(s.ruht(), "vor dem Anschlag muss Ruhe sein");
        assert_eq!(spitze(&rendere(|| s.naechstes(), 1000)), 0.0);

        s.anschlag_mit_staerke(1.0);
        let ton = rendere(|| s.naechstes(), 4_800);
        assert!(spitze(&ton) > 0.05, "zu leise: {}", spitze(&ton));
        let _ = rendere(|| s.naechstes(), (FS * 4.0) as usize);
        assert!(s.ruht(), "der Sub klingt zu lange nach");
    }

    /// Der Tiefe-Regler tötet keinen klingenden Ton.
    ///
    /// Eine neue `Huelle` startet mit Wert 0; darum stellt `setze_tiefe` nur die Zeit
    /// um, mit [`super::stimmen::Huelle::setze_t60`] — wie bei der `Adsr` des Stapels
    /// (`der_ausklang_regler_toetet_keinen_gehaltenen_ton`).
    #[test]
    fn der_tiefe_regler_toetet_keinen_klingenden_ton() {
        let mut s = Sub::neu(FS);
        s.anschlag_mit_staerke(1.0);
        // 50 ms laufen lassen: die Vorgabekurve steht auf rund 0,37.
        let _ = rendere(|| s.naechstes(), 2_400);

        let vorher = spitze(&rendere(|| s.naechstes(), 960));
        assert!(
            vorher > 0.02,
            "Vorbedingung: der Sub klingt gar nicht ({vorher})"
        );

        s.setze_tiefe(1.5);

        let nachher = spitze(&rendere(|| s.naechstes(), 960));
        assert!(
            !s.ruht(),
            "der Regler hat die Huellkurve in die Ruhe geworfen"
        );
        assert!(
            nachher > vorher * 0.6,
            "der Tiefe-Regler hat den klingenden Ton getoetet ({vorher} -> {nachher})"
        );

        let _ = rendere(|| s.naechstes(), FS as usize);
        assert!(
            !s.ruht(),
            "die neue Falldauer ist nicht angekommen - der Sub ruht schon"
        );

        let mut vorgabe = Sub::neu(FS);
        vorgabe.anschlag_mit_staerke(1.0);
        let _ = rendere(|| vorgabe.naechstes(), FS as usize);
        assert!(
            vorgabe.ruht(),
            "Kontrolle: die Vorgabekurve muesste nach einer Sekunde ruhen"
        );
    }

    #[test]
    fn sub_folgt_der_note() {
        let hoch = |note: u8| {
            let mut s = Sub::neu(FS);
            s.setze_note(note);
            s.anschlag_mit_staerke(1.0);
            let w = rendere(|| s.naechstes(), 4_800);
            w.windows(2)
                .filter(|p| (p[0] < 0.0) != (p[1] < 0.0))
                .count()
        };
        let tief = hoch(36);
        let oben = hoch(48);
        assert!(
            (oben as f32 / tief as f32 - 2.0).abs() < 0.3,
            "{tief} gegen {oben} Nulldurchgaenge - keine Oktave"
        );
    }

    /// Die Oktave kostet nichts, solange sie auf null steht — und sie
    /// treibt die Spitze nicht über eins, wenn sie aufgedreht wird.
    #[test]
    fn die_oktave_ist_aus_und_uebersteuert_nicht() {
        let lauf = |anteil: f32| {
            let mut s = Sub::neu(FS);
            s.setze_oktave(anteil);
            s.anschlag_mit_staerke(1.0);
            rendere(|| s.naechstes(), 4_800)
        };
        let ohne = lauf(0.0);
        let voll = lauf(1.0);
        assert_ne!(
            ohne, voll,
            "die Oktave aendert nichts - der Regler waere eine Attrappe"
        );
        assert!(spitze(&voll) < 1.0, "uebersteuert: {}", spitze(&voll));
        // Und mit voller Oktave liegt mehr bei 2*f0 als ohne.
        let f0 = 440.0 * 2f32.powf((36.0 - 69.0) / 12.0);
        let e_ohne = energie_bei(&ohne, f0 * 2.0, FS);
        let e_voll = energie_bei(&voll, f0 * 2.0, FS);
        assert!(
            e_voll > e_ohne * 100.0,
            "die Oktave klingt nicht: {e_ohne:e} gegen {e_voll:e}"
        );
    }

    // ── Acid ─────────────────────────────────────────────────────────────

    /// Die Filterhüllkurve reisst auf und fällt zu.
    ///
    /// Gemessen wird der Faktor selbst.
    #[test]
    fn acid_huellkurve_oeffnet_und_schliesst_den_filter() {
        let mut a = Acid::neu(FS);
        a.setze_note(36);
        let ruhe = a.faktor();
        a.anschlag_mit_staerke((FS * 0.8) as u32, 1.0);

        // Beim Anschlag reisst er auf.
        let auf = a.faktor();
        assert!(
            auf > ruhe * 3.0,
            "der Filter reisst nicht auf: {ruhe} -> {auf}"
        );

        // Nach 200 ms ist der Abstand auf ein Tausendstel gefallen; 300 ms geben Reserve.
        let _ = rendere(|| a.naechstes(), (FS * 0.3) as usize);
        let zu = a.faktor();
        assert!(
            (zu - ruhe).abs() < (auf - ruhe) * 0.05,
            "der Filter faellt nicht zurueck: {auf} -> {zu}, Ruhe {ruhe}"
        );

        // Die Kontrolle: Ohne Huellkurvenhoehe bewegt sich gar nichts.
        // Ohne sie bewiese der Vergleich oben nur, dass eine Zahl sich
        // aendert - das tut sie auch bei einem Fehler.
        let mut b = Acid::neu(FS);
        b.setze_note(36);
        b.setze_hoehe(0.0);
        let vor = b.faktor();
        b.anschlag_mit_staerke((FS * 0.8) as u32, 1.0);
        assert_eq!(b.faktor(), vor, "ohne Hoehe darf der Filter stillstehen");
        let _ = rendere(|| b.naechstes(), (FS * 0.3) as usize);
        assert_eq!(b.faktor(), vor, "und er darf auch nicht wegdriften");
    }

    /// Und der Klang folgt der Hüllkurve wirklich: hörbar heller am Anfang.
    #[test]
    fn der_acid_klingt_am_anfang_heller() {
        let hoch = |w: &[f32]| {
            (2..=10)
                .map(|i| energie_bei(w, i as f32 * 400.0, FS).sqrt())
                .sum::<f64>()
        };
        let mut a = Acid::neu(FS);
        a.setze_note(36);
        a.anschlag_mit_staerke((FS * 0.8) as u32, 1.0);
        let w = rendere(|| a.naechstes(), (FS * 0.8) as usize);

        let frueh = hoch(&w[..2_048]);
        // Nach 400 ms ist die Filterhuellkurve laengst unten.
        let spaet = hoch(&w[19_200..21_248]);
        assert!(
            frueh > spaet * 3.0,
            "der Filter faehrt hoerbar nicht zu: frueh {frueh:.3e}, spaet {spaet:.3e}"
        );

        // Die Kontrolle: ohne Hoehe liegen beide beieinander.
        let mut b = Acid::neu(FS);
        b.setze_note(36);
        b.setze_hoehe(0.0);
        b.anschlag_mit_staerke((FS * 0.8) as u32, 1.0);
        let wb = rendere(|| b.naechstes(), (FS * 0.8) as usize);
        let fb = hoch(&wb[..2_048]);
        let sb = hoch(&wb[19_200..21_248]);
        assert!(
            fb < sb * 3.0,
            "ohne Hoehe darf der Klang nicht nachdunkeln: {fb:.3e} gegen {sb:.3e}"
        );
    }

    #[test]
    fn acid_klingt_verstummt_und_uebersteuert_nicht() {
        let mut a = Acid::neu(FS);
        assert!(a.ruht());
        assert_eq!(spitze(&rendere(|| a.naechstes(), 1000)), 0.0);

        for _ in 0..20 {
            a.anschlag_mit_staerke(0, 1.0);
            let w = rendere(|| a.naechstes(), 2_400);
            assert!(spitze(&w) > 0.01, "zu leise: {}", spitze(&w));
            assert!(spitze(&w) < 1.0, "uebersteuert: {}", spitze(&w));
        }
        let _ = rendere(|| a.naechstes(), FS as usize);
        assert!(a.ruht(), "der Acid klingt zu lange nach");
    }

    /// Die Güte ist der Regler, der aus einem Bass einen Acid macht.
    #[test]
    fn die_guete_wirkt() {
        let lauf = |q: f32| {
            let mut a = Acid::neu(FS);
            a.setze_note(36);
            a.setze_guete(q);
            a.anschlag_mit_staerke((FS * 0.3) as u32, 1.0);
            rendere(|| a.naechstes(), (FS * 0.3) as usize)
        };
        let weich = lauf(0.7);
        let scharf = lauf(8.0);
        assert_ne!(weich, scharf, "die Guete aendert nichts");
        // Mehr Resonanz heisst mehr Energie um die Eckfrequenz herum.
        assert!(
            spitze(&scharf) > spitze(&weich),
            "mehr Guete muesste lauter resonieren: {} gegen {}",
            spitze(&weich),
            spitze(&scharf)
        );
    }

    /// Schneller Retrigger entgleist nicht — dieselbe Zusicherung wie beim
    /// Bass, und aus demselben Grund: Der Filter trägt Zustand.
    #[test]
    fn acid_und_sub_entgleisen_nicht() {
        let mut a = Acid::neu(FS);
        let mut s = Sub::neu(FS);
        for i in 0..200 {
            a.setze_note(24 + (i % 37) as u8);
            s.setze_note(24 + (i % 37) as u8);
            a.anschlag_mit_staerke(0, 1.0);
            s.anschlag_mit_staerke(1.0);
            for _ in 0..240 {
                let x = a.naechstes();
                let y = s.naechstes();
                assert!(x.is_finite() && x.abs() < 1.0, "Acid entgleist: {x}");
                assert!(y.is_finite() && y.abs() < 1.0, "Sub entgleist: {y}");
            }
        }
    }

    /// Die Note wird geklemmt, wie beim Bass.
    #[test]
    fn die_note_bleibt_im_umfang() {
        let mut s = Sub::neu(FS);
        let mut a = Acid::neu(FS);
        s.setze_note(0);
        a.setze_note(0);
        assert_eq!(s.note(), MIN_NOTE);
        assert_eq!(a.note(), MIN_NOTE);
        s.setze_note(127);
        a.setze_note(127);
        assert_eq!(s.note(), MAX_NOTE);
        assert_eq!(a.note(), MAX_NOTE);
    }

    #[test]
    fn acid_faellt_ohne_hoerbare_stufen() {
        // „Acid kurz“: Höhe 5,5, Abfall 0,08 s, Güte 4.
        let n = (FS * 0.15) as usize;
        let fein = |intervall: u32| {
            let mut a = Acid::neu(FS);
            (a.guete, a.faktor) = (4.0, ACID_RUHE + 5.5);
            a.huelle.anschlag();
            let ab = abfall_je_schritt(FS, 0.08, intervall);
            let mut k = a.filter_jetzt();
            (1..=n as u32)
                .map(|i| {
                    if i % intervall == 0 {
                        a.faktor += (a.ruhe - a.faktor) * ab;
                        k = a.filter_jetzt();
                    }
                    a.phase += a.dt;
                    if a.phase >= 1.0 {
                        a.phase -= 1.0;
                    }
                    let s = 2.0 * a.phase - 1.0 - poly_blep(a.phase, a.dt);
                    a.filter.schritt(s, &k) * a.huelle.naechstes() * STIMM_GAIN
                })
                .collect::<Vec<f32>>()
        };
        let mut a = Acid::neu(FS);
        a.setze_hoehe(5.5);
        a.setze_abfall(0.08);
        a.setze_guete(4.0);
        a.anschlag_mit_staerke(n as u32 * 2, 1.0);
        let jetzt = rendere(|| a.naechstes(), n);
        let soll = fein(1);
        // Nur der hohe Anteil des Fehlers schnarrt: zweimal abgeleitet.
        let rauh = |x: &[f32]| -> f64 {
            let d: Vec<f64> = x.iter().zip(&soll).map(|(a, b)| f64::from(a - b)).collect();
            d.windows(3)
                .map(|w| (w[2] - 2.0 * w[1] + w[0]).powi(2))
                .sum::<f64>()
                .sqrt()
        };
        let db = 20.0 * (rauh(&jetzt) / rauh(&fein(64))).log10();
        assert!(db < -20.0, "nur {db:.1} dB unter der gestuften Kontrolle");
        let laut = |x: &[f32]| x.iter().map(|x| f64::from(x * x)).sum::<f64>();
        let lu = 10.0 * (laut(&jetzt) / laut(&soll)).log10();
        assert!(lu.abs() < 0.3, "Lautheit {lu:.2} dB daneben");
    }

    /// Der Abfallkoeffizient bleibt endlich, auch an den Rändern.
    #[test]
    fn der_abfall_bleibt_endlich() {
        for t60 in [0.0f32, 1e-6, 0.2, 2.0, 1e6] {
            for fs in [8_000.0f32, 48_000.0, 192_000.0] {
                let k = abfall_je_schritt(fs, t60, ACID_INTERVALL);
                assert!(
                    k.is_finite() && (0.0..=1.0).contains(&k),
                    "t60 {t60}, fs {fs}: {k}"
                );
            }
        }
    }
}
