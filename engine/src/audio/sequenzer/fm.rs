//! Das E-Piano — zwei Operatoren, Frequenzmodulation.
//!
//! Echtzeit-Zone.
//!
//! Die Formel ist Chownings, die Konstanten sind es nicht.
//!
//! > John M. Chowning, *The Synthesis of Complex Audio Spectra by Means of
//! > Frequency Modulation*, JAES 21(7), 1973, S. 526–534.
//!
//! Von dort stammt `e = A · sin(ω_c·t + I · sin(ω_m·t))` und der Satz, dass
//! die Amplituden von Träger und Seitenbändern von Besselfunktionen erster
//! Art `Jₙ(I)` bestimmt werden — gesichert. Daraus folgt das, was der
//! Test misst: Seitenbänder im Abstand `f_c ± n·f_m`.

use super::instrumente::{MAX_NOTE, MIN_NOTE, STIMM_GAIN, frequenz};
use super::stimmen::Huelle;

/// Die erlaubten Verhältnisse m: c, aufsteigend.
///
/// `2:1` ist also `0,5`, `1:3` ist `3,0`.
///
/// Warum gerastet und nicht stufenlos: Ein ganzzahliges Verhältnis legt alle
/// Seitenbänder auf Vielfache von f_c — das Ergebnis ist harmonisch und klingt nach
/// Instrument.
pub(super) const VERHAELTNISSE: [f32; 5] = [0.5, 2.0 / 3.0, 1.0, 2.0, 3.0];

/// Ein E-Piano klingt bei gehaltener Taste mehrere Sekunden; 1,2 s ist der Wert,
/// der unter einem laufenden Beat noch als Ton und nicht als Fläche wirkt.
const AMP_T60_S: f32 = 1.2;

/// Der Startindex I₀ beim Anschlag.
///
/// Sekundärquellen nennen für E-Piano übereinstimmend 3…8; 4,0 liegt im unteren
/// Drittel — dort, wo der Anschlag hell ist, ohne in Metall zu kippen.
const INDEX0: f32 = 4.0;

/// Wohin der Index zurückfällt.
///
/// Nicht auf null. Ein Index von 0 ist ein reiner Sinus; der Ton verlöre am
/// Ende jede Farbe und klänge wie ein anderes Instrument als am Anfang.
const INDEX_RUHE: f32 = 0.8;

/// Sekundärquellen nennen τ ≈ 50…150 ms. 120 ms liegt darin.
const ABKLINGEN_S: f32 = 0.12;

/// Rastet ein Verhältnis auf den nächstliegenden erlaubten Wert.
///
/// Absolut und nicht logarithmisch: Die fünf Werte liegen zwischen 0,5
/// und 3, und der grösste Abstand zwischen zwei Nachbarn ist 1,0. Ein
/// logarithmisches Mass würde dieselben Grenzen um wenige Prozent
/// verschieben und keine einzige Eingabe anders einordnen.
#[inline]
pub(super) fn raste_verhaeltnis(wert: f32) -> f32 {
    if !wert.is_finite() {
        return 1.0;
    }
    let mut bestes = VERHAELTNISSE[0];
    let mut abstand = (wert - bestes).abs();
    for v in VERHAELTNISSE.iter().skip(1) {
        let d = (wert - v).abs();
        if d < abstand {
            abstand = d;
            bestes = *v;
        }
    }
    bestes
}

/// Zwei Operatoren: ein Träger, ein Modulator, ein fallender Index.
///
/// Warum das ein E-Piano wird und keine Orgel: Der Index fällt schneller als
/// die Amplitude. Am Anfang steht ein breites Spektrum (der Anschlag), danach
/// bleibt ein schmales stehen (der Ton).
#[derive(Debug, Clone, Copy)]
pub struct EPiano {
    abtastrate: f32,
    /// Phase des Trägers in Radiant, `0..TAU`.
    phase_c: f32,
    /// Phase des Modulators in Radiant, `0..TAU`.
    phase_m: f32,
    /// Phasenzuwachs des Trägers je Sample. In `setze_note` gerechnet —
    /// das ist der eine `powf`.
    dphi_c: f32,
    /// Phasenzuwachs des Modulators. Immer `dphi_c · verhaeltnis`.
    dphi_m: f32,
    note: u8,
    /// `m / c`, gerastet auf einen Wert aus [`VERHAELTNISSE`].
    verhaeltnis: f32,
    /// Der Index beim Anschlag.
    index0: f32,
    /// Die Amplitudenhüllkurve.
    huelle: Huelle,
    /// Die Indexhüllkurve. Sie fällt von 1 auf 0 und blendet damit `index0`
    /// nach [`INDEX_RUHE`] — sie ist nicht der Index selbst.
    index_huelle: Huelle,
}

