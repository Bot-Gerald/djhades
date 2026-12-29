//! Der Sequenzer als Werkzeug: lesen und Transport, dazu, was die beiden
//! Nachbardateien teilen (Stimmen, Stand, Bild, Befehlsfolge).
//!
//! Die Werkzeuge sind nach Absicht geschnitten, nicht nach Befehl (die Engine kennt
//! über dreissig `seq…`-Befehle). Hier stehen:
//!
//! - `sequenzer_lesen` (`lesen`) — läuft/steht, Tempo, Platz, Ziel, Kette, je
//!   Stimme Klang, Preset, Pegel und das Muster als Zeile (`x...x...x...x...`).
//! - `sequenzer_transport` (`spielen`) — Start, Stopp, Tempo, Angleich an ein
//!   Deck, Ausgabe auf einen Kanal.

use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::Dienst;
use crate::live::{Antwort, DECKS, Setzung, WIRKUNG_FRIST, bool_arg, kanal_aktiv, zahl_arg};
use crate::ws::{Bild, deck_index};
use crate::zaehlung::{GLIED, PLATZ, SCHRITT, stimme as stimmen_zaehlung};
use crate::zustand::{bereinige, kuerzel, runde};

// ── Zahlen ────────────────────────────────────────────────────────────────

/// Sechzehn Schritte sind ein Takt (`SCHRITTE` der Engine).
pub const SCHRITTE: usize = 16;
/// So viele Stimmen führt die Engine höchstens (`MAX_STIMMEN`).
pub const STIMMEN_ENGINE: usize = 64;
const STIMMEN_VORGABE: usize = 4;
pub const KETTE_MAX: usize = 16;
/// Das Tempo, das der Agent stellen darf. Die Engine nimmt 40 bis 220.
pub const BPM_MIN: f64 = 60.0;
pub const BPM_MAX: f64 = 200.0;
/// Wie nah das Tempo des Sequenzers nach `angleichenAn` am klingenden Tempo des
/// Decks liegen muss, damit die Antwort „angeglichen“ sagt (BPM). Das Bild
/// rundet auf ein Zehntel.
pub const ANGLEICH_TOLERANZ_BPM: f64 = 0.1;
/// Der unterste Anschlag des Stimmenpegels: Die Engine bildet ihn auf exakt
/// null ab (`STIMME_MIN_DB`, `stimme_faktor`). Im Bild heisst er `stumm`.
pub const PEGEL_MIN_DB: f64 = -60.0;
/// Wie lange eine Folge von Befehlen im Ganzen höchstens dauern darf. Jeder Befehl
/// hat seine eigene Frist (`BEFEHL_FRIST`, 5 s). Nach der Frist wird kein weiterer
/// Befehl gesendet.
pub const FOLGE_FRIST: Duration = Duration::from_secs(20);

// ── Schemas ───────────────────────────────────────────────────────────────

pub fn schema_lesen() -> Value {
    json!({
        "type": "object",
        "properties": {
            "bereich": {
                "type": "string",
                "enum": ["muster", "detail", "presets"],
                "description": "muster (Vorgabe): Zeilen je Spur. detail: jede Note EINER Spur \
                                genau (stimme nennen). presets: die Kennungen der Klangpalette, \
                                nach Gruppen."
            },
            "projekt": {
                "type": "string",
                "description": "Ein anderes Stück als das offene."
            },
            "platz": {
                "type": "integer",
                "description": "Nummer des Musters, ab 1. Vorgabe: das, das er sieht."
            },
            "takte": schema_takte("die Takte, die er markiert hat, sonst das ganze Muster (höchstens 16 je Ruf)"),
            "stimme": {
                "type": ["string", "integer"],
                "description": "Nur diese Spur, mit jeder Zahl: Name oder Nummer wie im Studio. \
                                Tragen mehrere den Namen, gilt die, die in diesem Muster \
                                spielt. Am Raster für detail: kick, snare, hihat, bass oder \
                                die Nummer."
            },
            "gruppe": {
                "type": "string",
                "description": "Für presets: nur Gruppen, deren Name diesen Text enthält (zum \
                                Beispiel Kick, Bass)."
            }
        }
    })
}

/// `takte` an den beiden Werkzeugen für das offene Stück; `vorgabe` sagt, was ohne sie gilt.
pub fn schema_takte(vorgabe: &str) -> Value {
    json!({
        "type": ["integer", "object"],
        "description": format!("Ein Takt oder {{\"von\": 9, \"bis\": 12}}, ab 1. Vorgabe: {vorgabe}."),
        "properties": { "von": { "type": "integer" }, "bis": { "type": "integer" } }
    })
}

pub fn schema_transport() -> Value {
    json!({
        "type": "object",
        "properties": {
            "laeuft": {
                "type": "boolean",
                "description": "Wahr startet den Sequenzer (bei Schritt 1), falsch hält ihn an."
            },
            "bpm": {
                "type": "number",
                "description": "Tempo, 60 bis 200: des Stücks im Studio, sonst des Rasters."
            },
            "projekt": {
                "type": "string",
                "description": "Welches Stück, wenn mehrere zu sehen sind."
            },
            "angleichenAn": {
                "type": "string",
                "enum": DECKS,
                "description": "Tempo und Schlag einmalig an dieses Deck angleichen. Das Deck \
                                braucht ein erkanntes Beatgrid, und sein klingendes Tempo muss \
                                in 60 bis 200 BPM liegen. Nicht zugleich mit bpm. Ein \
                                späterer Start nimmt den Schlag wieder zurück: Soll beides \
                                gelten, gehört laeuft: true in denselben Ruf."
            },
            "ziel": {
                "type": "string",
                "description": "Wohin der Beat geht: summe (Vorgabe, an EQ und Crossfader \
                                vorbei) oder ein Deck a bis p — dann läuft er durch dessen \
                                Kanalzug (Trim, EQ, Filter, Fader, Crossfader), und der Track \
                                dieses Decks ist währenddessen nicht zu hören (er läuft still \
                                weiter)."
            }
        }
    })
}

// ── Stimmen und Zeilen (reine Rechnung) ───────────────────────────────────

/// Der Name einer Stimme, wie er im Bild und in jedem Satz steht: die vier
/// gebauten haben Namen, die freien die Nummer ihrer Spur am Pult — Index 4 der
/// Engine ist „Spur 5“ (zaehlung.rs).
pub fn stimme_name(index: usize) -> String {
    match index {
        0 => "kick".to_string(),
        1 => "snare".to_string(),
        2 => "hihat".to_string(),
        3 => "bass".to_string(),
        n => stimmen_zaehlung(STIMMEN_ENGINE).nummer(n).to_string(),
    }
}

/// Die Stimme auf der Leitung, wie die Engine sie nennt (`Stimmwahl`): Name für
/// die Indizes 0 bis 3, darüber der Index selbst — hier wird nicht umgerechnet.
pub fn stimme_wert(index: usize) -> Value {
    match index {
        0..=3 => json!(stimme_name(index)),
        n => json!(n),
    }
}

/// Liest eine Stimme aus einem Wort (`kick`, `snare`, `hihat`, `bass`) oder aus
/// ihrer Nummer — gezählt wie die Spuren am Pult, 1 bis `anzahl` (zaehlung.rs) —
/// und prüft, dass der Sequenzer sie führt. Zurück kommt der Index der Engine.
pub fn stimme_aus_text(text: &str, anzahl: usize) -> Result<usize, String> {
    let alle = stimmen_zaehlung(STIMMEN_ENGINE);
    let index = match text.trim() {
        "kick" => 0,
        "snare" => 1,
        "hihat" => 2,
        "bass" => 3,
        zahl => zahl
            .parse::<u64>()
            .ok()
            .and_then(|nummer| alle.index(nummer))
            .ok_or_else(|| {
                format!(
                    "{text:?} ist keine Stimme: erlaubt sind kick, snare, hihat, bass oder die \
                     Nummer der Spur, gezählt wie am Pult ({}).",
                    stimmen_zaehlung(anzahl).bereich()
                )
            })?,
    };
    if index >= anzahl {
        return Err(format!(
            "Stimme {} läuft nicht: Der Sequenzer führt {anzahl} ({}, gezählt wie die Spuren am \
             Pult). Die Zahl der Stimmen stellt der Mensch am Pult ein.",
            stimme_name(index),
            stimmen_zaehlung(anzahl).bereich()
        ));
    }
    Ok(index)
}

