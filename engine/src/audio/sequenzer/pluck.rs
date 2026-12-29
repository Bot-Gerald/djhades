//! Pluck — die gezupfte Saite nach Karplus-Strong.
//!
//! Echtzeit-Zone.
//!
//! Die anderen einfachen Klänge tragen ihren Zustand in ein paar Dutzend Byte;
//! diese Saite braucht eine Verzögerungsleitung von einer ganzen Periode. Deshalb
//! bekommt sie ihre Leitung von aussen gereicht — [`Sequenzer`] belegt sie einmal
//! beim Aufbau und nie wieder, und der Callback rechnet nur noch Indizes.

use super::instrumente::{MAX_NOTE, MIN_NOTE, STIMM_GAIN, frequenz};
use super::stimmen::Rauschen;

/// Wie lang eine Leitung höchstens ist, in Samples.
///
/// Die Zahl folgt aus der tiefsten Note und der höchsten Abtastrate,
/// sie ist nicht gegriffen: MIDI 0 sind 8,176 Hz (`MIN_NOTE`), und eine
/// Periode davon misst bei 48 kHz 5871, bei 96 kHz 11743 Samples. 16384 deckt
/// beides mit Reserve und ist eine Zweierpotenz.
pub(super) const PLUCK_LEITUNG: usize = 16384;

/// Eine Leitung, wie der Sequenzer sie je Spur führt.
pub(super) type Leitung = [f32; PLUCK_LEITUNG];

/// Unter dieser Schranke gilt die Saite als still.
///
/// −100 dB.
const RUHE_SCHWELLE: f32 = 1e-5;

/// Vorgabe.
///
/// Nach Gehör gewählt, nicht nach Quelle. Karplus & Strong geben keine Zeit an
/// — bei ihnen fällt die Saite so, wie es der Mittelwertfilter und die Länge
/// ergeben.
const VORGABE_DAEMPFUNG_S: f32 = 1.5;

/// Wie hell der Anschlag ist, 0…1. Vorgabe.
const VORGABE_HAERTE: f32 = 0.5;

/// Die Grenzen des Dämpfungsreglers.
const DAEMPFUNG_MIN_S: f32 = 0.1;
const DAEMPFUNG_MAX_S: f32 = 4.0;

/// Der kleinste Koeffizient des Anregungsfilters.
///
/// Bei 0 stünde der Einpol still und die Anregung wäre stumm; 0,02 ist der
/// dumpfeste Anschlag, der noch einer ist.
const HAERTE_MIN_KOEFFIZIENT: f32 = 0.02;

/// Ein Schritt durch den stimmenden Allpass.
///
/// `H(z) = (η + z⁻¹)/(1 + η z⁻¹)` in der kanonischen Form mit einer
/// Multiplikation und einem Zustand:
/// `y[n] = η·x[n] + ap[n−1]`, `ap[n] = x[n] − η·y[n]`.
/// Ausgeschrieben ist das `y[n] = η·x[n] + x[n−1] − η·y[n−1]`, die
/// Lehrbuchform.
#[inline]
fn allpass_schritt(eta: f32, x: f32, ap: &mut f32) -> f32 {
    let y = eta * x + *ap;
    *ap = x - eta * y;
    y
}

