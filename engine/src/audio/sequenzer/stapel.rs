//! Pad und Lead — ein Sägezahnstapel, zwei Voreinstellungen.
//!
//! Echtzeit-Zone.
//!
//! Null transzendente Funktionen je Sample. Der Stapel summiert bis zu sieben
//! verstimmte Sägezähne; jeder kostet eine Addition, einen Vergleich und
//! [`poly_blep`]. Er bleibt damit billiger als der Acid mit seinem Filter.

use super::instrumente::{MAX_NOTE, MIN_NOTE, STIMM_GAIN, frequenz};
use super::synth::{Adsr, poly_blep};

pub(super) const STAPEL_MAX: usize = 7;

/// Die erlaubten Stimmenzahlen. Ungerade, damit es immer eine Mitte
/// gibt — sie trägt die Tonhöhe, und ein Stapel ohne sie klänge verstimmt
/// statt breit.
pub(super) const STIMMENZAHLEN: [f32; 3] = [3.0, 5.0, 7.0];

/// Wie weit die äusserste Stimme bei voller Spreizung verstimmt ist.
///
/// 4 % sind rund zwei Drittel eines Halbtons und damit das, was man als Breite
/// hört.
const MAX_VERSTIMMUNG: f32 = 0.04;

/// Der Anstieg des Pad (Sekunden). Das ist der Unterschied zum Lead.
const PAD_ANSTIEG_S: f32 = 0.6;
/// Der Anstieg des Lead (Sekunden).
const LEAD_ANSTIEG_S: f32 = 0.005;

/// Vorgaben der drei Regler — dieselben Zahlen wie in [`KlangParam::vorgabe`].
const VORGABE_STIMMEN: f32 = 7.0;
const VORGABE_SPREIZUNG: f32 = 0.4;
const VORGABE_AUSKLANG_S: f32 = 0.5;

/// Rastet eine Stimmenzahl auf einen erlaubten Wert.
///
/// Dieselbe Bauart wie `fm::raste_verhaeltnis` und aus demselben Grund: Zwischen 3
/// und 5 gibt es keine halbe Stimme, und ein Schieber bliebe dort stehen, während
/// die Engine still rastete.
#[inline]
pub(super) fn raste_stimmen(wert: f32) -> f32 {
    if !wert.is_finite() {
        return VORGABE_STIMMEN;
    }
    let mut bestes = STIMMENZAHLEN[0];
    let mut abstand = (wert - bestes).abs();
    for v in STIMMENZAHLEN.iter().skip(1) {
        let d = (wert - v).abs();
        if d < abstand {
            abstand = d;
            bestes = *v;
        }
    }
    bestes
}

/// Bis zu sieben verstimmte Sägezähne, eine Hüllkurve.
///
/// Pad und Lead sind derselbe Typ. Sie unterscheiden sich in genau einer Zahl,
/// die kein Regler ist: dem Anstieg.
#[derive(Debug, Clone, Copy)]
pub struct Stapel {
    abtastrate: f32,
    /// Phase je Stimme in `[0, 1)` — die Form, die [`poly_blep`] erwartet.
    phase: [f32; STAPEL_MAX],
    /// Phasenzuwachs je Stimme und Sample. In `stimmen_neu` gerechnet.
    dt: [f32; STAPEL_MAX],
    /// Gewicht je Stimme: Mitte 1,0, die anderen `spreizung`.
    gewicht: [f32; STAPEL_MAX],
    note: u8,
    /// Wie viele Stimmen wirklich laufen — 3, 5 oder 7.
    stimmen: usize,
    spreizung: f32,
    /// Ein Faktor, der die Summe wieder auf Sendehöhe bringt.
    ausgleich: f32,
    ausklang_s: f32,
    huelle: Adsr,
    haltedauer: u32,
    rest: u32,
    staerke: f32,
}

impl Stapel {
    /// Ein Pad: derselbe Stapel mit langsamem Anstieg.
    pub fn pad(abtastrate: f32) -> Self {
        Self::neu(abtastrate, PAD_ANSTIEG_S)
    }

    /// Ein Lead: derselbe Stapel, der sofort da ist.
    pub fn lead(abtastrate: f32) -> Self {
        Self::neu(abtastrate, LEAD_ANSTIEG_S)
    }

