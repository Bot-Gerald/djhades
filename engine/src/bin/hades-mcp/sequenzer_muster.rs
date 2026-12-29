//! `sequenzer_muster`: Schritte setzen, Platz wählen, leeren, kopieren, Kette.
//!
//! Ein Ruf darf mehrere Stimmen tragen — ein ganzer Beat in einem Ruf. Je Stimme
//! eine Zeile aus sechzehn Zeichen (`x...x...x...x...`), dazu Anschlagstärke
//! und Tonhöhe je Schritt; die Notenlänge gehört dem Muster, nicht der Stimme
//! (`seqStepGate` trägt kein `stimme`).
//!
//! Die Befehle (`server/protocol.rs`, `server/ws.rs`): `seqSlotCopy {von, nach}`,
//! `seqSlot {slot}`, `seqClear {slot}`, `seqStep {stimme, schritt, an}`,
//! `seqStepVelocity {stimme, schritt, velocity}`, `seqStepNote {stimme, schritt,
//! note}`, `seqStepGate {schritt, gate}`, `seqChainStep {index, slot,
//! wiederholungen}`, `seqChainLength {laenge}`.
//!
//! Alles oder nichts: Der ganze Aufruf wird geprüft, bevor der erste Befehl
//! hinausgeht — Stimmen, Schritte, Bereiche und die Zahl der Befehle.

use std::collections::BTreeMap;

use serde_json::{Value, json};

use crate::Dienst;
use crate::live::{Setzung, WIRKUNG_FRIST, bool_arg};
use crate::sequenzer::{
    KETTE_MAX, SCHRITTE, Stand, muster_leer, sequenzer_bild, stand_aus, stimme_aus_text,
    stimme_name, stimme_wert, stimmen_anzahl,
};
use crate::werkzeug_fehler;
use crate::ws::{Bild, LeitungsFehler};
use crate::zaehlung::{GLIED, PLATZ, SCHRITT};
use crate::zustand::veraltet;

// ── Zahlen ────────────────────────────────────────────────────────────────

/// Acht Muster-Plätze (`SLOTS` der Engine).
pub const PLAETZE: usize = PLATZ.anzahl;
pub const WIEDERHOLUNGEN_MAX: i64 = 64;
/// Der Tonumfang des Sequenzers als MIDI-Nummern (`MIN_NOTE`, `MAX_NOTE`). Die
/// Engine klemmte eine Note darüber still; der Adapter lehnt sie ab.
pub const NOTE_MIN: i64 = 24;
pub const NOTE_MAX: i64 = 60;
/// Die Anschlagstärke.
pub const VELOCITY_MIN: i64 = 1;
pub const VELOCITY_MAX: i64 = 127;
/// Die Notenlänge in Sechzehnteln (`seqStepGate`).
pub const GATE_MAX: i64 = 16;
/// Die Stufen der Zeile: `x`, `X` und `o`.
pub const VELOCITY_NORMAL: u8 = 100;
pub const VELOCITY_AKZENT: u8 = 127;
pub const VELOCITY_LEISE: u8 = 60;
/// Acht Stimmen mit Zeile, Stärke und Tonhöhe je Schritt sind 384; dazu Längen und
/// Kette.
pub const BEFEHLE_MAX: usize = 440;

// ── Schema ────────────────────────────────────────────────────────────────

pub fn schema_muster() -> Value {
    let je_schritt = "eine Liste (höchstens 16, null = lassen) oder ein Objekt wie {\"3\": 80} \
                      (Schritt 1 bis 16, gezählt wie am Pult); im Stück auch eine Liste davon, \
                      Takt für Takt";
    json!({
        "type": "object",
        "properties": {
            "stimmen": {
                "type": "object",
                "description": "Je Spur (Name oder Nummer aus sequenzer_lesen; am Raster kick, \
                                snare, hihat, bass oder die Nummer) ihr Muster. Ein Ruf darf \
                                mehrere tragen: ein Beat in einem Ruf.",
                "additionalProperties": {
                    "type": "object",
                    "properties": {
                        "zeile": {
                            "type": ["string", "array"],
                            "items": { "type": "string" },
                            "description": "16 Zeichen je Takt: . nichts, x Schlag (Stärke 100), \
                                            X Akzent (127), o leise (60), - hält den Ton, # lassen. \
                                            Leerzeichen und | gruppieren: \"x... x... x... x...\". \
                                            Im Stück auch eine Liste, Takt für Takt; geht sie auf, \
                                            wiederholt sie sich. Am Raster genau ein Takt, ohne - und #."
                        },
                        "velocity": {
                            "description": format!(
                                "Anschlagstärke 1 bis 127: eine Zahl für alle Schläge, oder je \
                                 Schritt {je_schritt}. Geht den Stufen der Zeile vor."
                            )
                        },
                        "note": {
                            "type": "integer",
                            "description": "Tonhöhe (MIDI) für alle Schläge. Im Stück ohne Angabe \
                                            die des nächsten Tons der Spur; am Raster 24 bis 60, \
                                            zu hören bei jedem Klang mit Tonhöhe."
                        },
                        "noten": {
                            "description": format!("Tonhöhe je Schritt (MIDI): {je_schritt}.")
                        },
                        "laengen": {
                            "description": "Nur im Stück: Tonlänge in Schritten, auch 0.5: eine \
                                            Zahl oder je Schritt."
                        },
                        "leeren": {
                            "type": "boolean",
                            "description": "Nur im Stück: erst alles dieser Spur aus den Takten \
                                            nehmen, auch Akkorde und Feineres. Mit zeile \
                                            steht danach nur sie da."
                        }
                    }
                }
            },
            "takte": crate::sequenzer::schema_takte("die Takte, die er markiert hat, sonst ab Takt 1 so viele, wie die Zeilen beschreiben"),
            "titel": {
                "type": "string",
                "description": "Was du tust, in zwei bis vier Wörtern, wie er es sagen würde: Bass \
                                dichter. So heißt der Schritt bei ihm neben Strg + Z."
            },
            "platz": {
                "type": "integer",
                "description": "Muster 1 bis 8, gezählt wie am Pult (\"Muster 2\" ist platz 2). \
                                Vorgabe: das, das er sieht."
            },
            "projekt": { "type": "string", "description": "Ein anderes Stück als das offene." },
            "erwartet": {
                "type": "string",
                "description": "Dateirevision: Hat seither jemand geschrieben, wird nichts geändert."
            },
            "leeren": {
                "type": "boolean",
                "description": "Das ganze Muster leeren. Geht nur auf einem LEEREN; ein belegtes \
                                leert das Werkzeug ueberschreiben (musterLeeren)."
            },
            "kopieren": {
                "type": "object",
                "description": "Ein Muster auf ein FREIES anderes kopieren. Auf ein belegtes \
                                kopiert nur das Werkzeug ueberschreiben (musterKopieren).",
                "properties": {
                    "von": { "type": "integer", "description": "Platz 1 bis 8." },
                    "nach": { "type": "integer", "description": "Platz 1 bis 8." }
                },
                "required": ["von", "nach"]
            },
            "laengen": {
                "description": format!(
                    "Notenlänge in Sechzehnteln: {je_schritt}. Gilt für alle genannten Spuren, am \
                     Raster für das ganze Muster (1 bis 16)."
                )
            },
            "kette": {
                "type": "array",
                "description": "Die Reihenfolge der Muster: höchstens 16 Glieder, jedes {platz, \
                                wiederholungen} (platz 1 bis 8 wie am Pult; wiederholungen 0 \
                                bis 64, 0 überspringt das Glied). Eine leere \
                                Liste schaltet die Kette ab: Dann läuft das gewählte Muster in \
                                Schleife.",
                "items": {
                    "type": "object",
                    "properties": {
                        "platz": { "type": "integer" },
                        "wiederholungen": { "type": "integer" }
                    },
                    "required": ["platz", "wiederholungen"]
                }
            }
        }
    })
}

// ── Zeilen und Werte je Schritt (reine Rechnung) ──────────────────────────

/// Ein Schritt der Zeile: aus, oder an mit Anschlagstärke.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Zelle {
    Aus,
    An(u8),
}

/// Liest eine Zeile: genau sechzehn Zeichen `.` (aus), `x` (an), `X` (Akzent)
/// und `o` (leise). Leerzeichen und `|` gruppieren und zählen nicht.
pub fn zeile_lesen(text: &str) -> Result<[Zelle; SCHRITTE], String> {
    let zeichen: Vec<char> = text
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '|')
        .collect();
    if zeichen.len() != SCHRITTE {
        return Err(format!(
            "Eine Zeile hat genau {SCHRITTE} Schritte (einen Takt), nicht {}: {text:?}. Zeichen: \
             . aus, x an, X Akzent, o leise.",
            zeichen.len()
        ));
    }
    let mut zeile = [Zelle::Aus; SCHRITTE];
    for (schritt, c) in zeichen.iter().enumerate() {
        zeile[schritt] = match c {
            '.' => Zelle::Aus,
            'x' => Zelle::An(VELOCITY_NORMAL),
            'X' => Zelle::An(VELOCITY_AKZENT),
            'o' => Zelle::An(VELOCITY_LEISE),
            sonst => {
                return Err(format!(
                    "Das Zeichen {sonst:?} an Schritt {} kennt die Zeile nicht: . aus, x an, \
                     X Akzent, o leise.",
                    SCHRITT.nummer(schritt)
                ));
            }
        };
    }
    Ok(zeile)
}

