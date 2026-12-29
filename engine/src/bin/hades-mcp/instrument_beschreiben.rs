//! Lesendes Parameterwissen aus der Engine, ohne eigene Synthtabelle.

use serde_json::{Value, json};

use crate::{Dienst, live::Antwort, live::BIBLIOTHEK_FRIST, ws::deck_index};

pub fn schema() -> Value {
    json!({
        "type":"object", "additionalProperties":false, "required":["stimme"],
        "properties": {
            "stimme":{"type":["integer","string"],"description":"Die Spur, Name oder Nummer wie in sequenzer_lesen; am alten Raster die Nummer oder kick, snare, hihat, bass. Beschreibt den bestätigten Live-Klang, keinen gespeicherten Patch."},
            "seqDeck":{"type":"string","description":"Ohne Angabe das Stück im Studio, sonst global. a bis p: Adresse, kein Ausgabeziel; raster: das alte Raster."},
            "projekt":{"type":"string","description":"Welches Stück, wenn mehrere zu sehen sind."},
            "preset":{"type":"string","description":"Optional: Kennung aus sequenzer_lesen/presets. Rein lesende Vorschau aller geänderten Klang- und Pegelparameter; lädt nichts."}
        }
    })
}

fn address<'a>(args: &Value, status: &'a Value) -> Result<(&'a Value, usize), String> {
    let fields = args
        .as_object()
        .ok_or("Ein Objekt mit stimme wird erwartet")?;
    if fields
        .keys()
        .any(|k| !["stimme", "seqDeck", "preset"].contains(&k.as_str()))
    {
        return Err("Erlaubt sind stimme, seqDeck und preset".into());
    }
    let sequencer = match args.get("seqDeck") {
        None => status.get("sequenzer"),
        Some(Value::String(s)) if s == "global" => status.get("sequenzer"),
        Some(Value::String(s)) if deck_index(s).is_some() => status["decks"]
            .as_array()
            .and_then(|ds| ds.iter().find(|d| d["deck"] == s.as_str()))
            .and_then(|d| d.get("sequenzer")),
        _ => return Err("seqDeck ist global oder a bis p".into()),
    }
    .ok_or("An dieser Adresse ist kein Sequenzer gemeldet")?;
    let count = sequencer["stimmen"]
        .as_u64()
        .and_then(|n| usize::try_from(n).ok())
        .filter(|n| *n > 0)
        .ok_or("Die Stimmenzahl fehlt")?;
    let voice = match args["stimme"].as_str() {
        Some("kick") => 0,
        Some("snare") => 1,
        Some("hihat") => 2,
        Some("bass") => 3,
        Some(number) => crate::zaehlung::stimme(count).index_aus_text(number, "stimme")?,
        None => crate::zaehlung::stimme(count).index_aus(&args["stimme"], "stimme")?,
    };
    if voice >= count {
        return Err("Diese Stimme ist nicht vorhanden".into());
    }
    if args
        .get("preset")
        .is_some_and(|p| p.as_str().is_none_or(str::is_empty))
    {
        return Err("preset braucht eine nichtleere Kennung".into());
    }
    Ok((sequencer, voice))
}

fn different(before: &Value, after: &Value) -> bool {
    match (before.as_f64(), after.as_f64()) {
        (Some(a), Some(b)) => (a - b).abs() > 1e-5 * a.abs().max(b.abs()).max(1.0),
        _ => before != after,
    }
}

