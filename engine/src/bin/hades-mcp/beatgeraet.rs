//! Hades-Beatgeräte für Agenten.
//!
//! Ein Werkzeug `beatgeraet` über den vorhandenen Routen: der Katalog aus `GET /beatgeraete`, die Geräte eines Projekts aus dem
//! kanonischen Stand, die Taten an `PUT /projekt?…&format=bearbeitung` und die Schrittzeilen als eine `notenAendern`-Tat.
//! Die Aufnahme von Kokytos steht in [`aufnahme`]. Grenzen und Notenregeln (Akzent ab, Grundstärke, Gate, Gleiten,
//! Trommeltonhöhe) liest es aus dem Katalog der Engine, nicht aus einer eigenen Kopie.

use std::collections::HashSet;

use serde_json::{Map, Value, json};

use crate::{Dienst, Recht, name_taugt, text_von, url_kodieren, werkzeug_fehler};

mod aufnahme;

/// Ein Schritt ist ein Sechzehntel bei 960 Ticks je Viertel.
const SCHRITT: i64 = 240;
/// So viele Schritte liest und schreibt das Werkzeug höchstens (16 Takte).
const SCHRITTE_MAX: usize = 256;
const TONNAMEN: [&str; 12] = [
    "C", "Cis", "D", "Dis", "E", "F", "Fis", "G", "Gis", "A", "Ais", "H",
];

pub fn recht(args: &Value) -> Recht {
    match args["aktion"].as_str() {
        Some("katalog" | "lesen") => Recht::Lesen,
        _ => Recht::Bearbeiten,
    }
}

pub fn schema() -> Value {
    json!({"type":"object","additionalProperties":false,"required":["aktion"],"properties":{
        "aktion":{"type":"string","enum":["katalog","lesen","anlegen","werte","preset","schritte","aufnahme","entfernen"]},
        "projekt":{"type":"string","description":"Name des Sequenzerprojekts (projekt_uebersicht)."},
        "erwartet":{"type":"string","description":"Revision aus beatgeraet lesen; jede schreibende Aktion braucht sie."},
        "art":{"type":"string","enum":["analogdrums","clubdrums","lightdrums","acidbass","monosynth","supersaw","transitionfx","choir","strings","brass","guitar","percussion","keys","wavetable","tutti","slicer","stringbass","phasesynth"],"description":"katalog: nur diese Geräteart ausführlich. anlegen: analogdrums (Kerberos), clubdrums (Thanatos: Club-Trommeln), lightdrums (Hypnos), acidbass (Charon), monosynth (Lethe), supersaw (Makaria: Akkorde und Flächen), transitionfx (Styx: Riser, Downlifter, Sweep, Ton-Riser, Drop, Impact), choir (Threnos: Chor aus Aufnahmen, mehrstimmig; Akkorde über sequenzer_noten), strings (Klotho: Geige und Streicher), brass (Misenos: Trompete und Blech), guitar (Tisiphone: E-Gitarre), percussion (Asphodelos: Schlagwerk mit zwölf Rollen für zeilen; sample.hit wählt je Rolle den Schlag), keys (Elpenor: Klavier und Orgel), wavetable (Phlegethon: zwei Wellentafeln für Bässe, Leads, Stabs und Flächen; phlegethon.table1/table2 wählen die Tafel, phlegethon.position1/position2 die Form darin, phlegethon.voiceMode ein- oder mehrstimmig). Bei den fünf von strings bis keys wählt sample.bank die Aufnahmen und sample.color die Spielart; jedes Preset nennt beide. tutti (Hekate: Chor, Streicher und Blech in einem Ton; hekate.choir, hekate.strings und hekate.brass mischen, Akkorde über sequenzer_noten). slicer (Kokytos: Schnipsel und Schleifen einer Aufnahme auf Tasten; nach anlegen lädt aufnahme sie, C2 spielt den ersten Schnipsel, slice.mode wählt Schnipsel, Ton oder Schleife). stringbass (Tantalos: Bass aus einer gespannten Saite, einstimmig; je härter der Anschlag, desto weiter schnellt der Ton hoch: tantalos.tensionSemitones, zurück in tantalos.relaxSeconds). phasesynth (Empusa: Phasenmodulation mit Biss für Leads, Stahlbass, Stabs und Schüsse, mehrstimmig; je härter der Anschlag, desto weiter reißt er auf: empusa.bite, empusa.biteSeconds; empusa.rebite beißt eine gehaltene Note im Takt neu, empusa.tooth wandert durch die Obertöne)."},
        "name":{"type":"string","description":"anlegen: Name des Geräts, 1 bis 40 Zeichen (Vorgabe Kerberos, Kerberos 2 …)."},
        "geraet":{"type":"string","description":"Gerätekennung geraet:… aus beatgeraet lesen."},
        "preset":{"type":"string","description":"anlegen: Werkspreset (Kennung aus katalog), Vorgabe das erste."},
        "vorlage":{"type":"string","enum":["saeurespur","breitespad","gitarrenwand"],"description":"anlegen, gitarrenwand nur mit guitar: Tisiphone mit dem Preset Wand, dahinter der Verzerrer mit Tiefschnitt 90 Hz und Höhenschnitt 5 kHz und ein Ausgang mit -8,5 dB. breitespad nur mit supersaw: Makaria mit dem Preset Breites Pad, dahinter die Bewegung als Chorus II (Mischung 0,45) und ein Send in den Clubhall. saeurespur nur mit acidbass: die Säurespur — Charon im Club-Kern ohne Drive, Verzerrer mit dem Rezept Knurrend (Mischung 0,6), Sends in Taktdelay und Clubhall, Taktdelay 3/16 und Hochpass im Rücklauf 300 Hz, wo das Projekt keine Werte trägt. Ein Rückgängig-Schritt."},
        "kennung":{"type":"string","description":"preset: Kennung des Werkspresets oder Name des eigenen Presets."},
        "quelle":{"type":"string","enum":["werk","eigen"],"description":"preset: Vorgabe werk."},
        "werte":{"type":"object","description":"werte: {rolle: {parameterkennung: wert}}, zum Beispiel {\"snare\":{\"snare.snappy\":0.85}}. Ein Ruf ist ein Rückgängig-Schritt; Begrenzungen kommen als Satz in hinweise. Die Kick von Thanatos zeichnest du: vcokick.curveMode 1, dann drei Punkte mit curveTime2 bis 4 (Anteil von sweepMs, 0 bis 1) und curveSemitones2 bis 4 (Halbtöne über dem Ton), dazwischen curveBend1 bis 4 (-1 bis 1, über null erst schnell). Sie beginnt bei sweepSemitones plus snapSemitones und landet nach sweepMs auf dem Ton."},
        "pegelDb":{"type":"object","description":"werte: {rolle: dB}, -60 bis 0; über 0 dB hebt dieses Werkzeug keine Spur."},
        "muster":{"type":"string","description":"lesen, schritte: Musterkennung; Vorgabe das gewählte Muster des globalen Sequenzers. werte, preset: schreibt in den eigenen Klang dieses Musters statt in den Grundklang (Klang je Muster; fehlt er, wird er als Kopie des Grundklangs angelegt). Ein-, Ausschalten und Übernehmen: projekt_transaktion mit musterKlang."},
        "zeilen":{"type":"object","description":"schritte: wie lesen sie zeigt. Trommeln je Rolle eine Zeile (. aus, x Schlag, X Akzent, # Schritt mit freien Noten unverändert lassen; Leerzeichen und | gruppieren). Charon, Lethe, Tantalos und Empusa: ton (je Schritt ein Name wie F2, Gis2, - hält den Ton, . Pause), akzent (X) und gleiten (x: der Ton gleitet in den nächsten). Kokytos ebenso mit ton: C2 ist Schnipsel 1, Cis2 Schnipsel 2 bis C4 Schnipsel 25, höhere über sequenzer_noten. Nur genannte Rollen ändern sich; alles ist EIN Rückgängig-Schritt."},
        "pfad":{"type":"string","description":"aufnahme (nur slicer): Audiodatei, genau wie bibliothek_suchen oder aufnahmen_finden sie nennt. Fehlt sie, gilt die geladene weiter und nur Fenster oder Teilung ändern sich."},
        "vonS":{"type":"number","minimum":0,"description":"aufnahme: Anfang des Fensters in Sekunden der Datei. Ohne vonS und bisS bleibt das Fenster, bei einer neuen Datei ist es die ganze; höchstens 32 s."},
        "bisS":{"type":"number","minimum":0,"description":"aufnahme: Ende des Fensters in Sekunden der Datei."},
        "teile":{"type":"integer","minimum":1,"maximum":64,"description":"aufnahme: so viele gleich lange Schnipsel."},
        "empfindlichkeit":{"type":"number","minimum":0,"maximum":1,"description":"aufnahme: teilt an Silben und Schlägen, größer findet mehr (Vorgabe 0,5). Eine neue Datei wird ohne teile und schlaegeS von selbst so geteilt."},
        "schlaegeS":{"type":"array","maxItems":64,"items":{"type":"number","minimum":0},"description":"aufnahme: eigene Teilung, die Schläge in Sekunden der Datei, wie lesen sie zeigt; der erste Schnipsel beginnt immer am Anfang des Fensters."},
        "leeren":{"type":"boolean","description":"aufnahme: true nimmt die Aufnahme heraus; Datei, Noten und Regler bleiben."},
        "spurenBehalten":{"type":"boolean","description":"entfernen: nur true (das Gerät geht, seine Spuren bleiben als gewöhnliche Spuren). Gerät samt Spuren und Noten nur über ueberschreiben beatgeraetEntfernen."}
    }})
}

