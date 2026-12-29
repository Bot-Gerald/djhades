//! Eine Datei untersuchen: die Werkzeuge, mit denen der Agent sagen kann, wie ein Titel oder eine Aufnahme klingt, ohne sie zu hören.
//!
//! Zwei Reichweiten, und jede Antwort sagt ihre. Der Verlauf kommt aus der Pyramide der Detailwelle und reicht über die ganze Datei.
//! Lautheit, Einsätze, Noten und Spektrum rechnet die Engine über ein Analysefenster von höchstens 90 Sekunden — und liegt es dort, wo
//! `vonS`/`bisS` es hinlegen, auch hinter den ersten 90 Sekunden. Ohne Bereich sind es die ersten 90 s; wo das kürzt, steht `nurErsteS` in
//! der Antwort und daneben `weiterAbS`.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
#[cfg(test)]
use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::aufnahme_wahl::{Wahl, dateiname, mit_wahl, waehle};
use crate::http::{Motor, url_kodieren};
use crate::klangdaten::{
    Pyramide, Rohantwort, abtastwerte_lesen, db_aus_leistung, notenname, pyramide_lesen,
    spektrogramm_lesen, uebersicht_lesen,
};
use crate::ws::{Leitung, deck_index};
use crate::zustand::{gerundet, runde};
use crate::{
    Dienst, Jobstand, Jobtafel, Recht, fehler_satz, schloss, text_von, werkzeug_fehler, zahl_von,
};

/// Wie viele Abschnitte ein Verlauf ohne Angabe hat, und die Grenzen.
const ABSCHNITTE_VORGABE: i64 = 24;
const ABSCHNITTE_MIN: i64 = 4;
const ABSCHNITTE_MAX: i64 = 60;
/// Das Analysefenster der Engine, wenn sie es nicht selbst nennt: so lang sieht ein
/// Aufruf höchstens - wo, bestimmt der Bereich.
const FENSTER_S: f64 = 90.0;
/// In wie vielen Stücken `einsaetze` einen Bereich höchstens abläuft (acht
/// Fenster sind zwölf Minuten); dahinter nennt die Antwort `weiterAbS`.
const EINSATZ_STUECKE_MAX: usize = 8;

// ── Schemata ──────────────────────────────────────────────────────────────

fn quelle_felder() -> Value {
    json!({
        "pfad": { "type": "string", "description": "Audiodatei in einer erlaubten Wurzel (aus bibliothek_suchen oder aufnahmen_finden)" },
        "aufnahme": { "type": "string", "description": "Statt pfad: die datei aus aufnahmen_finden (mit Endung trifft sie nur diesen Typ; ein Name ohne Endung gilt nur, wenn ihn genau eine Datei trägt, sonst mehrdeutig) oder letzte" }
    })
}

fn schema_mit(mehr: Value, pflicht: &[&str]) -> Value {
    let mut felder = quelle_felder();
    if let (Some(ziel), Some(quelle)) = (felder.as_object_mut(), mehr.as_object()) {
        for (name, wert) in quelle {
            ziel.insert(name.clone(), wert.clone());
        }
    }
    json!({ "type": "object", "properties": felder, "required": pflicht })
}

pub fn schema_aufnahmen() -> Value {
    json!({
        "type": "object",
        "properties": {
            "max": { "type": "integer", "description": "Wie viele höchstens (1 bis 50, Vorgabe 20), neueste zuerst" }
        }
    })
}

pub fn schema_datei() -> Value {
    schema_mit(
        json!({
            "teile": {
                "type": "array",
                "items": { "type": "string", "enum": ["lautheit", "tempo", "verlauf"] },
                "description": "Was gemessen wird; Vorgabe alle drei"
            },
            "abschnitte": { "type": "integer", "description": "In wie viele Abschnitte der Verlauf geteilt wird (4 bis 60, Vorgabe 24)" },
            "vonS": { "type": "number", "description": "Beginn des Bereichs in Sekunden" },
            "bisS": { "type": "number", "description": "Ende des Bereichs in Sekunden" }
        }),
        &[],
    )
}

pub fn schema_deck() -> Value {
    json!({
        "type": "object",
        "properties": {
            "deck": { "type": "string", "description": "a bis p" },
            "abschnitte": { "type": "integer", "description": "4 bis 60, Vorgabe 24" }
        },
        "required": ["deck"]
    })
}

pub fn schema_einsaetze() -> Value {
    schema_mit(
        json!({
            "empfindlichkeit": { "type": "number", "description": "0 bis 1, grösser findet mehr" },
            "abstandS": { "type": "number", "description": "Mindestabstand zweier Einsätze in Sekunden" },
            "tempo": { "type": "number", "description": "BPM: dann kommt ein Muster aus 16 Schritten je Takt mit (ab vonS gezählt, nur wenn der Bereich in ein Stück passt)" },
            "vonS": { "type": "number", "description": "Beginn des Bereichs, irgendwo in der Datei (ohne vonS und bisS: die ersten 90 s)" },
            "bisS": { "type": "number", "description": "Ende; über 90 s läuft das Werkzeug in Stücken (höchstens zwölf Minuten je Ruf, weiterAbS nennt den Rest)" },
            "max": { "type": "integer", "description": "Wie viele Einsätze höchstens (1 bis 256, Vorgabe 64)" }
        }),
        &[],
    )
}

pub fn schema_noten() -> Value {
    schema_mit(
        json!({
            "vonS": { "type": "number", "description": "Beginn in Sekunden (Vorgabe 0)" },
            "bisS": { "type": "number", "description": "Ende; höchstens 60 s nach vonS" },
            "tempo": { "type": "number", "description": "BPM (20 bis 300): dann kommen Ticks (960 je Viertel) mit" },
            "schwelle": { "type": "number", "description": "YIN-Schwelle 0,01 bis 0,9; kleiner ist strenger" },
            "minHz": { "type": "number" },
            "maxHz": { "type": "number" },
            "max": { "type": "integer", "description": "Wie viele Noten höchstens (1 bis 200, Vorgabe 64)" }
        }),
        &[],
    )
}

pub fn schema_spektrum() -> Value {
    let mut schema = schema_mit(
        json!({
            "vonS": { "type": "number", "description": "Beginn in Sekunden (Vorgabe 0)" },
            "bisS": { "type": "number", "description": "Ende (Vorgabe 30 s nach vonS)" },
            "baender": { "type": "integer", "description": "3 bis 16, Vorgabe 8; logarithmisch von 20 Hz bis Nyquist" },
            "abschnitte": { "type": "integer", "description": "1 bis 48, Vorgabe 12" }
        }),
        &[],
    );
    for (feld, wert) in crate::klangbild::felder().as_object().into_iter().flatten() {
        schema["properties"][feld] = wert.clone();
    }
    schema
}

pub fn schema_stelle() -> Value {
    schema_mit(
        json!({
            "beiS": { "type": "number", "description": "Die Stelle in Sekunden" },
            "fensterMs": { "type": "number", "description": "Wie viel um die Stelle herum (1 bis 500, Vorgabe 20)" }
        }),
        &["beiS"],
    )
}

pub fn schema_vergleich() -> Value {
    let seite = json!({
        "type": "object",
        "properties": {
            "pfad": { "type": "string" },
            "aufnahme": { "type": "string" },
            "vonS": { "type": "number" },
            "bisS": { "type": "number" }
        }
    });
    json!({
        "type": "object",
        "properties": {
            "a": seite,
            "b": seite,
            "einsaetze": { "type": "boolean", "description": "Die Einsätze beider Seiten zeitlich abgleichen (ab dem jeweiligen vonS): getroffen, fehlend, zusätzlich, Versatz" },
            "toleranzMs": { "type": "number", "description": "Wie weit zwei Einsätze auseinander liegen dürfen und noch derselbe sind (1 bis 100, Vorgabe 25)" },
            "abschnitte": { "type": "integer", "description": "Den Verlauf in so viele gleiche Abschnitte teilen und je Abschnitt vergleichen (2 bis 24)" }
        },
        "required": ["a", "b"]
    })
}

pub fn schema_trennen() -> Value {
    schema_mit(
        json!({
            "aktion": {
                "type": "string",
                "enum": ["status", "trennen", "schalter"],
                "description": "status (Vorgabe): Anbieter und ob eingeschaltet. trennen: zwei HPSS- oder vier UMX-HQ-WAVs als Job. schalter: ein- oder ausschalten (braucht zusätzlich das Recht system)"
            },
            "an": { "type": "boolean", "description": "Nur bei schalter" },
            "anbieter": { "type": "string", "description": "hpss (Vorgabe): harmonisch/perkussiv; umxhq: vocals/drums/bass/other, eigene gepruefte Gewichte erforderlich, maximal 20 s beziehungsweise 960000 Frames; status mit umxhq zeigt Installation und Grenzen" },
            "vonS": {"type":"number","description":"Beginn im Original in Sekunden, auch hinter 90 s; ohne Bereich ab 0."},
            "bisS": {"type":"number","description":"Exklusives Ende. Der begrenzte WAV-Ausschnitt beginnt bei 0; material nennt Originalbereich und Fortsetzung."}
        }),
        &[],
    )
}

// ── Der Weg zur Engine ────────────────────────────────────────────────────

/// Der Satz zu einer Absage der Engine. Sie sagt nicht, ob der Pfad oder die
/// Marke fehlt (kein Orakel) — der Adapter sagt, was daraus folgt.
fn absage(status: u16, text: &str) -> String {
    match status {
        404 => format!(
            "Die Engine gibt diese Datei nicht heraus ({text}): Es gibt sie nicht, oder sie liegt \
             ausserhalb der erlaubten Ordner."
        ),
        423 => format!(
            "Die Datei wird gerade geschrieben ({text}). Eine laufende Aufnahme lässt sich erst \
             nach dem Stopp untersuchen."
        ),
        _ => format!("Engine-Status {status}: {text}"),
    }
}

fn hole_json(motor: &dyn Motor, pfad: &str) -> Result<Value, String> {
    let antwort = motor.hole(pfad).map_err(|f| fehler_satz(&f))?;
    if antwort.status == 200 {
        Ok(antwort.wert())
    } else {
        Err(absage(antwort.status, antwort.rumpf.trim()))
    }
}

fn hole_block(motor: &dyn Motor, pfad: &str) -> Result<Vec<u8>, String> {
    let antwort: Rohantwort = motor.hole_bytes(pfad).map_err(|f| fehler_satz(&f))?;
    if antwort.status == 200 {
        Ok(antwort.bytes)
    } else {
        Err(absage(antwort.status, &antwort.text()))
    }
}

fn zahl_feld(args: &Value, feld: &str) -> Result<Option<f64>, String> {
    match args.get(feld) {
        None | Some(Value::Null) => Ok(None),
        Some(wert) => wert
            .as_f64()
            .filter(|z| z.is_finite())
            .map(Some)
            .ok_or_else(|| format!("{feld} muss eine Zahl sein.")),
    }
}

/// Eine ganze Zahl in Grenzen, mit Vorgabe. Ausserhalb wird abgelehnt, nicht
/// still geklemmt.
fn ganz_feld(args: &Value, feld: &str, vorgabe: i64, min: i64, max: i64) -> Result<usize, String> {
    match args.get(feld) {
        None | Some(Value::Null) => Ok(vorgabe as usize),
        Some(_) => zahl_von(args, feld)
            .filter(|n| (min..=max).contains(n))
            .map(|n| n as usize)
            .ok_or_else(|| format!("{feld} ist eine ganze Zahl von {min} bis {max}.")),
    }
}

/// `&von_s=…&bis_s=…` für die Routen, die einen Bereich nehmen.
fn bereich_abfrage(von: Option<f64>, bis: Option<f64>) -> String {
    let mut text = String::new();
    if let Some(von) = von {
        text.push_str(&format!("&von_s={von}"));
    }
    if let Some(bis) = bis {
        text.push_str(&format!("&bis_s={bis}"));
    }
    text
}

fn db_wert(leistung: f64) -> Value {
    gerundet(db_aus_leistung(leistung, -48.0), 1)
}

// ── Der Verlauf ───────────────────────────────────────────────────────────

/// Ein Stück des Verlaufs. Pegel und Bänder als Leistung, damit sich
/// mitteln lässt; Dezibel entstehen erst in der Antwort.
#[derive(Debug, Clone, Default, PartialEq)]
struct Abschnitt {
    von_s: f64,
    bis_s: f64,
    pegel: f64,
    spitze: Option<f64>,
    tief: f64,
    mitte: f64,
    hoch: f64,
    einsaetze: u32,
}

/// Fasst die Spalten der Pyramide zu höchstens `n` Abschnitten zusammen.
fn abschnitte_aus_pyramide(p: &Pyramide, n: usize) -> Vec<Abschnitt> {
    let gesamt = p.spalten.len();
    if gesamt == 0 {
        return Vec::new();
    }
    let n = n.clamp(1, gesamt);
    let dauer = p.spalte_s();
    (0..n)
        .map(|i| {
            let (ab, bis) = (
                i * gesamt / n,
                ((i + 1) * gesamt / n).max(i * gesamt / n + 1),
            );
            let stueck = &p.spalten[ab..bis.min(gesamt)];
            let zahl = stueck.len().max(1) as f64;
            Abschnitt {
                von_s: p.von_s() + ab as f64 * dauer,
                bis_s: p.von_s() + bis.min(gesamt) as f64 * dauer,
                pegel: stueck.iter().map(|s| s.rms_leistung).sum::<f64>() / zahl,
                spitze: stueck
                    .iter()
                    .filter_map(|s| s.spitze)
                    .fold(None, |a: Option<f64>, d| Some(a.map_or(d, |x| x.max(d)))),
                tief: stueck.iter().map(|s| s.tief).sum::<f64>() / zahl,
                mitte: stueck.iter().map(|s| s.mitte).sum::<f64>() / zahl,
                hoch: stueck.iter().map(|s| s.hoch).sum::<f64>() / zahl,
                einsaetze: stueck.iter().filter(|s| s.einsatz > 0).count() as u32,
            }
        })
        .collect()
}

fn verlaufsbild(pegel_db: &[Option<f64>]) -> String {
    let Some(max) = pegel_db.iter().flatten().copied().reduce(f64::max) else {
        return "_".repeat(pegel_db.len());
    };
    pegel_db
        .iter()
        .map(|db| match db.map(|d| max - d) {
            Some(x) if x <= 3.0 => '#',
            Some(x) if x <= 6.0 => '=',
            Some(x) if x <= 12.0 => ':',
            Some(x) if x <= 24.0 => '.',
            _ => '_',
        })
        .collect()
}

/// Der Verlauf als Antwort: Reihen je Abschnitt und, was sich daraus eindeutig
/// lesen lässt (lautester und leisester Abschnitt, grösster Anstieg und
/// Abfall, ab wann es voll ist, ab wann es ausklingt).
fn verlauf_json(stuecke: &[Abschnitt], pegel_name: &str, mit_baendern: bool) -> Value {
    let mut v = Map::new();
    let Some((erster, letzter)) = stuecke.first().zip(stuecke.last()) else {
        return json!({ "abschnitte": 0 });
    };
    let pegel: Vec<Option<f64>> = stuecke
        .iter()
        .map(|a| db_aus_leistung(a.pegel, -48.0))
        .collect();
    v.insert("vonS".into(), json!(runde(erster.von_s, 2)));
    v.insert("bisS".into(), json!(runde(letzter.bis_s, 2)));
    v.insert("abschnitte".into(), json!(stuecke.len()));
    v.insert(
        "abschnittS".into(),
        json!(runde(
            (letzter.bis_s - erster.von_s) / stuecke.len() as f64,
            2
        )),
    );
    v.insert("bild".into(), json!(verlaufsbild(&pegel)));
    v.insert(
        pegel_name.into(),
        json!(pegel.iter().map(|d| gerundet(*d, 1)).collect::<Vec<_>>()),
    );
    if stuecke.iter().any(|a| a.spitze.is_some()) {
        v.insert(
            "spitzeDb".into(),
            json!(
                stuecke
                    .iter()
                    .map(|a| gerundet(a.spitze, 1))
                    .collect::<Vec<_>>()
            ),
        );
    }
    if mit_baendern {
        for (name, wert) in [
            (
                "tiefDb",
                stuecke.iter().map(|a| a.tief).collect::<Vec<f64>>(),
            ),
            ("mitteDb", stuecke.iter().map(|a| a.mitte).collect()),
            ("hochDb", stuecke.iter().map(|a| a.hoch).collect()),
        ] {
            v.insert(
                name.into(),
                json!(wert.into_iter().map(db_wert).collect::<Vec<_>>()),
            );
        }
    }
    if stuecke.iter().any(|a| a.einsaetze > 0) {
        v.insert(
            "einsaetze".into(),
            json!(stuecke.iter().map(|a| a.einsaetze).collect::<Vec<_>>()),
        );
    }
    let mit_index: Vec<(usize, f64)> = pegel
        .iter()
        .enumerate()
        .filter_map(|(i, d)| d.map(|d| (i, d)))
        .collect();
    if let Some((i, db)) = mit_index.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1)) {
        v.insert(
            "lautester".into(),
            json!({ "abS": runde(stuecke[i].von_s, 1), "db": runde(db, 1) }),
        );
        // Voll: der erste Abschnitt, der bis auf 3 dB an den lautesten kommt.
        if let Some((erst, _)) = mit_index.iter().find(|(_, d)| db - d <= 3.0) {
            v.insert("vollAbS".into(), json!(runde(stuecke[*erst].von_s, 1)));
        }
        // Ausklang: hinter dem letzten Abschnitt, der noch bis auf 12 dB herankommt.
        if let Some((zuletzt, _)) = mit_index.iter().rev().find(|(_, d)| db - d <= 12.0)
            && zuletzt + 1 < stuecke.len()
        {
            v.insert(
                "ausklangAbS".into(),
                json!(runde(stuecke[zuletzt + 1].von_s, 1)),
            );
        }
    }
    if let Some((i, db)) = mit_index.iter().copied().min_by(|a, b| a.1.total_cmp(&b.1)) {
        v.insert(
            "leisester".into(),
            json!({ "abS": runde(stuecke[i].von_s, 1), "db": runde(db, 1) }),
        );
    }
    let boden = |d: Option<f64>| d.unwrap_or(-48.0);
    let spruenge: Vec<(usize, f64)> = (1..pegel.len())
        .map(|i| (i, boden(pegel[i]) - boden(pegel[i - 1])))
        .collect();
    if let Some((i, db)) = spruenge.iter().copied().max_by(|a, b| a.1.total_cmp(&b.1))
        && db >= 3.0
    {
        v.insert(
            "groessterAnstieg".into(),
            json!({ "beiS": runde(stuecke[i].von_s, 1), "db": runde(db, 1) }),
        );
    }
    if let Some((i, db)) = spruenge.iter().copied().min_by(|a, b| a.1.total_cmp(&b.1))
        && db <= -3.0
    {
        v.insert(
            "groessterAbfall".into(),
            json!({ "beiS": runde(stuecke[i].von_s, 1), "db": runde(db, 1) }),
        );
    }
    Value::Object(v)
}

