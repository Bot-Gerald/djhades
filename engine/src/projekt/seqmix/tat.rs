//! Die Tat `seqMix`: Züge, Rückwege, Pumpen und Summe eines Sequenzers in einer Tat, also mit einem
//! Rückgängig-Schritt — für die Mixerseite des Studios und für das Agentenwerkzeug `sequenzer_mix`.
//!
//! Der Weg über Revision, Datei und Verlauf ist der der Gerätetaten (`server/projekte/geraet_taten.rs`); hier steht
//! nur die Rechnung auf dem Dokument. Live klingt die Tat über den Folger: Er schickt den Unterschied der Busse
//! (`Busse::unterschied`).

use serde_json::{Map, Value, json};

use super::{SeqMix, SeqMixSpur};
use crate::projekt::geraete::{Absage, Ergebnis};
use crate::projekt::{ObjectId, Project};

/// Der Name der Tat.
pub(crate) const TAT: &str = "seqMix";
pub(crate) const OHNE_WIRKUNG: &str = "Am Mix ändert sich dadurch nichts.";

const FELDER: [&str; 9] = [
    "tat",
    "seqDeck",
    "name",
    "regler",
    "fahrtenAus",
    "spuren",
    "duckQuelle",
    "duckReturnDb",
    "summe",
];
const SPURFELDER: [&str; 13] = [
    "pan",
    "breite",
    "weite",
    "raum",
    "delay",
    "glanz",
    "duckDb",
    "duckLaenge",
    "pegelDb",
    "stumm",
    "solo",
    "fuehrt",
    "vorbei",
];
const SUMMENFELDER: [&str; 3] = ["aktiv", "preset", "fassung"];
/// Längster Name im Satz des Verlaufs.
const NAME_MAX: usize = 48;

fn form(satz: impl Into<String>) -> Absage {
    Absage::Form(satz.into())
}

fn zahl_von(feld: &str, wert: &Value) -> Result<f64, Absage> {
    wert.as_f64()
        .filter(|w| w.is_finite())
        .ok_or_else(|| form(format!("seqMix: {feld} braucht eine Zahl")))
}

fn schalter_von(feld: &str, wert: &Value) -> Result<bool, Absage> {
    wert.as_bool()
        .ok_or_else(|| form(format!("seqMix: {feld} ist wahr oder falsch")))
}

fn objekt<'a>(feld: &str, wert: &'a Value) -> Result<&'a Map<String, Value>, Absage> {
    wert.as_object()
        .ok_or_else(|| form(format!("seqMix: {feld} ist ein Objekt")))
}

/// Eine Zahl für den Satz: höchstens eine Nachkommastelle, Dezimalkomma, das Minus der Oberfläche.
fn zahl(wert: f64) -> String {
    let gerundet = (wert * 10.0).round() / 10.0;
    format!("{}", if gerundet == 0.0 { 0.0 } else { gerundet })
        .replace('.', ",")
        .replace('-', "\u{2212}")
}

/// Ein Spurwert als Wort im Verlauf.
fn wort(feld: &str, wert: f64) -> String {
    match feld {
        "pegelDb" => format!("Pegel {} dB", zahl(wert)),
        "pan" if wert == 0.0 => "Pan Mitte".into(),
        "pan" => format!(
            "Pan {} {}",
            if wert < 0.0 { "links" } else { "rechts" },
            zahl(wert.abs() * 100.0)
        ),
        "raum" => format!("Raum {} %", zahl(wert * 100.0)),
        "delay" => format!("Delay {} %", zahl(wert * 100.0)),
        "glanz" => format!("Glanz {} %", zahl(wert * 100.0)),
        "duckDb" if wert == 0.0 => "Pumpen aus".into(),
        "duckDb" => format!("Pumpen {} dB", zahl(wert)),
        "duckLaenge" => format!("Pumplänge {} %", zahl(wert * 100.0)),
        "stumm" if wert > 0.5 => "stumm".into(),
        "stumm" => "nicht mehr stumm".into(),
        "fuehrt" if wert > 0.5 => "führt das Weichen".into(),
        "fuehrt" => "führt nicht mehr".into(),
        "vorbei" if wert > 0.5 => "am Clubfilter vorbei".into(),
        "vorbei" => "durch den Clubfilter".into(),
        "solo" if wert > 0.5 => "Solo".into(),
        _ => "Solo aus".into(),
    }
}

