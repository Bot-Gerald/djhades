//! `beat_formen` (Recht `spielen`) und `beat_sichern` (`bearbeiten`): was ein
//! Produzent am Beat stellt, nachdem Klang und Zeilen stehen.
//!
//! `sequenzer_muster` setzt Schritte, `sequenzer_klang` den Klang,
//! `sequenzer_transport` Tempo und Lauf. Hier steht der Rest der Engine, nach
//! Absicht geordnet:
//!
//! - Struktur: Stimmenzahl (`seqVoices`), eine Stimme füllen (`seqFill`) oder
//!   von einer anderen kopieren (`seqCopy`), Ratschen je Schritt
//!   (`seqStepRatchet`), ein gesichertes Muster laden (`seqLoad`).
//! - Gefühl: Swing (`seqSwing`), Humanize (`seqHumanize`), die Rampe
//!   (`seqAutomation`), Spielweise je Stimme (`seqSpielweise`), Choke-Gruppen
//!   (`seqChoke`), die Tonhöhe der ganzen Bass-Stimme (`seqNote`).

use serde_json::{Map, Value, json};

use crate::Dienst;
use crate::beat::{
    bearbeiteter_platz_belegt, namen_aus, schema_seq_deck, stimme_belegt, traegt_clip,
};
use crate::beat_verstehen::beat_bild;
use crate::effekt::{RAUM_MAX, echo_zeit_s, nachhall_hoechstens};
use crate::live::{Setzung, WIRKUNG_FRIST, bool_arg, eq_grenze, im_bereich, zahl_arg};
use crate::sequenzer::{
    PEGEL_MIN_DB, SCHRITTE, STIMMEN_ENGINE, stimme_aus_text, stimme_name, stimme_wert,
    stimmen_anzahl,
};
use crate::ws::Bild;
use crate::zaehlung::SCHRITT;
use crate::zustand::runde;

/// Der höchste Pegel des Instruments, den der Agent stellt.
const PEGEL_MAX_DB: f64 = 0.0;
/// Um so viel hebt der Agent den Hörpegel auf einmal.
const LAUTER_DB: f64 = 6.0;
const BEFEHLE_MAX: usize = 200;
const SPIELWEISEN: [&str; 4] = ["poly", "mono", "legato", "glide"];
const FILTERARTEN: [&str; 4] = ["sweep", "lp", "hp", "bp"];
const BAENDER: [(&str, &str, usize); 3] =
    [("tief", "low", 0), ("mitte", "mid", 1), ("hoch", "high", 2)];
const FELDER: [&str; 9] = [
    "stimmenzahl",
    "swing",
    "humanize",
    "rampe",
    "pegelDb",
    "bassNote",
    "effektpaar",
    "stimmen",
    "laden",
];
const STIMMEN_FELDER: [&str; 9] = [
    "klang",
    "fuellen",
    "kopierenVon",
    "ratschen",
    "choke",
    "spielweise",
    "sustain",
    "eq",
    "filter",
];

pub fn schema_formen() -> Value {
    json!({
        "type": "object",
        "properties": {
            "seqDeck": schema_seq_deck(),
            "stimmenzahl": {
                "type": "integer",
                "minimum": 1, "maximum": STIMMEN_ENGINE,
                "description": "Wie viele Stimmen der Sequenzer führt, 1 bis 64. Mehr geht \
                                immer; weniger nur, wenn die wegfallenden leer sind."
            },
            "swing": {
                "type": "number",
                "description": "0.5 gerade, 0.6667 Triole, höchstens 0.75: Die ungeraden \
                                Sechzehntel schleppen."
            },
            "humanize": {
                "type": "object",
                "description": "ms (0 bis 30, der Schlag schleppt zufällig) und velocity (0 bis \
                                0.5, die Stärke streut).",
                "properties": { "ms": { "type": "number" }, "velocity": { "type": "number" } }
            },
            "rampe": {
                "type": "object",
                "description": "Die Zwei-Punkt-Rampe des bearbeiteten Musters: an, ziel \
                                (bassFilter oder lautstaerke), von und bis (0 bis 1), abSchritt \
                                (1 bis 16), laenge (1 bis 16 Sechzehntel).",
                "properties": {
                    "an": { "type": "boolean" },
                    "ziel": { "type": "string", "enum": ["bassFilter", "lautstaerke"] },
                    "von": { "type": "number" }, "bis": { "type": "number" },
                    "abSchritt": { "type": "integer" }, "laenge": { "type": "integer" }
                }
            },
            "pegelDb": {
                "type": "number",
                "description": "Wie laut der Mensch das Studio hört, -60 bis 0 dB; keine Datei trägt es. Leiser geht immer, lauter \
                                höchstens 6 dB je Ruf. Wie laut eine Stimme im Beat steht, stellt sequenzer_klang."
            },
            "bassNote": {
                "type": "integer",
                "description": "Setzt ALLE Schritte der Bass-Stimme auf diese Tonhöhe (MIDI 24 \
                                bis 60). Einzelne Schritte: sequenzer_muster."
            },
            "effektpaar": {
                "type": "object",
                "description": "Der eine Effekt, in den die Stimmen senden (send in \
                                sequenzer_klang): art echo (beats = Notenwert, 0.5 eine Achtel \
                                zum Tempo des Sequenzers; nachhallS) oder hall (raum, höchstens \
                                0.5); daempfung 0 bis 1.",
                "properties": {
                    "art": { "type": "string", "enum": ["echo", "hall"] },
                    "beats": { "type": "number" }, "nachhallS": { "type": "number" },
                    "raum": { "type": "number" }, "daempfung": { "type": "number" }
                }
            },
            "laden": {
                "type": "string",
                "description": "Lädt ein gesichertes Muster (Name aus beat_verstehen, bereich \
                                ablage) auf den bearbeiteten Platz - nur wenn er leer ist."
            },
            "stimmen": {
                "type": "object",
                "description": "Je Stimme (kick, snare, hihat, bass oder die Nummer der Spur): \
                                klang (kick, snare, hihat, bass, sub, acid, epiano, pad, lead, \
                                pluck, clap, tom, rim, cowbell, metalhat, noise, stumm - ohne \
                                Preset), fuellen {jeder, versatz} (jeder 4 = Viertel; ersetzt \
                                die Zeile), kopierenVon (eine andere Stimme), ratschen {Schritt: \
                                1 bis 4 Auslösungen}, choke (0 keine, 1 bis 4: Stimmen einer \
                                Gruppe schneiden einander ab), spielweise (poly, mono, legato, \
                                glide), sustain, eq {tief, mitte, hoch} (0 bis 0.5, 0.5 \
                                neutral), filter {stellung -1 bis 1, guete, typ sweep/lp/hp/bp}.",
                "additionalProperties": { "type": "object" }
            }
        }
    })
}

