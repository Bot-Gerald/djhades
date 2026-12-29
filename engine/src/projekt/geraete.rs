//! Die Hades-Beatgeräte im Projekt.
//!
//! Ein Gerät ist ein Eintrag unter `extensions.beatgeraete` plus gewöhnliche
//! Instrumentspuren des globalen Sequenzers, deren Klang eine Gerätestimme ist.
//! Warum unter `extensions`: Das Dokument kennt nur feste Felder; ein neues
//! Feld ginge in einem älteren Stand still verloren, eine Erweiterung behält er.
//!
//! Gelesen wird der Teilbaum typisiert ([`Beatgeraete`]); jedes Feld, das diese Fassung
//! nicht kennt, bleibt über `#[serde(flatten)] rest` erhalten, auch ein Gerät einer
//! unbekannten Art. Was fehlt, ergänzt nur eine Tat, nie das Lesen.
//!
//! Die fünf Taten ([`TATEN`]) rechnen hier auf dem Dokument allein; den Weg über Revision,
//! Datei und Verlauf geht `server/projekte/geraet_taten.rs`.

use super::planung::PEGELBAHNEN;
use super::{
    ChannelSettings, Effect, EffectKind, Instrument, NoteMode, ObjectId, Project, Route, RoutePort,
    Track, TrackContent, VoiceMode,
};
use crate::audio::geraete::{
    self as katalog, GeraeteArt, GeraeteStimme, ParamDef, PresetDef, RolleDef, TROMMEL_TONHOEHE,
};
use serde::{Deserialize, Serialize};
use serde_json::{Map, Value, json};

/// Der Schlüssel unter `extensions`.
pub const SCHLUESSEL: &str = "beatgeraete";
/// Die Fassung des Teilbaums, die diese Engine schreibt.
pub const FASSUNG: u32 = 1;
/// Wie lang ein Gerätename höchstens ist, in Zeichen.
pub const NAME_MAX: usize = 40;
/// Der einzige Besitzer.
pub const BESITZER_GLOBAL: &str = "global";
/// Die Taten dieses Moduls an `PUT /projekt?…&format=bearbeitung`.
pub const TATEN: [&str; 11] = [
    "geraetAnlegen",
    "geraetWerte",
    "geraetPreset",
    "geraetUmbenennen",
    "geraetEntfernen",
    "musterKlang",
    material::TAT,
    super::seqmix::tat::TAT,
    spuren::UMBENENNEN,
    spuren::ENTFERNEN,
    super::bearbeitung::fahrt::TAT,
];

/// Eine einzelne Spur ohne Gerät umbenennen oder herausnehmen.
mod spuren;

/// Die Aufnahme eines Geräts: die Tat `geraetMaterial` für Kokytos.
pub mod material;

/// Klang je Muster: `extensions.musterKlang`, die Tat `musterKlang` und die Tafel für den Plan.
pub mod musterklang;

/// Welche Klangbänke das Stück wirklich spielt.
pub(crate) mod bankbedarf;

/// Die Vorlage „Säurespur“ von `geraetAnlegen`: Charon samt Kette und Sends in einer Tat.
pub const VORLAGE_SAEURESPUR: &str = "saeurespur";

/// Die Säurespur: Charon im Club-Kern (Diodenleiter) ohne eigenen Drive — die Verzerrung übernimmt die Kette.
const SAEURE_WERTE: [(&str, f64); 2] = [("acid.kern", 1.0), ("acid.driveDb", 0.0)];
/// Das Rezept „Knurrend“ des Verzerrers: dieselben Zahlen wie `VERZERRER_REZEPTE` in
/// `ui/js/schnitt-fx-modell.js`.
const KNURREND_MIX: f64 = 0.6;
const KNURREND: [(&str, f64); 8] = [
    ("splitHz", 150.0),
    ("bodyDb", 0.0),
    ("biteHz", 500.0),
    ("distortionDb", 33.0),
    ("hardness", 0.6),
    ("asymmetry", 0.15),
    ("toneHz", 4_500.0),
    ("tightness", 0.5),
];
/// Sends der Spur in den Clubhall (Raum) und das Taktdelay (Delay), linear 0 bis 1 (Hall 0,1, Echo 0,2). Sie
/// greifen hinter dem Fader ab, also hinter der Kette: keine zweite Latenz.
const SAEURE_RAUM: f64 = 0.1;
const SAEURE_DELAY: f64 = 0.2;
/// Busregler des Sequenzers, die die Vorlage nur setzt, wo das Projekt keinen Wert trägt: das Taktdelay auf 3/16
/// (0,75 Schläge) und der Hochpass hinter beiden Rückläufen auf 300 Hz (hält den Bass aus den Fahnen). Kennung,
/// Wert, Wort, Einheit.
const SAEURE_BUSREGLER: [(&str, f64, &str, &str); 2] = [
    ("delay.timeBeats", 0.75, "Das Taktdelay", "Schläge"),
    ("hp.hz", 300.0, "Der Hochpass im Rücklauf", "Hz"),
];

/// Die Vorlage „Breites Pad“: Makaria mit seinem Werkspreset, dahinter die Bewegung als Chorus II.
pub const VORLAGE_BREITES_PAD: &str = "breitespad";
const BREITES_PAD_PRESET: &str = "elysion-breites-pad";
/// Das Rezept „Breites Pad“ der Bewegung: dieselben Zahlen wie `BEWEGUNG_REZEPTE` in
/// `ui/js/schnitt-fx-modell.js`.
const BREITES_PAD_MIX: f64 = 0.45;
const BREITES_PAD: [(&str, f64); 6] = [
    ("stages", 2.0),
    ("rateHz", 0.863),
    ("rateBeats", 0.0),
    ("depth", 1.0),
    ("width", 1.0),
    ("color", 0.1),
];
/// Send in den Clubhall: ein Pad steht weiter hinten als der Bass.
const BREITES_PAD_RAUM: f64 = 0.2;

/// Die Vorlage „Gitarrenwand“: Tisiphone „Wand“, dahinter der Verzerrer als Verstärker samt Lautsprecher.
pub const VORLAGE_GITARRENWAND: &str = "gitarrenwand";
const GITARRENWAND_PRESET: &str = "tisiphone-wand";
/// Der Verzerrer der Gitarrenwand: `bodyDb` −60 nimmt den Körperweg unter `splitHz` heraus (ein Tiefschnitt bei 90 Hz),
/// `toneHz` schneidet hinter der Verzerrung steil ab, wo ein Lautsprecher aufhört.
const GITARRENWAND: [(&str, f64); 8] = [
    ("splitHz", 90.0),
    ("bodyDb", -60.0),
    ("biteHz", 450.0),
    ("distortionDb", 36.0),
    ("hardness", 0.6),
    ("asymmetry", 0.15),
    ("toneHz", 5_000.0),
    ("tightness", 0.5),
];
/// Dahinter ein Kompressor auf 1:1, der nur den Pegel zurücknimmt: Die Verzerrung macht die Wand 8,5 dB
/// lauter. In der Kette statt am Spurpegel, damit ein Presetwechsel am Gerät nicht lauter wird.
const GITARRENWAND_AUSGANG: [(&str, f64); 6] = [
    ("thresholdDbfs", 0.0),
    ("ratio", 1.0),
    ("attackMs", 10.0),
    ("releaseMs", 120.0),
    ("kneeDb", 0.0),
    ("makeupDb", -8.5),
];

#[derive(Clone, Copy, PartialEq, Eq)]
enum Vorlage {
    Saeurespur,
    BreitesPad,
    Gitarrenwand,
}

impl Vorlage {
    const ALLE: [Self; 3] = [Self::Saeurespur, Self::BreitesPad, Self::Gitarrenwand];

    fn kennung(self) -> &'static str {
        match self {
            Self::Saeurespur => VORLAGE_SAEURESPUR,
            Self::BreitesPad => VORLAGE_BREITES_PAD,
            Self::Gitarrenwand => VORLAGE_GITARRENWAND,
        }
    }

    fn name(self) -> &'static str {
        match self {
            Self::Saeurespur => "Säurespur",
            Self::BreitesPad => "Breites Pad",
            Self::Gitarrenwand => "Gitarrenwand",
        }
    }

    fn art(self) -> GeraeteArt {
        match self {
            Self::Saeurespur => GeraeteArt::AcidBass,
            Self::BreitesPad => GeraeteArt::SuperSaw,
            Self::Gitarrenwand => GeraeteArt::Guitar,
        }
    }

    /// Das Preset, wenn der Auftrag keines nennt; `None` heisst das erste des Geräts.
    fn preset(self) -> Option<&'static str> {
        match self {
            Self::Saeurespur => None,
            Self::BreitesPad => Some(BREITES_PAD_PRESET),
            Self::Gitarrenwand => Some(GITARRENWAND_PRESET),
        }
    }

    fn beschreibung(self) -> &'static str {
        match self {
            Self::Saeurespur => "Charon ohne Drive, Verzerrer „Knurrend“, Taktdelay und Clubhall",
            Self::BreitesPad => "Makaria „Breites Pad“, Bewegung Chorus II und Clubhall",
            Self::Gitarrenwand => "Tisiphone „Wand“, Verzerrer mit Lautsprecherschnitt",
        }
    }
}

/// Pegelbereich einer Sequenzerstimme in dB (wie `seqStimmeGainDb` am Draht).
const PEGEL_MIN_DB: f64 = -60.0;
const PEGEL_MAX_DB: f64 = 0.0;
/// Die Choke-Gruppen des Sequenzers.
const CHOKE_GRUPPEN: u8 = 4;

