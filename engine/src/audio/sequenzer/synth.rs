//! Eine einfache Synth-Stimme: Sägezahn, Tiefpass, ADSR.
//!
//! Echtzeit-Zone.
//!
//! Der Bass unter dem Beat. Ein Sägezahn hat alle Harmonischen und ist damit die
//! dankbarste Wellenform für einen Filter.
//!
//! Anti-Aliasing über PolyBLEP: Ein roher Sägezahn springt einmal je Periode
//! senkrecht von +1 auf −1.

use super::stimmen::Druck;
use crate::audio::dsp::{Svf, SvfKoeffizienten};

/// Grundlautstärke. Wie die Drum-Stimmen, damit nichts übersteuert.
const STIMM_GAIN: f32 = 0.25;

/// Tiefe und Höhe des Tonumfangs in MIDI-Nummern.
///
/// 24 ist C1 bei rund 33 Hz, 60 ist C4 bei 262 Hz. Weiter hinauf braucht ein
/// Bass nicht, und weiter hinunter hört man auf den meisten Anlagen nichts.
pub const MIN_NOTE: u8 = 24;
pub const MAX_NOTE: u8 = 60;

/// Eckfrequenz des Filters, relativ zur gespielten Note.
///
/// Ein fester Wert klänge in tiefen Lagen dumpf und in hohen schrill. An die
/// Note gekoppelt bleibt der Klang über den Umfang gleich.
const FILTER_VIELFACHES: f32 = 6.0;

/// Güte des Filters. Etwas über Butterworth, damit es nach etwas klingt.
const FILTER_Q: f32 = 1.4;

pub const FAKTOR_MIN: f32 = 0.25;
/// Und wie weit hinauf. Über acht Vielfachen der Grundfrequenz kommt nichts
/// mehr hinzu — die Obertöne einer Säge sind dort schon durch.
pub const FAKTOR_MAX: f32 = 8.0;

/// Die Zustände der Hüllkurve.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Phase {
    Ruhe,
    Anstieg,
    Abfall,
    Halten,
    Ausklang,
}

/// Eine ADSR-Hüllkurve mit exponentiellen Flanken.
///
/// `pub(super)`: Der Acid in `instrumente.rs` führt dieselbe Kurve wie der Bass —
/// das ist der Punkt, sie sollen gleich klingen.
///
/// Exponentiell und nicht linear, weil Lautstärke so wahrgenommen wird: Eine
/// lineare Rampe klingt, als bliebe sie am Ende hängen.
#[derive(Debug, Clone, Copy)]
pub(super) struct Adsr {
    phase: Phase,
    wert: f32,
    sustain: f32,
    anstieg_koeffizient: f32,
    anstieg_basis: f32,
    abfall_koeffizient: f32,
    abfall_basis: f32,
    ausklang_koeffizient: f32,
    ausklang_basis: f32,
}

/// Klein heisst: stark exponentiell.
const KRUEMMUNG_ANSTIEG: f32 = 0.3;
const KRUEMMUNG_ABFALL: f32 = 0.0001;

/// Der Koeffizient einer Flanke.
fn koeffizient(samples: f32, verhaeltnis: f32) -> f32 {
    let n = samples.max(1.0);
    (-((1.0 + verhaeltnis) / verhaeltnis).ln() / n).exp()
}

impl Adsr {
    pub(super) fn neu(abtastrate: f32, a_s: f32, d_s: f32, sustain: f32, r_s: f32) -> Self {
        let anstieg_koeffizient = koeffizient(a_s * abtastrate, KRUEMMUNG_ANSTIEG);
        let abfall_koeffizient = koeffizient(d_s * abtastrate, KRUEMMUNG_ABFALL);
        let ausklang_koeffizient = koeffizient(r_s * abtastrate, KRUEMMUNG_ABFALL);
        Self {
            phase: Phase::Ruhe,
            wert: 0.0,
            sustain,
            anstieg_koeffizient,
            anstieg_basis: (1.0 + KRUEMMUNG_ANSTIEG) * (1.0 - anstieg_koeffizient),
            abfall_koeffizient,
            abfall_basis: (sustain - KRUEMMUNG_ABFALL) * (1.0 - abfall_koeffizient),
            ausklang_koeffizient,
            ausklang_basis: -KRUEMMUNG_ABFALL * (1.0 - ausklang_koeffizient),
        }
    }

    #[inline]
    pub(super) fn anschlag(&mut self) {
        self.phase = Phase::Anstieg;
    }