/// Das Wort zum Regler „Breite“, aus der Zahl, die er danach je Spur zeigt: Bis 100 % ist es ihre Breite, darüber die Weite.
fn breitenwort(regler: &[f64]) -> Option<String> {
    let mut worte = regler
        .iter()
        .map(|b| format!("Breite {} %", zahl(b * 100.0)));
    let erstes = worte.next()?;
    Some(if worte.all(|w| w == erstes) {
        erstes
    } else if regler.iter().all(|b| *b > 1.0) {
        "breit".into()
    } else {
        "Breite geändert".into()
    })
}

/// Der Baustein eines Tafelreglers in Worten.
fn baustein(kennung: &str) -> &'static str {
    match kennung.split('.').next().unwrap_or_default() {
        "hall" => "Raum",
        "delay" => "Delay",
        "melinoe" => "Glanz",
        "duck" => "Pumpen",
        "weich" => "Weichen",
        "clubfilter" => "Clubfilter",
        "hp" => "Hochpass der Rückwege",
        _ => "Summe",
    }
}

fn merke(worte: &mut Vec<String>, wort: String) {
    if !worte.contains(&wort) {
        worte.push(wort);
    }
}

/// Schaltet die Bahnen aus, die die Hand am Clubfilter eben überstimmt hat: „Loslassen hält den Handwert“, wie `fahrtenAus`
/// der Tat `geraetWerte`. Jede genannte Bahn muss diesen Sequenzer als Ziel haben und einen Regler führen, den die Tat in
/// `regler` schreibt, sonst ist sie eine Absage. Zurück die Kennungen der ausgeschalteten Bahnen.
fn fahrten_aus(
    p: &mut Project,
    ziel: &ObjectId,
    felder: &Map<String, Value>,
) -> Result<Vec<String>, Absage> {
    let falsch = || form("seqMix: fahrtenAus ist eine Liste von Bahnkennungen");
    let ids = match felder.get("fahrtenAus") {
        None | Some(Value::Null) => return Ok(Vec::new()),
        Some(Value::Array(liste)) => liste
            .iter()
            .map(|v| v.as_str().ok_or_else(falsch))
            .collect::<Result<Vec<_>, _>>()?,
        Some(_) => return Err(falsch()),
    };
    let regler = felder.get("regler").and_then(Value::as_object);
    let mut aus = Vec::new();
    for id in ids {
        let Some(bahn) = p.automation.iter_mut().find(|b| b.id.0 == id) else {
            continue;
        };
        if bahn.target_id != *ziel
            || bahn.effect_id.is_some()
            || !regler.is_some_and(|r| r.contains_key(&bahn.parameter))
        {
            return Err(form(format!(
                "seqMix: Die Bahn {id} führt keinen Regler, den diese Tat schreibt."
            )));
        }
        if std::mem::take(&mut bahn.enabled) {
            aus.push(id.to_string());
        }
    }
    Ok(aus)
}

