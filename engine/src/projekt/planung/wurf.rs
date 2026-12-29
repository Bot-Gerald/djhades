//! Der Wurf einer Note: in welchen Runden sie klingt.
//!
//! Es läuft kein Zufallsgenerator mit. Ob eine Note klingt, folgt allein aus der Saat ihres Musters, ihrer Kennung, der
//! Runde und ihrer Chance: Dieselbe Runde klingt live, in der Datei und nach einem Sprung gleich, und eine Note nebenan
//! ändert keinen anderen Wurf. Die Oberfläche rechnet dasselbe (`ui/js/noten-wurf.js`); beide stehen gegen dieselbe
//! Tafel.
//!
//! Die Runde ist das wievielte Mal ein Muster in seinem Lauf dran ist, ab null.

use std::num::NonZeroU8;

use super::compiler::UnframedEvent;
use crate::projekt::{Note, ObjectId};

// Drei ungerade Vielfache, damit Saat, Runde und Kennung einander nicht aufheben.
const JE_SAAT: u32 = 0x9E37_79B1;
const JE_RUNDE: u32 = 0x85EB_CA77;
const JE_NOTE: u32 = 0xC2B2_AE3D;

/// Was an einem Ereignis hängt, über das gewürfelt wird. 16 Bytes, auch als `Option`: Jedes Ereignis des Plans trägt den
/// Platz mit.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(super) struct Wurf {
    /// Saat und Kennung, schon verrechnet; je Runde bleibt eine Multiplikation.
    kern: u32,
    /// Das wievielte Vorkommen des Musters in einem Durchlauf der Folge, ab null.
    vorkommen: u32,
    /// Wie oft das Muster in einem Durchlauf der Folge steht.
    je_durchlauf: u32,
    /// In Prozent; 100 klingt immer.
    chance: u8,
    a: u8,
    b: NonZeroU8,
}

impl Wurf {
    /// `None` für eine Note, die in jeder Runde klingt. Die Saat steht am Muster und kommt mit [`Self::gesaet`] dazu.
    pub(super) fn von(note: &Note) -> Option<Self> {
        if !note.hat_zufall() {
            return None;
        }
        let (a, b) = note.runde.map_or((1, 1), |r| (r.a, r.b));
        Some(Self {
            kern: kennungszahl(&note.id).wrapping_mul(JE_NOTE),
            vorkommen: 0,
            je_durchlauf: 1,
            chance: note.chance.unwrap_or(100),
            a,
            b: NonZeroU8::new(b).unwrap_or(NonZeroU8::MIN),
        })
    }

    /// `groove.seed` des Musters. Gewürfelt wird mit den unteren 32 Bit; mehr hält eine Zahl in JavaScript nicht sicher.
    pub(super) fn gesaet(self, saat: u64) -> Self {
        Self {
            kern: self.kern ^ (saat as u32).wrapping_mul(JE_SAAT),
            ..self
        }
    }

    /// Legt den Wurf an eine Stelle der Folge.
    pub(super) fn gelegt(self, vorkommen: u32, je_durchlauf: u32) -> Self {
        Self {
            vorkommen,
            je_durchlauf,
            ..self
        }
    }

    /// Ob die Note im `durchlauf`-ten Durchlauf der Folge klingt, ab null.
    pub(super) fn trifft(&self, durchlauf: u32) -> bool {
        let runde = durchlauf
            .wrapping_mul(self.je_durchlauf)
            .wrapping_add(self.vorkommen);
        if runde % u32::from(self.b.get()) + 1 != u32::from(self.a) {
            return false;
        }
        // Ganzzahlig, damit die Oberfläche auf dasselbe Ergebnis kommt: Beide Seiten passen exakt in ein f64.
        let zahl = mische(self.kern ^ runde.wrapping_mul(JE_RUNDE));
        u64::from(zahl) * 100 < (u64::from(self.chance) << 32)
    }
}

/// Eine Kennung besteht aus ASCII (`ObjectId::valid`), ein Zeichen ist also ein Byte.
fn kennungszahl(id: &ObjectId) -> u32 {
    id.0.bytes().fold(0x811C_9DC5, |h: u32, b| {
        (h ^ u32::from(b)).wrapping_mul(0x0100_0193)
    })
}

/// Verrührt eine Zahl, bis jedes Bit des Ergebnisses an jedem der Eingabe hängt.
fn mische(mut z: u32) -> u32 {
    z ^= z >> 15;
    z = z.wrapping_mul(0x2C1B_3C6D);
    z ^= z >> 12;
    z = z.wrapping_mul(0x297A_2D39);
    z ^ (z >> 15)
}

/// Zählt, das wievielte Mal ein Muster der Folge dran ist.
pub(super) struct Rundenzaehler<'a> {
    /// Muster, bisherige Vorkommen und Vorkommen je Durchlauf. Eine Folge hat wenige Muster.
    muster: Vec<(&'a ObjectId, u32, u32)>,
}