    #[inline]
    pub(super) fn loslassen(&mut self) {
        if self.phase != Phase::Ruhe {
            self.phase = Phase::Ausklang;
        }
    }

    #[inline]
    pub(super) fn naechstes(&mut self) -> f32 {
        match self.phase {
            Phase::Ruhe => {}
            Phase::Anstieg => {
                self.wert = self.anstieg_basis + self.wert * self.anstieg_koeffizient;
                if self.wert >= 1.0 {
                    self.wert = 1.0;
                    self.phase = Phase::Abfall;
                }
            }
            Phase::Abfall => {
                self.wert = self.abfall_basis + self.wert * self.abfall_koeffizient;
                if self.wert <= self.sustain {
                    self.wert = self.sustain;
                    self.phase = Phase::Halten;
                }
            }
            Phase::Halten => {}
            Phase::Ausklang => {
                self.wert = self.ausklang_basis + self.wert * self.ausklang_koeffizient;
                if self.wert <= 1e-5 {
                    self.wert = 0.0;
                    self.phase = Phase::Ruhe;
                }
            }
        }
        // Denormal-Schutz.
        if self.wert.is_subnormal() {
            self.wert = 0.0;
        }
        self.wert
    }

    /// Setzt nur die Ausklangzeit — Phase und Wert bleiben stehen.
    ///
    /// Hier werden nur die zwei Zahlen der Ausklangflanke neu gerechnet.
    /// Ein laufender Ton merkt davon nichts, ein ausklingender folgt ab dem
    /// naechsten Sample der neuen Kurve.
    pub(super) fn setze_ausklangzeit(&mut self, abtastrate: f32, r_s: f32) {
        self.ausklang_koeffizient = koeffizient(r_s * abtastrate, KRUEMMUNG_ABFALL);
        self.ausklang_basis = -KRUEMMUNG_ABFALL * (1.0 - self.ausklang_koeffizient);
    }

    #[inline]
    pub(super) fn ruht(&self) -> bool {
        self.phase == Phase::Ruhe
    }
}

/// Rundet die Sprungkante eines Sägezahns ab.
///
/// `t` ist die Phase in `[0, 1)`, `dt` der Phasenzuwachs je Sample.
///
/// `pub(super)` — der Acid führt denselben Sägezahn.
#[inline]
pub(super) fn poly_blep(mut t: f32, dt: f32) -> f32 {
    if t < dt {
        t /= dt;
        2.0 * t - t * t - 1.0
    } else if t > 1.0 - dt {
        t = (t - 1.0) / dt;
        t * t + 2.0 * t + 1.0
    } else {
        0.0
    }
}

// Ein Zaehler und keine Zeitmessung: Eine Zeit haengt an der Maschine, die Zahl
// der Aufrufe an der Rechnung. Sie muss beim Notenwechsel steigen und im
// Sample-Takt stehen bleiben.
#[cfg(test)]
thread_local! {
    pub(crate) static POWF_RUFE: std::cell::Cell<u32> = const { std::cell::Cell::new(0) };
}

/// Setzt den Zaehler dieses Threads zurueck.
#[cfg(test)]
fn powf_rufe_nullen() {
    POWF_RUFE.with(|c| c.set(0));
}

#[cfg(test)]
fn powf_rufe() -> u32 {
    POWF_RUFE.with(|c| c.get())
}

/// Die Bass-Stimme.
#[derive(Debug, Clone, Copy)]
pub struct Bass {
    abtastrate: f32,
    phase: f32,
    note: u8,
    huelle: Adsr,
    filter: Svf,
    koeffizienten: SvfKoeffizienten,
    /// Wie lange der Ton nach dem Anschlag noch gehalten wird, in Samples.
    haltedauer: u32,
    rest: u32,
    /// Anschlagstärke des laufenden Tons, 0…1.
    staerke: f32,
    /// Wie weit der Filter über der Grundfrequenz sitzt, als Faktor auf
    /// [`FILTER_VIELFACHES`]. 1,0 ist der gebaute Klang.
    ///
    /// Ein Faktor und keine Frequenz: Die Filterlage gehört zur Note — ein tiefer
    /// Ton bekommt einen tieferen Filter, sonst klingt die Basslinie über die Oktave
    /// hinweg ungleich.
    faktor: f32,
    /// Der Phasenschritt je Sample: Frequenz durch Abtastrate.
    ///
    /// Vorberechnet, weil `frequenz()` ein `powf` ist. Note und Abtastrate sind die
    /// einzigen Eingänge, und beide werden nur in `setze_note` bzw. `neu` geschrieben —
    /// deshalb reicht die eine Setzstelle.
    dt: f32,
    druck: Druck,
}