/// Zurück kommt der Index der Engine (0 bis 15).
pub fn schritt_werte(
    wert: &Value,
    feld: &str,
    min: i64,
    max: i64,
) -> Result<Vec<(usize, u8)>, String> {
    let pruefe = |schritt: usize, roh: &Value| -> Result<Option<(usize, u8)>, String> {
        if roh.is_null() {
            return Ok(None);
        }
        let zahl = roh
            .as_i64()
            .filter(|zahl| (min..=max).contains(zahl))
            .and_then(|zahl| u8::try_from(zahl).ok())
            .ok_or_else(|| {
                format!(
                    "{feld}: {roh} an Schritt {} ist keine ganze Zahl von {min} bis {max}.",
                    SCHRITT.nummer(schritt)
                )
            })?;
        Ok(Some((schritt, zahl)))
    };
    let mut aus = Vec::new();
    match wert {
        Value::Array(liste) => {
            if liste.len() > SCHRITTE {
                return Err(format!(
                    "{feld} hat höchstens {SCHRITTE} Einträge (einen je Schritt), nicht {}.",
                    liste.len()
                ));
            }
            for (schritt, roh) in liste.iter().enumerate() {
                aus.extend(pruefe(schritt, roh)?);
            }
        }
        Value::Object(objekt) => {
            for (schluessel, roh) in objekt {
                // Der Schlüssel ist der Schritt, wie das Pult ihn zählt: 1 bis 16.
                let schritt = SCHRITT.index_aus_text(schluessel, feld)?;
                aus.extend(pruefe(schritt, roh)?);
            }
        }
        _ => {
            return Err(format!(
                "{feld} ist eine Liste (je Schritt ein Wert, null = lassen) oder ein Objekt \
                 {{\"3\": 80}}."
            ));
        }
    }
    Ok(aus)
}

// ── Der Plan ──────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub struct StimmenPlan {
    pub stimme: usize,
    pub zeile: Option<[Zelle; SCHRITTE]>,
    /// Eine Stärke für alle gesetzten Schritte.
    pub velocity_alle: Option<u8>,
    pub velocity: Vec<(usize, u8)>,
    /// Eine Tonhöhe für alle gesetzten Schritte.
    pub note_alle: Option<u8>,
    pub noten: Vec<(usize, u8)>,
}

/// Der geprüfte Aufruf von `sequenzer_muster`.
#[derive(Debug, Clone, PartialEq)]
pub struct MusterPlan {
    pub platz: Option<usize>,
    pub leeren: bool,
    pub kopieren: Option<(usize, usize)>,
    pub stimmen: Vec<StimmenPlan>,
    pub laengen: Vec<(usize, u8)>,
    /// `None`: Kette unverändert. `Some(leer)`: Kette aus.
    pub kette: Option<Vec<(usize, u8)>>,
}

const MUSTER_FELDER: [&str; 6] = ["platz", "leeren", "kopieren", "stimmen", "laengen", "kette"];
const STIMMEN_FELDER: [&str; 4] = ["zeile", "velocity", "note", "noten"];

fn platz_arg(wert: &Value, was: &str) -> Result<usize, String> {
    // Am Pult heißt es „Muster 2“; die Engine bekommt Platz 1 (zaehlung.rs).
    PLATZ.index_aus(wert, was)
}

fn stimme_planen(schluessel: &str, spec: &Value, anzahl: usize) -> Result<StimmenPlan, String> {
    let stimme = stimme_aus_text(schluessel, anzahl)?;
    let name = stimme_name(stimme);
    let mit_namen = |satz: String| format!("Stimme {name}: {satz}");
    let Some(objekt) = spec.as_object() else {
        return Err(mit_namen(format!(
            "erwartet wird ein Objekt mit {}.",
            STIMMEN_FELDER.join(", ")
        )));
    };
    if let Some(fremd) = objekt
        .keys()
        .find(|k| !STIMMEN_FELDER.contains(&k.as_str()))
    {
        return Err(mit_namen(format!(
            "{fremd:?} kennt sequenzer_muster nicht. Erlaubt sind {}.",
            STIMMEN_FELDER.join(", ")
        )));
    }
    let feld = |wort: &str| objekt.get(wort).filter(|w| !w.is_null());
    let zeile = match feld("zeile") {
        None => None,
        Some(Value::String(text)) => Some(zeile_lesen(text).map_err(mit_namen)?),
        Some(_) => return Err(mit_namen("zeile ist ein Text mit 16 Zeichen.".into())),
    };
    // Eine Zahl, die für alle gesetzten Schritte gilt.
    let einer = |wort: &str, roh: &Value, min: i64, max: i64| -> Result<Option<u8>, String> {
        roh.as_i64()
            .filter(|zahl| (min..=max).contains(zahl))
            .and_then(|zahl| u8::try_from(zahl).ok())
            .map(Some)
            .ok_or_else(|| {
                mit_namen(format!(
                    "{wort}: {roh} ist keine ganze Zahl von {min} bis {max}."
                ))
            })
    };
    let (mut velocity_alle, mut velocity) = (None, Vec::new());
    match feld("velocity") {
        None => {}
        Some(zahl) if zahl.is_number() => {
            velocity_alle = einer("velocity", zahl, VELOCITY_MIN, VELOCITY_MAX)?;
        }
        Some(roh) => {
            velocity =
                schritt_werte(roh, "velocity", VELOCITY_MIN, VELOCITY_MAX).map_err(mit_namen)?;
        }
    }
    let note_alle = match feld("note") {
        None => None,
        Some(roh) => einer("note", roh, NOTE_MIN, NOTE_MAX)?,
    };
    let noten = match feld("noten") {
        None => Vec::new(),
        Some(roh) => schritt_werte(roh, "noten", NOTE_MIN, NOTE_MAX).map_err(mit_namen)?,
    };
    if zeile.is_none()
        && velocity_alle.is_none()
        && velocity.is_empty()
        && note_alle.is_none()
        && noten.is_empty()
    {
        return Err(mit_namen(format!(
            "nichts zu tun. Nenne {}.",
            STIMMEN_FELDER.join(", ")
        )));
    }
    Ok(StimmenPlan {
        stimme,
        zeile,
        velocity_alle,
        velocity,
        note_alle,
        noten,
    })
}

/// Was der Statusbericht über die Belegung der Muster-Plätze sagt.
#[derive(Debug, Clone, PartialEq, Eq)]
pub enum Belegung {
    /// Alle acht Plätze sind genannt: Trägt der Platz mindestens einen Schritt?
    Bekannt([bool; PLAETZE]),
    /// Das Feld fehlt, hat nicht acht Einträge, enthält Unsinn oder der Bericht ist
    /// zu alt: Nichts ist sicher.
    Unbekannt,
}

impl Belegung {
    /// `Some(true)` belegt, `Some(false)` sicher frei, `None` unbekannt.
    pub fn belegt(&self, platz: usize) -> Option<bool> {
        match self {
            Belegung::Bekannt(plaetze) => plaetze.get(platz).copied(),
            Belegung::Unbekannt => None,
        }
    }

    /// Nur ein Platz, den der Bericht ausdrücklich leer nennt, ist frei.
    pub fn sicher_frei(&self, platz: usize) -> bool {
        self.belegt(platz) == Some(false)
    }
}

/// Liest die Belegung aus dem Statusbericht (`sequenzer.belegungPlaetze`: je Platz
/// ein Wort, ein Bit je Stimme mit mindestens einem Schritt) — streng, wie
/// [`crate::hotcue::hotcues_im_status`]: Was nicht genau acht Zahlen sind, ist
/// unbekannt, nie „frei“.
pub fn plaetze_im_status(bild: &Bild) -> Belegung {
    if veraltet(bild) {
        return Belegung::Unbekannt;
    }
    let Some(liste) = bild
        .status
        .pointer("/sequenzer/belegungPlaetze")
        .and_then(Value::as_array)
        .filter(|liste| liste.len() == PLAETZE)
    else {
        return Belegung::Unbekannt;
    };
    let mut plaetze = [false; PLAETZE];
    for (platz, _wort) in liste.iter().enumerate() {
        match crate::beat::mask_word(&bild.status["sequenzer"], "belegungPlaetze", Some(platz)) {
            Some(maske) => plaetze[platz] = maske != 0,
            None => return Belegung::Unbekannt,
        }
    }
    Belegung::Bekannt(plaetze)
}

