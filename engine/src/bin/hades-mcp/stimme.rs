//! `schnitt_material` mit `aktion: stimme`: Gesang auf Tonart und Harmonien bringen und einzelne Silben auf andere Töne ziehen.
//!
//! Gerechnet wird in der Engine (`/stimme-formen`), auf denselben Wegen wie im Stimmfenster. Heraus kommt eine neue Datei, das
//! Original bleibt.
//!
//! Der Agent nennt Silben, wie er sie sieht, mit ihrer Nummer aus der letzten Antwort oder einer Sekunde. Die Engine kennt nur Züge
//! über ein Stück Zeit; darum liest dieser Weg die Aufnahme erst und setzt die Züge auf die Grenzen, die sie selbst nennt.

use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::beatgeraet::tonname;
use crate::http::url_kodieren;
use crate::live::zahl_arg;
use crate::untersuchen::Lauf;
use crate::zustand::{bereinige, runde};
use crate::{Dienst, fehler_satz, text_von};

/// So viele Silben nennt eine Antwort.
const SILBEN_MAX: usize = 100;
/// Weiter trägt die Engine eine Silbe nicht (`HALBTOENE_MAX` in `analyze/stimme/zug.rs`), und mehr Züge nimmt sie nicht.
const HALBTOENE_MAX: f64 = 24.0;
const ZUEGE_MAX: usize = 512;
/// Die Engine führt genau so viele Harmoniestimmen.
const HARMONIEN: usize = 4;
/// So weit neben einer Silbe zählt eine Sekunde noch zu ihr.
const NAH_S: f64 = 0.15;
/// So oft fragt der Job nach.
const TAKT: Duration = Duration::from_millis(80);

const SKALEN: [&str; 7] = [
    "moll",
    "dur",
    "harmonisch",
    "phrygisch",
    "dorisch",
    "pentatonik",
    "chromatisch",
];
/// Die Werkseinstellungen der Engine (`analyze/stimme/presets.rs`).
const PRESETS: [&str; 16] = [
    "fein",
    "eisern",
    "breit",
    "sirenen",
    "kobold",
    "titan",
    "ungeheuer",
    "automat",
    "orgelwort",
    "fluestern",
    "hacker",
    "anlauf",
    "vorbeiflug",
    "sog",
    "fernruf",
    "funkspruch",
];
/// Ein bloßes B fehlt: Hier hieße es Ais, anderswo H.
const KLASSEN: [(&str, u8); 26] = [
    ("c", 0),
    ("cis", 1),
    ("c#", 1),
    ("des", 1),
    ("db", 1),
    ("d", 2),
    ("dis", 3),
    ("d#", 3),
    ("es", 3),
    ("eb", 3),
    ("e", 4),
    ("f", 5),
    ("fis", 6),
    ("f#", 6),
    ("ges", 6),
    ("gb", 6),
    ("g", 7),
    ("gis", 8),
    ("g#", 8),
    ("as", 8),
    ("ab", 8),
    ("a", 9),
    ("ais", 10),
    ("a#", 10),
    ("bb", 10),
    ("h", 11),
];
const TON_SATZ: &str =
    "Töne heißen C, Cis, D, Dis, E, F, Fis, G, Gis, A, Ais, H; ein bloßes B ist zweideutig";