/// Die gezupfte Saite.
///
/// Der Zustand hier ist klein und `Copy`. Sonst wäre `[Klangzustand;
/// MAX_STIMMEN]` schlagartig 1 MiB gross (sechzehn Leitungen), und jede Zuweisung
/// eines Klangs (`verklingend[i] = klaenge[i]`) kopierte 64 KiB.
#[derive(Debug, Clone, Copy)]
pub struct Pluck {
    abtastrate: f32,
    note: u8,
    /// Der ganzzahlige Teil der Verzögerung, in Samples.
    laenge: usize,
    /// Wohin als Nächstes geschrieben wird — und woher gelesen. Beides am
    /// selben Platz: Das ist genau eine Verzögerung um [`Self::laenge`].
    zeiger: usize,
    /// Bis wohin die Leitung diesem Ton gehört. Dahinter liegt, was ein anderer Klang darin gelassen hat, auch Zustandswerte
    /// der Geräte: Wächst die Saite beim Gleiten, liest [`Self::naechstes`] dort Stille statt des fremden Rests.
    beschrieben: usize,
    /// Der Allpass-Koeffizient für den Bruchteil.
    eta: f32,
    /// Der eine Zustand des Allpass.
    ap: f32,
    /// Das vorige Sample für den Mittelwertfilter.
    tief: f32,
    /// Immer < 1.
    schleife: f32,
    daempfung_s: f32,
    /// Wie hell der nächste Anschlag ist, 0…1.
    haerte: f32,
    /// Eine obere Schranke des Effektivwerts in der Leitung.
    ///
    /// Sie ist keine Schätzung: Der Mittelwertfilter nimmt Energie weg, der
    /// Allpass lässt sie stehen, und je Umlauf kommt [`Self::schleife`]
    /// dazu. Nach k Umläufen ist `staerke · schleife^k` also eine echte
    /// Schranke für den Effektivwert — darauf steht [`Self::ruht`], und
    /// darum braucht diese Saite keinen Hüllkurvenverfolger.
    schranke: f32,
    rausch: Rauschen,
}

impl Pluck {
    pub fn neu(abtastrate: f32) -> Self {
        let note = 48; // C3, rund 131 Hz — die Lage, in der eine Saite lebt.
        let mut p = Self {
            abtastrate: abtastrate.max(1.0),
            note,
            laenge: 2,
            zeiger: 0,
            beschrieben: 0,
            eta: 0.0,
            ap: 0.0,
            tief: 0.0,
            schleife: 0.0,
            daempfung_s: VORGABE_DAEMPFUNG_S,
            haerte: VORGABE_HAERTE,
            // Still, bis jemand zupft.
            schranke: 0.0,
            // Eine feste Saat: Zwei Läufe derselben Folge klingen gleich,
            // und ein Test kann etwas behaupten. Dieselbe Wahl wie bei
            // Snare und HiHat.
            rausch: Rauschen::neu(0x5EED_2183),
        };
        p.setze_note(note);
        p
    }

    /// Stimmt die Saite.
    ///
    /// Die ganze Rechnung steht hier und nicht in der Schleife. Ein `powf` je Note
    /// ist billig; einer je Sample wäre die teuerste Zeile des Sequenzers.
    pub fn setze_note(&mut self, note: u8) {
        self.note = note.clamp(MIN_NOTE, MAX_NOTE);
        let gesamt = self.abtastrate / frequenz(self.note).max(1.0);
        let ohne_tiefpass = gesamt - 0.5;
        // `as` von Fliesskomma auf Ganzzahl sättigt in Rust und paniked
        // nicht — auch nicht bei NaN (dann 0).
        let roh = (ohne_tiefpass - 0.2).floor() as isize;
        let hoechst = (PLUCK_LEITUNG - 1) as isize;
        self.laenge = roh.clamp(2, hoechst) as usize;
        // Nach der Klemmung kann Δ ausserhalb liegen — nur dann, wenn die Leitung für
        // diese Note zu kurz ist.
        let delta = (ohne_tiefpass - self.laenge as f32).clamp(0.2, 1.2);
        self.eta = (1.0 - delta) / (1.0 + delta);
        self.aktualisiere_schleife();
    }

    /// Der Allpass liefert auch zwischen ganzzahligen Leitungslaengen eine stetige
    /// Verzoegerung. Es wird weder alloziert noch `powf` gerufen.
    #[inline]
    pub fn skaliere_tonhoehe(&mut self, faktor: f32) {
        if !faktor.is_finite() || faktor <= 0.0 {
            return;
        }
        let delta_alt = ((1.0 - self.eta) / (1.0 + self.eta).max(1e-6)).clamp(0.2, 1.2);
        let gesamt = (self.laenge as f32 + 0.5 + delta_alt) / faktor;
        let ohne_tiefpass = gesamt - 0.5;
        let roh = (ohne_tiefpass - 0.2).floor() as isize;
        let hoechst = (PLUCK_LEITUNG - 1) as isize;
        self.laenge = roh.clamp(2, hoechst) as usize;
        let delta = (ohne_tiefpass - self.laenge as f32).clamp(0.2, 1.2);
        self.eta = (1.0 - delta) / (1.0 + delta);
        if self.zeiger >= self.laenge {
            self.zeiger %= self.laenge;
        }
    }

