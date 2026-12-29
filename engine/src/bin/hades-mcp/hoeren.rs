//! Das Werkzeug `hoeren`: was die Summe gerade tut.
//!
//! Die Engine hört ihrer Summe fortlaufend zu und gibt das Gehörte unter `GET /ohr`
//! heraus: Lautheit (momentan 400 ms, Kurzzeit 3 s), Spitze und Effektivwert je
//! Seite, Scheitelfaktor, Balance, drei Bänder, sechzig Sekunden Verlauf und je
//! Kanal, ob er in der Summe klingt. Dieses Werkzeug verdichtet das für ein Modell
//! und legt daneben, was nur der Statusstrom trägt: True Peak und Limiter der
//! Ausgangsstufe, die Stereo-Korrelation, den Kanalpegel vor dem Fader und das
//! Mikrofon.
//!
//! `null` heisst „nicht messbar“, nie Stille. Still ist, was `befund` „still“
//! nennt.

use serde_json::{Map, Value, json};

use crate::ws::deck_index;
use crate::zustand::{db_von_linear, gerundet, runde, zahl};
use crate::{Dienst, werkzeug_fehler, zahl_von};

const VERLAUF_VORGABE: i64 = 10;
/// Mehr hält das Ohr nicht.
const VERLAUF_MAX: i64 = 60;

pub fn schema_hoeren() -> Value {
    json!({
        "type": "object",
        "properties": {
            "aktion":{"type":"string","enum":["lesen","start","stop","reset"],
                "description":"Vorgabe lesen. start beginnt eine neue integrierte Summenmessung (maximal 1 h); stop friert sie ein, reset leert sie. Der Auftrag wird vom Ohr-Faden quittiert; keine Audioänderung."},
            "verlaufS": {
                "type": "integer",
                "description": "Wie viele Sekunden Verlauf (0 bis 60, Vorgabe 10): eine Zahl je Sekunde, jüngste zuerst"
            }
        }
    })
}

fn paar_max(wert: &Value, pfad: &str) -> Option<f64> {
    let paar = wert.pointer(pfad)?.as_array()?;
    paar.iter()
        .filter_map(Value::as_f64)
        .fold(None, |a: Option<f64>, x| Some(a.map_or(x, |y| y.max(x))))
}

/// Das stärkste der drei Bänder — nur wenn es die anderen um 3 dB überragt.
fn staerkstes_band(baender: &Value) -> Option<&'static str> {
    let mut werte: Vec<(&'static str, f64)> =
        [("tief", "tiefDb"), ("mitte", "mitteDb"), ("hoch", "hochDb")]
            .into_iter()
            .filter_map(|(name, feld)| baender.get(feld).and_then(Value::as_f64).map(|d| (name, d)))
            .collect();
    werte.sort_by(|a, b| b.1.total_cmp(&a.1));
    match werte.as_slice() {
        [erstes] => Some(erstes.0),
        [erstes, zweites, ..] if erstes.1 - zweites.1 >= 3.0 => Some(erstes.0),
        _ => None,
    }
}

/// Was der Statusstrom neben dem Ohr trägt: Ausgangsstufe und Mikrofon.
fn ausgang_aus_status(status: &Value) -> Value {
    let mut aus = Map::new();
    let tp = |feld: &str| {
        paar_max(status, &format!("/audio/masterAusgang/truePeak4x/{feld}")).and_then(db_von_linear)
    };
    if let Some(db) = tp("block") {
        aus.insert("truePeakDbtp".into(), json!(db));
    }
    if let Some(db) = tp("gehalten") {
        aus.insert("truePeakGehaltenDbtp".into(), json!(db));
    }
    if let Some(reduktion) = zahl(status, "/audio/limiterReduktionDb").filter(|r| *r > 0.05) {
        aus.insert("limiterDb".into(), json!(runde(reduktion, 1)));
    }
    if let Some(k) = zahl(status, "/audio/stereo/korrelation") {
        aus.insert("korrelation".into(), json!(runde(k, 2)));
    }
    // Die Einordnung der Engine und die Seite zur Mitte.
    if let Some(bild) = status
        .pointer("/audio/stereo/kanalbild")
        .and_then(Value::as_str)
    {
        aus.insert("kanalbild".into(), json!(bild));
    }
    if let Some(seite) = zahl(status, "/audio/stereo/seiteDb") {
        aus.insert("seiteDb".into(), json!(runde(seite, 1)));
    }
    if let Some(modus) = status.pointer("/audio/masterModus").and_then(Value::as_str) {
        aus.insert("masterModus".into(), json!(modus));
    }
    Value::Object(aus)
}