/// Rechnet die Tat auf dem Dokument. Bei einer Absage verwirft der Aufrufer seine Kopie.
pub(crate) fn anwenden(p: &mut Project, wunsch: &Value) -> Result<Ergebnis, Absage> {
    let felder = objekt("der Rumpf", wunsch)?;
    if let Some(fremd) = felder.keys().find(|k| !FELDER.contains(&k.as_str())) {
        return Err(form(format!(
            "seqMix kennt das Feld {fremd} nicht; es gibt {}",
            FELDER[1..].join(", ")
        )));
    }
    let deck = match wunsch.get("seqDeck") {
        None | Some(Value::Null) => None,
        Some(Value::String(d)) => Some(
            crate::deck::DeckId::von_kurz(&d.to_lowercase())
                .ok_or_else(|| form(format!("seqMix: das Deck {d} gibt es nicht (a bis p)")))?,
        ),
        Some(_) => return Err(form("seqMix: seqDeck ist ein Buchstabe a bis p oder null")),
    };
    // Das Dokument des Sequenzers: seine Kennung (das Ziel seiner Fahrten), seine Spuren und sein Mix.
    let (ziel, besitzer, mut mix): (ObjectId, Vec<ObjectId>, SeqMix) = match deck {
        None => p.global_sequencer.as_ref().map(|s| {
            (
                s.id.clone(),
                s.track_ids.clone(),
                s.state.mix.clone().unwrap_or_default(),
            )
        }),
        Some(d) => p
            .decks
            .iter()
            .find(|x| usize::from(x.address) == d.index())
            .and_then(|x| {
                let s = x.sequencer.as_ref()?;
                Some((
                    x.id.clone(),
                    x.track_ids.clone(),
                    s.mix.clone().unwrap_or_default(),
                ))
            }),
    }
    .ok_or_else(|| Absage::Nicht("Das Projekt hat an dieser Adresse keinen Sequenzer.".into()))?;
    let vorher = mix.clone();
    let mut worte: Vec<String> = Vec::new();
    let mut breiten: Vec<f64> = Vec::new();
    let mut betroffen: Vec<String> = Vec::new();
    let mut kanal = Map::new();
    let mut kanal_anders = false;

    if let Some(spuren) = felder.get("spuren") {
        for (id, werte) in objekt("spuren", spuren)? {
            if !besitzer.iter().any(|b| &b.0 == id) {
                return Err(Absage::Nicht(format!(
                    "{id} ist keine Spur dieses Sequenzers."
                )));
            }
            let track = p
                .tracks
                .iter_mut()
                .find(|t| &t.id.0 == id)
                .ok_or_else(|| Absage::Nicht(format!("Die Spur {id} gibt es nicht.")))?;
            betroffen.push(track.name.clone());
            let mut zug = mix.spuren.get(id).cloned().unwrap_or_default();
            let werte = objekt("die Werte einer Spur", werte)?;
            for (feld, wert) in werte {
                // Ohne eigene Wahl entscheidet wieder die Regel: Die Kick läuft von allein vorbei.
                if feld == "vorbei" && wert.is_null() {
                    zug.vorbei = None;
                    merke(&mut worte, "am Clubfilter wie vorgegeben".into());
                    continue;
                }
                let ist_schalter = matches!(feld.as_str(), "stumm" | "solo" | "fuehrt" | "vorbei");
                let w = if ist_schalter {
                    f64::from(u8::from(schalter_von(feld, wert)?))
                } else {
                    zahl_von(feld, wert)?
                };
                match feld.as_str() {
                    "pan" => {
                        if !(-1.0..=1.0).contains(&w) {
                            return Err(Absage::Nicht(format!(
                                "Mix: pan = {w} liegt ausserhalb -1 bis 1"
                            )));
                        }
                        kanal_anders |= track.channel.pan != w;
                        track.channel.pan = w;
                    }
                    "stumm" => {
                        kanal_anders |= track.channel.mute != (w > 0.5);
                        track.channel.mute = w > 0.5;
                    }
                    "solo" => {
                        kanal_anders |= track.channel.solo != (w > 0.5);
                        track.channel.solo = w > 0.5;
                    }
                    "breite" => zug.breite = w,
                    "weite" => zug.weite = w,
                    "raum" => zug.raum = w,
                    "delay" => zug.delay = w,
                    "glanz" => zug.glanz = w,
                    "duckDb" => zug.duck_db = w,
                    "duckLaenge" => zug.duck_laenge = w,
                    "pegelDb" => zug.pegel_db = w,
                    "fuehrt" => zug.fuehrt = w > 0.5,
                    "vorbei" => zug.vorbei = Some(w > 0.5),
                    fremd => {
                        return Err(form(format!(
                            "seqMix kennt den Spurwert {fremd} nicht; es gibt {}",
                            SPURFELDER.join(", ")
                        )));
                    }
                }
                if !matches!(feld.as_str(), "breite" | "weite") {
                    merke(&mut worte, wort(feld, w));
                }
            }
            if werte.contains_key("breite") || werte.contains_key("weite") {
                breiten.push(if zug.weite > 0.0 {
                    1.0 + zug.weite
                } else {
                    zug.breite
                });
            }
            kanal.insert(
                id.clone(),
                json!({
                    "pan": track.channel.pan,
                    "stumm": track.channel.mute,
                    "solo": track.channel.solo,
                }),
            );
            // Ein Zug auf der Vorgabe steht nicht im Dokument.
            if zug == SeqMixSpur::default() {
                mix.spuren.remove(id);
            } else {
                mix.spuren.insert(id.clone(), zug);
            }
        }
    }
    worte.extend(breitenwort(&breiten));
    // Das Summen-Preset vor den Einzelreglern: Es stellt die ganze Kette, ein alter Einzelwert stünde ihm im Weg.
    if let Some(summe) = felder.get("summe") {
        for (feld, wert) in objekt("summe", summe)? {
            match feld.as_str() {
                "aktiv" => {
                    mix.summe.aktiv = schalter_von("summe.aktiv", wert)?;
                    merke(
                        &mut worte,
                        if mix.summe.aktiv {
                            "Summe an".into()
                        } else {
                            "Summe aus".into()
                        },
                    );
                }
                "preset" => {
                    mix.summe.preset = match wert {
                        Value::Null => None,
                        Value::String(name) => Some(name.clone()),
                        _ => return Err(form("seqMix: summe.preset ist ein Name oder null")),
                    };
                    mix.regler.retain(|kennung, _| baustein(kennung) != "Summe");
                    merke(
                        &mut worte,
                        format!("Summe {}", mix.summe.preset.as_deref().unwrap_or("Vorgabe")),
                    );
                }
                "fassung" => {
                    let f = wert
                        .as_u64()
                        .and_then(|f| u8::try_from(f).ok())
                        .ok_or_else(|| form("seqMix: summe.fassung ist 1 oder 2"))?;
                    mix.summe.fassung = (f != 1).then_some(f);
                    merke(&mut worte, format!("Summe Fassung {f}"));
                }
                fremd => {
                    return Err(form(format!(
                        "seqMix kennt summe.{fremd} nicht; es gibt {}",
                        SUMMENFELDER.join(", ")
                    )));
                }
            }
        }
    }
    if let Some(regler) = felder.get("regler") {
        let regler = objekt("regler", regler)?;
        for (kennung, wert) in regler {
            if wert.is_null() {
                mix.regler.remove(kennung);
                merke(&mut worte, format!("{} Vorgabe", baustein(kennung)));
                continue;
            }
            let w = zahl_von(kennung, wert)?;
            mix.regler.insert(kennung.clone(), w);
            let einheit = crate::audio::mix_kennung_aufloesen(kennung)
                .map(|(_, r)| r.einheit)
                .unwrap_or_default();
            merke(
                &mut worte,
                if regler.len() == 1 {
                    format!("{} {} {einheit}", baustein(kennung), zahl(w))
                        .trim_end()
                        .to_string()
                } else {
                    format!("{} geändert", baustein(kennung))
                },
            );
        }
    }
    match felder.get("duckQuelle") {
        None => {}
        Some(Value::Null) => {
            mix.duck_quelle = None;
            merke(&mut worte, "Pumpen ohne Auslöser".into());
        }
        Some(Value::String(id)) => {
            mix.duck_quelle = Some(ObjectId(id.clone()));
            let name = p
                .tracks
                .iter()
                .find(|t| &t.id.0 == id)
                .map_or(id.as_str(), |t| t.name.as_str());
            merke(&mut worte, format!("Pumpen hört auf {name}"));
        }
        Some(_) => return Err(form("seqMix: duckQuelle ist eine Spurkennung oder null")),
    }
    if let Some(wert) = felder.get("duckReturnDb") {
        mix.duck_return_db = zahl_von("duckReturnDb", wert)?;
        merke(
            &mut worte,
            format!("Rückwege pumpen {} dB", zahl(mix.duck_return_db)),
        );
    }
    if worte.is_empty() {
        return Err(form(
            "seqMix braucht mindestens einen Wert: regler, spuren, duckQuelle, duckReturnDb oder summe",
        ));
    }
    let fahrten = fahrten_aus(p, &ziel, felder)?;
    if mix == vorher && !kanal_anders && fahrten.is_empty() {
        return Err(Absage::Nicht(OHNE_WIRKUNG.into()));
    }
    let geaendert = json!(mix);
    // Ein Mix auf der Vorgabe steht nicht im Dokument.
    let ablage = (mix != SeqMix::default()).then_some(mix);
    match deck {
        None => {
            if let Some(s) = p.global_sequencer.as_mut() {
                s.state.mix = ablage;
            }
        }
        Some(d) => {
            if let Some(s) = p
                .decks
                .iter_mut()
                .find(|x| usize::from(x.address) == d.index())
                .and_then(|x| x.sequencer.as_mut())
            {
                s.mix = ablage;
            }
        }
    }
    // Wer betroffen ist: der Name aus der Oberfläche (ein Gerät), sonst die eine Spur oder ihre Zahl.
    let name = match felder.get("name") {
        None | Some(Value::Null) => None,
        Some(Value::String(n)) if n.chars().any(char::is_control) => {
            return Err(form("seqMix: name darf keine Steuerzeichen tragen"));
        }
        Some(Value::String(n)) => Some(n.trim().chars().take(NAME_MAX).collect::<String>()),
        Some(_) => return Err(form("seqMix: name ist ein Text")),
    }
    .filter(|n| !n.is_empty());
    let wer = name.unwrap_or_else(|| match betroffen.as_slice() {
        [] => String::new(),
        [eine] => eine.clone(),
        viele => format!("{} Spuren", viele.len()),
    });
    let was = if worte.len() > 3 {
        format!("{} Werte", worte.len())
    } else {
        worte.join(", ")
    };
    let satz = if wer.is_empty() {
        format!("Mixer: {was}")
    } else {
        format!("Mixer: {wer} {was}")
    };
    let mut aus = Map::new();
    aus.insert("mix".into(), geaendert);
    aus.insert("kanal".into(), Value::Object(kanal));
    if !fahrten.is_empty() {
        aus.insert("fahrtenAus".into(), json!(fahrten));
    }
    Ok(Ergebnis { satz, felder: aus })
}

