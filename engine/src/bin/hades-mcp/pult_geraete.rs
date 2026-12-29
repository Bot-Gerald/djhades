//! Geräte und System und die fertige Aufnahme.
//!
//! `geraete_system` verlangt das Recht `system`.
//!
//! Was hier nicht geht: das Ausgabe-, Kopfhörer- oder Booth-Gerät umstellen,
//! das Mikrofon auf Anlage oder Kopfhörer legen, ein gesichertes Pult laden oder
//! überschreiben, die Engine beenden.
//!
//! Die Aufnahme, fertig gemacht — drei Aktionen, die das Werkzeug `aufnahme`
//! dazubekommt (der Haken steht in `aufnahme.rs`): `inBibliothek` (genau die
//! gewählte fertige Aufnahmedatei einlesen), `aufDeck` (eine Aufnahme auf ein Deck
//! legen) und `autoStart`: ein Job, der die Aufnahme startet, sobald das erste Deck
//! spielt. In der Oberfläche ist das ein Schalter ohne Befehl; der Adapter baut ihn
//! aus dem Statusstrom.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::aufnahme::{Eigene, dateien, laufend, name_pruefen};
use crate::aufnahme_wahl::{Wahl, waehle};
use crate::live::{Antwort, bool_arg, deck_arg, im_bereich, kanal_aktiv, zahl_arg};
use crate::pult_bibliothek::pflicht_text;
use crate::pult_mixer::{Plan, heben_grenze, nur_felder, spiegel_f, wort_arg};
use crate::ws::Bild;
use crate::zustand::{bereinige, runde};
use crate::{Dienst, Jobstand, Recht, name_taugt, schloss, text_von};

/// Der Testton geht an EQ, Fader und Crossfader vorbei in die Summe: Für den
/// Agenten endet er hier (die Engine liesse 0 dB zu).
pub const TESTTON_MAX_DB: f64 = -18.0;
/// Das Mithören des Mikrofons: heben höchstens bis hier, senken immer.
pub const MITHOEREN_HEBEN_MAX_DB: f64 = -6.0;

const AKTIONEN: [&str; 9] = [
    "lesen",
    "mikrofon",
    "mikrofonPegel",
    "mithoerenAus",
    "ordnerEinlesen",
    "pultListe",
    "pultSichern",
    "testton",
    "messfensterZurueck",
];
const FELDER: [&str; 7] = ["aktion", "geraet", "db", "pfad", "name", "an", "hz"];

pub fn schema_geraete() -> Value {
    json!({
        "type": "object",
        "properties": {
            "aktion": {
                "type": "string",
                "enum": AKTIONEN,
                "description": "lesen: Ausgabe, Kopfhörer, Booth, Mikrofon mit Gerät, Weg, \
                                Latenz und Absage, die Listen der Ausgabe- und Eingabegeräte \
                                und was fehlt. mikrofon: das Eingabegerät wählen (geraet: Name \
                                aus eingaenge, null schaltet den Eingang ab). mikrofonPegel: \
                                den Pegel des Mithörens (db, -60 bis 0; heben nur bis -6). \
                                mithoerenAus: das Mikrofon aus Anlage und Kopfhörer nehmen. \
                                ordnerEinlesen: einen Ordner samt Unterordnern oder genau eine \
                                Audiodatei in die Bibliothek lesen (pfad). pultListe: die gesicherten Pulte \
                                und das Startpult (null: keins). \
                                pultSichern: Mischung, Inserts, Master-Effekt und Key-Lock \
                                unter einem NEUEN name sichern, nicht unter dem des Startpults \
                                (das geht nur über ueberschreiben). testton: an oder aus, mit hz \
                                (20 bis 20000) und db (-60 bis -18). messfensterZurueck: die \
                                Zähler in zustand (bereich gesundheit) neu beginnen."
            },
            "geraet": { "type": ["string", "null"] },
            "db": { "type": "number" },
            "pfad": { "type": "string" },
            "name": { "type": "string" },
            "an": { "type": "boolean" },
            "hz": { "type": "number" }
        },
        "required": ["aktion"]
    })
}

/// Ein Eintrag einer Geräteliste, wie ein Modell ihn braucht.
fn geraet_kurz(e: &Value) -> Value {
    let mut o = Map::new();
    o.insert(
        "name".into(),
        json!(bereinige(e["name"].as_str().unwrap_or(""), 80)),
    );
    if e["standard"] == true {
        o.insert("standard".into(), json!(true));
    }
    for feld in ["kanaele", "abtastrate"] {
        if let Some(w) = e.get(feld).filter(|w| w.is_number()) {
            o.insert(feld.into(), w.clone());
        }
    }
    if e["nutzbar"] == false {
        o.insert("nutzbar".into(), json!(false));
    }
    Value::Object(o)
}

/// Nur die Felder, die gesetzt sind.
fn ohne_leere(paare: Vec<(&str, Option<Value>)>) -> Value {
    let mut o = Map::new();
    for (name, wert) in paare {
        if let Some(w) = wert.filter(|w| !w.is_null()) {
            o.insert(name.to_string(), w);
        }
    }
    Value::Object(o)
}

/// Das Bild der Geräte aus einer Antwort `einstellungen` und dem Statusbericht.
pub(crate) fn geraete_bild(e: &Value, bild: &Bild) -> Value {
    let hol = |feld: &str| e.get(feld).cloned();
    let text = |feld: &str| {
        e.get(feld)
            .and_then(Value::as_str)
            .map(|t| json!(bereinige(t, 160)))
    };
    let liste = |feld: &str| -> (Vec<Value>, bool) {
        let alle = e
            .get(feld)
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        (
            alle.iter().take(24).map(geraet_kurz).collect(),
            alle.len() > 24,
        )
    };
    let audio = &bild.status["audio"];
    let mic = &bild.status["mic"];
    let mut fehlt: Vec<String> = Vec::new();
    // Der Grund vom Verbinden gilt nur, solange der Bericht keine Ausgabe nennt.
    if let Some(grund) = &bild.hello.audio_fehler
        && !audio.is_object()
    {
        fehlt.push(format!("Ausgabe: {}", bereinige(grund, 200)));
    }
    if e["wunschErfuellt"] == false {
        fehlt.push(
            "Ausgabe: Es läuft ein anderes Gerät als das gewünschte (gewuenscht ist nicht aktiv)."
                .into(),
        );
    }
    for (wort, weg, fehler) in [
        ("Kopfhörer", "cueWeg", "cueFehler"),
        ("Booth", "boothWeg", "boothFehler"),
    ] {
        match e.get(fehler).and_then(Value::as_str) {
            Some(grund) => fehlt.push(format!("{wort}: {}", bereinige(grund, 200))),
            None if e.get(weg).and_then(Value::as_str) == Some("aus") => {
                fehlt.push(format!("{wort}: kein Gerät gewählt, der Weg ist aus."));
            }
            None => {}
        }
    }
    match e.get("micFehler").and_then(Value::as_str) {
        Some(grund) => fehlt.push(format!("Mikrofon: {}", bereinige(grund, 200))),
        None if e.get("micAktiv").is_none_or(Value::is_null) => {
            fehlt.push("Mikrofon: kein Eingang gewählt.".into());
        }
        None => {}
    }
    let (geraete, mehr_aus) = liste("geraete");
    let (eingaenge, mehr_ein) = liste("micGeraete");
    let mut aus = json!({
        "ausgabe": ohne_leere(vec![
            ("aktiv", text("aktiv")),
            ("gewuenscht", text("gewuenscht")),
            ("kanaele", hol("geraeteKanaele")),
            ("abtastrate", audio.get("abtastrate").cloned()),
            ("latenzMs", audio.get("ausgabelatenzMs").and_then(Value::as_f64).map(|x| json!(runde(x, 1)))),
        ]),
        "kopfhoerer": ohne_leere(vec![
            ("aktiv", text("cueAktiv")),
            ("gewuenscht", text("cueGewuenscht")),
            ("weg", hol("cueWeg")),
            ("latenzMs", e.get("cueLatenzMs").and_then(Value::as_f64).filter(|x| *x > 0.0).map(|x| json!(runde(x, 1)))),
        ]),
        "booth": ohne_leere(vec![
            ("aktiv", text("boothAktiv")),
            ("gewuenscht", text("boothGewuenscht")),
            ("weg", hol("boothWeg")),
            ("latenzMs", e.get("boothLatenzMs").and_then(Value::as_f64).filter(|x| *x > 0.0).map(|x| json!(runde(x, 1)))),
        ]),
        "mikrofon": ohne_leere(vec![
            ("aktiv", text("micAktiv")),
            ("gewuenscht", text("micGewuenscht")),
            ("rate", hol("micRate").filter(|r| r.as_u64() != Some(0))),
            ("kanaele", hol("micKanaele").filter(|r| r.as_u64() != Some(0))),
            ("mithoerenAnlage", mic.get("mithoerenAnlage").filter(|w| **w == true).cloned()),
            ("mithoerenKopfhoerer", mic.get("mithoerenKopfhoerer").filter(|w| **w == true).cloned()),
            ("mithoerenDb", mic.get("mithoerenDb").and_then(Value::as_f64).map(|x| json!(runde(x, 1)))),
        ]),
        "geraete": geraete,
        "eingaenge": eingaenge,
    });
    if !fehlt.is_empty() {
        aus["fehlt"] = json!(fehlt);
    }
    if mehr_aus || mehr_ein {
        aus["gekuerzt"] = json!(true);
    }
    if audio["tonAn"] == true {
        aus["testtonAn"] = json!(true);
    }
    aus
}

