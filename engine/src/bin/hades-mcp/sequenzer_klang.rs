//! `sequenzer_klang`: Preset je Stimme aus der Palette der Engine, Stimmenpegel,
//! stumm, Send — und die Palette selbst für `sequenzer_lesen` (`bereich: presets`).
//!
//! Die Befehle (`server/protocol.rs`, `server/ws.rs`): `seqPresets` (Antwort
//! `presets`), `seqPreset {stimme, preset, makros?}`, `seqStimmeGain {stimme,
//! gainDb}`, `seqVoiceSend {stimme, send}`.
//!
//! Die Grenze für den Agenten: Kein Stimmenpegel über der Ausgangsstellung (0
//! dB). Die Engine liesse bis +6 dB zu (`STIMME_MAX_DB`) — dieselbe Regel wie am
//! Mixer.

use std::collections::BTreeMap;

use serde_json::{Map, Value, json};

use crate::Dienst;
use crate::live::{
    Antwort, BIBLIOTHEK_FRIST, Setzung, WIRKUNG_FRIST, bool_arg, im_bereich, kanal_aktiv, zahl_arg,
};
use crate::sequenzer::{
    PEGEL_MIN_DB, sequenzer_bild, stimme_aus_text, stimme_name, stimme_wert, stimmen_anzahl,
    stimmen_pegel, stimmen_send,
};
use crate::studio_klang::{mit_klang, nach_nummer, saetze_nach_nummer};
use crate::ws::Bild;
use crate::zustand::{bereinige, runde};

// ── Zahlen ────────────────────────────────────────────────────────────────

/// Der höchste Stimmenpegel, den der Agent stellt: die Ausgangsstellung. Die
/// Engine liesse bis +6 dB zu.
pub const PEGEL_MAX_DB: f64 = 0.0;
/// Der Send in das Effektpaar der Stimmen, wie die Engine ihn nimmt (`seqVoiceSend`).
pub const SEND_MAX: f64 = 1.0;
/// Die fünf Makros in der Reihenfolge der Engine (`presets.makroNamen`); das
/// letzte ist der Stimmenpegel.
pub const MAKRO_ZAHL: usize = 5;
const MAKRO_AUSGANGSPEGEL: usize = 4;
/// Das Makro Ausgangspegel bildet 0 bis 1 linear auf −30 bis +6 dB ab
/// (`PEGEL_MIN_DB`, `PEGEL_MAX_DB` und `pegel_db` in `audio/sequenzer/presets.rs`).
const MAKRO_PEGEL_MIN_DB: f64 = -30.0;
const MAKRO_PEGEL_MAX_DB: f64 = 6.0;

/// Der Stimmenpegel in dB zu einem Wert des Makros Ausgangspegel.
pub fn makro_pegel_db(wert: f64) -> f64 {
    MAKRO_PEGEL_MIN_DB + wert.clamp(0.0, 1.0) * (MAKRO_PEGEL_MAX_DB - MAKRO_PEGEL_MIN_DB)
}

/// Der höchste Wert des Makros Ausgangspegel, der nicht über 0 dB führt
/// (30/36, auf vier Stellen abgerundet: 0,8333 sind −0,0012 dB).
pub fn makro_ausgang_max() -> f64 {
    let genau = (PEGEL_MAX_DB - MAKRO_PEGEL_MIN_DB) / (MAKRO_PEGEL_MAX_DB - MAKRO_PEGEL_MIN_DB);
    (genau * 10_000.0).floor() / 10_000.0
}

// ── Schema ────────────────────────────────────────────────────────────────

pub fn schema_klang() -> Value {
    json!({
        "type": "object",
        "properties": {
            "seqDeck": {
                "type": "string",
                "description": "Ohne Angabe das Stück im Studio, sonst global. a bis p: der \
                                Sequenzer dieses Decks, kein Ausgabeziel. raster: die Stimmen \
                                des alten Rasters."
            },
            "projekt": {
                "type": "string",
                "description": "Welches Stück, wenn mehrere zu sehen sind."
            },
            "stimmen": {
                "type": "object",
                "description": "Je Spur (Name oder Nummer wie in sequenzer_lesen; am Raster kick, \
                                snare, hihat, bass oder die Nummer) ihr Klang. Ein Ruf darf \
                                mehrere tragen.",
                "additionalProperties": {
                    "type": "object",
                    "properties": {
                        "sampleTonhoehe":{"type":"number","minimum":-24,"maximum":24,"description":"Feinstimmung des geladenen Samples in Halbtönen, auch Nachkommastellen; 0 Originallage. Danach klangUebernehmen zum Persistieren."},
                        "preset": {
                            "type": "string",
                            "description": "Kennung aus der Palette (sequenzer_lesen mit bereich \
                                            presets), zum Beispiel kick-hart. Setzt Klang UND \
                                            Pegel der Stimme."
                        },
                        "makros": {
                            "type": "array", "minItems": 5, "maxItems": 5,
                            "items": {"type":"number","minimum":0,"maximum":1},
                            "description": "Mit preset: Länge, Tonhöhe, Bewegung, Drive, Ausgangspegel in dieser Reihenfolge. Je 0 bis 1, Ausgangspegel höchstens 0.8333 (0 dB). Ändert dieselben Klangregler wie die Oberfläche."
                        },
                        "parameter": {
                            "type":"object", "additionalProperties":{"type":"number"},
                            "description":"Einzelne Klangregler wie in der UI: tiefe 0.05..2, oktave 0..1, hoehe 0..8, abfall 0.02..2, guete 0.7..8, verhaeltnis 0.5/0.6666666666666666/1/2/3, anschlag 0..12, abklingen 0.01..1, stimmen 3/5/7, spreizung 0..1, ausklang 0.05..3, daempfung 0.1..4, haerte 0..1, ton -12..12, dauer 0.25..4, druck 0..1. Nach preset; die Presetkennung wird dadurch aufgehoben. Persistieren mit klangUebernehmen."
                        },
                        "pegelDb": {
                            "type": "number",
                            "description": "Pegel der Stimme, -60 bis 0 dB (-60 ist still)."
                        },
                        "stumm": {
                            "type": "boolean",
                            "description": "Wahr zieht den Pegel auf -60 dB (die Engine kennt \
                                            keinen eigenen Schalter). Zurück mit pegelDb oder \
                                            preset."
                        },
                        "send": {
                            "type": "number",
                            "description": "Wie viel dieser Stimme in das Effektpaar der Stimmen \
                                            geht (Echo oder Hall, vom Menschen gestellt), 0 bis 1."
                        },
                        "mix": crate::studio_mix::schema_spur()
                    }
                }
            },
            "mix": crate::studio_mix::schema_mix()
        }
    })
}

// ── Die Palette ───────────────────────────────────────────────────────────

/// Ein Eintrag der Klangpalette, wie das Ereignis `presets` ihn meldet.
#[derive(Debug, Clone, PartialEq)]
pub struct PresetInfo {
    pub id: String,
    /// Was in der Liste steht; danach heißt auch eine Spur (`spurname`).
    pub name: String,
    pub gruppe: String,
    pub klang: String,
    pub makros: [f64; MAKRO_ZAHL],
    pub pegel_db: f64,
    /// Fingerabdrücke früherer Kennungen; meist leer.
    pub frueher: Vec<String>,
}

impl PresetInfo {
    /// Ob `kennung` diesen Eintrag meint: die heutige oder eine frühere.
    pub fn heisst(&self, kennung: &str) -> bool {
        self.id == kennung || self.frueher.contains(&fingerabdruck(kennung))
    }
}