/// Der Teilbaum `extensions.beatgeraete`.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Beatgeraete {
    pub version: u32,
    #[serde(default)]
    pub liste: Vec<Geraet>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// Ein Gerät im Projekt.
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Geraet {
    pub id: String,
    /// Kennung der Geräteart; eine unbekannte bleibt als Text erhalten.
    pub art: String,
    pub name: String,
    pub besitzer: String,
    #[serde(default)]
    pub rollen: Vec<Rollenplatz>,
    #[serde(default, skip_serializing_if = "Option::is_none")]
    pub preset: Option<Presetherkunft>,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

/// Welche Spur eine Rolle trägt. Die Spur kann fehlen (von Hand gelöscht).
#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Rollenplatz {
    pub rolle: String,
    pub spur: ObjectId,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Serialize, Deserialize)]
pub struct Presetherkunft {
    /// `werk` oder `eigen`.
    pub quelle: String,
    pub kennung: String,
    #[serde(default)]
    pub geaendert: bool,
    #[serde(flatten)]
    pub rest: Map<String, Value>,
}

#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Absage {
    /// Der Rumpf hat nicht die verlangte Form (400).
    Form(String),
    Nicht(String),
}

impl Absage {
    pub fn satz(&self) -> &str {
        match self {
            Self::Form(s) | Self::Nicht(s) => s,
        }
    }
}

/// Was eine Tat getan hat: der Satz für den Verlauf und die zusätzlichen Felder der
/// Quittung.
#[derive(Debug, Clone, PartialEq)]
pub struct Ergebnis {
    pub satz: String,
    pub felder: Map<String, Value>,
}

/// Liest den Teilbaum. `None`, wenn das Projekt kein Gerät kennt.
pub fn lesen(p: &Project) -> Result<Option<Beatgeraete>, String> {
    match p.extensions.get(SCHLUESSEL) {
        None => Ok(None),
        Some(wert) => serde_json::from_value(wert.clone())
            .map(Some)
            .map_err(|e| format!("Die Beatgeräte des Projekts sind nicht lesbar: {e}")),
    }
}

/// Schreibt den Teilbaum zurück. Ist die Liste leer und trägt der Teilbaum nichts
/// Fremdes, verschwindet er ganz.
fn schreiben(p: &mut Project, b: &Beatgeraete) -> Result<(), Absage> {
    if b.liste.is_empty() && b.rest.is_empty() {
        p.extensions.remove(SCHLUESSEL);
        return Ok(());
    }
    let wert = serde_json::to_value(b)
        .map_err(|e| Absage::Nicht(format!("Die Beatgeräte sind nicht darstellbar: {e}")))?;
    p.extensions.insert(SCHLUESSEL.into(), wert);
    Ok(())
}

/// Rechnet eine der [`TATEN`] auf dem Dokument. `zufall` ist die Quelle der
/// Gerätekennung (der Server würfelt sie, Tests geben sie fest vor).
///
/// Bei Erfolg steht die Tat im Dokument und `editRevision` ist um eins gestiegen;
/// bei einer Absage ist das Dokument unverändert.
#[cfg(test)]
pub fn tat(p: &mut Project, wunsch: &Value, zufall: u32) -> Result<Ergebnis, Absage> {
    let (neu, ergebnis) = tat_auf(p.clone(), wunsch, zufall)?;
    *p = neu;
    Ok(ergebnis)
}

/// Wie `tat`, auf einem Dokument, das der Aufrufer schon als eigene Kopie hält. Bei einer Absage ist die Kopie
/// verworfen; bei Erfolg kommt sie mit der Tat und der um eins gestiegenen `editRevision` zurück.
pub fn tat_auf(
    mut neu: Project,
    wunsch: &Value,
    zufall: u32,
) -> Result<(Project, Ergebnis), Absage> {
    let tat = wunsch
        .get("tat")
        .and_then(Value::as_str)
        .unwrap_or_default();
    // Eine ausgeschaltete Fahrt wieder ein: `geraetWerte` mit `fahrtenAn` schreibt keinen Wert.
    let nur_fahrten_an =
        tat == "geraetWerte" && wunsch.get("fahrtenAn").is_some_and(|v| !v.is_null());
    let mut ergebnis = match tat {
        "geraetAnlegen" => anlegen(&mut neu, wunsch, zufall)?,
        "geraetWerte" if nur_fahrten_an => fahrten_an(&mut neu, wunsch)?,
        "geraetWerte" => werte(&mut neu, wunsch)?,
        "geraetPreset" => preset_setzen(&mut neu, wunsch)?,
        "geraetUmbenennen" => umbenennen(&mut neu, wunsch)?,
        "geraetEntfernen" => entfernen(&mut neu, wunsch)?,
        "musterKlang" => musterklang::tat_musterklang(&mut neu, wunsch)?,
        material::TAT => material::setzen(&mut neu, wunsch)?,
        super::seqmix::tat::TAT => super::seqmix::tat::anwenden(&mut neu, wunsch)?,
        spuren::UMBENENNEN => spuren::umbenennen(&mut neu, wunsch)?,
        spuren::ENTFERNEN => spuren::entfernen(&mut neu, wunsch)?,
        super::bearbeitung::fahrt::TAT => super::bearbeitung::fahrt::anwenden(&mut neu, wunsch)?,
        _ => {
            return Err(Absage::Form(format!(
                "Die Tat {tat} kennt dieser Weg nicht"
            )));
        }
    };
    // Die Hand hat eine Fahrt überstimmt: Die Bahn geht mit dem Wert aus — im selben Schritt, also mit einem
    // Rückgängig zurück.
    if tat == "geraetWerte" && !nur_fahrten_an {
        let aus = fahrten_aus(&mut neu, wunsch)?;
        if !aus.is_empty() {
            ergebnis.satz = format!("{} · Fahrt aus", ergebnis.satz);
            ergebnis.felder.insert("fahrtenAus".into(), json!(aus));
        }
    }
    // Jede Tat endet in einem gültigen Dokument, oder sie läuft nicht.
    neu.validate()
        .map_err(|grund| Absage::Nicht(format!("Das Projekt nimmt die Tat nicht an: {grund}")))?;
    neu.edit_revision = neu.edit_revision.saturating_add(1);
    Ok((neu, ergebnis))
}

// ── Lesen des Rumpfs ─────────────────────────────────────────────────────

/// Das optionale Feld `muster` einer Tat: `None` fehlt es oder ist `null`.
fn muster_der_tat(wunsch: &Value, tat: &str) -> Result<Option<String>, Absage> {
    match wunsch.get("muster") {
        None | Some(Value::Null) => Ok(None),
        Some(Value::String(m)) => Ok(Some(m.clone())),
        Some(_) => Err(Absage::Form(format!(
            "{tat}: muster ist eine Musterkennung"
        ))),
    }
}

fn text<'a>(wunsch: &'a Value, feld: &str, tat: &str) -> Result<&'a str, Absage> {
    wunsch
        .get(feld)
        .and_then(Value::as_str)
        .ok_or_else(|| Absage::Form(format!("{tat} braucht das Feld {feld}")))
}

/// `was` ist das Wort im Satz der Absage: „Gerätename“ oder „Spurname“.
fn name_pruefen(name: &str, was: &str) -> Result<String, Absage> {
    let name = name.trim();
    let zeichen = name.chars().count();
    if zeichen == 0 || zeichen > NAME_MAX || name.chars().any(char::is_control) {
        return Err(Absage::Nicht(format!(
            "Ein {was} hat 1 bis {NAME_MAX} Zeichen ohne Steuerzeichen."
        )));
    }
    Ok(name.to_string())
}

fn besitzer_pruefen(besitzer: &str) -> Result<(), Absage> {
    if besitzer == BESITZER_GLOBAL {
        return Ok(());
    }
    Err(Absage::Nicht(
        "Beatgeräte gibt es nur im globalen Sequenzer.".into(),
    ))
}

/// „1 Spur“, „11 Spuren“.
fn spuren_wort(n: usize) -> String {
    if n == 1 {
        "1 Spur".into()
    } else {
        format!("{n} Spuren")
    }
}

/// Eine Zahl für Sätze: Dezimalkomma und das Minus der Oberfläche.
fn zahl(wert: f64) -> String {
    format!("{wert}").replace('.', ",").replace('-', "\u{2212}")
}

// ── Gerät und Spuren finden ──────────────────────────────────────────────

fn geraete_oder_absage(p: &Project) -> Result<Beatgeraete, Absage> {
    lesen(p)
        .map_err(Absage::Nicht)?
        .ok_or_else(|| Absage::Nicht("Das Projekt hat kein Beatgerät.".into()))
}

fn geraet_index(b: &Beatgeraete, id: &str) -> Result<usize, Absage> {
    b.liste
        .iter()
        .position(|g| g.id == id)
        .ok_or_else(|| Absage::Nicht(format!("Das Gerät {id} gibt es in diesem Projekt nicht.")))
}

fn bekannte_art(g: &Geraet) -> Result<GeraeteArt, Absage> {
    katalog::art_von_name(&g.art).ok_or_else(|| {
        Absage::Nicht(format!(
            "Diese Fassung kennt die Geräteart „{}“ nicht.",
            g.art
        ))
    })
}