/// Die Felder dieser Aktion im Schema von `schnitt_material`.
pub(crate) fn felder() -> Value {
    json!({
        "aufnahme": { "type": "string", "description": "stimme: statt pfad die datei aus aufnahmen_finden oder letzte." },
        "nurLesen": {
            "type": "boolean",
            "description": "stimme: keine Datei schreiben, nur die Silben nennen: nr, beiS, dauerS und den gesungenen Ton."
        },
        "silben": {
            "type": "array", "maxItems": ZUEGE_MAX,
            "description": "stimme: einzelne Silben setzen, die übrigen bleiben. nr aus der letzten Antwort oder beiS (Sekunde in \
                            dieser Datei), dazu ton (Gis3, nur Gis für das nächste, oder eine MIDI-Zahl), um (Halbtöne gegen den Ton, auf dem sie jetzt steht) oder \
                            zurueck (wieder ohne die Hand).",
            "items": {
                "type": "object", "additionalProperties": false,
                "properties": {
                    "nr": { "type": "integer", "minimum": 1 },
                    "beiS": { "type": "number", "minimum": 0 },
                    "ton": { "type": ["string", "number"] },
                    "um": { "type": "number", "minimum": -HALBTOENE_MAX, "maximum": HALBTOENE_MAX },
                    "zurueck": { "type": "boolean" }
                }
            }
        },
        "grundton": { "type": "string", "description": "stimme: C, Cis … H. Ohne Angabe hört die Engine ihn heraus." },
        "skala": { "type": "string", "enum": SKALEN, "description": "stimme: dazu die Leiter. Auf sie zieht erst werte.tonfang oder ein preset." },
        "preset": {
            "type": "string", "enum": PRESETS,
            "description": "stimme: fein zieht sanft auf den Ton, eisern springt; breit doppelt, sirenen singt fünfstimmig; kobold, \
                            titan, ungeheuer ändern die Kehle; automat, orgelwort (ein Akkord je Takt), fluestern; hacker, anlauf \
                            stottern im Takt; vorbeiflug, sog, fernruf, funkspruch. Silben und Tonart bleiben."
        },
        "werte": {
            "type": "object",
            "description": "stimme: einzelne Regler. tonfang 0 bis 1 (auf die Leiter), tonhoehe ±24 und kehle ±12 Halbtöne, vibrato 0 \
                            bis 2, dopplung 0 bis 1, harmonien (bis zu vier {stufen, pegelDb}: Leiterschritte, 2 Terz darüber, 4 \
                            Quinte, -3 Quarte darunter, 7 Oktave), breite, waerme, rauheit, zischbremse 0 bis 1, hoehen ±1, \
                            atemDb, pegelDb, mischung; bpm für alles im Takt."
        }
    })
}

/// Welche Silbe, und wohin mit ihr.
#[derive(Clone, Debug, PartialEq)]
struct Griff {
    wo: Wo,
    ziel: Ziel,
}

#[derive(Clone, Debug, PartialEq)]
enum Wo {
    Nummer(usize),
    BeiS(f64),
}

#[derive(Clone, Debug, PartialEq)]
enum Ziel {
    Ton(f64),
    /// Nur der Name, „aufs E“: der nächste Ton, der so heißt.
    Name(u8),
    Um(f64),
    Zurueck,
}

/// Was der Agent will, geprüft, bevor etwas hinausgeht.
#[derive(Debug, Default, PartialEq)]
struct Wunsch {
    von_s: f64,
    bis_s: Option<f64>,
    nur_lesen: bool,
    preset: Option<String>,
    griffe: Vec<Griff>,
    /// Was an der Einstellung überschrieben wird, unter den Namen der Engine.
    werte: Map<String, Value>,
}

fn klasse(name: &str) -> Option<u8> {
    let klein = name.trim().to_lowercase();
    KLASSEN.iter().find(|k| k.0 == klein).map(|k| k.1)
}

/// „Gis3“, nur „Gis“ oder eine MIDI-Zahl.
fn ton_aus(wert: &Value) -> Result<Ziel, String> {
    if let Some(zahl) = wert.as_f64() {
        return Ok(Ziel::Ton(zahl));
    }
    let text = wert.as_str().unwrap_or_default().trim();
    if let Some(klasse) = klasse(text) {
        return Ok(Ziel::Name(klasse));
    }
    let teilung = text.find(|c: char| c.is_ascii_digit() || c == '-');
    teilung
        .map(|i| text.split_at(i))
        .and_then(|(name, oktave)| Some((klasse(name)?, oktave.parse::<i32>().ok()?)))
        .filter(|(_, oktave)| (-1..=9).contains(oktave))
        .map(|(klasse, oktave)| Ziel::Ton(f64::from((oktave + 1) * 12 + i32::from(klasse))))
        .ok_or_else(|| format!("{text:?} ist kein Ton, etwa Gis3 oder Gis. {TON_SATZ}."))
}

/// Der Ton dieses Namens, der `bei` am nächsten liegt; auf halbem Weg der obere.
fn naechster(klasse: u8, bei: f64) -> f64 {
    let klasse = f64::from(klasse);
    klasse + 12.0 * ((bei - klasse) / 12.0).round()
}

