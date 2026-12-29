//! Das geteilte Notenblatt.
//!
//! > Wer eine Note ändert, kopiert ein Muster. Alles andere wird geteilt, und was aus einem Blatt abgeleitet ist,
//! > hängt am Blatt und wird je Inhalt höchstens einmal gerechnet.
//!
//! [`Noten`] verhält sich wie ein `Vec<Note>` (lesen über `Deref`, ändern über `DerefMut`). Eine Kopie teilt das Blatt; erst
//! ein ändernder Zugriff trennt es (`Arc::make_mut`) und wirft dabei alles Abgeleitete weg. Weil jede Ableitung `&self`
//! braucht und jede Änderung `&mut self`, kann eine Ableitung nie zu einem anderen Inhalt gehören als dem, an dem sie hängt.
//! Es gibt darum keinen Schlüssel, der veralten könnte, und keinen Speicher, den jemand aufräumen müsste.

use std::ops::{Deref, DerefMut};
use std::sync::{Arc, Mutex, OnceLock};

use serde::{Deserialize, Deserializer, Serialize, Serializer};

use super::planung::Musterkompilat;
use super::{MusicalTime, Note, ObjectId, Project};

/// Die Noten eines Musters: ein geteiltes, unveränderliches Blatt mit Kopie beim ersten ändernden Zugriff.
#[derive(Clone, Default)]
pub struct Noten(Arc<Blatt>);

#[derive(Default)]
struct Blatt {
    noten: Vec<Note>,
    ableitungen: Ableitungen,
}

/// Jede Zeile wird beim ersten Bedarf gerechnet.
#[derive(Default)]
struct Ableitungen {
    /// Die Notenliste als kompaktes JSON, wie sie in der Projektdatei steht.
    json: OnceLock<Box<str>>,
    befund: OnceLock<Blattbefund>,
    /// Die Plätze der Noten, nach ihrer Kennung geordnet.
    folge: OnceLock<Box<[Folgeglied]>>,
    /// Die letzte Übersetzung dieses Blatts samt dem, wovon sie außer dem Blatt noch abhängt.
    kompilat: Mutex<Option<Arc<Musterkompilat>>>,
}

/// Eine Note in der Kennungsfolge ihres Blatts: der Anfang ihrer Kennung als Zahl ([`kennungskopf`]) und ihr Platz.
pub(super) type Folgeglied = (u64, u32);

/// Die ersten acht Bytes einer Kennung als Zahl, geordnet wie die Zeichenkette: Steht ein Kopf vor einem anderen, dann
/// auch seine Kennung. Nur bei gleichem Kopf entscheidet der volle Vergleich. So ordnet die Kennungstafel der Planung
/// 25 000 Noten, ohne für jeden Vergleich zwei Zeichenketten im Speicher zu suchen.
pub(super) fn kennungskopf(id: &ObjectId) -> u64 {
    let bytes = id.0.as_bytes();
    let mut kopf = [0u8; 8];
    let n = bytes.len().min(kopf.len());
    kopf[..n].copy_from_slice(&bytes[..n]);
    u64::from_be_bytes(kopf)
}

/// Was die Prüfung über ein Blatt für sich allein sagen kann (`projekt/validation.rs`). Was vom übrigen Dokument
/// abhängt — ob die Spuren da sind, ob die Kennungen projektweit eindeutig sind, wie lang das Muster ist —, prüft sie
/// weiter jedes Mal.
#[derive(Debug, Clone, PartialEq)]
pub(super) struct Blattbefund {
    /// Jede Note trägt eine erlaubte Kennung, gültige Zeiten, MIDI-Werte und Wiederholungen.
    pub(super) gueltig: bool,
    /// Der späteste Einsatz; er muss vor dem Musterende liegen.
    pub(super) spaetester: Option<MusicalTime>,
    /// Die Spuren, auf denen Noten stehen, je einmal, in der Folge ihres ersten Vorkommens.
    pub(super) spuren: Vec<ObjectId>,
    /// Ob eine Note Chance oder Runde trägt: Dann braucht das Dokument Version 5.
    pub(super) zufall: bool,
    /// Ob eine Note eine Silbe trägt: Ein älteres Paket verlöre sie, das Dokument hebt seine Version.
    pub(super) silben: bool,
}