/// Die Spur einer Rolle als Index in `p.tracks` samt Rollendefinition. Die Spur
/// muss da sein und den Klang der Rolle tragen; sonst schriebe eine Tat
/// Gerätewerte in einen fremden Klang.
fn rollenspur(
    p: &Project,
    g: &Geraet,
    art: GeraeteArt,
    rolle: &str,
) -> Result<(usize, &'static RolleDef), Absage> {
    let def = art.def().rolle(rolle).ok_or_else(|| {
        Absage::Nicht(format!(
            "Die Rolle „{rolle}“ gehört nicht zu {}.",
            art.def().anzeigename
        ))
    })?;
    let platz =
        g.rollen.iter().find(|r| r.rolle == rolle).ok_or_else(|| {
            Absage::Nicht(format!("{}: {} hat keine Spur.", g.name, def.anzeigename))
        })?;
    let index = p
        .tracks
        .iter()
        .position(|t| t.id == platz.spur)
        .ok_or_else(|| {
            Absage::Nicht(format!(
                "{}: {} ist ohne Spur (die Spur wurde gelöscht).",
                g.name, def.anzeigename
            ))
        })?;
    match &p.tracks[index].content {
        TrackContent::Instrument { instrument } if instrument.name == def.stimme.name() => {
            Ok((index, def))
        }
        _ => Err(Absage::Nicht(format!(
            "{}: Die Spur von {} trägt nicht mehr den Klang {}.",
            g.name,
            def.anzeigename,
            def.stimme.name()
        ))),
    }
}

/// Wie [`rollenspur`] für Gruppentaten: Eine verwaiste Rolle. Eine Rolle, die das
/// Gerät gar nicht kennt, bleibt eine Absage.
fn rollenspur_oder_verwaist(
    p: &Project,
    g: &Geraet,
    art: GeraeteArt,
    rolle: &str,
    verwaist: &mut Vec<String>,
) -> Result<Option<(usize, &'static RolleDef)>, Absage> {
    match rollenspur(p, g, art, rolle) {
        Ok(gefunden) => Ok(Some(gefunden)),
        Err(absage) if art.def().rolle(rolle).is_some() => {
            verwaist.push(absage.satz().to_string());
            Ok(None)
        }
        Err(absage) => Err(absage),
    }
}

fn instrument_mut(t: &mut Track) -> Option<&mut Instrument> {
    match &mut t.content {
        TrackContent::Instrument { instrument } => Some(instrument),
        _ => None,
    }
}

/// Der Wert eines Presets für einen Parameter einer Rolle, als `f64` aus dem Katalog (nicht über
/// `f32`, damit 0,58 im Dokument 0,58 bleibt). Auch für das Vorweg-Hören eines Presets im Steuerpfad:
/// dieselben Werte wie die Tat.
pub(crate) fn presetwert(preset: &PresetDef, rolle: &str, param: &ParamDef) -> f64 {
    preset
        .abweichungen
        .iter()
        .find(|a| a.rolle == rolle && a.kennung == param.kennung)
        .map_or(param.vorgabe, |a| a.wert)
}

pub(crate) fn presetpegel(preset: &PresetDef, rolle: &str) -> f64 {
    preset
        .pegel_db
        .iter()
        .find(|(r, _)| *r == rolle)
        .map_or(0.0, |(_, db)| *db)
}

/// Die Prüfung selbst steht im Katalog (`wert_pruefen`); hier wird nur die Zahl
/// ohne den Umweg über `f32` gebildet.
fn wert_begrenzen(
    stimme: GeraeteStimme,
    kennung: &str,
    wert: f64,
) -> Result<(f64, Option<String>), String> {
    let (index, _, hinweis) = katalog::wert_pruefen(stimme, kennung, wert)?;
    let p = &katalog::tafel(stimme)[usize::from(index)];
    let gueltig = match p.stufen {
        Some(stufen) => wert.round().clamp(0.0, (stufen.len() - 1) as f64),
        None => wert.clamp(p.min, p.max),
    };
    Ok((gueltig, hinweis))
}

fn pegel_begrenzen(anzeige: &str, db: f64) -> Result<(f64, Option<String>), Absage> {
    if !db.is_finite() {
        return Err(Absage::Nicht(format!(
            "Der Pegel für {anzeige} ist keine endliche Zahl."
        )));
    }
    let gueltig = db.clamp(PEGEL_MIN_DB, PEGEL_MAX_DB);
    let hinweis = (gueltig != db).then(|| {
        format!(
            "Pegel von {anzeige} auf {} dB begrenzt (erlaubt {} bis {} dB).",
            zahl(gueltig),
            zahl(PEGEL_MIN_DB),
            zahl(PEGEL_MAX_DB)
        )
    });
    Ok((gueltig, hinweis))
}

/// Der Schlüssel, unter dem der Server einer Tat die Werte eines eigenen Presets
/// beilegt (`server/projekte/geraet_taten.rs`). Ein Client kann ihn nicht
/// mitschicken: Der Server entfernt ihn aus jedem Rumpf, bevor er selbst liest.
pub const EIGENES_PRESET: &str = "eigenesPreset";

/// Die Werte eines eigenen Presets aus seiner Datei, wie `PUT /beatgeraet-preset`
/// sie ablegt: `{werte: {rolle: {kennung: wert}}, pegelDb: {rolle: dB}}`. Was fehlt,
/// steht auf der Vorgabe der Tafel; ein fehlender Pegel lässt den Spurpegel stehen.
fn eigener_wert(eigen: &Value, rolle: &str, param: &ParamDef) -> f64 {
    eigen
        .pointer(&format!("/werte/{rolle}/{}", param.kennung))
        .and_then(Value::as_f64)
        .map_or(param.vorgabe, |w| match param.stufen {
            Some(stufen) => w.round().clamp(0.0, (stufen.len() - 1) as f64),
            None => w.clamp(param.min, param.max),
        })
}

fn eigener_pegel(eigen: &Value, rolle: &str) -> Option<f64> {
    eigen
        .pointer(&format!("/pegelDb/{rolle}"))
        .and_then(Value::as_f64)
        .filter(|db| db.is_finite())
        .map(|db| db.clamp(PEGEL_MIN_DB, PEGEL_MAX_DB))
}

/// Ob ein Gerät noch genau sein Preset klingt: das Werkspreset aus dem Katalog
/// oder das eigene, dessen Werte der Server unter [`EIGENES_PRESET`] beilegt.
/// Fehlt das eigene (gelöscht, umbenannt), zählt jede Änderung als Abweichung.
fn weicht_ab(p: &Project, g: &Geraet, art: GeraeteArt, eigen: Option<&Value>) -> bool {
    let Some(herkunft) = &g.preset else {
        return true;
    };
    if herkunft.quelle == "eigen" {
        return match eigen {
            Some(eigen) => weicht_von_eigenem_ab(p, g, art, eigen),
            None => true,
        };
    }
    if herkunft.quelle != "werk" {
        return true;
    }
    let Some(preset) = katalog::preset(art, &herkunft.kennung) else {
        return true;
    };
    for platz in &g.rollen {
        let Some(def) = art.def().rolle(&platz.rolle) else {
            continue;
        };
        let Some(spur) = p.tracks.iter().find(|t| t.id == platz.spur) else {
            continue;
        };
        let TrackContent::Instrument { instrument } = &spur.content else {
            continue;
        };
        for param in katalog::tafel(def.stimme) {
            let ist = instrument
                .parameters
                .get(param.kennung)
                .and_then(Value::as_f64)
                .unwrap_or(param.vorgabe);
            if (ist - presetwert(preset, def.rolle, param)).abs() > 1e-9 {
                return true;
            }
        }
        if (spur.channel.gain_db - presetpegel(preset, def.rolle)).abs() > 1e-9 {
            return true;
        }
    }
    false
}

fn weicht_von_eigenem_ab(p: &Project, g: &Geraet, art: GeraeteArt, eigen: &Value) -> bool {
    for platz in &g.rollen {
        let Some(def) = art.def().rolle(&platz.rolle) else {
            continue;
        };
        let Some(spur) = p.tracks.iter().find(|t| t.id == platz.spur) else {
            continue;
        };
        let TrackContent::Instrument { instrument } = &spur.content else {
            continue;
        };
        for param in katalog::tafel(def.stimme) {
            let ist = instrument
                .parameters
                .get(param.kennung)
                .and_then(Value::as_f64)
                .unwrap_or(param.vorgabe);
            if (ist - eigener_wert(eigen, def.rolle, param)).abs() > 1e-9 {
                return true;
            }
        }
        if let Some(db) = eigener_pegel(eigen, def.rolle)
            && (spur.channel.gain_db - db).abs() > 1e-9
        {
            return true;
        }
    }
    false
}

// ── Saat einer Gerätespur ────────────────────────────────────────────────

/// splitmix32, nie 0. Dieselbe Rechnung wie `bausteine::splitmix32` im Klangkern;
/// hier im Steuerpfad, damit der Ladeweg die Saat ohne den Klangkern bilden kann.
/// Der Test `die_spursaat_ist_die_des_klangkerns` hält beide an festen Werten
/// gleich.
const fn splitmix32(x: u32) -> u32 {
    let mut z = x.wrapping_add(0x9E37_79B9);
    z = (z ^ (z >> 16)).wrapping_mul(0x85EB_CA6B);
    z = (z ^ (z >> 13)).wrapping_mul(0xC2B2_AE35);
    z ^= z >> 16;
    if z == 0 { 1 } else { z }
}