    pub fn note(&self) -> u8 {
        self.note
    }

    /// Der Regler tötet keinen klingenden Ton. Er ändert nur die Verstärkung je
    /// Umlauf; was in der Leitung steht, bleibt stehen. Das ist dieselbe Regel, die
    /// `Huelle::setze_t60` und `Adsr::setze_ausklangzeit` durchsetzen.
    pub fn setze_daempfung(&mut self, t60_s: f32) {
        self.daempfung_s = t60_s.clamp(DAEMPFUNG_MIN_S, DAEMPFUNG_MAX_S);
        self.aktualisiere_schleife();
    }

    /// Wie hell der nächste Anschlag ist, 0…1.
    ///
    /// Auf einen laufenden Ton wirkt er nicht, und das ist keine Lücke: Die
    /// Anschlagshärte ist die Bandbreite der Anregung, und die liegt schon
    /// in der Leitung. Eine Saite lässt sich nicht nachträglich anders
    /// anzupfen.
    pub fn setze_haerte(&mut self, wert: f32) {
        self.haerte = wert.clamp(0.0, 1.0);
    }

    /// Ein Umlauf dauert `laenge + 0,5 + Δ` Samples, also rund `fs/f₀`.
    ///
    /// Immer echt kleiner als eins, weil der Exponent immer negativ
    /// ist — daran hängt, dass die Saite überhaupt zur Ruhe kommt.
    fn aktualisiere_schleife(&mut self) {
        let umlauf_s = (self.laenge as f32 + 1.0) / self.abtastrate;
        self.schleife = 10f32.powf(-3.0 * umlauf_s / self.daempfung_s.max(1e-3));
    }

    /// Zupft.
    ///
    /// Füllt die Leitung mit gefiltertem Rauschen — das ist die Anregung
    /// bei Karplus & Strong, und die Härte ist ihre Bandbreite: ein Einpol
    /// mit dem Koeffizienten `a`, bei `a = 1` weisses Rauschen, bei kleinem
    /// `a` ein dumpfer Anschlag.
    ///
    /// Ausgeglichen wird über die Wurzel, nicht über einen zweiten Durchgang.
    pub fn anschlag_mit_staerke(&mut self, staerke: f32, leitung: &mut Leitung) {
        let staerke = staerke.clamp(0.0, 1.0);
        let a = HAERTE_MIN_KOEFFIZIENT + (1.0 - HAERTE_MIN_KOEFFIZIENT) * self.haerte;
        let ausgleich = ((2.0 - a) / a).sqrt();
        let skala = staerke * ausgleich;
        let mut z = 0.0f32;
        for platz in leitung.iter_mut().take(self.laenge) {
            z += a * (self.rausch.naechstes() - z);
            *platz = (z * skala).clamp(-staerke, staerke);
        }
        self.zeiger = 0;
        self.beschrieben = self.laenge;
        self.ap = 0.0;
        self.tief = 0.0;
        self.schranke = staerke;
    }

    /// Das nächste Sample.
    ///
    /// Elf Rechenschritte und ein Speicherzugriff. Keine transzendente Funktion.
    #[inline]
    pub fn naechstes(&mut self, leitung: &mut Leitung) -> f32 {
        if self.schranke < RUHE_SCHWELLE {
            return 0.0;
        }
        let s = if self.zeiger < self.beschrieben {
            leitung[self.zeiger]
        } else {
            0.0
        };
        // Der Mittelwertfilter aus Karplus & Strong: Betrag ≤ 1, Gleichlage
        // 1, Verzögerung genau 0,5 Samples. Er ist der Grund, warum eine
        // Saite oben schneller stirbt als unten.
        let mittel = 0.5 * (s + self.tief);
        self.tief = s;
        // Der Allpass, der den Bruchteil der Verzögerung trägt.
        let y = allpass_schritt(self.eta, mittel, &mut self.ap);
        let mut neu = y * self.schleife;
        // Der Ruhepunkt liegt bei 1e-5; einzelne Werte in der Leitung
        // können trotzdem beliebig klein werden (jeder Nulldurchgang geht
        // durch die Null). Ein Vergleich je Sample, dieselbe Vorsorge wie
        // in `Huelle::naechstes`.
        if neu.is_subnormal() {
            neu = 0.0;
        }
        leitung[self.zeiger] = neu;
        self.zeiger += 1;
        // Der Zeiger läuft um eins: Was dazukommt, ist lückenlos beschrieben.
        self.beschrieben = self.beschrieben.max(self.zeiger);
        if self.zeiger >= self.laenge {
            self.zeiger = 0;
            // Ein Umlauf ist um: die Schranke fällt mit.
            self.schranke *= self.schleife;
        }
        neu * STIMM_GAIN
    }

