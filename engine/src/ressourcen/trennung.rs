//! Quellentrennung als Auftrag: Anbieter, Modellordner, abgeleitete Stems.
//!
//! Analyse-Pfad. Die Rechnung läuft in einem brokerverwalteten Worker
//! (`server/wellen.rs`), startet selbst keinen Thread und prüft den Abbruch
//! zwischen den Rahmen — dieselbe Form wie
//! [`super::spektrogramm::daempfung_schreiben`], von der auch der Zielordner
//! kommt.
//!
//! ## Zwei-Anteil-Anbieter fuer HPSS
//!
//! [`Hpss`] trennt harmonisch von perkussiv und braucht dafür kein Modell: kein
//! Download, keine Gewichte im Baum, 0 Byte auf der Platte. [`ModellExtern`] ist
//! der Platz für ein trainiertes Modell und sagt ehrlich „nicht verfügbar", solange
//! keine Modelldatei unter `<Datenordner>/modelle` liegt.

use std::path::{Path, PathBuf};
use std::time::Instant;

/// Vier getrennte Instrumente statt der beiden HPSS-Anteile.
pub mod instrumente;

use crate::analyze::trennung::{Stems, Trennfehler, differenz_db, rms_db, trenne};

use super::spektrogramm::{Materialherkunft, Materialwahl};
use super::wellenfenster::{Fensterfehler, analyse_fenster_ab, metadaten};

const MIB: u64 = 1024 * 1024;

/// Wie viele Frames höchstens getrennt werden: 60 Sekunden bei 48 kHz.
///
/// Eine Frame- und keine Sekundengrenze. Das Budget hängt an Samples, nicht an
/// Zeit; bei 96 kHz wären 60 Sekunden das Doppelte an Speicher und die Rechnung
/// liefe aus ihrer Zusage heraus.
pub const TRENNUNG_FRAMES_MAX: u64 = 60 * 48_000;

/// Was gleichzeitig im Speicher liegt (gerechnet für 60 s Stereo bei
/// 48 kHz): der dekodierte Puffer 23,0 MB, die Arbeitskopie 23,0 MB, die
/// beiden Stems 46,1 MB und die Betragsmatrix 23,1 MB — zusammen 92 MB,
/// dazu Decoder- und Containerpuffer.
pub const TRENNUNG_ARBEIT_MAX_BYTES: u64 = 160 * MIB;

/// Die Antwort ist eine Handvoll Zahlen und zwei Dateinamen.
pub const TRENNUNG_ERGEBNIS_MAX_BYTES: u64 = 4 * 1024;

/// Kennung des mitgelieferten Verfahrens.
pub const KENNUNG_HPSS: &str = "hpss";

/// Kennung des Platzes für ein trainiertes Modell.
pub const KENNUNG_MODELL: &str = "modell";

/// Drei Fragen und eine Tat. Wie heißt er, was kostet er auf der Platte,
/// kann er gerade, und trenne. Mehr braucht die Oberfläche nicht, und mehr
/// zu verlangen hiesse, einem zweiten Anbieter eine Form vorzuschreiben, die
/// es noch nicht gibt.
pub trait Quellentrenner: Send + Sync {
    /// Der kurze Name auf dem Draht, klein geschrieben und stabil.
    fn kennung(&self) -> &'static str;

    fn name(&self) -> &'static str;

    /// Für ein Verfahren ohne Modell ist das 0 — und genau das zeigt die Oberfläche
    /// auch an.
    fn groesse_bytes(&self) -> u64;

    /// Ob er gerade arbeiten kann. `Err` trägt den Satz, den die Oberfläche
    /// anzeigt — kein Code, keine Abkürzung.
    fn verfuegbar(&self) -> Result<(), String>;

    /// Trennt verschachteltes PCM in zwei Stems.
    ///
    /// `rate` gehört zur Aufgabe und nicht zum Verfahren: Ein trainiertes
    /// Modell erwartet eine feste Abtastrate und muss wissen, ob es
    /// umrechnen muss. Das hier eingebaute Verfahren rechnet in Rahmen und
    /// braucht sie nicht.
    fn trennen(
        &self,
        pcm: &[f32],
        kanaele: usize,
        rate: u32,
        soll_abbrechen: &mut dyn FnMut() -> bool,
    ) -> Result<Stems, Trennfehler>;
}

/// Harmonisch gegen perkussiv, ohne Modell (Fitzgerald 2010).
pub struct Hpss;

