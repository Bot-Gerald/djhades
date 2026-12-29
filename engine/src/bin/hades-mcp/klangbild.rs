//! `spektrum` mit `projekt`: das Klangbild einer Spur als Tafel je Takt, gerechnet, ohne etwas zu spielen.
//!
//! Die Engine rechnet die Spur über einen Durchgang ihres Musters und schickt 160 Bänder je Spalte (`GET /seq-klangbild`). Einem Agenten
//! sagen fünf Zahlen je Takt mehr: tief, mitte, hoch, wie weit der Klang nach oben reicht, und die Spitze. Eine Filterfahrt steht
//! darin als Reihe, die steigt.

use serde_json::{Value, json};

use crate::http::url_kodieren;
use crate::klangdaten::{db_aus_leistung, leistung};
use crate::sequenzer_noten::instrumente;
use crate::zustand::{bereinige, gerundet, runde};
use crate::{Dienst, text_von, werkzeug_fehler};

const BAENDER: usize = 160;
/// Je Spalte die Bänder und dahinter die Spitze.
const SPALTE: usize = BAENDER + 1;
const TICKS_JE_TAKT: f64 = 3840.0;
/// Mehr Zeilen hat keine Tafel; ein langes Muster bekommt mehrere Takte je Zeile.
const ZEILEN_MAX: usize = 32;
/// Dieselben Grenzen wie die Bänder in `hoeren`.
const TIEF_HZ: f64 = 250.0;
const HOCH_HZ: f64 = 2500.0;
/// So weit unter dem lautesten Band gehört eines noch zum Klang.
const REICHT_DB: f64 = 48.0;

/// Die Felder dieses Wegs im Schema von `spektrum`.
pub(crate) fn felder() -> Value {
    json!({
        "projekt": { "type": "string", "description": "Statt pfad: ein Stück des Studios. Dann kommt eine Spur je Takt, gerechnet, ohne zu spielen." },
        "muster": { "type": ["string", "integer"], "description": "Mit projekt: Kennung, Name oder 1 bis 8. Vorgabe das Muster, das spielt." },
        "spur": { "type": ["string", "integer"], "description": "Mit projekt: Kennung, Name oder Stimme ab 1." }
    })
}

/// Die Mitte eines Bandes, gleich breit im Logarithmus von 20 Hz bis 20 kHz.
fn band_hz(i: usize) -> f64 {
    20.0 * 1000f64.powf((i as f64 + 0.5) / BAENDER as f64)
}

/// 0 ist −96 dBFS und darunter, 255 ist 0 dBFS.
fn band_leistung(byte: u8) -> f64 {
    leistung((byte > 0).then(|| -96.0 + 96.0 * f64::from(byte) / 255.0))
}

/// Das Bild, wie es ankommt: der Kopf, dahinter die Spalten.
fn zerlege(b: &[u8]) -> Result<(Value, &[u8]), String> {
    let laenge = b
        .first_chunk::<4>()
        .map(|l| u32::from_le_bytes(*l) as usize);
    let kopf = laenge
        .and_then(|n| b.get(4..4 + n))
        .ok_or("Dem Klangbild fehlt der Kopf.")?;
    let kopf = serde_json::from_slice(kopf)
        .map_err(|e| format!("Der Kopf des Klangbilds ist unlesbar: {e}."))?;
    Ok((kopf, &b[4 + laenge.unwrap_or(0)..]))
}