fn griff(silbe: &Value) -> Result<Griff, String> {
    let hat = |feld: &str| silbe.get(feld).is_some_and(|w| !w.is_null());
    let wo = match (silbe["nr"].as_u64(), zahl_arg(silbe, "beiS")?) {
        (Some(nr), None) if nr > 0 => Wo::Nummer(usize::try_from(nr).unwrap_or(usize::MAX)),
        (None, Some(s)) if s >= 0.0 && !hat("nr") => Wo::BeiS(s),
        _ => return Err("Jede Silbe braucht nr (ab 1) oder beiS, genau eines.".into()),
    };
    let ziel = match (hat("ton"), zahl_arg(silbe, "um")?, silbe["zurueck"] == true) {
        (true, None, false) => ton_aus(&silbe["ton"])?,
        (false, Some(um), false) if um.abs() <= HALBTOENE_MAX => Ziel::Um(um),
        (false, None, true) => Ziel::Zurueck,
        _ => {
            return Err(
                "Jede Silbe braucht ton, um (höchstens ±24) oder zurueck, genau eines.".into(),
            );
        }
    };
    Ok(Griff { wo, ziel })
}

impl Wunsch {
    fn aus(args: &Value) -> Result<Self, String> {
        let von_s = zahl_arg(args, "vonS")?.unwrap_or(0.0);
        let bis_s = zahl_arg(args, "bisS")?;
        if von_s < 0.0 || bis_s.is_some_and(|b| b <= von_s) {
            return Err("vonS darf nicht negativ sein, und bisS muss dahinter liegen.".into());
        }
        let mut werte = match args.get("werte") {
            None | Some(Value::Null) => Map::new(),
            Some(Value::Object(o)) => o.clone(),
            Some(_) => return Err("werte ist ein Objekt aus Reglern.".into()),
        };
        if let Some(harmonien) = werte.get_mut("harmonien") {
            let Some(liste) = harmonien
                .as_array_mut()
                .filter(|liste| liste.len() <= HARMONIEN)
            else {
                return Err(
                    "harmonien ist eine Liste aus höchstens vier {stufen, pegelDb}.".into(),
                );
            };
            liste.resize(HARMONIEN, json!({ "stufen": 0 }));
        }
        if let Some(wert) = args.get("grundton").filter(|w| !w.is_null()) {
            let klasse = wert
                .as_str()
                .and_then(klasse)
                .ok_or_else(|| format!("{wert} ist kein Grundton. {TON_SATZ}."))?;
            werte.insert("grundton".into(), json!(klasse));
        }
        if let Some(skala) = text_von(args, "skala") {
            if !SKALEN.contains(&skala.as_str()) {
                return Err(format!("skala ist {}.", SKALEN.join(", ")));
            }
            werte.insert("skala".into(), json!(skala));
        }
        let preset = text_von(args, "preset");
        if preset
            .as_ref()
            .is_some_and(|p| !PRESETS.contains(&p.as_str()))
        {
            return Err(format!("preset ist {}.", PRESETS.join(", ")));
        }
        let griffe = match args.get("silben") {
            None | Some(Value::Null) => Vec::new(),
            Some(Value::Array(liste)) => liste.iter().map(griff).collect::<Result<_, _>>()?,
            Some(_) => return Err("silben ist eine Liste.".into()),
        };
        Ok(Self {
            von_s,
            bis_s,
            nur_lesen: args["nurLesen"] == true,
            preset,
            griffe,
            werte,
        })
    }
}

/// Eine gesungene Silbe, wie die Engine sie nennt, in Sekunden ab dem Bereich.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Silbe {
    von_s: f64,
    bis_s: f64,
    /// MIDI mit Bruchteil.
    ton: f64,
    /// Der Ton danach, an der fertigen Stimme gemessen. Beim bloßen Lesen und wo keiner klingt, fehlt er.
    klingt: Option<f64>,
}

