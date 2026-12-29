//! Pulte sichern und laden.
//!
//! Steuer-Pfad. Dateizugriff und Befehle an den Ring — nichts davon im Callback.
//!
//! Ein Pult ist ein benannter Schnappschuss des Mischpults: die Mischung (Kanalzüge, Crossfader, Master, Cue,
//! Booth), die Insert-Slots der Kanäle, der Master-Effekt und der Key-Lock je Deck — ohne Tracks, Positionen, Tempo
//! und Sequenzer-Muster. Er liegt als eine Datei je Name unter `daten/pulte/` (`<Name>.pult.json`), versioniert und
//! atomar geschrieben (erst eine Nebendatei, dann umbenannt — ein Absturz mitten im Schreiben lässt die alte Datei
//! stehen).

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

use serde::{Deserialize, Serialize};

use super::super::geraetewechsel;
use super::super::protocol::{
    EffektBericht, ErrorCode, Filterwahl, KanalEffektBericht, Kurvenwahl, Mischung, XfadeSeite,
    xfade_form,
};
use super::super::state::AppState;
use crate::audio::dsp;
use crate::audio::master::{Mastermodus, Masterqualitaet};
use crate::commands::{AudioBefehl, SeqBefehl, Seqadresse};
use crate::deck::{DeckId, MAX_KANAELE};

/// Die Fassung des Formats. Eine Datei mit höherer Version wird nicht still gelesen (sie käme von einer neueren
/// Engine und trüge Felder, die diese nicht kennt); eine ohne Version gilt als beschädigt.
pub const VERSION: u32 = 1;

/// Längster Name in Zeichen.
const MAX_NAME: usize = 48;

/// Die Endung einer Pultdatei, und die der halbfertigen.
const ENDUNG: &str = ".pult.json";
const VORLAEUFIG: &str = ".pult.tmp";

/// Der Fehler eines Befehls: der Code für die Oberfläche und ein ganzer Satz.
pub type PultFehler = (ErrorCode, String);

/// Wo die Pulte liegen: `daten/pulte`, mit `HADES_DATEN` umstellbar (wie die Muster).
pub fn ordner() -> PathBuf {
    crate::orte::daten().join("pulte")
}

/// Der Pultzustand, wie er in der Datei steht. Jedes Feld hat eine Vorgabe (`serde(default)` auf der Struktur, die
/// Vorgabe ist die der Mischung).
#[derive(Debug, Clone, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", default)]
pub struct PultDatei {
    pub effektfolgen: Vec<super::super::effektfolgen::Folge>,
    pub version: u32,
    pub name: String,
    pub aktive_kanaele: u8,
    pub xfade_seite: [XfadeSeite; MAX_KANAELE],
    pub deck_gain_db: [f32; MAX_KANAELE],
    pub deck_trim_db: [f32; MAX_KANAELE],
    pub deck_send: [f32; MAX_KANAELE],
    pub eq: [[f32; 3]; MAX_KANAELE],
    pub isolator: [bool; MAX_KANAELE],
    pub boost_db: [f32; MAX_KANAELE],
    pub cut_db: [f32; MAX_KANAELE],
    pub eq_trennung: [[f32; 2]; MAX_KANAELE],
    pub filter: [f32; MAX_KANAELE],
    pub guete: [f32; MAX_KANAELE],
    pub filter_typ: [Filterwahl; MAX_KANAELE],
    pub pfl: [bool; MAX_KANAELE],
    pub crossfader: f32,
    pub kurve: Kurvenwahl,
    pub kurve_wert: Option<f32>,
    pub cut_in: [f32; 2],
    pub hamster: bool,
    pub master_gain_db: f32,
    pub master_eq: [f32; 3],
    pub master_isolator: bool,
    pub master_filter: f32,
    pub master_guete: f32,
    pub master_filter_typ: Filterwahl,
    pub limiter: u8,
    pub master_modus: Mastermodus,
    pub master_drive_db: f32,
    pub master_qualitaet: Masterqualitaet,
    pub cue_mix: f32,
    pub cue_pegel_db: f32,
    pub booth_pegel_db: f32,
    pub seq_ziel: Option<u8>,
    /// Der Effekt-Slot am Master.
    pub effekt: EffektBericht,
    /// Die Insert-Slots der Kanäle.
    pub kanal_effekte: [KanalEffektBericht; MAX_KANAELE],
    /// Key-Lock je Deck.
    pub keylock: [bool; MAX_KANAELE],
}

impl Default for PultDatei {
    /// Die Vorgabe der Mischung — ein fehlendes Feld der Datei bekommt sie. Die Version steht auf 0: Eine Datei ohne
    /// Version ist keine Pultdatei dieser Reihe.
    fn default() -> Self {
        Self::aus_zustand(
            0,
            "",
            &Mischung::default(),
            EffektBericht::default(),
            [KanalEffektBericht::default(); MAX_KANAELE],
            [false; MAX_KANAELE],
        )
    }
}