impl Clone for Blatt {
    /// Die eine Stelle, an der Noten kopiert werden. Das Abgeleitete bleibt zurück: Der Kopierende will ändern.
    fn clone(&self) -> Self {
        arbeit::zaehle(arbeit::Art::Kopiert, self.noten.len());
        Self {
            noten: self.noten.clone(),
            ableitungen: Ableitungen::default(),
        }
    }
}

impl Noten {
    /// Ob beide dasselbe Blatt halten — nicht nur denselben Inhalt.
    pub(crate) fn teilt(&self, anderes: &Self) -> bool {
        Arc::ptr_eq(&self.0, &anderes.0)
    }

    /// Übernimmt das Blatt von `anderes`, wenn der Inhalt derselbe ist. Ein Dokument, das ein Client als Ganzes
    /// zurückschickt, bringt lauter neue Blätter mit; danach teilt es die unveränderten wieder, samt ihren Ableitungen.
    pub(crate) fn teile_mit(&mut self, anderes: &Self) {
        if !self.teilt(anderes) && self.0.noten == anderes.0.noten {
            self.0 = Arc::clone(&anderes.0);
        }
    }

    /// Die Notenliste als kompaktes JSON — Zeichen für Zeichen, was `serde_json` an ihrer Stelle im Dokument schriebe.
    pub(super) fn json(&self) -> Result<&str, String> {
        let platz = &self.0.ableitungen.json;
        if let Some(text) = platz.get() {
            return Ok(text);
        }
        arbeit::zaehle(arbeit::Art::Geschrieben, self.0.noten.len());
        let text = serde_json::to_string(&self.0.noten)
            .map_err(|e| format!("Noten nicht darstellbar: {e}"))?;
        Ok(platz.get_or_init(|| text.into_boxed_str()))
    }

    pub(super) fn befund(&self) -> &Blattbefund {
        self.0.ableitungen.befund.get_or_init(|| {
            arbeit::zaehle(arbeit::Art::Geprueft, self.0.noten.len());
            let mut spuren: Vec<ObjectId> = Vec::new();
            let mut gueltig = true;
            let mut spaetester: Option<MusicalTime> = None;
            let mut zufall = false;
            let mut silben = false;
            for note in &self.0.noten {
                gueltig &= super::validation::note_fuer_sich(note).is_ok();
                zufall |= note.hat_zufall();
                silben |= note.silbe.is_some();
                spaetester = spaetester.max(Some(note.start));
                // Muster tragen wenige Spuren (höchstens 64 je Sequenzer), und benachbarte Noten meist dieselbe.
                if spuren.last() != Some(&note.track_id) && !spuren.contains(&note.track_id) {
                    spuren.push(note.track_id.clone());
                }
            }
            Blattbefund {
                gueltig,
                spaetester,
                spuren,
                zufall,
                silben,
            }
        })
    }

    /// Die Plätze der Noten, nach ihrer Kennung geordnet: ein fertiger Lauf für die Kennungstafel der Planung.
    pub(super) fn folge(&self) -> &[Folgeglied] {
        self.0.ableitungen.folge.get_or_init(|| {
            let noten = &self.0.noten;
            let mut folge: Vec<Folgeglied> = noten
                .iter()
                .enumerate()
                .map(|(platz, note)| (kennungskopf(&note.id), platz as u32))
                .collect();
            folge.sort_by(|(ka, a), (kb, b)| {
                ka.cmp(kb)
                    .then_with(|| noten[*a as usize].id.cmp(&noten[*b as usize].id))
            });
            folge.into_boxed_slice()
        })
    }