    fn neu(abtastrate: f32, anstieg_s: f32) -> Self {
        let note = 48; // C3, wie das E-Piano.
        let mut s = Self {
            abtastrate,
            phase: [0.0; STAPEL_MAX],
            dt: [0.0; STAPEL_MAX],
            gewicht: [0.0; STAPEL_MAX],
            note,
            stimmen: VORGABE_STIMMEN as usize,
            spreizung: VORGABE_SPREIZUNG,
            ausgleich: 1.0,
            ausklang_s: VORGABE_AUSKLANG_S,
            // Sustain 1,0: Der Stapel hält, bis losgelassen wird — er ist
            // eine Fläche und kein Anschlag. Der Abfall ist deshalb kurz
            // und ohne Wirkung; er steht nur da, weil `Adsr` vier Zeiten
            // will.
            huelle: Adsr::neu(abtastrate, anstieg_s, 0.001, 1.0, VORGABE_AUSKLANG_S),
            haltedauer: (abtastrate * 0.25) as u32,
            rest: 0,
            staerke: 1.0,
        };
        s.phasen_verteilen();
        s.stimmen_neu();
        s
    }

    /// Rechnet Phasenzuwächse, Gewichte und Ausgleich neu.
    ///
    /// Einmal je Befehl, nie je Sample. Hier steht der eine `powf` (in
    /// [`frequenz`]) und die eine Wurzel.
    fn stimmen_neu(&mut self) {
        let f0 = frequenz(self.note);
        let fs = self.abtastrate.max(1.0);
        // Die Versätze liegen symmetrisch um 0 und reichen von −1 bis +1.
        // Bei drei Stimmen also −1, 0, +1; bei sieben in Sechsteln.
        let halb = (self.stimmen - 1) as f32 / 2.0;
        let mut summe = 0.0f32;
        for i in 0..self.stimmen {
            let versatz = if halb > 0.0 {
                (i as f32 - halb) / halb
            } else {
                0.0
            };
            let faktor = 1.0 + self.spreizung * MAX_VERSTIMMUNG * versatz;
            self.dt[i] = (f0 * faktor / fs).clamp(0.0, 0.5);
            // Die Mischkurve: Die Mitte trägt immer voll; die anderen kommen mit der Spreizung
            // herein.
            self.gewicht[i] = if versatz == 0.0 { 1.0 } else { self.spreizung };
            summe += self.gewicht[i];
        }
        for i in self.stimmen..STAPEL_MAX {
            self.dt[i] = 0.0;
            self.gewicht[i] = 0.0;
        }
        // Über die Gewichtssumme, nicht über `1/√n`.
        self.ausgleich = if summe > 0.0 { 1.0 / summe.sqrt() } else { 1.0 };
    }

    pub fn setze_note(&mut self, note: u8) {
        self.note = note.clamp(MIN_NOTE, MAX_NOTE);
        self.stimmen_neu();
    }

    #[inline]
    pub fn skaliere_tonhoehe(&mut self, faktor: f32) {
        if !faktor.is_finite() || faktor <= 0.0 {
            return;
        }
        for dt in self.dt.iter_mut().take(self.stimmen) {
            *dt = (*dt * faktor).clamp(0.0, 0.5);
        }
    }

    pub fn note(&self) -> u8 {
        self.note
    }

    /// Wie viele Sägezähne laufen — gerastet auf 3, 5 oder 7.
    pub fn setze_stimmen(&mut self, wert: f32) {
        let neu = raste_stimmen(wert) as usize;
        if neu == self.stimmen {
            return;
        }
        self.stimmen = neu;
        // Ruht er, gibt es nichts zu knacken, und er startet wieder sauber gefächert.
        if self.huelle.ruht() {
            self.phasen_verteilen();
        }
        self.stimmen_neu();
    }

    /// Fächert die Startphasen gleichmässig über eine Periode.
    ///
    /// Solange sie noch beieinander liegen — bei 4 % Verstimmung sind das die ersten
    /// Zehntelsekunden — schlagen ihre Kanten im selben Sample um, und die Reste, die
    /// [`poly_blep`] je Stimme übrig lässt, addieren sich.
    ///
    /// Gefächert liegt jede Kante an einer anderen Stelle, und die Summe
    /// hat nur noch einen einzelnen Kantenrest.
    fn phasen_verteilen(&mut self) {
        let halb = (self.stimmen - 1) as f32 / 2.0;
        for i in 0..STAPEL_MAX {
            self.phase[i] = if i < self.stimmen {
                ((i as f32 - halb) / self.stimmen as f32).rem_euclid(1.0)
            } else {
                0.0
            };
        }
    }