impl PultDatei {
    /// Das Pult aus dem Spiegel des Steuerpfads.
    pub fn aus_zustand(
        version: u32,
        name: &str,
        m: &Mischung,
        effekt: EffektBericht,
        kanal_effekte: [KanalEffektBericht; MAX_KANAELE],
        keylock: [bool; MAX_KANAELE],
    ) -> Self {
        Self {
            effektfolgen: Vec::new(),
            version,
            name: name.to_string(),
            aktive_kanaele: m.aktive_kanaele,
            xfade_seite: m.xfade_seite,
            deck_gain_db: m.deck_gain_db,
            deck_trim_db: m.deck_trim_db,
            deck_send: m.deck_send,
            eq: m.eq,
            isolator: m.isolator,
            boost_db: m.boost_db,
            cut_db: m.cut_db,
            eq_trennung: m.eq_trennung,
            filter: m.filter,
            guete: m.guete,
            filter_typ: m.filter_typ,
            pfl: m.pfl,
            crossfader: m.crossfader,
            kurve: m.kurve,
            kurve_wert: m.kurve_wert,
            cut_in: m.cut_in,
            hamster: m.hamster,
            master_gain_db: m.master_gain_db,
            master_eq: m.master_eq,
            master_isolator: m.master_isolator,
            master_filter: m.master_filter,
            master_guete: m.master_guete,
            master_filter_typ: m.master_filter_typ,
            limiter: m.limiter,
            master_modus: m.master_modus,
            master_drive_db: m.master_drive_db,
            master_qualitaet: m.master_qualitaet,
            cue_mix: m.cue_mix,
            cue_pegel_db: m.cue_pegel_db,
            booth_pegel_db: m.booth_pegel_db,
            seq_ziel: m.seq_ziel,
            effekt,
            kanal_effekte,
            keylock,
        }
    }

    /// Schreibt die Pultfelder in eine Mischung — alles Übrige bleibt (Sequenzer-Kanalzug, Testton, Gesamttempo).
    /// Das Kurvenbild kommt aus derselben Funktion wie der Ton (`SetCrossfader`).
    pub fn in_mischung(&self, m: &mut Mischung) {
        m.aktive_kanaele = self.aktive_kanaele;
        m.xfade_seite = self.xfade_seite;
        m.deck_gain_db = self.deck_gain_db;
        m.deck_trim_db = self.deck_trim_db;
        m.deck_send = self.deck_send;
        m.eq = self.eq;
        m.isolator = self.isolator;
        m.boost_db = self.boost_db;
        m.cut_db = self.cut_db;
        m.eq_trennung = self.eq_trennung;
        m.filter = self.filter;
        m.guete = self.guete;
        m.filter_typ = self.filter_typ;
        m.pfl = self.pfl;
        m.crossfader = self.crossfader;
        m.kurve = self.kurve;
        m.kurve_wert = self.kurve_wert;
        m.cut_in = self.cut_in;
        m.hamster = self.hamster;
        m.kurve_bild = dsp::bild(xfade_form(
            self.kurve,
            self.kurve_wert,
            self.cut_in,
            self.hamster,
        ));
        m.master_gain_db = self.master_gain_db;
        m.master_eq = self.master_eq;
        m.master_isolator = self.master_isolator;
        m.master_filter = self.master_filter;
        m.master_guete = self.master_guete;
        m.master_filter_typ = self.master_filter_typ;
        m.limiter = self.limiter;
        m.master_modus = self.master_modus;
        m.master_drive_db = self.master_drive_db;
        m.master_qualitaet = self.master_qualitaet;
        m.cue_mix = self.cue_mix;
        m.cue_pegel_db = self.cue_pegel_db;
        m.booth_pegel_db = self.booth_pegel_db;
        m.seq_ziel = self.seq_ziel;
    }