fn fnv1a(bytes: &[u8]) -> u32 {
    let mut h: u32 = 0x811C_9DC5;
    for &b in bytes {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    h
}

/// Die Saat einer Gerätespur: `splitmix32(fnv1a(kennung) ^ rollenindex)`, nie 0. Der
/// Rollenindex ist die Stelle der Rolle in der Rollenliste der Geräteart.
pub fn spursaat(geraet_kennung: &str, rollenindex: u8) -> u32 {
    splitmix32(fnv1a(geraet_kennung.as_bytes()) ^ u32::from(rollenindex))
}

/// Gerät und Saat einer Spur: Die Spur gehört einer Rolle eines Geräts bekannter
/// Art. Sonst `None` (dann gilt im Klangkern die Saat aus dem Spurindex).
pub fn saat_der_spur(b: &Beatgeraete, spur: &ObjectId) -> Option<(String, u32)> {
    b.liste.iter().find_map(|g| {
        let art = katalog::art_von_name(&g.art)?;
        let platz = g.rollen.iter().find(|r| &r.spur == spur)?;
        let index = art
            .def()
            .rollen
            .iter()
            .position(|r| r.rolle == platz.rolle)?;
        Some((g.id.clone(), spursaat(&g.id, index as u8)))
    })
}

/// Der Klang einer Gerätespur, wie das Dokument ihn beschreibt.
#[derive(Debug, Clone, PartialEq)]
pub struct Spurklang {
    pub art: GeraeteStimme,
    /// Der Laufzeitblock in der Reihenfolge der Tafel; freie Plätze sind 0.
    pub werte: [f32; katalog::GERAET_PARAM_MAX],
    /// Das Gerät, zu dem die Spur gehört; `None`: Gerätestimme ohne Geräteeintrag.
    pub geraet: Option<String>,
    /// Saat des Rauschens; 0 heisst: keine, der Klangkern mischt sie dann aus dem Spurindex.
    pub saat: u32,
}

/// Der eine Weg vom Dokument in den Klangkern: `Ok(None)`, wenn der Klang der Spur keine
/// Gerätestimme ist; sonst ihr Laufzeitblock aus `instrument.parameters` (Tafel der
/// Gerätestimme, was fehlt steht auf der Vorgabe), ihr Gerät und ihre Spursaat.
///
/// Das Klangladen (`server/seq_klangladen.rs`, `geraeteklang`), der Folger und der
/// Offline-Zwilling (`audio/mustervorhoeren.rs`, `bereite_stimmen`) rufen alle diese eine
/// Funktion.
///
/// Streng wie [`katalog::werte_aus_parametern`]: Eine Kennung ausserhalb der Tafel ist eine
/// Absage mit Satz.
pub fn spurklang(
    geraete: Option<&Beatgeraete>,
    track: &Track,
) -> Result<Option<Spurklang>, String> {
    let TrackContent::Instrument { instrument } = &track.content else {
        return Ok(None);
    };
    let Some(crate::audio::Klangart::Geraet(art)) =
        crate::audio::Klangart::von_name(&instrument.name)
    else {
        return Ok(None);
    };
    let werte = katalog::werte_aus_parametern(art, &instrument.parameters)?;
    let (geraet, saat) = geraete
        .and_then(|b| saat_der_spur(b, &track.id))
        .map_or((None, 0), |(id, saat)| (Some(id), saat));
    Ok(Some(Spurklang {
        art,
        werte,
        geraet,
        saat,
    }))
}

// ── geraetAnlegen ────────────────────────────────────────────────────────

fn anlegen(p: &mut Project, wunsch: &Value, zufall: u32) -> Result<Ergebnis, Absage> {
    const TAT: &str = "geraetAnlegen";
    let art_name = text(wunsch, "art", TAT)?;
    let art = katalog::art_von_name(art_name).ok_or_else(|| {
        let alle: Vec<&str> = GeraeteArt::ALLE.iter().map(|a| a.name()).collect();
        Absage::Nicht(format!(
            "Die Geräteart „{art_name}“ gibt es nicht; bekannt sind {}.",
            alle.join(", ")
        ))
    })?;
    let besitzer = match wunsch.get("besitzer") {
        None | Some(Value::Null) => BESITZER_GLOBAL,
        Some(Value::String(s)) => s.as_str(),
        Some(_) => return Err(Absage::Form(format!("{TAT}: besitzer ist ein Text"))),
    };
    besitzer_pruefen(besitzer)?;
    // Die Vorlage: jede gehört zu genau einem Gerät.
    let vorlage = match wunsch.get("vorlage") {
        None | Some(Value::Null) => None,
        Some(Value::String(v)) => {
            let vorlage = Vorlage::ALLE
                .into_iter()
                .find(|bekannt| bekannt.kennung() == v)
                .ok_or_else(|| {
                    Absage::Nicht(format!(
                        "Die Vorlage „{v}“ gibt es nicht; bekannt sind {}.",
                        Vorlage::ALLE.map(Vorlage::kennung).join(", ")
                    ))
                })?;
            if art != vorlage.art() {
                return Err(Absage::Nicht(format!(
                    "Die Vorlage {} gehört zu {}, nicht zu {}.",
                    vorlage.name(),
                    vorlage.art().def().anzeigename,
                    art.def().anzeigename
                )));
            }
            Some(vorlage)
        }
        Some(_) => return Err(Absage::Form(format!("{TAT}: vorlage ist eine Kennung"))),
    };
    let def = art.def();
    let wunschpreset = match wunsch.get("preset") {
        None | Some(Value::Null) => vorlage.and_then(Vorlage::preset),
        Some(Value::String(kennung)) => Some(kennung.as_str()),
        Some(_) => return Err(Absage::Form(format!("{TAT}: preset ist eine Kennung"))),
    };
    let preset = match wunschpreset {
        None => def
            .presets
            .first()
            .ok_or_else(|| Absage::Nicht(format!("{} hat kein Werkspreset.", def.anzeigename)))?,
        Some(kennung) => katalog::preset(art, kennung).ok_or_else(|| {
            Absage::Nicht(format!(
                "Das Preset „{kennung}“ gehört nicht zu {}.",
                def.anzeigename
            ))
        })?,
    };
    let mut geraete = lesen(p).map_err(Absage::Nicht)?.unwrap_or(Beatgeraete {
        version: FASSUNG,
        liste: Vec::new(),
        rest: Map::new(),
    });
    let name = match wunsch.get("name") {
        None | Some(Value::Null) => vorlage.map_or_else(
            || naechster_name(&geraete, art),
            |v| freier_name(&geraete, v.name()),
        ),
        Some(Value::String(name)) => name_pruefen(name, "Gerätename")?,
        Some(_) => return Err(Absage::Form(format!("{TAT}: name ist ein Text"))),
    };
    let global = p
        .global_sequencer
        .as_ref()
        .ok_or_else(|| Absage::Nicht("Das Projekt hat keinen globalen Sequenzer.".into()))?;
    let besitzer_id = global.id.clone();
    // Die Grenze ist die des Sequenzers (`MAX_STIMMEN`): Instrumentspuren je Besitzer.
    let belegt = global
        .track_ids
        .iter()
        .filter(|id| {
            p.tracks
                .iter()
                .any(|t| &t.id == *id && matches!(t.content, TrackContent::Instrument { .. }))
        })
        .count();
    let frei = crate::audio::MAX_STIMMEN.saturating_sub(belegt);
    if def.rollen.len() > frei {
        return Err(Absage::Nicht(format!(
            "Kein Platz für {}: Es braucht {}, im globalen Sequenzer sind {belegt} von {} belegt, frei sind {frei}.",
            def.anzeigename,
            spuren_wort(def.rollen.len()),
            crate::audio::MAX_STIMMEN
        )));
    }

    // Die Kennung: acht Hexzeichen, bei einer Dopplung (im Projekt irgendwo
    // belegt) die nächste Zahl.
    let mut kennzahl = zufall;
    let id = loop {
        let id = format!("geraet:{kennzahl:08x}");
        if !kennung_belegt(p, &geraete, &id) {
            break id;
        }
        kennzahl = kennzahl.wrapping_add(1);
    };

    let mut hinweise: Vec<String> = Vec::new();
    let choke = if def.rollen.iter().any(|r| r.choke) {
        let gruppe = freie_chokegruppe(p, &global.track_ids);
        if gruppe == 0 {
            hinweise.push(format!(
                "Alle {CHOKE_GRUPPEN} Choke-Gruppen des Sequenzers sind belegt: Hat offen und Hat geschlossen schneiden einander bei {name} nicht ab."
            ));
        }
        gruppe
    } else {
        0
    };

    let mut rollen = Vec::with_capacity(def.rollen.len());
    let mut spuren = Vec::with_capacity(def.rollen.len());
    for rolle in def.rollen {
        let spur_id = ObjectId(format!("{id}:{}", rolle.rolle));
        let mut parameters = super::Parameters::new();
        for param in katalog::tafel(rolle.stimme) {
            parameters.insert(
                param.kennung.into(),
                json!(presetwert(preset, rolle.rolle, param)),
            );
        }
        let track = Track {
            id: spur_id.clone(),
            name: rolle.anzeigename.into(),
            enabled: true,
            deck_id: None,
            color: 0,
            height: 80.0,
            content: TrackContent::Instrument {
                instrument: Instrument {
                    name: rolle.stimme.name().into(),
                    sample_source_id: None,
                    root_note: TROMMEL_TONHOEHE,
                    // Makaria spielt Akkorde über den Pool: Die Spur ist Poly/32 wie der Sollwert des
                    // Klangvertrags; die Stimmenzahl deckelt der Pool selbst (`Merkmale::poly_deckel`).
                    voice_mode: if rolle.stimme.ist_poly() {
                        VoiceMode::Poly
                    } else {
                        VoiceMode::MonoRetrigger
                    },
                    note_mode: if rolle.note_mode == "gate" {
                        NoteMode::Gate
                    } else {
                        NoteMode::OneShot
                    },
                    voice_limit: if rolle.stimme.ist_poly() { 32 } else { 1 },
                    glide_ms: 0.0,
                    choke_group: if rolle.choke { choke } else { 0 },
                    parameters,
                },
            },
            channel: ChannelSettings {
                gain_db: presetpegel(preset, rolle.rolle),
                // Der Send einer neuen Gerätespur steht zu: Die Vorgabe 1,0 schickte jede Spur, auch Kick und Bass,
                // voll ins Echo des Effektpaars und verdoppelte sie live im Achtel. Wer Raum will, stellt den Send
                // selbst; die Vorgabe von `ChannelSettings` bleibt für alte Projekte.
                effect_send: katalog::preset_raum(preset.kennung).unwrap_or(0.0),
                ..ChannelSettings::default()
            },
        };
        rollen.push(Rollenplatz {
            rolle: rolle.rolle.into(),
            spur: spur_id.clone(),
            rest: Map::new(),
        });
        spuren.push(track);
    }
    // Wie jede neue Sequenzerspur (`seq-projekt.js`, `spurAnlegen`): hinter die
    // letzte Spur des Besitzers, ins Hauptarrangement, mit einer Route zum Sequenzer.
    let wurzel = p.root_arrangement_id.clone();
    for track in &spuren {
        if let Some(g) = p.global_sequencer.as_mut() {
            g.track_ids.push(track.id.clone());
        }
        if let Some(a) = p.arrangements.iter_mut().find(|a| a.id == wurzel) {
            a.track_ids.push(track.id.clone());
        }
        p.routes.push(Route {
            id: ObjectId(format!("{}:route", track.id.0)),
            from: RoutePort::Track(track.id.clone()),
            to: RoutePort::GlobalSequencer(besitzer_id.clone()),
            gain_db: 0.0,
            enabled: true,
            pre_fader: false,
        });
        p.tracks.push(track.clone());
    }
    // Eine neue Spur steht gleich so weit offen, wie es zu ihrer Rolle passt.
    for (rolle, spur) in def.rollen.iter().zip(&spuren) {
        let weite = katalog::weite_neuer_spur(rolle, preset);
        if weite > 0.0
            && let Some(g) = p.global_sequencer.as_mut()
        {
            let zug = super::seqmix::SeqMixSpur {
                weite,
                ..Default::default()
            };
            let mix = g.state.mix.get_or_insert_with(Default::default);
            mix.spuren.insert(spur.id.0.clone(), zug);
        }
    }
    let mut geraet = Geraet {
        id,
        art: art.name().into(),
        name: name.clone(),
        besitzer: BESITZER_GLOBAL.into(),
        rollen,
        preset: Some(Presetherkunft {
            quelle: "werk".into(),
            kennung: preset.kennung.into(),
            geaendert: false,
            rest: Map::new(),
        }),
        rest: Map::from_iter([(RAUM_FOLGT.to_owned(), json!(true))]),
    };
    if let Some(vorlage) = vorlage {
        let spur = &spuren
            .first()
            .ok_or_else(|| Absage::Nicht(format!("{} hat keine Spur.", def.anzeigename)))?
            .id;
        match vorlage {
            Vorlage::Saeurespur => saeurespur_anwenden(p, spur, &mut hinweise)?,
            Vorlage::BreitesPad => breites_pad_anwenden(p, spur, &mut hinweise)?,
            Vorlage::Gitarrenwand => gitarrenwand_anwenden(p, spur)?,
        }
        // Drive 0 statt des Presetwerts.
        let geaendert = weicht_ab(p, &geraet, art, None);
        if let Some(herkunft) = geraet.preset.as_mut() {
            herkunft.geaendert = geaendert;
        }
    }
    geraete.liste.push(geraet.clone());
    schreiben(p, &geraete)?;

    let mut felder = Map::new();
    felder.insert("geraet".into(), json!(geraet));
    // Die Spuren, wie sie im Dokument stehen (mit der Kette der Vorlage).
    let spuren: Vec<&Track> = spuren
        .iter()
        .filter_map(|s| p.tracks.iter().find(|t| t.id == s.id))
        .collect();
    felder.insert("spuren".into(), json!(spuren));
    felder.insert("hinweise".into(), json!(hinweise));
    let satz = if let Some(vorlage) = vorlage {
        felder.insert("vorlage".into(), json!(vorlage.kennung()));
        format!(
            "{name} eingesetzt ({}: {})",
            spuren_wort(spuren.len()),
            vorlage.beschreibung()
        )
    } else {
        format!("{name} eingesetzt ({})", spuren_wort(spuren.len()))
    };
    Ok(Ergebnis { satz, felder })
}

/// Die Säurespur auf der eben angelegten Charon-Spur: Kern und Drive, der Verzerrer mit dem Rezept „Knurrend“
/// in ihrer seriellen Effektfolge, ihre Sends in Clubhall und Taktdelay; die Busregler nur dort, wo das Projekt
/// keinen Wert trägt (ein gesetzter bleibt und bekommt einen Hinweis). Teil der einen Tat `geraetAnlegen`.
fn saeurespur_anwenden(
    p: &mut Project,
    spur: &ObjectId,
    hinweise: &mut Vec<String>,
) -> Result<(), Absage> {
    let fehlt = || Absage::Nicht("Die Spur der Säurespur fehlt.".into());
    {
        let track = p
            .tracks
            .iter_mut()
            .find(|t| &t.id == spur)
            .ok_or_else(fehlt)?;
        let instrument = instrument_mut(track).ok_or_else(fehlt)?;
        for (kennung, wert) in SAEURE_WERTE {
            let (gueltig, _) =
                wert_begrenzen(GeraeteStimme::AcidLadder, kennung, wert).map_err(Absage::Nicht)?;
            instrument.parameters.insert(kennung.into(), json!(gueltig));
        }
        track.channel.effects.push(Effect {
            id: ObjectId(format!("{}:verzerrer", spur.0)),
            kind: EffectKind::DistortionChain,
            enabled: true,
            bypassed: false,
            mix: KNURREND_MIX,
            beats: 1.0,
            length: 0.5,
            damping: 0.5,
            parameters: KNURREND
                .iter()
                .map(|&(name, wert)| (name.to_string(), json!(wert)))
                .collect(),
        });
    }
    sends_setzen(
        p,
        spur,
        SAEURE_RAUM,
        SAEURE_DELAY,
        &SAEURE_BUSREGLER,
        hinweise,
    )
}

/// Das breite Pad auf der eben angelegten Makaria-Spur: die Bewegung als Chorus II in ihrer seriellen
/// Effektfolge — das Werkspreset ist dafür gebaut — und ihr Send in den Clubhall.
fn breites_pad_anwenden(
    p: &mut Project,
    spur: &ObjectId,
    hinweise: &mut Vec<String>,
) -> Result<(), Absage> {
    let track = p
        .tracks
        .iter_mut()
        .find(|t| &t.id == spur)
        .ok_or_else(|| Absage::Nicht("Die Spur des breiten Pads fehlt.".into()))?;
    let mut parameters: super::Parameters = BREITES_PAD
        .iter()
        .map(|&(name, wert)| (name.to_string(), json!(wert)))
        .collect();
    parameters.insert("mode".into(), json!("chorus"));
    parameters.insert("stages".into(), json!(BREITES_PAD[0].1 as u8));
    track.channel.effects.push(Effect {
        id: ObjectId(format!("{}:bewegung", spur.0)),
        kind: EffectKind::Movement,
        enabled: true,
        bypassed: false,
        mix: BREITES_PAD_MIX,
        beats: 1.0,
        length: 0.5,
        damping: 0.5,
        parameters,
    });
    // Nur der Hochpass im Rücklauf: Das Taktdelay benutzt das Pad nicht.
    sends_setzen(
        p,
        spur,
        BREITES_PAD_RAUM,
        0.0,
        &SAEURE_BUSREGLER[1..],
        hinweise,
    )
}

/// Die Gitarrenwand auf der eben angelegten Tisiphone-Spur: Verzerrer und Ausgang in ihrer seriellen
/// Effektfolge. Den Raum bringt das Preset mit, die Busregler bleiben, wie sie sind.
fn gitarrenwand_anwenden(p: &mut Project, spur: &ObjectId) -> Result<(), Absage> {
    let track = p
        .tracks
        .iter_mut()
        .find(|t| &t.id == spur)
        .ok_or_else(|| Absage::Nicht("Die Spur der Gitarrenwand fehlt.".into()))?;
    for (platz, kind, werte) in [
        (
            "verzerrer",
            EffectKind::DistortionChain,
            GITARRENWAND.as_slice(),
        ),
        (
            "ausgang",
            EffectKind::Compressor,
            GITARRENWAND_AUSGANG.as_slice(),
        ),
    ] {
        track.channel.effects.push(Effect {
            id: ObjectId(format!("{}:{platz}", spur.0)),
            kind,
            enabled: true,
            bypassed: false,
            mix: 1.0,
            beats: 1.0,
            length: 0.5,
            damping: 0.5,
            parameters: werte
                .iter()
                .map(|&(name, wert)| (name.to_string(), json!(wert)))
                .collect(),
        });
    }
    Ok(())
}

/// Die Sends einer Vorlagenspur und die Busregler dahinter — diese nur, wo das Projekt keinen Wert trägt; ein gesetzter
/// bleibt und wird genannt.
fn sends_setzen(
    p: &mut Project,
    spur: &ObjectId,
    raum: f64,
    delay: f64,
    busregler: &[(&str, f64, &str, &str)],
    hinweise: &mut Vec<String>,
) -> Result<(), Absage> {
    // Der Clubhall ist der Raum dieser Vorlage; der Send, den das Preset mitbringt, käme obendrauf.
    if let Some(t) = p.tracks.iter_mut().find(|t| &t.id == spur) {
        t.channel.effect_send = 0.0;
    }
    let state = &mut p
        .global_sequencer
        .as_mut()
        .ok_or_else(|| Absage::Nicht("Das Projekt hat keinen globalen Sequenzer.".into()))?
        .state;
    let mix = state.mix.get_or_insert_with(Default::default);
    mix.spuren.insert(
        spur.0.clone(),
        super::seqmix::SeqMixSpur {
            raum,
            delay,
            ..Default::default()
        },
    );
    for &(kennung, wert, wort, einheit) in busregler {
        match mix.regler.get(kennung).copied() {
            None => {
                mix.regler.insert(kennung.into(), wert);
                if kennung == "hp.hz" {
                    hinweise.push(format!(
                        "{wort} steht jetzt auf {} {einheit}; er gilt für alle Spuren mit Sends in Taktdelay und Clubhall.",
                        zahl(wert)
                    ));
                }
            }
            Some(alt) if (alt - wert).abs() > 1e-9 => hinweise.push(format!(
                "{wort} steht schon auf {} {einheit}; die Vorlage ändert daran nichts (ihr Wert wäre {}).",
                zahl(alt),
                zahl(wert)
            )),
            Some(_) => {}
        }
    }
    Ok(())
}

/// Der Name einer Vorlage, beim zweiten Gerät „Säurespur 2“.
fn freier_name(b: &Beatgeraete, grund: &str) -> String {
    let vergeben = |name: &str| b.liste.iter().any(|g| g.name == name);
    if !vergeben(grund) {
        return grund.into();
    }
    (2..)
        .map(|n| format!("{grund} {n}"))
        .find(|name| !vergeben(name))
        .unwrap_or_else(|| grund.into())
}

/// „Kerberos“, beim zweiten Gerät derselben Art „Kerberos 2“.
fn naechster_name(b: &Beatgeraete, art: GeraeteArt) -> String {
    let grund = art.def().anzeigename;
    let vergeben = |name: &str| b.liste.iter().any(|g| g.name == name);
    if !b.liste.iter().any(|g| g.art == art.name()) && !vergeben(grund) {
        return grund.into();
    }
    (2..)
        .map(|n| format!("{grund} {n}"))
        .find(|name| !vergeben(name))
        .unwrap_or_else(|| grund.into())
}

/// Ob eine Kennung im Projekt schon steht — als Gerät oder als Teil einer
/// Spur- oder Routenkennung, die das neue Gerät anlegen würde.
fn kennung_belegt(p: &Project, b: &Beatgeraete, id: &str) -> bool {
    let praefix = format!("{id}:");
    b.liste.iter().any(|g| g.id == id)
        || p.tracks
            .iter()
            .any(|t| t.id.0 == id || t.id.0.starts_with(&praefix))
        || p.routes
            .iter()
            .any(|r| r.id.0 == id || r.id.0.starts_with(&praefix))
}

/// Die erste Choke-Gruppe 1 bis 4, die keine Spur des Besitzers benutzt; 0, wenn alle belegt sind.
fn freie_chokegruppe(p: &Project, spuren: &[ObjectId]) -> u8 {
    let belegt: Vec<u8> = p
        .tracks
        .iter()
        .filter(|t| spuren.contains(&t.id))
        .filter_map(|t| match &t.content {
            TrackContent::Instrument { instrument } => Some(instrument.choke_group),
            _ => None,
        })
        .collect();
    (1..=CHOKE_GRUPPEN)
        .find(|g| !belegt.contains(g))
        .unwrap_or(0)
}

// ── geraetWerte ──────────────────────────────────────────────────────────

fn werte(p: &mut Project, wunsch: &Value) -> Result<Ergebnis, Absage> {
    const TAT: &str = "geraetWerte";
    // Mit `muster` schreibt die Tat in den Klang dieses Musters statt in den Grundklang.
    if let Some(muster) = muster_der_tat(wunsch, TAT)? {
        return musterklang::werte_im_muster(p, wunsch, &muster);
    }
    let id = text(wunsch, "geraet", TAT)?;
    let leer = Map::new();
    let werte = match wunsch.get("werte") {
        None | Some(Value::Null) => &leer,
        Some(Value::Object(w)) => w,
        Some(_) => {
            return Err(Absage::Form(format!(
                "{TAT}: werte ist ein Objekt {{rolle: {{kennung: wert}}}}"
            )));
        }
    };
    let pegel = match wunsch.get("pegelDb") {
        None | Some(Value::Null) => &leer,
        Some(Value::Object(w)) => w,
        Some(_) => {
            return Err(Absage::Form(format!(
                "{TAT}: pegelDb ist ein Objekt {{rolle: dB}}"
            )));
        }
    };
    if werte.is_empty() && pegel.is_empty() {
        return Err(Absage::Form(format!("{TAT} braucht werte oder pegelDb")));
    }
    let mut geraete = geraete_oder_absage(p)?;
    let gi = geraet_index(&geraete, id)?;
    let art = bekannte_art(&geraete.liste[gi])?;

    let mut hinweise = Vec::new();
    let mut gesetzt: Map<String, Value> = Map::new();
    let mut gesetzt_pegel: Map<String, Value> = Map::new();
    let mut aenderungen: Vec<String> = Vec::new();
    let mut verwaist: Vec<String> = Vec::new();
    for (rolle, eintraege) in werte {
        let Value::Object(eintraege) = eintraege else {
            return Err(Absage::Form(format!(
                "{TAT}: werte.{rolle} ist ein Objekt {{kennung: wert}}"
            )));
        };
        let Some((index, def)) =
            rollenspur_oder_verwaist(p, &geraete.liste[gi], art, rolle, &mut verwaist)?
        else {
            continue;
        };
        let mut rollenwerte = Map::new();
        for (kennung, wert) in eintraege {
            let Some(zahl_roh) = wert.as_f64() else {
                return Err(Absage::Nicht(format!(
                    "Der Wert für „{kennung}“ von {} ist keine Zahl.",
                    def.anzeigename
                )));
            };
            let (gueltig, hinweis) =
                wert_begrenzen(def.stimme, kennung, zahl_roh).map_err(Absage::Nicht)?;
            hinweise.extend(hinweis.map(|h| format!("{}: {h}", def.anzeigename)));
            let param = katalog::tafel(def.stimme)
                .iter()
                .find(|q| q.kennung == kennung)
                .ok_or_else(|| Absage::Nicht(format!("Der Regler „{kennung}“ fehlt.")))?;
            let instrument = instrument_mut(&mut p.tracks[index])
                .ok_or_else(|| Absage::Nicht("Die Spur ist keine Instrumentspur.".into()))?;
            let alt = instrument
                .parameters
                .get(kennung.as_str())
                .and_then(Value::as_f64)
                .unwrap_or(param.vorgabe);
            instrument
                .parameters
                .insert(kennung.clone(), json!(gueltig));
            aenderungen.push(format!(
                "{}: {} {} → {}",
                def.anzeigename,
                param.anzeige,
                zahl(alt),
                zahl(gueltig)
            ));
            rollenwerte.insert(kennung.clone(), json!(gueltig));
        }
        gesetzt.insert(rolle.clone(), Value::Object(rollenwerte));
    }
    for (rolle, db) in pegel {
        let Some((index, def)) =
            rollenspur_oder_verwaist(p, &geraete.liste[gi], art, rolle, &mut verwaist)?
        else {
            continue;
        };
        let Some(db) = db.as_f64() else {
            return Err(Absage::Nicht(format!(
                "Der Pegel von {} ist keine Zahl.",
                def.anzeigename
            )));
        };
        let (gueltig, hinweis) = pegel_begrenzen(def.anzeigename, db)?;
        hinweise.extend(hinweis);
        let alt = p.tracks[index].channel.gain_db;
        p.tracks[index].channel.gain_db = gueltig;
        aenderungen.push(format!(
            "{}: Pegel {} → {} dB",
            def.anzeigename,
            zahl(alt),
            zahl(gueltig)
        ));
        gesetzt_pegel.insert(rolle.clone(), json!(gueltig));
    }
    if aenderungen.is_empty()
        && let Some(erster) = verwaist.first()
    {
        return Err(Absage::Nicht(erster.clone()));
    }
    hinweise.extend(verwaist);
    let geaendert = weicht_ab(p, &geraete.liste[gi], art, wunsch.get(EIGENES_PRESET));
    if let Some(herkunft) = geraete.liste[gi].preset.as_mut() {
        herkunft.geaendert = geaendert;
    }
    schreiben(p, &geraete)?;

    let satz = match aenderungen.as_slice() {
        [eine] => eine.clone(),
        viele => format!("{}: {} Werte", geraete.liste[gi].name, viele.len()),
    };
    let mut felder = Map::new();
    felder.insert("werte".into(), Value::Object(gesetzt));
    if !gesetzt_pegel.is_empty() {
        felder.insert("pegelDb".into(), Value::Object(gesetzt_pegel));
    }
    felder.insert("hinweise".into(), json!(hinweise));
    Ok(Ergebnis { satz, felder })
}

/// Feld `fahrtenAus` der Tat `geraetWerte`: die Kennungen der Bahnen. Jede muss auf eine Spur des Geräts zielen und
/// einen Regler tragen, den diese Tat schreibt (für `pegelDb` eine Pegelbahn), sonst ist die Tat eine Absage. Zurück
/// die Kennungen der ausgeschalteten Bahnen.
fn fahrten_aus(p: &mut Project, wunsch: &Value) -> Result<Vec<String>, Absage> {
    const TAT: &str = "geraetWerte";
    let form = || {
        Absage::Form(format!(
            "{TAT}: fahrtenAus ist eine Liste von Bahnkennungen"
        ))
    };
    let ids: Vec<&str> = match wunsch.get("fahrtenAus") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(liste)) => liste
            .iter()
            .map(|v| v.as_str().ok_or_else(form))
            .collect::<Result<_, _>>()?,
        Some(_) => return Err(form()),
    };
    if ids.is_empty() {
        return Ok(Vec::new());
    }
    let id = text(wunsch, "geraet", TAT)?;
    let geraete = geraete_oder_absage(p)?;
    let gi = geraet_index(&geraete, id)?;
    let g = &geraete.liste[gi];
    let spur_von = |rolle: &str| g.rollen.iter().find(|r| r.rolle == rolle).map(|r| &r.spur);
    // Die Regler dieser Tat: (Spur, Kennung); ein Pegel als (Spur, None).
    let mut regler: Vec<(&ObjectId, Option<&str>)> = Vec::new();
    if let Some(Value::Object(w)) = wunsch.get("werte") {
        for (rolle, eintraege) in w {
            if let (Some(spur), Value::Object(e)) = (spur_von(rolle), eintraege) {
                regler.extend(e.keys().map(|k| (spur, Some(k.as_str()))));
            }
        }
    }
    if let Some(Value::Object(w)) = wunsch.get("pegelDb") {
        regler.extend(
            w.keys()
                .filter_map(|rolle| spur_von(rolle))
                .map(|s| (s, None)),
        );
    }
    let mut aus = Vec::new();
    for bahn_id in ids {
        let Some(bahn) = p.automation.iter_mut().find(|b| b.id.0 == bahn_id) else {
            continue;
        };
        let passt = regler.iter().any(|(spur, kennung)| {
            bahn.target_id == **spur
                && bahn.effect_id.is_none()
                && match kennung {
                    Some(k) => bahn.parameter == *k,
                    None => PEGELBAHNEN.contains(&bahn.parameter.as_str()),
                }
        });
        if !passt {
            return Err(Absage::Form(format!(
                "{TAT}: Die Bahn {bahn_id} führt keinen Regler, den diese Tat schreibt."
            )));
        }
        if bahn.enabled {
            bahn.enabled = false;
            aus.push(bahn_id.to_string());
        }
    }
    Ok(aus)
}