/// Der Eintrag einer Geräteliste zu einem Namen: (Name der Engine, endpunktId).
pub(crate) fn geraet_finden(
    e: &Value,
    liste: &str,
    name: &str,
) -> Result<(String, Option<String>), String> {
    let alle = e
        .get(liste)
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice);
    match alle.iter().find(|g| g["name"].as_str() == Some(name)) {
        Some(g) if g["nutzbar"] == false => Err(format!(
            "Das Gerät {name:?} steht in der Liste, ist für die Engine aber nicht nutzbar."
        )),
        Some(g) => Ok((
            name.to_string(),
            g.get("endpunktId")
                .and_then(Value::as_str)
                .map(str::to_string),
        )),
        None => {
            let namen: Vec<String> = alle
                .iter()
                .filter_map(|g| g["name"].as_str())
                .take(12)
                .map(|n| format!("{:?}", bereinige(n, 60)))
                .collect();
            Err(format!(
                "Ein Gerät {name:?} gibt es nicht. Zur Wahl stehen: {}.",
                if namen.is_empty() {
                    "keine".to_string()
                } else {
                    namen.join(", ")
                }
            ))
        }
    }
}

impl Dienst {
    /// Die frische Antwort `einstellungen` samt Gerätelisten.
    pub(crate) fn einstellungen_holen(&self) -> Result<Value, Value> {
        match self.sende_erwartet(
            "getSettings",
            json!({}),
            &["einstellungen", "error"],
            Duration::from_secs(8),
        ) {
            Ok(Antwort::Ok(e)) => Ok(e),
            Ok(Antwort::Absage { satz, .. }) => Err(self.live_fehler(&satz, "abgelehnt")),
            Err(fehler) => Err(self.leitung_fehler(&fehler)),
        }
    }

    /// Die Antwort `pultListe` der Engine: die gesicherten Pulte und das Startpult. Zwei Nutzer — die Liste in
    /// `geraete_system` und das `vorher` der Aktion `startpult` von `ueberschreiben`.
    pub(crate) fn pultliste_holen(&self) -> Result<Value, Value> {
        match self.sende_erwartet(
            "pultListe",
            json!({}),
            &["pultListe", "error"],
            Duration::from_secs(5),
        ) {
            Ok(Antwort::Ok(e)) => Ok(e),
            Ok(Antwort::Absage { satz, .. }) => Err(self.live_fehler(&satz, "abgelehnt")),
            Err(fehler) => Err(self.leitung_fehler(&fehler)),
        }
    }

    /// Ein Befehl, der mit `ok` oder einer Absage endet.
    pub(crate) fn pult_befehl(
        &self,
        typ: &str,
        felder: Value,
        frist: Duration,
    ) -> Result<Value, Value> {
        match self.sende_erwartet(typ, felder, &["ok", "einstellungen", "error"], frist) {
            Ok(Antwort::Ok(e)) => Ok(e),
            Ok(Antwort::Absage { satz, .. }) => Err(self.live_fehler(&satz, "abgelehnt")),
            Err(fehler) => Err(self.leitung_fehler(&fehler)),
        }
    }

    pub(crate) fn geraete_system(&self, args: &Value) -> Value {
        match self.geraete_ausfuehren(args) {
            Ok(mehr) => self.werkzeug_ok("", None, "ok", mehr),
            Err(fehler) => fehler,
        }
    }

