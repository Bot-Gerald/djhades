use std::fs::OpenOptions;
use std::io::{Read, Seek, SeekFrom, Write};
use std::path::Path;
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::{Deserialize, Serialize};

use super::AppState;
use crate::projekt::{MusicalTime, ObjectId, Project, TrackContent};
use crate::ressourcen::{Bedarf, Jobklasse};

const CHUNK: &[u8; 4] = b"hdsq";
const MAX_BYTES: u64 = 256 * 1024;

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Herkunft {
    v: u8,
    projekt: String,
    projekt_id: ObjectId,
    revision: String,
    edit_revision: u64,
    adresse: String,
    ppq: u32,
    bpm: f64,
    laenge: MusicalTime,
    folge: Vec<Glied>,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
struct Glied {
    muster: ObjectId,
    laenge: MusicalTime,
    wiederholungen: u32,
    spuren: Vec<ObjectId>,
}

/// So viele Glieder trägt eine Folge höchstens — mehr als jede Kette, die die Oberfläche anlegt;
/// die eigentliche Grenze ist die Größe des Chunks ([`MAX_BYTES`]).
const FOLGE_MAX: usize = 256;

impl Herkunft {
    /// Die Grenzen sind die des Projektmodells.
    fn pruefen(&self) -> Result<(), String> {
        let fehler = |grund: &str| Err(format!("Sequenzerherkunft unvollständig: {grund}"));
        if self.v != 1 {
            return fehler("unbekannte Fassung");
        }
        if self.ppq != crate::projekt::PPQ {
            return fehler("andere Zeitbasis");
        }
        if self.projekt_id.0.is_empty()
            || !super::projekte::name_erlaubt(&self.projekt)
            || self.revision.is_empty()
        {
            return fehler("Projektname, Kennung oder Revision fehlt");
        }
        if !self.bpm.is_finite() || self.bpm <= 0.0 {
            return fehler("Tempo ist nicht endlich und positiv");
        }
        if !(self.adresse == "global"
            || self.adresse.len() == 1
                && self.adresse.as_bytes()[0].is_ascii_lowercase()
                && self.adresse.as_bytes()[0] <= b'p')
        {
            return fehler("Adresse ist nicht global oder a bis p");
        }
        if !self.laenge.valid() || self.laenge <= MusicalTime::ZERO {
            return fehler("Länge ist nicht positiv");
        }
        if self.folge.is_empty() || self.folge.len() > FOLGE_MAX {
            return Err(format!(
                "Sequenzerherkunft unvollständig: Folge mit {} Gliedern (1 bis {FOLGE_MAX})",
                self.folge.len()
            ));
        }
        for g in &self.folge {
            if g.muster.0.is_empty() || !g.laenge.valid() || g.laenge <= MusicalTime::ZERO {
                return fehler("ein Glied ohne Muster oder Länge");
            }
            if g.wiederholungen == 0 {
                return fehler("ein Glied ohne Wiederholung");
            }
            if g.spuren.len() > crate::audio::MAX_STIMMEN {
                return fehler("ein Glied mit mehr Spuren als Stimmen");
            }
        }
        Ok(())
    }
}

pub(super) fn erstellen(
    p: &Project,
    name: &str,
    revision: &str,
    deck: Option<u8>,
    laenge: MusicalTime,
) -> Result<Herkunft, String> {
    let (owner, state) = match deck {
        None => p.global_sequencer.as_ref().map(|s| (&s.id, &s.state)),
        Some(address) => p
            .decks
            .iter()
            .find(|d| d.address == address)
            .and_then(|d| d.sequencer.as_ref().map(|s| (&d.id, s))),
    }
    .ok_or("Sequenzerquelle fehlt")?;
    let folge = if state.chain_enabled && !state.chain.is_empty() {
        state
            .chain
            .iter()
            .map(|g| (&g.pattern_id, g.repeats))
            .collect::<Vec<_>>()
    } else {
        vec![(&state.playing_pattern_id, 1)]
    };
    let folge = folge
        .into_iter()
        .map(|(id, wiederholungen)| {
            let m = p
                .patterns
                .iter()
                .find(|m| &m.id == id && m.owner_id.as_ref() == Some(owner))
                .ok_or("Musterquelle fehlt")?;
            let spuren = p
                .tracks
                .iter()
                .filter(|t| {
                    matches!(t.content, TrackContent::Instrument { .. })
                        && m.notes.iter().any(|n| n.track_id == t.id)
                })
                .map(|t| t.id.clone())
                .collect();
            Ok(Glied {
                muster: id.clone(),
                laenge: m.length,
                wiederholungen,
                spuren,
            })
        })
        .collect::<Result<Vec<_>, String>>()?;
    let h = Herkunft {
        v: 1,
        projekt: name.into(),
        projekt_id: p.id.clone(),
        revision: revision.into(),
        edit_revision: p.edit_revision,
        adresse: deck.map_or_else(|| "global".into(), |d| char::from(b'a' + d).to_string()),
        ppq: p.ppq,
        bpm: crate::projekt::mustertempo::folge(p, state)?,
        laenge,
        folge,
    };
    h.pruefen()?;
    Ok(h)
}

/// Die Datei ist noch die eigene temporäre WAV. Jeder Fehler lässt den
/// bestehenden Zielnamen unverändert; der gemeinsame Schreibweg räumt auf.
pub(super) fn anhaengen(pfad: &Path, herkunft: &Herkunft) -> Result<(), String> {
    herkunft.pruefen()?;
    let bytes = serde_json::to_vec(herkunft).map_err(|e| e.to_string())?;
    if bytes.len() as u64 > MAX_BYTES {
        return Err(format!(
            "Sequenzerherkunft zu groß: {} Bytes, höchstens {MAX_BYTES}; eine kürzere Kette wählen",
            bytes.len()
        ));
    }
    let arbeit = || -> std::io::Result<()> {
        let mut f = OpenOptions::new().read(true).write(true).open(pfad)?;
        let len = f.metadata()?.len();
        let mut kopf = [0; 12];
        f.read_exact(&mut kopf)?;
        if &kopf[..4] != b"RIFF"
            || &kopf[8..] != b"WAVE"
            || u64::from(u32::from_le_bytes(
                kopf[4..8].try_into().map_err(std::io::Error::other)?,
            )) + 8
                != len
        {
            return Err(std::io::Error::other("Keine vollstaendige RIFF-WAV"));
        }
        let neu = len
            .checked_add(8 + bytes.len() as u64 + (bytes.len() % 2) as u64)
            .and_then(|n| u32::try_from(n - 8).ok())
            .ok_or_else(|| std::io::Error::other("RIFF-Datei zu gross"))?;
        f.seek(SeekFrom::End(0))?;
        f.write_all(CHUNK)?;
        f.write_all(&(bytes.len() as u32).to_le_bytes())?;
        f.write_all(&bytes)?;
        if bytes.len() % 2 == 1 {
            f.write_all(&[0])?;
        }
        f.seek(SeekFrom::Start(4))?;
        f.write_all(&neu.to_le_bytes())?;
        f.sync_all()
    };
    arbeit().map_err(|e| format!("Sequenzerherkunft nicht geschrieben: {e}"))
}

fn aus_wav(f: &mut (impl Read + Seek)) -> Result<Option<Herkunft>, String> {
    let len = f.seek(SeekFrom::End(0)).map_err(|e| e.to_string())?;
    f.seek(SeekFrom::Start(0)).map_err(|e| e.to_string())?;
    let mut kopf = [0; 12];
    if len < 12 {
        return Ok(None);
    }
    f.read_exact(&mut kopf).map_err(|e| e.to_string())?;
    if &kopf[..4] != b"RIFF" || &kopf[8..] != b"WAVE" {
        return Ok(None);
    }
    let ende = u64::from(u32::from_le_bytes([kopf[4], kopf[5], kopf[6], kopf[7]])) + 8;
    if ende != len {
        return Err("Unvollstaendige RIFF-Datei".into());
    }
    let mut pos = 12;
    let mut herkunft = None;
    for _ in 0..65536 {
        if pos == ende {
            return Ok(herkunft);
        }
        if pos + 8 > ende {
            return Err("Unvollstaendiger RIFF-Chunk".into());
        }
        f.seek(SeekFrom::Start(pos)).map_err(|e| e.to_string())?;
        let mut chunk = [0; 8];
        f.read_exact(&mut chunk).map_err(|e| e.to_string())?;
        let size = u64::from(u32::from_le_bytes([chunk[4], chunk[5], chunk[6], chunk[7]]));
        pos += 8 + size + size % 2;
        if pos > ende {
            return Err("RIFF-Chunk reicht hinter das Dateiende".into());
        }
        if &chunk[..4] == CHUNK {
            if herkunft.is_some() || size > MAX_BYTES {
                return Err("Doppelte oder zu grosse Sequenzerherkunft".into());
            }
            let mut bytes = vec![0; size as usize];
            f.read_exact(&mut bytes).map_err(|e| e.to_string())?;
            let h: Herkunft = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
            h.pruefen()?;
            herkunft = Some(h);
        }
    }
    Err("Zu viele RIFF-Chunks".into())
}

#[derive(Deserialize)]
#[serde(deny_unknown_fields)]
pub(super) struct Anfrage {
    pfad: String,
    #[serde(default)]
    token: String,
}

pub(super) async fn lesen(
    State(state): State<Arc<AppState>>,
    Query(a): Query<Anfrage>,
) -> Response {
    // Dieselbe 404 mit demselben Satz für Marke und Pfad — kein Existenz-Orakel, aber ein Satz
    // statt einer leeren Antwort.
    if !state.token_stimmt(&a.token) {
        return (StatusCode::NOT_FOUND, "Datei nicht lesbar").into_response();
    }
    let pfad = match super::ws::pfad_erlaubt(Path::new(&a.pfad), &state) {
        Ok(p) => p,
        Err(_) => return (StatusCode::NOT_FOUND, "Datei nicht lesbar").into_response(),
    };
    let antwort = state
        .ressourcen()
        .ausfuehren(
            Bedarf {
                klasse: Jobklasse::ProjektIo,
                cpu_einheiten: 1,
                io_einheiten: 1,
                bytes_spitze: 4 * MAX_BYTES,
                bytes_ergebnis_max: 0,
                ergebnis: None,
                absicht: None,
            },
            move |schein| {
                if schein.soll_abbrechen() {
                    return Err("Herkunftsanfrage abgebrochen".to_string());
                }
                let anker = Arc::new(
                    crate::ressourcen::quellanker::Quellanker::oeffnen(&pfad)
                        .map_err(|e| e.to_string())?,
                );
                let fassung = anker.fassung().map_err(|e| e.to_string())?;
                let mut reader = crate::ressourcen::quellanker::GriffQuelle::neu(
                    Arc::clone(&anker),
                    fassung.laenge,
                );
                let herkunft = aus_wav(&mut reader)?;
                if anker.fassung().map_err(|e| e.to_string())? != fassung {
                    return Err(
                        "Die Audiodatei wurde waehrend der Herkunftsanfrage geaendert".to_string(),
                    );
                }
                Ok(herkunft)
            },
        )
        .await;
    match antwort {
        Ok(Some(h)) => ([(header::CACHE_CONTROL, "no-store")], axum::Json(h)).into_response(),
        Ok(None) => (
            StatusCode::NOT_FOUND,
            "Keine Sequenzerherkunft festgehalten",
        )
            .into_response(),
        Err(e) => (StatusCode::UNPROCESSABLE_ENTITY, e.to_string()).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::{GlobalSequencer, Groove, Pattern, PatternRepeat, SequencerState};
    use std::fs::File;

    fn projekt() -> Project {
        let mut p = Project::with_id(ObjectId("p".into()), "Lang".into());
        p.edit_revision = 7;
        let id = ObjectId("m".into());
        p.patterns.push(Pattern {
            id: id.clone(),
            name: "Langmuster".into(),
            owner_id: Some(ObjectId("g".into())),
            length: MusicalTime::ticks(160 * 3840),
            notes: Default::default(),
            groove: Groove::default(),
            automation_ids: vec![],
            tempo_bpm: None,
        });
        p.global_sequencer = Some(GlobalSequencer {
            id: ObjectId("g".into()),
            track_ids: vec![],
            state: SequencerState {
                pattern_ids: vec![id.clone()],
                selected_pattern_id: id.clone(),
                playing_pattern_id: id,
                chain: vec![],
                chain_enabled: false,
                tempo_bpm: 120.0,
                playing: false,
                gain_db: 0.0,
                groove: Groove::default(),
                mix: None,
            },
        });
        p
    }

    #[test]
    fn herkunft_erhaelt_lange_quelle_revision_und_gespielte_kette() {
        let mut p = projekt();
        let state = &mut p.global_sequencer.as_mut().unwrap().state;
        state.selected_pattern_id = ObjectId("anderer-editorplatz".into());
        state.chain_enabled = true;
        state.chain = vec![PatternRepeat::new(ObjectId("m".into()), 2)];
        let h = erstellen(
            &p,
            "Lang",
            "exakte-cas-revision",
            None,
            MusicalTime::ticks(192 * 3840),
        )
        .unwrap();
        let j = serde_json::to_value(h).unwrap();
        assert_eq!(j["revision"], "exakte-cas-revision");
        assert_eq!(j["editRevision"], 7);
        assert_eq!(j["folge"][0]["muster"], "m");
        assert_eq!(j["folge"][0]["laenge"]["tick"], 160 * 3840);
        assert_eq!(j["folge"][0]["wiederholungen"], 2);
        assert_eq!(j["laenge"]["tick"], 192 * 3840);
        assert!(erstellen(&p, "Lang", "r", Some(1), MusicalTime::ticks(1)).is_err());
    }

    #[test]
    fn riff_zusatz_erhaelt_audio_bytes_und_ueberlebt_dateiverschiebung() {
        let ordner = crate::testordner::Testordner::neu("seq-herkunft-riff");
        let pfad = ordner.join("quelle.wav");
        let mut writer = crate::aufnahme::WavSchreiber::neu(&pfad, 48000, 2).unwrap();
        writer.schreibe(&[0.25, -0.25, 0.5, -0.5]).unwrap();
        writer.sichere().unwrap();
        drop(writer);
        let vorher = std::fs::read(&pfad).unwrap();
        let h = erstellen(
            &projekt(),
            "Lang",
            "r7",
            None,
            MusicalTime::ticks(160 * 3840),
        )
        .unwrap();
        anhaengen(&pfad, &h).unwrap();
        let neu = std::fs::read(&pfad).unwrap();
        assert_eq!(
            &neu[8..vorher.len()],
            &vorher[8..],
            "Audio und Datenchunk unveraendert"
        );
        assert_eq!(
            u32::from_le_bytes(neu[4..8].try_into().unwrap()) as usize + 8,
            neu.len()
        );
        let ziel = ordner.join("verschoben.wav");
        std::fs::rename(&pfad, &ziel).unwrap();
        let gelesen = aus_wav(&mut File::open(ziel).unwrap()).unwrap().unwrap();
        assert_eq!(
            serde_json::to_value(gelesen).unwrap(),
            serde_json::to_value(h).unwrap()
        );
    }

    /// Was das Modell erlaubt, trägt auch die Herkunft — 65 und 255 Wiederholungen, eine Kette
    /// über 16 Glieder, ein langsames Deck-Tempo; was nicht stimmt, sagt seinen Grund.
    #[test]
    fn herkunft_haelt_die_grenzen_des_modells_und_nennt_den_grund() {
        let mut p = projekt();
        let id = ObjectId("m".into());
        let state = &mut p.global_sequencer.as_mut().unwrap().state;
        state.chain_enabled = true;
        state.chain = (0..20)
            .map(|i| PatternRepeat::new(id.clone(), if i == 0 { 255 } else { 65 }))
            .collect();
        state.tempo_bpm = 0.5;
        let h = erstellen(&p, "Lang", "r1", None, MusicalTime::ticks(3840)).unwrap();
        assert_eq!(
            serde_json::to_value(&h).unwrap()["folge"]
                .as_array()
                .unwrap()
                .len(),
            20
        );
        let mut kaputt = h.clone();
        kaputt.folge[3].wiederholungen = 0;
        assert!(kaputt.pruefen().unwrap_err().contains("ohne Wiederholung"));
        let mut kaputt = h.clone();
        kaputt.bpm = f64::NAN;
        assert!(kaputt.pruefen().unwrap_err().contains("Tempo"));
        let mut kaputt = h;
        kaputt.folge = vec![kaputt.folge[0].clone(); FOLGE_MAX + 1];
        assert!(kaputt.pruefen().unwrap_err().contains("Gliedern"));
    }

    #[test]
    fn unbekannte_dateien_sind_keine_erfundene_herkunft() {
        assert!(
            aus_wav(&mut std::io::Cursor::new(b"unbekannt".to_vec()))
                .unwrap()
                .is_none()
        );
        let leer = b"RIFF\x04\0\0\0WAVE".to_vec();
        assert!(aus_wav(&mut std::io::Cursor::new(leer)).unwrap().is_none());
        let defekt = b"RIFF\x05\0\0\0WAVE".to_vec();
        assert!(aus_wav(&mut std::io::Cursor::new(defekt)).is_err());
        let zu_gross = b"RIFF\x0c\0\0\0WAVEhdsq\xff\xff\xff\x7f".to_vec();
        assert!(aus_wav(&mut std::io::Cursor::new(zu_gross)).is_err());
    }

    #[test]
    fn doppelte_und_unbekannte_metadaten_werden_abgewiesen() {
        let ordner = crate::testordner::Testordner::neu("seq-herkunft-doppelt");
        let pfad = ordner.join("quelle.wav");
        drop(crate::aufnahme::WavSchreiber::neu(&pfad, 48000, 2).unwrap());
        let mut h = erstellen(&projekt(), "Lang", "r7", None, MusicalTime::ticks(3840)).unwrap();
        h.v = 2;
        assert!(anhaengen(&pfad, &h).is_err());
        h.v = 1;
        anhaengen(&pfad, &h).unwrap();
        anhaengen(&pfad, &h).unwrap();
        assert!(aus_wav(&mut File::open(pfad).unwrap()).is_err());
    }

    #[test]
    fn fehlgeschlagene_herkunft_veroeffentlicht_keine_halbe_datei() {
        let ordner = crate::testordner::Testordner::neu("seq-herkunft-atomar");
        let pfad = ordner.join("ziel.wav");
        std::fs::write(&pfad, b"vorherige-fassung").unwrap();
        let mut h = erstellen(&projekt(), "Lang", "r7", None, MusicalTime::ticks(3840)).unwrap();
        h.v = 2;
        let ergebnis = crate::muster::schreibe_beat_mit_abschluss_in(
            &ordner,
            "ziel",
            &[0.25, -0.25, 0.5, -0.5],
            0.5,
            120.0,
            true,
            &mut || false,
            |_, _| {},
            |temp| {
                assert_ne!(temp, pfad, "Abschluss vor der Veroeffentlichung");
                assert!(
                    std::fs::read(temp).unwrap().starts_with(b"RIFF"),
                    "echter WAV-Schreiber wurde ausgefuehrt"
                );
                anhaengen(temp, &h)
            },
        );
        assert!(ergebnis.is_err());
        assert_eq!(std::fs::read(&pfad).unwrap(), b"vorherige-fassung");
        assert_eq!(std::fs::read_dir(&*ordner).unwrap().count(), 1);
        h.v = 1;
        let done = crate::muster::schreibe_beat_mit_abschluss_in(
            &ordner,
            "ziel",
            &[0.25, -0.25, 0.5, -0.5],
            0.5,
            120.0,
            true,
            &mut || false,
            |_, _| {},
            |temp| anhaengen(temp, &h),
        )
        .unwrap();
        assert_eq!(done.frames, 2);
        assert_eq!(
            serde_json::to_value(aus_wav(&mut File::open(&pfad).unwrap()).unwrap().unwrap())
                .unwrap(),
            serde_json::to_value(h).unwrap()
        );
        assert_eq!(std::fs::read_dir(&*ordner).unwrap().count(), 1);
    }
}