pub fn schema_sichern() -> Value {
    json!({
        "type": "object",
        "properties": {
            "name": {
                "type": "string",
                "description": "Der Name, unter dem das bearbeitete Muster gesichert wird \
                                (höchstens 48 Zeichen). Er muss NEU sein."
            },
            "seqDeck": schema_seq_deck()
        },
        "required": ["name"]
    })
}

/// Der geprüfte Aufruf: die Befehle in ihrer Folge und was danach gelten soll.
#[derive(Debug, Clone, PartialEq)]
pub struct FormPlan {
    pub befehle: Vec<Setzung>,
    pub laden: Option<String>,
    /// Was der Bericht danach zeigen soll: (Pfad im Sequenzer-Bericht, Sollwert).
    pub erwartet: Vec<(String, f64)>,
}

fn objekt_von<'a>(wert: &'a Value, was: &str) -> Result<&'a Map<String, Value>, String> {
    wert.as_object()
        .ok_or_else(|| format!("{was} ist ein Objekt."))
}

fn fremdes(objekt: &Map<String, Value>, erlaubt: &[&str], was: &str) -> Result<(), String> {
    match objekt.keys().find(|k| !erlaubt.contains(&k.as_str())) {
        Some(fremd) => Err(format!(
            "{was} kennt {fremd:?} nicht. Erlaubt sind {}.",
            erlaubt.join(", ")
        )),
        None => Ok(()),
    }
}

fn ganzzahl(wert: &Value, was: &str, min: i64, max: i64) -> Result<i64, String> {
    wert.as_i64()
        .filter(|n| (min..=max).contains(n))
        .ok_or_else(|| format!("{was} ist eine ganze Zahl von {min} bis {max}."))
}

