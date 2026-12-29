//! Was am Pult über `mixer_setzen` hinaus zu stellen ist.
//!
//! Drei Werkzeuge, nach Absicht geschnitten:
//!
//! - `pult_einrichten` — das Pult in Form bringen: Zahl der Kanäle, Seite am
//!   Crossfader, Form des Crossfaders, je Kanal Filtertyp, Resonanz, Kennlinie
//!   und Trennfrequenzen des EQ, Isolator-Schalter, Inhalt des Decks (Track oder
//!   Sequenzer) und das Raster von Hand.
//! - `master_kette` — die Summe formen und schützen: Master-Isolator,
//!   Master-Filter, Limiter, Ausgangsklang mit Drive, gehaltene Spitzen quittieren.
//!
//! - `monitor_setzen` — Kopfhörer und Booth: Der Agent darf sie senken, wie er
//!   will, und heben nur bis −6 dB.

use serde_json::{Map, Value, json};

use crate::Dienst;
use crate::live::{
    Antwort, EQ_MAX, Setzung, WIRKUNG_FRIST, agent_grenze, bool_arg, deck_arg, eq_grenze,
    im_bereich, kanal_aktiv, zahl_arg,
};
use crate::ws::Bild;
use crate::zustand::{aktive_kanaele, kuerzel, runde};

/// Kopfhörer und Booth: heben höchstens bis hier (Dezibel); senken geht immer.
pub const MONITOR_HEBEN_MAX_DB: f64 = -6.0;
/// Die Resonanz, die für den Agenten gilt (die Engine endet bei 4).
pub const GUETE_MAX: f64 = 2.0;
/// Der Drive, der für den Agenten gilt (die Engine endet bei +24 dB).
pub const DRIVE_MAX_DB: f64 = 6.0;
/// Der obere Anschlag der EQ-Kennlinie für den Agenten (die Engine endet bei +12 dB).
pub const BOOST_MAX_DB: f64 = 6.0;

const BAENDER: [(&str, &str); 3] = [("tief", "low"), ("mitte", "mid"), ("hoch", "high")];
const FILTERTYPEN: [&str; 4] = ["sweep", "lp", "hp", "bp"];
const SEITEN: [&str; 3] = ["a", "b", "durch"];
const KURVEN: [&str; 3] = ["mix", "club", "cut"];
/// Die Modi, die der Agent wählen darf. `legacy` fehlt mit Absicht.
const MODI: [&str; 3] = ["transparent", "saturator", "clipper"];
const QUALITAETEN: [&str; 2] = ["standard", "oversampled4x"];

// ── Kleine Lesehilfen ─────────────────────────────────────────────────────

/// Ein Feld des Spiegels der Regler (`einstellungen.mischung`).
pub(crate) fn spiegel<'a>(bild: &'a Bild, zeiger: &str) -> Option<&'a Value> {
    bild.mischung.as_ref().and_then(|m| m.pointer(zeiger))
}

pub(crate) fn spiegel_f(bild: &Bild, zeiger: &str) -> Option<f64> {
    spiegel(bild, zeiger).and_then(Value::as_f64)
}

pub(crate) fn spiegel_text(bild: &Bild, zeiger: &str) -> Option<String> {
    spiegel(bild, zeiger)
        .and_then(Value::as_str)
        .map(str::to_string)
}

/// Lehnt Felder ab, die das Werkzeug nicht kennt — ein vertipptes Feld soll ein
/// Satz sein und kein stilles Nichts.
pub(crate) fn nur_felder(
    objekt: &Map<String, Value>,
    erlaubt: &[&str],
    wo: &str,
) -> Result<(), String> {
    match objekt.keys().find(|k| !erlaubt.contains(&k.as_str())) {
        Some(fremd) => Err(format!(
            "{wo} kennt {fremd:?} nicht. Erlaubt sind {}.",
            erlaubt.join(", ")
        )),
        None => Ok(()),
    }
}

/// Ein Wort aus einer festen Liste.
pub(crate) fn wort_arg(
    args: &Value,
    feld: &str,
    erlaubt: &[&str],
) -> Result<Option<String>, String> {
    match args.get(feld) {
        None | Some(Value::Null) => Ok(None),
        Some(wert) => match wert.as_str().filter(|w| erlaubt.contains(w)) {
            Some(wort) => Ok(Some(wort.to_string())),
            None => Err(format!("{feld} ist eines von: {}.", erlaubt.join(", "))),
        },
    }
}

/// Ein Pegel, den der Agent senken darf, wie er will, und heben nur bis
/// `grenze`: Erlaubt ist, was nicht über der Grenze liegt — oder nicht über dem,
/// was gerade steht.
pub(crate) fn heben_grenze(
    name: &str,
    wert: f64,
    stand: Option<f64>,
    grenze: f64,
    einheit: &str,
) -> Result<f64, String> {
    if wert <= grenze || stand.is_some_and(|s| wert <= s + 1e-6) {
        return Ok(wert);
    }
    let jetzt = stand.map_or_else(|| "unbekannt".to_string(), |s| format!("{}", runde(s, 1)));
    Err(format!(
        "{name}: {wert}{einheit} wäre lauter als jetzt ({jetzt}{einheit}) und über der Grenze, \
         die für dich gilt (heben höchstens bis {grenze}{einheit}; senken geht immer). Gesendet \
         wurde nichts."
    ))
}

/// Was ein Werkzeug senden will und woran es die Wirkung erkennt.
#[derive(Debug, Default)]
pub(crate) struct Plan {
    pub setzungen: Vec<Setzung>,
    /// (Name in der Antwort, Zeiger, Sollwert). Der Zeiger beginnt mit `m:` (Spiegel
    /// der Regler) oder `s:` (Statusbericht).
    pub erwartet: Vec<(String, String, Value)>,
    pub hinweise: Vec<String>,
}

impl Plan {
    pub fn setze(&mut self, typ: &'static str, felder: Value) {
        self.setzungen.push(Setzung { typ, felder });
    }

    pub fn erwarte(&mut self, name: &str, zeiger: &str, soll: Value) {
        self.erwartet
            .push((name.to_string(), zeiger.to_string(), soll));
    }
}

/// Der Wert an einem Zeiger des Plans.
fn gelesen(bild: &Bild, zeiger: &str) -> Option<Value> {
    match zeiger.split_once(':') {
        Some(("m", pfad)) => spiegel(bild, pfad).cloned(),
        Some(("s", pfad)) => bild.status.pointer(pfad).cloned(),
        _ => None,
    }
}

/// Ob zwei Werte dasselbe sagen: Zahlen mit der Hörbarkeitsgrenze, die schon
/// `mixer_setzen` benutzt (Dezibel 0,06, sonst 0,006).
fn gleich(name: &str, soll: &Value, ist: &Value) -> bool {
    match (soll.as_f64(), ist.as_f64()) {
        (Some(a), Some(b)) => {
            let grenze = if name.ends_with("Db") || name.ends_with("Hz") {
                0.06
            } else {
                0.006
            };
            (a - b).abs() <= grenze
        }
        _ => match (soll.as_array(), ist.as_array()) {
            (Some(a), Some(b)) => {
                a.len() == b.len() && a.iter().zip(b).all(|(x, y)| gleich(name, x, y))
            }
            _ => soll == ist,
        },
    }
}

fn abweichungen(bild: &Bild, erwartet: &[(String, String, Value)]) -> Vec<String> {
    erwartet
        .iter()
        .filter_map(|(name, zeiger, soll)| match gelesen(bild, zeiger) {
            Some(ist) if gleich(name, soll, &ist) => None,
            Some(ist) => Some(format!("{name}: gewünscht {soll}, gemeldet {ist}")),
            None => Some(format!(
                "{name}: gewünscht {soll}, die Engine meldet es nicht"
            )),
        })
        .collect()
}

impl Dienst {
    /// Sendet einen Befehl dieser Gruppe und wartet auf seine Antwort. Fast alle
    /// enden mit `ok`; `setDeckTempo` antwortet mit dem neuen `trackLoaded`
    /// (`server/decktempo.rs`) - wer dort auf `ok` wartete, hielte einen
    /// angenommenen Befehl fuer verloren.
    pub(crate) fn pult_sende(
        &self,
        setzung: &Setzung,
    ) -> Result<Antwort, crate::ws::LeitungsFehler> {
        if setzung.typ == "setDeckTempo" {
            self.sende_erwartet(
                setzung.typ,
                setzung.felder.clone(),
                &["trackLoaded", "ok", "error"],
                std::time::Duration::from_secs(5),
            )
        } else {
            self.sende(setzung)
        }
    }

