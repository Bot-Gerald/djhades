//! `aufnahme`: starten, Marke setzen, stoppen.
//!
//! Die Befehle des Protokolls v5:
//!
//! - `recStart` mit `name` und `quelle` — die Engine legt in ihrem Aufnahmeordner
//!   `<name>.wav` an, für das Mikrofon `<name>-mikro.wav`, bei `beides` zwei
//!   Dateien und keine gemischte. Einen Namen, den es schon gibt, lehnt sie ab.
//!
//! - `recMark` ohne Feld — Zeit und Titel weiss die Engine genauer.

use std::time::{Duration, Instant, SystemTime, UNIX_EPOCH};

use serde_json::{Map, Value, json};

use crate::live::{Antwort, Setzung};
use crate::ws::Bild;
use crate::zustand::{aufnahme_bild, runde, veraltet};
use crate::{Dienst, schloss, werkzeug_fehler};

/// Die drei Aktionen.
pub const AKTIONEN: [&str; 3] = ["start", "marke", "stopp"];
/// Die drei Quellen, die der Adapter startet.
pub const QUELLEN: [&str; 3] = ["master", "mikrofon", "beides"];
/// Die vierte kennt `recStart` auch, aber sie nähme jedes andere Programm auf, auch ein Gespräch.
const NUR_DER_MENSCH: &str = "rechner";
const FELDER: [&str; 3] = ["aktion", "name", "quelle"];

const NAME_MAX: usize = 64;
/// Wie lange Start und Stopp darauf warten, dass der Statusbericht sie zeigt.
const AUFNAHME_FRIST: Duration = Duration::from_secs(3);
pub(crate) const LETZTE_EIGENE_AUFNAHME: &str = "::aufnahme::letzte-bestaetigte";
/// Der Spielraum der dritten Bedingung: Die laufende Aufnahme darf um diese
/// Sekunden und um diesen Anteil kürzer laufen, als der eigene Start zurückliegt.
/// Der Anteil deckt eine Mikrofonaufnahme, deren Frames mit einer anderen Rate
/// gezählt werden als der, durch die der Adapter teilt (44,1 gegen 48 kHz: 8 %).
const SPIELRAUM_S: f64 = 3.0;
const SPIELRAUM_ANTEIL: f64 = 0.2;

pub fn schema_aufnahme() -> Value {
    json!({
        "type": "object",
        "properties": {
            "aktion": {
                "type": "string",
                "enum": AKTIONEN,
                "description": "start: eine neue Aufnahme beginnen. marke: an der aktuellen \
                                Stelle der laufenden Aufnahme eine Marke setzen (die Engine \
                                notiert Zeit und die Titel der Decks). stopp: die Aufnahme \
                                beenden, die du selbst gestartet hast."
            },
            "name": {
                "type": "string",
                "description": "start: der Dateiname ohne Endung (Buchstaben, Ziffern, \
                                Leerzeichen, _ und -, höchstens 64 Zeichen). Ohne Angabe \
                                mcp-<Zeit>. Einen Namen, den es schon gibt, lehnt die Engine ab."
            },
            "quelle": {
                "type": "string",
                "enum": QUELLEN,
                "description": "start: master (Vorgabe, die Summe), mikrofon oder beides (zwei \
                                Dateien, keine gemischte)."
            }
        },
        "required": ["aktion"]
    })
}

// ── Reine Rechnung ────────────────────────────────────────────────────────

/// Die Aufnahme, die diese Adaptersitzung selbst gestartet hat.
#[derive(Debug, Clone, PartialEq)]
pub struct Eigene {
    pub aufnahme_id: Option<u64>,
    pub quelle: String,
    /// Die Dateien, wie die Engine sie im Aufnahmeordner nennt.
    pub dateien: Vec<String>,
    pub verbindung: u64,
    pub seit: Instant,
    /// Wie viele Marken der Adapter in ihr gesetzt hat.
    pub marken: u32,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Laufend {
    pub aufnahme_id: Option<u64>,
    /// Wie lange sie läuft; `None`, wenn der Bericht Rate oder Frames nicht nennt.
    pub sekunden: Option<f64>,
    pub quelle: Option<String>,
}

/// Die laufende Aufnahme laut Bericht, oder `None`, wenn keine läuft.
pub fn laufend(bild: &Bild) -> Option<Laufend> {
    let audio = bild.status.get("audio")?;
    if audio.get("aufnahmeLaeuft").and_then(Value::as_bool) != Some(true) {
        return None;
    }
    let rate = audio
        .get("abtastrate")
        .and_then(Value::as_f64)
        .filter(|r| *r > 0.0);
    let frames = audio.get("aufnahmeFrames").and_then(Value::as_f64);
    Some(Laufend {
        aufnahme_id: audio.get("aufnahmeId").and_then(Value::as_u64),
        sekunden: rate.zip(frames).map(|(r, f)| f / r),
        quelle: audio
            .get("aufnahmeQuelle")
            .and_then(Value::as_str)
            .map(str::to_string),
    })
}

/// Wem die laufende Aufnahme gehört.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Besitz {
    /// Die, die der Adapter selbst gestartet hat.
    Eigene,
    /// Sicher nicht (mehr): andere Verbindung, gestoppt oder jünger als der eigene Start.
    Fremd,
    /// Der Bericht reicht nicht, um es zu sagen. Gilt für einen Stopp wie fremd,
    /// lässt das Gemerkte aber stehen.
    Unsicher,
}