/// Feld `fahrtenAn` der Tat `geraetWerte`, und zwar allein — ohne `werte`, `pegelDb` und `fahrtenAus`: Die Tat ändert
/// keinen Wert, nur die Schalter der Bahnen, und ist ein Rückgängig-Schritt. Ein `muster` (Klang je Muster) ist erlaubt
/// und ändert nichts: Die Bahnen nennen ihr Muster selbst. Jede Bahn muss auf eine Spur des Geräts zielen und einen
/// Regler dieser Spur führen (die Tafel ihrer Rolle oder den Pegel), sonst ist die Tat eine Absage; eine Bahn, die fehlt
/// oder schon an ist, bleibt still übrig.
fn fahrten_an(p: &mut Project, wunsch: &Value) -> Result<Ergebnis, Absage> {
    const TAT: &str = "geraetWerte";
    if ["werte", "pegelDb", "fahrtenAus"]
        .iter()
        .any(|feld| wunsch.get(*feld).is_some_and(|v| !v.is_null()))
    {
        return Err(Absage::Form(format!(
            "{TAT}: fahrtenAn steht allein, ohne werte, pegelDb und fahrtenAus"
        )));
    }
    muster_der_tat(wunsch, TAT)?;
    let form = || {
        Absage::Form(format!(
            "{TAT}: fahrtenAn ist eine nicht leere Liste von Bahnkennungen"
        ))
    };
    let ids: Vec<&str> = match wunsch.get("fahrtenAn") {
        Some(Value::Array(liste)) if !liste.is_empty() => liste
            .iter()
            .map(|v| v.as_str().ok_or_else(form))
            .collect::<Result<_, _>>()?,
        _ => return Err(form()),
    };
    let id = text(wunsch, "geraet", TAT)?;
    let geraete = geraete_oder_absage(p)?;
    let gi = geraet_index(&geraete, id)?;
    let g = &geraete.liste[gi];
    let art = bekannte_art(g)?;
    // Der Name des Reglers, den eine Bahn auf einer Spur dieses Geräts führt; `None`, wenn sie das nicht tut.
    let regler_von = |bahn: &crate::projekt::AutomationLane| -> Option<&'static str> {
        if bahn.effect_id.is_some() {
            return None;
        }
        let rolle = g.rollen.iter().find(|r| r.spur == bahn.target_id)?;
        let def = art.def().rolle(&rolle.rolle)?;
        if PEGELBAHNEN.contains(&bahn.parameter.as_str()) {
            return Some("Pegel");
        }
        katalog::tafel(def.stimme)
            .iter()
            .find(|q| q.kennung == bahn.parameter)
            .map(|q| q.anzeige)
    };
    let mut an = Vec::new();
    let mut namen = Vec::new();
    for bahn_id in ids {
        let Some(bahn) = p.automation.iter_mut().find(|b| b.id.0 == bahn_id) else {
            continue;
        };
        let Some(name) = regler_von(bahn) else {
            return Err(Absage::Form(format!(
                "{TAT}: Die Bahn {bahn_id} führt keinen Regler von {}.",
                g.name
            )));
        };
        if !bahn.enabled {
            bahn.enabled = true;
            an.push(bahn_id.to_string());
            namen.push(name);
        }
    }
    if an.is_empty() {
        return Err(Absage::Nicht(format!(
            "{}: Diese Fahrt ist schon an.",
            g.name
        )));
    }
    let satz = match namen.as_slice() {
        [name] => format!("{}: Fahrt {name} wieder an", g.name),
        viele => format!("{}: {} Fahrten wieder an", g.name, viele.len()),
    };
    let mut felder = Map::new();
    felder.insert("fahrtenAn".into(), json!(an));
    Ok(Ergebnis { satz, felder })
}