impl Quellentrenner for Hpss {
    fn kennung(&self) -> &'static str {
        KENNUNG_HPSS
    }

    fn name(&self) -> &'static str {
        "Harmonisch / perkussiv (ohne Modell)"
    }

    fn groesse_bytes(&self) -> u64 {
        0
    }

    fn verfuegbar(&self) -> Result<(), String> {
        Ok(())
    }

    fn trennen(
        &self,
        pcm: &[f32],
        kanaele: usize,
        _rate: u32,
        soll_abbrechen: &mut dyn FnMut() -> bool,
    ) -> Result<Stems, Trennfehler> {
        trenne(pcm, kanaele, soll_abbrechen)
    }
}

/// Der Platz für ein trainiertes Modell — ohne Modelldatei unbenutzbar.
pub struct ModellExtern;

impl Quellentrenner for ModellExtern {
    fn kennung(&self) -> &'static str {
        KENNUNG_MODELL
    }

    fn name(&self) -> &'static str {
        "Modell (extern)"
    }

    fn groesse_bytes(&self) -> u64 {
        modelldateien().iter().map(|(_, bytes)| bytes).sum()
    }

    fn verfuegbar(&self) -> Result<(), String> {
        Err("nicht verfügbar: Dieser Anbieter liefert keine Instrumentenstems; die UMX-HQ-Instrumententrennung verwendet einen eigenen Vier-Stem-Auftrag.".into())
    }

    fn trennen(
        &self,
        _pcm: &[f32],
        _kanaele: usize,
        _rate: u32,
        _soll_abbrechen: &mut dyn FnMut() -> bool,
    ) -> Result<Stems, Trennfehler> {
        Err(Trennfehler::LeereQuelle)
    }
}

/// Alle Anbieter in der Reihenfolge, in der die Oberfläche sie zeigt.
pub fn anbieter() -> Vec<Box<dyn Quellentrenner>> {
    vec![Box::new(Hpss), Box::new(ModellExtern)]
}

/// Der Anbieter zu einer Kennung, oder `None`.
pub fn anbieter_fuer(kennung: &str) -> Option<Box<dyn Quellentrenner>> {
    anbieter().into_iter().find(|a| a.kennung() == kennung)
}

// ── Der Modellordner ────────────────────────────────────────────────────

/// Wo werkzeugeigene Modelldateien liegen: `<Datenordner>/modelle`.
///
/// Unter dem Datenordner und nicht neben ihm — derselbe Grund wie beim Ordner der
/// abgeleiteten Quellen.
pub fn modellordner() -> PathBuf {
    crate::orte::daten().join("modelle")
}

const SCHALTER: &str = "stems.json";

/// Die Modelldateien im Ordner, mit ihrer Größe. Der Schalter zählt nicht mit.
pub fn modelldateien() -> Vec<(String, u64)> {
    modelldateien_in(&modellordner())
}

/// Dasselbe für einen genannten Ordner — der Weg, auf dem die Tests messen,
/// ohne `HADES_DATEN` für den ganzen Prozess zu verstellen.
fn modelldateien_in(ordner: &Path) -> Vec<(String, u64)> {
    let Ok(eintraege) = std::fs::read_dir(ordner) else {
        return Vec::new();
    };
    let mut liste: Vec<(String, u64)> = eintraege
        .flatten()
        .filter_map(|eintrag| {
            let pfad = eintrag.path();
            if !pfad.is_file() {
                return None;
            }
            let name = pfad.file_name()?.to_string_lossy().to_string();
            if name == SCHALTER {
                return None;
            }
            let bytes = std::fs::metadata(&pfad).ok()?.len();
            Some((name, bytes))
        })
        .collect();
    liste.sort();
    liste
}

/// Ob die Quellentrennung eingeschaltet ist. Vorgabe: aus.
///
/// Gelesen wird bei jedem Aufruf aus der Datei und nicht aus einem
/// Zwischenspeicher.
pub fn aktiv() -> bool {
    aktiv_in(&modellordner())
}

/// Dasselbe für einen genannten Ordner.
fn aktiv_in(ordner: &Path) -> bool {
    let Ok(text) = std::fs::read_to_string(ordner.join(SCHALTER)) else {
        return false;
    };
    let ohne_bom = text.strip_prefix('\u{feff}').unwrap_or(&text);
    serde_json::from_str::<serde_json::Value>(ohne_bom)
        .ok()
        .and_then(|wert| wert.get("aktiv").and_then(serde_json::Value::as_bool))
        .unwrap_or(false)
}