impl<'a> Rundenzaehler<'a> {
    /// `folge` ist ein Durchlauf: jedes Glied mit seinen Wiederholungen.
    pub(super) fn neu(folge: impl Iterator<Item = (&'a ObjectId, u32)>) -> Self {
        let mut muster: Vec<(&ObjectId, u32, u32)> = Vec::new();
        for (id, wiederholungen) in folge {
            match muster.iter_mut().find(|(da, ..)| *da == id) {
                Some((_, _, je)) => *je = je.saturating_add(wiederholungen),
                None => muster.push((id, 0, wiederholungen)),
            }
        }
        Self { muster }
    }

    /// Das nächste Vorkommen von `id`, ab null, und wie oft das Muster je Durchlauf steht.
    pub(super) fn naechste(&mut self, id: &ObjectId) -> (u32, u32) {
        self.muster
            .iter_mut()
            .find(|(da, ..)| *da == id)
            .map_or((0, 1), |(_, gezaehlt, je)| {
                let nummer = *gezaehlt;
                *gezaehlt = nummer.wrapping_add(1);
                (nummer, *je)
            })
    }
}

/// Entscheidet die Würfe eines Fensters, dessen Runde beim Übersetzen feststeht — in einer Datei, beim Vorhören und im
/// Arrangement, wo keine Schleife mehr läuft. Danach steht im Plan nur, was klingt.
pub(super) fn entscheiden(events: &mut Vec<UnframedEvent>, ab: usize, runde: u32) {
    if events[ab..].iter().all(|e| e.template.wurf.is_none()) {
        return;
    }
    let fenster = events.split_off(ab);
    events.extend(fenster.into_iter().filter_map(|mut event| {
        let klingt = event
            .template
            .wurf
            .take()
            .is_none_or(|wurf| wurf.gelegt(runde, 0).trifft(0));
        klingt.then_some(event)
    }));
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::{MusicalTime, NoteMode, Rundenwahl};

    fn note(id: &str, chance: Option<u8>, runde: Option<Rundenwahl>) -> Note {
        Note {
            id: ObjectId(id.into()),
            track_id: ObjectId("spur".into()),
            start: MusicalTime::ZERO,
            duration: MusicalTime::ticks(240),
            pitch: 36,
            velocity: 100,
            release_velocity: 0,
            mode: NoteMode::Gate,
            ratchet: 1,
            original_start: None,
            ratchet_shape: None,
            flam: None,
            chance,
            runde,
            silbe: None,
        }
    }

    /// Die ersten 16 Runden als Zeichen: `x` klingt, `.` fällt aus.
    fn bild(note: &Note, saat: u64) -> String {
        let wurf = Wurf::von(note).unwrap().gesaet(saat);
        (0..16)
            .map(|runde| if wurf.trifft(runde) { 'x' } else { '.' })
            .collect()
    }

    /// Kennung, Saat, Chance, Runde `a` von `b` (0: keine), und was in den ersten 16 Runden klingt.
    type Zeile = (&'static str, u64, u8, (u8, u8), &'static str);
    const TAFEL: [Zeile; 7] = [
        ("note:1:0:0", 0, 50, (0, 0), "xx.xx..xxx..xx.."),
        ("note:1:0:0", 1, 50, (0, 0), "x.......xxxxxx.."),
        ("note:1:0:1", 1, 25, (0, 0), "..x.....x......x"),
        (
            "seq-note:3f2a-b7",
            4_294_967_295,
            75,
            (0, 0),
            "xxxxxxxxxx.x.xxx",
        ),
        ("n", 7, 100, (2, 4), ".x...x...x...x.."),
        ("a-Z_0:./n", 12_345, 60, (1, 2), "x.x.......x.x..."),
        ("note:7", 4_294_967_297, 90, (3, 8), "..x.......x....."),
    ];

    #[test]
    fn die_tafel_der_oberflaeche() {
        for (id, saat, chance, runde, soll) in TAFEL {
            let runde = (runde.1 > 0).then_some(Rundenwahl {
                a: runde.0,
                b: runde.1,
            });
            let n = note(id, (chance < 100).then_some(chance), runde);
            assert_eq!(bild(&n, saat), soll, "{id} mit Saat {saat}");
        }
    }

    #[test]
    fn die_chance_stimmt_ueber_viele_noten_und_runden() {
        for chance in [1u8, 25, 50, 75, 99] {
            let mut treffer = 0u32;
            for i in 0..500 {
                let wurf = Wurf::von(&note(&format!("note:{i}"), Some(chance), None)).unwrap();
                treffer += (0..256).filter(|&runde| wurf.trifft(runde)).count() as u32;
            }
            let anteil = f64::from(treffer) / (500.0 * 256.0) * 100.0;
            assert!(
                (anteil - f64::from(chance)).abs() < 0.6,
                "{chance} %: {anteil:.2} %"
            );
        }
    }

    /// „2 von 4“ in einer Kette, in der das Muster dreimal steht: Gezählt wird das Muster, nicht der Durchlauf.
    #[test]
    fn die_runde_zaehlt_das_muster_und_nicht_den_durchlauf() {
        let (a, b) = (ObjectId("a".into()), ObjectId("b".into()));
        let mut zaehler = Rundenzaehler::neu([(&a, 2), (&b, 1), (&a, 1)].into_iter());
        let plaetze = [&a, &a, &b, &a].map(|id| zaehler.naechste(id));
        assert_eq!(plaetze, [(0, 3), (1, 3), (0, 1), (2, 3)]);

        let wurf = Wurf::von(&note("n", None, Some(Rundenwahl { a: 2, b: 4 }))).unwrap();
        let klingt: Vec<bool> = (0..4)
            .flat_map(|durchlauf| (0..3).map(move |v| wurf.gelegt(v, 3).trifft(durchlauf)))
            .collect();
        let soll: Vec<bool> = (0..12).map(|runde| runde % 4 == 1).collect();
        assert_eq!(klingt, soll);
    }

    #[test]
    fn eine_andere_saat_wuerfelt_anders_und_die_untere_haelfte_zaehlt() {
        let n = note("note:7", Some(50), None);
        assert_ne!(bild(&n, 0), bild(&n, 1));
        assert_eq!(bild(&n, 1), bild(&n, 1 | (1 << 40)));
    }
}