/// Ergänzt `ueberschreiben` um `beatgeraetEntfernen` (wie `deckplan`).
pub(crate) fn ergaenze_schutz(name: &str, eintrag: &mut Value) {
    if name != "ueberschreiben" {
        return;
    }
    if let Some(aktionen) = eintrag
        .pointer_mut("/inputSchema/properties/aktion/enum")
        .and_then(Value::as_array_mut)
    {
        aktionen.push(json!("beatgeraetEntfernen"));
    }
    if let Some(p) = eintrag
        .pointer_mut("/inputSchema/properties")
        .and_then(Value::as_object_mut)
    {
        p.insert(
            "geraet".into(),
            json!({"type":"string","description":"beatgeraetEntfernen: Gerätekennung aus beatgeraet lesen; das Gerät geht samt seinen Spuren, deren Noten und Fahrten (projekt, erwartet)."}),
        );
        if let Some(text) = p
            .get("erwartet")
            .and_then(|e| e["description"].as_str())
            .map(str::to_owned)
        {
            p["erwartet"]["description"] = json!(format!(
                "{text} beatgeraetEntfernen: die Revision aus beatgeraet lesen."
            ));
        }
    }
}

/// Die Notenregeln aus dem Katalog.
#[derive(Clone, Copy)]
struct Regeln {
    akzent_ab: i64,
    grund: i64,
    gate: i64,
    gleiten: i64,
    trommel: i64,
}

fn regeln(katalog: &Value) -> Result<Regeln, String> {
    let zahl = |feld: &str| {
        katalog[feld]
            .as_i64()
            .ok_or_else(|| format!("Der Gerätekatalog nennt {feld} nicht"))
    };
    Ok(Regeln {
        akzent_ab: zahl("akzentAb")?,
        grund: zahl("grundstaerke")?,
        gate: zahl("gateNeuTicks")?,
        gleiten: zahl("gleitenUeberlappungTicks")?,
        trommel: zahl("trommelTonhoehe")?,
    })
}

fn art_def<'a>(katalog: &'a Value, art: &str) -> Option<&'a Value> {
    katalog["geraetearten"]
        .as_array()?
        .iter()
        .find(|a| a["art"] == art)
}

/// Die Tonrolle einer Geräteart: ihre Rolle mit Gate. Trommelgeräte haben keine; sie lesen und schreiben
/// Zeilen je Rolle.
fn tonrolle(def: Option<&Value>) -> Option<&str> {
    def?["rollen"]
        .as_array()?
        .iter()
        .find(|r| r.pointer("/spur/noteMode").and_then(Value::as_str) == Some("gate"))?["rolle"]
        .as_str()
}

fn liste(dokument: &Value) -> &[Value] {
    dokument
        .pointer("/extensions/beatgeraete/liste")
        .and_then(Value::as_array)
        .map_or(&[][..], Vec::as_slice)
}

fn spur<'a>(dokument: &'a Value, id: &str) -> Option<&'a Value> {
    dokument["tracks"]
        .as_array()?
        .iter()
        .find(|t| t["id"].as_str() == Some(id))
}