/// Der Fingerabdruck einer Kennung, wie Engine und Katalog ihn im Feld `frueher`
/// führen. So findet eine frühere Kennung ihren umbenannten Eintrag, ohne dass ein Text
/// des Produkts sie nennt.
pub fn fingerabdruck(kennung: &str) -> String {
    let mut h: u32 = 0x811C_9DC5;
    for &b in kennung.as_bytes() {
        h ^= u32::from(b);
        h = h.wrapping_mul(0x0100_0193);
    }
    format!("{h:08x}")
}

/// Liest die Palette aus dem Ereignis `presets` (`id`, `gruppe`, `klang`,
/// `makros`, `ausgangspegelDb`, `frueher`). `None`, wenn sie nicht lesbar ist.
pub fn palette_lesen(ereignis: &Value) -> Option<Vec<PresetInfo>> {
    ereignis
        .get("presets")?
        .as_array()?
        .iter()
        .map(|e| {
            let roh = e.get("makros")?.as_array()?;
            if roh.len() != MAKRO_ZAHL {
                return None;
            }
            let mut makros = [0.0; MAKRO_ZAHL];
            for (stelle, x) in roh.iter().enumerate() {
                makros[stelle] = x.as_f64()?;
            }
            Some(PresetInfo {
                id: e.get("id")?.as_str()?.to_string(),
                name: e
                    .get("name")
                    .and_then(Value::as_str)
                    .unwrap_or_default()
                    .to_string(),
                gruppe: e.get("gruppe")?.as_str()?.to_string(),
                klang: e.get("klang")?.as_str()?.to_string(),
                makros,
                pegel_db: e.get("ausgangspegelDb")?.as_f64()?,
                frueher: e
                    .get("frueher")
                    .and_then(Value::as_array)
                    .into_iter()
                    .flatten()
                    .filter_map(|f| f.as_str().map(str::to_string))
                    .collect(),
            })
        })
        .collect()
}

/// Die Makros, die zu einem Preset gesendet werden — `None`, wenn es geht, wie
/// es ist. Liegt sein Pegel über 0 dB, gehen seine eigenen Makros hinaus, das
/// Makro Ausgangspegel aber auf 0 dB begrenzt.
pub fn makros_fuer(preset: &PresetInfo) -> Option<[f64; MAKRO_ZAHL]> {
    (preset.pegel_db > PEGEL_MAX_DB).then(|| {
        let mut makros = preset.makros;
        makros[MAKRO_AUSGANGSPEGEL] = makros[MAKRO_AUSGANGSPEGEL].min(makro_ausgang_max());
        makros
    })
}

// ── Der Plan ──────────────────────────────────────────────────────────────

#[derive(Debug, Clone, PartialEq)]
pub struct KlangStimme {
    pub stimme: usize,
    pub sample_tonhoehe: Option<f64>,
    pub preset: Option<String>,
    pub makros: Option<[f64; MAKRO_ZAHL]>,
    pub parameter: Vec<(String, usize, f64)>,
    /// Der Pegel, der am Ende gelten soll: aus `pegelDb` oder `stumm`.
    pub pegel_db: Option<f64>,
    pub send: Option<f64>,
}

const KLANG_FELDER: [&str; 8] = [
    "preset",
    "makros",
    "parameter",
    "pegelDb",
    "stumm",
    "send",
    "sampleTonhoehe",
    "mix",
];

const KLANG_PARAMETER: [(&str, f64, f64); 16] = [
    ("tiefe", 0.05, 2.0),
    ("oktave", 0.0, 1.0),
    ("hoehe", 0.0, 8.0),
    ("abfall", 0.02, 2.0),
    ("guete", 0.7, 8.0),
    ("verhaeltnis", 0.5, 3.0),
    ("anschlag", 0.0, 12.0),
    ("abklingen", 0.01, 1.0),
    ("stimmen", 3.0, 7.0),
    ("spreizung", 0.0, 1.0),
    ("ausklang", 0.05, 3.0),
    ("daempfung", 0.1, 4.0),
    ("haerte", 0.0, 1.0),
    ("ton", -12.0, 12.0),
    ("dauer", 0.25, 4.0),
    ("druck", 0.0, 1.0),
];

/// Derselbe Statusvertrag wie beim globalen Sequenzer, an seiner Deckadresse.
/// Die Kopie ist nur eine Leseansicht, kein zusätzlicher Projektstand.
fn klang_adresse(args: &Value, bild: &Bild) -> Result<(Option<String>, Bild), String> {
    let deck = match args.get("seqDeck").filter(|d| !d.is_null()) {
        None => return Ok((None, bild.clone())),
        Some(Value::String(d)) if d == "global" => return Ok((None, bild.clone())),
        Some(Value::String(d)) if crate::live::DECKS.contains(&d.as_str()) => d,
        _ => return Err("seqDeck ist global oder a bis p".into()),
    };
    let index = crate::ws::deck_index(deck).ok_or("Die Sequenzeradresse fehlt")?;
    kanal_aktiv(bild, deck, index)?;
    let sequenzer = bild
        .status
        .pointer(&format!("/decks/{index}/sequenzer"))
        .filter(|s| s.is_object())
        .ok_or("An diesem Deck ist kein Sequenzer geöffnet")?;
    let mut adressiert = bild.clone();
    adressiert.status["sequenzer"] = sequenzer.clone();
    Ok((Some(deck.clone()), adressiert))
}

