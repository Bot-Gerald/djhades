//! Nachhall nach dem Freeverb-Modell: acht Kammfilter parallel, vier
//! Allpässe in Reihe, je Kanal.
//!
//! Läuft im Audio-Callback. Alle Puffer entstehen beim Aufbau.
//!
//! ## Herkunft der Zahlen
//!
//! Die Abstimmung stammt aus Freeverb von Jezar at Dreampoint (Public Domain). Nach
//! `tuning.h` und `revmodel.cpp`: acht Kammfilter mit 1116, 1188, 1277, 1356, 1422,
//! 1491, 1557 und 1617 Samples, vier Allpässe mit 556, 441, 341 und 225, der rechte
//! Kanal um `stereospread = 23` versetzt, Allpass-Rückkopplung 0,5, `fixedgain =
//! 0,015`, `scaleroom = 0,28`, `offsetroom = 0,7`, `scaledamp = 0,4`.

/// Die acht Kammfilterlängen bei 44 100 Hz, linker Kanal.
const KAMM: [usize; 8] = [1116, 1188, 1277, 1356, 1422, 1491, 1557, 1617];
/// Die vier Allpasslängen bei 44 100 Hz, linker Kanal.
const ALLPASS: [usize; 4] = [556, 441, 341, 225];
/// Um wie viele Samples der rechte Kanal versetzt ist. Das macht den Stereo-
/// Eindruck: Zwei identische Kanäle klängen wie ein Punkt in der Mitte.
const VERSATZ: usize = 23;
/// Die Abtastrate, für die die Zahlen oben gelten.
const REFERENZRATE: f64 = 44_100.0;

/// Eingangsdämpfung. Ohne sie übersteuert die Summe aus acht Kammfiltern.
const FESTGAIN: f32 = 0.015;
/// Aus `groesse` (0…1) wird die Kammrückkopplung `groesse · 0,28 + 0,7`.
const SKALA_RAUM: f32 = 0.28;
const VERSATZ_RAUM: f32 = 0.7;
/// Aus `daempfung` (0…1) wird der Tiefpassanteil `daempfung · 0,4`.
const SKALA_DAEMPFUNG: f32 = 0.4;
/// Die Rückkopplung der Allpässe. In Freeverb fest.
const ALLPASS_RUECK: f32 = 0.5;
/// Unter diesem Betrag gilt Eingang oder Ausgang als Stille — dieselbe Schwelle, mit der
/// [`Hall::ruht`] die Tiefpasszustände der Kämme beurteilt.
const STILLE_SCHWELLE: f32 = 1e-7;

/// Ein Kammfilter mit Tiefpass in der Rückkopplung (Lowpass-Feedback-Comb).
#[derive(Debug)]
struct Kamm {
    puffer: Vec<f32>,
    pos: usize,
    speicher: f32,
}

impl Kamm {
    fn neu(laenge: usize) -> Self {
        Self {
            puffer: vec![0.0; laenge.max(1)],
            pos: 0,
            speicher: 0.0,
        }
    }

    #[inline]
    fn schritt(&mut self, ein: f32, rueck: f32, daempfung: f32) -> f32 {
        let aus = self.puffer[self.pos];
        self.speicher = aus * (1.0 - daempfung) + self.speicher * daempfung;
        if self.speicher.is_subnormal() {
            self.speicher = 0.0;
        }
        self.puffer[self.pos] = ein + self.speicher * rueck;
        self.pos = (self.pos + 1) % self.puffer.len();
        aus
    }
}

/// Ein Allpass, wie Freeverb ihn benutzt.
///
/// Es ist nicht der lehrbuchreine Allpass — Freeverb rechnet
/// `aus = puffer − ein` und schreibt `ein + puffer·g`. Das ist die Form, die
/// den bekannten Klang ergibt, und deshalb steht sie hier so.
#[derive(Debug)]
struct Allpass {
    puffer: Vec<f32>,
    pos: usize,
}

impl Allpass {
    fn neu(laenge: usize) -> Self {
        Self {
            puffer: vec![0.0; laenge.max(1)],
            pos: 0,
        }
    }

    #[inline]
    fn schritt(&mut self, ein: f32) -> f32 {
        let gespeichert = self.puffer[self.pos];
        let aus = gespeichert - ein;
        self.puffer[self.pos] = ein + gespeichert * ALLPASS_RUECK;
        if self.puffer[self.pos].is_subnormal() {
            self.puffer[self.pos] = 0.0;
        }
        self.pos = (self.pos + 1) % self.puffer.len();
        aus
    }
}

