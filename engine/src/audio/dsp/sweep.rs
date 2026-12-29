//! Der DJ-Filter: ein Regler, Mitte neutral, nach links tief, nach rechts hoch.
//!
//! Echtzeit-Zone.
//!
//! Der klassische Handgriff beim Auflegen — den Bass wegdrehen, den Track dünn
//! werden lassen, im Drop zurückholen. Technisch ein einziger SVF je Kanal, dessen
//! Eckfrequenz logarithmisch über den Reglerweg läuft: Tonhöhe wird
//! logarithmisch wahrgenommen, deshalb fühlt sich nur eine logarithmische Kennlinie
//! gleichmässig an.

use super::gain::Glaetter;
use super::svf::{Svf, SvfKoeffizienten};

/// Tiefstes Ende des Sweeps.
pub const F_MIN_HZ: f32 = 20.0;

/// Höchstes Ende.
pub const F_MAX_HZ: f32 = 20_000.0;

/// Totzone um die Mittelstellung.
///
/// Ohne sie träfe man die neutrale Mitte nie genau — jeder Regler wackelt um
/// ein paar Promille, und der Track wäre dauernd minimal gefiltert.
pub const TOTZONE: f32 = 0.02;

/// Neutrale Güte. Darüber entsteht eine Überhöhung an der Eckfrequenz.
pub const Q_NEUTRAL: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// Kleinste zulässige Güte.
///
/// Bewusst unter `Q_NEUTRAL` und nicht gleich: Wer den neutralen Wert gerundet
/// als `0,7071` schickt, liegt eine Millionstel darunter und würde sonst abgewiesen
/// — samt dem eigenen Regler der Oberfläche, dessen Minimum bei 0,707 steht. Eine
/// Grenze, die den Normalfall ausschliesst, ist falsch gesetzt.
pub const Q_MIN: f32 = 0.5;

// Die Reihenfolge der Grenzen wird beim Übersetzen geprüft, nicht zur Laufzeit:
// Wer eine der drei Konstanten verstellt, bekommt sofort einen Fehler.
const _: () = assert!(Q_MIN < Q_NEUTRAL);
const _: () = assert!(Q_NEUTRAL < Q_MAX);

/// Höchste einstellbare Güte.
pub const Q_MAX: f32 = 4.0;

/// Ab hier wird der Pegel ausgeglichen.
const Q_AUSGLEICH_AB: f32 = 2.0;

/// Zeitkonstante der Ein- und Ausblendung beim Wechsel der Filterart.
///
/// Ein Hochpass, der die Zustände eines Tiefpasses erbt, gibt einige Millisekunden
/// Unsinn aus. Statt das zu kaschieren, wird der Zustand geleert und der Filter
/// über 10 ms eingeblendet.
const TAU_BLENDE_MS: f32 = 10.0;

/// Zeitkonstante der Frequenzgleitung.
///
/// Kurz genug, dass der Regler unmittelbar wirkt, lang genug, dass ein
/// ruckartiger Zug nicht als Sprung durchschlägt.
const TAU_FC_MS: f32 = 15.0;

/// Wie viele Frames die Halte-Blende eines Klassenwechsels dauert: so lange gleitet der Ausgang vom letzten Wert
/// vor dem Wechsel in das, was der neue Filter liefert. Dieselbe Zahl wie am Deck — 2,7 ms bei 48 kHz.
const HALT_FRAMES: u16 = 128;

/// `tan()` je Sample wäre Verschwendung, je Block zu grob — ein Sweep würde hörbar
/// stufig. 32 Samples sind bei 48 kHz 1500 Aktualisierungen je Sekunde und damit
/// weit jenseits des Hörbaren.
const SUBBLOCK: usize = 32;

/// Welche Betriebsart der Filter gerade hat.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Modus {
    /// Regler in der Mitte: das Signal geht unverändert durch.
    Aus,
    /// Nach links: Tiefpass, der von oben herunterfährt.
    Tiefpass,
    /// Nach rechts: Hochpass, der von unten heraufkommt.
    Hochpass,
    /// Nur die Mitte bleibt stehen. Kennt der Sweep nicht — es gibt keine Seite, auf
    /// der ein Bandpass „nichts tut".
    Bandpass,
}

/// Welchen Filter der eine Regler bedient.
///
/// Wer nichts umstellt, merkt vom Ausbau nichts.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Filterart {
    /// Der klassische DJ-Griff: links Tiefpass, rechts Hochpass, Mitte neutral.
    #[default]
    Sweep,
    /// Reiner Tiefpass über den ganzen Reglerweg.
    Tief,
    /// Reiner Hochpass über den ganzen Reglerweg.
    Hoch,
    /// Bandpass über den ganzen Reglerweg, Mitte bei 632 Hz.
    Band,
}