fn stimme_planen(
    schluessel: &str,
    spec: &Value,
    bild: &Bild,
    anzahl: usize,
    aus: &mut FormPlan,
) -> Result<(), String> {
    let index = stimme_aus_text(schluessel, anzahl)?;
    let name = stimme_name(index);
    let stimme = stimme_wert(index);
    let objekt = objekt_von(spec, &format!("stimmen.{schluessel}"))?;
    fremdes(objekt, &STIMMEN_FELDER, &format!("stimmen.{schluessel}"))?;
    let feld = |wort: &str| objekt.get(wort).filter(|w| !w.is_null());
    let mut neu = |typ: &'static str, felder: Value| aus.befehle.push(Setzung { typ, felder });

    if let Some(klang) = feld("klang") {
        let Some(wort) = klang.as_str().filter(|w| !w.is_empty() && w.len() <= 20) else {
            return Err(format!(
                "{name}: klang ist ein Wort (kick, snare, sub, pad, stumm ...)."
            ));
        };
        neu("seqKlang", json!({ "stimme": stimme, "klang": wort }));
    }
    if let Some(von) = feld("kopierenVon") {
        let quelle = match von {
            Value::String(text) => stimme_aus_text(text, anzahl)?,
            Value::Number(n) => stimme_aus_text(&n.to_string(), anzahl)?,
            _ => return Err(format!("{name}: kopierenVon ist eine Stimme.")),
        };
        if quelle == index {
            return Err(format!("{name}: kopierenVon nennt dieselbe Stimme."));
        }
        neu(
            "seqCopy",
            json!({ "von": stimme_wert(quelle), "nach": stimme }),
        );
    }
    if let Some(fuellen) = feld("fuellen") {
        let f = objekt_von(fuellen, &format!("{name}: fuellen"))?;
        fremdes(f, &["jeder", "versatz"], &format!("{name}: fuellen"))?;
        let jeder = ganzzahl(
            f.get("jeder").unwrap_or(&Value::Null),
            &format!("{name}: fuellen.jeder"),
            1,
            16,
        )?;
        let versatz = match f.get("versatz").filter(|v| !v.is_null()) {
            None => 0,
            Some(v) => ganzzahl(v, &format!("{name}: fuellen.versatz"), 0, 15)?,
        };
        neu(
            "seqFill",
            json!({ "stimme": stimme, "jeder": jeder, "versatz": versatz }),
        );
    }
    if let Some(ratschen) = feld("ratschen") {
        let r = objekt_von(ratschen, &format!("{name}: ratschen (Schritt: Anzahl)"))?;
        for (schritt, wert) in r {
            let stelle = SCHRITT.index_aus_text(schritt, "ratschen")?;
            let zahl = ganzzahl(wert, &format!("{name}: ratschen.{schritt}"), 1, 4)?;
            neu(
                "seqStepRatchet",
                json!({ "stimme": stimme, "schritt": stelle, "anzahl": zahl }),
            );
        }
    }
    if let Some(choke) = feld("choke") {
        let gruppe = ganzzahl(choke, &format!("{name}: choke"), 0, 4)?;
        neu("seqChoke", json!({ "stimme": stimme, "gruppe": gruppe }));
        aus.erwartet
            .push((format!("/choke/{index}"), gruppe as f64));
    }
    let sustain = match objekt.get("sustain") {
        None | Some(Value::Null) => None,
        Some(Value::Bool(b)) => Some(*b),
        Some(_) => return Err(format!("{name}: sustain ist wahr oder falsch.")),
    };
    match feld("spielweise") {
        Some(Value::String(modus)) if SPIELWEISEN.contains(&modus.as_str()) => {
            let mut felder = json!({ "stimme": stimme, "modus": modus });
            if let Some(halt) = sustain {
                felder["sustain"] = json!(halt);
            }
            neu("seqSpielweise", felder);
        }
        Some(_) => {
            return Err(format!(
                "{name}: spielweise ist eines von {}.",
                SPIELWEISEN.join(", ")
            ));
        }
        None if sustain.is_some() => {
            return Err(format!(
                "{name}: sustain braucht spielweise daneben (die Engine nimmt beides zusammen)."
            ));
        }
        None => {}
    }
    if let Some(eq) = feld("eq") {
        let e = objekt_von(eq, &format!("{name}: eq"))?;
        fremdes(e, &["tief", "mitte", "hoch"], &format!("{name}: eq"))?;
        let isolator = bild
            .status
            .pointer(&format!("/sequenzer/kanalzug/seqStimmeIsolator/{index}"))
            .and_then(Value::as_bool)
            .unwrap_or(true);
        for (wort, band, stelle) in BAENDER {
            let Some(wert) = zahl_arg(eq, wort)? else {
                continue;
            };
            let was = format!("{name}: eq.{wort}");
            let wert = eq_grenze(&was, im_bereich(&was, wert, 0.0, 1.0, "")?)?;
            neu(
                "seqVoiceEq",
                json!({ "stimme": stimme, "band": band, "wert": wert, "isolator": isolator }),
            );
            aus.erwartet
                .push((format!("/kanalzug/seqStimmeEq/{index}/{stelle}"), wert));
        }
    }
    if let Some(filter) = feld("filter") {
        let f = objekt_von(filter, &format!("{name}: filter"))?;
        fremdes(f, &["stellung", "guete", "typ"], &format!("{name}: filter"))?;
        let Some(stellung) = zahl_arg(filter, "stellung")? else {
            return Err(format!(
                "{name}: filter braucht stellung (-1 bis 1, 0 neutral)."
            ));
        };
        let stellung = im_bereich(&format!("{name}: filter.stellung"), stellung, -1.0, 1.0, "")?;
        let guete = match zahl_arg(filter, "guete")? {
            Some(g) => im_bereich(&format!("{name}: filter.guete"), g, 0.5, 8.0, "")?,
            None => bild
                .status
                .pointer(&format!("/sequenzer/kanalzug/seqStimmeGuete/{index}"))
                .and_then(Value::as_f64)
                .unwrap_or(0.707),
        };
        let mut felder = json!({ "stimme": stimme, "stellung": stellung, "guete": guete });
        match f.get("typ").filter(|t| !t.is_null()) {
            None => {}
            Some(Value::String(typ)) if FILTERARTEN.contains(&typ.as_str()) => {
                felder["typ"] = json!(typ);
            }
            Some(_) => {
                return Err(format!(
                    "{name}: filter.typ ist eines von {}.",
                    FILTERARTEN.join(", ")
                ));
            }
        }
        neu("seqVoiceFilter", felder);
        aus.erwartet
            .push((format!("/kanalzug/seqStimmeFilter/{index}"), stellung));
    }
    Ok(())
}