    /// Ein Blatt gehört einem Muster und merkt sich darum eine Übersetzung.
    pub(super) fn kompilat<E>(
        &self,
        passt: impl Fn(&Musterkompilat) -> bool,
        uebersetze: impl FnOnce() -> Result<Musterkompilat, E>,
    ) -> Result<Arc<Musterkompilat>, E> {
        let platz = &self.0.ableitungen.kompilat;
        if let Some(gemerkt) = platz
            .lock()
            .unwrap_or_else(|gift| gift.into_inner())
            .as_ref()
            .filter(|k| passt(k))
        {
            return Ok(Arc::clone(gemerkt));
        }
        arbeit::zaehle(arbeit::Art::Uebersetzt, self.0.noten.len());
        let neu = Arc::new(uebersetze()?);
        *platz.lock().unwrap_or_else(|gift| gift.into_inner()) = Some(Arc::clone(&neu));
        Ok(neu)
    }
}

/// Lässt `neu` jedes Blatt übernehmen, dessen Inhalt das gleichnamige Muster in `alt` schon hält ([`Noten::teile_mit`]).
pub(crate) fn teile_blaetter(alt: &Project, neu: &mut Project) {
    for (platz, muster) in neu.patterns.iter_mut().enumerate() {
        let gleichnamig = alt
            .patterns
            .get(platz)
            .filter(|p| p.id == muster.id)
            .or_else(|| alt.patterns.iter().find(|p| p.id == muster.id));
        if let Some(gleichnamig) = gleichnamig {
            muster.notes.teile_mit(&gleichnamig.notes);
        }
    }
}

impl Deref for Noten {
    type Target = Vec<Note>;
    fn deref(&self) -> &Vec<Note> {
        &self.0.noten
    }
}

impl DerefMut for Noten {
    /// Trennt das Blatt, wenn es geteilt ist, und verwirft das Abgeleitete — auch am ungeteilten Blatt: Wer diesen Griff
    /// nimmt, darf ändern.
    fn deref_mut(&mut self) -> &mut Vec<Note> {
        let blatt = Arc::make_mut(&mut self.0);
        blatt.ableitungen = Ableitungen::default();
        &mut blatt.noten
    }
}

impl PartialEq for Noten {
    fn eq(&self, anderes: &Self) -> bool {
        self.teilt(anderes) || self.0.noten == anderes.0.noten
    }
}

impl PartialEq<Vec<Note>> for Noten {
    fn eq(&self, anderes: &Vec<Note>) -> bool {
        self.0.noten == *anderes
    }
}

impl std::fmt::Debug for Noten {
    fn fmt(&self, f: &mut std::fmt::Formatter<'_>) -> std::fmt::Result {
        self.0.noten.fmt(f)
    }
}

impl From<Vec<Note>> for Noten {
    fn from(noten: Vec<Note>) -> Self {
        Self(Arc::new(Blatt {
            noten,
            ableitungen: Ableitungen::default(),
        }))
    }
}

impl From<Noten> for Vec<Note> {
    fn from(noten: Noten) -> Self {
        Arc::try_unwrap(noten.0).map_or_else(|geteilt| geteilt.noten.clone(), |blatt| blatt.noten)
    }
}

impl FromIterator<Note> for Noten {
    fn from_iter<T: IntoIterator<Item = Note>>(noten: T) -> Self {
        noten.into_iter().collect::<Vec<Note>>().into()
    }
}

impl IntoIterator for Noten {
    type Item = Note;
    type IntoIter = std::vec::IntoIter<Note>;
    fn into_iter(self) -> Self::IntoIter {
        Vec::from(self).into_iter()
    }
}

impl<'a> IntoIterator for &'a Noten {
    type Item = &'a Note;
    type IntoIter = std::slice::Iter<'a, Note>;
    fn into_iter(self) -> Self::IntoIter {
        self.0.noten.iter()
    }
}

impl<'a> IntoIterator for &'a mut Noten {
    type Item = &'a mut Note;
    type IntoIter = std::slice::IterMut<'a, Note>;
    fn into_iter(self) -> Self::IntoIter {
        self.iter_mut()
    }
}

impl Serialize for Noten {
    fn serialize<S: Serializer>(&self, schreiber: S) -> Result<S::Ok, S::Error> {
        self.0.noten.serialize(schreiber)
    }
}

