//! Portables Projekt mit geprüften Medien. Nur budgetierter Steuerpfad, nie Callback.
use super::{ObjectId, Project, ablage};
use crate::ressourcen::inhaltshash::Inhaltshash;
use crate::ressourcen::quellanker::{GriffQuelle, Quellenhaltung};
use serde::{Deserialize, Serialize};
use std::collections::BTreeSet;
use std::fs::{self, File, OpenOptions};
use std::io::{Read, Write};
use std::path::{Component, Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

mod benutzt;
pub use benutzt::nur_benutztes;
mod portable;
#[cfg(test)]
mod regression;
mod staging;

const SCHEMA: &str = "hades-project-package";
const HASH: &str = "hades-mum128-v1";
const PROJECT_FILE: &str = "projekt.projekt.json";
const MANIFEST_FILE: &str = "manifest.json";
const STUECK: usize = 64 * 1024;
static NEXT: AtomicU64 = AtomicU64::new(0);

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Medium {
    pub source_id: ObjectId,
    pub relative_path: String,
    pub bytes: u64,
    pub hash_algorithm: String,
    pub hash: String,
}

#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Manifest {
    pub schema: String,
    pub version: u32,
    pub project_file: String,
    pub project_hash: String,
    pub complete: bool,
    pub media_bytes: u64,
    pub media: Vec<Medium>,
}

pub struct Plan {
    project: Project,
    manifest: Manifest,
    quellen: Vec<Quellenhaltung>,
}

impl Plan {
    pub fn manifest(&self) -> &Manifest {
        &self.manifest
    }
}

fn pruefe_abbruch(soll: &mut dyn FnMut() -> bool) -> Result<(), String> {
    if soll() {
        Err("Mitnehmen abgebrochen".into())
    } else {
        Ok(())
    }
}

fn hash_lesen(
    mut quelle: impl Read,
    soll: &mut dyn FnMut() -> bool,
) -> Result<(u64, String), String> {
    let mut hash = Inhaltshash::neu();
    let mut bytes = 0u64;
    let mut puffer = vec![0u8; STUECK];
    loop {
        pruefe_abbruch(soll)?;
        let n = quelle
            .read(&mut puffer)
            .map_err(|e| format!("Medium nicht lesbar: {e}"))?;
        if n == 0 {
            break;
        }
        bytes = bytes.checked_add(n as u64).ok_or("Mediengröße zu groß")?;
        hash.weiter(&puffer[..n]);
    }
    Ok((bytes, format!("{:032x}", hash.fertig())))
}