/// Die Tafel: (Takte je Zeile, Zeilen aus Takt, tief, mitte, hoch, reicht bis, Spitze).
fn tafel(kopf: &Value, daten: &[u8]) -> (usize, Vec<Value>) {
    let ticks = kopf["ticks"].as_f64().unwrap_or(0.0);
    let spalten = kopf["spalten"].as_u64().unwrap_or(0).max(1) as f64;
    let takte = (ticks / TICKS_JE_TAKT).ceil().max(1.0) as usize;
    let je_zeile = takte.div_ceil(ZEILEN_MAX);
    // Eine Spalte gilt für ihr Ende; im Takt liegt sie mit ihrer Mitte.
    let takt = |k: usize| ((k as f64 + 0.5) / spalten * ticks / TICKS_JE_TAKT) as usize;
    let mut zeilen = Vec::new();
    for erster in (0..takte).step_by(je_zeile) {
        let hier: Vec<&[u8; SPALTE]> = daten
            .as_chunks::<SPALTE>()
            .0
            .iter()
            .enumerate()
            .filter(|(k, _)| (erster..erster + je_zeile).contains(&takt(*k)))
            .map(|(_, s)| s)
            .collect();
        if hier.is_empty() {
            continue;
        }
        let mittel =
            |i: usize| hier.iter().map(|s| band_leistung(s[i])).sum::<f64>() / hier.len() as f64;
        let baender: Vec<f64> = (0..BAENDER).map(mittel).collect();
        let summe = |von: f64, bis: f64| {
            let teil = (0..BAENDER).filter(|i| (von..bis).contains(&band_hz(*i)));
            gerundet(db_aus_leistung(teil.map(|i| baender[i]).sum(), -96.0), 0)
        };
        let laut = baender.iter().fold(0.0f64, |a, b| a.max(*b));
        let zaehlt = laut * 10f64.powf(-REICHT_DB / 10.0);
        let oben = (0..BAENDER)
            .rev()
            .find(|i| laut > 0.0 && baender[*i] >= zaehlt);
        let spitze = hier.iter().map(|s| s[BAENDER]).max().unwrap_or(0);
        zeilen.push(json!([
            erster + 1,
            summe(0.0, TIEF_HZ),
            summe(TIEF_HZ, HOCH_HZ),
            summe(HOCH_HZ, f64::INFINITY),
            // Zwei gültige Stellen: Ein Band ist gut vier Prozent breit.
            oben.map(|i| {
                let hz = band_hz(i);
                let stelle = 10f64.powf(hz.log10().floor() - 1.0);
                (hz / stelle).round() * stelle
            }),
            gerundet(db_aus_leistung(band_leistung(spitze), -96.0), 0),
        ]));
    }
    (je_zeile, zeilen)
}

/// Der Eintrag einer Liste, den der Agent meint: Kennung, Name oder die Nummer im Studio.
fn finde<'a>(liste: &[&'a Value], kennung: &str, wunsch: &Value) -> Option<&'a Value> {
    if let Some(nr) = wunsch.as_u64() {
        let i = usize::try_from(nr).ok()?.checked_sub(1)?;
        return liste.get(i).copied();
    }
    let gesucht = wunsch.as_str()?.trim();
    let klein = gesucht.to_lowercase();
    let name = |x: &Value| x["name"].as_str().unwrap_or_default().trim().to_lowercase();
    let id = liste.iter().find(|x| x[kennung].as_str() == Some(gesucht));
    id.or_else(|| liste.iter().find(|x| name(x) == klein))
        .copied()
}

/// „1 Kick, 2 Bass“: was es gibt, für die Absage.
fn auswahl(liste: &[&Value]) -> String {
    let namen = liste.iter().enumerate().map(|(i, x)| {
        let name = x["name"].as_str().unwrap_or("ohne Namen");
        format!("{} {}", i + 1, bereinige(name, 32))
    });
    namen.collect::<Vec<_>>().join(", ")
}