    /// Wie weit die Stimmen auseinanderliegen, 0…1.
    pub fn setze_spreizung(&mut self, wert: f32) {
        // Auch hier, nicht nur beim Aufrufer. `Klangzustand::setze_param` weist NaN
        // schon ab, und heute ist das der einzige Weg hierher.
        if !wert.is_finite() {
            return;
        }
        self.spreizung = wert.clamp(0.0, 1.0);
        self.stimmen_neu();
    }

    /// Wie lange der Ton nach dem Loslassen ausklingt (Sekunden).
    ///
    /// Ändert nur die Ausklangflanke, nicht die ganze Hüllkurve. Eine neue `Adsr`
    /// startete in `Phase::Ruhe` mit Wert 0 und schnitte den Ton ab.
    pub fn setze_ausklang(&mut self, sekunden: f32) {
        if !sekunden.is_finite() {
            return;
        }
        self.ausklang_s = sekunden.clamp(0.05, 3.0);
        self.huelle
            .setze_ausklangzeit(self.abtastrate, self.ausklang_s);
    }

    /// Schlägt an. Die Phasen bleiben stehen.
    pub fn anschlag_mit_staerke(&mut self, samples: u32, staerke: f32) {
        self.staerke = staerke.clamp(0.0, 1.0);
        self.huelle.anschlag();
        self.rest = if samples > 0 {
            samples
        } else {
            self.haltedauer
        };
    }

    /// Lässt den gehaltenen Ton los — und nimmt ihm die Restlaufzeit, sonst liefe der
    /// Weg in den Ausklang zweimal.
    pub fn loslassen(&mut self) {
        self.rest = 0;
        self.huelle.loslassen();
    }

    #[inline]
    pub fn naechstes(&mut self) -> f32 {
        // `HALTEN` zählt nicht herunter.
        if self.rest > 0 && self.rest != super::klang::HALTEN {
            self.rest -= 1;
            if self.rest == 0 {
                self.huelle.loslassen();
            }
        }
        if self.huelle.ruht() {
            return 0.0;
        }
        let mut summe = 0.0f32;
        for i in 0..self.stimmen {
            let dt = self.dt[i];
            let mut p = self.phase[i] + dt;
            if p >= 1.0 {
                p -= 1.0;
            }
            self.phase[i] = p;
            summe += (2.0 * p - 1.0 - poly_blep(p, dt)) * self.gewicht[i];
        }
        summe * self.ausgleich * self.huelle.naechstes() * self.staerke * STIMM_GAIN
    }

    pub fn ruht(&self) -> bool {
        self.huelle.ruht()
    }