    pub(crate) fn pult_ausfuehren(&self, bild: &Bild, plan: Plan, gesetzt: Value) -> Value {
        let mut gesendet = 0usize;
        for setzung in &plan.setzungen {
            match self.pult_sende(setzung) {
                Ok(Antwort::Ok(_)) => gesendet += 1,
                Ok(Antwort::Absage { satz, .. }) => {
                    return self.live_fehler(
                        &format!(
                            "{satz} Davor wurden {gesendet} von {} Befehlen angenommen; zustand \
                             zeigt, was gilt.",
                            plan.setzungen.len()
                        ),
                        if gesendet == 0 {
                            "abgelehnt"
                        } else {
                            "teilweise"
                        },
                    );
                }
                Err(fehler) => {
                    return self.live_fehler(
                        &format!(
                            "{} Davor wurden {gesendet} von {} Befehlen angenommen.",
                            fehler.satz(),
                            plan.setzungen.len()
                        ),
                        fehler.status(),
                    );
                }
            }
        }
        let erwartet = plan.erwartet;
        let passt = |b: &Bild| abweichungen(b, &erwartet).is_empty();
        let danach = self
            .leitung
            .warte(&passt, WIRKUNG_FRIST)
            .ok()
            .or_else(|| self.leitung.bild().ok())
            .unwrap_or_else(|| bild.clone());
        let mut gemeldet = Map::new();
        for (name, zeiger, _) in &erwartet {
            gemeldet.insert(
                name.clone(),
                gelesen(&danach, zeiger).unwrap_or(Value::Null),
            );
        }
        let mut mehr = json!({
            "gesendet": gesendet,
            "gesetzt": gesetzt,
            "gemeldet": gemeldet,
        });
        let fehlt = abweichungen(&danach, &erwartet);
        if !fehlt.is_empty() {
            mehr["abweichungen"] = json!(fehlt);
        }
        if !plan.hinweise.is_empty() {
            mehr["hinweise"] = json!(plan.hinweise);
        }
        self.werkzeug_ok("", None, "ok", mehr)
    }
}

// ── monitor_setzen ────────────────────────────────────────────────────────

pub fn schema_monitor() -> Value {
    json!({
        "type": "object",
        "properties": {
            "cueMix": {
                "type": "number",
                "description": "Was im Kopfhörer liegt: 0 nur das Vorgehörte (Cue), 1 nur die Summe."
            },
            "kopfhoererDb": {
                "type": "number",
                "description": "Kopfhörerpegel, -60 bis 0 dB. Senken geht immer, heben nur bis -6 dB."
            },
            "boothDb": {
                "type": "number",
                "description": "Pegel der Kabine (Booth), -60 bis 0 dB, unabhängig vom Master. \
                                Senken geht immer, heben nur bis -6 dB."
            },
            "mono": {
                "type": "boolean",
                "description": "Mono-Vorschau am Ausgang (Aufnahme und Export bleiben Stereo)."
            }
        }
    })
}

const MONITOR_FELDER: [&str; 4] = ["cueMix", "kopfhoererDb", "boothDb", "mono"];

pub(crate) fn plane_monitor(args: &Value, bild: &Bild) -> Result<(Plan, Value), String> {
    let Some(objekt) = args.as_object() else {
        return Err("monitor_setzen erwartet ein Objekt.".into());
    };
    nur_felder(objekt, &MONITOR_FELDER, "monitor_setzen")?;
    let mut plan = Plan::default();
    let mut echo = Map::new();
    if let Some(x) = zahl_arg(args, "cueMix")? {
        let x = im_bereich("cueMix", x, 0.0, 1.0, "")?;
        plan.setze("setCueMix", json!({ "wert": x }));
        plan.erwarte("cueMix", "m:/cueMix", json!(x));
        echo.insert("cueMix".into(), json!(x));
    }
    if let Some(db) = zahl_arg(args, "kopfhoererDb")? {
        let db = im_bereich("Kopfhörer", db, -60.0, 0.0, " dB")?;
        let db = heben_grenze(
            "Kopfhörer",
            db,
            spiegel_f(bild, "/cuePegelDb"),
            MONITOR_HEBEN_MAX_DB,
            " dB",
        )?;
        plan.setze("setCuePegel", json!({ "gainDb": db }));
        plan.erwarte("kopfhoererDb", "m:/cuePegelDb", json!(db));
        echo.insert("kopfhoererDb".into(), json!(db));
    }
    if let Some(db) = zahl_arg(args, "boothDb")? {
        let db = im_bereich("Booth", db, -60.0, 0.0, " dB")?;
        let db = heben_grenze(
            "Booth",
            db,
            spiegel_f(bild, "/boothPegelDb"),
            MONITOR_HEBEN_MAX_DB,
            " dB",
        )?;
        plan.setze("setBoothPegel", json!({ "gainDb": db }));
        plan.erwarte("boothDb", "m:/boothPegelDb", json!(db));
        echo.insert("boothDb".into(), json!(db));
    }
    if let Some(an) = bool_arg(args, "mono")? {
        plan.setze("setMonoVorschau", json!({ "an": an }));
        plan.erwarte("mono", "s:/audio/monoVorschau", json!(an));
        echo.insert("mono".into(), json!(an));
    }
    if plan.setzungen.is_empty() {
        return Err(
            "monitor_setzen hat nichts zu setzen: Nenne cueMix, kopfhoererDb, boothDb oder mono."
                .into(),
        );
    }
    // Ohne Kopfhörer- oder Booth-Weg stellt man einen Regler, den niemand hört.
    if let Some(e) = bild.einstellungen.as_ref() {
        if (echo.contains_key("cueMix") || echo.contains_key("kopfhoererDb"))
            && e.get("cueWeg").and_then(Value::as_str) == Some("aus")
        {
            plan.hinweise.push(
                "Es läuft kein Kopfhörerweg: Der Regler ist gestellt, zu hören ist er erst mit \
                 einem Kopfhörer-Gerät (geraete_system zeigt die Wege)."
                    .into(),
            );
        }
        if echo.contains_key("boothDb") && e.get("boothWeg").and_then(Value::as_str) == Some("aus")
        {
            plan.hinweise.push(
                "Es läuft kein Booth-Weg: Der Regler ist gestellt, zu hören ist er erst mit \
                 einem Booth-Gerät."
                    .into(),
            );
        }
    }
    Ok((plan, Value::Object(echo)))
}

// ── master_kette ──────────────────────────────────────────────────────────

pub fn schema_master() -> Value {
    json!({
        "type": "object",
        "properties": {
            "isolator": {
                "type": "object",
                "description": "Der Isolator der Summe: tief, mitte, hoch je 0 bis 0,5 (0,5 ist \
                                neutral, 0 ist zu; nur absenken). kill wählt echten Kill (true) \
                                oder die weiche EQ-Kurve (false).",
                "properties": {
                    "tief": { "type": "number" },
                    "mitte": { "type": "number" },
                    "hoch": { "type": "number" },
                    "kill": { "type": "boolean" }
                }
            },
            "filter": {
                "type": "object",
                "description": "Das Filter der Summe: stellung -1 (Tiefpass zu) über 0 (neutral) \
                                bis 1 (Hochpass zu); guete 0,5 bis 2 (Resonanz); typ sweep, lp, \
                                hp oder bp.",
                "properties": {
                    "stellung": { "type": "number" },
                    "guete": { "type": "number" },
                    "typ": { "type": "string", "enum": FILTERTYPEN }
                }
            },
            "limiterStufe": {
                "type": "integer",
                "description": "Schutzstufe 0 bis 6: jede Stufe ab 2 senkt die Decke um weitere \
                                3 dB. Du stellst sie nur strenger (höher) als sie steht."
            },
            "ausgang": {
                "type": "object",
                "description": "Der Ausgangsklang: modus transparent, saturator oder clipper; \
                                driveDb 0 bis 6 (wirkt bei saturator und clipper); qualitaet \
                                standard oder oversampled4x.",
                "properties": {
                    "modus": { "type": "string", "enum": MODI },
                    "driveDb": { "type": "number" },
                    "qualitaet": { "type": "string", "enum": QUALITAETEN }
                }
            },
            "spitzenZurueck": {
                "type": "boolean",
                "description": "true quittiert die gehaltenen Spitzen aller Pegelanzeigen - \
                                danach zeigt zustand (bereich klang) unter gehalten nur noch, \
                                was seither kam."
            }
        }
    })
}

