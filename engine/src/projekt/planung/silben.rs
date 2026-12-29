//! Welche Silbe eine Note singt, ohne dass jede sie selbst nennen muss.
//!
//! Trägt auf einer Spur keine Note eine Silbe, entscheidet das Gerät wie ohne dieses Feld. Sonst singt eine Note ohne eigene
//! Silbe die der Nachbarin, die höchstens [`EIN_ANSCHLAG`] neben ihr beginnt: Ein Akkord unter der Melodie singt dasselbe
//! Wort. Steht dort keine, gilt die letzte davor, und vor der ersten die erste. Die Oberfläche rechnet dasselbe
//! (`ui/js/noten-silbe.js`); beide stehen gegen dieselbe Tafel.

use super::zeitindex::units;
use crate::projekt::{MusicalTime, Note, Noten, ObjectId};

/// So nah beieinander (Ticks) ist es ein Anschlag; derselbe Wert wie in `ui/js/noten-silbe.js`.
const EIN_ANSCHLAG: i64 = 40;

/// Die Silben eines Blatts: je Spur ihre Einsätze in der Folge der Zeit, jeder einmal. Leer, wenn keine Note eine trägt.
pub(super) struct Silbenreihe<'a>(Vec<(&'a ObjectId, Vec<(i128, u8)>)>);

impl<'a> Silbenreihe<'a> {
    pub(super) fn von(noten: &'a Noten) -> Self {
        let mut spuren: Vec<(&ObjectId, Vec<(i128, u8)>)> = Vec::new();
        if noten.befund().silben {
            for note in noten.iter() {
                let Some(silbe) = note.silbe else { continue };
                let einsatz = (units(note.start), silbe);
                match spuren.iter_mut().find(|(id, _)| *id == &note.track_id) {
                    Some((_, reihe)) => reihe.push(einsatz),
                    None => spuren.push((&note.track_id, vec![einsatz])),
                }
            }
            for (_, reihe) in &mut spuren {
                reihe.sort_unstable();
                reihe.dedup_by_key(|(start, _)| *start);
            }
        }
        Self(spuren)
    }

    /// Die Silbe dieser Note, ab 1; 0: Das Gerät entscheidet.
    pub(super) fn fuer(&self, note: &Note) -> u8 {
        if let Some(silbe) = note.silbe {
            return silbe;
        }
        let Some((_, reihe)) = self.0.iter().find(|(id, _)| *id == &note.track_id) else {
            return 0;
        };
        let start = units(note.start);
        let dahinter = reihe.partition_point(|(t, _)| *t <= start);
        let davor = dahinter.checked_sub(1).and_then(|i| reihe.get(i));
        let danach = reihe.get(dahinter);
        let nah = units(MusicalTime::ticks(EIN_ANSCHLAG));
        match (davor, danach) {
            (Some((a, _)), Some((b, silbe))) if b - start <= nah && b - start < start - a => *silbe,
            (Some((_, silbe)), _) | (None, Some((_, silbe))) => *silbe,
            (None, None) => 0,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::NoteMode;

    fn note(spur: &str, tick: i64, silbe: Option<u8>) -> Note {
        Note {
            id: ObjectId(format!("note:{spur}-{tick}-{silbe:?}")),
            track_id: ObjectId(spur.into()),
            start: MusicalTime::ticks(tick),
            duration: MusicalTime::ticks(240),
            pitch: 60,
            velocity: 100,
            release_velocity: 64,
            mode: NoteMode::Gate,
            ratchet: 1,
            original_start: None,
            ratchet_shape: None,
            flam: None,
            chance: None,
            runde: None,
            silbe,
        }
    }

    fn silben(noten: &[(&str, i64, u8)]) -> Vec<u8> {
        let noten = noten
            .iter()
            .map(|&(spur, tick, silbe)| note(spur, tick, (silbe > 0).then_some(silbe)));
        let blatt: Noten = noten.collect();
        let reihe = Silbenreihe::von(&blatt);
        blatt.iter().map(|n| reihe.fuer(n)).collect()
    }

    #[test]
    fn die_tafel_der_oberflaeche() {
        let tafel = [
            // Vor der ersten gilt die erste. Der Akkord unter der Melodie singt dasselbe Wort, auch 30 Ticks später gestrichen.
            ("a", 0, 0, 3),
            ("a", 480, 3, 3),
            ("a", 480, 0, 3),
            ("a", 510, 0, 3),
            // 41 Ticks vor der nächsten noch das alte Wort, 35 davor schon das neue; danach klingt es weiter.
            ("a", 919, 0, 3),
            ("a", 925, 0, 4),
            ("a", 960, 4, 4),
            ("a", 3_000, 0, 4),
            // Eine Spur ohne Silben überlässt es dem Gerät.
            ("b", 960, 0, 0),
            // Zwei Silben auf einmal: Für die übrigen zählt die kleinere.
            ("c", 100, 9, 9),
            ("c", 100, 2, 2),
            ("c", 120, 0, 2),
            // Zwischen zwei nahen gilt die nähere.
            ("d", 0, 1, 1),
            ("d", 20, 0, 5),
            ("d", 30, 5, 5),
        ];
        let noten = tafel.map(|(spur, tick, silbe, _)| (spur, tick, silbe));
        assert_eq!(silben(&noten), tafel.map(|t| t.3));
    }

    #[test]
    fn ohne_silben_bleibt_alles_beim_regler() {
        assert_eq!(silben(&[("a", 0, 0), ("a", 480, 0)]), [0, 0]);
        let blatt: Noten = [note("a", 0, None)].into_iter().collect();
        assert!(Silbenreihe::von(&blatt).0.is_empty());
    }
}