// ── Jobs ──────────────────────────────────────────────────────────────────

pub(crate) struct Lauf {
    id: String,
    abbruch: Arc<AtomicBool>,
    tafel: Jobtafel,
    pub(crate) motor: Arc<dyn Motor>,
}

impl Lauf {
    pub(crate) fn abgebrochen(&self) -> bool {
        self.abbruch.load(Ordering::SeqCst)
    }

    pub(crate) fn fortschritt(&self, anteil: f64, zwischen: Option<Value>) {
        if let Some(stand) = schloss(&self.tafel).get_mut(&self.id)
            && stand.status == "laeuft"
        {
            stand.fortschritt = Some(runde(anteil.clamp(0.0, 1.0), 2));
            if zwischen.is_some() {
                stand.zwischen = zwischen;
            }
        }
    }
}

impl Dienst {
    /// Startet `arbeit` als Job und antwortet sofort mit seiner Kennung.
    pub(crate) fn klang_job(
        &self,
        art: &str,
        ziel: &str,
        arbeit: impl FnOnce(&Lauf) -> Result<Value, String> + Send + 'static,
    ) -> Value {
        let generation =
            match self
                .zaehler
                .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
            {
                Ok(vorher) => vorher + 1,
                Err(_) => {
                    return self
                        .engine_absage("Keine weitere eindeutige Auftragsnummer verfuegbar");
                }
            };
        let id = format!("{}-job-{generation}", self.sitzungs_id);
        let auftrag = match crate::analyse_auftrag::Auftrag::anmelden(
            Arc::clone(&self.motor),
            &self.sitzungs_id,
            generation,
        ) {
            Ok(auftrag) => auftrag,
            Err(grund) => return self.engine_absage(&grund),
        };
        let abbruch = Arc::new(AtomicBool::new(false));
        schloss(&self.jobs).insert(id.clone(), Jobstand::neu(art, ziel));
        schloss(&self.laufend).insert(id.clone(), Arc::clone(&abbruch));
        schloss(&self.abbruchwege).insert(id.clone(), auftrag.clone());
        let lauf = Lauf {
            id: id.clone(),
            abbruch,
            tafel: Arc::clone(&self.jobs),
            motor: auftrag.clone(),
        };
        let laufend = Arc::clone(&self.laufend);
        let abbruchwege = Arc::clone(&self.abbruchwege);
        let arbeitsauftrag = auftrag.clone();
        // Der Job läuft unter der Diagnosekennung des Rufs, der ihn startete.
        let diagnose = crate::http::diagnose_kennung();
        let gestartet = std::thread::Builder::new().name(id.clone()).spawn(move || {
            let ergebnis = crate::http::diagnose_mit(diagnose, || {
                if lauf.abgebrochen() {
                    Err("vor dem Start abgebrochen".to_string())
                } else {
                    arbeit(&lauf)
                }
            });
            arbeitsauftrag.beenden();
            // Erst die Laufliste, dann die Tafel - dieselbe Reihenfolge wie
            // `job_abbrechen`, nie beide Schlösser zugleich.
            schloss(&laufend).remove(&lauf.id);
            let mut tafel = schloss(&lauf.tafel);
            let Some(stand) = tafel.get_mut(&lauf.id) else {
                return;
            };
            // Ein abgebrochener Job bleibt abgebrochen.
            if stand.status == "laeuft" {
                match ergebnis {
                    Ok(wert) => {
                        stand.status = "fertig";
                        stand.fortschritt = Some(1.0);
                        stand.zwischen = None;
                        stand.ergebnis = Some(wert);
                    }
                    Err(grund) => {
                        stand.status = "gescheitert";
                        stand.grund = Some(grund);
                    }
                }
            }
            drop(tafel);
            schloss(&abbruchwege).remove(&lauf.id);
        });
        if let Err(grund) = gestartet {
            auftrag.beenden();
            schloss(&self.jobs).remove(&id);
            schloss(&self.laufend).remove(&id);
            schloss(&self.abbruchwege).remove(&id);
            return werkzeug_fehler(
                &format!("Der Adapter konnte keinen Arbeitsfaden starten: {grund}."),
                self.kopf("", None, "gescheitert"),
            );
        }
        self.werkzeug_ok(
            "",
            None,
            "laeuft",
            json!({ "jobId": id, "art": art, "ziel": ziel }),
        )
    }

    fn eingabe_fehler(&self, satz: &str) -> Value {
        werkzeug_fehler(satz, self.kopf("", None, "wert_unzulaessig"))
    }

    fn engine_absage(&self, satz: &str) -> Value {
        werkzeug_fehler(satz, self.kopf("", None, "abgelehnt"))
    }

    /// Die Datei, um die es geht: `pfad` direkt oder eine `aufnahme` aus dem
    /// Aufnahmeordner der Engine, beim Namen nach der einen Regel
    /// (`aufnahme_wahl.rs`) oder `letzte`. Die Wahl kommt mit, damit die Antwort
    /// sie nennt; mit `pfad` gibt es keine.
    pub(crate) fn quelle(&self, args: &Value) -> Result<(String, Option<Wahl>), Value> {
        if let Some(pfad) = text_von(args, "pfad") {
            return Ok((pfad, None));
        }
        let Some(name) = text_von(args, "aufnahme") else {
            return Err(werkzeug_fehler(
                "Es fehlt die Datei: pfad (aus bibliothek_suchen oder aufnahmen_finden) oder \
                 aufnahme (die datei aus aufnahmen_finden, oder letzte).",
                self.kopf("", None, "unvollstaendig"),
            ));
        };
        let liste =
            hole_json(self.motor.as_ref(), "/aufnahmen").map_err(|s| self.engine_absage(&s))?;
        let eintraege = liste
            .get("aufnahmen")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        let wahl = waehle(eintraege, &name, true).map_err(|f| self.wahl_absage(&f))?;
        Ok((wahl.datei.pfad.clone(), Some(wahl)))
    }

    // ── aufnahmen_finden ──────────────────────────────────────────────────

    pub(crate) fn aufnahmen_finden(&self, args: &Value) -> Value {
        let max = match ganz_feld(args, "max", 20, 1, 50) {
            Ok(max) => max,
            Err(satz) => return self.eingabe_fehler(&satz),
        };
        let liste = match hole_json(self.motor.as_ref(), "/aufnahmen") {
            Ok(liste) => liste,
            Err(satz) => return self.engine_absage(&satz),
        };
        let alle = liste
            .get("aufnahmen")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        let jetzt_ms = std::time::SystemTime::now()
            .duration_since(std::time::UNIX_EPOCH)
            .map_or(0, |d| d.as_millis() as u64);
        let gezeigt: Vec<Value> = alle
            .iter()
            .take(max)
            .map(|e| {
                let mut a = Map::new();
                for feld in ["name", "pfad"] {
                    a.insert(feld.into(), e.get(feld).cloned().unwrap_or(Value::Null));
                }
                // Der Name der Engine ist ohne Endung und kann mehreren Dateien
                // gehören (Titel.wav, Titel.mp3); die Datei mit Endung ist eindeutig.
                if let Some(pfad) = e.get("pfad").and_then(Value::as_str) {
                    a.insert("datei".into(), json!(dateiname(pfad)));
                }
                if let Some(dauer) = e.get("dauerS").and_then(Value::as_f64) {
                    a.insert("dauerS".into(), json!(runde(dauer, 1)));
                }
                if let Some(zeit) = e.get("zeitMs").and_then(Value::as_u64)
                    && jetzt_ms >= zeit
                {
                    a.insert("vorMin".into(), json!((jetzt_ms - zeit) / 60_000));
                }
                Value::Object(a)
            })
            .collect();
        let mut mehr = json!({
            "ordner": liste.get("ordner").cloned().unwrap_or(Value::Null),
            "anzahl": alle.len(),
            "aufnahmen": gezeigt,
        });
        if let Some(objekt) = mehr.as_object_mut() {
            if alle.len() > max {
                objekt.insert("gekuerzt".into(), json!(true));
            }
            if let Some(zustand) = liste.get("zustand").and_then(Value::as_str)
                && zustand != "gelesen"
            {
                objekt.insert("zustand".into(), json!(zustand));
            }
        }
        self.werkzeug_ok("", None, "ok", mehr)
    }

    // ── datei_untersuchen ─────────────────────────────────────────────────

    pub(crate) fn datei_untersuchen(&self, args: &Value) -> Value {
        let (pfad, wahl) = match self.quelle(args) {
            Ok(quelle) => quelle,
            Err(fehler) => return fehler,
        };
        let wunsch = match datei_wunsch(args) {
            Ok(wunsch) => wunsch,
            Err(satz) => return self.eingabe_fehler(&satz),
        };
        let leitung = Arc::clone(&self.leitung);
        let ziel = pfad.clone();
        let antwort = self.klang_job("untersuchung", &ziel, move |lauf| {
            untersuche_datei(lauf.motor.as_ref(), leitung.as_ref(), lauf, &pfad, &wunsch)
        });
        mit_wahl(antwort, wahl.as_ref())
    }

    // ── deck_verlauf ──────────────────────────────────────────────────────

    pub(crate) fn deck_verlauf(&self, args: &Value) -> Value {
        let Some((deck, index)) =
            text_von(args, "deck").and_then(|d| Some((d.clone(), deck_index(&d)?)))
        else {
            return werkzeug_fehler(
                "deck_verlauf braucht deck: a bis p.",
                self.kopf("", None, "unvollstaendig"),
            );
        };
        let n = match ganz_feld(
            args,
            "abschnitte",
            ABSCHNITTE_VORGABE,
            ABSCHNITTE_MIN,
            ABSCHNITTE_MAX,
        ) {
            Ok(n) => n,
            Err(satz) => return self.eingabe_fehler(&satz),
        };
        let bild = match self.leitung.bild() {
            Ok(bild) => bild,
            Err(fehler) => {
                return werkzeug_fehler(&fehler.satz(), self.kopf("", None, fehler.status()));
            }
        };
        let stand = bild
            .status
            .pointer(&format!("/decks/{index}"))
            .cloned()
            .unwrap_or(Value::Null);
        if stand.get("hatTrack").and_then(Value::as_bool) != Some(true) {
            return werkzeug_fehler(
                &format!("Auf Deck {deck} liegt kein Track."),
                self.kopf("", None, "deck_leer"),
            );
        }
        let block = match hole_block(self.motor.as_ref(), &format!("/wellenform/{deck}")) {
            Ok(block) => block,
            Err(satz) => return self.engine_absage(&satz),
        };
        let welle = match uebersicht_lesen(&block) {
            Ok(welle) => welle,
            Err(satz) => return self.engine_absage(&satz),
        };
        let rate = f64::from(welle.rate.max(1));
        let je_bucket = f64::from(welle.frames_je_bucket) / rate;
        let gesamt = welle.buckets.len();
        let n = n.clamp(1, gesamt.max(1));
        let stuecke: Vec<Abschnitt> = (0..n)
            .filter(|_| gesamt > 0)
            .map(|i| {
                let (ab, bis) = (
                    i * gesamt / n,
                    ((i + 1) * gesamt / n).max(i * gesamt / n + 1),
                );
                let stueck = &welle.buckets[ab..bis.min(gesamt)];
                let zahl = stueck.len().max(1) as f64;
                let mittel = |k: usize| stueck.iter().map(|b| b[k]).sum::<f64>() / zahl;
                Abschnitt {
                    von_s: ab as f64 * je_bucket,
                    bis_s: bis.min(gesamt) as f64 * je_bucket,
                    pegel: mittel(0),
                    spitze: None,
                    tief: mittel(1),
                    mitte: mittel(2),
                    hoch: mittel(3),
                    einsaetze: 0,
                }
            })
            .collect();
        let mut mehr = Map::new();
        mehr.insert("deck".into(), json!(deck));
        mehr.insert("dauerS".into(), json!(runde(welle.frames as f64 / rate, 1)));
        let position = stand.get("positionS").and_then(Value::as_f64);
        mehr.insert("positionS".into(), gerundet(position, 1));
        if stand.get("laeuft").and_then(Value::as_bool) == Some(true) {
            mehr.insert("spielt".into(), json!(true));
        }
        if let Some(track) = bild.tracks.get(index).and_then(Option::as_ref) {
            if let Some(name) = track.get("name") {
                mehr.insert("name".into(), name.clone());
            }
            if let Some(bpm) = track.pointer("/analyse/bpm").and_then(Value::as_f64) {
                mehr.insert("bpm".into(), json!(runde(bpm, 2)));
            }
            if let Some(tonart) = track.pointer("/analyse/tonart").filter(|t| t.is_object()) {
                mehr.insert(
                    "tonart".into(),
                    json!({ "name": tonart.get("name"), "camelot": tonart.get("camelot") }),
                );
            }
            if let Some(analyse) = track.get("analyse").filter(|a| a.is_object()) {
                let mut raster = Map::new();
                for (ziel, quelle, stellen) in [
                    ("ankerS", "anchorS", 3),
                    ("intervallS", "intervalS", 4),
                    ("staerke", "staerke", 2),
                    ("residuenMs", "residuenMs", 1),
                ] {
                    if let Some(wert) = analyse.get(quelle).and_then(Value::as_f64) {
                        raster.insert(ziel.into(), json!(runde(wert, stellen)));
                    }
                }
                for (ziel, quelle) in [("schlaegeJeTakt", "beatsPerBar"), ("schlaege", "beats")] {
                    if let Some(wert) = analyse.get(quelle).and_then(Value::as_u64) {
                        raster.insert(ziel.into(), json!(wert));
                    }
                }
                for feld in ["nichtKonstant", "oktavVerdacht"] {
                    if analyse.get(feld).and_then(Value::as_bool) == Some(true) {
                        raster.insert(feld.into(), json!(true));
                    }
                }
                if !raster.is_empty() {
                    mehr.insert("raster".into(), Value::Object(raster));
                }
            }
        }
        if let Some(position) = position
            && let Some(i) = stuecke.iter().position(|a| position < a.bis_s)
        {
            // Wie an der Oberfläche: ab 1 gezählt.
            mehr.insert("positionImAbschnitt".into(), json!(i + 1));
        }
        mehr.insert(
            "verlauf".into(),
            verlauf_json(&stuecke, "pegelDb", welle.echte_baender),
        );
        self.werkzeug_ok("", None, "ok", Value::Object(mehr))
    }

    // ── einsaetze ─────────────────────────────────────────────────────────