    /// Ob nichts mehr klingt.
    #[inline]
    pub fn ruht(&self) -> bool {
        self.schranke < RUHE_SCHWELLE
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f32 = 48_000.0;

    fn leere_leitung() -> Box<Leitung> {
        vec![0.0f32; PLUCK_LEITUNG]
            .into_boxed_slice()
            .try_into()
            .unwrap_or_else(|_| unreachable!("genau PLUCK_LEITUNG Werte"))
    }

    fn spitze(w: &[f32]) -> f32 {
        w.iter().fold(0.0f32, |m, &x| m.max(x.abs()))
    }

    /// Rendert `n` Samples nach einem Anschlag.
    fn nach_anschlag(note: u8, n: usize) -> Vec<f32> {
        let mut p = Pluck::neu(FS);
        let mut l = leere_leitung();
        p.setze_note(note);
        p.anschlag_mit_staerke(1.0, &mut l);
        (0..n).map(|_| p.naechstes(&mut l)).collect()
    }

    /// Der Koeffizient stimmt mit Smiths Gültigkeitsbereich überein.
    ///
    /// Die CCRMA-Seite nennt η ∈ [−1/11, 2/3] für Verzögerungen in [0,2; 1,2]. Setzt
    /// man die Ränder in `η = (1−Δ)/(1+Δ)` ein, müssen genau diese zwei Zahlen
    /// herauskommen.
    #[test]
    fn eta_liegt_in_smiths_bereich() {
        let eta = |d: f32| (1.0 - d) / (1.0 + d);
        assert!(
            (eta(0.2) - 2.0 / 3.0).abs() < 1e-6,
            "Delta 0,2 muss 2/3 geben, gab {}",
            eta(0.2)
        );
        assert!(
            (eta(1.2) + 1.0 / 11.0).abs() < 1e-6,
            "Delta 1,2 muss -1/11 geben, gab {}",
            eta(1.2)
        );
    }

    /// Jede Note landet im Fenster, für das der Koeffizient gilt.
    ///
    /// Der Zuschnitt in `setze_note` ist die einzige Stelle, die das
    /// zusichert — und ohne ihn läge Δ bei [0; 1) und η bei bis zu 1,0, dem
    /// Pol auf dem Einheitskreis.
    #[test]
    fn jede_note_bleibt_im_gueltigen_fenster() {
        for rate in [44_100.0f32, 48_000.0, 88_200.0, 96_000.0] {
            let mut p = Pluck::neu(rate);
            for note in MIN_NOTE..=MAX_NOTE {
                p.setze_note(note);
                let gesamt = rate / frequenz(note);
                let delta = gesamt - 0.5 - p.laenge as f32;
                assert!(
                    (0.2..1.2).contains(&delta),
                    "Note {note} bei {rate} Hz: Delta {delta} ausserhalb [0,2; 1,2)"
                );
                assert!(
                    p.eta > -1.0 / 11.0 - 1e-6 && p.eta <= 2.0 / 3.0 + 1e-6,
                    "Note {note} bei {rate} Hz: eta {} ausserhalb",
                    p.eta
                );
            }
        }
    }

    /// Die tiefste Note passt in die Leitung — bei jeder Rate, die
    /// dieses Projekt am Gerät sieht.
    ///
    /// Bei 96 kHz braucht MIDI 24 aber 2936, und eine geklemmte Leitung klingt nicht
    /// dumpf, sondern in der falschen Tonhöhe.
    #[test]
    fn die_tiefste_note_passt_in_die_leitung() {
        for rate in [44_100.0f32, 48_000.0, 88_200.0, 96_000.0] {
            let noetig = rate / frequenz(MIN_NOTE);
            assert!(
                noetig < (PLUCK_LEITUNG - 1) as f32,
                "bei {rate} Hz braucht MIDI {MIN_NOTE} {noetig} Werte, die Leitung hat {PLUCK_LEITUNG}"
            );
        }
    }

    /// Der Allpass verzögert um genau Δ.
    ///
    /// Das ist die Aussage, an der die ganze Stimmung hängt, und sie wird
    /// hier direkt gemessen statt am fertigen Klang: Der Schwerpunkt der
    /// Impulsantwort `Σ n·h[n] / Σ h[n]` ist die Gruppenlaufzeit bei
    /// Gleichlage, und für einen Allpass erster Ordnung ist sie
    /// `(1−η)/(1+η)` — also wieder Δ, wenn `η = (1−Δ)/(1+Δ)` stimmt.
    ///
    /// Mit dem Kehrwert wären es bei Δ = 0,2 5,0 statt 0,2 Samples — hier fällt der
    /// Test um den Faktor 25, während `pluck_trifft_die_note` ihn nicht sieht: Der
    /// Fehler `|Δ − 1/Δ|` ist nur bei kleinem Δ gross, und welches Δ eine Note bekommt,
    /// ist Zufall der Abtastrate.
    #[test]
    fn der_allpass_verzoegert_um_delta() {
        for delta in [0.2f32, 0.4, 0.7, 1.0, 1.2] {
            let eta = (1.0 - delta) / (1.0 + delta);
            let mut ap = 0.0f32;
            let mut summe = 0.0f64;
            let mut moment = 0.0f64;
            // Ein Einheitsimpuls, danach Stille. 4000 Schritte reichen: Die
            // Antwort faellt mit |eta| <= 2/3 und ist danach unter 1e-700.
            for n in 0..4_000 {
                let x = if n == 0 { 1.0 } else { 0.0 };
                let h = f64::from(allpass_schritt(eta, x, &mut ap));
                summe += h;
                moment += f64::from(n) * h;
            }
            assert!(
                (summe - 1.0).abs() < 1e-6,
                "Delta {delta}: die Gleichlage ist {summe}, nicht 1"
            );
            let gemessen = moment / summe;
            assert!(
                (gemessen - f64::from(delta)).abs() < 1e-3,
                "Delta {delta}: der Allpass verzoegert um {gemessen:.4} Samples"
            );
        }
    }

    /// Die Saite trifft ihre Tonhöhe — und zwar auf den Bruchteil
    /// genau.
    ///
    /// Nicht über Nulldurchgänge, und das ist der Kern dieses Tests. Ein Zähler
    /// von Nulldurchgängen misst die höchste kräftige Frequenz, nicht die tiefste.
    #[test]
    fn pluck_trifft_die_note() {
        for note in [36u8, 48, 55, 60] {
            let soll = FS / frequenz(note);
            // 100 ms Vorlauf: Das Anschlagrauschen ist durch, die Saite
            // schwingt.
            let w = nach_anschlag(note, 24_000);
            let mess = &w[4_800..];
            let von = (soll * 0.7) as usize;
            let bis = (soll * 1.4) as usize;
            let mut beste = von;
            let mut bestwert = f64::MIN;
            for lag in von..=bis {
                let mut summe = 0.0f64;
                for i in 0..(mess.len() - lag) {
                    summe += f64::from(mess[i]) * f64::from(mess[i + lag]);
                }
                let mittel = summe / (mess.len() - lag) as f64;
                if mittel > bestwert {
                    bestwert = mittel;
                    beste = lag;
                }
            }
            assert!(
                bestwert > 0.0,
                "Note {note}: keine Periodizitaet gefunden ({bestwert})"
            );
            let abweichung = (beste as f32 - soll).abs() / soll;
            assert!(
                abweichung < 0.015,
                "Note {note}: Periode {beste} Samples, erwartet {soll:.1} ({:.1} %)",
                abweichung * 100.0
            );
        }
    }

    /// Sie klingt, und sie kommt zur Ruhe.
    #[test]
    fn pluck_klingt_und_verstummt() {
        let mut p = Pluck::neu(FS);
        let mut l = leere_leitung();
        assert!(p.ruht(), "vor dem Anschlag muss Ruhe sein");
        for _ in 0..1_000 {
            assert_eq!(p.naechstes(&mut l), 0.0);
        }

        p.setze_daempfung(0.3);
        p.anschlag_mit_staerke(1.0, &mut l);
        let ton: Vec<f32> = (0..4_800).map(|_| p.naechstes(&mut l)).collect();
        assert!(spitze(&ton) > 0.02, "zu leise: {}", spitze(&ton));

        for _ in 0..(FS * 3.0) as usize {
            p.naechstes(&mut l);
        }
        assert!(p.ruht(), "die Saite steht zu lange");
    }

    /// Die Dämpfung wirkt — und tötet keinen klingenden Ton.
    ///
    /// Zwei Aussagen in einem Test, beide nötig: Die erste allein bestünde
    /// auch, wenn der Regler nichts täte; die zweite allein auch, wenn er
    /// die Leitung leerte.
    #[test]
    fn die_daempfung_wirkt_und_toetet_keinen_ton() {
        let laufen = |t60: f32| -> f32 {
            let mut p = Pluck::neu(FS);
            let mut l = leere_leitung();
            p.setze_daempfung(t60);
            p.anschlag_mit_staerke(1.0, &mut l);
            // Nach einer Sekunde messen.
            for _ in 0..48_000 {
                p.naechstes(&mut l);
            }
            let w: Vec<f32> = (0..4_800).map(|_| p.naechstes(&mut l)).collect();
            spitze(&w)
        };
        let kurz = laufen(0.3);
        let lang = laufen(3.0);
        assert!(
            lang > kurz * 10.0,
            "die Daempfung wirkt nicht: kurz {kurz}, lang {lang}"
        );

        // Und jetzt am laufenden Ton drehen.
        let mut p = Pluck::neu(FS);
        let mut l = leere_leitung();
        p.setze_daempfung(2.0);
        p.anschlag_mit_staerke(1.0, &mut l);
        for _ in 0..4_800 {
            p.naechstes(&mut l);
        }
        let vorher = spitze(&(0..1_920).map(|_| p.naechstes(&mut l)).collect::<Vec<_>>());
        assert!(vorher > 0.01, "Vorbedingung: die Saite klingt nicht");
        p.setze_daempfung(3.0);
        let nachher = spitze(&(0..1_920).map(|_| p.naechstes(&mut l)).collect::<Vec<_>>());
        assert!(!p.ruht(), "der Regler hat die Saite in die Ruhe geworfen");
        assert!(
            nachher > vorher * 0.7,
            "der Daempfungsregler hat den klingenden Ton getoetet ({vorher} -> {nachher})"
        );
    }

    /// Ein harter Anschlag ist heller als ein weicher — und nicht
    /// lauter.
    ///
    /// Die zweite Hälfte ist der Grund für den Ausgleich über die Wurzel:
    /// Ohne ihn wäre „weich" schlicht „leise", und der Regler hätte zwei
    /// Bedeutungen.
    #[test]
    fn die_haerte_aendert_die_farbe_und_nicht_die_lautstaerke() {
        let lauf = |haerte: f32| -> (f64, f32) {
            let mut p = Pluck::neu(FS);
            let mut l = leere_leitung();
            p.setze_note(48);
            p.setze_haerte(haerte);
            p.anschlag_mit_staerke(1.0, &mut l);
            let w: Vec<f32> = (0..2_400).map(|_| p.naechstes(&mut l)).collect();
            // Der spektrale Schwerpunkt, wie in `fm.rs`.
            let mut summe = 0.0;
            let mut gewicht = 0.0;
            let mut hz = 100.0f32;
            while hz < 12_000.0 {
                let e = energie_bei(&w, hz, FS).sqrt();
                summe += e * f64::from(hz);
                gewicht += e;
                hz *= 1.1;
            }
            let mitte = if gewicht > 0.0 { summe / gewicht } else { 0.0 };
            (mitte, spitze(&w))
        };
        let (weich, laut_weich) = lauf(0.0);
        let (hart, laut_hart) = lauf(1.0);
        assert!(
            hart > weich * 1.3,
            "hart ({hart:.0} Hz) ist nicht heller als weich ({weich:.0} Hz)"
        );
        assert!(
            laut_hart < laut_weich * 3.0 && laut_weich < laut_hart * 3.0,
            "die Haerte aendert die Lautstaerke zu stark: weich {laut_weich}, hart {laut_hart}"
        );
    }

    /// Die Energie bei einer Frequenz, nach Goertzel — dieselbe Messung wie
    /// in `fm.rs` und `instrumente.rs`.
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

    /// Nichts übersteuert, auch nicht bei voller Anschlagstärke und
    /// stehender Saite.
    #[test]
    fn nichts_uebersteuert() {
        for note in [24u8, 36, 48, 60] {
            let w = nach_anschlag(note, 48_000);
            let s = spitze(&w);
            assert!(s <= 1.0, "Note {note} uebersteuert mit {s}");
        }
    }

    /// Die Schranke hält, was sie verspricht — und das ist die Energie,
    /// nicht die Spitze.
    ///
    /// Was beweisbar gilt und worauf `ruht` steht: Der Mittelwertfilter nimmt
    /// Energie weg, der Allpass lässt sie stehen, und je Umlauf kommt `schleife` dazu.
    /// Der Effektivwert über einen ganzen Umlauf kann also nicht über der Schranke
    /// liegen.
    #[test]
    fn die_schranke_haelt() {
        let mut p = Pluck::neu(FS);
        let mut l = leere_leitung();
        p.setze_daempfung(2.0);
        p.anschlag_mit_staerke(1.0, &mut l);
        let laenge = p.laenge;
        let mut umlaeufe = 0;
        while !p.ruht() && umlaeufe < 200 {
            let schranke = p.schranke;
            let mut energie = 0.0f64;
            for _ in 0..laenge {
                let y = f64::from(p.naechstes(&mut l));
                energie += y * y;
            }
            let effektiv = (energie / laenge as f64).sqrt() as f32;
            assert!(
                effektiv <= schranke * STIMM_GAIN + 1e-9,
                "Umlauf {umlaeufe}: Effektivwert {effektiv} ueber der Schranke {schranke}"
            );
            umlaeufe += 1;
        }
        assert!(
            umlaeufe > 20,
            "Vorbedingung: die Saite stand nur {umlaeufe} Umlaeufe"
        );
    }

    /// Eine Saite, die nach unten gleitet, spielt nie den Rest eines anderen Klangs. Die Leitung gehört dem
    /// Stimmenplatz, und die Geräte legen darin Zustandswerte ab (Notennummern, Phasen als Bitmuster).
    #[test]
    fn gleiten_nach_unten_liest_nie_den_fremden_rest() {
        let gleite = |rest: f32| {
            let mut p = Pluck::neu(FS);
            let mut l = leere_leitung();
            l.fill(rest);
            p.setze_note(72);
            p.anschlag_mit_staerke(1.0, &mut l);
            // Eine Oktave in 60 ms, danach steht der Ton.
            let frames = 2880;
            let faktor = 0.5f32.powf(1.0 / frames as f32);
            let w: Vec<f32> = (0..12_000)
                .map(|n| {
                    if n < frames {
                        p.skaliere_tonhoehe(faktor);
                    }
                    p.naechstes(&mut l)
                })
                .collect();
            (w, p.laenge)
        };
        let (leer, laenge) = gleite(0.0);
        let start = {
            let mut p = Pluck::neu(FS);
            p.setze_note(72);
            p.laenge
        };
        assert!(
            laenge > start + 80,
            "Vorbedingung: die Saite wurde länger ({start} auf {laenge})"
        );
        assert!(spitze(&leer) <= 1.0, "Spitze {}", spitze(&leer));
        for rest in [1e6f32, 48_000.0, f32::NAN, f32::INFINITY] {
            let (w, _) = gleite(rest);
            assert!(
                w.iter().zip(&leer).all(|(a, b)| a.to_bits() == b.to_bits()),
                "Rest {rest} klingt mit"
            );
        }
    }
}
