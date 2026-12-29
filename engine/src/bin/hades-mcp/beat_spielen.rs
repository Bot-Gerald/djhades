//! `beat_spielen` (Recht `spielen`): eine Phrase auf der Klaviatur, einen Klang
//! kurz vorhören, ein gespeichertes Muster isoliert anhören.
//!
//! Eine Phrase ist ein Ruf. Die Engine kennt nur Taste gedrückt
//! (`seqNoteAn`) und Taste los (`seqNoteAus`); zwei Rufe dafür hiessen, dass ein
//! Modell, das den zweiten vergisst, einen Ton für immer stehen lässt. Dieses
//! Werkzeug nimmt die ganze Phrase (Töne und Akkorde mit Zeit und Dauer), spielt
//! sie in Echtzeit und lässt jede angeschlagene Note wieder los:
//!
//! - Jeder Anschlag bekommt eine eigene Nummer, also genau ein Loslassen.

use std::sync::atomic::{AtomicU16, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::Dienst;
use crate::beat::schema_seq_deck;
use crate::live::{Antwort, Setzung};
use crate::sequenzer::{stimme_aus_wert, stimme_name, stimme_wert, stimmen_anzahl};
use crate::zustand::db_wert;

pub const TOENE_MAX: usize = 64;
pub const PHRASE_MAX_MS: u64 = 15_000;
const DAUER_VORGABE_MS: u64 = 200;
const VORHOER_NOTE: u8 = 36;
const VORHOER_MS: u64 = 300;
const RASTER: [&str; 2] = ["1/16", "1/8"];
const FELDER: [&str; 5] = ["stimme", "noten", "dauerMs", "aufnehmen", "projektMuster"];

/// Die Nummer des nächsten Tastendrucks, je Prozess fortlaufend.
static INSTANZ: AtomicU16 = AtomicU16::new(1);

pub fn schema_spielen() -> Value {
    json!({
        "type": "object",
        "properties": {
            "seqDeck": schema_seq_deck(),
            "stimme": {
                "type": ["string", "integer"],
                "description": "Auf welcher Stimme gespielt wird: kick, snare, hihat, bass oder \
                                die Nummer der Spur."
            },
            "noten": {
                "type": "array",
                "description": "Die Phrase, höchstens 64 Töne und 15 s. Je Eintrag eine \
                                MIDI-Nummer (0 bis 127), ein Akkord als Liste von Nummern oder \
                                ein Objekt {note oder akkord, velocity 1 bis 127, abMs, dauerMs}. \
                                Ohne abMs folgt ein Eintrag dem vorigen. Fehlt noten ganz, \
                                klingt EIN Ton zum Vorhören (Note 36, 300 ms).",
                "items": {}
            },
            "dauerMs": {
                "type": "integer",
                "description": "Die Dauer jedes Tons ohne eigene dauerMs (Vorgabe 200)."
            },
            "aufnehmen": {
                "type": "string",
                "enum": RASTER,
                "description": "Schreibt jeden Anschlag zusätzlich als Schritt in das \
                                bearbeitete Muster, gerastet auf 1/16 oder 1/8 (der Sequenzer \
                                sollte laufen). Überschreibt Schritte ohne Rückfrage."
            },
            "projektMuster": {
                "type": "object",
                "description": "Statt einer Phrase: ein GESPEICHERTES Muster isoliert vorhören \
                                - projekt, muster (Kennung aus projekt_uebersicht), optional \
                                vonTick und bisTick (960 je Viertel).",
                "properties": {
                    "projekt": { "type": "string" }, "muster": { "type": "string" },
                    "vonTick": { "type": "integer" }, "bisTick": { "type": "integer" }
                }
            }
        }
    })
}

/// Ein Ton der Phrase.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub struct Ton {
    pub note: u8,
    pub velocity: u8,
    pub ab_ms: u64,
    pub dauer_ms: u64,
}

fn byte(wert: &Value, was: &str, min: u64, max: u64) -> Result<u8, String> {
    wert.as_u64()
        .filter(|n| (min..=max).contains(n))
        .and_then(|n| u8::try_from(n).ok())
        .ok_or_else(|| format!("{was} ist eine ganze Zahl von {min} bis {max}."))
}