/// Der Satz einer Absage, wenn ein belegter Platz geleert oder überkopiert werden
/// soll. `platz` ist der Index der Engine; im Satz steht die Nummer des Pults.
pub fn platz_satz(belegung: &Belegung, platz: usize, kopieren: bool) -> String {
    let wer = format!("Muster-Platz {}", PLATZ.nummer(platz));
    let (tat, aktion, frei) = if kopieren {
        (
            "Kopieren überschreibt",
            "musterKopieren",
            "Auf einen freien Platz geht es ohne.",
        )
    } else {
        (
            "Leeren löscht",
            "musterLeeren",
            "Zeilen und einzelne Schritte schreibt sequenzer_muster weiter ohne Nachfrage.",
        )
    };
    let weg = format!(
        "{tat} ein ganzes Muster des Menschen. Das geht nur mit dem Werkzeug ueberschreiben \
         (aktion {aktion}), bei dem der Mensch gefragt wird. {frei} Gesendet wurde nichts."
    );
    if belegung.belegt(platz).is_none() {
        return format!(
            "Ob {wer} belegt ist, weiss der Adapter gerade nicht sicher (der Statusbericht nennt \
             die Belegung der Plätze nicht oder ist zu alt); er gilt als belegt. {weg}"
        );
    }
    format!("{wer} ist belegt. {weg}")
}

/// Zerlegt einen Aufruf von `sequenzer_muster` und prüft alles, bevor etwas
/// gesendet wird.
pub fn plane_muster(args: &Value, bild: &Bild) -> Result<MusterPlan, String> {
    let Some(objekt) = args.as_object() else {
        return Err(format!(
            "sequenzer_muster erwartet ein Objekt ({}).",
            MUSTER_FELDER.join(", ")
        ));
    };
    if let Some(fremd) = objekt.keys().find(|k| !MUSTER_FELDER.contains(&k.as_str())) {
        return Err(format!(
            "sequenzer_muster kennt {fremd:?} nicht. Erlaubt sind {}.",
            MUSTER_FELDER.join(", ")
        ));
    }
    let feld = |wort: &str| objekt.get(wort).filter(|w| !w.is_null());
    let anzahl = stimmen_anzahl(bild);
    let platz = match feld("platz") {
        Some(p) => Some(platz_arg(p, "platz")?),
        None => None,
    };
    let leeren = bool_arg(args, "leeren")?.unwrap_or(false);
    let kopieren = match feld("kopieren") {
        None => None,
        Some(k) => {
            let (Some(von), Some(nach)) = (k.get("von"), k.get("nach")) else {
                return Err("kopieren braucht von und nach (je ein Platz 1 bis 8).".into());
            };
            let (von, nach) = (
                platz_arg(von, "kopieren von")?,
                platz_arg(nach, "kopieren nach")?,
            );
            // Die Engine weist es ebenfalls ab (`seqSlotCopy`); hier, bevor etwas hinausgeht.
            if von == nach {
                return Err("kopieren: Ein Platz auf sich selbst kopiert bleibt derselbe.".into());
            }
            Some((von, nach))
        }
    };
    let mut stimmen: Vec<StimmenPlan> = Vec::new();
    if let Some(alle) = feld("stimmen") {
        let Some(alle) = alle.as_object() else {
            return Err("stimmen ist ein Objekt: Schlüssel die Stimme, Wert ihr Muster.".into());
        };
        for (schluessel, spec) in alle {
            let plan = stimme_planen(schluessel, spec, anzahl)?;
            // "kick" und "0" sind dieselbe Stimme.
            if stimmen.iter().any(|s| s.stimme == plan.stimme) {
                return Err(format!(
                    "Die Stimme {} steht zweimal in stimmen.",
                    stimme_name(plan.stimme)
                ));
            }
            stimmen.push(plan);
        }
        stimmen.sort_by_key(|s| s.stimme);
    }
    let laengen = match feld("laengen") {
        None => Vec::new(),
        Some(roh) => schritt_werte(roh, "laengen", 1, GATE_MAX)?,
    };
    let kette = match feld("kette") {
        None => None,
        Some(roh) => {
            let Some(liste) = roh.as_array() else {
                return Err("kette ist eine Liste von {platz, wiederholungen}.".into());
            };
            if liste.len() > KETTE_MAX {
                return Err(format!(
                    "Die Kette hat höchstens {KETTE_MAX} Glieder, nicht {}.",
                    liste.len()
                ));
            }
            let mut glieder = Vec::new();
            for (nr, glied) in liste.iter().enumerate() {
                // Im Satz steht das Glied, wie das Pult es zählt („Glied 1“ ist das erste).
                let nr = GLIED.nummer(nr);
                let (Some(p), Some(w)) = (glied.get("platz"), glied.get("wiederholungen")) else {
                    return Err(format!(
                        "Kettenglied {nr} braucht platz und wiederholungen."
                    ));
                };
                let p = platz_arg(p, &format!("Kettenglied {nr}"))?;
                let w = w
                    .as_i64()
                    .filter(|w| (0..=WIEDERHOLUNGEN_MAX).contains(w))
                    .and_then(|w| u8::try_from(w).ok())
                    .ok_or_else(|| {
                        format!(
                            "Kettenglied {nr}: wiederholungen {w} ist keine ganze Zahl von 0 bis \
                             {WIEDERHOLUNGEN_MAX}."
                        )
                    })?;
                glieder.push((p, w));
            }
            Some(glieder)
        }
    };
    let plan = MusterPlan {
        platz,
        leeren,
        kopieren,
        stimmen,
        laengen,
        kette,
    };
    if plan.obergrenze() == 0 {
        return Err(format!(
            "sequenzer_muster hat nichts zu tun: Nenne {}.",
            MUSTER_FELDER.join(", ")
        ));
    }
    let schranke = plan.obergrenze();
    if schranke > BEFEHLE_MAX {
        return Err(format!(
            "Das können bis zu {schranke} Befehle werden; sequenzer_muster sendet höchstens \
             {BEFEHLE_MAX}. Teile den Aufruf (zum Beispiel erst die Hälfte der Stimmen). \
             Gesendet wurde nichts."
        ));
    }
    Ok(plan)
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Art {
    An,
    Velocity,
    Note,
    Gate,
}

/// Ein Sollwert: An dieser Stimme, diesem Schritt gilt dieser Wert. Bei `An` ist
/// der Wert 0 oder 1; bei `Gate` ist die Stimme ohne Bedeutung.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Soll {
    pub art: Art,
    pub stimme: usize,
    pub schritt: usize,
    pub wert: u8,
}

impl Soll {
    /// Der Wert, den der Bericht dazu führt — `None` bei einer Stimme, die der
    /// Stand nicht kennt.
    pub fn ist(&self, stand: &Stand) -> Option<u8> {
        match self.art {
            Art::An => stand
                .an
                .get(self.stimme)
                .map(|zeile| u8::from(zeile[self.schritt])),
            Art::Velocity => stand.velocity.get(self.stimme).map(|z| z[self.schritt]),
            Art::Note => stand.noten.get(self.stimme).map(|z| z[self.schritt]),
            Art::Gate => Some(stand.gates[self.schritt]),
        }
    }

    /// Der Befehl, der den Wert setzt.
    pub fn befehl(&self) -> Setzung {
        let (stimme, schritt) = (stimme_wert(self.stimme), self.schritt);
        match self.art {
            Art::An => Setzung {
                typ: "seqStep",
                felder: json!({ "stimme": stimme, "schritt": schritt, "an": self.wert != 0 }),
            },
            Art::Velocity => Setzung {
                typ: "seqStepVelocity",
                felder: json!({ "stimme": stimme, "schritt": schritt, "velocity": self.wert }),
            },
            Art::Note => Setzung {
                typ: "seqStepNote",
                felder: json!({ "stimme": stimme, "schritt": schritt, "note": self.wert }),
            },
            Art::Gate => Setzung {
                typ: "seqStepGate",
                felder: json!({ "schritt": schritt, "gate": self.wert }),
            },
        }
    }

    /// Ein Satz für eine Abweichung.
    pub fn satz(&self, gemeldet: Option<u8>) -> String {
        let (was, wo) = match self.art {
            Art::An => ("an/aus", stimme_name(self.stimme)),
            Art::Velocity => ("Stärke", stimme_name(self.stimme)),
            Art::Note => ("Tonhöhe", stimme_name(self.stimme)),
            Art::Gate => ("Länge", "Muster".to_string()),
        };
        let gemeldet = gemeldet.map_or("unbekannt".to_string(), |w| w.to_string());
        format!(
            "{wo} Schritt {}: {was} gewünscht {}, gemeldet {gemeldet}",
            SCHRITT.nummer(self.schritt),
            self.wert
        )
    }
}