// ── geraetPreset ─────────────────────────────────────────────────────────

const RAUM_FOLGT: &str = "raumFolgt";

/// Der Send einer Spur beim Presetwechsel; `None` lässt ihn stehen. Steht er noch dort, wo das vorige Preset ihn
/// hingestellt hat, geht er mit, auch auf 0. Von Hand Gestelltes bleibt bei Charon, Lethe und Makaria stehen, auch die 0
/// eines Geräts aus einem älteren Stück.
fn raum_beim_wechsel(
    art: GeraeteArt,
    folgt: bool,
    send: f64,
    zuvor: Option<f64>,
    neu: Option<f64>,
) -> Option<f64> {
    let stand = zuvor.unwrap_or(0.0);
    if (send - stand).abs() < 1e-6 && (folgt || stand > 0.0) {
        return Some(neu.unwrap_or(0.0));
    }
    let spaet = matches!(
        art,
        GeraeteArt::AcidBass | GeraeteArt::MonoSynth | GeraeteArt::SuperSaw
    );
    neu.filter(|_| !spaet)
}

fn preset_setzen(p: &mut Project, wunsch: &Value) -> Result<Ergebnis, Absage> {
    const TAT: &str = "geraetPreset";
    if let Some(muster) = muster_der_tat(wunsch, TAT)? {
        return musterklang::preset_im_muster(p, wunsch, &muster);
    }
    let id = text(wunsch, "geraet", TAT)?;
    let kennung = text(wunsch, "kennung", TAT)?;
    let quelle = wunsch
        .get("quelle")
        .and_then(Value::as_str)
        .unwrap_or("werk");
    let mut geraete = geraete_oder_absage(p)?;
    let gi = geraet_index(&geraete, id)?;
    let art = bekannte_art(&geraete.liste[gi])?;
    // Ein eigenes Preset liegt als Datei neben den Projekten; seine Werte legt der
    // Server der Tat bei (EIGENES_PRESET). Fehlen sie, gibt es das Preset nicht.
    let (werk, eigen, anzeige) = match quelle {
        "werk" => {
            let preset = katalog::preset(art, kennung).ok_or_else(|| {
                Absage::Nicht(format!(
                    "Das Preset „{kennung}“ gehört nicht zu {}.",
                    art.def().anzeigename
                ))
            })?;
            (Some(preset), None, preset.name.to_string())
        }
        "eigen" => {
            let eigen = wunsch.get(EIGENES_PRESET).ok_or_else(|| {
                Absage::Nicht(format!(
                    "Ein eigenes Preset „{kennung}“ für {} gibt es nicht.",
                    art.def().anzeigename
                ))
            })?;
            (None, Some(eigen), kennung.to_string())
        }
        _ => {
            return Err(Absage::Form(format!("{TAT}: quelle ist werk oder eigen")));
        }
    };
    let folgt = geraete.liste[gi].rest.get(RAUM_FOLGT) == Some(&json!(true));
    let zuvor = geraete.liste[gi]
        .preset
        .as_ref()
        .filter(|h| h.quelle == "werk")
        .and_then(|h| katalog::preset(art, &h.kennung))
        .and_then(|p| katalog::preset_raum(p.kennung));
    let mut werte = Map::new();
    let mut pegel = Map::new();
    let mut sends = Map::new();
    let mut ohne_spur = Vec::new();
    for platz in geraete.liste[gi].rollen.clone() {
        let Some(def) = art.def().rolle(&platz.rolle) else {
            continue;
        };
        let index = match rollenspur(p, &geraete.liste[gi], art, def.rolle) {
            Ok((index, _)) => index,
            Err(_) => {
                ohne_spur.push(def.anzeigename);
                continue;
            }
        };
        let mut rollenwerte = Map::new();
        let instrument = instrument_mut(&mut p.tracks[index])
            .ok_or_else(|| Absage::Nicht("Die Spur ist keine Instrumentspur.".into()))?;
        for param in katalog::tafel(def.stimme) {
            let wert = match (werk, eigen) {
                (Some(preset), _) => presetwert(preset, def.rolle, param),
                (None, Some(eigen)) => eigener_wert(eigen, def.rolle, param),
                (None, None) => param.vorgabe,
            };
            instrument
                .parameters
                .insert(param.kennung.into(), json!(wert));
            rollenwerte.insert(param.kennung.into(), json!(wert));
        }
        let bisher = p.tracks[index].channel.gain_db;
        let db = match (werk, eigen) {
            (Some(preset), _) => presetpegel(preset, def.rolle),
            (None, Some(eigen)) => eigener_pegel(eigen, def.rolle).unwrap_or(bisher),
            (None, None) => bisher,
        };
        p.tracks[index].channel.gain_db = db;
        if let Some(preset) = werk {
            let neu = katalog::preset_raum(preset.kennung);
            let send = &mut p.tracks[index].channel.effect_send;
            if let Some(raum) = raum_beim_wechsel(art, folgt, *send, zuvor, neu) {
                *send = raum;
                sends.insert(def.rolle.into(), json!(raum));
            }
        }
        werte.insert(def.rolle.into(), Value::Object(rollenwerte));
        pegel.insert(def.rolle.into(), json!(db));
    }
    geraete.liste[gi].preset = Some(Presetherkunft {
        quelle: quelle.into(),
        kennung: werk.map_or(kennung, |w| w.kennung).into(),
        geaendert: false,
        rest: Map::new(),
    });
    schreiben(p, &geraete)?;
    let mut hinweise = Vec::new();
    if !ohne_spur.is_empty() {
        hinweise.push(format!(
            "Ohne Spur, darum nicht gesetzt: {}.",
            ohne_spur.join(", ")
        ));
    }
    let mut felder = Map::new();
    felder.insert("werte".into(), Value::Object(werte));
    felder.insert("pegelDb".into(), Value::Object(pegel));
    if !sends.is_empty() {
        felder.insert("send".into(), Value::Object(sends));
    }
    felder.insert("hinweise".into(), json!(hinweise));
    // Die Herkunft, wie sie jetzt im Gerät steht: Mit `werte`, `pegelDb` und ihr kann die Oberfläche ihre Kopie
    // nachführen, statt das ganze Projekt neu zu lesen. Additiv.
    felder.insert(
        "preset".into(),
        json!({"quelle": quelle, "kennung": werk.map_or(kennung, |w| w.kennung), "geaendert": false}),
    );
    Ok(Ergebnis {
        satz: format!("{}: Preset {anzeige}", geraete.liste[gi].name),
        felder,
    })
}