/// Eine Gerätestimme: Bereiche aus dem Gerätekatalog (`GET /beatgeraete`), dieselbe
/// Quelle wie `beatgeraet katalog`. Die aktuellen Werte stehen im Projekt, nicht im
/// Live-Status.
fn describe_device(
    args: &Value,
    seq: &Value,
    voice: usize,
    kind: &str,
    table: &Value,
) -> Result<Value, String> {
    if args.get("preset").is_some() {
        return Err(
            "Gerätestimmen haben Gerätepresets: beatgeraet katalog mit art zeigt sie, beatgeraet preset wählt eines"
                .into(),
        );
    }
    let gain = seq["kanalzug"]["seqStimmeGainDb"][voice]
        .as_f64()
        .ok_or("Der aktuelle Stimmenpegel fehlt")?;
    let mut parameters: Vec<Value> = table["parameter"]
        .as_array()
        .ok_or("Die Parametertafel der Gerätestimme fehlt")?
        .iter()
        .map(|p| {
            json!({"param":p["id"],"name":p["name"],"einheit":p["einheit"],"min":p["min"],"max":p["max"],
                "normalwert":p["vorgabe"],"kurve":p["kurve"],"mitte":p["mitte"],"stufen":p["stufen"],
                "wirkt":p["wirkt"],"aktuell":null,"wirksam":true})
        })
        .collect();
    parameters.push(json!({"param":"pegelDb","einheit":"dB","aktuell":gain,
        "mcpMax":crate::sequenzer_klang::PEGEL_MAX_DB}));
    Ok(json!({
        "spur":crate::zaehlung::stimme(0).nummer(voice),
        "seqDeck":args.get("seqDeck").cloned().unwrap_or_else(|| json!("global")),
        "quelle":"geraetekatalog", "klang":kind, "hinterlegterKlang":kind, "geraetestimme":true,
        "preset":seq["presets"][voice], "parameter":parameters, "spielweise":seq["spielweisen"][voice],
        "hinweis":"Gerätestimme eines Beatgeräts: Bereiche und Normalwerte aus dem Gerätekatalog. Die aktuellen Werte stehen im Projekt (beatgeraet lesen), geändert werden sie mit beatgeraet werte."
    }))
}

/// Ob die Klangart der adressierten Stimme in der Klangpalette fehlt; dann
/// fragt das Werkzeug den Gerätekatalog dazu.
fn needs_device_catalog(args: &Value, status: &Value, palette: &Value) -> bool {
    let Ok((seq, voice)) = address(args, status) else {
        return false;
    };
    seq["klaenge"][voice].as_str().is_some_and(|kind| {
        !palette["instrumente"]
            .as_array()
            .is_some_and(|i| i.iter().any(|x| x["klang"] == kind))
    })
}