/// Ob die Aufnahme im Bericht die gemerkte ist.
pub fn besitz(eigene: &Eigene, bild: &Bild, seit_start: Duration) -> Besitz {
    if bild.verbindung != eigene.verbindung {
        return Besitz::Fremd;
    }
    if veraltet(bild) {
        return Besitz::Unsicher;
    }
    let Some(aufnahme) = laufend(bild) else {
        return Besitz::Fremd;
    };
    if let Some(id) = eigene.aufnahme_id {
        return match aufnahme.aufnahme_id {
            Some(aktuell) if aktuell == id => Besitz::Eigene,
            Some(_) => Besitz::Fremd,
            None => Besitz::Unsicher,
        };
    }
    match aufnahme.sekunden {
        None => Besitz::Unsicher,
        Some(sekunden)
            if sekunden + SPIELRAUM_S >= seit_start.as_secs_f64() * (1.0 - SPIELRAUM_ANTEIL) =>
        {
            Besitz::Eigene
        }
        Some(_) => Besitz::Fremd,
    }
}

/// Die Dateien, die `recStart` zu Name und Quelle anlegt.
pub fn dateien(name: &str, quelle: &str) -> Vec<String> {
    let mut aus = Vec::new();
    if quelle != "mikrofon" {
        aus.push(format!("{name}.wav"));
    }
    if quelle != "master" {
        aus.push(format!("{name}-mikro.wav"));
    }
    aus
}

/// Ein Name für die Datei: ohne Endung, ohne Pfad. Die Engine prüft noch
/// einmal (Gerätenamen von Windows, Sonderzeichen); der Adapter hält nur fern,
/// was nie ein Dateiname sein soll.
pub fn name_pruefen(roh: &str) -> Result<String, String> {
    let mut name = roh.trim();
    // Die Endung darf dabeistehen. `get` statt eines Index: Vier Bytes vor dem Ende
    // können mitten in einem Zeichen liegen ("ö€"), und ein Index dort wäre ein Panic.
    if let Some(ende) = name.len().checked_sub(4).and_then(|ab| name.get(ab..))
        && ende.eq_ignore_ascii_case(".wav")
    {
        name = name[..name.len() - 4].trim_end();
    }
    if name.is_empty() {
        return Err("name ist leer. Lass ihn weg, dann heisst die Datei mcp-<Zeit>.".into());
    }
    if name.chars().count() > NAME_MAX {
        return Err(format!("name ist länger als {NAME_MAX} Zeichen."));
    }
    if let Some(fremd) = name
        .chars()
        .find(|c| !(c.is_alphanumeric() || matches!(c, ' ' | '_' | '-')))
    {
        return Err(format!(
            "name: {fremd:?} gehört nicht in einen Dateinamen. Erlaubt sind Buchstaben, \
             Ziffern, Leerzeichen, _ und - (ohne Endung, ohne Ordner)."
        ));
    }
    Ok(name.to_string())
}

/// Der Name, wenn der Aufruf keinen nennt: die Sekunde des Starts.
fn vorgabe_name() -> String {
    let sekunden = SystemTime::now()
        .duration_since(UNIX_EPOCH)
        .map_or(0, |d| d.as_secs());
    format!("mcp-{sekunden}")
}

/// Der geprüfte Aufruf.
#[derive(Debug, Clone, PartialEq)]
pub enum Tat {
    Start {
        name: Option<String>,
        quelle: String,
    },
    Marke,
    Stopp,
}

/// Zerlegt einen Aufruf und prüft ihn, bevor etwas gesendet wird.
pub fn plane(args: &Value) -> Result<Tat, String> {
    let Some(objekt) = args.as_object() else {
        return Err(format!(
            "aufnahme erwartet ein Objekt mit aktion: {}.",
            AKTIONEN.join(", ")
        ));
    };
    if let Some(fremd) = objekt.keys().find(|k| !FELDER.contains(&k.as_str())) {
        return Err(format!(
            "aufnahme kennt {fremd:?} nicht. Erlaubt sind {}.",
            FELDER.join(", ")
        ));
    }
    let genannt = |feld: &str| objekt.get(feld).is_some_and(|w| !w.is_null());
    match objekt.get("aktion").and_then(Value::as_str) {
        Some("start") => {
            let quelle = match objekt.get("quelle").filter(|w| !w.is_null()) {
                None => "master".to_string(),
                Some(wert) if wert == NUR_DER_MENSCH => {
                    return Err(
                        "Was am Rechner klingt, nimmt nur der Mensch selbst auf: in Kokytos mit \
                         der Taste „Vom Rechner“. Die fertige Datei nennt danach \
                         aufnahmen_finden."
                            .into(),
                    );
                }
                Some(wert) => wert
                    .as_str()
                    .filter(|q| QUELLEN.contains(q))
                    .map(str::to_string)
                    .ok_or_else(|| {
                        format!(
                            "quelle: {wert} gibt es nicht. Erlaubt sind {}.",
                            QUELLEN.join(", ")
                        )
                    })?,
            };
            let name = match objekt.get("name").filter(|w| !w.is_null()) {
                None => None,
                Some(wert) => Some(name_pruefen(wert.as_str().ok_or("name ist ein Text.")?)?),
            };
            Ok(Tat::Start { name, quelle })
        }
        Some(aktion @ ("marke" | "stopp")) => {
            if let Some(feld) = ["name", "quelle"].iter().find(|feld| genannt(feld)) {
                return Err(format!("{feld} gibt es nur bei start, nicht bei {aktion}."));
            }
            Ok(if aktion == "marke" {
                Tat::Marke
            } else {
                Tat::Stopp
            })
        }
        Some(sonst) => Err(format!(
            "Die Aktion {sonst:?} kennt aufnahme nicht. Erlaubt sind {}.",
            AKTIONEN.join(", ")
        )),
        None => Err(format!("aufnahme braucht aktion: {}.", AKTIONEN.join(", "))),
    }
}

impl Dienst {
    /// Die gemerkte Aufnahme, wenn sie die ist, die gerade läuft.
    pub(crate) fn eigene_laufende(&self, bild: &Bild) -> Option<Eigene> {
        let mut fach = schloss(&self.eigene_aufnahme);
        let urteil = fach
            .as_ref()
            .map(|eigene| besitz(eigene, bild, eigene.seit.elapsed()))?;
        match urteil {
            Besitz::Eigene => fach.clone(),
            Besitz::Unsicher => None,
            Besitz::Fremd => {
                *fach = None;
                None
            }
        }
    }

