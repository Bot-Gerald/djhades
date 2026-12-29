//! Gemeinsame Hilfen der Proben — gebaut wird dieses Modul nur für
//! `cargo test`.
//!
//! Die Puppen stehen hier und nicht in jedem Modul, damit eine Probe im
//! Modul `ws` oder `live` denselben Draht benutzt wie die Proben der
//! Projektwerkzeuge: Zwei Nachbauten desselben Drahtes laufen
//! auseinander.

use std::collections::{HashMap, VecDeque};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, Mutex};
use std::time::Duration;

use serde_json::{Value, json};

use crate::http::{Antwort, Motor, MotorErgebnis, MotorFehler};
use crate::verlauf::{Journal, Sparte};
use crate::ws::{Bild, ExportBezug, Hello, Leitung, LeitungsFehler, PROTOKOLL, deck_index};
use crate::zustand::kuerzel;
use crate::{ALLE_RECHTE, Dienst, Recht, Rechte};

/// Ein Draht, der keine Engine braucht.
pub struct Puppenmotor {
    antworten: Mutex<HashMap<String, Antwort>>,
    /// Antworten, die vor allen anderen gelten, in der Reihenfolge ihres Eintrags — für Pfade,
    /// auf die mehrere Teile passen (Trockenlauf und Schreiben tragen beide `format=kanonisch`).
    vorrang: Mutex<Vec<(String, Antwort)>>,
    /// Jeder Ruf als (Methode, Pfad, Rumpf).
    pub rufe: Mutex<Vec<(String, String, String)>>,
    /// Solange gesetzt, hält `hole` an, bis der Test es löscht.
    pub tor: Arc<AtomicBool>,
}

impl Default for Puppenmotor {
    fn default() -> Self {
        let motor = Self {
            antworten: Mutex::new(HashMap::new()),
            vorrang: Mutex::new(Vec::new()),
            rufe: Mutex::new(Vec::new()),
            tor: Arc::new(AtomicBool::new(false)),
        };
        // POST wartet nicht am Tor des langen GET.
        motor.antwortet(
            "/analyse-auftrag?",
            200,
            r#"{"analyseSchluessel":"0123456789abcdef0123456789abcdef"}"#,
        );
        motor.antwortet(
            "/analyse-abbruch?",
            200,
            r#"{"angenommen":true,"workerBeendet":false}"#,
        );
        motor.antwortet("/analyse-auftrag-beenden?", 200, r#"{"angenommen":true}"#);
        motor
    }
}

impl Puppenmotor {
    pub fn antwortet(&self, pfadteil: &str, status: u16, rumpf: &str) {
        self.antworten.lock().unwrap().insert(
            pfadteil.to_string(),
            Antwort {
                status,
                rumpf: rumpf.to_string(),
                ..Default::default()
            },
        );
    }

    /// Dieselbe Antwort, zusätzlich mit dem Revisionskopf.
    pub fn antwortet_mit_revision(&self, pfadteil: &str, status: u16, rumpf: &str, rev: &str) {
        self.antworten.lock().unwrap().insert(
            pfadteil.to_string(),
            Antwort {
                status,
                rumpf: rumpf.to_string(),
                revision: Some(rev.to_string()),
                ..Default::default()
            },
        );
    }

    /// Wie [`Self::antwortet`], aber vor allen Teilen der Tabelle und in Eintragsfolge: Der
    /// erste passende Vorrangteil gewinnt — die Tabelle selbst ist ungeordnet.
    pub fn antwortet_vorrang(&self, pfadteil: &str, status: u16, rumpf: &str) {
        self.vorrang.lock().unwrap().push((
            pfadteil.to_string(),
            Antwort {
                status,
                rumpf: rumpf.to_string(),
                ..Default::default()
            },
        ));
    }

    fn passend(&self, pfad: &str) -> Antwort {
        if let Some((_, antwort)) = self
            .vorrang
            .lock()
            .unwrap()
            .iter()
            .find(|(teil, _)| pfad.contains(teil.as_str()))
        {
            return antwort.clone();
        }
        let antworten = self.antworten.lock().unwrap();
        for (teil, antwort) in antworten.iter() {
            if pfad.contains(teil.as_str()) {
                return antwort.clone();
            }
        }
        Antwort {
            status: 404,
            rumpf: "Projekt nicht lesbar".into(),
            ..Default::default()
        }
    }

    pub fn rufzahl(&self, methode: &str) -> usize {
        self.rufe
            .lock()
            .unwrap()
            .iter()
            .filter(|(m, _, _)| m == methode)
            .count()
    }
}

impl Motor for Puppenmotor {
    fn hole(&self, pfad: &str) -> MotorErgebnis {
        self.rufe
            .lock()
            .unwrap()
            .push(("GET".into(), pfad.into(), String::new()));
        while self.tor.load(Ordering::SeqCst) {
            std::thread::sleep(Duration::from_millis(2));
        }
        Ok(self.passend(pfad))
    }

    fn setze(&self, pfad: &str, rumpf: &str) -> MotorErgebnis {
        self.rufe
            .lock()
            .unwrap()
            .push(("PUT".into(), pfad.into(), rumpf.into()));
        Ok(self.passend(pfad))
    }

    fn sende_post(&self, pfad: &str) -> Result<crate::klangdaten::Rohantwort, MotorFehler> {
        self.rufe
            .lock()
            .unwrap()
            .push(("POST".into(), pfad.into(), String::new()));
        let antwort = self.passend(pfad);
        Ok(crate::klangdaten::Rohantwort {
            status: antwort.status,
            bytes: antwort.rumpf.into_bytes(),
        })
    }

