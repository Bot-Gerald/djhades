//! Der Text einer Projektdatei aus geteilten Notenblättern.
//!
//! Die Datei bleibt Zeichen für Zeichen, was `serde_json::to_string` aus dem Projekt macht. Nur gerechnet wird sie
//! anders: Den Text jedes Notenblatts hält das Blatt ([`super::Noten`]); neu dargestellt wird allein das Gerippe — das
//! Dokument mit leeren Notenlisten —, und die Notentexte werden an ihre Stellen gesetzt.
//!
//! Das Gerippe hat einen zweiten Zweck: Es lässt sich nach jedem Schreiben billig gegenlesen
//! ([`Projekttext::gegenlesen`]). Ist es gegengelesen, ist bewiesen, dass die Datei ladbar ist und dass ein Laden genau
//! dieses Modell ergibt.

use serde::Serialize;

use super::{Noten, Pattern, Project, migration};

#[derive(Debug)]
pub(super) struct Projekttext {
    pub(super) text: String,
    gerippe: String,
}

impl Projekttext {
    /// Alle Felder stehen hier einzeln, und der Compiler wacht darüber: Projekt und Muster werden vollständig zerlegt.
    pub(super) fn neu(projekt: &Project) -> Result<Self, String> {
        let Project {
            schema,
            schema_version,
            id,
            name,
            edit_revision,
            ppq,
            tempo,
            meters,
            decks,
            global_sequencer,
            sources,
            tracks,
            patterns,
            clips,
            arrangements,
            root_arrangement_id,
            routes,
            automation,
            mixer,
            sync,
            master,
            device_preferences,
            analyses,
            legacy,
            extensions,
        } = projekt;
        let mut z = Zeichner::default();
        z.feld("schema", schema)?;
        z.feld("schemaVersion", schema_version)?;
        z.feld("id", id)?;
        z.feld("name", name)?;
        z.feld("editRevision", edit_revision)?;
        z.feld("ppq", ppq)?;
        z.feld("tempo", tempo)?;
        z.feld("meters", meters)?;
        z.feld("decks", decks)?;
        z.feld("globalSequencer", global_sequencer)?;
        z.feld("sources", sources)?;
        z.feld("tracks", tracks)?;
        z.schluessel("patterns");
        z.roh(b"[");
        // Wo im Gerippe eine leere Notenliste steht, und der Text, der dort hingehört.
        let mut stellen: Vec<(usize, &str)> = Vec::with_capacity(patterns.len());
        for (i, muster) in patterns.iter().enumerate() {
            let Pattern {
                id,
                name,
                owner_id,
                length,
                notes,
                groove,
                automation_ids,
                tempo_bpm,
            } = muster;
            z.roh(if i == 0 { &b"{"[..] } else { &b",{"[..] });
            z.erstes = true;
            z.feld("id", id)?;
            z.feld("name", name)?;
            z.feld("ownerId", owner_id)?;
            z.feld("length", length)?;
            z.schluessel("notes");
            stellen.push((z.aus.len(), notes.json()?));
            z.roh(LEERE_LISTE);
            z.feld("groove", groove)?;
            z.feld("automationIds", automation_ids)?;
            if let Some(bpm) = tempo_bpm {
                z.feld("tempoBpm", bpm)?;
            }
            z.roh(b"}");
        }
        z.roh(b"]");
        z.erstes = false;
        z.feld("clips", clips)?;
        z.feld("arrangements", arrangements)?;
        z.feld("rootArrangementId", root_arrangement_id)?;
        z.feld("routes", routes)?;
        z.feld("automation", automation)?;
        z.feld("mixer", mixer)?;
        z.feld("sync", sync)?;
        z.feld("master", master)?;
        z.feld("devicePreferences", device_preferences)?;
        z.feld("analyses", analyses)?;
        z.feld("legacy", legacy)?;
        z.feld("extensions", extensions)?;
        z.roh(b"}");
        let gerippe = String::from_utf8(z.aus)
            .map_err(|e| format!("Projekt nicht als Text darstellbar: {e}"))?;

        let noten: usize = stellen.iter().map(|(_, text)| text.len()).sum();
        let mut text = String::with_capacity(gerippe.len() + noten);
        let mut ab = 0;
        for (stelle, blatt) in stellen {
            text.push_str(&gerippe[ab..stelle]);
            text.push_str(blatt);
            ab = stelle + LEERE_LISTE.len();
        }
        text.push_str(&gerippe[ab..]);
        Ok(Self { text, gerippe })
    }