impl Dienst {
    pub(crate) fn klangbild(&self, args: &Value) -> Value {
        let projekt = text_von(args, "projekt").unwrap_or_default();
        let (dokument, revision) = match self.kanonisch(&projekt) {
            Ok(beides) => beides,
            Err(fehler) => return fehler,
        };
        let absage = |satz: &str, status: &str| {
            werkzeug_fehler(satz, self.kopf(&projekt, Some(&revision), status))
        };
        let leer = Vec::new();
        let zustand = &dokument["globalSequencer"]["state"];
        let alle = dokument["patterns"].as_array().unwrap_or(&leer);
        let plaetze: Vec<&Value> = zustand["patternIds"]
            .as_array()
            .unwrap_or(&leer)
            .iter()
            .filter_map(|id| alle.iter().find(|m| m["id"] == *id))
            .collect();
        let gewuenscht = args.get("muster").filter(|m| !m.is_null());
        let Some(muster) = finde(
            &plaetze,
            "id",
            gewuenscht.unwrap_or(&zustand["playingPatternId"]),
        ) else {
            let satz = format!(
                "Dieses Muster gibt es in {projekt:?} nicht. Da sind: {}.",
                auswahl(&plaetze)
            );
            return absage(&satz, "nicht_gefunden");
        };
        let spuren = instrumente(&dokument, muster);
        let spuren: Vec<&Value> = spuren.iter().collect();
        let Some(spur) = finde(&spuren, "spur", &args["spur"]) else {
            let satz = format!(
                "Ein Klangbild braucht spur. In diesem Muster sind: {}.",
                auswahl(&spuren)
            );
            return absage(&satz, "nicht_gefunden");
        };
        let kennung = |w: &Value| url_kodieren(w.as_str().unwrap_or_default());
        let pfad = format!(
            "/seq-klangbild?projekt={}&erwartet={}&muster={}&spur={}",
            url_kodieren(&projekt),
            url_kodieren(&revision),
            kennung(&muster["id"]),
            kennung(&spur["spur"])
        );
        let antwort = match self.motor.hole_bytes(&pfad) {
            Ok(antwort) => antwort,
            Err(fehler) => return self.motor_fehler(&projekt, &fehler),
        };
        let mut aus = json!({ "muster": muster["name"], "spur": spur["name"] });
        match antwort.status {
            200 => {}
            204 => {
                aus["satz"] =
                    json!("Diese Spur hat in diesem Muster keine Note; da klingt nichts.");
                return self.werkzeug_ok(&projekt, Some(&revision), "leer", aus);
            }
            409 => {
                return absage(
                    "Am Stück wurde eben gearbeitet; noch einmal fragen.",
                    "konflikt",
                );
            }
            503 => {
                return absage(
                    "Die Engine rechnet gerade anderes; gleich noch einmal.",
                    "belegt",
                );
            }
            _ => return absage(&bereinige(&antwort.text(), 300), "abgelehnt"),
        }
        let (kopf, daten) = match zerlege(&antwort.bytes) {
            Ok(beides) => beides,
            Err(satz) => return absage(&satz, "abgelehnt"),
        };
        let (je_zeile, zeilen) = tafel(&kopf, daten);
        aus["takteJeZeile"] = json!(je_zeile);
        aus["spalten"] = json!([
            "takt",
            "tiefDb",
            "mitteDb",
            "hochDb",
            "reichtBisHz",
            "spitzeDb"
        ]);
        aus["zeilen"] = json!(zeilen);
        aus["dauerS"] = json!(runde(kopf["frames"].as_f64().unwrap_or(0.0) / 48_000.0, 1));
        if (daten.len() / SPALTE) < kopf["spalten"].as_u64().unwrap_or(0) as usize {
            aus["gekuerzt"] = json!(true);
        }
        aus["satz"] = json!(
            "Gerechnet: die Spur allein über einen Durchgang, hinter Effekten und Fader, vor Summe und Clubfilter. tief endet bei 250 Hz, \
             hoch beginnt bei 2500; reichtBisHz steigt, wo ein Filter aufgeht."
        );
        self.werkzeug_ok(&projekt, Some(&revision), "ok", aus)
    }
}

#[cfg(test)]
mod tests {
    use std::sync::{Arc, Mutex};

    use super::*;
    use crate::http::{Antwort, Motor, MotorErgebnis, MotorFehler};
    use crate::klangdaten::Rohantwort;
    use crate::schloss;
    use crate::testhilfe::{alle_rechte, dienst_mit_motor, rufe};

    /// Zwei Takte: unten ein Bass bei −20 dBFS, der im zweiten Takt sein Filter öffnet.
    fn bild() -> Vec<u8> {
        let kopf = json!({ "spalten": 128, "ticks": 7680, "frames": 192_000 }).to_string();
        let mut b = (kopf.len() as u32).to_le_bytes().to_vec();
        b.extend_from_slice(kopf.as_bytes());
        for k in 0..128 {
            let offen = k >= 64;
            // 202 sind −20 dBFS, 122 sind −50, unter dem lautesten 30 dB.
            b.extend((0..BAENDER).map(|i| match band_hz(i) {
                hz if (50.0..52.0).contains(&hz) => 202,
                hz if hz < 400.0 || (offen && hz < 6000.0) => 122,
                _ => 0,
            }));
            b.push(if offen { 228 } else { 215 });
        }
        b
    }

    struct Engine(Rohantwort, Mutex<Vec<String>>);