/// Dasselbe aus einem JSON-Wert (Wort oder Zahl).
pub fn stimme_aus_wert(wert: &Value, anzahl: usize) -> Result<usize, String> {
    match wert {
        Value::String(text) => stimme_aus_text(text, anzahl),
        Value::Number(zahl) => match zahl.as_u64().and_then(|n| usize::try_from(n).ok()) {
            Some(n) => stimme_aus_text(&n.to_string(), anzahl),
            None => Err(format!(
                "{zahl} ist keine Stimme (eine ganze Zahl ab 1, gezählt wie die Spuren am Pult)."
            )),
        },
        _ => Err("Eine Stimme ist ein Wort (kick, snare, hihat, bass) oder eine Nummer.".into()),
    }
}

/// Die Zeile zu einem Stand: `.` aus, `X` ab Stärke 120, `o` bis Stärke 75, sonst `x`.
pub fn zeile_schreiben(an: &[bool; SCHRITTE], velocity: &[u8; SCHRITTE]) -> String {
    an.iter()
        .zip(velocity)
        .map(|(an, v)| match (an, v) {
            (false, _) => '.',
            (true, v) if *v >= 120 => 'X',
            (true, v) if *v <= 75 => 'o',
            (true, _) => 'x',
        })
        .collect()
}

// ── Der Stand im Statusbericht ────────────────────────────────────────────

/// Was der Statusbericht über das Muster des bearbeiteten Platzes sagt.
#[derive(Debug, Clone, PartialEq)]
pub struct Stand {
    pub an: Vec<[bool; SCHRITTE]>,
    pub velocity: Vec<[u8; SCHRITTE]>,
    pub noten: Vec<[u8; SCHRITTE]>,
    pub gates: [u8; SCHRITTE],
}

fn zahlen_zeile(wert: &Value) -> Option<[u8; SCHRITTE]> {
    let liste = wert.as_array().filter(|l| l.len() == SCHRITTE)?;
    let mut aus = [0u8; SCHRITTE];
    for (stelle, roh) in liste.iter().enumerate() {
        aus[stelle] = u8::try_from(roh.as_u64()?).ok()?;
    }
    Some(aus)
}

fn bool_zeile(wert: &Value) -> Option<[bool; SCHRITTE]> {
    let liste = wert.as_array().filter(|l| l.len() == SCHRITTE)?;
    let mut aus = [false; SCHRITTE];
    for (stelle, roh) in liste.iter().enumerate() {
        aus[stelle] = roh.as_bool()?;
    }
    Some(aus)
}

fn zeilen<T>(wert: &Value, lies: impl Fn(&Value) -> Option<T>) -> Option<Vec<T>> {
    let liste = wert.as_array().filter(|l| !l.is_empty())?;
    liste.iter().map(lies).collect()
}

/// Liest das Muster aus dem `sequenzer`-Teil des Statusberichts (`muster`,
/// `velocity`, `notenStimmen`, `gates`). `None`, wenn ihm etwas fehlt oder die
/// Form nicht stimmt — dann gilt nichts als bekannt.
pub fn stand_aus(sequenzer: &Value) -> Option<Stand> {
    Some(Stand {
        an: zeilen(sequenzer.get("muster")?, bool_zeile)?,
        velocity: zeilen(sequenzer.get("velocity")?, zahlen_zeile)?,
        noten: zeilen(sequenzer.get("notenStimmen")?, zahlen_zeile)?,
        gates: zahlen_zeile(sequenzer.get("gates")?)?,
    })
}

pub fn stimmen_anzahl(bild: &Bild) -> usize {
    bild.status
        .pointer("/sequenzer/stimmen")
        .and_then(Value::as_u64)
        .and_then(|n| usize::try_from(n).ok())
        .map_or(STIMMEN_VORGABE, |n| n.clamp(1, STIMMEN_ENGINE))
}

/// Ob im Muster des bearbeiteten Platzes kein Schritt gesetzt ist.
pub fn muster_leer(sequenzer: &Value) -> bool {
    sequenzer
        .get("muster")
        .and_then(Value::as_array)
        .is_some_and(|zeilen| {
            zeilen.iter().all(|zeile| {
                zeile
                    .as_array()
                    .is_some_and(|z| z.iter().all(|x| x.as_bool() == Some(false)))
            })
        })
}

/// Ob der Platz, der gerade klingt, keine einzige Stimme mit einem Schritt hat.
/// Aus der Belegung der Plätze (`belegungPlaetze`); fehlt sie, entscheidet das
/// Muster des bearbeiteten Platzes. `false`, wenn der Bericht nichts davon sagt.
pub fn klingender_platz_leer(bild: &Bild) -> bool {
    let Some(s) = bild.status.get("sequenzer") else {
        return false;
    };
    let klingt = s
        .get("klingt")
        .and_then(Value::as_u64)
        .and_then(|p| usize::try_from(p).ok());
    if let Some(maske) = klingt.and_then(|p| crate::beat::mask_word(s, "belegungPlaetze", Some(p)))
    {
        return maske == 0;
    }
    muster_leer(s)
}

// ── Das Bild des Sequenzers ───────────────────────────────────────────────

fn zahl(wert: &Value, pfad: &str) -> Option<f64> {
    wert.pointer(pfad).and_then(Value::as_f64)
}

/// Ein Wert je Stimme: aus dem Kanalzug des Berichts (`sequenzer.kanalzug`),
/// sonst aus dem Spiegel der Regler (`einstellungen.mischung`) — beide führen
/// dieselben Namen.
fn stimmen_regler(bild: &Bild, feld: &str, stimme: usize) -> Option<f64> {
    zahl(
        &bild.status,
        &format!("/sequenzer/kanalzug/{feld}/{stimme}"),
    )
    .or_else(|| {
        bild.mischung
            .as_ref()
            .and_then(|m| zahl(m, &format!("/{feld}/{stimme}")))
    })
}

/// Der Pegel einer Stimme in dB (`seqStimmeGainDb`).
pub fn stimmen_pegel(bild: &Bild, stimme: usize) -> Option<f64> {
    stimmen_regler(bild, "seqStimmeGainDb", stimme)
}

/// Der Send einer Stimme in das Effektpaar (`seqStimmeSend`).
pub fn stimmen_send(bild: &Bild, stimme: usize) -> Option<f64> {
    stimmen_regler(bild, "seqStimmeSend", stimme)
}

/// Das klingende Tempo eines Decks, wie der Statusbericht es nennt
/// (`decks[].effektiveBpm`, Grid-Tempo mal Pitch) — `None`, wenn er keines
/// nennt (kein Track, kein Beatgrid).
pub fn deck_tempo(bild: &Bild, index: usize) -> Option<f64> {
    zahl(&bild.status, &format!("/decks/{index}/effektiveBpm"))
        .filter(|bpm| bpm.is_finite() && *bpm > 0.0)
}

/// Wohin der Beat geht: `summe` oder das Deck (`mischung.seqZiel`, der Index
/// des Kanals oder `null`).
pub fn ziel_wort(bild: &Bild) -> String {
    bild.mischung
        .as_ref()
        .and_then(|m| m.get("seqZiel"))
        .and_then(Value::as_u64)
        .and_then(|i| usize::try_from(i).ok())
        .map_or_else(|| "summe".to_string(), kuerzel)
}

/// Die Stimmen, die Schritte haben, aber weder Klang noch Clip: Sie bleiben still.
fn stille_stimmen(sequenzer: &Value, stand: &Stand, anzahl: usize) -> Vec<String> {
    (0..anzahl.min(stand.an.len()))
        .filter(|i| {
            stand.an[*i].iter().any(|an| *an)
                && sequenzer
                    .pointer(&format!("/klaenge/{i}"))
                    .and_then(Value::as_str)
                    == Some("stumm")
                && crate::beat::mask_word(sequenzer, "clips", None)
                    .is_none_or(|maske| maske & (1u64 << i) == 0)
        })
        .map(stimme_name)
        .collect()
}