    /// Ob jede Gleitkommazahl endlich ist und die wenigen Zahlen, an denen ein Index hängt, im Bereich liegen. Die
    /// Wertebereiche der Regler klemmt der Mixer selbst; hier geht es um das, was ihn vergiften könnte.
    fn pruefe(&self) -> Result<(), String> {
        super::super::effektfolgen::pruefe_folgen(&self.effektfolgen)?;
        let flach = |a: &[f32]| a.iter().all(|x| x.is_finite());
        let endlich = flach(&self.deck_gain_db)
            && flach(&self.deck_trim_db)
            && flach(&self.deck_send)
            && self.eq.iter().all(|b| flach(b))
            && flach(&self.boost_db)
            && flach(&self.cut_db)
            && self.eq_trennung.iter().all(|t| flach(t))
            && flach(&self.filter)
            && flach(&self.guete)
            && flach(&[
                self.crossfader,
                self.master_gain_db,
                self.master_filter,
                self.master_guete,
                self.master_drive_db,
                self.cue_mix,
                self.cue_pegel_db,
                self.booth_pegel_db,
            ])
            && flach(&self.cut_in)
            && flach(&self.master_eq)
            && self.kurve_wert.is_none_or(f32::is_finite)
            && flach(&[self.effekt.send, self.effekt.laenge, self.effekt.daempfung])
            && self.effekt.beats.is_finite()
            && self.effekt.bpm.is_finite()
            && self.kanal_effekte.iter().all(|k| {
                flach(&[k.anteil, k.laenge, k.daempfung])
                    && k.beats.is_finite()
                    && k.bpm.is_finite()
            });
        if !endlich {
            return Err("eine Zahl ist nicht endlich".to_string());
        }
        // Dieselben Grenzen wie beim Griff über das Protokoll. Sonst könnte der
        // Spiegel eine Zahl melden, die der Mixer klemmt oder nicht darstellen kann.
        let bereich = |werte: &[f32], min: f32, max: f32, name: &str| -> Result<(), String> {
            if werte
                .iter()
                .all(|wert| wert.is_finite() && (min..=max).contains(wert))
            {
                Ok(())
            } else {
                Err(format!("{name} liegt nicht zwischen {min} und {max}"))
            }
        };
        bereich(
            &self.deck_gain_db,
            super::MIN_GAIN_DB,
            super::MAX_GAIN_DB,
            "Kanalfader",
        )?;
        bereich(
            &self.deck_trim_db,
            super::MIN_TRIM_DB,
            super::MAX_TRIM_DB,
            "Trim",
        )?;
        bereich(&self.deck_send, 0.0, 1.0, "Kanal-Send")?;
        bereich(
            &self.boost_db,
            super::MIN_BOOST_DB,
            super::MAX_BOOST_DB,
            "EQ-Boost",
        )?;
        bereich(&self.cut_db, super::MIN_CUT_DB, super::MAX_CUT_DB, "EQ-Cut")?;
        bereich(&self.filter, -1.0, 1.0, "Kanalfilter")?;
        bereich(&self.guete, dsp::Q_MIN, dsp::Q_MAX, "Filtergüte")?;
        for b in &self.eq {
            bereich(b, 0.0, 1.0, "Kanal-EQ")?;
        }
        for t in &self.eq_trennung {
            bereich(
                &t[..1],
                super::MIN_TRENNUNG_1_HZ,
                super::MAX_TRENNUNG_1_HZ,
                "Tiefe EQ-Trennung",
            )?;
            bereich(
                &t[1..],
                super::MIN_TRENNUNG_2_HZ,
                super::MAX_TRENNUNG_2_HZ,
                "Hohe EQ-Trennung",
            )?;
        }
        bereich(&[self.crossfader], -1.0, 1.0, "Crossfader")?;
        if let Some(wert) = self.kurve_wert {
            bereich(&[wert], 0.0, 1.0, "Crossfader-Kurve")?;
        }
        bereich(&self.cut_in, 0.0, dsp::CUT_IN_MAX, "Crossfader-Totzone")?;
        bereich(
            &[self.master_gain_db],
            super::MIN_MASTER_DB,
            super::MAX_MASTER_DB,
            "Summenregler",
        )?;
        bereich(&self.master_eq, 0.0, 1.0, "Master-EQ")?;
        bereich(&[self.master_filter], -1.0, 1.0, "Masterfilter")?;
        bereich(
            &[self.master_guete],
            dsp::Q_MIN,
            dsp::Q_MAX,
            "Masterfiltergüte",
        )?;
        bereich(&[self.master_drive_db], 0.0, 24.0, "Master-Drive")?;
        bereich(&[self.cue_mix], 0.0, 1.0, "Cue-Mix")?;
        bereich(
            &[self.cue_pegel_db, self.booth_pegel_db],
            super::MIN_GAIN_DB,
            super::MAX_GAIN_DB,
            "Monitorpegel",
        )?;
        bereich(&[self.effekt.send], 0.0, 1.0, "Master-Send")?;
        bereich(&[self.effekt.laenge], 0.0, 20.0, "Master-Effektlänge")?;
        bereich(&[self.effekt.daempfung], 0.0, 1.0, "Master-Effektdämpfung")?;
        if !(0.0..=8.0).contains(&self.effekt.beats) || !(20.0..=300.0).contains(&self.effekt.bpm) {
            return Err("Master-Effekttempo liegt außerhalb seines Bereichs".to_string());
        }
        for k in &self.kanal_effekte {
            bereich(
                &[k.anteil, k.daempfung],
                0.0,
                1.0,
                "Insert-Anteil oder Dämpfung",
            )?;
            bereich(&[k.laenge], 0.0, 20.0, "Insert-Länge")?;
            if !(0.0..=8.0).contains(&k.beats) || !(20.0..=300.0).contains(&k.bpm) {
                return Err("Insert-Effekttempo liegt außerhalb seines Bereichs".to_string());
            }
        }
        if !(1..=MAX_KANAELE as u8).contains(&self.aktive_kanaele) {
            return Err(format!(
                "die Kanalzahl {} liegt nicht zwischen 1 und {MAX_KANAELE}",
                self.aktive_kanaele
            ));
        }
        if self.limiter > 6 {
            return Err(format!("die Limiter-Stufe {} gibt es nicht", self.limiter));
        }
        if self.seq_ziel.is_some_and(|z| usize::from(z) >= MAX_KANAELE) {
            return Err("das Sequenzer-Ziel nennt einen Kanal, den es nicht gibt".to_string());
        }
        Ok(())
    }
}

/// Prüft einen Namen, bevor er einen Dateinamen bildet: Buchstaben, Ziffern, Leerzeichen, Bindestrich, Unterstrich
/// und Punkt — kein Pfadzeichen (`/`, `\`, `:`), kein Punkt am Anfang oder Ende, kein `..`, kein reservierter Name
/// von Windows. Ein Name, der aus dem Ordner herausführen könnte, wird abgewiesen, nicht bereinigt.
pub fn name_pruefen(name: &str) -> Result<String, String> {
    let sauber = name.trim();
    if sauber.is_empty() {
        return Err("Der Name darf nicht leer sein".to_string());
    }
    if sauber.chars().count() > MAX_NAME {
        return Err(format!(
            "Der Name ist zu lang (höchstens {MAX_NAME} Zeichen)"
        ));
    }
    if !sauber
        .chars()
        .all(|c| c.is_alphanumeric() || matches!(c, ' ' | '-' | '_' | '.'))
    {
        return Err(
            "Der Name darf nur Buchstaben, Ziffern, Leerzeichen, Bindestrich, Unterstrich und Punkt enthalten (kein Pfad)"
                .to_string(),
        );
    }
    if sauber.starts_with('.') || sauber.ends_with('.') || sauber.contains("..") {
        return Err("Der Name darf nicht mit einem Punkt beginnen oder enden und keine zwei Punkte enthalten".to_string());
    }
    let stamm = sauber
        .split('.')
        .next()
        .unwrap_or("")
        .trim()
        .to_ascii_uppercase();
    let reserviert = ["CON", "PRN", "AUX", "NUL"].iter().any(|r| stamm == *r)
        || ["COM", "LPT"].iter().any(|p| {
            stamm.strip_prefix(p).is_some_and(|rest| {
                rest.len() == 1 && rest.as_bytes()[0].is_ascii_digit() && rest != "0"
            })
        });
    if reserviert {
        return Err("Dieser Name ist unter Windows für etwas anderes reserviert".to_string());
    }
    Ok(sauber.to_string())
}

