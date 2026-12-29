//! `effekt_setzen`: Echo und Hall am Master und je Kanal.
//!
//! Die Befehle des Protokolls v5:
//!
//! - `setEffekt` — der eine Slot am Master: `typ`, `send`, `beats`, `bpm`,
//!   `laenge`, `daempfung`. Der Send ist zugleich der Schalter: Auf 0 gezogen
//!   klingt die Fahne aus, statt abzureissen.
//! - `setDeckSend` — wer diesen Slot speist: je Kanal 0 bis 1, Vorgabe 1.

use serde_json::{Map, Value, json};

use crate::Dienst;
use crate::live::{
    Antwort, DECKS, Setzung, WIRKUNG_FRIST, agent_grenze, bool_arg, deck_arg, im_bereich,
    kanal_aktiv, zahl_arg,
};
use crate::ws::{Bild, MAX_KANAELE, deck_index};
use crate::zustand::{aktive_kanaele, kuerzel, runde, spiegel_zahl};

/// Die Grenzen, die für den Agenten gelten.
pub const MISCHUNG_MAX: f64 = 0.5;
pub const RUECKKOPPLUNG_MAX: f64 = 0.5;
pub const RAUM_MAX: f64 = 0.5;

/// Womit ein Effekt beginnt, wenn der Aufruf nichts nennt und der Slot nichts
/// Brauchbares führt.
const MISCHUNG_VORGABE: f64 = 0.3;
const RAUM_VORGABE: f64 = 0.4;
/// Die Nachhallzeit, mit der beide Slots der Engine starten (`EffektBericht::default`).
const NACHHALL_VORGABE_S: f64 = 2.0;
const BEATS_VORGABE: f64 = 0.5;

/// Der kleinste Notenwert in Beats (ein Vierundsechzigstel) und der grösste, den
/// die Engine nimmt (`beats.clamp(0.0, 8.0)` in `server/ws.rs`).
const BEATS_MIN: f64 = 0.0625;
const BEATS_MAX: f64 = 8.0;
/// So lang ist der Ring des Echos (`MAX_SEKUNDEN` in `audio/dsp/echo.rs`). Eine
/// längere Zeit klemmt die Engine still — das Echo fiele aus dem Raster.
pub const ECHO_MAX_S: f64 = 2.0;
/// Die Klemme der Engine für `laenge` beim Echo (`laenge.clamp(0.0, 20.0)`).
const NACHHALL_MAX_S: f64 = 20.0;
/// Das Tempo, das der Agent am Master nennen darf — dieselbe Spanne wie beim
/// Gesamttempo und beim Sequenzer.
const BPM_MIN: f64 = 60.0;
const BPM_MAX: f64 = 200.0;
/// Die Klemme der Engine für `bpm` (`bpm.clamp(20.0, 300.0)`).
const ENGINE_BPM_MIN: f64 = 20.0;
const ENGINE_BPM_MAX: f64 = 300.0;

const ARTEN: [&str; 2] = ["echo", "hall"];
const FELDER: [&str; 11] = [
    "ort",
    "art",
    "an",
    "mischung",
    "beats",
    "bpm",
    "taktDeck",
    "nachhallS",
    "raum",
    "daempfung",
    "decks",
];
/// Die Felder, die den Slot selbst anfassen (alles ausser `ort` und `decks`).
const SLOT_FELDER: [&str; 9] = [
    "art",
    "an",
    "mischung",
    "beats",
    "bpm",
    "taktDeck",
    "nachhallS",
    "raum",
    "daempfung",
];

pub fn schema_effekt() -> Value {
    let mut orte = vec!["master"];
    orte.extend(DECKS);
    let mut speiser = vec!["alle"];
    speiser.extend(DECKS);
    let mut schema = json!({
        "type": "object",
        "properties": {
            "ort": {
                "type": "string",
                "enum": orte,
                "description": "master: der eine Effekt-Slot der Summe. Ein Deck (a bis p): der \
                                Insert in dessen Kanalzug."
            },
            "art": {
                "type": "string",
                "enum": ARTEN,
                "description": "echo oder hall. Ohne Angabe bleibt, was der Slot führt."
            },
            "an": {
                "type": "boolean",
                "description": "Vorgabe wahr. falsch nimmt den Effekt heraus: Am Master geht \
                                der Send auf 0 und die Fahne klingt aus, der Insert wird umgangen."
            },
            "mischung": {
                "type": "number",
                "description": "Wie viel Effekt dazukommt, 0 bis 0,5 (für dich die Grenze; \
                                Vorgabe 0,3)."
            },
            "beats": {
                "type": "number",
                "description": "Echo: die Verzögerung als Notenwert in Beats - 0,25 Sechzehntel, \
                                0,5 Achtel, 0,75 punktierte Achtel, 1 Viertel. 0,0625 bis 8, die \
                                Zeit höchstens 2 s."
            },
            "bpm": {
                "type": "number",
                "description": "Echo am master: das Tempo, auf das beats zählt, 60 bis 200. Der \
                                Insert nimmt das klingende Tempo seines Decks von selbst."
            },
            "taktDeck": {
                "type": "string",
                "enum": DECKS,
                "description": "Echo am master, statt bpm: das klingende Tempo dieses Decks."
            },
            "nachhallS": {
                "type": "number",
                "description": "Echo: nach wie vielen Sekunden die Wiederholungen 60 dB leiser \
                                sind. Für dich so begrenzt, dass jede Wiederholung mindestens 6 \
                                dB leiser ist als die vorige (rund das Zehnfache der Echozeit); \
                                die Absage nennt den höchsten Wert."
            },
            "raum": {
                "type": "number",
                "description": "Hall: die Raumgrösse, 0 bis 0,5 (für dich die Grenze)."
            },
            "daempfung": {
                "type": "number",
                "description": "Wie stark die Höhen im Effekt verschwinden, 0 bis 1."
            },
            "decks": {
                "type": "array",
                "items": { "type": "string", "enum": speiser },
                "description": "Nur am master: welche Decks den Effekt speisen. [\"a\"] heisst: \
                                nur Deck a (sein Send auf 1, alle anderen auf 0); [\"alle\"] \
                                stellt jeden Send zurück auf 1."
            }
        },
        "required": ["ort"]
    });
    schema["properties"]["folge"] = crate::effektfolge::schema();
    schema["required"] = json!([]);
    schema["oneOf"] = json!([{"required":["ort"]},{"required":["folge"]}]);
    schema
}

// ── Reine Rechnung ────────────────────────────────────────────────────────

/// Die Verzögerung in Sekunden aus Tempo und Beats — dieselbe Rechnung wie
/// `sekunden_aus_beats` in `audio/dsp/echo.rs`.
pub fn echo_zeit_s(bpm: f64, beats: f64) -> f64 {
    if bpm <= 0.0 || beats <= 0.0 {
        return 0.0;
    }
    (60.0 / bpm) * beats
}

/// Die Rückkopplung, die die Engine aus Echozeit und Nachhallzeit rechnet —
/// dieselbe Formel und dieselbe Klemme wie `rueckkopplung_aus_nachhall` in
/// `audio/dsp/echo.rs`: `g = 10^(−3·t/T60)`, höchstens 0,99.
pub fn rueckkopplung(zeit_s: f64, nachhall_s: f64) -> f64 {
    if nachhall_s <= 0.0 || zeit_s <= 0.0 {
        return 0.0;
    }
    10f64.powf(-3.0 * zeit_s / nachhall_s).clamp(0.0, 0.99)
}