    fn sende_post_rumpf(&self, pfad: &str, rumpf: &str) -> MotorErgebnis {
        self.rufe
            .lock()
            .unwrap()
            .push(("POST".into(), pfad.into(), rumpf.into()));
        Ok(self.passend(pfad))
    }
}

/// Ein Draht, der immer mit demselben Fehler scheitert — für „Engine weg“
/// und „Marke abgelehnt“.
pub struct Fehlmotor(pub MotorFehler);

impl Motor for Fehlmotor {
    fn hole(&self, _pfad: &str) -> MotorErgebnis {
        Err(self.0.clone())
    }

    fn setze(&self, _pfad: &str, _rumpf: &str) -> MotorErgebnis {
        Err(self.0.clone())
    }
}

pub fn alle_rechte() -> Rechte {
    Rechte {
        lesen: true,
        analysieren: true,
        bearbeiten: true,
        exportieren: true,
        spielen: true,
        aufnehmen: true,
        system: true,
    }
}

/// Eine Leitung, die nie verbunden ist: für alle Proben, die den Live-Draht
/// nicht brauchen.
pub struct Keineleitung;

impl Keineleitung {
    fn fehler() -> LeitungsFehler {
        LeitungsFehler::Getrennt("Diese Probe hat keine Leitung zur Engine.".to_string())
    }
}

impl Leitung for Keineleitung {
    fn bild(&self) -> Result<Bild, LeitungsFehler> {
        Err(Self::fehler())
    }

    fn befehl(
        &self,
        _typ: &str,
        _felder: Value,
        _antworten: &[&str],
        _frist: Duration,
    ) -> Result<Value, LeitungsFehler> {
        Err(Self::fehler())
    }

    fn warte(
        &self,
        _bis: &dyn Fn(&Bild) -> bool,
        _frist: Duration,
    ) -> Result<Bild, LeitungsFehler> {
        Err(Self::fehler())
    }