/// Das Bild des Sequenzers für ein Modell: Transport, Kette und jede Stimme mit
/// ihrem Klang und ihrer Zeile. `detail` nennt von einer Stimme je gesetztem
/// Schritt die Stärke und die Tonhöhe.
///
/// Wie in `zustand`: Ein Kennzeichen steht nur, wenn es wahr ist oder von der
/// Ausgangsstellung abweicht (`klingt`, `stumm`, `send`, `laengen`, `kette`).
pub fn sequenzer_bild(bild: &Bild, detail: Option<usize>) -> Value {
    let Some(s) = bild.status.get("sequenzer").filter(|s| s.is_object()) else {
        return json!({ "vorhanden": false });
    };
    let anzahl = stimmen_anzahl(bild);
    let stand = stand_aus(s);
    let ganz = |feld: &str| {
        if feld == "clips" {
            crate::beat::mask_word(s, feld, None)
        } else {
            s.get(feld).and_then(Value::as_u64)
        }
    };
    let mut b = Map::new();
    if let Some(aufnahme) = bild.status.get("seqAufnahme") {
        b.insert("aufnahme".into(), aufnahme.clone());
    }
    b.insert(
        "laeuft".into(),
        json!(s.get("laeuft").and_then(Value::as_bool).unwrap_or(false)),
    );
    b.insert(
        "bpm".into(),
        zahl(s, "/bpm").map_or(Value::Null, |x| json!(runde(x, 1))),
    );
    // Plätze, Glieder und Schritte stehen im Bild, wie das Pult sie nennt: ab 1
    // (zaehlung.rs). `platz` ist „Muster n“.
    b.insert("platz".into(), PLATZ.nummer_wert(ganz("platz")));
    if ganz("klingt") != ganz("platz") {
        b.insert("klingt".into(), PLATZ.nummer_wert(ganz("klingt")));
    }
    b.insert("ziel".into(), json!(ziel_wort(bild)));
    if let Some(db) = zahl(s, "/kanalzug/seqGainDb")
        .or_else(|| bild.mischung.as_ref().and_then(|m| zahl(m, "/seqGainDb")))
        .filter(|db| db.abs() > 0.05)
    {
        b.insert("pegelDb".into(), json!(runde(db, 1)));
    }
    if let Some(stand) = &stand
        && stand.gates.iter().any(|g| *g != 1)
    {
        b.insert("laengen".into(), json!(stand.gates));
    }

    let mut stimmen = Vec::new();
    for i in 0..anzahl {
        let mut e = Map::new();
        e.insert("stimme".into(), json!(stimme_name(i)));
        if let Some(spiel) = s.pointer(&format!("/spielweisen/{i}")) {
            e.insert("spielweise".into(), spiel.clone());
        }
        let klang = s
            .pointer(&format!("/klaenge/{i}"))
            .and_then(Value::as_str)
            .unwrap_or("?");
        e.insert("klang".into(), json!(bereinige(klang, 20)));
        if let Some(preset) = s.pointer(&format!("/presets/{i}")).and_then(Value::as_str) {
            e.insert("preset".into(), json!(bereinige(preset, 40)));
        }
        if let Some(db) = stimmen_pegel(bild, i) {
            e.insert("pegelDb".into(), json!(runde(db, 1)));
            if db <= PEGEL_MIN_DB + 0.05 {
                e.insert("stumm".into(), json!(true));
            }
        }
        if let Some(send) = stimmen_send(bild, i).filter(|x| *x > 0.005) {
            e.insert("send".into(), json!(runde(send, 2)));
        }
        if let Some(stand) = &stand
            && let (Some(an), Some(velocity)) = (stand.an.get(i), stand.velocity.get(i))
        {
            e.insert("zeile".into(), json!(zeile_schreiben(an, velocity)));
        }
        stimmen.push(Value::Object(e));
    }
    b.insert("stimmen".into(), Value::Array(stimmen));

    // Die anderen Plätze, in denen etwas steht (`belegungPlaetze`: ein Wort je
    // Platz, ein Bit je Stimme). Der bearbeitete steht oben als Zeilen.
    if let Some(plaetze) = s.get("belegungPlaetze").and_then(Value::as_array) {
        let belegt: Vec<usize> = plaetze
            .iter()
            .enumerate()
            .filter(|(platz, _wort)| {
                crate::beat::mask_word(s, "belegungPlaetze", Some(*platz)).is_some_and(|m| m != 0)
                    && Some(*platz as u64) != ganz("platz")
            })
            .map(|(platz, _)| PLATZ.nummer(platz))
            .collect();
        if !belegt.is_empty() {
            b.insert("weiterePlaetze".into(), json!(belegt));
        }
    }

    // Die Kette, wenn es eine gibt: Paare [platz, wiederholungen] — der Platz als
    // „Muster n“, das klingende Glied und sein Durchlauf ab 1, wie die Oberfläche
    // sie zeigt („Glied 2, Takt 1 von 4“).
    let ketten_laenge = ganz("kettenLaenge")
        .and_then(|n| usize::try_from(n).ok())
        .unwrap_or(0)
        .min(KETTE_MAX);
    if ketten_laenge > 0 {
        let glieder: Vec<Value> = s
            .get("kette")
            .and_then(Value::as_array)
            .map(|paare| {
                paare
                    .iter()
                    .take(ketten_laenge)
                    .map(|paar| {
                        json!([
                            PLATZ.nummer_wert(paar.get(0).and_then(Value::as_u64)),
                            paar.get(1).cloned().unwrap_or(Value::Null),
                        ])
                    })
                    .collect()
            })
            .unwrap_or_default();
        b.insert(
            "kette".into(),
            json!({
                "glieder": glieder,
                "glied": GLIED.nummer_wert(ganz("glied")),
                "durchlauf": ganz("durchlauf").map(|d| d + 1),
            }),
        );
    }

    if let Some(stand) = &stand {
        let stille = stille_stimmen(s, stand, anzahl);
        if !stille.is_empty() {
            b.insert(
                "ohneKlang".into(),
                json!(format!(
                    "{} hat Schritte, aber keinen Klang (stumm) und bleibt still: \
                     sequenzer_klang mit preset gibt ihr einen.",
                    stille.join(", ")
                )),
            );
        }
        if let Some(i) = detail.filter(|i| *i < stand.an.len()) {
            let gesetzt: Vec<Value> = (0..SCHRITTE)
                .filter(|schritt| stand.an[i][*schritt])
                .map(|schritt| {
                    json!({
                        "schritt": SCHRITT.nummer(schritt),
                        "velocity": stand.velocity[i][schritt],
                        "note": stand.noten.get(i).map(|z| z[schritt]),
                    })
                })
                .collect();
            b.insert(
                "detail".into(),
                json!({ "stimme": stimme_name(i), "schritte": gesetzt }),
            );
        }
    }
    Value::Object(b)
}

// ── sequenzer_transport: der Plan ────────────────────────────────────────

/// Der geprüfte Aufruf von `sequenzer_transport`.
#[derive(Debug, Clone, PartialEq)]
pub struct TransportPlan {
    pub laeuft: Option<bool>,
    pub bpm: Option<f64>,
    pub angleichen_an: Option<(String, usize)>,
    /// `Some(None)`: Summe. `Some(Some(deck))`: auf diesen Kanal.
    pub ziel: Option<Option<(String, usize)>>,
}

const TRANSPORT_FELDER: [&str; 4] = ["laeuft", "bpm", "angleichenAn", "ziel"];

/// Zerlegt einen Aufruf von `sequenzer_transport` und prüft alles, bevor
/// etwas gesendet wird.
pub fn plane_transport(args: &Value, bild: &Bild) -> Result<TransportPlan, String> {
    let Some(objekt) = args.as_object() else {
        return Err(
            "sequenzer_transport erwartet ein Objekt (laeuft, bpm, angleichenAn, ziel).".into(),
        );
    };
    if let Some(fremd) = objekt
        .keys()
        .find(|k| !TRANSPORT_FELDER.contains(&k.as_str()))
    {
        return Err(format!(
            "sequenzer_transport kennt {fremd:?} nicht. Erlaubt sind {}.",
            TRANSPORT_FELDER.join(", ")
        ));
    }
    let laeuft = bool_arg(args, "laeuft")?;
    let bpm = match zahl_arg(args, "bpm")? {
        None => None,
        Some(bpm) if (BPM_MIN..=BPM_MAX).contains(&bpm) => Some(bpm),
        Some(bpm) => {
            return Err(format!(
                "Tempo {bpm} BPM liegt ausserhalb dessen, was für dich gilt ({BPM_MIN} bis \
                 {BPM_MAX}; die Engine nimmt 40 bis 220). Gesendet wurde nichts."
            ));
        }
    };
    let deck = |feld: &str, text: &str| -> Result<(String, usize), String> {
        let Some(index) = deck_index(text) else {
            return Err(format!(
                "{feld}: {text:?} ist kein Deck (erlaubt sind a bis p)."
            ));
        };
        kanal_aktiv(bild, text, index)?;
        Ok((text.to_string(), index))
    };
    let angleichen_an = match objekt.get("angleichenAn").filter(|d| !d.is_null()) {
        None => None,
        Some(Value::String(text)) => Some(deck("angleichenAn", text)?),
        Some(_) => return Err("angleichenAn ist ein Deck, a bis p.".into()),
    };
    // Der zweite Weg zu einem Tempo: Der Angleich übernimmt das klingende Tempo des
    // Decks. Nennt der Bericht es, gilt dieselbe Grenze wie für bpm - vor dem Senden.
    if let Some((deck, index)) = &angleichen_an
        && let Some(tempo) = deck_tempo(bild, *index)
        && !(BPM_MIN..=BPM_MAX).contains(&tempo)
    {
        return Err(format!(
            "Deck {deck} klingt mit {} BPM: angleichenAn stellte den Sequenzer auf dieses Tempo, \
             und das liegt ausserhalb dessen, was für dich gilt ({BPM_MIN} bis {BPM_MAX}; die \
             Engine nimmt 40 bis 220). Gesendet wurde nichts.",
            runde(tempo, 1)
        ));
    }
    if bpm.is_some() && angleichen_an.is_some() {
        return Err(
            "bpm und angleichenAn zugleich widersprechen sich: Der Angleich setzt das Tempo \
             des Decks. Nenne eines."
                .into(),
        );
    }
    let ziel = match objekt.get("ziel").filter(|z| !z.is_null()) {
        None => None,
        Some(Value::String(text)) if text == "summe" => Some(None),
        Some(Value::String(text)) => Some(Some(deck("ziel (summe oder ein Deck)", text)?)),
        Some(_) => return Err("ziel ist summe oder ein Deck, a bis p.".into()),
    };
    if laeuft.is_none() && bpm.is_none() && angleichen_an.is_none() && ziel.is_none() {
        return Err(
            "sequenzer_transport hat nichts zu tun: Nenne laeuft, bpm, angleichenAn oder ziel."
                .into(),
        );
    }
    Ok(TransportPlan {
        laeuft,
        bpm,
        angleichen_an,
        ziel,
    })
}

