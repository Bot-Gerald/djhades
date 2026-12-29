//! Dokument plus Änderung = neues Dokument.
//!
//! Der Anwender hier ist die Rust-Fassung von `ui/js/seq-aenderung.js`. Beide prüfen sich an derselben
//! Vertragsdatei; hier stehen die Zufallsfolgen und die Kontrollen.

use super::*;
use crate::projekt::{MusicalTime, TrackContent};
use serde_json::{Map, json};

// ── Der Anwender ─────────────────────────────────────────────────────────────────────────────────────────────────

/// Wendet eine Änderung auf ein Dokument an. Streng: Was nicht passt, ist ein Fehler — wer ihn bekommt, liest neu.
pub(crate) fn anwenden(dokument: &Value, aenderung: &Value) -> Result<Value, String> {
    auf_objekt(
        dokument,
        aenderung.get("felder").ok_or("Änderung ohne felder")?,
    )
}

/// `Ok(None)`: Der Schlüssel ist fort.
fn auf_wert(alt: Option<&Value>, knoten: &Value) -> Result<Option<Value>, String> {
    let k = knoten
        .as_object()
        .filter(|k| k.len() == 1)
        .ok_or("Ein Knoten trägt genau eine Art")?;
    let (art, inhalt) = k.iter().next().expect("eine Art");
    let da = || alt.ok_or_else(|| format!("{art} auf etwas, das es nicht gibt"));
    match art.as_str() {
        "wert" => Ok(Some(inhalt.clone())),
        "fehlt" => da().map(|_| None),
        "felder" => auf_objekt(da()?, inhalt).map(Some),
        "liste" => auf_liste(da()?, inhalt).map(Some),
        andere => Err(format!("unbekannter Knoten {andere}")),
    }
}

fn auf_objekt(alt: &Value, felder: &Value) -> Result<Value, String> {
    let mut aus: Map<String, Value> = alt
        .as_object()
        .ok_or("felder auf einem Nicht-Objekt")?
        .clone();
    for (name, knoten) in felder.as_object().ok_or("felder ist kein Objekt")? {
        match auf_wert(alt.get(name), knoten)? {
            Some(neu) => aus.insert(name.clone(), neu),
            None => aus.remove(name),
        };
    }
    Ok(Value::Object(aus))
}

fn auf_liste(alt: &Value, liste: &Value) -> Result<Value, String> {
    let texte = |feld: &str| -> Vec<&str> {
        liste
            .get(feld)
            .and_then(Value::as_array)
            .into_iter()
            .flatten()
            .filter_map(Value::as_str)
            .collect()
    };
    let mut weg: HashSet<&str> = texte("weg").into_iter().collect();
    let leer = Map::new();
    let aendern = liste
        .get("aendern")
        .and_then(Value::as_object)
        .unwrap_or(&leer);
    let mut offen: HashSet<&str> = aendern.keys().map(String::as_str).collect();
    let mut bleibt = Vec::new();
    for eintrag in alt.as_array().ok_or("liste auf einer Nicht-Liste")? {
        let id = eintrag
            .get("id")
            .and_then(Value::as_str)
            .ok_or("Eintrag ohne Kennung")?;
        if weg.remove(id) {
            continue;
        }
        bleibt.push(match aendern.get(id) {
            None => eintrag.clone(),
            Some(knoten) => {
                offen.remove(id);
                auf_wert(Some(eintrag), knoten)?.ok_or("Ein Eintrag verschwindet über weg")?
            }
        });
    }
    if !weg.is_empty() || !offen.is_empty() {
        return Err(format!("unbekannte Einträge {weg:?} {offen:?}"));
    }
    let anzahl = liste
        .get("anzahl")
        .and_then(Value::as_u64)
        .ok_or("liste ohne anzahl")? as usize;
    let dazu = liste.get("neu").and_then(Value::as_array);
    let mut neu = dazu.into_iter().flatten().peekable();
    let mut stehen = bleibt.into_iter();
    let mut aus = Vec::with_capacity(anzahl);
    while aus.len() < anzahl {
        if neu
            .peek()
            .is_some_and(|paar| paar[0].as_u64() == Some(aus.len() as u64))
        {
            aus.push(neu.next().expect("eben gesehen")[1].clone());
        } else {
            aus.push(stehen.next().ok_or("zu wenige Einträge")?);
        }
    }
    if neu.next().is_some() || stehen.next().is_some() {
        return Err("zu viele Einträge".into());
    }
    let folge = texte("folge");
    if !folge.is_empty() {
        let mut nach_id: HashMap<String, Value> = aus
            .drain(..)
            .map(|e| (e["id"].as_str().unwrap_or_default().to_string(), e))
            .collect();
        for id in folge {
            aus.push(nach_id.remove(id).ok_or("folge nennt Unbekanntes")?);
        }
        if !nach_id.is_empty() {
            return Err("folge nennt nicht alle".into());
        }
    }
    Ok(Value::Array(aus))
}