impl Bass {
    pub fn neu(abtastrate: f32) -> Self {
        let note = 36; // C2, rund 65 Hz
        let mut b = Self {
            abtastrate,
            phase: 0.0,
            note,
            // Kurzer Anstieg, mittlerer Abfall, halbes Halten, kurzer Ausklang —
            // die übliche Einstellung für einen perkussiven Bass.
            huelle: Adsr::neu(abtastrate, 0.005, 0.12, 0.4, 0.08),
            filter: Svf::neu(),
            koeffizienten: SvfKoeffizienten::tiefpass(abtastrate, 400.0, FILTER_Q),
            // Ein Sechzehntel bei 128 BPM sind rund 5600 Samples; die Hälfte
            // davon klingt nach einem gestossenen Bass.
            haltedauer: (abtastrate * 0.06) as u32,
            rest: 0,
            staerke: 1.0,
            faktor: 1.0,
            // Wird von `setze_note` sofort richtig gesetzt.
            dt: 0.0,
            druck: Druck::neu(abtastrate),
        };
        b.setze_note(note);
        b
    }

    /// Setzt die Tonhöhe als MIDI-Nummer.
    pub fn setze_note(&mut self, note: u8) {
        self.note = note.min(127);
        // Hier und nur hier: der Phasenschritt und die Filterlage. Beides haengt an der
        // Note, beides kostet eine transzendente Funktion, und beides gehoert deshalb an
        // die Setzstelle statt in den Sample-Takt.
        self.dt = self.frequenz() / self.abtastrate.max(1.0);
        self.aktualisiere_filter();
    }

    /// Multipliziert nur den bereits vorbereiteten Oszillatorschritt.
    #[inline]
    pub fn skaliere_tonhoehe(&mut self, faktor: f32) {
        if faktor.is_finite() && faktor > 0.0 {
            self.dt = (self.dt * faktor).clamp(0.0, 0.5);
        }
    }

    /// Verschiebt die Filterlage, ohne die Note zu ändern.
    ///
    /// `1,0` ist der gebaute Klang, kleiner klingt dumpfer, grösser schärfer. Das ist
    /// der Griff, an dem die Automation zieht.
    pub fn setze_filter_faktor(&mut self, faktor: f32) {
        let neu = faktor.clamp(FAKTOR_MIN, FAKTOR_MAX);
        // Nur rechnen, wenn sich etwas ändert: `tan()` in den Koeffizienten
        // ist die teuerste Zeile im Callback, und die Automation ruft hier
        // im Kontrolltakt an — nicht je Sample.
        if (neu - self.faktor).abs() < 1e-4 {
            return;
        }
        self.faktor = neu;
        self.aktualisiere_filter();
    }

    /// Die Grenzfrequenz aus Note und Faktor. Reine Mathematik, callback-fest.
    #[inline]
    fn aktualisiere_filter(&mut self) {
        let hz = self.frequenz();
        self.koeffizienten = SvfKoeffizienten::tiefpass(
            self.abtastrate,
            (hz * FILTER_VIELFACHES * self.faktor).min(self.abtastrate * 0.45),
            FILTER_Q,
        );
    }

    pub fn note(&self) -> u8 {
        self.note
    }

    /// Die Frequenz der eingestellten Note. `440 · 2^((n−69)/12)`.
    ///
    /// Im Test-Build zaehlt jeder Aufruf mit ([`POWF_RUFE`]): Dass hier kein `powf` je
    /// Sample steht, ist damit messbar.
    #[inline]
    fn frequenz(&self) -> f32 {
        #[cfg(test)]
        POWF_RUFE.with(|c| c.set(c.get() + 1));
        440.0 * 2f32.powf((f32::from(self.note) - 69.0) / 12.0)
    }

    /// Schlägt an und hält den Ton `samples` lang, mit der Stärke `staerke`.
    ///
    /// Die Länge kommt vom Schritt, nicht vom Instrument: Ein gestossener und
    /// ein gehaltener Bass sind derselbe Klang mit anderer Dauer, und genau
    /// darüber entscheidet man beim Programmieren.
    ///
    /// `samples == 0` bedeutet „die Vorgabe".
    pub fn anschlag_mit_staerke(&mut self, samples: u32, staerke: f32) {
        self.staerke = staerke.clamp(0.0, 1.0);
        self.huelle.anschlag();
        self.rest = if samples > 0 {
            samples
        } else {
            self.haltedauer
        };
    }