    fn verlauf(&self, _marke: Option<&str>, _sparte: Option<Sparte>, _max: usize) -> Value {
        json!({ "marke": "k0-0", "eintraege": [], "getrennt": true })
    }
}

/// Ein Dienst mit beliebigem Motor und ohne Leitung.
pub fn dienst_mit_motor(motor: Arc<dyn Motor>, rechte: Rechte) -> Dienst {
    Dienst::neu(motor, Arc::new(Keineleitung), rechte, 4711)
}

pub fn dienst_mit(motor: Arc<Puppenmotor>, rechte: Rechte) -> Dienst {
    dienst_mit_motor(motor, rechte)
}

/// Ruft ein Werkzeug und gibt den `structuredContent` samt `isError`.
pub fn rufe(dienst: &Dienst, name: &str, args: Value) -> (Value, bool) {
    let antwort = dienst
        .tools_call(&json!({ "name": name, "arguments": args }))
        .expect("kein Protokollfehler");
    let fehler = antwort["isError"].as_bool().unwrap_or(false);
    (antwort["structuredContent"].clone(), fehler)
}

/// Ruft ein Werkzeug und gibt den Text, den der Host dem Modell zeigt
/// (`content[0].text`).
pub fn rufe_text(dienst: &Dienst, name: &str, args: Value) -> String {
    let antwort = dienst
        .tools_call(&json!({ "name": name, "arguments": args }))
        .expect("kein Protokollfehler");
    antwort["content"][0]["text"]
        .as_str()
        .expect("Text")
        .to_string()
}

/// Alle sieben Rechte bis auf eines.
pub fn rechte_ohne(ohne: Recht) -> Rechte {
    ALLE_RECHTE
        .into_iter()
        .filter(|recht| *recht != ohne)
        .fold(Rechte::default(), Rechte::mit)
}

// ── Die Engine in Klein ───────────────────────────────────────────────────

/// Eine Mischung im Ausgangszustand: sechzehn Kanäle, alles neutral.
pub fn mischung_neutral() -> Value {
    let je_kanal = |x: f64| json!(vec![x; 16]);
    let seiten: Vec<&str> = (0..16)
        .map(|i| match i {
            0 => "a",
            1 => "b",
            _ => "durch",
        })
        .collect();
    json!({
        "deckGainDb": je_kanal(0.0),
        "deckTrimDb": je_kanal(0.0),
        "eq": json!(vec![vec![0.5f64; 3]; 16]),
        "isolator": json!(vec![true; 16]),
        "filter": je_kanal(0.0),
        "guete": je_kanal(0.707),
        "deckSend": je_kanal(1.0),
        "pfl": json!(vec![false; 16]),
        "xfadeSeite": seiten,
        "crossfader": 0.0,
        "kurve": "mix",
        "kurveWert": null,
        "cutIn": [0.0, 0.0],
        "hamster": false,
        "masterGainDb": 0.0,
        "tempoBpm": 0.0,
        "aktiveKanaele": 2,
        "seqZiel": null,
    })
}

/// Sechzehn Zeilen zu sechzehn Werten.
fn matrix(wert: Value) -> Value {
    json!(vec![json!(vec![wert; 16]); 16])
}

/// Der Sequenzer-Bericht einer frischen Engine: alle Felder von `SequenzerStatus`
/// (mindestens sechzehn, höchstens 32 Stimmen, acht Plätze), `stimmen` davon führt der Sequenzer. Die vier
/// gebauten Stimmen tragen ihren Klang, die übrigen sind `stumm`.
pub fn sequenzer_leer(stimmen: usize) -> Value {
    let width = stimmen.clamp(16, crate::sequenzer::STIMMEN_ENGINE);
    let matrix = |wert: Value| json!(vec![json!(vec![wert; 16]); width]);
    let klaenge: Vec<&str> = (0..width)
        .map(|i| match i {
            0 => "kick",
            1 => "snare",
            2 => "hihat",
            3 => "bass",
            _ => "stumm",
        })
        .collect();
    json!({
        "kanalzug": {
            "seqStimmeGainDb": json!(vec![0.0f64; width]),
            "seqStimmeEq": json!(vec![vec![0.5f64; 3]; width]),
            "seqStimmeIsolator": json!(vec![true; width]),
            "seqStimmeFilter": json!(vec![0.0f64; width]),
            "seqStimmeGuete": json!(vec![0.707f64; width]),
            "seqStimmeFilterTyp": json!(vec!["sweep"; width]),
            "seqStimmeSend": json!(vec![0.0f64; width]),
            "seqFxTyp": "echo", "seqFxBeats": 0.5, "seqFxLaenge": 2.0, "seqFxDaempfung": 0.5
        },
        "clipAusschnitte": json!(vec![Value::Null; width]),
        "laeuft": false, "schritt": 0, "bpm": 128.0, "note": 36,
        "muster": matrix(json!(false)),
        "platz": 0, "klingt": 0,
        "noten": json!(vec![36; 16]),
        "notenStimmen": matrix(json!(36)),
        "gates": json!(vec![1; 16]),
        "automation": { "an": false, "ziel": "bassFilter", "von": 0.0, "bis": 1.0, "start": 0, "laenge": 16 },
        "velocity": matrix(json!(100)),
        "ratchets": matrix(json!(1)),
        "choke": json!(vec![0; width]),
        "klaenge": klaenge,
        "klangWerte": json!(vec![vec![0.0f64; 16]; width]),
        "presets": json!(vec![Value::Null; width]),
        "belegung": 0, "clips": 0,
        "clipNamen": json!(vec![Value::Null; width]),
        "glied": null, "durchlauf": null,
        "swing": 0.5, "humanizeMs": 0.0, "humanizeVelocity": 0.0,
        "kettenLaenge": 0,
        "kette": json!(vec![json!([0, 1]); 16]),
        "stimmen": stimmen,
        "belegungPlaetze": json!(vec![0; 8])
    })
}

/// Ein Preset der Puppe: (Kennung, Name, Gruppe, Klang, Makros, Pegel in dB).
pub type PuppenPreset = (
    &'static str,
    &'static str,
    &'static str,
    &'static str,
    [f64; 5],
    f64,
);

/// Die kleine Palette der Puppe. Das letzte Preset liegt mit seinem Pegel über
/// 0 dB, wie vier der echten.
pub const PUPPEN_PRESETS: &[PuppenPreset] = &[
    (
        "kick-hart",
        "Kick hart",
        "Drums · Kick",
        "kick",
        [0.2, 0.5, 0.0, 0.3, 0.6736],
        -5.75,
    ),
    (
        "kick-kurz",
        "Kick kurz",
        "Drums · Kick",
        "kick",
        [0.07, 0.5, 0.0, 0.1, 0.6767],
        -5.64,
    ),
    (
        "snare-eng",
        "Snare eng",
        "Drums · Snare",
        "snare",
        [0.3, 0.5, 0.0, 0.2, 0.6],
        -8.4,
    ),
    (
        "hihat-zu",
        "HiHat zu",
        "Drums · HiHat",
        "hihat",
        [0.1, 0.5, 0.0, 0.0, 0.62],
        -7.7,
    ),
    (
        "bass-rund",
        "Bass rund",
        "Bass",
        "bass",
        [0.4, 0.5, 0.0, 0.3, 0.66],
        -6.2,
    ),
    (
        "stab-hell",
        "Stab hell",
        "Stab",
        "lead",
        [0.3, 0.5, 0.4, 0.6, 0.9556],
        4.4,
    ),
];

/// Das Ereignis `presets`, wie die Engine es auf `seqPresets` schickt.
fn puppen_palette(id: u64) -> Value {
    let liste: Vec<Value> = PUPPEN_PRESETS
        .iter()
        .map(|(kennung, name, gruppe, klang, makros, pegel)| {
            json!({
                "id": kennung, "name": name, "gruppe": gruppe, "klang": klang,
                "makros": makros, "makroZiele": [null, null, null, null, null],
                "ausgangspegelDb": pegel
            })
        })
        .collect();
    json!({
        "type": "presets", "id": id,
        "makroNamen": ["laenge", "tonhoehe", "bewegung", "drive", "ausgangspegel"],
        "presets": liste
    })
}

/// Die Felder, die einem Muster-Platz gehören: Sie werden beim Wechsel des
/// bearbeiteten Platzes getauscht.
const PLATZ_FELDER: [&str; 5] = ["muster", "velocity", "notenStimmen", "gates", "ratchets"];

fn platz_leer() -> Value {
    json!({
        "muster": matrix(json!(false)),
        "velocity": matrix(json!(100)),
        "notenStimmen": matrix(json!(36)),
        "gates": json!(vec![1; 16]),
        "ratchets": matrix(json!(1)),
    })
}

fn platz_nehmen(s: &Value) -> Value {
    let mut platz = serde_json::Map::new();
    for feld in PLATZ_FELDER {
        platz.insert(feld.to_string(), s[feld].clone());
    }
    Value::Object(platz)
}

fn platz_legen(s: &mut Value, platz: &Value) {
    for feld in PLATZ_FELDER {
        s[feld] = platz[feld].clone();
    }
}

/// Die Plätze, die der Sequenzer nicht gerade zeigt, liegen in `_plaetze` (nur die
/// Puppe führt es; der Adapter liest es nie).
fn platz_holen(s: &Value, platz: usize) -> Value {
    if s["platz"].as_u64() == Some(platz as u64) {
        platz_nehmen(s)
    } else if s["_plaetze"][platz].is_null() {
        platz_leer()
    } else {
        s["_plaetze"][platz].clone()
    }
}

fn platz_ablegen(s: &mut Value, platz: usize, inhalt: Value) {
    if s["platz"].as_u64() == Some(platz as u64) {
        platz_legen(s, &inhalt);
    } else {
        if s["_plaetze"].is_null() {
            s["_plaetze"] = json!(vec![Value::Null; 8]);
        }
        s["_plaetze"][platz] = inhalt;
    }
}

/// `belegungPlaetze`: je Platz ein Wort, ein Bit je Stimme mit mindestens einem Schritt.
fn belegung_neu(s: &mut Value) {
    for platz in 0..8 {
        let inhalt = platz_holen(s, platz);
        let maske: u64 = inhalt["muster"].as_array().map_or(0, |zeilen| {
            zeilen
                .iter()
                .enumerate()
                .filter(|(_, z)| {
                    z.as_array()
                        .is_some_and(|z| z.iter().any(|x| x.as_bool() == Some(true)))
                })
                .fold(0, |m, (i, _)| m | (1u64 << i))
        });
        s["belegungPlaetze"][platz] = json!(maske);
    }
}

fn stimme_von(f: &Value) -> usize {
    match &f["stimme"] {
        Value::String(s) => match s.as_str() {
            "kick" => 0,
            "snare" => 1,
            "hihat" => 2,
            _ => 3,
        },
        Value::Number(n) => n.as_u64().map_or(0, |n| n as usize),
        // `seqStepNote` ohne Stimme meint den Bass.
        _ => 3,
    }
}

/// Die Engine in Klein für die `seq…`-Befehle: Sie wirken auf den
/// `sequenzer`-Teil des Statusberichts, mit den Plätzen der Engine.
fn wirke_seq(typ: &str, f: &Value, bild: &mut Bild) {
    if !typ.starts_with("seq") {
        return;
    }
    // Das Tempo eines Decks zum Angleichen, bevor `status` ausgeliehen wird.
    let deck_bpm = f
        .get("deck")
        .and_then(Value::as_str)
        .and_then(deck_index)
        .and_then(|i| bild.status["decks"][i]["effektiveBpm"].as_f64());
    let Some(s) = bild.status.get_mut("sequenzer") else {
        return;
    };
    let v = stimme_von(f);
    let schritt = f["schritt"].as_u64().map_or(0, |n| n as usize);
    let zahl = |name: &str| f[name].as_u64().map_or(0, |n| n as usize);
    match typ {
        "seqStart" => s["laeuft"] = json!(true),
        "seqStop" => s["laeuft"] = json!(false),
        "seqBpm" => s["bpm"] = f["bpm"].clone(),
        "seqAngleichen" => {
            if let Some(bpm) = deck_bpm {
                s["bpm"] = json!(bpm);
            }
        }
        "seqStep" => {
            s["muster"][v][schritt] = f["an"].clone();
            belegung_neu(s);
        }
        "seqStepVelocity" => s["velocity"][v][schritt] = f["velocity"].clone(),
        "seqStepNote" => s["notenStimmen"][v][schritt] = f["note"].clone(),
        "seqStepGate" => s["gates"][schritt] = f["gate"].clone(),
        "seqSlot" => {
            let neu = zahl("slot");
            let alt = s["platz"].as_u64().map_or(0, |n| n as usize);
            if neu != alt {
                let inhalt = platz_holen(s, neu);
                let weg = platz_nehmen(s);
                // Erst umstellen, dann ablegen.
                s["platz"] = json!(neu);
                platz_ablegen(s, alt, weg);
                platz_legen(s, &inhalt);
            }
            if s["kettenLaenge"].as_u64() == Some(0) {
                s["klingt"] = json!(neu);
            }
            belegung_neu(s);
        }
        "seqClear" => {
            let platz = zahl("slot");
            let mut inhalt = platz_holen(s, platz);
            inhalt["muster"] = matrix(json!(false));
            platz_ablegen(s, platz, inhalt);
            belegung_neu(s);
        }
        "seqSlotCopy" => {
            let inhalt = platz_holen(s, zahl("von"));
            platz_ablegen(s, zahl("nach"), inhalt);
            belegung_neu(s);
        }
        "seqChainStep" => {
            s["kette"][zahl("index")] = json!([f["slot"], f["wiederholungen"]]);
        }
        "seqChainLength" => s["kettenLaenge"] = f["laenge"].clone(),
        "seqStimmeGain" => s["kanalzug"]["seqStimmeGainDb"][v] = f["gainDb"].clone(),
        "seqVoiceSend" => s["kanalzug"]["seqStimmeSend"][v] = f["send"].clone(),
        "seqPreset" => {
            let id = f["preset"].as_str().unwrap_or("");
            if let Some((kennung, _, _, klang, makros, pegel)) =
                PUPPEN_PRESETS.iter().find(|p| p.0 == id)
            {
                s["klaenge"][v] = json!(klang);
                s["presets"][v] = json!(kennung);
                // Wie die Engine: Der Pegel kommt aus dem Makro Ausgangspegel
                // (-30 bis +6 dB), wenn Makros mitkommen, sonst vom Preset.
                let db = f["makros"]
                    .as_array()
                    .and_then(|m| m.get(4))
                    .and_then(Value::as_f64)
                    .map_or(*pegel, |m| -30.0 + m.clamp(0.0, 1.0) * 36.0);
                s["kanalzug"]["seqStimmeGainDb"][v] = json!(db);
                let _ = makros;
            }
        }
        _ => {}
    }
}

/// Ein Stand der Engine mit `decks` leeren Kanälen, wie der Draht ihn liefert.
pub fn bild_mit(decks: usize) -> Bild {
    let leeres_deck = |i: usize| {
        json!({
            "deck": kuerzel(i), "hatTrack": false, "laeuft": false, "amEnde": false,
            "positionS": 0.0, "dauerS": 0.0, "trackRate": 0,
            "pitchProzent": 0.0, "keylock": false, "effektiveBpm": null,
            "loopAn": false, "loopVonS": 0.0, "loopBisS": 0.0,
            // Die Engine nennt immer alle acht Plätze, `null` heisst frei.
            "hotcues": [null, null, null, null, null, null, null, null],
            "pegel": {
                "spitze": 0.0, "rms": 0.0, "gehalten": 0.0,
                "vorFader": { "spitze": 0.0, "rms": 0.0, "gehalten": 0.0 }
            },
            "syncMaster": false, "syncDauer": false, "folgtTempo": false,
            "phasenfehlerMs": null, "inhalt": "track",
            // Der Insert-Slot des Kanals, wie `KanalEffektBericht::default` ihn führt:
            // umgangen, mit den Zahlen des Master-Slots.
            "kanalEffekt": {
                "typ": "echo", "umgangen": true, "anteil": 0.0, "beats": 0.5,
                "bpm": 128.0, "bpmBezug": "sequenzer", "laenge": 2.0, "daempfung": 0.5
            }
        })
    };
    let liste: Vec<Value> = (0..decks).map(leeres_deck).collect();
    let mut mischung = mischung_neutral();
    mischung["aktiveKanaele"] = json!(decks);
    Bild {
        hello: Hello {
            protokoll: PROTOKOLL,
            engine_version: "test".to_string(),
            sitzung: 7,
            max_kanaele: 16,
            stumm: true,
            audio_fehler: None,
        },
        status: json!({
            "type": "status",
            "decks": liste,
            "sequenzer": sequenzer_leer(4),
            "master": { "spitze": 0.0, "rms": 0.0, "gehalten": 0.0 },
            // Der Effekt-Slot am Master, wie `EffektBericht::default`: ein Echo auf Send 0.
            "effekt": {
                "typ": "echo", "send": 0.0, "beats": 0.5, "bpm": 128.0,
                "laenge": 2.0, "daempfung": 0.5
            },
            "audio": { "aufnahmeLaeuft": false, "abtastrate": 48000, "last": 0.01 }
        }),
        status_nr: 10,
        alter: Duration::from_millis(50),
        mischung: Some(mischung),
        mischung_nr: 1,
        tracks: vec![None; 16],
        verbindung: 1,
        einstellungen: None,
        zeitlinien: Vec::new(),
    }
}

/// Das Kurvenbild der Mix-Kurve, wie die Engine es in `mischung.kurveBild`
/// schickt: 33 Stützstellen `[gain_a, gain_b]` über die Reise von −1 bis +1.
/// Additiv mit Exponent 1 (`audio/dsp/xfade.rs`): rechts der Mitte fällt A
/// linear (`1 − p`), links davon B (`1 + p`).
pub fn kurve_mix() -> Value {
    let punkte: Vec<Value> = (0..33)
        .map(|i| {
            let p = f64::from(i) / 32.0 * 2.0 - 1.0;
            let a = if p > 0.0 { 1.0 - p } else { 1.0 };
            let b = if p < 0.0 { 1.0 + p } else { 1.0 };
            json!([a, b])
        })
        .collect();
    Value::Array(punkte)
}

/// Legt einen Track auf ein Deck des Bildes: Status und Trackangaben.
pub fn lade_deck(bild: &mut Bild, index: usize, name: &str, spielt: bool) {
    let d = &mut bild.status["decks"][index];
    d["hatTrack"] = json!(true);
    d["laeuft"] = json!(spielt);
    d["dauerS"] = json!(240.0);
    d["trackRate"] = json!(48000);
    d["positionS"] = json!(10.0);
    d["pegel"]["spitze"] = json!(if spielt { 0.3 } else { 0.0 });
    bild.tracks[index] = Some(json!({
        "name": name, "dauerS": 240.0, "abtastrate": 48000, "ladedauerMs": 120,
        "analyse": {
            "bpm": 128.0, "staerke": 0.5, "beatsPerBar": 4,
            "nichtKonstant": false, "oktavVerdacht": false,
            "tonart": { "name": "Am", "camelot": "8A" }
        }
    }));
}

/// Was ein Befehl am Stand ändert - die Engine in Klein: Regler landen im
/// Spiegel, Transport und Tempo im Status. Nur, was die Werkzeuge senden.
fn wirke(typ: &str, f: &Value, bild: &mut Bild) {
    wirke_seq(typ, f, bild);
    let deck = f.get("deck").and_then(Value::as_str).and_then(deck_index);
    // Klemmt wie die Engine (`server/ws.rs`, `setEffekt` und `setKanalEffekt`).
    let geklemmt =
        |feld: &str, min: f64, max: f64| json!(f[feld].as_f64().unwrap_or(0.0).clamp(min, max));
    match typ {
        // Der Slot am Master: der ganze Bericht in einem Zug.
        "setEffekt" => {
            bild.status["effekt"] = json!({
                "typ": f["typ"].clone(),
                "send": geklemmt("send", 0.0, 1.0),
                "beats": geklemmt("beats", 0.0, 8.0),
                "bpm": geklemmt("bpm", 20.0, 300.0),
                "laenge": geklemmt("laenge", 0.0, 20.0),
                "daempfung": geklemmt("daempfung", 0.0, 1.0),
            });
        }
        // Die Aufnahme: läuft, bis `recStop` kommt; die Quelle steht nur, solange etwas
        // läuft.
        "recStart" => {
            let a = &mut bild.status["audio"];
            a["aufnahmeLaeuft"] = json!(true);
            a["aufnahmeFrames"] = json!(0);
            a["aufnahmeQuelle"] = f.get("quelle").cloned().unwrap_or(json!("master"));
        }
        "recStop" => {
            let a = &mut bild.status["audio"];
            a["aufnahmeLaeuft"] = json!(false);
            if let Some(objekt) = a.as_object_mut() {
                objekt.remove("aufnahmeQuelle");
            }
        }
        _ => {}
    }
    if let Some(m) = bild.mischung.as_mut() {
        match (typ, deck) {
            ("setCrossfader", _) => m["crossfader"] = f["position"].clone(),
            ("setMasterGain", _) => m["masterGainDb"] = f["gainDb"].clone(),
            // Der Sequenzer geht auf einen Kanal (`deck`) oder in die Summe (`null`).
            ("seqZiel", d) => m["seqZiel"] = d.map_or(Value::Null, |i| json!(i)),
            ("seqGain", _) => m["seqGainDb"] = f["gainDb"].clone(),
            ("setTempo", _) => m["tempoBpm"] = f["bpm"].clone(),
            ("setDeckGain", Some(i)) => m["deckGainDb"][i] = f["gainDb"].clone(),
            ("setDeckTrim", Some(i)) => m["deckTrimDb"][i] = f["gainDb"].clone(),
            ("setFilter", Some(i)) => m["filter"][i] = f["stellung"].clone(),
            ("setDeckSend", Some(i)) => m["deckSend"][i] = f["wert"].clone(),
            ("setPfl", Some(i)) => m["pfl"][i] = f["an"].clone(),
            ("setEq", Some(i)) => {
                let band = match f["band"].as_str() {
                    Some("low") => 0,
                    Some("mid") => 1,
                    _ => 2,
                };
                m["eq"][i][band] = f["wert"].clone();
            }
            _ => {}
        }
    }
    if typ == "setSyncMaster" {
        for i in 0..bild.status["decks"].as_array().map_or(0, Vec::len) {
            bild.status["decks"][i]["syncMaster"] = json!(deck == Some(i));
        }
    }
    let Some(i) = deck else { return };
    if i >= bild.status["decks"].as_array().map_or(0, Vec::len) {
        return;
    }
    let d = &mut bild.status["decks"][i];
    match typ {
        "play" => d["laeuft"] = json!(true),
        "pause" => d["laeuft"] = json!(false),
        "stop" => {
            d["laeuft"] = json!(false);
            d["positionS"] = json!(0.0);
        }
        "seek" => d["positionS"] = f["positionS"].clone(),
        "setPitch" => d["pitchProzent"] = f["prozent"].clone(),
        "setKeylock" => d["keylock"] = f["an"].clone(),
        "setSyncDauer" => d["syncDauer"] = f["an"].clone(),
        "setDeckFolgtTempo" => d["folgtTempo"] = f["an"].clone(),
        // Der Insert-Slot: Das Tempo setzt die Engine, der Befehl trägt keines - es
        // bleibt, was der Bericht führte.
        "setKanalEffekt" => {
            let (bpm, bezug) = (
                d["kanalEffekt"]["bpm"].clone(),
                d["kanalEffekt"]["bpmBezug"].clone(),
            );
            d["kanalEffekt"] = json!({
                "typ": f["typ"].clone(),
                "umgangen": f.get("umgangen").cloned().unwrap_or(json!(true)),
                "anteil": geklemmt("anteil", 0.0, 1.0),
                "beats": geklemmt("beats", 0.0, 8.0),
                "bpm": bpm,
                "bpmBezug": bezug,
                "laenge": geklemmt("laenge", 0.0, 20.0),
                "daempfung": geklemmt("daempfung", 0.0, 1.0),
            });
        }
        // Wie die Engine: an die aktuelle Position des Decks, und ohne Rückfrage,
        // ob der Platz belegt ist; ein Löschen leert den Platz.
        "setHotcue" | "clearHotcue" => {
            let platz = f["index"].as_u64().map_or(0, |n| n as usize);
            // Ein Bild ohne das Feld (ein Test, der "unbekannt" will) bekommt acht
            // leere Plätze, statt dass das Indizieren auf null abstürzt.
            if d["hotcues"].as_array().is_none_or(|a| platz >= a.len()) {
                d["hotcues"] = json!([null, null, null, null, null, null, null, null]);
            }
            d["hotcues"][platz] = if typ == "setHotcue" {
                d["positionS"].clone()
            } else {
                Value::Null
            };
        }
        "setLoop" => {
            d["loopAn"] = json!(true);
            d["loopVonS"] = f["vonS"].clone();
            d["loopBisS"] = f["bisS"].clone();
        }
        "setBeatloop" => d["loopAn"] = json!(true),
        "clearLoop" => d["loopAn"] = json!(false),
        "unloadTrack" => {
            d["hatTrack"] = json!(false);
            d["laeuft"] = json!(false);
        }
        _ => {}
    }
    if typ == "loadTrack" {
        let pfad = f["path"].as_str().unwrap_or("?");
        let name = pfad.rsplit(['/', '\\']).next().unwrap_or(pfad).to_string();
        lade_deck(bild, i, &name, false);
    }
}

/// Eine zusätzliche Wirkung eines Tests: (Befehlsart, Felder, Bild).
type Zusatzwirkung = Box<dyn Fn(&str, &Value, &mut Bild) + Send>;

/// Eine Absage, die von dem Befehl abhängt: (Befehlsart, Felder) -> die Antwort,
/// die er statt der gewöhnlichen bekommt, oder `None`. Sie darf zählen (`FnMut`).
type Ablehnung = Box<dyn FnMut(&str, &Value) -> Option<Value> + Send>;

struct PuppenZustand {
    bild: Bild,
    getrennt: Option<LeitungsFehler>,
    gesendet: Vec<(String, Value)>,
    /// Eine Antwort, die für jeden Befehl dieser Art wiederkehrt.
    antworten: HashMap<String, Value>,
    /// Antworten, die der Reihe nach verbraucht werden.
    folgen: HashMap<String, VecDeque<Value>>,
    zusatz: Option<Zusatzwirkung>,
    ablehnung: Option<Ablehnung>,
    /// Befehlsarten, deren Wirkung erst später im Spiegel steht.
    spaeter: Vec<String>,
    /// Befehlsarten, deren nächste Statusmeldung erst nach der Antwort kommt.
    status_spaeter: Vec<String>,
    /// Die zurückgehaltenen Wirkungen, in der Reihenfolge des Eintreffens.
    wartend: VecDeque<(String, Value)>,
    /// Das Journal dieser Leitung und seine Uhr (Millisekunden): Ein Test
    /// füttert es über [`Puppenleitung::journal`].
    journal: Journal,
    uhr_ms: u64,
    exportzaehler: u64,
}

pub struct Puppenleitung {
    z: Mutex<PuppenZustand>,
}

impl Puppenleitung {
    pub fn neu(bild: Bild) -> Self {
        Self {
            z: Mutex::new(PuppenZustand {
                bild,
                getrennt: None,
                gesendet: Vec::new(),
                antworten: HashMap::new(),
                folgen: HashMap::new(),
                zusatz: None,
                ablehnung: None,
                spaeter: Vec::new(),
                status_spaeter: Vec::new(),
                wartend: VecDeque::new(),
                journal: Journal::neu(0xabc, 4711),
                uhr_ms: 0,
                exportzaehler: 1000,
            }),
        }
    }