/// Schaltet die Quellentrennung ein oder aus.
pub fn setze_aktiv(an: bool) -> Result<(), String> {
    setze_aktiv_in(&modellordner(), an)
}

/// Dasselbe für einen genannten Ordner.
fn setze_aktiv_in(ordner: &Path, an: bool) -> Result<(), String> {
    let pfad = ordner.join(SCHALTER);
    std::fs::create_dir_all(ordner)
        .map_err(|e| format!("Ordner {} nicht anlegbar: {e}", ordner.display()))?;
    let text = format!("{{\n  \"aktiv\": {an}\n}}\n");
    let neben = pfad.with_extension("json.neu");
    std::fs::write(&neben, text).map_err(|e| format!("Schreiben fehlgeschlagen: {e}"))?;
    std::fs::rename(&neben, &pfad).map_err(|e| format!("Umbenennen fehlgeschlagen: {e}"))?;
    Ok(())
}

/// Entfernt eine werkzeugeigene Modelldatei.
///
/// ## Die Pfadwache
///
/// `name` ist ein Dateiname und kein Pfad: kein Trenner, kein `..`, kein
/// Laufwerksbuchstabe. Und danach wird noch einmal gefragt, ob die Datei
/// wirklich im Modellordner liegt — ein Name kann auf einer Verknüpfung
/// stehen, und `canonicalize` ist die einzige Antwort darauf, die nicht
/// geraten ist.
pub fn modell_entfernen(name: &str) -> Result<u64, String> {
    modell_entfernen_in(&modellordner(), name)
}

/// Dasselbe für einen genannten Ordner.
fn modell_entfernen_in(ordner: &Path, name: &str) -> Result<u64, String> {
    if name.is_empty() || name == SCHALTER || name.contains(['/', '\\', ':']) || name.contains("..")
    {
        return Err("Das ist kein Name einer Modelldatei".to_string());
    }
    let ziel = ordner.join(name);
    if !ziel.is_file() {
        return Err(format!("{name} liegt nicht im Modellordner"));
    }
    let echt = ziel
        .canonicalize()
        .map_err(|e| format!("{name} ist nicht lesbar: {e}"))?;
    let wurzel = ordner
        .canonicalize()
        .map_err(|e| format!("Der Modellordner ist nicht lesbar: {e}"))?;
    if !echt.starts_with(&wurzel) {
        return Err(format!("{name} liegt ausserhalb des Modellordners"));
    }
    let bytes = std::fs::metadata(&echt).map(|m| m.len()).unwrap_or(0);
    std::fs::remove_file(&echt).map_err(|e| format!("{name} nicht entfernbar: {e}"))?;
    Ok(bytes)
}

// ── Der Auftrag ─────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub struct Trennergebnis {
    pub harmonisch: PathBuf,
    pub perkussiv: PathBuf,
    pub anbieter: String,
    pub abtastrate: u32,
    /// Frames der geschriebenen Dateien.
    pub frames: u64,
    pub fenster_s: f64,
    /// Ob die Quelle länger ist als das Trennfenster.
    pub gekuerzt: bool,
    /// Pegel des Restes, den die Summe der Stems gegenüber dem Original
    /// stehen lässt — in dBFS. Das ist die Zahl des Differenzvergleichs.
    pub differenz_db: f64,
    pub original_db: f64,
    pub harmonisch_db: f64,
    pub perkussiv_db: f64,
    pub dauer_ms: u64,
    pub arbeit_bytes: u64,
    pub material: Materialherkunft,
}

/// Der Ordner der abgeleiteten Quellen — derselbe wie bei der spektralen
/// Dämpfung. Zwei Ordner für zwei Wege, die beide „eine neue WAV neben dem
/// Original" bedeuten, wären zwei Orte zum Aufräumen.
pub fn ordner() -> PathBuf {
    super::spektrogramm::ordner()
}

/// Rechnet die Trennung und schreibt beide Stems als 32-Bit-Float-WAV.
///
/// Das Original wird nicht angefasst. Es entstehen zwei neue Quellen;
/// die Oberfläche legt sie auf zwei neue Spuren, und ein Rückgängig nimmt
/// diesen einen Schritt zurück — die Dateien bleiben liegen, wie bei der
/// spektralen Dämpfung auch.
#[cfg(test)]
pub fn trennung_schreiben<'a>(
    quelle: impl Into<super::wellenfenster::Wellenquelle<'a>>,
    ziel_harmonisch: &Path,
    ziel_perkussiv: &Path,
    trenner: &dyn Quellentrenner,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Trennergebnis, Fensterfehler> {
    trennung_schreiben_bereich(
        quelle,
        ziel_harmonisch,
        ziel_perkussiv,
        trenner,
        Materialwahl::default(),
        soll_abbrechen,
    )
}