const MASTER_FELDER: [&str; 5] = [
    "isolator",
    "filter",
    "limiterStufe",
    "ausgang",
    "spitzenZurueck",
];

/// Der Satz, der auf das andere Werkzeug zeigt.
fn nur_mit_nachfrage(was: &str, aktion: &str) -> String {
    format!(
        "{was} Das kann den Ausgang des Menschen lauter machen und geht nur mit ueberschreiben \
         (Aktion {aktion}), wo er gefragt wird. Gesendet wurde nichts."
    )
}

pub(crate) fn plane_master(args: &Value, bild: &Bild) -> Result<(Plan, Value), String> {
    let Some(objekt) = args.as_object() else {
        return Err("master_kette erwartet ein Objekt.".into());
    };
    nur_felder(objekt, &MASTER_FELDER, "master_kette")?;
    let mut plan = Plan::default();
    let mut echo = Map::new();

    if let Some(iso) = objekt.get("isolator").filter(|w| !w.is_null()) {
        let Some(o) = iso.as_object() else {
            return Err("isolator ist ein Objekt mit tief, mitte, hoch und kill.".into());
        };
        nur_felder(o, &["tief", "mitte", "hoch", "kill"], "isolator")?;
        let kill = bool_arg(iso, "kill")?.unwrap_or_else(|| {
            spiegel(bild, "/masterIsolator")
                .and_then(Value::as_bool)
                .unwrap_or(true)
        });
        let mut e = Map::new();
        let mut gesetzt = false;
        for (i, (wort, engine_wort)) in BAENDER.iter().enumerate() {
            let genannt = zahl_arg(iso, wort)?;
            let wert = match genannt {
                Some(w) => {
                    let name = format!("Master-Isolator {wort}");
                    im_bereich(&name, eq_grenze(&name, w)?, 0.0, 1.0, "")?
                }
                None if o.contains_key("kill") => {
                    spiegel_f(bild, &format!("/masterEq/{i}")).unwrap_or(EQ_MAX)
                }
                None => continue,
            };
            plan.setze(
                "setMasterEq",
                json!({ "band": engine_wort, "wert": wert, "isolator": kill }),
            );
            if genannt.is_some() {
                plan.erwarte(
                    &format!("isolator.{wort}"),
                    &format!("m:/masterEq/{i}"),
                    json!(wert),
                );
                e.insert((*wort).to_string(), json!(wert));
            }
            gesetzt = true;
        }
        if !gesetzt {
            return Err("isolator braucht tief, mitte, hoch oder kill.".into());
        }
        if o.contains_key("kill") {
            plan.erwarte("isolator.kill", "m:/masterIsolator", json!(kill));
            e.insert("kill".into(), json!(kill));
        }
        echo.insert("isolator".into(), Value::Object(e));
    }

    if let Some(f) = objekt.get("filter").filter(|w| !w.is_null()) {
        let Some(o) = f.as_object() else {
            return Err("filter ist ein Objekt mit stellung, guete und typ.".into());
        };
        nur_felder(o, &["stellung", "guete", "typ"], "filter")?;
        if o.is_empty() {
            return Err("filter braucht stellung, guete oder typ.".into());
        }
        let stellung = match zahl_arg(f, "stellung")? {
            Some(s) => im_bereich("Master-Filter", s, -1.0, 1.0, "")?,
            None => spiegel_f(bild, "/masterFilter").unwrap_or(0.0),
        };
        let guete = match zahl_arg(f, "guete")? {
            Some(g) => im_bereich(
                "Güte des Master-Filters",
                agent_grenze("Güte des Master-Filters", g, GUETE_MAX, "")?,
                0.5,
                4.0,
                "",
            )?,
            None => spiegel_f(bild, "/masterGuete")
                .filter(|g| (0.5..=4.0).contains(g))
                .unwrap_or(0.707),
        };
        let typ = match wort_arg(f, "typ", &FILTERTYPEN)? {
            Some(t) => t,
            None => spiegel_text(bild, "/masterFilterTyp").unwrap_or_else(|| "sweep".into()),
        };
        plan.setze(
            "setMasterFilter",
            json!({ "stellung": stellung, "guete": guete, "typ": typ }),
        );
        let mut e = Map::new();
        if o.contains_key("stellung") {
            plan.erwarte("filter.stellung", "m:/masterFilter", json!(stellung));
            e.insert("stellung".into(), json!(stellung));
        }
        if o.contains_key("guete") {
            plan.erwarte("filter.guete", "m:/masterGuete", json!(guete));
            e.insert("guete".into(), json!(guete));
        }
        if o.contains_key("typ") {
            plan.erwarte("filter.typ", "m:/masterFilterTyp", json!(typ));
            e.insert("typ".into(), json!(typ));
        }
        echo.insert("filter".into(), Value::Object(e));
    }

    if let Some(stufe) = objekt.get("limiterStufe").filter(|w| !w.is_null()) {
        let Some(stufe) = stufe.as_u64().filter(|s| *s <= 6) else {
            return Err("limiterStufe ist eine ganze Zahl von 0 bis 6.".into());
        };
        let stand = spiegel(bild, "/limiter").and_then(Value::as_u64);
        if stand.is_none_or(|s| stufe < s) {
            return Err(nur_mit_nachfrage(
                &format!(
                    "limiterStufe {stufe} ist lockerer als die Stufe, die steht ({}).",
                    stand.map_or_else(|| "unbekannt".to_string(), |s| s.to_string())
                ),
                "masterSchutz",
            ));
        }
        plan.setze("setLimiter", json!({ "stufe": stufe }));
        plan.erwarte("limiterStufe", "m:/limiter", json!(stufe));
        echo.insert("limiterStufe".into(), json!(stufe));
    }

    if let Some(a) = objekt.get("ausgang").filter(|w| !w.is_null()) {
        let Some(o) = a.as_object() else {
            return Err("ausgang ist ein Objekt mit modus, driveDb und qualitaet.".into());
        };
        nur_felder(o, &["modus", "driveDb", "qualitaet"], "ausgang")?;
        if o.is_empty() {
            return Err("ausgang braucht modus, driveDb oder qualitaet.".into());
        }
        if a.get("modus").and_then(Value::as_str) == Some("legacy") {
            return Err(nur_mit_nachfrage(
                "Der Modus legacy hat keinen True-Peak-Schutz.",
                "masterSchutz",
            ));
        }
        let stand_modus = spiegel_text(bild, "/masterModus");
        let modus = match wort_arg(a, "modus", &MODI)? {
            Some(m) => m,
            None => match stand_modus.clone() {
                Some(m) if m != "legacy" => m,
                // Steht legacy, bliebe es beim Mitsenden legacy: Das wählt der Agent
                // nicht, also muss er den Modus nennen.
                _ => {
                    return Err(
                        "ausgang braucht modus (transparent, saturator oder clipper): Der \
                         Stand der Engine ist legacy oder unbekannt."
                            .into(),
                    );
                }
            },
        };
        let stand_drive = spiegel_f(bild, "/masterDriveDb");
        let drive = match zahl_arg(a, "driveDb")? {
            Some(d) => im_bereich(
                "Drive",
                heben_grenze("Drive", d, stand_drive, DRIVE_MAX_DB, " dB")?,
                0.0,
                24.0,
                " dB",
            )?,
            None => stand_drive.unwrap_or(0.0),
        };
        // Ein Drive über der Grenze, der bisher nicht wirkte (transparent), würde mit
        // dem Wechsel auf saturator oder clipper auf einmal wirken.
        let wird_wirksam =
            modus != "transparent" && stand_modus.as_deref().is_none_or(|m| m != modus);
        if wird_wirksam && drive > DRIVE_MAX_DB {
            return Err(format!(
                "Mit dem Wechsel auf {modus} würde der eingestellte Drive von {} dB wirksam; für \
                 dich gilt höchstens {DRIVE_MAX_DB} dB. Nenne driveDb. Gesendet wurde nichts.",
                runde(drive, 1)
            ));
        }
        let qualitaet = match wort_arg(a, "qualitaet", &QUALITAETEN)? {
            Some(q) => q,
            None => spiegel_text(bild, "/masterQualitaet").unwrap_or_else(|| "standard".into()),
        };
        plan.setze(
            "setMasterAusgang",
            json!({ "modus": modus, "driveDb": drive, "qualitaet": qualitaet }),
        );
        plan.erwarte("ausgang.modus", "m:/masterModus", json!(modus));
        plan.erwarte("ausgang.driveDb", "m:/masterDriveDb", json!(drive));
        echo.insert(
            "ausgang".into(),
            json!({ "modus": modus, "driveDb": drive, "qualitaet": qualitaet }),
        );
    }

    if bool_arg(args, "spitzenZurueck")? == Some(true) {
        plan.setze("resetPeaks", json!({}));
        echo.insert("spitzenZurueck".into(), json!(true));
    }

    if plan.setzungen.is_empty() {
        return Err(
            "master_kette hat nichts zu setzen: Nenne isolator, filter, limiterStufe, ausgang \
             oder spitzenZurueck."
                .into(),
        );
    }
    Ok((plan, Value::Object(echo)))
}