/// Ein Abdruck, den Rust und JavaScript gleich rechnen. Er steht im Vertrag statt des ganzen Dokuments je Schritt.
pub(crate) fn abdruck(wert: &Value) -> String {
    struct Lauf(u32);
    impl Lauf {
        fn bytes(&mut self, bytes: &[u8]) {
            for b in bytes {
                self.0 = (self.0 ^ u32::from(*b)).wrapping_mul(0x0100_0193);
            }
        }
        fn text(&mut self, art: u8, text: &str) {
            self.bytes(&[art]);
            self.bytes(text.as_bytes());
            self.bytes(&[0]);
        }
        fn wert(&mut self, wert: &Value) {
            match wert {
                Value::Null => self.bytes(b"n"),
                Value::Bool(b) => self.bytes(if *b { b"t" } else { b"f" }),
                Value::Number(n) => {
                    // `+ 0.0` macht aus -0 eine 0: JavaScript schreibt beide gleich.
                    let zahl = n.as_f64().unwrap_or(0.0) + 0.0;
                    self.bytes(b"z");
                    self.bytes(&zahl.to_le_bytes());
                }
                Value::String(s) => self.text(b's', s),
                Value::Array(liste) => {
                    self.bytes(b"[");
                    liste.iter().for_each(|e| self.wert(e));
                    self.bytes(b"]");
                }
                Value::Object(felder) => {
                    self.bytes(b"{");
                    for (k, v) in felder {
                        self.text(b'k', k);
                        self.wert(v);
                    }
                    self.bytes(b"}");
                }
            }
        }
    }
    let mut lauf = Lauf(0x811c_9dc5);
    lauf.wert(wert);
    format!("{:08x}", lauf.0)
}

// ── Ein Projekt mit allem, was in Listen steht ───────────────────────────────────────────────────────────────────

fn reiches_projekt() -> Project {
    let mut alle = vec![vec![vec![false; 16]; 4]; 8];
    for (stimme, zeile) in alle[0].iter_mut().enumerate() {
        for schritt in zeile.iter_mut().step_by(stimme + 2) {
            *schritt = true;
        }
    }
    let migriert = |roh: Value, name: &str| {
        crate::projekt::migration::migrate(&roh, name).expect("migrierbar")
    };
    let mut p = migriert(
        json!({"sequenzer":{"stimmen":4,"bpm":120,"musterAlle":alle}}),
        "aenderung-sequenzer",
    );
    let schnitt = migriert(
        json!({"v":2,"tempo":120,"spuren":[{"name":"A"},{"name":"B"}],"clips":[
            {"id":"a","pfad":"a.wav","spur":0,"startTakt":0,"laengeTakte":1},
            {"id":"b","pfad":"b.wav","spur":1,"startTakt":1,"laengeTakte":2}]}),
        "aenderung-schnitt",
    );
    p.sources.extend(schnitt.sources);
    p.tracks.extend(schnitt.tracks);
    p.clips.extend(schnitt.clips);
    p.arrangements.extend(schnitt.arrangements);
    let spur = p.tracks[0].id.0.clone();
    for i in 0..3 {
        p.automation.push(
            serde_json::from_value(json!({"id":format!("bahn:{i}"),"targetId":spur,
                "parameter":"filter.baseHz","enabled":true,"mode":"read","points":[
                    {"id":format!("punkt:{i}:0"),"at":{"tick":0,"subTick":0},"value":0.25,"curve":"linear"},
                    {"id":format!("punkt:{i}:1"),"at":{"tick":960,"subTick":7},"value":0.75,"curve":"linear"}]}))
            .expect("Bahn"),
        );
    }
    p.extensions.insert(
        "beatgeraete".into(),
        json!({"geraete":[
            {"id":"g:1","name":"Eins","rollen":{"bass":{"spur":spur,"werte":{"filter.resonance":0.5}}}},
            {"id":"g:2","name":"Zwei","rollen":{}}],"liste":[1,2,3]}),
    );
    p
}