#[cfg(test)]
mod tests {
    use super::*;

    fn projekt() -> Project {
        crate::projekt::migration::migrate(
            &json!({"bpm":120.0,"laeuft":false,"stimmen":4,"muster":[[true],[],[],[true]]}),
            "seqmix-tat",
        )
        .unwrap()
    }

    fn kennung(p: &Project, i: usize) -> String {
        p.global_sequencer.as_ref().unwrap().track_ids[i].0.clone()
    }

    fn mix(p: &Project) -> Option<SeqMix> {
        p.global_sequencer.as_ref().unwrap().state.mix.clone()
    }

    fn tat(p: &mut Project, wunsch: Value) -> Result<Ergebnis, Absage> {
        crate::projekt::geraete::tat(p, &wunsch, 1)
    }

    /// „Loslassen hält den Handwert“ am Clubfilter: Eine Tat schreibt den Wert und schaltet die Bahn aus, ein Schritt.
    /// Auch wenn der Wert schon dort steht, ist sie eine Änderung. Kontrollen: Eine Bahn, die einen anderen Regler
    /// führt oder einer Spur gehört, ist eine Absage.
    #[test]
    fn die_hand_schaltet_ihre_fahrt_aus() {
        use crate::projekt::{AutomationLane, AutomationMode, AutomationPoint, MusicalTime};
        let mut p = projekt();
        let sequenzer = p.global_sequencer.as_ref().unwrap().id.clone();
        let bass = ObjectId(kennung(&p, 3));
        for (id, ziel, regler) in [
            ("ort", &sequenzer, "clubfilter.position"),
            ("biss", &sequenzer, "clubfilter.resonanz"),
            ("bass", &bass, "linearGain"),
        ] {
            p.automation.push(AutomationLane {
                id: ObjectId(id.into()),
                target_id: ziel.clone(),
                effect_id: None,
                parameter: regler.into(),
                enabled: true,
                mode: AutomationMode::Read,
                points: vec![AutomationPoint {
                    id: ObjectId(format!("{id}:0")),
                    at: MusicalTime::ZERO,
                    value: 0.5,
                    curve: "linear".into(),
                }],
                rhythmus: None,
            });
        }
        let an = |p: &Project| -> Vec<bool> { p.automation.iter().map(|b| b.enabled).collect() };
        for fremd in [json!(["biss"]), json!(["bass"]), json!("ort")] {
            let vorher = p.clone();
            let absage = tat(
                &mut p,
                json!({"tat":"seqMix","regler":{"clubfilter.position":0.3},"fahrtenAus":fremd}),
            );
            assert!(absage.is_err(), "{fremd}");
            assert_eq!(p, vorher);
        }
        let e = tat(
            &mut p,
            json!({"tat":"seqMix","regler":{"clubfilter.position":0.3},"fahrtenAus":["ort","weg"]}),
        )
        .expect("angenommen");
        assert_eq!(e.felder["fahrtenAus"], json!(["ort"]));
        assert_eq!(an(&p), [false, true, true]);
        p.automation[0].enabled = true;
        tat(
            &mut p,
            json!({"tat":"seqMix","regler":{"clubfilter.position":0.3},"fahrtenAus":["ort"]}),
        )
        .expect("derselbe Wert, aber die Fahrt geht aus");
        assert_eq!(an(&p), [false, true, true]);
    }

