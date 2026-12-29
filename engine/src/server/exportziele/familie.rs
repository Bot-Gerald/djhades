//! Tokengebundene Exportfamilien; ausschließlich vorhandene Dateien aus Exportwurzeln.
use std::io::Read;
use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::Json;
use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use serde::Deserialize;

use crate::schnitt::endpruefung::pruefe;
use crate::schnitt::exportfamilie::{Exportfamilie, manifest_pfad};

use super::super::state::AppState;
use super::{DateiAnfrage, exportwurzeln};

#[derive(Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub(super) struct Ableitung {
    revision: u32,
    pfad: PathBuf,
    rolle: String,
    /// Der Aufrufer ordnet genau diese extern erzeugte Datei dieser musikalischen Fassung zu.
    bestaetigt: bool,
}

fn erlaubt(pfad: &Path, wurzeln: &[PathBuf]) -> Result<PathBuf, String> {
    let echt = std::fs::canonicalize(pfad).map_err(|e| e.to_string())?;
    let endung = echt.extension().and_then(|e| e.to_str()).unwrap_or("");
    if !["wav", "flac", "mp3"]
        .iter()
        .any(|e| endung.eq_ignore_ascii_case(e))
        || !echt.is_file()
        || !wurzeln
            .iter()
            .filter_map(|w| std::fs::canonicalize(w).ok())
            .any(|w| echt.starts_with(w))
    {
        return Err("Nur WAV, FLAC und MP3 in den Exportordnern sind zugelassen".into());
    }
    Ok(echt)
}

fn lesen(master: &Path) -> Result<(Exportfamilie, Vec<u8>), String> {
    if !master
        .extension()
        .and_then(|e| e.to_str())
        .is_some_and(|e| e.eq_ignore_ascii_case("wav"))
    {
        return Err("Eine Familie beginnt mit einer Master-WAV".into());
    }
    let pfad = manifest_pfad(master);
    let meta =
        std::fs::symlink_metadata(&pfad).map_err(|e| format!("Kein Familienmanifest: {e}"))?;
    if !meta.is_file() || meta.file_type().is_symlink() || meta.len() > 256 * 1024 {
        return Err("Familienmanifest ist keine reguläre kleine Datei".into());
    }
    let mut bytes = Vec::new();
    std::fs::File::open(&pfad)
        .and_then(|f| f.take(256 * 1024 + 1).read_to_end(&mut bytes))
        .map_err(|e| e.to_string())?;
    if bytes.len() > 256 * 1024 {
        return Err("Familienmanifest zu groß".into());
    }
    let familie: Exportfamilie = serde_json::from_slice(&bytes).map_err(|e| e.to_string())?;
    if familie.schema != 1
        || familie.dateien.is_empty()
        || familie.dateien.len() > 3
        || familie.dateien[0].rolle != "masterWav"
        || std::fs::canonicalize(&familie.dateien[0].pfad).map_err(|e| e.to_string())? != master
    {
        return Err("Familienmanifest passt nicht zum Master".into());
    }
    Ok((familie, bytes))
}

/// Was dieser Prozess schon vollständig geprüft hat: je kanonischem Pfad die billige
/// Dateifassung und das Ergebnis der Endprüfung.
static GEPRUEFT: std::sync::OnceLock<
    std::sync::Mutex<
        std::collections::HashMap<
            PathBuf,
            (
                crate::ressourcen::dateifassung::Dateifassung,
                crate::schnitt::endpruefung::Endpruefung,
            ),
        >,
    >,
> = std::sync::OnceLock::new();

/// Mehr merkt sich der Prozess nicht; darüber wird wieder ganz geprüft.
const GEPRUEFT_MAX: usize = 256;

/// Die Fassung, unter der ein früheres Prüfergebnis wiederverwendet werden darf — nur auf einem
/// Datenträger mit verlässlicher ChangeTime (NTFS, ReFS). Ohne sie sähe die billige Fassung eine
/// Änderung zwischen ihren Probefenstern nicht; dort bleibt es bei der Vollprüfung.
fn verlaessliche_fassung(pfad: &Path) -> Option<crate::ressourcen::dateifassung::Dateifassung> {
    crate::ressourcen::dateifassung::Dateifassung::lesen(pfad)
        .ok()
        .filter(|f| f.aenderungszeit.is_some())
}