impl MusterPlan {
    /// Wie viele Befehle es höchstens werden — gerechnet vor dem ersten, damit
    /// ein zu grosser Aufruf nichts halb verstellt.
    pub fn obergrenze(&self) -> usize {
        let struktur = usize::from(self.kopieren.is_some())
            + usize::from(self.platz.is_some())
            + usize::from(self.leeren);
        let stimmen: usize = self
            .stimmen
            .iter()
            .map(|s| {
                let schritte = if s.zeile.is_some() { SCHRITTE } else { 0 };
                let staerke = if s.zeile.is_some() || s.velocity_alle.is_some() {
                    SCHRITTE
                } else {
                    s.velocity.len()
                };
                let tonhoehe = if s.note_alle.is_some() {
                    SCHRITTE
                } else {
                    s.noten.len()
                };
                schritte + staerke + tonhoehe
            })
            .sum();
        let kette = self.kette.as_ref().map_or(0, |k| k.len() + 1);
        struktur + stimmen + self.laengen.len() + kette
    }

    /// Die Befehle, die den Platz richten, bevor ein Schritt gesetzt wird:
    /// kopieren, wählen, leeren. `aktueller_platz` ist der, den der Bericht
    /// zuletzt als bearbeitet nannte.
    pub fn struktur_befehle(&self, aktueller_platz: usize) -> Vec<Setzung> {
        let mut aus = Vec::new();
        if let Some((von, nach)) = self.kopieren {
            aus.push(Setzung {
                typ: "seqSlotCopy",
                felder: json!({ "von": von, "nach": nach }),
            });
        }
        if let Some(platz) = self.platz {
            aus.push(Setzung {
                typ: "seqSlot",
                felder: json!({ "slot": platz }),
            });
        }
        if self.leeren {
            aus.push(Setzung {
                typ: "seqClear",
                felder: json!({ "slot": self.platz.unwrap_or(aktueller_platz) }),
            });
        }
        aus
    }

    /// Alles, was nach dem Aufruf gelten soll, gegen den Stand nach der
    /// Platzwahl (und dem Leeren) gerechnet.
    ///
    /// - Eine Zeile bestimmt für jeden Schritt an oder aus — und für die
    ///   gesetzten die Stärke ihrer Stufe.
    /// - Eine Zahl `velocity` und `note` gilt für die Schritte, die danach an
    ///   sind; Listen und Objekte setzen genau die genannten Schritte.
    /// - Der Vorrang der Stärke: Stufe der Zeile, dann die Zahl für alle, dann
    ///   der einzelne Schritt.
    /// - Ohne bekannten Stand (`None`) gilt kein Schritt als gesetzt.
    pub fn sollwerte(&self, stand: Option<&Stand>) -> Vec<Soll> {
        let mut aus = Vec::new();
        for s in &self.stimmen {
            let soll = |art: Art, schritt: usize, wert: u8| Soll {
                art,
                stimme: s.stimme,
                schritt,
                wert,
            };
            // Welche Schritte nach dem Aufruf an sind.
            let an: Vec<bool> = (0..SCHRITTE)
                .map(|schritt| match s.zeile {
                    Some(zeile) => matches!(zeile[schritt], Zelle::An(_)),
                    None => stand
                        .and_then(|st| st.an.get(s.stimme))
                        .is_some_and(|zeile| zeile[schritt]),
                })
                .collect();
            let mut staerke: BTreeMap<usize, u8> = BTreeMap::new();
            if let Some(zeile) = s.zeile {
                for (schritt, zelle) in zeile.iter().enumerate() {
                    aus.push(soll(Art::An, schritt, u8::from(an[schritt])));
                    if let Zelle::An(v) = zelle {
                        staerke.insert(schritt, *v);
                    }
                }
            }
            let gesetzt = || an.iter().enumerate().filter(|(_, an)| **an).map(|(i, _)| i);
            if let Some(v) = s.velocity_alle {
                staerke.extend(gesetzt().map(|schritt| (schritt, v)));
            }
            staerke.extend(s.velocity.iter().copied());
            aus.extend(staerke.into_iter().map(|(i, w)| soll(Art::Velocity, i, w)));
            let mut tonhoehe: BTreeMap<usize, u8> = BTreeMap::new();
            if let Some(n) = s.note_alle {
                tonhoehe.extend(gesetzt().map(|schritt| (schritt, n)));
            }
            tonhoehe.extend(s.noten.iter().copied());
            aus.extend(tonhoehe.into_iter().map(|(i, w)| soll(Art::Note, i, w)));
        }
        let gates: BTreeMap<usize, u8> = self.laengen.iter().copied().collect();
        aus.extend(gates.into_iter().map(|(schritt, wert)| Soll {
            art: Art::Gate,
            stimme: 0,
            schritt,
            wert,
        }));
        aus
    }

    /// Die Kettenbefehle: jedes Glied, dann die Länge.
    pub fn kette_befehle(&self) -> Vec<Setzung> {
        let Some(kette) = &self.kette else {
            return Vec::new();
        };
        let mut aus: Vec<Setzung> = kette
            .iter()
            .enumerate()
            .map(|(index, (platz, wiederholungen))| Setzung {
                typ: "seqChainStep",
                felder: json!({ "index": index, "slot": platz, "wiederholungen": wiederholungen }),
            })
            .collect();
        aus.push(Setzung {
            typ: "seqChainLength",
            felder: json!({ "laenge": kette.len() }),
        });
        aus
    }

    /// Ob die Kette im Bericht so steht, wie sie sein soll (`kettenLaenge`, `kette`).
    pub fn kette_gilt(&self, sequenzer: &Value) -> bool {
        let Some(soll) = &self.kette else {
            return true;
        };
        if sequenzer.get("kettenLaenge").and_then(Value::as_u64) != Some(soll.len() as u64) {
            return false;
        }
        soll.iter().enumerate().all(|(index, (platz, wdh))| {
            sequenzer.pointer(&format!("/kette/{index}")) == Some(&json!([platz, wdh]))
        })
    }
}

/// Die Sollwerte, die der Stand noch nicht hat — oder alle, wenn er unbekannt ist.
pub fn unterschied(soll: &[Soll], stand: Option<&Stand>) -> Vec<Soll> {
    soll.iter()
        .filter(|s| stand.and_then(|st| s.ist(st)) != Some(s.wert))
        .copied()
        .collect()
}

/// Wo der Bericht von den Sollwerten abweicht, als Sätze.
pub fn abweichungen(soll: &[Soll], stand: Option<&Stand>) -> Vec<String> {
    unterschied(soll, stand)
        .iter()
        .map(|s| s.satz(stand.and_then(|st| s.ist(st))))
        .collect()
}

// ── Das Werkzeug ──────────────────────────────────────────────────────────