/// Prüft eine Änderung in beiden Richtungen und liefert den Text der Hinrichtung.
fn pruefe(alt: &Project, neu: &Project) -> String {
    let baum = |p: &Project| serde_json::to_value(p).expect("darstellbar");
    let mut hin = String::new();
    for (von, nach) in [(neu, alt), (alt, neu)] {
        hin = als_json(von, nach, "r1", "r2").expect("darstellbar");
        let aenderung: Value =
            serde_json::from_str(&hin).unwrap_or_else(|e| panic!("kein JSON ({e}): {hin}"));
        let angewendet = anwenden(&baum(von), &aenderung)
            .unwrap_or_else(|e| panic!("nicht anwendbar ({e}): {hin}"));
        assert_eq!(angewendet, baum(nach), "Änderung: {hin}");
    }
    hin
}

// ── Zufallsfolgen ────────────────────────────────────────────────────────────────────────────────────────────────

/// Zufall mit festem Startwert: Fällt ein Lauf, fällt er wieder.
struct Wuerfel(u64);

impl Wuerfel {
    fn zahl(&mut self, unter: usize) -> usize {
        self.0 ^= self.0 << 13;
        self.0 ^= self.0 >> 7;
        self.0 ^= self.0 << 17;
        (self.0.wrapping_mul(0x2545_F491_4F6C_DD1D) >> 33) as usize % unter
    }
}

/// Ein zufälliger Griff an einer Liste: entfernen, einsetzen (selten mit doppelter Kennung), tauschen, ändern.
fn griff_an_liste<T: Clone>(
    w: &mut Wuerfel,
    liste: &mut Vec<T>,
    umbenennen: impl FnOnce(&mut T),
    aendern: impl FnOnce(&mut T),
) {
    if liste.is_empty() {
        return;
    }
    let i = w.zahl(liste.len());
    match w.zahl(12) {
        0..=2 if liste.len() > 1 => {
            liste.remove(i);
        }
        3..=5 => {
            let mut dazu = liste[i].clone();
            umbenennen(&mut dazu);
            liste.insert(w.zahl(liste.len() + 1), dazu);
        }
        6 => {
            let j = w.zahl(liste.len());
            liste.swap(i, j);
        }
        7 => {
            let n = w.zahl(liste.len());
            liste.rotate_left(n);
        }
        8 if w.zahl(4) == 0 => {
            let doppelt = liste[i].clone();
            liste.push(doppelt);
        }
        _ => aendern(&mut liste[i]),
    }
}

/// Dasselbe an den Erweiterungen, die das Modell als JSON hält.
fn griff_an_json(w: &mut Wuerfel, wert: &mut Value, nr: u32) {
    match wert {
        Value::Object(o) if !o.is_empty() => {
            let schluessel: Vec<String> = o.keys().cloned().collect();
            let k = &schluessel[w.zahl(schluessel.len())];
            match w.zahl(6) {
                0 => {
                    o.insert(format!("neu{nr}"), json!({"id":format!("x{nr}"),"wert":nr}));
                }
                // Die Kennung bleibt: Ohne sie wäre es kein Eintrag mehr.
                1 if k != "id" => {
                    o.remove(k);
                }
                _ if k != "id" => griff_an_json(w, o.get_mut(k).expect("Schlüssel"), nr),
                _ => {}
            }
        }
        Value::Array(liste) if liste.iter().all(|e| e.get("id").is_some()) => griff_an_liste(
            w,
            liste,
            |e| e["id"] = json!(format!("e{nr}")),
            |e| e["name"] = json!(format!("Name {nr}")),
        ),
        andere => *andere = json!(nr),
    }
}