    /// Eine Tat stellt Züge, Rückwege, Pumpen und Summe zusammen, prüft gegen dieselben Tafeln wie das Projekt und
    /// zählt einmal; der Satz nennt, was geschah. Kontrollen: ein fremdes Feld, ein Wert ausserhalb, eine fremde
    /// Spur und eine Tat ohne Wirkung werden abgesagt und lassen das Dokument stehen.
    #[test]
    fn eine_tat_stellt_den_ganzen_mix() {
        let mut p = projekt();
        let (kick, bass) = (kennung(&p, 0), kennung(&p, 3));
        let edit = p.edit_revision;
        let e = tat(
            &mut p,
            json!({
                "tat":"seqMix",
                "spuren":{
                    (bass.as_str()):{"pegelDb":-3.0,"glanz":0.35,"duckDb":9.0,"duckLaenge":1.8,"breite":1.4,"pan":-0.2,"fuehrt":true,"vorbei":true},
                    (kick.as_str()):{"stumm":true}
                },
                "regler":{"melinoe.shimmer":0.7,"hall.decaySeconds":2.4,"weich.raumDb":9.0,"clubfilter.position":-0.4,"duck.velocity":1.0},
                "duckQuelle":kick,
                "duckReturnDb":4.0,
                "summe":{"aktiv":true,"preset":"dicht","fassung":2}
            }),
        )
        .expect("angenommen");
        assert_eq!(p.edit_revision, edit + 1);
        assert!(e.satz.starts_with("Mixer: 2 Spuren"), "{}", e.satz);
        let m = mix(&p).expect("der Mix steht");
        assert_eq!(m.spuren[&bass].glanz, 0.35);
        assert_eq!(m.spuren[&bass].duck_laenge, 1.8);
        assert_eq!(m.regler["duck.velocity"], 1.0);
        assert_eq!(m.spuren[&bass].breite, 1.4);
        assert!(m.spuren[&bass].fuehrt);
        assert_eq!(m.spuren[&bass].vorbei, Some(true));
        assert_eq!(m.regler["clubfilter.position"], -0.4);
        assert!(
            !m.spuren.contains_key(&kick),
            "ein Zug auf der Vorgabe steht nicht da"
        );
        assert_eq!(m.regler["melinoe.shimmer"], 0.7);
        assert_eq!(m.summe.fassung, Some(2));
        assert_eq!(e.felder["mix"]["duckReturnDb"], 4.0);
        assert_eq!(e.felder["kanal"][&kick]["stumm"], true);
        let kick_spur = p.tracks.iter().find(|t| t.id.0 == kick).unwrap();
        assert!(kick_spur.channel.mute);
        // Am Clubfilter: ein Nein steht im Dokument, `null` gibt die Spur an die Regel zurück.
        tat(
            &mut p,
            json!({"tat":"seqMix","spuren":{(kick.as_str()):{"vorbei":false}}}),
        )
        .expect("angenommen");
        assert_eq!(mix(&p).unwrap().spuren[&kick].vorbei, Some(false));
        tat(
            &mut p,
            json!({"tat":"seqMix","spuren":{(kick.as_str()):{"vorbei":null}}}),
        )
        .expect("angenommen");
        assert!(!mix(&p).unwrap().spuren.contains_key(&kick));
        let vorher = p.clone();
        for (wunsch, wort) in [
            (json!({"tat":"seqMix","gibtsNicht":1}), "gibtsNicht"),
            (json!({"tat":"seqMix"}), "mindestens einen Wert"),
            (
                json!({"tat":"seqMix","regler":{"hall.decaySeconds":99}}),
                "ausserhalb",
            ),
            (
                json!({"tat":"seqMix","regler":{"send.raum":0.5}}),
                "kein Tafelregler",
            ),
            (
                json!({"tat":"seqMix","spuren":{(bass.as_str()):{"fuehrt":0.7}}}),
                "wahr oder falsch",
            ),
            (
                json!({"tat":"seqMix","spuren":{"fremd":{"raum":0.1}}}),
                "keine Spur",
            ),
            (
                json!({"tat":"seqMix","spuren":{(bass.as_str()):{"pegelDb":9}}}),
                "pegelDb",
            ),
            (
                json!({"tat":"seqMix","spuren":{(bass.as_str()):{"pegelDb":-3.0}}}),
                "nichts",
            ),
        ] {
            let a = tat(&mut p, wunsch.clone()).expect_err("muss absagen");
            assert!(a.satz().contains(wort), "{wunsch}: {}", a.satz());
            assert_eq!(p, vorher, "{wunsch}: das Dokument steht");
        }
    }