    pub(crate) fn einsaetze(&self, args: &Value) -> Value {
        let (pfad, wahl) = match self.quelle(args) {
            Ok(quelle) => quelle,
            Err(fehler) => return fehler,
        };
        let mut zahlen = [None; 5];
        for (platz, feld) in ["empfindlichkeit", "abstandS", "tempo", "vonS", "bisS"]
            .into_iter()
            .enumerate()
        {
            match zahl_feld(args, feld) {
                Ok(wert) => zahlen[platz] = wert,
                Err(satz) => return self.eingabe_fehler(&satz),
            }
        }
        let [empfindlichkeit, abstand, tempo, von, bis] = zahlen;
        let max = match ganz_feld(args, "max", 64, 1, 256) {
            Ok(max) => max,
            Err(satz) => return self.eingabe_fehler(&satz),
        };
        if empfindlichkeit.is_some_and(|e| !(0.0..=1.0).contains(&e)) {
            return self.eingabe_fehler("empfindlichkeit liegt zwischen 0 und 1.");
        }
        if von.is_some_and(|v| v < 0.0) || von.zip(bis).is_some_and(|(v, b)| b <= v) {
            return self.eingabe_fehler("bisS muss grösser sein als vonS, und vonS nicht negativ.");
        }
        let mut grund = format!("/schnitt-slices?pfad={}", url_kodieren(&pfad));
        for (name, wert) in [("empfindlichkeit", empfindlichkeit), ("abstand_s", abstand)] {
            if let Some(wert) = wert {
                grund.push_str(&format!("&{name}={wert}"));
            }
        }
        // Der Bereich geht an die Engine: Sie legt ihr Fenster dorthin und nennt, was sie
        // gesehen hat (`vonS`, `bisS`, `dateiS`). Reicht der Wunsch weiter als ein
        // Fenster, folgt das nächste Stück bei ihrem `bisS`.
        let mut zeiten: Vec<f64> = Vec::new();
        let mut staerken: Vec<u64> = Vec::new();
        let mut ab = von;
        let mut stuecke = 0usize;
        let (mut gesehen_von, mut gesehen_bis, mut datei) = (None, None, None);
        let antwort = loop {
            let mut ziel = format!("{grund}{}", bereich_abfrage(ab, bis));
            // Das Muster zählt ab dem Bereichsanfang: Es gilt für das erste Stück.
            if let Some(tempo) = tempo.filter(|_| stuecke == 0) {
                ziel.push_str(&format!("&tempo={tempo}"));
            }
            let antwort = match hole_json(self.motor.as_ref(), &ziel) {
                Ok(antwort) => antwort,
                Err(satz) => return self.engine_absage(&satz),
            };
            stuecke += 1;
            let liste = |feld: &str| antwort.get(feld).and_then(Value::as_array);
            zeiten.extend(
                liste("einsaetze")
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_f64),
            );
            staerken.extend(
                liste("staerken")
                    .into_iter()
                    .flatten()
                    .filter_map(Value::as_u64),
            );
            let zahl = |feld: &str| antwort.get(feld).and_then(Value::as_f64);
            let bis_hier = zahl("bisS");
            gesehen_von = gesehen_von.or(zahl("vonS"));
            gesehen_bis = bis_hier.or(gesehen_bis);
            datei = zahl("dateiS").or(datei);
            // Weiter nur, wenn der Rufer ein Ende genannt hat, die Engine davor
            // aufgehört hat und sie vorangekommen ist.
            let ziel_ende = bis.map(|b| datei.map_or(b, |d: f64| b.min(d)));
            let fehlt = bis_hier
                .zip(ziel_ende)
                .is_some_and(|(hier, ende)| hier + 0.01 < ende);
            let voran = bis_hier.is_some_and(|hier| ab.is_none_or(|a| hier > a + 0.01));
            if !(fehlt && voran) || stuecke >= EINSATZ_STUECKE_MAX || zeiten.len() >= max {
                break antwort;
            }
            ab = bis_hier;
        };
        let im_bereich: Vec<(f64, u64)> = zeiten
            .iter()
            .enumerate()
            .filter(|(_, t)| von.is_none_or(|v| **t >= v) && bis.is_none_or(|b| **t < b))
            .map(|(i, t)| (*t, staerken.get(i).copied().unwrap_or(0)))
            .collect();
        let mut abstaende: Vec<f64> = im_bereich.windows(2).map(|p| p[1].0 - p[0].0).collect();
        abstaende.sort_by(f64::total_cmp);
        let mut mehr = Map::new();
        mehr.insert("pfad".into(), json!(pfad));
        mehr.insert("anzahl".into(), json!(im_bereich.len()));
        if im_bereich.len() > max {
            mehr.insert("gekuerzt".into(), json!(true));
        }
        mehr.insert(
            "einsaetzeS".into(),
            json!(
                im_bereich
                    .iter()
                    .take(max)
                    .map(|(t, _)| runde(*t, 3))
                    .collect::<Vec<_>>()
            ),
        );
        mehr.insert(
            "staerken".into(),
            json!(
                im_bereich
                    .iter()
                    .take(max)
                    .map(|(_, s)| *s)
                    .collect::<Vec<_>>()
            ),
        );
        if let Some(median) = abstaende
            .get(abstaende.len() / 2)
            .filter(|_| !abstaende.is_empty())
        {
            mehr.insert("abstandMedianS".into(), json!(runde(*median, 3)));
        }
        let fenster = antwort.get("fensterS").and_then(Value::as_f64);
        let gekuerzt = antwort.get("gekuerzt").and_then(Value::as_bool) == Some(true);
        match (gesehen_von, gesehen_bis) {
            // Die Engine hat einen Bereich gesehen und nennt ihn.
            (Some(gesehen_von), Some(gesehen_bis)) => {
                mehr.insert("vonS".into(), json!(runde(gesehen_von, 2)));
                mehr.insert("bisS".into(), json!(runde(gesehen_bis, 2)));
                mehr.insert("dateiS".into(), gerundet(datei, 2));
                if stuecke > 1 {
                    mehr.insert("stuecke".into(), json!(stuecke));
                }
                let gewollt = bis.is_none_or(|b| gesehen_bis + 0.01 < b);
                if gewollt && datei.is_some_and(|d| gesehen_bis + 0.01 < d) {
                    mehr.insert("weiterAbS".into(), json!(runde(gesehen_bis, 2)));
                }
            }
            _ if gekuerzt => {
                mehr.insert("nurErsteS".into(), gerundet(fenster, 1));
                if von.is_none() && bis.is_none() {
                    mehr.insert("weiterAbS".into(), gerundet(fenster, 1));
                }
            }
            _ => {
                mehr.insert("dauerS".into(), gerundet(fenster, 2));
            }
        }
        if stuecke == 1
            && let Some(muster) = antwort.get("muster").filter(|m| !m.is_null())
        {
            mehr.insert("muster".into(), muster.clone());
        } else if stuecke > 1 && tempo.is_some() {
            mehr.insert(
                "hinweis".into(),
                json!(
                    "Das Muster gilt für ein Stück von höchstens 90 s: mit engerem vonS/bisS \
                     noch einmal fragen."
                ),
            );
        }
        if let Some(wahl) = &wahl {
            wahl.einfuegen(&mut mehr);
        }
        self.werkzeug_ok("", None, "ok", Value::Object(mehr))
    }

    // ── noten_aus_audio ───────────────────────────────────────────────────

    pub(crate) fn noten_aus_audio(&self, args: &Value) -> Value {
        let (pfad, wahl) = match self.quelle(args) {
            Ok(quelle) => quelle,
            Err(fehler) => return fehler,
        };
        let (max, ziel) = match noten_wunsch(args, &pfad) {
            Ok(werte) => werte,
            Err(satz) => return self.eingabe_fehler(&satz),
        };
        let datei = pfad.clone();
        let antwort = self.klang_job("noten", &pfad, move |lauf| {
            hole_json(lauf.motor.as_ref(), &ziel)
                .map(|antwort| noten_antwort(&datei, &antwort, max))
        });
        mit_wahl(antwort, wahl.as_ref())
    }

    // ── spektrum ──────────────────────────────────────────────────────────

    pub(crate) fn spektrum(&self, args: &Value) -> Value {
        if args.get("projekt").is_some_and(|p| !p.is_null()) {
            return self.klangbild(args);
        }
        let (pfad, wahl) = match self.quelle(args) {
            Ok(quelle) => quelle,
            Err(fehler) => return fehler,
        };
        let (baender, abschnitte, von, bis) = match spektrum_wunsch(args) {
            Ok(werte) => werte,
            Err(satz) => return self.eingabe_fehler(&satz),
        };
        // Feiner fragen, als geantwortet wird: Der Adapter mittelt die Leistung
        // selbst, statt sich auf die Verdichtung eines kleinen Bildes zu verlassen.
        let ziel = format!(
            "/spektrogramm?pfad={}&von_s={von}&bis_s={bis}&spalten={}&zeilen={}",
            url_kodieren(&pfad),
            (abschnitte * 8).min(2048),
            (baender * 16).min(512),
        );
        let block = match hole_block(self.motor.as_ref(), &ziel) {
            Ok(block) => block,
            Err(satz) => return self.engine_absage(&satz),
        };
        let bild = match spektrogramm_lesen(&block) {
            Ok(bild) => bild,
            Err(satz) => return self.engine_absage(&satz),
        };
        let tafel = bild.verdichtet(abschnitte, baender);
        let rate = f64::from(bild.rate.max(1));
        let (ab_s, bis_s) = (
            bild.erster_frame as f64 / rate,
            bild.letzter_frame as f64 / rate,
        );
        let grenzen: Vec<f64> = (0..=baender)
            .map(|b| runde(bild.zeile_hz(b * bild.zeilen / baender.max(1)), 0))
            .collect();
        // Je Band das Mittel der Leistung über alle Abschnitte.
        let mittel: Vec<Option<f64>> = (0..baender)
            .map(|b| {
                let werte: Vec<f64> = tafel
                    .iter()
                    .filter_map(|reihe| reihe.get(b).copied().flatten())
                    .map(|db| 10f64.powf(db / 10.0))
                    .collect();
                if werte.is_empty() {
                    None
                } else {
                    db_aus_leistung(werte.iter().sum::<f64>() / tafel.len().max(1) as f64, -96.0)
                }
            })
            .collect();
        let mut mehr = Map::new();
        mehr.insert("pfad".into(), json!(pfad));
        mehr.insert("vonS".into(), json!(runde(ab_s, 2)));
        mehr.insert("bisS".into(), json!(runde(bis_s, 2)));
        if bis_s + 0.5 < bis {
            // Die Engine hat weniger gerechnet als verlangt: Dateiende oder Analysefenster.
            mehr.insert("gekuerzt".into(), json!(true));
        }
        mehr.insert(
            "abschnittS".into(),
            json!(runde((bis_s - ab_s) / tafel.len().max(1) as f64, 2)),
        );
        mehr.insert("bandGrenzenHz".into(), json!(grenzen));
        mehr.insert(
            "mittelDb".into(),
            json!(mittel.iter().map(|d| gerundet(*d, 0)).collect::<Vec<_>>()),
        );
        if let Some((b, _)) = mittel
            .iter()
            .enumerate()
            .filter_map(|(i, d)| d.map(|d| (i, d)))
            .max_by(|a, b| a.1.total_cmp(&b.1))
        {
            mehr.insert(
                "staerkstesBandHz".into(),
                json!([grenzen.get(b), grenzen.get(b + 1)]),
            );
        }
        // Zeilen = Abschnitte in der Zeit, Spalten = Bänder von tief nach hoch.
        mehr.insert(
            "db".into(),
            json!(
                tafel
                    .iter()
                    .map(|reihe| reihe.iter().map(|d| gerundet(*d, 0)).collect::<Vec<_>>())
                    .collect::<Vec<_>>()
            ),
        );
        if let Some(wahl) = &wahl {
            wahl.einfuegen(&mut mehr);
        }
        self.werkzeug_ok("", None, "ok", Value::Object(mehr))
    }

    // ── stelle_genau ──────────────────────────────────────────────────────

    pub(crate) fn stelle_genau(&self, args: &Value) -> Value {
        let (pfad, wahl) = match self.quelle(args) {
            Ok(quelle) => quelle,
            Err(fehler) => return fehler,
        };
        let (bei, fenster_ms) = match (zahl_feld(args, "beiS"), zahl_feld(args, "fensterMs")) {
            (Ok(Some(bei)), Ok(fenster)) if bei >= 0.0 => (bei, fenster.unwrap_or(20.0)),
            (Err(satz), _) | (_, Err(satz)) => return self.eingabe_fehler(&satz),
            _ => {
                return self.eingabe_fehler(
                    "stelle_genau braucht beiS: die Stelle in Sekunden, nicht negativ.",
                );
            }
        };
        if !(1.0..=500.0).contains(&fenster_ms) {
            return self.eingabe_fehler("fensterMs liegt zwischen 1 und 500.");
        }
        let kodiert = url_kodieren(&pfad);
        let kopf = match hole_json(
            self.motor.as_ref(),
            &format!("/wellenform-datei?pfad={kodiert}&kopf=true"),
        ) {
            Ok(kopf) => kopf,
            Err(satz) => return self.engine_absage(&satz),
        };
        let Some(rate) = kopf
            .get("abtastrate")
            .and_then(Value::as_f64)
            .filter(|r| *r > 0.0)
        else {
            return self.engine_absage("Die Engine nennt für diese Datei keine Abtastrate.");
        };
        let halb = fenster_ms / 2000.0;
        let von_frame = ((bei - halb).max(0.0) * rate).round() as u64;
        let anzahl = ((fenster_ms / 1000.0) * rate).round().max(2.0) as u64;
        let block = match hole_block(
            self.motor.as_ref(),
            &format!("/wellen-samples?pfad={kodiert}&von_frame={von_frame}&anzahl={anzahl}"),
        ) {
            Ok(block) => block,
            Err(satz) => return self.engine_absage(&satz),
        };
        let werte = match abtastwerte_lesen(&block) {
            Ok(werte) => werte,
            Err(satz) => return self.engine_absage(&satz),
        };
        let rate = f64::from(werte.rate.max(1));
        let zeit = |i: usize| (werte.erster_frame + i as u64) as f64 / rate;
        let n = werte.frames.len();
        let mut mehr = Map::new();
        mehr.insert("pfad".into(), json!(pfad));
        if let Some(wahl) = &wahl {
            wahl.einfuegen(&mut mehr);
        }
        mehr.insert("frames".into(), json!(n));
        if n == 0 {
            mehr.insert("hinterDemEnde".into(), json!(true));
            return self.werkzeug_ok("", None, "ok", Value::Object(mehr));
        }
        mehr.insert("vonS".into(), json!(runde(zeit(0), 5)));
        mehr.insert("bisS".into(), json!(runde(zeit(n), 5)));
        let seite = |k: usize| {
            let spitze = werte.frames.iter().map(|f| f[k].abs()).fold(0.0, f64::max);
            let quadrat = werte.frames.iter().map(|f| f[k] * f[k]).sum::<f64>() / n as f64;
            (spitze, quadrat)
        };
        let ((sl, ql), (sr, qr)) = (seite(0), seite(1));
        let db20 = |x: f64| gerundet((x > 1e-5).then(|| 20.0 * x.log10()), 1);
        mehr.insert("spitzeDbfs".into(), json!([db20(sl), db20(sr)]));
        mehr.insert("rmsDbfs".into(), json!([db20(ql.sqrt()), db20(qr.sqrt())]));
        if sl.max(sr) >= 0.999 {
            mehr.insert("vollaussteuerung".into(), json!(true));
        }
        let mono: Vec<f64> = werte.frames.iter().map(|f| (f[0] + f[1]) / 2.0).collect();
        let gleich = mono.iter().sum::<f64>() / n as f64;
        if gleich.abs() >= 0.01 {
            mehr.insert("gleichanteil".into(), json!(runde(gleich, 3)));
        }
        // Die Nulldurchgänge um die Stelle: wo ein Schnitt nicht knackt.
        let durchgaenge: Vec<f64> = (1..n)
            .filter(|i| (mono[i - 1] <= 0.0) != (mono[*i] <= 0.0))
            .map(zeit)
            .collect();
        if let Some(davor) = durchgaenge.iter().rev().find(|t| **t <= bei) {
            mehr.insert("nulldurchgangDavorS".into(), json!(runde(*davor, 5)));
        }
        if let Some(danach) = durchgaenge.iter().find(|t| **t > bei) {
            mehr.insert("nulldurchgangDanachS".into(), json!(runde(*danach, 5)));
        }
        mehr.insert("nulldurchgaenge".into(), json!(durchgaenge.len()));
        // Höchstens 32 Stützwerte der Welle (Mono), gleichmässig verteilt.
        let schritt = n.div_ceil(32).max(1);
        mehr.insert(
            "welle".into(),
            json!(
                mono.iter()
                    .step_by(schritt)
                    .map(|x| runde(*x, 3))
                    .collect::<Vec<_>>()
            ),
        );
        self.werkzeug_ok("", None, "ok", Value::Object(mehr))
    }

    // ── dateien_vergleichen ───────────────────────────────────────────────

    pub(crate) fn dateien_vergleichen(&self, args: &Value) -> Value {
        let mut seiten = Vec::new();
        // Je Seite, die eine Aufnahme beim Namen nennt, die Wahl - die Antwort
        // trägt sie unter dem Namen der Seite (`a`, `b`).
        let mut wahlen = Map::new();
        for name in ["a", "b"] {
            let Some(seite) = args.get(name).filter(|s| s.is_object()) else {
                return werkzeug_fehler(
                    "dateien_vergleichen braucht a und b: je eine Datei (pfad oder aufnahme), auf \
                     Wunsch mit vonS und bisS - auch zweimal dieselbe Datei an zwei Stellen.",
                    self.kopf("", None, "unvollstaendig"),
                );
            };
            let pfad = match self.quelle(seite) {
                Ok((pfad, wahl)) => {
                    if let Some(wahl) = wahl {
                        let mut felder = Map::new();
                        wahl.einfuegen(&mut felder);
                        wahlen.insert(name.to_string(), Value::Object(felder));
                    }
                    pfad
                }
                Err(fehler) => return fehler,
            };
            match (zahl_feld(seite, "vonS"), zahl_feld(seite, "bisS")) {
                (Ok(von), Ok(bis)) if von.zip(bis).is_none_or(|(v, b)| b > v) => {
                    seiten.push((pfad, von, bis));
                }
                (Err(satz), _) | (_, Err(satz)) => return self.eingabe_fehler(&satz),
                _ => return self.eingabe_fehler("bisS muss grösser sein als vonS."),
            }
        }
        // Nachbau gegen Referenz - Einsätze zeitlich und den Verlauf je Abschnitt nur auf
        // Wunsch.
        let einsaetze = match args.get("einsaetze") {
            None | Some(Value::Null) => false,
            Some(Value::Bool(b)) => *b,
            Some(_) => return self.eingabe_fehler("einsaetze ist true oder false."),
        };
        let toleranz_ms = match zahl_feld(args, "toleranzMs") {
            Ok(None) => 25.0,
            Ok(Some(ms)) if (1.0..=100.0).contains(&ms) => ms,
            Ok(Some(_)) => return self.eingabe_fehler("toleranzMs liegt zwischen 1 und 100."),
            Err(satz) => return self.eingabe_fehler(&satz),
        };
        let abschnitte = match args.get("abschnitte") {
            None | Some(Value::Null) => 0,
            Some(_) => match ganz_feld(args, "abschnitte", 0, 2, 24) {
                Ok(n) => n,
                Err(satz) => return self.eingabe_fehler(&satz),
            },
        };
        let ziel = format!("{} | {}", seiten[0].0, seiten[1].0);
        let mut antwort = self.klang_job("vergleich", &ziel, move |lauf| {
            let mut bilder = Vec::new();
            let mut verlaeufe = Vec::new();
            let mut zeiten = Vec::new();
            for (i, (pfad, von, bis)) in seiten.iter().enumerate() {
                if lauf.abgebrochen() {
                    return Err("abgebrochen".to_string());
                }
                let seite = klangbild_kurz(lauf.motor.as_ref(), pfad, *von, *bis, abschnitte)?;
                if einsaetze {
                    zeiten.push(einsatzzeiten(
                        lauf.motor.as_ref(),
                        pfad,
                        seite.ab,
                        seite.ende,
                    )?);
                }
                bilder.push(seite.bild);
                verlaeufe.push(seite.abschnitte);
                lauf.fortschritt((i + 1) as f64 / 2.0, None);
            }
            let mut antwort = vergleich_antwort(&bilder[0], &bilder[1]);
            nachbau_felder(&mut antwort, &bilder[0], &bilder[1]);
            if einsaetze {
                antwort["einsatzAbgleich"] =
                    einsatz_abgleich(&zeiten[0], &zeiten[1], toleranz_ms / 1000.0);
            }
            if abschnitte > 0 {
                antwort["verlauf"] = verlauf_vergleich(&verlaeufe[0], &verlaeufe[1]);
            }
            Ok(antwort)
        });
        for (seite, felder) in wahlen {
            crate::beat::ergaenze(&mut antwort, &seite, felder);
        }
        antwort
    }

    // ── quellen_trennen ───────────────────────────────────────────────────

    pub(crate) fn quellen_trennen(&self, args: &Value) -> Value {
        let aktion = text_von(args, "aktion").unwrap_or_else(|| "status".to_string());
        match aktion.as_str() {
            "status" if text_von(args, "anbieter").as_deref() == Some("umxhq") => {
                match hole_json(self.motor.as_ref(), "/stems-instrumente-status") {
                    Ok(stand) => self.werkzeug_ok("", None, "ok", stand),
                    Err(satz) => self.engine_absage(&satz),
                }
            }
            "status" => match hole_json(self.motor.as_ref(), "/stems-anbieter") {
                Ok(stand) => self.werkzeug_ok("", None, "ok", trenn_status(&stand)),
                Err(satz) => self.engine_absage(&satz),
            },
            "schalter" => {
                if !self.rechte.hat(Recht::System) {
                    return werkzeug_fehler(
                        "Die Quellentrennung ein- oder auszuschalten stellt die Engine um und \
                         braucht zusätzlich das Recht system. Der Mensch erteilt es beim Start des \
                         Adapters mit --rechte system - oder setzt den Haken selbst in der \
                         Stems-Klappe der Schnittseite.",
                        self.mit_kopf("", None, "recht_fehlt", json!({ "recht": "system" })),
                    );
                }
                let Some(an) = args.get("an").and_then(Value::as_bool) else {
                    return self.eingabe_fehler("schalter braucht an: true oder false.");
                };
                match self.motor.sende_post(&format!("/stems-aktiv?an={an}")) {
                    Ok(antwort) if antwort.status == 200 => self.werkzeug_ok(
                        "",
                        None,
                        "ok",
                        json!({ "aktiv": antwort.json().get("aktiv") }),
                    ),
                    Ok(antwort) => self.engine_absage(&absage(antwort.status, &antwort.text())),
                    Err(fehler) => self.motor_fehler("", &fehler),
                }
            }
            "trennen" => {
                let (von, bis) = match (zahl_feld(args, "vonS"), zahl_feld(args, "bisS")) {
                    (Ok(von), Ok(bis))
                        if von.is_none_or(|v| v >= 0.0)
                            && bis.is_none_or(|b| b > von.unwrap_or(0.0)) =>
                    {
                        (von, bis)
                    }
                    (Err(satz), _) | (_, Err(satz)) => return self.eingabe_fehler(&satz),
                    _ => {
                        return self.eingabe_fehler(
                            "vonS darf nicht negativ sein und bisS muss dahinter liegen.",
                        );
                    }
                };
                let (pfad, wahl) = match self.quelle(args) {
                    Ok(quelle) => quelle,
                    Err(fehler) => return fehler,
                };
                let route = if text_von(args, "anbieter").as_deref() == Some("umxhq") {
                    "/stems-instrumente"
                } else {
                    "/stems-trennen"
                };
                let mut ziel = format!("{route}?pfad={}", url_kodieren(&pfad));
                ziel.push_str(&bereich_abfrage(von, bis));
                if let Some(anbieter) = text_von(args, "anbieter") {
                    ziel.push_str(&format!("&anbieter={}", url_kodieren(&anbieter)));
                }
                // Ist die Trennung aus, antwortet die Engine sofort mit ihrem
                // Satz - der geht jetzt weiter, nicht erst in einem Job.
                match hole_json(self.motor.as_ref(), "/stems-anbieter") {
                    Ok(stand) if stand.get("aktiv").and_then(Value::as_bool) != Some(true) => {
                        return match self.motor.sende_post(&ziel) {
                            Ok(antwort) if antwort.status == 200 => mit_wahl(
                                self.werkzeug_ok(
                                    "",
                                    None,
                                    "ok",
                                    trenn_antwort(&pfad, &antwort.json()),
                                ),
                                wahl.as_ref(),
                            ),
                            Ok(antwort) => werkzeug_fehler(
                                &antwort.text(),
                                self.mit_kopf("", None, "stems_aus", json!({ "aktiv": false })),
                            ),
                            Err(fehler) => self.motor_fehler("", &fehler),
                        };
                    }
                    Ok(_) => {}
                    Err(satz) => return self.engine_absage(&satz),
                }
                let datei = pfad.clone();
                let antwort = self.klang_job("trennung", &pfad, move |lauf| {
                    let antwort = lauf.motor.sende_post(&ziel).map_err(|f| fehler_satz(&f))?;
                    if antwort.status == 200 {
                        Ok(trenn_antwort(&datei, &antwort.json()))
                    } else {
                        Err(absage(antwort.status, &antwort.text()))
                    }
                });
                mit_wahl(antwort, wahl.as_ref())
            }
            sonst => self.eingabe_fehler(&format!(
                "quellen_trennen kennt status, trennen und schalter, nicht {sonst:?}."
            )),
        }
    }
}