/// Der Ton, der in der Mitte der Silbe klingt: der Median der Linie über ihre mittleren drei Fünftel.
fn klingt(linie: &Value, von_s: f64, bis_s: f64) -> Option<f64> {
    let schritt = linie["schrittS"].as_f64().filter(|s| *s > 0.0)?;
    let rand = (bis_s - von_s) / 5.0;
    let (a, b) = ((von_s + rand) / schritt, (bis_s - rand) / schritt);
    let mut toene: Vec<f64> = linie["nachher"]
        .as_array()?
        .iter()
        .enumerate()
        .filter(|(i, _)| (*i as f64) >= a.floor() && (*i as f64) <= b.ceil())
        .filter_map(|(_, t)| t.as_f64().filter(|t| *t > 0.0))
        .collect();
    toene.sort_by(f64::total_cmp);
    toene.get(toene.len() / 2).copied()
}

fn silben(befund: &Value) -> Vec<Silbe> {
    let zahl = |t: &Value, feld: &str| t[feld].as_f64();
    let toene = befund["toene"].as_array().into_iter().flatten();
    toene
        .filter_map(|t| {
            let (von_s, bis_s) = (zahl(t, "vonS")?, zahl(t, "bisS")?);
            Some(Silbe {
                von_s,
                bis_s,
                ton: zahl(t, "ton")?,
                klingt: klingt(&befund["linie"], von_s, bis_s),
            })
        })
        .collect()
}

/// „Gis3“, neben der Taste „Gis3 +30 ct“.
fn sagt(ton: f64) -> String {
    let cent = ((ton - ton.round()) * 100.0).round();
    let name = tonname(ton.round() as i64);
    if cent.abs() < 5.0 {
        name
    } else {
        format!("{name} {cent:+} ct")
    }
}

/// „A“ zu 9: der Grundton, wie ihn der Agent auch nennt.
fn ohne_oktave(klasse: i64) -> String {
    tonname(klasse + 12).trim_end_matches('0').to_string()
}

/// Setzt die Züge dieses Rufs zu denen, die schon da sind. Beide zählen ab dem Bereich; `ab_s` ist seine Sekunde in der Datei.
fn ziehe(
    mut zuege: Vec<Value>,
    griffe: &[Griff],
    silben: &[Silbe],
    wahl: &Value,
    ab_s: f64,
) -> Result<Vec<Value>, String> {
    let regler = |name: &str| wahl[name].as_f64().unwrap_or(0.0);
    let tonhoehe = regler("tonhoehe");
    for g in griffe {
        let i = match g.wo {
            Wo::Nummer(nr) => Some(nr - 1).filter(|i| *i < silben.len()),
            Wo::BeiS(s) => {
                let bei = s - ab_s;
                let weg = |x: &Silbe| (x.von_s - bei).max(bei - x.bis_s).max(0.0);
                (0..silben.len())
                    .min_by(|a, b| weg(&silben[*a]).total_cmp(&weg(&silben[*b])))
                    .filter(|i| weg(&silben[*i]) <= NAH_S)
            }
        };
        let Some(s) = i.map(|i| silben[i]) else {
            return Err(match g.wo {
                Wo::Nummer(nr) => format!("Silbe {nr} gibt es nicht; es sind {}.", silben.len()),
                Wo::BeiS(x) => format!("Bei {} s singt niemand.", runde(x, 2)),
            });
        };
        // Der alte Zug über dieser Silbe geht: gemeint ist sie, wenn sich beide mehr als zur Hälfte decken.
        let meint = |z: &Value| {
            let (von, bis) = (
                z["vonS"].as_f64().unwrap_or(0.0),
                z["bisS"].as_f64().unwrap_or(0.0),
            );
            bis.min(s.bis_s) - von.max(s.von_s) > 0.5 * (bis - von).min(s.bis_s - s.von_s)
        };
        let zug = zuege.iter().find(|z| meint(z));
        // Der Ton, auf dem sie jetzt steht: gezogen, vom Tonfang auf die Leiter geholt oder so frei, wie sie gesungen ist.
        let jetzt = match zug.and_then(|z| z["toene"].as_f64()) {
            Some(toene) => s.ton + toene,
            None if regler("tonfang") > 0.001 => s.ton.round(),
            None => s.ton,
        } + tonhoehe;
        zuege.retain(|z| !meint(z));
        let ziel = match g.ziel {
            Ziel::Zurueck => continue,
            Ziel::Ton(ton) => ton,
            Ziel::Name(klasse) => naechster(klasse, jetzt),
            Ziel::Um(um) => jetzt + um,
        };
        // Die Engine zählt vom gesungenen Ton und legt die Tonhöhe der ganzen Zeile darauf.
        let toene = ziel - s.ton - tonhoehe;
        if toene.abs() > HALBTOENE_MAX {
            return Err(format!(
                "{} liegt weiter als zwei Oktaven neben dem gesungenen {}.",
                sagt(ziel),
                sagt(s.ton)
            ));
        }
        zuege.push(json!({ "vonS": s.von_s, "bisS": s.bis_s, "toene": runde(toene, 2) }));
    }
    let ab = |z: &Value| z["vonS"].as_f64().unwrap_or(0.0);
    zuege.sort_by(|a, b| ab(a).total_cmp(&ab(b)));
    if zuege.len() > ZUEGE_MAX {
        return Err(format!(
            "Mehr als {ZUEGE_MAX} gezogene Silben nimmt die Engine nicht."
        ));
    }
    Ok(zuege)
}

