//! Der Aufnahmenordner als Quelle für die Schnittfläche.
//!
//! Die Aufnahmen liegen an einem Ort, den die Engine selbst kennt; diese Route
//! nennt sie.
//!
//! Nur lesen: Aufnahmen sind Originale. Hier gibt es deshalb genau ein Verb —
//! `GET`.

use std::path::{Path, PathBuf};
use std::sync::Arc;

use axum::extract::{Query, State};
use axum::http::{StatusCode, header};
use axum::response::{IntoResponse, Response};
use tracing::{error, warn};

use super::state::AppState;

/// Je Datei wird der Kopf geprobt (`symphonia`, ohne Dekodieren); bei einem
/// Ordner mit tausend Mitschnitten wäre die Antwort sonst sekundenlang
/// unterwegs, während die Oberfläche wartet. Wer so viele hat, arbeitet
/// ohnehin über die Bibliothek mit ihrer Abfragesprache.
const HOECHSTENS: usize = 200;

/// Die eine Antwort für alles, was nicht herausgegeben wird — wie bei `/projekt`
/// und `/wellenform-datei`.
const NICHTS: &str = "Aufnahmen nicht lesbar";

/// Wo die Aufnahmen liegen. Über `HADES_AUFNAHMEN` umstellbar.
///
/// Dieselbe Regel wie in `recStart`.
pub fn ordner() -> PathBuf {
    crate::orte::aufnahmen()
}

/// Derselbe Ordner, aber als absoluter Pfad für die Anzeige.
///
/// Die Vorgabe ist `aufnahmen` relativ zum Arbeitsverzeichnis. Genau dieser Text
/// stünde sonst in der Oberfläche, wenn dort steht, wo noch nichts liegt.
fn ordner_zum_zeigen() -> String {
    let roh = ordner();
    std::path::absolute(&roh)
        .unwrap_or(roh)
        .to_string_lossy()
        .into_owned()
}

/// Drei Fälle und nicht zwei, weil zwei davon gleich aussehen und verschieden
/// sind. Ein Ordner, den es gibt und der sich trotzdem nicht lesen lässt (Rechte,
/// oder eine Datei an seiner Stelle), ist ein echter Fehler und gehört gesagt.
#[derive(Debug, PartialEq, Eq, Clone, Copy)]
pub enum Zustand {
    /// Gelesen — die Liste ist vollständig, auch wenn sie leer ist.
    Gelesen,
    /// Den Ordner gibt es nicht. Kein Fehler.
    Fehlt,
    /// Es gibt ihn, aber `read_dir` scheitert.
    Unlesbar,
}

impl Zustand {
    /// Das Wort, das auf den Draht geht — die Oberfläche entscheidet daran,
    /// was sie sagt.
    fn wort(self) -> &'static str {
        match self {
            Zustand::Gelesen => "gelesen",
            Zustand::Fehlt => "fehlt",
            Zustand::Unlesbar => "unlesbar",
        }
    }
}

#[derive(Debug)]
pub struct Bestand {
    pub eintraege: Vec<Eintrag>,
    pub zustand: Zustand,
}

/// Ein Eintrag der Liste.
///
/// Der volle Pfad gehört dazu: Die Schnittfläche legt ihn in den Clip, und die
/// Welle wird darüber geholt (`/wellenform-datei`). Ohne ihn wäre die Liste eine
/// Anzeige, aus der sich nichts ziehen liesse.
#[derive(serde::Serialize, Debug, PartialEq)]
pub struct Eintrag {
    /// Der Dateiname ohne Endung — das, was in der Zeile steht.
    pub name: String,
    /// Der volle Pfad, wie ihn `loadTrack` und `/wellenform-datei` erwarten.
    pub pfad: String,
    /// Die Länge in Sekunden, aus dem Dateikopf. `None`, wenn sie dort
    /// nicht steht — dann bekommt der Clip die Notlänge, wie bei einem
    /// Bibliothekseintrag ohne Dauer.
    #[serde(rename = "dauerS", skip_serializing_if = "Option::is_none")]
    pub dauer_s: Option<f64>,
    /// Wann zuletzt geschrieben, für die Reihenfolge und die Anzeige.
    #[serde(rename = "zeitMs")]
    pub zeit_ms: u64,
    pub bytes: u64,
}