/// Das Muster: ausdrücklich genannt oder das gewählte des globalen Sequenzers;
/// Geräte gibt es nur dort.
fn muster<'a>(dokument: &'a Value, wunsch: Option<&str>) -> Result<&'a Value, String> {
    let global = &dokument["globalSequencer"];
    let id = match wunsch {
        Some(id) => id.to_owned(),
        None => global
            .pointer("/state/selectedPatternId")
            .and_then(Value::as_str)
            .or_else(|| {
                global
                    .pointer("/state/patternIds/0")
                    .and_then(Value::as_str)
            })
            .ok_or("Der globale Sequenzer hat kein gewähltes Muster; nenne muster")?
            .to_owned(),
    };
    let gefunden = dokument["patterns"]
        .as_array()
        .and_then(|p| p.iter().find(|m| m["id"].as_str() == Some(id.as_str())))
        .ok_or_else(|| format!("Das Muster {id:?} gibt es im Projekt nicht"))?;
    if global["id"].is_string() && gefunden["ownerId"] != global["id"] {
        return Err(format!(
            "Das Muster {id:?} gehört nicht dem globalen Sequenzer; Beatgeräte gibt es nur dort"
        ));
    }
    Ok(gefunden)
}

fn schrittzahl(muster: &Value) -> usize {
    let laenge = muster.pointer("/length/tick").and_then(Value::as_i64);
    laenge.map_or(16, |l| usize::try_from((l / SCHRITT).max(1)).unwrap_or(16))
}

fn start(note: &Value) -> (i64, u64) {
    (
        note.pointer("/start/tick")
            .and_then(Value::as_i64)
            .unwrap_or(0),
        note.pointer("/start/subTick")
            .and_then(Value::as_u64)
            .unwrap_or(0),
    )
}

fn ende(note: &Value) -> i64 {
    start(note).0
        + note
            .pointer("/duration/tick")
            .and_then(Value::as_i64)
            .unwrap_or(0)
}

fn anschlag(note: &Value) -> i64 {
    note["velocity"].as_i64().unwrap_or(100)
}

/// Die Noten einer Spur, nach Schritt sortiert: was genau auf einem Schrittanfang
/// beginnt, je Schritt; der Rest ist frei.
struct Schritte<'a> {
    je_schritt: Vec<Vec<&'a Value>>,
    frei: usize,
    alle: Vec<&'a Value>,
}

fn schritte<'a>(muster: &'a Value, spur: &str, n: usize) -> Schritte<'a> {
    let mut je_schritt = vec![Vec::new(); n];
    let mut frei = 0;
    let mut alle = Vec::new();
    for note in muster["notes"].as_array().into_iter().flatten() {
        if note["trackId"].as_str() != Some(spur) {
            continue;
        }
        alle.push(note);
        let (tick, sub) = start(note);
        let k = usize::try_from(tick / SCHRITT).unwrap_or(usize::MAX);
        if tick >= 0 && tick % SCHRITT == 0 && sub == 0 && k < n {
            je_schritt[k].push(note);
        } else {
            frei += 1;
        }
    }
    for bucket in &je_schritt {
        if bucket.len() > 1 {
            frei += bucket.len();
        }
    }
    alle.sort_by_key(|n| start(n));
    Schritte {
        je_schritt,
        frei,
        alle,
    }
}

fn trommel_zeichen(bucket: &[&Value], r: Regeln) -> char {
    match bucket {
        [] => '.',
        [note] if anschlag(note) >= r.akzent_ab => 'X',
        [_] => 'x',
        _ => '#',
    }
}

fn trommel_zeile(s: &Schritte, r: Regeln) -> String {
    s.je_schritt.iter().map(|b| trommel_zeichen(b, r)).collect()
}

pub(crate) fn tonname(tonhoehe: i64) -> String {
    let index = usize::try_from(tonhoehe.rem_euclid(12)).unwrap_or(0);
    format!("{}{}", TONNAMEN[index], tonhoehe.div_euclid(12) - 1)
}

fn tonhoehe_aus(name: &str) -> Option<i64> {
    let teilung = name.find(|c: char| c.is_ascii_digit() || c == '-')?;
    let (buchstaben, oktave) = name.split_at(teilung);
    let index = TONNAMEN
        .iter()
        .position(|t| t.eq_ignore_ascii_case(buchstaben))?;
    let oktave: i64 = oktave.parse().ok()?;
    Some((oktave + 1) * 12 + i64::try_from(index).ok()?)
}

/// Ein Schritt der Charonzeile.
#[derive(Clone, Debug, PartialEq)]
enum Ton {
    Pause,
    Halten,
    Frei,
    Note {
        tonhoehe: i64,
        akzent: bool,
        gleiten: bool,
    },
}

fn charon_lesen(s: &Schritte, r: Regeln) -> Vec<Ton> {
    let n = s.je_schritt.len();
    let mut ergebnis = Vec::with_capacity(n);
    let mut vorige: Option<&Value> = None;
    for (k, bucket) in s.je_schritt.iter().enumerate() {
        let anfang = i64::try_from(k).unwrap_or(0) * SCHRITT;
        match bucket.as_slice() {
            [note] => {
                let folgende = s.alle.iter().find(|m| start(m) > start(note));
                let gleiten = folgende.is_some_and(|m| ende(note) > start(m).0);
                ergebnis.push(Ton::Note {
                    tonhoehe: note["pitch"].as_i64().unwrap_or(0),
                    akzent: anschlag(note) >= r.akzent_ab,
                    gleiten,
                });
                vorige = Some(note);
            }
            [] if vorige.is_some_and(|v| ende(v) > anfang) => ergebnis.push(Ton::Halten),
            [] => {
                ergebnis.push(Ton::Pause);
                vorige = None;
            }
            _ => {
                ergebnis.push(Ton::Frei);
                vorige = None;
            }
        }
    }
    ergebnis
}

fn charon_zeilen(toene: &[Ton]) -> Value {
    let ton: Vec<String> = toene
        .iter()
        .map(|t| match t {
            Ton::Pause => ".".into(),
            Ton::Halten => "-".into(),
            Ton::Frei => "#".into(),
            Ton::Note { tonhoehe, .. } => tonname(*tonhoehe),
        })
        .collect();
    let markiert = |frage: fn(&Ton) -> bool, zeichen: char| -> String {
        toene
            .iter()
            .map(|t| if frage(t) { zeichen } else { '.' })
            .collect()
    };
    json!({
        "ton": ton.join(" "),
        "akzent": markiert(|t| matches!(t, Ton::Note { akzent: true, .. }), 'X'),
        "gleiten": markiert(|t| matches!(t, Ton::Note { gleiten: true, .. }), 'x'),
    })
}

fn zeichen_der_zeile(zeile: &str) -> Vec<char> {
    zeile
        .chars()
        .filter(|c| !c.is_whitespace() && *c != '|')
        .collect()
}