fn stimme_planen(schluessel: &str, spec: &Value, anzahl: usize) -> Result<KlangStimme, String> {
    let stimme = stimme_aus_text(schluessel, anzahl)?;
    // Wie der Ruf sie nennt: Am offenen Stück ist die vierte Stimme nicht „bass“.
    let name = schluessel.trim();
    let mit_namen = |satz: String| format!("Stimme {name}: {satz}");
    let Some(objekt) = spec.as_object() else {
        return Err(mit_namen(format!(
            "erwartet wird ein Objekt mit {}.",
            KLANG_FELDER.join(", ")
        )));
    };
    if let Some(fremd) = objekt.keys().find(|k| !KLANG_FELDER.contains(&k.as_str())) {
        return Err(mit_namen(format!(
            "{fremd:?} kennt sequenzer_klang nicht. Erlaubt sind {}.",
            KLANG_FELDER.join(", ")
        )));
    }
    let preset = match objekt.get("preset").filter(|p| !p.is_null()) {
        None => None,
        Some(Value::String(id)) if !id.trim().is_empty() => Some(id.trim().to_string()),
        Some(_) => {
            return Err(mit_namen(
                "preset ist eine Kennung aus der Palette (sequenzer_lesen mit bereich presets)."
                    .into(),
            ));
        }
    };
    let makros = match objekt.get("makros").filter(|p| !p.is_null()) {
        None => None,
        Some(roh) => {
            let liste = roh
                .as_array()
                .filter(|m| m.len() == MAKRO_ZAHL)
                .ok_or_else(|| mit_namen("makros braucht genau fünf Zahlen von 0 bis 1".into()))?;
            let mut makros = [0.0; MAKRO_ZAHL];
            for (ziel, wert) in makros.iter_mut().zip(liste) {
                *ziel = wert
                    .as_f64()
                    .filter(|m| m.is_finite() && (0.0..=1.0).contains(m))
                    .ok_or_else(|| {
                        mit_namen("makros braucht genau fünf endliche Zahlen von 0 bis 1".into())
                    })?;
            }
            if preset.is_none() {
                return Err(mit_namen(
                    "makros braucht das ausdrücklich gewählte preset".into(),
                ));
            }
            if makros[MAKRO_AUSGANGSPEGEL] > makro_ausgang_max() {
                return Err(mit_namen(format!(
                    "Makro Ausgangspegel höchstens {}; darüber läge der Pegel über 0 dB",
                    makro_ausgang_max()
                )));
            }
            Some(makros)
        }
    };
    let mut parameter = Vec::new();
    if let Some(roh) = objekt.get("parameter").filter(|p| !p.is_null()) {
        let liste = roh.as_object().filter(|o| !o.is_empty()).ok_or_else(|| {
            mit_namen("parameter braucht ein nichtleeres Objekt aus Reglername und Zahl".into())
        })?;
        for (name, wert) in liste {
            let (index, &(_, min, max)) = KLANG_PARAMETER
                .iter()
                .enumerate()
                .find(|(_, p)| p.0 == name)
                .ok_or_else(|| mit_namen(format!("Unbekannter Klangregler {name:?}")))?;
            let wert = wert
                .as_f64()
                .filter(|v| v.is_finite() && (min..=max).contains(v))
                .ok_or_else(|| {
                    mit_namen(format!(
                        "{name} braucht eine endliche Zahl von {min} bis {max}"
                    ))
                })?;
            let stufen: &[f64] = match name.as_str() {
                "stimmen" => &[3.0, 5.0, 7.0],
                "verhaeltnis" => &[0.5, 2.0 / 3.0, 1.0, 2.0, 3.0],
                _ => &[],
            };
            if !stufen.is_empty() && !stufen.iter().any(|v| (v - wert).abs() <= 1e-7) {
                return Err(mit_namen(format!(
                    "{name} erlaubt nur die Stufen {stufen:?}"
                )));
            }
            parameter.push((name.clone(), index, wert));
        }
    }
    let pegel = match zahl_arg(spec, "pegelDb").map_err(mit_namen)? {
        None => None,
        // Erst die Grenze des Agenten (mit ihrem eigenen Satz), dann der Bereich.
        Some(db) if db > PEGEL_MAX_DB => {
            return Err(mit_namen(format!(
                "pegelDb {db} dB ist über der Grenze, die für dich gilt (höchstens \
                 {PEGEL_MAX_DB} dB, die Ausgangsstellung). Gesendet wurde nichts."
            )));
        }
        Some(db) => {
            Some(im_bereich("pegelDb", db, PEGEL_MIN_DB, PEGEL_MAX_DB, " dB").map_err(mit_namen)?)
        }
    };
    let pegel_db = match (pegel, bool_arg(spec, "stumm").map_err(mit_namen)?) {
        (Some(_), Some(true)) => {
            return Err(mit_namen(
                "stumm und pegelDb zugleich widersprechen sich (stumm ist -60 dB). Nenne eines."
                    .into(),
            ));
        }
        (None, Some(true)) => Some(PEGEL_MIN_DB),
        (None, Some(false)) if preset.is_none() => {
            return Err(mit_namen(
                "stumm: false allein stellt nichts - die Engine kennt keinen Stummschalter, und \
                 der Pegel von vorher ist nicht gemerkt. Nenne pegelDb oder ein preset."
                    .into(),
            ));
        }
        (pegel, _) => pegel,
    };
    let send = match zahl_arg(spec, "send").map_err(mit_namen)? {
        None => None,
        Some(s) => Some(im_bereich("send", s, 0.0, SEND_MAX, "").map_err(mit_namen)?),
    };
    let sample_tonhoehe = zahl_arg(spec, "sampleTonhoehe")
        .map_err(mit_namen)?
        .map(|n| im_bereich("sampleTonhoehe", n, -24.0, 24.0, " Halbtöne").map_err(mit_namen))
        .transpose()?;
    if preset.is_none()
        && parameter.is_empty()
        && pegel_db.is_none()
        && send.is_none()
        && sample_tonhoehe.is_none()
        && objekt.get("mix").is_none_or(Value::is_null)
    {
        return Err(mit_namen(format!(
            "nichts zu tun. Nenne {}.",
            KLANG_FELDER.join(", ")
        )));
    }
    Ok(KlangStimme {
        stimme,
        sample_tonhoehe,
        preset,
        makros,
        parameter,
        pegel_db,
        send,
    })
}