/// Zerlegt einen Aufruf von `beat_formen` und prüft alles, bevor etwas
/// gesendet wird. `args` trägt kein `seqDeck` mehr, `bild` ist adressiert.
pub fn plane_formen(args: &Value, bild: &Bild) -> Result<FormPlan, String> {
    let objekt = objekt_von(args, "beat_formen erwartet ein Objekt; es")?;
    fremdes(objekt, &FELDER, "beat_formen")?;
    let mut plan = FormPlan {
        befehle: Vec::new(),
        laden: None,
        erwartet: Vec::new(),
    };
    let feld = |wort: &str| objekt.get(wort).filter(|w| !w.is_null());
    let mut anzahl = stimmen_anzahl(bild);

    if let Some(name) = feld("laden") {
        let Some(name) = name.as_str().map(str::trim).filter(|n| !n.is_empty()) else {
            return Err("laden ist der Name eines gesicherten Musters.".into());
        };
        if bearbeiteter_platz_belegt(bild) {
            return Err(
                "platz_belegt: Im bearbeiteten Platz stehen Schritte, und laden ersetzte sie. \
                 Wähle mit sequenzer_muster einen leeren Platz - oder nimm ueberschreiben \
                 (musterLaden), dort wird der Mensch gefragt. Gesendet wurde nichts."
                    .into(),
            );
        }
        plan.laden = Some(name.to_string());
    }
    if let Some(wert) = feld("stimmenzahl") {
        let neu = usize::try_from(ganzzahl(wert, "stimmenzahl", 1, STIMMEN_ENGINE as i64)?)
            .unwrap_or(anzahl);
        if let Some(weg) = (neu..anzahl).find(|i| stimme_belegt(bild, *i) || traegt_clip(bild, *i))
        {
            return Err(format!(
                "stimmen_belegt: Stimme {} trägt Schritte oder ein Sample und fiele mit \
                 stimmenzahl {neu} weg. Das kann nur ueberschreiben (stimmenzahlSenken), dort \
                 wird der Mensch gefragt. Gesendet wurde nichts.",
                stimme_name(weg)
            ));
        }
        plan.befehle.push(Setzung {
            typ: "seqVoices",
            felder: json!({ "anzahl": neu }),
        });
        plan.erwartet.push(("/stimmen".into(), neu as f64));
        anzahl = neu;
    }
    if let Some(stimmen) = feld("stimmen") {
        for (schluessel, spec) in objekt_von(stimmen, "stimmen")? {
            stimme_planen(schluessel, spec, bild, anzahl, &mut plan)?;
        }
    }
    if let Some(swing) = zahl_arg(args, "swing")? {
        let swing = im_bereich("swing", swing, 0.5, 0.75, "")?;
        plan.befehle.push(Setzung {
            typ: "seqSwing",
            felder: json!({ "anteil": swing }),
        });
        plan.erwartet.push(("/swing".into(), swing));
    }
    if let Some(h) = feld("humanize") {
        fremdes(objekt_von(h, "humanize")?, &["ms", "velocity"], "humanize")?;
        let alt = |pfad: &str| {
            bild.status
                .pointer(&format!("/sequenzer/{pfad}"))
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
        };
        let ms = match zahl_arg(h, "ms")? {
            Some(ms) => im_bereich("humanize.ms", ms, 0.0, 30.0, " ms")?,
            None => alt("humanizeMs"),
        };
        let velocity = match zahl_arg(h, "velocity")? {
            Some(v) => im_bereich("humanize.velocity", v, 0.0, 0.5, "")?,
            None => alt("humanizeVelocity"),
        };
        plan.befehle.push(Setzung {
            typ: "seqHumanize",
            felder: json!({ "ms": ms, "velocity": velocity }),
        });
        plan.erwartet.push(("/humanizeMs".into(), ms));
    }
    if let Some(r) = feld("rampe") {
        let o = objekt_von(r, "rampe")?;
        fremdes(
            o,
            &["an", "ziel", "von", "bis", "abSchritt", "laenge"],
            "rampe",
        )?;
        let alt = &bild.status["sequenzer"]["automation"];
        let an = bool_arg(r, "an")?.unwrap_or(true);
        let ziel = match o.get("ziel").filter(|z| !z.is_null()) {
            Some(Value::String(z)) if ["bassFilter", "lautstaerke"].contains(&z.as_str()) => {
                z.clone()
            }
            Some(_) => return Err("rampe.ziel ist bassFilter oder lautstaerke.".into()),
            None => alt["ziel"].as_str().unwrap_or("bassFilter").to_string(),
        };
        let anteil = |wort: &str, vorgabe: f64| -> Result<f64, String> {
            match zahl_arg(r, wort)? {
                Some(x) => im_bereich(&format!("rampe.{wort}"), x, 0.0, 1.0, ""),
                None => Ok(alt[wort].as_f64().unwrap_or(vorgabe)),
            }
        };
        let start = match o.get("abSchritt").filter(|s| !s.is_null()) {
            Some(wert) => SCHRITT.index_aus(wert, "rampe.abSchritt")?,
            None => alt["start"].as_u64().map_or(0, |n| n as usize),
        };
        let laenge = match o.get("laenge").filter(|l| !l.is_null()) {
            Some(wert) => ganzzahl(wert, "rampe.laenge", 1, SCHRITTE as i64)?,
            None => alt["laenge"].as_i64().unwrap_or(SCHRITTE as i64),
        };
        plan.befehle.push(Setzung {
            typ: "seqAutomation",
            felder: json!({
                "an": an, "ziel": ziel, "von": anteil("von", 0.0)?, "bis": anteil("bis", 1.0)?,
                "start": start, "laenge": laenge,
            }),
        });
    }
    if let Some(db) = zahl_arg(args, "pegelDb")? {
        if db > PEGEL_MAX_DB {
            return Err(format!(
                "pegelDb: {db} dB ist über der Grenze, die für dich gilt (höchstens \
                 {PEGEL_MAX_DB} dB). Gesendet wurde nichts."
            ));
        }
        let db = im_bereich("pegelDb", db, PEGEL_MIN_DB, PEGEL_MAX_DB, " dB")?;
        let jetzt = bild.mischung.as_ref().and_then(|m| m["seqGainDb"].as_f64());
        if let Some(jetzt) = jetzt.filter(|jetzt| db > jetzt + LAUTER_DB) {
            return Err(format!(
                "pegelDb ist der Hörpegel des Menschen, und er steht auf {} dB. Leiser geht immer, lauter höchstens {LAUTER_DB} dB \
                 auf einmal. Gesendet wurde nichts.",
                crate::zustand::runde(jetzt, 1)
            ));
        }
        plan.befehle.push(Setzung {
            typ: "seqGain",
            felder: json!({ "gainDb": db }),
        });
    }
    if let Some(note) = feld("bassNote") {
        let note = ganzzahl(note, "bassNote", 24, 60)?;
        plan.befehle.push(Setzung {
            typ: "seqNote",
            felder: json!({ "note": note }),
        });
        plan.erwartet.push(("/note".into(), note as f64));
    }
    if let Some(fx) = feld("effektpaar") {
        let o = objekt_von(fx, "effektpaar")?;
        fremdes(
            o,
            &["art", "beats", "nachhallS", "raum", "daempfung"],
            "effektpaar",
        )?;
        let k = &bild.status["sequenzer"]["kanalzug"];
        let art = match o.get("art").filter(|a| !a.is_null()) {
            Some(Value::String(a)) if a == "echo" || a == "hall" => a.clone(),
            Some(_) => return Err("effektpaar.art ist echo oder hall.".into()),
            None => k["seqFxTyp"].as_str().unwrap_or("echo").to_string(),
        };
        let beats = match zahl_arg(fx, "beats")? {
            Some(b) => im_bereich("effektpaar.beats", b, 0.0625, 8.0, "")?,
            None => k["seqFxBeats"].as_f64().unwrap_or(0.5),
        };
        let daempfung = match zahl_arg(fx, "daempfung")? {
            Some(d) => im_bereich("effektpaar.daempfung", d, 0.0, 1.0, "")?,
            None => k["seqFxDaempfung"].as_f64().unwrap_or(0.5),
        };
        let laenge = if art == "hall" {
            let raum = zahl_arg(fx, "raum")?.unwrap_or(0.3);
            if raum > RAUM_MAX {
                return Err(format!(
                    "effektpaar.raum: {raum} ist über der Grenze, die für dich gilt (höchstens \
                     {RAUM_MAX}). Gesendet wurde nichts."
                ));
            }
            im_bereich("effektpaar.raum", raum, 0.0, RAUM_MAX, "")?
        } else {
            // Die Rückkopplung des Echos folgt aus Echozeit und Nachhallzeit: Über
            // 0,5 (jede Wiederholung mindestens 6 dB leiser) geht der Agent nicht.
            let bpm = bild.status["sequenzer"]["bpm"].as_f64().unwrap_or(120.0);
            let hoechstens = nachhall_hoechstens(echo_zeit_s(bpm, beats));
            let nachhall = zahl_arg(fx, "nachhallS")?.unwrap_or_else(|| hoechstens.min(1.0));
            if nachhall > hoechstens {
                return Err(format!(
                    "effektpaar.nachhallS: {nachhall} s ergäbe bei {beats} Beats und {} BPM eine \
                     Rückkopplung über 0.5. Für dich gilt höchstens {} s. Gesendet wurde nichts.",
                    runde(bpm, 1),
                    runde(hoechstens, 2)
                ));
            }
            im_bereich("effektpaar.nachhallS", nachhall, 0.0, 20.0, " s")?
        };
        plan.befehle.push(Setzung {
            typ: "seqFx",
            felder: json!({ "typ": art, "beats": beats, "laenge": laenge, "daempfung": daempfung }),
        });
    }
    if plan.befehle.is_empty() && plan.laden.is_none() {
        return Err(format!(
            "beat_formen hat nichts zu tun: Nenne eines von {}.",
            FELDER.join(", ")
        ));
    }
    if plan.befehle.len() > BEFEHLE_MAX {
        return Err(format!(
            "Das wären {} Befehle; ein Ruf sendet höchstens {BEFEHLE_MAX}. Teile ihn.",
            plan.befehle.len()
        ));
    }
    Ok(plan)
}

