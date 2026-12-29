//! Beat-synchrones Echo (Delay) mit Dämpfung in der Schleife.
//!
//! Läuft im Audio-Callback. Der Ringpuffer wird beim Aufbau angelegt und
//! danach nur noch beschrieben und gelesen.
//!
//! ## Warum die Rückkopplung aus einer Zeit kommt
//!
//! Ein Delay klingt so lange nach, bis die Wiederholungen unhörbar sind. Nach `n`
//! Durchläufen steht der Pegel bei `g^n`; „unhörbar" heisst nach der üblichen
//! Rechnung −60 dB, also `10^(−3)`.

/// Wie lange die längste Verzögerung sein darf, in Sekunden.
///
/// Zwei Sekunden sind bei 60 BPM ganze zwei Beats — darüber ist ein Echo kein
/// Übergangseffekt mehr, sondern eine Schleife.
pub const MAX_SEKUNDEN: f64 = 2.0;

/// Über wie viele Samples zwischen zwei Leseköpfen übergeblendet wird.
///
/// 512 Samples sind bei 48 kHz gut 10 ms — lang genug, dass kein Sprung
/// hörbar wird, kurz genug, dass zwei Wechsel kurz hintereinander sich nicht
/// überholen.
const BLENDE: u32 = 512;

/// Unter diesem Betrag gilt ein in den Puffer geschriebenes Sample als Stille — dieselbe Schwelle,
/// mit der [`Echo::ruht`] den Dämpfer beurteilt.
const STILLE_SCHWELLE: f32 = 1e-7;

/// Ein Stereo-Echo mit einem Dämpfungstiefpass in der Rückkopplung.
#[derive(Debug)]
pub struct Echo {
    abtastrate: f64,
    /// Ringpuffer je Kanal. Beim Aufbau angelegt, im Callback nur benutzt.
    puffer: [Vec<f32>; 2],
    /// Schreibposition. Beide Kanäle teilen sie sich.
    schreib: usize,

    /// Die aktuelle Verzögerung in Samples, gebrochen.
    verzoegerung: f64,
    /// Die vorherige, solange noch übergeblendet wird.
    alte_verzoegerung: f64,
    /// 0 heisst: fertig.
    blende_rest: u32,
    /// `None`: nichts wartet.
    wunsch: Option<f64>,

    /// Rückkopplungsfaktor, 0…0,99.
    rueckkopplung: f32,
    /// Zustand des Dämpfungstiefpasses je Kanal.
    daempfer: [f32; 2],
    /// Wie stark gedämpft wird, 0 (gar nicht) bis 0,95.
    daempfung: f32,
    /// Wie viele Frames in Folge zuletzt Stille in den Puffer geschrieben wurde. Erreicht die
    /// Zahl die Ringlänge, hat jede Stelle des Puffers seit ihrem letzten Beschreiben nur Stille
    /// gesehen: Es ist nichts mehr unterwegs, gleich welche Verzögerung gerade gestellt ist — und
    /// auch keine alte Fahne, die eine spätere, längere Verzögerung wieder hervorholen könnte.
    stille_frames: usize,
    /// Wie viele Frames seit dem letzten [`Echo::leeren`] in den Ring geschrieben wurden,
    /// höchstens die Ringlänge; ältere Stellen lesen sich als 0,0. Im Normalbetrieb (und für ein
    /// frisches Echo) steht die Zahl auf der Ringlänge, und `lies` fragt sie mit einem einzigen
    /// Vergleich.
    gueltig: usize,
}

impl Echo {
    pub fn neu(abtastrate: f32) -> Self {
        let rate = f64::from(abtastrate.max(1.0));
        let laenge = (rate * MAX_SEKUNDEN) as usize + 4;
        Self {
            abtastrate: rate,
            puffer: [vec![0.0; laenge], vec![0.0; laenge]],
            schreib: 0,
            verzoegerung: rate * 0.5,
            alte_verzoegerung: rate * 0.5,
            blende_rest: 0,
            wunsch: None,
            rueckkopplung: 0.0,
            daempfer: [0.0; 2],
            daempfung: 0.5,
            // Ein leerer Puffer: Er hat schon die ganze Ringlänge lang nur Stille gesehen.
            stille_frames: laenge,
            // Und jede Stelle ist „gültig“: Sie enthält ohnehin Nullen.
            gueltig: laenge,
        }
    }

    /// Stellt die Verzögerung in Sekunden.
    ///
    /// Aus Beats gerechnet wird im Steuer-Pfad, in `f64` — dort steht [`sekunden_aus_beats`]. Der
    /// Callback bekommt eine fertige Zahl.
    pub fn setze_zeit(&mut self, sekunden: f64) {
        if !sekunden.is_finite() || sekunden <= 0.0 {
            return;
        }
        let samples = (sekunden * self.abtastrate).clamp(1.0, self.abtastrate * MAX_SEKUNDEN);
        if self.blende_rest == BLENDE {
            // Von dieser Blende hat noch kein Frame geklungen: Das Ziel darf wechseln, der alte
            // Kopf ist weiter der, den man hört.
            if (samples - self.alte_verzoegerung).abs() < 0.5 {
                self.verzoegerung = self.alte_verzoegerung;
                self.blende_rest = 0;
            } else {
                self.verzoegerung = samples;
            }
            return;
        }
        if self.blende_rest > 0 {
            // Mitten in der Blende: Der letzte Wunsch wartet — und wer zum laufenden Ziel zurückkehrt,
            // nimmt ihn zurück.
            self.wunsch = if (samples - self.verzoegerung).abs() < 0.5 {
                None
            } else {
                Some(samples)
            };
            return;
        }
        if (samples - self.verzoegerung).abs() < 0.5 {
            return;
        }
        // Der alte Kopf liest weiter und blendet aus.
        self.alte_verzoegerung = self.verzoegerung;
        self.verzoegerung = samples;
        self.blende_rest = BLENDE;
    }

    /// Setzt die Rückkopplung direkt, 0…0,99.
    ///
    /// Gerechnet wird sie mit [`rueckkopplung_aus_nachhall`] im Steuer-Pfad. Ein nicht endlicher
    /// Wert lässt die Einstellung stehen — `clamp` ließe `NaN` durch, und `NaN · 0 = NaN` hielte
    /// den Ring für immer vergiftet.
    pub fn setze_rueckkopplung(&mut self, g: f32) {
        if g.is_finite() {
            self.rueckkopplung = g.clamp(0.0, 0.99);
        }
    }