    /// Das Bild der Aufnahme für das Modell: was der Bericht sagt, und für die
    /// eigene dazu `eigene`, `dateien` und `marken` (die der Bericht nicht kennt).
    pub(crate) fn aufnahme_stand(&self, bild: &Bild) -> Value {
        let mut wert = aufnahme_bild(&bild.status);
        if let (Some(eigene), Some(objekt)) = (self.eigene_laufende(bild), wert.as_object_mut()) {
            if let Some(id) = eigene.aufnahme_id {
                objekt.insert("aufnahmeId".into(), json!(id));
            }
            objekt.insert("eigene".into(), json!(true));
            objekt.insert("dateien".into(), json!(eigene.dateien));
            objekt.insert("marken".into(), json!(eigene.marken));
        }
        wert
    }

    pub(crate) fn aufnahme(&self, args: &Value) -> Value {
        if let Some(antwort) = self.pult_aufnahme(args) {
            return antwort;
        }
        // Alles prüfen, bevor etwas hinausgeht.
        let tat = match plane(args) {
            Ok(tat) => tat,
            Err(satz) => return self.live_fehler(&satz, "ungueltig"),
        };
        let bild = match self.leitung_bild() {
            Ok(bild) => bild,
            Err(fehler) => return fehler,
        };
        match tat {
            Tat::Start { name, quelle } => self.aufnahme_starten(&bild, name, &quelle),
            Tat::Marke => self.aufnahme_marke(&bild),
            Tat::Stopp => self.aufnahme_stoppen(&bild),
        }
    }

    fn aufnahme_starten(&self, bild: &Bild, name: Option<String>, quelle: &str) -> Value {
        if laufend(bild).is_some() {
            let wessen = if self.eigene_laufende(bild).is_some() {
                "deine eigene; aufnahme mit stopp beendet sie"
            } else {
                "nicht von dir gestartet, sie gehört dem Menschen"
            };
            return werkzeug_fehler(
                &format!(
                    "Es läuft bereits eine Aufnahme ({wessen}). Die Engine nimmt nur eine auf \
                     einmal auf. Gesendet wurde nichts."
                ),
                self.mit_kopf(
                    "",
                    None,
                    "aufnahme_laeuft",
                    json!({ "aufnahme": self.aufnahme_stand(bild) }),
                ),
            );
        }
        let name = name.unwrap_or_else(vorgabe_name);
        let setzung = Setzung {
            typ: "recStart",
            felder: json!({ "name": name, "quelle": quelle }),
        };
        let start = match self.sende(&setzung) {
            Ok(Antwort::Ok(e)) => e,
            Ok(Antwort::Absage { satz, .. }) => return self.live_fehler(&satz, "abgelehnt"),
            Err(fehler) => return self.leitung_fehler(&fehler),
        };
        // Erst wenn der Bericht sie führt, läuft sie.
        let danach = self
            .leitung
            .warte(&|b| laufend(b).is_some(), AUFNAHME_FRIST)
            .ok()
            .or_else(|| self.leitung.bild().ok());
        let eigene = Eigene {
            aufnahme_id: start.get("aufnahmeId").and_then(Value::as_u64),
            quelle: quelle.to_string(),
            dateien: dateien(&name, quelle),
            verbindung: bild.verbindung,
            seit: Instant::now(),
            marken: 0,
        };
        let gehalten = danach
            .as_ref()
            .is_some_and(|b| b.verbindung == bild.verbindung);
        *schloss(&self.eigene_aufnahme) = gehalten.then(|| eigene.clone());
        let stand = danach.as_ref().and_then(laufend);
        let mut mehr = Map::new();
        mehr.insert("aktion".into(), json!("start"));
        if let Some(id) = eigene.aufnahme_id {
            mehr.insert("aufnahmeId".into(), json!(id));
        }
        if let Some(pfade) = start.get("pfade").filter(|v| v.is_array()) {
            mehr.insert("pfade".into(), pfade.clone());
        }
        mehr.insert("gesendet".into(), json!(1));
        mehr.insert("laeuft".into(), json!(stand.is_some()));
        mehr.insert("quelle".into(), json!(quelle));
        mehr.insert("dateien".into(), json!(eigene.dateien));
        mehr.insert(
            "sekunden".into(),
            stand
                .as_ref()
                .and_then(|s| s.sekunden)
                .map_or(Value::Null, |s| json!(runde(s, 1))),
        );
        if gehalten {
            mehr.insert("eigene".into(), json!(true));
        }
        if stand.is_none() {
            mehr.insert(
                "hinweis".into(),
                json!(
                    "Die Engine hat den Start angenommen, der Statusbericht zeigt die Aufnahme \
                     aber noch nicht; zustand (bereich aufnahme) zeigt, was gilt."
                ),
            );
        }
        self.werkzeug_ok("", None, "ok", Value::Object(mehr))
    }

    fn aufnahme_marke(&self, bild: &Bild) -> Value {
        let Some(stand) = laufend(bild) else {
            return self.live_fehler(
                "Es läuft keine Aufnahme: Eine Marke gehört in eine laufende. aufnahme mit \
                 start beginnt eine.",
                "keine_aufnahme",
            );
        };
        let setzung = Setzung {
            typ: "recMark",
            felder: json!({}),
        };
        match self.sende(&setzung) {
            Ok(Antwort::Ok(_)) => {}
            Ok(Antwort::Absage { satz, .. }) => return self.live_fehler(&satz, "abgelehnt"),
            Err(fehler) => return self.leitung_fehler(&fehler),
        }
        // Gezählt wird nur in der eigenen Aufnahme.
        let eigene = self.eigene_laufende(bild).is_some();
        let marken = eigene.then(|| {
            let mut fach = schloss(&self.eigene_aufnahme);
            fach.as_mut().map_or(0, |e| {
                e.marken += 1;
                e.marken
            })
        });
        let mut mehr = Map::new();
        mehr.insert("aktion".into(), json!("marke"));
        mehr.insert("gesendet".into(), json!(1));
        mehr.insert("laeuft".into(), json!(true));
        mehr.insert(
            "beiS".into(),
            stand.sekunden.map_or(Value::Null, |s| json!(runde(s, 1))),
        );
        if let Some(marken) = marken {
            mehr.insert("eigene".into(), json!(true));
            mehr.insert("marken".into(), json!(marken));
        }
        self.werkzeug_ok("", None, "ok", Value::Object(mehr))
    }