/// Alle Aufnahmen in diesem Ordner, neueste zuerst — und wie es um
/// ihn steht.
///
/// Eine Stelle, drei Fälle.
///
/// Die Reihenfolge ist die für diesen Ort richtige: Wer gerade mitgeschnitten hat,
/// will seine Aufnahme oben sehen, nicht unter „A".
pub fn lies(ordner: &Path) -> Bestand {
    let eintraege = match std::fs::read_dir(ordner) {
        Ok(e) => e,
        Err(_) => {
            let da = ordner.try_exists().unwrap_or(false);
            return Bestand {
                eintraege: Vec::new(),
                zustand: if da {
                    Zustand::Unlesbar
                } else {
                    Zustand::Fehlt
                },
            };
        }
    };
    let pfade: Vec<PathBuf> = eintraege
        .flatten()
        .map(|e| e.path())
        .filter(|p| crate::bibliothek::ist_audiodatei(p))
        .collect();
    Bestand {
        eintraege: neueste(pfade, HOECHSTENS),
        zustand: Zustand::Gelesen,
    }
}

/// Die jüngsten `hoechstens` dieser Dateien als Einträge. Erst nach Zeit sortieren, dann die Köpfe lesen: Sonst kostete ein
/// Ordner mit tausend Dateien tausend Proben, von denen 800 weggeworfen würden.
fn neueste(mut pfade: Vec<PathBuf>, hoechstens: usize) -> Vec<Eintrag> {
    pfade.sort_by_cached_key(|p| (std::cmp::Reverse(zeit_ms_von(p)), p.clone()));
    pfade.truncate(hoechstens);
    pfade.iter().filter_map(|p| eintrag_von(p)).collect()
}

/// So viele geformte Stimmen stehen in der Antwort.
const STIMMEN_HOECHSTENS: usize = 40;

/// Hörproben („-stimmprobe-“) gehören nicht dazu: Sie werden aufgeräumt.
fn geformt_aus(pfad: &Path) -> Option<&str> {
    let (quelle, abdruck) = pfad.file_stem()?.to_str()?.rsplit_once("-stimme-")?;
    (crate::bibliothek::ist_audiodatei(pfad)
        && abdruck.len() == 16
        && abdruck.bytes().all(|b| b.is_ascii_hexdigit())
        && !quelle.is_empty())
    .then_some(quelle)
}

/// Die im Schnitt geformten Stimmen aus dem Ordner des Abgeleiteten, jüngste zuerst, mit dem Namen ihrer Quelle. Fehlt der
/// Ordner, ist die Liste leer: Dann hat noch niemand eine geformt.
fn geformte_stimmen(ordner: &Path) -> Vec<Eintrag> {
    let pfade = std::fs::read_dir(ordner)
        .into_iter()
        .flatten()
        .flatten()
        .map(|e| e.path())
        .filter(|p| geformt_aus(p).is_some())
        .collect();
    let mut liste = neueste(pfade, STIMMEN_HOECHSTENS);
    for e in &mut liste {
        if let Some(quelle) = geformt_aus(Path::new(&e.pfad)).map(str::to_owned) {
            e.name = quelle;
        }
    }
    liste
}

/// `0`, wenn das Dateisystem keine Zeit liefert — dann steht sie hinten.
fn zeit_ms_von(pfad: &Path) -> u64 {
    std::fs::metadata(pfad)
        .and_then(|d| d.modified())
        .ok()
        .and_then(|t| t.duration_since(std::time::UNIX_EPOCH).ok())
        .map(|d| u64::try_from(d.as_millis()).unwrap_or(u64::MAX))
        .unwrap_or(0)
}

/// Was von einer Datei in die Liste kommt — oder `None`, wenn sie sich
/// nicht öffnen lässt.
///
/// Der Kopf wird mit demselben Leser gelesen wie in der Bibliothek
/// (`bibliothek::lies_kopf`, `symphonia` ohne Dekodieren). Eine eigene
/// Dauerberechnung hier wäre eine zweite Zahl für dieselbe Datei.
fn eintrag_von(pfad: &Path) -> Option<Eintrag> {
    let daten = std::fs::metadata(pfad).ok()?;
    if !daten.is_file() {
        return None;
    }
    let kopf = crate::bibliothek::lies_kopf(pfad)?;
    Some(Eintrag {
        name: kopf.name,
        pfad: kopf.pfad,
        dauer_s: kopf.dauer_s,
        zeit_ms: zeit_ms_von(pfad),
        bytes: daten.len(),
    })
}

/// Wonach `GET /aufnahmen` gefragt wird.
#[derive(serde::Deserialize)]
pub(super) struct ListeAnfrage {
    #[serde(default)]
    pub(super) token: String,
}