/// Die längste Nachhallzeit, bei der die Rückkopplung noch in der Grenze des
/// Agenten liegt: `T60 = 3·t / log10(1/g_max)`. Auf die Millisekunde
/// abgerundet, damit die Rundung der Engine (`f32`) nie darüber hebt.
pub fn nachhall_hoechstens(zeit_s: f64) -> f64 {
    let genau = 3.0 * zeit_s / (1.0 / RUECKKOPPLUNG_MAX).log10();
    ((genau * 1000.0).floor() / 1000.0).min(NACHHALL_MAX_S)
}

/// Welcher Baustein im Slot steckt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Art {
    Echo,
    Hall,
}

impl Art {
    pub fn wort(self) -> &'static str {
        match self {
            Art::Echo => "echo",
            Art::Hall => "hall",
        }
    }

    fn aus_wort(wort: &str) -> Option<Self> {
        match wort {
            "echo" => Some(Art::Echo),
            "hall" => Some(Art::Hall),
            _ => None,
        }
    }
}

/// Ein Slot, wie der Statusbericht ihn führt — für den Master (`status.effekt`)
/// und den Insert (`decks[].kanalEffekt`) dieselbe Gestalt.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Slot {
    pub art: Art,
    /// Am Master: Der Send ist über null. Am Insert: Der Slot ist nicht umgangen.
    pub an: bool,
    /// Am Master der `send`, am Insert der `anteil`.
    pub mischung: f64,
    pub beats: f64,
    pub bpm: f64,
    /// Echo: Nachhallzeit in Sekunden. Hall: Raumgrösse 0 bis 1.
    pub laenge: f64,
    pub daempfung: f64,
}

impl Slot {
    /// Womit beide Slots der Engine starten (`EffektBericht::default`,
    /// `KanalEffektBericht::default`): ein Echo, das nichts tut.
    pub const VORGABE: Slot = Slot {
        art: Art::Echo,
        an: false,
        mischung: 0.0,
        beats: BEATS_VORGABE,
        bpm: 128.0,
        laenge: NACHHALL_VORGABE_S,
        daempfung: 0.5,
    };

    pub fn zeit_s(&self) -> f64 {
        echo_zeit_s(self.bpm, self.beats)
    }

    /// Die Rückkopplung, die die Engine für diesen Slot rechnet (nur beim Echo).
    pub fn rueckkopplung(&self) -> f64 {
        rueckkopplung(self.zeit_s(), self.laenge)
    }
}

/// Liest einen Slot aus dem Bericht. `None`, wenn das Feld fehlt oder Unsinn trägt.
fn slot_aus(wert: &Value, master: bool) -> Option<Slot> {
    let zahl = |feld: &str| wert.get(feld).and_then(Value::as_f64);
    let art = wert
        .get("typ")
        .and_then(Value::as_str)
        .and_then(Art::aus_wort)?;
    let mischung = zahl(if master { "send" } else { "anteil" })?;
    let an = if master {
        mischung > 0.0005
    } else {
        // Fehlt das Feld, gilt die Vorgabe der Engine: umgangen.
        !wert
            .get("umgangen")
            .and_then(Value::as_bool)
            .unwrap_or(true)
    };
    Some(Slot {
        art,
        an,
        mischung,
        beats: zahl("beats")?,
        bpm: zahl("bpm")?,
        laenge: zahl("laenge")?,
        daempfung: zahl("daempfung")?,
    })
}

/// Der Effekt-Slot am Master, wie der Bericht ihn führt.
pub fn master_slot(bild: &Bild) -> Option<Slot> {
    slot_aus(bild.status.get("effekt")?, true)
}

/// Der Insert-Slot eines Kanals, wie der Bericht ihn führt.
pub fn insert_slot(bild: &Bild, index: usize) -> Option<Slot> {
    slot_aus(bild.status["decks"].get(index)?.get("kanalEffekt")?, false)
}

/// Ein Slot als Bild für das Modell. Knapp: Art und Mischung. Im Detail beim
/// Echo dazu Notenwert, Tempo, Zeit, Nachhallzeit und die Rückkopplung, die die
/// Engine daraus rechnet; beim Hall der Raum.
pub fn slot_bild(slot: &Slot, detail: bool) -> Value {
    let mut e = Map::new();
    e.insert("art".into(), json!(slot.art.wort()));
    e.insert("mischung".into(), json!(runde(slot.mischung, 2)));
    if detail {
        match slot.art {
            Art::Echo => {
                e.insert("beats".into(), json!(runde(slot.beats, 4)));
                e.insert("bpm".into(), json!(runde(slot.bpm, 1)));
                e.insert("zeitMs".into(), json!(runde(slot.zeit_s() * 1000.0, 0)));
                e.insert("nachhallS".into(), json!(runde(slot.laenge, 2)));
                e.insert(
                    "rueckkopplung".into(),
                    json!(runde(slot.rueckkopplung(), 2)),
                );
            }
            Art::Hall => {
                e.insert("raum".into(), json!(runde(slot.laenge, 2)));
            }
        }
        e.insert("daempfung".into(), json!(runde(slot.daempfung, 2)));
    }
    Value::Object(e)
}

/// Wo der Effekt sitzt.
#[derive(Debug, Clone, PartialEq)]
pub enum Ort {
    Master,
    Kanal { deck: String, index: usize },
}

impl Ort {
    fn wort(&self) -> &str {
        match self {
            Ort::Master => "master",
            Ort::Kanal { deck, .. } => deck,
        }
    }

    fn slot(&self, bild: &Bild) -> Option<Slot> {
        match self {
            Ort::Master => master_slot(bild),
            Ort::Kanal { index, .. } => insert_slot(bild, *index),
        }
    }
}

/// Der geprüfte Aufruf.
#[derive(Debug, Clone, PartialEq)]
pub struct Plan {
    pub ort: Ort,
    /// Der Befehl für den Slot und der Stand, den der Bericht danach zeigen soll.
    /// `None`, wenn der Aufruf nur die Sends je Kanal stellt.
    pub slot: Option<(Setzung, Slot)>,
    /// Die Sends je Kanal, die sich ändern (`setDeckSend`).
    pub send_befehle: Vec<Setzung>,
    /// Je laufendem Kanal der Send, der danach gilt.
    pub sends_soll: Option<Vec<f64>>,
    pub begrenzt: Vec<String>,
}

/// `decks`: welche Kanäle den Effekt am Master speisen. Gibt je laufendem Kanal
/// den Send zurück, der gelten soll.
fn plane_sends(wert: &Value, bild: &Bild) -> Result<Vec<f64>, String> {
    let Some(liste) = wert.as_array() else {
        return Err(
            "decks ist eine Liste: die Decks, die den Effekt am Master speisen ([\"a\"]), oder \
             [\"alle\"]."
                .into(),
        );
    };
    if liste.is_empty() {
        return Err(
            "decks ist leer: Nenne die Decks, die den Effekt speisen sollen, oder [\"alle\"]. \
             Den Effekt ganz heraus nimmt an: false."
                .into(),
        );
    }
    let aktive = aktive_kanaele(bild).min(MAX_KANAELE);
    let alle = liste.len() == 1 && liste[0] == "alle";
    let mut soll = vec![if alle { 1.0 } else { 0.0 }; aktive];
    if !alle {
        for eintrag in liste {
            let Some(text) = eintrag.as_str() else {
                return Err("decks: Jeder Eintrag ist ein Deck als Buchstabe a bis p.".into());
            };
            if text == "alle" {
                return Err("decks: \"alle\" steht allein, nicht neben einzelnen Decks.".into());
            }
            let Some(index) = deck_index(text) else {
                return Err(format!(
                    "decks: {text:?} ist kein Deck (a bis p oder \"alle\")."
                ));
            };
            kanal_aktiv(bild, text, index)?;
            soll[index] = 1.0;
        }
    }
    Ok(soll)
}