/// Hält alle Quellen gegen fremde Schreiber und prüft vollständige Inhaltshashes vor dem Kopieren.
pub fn vorbereiten(
    project: &Project,
    basis: &Path,
    soll: &mut dyn FnMut() -> bool,
) -> Result<Plan, String> {
    project.validate()?;
    let ort = |location: &str| {
        let raw = Path::new(location);
        if raw.is_absolute() {
            raw.to_path_buf()
        } else {
            basis.join(raw)
        }
    };
    let project = &nur_benutztes(project, &|location| ort(location).is_file())?;
    let mut portable = project.clone();
    let mut quellen = Vec::with_capacity(project.sources.len());
    let mut media = Vec::with_capacity(project.sources.len());
    let mut total = 0u64;
    for (i, quelle) in project.sources.iter().enumerate() {
        pruefe_abbruch(soll)?;
        let pfad = ort(&quelle.location);
        let haltung = Quellenhaltung::nehmen(&pfad, soll)
            .map_err(|e| format!("Quelle {} fehlt oder ist nicht stabil: {e}", quelle.name))?;
        let leser = GriffQuelle::neu(haltung.anker().clone(), haltung.fassung().laenge);
        let (bytes, hash) = hash_lesen(leser, soll)?;
        if bytes != haltung.fassung().laenge {
            return Err(format!("Quelle {} ist unvollständig", quelle.name));
        }
        let endung = pfad
            .extension()
            .and_then(|x| x.to_str())
            .filter(|s| {
                !s.is_empty() && s.len() <= 12 && s.chars().all(|c| c.is_ascii_alphanumeric())
            })
            .unwrap_or("audio");
        let relative_path = format!("media/{i:05}.{endung}");
        portable.sources[i].location = relative_path.clone();
        media.push(Medium {
            source_id: quelle.id.clone(),
            relative_path,
            bytes,
            hash_algorithm: HASH.into(),
            hash,
        });
        total = total.checked_add(bytes).ok_or("Mediengröße zu groß")?;
        quellen.push(haltung);
    }
    let mut portable = portable::bereinigen(portable, project)?;
    // Dieselbe Regel wie beim Speichern: Die Version folgt aus dem Inhalt.
    portable.schema_version = portable.noetige_schema_version();
    portable.validate()?;
    // Einmal zur Probe öffnen, im Speicher: Was am anderen Rechner nicht aufginge, sagt sein Grund jetzt und nicht dort.
    super::seq_freeze::validate_new_records(&portable::importieren(portable.clone(), "")?)
        .map_err(|e| format!("Das Paket ginge anderswo nicht auf. {e}"))?;
    let mut hash = Inhaltshash::neu();
    let projekt_bytes = serde_json::to_vec_pretty(&portable).map_err(|e| e.to_string())?;
    hash.weiter(&projekt_bytes);
    Ok(Plan {
        project: portable,
        manifest: Manifest {
            schema: SCHEMA.into(),
            version: 1,
            project_file: PROJECT_FILE.into(),
            project_hash: format!("{:032x}", hash.fertig()),
            complete: true,
            media_bytes: total,
            media,
        },
        quellen,
    })
}

fn schreibe_neu(pfad: &Path, bytes: &[u8]) -> Result<(), String> {
    let mut f = OpenOptions::new()
        .write(true)
        .create_new(true)
        .open(pfad)
        .map_err(|e| e.to_string())?;
    f.write_all(bytes).map_err(|e| e.to_string())?;
    f.sync_all().map_err(|e| e.to_string())
}