/// Zahlen, wie man sie liest: Der Zettel der Engine führt 0,45 als 0,449999988.
fn glatt(wert: &Value) -> Value {
    match wert {
        Value::Number(n) if n.is_f64() => json!(runde(n.as_f64().unwrap_or(0.0), 3)),
        Value::Array(liste) => liste.iter().map(glatt).collect(),
        Value::Object(o) => o.iter().map(|(k, w)| (k.clone(), glatt(w))).collect(),
        sonst => sonst.clone(),
    }
}

/// Was von der Vorgabe abweicht, ohne die Züge: Sie stehen an ihren Silben.
fn abweichend(wahl: &Value, vorgaben: &Value) -> Value {
    let felder = wahl.as_object().into_iter().flatten();
    felder
        .filter(|(k, _)| *k != "zuege")
        .map(|(k, w)| (k.clone(), glatt(w)))
        .filter(|(k, w)| glatt(&vorgaben[k]) != *w)
        .map(|(k, mut w)| {
            if let Some(harmonien) = w.as_array_mut().filter(|_| k == "harmonien") {
                harmonien.retain(|h| h["stufen"] != 0);
            }
            if let Some(grundton) = w.as_i64().filter(|_| k == "grundton") {
                w = json!(ohne_oktave(grundton));
            }
            (k, w)
        })
        .collect()
}

fn hole(lauf: &Lauf, pfad: &str) -> Result<Value, String> {
    let a = lauf.motor.hole(pfad).map_err(|e| fehler_satz(&e))?;
    if a.status != 200 {
        return Err(absage(a.status, &a.rumpf));
    }
    Ok(a.wert())
}

fn absage(status: u16, rumpf: &str) -> String {
    format!(
        "Die Engine lehnt ab (Status {status}): {}",
        bereinige(rumpf.trim(), 300)
    )
}

/// Ein Stück der Aufnahme.
struct Stelle {
    quelle: String,
    von_s: f64,
    bis_s: Option<f64>,
}

/// Ein Auftrag und sein Ergebnis. `umfang` ist `lesen` (keine Datei) oder `fertig`.
fn auftrag(
    lauf: &Lauf,
    wo: &Stelle,
    umfang: &str,
    frei: bool,
    wahl: &Value,
) -> Result<Value, String> {
    let mut pfad = format!(
        "/stimme-formen?pfad={}&vonS={}&umfang={umfang}",
        url_kodieren(&wo.quelle),
        wo.von_s
    );
    if let Some(bis) = wo.bis_s {
        pfad.push_str(&format!("&bisS={bis}"));
    }
    if frei {
        pfad.push_str("&tonartFrei=true");
    }
    let a = lauf
        .motor
        .sende_post_rumpf(&pfad, &wahl.to_string())
        .map_err(|e| fehler_satz(&e))?;
    if !matches!(a.status, 200 | 202) {
        return Err(absage(a.status, &a.rumpf));
    }
    let mut stand = a.wert();
    let nr = stand["auftrag"]
        .as_u64()
        .ok_or("Die Engine nennt keinen Stimmauftrag.")?;
    loop {
        match stand["phase"].as_str() {
            Some("fertig") => return Ok(stand["ergebnis"].clone()),
            Some("gescheitert") => {
                let grund = stand["grund"].as_str().unwrap_or("ohne Begründung");
                return Err(format!(
                    "Die Stimme ließ sich nicht formen: {}",
                    bereinige(grund, 300)
                ));
            }
            Some("abgebrochen") => {
                return Err("Die Engine hat den Stimmauftrag abgebrochen.".into());
            }
            _ => {}
        }
        if lauf.abgebrochen() {
            let _ = lauf
                .motor
                .sende_post(&format!("/stimme-abbrechen?auftrag={nr}"));
            return Err("abgebrochen".into());
        }
        std::thread::sleep(TAKT);
        stand = hole(lauf, &format!("/stimme-formen?auftrag={nr}"))?;
        lauf.fortschritt(stand["anteil"].as_f64().unwrap_or(0.0), None);
    }
}