/// Zerlegt einen Aufruf von `effekt_setzen` — und prüft dabei alles, bevor
/// etwas gesendet wird.
pub fn plane(args: &Value, bild: &Bild) -> Result<Plan, String> {
    let Some(objekt) = args.as_object() else {
        return Err("effekt_setzen erwartet ein Objekt mit ort (master oder ein Deck).".into());
    };
    if let Some(fremd) = objekt.keys().find(|k| !FELDER.contains(&k.as_str())) {
        return Err(format!(
            "effekt_setzen kennt {fremd:?} nicht. Erlaubt sind {}.",
            FELDER.join(", ")
        ));
    }
    let genannt = |feld: &str| objekt.get(feld).is_some_and(|w| !w.is_null());
    let ort = match objekt.get("ort").and_then(Value::as_str) {
        Some("master") => Ort::Master,
        Some(text) => match deck_index(text) {
            Some(index) => {
                kanal_aktiv(bild, text, index)?;
                Ort::Kanal {
                    deck: text.to_string(),
                    index,
                }
            }
            None => {
                return Err(format!(
                    "ort: {text:?} gibt es nicht. master ist der Slot der Summe, ein Buchstabe a \
                     bis p der Insert dieses Decks."
                ));
            }
        },
        None => {
            return Err(
                "effekt_setzen braucht ort: master (der Slot der Summe) oder ein Deck a bis p \
                 (sein Insert)."
                    .into(),
            );
        }
    };
    let master = ort == Ort::Master;
    if !master {
        for (feld, warum) in [
            (
                "bpm",
                "Der Insert nimmt das klingende Tempo seines Decks von selbst",
            ),
            (
                "taktDeck",
                "Der Insert nimmt das klingende Tempo seines Decks von selbst",
            ),
            ("decks", "Die Sends je Kanal speisen nur den Slot am master"),
        ] {
            if genannt(feld) {
                return Err(format!("{feld} gibt es nur mit ort master. {warum}."));
            }
        }
    }

    // Die Sends je Kanal: Was sich gegen den Spiegel ändert, wird gesendet.
    let sends_soll = match objekt.get("decks").filter(|w| !w.is_null()) {
        Some(wert) => Some(plane_sends(wert, bild)?),
        None => None,
    };
    let send_befehle: Vec<Setzung> = sends_soll
        .iter()
        .flatten()
        .enumerate()
        .filter(|(index, soll)| {
            spiegel_zahl(bild, "deckSend", *index).is_none_or(|ist| (ist - **soll).abs() > 0.005)
        })
        .map(|(index, soll)| Setzung {
            typ: "setDeckSend",
            felder: json!({ "deck": kuerzel(index), "wert": soll }),
        })
        .collect();

    if !SLOT_FELDER.iter().any(|feld| genannt(feld)) {
        if sends_soll.is_none() {
            return Err(
                "effekt_setzen hat nichts zu setzen: Nenne art, an, mischung, beats, nachhallS, \
                 raum, daempfung oder (am master) decks."
                    .into(),
            );
        }
        return Ok(Plan {
            ort,
            slot: None,
            send_befehle,
            sends_soll,
            begrenzt: Vec::new(),
        });
    }

    let stand = ort.slot(bild).unwrap_or(Slot::VORGABE);
    let an = bool_arg(args, "an")?.unwrap_or(true);
    let art = match objekt.get("art").filter(|w| !w.is_null()) {
        None => stand.art,
        Some(wert) => wert.as_str().and_then(Art::aus_wort).ok_or_else(|| {
            format!(
                "art: {wert} gibt es nicht. Erlaubt sind {}.",
                ARTEN.join(" und ")
            )
        })?,
    };
    // Felder, die zur Art nicht passen, sind ein Irrtum - kein stilles Übergehen.
    let (fremde, satz): (&[&str], &str) = match art {
        Art::Echo => (
            &["raum"],
            "gibt es nur beim Hall; beim Echo stellt nachhallS, wie lange es nachklingt",
        ),
        Art::Hall => (
            &["beats", "bpm", "taktDeck", "nachhallS"],
            "gibt es nur beim Echo; beim Hall stellt raum, wie lange er nachklingt",
        ),
    };
    if let Some(feld) = fremde.iter().find(|feld| genannt(feld)) {
        return Err(format!("{feld} {satz}."));
    }

    let mut begrenzt = Vec::new();
    // Eine genannte Mischung wird geprüft.
    let mischung = match zahl_arg(args, "mischung")? {
        Some(m) => {
            let m = agent_grenze("mischung", m, MISCHUNG_MAX, "")?;
            im_bereich("mischung", m, 0.0, MISCHUNG_MAX, "")?
        }
        None if !an => stand.mischung.clamp(0.0, 1.0),
        None if stand.mischung > MISCHUNG_MAX => {
            begrenzt.push(format!(
                "mischung: stand auf {}, gesendet {MISCHUNG_MAX} (deine Grenze)",
                runde(stand.mischung, 2)
            ));
            MISCHUNG_MAX
        }
        None if stand.mischung > 0.0005 => stand.mischung,
        None => MISCHUNG_VORGABE,
    };
    let daempfung = match zahl_arg(args, "daempfung")? {
        Some(d) => im_bereich("daempfung", d, 0.0, 1.0, "")?,
        None => stand.daempfung.clamp(0.0, 1.0),
    };

    let (beats, bpm, laenge) = match art {
        Art::Echo => {
            let beats = match zahl_arg(args, "beats")? {
                Some(b) => im_bereich("beats", b, BEATS_MIN, BEATS_MAX, "")?,
                None if (BEATS_MIN..=BEATS_MAX).contains(&stand.beats) => stand.beats,
                None => BEATS_VORGABE,
            };
            let bpm = match (zahl_arg(args, "bpm")?, genannt("taktDeck")) {
                (Some(_), true) => {
                    return Err("Nenne bpm oder taktDeck, nicht beides.".into());
                }
                (Some(b), false) => im_bereich("bpm", b, BPM_MIN, BPM_MAX, "")?,
                (None, true) => {
                    let (deck, index) = deck_arg(args, "taktDeck")?;
                    kanal_aktiv(bild, &deck, index)?;
                    bild.status["decks"]
                        .get(index)
                        .and_then(|d| d.get("effektiveBpm"))
                        .and_then(Value::as_f64)
                        .filter(|b| (ENGINE_BPM_MIN..=ENGINE_BPM_MAX).contains(b))
                        .ok_or_else(|| {
                            format!(
                                "taktDeck: Deck {deck} hat kein erkanntes Tempo. Nenne bpm als \
                                 Zahl ({BPM_MIN} bis {BPM_MAX})."
                            )
                        })?
                }
                // Am Insert setzt die Engine das Tempo; der Bericht nennt, womit sie rechnet. Am
                // Master bleibt, was der Slot führt.
                (None, false) => stand.bpm.clamp(ENGINE_BPM_MIN, ENGINE_BPM_MAX),
            };
            let zeit = echo_zeit_s(bpm, beats);
            if zeit > ECHO_MAX_S + 1e-9 {
                return Err(format!(
                    "Die Echozeit wären {} s ({beats} Beats bei {} BPM); das Echo der Engine \
                     reicht bis {ECHO_MAX_S} s. Nimm weniger Beats. Gesendet wurde nichts.",
                    runde(zeit, 2),
                    runde(bpm, 1)
                ));
            }
            let hoechstens = nachhall_hoechstens(zeit);
            let laenge = match zahl_arg(args, "nachhallS")? {
                Some(n) => {
                    let n = im_bereich("nachhallS", n, 0.0, NACHHALL_MAX_S, " s")?;
                    let g = rueckkopplung(zeit, n);
                    if g > RUECKKOPPLUNG_MAX + 1e-9 {
                        return Err(format!(
                            "nachhallS: {n} s ergäbe bei {} ms Echozeit eine Rückkopplung von \
                             {}. Für dich gilt höchstens {RUECKKOPPLUNG_MAX} - jede Wiederholung \
                             mindestens 6 dB leiser als die vorige; das sind hier höchstens {} \
                             s. Gesendet wurde nichts.",
                            runde(zeit * 1000.0, 0),
                            // Drei Stellen: Knapp über der Grenze (0,501) darf der Satz
                            // nicht „0.5 … höchstens 0.5“ sagen.
                            runde(g, 3),
                            // Abgerundet: Der genannte Wert muss selbst durchgehen.
                            (hoechstens * 100.0).floor() / 100.0
                        ));
                    }
                    n
                }
                None => {
                    let basis = if stand.art == Art::Echo {
                        stand.laenge.clamp(0.0, NACHHALL_MAX_S)
                    } else {
                        NACHHALL_VORGABE_S
                    };
                    if an && basis > hoechstens {
                        begrenzt.push(format!(
                            "nachhallS: stand auf {} s, gesendet {} s (Rückkopplung höchstens \
                             {RUECKKOPPLUNG_MAX} bei {} ms Echozeit)",
                            runde(basis, 2),
                            runde(hoechstens, 3),
                            runde(zeit * 1000.0, 0)
                        ));
                        hoechstens
                    } else {
                        basis
                    }
                }
            };
            (beats, bpm, laenge)
        }
        Art::Hall => {
            let raum = match zahl_arg(args, "raum")? {
                Some(r) => {
                    let r = agent_grenze("raum", r, RAUM_MAX, "")?;
                    im_bereich("raum", r, 0.0, RAUM_MAX, "")?
                }
                None => {
                    let basis = if stand.art == Art::Hall {
                        stand.laenge.clamp(0.0, 1.0)
                    } else {
                        RAUM_VORGABE
                    };
                    if an && basis > RAUM_MAX {
                        begrenzt.push(format!(
                            "raum: stand auf {}, gesendet {RAUM_MAX} (deine Grenze)",
                            runde(basis, 2)
                        ));
                        RAUM_MAX
                    } else {
                        basis
                    }
                }
            };
            // Beim Hall unbenutzt; es bleibt, was der Slot führt.
            (
                stand.beats.clamp(0.0, BEATS_MAX),
                stand.bpm.clamp(ENGINE_BPM_MIN, ENGINE_BPM_MAX),
                raum,
            )
        }
    };

    let (setzung, soll) = match &ort {
        Ort::Master => {
            // Der Send ist der Schalter: aus heisst 0.
            let send = if an { mischung } else { 0.0 };
            (
                Setzung {
                    typ: "setEffekt",
                    felder: json!({
                        "typ": art.wort(), "send": send, "beats": beats, "bpm": bpm,
                        "laenge": laenge, "daempfung": daempfung,
                    }),
                },
                Slot {
                    art,
                    an: send > 0.0005,
                    mischung: send,
                    beats,
                    bpm,
                    laenge,
                    daempfung,
                },
            )
        }
        Ort::Kanal { deck, .. } => (
            Setzung {
                typ: "setKanalEffekt",
                felder: json!({
                    "deck": deck, "typ": art.wort(), "umgangen": !an, "anteil": mischung,
                    "beats": beats, "laenge": laenge, "daempfung": daempfung,
                }),
            },
            Slot {
                art,
                an,
                mischung,
                beats,
                bpm,
                laenge,
                daempfung,
            },
        ),
    };
    Ok(Plan {
        ort,
        slot: Some((setzung, soll)),
        send_befehle,
        sends_soll,
        begrenzt,
    })
}