/// Namen der vorhandenen Pulte; ein noch fehlender Ordner ist eine leere Liste.
pub fn namen_in(ordner: &Path) -> Result<Vec<String>, PultFehler> {
    let eintraege = match std::fs::read_dir(ordner) {
        Ok(eintraege) => eintraege,
        Err(e) if e.kind() == std::io::ErrorKind::NotFound => return Ok(Vec::new()),
        Err(e) => {
            return Err((
                ErrorCode::BadRequest,
                format!("Pulte lassen sich nicht auflisten: {e}"),
            ));
        }
    };
    let mut namen = Vec::new();
    for eintrag in eintraege {
        let eintrag =
            eintrag.map_err(|e| (ErrorCode::BadRequest, format!("Pultname nicht lesbar: {e}")))?;
        let typ = eintrag.file_type().map_err(|e| {
            (
                ErrorCode::BadRequest,
                format!("Pultdatei nicht lesbar: {e}"),
            )
        })?;
        if !typ.is_file() {
            continue;
        }
        let dateiname = eintrag.file_name();
        let Some(name) = dateiname.to_str().and_then(|s| s.strip_suffix(ENDUNG)) else {
            continue;
        };
        if let Ok(sauber) = name_pruefen(name) {
            namen.push(sauber);
        }
    }
    namen.sort();
    namen.dedup();
    Ok(namen)
}

pub fn namen() -> Result<Vec<String>, PultFehler> {
    namen_in(&ordner())
}

fn datei_in(ordner: &Path, name: &str) -> PathBuf {
    ordner.join(format!("{name}{ENDUNG}"))
}

/// Schreibt atomar: eine Nebendatei mit eindeutigem Namen, dann umbenannt.
fn schreibe_atomar(
    ordner: &Path,
    name: &str,
    inhalt: &str,
    ueberschreiben: bool,
) -> Result<(), String> {
    static LAUFNUMMER: AtomicU64 = AtomicU64::new(0);
    std::fs::create_dir_all(ordner).map_err(|e| format!("Ordner nicht anlegbar: {e}"))?;
    let n = LAUFNUMMER.fetch_add(1, Ordering::Relaxed);
    let vorlaeufig = ordner.join(format!("{name}.{}-{n}{VORLAEUFIG}", std::process::id()));
    std::fs::write(&vorlaeufig, inhalt).map_err(|e| format!("nicht schreibbar: {e}"))?;
    let ziel = datei_in(ordner, name);
    if ueberschreiben {
        std::fs::rename(&vorlaeufig, ziel).map_err(|e| {
            let _ = std::fs::remove_file(&vorlaeufig);
            format!("nicht umbenennbar: {e}")
        })
    } else {
        // Ein Hardlink veröffentlicht die fertig geschriebene Datei atomar,
        // ohne einen vorhandenen Namen zu ersetzen; auch zwei Fenster dürfen
        // bei gleichzeitigem Sichern keine Datei des anderen überschreiben.
        let ergebnis = std::fs::hard_link(&vorlaeufig, ziel).map_err(|e| {
            if e.kind() == std::io::ErrorKind::AlreadyExists {
                "Der Name ist bereits vorhanden. Zum Ersetzen ausdrücklich Ersetzen wählen"
                    .to_string()
            } else {
                format!("nicht ohne Überschreiben veröffentlichbar: {e}")
            }
        });
        let _ = std::fs::remove_file(&vorlaeufig);
        ergebnis
    }
}

/// Liest und prüft eine Pultdatei — ohne etwas zu ändern. Eine fehlende oder unlesbare Datei, kaputtes JSON, eine
/// fehlende oder zu hohe Version und eine unsinnige Zahl sind Fehler mit einem ganzen Satz.
///
/// Die Sätze sagen, was mit der Datei ist, nicht was daraus folgt: Wer liest, um zu laden, ein Startpult zu wählen
/// oder es beim Start zu laden, sagt das selbst.
pub fn lies_in(ordner: &Path, name: &str) -> Result<PultDatei, PultFehler> {
    let name = name_pruefen(name).map_err(|t| (ErrorCode::BadRequest, t))?;
    let pfad = datei_in(ordner, &name);
    let roh = std::fs::read_to_string(&pfad)
        .map_err(|e| (ErrorCode::BadRequest, lesefehler(&name, &e)))?;
    // Ein Byte-Order-Mark (Notepad, PowerShell 5.1) lässt serde_json die ganze Datei abweisen.
    let sauber = roh.strip_prefix('\u{feff}').unwrap_or(&roh);
    let datei: PultDatei = serde_json::from_str(sauber).map_err(|e| {
        (
            ErrorCode::BadRequest,
            format!("Das Pult „{name}“ ist beschädigt: {}", json_fehler(&e)),
        )
    })?;
    if datei.version == 0 {
        return Err((
            ErrorCode::BadRequest,
            format!("Das Pult „{name}“ nennt keine Version"),
        ));
    }
    if datei.version > VERSION {
        return Err((
            ErrorCode::BadRequest,
            format!(
                "Das Pult „{name}“ ist Version {} — diese Engine liest bis Version {VERSION} und lässt es unberührt",
                datei.version
            ),
        ));
    }
    datei.pruefe().map_err(|t| {
        (
            ErrorCode::BadRequest,
            format!("Das Pult „{name}“ ist beschädigt: {t}"),
        )
    })?;
    Ok(datei)
}