/// Ein Kanal: acht Kammfilter parallel, vier Allpässe in Reihe.
#[derive(Debug)]
struct Kanal {
    kaemme: [Kamm; 8],
    allpaesse: [Allpass; 4],
}

impl Kanal {
    fn neu(abtastrate: f64, versatz: usize) -> Self {
        let skaliere = |n: usize| ((n + versatz) as f64 * abtastrate / REFERENZRATE) as usize;
        Self {
            kaemme: std::array::from_fn(|i| Kamm::neu(skaliere(KAMM[i]))),
            allpaesse: std::array::from_fn(|i| Allpass::neu(skaliere(ALLPASS[i]))),
        }
    }

    #[inline]
    fn schritt(&mut self, ein: f32, rueck: f32, daempfung: f32) -> f32 {
        // Die acht Kammfilter laufen parallel auf demselben Eingang und werden summiert.
        let mut summe = 0.0;
        for k in &mut self.kaemme {
            summe += k.schritt(ein, rueck, daempfung);
        }
        // Die vier Allpässe dagegen in Reihe: Sie verwischen, was die
        // Kammfilter an Regelmässigkeit übrig gelassen haben.
        for a in &mut self.allpaesse {
            summe = a.schritt(summe);
        }
        summe
    }
}

/// Der Nachhall.
#[derive(Debug)]
pub struct Hall {
    links: Kanal,
    rechts: Kanal,
    rueck: f32,
    daempfung: f32,
    /// Solange sie nicht größer ist als `horizont`, kann noch Inhalt in den Kämmen unterwegs sein:
    /// Er klingt gerade nicht, kommt aber noch.
    stille_frames: usize,
    /// Die längste Kammlänge beider Kanäle: Jeder Kamm mit Inhalt gibt mindestens einmal je Umlauf
    /// etwas aus, also ist nach so vielen stillen Frames nichts mehr in ihm.
    horizont: usize,
}

impl Hall {
    pub fn neu(abtastrate: f32) -> Self {
        let rate = f64::from(abtastrate.max(1.0));
        let links = Kanal::neu(rate, 0);
        let rechts = Kanal::neu(rate, VERSATZ);
        let horizont = links
            .kaemme
            .iter()
            .chain(rechts.kaemme.iter())
            .map(|k| k.puffer.len())
            .max()
            .unwrap_or(0);
        let mut h = Self {
            links,
            rechts,
            rueck: 0.0,
            daempfung: 0.0,
            // Ein leerer Hall: nichts ist unterwegs.
            stille_frames: horizont + 1,
            horizont,
        };
        h.setze_groesse(0.5);
        h.setze_daempfung(0.5);
        h
    }

    /// Wie gross der Raum klingt, 0…1.
    pub fn setze_groesse(&mut self, wert: f32) {
        if wert.is_finite() {
            self.rueck = wert.clamp(0.0, 1.0) * SKALA_RAUM + VERSATZ_RAUM;
        }
    }

    /// Wie stark die Höhen im Nachhall verschwinden, 0…1. Ein nicht endlicher Wert lässt die
    /// Einstellung stehen (aus demselben Grund wie bei der Raumgröße).
    pub fn setze_daempfung(&mut self, wert: f32) {
        if wert.is_finite() {
            self.daempfung = wert.clamp(0.0, 1.0) * SKALA_DAEMPFUNG;
        }
    }

    /// Ein Frame. Nimmt das Sendesignal, gibt das Effektsignal zurück.
    #[inline]
    pub fn schritt(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        let ein = (links + rechts) * FESTGAIN;
        // Ein nicht endlicher Eingang (auch die Summe zweier großer Seiten kann nach ±∞
        // überlaufen) zählt als Stille. Ein Vergleich je Frame, keine Allokation; für jeden
        // endlichen Eingang ändert sich kein Bit.
        let ein = if ein.is_finite() { ein } else { 0.0 };
        // Freeverbs `width` gibt es hier nicht: Bei voller Breite - dem Vorgabewert - ist
        // die Rechnung `wet1 = 1, wet2 = 0`, also die Identität. Der Stereo-Eindruck kommt
        // ohnehin vom `stereospread`-Versatz.
        let aus_l = self.links.schritt(ein, self.rueck, self.daempfung);
        let aus_r = self.rechts.schritt(ein, self.rueck, self.daempfung);
        // Was hörbar hineinging oder herauskommt, hält den Hall wach — auch in den Lücken, in denen
        // die Tiefpasszustände der Kämme null zeigen.
        if ein.abs() > STILLE_SCHWELLE
            || aus_l.abs() > STILLE_SCHWELLE
            || aus_r.abs() > STILLE_SCHWELLE
        {
            self.stille_frames = 0;
        } else {
            self.stille_frames = self.stille_frames.saturating_add(1);
        }
        (aus_l, aus_r)
    }