impl Dienst {
    pub(crate) fn sequenzer_muster(&self, args: &Value) -> Value {
        let bild = match self.leitung_bild() {
            Ok(bild) => bild,
            Err(fehler) => return fehler,
        };
        // Alles prüfen, bevor etwas hinausgeht.
        let plan = match plane_muster(args, &bild) {
            Ok(plan) => plan,
            Err(satz) => return self.live_fehler(&satz, "ungueltig"),
        };
        let aktueller_platz = bild
            .status
            .pointer("/sequenzer/platz")
            .and_then(Value::as_u64)
            .and_then(|p| usize::try_from(p).ok())
            .unwrap_or(0);
        // Ein ganzes Muster nimmt dieses Werkzeug nicht weg: Kopieren auf einen belegten
        // Platz und das Leeren eines belegten gehen nur über `ueberschreiben`. Geprüft
        // wird am Stand vor dem Ruf - was der Ruf selbst eben auf einen freien Platz
        // kopiert hat, darf er auch wieder leeren.
        let belegung = plaetze_im_status(&bild);
        let geschuetzt = plan
            .kopieren
            .map(|(_, nach)| (nach, true))
            .into_iter()
            .chain(
                plan.leeren
                    .then(|| (plan.platz.unwrap_or(aktueller_platz), false)),
            )
            .find(|(platz, _)| !belegung.sicher_frei(*platz));
        if let Some((platz, kopieren)) = geschuetzt {
            return werkzeug_fehler(
                &platz_satz(&belegung, platz, kopieren),
                self.mit_kopf(
                    "",
                    None,
                    "platz_belegt",
                    json!({
                        "platz": PLATZ.nummer(platz),
                        "aktion": if kopieren { "kopieren" } else { "leeren" },
                        "werkzeug": "ueberschreiben",
                    }),
                ),
            );
        }
        let gesamt = plan.obergrenze();
        let mut gesendet = 0usize;

        // Erste Hälfte: der Platz. Danach wird der Stand neu gelesen — welche
        // Schritte zu setzen sind, hängt davon ab, welcher Platz jetzt bearbeitet wird.
        let struktur = plan.struktur_befehle(aktueller_platz);
        let bild = if struktur.is_empty() {
            bild
        } else {
            gesendet += match self.sende_folge(&struktur, 0, gesamt) {
                Ok(n) => n,
                Err(fehler) => return fehler,
            };
            let nr = self.leitung.bild().map_or(bild.status_nr, |b| b.status_nr);
            let bereit = |b: &Bild| {
                let Some(s) = b.status.get("sequenzer") else {
                    return false;
                };
                b.status_nr > nr
                    && plan
                        .platz
                        .is_none_or(|p| s.get("platz").and_then(Value::as_u64) == Some(p as u64))
                    && (!plan.leeren || muster_leer(s))
            };
            match self.leitung.warte(&bereit, WIRKUNG_FRIST) {
                Ok(bild) => bild,
                Err(LeitungsFehler::Frist) => {
                    return self.live_fehler(
                        &format!(
                            "Die Engine hat {gesendet} Befehle zum Platz angenommen, der \
                             Statusbericht zeigt ihn aber nicht. Schritte wurden nicht gesetzt. \
                             sequenzer_lesen zeigt, was gilt."
                        ),
                        "status_fehlt",
                    );
                }
                Err(fehler) => return self.leitung_fehler(&fehler),
            }
        };

        // Zweite Hälfte: die Schritte, gegen den Stand, der jetzt gilt.
        let stand = bild.status.get("sequenzer").and_then(stand_aus);
        let soll = plan.sollwerte(stand.as_ref());
        let noetig = unterschied(&soll, stand.as_ref());
        let mut befehle: Vec<Setzung> = noetig.iter().map(Soll::befehl).collect();
        befehle.extend(plan.kette_befehle());
        let gesamt = gesendet + befehle.len();
        gesendet += match self.sende_folge(&befehle, gesendet, gesamt) {
            Ok(n) => n,
            Err(fehler) => return fehler,
        };

        let offen = |b: &Bild| -> Vec<String> {
            let s = b.status.get("sequenzer");
            let mut aus = abweichungen(&soll, s.and_then(stand_aus).as_ref());
            if !s.is_some_and(|s| plan.kette_gilt(s)) {
                aus.push("Die Kette im Bericht ist nicht die gewünschte.".to_string());
            }
            aus
        };
        let danach = self
            .leitung
            .warte(&|b| offen(b).is_empty(), WIRKUNG_FRIST)
            .ok()
            .or_else(|| self.leitung.bild().ok());
        let Some(danach) = danach else {
            return self.live_fehler(
                "Die Engine hat die Befehle angenommen, der Statusbericht ist aber nicht zu \
                 lesen. sequenzer_lesen zeigt, was gilt.",
                "status_fehlt",
            );
        };
        let abweichend = offen(&danach);
        let mut mehr = json!({
            "gesendet": gesendet,
            "sequenzer": sequenzer_bild(&danach, None),
        });
        if let Some(objekt) = mehr.as_object_mut() {
            if gesendet == 0 {
                objekt.insert(
                    "hinweis".into(),
                    json!("Es stand schon so da: nichts gesendet."),
                );
            }
            if !abweichend.is_empty() {
                objekt.insert("abweichungen".into(), json!(abweichend));
            }
        }
        self.werkzeug_ok("", None, "ok", mehr)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testhilfe::{
        Puppenleitung, alle_rechte, bild_mit, dienst_mit_leitung, rechte_ohne, rufe, rufe_text,
        sequenzer_leer,
    };
    use crate::{Recht, Rechte};
    use std::sync::Arc;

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

    fn zaehlung(leitung: &Puppenleitung) -> BTreeMap<String, usize> {
        let mut aus = BTreeMap::new();
        for (typ, _) in leitung.gesendet() {
            *aus.entry(typ).or_insert(0) += 1;
        }
        aus
    }

    fn zeile_von(z: &Value, stimme: usize) -> &str {
        z["sequenzer"]["stimmen"][stimme]["zeile"]
            .as_str()
            .expect("Zeile")
    }

    /// Ein Bild, dessen Sequenzer `stimmen` Stimmen führt.
    fn bild_mit_stimmen(stimmen: usize) -> Bild {
        let mut bild = bild_mit(2);
        bild.status["sequenzer"] = sequenzer_leer(stimmen);
        bild
    }

    // ── reine Rechnung ────────────────────────────────────────────────────

    #[test]
    fn mcp_seq_muster_die_zeile_hat_sechzehn_schritte_und_vier_zeichen() {
        let zeile = zeile_lesen("x..o X... |....| ....").expect("gruppiert");
        assert_eq!(zeile[0], Zelle::An(VELOCITY_NORMAL));
        assert_eq!(zeile[3], Zelle::An(VELOCITY_LEISE));
        assert_eq!(zeile[4], Zelle::An(VELOCITY_AKZENT));
        assert_eq!(zeile.iter().filter(|z| **z != Zelle::Aus).count(), 3);
        // Fünfzehn und siebzehn Schritte, ein fremdes Zeichen: keine Zeile.
        assert!(
            zeile_lesen("x...x...x...x..")
                .unwrap_err()
                .contains("nicht 15")
        );
        assert!(
            zeile_lesen("x...x...x...x....")
                .unwrap_err()
                .contains("nicht 17")
        );
        assert!(zeile_lesen("").is_err());
        assert!(
            zeile_lesen("x...x...x...x..#")
                .unwrap_err()
                .contains("Schritt 16")
        );
        // Kontrolle: genau sechzehn gehen.
        assert!(zeile_lesen("................").is_ok());
    }

    #[test]
    fn mcp_seq_muster_werte_je_schritt_als_liste_oder_objekt_und_im_bereich() {
        assert_eq!(
            schritt_werte(&json!([80, null, 127]), "velocity", 1, 127),
            Ok(vec![(0, 80), (2, 127)])
        );
        assert_eq!(
            // Der Schlüssel zählt wie das Pult.
            schritt_werte(&json!({ "4": 1, "16": 127 }), "velocity", 1, 127),
            Ok(vec![(15, 127), (3, 1)])
        );
        assert_eq!(
            schritt_werte(&json!({ "1": 5 }), "velocity", 1, 127),
            Ok(vec![(0, 5)])
        );
        // Kontrolle: eins daneben gibt es nicht, und der Satz nennt 1 bis 16.
        for daneben in ["0", "17"] {
            let satz = schritt_werte(&json!({ daneben: 100 }), "velocity", 1, 127)
                .expect_err("eins daneben");
            assert!(satz.contains("1 bis 16"), "{satz}");
        }
        // Im Satz einer Absage steht der Schritt des Pults.
        let satz = schritt_werte(&json!([100, 200]), "velocity", 1, 127).expect_err("zu laut");
        assert!(satz.contains("an Schritt 2"), "{satz}");
        for schlecht in [
            json!([0]),
            json!([128]),
            json!([1.5]),
            json!(["laut"]),
            json!({ "17": 100 }),
            json!({ "0": 100 }),
            json!({ "-1": 100 }),
            json!({ "drei": 100 }),
            json!(vec![100; 17]),
            json!("x"),
        ] {
            assert!(
                schritt_werte(&schlecht, "velocity", 1, 127).is_err(),
                "{schlecht}"
            );
        }
    }

    // ── das Werkzeug ──────────────────────────────────────────────────────

    #[test]
    fn mcp_seq_muster_braucht_spielen_und_sendet_sonst_nichts() {
        let args = json!({ "stimmen": { "kick": { "zeile": "x...x...x...x..." } } });
        let (dienst, leitung) = mit_rechten(bild_mit(2), rechte_ohne(Recht::Spielen));
        let (z, fehler) = rufe(&dienst, "sequenzer_muster", args.clone());
        assert!(fehler, "{z}");
        assert_eq!(status_von(&z), "recht_fehlt");
        assert_eq!(z["recht"], "spielen");
        assert!(
            leitung.gesendet().is_empty(),
            "ohne das Recht geht nichts hinaus"
        );
        // Kontrolle: mit dem Recht geht derselbe Ruf durch.
        let (dienst, leitung) = mit(bild_mit(2));
        let (z, fehler) = rufe(&dienst, "sequenzer_muster", args);
        assert!(!fehler, "{z}");
        assert_eq!(leitung.gesendet().len(), 4);
    }

    #[test]
    fn mcp_seq_muster_ein_beat_in_einem_ruf_sendet_nur_was_sich_aendert() {
        let (dienst, leitung) = mit(bild_mit(2));
        let args = json!({ "stimmen": {
            "kick":  { "zeile": "x...x...x...x..." },
            "snare": { "zeile": "....X.......X..." },
            "hihat": { "zeile": "..o...o...o...o." },
            "bass":  { "zeile": "x.......x.......", "note": 31 }
        } });
        let (z, fehler) = rufe(&dienst, "sequenzer_muster", args.clone());
        assert!(!fehler, "{z}");
        assert_eq!(
            zaehlung(&leitung),
            BTreeMap::from([
                ("seqStep".to_string(), 12),
                ("seqStepNote".to_string(), 2),
                ("seqStepVelocity".to_string(), 6),
            ])
        );
        assert_eq!(z["gesendet"], 20);
        let gesendet = leitung.gesendet();
        // Die Felder, wie die Engine sie liest (Command::SeqStep und Nachbarn).
        assert_eq!(
            gesendet[0],
            (
                "seqStep".to_string(),
                json!({ "stimme": "kick", "schritt": 0, "an": true })
            )
        );
        assert!(gesendet.contains(&(
            "seqStepVelocity".to_string(),
            json!({ "stimme": "snare", "schritt": 4, "velocity": 127 })
        )));
        assert!(gesendet.contains(&(
            "seqStepNote".to_string(),
            json!({ "stimme": "bass", "schritt": 8, "note": 31 })
        )));
        assert_eq!(zeile_von(&z, 0), "x...x...x...x...");
        assert_eq!(zeile_von(&z, 1), "....X.......X...");
        assert_eq!(zeile_von(&z, 2), "..o...o...o...o.");
        assert_eq!(zeile_von(&z, 3), "x.......x.......");
        assert!(z.get("abweichungen").is_none(), "{z}");
        // Derselbe Ruf noch einmal: Es steht schon da.
        let (z, fehler) = rufe(&dienst, "sequenzer_muster", args);
        assert!(!fehler, "{z}");
        assert_eq!(z["gesendet"], 0);
        assert!(z["hinweis"].as_str().is_some_and(|h| h.contains("schon")));
        assert_eq!(leitung.gesendet().len(), 20, "nichts kam dazu");
        // Eine neue Zeile nimmt auch weg: aus x...x...x...x... wird x.......x.......
        let (z, _) = rufe(
            &dienst,
            "sequenzer_muster",
            // Die Stimme als Nummer: Spur 1 am Pult ist die Kick.
            json!({ "stimmen": { "1": { "zeile": "x.......x......." } } }),
        );
        assert_eq!(zeile_von(&z, 0), "x.......x.......");
        assert_eq!(
            leitung.gesendet()[20..],
            [
                (
                    "seqStep".to_string(),
                    json!({ "stimme": "kick", "schritt": 4, "an": false })
                ),
                (
                    "seqStep".to_string(),
                    json!({ "stimme": "kick", "schritt": 12, "an": false })
                ),
            ]
        );
    }

    #[test]
    fn mcp_seq_muster_staerke_und_tonhoehe_gelten_fuer_gesetzte_schritte_mit_vorrang() {
        let (dienst, leitung) = mit(bild_mit(2));
        // Stufe der Zeile < die Zahl für alle < der einzelne Schritt.
        let (z, fehler) = rufe(
            &dienst,
            "sequenzer_muster",
            json!({ "stimmen": { "bass": {
                "zeile": "X...x...o.......",
                "noten": { "5": 43, "10": 48 }
            } } }),
        );
        assert!(!fehler, "{z}");
        let (z, fehler) = rufe(
            &dienst,
            "sequenzer_lesen",
            json!({ "bereich": "detail", "stimme": "bass" }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(
            z["detail"]["schritte"],
            json!([
                { "schritt": 1, "velocity": 127, "note": 36 },
                { "schritt": 5, "velocity": 100, "note": 43 },
                { "schritt": 9, "velocity": 60, "note": 36 }
            ])
        );
        assert!(leitung.gesendet().contains(&(
            "seqStepNote".to_string(),
            json!({ "stimme": "bass", "schritt": 9, "note": 48 })
        )));
        // Eine Zahl für alle gesetzten Schritte, ein Schritt davon einzeln - ohne Zeile:
        // Es gilt, was im Bericht an ist.
        let vorher = leitung.gesendet().len();
        let (z, fehler) = rufe(
            &dienst,
            "sequenzer_muster",
            json!({ "stimmen": { "bass": { "velocity": 90, "note": 40 } },
                    "laengen": { "1": 4 } }),
        );
        assert!(!fehler, "{z}");
        let neu = &leitung.gesendet()[vorher..];
        // Drei gesetzte Schritte: je Stärke und Tonhöhe, dazu eine Länge.
        assert_eq!(neu.len(), 7, "{neu:?}");
        assert_eq!(
            neu[6],
            (
                "seqStepGate".to_string(),
                json!({ "schritt": 0, "gate": 4 })
            )
        );
        assert_eq!(z["sequenzer"]["laengen"][0], 4);
        let (z, _) = rufe(
            &dienst,
            "sequenzer_lesen",
            // Spur 4 am Pult ist der Bass.
            json!({ "bereich": "detail", "stimme": 4 }),
        );
        assert_eq!(
            z["detail"]["schritte"],
            json!([
                { "schritt": 1, "velocity": 90, "note": 40 },
                { "schritt": 5, "velocity": 90, "note": 40 },
                { "schritt": 9, "velocity": 90, "note": 40 }
            ])
        );
    }

    #[test]
    fn mcp_seq_muster_alle_bereiche_werden_geprueft_bevor_etwas_hinausgeht() {
        let (dienst, leitung) = mit(bild_mit(2));
        let kick = |spec: Value| json!({ "stimmen": { "kick": spec } });
        let gut = "x...x...x...x...";
        for args in [
            // Ein gültiger Teil im selben Ruf rettet den ungültigen nicht.
            json!({ "stimmen": { "kick": { "zeile": gut }, "snare": { "zeile": "x" } } }),
            kick(json!({ "zeile": gut, "velocity": 0 })),
            kick(json!({ "zeile": gut, "velocity": 128 })),
            kick(json!({ "zeile": gut, "velocity": [100, 200] })),
            kick(json!({ "zeile": gut, "note": 23 })),
            kick(json!({ "zeile": gut, "note": 61 })),
            kick(json!({ "zeile": gut, "noten": { "1": 61 } })),
            // Schritte zählen wie am Pult, 1 bis 16: Die 0 und die 17 gibt es nicht.
            kick(json!({ "zeile": gut, "noten": { "0": 40 } })),
            kick(json!({ "zeile": gut, "noten": { "17": 40 } })),
            kick(json!({ "zeile": 5 })),
            kick(json!({ "zeile": gut, "ratschen": [2] })),
            kick(json!({})),
            json!({ "stimmen": { "kick": gut } }),
            // Vier Stimmen laufen: Spur 5, Spur 0 und "tom" gibt es nicht.
            json!({ "stimmen": { "5": { "zeile": gut } } }),
            json!({ "stimmen": { "0": { "zeile": gut } } }),
            json!({ "stimmen": { "tom": { "zeile": gut } } }),
            // "kick" und "1" sind dieselbe Stimme.
            json!({ "stimmen": { "kick": { "zeile": gut }, "1": { "zeile": gut } } }),
            // Plätze zählen wie am Pult, 1 bis 8: Die 0 und die 9 gibt es nicht.
            json!({ "platz": 9, "leeren": true }),
            json!({ "platz": 0 }),
            json!({ "platz": -1 }),
            json!({ "platz": 1.5 }),
            json!({ "leeren": "ja" }),
            json!({ "kopieren": { "von": 1, "nach": 9 } }),
            json!({ "kopieren": { "von": 0, "nach": 1 } }),
            json!({ "kopieren": { "von": 2, "nach": 2 } }),
            json!({ "kopieren": { "von": 2 } }),
            json!({ "laengen": [0] }),
            json!({ "laengen": [17] }),
            json!({ "kette": [{ "platz": 1, "wiederholungen": 65 }] }),
            json!({ "kette": [{ "platz": 9, "wiederholungen": 1 }] }),
            json!({ "kette": [{ "platz": 0, "wiederholungen": 1 }] }),
            json!({ "kette": [{ "platz": 1 }] }),
            json!({ "kette": vec![json!({ "platz": 1, "wiederholungen": 1 }); 17] }),
            json!({ "kette": "0,1" }),
            json!({ "muster": gut }),
            json!({}),
        ] {
            let (z, fehler) = rufe(&dienst, "sequenzer_muster", args.clone());
            assert!(fehler, "{args}");
            assert_eq!(status_von(&z), "ungueltig", "{args}: {z}");
        }
        assert!(leitung.gesendet().is_empty(), "nichts davon ging hinaus");

        let text = rufe_text(&dienst, "sequenzer_muster", json!({ "platz": 0 }));
        assert!(text.contains("1 bis 8"), "{text}");
        let text = rufe_text(
            &dienst,
            "sequenzer_muster",
            json!({ "kette": [{ "platz": 1, "wiederholungen": 1 }, { "platz": 9, "wiederholungen": 1 }] }),
        );
        assert!(
            text.contains("Kettenglied 2") && text.contains("1 bis 8"),
            "das zweite Glied heisst Glied 2: {text}"
        );
        assert!(leitung.gesendet().is_empty(), "nichts davon ging hinaus");

        // Kontrolle: Genau an den Grenzen geht es durch - der letzte Platz (8), der
        // erste (1), der letzte Schritt und das letzte Glied. Zur Engine geht ihr Index.
        let (z, fehler) = rufe(
            &dienst,
            "sequenzer_muster",
            json!({
                "platz": 8,
                "kopieren": { "von": 1, "nach": 8 },
                "stimmen": { "bass": {
                    "zeile": gut, "velocity": [1, null, null, null, 127], "noten": [24, 60]
                } },
                "laengen": { "1": 16, "16": 2 },
                "kette": vec![json!({ "platz": 8, "wiederholungen": 64 }); 16]
            }),
        );
        assert!(!fehler, "{z}");
        assert!(z.get("abweichungen").is_none(), "{z}");
        let gesendet = leitung.gesendet();
        for erwartet in [
            (
                "seqStepVelocity",
                json!({ "stimme": "bass", "schritt": 0, "velocity": 1 }),
            ),
            (
                "seqStepVelocity",
                json!({ "stimme": "bass", "schritt": 4, "velocity": 127 }),
            ),
            (
                "seqStepNote",
                json!({ "stimme": "bass", "schritt": 0, "note": 24 }),
            ),
            (
                "seqStepNote",
                json!({ "stimme": "bass", "schritt": 1, "note": 60 }),
            ),
            ("seqSlotCopy", json!({ "von": 0, "nach": 7 })),
            ("seqSlot", json!({ "slot": 7 })),
            ("seqStepGate", json!({ "schritt": 0, "gate": 16 })),
            ("seqStepGate", json!({ "schritt": 15, "gate": 2 })),
            (
                "seqChainStep",
                json!({ "index": 0, "slot": 7, "wiederholungen": 64 }),
            ),
            (
                "seqChainStep",
                json!({ "index": 15, "slot": 7, "wiederholungen": 64 }),
            ),
            ("seqChainLength", json!({ "laenge": 16 })),
        ] {
            assert!(
                gesendet.contains(&(erwartet.0.to_string(), erwartet.1.clone())),
                "{erwartet:?} fehlt"
            );
        }
        // Und das Bild nennt den Platz wieder, wie das Pult ihn zählt.
        assert_eq!(z["sequenzer"]["kette"]["glieder"][15], json!([8, 64]));
        assert_eq!(z["sequenzer"]["platz"], 8);
    }

    #[test]
    fn mcp_seq_muster_sendet_hoechstens_befehle_max_auf_einmal() {
        // Jede Stimme mit Zeile, Stärke und Tonhöhe je Schritt: 48 Befehle im
        // ungünstigsten Fall. Acht Stimmen (384) gehen, zehn (480) nicht.
        let stimmen = |n: usize| {
            let mut alle = serde_json::Map::new();
            // Die Stimmen als Nummern, gezählt wie die Spuren am Pult: 1 bis n.
            for i in 1..=n {
                alle.insert(
                    i.to_string(),
                    json!({ "zeile": "XXXXXXXXXXXXXXXX", "note": 40 }),
                );
            }
            json!({ "stimmen": alle })
        };
        let (dienst, leitung) = mit(bild_mit_stimmen(16));
        let args = stimmen(10);
        let (z, fehler) = rufe(&dienst, "sequenzer_muster", args.clone());
        assert!(fehler, "{z}");
        assert_eq!(status_von(&z), "ungueltig");
        let text = rufe_text(&dienst, "sequenzer_muster", args);
        assert!(
            text.contains("480 Befehle") && text.contains("höchstens 440"),
            "{text}"
        );
        assert!(leitung.gesendet().is_empty(), "nichts ging hinaus");
        // Die Schranke rechnet, bevor der Stand bekannt ist: je Stimme 16 + 16 + 16.
        let plan = plane_muster(&stimmen(8), &bild_mit_stimmen(16)).expect("acht gehen");
        assert_eq!(plan.obergrenze(), 384);
        assert!(plan.obergrenze() <= BEFEHLE_MAX);
        // Kontrolle: Acht Stimmen gehen hinaus - und es sind genau die 384.
        let (z, fehler) = rufe(&dienst, "sequenzer_muster", stimmen(8));
        assert!(!fehler, "{z}");
        assert_eq!(z["gesendet"], 384);
        assert_eq!(leitung.gesendet().len(), 384);
    }

    #[test]
    fn mcp_seq_muster_richtet_erst_den_platz_und_rechnet_dann_gegen_ihn() {
        let mut bild = bild_mit(2);
        // Auf Platz 0 steht schon eine Kick auf den Vierteln.
        for schritt in [0, 4, 8, 12] {
            bild.status["sequenzer"]["muster"][0][schritt] = json!(true);
        }
        let (dienst, leitung) = mit(bild);
        // Dieselbe Zeile auf „Muster 2“ (für die Engine Platz 1): Dort steht nichts,
        // also muss gesendet werden.
        let (z, fehler) = rufe(
            &dienst,
            "sequenzer_muster",
            json!({ "platz": 2, "stimmen": { "kick": { "zeile": "x...x...x...x..." } } }),
        );
        assert!(!fehler, "{z}");
        let gesendet = leitung.gesendet();
        assert_eq!(gesendet[0], ("seqSlot".to_string(), json!({ "slot": 1 })));
        assert_eq!(
            gesendet.len(),
            5,
            "der Platz und vier Schritte: {gesendet:?}"
        );
        assert_eq!(z["sequenzer"]["platz"], 2);
        assert_eq!(zeile_von(&z, 0), "x...x...x...x...");
        assert_eq!(z["sequenzer"]["weiterePlaetze"], json!([1]));

        // Kopieren, wählen, leeren - in dieser Folge, das Leeren nennt den Platz.
        let (z, fehler) = rufe(
            &dienst,
            "sequenzer_muster",
            json!({
                "kopieren": { "von": 2, "nach": 3 }, "platz": 3, "leeren": true,
                "stimmen": { "snare": { "zeile": "....x.......x..." } }
            }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(
            leitung.gesendet()[5..8],
            [
                ("seqSlotCopy".to_string(), json!({ "von": 1, "nach": 2 })),
                ("seqSlot".to_string(), json!({ "slot": 2 })),
                ("seqClear".to_string(), json!({ "slot": 2 })),
            ]
        );
        // Die kopierte Kick ist geleert, die Snare gesetzt.
        assert_eq!(zeile_von(&z, 0), "................");
        assert_eq!(zeile_von(&z, 1), "....x.......x...");
        // Leeren ohne platz meint den bearbeiteten (Muster 3) - und der trägt jetzt die
        // Snare.
        let vorher = leitung.gesendet().len();
        let (z, fehler) = rufe(&dienst, "sequenzer_muster", json!({ "leeren": true }));
        assert!(fehler, "{z}");
        assert_eq!(status_von(&z), "platz_belegt");
        assert_eq!(z["platz"], 3);
        assert_eq!(leitung.gesendet().len(), vorher, "nichts ging hinaus");
        // An einem frischen Sequenzer nennt das Leeren ohne platz den bearbeiteten (slot 0).
        let (dienst, leitung) = mit(bild_mit(2));
        let (_, fehler) = rufe(&dienst, "sequenzer_muster", json!({ "leeren": true }));
        assert!(!fehler);
        assert_eq!(
            leitung.gesendet().last(),
            Some(&("seqClear".to_string(), json!({ "slot": 0 })))
        );
    }

    // ── Ein ganzes Muster nimmt dieses Werkzeug nicht weg

    /// Muster 1 (bearbeitet) trägt eine Kick, Muster 3 eine Snare; die übrigen sind leer.
    fn bild_mit_zwei_mustern() -> Bild {
        let mut bild = bild_mit(2);
        let s = &mut bild.status["sequenzer"];
        s["muster"][0][0] = json!(true);
        s["belegungPlaetze"] = json!([1, 0, 2, 0, 0, 0, 0, 0]);
        bild
    }

    #[test]
    fn mcp_seq_muster_leert_und_ueberkopiert_keinen_belegten_platz() {
        // Alle sieben Rechte - auch bearbeiten öffnet den Weg hier nicht.
        let (dienst, leitung) = mit(bild_mit_zwei_mustern());
        let zeile = json!({ "kick": { "zeile": "x...x...x...x..." } });
        for (args, platz, aktion) in [
            (json!({ "leeren": true }), 1, "leeren"),
            (json!({ "platz": 3, "leeren": true }), 3, "leeren"),
            // Ein gültiger Teil im selben Ruf rettet es nicht - und geht nicht hinaus.
            (
                json!({ "platz": 1, "leeren": true, "stimmen": zeile }),
                1,
                "leeren",
            ),
            (
                json!({ "kopieren": { "von": 2, "nach": 3 } }),
                3,
                "kopieren",
            ),
            (
                json!({ "kopieren": { "von": 3, "nach": 1 } }),
                1,
                "kopieren",
            ),
        ] {
            let (z, fehler) = rufe(&dienst, "sequenzer_muster", args.clone());
            assert!(fehler, "{args}: {z}");
            assert_eq!(status_von(&z), "platz_belegt", "{args}: {z}");
            assert_eq!(z["platz"], platz, "der Kopf nennt den Platz des Pults: {z}");
            assert_eq!(z["aktion"], aktion, "{z}");
            assert_eq!(z["werkzeug"], "ueberschreiben", "{z}");
        }
        let text = rufe_text(
            &dienst,
            "sequenzer_muster",
            json!({ "platz": 3, "leeren": true }),
        );
        for wort in [
            "Muster-Platz 3 ist belegt",
            "ueberschreiben",
            "musterLeeren",
        ] {
            assert!(text.contains(wort), "{wort} fehlt: {text}");
        }
        let text = rufe_text(
            &dienst,
            "sequenzer_muster",
            json!({ "kopieren": { "von": 2, "nach": 3 } }),
        );
        for wort in [
            "Muster-Platz 3 ist belegt",
            "ueberschreiben",
            "musterKopieren",
        ] {
            assert!(text.contains(wort), "{wort} fehlt: {text}");
        }
        assert!(leitung.gesendet().is_empty(), "nichts davon ging hinaus");

        // Kontrolle, frei bleibt frei: auf einen freien Platz kopieren, einen leeren
        // Platz leeren, und Zeilen auf einem belegten Platz schreiben - ohne Nachfrage.
        let (z, fehler) = rufe(
            &dienst,
            "sequenzer_muster",
            json!({ "kopieren": { "von": 1, "nach": 2 } }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(
            leitung.gesendet().last(),
            Some(&("seqSlotCopy".to_string(), json!({ "von": 0, "nach": 1 })))
        );
        let (dienst, leitung) = mit(bild_mit_zwei_mustern());
        let (z, fehler) = rufe(
            &dienst,
            "sequenzer_muster",
            json!({ "platz": 4, "leeren": true }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(
            leitung.gesendet(),
            [
                ("seqSlot".to_string(), json!({ "slot": 3 })),
                ("seqClear".to_string(), json!({ "slot": 3 })),
            ]
        );
        let (dienst, leitung) = mit(bild_mit_zwei_mustern());
        let (z, fehler) = rufe(&dienst, "sequenzer_muster", json!({ "stimmen": zeile }));
        assert!(
            !fehler,
            "eine Zeile auf dem belegten Muster 1 bleibt frei: {z}"
        );
        assert_eq!(leitung.gesendet().len(), 3, "drei Schritte kamen dazu");
    }

    #[test]
    fn mcp_seq_muster_was_der_adapter_nicht_sicher_weiss_gilt_als_belegt() {
        let mut ohne_feld = bild_mit(2);
        ohne_feld.status["sequenzer"]
            .as_object_mut()
            .expect("Objekt")
            .remove("belegungPlaetze");
        let mut sieben = bild_mit(2);
        sieben.status["sequenzer"]["belegungPlaetze"] = json!([0, 0, 0, 0, 0, 0, 0]);
        let mut unsinn = bild_mit(2);
        unsinn.status["sequenzer"]["belegungPlaetze"] = json!([0, 0, "leer", 0, 0, 0, 0, 0]);
        let mut zu_alt = bild_mit(2);
        zu_alt.alter = std::time::Duration::from_secs(3);
        for (name, bild) in [
            ("Feld fehlt", ohne_feld),
            ("sieben statt acht Plätzen", sieben),
            ("ein Wort ist keine Zahl", unsinn),
            ("Bericht drei Sekunden alt", zu_alt),
        ] {
            assert_eq!(plaetze_im_status(&bild), Belegung::Unbekannt, "{name}");
            let (dienst, leitung) = mit(bild);
            for args in [
                json!({ "leeren": true }),
                json!({ "kopieren": { "von": 1, "nach": 2 } }),
            ] {
                let (z, fehler) = rufe(&dienst, "sequenzer_muster", args.clone());
                assert!(fehler, "{name}, {args}: {z}");
                assert_eq!(status_von(&z), "platz_belegt", "{name}: {z}");
                let text = rufe_text(&dienst, "sequenzer_muster", args);
                assert!(
                    text.contains("als belegt") && text.contains("ueberschreiben"),
                    "{name}: {text}"
                );
            }
            assert!(leitung.gesendet().is_empty(), "{name}: nichts ging hinaus");
        }
        // Kontrolle: Ein Bericht, der die acht Plätze frisch und leer nennt, lässt beides zu.
        let frisch = bild_mit(2);
        assert_eq!(
            plaetze_im_status(&frisch),
            Belegung::Bekannt([false; PLAETZE])
        );
        let (dienst, leitung) = mit(frisch);
        for args in [
            json!({ "leeren": true }),
            json!({ "kopieren": { "von": 1, "nach": 2 } }),
        ] {
            let (z, fehler) = rufe(&dienst, "sequenzer_muster", args);
            assert!(!fehler, "{z}");
        }
        assert_eq!(leitung.gesendet().len(), 2);
    }

    #[test]
    fn mcp_seq_muster_setzt_die_kette_und_schaltet_sie_mit_leerer_liste_ab() {
        let (dienst, leitung) = mit(bild_mit(2));
        let (z, fehler) = rufe(
            &dienst,
            "sequenzer_muster",
            json!({ "kette": [
                { "platz": 1, "wiederholungen": 3 },
                { "platz": 2, "wiederholungen": 1 }
            ] }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(
            leitung.gesendet(),
            [
                (
                    "seqChainStep".to_string(),
                    json!({ "index": 0, "slot": 0, "wiederholungen": 3 })
                ),
                (
                    "seqChainStep".to_string(),
                    json!({ "index": 1, "slot": 1, "wiederholungen": 1 })
                ),
                ("seqChainLength".to_string(), json!({ "laenge": 2 })),
            ]
        );
        assert_eq!(z["sequenzer"]["kette"]["glieder"], json!([[1, 3], [2, 1]]));
        let (z, fehler) = rufe(&dienst, "sequenzer_muster", json!({ "kette": [] }));
        assert!(!fehler, "{z}");
        assert_eq!(
            leitung.gesendet().last(),
            Some(&("seqChainLength".to_string(), json!({ "laenge": 0 })))
        );
        assert!(z["sequenzer"].get("kette").is_none(), "{z}");
    }

    #[test]
    fn mcp_seq_muster_nennt_abweichungen_und_sagt_teilweise_wenn_die_engine_ablehnt() {
        // Die Engine nimmt an, der Bericht zeigt den Schritt aber nicht.
        let (dienst, leitung) = mit(bild_mit(2));
        leitung.wirkt(|typ, f, bild| {
            if typ == "seqStep" && f["schritt"] == 4 {
                bild.status["sequenzer"]["muster"][0][4] = json!(false);
            }
        });
        let args = json!({ "stimmen": { "kick": { "zeile": "x...x..........." } } });
        let (z, fehler) = rufe(&dienst, "sequenzer_muster", args.clone());
        assert!(!fehler, "{z}");
        assert_eq!(
            z["abweichungen"],
            json!(["kick Schritt 5: an/aus gewünscht 1, gemeldet 0"])
        );
        // Die Engine lehnt den zweiten Schritt ab: teilweise, und der Satz zählt.
        let ablehnend = || {
            let (dienst, leitung) = mit(bild_mit(2));
            leitung.lehnt_ab(|typ, f| {
                (typ == "seqStep" && f["schritt"] == 4).then(|| {
                    json!({ "type": "error", "id": 1, "code": "badRequest",
                            "message": "Schritt 4 gibt es nicht" })
                })
            });
            (dienst, leitung)
        };
        let (dienst, leitung) = ablehnend();
        let (z, fehler) = rufe(&dienst, "sequenzer_muster", args.clone());
        assert!(fehler, "{z}");
        assert_eq!(status_von(&z), "teilweise");
        assert_eq!(
            leitung.gesendet().len(),
            2,
            "nach der Absage geht nichts mehr hinaus"
        );
        let (dienst, _) = ablehnend();
        let text = rufe_text(&dienst, "sequenzer_muster", args);
        assert!(text.contains("1 von 2 Befehlen angenommen"), "{text}");
    }
}
