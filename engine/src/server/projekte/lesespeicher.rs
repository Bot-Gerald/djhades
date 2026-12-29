//! Geladene Projekte: ein Speicher für alle Leser und alle Schreiber.
//!
//! Die Regel: Solange die Hauptdatei dieselbe ist, wird sie kein zweites Mal gelesen, gestreut oder übersetzt — nicht vom
//! nächsten Leser, nicht vom nächsten Schreiber und nicht vom Folger, der nach jeder Tat hineinsieht. Wiedererkannt wird
//! sie an ihrem [`Dateistempel`]; hat sie sich bewegt, entscheidet der Streuwert ihrer Bytes, ob das Modell noch gilt.
//!
//! Hinein kommt ein Modell auf genau zwei Wegen: geladen aus den Bytes der Hauptdatei (nie aus `.previous`) oder
//! geschrieben und dabei bewiesen gleich dem, was ein Laden ergäbe ([`ablage::Geschrieben::modell`]). Alles geschieht
//! unter dem Projektschloss des Aufrufers.

use super::ablage::{self, Dateistempel};
use crate::projekt::Project;
use std::path::{Path, PathBuf};
use std::sync::{Arc, Mutex, MutexGuard};

/// Höchstens so viele Projekte, je Pfad eines. Im Testbau teilen sich hunderte Tests den Speicher und verdrängten
/// einander die Einträge.
const HOECHSTENS: usize = if cfg!(test) { 256 } else { 2 };

#[derive(Clone)]
pub(super) struct Bekannt {
    pub(super) revision: String,
    pub(super) modell: Arc<Project>,
    pub(super) dauerhaft: bool,
    stempel: Option<Dateistempel>,
}

static PROJEKTE: Mutex<Vec<(PathBuf, Bekannt)>> = Mutex::new(Vec::new());

fn projekte() -> MutexGuard<'static, Vec<(PathBuf, Bekannt)>> {
    PROJEKTE.lock().unwrap_or_else(|gift| gift.into_inner())
}

/// Der Eintrag eines Pfads; zuletzt Benutztes steht hinten und wird zuletzt verdrängt.
fn finde(pfad: &Path) -> Option<Bekannt> {
    let mut liste = projekte();
    let i = liste.iter().position(|(p, _)| p == pfad)?;
    let eintrag = liste.remove(i);
    let bekannt = eintrag.1.clone();
    liste.push(eintrag);
    Some(bekannt)
}

fn merke(pfad: &Path, bekannt: Bekannt) {
    let mut liste = projekte();
    liste.retain(|(p, _)| p != pfad);
    while liste.len() >= HOECHSTENS {
        liste.remove(0);
    }
    liste.push((pfad.to_path_buf(), bekannt));
}

/// Das Projekt der Hauptdatei, wie sie jetzt daliegt — ohne sie zu lesen. `None`: nicht bekannt, bewegt, oder der
/// Datenträger führt keine ChangeTime.
pub(super) fn an_der_datei(pfad: &Path) -> Option<Bekannt> {
    let bekannt = finde(pfad)?;
    let stempel = bekannt.stempel?;
    (ablage::stempel(pfad) == Some(stempel)).then_some(bekannt)
}

/// Das Projekt zu genau den eben gelesenen Bytes (`revision`). Der neue Stempel gilt ab jetzt.
pub(super) fn an_den_bytes(
    pfad: &Path,
    revision: &str,
    stempel: Option<Dateistempel>,
) -> Option<Bekannt> {
    let mut bekannt = finde(pfad).filter(|b| b.revision == revision)?;
    bekannt.stempel = stempel;
    bekannt.dauerhaft = false;
    merke(pfad, bekannt.clone());
    Some(bekannt)
}

pub(super) fn geladen(
    pfad: &Path,
    revision: &str,
    modell: &Arc<Project>,
    stempel: Option<Dateistempel>,
) {
    merke(
        pfad,
        Bekannt {
            revision: revision.to_string(),
            modell: Arc::clone(modell),
            dauerhaft: false,
            stempel,
        },
    );
}

/// Merkt, was ein Schreiben hinterlassen hat, und nennt die neue Revision. Ohne den Beweis, dass ein Laden dieses Modell
/// ergäbe, wird der Pfad vergessen: Der nächste Leser lädt die Datei.
pub(super) fn geschrieben(pfad: &Path, stand: ablage::Geschrieben) -> String {
    match stand.modell {
        Some(modell) => merke(
            pfad,
            Bekannt {
                revision: stand.revision.clone(),
                modell: Arc::new(modell),
                dauerhaft: true,
                stempel: stand.stempel,
            },
        ),
        None => vergiss(pfad),
    }
    stand.revision
}

pub(super) fn vergiss(pfad: &Path) {
    projekte().retain(|(p, _)| p != pfad);
}