    fn aufnahme_stoppen(&self, bild: &Bild) -> Value {
        if laufend(bild).is_none() {
            *schloss(&self.eigene_aufnahme) = None;
            return self.werkzeug_ok(
                "",
                None,
                "ok",
                json!({
                    "aktion": "stopp",
                    "gesendet": 0,
                    "laeuft": false,
                    "hinweis": "Es lief keine Aufnahme: Es gab nichts zu beenden, gesendet wurde \
                                nichts.",
                }),
            );
        }
        if self.eigene_laufende(bild).is_none() {
            return werkzeug_fehler(
                "Diese Aufnahme hast du in dieser Sitzung nicht selbst gestartet (oder die \
                 Verbindung zur Engine war inzwischen weg): Sie gehört dem Menschen. Beenden \
                 kann sie nur das Werkzeug ueberschreiben mit aktion aufnahmeStoppen - dort \
                 fragt der Host den Menschen. Gesendet wurde nichts.",
                self.mit_kopf(
                    "",
                    None,
                    "aufnahme_fremd",
                    json!({
                        "werkzeug": "ueberschreiben",
                        "aktion": "aufnahmeStoppen",
                        "aufnahme": aufnahme_bild(&bild.status),
                    }),
                ),
            );
        }
        self.aufnahme_beenden(bild, "stopp")
    }