    impl Motor for Engine {
        fn hole(&self, _: &str) -> MotorErgebnis {
            let spur = |id: &str, name: &str| json!({ "id": id, "name": name, "content": { "kind": "instrument", "instrument": { "name": "bass" } } });
            let stueck = json!({
                "globalSequencer": { "id": "g", "trackIds": ["t1", "t2"],
                    "state": { "patternIds": ["m1", "m2"], "playingPatternId": "m2" } },
                "patterns": [{ "id": "m1", "name": "Aufbau", "ownerId": "g" }, { "id": "m2", "name": "Haupt", "ownerId": "g" }],
                "tracks": [spur("t1", "Kick"), spur("t2", "Säure")]
            });
            Ok(Antwort {
                status: 200,
                rumpf: stueck.to_string(),
                revision: Some("r1".into()),
                ..Default::default()
            })
        }
        fn setze(&self, _: &str, _: &str) -> MotorErgebnis {
            unreachable!("Ein Bild schreibt nichts")
        }
        fn hole_bytes(&self, pfad: &str) -> Result<Rohantwort, MotorFehler> {
            schloss(&self.1).push(pfad.to_string());
            Ok(self.0.clone())
        }
    }

    fn frage(status: u16, bytes: Vec<u8>, mehr: Value) -> (Value, bool, Vec<String>) {
        let engine = Arc::new(Engine(Rohantwort { status, bytes }, Mutex::default()));
        let d = dienst_mit_motor(engine.clone(), alle_rechte());
        let mut args = json!({ "projekt": "Set" });
        for (k, w) in mehr.as_object().unwrap() {
            args[k] = w.clone();
        }
        let (r, fehler) = rufe(&d, "spektrum", args);
        let gefragt = schloss(&engine.1).clone();
        (r, fehler, gefragt)
    }

    /// Die Fahrt steht in der Tafel: Im zweiten Takt kommt oben etwas dazu, und der Klang reicht weiter hinauf.
    #[test]
    fn klangbild_zeigt_eine_filterfahrt_je_takt() {
        let (r, fehler, gefragt) = frage(200, bild(), json!({ "spur": "säure" }));
        assert!(!fehler, "{r}");
        assert_eq!(
            gefragt,
            ["/seq-klangbild?projekt=Set&erwartet=r1&muster=m2&spur=t2"]
        );
        let zeilen = r["zeilen"].as_array().unwrap();
        assert_eq!((zeilen.len(), &r["takteJeZeile"]), (2, &json!(1)));
        let (zu, auf) = (&zeilen[0], &zeilen[1]);
        assert_eq!((&zu[0], &auf[0]), (&json!(1), &json!(2)));
        assert_eq!(zu[1], auf[1], "unten bleibt der Bass");
        let tief = zu[1].as_f64().unwrap();
        assert!((-20.0..=-19.0).contains(&tief), "{tief}");
        assert_eq!(zu[3], Value::Null, "im ersten Takt ist oben nichts");
        assert!(auf[3].as_f64().unwrap() > -45.0, "{auf}");
        let (a, b) = (zu[4].as_f64().unwrap(), auf[4].as_f64().unwrap());
        assert!(
            (350.0..450.0).contains(&a) && (5500.0..6200.0).contains(&b),
            "{a} {b}"
        );
        assert_eq!((&zu[5], &auf[5]), (&json!(-15.0), &json!(-10.0)));
        assert!(r.get("gekuerzt").is_none());
    }

    #[test]
    fn klangbild_ohne_noten_ohne_spur_und_mit_abgerissenem_strom() {
        let (r, fehler, _) = frage(204, Vec::new(), json!({ "spur": 1, "muster": 1 }));
        assert!(!fehler);
        assert_eq!(
            (&r["status"], &r["muster"]),
            (&json!("leer"), &json!("Aufbau"))
        );
        let (r, fehler, gefragt) = frage(200, bild(), json!({}));
        assert!(fehler && gefragt.is_empty(), "{r}");
        let mut halb = bild();
        halb.truncate(halb.len() - 70 * SPALTE);
        let (r, _, _) = frage(200, halb, json!({ "spur": "t1" }));
        assert_eq!(
            (&r["gekuerzt"], r["zeilen"].as_array().unwrap().len()),
            (&json!(true), 1)
        );
        let (r, fehler, _) = frage(409, Vec::new(), json!({ "spur": 2 }));
        assert!(fehler);
        assert_eq!(r["status"], "konflikt");
    }
}