    /// Der eine Griff über das ganze Stück: Jede Spur bekommt ihre Weite, im Verlauf ist es ein Schritt mit einem Wort. Der
    /// Regler einer Spur zählt über 100 % weiter. Kontrolle: Mehr als die volle Weite wird abgesagt.
    #[test]
    fn eine_tat_oeffnet_das_ganze_stueck() {
        let mut p = projekt();
        let (hat, bass) = (kennung(&p, 2), kennung(&p, 3));
        let edit = p.edit_revision;
        let beide = |a: f64, b: f64| json!({"tat":"seqMix","spuren":{(hat.as_str()):{"weite":a},(bass.as_str()):{"weite":b}}});
        let e = tat(&mut p, beide(0.4, 0.5)).expect("angenommen");
        assert_eq!(e.satz, "Mixer: 2 Spuren breit");
        assert_eq!(p.edit_revision, edit + 1);
        let spuren = mix(&p).expect("der Mix steht").spuren;
        assert_eq!((spuren[&hat].weite, spuren[&bass].weite), (0.4, 0.5));
        assert_eq!(p.noetige_schema_version(), 6);
        let e = tat(&mut p, beide(0.0, 0.0)).expect("angenommen");
        assert_eq!(e.satz, "Mixer: 2 Spuren Breite 100 %");
        assert!(mix(&p).is_none(), "kein Feld, wo keines war");
        let eine =
            |w: f64| json!({"tat":"seqMix","name":"Hat","spuren":{(hat.as_str()):{"weite":w}}});
        assert_eq!(
            tat(&mut p, eine(0.55)).unwrap().satz,
            "Mixer: Hat Breite 155 %"
        );
        let a = tat(&mut p, eine(1.2)).expect_err("muss absagen");
        assert!(a.satz().contains("weite"), "{}", a.satz());
    }