/// Ein Lesefehler als Satz. Nur eine fehlende Datei heisst „gibt es nicht“: Eine vorhandene, die sich nicht lesen
/// lässt — gesperrt, ohne Zugriff, kein UTF-8 (etwa in Notepad als ANSI mit Umlaut gespeichert) —, steht in der Liste
/// ([`namen_in`] liest nur den Dateinamen), und „gibt es nicht“ widerspräche ihr.
fn lesefehler(name: &str, e: &std::io::Error) -> String {
    // Windows: ERROR_SHARING_VIOLATION (32) und ERROR_LOCK_VIOLATION (33) bildet die Standardbibliothek auf keine
    // eigene Art ab (`decode_error_kind`); ein anderes Programm hält die Datei.
    let gesperrt = cfg!(windows) && matches!(e.raw_os_error(), Some(32 | 33));
    match e.kind() {
        std::io::ErrorKind::NotFound => format!("Ein Pult „{name}“ gibt es nicht"),
        _ if gesperrt => format!(
            "Das Pult „{name}“ ließ sich nicht lesen: Ein anderes Programm hält die Datei gesperrt"
        ),
        std::io::ErrorKind::PermissionDenied => {
            format!("Das Pult „{name}“ ließ sich nicht lesen: kein Zugriff auf die Datei")
        }
        std::io::ErrorKind::InvalidData => {
            format!("Das Pult „{name}“ ließ sich nicht lesen: Die Datei ist kein UTF-8-Text")
        }
        _ => format!("Das Pult „{name}“ ließ sich nicht lesen: {e}"),
    }
}

/// Ein Fehler von serde_json als deutscher Satzteil mit Zeile und Spalte.
fn json_fehler(e: &serde_json::Error) -> String {
    use serde_json::error::Category;
    let (zeile, spalte) = (e.line(), e.column());
    match e.classify() {
        Category::Syntax => format!("kein gültiges JSON (Zeile {zeile}, Spalte {spalte})"),
        Category::Eof => format!("das JSON bricht vor seinem Ende ab (Zeile {zeile})"),
        Category::Data => {
            format!("ein Wert hat die falsche Form (Zeile {zeile}, Spalte {spalte})")
        }
        Category::Io => format!("nicht lesbar (Zeile {zeile}, Spalte {spalte})"),
    }
}

/// Sichert den jetzigen Pultzustand unter einem neuen Namen; Ersetzen muss ausdrücklich gewählt werden.
#[cfg(test)]
pub fn sichern_in(state: &AppState, ordner: &Path, name: &str) -> Result<(), PultFehler> {
    sichern_in_mit_wahl(state, ordner, name, false)
}

/// Ein kohärenter Snapshot; Ersetzen ist eine ausdrückliche Entscheidung.
pub fn sichern_in_mit_wahl(
    state: &AppState,
    ordner: &Path,
    name: &str,
    ueberschreiben: bool,
) -> Result<(), PultFehler> {
    state.in_audio_spiegel_folge(|| {
        sichern_unter_spiegelschloss(state, ordner, name, ueberschreiben)
    })
}

fn sichern_unter_spiegelschloss(
    state: &AppState,
    ordner: &Path,
    name: &str,
    ueberschreiben: bool,
) -> Result<(), PultFehler> {
    let name = name_pruefen(name).map_err(|t| (ErrorCode::BadRequest, t))?;
    let mut keylock = [false; MAX_KANAELE];
    for d in DeckId::alle() {
        keylock[d.index()] = state.keylock(d);
    }
    let mut datei = PultDatei::aus_zustand(
        VERSION,
        &name,
        &state.mischung(),
        state.effekt(),
        state.kanal_effekte(),
        keylock,
    );
    datei.effektfolgen = state
        .effektfolgen
        .snapshot()
        .into_iter()
        .filter(|f| matches!(f.ziel, crate::audio::EffektZiel::Deck { .. }))
        .collect();
    let json = serde_json::to_string_pretty(&datei).map_err(|e| {
        (
            ErrorCode::BadRequest,
            format!("Pult nicht darstellbar: {e}"),
        )
    })?;
    datei.pruefe().map_err(|t| {
        (
            ErrorCode::BadRequest,
            format!("Pultzustand ist ungültig: {t}"),
        )
    })?;
    schreibe_atomar(ordner, &name, &json, ueberschreiben).map_err(|t| {
        (
            ErrorCode::BadRequest,
            format!("Das Pult „{name}“ ließ sich nicht sichern: {t}"),
        )
    })
}

/// [`sichern_in`] im Ordner der Engine.
pub fn sichern_mit_wahl(
    state: &AppState,
    name: &str,
    ueberschreiben: bool,
) -> Result<(), PultFehler> {
    sichern_in_mit_wahl(state, &ordner(), name, ueberschreiben)
}