fn describe(
    args: &Value,
    status: &Value,
    palette: &Value,
    devices: &Value,
) -> Result<Value, String> {
    let (seq, voice) = address(args, status)?;
    let kind = seq["klaenge"][voice]
        .as_str()
        .ok_or("Die Klangart fehlt im Live-Status")?;
    if let Some(table) = devices["klangarten"]
        .as_array()
        .and_then(|k| k.iter().find(|k| k["name"] == kind))
    {
        return describe_device(args, seq, voice, kind, table);
    }
    let catalog = palette["instrumente"]
        .as_array()
        .ok_or("Die Engine liefert noch kein Parameterwissen")?;
    let instrument = catalog
        .iter()
        .find(|i| i["klang"] == kind)
        .ok_or("Die gemeldete Klangart fehlt im Engine-Katalog")?;
    let sample = seq["clips"]
        .as_u64()
        .map(|mask| voice < 64 && mask & (1_u64 << voice) != 0)
        .ok_or("Die Samplebelegung fehlt im Live-Status")?;
    let values = &seq["klangWerte"][voice];
    let mut parameters = Vec::new();
    if !sample {
        for parameter in instrument["parameter"]
            .as_array()
            .ok_or("Die Parameterliste fehlt")?
        {
            let index = parameter["platz"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or("Ein Parameterplatz fehlt")?;
            let value = values[index]
                .as_f64()
                .ok_or("Ein aktueller Klangwert fehlt im Live-Status")?;
            let mut description = parameter.clone();
            description["aktuell"] = json!(value);
            let condition = &parameter["wirksamWenn"];
            let inactive = condition["platz"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .and_then(|i| values[i].as_f64())
                .zip(condition["ungleich"].as_f64())
                .is_some_and(|(a, b)| (a - b).abs() < 1e-6);
            description["wirksam"] = json!(!inactive);
            if inactive {
                description["hinweis"] = condition["grund"].clone();
            }
            parameters.push(description);
        }
    }
    let gain = seq["kanalzug"]["seqStimmeGainDb"][voice]
        .as_f64()
        .ok_or("Der aktuelle Stimmenpegel fehlt")?;
    let mut level = instrument["pegel"]
        .as_object()
        .cloned()
        .map(Value::Object)
        .ok_or("Die Pegelbeschreibung fehlt im Engine-Katalog")?;
    level["aktuell"] = json!(gain);
    level["mcpMax"] = json!(crate::sequenzer_klang::PEGEL_MAX_DB);
    parameters.push(level);
    let mut result = json!({
        "spur":crate::zaehlung::stimme(0).nummer(voice), "seqDeck":args.get("seqDeck").cloned().unwrap_or_else(|| json!("global")),
        "quelle":"live-status", "klang":if sample {"sample"} else {kind},
        "hinterlegterKlang":kind, "preset":seq["presets"][voice], "parameter":parameters,
        "huellkurve":if sample {json!("Sample statt Synth: Originaldatei und Sample-Ausklang bestimmen die Dauer.")} else {instrument["huellkurve"].clone()},
        "gate":if sample {Value::Null} else {instrument["gate"].clone()},
        "polyphonie":instrument["polyphonie"], "polyphoniePool":instrument["polyphoniePool"], "spielweise":seq["spielweisen"][voice],
        "hinweis":if sample {instrument["sampleVorrang"].clone()} else {json!("Beschrieben wird der Live-Klang. Nur Noten aktivieren lädt keinen gespeicherten Patch. Klangänderungen mit klangUebernehmen ins Projekt sichern; ein nativer Projektrender verwendet den gespeicherten Klang.")}
    });
    if let Some(gewuenscht) = args["preset"].as_str() {
        // Auch eine frühere Kennung findet ihren Eintrag; genannt wird die heutige.
        let abdruck = crate::sequenzer_klang::fingerabdruck(gewuenscht);
        let preset = palette["presets"]
            .as_array()
            .and_then(|ps| {
                ps.iter().find(|p| {
                    p["id"] == gewuenscht
                        || p["frueher"]
                            .as_array()
                            .is_some_and(|f| f.iter().any(|x| x.as_str() == Some(abdruck.as_str())))
                })
            })
            .ok_or("Die Presetkennung ist der Engine unbekannt")?;
        let preset_id = preset["id"].as_str().unwrap_or(gewuenscht);
        let target_kind = preset["klang"]
            .as_str()
            .ok_or("Die Klangart des Presets fehlt")?;
        let target = catalog
            .iter()
            .find(|i| i["klang"] == target_kind)
            .ok_or("Die Presetbeschreibung fehlt")?;
        let target_values = preset["parameter"]
            .as_array()
            .ok_or("Die kanonisierten Presetwerte fehlen")?;
        let mut changes = Vec::new();
        if target_kind != kind {
            changes.push(json!({"param":"klang","von":kind,"nach":target_kind}));
        }
        for p in target["parameter"]
            .as_array()
            .ok_or("Die Zielparameter fehlen")?
        {
            let name = p["param"].as_str().ok_or("Der Parametername fehlt")?;
            let index = p["platz"]
                .as_u64()
                .and_then(|n| usize::try_from(n).ok())
                .ok_or("Der Zielplatz fehlt")?;
            let after = target_values
                .iter()
                .find(|v| v["param"] == name)
                .and_then(|v| v.get("wert"))
                .filter(|v| v.is_number())
                .ok_or("Ein Presetwert fehlt")?;
            if target_kind != kind || different(&values[index], after) {
                changes.push(
                    json!({"param":name,"einheit":p["einheit"],"von":values[index],"nach":after}),
                );
            }
        }
        let target_gain = preset["ausgangspegelDb"]
            .as_f64()
            .ok_or("Der Presetpegel fehlt")?;
        if different(&json!(gain), &json!(target_gain)) {
            changes.push(json!({"param":"pegelDb","einheit":"dB","von":gain,"nach":target_gain}));
        }
        result["presetVorschau"] = json!({"preset":preset_id,"aenderungen":changes,"nurLesend":true,
            "enginePegelDb":target_gain,"mcpPegelDb":if target_gain > 0.0 {
                crate::sequenzer_klang::makro_pegel_db(crate::sequenzer_klang::makro_ausgang_max())
            } else {target_gain},
            "hinweis":if sample {"Das Sample behält Vorrang; neue Synthparameter werden erst ohne Sample hörbar. Der Stimmenpegel wirkt sofort."}
                else {"Zielwerte für seqPreset ohne Makros; sequenzer_klang begrenzt den Ausgangspegel gegebenenfalls. Ein Wechsel setzt nur die Regler der Zielklangart und den Stimmenpegel."}});
    }
    Ok(result)
}

impl Dienst {
    pub(crate) fn instrument_beschreiben(&self, args: &Value) -> Value {
        let (args, spuren) = match self.klang_im_stueck(args) {
            Ok(beides) => beides,
            Err(absage) => return absage,
        };
        let args = &args;
        let before = match self.leitung_bild() {
            Ok(b) => b,
            Err(e) => return e,
        };
        if let Err(s) = address(args, &before.status) {
            return self.live_fehler(&s, "ungueltig");
        }
        let palette = match self.sende_erwartet(
            "seqPresets",
            json!({}),
            &["presets", "error"],
            BIBLIOTHEK_FRIST,
        ) {
            Ok(Antwort::Ok(p)) => p,
            Ok(Antwort::Absage { satz, .. }) => return self.live_fehler(&satz, "abgelehnt"),
            Err(e) => return self.leitung_fehler(&e),
        };
        // Der Katalog ist statisch; alle Live-Werte kommen aus einem frischen Status.
        let after = match self.leitung_bild() {
            Ok(b) => b,
            Err(e) => return e,
        };
        let devices = if needs_device_catalog(args, &after.status, &palette) {
            match self.geraetekatalog() {
                Ok(k) => k,
                Err(e) => return e,
            }
        } else {
            Value::Null
        };
        match describe(args, &after.status, &palette, &devices) {
            Ok(mut result) => {
                result["statusNr"] = json!(after.status_nr);
                if let Some(spur) = spuren.first() {
                    result["name"] = spur["name"].clone();
                }
                self.werkzeug_ok("", None, "ok", result)
            }
            Err(s) => self.live_fehler(&s, "abgelehnt"),
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    fn fixture() -> (Value, Value) {
        (
            json!({"sequenzer":{"stimmen":1,"klaenge":["sub"],"clips":0,"presets":[null],
            "klangWerte":[[0.35,0]],"kanalzug":{"seqStimmeGainDb":[-9]},"spielweisen":[{"modus":"poly"}]}}),
            json!({"type":"presets","instrumente":[{"klang":"sub","huellkurve":"T60","gate":false,"polyphonie":"Pool",
            "pegel":{"param":"pegelDb","einheit":"dB","min":-60,"max":6,"normalwert":0},
            "parameter":[{"param":"tiefe","platz":0,"einheit":"s","normalwert":0.35},{"param":"oktave","platz":1,"einheit":"Anteil","normalwert":0}]}],
            "presets":[{"id":"sub-kurz","klang":"sub","ausgangspegelDb":4.4,"parameter":[{"param":"tiefe","wert":0.15},{"param":"oktave","wert":0}]}]}),
        )
    }

    #[test]
    fn aktueller_klang_und_presetvorschau_zeigen_klang_und_pegel_getrennt() {
        let (status, palette) = fixture();
        let result = describe(
            &json!({"stimme":1,"preset":"sub-kurz"}),
            &status,
            &palette,
            &Value::Null,
        )
        .unwrap();
        assert_eq!(result["parameter"][0]["aktuell"], 0.35);
        assert_eq!(
            result["presetVorschau"]["aenderungen"]
                .as_array()
                .unwrap()
                .len(),
            2
        );
        assert_eq!(result["presetVorschau"]["aenderungen"][0]["param"], "tiefe");
        assert!(result["presetVorschau"]["mcpPegelDb"].as_f64().unwrap() <= 0.0);
    }

    #[test]
    fn sample_verdeckt_synthregler_und_fehlende_daten_werden_nicht_geraten() {
        let (mut status, palette) = fixture();
        status["sequenzer"]["clips"] = json!(1);
        let result = describe(&json!({"stimme":1}), &status, &palette, &Value::Null).unwrap();
        assert_eq!(result["klang"], "sample");
        assert_eq!(result["parameter"].as_array().unwrap().len(), 1);
        assert_eq!(result["parameter"][0]["param"], "pegelDb");
        status["sequenzer"]["clips"] = json!(0);
        status["sequenzer"]["klangWerte"] = Value::Null;
        assert!(describe(&json!({"stimme":1}), &status, &palette, &Value::Null).is_err());
        assert!(describe(&json!({"stimme":1}), &status, &json!({}), &Value::Null).is_err());
    }

    #[test]
    fn adresse_und_spurnummer_sind_streng_und_unabhaengig() {
        let (mut status, palette) = fixture();
        status["decks"] = json!([{"deck":"b","sequenzer":status["sequenzer"]}]);
        assert!(
            describe(
                &json!({"stimme":"kick","seqDeck":"b"}),
                &status,
                &palette,
                &Value::Null
            )
            .is_ok()
        );
        for args in [
            json!({}),
            json!({"stimme":0}),
            json!({"stimme":2}),
            json!({"stimme":1,"seqDeck":"a"}),
            json!({"stimme":1,"seqDeck":"q"}),
            json!({"stimme":1,"preset":null}),
            json!({"stimme":1,"setzen":true}),
        ] {
            assert!(address(&args, &status).is_err(), "{args}");
        }
        assert!(
            describe(
                &json!({"stimme":1,"preset":"unbekannt"}),
                &status,
                &palette,
                &Value::Null
            )
            .is_err()
        );
    }

    #[test]
    fn werkzeug_braucht_nur_lesen_und_sendet_ausschliesslich_die_katalogabfrage() {
        use crate::testhilfe::{Puppenleitung, bild_mit, dienst_mit_leitung, rufe};
        use std::sync::Arc;
        let (status, palette) = fixture();
        let mut bild = bild_mit(2);
        bild.status["sequenzer"] = status["sequenzer"].clone();
        let leitung = Arc::new(Puppenleitung::neu(bild));
        let dienst = dienst_mit_leitung(Arc::clone(&leitung), crate::Rechte::vorgabe());
        leitung.antwortet("seqPresets", palette);
        let (result, error) = rufe(
            &dienst,
            "instrument_beschreiben",
            json!({"stimme":1,"preset":"sub-kurz"}),
        );
        assert!(!error, "{result}");
        let sent = leitung.gesendet();
        assert_eq!(sent.len(), 1);
        assert_eq!(sent[0].0, "seqPresets");
        assert_eq!(
            crate::werkzeug("instrument_beschreiben").unwrap().recht,
            crate::Recht::Lesen
        );
    }

    /// Eine Gerätestimme fehlt in der Klangpalette; das Werkzeug liest ihre
    /// Tafel aus `GET /beatgeraete` statt „fehlt im Engine-Katalog“ zu sagen.
    #[test]
    fn geraetestimme_kommt_aus_dem_geraetekatalog() {
        use crate::testhilfe::{Puppenleitung, Puppenmotor, bild_mit, rufe};
        use std::sync::Arc;
        let (mut status, palette) = fixture();
        status["sequenzer"]["klaenge"] = json!(["drumkick"]);
        let mut bild = bild_mit(2);
        bild.status["sequenzer"] = status["sequenzer"].clone();
        let leitung = Arc::new(Puppenleitung::neu(bild));
        leitung.antwortet("seqPresets", palette.clone());
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet(
            "/beatgeraete",
            200,
            include_str!("../../../../proben/geraete/katalog.json"),
        );
        let dienst = Dienst::neu(motor.clone(), leitung, crate::Rechte::vorgabe(), 7);
        let (r, fehler) = rufe(&dienst, "instrument_beschreiben", json!({"stimme":1}));
        assert!(!fehler, "{r}");
        assert_eq!(r["geraetestimme"], true);
        let ton = r["parameter"]
            .as_array()
            .unwrap()
            .iter()
            .find(|p| p["param"] == "kick.tuneHz")
            .expect("kick.tuneHz aus dem Katalog");
        assert_eq!(ton["min"], 30.0);
        assert_eq!(ton["max"], 90.0);
        assert_eq!(
            motor.rufzahl("GET"),
            2,
            "ob im Studio ein Stück offen ist, und der Gerätekatalog"
        );
        assert!(describe(&json!({"stimme":1}), &status, &palette, &Value::Null).is_err());
        let (_, fehler) = rufe(
            &dienst,
            "instrument_beschreiben",
            json!({"stimme":1,"preset":"kerberos-grund"}),
        );
        assert!(fehler, "Gerätepresets laufen über beatgeraet");
    }

    #[test]
    fn audit18_nur_noten_laesst_live_parameter_stehen_und_beschreibung_nennt_das() {
        use crate::testhilfe::{Puppenleitung, Puppenmotor, alle_rechte, bild_mit, rufe};
        use std::sync::Arc;
        let (status, palette) = fixture();
        let mut bild = bild_mit(2);
        bild.status["sequenzer"] = status["sequenzer"].clone();
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet_mit_revision("format=kanonisch", 200,
            &json!({"editRevision":3,"globalSequencer":{"id":"seq","trackIds":["t1"],
                "state":{"patternIds":["p1"],"selectedPatternId":"p1","playingPatternId":"p1"}},
                "tracks":[{"id":"t1","content":{"kind":"instrument","instrument":{"name":"sub","parameters":{"tiefe":1.8}}}}],
                "patterns":[{"id":"p1","ownerId":"seq","notes":[]}]}).to_string(), "r3");
        let leitung = Arc::new(Puppenleitung::neu(bild));
        leitung.antwortet(
            "seqZeitlinieAktivieren",
            json!({"type":"seqZeitlinie","aktiv":true,"spielend":false}),
        );
        leitung.antwortet("seqPresets", palette);
        let dienst = Dienst::neu(motor, leitung.clone(), alle_rechte(), 4711);
        let (activated, error) = rufe(
            &dienst,
            "sequenzer_projekt",
            json!({"aktion":"aktivieren","projekt":"Probe"}),
        );
        assert!(!error, "{activated}");
        assert_eq!(activated["klang"], "live");
        assert_eq!(leitung.gesendet()[0].1["klangLaden"], false);
        let (description, error) = rufe(&dienst, "instrument_beschreiben", json!({"stimme":1}));
        assert!(!error, "{description}");
        assert_eq!(description["parameter"][0]["aktuell"], 0.35);
        assert!(
            description["hinweis"]
                .as_str()
                .unwrap()
                .contains("Nur Noten aktivieren")
        );
        assert_eq!(
            leitung.gesendet().len(),
            2,
            "Notenaktivierung und rein lesende Beschreibung"
        );
    }
}