fn ms(wert: Option<&Value>, was: &str, vorgabe: u64) -> Result<u64, String> {
    match wert.filter(|w| !w.is_null()) {
        None => Ok(vorgabe),
        Some(w) => w
            .as_u64()
            .filter(|n| *n <= PHRASE_MAX_MS)
            .ok_or_else(|| format!("{was} sind Millisekunden von 0 bis {PHRASE_MAX_MS}.")),
    }
}

/// Zerlegt `noten` in Töne mit Zeit und Dauer und prüft die Grenzen.
pub fn plane_phrase(args: &Value) -> Result<Vec<Ton>, String> {
    let dauer = ms(args.get("dauerMs"), "dauerMs", DAUER_VORGABE_MS)?.max(1);
    let Some(noten) = args.get("noten").filter(|n| !n.is_null()) else {
        return Ok(vec![Ton {
            note: VORHOER_NOTE,
            velocity: 100,
            ab_ms: 0,
            dauer_ms: ms(args.get("dauerMs"), "dauerMs", VORHOER_MS)?.max(1),
        }]);
    };
    let liste = noten
        .as_array()
        .filter(|l| !l.is_empty())
        .ok_or("noten ist eine nicht leere Liste.")?;
    let mut toene = Vec::new();
    let mut naechster = 0u64;
    for (stelle, eintrag) in liste.iter().enumerate() {
        let was = format!("noten[{}]", stelle + 1);
        let (hoehen, velocity, ab, laenge): (Vec<u8>, u8, u64, u64) = match eintrag {
            Value::Number(_) => (vec![byte(eintrag, &was, 0, 127)?], 100, naechster, dauer),
            Value::Array(akkord) if !akkord.is_empty() => (
                akkord
                    .iter()
                    .map(|n| byte(n, &was, 0, 127))
                    .collect::<Result<_, _>>()?,
                100,
                naechster,
                dauer,
            ),
            Value::Object(o) => {
                if let Some(fremd) = o.keys().find(|k| {
                    !["note", "akkord", "velocity", "abMs", "dauerMs"].contains(&k.as_str())
                }) {
                    return Err(format!(
                        "{was} kennt {fremd:?} nicht: note oder akkord, velocity, abMs, dauerMs."
                    ));
                }
                let hoehen = match (o.get("note"), o.get("akkord").and_then(Value::as_array)) {
                    (Some(n), None) => vec![byte(n, &format!("{was}.note"), 0, 127)?],
                    (None, Some(akkord)) if !akkord.is_empty() => akkord
                        .iter()
                        .map(|n| byte(n, &format!("{was}.akkord"), 0, 127))
                        .collect::<Result<_, _>>()?,
                    _ => return Err(format!("{was} braucht note ODER akkord.")),
                };
                let velocity = match o.get("velocity").filter(|v| !v.is_null()) {
                    Some(v) => byte(v, &format!("{was}.velocity"), 1, 127)?,
                    None => 100,
                };
                (
                    hoehen,
                    velocity,
                    ms(o.get("abMs"), &format!("{was}.abMs"), naechster)?,
                    ms(o.get("dauerMs"), &format!("{was}.dauerMs"), dauer)?.max(1),
                )
            }
            _ => {
                return Err(format!(
                    "{was} ist eine MIDI-Nummer, ein Akkord (Liste) oder ein Objekt."
                ));
            }
        };
        naechster = ab + laenge;
        for note in hoehen {
            toene.push(Ton {
                note,
                velocity,
                ab_ms: ab,
                dauer_ms: laenge,
            });
        }
    }
    if toene.len() > TOENE_MAX {
        return Err(format!(
            "Die Phrase hat {} Töne; ein Ruf spielt höchstens {TOENE_MAX}. Gesendet wurde nichts.",
            toene.len()
        ));
    }
    let ende = toene
        .iter()
        .map(|t| t.ab_ms + t.dauer_ms)
        .max()
        .unwrap_or(0);
    if ende > PHRASE_MAX_MS {
        return Err(format!(
            "Die Phrase dauert {ende} ms; ein Ruf spielt höchstens {PHRASE_MAX_MS} ms. Gesendet \
             wurde nichts."
        ));
    }
    Ok(toene)
}