    fn geraete_ausfuehren(&self, args: &Value) -> Result<Value, Value> {
        let ungueltig = |satz: String| self.live_fehler(&satz, "ungueltig");
        let Some(objekt) = args.as_object() else {
            return Err(ungueltig("geraete_system erwartet ein Objekt.".into()));
        };
        nur_felder(objekt, &FELDER, "geraete_system").map_err(ungueltig)?;
        let aktion = wort_arg(args, "aktion", &AKTIONEN)
            .map_err(ungueltig)?
            .ok_or_else(|| {
                ungueltig(format!(
                    "geraete_system braucht aktion: {}.",
                    AKTIONEN.join(", ")
                ))
            })?;
        let kurz = Duration::from_secs(5);
        match aktion.as_str() {
            "lesen" => {
                let e = self.einstellungen_holen()?;
                let bild = self.leitung_bild()?;
                Ok(geraete_bild(&e, &bild))
            }
            "mikrofon" => {
                let bild = self.leitung_bild()?;
                if laufend(&bild).is_some() {
                    return Err(self.live_fehler(
                        "Es läuft eine Aufnahme: Ein Wechsel des Mikrofons risse ihre \
                         Mikrofonspur ab. Erst die Aufnahme beenden. Gesendet wurde nichts.",
                        "aufnahme_laeuft",
                    ));
                }
                let e = self.einstellungen_holen()?;
                let vorher = e.get("micAktiv").cloned().unwrap_or(Value::Null);
                let felder = match args.get("geraet") {
                    Some(Value::Null) => json!({ "geraet": null }),
                    Some(Value::String(name)) if !name.is_empty() => {
                        let (name, endpunkt) =
                            geraet_finden(&e, "micGeraete", name).map_err(ungueltig)?;
                        let mut f = json!({ "geraet": name });
                        if let Some(id) = endpunkt {
                            f["endpunktId"] = json!(id);
                        }
                        f
                    }
                    _ => {
                        return Err(ungueltig(
                            "mikrofon braucht geraet: den Namen aus eingaenge oder null.".into(),
                        ));
                    }
                };
                self.pult_befehl("setMicDevice", felder, Duration::from_secs(20))?;
                let danach = self.einstellungen_holen()?;
                Ok(json!({
                    "aktion": aktion,
                    "vorher": vorher,
                    "mikrofon": geraete_bild(&danach, &self.leitung_bild()?)["mikrofon"],
                }))
            }
            "mikrofonPegel" => {
                let bild = self.leitung_bild()?;
                let db = zahl_arg(args, "db")
                    .map_err(ungueltig)?
                    .ok_or_else(|| ungueltig("mikrofonPegel braucht db.".into()))?;
                let db = im_bereich("Mithör-Pegel", db, -60.0, 0.0, " dB").map_err(ungueltig)?;
                let stand = bild
                    .status
                    .pointer("/mic/mithoerenDb")
                    .and_then(Value::as_f64);
                let db = heben_grenze("Mithör-Pegel", db, stand, MITHOEREN_HEBEN_MAX_DB, " dB")
                    .map_err(ungueltig)?;
                self.pult_befehl("setMicGain", json!({ "gainDb": db }), kurz)?;
                Ok(json!({ "aktion": aktion, "db": db, "vorherDb": stand.map(|s| runde(s, 1)) }))
            }
            "mithoerenAus" => {
                self.pult_befehl(
                    "setMicMonitor",
                    json!({ "anlage": false, "kopfhoerer": false }),
                    kurz,
                )?;
                Ok(
                    json!({ "aktion": aktion, "mithoerenAnlage": false, "mithoerenKopfhoerer": false }),
                )
            }
            "ordnerEinlesen" => {
                let pfad = pflicht_text(args, "pfad", &aktion).map_err(ungueltig)?;
                let e = match self.sende_erwartet(
                    "libScan",
                    json!({ "pfad": pfad }),
                    &["bibliothek", "error"],
                    Duration::from_secs(300),
                ) {
                    Ok(Antwort::Ok(e)) => e,
                    Ok(Antwort::Absage { satz, .. }) => {
                        return Err(self.live_fehler(&satz, "abgelehnt"));
                    }
                    Err(fehler) => return Err(self.leitung_fehler(&fehler)),
                };
                Ok(einlese_antwort(&aktion, &pfad, &e))
            }
            "pultListe" => {
                let e = self.pultliste_holen()?;
                let namen: Vec<Value> = e["namen"]
                    .as_array()
                    .map(|n| {
                        n.iter()
                            .filter_map(Value::as_str)
                            .take(60)
                            .map(|x| json!(bereinige(x, 64)))
                            .collect()
                    })
                    .unwrap_or_default();
                // Das Startpult reicht der Filter ausdrücklich durch; ohne Wahl steht hier null.
                let startpult = e["startpult"].as_str().map(|s| bereinige(s, 64));
                Ok(json!({ "aktion": aktion, "pulte": namen, "startpult": startpult }))
            }
            "pultSichern" => {
                let name = pflicht_text(args, "name", "pultSichern").map_err(ungueltig)?;
                if !name_taugt(&name) {
                    return Err(ungueltig(
                        "name besteht aus Buchstaben, Ziffern, Leerzeichen, _ und - und ist \
                         höchstens 64 Zeichen lang."
                            .into(),
                    ));
                }
                // Verglichen wird, wie die Engine einen Namen auflöst: ohne Leerraum am Rand und ohne Rücksicht auf
                // Groß- und Kleinschreibung. Die Engine selbst sperrt das nicht.
                let liste = self.pultliste_holen()?;
                if let Some(start) = liste["startpult"].as_str()
                    && start.trim().to_lowercase() == name.trim().to_lowercase()
                {
                    return Err(self.live_fehler(
                        &format!(
                            "„{}“ ist das Startpult: Was unter diesem Namen liegt, lädt die Engine beim \
                             nächsten Start. Darunter sichert nur ueberschreiben (Aktion pultErsetzen), wo \
                             der Mensch gefragt wird. Gesendet wurde nichts.",
                            bereinige(start, 64)
                        ),
                        "startpult_belegt",
                    ));
                }
                // `ueberschreiben: false`: Einen vorhandenen Namen lehnt die Engine ab.
                match self.sende_erwartet(
                    "pultSichern",
                    json!({ "name": name, "ueberschreiben": false }),
                    &["ok", "error"],
                    kurz,
                ) {
                    Ok(Antwort::Ok(_)) => {
                        Ok(json!({ "aktion": aktion, "name": name, "gesichert": true }))
                    }
                    Ok(Antwort::Absage { satz, .. }) => Err(self.live_fehler(
                        &format!(
                            "{satz} Ein vorhandenes Pult ersetzt nur ueberschreiben (Aktion \
                             pultErsetzen), wo der Mensch gefragt wird."
                        ),
                        "abgelehnt",
                    )),
                    Err(fehler) => Err(self.leitung_fehler(&fehler)),
                }
            }
            "testton" => {
                let bild = self.leitung_bild()?;
                let an = bool_arg(args, "an")
                    .map_err(ungueltig)?
                    .ok_or_else(|| ungueltig("testton braucht an: true oder false.".into()))?;
                let mut plan = Plan::default();
                let mut echo = Map::new();
                let stand_db = spiegel_f(&bild, "/testGainDb");
                let db = match zahl_arg(args, "db").map_err(ungueltig)? {
                    Some(db) => {
                        let db = im_bereich("Testton", db, -60.0, 0.0, " dB").map_err(ungueltig)?;
                        if db > TESTTON_MAX_DB {
                            return Err(ungueltig(format!(
                                "Testton: {db} dB ist über der Grenze, die für dich gilt \
                                 (höchstens {TESTTON_MAX_DB} dB; er geht an Fader und Crossfader \
                                 vorbei in die Summe). Gesendet wurde nichts."
                            )));
                        }
                        Some(db)
                    }
                    // Einschalten mit einem Pegel, den niemand genannt hat: nur, wenn
                    // er schon in der Grenze steht - sonst wird er auf sie gesenkt.
                    None if an && stand_db.is_none_or(|s| s > TESTTON_MAX_DB) => {
                        plan.hinweise.push(format!(
                            "Der Pegel des Testtons stand über {TESTTON_MAX_DB} dB und ist auf \
                             {TESTTON_MAX_DB} dB gesenkt."
                        ));
                        Some(TESTTON_MAX_DB)
                    }
                    None => None,
                };
                if let Some(db) = db {
                    plan.setze("setGain", json!({ "gainDb": db }));
                    plan.erwarte("db", "m:/testGainDb", json!(db));
                    echo.insert("db".into(), json!(db));
                }
                if let Some(hz) = zahl_arg(args, "hz").map_err(ungueltig)? {
                    let hz = im_bereich("Testton", hz, 20.0, 20_000.0, " Hz").map_err(ungueltig)?;
                    plan.setze("setFreq", json!({ "hz": hz }));
                    plan.erwarte("hz", "m:/testHz", json!(hz));
                    echo.insert("hz".into(), json!(hz));
                }
                // Der Schalter zuletzt: Pegel und Frequenz stehen, bevor er klingt.
                plan.setze("testTon", json!({ "an": an }));
                plan.erwarte("an", "s:/audio/tonAn", json!(an));
                echo.insert("an".into(), json!(an));
                // Die fertige Antwort des Plans (auch im Erfolg) reist im Fehlerzweig.
                Err(self.pult_ausfuehren(&bild, plan, Value::Object(echo)))
            }
            // Die neunte und letzte Aktion: messfensterZurueck.
            _ => {
                self.pult_befehl("taktReset", json!({}), kurz)?;
                Ok(json!({
                    "aktion": aktion,
                    "hinweis": "Die Zähler des Takts beginnen neu; zustand (bereich gesundheit) \
                                zeigt, was ab jetzt geschieht."
                }))
            }
        }
    }
}

/// Was ein Einlesedurchlauf ergab, aus der Antwort `bibliothek`.
pub(crate) fn einlese_antwort(aktion: &str, pfad: &str, e: &Value) -> Value {
    let mut aus = json!({
        "aktion": aktion,
        "pfad": pfad,
        "gesamt": e.get("gesamt").cloned().unwrap_or(Value::Null),
    });
    if let Some(meldung) = e.get("meldung").and_then(Value::as_str) {
        aus["meldung"] = json!(bereinige(meldung, 240));
    }
    if e["meldungSchwer"] == true {
        aus["gescheitert"] = json!(true);
    }
    aus
}