    #[cfg(test)]
    fn stimmenzahl(&self) -> usize {
        self.stimmen
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f32 = 48_000.0;

    fn spitze(w: &[f32]) -> f32 {
        w.iter().fold(0.0f32, |m, &x| m.max(x.abs()))
    }

    /// Rendert `n` Samples eines gehaltenen Tons.
    fn gehalten(s: &mut Stapel, n: usize) -> Vec<f32> {
        s.anschlag_mit_staerke(super::super::klang::HALTEN, 1.0);
        (0..n).map(|_| s.naechstes()).collect()
    }

    /// Der Test dieses Klangs. Ein Stapel ist breit, weil seine Stimmen
    /// gegeneinander laufen — und das hört man als Schwebung: Die Hüllkurve
    /// der Summe schwankt, während ein einzelner Sägezahn gleichmässig
    /// bleibt.
    ///
    /// Gemessen wird der Unterschied zwischen grösster und kleinster Halbwellen-Spitze
    /// über eine Sekunde.
    #[test]
    fn die_spreizung_erzeugt_schwebung() {
        let schwankung = |spreizung: f32| {
            let mut s = Stapel::lead(FS);
            s.setze_spreizung(spreizung);
            let w = gehalten(&mut s, 48_000);
            // Blockweise Spitzen über je 10 ms.
            let mut hoch = 0.0f32;
            let mut tief = f32::MAX;
            for block in w.chunks(480).skip(10) {
                let p = spitze(block);
                if p > hoch {
                    hoch = p;
                }
                if p < tief {
                    tief = p;
                }
            }
            if hoch > 0.0 {
                (hoch - tief) / hoch
            } else {
                0.0
            }
        };
        let breit = schwankung(1.0);
        let eng = schwankung(0.0);
        assert!(
            breit > 0.05,
            "ein gespreizter Stapel schwebt nicht (Schwankung {breit:.3})"
        );
        assert!(
            eng < breit * 0.5,
            "OHNE Spreizung schwebt es genauso ({eng:.3} gegen {breit:.3}) \
             - dann misst der Test nicht die Spreizung"
        );
    }

    /// Ohne Spreizung ist der Stapel ein einzelner Sägezahn.
    ///
    /// Die stärkste Form der Kontrolle: Nicht „ähnlich", sondern Sample
    /// für Sample gleich wie ein Stapel mit einer einzigen Stimme.
    #[test]
    fn ohne_spreizung_ist_er_ein_saegezahn() {
        let mut breit = Stapel::lead(FS);
        breit.setze_stimmen(7.0);
        breit.setze_spreizung(0.0);
        let mut schmal = Stapel::lead(FS);
        schmal.setze_stimmen(3.0);
        schmal.setze_spreizung(0.0);
        let a = gehalten(&mut breit, 4_800);
        let b = gehalten(&mut schmal, 4_800);
        for (i, (x, y)) in a.iter().zip(b.iter()).enumerate() {
            assert_eq!(
                x.to_bits(),
                y.to_bits(),
                "Frame {i}: ohne Spreizung klingen 7 und 3 Stimmen nicht gleich ({x} vs {y})"
            );
        }
    }

    /// Die Stimmenzahl rastet, und krumme Eingaben landen auf dem nächsten
    /// erlaubten Wert.
    #[test]
    fn die_stimmenzahl_rastet() {
        for (eingabe, erwartet) in [
            (0.0f32, 3.0f32),
            (3.4, 3.0),
            // 4,1 liegt naeher an 5 (0,9) als an 3 (1,1): Die Mitte
            // zwischen 3 und 5 ist 4,0.
            (4.1, 5.0),
            (4.6, 5.0),
            (5.9, 5.0),
            (6.1, 7.0),
            (99.0, 7.0),
        ] {
            assert_eq!(raste_stimmen(eingabe), erwartet, "Eingabe {eingabe}");
        }
        // Genau in der Mitte bleibt der kleinere Wert stehen: Der Vergleich
        // ist ein striktes `<`, der erste Treffer gewinnt. Irgendwohin muss
        // die Mitte, und die schmalere Stimme ist die harmlosere Antwort.
        assert_eq!(raste_stimmen(4.0), 3.0);
        assert_eq!(raste_stimmen(6.0), 5.0);
        assert_eq!(raste_stimmen(f32::NAN), VORGABE_STIMMEN);
        assert_eq!(raste_stimmen(f32::INFINITY), VORGABE_STIMMEN);

        let mut s = Stapel::pad(FS);
        for v in STIMMENZAHLEN {
            s.setze_stimmen(v);
            assert_eq!(s.stimmenzahl(), v as usize);
        }
    }

    /// Mehr Stimmen machen den Klang nicht lauter.
    ///
    /// Das ist der Zweck des Ausgleichs — ohne ihn wäre ein Pad siebenmal
    /// so laut wie ein Sägezahn und risse die Summe auf.
    #[test]
    fn mehr_stimmen_reissen_die_summe_nicht_auf() {
        let mut vorher = 0.0f32;
        for n in STIMMENZAHLEN {
            let mut s = Stapel::pad(FS);
            s.setze_stimmen(n);
            s.setze_spreizung(1.0);
            let p = spitze(&gehalten(&mut s, 24_000));
            assert!(p > 0.02, "{n} Stimmen zu leise: {p}");
            // Die Decke ist hergeleitet, nicht geraten. Der Ausgleich ist ein
            // RMS-Ausgleich (1/Wurzel der Gewichtssumme).
            let decke = STIMM_GAIN * n.sqrt() * 1.05;
            assert!(p < decke, "{n} Stimmen zu laut: {p} (Decke {decke})");
            if vorher > 0.0 {
                assert!(
                    p < vorher * 1.6,
                    "{n} Stimmen sind viel lauter als die Stufe davor ({p} gegen {vorher})"
                );
            }
            vorher = p;
        }
    }

    /// Das Pad kommt langsam, das Lead sofort — der einzige Unterschied.
    #[test]
    fn das_pad_kommt_langsamer_als_das_lead() {
        let anstieg = |mut s: Stapel| {
            let w = gehalten(&mut s, 48_000);
            let ziel = spitze(&w) * 0.5;
            // Der erste Block von 10 ms, dessen Spitze die halbe Höhe
            // erreicht — in Millisekunden.
            w.chunks(480)
                .position(|b| spitze(b) >= ziel)
                .map(|i| i * 10)
                .unwrap_or(usize::MAX)
        };
        let pad = anstieg(Stapel::pad(FS));
        let lead = anstieg(Stapel::lead(FS));
        assert!(
            lead <= 20,
            "das Lead braucht {lead} ms bis zur halben Hoehe"
        );
        assert!(pad >= 100, "das Pad ist nach {pad} ms schon halb da");
        assert!(pad > lead * 5, "Pad {pad} ms, Lead {lead} ms");
    }

    /// Ohne Anschlag ist er still — und mit klingt er.
    #[test]
    fn ohne_anschlag_ist_er_still() {
        for mut s in [Stapel::pad(FS), Stapel::lead(FS)] {
            for i in 0..4_800 {
                assert_eq!(s.naechstes(), 0.0, "Frame {i}");
            }
            assert!(s.ruht());
            let w = gehalten(&mut s, 48_000);
            assert!(spitze(&w) > 0.02, "zu leise: {}", spitze(&w));
        }
    }

    /// Loslassen wirkt, und der Ton kommt danach zur Ruhe.
    #[test]
    fn loslassen_beendet_den_ton() {
        let mut s = Stapel::lead(FS);
        s.setze_ausklang(0.1);
        s.anschlag_mit_staerke(super::super::klang::HALTEN, 1.0);
        // Er hält: nach einer Sekunde klingt er noch.
        for _ in 0..48_000 {
            s.naechstes();
        }
        assert!(!s.ruht(), "der gehaltene Ton ist von selbst verstummt");
        s.loslassen();
        for _ in 0..48_000 {
            s.naechstes();
        }
        assert!(s.ruht(), "nach dem Loslassen ruht er nicht");
    }

    /// Die Stärke skaliert den Ton, ohne seine Farbe zu ändern.
    #[test]
    fn die_staerke_aendert_nur_die_lautstaerke() {
        let mit = |staerke: f32| {
            let mut s = Stapel::lead(FS);
            s.anschlag_mit_staerke(super::super::klang::HALTEN, staerke);
            (0..4_800).map(|_| s.naechstes()).collect::<Vec<_>>()
        };
        let laut = mit(1.0);
        let leise = mit(0.5);
        for (i, (a, b)) in laut.iter().zip(leise.iter()).enumerate() {
            assert!(
                (a * 0.5 - b).abs() < 1e-6,
                "Frame {i}: halbe Staerke ist nicht der halbe Ton ({a} vs {b})"
            );
        }
    }

    /// Die Note wirkt, und der Umfang ist derselbe wie bei den anderen
    /// melodischen Klängen.
    #[test]
    fn die_note_wirkt_und_bleibt_im_umfang() {
        let mit = |note: u8| {
            let mut s = Stapel::lead(FS);
            s.setze_note(note);
            gehalten(&mut s, 2_400)
        };
        assert_ne!(mit(36), mit(60));
        let mut s = Stapel::pad(FS);
        s.setze_note(0);
        assert_eq!(s.note(), MIN_NOTE);
        s.setze_note(127);
        assert_eq!(s.note(), MAX_NOTE);
    }

    /// Kein Sample verlässt den gültigen Bereich — auch nicht bei sieben
    /// Stimmen, voller Spreizung und der höchsten Note.
    #[test]
    fn nichts_entgleist() {
        for anstieg in [Stapel::pad(FS), Stapel::lead(FS)] {
            let mut s = anstieg;
            s.setze_stimmen(7.0);
            s.setze_spreizung(1.0);
            s.setze_ausklang(3.0);
            s.setze_note(MAX_NOTE);
            for (i, x) in gehalten(&mut s, 48_000).iter().enumerate() {
                assert!(x.is_finite(), "Frame {i} ist {x}");
                assert!(x.abs() <= 1.0, "Frame {i} uebersteuert: {x}");
            }
        }
    }

    /// Der Ausklang-Regler tötet keinen gehaltenen Ton.
    ///
    /// Der Test misst die Spitze vor und nach dem Reglerbefehl und verlangt, dass sie
    /// bleibt.
    #[test]
    fn der_ausklang_regler_toetet_keinen_gehaltenen_ton() {
        let mut s = Stapel::lead(FS);
        s.anschlag_mit_staerke(super::super::klang::HALTEN, 1.0);
        // Eine halbe Sekunde: der Anstieg (5 ms) ist lange durch, die
        // Hüllkurve steht auf Sustain.
        for _ in 0..24_000 {
            s.naechstes();
        }
        let vorher = spitze(&(0..480).map(|_| s.naechstes()).collect::<Vec<_>>());
        assert!(
            vorher > 0.02,
            "Vorbedingung: der Ton klingt gar nicht ({vorher})"
        );

        s.setze_ausklang(3.0);

        let nachher = spitze(&(0..480).map(|_| s.naechstes()).collect::<Vec<_>>());
        assert!(
            !s.ruht(),
            "der Regler hat die Huellkurve in die Ruhe geworfen"
        );
        assert!(
            nachher > vorher * 0.5,
            "der Ausklang-Regler hat den gehaltenen Ton getoetet ({vorher} -> {nachher})"
        );
    }

    /// Sieben Kanten sind zusammen nicht schlimmer als eine.
    ///
    /// Ein roher Sägezahn *hat* eine Kante — PolyBLEP nimmt ihr das Aliasing, nicht die
    /// Steilheit. Gegen ein gefiltertes Signal gemessen, muss ein ungefiltertes
    /// verlieren, und die Zahl sagt dann nichts über die Glättung.
    #[test]
    fn sieben_kanten_sind_nicht_schlimmer_als_eine() {
        // Die ersten 10 ms auslassen: Dort steigt die Hüllkurve, und ihr
        // Anstieg ist ein Sprung, der nichts mit den Kanten zu tun hat.
        let groesster_sprung = |spreizung: f32| {
            let mut s = Stapel::lead(FS);
            // Der Referenzton C4.
            s.setze_note(60);
            s.setze_stimmen(7.0);
            s.setze_spreizung(spreizung);
            let w = gehalten(&mut s, 24_000);
            w[480..]
                .windows(2)
                .map(|p| (p[1] - p[0]).abs())
                .fold(0.0f32, f32::max)
        };

        // Bei Spreizung 0 trägt nur die Mitte (Gewicht 1, alle anderen 0), der Ausgleich
        // ist 1 — es läuft genau ein Sägezahn. Das ist der Bezugswert, und er kommt
        // aus demselben Code wie der Fall daneben.
        let eine = groesster_sprung(0.0);
        let sieben = groesster_sprung(1.0);
        assert!(eine > 0.0, "Vorbedingung: eine Stimme erzeugt keine Kante");
        assert!(
            sieben <= eine * 1.1,
            "sieben Kanten ({sieben}) sind schlimmer als eine ({eine})              - sie fallen zusammen, statt zu fächern"
        );
    }

    /// Zwanzig Anschläge hintereinander übersteuern nicht.
    #[test]
    fn sieben_stimmen_uebersteuern_nicht() {
        let mut s = Stapel::lead(FS);
        s.setze_stimmen(7.0);
        s.setze_spreizung(1.0);
        for i in 0..20 {
            s.anschlag_mit_staerke(0, 1.0);
            let w = (0..2_400).map(|_| s.naechstes()).collect::<Vec<_>>();
            assert!(
                spitze(&w) < 1.0,
                "Anschlag {i} uebersteuert: {}",
                spitze(&w)
            );
        }
    }

    /// Eine Note über der halben Abtastrate kann es nicht geben — aber der
    /// Phasenzuwachs wird trotzdem geklemmt, damit `poly_blep` nie mit
    /// einem `dt > 0,5` gerufen wird.
    #[test]
    fn der_phasenzuwachs_bleibt_unter_der_haelfte() {
        let mut s = Stapel::pad(8_000.0);
        s.setze_note(MAX_NOTE);
        s.setze_spreizung(1.0);
        for i in 0..s.stimmenzahl() {
            assert!(s.dt[i] <= 0.5, "Stimme {i}: dt = {}", s.dt[i]);
        }
    }
}