// ── Die Wünsche lesen ─────────────────────────────────────────────────────

struct Dateiwunsch {
    abschnitte: usize,
    von: Option<f64>,
    bis: Option<f64>,
    teile: Vec<&'static str>,
}

fn datei_wunsch(args: &Value) -> Result<Dateiwunsch, String> {
    let abschnitte = ganz_feld(
        args,
        "abschnitte",
        ABSCHNITTE_VORGABE,
        ABSCHNITTE_MIN,
        ABSCHNITTE_MAX,
    )?;
    let von = zahl_feld(args, "vonS")?;
    let bis = zahl_feld(args, "bisS")?;
    if let (Some(von), Some(bis)) = (von, bis)
        && bis <= von
    {
        return Err("bisS muss grösser sein als vonS.".to_string());
    }
    const TEILE: [&str; 3] = ["lautheit", "tempo", "verlauf"];
    let mut teile = Vec::new();
    match args.get("teile") {
        None | Some(Value::Null) => teile.extend(TEILE),
        Some(Value::Array(liste)) => {
            for teil in liste {
                match TEILE.into_iter().find(|t| teil.as_str() == Some(*t)) {
                    Some(t) => teile.push(t),
                    None => {
                        return Err(format!(
                            "teile kennt lautheit, tempo und verlauf, nicht {teil}."
                        ));
                    }
                }
            }
        }
        Some(_) => return Err("teile ist eine Liste.".to_string()),
    }
    Ok(Dateiwunsch {
        abschnitte,
        von,
        bis,
        teile,
    })
}

/// Die Abfrage an `/noten-vorschlag` und wie viele Noten herauskommen. Ohne
/// `auftrag`: Der eigene Besitzschein wird von `klang_job` ergaenzt;
/// die globale Generation der Oberflaechenklappe bleibt unangetastet.
fn noten_wunsch(args: &Value, pfad: &str) -> Result<(usize, String), String> {
    let max = ganz_feld(args, "max", 64, 1, 200)?;
    let mut ziel = format!("/noten-vorschlag?pfad={}", url_kodieren(pfad));
    for (feld, abfrage) in [
        ("vonS", "von_s"),
        ("bisS", "bis_s"),
        ("tempo", "tempo"),
        ("schwelle", "schwelle"),
        ("minHz", "min_hz"),
        ("maxHz", "max_hz"),
    ] {
        if let Some(wert) = zahl_feld(args, feld)? {
            ziel.push_str(&format!("&{abfrage}={wert}"));
        }
    }
    if zahl_feld(args, "tempo")?.is_some_and(|t| !(20.0..=300.0).contains(&t)) {
        return Err("tempo liegt zwischen 20 und 300 BPM.".to_string());
    }
    Ok((max, ziel))
}

/// Bänder, Abschnitte und der Bereich für `spektrum`.
fn spektrum_wunsch(args: &Value) -> Result<(usize, usize, f64, f64), String> {
    let baender = ganz_feld(args, "baender", 8, 3, 16)?;
    let abschnitte = ganz_feld(args, "abschnitte", 12, 1, 48)?;
    let von = zahl_feld(args, "vonS")?.unwrap_or(0.0);
    let bis = zahl_feld(args, "bisS")?.unwrap_or(von + 30.0);
    if von < 0.0 || bis <= von {
        return Err("bisS muss grösser sein als vonS, und vonS nicht negativ.".to_string());
    }
    Ok((baender, abschnitte, von, bis))
}

// ── Die Arbeit hinter den Jobs ────────────────────────────────────────────

fn lautheit_kurz(antwort: &Value) -> Value {
    let mut l = Map::new();
    for (ziel, quelle) in [
        ("integriertLufs", "integriertLufs"),
        ("kurzzeitMaxLufs", "kurzzeitLufs"),
        ("momentanMaxLufs", "momentanLufs"),
        ("truePeakDbtp", "truePeakDbtp"),
        ("samplePeakDbfs", "samplePeakDbfs"),
    ] {
        l.insert(
            ziel.into(),
            gerundet(antwort.get(quelle).and_then(Value::as_f64), 1),
        );
    }
    l.insert(
        "vonS".into(),
        gerundet(antwort.get("vonS").and_then(Value::as_f64), 2),
    );
    l.insert(
        "bisS".into(),
        gerundet(antwort.get("bisS").and_then(Value::as_f64), 2),
    );
    // Mit einem Bereich nennt die Engine die Länge der Datei. Ohne Bereich sind es die
    // ersten 90 s, und `nurErsteS` sagt es.
    if let Some(datei) = antwort.get("dateiS").filter(|d| !d.is_null()) {
        l.insert("dateiS".into(), gerundet(datei.as_f64(), 2));
    } else if antwort.get("gekuerzt").and_then(Value::as_bool) == Some(true) {
        l.insert(
            "nurErsteS".into(),
            gerundet(antwort.get("fensterS").and_then(Value::as_f64), 1),
        );
    }
    // Kanalidentität desselben Bereichs — Dual-Mono, praktisch mono, einseitig,
    // gegenphasig oder Stereo, mit der Seite.
    if let Some(stereo) = antwort.get("stereo").filter(|s| s.is_object()) {
        let mut s = Map::new();
        if let Some(bild) = stereo.get("kanalbild").and_then(Value::as_str) {
            s.insert("kanalbild".into(), json!(bild));
        }
        s.insert(
            "seiteDb".into(),
            gerundet(stereo.get("seiteDb").and_then(Value::as_f64), 1),
        );
        s.insert(
            "korrelation".into(),
            gerundet(stereo.get("korrelation").and_then(Value::as_f64), 2),
        );
        l.insert("stereo".into(), Value::Object(s));
    }
    Value::Object(l)
}

/// Rein lesende Tempo-/Tonartanalyse: weder Bibliothekseintrag noch Schreibbefehl.
fn tempo_und_tonart(motor: &dyn Motor, pfad: &str, von: Option<f64>, bis: Option<f64>) -> Value {
    let bereich = bereich_abfrage(von, bis)
        .replace("von_s=", "vonS=")
        .replace("bis_s=", "bisS=");
    let antwort = hole_json(
        motor,
        &format!("/datei-analyse?pfad={}{}", url_kodieren(pfad), bereich),
    );
    match antwort {
        Err(fehler) => json!({ "fehler": fehler }),
        Ok(ereignis) => {
            let mut t = Map::new();
            if let Some(bpm) = ereignis.get("bpm").and_then(Value::as_f64) {
                t.insert("bpm".into(), json!(runde(bpm, 2)));
            }
            if let Some(camelot) = ereignis.get("camelot").and_then(Value::as_str) {
                t.insert("camelot".into(), json!(camelot));
            }
            if let Some(fehler) = ereignis.get("fehler").and_then(Value::as_str) {
                t.insert("fehler".into(), json!(fehler));
            }
            for name in [
                "beatgrid",
                "tonart",
                "staerke",
                "oktavVerdacht",
                "oktavKandidaten",
                "nichtKonstant",
                "vonS",
                "bisS",
                "fensterS",
                "fensterMaxS",
                "weiterAbS",
                "gekuerzt",
                "hinweis",
            ] {
                if let Some(wert) = ereignis.get(name) {
                    t.insert(name.into(), wert.clone());
                }
            }
            if t.is_empty() {
                t.insert(
                    "hinweis".into(),
                    json!("Die Analyse fand weder ein sicheres Tempo noch eine sichere Tonart."),
                );
            }
            Value::Object(t)
        }
    }
}