fn charon_parsen(zeilen: &Value, n: usize) -> Result<Vec<Ton>, String> {
    let ton = zeilen["ton"]
        .as_str()
        .ok_or("Charon braucht zeilen.ton: je Schritt ein Tonname, - oder .")?;
    let teile: Vec<&str> = ton.split_whitespace().filter(|t| *t != "|").collect();
    if teile.len() != n {
        return Err(format!(
            "zeilen.ton hat {} Schritte, das Muster {n}",
            teile.len()
        ));
    }
    let marken = |feld: &str, erlaubt: char| -> Result<Vec<bool>, String> {
        match zeilen.get(feld) {
            None | Some(Value::Null) => Ok(vec![false; n]),
            Some(Value::String(z)) => {
                let z = zeichen_der_zeile(z);
                if z.len() != n {
                    return Err(format!(
                        "zeilen.{feld} hat {} Schritte, das Muster {n}",
                        z.len()
                    ));
                }
                z.iter()
                    .map(|c| match *c {
                        '.' => Ok(false),
                        c if c.eq_ignore_ascii_case(&erlaubt) => Ok(true),
                        c => Err(format!(
                            "zeilen.{feld}: Zeichen {c:?} (erlaubt . und {erlaubt})"
                        )),
                    })
                    .collect()
            }
            Some(_) => Err(format!("zeilen.{feld} ist ein Text")),
        }
    };
    let akzent = marken("akzent", 'X')?;
    let gleiten = marken("gleiten", 'x')?;
    if let Some(feld) = zeilen.as_object().and_then(|o| {
        o.keys()
            .find(|k| !["ton", "akzent", "gleiten"].contains(&k.as_str()))
    }) {
        return Err(format!(
            "Charon kennt die Zeilen ton, akzent und gleiten, nicht {feld}"
        ));
    }
    let mut toene = Vec::with_capacity(n);
    for (k, teil) in teile.iter().enumerate() {
        let schritt = k + 1;
        let t = match *teil {
            "." => Ton::Pause,
            "#" => Ton::Frei,
            "-" => match toene.last() {
                Some(Ton::Note { .. } | Ton::Halten) => Ton::Halten,
                _ => return Err(format!("Schritt {schritt}: - hält nur einen Ton davor")),
            },
            name => {
                let tonhoehe = tonhoehe_aus(name).ok_or_else(|| {
                    format!("Schritt {schritt}: {name:?} ist kein Tonname (C, Cis, D, Dis, E, F, Fis, G, Gis, A, Ais, H mit Oktave, etwa F2)")
                })?;
                if !(24..=60).contains(&tonhoehe) {
                    return Err(format!(
                        "Schritt {schritt}: {name} liegt außerhalb von C1 bis C4 (MIDI 24 bis 60)"
                    ));
                }
                Ton::Note {
                    tonhoehe,
                    akzent: akzent[k],
                    gleiten: gleiten[k],
                }
            }
        };
        if !matches!(t, Ton::Note { .. }) && (akzent[k] || gleiten[k]) {
            return Err(format!(
                "Schritt {schritt}: Akzent und Gleiten gehören zu einem Ton"
            ));
        }
        toene.push(t);
    }
    Ok(toene)
}

/// Die neuen Charonnoten mit Anfangsschritt.
fn charon_noten(toene: &[Ton], r: Regeln) -> Result<Vec<(usize, i64, i64, i64)>, String> {
    let mut noten = Vec::new();
    for (k, t) in toene.iter().enumerate() {
        let Ton::Note {
            tonhoehe,
            akzent,
            gleiten,
        } = t
        else {
            continue;
        };
        let halten = toene[k + 1..]
            .iter()
            .take_while(|t| **t == Ton::Halten)
            .count();
        let folge = k + 1 + halten;
        let schritte = i64::try_from(halten).unwrap_or(0);
        let laenge = if *gleiten {
            match toene.get(folge) {
                Some(Ton::Note { .. }) => (schritte + 1) * SCHRITT + r.gleiten,
                None => return Err("Gleiten über das Musterende geht noch nicht".into()),
                Some(Ton::Pause) => {
                    return Err(format!(
                        "Schritt {}: Gleiten vor einer Pause geht nicht",
                        k + 1
                    ));
                }
                Some(_) => {
                    return Err(format!(
                        "Schritt {}: Gleiten in einen Schritt mit freien Noten geht nicht",
                        k + 1
                    ));
                }
            }
        } else {
            schritte * SCHRITT + r.gate
        };
        let staerke = if *akzent { 127 } else { r.grund };
        noten.push((k, *tonhoehe, laenge, staerke));
    }
    Ok(noten)
}

/// Die Presetherkunft eines Geräts für die Antwort: Ein Werkspreset, das das Projekt noch unter einer
/// früheren Kennung trägt, erscheint unter der heutigen. Der Katalog nennt frühere Kennungen nur als
/// Fingerabdruck (`frueher`); alles andere geht unverändert weiter.
fn preset_heute(def: Option<&Value>, preset: &Value) -> Value {
    let mut aus = preset.clone();
    let Some(kennung) = preset["kennung"]
        .as_str()
        .filter(|_| preset["quelle"] == "werk")
    else {
        return aus;
    };
    let abdruck = crate::sequenzer_klang::fingerabdruck(kennung);
    let werk = def.and_then(|d| d["presets"].as_array()).and_then(|ps| {
        ps.iter().find(|p| {
            p["kennung"] == kennung
                || p["frueher"]
                    .as_array()
                    .is_some_and(|f| f.iter().any(|x| x.as_str() == Some(abdruck.as_str())))
        })
    });
    if let Some(w) = werk {
        aus["kennung"] = w["kennung"].clone();
    }
    aus
}