impl EPiano {
    pub fn neu(abtastrate: f32) -> Self {
        let note = 48; // C3, rund 130 Hz — eine Oktave über Bass und Sub.
        let mut e = Self {
            abtastrate,
            phase_c: 0.0,
            phase_m: 0.0,
            dphi_c: 0.0,
            dphi_m: 0.0,
            note,
            verhaeltnis: 1.0,
            index0: INDEX0,
            huelle: Huelle::neu(abtastrate, AMP_T60_S),
            index_huelle: Huelle::neu(abtastrate, ABKLINGEN_S),
        };
        e.setze_note(note);
        e
    }

    pub fn setze_note(&mut self, note: u8) {
        self.note = note.clamp(MIN_NOTE, MAX_NOTE);
        self.dphi_c = std::f32::consts::TAU * frequenz(self.note) / self.abtastrate.max(1.0);
        self.dphi_m = self.dphi_c * self.verhaeltnis;
    }

    #[inline]
    pub fn skaliere_tonhoehe(&mut self, faktor: f32) {
        if faktor.is_finite() && faktor > 0.0 {
            self.dphi_c = (self.dphi_c * faktor).clamp(0.0, std::f32::consts::PI);
            self.dphi_m = self.dphi_c * self.verhaeltnis;
        }
    }

    pub fn note(&self) -> u8 {
        self.note
    }

    /// Das Verhältnis m: c. Rastet auf einen Wert aus [`VERHAELTNISSE`].
    ///
    /// Rasten und nicht klemmen: Ein geklemmter Wert bliebe krumm, und genau das
    /// soll er nicht sein.
    pub fn setze_verhaeltnis(&mut self, wert: f32) {
        self.verhaeltnis = raste_verhaeltnis(wert);
        self.dphi_m = self.dphi_c * self.verhaeltnis;
    }

    /// Der Startindex I₀, 0…12.
    ///
    /// Die Obergrenze ist keine Quelle, sondern eine Grenze der Vernunft:
    /// Nach Carson reicht das Spektrum bis rund `(I+1)·f_m` neben den
    /// Träger, bei I = 12 also über dreizehn Seitenbänder — darüber faltet
    /// es bei hohen Noten zurück, und man hört Aliasing statt Klang.
    pub fn setze_anschlag(&mut self, index: f32) {
        self.index0 = index.clamp(0.0, 12.0);
    }

    /// Die laufende Kurve bleibt stehen.
    pub fn setze_abklingen(&mut self, t60_s: f32) {
        self.index_huelle
            .setze_t60(self.abtastrate, t60_s.clamp(0.01, 1.0));
    }

    /// Schlägt an.
    ///
    /// Die Phasen bleiben stehen, nur die Hüllkurven springen — dieselbe Regel wie
    /// bei Kick, Snare und Sub, und aus demselben Grund: Ein zurückgesetzter Oszillator
    /// klickt bei jedem Schlag.
    ///
    /// Ohne `laenge`.
    pub fn anschlag_mit_staerke(&mut self, staerke: f32) {
        let s = staerke.clamp(0.0, 1.0);
        self.huelle.anschlag(s);
        // Die Indexkurve startet immer bei 1, nicht bei der Stärke. Sie ist eine Blende
        // zwischen zwei Indexwerten und keine Lautstärke; ein leise angeschlagener Ton
        // wäre sonst zugleich dumpfer.
        self.index_huelle.anschlag(1.0);
    }