// ── geraetUmbenennen ─────────────────────────────────────────────────────

fn umbenennen(p: &mut Project, wunsch: &Value) -> Result<Ergebnis, Absage> {
    const TAT: &str = "geraetUmbenennen";
    let id = text(wunsch, "geraet", TAT)?;
    let name = name_pruefen(text(wunsch, "name", TAT)?, "Gerätename")?;
    let mut geraete = geraete_oder_absage(p)?;
    let gi = geraet_index(&geraete, id)?;
    let alt = std::mem::replace(&mut geraete.liste[gi].name, name.clone());
    schreiben(p, &geraete)?;
    Ok(Ergebnis {
        satz: format!("Gerät umbenannt: {alt} → {name}"),
        felder: Map::new(),
    })
}

// ── geraetEntfernen ──────────────────────────────────────────────────────

fn entfernen(p: &mut Project, wunsch: &Value) -> Result<Ergebnis, Absage> {
    const TAT: &str = "geraetEntfernen";
    let id = text(wunsch, "geraet", TAT)?;
    let behalten = wunsch
        .get("spurenBehalten")
        .and_then(Value::as_bool)
        .ok_or_else(|| Absage::Form(format!("{TAT} braucht spurenBehalten als true oder false")))?;
    let mut geraete = geraete_oder_absage(p)?;
    let gi = geraet_index(&geraete, id)?;
    let geraet = geraete.liste.remove(gi);
    // Nur Spuren, die es noch gibt; eine von Hand gelöschte ist schon weg.
    let spuren: Vec<ObjectId> = geraet
        .rollen
        .iter()
        .map(|r| r.spur.clone())
        .filter(|id| p.tracks.iter().any(|t| &t.id == id))
        .collect();
    let fahrten = if behalten {
        0
    } else {
        spuren_entfernen(p, &spuren).map_err(|a| {
            Absage::Nicht(format!(
                "{} {} lässt sich nur auflösen, seine Spuren bleiben dann.",
                a.satz(),
                geraet.name
            ))
        })?
    };
    schreiben(p, &geraete)?;
    // Der Klang dieses Geräts in einzelnen Mustern geht mit ihm.
    musterklang::geraet_vergessen(p, &geraet.id)?;
    let n = spuren.len();
    let spurwort = spuren_wort(n);
    let satz = if behalten {
        format!("{} entfernt, {spurwort} bleiben", geraet.name)
    } else {
        format!("{} entfernt ({spurwort})", geraet.name)
    };
    let mut felder = Map::new();
    felder.insert("spuren".into(), json!(spuren));
    felder.insert("spurenBehalten".into(), json!(behalten));
    felder.insert("fahrten".into(), json!(fahrten));
    Ok(Ergebnis { satz, felder })
}