/// Hält, was angeschlagen und noch nicht losgelassen ist, und beendet es beim
/// Verlassen - gleich auf welchem Weg.
struct Loslasser<'a> {
    dienst: &'a Dienst,
    stimme: Value,
    offen: Vec<(u8, u16)>,
    losgelassen: usize,
    aufnahme_an: bool,
}

impl Loslasser<'_> {
    fn lass(&mut self, note: u8, instanz: u16) {
        let Some(stelle) = self.offen.iter().position(|o| *o == (note, instanz)) else {
            return;
        };
        self.offen.swap_remove(stelle);
        let setzung = Setzung {
            typ: "seqNoteAus",
            felder: json!({ "stimme": self.stimme, "note": note, "instanz": instanz }),
        };
        if matches!(self.dienst.sende(&setzung), Ok(Antwort::Ok(_))) {
            self.losgelassen += 1;
        }
    }

    fn alles_los(&mut self) {
        for (note, instanz) in self.offen.clone() {
            self.lass(note, instanz);
        }
        if self.aufnahme_an {
            self.aufnahme_an = false;
            let _ = self.dienst.sende(&Setzung {
                typ: "seqAufnahme",
                felder: json!({ "an": false }),
            });
        }
    }
}

impl Drop for Loslasser<'_> {
    fn drop(&mut self) {
        self.alles_los();
    }
}

impl Dienst {
    pub(crate) fn beat_spielen(&self, args: &Value) -> Value {
        self.an_adresse(args, |dienst, ohne, adresse| {
            dienst.beat_spielen_hier(ohne, adresse)
        })
    }