/// Welche Befehle zum Pult gehören: Die erschöpfende Einordnung bindet jede Variante des Audio-Protokolls.
/// Ein neuer Audiobefehl ohne Entscheidung führt dadurch zu einem Compilefehler. Nicht dazu gehören: Tracks, Position, Tempo, Schleife, Play (die Decks), die Sequenzer, der
/// Testton und das Mithören — und `Pfl` und `DeckKeylock`, die der Neuaufbau nur „an“ schickt (der frische Mixer steht
/// auf „aus“); ein Laden auf einen laufenden Mixer muss auch „aus“ schicken ([`pult_zustandsbefehle`]).
pub fn ist_pultbefehl(b: &AudioBefehl) -> bool {
    // Kein Auffangarm: Ein neuer Audiobefehl muss ausdrücklich eingeordnet werden.
    match b {
        AudioBefehl::EffektfolgeSetzen(crate::audio::EffektZiel::Deck { .. }, _)
        | AudioBefehl::EffektParam {
            ziel: crate::audio::EffektZiel::Deck { .. },
            ..
        }
        | AudioBefehl::KanaeleSetzen(..)
        | AudioBefehl::XfadeSeite(..)
        | AudioBefehl::DeckGainDb(..)
        | AudioBefehl::DeckTrimDb(..)
        | AudioBefehl::DeckSendGain(..)
        | AudioBefehl::DeckEqTrennung(..)
        | AudioBefehl::DeckEqGain(..)
        | AudioBefehl::DeckFilterTyp(..)
        | AudioBefehl::DeckFilter(..)
        | AudioBefehl::MasterEqGain(..)
        | AudioBefehl::MasterFilter(..)
        | AudioBefehl::LimiterSetzen(..)
        | AudioBefehl::MasterAusgang(..)
        | AudioBefehl::EffektSetzen { .. }
        | AudioBefehl::KanalEffektSetzen { .. }
        | AudioBefehl::Crossfader { .. }
        | AudioBefehl::MasterGainDb(..)
        | AudioBefehl::CueMix(..)
        | AudioBefehl::CuePegel(..)
        | AudioBefehl::BoothPegel(..) => true,
        AudioBefehl::Seq(adresse, befehl) => {
            matches!(adresse, Seqadresse::Global) && matches!(befehl, SeqBefehl::Ziel(_))
        }
        AudioBefehl::EffektfolgeSetzen(crate::audio::EffektZiel::Stimme { .. }, _)
        | AudioBefehl::EffektParam {
            ziel: crate::audio::EffektZiel::Stimme { .. },
            ..
        }
        | AudioBefehl::EffektfolgeTempo(..)
        | AudioBefehl::TestTon(..)
        | AudioBefehl::TestFrequenz(..)
        | AudioBefehl::TestGainDb(..)
        | AudioBefehl::DeckLade(..)
        | AudioBefehl::DeckStreamLade(..)
        | AudioBefehl::DeckStreamFenster(..)
        | AudioBefehl::DeckEntlade(..)
        | AudioBefehl::DeckPlay(..)
        | AudioBefehl::DeckPause(..)
        | AudioBefehl::DeckStop(..)
        | AudioBefehl::DeckStopBei(..)
        | AudioBefehl::DeckSuche(..)
        | AudioBefehl::DeckLoop(..)
        | AudioBefehl::DeckBeatloop(..)
        | AudioBefehl::DeckLoopAus(..)
        | AudioBefehl::DeckLoopNaht(..)
        | AudioBefehl::DeckSlip(..)
        | AudioBefehl::DeckSlipPosition(..)
        | AudioBefehl::DeckPitch(..)
        | AudioBefehl::DeckKeylock(..)
        | AudioBefehl::Pfl(..)
        | AudioBefehl::MonoVorschau(..)
        | AudioBefehl::Satt(..)
        | AudioBefehl::PegelZuruecksetzen
        | AudioBefehl::MikroWege { .. }
        | AudioBefehl::MikroGain(..)
        | AudioBefehl::SeqDeckSetzen(..)
        | AudioBefehl::DateivorschauSetzen(..)
        | AudioBefehl::DateivorschauStop
        | AudioBefehl::ZeitlinienClips(..)
        | AudioBefehl::SchnittPlay(..)
        | AudioBefehl::SchnittMasterDb(..)
        | AudioBefehl::SchnittFrames(..)
        | AudioBefehl::SchnittSpringen(..)
        | AudioBefehl::SchnittEpoche(..)
        | AudioBefehl::SchnittLoop(..)
        | AudioBefehl::SchnittLoopAus
        | AudioBefehl::Zeitmarke(..)
        | AudioBefehl::DeckSpringeRelativ(..)
        | AudioBefehl::DeckTransportMarke(..)
        | AudioBefehl::DeckQuellMarke(..)
        | AudioBefehl::DeckGruppenstart(..)
        // Griffe leben nur, solange die Hand hält: kein Pult trägt sie, kein Neuaufbau stellt sie her.
        | AudioBefehl::GriffDruecken(..)
        | AudioBefehl::GriffLoesen(..)
        | AudioBefehl::GriffTaktFrame { .. }
        | AudioBefehl::GriffTaktDeck { .. }
        | AudioBefehl::GriffTaktSequenzer(..)
        | AudioBefehl::GriffTaktFrei { .. }
        | AudioBefehl::WiederaufbauMarke(..) => false,
    }
}

/// Die Befehle, die der Neuaufbau nur bei Abweichung von der Vorgabe schickt, hier für jedes Deck: PFL und Key-Lock.
/// Auf einem laufenden Mixer gilt auch „aus“.
pub fn pult_zustandsbefehle(p: &PultDatei) -> Vec<AudioBefehl> {
    let mut liste = Vec::with_capacity(2 * MAX_KANAELE);
    for d in DeckId::alle() {
        liste.push(AudioBefehl::DeckKeylock(d, p.keylock[d.index()]));
    }
    for d in DeckId::alle() {
        liste.push(AudioBefehl::Pfl(d, p.pfl[d.index()]));
    }
    liste
}