    /// Füttert das Journal von aussen (was der Draht aus dem Statusstrom macht)
    /// und stellt seine Uhr.
    pub fn journal(&self, f: impl FnOnce(&mut Journal, &mut u64)) {
        let mut z = self.z.lock().unwrap();
        let PuppenZustand {
            journal, uhr_ms, ..
        } = &mut *z;
        f(journal, uhr_ms);
    }

    /// Jeder Befehl dieser Art bekommt künftig diese Antwort.
    pub fn antwortet(&self, typ: &str, antwort: Value) {
        self.z
            .lock()
            .unwrap()
            .antworten
            .insert(typ.to_string(), antwort);
    }

    /// Die nächsten Befehle dieser Art bekommen diese Antworten der Reihe nach.
    pub fn antwortet_nacheinander(&self, typ: &str, antworten: Vec<Value>) {
        self.z
            .lock()
            .unwrap()
            .folgen
            .insert(typ.to_string(), antworten.into());
    }

    /// Eine zusätzliche Wirkung, die nach der Standardwirkung greift.
    pub fn wirkt(&self, f: impl Fn(&str, &Value, &mut Bild) + Send + 'static) {
        self.z.lock().unwrap().zusatz = Some(Box::new(f));
    }

    /// Eine Absage nach dem Wert, den ein Befehl trägt - nicht nach der Reihenfolge:
    /// Liefert `f` für (Art, Felder) eine Antwort, bekommt der Befehl sie (und
    /// wirkt, wenn es ein Fehler ist, nicht); sonst gilt die gewöhnliche Antwort.
    /// Wo ein Test genau einen Schritt einer Fahrt abweisen will (den letzten),
    /// taugt `antwortet_nacheinander` nicht: Es zählt Befehle, und eine verspätete
    /// Fahrt lässt Zwischenschritte aus.
    pub fn lehnt_ab(&self, f: impl FnMut(&str, &Value) -> Option<Value> + Send + 'static) {
        self.z.lock().unwrap().ablehnung = Some(Box::new(f));
    }