fn mikrofon_aus_status(status: &Value) -> Value {
    let Some(mic) = status.get("mic") else {
        return json!({ "aktiv": false });
    };
    let aktiv = mic.get("aktiv").and_then(Value::as_bool).unwrap_or(false);
    let mut m = Map::new();
    m.insert("aktiv".into(), json!(aktiv));
    if let Some(fehler) = mic.get("fehler").and_then(Value::as_str) {
        m.insert("fehler".into(), json!(fehler));
    }
    if !aktiv {
        return Value::Object(m);
    }
    if let Some(geraet) = mic.get("geraet").and_then(Value::as_str) {
        m.insert("geraet".into(), json!(geraet));
    }
    for (feld, pfad) in [
        ("pegelDb", "/pegel/rms"),
        ("spitzeDb", "/pegel/spitze"),
        ("gehaltenDb", "/pegel/gehalten"),
    ] {
        m.insert(
            feld.into(),
            zahl(mic, pfad)
                .and_then(db_von_linear)
                .map_or(Value::Null, |d| json!(d)),
        );
    }
    if let Some(latenz) = zahl(mic, "/latenzMs") {
        m.insert("latenzMs".into(), json!(runde(latenz, 1)));
    }
    for feld in ["ueberlauf", "verworfen"] {
        if let Some(n) = mic.get(feld).and_then(Value::as_u64).filter(|n| *n > 0) {
            m.insert(feld.into(), json!(n));
        }
    }
    Value::Object(m)
}