// ── Die fertige Aufnahme ──────────────────────────────────────────────────

/// Die Aktionen, die das Werkzeug `aufnahme` dazubekommt.
pub const AUFNAHME_AKTIONEN: [&str; 3] = ["inBibliothek", "aufDeck", "autoStart"];
/// Wie lange `autoStart` höchstens auf das erste spielende Deck wartet.
const AUTO_WARTEN_MAX_S: f64 = 3600.0;

/// Was das Schema von `aufnahme` dazubekommt (`pult_schutz::werkzeugliste_ergaenzen`).
pub(crate) fn aufnahme_schema_zusatz() -> (Vec<&'static str>, Value, &'static str) {
    (
        AUFNAHME_AKTIONEN.to_vec(),
        json!({
            "deck": { "type": "string", "description": "aufDeck: das Deck (a bis p)." },
            "datei": {
                "type": "string",
                "description": "aufDeck/inBibliothek: die datei aus aufnahmen_finden mit Endung (Titel.wav trifft nur die WAV, nie die gleichnamige MP3) oder ihr voller pfad. Ein Name ohne Endung gilt nur, wenn ihn genau eine Datei trägt; sonst kommt mehrdeutig mit den kandidaten zurück. Ohne datei: aufDeck verwendet die zuletzt selbst gestartete und mit Aufnahme-ID/Pfad abgeschlossene Aufnahme dieser Sitzung; inBibliothek die neueste fertige Aufnahme des Ordners. Die Antwort nennt angefordert und aufgeloest (pfad, datei, endung, ueber)."
            },
            "wartenS": {
                "type": "number",
                "description": "autoStart: wie lange höchstens gewartet wird (Vorgabe 600 s)."
            }
        }),
        " Dazu: inBibliothek liest \
         genau die fertige Aufnahmedatei in die Bibliothek ein (datei, ohne: neueste); aufDeck legt eine fertige Aufnahme auf ein \
         Deck (deck, datei; braucht auch spielen; nicht auf ein spielendes Deck). datei mit \
         Endung trifft nur diesen Typ; ein Name, den mehrere Dateien tragen, wird als \
         mehrdeutig abgewiesen. autoStart \
         startet als Job die Aufnahme (name, quelle), sobald das erste Deck spielt - \
         job_abbrechen nimmt ihn zurück.",
    )
}

/// Ob irgendein Deck spielt.
fn ein_deck_spielt(bild: &Bild) -> bool {
    bild.status["decks"]
        .as_array()
        .is_some_and(|d| d.iter().any(|x| x["laeuft"] == true))
}

impl Dienst {
    /// `GET /aufnahmen`: der Ordner und seine Dateien, neueste zuerst.
    fn aufnahmen_holen(&self) -> Result<Value, Value> {
        let antwort = self
            .motor
            .hole("/aufnahmen")
            .map_err(|fehler| self.motor_fehler("", &fehler))?;
        if antwort.status != 200 {
            return Err(self.live_fehler(
                &format!(
                    "Die Engine gibt die Liste der Aufnahmen nicht her (Status {}).",
                    antwort.status
                ),
                "abgelehnt",
            ));
        }
        Ok(antwort.wert())
    }

    /// Die Aktionen von `aufnahme`, die dieses Modul trägt. `None`: nicht seine.
    pub(crate) fn pult_aufnahme(&self, args: &Value) -> Option<Value> {
        if let Some(eigene) = schloss(&self.pult_auto_aufnahme).take() {
            *schloss(&self.eigene_aufnahme) = Some(eigene);
        }
        let aktion = args.get("aktion").and_then(Value::as_str)?;
        if !AUFNAHME_AKTIONEN.contains(&aktion) {
            return None;
        }
        Some(match self.aufnahme_ablage(aktion, args) {
            Ok(mehr) => self.werkzeug_ok("", None, "ok", mehr),
            Err(fehler) => fehler,
        })
    }

    fn aufnahme_ablage(&self, aktion: &str, args: &Value) -> Result<Value, Value> {
        let ungueltig = |satz: String| self.live_fehler(&satz, "ungueltig");
        match aktion {
            "inBibliothek" => {
                let bild = self.leitung_bild()?;
                if laufend(&bild).is_some() {
                    return Err(self.live_fehler(
                        "Es läuft noch eine Aufnahme: Ihre Datei ist nicht fertig. Erst stopp, \
                         dann inBibliothek. Gesendet wurde nichts.",
                        "aufnahme_laeuft",
                    ));
                }
                let wert = self.aufnahmen_holen()?;
                let alle = wert["aufnahmen"].as_array().map_or(&[][..], Vec::as_slice);
                // Eine Regel für jeden Namen (`aufnahme_wahl.rs`): „Titel.wav“ ist nie
                // die gleichnamige MP3, und Mehrdeutiges wird abgewiesen.
                let wahl = match text_von(args, "datei") {
                    Some(name) => waehle(alle, &name, false).map_err(|f| self.wahl_absage(&f))?,
                    None => Wahl::neueste(alle).ok_or_else(|| {
                        self.live_fehler(
                            "Im Aufnahmeordner liegt keine fertige Aufnahme. Gesendet wurde \
                             nichts.",
                            "nicht_gefunden",
                        )
                    })?,
                };
                let pfad = wahl.datei.pfad.as_str();
                let e = match self.sende_erwartet(
                    "libScan",
                    json!({ "pfad": pfad }),
                    &["bibliothek", "error"],
                    Duration::from_secs(300),
                ) {
                    Ok(Antwort::Ok(e)) => e,
                    Ok(Antwort::Absage { satz, .. }) => {
                        return Err(self.live_fehler(&satz, "abgelehnt"));
                    }
                    Err(fehler) => return Err(self.leitung_fehler(&fehler)),
                };
                let mut aus = einlese_antwort(aktion, pfad, &e);
                if let Some(objekt) = aus.as_object_mut() {
                    wahl.einfuegen(objekt);
                }
                Ok(aus)
            }
            "aufDeck" => {
                if !self.rechte.hat(Recht::Spielen) {
                    return Err(crate::werkzeug_fehler(
                        "Diese Sitzung darf nicht spielen. aufDeck lädt einen Track auf ein \
                         Deck und braucht die Rechte aufnehmen und spielen.",
                        self.mit_kopf("", None, "recht_fehlt", json!({ "recht": "spielen" })),
                    ));
                }
                let (deck, index) = deck_arg(args, "deck").map_err(ungueltig)?;
                let bild = self.leitung_bild()?;
                kanal_aktiv(&bild, &deck, index).map_err(ungueltig)?;
                if bild.status["decks"][index]["laeuft"] == true {
                    return Err(self.live_fehler(
                        &format!(
                            "Deck {deck} spielt gerade: Eine Aufnahme darauf zu legen risse ab, \
                             was der Mensch hört. Erst pause oder ein anderes Deck. Gesendet \
                             wurde nichts."
                        ),
                        "deck_spielt",
                    ));
                }
                if laufend(&bild).is_some() && text_von(args, "datei").is_none() {
                    return Err(self.live_fehler(
                        "Es läuft noch eine Aufnahme; die neueste Datei ist nicht fertig. \
                         Nenne datei oder beende die Aufnahme. Gesendet wurde nichts.",
                        "aufnahme_laeuft",
                    ));
                }
                let wert = self.aufnahmen_holen()?;
                let alle = wert["aufnahmen"].as_array().map_or(&[][..], Vec::as_slice);
                let eigene_pfade = schloss(&self.jobs)
                    .get(crate::aufnahme::LETZTE_EIGENE_AUFNAHME)
                    .and_then(|j| j.ergebnis.as_ref())
                    .and_then(|v| v.get("pfade"))
                    .and_then(Value::as_array)
                    .cloned()
                    .unwrap_or_default();
                let wahl = match text_von(args, "datei") {
                    Some(name) => waehle(alle, &name, false).map_err(|f| self.wahl_absage(&f))?,
                    None => Wahl::eigene(alle, &eigene_pfade).ok_or_else(|| {
                        self.live_fehler(
                            "Keine durch eigenen Start und Abschluss belegte Aufnahme dieser \
                             Sitzung. Eine Datei aus aufnahmen_finden ausdrücklich als datei \
                             wählen. Gesendet wurde nichts.",
                            "nicht_gefunden",
                        )
                    })?,
                };
                // Der bekannte Weg samt Warten und Warnungen (live.rs).
                let mut antwort =
                    self.deck_laden(&json!({ "deck": deck, "pfad": wahl.datei.pfad }));
                wahl.eintragen(&mut antwort);
                Err(antwort)
            }
            _ => self.aufnahme_auto_start(args),
        }
    }