    /// Die Wirkung dieser Befehlsarten steht erst später im Spiegel: nicht in der
    /// ersten Rückmeldung nach dem Befehl, danach eine je Takt. So macht es die Engine,
    /// die `mischungGeaendert` höchstens einmal je Statustakt sendet — an der echten
    /// Engine gemessen.
    pub fn spaeter_wirken(&self, arten: &[&str]) {
        self.z.lock().unwrap().spaeter = arten.iter().map(|a| (*a).to_string()).collect();
    }

    /// Diese Befehle bestaetigt die Puppe zuerst, ohne den Statuszaehler zu
    /// erhoehen; beim naechsten Warten liefert sie Wirkung und frischen Stand.
    pub fn status_spaeter_melden(&self, arten: &[&str]) {
        self.z.lock().unwrap().status_spaeter = arten.iter().map(|a| (*a).to_string()).collect();
    }

    pub fn gesendet(&self) -> Vec<(String, Value)> {
        self.z.lock().unwrap().gesendet.clone()
    }

    /// Ändert den Stand von aussen.
    pub fn aendere(&self, f: impl FnOnce(&mut Bild)) {
        f(&mut self.z.lock().unwrap().bild);
    }

    /// Die Verbindung ist ab jetzt weg.
    pub fn trenne(&self, fehler: LeitungsFehler) {
        self.z.lock().unwrap().getrennt = Some(fehler);
    }
}

impl Leitung for Puppenleitung {
    fn bild(&self) -> Result<Bild, LeitungsFehler> {
        let z = self.z.lock().unwrap();
        match &z.getrennt {
            Some(fehler) => Err(fehler.clone()),
            None => Ok(z.bild.clone()),
        }
    }