pub fn form_abweichungen(bild: &Bild, erwartet: &[(String, f64)]) -> Vec<String> {
    let s = &bild.status["sequenzer"];
    erwartet
        .iter()
        .filter_map(|(pfad, soll)| {
            let ist = s.pointer(pfad).and_then(Value::as_f64);
            (!ist.is_some_and(|x| (x - soll).abs() < 0.006)).then(|| {
                format!(
                    "{}: gewünscht {soll}, gemeldet {}",
                    pfad.trim_start_matches('/'),
                    ist.map_or("nichts".to_string(), |x| runde(x, 3).to_string())
                )
            })
        })
        .collect()
}

impl Dienst {
    pub(crate) fn beat_formen(&self, args: &Value) -> Value {
        self.an_adresse(args, |dienst, ohne, adresse| {
            dienst.beat_formen_hier(ohne, adresse)
        })
    }

    fn beat_formen_hier(&self, args: &Value, adresse: &str) -> Value {
        let bild = match self.leitung_bild() {
            Ok(bild) => bild,
            Err(fehler) => return fehler,
        };
        let plan = match plane_formen(args, &bild) {
            Ok(plan) => plan,
            Err(satz) => {
                let status = satz
                    .split(':')
                    .next()
                    .filter(|w| ["platz_belegt", "stimmen_belegt"].contains(w));
                return self.live_fehler(&satz, status.unwrap_or("ungueltig"));
            }
        };
        let mut gesendet = 0usize;
        let gesamt = plan.befehle.len() + usize::from(plan.laden.is_some());
        if let Some(name) = &plan.laden {
            if let Err(fehler) =
                self.beat_frage("seqLoad", json!({ "name": name }), &["ok", "error"])
            {
                return fehler;
            }
            gesendet += 1;
        }
        match self.sende_folge(&plan.befehle, gesendet, gesamt) {
            Ok(n) => gesendet += n,
            Err(fehler) => return fehler,
        }
        self.beat_antwort(&bild, adresse, gesendet, &plan.erwartet, Map::new())
    }

    pub(crate) fn beat_antwort(
        &self,
        vorher: &Bild,
        adresse: &str,
        gesendet: usize,
        erwartet: &[(String, f64)],
        mehr: Map<String, Value>,
    ) -> Value {
        let danach = self
            .leitung
            .warte(
                &|b| b.status_nr > vorher.status_nr && form_abweichungen(b, erwartet).is_empty(),
                WIRKUNG_FRIST,
            )
            .ok()
            .or_else(|| self.leitung.bild().ok())
            .unwrap_or_else(|| vorher.clone());
        let mut aus = mehr;
        aus.insert("gesendet".into(), json!(gesendet));
        aus.insert("beat".into(), beat_bild(&danach, adresse));
        let abweichend = form_abweichungen(&danach, erwartet);
        if !abweichend.is_empty() {
            aus.insert("abweichungen".into(), json!(abweichend));
        }
        self.werkzeug_ok("", None, "ok", Value::Object(aus))
    }

    /// Antwortet auf den engen Clip-Rueckweg, ohne einen alten Bericht als
    /// frisch auszugeben, wenn nach der bestaetigten Engine-Antwort noch kein
    /// neuer Statusbericht angekommen ist.
    pub(crate) fn beat_rueckweg_antwort(
        &self,
        bild: Option<&Bild>,
        vorher_status_nr: u64,
        adresse: &str,
        mehr: Map<String, Value>,
    ) -> Value {
        let mut aus = mehr;
        aus.insert("gesendet".into(), json!(1));
        aus.insert("statusNrVorher".into(), json!(vorher_status_nr));
        aus.insert("statusFrisch".into(), json!(bild.is_some()));
        if let Some(bild) = bild {
            aus.insert("statusNr".into(), json!(bild.status_nr));
            aus.insert("beat".into(), beat_bild(bild, adresse));
        } else {
            aus.insert("statusAusstehend".into(), json!(true));
        }
        self.werkzeug_ok("", None, "ok", Value::Object(aus))
    }