    /// Liest das Gerippe zurück, wie ein Laden der Datei es täte, und vergleicht es mit dem Projekt, aus dem es stammt.
    ///
    /// `Err`: Die Datei wäre nicht ladbar — sie darf nicht geschrieben werden. `Ok(false)`: ladbar, aber das Laden
    /// ergäbe ein anderes Modell (es hebt zum Beispiel eine alte Musterbank); geschrieben werden darf sie, nur gilt das
    /// Modell im Speicher dann nicht als das der Datei.
    pub(super) fn gegenlesen(&self, projekt: &Project) -> Result<bool, String> {
        let gelesen = migration::geschriebenes_lesen(&self.gerippe).map_err(|e| {
            format!("Projekt nicht geschrieben: Es ließe sich nicht wieder laden ({e})")
        })?;
        let mut ohne_noten = projekt.clone();
        for muster in &mut ohne_noten.patterns {
            muster.notes = Noten::default();
        }
        Ok(gelesen == ohne_noten)
    }
}

const LEERE_LISTE: &[u8] = b"[]";

/// Schreibt Felder eines Objekts hintereinander. Die Namen sind feste Bezeichner ohne Sonderzeichen und brauchen keine
/// Maskierung.
struct Zeichner {
    aus: Vec<u8>,
    erstes: bool,
}

impl Default for Zeichner {
    fn default() -> Self {
        let mut aus = Vec::with_capacity(64 * 1024);
        aus.push(b'{');
        Self { aus, erstes: true }
    }
}

impl Zeichner {
    fn roh(&mut self, zeichen: &[u8]) {
        self.aus.extend_from_slice(zeichen);
    }

    fn schluessel(&mut self, name: &str) {
        if !std::mem::take(&mut self.erstes) {
            self.aus.push(b',');
        }
        self.aus.push(b'"');
        self.roh(name.as_bytes());
        self.roh(b"\":");
    }