    fn befehl(
        &self,
        typ: &str,
        felder: Value,
        _antworten: &[&str],
        _frist: Duration,
    ) -> Result<Value, LeitungsFehler> {
        let mut z = self.z.lock().unwrap();
        if let Some(fehler) = &z.getrennt {
            return Err(fehler.clone());
        }
        z.gesendet.push((typ.to_string(), felder.clone()));
        let gescriptet = z
            .ablehnung
            .as_mut()
            .and_then(|ablehnung| ablehnung(typ, &felder))
            .or_else(|| z.folgen.get_mut(typ).and_then(VecDeque::pop_front))
            .or_else(|| z.antworten.get(typ).cloned());
        let abgelehnt = gescriptet
            .as_ref()
            .is_some_and(|a| a["type"].as_str() == Some("error"));
        let status_spaeter = z.status_spaeter.iter().any(|s| s.as_str() == typ);
        if !abgelehnt {
            if status_spaeter || z.spaeter.iter().any(|s| s.as_str() == typ) {
                z.wartend.push_back((typ.to_string(), felder.clone()));
            } else {
                wirke(typ, &felder, &mut z.bild);
                if let Some(zusatz) = z.zusatz.take() {
                    zusatz(typ, &felder, &mut z.bild);
                    z.zusatz = Some(zusatz);
                }
            }
        }
        // Zeit vergeht: zwei Statusberichte, eine Rückmeldung des Spiegels.
        if !status_spaeter {
            z.bild.status_nr += 2;
            z.bild.mischung_nr += 1;
        }
        Ok(gescriptet.unwrap_or_else(|| {
            if typ == "seqPresets" {
                puppen_palette(1)
            } else if typ == "loadTrack" {
                let deck = felder["deck"].as_str().unwrap_or("a");
                let track = deck_index(deck)
                    .and_then(|i| z.bild.tracks.get(i).cloned().flatten())
                    .unwrap_or(Value::Null);
                json!({ "type": "trackLoaded", "id": 1, "deck": deck, "track": track })
            } else {
                json!({ "type": "ok", "id": 1 })
            }
        }))
    }