/// Die Arbeit des Jobs.
fn forme(lauf: &Lauf, pfad: &str, w: &Wunsch) -> Result<Value, String> {
    let katalog = hole(lauf, "/stimme-katalog")?;
    let zettel =
        hole(lauf, &format!("/stimme-stand?pfad={}", url_kodieren(pfad)))?["stand"].clone();
    let weiter = zettel["original"].is_string();
    // Sekunde 0 einer geformten Datei ist dort im Original, wo ihr Bereich beginnt.
    let null_s = zettel["vonS"].as_f64().unwrap_or(0.0);
    let wo = Stelle {
        quelle: zettel["original"].as_str().unwrap_or(pfad).to_string(),
        von_s: null_s + w.von_s,
        bis_s: w.bis_s.map(|b| null_s + b).or(zettel["bisS"].as_f64()),
    };
    let mut wahl = zettel["wahl"].as_object().cloned().unwrap_or_default();
    if zettel["tonartFrei"] == true {
        wahl.insert("grundton".into(), Value::Null);
        wahl.insert("skala".into(), Value::Null);
    }
    let zuege: Vec<Value> = match wahl.remove("zuege") {
        Some(Value::Array(zuege)) => zuege
            .into_iter()
            .map(|mut z| {
                for feld in ["vonS", "bisS"] {
                    z[feld] = json!(runde(z[feld].as_f64().unwrap_or(0.0) - w.von_s, 4));
                }
                z
            })
            .collect(),
        _ => Vec::new(),
    };
    if let Some(preset) = &w.preset {
        // Ein Preset stellt alles, nur Tonart und Tempo bleiben die des Stücks.
        let mut alle = katalog["presets"].as_array().into_iter().flatten();
        let gewaehlt = alle
            .find(|p| p["kennung"].as_str() == Some(preset.as_str()))
            .ok_or_else(|| format!("Diese Engine kennt das Preset {preset:?} nicht."))?;
        wahl.retain(|k, _| ["grundton", "skala", "bpm", "takt"].contains(&k.as_str()));
        wahl.extend(gewaehlt["werte"].as_object().cloned().unwrap_or_default());
    }
    wahl.extend(w.werte.clone());
    let frei = ["grundton", "skala"]
        .iter()
        .all(|k| wahl.get(*k).is_none_or(Value::is_null));
    let mut wahl = Value::Object(wahl);
    let zuege = if w.griffe.is_empty() {
        zuege
    } else {
        // Wo die Silben liegen, sagt die Aufnahme; die Einstellung ändert daran nichts.
        let gelesen = silben(&auftrag(lauf, &wo, "lesen", frei, &wahl)?["befund"]);
        ziehe(zuege, &w.griffe, &gelesen, &wahl, w.von_s)?
    };
    if !zuege.is_empty() {
        wahl["zuege"] = Value::Array(zuege);
    }
    let umfang = if w.nur_lesen { "lesen" } else { "fertig" };
    let ergebnis = auftrag(lauf, &wo, umfang, frei, &wahl)?;
    Ok(antwort(&ergebnis, &wahl, &katalog["vorgaben"], w, weiter))
}