    fn beat_spielen_hier(&self, args: &Value, adresse: &str) -> Value {
        let Some(objekt) = args.as_object() else {
            return self.live_fehler("beat_spielen erwartet ein Objekt.", "ungueltig");
        };
        if let Some(fremd) = objekt.keys().find(|k| !FELDER.contains(&k.as_str())) {
            return self.live_fehler(
                &format!(
                    "beat_spielen kennt {fremd:?} nicht. Erlaubt sind {}.",
                    FELDER.join(", ")
                ),
                "ungueltig",
            );
        }
        if let Some(ziel) = objekt.get("projektMuster").filter(|p| !p.is_null()) {
            return self.muster_vorhoeren(ziel);
        }
        let bild = match self.leitung_bild() {
            Ok(bild) => bild,
            Err(fehler) => return fehler,
        };
        let Some(wert) = objekt.get("stimme").filter(|s| !s.is_null()) else {
            return self.live_fehler(
                "beat_spielen braucht stimme: kick, snare, hihat, bass oder eine Nummer.",
                "ungueltig",
            );
        };
        let index = match stimme_aus_wert(wert, stimmen_anzahl(&bild)) {
            Ok(index) => index,
            Err(satz) => return self.live_fehler(&satz, "ungueltig"),
        };
        let raster = match objekt.get("aufnehmen").filter(|r| !r.is_null()) {
            None => None,
            Some(Value::String(r)) if RASTER.contains(&r.as_str()) => Some(r.clone()),
            Some(_) => return self.live_fehler("aufnehmen ist 1/16 oder 1/8.", "ungueltig"),
        };
        let toene = match plane_phrase(args) {
            Ok(toene) => toene,
            Err(satz) => return self.live_fehler(&satz, "ungueltig"),
        };
        // Die Ereignisse in ihrer Zeit: bei Gleichstand erst loslassen, dann anschlagen.
        let instanzen: Vec<u16> = toene
            .iter()
            .map(|_| INSTANZ.fetch_add(1, Ordering::Relaxed))
            .collect();
        let mut ereignisse: Vec<(u64, bool, usize)> = toene
            .iter()
            .enumerate()
            .flat_map(|(i, t)| [(t.ab_ms, true, i), (t.ab_ms + t.dauer_ms, false, i)])
            .collect();
        ereignisse.sort_by_key(|(zeit, an, i)| (*zeit, *an, *i));

        let mut wache = Loslasser {
            dienst: self,
            stimme: stimme_wert(index),
            offen: Vec::new(),
            losgelassen: 0,
            aufnahme_an: false,
        };
        if let Some(raster) = &raster {
            if let Err(fehler) =
                self.beat_sende("seqAufnahme", json!({ "an": true, "raster": raster }))
            {
                return fehler;
            }
            wache.aufnahme_an = true;
        }
        let beginn = Instant::now();
        let mut angeschlagen = 0usize;
        let mut spitze = 0.0f64;
        let mut abbruch: Option<String> = None;
        for (zeit, an, i) in ereignisse {
            let faellig = Duration::from_millis(zeit);
            if let Some(rest) = faellig.checked_sub(beginn.elapsed()) {
                std::thread::sleep(rest);
            }
            let ton = toene[i];
            if an {
                let setzung = Setzung {
                    typ: "seqNoteAn",
                    felder: json!({
                        "stimme": wache.stimme, "note": ton.note, "velocity": ton.velocity,
                        "instanz": instanzen[i],
                    }),
                };
                match self.sende(&setzung) {
                    Ok(Antwort::Ok(_)) => {
                        wache.offen.push((ton.note, instanzen[i]));
                        angeschlagen += 1;
                    }
                    Ok(Antwort::Absage { satz, .. }) => {
                        abbruch = Some(satz);
                        break;
                    }
                    Err(fehler) => {
                        abbruch = Some(fehler.satz());
                        break;
                    }
                }
            } else {
                wache.lass(ton.note, instanzen[i]);
            }
            if let Ok(b) = self.leitung.bild() {
                for feld in ["spitze", "gehalten"] {
                    let x = b.status["master"][feld].as_f64().unwrap_or(0.0);
                    spitze = spitze.max(x);
                }
            }
        }
        // Alles, was noch klingt, endet hier - im Guten wie nach einem Abbruch.
        wache.alles_los();
        let losgelassen = wache.losgelassen;
        let offen = angeschlagen.saturating_sub(losgelassen);
        drop(wache);
        let mut mehr = json!({
            "stimme": stimme_name(index),
            "toene": toene.len(),
            "angeschlagen": angeschlagen,
            "losgelassen": losgelassen,
            "dauerMs": u64::try_from(beginn.elapsed().as_millis()).unwrap_or(u64::MAX),
            "masterSpitzeDb": db_wert(Some(spitze)),
        });
        if adresse != "global" {
            mehr["seqDeck"] = json!(adresse);
        }
        if let Some(raster) = raster {
            mehr["aufgenommen"] = json!(format!(
                "Die Anschläge stehen als Schritte im bearbeiteten Muster (Raster {raster}); \
                 beat_verstehen zeigt sie."
            ));
        }
        if offen > 0 {
            mehr["abweichungen"] = json!([format!(
                "{offen} Loslassen hat die Engine nicht bestätigt; reisst die Verbindung, beendet \
                 sie die Noten selbst."
            )]);
        }
        match abbruch {
            None => self.werkzeug_ok("", None, "ok", mehr),
            Some(satz) => crate::werkzeug_fehler(
                &format!(
                    "{satz} Die Phrase ist abgebrochen: {angeschlagen} von {} Tönen angeschlagen, \
                     {losgelassen} wieder losgelassen.",
                    toene.len()
                ),
                self.mit_kopf("", None, "abgebrochen", mehr),
            ),
        }
    }