/// `GET /aufnahmen` — die Liste, neueste zuerst.
///
/// Mit Token, wie `/projekte`: Ohne wäre das eine Aufstellung dessen, was
/// jemand aufgenommen hat, samt Pfaden auf seiner Platte.
pub(super) async fn liste(
    State(state): State<Arc<AppState>>,
    Query(a): Query<ListeAnfrage>,
) -> Response {
    if !state.token_stimmt(&a.token) {
        return (StatusCode::NOT_FOUND, NICHTS).into_response();
    }
    // Auch ein fehlender Ordner ist 200. Ein 404 dafür zwänge die Oberfläche, aus
    // einem HTTP-Code einen Satz zu machen.
    let bestand = lies(&ordner());
    let wo = ordner_zum_zeigen();
    if bestand.zustand == Zustand::Unlesbar {
        warn!(ordner = %wo, "Aufnahmenordner liegt da, laesst sich aber nicht lesen");
    }
    let eintraege = bestand.eintraege;
    match serde_json::to_string(&serde_json::json!({
        "aufnahmen": eintraege,
        "stimmen": geformte_stimmen(&crate::ressourcen::spektrogramm::ordner()),
        "ordner": wo,
        "zustand": bestand.zustand.wort(),
    })) {
        Ok(text) => (
            [
                (header::CONTENT_TYPE, "application/json; charset=utf-8"),
                // Der Ordner ändert sich, während aufgenommen wird.
                (header::CACHE_CONTROL, "no-store"),
            ],
            text,
        )
            .into_response(),
        Err(e) => {
            error!(fehler = %e, "Aufnahmenliste nicht darstellbar");
            (StatusCode::INTERNAL_SERVER_ERROR, "Liste nicht darstellbar").into_response()
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ein WAV mit `laenge_s` Sekunden Stille, 48 kHz, 16 Bit, Mono.
    fn schreibe_wav(pfad: &Path, laenge_s: f64) {
        let rate = 48_000u32;
        let frames = (rate as f64 * laenge_s) as u32;
        let daten = frames * 2;
        let mut b: Vec<u8> = Vec::new();
        b.extend_from_slice(b"RIFF");
        b.extend_from_slice(&(36 + daten).to_le_bytes());
        b.extend_from_slice(b"WAVEfmt ");
        b.extend_from_slice(&16u32.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&(rate * 2).to_le_bytes());
        b.extend_from_slice(&2u16.to_le_bytes());
        b.extend_from_slice(&16u16.to_le_bytes());
        b.extend_from_slice(b"data");
        b.extend_from_slice(&daten.to_le_bytes());
        b.resize(b.len() + daten as usize, 0);
        std::fs::write(pfad, b).expect("Test-WAV");
    }

    fn testordner(marke: &str) -> crate::testordner::Testordner {
        crate::testordner::Testordner::neu(&format!(
            "aufnahmen-{marke}-{:?}",
            std::thread::current().id()
        ))
    }

    #[test]
    fn ein_fehlender_ordner_ist_eine_leere_liste_und_kein_fehler() {
        let weg = std::env::temp_dir().join(format!("hades-gibtsnicht-{}", std::process::id()));
        let _ = std::fs::remove_dir_all(&weg);
        let b = lies(&weg);
        assert!(b.eintraege.is_empty());
        // Der Punkt dieses Tests: nicht nur leer, sondern ausdruecklich `Fehlt`. Die
        // Oberflaeche sagt daraufhin "Noch keine Aufnahmen" - nicht "Ordner nicht lesbar",
        // und schon gar keinen HTTP-Code.
        assert_eq!(
            b.zustand,
            Zustand::Fehlt,
            "ein fehlender Ordner ist kein Fehler"
        );
        assert_eq!(b.zustand.wort(), "fehlt");
    }

    #[test]
    fn ein_unlesbarer_ordner_ist_sehr_wohl_ein_fehler() {
        // Eine Datei an der Stelle des Ordners: `read_dir` scheitert, `try_exists` sagt
        // trotzdem ja. Das trennt die beiden Faelle, ohne Rechte zu verbiegen.
        let basis = testordner("unlesbar");
        let als_datei = basis.join("aufnahmen");
        std::fs::write(&als_datei, b"kein Ordner").expect("Testdatei");
        let b = lies(&als_datei);
        assert!(b.eintraege.is_empty());
        assert_eq!(b.zustand, Zustand::Unlesbar, "das ist kein leerer Ordner");
        assert_eq!(b.zustand.wort(), "unlesbar");
        let _ = std::fs::remove_dir_all(&basis);
    }

    #[test]
    fn der_gezeigte_ordner_ist_absolut() {
        // Die Vorgabe ist `aufnahmen` relativ zum Arbeitsverzeichnis; genau dieser Text
        // stuende sonst in der Oberflaeche. Geprueft wird die Form, nicht die Umgebung -
        // `set_var` ist prozessweit.
        let gezeigt = ordner_zum_zeigen();
        assert!(
            Path::new(&gezeigt).is_absolute(),
            "der Pfad fuer die Anzeige muss absolut sein: {gezeigt}"
        );
        assert!(
            gezeigt.to_lowercase().contains("aufnahmen"),
            "und er muss den Ordner nennen: {gezeigt}"
        );
    }

    #[test]
    fn nur_audiodateien_und_mit_dauer_aus_dem_kopf() {
        let o = testordner("audio");
        schreibe_wav(&o.join("mein-set.wav"), 2.5);
        std::fs::write(o.join("notiz.txt"), b"kein Ton").expect("Beiwerk");
        std::fs::write(o.join("marken.json"), b"{}").expect("Beiwerk");

        let bestand = lies(&o);
        assert_eq!(bestand.zustand, Zustand::Gelesen);
        let liste = bestand.eintraege;
        assert_eq!(
            liste.len(),
            1,
            "nur die WAV gehoert in die Liste: {liste:?}"
        );
        assert_eq!(liste[0].name, "mein-set");
        let dauer = liste[0].dauer_s.expect("Dauer aus dem WAV-Kopf");
        assert!(
            (dauer - 2.5).abs() < 0.01,
            "2,5 s erwartet, gemessen {dauer}"
        );
        assert!(liste[0].pfad.ends_with("mein-set.wav"), "{:?}", liste[0]);

        // Kontrolle: Eine zweite WAV wird sehr wohl gefunden - der Melder
        // filtert nicht einfach alles weg.
        schreibe_wav(&o.join("zweiter-mix.wav"), 1.0);
        assert_eq!(lies(&o).eintraege.len(), 2, "die zweite WAV fehlt");
        let _ = std::fs::remove_dir_all(&o);
    }

    #[test]
    fn geformte_stimmen_heissen_wie_ihre_quelle_und_proben_bleiben_weg() {
        let o = testordner("stimmen");
        schreibe_wav(&o.join("lied-stimme-0123456789abcdef.wav"), 1.5);
        for fremd in [
            "lied-stimmprobe-0123456789abcdef.wav",
            "lied-stimme-kurz.wav",
            "lied-stimme-0123456789abcdeX.wav",
            "-stimme-0123456789abcdef.wav",
            "lied.wav",
        ] {
            schreibe_wav(&o.join(fremd), 0.5);
        }
        let liste = geformte_stimmen(&o);
        assert_eq!(liste.len(), 1, "{liste:?}");
        assert_eq!(liste[0].name, "lied");
        assert!(liste[0].pfad.ends_with("lied-stimme-0123456789abcdef.wav"));
        assert!((liste[0].dauer_s.expect("Dauer") - 1.5).abs() < 0.01);
        assert!(geformte_stimmen(&o.join("gibt-es-nicht")).is_empty());
        let _ = std::fs::remove_dir_all(&o);
    }

    #[test]
    fn neueste_zuerst() {
        let o = testordner("zeit");
        schreibe_wav(&o.join("alt.wav"), 1.0);
        // Zwei Dateien in derselben Millisekunde waeren nicht unterscheidbar;
        // die Zeit wird darum ausdruecklich gesetzt statt gehofft.
        let alt = std::time::SystemTime::UNIX_EPOCH + std::time::Duration::from_secs(1_000_000);
        let f = std::fs::File::options()
            .write(true)
            .open(o.join("alt.wav"))
            .expect("oeffnen");
        f.set_modified(alt).expect("Zeit setzen");
        drop(f);
        schreibe_wav(&o.join("neu.wav"), 1.0);

        let liste = lies(&o).eintraege;
        assert_eq!(liste.len(), 2);
        assert_eq!(
            liste[0].name, "neu",
            "die neuere gehoert nach oben: {liste:?}"
        );
        assert!(liste[0].zeit_ms > liste[1].zeit_ms);
        let _ = std::fs::remove_dir_all(&o);
    }

    #[test]
    fn der_ordner_folgt_hades_aufnahmen_nicht_hades_daten() {
        // Ohne die Variable ist es `aufnahmen` relativ zum Arbeitsverzeichnis - dieselbe
        // Regel wie in `recStart`. Der Test prueft die Form, nicht die Umgebung:
        // `std::env::set_var` ist prozessweit und liefe anderen Tests in die Quere.
        let ohne = PathBuf::from("aufnahmen");
        assert_eq!(ohne.file_name().unwrap(), "aufnahmen");
        assert!(
            !ordner().to_string_lossy().contains("daten\\aufnahmen")
                || std::env::var_os("HADES_AUFNAHMEN").is_some(),
            "der Aufnahmenordner haengt an HADES_AUFNAHMEN, nicht an HADES_DATEN"
        );
    }
}