/// Die Befehle, die ein Pult herstellen: die Pultbefehle der Neuaufbau-Liste (aus derselben Funktion wie nach einem
/// Gerätewechsel) und die Zustandsbefehle. `auf` ist die Momentaufnahme des jetzigen Stands; das Pult wird eingesetzt, die
/// Decks und Sequenzer bleiben, wie sie sind — und werden nicht gebaut (`befehle` baute sonst einen Sequenzer je Deck mit
/// Inhalt „Sequenzer“, rund ein Megabyte).
pub fn pult_befehle(
    mut auf: geraetewechsel::Momentaufnahme,
    p: &PultDatei,
    abtastrate: f32,
) -> Vec<AudioBefehl> {
    let mut m = auf.mischung;
    p.in_mischung(&mut m);
    auf.mischung = m;
    auf.effekt = p.effekt;
    auf.kanal_effekte = p.kanal_effekte;
    auf.effektfolgen.clear();
    auf.seq_decks.clear();
    auf.deck_inhalt = [super::super::protocol::Deckinhalt::default(); MAX_KANAELE];
    let mut liste: Vec<AudioBefehl> = geraetewechsel::befehle(&auf, abtastrate)
        .into_iter()
        .filter(ist_pultbefehl)
        .collect();
    liste.extend(pult_zustandsbefehle(p));
    liste
}

/// Lädt ein Pult: lesen und prüfen (vor jeder Änderung), die Befehle in den Ring, danach den Spiegel nachziehen.
/// Gibt die Zahl der Befehle zurück.
pub fn laden_in(state: &AppState, ordner: &Path, name: &str) -> Result<usize, PultFehler> {
    let pult = lies_in(ordner, name)?;
    super::super::effektfolgen::pruefe_folgen(&pult.effektfolgen)
        .map_err(|e| (ErrorCode::BadRequest, e))?;
    if pult
        .effektfolgen
        .iter()
        .any(|f| !matches!(f.ziel, crate::audio::EffektZiel::Deck { .. }))
    {
        return Err((
            ErrorCode::BadRequest,
            "Pultdateien enthalten nur Deckeffektfolgen".into(),
        ));
    }
    // Erst die Momentaufnahme (sie nimmt den Lesegriff und gibt ihn zurück), dann der Griff zum Senden: Zwei Lesegriffe
    // ineinander sind unter Windows kein harmloser Wiedereintritt, wenn ein Schreiber wartet (`tausche_audio`).
    let auf = geraetewechsel::momentaufnahme(state).ok_or_else(|| {
        (
            ErrorCode::KeinAudio,
            "Audio-Ausgabe läuft nicht".to_string(),
        )
    })?;
    state.in_audio_spiegel_folge(|| {
        let bpm = state.seq_tempo();
        let griff = state.audio();
        let Some(audio) = griff.as_ref() else {
            return Err((
                ErrorCode::KeinAudio,
                "Audio-Ausgabe läuft nicht".to_string(),
            ));
        };
        let mut liste = pult_befehle(auf, &pult, audio.abtastrate as f32);
        // Auch leere neue Folgen nehmen vorhandene Inserts ausdrücklich heraus.
        let folgen = DeckId::alle().into_iter().map(|deck| super::super::effektfolgen::Folge {
            ziel: crate::audio::EffektZiel::Deck { deck },
            effekte: pult.effektfolgen.iter().find(|f| f.ziel == crate::audio::EffektZiel::Deck { deck })
                .map_or_else(Vec::new, |f| f.effekte.clone()),
        }).collect();
        let (fx, staende) = state.effektfolgen.vorbereite(folgen, audio.abtastrate, bpm)
            .map_err(|e| (ErrorCode::BadRequest, e))?;
        liste.extend(fx);
        let anzahl = liste.len();
        if !audio.sende_alle(liste) {
            return Err((
                ErrorCode::Ueberlastet,
                "Befehlspuffer voll — das Pult wurde nicht geladen; der bisherige Zustand bleibt erhalten".to_string(),
            ));
        }
        // Erst jetzt: Alles liegt im Ring. Ein Pult, das nur teilweise ankam, steht nicht im Spiegel.
        state.effektfolgen.merke(staende);
        state.spiegle(|m| pult.in_mischung(m));
        state.setze_effekt(pult.effekt);
        for d in DeckId::alle() {
            state.setze_kanal_effekt(d, pult.kanal_effekte[d.index()]);
            state.setze_keylock(d, pult.keylock[d.index()]);
        }
        Ok(anzahl)
    })
}