    #[inline]
    pub fn naechstes(&mut self) -> f32 {
        // Halten zaehlt nicht herunter: Der Ton haelt, bis ihn jemand loslaesst. Ohne
        // diese Bedingung begaenne der Ausklang nach der festen Haltedauer, und eine
        // gedrueckte Taste waere nach 60 ms schon wieder auf dem Weg nach unten.
        if self.rest > 0 && self.rest != super::klang::HALTEN {
            self.rest -= 1;
            if self.rest == 0 {
                self.huelle.loslassen();
            }
        }
        if self.huelle.ruht() {
            return 0.0;
        }

        let dt = self.dt;
        self.phase += dt;
        if self.phase >= 1.0 {
            self.phase -= 1.0;
        }
        let saege = 2.0 * self.phase - 1.0 - poly_blep(self.phase, dt);

        self.druck
            .forme(self.filter.schritt(saege, &self.koeffizienten))
            * self.huelle.naechstes()
            * self.staerke
            * STIMM_GAIN
    }

    /// Lässt den gehaltenen Ton los.
    ///
    /// Der Weg, den die Klaviatur braucht: Ein Schritt im Raster bekommt
    /// seine Länge mit, eine Taste nicht — sie hält, bis der Finger geht.
    ///
    /// Und nimmt dem Ton die Restlaufzeit.
    pub fn loslassen(&mut self) {
        self.rest = 0;
        self.huelle.loslassen();
    }

    /// Der Faktor aendert nur den Ausklang, weder Gate noch laufende ADSR-Phase.
    pub fn setze_dauer(&mut self, wert: f32) {
        if wert.is_finite() {
            self.huelle
                .setze_ausklangzeit(self.abtastrate, 0.08 * wert.clamp(0.25, 4.0));
        }
    }

    pub fn setze_druck(&mut self, wert: f32) {
        self.druck.setze(wert, self.ruht());
    }

    pub fn ruht(&self) -> bool {
        self.huelle.ruht()
    }