fn griff(w: &mut Wuerfel, p: &mut Project, nr: u32) {
    let id = |art: &str| ObjectId(format!("{art}:neu{nr}"));
    match w.zahl(16) {
        0..=5 => {
            let m = w.zahl(p.patterns.len());
            griff_an_liste(
                w,
                &mut p.patterns[m].notes,
                |n| n.id = id("note"),
                |n| {
                    n.velocity = n.velocity % 127 + 1;
                    n.start = MusicalTime {
                        tick: i64::from(nr),
                        sub_tick: 3,
                    };
                },
            );
        }
        6 => griff_an_liste(
            w,
            &mut p.patterns,
            |m| m.id = id("muster"),
            |m| {
                m.name = format!("Muster {nr}");
                m.groove.swing = 0.5 + f64::from(nr % 7) / 100.0;
            },
        ),
        7 => griff_an_liste(
            w,
            &mut p.tracks,
            |t| t.id = id("spur"),
            |t| {
                t.channel.gain_db = -f64::from(nr % 40) / 3.0;
                if let TrackContent::Instrument { instrument } = &mut t.content {
                    instrument
                        .parameters
                        .insert("klang".into(), json!({"nr":nr}));
                }
            },
        ),
        8 => griff_an_liste(
            w,
            &mut p.automation,
            |b| b.id = id("bahn"),
            |b| b.points[0].value = f64::from(nr % 10) / 10.0,
        ),
        9 => griff_an_liste(w, &mut p.clips, |c| c.id = id("clip"), |c| c.gain_db -= 0.1),
        10 => griff_an_liste(
            w,
            &mut p.sources,
            |s| s.id = id("quelle"),
            |s| s.location = format!("{nr}.wav"),
        ),
        11 => griff_an_liste(
            w,
            &mut p.arrangements,
            |a| a.id = id("arr"),
            |a| a.track_ids.reverse(),
        ),
        12 => {
            let z = &mut p.global_sequencer.as_mut().expect("global").state;
            z.chain.push(crate::projekt::PatternRepeat::new(
                z.pattern_ids[0].clone(),
                nr % 4 + 1,
            ));
            z.chain_enabled = !z.chain_enabled;
        }
        13 => p.tempo = crate::projekt::TempoMap::constant(100.0 + f64::from(nr % 50) / 7.0),
        _ => {
            let mut e = Value::Object(std::mem::take(&mut p.extensions).into_iter().collect());
            griff_an_json(w, &mut e, nr);
            if let Value::Object(e) = e {
                p.extensions = e.into_iter().collect();
            }
        }
    }
}

/// Die Regel für beliebige Folgen: Was immer zwischen zwei Ständen liegt, die Änderung führt vom einen zum anderen und
/// zurück. Kein Fall ist von Hand gewählt; der Startwert steht fest.
#[test]
fn dokument_plus_aenderung_ist_das_neue_dokument_auch_nach_zufallsfolgen() {
    let mut nr = 0;
    for saat in 1..=12u64 {
        let mut w = Wuerfel(saat.wrapping_mul(0x9E37_79B9_7F4A_7C15));
        let mut jetzt = reiches_projekt();
        for _ in 0..25 {
            let alt = jetzt.clone();
            for _ in 0..=w.zahl(5) {
                nr += 1;
                griff(&mut w, &mut jetzt, nr);
            }
            pruefe(&alt, &jetzt);
        }
    }
}

/// Eine Note in einem grossen Muster ist eine kleine Änderung, und sie sieht aus wie die gelesene (die Oberfläche
/// vergleicht Noten als Text). Kontrolle: Das Dokument selbst ist hundertfach grösser.
#[test]
fn eine_note_im_grossen_muster_ist_eine_kleine_aenderung() {
    let mut alt = reiches_projekt();
    let vorlage = alt.patterns[0].notes[0].clone();
    alt.patterns[0].notes = (0..5000)
        .map(|i| Note {
            id: ObjectId(format!("note:{i}")),
            start: MusicalTime::ticks(i * 10),
            ..vorlage.clone()
        })
        .collect();
    let mut neu = alt.clone();
    neu.patterns[0].notes[2500].pitch = 41;
    let text = pruefe(&alt, &neu);
    assert!(text.len() < 1000, "{} Byte: {text}", text.len());
    let note = serde_json::to_string(&neu.patterns[0].notes[2500]).unwrap();
    assert!(text.contains(&note), "Feldfolge des Modells: {text}");
    assert!(serde_json::to_string(&neu).unwrap().len() > 100 * text.len());
}