fn nachpruefen(
    familie: &Exportfamilie,
    wurzeln: &[PathBuf],
    cancel: &mut dyn FnMut() -> bool,
) -> Result<(), String> {
    let gemerkt = GEPRUEFT.get_or_init(Default::default);
    for datei in &familie.dateien {
        let pfad = erlaubt(&datei.pfad, wurzeln)?;
        let vorher = verlaessliche_fassung(&pfad);
        if let Some(fassung) = &vorher
            && gemerkt
                .lock()
                .map_err(|_| "Prüfgedächtnis nach Panik gesperrt".to_string())?
                .get(&pfad)
                .is_some_and(|(f, p)| f == fassung && *p == datei.pruefung)
        {
            continue;
        }
        let jetzt = pruefe(&pfad, &pfad, cancel)?;
        // Der Stereobefund folgt aus dem Inhalt.
        if jetzt.ohne_befund() != datei.pruefung.ohne_befund() {
            return Err(format!(
                "{} wurde seit der Registrierung verändert",
                pfad.display()
            ));
        }
        if let Some(fassung) = vorher
            && verlaessliche_fassung(&pfad).is_some_and(|danach| danach == fassung)
        {
            let mut liste = gemerkt
                .lock()
                .map_err(|_| "Prüfgedächtnis nach Panik gesperrt".to_string())?;
            if liste.len() >= GEPRUEFT_MAX && !liste.contains_key(&pfad) {
                liste.clear();
            }
            liste.insert(pfad, (fassung, jetzt));
        }
    }
    Ok(())
}

fn bedarf() -> crate::ressourcen::Bedarf {
    crate::ressourcen::Bedarf {
        klasse: crate::ressourcen::Jobklasse::Export,
        cpu_einheiten: 1,
        io_einheiten: 1,
        bytes_spitze: 16 * 1024 * 1024,
        bytes_ergebnis_max: 0,
        ergebnis: None,
        absicht: None,
    }
}

pub(super) async fn lesen_route(
    State(state): State<Arc<AppState>>,
    Query(a): Query<DateiAnfrage>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return (StatusCode::NOT_FOUND, "nicht gefunden").into_response();
    }
    let ergebnis = state
        .ressourcen()
        .ausfuehren(bedarf(), move |schein| {
            let wurzeln = exportwurzeln();
            let master = erlaubt(Path::new(&a.pfad), &wurzeln)?;
            let (familie, _) = lesen(&master)?;
            nachpruefen(&familie, &wurzeln, &mut || schein.soll_abbrechen())?;
            Ok::<_, String>(familie)
        })
        .await;
    match ergebnis {
        Ok(familie) => ([(header::CACHE_CONTROL, "no-store")], Json(familie)).into_response(),
        Err(e) => (StatusCode::CONFLICT, e.to_string()).into_response(),
    }
}