// ── pult_einrichten ───────────────────────────────────────────────────────

pub fn schema_einrichten() -> Value {
    json!({
        "type": "object",
        "properties": {
            "kanalzahl": {
                "type": "integer",
                "description": "Wie viele Kanäle mitlaufen (1 bis 16). Mehr geht immer; weniger \
                                nur, wenn die wegfallenden Kanäle leer sind."
            },
            "crossfaderForm": {
                "type": "object",
                "description": "Die Form des Crossfaders: kurve mix (additiv), club oder cut \
                                (konstante Leistung); kurveWert 0 bis 1 stufenlos (null: die \
                                feste Raste der kurve); cutIn [links, rechts] Totzone je Seite 0 \
                                bis 0,5; hamster spiegelt die Reise. Die Stellung bleibt.",
                "properties": {
                    "kurve": { "type": "string", "enum": KURVEN },
                    "kurveWert": { "type": ["number", "null"] },
                    "cutIn": { "type": "array", "items": { "type": "number" } },
                    "hamster": { "type": "boolean" }
                }
            },
            "kanaele": {
                "type": "object",
                "description": "Je Deck (Schlüssel a bis p) ein Objekt: seite (a, b oder durch - \
                                auf welcher Seite des Crossfaders der Kanal liegt), filterTyp \
                                (sweep, lp, hp, bp), guete (Resonanz des Kanalfilters, 0,5 bis \
                                2), kennlinie {boostDb 0 bis 6, cutDb -60 bis -6} (Anschläge \
                                der drei EQ-Bänder), trennung {tiefHz 80 bis 500, hochHz 1500 \
                                bis 8000}, isolator (true echter Kill, false weiche EQ-Kurve), \
                                inhalt (track oder sequenzer: was das Deck führt; sein Track \
                                bleibt liegen), raster {bpm 20 bis 400, ankerS, art manuell \
                                oder tap} (das Raster des geladenen Tracks von Hand).",
                "additionalProperties": { "type": "object" }
            }
        }
    })
}

const EINRICHTEN_FELDER: [&str; 3] = ["kanalzahl", "crossfaderForm", "kanaele"];
const KANAL_FELDER: [&str; 8] = [
    "seite",
    "filterTyp",
    "guete",
    "kennlinie",
    "trennung",
    "isolator",
    "inhalt",
    "raster",
];

/// Ob ein Kanal etwas trägt, das beim Abschalten verloren ginge: einen Track
/// oder einen Sequenzer. Ein Kanal, über den der Bericht nichts sagt, gilt als
/// belegt.
pub(crate) fn kanal_belegt(bild: &Bild, index: usize) -> bool {
    match bild.status["decks"].get(index) {
        Some(d) => {
            d["hatTrack"] != false
                || d.get("sequenzer").is_some_and(|s| !s.is_null())
                || d.get("inhalt").and_then(Value::as_str) == Some("sequenzer")
        }
        None => false,
    }
}

/// Ob der Sequenzer eines Decks ein Muster trägt (`belegungPlaetze`). Ein
/// Sequenzer, dessen Belegung der Bericht nicht nennt, gilt als belegt.
pub(crate) fn deck_sequenzer_belegt(bild: &Bild, index: usize) -> bool {
    let Some(seq) = bild.status["decks"]
        .get(index)
        .and_then(|d| d.get("sequenzer"))
        .filter(|s| !s.is_null())
    else {
        return false;
    };
    match seq.get("belegungPlaetze").and_then(Value::as_array) {
        Some(plaetze) => plaetze
            .iter()
            .enumerate()
            .any(|(i, _)| crate::beat::mask_word(seq, "belegungPlaetze", Some(i)) != Some(0)),
        None => true,
    }
}

/// Was auf dem Deck statt der Analyse gilt: ein Raster von Hand oder das Tempo
/// aus dem Projekt einer Übergabe.
pub(crate) fn tempoquelle(bild: &Bild, index: usize) -> Option<Value> {
    bild.tracks
        .get(index)
        .and_then(|t| t.as_ref())
        .and_then(|t| t.get("tempoQuelle"))
        .filter(|q| !q.is_null())
        .cloned()
}

pub(crate) fn raster_von_hand(bild: &Bild, index: usize) -> Option<Value> {
    tempoquelle(bild, index).filter(|q| q["art"] != "projekt")
}

/// Der Befehl `setDeckTempo` für ein Deck: Er trägt die Ladegeneration des
/// Tracks, damit er nach einem Trackwechsel nichts Falsches trifft.
pub(crate) fn raster_setzung(
    bild: &Bild,
    deck: &str,
    index: usize,
    raster: &Value,
) -> Result<Setzung, String> {
    let Some(o) = raster.as_object() else {
        return Err(format!(
            "Kanal {deck}: raster ist ein Objekt mit bpm, ankerS, art."
        ));
    };
    nur_felder(o, &["bpm", "ankerS", "art"], "raster")?;
    let Some(generation) = bild
        .tracks
        .get(index)
        .and_then(|t| t.as_ref())
        .and_then(|t| t.get("generation"))
        .and_then(Value::as_u64)
    else {
        return Err(format!(
            "Auf Deck {deck} kennt der Adapter keinen geladenen Track (erst deck_laden)."
        ));
    };
    let bpm = match o.get("bpm") {
        None => return Err(format!("Kanal {deck}: raster braucht bpm.")),
        Some(Value::Null) => Value::Null,
        Some(_) => json!(im_bereich(
            &format!("Raster {deck}"),
            zahl_arg(raster, "bpm")?.unwrap_or(0.0),
            20.0,
            400.0,
            " BPM"
        )?),
    };
    let anker = zahl_arg(raster, "ankerS")?.unwrap_or(0.0);
    if anker < 0.0 {
        return Err(format!("Kanal {deck}: ankerS ist eine Sekunde ab 0."));
    }
    let art = wort_arg(raster, "art", &["manuell", "tap"])?.unwrap_or_else(|| "manuell".into());
    Ok(Setzung {
        typ: "setDeckTempo",
        felder: json!({
            "deck": deck, "quelleVersion": generation, "bpm": bpm, "anchorS": anker, "art": art
        }),
    })
}