    /// Ein Regler, ein Wort: „Breite“ schreibt Breite und Weite zusammen, und im Verlauf steht die Zahl, die er danach
    /// zeigt. Wer eine offene Hat in die Mitte zieht, liest nicht „breit“. Kontrollen: Alle offen und verschieden weit
    /// ist „breit“; teils offen, teils enger ist es nicht.
    #[test]
    fn der_regler_breite_steht_mit_seiner_zahl_im_verlauf() {
        let mut p = projekt();
        let (hat, bass) = (kennung(&p, 2), kennung(&p, 3));
        let zug = |breite: f64, weite: f64| json!({"breite": breite, "weite": weite});
        let mut satz = |spuren: Value| {
            let wunsch = json!({"tat":"seqMix","name":"Trommeln","spuren":spuren});
            tat(&mut p, wunsch).expect("angenommen").satz
        };
        let beide = |a: Value, b: Value| json!({(hat.as_str()):a,(bass.as_str()):b});
        assert_eq!(
            satz(beide(zug(1.0, 0.55), zug(1.0, 0.4))),
            "Mixer: Trommeln breit"
        );
        assert_eq!(
            satz(json!({(hat.as_str()): zug(0.5, 0.0)})),
            "Mixer: Trommeln Breite 50 %"
        );
        assert_eq!(
            satz(beide(zug(0.8, 0.0), zug(0.8, 0.0))),
            "Mixer: Trommeln Breite 80 %"
        );
        assert_eq!(
            satz(beide(zug(1.0, 0.3), zug(0.9, 0.0))),
            "Mixer: Trommeln Breite geändert"
        );
        // Was die Tat nicht nennt, zählt mit: Der Regler zeigt die Weite, solange eine da ist.
        assert_eq!(
            satz(json!({(hat.as_str()): {"breite": 0.7}})),
            "Mixer: Trommeln Breite 130 %"
        );
    }