/// Aus der Antwort von `/ohr` und dem letzten Statusbericht wird das Bild für das
/// Modell.
pub(crate) fn ohr_bild(ohr: &Value, status: Option<&Value>) -> Value {
    let hoert = ohr.get("hoert").and_then(Value::as_bool).unwrap_or(false);
    let mut bild = Map::new();
    let mut befund: Vec<String> = Vec::new();
    bild.insert("aussage".into(), json!("Messung; kein Hörurteil"));
    bild.insert("hoert".into(), json!(hoert));
    for field in ["abtastrate", "streamGeneration"] {
        if let Some(value) = ohr.get(field) {
            bild.insert(field.into(), value.clone());
        }
    }
    if let Some(measurement) = ohr.get("messung") {
        bild.insert("messung".into(), measurement.clone());
    }
    if let Some(sources) = ohr.get("quellen") {
        bild.insert("quellen".into(), sources.clone());
    }
    if ohr.get("stumm").and_then(Value::as_bool) == Some(true) {
        bild.insert("stumm".into(), json!(true));
    }
    if let Some(alter) = ohr.get("alterMs").and_then(Value::as_f64) {
        bild.insert("alterMs".into(), json!(alter));
    }
    if !hoert {
        befund.push("taub".into());
    }

    let still = ohr.get("still").and_then(Value::as_bool);
    let momentan = zahl(ohr, "/lautheit/momentanLufs");
    let kurz = zahl(ohr, "/lautheit/kurzzeitLufs");
    let spitze = paar_max(ohr, "/pegel/spitzeDbfs");
    if hoert {
        bild.insert(
            "lautheit".into(),
            json!({ "momentanLufs": gerundet(momentan, 1), "kurzzeitLufs": gerundet(kurz, 1) }),
        );
        bild.insert("spitzeDbfs".into(), gerundet(spitze, 1));
        if let Some(rms) = ohr.pointer("/pegel/rmsDbfs") {
            bild.insert("rmsDbfs".into(), rms.clone());
        }
        bild.insert("crestDb".into(), gerundet(zahl(ohr, "/pegel/crestDb"), 1));
        bild.insert("balance".into(), gerundet(zahl(ohr, "/pegel/balance"), 2));
        if let Some(baender) = ohr.get("baender") {
            let mut b = Map::new();
            for feld in ["tiefDb", "mitteDb", "hochDb"] {
                b.insert(
                    feld.into(),
                    gerundet(baender.get(feld).and_then(Value::as_f64), 1),
                );
            }
            if let Some(grenzen) = baender.get("grenzenHz") {
                b.insert("grenzenHz".into(), grenzen.clone());
            }
            if let Some(band) = staerkstes_band(baender) {
                b.insert("staerkstes".into(), json!(band));
            }
            bild.insert("baender".into(), Value::Object(b));
        }
        if still == Some(true) {
            befund.push("still".into());
            bild.insert("stillSeitS".into(), gerundet(zahl(ohr, "/stillSeitS"), 1));
        } else if momentan.is_some_and(|m| m < -40.0) {
            befund.push("sehr leise".into());
        }
        if let Some(balance) = zahl(ohr, "/pegel/balance")
            && balance.abs() >= 0.9
            && still != Some(true)
        {
            befund.push(
                if balance < 0.0 {
                    "einseitig links"
                } else {
                    "einseitig rechts"
                }
                .into(),
            );
        }
    }

    // Ausgangsstufe und Mikrofon aus dem Statusstrom.
    let mut true_peak = None;
    if let Some(status) = status {
        let ausgang = ausgang_aus_status(status);
        true_peak = zahl(&ausgang, "/truePeakDbtp");
        if zahl(&ausgang, "/limiterDb").is_some_and(|r| r >= 0.5) {
            befund.push("Limiter arbeitet".into());
        }
        if zahl(&ausgang, "/korrelation").is_some_and(|k| k < -0.5) && still != Some(true) {
            befund.push("gegenphasig".into());
        }
        // Dual-Mono ist kein Fehler, aber eine Auskunft: keine seitliche Breite.
        if still != Some(true) {
            match ausgang.get("kanalbild").and_then(Value::as_str) {
                Some("dualMono") => befund.push("Dual-Mono: beide Kanäle gleich".into()),
                Some("fastMono") => befund.push("praktisch mono".into()),
                _ => {}
            }
        }
        if ausgang.as_object().is_some_and(|o| !o.is_empty()) {
            bild.insert("ausgang".into(), ausgang);
        }
        bild.insert("mikrofon".into(), mikrofon_aus_status(status));
    }
    let hoechste = [spitze, true_peak]
        .into_iter()
        .flatten()
        .fold(None, |a: Option<f64>, x| Some(a.map_or(x, |y| y.max(x))));
    if hoert && hoechste.is_some_and(|d| d > 0.0) {
        befund.push("über 0 dBFS".into());
    } else if hoert && hoechste.is_some_and(|d| d >= -1.0) {
        befund.push("nahe 0 dBFS".into());
    }

    // Wer klingt in der Summe - gerechnet, nicht gehört. Nur bei einem hörenden Ohr:
    // Taub heisst taub, kein Messfeld.
    if hoert && let Some(kanaele) = ohr.get("kanaele").and_then(Value::as_array) {
        let mut klingt = Vec::new();
        let mut liste = Vec::new();
        for kanal in kanaele {
            let name = kanal
                .get("kanal")
                .and_then(Value::as_str)
                .unwrap_or_default();
            let nach = kanal.get("nachFaderDb").and_then(Value::as_f64);
            let klingt_er = kanal.get("klingt").and_then(Value::as_bool) == Some(true);
            let vor = status
                .and_then(|s| {
                    let index = deck_index(name)?;
                    zahl(s, &format!("/decks/{index}/pegel/vorFader/rms"))
                })
                .and_then(db_von_linear);
            if klingt_er {
                klingt.push(json!(name));
            }
            if nach.is_none() && vor.is_none() && !klingt_er {
                continue;
            }
            let mut k = Map::new();
            k.insert("kanal".into(), json!(name));
            k.insert(
                "inSummeDb".into(),
                gerundet(kanal.get("inSummeDb").and_then(Value::as_f64), 1),
            );
            k.insert("nachFaderDb".into(), gerundet(nach, 1));
            k.insert("vorFaderDb".into(), vor.map_or(Value::Null, |d| json!(d)));
            if nach.is_some() && kanal.get("xfadeDb").is_some_and(Value::is_null) {
                k.insert("crossfaderZu".into(), json!(true));
            }
            liste.push(Value::Object(k));
        }
        bild.insert("klingt".into(), json!(klingt));
        if !liste.is_empty() {
            bild.insert("kanaele".into(), json!(liste));
        }
    }
    // Gemessene Quellen ergänzen die bisherigen Kanalnamen. Ein laufender Transport
    // allein ist kein Beleg für ein Audiosignal.
    if hoert && let Some(sources) = ohr.get("quellen").and_then(Value::as_array) {
        let mut sounds = bild
            .get("klingt")
            .and_then(Value::as_array)
            .cloned()
            .unwrap_or_default();
        for source in sources {
            if source["beleg"] == "Messung"
                && source["klingt"] == true
                && let Some(name) = source.get("quelle").and_then(Value::as_str)
            {
                sounds.push(json!(name));
            }
        }
        bild.insert("klingt".into(), json!(sounds));
    }
    // Bestehende Transportfelder bleiben für ältere Engines lesbar.
    for (zeiger, feld) in [
        ("/sequenzer/laeuft", "sequenzerLaeuft"),
        ("/schnitt/laeuft", "schnittLaeuft"),
    ] {
        if status
            .and_then(|s| s.pointer(zeiger))
            .and_then(Value::as_bool)
            == Some(true)
        {
            bild.insert(feld.into(), json!(true));
        }
    }

    // Der Verlauf: eine Zahl je Sekunde, jüngste zuerst.
    let mut luecken = ohr
        .get("verworfenFrames")
        .and_then(Value::as_u64)
        .unwrap_or(0)
        > 0;
    if let Some(verlauf) = ohr.get("verlauf").and_then(Value::as_array)
        && !verlauf.is_empty()
    {
        let lufs: Vec<Value> = verlauf
            .iter()
            .map(|e| gerundet(e.get("momentanLufsMax").and_then(Value::as_f64), 1))
            .collect();
        let zahlen: Vec<f64> = lufs.iter().filter_map(Value::as_f64).collect();
        let mut v = Map::new();
        v.insert("sekunden".into(), json!(verlauf.len()));
        v.insert("lufsJeSekunde".into(), json!(lufs));
        if let (Some(max), Some(min)) = (
            zahlen.iter().copied().reduce(f64::max),
            zahlen.iter().copied().reduce(f64::min),
        ) {
            v.insert("lauteste".into(), json!(max));
            v.insert("leiseste".into(), json!(min));
        }
        let stille = verlauf
            .iter()
            .filter(|e| e.get("still").and_then(Value::as_bool) == Some(true))
            .count();
        if stille > 0 {
            v.insert("stilleSekunden".into(), json!(stille));
        }
        let vor: Vec<Value> = verlauf
            .iter()
            .filter(|e| e.get("luecke").and_then(Value::as_bool) == Some(true))
            .filter_map(|e| e.get("vorS").cloned())
            .collect();
        if !vor.is_empty() {
            luecken = true;
            v.insert("lueckenVorS".into(), json!(vor));
        }
        bild.insert("verlauf".into(), Value::Object(v));
    }
    if luecken {
        befund.push("Ring hatte Lücken".into());
        if let Some(n) = ohr
            .get("verworfenFrames")
            .and_then(Value::as_u64)
            .filter(|n| *n > 0)
        {
            bild.insert("verworfenFrames".into(), json!(n));
        }
    }
    if ohr.get("monoVorschau").and_then(Value::as_bool) == Some(true) {
        bild.insert("monoVorschau".into(), json!(true));
    }
    // Wie leise das Studio gehört wird: Gemessen ist dahinter, eine gerechnete Datei trägt es nicht.
    if let Some(db) = ohr.get("hoerpegelDb").filter(|db| db.is_number()) {
        bild.insert("hoerpegelDb".into(), db.clone());
    }
    if ohr.get("satt").and_then(Value::as_bool) == Some(true) {
        bild.insert("satt".into(), json!(true));
    }
    bild.insert("befund".into(), json!(befund));
    Value::Object(bild)
}