pub(crate) fn plane_einrichten(args: &Value, bild: &Bild) -> Result<(Plan, Value), String> {
    let Some(objekt) = args.as_object() else {
        return Err("pult_einrichten erwartet ein Objekt.".into());
    };
    nur_felder(objekt, &EINRICHTEN_FELDER, "pult_einrichten")?;
    let mut plan = Plan::default();
    let mut echo = Map::new();
    let aktive = aktive_kanaele(bild);
    let mut kuenftig = aktive;

    if let Some(n) = objekt.get("kanalzahl").filter(|w| !w.is_null()) {
        let max = u64::from(bild.hello.max_kanaele);
        let Some(n) = n.as_u64().filter(|n| (1..=max).contains(n)) else {
            return Err(format!("kanalzahl ist eine ganze Zahl von 1 bis {max}."));
        };
        let n = usize::try_from(n).unwrap_or(aktive);
        if let Some(belegt) = (n..aktive).find(|i| kanal_belegt(bild, *i)) {
            return Err(format!(
                "kanalzahl {n} nähme Kanal {} weg, und dort liegt ein Track oder ein Sequenzer: \
                 Die Engine entlädt wegfallende Kanäle. Das geht nur mit ueberschreiben (Aktion \
                 kanalzahlVerringern), wo der Mensch gefragt wird. Gesendet wurde nichts.",
                kuerzel(belegt)
            ));
        }
        plan.setze("setKanaele", json!({ "anzahl": n }));
        plan.erwarte("kanalzahl", "m:/aktiveKanaele", json!(n));
        echo.insert("kanalzahl".into(), json!(n));
        kuenftig = n;
    }

    if let Some(form) = objekt.get("crossfaderForm").filter(|w| !w.is_null()) {
        let Some(o) = form.as_object() else {
            return Err(
                "crossfaderForm ist ein Objekt mit kurve, kurveWert, cutIn, hamster.".into(),
            );
        };
        nur_felder(
            o,
            &["kurve", "kurveWert", "cutIn", "hamster"],
            "crossfaderForm",
        )?;
        if o.is_empty() {
            return Err("crossfaderForm braucht kurve, kurveWert, cutIn oder hamster.".into());
        }
        let kurve = match wort_arg(form, "kurve", &KURVEN)? {
            Some(k) => k,
            None => spiegel_text(bild, "/kurve").unwrap_or_else(|| "mix".into()),
        };
        // `kurveWert: null` heisst: die feste Raste der Kurve. Fehlt das Feld, bleibt,
        // was steht - ausser die Kurve wechselt: Dann gilt ihre Raste.
        let kurve_wert = match o.get("kurveWert") {
            Some(Value::Null) => None,
            Some(_) => Some(im_bereich(
                "kurveWert",
                zahl_arg(form, "kurveWert")?.unwrap_or(0.0),
                0.0,
                1.0,
                "",
            )?),
            None if o.contains_key("kurve") => None,
            None => spiegel_f(bild, "/kurveWert"),
        };
        let cut_in = match o.get("cutIn") {
            None | Some(Value::Null) => [
                spiegel_f(bild, "/cutIn/0").unwrap_or(0.0),
                spiegel_f(bild, "/cutIn/1").unwrap_or(0.0),
            ],
            Some(wert) => {
                let zahlen: Vec<f64> = wert
                    .as_array()
                    .map(|a| a.iter().filter_map(Value::as_f64).collect())
                    .unwrap_or_default();
                if zahlen.len() != 2 || zahlen.iter().any(|z| !(0.0..=0.5).contains(z)) {
                    return Err("cutIn ist [links, rechts], je 0 bis 0,5.".into());
                }
                [zahlen[0], zahlen[1]]
            }
        };
        let hamster = bool_arg(form, "hamster")?.unwrap_or_else(|| {
            spiegel(bild, "/hamster")
                .and_then(Value::as_bool)
                .unwrap_or(false)
        });
        let position = spiegel_f(bild, "/crossfader").unwrap_or(0.0);
        let mut felder = json!({
            "position": position, "kurve": kurve, "cutIn": cut_in, "hamster": hamster
        });
        if let Some(w) = kurve_wert {
            felder["kurveWert"] = json!(w);
        }
        plan.setze("setCrossfader", felder);
        plan.erwarte("crossfaderForm.kurve", "m:/kurve", json!(kurve));
        plan.erwarte("crossfaderForm.hamster", "m:/hamster", json!(hamster));
        plan.erwarte("crossfaderForm.cutIn", "m:/cutIn", json!(cut_in));
        echo.insert(
            "crossfaderForm".into(),
            json!({ "kurve": kurve, "kurveWert": kurve_wert, "cutIn": cut_in, "hamster": hamster }),
        );
    }

    if let Some(kanaele) = objekt.get("kanaele").filter(|w| !w.is_null()) {
        let Some(kanaele) = kanaele.as_object() else {
            return Err("kanaele ist ein Objekt: Schlüssel das Deck (a bis p).".into());
        };
        let mut echo_kanaele = Map::new();
        for (schluessel, regler) in kanaele {
            let (deck, i) = deck_arg(&json!({ "deck": schluessel }), "deck")?;
            // Ein Kanal, den derselbe Ruf erst einschaltet, zählt schon.
            if i >= kuenftig {
                kanal_aktiv(bild, &deck, i)?;
            }
            let Some(o) = regler.as_object() else {
                return Err(format!("Kanal {deck}: erwartet wird ein Objekt."));
            };
            nur_felder(o, &KANAL_FELDER, &format!("Kanal {deck}"))?;
            let mut e = Map::new();
            if let Some(seite) = wort_arg(regler, "seite", &SEITEN)? {
                plan.setze("setXfadeSeite", json!({ "deck": deck, "seite": seite }));
                plan.erwarte(
                    &format!("{deck}.seite"),
                    &format!("m:/xfadeSeite/{i}"),
                    json!(seite),
                );
                e.insert("seite".into(), json!(seite));
            }
            if let Some(typ) = wort_arg(regler, "filterTyp", &FILTERTYPEN)? {
                plan.setze("setFilterTyp", json!({ "deck": deck, "typ": typ }));
                plan.erwarte(
                    &format!("{deck}.filterTyp"),
                    &format!("m:/filterTyp/{i}"),
                    json!(typ),
                );
                e.insert("filterTyp".into(), json!(typ));
            }
            if let Some(g) = zahl_arg(regler, "guete")? {
                let name = format!("Güte {deck}");
                let g = im_bereich(&name, agent_grenze(&name, g, GUETE_MAX, "")?, 0.5, 4.0, "")?;
                let stellung = spiegel_f(bild, &format!("/filter/{i}")).unwrap_or(0.0);
                plan.setze(
                    "setFilter",
                    json!({ "deck": deck, "stellung": stellung, "guete": g }),
                );
                plan.erwarte(&format!("{deck}.guete"), &format!("m:/guete/{i}"), json!(g));
                e.insert("guete".into(), json!(g));
            }
            if let Some(k) = o.get("kennlinie").filter(|w| !w.is_null()) {
                let Some(ko) = k.as_object() else {
                    return Err(format!(
                        "Kanal {deck}: kennlinie ist ein Objekt mit boostDb und cutDb."
                    ));
                };
                nur_felder(ko, &["boostDb", "cutDb"], "kennlinie")?;
                if ko.is_empty() {
                    return Err(format!(
                        "Kanal {deck}: kennlinie braucht boostDb oder cutDb."
                    ));
                }
                let stand_boost = spiegel_f(bild, &format!("/boostDb/{i}"));
                let boost = match zahl_arg(k, "boostDb")? {
                    Some(b) => im_bereich(
                        &format!("boostDb {deck}"),
                        heben_grenze(
                            &format!("boostDb {deck}"),
                            b,
                            stand_boost,
                            BOOST_MAX_DB,
                            " dB",
                        )?,
                        0.0,
                        12.0,
                        " dB",
                    )?,
                    None => stand_boost.unwrap_or(6.0),
                };
                let cut = match zahl_arg(k, "cutDb")? {
                    Some(c) => im_bereich(&format!("cutDb {deck}"), c, -60.0, -6.0, " dB")?,
                    None => spiegel_f(bild, &format!("/cutDb/{i}")).unwrap_or(-26.0),
                };
                plan.setze(
                    "setEqKennlinie",
                    json!({ "deck": deck, "boostDb": boost, "cutDb": cut }),
                );
                plan.erwarte(
                    &format!("{deck}.boostDb"),
                    &format!("m:/boostDb/{i}"),
                    json!(boost),
                );
                plan.erwarte(
                    &format!("{deck}.cutDb"),
                    &format!("m:/cutDb/{i}"),
                    json!(cut),
                );
                e.insert(
                    "kennlinie".into(),
                    json!({ "boostDb": boost, "cutDb": cut }),
                );
            }
            if let Some(t) = o.get("trennung").filter(|w| !w.is_null()) {
                let Some(to) = t.as_object() else {
                    return Err(format!(
                        "Kanal {deck}: trennung ist ein Objekt mit tiefHz und hochHz."
                    ));
                };
                nur_felder(to, &["tiefHz", "hochHz"], "trennung")?;
                if to.is_empty() {
                    return Err(format!(
                        "Kanal {deck}: trennung braucht tiefHz oder hochHz."
                    ));
                }
                let tief = match zahl_arg(t, "tiefHz")? {
                    Some(h) => im_bereich(&format!("tiefHz {deck}"), h, 80.0, 500.0, " Hz")?,
                    None => spiegel_f(bild, &format!("/eqTrennung/{i}/0")).unwrap_or(250.0),
                };
                let hoch = match zahl_arg(t, "hochHz")? {
                    Some(h) => im_bereich(&format!("hochHz {deck}"), h, 1500.0, 8000.0, " Hz")?,
                    None => spiegel_f(bild, &format!("/eqTrennung/{i}/1")).unwrap_or(2500.0),
                };
                plan.setze(
                    "setEqTrennung",
                    json!({ "deck": deck, "tiefHz": tief, "hochHz": hoch }),
                );
                plan.erwarte(
                    &format!("{deck}.tiefHz"),
                    &format!("m:/eqTrennung/{i}/0"),
                    json!(tief),
                );
                plan.erwarte(
                    &format!("{deck}.hochHz"),
                    &format!("m:/eqTrennung/{i}/1"),
                    json!(hoch),
                );
                e.insert("trennung".into(), json!({ "tiefHz": tief, "hochHz": hoch }));
            }
            if let Some(iso) = bool_arg(regler, "isolator")? {
                // Der Schalter reist in `setEq` mit.
                for (b, (_, engine_wort)) in BAENDER.iter().enumerate() {
                    let wert = spiegel_f(bild, &format!("/eq/{i}/{b}")).unwrap_or(EQ_MAX);
                    plan.setze(
                        "setEq",
                        json!({ "deck": deck, "band": engine_wort, "wert": wert, "isolator": iso }),
                    );
                }
                plan.erwarte(
                    &format!("{deck}.isolator"),
                    &format!("m:/isolator/{i}"),
                    json!(iso),
                );
                e.insert("isolator".into(), json!(iso));
            }
            if let Some(inhalt) = wort_arg(regler, "inhalt", &["track", "sequenzer"])? {
                if inhalt == "track" && deck_sequenzer_belegt(bild, i) {
                    return Err(format!(
                        "Deck {deck} führt einen Sequenzer mit Mustern; inhalt track nimmt ihn \
                         heraus, und seine Muster sind dann weg. Das geht nur mit ueberschreiben \
                         (Aktion deckSequenzerEntfernen), wo der Mensch gefragt wird. Gesendet \
                         wurde nichts."
                    ));
                }
                plan.setze("deckInhalt", json!({ "deck": deck, "inhalt": inhalt }));
                plan.erwarte(
                    &format!("{deck}.inhalt"),
                    &format!("s:/decks/{i}/inhalt"),
                    json!(inhalt),
                );
                e.insert("inhalt".into(), json!(inhalt));
            }
            if let Some(raster) = o.get("raster").filter(|w| !w.is_null()) {
                if let Some(hand) = raster_von_hand(bild, i) {
                    return Err(format!(
                        "Deck {deck} trägt schon ein Raster von Hand ({hand}). Es zu ersetzen \
                         oder zurückzunehmen geht nur mit ueberschreiben (Aktion deckRaster), wo \
                         der Mensch gefragt wird. Gesendet wurde nichts."
                    ));
                }
                if raster.get("bpm").is_some_and(Value::is_null) && tempoquelle(bild, i).is_none() {
                    return Err(format!(
                        "Deck {deck} hat kein Raster von Hand: Es gilt schon die Analyse."
                    ));
                }
                let setzung = raster_setzung(bild, &deck, i, raster)?;
                e.insert("raster".into(), setzung.felder.clone());
                plan.setzungen.push(setzung);
            }
            if e.is_empty() {
                return Err(format!(
                    "Kanal {deck}: nichts zu setzen. Erlaubt sind {}.",
                    KANAL_FELDER.join(", ")
                ));
            }
            echo_kanaele.insert(deck, Value::Object(e));
        }
        echo.insert("kanaele".into(), Value::Object(echo_kanaele));
    }

    if plan.setzungen.is_empty() {
        return Err(
            "pult_einrichten hat nichts zu setzen: Nenne kanalzahl, crossfaderForm oder kanaele."
                .into(),
        );
    }
    if plan.setzungen.len() > 48 {
        return Err(format!(
            "Das wären {} Befehle auf einmal; pult_einrichten sendet höchstens 48. Teile den Ruf.",
            plan.setzungen.len()
        ));
    }
    Ok((plan, Value::Object(echo)))
}