fn geraet_lesen(dokument: &Value, katalog: &Value, geraet: &Value, m: &Value) -> Value {
    let art = geraet["art"].as_str().unwrap_or_default();
    let def = art_def(katalog, art);
    let r = regeln(katalog).ok();
    let n = schrittzahl(m);
    let mut rollen = Vec::new();
    let mut zeilen = Map::new();
    let mut frei_gesamt = 0;
    for platz in geraet["rollen"].as_array().into_iter().flatten() {
        let rolle = platz["rolle"].as_str().unwrap_or_default();
        let anzeige = def
            .and_then(|d| d["rollen"].as_array())
            .and_then(|rs| rs.iter().find(|x| x["rolle"] == rolle))
            .map(|x| x["anzeigename"].clone())
            .unwrap_or(Value::Null);
        let spur_id = platz["spur"].as_str().unwrap_or_default();
        let Some(track) = spur(dokument, spur_id) else {
            rollen.push(
                json!({"rolle":rolle,"anzeigename":anzeige,"spur":null,"hinweis":"ohne Spur"}),
            );
            continue;
        };
        let s = schritte(m, spur_id, n);
        frei_gesamt += s.frei;
        if let Some(r) = r {
            if tonrolle(def) == Some(rolle) {
                if let Value::Object(z) = charon_zeilen(&charon_lesen(&s, r)) {
                    zeilen.extend(z);
                }
            } else {
                zeilen.insert(rolle.into(), json!(trommel_zeile(&s, r)));
            }
        }
        let mut eintrag = json!({
            "rolle": rolle, "anzeigename": anzeige, "spur": spur_id, "spurName": track["name"],
            "klangart": track.pointer("/content/instrument/name"),
            "pegelDb": track.pointer("/channel/gainDb"),
            "werte": track.pointer("/content/instrument/parameters"),
            "noten": s.alle.len(), "frei": s.frei,
        });
        aufnahme::ergaenze_rolle(&mut eintrag, dokument, track);
        rollen.push(eintrag);
    }
    let mut eintrag = json!({
        "id": geraet["id"], "art": art, "name": geraet["name"],
        "anzeigename": def.map(|d| d["anzeigename"].clone()), "preset": preset_heute(def, &geraet["preset"]),
        "rollen": rollen, "zeilen": zeilen,
    });
    if def.is_none() {
        eintrag["hinweis"] = json!("Diese Fassung kennt diese Geräteart nicht");
    }
    if frei_gesamt > 0 {
        eintrag["hinweisFrei"] = json!(format!(
            "{frei_gesamt} Noten liegen nicht auf einem Schrittanfang oder teilen einen Schritt (#); schritte lässt sie stehen, bearbeiten in der Rolle oder mit sequenzer_noten"
        ));
    }
    eintrag
}

/// `weg` (Notenkennungen) und `setzen` (neue Noten) einer `notenAendern`-Tat.
type NotenTat = (Vec<Value>, Vec<Value>);

/// Die eine `notenAendern`-Tat zu den Schrittzeilen: `weg` und `setzen`, oder
/// `None`, wenn die Zeilen schon so stehen.
fn schritte_tat(
    dokument: &Value,
    katalog: &Value,
    geraet: &Value,
    m: &Value,
    zeilen: &Value,
    mut neue_id: impl FnMut() -> String,
) -> Result<Option<NotenTat>, String> {
    let r = regeln(katalog)?;
    let art = geraet["art"].as_str().unwrap_or_default();
    if art_def(katalog, art).is_none() {
        return Err("Diese Fassung kennt diese Geräteart nicht".into());
    }
    // Styx: Ein Übergang reicht über Takte und lebt von seiner Notenlänge; ein Schrittmuster mit Noten von
    // einem halben Schritt gäbe Fahrten, die sofort in ihre Fahne fallen.
    if art == "transitionfx" {
        return Err("Styx hat kein Schrittmuster: Übergänge reichen über Takte. Noten mit ihrer Länge setzt \
             sequenzer_noten (Riser bis zum Drop, styx.timeSeconds = Dauer der Fahrt); der Impact ist ein Schlag."
            .into());
    }
    // Threnos und Hekate singen Akkorde; eine Tonzeile fasst je Schritt nur einen Ton.
    let chor = match art {
        "choir" => Some(
            "Threnos hat kein Schrittmuster: Der Chor singt Akkorde. Noten mit ihrer Länge setzt sequenzer_noten (E2 bis E6, mehrere Töne auf demselben Schritt).",
        ),
        "tutti" => Some(
            "Hekate hat kein Schrittmuster: Der Satz spielt Akkorde. Noten mit ihrer Länge setzt sequenzer_noten (C2 bis C6, mehrere Töne auf demselben Schritt).",
        ),
        _ => None,
    };
    if let Some(satz) = chor {
        return Err(satz.into());
    }
    let zeilen_obj = zeilen
        .as_object()
        .filter(|o| !o.is_empty())
        .ok_or("schritte braucht zeilen als Objekt, wie lesen sie zeigt")?;
    let n = schrittzahl(m);
    if n > SCHRITTE_MAX {
        return Err(format!(
            "Das Muster hat {n} Schritte; schritte schreibt höchstens {SCHRITTE_MAX}"
        ));
    }
    let mut ids: HashSet<String> = m["notes"]
        .as_array()
        .into_iter()
        .flatten()
        .filter_map(|n| n["id"].as_str().map(str::to_owned))
        .collect();
    let mut frische_id = || {
        let mut id = neue_id();
        while ids.contains(&id) {
            id = neue_id();
        }
        ids.insert(id.clone());
        id
    };
    let plaetze: Vec<&Value> = geraet["rollen"].as_array().into_iter().flatten().collect();
    let spur_von = |rolle: &str| -> Result<(String, String), String> {
        let platz = plaetze
            .iter()
            .find(|p| p["rolle"] == rolle)
            .ok_or_else(|| format!("Das Gerät hat keine Rolle {rolle}"))?;
        let id = platz["spur"].as_str().unwrap_or_default().to_owned();
        let track =
            spur(dokument, &id).ok_or_else(|| format!("Die Rolle {rolle} hat keine Spur"))?;
        let modus = track
            .pointer("/content/instrument/noteMode")
            .and_then(Value::as_str)
            .unwrap_or("oneShot")
            .to_owned();
        Ok((id, modus))
    };
    let note = |id: String,
                spur: &str,
                k: usize,
                tonhoehe: i64,
                laenge: i64,
                staerke: i64,
                modus: &str| {
        json!({"id":id,"trackId":spur,"start":{"tick":i64::try_from(k).unwrap_or(0) * SCHRITT},
            "duration":{"tick":laenge},"pitch":tonhoehe,"velocity":staerke,"releaseVelocity":64,
            "mode":modus,"ratchet":1,"originalStart":null})
    };
    let mut weg = Vec::new();
    let mut setzen = Vec::new();
    if let Some(tonrolle) = tonrolle(art_def(katalog, art)) {
        let (spur_id, modus) = spur_von(tonrolle)?;
        let s = schritte(m, &spur_id, n);
        let wunsch = charon_parsen(zeilen, n)?;
        for (k, t) in wunsch.iter().enumerate() {
            if *t == Ton::Frei && s.je_schritt[k].len() < 2 {
                return Err(format!("Schritt {}: # steht nur, wo lesen # zeigt", k + 1));
            }
        }
        if wunsch == charon_lesen(&s, r) {
            return Ok(None);
        }
        let neu = charon_noten(&wunsch, r)?;
        for (bucket, t) in s.je_schritt.iter().zip(&wunsch) {
            if *t != Ton::Frei {
                weg.extend(bucket.iter().map(|n| n["id"].clone()));
            }
        }
        for (k, tonhoehe, laenge, staerke) in neu {
            setzen.push(note(
                frische_id(),
                &spur_id,
                k,
                tonhoehe,
                laenge,
                staerke,
                &modus,
            ));
        }
    } else {
        for (rolle, zeile) in zeilen_obj {
            let zeile = zeile
                .as_str()
                .ok_or_else(|| format!("zeilen.{rolle} ist ein Text wie x...x...x...x..."))?;
            let (spur_id, modus) = spur_von(rolle)?;
            let s = schritte(m, &spur_id, n);
            let zeichen = zeichen_der_zeile(zeile);
            if zeichen.len() != n {
                return Err(format!(
                    "zeilen.{rolle} hat {} Schritte, das Muster {n}",
                    zeichen.len()
                ));
            }
            for (k, c) in zeichen.iter().enumerate() {
                let bucket = &s.je_schritt[k];
                let jetzt = trommel_zeichen(bucket, r);
                if *c == jetzt {
                    continue;
                }
                match c {
                    '.' => {}
                    'x' | 'X' => {}
                    '#' => {
                        return Err(format!(
                            "zeilen.{rolle}, Schritt {}: # steht nur, wo lesen # zeigt",
                            k + 1
                        ));
                    }
                    c => {
                        return Err(format!(
                            "zeilen.{rolle}, Schritt {}: Zeichen {c:?} (erlaubt . x X #)",
                            k + 1
                        ));
                    }
                }
                weg.extend(bucket.iter().map(|n| n["id"].clone()));
                if *c != '.' {
                    let staerke = if *c == 'X' { 127 } else { r.grund };
                    setzen.push(note(
                        frische_id(),
                        &spur_id,
                        k,
                        r.trommel,
                        SCHRITT,
                        staerke,
                        &modus,
                    ));
                }
            }
        }
    }
    if weg.is_empty() && setzen.is_empty() {
        return Ok(None);
    }
    Ok(Some((weg, setzen)))
}