    /// `ueberschreiben` mit `stimmenzahlSenken`.
    pub(crate) fn beat_stimmenzahl_senken(&self, args: &Value) -> Value {
        self.an_adresse(args, |dienst, ohne, adresse| {
            let bild = match dienst.leitung_bild() {
                Ok(bild) => bild,
                Err(fehler) => return fehler,
            };
            let neu = match ohne
                .get("anzahl")
                .ok_or_else(|| "stimmenzahlSenken braucht anzahl (1 bis 64).".to_string())
                .and_then(|w| ganzzahl(w, "anzahl", 1, STIMMEN_ENGINE as i64))
            {
                Ok(n) => n,
                Err(satz) => return dienst.live_fehler(&satz, "ungueltig"),
            };
            let vorher = stimmen_anzahl(&bild);
            let weg: Vec<String> = (usize::try_from(neu).unwrap_or(vorher)..vorher)
                .filter(|i| stimme_belegt(&bild, *i) || traegt_clip(&bild, *i))
                .map(stimme_name)
                .collect();
            if let Err(fehler) = dienst.beat_sende("seqVoices", json!({ "anzahl": neu })) {
                return fehler;
            }
            let mut mehr = Map::new();
            mehr.insert("vorher".into(), json!(vorher));
            mehr.insert("warenBelegt".into(), json!(weg));
            dienst.beat_antwort(&bild, adresse, 1, &[("/stimmen".into(), neu as f64)], mehr)
        })
    }

    /// `ueberschreiben` mit `musterLaden`: lädt auch auf einen belegten Platz.
    pub(crate) fn beat_muster_laden(&self, args: &Value) -> Value {
        self.an_adresse(args, |dienst, ohne, adresse| {
            let Some(name) = ohne.get("name").and_then(Value::as_str).map(str::trim) else {
                return dienst.live_fehler("musterLaden braucht name.", "ungueltig");
            };
            let bild = match dienst.leitung_bild() {
                Ok(bild) => bild,
                Err(fehler) => return fehler,
            };
            let war_belegt = bearbeiteter_platz_belegt(&bild);
            if let Err(fehler) =
                dienst.beat_frage("seqLoad", json!({ "name": name }), &["ok", "error"])
            {
                return fehler;
            }
            let mut mehr = Map::new();
            mehr.insert("warBelegt".into(), json!(war_belegt));
            dienst.beat_antwort(&bild, adresse, 1, &[], mehr)
        })
    }

    // ── beat_sichern ──────────────────────────────────────────────────────

    pub(crate) fn beat_sichern(&self, args: &Value) -> Value {
        self.beat_sichern_mit(args, false)
    }