    fn aufnahme_auto_start(&self, args: &Value) -> Result<Value, Value> {
        let ungueltig = |satz: String| self.live_fehler(&satz, "ungueltig");
        let bild = self.leitung_bild()?;
        if laufend(&bild).is_some() {
            return Err(self.live_fehler(
                "Es läuft schon eine Aufnahme. Gesendet wurde nichts.",
                "aufnahme_laeuft",
            ));
        }
        let quelle = wort_arg(args, "quelle", &["master", "mikrofon", "beides"])
            .map_err(ungueltig)?
            .unwrap_or_else(|| "master".to_string());
        let name = match text_von(args, "name") {
            Some(roh) => name_pruefen(&roh).map_err(ungueltig)?,
            None => format!(
                "mcp-auto-{}",
                std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs())
            ),
        };
        let warten = zahl_arg(args, "wartenS")
            .map_err(ungueltig)?
            .map_or(Ok(600.0), |w| {
                im_bereich("wartenS", w, 1.0, AUTO_WARTEN_MAX_S, " s")
            })
            .map_err(ungueltig)?;
        let id = format!("job-{}", self.naechste_nummer());
        let abbruch = Arc::new(AtomicBool::new(false));
        schloss(&self.jobs).insert(id.clone(), Jobstand::neu("aufnahmeAutoStart", &name));
        schloss(&self.laufend).insert(id.clone(), Arc::clone(&abbruch));
        let leitung = Arc::clone(&self.leitung);
        let tafel = Arc::clone(&self.jobs);
        let laufliste = Arc::clone(&self.laufend);
        let ablage = Arc::clone(&self.pult_auto_aufnahme);
        let jobid = id.clone();
        let (jobname, jobquelle) = (name.clone(), quelle.clone());
        let gestartet = std::thread::Builder::new().name(id.clone()).spawn(move || {
            let beginn = Instant::now();
            let frist = Duration::from_secs_f64(warten);
            let ergebnis = loop {
                if abbruch.load(Ordering::SeqCst) {
                    break Err("abgebrochen, bevor ein Deck spielte".to_string());
                }
                if beginn.elapsed() > frist {
                    break Err(format!(
                        "In {warten} s hat kein Deck gespielt; nichts aufgenommen."
                    ));
                }
                match leitung.warte(&ein_deck_spielt, Duration::from_millis(500)) {
                    Ok(b) => {
                        break match leitung.befehl(
                            "recStart",
                            json!({ "name": jobname, "quelle": jobquelle }),
                            &["ok", "error"],
                            Duration::from_secs(5),
                        ) {
                            Ok(e) if e["type"] == "error" => Err(format!(
                                "Die Engine lehnt die Aufnahme ab: {}",
                                bereinige(e["message"].as_str().unwrap_or(""), 240)
                            )),
                            Ok(e) => {
                                let namen = dateien(&jobname, &jobquelle);
                                *schloss(&ablage) = Some(Eigene {
                                    aufnahme_id: e.get("aufnahmeId").and_then(Value::as_u64),
                                    quelle: jobquelle.clone(),
                                    dateien: namen.clone(),
                                    verbindung: b.verbindung,
                                    seit: Instant::now(),
                                    marken: 0,
                                });
                                Ok(json!({
                                    "gestartet": true,
                                    "aufnahmeId":e.get("aufnahmeId"),"pfade":e.get("pfade"),
                                    "dateien": namen,
                                    "nachS": runde(beginn.elapsed().as_secs_f64(), 1),
                                }))
                            }
                            Err(f) => Err(f.satz()),
                        };
                    }
                    // Alles andere (Verbindung weg) wartet eine Scheibe und versucht es wieder.
                    Err(_) => std::thread::sleep(Duration::from_millis(100)),
                }
            };
            schloss(&laufliste).remove(&jobid);
            let mut tafel = schloss(&tafel);
            let Some(stand) = tafel.get_mut(&jobid) else {
                return;
            };
            if stand.status == "laeuft" {
                match ergebnis {
                    Ok(wert) => {
                        stand.status = "fertig";
                        stand.ergebnis = Some(wert);
                    }
                    Err(grund) => {
                        stand.status = "gescheitert";
                        stand.grund = Some(grund);
                    }
                }
            }
        });
        if gestartet.is_err() {
            schloss(&self.laufend).remove(&id);
            if let Some(stand) = schloss(&self.jobs).get_mut(&id) {
                stand.status = "gescheitert";
                stand.grund = Some("Das Betriebssystem gab keinen Faden her.".into());
            }
        }
        Ok(json!({
            "aktion": "autoStart", "jobId": id, "name": name, "quelle": quelle, "wartenS": warten,
            "hinweis": "Die Aufnahme beginnt, sobald ein Deck spielt; job_status zeigt es, \
                        aufnahme mit stopp beendet sie, job_abbrechen nimmt das Warten zurück."
        }))
    }
}