    /// Wie stark jede Wiederholung dunkler wird, 0…1. Ein nicht endlicher Wert lässt die
    /// Einstellung stehen (aus demselben Grund wie bei der Rückkopplung).
    pub fn setze_daempfung(&mut self, wert: f32) {
        if wert.is_finite() {
            self.daempfung = wert.clamp(0.0, 0.95);
        }
    }

    /// Ein Frame. Nimmt das Sendesignal, gibt das Effektsignal zurück.
    #[inline]
    pub fn schritt(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        let laenge = self.puffer[0].len();
        let neu = self.lies(self.verzoegerung, laenge);

        // Während der Überblendung liest ein zweiter Kopf an der alten Stelle.
        let (aus_l, aus_r) = if self.blende_rest > 0 {
            let alt = self.lies(self.alte_verzoegerung, laenge);
            let t = f32::from(self.blende_rest as u16) / BLENDE as f32;
            self.blende_rest -= 1;
            // Ist die Blende fertig und wartet ein Wunsch, beginnt dessen Blende mit dem nächsten
            // Frame — vom Kopf, der jetzt rein klingt (`t = 1` ist dann genau er): kein Sprung.
            if self.blende_rest == 0
                && let Some(w) = self.wunsch.take()
            {
                self.alte_verzoegerung = self.verzoegerung;
                self.verzoegerung = w;
                self.blende_rest = BLENDE;
            }
            (neu.0 * (1.0 - t) + alt.0 * t, neu.1 * (1.0 - t) + alt.1 * t)
        } else {
            neu
        };

        // Der Dämpfungstiefpass sitzt in der Schleife: Jede Wiederholung
        // wird dunkler als die vorige, wie bei einem Bandecho. Läge er
        // dahinter, klänge nur der Ausgang dumpf und die Wiederholungen alle
        // gleich.
        let a = self.daempfung;
        self.daempfer[0] = aus_l * (1.0 - a) + self.daempfer[0] * a;
        self.daempfer[1] = aus_r * (1.0 - a) + self.daempfer[1] * a;

        // Denormals klemmen. Beim Ausklingen rutschen die Zustände sonst in den
        // subnormalen Bereich, und die Rechenzeit steigt an, obwohl längst Stille
        // herrscht.
        for d in &mut self.daempfer {
            if d.is_subnormal() {
                *d = 0.0;
            }
        }

        let rueck_l = self.daempfer[0] * self.rueckkopplung;
        let rueck_r = self.daempfer[1] * self.rueckkopplung;

        let schreib_l = links + rueck_l;
        let schreib_r = rechts + rueck_r;
        // Ein nicht endlicher Wert zählt als Stille. Zwei Vergleiche je Frame, keine Allokation; für
        // jeden endlichen Wert ändert sich kein Bit.
        let schreib_l = if schreib_l.is_finite() {
            schreib_l
        } else {
            0.0
        };
        let schreib_r = if schreib_r.is_finite() {
            schreib_r
        } else {
            0.0
        };
        self.puffer[0][self.schreib] = schreib_l;
        self.puffer[1][self.schreib] = schreib_r;
        self.schreib = (self.schreib + 1) % laenge;
        if self.gueltig < laenge {
            self.gueltig += 1;
        }
        // Was hörbar hineinging, ist unterwegs — auch wenn der Dämpfer gerade nichts sieht. Zwei
        // Vergleiche und eine Addition je Frame, keine Allokation.
        if schreib_l.abs() > STILLE_SCHWELLE || schreib_r.abs() > STILLE_SCHWELLE {
            self.stille_frames = 0;
        } else {
            self.stille_frames = self.stille_frames.saturating_add(1);
        }

        (aus_l, aus_r)
    }

    #[inline]
    pub fn blendet(&self) -> bool {
        self.blende_rest > 0
    }

    /// Liest an einer gebrochenen Verzögerung, linear interpoliert.
    ///
    /// Ohne Interpolation rastet die Verzögerung auf ganze Samples ein, bei krummen
    /// Tempi hörbar als Verstimmung der Wiederholungen.
    #[inline]
    fn lies(&self, verzoegerung: f64, laenge: usize) -> (f32, f32) {
        let ganz = verzoegerung.floor();
        let bruch = (verzoegerung - ganz) as f32;
        let d = (ganz as usize).min(laenge - 2);
        // `+ laenge` gegen den Unterlauf: `schreib` kann kleiner sein als `d`.
        let i = (self.schreib + laenge - d) % laenge;
        let j = (i + laenge - 1) % laenge;
        if self.gueltig >= laenge {
            // Der Normalfall: Der Ring ist rundum neu beschrieben, nichts Altes mehr darin.
            return (
                self.puffer[0][i] * (1.0 - bruch) + self.puffer[0][j] * bruch,
                self.puffer[1][i] * (1.0 - bruch) + self.puffer[1][j] * bruch,
            );
        }
        let (alter_i, alter_j) = if d == 0 { (laenge, 1) } else { (d, d + 1) };
        let stelle = |kanal: usize, k: usize, alter: usize| {
            if alter <= self.gueltig {
                self.puffer[kanal][k]
            } else {
                0.0
            }
        };
        (
            stelle(0, i, alter_i) * (1.0 - bruch) + stelle(0, j, alter_j) * bruch,
            stelle(1, i, alter_i) * (1.0 - bruch) + stelle(1, j, alter_j) * bruch,
        )
    }

    /// Löscht die Fahne: den Ring, den Dämpfer und eine laufende Überblendung der Leseköpfe.
    ///
    /// Gebraucht, wo ein Echo eingefroren wird, ohne zu ruhen.
    ///
    /// Der Klang ist bitgleich zu einem gefüllten Ring
    /// (`leeren_klingt_wie_ein_gefuellter_ring_bitgleich`).
    pub fn leeren(&mut self) {
        self.gueltig = 0;
        self.daempfer = [0.0; 2];
        // Eine laufende Überblendung läse nur noch Stille: Der alte Kopf endet. Ein wartender Wunsch
        // gilt dafür sofort — der letzte Wunsch geht nicht verloren, und ohne Fahne braucht er keine
        // Blende.
        if let Some(w) = self.wunsch.take() {
            self.verzoegerung = w;
        }
        self.alte_verzoegerung = self.verzoegerung;
        self.blende_rest = 0;
        // Wie ein frisches Echo: Der Ring hat die ganze Länge lang nur Stille gesehen.
        self.stille_frames = self.puffer[0].len();
    }