    /// Die isolierte Vorschau eines gespeicherten Musters (`musterVorhoeren`).
    fn muster_vorhoeren(&self, ziel: &Value) -> Value {
        let text = |feld: &str| {
            ziel.get(feld)
                .and_then(Value::as_str)
                .filter(|t| !t.is_empty())
        };
        let (Some(projekt), Some(muster)) = (text("projekt"), text("muster")) else {
            return self.live_fehler(
                "projektMuster braucht projekt und muster (Kennung aus projekt_uebersicht).",
                "ungueltig",
            );
        };
        let (dokument, revision) = match self.kanonisch(projekt) {
            Ok(beides) => beides,
            Err(fehler) => return fehler,
        };
        let Some(edit) = dokument.get("editRevision").and_then(Value::as_u64) else {
            return self.live_fehler(
                "Das Projekt nennt keine editRevision; die Vorschau braucht sie.",
                "abgelehnt",
            );
        };
        let mut felder = json!({
            "projekt": projekt,
            "ziel": { "muster": muster },
            "editRevision": edit,
        });
        let tick = |feld: &str| ziel.get(feld).and_then(Value::as_i64);
        match (tick("vonTick"), tick("bisTick")) {
            (Some(von), Some(bis)) if von >= 0 && bis > von => {
                felder["bereich"] = json!({ "start": { "tick": von }, "end": { "tick": bis } });
            }
            (None, None) => {}
            _ => {
                return self.live_fehler(
                    "vonTick und bisTick gehören zusammen (0 <= vonTick < bisTick).",
                    "ungueltig",
                );
            }
        }
        match self.beat_frage(
            "musterVorhoeren",
            felder,
            &["dateivorschauBereit", "ok", "error"],
        ) {
            Ok(ereignis) => {
                let mut mehr = json!({ "vorschau": "gestartet", "muster": muster });
                for feld in ["name", "dauerS"] {
                    if let Some(wert) = ereignis.get(feld).filter(|w| !w.is_null()) {
                        mehr[feld] = wert.clone();
                    }
                }
                self.werkzeug_ok(projekt, Some(&revision), "ok", mehr)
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
    use crate::testhilfe::{Puppenleitung, bild_mit, rechte_ohne, rufe};

    /// Paare aus Note und Instanz.
    type Paare = Vec<(u64, u64)>;

    /// Jeder Anschlag (Note, Instanz) und ob er ein Loslassen bekam.
    fn bilanz(leitung: &Puppenleitung) -> (Paare, Paare) {
        let paar = |f: &Value| {
            (
                f["note"].as_u64().expect("Note"),
                f["instanz"].as_u64().expect("Instanz"),
            )
        };
        let gesendet = leitung.gesendet();
        let von = |typ: &str| -> Paare {
            gesendet
                .iter()
                .filter(|(t, _)| t == typ)
                .map(|(_, f)| paar(f))
                .collect()
        };
        (von("seqNoteAn"), von("seqNoteAus"))
    }

    #[test]
    fn mcp_beats_phrase_zerlegt_toene_akkorde_und_objekte_und_haelt_die_grenzen() {
        let toene = plane_phrase(&json!({
            "dauerMs": 100,
            "noten": [60, [60, 64, 67], { "note": 72, "velocity": 127, "abMs": 500, "dauerMs": 50 }]
        }))
        .expect("Phrase");
        assert_eq!(toene.len(), 5);
        assert_eq!(
            toene[0],
            Ton {
                note: 60,
                velocity: 100,
                ab_ms: 0,
                dauer_ms: 100
            }
        );
        assert_eq!(toene[1].ab_ms, 100, "der Akkord folgt dem ersten Ton");
        assert_eq!(toene[3].ab_ms, 100);
        assert_eq!(
            toene[4],
            Ton {
                note: 72,
                velocity: 127,
                ab_ms: 500,
                dauer_ms: 50
            }
        );
        // Ohne noten: ein Ton zum Vorhören.
        assert_eq!(plane_phrase(&json!({})).expect("Vorhören").len(), 1);
        for (args, wort) in [
            (json!({ "noten": [128] }), "0 bis 127"),
            (
                json!({ "noten": [{ "note": 60, "velocity": 0 }] }),
                "1 bis 127",
            ),
            (json!({ "noten": [{ "note": 60, "akkord": [60] }] }), "ODER"),
            (json!({ "noten": [60], "dauerMs": 16000 }), "Millisekunden"),
            (json!({ "noten": vec![60; 65] }), "höchstens 64"),
            (
                json!({ "noten": vec![60; 40], "dauerMs": 400 }),
                "höchstens 15000",
            ),
            (json!({ "noten": [] }), "nicht leere"),
        ] {
            let fehler = plane_phrase(&args).expect_err("abgelehnt");
            assert!(fehler.contains(wort), "{args}: {fehler}");
        }
    }

    #[test]
    fn mcp_beats_spielen_laesst_jede_angeschlagene_note_wieder_los() {
        let (dienst, leitung) = mit(bild_mit(2));
        let (antwort, fehler) = rufe(
            &dienst,
            "beat_spielen",
            json!({ "stimme": "bass", "dauerMs": 4, "noten": [36, [36, 43], 48] }),
        );
        assert!(!fehler, "{antwort}");
        assert_eq!(antwort["angeschlagen"], 4);
        assert_eq!(antwort["losgelassen"], 4);
        assert!(antwort.get("abweichungen").is_none());
        let (an, mut aus) = bilanz(&leitung);
        assert_eq!(an.len(), 4);
        let mut an_sortiert = an.clone();
        an_sortiert.sort_unstable();
        aus.sort_unstable();
        assert_eq!(
            an_sortiert, aus,
            "jedes Paar aus Note und Instanz wird losgelassen"
        );
        // Zwei gleiche Noten (36) haben verschiedene Instanzen.
        let instanzen: std::collections::BTreeSet<u64> = an.iter().map(|(_, i)| *i).collect();
        assert_eq!(instanzen.len(), 4);
        assert_eq!(leitung.gesendet()[0].1["stimme"], "bass");
    }

    #[test]
    fn mcp_beats_spielen_laesst_auch_nach_einer_absage_alles_los_und_schaltet_die_aufnahme_aus() {
        let (dienst, leitung) = mit(bild_mit(2));
        // Der dritte Anschlag wird abgelehnt.
        let mut zaehler = 0;
        leitung.lehnt_ab(move |typ, _| {
            if typ != "seqNoteAn" {
                return None;
            }
            zaehler += 1;
            (zaehler == 3).then(|| {
                json!({ "type": "error", "id": 1, "code": "badRequest", "message": "Taste klemmt" })
            })
        });
        let (antwort, fehler) = rufe(
            &dienst,
            "beat_spielen",
            json!({
                "stimme": 1, "aufnehmen": "1/16",
                "noten": [{ "akkord": [60, 64, 67, 71], "dauerMs": 2000 }]
            }),
        );
        assert!(fehler, "eine abgebrochene Phrase ist ein Fehler: {antwort}");
        assert_eq!(status_von(&antwort), "abgebrochen");
        assert_eq!(antwort["angeschlagen"], 2);
        assert_eq!(antwort["losgelassen"], 2);
        let (an, aus) = bilanz(&leitung);
        assert_eq!(an.len(), 3);
        assert_eq!(aus, an[..2].to_vec());
        let folge = arten(&leitung);
        assert_eq!(folge.first().map(String::as_str), Some("seqAufnahme"));
        assert_eq!(folge.last().map(String::as_str), Some("seqAufnahme"));
        let letzte = leitung.gesendet().pop().expect("Befehl").1;
        assert_eq!(
            letzte,
            json!({ "an": false }),
            "die Aufnahme ist wieder aus"
        );
    }

    #[test]
    fn mcp_beats_spielen_prueft_stimme_recht_und_adressiert_ein_deck() {
        let (dienst, leitung) = mit(bild_mit(2));
        for args in [
            json!({ "noten": [60] }),
            json!({ "stimme": 9, "noten": [60] }),
            json!({ "stimme": "kick", "aufnehmen": "1/4" }),
            json!({ "stimme": "kick", "zauber": 1 }),
        ] {
            let (a, fehler) = rufe(&dienst, "beat_spielen", args.clone());
            assert!(fehler, "{args}");
            assert_eq!(status_von(&a), "ungueltig", "{args}");
        }
        assert!(leitung.gesendet().is_empty(), "nichts geht hinaus");
        let (ohne, _) = mit_rechten(bild_mit(2), rechte_ohne(Recht::Spielen));
        let (r, fehler) = rufe(&ohne, "beat_spielen", json!({ "stimme": "kick" }));
        assert!(fehler);
        assert_eq!(status_von(&r), "recht_fehlt");

        let (dienst, leitung) = mit(bild_mit_deck_sequenzer());
        let (d, fehler) = rufe(
            &dienst,
            "beat_spielen",
            json!({ "seqDeck": "b", "stimme": "kick", "dauerMs": 3 }),
        );
        assert!(!fehler, "{d}");
        assert_eq!(d["seqDeck"], "b");
        let gesendet = leitung.gesendet();
        assert_eq!(arten(&leitung), ["seqNoteAn", "seqNoteAus"]);
        assert!(gesendet.iter().all(|(_, f)| f["seqDeck"] == "b"));
        assert_eq!(gesendet[0].1["note"], 36);
    }
}