impl<'de> Deserialize<'de> for Noten {
    fn deserialize<D: Deserializer<'de>>(leser: D) -> Result<Self, D::Error> {
        Vec::<Note>::deserialize(leser).map(Self::from)
    }
}

/// Zählt, wie viele Noten eine Tat wirklich angefasst hat. Die Regel „nur das Geänderte“ wird damit am Aufwand geprüft
/// und nicht an der Uhr. Nur im Testbau; je Faden, damit parallele Tests einander nicht mitzählen.
pub(crate) mod arbeit {
    #[derive(Debug, Clone, Copy, PartialEq, Eq)]
    pub(crate) enum Art {
        Kopiert,
        Geschrieben,
        Geprueft,
        Uebersetzt,
    }

    #[cfg(not(test))]
    pub(super) fn zaehle(_art: Art, _noten: usize) {}

    #[cfg(test)]
    pub(super) use zaehler::zaehle;
    #[cfg(test)]
    pub(crate) use zaehler::{Stand, stand};

    #[cfg(test)]
    mod zaehler {
        use super::Art;
        use std::cell::Cell;

        #[derive(Debug, Clone, Copy, Default, PartialEq, Eq)]
        pub(crate) struct Stand {
            pub(crate) kopiert: usize,
            pub(crate) geschrieben: usize,
            pub(crate) geprueft: usize,
            pub(crate) uebersetzt: usize,
        }

        impl Stand {
            pub(crate) fn seit(self, vorher: Self) -> Self {
                Self {
                    kopiert: self.kopiert - vorher.kopiert,
                    geschrieben: self.geschrieben - vorher.geschrieben,
                    geprueft: self.geprueft - vorher.geprueft,
                    uebersetzt: self.uebersetzt - vorher.uebersetzt,
                }
            }
        }

        thread_local! {
            static STAND: Cell<Stand> = const { Cell::new(Stand {
                kopiert: 0,
                geschrieben: 0,
                geprueft: 0,
                uebersetzt: 0,
            }) };
        }

        pub(crate) fn stand() -> Stand {
            STAND.get()
        }