    fn exportiere(
        &self,
        typ: &str,
        felder: Value,
        antworten: &[&str],
        frist: Duration,
        gestartet: &dyn Fn(ExportBezug),
    ) -> Result<Value, LeitungsFehler> {
        let antwort = self.befehl(typ, felder, antworten, frist)?;
        let bezug = {
            let mut z = self.z.lock().unwrap();
            z.exportzaehler += 1;
            ExportBezug {
                export_id: z.exportzaehler,
                art: if typ == "seqRendern" {
                    "muster"
                } else {
                    "schnitt"
                }
                .into(),
                sitzung: z.bild.hello.sitzung,
                auftrag: 1,
                verbindung: z.bild.verbindung,
            }
        };
        // Der Rumpf ist wie bei einer sehr schnellen Engine schon verfuegbar;
        // die Startquittung wird dennoch vor der Endantwort zugestellt.
        gestartet(bezug);
        Ok(antwort)
    }

    fn export_abbrechen(
        &self,
        bezug: &ExportBezug,
        _frist: Duration,
    ) -> Result<Value, LeitungsFehler> {
        let mut z = self.z.lock().unwrap();
        if z.getrennt.is_some()
            || z.bild.verbindung != bezug.verbindung
            || z.bild.hello.sitzung != bezug.sitzung
        {
            return Err(LeitungsFehler::Abgerissen);
        }
        z.gesendet.push((
            "exportAbbrechen".into(),
            json!({ "exportId": bezug.export_id }),
        ));
        Ok(z.antworten.get("exportAbbrechen").cloned().unwrap_or_else(|| json!({
            "type": "exportAbbruch", "id": 1, "exportId": bezug.export_id, "ergebnis": "angenommen"
        })))
    }