/// Eine Spur mit Clips im Schnitt bleibt: Das wäre mehr, als im Studio jemand sieht.
fn spuren_entfernen(p: &mut Project, spuren: &[ObjectId]) -> Result<usize, Absage> {
    if let Some(t) = p
        .tracks
        .iter()
        .filter(|t| spuren.contains(&t.id))
        .find(|t| p.clips.iter().any(|c| c.track_id == t.id))
    {
        return Err(Absage::Nicht(format!(
            "Die Spur {} hat Clips im Schnitt und bleibt darum stehen.",
            t.name
        )));
    }
    p.tracks.retain(|t| !spuren.contains(&t.id));
    if let Some(g) = p.global_sequencer.as_mut() {
        g.track_ids.retain(|id| !spuren.contains(id));
    }
    for d in &mut p.decks {
        d.track_ids.retain(|id| !spuren.contains(id));
    }
    for a in &mut p.arrangements {
        a.track_ids.retain(|id| !spuren.contains(id));
    }
    let betrifft = |port: &RoutePort| matches!(port, RoutePort::Track(id) if spuren.contains(id));
    p.routes.retain(|r| !betrifft(&r.from) && !betrifft(&r.to));
    // Die Fahrten dieser Spuren gehen mit, auch aus den Mustern, denen sie gehören.
    let fahrten: Vec<ObjectId> = p
        .automation
        .iter()
        .filter(|a| spuren.contains(&a.target_id))
        .map(|a| a.id.clone())
        .collect();
    if !fahrten.is_empty() {
        p.automation.retain(|a| !fahrten.contains(&a.id));
        for m in &mut p.patterns {
            m.automation_ids.retain(|id| !fahrten.contains(id));
        }
    }
    // Ein Takttor, das auf den Anschlag einer dieser Spuren hörte, folgt wieder seinen Schritten.
    for effekt in p.tracks.iter_mut().flat_map(|t| &mut t.channel.effects) {
        let quelle = effekt
            .parameters
            .get("sourceTrackId")
            .and_then(Value::as_str);
        if quelle.is_some_and(|q| spuren.iter().any(|s| s.0 == q)) {
            effekt.parameters.remove("sourceTrackId");
        }
    }
    let ohne_anteil = |groove: &mut super::Groove| {
        if let Some(schwung) = groove.shuffle.as_mut() {
            schwung
                .tracks
                .retain(|id, _| !spuren.iter().any(|s| &s.0 == id));
        }
    };
    for m in &mut p.patterns {
        ohne_anteil(&mut m.groove);
        // Nur ein Muster mit Noten auf diesen Spuren wird angefasst; die übrigen Blätter bleiben geteilt.
        if m.notes.iter().any(|n| spuren.contains(&n.track_id)) {
            m.notes.retain(|n| !spuren.contains(&n.track_id));
        }
    }
    let staende = p
        .global_sequencer
        .iter_mut()
        .map(|g| &mut g.state)
        .chain(p.decks.iter_mut().filter_map(|d| d.sequencer.as_mut()));
    for stand in staende {
        stand.forget_paused_tracks(spuren);
        ohne_anteil(&mut stand.groove);
        // Die Mixwerte der Spuren gehen mit: Ein Send oder eine Duckquelle ohne Spur weist die Prüfung ab, und die
        // Säurespur legt Sends an — ohne das liesse sie sich nicht samt Spur entfernen.
        let Some(mix) = stand.mix.as_mut() else {
            continue;
        };
        mix.spuren
            .retain(|id, _| !spuren.iter().any(|s| &s.0 == id));
        if mix.duck_quelle.as_ref().is_some_and(|q| spuren.contains(q)) {
            mix.duck_quelle = None;
        }
        // Ein Mix auf der Vorgabe steht nicht im Dokument: Sonst bliebe von einem Gerät ein leeres Feld.
        if *mix == super::seqmix::SeqMix::default() {
            stand.mix = None;
        }
    }
    Ok(fahrten.len())
}

#[cfg(test)]
mod tests;