impl Dienst {
    pub(crate) fn hoeren(&self, args: &Value) -> Value {
        if !args.is_object() {
            return self.live_fehler("hoeren braucht ein Objekt mit Argumenten.", "ungueltig");
        }
        let action = match args.get("aktion") {
            None | Some(Value::Null) => "lesen",
            Some(Value::String(a)) if ["lesen", "start", "stop", "reset"].contains(&a.as_str()) => {
                a.as_str()
            }
            _ => return self.live_fehler("aktion ist lesen, start, stop oder reset.", "ungueltig"),
        };
        // Das Werkzeugrecht lesen umfasst im normalen Modus auch Messaufträge.
        // Der ausdrücklich lesende Beobachter darf den gemeinsamen Messstand
        // dagegen auch mit intern zu vielen Rechten niemals verändern.
        if self.beobachter && action != "lesen" {
            return self.live_fehler(
                "Der Beobachter darf die integrierte Summenmessung nur lesen, nicht starten, stoppen oder zurücksetzen.",
                "beobachter_lesend",
            );
        }
        let sekunden = match args.get("verlaufS") {
            None | Some(Value::Null) => VERLAUF_VORGABE,
            Some(_) => match zahl_von(args, "verlaufS").filter(|n| (0..=VERLAUF_MAX).contains(n)) {
                Some(n) => n,
                None => {
                    return werkzeug_fehler(
                        "verlaufS ist eine ganze Zahl von 0 bis 60: so viele Sekunden hält das Ohr.",
                        self.kopf("", None, "wert_unzulaessig"),
                    );
                }
            },
        };
        let mut requested = None;
        if action != "lesen" {
            let answer = match self
                .motor
                .sende_post(&format!("/ohr/messung?aktion={action}"))
            {
                Ok(a) => a,
                Err(e) => return self.motor_fehler("", &e),
            };
            if answer.status != 202 {
                return self.live_fehler(
                    &format!(
                        "Ohr-Messauftrag abgewiesen (HTTP {}): {}",
                        answer.status,
                        String::from_utf8_lossy(&answer.bytes)
                    ),
                    "abgelehnt",
                );
            }
            requested = serde_json::from_slice::<Value>(&answer.bytes)
                .ok()
                .and_then(|v| v["auftrag"].as_u64());
            if requested.is_none() {
                return self.live_fehler(
                    "Die Engine hat den Messauftrag ohne lesbare Auftragsnummer quittiert.",
                    "abgelehnt",
                );
            }
        }
        let antwort = match self.motor.hole(&format!("/ohr?verlaufS={sekunden}")) {
            Ok(antwort) => antwort,
            Err(fehler) => return self.motor_fehler("", &fehler),
        };
        // Der Statusstrom ist die zweite Quelle. Fehlt er, bleibt das Ohr.
        let bild = self.leitung.bild().ok();
        let status = bild.as_ref().map(|b| &b.status);
        if antwort.status != 200 {
            // 503: keine Audio-Ausgabe oder HADES_OHR=0. Der Satz der Engine
            // geht weiter; das Mikrofon und die Ausgangsstufe bleiben lesbar.
            let grund = match antwort.wert() {
                Value::String(satz) if !satz.is_empty() => satz,
                _ => format!(
                    "Die Engine antwortet auf /ohr mit Status {}.",
                    antwort.status
                ),
            };
            let mut mehr = json!({ "hoert": false, "befund": ["taub"], "grund": grund });
            if let (Some(status), Some(objekt)) = (status, mehr.as_object_mut()) {
                objekt.insert("mikrofon".into(), mikrofon_aus_status(status));
            }
            return self.werkzeug_ok("", None, "ohr_aus", mehr);
        }
        let mut report = ohr_bild(&antwort.wert(), status);
        if let Some(id) = requested {
            let applied = report
                .pointer("/messung/angewendet")
                .and_then(Value::as_u64);
            report["messauftrag"] = json!({"auftrag":id,"aktion":action,"angewendet":applied==Some(id),
                "hinweis":"Bei ausstehender Anwendung hoeren erneut lesend aufrufen."});
        }
        self.werkzeug_ok("", None, "ok", report)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testhilfe::{Puppenleitung, Puppenmotor, alle_rechte, bild_mit, rechte_ohne, rufe};
    use crate::{Dienst, Recht};
    use std::sync::Arc;

    #[test]
    fn hoeren_nennt_gemessene_quellen_auch_ohne_decktrack() {
        let mut ear = ohr_im_ton();
        ear["kanaele"] = json!([]);
        ear["quellen"] = json!([
            {"quelle":"sequenzer-global","beleg":"Messung","klingt":true,"rms":0.1},
            {"quelle":"sequenzer-deck-b","beleg":"Messung","klingt":true,"rms":0.2},
            {"quelle":"schnitt","beleg":"Messung","klingt":true,"rms":0.3}
        ]);
        let report = ohr_bild(&ear, None);
        assert_eq!(
            report["klingt"],
            json!(["sequenzer-global", "sequenzer-deck-b", "schnitt"])
        );
        assert_eq!(report["aussage"], "Messung; kein Hörurteil");
        assert_eq!(report["quellen"], ear["quellen"]);
        // Kontrolle: Laufender Transport ohne Messsignal beweist keinen Ton.
        for source in ear["quellen"].as_array_mut().unwrap() {
            source["klingt"] = json!(false);
            source["rms"] = json!(0.0);
            source["aktiv"] = json!(true);
        }
        assert_eq!(ohr_bild(&ear, None)["klingt"], json!([]));
        ear["hoert"] = json!(false);
        assert!(ohr_bild(&ear, None).get("klingt").is_none());
    }

    fn ohr_im_ton() -> Value {
        json!({
            "abgriff": "master-nach-kette", "abtastrate": 48000, "alterMs": 87,
            "baender": { "grenzenHz": [250.0, 2500.0], "hochDb": -63.2, "mitteDb": -15.05, "tiefDb": -87.37 },
            "gehoertS": 7.32, "geraetKanaele": 2, "hoert": true,
            "kanaele": [
                { "inSummeDb": -15.05, "kanal": "a", "klingt": true, "nachFaderDb": -15.05, "xfadeDb": 0.0 },
                { "inSummeDb": null, "kanal": "b", "klingt": false, "nachFaderDb": null, "xfadeDb": 0.0 }
            ],
            "lautheit": { "kurzzeitLufs": -12.03, "momentanLufs": -12.03 },
            "monoVorschau": false, "hoerpegelDb": -30.0, "satt": true,
            "pegel": { "balance": 0.0, "balanceDb": 0.0, "crestDb": 3.01,
                       "rmsDbfs": [-15.05, -15.05], "spitzeDbfs": [-12.04, -12.04] },
            "still": false, "stillSeitS": null, "streamGeneration": 1, "stumm": true,
            "verlauf": [
                { "luecke": false, "momentanLufsMax": -12.03, "still": false, "vorS": 1 },
                { "luecke": false, "momentanLufsMax": -18.47, "still": false, "vorS": 2 },
                { "luecke": false, "momentanLufsMax": null, "still": true, "vorS": 3 }
            ],
            "verworfenFrames": 0
        })
    }

    fn dienst(ohr: Option<(u16, String)>, rechte: crate::Rechte) -> (Dienst, Arc<Puppenleitung>) {
        let motor = Arc::new(Puppenmotor::default());
        if let Some((status, rumpf)) = ohr {
            motor.antwortet("/ohr", status, &rumpf);
        }
        let leitung = Arc::new(Puppenleitung::neu(bild_mit(2)));
        let dienst = Dienst::neu(
            motor,
            Arc::clone(&leitung) as Arc<dyn crate::ws::Leitung>,
            rechte,
            4711,
        );
        (dienst, leitung)
    }

    #[test]
    fn mcp_hoeren_beobachter_sperrt_messauftraege_vor_jedem_io() {
        for rechte in [crate::Rechte::vorgabe(), alle_rechte()] {
            let motor = Arc::new(Puppenmotor::default());
            let leitung = Arc::new(Puppenleitung::neu(bild_mit(2)));
            let mut dienst = Dienst::neu(motor.clone(), leitung.clone(), rechte, 4711);
            dienst.beobachter = true;
            for aktion in ["start", "stop", "reset"] {
                let (wert, fehler) = rufe(&dienst, "hoeren", json!({"aktion": aktion}));
                assert!(fehler, "{aktion}: {wert}");
                assert_eq!(wert["status"], "beobachter_lesend", "{aktion}: {wert}");
                assert!(motor.rufe.lock().unwrap().is_empty(), "{aktion}: HTTP-Ruf");
                assert!(leitung.gesendet().is_empty(), "{aktion}: Steuerbefehl");
            }
            let liste = dienst.tools_list();
            let schema = liste["tools"]
                .as_array()
                .unwrap()
                .iter()
                .find(|w| w["name"] == "hoeren")
                .unwrap();
            assert_eq!(
                schema["inputSchema"]["properties"]["aktion"]["enum"],
                json!(["lesen"])
            );
            assert_eq!(
                schema["inputSchema"]["properties"]["aktion"]["type"],
                "string"
            );
            assert!(
                schema["description"]
                    .as_str()
                    .unwrap()
                    .ends_with("Recht: lesen.")
            );
        }
    }

    #[test]
    fn mcp_hoeren_ungueltige_argumente_gehen_in_keinem_modus_an_die_engine() {
        for beobachter in [false, true] {
            let motor = Arc::new(Puppenmotor::default());
            let leitung = Arc::new(Puppenleitung::neu(bild_mit(2)));
            let mut dienst = Dienst::neu(motor.clone(), leitung.clone(), alle_rechte(), 4711);
            dienst.beobachter = beobachter;
            for args in [
                Value::Null,
                json!(false),
                json!(42),
                json!("reset"),
                json!([{"aktion": "reset"}]),
                json!({"aktion": true}),
                json!({"aktion": 0}),
                json!({"aktion": ["reset"]}),
                json!({"aktion": {"name": "reset"}}),
                json!({"aktion": ""}),
                json!({"aktion": "weiter"}),
                json!({"aktion": "reset "}),
                json!({"aktion": "START"}),
                json!({"aktion": "lesen&aktion=reset"}),
            ] {
                let (wert, fehler) = rufe(&dienst, "hoeren", args.clone());
                assert!(fehler, "{beobachter}, {args}: {wert}");
                assert_eq!(wert["status"], "ungueltig", "{beobachter}, {args}: {wert}");
                assert!(motor.rufe.lock().unwrap().is_empty(), "{args}: HTTP-Ruf");
                assert!(leitung.gesendet().is_empty(), "{args}: Steuerbefehl");
            }
        }
    }

    #[test]
    fn mcp_hoeren_beobachter_liest_vorgabe_null_und_explizite_aktion_unveraendert() {
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet("/ohr?", 200, &ohr_im_ton().to_string());
        let leitung = Arc::new(Puppenleitung::neu(bild_mit(2)));
        let mut dienst = Dienst::neu(
            motor.clone(),
            leitung.clone(),
            crate::Rechte::vorgabe(),
            4711,
        );
        dienst.beobachter = true;
        for args in [
            json!({}),
            json!({"aktion": null}),
            json!({"aktion": "lesen"}),
        ] {
            let (wert, fehler) = rufe(&dienst, "hoeren", args);
            assert!(!fehler, "{wert}");
            assert_eq!(wert["lautheit"]["momentanLufs"], -12.0);
            assert!(wert.get("messauftrag").is_none());
        }
        assert_eq!(motor.rufzahl("GET"), 3);
        assert_eq!(motor.rufzahl("POST"), 0);
        assert_eq!(motor.rufzahl("PUT"), 0);
        assert!(leitung.gesendet().is_empty());
    }

    #[test]
    fn mcp_hoeren_normaler_lesemodus_behaelt_alle_messaktionen() {
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet(
            "/ohr?",
            200,
            r#"{"hoert":false,"messung":{"angewendet":8}}"#,
        );
        motor.antwortet("/ohr/messung?", 202, r#"{"auftrag":8}"#);
        let leitung = Arc::new(Puppenleitung::neu(bild_mit(2)));
        let dienst = Dienst::neu(
            motor.clone(),
            leitung.clone(),
            crate::Rechte::vorgabe(),
            4711,
        );
        let liste = dienst.tools_list();
        let schema = liste["tools"]
            .as_array()
            .unwrap()
            .iter()
            .find(|w| w["name"] == "hoeren")
            .unwrap();
        assert_eq!(schema["inputSchema"], schema_hoeren());
        for aktion in ["start", "stop", "reset"] {
            let (wert, fehler) = rufe(&dienst, "hoeren", json!({"aktion": aktion}));
            assert!(!fehler, "{aktion}: {wert}");
            assert_eq!(wert["messauftrag"]["aktion"], aktion);
            assert_eq!(wert["messauftrag"]["angewendet"], true);
        }
        let rufe = motor.rufe.lock().unwrap();
        let post: Vec<&str> = rufe
            .iter()
            .filter(|(m, _, _)| m == "POST")
            .map(|(_, p, _)| p.as_str())
            .collect();
        assert_eq!(
            post,
            [
                "/ohr/messung?aktion=start",
                "/ohr/messung?aktion=stop",
                "/ohr/messung?aktion=reset"
            ]
        );
        assert_eq!(rufe.iter().filter(|(m, _, _)| m == "GET").count(), 3);
        assert!(leitung.gesendet().is_empty());
    }

    #[test]
    fn hoeren_messauftrag_ist_explizit_und_annahme_ist_keine_anwendungsquittung() {
        struct Messmotor(Puppenmotor);
        impl crate::http::Motor for Messmotor {
            fn hole(&self, p: &str) -> crate::http::MotorErgebnis {
                crate::http::Motor::hole(&self.0, p)
            }
            fn setze(&self, p: &str, b: &str) -> crate::http::MotorErgebnis {
                crate::http::Motor::setze(&self.0, p, b)
            }
            fn sende_post(
                &self,
                p: &str,
            ) -> Result<crate::klangdaten::Rohantwort, crate::http::MotorFehler> {
                self.0
                    .rufe
                    .lock()
                    .unwrap()
                    .push(("POST".into(), p.into(), String::new()));
                Ok(crate::klangdaten::Rohantwort {
                    status: 202,
                    bytes: br#"{"auftrag":8}"#.to_vec(),
                })
            }
        }
        let motor = Arc::new(Messmotor(Puppenmotor::default()));
        motor.0.antwortet("/ohr",200,r#"{"hoert":false,"messung":{"angewendet":7,"integriertLufs":-16,"historisch":true},"quellen":null}"#);
        let leitung = Arc::new(Puppenleitung::neu(bild_mit(2)));
        let dienst = Dienst::neu(motor.clone(), leitung, alle_rechte(), 4711);
        let (wert, fehler) = rufe(&dienst, "hoeren", json!({}));
        assert!(!fehler);
        assert_eq!(motor.0.rufzahl("POST"), 0);
        assert_eq!(wert["messung"]["integriertLufs"], -16);
        for action in ["start", "stop", "reset"] {
            let (wert, fehler) = rufe(&dienst, "hoeren", json!({"aktion":action}));
            assert!(!fehler, "{wert}");
            assert_eq!(wert["messauftrag"]["auftrag"], 8);
            assert_eq!(wert["messauftrag"]["angewendet"], false);
        }
        assert_eq!(motor.0.rufzahl("POST"), 3);
        let (_, fehler) = rufe(&dienst, "hoeren", json!({"aktion":"weiter"}));
        assert!(fehler);
        assert_eq!(motor.0.rufzahl("POST"), 3);
    }

    #[test]
    fn mcp_hoeren_nennt_lautheit_baender_verlauf_und_wer_klingt() {
        let (dienst, _) = dienst(Some((200, ohr_im_ton().to_string())), alle_rechte());
        let (wert, fehler) = rufe(&dienst, "hoeren", json!({ "verlaufS": 3 }));
        assert!(!fehler, "{wert}");
        assert_eq!(wert["hoert"], true);
        assert_eq!(wert["stumm"], true, "die stumme Engine hört trotzdem");
        assert_eq!(wert["hoerpegelDb"], -30.0, "so leise klingt das Studio");
        assert_eq!(wert["satt"], true);
        assert_eq!(wert["lautheit"]["momentanLufs"], -12.0);
        assert_eq!(wert["spitzeDbfs"], -12.0);
        assert_eq!(wert["baender"]["staerkstes"], "mitte");
        assert_eq!(wert["klingt"], json!(["a"]));
        assert_eq!(
            wert["kanaele"].as_array().unwrap().len(),
            1,
            "Deck b ist leer und fehlt"
        );
        assert_eq!(
            wert["verlauf"]["lufsJeSekunde"],
            json!([-12.0, -18.5, null])
        );
        assert_eq!(wert["verlauf"]["stilleSekunden"], 1);
        assert_eq!(
            wert["befund"],
            json!([]),
            "ein Ton bei -12 dBFS ist unauffällig"
        );
        assert!(
            wert.get("verworfenFrames").is_none(),
            "nur wenn Frames fehlten"
        );
    }

    #[test]
    fn mcp_hoeren_befund_sagt_still_einseitig_nahe_null_und_luecken() {
        let mut still = ohr_im_ton();
        still["still"] = json!(true);
        still["stillSeitS"] = json!(3.2);
        still["lautheit"] = json!({ "kurzzeitLufs": null, "momentanLufs": null });
        assert_eq!(ohr_bild(&still, None)["befund"], json!(["still"]));
        assert_eq!(ohr_bild(&still, None)["stillSeitS"], 3.2);

        let mut laut = ohr_im_ton();
        laut["pegel"]["spitzeDbfs"] = json!([-0.4, -6.0]);
        laut["pegel"]["balance"] = json!(-0.95);
        laut["verworfenFrames"] = json!(960);
        let bild = ohr_bild(&laut, None);
        let befund = bild["befund"].as_array().unwrap();
        for wort in ["einseitig links", "nahe 0 dBFS", "Ring hatte Lücken"] {
            assert!(befund.contains(&json!(wort)), "{wort} fehlt in {befund:?}");
        }
        assert_eq!(bild["verworfenFrames"], 960);

        let mut leise = ohr_im_ton();
        leise["lautheit"]["momentanLufs"] = json!(-52.0);
        assert_eq!(ohr_bild(&leise, None)["befund"], json!(["sehr leise"]));

        // Taub heisst taub: kein Messfeld.
        let taub = json!({ "hoert": false, "alterMs": 900, "kanaele": null, "verlauf": null });
        let bild = ohr_bild(&taub, None);
        assert_eq!(bild["befund"], json!(["taub"]));
        assert!(bild.get("lautheit").is_none());
    }

    #[test]
    fn mcp_hoeren_legt_mikrofon_vor_fader_und_ausgangsstufe_aus_dem_status_dazu() {
        let (dienst, leitung) = dienst(Some((200, ohr_im_ton().to_string())), alle_rechte());
        leitung.aendere(|bild| {
            bild.status["mic"] = json!({
                "aktiv": true, "geraet": "Mikrofon (USB)", "latenzMs": 30.1,
                "pegel": { "spitze": 0.5, "rms": 0.1, "gehalten": 0.5 }, "ueberlauf": 0, "verworfen": 0
            });
            bild.status["decks"][0]["pegel"]["vorFader"] = json!({ "spitze": 0.5, "rms": 0.25, "gehalten": 0.5 });
            bild.status["audio"]["masterAusgang"] =
                json!({ "truePeak4x": { "block": [1.2, 0.3], "gehalten": [1.2, 0.3] } });
            bild.status["audio"]["limiterReduktionDb"] = json!(2.4);
            bild.status["audio"]["stereo"] = json!({ "korrelation": -0.8 });
        });
        let (wert, _) = rufe(&dienst, "hoeren", json!({}));
        assert_eq!(wert["mikrofon"]["aktiv"], true);
        assert_eq!(wert["mikrofon"]["pegelDb"], -20.0);
        assert_eq!(wert["mikrofon"]["geraet"], "Mikrofon (USB)");
        assert!(
            wert["mikrofon"].get("ueberlauf").is_none(),
            "null Überläufe stehen nicht da"
        );
        assert_eq!(wert["kanaele"][0]["vorFaderDb"], -12.0);
        assert_eq!(wert["ausgang"]["limiterDb"], 2.4);
        assert_eq!(wert["ausgang"]["truePeakDbtp"], 1.6);
        let befund = wert["befund"].as_array().unwrap();
        for wort in ["Limiter arbeitet", "gegenphasig", "über 0 dBFS"] {
            assert!(befund.contains(&json!(wort)), "{wort} fehlt in {befund:?}");
        }
    }

    #[test]
    fn mcp_hoeren_sagt_dual_mono_und_die_seite_aus_dem_status() {
        for (kanalbild, seite, wort) in [
            ("dualMono", None, Some("Dual-Mono: beide Kanäle gleich")),
            ("fastMono", Some(-62.34), Some("praktisch mono")),
            ("stereo", Some(-11.26), None),
        ] {
            let (dienst, leitung) = dienst(Some((200, ohr_im_ton().to_string())), alle_rechte());
            leitung.aendere(|bild| {
                bild.status["audio"]["stereo"] =
                    json!({ "korrelation": 0.9, "kanalbild": kanalbild, "seiteDb": seite });
            });
            let (wert, _) = rufe(&dienst, "hoeren", json!({}));
            assert_eq!(wert["ausgang"]["kanalbild"], kanalbild);
            assert_eq!(
                wert["ausgang"].get("seiteDb").and_then(Value::as_f64),
                seite.map(|s: f64| (s * 10.0).round() / 10.0)
            );
            let befund = wert["befund"].as_array().unwrap();
            for andere in ["Dual-Mono: beide Kanäle gleich", "praktisch mono"] {
                assert_eq!(
                    befund.contains(&json!(andere)),
                    wort == Some(andere),
                    "{kanalbild}: {befund:?}"
                );
            }
        }
        let mut still = ohr_im_ton();
        still["still"] = json!(true);
        let status = json!({ "audio": { "stereo": { "kanalbild": "dualMono" } } });
        let bild = ohr_bild(&still, Some(&status));
        assert!(
            !bild["befund"]
                .as_array()
                .unwrap()
                .contains(&json!("Dual-Mono: beide Kanäle gleich")),
            "Stille ist kein Dual-Mono-Befund"
        );
    }

    #[test]
    fn mcp_hoeren_ohr_aus_gibt_den_satz_der_engine_weiter() {
        let satz = "Das Ohr ist aus (HADES_OHR=0)";
        let (dienst, _) = dienst(Some((503, satz.to_string())), alle_rechte());
        let (wert, fehler) = rufe(&dienst, "hoeren", json!({}));
        assert!(!fehler);
        assert_eq!(wert["status"], "ohr_aus");
        assert_eq!(wert["hoert"], false);
        assert_eq!(wert["grund"], satz);
        assert_eq!(wert["mikrofon"]["aktiv"], false);
    }

    #[test]
    fn mcp_hoeren_lehnt_falsche_sekunden_und_fehlendes_recht_ab() {
        let (dienst, _) = dienst(Some((200, ohr_im_ton().to_string())), alle_rechte());
        for falsch in [json!(61), json!(-1), json!("zehn"), json!(1.5)] {
            let (wert, fehler) = rufe(&dienst, "hoeren", json!({ "verlaufS": falsch }));
            assert!(fehler, "{falsch} muss abgelehnt werden: {wert}");
            assert_eq!(wert["status"], "wert_unzulaessig");
        }
        // Kontrolle: 60 geht, und die Route wird mit genau dieser Zahl gefragt.
        let (_, fehler) = rufe(&dienst, "hoeren", json!({ "verlaufS": 60 }));
        assert!(!fehler);
        let (ohne, _) = dienst_ohne_lesen();
        let (wert, fehler) = rufe(&ohne, "hoeren", json!({}));
        assert!(fehler);
        assert_eq!(wert["status"], "recht_fehlt");
    }

    fn dienst_ohne_lesen() -> (Dienst, Arc<Puppenleitung>) {
        dienst(
            Some((200, ohr_im_ton().to_string())),
            rechte_ohne(Recht::Lesen),
        )
    }
}