/// Ausschließlich neue Pakete. Erfolg erst nach allen Kopien, Hashvergleich und atomarer Veröffentlichung.
pub fn schreiben(
    plan: &Plan,
    parent: &Path,
    name: &str,
    soll: &mut dyn FnMut() -> bool,
    fortschritt: &mut dyn FnMut(u64, u64),
    veroeffentlichen: &mut dyn FnMut() -> Result<(), String>,
) -> Result<PathBuf, String> {
    if name.is_empty()
        || name.len() > 64
        || !name
            .chars()
            .all(|c| c.is_alphanumeric() || c == '-' || c == '_')
    {
        return Err("Paketname braucht Buchstaben, Ziffern, - oder _".into());
    }
    let reserviert = name.to_ascii_uppercase();
    if [
        "CON", "PRN", "AUX", "NUL", "COM1", "COM2", "COM3", "COM4", "COM5", "COM6", "COM7", "COM8",
        "COM9", "LPT1", "LPT2", "LPT3", "LPT4", "LPT5", "LPT6", "LPT7", "LPT8", "LPT9",
    ]
    .contains(&reserviert.as_str())
    {
        return Err("Dieser Paketname ist reserviert".into());
    }
    pruefe_abbruch(soll)?;
    fs::create_dir_all(parent).map_err(|e| e.to_string())?;
    let parent = parent.canonicalize().map_err(|e| e.to_string())?;
    staging::aufraeumen(&parent, std::time::SystemTime::now(), soll)?;
    let ziel = parent.join(format!("{name}.hadespaket"));
    let _sperre = ablage::acquire_project_lock(&ziel)?;
    if ziel.exists() {
        return Err("Paket existiert bereits; einen anderen Namen wählen".into());
    }
    let stage = parent.join(format!(
        ".paket-{}-{}-{}",
        std::process::id(),
        NEXT.fetch_add(1, Ordering::Relaxed),
        std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_err(|e| e.to_string())?
            .as_nanos()
    ));
    fs::create_dir(&stage).map_err(|e| e.to_string())?;
    let _unfertig = staging::Unfertig::nehmen(stage.clone())?;
    fs::create_dir(stage.join("media")).map_err(|e| e.to_string())?;
    let mut fertig = 0u64;
    let mut puffer = vec![0u8; STUECK];
    for (medium, quelle) in plan.manifest.media.iter().zip(&plan.quellen) {
        pruefe_abbruch(soll)?;
        let mut leser = GriffQuelle::neu(quelle.anker().clone(), quelle.fassung().laenge);
        let mut aus = OpenOptions::new()
            .write(true)
            .create_new(true)
            .open(stage.join(&medium.relative_path))
            .map_err(|e| e.to_string())?;
        let mut hash = Inhaltshash::neu();
        let mut bytes = 0u64;
        loop {
            pruefe_abbruch(soll)?;
            let n = leser.read(&mut puffer).map_err(|e| e.to_string())?;
            if n == 0 {
                break;
            }
            aus.write_all(&puffer[..n]).map_err(|e| e.to_string())?;
            hash.weiter(&puffer[..n]);
            bytes += n as u64;
            fertig += n as u64;
            fortschritt(fertig, plan.manifest.media_bytes);
        }
        aus.sync_all().map_err(|e| e.to_string())?;
        if bytes != medium.bytes
            || format!("{:032x}", hash.fertig()) != medium.hash
            || quelle.anker().fassung().map_err(|e| e.to_string())? != *quelle.fassung()
        {
            return Err("Quelle hat sich beim Kopieren verändert".into());
        }
    }
    let dokument = serde_json::to_vec_pretty(&plan.project).map_err(|e| e.to_string())?;
    schreibe_neu(&stage.join(PROJECT_FILE), &dokument)?;
    let manifest = serde_json::to_vec_pretty(&plan.manifest).map_err(|e| e.to_string())?;
    schreibe_neu(&stage.join(MANIFEST_FILE), &manifest)?;
    pruefe_abbruch(soll)?;
    veroeffentlichen()?;
    fs::rename(&stage, &ziel).map_err(|e| format!("Paket nicht veröffentlicht: {e}"))?;
    Ok(ziel)
}

fn dokument_lesen(root: &Path, name: &str) -> Result<Vec<u8>, String> {
    let pfad = root.join(name).canonicalize().map_err(|e| e.to_string())?;
    if !pfad.starts_with(root) {
        return Err("Dokument liegt außerhalb des Pakets".into());
    }
    let mut file = File::open(pfad).map_err(|e| e.to_string())?;
    if file.metadata().map_err(|e| e.to_string())?.len() > ablage::MAX_PROJECT_BYTES {
        return Err("Paketdokument zu groß".into());
    }
    let mut bytes = Vec::new();
    (&mut file)
        .take(ablage::MAX_PROJECT_BYTES + 1)
        .read_to_end(&mut bytes)
        .map_err(|e| e.to_string())?;
    if bytes.len() as u64 > ablage::MAX_PROJECT_BYTES {
        return Err("Paketdokument zu groß".into());
    }
    Ok(bytes)
}