    fn feld<T: Serialize + ?Sized>(&mut self, name: &str, wert: &T) -> Result<(), String> {
        self.schluessel(name);
        serde_json::to_writer(&mut self.aus, wert)
            .map_err(|e| format!("Projekt nicht darstellbar ({name}): {e}"))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::notenblatt::arbeit;
    use crate::projekt::{Flam, MusicalTime, Note, NoteMode, ObjectId, RatchetShape, Rundenwahl};
    use serde_json::json;

    fn sequenzerprojekt() -> Project {
        let mut alle = vec![vec![vec![false; 16]; 4]; 8];
        for (m, muster) in alle.iter_mut().enumerate() {
            for (s, spur) in muster.iter_mut().enumerate() {
                for (schritt, an) in spur.iter_mut().enumerate() {
                    *an = (schritt + m + s) % 3 == 0;
                }
            }
        }
        migration::migrate(
            &json!({"sequenzer":{"stimmen":4,"bpm":134.5,"musterAlle":alle}}),
            "projekttext \"mit\" Zeichen \u{1f3b5} und \\",
        )
        .unwrap()
    }

    /// Der zusammengesetzte Text ist der von `serde_json`, Zeichen für Zeichen — mit vollen, leeren und gar keinen
    /// Mustern, mit Sonderzeichen im Namen. Kontrolle: Das Gerippe allein ist ein anderer, kürzerer Text.
    #[test]
    fn zeichen_fuer_zeichen_wie_serde() {
        let voll = sequenzerprojekt();
        let mut gemischt = voll.clone();
        gemischt.patterns[0].notes = Noten::default();
        gemischt.patterns[7].notes = Noten::default();
        let ohne = Project::with_id(ObjectId("leer".into()), "ohne Muster".into());
        for p in [&voll, &gemischt, &ohne] {
            let t = Projekttext::neu(p).unwrap();
            assert_eq!(t.text, serde_json::to_string(p).unwrap());
            assert_eq!(t.gegenlesen(p), Ok(true), "{}", p.name);
        }
        let t = Projekttext::neu(&voll).unwrap();
        assert!(t.gerippe.len() < t.text.len(), "Kontrolle: das Gerippe");
    }

    #[test]
    fn notentexte_lesen_sich_wie_geschrieben() {
        let zeiten = [
            MusicalTime::ZERO,
            MusicalTime {
                tick: 1,
                sub_tick: u32::MAX,
            },
            MusicalTime {
                tick: i64::MAX,
                sub_tick: 0,
            },
            MusicalTime {
                tick: i64::MIN,
                sub_tick: 7,
            },
        ];
        let mut noten = Vec::new();
        for (i, start) in zeiten.into_iter().enumerate() {
            for (j, ursprung) in [None, Some(start)].into_iter().enumerate() {
                noten.push(Note {
                    id: ObjectId(format!("a-Z_0:./n{i}.{j}")),
                    track_id: ObjectId("spur:s1/x".into()),
                    start,
                    duration: zeiten[(i + 1) % 4],
                    pitch: [0, 127, 255, 60][i],
                    velocity: [1, 127, 255, 0][i],
                    release_velocity: [0, 255, 64, 1][i],
                    mode: if j == 0 {
                        NoteMode::Gate
                    } else {
                        NoteMode::OneShot
                    },
                    ratchet: [1, 4, 255, 0][i],
                    original_start: ursprung,
                    ratchet_shape: (j == 1).then_some(RatchetShape::Falling),
                    flam: (i == 1).then_some(Flam { strokes: 3, ms: 22 }),
                    chance: [None, Some(1), Some(99), Some(255)][i],
                    runde: (i + j > 2).then_some(Rundenwahl { a: 2, b: 4 }),
                    silbe: (i == 2).then_some(7),
                });
            }
        }
        let blatt = Noten::from(noten);
        let gelesen: Noten = serde_json::from_str(blatt.json().unwrap()).unwrap();
        assert_eq!(gelesen, blatt);
    }

    /// Eine geänderte Note stellt nur ihr Muster neu dar. Kontrolle: Der erste Text stellt alle dar.
    #[test]
    fn nur_das_geaenderte_muster_wird_neu_dargestellt() {
        let mut p = sequenzerprojekt();
        let alle: usize = p.patterns.iter().map(|m| m.notes.len()).sum();
        let vorher = arbeit::stand();
        Projekttext::neu(&p).unwrap();
        assert_eq!(arbeit::stand().seit(vorher).geschrieben, alle, "Kontrolle");
        p.patterns[3].notes[0].velocity = 17;
        let vorher = arbeit::stand();
        let t = Projekttext::neu(&p).unwrap();
        assert_eq!(
            arbeit::stand().seit(vorher).geschrieben,
            p.patterns[3].notes.len()
        );
        assert_eq!(t.text, serde_json::to_string(&p).unwrap());
    }

    #[test]
    fn gegenlesen_findet_unlesbares_und_umgebautes() {
        let mut p = sequenzerprojekt();
        p.tracks[0].height = f64::NAN;
        let grund = Projekttext::neu(&p).unwrap().gegenlesen(&p).unwrap_err();
        assert!(grund.contains("nicht wieder laden"), "{grund}");

        let mut p = sequenzerprojekt();
        p.extensions.insert(
            "seqArbeitsplatz".into(),
            json!({"musterbank":[{"id":"bank:1"}]}),
        );
        assert_eq!(Projekttext::neu(&p).unwrap().gegenlesen(&p), Ok(false));
        let geladen = migration::decode(&Projekttext::neu(&p).unwrap().text, "bank").unwrap();
        assert_ne!(geladen, p, "Kontrolle: das Laden baut es um");
        assert_eq!(
            Projekttext::neu(&geladen).unwrap().gegenlesen(&geladen),
            Ok(true)
        );
    }
}