    pub fn saeubere(&mut self) {
        self.filter.saeubere();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f32 = 48_000.0;

    fn rendere(b: &mut Bass, n: usize) -> Vec<f32> {
        (0..n).map(|_| b.naechstes()).collect()
    }

    fn spitze(w: &[f32]) -> f32 {
        w.iter().fold(0.0f32, |m, &x| m.max(x.abs()))
    }

    /// Der Phasenschritt steht vor dem Sample-Takt fest.
    ///
    /// Gezaehlt wird der Aufruf von `frequenz`, nicht die Zeit: Eine Zeit
    /// haengt an der Maschine, die Zahl der Aufrufe an der Rechnung. Ein
    /// gehaltener Ton darf keinen einzigen ausloesen.
    #[test]
    fn eine_gehaltene_note_kostet_kein_powf_je_sample() {
        let mut b = Bass::neu(FS);
        b.anschlag_mit_staerke(FS as u32, 1.0);
        // Erst nach dem Aufbau zaehlen: `neu` und `setze_note` duerfen.
        powf_rufe_nullen();
        let ton = rendere(&mut b, 4_800);
        assert_eq!(
            powf_rufe(),
            0,
            "4800 Samples duerfen kein einziges powf kosten"
        );
        assert!(spitze(&ton) > 0.02, "der Ton war still: {}", spitze(&ton));
        b.setze_note(48);
        assert!(
            powf_rufe() > 0,
            "der Zaehler haette den Notenwechsel sehen muessen - er misst nichts"
        );
    }

    /// Der vorberechnete Schritt ist derselbe wie die direkte Rechnung.
    ///
    /// `440 · 2^((n−69)/12) / fs`, auf das Bit genau, ueber den ganzen
    /// Tonumfang. Sonst waere die Ersparnis mit einer Verstimmung bezahlt.
    #[test]
    fn der_vorberechnete_schritt_ist_die_alte_rechnung() {
        for note in 0..=127 {
            let mut b = Bass::neu(FS);
            b.setze_note(note);
            let erwartet = 440.0 * 2f32.powf((f32::from(note) - 69.0) / 12.0) / FS;
            assert_eq!(b.dt, erwartet, "Note {note}");
        }
        // Freie Noten unterhalb des Legacy-Rasters behalten ihre Tonhöhe.
        let mut b = Bass::neu(FS);
        b.setze_note(0);
        assert_eq!(b.note(), 0);
        assert_eq!(b.dt, 440.0 * 2f32.powf(-69.0 / 12.0) / FS);
    }

    #[test]
    fn vor_dem_anschlag_ist_ruhe() {
        let mut b = Bass::neu(FS);
        assert!(b.ruht());
        assert!(rendere(&mut b, 1000).iter().all(|&x| x == 0.0));
    }

    #[test]
    fn ein_anschlag_klingt_und_verstummt() {
        let mut b = Bass::neu(FS);
        b.anschlag_mit_staerke(0, 1.0);
        let ton = rendere(&mut b, 4_800);
        assert!(spitze(&ton) > 0.02, "zu leise: {}", spitze(&ton));
        // Halten 60 ms, Ausklang 80 ms — nach einer Sekunde muss Ruhe sein.
        let _ = rendere(&mut b, FS as usize);
        assert!(b.ruht(), "klingt zu lange nach");
    }

    #[test]
    fn huellkurve_steigt_und_faellt() {
        let mut b = Bass::neu(FS);
        b.anschlag_mit_staerke(0, 1.0);
        // Anstieg 5 ms = 240 Samples, danach Abfall auf Sustain 0,4.
        let anfang = rendere(&mut b, 240);
        let mitte = rendere(&mut b, 2_400);
        assert!(
            spitze(&mitte) > spitze(&anfang) * 0.3,
            "die Kurve bricht zu früh ein"
        );
        let spaet = rendere(&mut b, 9_600);
        assert!(
            spitze(&spaet) < spitze(&mitte),
            "die Kurve fällt nicht: {} dann {}",
            spitze(&mitte),
            spitze(&spaet)
        );
    }

    #[test]
    fn note_bestimmt_die_tonhoehe() {
        // Eine Oktave höher heisst doppelt so viele Nulldurchgänge.
        let zaehle = |note: u8| {
            let mut b = Bass::neu(FS);
            b.setze_note(note);
            b.anschlag_mit_staerke(0, 1.0);
            let w = rendere(&mut b, 4_800);
            w.windows(2)
                .filter(|p| (p[0] < 0.0) != (p[1] < 0.0))
                .count()
        };
        let tief = zaehle(36);
        let hoch = zaehle(48);
        assert!(
            (hoch as f32 / tief as f32 - 2.0).abs() < 0.4,
            "{tief} gegen {hoch} Nulldurchgänge — keine Oktave"
        );
    }

    #[test]
    fn note_wird_auf_den_tonumfang_geklemmt() {
        let mut b = Bass::neu(FS);
        b.setze_note(0);
        assert_eq!(b.note(), 0);
        b.setze_note(127);
        assert_eq!(b.note(), 127);
    }

    #[test]
    fn polyblep_glaettet_die_kante() {
        // Ohne Abrundung springt der Sägezahn einmal je Periode um volle 2,0.
        // Mit PolyBLEP muss der grösste Sprung deutlich kleiner sein.
        let mut b = Bass::neu(FS);
        b.setze_note(MAX_NOTE); // höchste Note = schärfste Kante
        b.anschlag_mit_staerke(0, 1.0);
        let w = rendere(&mut b, 4_800);
        let groesster = w
            .windows(2)
            .map(|p| (p[1] - p[0]).abs())
            .fold(0.0f32, f32::max);
        assert!(
            groesster < 0.15,
            "Sprung von {groesster} — die Kante ist nicht geglättet"
        );
    }

    #[test]
    fn uebersteuert_nicht() {
        let mut b = Bass::neu(FS);
        for _ in 0..20 {
            b.anschlag_mit_staerke(0, 1.0);
            let w = rendere(&mut b, 2_400);
            assert!(spitze(&w) < 1.0, "übersteuert mit {}", spitze(&w));
        }
    }

    #[test]
    fn schneller_retrigger_entgleist_nicht() {
        let mut b = Bass::neu(FS);
        for _ in 0..200 {
            b.anschlag_mit_staerke(0, 1.0);
            for _ in 0..240 {
                let x = b.naechstes();
                assert!(x.is_finite() && x.abs() < 1.0, "entgleist: {x}");
            }
        }
    }

    #[test]
    fn koeffizient_bleibt_endlich() {
        for samples in [0.0f32, 1.0, 1e6] {
            for verhaeltnis in [0.3f32, 0.0001] {
                let k = koeffizient(samples, verhaeltnis);
                assert!(
                    k.is_finite() && (0.0..=1.0).contains(&k),
                    "{samples}/{verhaeltnis}: {k}"
                );
            }
        }
    }
}