/// Übersetzt eine Reglerstellung in Betriebsart und Eckfrequenz.
///
/// `u` läuft von −1 (Tiefpass ganz zu) über 0 (neutral) bis +1 (Hochpass ganz zu).
///
/// Der Trick an der Kennlinie: An beiden Enden der Totzone steht die Eckfrequenz am
/// neutralen Anschlag — ein Tiefpass bei 20 kHz und ein Hochpass bei 20 Hz tun
/// beide nichts.
pub fn abbildung(u: f32) -> (Modus, f32) {
    let u = if u.is_finite() {
        u.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    if u.abs() < TOTZONE {
        return (Modus::Aus, F_MAX_HZ);
    }
    let t = (u.abs() - TOTZONE) / (1.0 - TOTZONE);
    if u < 0.0 {
        (Modus::Tiefpass, F_MAX_HZ * (F_MIN_HZ / F_MAX_HZ).powf(t))
    } else {
        (Modus::Hochpass, F_MIN_HZ * (F_MAX_HZ / F_MIN_HZ).powf(t))
    }
}

/// Dieselbe Frage für eine gewählte Filterart.
///
/// Für [`Filterart::Sweep`] ist das wörtlich [`abbildung`]. Die anderen drei
/// legen den ganzen Reglerweg auf die Eckfrequenz: `−1` ist [`F_MIN_HZ`], `+1` ist
/// [`F_MAX_HZ`], die Mitte die geometrische Mitte bei 632 Hz.
pub fn abbildung_fuer(art: Filterart, u: f32) -> (Modus, f32) {
    if art == Filterart::Sweep {
        return abbildung(u);
    }
    let u = if u.is_finite() {
        u.clamp(-1.0, 1.0)
    } else {
        0.0
    };
    let t = (u + 1.0) * 0.5;
    let fc = F_MIN_HZ * (F_MAX_HZ / F_MIN_HZ).powf(t);
    let modus = match art {
        Filterart::Tief => Modus::Tiefpass,
        Filterart::Hoch => Modus::Hochpass,
        // `Sweep` ist oben schon heraus.
        Filterart::Band | Filterart::Sweep => Modus::Bandpass,
    };
    (modus, fc)
}

/// Der Ausgleichsfaktor für eine Güte.
///
/// Bei Q = 4 überhöht der Filter an der Eckfrequenz um 12,04 dB (`20·log10(Q)`).
/// Ohne Ausgleich clippt der Master, sobald jemand die Resonanz aufdreht.
#[inline]
pub fn ausgleich(q: f32) -> f32 {
    // `max` gegen Null und Negatives: `ausgleich` ist öffentlich, und eine
    // Division durch null gäbe unendlich statt eines Faktors.
    (Q_AUSGLEICH_AB / q.max(1e-6)).min(1.0)
}

/// Derselbe Ausgleich, aber nur dort, wo es eine Spitze auszugleichen gibt.
///
/// Der Bandpass braucht keinen: Er ist normiert gebaut und steht bei jeder Güte
/// auf 0 dB am Gipfel (`svf.rs`, `bandpass_normiert`). Ihn zusätzlich zu dämpfen
/// hiesse, denselben Ausgleich zweimal zu rechnen — bei Q = 4 wäre die Mitte 6 dB
/// zu leise.
#[inline]
fn ausgleich_fuer(modus: Modus, q: f32) -> f32 {
    if modus == Modus::Bandpass {
        1.0
    } else {
        ausgleich(q)
    }
}

/// Der Filter eines Decks — Zustand für beide Kanäle.
#[derive(Debug, Clone)]
pub struct Sweep {
    abtastrate: f32,
    /// Die gleitende Eckfrequenz. Gerampt, nicht gesprungen.
    fc: Glaetter,
    q: f32,
    /// Die gewählte Filterart. Ein Feld, das der Callback liest — mehr braucht es
    /// nicht.
    art: Filterart,
    /// Die zuletzt gesehene Reglerstellung.
    ///
    /// Gemerkt, weil ein Wechsel der Art dieselbe Stellung neu deuten
    /// muss: Der Typ kommt als eigener Befehl, ohne den Regler zu bewegen.
    u: f32,
    modus: Modus,
    koeffizienten: SvfKoeffizienten,
    /// Der Pegelausgleich gegen die Resonanzspitze — gerampt, nicht
    /// zugewiesen.
    ///
    /// Ein Glätter wie [`Sweep::fc`] und [`Sweep::blende`], mit derselben Zeitkonstante
    /// wie die Blende. Die stetige Formel allein genügt nicht.
    ausgleich: Glaetter,
    /// Überblendung zwischen unbehandeltem und gefiltertem Signal, 0…1.
    blende: Glaetter,
    kanaele: [Svf; 2],
    /// Zählt bis [`SUBBLOCK`], dann werden die Koeffizienten neu gerechnet.
    seit_aktualisierung: usize,
    /// Der Schlüssel, zu dem die Koeffizienten zuletzt gerechnet wurden: Bleibt er
    /// gleich, kostet ein stehender Regler kein `tan`.
    ///
    /// In der Mittelstellung (`Modus::Aus`) ist der Schlüssel konstant:
    /// Die Koeffizienten werden dort nicht benutzt, müssen aber gültig
    /// sein — also darf die gleitende Eckfrequenz sie nicht in Bewegung
    /// halten.
    koeff_fuer: (Modus, f32, f32),
    /// Der letzte Ausgabewert — nur gepflegt, solange er gebraucht wird: im Filterpfad und solange eine Halte-Blende
    /// läuft (im Durchlass ohne Blende bleibt der Bitgleich-Pfad ohne Schreibzugriff). Er ist der Haltewert eines
    /// Klassenwechsels.
    letzter: (f32, f32),
    /// Der Haltewert der laufenden Halte-Blende.
    halt: (f32, f32),
    /// Frames, die die Halte-Blende noch läuft; 0 heisst: keine.
    halt_rest: u16,
    #[cfg(test)]
    halten_aus: bool,
    #[cfg(test)]
    ruht_ohne_halt: bool,
}

impl Sweep {
    pub fn neu(abtastrate: f32) -> Self {
        Self {
            abtastrate,
            fc: Glaetter::neu(abtastrate, TAU_FC_MS, F_MAX_HZ),
            q: Q_NEUTRAL,
            art: Filterart::Sweep,
            u: 0.0,
            modus: Modus::Aus,
            koeffizienten: SvfKoeffizienten::tiefpass(abtastrate, F_MAX_HZ, Q_NEUTRAL),
            ausgleich: Glaetter::neu(abtastrate, TAU_BLENDE_MS, 1.0),
            blende: Glaetter::neu(abtastrate, TAU_BLENDE_MS, 0.0),
            kanaele: [Svf::neu(); 2],
            seit_aktualisierung: SUBBLOCK,
            koeff_fuer: (Modus::Aus, F_MAX_HZ, Q_NEUTRAL),
            letzter: (0.0, 0.0),
            halt: (0.0, 0.0),
            halt_rest: 0,
            #[cfg(test)]
            halten_aus: false,
            #[cfg(test)]
            ruht_ohne_halt: false,
        }
    }

    /// Stellt Regler und Güte ein. Läuft im Callback, rechnet aber nur
    /// Vergleiche — die Koeffizienten entstehen erst im Sub-Block.
    pub fn stelle(&mut self, u: f32, q: f32) {
        self.u = u;
        let (modus, ziel) = abbildung_fuer(self.art, u);
        let q = if q.is_finite() {
            q.clamp(Q_MIN, Q_MAX)
        } else {
            Q_NEUTRAL
        };

        // Beim Wechsel der Betriebsart springt die Eckfrequenz von einem Ende zum anderen.
        // Gerampt würde sie dabei durch den hörbaren Bereich fahren — ein deutliches
        // Zwitschern.
        let neuer_ausgleich = ausgleich_fuer(modus, q);
        if modus != self.modus {
            self.fange_neu_an(modus, ziel);
            // Beim Neuanfang steht die Blende auf null, der Filterzustand ist
            // leer: Dort ist der Ausgleich nicht zu hören, und eine Rampe
            // hinkte dem Einblenden nur hinterher.
            self.ausgleich.setze_sofort(neuer_ausgleich);
        } else {
            self.fc.setze_ziel(ziel);
            // Im Betrieb dagegen gerampt.
            self.ausgleich.setze_ziel(neuer_ausgleich);
        }
        self.blende
            .setze_ziel(if modus == Modus::Aus { 0.0 } else { 1.0 });
        if (q - self.q).abs() > 1e-6 {
            self.q = q;
            self.seit_aktualisierung = SUBBLOCK;
        }
    }

    /// Wählt die Filterart.
    ///
    /// Läuft im Callback wie [`Sweep::stelle`] und rechnet dasselbe: eine
    /// Kennlinie, keine Koeffizienten. Ein Wechsel deutet die stehende
    /// Reglerstellung neu — der Typ kommt als eigener Befehl, ohne dass sich
    /// der Regler bewegt hätte.
    pub fn setze_art(&mut self, art: Filterart) {
        if art == self.art {
            return;
        }
        self.art = art;
        // Immer neu anfangen, auch wenn der Modus zufällig derselbe bleibt
        // (Sweep-Tiefpass → reiner Tiefpass): Die Kennlinie ist eine andere,
        // und die Eckfrequenz springt.
        let (modus, ziel) = abbildung_fuer(art, self.u);
        self.fange_neu_an(modus, ziel);
        self.blende
            .setze_ziel(if modus == Modus::Aus { 0.0 } else { 1.0 });
        // Wie im Modenwechsel oben: leerer Filter, Blende auf null — hart
        // setzen, nicht rampen.
        self.ausgleich.setze_sofort(ausgleich_fuer(modus, self.q));
    }

    /// Setzt den Filter hart auf Modus und Eckfrequenz und leert ihn.
    ///
    /// Der gemeinsame Weg für beide Anlässe — Modenwechsel am Regler und
    /// Wechsel der Art. In beiden Fällen springt die Eckfrequenz von einem
    /// Ende zum anderen: Gerampt führe sie hörbar durch den ganzen Bereich,
    /// und ein geerbter Filterzustand gäbe einige Millisekunden Unsinn aus.
    /// Deshalb hart setzen, leeren, und über die Blende neu einfahren.
    fn fange_neu_an(&mut self, modus: Modus, ziel: f32) {
        #[cfg(test)]
        let halten = !self.halten_aus;
        #[cfg(not(test))]
        let halten = true;
        if halten && self.blende.wert() > 0.0 {
            self.halt = self.letzter;
            self.halt_rest = HALT_FRAMES;
        }
        self.modus = modus;
        self.fc.setze_sofort(ziel);
        self.seit_aktualisierung = SUBBLOCK;
        for k in self.kanaele.iter_mut() {
            k.zuruecksetzen();
        }
        self.blende.setze_sofort(0.0);
    }

    /// Mischt die Halte-Blende in den Ausgang und merkt sich den Wert, den der Hörer bekommt (er ist der Haltewert eines
    /// zweiten Wechsels innerhalb der Blende). Gerufen nur, solange `halt_rest` über null steht ([`Sweep::schritt`]).
    #[inline]
    fn halte(&mut self, aus: (f32, f32)) -> (f32, f32) {
        let w = f32::from(self.halt_rest) / f32::from(HALT_FRAMES);
        self.halt_rest -= 1;
        let gemischt = (
            aus.0 * (1.0 - w) + self.halt.0 * w,
            aus.1 * (1.0 - w) + self.halt.1 * w,
        );
        self.letzter = gemischt;
        gemischt
    }

    /// Der Sub-Block ist um: die Koeffizienten zur Eckfrequenz `fc` — nur, wenn sich ihr Schlüssel geändert hat.
    #[inline]
    fn koeffizienten_nachziehen(&mut self, fc: f32) {
        // Wofür wären die Koeffizienten zu rechnen? In der
        // Mittelstellung für nichts Bewegliches — dort ist der
        // Schlüssel konstant.
        let schluessel = match self.modus {
            Modus::Aus => (Modus::Aus, F_MAX_HZ, Q_NEUTRAL),
            m => (m, fc, self.q),
        };
        if schluessel != self.koeff_fuer {
            self.koeff_fuer = schluessel;
            self.koeffizienten = match self.modus {
                Modus::Tiefpass => SvfKoeffizienten::tiefpass(self.abtastrate, fc, self.q),
                Modus::Hochpass => SvfKoeffizienten::hochpass(self.abtastrate, fc, self.q),
                Modus::Bandpass => SvfKoeffizienten::bandpass_normiert(self.abtastrate, fc, self.q),
                // Wird nicht benutzt, muss aber gültig sein.
                Modus::Aus => SvfKoeffizienten::tiefpass(self.abtastrate, F_MAX_HZ, Q_NEUTRAL),
            };
        }
    }

    /// Der Durchlass eines ganzen Blocks in einem Zug.
    ///
    /// Steht der Filter in der Mittelstellung, ist seine Blende auf null eingerastet, stehen Eckfrequenz und Ausgleich
    /// und läuft keine Halte-Blende, dann gibt [`Sweep::schritt`] in jedem der nächsten `frames` Frames den Eingang Wort
    /// für Wort zurück und ändert nur Glätter und Zähler. Genau das geschieht hier einmal: dieselben Glätterschritte (ein
    /// stehender rastet in jedem Schritt auf sein Ziel, [`Glaetter::konstant`]), derselbe Zähler und, wo er überläuft,
    /// derselbe Schlüssel (in der Mittelstellung ist er konstant, also gleich, in welchem Frame er gezogen wird) — und
    /// die Antwort `true`: Der Aufrufer lässt seine Werte, wie sie sind.
    #[inline]
    pub fn durchlass_block(&mut self, frames: usize) -> bool {
        if frames == 0 || self.modus != Modus::Aus || self.halt_rest != 0 {
            return false;
        }
        if !self.blende.fest().is_some_and(|b| b <= 0.0)
            || self.fc.fest().is_none()
            || self.ausgleich.fest().is_none()
        {
            return false;
        }
        let Some(fc) = self.fc.konstant() else {
            return false;
        };
        let _ = self.blende.konstant();
        let _ = self.ausgleich.konstant();
        // Je Frame: `+1`, und ab `SUBBLOCK` zurück auf null samt Schlüssel. Der erste Überlauf kommt im Frame
        // `SUBBLOCK − seit` (wenigstens im ersten), danach alle `SUBBLOCK` Frames.
        let bis_zum_ueberlauf = SUBBLOCK.saturating_sub(self.seit_aktualisierung).max(1);
        if frames >= bis_zum_ueberlauf {
            self.seit_aktualisierung = (frames - bis_zum_ueberlauf) % SUBBLOCK;
            self.koeffizienten_nachziehen(fc);
        } else {
            self.seit_aktualisierung += frames;
        }
        true
    }

    /// Exakter unverzögerter Bypass, einschließlich der echten Halte-Blende.
    pub(crate) fn herkunft_durchlass(&self) -> bool {
        self.modus == Modus::Aus
            && self.blende.wert() == 0.0
            && self.blende.ruht()
            && self.halt_rest == 0
    }

    /// Ein Frame. Gibt `(links, rechts)` zurück.
    #[inline]
    pub fn schritt(&mut self, links: f32, rechts: f32) -> (f32, f32) {
        // Die Frequenz gleitet je Sample weiter, die Koeffizienten folgen in
        // Stufen — so kostet `tan()` nur ein Zweiunddreissigstel.
        let fc = self.fc.naechstes();
        self.seit_aktualisierung += 1;
        if self.seit_aktualisierung >= SUBBLOCK {
            self.seit_aktualisierung = 0;
            self.koeffizienten_nachziehen(fc);
        }

        let blende = self.blende.naechstes();
        // Der Ausgleich wird vor dem Ausstieg weitergedreht, wie `fc` eine
        // Zeile weiter oben. Sonst stünde seine Rampe genau dort ein, wo der
        // Filter nichts tut, und liefe beim nächsten Ton hörbar los — dieselbe
        // Falle, die `ruht()` unten beschreibt.
        let ausgleich = self.ausgleich.naechstes();
        if self.modus == Modus::Aus && blende <= 0.0 {
            // Wirklich bitgleich durch, nicht „fast": in der Mittelstellung
            // soll der Track unangetastet bleiben.
            // Nur eine laufende Halte-Blende (ein Wechsel aus einem wirksamen Filter) mischt hier noch.
            if self.halt_rest > 0 {
                return self.halte((links, rechts));
            }
            return (links, rechts);
        }

        let l = self.kanaele[0].schritt(links, &self.koeffizienten) * ausgleich;
        let r = self.kanaele[1].schritt(rechts, &self.koeffizienten) * ausgleich;
        let aus = (links + (l - links) * blende, rechts + (r - rechts) * blende);
        if self.halt_rest > 0 {
            return self.halte(aus);
        }
        self.letzter = aus;
        aus
    }

    /// Einmal je Block gegen Denormals.
    #[inline]
    pub fn saeubere(&mut self) {
        for k in self.kanaele.iter_mut() {
            k.saeubere();
        }
    }

    /// Ob der Filter auf Stille Stille gibt und nichts mehr nachklingt.
    ///
    /// Nicht dasselbe wie „tut nichts". Genau diese Frage stellt `Mixer::alles_ruht` — es geht um die Abkürzung bei
    /// Stille, nicht um Durchlässigkeit.
    pub fn ruht(&self) -> bool {
        #[cfg(test)]
        let halt_ruht = self.ruht_ohne_halt || self.halt_rest == 0;
        #[cfg(not(test))]
        let halt_ruht = self.halt_rest == 0;
        self.kanaele.iter().all(|k| k.ist_still())
            && self.fc.ruht()
            && self.blende.ruht()
            && self.ausgleich.ruht()
            && halt_ruht
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f32 = 44_100.0;

    /// Der Durchlass eines Blocks ist `n` Einzelschritte, Bit für Bit: aus jedem Stand des Zählers (Vorlauf 0 bis
    /// 69 Frames, auch dem frischen auf `SUBBLOCK`) und für Blöcke von 1 bis 200 Frames, frisch und nach einem Ausflug
    /// in den Tiefpass, sobald er wieder in der Mittelstellung steht. Wo der Block durchlässt, gibt jeder
    /// Einzelschritt den Eingang Wort für Wort zurück und der Zustand danach ist derselbe; wo er nicht durchlässt, hat
    /// er nichts geändert.
    ///
    /// Kontrolle: Ein wirksamer Filter und eine laufende Blende lassen nicht durch.
    #[test]
    fn durchlass_block_ist_n_einzelschritte() {
        let mut faelle = 0;
        for ausflug in [false, true] {
            let mut grund = Sweep::neu(FS);
            if ausflug {
                grund.stelle(-0.6, Q_NEUTRAL);
                for _ in 0..3_000 {
                    let _ = grund.schritt(0.3, -0.2);
                }
                grund.stelle(0.0, Q_NEUTRAL);
                // Kontrolle: Die Blende läuft noch aus — kein Durchlass, kein geänderter Zustand.
                let vorher = format!("{grund:?}");
                assert!(!grund.durchlass_block(16));
                assert_eq!(format!("{grund:?}"), vorher);
                for _ in 0..30_000 {
                    let _ = grund.schritt(0.1, 0.1);
                }
            }
            for vorlauf in 0..70usize {
                let mut s = grund.clone();
                for k in 0..vorlauf {
                    let _ = s.schritt(0.01 * k as f32, -0.05);
                }
                for n in [1usize, 2, 31, 32, 33, 63, 64, 96, 128, 200] {
                    let mut einzeln = s.clone();
                    let mut block = s.clone();
                    assert!(
                        block.durchlass_block(n),
                        "Ausflug {ausflug}, Vorlauf {vorlauf}, n {n}"
                    );
                    for j in 0..n {
                        let x = (j as f32 * 0.37).sin();
                        let y = -0.5 * x;
                        let (a, b) = einzeln.schritt(x, y);
                        assert_eq!((a.to_bits(), b.to_bits()), (x.to_bits(), y.to_bits()));
                    }
                    assert_eq!(
                        format!("{einzeln:?}"),
                        format!("{block:?}"),
                        "Ausflug {ausflug}, Vorlauf {vorlauf}, n {n}"
                    );
                    faelle += 1;
                }
            }
        }
        assert_eq!(faelle, 2 * 70 * 10);
        let mut s = Sweep::neu(FS);
        s.stelle(0.5, Q_NEUTRAL);
        for _ in 0..30_000 {
            let _ = s.schritt(0.1, 0.1);
        }
        let vorher = format!("{s:?}");
        assert!(!s.durchlass_block(10));
        assert_eq!(format!("{s:?}"), vorher);
    }

    /// Die Reglerstellung, bei der eine feste Filterart auf `hz` steht.
    ///
    /// Die Umkehrung von [`abbildung_fuer`] — der ganze Weg von −1 bis +1
    /// liegt logarithmisch zwischen [`F_MIN_HZ`] und [`F_MAX_HZ`].
    fn regler_fuer(hz: f32) -> f32 {
        2.0 * ((hz / F_MIN_HZ).ln() / (F_MAX_HZ / F_MIN_HZ).ln()) - 1.0
    }

    /// Ein stehender Regler kostet kein `tan`.
    ///
    /// Gezaehlt wird die einzige Stelle im Haus, an der `tan` steht (`svf::tan_rufe`,
    /// nur im Test-Build).
    #[test]
    fn ein_stehender_regler_rechnet_keine_koeffizienten_nach() {
        use crate::audio::dsp::svf::{tan_rufe, tan_rufe_nullen};

        let mut s = Sweep::neu(FS);
        s.stelle(0.6, 0.7);
        // Erst einschwingen lassen: Die Eckfrequenz ist gerampt, und
        // waehrend der Rampe darf gerechnet werden.
        for _ in 0..(FS as usize) {
            let _ = s.schritt(0.1, 0.1);
        }

        tan_rufe_nullen();
        for _ in 0..4_800 {
            let _ = s.schritt(0.1, 0.1);
        }
        assert_eq!(
            tan_rufe(),
            0,
            "ein stehender Filter darf keine Koeffizienten nachrechnen"
        );

        // Kontrolle 1: Der Zaehler misst ueberhaupt etwas. Ein bewegter
        // Regler muss ihn heben - rund ein Aufruf je 32 Samples.
        s.stelle(0.9, 0.7);
        tan_rufe_nullen();
        for _ in 0..320 {
            let _ = s.schritt(0.1, 0.1);
        }
        let bewegt = tan_rufe();
        assert!(
            bewegt >= 5,
            "ein bewegter Regler muss rechnen, gezaehlt wurden {bewegt}"
        );

        // Kontrolle 2: Der Filter arbeitet in der Ruhe weiter - die Null
        // oben kommt nicht daher, dass er nichts tut.
        let mut ruhig = Sweep::neu(FS);
        ruhig.stelle(0.6, 0.7);
        for _ in 0..(FS as usize) {
            let _ = ruhig.schritt(0.5, 0.5);
        }
        let (l, _) = ruhig.schritt(0.5, 0.5);
        assert!(
            (l - 0.5).abs() > 1e-4,
            "der Hochpass muss auf Gleichanteil wirken, gab aber {l}"
        );
    }

    /// Auch die Mittelstellung rechnet nicht dauernd nach.
    ///
    /// Dort werden die Koeffizienten gar nicht benutzt (der Sweep gibt
    /// bitgleich durch), muessen aber gueltig sein. Der Schluessel ist
    /// deshalb konstant - sonst haette die gleitende Eckfrequenz sie in
    /// Bewegung gehalten.
    #[test]
    fn die_mittelstellung_rechnet_nichts_nach() {
        use crate::audio::dsp::svf::{tan_rufe, tan_rufe_nullen};

        let mut s = Sweep::neu(FS);
        s.stelle(0.0, 0.7);
        for _ in 0..1_000 {
            let _ = s.schritt(0.3, -0.3);
        }
        tan_rufe_nullen();
        let mut durch = true;
        for _ in 0..4_800 {
            let (l, r) = s.schritt(0.3, -0.3);
            durch &= l == 0.3 && r == -0.3;
        }
        assert_eq!(tan_rufe(), 0);
        assert!(durch, "die Mittelstellung muss bitgleich durchgeben");
    }

    /// Misst die Verstärkung bei einer Frequenz, in Dezibel.
    fn magnitude_db(u: f32, q: f32, hz: f32) -> f32 {
        magnitude_art_db(Filterart::Sweep, u, q, hz)
    }

    /// Dasselbe für eine gewählte Filterart.
    fn magnitude_art_db(art: Filterart, u: f32, q: f32, hz: f32) -> f32 {
        let mut s = Sweep::neu(FS);
        s.setze_art(art);
        s.stelle(u, q);
        let perioden = FS / hz;
        let einschwingen = ((perioden * 60.0) as usize).max(30_000);
        let messen = ((perioden * 20.0) as usize).max(4_000);

        let mut phase = 0.0f32;
        let schritt = std::f32::consts::TAU * hz / FS;
        for _ in 0..einschwingen {
            let _ = s.schritt(phase.sin(), phase.sin());
            phase += schritt;
        }
        let mut spitze = 0.0f32;
        for _ in 0..messen {
            let (l, _) = s.schritt(phase.sin(), phase.sin());
            spitze = spitze.max(l.abs());
            phase += schritt;
        }
        20.0 * spitze.log10()
    }

    #[test]
    fn mitte_laesst_alles_unveraendert_durch() {
        // Nicht „fast unverändert" — bitgleich. Genau dafür ist die Totzone da.
        let mut s = Sweep::neu(FS);
        s.stelle(0.0, Q_NEUTRAL);
        assert!(s.ruht());
        for i in 0..1000 {
            let x = (i as f32 * 0.017).sin();
            let (l, r) = s.schritt(x, -x);
            assert_eq!(l, x, "links bei {i}");
            assert_eq!(r, -x, "rechts bei {i}");
        }
    }

    #[test]
    fn totzone_gilt_nach_beiden_seiten() {
        for u in [-0.019, -0.001, 0.0, 0.001, 0.019] {
            let (m, _) = abbildung(u);
            assert_eq!(m, Modus::Aus, "bei {u}");
        }
        assert_eq!(abbildung(-0.03).0, Modus::Tiefpass);
        assert_eq!(abbildung(0.03).0, Modus::Hochpass);
    }

    #[test]
    fn kennlinie_trifft_die_endpunkte() {
        let (m, f) = abbildung(-1.0);
        assert_eq!(m, Modus::Tiefpass);
        assert!((f - F_MIN_HZ).abs() < 0.01, "ganz links: {f} Hz");

        let (m, f) = abbildung(1.0);
        assert_eq!(m, Modus::Hochpass);
        assert!((f - F_MAX_HZ).abs() < 1.0, "ganz rechts: {f} Hz");
    }

    #[test]
    fn kennlinie_ist_logarithmisch() {
        // Auf halbem Weg muss die geometrische Mitte stehen, nicht die arithmetische:
        // sqrt(20 · 20000) = 632,46 Hz, nicht 10010 Hz.
        let (_, f) = abbildung(0.5 * (1.0 - TOTZONE) + TOTZONE);
        let geometrisch = (F_MIN_HZ * F_MAX_HZ).sqrt();
        assert!(
            (f / geometrisch - 1.0).abs() < 0.01,
            "auf halbem Weg: {f} Hz statt {geometrisch} Hz"
        );
    }

    #[test]
    fn tiefpass_daempft_oben_und_laesst_unten_durch() {
        // Regler so, dass die Ecke bei rund 1 kHz steht.
        let u =
            -(TOTZONE + (1.0 - TOTZONE) * (F_MAX_HZ / 1000.0).ln() / (F_MAX_HZ / F_MIN_HZ).ln());
        let unten = magnitude_db(u, Q_NEUTRAL, 100.0);
        let oben = magnitude_db(u, Q_NEUTRAL, 10_000.0);
        assert!(unten.abs() < 0.5, "100 Hz sollte durch: {unten:.2} dB");
        assert!(oben < -30.0, "10 kHz sollte weg sein: {oben:.2} dB");
    }

    #[test]
    fn hochpass_ist_das_spiegelbild() {
        let u =
            TOTZONE + (1.0 - TOTZONE) * (1000.0f32 / F_MIN_HZ).ln() / (F_MAX_HZ / F_MIN_HZ).ln();
        let unten = magnitude_db(u, Q_NEUTRAL, 100.0);
        let oben = magnitude_db(u, Q_NEUTRAL, 10_000.0);
        assert!(oben.abs() < 0.5, "10 kHz sollte durch: {oben:.2} dB");
        assert!(unten < -30.0, "100 Hz sollte weg sein: {unten:.2} dB");
    }

    #[test]
    #[cfg_attr(
        not(windows),
        ignore = "Die Zahlen gelten bitgenau nur mit der Mathematikbibliothek von Windows"
    )]
    fn die_vorgabe_ist_der_sweep_und_klingt_bitgleich_wie_vorher() {
        // Wer die Kennlinie des Sweeps auch nur um ein letztes Bit verschiebt, sieht es
        // hier.
        for (u, soll_falt, soll_1, soll_1999) in [
            (-0.5f32, 0x5cc4_e33b_u32, 0x3c8a_a0e9_u32, 0x3f3b_8387_u32),
            (0.5, 0xb393_0c6c, 0x3c8b_3891, 0xbccc_6760),
            (-0.03, 0x2396_9c69, 0x3c8b_12cc, 0x3f0b_c031),
            (0.0, 0x12bf_ed40, 0x3c8b_41de, 0x3f0b_1e37),
        ] {
            let mut s = Sweep::neu(FS);
            s.stelle(u, Q_NEUTRAL);
            let mut falt: u32 = 0;
            let (mut bit1, mut bit1999) = (0u32, 0u32);
            for i in 0..2000 {
                let x = (i as f32 * 0.017).sin();
                let (l, r) = s.schritt(x, -x);
                falt = falt.rotate_left(1) ^ l.to_bits() ^ r.to_bits().rotate_left(16);
                if i == 1 {
                    bit1 = l.to_bits();
                }
                if i == 1999 {
                    bit1999 = l.to_bits();
                }
            }
            assert_eq!(falt, soll_falt, "Faltung bei u={u}");
            assert_eq!(bit1, soll_1, "Frame 1 bei u={u}");
            assert_eq!(bit1999, soll_1999, "Frame 1999 bei u={u}");
        }
    }

    #[test]
    fn die_festen_arten_legen_den_ganzen_weg_auf_die_eckfrequenz() {
        // Kein Totzonen-Knick, und die Mitte ist die geometrische Mitte —
        // dieselbe Zahl, die der Sweep auf halbem Weg trifft.
        for art in [Filterart::Tief, Filterart::Hoch, Filterart::Band] {
            let (_, links) = abbildung_fuer(art, -1.0);
            let (_, mitte) = abbildung_fuer(art, 0.0);
            let (_, rechts) = abbildung_fuer(art, 1.0);
            assert!(
                (links - F_MIN_HZ).abs() < 0.01,
                "{art:?} ganz links: {links}"
            );
            assert!(
                (rechts - F_MAX_HZ).abs() < 1.0,
                "{art:?} ganz rechts: {rechts}"
            );
            let geometrisch = (F_MIN_HZ * F_MAX_HZ).sqrt();
            assert!(
                (mitte / geometrisch - 1.0).abs() < 0.01,
                "{art:?} in der Mitte: {mitte} Hz statt {geometrisch} Hz"
            );
        }
        // Und die Betriebsart passt zur Wahl — auch in der Mitte, wo der
        // Sweep noch „Aus" sagt.
        assert_eq!(abbildung_fuer(Filterart::Tief, 0.0).0, Modus::Tiefpass);
        assert_eq!(abbildung_fuer(Filterart::Hoch, 0.0).0, Modus::Hochpass);
        assert_eq!(abbildung_fuer(Filterart::Band, 0.0).0, Modus::Bandpass);
        assert_eq!(abbildung_fuer(Filterart::Sweep, 0.0).0, Modus::Aus);
    }

    #[test]
    fn tiefpass_als_art_gilt_ueber_den_ganzen_weg() {
        let u = regler_fuer(1000.0);
        let unten = magnitude_art_db(Filterart::Tief, u, Q_NEUTRAL, 100.0);
        let oben = magnitude_art_db(Filterart::Tief, u, Q_NEUTRAL, 10_000.0);
        assert!(unten.abs() < 1.0, "100 Hz sollte durch: {unten:.2} dB");
        assert!(oben < -30.0, "10 kHz sollte weg sein: {oben:.2} dB");
    }

    #[test]
    fn hochpass_als_art_ist_das_spiegelbild() {
        let u = regler_fuer(1000.0);
        let unten = magnitude_art_db(Filterart::Hoch, u, Q_NEUTRAL, 100.0);
        let oben = magnitude_art_db(Filterart::Hoch, u, Q_NEUTRAL, 10_000.0);
        assert!(oben.abs() < 1.0, "10 kHz sollte durch: {oben:.2} dB");
        assert!(unten < -30.0, "100 Hz sollte weg sein: {unten:.2} dB");
    }

    #[test]
    fn bandpass_laesst_nur_die_mitte_stehen() {
        // Auf `band` gestellt und den Regler auf 1 kHz bleibt die Mitte stehen, Bass und
        // Höhen sind weg. Gemessen wird an den Stellen, an denen ein Zweipol-Bandpass die
        // 20 dB sicher erreicht — eine Dekade ist dafür bei Güte 0,707 nicht genug (dort
        // sind es 17 dB), und eine Schwelle, die die eigene Flankensteilheit ignoriert,
        // prüfte nur den Wunsch.
        let u = regler_fuer(1000.0);
        let mitte = magnitude_art_db(Filterart::Band, u, Q_NEUTRAL, 1000.0);
        let unten = magnitude_art_db(Filterart::Band, u, Q_NEUTRAL, 50.0);
        let oben = magnitude_art_db(Filterart::Band, u, Q_NEUTRAL, 16_000.0);
        assert!(mitte > -3.0, "1 kHz sollte stehen bleiben: {mitte:.2} dB");
        assert!(unten < -20.0, "50 Hz sollte weg sein: {unten:.2} dB");
        assert!(oben < -20.0, "16 kHz sollte weg sein: {oben:.2} dB");

        // Und der Grund für `bandpass_normiert`: Auch mit aufgedrehter
        // Resonanz bleibt die Mitte stehen, statt um Q anzusteigen.
        let laut = magnitude_art_db(Filterart::Band, u, Q_MAX, 1000.0);
        assert!(
            laut.abs() < 1.0,
            "bei Q=4 steht die Mitte auf {laut:.2} dB statt auf 0"
        );
    }

    /// Der grösste Sample-zu-Sample-Schritt nach einem Eingriff.
    ///
    /// `eingriff` bekommt den eingeschwungenen Filter und tut das, was
    /// geprüft werden soll; gemessen wird der Weg danach.
    fn groesster_schritt(eingriff: impl FnOnce(&mut Sweep)) -> f32 {
        groesster_schritt_mit(false, eingriff)
    }

    fn groesster_schritt_mit(halten_aus: bool, eingriff: impl FnOnce(&mut Sweep)) -> f32 {
        let mut s = Sweep::neu(FS);
        s.halten_aus = halten_aus;
        s.stelle(-0.5, Q_NEUTRAL);
        let mut vorher = 0.0f32;
        for i in 0..4000 {
            let (l, _) = s.schritt((i as f32 * 0.01).sin(), 0.0);
            vorher = l;
        }
        eingriff(&mut s);
        let mut groesster = 0.0f32;
        for i in 4000..6000 {
            let (l, _) = s.schritt((i as f32 * 0.01).sin(), 0.0);
            assert!(l.is_finite(), "unendlich bei {i}: {l}");
            groesster = groesster.max((l - vorher).abs());
            vorher = l;
        }
        groesster
    }

    #[test]
    fn ein_artwechsel_ist_nicht_rauher_als_ein_reglersprung() {
        // Ein harter Wechsel zwischen zwei wirksamen Filterzuständen springt.
        let bezug = groesster_schritt_mit(true, |s| s.stelle(0.5, Q_NEUTRAL));
        assert!(bezug > 0.05, "Bezug misst nichts: {bezug}");
        for art in [Filterart::Tief, Filterart::Band, Filterart::Hoch] {
            let jetzt = groesster_schritt(move |s| s.setze_art(art));
            assert!(
                jetzt <= bezug * 1.2,
                "Wechsel auf {art:?} springt um {jetzt}, der Reglersprung nur um {bezug}"
            );
        }
    }

    #[test]
    fn nach_dem_artwechsel_faehrt_die_blende_glatt_ein() {
        // Nach dem einen Übergangssample darf nichts mehr springen: Die
        // Blende fährt über 10 ms ein, und was danach kommt, ist das Signal
        // selbst.
        for art in [Filterart::Tief, Filterart::Band, Filterart::Hoch] {
            let mut s = Sweep::neu(FS);
            s.stelle(-0.5, Q_NEUTRAL);
            for i in 0..4000 {
                let _ = s.schritt((i as f32 * 0.01).sin(), 0.0);
            }
            s.setze_art(art);
            // Das erste Sample nach dem Eingriff ist der bekannte Übergang.
            let (erster, _) = s.schritt((4000_f32 * 0.01).sin(), 0.0);
            let mut vorher = erster;
            let mut groesster = 0.0f32;
            for i in 4001..6000 {
                let (l, _) = s.schritt((i as f32 * 0.01).sin(), 0.0);
                groesster = groesster.max((l - vorher).abs());
                vorher = l;
            }
            assert!(
                groesster < 0.02,
                "{art:?}: Sprung während der Blende: {groesster}"
            );
        }
    }

    #[test]
    fn eine_feste_art_haelt_den_mixer_nicht_wach() {
        // `Mixer::alles_ruht` fragt `ruht()`. Stünde dort nur `modus == Aus`, käme ein
        // Deck auf „Tiefpass" nie wieder in die Ruhe — die Abkürzung bei Stille wäre
        // dauerhaft gesperrt.
        let mut s = Sweep::neu(FS);
        s.setze_art(Filterart::Tief);
        s.stelle(0.0, Q_NEUTRAL);
        let _ = s.schritt(1.0, 1.0);
        assert!(!s.ruht(), "direkt nach dem Ton darf er nicht ruhen");
        for _ in 0..200_000 {
            let _ = s.schritt(0.0, 0.0);
        }
        s.saeubere();
        assert!(s.ruht(), "nach dem Ausklingen muss er ruhen");
        // Und die Ruhe ist keine Behauptung: Auf Stille kommt Stille.
        let (l, r) = s.schritt(0.0, 0.0);
        assert_eq!((l, r), (0.0, 0.0), "ruhender Filter gibt {l}, {r} aus");
    }

    #[test]
    fn eine_laufende_rampe_zaehlt_nicht_als_ruhe() {
        // Mit fester Art bleibt der Modus dauerhaft ungleich `Aus`, und eine
        // Reglerbewegung lässt allein `fc` gleiten. Meldete `ruht()` dabei Ruhe, spränge
        // `Mixer::rendere` über den ganzen Block — kein `naechstes()` liefe, die Rampe
        // stünde ein, und beim nächsten Ton gliete die Eckfrequenz hörbar los.
        let mut s = Sweep::neu(FS);
        s.setze_art(Filterart::Tief);
        s.stelle(-1.0, Q_NEUTRAL);
        for _ in 0..20_000 {
            let _ = s.schritt(0.0, 0.0);
        }
        s.saeubere();
        assert!(s.ruht(), "am Ziel und leer muss er ruhen");

        // Jetzt der Sprung ans andere Ende. Die Frequenz gleitet über 15 ms —
        // solange darf niemand die Kette abkürzen.
        s.stelle(1.0, Q_NEUTRAL);
        assert!(!s.ruht(), "während die Frequenzrampe läuft, ruht er nicht");
        for _ in 0..20_000 {
            let _ = s.schritt(0.0, 0.0);
        }
        s.saeubere();
        assert!(s.ruht(), "nach der Rampe muss er wieder ruhen");
    }

    #[test]
    fn der_ausgleich_ist_an_der_schwelle_stetig() {
        // Links und rechts der Schwelle muss derselbe Wert stehen.
        let links = ausgleich(Q_AUSGLEICH_AB);
        let rechts = ausgleich(Q_AUSGLEICH_AB + 1e-6);
        assert!(
            (links - rechts).abs() < 1e-5,
            "Sprung an der Schwelle: {links} gegen {rechts}"
        );
        // Und die Kurve fällt monoton, statt zu springen oder zu steigen.
        let mut vorher = f32::INFINITY;
        for i in 0..=40 {
            let q = Q_MIN + (Q_MAX - Q_MIN) * (i as f32 / 40.0);
            let a = ausgleich(q);
            assert!(a <= vorher + 1e-6, "bei q={q} steigt der Ausgleich an");
            assert!((0.5..=1.0).contains(&a), "bei q={q} ist a={a} ausserhalb");
            vorher = a;
        }
    }

    #[test]
    fn ein_q_sprung_ueber_zwei_knackt_nicht() {
        // 1-kHz-Ton durch einen Tiefpass bei 4 kHz — also mitten im
        // Durchlassbereich, wo wirklich Signal ansteht — und dann die Güte
        // von 1,9 auf 2,1 gezogen. Genau über die Schwelle.
        let u = regler_fuer(4000.0);
        let mut s = Sweep::neu(FS);
        s.setze_art(Filterart::Tief);
        s.stelle(u, 1.9);
        let ton = |i: usize| (i as f32 * 2.0 * std::f32::consts::PI * 1000.0 / FS).sin();

        // Einschwingen, dann den Bezug messen.
        let mut vorher_wert = 0.0f32;
        for i in 0..8000 {
            let (l, _) = s.schritt(ton(i), ton(i));
            vorher_wert = l;
        }
        let mut bezug = 0.0f32;
        for i in 8000..10_000 {
            let (l, _) = s.schritt(ton(i), ton(i));
            bezug = bezug.max((l - vorher_wert).abs());
            vorher_wert = l;
        }

        s.stelle(u, 2.1);
        let mut groesster = 0.0f32;
        for i in 10_000..12_000 {
            let (l, _) = s.schritt(ton(i), ton(i));
            assert!(l.is_finite(), "unendlich bei {i}");
            groesster = groesster.max((l - vorher_wert).abs());
            vorher_wert = l;
        }
        assert!(
            groesster <= bezug * 1.05,
            "Q-Sprung ueber 2,0 reisst {groesster} statt hoechstens {} (Bezug {bezug})",
            bezug * 1.05
        );
    }

    #[test]
    fn resonanz_wird_im_pegel_ausgeglichen() {
        assert!(
            (ausgleich(Q_NEUTRAL) - 1.0).abs() < 1e-6,
            "neutral bleibt 1"
        );
        assert!(
            (ausgleich(2.0) - 1.0).abs() < 1e-6,
            "bis Q=2 kein Ausgleich"
        );
        assert!(
            (ausgleich(Q_MAX) - 0.5).abs() < 1e-6,
            "bei Q=4 die Hälfte, gemessen {}",
            ausgleich(Q_MAX)
        );

        // Und die Wirkung am echten Filter: die Spitze darf nicht davonlaufen.
        //
        // Die Schranke steht auf 8,0 dB.
        let u = -0.5;
        let ohne = magnitude_db(u, Q_NEUTRAL, 632.0);
        let mit = magnitude_db(u, Q_MAX, 632.0);
        assert!(
            mit - ohne < 8.0,
            "Resonanz hebt um {:.1} dB an — zu viel",
            mit - ohne
        );
        // Und nach unten: Wäre der Ausgleich versehentlich ganz entfallen, stünden hier
        // die vollen 12,04 dB; wirkte er doppelt, stünde die Spitze zu tief. Eine Schranke
        // ohne Untergrenze hätte beides durchgelassen.
        assert!(
            mit - ohne > 6.0,
            "Resonanz hebt nur um {:.1} dB an — wirkt der Ausgleich doppelt?",
            mit - ohne
        );
    }

    #[test]
    fn der_gerundete_neutralwert_wird_angenommen() {
        // 0,7071 ist die übliche Schreibweise und liegt knapp unter der exakten Konstante.
        // Die Engine darf diesen Reglerwert der Oberfläche nicht abweisen.
        let gerundet = 7071.0f32 / 10_000.0;
        let mut s = Sweep::neu(FS);
        s.stelle(-0.5, gerundet);
        for i in 0..500 {
            let (l, _) = s.schritt((i as f32 * 0.02).sin(), 0.0);
            assert!(l.is_finite());
        }
    }

    #[test]
    fn unsinnige_werte_entgleisen_nicht() {
        let mut s = Sweep::neu(FS);
        for u in [f32::NAN, f32::INFINITY, -99.0, 99.0] {
            for q in [f32::NAN, 0.0, -3.0, 1e9] {
                s.stelle(u, q);
                for i in 0..500 {
                    let (l, r) = s.schritt((i as f32 * 0.03).sin(), 0.5);
                    assert!(l.is_finite() && r.is_finite(), "bei u={u}, q={q}: {l}, {r}");
                }
            }
        }
    }

    #[test]
    fn modenwechsel_erzeugt_keinen_sprung() {
        // Von knapp links nach knapp rechts: beide Enden sind neutral, der
        // Wechsel darf im Signal nicht zu sehen sein.
        let mut s = Sweep::neu(FS);
        s.stelle(-0.03, Q_NEUTRAL);
        let mut letzter = 0.0f32;
        for i in 0..2000 {
            let (l, _) = s.schritt((i as f32 * 0.01).sin(), 0.0);
            letzter = l;
        }
        s.stelle(0.03, Q_NEUTRAL);
        let (erster, _) = s.schritt((2000_f32 * 0.01).sin(), 0.0);
        assert!(
            (erster - letzter).abs() < 0.1,
            "Sprung beim Modenwechsel: {letzter} -> {erster}"
        );

        // Und über die ganze Blende hinweg darf kein einzelner Sprung stehen.
        let mut vorher = erster;
        let mut groesster = 0.0f32;
        for i in 2001..3000 {
            let (l, _) = s.schritt((i as f32 * 0.01).sin(), 0.0);
            groesster = groesster.max((l - vorher).abs());
            vorher = l;
        }
        assert!(groesster < 0.05, "Sprung während der Blende: {groesster}");
    }

    #[test]
    fn klingt_sauber_auf_null_aus() {
        let mut s = Sweep::neu(FS);
        s.stelle(-0.6, Q_NEUTRAL);
        let _ = s.schritt(1.0, 1.0);
        for _ in 0..200_000 {
            let _ = s.schritt(0.0, 0.0);
        }
        s.saeubere();
        let (l, _) = s.schritt(0.0, 0.0);
        assert!(!l.is_subnormal(), "subnormale Ausgabe {l:e}");
        assert!(l.abs() < 1e-6, "nicht ausgeklungen: {l:e}");
    }

    /// Ein Ton nahe der Eckfrequenz des Tiefpasses (u = −0,5 steht bei rund 680 Hz): Der Filter verändert ihn hörbar,
    /// und der Sprung beim Wechsel ist groß. Die Amplitude ist 0,8.
    const WECHSEL_HZ: f32 = 700.0;
    const WECHSEL_AMPLITUDE: f32 = 0.8;

    fn wechsel_ton(i: usize) -> f32 {
        WECHSEL_AMPLITUDE * (std::f32::consts::TAU * WECHSEL_HZ * i as f32 / FS).sin()
    }

    /// Der Ausgang (links) nach dem Eingriff: 6 000 Frames eingeschwungen im Tiefpass (u = −0,5), der Eingriff, 3 000
    /// Frames danach — mit dem letzten Frame vor dem Eingriff als erstem Wert.
    fn wechsel_ausgang(
        halten_aus: bool,
        vorher: impl FnOnce(&mut Sweep),
        eingriff: impl FnOnce(&mut Sweep),
    ) -> Vec<f32> {
        let mut s = Sweep::neu(FS);
        s.halten_aus = halten_aus;
        vorher(&mut s);
        let mut aus = Vec::new();
        for i in 0..6_000 {
            aus.push(s.schritt(wechsel_ton(i), 0.0).0);
        }
        eingriff(&mut s);
        for i in 6_000..9_000 {
            aus.push(s.schritt(wechsel_ton(i), 0.0).0);
        }
        aus.split_off(5_999)
    }

    fn sprung(v: &[f32]) -> f32 {
        v.windows(2)
            .map(|w| (w[1] - w[0]).abs())
            .fold(0.0f32, f32::max)
    }

    /// Der Klassenwechsel aus einem wirksamen Filter klickt nicht.
    ///
    /// Positivkontrolle: Ein echter Klassenwechsel ist nicht bitgleich — das Maß sieht einen Unterschied, wo einer
    /// ist.
    #[test]
    fn der_klassenwechsel_aus_einem_wirksamen_filter_gleitet_vom_letzten_wert() {
        let natuerlich = WECHSEL_AMPLITUDE * std::f32::consts::TAU * WECHSEL_HZ / FS;
        let grenze = natuerlich * 1.3 + 0.01;
        let tief = |s: &mut Sweep| s.stelle(-0.5, Q_NEUTRAL);
        type Eingriff = fn(&mut Sweep);
        let wege: [(&str, Eingriff); 3] = [
            (
                "Regler über die Mitte (Tiefpass → Hochpass)",
                |s: &mut Sweep| s.stelle(0.5, Q_NEUTRAL),
            ),
            (
                "Regler in die Totzone (Tiefpass → aus)",
                |s: &mut Sweep| s.stelle(0.0, Q_NEUTRAL),
            ),
            (
                "Filterart (Sweep-Tiefpass → reiner Hochpass)",
                |s: &mut Sweep| s.setze_art(Filterart::Hoch),
            ),
        ];
        for (name, eingriff) in &wege {
            let neu = sprung(&wechsel_ausgang(false, tief, eingriff));
            let alt = sprung(&wechsel_ausgang(true, tief, eingriff));
            eprintln!(
                "Klassenwechsel, {name}: mit Halte-Blende {neu:.4}, ohne {alt:.4} (natürlich {natuerlich:.4}, Grenze {grenze:.4})"
            );
            assert!(
                neu <= grenze,
                "{name}: Der Ausgang springt um {neu:.4} > {grenze:.4}"
            );
            assert!(
                alt > grenze,
                "{name}: Ohne Halte-Blende springt er nur {alt:.4} <= {grenze:.4} — das Maß sieht den Mangel nicht"
            );
        }
        let gleich = |a: &[f32], b: &[f32]| {
            a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
        };
        // (1) Kein Klassenwechsel: derselbe Tiefpass, die Eckfrequenz gleitet.
        let innen = |s: &mut Sweep| s.stelle(-0.8, Q_NEUTRAL);
        assert!(
            gleich(
                &wechsel_ausgang(false, tief, innen),
                &wechsel_ausgang(true, tief, innen)
            ),
            "Ohne Klassenwechsel ändert die Halte-Blende den Ausgang"
        );
        // (2) Der Wechsel aus der Mittelstellung: nichts zu halten.
        let mitte = |s: &mut Sweep| s.stelle(0.0, Q_NEUTRAL);
        let hoch = |s: &mut Sweep| s.stelle(0.5, Q_NEUTRAL);
        assert!(
            gleich(
                &wechsel_ausgang(false, mitte, hoch),
                &wechsel_ausgang(true, mitte, hoch)
            ),
            "Der Wechsel aus der Mittelstellung ändert sich durch die Halte-Blende"
        );
        // (3) Eine Änderung der Güte.
        let guete = |s: &mut Sweep| s.stelle(-0.5, 2.5);
        assert!(
            gleich(
                &wechsel_ausgang(false, tief, guete),
                &wechsel_ausgang(true, tief, guete)
            ),
            "Eine Änderung der Güte ändert sich durch die Halte-Blende"
        );
        // Positivkontrolle: Der echte Klassenwechsel ist nicht bitgleich.
        assert!(
            !gleich(
                &wechsel_ausgang(false, tief, hoch),
                &wechsel_ausgang(true, tief, hoch)
            ),
            "Der Klassenwechsel müsste sich durch die Halte-Blende ändern"
        );
    }

    /// Die Halte-Blende gehört zur Ruhe: Ein Wechsel nach „aus“ lässt Filter, Blende und Eckfrequenz am Ziel — die
    /// Blende läuft aber noch 128 Frames. Meldete `ruht()` dort Ruhe, spränge der Mixer über den Kanal, und die Blende
    /// bliebe stehen.
    #[test]
    fn die_halte_blende_des_klassenwechsels_haelt_den_mixer_wach() {
        let wechsel = |mutant: bool| {
            let mut s = Sweep::neu(FS);
            s.ruht_ohne_halt = mutant;
            s.stelle(-0.5, Q_NEUTRAL);
            for i in 0..6_000 {
                let _ = s.schritt(wechsel_ton(i), 0.0);
            }
            // Der Eingang verstummt, der Regler fällt in die Totzone: Der Wechsel nach „aus“.
            s.stelle(0.0, Q_NEUTRAL);
            s
        };
        let mut s = wechsel(false);
        assert!(!s.ruht(), "Direkt nach dem Wechsel läuft die Halte-Blende");
        let mut frames = 0;
        while !s.ruht() && frames < 100_000 {
            let _ = s.schritt(0.0, 0.0);
            s.saeubere();
            frames += 1;
        }
        assert!(
            (128..2_000).contains(&frames),
            "Die Ruhe kommt nach {frames} Frames (erwartet: nach der Halte-Blende von 128 und dem Ausklang des Filters)"
        );
        assert!(
            wechsel(true).ruht(),
            "Der Mutant (ohne die Frage nach der Halte-Blende) müsste sofort Ruhe melden"
        );
    }
}