fn antwort(ergebnis: &Value, wahl: &Value, vorgaben: &Value, w: &Wunsch, weiter: bool) -> Value {
    let b = &ergebnis["befund"];
    // Gezählt wird in der Datei, die der nächste Ruf nennt: beim Lesen dieselbe, sonst die neue, und die beginnt mit dem Bereich.
    let ab_s = if w.nur_lesen { w.von_s } else { 0.0 };
    let alle = silben(b);
    let leer = Vec::new();
    let zuege = wahl["zuege"].as_array().unwrap_or(&leer);
    let tonhoehe = wahl["tonhoehe"].as_f64().unwrap_or(0.0);
    let zug = |s: &Silbe| {
        let mitte = 0.5 * (s.von_s + s.bis_s);
        let hier =
            |z: &&Value| z["vonS"].as_f64() <= Some(mitte) && Some(mitte) < z["bisS"].as_f64();
        zuege.iter().find(hier).and_then(|z| z["toene"].as_f64())
    };
    let liste: Vec<Value> = alle
        .iter()
        .take(SILBEN_MAX)
        .enumerate()
        .map(|(i, s)| {
            let mut z = json!({
                "nr": i + 1, "beiS": runde(ab_s + s.von_s, 2), "dauerS": runde(s.bis_s - s.von_s, 2),
                "gesungen": sagt(s.ton),
            });
            let zug = zug(s);
            if zug.is_some() {
                z["gezogen"] = json!(true);
            }
            if !w.nur_lesen {
                z["klingt"] = json!(s.klingt.map(sagt));
            } else if let Some(toene) = zug {
                // Eine gezogene Silbe steht fest; wo der Tonfang die übrigen hinholt, zeigt erst die fertige Stimme.
                z["klingt"] = json!(sagt(s.ton + toene + tonhoehe));
            }
            z
        })
        .collect();
    let grundton = b["grundton"].as_i64().map(ohne_oktave);
    let mut aus = json!({
        "aktion": "stimme",
        "datei": ergebnis["quelle"],
        "original": ergebnis["material"]["originalPfad"],
        "dauerS": runde(ergebnis["fensterS"].as_f64().unwrap_or(0.0), 2),
        "tonart": grundton.map(|g| format!("{g} {}", b["skala"].as_str().unwrap_or("?"))),
        "tonartErkannt": b["tonartErkannt"],
        "silben": liste,
        "silbenGesamt": alle.len(),
        "gekuerzt": alle.len() > SILBEN_MAX,
        "einstellung": abweichend(wahl, vorgaben),
    });
    if weiter {
        aus["weitergeformt"] = json!(true);
    }
    // Eine Tonart allein bewegt keinen Ton. Wer sie nennt, erwartet meist genau das.
    let tonart = ["grundton", "skala"]
        .iter()
        .any(|k| w.werte.contains_key(*k));
    let mut harmonien = wahl["harmonien"].as_array().into_iter().flatten();
    let bewegt = wahl["tonfang"].as_f64().unwrap_or(0.0) > 0.001
        || harmonien.any(|h| h["stufen"] != 0)
        || w.preset.is_some()
        || wahl["art"].is_string();
    if tonart && !bewegt && !w.nur_lesen {
        aus["hinweis"] = json!(
            "Die Töne bleiben, wie sie gesungen sind: Auf die Leiter zieht erst werte.tonfang (0.5 sanft, 1 ganz) oder ein preset."
        );
    }
    aus["satz"] = json!(if w.nur_lesen {
        "Geschrieben wurde nichts. beiS zählt in dieser Datei; silben setzt einzelne auf andere Töne."
    } else {
        "Das Original bleibt. Die neue Datei legt schnitt_bearbeiten (clipLegen) auf die Fläche oder beatgeraet (aufnahme) in ein \
         Gerät. Weiterformen: datei als pfad nennen, alles Eingestellte bleibt; beiS zählt dann in ihr."
    });
    aus
}

impl Dienst {
    /// Formt Gesang als Job; `job_status` bringt Silben und Datei.
    pub(crate) fn stimme_formen(&self, args: &Value) -> Value {
        let wunsch = match Wunsch::aus(args) {
            Ok(wunsch) => wunsch,
            Err(satz) => return self.live_fehler(&satz, "ungueltig"),
        };
        let (pfad, _) = match self.quelle(args) {
            Ok(quelle) => quelle,
            Err(fehler) => return fehler,
        };
        let ziel = bereinige(pfad.rsplit(['/', '\\']).next().unwrap_or(&pfad), 80);
        self.klang_job("stimme", &ziel, move |lauf| forme(lauf, &pfad, &wunsch))
    }
}

#[cfg(test)]
#[path = "stimme_tests.rs"]
mod tests;
