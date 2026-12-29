//! Kanonischer Projektanschluss für den Sequenzer-Arbeitsplatz.
//! Snapshot und Speicherung benutzen dieselben HTTP-Routen wie die UI;
//! die Wiedergabe benutzt die vorhandene adressierte Ereigniszeitlinie.
//!
//! `aktivieren` nimmt nichts weg. Ausdrücklich lädt
//! `ueberschreiben`/`sequenzerKlangLaden` den gespeicherten Klang.
//!
//! Den Klang lädt die Engine dabei nur selbst, wenn an der Adresse der eines
//! anderen Projekts steht oder noch ihre Werkvorgabe — nie über Klänge, die jemand
//! von Hand gestellt hat.

use std::time::Duration;

mod gemeinsame_bearbeitung;

use serde_json::{Value, json};

use crate::live::Antwort;
use crate::sequenzer_noten::instrumente;
use crate::{Dienst, Recht, mustertempo, name_taugt, text_von, url_kodieren, werkzeug_fehler};

#[cfg(test)]
#[path = "sequenzer_archiv_tests.rs"]
mod archiv_tests;
#[path = "sequenzer_bank.rs"]
mod bank;
#[path = "projekt_review.rs"]
mod review;
#[path = "sequenzer_verlauf.rs"]
mod verlauf;

pub(crate) use review::ergaenze_ueberschreiben;

/// Woran der Adapter erkennt, dass die Engine den Projektklang selbst nachgeladen hat (`nachladesatz` in `server/ws.rs`).
const KLANG_NACHGELADEN: &str = "geladen ist jetzt der von ";

pub fn schema() -> Value {
    let mut schema = json!({"type":"object","additionalProperties":false,"properties":{
        "aktion":{"type":"string","enum":["lesen","anlegen","auswaehlen","einstellungen","klangUebernehmen","schuetzen","versionSichern","aktivieren","aktivierenMitKlang","stopp","einfrieren","auftauen","verlauf","rueckgaengig","wiederholen","bankLesen","bankSichern","bankLaden","bankFavorit","felderAendern","auswahlLesen","auswahlVerschieben","herkunftLesen","abschnitt"],"description":"Vorgabe lesen; felderAendern vergleicht basis/entwurf mit aktuellem Stand; auswahlLesen filtert Noten; auswahlVerschieben isoliert Treffer mit Klangkopie; verlauf liest benannte Schritte dieser Sitzung und unter momente, wann wer was am Stück geändert hat, seit diese Sitzung zusieht (nummer und vorS für das Werkzeug rueckgaengig); rueckgaengig/wiederholen fahren je einen Schritt mit aktueller Dateirevision, ohne Live-Aktivierung. herkunftLesen (pfad einer gerenderten WAV) nennt Projekt, Bearbeitungsstand und Musterfolge, aus denen sie entstand, und ob dieser Stand noch gilt. abschnitt (Feld abschnitt) legt benannte Abschnitte im Arrangement an wie die Abschnittsleiste: anlegen aus einem Muster, umbenennen, wiederholen, leerVerlaengern, entwickeln; ein Rückgängig-Schritt. Bank: benannte Momentaufnahmen von Noten, Länge, Groove und Musterautomation, kein eigener Klang. bankSichern legt immer einen neuen Eintrag an; bankLaden lädt in muster (einen der acht Performanceplätze), geschützte Ziele werden abgelehnt. Schreiben braucht bearbeiten; einfrieren/auftauen brauchen bearbeiten; einfrieren braucht zusätzlich exportieren; aktivierenMitKlang ersetzt Klang, Routing und Tempo und braucht bearbeiten UND spielen; aktivieren/stopp brauchen spielen"},
        "pfad":{"type":"string","description":"herkunftLesen: Pfad einer gerenderten WAV, etwa aus beat_rendern oder schnitt_lesen"},
        "abschnitt":{"type":"object","additionalProperties":false,"required":["aktion"],"properties":{
            "aktion":{"type":"string","enum":["anlegen","umbenennen","wiederholen","leerVerlaengern","entwickeln"],"description":"leerVerlaengern: gleich lang, ohne Noten; entwickeln: eigenständige Kopie mit Noten, Groove, Instrumenten und Automation"},
            "muster":{"type":"string","description":"anlegen: Musterkennung"},
            "clip":{"type":"string","description":"Abschnittsclip für umbenennen, wiederholen, leerVerlaengern, entwickeln"},
            "name":{"type":"string","minLength":1,"maxLength":120},
            "startTakt":{"type":"number","minimum":0,"maximum":4096,"description":"Takte ab 0 zu vier Vierteln; ganzer Tick"},
            "laengeTakte":{"type":"number","minimum":0,"maximum":4096,"description":"anlegen: Länge in Takten, größer als 0"}}},
        "bankId":{"type":"string","description":"Kennung aus bankLesen für bankLaden/bankFavorit"},
        "name":{"type":"string","minLength":1,"maxLength":120,"description":"bankSichern: Name der neuen Momentaufnahme; auch gleiche Namen ersetzen keinen Eintrag"},
        "suche":{"type":"string","description":"bankLesen: Teil des Namens, unabhängig von Großschreibung"},
        "nurFavoriten":{"type":"boolean","default":false},
        "favorit":{"type":"boolean","description":"bankFavorit: Markierung setzen oder lösen; Inhalte bleiben unverändert"},
        "spur":{"type":"string","description":"einfrieren: optionale Instrumentspurkennung; ohne Spur das ganze Muster. Auftauen stellt Noten, Patch und Tempo wieder her."},
        "basis":{"type":"object","description":"felderAendern: vollstaendiges urspruenglich gelesenes kanonisches Projekt, nie gekuerzte Ausgabe"},
        "entwurf":{"type":"object","description":"felderAendern: basis mit eigenen Aenderungen; unveraenderte Felder bleiben extern bearbeitbar"},
        "konfliktRevision":{"type":"string","description":"Revision des gezeigten Feldkonflikts; Entscheidungen gelten nur fuer genau diesen Stand"},
        "aufloesung":{"type":"object","additionalProperties":{"type":"string","enum":["eigen","extern"]},"description":"Je erklaertem Konfliktpfad ausdruecklich eigen oder extern waehlen"},
        "filter":gemeinsame_bearbeitung::filter_schema(),
        "ziel":{"type":"string","description":"versionSichern: neuer Projektname; ein vorhandenes Ziel wird nie ersetzt"},
        "geschuetzt":{"type":"boolean","description":"schuetzen: Schutz setzen oder freigeben; mit muster nur dieses Muster, ohne muster die vollständige Fassung. Inhaltliche Änderungen geschützter Fassungen erzeugen neue Varianten."},
        "projekt":{"type":"string","description":"Gespeicherter Projektname; anlegen benutzt einen neuen Namen"},
        "seqDeck":{"type":"string","enum":["global","a","b","c","d","e","f","g","h","i","j","k","l","m","n","o","p"],"description":"Adresse des Sequenzers; Vorgabe global, kein Ausgabeziel"},
        "erwartet":{"type":"string","description":"anlegen: neu; alle anderen Schreibaktionen: Dateirevision aus noten_lesen oder projekt_kontext. rueckgaengig/wiederholen lesen sie ohne Angabe selbst und prüfen weiterhin CAS; felderAendern: Revision der vollständigen basis"},
        "muster":{"type":"string","description":"Gespeicherte Musterkennung für auswahlLesen/auswahlVerschieben; auswaehlen wählt sie und schaltet die Kette aus; einstellungen ändert ihre Länge; bankSichern liest diesen Platz, bankLaden ersetzt ihn durch die Bankfassung; aktivieren spielt dieses Muster ohne Kette, die Datei bleibt"},
        "laengeTicks":{"type":"integer","minimum":0,"maximum":9007199254740991i64,"description":"einstellungen: Musterlänge in Ticks, 960 je Viertel. Notenanfänge hinter dem neuen Ende werden abgelehnt; Noten werden nie gekürzt"},
        "laengeSubTicks":{"type":"integer","minimum":0,"maximum":4294967295u32,"description":"einstellungen: Bruchteil eines Längenticks; Vorgabe 0 bei neuem laengeTicks, sonst bleibt die Tickzahl bestehen"},
        "bpm":{"type":"number","minimum":40,"maximum":220,"description":"einstellungen: Tempo nur dieses Sequenzers; trägt das Muster (muster, sonst das gewählte) ein eigenes, gilt die Zahl ihm. Die globale Projekt-Tempokarte bleibt erhalten"},
        "eigenesTempo":{"type":"boolean","description":"einstellungen mit muster: true gibt dem Muster ein eigenes Tempo (bpm, sonst das, in dem es gerade spielt), false nimmt es ihm; dann gilt wieder das des Sequenzers. Eine eingeschaltete Kette spielt in einem Tempo: Mit verschiedenen wird abgelehnt. lesen nennt es je Muster als eigenesTempoBpm"},
        "abTakt":{"type":"number","minimum":0,"description":"aktivieren: Position in Takten ab 0, Vorgabe Musteranfang"},
        "starten":{"type":"boolean","description":"aktivieren: gleich starten; Vorgabe false"},
        "aufTakt":{"type":"integer","enum":[0,1,2,4,8,16],"description":"aktivieren im Lauf: Muster auf der nächsten Grenze von so vielen Takten wechseln, das neue beginnt bei Takt 1. 0: sofort an derselben Stelle. Startet, was steht. Mit muster und starten ist 1 die Vorgabe; nicht mit abTakt"}
    }});
    let actions_description = schema["properties"]["aktion"]["description"].clone();
    review::extend_schema(&mut schema);
    schema["properties"]["aktion"]["description"] = json!(format!(
        "{} {}",
        actions_description.as_str().unwrap_or_default(),
        schema["properties"]["aktion"]["description"]
            .as_str()
            .unwrap_or_default()
    ));
    schema
}