    /// Ein Preset der Summe räumt die alten Einzelregler der Kette, die sonst über ihm stünden. Kontrolle: die
    /// Regler des Raums bleiben stehen.
    #[test]
    fn vorgaben_stehen_nicht_im_dokument() {
        let mut p = projekt();
        let bass = kennung(&p, 3);
        tat(
            &mut p,
            json!({"tat":"seqMix","name":"Bass","spuren":{(bass.as_str()):{"raum":0.4}}}),
        )
        .unwrap();
        assert!(mix(&p).is_some());
        let e = tat(
            &mut p,
            json!({"tat":"seqMix","name":"Bass","spuren":{(bass.as_str()):{"raum":0.0}}}),
        )
        .unwrap();
        assert_eq!(e.satz, "Mixer: Bass Raum 0 %");
        assert!(mix(&p).is_none(), "kein Feld, wo keines war");
        tat(
            &mut p,
            json!({"tat":"seqMix","regler":{"limit.ceilingDbtp":-1.0,"hall.decaySeconds":3.0}}),
        )
        .unwrap();
        tat(&mut p, json!({"tat":"seqMix","summe":{"preset":"hart"}})).unwrap();
        let m = mix(&p).unwrap();
        assert!(!m.regler.contains_key("limit.ceilingDbtp"));
        assert_eq!(m.regler["hall.decaySeconds"], 3.0, "Kontrolle");
        tat(
            &mut p,
            json!({"tat":"seqMix","regler":{"hall.decaySeconds":null}}),
        )
        .unwrap();
        assert!(!mix(&p).unwrap().regler.contains_key("hall.decaySeconds"));
    }
}