/// Ein Planer: prüft einen Aufruf gegen das Bild der Engine und sagt, was
/// hinausgehen soll - oder den Satz, warum nichts hinausgeht.
type Planer = fn(&Value, &Bild) -> Result<(Plan, Value), String>;

impl Dienst {
    fn pult_planen_und_senden(&self, args: &Value, planer: Planer) -> Value {
        let bild = match self.leitung_bild() {
            Ok(bild) => bild,
            Err(fehler) => return fehler,
        };
        // Alles prüfen, bevor etwas hinausgeht.
        match planer(args, &bild) {
            Ok((plan, gesetzt)) => self.pult_ausfuehren(&bild, plan, gesetzt),
            Err(satz) => self.live_fehler(&satz, "ungueltig"),
        }
    }

    pub(crate) fn monitor_setzen(&self, args: &Value) -> Value {
        self.pult_planen_und_senden(args, plane_monitor)
    }

    pub(crate) fn master_kette(&self, args: &Value) -> Value {
        self.pult_planen_und_senden(args, plane_master)
    }

    pub(crate) fn pult_einrichten(&self, args: &Value) -> Value {
        self.pult_planen_und_senden(args, plane_einrichten)
    }
}

// ── Proben ────────────────────────────────────────────────────────────────

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::testhilfe::{
        Puppenleitung, alle_rechte, bild_mit, dienst_mit_leitung, lade_deck, rechte_ohne, rufe,
        rufe_text,
    };
    use crate::{Recht, Rechte};
    use std::sync::Arc;

    /// Ein Bild, dessen Spiegel auch die Felder trägt, die `mischung_neutral` der
    /// Testhilfe nicht kennt (Vorgaben der Engine, `Mischung::default`).
    pub(crate) fn pult_bild(decks: usize) -> Bild {
        let mut bild = bild_mit(decks);
        let m = bild.mischung.as_mut().expect("Spiegel");
        m["cueMix"] = json!(0.5);
        m["cuePegelDb"] = json!(-12.0);
        m["boothPegelDb"] = json!(-12.0);
        m["masterEq"] = json!([0.5, 0.5, 0.5]);
        m["masterIsolator"] = json!(true);
        m["masterFilter"] = json!(0.0);
        m["masterGuete"] = json!(0.707);
        m["masterFilterTyp"] = json!("sweep");
        m["limiter"] = json!(2);
        m["masterModus"] = json!("transparent");
        m["masterDriveDb"] = json!(0.0);
        m["masterQualitaet"] = json!("standard");
        m["boostDb"] = json!(vec![6.0; 16]);
        m["cutDb"] = json!(vec![-26.0; 16]);
        m["filterTyp"] = json!(vec!["sweep"; 16]);
        m["eqTrennung"] = json!(vec![[250.0, 2500.0]; 16]);
        bild.status["audio"]["monoVorschau"] = json!(false);
        bild
    }

    /// Die Engine in Klein für die Befehle dieses Moduls.
    pub(crate) fn pult_wirkung(typ: &str, f: &Value, bild: &mut Bild) {
        let i = f["deck"]
            .as_str()
            .and_then(crate::ws::deck_index)
            .unwrap_or(0);
        let Some(m) = bild.mischung.as_mut() else {
            return;
        };
        match typ {
            "setCueMix" => m["cueMix"] = f["wert"].clone(),
            "setCuePegel" => m["cuePegelDb"] = f["gainDb"].clone(),
            "setBoothPegel" => m["boothPegelDb"] = f["gainDb"].clone(),
            "setMonoVorschau" => bild.status["audio"]["monoVorschau"] = f["an"].clone(),
            "setMasterEq" => {
                let b = match f["band"].as_str() {
                    Some("low") => 0,
                    Some("mid") => 1,
                    _ => 2,
                };
                m["masterEq"][b] = f["wert"].clone();
                m["masterIsolator"] = f["isolator"].clone();
            }
            "setMasterFilter" => {
                m["masterFilter"] = f["stellung"].clone();
                m["masterGuete"] = f["guete"].clone();
                m["masterFilterTyp"] = f["typ"].clone();
            }
            "setLimiter" => m["limiter"] = f["stufe"].clone(),
            "setMasterAusgang" => {
                m["masterModus"] = f["modus"].clone();
                m["masterDriveDb"] = f["driveDb"].clone();
                m["masterQualitaet"] = f["qualitaet"].clone();
            }
            "setXfadeSeite" => m["xfadeSeite"][i] = f["seite"].clone(),
            "setFilterTyp" => m["filterTyp"][i] = f["typ"].clone(),
            "setFilter" => m["guete"][i] = f["guete"].clone(),
            "setEqKennlinie" => {
                m["boostDb"][i] = f["boostDb"].clone();
                m["cutDb"][i] = f["cutDb"].clone();
            }
            "setEqTrennung" => m["eqTrennung"][i] = json!([f["tiefHz"], f["hochHz"]]),
            "setEq" => m["isolator"][i] = f["isolator"].clone(),
            "setCrossfader" => {
                m["kurve"] = f["kurve"].clone();
                m["hamster"] = f["hamster"].clone();
                m["cutIn"] = f["cutIn"].clone();
            }
            "setKanaele" => m["aktiveKanaele"] = f["anzahl"].clone(),
            "deckInhalt" => {
                if let Some(d) = bild.status["decks"].get_mut(i) {
                    d["inhalt"] = f["inhalt"].clone();
                }
            }
            _ => {}
        }
    }

    fn mit(bild: Bild) -> (Dienst, Arc<Puppenleitung>) {
        mit_rechten(bild, alle_rechte())
    }

    fn mit_rechten(bild: Bild, rechte: Rechte) -> (Dienst, Arc<Puppenleitung>) {
        let leitung = Arc::new(Puppenleitung::neu(bild));
        leitung.wirkt(pult_wirkung);
        (dienst_mit_leitung(Arc::clone(&leitung), rechte), leitung)
    }

    fn arten(leitung: &Puppenleitung) -> Vec<String> {
        leitung.gesendet().into_iter().map(|(a, _)| a).collect()
    }

    #[test]
    fn mcp_pult_die_drei_mixerwerkzeuge_brauchen_spielen_und_senden_sonst_nichts() {
        let (dienst, leitung) = mit_rechten(pult_bild(2), rechte_ohne(Recht::Spielen));
        for (name, args) in [
            ("monitor_setzen", json!({ "cueMix": 0.2 })),
            ("master_kette", json!({ "limiterStufe": 3 })),
            ("pult_einrichten", json!({ "kanalzahl": 4 })),
        ] {
            let (z, fehler) = rufe(&dienst, name, args);
            assert!(fehler, "{name}: {z}");
            assert_eq!(z["status"], "recht_fehlt", "{z}");
            assert_eq!(z["recht"], "spielen", "{z}");
        }
        assert!(leitung.gesendet().is_empty());
    }

    #[test]
    fn mcp_pult_monitor_sendet_die_vier_befehle_und_meldet_den_spiegel() {
        let (dienst, leitung) = mit(pult_bild(2));
        let (z, fehler) = rufe(
            &dienst,
            "monitor_setzen",
            json!({ "cueMix": 0.25, "kopfhoererDb": -9, "boothDb": -20, "mono": true }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(
            arten(&leitung),
            [
                "setCueMix",
                "setCuePegel",
                "setBoothPegel",
                "setMonoVorschau"
            ]
        );
        let gesendet = leitung.gesendet();
        assert_eq!(gesendet[0].1, json!({ "wert": 0.25 }));
        assert_eq!(gesendet[1].1, json!({ "gainDb": -9.0 }));
        assert_eq!(gesendet[2].1, json!({ "gainDb": -20.0 }));
        assert_eq!(gesendet[3].1, json!({ "an": true }));
        assert_eq!(z["gemeldet"]["kopfhoererDb"], -9.0, "{z}");
        assert_eq!(z["gemeldet"]["mono"], true, "{z}");
        assert!(z.get("abweichungen").is_none(), "{z}");
    }

    #[test]
    fn mcp_pult_monitor_hebt_nur_bis_minus_sechs_und_senkt_immer() {
        // Stand -12 dB: -6 geht (die Grenze), -3 nicht.
        let (dienst, leitung) = mit(pult_bild(2));
        for feld in ["kopfhoererDb", "boothDb"] {
            let (z, fehler) = rufe(&dienst, "monitor_setzen", json!({ feld: -3 }));
            assert!(fehler, "{feld}: {z}");
            assert_eq!(z["status"], "ungueltig", "{z}");
        }
        assert!(leitung.gesendet().is_empty(), "nichts geht hinaus");
        let text = rufe_text(&dienst, "monitor_setzen", json!({ "kopfhoererDb": -3 }));
        assert!(
            text.contains("heben höchstens bis -6") && text.contains("Gesendet wurde nichts"),
            "{text}"
        );
        let (z, fehler) = rufe(&dienst, "monitor_setzen", json!({ "kopfhoererDb": -6 }));
        assert!(!fehler, "{z}");
        let mut laut = pult_bild(2);
        laut.mischung.as_mut().unwrap()["cuePegelDb"] = json!(-2.0);
        let (dienst, leitung) = mit(laut);
        let (z, fehler) = rufe(&dienst, "monitor_setzen", json!({ "kopfhoererDb": -3 }));
        assert!(!fehler, "{z}");
        assert_eq!(arten(&leitung), ["setCuePegel"]);
        // ... aber nicht auf -1 heben.
        let (z, fehler) = rufe(&dienst, "monitor_setzen", json!({ "kopfhoererDb": -1 }));
        assert!(fehler, "{z}");
    }

    #[test]
    fn mcp_pult_monitor_lehnt_fremdes_und_leeres_ab() {
        let (dienst, leitung) = mit(pult_bild(2));
        for args in [
            json!({}),
            json!({ "lautstaerke": 1 }),
            json!({ "cueMix": 1.5 }),
            json!({ "mono": "ja" }),
        ] {
            let (z, fehler) = rufe(&dienst, "monitor_setzen", args.clone());
            assert!(fehler, "{args}: {z}");
        }
        assert!(leitung.gesendet().is_empty());
    }

    #[test]
    fn mcp_pult_master_isolator_senkt_nur_ab_und_filter_endet_bei_guete_zwei() {
        let (dienst, leitung) = mit(pult_bild(2));
        for args in [
            json!({ "isolator": { "tief": 0.6 } }),
            json!({ "filter": { "guete": 3.0 } }),
            json!({ "ausgang": { "modus": "clipper", "driveDb": 12 } }),
            json!({ "ausgang": { "modus": "legacy" } }),
            json!({ "limiterStufe": 1 }),
        ] {
            let (z, fehler) = rufe(&dienst, "master_kette", args.clone());
            assert!(fehler, "{args}: {z}");
            assert_eq!(z["status"], "ungueltig", "{z}");
        }
        assert!(leitung.gesendet().is_empty(), "nichts geht hinaus");
        // Der Satz nennt das Werkzeug mit der Nachfrage.
        let text = rufe_text(&dienst, "master_kette", json!({ "limiterStufe": 1 }));
        assert!(
            text.contains("ueberschreiben") && text.contains("masterSchutz"),
            "{text}"
        );
        // Kontrolle: Dieselben Regler in den Grenzen gehen hinaus.
        let (z, fehler) = rufe(
            &dienst,
            "master_kette",
            json!({
                "isolator": { "tief": 0.2, "kill": false },
                "filter": { "stellung": -0.3, "guete": 2.0, "typ": "lp" },
                "limiterStufe": 4,
                "ausgang": { "modus": "clipper", "driveDb": 6, "qualitaet": "oversampled4x" },
                "spitzenZurueck": true
            }),
        );
        assert!(!fehler, "{z}");
        let gesendet = leitung.gesendet();
        // kill genannt: alle drei Bänder reisen mit, tief mit dem neuen Wert.
        assert_eq!(
            gesendet[0],
            (
                "setMasterEq".to_string(),
                json!({ "band": "low", "wert": 0.2, "isolator": false })
            )
        );
        assert_eq!(gesendet[1].1["wert"], 0.5);
        assert_eq!(
            gesendet[3],
            (
                "setMasterFilter".to_string(),
                json!({ "stellung": -0.3, "guete": 2.0, "typ": "lp" })
            )
        );
        assert_eq!(
            gesendet[4],
            ("setLimiter".to_string(), json!({ "stufe": 4 }))
        );
        assert_eq!(
            gesendet[5],
            (
                "setMasterAusgang".to_string(),
                json!({ "modus": "clipper", "driveDb": 6.0, "qualitaet": "oversampled4x" })
            )
        );
        assert_eq!(gesendet[6].0, "resetPeaks");
        assert_eq!(z["gemeldet"]["limiterStufe"], 4, "{z}");
        assert!(z.get("abweichungen").is_none(), "{z}");
    }

    #[test]
    fn mcp_pult_master_ein_schlafender_drive_wird_mit_dem_moduswechsel_nicht_wach() {
        let mut bild = pult_bild(2);
        bild.mischung.as_mut().unwrap()["masterDriveDb"] = json!(12.0);
        let (dienst, leitung) = mit(bild);
        let (z, fehler) = rufe(
            &dienst,
            "master_kette",
            json!({ "ausgang": { "modus": "saturator" } }),
        );
        assert!(fehler, "{z}");
        assert!(leitung.gesendet().is_empty());
        // Mit genanntem Drive in der Grenze geht es.
        let (z, fehler) = rufe(
            &dienst,
            "master_kette",
            json!({ "ausgang": { "modus": "saturator", "driveDb": 3 } }),
        );
        assert!(!fehler, "{z}");
    }

    #[test]
    fn mcp_pult_einrichten_sendet_je_regler_den_befehl_des_protokolls() {
        let mut bild = pult_bild(2);
        lade_deck(&mut bild, 0, "eins.wav", false);
        bild.tracks[0] = Some(json!({ "generation": 9, "name": "eins.wav" }));
        let (dienst, leitung) = mit(bild);
        let (z, fehler) = rufe(
            &dienst,
            "pult_einrichten",
            json!({
                "kanalzahl": 4,
                "crossfaderForm": { "kurve": "cut", "cutIn": [0.1, 0.2], "hamster": true },
                "kanaele": {
                    "a": {
                        "seite": "b", "filterTyp": "hp", "guete": 1.5,
                        "kennlinie": { "boostDb": 3, "cutDb": -40 },
                        "trennung": { "tiefHz": 200 },
                        "isolator": false,
                        "raster": { "bpm": 128, "ankerS": 0.25 }
                    },
                    "c": { "seite": "a", "inhalt": "sequenzer" }
                }
            }),
        );
        assert!(!fehler, "{z}");
        let gesendet = leitung.gesendet();
        let finde = |art: &str| -> Value {
            gesendet
                .iter()
                .find(|(a, _)| a == art)
                .map(|(_, f)| f.clone())
                .unwrap_or_else(|| panic!("{art} fehlt: {gesendet:?}"))
        };
        assert_eq!(gesendet[0], ("setKanaele".into(), json!({ "anzahl": 4 })));
        assert_eq!(
            finde("setCrossfader"),
            json!({ "position": 0.0, "kurve": "cut", "cutIn": [0.1, 0.2], "hamster": true })
        );
        assert_eq!(finde("setXfadeSeite"), json!({ "deck": "a", "seite": "b" }));
        assert_eq!(finde("setFilterTyp"), json!({ "deck": "a", "typ": "hp" }));
        assert_eq!(
            finde("setFilter"),
            json!({ "deck": "a", "stellung": 0.0, "guete": 1.5 })
        );
        assert_eq!(
            finde("setEqKennlinie"),
            json!({ "deck": "a", "boostDb": 3.0, "cutDb": -40.0 })
        );
        assert_eq!(
            finde("setEqTrennung"),
            json!({ "deck": "a", "tiefHz": 200.0, "hochHz": 2500.0 })
        );
        assert_eq!(
            finde("setEq"),
            json!({ "deck": "a", "band": "low", "wert": 0.5, "isolator": false })
        );
        assert_eq!(
            finde("setDeckTempo"),
            json!({
                "deck": "a", "quelleVersion": 9, "bpm": 128.0, "anchorS": 0.25, "art": "manuell"
            })
        );
        assert_eq!(
            finde("deckInhalt"),
            json!({ "deck": "c", "inhalt": "sequenzer" })
        );
        assert_eq!(z["gemeldet"]["a.seite"], "b", "{z}");
        assert_eq!(z["gemeldet"]["kanalzahl"], 4, "{z}");
    }

    #[test]
    fn mcp_pult_einrichten_grenzen_und_was_nur_mit_nachfrage_geht() {
        let mut bild = pult_bild(4);
        // Auf d liegt ein Track, c führt einen Sequenzer mit einem Muster, a ein
        // Raster von Hand.
        lade_deck(&mut bild, 3, "vier.wav", false);
        bild.status["decks"][2]["inhalt"] = json!("sequenzer");
        bild.status["decks"][2]["sequenzer"] =
            json!({ "belegungPlaetze": [5, 0, 0, 0, 0, 0, 0, 0] });
        lade_deck(&mut bild, 0, "eins.wav", false);
        bild.tracks[0] = Some(json!({
            "generation": 3, "tempoQuelle": { "art": "manuell", "bpm": 120.0, "anchorS": 0.0 }
        }));
        let (dienst, leitung) = mit(bild);
        for (args, wort) in [
            (json!({ "kanalzahl": 2 }), "kanalzahlVerringern"),
            (
                json!({ "kanaele": { "c": { "inhalt": "track" } } }),
                "deckSequenzerEntfernen",
            ),
            (
                json!({ "kanaele": { "a": { "raster": { "bpm": 130 } } } }),
                "deckRaster",
            ),
        ] {
            let text = rufe_text(&dienst, "pult_einrichten", args.clone());
            assert!(text.contains(wort), "{args}: {text}");
            let (z, fehler) = rufe(&dienst, "pult_einrichten", args);
            assert!(fehler, "{z}");
        }
        for args in [
            json!({ "kanaele": { "a": { "guete": 3.5 } } }),
            json!({ "kanaele": { "a": { "kennlinie": { "boostDb": 12 } } } }),
            json!({ "kanaele": { "f": { "seite": "a" } } }),
            json!({ "kanaele": { "a": { "seite": "links" } } }),
            json!({ "kanalzahl": 17 }),
            json!({ "kanaele": { "a": {} } }),
        ] {
            let (z, fehler) = rufe(&dienst, "pult_einrichten", args.clone());
            assert!(fehler, "{args}: {z}");
        }
        assert!(leitung.gesendet().is_empty(), "nichts geht hinaus");
        // Das Tempo aus einem übergebenen Projekt ist keine Hand: ersetzen und
        // zurück zur Analyse gehen ohne Nachfrage.
        for bpm in [json!(130.0), Value::Null] {
            let mut bild = pult_bild(4);
            lade_deck(&mut bild, 0, "eins.wav", false);
            bild.tracks[0] = Some(json!({
                "generation": 3, "tempoQuelle": { "art": "projekt", "bpm": 120.0, "anchorS": 0.0 }
            }));
            let (dienst, leitung) = mit(bild);
            let args = json!({ "kanaele": { "a": { "raster": { "bpm": bpm } } } });
            let (z, fehler) = rufe(&dienst, "pult_einrichten", args);
            assert!(!fehler, "{z}");
            assert_eq!(arten(&leitung), ["setDeckTempo"]);
        }
        // Kontrolle: Weniger Kanäle geht, wenn der wegfallende leer ist.
        let (dienst, leitung) = mit(pult_bild(4));
        let (z, fehler) = rufe(&dienst, "pult_einrichten", json!({ "kanalzahl": 2 }));
        assert!(!fehler, "{z}");
        assert_eq!(arten(&leitung), ["setKanaele"]);
    }
}