impl TransportPlan {
    /// Die Befehle in der Reihenfolge, in der sie wirken sollen: erst wohin und
    /// wie schnell, dann Start oder Stopp, zuletzt das Angleichen.
    ///
    /// Das Angleichen kommt nach dem Start, weil `starte()` der Engine bei einem
    /// stehenden Sequenzer den Zähler auf null setzt (`sample = 0`,
    /// `audio/sequenzer/mod.rs`) und damit den Schlag wegnimmt, den
    /// `phase_setzen` eben gestellt hat. Ein Angleichen *vor* dem Start gliche
    /// nur das Tempo an.
    pub fn befehle(&self) -> Vec<Setzung> {
        let mut aus = Vec::new();
        if let Some(ziel) = &self.ziel {
            aus.push(Setzung {
                typ: "seqZiel",
                felder: json!({ "deck": ziel.as_ref().map(|(d, _)| d) }),
            });
        }
        if let Some(bpm) = self.bpm {
            aus.push(Setzung {
                typ: "seqBpm",
                felder: json!({ "bpm": bpm }),
            });
        }
        match self.laeuft {
            Some(true) => aus.push(Setzung {
                typ: "seqStart",
                felder: json!({}),
            }),
            Some(false) => aus.push(Setzung {
                typ: "seqStop",
                felder: json!({}),
            }),
            None => {}
        }
        if let Some((deck, _)) = &self.angleichen_an {
            aus.push(Setzung {
                typ: "seqAngleichen",
                felder: json!({ "deck": deck }),
            });
        }
        aus
    }
}

// ── Die Werkzeuge ─────────────────────────────────────────────────────────

impl Dienst {
    /// Sendet die Befehle der Reihe nach. Gibt die Zahl der angenommenen zurück
    /// oder den fertigen Werkzeugfehler: `abgelehnt`, wenn schon der erste Befehl
    /// des Rufs scheitert (`schon` zählt die aus früheren Folgen desselben Rufs),
    /// sonst `teilweise` — und der Satz nennt, wie viele angenommen sind.
    pub(crate) fn sende_folge(
        &self,
        befehle: &[Setzung],
        schon: usize,
        gesamt: usize,
    ) -> Result<usize, Value> {
        self.sende_folge_in(befehle, schon, gesamt, FOLGE_FRIST)
    }

    /// Dasselbe mit einer Gesamtfrist: Der erste Befehl geht immer hinaus; ist die
    /// Frist beim nächsten abgelaufen, endet die Folge mit `teilweise`.
    pub(crate) fn sende_folge_in(
        &self,
        befehle: &[Setzung],
        schon: usize,
        gesamt: usize,
        frist: Duration,
    ) -> Result<usize, Value> {
        let beginn = Instant::now();
        let mut gesendet = 0usize;
        for setzung in befehle {
            if gesendet > 0 && beginn.elapsed() >= frist {
                return Err(self.live_fehler(
                    &format!(
                        "Die Engine antwortet zu langsam: Nach {} s sind {} von {gesamt} Befehlen \
                         angenommen, der Rest wird nicht mehr gesendet. sequenzer_lesen zeigt, \
                         was gilt.",
                        frist.as_secs(),
                        schon + gesendet
                    ),
                    "teilweise",
                ));
            }
            let (satz, status) = match self.sende(setzung) {
                Ok(Antwort::Ok(_)) => {
                    gesendet += 1;
                    continue;
                }
                Ok(Antwort::Absage { satz, .. }) => (satz, "abgelehnt"),
                Err(fehler) => (fehler.satz(), fehler.status()),
            };
            let angenommen = schon + gesendet;
            return Err(if angenommen == 0 {
                self.live_fehler(&format!("{satz} Gesendet wurde sonst nichts."), status)
            } else {
                self.live_fehler(
                    &format!(
                        "{satz} Davor wurden {angenommen} von {gesamt} Befehlen angenommen; \
                         sequenzer_lesen zeigt, was gilt."
                    ),
                    "teilweise",
                )
            });
        }
        Ok(gesendet)
    }

    // ── sequenzer_lesen ───────────────────────────────────────────────────

    pub(crate) fn sequenzer_lesen(&self, args: &Value) -> Value {
        let bereich = match args.get("bereich").filter(|b| !b.is_null()) {
            None => "muster",
            Some(Value::String(wort))
                if ["muster", "detail", "presets"].contains(&wort.as_str()) =>
            {
                wort.as_str()
            }
            Some(sonst) => {
                return self.live_fehler(
                    &format!("bereich {sonst} gibt es nicht: muster, detail oder presets."),
                    "ungueltig",
                );
            }
        };
        if bereich == "presets" {
            return self.sequenzer_presets(args);
        }
        let bild = match self.leitung_bild() {
            Ok(bild) => bild,
            Err(fehler) => return fehler,
        };
        let detail = if bereich == "detail" {
            let Some(wert) = args.get("stimme").filter(|s| !s.is_null()) else {
                return self.live_fehler(
                    "bereich detail braucht stimme: kick, snare, hihat, bass oder eine Nummer.",
                    "ungueltig",
                );
            };
            match stimme_aus_wert(wert, stimmen_anzahl(&bild)) {
                Ok(i) => Some(i),
                Err(satz) => return self.live_fehler(&satz, "ungueltig"),
            }
        } else {
            None
        };
        self.werkzeug_ok("", None, "ok", sequenzer_bild(&bild, detail))
    }

    // ── sequenzer_transport ───────────────────────────────────────────────