// ── Proben ────────────────────────────────────────────────────────────────

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::Rechte;
    use crate::aufnahme_wahl::tests::{REIHENFOLGEN, rumpf as gleichnamige};
    use crate::pult_mixer::tests::{pult_bild, pult_wirkung};
    use crate::testhilfe::{
        Puppenleitung, Puppenmotor, alle_rechte, lade_deck, rechte_ohne, rufe, rufe_text,
    };

    pub(crate) fn einstellungen() -> Value {
        json!({
            "type": "einstellungen", "id": 1,
            "geraete": [
                { "name": "Lautsprecher (USB)", "endpunktId": "aus-1", "standard": true, "kanaele": 2, "abtastrate": 48000, "nutzbar": true },
                { "name": "Kopfhoerer (BT)", "endpunktId": "aus-2", "standard": false, "kanaele": 2, "abtastrate": 44100, "nutzbar": true }
            ],
            "aktiv": "Lautsprecher (USB)", "wunschErfuellt": true, "pufferHinweis": "fest",
            "cueWeg": "aus", "geraeteKanaele": 2, "cueLatenzMs": 0.0,
            "boothWeg": "aus", "boothLatenzMs": 0.0,
            "micGeraete": [
                { "name": "Mikrofon (USB)", "endpunktId": "ein-1", "standard": true, "kanaele": 1, "abtastrate": 48000, "nutzbar": true },
                { "name": "Kaputt", "standard": false, "nutzbar": false }
            ],
            "micRate": 0, "micKanaele": 0
        })
    }

    fn mit_motor(bild: Bild, rechte: Rechte) -> (Dienst, Arc<Puppenleitung>, Arc<Puppenmotor>) {
        let leitung = Arc::new(Puppenleitung::neu(bild));
        leitung.wirkt(|typ, f, bild| {
            pult_wirkung(typ, f, bild);
            match typ {
                "testTon" => bild.status["audio"]["tonAn"] = f["an"].clone(),
                "setGain" => bild.mischung.as_mut().unwrap()["testGainDb"] = f["gainDb"].clone(),
                "setFreq" => bild.mischung.as_mut().unwrap()["testHz"] = f["hz"].clone(),
                "recStart" => {
                    bild.status["audio"]["aufnahmeLaeuft"] = json!(true);
                    bild.status["audio"]["aufnahmeFrames"] = json!(48000);
                }
                _ => {}
            }
        });
        leitung.antwortet("getSettings", einstellungen());
        let motor = Arc::new(Puppenmotor::default());
        let dienst = Dienst::neu(motor.clone(), leitung.clone(), rechte, 4711);
        (dienst, leitung, motor)
    }

    fn mit(bild: Bild) -> (Dienst, Arc<Puppenleitung>) {
        let (d, l, _) = mit_motor(bild, alle_rechte());
        (d, l)
    }

    fn schreibend(leitung: &Puppenleitung) -> Vec<(String, Value)> {
        leitung
            .gesendet()
            .into_iter()
            .filter(|(a, _)| a != "getSettings")
            .collect()
    }

    #[test]
    fn mcp_pult_geraete_braucht_system_und_sendet_sonst_nichts() {
        let (dienst, leitung, _) = mit_motor(pult_bild(2), rechte_ohne(Recht::System));
        let (z, fehler) = rufe(&dienst, "geraete_system", json!({ "aktion": "lesen" }));
        assert!(fehler, "{z}");
        assert_eq!(z["status"], "recht_fehlt");
        assert_eq!(z["recht"], "system");
        assert!(leitung.gesendet().is_empty());
    }

    #[test]
    fn mcp_pult_geraete_lesen_nennt_wege_listen_und_was_fehlt() {
        let (dienst, _) = mit(pult_bild(2));
        let (z, fehler) = rufe(&dienst, "geraete_system", json!({ "aktion": "lesen" }));
        assert!(!fehler, "{z}");
        assert_eq!(z["ausgabe"]["aktiv"], "Lautsprecher (USB)");
        assert_eq!(z["kopfhoerer"]["weg"], "aus");
        assert_eq!(z["geraete"].as_array().unwrap().len(), 2);
        assert_eq!(z["geraete"][0]["standard"], true);
        assert!(
            z["geraete"][1].get("standard").is_none(),
            "nur wenn wahr: {z}"
        );
        assert_eq!(z["eingaenge"][1]["nutzbar"], false);
        let fehlt: Vec<&str> = z["fehlt"]
            .as_array()
            .unwrap()
            .iter()
            .filter_map(Value::as_str)
            .collect();
        assert!(
            fehlt.iter().any(|f| f.starts_with("Kopfhörer")),
            "{fehlt:?}"
        );
        assert!(fehlt.iter().any(|f| f.starts_with("Booth")), "{fehlt:?}");
        assert!(fehlt.iter().any(|f| f.starts_with("Mikrofon")), "{fehlt:?}");
    }

    #[test]
    fn mcp_pult_geraete_mikrofon_wird_gewaehlt_mit_namen_aus_der_liste() {
        let (dienst, leitung) = mit(pult_bild(2));
        let (z, fehler) = rufe(
            &dienst,
            "geraete_system",
            json!({ "aktion": "mikrofon", "geraet": "Mikrofon (USB)" }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(
            schreibend(&leitung),
            [(
                "setMicDevice".to_string(),
                json!({ "geraet": "Mikrofon (USB)", "endpunktId": "ein-1" })
            )]
        );
        for geraet in [json!("Gibt es nicht"), json!("Kaputt"), json!(7)] {
            let (z, fehler) = rufe(
                &dienst,
                "geraete_system",
                json!({ "aktion": "mikrofon", "geraet": geraet }),
            );
            assert!(fehler, "{z}");
        }
        assert_eq!(schreibend(&leitung).len(), 1, "nichts weiter geht hinaus");
        // Während einer Aufnahme bleibt das Mikrofon, wie es ist.
        let mut bild = pult_bild(2);
        bild.status["audio"]["aufnahmeLaeuft"] = json!(true);
        let (dienst, leitung) = mit(bild);
        let (z, fehler) = rufe(
            &dienst,
            "geraete_system",
            json!({ "aktion": "mikrofon", "geraet": null }),
        );
        assert!(fehler, "{z}");
        assert_eq!(z["status"], "aufnahme_laeuft");
        assert!(schreibend(&leitung).is_empty());
    }

    #[test]
    fn mcp_pult_geraete_testton_und_mithoeren_haben_ihre_grenzen() {
        let mut bild = pult_bild(2);
        bild.mischung.as_mut().unwrap()["testGainDb"] = json!(-6.0);
        bild.status["mic"] = json!({ "mithoerenDb": -20.0 });
        let (dienst, leitung) = mit(bild);
        // Über der Grenze: abgelehnt, nichts geht hinaus.
        for args in [
            json!({ "aktion": "testton", "an": true, "db": -6 }),
            json!({ "aktion": "testton", "an": true, "hz": 5 }),
            json!({ "aktion": "testton" }),
            json!({ "aktion": "mikrofonPegel", "db": -3 }),
            json!({ "aktion": "mikrofonPegel", "db": 3 }),
        ] {
            let (z, fehler) = rufe(&dienst, "geraete_system", args.clone());
            assert!(fehler, "{args}: {z}");
        }
        assert!(
            schreibend(&leitung).is_empty(),
            "{:?}",
            schreibend(&leitung)
        );
        // Einschalten ohne Pegel: Der Stand (-6 dB) wird auf die Grenze gesenkt, der
        // Schalter kommt zuletzt.
        let (z, fehler) = rufe(
            &dienst,
            "geraete_system",
            json!({ "aktion": "testton", "an": true, "hz": 440 }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(
            schreibend(&leitung),
            [
                ("setGain".to_string(), json!({ "gainDb": -18.0 })),
                ("setFreq".to_string(), json!({ "hz": 440.0 })),
                ("testTon".to_string(), json!({ "an": true })),
            ]
        );
        assert_eq!(z["gemeldet"]["an"], true, "{z}");
        assert!(
            z["hinweise"][0].as_str().unwrap().contains("gesenkt"),
            "{z}"
        );
        // Kontrolle: Das Mithören senken geht, heben bis -6 auch.
        let (z, fehler) = rufe(
            &dienst,
            "geraete_system",
            json!({ "aktion": "mikrofonPegel", "db": -6 }),
        );
        assert!(!fehler, "{z}");
        let (_, fehler) = rufe(
            &dienst,
            "geraete_system",
            json!({ "aktion": "mithoerenAus" }),
        );
        assert!(!fehler);
        let s = schreibend(&leitung);
        assert_eq!(s[3], ("setMicGain".to_string(), json!({ "gainDb": -6.0 })));
        assert_eq!(
            s[4],
            (
                "setMicMonitor".to_string(),
                json!({ "anlage": false, "kopfhoerer": false })
            )
        );
    }

    #[test]
    fn mcp_pult_geraete_ordner_pulte_messfenster_und_vorschau() {
        let (dienst, leitung) = mit(pult_bild(2));
        leitung.antwortet("libScan", json!({ "type": "bibliothek", "id": 1, "gesamt": 12, "meldung": "3 neu, 9 schon bekannt", "eintraege": [] }));
        leitung.antwortet(
            "pultListe",
            json!({ "type": "pultListe", "id": 1, "namen": ["Abend", "Probe"] }),
        );
        let (z, fehler) = rufe(
            &dienst,
            "geraete_system",
            json!({ "aktion": "ordnerEinlesen", "pfad": "C:/musik" }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(z["meldung"], "3 neu, 9 schon bekannt");
        let (z, _) = rufe(&dienst, "geraete_system", json!({ "aktion": "pultListe" }));
        assert_eq!(z["pulte"], json!(["Abend", "Probe"]));
        assert!(z["startpult"].is_null(), "ohne Wahl kein Startpult: {z}");
        let (z, fehler) = rufe(
            &dienst,
            "geraete_system",
            json!({ "aktion": "pultSichern", "name": "Neu" }),
        );
        assert!(!fehler, "{z}");
        let (_, fehler) = rufe(
            &dienst,
            "geraete_system",
            json!({ "aktion": "messfensterZurueck" }),
        );
        assert!(!fehler);
        assert_eq!(
            schreibend(&leitung),
            [
                ("libScan".to_string(), json!({ "pfad": "C:/musik" })),
                ("pultListe".to_string(), json!({})),
                // Vor dem Sichern fragt der Adapter das Startpult.
                ("pultListe".to_string(), json!({})),
                // Nie mit ueberschreiben: true.
                (
                    "pultSichern".to_string(),
                    json!({ "name": "Neu", "ueberschreiben": false })
                ),
                ("taktReset".to_string(), json!({})),
            ]
        );
        // Ein vorhandener Name: Die Absage der Engine nennt das andere Werkzeug.
        leitung.antwortet("pultSichern", json!({ "type": "error", "id": 1, "code": "badRequest", "message": "Das Pult gibt es schon" }));
        let text = rufe_text(
            &dienst,
            "geraete_system",
            json!({ "aktion": "pultSichern", "name": "Abend" }),
        );
        assert!(text.contains("pultErsetzen"), "{text}");
        leitung.antwortet(
            "pultListe",
            json!({ "type": "pultListe", "id": 1, "namen": ["Abend", "Probe"], "startpult": "Abend" }),
        );
        let (z, fehler) = rufe(&dienst, "geraete_system", json!({ "aktion": "pultListe" }));
        assert!(!fehler, "{z}");
        assert_eq!(z["startpult"], "Abend", "{z}");
    }

    /// Der Satz nennt den Weg, und der Weg geht.
    #[test]
    fn mcp_pult_geraete_sichert_nicht_unter_dem_namen_des_startpults() {
        let (dienst, leitung) = mit(pult_bild(2));
        // Das Startpult ist gewählt, seine Datei fehlt: Es steht nicht unter namen.
        leitung.antwortet(
            "pultListe",
            json!({ "type": "pultListe", "id": 1, "namen": ["Abend"], "startpult": "Orion" }),
        );
        let gesichert = || {
            leitung
                .gesendet()
                .into_iter()
                .filter(|(typ, _)| typ == "pultSichern")
                .map(|(_, felder)| felder)
                .collect::<Vec<Value>>()
        };
        for name in ["Orion", "orion", "ORION"] {
            let (z, fehler) = rufe(
                &dienst,
                "geraete_system",
                json!({ "aktion": "pultSichern", "name": name }),
            );
            assert!(fehler, "{name}: {z}");
            assert_eq!(z["status"], "startpult_belegt", "{name}: {z}");
            let text = rufe_text(
                &dienst,
                "geraete_system",
                json!({ "aktion": "pultSichern", "name": name }),
            );
            assert!(
                text.contains("ueberschreiben") && text.contains("pultErsetzen"),
                "{name}: {text}"
            );
        }
        assert!(
            gesichert().is_empty(),
            "unter dem Startpult ging nichts hinaus"
        );
        // Kontrolle: Ein anderer Name geht durch — der Melder schlägt nur beim Startpult an.
        let (z, fehler) = rufe(
            &dienst,
            "geraete_system",
            json!({ "aktion": "pultSichern", "name": "Neu" }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(
            gesichert(),
            [json!({ "name": "Neu", "ueberschreiben": false })]
        );
        // Der genannte Weg: ueberschreiben (pultErsetzen) sichert unter dem Startpult, mit Nachfrage des Hosts.
        let (z, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "pultErsetzen", "name": "Orion" }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(
            gesichert().last(),
            Some(&json!({ "name": "Orion", "ueberschreiben": true }))
        );
        // Ohne Startpult ist derselbe Name einer wie jeder andere.
        leitung.antwortet(
            "pultListe",
            json!({ "type": "pultListe", "id": 1, "namen": ["Abend"] }),
        );
        let (z, fehler) = rufe(
            &dienst,
            "geraete_system",
            json!({ "aktion": "pultSichern", "name": "Orion" }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(
            gesichert().last(),
            Some(&json!({ "name": "Orion", "ueberschreiben": false }))
        );
    }

    fn aufnahmen_rumpf() -> &'static str {
        r#"{"aufnahmen":[{"name":"neu","pfad":"C:/auf/neu.wav","dauerS":12.34,"zeitMs":2,"bytes":100},{"name":"alt","pfad":"C:/auf/alt.wav","zeitMs":1,"bytes":50}],"ordner":"C:/auf","zustand":"lesbar"}"#
    }

    #[test]
    fn mcp_pult_aufnahme_liste_in_die_bibliothek_und_auf_ein_deck() {
        let (dienst, leitung, motor) = mit_motor(pult_bild(2), alle_rechte());
        motor.antwortet("/aufnahmen", 200, aufnahmen_rumpf());
        leitung.antwortet("libScan", json!({ "type": "bibliothek", "id": 1, "gesamt": 5, "meldung": "2 neu", "eintraege": [] }));
        let (z, fehler) = rufe(&dienst, "aufnahme", json!({ "aktion": "inBibliothek" }));
        assert!(!fehler, "{z}");
        assert_eq!(z["meldung"], "2 neu");
        // Ohne eigenen Abschlussbeleg wird die neueste Fremddatei nicht geraten.
        let (z, fehler) = rufe(&dienst, "aufnahme", json!({"aktion":"aufDeck","deck":"a"}));
        assert!(fehler, "{z}");
        assert_eq!(schreibend(&leitung).len(), 1);
        let mut take = Jobstand::neu("aufnahmeBeendet", "eigener Take");
        take.status = "fertig";
        take.ergebnis = Some(json!({"aufnahmeId":9,"pfade":["C:/auf/alt.wav"]}));
        schloss(&dienst.jobs).insert(crate::aufnahme::LETZTE_EIGENE_AUFNAHME.into(), take);
        // Der belegte eigene Take ist älter als die erste Zeile der Ordnerliste.
        let (z, fehler) = rufe(
            &dienst,
            "aufnahme",
            json!({ "aktion": "aufDeck", "deck": "a" }),
        );
        assert!(!fehler, "{z}");
        let (z, fehler) = rufe(
            &dienst,
            "aufnahme",
            json!({ "aktion": "aufDeck", "deck": "b", "datei": "neu.wav" }),
        );
        assert!(!fehler, "{z}");
        let s = schreibend(&leitung);
        assert_eq!(
            s[0],
            ("libScan".to_string(), json!({ "pfad": "C:/auf/neu.wav" }))
        );
        assert_eq!(
            s[1],
            (
                "loadTrack".to_string(),
                json!({ "deck": "a", "path": "C:/auf/alt.wav" })
            )
        );
        assert_eq!(
            s[2],
            (
                "loadTrack".to_string(),
                json!({ "deck": "b", "path": "C:/auf/neu.wav" })
            )
        );
        let (z, fehler) = rufe(
            &dienst,
            "aufnahme",
            json!({ "aktion": "aufDeck", "deck": "a", "datei": "fehlt.wav" }),
        );
        assert!(fehler, "{z}");
        assert_eq!(z["status"], "nicht_gefunden");
        let (z, fehler) = rufe(
            &dienst,
            "aufnahme",
            json!({ "aktion": "inBibliothek", "datei": "alt.wav" }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(
            schreibend(&leitung).last().unwrap(),
            &("libScan".to_string(), json!({ "pfad": "C:/auf/alt.wav" }))
        );
    }

    #[test]
    fn mcp_pult_aufnahme_auf_deck_schont_das_spielende_deck_und_braucht_spielen() {
        let mut bild = pult_bild(2);
        lade_deck(&mut bild, 0, "laeuft.wav", true);
        let (dienst, leitung, motor) = mit_motor(bild, alle_rechte());
        motor.antwortet("/aufnahmen", 200, aufnahmen_rumpf());
        let (z, fehler) = rufe(
            &dienst,
            "aufnahme",
            json!({ "aktion": "aufDeck", "deck": "a" }),
        );
        assert!(fehler, "{z}");
        assert_eq!(z["status"], "deck_spielt");
        assert!(schreibend(&leitung).is_empty());
        let (dienst, leitung, motor) = mit_motor(pult_bild(2), rechte_ohne(Recht::Spielen));
        motor.antwortet("/aufnahmen", 200, aufnahmen_rumpf());
        let (z, fehler) = rufe(
            &dienst,
            "aufnahme",
            json!({ "aktion": "aufDeck", "deck": "a" }),
        );
        assert!(fehler, "{z}");
        assert_eq!(z["recht"], "spielen");
        assert!(schreibend(&leitung).is_empty());
        // Kontrolle: Die übrigen Aktionen von aufnahme gehen durch ihren eigenen Weg.
        let (z, fehler) = rufe(
            &dienst,
            "aufnahme",
            json!({ "aktion": "start", "name": "probe" }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(schreibend(&leitung)[0].0, "recStart");
    }

    #[test]
    fn mcp_pult_aufnahme_autostart_wartet_auf_das_erste_spielende_deck() {
        let (dienst, leitung, _) = mit_motor(pult_bild(2), alle_rechte());
        let (z, fehler) = rufe(
            &dienst,
            "aufnahme",
            json!({ "aktion": "autoStart", "name": "abend", "wartenS": 30 }),
        );
        assert!(!fehler, "{z}");
        let id = z["jobId"].as_str().unwrap().to_string();
        std::thread::sleep(Duration::from_millis(150));
        assert!(
            schreibend(&leitung).is_empty(),
            "solange nichts spielt, geht nichts hinaus"
        );
        leitung.aendere(|b| b.status["decks"][0]["laeuft"] = json!(true));
        let mut stand = Value::Null;
        for _ in 0..300 {
            stand = rufe(&dienst, "job_status", json!({ "jobId": id })).0;
            if stand["status"] != "laeuft" {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(stand["status"], "fertig", "{stand}");
        assert_eq!(stand["ergebnis"]["dateien"], json!(["abend.wav"]));
        assert_eq!(
            schreibend(&leitung),
            [(
                "recStart".to_string(),
                json!({ "name": "abend", "quelle": "master" })
            )]
        );
        // Die Aufnahme gehört jetzt dieser Sitzung: stopp beendet sie ohne Nachfrage.
        let (z, fehler) = rufe(&dienst, "aufnahme", json!({ "aktion": "stopp" }));
        assert!(!fehler, "{z}");
        assert!(
            schreibend(&leitung).iter().any(|(a, _)| a == "recStop"),
            "{z}"
        );
    }

    /// Jede Reihenfolge, jede Endung.
    #[test]
    fn aufnahme_trifft_genau_die_genannte_endung_in_jeder_reihenfolge() {
        for reihe in REIHENFOLGEN {
            for endung in ["wav", "mp3", "flac"] {
                let (dienst, leitung, motor) = mit_motor(pult_bild(2), alle_rechte());
                motor.antwortet("/aufnahmen", 200, &gleichnamige(&reihe));
                leitung.antwortet(
                    "libScan",
                    json!({ "type": "bibliothek", "id": 1, "gesamt": 1, "meldung": "1 neu", "eintraege": [] }),
                );
                let datei = format!("Titel.{endung}");
                let gewollt = format!("C:/auf/{datei}");
                let (z, fehler) = rufe(
                    &dienst,
                    "aufnahme",
                    json!({ "aktion": "inBibliothek", "datei": datei }),
                );
                assert!(!fehler, "{reihe:?} {datei}: {z}");
                assert_eq!(z["meldung"], "1 neu");
                assert_eq!(z["angefordert"], datei);
                assert_eq!(z["aufgeloest"]["pfad"], gewollt);
                assert_eq!(z["aufgeloest"]["endung"], endung);
                assert_eq!(z["aufgeloest"]["ueber"], "dateiname");
                let (z, fehler) = rufe(
                    &dienst,
                    "aufnahme",
                    json!({ "aktion": "aufDeck", "deck": "b", "datei": datei }),
                );
                assert!(!fehler, "{reihe:?} {datei}: {z}");
                assert_eq!(z["aufgeloest"]["datei"], datei);
                assert_eq!(
                    schreibend(&leitung),
                    [
                        ("libScan".to_string(), json!({ "pfad": gewollt })),
                        (
                            "loadTrack".to_string(),
                            json!({ "deck": "b", "path": gewollt })
                        ),
                    ],
                    "{reihe:?} {datei}"
                );
            }
        }
    }

    #[test]
    fn aufnahme_raet_nicht_und_nimmt_keinen_anderen_typ() {
        for reihe in REIHENFOLGEN {
            let (dienst, leitung, motor) = mit_motor(pult_bild(2), alle_rechte());
            motor.antwortet("/aufnahmen", 200, &gleichnamige(&reihe));
            // Ohne Endung tragen drei Dateien den Namen: abgewiesen, mit allen dreien.
            for args in [
                json!({ "aktion": "inBibliothek", "datei": "Titel" }),
                json!({ "aktion": "aufDeck", "deck": "a", "datei": "titel" }),
            ] {
                let (z, fehler) = rufe(&dienst, "aufnahme", args.clone());
                assert!(fehler, "{args}: {z}");
                assert_eq!(z["status"], "mehrdeutig", "{z}");
                let kandidaten: Vec<&str> = z["kandidaten"]
                    .as_array()
                    .expect("kandidaten")
                    .iter()
                    .filter_map(|k| k["endung"].as_str())
                    .collect();
                assert_eq!(kandidaten, reihe, "{z}");
                let text = rufe_text(&dienst, "aufnahme", args);
                for endung in reihe {
                    assert!(text.contains(&format!("Titel.{endung}")), "{text}");
                }
            }
            // Fehlt die genannte Endung, wird kein anderer Typ genommen.
            motor.antwortet("/aufnahmen", 200, &gleichnamige(&reihe[1..]));
            let (z, fehler) = rufe(
                &dienst,
                "aufnahme",
                json!({ "aktion": "inBibliothek", "datei": format!("Titel.{}", reihe[0]) }),
            );
            assert!(fehler, "{z}");
            assert_eq!(z["status"], "nicht_gefunden");
            assert_eq!(z["kandidaten"].as_array().map(Vec::len), Some(2), "{z}");
            assert!(
                schreibend(&leitung).is_empty(),
                "nichts geht hinaus: {:?}",
                schreibend(&leitung)
            );
        }
        // Kontrolle: Trägt genau eine Datei den Namen, gilt er auch ohne Endung.
        let (dienst, leitung, motor) = mit_motor(pult_bild(2), alle_rechte());
        motor.antwortet("/aufnahmen", 200, &gleichnamige(&["flac"]));
        leitung.antwortet(
            "libScan",
            json!({ "type": "bibliothek", "id": 1, "gesamt": 1, "eintraege": [] }),
        );
        let (z, fehler) = rufe(
            &dienst,
            "aufnahme",
            json!({ "aktion": "inBibliothek", "datei": "Titel" }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(z["aufgeloest"]["ueber"], "name");
        assert_eq!(
            schreibend(&leitung),
            [(
                "libScan".to_string(),
                json!({ "pfad": "C:/auf/Titel.flac" })
            )]
        );
    }
}