    /// Der gemeinsame Weg von `stopp` (die eigene Aufnahme) und `ueberschreiben` (jede,
    /// nach der Nachfrage).
    pub(crate) fn aufnahme_beenden(&self, bild: &Bild, aktion: &str) -> Value {
        let vorher = laufend(bild);
        let eigene = self.eigene_laufende(bild);
        let mut setzung = Setzung {
            typ: "recStop",
            felder: json!({}),
        };
        if let Some(id) = eigene.as_ref().and_then(|e| e.aufnahme_id) {
            setzung.felder["aufnahmeId"] = json!(id);
        }
        let ende = match self.sende(&setzung) {
            Ok(Antwort::Ok(e)) => e,
            Ok(Antwort::Absage { satz, .. }) => {
                return self.live_fehler(
                    &format!("{satz} zustand (bereich aufnahme) zeigt, ob sie noch läuft."),
                    "abgelehnt",
                );
            }
            Err(fehler) => return self.leitung_fehler(&fehler),
        };
        let danach = self
            .leitung
            .warte(&|b| laufend(b).is_none(), AUFNAHME_FRIST)
            .ok()
            .or_else(|| self.leitung.bild().ok());
        let laeuft_noch = danach.as_ref().is_none_or(|b| laufend(b).is_some());
        *schloss(&self.eigene_aufnahme) = None;
        let mut mehr = Map::new();
        mehr.insert("aktion".into(), json!(aktion));
        if let Some(pfade) = ende.get("pfade").filter(|v| v.is_array()) {
            mehr.insert("pfade".into(), pfade.clone());
        }
        if let Some(id) = ende.get("aufnahmeId").and_then(Value::as_u64) {
            mehr.insert("aufnahmeId".into(), json!(id));
        }
        if let Some(id) = eigene.as_ref().and_then(|e| e.aufnahme_id)
            && ende.get("aufnahmeId").and_then(Value::as_u64) == Some(id)
            && let Some(pfade) = ende.get("pfade").and_then(Value::as_array)
            && !pfade.is_empty()
            && pfade
                .iter()
                .all(|p| p.as_str().is_some_and(|s| !s.is_empty()))
        {
            let mut belegt = crate::Jobstand::neu("aufnahmeBeendet", "eigene Aufnahme");
            belegt.status = "fertig";
            belegt.ergebnis = Some(json!({"aufnahmeId":id,"pfade":pfade}));
            schloss(&self.jobs).insert(LETZTE_EIGENE_AUFNAHME.into(), belegt);
        }
        mehr.insert("gesendet".into(), json!(1));
        mehr.insert("laeuft".into(), json!(laeuft_noch));
        // Die Dauer aus dem letzten Bericht vor dem Stopp: Danach zählt die Engine
        // nichts mehr (rund, höchstens einen Statustakt zu kurz).
        mehr.insert(
            "sekunden".into(),
            vorher
                .as_ref()
                .and_then(|v| v.sekunden)
                .map_or(Value::Null, |s| json!(runde(s, 1))),
        );
        if let Some(quelle) = vorher.as_ref().and_then(|v| v.quelle.clone()) {
            mehr.insert("quelle".into(), json!(quelle));
        }
        match &eigene {
            Some(eigene) => {
                mehr.insert("eigene".into(), json!(true));
                mehr.insert("dateien".into(), json!(eigene.dateien));
                mehr.insert("marken".into(), json!(eigene.marken));
            }
            None => {
                mehr.insert(
                    "hinweis".into(),
                    json!(
                        "Diese Aufnahme hat der Mensch gestartet: Dateiname und Marken kennt \
                         der Adapter nicht, sie liegen im Aufnahmeordner der Engine."
                    ),
                );
            }
        }
        if laeuft_noch {
            mehr.insert(
                "abweichungen".into(),
                json!([
                    "Die Engine hat den Stopp angenommen, der Statusbericht zeigt die Aufnahme \
                     aber noch laufend."
                ]),
            );
        }
        self.werkzeug_ok("", None, "ok", Value::Object(mehr))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testhilfe::{
        Puppenleitung, alle_rechte, bild_mit, dienst_mit_leitung, rechte_ohne, rufe, rufe_text,
    };
    use crate::{Recht, Rechte};
    use std::sync::Arc;

    #[test]
    fn aufnahmekennung_belegt_den_take_auch_ohne_zeitheuristik_und_stop_quittiert_seine_pfade() {
        let mut bild = bild_mit(2);
        bild.status["audio"]["aufnahmeId"] = json!(41);
        let (dienst, leitung) = mit(bild);
        leitung.antwortet(
            "recStart",
            json!({"type":"ok","id":1,"aufnahmeId":41,"pfade":["C:/eigene/take.wav"]}),
        );
        leitung.antwortet(
            "recStop",
            json!({"type":"ok","id":2,"aufnahmeId":41,"pfade":["C:/eigene/take.wav"]}),
        );
        let (start, fehler) = rufe(&dienst, "aufnahme", json!({"aktion":"start","name":"take"}));
        assert!(!fehler, "{start}");
        assert_eq!(start["pfade"], json!(["C:/eigene/take.wav"]));
        leitung.aendere(|b| b.status["audio"]["aufnahmeFrames"] = json!(0));
        let (ende, fehler) = rufe(&dienst, "aufnahme", json!({"aktion":"stopp"}));
        assert!(!fehler, "{ende}");
        assert_eq!(leitung.gesendet()[1].1, json!({"aufnahmeId":41}));
        assert_eq!(ende["pfade"], json!(["C:/eigene/take.wav"]));
        assert_eq!(
            schloss(&dienst.jobs)[LETZTE_EIGENE_AUFNAHME]
                .ergebnis
                .as_ref()
                .unwrap()["aufnahmeId"],
            41
        );
    }

    fn mit_rechten(bild: Bild, rechte: Rechte) -> (Dienst, Arc<Puppenleitung>) {
        let leitung = Arc::new(Puppenleitung::neu(bild));
        (dienst_mit_leitung(Arc::clone(&leitung), rechte), leitung)
    }

    fn mit(bild: Bild) -> (Dienst, Arc<Puppenleitung>) {
        mit_rechten(bild, alle_rechte())
    }

    fn status_von(wert: &Value) -> &str {
        wert["status"].as_str().expect("Status")
    }

    /// Eine Aufnahme, die jemand anderes gestartet hat: Sie steht im Bericht, der
    /// Adapter hat sie nie gesehen.
    fn fremde_aufnahme(sekunden: f64) -> Bild {
        let mut bild = bild_mit(2);
        let a = &mut bild.status["audio"];
        a["aufnahmeLaeuft"] = json!(true);
        a["aufnahmeFrames"] = json!(sekunden * 48_000.0);
        a["aufnahmeQuelle"] = json!("master");
        bild
    }

    fn arten(leitung: &Puppenleitung) -> Vec<String> {
        leitung.gesendet().into_iter().map(|(typ, _)| typ).collect()
    }

    // ── Das Recht ─────────────────────────────────────────────────────────

    #[test]
    fn mcp_aufnahme_mit_spielen_ohne_aufnehmen_geht_nichts_hinaus() {
        // Spielen allein reicht nicht: Die Aufnahme legt eine Datei an.
        let (dienst, leitung) = mit_rechten(bild_mit(2), rechte_ohne(Recht::Aufnehmen));
        assert!(dienst.rechte.spielen && !dienst.rechte.aufnehmen);
        for aktion in AKTIONEN {
            let (z, fehler) = rufe(&dienst, "aufnahme", json!({ "aktion": aktion }));
            assert!(fehler, "{aktion}: {z}");
            assert_eq!(status_von(&z), "recht_fehlt", "{z}");
            assert_eq!(z["recht"], "aufnehmen");
        }
        assert!(
            leitung.gesendet().is_empty(),
            "ohne aufnehmen geht nichts hinaus"
        );
        // Der Effekt bleibt bei spielen: derselbe Dienst setzt ihn.
        let (z, fehler) = rufe(
            &dienst,
            "effekt_setzen",
            json!({ "ort": "master", "art": "hall", "mischung": 0.3 }),
        );
        assert_ne!(status_von(&z), "recht_fehlt", "{fehler}: {z}");
        // Kontrolle: Mit aufnehmen geht derselbe Ruf hinaus.
        let (dienst, leitung) = mit(bild_mit(2));
        let (z, fehler) = rufe(&dienst, "aufnahme", json!({ "aktion": "start" }));
        assert!(!fehler, "{z}");
        assert_eq!(arten(&leitung), ["recStart"]);
    }

    // ── Starten, Marke, Stoppen ───────────────────────────────────────────

    #[test]
    fn mcp_aufnahme_start_nennt_die_dateien_je_quelle_und_sendet_nur_felder_des_protokolls() {
        for (quelle, erwartet) in [
            (None, vec!["abend.wav"]),
            (Some("master"), vec!["abend.wav"]),
            (Some("mikrofon"), vec!["abend-mikro.wav"]),
            (Some("beides"), vec!["abend.wav", "abend-mikro.wav"]),
        ] {
            let (dienst, leitung) = mit(bild_mit(2));
            let mut args = json!({ "aktion": "start", "name": "abend" });
            if let Some(quelle) = quelle {
                args["quelle"] = json!(quelle);
            }
            let (z, fehler) = rufe(&dienst, "aufnahme", args);
            assert!(!fehler, "{z}");
            // Genau `name` und `quelle` - die Felder von `recStart`.
            assert_eq!(
                leitung.gesendet(),
                vec![(
                    "recStart".to_string(),
                    json!({ "name": "abend", "quelle": quelle.unwrap_or("master") })
                )]
            );
            assert_eq!(z["laeuft"], true, "{z}");
            assert_eq!(z["eigene"], true);
            assert_eq!(z["dateien"], json!(erwartet));
            assert_eq!(z["quelle"], quelle.unwrap_or("master"));
            assert_eq!(z["sekunden"], 0.0);
        }
        // Ohne Namen wählt der Adapter einen, der nichts überschreibt.
        let (dienst, leitung) = mit(bild_mit(2));
        let (z, _) = rufe(&dienst, "aufnahme", json!({ "aktion": "start" }));
        let name = leitung.gesendet()[0].1["name"]
            .as_str()
            .expect("Name")
            .to_string();
        assert!(name.starts_with("mcp-") && name.len() > 10, "{name}");
        assert_eq!(z["dateien"], json!([format!("{name}.wav")]));
        // Die Endung darf dabeistehen; sie kommt nicht doppelt.
        let (dienst, leitung) = mit(bild_mit(2));
        rufe(
            &dienst,
            "aufnahme",
            json!({ "aktion": "start", "name": " Abend für Jörg.WAV " }),
        );
        assert_eq!(leitung.gesendet()[0].1["name"], "Abend für Jörg");
    }

    #[test]
    fn mcp_aufnahme_marke_und_stopp_der_eigenen_gehen_ohne_nachfrage() {
        let (dienst, leitung) = mit(bild_mit(2));
        let (z, fehler) = rufe(
            &dienst,
            "aufnahme",
            json!({ "aktion": "start", "name": "set" }),
        );
        assert!(!fehler, "{z}");
        // Die Aufnahme läuft; der Bericht zählt weiter.
        leitung.aendere(|bild| bild.status["audio"]["aufnahmeFrames"] = json!(96_000));
        for nummer in [1, 2] {
            let (z, fehler) = rufe(&dienst, "aufnahme", json!({ "aktion": "marke" }));
            assert!(!fehler, "{z}");
            assert_eq!(z["marken"], nummer, "{z}");
            assert_eq!(z["beiS"], 2.0);
            assert_eq!(z["laeuft"], true);
        }
        // zustand zeigt die eigene Aufnahme mit dem, was nur der Adapter weiss.
        let (z, _) = rufe(&dienst, "zustand", json!({ "bereich": "aufnahme" }));
        assert_eq!(
            z["aufnahme"],
            json!({
                "laeuft": true, "sekunden": 2.0, "quelle": "master", "eigene": true,
                "dateien": ["set.wav"], "marken": 2
            })
        );
        let (z, fehler) = rufe(&dienst, "aufnahme", json!({ "aktion": "stopp" }));
        assert!(!fehler, "{z}");
        assert_eq!(
            arten(&leitung),
            ["recStart", "recMark", "recMark", "recStop"]
        );
        // `recMark` und `recStop` tragen kein Feld (ausser der id des Drahtes).
        assert!(leitung.gesendet()[1..].iter().all(|(_, f)| f == &json!({})));
        assert_eq!(z["laeuft"], false);
        assert_eq!(z["dateien"], json!(["set.wav"]));
        assert_eq!(z["sekunden"], 2.0, "die Dauer vor dem Stopp");
        assert_eq!(z["marken"], 2);
        assert!(z.get("abweichungen").is_none(), "{z}");
        // Danach läuft nichts mehr: zustand ist wieder das Bild der Ruhe ...
        let (z, _) = rufe(&dienst, "zustand", json!({ "bereich": "aufnahme" }));
        assert_eq!(z["aufnahme"], json!({ "laeuft": false }));
        // ... und ein zweiter Stopp sendet nichts.
        let (z, fehler) = rufe(&dienst, "aufnahme", json!({ "aktion": "stopp" }));
        assert!(!fehler, "{z}");
        assert_eq!(z["gesendet"], 0);
        assert_eq!(leitung.gesendet().len(), 4);
        // Eine Marke ohne laufende Aufnahme gibt es nicht.
        let (z, fehler) = rufe(&dienst, "aufnahme", json!({ "aktion": "marke" }));
        assert!(fehler, "{z}");
        assert_eq!(status_von(&z), "keine_aufnahme");
        assert_eq!(leitung.gesendet().len(), 4);
    }

    #[test]
    fn mcp_aufnahme_eine_fremde_wird_nicht_gestoppt_und_der_satz_nennt_den_weg() {
        let (dienst, leitung) = mit(fremde_aufnahme(120.0));
        let (z, fehler) = rufe(&dienst, "aufnahme", json!({ "aktion": "stopp" }));
        assert!(fehler, "{z}");
        assert_eq!(status_von(&z), "aufnahme_fremd", "{z}");
        assert_eq!(z["werkzeug"], "ueberschreiben");
        assert_eq!(z["aktion"], "aufnahmeStoppen");
        assert_eq!(z["aufnahme"]["laeuft"], true);
        assert_eq!(z["aufnahme"]["sekunden"], 120.0);
        assert!(leitung.gesendet().is_empty(), "die Aufnahme läuft weiter");
        let text = rufe_text(&dienst, "aufnahme", json!({ "aktion": "stopp" }));
        assert!(
            text.contains("ueberschreiben") && text.contains("aufnahmeStoppen"),
            "{text}"
        );
        // zustand nennt sie ohne `eigene`.
        let (z, _) = rufe(&dienst, "zustand", json!({ "bereich": "aufnahme" }));
        assert_eq!(
            z["aufnahme"],
            json!({ "laeuft": true, "sekunden": 120.0, "quelle": "master" })
        );
        let (z, fehler) = rufe(&dienst, "aufnahme", json!({ "aktion": "marke" }));
        assert!(!fehler, "{z}");
        assert!(
            z.get("marken").is_none(),
            "seine Marken zählt der Adapter nicht: {z}"
        );
        assert_eq!(arten(&leitung), ["recMark"]);
        // Und eine zweite daneben starten geht nicht.
        let (z, fehler) = rufe(&dienst, "aufnahme", json!({ "aktion": "start" }));
        assert!(fehler, "{z}");
        assert_eq!(status_von(&z), "aufnahme_laeuft");
        assert_eq!(arten(&leitung), ["recMark"]);
        // Kontrolle: Eine selbst gestartete beendet dasselbe Werkzeug ohne Umweg.
        let (dienst, leitung) = mit(bild_mit(2));
        rufe(&dienst, "aufnahme", json!({ "aktion": "start" }));
        let (z, fehler) = rufe(&dienst, "aufnahme", json!({ "aktion": "stopp" }));
        assert!(!fehler, "{z}");
        assert_eq!(arten(&leitung), ["recStart", "recStop"]);
    }

    #[test]
    fn mcp_aufnahme_nach_einem_abriss_gilt_die_eigene_als_die_des_menschen() {
        let (dienst, leitung) = mit(bild_mit(2));
        rufe(
            &dienst,
            "aufnahme",
            json!({ "aktion": "start", "name": "set" }),
        );
        leitung.aendere(|bild| bild.verbindung += 1);
        let (z, fehler) = rufe(&dienst, "aufnahme", json!({ "aktion": "stopp" }));
        assert!(fehler, "{z}");
        assert_eq!(status_von(&z), "aufnahme_fremd", "{z}");
        assert_eq!(arten(&leitung), ["recStart"], "kein recStop");
        let (z, _) = rufe(&dienst, "zustand", json!({ "bereich": "aufnahme" }));
        assert!(z["aufnahme"].get("eigene").is_none(), "{z}");
        let (z, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "aufnahmeStoppen" }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(arten(&leitung), ["recStart", "recStop"]);
        assert_eq!(z["laeuft"], false);
        assert!(z.get("eigene").is_none(), "{z}");
        assert!(z["hinweis"].as_str().is_some_and(|h| h.contains("Mensch")));
    }

    #[test]
    fn mcp_aufnahme_besitz_ist_dieselbe_verbindung_frisch_und_nicht_juenger() {
        let eigene = Eigene {
            aufnahme_id: None,
            quelle: "master".into(),
            dateien: vec!["set.wav".into()],
            verbindung: 1,
            seit: Instant::now(),
            marken: 0,
        };
        let minuten = |m: u64| Duration::from_secs(m * 60);
        // Zehn Minuten nach dem Start läuft im Bericht eine Aufnahme von zehn Minuten.
        assert_eq!(
            besitz(&eigene, &fremde_aufnahme(600.0), minuten(10)),
            Besitz::Eigene
        );
        // Der Bericht hinkt einen Takt hinterher, und eine Mikrofonaufnahme zählt mit
        // 44,1 statt 48 kHz (8 % weniger): beides die eigene.
        assert_eq!(
            besitz(&eigene, &fremde_aufnahme(599.8), minuten(10)),
            Besitz::Eigene
        );
        assert_eq!(
            besitz(&eigene, &fremde_aufnahme(551.0), minuten(10)),
            Besitz::Eigene
        );
        assert_eq!(
            besitz(&eigene, &fremde_aufnahme(0.0), Duration::ZERO),
            Besitz::Eigene
        );
        assert_eq!(
            besitz(&eigene, &fremde_aufnahme(5.0), minuten(10)),
            Besitz::Fremd
        );
        assert_eq!(
            besitz(&eigene, &fremde_aufnahme(400.0), minuten(10)),
            Besitz::Fremd
        );
        // Es läuft keine mehr: jemand hat sie beendet.
        assert_eq!(besitz(&eigene, &bild_mit(2), minuten(10)), Besitz::Fremd);
        // Eine andere Verbindung (Abriss, Neustart der Engine) - auch wenn die Dauer passte.
        let mut neu_verbunden = fremde_aufnahme(600.0);
        neu_verbunden.verbindung = 2;
        assert_eq!(besitz(&eigene, &neu_verbunden, minuten(10)), Besitz::Fremd);
        // Ein veralteter Bericht oder einer ohne Dauer: unsicher - kein Stopp, aber
        // das Gemerkte bleibt.
        let mut alt = fremde_aufnahme(600.0);
        alt.alter = Duration::from_secs(3);
        assert_eq!(besitz(&eigene, &alt, minuten(10)), Besitz::Unsicher);
        let mut ohne_dauer = fremde_aufnahme(600.0);
        ohne_dauer.status["audio"]
            .as_object_mut()
            .expect("Objekt")
            .remove("aufnahmeFrames");
        assert_eq!(besitz(&eigene, &ohne_dauer, minuten(10)), Besitz::Unsicher);
    }

    #[test]
    fn mcp_aufnahme_unsicher_stoppt_nicht_und_vergisst_nicht() {
        let (dienst, leitung) = mit(bild_mit(2));
        rufe(&dienst, "aufnahme", json!({ "aktion": "start" }));
        // Der Bericht ist drei Sekunden alt: Der Adapter weiss nicht, was läuft.
        leitung.aendere(|bild| bild.alter = Duration::from_secs(3));
        let (z, fehler) = rufe(&dienst, "aufnahme", json!({ "aktion": "stopp" }));
        assert!(fehler, "{z}");
        assert_eq!(status_von(&z), "aufnahme_fremd");
        assert_eq!(arten(&leitung), ["recStart"]);
        // Der Bericht ist wieder frisch: Es ist weiter die eigene.
        leitung.aendere(|bild| bild.alter = Duration::from_millis(50));
        let (z, fehler) = rufe(&dienst, "aufnahme", json!({ "aktion": "stopp" }));
        assert!(!fehler, "{z}");
        assert_eq!(arten(&leitung), ["recStart", "recStop"]);
    }

    #[test]
    fn mcp_aufnahme_eine_absage_der_engine_merkt_nichts() {
        let (dienst, leitung) = mit(bild_mit(2));
        leitung.antwortet(
            "recStart",
            json!({
                "type": "error", "id": 1, "code": "badRequest",
                "message": "set.wav gibt es schon — bitte einen anderen Namen wählen"
            }),
        );
        let (z, fehler) = rufe(
            &dienst,
            "aufnahme",
            json!({ "aktion": "start", "name": "set" }),
        );
        assert!(fehler, "{z}");
        assert_eq!(status_von(&z), "abgelehnt");
        let text = rufe_text(
            &dienst,
            "aufnahme",
            json!({ "aktion": "start", "name": "set" }),
        );
        assert!(
            text.contains("gibt es schon"),
            "der Satz der Engine kommt durch: {text}"
        );
        leitung.aendere(|bild| bild.status["audio"]["aufnahmeLaeuft"] = json!(true));
        let (z, fehler) = rufe(&dienst, "aufnahme", json!({ "aktion": "stopp" }));
        assert!(fehler, "{z}");
        assert_eq!(status_von(&z), "aufnahme_fremd");
    }

    // ── ueberschreiben ────────────────────────────────────────────────────

    #[test]
    fn mcp_aufnahme_stoppen_ohne_aufnehmen_geht_nichts_hinaus_mit_geht_es() {
        // Bearbeiten und spielen reichen nicht: Wer nicht aufnehmen darf, beendet auch
        // keine Aufnahme.
        let (dienst, leitung) = mit_rechten(fremde_aufnahme(30.0), rechte_ohne(Recht::Aufnehmen));
        let (z, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "aufnahmeStoppen" }),
        );
        assert!(fehler, "{z}");
        assert_eq!(status_von(&z), "recht_fehlt", "{z}");
        assert_eq!(z["recht"], "aufnehmen");
        assert!(leitung.gesendet().is_empty(), "nichts geht hinaus");
        // Kontrolle: Mit aufnehmen geht derselbe Ruf hinaus.
        let (dienst, leitung) = mit(fremde_aufnahme(30.0));
        let (z, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "aufnahmeStoppen" }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(leitung.gesendet(), vec![("recStop".to_string(), json!({}))]);
    }

    #[test]
    fn mcp_aufnahme_ueberschreiben_beendet_die_fremde_und_braucht_beide_rechte() {
        for fehlend in [Recht::Bearbeiten, Recht::Spielen] {
            let (dienst, leitung) = mit_rechten(fremde_aufnahme(30.0), rechte_ohne(fehlend));
            let (z, fehler) = rufe(
                &dienst,
                "ueberschreiben",
                json!({ "aktion": "aufnahmeStoppen" }),
            );
            assert!(fehler, "{z}");
            assert_eq!(status_von(&z), "recht_fehlt");
            assert_eq!(z["recht"], fehlend.wort());
            assert!(leitung.gesendet().is_empty());
        }
        let (dienst, leitung) = mit(fremde_aufnahme(30.0));
        let (z, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "aufnahmeStoppen" }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(leitung.gesendet(), vec![("recStop".to_string(), json!({}))]);
        assert_eq!(z["aktion"], "aufnahmeStoppen");
        assert_eq!(z["laeuft"], false);
        assert_eq!(z["sekunden"], 30.0);
        assert_eq!(z["quelle"], "master");
        // Ohne laufende Aufnahme geht nichts hinaus.
        let (z, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "aufnahmeStoppen" }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(z["gesendet"], 0);
        assert_eq!(leitung.gesendet().len(), 1);
    }

    // ── Der Planer ────────────────────────────────────────────────────────

    #[test]
    fn mcp_aufnahme_prueft_alles_bevor_etwas_hinausgeht() {
        let (dienst, leitung) = mit(bild_mit(2));
        for args in [
            json!({}),
            json!({ "aktion": "pause" }),
            json!({ "aktion": "start", "quelle": "summe" }),
            json!({ "aktion": "start", "quelle": "beide" }),
            json!({ "aktion": "start", "name": "   " }),
            json!({ "aktion": "start", "name": "../set" }),
            json!({ "aktion": "start", "name": "ordner/set" }),
            json!({ "aktion": "start", "name": "C:set" }),
            json!({ "aktion": "start", "name": "set.mp3" }),
            json!({ "aktion": "start", "name": "zeile\numbruch" }),
            json!({ "aktion": "start", "name": "x".repeat(65) }),
            json!({ "aktion": "start", "name": 7 }),
            json!({ "aktion": "start", "quelle": "rechner" }),
            json!({ "aktion": "start", "pfad": "D:/musik/set.wav" }),
            json!({ "aktion": "marke", "name": "hier" }),
            json!({ "aktion": "stopp", "quelle": "master" }),
        ] {
            let (z, fehler) = rufe(&dienst, "aufnahme", args.clone());
            assert!(fehler, "{args}: {z}");
            assert_eq!(status_von(&z), "ungueltig", "{args}: {z}");
        }
        assert!(leitung.gesendet().is_empty(), "nichts davon ging hinaus");
        let absage = plane(&json!({ "aktion": "start", "quelle": "rechner" })).unwrap_err();
        assert!(absage.contains("„Vom Rechner“"), "{absage}");
        // Kontrolle: 64 Zeichen, Umlaute, Leerzeichen, _ und - gehen.
        assert_eq!(name_pruefen(&"x".repeat(64)), Ok("x".repeat(64)));
        assert_eq!(
            name_pruefen("Jörgs Abend_2-b"),
            Ok("Jörgs Abend_2-b".to_string())
        );
        assert_eq!(dateien("a", "beides"), ["a.wav", "a-mikro.wav"]);
        // Vier Bytes vor dem Ende liegen mitten in einem Zeichen: ein Satz, kein Panic.
        assert!(name_pruefen("ö€").is_err());
        assert_eq!(name_pruefen("öü.wav"), Ok("öü".to_string()));
    }
}