    /// Ob nichts mehr nachklingt und nichts mehr unterwegs ist — dann kann der Aufrufer sich
    /// das Rechnen sparen.
    ///
    /// Der Dämpfer allein sieht nur, was gerade aus dem Puffer kommt. Ein Impuls, der noch
    /// seine Verzögerung abwartet, ist für ihn unsichtbar: Wer in dieser Lücke aufhört zu rechnen
    /// (Mixer im Leerlauf, Insert-Slot im Bypass, Sequenzer-Paar übersprungen), schneidet die
    /// Fahne ab, und der eingefrorene Puffer gibt sie bei der nächsten Gelegenheit als Geisterecho
    /// wieder her.
    pub fn ruht(&self) -> bool {
        self.stille_frames >= self.puffer[0].len()
            && self.daempfer[0].abs() < STILLE_SCHWELLE
            && self.daempfer[1].abs() < STILLE_SCHWELLE
    }
}

/// Die Verzögerung in Sekunden aus Beats und Tempo.
///
/// In `f64` und nicht in `f32`: Eine Achtel bei 128 BPM ist 0,234375 s; über
/// Minuten summiert sich der Rundungsfehler einer `f32`-Rechnung sichtbar
/// gegen das Beatgrid.
pub fn sekunden_aus_beats(bpm: f64, beats: f64) -> f64 {
    if bpm <= 0.0 || beats <= 0.0 {
        return 0.0;
    }
    (60.0 / bpm) * beats
}