pub(crate) fn recht(args: &Value) -> Recht {
    if let Some(right) = review::right(args) {
        return right;
    }
    match args["aktion"].as_str().unwrap_or("lesen") {
        "anlegen" | "auswaehlen" | "einstellungen" | "klangUebernehmen" | "schuetzen"
        | "versionSichern" | "aktivierenMitKlang" | "einfrieren" | "auftauen" | "rueckgaengig"
        | "wiederholen" | "bankSichern" | "bankLaden" | "bankFavorit" | "felderAendern"
        | "auswahlVerschieben" | "abschnitt" => Recht::Bearbeiten,
        "aktivieren" | "stopp" => Recht::Spielen,
        _ => Recht::Lesen,
    }
}

fn adresse(args: &Value) -> Result<Option<String>, String> {
    match args.get("seqDeck").filter(|v| !v.is_null()) {
        None => Ok(None),
        Some(Value::String(deck)) if deck == "global" => Ok(None),
        Some(Value::String(deck)) if crate::live::DECKS.contains(&deck.as_str()) => {
            Ok(Some(deck.clone()))
        }
        _ => Err("seqDeck ist global oder a bis p".into()),
    }
}

/// Die Wahl des Musters und des Augenblicks beim `aktivieren`: `(muster, aufTakt)`.
fn wechselwunsch(
    args: &Value,
    starten: bool,
    klang_laden: bool,
) -> Result<(Option<String>, Option<u64>), String> {
    let muster = match args.get("muster").filter(|v| !v.is_null()) {
        None => None,
        Some(Value::String(m)) if !m.trim().is_empty() => Some(m.trim().to_string()),
        Some(_) => return Err("muster ist die Kennung eines Musters aus lesen".into()),
    };
    let fest = args.get("abTakt").is_some_and(|v| !v.is_null());
    let auf_takt = match args.get("aufTakt").filter(|v| !v.is_null()) {
        None if muster.is_some() && starten && !fest && !klang_laden => Some(1),
        None => None,
        Some(v) => Some(
            v.as_u64()
                .filter(|n| [0, 1, 2, 4, 8, 16].contains(n))
                .ok_or("aufTakt ist 0 (sofort), 1, 2, 4, 8 oder 16")?,
        ),
    };
    if args.get("aufTakt").is_some_and(|v| !v.is_null()) {
        if args.get("starten") == Some(&Value::Bool(false)) {
            return Err("aufTakt wechselt im Lauf; starten: false hält ihn an".into());
        }
        if fest {
            return Err("aufTakt und abTakt nennen zwei Stellen; nur eines von beiden".into());
        }
        if klang_laden {
            return Err(
                "Wer den Klang lädt, ersetzt den Plan sofort; aufTakt gilt nur für aktivieren"
                    .into(),
            );
        }
    }
    Ok((muster, auf_takt))
}

pub(crate) fn state_mut<'a>(projekt: &'a mut Value, deck: Option<&str>) -> Option<&'a mut Value> {
    if let Some(deck) = deck {
        let index = crate::ws::deck_index(deck)?;
        projekt
            .get_mut("decks")?
            .as_array_mut()?
            .iter_mut()
            .find(|d| d["address"].as_u64() == Some(index as u64))?
            .get_mut("sequencer")
    } else {
        projekt.pointer_mut("/globalSequencer/state")
    }
}

fn uebersicht(dokument: &Value, deck: Option<&str>) -> Value {
    let mut aus = dokument.clone();
    let state = state_mut(&mut aus, deck).cloned().unwrap_or(Value::Null);
    let ids = state.get("patternIds").and_then(Value::as_array);
    let muster: Vec<Value> = dokument
        .get("patterns")
        .and_then(Value::as_array)
        .into_iter()
        .flatten()
        .filter(|p| ids.is_some_and(|ids| ids.contains(&p["id"])))
        .map(|p| {
            let mut zeile = json!({"muster":p.get("id"),"name":p.get("name"),"laenge":p.get("length"),
            "noten":p.get("notes").and_then(Value::as_array).map_or(0,Vec::len)});
            if mustertempo::traegt_eigenes(p) {
                zeile["eigenesTempoBpm"] = p["tempoBpm"].clone();
            }
            zeile
        })
        .collect();
    let pattern = dokument
        .get("patterns")
        .and_then(Value::as_array)
        .and_then(|p| p.iter().find(|p| p["id"] == state["selectedPatternId"]));
    json!({"seqDeck":deck.unwrap_or("global"),"musterListe":muster,
        "favoritenschutz":dokument.pointer("/extensions/favoriteProtection"),
        "ausgewaehlt":state.get("selectedPatternId"),"klingt":state.get("playingPatternId"),
        "bpm":mustertempo::der_folge(dokument, &state),"ketteAn":state.get("chainEnabled"),
        "spuren":pattern.map_or_else(Vec::new,|p|instrumente(dokument,p))})
}

fn schreib_quittung(mut aus: Value, quittung: &Value) -> Value {
    for feld in [
        "bearbeitung",
        "bearbeitungGrund",
        "rueckgaengig",
        "wiederholen",
        "bytes",
        "budgetBytes",
        "marke",
        "markeVor",
        "editRevision",
        "projekt",
        "varianteVon",
        "hinweis",
    ] {
        if let Some(wert) = quittung.get(feld) {
            aus[feld] = wert.clone();
        }
    }
    aus
}

fn schutz_setzen(projekt: &Value, args: &Value, deck: Option<&str>) -> Result<Value, String> {
    let enabled = args["geschuetzt"]
        .as_bool()
        .ok_or("schuetzen braucht geschuetzt als wahr oder falsch")?;
    let mut project = projekt.clone();
    let mut protection = project
        .pointer("/extensions/favoriteProtection")
        .cloned()
        .unwrap_or_else(|| json!({"project":false,"patternIds":[]}));
    if let Some(pattern) = text_von(args, "muster") {
        let state = state_mut(&mut project, deck).ok_or("Der Sequenzerzustand fehlt")?;
        if !state["patternIds"]
            .as_array()
            .is_some_and(|ids| ids.contains(&json!(pattern)))
        {
            return Err("Dieses Muster gehört nicht zum adressierten Sequenzer".into());
        }
        let ids = protection["patternIds"]
            .as_array_mut()
            .ok_or("Die Schutzliste ist ungültig")?;
        ids.retain(|id| id.as_str() != Some(pattern.as_str()));
        if enabled {
            ids.push(json!(pattern));
        }
    } else {
        protection["project"] = json!(enabled);
    }
    if !project["extensions"].is_object() {
        project["extensions"] = json!({});
    }
    project["extensions"]["favoriteProtection"] = protection;
    Ok(project)
}

fn einstellungen(projekt: &Value, args: &Value, deck: Option<&str>) -> Result<Value, String> {
    let mut p = projekt.clone();
    let laenge = args.get("laengeTicks").filter(|v| !v.is_null());
    let sub = args.get("laengeSubTicks").filter(|v| !v.is_null());
    let bpm = args.get("bpm").filter(|v| !v.is_null());
    let eigenes = match args.get("eigenesTempo").filter(|v| !v.is_null()) {
        None => None,
        Some(Value::Bool(an)) => Some(*an),
        Some(_) => return Err("eigenesTempo ist wahr oder falsch".into()),
    };
    if laenge.is_none() && sub.is_none() && bpm.is_none() && eigenes.is_none() {
        return Err(
            "einstellungen braucht laengeTicks/laengeSubTicks, bpm oder eigenesTempo".into(),
        );
    }
    if laenge.is_some() || sub.is_some() {
        let muster = text_von(args, "muster").ok_or("Eine neue Musterlänge braucht muster")?;
        let state = state_mut(&mut p, deck).ok_or("Der Sequenzerzustand fehlt")?;
        if !state["patternIds"]
            .as_array()
            .is_some_and(|ids| ids.contains(&json!(muster)))
        {
            return Err("Dieses Muster gehört nicht zum adressierten Sequenzer".into());
        }
        let pattern = p["patterns"]
            .as_array_mut()
            .and_then(|m| m.iter_mut().find(|m| m["id"].as_str() == Some(&muster)))
            .ok_or("Die Musterquelle fehlt")?;
        let tick = match laenge {
            Some(v) => v
                .as_i64()
                .filter(|v| (0..=9_007_199_254_740_991).contains(v))
                .ok_or("laengeTicks braucht eine nichtnegative ganze Tickzahl")?,
            None => pattern
                .pointer("/length/tick")
                .and_then(Value::as_i64)
                .ok_or("Die vorhandene Musterlänge fehlt")?,
        };
        let sub = match sub {
            Some(v) => v
                .as_u64()
                .and_then(|v| u32::try_from(v).ok())
                .ok_or("laengeSubTicks braucht eine ganze Zahl von 0 bis 4294967295")?,
            None => 0,
        };
        if tick == 0 && sub == 0 {
            return Err("Eine Musterlänge muss positiv sein".into());
        }
        let noten = pattern["notes"].as_array().ok_or("Die Notenliste fehlt")?;
        for note in noten {
            let start = note
                .pointer("/start/tick")
                .and_then(Value::as_i64)
                .ok_or("Ein Notenanfang fehlt")?;
            let bruch = note
                .pointer("/start/subTick")
                .and_then(Value::as_u64)
                .unwrap_or(0);
            if (start, bruch) >= (tick, u64::from(sub)) {
                return Err(
                    "Hinter dem neuen Musterende liegen noch Noten; geschrieben wurde nichts"
                        .into(),
                );
            }
        }
        pattern["length"] = json!({"tick":tick,"subTick":sub});
    }
    if bpm.is_some() || eigenes.is_some() {
        let taugt = |v: &f64| v.is_finite() && (40.0..=220.0).contains(v);
        let bpm = match bpm {
            None => None,
            Some(v) => Some(
                v.as_f64()
                    .filter(taugt)
                    .ok_or("bpm braucht eine endliche Zahl von 40 bis 220")?,
            ),
        };
        mustertempo::einstellen(
            &mut p,
            deck,
            text_von(args, "muster").as_deref(),
            eigenes,
            bpm,
        )?;
    }
    Ok(p)
}