fn untersuche_datei(
    motor: &dyn Motor,
    _leitung: &dyn Leitung,
    lauf: &Lauf,
    pfad: &str,
    wunsch: &Dateiwunsch,
) -> Result<Value, String> {
    let (n, von, bis, teile) = (
        wunsch.abschnitte,
        wunsch.von,
        wunsch.bis,
        wunsch.teile.as_slice(),
    );
    let kodiert = url_kodieren(pfad);
    let mut ergebnis = Map::new();
    ergebnis.insert("pfad".into(), json!(pfad));
    // Der Kopf: ohne ihn gibt es keine Dauer, und ohne Dauer keinen Verlauf.
    let kopf = hole_json(
        motor,
        &format!("/wellenform-datei?pfad={kodiert}&kopf=true"),
    )?;
    let rate = kopf
        .get("abtastrate")
        .and_then(Value::as_f64)
        .filter(|r| *r > 0.0);
    let dauer = kopf
        .get("frames")
        .and_then(Value::as_f64)
        .zip(rate)
        .map(|(frames, rate)| frames / rate);
    ergebnis.insert("dauerS".into(), gerundet(dauer, 2));
    ergebnis.insert(
        "abtastrate".into(),
        kopf.get("abtastrate").cloned().unwrap_or(Value::Null),
    );
    ergebnis.insert(
        "kanaele".into(),
        kopf.get("kanaele").cloned().unwrap_or(Value::Null),
    );
    lauf.fortschritt(0.05, None);

    let mut fenster = FENSTER_S;
    if teile.contains(&"lautheit") {
        if lauf.abgebrochen() {
            return Err("abgebrochen".to_string());
        }
        match hole_json(
            motor,
            &format!(
                "/schnitt-lautheit?pfad={kodiert}{}",
                bereich_abfrage(von, bis)
            ),
        ) {
            Ok(antwort) => {
                if let Some(f) = antwort.get("fensterS").and_then(Value::as_f64) {
                    fenster = f;
                }
                ergebnis.insert("lautheit".into(), lautheit_kurz(&antwort));
            }
            Err(satz) => {
                ergebnis.insert("lautheit".into(), json!({ "fehler": satz }));
            }
        }
        lauf.fortschritt(0.2, None);
    }
    if teile.contains(&"tempo") {
        if lauf.abgebrochen() {
            return Err("abgebrochen".to_string());
        }
        ergebnis.insert("tempo".into(), tempo_und_tonart(motor, pfad, von, bis));
        lauf.fortschritt(0.4, None);
    }
    if teile.contains(&"verlauf") {
        let ab = von.unwrap_or(0.0);
        let ende = bis.or(dauer).unwrap_or(fenster);
        if ende <= ab {
            ergebnis.insert(
                "verlauf".into(),
                json!({ "fehler": "Der Bereich liegt hinter dem Ende der Datei." }),
            );
        } else {
            let block = hole_block(
                motor,
                &format!(
                    "/wellen-ausschnitt?pfad={kodiert}&von_s={ab}&bis_s={ende}&spalten=2048&farbe=1&onsets=1"
                ),
            )?;
            let pyramide = pyramide_lesen(&block)?;
            let stuecke = abschnitte_aus_pyramide(&pyramide, n);
            let mut verlauf = verlauf_json(&stuecke, "rmsDb", pyramide.mit_farbe);
            // Lautheit je Abschnitt - über die ganze Datei: Die Engine legt ihr Fenster
            // dorthin, wo der Abschnitt liegt. Ein Abschnitt, der länger ist als ein Fenster,
            // wird nicht gemessen, statt nur zum Teil.
            let passt = |a: &Abschnitt| {
                let laenge = a.bis_s - a.von_s;
                (0.5..=FENSTER_S + 0.01).contains(&laenge)
            };
            let messbar = stuecke.iter().filter(|a| passt(a)).count();
            // Je Abschnitt ein Platz, damit die Reihe zu den Abschnitten passt:
            // `null` heisst nicht gemessen oder nicht messbar.
            let mut lufs = Vec::with_capacity(stuecke.len());
            let mut gemessen = 0usize;
            for a in &stuecke {
                if !passt(a) {
                    lufs.push(Value::Null);
                    continue;
                }
                if lauf.abgebrochen() {
                    return Err("abgebrochen".to_string());
                }
                let wert = hole_json(
                    motor,
                    &format!(
                        "/schnitt-lautheit?pfad={kodiert}{}",
                        bereich_abfrage(Some(a.von_s), Some(a.bis_s))
                    ),
                )
                .ok()
                .and_then(|antwort| antwort.get("integriertLufs").and_then(Value::as_f64));
                lufs.push(gerundet(wert, 1));
                gemessen += 1;
                lauf.fortschritt(
                    0.4 + 0.6 * gemessen as f64 / messbar as f64,
                    Some(json!({ "abschnitt": gemessen, "von": messbar })),
                );
            }
            if let Some(objekt) = verlauf.as_object_mut() {
                if messbar > 0 {
                    objekt.insert("lufs".into(), json!(lufs));
                }
                if stuecke.iter().any(|a| a.bis_s - a.von_s > FENSTER_S + 0.01) {
                    // Mehr Abschnitte (oder ein engerer Bereich) machen sie messbar.
                    objekt.insert("lufsAbschnittHoechstensS".into(), json!(FENSTER_S));
                }
            }
            ergebnis.insert("verlauf".into(), verlauf);
        }
    }
    Ok(Value::Object(ergebnis))
}

/// Die Antwort von `/noten-vorschlag`, verdichtet: die Noten mit Namen, die
/// Linie als Zeile und der Tonvorrat.
fn noten_antwort(pfad: &str, antwort: &Value, max: usize) -> Value {
    let alle = antwort
        .get("noten")
        .and_then(Value::as_array)
        .cloned()
        .unwrap_or_default();
    let mut vorrat: Vec<(String, usize)> = Vec::new();
    let mut linie = Vec::new();
    let mut unsicher = 0usize;
    let noten: Vec<Value> = alle
        .iter()
        .take(max)
        .map(|n| {
            let midi = n.get("midi").and_then(Value::as_i64).unwrap_or(0);
            let name = notenname(midi);
            let klasse = name
                .trim_end_matches(|c: char| c.is_ascii_digit() || c == '-')
                .to_string();
            match vorrat.iter_mut().find(|(k, _)| *k == klasse) {
                Some(eintrag) => eintrag.1 += 1,
                None => vorrat.push((klasse, 1)),
            }
            linie.push(name.clone());
            let wackelt = n
                .get("unsicherheit")
                .and_then(Value::as_f64)
                .is_some_and(|u| u > 0.3);
            if wackelt {
                unsicher += 1;
            }
            let mut note = Map::new();
            note.insert(
                "startS".into(),
                gerundet(n.get("startS").and_then(Value::as_f64), 3),
            );
            note.insert(
                "dauerS".into(),
                gerundet(n.get("dauerS").and_then(Value::as_f64), 3),
            );
            // Mit einem Bereich zählt `startS` ab dem Bereichsanfang; die Stelle in der Datei
            // nennt die Engine daneben.
            if let Some(stelle) = n.get("startDateiS").and_then(Value::as_f64) {
                note.insert("startDateiS".into(), json!(runde(stelle, 3)));
            }
            note.insert("midi".into(), json!(midi));
            note.insert("name".into(), json!(name));
            note.insert(
                "velocity".into(),
                n.get("velocity").cloned().unwrap_or(Value::Null),
            );
            note.insert(
                "unsicherheit".into(),
                gerundet(n.get("unsicherheit").and_then(Value::as_f64), 2),
            );
            note.insert(
                "cent".into(),
                gerundet(n.get("cent").and_then(Value::as_f64), 0),
            );
            for feld in ["startTicks", "dauerTicks"] {
                if let Some(ticks) = n.get(feld).filter(|t| !t.is_null()) {
                    note.insert(feld.into(), ticks.clone());
                }
            }
            if n.get("anschlagBelegt").and_then(Value::as_bool) == Some(false) {
                note.insert("anschlagUnbelegt".into(), json!(true));
            }
            Value::Object(note)
        })
        .collect();
    vorrat.sort_by_key(|eintrag| std::cmp::Reverse(eintrag.1));
    let mut mehr = Map::new();
    mehr.insert("pfad".into(), json!(pfad));
    mehr.insert("monophon".into(), json!(true));
    mehr.insert(
        "vonS".into(),
        gerundet(antwort.get("vonS").and_then(Value::as_f64), 2),
    );
    mehr.insert(
        "bisS".into(),
        gerundet(antwort.get("bisS").and_then(Value::as_f64), 2),
    );
    if let Some(datei) = antwort.get("dateiS").and_then(Value::as_f64) {
        mehr.insert("dateiS".into(), json!(runde(datei, 2)));
    }
    mehr.insert("anzahl".into(), json!(alle.len()));
    if alle.len() > max {
        mehr.insert("gekuerzt".into(), json!(true));
    }
    if antwort.get("gekuerzt").and_then(Value::as_bool) == Some(true) {
        mehr.insert("bereichBegrenzt".into(), json!(true));
    }
    if let Some(tempo) = antwort.get("tempo").filter(|t| !t.is_null()) {
        mehr.insert("tempo".into(), tempo.clone());
        mehr.insert(
            "ppq".into(),
            antwort.get("ppq").cloned().unwrap_or(Value::Null),
        );
    }
    mehr.insert("linie".into(), json!(linie.join(" ")));
    mehr.insert(
        "tonvorrat".into(),
        json!(
            vorrat
                .iter()
                .map(|(k, z)| format!("{k}:{z}"))
                .collect::<Vec<_>>()
                .join(" ")
        ),
    );
    if unsicher > 0 {
        mehr.insert("unsichereNoten".into(), json!(unsicher));
    }
    mehr.insert("noten".into(), json!(noten));
    for feld in ["grooveS", "grooveDateiS", "groove"] {
        if let Some(wert) = antwort.get(feld).filter(|v| v.is_array()) {
            mehr.insert(feld.into(), wert.clone());
        }
    }
    Value::Object(mehr)
}

/// Eine Seite des Vergleichs: das Klangbild, auf Wunsch der Verlauf in
/// Abschnitten, und der Bereich, den die Engine wirklich gemessen hat.
struct Vergleichsseite {
    bild: Value,
    abschnitte: Vec<Abschnitt>,
    ab: f64,
    ende: f64,
}

/// Lautheit, Pegel, Bänder und Einsatzdichte eines Bereichs — eine Seite des
/// Vergleichs. `abschnitte` über 0 teilt denselben Block zusätzlich auf.
fn klangbild_kurz(
    motor: &dyn Motor,
    pfad: &str,
    von: Option<f64>,
    bis: Option<f64>,
    abschnitte: usize,
) -> Result<Vergleichsseite, String> {
    let kodiert = url_kodieren(pfad);
    let lautheit = hole_json(
        motor,
        &format!(
            "/schnitt-lautheit?pfad={kodiert}{}",
            bereich_abfrage(von, bis)
        ),
    )?;
    let ab = lautheit
        .get("vonS")
        .and_then(Value::as_f64)
        .or(von)
        .unwrap_or(0.0);
    let ende = lautheit
        .get("bisS")
        .and_then(Value::as_f64)
        .or(bis)
        .unwrap_or(ab + FENSTER_S);
    let mut bild = Map::new();
    bild.insert("pfad".into(), json!(pfad));
    if let Some(objekt) = lautheit_kurz(&lautheit).as_object() {
        for (name, wert) in objekt {
            bild.insert(name.clone(), wert.clone());
        }
    }
    let mut teile = Vec::new();
    if ende > ab {
        let block = hole_block(
            motor,
            &format!(
                "/wellen-ausschnitt?pfad={kodiert}&von_s={ab}&bis_s={ende}&spalten=1024&farbe=1&onsets=1"
            ),
        )?;
        let pyramide = pyramide_lesen(&block)?;
        if abschnitte > 0 {
            teile = abschnitte_aus_pyramide(&pyramide, abschnitte);
        }
        if let Some(a) = abschnitte_aus_pyramide(&pyramide, 1).first() {
            bild.insert("rmsDb".into(), db_wert(a.pegel));
            bild.insert("tiefDb".into(), db_wert(a.tief));
            bild.insert("mitteDb".into(), db_wert(a.mitte));
            bild.insert("hochDb".into(), db_wert(a.hoch));
            bild.insert(
                "einsaetzeProS".into(),
                json!(runde(
                    f64::from(a.einsaetze) / (a.bis_s - a.von_s).max(0.001),
                    2
                )),
            );
        }
    }
    Ok(Vergleichsseite {
        bild: Value::Object(bild),
        abschnitte: teile,
        ab,
        ende,
    })
}

/// Die Einsätze eines gemessenen Bereichs, in Sekunden AB seinem Anfang - damit
/// zwei Dateien mit verschiedenen Bereichen auf derselben Zeitbasis stehen.
fn einsatzzeiten(motor: &dyn Motor, pfad: &str, ab: f64, ende: f64) -> Result<Vec<f64>, String> {
    let antwort = hole_json(
        motor,
        &format!(
            "/schnitt-slices?pfad={}{}",
            url_kodieren(pfad),
            bereich_abfrage(Some(ab), Some(ende))
        ),
    )?;
    let mut zeiten: Vec<f64> = antwort
        .get("einsaetze")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter_map(Value::as_f64)
        .filter(|t| t.is_finite() && *t >= ab - 1e-9 && *t < ende)
        .map(|t| t - ab)
        .collect();
    zeiten.sort_by(f64::total_cmp);
    Ok(zeiten)
}

/// Gleicht zwei Einsatzlisten ab (gleiche Zeitbasis, sortiert): Ein Einsatz von b
/// gehört zu einem von a, wenn er höchstens `toleranz_s` daneben liegt; jeder
/// zählt höchstens einmal. `anteilGefunden` ist der Teil der Einsätze von a (der
/// Referenz), die b wieder trifft; `anteilPassend` der Teil von b, der zu a gehört.
fn einsatz_abgleich(a: &[f64], b: &[f64], toleranz_s: f64) -> Value {
    let (mut i, mut j) = (0, 0);
    let mut versatz: Vec<f64> = Vec::new();
    while i < a.len() && j < b.len() {
        let d = b[j] - a[i];
        if d.abs() <= toleranz_s {
            versatz.push(d);
            i += 1;
            j += 1;
        } else if d < 0.0 {
            j += 1;
        } else {
            i += 1;
        }
    }
    let getroffen = versatz.len();
    let anteil = |n: usize| {
        if n == 0 {
            Value::Null
        } else {
            json!(runde(getroffen as f64 / n as f64, 3))
        }
    };
    let mut sortiert = versatz.clone();
    sortiert.sort_by(f64::total_cmp);
    let median = sortiert.get(sortiert.len() / 2).copied();
    let groesster = versatz.iter().map(|d| d.abs()).reduce(f64::max);
    json!({
        "toleranzMs": runde(toleranz_s * 1000.0, 1),
        "a": a.len(),
        "b": b.len(),
        "getroffen": getroffen,
        "fehlend": a.len() - getroffen,
        "zusaetzlich": b.len() - getroffen,
        "anteilGefunden": anteil(a.len()),
        "anteilPassend": anteil(b.len()),
        "versatzMedianMs": median.map(|d| runde(d * 1000.0, 2)),
        "versatzGroessterMs": groesster.map(|d| runde(d * 1000.0, 2)),
    })
}

/// Je Abschnitt `b` minus `a` (rmsDb und die drei Bänder) und die grösste
/// Abweichung mit ihrer Stelle - wo der Nachbau von der Referenz abweicht.
fn verlauf_vergleich(a: &[Abschnitt], b: &[Abschnitt]) -> Value {
    let db = |x: f64| db_aus_leistung(x, -48.0);
    let mut reihen = Vec::new();
    let mut groesste: Option<(usize, &str, f64)> = None;
    for (i, (x, y)) in a.iter().zip(b).enumerate() {
        let mut zeile = Map::new();
        zeile.insert("abschnitt".into(), json!(i + 1));
        zeile.insert("vonS".into(), json!(runde(x.von_s, 2)));
        for (feld, wa, wb) in [
            ("rmsDb", x.pegel, y.pegel),
            ("tiefDb", x.tief, y.tief),
            ("mitteDb", x.mitte, y.mitte),
            ("hochDb", x.hoch, y.hoch),
        ] {
            let unterschied = db(wa).zip(db(wb)).map(|(p, q)| runde(q - p, 1));
            if let Some(d) = unterschied
                && groesste.is_none_or(|(_, _, alt)| d.abs() > alt.abs())
            {
                groesste = Some((i + 1, feld, d));
            }
            zeile.insert(feld.into(), json!(unterschied));
        }
        reihen.push(Value::Object(zeile));
    }
    let mut v = json!({ "abschnitte": reihen.len(), "bMinusA": reihen });
    if let Some((abschnitt, feld, d)) = groesste {
        v["groessteAbweichung"] = json!({ "abschnitt": abschnitt, "feld": feld, "db": d });
    }
    v
}

/// Der ausdrücklich genannte Pegelabgleich (so viel dB bräuchte b, um so laut
/// wie a zu sein) und die Bänder danach: Klangfarbe statt Lautstärke.
fn nachbau_felder(antwort: &mut Value, a: &Value, b: &Value) {
    let zahl = |seite: &Value, feld: &str| seite.get(feld).and_then(Value::as_f64);
    if let (Some(x), Some(y)) = (zahl(a, "integriertLufs"), zahl(b, "integriertLufs")) {
        antwort["pegelAbgleichDb"] = json!(runde(x - y, 1));
    }
    if let (Some(ra), Some(rb)) = (zahl(a, "rmsDb"), zahl(b, "rmsDb")) {
        let mut farbe = Map::new();
        for feld in ["tiefDb", "mitteDb", "hochDb"] {
            if let (Some(x), Some(y)) = (zahl(a, feld), zahl(b, feld)) {
                farbe.insert(feld.into(), json!(runde((y - rb) - (x - ra), 1)));
            }
        }
        if !farbe.is_empty() {
            antwort["klangfarbeDb"] = Value::Object(farbe);
        }
    }
}

/// `b` minus `a`, Feld für Feld — und wer lauter ist, wenn es eindeutig ist.
fn vergleich_antwort(a: &Value, b: &Value) -> Value {
    let mut unterschied = Map::new();
    for feld in [
        "integriertLufs",
        "truePeakDbtp",
        "rmsDb",
        "tiefDb",
        "mitteDb",
        "hochDb",
        "einsaetzeProS",
    ] {
        if let (Some(x), Some(y)) = (
            a.get(feld).and_then(Value::as_f64),
            b.get(feld).and_then(Value::as_f64),
        ) {
            unterschied.insert(feld.into(), json!(runde(y - x, 1)));
        }
    }
    let mut antwort = json!({ "a": a, "b": b, "bMinusA": unterschied });
    if let Some(d) = antwort
        .pointer("/bMinusA/integriertLufs")
        .and_then(Value::as_f64)
    {
        let lauter = if d >= 1.0 {
            "b"
        } else if d <= -1.0 {
            "a"
        } else {
            "gleich"
        };
        antwort["lauter"] = json!(lauter);
    }
    antwort
}