fn slot_passt(ist: Option<Slot>, soll: &Slot, master: bool) -> bool {
    let nah = |a: f64, b: f64, grenze: f64| (a - b).abs() <= grenze;
    ist.is_some_and(|ist| {
        ist.art == soll.art
            && ist.an == soll.an
            && nah(ist.mischung, soll.mischung, 0.006)
            && nah(ist.laenge, soll.laenge, 0.006)
            && nah(ist.daempfung, soll.daempfung, 0.006)
            && (soll.art == Art::Hall
                || (nah(ist.beats, soll.beats, 0.0006)
                    && (!master || nah(ist.bpm, soll.bpm, 0.06))))
    })
}

fn sends_passen(bild: &Bild, soll: &[f64]) -> bool {
    soll.iter().enumerate().all(|(index, soll)| {
        spiegel_zahl(bild, "deckSend", index).is_some_and(|ist| (ist - soll).abs() <= 0.006)
    })
}

impl Dienst {
    pub(crate) fn effekt_setzen(&self, args: &Value) -> Value {
        if let Some(folge) = args.get("folge") {
            if args.as_object().is_none_or(|a| a.len() != 1) {
                return self.live_fehler(
                    "Eine Effektfolge wird ohne alte Slotfelder adressiert.",
                    "ungueltig",
                );
            }
            return self.kanal_effektfolge(folge, false);
        }
        let bild = match self.leitung_bild() {
            Ok(bild) => bild,
            Err(fehler) => return fehler,
        };
        // Alles prüfen, bevor etwas hinausgeht.
        let plan = match plane(args, &bild) {
            Ok(plan) => plan,
            Err(satz) => return self.live_fehler(&satz, "ungueltig"),
        };
        // Erst die Sends, dann der Slot.
        let befehle: Vec<&Setzung> = plan
            .send_befehle
            .iter()
            .chain(plan.slot.as_ref().map(|(setzung, _)| setzung))
            .collect();
        let mut gesendet = 0usize;
        for setzung in &befehle {
            match self.sende(setzung) {
                Ok(Antwort::Ok(_)) => gesendet += 1,
                Ok(Antwort::Absage { satz, .. }) => {
                    return self.live_fehler(
                        &format!(
                            "{satz} Davor wurden {gesendet} von {} Befehlen angenommen; zustand \
                             zeigt, was gilt.",
                            befehle.len()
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
                            befehle.len()
                        ),
                        fehler.status(),
                    );
                }
            }
        }
        let master = plan.ort == Ort::Master;
        let angekommen = |b: &Bild| {
            plan.slot
                .as_ref()
                .is_none_or(|(_, soll)| slot_passt(plan.ort.slot(b), soll, master))
                && plan
                    .sends_soll
                    .as_ref()
                    .is_none_or(|soll| sends_passen(b, soll))
        };
        let danach = self
            .leitung
            .warte(&angekommen, WIRKUNG_FRIST)
            .ok()
            .or_else(|| self.leitung.bild().ok())
            .unwrap_or_else(|| bild.clone());

        let mut mehr = Map::new();
        mehr.insert("ort".into(), json!(plan.ort.wort()));
        mehr.insert("gesendet".into(), json!(gesendet));
        let ist = plan.ort.slot(&danach);
        let mut abweichungen = Vec::new();
        // Das Bild danach, aus dem Bericht: an oder aus, und was dann läuft.
        let effekt = match ist {
            Some(slot) if slot.an => {
                let mut e = slot_bild(&slot, true);
                e["an"] = json!(true);
                e
            }
            Some(slot) => json!({ "an": false, "art": slot.art.wort() }),
            None => json!("unbekannt"),
        };
        mehr.insert("effekt".into(), effekt);
        if let Some((_, soll)) = &plan.slot {
            if !slot_passt(ist, soll, master) {
                abweichungen.push(format!(
                    "Der Statusbericht zeigt den Effekt ({}) nicht so, wie er gesetzt wurde; \
                     zustand (bereich mixer) zeigt, was gilt.",
                    plan.ort.wort()
                ));
            }
            // Am Insert rechnet die Engine mit dem Tempo des Decks; ist es ein anderes
            // als im Bericht davor, kann die Rückkopplung über der Grenze liegen.
            if let Some(slot) = ist.filter(|s| s.an && s.art == Art::Echo)
                && slot.rueckkopplung() > RUECKKOPPLUNG_MAX + 0.005
            {
                abweichungen.push(format!(
                    "Die Rückkopplung liegt mit dem Tempo, das die Engine führt ({} BPM), bei {} \
                     - über deiner Grenze von {RUECKKOPPLUNG_MAX}. Setz nachhallS neu \
                     (höchstens {} s).",
                    runde(slot.bpm, 1),
                    runde(slot.rueckkopplung(), 2),
                    (nachhall_hoechstens(slot.zeit_s()) * 100.0).floor() / 100.0
                ));
            }
        }
        if let Some(soll) = &plan.sends_soll {
            let sends: Map<String, Value> = (0..soll.len())
                .map(|index| {
                    (
                        kuerzel(index),
                        spiegel_zahl(&danach, "deckSend", index)
                            .map_or(Value::Null, |x| json!(runde(x, 2))),
                    )
                })
                .collect();
            mehr.insert("decks".into(), Value::Object(sends));
            if !sends_passen(&danach, soll) {
                abweichungen.push(
                    "Die Sends je Kanal stehen im Spiegel nicht so, wie sie gesetzt wurden."
                        .to_string(),
                );
            }
        }
        if !plan.begrenzt.is_empty() {
            mehr.insert("begrenzt".into(), json!(plan.begrenzt));
        }
        if !abweichungen.is_empty() {
            mehr.insert("abweichungen".into(), json!(abweichungen));
        }
        self.werkzeug_ok("", None, "ok", Value::Object(mehr))
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testhilfe::{
        Puppenleitung, alle_rechte, bild_mit, dienst_mit_leitung, lade_deck, rechte_ohne, rufe,
        rufe_text,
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

    /// Die Schlüssel eines gesendeten Befehls, sortiert.
    fn schluessel(felder: &Value) -> Vec<String> {
        let mut aus: Vec<String> = felder
            .as_object()
            .expect("Objekt")
            .keys()
            .cloned()
            .collect();
        aus.sort();
        aus
    }

    /// Die Rückkopplung, die die Engine aus einem gesendeten Echo-Befehl rechnet.
    /// `bpm` kommt beim Insert nicht mit: Dann gilt das Tempo des Berichts.
    fn g_von(felder: &Value, bpm_des_berichts: f64) -> f64 {
        let bpm = felder["bpm"].as_f64().unwrap_or(bpm_des_berichts);
        rueckkopplung(
            echo_zeit_s(bpm, felder["beats"].as_f64().expect("beats")),
            felder["laenge"].as_f64().expect("laenge"),
        )
    }

    // ── Die Rechnung ──────────────────────────────────────────────────────

    #[test]
    fn mcp_effekt_die_rueckkopplung_rechnet_wie_die_engine() {
        // Dieselben Stützstellen wie die Tests in audio/dsp/echo.rs.
        assert!((echo_zeit_s(120.0, 1.0) - 0.5).abs() < 1e-12);
        assert!((rueckkopplung(0.5, 2.0) - 0.177_827_94).abs() < 1e-6);
        // Eine Achtel bei 128 BPM ist 0,234375 s.
        assert!((echo_zeit_s(128.0, 0.5) - 0.234_375).abs() < 1e-12);
        // Ohne Nachhallzeit genau eine Wiederholung; die Klemme der Engine ist 0,99.
        assert_eq!(rueckkopplung(0.5, 0.0), 0.0);
        assert_eq!(rueckkopplung(0.0, 2.0), 0.0);
        assert_eq!(rueckkopplung(0.001, 20.0), 0.99);
        // Die längste Nachhallzeit liegt an der Grenze und nie darüber.
        for zeit in [0.0125, 0.1, 0.234_375, 0.5, 1.0, 2.0] {
            let hoechstens = nachhall_hoechstens(zeit);
            let g = rueckkopplung(zeit, hoechstens);
            assert!(g <= RUECKKOPPLUNG_MAX, "{zeit} s: g = {g}");
            if hoechstens < NACHHALL_MAX_S {
                assert!(
                    rueckkopplung(zeit, hoechstens + 0.005) > RUECKKOPPLUNG_MAX,
                    "{zeit} s"
                );
            }
        }
        // Am Anschlag der Engine wäre es das Hundertfache, an der Grenze das Doppelte.
        assert!((1.0 / (1.0 - 0.99) - 100.0_f64).abs() < 1e-9);
        assert!((MISCHUNG_MAX / (1.0 - RUECKKOPPLUNG_MAX) - 1.0).abs() < 1e-12);
    }

    // ── Das Recht ─────────────────────────────────────────────────────────

    #[test]
    fn mcp_effekt_ohne_spielen_geht_nichts_hinaus() {
        let (dienst, leitung) = mit_rechten(bild_mit(2), rechte_ohne(Recht::Spielen));
        for args in [
            json!({ "ort": "master", "art": "echo", "mischung": 0.3 }),
            json!({ "ort": "a", "art": "hall" }),
            json!({ "ort": "master", "decks": ["a"] }),
        ] {
            let (z, fehler) = rufe(&dienst, "effekt_setzen", args.clone());
            assert!(fehler, "{args}: {z}");
            assert_eq!(status_von(&z), "recht_fehlt", "{z}");
            assert_eq!(z["recht"], "spielen");
        }
        assert!(
            leitung.gesendet().is_empty(),
            "ohne spielen geht nichts hinaus"
        );
        // Kontrolle: Mit dem Recht geht derselbe Aufruf hinaus.
        let (dienst, leitung) = mit(bild_mit(2));
        let (z, fehler) = rufe(
            &dienst,
            "effekt_setzen",
            json!({ "ort": "master", "art": "echo", "mischung": 0.3 }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(leitung.gesendet().len(), 1);
    }

    // ── Der Slot am Master ────────────────────────────────────────────────

    #[test]
    fn mcp_effekt_master_echo_sendet_den_ganzen_slot_und_zeigt_ihn_danach() {
        let (dienst, leitung) = mit(bild_mit(2));
        let (z, fehler) = rufe(
            &dienst,
            "effekt_setzen",
            json!({
                "ort": "master", "art": "echo", "mischung": 0.4, "beats": 0.5, "bpm": 128,
                "nachhallS": 2
            }),
        );
        assert!(!fehler, "{z}");
        let gesendet = leitung.gesendet();
        assert_eq!(gesendet.len(), 1, "{gesendet:?}");
        assert_eq!(gesendet[0].0, "setEffekt");
        // Genau die Felder des Protokolls (`deny_unknown_fields`), keines mehr.
        assert_eq!(
            schluessel(&gesendet[0].1),
            ["beats", "bpm", "daempfung", "laenge", "send", "typ"]
        );
        assert_eq!(
            gesendet[0].1,
            json!({
                "typ": "echo", "send": 0.4, "beats": 0.5, "bpm": 128.0, "laenge": 2.0,
                "daempfung": 0.5
            })
        );
        assert_eq!(z["ort"], "master");
        assert_eq!(z["gesendet"], 1);
        let e = &z["effekt"];
        assert_eq!(e["an"], true);
        assert_eq!(e["art"], "echo");
        assert_eq!(e["mischung"], 0.4);
        assert_eq!(e["beats"], 0.5);
        assert_eq!(e["zeitMs"], 234.0, "eine Achtel bei 128 BPM");
        assert_eq!(e["nachhallS"], 2.0);
        assert_eq!(e["rueckkopplung"], 0.45, "10^(-3 * 0,234 / 2)");
        assert!(z.get("begrenzt").is_none(), "{z}");
        assert!(z.get("abweichungen").is_none(), "{z}");

        // Nur ein Regler: Der Rest des Slots bleibt, wie der Bericht ihn führt.
        let (z, fehler) = rufe(
            &dienst,
            "effekt_setzen",
            json!({ "ort": "master", "daempfung": 0.8 }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(
            leitung.gesendet().last().expect("Befehl").1,
            json!({
                "typ": "echo", "send": 0.4, "beats": 0.5, "bpm": 128.0, "laenge": 2.0,
                "daempfung": 0.8
            })
        );
    }

    #[test]
    fn mcp_effekt_aus_zieht_den_send_auf_null_und_laesst_die_einstellung_stehen() {
        let mut bild = bild_mit(2);
        bild.status["effekt"] = json!({
            "typ": "echo", "send": 1.0, "beats": 0.25, "bpm": 140.0, "laenge": 10.0,
            "daempfung": 0.2
        });
        let (dienst, leitung) = mit(bild);
        let (z, fehler) = rufe(
            &dienst,
            "effekt_setzen",
            json!({ "ort": "master", "an": false }),
        );
        assert!(!fehler, "{z}");
        // Der Send ist der Schalter; alles andere bleibt, auch über der Grenze des
        // Agenten - er nimmt nur weg.
        assert_eq!(
            leitung.gesendet(),
            vec![(
                "setEffekt".to_string(),
                json!({
                    "typ": "echo", "send": 0.0, "beats": 0.25, "bpm": 140.0, "laenge": 10.0,
                    "daempfung": 0.2
                })
            )]
        );
        assert_eq!(z["effekt"], json!({ "an": false, "art": "echo" }));
        assert!(z.get("begrenzt").is_none(), "aus begrenzt nichts: {z}");
    }

    // ── Die Grenzen ───────────────────────────────────────────────────────

    #[test]
    fn mcp_effekt_die_mischung_endet_bei_einem_halben() {
        for ort in ["master", "a"] {
            let (dienst, leitung) = mit(bild_mit(2));
            for zu_viel in [0.51, 0.75, 1.0, 2.0] {
                let (z, fehler) = rufe(
                    &dienst,
                    "effekt_setzen",
                    json!({ "ort": ort, "art": "echo", "mischung": zu_viel }),
                );
                assert!(fehler, "{ort} {zu_viel}: {z}");
                assert_eq!(status_von(&z), "ungueltig", "{z}");
            }
            assert!(leitung.gesendet().is_empty(), "{ort}: nichts ging hinaus");
            // Der Satz nennt die Grenze.
            let text = rufe_text(
                &dienst,
                "effekt_setzen",
                json!({ "ort": ort, "mischung": 0.9 }),
            );
            assert!(text.contains("höchstens 0.5"), "{text}");
            // Kontrolle: Genau an der Grenze geht es.
            let (z, fehler) = rufe(
                &dienst,
                "effekt_setzen",
                json!({ "ort": ort, "art": "echo", "mischung": MISCHUNG_MAX }),
            );
            assert!(!fehler, "{ort}: {z}");
            assert_eq!(z["effekt"]["mischung"], 0.5);
        }

        let mut bild = bild_mit(2);
        bild.status["effekt"]["send"] = json!(1.0);
        bild.status["decks"][0]["kanalEffekt"]["anteil"] = json!(0.9);
        let (dienst, leitung) = mit(bild);
        for ort in ["master", "a"] {
            let (z, fehler) = rufe(&dienst, "effekt_setzen", json!({ "ort": ort, "an": true }));
            assert!(!fehler, "{z}");
            assert!(
                z["begrenzt"][0]
                    .as_str()
                    .is_some_and(|b| b.starts_with("mischung")),
                "{z}"
            );
        }
        // Kein Befehl, der einschaltet, trägt mehr als die Grenze.
        let hoechste = |befehle: &[(String, Value)]| {
            befehle
                .iter()
                .filter_map(|(_, f)| f["send"].as_f64().or_else(|| f["anteil"].as_f64()))
                .fold(0.0_f64, f64::max)
        };
        assert_eq!(hoechste(&leitung.gesendet()), MISCHUNG_MAX);
        let des_menschen = vec![("setEffekt".to_string(), json!({ "send": 1.0 }))];
        assert!(hoechste(&des_menschen) > MISCHUNG_MAX);
    }

    #[test]
    fn mcp_effekt_die_rueckkopplung_endet_bei_einem_halben() {
        let (dienst, leitung) = mit(bild_mit(2));
        // Eine Achtel bei 128 BPM: 0,234 s. Bis 2,335 s Nachhall ist g höchstens 0,5.
        for (nachhall, beats) in [
            (2.34, 0.5),
            (5.0, 0.5),
            (20.0, 0.5),
            // Dieselbe Nachhallzeit, die bei einer Achtel geht, ist bei einem
            // Vierundsechzigstel ein Resonator (g = 0,90).
            (2.0, 0.0625),
            (2.0, 0.25),
        ] {
            let args = json!({
                "ort": "master", "art": "echo", "bpm": 128, "beats": beats, "nachhallS": nachhall
            });
            let (z, fehler) = rufe(&dienst, "effekt_setzen", args.clone());
            assert!(fehler, "{args}: {z}");
            assert_eq!(status_von(&z), "ungueltig", "{z}");
        }
        assert!(leitung.gesendet().is_empty(), "nichts ging hinaus");
        // Der Satz nennt die Rückkopplung und den höchsten erlaubten Wert.
        let text = rufe_text(
            &dienst,
            "effekt_setzen",
            json!({ "ort": "master", "art": "echo", "bpm": 128, "beats": 0.5, "nachhallS": 20 }),
        );
        assert!(
            text.contains("Rückkopplung von 0.922") && text.contains("höchstens 2.33 s"),
            "{text}"
        );
        // Knapp über der Grenze nennt der Satz nicht dieselbe Zahl zweimal („eine
        // Rückkopplung von 0.5 … höchstens 0.5“).
        let text = rufe_text(
            &dienst,
            "effekt_setzen",
            json!({ "ort": "master", "art": "echo", "bpm": 120, "beats": 1, "nachhallS": 5 }),
        );
        assert!(
            text.contains("Rückkopplung von 0.501") && text.contains("höchstens 4.98 s"),
            "{text}"
        );
        // Kontrolle: knapp darunter geht es, und null (eine einzige Wiederholung) auch.
        for nachhall in [2.33, 0.0] {
            let (z, fehler) = rufe(
                &dienst,
                "effekt_setzen",
                json!({
                    "ort": "master", "art": "echo", "bpm": 128, "beats": 0.5,
                    "nachhallS": nachhall
                }),
            );
            assert!(!fehler, "{nachhall}: {z}");
        }

        // Kein Weg hebt die Rückkopplung über die Grenze: jeder Notenwert, jedes Tempo, am
        // Master wie am Insert, ohne dass der Aufruf die Nachhallzeit nennt.
        let mut hoechste = 0.0_f64;
        for bpm in [60.0, 96.0, 128.0, 174.0, 200.0] {
            for beats in [0.0625, 0.125, 0.25, 0.5, 0.75, 1.0, 2.0] {
                let mut bild = bild_mit(2);
                bild.status["effekt"]["laenge"] = json!(20.0);
                bild.status["decks"][0]["kanalEffekt"]["laenge"] = json!(20.0);
                bild.status["decks"][0]["kanalEffekt"]["bpm"] = json!(bpm);
                let (dienst, leitung) = mit(bild);
                for args in [
                    json!({ "ort": "master", "art": "echo", "bpm": bpm, "beats": beats }),
                    json!({ "ort": "a", "art": "echo", "beats": beats }),
                ] {
                    let (z, fehler) = rufe(&dienst, "effekt_setzen", args.clone());
                    assert!(!fehler, "{args}: {z}");
                    assert!(
                        z["begrenzt"].as_array().is_some_and(|b| b
                            .iter()
                            .any(|x| x.as_str().is_some_and(|s| s.starts_with("nachhallS")))),
                        "die Antwort nennt, was gesenkt wurde: {z}"
                    );
                    assert!(
                        z["effekt"]["rueckkopplung"].as_f64().expect("Zahl") <= RUECKKOPPLUNG_MAX,
                        "{z}"
                    );
                }
                for (typ, felder) in leitung.gesendet() {
                    assert!(typ == "setEffekt" || typ == "setKanalEffekt");
                    hoechste = hoechste.max(g_von(&felder, bpm));
                }
            }
        }
        assert!(
            hoechste <= RUECKKOPPLUNG_MAX && hoechste > 0.49,
            "die höchste gesendete Rückkopplung ist {hoechste}"
        );
        assert!(g_von(&json!({ "beats": 0.25, "laenge": 20.0 }), 128.0) > 0.9);
    }

    #[test]
    fn mcp_effekt_der_hall_bleibt_ein_kleiner_raum() {
        let (dienst, leitung) = mit(bild_mit(2));
        for zu_gross in [0.51, 0.8, 1.0] {
            for ort in ["master", "b"] {
                let (z, fehler) = rufe(
                    &dienst,
                    "effekt_setzen",
                    json!({ "ort": ort, "art": "hall", "raum": zu_gross }),
                );
                assert!(fehler, "{ort} {zu_gross}: {z}");
                assert_eq!(status_von(&z), "ungueltig");
            }
        }
        // Die Regler des Echos gibt es beim Hall nicht, und umgekehrt.
        for args in [
            json!({ "ort": "master", "art": "hall", "beats": 0.5 }),
            json!({ "ort": "master", "art": "hall", "nachhallS": 1 }),
            json!({ "ort": "master", "art": "hall", "bpm": 120 }),
            json!({ "ort": "master", "art": "echo", "raum": 0.3 }),
        ] {
            let (z, fehler) = rufe(&dienst, "effekt_setzen", args.clone());
            assert!(fehler, "{args}: {z}");
        }
        assert!(leitung.gesendet().is_empty());
        // Kontrolle: An der Grenze geht es; `laenge` ist beim Hall der Raum.
        let (z, fehler) = rufe(
            &dienst,
            "effekt_setzen",
            json!({ "ort": "master", "art": "hall", "raum": RAUM_MAX, "mischung": 0.25 }),
        );
        assert!(!fehler, "{z}");
        let (typ, felder) = leitung.gesendet().last().cloned().expect("Befehl");
        assert_eq!(typ, "setEffekt");
        assert_eq!(felder["typ"], "hall");
        assert_eq!(felder["laenge"], 0.5);
        assert_eq!(felder["send"], 0.25);
        assert_eq!(
            z["effekt"],
            json!({ "an": true, "art": "hall", "mischung": 0.25, "raum": 0.5, "daempfung": 0.5 })
        );
        // Der Wechsel vom Echo zum Hall nimmt die Nachhallzeit (Sekunden) nicht als
        // Raum mit: Ohne Angabe gilt die Vorgabe.
        let (dienst, leitung) = mit(bild_mit(2));
        let (z, fehler) = rufe(
            &dienst,
            "effekt_setzen",
            json!({ "ort": "a", "art": "hall" }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(leitung.gesendet()[0].1["laenge"], RAUM_VORGABE);
        let mut bild = bild_mit(2);
        bild.status["effekt"] = json!({
            "typ": "hall", "send": 0.2, "beats": 0.5, "bpm": 128.0, "laenge": 1.0,
            "daempfung": 0.5
        });
        let (dienst, leitung) = mit(bild);
        let (z, fehler) = rufe(
            &dienst,
            "effekt_setzen",
            json!({ "ort": "master", "mischung": 0.3 }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(leitung.gesendet()[0].1["laenge"], RAUM_MAX);
        assert!(
            z["begrenzt"][0]
                .as_str()
                .is_some_and(|b| b.starts_with("raum"))
        );
    }

    // ── Der Insert je Kanal ───────────────────────────────────────────────

    #[test]
    fn mcp_effekt_insert_schaltet_ein_und_umgeht_wieder() {
        let mut bild = bild_mit(2);
        lade_deck(&mut bild, 0, "ton.wav", true);
        let (dienst, leitung) = mit(bild);
        // „Echo auf Deck A“: ohne ein weiteres Wort ein Achtel-Echo mit den Vorgaben.
        let (z, fehler) = rufe(
            &dienst,
            "effekt_setzen",
            json!({ "ort": "a", "art": "echo" }),
        );
        assert!(!fehler, "{z}");
        let gesendet = leitung.gesendet();
        assert_eq!(gesendet.len(), 1);
        assert_eq!(gesendet[0].0, "setKanalEffekt");
        // Genau die Felder des Protokolls.
        assert_eq!(
            schluessel(&gesendet[0].1),
            [
                "anteil",
                "beats",
                "daempfung",
                "deck",
                "laenge",
                "typ",
                "umgangen"
            ]
        );
        assert_eq!(
            gesendet[0].1,
            json!({
                "deck": "a", "typ": "echo", "umgangen": false, "anteil": MISCHUNG_VORGABE,
                "beats": 0.5, "laenge": 2.0, "daempfung": 0.5
            })
        );
        assert_eq!(z["ort"], "a");
        assert_eq!(z["effekt"]["an"], true);
        assert_eq!(z["effekt"]["bpm"], 128.0, "das Tempo nennt die Engine");
        // „Dann raus“: umgangen, die Einstellung bleibt.
        let (z, fehler) = rufe(&dienst, "effekt_setzen", json!({ "ort": "a", "an": false }));
        assert!(!fehler, "{z}");
        assert_eq!(
            leitung.gesendet().last().expect("Befehl").1,
            json!({
                "deck": "a", "typ": "echo", "umgangen": true, "anteil": MISCHUNG_VORGABE,
                "beats": 0.5, "laenge": 2.0, "daempfung": 0.5
            })
        );
        assert_eq!(z["effekt"], json!({ "an": false, "art": "echo" }));
        assert!(leitung.gesendet().iter().all(|(_, f)| f["deck"] == "a"));
    }

    #[test]
    fn mcp_effekt_takt_deck_nimmt_das_klingende_tempo() {
        let mut bild = bild_mit(2);
        lade_deck(&mut bild, 1, "dnb.wav", true);
        bild.status["decks"][1]["effektiveBpm"] = json!(174.0);
        let (dienst, leitung) = mit(bild);
        let (z, fehler) = rufe(
            &dienst,
            "effekt_setzen",
            json!({ "ort": "master", "art": "echo", "beats": 0.5, "taktDeck": "b" }),
        );
        assert!(!fehler, "{z}");
        let felder = &leitung.gesendet()[0].1;
        assert_eq!(felder["bpm"], 174.0);
        // Bei 174 BPM ist die Achtel 172 ms: Die Vorgabe von 2 s läge bei g = 0,55.
        assert!(g_von(felder, 0.0) <= RUECKKOPPLUNG_MAX);
        assert!(rueckkopplung(echo_zeit_s(174.0, 0.5), 2.0) > RUECKKOPPLUNG_MAX);
        assert!(
            z["begrenzt"][0]
                .as_str()
                .is_some_and(|b| b.starts_with("nachhallS"))
        );
        // Ein Deck ohne erkanntes Tempo taugt nicht als Takt.
        let (z, fehler) = rufe(
            &dienst,
            "effekt_setzen",
            json!({ "ort": "master", "art": "echo", "taktDeck": "a" }),
        );
        assert!(fehler, "{z}");
        assert_eq!(leitung.gesendet().len(), 1, "nichts kam dazu");
    }

    // ── Der Send je Kanal ─────────────────────────────────────────────────

    #[test]
    fn mcp_effekt_nur_auf_deck_a_stellt_die_sends_je_kanal() {
        let (dienst, leitung) = mit(bild_mit(4));
        let (z, fehler) = rufe(
            &dienst,
            "effekt_setzen",
            json!({ "ort": "master", "art": "echo", "mischung": 0.4, "decks": ["a"] }),
        );
        assert!(!fehler, "{z}");
        let arten: Vec<(String, Value)> = leitung.gesendet();
        assert_eq!(
            arten
                .iter()
                .map(|(typ, f)| format!("{typ} {}", f["deck"].as_str().unwrap_or("-")))
                .collect::<Vec<_>>(),
            [
                "setDeckSend b",
                "setDeckSend c",
                "setDeckSend d",
                "setEffekt -"
            ]
        );
        assert!(arten[..3].iter().all(|(_, f)| f["wert"] == 0.0));
        assert_eq!(z["gesendet"], 4);
        assert_eq!(
            z["decks"],
            json!({ "a": 1.0, "b": 0.0, "c": 0.0, "d": 0.0 })
        );
        // Zurück: jeder Kanal speist wieder - nur die Sends, der Slot bleibt.
        let (z, fehler) = rufe(
            &dienst,
            "effekt_setzen",
            json!({ "ort": "master", "decks": ["alle"] }),
        );
        assert!(!fehler, "{z}");
        let danach = leitung.gesendet();
        assert_eq!(danach.len(), 7, "drei Sends, kein setEffekt: {danach:?}");
        assert!(
            danach[4..]
                .iter()
                .all(|(typ, f)| typ == "setDeckSend" && f["wert"] == 1.0)
        );
        assert_eq!(
            z["decks"],
            json!({ "a": 1.0, "b": 1.0, "c": 1.0, "d": 1.0 })
        );
        assert_eq!(z["effekt"]["an"], true, "der Slot läuft weiter: {z}");
        // Was schon stimmt, wird nicht noch einmal gesendet.
        let (z, _) = rufe(
            &dienst,
            "effekt_setzen",
            json!({ "ort": "master", "decks": ["alle"] }),
        );
        assert_eq!(z["gesendet"], 0);
        assert_eq!(leitung.gesendet().len(), 7);
    }

    // ── Der Planer ────────────────────────────────────────────────────────

    #[test]
    fn mcp_effekt_prueft_alles_bevor_etwas_hinausgeht() {
        let mut bild = bild_mit(2);
        lade_deck(&mut bild, 0, "ton.wav", true);
        let (dienst, leitung) = mit(bild);
        for args in [
            json!({}),
            json!({ "art": "echo" }),
            json!({ "ort": "q", "art": "echo" }),
            json!({ "ort": "summe", "art": "echo" }),
            // Kanal c läuft nicht (zwei Kanäle).
            json!({ "ort": "c", "art": "echo" }),
            json!({ "ort": "master" }),
            json!({ "ort": "master", "art": "flanger" }),
            json!({ "ort": "master", "art": "echo", "rueckkopplung": 0.9 }),
            json!({ "ort": "master", "art": "echo", "an": "ja" }),
            json!({ "ort": "master", "art": "echo", "mischung": -0.1 }),
            json!({ "ort": "master", "art": "echo", "mischung": "viel" }),
            json!({ "ort": "master", "art": "echo", "beats": 0 }),
            json!({ "ort": "master", "art": "echo", "beats": 9 }),
            json!({ "ort": "master", "art": "echo", "bpm": 59 }),
            json!({ "ort": "master", "art": "echo", "bpm": 201 }),
            // Acht Beats bei 60 BPM wären acht Sekunden; der Ring reicht zwei.
            json!({ "ort": "master", "art": "echo", "bpm": 60, "beats": 8 }),
            json!({ "ort": "master", "art": "echo", "bpm": 120, "taktDeck": "a" }),
            json!({ "ort": "master", "art": "echo", "taktDeck": "c" }),
            json!({ "ort": "master", "art": "echo", "nachhallS": -1 }),
            json!({ "ort": "master", "art": "echo", "nachhallS": 21 }),
            json!({ "ort": "master", "art": "echo", "daempfung": 1.5 }),
            json!({ "ort": "master", "decks": [] }),
            json!({ "ort": "master", "decks": "a" }),
            json!({ "ort": "master", "decks": ["z"] }),
            json!({ "ort": "master", "decks": ["c"] }),
            json!({ "ort": "master", "decks": ["a", "alle"] }),
            // Am Insert gibt es weder ein Tempo noch die Sends.
            json!({ "ort": "a", "art": "echo", "bpm": 120 }),
            json!({ "ort": "a", "art": "echo", "taktDeck": "a" }),
            json!({ "ort": "a", "decks": ["a"] }),
            // Ein gültiger Send-Wunsch rettet einen ungültigen Slot nicht.
            json!({ "ort": "master", "art": "echo", "mischung": 0.9, "decks": ["a"] }),
        ] {
            let (z, fehler) = rufe(&dienst, "effekt_setzen", args.clone());
            assert!(fehler, "{args}: {z}");
            assert_eq!(status_von(&z), "ungueltig", "{args}: {z}");
        }
        assert!(leitung.gesendet().is_empty(), "nichts davon ging hinaus");
    }

    #[test]
    fn mcp_effekt_sagt_wenn_der_bericht_die_wirkung_nicht_zeigt() {
        let (dienst, leitung) = mit(bild_mit(2));
        // Die Engine nimmt an, der Bericht zeigt den Slot aber weiter still.
        leitung.wirkt(|typ, _, bild| {
            if typ == "setEffekt" {
                bild.status["effekt"]["send"] = json!(0.0);
            }
        });
        let (z, fehler) = rufe(
            &dienst,
            "effekt_setzen",
            json!({ "ort": "master", "art": "echo", "mischung": 0.4 }),
        );
        assert!(!fehler, "{z}");
        assert!(
            z["abweichungen"][0]
                .as_str()
                .is_some_and(|a| a.contains("nicht so, wie er gesetzt wurde")),
            "{z}"
        );
        // Das Tempo des Decks ist ein anderes als im Bericht davor: Die Rückkopplung
        // steht über der Grenze, und die Antwort sagt es.
        let (dienst, leitung) = mit(bild_mit(2));
        leitung.wirkt(|typ, _, bild| {
            if typ == "setKanalEffekt" {
                bild.status["decks"][0]["kanalEffekt"]["bpm"] = json!(256.0);
            }
        });
        let (z, fehler) = rufe(
            &dienst,
            "effekt_setzen",
            json!({ "ort": "a", "art": "echo", "nachhallS": 2.3 }),
        );
        assert!(!fehler, "{z}");
        assert!(
            z["abweichungen"].as_array().is_some_and(|a| a
                .iter()
                .any(|x| x.as_str().is_some_and(|s| s.contains("über deiner Grenze")))),
            "{z}"
        );
    }

    #[test]
    fn mcp_effekt_das_schema_nennt_die_grenzen_und_jeden_ort() {
        let schema = schema_effekt();
        let orte = schema["properties"]["ort"]["enum"]
            .as_array()
            .expect("Liste");
        assert_eq!(orte.len(), 17, "master und sechzehn Decks");
        assert_eq!(orte[0], "master");
        for feld in FELDER {
            assert!(
                schema["properties"].get(feld).is_some(),
                "{feld} fehlt im Schema"
            );
        }
        let text = schema.to_string();
        assert!(text.contains("0 bis 0,5"), "{text}");
        assert_eq!(MISCHUNG_MAX, 0.5);
        assert_eq!(RAUM_MAX, 0.5);
    }
}