impl Dienst {
    pub(crate) fn beatgeraet(&self, args: &Value) -> Value {
        let aktion = args["aktion"].as_str().unwrap_or_default();
        let erlaubt: &[&str] = match aktion {
            "katalog" => &["aktion", "art"],
            "lesen" => &["aktion", "projekt", "muster"],
            "anlegen" => &[
                "aktion", "projekt", "erwartet", "art", "name", "preset", "vorlage",
            ],
            "werte" => &[
                "aktion", "projekt", "erwartet", "geraet", "werte", "pegelDb", "muster",
            ],
            "preset" => &[
                "aktion", "projekt", "erwartet", "geraet", "kennung", "quelle", "muster",
            ],
            "schritte" => &[
                "aktion", "projekt", "erwartet", "geraet", "muster", "zeilen",
            ],
            "aufnahme" => &[
                "aktion",
                "projekt",
                "erwartet",
                "geraet",
                "pfad",
                "vonS",
                "bisS",
                "teile",
                "empfindlichkeit",
                "schlaegeS",
                "leeren",
            ],
            "entfernen" => &["aktion", "projekt", "erwartet", "geraet", "spurenBehalten"],
            _ => {
                return werkzeug_fehler(
                    "beatgeraet kennt katalog, lesen, anlegen, werte, preset, schritte, aufnahme und entfernen",
                    self.kopf("", None, "ungueltig"),
                );
            }
        };
        if let Some(feld) = args
            .as_object()
            .and_then(|o| o.keys().find(|k| !erlaubt.contains(&k.as_str())))
        {
            return werkzeug_fehler(
                &format!(
                    "beatgeraet {aktion} kennt das Feld {feld} nicht; erlaubt: {}",
                    erlaubt.join(", ")
                ),
                self.kopf("", None, "ungueltig"),
            );
        }
        if aktion == "katalog" {
            return match self.geraetekatalog() {
                Ok(k) => self.werkzeug_ok("", None, "ok", katalog_kurz(&k, args["art"].as_str())),
                Err(e) => e,
            };
        }
        let Some(projekt) = text_von(args, "projekt") else {
            return werkzeug_fehler(
                &format!("beatgeraet {aktion} braucht projekt"),
                self.kopf("", None, "unvollstaendig"),
            );
        };
        if aktion == "lesen" {
            return self.beatgeraete_lesen(&projekt, args["muster"].as_str());
        }
        let Some(erwartet) = text_von(args, "erwartet") else {
            return werkzeug_fehler(
                &format!("beatgeraet {aktion} braucht erwartet: die Revision aus beatgeraet lesen"),
                self.kopf(&projekt, None, "unvollstaendig"),
            );
        };
        let geraet = text_von(args, "geraet");
        if aktion != "anlegen" && geraet.is_none() {
            return werkzeug_fehler(
                &format!("beatgeraet {aktion} braucht geraet: die Kennung aus beatgeraet lesen"),
                self.kopf(&projekt, None, "unvollstaendig"),
            );
        }
        let rumpf = match aktion {
            "anlegen" => {
                if let Some(vorlage) = args.get("vorlage")
                    && vorlage != "saeurespur"
                    && vorlage != "breitespad"
                    && vorlage != "gitarrenwand"
                {
                    return werkzeug_fehler(
                        "vorlage kennt nur saeurespur (die Säurespur, mit art acidbass), breitespad (das breite Pad, mit art supersaw) und gitarrenwand (die verzerrte Gitarre, mit art guitar); geschrieben wurde nichts",
                        self.kopf(&projekt, None, "ungueltig"),
                    );
                }
                let mut r = json!({"tat":"geraetAnlegen","besitzer":"global","art":args["art"]});
                for feld in ["name", "preset", "vorlage"] {
                    if let Some(w) = args.get(feld) {
                        r[feld] = w.clone();
                    }
                }
                r
            }
            "werte" => {
                if let Some(zu_laut) = args["pegelDb"].as_object().and_then(|p| {
                    p.iter().find(|(_, w)| {
                        w.as_f64()
                            .is_some_and(|db| db > crate::sequenzer_klang::PEGEL_MAX_DB)
                    })
                }) {
                    return werkzeug_fehler(
                        &format!(
                            "pegelDb {}: über 0 dB hebt dieses Werkzeug keine Spur; geschrieben wurde nichts",
                            zu_laut.0
                        ),
                        self.kopf(&projekt, None, "abgelehnt"),
                    );
                }
                let mut r = json!({"tat":"geraetWerte","geraet":geraet,"werte":args.get("werte").cloned().unwrap_or_else(|| json!({}))});
                if let Some(p) = args.get("pegelDb") {
                    r["pegelDb"] = p.clone();
                }
                // Klang je Muster: in den Satz dieses Musters statt in den Grundklang.
                if let Some(m) = args.get("muster") {
                    r["muster"] = m.clone();
                }
                r
            }
            "preset" => {
                let mut r = json!({"tat":"geraetPreset","geraet":geraet,
                    "quelle":args.get("quelle").cloned().unwrap_or_else(|| json!("werk")),"kennung":args["kennung"]});
                if let Some(m) = args.get("muster") {
                    r["muster"] = m.clone();
                }
                r
            }
            "schritte" => return self.beatgeraet_schritte(&projekt, &erwartet, args),
            "aufnahme" => {
                let geraet = geraet.unwrap_or_default();
                return self.beatgeraet_aufnahme(&projekt, &erwartet, &geraet, args);
            }
            _ => {
                if args["spurenBehalten"] != true {
                    return werkzeug_fehler(
                        "entfernen nimmt hier nur das Gerät und lässt seine Spuren stehen (spurenBehalten: true). \
                         Gerät samt Spuren und Noten nimmt nur ueberschreiben mit aktion beatgeraetEntfernen; \
                         dort fragt der Host den Menschen. Geschrieben wurde nichts.",
                        self.kopf(&projekt, None, "ueberschreiben_noetig"),
                    );
                }
                json!({"tat":"geraetEntfernen","geraet":geraet,"spurenBehalten":true})
            }
        };
        self.geraet_tat(&projekt, &erwartet, &rumpf, None)
    }