impl Dienst {
    pub(crate) fn sequenzer_projekt(&self, args: &Value) -> Value {
        if review::right(args).is_some() {
            return self.project_review(args);
        }
        if matches!(args["aktion"].as_str(), Some("einfrieren" | "auftauen")) {
            return self.sequenzer_freeze(args);
        }
        if matches!(
            args["aktion"].as_str(),
            Some(
                "verlauf"
                    | "rueckgaengig"
                    | "wiederholen"
                    | "bankLesen"
                    | "bankSichern"
                    | "bankLaden"
                    | "bankFavorit"
            )
        ) {
            return self.sequenzer_archiv(args);
        }
        if matches!(
            args["aktion"].as_str(),
            Some("felderAendern" | "auswahlLesen" | "auswahlVerschieben")
        ) {
            return self.sequenzer_gemeinsam(args);
        }
        if args["aktion"] == "versionSichern" {
            return self.projekt_version_sichern(args);
        }
        if args["aktion"] == "herkunftLesen" {
            return self.herkunft_lesen(args);
        }
        if args["aktion"] == "abschnitt" {
            return self.abschnitt(args);
        }
        if args["aktion"] == "aktivierenMitKlang" {
            let mut wunsch = args.clone();
            wunsch["aktion"] = json!("aktivieren");
            return self.sequenzer_projekt_mit(&wunsch, true);
        }
        self.sequenzer_projekt_mit(args, false)
    }

    fn sequenzer_freeze(&self, args: &Value) -> Value {
        let name = text_von(args, "projekt").unwrap_or_default();
        let fail = |text: &str| werkzeug_fehler(text, self.kopf(&name, None, "abgelehnt"));
        let action = args["aktion"].as_str().unwrap_or("");
        if action == "einfrieren" && !self.rechte.hat(Recht::Exportieren) {
            return fail("einfrieren braucht zusätzlich das Recht exportieren");
        }
        let (Some(expected), Some(pattern)) =
            (text_von(args, "erwartet"), text_von(args, "muster"))
        else {
            return fail(
                "Freeze braucht projekt, erwartet und muster; spur ist eine optionale Instrumentspurkennung",
            );
        };
        if !name_taugt(&name) {
            return fail("Projektname ist nicht erlaubt");
        }
        let mut path = format!(
            "/seq-freeze?projekt={}&erwartet={}&muster={}&aktion={}",
            url_kodieren(&name),
            url_kodieren(&expected),
            url_kodieren(&pattern),
            action
        );
        if let Some(track) = text_von(args, "spur") {
            path.push_str(&format!("&spur={}", url_kodieren(&track)));
        }
        let prepared = match self.motor.setze(&path, "") {
            Ok(r) => r,
            Err(e) => return self.motor_fehler(&name, &e),
        };
        if prepared.status != 200 {
            return fail(&prepared.rumpf);
        }
        let value = prepared.wert();
        if value["revision"] != expected || !value["projekt"].is_object() {
            return fail("Freeze-Vorbereitung wurde nicht mit der Quellrevision bestätigt");
        }
        let path = format!(
            "/projekt?name={}&format=kanonisch&erwartet={}&sitzung={}",
            url_kodieren(&name),
            url_kodieren(&expected),
            self.sitzung
        );
        let written = match self.motor.setze(&path, &value["projekt"].to_string()) {
            Ok(r) => r,
            Err(e) => return self.motor_fehler(&name, &e),
        };
        if written.status != 200 {
            return fail(&format!(
                "Freeze nicht übernommen: {}. Eine vorbereitete Audiodatei bleibt unter {} erhalten.",
                written.rumpf, value["pfad"]
            ));
        }
        let receipt = written.wert();
        self.werkzeug_ok(receipt["projekt"].as_str().unwrap_or(&name),written.revision.as_deref(),"geschrieben",
            json!({"muster":pattern,"eingefroren":action=="einfrieren","pfad":value["pfad"],"quittung":receipt.clone(),
                "hinweis":"Gespeichert. aktivierenMitKlang lädt die Audiovertretung beziehungsweise den aufgetauten Patch."}))
    }

    /// `abschnitt`: die Abschnittstat des Sequenzers (`seqAbschnitt`, `format=bearbeitung`) —
    /// dieselbe, die die Abschnittsleiste schickt: anlegen aus einem Muster, umbenennen,
    /// wiederholen, mit Leere verlängern, entwickeln. Ein Rückgängig-Schritt dieser Sitzung;
    /// Zeiten in Takten ab 0 zu vier Vierteln (960 Ticks je Viertel).
    fn abschnitt(&self, args: &Value) -> Value {
        let projekt = text_von(args, "projekt").unwrap_or_default();
        let fail =
            |satz: &str, status: &str| werkzeug_fehler(satz, self.kopf(&projekt, None, status));
        let (Some(erwartet), true) = (text_von(args, "erwartet"), name_taugt(&projekt)) else {
            return fail("abschnitt braucht projekt und erwartet.", "unvollstaendig");
        };
        let w = &args["abschnitt"];
        let aktion = w["aktion"].as_str().unwrap_or_default();
        let takt = |feld: &str| -> Result<Value, String> {
            let t = w[feld]
                .as_f64()
                .filter(|t| t.is_finite() && *t >= 0.0 && *t <= 4096.0)
                .ok_or_else(|| format!("abschnitt.{feld} braucht Takte von 0 bis 4096"))?;
            let ticks = t * crate::beat_verstehen::TICKS_JE_TAKT;
            if (ticks - ticks.round()).abs() > 1e-6 {
                return Err(format!(
                    "abschnitt.{feld} muss auf einem ganzen Tick liegen"
                ));
            }
            Ok(json!({"tick": ticks.round() as u64, "subTick": 0}))
        };
        let text = |feld: &str| {
            w[feld]
                .as_str()
                .filter(|s| !s.trim().is_empty())
                .map(str::to_owned)
        };
        let rumpf = (|| -> Result<Value, String> {
            Ok(match aktion {
                "anlegen" => json!({"tat":"seqAbschnitt","aktion":"anlegen",
                    "muster": text("muster").ok_or("anlegen braucht muster")?,
                    "name": text("name").ok_or("anlegen braucht name")?,
                    "start": takt("startTakt")?, "duration": takt("laengeTakte")?}),
                "umbenennen" => json!({"tat":"seqAbschnitt","aktion":"umbenennen",
                    "clip": text("clip").ok_or("umbenennen braucht clip")?,
                    "name": text("name").ok_or("umbenennen braucht name")?}),
                "wiederholen" => json!({"tat":"seqAbschnitt","aktion":"wiederholen",
                    "clip": text("clip").ok_or("wiederholen braucht clip")?,
                    "start": takt("startTakt")?}),
                "leerVerlaengern" | "entwickeln" => json!({"tat":"seqAbschnitt","aktion":aktion,
                    "clip": text("clip").ok_or("braucht clip")?,
                    "name": text("name").ok_or("braucht name")?,
                    "start": takt("startTakt")?}),
                _ => return Err("abschnitt.aktion ist anlegen, umbenennen, wiederholen, leerVerlaengern oder entwickeln".into()),
            })
        })();
        let rumpf = match rumpf {
            Ok(r) => r,
            Err(e) => return fail(&e, "ungueltig"),
        };
        let pfad = format!(
            "/projekt?name={}&format=bearbeitung&erwartet={}&sitzung={}",
            url_kodieren(&projekt),
            url_kodieren(&erwartet),
            self.sitzung
        );
        let antwort = match self.motor.setze(&pfad, &rumpf.to_string()) {
            Ok(a) => a,
            Err(e) => return self.motor_fehler(&projekt, &e),
        };
        let wert = antwort.wert();
        if antwort.status != 200 {
            return werkzeug_fehler(
                &format!(
                    "Abschnitt nicht geschrieben ({}): {}",
                    antwort.status,
                    antwort.rumpf.trim()
                ),
                self.kopf(
                    &projekt,
                    wert["revision"].as_str(),
                    if antwort.status == 409 {
                        "konflikt"
                    } else {
                        "abgelehnt"
                    },
                ),
            );
        }
        self.werkzeug_ok(
            &projekt,
            wert["revision"].as_str().or(antwort.revision.as_deref()),
            "geschrieben",
            schreib_quittung(json!({"abschnitt": aktion}), &wert),
        )
    }

    /// `herkunftLesen`: Aus welchem Projekt, welchem Bearbeitungsstand und welcher Musterfolge
    /// eine gerenderte WAV stammt (`GET /seq-herkunft`), und ob dieser Stand noch gilt. Gilt er,
    /// führt der Rücksprung aus dem Schnitt dorthin: Er hängt am musikalischen Bearbeitungsstand
    /// (`editRevision`), nicht an der Dateirevision — ein Schreiben, das nur Metadaten ändert
    /// (Export merken, Bewertung, Review), bricht ihn nicht.
    fn herkunft_lesen(&self, args: &Value) -> Value {
        let Some(pfad) = text_von(args, "pfad") else {
            return werkzeug_fehler(
                "herkunftLesen braucht pfad: eine gerenderte WAV.",
                self.kopf("", None, "unvollstaendig"),
            );
        };
        let antwort = match self
            .motor
            .hole(&format!("/seq-herkunft?pfad={}", url_kodieren(&pfad)))
        {
            Ok(a) => a,
            Err(e) => return self.motor_fehler("", &e),
        };
        if antwort.status == 404 && antwort.rumpf.contains("Keine Sequenzerherkunft") {
            return self.werkzeug_ok(
                "",
                None,
                "ok",
                json!({"herkunft":null,"hinweis":"Für diese Datei ist keine Sequenzerherkunft festgehalten; sie stammt nicht aus einem Projektrender."}),
            );
        }
        if antwort.status != 200 {
            return werkzeug_fehler(
                &format!(
                    "Die Herkunft ist nicht lesbar (Status {}): {}",
                    antwort.status,
                    antwort.rumpf.trim()
                ),
                self.kopf("", None, "abgelehnt"),
            );
        }
        let herkunft = antwort.wert();
        let projekt = herkunft["projekt"].as_str().unwrap_or_default().to_string();
        // Gilt der Stand noch? Dieselbe Prüfung wie der Rücksprung der Oberfläche
        // (`seqQuellbereichPruefen`): Projektkennung, Bearbeitungsstand, Zeitbasis.
        let (aktuell, grund, revision) = match self.kanonisch(&projekt) {
            Ok((dokument, revision)) => {
                let grund = if dokument["id"] != herkunft["projektId"] {
                    Some("Unter diesem Namen liegt inzwischen ein anderes Projekt")
                } else if dokument["editRevision"] != herkunft["editRevision"] {
                    Some("Die Noten oder der Klang des Projekts wurden seitdem bearbeitet")
                } else if dokument["ppq"] != herkunft["ppq"] {
                    Some("Die Zeitbasis des Projekts ist eine andere")
                } else {
                    None
                };
                (grund.is_none(), grund, Some(revision))
            }
            Err(_) => (false, Some("Das Quellprojekt ist nicht lesbar"), None),
        };
        self.werkzeug_ok(
            &projekt,
            revision.as_deref(),
            "ok",
            json!({"herkunft":herkunft,"quelleAktuell":aktuell,"grund":grund,
                "hinweis":"Die Herkunft beschreibt die Datei; ihr Rücksprung führt zur genannten Musterfolge, solange der Bearbeitungsstand gilt."}),
        )
    }