pub fn trennung_schreiben_bereich<'a>(
    quelle: impl Into<super::wellenfenster::Wellenquelle<'a>>,
    ziel_harmonisch: &Path,
    ziel_perkussiv: &Path,
    trenner: &dyn Quellentrenner,
    materialwahl: Materialwahl,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Trennergebnis, Fensterfehler> {
    let quelle = quelle.into();
    trenner.verfuegbar().map_err(Fensterfehler::Datei)?;
    let info = metadaten(quelle)?;
    if info.abtastrate == 0 {
        return Err(Fensterfehler::KeineAbtastrate);
    }
    let bereich = materialwahl.bereich(info, TRENNUNG_FRAMES_MAX)?;
    let begonnen = Instant::now();
    let puffer = analyse_fenster_ab(
        quelle,
        bereich.von,
        bereich.bis - bereich.von,
        soll_abbrechen,
    )?;
    if soll_abbrechen() {
        return Err(Fensterfehler::Abgebrochen);
    }
    let frames = puffer.frames();
    if frames == 0 {
        return Err(Fensterfehler::UngueltigeAnfrage);
    }
    let material = Materialherkunft::aus(quelle, info, bereich, frames as u64, TRENNUNG_FRAMES_MAX);
    let mut pcm = Vec::new();
    pcm.try_reserve_exact(frames * 2)
        .map_err(|_| Fensterfehler::KeinSpeicher {
            bytes: frames as u64 * 8,
        })?;
    for index in 0..frames {
        let (links, rechts) = puffer.frame(index);
        pcm.push(links);
        pcm.push(rechts);
    }
    drop(puffer);
    if soll_abbrechen() {
        return Err(Fensterfehler::Abgebrochen);
    }

    let stems = trenner
        .trennen(&pcm, 2, info.abtastrate, soll_abbrechen)
        .map_err(nach_fensterfehler)?;
    if soll_abbrechen() {
        return Err(Fensterfehler::Abgebrochen);
    }
    let dauer_ms = begonnen.elapsed().as_millis() as u64;

    // Beide Stems bleiben privat bis derselbe vorhandene Paketcommit beginnt.
    // Die Quellen-/Workerleihe des Aufrufers umfasst auch Sicherung und Cleanup.
    let mut dateien = crate::schnitt::ExportDateien::default();
    let schreiben = (|| {
        for (ziel, pcm) in [
            (ziel_harmonisch, stems.harmonisch.as_slice()),
            (ziel_perkussiv, stems.perkussiv.as_slice()),
        ] {
            if soll_abbrechen() {
                return Err(crate::schnitt::SchnittFehler::Abgebrochen);
            }
            if let Some(ordner) = ziel.parent() {
                std::fs::create_dir_all(ordner).map_err(crate::schnitt::SchnittFehler::Datei)?;
            }
            let temp = dateien.vorbereiten(ziel)?;
            super::spektrogramm::schreibe_wav_temp(&temp, pcm, info.abtastrate, soll_abbrechen)
                .map_err(nach_schnittfehler)?;
        }
        // Letzter Cancelcheck unter Schreibfolge.
        dateien.veroeffentliche(soll_abbrechen)
    })();
    if let Err(e) = schreiben {
        return Err(nach_exportfehler(dateien.bei_fehler(e)));
    }

    // Die Matrix ist `rahmen × BINS` Werte zu vier Byte.
    let rahmen = (crate::analyze::spektrum::FENSTER * 2 + frames)
        .div_ceil(crate::analyze::spektrum::HOP) as u64;
    let arbeit_bytes = (pcm.len() * 4) as u64
        + (stems.harmonisch.len() * 4) as u64
        + (stems.perkussiv.len() * 4) as u64
        + rahmen * crate::analyze::spektrum::BINS as u64 * 4;

    Ok(Trennergebnis {
        harmonisch: ziel_harmonisch.to_path_buf(),
        perkussiv: ziel_perkussiv.to_path_buf(),
        anbieter: trenner.kennung().to_string(),
        abtastrate: info.abtastrate,
        frames: frames as u64,
        fenster_s: frames as f64 / f64::from(info.abtastrate),
        gekuerzt: !material.vollstaendig,
        differenz_db: differenz_db(&pcm, &stems),
        original_db: rms_db(&pcm),
        harmonisch_db: rms_db(&stems.harmonisch),
        perkussiv_db: rms_db(&stems.perkussiv),
        dauer_ms,
        arbeit_bytes,
        material,
    })
}