    /// `ueberschreiben` mit `beatgeraetEntfernen`: das Gerät samt Spuren, Noten und
    /// Fahrten.
    pub(crate) fn beatgeraet_entfernen_erzwungen(&self, args: &Value) -> Value {
        let (Some(projekt), Some(erwartet), Some(geraet)) = (
            text_von(args, "projekt"),
            text_von(args, "erwartet"),
            text_von(args, "geraet"),
        ) else {
            return werkzeug_fehler(
                "beatgeraetEntfernen braucht projekt, erwartet und geraet aus beatgeraet lesen",
                self.kopf("", None, "unvollstaendig"),
            );
        };
        let (dokument, revision) = match self.kanonisch(&projekt) {
            Ok(d) => d,
            Err(e) => return e,
        };
        if revision != erwartet {
            return werkzeug_fehler(
                "Der Projektstand hat sich geändert. Lies beatgeraet lesen neu; geschrieben wurde nichts",
                self.kopf(&projekt, Some(&revision), "konflikt"),
            );
        }
        let Some(eintrag) = liste(&dokument).iter().find(|g| g["id"] == geraet.as_str()) else {
            return werkzeug_fehler(
                &format!("Das Gerät {geraet} gibt es im Projekt nicht"),
                self.kopf(&projekt, Some(&revision), "nicht_gefunden"),
            );
        };
        let spuren: Vec<&str> = eintrag["rollen"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| r["spur"].as_str())
            .collect();
        let noten = dokument["patterns"]
            .as_array()
            .into_iter()
            .flatten()
            .flat_map(|m| m["notes"].as_array().into_iter().flatten())
            .filter(|n| n["trackId"].as_str().is_some_and(|t| spuren.contains(&t)))
            .count();
        let namen: Vec<Value> = spuren
            .iter()
            .filter_map(|s| spur(&dokument, s))
            .map(|t| t["name"].clone())
            .collect();
        let fahrten = dokument["automation"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|a| a["targetId"].as_str().is_some_and(|t| spuren.contains(&t)))
            .count();
        let vorher = json!({"name":eintrag["name"],"art":eintrag["art"],"spuren":namen,
            "noten":noten,"fahrten":fahrten});
        self.geraet_tat(
            &projekt,
            &erwartet,
            &json!({"tat":"geraetEntfernen","geraet":geraet,"spurenBehalten":false}),
            Some(json!({ "vorher": vorher })),
        )
    }

    pub(crate) fn geraetekatalog(&self) -> Result<Value, Value> {
        match self.motor.hole("/beatgeraete") {
            Ok(a) if a.status == 200 => Ok(a.wert()),
            Ok(a) => Err(werkzeug_fehler(
                &format!(
                    "Der Gerätekatalog ist nicht lesbar (Status {}): {}",
                    a.status,
                    a.rumpf.trim()
                ),
                self.kopf("", None, "abgelehnt"),
            )),
            Err(e) => Err(self.motor_fehler("", &e)),
        }
    }

    fn beatgeraete_lesen(&self, projekt: &str, muster_wunsch: Option<&str>) -> Value {
        let katalog = match self.geraetekatalog() {
            Ok(k) => k,
            Err(e) => return e,
        };
        let (dokument, revision) = match self.kanonisch(projekt) {
            Ok(d) => d,
            Err(e) => return e,
        };
        let m = match muster(&dokument, muster_wunsch) {
            Ok(m) => m,
            Err(satz) => {
                return werkzeug_fehler(
                    &satz,
                    self.kopf(projekt, Some(&revision), "nicht_gefunden"),
                );
            }
        };
        let geraete: Vec<Value> = liste(&dokument)
            .iter()
            .map(|g| geraet_lesen(&dokument, &katalog, g, m))
            .collect();
        self.werkzeug_ok(
            projekt,
            Some(&revision),
            "ok",
            json!({
                "muster": {"id": m["id"], "name": m["name"], "schritte": schrittzahl(m)},
                "geraete": geraete,
                "regeln": "x Schlag, X Akzent (Anschlag ab Katalog akzentAb), . aus, # Schritt mit freien Noten; Charon: Tonname, - hält, x in gleiten gleitet in den nächsten Ton",
            }),
        )
    }