        pub(crate) fn zaehle(art: Art, noten: usize) {
            let mut s = STAND.get();
            match art {
                Art::Kopiert => s.kopiert += noten,
                Art::Geschrieben => s.geschrieben += noten,
                Art::Geprueft => s.geprueft += noten,
                Art::Uebersetzt => s.uebersetzt += noten,
            }
            STAND.set(s);
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::NoteMode;

    fn note(i: usize) -> Note {
        Note {
            id: ObjectId(format!("n{i}")),
            track_id: ObjectId(format!("s{}", i % 3)),
            start: MusicalTime::ticks(i as i64 * 240),
            duration: MusicalTime::ticks(120),
            pitch: 40 + (i % 40) as u8,
            velocity: 100,
            release_velocity: 0,
            mode: NoteMode::Gate,
            ratchet: 1,
            original_start: None,
            ratchet_shape: None,
            flam: None,
            chance: None,
            runde: None,
            silbe: None,
        }
    }

    /// Die Regel selbst: Kopieren teilt, Lesen teilt, erst der ändernde Griff kopiert — und nur dieses eine Blatt. Das
    /// Abgeleitete gehört danach dem neuen Inhalt. Kontrolle: Das alte Blatt behält Inhalt und Text.
    #[test]
    fn geteilt_bis_zur_ersten_aenderung() {
        let a: Noten = (0..100).map(note).collect();
        let text = a.json().unwrap().to_string();
        assert_eq!(text, serde_json::to_string(&a).unwrap());
        let vorher = arbeit::stand();
        let mut b = a.clone();
        assert!(b.teilt(&a), "eine Kopie teilt das Blatt");
        assert_eq!(b.len(), 100, "lesen trennt nicht");
        assert!(b.teilt(&a));
        assert_eq!(b, a);
        assert_eq!(
            arbeit::stand().seit(vorher),
            arbeit::Stand::default(),
            "teilen und lesen kosten keine Note"
        );
        b[7].pitch = 99;
        assert!(!b.teilt(&a), "die Änderung trennt");
        assert_eq!(arbeit::stand().seit(vorher).kopiert, 100, "genau ein Blatt");
        b[8].pitch = 98;
        assert_eq!(
            arbeit::stand().seit(vorher).kopiert,
            100,
            "das eigene Blatt wird nicht noch einmal kopiert"
        );
        assert_ne!(b, a);
        assert_eq!(a.json().unwrap(), text, "Kontrolle: das alte Blatt steht");
        assert_eq!(
            b.json().unwrap(),
            serde_json::to_string(&b).unwrap(),
            "der Text gehört dem neuen Inhalt"
        );
        assert_ne!(b.json().unwrap(), text);
    }

    #[test]
    fn aenderung_am_eigenen_blatt_verwirft_das_abgeleitete() {
        let mut a: Noten = (0..20).map(note).collect();
        assert!(a.befund().gueltig);
        assert_eq!(a.befund().spaetester, Some(MusicalTime::ticks(19 * 240)));
        assert_eq!(a.befund().spuren.len(), 3);
        let folge: Vec<u32> = a.folge().iter().map(|(_, platz)| *platz).collect();
        assert!(
            folge
                .windows(2)
                .all(|p| a[p[0] as usize].id < a[p[1] as usize].id),
            "nach Kennung geordnet: {folge:?}"
        );
        assert_ne!(
            folge,
            (0..20).collect::<Vec<u32>>(),
            "Kontrolle: n10 steht vor n2, die Folge ist nicht die Notenfolge"
        );
        a[3].velocity = 0;
        assert!(!a.befund().gueltig, "der Befund gehört dem neuen Inhalt");
        a[3].velocity = 90;
        a.push(note(500));
        assert!(a.befund().gueltig);
        assert_eq!(a.befund().spaetester, Some(MusicalTime::ticks(500 * 240)));
        assert_eq!(a.folge().len(), 21);
    }

    /// Der Kopf ordnet wie die Kennung selbst — auch bei kurzen, langen und verwandten Kennungen und bei Umlauten; wo er
    /// gleich ist, entscheidet der volle Vergleich. Kontrolle: Es gibt Paare mit gleichem Kopf, er allein genügt nicht.
    #[test]
    fn kennungskopf_ordnet_wie_die_kennung() {
        let ids = [
            "",
            "a",
            "ab",
            "n1",
            "n10",
            "n2",
            "note:a",
            "note:abc",
            "note:abd",
            "note:abcd",
            "note:abce",
            "ä",
            "zz",
            "note:abc\u{1}",
            "z\u{1}",
        ]
        .map(|s| ObjectId(s.into()));
        let mut gleiche_koepfe = 0;
        for a in &ids {
            for b in &ids {
                let (ka, kb) = (kennungskopf(a), kennungskopf(b));
                assert_eq!(
                    ka.cmp(&kb).then_with(|| a.cmp(b)),
                    a.cmp(b),
                    "{a:?} gegen {b:?}"
                );
                gleiche_koepfe += usize::from(ka == kb && a != b);
            }
        }
        assert!(gleiche_koepfe > 0, "Kontrolle: gleiche Köpfe kommen vor");
    }

    /// Ein zurückgeschicktes Dokument teilt gleiche Blätter wieder; ein anderes bleibt für sich.
    #[test]
    fn gleiche_blaetter_werden_wieder_geteilt() {
        let a: Noten = (0..10).map(note).collect();
        let mut gleich: Noten = serde_json::from_str(a.json().unwrap()).unwrap();
        assert!(!gleich.teilt(&a), "gelesen: ein neues Blatt");
        assert_eq!(gleich, a);
        gleich.teile_mit(&a);
        assert!(gleich.teilt(&a));
        let mut anders: Noten = (0..11).map(note).collect();
        anders.teile_mit(&a);
        assert!(!anders.teilt(&a), "Kontrolle: anderer Inhalt bleibt");
        assert_eq!(anders.len(), 11);
    }
}