    fn warte(&self, bis: &dyn Fn(&Bild) -> bool, _frist: Duration) -> Result<Bild, LeitungsFehler> {
        let mut z = self.z.lock().unwrap();
        if let Some(fehler) = &z.getrennt {
            return Err(fehler.clone());
        }
        // Ein Takt vergeht je Runde. Ohne zurückgehaltene Wirkungen ist es eine Runde.
        let runden = z.wartend.len() + 1;
        for runde in 1..=runden {
            let spaeterer_status = z
                .wartend
                .iter()
                .position(|(typ, _)| z.status_spaeter.iter().any(|status_typ| status_typ == typ));
            if let Some(index) = spaeterer_status {
                let (typ, felder) = z.wartend.remove(index).unwrap();
                wirke(&typ, &felder, &mut z.bild);
                if let Some(zusatz) = z.zusatz.take() {
                    zusatz(&typ, &felder, &mut z.bild);
                    z.zusatz = Some(zusatz);
                }
            }
            z.bild.status_nr += 2;
            z.bild.mischung_nr += 1;
            if spaeterer_status.is_none()
                && runde >= 2
                && let Some((typ, felder)) = z.wartend.pop_front()
            {
                wirke(&typ, &felder, &mut z.bild);
            }
            if bis(&z.bild) {
                return Ok(z.bild.clone());
            }
        }
        Err(LeitungsFehler::Frist)
    }

    fn verlauf(&self, marke: Option<&str>, sparte: Option<Sparte>, max: usize) -> Value {
        let mut z = self.z.lock().unwrap();
        let jetzt = z.uhr_ms;
        z.journal.auszug(marke, sparte, max, jetzt)
    }
}

/// Ein Dienst mit dieser Leitung und einem leeren Puppenmotor.
pub fn dienst_mit_leitung(leitung: Arc<Puppenleitung>, rechte: Rechte) -> Dienst {
    Dienst::neu(Arc::new(Puppenmotor::default()), leitung, rechte, 4711)
}