    /// Sichert das bearbeitete Muster (`seqSave`). Ohne `ersetzen` nur unter einem
    /// neuen Namen.
    pub(crate) fn beat_sichern_mit(&self, args: &Value, ersetzen: bool) -> Value {
        self.an_adresse(args, |dienst, ohne, adresse| {
            let Some(name) = ohne
                .get("name")
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|n| !n.is_empty() && n.chars().count() <= 48)
            else {
                return dienst.live_fehler(
                    "Sichern braucht name: höchstens 48 Zeichen, nicht leer.",
                    "ungueltig",
                );
            };
            let vorhanden = match dienst.muster_namen() {
                Ok(namen) => namen.iter().any(|n| n == name),
                Err(fehler) => return fehler,
            };
            if vorhanden && !ersetzen {
                return dienst.live_fehler(
                    &format!(
                        "Das Muster {name:?} gibt es schon: Sichern ersetzte es. Wähle einen \
                         neuen Namen - oder nimm ueberschreiben (musterSichernErsetzen), dort \
                         wird der Mensch gefragt. Gesendet wurde nur die Abfrage der Liste."
                    ),
                    "name_belegt",
                );
            }
            let ereignis = match dienst.beat_frage(
                "seqSave",
                json!({ "name": name }),
                &["musterListe", "error"],
            ) {
                Ok(ereignis) => ereignis,
                Err(fehler) => return fehler,
            };
            let namen = namen_aus(&ereignis);
            let mut mehr = json!({
                "gesichert": name,
                "ersetzt": vorhanden,
                "gesamt": namen.len(),
            });
            if adresse != "global" {
                mehr["seqDeck"] = json!(adresse);
            }
            if !namen.iter().any(|n| n == name) {
                mehr["abweichungen"] = json!([format!(
                    "Die Engine hat das Sichern angenommen, ihre Liste nennt {name:?} aber nicht."
                )]);
            }
            dienst.werkzeug_ok("", None, "ok", mehr)
        })
    }

    /// `ueberschreiben` mit `musterDateiLoeschen` (`seqDelete`).
    pub(crate) fn beat_muster_datei_loeschen(&self, args: &Value) -> Value {
        let Some(name) = args.get("name").and_then(Value::as_str).map(str::trim) else {
            return self.live_fehler("musterDateiLoeschen braucht name.", "ungueltig");
        };
        match self.beat_frage(
            "seqDelete",
            json!({ "name": name }),
            &["musterListe", "error"],
        ) {
            Ok(ereignis) => {
                let namen = namen_aus(&ereignis);
                self.werkzeug_ok(
                    "",
                    None,
                    "ok",
                    json!({ "geloescht": name, "gesamt": namen.len() }),
                )
            }
            Err(fehler) => fehler,
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Recht;
    use crate::beat::testbild::*;
    use crate::testhilfe::{bild_mit, rechte_ohne, rufe, sequenzer_leer};

    #[test]
    fn mcp_seq64_formen_16_bis_64_und_65_vor_jedem_befehl() {
        let mut bild = bild_mit(2);
        bild.status["sequenzer"] = sequenzer_leer(64);
        for n in [16, 17, 31, 32, 33, 63, 64] {
            let plan = plane_formen(&json!({"stimmenzahl":n}), &bild).unwrap();
            assert_eq!(plan.befehle[0].typ, "seqVoices");
            assert_eq!(plan.befehle[0].felder["anzahl"], n);
        }
        let (dienst, leitung) = mit(bild);
        let (_, fehler) = rufe(
            &dienst,
            "beat_formen",
            json!({"stimmenzahl":65,"swing":0.6}),
        );
        assert!(fehler);
        assert!(
            leitung.gesendet().is_empty(),
            "Auch Swing darf nicht vorab hinausgehen"
        );
        assert_eq!(schema_formen()["properties"]["stimmenzahl"]["maximum"], 64);
    }

    fn felder_von(leitung: &crate::testhilfe::Puppenleitung, typ: &str) -> Vec<Value> {
        leitung
            .gesendet()
            .into_iter()
            .filter(|(t, _)| t == typ)
            .map(|(_, f)| f)
            .collect()
    }

    #[test]
    fn mcp_beats_formen_sendet_gefuehl_struktur_und_kanalzug_in_fester_folge() {
        let (dienst, leitung) = mit(bild_mit(2));
        leitung.wirkt(|typ, f, bild| {
            let s = &mut bild.status["sequenzer"];
            match typ {
                "seqSwing" => s["swing"] = f["anteil"].clone(),
                "seqHumanize" => s["humanizeMs"] = f["ms"].clone(),
                "seqVoices" => s["stimmen"] = f["anzahl"].clone(),
                "seqChoke" => s["choke"][2] = f["gruppe"].clone(),
                "seqVoiceEq" => s["kanalzug"]["seqStimmeEq"][2][0] = f["wert"].clone(),
                "seqVoiceFilter" => s["kanalzug"]["seqStimmeFilter"][2] = f["stellung"].clone(),
                "seqNote" => s["note"] = f["note"].clone(),
                _ => {}
            }
        });
        let (antwort, fehler) = rufe(
            &dienst,
            "beat_formen",
            json!({
                "stimmenzahl": 6,
                "swing": 0.62,
                "humanize": { "ms": 8, "velocity": 0.1 },
                "rampe": { "ziel": "lautstaerke", "von": 0.2, "bis": 1, "abSchritt": 9, "laenge": 8 },
                "pegelDb": -3,
                "bassNote": 40,
                "effektpaar": { "art": "hall", "raum": 0.4 },
                "stimmen": {
                    "hihat": {
                        "fuellen": { "jeder": 2 }, "ratschen": { "16": 3 }, "choke": 1,
                        "spielweise": "mono", "eq": { "tief": 0.1 },
                        "filter": { "stellung": 0.3, "typ": "hp" }
                    },
                    "5": { "klang": "clap", "kopierenVon": "snare" }
                }
            }),
        );
        assert!(!fehler, "{antwort}");
        assert_eq!(
            arten(&leitung),
            [
                "seqVoices",
                "seqKlang",
                "seqCopy",
                "seqFill",
                "seqStepRatchet",
                "seqChoke",
                "seqSpielweise",
                "seqVoiceEq",
                "seqVoiceFilter",
                "seqSwing",
                "seqHumanize",
                "seqAutomation",
                "seqGain",
                "seqNote",
                "seqFx"
            ]
        );
        assert_eq!(antwort["gesendet"], 15);
        assert!(antwort.get("abweichungen").is_none(), "{antwort}");
        assert_eq!(antwort["beat"]["swing"]["anteil"], 0.62);
        assert_eq!(
            felder_von(&leitung, "seqKlang")[0],
            json!({ "stimme": 4, "klang": "clap" })
        );
        assert_eq!(
            felder_von(&leitung, "seqCopy")[0],
            json!({ "von": "snare", "nach": 4 })
        );
        assert_eq!(felder_von(&leitung, "seqStepRatchet")[0]["schritt"], 15);
        assert_eq!(felder_von(&leitung, "seqAutomation")[0]["start"], 8);
        assert_eq!(
            felder_von(&leitung, "seqVoiceEq")[0],
            json!({ "stimme": "hihat", "band": "low", "wert": 0.1, "isolator": true })
        );
        assert_eq!(felder_von(&leitung, "seqFx")[0]["typ"], "hall");
        assert_eq!(felder_von(&leitung, "seqGain")[0]["gainDb"], -3.0);
    }

    #[test]
    fn mcp_beats_formen_haelt_die_grenzen_des_agenten_und_sendet_dann_nichts() {
        let (dienst, leitung) = mit(bild_mit(2));
        for (args, wort) in [
            (json!({ "pegelDb": 1 }), "höchstens"),
            (
                json!({ "stimmen": { "kick": { "eq": { "hoch": 0.8 } } } }),
                "nur absenken",
            ),
            (
                json!({ "effektpaar": { "art": "hall", "raum": 0.9 } }),
                "höchstens",
            ),
            (
                json!({ "effektpaar": { "art": "echo", "beats": 0.5, "nachhallS": 9 } }),
                "Rückkopplung",
            ),
            (json!({ "swing": 0.9 }), "ausserhalb"),
            (json!({ "stimmen": { "9": { "choke": 1 } } }), "läuft nicht"),
            (json!({ "zauber": 1 }), "kennt"),
            (json!({}), "nichts zu tun"),
        ] {
            let text = crate::testhilfe::rufe_text(&dienst, "beat_formen", args.clone());
            assert!(text.contains(wort), "{args}: {text}");
        }
        assert!(leitung.gesendet().is_empty(), "nichts geht hinaus");
        // Kontrolle: An der Grenze geht es.
        let (ok, fehler) = rufe(
            &dienst,
            "beat_formen",
            json!({ "pegelDb": 0, "stimmen": { "kick": { "eq": { "hoch": 0.5 } } } }),
        );
        assert!(!fehler, "{ok}");
        assert_eq!(arten(&leitung), ["seqVoiceEq", "seqGain"]);
    }

    /// Der Regler ist der Hörpegel: Wer nachts bei −30 dB hört, bekommt vom Agenten keinen Schlag aufs Ohr.
    #[test]
    fn mcp_beats_formen_macht_den_hoerpegel_nur_in_kleinen_schritten_lauter() {
        let mut bild = bild_mit(2);
        bild.mischung.as_mut().expect("Spiegel")["seqGainDb"] = json!(-30.0);
        let (dienst, leitung) = mit(bild);
        let text = crate::testhilfe::rufe_text(&dienst, "beat_formen", json!({ "pegelDb": -20 }));
        assert!(text.contains("steht auf -30 dB"), "{text}");
        assert!(leitung.gesendet().is_empty());
        for db in [-24, -20, -50] {
            let (z, fehler) = rufe(&dienst, "beat_formen", json!({ "pegelDb": db }));
            assert!(!fehler, "{db}: {z}");
        }
    }

    #[test]
    fn mcp_beats_formen_nimmt_keine_belegten_stimmen_weg_das_kann_nur_ueberschreiben() {
        let mut bild = bild_mit(2);
        let mut s = sequenzer_leer(6);
        s["belegungPlaetze"][3] = json!(1 << 5);
        bild.status["sequenzer"] = s;
        let (dienst, leitung) = mit(bild);
        let (a, fehler) = rufe(&dienst, "beat_formen", json!({ "stimmenzahl": 4 }));
        assert!(fehler);
        assert_eq!(status_von(&a), "stimmen_belegt");
        assert!(leitung.gesendet().is_empty());
        // Mehr Stimmen und das Wegnehmen leerer gehen ohne Nachfrage.
        let (_, fehler) = rufe(&dienst, "beat_formen", json!({ "stimmenzahl": 8 }));
        assert!(!fehler);
        // Über ueberschreiben geht es.
        leitung.wirkt(|typ, f, bild| {
            if typ == "seqVoices" {
                bild.status["sequenzer"]["stimmen"] = f["anzahl"].clone();
            }
        });
        let (u, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "stimmenzahlSenken", "anzahl": 4 }),
        );
        assert!(!fehler, "{u}");
        assert_eq!(u["aktion"], "stimmenzahlSenken");
        assert_eq!(u["warenBelegt"], json!(["6"]));
        assert_eq!(u["beat"]["stimmen"].as_array().expect("Stimmen").len(), 4);
    }

    #[test]
    fn mcp_beats_laden_und_sichern_schuetzen_platz_und_namen() {
        let mut bild = bild_mit(2);
        bild.status["sequenzer"]["belegungPlaetze"][0] = json!(1);
        let (dienst, leitung) = mit(bild);
        leitung.antwortet(
            "seqList",
            json!({ "type": "musterListe", "id": 1, "namen": ["Intro"] }),
        );
        leitung.antwortet(
            "seqSave",
            json!({ "type": "musterListe", "id": 1, "namen": ["Intro", "Drop"] }),
        );
        // Laden auf einen belegten Platz: abgelehnt, nichts geht hinaus.
        let (l, fehler) = rufe(&dienst, "beat_formen", json!({ "laden": "Intro" }));
        assert!(fehler);
        assert_eq!(status_von(&l), "platz_belegt");
        assert!(leitung.gesendet().is_empty());
        // Sichern unter einem vorhandenen Namen: abgelehnt, kein seqSave.
        let (s, fehler) = rufe(&dienst, "beat_sichern", json!({ "name": "Intro" }));
        assert!(fehler);
        assert_eq!(status_von(&s), "name_belegt");
        assert_eq!(arten(&leitung), ["seqList"]);
        // Ein neuer Name geht.
        let (n, fehler) = rufe(&dienst, "beat_sichern", json!({ "name": "Drop" }));
        assert!(!fehler, "{n}");
        assert_eq!(n["gesichert"], "Drop");
        assert_eq!(n["ersetzt"], false);
        // ueberschreiben darf beides: laden auf den belegten Platz, ersetzen.
        let (u, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "musterLaden", "name": "Intro" }),
        );
        assert!(!fehler, "{u}");
        assert_eq!(u["warBelegt"], true);
        let (e, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "musterSichernErsetzen", "name": "Intro" }),
        );
        assert!(!fehler, "{e}");
        assert_eq!(e["ersetzt"], true);
        leitung.antwortet(
            "seqDelete",
            json!({ "type": "musterListe", "id": 1, "namen": ["Drop"] }),
        );
        let (d, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "musterDateiLoeschen", "name": "Intro" }),
        );
        assert!(!fehler, "{d}");
        assert_eq!(d["geloescht"], "Intro");
        assert_eq!(d["gesamt"], 1);
        // Löschen gibt es in den Beat-Werkzeugen selbst nicht.
        assert!(arten(&leitung).iter().filter(|t| *t == "seqDelete").count() == 1);
    }

    #[test]
    fn mcp_beats_formen_und_sichern_brauchen_ihr_recht_und_adressieren_ein_deck() {
        let (dienst, leitung) = mit_rechten(bild_mit(2), rechte_ohne(Recht::Spielen));
        let (a, fehler) = rufe(&dienst, "beat_formen", json!({ "swing": 0.6 }));
        assert!(fehler);
        assert_eq!(status_von(&a), "recht_fehlt");
        let (dienst2, _) = mit_rechten(bild_mit(2), rechte_ohne(Recht::Bearbeiten));
        let (b, fehler) = rufe(&dienst2, "beat_sichern", json!({ "name": "X" }));
        assert!(fehler);
        assert_eq!(status_von(&b), "recht_fehlt");
        assert!(leitung.gesendet().is_empty());

        let (dienst, leitung) = mit(bild_mit_deck_sequenzer());
        let (c, fehler) = rufe(
            &dienst,
            "beat_formen",
            json!({ "seqDeck": "b", "swing": 0.6 }),
        );
        assert!(!fehler, "{c}");
        assert_eq!(
            leitung.gesendet()[0].1,
            json!({ "anteil": 0.6, "seqDeck": "b" })
        );
        assert_eq!(c["beat"]["seqDeck"], "b");
    }
}