    #[inline]
    pub fn naechstes(&mut self) -> f32 {
        if self.huelle.ruht() {
            return 0.0;
        }
        self.phase_c += self.dphi_c;
        if self.phase_c >= std::f32::consts::TAU {
            self.phase_c -= std::f32::consts::TAU;
        }
        self.phase_m += self.dphi_m;
        if self.phase_m >= std::f32::consts::TAU {
            self.phase_m -= std::f32::consts::TAU;
        }
        // Der Index fällt je Sample, nicht alle 64.
        //
        // Hier steht nichts dahinter: eine Multiplikation und eine Addition.
        let index = INDEX_RUHE + self.index_huelle.naechstes() * (self.index0 - INDEX_RUHE);
        let modulation = self.phase_m.sin();
        (self.phase_c + index * modulation).sin() * self.huelle.naechstes() * STIMM_GAIN
    }

    pub fn ruht(&self) -> bool {
        self.huelle.ruht()
    }

    /// Wo der Index gerade steht. Nur in Tests.
    #[cfg(test)]
    fn verhaeltnis(&self) -> f32 {
        self.verhaeltnis
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f32 = 48_000.0;

    /// Die Energie bei einer Frequenz, nach Goertzel.
    ///
    /// Dieselbe Messung wie in `instrumente.rs` — und aus demselben Grund
    /// dort wie hier von Hand: `analyze::fft` ist privat, und die
    /// Sichtbarkeit nach einem Test zu richten wäre die falsche Richtung.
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

    /// Rendert `n` Samples nach einem Anschlag auf `note`.
    fn nach_anschlag(note: u8, n: usize) -> Vec<f32> {
        let mut e = EPiano::neu(FS);
        e.setze_note(note);
        e.anschlag_mit_staerke(1.0);
        (0..n).map(|_| e.naechstes()).collect()
    }

    /// Der Test dieses Klangs. FM erzeugt Seitenbänder bei
    /// `f_c ± n·f_m` — das ist Chownings Aussage, und sie ist im Spektrum
    /// direkt nachzuweisen.
    ///
    /// Gemessen wird eine Frequenz unter zwei Verhältnissen, und das ist der Kern
    /// dieses Tests.
    #[test]
    fn fm_erzeugt_seitenbaender_im_abstand_der_modulation() {
        let note = 48u8;
        let fc = frequenz(note);
        let bei_3fc = |verhaeltnis: f32| {
            let mut e = EPiano::neu(FS);
            e.setze_note(note);
            e.setze_verhaeltnis(verhaeltnis);
            e.setze_anschlag(6.0);
            e.setze_abklingen(1.0);
            e.anschlag_mit_staerke(1.0);
            let welle: Vec<f32> = (0..8192).map(|_| e.naechstes()).collect();
            (
                energie_bei(&welle, 3.0 * fc, FS),
                energie_bei(&welle, fc, FS),
            )
        };

        let (linie, traeger_a) = bei_3fc(2.0);
        let (luecke, traeger_b) = bei_3fc(3.0);

        assert!(traeger_a > 0.0 && traeger_b > 0.0, "kein Traeger");
        assert!(
            linie > luecke * 10.0,
            "bei 1:2 liegt auf 3*f_c ein Seitenband ({linie:e}), bei 1:3 keines ({luecke:e}) \
             - der Unterschied ist zu klein"
        );
    }

    /// Der Index fällt: Der Anfang des Tons ist heller als sein Ende.
    ///
    /// Die Schwelle folgt aus der Rechnung: Nach Carson reicht das Spektrum bis rund
    /// `(I+1)·f_m`, also von 9·f_m bei I = 8 auf 1,8·f_m bei I = 0,8 — ein Faktor 5.
    /// Ein geforderter Faktor 1,2 im Schwerpunkt ist dagegen konservativ.
    #[test]
    fn der_index_faellt() {
        let mut e = EPiano::neu(FS);
        e.setze_note(48);
        e.setze_verhaeltnis(2.0);
        e.setze_anschlag(8.0);
        e.setze_abklingen(0.5);
        e.anschlag_mit_staerke(1.0);
        let welle: Vec<f32> = (0..24_000).map(|_| e.naechstes()).collect();

        let schwerpunkt = |w: &[f32]| -> f64 {
            let mut summe = 0.0;
            let mut gewicht = 0.0;
            let mut hz = 100.0f32;
            while hz < 8_000.0 {
                let e = energie_bei(w, hz, FS).sqrt();
                summe += e * f64::from(hz);
                gewicht += e;
                hz *= 1.1;
            }
            if gewicht > 0.0 { summe / gewicht } else { 0.0 }
        };
        // Die ersten 60 ms gegen 400–460 ms. Beide Fenster gleich lang,
        // damit die Auflösung dieselbe ist.
        let frueh = schwerpunkt(&welle[0..2_880]);
        let spaet = schwerpunkt(&welle[19_200..22_080]);
        assert!(
            frueh > spaet * 1.2,
            "der Anschlag ({frueh:.0} Hz) ist nicht heller als der Ausklang ({spaet:.0} Hz)"
        );
    }

    /// Der Abklingen-Regler reisst einem klingenden Ton nicht die Farbe
    /// weg.
    ///
    /// Der Grund ist derselbe wie bei `der_index_faellt`: Ein Fenster 120 ms nach dem
    /// Anschlag sieht von der Indexkurve fast nichts mehr.
    #[test]
    fn der_abklingen_regler_reisst_die_klangfarbe_nicht_weg() {
        let schwerpunkt = |w: &[f32]| -> f64 {
            let mut summe = 0.0;
            let mut gewicht = 0.0;
            let mut hz = 100.0f32;
            while hz < 8_000.0 {
                let e = energie_bei(w, hz, FS).sqrt();
                summe += e * f64::from(hz);
                gewicht += e;
                hz *= 1.1;
            }
            if gewicht > 0.0 { summe / gewicht } else { 0.0 }
        };

        // 1 : 2 aus demselben Grund wie in `der_index_faellt`: bei 1 : 1
        // fiele das untere Seitenband erster Ordnung auf 0 Hz und damit aus
        // dem Messband.
        let lauf = |mit_regler: bool| -> f64 {
            let mut e = EPiano::neu(FS);
            e.setze_note(48);
            e.setze_verhaeltnis(2.0);
            e.setze_anschlag(8.0);
            e.setze_abklingen(0.5);
            e.anschlag_mit_staerke(1.0);
            // 10 ms Vorlauf — dort steht die Indexkurve noch bei 0,87.
            for _ in 0..480 {
                e.naechstes();
            }
            if mit_regler {
                e.setze_abklingen(1.0);
            }
            let welle: Vec<f32> = (0..2_400).map(|_| e.naechstes()).collect();
            schwerpunkt(&welle)
        };

        let ohne = lauf(false);
        let mit = lauf(true);
        assert!(ohne > 0.0, "Vorbedingung: die Vergleichsstimme ist stumm");
        assert!(
            mit > ohne * 0.9,
            "der Regler hat die Klangfarbe weggerissen ({ohne:.1} Hz ohne, {mit:.1} Hz mit)"
        );
    }

    /// Ohne Anschlag ist er still — die Kontrolle zu allem anderen.
    #[test]
    fn ohne_anschlag_ist_er_still() {
        let mut e = EPiano::neu(FS);
        for i in 0..4_800 {
            assert_eq!(e.naechstes(), 0.0, "Frame {i}");
        }
        assert!(e.ruht());
        // Und mit Anschlag klingt er.
        let welle = nach_anschlag(48, 4_800);
        let spitze = welle.iter().fold(0.0f32, |m, &x| m.max(x.abs()));
        assert!(spitze > 0.02, "zu leise: {spitze}");
    }

    /// Der Ton klingt von selbst aus und lässt die Hüllkurve zur Ruhe kommen.
    #[test]
    fn er_kommt_zur_ruhe() {
        let mut e = EPiano::neu(FS);
        e.anschlag_mit_staerke(1.0);
        for _ in 0..(FS * AMP_T60_S * 5.0) as usize {
            e.naechstes();
        }
        assert!(e.ruht(), "die Huellkurve ruht nach fuenf T60 nicht");
    }

    /// Die Stärke skaliert den Ton, ohne seine Farbe zu ändern.
    #[test]
    fn die_staerke_aendert_nur_die_lautstaerke() {
        let laut = {
            let mut e = EPiano::neu(FS);
            e.anschlag_mit_staerke(1.0);
            (0..4_800).map(|_| e.naechstes()).collect::<Vec<_>>()
        };
        let leise = {
            let mut e = EPiano::neu(FS);
            e.anschlag_mit_staerke(0.5);
            (0..4_800).map(|_| e.naechstes()).collect::<Vec<_>>()
        };
        for (i, (a, b)) in laut.iter().zip(leise.iter()).enumerate() {
            assert!(
                (a * 0.5 - b).abs() < 1e-6,
                "Frame {i}: halbe Staerke ist nicht der halbe Ton ({a} vs {b})"
            );
        }
    }

    /// Rasten heisst rasten: Was zwischen zwei Werten liegt, landet auf dem
    /// näheren, und keine Eingabe erzeugt ein krummes Verhältnis.
    #[test]
    fn das_verhaeltnis_rastet() {
        for (eingabe, erwartet) in [
            (0.0f32, 0.5f32),
            (0.51, 0.5),
            (0.6, 2.0 / 3.0),
            (0.9, 1.0),
            (1.4, 1.0),
            (1.6, 2.0),
            (2.4, 2.0),
            (2.6, 3.0),
            (99.0, 3.0),
        ] {
            assert_eq!(raste_verhaeltnis(eingabe), erwartet, "Eingabe {eingabe}");
        }
        // NaN faellt auf die Vorgabe, nicht auf den ersten Eintrag.
        assert_eq!(raste_verhaeltnis(f32::NAN), 1.0);
        assert_eq!(raste_verhaeltnis(f32::INFINITY), 1.0);

        // Und am Instrument: jeder erlaubte Wert kommt unveraendert an.
        let mut e = EPiano::neu(FS);
        for v in VERHAELTNISSE {
            e.setze_verhaeltnis(v);
            assert_eq!(e.verhaeltnis(), v);
        }
    }

    /// Das Verhältnis wirkt — und der Notenwechsel nimmt es mit.
    #[test]
    fn das_verhaeltnis_wirkt_und_ueberlebt_den_notenwechsel() {
        let mit = |v: f32| {
            let mut e = EPiano::neu(FS);
            e.setze_verhaeltnis(v);
            e.setze_note(48);
            e.anschlag_mit_staerke(1.0);
            (0..4_800).map(|_| e.naechstes()).collect::<Vec<_>>()
        };
        assert_ne!(mit(1.0), mit(3.0), "das Verhaeltnis aendert nichts");

        // Erst das Verhaeltnis, dann die Note: `dphi_m` muss danach zur
        // neuen Note passen, nicht zur alten. Der Vergleich laeuft gegen
        // dieselbe Reihenfolge andersherum.
        let mut a = EPiano::neu(FS);
        a.setze_verhaeltnis(2.0);
        a.setze_note(36);
        let mut b = EPiano::neu(FS);
        b.setze_note(36);
        b.setze_verhaeltnis(2.0);
        a.anschlag_mit_staerke(1.0);
        b.anschlag_mit_staerke(1.0);
        for i in 0..4_800 {
            assert_eq!(
                a.naechstes().to_bits(),
                b.naechstes().to_bits(),
                "Frame {i}: die Reihenfolge von Note und Verhaeltnis aendert den Klang"
            );
        }
    }

    /// Ein hoher Anschlag ist heller als ein niedriger — die Kontrolle zum
    /// Regler.
    #[test]
    fn der_anschlag_regelt_die_helligkeit() {
        let welle = |i0: f32| {
            let mut e = EPiano::neu(FS);
            e.setze_verhaeltnis(2.0);
            e.setze_anschlag(i0);
            e.anschlag_mit_staerke(1.0);
            (0..4_096).map(|_| e.naechstes()).collect::<Vec<_>>()
        };
        let fc = frequenz(48);
        let fm = fc * 2.0;
        // Das dritte Seitenband oben: Es existiert praktisch nur bei hohem
        // Index (J₃ ist bei kleinem I nahe null).
        let hoch = energie_bei(&welle(8.0), fc + 3.0 * fm, FS);
        let tief = energie_bei(&welle(0.5), fc + 3.0 * fm, FS);
        assert!(
            hoch > tief * 10.0,
            "ein hoher Anschlag ({hoch:e}) ist nicht heller als ein niedriger ({tief:e})"
        );
    }

    /// Die Note wirkt, und der Umfang ist derselbe wie bei den anderen
    /// melodischen Klängen.
    #[test]
    fn die_note_wirkt_und_bleibt_im_umfang() {
        assert_ne!(nach_anschlag(36, 2_400), nach_anschlag(60, 2_400));
        let mut e = EPiano::neu(FS);
        e.setze_note(0);
        assert_eq!(e.note(), MIN_NOTE);
        e.setze_note(127);
        assert_eq!(e.note(), MAX_NOTE);
    }
}