    fn beatgeraet_schritte(&self, projekt: &str, erwartet: &str, args: &Value) -> Value {
        let katalog = match self.geraetekatalog() {
            Ok(k) => k,
            Err(e) => return e,
        };
        let (dokument, revision) = match self.kanonisch(projekt) {
            Ok(d) => d,
            Err(e) => return e,
        };
        if revision != erwartet {
            return werkzeug_fehler(
                "Der Projektstand hat sich geändert. Lies beatgeraet lesen neu; geschrieben wurde nichts",
                self.kopf(projekt, Some(&revision), "konflikt"),
            );
        }
        let geraet_id = args["geraet"].as_str().unwrap_or_default();
        let Some(geraet) = liste(&dokument).iter().find(|g| g["id"] == geraet_id) else {
            return werkzeug_fehler(
                &format!("Das Gerät {geraet_id} gibt es im Projekt nicht"),
                self.kopf(projekt, Some(&revision), "nicht_gefunden"),
            );
        };
        let m = match muster(&dokument, args["muster"].as_str()) {
            Ok(m) => m,
            Err(satz) => {
                return werkzeug_fehler(
                    &satz,
                    self.kopf(projekt, Some(&revision), "nicht_gefunden"),
                );
            }
        };
        let tat = schritte_tat(&dokument, &katalog, geraet, m, &args["zeilen"], || {
            format!("note:{}-{}", self.sitzungs_id, self.naechste_nummer())
        });
        match tat {
            Err(satz) => werkzeug_fehler(
                &format!("{satz}; geschrieben wurde nichts"),
                self.kopf(projekt, Some(&revision), "ungueltig"),
            ),
            Ok(None) => self.werkzeug_ok(
                projekt,
                Some(&revision),
                "unveraendert",
                json!({"muster": m["id"], "geraet": geraet_id}),
            ),
            Ok(Some((weg, setzen))) => {
                let rumpf = json!({"tat":"notenAendern","ziel":{"muster":m["id"]},"geltung":"quelle",
                    "weg":weg,"setzen":setzen});
                let mehr = json!({"muster": m["id"], "geraet": geraet_id,
                    "notenWeg": weg.len(), "notenNeu": setzen.len()});
                self.geraet_tat(projekt, erwartet, &rumpf, Some(mehr))
            }
        }
    }

    /// Eine Tat an `PUT /projekt?…&format=bearbeitung`; die Quittung trägt, was
    /// die Engine zur Tat sagt (`geraet`, `spuren`, `werte`, `hinweise` …).
    fn geraet_tat(
        &self,
        projekt: &str,
        erwartet: &str,
        rumpf: &Value,
        mehr: Option<Value>,
    ) -> Value {
        if !name_taugt(projekt) {
            return werkzeug_fehler(
                "Ein Projektname besteht aus Buchstaben, Ziffern, Leerzeichen, _ und - und ist hoechstens 64 Zeichen lang.",
                self.kopf(projekt, None, "name_verboten"),
            );
        }
        let pfad = format!(
            "/projekt?name={}&format=bearbeitung&erwartet={}&sitzung={}",
            url_kodieren(projekt),
            url_kodieren(erwartet),
            self.sitzung
        );
        let antwort = match self.motor.setze(&pfad, &rumpf.to_string()) {
            Ok(a) => a,
            Err(e) => return self.motor_fehler(projekt, &e),
        };
        let inhalt = antwort.wert();
        match antwort.status {
            200 => {
                let mut ergebnis = json!({"tat": rumpf["tat"]});
                for feld in [
                    "geraet",
                    "spuren",
                    "werte",
                    "pegelDb",
                    "hinweise",
                    "spurenBehalten",
                    "muster",
                    "eigenerKlangAngelegt",
                    "schritt",
                    "bearbeitung",
                    "rueckgaengig",
                    "varianteVon",
                    "editRevision",
                ] {
                    if let Some(w) = inhalt.get(feld) {
                        ergebnis[feld] = w.clone();
                    }
                }
                if let Some(m) = inhalt.get("material") {
                    ergebnis["aufnahme"] = aufnahme::aus_quittung(m);
                }
                if let Some(Value::Object(m)) = mehr {
                    for (k, w) in m {
                        ergebnis[k.as_str()] = w;
                    }
                }
                let name = inhalt["projekt"].as_str().unwrap_or(projekt);
                self.werkzeug_ok(name, inhalt["revision"].as_str(), "geschrieben", ergebnis)
            }
            409 => werkzeug_fehler(
                "Am Projekt wurde inzwischen gearbeitet; lies beatgeraet lesen neu. Geschrieben wurde nichts",
                self.kopf(projekt, inhalt["revision"].as_str(), "konflikt"),
            ),
            status => {
                let satz = inhalt["message"]
                    .as_str()
                    .map_or_else(|| antwort.rumpf.trim().to_owned(), str::to_owned);
                werkzeug_fehler(
                    &format!(
                        "Die Engine lehnt {} ab: {satz}",
                        rumpf["tat"].as_str().unwrap_or("die Tat")
                    ),
                    self.mit_kopf(
                        projekt,
                        Some(erwartet),
                        "abgelehnt",
                        json!({"httpStatus": status}),
                    ),
                )
            }
        }
    }
}

/// Ohne `art` nur die Übersicht (der volle Katalog ist rund 40 KB); mit `art`
/// die Geräteart samt den Parametertafeln ihrer Klangarten.
fn katalog_kurz(katalog: &Value, art: Option<&str>) -> Value {
    let arten = katalog["geraetearten"]
        .as_array()
        .map_or(&[][..], Vec::as_slice);
    let regeln = json!({
        "akzentAb": katalog["akzentAb"], "grundstaerke": katalog["grundstaerke"],
        "gateNeuTicks": katalog["gateNeuTicks"], "gleitenUeberlappungTicks": katalog["gleitenUeberlappungTicks"],
        "trommelTonhoehe": katalog["trommelTonhoehe"],
    });
    if let Some(art) = art {
        let Some(def) = arten.iter().find(|a| a["art"] == art) else {
            return json!({"regeln": regeln, "geraetearten": []});
        };
        let klangarten: HashSet<&str> = def["rollen"]
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(|r| r["klangart"].as_str())
            .collect();
        let tafeln: Vec<&Value> = katalog["klangarten"]
            .as_array()
            .into_iter()
            .flatten()
            .filter(|k| k["name"].as_str().is_some_and(|n| klangarten.contains(n)))
            .collect();
        return json!({"regeln": regeln, "geraetearten": [def], "klangarten": tafeln});
    }
    let kurz: Vec<Value> = arten
        .iter()
        .map(|a| {
            json!({"art": a["art"], "anzeigename": a["anzeigename"], "untertitel": a["untertitel"],
                "rollen": a["rollen"].as_array().into_iter().flatten().map(|r| r["rolle"].clone()).collect::<Vec<_>>(),
                "presets": a["presets"].as_array().into_iter().flatten()
                    .map(|p| json!({"kennung": p["kennung"], "name": p["name"]})).collect::<Vec<_>>()})
        })
        .collect();
    json!({"regeln": regeln, "geraetearten": kurz,
        "hinweis": "Parameter mit Bereich: katalog mit art"})
}

#[cfg(test)]
mod tests;