fn trenn_status(stand: &Value) -> Value {
    let anbieter: Vec<Value> = stand
        .get("anbieter")
        .and_then(Value::as_array)
        .map(|liste| {
            liste
                .iter()
                .map(|a| {
                    let mut eintrag = json!({
                        "kennung": a.get("kennung"),
                        "name": a.get("name"),
                        "verfuegbar": a.get("verfuegbar"),
                    });
                    if let Some(grund) = a
                        .get("grund")
                        .and_then(Value::as_str)
                        .filter(|g| !g.is_empty())
                    {
                        eintrag["grund"] = json!(grund);
                    }
                    eintrag
                })
                .collect()
        })
        .unwrap_or_default();
    json!({
        "aktiv": stand.get("aktiv").and_then(Value::as_bool).unwrap_or(false),
        "anbieter": anbieter,
        "modelldateien": stand.get("modelldateien").and_then(Value::as_array).map_or(0, Vec::len),
    })
}

fn trenn_antwort(pfad: &str, antwort: &Value) -> Value {
    if antwort.get("anbieter").and_then(Value::as_str) == Some("umxhq") {
        let mut result = antwort.clone();
        result["quelle"] = json!(pfad);
        return result;
    }
    let mut t = Map::new();
    t.insert("quelle".into(), json!(pfad));
    for feld in ["harmonisch", "perkussiv", "anbieter"] {
        t.insert(
            feld.into(),
            antwort.get(feld).cloned().unwrap_or(Value::Null),
        );
    }
    for feld in ["originalDb", "harmonischDb", "perkussivDb", "differenzDb"] {
        t.insert(
            feld.into(),
            gerundet(antwort.get(feld).and_then(Value::as_f64), 1),
        );
    }
    if let Some(material) = antwort.get("material").filter(|m| m.is_object()) {
        t.insert("material".into(), material.clone());
        for feld in [
            "vonS",
            "bisS",
            "dateiS",
            "bereichMaxS",
            "weiterAbS",
            "vollstaendig",
        ] {
            if let Some(wert) = material.get(feld) {
                t.insert(feld.into(), wert.clone());
            }
        }
        for feld in ["frames", "abtastrate", "fensterS"] {
            if let Some(wert) = antwort.get(feld) {
                t.insert(feld.into(), wert.clone());
            }
        }
    } else if antwort.get("gekuerzt").and_then(Value::as_bool) == Some(true) {
        t.insert(
            "nurErsteS".into(),
            gerundet(antwort.get("fensterS").and_then(Value::as_f64), 1),
        );
    }
    Value::Object(t)
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Rechte;
    use crate::aufnahme_wahl::tests::{REIHENFOLGEN, rumpf as gleichnamige};
    use crate::http::{Antwort, MotorErgebnis, MotorFehler};
    use crate::klangdaten::proben;
    use crate::testhilfe::{Puppenleitung, alle_rechte, bild_mit, lade_deck, rechte_ohne, rufe};
    use std::sync::Mutex;

    /// Ein Draht, der auch Bytes und `POST` kann: antwortet nach Pfadteil und
    /// schreibt jeden Ruf mit.
    #[derive(Default)]
    struct Klangmotor {
        antworten: Mutex<Vec<(String, u16, Vec<u8>)>>,
        rufe: Mutex<Vec<(String, String)>>,
    }

    impl Klangmotor {
        fn antwortet(&self, teil: &str, status: u16, rumpf: &[u8]) {
            self.antworten
                .lock()
                .unwrap()
                .push((teil.to_string(), status, rumpf.to_vec()));
        }

        fn passend(&self, methode: &str, pfad: &str) -> (u16, Vec<u8>) {
            self.rufe
                .lock()
                .unwrap()
                .push((methode.to_string(), pfad.to_string()));
            self.antworten
                .lock()
                .unwrap()
                .iter()
                .rev()
                .find(|(teil, _, _)| pfad.contains(teil.as_str()))
                .map_or((404, b"Datei nicht lesbar".to_vec()), |(_, s, b)| {
                    (*s, b.clone())
                })
        }

        fn gerufen(&self, teil: &str) -> Vec<(String, String)> {
            self.rufe
                .lock()
                .unwrap()
                .iter()
                .filter(|(_, pfad)| pfad.contains(teil))
                .cloned()
                .collect()
        }
    }

    impl Motor for Klangmotor {
        fn hole(&self, pfad: &str) -> MotorErgebnis {
            let (status, bytes) = self.passend("GET", pfad);
            Ok(Antwort {
                status,
                rumpf: String::from_utf8_lossy(&bytes).into_owned(),
                ..Default::default()
            })
        }

        fn setze(&self, _pfad: &str, _rumpf: &str) -> MotorErgebnis {
            Err(MotorFehler::Weg(
                "Diese Probe schreibt kein Projekt.".into(),
            ))
        }

        fn hole_bytes(&self, pfad: &str) -> Result<Rohantwort, MotorFehler> {
            let (status, bytes) = self.passend("GET", pfad);
            Ok(Rohantwort { status, bytes })
        }

        fn sende_post(&self, pfad: &str) -> Result<Rohantwort, MotorFehler> {
            let (status, bytes) = self.passend("POST", pfad);
            Ok(Rohantwort { status, bytes })
        }
    }

    fn aufbau(rechte: Rechte) -> (Dienst, Arc<Klangmotor>, Arc<Puppenleitung>) {
        let motor = Arc::new(Klangmotor::default());
        motor.antwortet(
            "/analyse-auftrag?",
            200,
            br#"{"analyseSchluessel":"0123456789abcdef0123456789abcdef"}"#,
        );
        motor.antwortet(
            "/analyse-abbruch?",
            200,
            br#"{"angenommen":true,"workerBeendet":false}"#,
        );
        motor.antwortet("/analyse-auftrag-beenden?", 200, br#"{"angenommen":true}"#);
        let leitung = Arc::new(Puppenleitung::neu(bild_mit(2)));
        let dienst = Dienst::neu(
            Arc::clone(&motor) as Arc<dyn Motor>,
            Arc::clone(&leitung) as Arc<dyn Leitung>,
            rechte,
            4711,
        );
        (dienst, motor, leitung)
    }

    /// Wartet auf das Ende eines Jobs und gibt seinen Stand.
    fn warte_job(dienst: &Dienst, start: &Value) -> Value {
        let id = start["jobId"].as_str().expect("jobId").to_string();
        for _ in 0..500 {
            let (stand, _) = rufe(dienst, "job_status", json!({ "jobId": id }));
            if stand["status"] != "laeuft" {
                return stand;
            }
            std::thread::sleep(Duration::from_millis(5));
        }
        panic!("der Job {id} wurde nicht fertig");
    }

    fn lautheit_json(lufs: f64) -> Vec<u8> {
        json!({
            "abtastrate": 48000, "vonS": 0.0, "bisS": 8.0, "dauerS": 8.0, "fensterS": 8.0,
            "gekuerzt": false, "integriertLufs": lufs, "momentanLufs": lufs + 2.0,
            "kurzzeitLufs": lufs + 1.0, "truePeakDbtp": -1.2, "samplePeakDbfs": -1.5
        })
        .to_string()
        .into_bytes()
    }

    /// Die Kanalidentität der Engine steht in der Lautheit, gerundet; ohne Feld der
    /// Engine steht dort auch nichts.
    #[test]
    fn mcp_untersuchen_lautheit_nennt_die_kanalidentitaet_des_bereichs() {
        let mut antwort: Value = serde_json::from_slice(&lautheit_json(-14.0)).unwrap();
        assert!(lautheit_kurz(&antwort).get("stereo").is_none());
        antwort["stereo"] = json!({
            "kanalbild": "dualMono", "seiteDb": null, "korrelation": 1.0,
            "mitteDbfs": -17.0, "seiteDbfs": -120.0, "linksDbfs": -17.0, "rechtsDbfs": -17.0
        });
        let kurz = lautheit_kurz(&antwort);
        assert_eq!(kurz["stereo"]["kanalbild"], "dualMono");
        assert!(kurz["stereo"]["seiteDb"].is_null());
        antwort["stereo"]["kanalbild"] = json!("stereo");
        antwort["stereo"]["seiteDb"] = json!(-11.264);
        antwort["stereo"]["korrelation"] = json!(0.6123);
        let kurz = lautheit_kurz(&antwort);
        assert_eq!(kurz["stereo"]["seiteDb"], -11.3);
        assert_eq!(kurz["stereo"]["korrelation"], 0.61);
    }

    /// Acht Spalten zu je einer Sekunde: zwei leise, vier laute, zwei leise.
    fn pyramide_mit_drop() -> Vec<u8> {
        let leise = (30u8, 20u8, 40u8, 20u8, 10u8, 0u8);
        let laut = (127u8, 120u8, 250u8, 200u8, 150u8, 7u8);
        proben::hwp1(
            48_000,
            48_000,
            &[leise, leise, laut, laut, laut, laut, leise, leise],
        )
    }

    #[test]
    fn mcp_untersuchen_datei_nennt_dauer_lautheit_tempo_und_den_verlauf_mit_drop() {
        let (dienst, motor, leitung) = aufbau(alle_rechte());
        motor.antwortet(
            "/wellenform-datei",
            200,
            br#"{"abtastrate":48000,"kanaele":2,"frames":384000}"#,
        );
        motor.antwortet("/schnitt-lautheit", 200, &lautheit_json(-9.5));
        motor.antwortet("/wellen-ausschnitt", 200, &pyramide_mit_drop());
        motor.antwortet("/datei-analyse", 200, br#"{"bpm":128.004,"camelot":"8A"}"#);
        let (start, fehler) = rufe(
            &dienst,
            "datei_untersuchen",
            json!({ "pfad": "C:/m/a.wav", "abschnitte": 8 }),
        );
        assert!(!fehler, "{start}");
        assert_eq!(start["status"], "laeuft");
        let stand = warte_job(&dienst, &start);
        assert_eq!(stand["status"], "fertig", "{stand}");
        let e = &stand["ergebnis"];
        assert_eq!(e["dauerS"], 8.0);
        assert_eq!(e["lautheit"]["integriertLufs"], -9.5);
        assert_eq!(e["tempo"], json!({ "bpm": 128.0, "camelot": "8A" }));
        let v = &e["verlauf"];
        assert_eq!(v["abschnitte"], 8);
        assert_eq!(v["abschnittS"], 1.0);
        assert_eq!(
            v["bild"], "__####__",
            "zwei leise, vier laute, zwei leise: {v}"
        );
        assert_eq!(v["vollAbS"], 2.0);
        assert_eq!(v["ausklangAbS"], 6.0);
        assert_eq!(v["groessterAnstieg"]["beiS"], 2.0);
        assert_eq!(v["groessterAbfall"]["beiS"], 6.0);
        assert_eq!(v["einsaetze"], json!([0, 0, 1, 1, 1, 1, 0, 0]));
        assert_eq!(
            v["lufs"].as_array().unwrap().len(),
            8,
            "je Abschnitt eine Lautheit"
        );
        // Analysieren bleibt rein lesend, auch wenn die Datei in der Bibliothek liegt.
        assert!(
            leitung.gesendet().is_empty(),
            "kein Bibliothek-Schreibbefehl"
        );
        assert!(
            motor.gerufen("/datei-analyse")[0]
                .1
                .contains("pfad=C%3A%2Fm%2Fa.wav")
        );
        // Kontrolle: nur der Teil lautheit fragt weder Tempo noch Welle.
        let vorher = motor.gerufen("/wellen-ausschnitt").len();
        let (start, _) = rufe(
            &dienst,
            "datei_untersuchen",
            json!({ "pfad": "C:/m/a.wav", "teile": ["lautheit"] }),
        );
        let stand = warte_job(&dienst, &start);
        assert!(stand["ergebnis"].get("verlauf").is_none());
        assert!(stand["ergebnis"].get("tempo").is_none());
        assert_eq!(motor.gerufen("/wellen-ausschnitt").len(), vorher);
        assert!(leitung.gesendet().is_empty(), "auch hier kein libAnalyse");
    }

    #[test]
    fn mcp_untersuchen_datei_lehnt_falsche_eingaben_ab_bevor_etwas_hinausgeht() {
        let (dienst, motor, _) = aufbau(alle_rechte());
        for args in [
            json!({}),
            json!({ "pfad": "C:/m/a.wav", "abschnitte": 3 }),
            json!({ "pfad": "C:/m/a.wav", "abschnitte": 61 }),
            json!({ "pfad": "C:/m/a.wav", "teile": ["alles"] }),
            json!({ "pfad": "C:/m/a.wav", "vonS": 5, "bisS": 5 }),
        ] {
            let (wert, fehler) = rufe(&dienst, "datei_untersuchen", args.clone());
            assert!(fehler, "{args} muss abgelehnt werden: {wert}");
        }
        assert!(
            motor.rufe.lock().unwrap().is_empty(),
            "nichts ging an die Engine"
        );
        // Ohne das Recht analysieren geht es gar nicht.
        let (ohne, _, _) = aufbau(rechte_ohne(Recht::Analysieren));
        let (wert, fehler) = rufe(&ohne, "datei_untersuchen", json!({ "pfad": "C:/m/a.wav" }));
        assert!(fehler);
        assert_eq!(wert["status"], "recht_fehlt");
    }

    #[test]
    fn mcp_untersuchen_tempo_uebergibt_freien_bereich_und_nennt_die_grenze() {
        let (_, motor, leitung) = aufbau(alle_rechte());
        motor.antwortet("/datei-analyse", 200, br#"{"bpm":128,"camelot":"8A","vonS":100,"bisS":102,"fensterS":2,"fensterMaxS":90,"weiterAbS":102,"gekuerzt":false,"beatgrid":{"anchorS":100.25,"intervalS":0.46875}}"#);
        let wert = tempo_und_tonart(motor.as_ref(), "C:/m/a.wav", Some(100.0), Some(102.0));
        assert_eq!(wert["vonS"], 100);
        assert_eq!(wert["bisS"], 102);
        assert_eq!(wert["beatgrid"]["anchorS"], 100.25);
        assert_eq!(wert["fensterMaxS"], 90);
        let rufe = motor.gerufen("/datei-analyse");
        assert_eq!(rufe.len(), 1);
        assert!(rufe[0].1.contains("vonS=100&bisS=102"), "{rufe:?}");
        assert!(leitung.gesendet().is_empty());
    }

    #[test]
    fn mcp_untersuchen_eine_gesperrte_datei_scheitert_mit_dem_satz_der_engine() {
        let (dienst, motor, _) = aufbau(alle_rechte());
        motor.antwortet(
            "/wellenform-datei",
            423,
            b"Die Quelle wird gerade geschrieben",
        );
        let (start, _) = rufe(
            &dienst,
            "datei_untersuchen",
            json!({ "pfad": "C:/m/a.wav" }),
        );
        let stand = warte_job(&dienst, &start);
        assert_eq!(stand["status"], "gescheitert");
        let grund = stand["grund"].as_str().unwrap();
        assert!(
            grund.contains("gerade geschrieben") && grund.contains("Stopp"),
            "{grund}"
        );
    }

    #[test]
    fn mcp_untersuchen_aufnahme_wird_ueber_ihren_namen_gefunden() {
        let (dienst, motor, _) = aufbau(alle_rechte());
        let liste = json!({
            "ordner": "C:/aufnahmen", "zustand": "gelesen",
            "aufnahmen": [
                { "name": "set-neu", "pfad": "C:/aufnahmen/set-neu.wav", "dauerS": 61.5, "zeitMs": 1000, "bytes": 9 },
                { "name": "set-alt", "pfad": "C:/aufnahmen/set-alt.wav", "zeitMs": 500, "bytes": 9 }
            ]
        });
        motor.antwortet("/aufnahmen", 200, liste.to_string().as_bytes());
        let (wert, fehler) = rufe(&dienst, "aufnahmen_finden", json!({ "max": 1 }));
        assert!(!fehler, "{wert}");
        assert_eq!(wert["anzahl"], 2);
        assert_eq!(wert["gekuerzt"], true);
        assert_eq!(wert["aufnahmen"][0]["pfad"], "C:/aufnahmen/set-neu.wav");
        assert_eq!(wert["aufnahmen"][0]["datei"], "set-neu.wav");
        assert!(wert.get("zustand").is_none(), "gelesen ist der Normalfall");

        motor.antwortet("/schnitt-slices", 200, br#"{"einsaetze":[0.5,1.0,1.5,2.0],"staerken":[9,200,9,180],"fensterS":4.0,"gekuerzt":false}"#);
        let (wert, _) = rufe(&dienst, "einsaetze", json!({ "aufnahme": "letzte" }));
        assert_eq!(wert["pfad"], "C:/aufnahmen/set-neu.wav");
        let (wert, _) = rufe(&dienst, "einsaetze", json!({ "aufnahme": "Set-Alt.wav" }));
        assert_eq!(wert["pfad"], "C:/aufnahmen/set-alt.wav");
        // Kontrolle: einen Namen, den es nicht gibt, nennt der Satz samt Bestand.
        let (wert, fehler) = rufe(&dienst, "einsaetze", json!({ "aufnahme": "gibtsnicht" }));
        assert!(fehler);
        assert_eq!(wert["status"], "nicht_gefunden");
    }

    #[test]
    fn untersuchen_trifft_genau_die_endung_und_nennt_die_wahl() {
        for reihe in REIHENFOLGEN {
            let (dienst, motor, _) = aufbau(alle_rechte());
            motor.antwortet("/aufnahmen", 200, gleichnamige(&reihe).as_bytes());
            motor.antwortet(
                "/schnitt-slices",
                200,
                br#"{"einsaetze":[0.5],"staerken":[9],"fensterS":4.0,"gekuerzt":false}"#,
            );
            for endung in ["wav", "mp3", "flac"] {
                let datei = format!("Titel.{endung}");
                let (wert, fehler) = rufe(&dienst, "einsaetze", json!({ "aufnahme": datei }));
                assert!(!fehler, "{reihe:?} {datei}: {wert}");
                assert_eq!(wert["pfad"], format!("C:/auf/{datei}"));
                assert_eq!(wert["angefordert"], datei);
                assert_eq!(wert["aufgeloest"]["endung"], endung);
                assert_eq!(wert["aufgeloest"]["ueber"], "dateiname");
            }
            let (wert, fehler) = rufe(&dienst, "einsaetze", json!({ "aufnahme": "Titel" }));
            assert!(fehler, "{wert}");
            assert_eq!(wert["status"], "mehrdeutig");
            assert_eq!(wert["kandidaten"].as_array().map(Vec::len), Some(3));
            assert_eq!(
                motor.gerufen("/schnitt-slices").len(),
                3,
                "das Mehrdeutige wird nicht gelesen"
            );
            // aufnahmen_finden nennt je Eintrag die Datei mit Endung: Der Name
            // allein ist hier dreimal derselbe.
            let (wert, _) = rufe(&dienst, "aufnahmen_finden", json!({}));
            let dateien: Vec<&str> = wert["aufnahmen"]
                .as_array()
                .expect("Liste")
                .iter()
                .filter_map(|a| a["datei"].as_str())
                .collect();
            let erwartet: Vec<String> = reihe.iter().map(|e| format!("Titel.{e}")).collect();
            assert_eq!(&dateien[..3], &erwartet[..]);
        }
        // Ein Job nennt die Wahl schon beim Start, der Vergleich je Seite.
        let (dienst, motor, _) = aufbau(alle_rechte());
        motor.antwortet("/aufnahmen", 200, gleichnamige(&["mp3", "wav"]).as_bytes());
        let (start, fehler) = rufe(
            &dienst,
            "datei_untersuchen",
            json!({ "aufnahme": "titel.WAV" }),
        );
        assert!(!fehler, "{start}");
        assert_eq!(start["ziel"], "C:/auf/Titel.wav");
        assert_eq!(start["aufgeloest"]["endung"], "wav");
        warte_job(&dienst, &start);
        let (start, fehler) = rufe(
            &dienst,
            "dateien_vergleichen",
            json!({ "a": { "aufnahme": "Titel.mp3" }, "b": { "pfad": "C:/m/b.wav" } }),
        );
        assert!(!fehler, "{start}");
        assert_eq!(start["ziel"], "C:/auf/Titel.mp3 | C:/m/b.wav");
        assert_eq!(start["a"]["angefordert"], "Titel.mp3");
        assert_eq!(start["a"]["aufgeloest"]["endung"], "mp3");
        assert!(
            start.get("b").is_none(),
            "mit pfad gibt es nichts aufzulösen: {start}"
        );
        warte_job(&dienst, &start);
    }

    #[test]
    fn mcp_untersuchen_einsaetze_filtert_den_bereich_und_kuerzt_sichtbar() {
        let (dienst, motor, _) = aufbau(alle_rechte());
        motor.antwortet(
            "/schnitt-slices",
            200,
            br#"{"einsaetze":[0.5,1.0,1.5,2.0,2.5],"staerken":[9,200,9,180,50],"fensterS":90.0,"gekuerzt":true,"muster":null}"#,
        );
        let (wert, fehler) = rufe(
            &dienst,
            "einsaetze",
            json!({ "pfad": "C:/m/a.wav", "vonS": 1.0, "bisS": 2.5, "max": 2, "empfindlichkeit": 0.7 }),
        );
        assert!(!fehler, "{wert}");
        assert_eq!(wert["anzahl"], 3, "1.0, 1.5 und 2.0 liegen im Bereich");
        assert_eq!(wert["einsaetzeS"], json!([1.0, 1.5]));
        assert_eq!(wert["staerken"], json!([200, 9]));
        assert_eq!(wert["gekuerzt"], true);
        assert_eq!(wert["abstandMedianS"], 0.5);
        assert_eq!(wert["nurErsteS"], 90.0);
        assert!(
            motor.gerufen("empfindlichkeit=0.7").len() == 1,
            "die Einstellung geht durch"
        );
        let (wert, fehler) = rufe(
            &dienst,
            "einsaetze",
            json!({ "pfad": "C:/m/a.wav", "empfindlichkeit": 1.5 }),
        );
        assert!(fehler, "{wert}");
    }

    /// Die Einsätze hinter 90 s stehen in Sekunden der Datei.
    #[test]
    fn mcp_untersuchen_einsaetze_laufen_einen_bereich_hinter_neunzig_sekunden_in_stuecken_ab() {
        let (dienst, motor, _) = aufbau(alle_rechte());
        motor.antwortet(
            "/schnitt-slices",
            200,
            br#"{"einsaetze":[0.5,60.0],"staerken":[9,9],"fensterS":90.0,"gekuerzt":true,"muster":null}"#,
        );
        motor.antwortet(
            "von_s=100",
            200,
            br#"{"einsaetze":[100.5,150.0],"staerken":[9,200],"fensterS":90.0,"gekuerzt":true,"muster":[true,false],"vonS":100.0,"bisS":190.0,"dateiS":372.4,"bereichMaxS":90.0}"#,
        );
        motor.antwortet(
            "von_s=190",
            200,
            br#"{"einsaetze":[200.0,249.0],"staerken":[7,180],"fensterS":90.0,"gekuerzt":true,"muster":null,"vonS":190.0,"bisS":250.0,"dateiS":372.4,"bereichMaxS":90.0}"#,
        );
        let (wert, fehler) = rufe(
            &dienst,
            "einsaetze",
            json!({ "pfad": "C:/m/lang.wav", "vonS": 100, "bisS": 250, "tempo": 120 }),
        );
        assert!(!fehler, "{wert}");
        assert_eq!(wert["anzahl"], 4);
        assert_eq!(wert["einsaetzeS"], json!([100.5, 150.0, 200.0, 249.0]));
        assert_eq!(wert["staerken"], json!([9, 200, 7, 180]));
        assert_eq!(wert["vonS"], 100.0);
        assert_eq!(wert["bisS"], 250.0);
        assert_eq!(wert["dateiS"], 372.4);
        assert_eq!(wert["stuecke"], 2);
        assert!(wert.get("nurErsteS").is_none(), "{wert}");
        assert!(
            wert.get("weiterAbS").is_none(),
            "bis 250 war verlangt: {wert}"
        );
        assert!(
            wert.get("muster").is_none(),
            "ein Muster gilt für ein Stück"
        );
        assert!(wert["hinweis"].as_str().is_some_and(|h| h.contains("90 s")));
        let rufe_slices = motor.gerufen("/schnitt-slices");
        assert_eq!(rufe_slices.len(), 2, "{rufe_slices:?}");
        assert!(rufe_slices[0].1.ends_with("&von_s=100&bis_s=250&tempo=120"));
        assert!(rufe_slices[1].1.ends_with("&von_s=190&bis_s=250"));

        // Nur vonS: ein Stück, und die Antwort sagt, wo es weitergeht.
        let (wert, fehler) = rufe(
            &dienst,
            "einsaetze",
            json!({ "pfad": "C:/m/lang.wav", "vonS": 100 }),
        );
        assert!(!fehler, "{wert}");
        assert_eq!(wert["anzahl"], 2);
        assert_eq!(wert["bisS"], 190.0);
        assert_eq!(wert["weiterAbS"], 190.0);
        assert!(wert.get("stuecke").is_none(), "{wert}");
        assert_eq!(motor.gerufen("/schnitt-slices").len(), 3);

        // Kontrolle: ohne Bereich sind es die ersten 90 s - gesagt, nicht verschwiegen.
        let (wert, _) = rufe(&dienst, "einsaetze", json!({ "pfad": "C:/m/lang.wav" }));
        assert_eq!(wert["einsaetzeS"], json!([0.5, 60.0]));
        assert_eq!(wert["nurErsteS"], 90.0);
        assert_eq!(wert["weiterAbS"], 90.0);
        assert!(wert.get("dateiS").is_none(), "{wert}");

        // Ein Bereich, der rückwärts läuft, geht nicht hinaus.
        let vorher = motor.rufe.lock().unwrap().len();
        let (wert, fehler) = rufe(
            &dienst,
            "einsaetze",
            json!({ "pfad": "C:/m/lang.wav", "vonS": 200, "bisS": 100 }),
        );
        assert!(fehler, "{wert}");
        assert_eq!(motor.rufe.lock().unwrap().len(), vorher);
    }

    #[test]
    fn mcp_untersuchen_datei_misst_die_lautheit_je_abschnitt_ueber_die_ganze_datei() {
        let spalte = (60u8, 40u8, 90u8, 60u8, 30u8, 0u8);
        let (dienst, motor, _) = aufbau(alle_rechte());
        motor.antwortet(
            "/wellenform-datei",
            200,
            br#"{"abtastrate":48000,"kanaele":2,"frames":17280000}"#,
        );
        motor.antwortet("/schnitt-lautheit", 200, &lautheit_json(-11.0));
        // Acht Spalten zu 45 s: sechs Minuten.
        motor.antwortet(
            "/wellen-ausschnitt",
            200,
            &proben::hwp1(48_000, 48_000 * 45, &[spalte; 8]),
        );
        let (start, _) = rufe(
            &dienst,
            "datei_untersuchen",
            json!({ "pfad": "C:/m/lang.wav", "abschnitte": 4, "teile": ["verlauf"] }),
        );
        let stand = warte_job(&dienst, &start);
        assert_eq!(stand["status"], "fertig", "{stand}");
        let v = &stand["ergebnis"]["verlauf"];
        assert_eq!(v["abschnittS"], 90.0, "{v}");
        assert_eq!(v["lufs"], json!([-11.0, -11.0, -11.0, -11.0]));
        assert!(v.get("lufsAbschnittHoechstensS").is_none(), "{v}");
        assert_eq!(
            motor.gerufen("von_s=270&bis_s=360").len(),
            1,
            "der letzte Abschnitt liegt hinter 90 s und wird gefragt"
        );

        // Kontrolle: zwölf Minuten in vier Abschnitten sind 180 s je Abschnitt.
        let (dienst, motor, _) = aufbau(alle_rechte());
        motor.antwortet(
            "/wellenform-datei",
            200,
            br#"{"abtastrate":48000,"kanaele":2,"frames":34560000}"#,
        );
        motor.antwortet("/schnitt-lautheit", 200, &lautheit_json(-11.0));
        motor.antwortet(
            "/wellen-ausschnitt",
            200,
            &proben::hwp1(48_000, 48_000 * 90, &[spalte; 8]),
        );
        let (start, _) = rufe(
            &dienst,
            "datei_untersuchen",
            json!({ "pfad": "C:/m/lang.wav", "abschnitte": 4, "teile": ["verlauf"] }),
        );
        let stand = warte_job(&dienst, &start);
        let v = &stand["ergebnis"]["verlauf"];
        assert!(v.get("lufs").is_none(), "{v}");
        assert_eq!(v["lufsAbschnittHoechstensS"], 90.0);
        assert!(motor.gerufen("/schnitt-lautheit").is_empty());
    }

    #[test]
    fn mcp_untersuchen_noten_aus_audio_nennt_linie_tonvorrat_und_unsicherheit() {
        let (dienst, motor, _) = aufbau(alle_rechte());
        let antwort = json!({
            "monophon": true, "vonS": 0.0, "bisS": 4.0, "gekuerzt": false, "tempo": 120.0, "ppq": 960,
            "noten": [
                { "startS": 0.0, "dauerS": 0.5, "startTicks": 0, "dauerTicks": 960, "midi": 69,
                  "velocity": 100, "unsicherheit": 0.05, "cent": 2.0, "anschlagBelegt": true },
                { "startS": 0.5, "dauerS": 0.5, "startTicks": 960, "dauerTicks": 960, "midi": 72,
                  "velocity": 90, "unsicherheit": 0.45, "cent": -8.0, "anschlagBelegt": false },
                { "startS": 1.0, "dauerS": 0.5, "startTicks": 1920, "dauerTicks": 960, "midi": 57,
                  "velocity": 80, "unsicherheit": 0.1, "cent": 0.0, "anschlagBelegt": true }
            ]
        });
        motor.antwortet("/noten-vorschlag", 200, antwort.to_string().as_bytes());
        let (start, fehler) = rufe(
            &dienst,
            "noten_aus_audio",
            json!({ "pfad": "C:/m/linie.wav", "tempo": 120, "bisS": 4, "max": 2 }),
        );
        assert!(!fehler, "{start}");
        let stand = warte_job(&dienst, &start);
        let e = &stand["ergebnis"];
        assert_eq!(e["anzahl"], 3);
        assert_eq!(e["gekuerzt"], true, "max 2 von 3");
        assert_eq!(e["linie"], "A4 C5");
        assert_eq!(e["tonvorrat"], "A:1 C:1");
        assert_eq!(e["unsichereNoten"], 1);
        assert_eq!(e["noten"][1]["name"], "C5");
        assert_eq!(e["noten"][1]["anschlagUnbelegt"], true);
        assert_eq!(e["noten"][0]["startTicks"], 0);
        assert_eq!(e["monophon"], true);
        let ruf = &motor.gerufen("/noten-vorschlag")[0].1;
        assert!(
            ruf.contains("tempo=120") && ruf.contains("bis_s=4"),
            "{ruf}"
        );
        let query = ruf.split_once('?').expect("Analyseabfrage").1;
        assert!(
            !query
                .split('&')
                .any(|teil| teil.split('=').next() == Some("auftrag")),
            "keine globale Generation, die die Oberfläche überholt: {ruf}"
        );
        assert!(
            query
                .split('&')
                .any(|teil| teil.starts_with("analyse_auftrag="))
        );
        let (wert, fehler) = rufe(
            &dienst,
            "noten_aus_audio",
            json!({ "pfad": "C:/m/l.wav", "tempo": 500 }),
        );
        assert!(fehler, "{wert}");
    }

    #[test]
    fn mcp_untersuchen_spektrum_verdichtet_auf_baender_und_abschnitte() {
        let (dienst, motor, _) = aufbau(alle_rechte());
        // 32 Spalten, 64 Zeilen: das unterste Viertel laut, der Rest leise.
        motor.antwortet(
            "/spektrogramm",
            200,
            &proben::hsg1(32, 64, |_, z| if z < 16 { 255 } else { 64 }),
        );
        let (wert, fehler) = rufe(
            &dienst,
            "spektrum",
            json!({ "pfad": "C:/m/a.wav", "bisS": 10, "baender": 4, "abschnitte": 4 }),
        );
        assert!(!fehler, "{wert}");
        assert_eq!(wert["db"].as_array().unwrap().len(), 4, "vier Abschnitte");
        assert_eq!(wert["db"][0], json!([0.0, -72.0, -72.0, -72.0]));
        assert_eq!(wert["bandGrenzenHz"].as_array().unwrap().len(), 5);
        assert_eq!(wert["bandGrenzenHz"][0], 20.0);
        assert_eq!(wert["staerkstesBandHz"][0], 20.0);
        assert_eq!(wert["vonS"], 0.0);
        assert_eq!(wert["bisS"], 10.0);
        let ruf = &motor.gerufen("/spektrogramm")[0].1;
        assert!(
            ruf.contains("spalten=32") && ruf.contains("zeilen=64"),
            "{ruf}"
        );
        for args in [
            json!({ "pfad": "C:/m/a.wav", "baender": 2 }),
            json!({ "pfad": "C:/m/a.wav", "abschnitte": 49 }),
            json!({ "pfad": "C:/m/a.wav", "vonS": 5, "bisS": 4 }),
        ] {
            let (wert, fehler) = rufe(&dienst, "spektrum", args.clone());
            assert!(fehler, "{args}: {wert}");
        }
    }

    #[test]
    fn mcp_untersuchen_stelle_genau_findet_nulldurchgaenge_und_pegel() {
        let (dienst, motor, _) = aufbau(alle_rechte());
        motor.antwortet(
            "/wellenform-datei",
            200,
            br#"{"abtastrate":1000,"kanaele":2,"frames":5000}"#,
        );
        // Zehn Frames ab Frame 995: fünf negativ, fünf positiv - ein Durchgang bei Frame 1000.
        let frames: Vec<[i16; 2]> = (0..10)
            .map(|i| {
                if i < 5 {
                    [-16384, -16384]
                } else {
                    [16384, 16384]
                }
            })
            .collect();
        motor.antwortet("/wellen-samples", 200, &proben::hws1(1000, 995, &frames));
        let (wert, fehler) = rufe(
            &dienst,
            "stelle_genau",
            json!({ "pfad": "C:/m/a.wav", "beiS": 1.0, "fensterMs": 10 }),
        );
        assert!(!fehler, "{wert}");
        assert_eq!(wert["frames"], 10);
        assert_eq!(wert["vonS"], 0.995);
        assert_eq!(wert["nulldurchgangDavorS"], 1.0);
        assert_eq!(wert["nulldurchgaenge"], 1);
        assert_eq!(wert["spitzeDbfs"], json!([-6.0, -6.0]));
        assert_eq!(wert["welle"].as_array().unwrap().len(), 10);
        let ruf = &motor.gerufen("/wellen-samples")[0].1;
        assert!(
            ruf.contains("von_frame=995") && ruf.contains("anzahl=10"),
            "{ruf}"
        );
        let (wert, fehler) = rufe(
            &dienst,
            "stelle_genau",
            json!({ "pfad": "C:/m/a.wav", "beiS": 1.0, "fensterMs": 900 }),
        );
        assert!(fehler, "{wert}");
        let (wert, fehler) = rufe(&dienst, "stelle_genau", json!({ "pfad": "C:/m/a.wav" }));
        assert!(fehler, "{wert}");
    }

    #[test]
    fn mcp_untersuchen_deck_verlauf_liest_die_welle_des_geladenen_tracks() {
        let (dienst, motor, leitung) = aufbau(rechte_ohne(Recht::Analysieren));
        // Deck a leer: abgelehnt, ohne die Engine zu fragen.
        let (wert, fehler) = rufe(&dienst, "deck_verlauf", json!({ "deck": "a" }));
        assert!(fehler);
        assert_eq!(wert["status"], "deck_leer");
        assert!(motor.rufe.lock().unwrap().is_empty());
        leitung.aendere(|bild| lade_deck(bild, 0, "Titel", true));
        let buckets: Vec<[u8; 4]> = (0..8)
            .map(|i| {
                if i < 4 {
                    [40, 40, 0, 0]
                } else {
                    [255, 255, 200, 100]
                }
            })
            .collect();
        motor.antwortet(
            "/wellenform/a",
            200,
            &proben::hwf1(48_000, 48_000 * 30, &buckets),
        );
        let (wert, fehler) = rufe(
            &dienst,
            "deck_verlauf",
            json!({ "deck": "a", "abschnitte": 4 }),
        );
        assert!(!fehler, "{wert}");
        assert_eq!(wert["name"], "Titel");
        assert_eq!(wert["bpm"], 128.0);
        assert_eq!(wert["tonart"]["camelot"], "8A");
        assert_eq!(wert["raster"]["schlaegeJeTakt"], 4);
        assert_eq!(wert["raster"]["staerke"], 0.5);
        assert!(
            wert["raster"].get("oktavVerdacht").is_none(),
            "ein Kennzeichen steht nur da, wenn es wahr ist"
        );
        assert_eq!(wert["spielt"], true);
        assert_eq!(wert["dauerS"], 240.0);
        assert_eq!(
            wert["positionImAbschnitt"], 1,
            "Position 10 s liegt im ersten von vier Abschnitten"
        );
        assert_eq!(wert["verlauf"]["bild"], "__##");
        assert_eq!(wert["verlauf"]["vollAbS"], 120.0);
        let (wert, fehler) = rufe(&dienst, "deck_verlauf", json!({ "deck": "q" }));
        assert!(fehler, "{wert}");
    }

    #[test]
    fn mcp_untersuchen_vergleich_nennt_b_minus_a_und_wer_lauter_ist() {
        let (dienst, motor, _) = aufbau(alle_rechte());
        motor.antwortet("/wellen-ausschnitt", 200, &pyramide_mit_drop());
        motor.antwortet(
            "/schnitt-lautheit?pfad=C%3A%2Fm%2Fa.wav",
            200,
            &lautheit_json(-14.0),
        );
        motor.antwortet(
            "/schnitt-lautheit?pfad=C%3A%2Fm%2Fb.wav",
            200,
            &lautheit_json(-8.0),
        );
        let (start, fehler) = rufe(
            &dienst,
            "dateien_vergleichen",
            json!({ "a": { "pfad": "C:/m/a.wav" }, "b": { "pfad": "C:/m/b.wav", "vonS": 0, "bisS": 8 } }),
        );
        assert!(!fehler, "{start}");
        let stand = warte_job(&dienst, &start);
        assert_eq!(stand["status"], "fertig", "{stand}");
        let e = &stand["ergebnis"];
        assert_eq!(e["bMinusA"]["integriertLufs"], 6.0);
        assert_eq!(e["lauter"], "b");
        assert_eq!(e["a"]["integriertLufs"], -14.0);
        assert!(e["a"]["tiefDb"].is_number());
        let (wert, fehler) = rufe(
            &dienst,
            "dateien_vergleichen",
            json!({ "a": { "pfad": "C:/m/a.wav" } }),
        );
        assert!(fehler, "{wert}");
    }

    /// Der Nachbau liegt in einem anderen Bereich seiner Datei (10 bis 18 s) als die
    /// Referenz (0 bis 8 s) - abgeglichen wird ab dem jeweiligen Anfang. Drei von vier
    /// Einsätzen treffen, einer fehlt, einer ist zu viel; der Verlauf zeigt, dass der
    /// Nachbau am Anfang und am Ende zu laut ist.
    #[test]
    fn mcp_nachbau_vergleich_gleicht_einsaetze_ab_und_zeigt_die_abweichung_im_verlauf() {
        let (dienst, motor, _) = aufbau(alle_rechte());
        motor.antwortet("/wellen-ausschnitt", 200, &pyramide_mit_drop());
        let laut = (127u8, 120u8, 250u8, 200u8, 150u8, 7u8);
        motor.antwortet(
            "/wellen-ausschnitt?pfad=C%3A%2Fm%2Fnachbau.wav",
            200,
            &proben::hwp1(48_000, 48_000, &[laut; 8]),
        );
        motor.antwortet(
            "/schnitt-lautheit?pfad=C%3A%2Fm%2Freferenz.mp3",
            200,
            &lautheit_json(-14.0),
        );
        motor.antwortet(
            "/schnitt-lautheit?pfad=C%3A%2Fm%2Fnachbau.wav",
            200,
            json!({ "vonS": 10.0, "bisS": 18.0, "integriertLufs": -12.5, "truePeakDbtp": -1.0 })
                .to_string()
                .as_bytes(),
        );
        motor.antwortet(
            "/schnitt-slices?pfad=C%3A%2Fm%2Freferenz.mp3",
            200,
            br#"{"einsaetze":[0.5,1.0,1.5,2.0],"staerken":[9,9,9,9]}"#,
        );
        motor.antwortet(
            "/schnitt-slices?pfad=C%3A%2Fm%2Fnachbau.wav",
            200,
            br#"{"einsaetze":[10.505,11.0,11.52,13.0,19.0],"staerken":[9,9,9,9,9]}"#,
        );
        let frage = |toleranz: f64| {
            let (start, fehler) = rufe(
                &dienst,
                "dateien_vergleichen",
                json!({ "a": { "pfad": "C:/m/referenz.mp3" },
                        "b": { "pfad": "C:/m/nachbau.wav", "vonS": 10, "bisS": 18 },
                        "einsaetze": true, "toleranzMs": toleranz, "abschnitte": 4 }),
            );
            assert!(!fehler, "{start}");
            let stand = warte_job(&dienst, &start);
            assert_eq!(stand["status"], "fertig", "{stand}");
            stand["ergebnis"].clone()
        };
        let e = frage(25.0);
        let ab = &e["einsatzAbgleich"];
        assert_eq!(ab["a"], 4);
        assert_eq!(ab["b"], 4, "19 s liegt hinter dem Bereich: {ab}");
        assert_eq!(ab["getroffen"], 3);
        assert_eq!(ab["fehlend"], 1);
        assert_eq!(ab["zusaetzlich"], 1);
        assert_eq!(ab["anteilGefunden"], 0.75);
        assert_eq!(ab["versatzMedianMs"], 5.0);
        assert_eq!(ab["versatzGroessterMs"], 20.0);
        assert_eq!(e["pegelAbgleichDb"], -1.5, "b ist 1,5 LU lauter");
        let v = &e["verlauf"];
        assert_eq!(v["abschnitte"], 4);
        assert_eq!(v["bMinusA"][1]["rmsDb"], 0.0, "die laute Mitte stimmt: {v}");
        assert_eq!(v["groessteAbweichung"]["abschnitt"], 1, "{v}");
        assert!(v["groessteAbweichung"]["db"].as_f64().unwrap() > 6.0, "{v}");
        assert!(e["klangfarbeDb"].is_object(), "{e}");
        // Kontrolle: Mit 10 ms Toleranz trifft der Einsatz 20 ms daneben nicht mehr.
        let streng = frage(10.0);
        assert_eq!(streng["einsatzAbgleich"]["getroffen"], 2);
        // Ohne die neuen Felder bleibt die Antwort ohne Abgleich und ohne Verlauf.
        let (start, _) = rufe(
            &dienst,
            "dateien_vergleichen",
            json!({ "a": { "pfad": "C:/m/referenz.mp3" }, "b": { "pfad": "C:/m/nachbau.wav" } }),
        );
        let still = warte_job(&dienst, &start)["ergebnis"].clone();
        assert!(still.get("einsatzAbgleich").is_none() && still.get("verlauf").is_none());
        // Falsche Eingaben gehen nicht hinaus.
        for falsch in [
            json!({ "einsaetze": "ja" }),
            json!({ "toleranzMs": 0 }),
            json!({ "abschnitte": 1 }),
        ] {
            let mut args = json!({ "a": { "pfad": "C:/m/referenz.mp3" }, "b": { "pfad": "C:/m/nachbau.wav" } });
            for (k, w) in falsch.as_object().unwrap() {
                args[k] = w.clone();
            }
            let (wert, fehler) = rufe(&dienst, "dateien_vergleichen", args);
            assert!(fehler, "{wert}");
        }
    }

    #[test]
    fn mcp_untersuchen_quellen_trennen_gibt_den_satz_des_schalters_weiter() {
        let (dienst, motor, _) = aufbau(rechte_ohne(Recht::System));
        let satz = "Die Quellentrennung ist ausgeschaltet. Der Haken in der Stems-Klappe schaltet sie ein.";
        motor.antwortet("/stems-anbieter", 200, br#"{"aktiv":false,"anbieter":[{"kennung":"hpss","name":"Eingebaut","verfuegbar":true,"grund":""}],"modelldateien":[]}"#);
        motor.antwortet("/stems-trennen", 403, satz.as_bytes());
        let (wert, fehler) = rufe(&dienst, "quellen_trennen", json!({}));
        assert!(!fehler, "{wert}");
        assert_eq!(wert["aktiv"], false);
        assert_eq!(wert["anbieter"][0]["kennung"], "hpss");
        assert!(
            wert["anbieter"][0].get("grund").is_none(),
            "ein leerer Grund steht nicht da"
        );
        let antwort = dienst
            .tools_call(&json!({ "name": "quellen_trennen", "arguments": { "aktion": "trennen", "pfad": "C:/m/a.wav" } }))
            .unwrap();
        assert_eq!(antwort["isError"], true);
        assert_eq!(
            antwort["content"][0]["text"], satz,
            "der Satz der Engine, wörtlich"
        );
        assert_eq!(antwort["structuredContent"]["status"], "stems_aus");
        // Der Schalter braucht system - und ohne es geht kein POST hinaus.
        let (wert, fehler) = rufe(
            &dienst,
            "quellen_trennen",
            json!({ "aktion": "schalter", "an": true }),
        );
        assert!(fehler);
        assert_eq!(wert["recht"], "system");
        assert!(motor.gerufen("/stems-aktiv").is_empty());
        // Kontrolle: mit system geht er, und eingeschaltet läuft die Trennung als Job.
        let (dienst, motor, _) = aufbau(alle_rechte());
        motor.antwortet("/stems-aktiv", 200, br#"{"aktiv":true}"#);
        motor.antwortet(
            "/stems-anbieter",
            200,
            br#"{"aktiv":true,"anbieter":[],"modelldateien":[]}"#,
        );
        motor.antwortet("/stems-trennen", 200, br#"{"anbieter":"hpss","harmonisch":"C:/d/a-harmonisch.wav","perkussiv":"C:/d/a-perkussiv.wav","fensterS":90.0,"gekuerzt":true,"differenzDb":-162.7,"originalDb":-12.0,"harmonischDb":-14.0,"perkussivDb":-18.0}"#);
        let (wert, fehler) = rufe(
            &dienst,
            "quellen_trennen",
            json!({ "aktion": "schalter", "an": true }),
        );
        assert!(!fehler, "{wert}");
        assert_eq!(motor.gerufen("/stems-aktiv?an=true")[0].0, "POST");
        let (start, _) = rufe(
            &dienst,
            "quellen_trennen",
            json!({ "aktion": "trennen", "pfad": "C:/m/a.wav" }),
        );
        let stand = warte_job(&dienst, &start);
        assert_eq!(stand["ergebnis"]["harmonisch"], "C:/d/a-harmonisch.wav");
        assert_eq!(stand["ergebnis"]["nurErsteS"], 90.0);
        assert_eq!(motor.gerufen("/stems-trennen")[0].0, "POST");
    }

    #[test]
    fn mcp_umxhq_vier_instrumente_und_quellbezug_bleiben_in_der_antwort() {
        let response = json!({"anbieter":"umxhq", "modellRevision":1, "frames":44100, "abtastrate":44100,
            "stems":[{"instrument":"vocals","pfad":"v.wav"},{"instrument":"drums","pfad":"d.wav"},{"instrument":"bass","pfad":"b.wav"},{"instrument":"other","pfad":"o.wav"}],
            "material":{"vonS":100.0,"bisS":101.0,"quellenFassung":"test"}});
        let result = trenn_antwort("original.wav", &response);
        assert_eq!(result["stems"], response["stems"]);
        assert_eq!(result["material"], response["material"]);
        assert_eq!(result["quelle"], "original.wav");
        assert!(result.get("harmonisch").is_none());
    }

    #[test]
    fn mcp_umxhq_status_nutzt_den_eigenen_modellvertrag() {
        let (dienst, motor, _) = aufbau(alle_rechte());
        motor.antwortet(
            "/stems-instrumente-status",
            200,
            br#"{"anbieter":"umxhq","installiert":false,"grund":"fehlt"}"#,
        );
        let (value, error) = rufe(
            &dienst,
            "quellen_trennen",
            json!({"aktion":"status","anbieter":"umxhq"}),
        );
        assert!(!error, "{value}");
        assert_eq!(value["anbieter"], "umxhq");
        assert_eq!(value["installiert"], false);
        assert!(motor.gerufen("/stems-anbieter").is_empty());
    }

    #[test]
    fn mcp_untersuchen_verlaufsbild_misst_am_lautesten_abschnitt() {
        // Abstände zum lautesten (-6): 0, 4, 7, 14, 34 und "kein Pegel".
        assert_eq!(
            verlaufsbild(&[
                Some(-6.0),
                Some(-10.0),
                Some(-13.0),
                Some(-20.0),
                Some(-40.0),
                None
            ]),
            "#=:.__"
        );
        assert_eq!(
            verlaufsbild(&[None, None]),
            "__",
            "ohne Pegel ist alles Boden"
        );
    }

    #[test]
    fn mcp_stemsfenster_hinter_neunzig_s_reicht_bereich_und_material_durch() {
        let (dienst, motor, _) = aufbau(alle_rechte());
        motor.antwortet("/stems-anbieter", 200, br#"{"aktiv":true}"#);
        let material = json!({"originalPfad":"C:/m/lang.wav","quellenFassung":"held:2:a","abtastrate":48000,
            "vonFrame":4800000,"bisFrame":5184000,"vonS":100.0,"bisS":108.0,"dateiS":300.0,
            "bereichMaxS":60.0,"weiterAbS":108.0,"vollstaendig":false});
        motor.antwortet(
            "/stems-trennen",
            200,
            json!({"harmonisch":"C:/d/h.wav","perkussiv":"C:/d/p.wav",
            "gekuerzt":true,"frames":384000,"abtastrate":48000,"fensterS":8.0,"material":material})
            .to_string()
            .as_bytes(),
        );
        let (start, fehler) = rufe(
            &dienst,
            "quellen_trennen",
            json!({"aktion":"trennen","pfad":"C:/m/lang.wav","vonS":100,"bisS":108}),
        );
        assert!(!fehler, "{start}");
        let stand = warte_job(&dienst, &start);
        let e = &stand["ergebnis"];
        assert_eq!(e["material"], material);
        assert_eq!(e["vonS"], 100.0);
        assert_eq!(e["weiterAbS"], 108.0);
        assert_eq!(e["vollstaendig"], false);
        assert!(e.get("nurErsteS").is_none());
        assert!(
            motor.gerufen("/stems-trennen")[0]
                .1
                .contains("&von_s=100&bis_s=108")
        );
        let vorher = motor.rufe.lock().unwrap().len();
        let (_, fehler) = rufe(
            &dienst,
            "quellen_trennen",
            json!({"aktion":"trennen","pfad":"x.wav","vonS":108,"bisS":100}),
        );
        assert!(fehler);
        assert_eq!(motor.rufe.lock().unwrap().len(), vorher);
        let n = noten_antwort(
            "x.wav",
            &json!({"noten":[],"grooveS":[0.0,0.5],"grooveDateiS":[100.0,100.5],"groove":[0,960]}),
            64,
        );
        assert_eq!(n["grooveS"], json!([0.0, 0.5]));
        assert_eq!(n["grooveDateiS"], json!([100.0, 100.5]));
    }
}