/// Ohne Unterschied steht nichts darin.
#[test]
fn gleiche_staende_haben_keine_aenderung() {
    let p = reiches_projekt();
    assert_eq!(
        als_json(&p, &p.clone(), "r1", "r2").unwrap(),
        r#"{"vorher":"r1","nachher":"r2","felder":{}}"#
    );
}

/// Kontrolle des Anwenders. Auf einem fremden Stand und mit einer verstümmelten Änderung sagt er ab, statt still
/// ein drittes Dokument zu bauen; daran hängt, dass die Oberfläche in dem Fall neu liest.
#[test]
fn was_nicht_passt_wird_abgesagt_und_nicht_geraten() {
    let alt = reiches_projekt();
    let mut neu = alt.clone();
    let muster = neu.patterns[0].id.0.clone();
    neu.patterns[0].notes[1].pitch = 50;
    let weg = neu.patterns[0].notes.remove(0);
    let mut dazu = weg.clone();
    dazu.id = ObjectId("note:dazu".into());
    neu.patterns[0].notes.push(dazu);
    let gut: Value = serde_json::from_str(&pruefe(&alt, &neu)).unwrap();
    let baum = |p: &Project| serde_json::to_value(p).unwrap();

    let staende: [fn(&mut Project); 4] = [
        |p| drop(p.patterns[0].notes.remove(0)),
        |p| drop(p.patterns[0].notes.remove(1)),
        |p| {
            let mut n = p.patterns[0].notes[0].clone();
            n.id = ObjectId("note:fremd".into());
            p.patterns[0].notes.push(n);
        },
        |p| drop(p.patterns.remove(0)),
    ];
    for (i, veraendern) in staende.iter().enumerate() {
        let mut fremd = alt.clone();
        veraendern(&mut fremd);
        assert!(anwenden(&baum(&fremd), &gut).is_err(), "fremder Stand {i}");
    }

    // Verstümmelt: je ein Teil der Notenliste fehlt.
    let ohne = |teil: &str| {
        let mut faul = gut.clone();
        faul["felder"]["patterns"]["liste"]["aendern"][&muster]["felder"]["notes"]["liste"]
            .as_object_mut()
            .expect("Notenliste")
            .remove(teil)
            .expect("der Teil war da");
        anwenden(&baum(&alt), &faul)
    };
    for teil in ["weg", "neu", "anzahl"] {
        assert!(ohne(teil).is_err(), "ohne {teil}");
    }
    // Fehlt die Notenänderung selbst, kommt ein anderes Dokument heraus — das sieht nur der Vergleich.
    assert_ne!(ohne("aendern").unwrap(), baum(&neu));
}

/// Der Abdruck sieht jede Art von Unterschied und keinen, den JavaScript nicht kennt (`1` und `1.0`, `0` und `-0`).
#[test]
fn der_abdruck_unterscheidet_inhalte_und_nicht_schreibweisen() {
    let gleich = [json!({"b":1,"a":[0.0]}), json!({"a":[-0.0],"b":1.0})];
    assert_eq!(abdruck(&gleich[0]), abdruck(&gleich[1]));
    let verschieden = [
        json!(null),
        json!(false),
        json!(0),
        json!(""),
        json!([]),
        json!({}),
        json!(["a", "b"]),
        json!(["ab"]),
        json!([["a"], "b"]),
        json!({"a":1}),
        json!({"a":2}),
        json!({"b":1}),
    ];
    let abdruecke: HashSet<String> = verschieden.iter().map(abdruck).collect();
    assert_eq!(abdruecke.len(), verschieden.len());
}