/// Übersetzt den Fehler der Rechnung in den Fehler des Auftrags.
fn nach_fensterfehler(fehler: Trennfehler) -> Fensterfehler {
    match fehler {
        Trennfehler::Abgebrochen => Fensterfehler::Abgebrochen,
        Trennfehler::KeinSpeicher { bytes } => Fensterfehler::KeinSpeicher { bytes },
        Trennfehler::LeereQuelle => Fensterfehler::UngueltigeAnfrage,
    }
}

/// Der bestehende Paketwriter behaelt Cleanup-/Rollbackfehler als Dateifehler;
/// ausschliesslich ein sauberer Abbruch wird zum terminalen Cancel.
fn nach_exportfehler(fehler: crate::schnitt::SchnittFehler) -> Fensterfehler {
    match fehler {
        crate::schnitt::SchnittFehler::Abgebrochen => Fensterfehler::Abgebrochen,
        e => Fensterfehler::Datei(e.to_string()),
    }
}

fn nach_schnittfehler(fehler: Fensterfehler) -> crate::schnitt::SchnittFehler {
    match fehler {
        Fensterfehler::Abgebrochen => crate::schnitt::SchnittFehler::Abgebrochen,
        e => crate::schnitt::SchnittFehler::Datei(std::io::Error::other(e.to_string())),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn stems_hinter_neunzig_sekunden_belegen_nur_die_tatsaechlichen_frames() {
        let ordner = crate::testordner::Testordner::neu("spaete-stems");
        let quelle = ordner.join("lang.wav");
        let h = ordner.join("h.wav");
        let p = ordner.join("p.wav");
        referenz_wav(&quelle, 8_000, 550.0);
        let mut bytes = std::fs::read(&quelle).unwrap();
        bytes[44..44 + 545 * 8_000 * 4].fill(0);
        std::fs::write(&quelle, &bytes).unwrap();
        let fertig = trennung_schreiben_bereich(
            &quelle,
            &h,
            &p,
            &Hpss,
            Materialwahl {
                von_s: Some(545.0),
                bis_s: Some(546.0),
            },
            &mut || false,
        )
        .unwrap();
        assert_eq!(fertig.frames, 8_000);
        assert_eq!(fertig.material.von_frame, 4_360_000);
        assert_eq!(fertig.material.bis_frame, 4_368_000);
        assert!(!fertig.material.vollstaendig);
        assert_eq!(fertig.material.weiter_ab_s, Some(546.0));
        let a = crate::decode::lade(&h).unwrap();
        let b = crate::decode::lade(&p).unwrap();
        assert_eq!(a.frames(), 8_000);
        assert_eq!(b.frames(), 8_000);
        assert!((0..8_000).any(|i| a.frame(i).0.abs() + b.frame(i).0.abs() > 0.001));
        assert!(fertig.differenz_db < -70.0);
        assert_eq!(std::fs::read(&quelle).unwrap(), bytes);
    }

    /// Dieselbe Mischung wie in `analyze/trennung.rs`, nur als Datei: ein
    /// gehaltener Ton mit Klicks darüber, 16 Bit, stereo.
    fn referenz_wav(pfad: &Path, rate: u32, sekunden: f64) {
        let frames = (f64::from(rate) * sekunden) as u32;
        let daten_bytes = frames * 4;
        let mut datei = std::fs::File::create(pfad).unwrap();
        datei.write_all(b"RIFF").unwrap();
        datei.write_all(&(36 + daten_bytes).to_le_bytes()).unwrap();
        datei.write_all(b"WAVEfmt ").unwrap();
        datei.write_all(&16u32.to_le_bytes()).unwrap();
        datei.write_all(&1u16.to_le_bytes()).unwrap();
        datei.write_all(&2u16.to_le_bytes()).unwrap();
        datei.write_all(&rate.to_le_bytes()).unwrap();
        datei.write_all(&(rate * 4).to_le_bytes()).unwrap();
        datei.write_all(&4u16.to_le_bytes()).unwrap();
        datei.write_all(&16u16.to_le_bytes()).unwrap();
        datei.write_all(b"data").unwrap();
        datei.write_all(&daten_bytes.to_le_bytes()).unwrap();
        let abstand = (f64::from(rate) * 0.25) as u32;
        let mut block: Vec<u8> = Vec::with_capacity(8_192);
        let mut zufall: u32 = 0x1234_5678;
        for i in 0..frames {
            let t = f64::from(i) / f64::from(rate);
            let mut wert = 0.5 * (2.0 * std::f64::consts::PI * 220.0 * t).sin();
            let seit = i % abstand;
            if seit < (f64::from(rate) * 0.003) as u32 {
                zufall = zufall.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
                let rausch = f64::from(zufall >> 8) / f64::from(1u32 << 23) - 1.0;
                let huelle = (-f64::from(seit) / (f64::from(rate) * 0.0005)).exp();
                wert += 0.4 * rausch * huelle;
            }
            let ganz = (wert.clamp(-1.0, 1.0) * 30_000.0) as i16;
            block.extend_from_slice(&ganz.to_le_bytes());
            block.extend_from_slice(&ganz.to_le_bytes());
            if block.len() >= 8_192 {
                datei.write_all(&block).unwrap();
                block.clear();
            }
        }
        datei.write_all(&block).unwrap();
        datei.sync_all().unwrap();
    }

    #[test]
    fn zwei_stems_entstehen_und_das_original_bleibt() {
        let ordner = crate::testordner::Testordner::neu("trennung-dateien");
        let quelle = ordner.join("mischung.wav");
        let ziel_h = ordner.join("abgeleitet").join("mischung-harmonisch.wav");
        let ziel_p = ordner.join("abgeleitet").join("mischung-perkussiv.wav");
        referenz_wav(&quelle, 44_100, 2.0);
        let ergebnis = trennung_schreiben(&quelle, &ziel_h, &ziel_p, &Hpss, &mut || false).unwrap();
        assert!(ziel_h.exists() && ziel_p.exists(), "beide Stems fehlen");
        assert!(quelle.exists(), "das Original bleibt liegen");
        assert_eq!(ergebnis.abtastrate, 44_100);
        assert_eq!(ergebnis.frames, 88_200);
        assert!(!ergebnis.gekuerzt, "zwei Sekunden passen ins Fenster");
        assert_eq!(ergebnis.anbieter, KENNUNG_HPSS);
        println!(
            "gemessen: {} ms, Arbeit {} MiB, Rest {:.1} dBFS, \
             Original {:.1} / harmonisch {:.1} / perkussiv {:.1} dBFS",
            ergebnis.dauer_ms,
            ergebnis.arbeit_bytes / MIB,
            ergebnis.differenz_db,
            ergebnis.original_db,
            ergebnis.harmonisch_db,
            ergebnis.perkussiv_db
        );
        assert!(
            ergebnis.differenz_db < -80.0,
            "die Stems ergeben zusammen nicht mehr das Original: {:.1} dBFS",
            ergebnis.differenz_db
        );
        assert!(
            ergebnis.arbeit_bytes < TRENNUNG_ARBEIT_MAX_BYTES,
            "{} Byte ueber dem Budget",
            ergebnis.arbeit_bytes
        );
    }

    #[test]
    fn ein_abbruch_hinterlaesst_keine_datei() {
        let ordner = crate::testordner::Testordner::neu("trennung-abbruch");
        let quelle = ordner.join("mischung.wav");
        let ziel_h = ordner.join("abgeleitet").join("nie-h.wav");
        let ziel_p = ordner.join("abgeleitet").join("nie-p.wav");
        referenz_wav(&quelle, 44_100, 1.0);
        let fehler = trennung_schreiben(&quelle, &ziel_h, &ziel_p, &Hpss, &mut || true);
        assert!(matches!(fehler, Err(Fensterfehler::Abgebrochen)));
        assert!(!ziel_h.exists() && !ziel_p.exists());
    }

    /// Kein `set_var`. `cargo test` laesst die Tests in Threads
    /// desselben Prozesses laufen; wer dort `HADES_DATEN` verstellt,
    /// verstellt es auch fuer jeden Nachbartest. Der Ordner wird deshalb
    /// als Argument gereicht — die oeffentlichen Fassungen setzen nur
    /// `modellordner()` davor.
    #[test]
    fn der_schalter_steht_auf_aus_und_laesst_sich_umlegen() {
        let ordner = crate::testordner::Testordner::neu("schalter");
        assert!(!aktiv_in(ordner.pfad()), "ohne Datei ist der Schalter aus");
        setze_aktiv_in(ordner.pfad(), true).unwrap();
        assert!(aktiv_in(ordner.pfad()), "nach dem Einschalten ist er an");
        setze_aktiv_in(ordner.pfad(), false).unwrap();
        assert!(!aktiv_in(ordner.pfad()), "und wieder aus");
        // Kontrolle: Ein beschaedigter Schalter ist kein eingeschalteter.
        std::fs::write(ordner.join(SCHALTER), b"kein JSON").unwrap();
        assert!(!aktiv_in(ordner.pfad()));
    }

    #[test]
    fn eine_modelldatei_zaehlt_mit_und_laesst_sich_entfernen() {
        let ordner = crate::testordner::Testordner::neu("modelldatei");
        setze_aktiv_in(ordner.pfad(), true).unwrap();
        assert!(
            modelldateien_in(ordner.pfad()).is_empty(),
            "der Schalter ist keine Modelldatei"
        );
        std::fs::write(ordner.join("modell.onnx"), vec![7u8; 4_096]).unwrap();
        let liste = modelldateien_in(ordner.pfad());
        assert_eq!(liste, vec![("modell.onnx".to_string(), 4_096u64)]);
        assert_eq!(modell_entfernen_in(ordner.pfad(), "modell.onnx"), Ok(4_096));
        assert!(modelldateien_in(ordner.pfad()).is_empty());
        assert!(
            ordner.join(SCHALTER).is_file(),
            "der Schalter bleibt liegen"
        );
        assert!(modell_entfernen_in(ordner.pfad(), "modell.onnx").is_err());
    }

    #[test]
    fn das_modell_ist_ohne_datei_nicht_verfuegbar_und_hpss_schon() {
        let liste = anbieter();
        assert_eq!(liste.len(), 2);
        assert_eq!(liste[0].kennung(), KENNUNG_HPSS);
        assert_eq!(liste[0].groesse_bytes(), 0, "HPSS braucht keine Datei");
        assert!(liste[0].verfuegbar().is_ok());
        let grund = liste[1].verfuegbar().unwrap_err();
        assert!(
            grund.starts_with("nicht verfügbar:"),
            "der Satz sagt es nicht: {grund}"
        );
        assert!(anbieter_fuer("gibtsnicht").is_none());
    }

    #[test]
    fn die_pfadwache_laesst_nichts_ausserhalb_des_ordners_zu() {
        let ordner = crate::testordner::Testordner::neu("pfadwache");
        // Eine Datei neben dem Ordner, die niemand anfassen darf.
        let fremd = ordner.join("geheim.txt");
        std::fs::write(&fremd, b"bleibt").unwrap();
        let unter = ordner.join("modelle");
        std::fs::create_dir_all(&unter).unwrap();
        for name in [
            "",
            SCHALTER,
            "..",
            "../geheim.txt",
            "..\\geheim.txt",
            "unter/ordner.bin",
            "C:\\windows\\system32\\drivers\\etc\\hosts",
        ] {
            assert!(
                modell_entfernen_in(&unter, name).is_err(),
                "{name} haette abgelehnt werden muessen"
            );
        }
        assert!(fremd.is_file(), "die fremde Datei liegt noch da");
        // Kontrolle: Derselbe Weg mit einem erlaubten Namen tut sehr wohl
        // etwas — sonst pruefte die Wache nur, dass nie etwas geschieht.
        std::fs::write(unter.join("erlaubt.bin"), b"weg").unwrap();
        assert_eq!(modell_entfernen_in(&unter, "erlaubt.bin"), Ok(3));
    }
    #[cfg(windows)]
    #[test]
    fn beide_trennungsstems_entstehen_aus_gehaltener_originalgeneration() {
        use crate::ressourcen::quellanker::Quellenhaltung;
        let ordner = crate::testordner::Testordner::neu("trennung-griff");
        let pfad = ordner.join("quelle.wav");
        referenz_wav(&pfad, 44_100, 0.2);
        let a_h = ordner.join("original-h.wav");
        let a_p = ordner.join("original-p.wav");
        trennung_schreiben(&pfad, &a_h, &a_p, &Hpss, &mut || false).unwrap();
        let haltung = Quellenhaltung::nehmen(&pfad, &mut || false).unwrap();
        let ersatz = ordner.join("ersatz.wav");
        let mut b = std::fs::read(&pfad).unwrap();
        b[44..].fill(0);
        std::fs::write(&ersatz, b).unwrap();
        std::fs::rename(&ersatz, &pfad).unwrap();
        let h = ordner.join("gehalten-h.wav");
        let p = ordner.join("gehalten-p.wav");
        trennung_schreiben(&haltung, &h, &p, &Hpss, &mut || false).unwrap();
        assert_eq!(std::fs::read(&h).unwrap(), std::fs::read(&a_h).unwrap());
        assert_eq!(std::fs::read(&p).unwrap(), std::fs::read(&a_p).unwrap());
        let neu_h = ordner.join("neu-h.wav");
        let neu_p = ordner.join("neu-p.wav");
        trennung_schreiben(&pfad, &neu_h, &neu_p, &Hpss, &mut || false).unwrap();
        assert_ne!(std::fs::read(&h).unwrap(), std::fs::read(&neu_h).unwrap());
    }
    #[test]
    fn ableitung_hpss_cancel_im_zweiten_wav_erhaelt_beide_altziele() {
        let ordner = crate::testordner::Testordner::neu("hpss-write-cancel");
        let quelle = ordner.join("quelle.wav");
        let h = ordner.join("h.wav");
        let p = ordner.join("p.wav");
        referenz_wav(&quelle, 48_000, 0.5);
        referenz_wav(&h, 44_100, 0.1);
        referenz_wav(&p, 32_000, 0.1);
        let quelle_vorher = std::fs::read(&quelle).unwrap();
        let h_vorher = std::fs::read(&h).unwrap();
        let p_vorher = std::fs::read(&p).unwrap();
        let mut zweiter_wavblock_gesehen = false;
        let ergebnis = trennung_schreiben(&quelle, &h, &p, &Hpss, &mut || {
            zweiter_wavblock_gesehen |= std::fs::read_dir(ordner.pfad()).unwrap().any(|e| {
                let e = e.unwrap();
                e.file_name().to_string_lossy().starts_with(".p.wav.")
                    && e.metadata().unwrap().len() >= 44 + 65_536
            });
            zweiter_wavblock_gesehen
        });
        assert!(
            matches!(ergebnis, Err(Fensterfehler::Abgebrochen)),
            "{ergebnis:?}"
        );
        assert!(
            zweiter_wavblock_gesehen,
            "Cancel waehrend des realen zweiten WAV"
        );
        assert_eq!(std::fs::read(&h).unwrap(), h_vorher);
        assert_eq!(std::fs::read(&p).unwrap(), p_vorher);
        assert_eq!(std::fs::read(&quelle).unwrap(), quelle_vorher);
        assert_eq!(std::fs::read_dir(ordner.pfad()).unwrap().count(), 3);
    }

    #[cfg(windows)]
    #[test]
    fn ableitung_hpss_zweiter_renamefehler_nimmt_ersten_stem_zurueck() {
        use std::os::windows::fs::OpenOptionsExt;
        let ordner = crate::testordner::Testordner::neu("hpss-paket-ruecknahme");
        let quelle = ordner.join("quelle.wav");
        let h = ordner.join("h.wav");
        let p = ordner.join("p.wav");
        referenz_wav(&quelle, 48_000, 0.2);
        referenz_wav(&h, 44_100, 0.1);
        referenz_wav(&p, 32_000, 0.1);
        let quelle_vorher = std::fs::read(&quelle).unwrap();
        let h_vorher = std::fs::read(&h).unwrap();
        let p_vorher = std::fs::read(&p).unwrap();
        // Echter Windowsgriff erlaubt Lesen/Backup, aber kein DELETE/Rename.
        let gehalten = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(1)
            .open(&p)
            .unwrap();
        let ergebnis = trennung_schreiben(&quelle, &h, &p, &Hpss, &mut || false);
        assert!(
            matches!(ergebnis, Err(Fensterfehler::Datei(_))),
            "{ergebnis:?}"
        );
        assert_eq!(std::fs::read(&h).unwrap(), h_vorher);
        assert_eq!(std::fs::read(&p).unwrap(), p_vorher);
        assert_eq!(std::fs::read(&quelle).unwrap(), quelle_vorher);
        assert_eq!(std::fs::read_dir(ordner.pfad()).unwrap().count(), 3);
        drop(gehalten);
        // Derselbe echte Auftrag darf nach Griffende beide WAVs ersetzen.
        let fertig = trennung_schreiben(&quelle, &h, &p, &Hpss, &mut || false).unwrap();
        assert_eq!(fertig.abtastrate, 48_000);
        assert_eq!(fertig.frames, 9_600);
        assert!(fertig.differenz_db < -80.0);
        assert_ne!(std::fs::read(&h).unwrap(), h_vorher);
        assert_ne!(std::fs::read(&p).unwrap(), p_vorher);
        assert_eq!(std::fs::read(&quelle).unwrap(), quelle_vorher);
        assert_eq!(std::fs::read_dir(ordner.pfad()).unwrap().count(), 3);
    }
}