/// [`laden_in`] im Ordner der Engine.
pub fn laden(state: &AppState, name: &str) -> Result<usize, PultFehler> {
    laden_in(state, &ordner(), name)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn i8_pultdatei_laesst_die_neuen_bedienwuensche_und_slip_ausserhalb_ihres_umfangs() {
        let p = PultDatei::default();
        let mut m = Mischung::default();
        m.deck_inhalt[1] = super::super::super::protocol::Deckinhalt::Sequenzer;
        m.mono_vorschau = true;
        m.mithoeren.anlage = true;
        m.mithoeren.db = -19.0;
        m.mithoeren.ring_uebergeben = true;
        let vor = (m.deck_inhalt, m.mono_vorschau, m.mithoeren);
        p.in_mischung(&mut m);
        assert_eq!((m.deck_inhalt, m.mono_vorschau, m.mithoeren), vor);
        assert!(!ist_pultbefehl(&AudioBefehl::DeckSlip(DeckId::A, true)));
        assert!(!ist_pultbefehl(&AudioBefehl::DeckSlipPosition(
            DeckId::A,
            17.5
        )));
    }

    #[test]
    fn ein_name_wird_nur_nach_ausdruecklicher_wahl_ersetzt() {
        let ordner = crate::testordner::Testordner::neu("pult-namen");
        assert!(
            namen_in(&ordner.join("fehlt"))
                .expect("leere Liste")
                .is_empty()
        );
        let state = AppState::mit_audio("127.0.0.1:1", None, None, true).expect("stummer Zustand");
        sichern_in(&state, &ordner, "B").expect("B");
        sichern_in(&state, &ordner, "A").expect("A");
        std::fs::write(ordner.join("nicht-ein-pult.txt"), "").expect("Fremddatei");
        assert_eq!(namen_in(&ordner).expect("Liste"), vec!["A", "B"]);
        let pfad = datei_in(&ordner, "A");
        let vorher = std::fs::read(&pfad).expect("Pultdatei");
        state.spiegle(|m| m.master_gain_db = -6.0);
        assert!(sichern_in(&state, &ordner, "A").is_err());
        assert_eq!(std::fs::read(&pfad).expect("Pultdatei"), vorher);
        sichern_in_mit_wahl(&state, &ordner, "A", true).expect("ausdrücklich ersetzen");
        assert_eq!(lies_in(&ordner, "A").expect("lesen").master_gain_db, -6.0);
        assert_ne!(std::fs::read(&pfad).expect("Pultdatei"), vorher);
    }

    #[test]
    fn lesefehler_und_kaputtes_json_sind_deutsche_saetze_ohne_nicht_geladen() {
        let ordner = crate::testordner::Testordner::neu("pult-lesefehler");
        std::fs::write(ordner.join("Kaputt.pult.json"), "{kaputt").expect("Datei");
        std::fs::write(ordner.join("Halb.pult.json"), r#"{"version":1,"#).expect("Datei");
        std::fs::write(
            ordner.join("Falsch.pult.json"),
            r#"{"version":1,"masterGainDb":"laut"}"#,
        )
        .expect("Datei");
        std::fs::write(ordner.join("Ohne.pult.json"), r#"{"limiter":3}"#).expect("Datei");
        // In Notepad als ANSI gespeichert: der Umlaut als einzelnes Byte, kein UTF-8.
        std::fs::write(ordner.join("Ansi.pult.json"), b"{\"name\":\"K\xfchl\"}").expect("Datei");
        let satz = |name: &str| lies_in(&ordner, name).expect_err(name).1;
        assert_eq!(
            satz("Kaputt"),
            "Das Pult „Kaputt“ ist beschädigt: kein gültiges JSON (Zeile 1, Spalte 2)"
        );
        assert!(
            satz("Halb").contains("bricht vor seinem Ende ab"),
            "{}",
            satz("Halb")
        );
        assert!(
            satz("Falsch").contains("falsche Form"),
            "{}",
            satz("Falsch")
        );
        assert_eq!(satz("Ohne"), "Das Pult „Ohne“ nennt keine Version");
        let ansi = satz("Ansi");
        assert!(
            ansi.contains("ließ sich nicht lesen") && ansi.contains("UTF-8"),
            "{ansi}"
        );
        // Die Datei steht in der Liste — der Satz darf ihr nicht widersprechen.
        assert!(
            namen_in(&ordner)
                .expect("Liste")
                .contains(&"Ansi".to_string())
        );
        assert!(!ansi.contains("gibt es nicht"), "{ansi}");
        // Kontrolle: Eine fehlende Datei heisst weiter „gibt es nicht“.
        assert_eq!(satz("Weg"), "Ein Pult „Weg“ gibt es nicht");
        for name in ["Kaputt", "Halb", "Falsch", "Ohne", "Ansi", "Weg"] {
            let s = satz(name);
            assert!(!s.contains("nicht geladen"), "{name}: {s}");
            assert!(!s.contains(" at line "), "{name}: {s}");
        }
    }

    #[cfg(windows)]
    #[test]
    fn eine_gesperrte_pultdatei_heisst_nicht_gibt_es_nicht() {
        use std::os::windows::fs::OpenOptionsExt;
        let ordner = crate::testordner::Testordner::neu("pult-gesperrt");
        let pfad = datei_in(&ordner, "Gesperrt");
        std::fs::write(&pfad, r#"{"version":1}"#).expect("Datei");
        // Teilen 0: Niemand sonst öffnet die Datei, solange der Griff lebt.
        let griff = std::fs::OpenOptions::new()
            .read(true)
            .share_mode(0)
            .open(&pfad)
            .expect("exklusiv geöffnet");
        let satz = lies_in(&ordner, "Gesperrt").expect_err("gesperrt").1;
        drop(griff);
        assert!(satz.contains("gesperrt"), "{satz}");
        assert!(!satz.contains("gibt es nicht"), "{satz}");
        // Kontrolle: Ohne den Griff liest sich dieselbe Datei.
        assert!(lies_in(&ordner, "Gesperrt").is_ok());
    }

    #[test]
    fn falsche_reglerbereiche_werden_vor_dem_laden_abgewiesen() {
        let gueltig = PultDatei::default();
        gueltig
            .pruefe()
            .expect("Vorgabe liegt in den Reglerbereichen");
        let felder = [
            ("masterGainDb", None, 100.0),
            ("masterDriveDb", None, 25.0),
            ("deckGainDb", Some(0), 1.0),
            ("deckTrimDb", Some(0), 100.0),
            ("deckSend", Some(0), 1.1),
            ("filter", Some(0), 2.0),
            ("guete", Some(0), 0.0),
            ("cutIn", Some(0), 1.0),
        ];
        for (feld, index, wert) in felder {
            let mut json = serde_json::to_value(&gueltig).expect("JSON");
            if let Some(i) = index {
                json[feld][i] = serde_json::json!(wert);
            } else {
                json[feld] = serde_json::json!(wert);
            }
            let falsch: PultDatei = serde_json::from_value(json).expect("endliche Zahl");
            assert!(falsch.pruefe().is_err(), "{feld}={wert} wurde akzeptiert");
        }
    }
}