    pub(crate) fn sequenzer_transport(&self, args: &Value) -> Value {
        let bild = match self.leitung_bild() {
            Ok(bild) => bild,
            Err(fehler) => return fehler,
        };
        let plan = match plane_transport(args, &bild) {
            Ok(plan) => plan,
            Err(satz) => return self.live_fehler(&satz, "ungueltig"),
        };
        let befehle = plan.befehle();
        let gesendet = match self.sende_folge(&befehle, 0, befehle.len()) {
            Ok(n) => n,
            Err(fehler) => return fehler,
        };
        // Der Bericht zeigt, was gilt: läuft, Tempo, Ziel. Auf das Gewollte warten, nicht
        // auf irgendeine Änderung - gezählt ab dem Bericht, der nach der letzten Annahme
        // vorlag.
        let nr = self.leitung.bild().map_or(bild.status_nr, |b| b.status_nr);
        let ziel_soll = plan.ziel.as_ref().map(|z| {
            z.as_ref()
                .map_or_else(|| "summe".to_string(), |(deck, _)| deck.clone())
        });
        let abweichungen = |b: &Bild| -> Vec<String> {
            let mut aus = Vec::new();
            let s = b.status.get("sequenzer");
            let laeuft = s.and_then(|s| s.get("laeuft")).and_then(Value::as_bool);
            if let Some(soll) = plan.laeuft
                && laeuft != Some(soll)
            {
                aus.push(format!("laeuft: gewünscht {soll}, gemeldet {laeuft:?}"));
            }
            let bpm = s.and_then(|s| zahl(s, "/bpm"));
            if let Some(soll) = plan.bpm
                && !bpm.is_some_and(|x| (x - soll).abs() < 0.05)
            {
                aus.push(format!("bpm: gewünscht {soll}, gemeldet {bpm:?}"));
            }
            if let Some(soll) = &ziel_soll
                && &ziel_wort(b) != soll
            {
                aus.push(format!("ziel: gewünscht {soll}, gemeldet {}", ziel_wort(b)));
            }
            // Das Angleichen: Das `ok` der Engine sagt nur, dass sie den Befehl angenommen
            // hat. Ob das Tempo stimmt, zeigt der Bericht - das Tempo des Sequenzers neben dem
            // klingenden Tempo des Decks.
            if let Some((deck, index)) = &plan.angleichen_an {
                if let (Some(ist), Some(soll)) = (bpm, deck_tempo(b, *index))
                    && (ist - soll).abs() >= ANGLEICH_TOLERANZ_BPM
                {
                    aus.push(format!(
                        "angleichenAn: Das Tempo ist NICHT angeglichen - der Sequenzer steht auf \
                         {} BPM, Deck {deck} klingt mit {} BPM",
                        runde(ist, 1),
                        runde(soll, 1)
                    ));
                }
                // Die Grenze gilt auch für das, was herauskam: War das Tempo des Decks
                // vorab nicht bekannt, steht hier Soll und Ist.
                if let Some(ist) = bpm
                    && !(BPM_MIN..=BPM_MAX).contains(&ist)
                {
                    aus.push(format!(
                        "bpm: Für dich gelten {BPM_MIN} bis {BPM_MAX} BPM, nach dem Angleichen \
                         steht der Sequenzer auf {} BPM - stell es mit bpm zurück",
                        runde(ist, 1)
                    ));
                }
            }
            aus
        };
        // Das Angleichen rechnet der Callback (Tempo und Schlag aus der Position des
        // Decks): Sein Ergebnis steht erst im zweiten Bericht danach.
        let berichte = if plan.angleichen_an.is_some() { 2 } else { 1 };
        let danach = self
            .leitung
            .warte(
                &|b| b.status_nr >= nr + berichte && abweichungen(b).is_empty(),
                WIRKUNG_FRIST,
            )
            .ok()
            .or_else(|| self.leitung.bild().ok());
        let Some(danach) = danach else {
            return self.live_fehler(
                "Die Engine hat die Befehle angenommen, der Statusbericht ist aber nicht zu \
                 lesen. sequenzer_lesen zeigt, was gilt.",
                "status_fehlt",
            );
        };
        let abweichend = abweichungen(&danach);
        let laeuft_jetzt = danach
            .status
            .pointer("/sequenzer/laeuft")
            .and_then(Value::as_bool)
            .unwrap_or(false);
        let mut hinweise: Vec<String> = Vec::new();
        if let Some((deck, index)) = &plan.angleichen_an {
            // „Angeglichen“ sagt die Antwort nur, wenn der Bericht es zeigt - mit
            // beiden Zahlen. Zeigt er etwas anderes, steht es oben unter den
            // Abweichungen; nennt er für das Deck kein Tempo, sagt der Hinweis genau das.
            let ist = zahl(&danach.status, "/sequenzer/bpm");
            match (ist, deck_tempo(&danach, *index)) {
                (Some(ist), Some(soll)) if (ist - soll).abs() < ANGLEICH_TOLERANZ_BPM => {
                    hinweise.push(format!(
                        "Das Tempo ist angeglichen: Sequenzer {} BPM, Deck {deck} {} BPM.",
                        runde(ist, 1),
                        runde(soll, 1)
                    ));
                }
                (ist, None) => hinweise.push(format!(
                    "Die Engine hat das Angleichen angenommen. Bestätigen lässt es sich hier \
                     nicht: Der Bericht nennt für Deck {deck} kein klingendes Tempo; der \
                     Sequenzer steht auf {} BPM.",
                    ist.map_or("unbekannt".to_string(), |x| runde(x, 1).to_string())
                )),
                _ => {}
            }
            if !laeuft_jetzt {
                hinweise.push(
                    "Der Sequenzer steht: Ein späterer Start beginnt bei Schritt 1 und nimmt den \
                     Schlag zurück. Tempo und Schlag zugleich: laeuft true und angleichenAn in \
                     einem Ruf."
                        .to_string(),
                );
            }
        }
        // Ein Beat auf einem Kanal ersetzt dessen Deck.
        if let Some(Some((deck, index))) = &plan.ziel
            && danach
                .status
                .pointer(&format!("/decks/{index}/hatTrack"))
                .and_then(Value::as_bool)
                == Some(true)
        {
            hinweise.push(format!(
                "Deck {deck} hat einen Track: Er läuft still weiter und ist nicht zu hören, \
                 solange der Beat auf Kanal {deck} liegt (ziel summe gibt ihn zurück)."
            ));
        }
        if plan.laeuft == Some(true) && klingender_platz_leer(&danach) {
            hinweise.push(
                "Der Platz, der klingt, ist leer: Es läuft, aber es klingt nichts. \
                 sequenzer_muster setzt Schritte."
                    .to_string(),
            );
        }
        let mut mehr = json!({
            "gesendet": gesendet,
            "sequenzer": sequenzer_bild(&danach, None),
        });
        if let Some(objekt) = mehr.as_object_mut() {
            if !hinweise.is_empty() {
                objekt.insert("hinweise".into(), json!(hinweise));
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
        Puppenleitung, alle_rechte, bild_mit, dienst_mit_leitung, lade_deck, rechte_ohne, rufe,
        rufe_text, sequenzer_leer,
    };
    use crate::ws::LeitungsFehler;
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

    fn arten(leitung: &Puppenleitung) -> Vec<String> {
        leitung.gesendet().into_iter().map(|(typ, _)| typ).collect()
    }

    /// Ein Bild mit `stimmen` Stimmen, alle mit vollem Muster, Preset, Send und
    /// Kette: der ungünstigste Fall für die Grösse.
    fn volles_bild(stimmen: usize) -> Bild {
        let mut bild = bild_mit(2);
        let mut s = sequenzer_leer(stimmen);
        for i in 0..stimmen {
            s["muster"][i] = json!(vec![true; 16]);
            s["velocity"][i] = json!(vec![127; 16]);
            s["klaenge"][i] = json!("hihat");
            s["presets"][i] = json!("hihat-offen-lang");
            s["kanalzug"]["seqStimmeGainDb"][i] = json!(-12.5);
            s["kanalzug"]["seqStimmeSend"][i] = json!(0.25);
        }
        s["gates"] = json!(vec![16; 16]);
        s["kettenLaenge"] = json!(16);
        s["kette"] = json!(vec![json!([7, 64]); 16]);
        s["glied"] = json!(15);
        s["durchlauf"] = json!(63);
        s["klingt"] = json!(7);
        s["belegungPlaetze"] = json!(vec![255; 8]);
        s["laeuft"] = json!(true);
        bild.status["sequenzer"] = s;
        bild.mischung.as_mut().expect("Spiegel")["seqGainDb"] = json!(-6.0);
        bild.mischung.as_mut().expect("Spiegel")["seqZiel"] = json!(1);
        bild
    }

    // ── reine Rechnung ────────────────────────────────────────────────────

    #[test]
    fn mcp_seq_die_zeile_zeigt_an_aus_und_die_stufen_der_staerke() {
        let mut an = [false; SCHRITTE];
        let mut velocity = [100u8; SCHRITTE];
        for (schritt, v) in [
            (0, 127),
            (1, 120),
            (2, 119),
            (3, 100),
            (4, 76),
            (5, 75),
            (6, 1),
        ] {
            an[schritt] = true;
            velocity[schritt] = v;
        }
        // Ein Schritt, der aus ist, bleibt ein Punkt - gleich, welche Stärke er trägt.
        velocity[7] = 127;
        assert_eq!(zeile_schreiben(&an, &velocity), "XXxxxoo.........");
    }

    #[test]
    fn mcp_seq_stimmen_haben_namen_oder_nummern_und_muessen_laufen() {
        assert_eq!(stimme_aus_text("kick", 4), Ok(0));
        assert_eq!(stimme_aus_text("bass", 4), Ok(3));
        // Die Nummer zählt wie die Spuren am Pult: beide Enden, 1 ist die Kick.
        assert_eq!(stimme_aus_text("1", 4), Ok(0));
        assert_eq!(stimme_aus_text("3", 4), Ok(2));
        assert_eq!(stimme_aus_text("4", 4), Ok(3));
        assert_eq!(stimme_aus_wert(&json!(8), 8), Ok(7));
        assert_eq!(stimme_aus_wert(&json!(16), 16), Ok(15));
        for n in [17, 31, 32, 33, 63, 64] {
            assert_eq!(stimme_aus_wert(&json!(n), n), Ok(n - 1));
            assert_eq!(stimme_name(n - 1), n.to_string());
            assert_eq!(stimme_wert(n - 1), json!(n - 1));
        }
        assert!(stimme_aus_wert(&json!(65), 64).is_err());
        // Kontrolle: Die 0 ist keine Stimme, und der Satz nennt 1 bis 4.
        let null = stimme_aus_text("0", 4).unwrap_err();
        assert!(
            null.contains("keine Stimme") && null.contains("1 bis 4"),
            "{null}"
        );
        assert!(stimme_aus_wert(&json!(0), 4).is_err());
        // Eine Stimme, die der Sequenzer nicht führt, ist keine.
        let fuenf = stimme_aus_text("5", 4).unwrap_err();
        assert!(
            fuenf.contains("läuft nicht") && fuenf.contains("1 bis 4"),
            "{fuenf}"
        );
        assert!(stimme_aus_wert(&json!(17), 16).is_err());
        // Im Bild heisst die fünfte Stimme 5 und die letzte 16; zur Engine geht ihr Index.
        assert_eq!(stimme_name(4), "5");
        assert_eq!(stimme_name(15), "16");
        assert_eq!(stimme_wert(4), json!(4));
        assert_eq!(stimme_wert(15), json!(15));
        assert!(
            stimme_aus_text("tom", 4)
                .unwrap_err()
                .contains("keine Stimme")
        );
        assert!(stimme_aus_wert(&json!(-1), 4).is_err());
        assert!(stimme_aus_wert(&json!(1.5), 4).is_err());
        assert!(stimme_aus_wert(&json!(true), 4).is_err());
    }

    // ── sequenzer_lesen ───────────────────────────────────────────────────

    #[test]
    fn mcp_seq_lesen_zeigt_transport_ziel_und_je_stimme_klang_pegel_und_zeile() {
        let mut bild = bild_mit(2);
        {
            let s = &mut bild.status["sequenzer"];
            s["bpm"] = json!(135.04);
            s["laeuft"] = json!(true);
            for schritt in [0, 4, 8, 12] {
                s["muster"][0][schritt] = json!(true);
            }
            s["muster"][2][2] = json!(true);
            s["velocity"][2][2] = json!(60);
            s["presets"][0] = json!("kick-hart");
            s["kanalzug"]["seqStimmeGainDb"][0] = json!(-5.75);
            s["kanalzug"]["seqStimmeGainDb"][1] = json!(-60.0);
            s["kanalzug"]["seqStimmeSend"][2] = json!(0.3);
        }
        let (dienst, leitung) = mit(bild);
        let (z, fehler) = rufe(&dienst, "sequenzer_lesen", json!({}));
        assert!(!fehler, "{z}");
        assert_eq!(z["laeuft"], true);
        assert_eq!(z["bpm"], 135.0);
        // Platz 0 der Engine ist „Muster 1“ am Pult.
        assert_eq!(z["platz"], 1);
        assert_eq!(z["ziel"], "summe");
        assert!(
            z.get("klingt").is_none(),
            "ohne Kette klingt der Platz: {z}"
        );
        assert!(z.get("kette").is_none(), "{z}");
        let stimmen = z["stimmen"].as_array().expect("Stimmen");
        assert_eq!(stimmen.len(), 4, "ein frischer Sequenzer führt vier");
        assert_eq!(stimmen[0]["stimme"], "kick");
        assert_eq!(stimmen[0]["klang"], "kick");
        assert_eq!(stimmen[0]["preset"], "kick-hart");
        assert_eq!(stimmen[0]["pegelDb"], -5.8);
        assert_eq!(stimmen[0]["zeile"], "x...x...x...x...");
        assert!(stimmen[0].get("stumm").is_none());
        assert_eq!(stimmen[1]["stumm"], true, "-60 dB ist still");
        assert!(stimmen[1].get("preset").is_none(), "von Hand eingestellt");
        assert_eq!(stimmen[2]["zeile"], "..o.............");
        assert_eq!(stimmen[2]["send"], 0.3);
        assert_eq!(stimmen[3]["zeile"], "................");
        assert!(leitung.gesendet().is_empty(), "Lesen sendet nichts");
    }

    #[test]
    fn mcp_seq_lesen_bleibt_bei_acht_vollen_stimmen_unter_2000_zeichen() {
        // Der ungünstigste Fall bei acht Stimmen: jede mit Preset, Pegel, Send und
        // vollem Muster, dazu sechzehn Kettenglieder, Längen und belegte Plätze.
        let (dienst, _) = mit(volles_bild(8));
        let text = rufe_text(&dienst, "sequenzer_lesen", json!({}));
        let zeichen = text.chars().count();
        eprintln!("sequenzer_lesen, acht volle Stimmen: {zeichen} Zeichen");
        assert!(zeichen < 2000, "{zeichen} Zeichen: {text}");
        // Kontrolle: Der Melder kann anschlagen - sechzehn solche Stimmen liegen darüber.
        let (dienst, _) = mit(volles_bild(16));
        let gross = rufe_text(&dienst, "sequenzer_lesen", json!({}))
            .chars()
            .count();
        eprintln!("sequenzer_lesen, sechzehn volle Stimmen: {gross} Zeichen");
        assert!(gross >= 2000, "{gross}");
        // Und der gewöhnliche Fall, vier Stimmen frisch.
        let (dienst, _) = mit(bild_mit(2));
        let klein = rufe_text(&dienst, "sequenzer_lesen", json!({}))
            .chars()
            .count();
        eprintln!("sequenzer_lesen, vier frische Stimmen: {klein} Zeichen");
        assert!(klein < 700, "{klein}");
    }

    #[test]
    fn mcp_seq_lesen_zeigt_kette_ziel_und_plaetze_nur_wenn_sie_abweichen() {
        let (dienst, _) = mit(volles_bild(4));
        let (z, fehler) = rufe(&dienst, "sequenzer_lesen", json!({}));
        assert!(!fehler, "{z}");
        assert_eq!(z["ziel"], "b", "seqZiel ist der Index des Kanals");
        // Alles zählt wie das Pult: Platz 7 der Engine ist „Muster 8“, Glied 15 ist
        // „Glied 16“, Durchlauf 63 ist „Takt 64 von 64“.
        assert_eq!(z["klingt"], 8);
        assert_eq!(z["pegelDb"], -6.0);
        assert_eq!(z["kette"]["glieder"].as_array().map(Vec::len), Some(16));
        assert_eq!(z["kette"]["glieder"][0], json!([8, 64]));
        assert_eq!(z["kette"]["glied"], 16);
        assert_eq!(z["kette"]["durchlauf"], 64);
        assert_eq!(z["laengen"].as_array().map(Vec::len), Some(16));
        // Der bearbeitete Platz (Muster 1) steht als Zeilen da, nicht noch einmal in der Liste.
        assert_eq!(z["platz"], 1);
        assert_eq!(z["weiterePlaetze"], json!([2, 3, 4, 5, 6, 7, 8]));
    }

    #[test]
    fn mcp_seq_lesen_detail_nennt_staerke_und_tonhoehe_der_gesetzten_schritte() {
        let mut bild = bild_mit(2);
        {
            let s = &mut bild.status["sequenzer"];
            s["muster"][3][0] = json!(true);
            s["muster"][3][6] = json!(true);
            s["velocity"][3][6] = json!(90);
            s["notenStimmen"][3][6] = json!(43);
        }
        let (dienst, _) = mit(bild);
        let (z, fehler) = rufe(
            &dienst,
            "sequenzer_lesen",
            json!({ "bereich": "detail", "stimme": "bass" }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(z["detail"]["stimme"], "bass");
        assert_eq!(
            z["detail"]["schritte"],
            json!([
                { "schritt": 1, "velocity": 100, "note": 36 },
                { "schritt": 7, "velocity": 90, "note": 43 }
            ])
        );
        // Ohne Stimme, mit einer, die nicht läuft, und mit einem fremden Bereich: Absage.
        for args in [
            json!({ "bereich": "detail" }),
            json!({ "bereich": "detail", "stimme": 5 }),
            json!({ "bereich": "detail", "stimme": 0 }),
            json!({ "bereich": "detail", "stimme": "tom" }),
            json!({ "bereich": "alles" }),
            json!({ "bereich": 3 }),
        ] {
            let (z, fehler) = rufe(&dienst, "sequenzer_lesen", args.clone());
            assert!(fehler, "{args}");
            assert_eq!(status_von(&z), "ungueltig", "{args}: {z}");
        }
    }

    #[test]
    fn mcp_seq_lesen_sagt_wenn_eine_stimme_schritte_aber_keinen_klang_hat() {
        let mut bild = bild_mit(2);
        bild.status["sequenzer"] = sequenzer_leer(6);
        bild.status["sequenzer"]["muster"][4][0] = json!(true);
        bild.status["sequenzer"]["muster"][5][0] = json!(true);
        // Index 5 der Engine (Spur 6 am Pult) trägt einen Clip: Sie klingt auch ohne
        // gebauten Klang.
        bild.status["sequenzer"]["clips"] = json!(1 << 5);
        let (dienst, _) = mit(bild);
        let (z, _) = rufe(&dienst, "sequenzer_lesen", json!({}));
        let satz = z["ohneKlang"].as_str().expect("Hinweis");
        // Index 4 der Engine heisst im Satz wie die Spur am Pult: 5.
        assert!(satz.starts_with("5 hat Schritte"), "{satz}");
        // Kontrolle: Die Kick hat einen Klang - kein Hinweis.
        let mut bild = bild_mit(2);
        bild.status["sequenzer"]["muster"][0][0] = json!(true);
        let (dienst, _) = mit(bild);
        let (z, _) = rufe(&dienst, "sequenzer_lesen", json!({}));
        assert!(z.get("ohneKlang").is_none(), "{z}");
    }

    #[test]
    fn mcp_seq_lesen_geht_mit_lesen_allein_und_ohne_engine_sagt_es_einen_satz() {
        let (dienst, leitung) = mit_rechten(bild_mit(2), Rechte::vorgabe());
        let (z, fehler) = rufe(&dienst, "sequenzer_lesen", json!({}));
        assert!(!fehler, "{z}");
        leitung.trenne(LeitungsFehler::Getrennt(
            "Die Engine unter 127.0.0.1:1 ist nicht erreichbar (abgelehnt).".to_string(),
        ));
        let (dienst_alle, leitung_alle) = mit(bild_mit(2));
        leitung_alle.trenne(LeitungsFehler::Getrennt(
            "Die Engine unter 127.0.0.1:1 ist nicht erreichbar (abgelehnt).".to_string(),
        ));
        for (dienst, name, args) in [
            (&dienst, "sequenzer_lesen", json!({})),
            (
                &dienst_alle,
                "sequenzer_transport",
                json!({ "laeuft": true }),
            ),
        ] {
            let (z, fehler) = rufe(dienst, name, args);
            assert!(fehler, "{name}");
            assert_eq!(status_von(&z), "engine_weg", "{name}: {z}");
        }
        assert!(leitung_alle.gesendet().is_empty());
    }

    // ── sequenzer_transport ───────────────────────────────────────────────

    #[test]
    fn mcp_seq_transport_braucht_spielen_und_sendet_sonst_nichts() {
        let (dienst, leitung) = mit_rechten(bild_mit(2), rechte_ohne(Recht::Spielen));
        let (z, fehler) = rufe(&dienst, "sequenzer_transport", json!({ "laeuft": true }));
        assert!(fehler, "{z}");
        assert_eq!(status_von(&z), "recht_fehlt");
        assert_eq!(z["recht"], "spielen");
        assert!(
            leitung.gesendet().is_empty(),
            "ohne das Recht geht nichts hinaus"
        );
        // Kontrolle: mit dem Recht geht derselbe Ruf durch.
        let (dienst, leitung) = mit(bild_mit(2));
        let (z, fehler) = rufe(&dienst, "sequenzer_transport", json!({ "laeuft": true }));
        assert!(!fehler, "{z}");
        assert_eq!(arten(&leitung), ["seqStart"]);
        assert_eq!(z["sequenzer"]["laeuft"], true);
    }

    #[test]
    fn mcp_seq_transport_das_tempo_hat_fuer_den_agenten_engere_grenzen() {
        let (dienst, leitung) = mit(bild_mit(2));
        // 40 und 220 nähme die Engine; für den Agenten gelten 60 bis 200.
        for bpm in [59.9, 40.0, 0.0, -120.0, 200.1, 220.0, 1000.0] {
            let args = json!({ "bpm": bpm, "laeuft": true });
            let (z, fehler) = rufe(&dienst, "sequenzer_transport", args.clone());
            assert!(fehler, "{bpm}");
            assert_eq!(status_von(&z), "ungueltig", "{bpm}: {z}");
            let text = rufe_text(&dienst, "sequenzer_transport", args);
            assert!(text.contains("Gesendet wurde nichts"), "{text}");
        }
        let (z, fehler) = rufe(&dienst, "sequenzer_transport", json!({ "bpm": "schnell" }));
        assert!(fehler && status_von(&z) == "ungueltig", "{z}");
        assert!(
            leitung.gesendet().is_empty(),
            "auch der Start desselben Rufs ging nicht hinaus"
        );
        // Kontrolle: Genau an den Grenzen geht es durch.
        for bpm in [BPM_MIN, BPM_MAX, 135.0] {
            let (z, fehler) = rufe(&dienst, "sequenzer_transport", json!({ "bpm": bpm }));
            assert!(!fehler, "{bpm}: {z}");
            assert_eq!(z["sequenzer"]["bpm"], bpm);
            assert!(z.get("abweichungen").is_none(), "{z}");
        }
        assert_eq!(
            leitung.gesendet(),
            [
                ("seqBpm".to_string(), json!({ "bpm": 60.0 })),
                ("seqBpm".to_string(), json!({ "bpm": 200.0 })),
                ("seqBpm".to_string(), json!({ "bpm": 135.0 })),
            ]
        );
    }

    #[test]
    fn mcp_seq_transport_sendet_ziel_tempo_start_und_zuletzt_das_angleichen() {
        let mut bild = bild_mit(4);
        lade_deck(&mut bild, 2, "track.wav", true);
        let (dienst, leitung) = mit(bild);
        let (z, fehler) = rufe(
            &dienst,
            "sequenzer_transport",
            json!({ "laeuft": true, "bpm": 135, "ziel": "c" }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(
            leitung.gesendet(),
            [
                ("seqZiel".to_string(), json!({ "deck": "c" })),
                ("seqBpm".to_string(), json!({ "bpm": 135.0 })),
                ("seqStart".to_string(), json!({})),
            ]
        );
        assert_eq!(z["gesendet"], 3);
        assert_eq!(z["sequenzer"]["ziel"], "c");
        assert_eq!(z["sequenzer"]["laeuft"], true);
        let hinweise = z["hinweise"].to_string();
        assert!(hinweise.contains("Deck c hat einen Track"), "{hinweise}");
        assert!(
            hinweise.contains("Platz, der klingt, ist leer"),
            "{hinweise}"
        );

        // Zurück in die Summe: deck null. Stopp.
        let (z, fehler) = rufe(
            &dienst,
            "sequenzer_transport",
            json!({ "ziel": "summe", "laeuft": true, "angleichenAn": "c" }),
        );
        assert!(!fehler, "{z}");
        let gesendet = leitung.gesendet();
        assert_eq!(
            gesendet[3..],
            [
                ("seqZiel".to_string(), json!({ "deck": null })),
                ("seqStart".to_string(), json!({})),
                ("seqAngleichen".to_string(), json!({ "deck": "c" })),
            ]
        );
        assert_eq!(z["sequenzer"]["ziel"], "summe");
        let (z, fehler) = rufe(&dienst, "sequenzer_transport", json!({ "laeuft": false }));
        assert!(!fehler, "{z}");
        assert_eq!(leitung.gesendet()[6], ("seqStop".to_string(), json!({})));
        assert_eq!(z["sequenzer"]["laeuft"], false);
        // Angleichen an einem stehenden Sequenzer: Der Hinweis sagt, was dann fehlt.
        let (z, _) = rufe(
            &dienst,
            "sequenzer_transport",
            json!({ "angleichenAn": "c" }),
        );
        assert!(
            z["hinweise"]
                .to_string()
                .contains("nimmt den Schlag zurück"),
            "{z}"
        );
    }

    /// Deck a geladen, mit einem klingenden Tempo im Bericht.
    fn bild_mit_deck_tempo(tempo: f64) -> Bild {
        let mut bild = bild_mit(2);
        lade_deck(&mut bild, 0, "klick.wav", true);
        bild.status["decks"][0]["effektiveBpm"] = json!(tempo);
        bild
    }

    /// Rot, wenn die Grenze am zweiten Weg zu einem Tempo fällt: `angleichenAn`
    /// übernimmt das Tempo eines Decks, und die Engine klemmt erst bei 40 und 220.
    #[test]
    fn mcp_seq_transport_angleichen_uebernimmt_kein_tempo_ausserhalb_der_grenze() {
        for tempo in [59.9, 40.0, 200.1, 220.0] {
            let (dienst, leitung) = mit(bild_mit_deck_tempo(tempo));
            let args = json!({ "laeuft": true, "angleichenAn": "a" });
            let (z, fehler) = rufe(&dienst, "sequenzer_transport", args.clone());
            assert!(fehler, "{tempo}: {z}");
            assert_eq!(status_von(&z), "ungueltig", "{tempo}: {z}");
            let text = rufe_text(&dienst, "sequenzer_transport", args);
            assert!(
                text.contains(&format!("{tempo} BPM")) && text.contains("60 bis 200"),
                "der Satz nennt das Tempo des Decks und die Grenze: {text}"
            );
            assert!(
                leitung.gesendet().is_empty(),
                "{tempo}: nichts ging hinaus, auch der Start desselben Rufs nicht"
            );
        }
        // Kontrolle: Genau an den Grenzen und mittendrin geht es, und der
        // Sequenzer steht danach auf dem Tempo des Decks.
        for tempo in [60.0, 200.0, 128.0] {
            let (dienst, leitung) = mit(bild_mit_deck_tempo(tempo));
            let (z, fehler) = rufe(
                &dienst,
                "sequenzer_transport",
                json!({ "laeuft": true, "angleichenAn": "a" }),
            );
            assert!(!fehler, "{tempo}: {z}");
            assert_eq!(arten(&leitung), ["seqStart", "seqAngleichen"]);
            assert_eq!(z["sequenzer"]["bpm"], tempo);
            assert!(z.get("abweichungen").is_none(), "{z}");
        }
        let mut bild = bild_mit(2);
        lade_deck(&mut bild, 0, "klick.wav", true);
        let (dienst, leitung) = mit(bild);
        leitung.wirkt(|typ, _, bild| {
            if typ == "seqAngleichen" {
                bild.status["decks"][0]["effektiveBpm"] = json!(210.0);
                bild.status["sequenzer"]["bpm"] = json!(210.0);
            }
        });
        let (z, fehler) = rufe(
            &dienst,
            "sequenzer_transport",
            json!({ "angleichenAn": "a" }),
        );
        assert!(!fehler, "{z}");
        let abweichungen = z["abweichungen"].to_string();
        assert!(
            abweichungen.contains("60 bis 200") && abweichungen.contains("210 BPM"),
            "Soll und Ist: {abweichungen}"
        );
    }

    #[test]
    fn mcp_seq_transport_sagt_angeglichen_nur_wenn_der_bericht_es_zeigt() {
        // Die Engine sagt ok, das Tempo des Sequenzers bleibt aber auf 128 stehen,
        // während das Deck mit 120 klingt.
        let (dienst, leitung) = mit(bild_mit_deck_tempo(120.0));
        leitung.wirkt(|typ, _, bild| {
            if typ == "seqAngleichen" {
                bild.status["sequenzer"]["bpm"] = json!(128.0);
            }
        });
        let (z, fehler) = rufe(
            &dienst,
            "sequenzer_transport",
            json!({ "laeuft": true, "angleichenAn": "a" }),
        );
        assert!(!fehler, "{z}");
        assert!(
            !z["hinweise"].to_string().contains("ist angeglichen"),
            "ohne Beleg kein angeglichen: {z}"
        );
        let abweichungen = z["abweichungen"].to_string();
        assert!(
            abweichungen.contains("NICHT angeglichen")
                && abweichungen.contains("128 BPM")
                && abweichungen.contains("120 BPM"),
            "beide Zahlen: {abweichungen}"
        );
        // Kontrolle: Zeigt der Bericht das Tempo des Decks, sagt es die Antwort -
        // mit beiden Zahlen.
        let (dienst, _) = mit(bild_mit_deck_tempo(120.0));
        let (z, fehler) = rufe(
            &dienst,
            "sequenzer_transport",
            json!({ "laeuft": true, "angleichenAn": "a" }),
        );
        assert!(!fehler, "{z}");
        let hinweise = z["hinweise"].to_string();
        assert!(
            hinweise.contains("Das Tempo ist angeglichen: Sequenzer 120 BPM, Deck a 120 BPM"),
            "{hinweise}"
        );
        assert!(z.get("abweichungen").is_none(), "{z}");
        // Nennt der Bericht für das Deck kein Tempo, behauptet die Antwort nichts.
        let mut bild = bild_mit(2);
        lade_deck(&mut bild, 0, "ton.wav", true);
        let (dienst, _) = mit(bild);
        let (z, fehler) = rufe(
            &dienst,
            "sequenzer_transport",
            json!({ "angleichenAn": "a" }),
        );
        assert!(!fehler, "{z}");
        let hinweise = z["hinweise"].to_string();
        assert!(
            hinweise.contains("Bestätigen lässt es sich hier nicht")
                && !hinweise.contains("ist angeglichen"),
            "{hinweise}"
        );
        assert!(hinweise.contains("nimmt den Schlag zurück"), "{hinweise}");
    }

    #[test]
    fn mcp_seq_transport_lehnt_ungueltiges_ab_bevor_etwas_hinausgeht() {
        let (dienst, leitung) = mit(bild_mit(2));
        for args in [
            json!({}),
            json!({ "tempo": 120 }),
            json!({ "laeuft": "ja" }),
            json!({ "bpm": 120, "angleichenAn": "a" }),
            json!({ "angleichenAn": "q" }),
            json!({ "angleichenAn": 1 }),
            // Zwei Kanäle laufen: c gibt es nicht.
            json!({ "ziel": "c", "laeuft": true }),
            json!({ "angleichenAn": "c" }),
            json!({ "ziel": "master" }),
            json!({ "ziel": 2 }),
        ] {
            let (z, fehler) = rufe(&dienst, "sequenzer_transport", args.clone());
            assert!(fehler, "{args}");
            assert_eq!(status_von(&z), "ungueltig", "{args}: {z}");
        }
        assert!(leitung.gesendet().is_empty());
    }

    #[test]
    fn mcp_seq_transport_reicht_die_absage_der_engine_durch_und_sagt_was_schon_gilt() {
        let absage = json!({
            "type": "error", "id": 1, "code": "badRequest",
            "message": "Deck A hat kein erkanntes Beatgrid — ohne das gibt es kein Tempo"
        });
        // Schon der erste Befehl scheitert: abgelehnt, nichts gilt.
        let (dienst, leitung) = mit(bild_mit(2));
        leitung.antwortet("seqAngleichen", absage.clone());
        let args = json!({ "angleichenAn": "a" });
        let (z, fehler) = rufe(&dienst, "sequenzer_transport", args.clone());
        assert!(fehler, "{z}");
        assert_eq!(status_von(&z), "abgelehnt");
        let text = rufe_text(&dienst, "sequenzer_transport", args);
        assert!(text.contains("kein erkanntes Beatgrid"), "{text}");
        let (dienst, leitung) = mit(bild_mit(2));
        leitung.antwortet("seqAngleichen", absage);
        let args = json!({ "laeuft": true, "angleichenAn": "a" });
        let (z, fehler) = rufe(&dienst, "sequenzer_transport", args);
        assert!(fehler, "{z}");
        assert_eq!(status_von(&z), "teilweise", "{z}");
        assert_eq!(arten(&leitung), ["seqStart", "seqAngleichen"]);
    }

    #[test]
    fn mcp_seq_transport_nennt_abweichungen_wenn_der_bericht_anderes_zeigt() {
        let (dienst, leitung) = mit(bild_mit(2));
        // Die Engine nimmt an, der Bericht bleibt beim alten Tempo und steht.
        leitung.wirkt(|typ, _, bild| {
            if typ.starts_with("seq") {
                bild.status["sequenzer"]["bpm"] = json!(128.0);
                bild.status["sequenzer"]["laeuft"] = json!(false);
            }
        });
        let (z, fehler) = rufe(
            &dienst,
            "sequenzer_transport",
            json!({ "bpm": 140, "laeuft": true }),
        );
        assert!(!fehler, "{z}");
        let abweichungen = z["abweichungen"].as_array().expect("Abweichungen");
        assert_eq!(abweichungen.len(), 2, "{z}");
        assert!(abweichungen[0].as_str().unwrap().starts_with("laeuft"));
        assert!(abweichungen[1].as_str().unwrap().starts_with("bpm"));
    }

    #[test]
    fn mcp_seq_eine_folge_endet_nach_ihrer_frist_und_sagt_wie_weit_sie_kam() {
        let (dienst, leitung) = mit(bild_mit(2));
        let befehle = vec![
            Setzung {
                typ: "seqStart",
                felder: json!({}),
            };
            3
        ];
        let fehler = dienst
            .sende_folge_in(&befehle, 0, 3, Duration::ZERO)
            .expect_err("die Frist ist abgelaufen");
        assert_eq!(
            fehler["structuredContent"]["status"], "teilweise",
            "{fehler}"
        );
        assert_eq!(leitung.gesendet().len(), 1);
        // Kontrolle: Mit der gewöhnlichen Frist gehen alle drei.
        let (dienst, leitung) = mit(bild_mit(2));
        assert_eq!(dienst.sende_folge(&befehle, 0, 3).ok(), Some(3));
        assert_eq!(leitung.gesendet().len(), 3);
    }
}