    /// Wie [`Dienst::sequenzer_projekt`]. `klang_laden` gilt nur für `aktivieren`:
    /// `true` lädt den gespeicherten Klang des Projekts an die Adresse und ersetzt
    /// damit, was dort steht. Das rufen ausdrücklich `aktivierenMitKlang`
    /// und `ueberschreiben` (`sequenzerKlangLaden`).
    pub(crate) fn sequenzer_projekt_mit(&self, args: &Value, klang_laden: bool) -> Value {
        let aktion = args["aktion"].as_str().unwrap_or("lesen");
        let projekt = text_von(args, "projekt").unwrap_or_default();
        let absage = |satz: &str, revision: Option<&str>, status: &str| {
            werkzeug_fehler(satz, self.kopf(&projekt, revision, status))
        };
        let deck = match adresse(args) {
            Ok(d) => d,
            Err(e) => return absage(&e, None, "ungueltig"),
        };
        if ![
            "lesen",
            "anlegen",
            "auswaehlen",
            "einstellungen",
            "klangUebernehmen",
            "schuetzen",
            "aktivieren",
            "stopp",
        ]
        .contains(&aktion)
        {
            return absage(
                "aktion ist lesen, anlegen, auswaehlen, einstellungen, klangUebernehmen, schuetzen, aktivieren oder stopp",
                None,
                "ungueltig",
            );
        }
        if !projekt.is_empty() && !name_taugt(&projekt) {
            return absage("Der Projektname ist nicht erlaubt", None, "name_verboten");
        }
        if [
            "anlegen",
            "auswaehlen",
            "einstellungen",
            "klangUebernehmen",
            "schuetzen",
            "aktivieren",
        ]
        .contains(&aktion)
            && projekt.is_empty()
        {
            return absage(
                "Diese Aktion braucht einen Projektnamen",
                None,
                "unvollstaendig",
            );
        }

        if aktion == "stopp" {
            let felder = deck
                .as_ref()
                .map_or_else(|| json!({}), |d| json!({"seqDeck":d}));
            for (typ, arten) in [
                ("seqStop", &["ok", "error"][..]),
                ("seqZeitlinieStopp", &["seqZeitlinie", "error"][..]),
            ] {
                match self.sende_erwartet(typ, felder.clone(), arten, Duration::from_secs(5)) {
                    Ok(Antwort::Ok(_)) => {}
                    Ok(Antwort::Absage { code, satz }) => return absage(&satz, None, &code),
                    Err(e) => return self.leitung_fehler(&e),
                }
            }
            return self.werkzeug_ok(
                &projekt,
                None,
                "gestoppt",
                json!({"seqDeck":deck.as_deref().unwrap_or("global")}),
            );
        }

        let (mut dokument, revision) = if aktion == "anlegen" || projekt.is_empty() {
            if aktion == "anlegen" && args["erwartet"].as_str() != Some("neu") {
                return absage(
                    "anlegen braucht erwartet: neu; vorhandene Projekte werden nicht ersetzt",
                    None,
                    "unvollstaendig",
                );
            }
            let mut pfad = format!(
                "/seq-projekt?name={}",
                url_kodieren(if projekt.is_empty() {
                    "Sequenzer"
                } else {
                    &projekt
                })
            );
            if let Some(deck) = &deck {
                pfad.push_str(&format!("&seqDeck={}", url_kodieren(deck)));
            }
            let antwort = match self.motor.hole(&pfad) {
                Ok(a) => a,
                Err(e) => return self.motor_fehler(&projekt, &e),
            };
            if antwort.status != 200 {
                return absage(
                    &format!(
                        "Live-Sequenzer nicht lesbar (Status {}): {}",
                        antwort.status,
                        antwort.rumpf.trim()
                    ),
                    None,
                    "abgelehnt",
                );
            }
            (antwort.wert(), None)
        } else {
            match self.kanonisch(&projekt) {
                Ok((p, r)) => (p, Some(r)),
                Err(e) => return e,
            }
        };
        let Some(state) = state_mut(&mut dokument, deck.as_deref()) else {
            return absage(
                "Das Projekt hat an dieser Adresse keinen Sequenzer",
                revision.as_deref(),
                "nicht_gefunden",
            );
        };
        if !state.is_object() {
            return absage(
                "Der gespeicherte Sequenzerzustand fehlt",
                revision.as_deref(),
                "nicht_gefunden",
            );
        }
        if aktion == "anlegen" {
            // Neue Musterproduktion beginnt im Einzelmuster. Die gespeicherten
            // Kettenglieder bleiben wie beim UI-Client vollständig erhalten.
            state["chainEnabled"] = json!(false);
        }

        if aktion == "aktivieren" {
            let starten = match args.get("starten") {
                None | Some(Value::Null) => false,
                Some(Value::Bool(an)) => *an,
                _ => {
                    return absage(
                        "starten ist wahr oder falsch",
                        revision.as_deref(),
                        "ungueltig",
                    );
                }
            };
            let takt = match args.get("abTakt") {
                None | Some(Value::Null) => 0.0,
                Some(v) => match v
                    .as_f64()
                    .filter(|n| n.is_finite() && *n >= 0.0 && *n <= 1_000_000.0)
                {
                    Some(n) => n,
                    None => {
                        return absage(
                            "abTakt braucht eine endliche Position von 0 bis 1000000",
                            revision.as_deref(),
                            "ungueltig",
                        );
                    }
                },
            };
            let (muster, auf_takt) = match wechselwunsch(args, starten, klang_laden) {
                Ok(wunsch) => wunsch,
                Err(satz) => return absage(&satz, revision.as_deref(), "ungueltig"),
            };
            if let Some(muster) = &muster
                && !state["patternIds"]
                    .as_array()
                    .is_some_and(|ids| ids.contains(&json!(muster)))
            {
                return absage(
                    "Dieses Muster gehört nicht zum adressierten Sequenzer; lesen nennt sie",
                    revision.as_deref(),
                    "nicht_gefunden",
                );
            }
            let starten = starten || auf_takt.is_some();
            let mut felder =
                json!({"projekt":projekt,"abTakt":takt,"klangLaden":klang_laden,"spielen":starten});
            if let Some(muster) = &muster {
                // Wie der Druck auf die Kachel: genau dieses Muster, die Kette ruht, die Datei bleibt.
                felder["muster"] = json!(muster);
                felder["kette"] = json!(false);
            }
            if let Some(takte) = auf_takt {
                // Fortsetzen statt ersetzen, und der Plan folgt weiter jedem Schreiben — so stellt ihn auch die
                // Oberfläche.
                felder["nahtlos"] = json!(true);
                felder["folgen"] = json!(true);
                if takte > 0 {
                    felder["wechselTakte"] = json!(takte);
                }
            }
            if let Some(deck) = &deck {
                felder["seqDeck"] = json!(deck);
            }
            let antwort = match self.sende_erwartet(
                "seqZeitlinieAktivieren",
                felder,
                &["seqZeitlinie", "error"],
                Duration::from_secs(60),
            ) {
                Ok(Antwort::Ok(a)) => a,
                Ok(Antwort::Absage { code, satz }) => {
                    return absage(&satz, revision.as_deref(), &code);
                }
                Err(e) => return self.leitung_fehler(&e),
            };
            // Trug die Engine einen anderen oder noch keinen Projektklang, hat sie den richtigen selbst geladen und sagt
            // es.
            let nachgeladen = antwort["hinweise"].as_array().is_some_and(|saetze| {
                saetze
                    .iter()
                    .filter_map(Value::as_str)
                    .any(|satz| satz.contains(KLANG_NACHGELADEN))
            });
            let mut ergebnis = json!({"seqDeck":deck.as_deref().unwrap_or("global"),"startAngefordert":starten,"zeitlinie":antwort});
            if let Some(takte) = auf_takt {
                let wartet = ergebnis["zeitlinie"]["wartet"] == true;
                let rest = ergebnis["zeitlinie"]["restTakte"].as_f64();
                ergebnis["wechsel"] = json!({"aufTakt":takte,"wartet":wartet,
                "restTakte":rest.map(|r| crate::zustand::runde(r, 2)),
                "satz":if wartet {
                    format!("Das neue Muster setzt auf der nächsten Grenze von {takte} Takt(en) bei seinem Takt 1 ein; bis dahin klingt das alte.")
                } else {
                    "Es gilt sofort: nichts lief, ein anderes Projekt klang, oder verlangt war sofort.".to_string()
                }});
            }
            if klang_laden || nachgeladen {
                ergebnis["klang"] = json!("projekt");
            } else {
                // Gespielt wird mit dem, was an der Adresse steht - und die Antwort
                // sagt, wie der gespeicherte Klang dazukommt.
                ergebnis["klang"] = json!("live");
                ergebnis["hinweis"] = json!(
                    "Gespielt werden die Noten des Projekts mit dem Klang, der an dieser Adresse \
                     steht. Den gespeicherten Klang lädt aktivierenMitKlang oder ueberschreiben (sequenzerKlangLaden): \
                     Er ersetzt Klänge, Stimmenzahl, Kanalzug, Tempo, Swing und Clips der Adresse."
                );
            }
            return self.werkzeug_ok(&projekt, revision.as_deref(), "aktiviert", ergebnis);
        }

        if [
            "anlegen",
            "auswaehlen",
            "einstellungen",
            "klangUebernehmen",
            "schuetzen",
        ]
        .contains(&aktion)
        {
            let mut umbenannt = Vec::new();
            let erwartet = if aktion == "anlegen" {
                "neu".to_string()
            } else {
                let Some(erwartet) = text_von(args, "erwartet") else {
                    return absage(
                        "Diese Änderung braucht erwartet aus noten_lesen",
                        revision.as_deref(),
                        "unvollstaendig",
                    );
                };
                if revision.as_deref() != Some(erwartet.as_str()) {
                    return absage(
                        "Der Projektstand hat sich geändert; geschrieben wurde nichts",
                        revision.as_deref(),
                        "konflikt",
                    );
                }
                if aktion == "einstellungen" {
                    dokument = match einstellungen(&dokument, args, deck.as_deref()) {
                        Ok(p) => p,
                        Err(e) => return absage(&e, revision.as_deref(), "ungueltig"),
                    };
                } else if aktion == "schuetzen" {
                    dokument = match schutz_setzen(&dokument, args, deck.as_deref()) {
                        Ok(p) => p,
                        Err(e) => return absage(&e, revision.as_deref(), "ungueltig"),
                    };
                } else if aktion == "klangUebernehmen" {
                    let mut pfad = format!("/seq-projekt?name={}", url_kodieren(&projekt));
                    if let Some(deck) = &deck {
                        pfad.push_str(&format!("&seqDeck={}", url_kodieren(deck)));
                    }
                    let antwort = match self.motor.hole(&pfad) {
                        Ok(a) => a,
                        Err(e) => return self.motor_fehler(&projekt, &e),
                    };
                    if antwort.status != 200 {
                        return absage(
                            &format!(
                                "Live-Klang nicht lesbar (Status {}): {}",
                                antwort.status,
                                antwort.rumpf.trim()
                            ),
                            revision.as_deref(),
                            "abgelehnt",
                        );
                    }
                    let live = antwort.wert();
                    // Nur der Klang dieses Projekts kommt in seine Datei zurück.
                    if let Some(grund) = crate::sequenzer_klang_merge::klang_fremd(&live, &projekt)
                    {
                        return absage(
                            &format!(
                                "{grund}; übernommen wurde nichts. aktivierenMitKlang lädt den Klang des Projekts, danach \
                                 stellen und übernehmen. Ein neues Projekt aus dem Live-Stand legt anlegen an."
                            ),
                            revision.as_deref(),
                            "abgelehnt",
                        );
                    }
                    let mut neu = match crate::sequenzer_klang_merge::klang_uebernehmen(
                        &dokument,
                        &live,
                        deck.as_deref(),
                    ) {
                        Ok(p) => p,
                        Err(e) => return absage(&e, revision.as_deref(), "ungueltig"),
                    };
                    umbenannt = self.spurnamen_folgen(&dokument, &mut neu);
                    dokument = neu;
                } else {
                    let Some(muster) = text_von(args, "muster") else {
                        return absage(
                            "auswaehlen braucht eine Musterkennung",
                            revision.as_deref(),
                            "unvollstaendig",
                        );
                    };
                    if !state["patternIds"]
                        .as_array()
                        .is_some_and(|ids| ids.contains(&json!(muster)))
                    {
                        return absage(
                            "Dieses Muster gehört nicht zum adressierten Sequenzer",
                            revision.as_deref(),
                            "nicht_gefunden",
                        );
                    }
                    state["selectedPatternId"] = json!(muster);
                    state["playingPatternId"] = json!(muster);
                    state["chainEnabled"] = json!(false);
                }
                if let Some(edit) = dokument["editRevision"].as_u64() {
                    dokument["editRevision"] = json!(edit.saturating_add(1));
                }
                erwartet
            };
            let mut pfad = format!(
                "/projekt?name={}&format=kanonisch&erwartet={}&sitzung={}",
                url_kodieren(&projekt),
                url_kodieren(&erwartet),
                self.sitzung
            );
            if aktion == "anlegen" {
                // Dieses Projekt ist der Klang, der an der Adresse steht: Die Engine merkt es sich, damit aktivieren
                // und klangUebernehmen danach wissen, wem er gehört.
                pfad.push_str(&format!(
                    "&ausLive={}",
                    url_kodieren(deck.as_deref().unwrap_or("global"))
                ));
            }
            let antwort = match self.motor.setze(&pfad, &dokument.to_string()) {
                Ok(a) => a,
                Err(e) => return self.motor_fehler(&projekt, &e),
            };
            let wert = antwort.wert();
            if antwort.status == 409 {
                return absage(
                    "Das Projekt existiert bereits oder sein Stand hat sich geändert; geschrieben wurde nichts",
                    wert["revision"].as_str(),
                    "konflikt",
                );
            }
            if antwort.status != 200 {
                return absage(
                    &format!(
                        "Projekt nicht gespeichert (Status {}): {}",
                        antwort.status,
                        antwort.rumpf.trim()
                    ),
                    revision.as_deref(),
                    "abgelehnt",
                );
            }
            let neu = wert["revision"].as_str().or(antwort.revision.as_deref());
            let mut quittung = schreib_quittung(uebersicht(&dokument, deck.as_deref()), &wert);
            if !umbenannt.is_empty() {
                quittung["umbenannt"] = json!(umbenannt);
            }
            return self.werkzeug_ok(
                wert["projekt"].as_str().unwrap_or(&projekt),
                neu,
                "geschrieben",
                quittung,
            );
        }
        self.werkzeug_ok(
            &projekt,
            revision.as_deref(),
            if revision.is_some() { "ok" } else { "snapshot" },
            uebersicht(&dokument, deck.as_deref()),
        )
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Rechte;
    use crate::testhilfe::{Puppenleitung, Puppenmotor, alle_rechte, bild_mit, dienst_mit, rufe};
    use std::sync::Arc;
    fn projekt() -> Value {
        json!({"editRevision":3,"globalSequencer":{"id":"seq","trackIds":["t1"],"state":{"patternIds":["p1","p2"],"selectedPatternId":"p1","playingPatternId":"p1","chainEnabled":true}},"tracks":[{"id":"t1","content":{"kind":"instrument","instrument":{"name":"sub"}}}],"patterns":[{"id":"p1","ownerId":"seq","notes":[]},{"id":"p2","ownerId":"seq","notes":[]}]})
    }
    #[test]
    fn favoritenschutz_ist_adressiert_lesbar_und_freigebbar() {
        let p = projekt();
        let protected = schutz_setzen(&p, &json!({"muster":"p2","geschuetzt":true}), None).unwrap();
        assert!(p.get("extensions").is_none());
        assert_eq!(
            uebersicht(&protected, None)["favoritenschutz"]["patternIds"],
            json!(["p2"])
        );
        let released =
            schutz_setzen(&protected, &json!({"muster":"p2","geschuetzt":false}), None).unwrap();
        assert_eq!(
            released["extensions"]["favoriteProtection"]["patternIds"],
            json!([])
        );
        assert!(schutz_setzen(&p, &json!({"muster":"fremd","geschuetzt":true}), None).is_err());
        assert!(schutz_setzen(&p, &json!({"geschuetzt":"ja"}), None).is_err());
        let version = schutz_setzen(&p, &json!({"geschuetzt":true}), None).unwrap();
        assert_eq!(version["extensions"]["favoriteProtection"]["project"], true);
    }

    #[test]
    fn mcp_schutzaktion_schreibt_mit_cas_und_variante_quittiert_den_neuen_namen() {
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet_mit_revision("format=kanonisch", 200, &projekt().to_string(), "r1");
        let d = dienst_mit(Arc::clone(&motor), alle_rechte());
        let (r, e) = rufe(
            &d,
            "sequenzer_projekt",
            json!({
                "aktion":"schuetzen","projekt":"Favorit","erwartet":"r1","muster":"p2","geschuetzt":true
            }),
        );
        assert!(!e, "{r}");
        let calls = motor.rufe.lock().unwrap();
        let put = calls.iter().find(|(method, _, _)| method == "PUT").unwrap();
        assert!(put.1.contains("erwartet=r1"));
        let body: Value = serde_json::from_str(&put.2).unwrap();
        assert_eq!(
            body["extensions"]["favoriteProtection"]["patternIds"],
            json!(["p2"])
        );
        drop(calls);
        let mut confirmation = projekt();
        confirmation["projekt"] = json!("Favorit Variante abc");
        confirmation["varianteVon"] = json!("Favorit");
        confirmation["revision"] = json!("r2");
        motor.antwortet_mit_revision("format=kanonisch", 200, &confirmation.to_string(), "r1");
        let (r, e) = rufe(
            &d,
            "sequenzer_projekt",
            json!({
                "aktion":"einstellungen","projekt":"Favorit","erwartet":"r1","bpm":130
            }),
        );
        assert!(!e, "{r}");
        assert_eq!(r["projektname"], "Favorit Variante abc");
        assert_eq!(r["varianteVon"], "Favorit");
    }
    /// Die Herkunft einer WAV ist lesbar, und ob ihr Stand noch gilt, hängt am Bearbeitungsstand
    /// — eine andere Dateirevision (Metadaten geschrieben) ändert daran nichts.
    #[test]
    fn herkunft_lesen_bindet_an_den_bearbeitungsstand_nicht_an_die_dateirevision() {
        let herkunft = json!({"v":1,"projekt":"Lang","projektId":"p","revision":"r1","editRevision":7,
            "adresse":"global","ppq":960,"bpm":120.0,"laenge":{"tick":3840,"subTick":0},
            "folge":[{"muster":"m","laenge":{"tick":3840,"subTick":0},"wiederholungen":1,"spuren":["t1"]}]});
        for (edit, aktuell) in [(7, true), (8, false)] {
            let motor = Arc::new(Puppenmotor::default());
            motor.antwortet("/seq-herkunft", 200, &herkunft.to_string());
            motor.antwortet_mit_revision(
                "format=kanonisch",
                200,
                &json!({"id":"p","editRevision":edit,"ppq":960}).to_string(),
                "r9",
            );
            let d = dienst_mit(Arc::clone(&motor), Rechte::vorgabe());
            let (r, e) = rufe(
                &d,
                "sequenzer_projekt",
                json!({"aktion":"herkunftLesen","pfad":"C:/beats/lang.wav"}),
            );
            assert!(!e, "{r}");
            assert_eq!(r["quelleAktuell"], aktuell, "{r}");
            assert_eq!(r["herkunft"]["folge"][0]["muster"], "m");
            assert_eq!(motor.rufzahl("PUT"), 0);
        }
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet("/seq-herkunft", 404, "Keine Sequenzerherkunft festgehalten");
        let d = dienst_mit(Arc::clone(&motor), Rechte::vorgabe());
        let (r, e) = rufe(
            &d,
            "sequenzer_projekt",
            json!({"aktion":"herkunftLesen","pfad":"C:/fremd.wav"}),
        );
        assert!(!e, "{r}");
        assert!(r["herkunft"].is_null());
        assert!(rufe(&d, "sequenzer_projekt", json!({"aktion":"herkunftLesen"})).1);
    }

    /// `abschnitt` schickt dieselbe Tat wie die Abschnittsleiste, Takte als exakte Ticks,
    /// CAS und Sitzung am Pfad, und braucht `bearbeiten`.
    #[test]
    fn abschnitt_schickt_die_tat_der_abschnittsleiste_mit_exakten_ticks() {
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet(
            "format=bearbeitung",
            200,
            r#"{"revision":"r2","bearbeitung":"gemerkt","marke":"Abschnitt anlegen"}"#,
        );
        let d = dienst_mit(Arc::clone(&motor), alle_rechte());
        let (r, e) = rufe(
            &d,
            "sequenzer_projekt",
            json!({"aktion":"abschnitt","projekt":"Lied","erwartet":"r1",
                "abschnitt":{"aktion":"anlegen","muster":"m1","name":"Strophe","startTakt":2,"laengeTakte":0.25}}),
        );
        assert!(!e, "{r}");
        assert_eq!(r["bearbeitung"], "gemerkt");
        let calls = motor.rufe.lock().unwrap();
        let put = calls.iter().find(|(m, _, _)| m == "PUT").unwrap();
        for teil in ["format=bearbeitung", "erwartet=r1", "sitzung="] {
            assert!(put.1.contains(teil), "{}", put.1);
        }
        let body: Value = serde_json::from_str(&put.2).unwrap();
        assert_eq!(
            body,
            json!({"tat":"seqAbschnitt","aktion":"anlegen","muster":"m1","name":"Strophe",
                "start":{"tick":7680,"subTick":0},"duration":{"tick":960,"subTick":0}})
        );
        drop(calls);
        // Kein ganzer Tick, fehlender Name, unbekannte Aktion: nichts geht hinaus.
        for falsch in [
            json!({"aktion":"wiederholen","clip":"c","startTakt":0.0001}),
            json!({"aktion":"umbenennen","clip":"c"}),
            json!({"aktion":"loeschen","clip":"c"}),
        ] {
            let (r, e) = rufe(
                &d,
                "sequenzer_projekt",
                json!({"aktion":"abschnitt","projekt":"Lied","erwartet":"r1","abschnitt":falsch}),
            );
            assert!(e, "{r}");
        }
        assert_eq!(motor.rufzahl("PUT"), 1);
        let nur_lesen = dienst_mit(Arc::clone(&motor), Rechte::vorgabe());
        let (r, e) = rufe(
            &nur_lesen,
            "sequenzer_projekt",
            json!({"aktion":"abschnitt","projekt":"Lied","erwartet":"r1",
                "abschnitt":{"aktion":"umbenennen","clip":"c","name":"Refrain"}}),
        );
        assert!(e);
        assert_eq!(r["status"], "recht_fehlt", "{r}");
        assert_eq!(motor.rufzahl("PUT"), 1);
    }

    #[test]
    fn sequenzerprojekt_quittiert_den_tatsaechlichen_verlauf_statt_undo_anzunehmen() {
        let aus = json!({"seqDeck":"global","ausgewaehlt":"p1"});
        for bearbeitung in ["gemerkt", "nichts", "unbekannt", "zuGross"] {
            let quittung = json!({"revision":"r2","bearbeitung":bearbeitung,
                "bearbeitungGrund":"extensions nicht ruecknehmbar","rueckgaengig":0,
                "wiederholen":2,"bytes":123,"budgetBytes":4096,"marke":null,
                "markeVor":"Note setzen","editRevision":4});
            let antwort = schreib_quittung(aus.clone(), &quittung);
            assert_eq!(antwort["ausgewaehlt"], "p1");
            for (feld, wert) in quittung.as_object().unwrap() {
                if feld != "revision" {
                    assert_eq!(&antwort[feld], wert, "{bearbeitung}: {feld}");
                }
            }
        }
        assert_eq!(schreib_quittung(aus.clone(), &json!({})), aus);
    }
    #[test]
    fn sequenzerprojekt_neu_snapshot_und_auswahl_gehen_mit_revision_und_sitzung() {
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet("/seq-projekt", 200, &projekt().to_string());
        motor.antwortet_mit_revision("format=kanonisch", 200, &projekt().to_string(), "r1");
        let d = dienst_mit(Arc::clone(&motor), alle_rechte());
        let (r, e) = rufe(
            &d,
            "sequenzer_projekt",
            json!({"aktion":"anlegen","projekt":"Neu","erwartet":"neu"}),
        );
        assert!(!e, "{r}");
        let (r, e) = rufe(
            &d,
            "sequenzer_projekt",
            json!({"aktion":"auswaehlen","projekt":"Neu","erwartet":"r1","muster":"p2"}),
        );
        assert!(!e, "{r}");
        assert_eq!(r["ausgewaehlt"], "p2");
        let rufe = motor.rufe.lock().unwrap();
        let puts: Vec<_> = rufe.iter().filter(|(m, _, _)| m == "PUT").collect();
        assert_eq!(puts.len(), 2);
        assert!(puts[0].1.contains("erwartet=neu") && puts[0].1.contains("sitzung=4711"));
        assert!(
            puts[0].1.contains("&ausLive=global") && !puts[1].1.contains("ausLive"),
            "nur das Anlegen bindet den Live-Klang an das Projekt"
        );
        let neu: Value = serde_json::from_str(&puts[0].2).unwrap();
        assert_eq!(neu["globalSequencer"]["state"]["chainEnabled"], false);
        assert_eq!(neu["patterns"], projekt()["patterns"]);
        let body: Value = serde_json::from_str(&puts[1].2).unwrap();
        assert_eq!(body["globalSequencer"]["state"]["chainEnabled"], false);
        assert_eq!(body["editRevision"], 4);
    }
    #[test]
    fn sequenzerprojekt_aktionen_pruefen_ihr_eigenes_recht_vor_dem_draht() {
        let motor = Arc::new(Puppenmotor::default());
        let d = dienst_mit(Arc::clone(&motor), Rechte::vorgabe());
        for (aktion, recht) in [
            ("anlegen", "bearbeiten"),
            ("auswaehlen", "bearbeiten"),
            ("einstellungen", "bearbeiten"),
            ("klangUebernehmen", "bearbeiten"),
            ("schuetzen", "bearbeiten"),
            ("aktivieren", "spielen"),
            ("stopp", "spielen"),
        ] {
            let (r, e) = rufe(
                &d,
                "sequenzer_projekt",
                json!({"aktion":aktion,"projekt":"Set","erwartet":"neu"}),
            );
            assert!(e);
            assert_eq!(r["recht"], recht);
        }
        assert_eq!(motor.rufzahl("GET"), 0);
        assert_eq!(motor.rufzahl("PUT"), 0);
    }
    #[test]
    fn sequenzerprojekt_aktivierung_und_stop_adressieren_nur_das_gewaehlte_deck() {
        let motor = Arc::new(Puppenmotor::default());
        let mut p = projekt();
        p["decks"] =
            json!([{"id":"deckB","address":1,"sequencer":p["globalSequencer"]["state"].clone()}]);
        motor.antwortet_mit_revision("format=kanonisch", 200, &p.to_string(), "r1");
        let leitung = Arc::new(Puppenleitung::neu(bild_mit(2)));
        leitung.antwortet(
            "seqZeitlinieAktivieren",
            json!({"type":"seqZeitlinie","aktiv":true,"adresse":1}),
        );
        let d = Dienst::neu(motor, leitung.clone(), alle_rechte(), 4711);
        let (r, e) = rufe(
            &d,
            "sequenzer_projekt",
            json!({"aktion":"aktivieren","projekt":"Set","seqDeck":"b","starten":true}),
        );
        assert!(!e, "{r}");
        let (r, e) = rufe(
            &d,
            "sequenzer_projekt",
            json!({"aktion":"stopp","seqDeck":"b"}),
        );
        assert!(!e, "{r}");
        let gesendet = leitung.gesendet();
        assert_eq!(
            gesendet.iter().map(|(t, _)| t.as_str()).collect::<Vec<_>>(),
            ["seqZeitlinieAktivieren", "seqStop", "seqZeitlinieStopp"]
        );
        assert!(gesendet.iter().all(|(_, f)| f["seqDeck"] == "b"));
        // Aktivieren lädt keinen Klang - es nimmt nichts weg.
        assert_eq!(gesendet[0].1["klangLaden"], false);
        assert_eq!(gesendet[0].1["spielen"], true);
    }
    #[test]
    fn sequenzerprojekt_absage_und_fremde_muster_schreiben_nichts() {
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet_mit_revision("format=kanonisch", 200, &projekt().to_string(), "r1");
        let d = dienst_mit(Arc::clone(&motor), alle_rechte());
        for args in [
            json!({"aktion":"auswaehlen","projekt":"Set","muster":"fremd","erwartet":"r1"}),
            json!({"aktion":"auswaehlen","projekt":"Set","muster":"p2","erwartet":"alt"}),
            json!({"aktion":"anlegen","projekt":"Set","erwartet":"r1"}),
        ] {
            assert!(rufe(&d, "sequenzer_projekt", args).1);
        }
        assert_eq!(motor.rufzahl("PUT"), 0);
    }

    #[test]
    fn sequenzerprojekt_klanguebernahme_prueft_cas_vor_snapshot_und_schreibt_einen_sitzungsschritt()
    {
        let motor = Arc::new(Puppenmotor::default());
        let mut vorher = projekt();
        vorher["tracks"][0]["name"] = json!("Sub");
        let mut live = vorher.clone();
        live["tracks"][0]["content"]["instrument"]["name"] = json!("bass");
        live["tracks"][0]["content"]["instrument"]["parameters"] = json!({"druck":0.7});
        motor.antwortet_mit_revision("format=kanonisch", 200, &vorher.to_string(), "r1");
        motor.antwortet("/seq-projekt", 200, &live.to_string());
        let d = dienst_mit(Arc::clone(&motor), alle_rechte());
        let (r, e) = rufe(
            &d,
            "sequenzer_projekt",
            json!({"aktion":"klangUebernehmen","projekt":"Set","erwartet":"alt"}),
        );
        assert!(e);
        assert_eq!(r["status"], "konflikt");
        assert!(
            !motor
                .rufe
                .lock()
                .unwrap()
                .iter()
                .any(|(_, p, _)| p.contains("/seq-projekt"))
        );
        let (r, e) = rufe(
            &d,
            "sequenzer_projekt",
            json!({"aktion":"klangUebernehmen","projekt":"Set","erwartet":"r1"}),
        );
        assert!(!e, "{r}");
        let rufe = motor.rufe.lock().unwrap();
        let puts: Vec<_> = rufe.iter().filter(|(m, _, _)| m == "PUT").collect();
        assert_eq!(puts.len(), 1);
        assert!(puts[0].1.contains("erwartet=r1") && puts[0].1.contains("sitzung=4711"));
        let body: Value = serde_json::from_str(&puts[0].2).unwrap();
        assert_eq!(body["patterns"], vorher["patterns"]);
        assert_eq!(body["globalSequencer"], vorher["globalSequencer"]);
        assert_eq!(body["tracks"][0]["id"], "t1");
        assert_eq!(
            body["tracks"][0]["content"]["instrument"]["parameters"]["druck"],
            0.7
        );
        assert_eq!(body["editRevision"], 4);
        assert_eq!(
            body["tracks"][0]["name"], "Bass",
            "der Name folgt dem Klang"
        );
        assert_eq!(r["umbenannt"], json!([["Sub", "Bass"]]), "{r}");
    }

    #[test]
    fn sequenzerprojekt_klanguebernahme_nimmt_nur_den_klang_dieses_projekts() {
        for (herkunft, geht) in [
            (json!({"projekt":"Anderes","editRevision":2}), false),
            (Value::Null, false),
            (json!({"projekt":"Set","editRevision":3}), true),
        ] {
            let motor = Arc::new(Puppenmotor::default());
            let mut live = projekt();
            live["klangHerkunft"] = herkunft.clone();
            motor.antwortet_mit_revision("format=kanonisch", 200, &projekt().to_string(), "r1");
            motor.antwortet("/seq-projekt", 200, &live.to_string());
            let d = dienst_mit(Arc::clone(&motor), alle_rechte());
            let (r, e) = rufe(
                &d,
                "sequenzer_projekt",
                json!({"aktion":"klangUebernehmen","projekt":"Set","erwartet":"r1"}),
            );
            assert_eq!(!e, geht, "{herkunft}: {r}");
            assert_eq!(motor.rufzahl("PUT"), usize::from(geht), "{herkunft}");
            if !geht {
                assert_eq!(r["status"], "abgelehnt");
            }
        }
    }

    /// Hat die Engine den Projektklang selbst nachgeladen, sagt die Antwort es — und verweist nicht auf einen Weg, ihn
    /// zu laden. Der Wortlaut ist der der Engine.
    #[test]
    fn sequenzerprojekt_aktivieren_sagt_wenn_die_engine_den_klang_nachlud() {
        let quelle = include_str!("../../server/ws.rs");
        assert_eq!(
            quelle.matches(KLANG_NACHGELADEN).count(),
            2,
            "beide Sätze der Engine tragen den Wortlaut, an dem der Adapter sie erkennt"
        );
        for (hinweise, klang) in [
            (
                json!([
                    "Die Engine trug noch keinen Klang eines Projekts; geladen ist jetzt der von Set."
                ]),
                "projekt",
            ),
            (
                json!([
                    "Die Engine trägt noch keinen Klang eines Projekts; gespielt wird mit den Klängen, die an dieser Adresse stehen."
                ]),
                "live",
            ),
        ] {
            let motor = Arc::new(Puppenmotor::default());
            motor.antwortet_mit_revision("format=kanonisch", 200, &projekt().to_string(), "r1");
            let leitung = Arc::new(Puppenleitung::neu(bild_mit(2)));
            leitung.antwortet(
                "seqZeitlinieAktivieren",
                json!({"type":"seqZeitlinie","aktiv":true,"spielend":false,"hinweise":hinweise}),
            );
            let d = Dienst::neu(motor, leitung, alle_rechte(), 4711);
            let (r, e) = rufe(
                &d,
                "sequenzer_projekt",
                json!({"aktion":"aktivieren","projekt":"Set"}),
            );
            assert!(!e, "{r}");
            assert_eq!(r["klang"], klang);
            assert_eq!(r.get("hinweis").is_some(), klang == "live");
        }
    }

    #[test]
    fn sequenzerprojekt_aktivieren_startet_nur_auf_ausdruecklichen_wunsch() {
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet_mit_revision("format=kanonisch", 200, &projekt().to_string(), "r1");
        let leitung = Arc::new(Puppenleitung::neu(bild_mit(2)));
        leitung.antwortet(
            "seqZeitlinieAktivieren",
            json!({"type":"seqZeitlinie","aktiv":true,"spielend":false}),
        );
        let d = Dienst::neu(motor, leitung.clone(), alle_rechte(), 4711);
        let (r, e) = rufe(
            &d,
            "sequenzer_projekt",
            json!({"aktion":"aktivieren","projekt":"Set"}),
        );
        assert!(!e, "{r}");
        assert_eq!(r["startAngefordert"], false);
        assert_eq!(
            leitung.gesendet(),
            [(
                "seqZeitlinieAktivieren".to_string(),
                json!({"projekt":"Set","abTakt":0.0,"klangLaden":false,"spielen":false})
            )]
        );
        // Die Antwort sagt, womit gespielt wird und wie der gespeicherte Klang dazukommt.
        assert_eq!(r["klang"], "live");
        assert!(
            r["hinweis"]
                .as_str()
                .expect("Hinweis")
                .contains("ueberschreiben (sequenzerKlangLaden)"),
            "{r}"
        );
    }

    /// Der Agent wechselt auf der Eins: Mit `muster` und `starten` wartet der neue Plan auf den nächsten Takt,
    /// `aufTakt` wählt mehr, 0 schaltet das Warten ab.
    #[test]
    fn sequenzerprojekt_wechselt_das_muster_auf_der_eins() {
        let mut quelle = projekt();
        quelle["globalSequencer"]["state"]["patternIds"] = json!(["m1", "m2"]);
        let dienst = |antwort: Value| {
            let motor = Arc::new(Puppenmotor::default());
            motor.antwortet_mit_revision("format=kanonisch", 200, &quelle.to_string(), "r1");
            let leitung = Arc::new(Puppenleitung::neu(bild_mit(2)));
            leitung.antwortet("seqZeitlinieAktivieren", antwort);
            let d = Dienst::neu(motor, leitung.clone(), alle_rechte(), 4711);
            (d, leitung)
        };
        let wartend = json!({"type":"seqZeitlinie","aktiv":true,"spielend":true,"wartet":true,"restTakte":0.756});
        for (mehr, takte) in [
            (json!({"muster":"m2","starten":true}), Some(1)),
            (json!({"muster":"m2","aufTakt":4}), Some(4)),
            (json!({"muster":"m2","aufTakt":0}), None),
        ] {
            let (d, leitung) = dienst(wartend.clone());
            let mut args = json!({"aktion":"aktivieren","projekt":"Set"});
            for (k, v) in mehr.as_object().unwrap() {
                args[k] = v.clone();
            }
            let (r, e) = rufe(&d, "sequenzer_projekt", args);
            assert!(!e, "{r}");
            let mut soll = json!({"projekt":"Set","abTakt":0.0,"klangLaden":false,"spielen":true,
                "muster":"m2","kette":false,"nahtlos":true,"folgen":true});
            if let Some(takte) = takte {
                soll["wechselTakte"] = json!(takte);
            }
            assert_eq!(
                leitung.gesendet(),
                [("seqZeitlinieAktivieren".to_string(), soll)]
            );
            assert_eq!(r["wechsel"]["wartet"], true);
            assert_eq!(r["wechsel"]["restTakte"], 0.76);
        }
        let (d, leitung) = dienst(wartend);
        for (mehr, status) in [
            (json!({"muster":"fremd","starten":true}), "nicht_gefunden"),
            (json!({"aufTakt":3}), "ungueltig"),
            (json!({"aufTakt":1,"abTakt":2}), "ungueltig"),
            (json!({"aufTakt":1,"starten":false}), "ungueltig"),
        ] {
            let mut args = json!({"aktion":"aktivieren","projekt":"Set"});
            for (k, v) in mehr.as_object().unwrap() {
                args[k] = v.clone();
            }
            let (r, e) = rufe(&d, "sequenzer_projekt", args);
            assert!(e, "{r}");
            assert_eq!(r["status"], status, "{r}");
        }
        assert!(leitung.gesendet().is_empty());
    }

    #[test]
    fn sequenzerprojekt_klangladen_bleibt_ausdruecklich_und_klangladen_feld_wird_nicht_still_uebernommen()
     {
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet_mit_revision("format=kanonisch", 200, &projekt().to_string(), "r1");
        let leitung = Arc::new(Puppenleitung::neu(bild_mit(2)));
        leitung.antwortet(
            "seqZeitlinieAktivieren",
            json!({"type":"seqZeitlinie","aktiv":true,"spielend":true}),
        );
        let d = Dienst::neu(motor, leitung.clone(), alle_rechte(), 4711);
        // Ein Feld klangLaden kennt sequenzer_projekt nicht: Das Schema lässt es nicht zu ...
        assert!(schema()["properties"].get("klangLaden").is_none());
        assert_eq!(schema()["additionalProperties"], false);
        // ... und wer es trotzdem schickt, lädt damit keinen Klang.
        let (r, e) = rufe(
            &d,
            "sequenzer_projekt",
            json!({"aktion":"aktivieren","projekt":"Set","klangLaden":true,"starten":true}),
        );
        assert!(!e, "{r}");
        assert_eq!(leitung.gesendet()[0].1["klangLaden"], false);
        // Über ueberschreiben geht es.
        let (r, e) = rufe(
            &d,
            "ueberschreiben",
            json!({"aktion":"sequenzerKlangLaden","projekt":"Set","seqDeck":"b","starten":true}),
        );
        // Das Projekt hat an Adresse b keinen Sequenzer: abgelehnt, nichts gesendet.
        assert!(e, "{r}");
        assert_eq!(leitung.gesendet().len(), 1);
        let (r, e) = rufe(
            &d,
            "ueberschreiben",
            json!({"aktion":"sequenzerKlangLaden","projekt":"Set","starten":true}),
        );
        assert!(!e, "{r}");
        assert_eq!(r["klang"], "projekt");
        assert!(r.get("hinweis").is_none(), "{r}");
        let gesendet = leitung.gesendet();
        assert_eq!(gesendet.len(), 2);
        assert_eq!(
            gesendet[1],
            (
                "seqZeitlinieAktivieren".to_string(),
                json!({"projekt":"Set","abTakt":0.0,"klangLaden":true,"spielen":true})
            )
        );
        // Kontrolle: Ohne das Recht bearbeiten geht ueberschreiben nicht.
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet_mit_revision("format=kanonisch", 200, &projekt().to_string(), "r1");
        let leitung = Arc::new(Puppenleitung::neu(bild_mit(2)));
        let nur_spielen = Rechte::vorgabe().mit(Recht::Spielen);
        let d = Dienst::neu(motor, leitung.clone(), nur_spielen, 4711);
        let (r, e) = rufe(
            &d,
            "ueberschreiben",
            json!({"aktion":"sequenzerKlangLaden","projekt":"Set"}),
        );
        assert!(e);
        assert_eq!(r["status"], "recht_fehlt");
        assert_eq!(leitung.gesendet().len(), 0);
    }

    #[test]
    fn sequenzerprojekt_aktivieren_mit_klang_braucht_beide_rechte_und_sendet_einen_auftrag() {
        for (rechte, fehlt) in [
            (Rechte::vorgabe().mit(Recht::Spielen), "bearbeiten"),
            (Rechte::vorgabe().mit(Recht::Bearbeiten), "spielen"),
        ] {
            let motor = Arc::new(Puppenmotor::default());
            let leitung = Arc::new(Puppenleitung::neu(bild_mit(2)));
            let d = Dienst::neu(motor, leitung.clone(), rechte, 4711);
            let (r, e) = rufe(
                &d,
                "sequenzer_projekt",
                json!({"aktion":"aktivierenMitKlang","projekt":"Set"}),
            );
            assert!(e);
            assert_eq!(r["recht"], fehlt);
            assert!(leitung.gesendet().is_empty());
        }
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet_mit_revision("format=kanonisch", 200, &projekt().to_string(), "r1");
        let leitung = Arc::new(Puppenleitung::neu(bild_mit(2)));
        leitung.antwortet(
            "seqZeitlinieAktivieren",
            json!({"type":"seqZeitlinie","aktiv":true,"spielend":false}),
        );
        let d = Dienst::neu(motor, leitung.clone(), alle_rechte(), 4711);
        let (r, e) = rufe(
            &d,
            "sequenzer_projekt",
            json!({"aktion":"aktivierenMitKlang","projekt":"Set"}),
        );
        assert!(!e, "{r}");
        assert_eq!(r["klang"], "projekt");
        assert_eq!(leitung.gesendet().len(), 1);
        assert_eq!(leitung.gesendet()[0].1["klangLaden"], true);
        assert_eq!(leitung.gesendet()[0].1["spielen"], false);
    }

    #[test]
    fn sequenzerprojekt_einstellungen_aendern_laenge_und_owner_tempo_atomar_ohne_noten_oder_tempokarte()
     {
        let motor = Arc::new(Puppenmotor::default());
        let mut vorher = projekt();
        vorher["tempo"] = json!([{"at":{"tick":0},"bpm":128}]);
        vorher["patterns"][0]["length"] = json!({"tick":3840,"subTick":0});
        vorher["patterns"][0]["notes"] = json!([{"id":"n1","start":{"tick":120,"subTick":9},"duration":{"tick":5000,"subTick":17}}]);
        motor.antwortet_mit_revision("format=kanonisch", 200, &vorher.to_string(), "r1");
        let d = dienst_mit(Arc::clone(&motor), alle_rechte());
        let (r, e) = rufe(
            &d,
            "sequenzer_projekt",
            json!({"aktion":"einstellungen","projekt":"Set","muster":"p1","erwartet":"r1","laengeTicks":120,"laengeSubTicks":10,"bpm":141.5}),
        );
        assert!(!e, "{r}");
        let rufe = motor.rufe.lock().unwrap();
        let puts: Vec<_> = rufe.iter().filter(|(m, _, _)| m == "PUT").collect();
        assert_eq!(puts.len(), 1);
        assert!(puts[0].1.contains("erwartet=r1") && puts[0].1.contains("sitzung=4711"));
        let nachher: Value = serde_json::from_str(&puts[0].2).unwrap();
        assert_eq!(nachher["tempo"], vorher["tempo"]);
        assert_eq!(
            nachher["patterns"][0]["notes"],
            vorher["patterns"][0]["notes"]
        );
        assert_eq!(
            nachher["patterns"][0]["length"],
            json!({"tick":120,"subTick":10})
        );
        assert_eq!(nachher["patterns"][1], vorher["patterns"][1]);
        assert_eq!(nachher["globalSequencer"]["state"]["tempoBpm"], 141.5);
        assert_eq!(nachher["globalSequencer"]["state"]["chainEnabled"], true);
        assert_eq!(nachher["editRevision"], 4);
    }

    #[test]
    fn sequenzerprojekt_einstellungen_schneiden_keine_noten_ab_und_adressieren_nur_owner_tempo() {
        let mut p = projekt();
        p["patterns"][0]["length"] = json!({"tick":3840,"subTick":12});
        p["patterns"][0]["notes"] = json!([{"start":{"tick":120,"subTick":9}}]);
        for a in [
            json!({}),
            json!({"muster":"p1","laengeTicks":120,"laengeSubTicks":9}),
            json!({"muster":"p1","laengeTicks":120}),
            json!({"muster":"p1","laengeTicks":0}),
            json!({"muster":"p1","laengeTicks":-1}),
            json!({"muster":"p1","laengeSubTicks":4294967296u64}),
            json!({"muster":"fremd","laengeTicks":960}),
            json!({"laengeTicks":960}),
            json!({"bpm":39.9}),
            json!({"bpm":221}),
            json!({"bpm":"120"}),
        ] {
            assert!(einstellungen(&p, &a, None).is_err(), "{a}");
        }
        let sub = einstellungen(&p, &json!({"muster":"p1","laengeSubTicks":27}), None).unwrap();
        assert_eq!(
            sub["patterns"][0]["length"],
            json!({"tick":3840,"subTick":27})
        );
        p["decks"] = json!([{"address":1,"sequencer":p["globalSequencer"]["state"].clone()}]);
        let nachher = einstellungen(&p, &json!({"bpm":150}), Some("b")).unwrap();
        assert_eq!(nachher["globalSequencer"], p["globalSequencer"]);
        assert_eq!(nachher["patterns"], p["patterns"]);
        assert_eq!(nachher["decks"][0]["sequencer"]["tempoBpm"], 150.0);
    }

    /// Tempo je Muster: `einstellungen` gibt es, stellt es und nimmt es wieder, und `lesen` nennt es am Muster und als das
    /// Tempo dessen, was spielt. Ohne eines steht in der Übersicht dasselbe wie immer.
    #[test]
    fn einstellungen_geben_und_nehmen_einem_muster_sein_tempo() {
        let mut p = projekt();
        p["globalSequencer"]["state"]["tempoBpm"] = json!(134);
        p["globalSequencer"]["state"]["chainEnabled"] = json!(false);
        let ohne = uebersicht(&p, None);
        assert_eq!(ohne["bpm"], 134);
        assert!(!ohne.to_string().contains("eigenesTempoBpm"));
        let an = json!({"muster":"p1","eigenesTempo":true,"bpm":159.4});
        let mit = einstellungen(&p, &an, None).unwrap();
        assert_eq!(mit["patterns"][0]["tempoBpm"], 159.4);
        assert_eq!(mit["globalSequencer"], p["globalSequencer"]);
        let mut spielt = mit.clone();
        spielt["globalSequencer"]["state"]["playingPatternId"] = json!("p1");
        let sicht = uebersicht(&spielt, None);
        assert_eq!(sicht["bpm"], 159.4);
        assert_eq!(sicht["musterListe"][0]["eigenesTempoBpm"], 159.4);
        let aus = json!({"muster":"p1","eigenesTempo":false});
        assert_eq!(einstellungen(&mit, &aus, None).unwrap(), p);
        for falsch in [
            json!({"eigenesTempo":true}),
            json!({"muster":"p1","eigenesTempo":"ja"}),
            json!({"muster":"p1","eigenesTempo":true,"bpm":30}),
        ] {
            assert!(einstellungen(&p, &falsch, None).is_err(), "{falsch}");
        }
    }
}