/// Zerlegt einen Aufruf von `sequenzer_klang` und prüft alles, was sich ohne
/// die Palette prüfen lässt.
pub fn plane_klang(args: &Value, bild: &Bild) -> Result<Vec<KlangStimme>, String> {
    let Some(objekt) = args.as_object() else {
        return Err("sequenzer_klang erwartet ein Objekt mit stimmen.".into());
    };
    if let Some(fremd) = objekt
        .keys()
        .find(|k| !["stimmen", "seqDeck", "mix"].contains(&k.as_str()))
    {
        return Err(format!(
            "sequenzer_klang kennt {fremd:?} nicht. Erlaubt sind stimmen, mix und seqDeck."
        ));
    }
    // Der Studio-Mixer allein braucht keine Stimme (`studio_mix`).
    if objekt.get("mix").is_some_and(|m| !m.is_null()) && !objekt.contains_key("stimmen") {
        return Ok(Vec::new());
    }
    let Some(alle) = objekt.get("stimmen").and_then(Value::as_object) else {
        return Err(
            "sequenzer_klang braucht stimmen: ein Objekt, Schlüssel die Stimme, Wert ihr Klang."
                .into(),
        );
    };
    let (_, adressiert) = klang_adresse(args, bild)?;
    let anzahl = stimmen_anzahl(&adressiert);
    let mut stimmen: Vec<KlangStimme> = Vec::new();
    for (schluessel, spec) in alle {
        let plan = stimme_planen(schluessel, spec, anzahl)?;
        if stimmen.iter().any(|s| s.stimme == plan.stimme) {
            return Err(format!(
                "Die Stimme {} steht zweimal in stimmen.",
                stimme_name(plan.stimme)
            ));
        }
        stimmen.push(plan);
    }
    if stimmen.is_empty() {
        return Err("sequenzer_klang hat nichts zu tun: stimmen ist leer.".into());
    }
    stimmen.sort_by_key(|s| s.stimme);
    Ok(stimmen)
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct Erwartung {
    pub sample_tonhoehe: Vec<(usize, f64)>,
    /// (Stimme, Kennung des Presets, Klangart).
    pub klang: Vec<(usize, Option<String>, String)>,
    pub parameter: Vec<(usize, String, usize, f64)>,
    pub pegel: Vec<(usize, f64)>,
    pub send: Vec<(usize, f64)>,
}

#[derive(Debug, Clone, PartialEq, Default)]
pub struct KlangFolge {
    pub befehle: Vec<Setzung>,
    pub erwartet: Erwartung,
    pub begrenzt: Map<String, Value>,
}

/// Die Befehle zu einem Plan, in der Folge Preset, Pegel, Send je Stimme.
/// `Err` nennt ein Preset, das es in der Palette nicht gibt.
pub fn klang_befehle(plan: &[KlangStimme], palette: &[PresetInfo]) -> Result<KlangFolge, String> {
    let mut folge = KlangFolge::default();
    for k in plan {
        if let Some(ton) = k.sample_tonhoehe {
            folge.befehle.push(Setzung {
                typ: "seqClipTonhoehe",
                felder: json!({"stimme":stimme_wert(k.stimme),"halbtoene":ton}),
            });
            folge.erwartet.sample_tonhoehe.push((k.stimme, ton));
        }
        let name = stimme_name(k.stimme);
        let mut pegel = k.pegel_db;
        if let Some(gewuenscht) = &k.preset {
            let Some(vorlage) = palette.iter().find(|p| p.heisst(gewuenscht)) else {
                return Err(format!(
                    "Stimme {name}: Das Preset {gewuenscht:?} gibt es nicht. sequenzer_lesen mit bereich \
                     presets zeigt die Palette. Gesendet wurde nichts."
                ));
            };
            // Eine frühere Kennung geht als die heutige hinaus: Die Engine meldet sie danach so.
            let id = &vorlage.id;
            let mut felder = json!({ "stimme": stimme_wert(k.stimme), "preset": id });
            // Der Pegel, den dieses Preset der Stimme gibt: sein eigener - oder, wenn
            // der über 0 dB läge, der des begrenzten Makros.
            let mut preset_pegel = vorlage.pegel_db;
            if let Some(makros) = k.makros.or_else(|| makros_fuer(vorlage)) {
                preset_pegel = makro_pegel_db(makros[MAKRO_AUSGANGSPEGEL]);
                felder["makros"] = json!(makros);
                if k.makros.is_none() {
                    folge.begrenzt.insert(
                    name.clone(),
                    json!(format!(
                        "Das Preset {id} liegt mit {} dB über 0; sein Pegel ist auf 0 dB begrenzt.",
                        runde(vorlage.pegel_db, 2)
                    )),
                );
                }
            }
            folge.befehle.push(Setzung {
                typ: "seqPreset",
                felder,
            });
            folge.erwartet.klang.push((
                k.stimme,
                k.parameter.is_empty().then(|| id.clone()),
                vorlage.klang.clone(),
            ));
            // Ohne eigenen Pegel gilt der des Presets.
            pegel = pegel.or(Some(preset_pegel));
        }
        for (param, index, wert) in &k.parameter {
            folge.befehle.push(Setzung {
                typ: "seqKlangParam",
                felder: json!({"stimme":stimme_wert(k.stimme),"param":param,"wert":wert}),
            });
            folge
                .erwartet
                .parameter
                .push((k.stimme, param.clone(), *index, *wert));
        }
        if let Some(db) = k.pegel_db {
            folge.befehle.push(Setzung {
                typ: "seqStimmeGain",
                felder: json!({ "stimme": stimme_wert(k.stimme), "gainDb": db }),
            });
        }
        if let Some(db) = pegel {
            folge.erwartet.pegel.push((k.stimme, db));
        }
        if let Some(send) = k.send {
            folge.befehle.push(Setzung {
                typ: "seqVoiceSend",
                felder: json!({ "stimme": stimme_wert(k.stimme), "send": send }),
            });
            folge.erwartet.send.push((k.stimme, send));
        }
    }
    Ok(folge)
}

/// Wo der Bericht von dem abweicht, was `sequenzer_klang` gesetzt hat
/// (`sequenzer.presets`, `sequenzer.klaenge`, Pegel und Send je Stimme).
pub fn klang_abweichungen(bild: &Bild, erwartet: &Erwartung) -> Vec<String> {
    let Some(s) = bild.status.get("sequenzer") else {
        return vec!["Der Bericht enthält keinen Sequenzer.".to_string()];
    };
    let mut aus = Vec::new();
    for (stimme, wunsch) in &erwartet.sample_tonhoehe {
        let wert = s
            .pointer(&format!("/kanalzug/seqClipTonhoehe/{stimme}"))
            .and_then(Value::as_f64);
        if !wert.is_some_and(|v| (v - wunsch).abs() < 1e-5) {
            aus.push(format!(
                "{}: Sampletonhöhe gewünscht {wunsch}, gemeldet {wert:?}",
                stimme_name(*stimme)
            ));
        }
    }
    for (stimme, id, art) in &erwartet.klang {
        let text = |feld: &str| {
            s.pointer(&format!("/{feld}/{stimme}"))
                .and_then(Value::as_str)
        };
        let (gemeldet_id, gemeldet_art) = (text("presets"), text("klaenge"));
        if gemeldet_id != id.as_deref() || gemeldet_art != Some(art.as_str()) {
            aus.push(format!(
                "{}: Preset gewünscht {} ({art}), gemeldet {} ({})",
                stimme_name(*stimme),
                id.as_deref().unwrap_or("eigen"),
                gemeldet_id.unwrap_or("keines"),
                gemeldet_art.unwrap_or("?")
            ));
        }
    }
    for (stimme, param, index, wert) in &erwartet.parameter {
        let gemeldet = s
            .pointer(&format!("/klangWerte/{stimme}/{index}"))
            .and_then(Value::as_f64);
        if !gemeldet.is_some_and(|v| (v - wert).abs() <= 1e-5) {
            aus.push(format!(
                "{}: {param} gewünscht {wert}, gemeldet {}",
                stimme_name(*stimme),
                gemeldet.map_or("unbekannt".into(), |v| v.to_string())
            ));
        }
    }
    let zahl = |x: Option<f64>, stellen| {
        x.map_or("unbekannt".to_string(), |x| runde(x, stellen).to_string())
    };
    for (stimme, db) in &erwartet.pegel {
        let gemeldet = stimmen_pegel(bild, *stimme);
        if !gemeldet.is_some_and(|x| (x - db).abs() <= 0.06) {
            aus.push(format!(
                "{}: Pegel gewünscht {} dB, gemeldet {}",
                stimme_name(*stimme),
                runde(*db, 2),
                zahl(gemeldet, 2)
            ));
        }
    }
    for (stimme, wunsch) in &erwartet.send {
        let gemeldet = stimmen_send(bild, *stimme);
        if !gemeldet.is_some_and(|x| (x - wunsch).abs() <= 0.006) {
            aus.push(format!(
                "{}: Send gewünscht {wunsch}, gemeldet {}",
                stimme_name(*stimme),
                zahl(gemeldet, 3)
            ));
        }
    }
    aus
}

// ── Die Werkzeuge ─────────────────────────────────────────────────────────

impl Dienst {
    /// Holt die Klangpalette der Engine (`seqPresets`, Antwort `presets`). Eine
    /// Abfrage: Sie stellt nichts.
    pub(crate) fn palette(&self) -> Result<Vec<PresetInfo>, Value> {
        let ereignis = match self.sende_erwartet(
            "seqPresets",
            json!({}),
            &["presets", "error"],
            BIBLIOTHEK_FRIST,
        ) {
            Ok(Antwort::Ok(ereignis)) => ereignis,
            Ok(Antwort::Absage { satz, .. }) => return Err(self.live_fehler(&satz, "abgelehnt")),
            Err(fehler) => return Err(self.leitung_fehler(&fehler)),
        };
        palette_lesen(&ereignis).ok_or_else(|| {
            self.live_fehler(
                "Die Klangpalette der Engine ist nicht lesbar (seqPresets).",
                "abgelehnt",
            )
        })
    }

    /// `sequenzer_lesen` mit `bereich: presets`: die Kennungen der Palette, nach
    /// Gruppen. Nur die Kennungen — sie sind sprechend (`kick-hart`), und mit Name
    /// und Makros je Preset wäre die Antwort ein Vielfaches gross.
    pub(crate) fn sequenzer_presets(&self, args: &Value) -> Value {
        let filter = match args.get("gruppe").filter(|g| !g.is_null()) {
            None => None,
            Some(Value::String(text)) => Some(text.to_lowercase()),
            Some(_) => return self.live_fehler("gruppe ist ein Text.", "ungueltig"),
        };
        let palette = match self.palette() {
            Ok(palette) => palette,
            Err(fehler) => return fehler,
        };
        let mut gruppen: BTreeMap<String, Vec<String>> = BTreeMap::new();
        for p in &palette {
            if filter
                .as_ref()
                .is_none_or(|f| p.gruppe.to_lowercase().contains(f.as_str()))
            {
                gruppen
                    .entry(bereinige(&p.gruppe, 30))
                    .or_default()
                    .push(bereinige(&p.id, 40));
            }
        }
        self.werkzeug_ok(
            "",
            None,
            "ok",
            json!({ "gruppen": gruppen, "gesamt": palette.len() }),
        )
    }

    pub(crate) fn sequenzer_klang(&self, args: &Value) -> Value {
        // Ist im Studio ein Stück offen, sind seine Spuren gemeint.
        let (args, spuren) = match self.klang_im_stueck(args) {
            Ok(beides) => beides,
            Err(absage) => return absage,
        };
        let args = &args;
        let bild = match self.leitung_bild() {
            Ok(bild) => bild,
            Err(fehler) => return fehler,
        };
        let plan = match plane_klang(args, &bild) {
            Ok(plan) => plan,
            Err(satz) => return self.live_fehler(&satz, "ungueltig"),
        };
        let (deck, adressiert) = match klang_adresse(args, &bild) {
            Ok(a) => a,
            Err(e) => return self.live_fehler(&e, "ungueltig"),
        };
        let mix = match crate::studio_mix::plane(args, stimmen_anzahl(&adressiert)) {
            Ok(mix) => mix,
            Err(satz) => return self.live_fehler(&satz, "ungueltig"),
        };
        // Die Palette, wenn ein Preset gewählt wird: Sie sagt, ob es existiert und
        // wie laut es von sich aus ist. Eine Abfrage - gestellt ist damit nichts.
        let palette = if plan.iter().any(|s| s.preset.is_some()) {
            match self.palette() {
                Ok(palette) => palette,
                Err(fehler) => return fehler,
            }
        } else {
            Vec::new()
        };
        let KlangFolge {
            mut befehle,
            erwartet,
            begrenzt,
        } = match klang_befehle(&plan, &palette) {
            Ok(folge) => folge,
            Err(satz) => return self.live_fehler(&satz, "ungueltig"),
        };
        befehle.extend(mix.befehle);
        if let Some(deck) = &deck {
            for befehl in &mut befehle {
                befehl.felder["seqDeck"] = json!(deck);
            }
        }
        let gesendet = match self.sende_folge(&befehle, 0, befehle.len()) {
            Ok(n) => n,
            Err(fehler) => return fehler,
        };
        let danach = self
            .leitung
            .warte(
                &|b| {
                    klang_adresse(args, b)
                        .is_ok_and(|(_, a)| klang_abweichungen(&a, &erwartet).is_empty())
                },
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
        let (_, danach) = match klang_adresse(args, &danach) {
            Ok(a) => a,
            Err(e) => return self.live_fehler(&e, "status_fehlt"),
        };
        let mut abweichend = klang_abweichungen(&danach, &erwartet);
        let am_stueck = !spuren.is_empty();
        let sicht = sequenzer_bild(&danach, None);
        let mut mehr = json!({ "gesendet": gesendet });
        let mut begrenzt = begrenzt;
        if am_stueck {
            mehr["quelle"] = json!("projekt");
            mehr["spuren"] = json!(mit_klang(spuren, &sicht));
            begrenzt = nach_nummer(begrenzt);
            abweichend = saetze_nach_nummer(abweichend);
        } else {
            mehr["sequenzer"] = sicht;
        }
        if let Some(objekt) = mehr.as_object_mut() {
            let mut parameter: Map<String, Value> = plan
                .iter()
                .filter(|k| !k.parameter.is_empty())
                .map(|k| {
                    let werte = KLANG_PARAMETER
                        .iter()
                        .enumerate()
                        .filter_map(|(i, (name, _, _))| {
                            danach
                                .status
                                .pointer(&format!("/sequenzer/klangWerte/{}/{i}", k.stimme))
                                .cloned()
                                .map(|v| (name.to_string(), v))
                        })
                        .collect::<Map<String, Value>>();
                    (stimme_name(k.stimme), Value::Object(werte))
                })
                .collect();
            if am_stueck {
                parameter = nach_nummer(parameter);
            }
            if !parameter.is_empty() {
                objekt.insert("parameter".into(), Value::Object(parameter));
            }
            if let Some(deck) = deck {
                objekt.insert("seqDeck".into(), json!(deck));
            }
            if !mix.gestellt.is_empty() {
                objekt.insert(
                    "mix".into(),
                    json!({"gestellt": mix.gestellt, "gesichert": false,
                        "satz": "Angenommen und live; das Projekt trägt es noch nicht (sequenzer_projekt felderAendern, Feld mix)."}),
                );
            }
            if !begrenzt.is_empty() {
                objekt.insert("begrenzt".into(), Value::Object(begrenzt));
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

    #[test]
    fn sample_feinstimmung_hat_einen_eigenen_befehl_und_prueft_den_echten_kanalspiegel() {
        let mut bild = crate::testhilfe::bild_mit(2);
        let plan =
            plane_klang(&json!({"stimmen":{"bass":{"sampleTonhoehe":-0.37}}}), &bild).unwrap();
        let folge = klang_befehle(&plan, &[]).unwrap();
        assert_eq!(folge.befehle[0].typ, "seqClipTonhoehe");
        assert_eq!(
            folge.befehle[0].felder,
            json!({"stimme":"bass","halbtoene":-0.37})
        );
        assert!(!klang_abweichungen(&bild, &folge.erwartet).is_empty());
        bild.status["sequenzer"]["kanalzug"] = json!({"seqClipTonhoehe":[0,0,0,-0.37]});
        assert!(klang_abweichungen(&bild, &folge.erwartet).is_empty());
        assert!(plane_klang(&json!({"stimmen":{"bass":{"sampleTonhoehe":25}}}), &bild).is_err());
    }
    use crate::testhilfe::{
        PUPPEN_PRESETS, Puppenleitung, alle_rechte, bild_mit, dienst_mit_leitung, rechte_ohne,
        rufe, rufe_text,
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

    fn gestellt(leitung: &Puppenleitung) -> Vec<(String, Value)> {
        leitung
            .gesendet()
            .into_iter()
            .filter(|(typ, _)| typ != "seqPresets")
            .collect()
    }

    /// Der höchste Stimmenpegel in dB, den ein gesendeter Befehl stellt:
    /// `seqStimmeGain` unmittelbar, `seqPreset` über sein Makro oder, ohne
    /// Makros, über den Pegel des Presets (so rechnet die Engine).
    fn hoechster_pegel(leitung: &Puppenleitung) -> Option<f64> {
        leitung
            .gesendet()
            .iter()
            .filter_map(|(typ, f)| match typ.as_str() {
                "seqStimmeGain" => f["gainDb"].as_f64(),
                "seqPreset" => match f["makros"][MAKRO_AUSGANGSPEGEL].as_f64() {
                    Some(makro) => Some(makro_pegel_db(makro)),
                    None => PUPPEN_PRESETS
                        .iter()
                        .find(|p| Some(p.0) == f["preset"].as_str())
                        .map(|p| p.5),
                },
                _ => None,
            })
            .reduce(f64::max)
    }

    // ── reine Rechnung ────────────────────────────────────────────────────

    #[test]
    fn mcp_seq_klang_das_makro_ausgangspegel_endet_knapp_unter_null_db() {
        let grenze = makro_ausgang_max();
        assert_eq!(grenze, 0.8333);
        let db = makro_pegel_db(grenze);
        assert!(db <= PEGEL_MAX_DB, "{db}");
        assert!(db > -0.01, "und nicht hörbar darunter: {db}");
        // Als f32, wie die Engine das Makro liest, bleibt es darunter.
        assert!(-30.0f32 + (grenze as f32) * 36.0 <= 0.0);
        // Kontrolle: Eine Stufe höher läge über 0 dB.
        assert!(makro_pegel_db(grenze + 0.0001) > PEGEL_MAX_DB);
        assert_eq!(makro_pegel_db(0.0), -30.0);
        assert_eq!(makro_pegel_db(1.0), 6.0);
    }

    #[test]
    fn mcp_seq_klang_ein_preset_ueber_null_db_geht_mit_begrenztem_makro() {
        let preset = |pegel_db: f64, ausgang: f64| PresetInfo {
            id: "x".into(),
            name: String::new(),
            gruppe: "g".into(),
            klang: "lead".into(),
            makros: [0.3, 0.5, 0.4, 0.6, ausgang],
            pegel_db,
            frueher: Vec::new(),
        };
        // Bei 0 dB und darunter geht das Preset, wie es ist.
        assert_eq!(makros_fuer(&preset(-5.75, 0.6736)), None);
        assert_eq!(makros_fuer(&preset(0.0, 0.8333)), None);
        // Darüber: seine eigenen Makros, der Ausgangspegel begrenzt.
        assert_eq!(
            makros_fuer(&preset(4.4, 0.9556)),
            Some([0.3, 0.5, 0.4, 0.6, 0.8333])
        );
        assert_eq!(
            makros_fuer(&preset(0.84, 0.8567)),
            Some([0.3, 0.5, 0.4, 0.6, 0.8333])
        );
    }

    /// Die frühere steht nur hier.
    #[test]
    fn mcp_seq_klang_eine_fruehere_kennung_geht_als_die_heutige_hinaus() {
        // Derselbe Fingerabdruck wie in der Engine (`presets::FRUEHERE_IDS`, 0x2E07_A964).
        assert_eq!(fingerabdruck("reese-breit"), "2e07a964");
        let ereignis = json!({"presets": [{"id": "schwebung-breit", "gruppe": "Bass · Schwebung",
            "klang": "pad", "makros": [0.4, 0.5, 0.75, 0.5, 0.8], "ausgangspegelDb": -2.0,
            "frueher": ["2e07a964"]}]});
        let palette = palette_lesen(&ereignis).expect("lesbar");
        assert!(palette[0].heisst("schwebung-breit") && palette[0].heisst("reese-breit"));
        let bild = bild_mit(2);
        let plan = plane_klang(&json!({"stimmen":{"bass":{"preset":"reese-breit"}}}), &bild)
            .expect("plan");
        let folge = klang_befehle(&plan, &palette).expect("folge");
        assert_eq!(folge.befehle[0].typ, "seqPreset");
        assert_eq!(folge.befehle[0].felder["preset"], "schwebung-breit");
        // Kontrolle: Ein anderer Name bleibt eine Absage, und ohne `frueher` gilt nur die heutige.
        assert!(!palette[0].heisst("reese-eng"));
        let plan =
            plane_klang(&json!({"stimmen":{"bass":{"preset":"reese-eng"}}}), &bild).expect("plan");
        assert!(klang_befehle(&plan, &palette).is_err());
        let ohne = palette_lesen(
            &json!({"presets": [{"id": "kick-hart", "gruppe": "g", "klang": "kick",
            "makros": [0.0, 0.5, 0.0, 0.0, 0.8], "ausgangspegelDb": -1.0}]}),
        )
        .expect("lesbar");
        assert!(ohne[0].frueher.is_empty() && !ohne[0].heisst("reese-breit"));
    }

    #[test]
    fn mcp_seq_klang_eigene_makros_gehen_vollstaendig_an_die_deckadresse() {
        let mut bild = bild_mit(2);
        let global = bild.status["sequenzer"].clone();
        bild.status["decks"][1]["sequenzer"] = global.clone();
        let (dienst, leitung) = mit(bild);
        leitung.wirkt(move |typ, f, bild| {
            if typ != "seqPresets" && f["seqDeck"] == "b" {
                if typ == "seqVoiceSend" {
                    bild.status["decks"][1]["sequenzer"]["kanalzug"]["seqStimmeSend"] =
                        bild.status["sequenzer"]["kanalzug"]["seqStimmeSend"].clone();
                } else {
                    bild.status["decks"][1]["sequenzer"] = bild.status["sequenzer"].clone();
                }
                bild.status["sequenzer"] = global.clone();
            }
        });
        let makros = json!([0.12, 0.72, 0.23, 0.9, 0.5]);
        let (z, fehler) = rufe(
            &dienst,
            "sequenzer_klang",
            json!({"seqDeck":"b","stimmen":{"bass":{"preset":"bass-rund","makros":makros,"send":0.3}}}),
        );
        assert!(!fehler, "{z}");
        let gesetzt = gestellt(&leitung);
        assert_eq!(gesetzt.len(), 2);
        assert!(gesetzt.iter().all(|(_, f)| f["seqDeck"] == "b"));
        assert_eq!(gesetzt[0].1["makros"], makros);
        assert_eq!(z["seqDeck"], "b");
        assert_eq!(z["sequenzer"]["stimmen"][3]["pegelDb"], -12.0);
        assert!(z.get("abweichungen").is_none(), "{z}");
        let bild = crate::ws::Leitung::bild(&*leitung).unwrap();
        assert!(bild.status["sequenzer"]["presets"][3].is_null());
        assert_eq!(
            bild.status["decks"][1]["sequenzer"]["presets"][3],
            "bass-rund"
        );
    }

    #[test]
    fn mcp_seq_klang_ungueltige_makros_und_decks_senden_nichts() {
        let (dienst, leitung) = mit(bild_mit(2));
        for args in [
            json!({"stimmen":{"bass":{"makros":[0.1,0.2,0.3,0.4,0.5]}}}),
            json!({"stimmen":{"bass":{"preset":"bass-rund","makros":[0.1,0.2]}}}),
            json!({"stimmen":{"bass":{"preset":"bass-rund","makros":[0.1,0.2,0.3,0.4,0.8334]}}}),
            json!({"stimmen":{"bass":{"preset":"bass-rund","makros":[-0.1,0.2,0.3,0.4,0.5]}}}),
            json!({"stimmen":{"bass":{"preset":"bass-rund","makros":["x",0.2,0.3,0.4,0.5]}}}),
            json!({"seqDeck":"q","stimmen":{"bass":{"pegelDb":-12}}}),
            json!({"seqDeck":"p","stimmen":{"bass":{"pegelDb":-12}}}),
            json!({"seqDeck":"b","stimmen":{"bass":{"pegelDb":-12}}}),
            json!({"stimmen":{"bass":{"parameter":{"druck":1.1}}}}),
            json!({"stimmen":{"bass":{"parameter":{"dauer":0.1}}}}),
            json!({"stimmen":{"bass":{"parameter":{"stimmen":4}}}}),
            json!({"stimmen":{"bass":{"parameter":{"verhaeltnis":1.5}}}}),
            json!({"stimmen":{"bass":{"parameter":{"fremd":0.5}}}}),
            json!({"stimmen":{"bass":{"parameter":{}}}}),
        ] {
            let (z, fehler) = rufe(&dienst, "sequenzer_klang", args.clone());
            assert!(fehler, "{args}: {z}");
        }
        assert!(leitung.gesendet().is_empty());
    }

    #[test]
    fn mcp_seq_klang_native_parameter_gehen_nach_preset_und_statusabweichungen_werden_gemeldet() {
        let mut bild = bild_mit(2);
        bild.status["sequenzer"]["klangWerte"] = json!(vec![vec![0.0; 16]; 4]);
        let (dienst, leitung) = mit(bild);
        leitung.wirkt(|typ, f, bild| {
            if typ == "seqKlangParam" {
                let index = KLANG_PARAMETER
                    .iter()
                    .position(|p| Some(p.0) == f["param"].as_str())
                    .unwrap();
                bild.status["sequenzer"]["klangWerte"][3][index] = f["wert"].clone();
                bild.status["sequenzer"]["presets"][3] = Value::Null;
            }
        });
        let args = json!({"stimmen":{"bass":{"preset":"bass-rund","parameter":{"dauer":2.5,"druck":0.7}}}});
        let (z, e) = rufe(&dienst, "sequenzer_klang", args.clone());
        assert!(!e, "{z}");
        let gesetzt = gestellt(&leitung);
        assert_eq!(
            gesetzt.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>(),
            ["seqPreset", "seqKlangParam", "seqKlangParam"]
        );
        assert_eq!(z["parameter"]["bass"]["dauer"], 2.5);
        assert_eq!(z["parameter"]["bass"]["druck"], 0.7);
        assert!(z.get("abweichungen").is_none(), "{z}");
        leitung.wirkt(|_, _, bild| {
            bild.status["sequenzer"]["klangWerte"][3][15] = json!(0.0);
            bild.status["sequenzer"]["presets"][3] = Value::Null;
        });
        let (z, e) = rufe(&dienst, "sequenzer_klang", args);
        assert!(!e, "{z}");
        assert!(
            z["abweichungen"]
                .as_array()
                .unwrap()
                .iter()
                .any(|v| v.as_str().is_some_and(|s| s.contains("druck gewünscht"))),
            "{z}"
        );
    }

    // ── das Werkzeug ──────────────────────────────────────────────────────

    #[test]
    fn mcp_seq_klang_braucht_spielen_und_fragt_dann_nicht_einmal_die_palette() {
        let args = json!({ "stimmen": { "kick": { "preset": "kick-hart" } } });
        let (dienst, leitung) = mit_rechten(bild_mit(2), rechte_ohne(Recht::Spielen));
        let (z, fehler) = rufe(&dienst, "sequenzer_klang", args.clone());
        assert!(fehler, "{z}");
        assert_eq!(status_von(&z), "recht_fehlt");
        assert_eq!(z["recht"], "spielen");
        assert!(
            leitung.gesendet().is_empty(),
            "ohne das Recht geht nichts hinaus"
        );
        // Kontrolle: mit dem Recht geht derselbe Ruf durch.
        let (dienst, leitung) = mit(bild_mit(2));
        let (z, fehler) = rufe(&dienst, "sequenzer_klang", args);
        assert!(!fehler, "{z}");
        assert_eq!(
            leitung.gesendet(),
            [
                ("seqPresets".to_string(), json!({})),
                (
                    "seqPreset".to_string(),
                    json!({ "stimme": "kick", "preset": "kick-hart" })
                ),
            ]
        );
        let kick = &z["sequenzer"]["stimmen"][0];
        assert_eq!(kick["preset"], "kick-hart");
        assert_eq!(kick["klang"], "kick");
        assert_eq!(kick["pegelDb"], -5.8, "das Preset bringt seinen Pegel mit");
        assert!(z.get("abweichungen").is_none(), "{z}");
        assert!(z.get("begrenzt").is_none(), "{z}");
    }

    #[test]
    fn mcp_seq_klang_kein_weg_hebt_eine_stimme_ueber_null_db() {
        // Weg 1: pegelDb. Die Engine nähme bis +6.
        let (dienst, leitung) = mit(bild_mit(2));
        for db in [0.1, 3.0, 6.0, 12.0] {
            let args = json!({ "stimmen": {
                "kick": { "pegelDb": -3.0 }, "bass": { "pegelDb": db }
            } });
            let (z, fehler) = rufe(&dienst, "sequenzer_klang", args.clone());
            assert!(fehler, "{db}");
            assert_eq!(status_von(&z), "ungueltig", "{db}: {z}");
            let text = rufe_text(&dienst, "sequenzer_klang", args);
            assert!(
                text.contains("höchstens 0 dB") && text.contains("Gesendet wurde nichts"),
                "{text}"
            );
        }
        // Und nach unten der Anschlag der Engine.
        let (z, fehler) = rufe(
            &dienst,
            "sequenzer_klang",
            json!({ "stimmen": { "kick": { "pegelDb": -60.1 } } }),
        );
        assert!(fehler && status_von(&z) == "ungueltig", "{z}");
        assert!(
            leitung.gesendet().is_empty(),
            "auch die gültige Kick desselben Rufs ging nicht hinaus"
        );

        // Weg 2: ein Preset, das von sich aus über 0 dB liegt (stab-hell, +4,4).
        let (z, fehler) = rufe(
            &dienst,
            "sequenzer_klang",
            json!({ "stimmen": { "bass": { "preset": "stab-hell" } } }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(
            gestellt(&leitung),
            [(
                "seqPreset".to_string(),
                json!({ "stimme": "bass", "preset": "stab-hell",
                        "makros": [0.3, 0.5, 0.4, 0.6, 0.8333] })
            )],
            "ein Befehl, mit den Makros des Presets und begrenztem Ausgangspegel"
        );
        assert!(
            z["begrenzt"]["bass"]
                .as_str()
                .is_some_and(|s| s.contains("4.4 dB")),
            "{z}"
        );
        assert_eq!(z["sequenzer"]["stimmen"][3]["preset"], "stab-hell");
        assert!(z.get("abweichungen").is_none(), "{z}");
        let hoechster = hoechster_pegel(&leitung).expect("ein Pegel wurde gestellt");
        assert!(hoechster <= PEGEL_MAX_DB, "{hoechster}");

        // Kontrolle: Genau an den Grenzen geht es durch, und der Melder kann anschlagen.
        let (z, fehler) = rufe(
            &dienst,
            "sequenzer_klang",
            json!({ "stimmen": { "kick": { "pegelDb": 0 }, "snare": { "pegelDb": -60 } } }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(
            gestellt(&leitung)[1..],
            [
                (
                    "seqStimmeGain".to_string(),
                    json!({ "stimme": "kick", "gainDb": 0.0 })
                ),
                (
                    "seqStimmeGain".to_string(),
                    json!({ "stimme": "snare", "gainDb": -60.0 })
                ),
            ]
        );
        assert_eq!(z["sequenzer"]["stimmen"][1]["stumm"], true);
        assert_eq!(hoechster_pegel(&leitung), Some(0.0));
        // Der Melder selbst: Dasselbe Preset ohne Makros läge bei +4,4 dB.
        let roh = Puppenleitung::neu(bild_mit(2));
        let _ = crate::ws::Leitung::befehl(
            &roh,
            "seqPreset",
            json!({ "stimme": "bass", "preset": "stab-hell" }),
            &["ok"],
            std::time::Duration::from_secs(1),
        );
        assert_eq!(hoechster_pegel(&roh), Some(4.4));
    }

    #[test]
    fn mcp_seq_klang_stumm_zieht_auf_minus_sechzig_und_der_send_bleibt_im_bereich() {
        let (dienst, leitung) = mit(bild_mit(2));
        for args in [
            json!({ "stimmen": { "hihat": { "send": 1.01 } } }),
            json!({ "stimmen": { "hihat": { "send": -0.1 } } }),
            json!({ "stimmen": { "hihat": { "send": "viel" } } }),
            json!({ "stimmen": { "hihat": { "stumm": true, "pegelDb": -6 } } }),
            // Die Engine kennt keinen Stummschalter: Zurück geht es nur mit einem Wert.
            json!({ "stimmen": { "hihat": { "stumm": false } } }),
            json!({ "stimmen": { "hihat": { "stumm": "ja" } } }),
            json!({ "stimmen": { "hihat": {} } }),
            json!({ "stimmen": { "hihat": { "makros": { "drive": 1 } } } }),
            json!({ "stimmen": { "hihat": { "preset": 7 } } }),
            json!({ "stimmen": { "5": { "send": 0.2 } } }),
            json!({ "stimmen": { "0": { "send": 0.2 } } }),
            json!({ "stimmen": { "hihat": { "send": 0.2 }, "3": { "send": 0.3 } } }),
            json!({ "stimmen": {} }),
            json!({ "stimmen": [] }),
            json!({ "stimmenAnzahl": 8 }),
            json!({}),
        ] {
            let (z, fehler) = rufe(&dienst, "sequenzer_klang", args.clone());
            assert!(fehler, "{args}");
            assert_eq!(status_von(&z), "ungueltig", "{args}: {z}");
        }
        assert!(leitung.gesendet().is_empty(), "nichts davon ging hinaus");

        // Kontrolle: stumm, und der Send an beiden Enden.
        let (z, fehler) = rufe(
            &dienst,
            "sequenzer_klang",
            json!({ "stimmen": {
                "hihat": { "stumm": true, "send": 1 },
                "bass": { "send": 0, "pegelDb": -6.5 }
            } }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(
            leitung.gesendet(),
            [
                (
                    "seqStimmeGain".to_string(),
                    json!({ "stimme": "hihat", "gainDb": -60.0 })
                ),
                (
                    "seqVoiceSend".to_string(),
                    json!({ "stimme": "hihat", "send": 1.0 })
                ),
                (
                    "seqStimmeGain".to_string(),
                    json!({ "stimme": "bass", "gainDb": -6.5 })
                ),
                (
                    "seqVoiceSend".to_string(),
                    json!({ "stimme": "bass", "send": 0.0 })
                ),
            ]
        );
        let stimmen = &z["sequenzer"]["stimmen"];
        assert_eq!(stimmen[2]["stumm"], true);
        assert_eq!(stimmen[2]["pegelDb"], -60.0);
        assert_eq!(stimmen[2]["send"], 1.0);
        assert_eq!(stimmen[3]["pegelDb"], -6.5);
        assert!(stimmen[3].get("stumm").is_none());
        assert!(z.get("abweichungen").is_none(), "{z}");
    }

    #[test]
    fn mcp_seq_klang_ein_unbekanntes_preset_stellt_nichts_und_die_folge_ist_fest() {
        let (dienst, leitung) = mit(bild_mit(2));
        // Die Kick wäre gültig: Sie geht trotzdem nicht hinaus.
        let args = json!({ "stimmen": {
            "kick": { "preset": "kick-hart" }, "snare": { "preset": "snare-aus-gold" }
        } });
        let (z, fehler) = rufe(&dienst, "sequenzer_klang", args.clone());
        assert!(fehler, "{z}");
        assert_eq!(status_von(&z), "ungueltig");
        assert!(rufe_text(&dienst, "sequenzer_klang", args).contains("snare-aus-gold"));
        assert!(
            gestellt(&leitung).is_empty(),
            "gefragt wurde nur die Palette"
        );

        // Preset, dann der eigene Pegel, dann der Send - je Stimme, Stimmen aufsteigend.
        let (z, fehler) = rufe(
            &dienst,
            "sequenzer_klang",
            json!({ "stimmen": {
                "bass": { "preset": "bass-rund", "pegelDb": -9, "send": 0.25 },
                "kick": { "preset": "kick-kurz", "stumm": false }
            } }),
        );
        assert!(!fehler, "{z}");
        let arten: Vec<String> = gestellt(&leitung).into_iter().map(|(t, _)| t).collect();
        assert_eq!(
            arten,
            ["seqPreset", "seqPreset", "seqStimmeGain", "seqVoiceSend"]
        );
        assert_eq!(gestellt(&leitung)[0].1["stimme"], "kick");
        assert_eq!(z["gesendet"], 4);
        assert_eq!(z["sequenzer"]["stimmen"][0]["pegelDb"], -5.6);
        assert_eq!(z["sequenzer"]["stimmen"][3]["pegelDb"], -9.0);
        assert!(z.get("abweichungen").is_none(), "{z}");
    }

    #[test]
    fn mcp_seq_klang_nennt_abweichungen_wenn_der_bericht_anderes_zeigt() {
        let (dienst, leitung) = mit(bild_mit(2));
        // Die Engine nimmt an, der Bericht zeigt aber weder Preset noch Pegel noch Send.
        leitung.wirkt(|typ, _, bild| {
            if typ.starts_with("seq") {
                let s = &mut bild.status["sequenzer"];
                s["presets"][0] = Value::Null;
                s["kanalzug"]["seqStimmeGainDb"][0] = json!(0.0);
                s["kanalzug"]["seqStimmeSend"][0] = json!(0.0);
            }
        });
        let (z, fehler) = rufe(
            &dienst,
            "sequenzer_klang",
            json!({ "stimmen": { "kick": { "preset": "kick-hart", "send": 0.5 } } }),
        );
        assert!(!fehler, "{z}");
        let abweichungen = z["abweichungen"].as_array().expect("Abweichungen");
        assert_eq!(abweichungen.len(), 3, "{z}");
        assert!(
            abweichungen[0]
                .as_str()
                .unwrap()
                .contains("Preset gewünscht kick-hart")
        );
        assert!(
            abweichungen[1]
                .as_str()
                .unwrap()
                .contains("Pegel gewünscht -5.75 dB")
        );
        assert!(
            abweichungen[2]
                .as_str()
                .unwrap()
                .contains("Send gewünscht 0.5")
        );
    }

    #[test]
    fn mcp_seq_lesen_presets_nennt_die_kennungen_nach_gruppen() {
        let (dienst, leitung) = mit_rechten(bild_mit(2), Rechte::vorgabe());
        let (z, fehler) = rufe(&dienst, "sequenzer_lesen", json!({ "bereich": "presets" }));
        assert!(!fehler, "{z}");
        assert_eq!(z["gesamt"], PUPPEN_PRESETS.len());
        assert_eq!(
            z["gruppen"]["Drums · Kick"],
            json!(["kick-hart", "kick-kurz"])
        );
        assert_eq!(z["gruppen"]["Bass"], json!(["bass-rund"]));
        assert_eq!(z["gruppen"].as_object().map(Map::len), Some(5));
        // Die Gruppe filtert, ohne Gross und Klein zu unterscheiden.
        let (z, fehler) = rufe(
            &dienst,
            "sequenzer_lesen",
            json!({ "bereich": "presets", "gruppe": "drums" }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(z["gruppen"].as_object().map(Map::len), Some(3));
        assert_eq!(
            z["gesamt"],
            PUPPEN_PRESETS.len(),
            "gesamt zählt die ganze Palette"
        );
        let (z, fehler) = rufe(
            &dienst,
            "sequenzer_lesen",
            json!({ "bereich": "presets", "gruppe": 3 }),
        );
        assert!(fehler && status_von(&z) == "ungueltig", "{z}");
        assert!(gestellt(&leitung).is_empty());
        // Eine Palette, die nicht lesbar ist, ist eine Absage und kein leeres Bild.
        leitung.antwortet("seqPresets", json!({ "type": "presets", "id": 1 }));
        let (z, fehler) = rufe(&dienst, "sequenzer_lesen", json!({ "bereich": "presets" }));
        assert!(fehler && status_von(&z) == "abgelehnt", "{z}");
    }
}