pub(super) async fn registrieren_route(
    State(state): State<Arc<AppState>>,
    Query(a): Query<DateiAnfrage>,
    Json(d): Json<Ableitung>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return (StatusCode::NOT_FOUND, "nicht gefunden").into_response();
    }
    let ergebnis = state.ressourcen().ausfuehren(bedarf(), move |schein| {
        if !d.bestaetigt { return Err("Externe Ableitung muss ausdrücklich zugeordnet werden".to_string()); }
        let wurzeln = exportwurzeln();
        let master = erlaubt(Path::new(&a.pfad), &wurzeln)?;
        let (mut familie, vorher) = lesen(&master)?;
        if familie.revision != d.revision { return Err("Familie wurde geändert; erneut lesen".into()); }
        let pfad = erlaubt(&d.pfad, &wurzeln)?;
        if pfad == master { return Err("Der Master selbst ist keine neue Ableitung".into()); }
        let generation = crate::ressourcen::dateifassung::Dateifassung::lesen(&pfad).map_err(|e| e.to_string())?;
        let generationen = familie.dateien.iter().map(|d| {
            crate::ressourcen::dateifassung::Dateifassung::lesen(&d.pfad).map_err(|e| e.to_string())
        }).collect::<Result<Vec<_>, _>>()?;
        let pruefung = pruefe(&pfad, &pfad, &mut || schein.soll_abbrechen())?;
        nachpruefen(&familie, &wurzeln, &mut || schein.soll_abbrechen())?;
        familie.registriere(pfad.clone(), &d.rolle, pruefung)?;
        let ziel = manifest_pfad(&master);
        let text = serde_json::to_vec_pretty(&familie).map_err(|e| e.to_string())?;
        // Der letzte Konflikt-/Cancelcheck läuft unter der gemeinsamen Schreibfolge,
        // unmittelbar vor Rename. Auch zwei gleichzeitige Registrierungen verlieren nichts.
        let mut konflikt = || schein.soll_abbrechen()
            || std::fs::read(&ziel).map_or(true, |jetzt| jetzt != vorher)
            || crate::ressourcen::dateifassung::Dateifassung::lesen(&pfad).map_or(true, |jetzt| jetzt != generation)
            || generationen.iter().any(|g| {
                crate::ressourcen::dateifassung::Dateifassung::lesen(&g.kanonischer_pfad).map_or(true, |jetzt| jetzt != *g)
            });
        crate::ressourcen::schreibweg::ersetzend_schreiben_mit_abbruch(
            &ziel, &mut konflikt,
            |temp, _| std::fs::write(temp, &text).map_err(|e| e.to_string()),
            |e| e.to_string(),
            || "Registrierung abgebrochen oder Familie/Datei inzwischen geändert; erneut lesen".to_string(),
            |p, e| tracing::error!(pfad = %p.display(), grund = %e, "Familien-Temp nicht bereinigt"),
        )?;
        Ok::<_, String>(familie)
    }).await;
    match ergebnis {
        Ok(familie) => ([(header::CACHE_CONTROL, "no-store")], Json(familie)).into_response(),
        Err(e) => (StatusCode::CONFLICT, e.to_string()).into_response(),
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn familie_pfadwache_schuetzt_fremde_ordner_und_falsche_formate() {
        let o = crate::testordner::Testordner::neu("familie-wache");
        let drin = o.join("exporte");
        std::fs::create_dir(&drin).unwrap();
        let fremd = o.join("fremd.wav");
        std::fs::write(&fremd, b"fremd").unwrap();
        let wurzeln = [drin.clone()];
        assert!(erlaubt(&fremd, &wurzeln).is_err());
        assert!(erlaubt(&drin.join("../fremd.wav"), &wurzeln).is_err());
        let mp3 = drin.join("hoer.mp3");
        std::fs::write(&mp3, b"extern").unwrap();
        assert!(erlaubt(&mp3, &wurzeln).is_ok());
        let json = drin.join("fremd.json");
        std::fs::write(&json, b"{}").unwrap();
        assert!(erlaubt(&json, &wurzeln).is_err());
    }

    #[test]
    fn familie_erkennt_nachtraeglich_geaenderten_master() {
        let o = crate::testordner::Testordner::neu("familie-generation");
        let p = o.join("master.wav");
        let mut w = crate::aufnahme::WavSchreiber::neu(&p, 48_000, 2).unwrap();
        w.schreibe(&[0.25; 960]).unwrap();
        w.sichere().unwrap();
        drop(w);
        let p = std::fs::canonicalize(p).unwrap();
        let f = Exportfamilie::neu(p.clone(), pruefe(&p, &p, &mut || false).unwrap(), None);
        let wurzeln = [o.to_path_buf()];
        nachpruefen(&f, &wurzeln, &mut || false).unwrap();
        std::fs::write(manifest_pfad(&p), serde_json::to_vec(&f).unwrap()).unwrap();
        assert!(lesen(&p).is_ok());
        let mut bytes = std::fs::read(&p).unwrap();
        bytes[44..48].copy_from_slice(&0.5_f32.to_le_bytes());
        std::fs::write(&p, bytes).unwrap();
        assert!(
            nachpruefen(&f, &wurzeln, &mut || false)
                .unwrap_err()
                .contains("verändert")
        );
    }

    /// Ein zweites Lesen derselben, unveränderten Familie dekodiert nichts neu — auf einem
    /// Datenträger mit ChangeTime. Kontrolle: Nach einer Änderung wird wieder ganz gelesen und die
    /// Änderung erkannt.
    #[test]
    fn unveraenderte_familie_wird_nicht_erneut_dekodiert() {
        use crate::schnitt::endpruefung::gelesene_bytes;
        let o = crate::testordner::Testordner::neu("familie-gedaechtnis");
        let p = o.join("master.wav");
        let mut w = crate::aufnahme::WavSchreiber::neu(&p, 48_000, 2).unwrap();
        w.schreibe(&[0.25; 96_000]).unwrap();
        w.sichere().unwrap();
        drop(w);
        let p = std::fs::canonicalize(p).unwrap();
        let f = Exportfamilie::neu(p.clone(), pruefe(&p, &p, &mut || false).unwrap(), None);
        let wurzeln = [o.to_path_buf()];
        let a = gelesene_bytes();
        nachpruefen(&f, &wurzeln, &mut || false).unwrap();
        let b = gelesene_bytes();
        assert!(b > a, "das erste Lesen prüft ganz");
        nachpruefen(&f, &wurzeln, &mut || false).unwrap();
        let c = gelesene_bytes();
        if verlaessliche_fassung(&p).is_some() {
            assert_eq!(c, b, "unverändert: keine zweite Dekodierung");
        } else {
            assert!(c > b, "ohne ChangeTime bleibt es bei der Vollprüfung");
        }
        // Kontrolle: geändert wird wieder geprüft — und erkannt.
        let mut bytes = std::fs::read(&p).unwrap();
        bytes[44..48].copy_from_slice(&0.5_f32.to_le_bytes());
        std::fs::write(&p, bytes).unwrap();
        assert!(nachpruefen(&f, &wurzeln, &mut || false).is_err());
        assert!(gelesene_bytes() > c);
    }
}