    /// Löscht die Fahne: alle Kämme, ihre Tiefpasszustände und alle Allpässe.
    ///
    /// Gebraucht, wo ein Hall eingefroren wird, ohne zu ruhen. Ein `fill` über zwölf kurze Ringe je
    /// Kanal, keine Allokation; wer es im Callback ruft, ruft es nur für einen Hall, der nicht ruht
    /// (`!ruht()`).
    pub fn leeren(&mut self) {
        for kanal in [&mut self.links, &mut self.rechts] {
            for kamm in &mut kanal.kaemme {
                kamm.puffer.fill(0.0);
                kamm.speicher = 0.0;
            }
            for allpass in &mut kanal.allpaesse {
                allpass.puffer.fill(0.0);
            }
        }
        // Wie ein frischer Hall: Nichts ist unterwegs.
        self.stille_frames = self.horizont + 1;
    }

    /// Ob nichts mehr nachklingt und nichts mehr unterwegs ist.
    ///
    /// Geprüft wird an den Tiefpasszuständen der Kammfilter — sie tragen die Fahne. Ein
    /// leerer Ringpuffer allein sagt nichts, weil er sich beim nächsten Durchlauf
    /// wieder füllen würde.
    pub fn ruht(&self) -> bool {
        self.stille_frames > self.horizont
            && self
                .links
                .kaemme
                .iter()
                .chain(self.rechts.kaemme.iter())
                .all(|k| k.speicher.abs() < 1e-7)
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn antwort(h: &mut Hall, n: usize) -> Vec<f32> {
        (0..n)
            .map(|i| {
                let ein = if i == 0 { 1.0 } else { 0.0 };
                h.schritt(ein, ein).0
            })
            .collect()
    }

    #[test]
    fn die_laengen_werden_auf_die_abtastrate_skaliert() {
        // Die Freeverb-Zahlen gelten fuer 44 100 Hz. Bei 48 kHz muss jeder
        // Puffer laenger sein, sonst klingt der Hall zu kurz und zu hell.
        let bei44 = Hall::neu(44_100.0);
        let bei48 = Hall::neu(48_000.0);
        let l44 = bei44.links.kaemme[0].puffer.len();
        let l48 = bei48.links.kaemme[0].puffer.len();
        assert_eq!(
            l44, 1116,
            "bei der Referenzrate steht die Zahl aus tuning.h"
        );
        let erwartet = (1116.0 * 48_000.0 / 44_100.0) as usize;
        assert_eq!(l48, erwartet, "bei 48 kHz skaliert mit fs/44100");
        assert!(l48 > l44);
    }

    #[test]
    fn der_rechte_kanal_ist_versetzt() {
        // Ohne den Versatz klaengen beide Seiten gleich, und der Hall stuende
        // als Punkt in der Mitte statt im Raum.
        let h = Hall::neu(44_100.0);
        assert_eq!(h.links.kaemme[0].puffer.len(), 1116);
        assert_eq!(h.rechts.kaemme[0].puffer.len(), 1116 + VERSATZ);
    }

    #[test]
    fn ein_impuls_klingt_lange_nach() {
        let mut h = Hall::neu(48_000.0);
        h.setze_groesse(0.9);
        h.setze_daempfung(0.2);
        let v = antwort(&mut h, 48_000);
        // Eine halbe Sekunde spaeter muss noch etwas da sein.
        let spaet: f32 = v[24_000..].iter().map(|x| x.abs()).sum();
        assert!(spaet > 1e-4, "nach 0,5 s war nichts mehr da: {spaet}");
    }

    /// Unterwegs heisst nicht still: Ein Impuls, der noch seine erste Kammlänge abwartet,
    /// klingt gerade nicht — `ruht()` darf trotzdem nicht wahr sein, sonst schneidet der Aufrufer
    /// die Fahne ab.
    #[test]
    fn ein_impuls_in_den_kaemmen_haelt_den_hall_wach_bis_die_fahne_aus_ist() {
        let mut h = Hall::neu(48_000.0);
        h.setze_groesse(0.0);
        h.setze_daempfung(0.5);
        assert!(h.ruht(), "ein frischer Hall ruht");

        let _ = h.schritt(1.0, 1.0);
        // Vor der ersten Kammlänge (kürzester Kamm links 1214 Frames bei 48 kHz) kommt noch nichts
        // heraus — und der Hall ruht trotzdem nicht.
        for n in 1..1_200 {
            let _ = h.schritt(0.0, 0.0);
            assert!(!h.ruht(), "Frame {n}: der Impuls ist noch in den Kämmen");
        }
        // Dann klingt er, und nach genug Stille ruht der Hall wieder.
        let mut spitze = 0.0f32;
        for _ in 1_200..48_000 {
            spitze = spitze.max(h.schritt(0.0, 0.0).0.abs());
        }
        assert!(spitze > 1e-4, "die Fahne kam: {spitze}");
        for _ in 48_000..240_000 {
            let _ = h.schritt(0.0, 0.0);
        }
        assert!(h.ruht(), "nach dem Ausklingen ruht der Hall wieder");
    }

    /// Das Eingangssignal der NaN-Tests: 0,1 s Sinus, danach Stille; auf den Frames 5000 bis 5002
    /// NaN, +∞ und −∞ — oder (die Referenz) dreimal 0,0.
    fn nan_eingang(n: usize, boese: bool) -> f32 {
        match (n, boese) {
            (5_000, true) => f32::NAN,
            (5_001, true) => f32::INFINITY,
            (5_002, true) => f32::NEG_INFINITY,
            (5_000..=5_002, false) => 0.0,
            (0..4_800, _) => (n as f32 * 0.05).sin() * 0.5,
            _ => 0.0,
        }
    }

    /// Ein nicht endlicher Eingang zählt als Stille: Der Lauf mit `NaN`/`+∞`/`−∞` ist
    /// bitgleich dem Lauf mit 0,0 an derselben Stelle, und der Hall findet in die Ruhe.
    #[test]
    fn ein_nicht_endlicher_eingang_zaehlt_als_stille_und_vergiftet_die_kaemme_nicht() {
        let lauf = |boese: bool| {
            let mut h = Hall::neu(48_000.0);
            h.setze_groesse(0.0);
            h.setze_daempfung(0.5);
            let mut aus = Vec::with_capacity(240_000);
            for n in 0..240_000 {
                let x = nan_eingang(n, boese);
                aus.push(h.schritt(x, x));
            }
            (aus, h)
        };
        let (boese, h_boese) = lauf(true);
        let (gut, h_gut) = lauf(false);
        assert!(
            boese.iter().all(|(l, r)| l.is_finite() && r.is_finite()),
            "ein nicht endlicher Eingang hat den Hall vergiftet"
        );
        for (n, (b, g)) in boese.iter().zip(&gut).enumerate() {
            assert_eq!(
                (b.0.to_bits(), b.1.to_bits()),
                (g.0.to_bits(), g.1.to_bits()),
                "Frame {n}: der Lauf mit NaN/∞ weicht von dem mit 0,0 ab"
            );
        }
        assert!(h_gut.ruht(), "die Referenz ruht nicht (Messfehler)");
        assert!(
            h_boese.ruht(),
            "nach NaN/∞ findet der Hall nicht in die Ruhe"
        );
        // Kontrolle: Das Maß sieht einen Hall, wenn einer da ist.
        let spitze = gut.iter().fold(0.0f32, |a, (l, _)| a.max(l.abs()));
        assert!(spitze > 1e-3, "der Hall klang nicht: {spitze}");
    }

    #[test]
    fn nicht_endliche_einstellungen_lassen_die_einstellung_stehen() {
        let mut h = Hall::neu(48_000.0);
        h.setze_groesse(0.9);
        h.setze_daempfung(0.2);
        let (rueck, daempf) = (h.rueck, h.daempfung);
        for boese in [f32::NAN, f32::INFINITY, f32::NEG_INFINITY] {
            h.setze_groesse(boese);
            h.setze_daempfung(boese);
        }
        assert_eq!(h.rueck.to_bits(), rueck.to_bits(), "Raumgröße");
        assert_eq!(h.daempfung.to_bits(), daempf.to_bits(), "Dämpfung");
        for n in 0..60_000 {
            let x = if n == 0 { 1.0 } else { 0.0 };
            let (l, r) = h.schritt(x, x);
            assert!(l.is_finite() && r.is_finite(), "Frame {n}: nicht endlich");
        }
        // Kontrolle: Ein endlicher Wert wirkt weiterhin.
        h.setze_groesse(0.0);
        assert_eq!(h.rueck, VERSATZ_RAUM);
    }

    /// `leeren` löscht die Fahne, nicht die Einstellung (eingefrorene Insert-Fahne nach einem
    /// Kanalzahlwechsel).
    #[test]
    fn leeren_loescht_die_fahne_und_laesst_die_einstellung_stehen() {
        let gefuellt = || {
            let mut h = Hall::neu(48_000.0);
            h.setze_groesse(0.8);
            h.setze_daempfung(0.3);
            for n in 0..4_800 {
                // Beide Seiten gleich: Der Hall mischt links und rechts zu einem Eingang, und
                // gegenphasig löschten sie einander aus.
                let x = (n as f32 * 0.05).sin() * 0.5;
                let _ = h.schritt(x, x);
            }
            h
        };
        // Kontrolle zuerst: Ohne `leeren` kommt die Fahne.
        let mut h = gefuellt();
        assert!(!h.ruht(), "mit Inhalt darf der Hall nicht ruhen");
        let ohne: f32 = (0..20_000)
            .map(|_| h.schritt(0.0, 0.0).0.abs())
            .fold(0.0, f32::max);
        assert!(ohne > 1e-3, "das Maß muss die Fahne sehen: {ohne}");

        let mut h = gefuellt();
        let (rueck, daempf) = (h.rueck, h.daempfung);
        h.leeren();
        assert!(h.ruht(), "nach `leeren` ruht der Hall");
        assert_eq!(h.rueck, rueck);
        assert_eq!(h.daempfung, daempf);
        let mit: f32 = (0..20_000)
            .map(|_| h.schritt(0.0, 0.0).0.abs())
            .fold(0.0, f32::max);
        assert_eq!(mit, 0.0, "nach `leeren` kommt nichts mehr aus den Kämmen");
        assert!(h.ruht());
    }

    #[test]
    fn ein_groesserer_raum_klingt_laenger_nach() {
        let messe = |groesse: f32| {
            let mut h = Hall::neu(48_000.0);
            h.setze_groesse(groesse);
            h.setze_daempfung(0.2);
            let v = antwort(&mut h, 96_000);
            v[48_000..].iter().map(|x| x.abs()).sum::<f32>()
        };
        let klein = messe(0.1);
        let gross = messe(0.95);
        assert!(
            gross > klein * 2.0,
            "gross {gross} muss deutlich mehr nachklingen als klein {klein}"
        );
    }

    #[test]
    fn mehr_daempfung_nimmt_die_hoehen() {
        let messe = |daempfung: f32| {
            let mut h = Hall::neu(48_000.0);
            h.setze_groesse(0.8);
            h.setze_daempfung(daempfung);
            let v = antwort(&mut h, 48_000);
            let kanten: f32 = v.windows(2).map(|p| (p[1] - p[0]).abs()).sum();
            let pegel: f32 = v.iter().map(|x| x.abs()).sum::<f32>().max(1e-9);
            kanten / pegel
        };
        let hell = messe(0.0);
        let dunkel = messe(1.0);
        assert!(
            hell > dunkel,
            "ungedaempft {hell} muss heller sein als gedaempft {dunkel}"
        );
    }

    #[test]
    fn er_uebersteuert_nicht_bei_musik() {
        // Acht Kammfilter parallel summieren sich - ohne FESTGAIN laege die
        // Spitze weit ueber 1.
        //
        // Nicht mit Gleichspannung: Ein Kammfilter mit g = 0,98 verstaerkt DC im
        // Grenzwert um 1/(1−g) = 50, achtmal parallel also um 400.
        let mut h = Hall::neu(48_000.0);
        h.setze_groesse(1.0);
        h.setze_daempfung(0.0);
        let mut spitze = 0.0f32;
        let mut phase = 0.0f32;
        for _ in 0..96_000 {
            phase += 220.0 / 48_000.0;
            if phase >= 1.0 {
                phase -= 1.0;
            }
            let s = (phase * std::f32::consts::TAU).sin();
            let (l, r) = h.schritt(s, s);
            spitze = spitze.max(l.abs()).max(r.abs());
        }
        // Die Schranke steht bei 2,0 als Regressionsgrenze, nicht als Wunsch: Wer FESTGAIN
        // oder die Kammlaengen anfasst, soll es merken.
        assert!(spitze < 2.0, "Spitze {spitze} bei Sinus mit Vollpegel");
    }
}