/// Öffnet denselben Ordner an beliebigem Ort. Kein Fallback auf frühere Ursprungspfade.
pub fn lesen(paket: &Path, soll: &mut dyn FnMut() -> bool) -> Result<Project, String> {
    let root = paket.canonicalize().map_err(|e| e.to_string())?;
    let bytes = dokument_lesen(&root, MANIFEST_FILE)?;
    let manifest: Manifest = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if manifest.schema != SCHEMA
        || manifest.version != 1
        || !manifest.complete
        || manifest.project_file != PROJECT_FILE
    {
        return Err("Paket ist nicht vollständig oder wird nicht unterstützt".into());
    }
    let projekt_bytes = dokument_lesen(&root, PROJECT_FILE)?;
    let mut hash = Inhaltshash::neu();
    hash.weiter(&projekt_bytes);
    if format!("{:032x}", hash.fertig()) != manifest.project_hash {
        return Err("Projektprüfsumme stimmt nicht".into());
    }
    let mut project: Project = serde_json::from_slice(&projekt_bytes).map_err(|e| e.to_string())?;
    project.validate()?;
    if manifest.media.len() != project.sources.len() {
        return Err("Medienmanifest ist unvollständig".into());
    }
    let mut ids = BTreeSet::new();
    let mut paths = BTreeSet::new();
    let mut total = 0u64;
    for medium in &manifest.media {
        pruefe_abbruch(soll)?;
        let parts: Vec<_> = Path::new(&medium.relative_path).components().collect();
        if medium.hash_algorithm != HASH
            || parts.len() != 2
            || parts[0] != Component::Normal("media".as_ref())
            || !matches!(parts[1], Component::Normal(_))
            || !ids.insert(medium.source_id.0.clone())
            || !paths.insert(medium.relative_path.clone())
        {
            return Err("Medienmanifest enthält ungültige oder doppelte Referenzen".into());
        }
        let pfad = root
            .join(&medium.relative_path)
            .canonicalize()
            .map_err(|e| e.to_string())?;
        if !pfad.starts_with(&root) {
            return Err("Medium liegt außerhalb des Pakets".into());
        }
        let quelle = Quellenhaltung::nehmen(&pfad, soll).map_err(|e| e.to_string())?;
        let (bytes, hash) = hash_lesen(
            GriffQuelle::neu(quelle.anker().clone(), quelle.fassung().laenge),
            soll,
        )?;
        if bytes != medium.bytes || hash != medium.hash {
            return Err("Medienprüfsumme stimmt nicht".into());
        }
        let source = project
            .sources
            .iter_mut()
            .find(|s| s.id == medium.source_id)
            .ok_or("Medienkennung gehört nicht zum Projekt")?;
        if source.location != medium.relative_path {
            return Err("Projekt und Medienmanifest widersprechen sich".into());
        }
        source.location = pfad.to_string_lossy().into_owned();
        total = total.checked_add(bytes).ok_or("Mediengröße zu groß")?;
    }
    if total != manifest.media_bytes {
        return Err("Mediengröße widerspricht dem Manifest".into());
    }
    // Erst nach vollständiger Integritätsprüfung entsteht eine eigenständige Kopie.
    portable::importieren(project, &manifest.project_hash)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::projekt::{Source, SourceOrigin};
    use std::cell::Cell;

    fn projekt(pfad: &Path) -> Project {
        let mut p = Project::with_id(ObjectId("paket-test".into()), "Mit Medien".into());
        p.sources.push(Source {
            id: ObjectId("quelle-1".into()),
            name: "Ton".into(),
            location: pfad.to_string_lossy().into_owned(),
            previous_locations: Vec::new(),
            format: None,
            fingerprint: None,
            beatgrid: None,
            origin: SourceOrigin::Imported,
        });
        p.decks[0].source_id = Some(p.sources[0].id.clone());
        p
    }

    #[test]
    fn paket_oeffnet_nach_umzug_ohne_ursprung_und_behaelt_document_und_medienbytes() {
        let tmp = crate::testordner::Testordner::neu("paket-umzug");
        let pfad = tmp.join("ton.wav");
        let pcm: Vec<u8> = (0..200_000).map(|i| (i % 251) as u8).collect();
        fs::write(&pfad, &pcm).unwrap();
        let p = projekt(&pfad);
        let plan = vorbereiten(&p, &tmp.join(""), &mut || false).unwrap();
        assert_eq!(plan.manifest().media_bytes, pcm.len() as u64);
        let paket = schreiben(
            &plan,
            &tmp.join("aus"),
            "Projekt",
            &mut || false,
            &mut |_, _| {},
            &mut || Ok(()),
        )
        .unwrap();
        drop(plan);
        fs::remove_file(&pfad).unwrap();
        fs::create_dir(tmp.join("anderer-pfad")).unwrap();
        let moved = tmp.join("anderer-pfad/Neu.hadespaket");
        fs::rename(paket, &moved).unwrap();
        let wieder = lesen(&moved, &mut || false).unwrap();
        assert_eq!(fs::read(&wieder.sources[0].location).unwrap(), pcm);
        let mut soll = p;
        soll.sources[0].location = wieder.sources[0].location.clone();
        assert_ne!(wieder.id, soll.id);
        assert_ne!(wieder.sources[0].id, soll.sources[0].id);
        assert_eq!(
            wieder.decks[0].source_id,
            Some(wieder.sources[0].id.clone())
        );
        soll.id = wieder.id.clone();
        soll.sources[0].id = wieder.sources[0].id.clone();
        soll.decks[0].source_id = wieder.decks[0].source_id.clone();
        soll.extensions = wieder.extensions.clone();
        assert_eq!(
            wieder, soll,
            "Außer Adresse, Kennungen und Herkunft bleibt das Projekt gleich"
        );
    }

    #[test]
    fn umgezogenes_paket_liefert_bitgleiche_pcm_und_metadaten_bei_zwei_originalraten() {
        let tmp = crate::testordner::Testordner::neu("paket-echte-pcm");
        let mut p = Project::with_id(ObjectId("paket-pcm".into()), "Klang bleibt".into());
        let mut decoded = Vec::new();
        for (index, rate) in [44_100u32, 48_000].into_iter().enumerate() {
            let pfad = tmp.join(format!("quelle-{index}.wav"));
            let pcm: Vec<f32> = (0..12_345)
                .flat_map(|n| {
                    let phase = n as f32 * 0.037;
                    [phase.sin() * 0.23, (phase * 1.7).cos() * 0.31]
                })
                .collect();
            let mut wav = crate::aufnahme::WavSchreiber::neu_mit_bits(&pfad, rate, 2, 32).unwrap();
            wav.schreibe(&pcm).unwrap();
            wav.sichere().unwrap();
            drop(wav);
            let vorher = crate::decode::lade_begrenzt(&pfad, 4 * 1024 * 1024).unwrap();
            assert_eq!(vorher.abtastrate(), rate);
            assert_eq!(vorher.frames(), 12_345);
            decoded.push(vorher);
            p.sources.push(Source {
                id: ObjectId(format!("quelle-{index}")),
                name: format!("Stereo-{index}"),
                location: pfad.to_string_lossy().into_owned(),
                previous_locations: Vec::new(),
                format: Some(crate::projekt::SourceFormat {
                    sample_rate: rate,
                    channels: 2,
                    frames: Some(12_345),
                }),
                fingerprint: None,
                beatgrid: None,
                origin: SourceOrigin::Imported,
            });
            p.decks[index].source_id = Some(p.sources[index].id.clone());
        }
        p.validate().unwrap();
        let plan = vorbereiten(&p, &tmp.join(""), &mut || false).unwrap();
        let paket = schreiben(
            &plan,
            &tmp.join("aus"),
            "Stereo",
            &mut || false,
            &mut |_, _| {},
            &mut || Ok(()),
        )
        .unwrap();
        drop(plan);
        for source in &p.sources {
            fs::remove_file(&source.location).unwrap();
        }
        fs::create_dir(tmp.join("anderer-ort")).unwrap();
        let moved = tmp.join("anderer-ort/Mitnehmen.hadespaket");
        fs::rename(paket, &moved).unwrap();
        let wieder = lesen(&moved, &mut || false).unwrap();
        for (index, source) in wieder.sources.iter().enumerate() {
            let nachher =
                crate::decode::lade_begrenzt(Path::new(&source.location), 4 * 1024 * 1024).unwrap();
            let vorher = &decoded[index];
            assert_eq!(source.format, p.sources[index].format);
            assert_eq!(nachher.abtastrate(), vorher.abtastrate());
            assert_eq!(nachher.kanaele(), vorher.kanaele());
            assert_eq!(nachher.frames(), vorher.frames());
            for frame in 0..vorher.frames() {
                let (sl, sr) = vorher.frame(frame);
                let (il, ir) = nachher.frame(frame);
                assert_eq!(
                    (il.to_bits(), ir.to_bits()),
                    (sl.to_bits(), sr.to_bits()),
                    "Quellframe {index}/{frame}"
                );
            }
        }
    }

    #[test]
    fn abbruch_entfernt_nur_eigenen_unfertigen_ordner_und_keinen_fertigen_namen() {
        let tmp = crate::testordner::Testordner::neu("paket-abbruch");
        let pfad = tmp.join("ton.wav");
        fs::write(&pfad, vec![42u8; STUECK * 3]).unwrap();
        let plan = vorbereiten(&projekt(&pfad), &tmp.join(""), &mut || false).unwrap();
        let abbruch = Cell::new(false);
        let aus = tmp.join("aus");
        let ergebnis = schreiben(
            &plan,
            &aus,
            "Abbruch",
            &mut || abbruch.get(),
            &mut |fertig, _| {
                if fertig >= STUECK as u64 {
                    abbruch.set(true);
                }
            },
            &mut || Ok(()),
        );
        assert!(ergebnis.is_err());
        assert!(!aus.join("Abbruch.hadespaket").exists());
        assert!(fs::read_dir(aus).unwrap().all(|e| {
            !e.unwrap()
                .file_name()
                .to_string_lossy()
                .starts_with(".paket-")
        }));
        assert_eq!(fs::metadata(pfad).unwrap().len(), (STUECK * 3) as u64);
    }

    #[test]
    fn fehlendes_medium_und_kollision_brechen_ohne_ersatz_ab() {
        let tmp = crate::testordner::Testordner::neu("paket-kollision");
        let pfad = tmp.join("fehlt.wav");
        assert!(vorbereiten(&projekt(&pfad), &tmp.join(""), &mut || false).is_err());
        fs::write(&pfad, b"Original").unwrap();
        let plan = vorbereiten(&projekt(&pfad), &tmp.join(""), &mut || false).unwrap();
        let aus = tmp.join("aus");
        let paket = schreiben(
            &plan,
            &aus,
            "Name",
            &mut || false,
            &mut |_, _| {},
            &mut || Ok(()),
        )
        .unwrap();
        fs::write(paket.join("behalten"), b"nicht ueberschreiben").unwrap();
        assert!(
            schreiben(
                &plan,
                &aus,
                "Name",
                &mut || false,
                &mut |_, _| {},
                &mut || Ok(())
            )
            .is_err()
        );
        assert_eq!(
            fs::read(paket.join("behalten")).unwrap(),
            b"nicht ueberschreiben"
        );
    }

    #[test]
    fn veraenderte_medien_und_ausbrechendes_manifest_werden_gemeldet() {
        let tmp = crate::testordner::Testordner::neu("paket-Kontrolle");
        let pfad = tmp.join("ton.wav");
        fs::write(&pfad, b"Original").unwrap();
        let plan = vorbereiten(&projekt(&pfad), &tmp.join(""), &mut || false).unwrap();
        let paket = schreiben(
            &plan,
            &tmp.join("aus"),
            "Name",
            &mut || false,
            &mut |_, _| {},
            &mut || Ok(()),
        )
        .unwrap();
        fs::write(paket.join("media/00000.wav"), b"Falsch!!").unwrap();
        assert!(
            lesen(&paket, &mut || false)
                .unwrap_err()
                .contains("Medienprüfsumme")
        );
        let mut manifest = plan.manifest().clone();
        manifest.media[0].relative_path = "../ton.wav".into();
        fs::write(
            paket.join(MANIFEST_FILE),
            serde_json::to_vec(&manifest).unwrap(),
        )
        .unwrap();
        assert!(
            lesen(&paket, &mut || false)
                .unwrap_err()
                .contains("Referenzen")
        );
    }
}