/// Der Rückkopplungsfaktor, damit das Echo nach `t60` Sekunden −60 dB leise ist.
///
/// Nach `n` Durchläufen steht der Pegel bei `g^n`; „unhörbar" heisst −60 dB,
/// also `10^(−3)`. Mit `n = t60 / t` folgt `g = 10^(−3·t/t60)`.
pub fn rueckkopplung_aus_nachhall(t: f64, t60: f64) -> f32 {
    if t60 <= 0.0 || t <= 0.0 {
        return 0.0;
    }
    // Nie ganz 1: Bei g = 1 schaukelt sich der Puffer auf, bis er klemmt.
    (10f64.powf(-3.0 * t / t60)).clamp(0.0, 0.99) as f32
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Der Rückkopplungsfaktor aus der Formel, zum Vergleich.
    fn erwartet(t: f64, t60: f64) -> f32 {
        10f64.powf(-3.0 * t / t60) as f32
    }

    #[test]
    fn die_rueckkopplung_folgt_der_nachhallzeit() {
        let mut e = Echo::neu(48_000.0);
        // Eine halbe Sekunde Verzögerung bei 120 BPM = ein Beat.
        e.setze_zeit(sekunden_aus_beats(120.0, 1.0));
        e.setze_rueckkopplung(rueckkopplung_aus_nachhall(
            sekunden_aus_beats(120.0, 1.0),
            2.0,
        ));
        let g = erwartet(0.5, 2.0);
        assert!(
            (e.rueckkopplung - g).abs() < 1e-4,
            "erwartet {g}, bekommen {}",
            e.rueckkopplung
        );
    }

    #[test]
    fn eine_laengere_nachhallzeit_koppelt_staerker_zurueck() {
        let mut kurz = Echo::neu(48_000.0);
        let mut lang = Echo::neu(48_000.0);
        for e in [&mut kurz, &mut lang] {
            e.setze_zeit(sekunden_aus_beats(128.0, 0.5));
        }
        kurz.setze_rueckkopplung(rueckkopplung_aus_nachhall(
            sekunden_aus_beats(128.0, 0.5),
            0.5,
        ));
        lang.setze_rueckkopplung(rueckkopplung_aus_nachhall(
            sekunden_aus_beats(128.0, 0.5),
            4.0,
        ));
        assert!(
            lang.rueckkopplung > kurz.rueckkopplung,
            "{} muss groesser sein als {}",
            lang.rueckkopplung,
            kurz.rueckkopplung
        );
    }

    #[test]
    fn die_rueckkopplung_bleibt_unter_eins() {
        // Sonst schaukelt sich der Puffer auf, bis er klemmt.
        let mut e = Echo::neu(48_000.0);
        e.setze_zeit(sekunden_aus_beats(128.0, 0.25));
        e.setze_rueckkopplung(rueckkopplung_aus_nachhall(
            sekunden_aus_beats(128.0, 0.25),
            3600.0,
        ));
        assert!(e.rueckkopplung <= 0.99, "{}", e.rueckkopplung);
    }

    #[test]
    fn ein_impuls_kommt_nach_der_verzoegerung_wieder() {
        let mut e = Echo::neu(48_000.0);
        // 120 BPM, ein Beat = 0,5 s = 24 000 Samples.
        e.setze_zeit(sekunden_aus_beats(120.0, 1.0));
        e.setze_rueckkopplung(0.0);
        e.setze_daempfung(0.0);

        let mut spitze_bei = 0usize;
        let mut spitze = 0.0f32;
        for n in 0..40_000 {
            let ein = if n == 0 { 1.0 } else { 0.0 };
            let (l, _) = e.schritt(ein, ein);
            if l.abs() > spitze {
                spitze = l.abs();
                spitze_bei = n;
            }
        }
        // Ein Sample Toleranz: Die Leseposition ist gebrochen.
        assert!(
            (spitze_bei as i64 - 24_000).abs() <= 2,
            "der Impuls kam bei {spitze_bei} statt bei 24 000 wieder"
        );
        assert!(spitze > 0.5, "und er war zu leise: {spitze}");
    }

    #[test]
    fn ohne_rueckkopplung_klingt_genau_eine_wiederholung() {
        let mut e = Echo::neu(48_000.0);
        e.setze_zeit(sekunden_aus_beats(120.0, 0.25)); // 6000 Samples
        e.setze_rueckkopplung(0.0);
        e.setze_daempfung(0.0);

        let mut treffer = 0;
        for n in 0..30_000 {
            let ein = if n == 0 { 1.0 } else { 0.0 };
            let (l, _) = e.schritt(ein, ein);
            if l.abs() > 0.1 {
                treffer += 1;
            }
        }
        assert!(
            (1..=3).contains(&treffer),
            "erwartet eine Wiederholung, gezaehlt {treffer} laute Samples"
        );
    }

    /// Die Ringlänge, wie `Echo::neu` sie anlegt.
    fn ringlaenge(e: &Echo) -> usize {
        e.puffer[0].len()
    }

    /// Schiebt `n` Frames Stille durch das Echo und gibt den größten Betrag am Ausgang zurück.
    fn stille_durchlaufen(e: &mut Echo, n: usize) -> f32 {
        let mut spitze = 0.0f32;
        for _ in 0..n {
            let (l, r) = e.schritt(0.0, 0.0);
            spitze = spitze.max(l.abs()).max(r.abs());
        }
        spitze
    }

    /// Unterwegs heisst nicht still: Ein Impuls, der noch im Puffer auf seine Verzögerung
    /// wartet, klingt gerade nicht — `ruht()` darf trotzdem nicht wahr sein, sonst schneidet
    /// der Aufrufer die Fahne ab.
    #[test]
    fn ein_impuls_im_puffer_haelt_das_echo_wach_bis_der_ring_still_beschrieben_ist() {
        let mut e = Echo::neu(48_000.0);
        e.setze_zeit(0.125); // 6000 Samples
        e.setze_rueckkopplung(0.0);
        e.setze_daempfung(0.0);
        assert!(e.ruht(), "ein frisches Echo ruht");

        let _ = e.schritt(1.0, 1.0);
        for n in 1..5_990 {
            let _ = e.schritt(0.0, 0.0);
            assert!(!e.ruht(), "Frame {n}: der Impuls ist noch unterwegs");
        }
        let mut spitze = 0.0f32;
        for _ in 5_990..6_010 {
            spitze = spitze.max(e.schritt(0.0, 0.0).0);
        }
        assert!(
            spitze > 0.9,
            "der Impuls kommt nach 6000 Frames an: {spitze}"
        );
        // Er ist heraus, aber der Ring hat ihn noch nicht überschrieben.
        let laenge = ringlaenge(&e);
        for n in 6_010..laenge {
            let _ = e.schritt(0.0, 0.0);
            assert!(!e.ruht(), "Frame {n}: der Ring ist noch nicht rundum still");
        }
        let _ = e.schritt(0.0, 0.0);
        assert!(e.ruht(), "nach einer Ringlänge Stille ruht das Echo");
    }

    /// Kontrolle: Mit Rückkopplung bleibt das Echo wach, solange Wiederholungen unterwegs
    /// sind — auch in den Lücken, in denen der Dämpfer null zeigt — und ruht erst eine Ringlänge
    /// nach der letzten hörbaren.
    #[test]
    fn mit_rueckkopplung_bleibt_das_echo_in_den_luecken_zwischen_den_wiederholungen_wach() {
        let mut e = Echo::neu(48_000.0);
        e.setze_zeit(0.05); // 2400 Samples
        e.setze_rueckkopplung(0.5);
        e.setze_daempfung(0.0);
        let _ = e.schritt(1.0, 1.0);
        // Die Wiederholungen: 0,5; 0,25; 0,125 … bis unter 1e-7 sind es 24 Durchläufe.
        for n in 1..2_400 * 20 {
            let _ = e.schritt(0.0, 0.0);
            assert!(!e.ruht(), "Frame {n}: die Fahne ist noch nicht aus");
        }
        // Und am Ende ruht es: spätestens nach der 24. Wiederholung plus einer Ringlänge.
        let ende = 2_400 * 25 + ringlaenge(&e);
        for _ in 2_400 * 20..ende {
            let _ = e.schritt(0.0, 0.0);
        }
        assert!(e.ruht(), "nach dem Ausklingen und einer Ringlänge ruht es");
    }

    /// Zeit verlängern im Ruhezustand: Das Echo hat den Ring mit einem langen Ton gefüllt, der
    /// Ton endet, und es ruht. Wird dann die Zeit verlängert, bleibt es in Ruhe (ein Horizont an
    /// der Verzögerung ließe `ruht()` hier auf falsch kippen), und es holt kein Geisterecho
    /// aus dem Puffer.
    ///
    /// Gerechnet für 0,25 / 0,5 / 1,0 / 1,9 s, je auf einem frisch gefüllten Echo.
    #[test]
    fn zeit_verlaengern_im_ruhezustand_haelt_die_ruhe_und_weckt_kein_geisterecho() {
        for neue_zeit in [0.25f64, 0.5, 1.0, 1.9] {
            let mut e = Echo::neu(48_000.0);
            e.setze_zeit(0.125);
            e.setze_rueckkopplung(0.0);
            e.setze_daempfung(0.0);
            // 2,5 s Gleichanteil: Der Ring ist von hinten bis vorn mit 0,5 gefüllt.
            for _ in 0..120_000 {
                let _ = e.schritt(0.5, 0.5);
            }
            // Stille, bis das Echo ruht — es muss in einer Ringlänge plus der Verzögerung gelingen.
            let mut n = 0;
            while !e.ruht() {
                let _ = e.schritt(0.0, 0.0);
                n += 1;
                assert!(
                    n <= ringlaenge(&e) + 6_100,
                    "{neue_zeit} s: das Echo findet nicht in die Ruhe"
                );
            }
            // Jetzt die Zeit verlängern: In Ruhe bleibt es in Ruhe.
            e.setze_zeit(neue_zeit);
            assert!(
                e.ruht(),
                "{neue_zeit} s: eine längere Zeit darf die Ruhe nicht aufheben"
            );
            // Und weckt man es mit Stille, darf nichts zurückkommen: keine Fahne hinter der alten
            // Verzögerung. Genug Frames, dass der Lesekopf die neue Stelle sicher erreicht hat.
            let geist = stille_durchlaufen(&mut e, 4_000);
            assert!(
                geist < 1e-6,
                "{neue_zeit} s: Geisterecho aus dem Puffer, Spitze {geist}"
            );
        }
    }

    /// Kontrolle zum Geisterecho-Test: Das Maß sieht eine Fahne, wenn eine da ist. Wird die
    /// Zeit verlängert, ohne auf die Ruhe zu warten (der Ring ist noch voll), kommt der
    /// alte Inhalt sofort aus dem Puffer — und der Test darüber würde ihn finden.
    #[test]
    fn gegenprobe_ohne_auf_die_ruhe_zu_warten_kommt_das_geisterecho() {
        let mut e = Echo::neu(48_000.0);
        e.setze_zeit(0.125);
        e.setze_rueckkopplung(0.0);
        e.setze_daempfung(0.0);
        for _ in 0..120_000 {
            let _ = e.schritt(0.5, 0.5);
        }
        // Gerade so lange still, dass die kurze Fahne heraus ist (0,125 s plus Sicherheit) —
        // der Ring dahinter ist noch voll.
        let _ = stille_durchlaufen(&mut e, 6_100);
        assert!(!e.ruht(), "der Ring ist noch nicht rundum still");
        e.setze_zeit(1.0);
        let geist = stille_durchlaufen(&mut e, 4_000);
        assert!(
            geist > 0.4,
            "das Maß muss das Geisterecho sehen, wenn es da ist: Spitze {geist}"
        );
    }

    /// Das Eingangssignal der NaN-Tests: 0,1 s Sinus, danach Stille. Auf den Frames 5000 bis 5002
    /// steht — je nach `boese` — NaN, +∞ und −∞ oder (die Referenz) dreimal 0,0.
    fn nan_eingang(n: usize, boese: bool) -> f32 {
        match n {
            5_000 => {
                if boese {
                    f32::NAN
                } else {
                    0.0
                }
            }
            5_001 => {
                if boese {
                    f32::INFINITY
                } else {
                    0.0
                }
            }
            5_002 => {
                if boese {
                    f32::NEG_INFINITY
                } else {
                    0.0
                }
            }
            0..4_800 => (n as f32 * 0.05).sin() * 0.5,
            _ => 0.0,
        }
    }

    /// Ein nicht endlicher Schreibwert zählt als Stille. Bei Rückkopplung 0 ist der Lauf mit
    /// `NaN`/`+∞`/`−∞` bitgleich dem Lauf mit 0,0 an derselben Stelle; mit Rückkopplung bleibt
    /// alles endlich und das Echo findet in die Ruhe.
    #[test]
    fn ein_nicht_endlicher_eingang_zaehlt_als_stille_und_vergiftet_den_ring_nicht() {
        let lauf = |rueck: f32, boese: bool| {
            let mut e = Echo::neu(48_000.0);
            e.setze_zeit(0.01); // 480 Samples
            e.setze_rueckkopplung(rueck);
            e.setze_daempfung(0.3);
            let frames = ringlaenge(&e) + 30_000;
            let mut aus = Vec::with_capacity(frames);
            for n in 0..frames {
                let x = nan_eingang(n, boese);
                aus.push(e.schritt(x, x));
            }
            (aus, e)
        };
        // Bei Rückkopplung 0: bitgleich der Referenz, und beide ruhen.
        let (boese, e_boese) = lauf(0.0, true);
        let (gut, e_gut) = lauf(0.0, false);
        assert!(
            boese.iter().all(|(l, r)| l.is_finite() && r.is_finite()),
            "ein nicht endlicher Eingang hat das Echo vergiftet"
        );
        for (n, (b, g)) in boese.iter().zip(&gut).enumerate() {
            assert_eq!(
                (b.0.to_bits(), b.1.to_bits()),
                (g.0.to_bits(), g.1.to_bits()),
                "Frame {n}: der Lauf mit NaN/∞ weicht von dem mit 0,0 ab"
            );
        }
        assert!(e_gut.ruht(), "die Referenz ruht nicht (Messfehler)");
        assert!(
            e_boese.ruht(),
            "nach NaN/∞ findet das Echo nicht in die Ruhe"
        );
        // Kontrolle: Das Maß sieht ein Echo, wenn eines da ist.
        let spitze = gut.iter().fold(0.0f32, |a, (l, _)| a.max(l.abs()));
        assert!(spitze > 0.4, "der Ton kam nicht an: {spitze}");

        let (mit, e_mit) = lauf(0.5, true);
        assert!(
            mit.iter().all(|(l, r)| l.is_finite() && r.is_finite()),
            "mit Rückkopplung vergiftet ein nicht endlicher Eingang das Echo"
        );
        assert!(e_mit.ruht(), "mit Rückkopplung findet es nicht in die Ruhe");
    }

    /// Auch ein Überlauf der Summe vergiftet den Ring nicht: `links + rückkopplung` kann bei
    /// absurden, aber endlichen Werten nach ±∞ laufen. Der Schreibwert ist der einzige Weg in den
    /// Ring, und er wird endlich gehalten.
    #[test]
    fn ein_ueberlauf_der_summe_vergiftet_den_ring_nicht() {
        let mut e = Echo::neu(48_000.0);
        e.setze_zeit(0.001); // 48 Samples
        e.setze_rueckkopplung(0.99);
        e.setze_daempfung(0.0);
        // Dauerhaft nahe am größten f32: Mit Rückkopplung läuft die Summe über.
        let gross = f32::MAX * 0.9;
        for _ in 0..2_000 {
            let (l, r) = e.schritt(gross, gross);
            assert!(l.is_finite() && r.is_finite(), "Ausgang nicht endlich");
        }
        // Ohne Rückkopplung kreist nichts mehr; was im Ring steht, geht nach einer Ringlänge
        // Stille aus (mit 0,99 bräuchte es für 45 Zehnerpotenzen rund 500 000 Frames).
        e.setze_rueckkopplung(0.0);
        let frames = ringlaenge(&e) + 2_000;
        for n in 0..frames {
            let (l, r) = e.schritt(0.0, 0.0);
            assert!(l.is_finite() && r.is_finite(), "Frame {n}: nicht endlich");
        }
        assert!(
            e.ruht(),
            "nach dem Überlauf findet das Echo nicht in die Ruhe"
        );
    }

    /// `sekunden <= 0.0` ist für `NaN` falsch, und `clamp` lässt `NaN` stehen: Darum wird ein
    /// nicht endlicher Wert eigens abgewiesen: Der alte Wert bleibt, und es beginnt keine
    /// Überblendung.
    #[test]
    fn nicht_endliche_einstellungen_lassen_die_einstellung_stehen() {
        let mut e = Echo::neu(48_000.0);
        e.setze_zeit(0.25);
        e.setze_rueckkopplung(0.4);
        e.setze_daempfung(0.3);
        let (zeit, alt, rueck, daempf, blende) = (
            e.verzoegerung,
            e.alte_verzoegerung,
            e.rueckkopplung,
            e.daempfung,
            e.blende_rest,
        );
        assert!(blende > 0, "Voraussetzung: die Überblendung läuft");
        for boese in [f64::NAN, f64::INFINITY, f64::NEG_INFINITY] {
            e.setze_zeit(boese);
        }
        for boese in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            e.setze_rueckkopplung(boese);
            e.setze_daempfung(boese);
        }
        assert_eq!(e.verzoegerung.to_bits(), zeit.to_bits(), "Verzögerung");
        assert_eq!(e.alte_verzoegerung.to_bits(), alt.to_bits(), "alter Kopf");
        assert_eq!(e.rueckkopplung.to_bits(), rueck.to_bits(), "Rückkopplung");
        assert_eq!(e.daempfung.to_bits(), daempf.to_bits(), "Dämpfung");
        assert_eq!(e.blende_rest, blende, "es darf keine Überblendung beginnen");
        // Und es rechnet danach endlich weiter.
        for n in 0..60_000 {
            let x = if n == 0 { 1.0 } else { 0.0 };
            let (l, r) = e.schritt(x, x);
            assert!(l.is_finite() && r.is_finite(), "Frame {n}: nicht endlich");
        }
        // Kontrolle: Ein endlicher Wert wirkt weiterhin.
        e.setze_rueckkopplung(0.9);
        assert_eq!(e.rueckkopplung, 0.9);
    }

    /// `leeren` löscht die Fahne, nicht die Einstellung (eingefrorene Insert-Fahne nach einem
    /// Kanalzahlwechsel).
    #[test]
    fn leeren_loescht_die_fahne_und_laesst_die_einstellung_stehen() {
        let gefuellt = || {
            let mut e = Echo::neu(48_000.0);
            e.setze_zeit(0.125);
            e.setze_rueckkopplung(0.5);
            e.setze_daempfung(0.2);
            for _ in 0..4_800 {
                let _ = e.schritt(0.5, -0.5);
            }
            e
        };
        // Kontrolle zuerst: Ohne `leeren` kommt die Fahne.
        let mut e = gefuellt();
        assert!(!e.ruht(), "mit Inhalt darf das Echo nicht ruhen");
        let ohne = stille_durchlaufen(&mut e, 12_000);
        assert!(ohne > 0.4, "das Maß muss die Fahne sehen: {ohne}");

        let mut e = gefuellt();
        let (zeit, rueck, daempf) = (e.verzoegerung, e.rueckkopplung, e.daempfung);
        e.leeren();
        assert!(e.ruht(), "nach `leeren` ruht das Echo");
        assert_eq!(e.verzoegerung, zeit);
        assert_eq!(e.rueckkopplung, rueck);
        assert_eq!(e.daempfung, daempf);
        let doppelt = 2 * ringlaenge(&e);
        let mit = stille_durchlaufen(&mut e, doppelt);
        assert_eq!(mit, 0.0, "nach `leeren` kommt nichts mehr aus dem Ring");
        assert!(e.ruht());
    }

    /// Das Löschen durch Überschreiben als Vergleichsmaß: ein `fill` über beide Ringe, alles
    /// andere wie `leeren`, und die Ringlänge als `gueltig` (jede Stelle steht wieder für einen
    /// echten Wert).
    fn leeren_mit_fill(e: &mut Echo) {
        e.puffer[0].fill(0.0);
        e.puffer[1].fill(0.0);
        e.daempfer = [0.0; 2];
        if let Some(w) = e.wunsch.take() {
            e.verzoegerung = w;
        }
        e.alte_verzoegerung = e.verzoegerung;
        e.blende_rest = 0;
        e.stille_frames = e.puffer[0].len();
        e.gueltig = e.puffer[0].len();
    }

    #[test]
    fn leeren_ist_o1_und_beruehrt_den_ring_nicht() {
        let mut e = Echo::neu(48_000.0);
        e.setze_zeit(0.125);
        e.setze_rueckkopplung(0.5);
        e.setze_daempfung(0.2);
        for _ in 0..4_800 {
            let _ = e.schritt(0.5, -0.5);
        }
        let voll = |e: &Echo| e.puffer[0].iter().filter(|&&x| x != 0.0).count();
        let vorher = voll(&e);
        assert!(vorher > 4_000, "Voraussetzung: der Ring trägt die Fahne");
        e.leeren();
        assert_eq!(
            voll(&e),
            vorher,
            "`leeren` hat den Ring angefasst: O(1) heisst, kein Byte wird geschrieben"
        );
        // Und trotzdem ist die Fahne weg: nichts kommt aus dem Ring, und es ruht.
        assert!(e.ruht());
        assert_eq!(stille_durchlaufen(&mut e, 12_000), 0.0);
    }

    /// Bitgleich zum gefüllten Ring. Zwei Echos mit gleicher Vorgeschichte, eines mit `leeren`
    /// (O(1)), eines mit `fill`; danach derselbe Eingang — Rauschen, wechselnde Verzögerungen
    /// (auch mitten in einer Überblendung), über mehr als eine Ringlänge hinaus (bis `gueltig` die
    /// Ringlänge erreicht hat) und darüber. Jeder Ausgabewert und `ruht()` gleich.
    #[test]
    fn leeren_klingt_wie_ein_gefuellter_ring_bitgleich() {
        for (zeit, rueck, daempf) in [
            (0.125f64, 0.6f32, 0.2f32),
            (0.01, 0.0, 0.0),
            (1.9, 0.9, 0.5),
        ] {
            let neu = || {
                let mut e = Echo::neu(48_000.0);
                e.setze_zeit(zeit);
                e.setze_rueckkopplung(rueck);
                e.setze_daempfung(daempf);
                e
            };
            let mut schnell = neu();
            let mut fuell = neu();
            let rausch = |n: usize| (n as f32 * 0.37).sin() * 0.5 + (n as f32 * 1.91).cos() * 0.3;
            // Vorgeschichte: Der Ring füllt sich vollständig mit Signal.
            for n in 0..2 * ringlaenge(&schnell) {
                let x = rausch(n);
                let a = schnell.schritt(x, -x);
                let b = fuell.schritt(x, -x);
                assert_eq!(
                    (a.0.to_bits(), a.1.to_bits()),
                    (b.0.to_bits(), b.1.to_bits())
                );
            }
            schnell.leeren();
            leeren_mit_fill(&mut fuell);
            // Danach: Eingang, Zeitwechsel mitten in der Überblendung, und lange genug, dass
            // `gueltig` die Ringlänge erreicht (zwei Ringlängen und etwas mehr).
            let frames = 2 * ringlaenge(&schnell) + 5_000;
            let wechsel = [0.05f64, 0.5, 1.5, 0.0123];
            for n in 0..frames {
                if n % 7_000 == 3_000 {
                    let z = wechsel[(n / 7_000) % wechsel.len()];
                    schnell.setze_zeit(z);
                    fuell.setze_zeit(z);
                }
                let x = if n < 30_000 { rausch(n + 7) } else { 0.0 };
                let a = schnell.schritt(x, 0.5 * x);
                let b = fuell.schritt(x, 0.5 * x);
                assert_eq!(
                    (a.0.to_bits(), a.1.to_bits()),
                    (b.0.to_bits(), b.1.to_bits()),
                    "Echo {zeit} s, Frame {n} nach dem Löschen"
                );
                assert_eq!(schnell.ruht(), fuell.ruht(), "Frame {n}: ruht()");
            }
        }
    }

    /// Ein 100-Hz-Sinus mit Amplitude 0,5 bei 48 kHz — der Eingang der Zeitbefehls-Tests. Seine
    /// Steigung ist bekannt (höchstens 0,0065 je Frame), ein Sprung also messbar. In `f64` gerechnet:
    /// Ein `f32`-Argument von 26 000 rad rauschte schon im Eingang.
    fn sinus_100(n: usize) -> f32 {
        (0.5 * (2.0 * std::f64::consts::PI * 100.0 * n as f64 / 48_000.0).sin()) as f32
    }

    /// Wo der Test die Befehle setzt: Der Ausgang (Eingang um 24 000 Frames verzögert) steht in
    /// Frame `N0 − 1 = 29 880 = 24 000 + 120 + 12 · 480` auf einem Scheitel — dort ist der
    /// nächste natürliche Schritt fast null (4,3e-5), und ein Wechsel auf den um 5 ms (eine halbe
    /// Periode) versetzten Kopf wäre ein Sprung von fast −1,0.
    const N0: usize = 29_881;

    /// Füttert ein frisches Echo (Zeit 0,5 s, keine Rückkopplung) bis `N0` und gibt es mit dem
    /// letzten Ausgangswert zurück.
    fn echo_auf_dem_scheitel() -> (Echo, f32) {
        let mut e = Echo::neu(48_000.0);
        e.setze_rueckkopplung(0.0);
        e.setze_daempfung(0.0);
        let mut zuletzt = 0.0f32;
        for n in 0..N0 {
            zuletzt = e.schritt(sinus_100(n), sinus_100(n)).0;
        }
        assert!(
            zuletzt.abs() > 0.499,
            "Voraussetzung: der Ausgang steht auf einem Scheitel: {zuletzt}"
        );
        (e, zuletzt)
    }

    /// Läuft `frames` Frames ab `N0` weiter und gibt zurück: den ersten Nachbarschritt (zum
    /// letzten Wert vor dem Befehl) und den größten Nachbarschritt überhaupt.
    fn nachbarschritte(e: &mut Echo, vorher: f32, frames: usize) -> (f32, f32) {
        let mut letzter = vorher;
        let mut erster = None;
        let mut groesster = 0.0f32;
        for n in N0..N0 + frames {
            let w = e.schritt(sinus_100(n), sinus_100(n)).0;
            let schritt = w - letzter;
            erster.get_or_insert(schritt);
            groesster = groesster.max(schritt.abs());
            letzter = w;
        }
        (erster.unwrap_or(0.0), groesster)
    }

    /// Die größte natürliche Steigung des Ausgangs: 100 Hz, Amplitude 0,5, dazu höchstens 0,002
    /// aus der Überblendung zweier um eine halbe Periode versetzter Köpfe (Unterschied bis 1,0 über
    /// 512 Frames) — und etwas Luft.
    const ERLAUBTER_SCHRITT: f32 = 0.012;

    /// Zwei Zeitbefehle im selben Block springen nicht.
    #[test]
    fn zwei_zeitbefehle_in_einem_block_springen_nicht() {
        let (mut e, vorher) = echo_auf_dem_scheitel();
        e.setze_zeit(0.505);
        e.setze_zeit(0.510);
        let (erster, groesster) = nachbarschritte(&mut e, vorher, 4_000);
        println!("MESSUNG zwei Befehle: erster Nachbarschritt {erster:.7}, größter {groesster:.6}");
        assert!(
            erster.abs() < 1e-3,
            "der erste Nachbarschritt nach dem Befehl springt: {erster} (erwartet rund 4,3e-5)"
        );
        assert!(
            groesster < ERLAUBTER_SCHRITT,
            "größter Nachbarschritt {groesster}"
        );
        // Und das Ziel gilt: Nach der Blende klingt die Verzögerung 0,510 s (24 480 Frames).
        let n = N0 + 4_000;
        let soll = sinus_100(n - 24_480);
        let ist = e.schritt(sinus_100(n), sinus_100(n)).0;
        assert!((ist - soll).abs() < 1e-6, "{ist} statt {soll}");
    }

    /// Dasselbe in drei Befehlen (0,500 → 0,505 → 0,510 s).
    #[test]
    fn drei_zeitbefehle_in_einem_block_springen_nicht() {
        let (mut e, vorher) = echo_auf_dem_scheitel();
        e.setze_zeit(0.502);
        e.setze_zeit(0.505);
        e.setze_zeit(0.510);
        let (erster, groesster) = nachbarschritte(&mut e, vorher, 4_000);
        println!("MESSUNG drei Befehle: erster Nachbarschritt {erster:.7}, größter {groesster:.6}");
        assert!(erster.abs() < 1e-3, "erster Nachbarschritt {erster}");
        assert!(groesster < ERLAUBTER_SCHRITT, "größter Schritt {groesster}");
    }

    /// Ein Befehl mitten in einer laufenden Blende (die Befehle kommen über mehrere Blöcke, wie
    /// beim Drehen am Knopf): Das zweite Ziel wartet, bis die Blende fertig ist — der letzte
    /// Wunsch gewinnt.
    #[test]
    fn ein_befehl_mitten_in_der_blende_wartet_und_der_letzte_wunsch_gewinnt() {
        let (mut e, vorher) = echo_auf_dem_scheitel();
        e.setze_zeit(0.505);
        // 100 Frames in die Blende (von 512), dann das zweite Ziel.
        let mut letzter = vorher;
        let mut groesster = 0.0f32;
        for n in N0..N0 + 100 {
            let w = e.schritt(sinus_100(n), sinus_100(n)).0;
            groesster = groesster.max((w - letzter).abs());
            letzter = w;
        }
        e.setze_zeit(0.510);
        // Ab wann klingt das letzte Ziel (0,510 s = 24 480 Frames) exakt? Gemessen: der letzte
        // Frame, der noch abweicht.
        let mut letzte_abweichung = N0;
        for n in N0 + 100..N0 + 4_000 {
            let w = e.schritt(sinus_100(n), sinus_100(n)).0;
            groesster = groesster.max((w - letzter).abs());
            letzter = w;
            if (w - sinus_100(n - 24_480)).abs() >= 1e-6 {
                letzte_abweichung = n;
            }
        }
        let bis_exakt = letzte_abweichung + 1 - N0;
        println!(
            "MESSUNG Befehl mitten in der Blende: größter Nachbarschritt {groesster:.6}, \
             der letzte Wunsch gilt exakt {bis_exakt} Frames nach dem ersten Befehl"
        );
        assert!(
            groesster < ERLAUBTER_SCHRITT,
            "größter Nachbarschritt {groesster}"
        );
        // Beide Blenden sind durch (zweimal 512 Frames): Es klingt 0,510 s, nicht 0,505.
        assert!(
            bis_exakt <= 2 * BLENDE as usize + 8,
            "der letzte Wunsch braucht {bis_exakt} Frames"
        );
        let n = N0 + 4_000;
        let ist = e.schritt(sinus_100(n), sinus_100(n)).0;
        assert!((ist - sinus_100(n - 24_480)).abs() < 1e-6, "{ist}");
    }

    /// Zurück zum klingenden Kopf, bevor ein Frame geklungen hat: Die Blende entfällt, der
    /// Ausgang ist Bit für Bit der eines Echos, das nie einen Befehl bekam.
    #[test]
    fn ein_befehl_zurueck_auf_den_klingenden_kopf_hebt_die_blende_auf() {
        let (mut e, _) = echo_auf_dem_scheitel();
        let (mut ohne, _) = echo_auf_dem_scheitel();
        e.setze_zeit(0.505);
        e.setze_zeit(0.500);
        assert_eq!(e.blende_rest, 0, "die Blende entfällt");
        for n in N0..N0 + 2_000 {
            let a = e.schritt(sinus_100(n), sinus_100(n));
            let b = ohne.schritt(sinus_100(n), sinus_100(n));
            assert_eq!(
                (a.0.to_bits(), a.1.to_bits()),
                (b.0.to_bits(), b.1.to_bits())
            );
        }
    }

    #[test]
    fn ein_einzelner_befehl_blendet_wie_vorher() {
        let (mut e, vorher) = echo_auf_dem_scheitel();
        e.setze_zeit(0.510);
        let (erster, groesster) = nachbarschritte(&mut e, vorher, 2_000);
        assert!(erster.abs() < 1e-3, "erster Nachbarschritt {erster}");
        assert!(groesster < ERLAUBTER_SCHRITT, "größter Schritt {groesster}");
    }

    /// Kontrolle des Maßes: Ein harter Wechsel auf den anderen Kopf springt in genau diesem
    /// Aufbau um fast 1,0 — das Maß sähe es.
    #[test]
    fn gegenprobe_ein_harter_wechsel_auf_den_unbehoerten_kopf_springt() {
        let (mut e, vorher) = echo_auf_dem_scheitel();
        // Der harte Wechsel: das erste Ziel als alter Kopf.
        e.alte_verzoegerung = 0.505 * 48_000.0;
        e.verzoegerung = 0.510 * 48_000.0;
        e.blende_rest = BLENDE;
        let (erster, _) = nachbarschritte(&mut e, vorher, 10);
        assert!(erster < -0.9, "der Sprung muss sichtbar sein: {erster}");
    }

    /// Das Löschen nimmt einen wartenden Wunsch mit: Die Blende endet (der Ring ist leer),
    /// und das Ziel gilt sofort — der letzte Wunsch geht nicht verloren.
    #[test]
    fn leeren_uebernimmt_einen_wartenden_wunsch() {
        let (mut e, _) = echo_auf_dem_scheitel();
        e.setze_zeit(0.505);
        for n in N0..N0 + 50 {
            let _ = e.schritt(sinus_100(n), sinus_100(n));
        }
        e.setze_zeit(0.510);
        e.leeren();
        assert_eq!(e.blende_rest, 0);
        assert_eq!(e.verzoegerung, 0.510 * 48_000.0, "der Wunsch gilt");
        assert_eq!(e.alte_verzoegerung, e.verzoegerung);
    }

    #[test]
    fn ein_zeitwechsel_klickt_nicht() {
        // Der Beweis fuer die zwei Leseköpfe: Ohne sie springt das Signal an
        // der Wechselstelle.
        let mut e = Echo::neu(48_000.0);
        e.setze_zeit(sekunden_aus_beats(120.0, 1.0));
        e.setze_rueckkopplung(rueckkopplung_aus_nachhall(
            sekunden_aus_beats(120.0, 1.0),
            2.0,
        ));
        e.setze_daempfung(0.2);

        // Erst den Puffer mit einem Sinus fuellen.
        let mut phase = 0.0f32;
        for _ in 0..48_000 {
            phase += 220.0 / 48_000.0;
            if phase >= 1.0 {
                phase -= 1.0;
            }
            let s = (phase * std::f32::consts::TAU).sin() * 0.5;
            let _ = e.schritt(s, s);
        }

        // Jetzt die Zeit wechseln und auf einen Sprung achten.
        e.setze_zeit(sekunden_aus_beats(120.0, 0.5));
        let mut vorher = 0.0f32;
        let mut groesster_sprung = 0.0f32;
        for n in 0..2_000 {
            let (l, _) = e.schritt(0.0, 0.0);
            if n > 0 {
                groesster_sprung = groesster_sprung.max((l - vorher).abs());
            }
            vorher = l;
        }
        // Ein 220-Hz-Sinus bei 48 kHz aendert sich je Sample um hoechstens
        // 2π·220/48000 ≈ 0,029 seiner Amplitude. Ein echter Sprung waere ein
        // Vielfaches davon.
        assert!(
            groesster_sprung < 0.05,
            "groesster Sprung {groesster_sprung} - das klickt"
        );
    }
}
