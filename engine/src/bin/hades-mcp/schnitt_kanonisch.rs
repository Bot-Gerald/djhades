//! Absichten statt einer neu geschriebenen Schnittsicht. Zahlen der Agentensicht werden gegen
//! dieselbe Revision auf echte Spur-/Marken-IDs abgebildet.
use super::*;

pub(super) const TATEN: [&str; 15] = [
    "clipLegen",
    "clipsLegen",
    "clipTeilen",
    "clipDoppeln",
    "clipLoeschen",
    "clipSetzen",
    "spurAnlegen",
    "spurLoeschen",
    "markeSetzen",
    "markeLoeschen",
    "zeitEntfernen",
    "effektAnlegen",
    "effektEntfernen",
    "effektVerschieben",
    "effektSetzen",
];
pub(super) fn ist_tat(tat: &str) -> bool {
    TATEN.contains(&tat)
}

fn palette(args: &Value) -> Result<(), Absage> {
    if let Some(v) = args.get("farbe").filter(|v| !v.is_null())
        && !v.as_u64().is_some_and(|n| n < 8)
    {
        return Err(ab(
            "farbe ist eine ganze Zahl von 0 bis 7; null erbt die Spurfarbe.",
            "ungueltig",
        ));
    }
    Ok(())
}

/// So viele Ausschnitte nimmt `clipsLegen` je Ruf (die Engine traegt dieselbe Grenze).
pub(super) const AUSSCHNITTE_MAX: usize = 128;
/// So viele der angelegten Clips nennt die Antwort einzeln.
const AUSSCHNITTE_GEZEIGT: usize = 40;

/// `clipsLegen`: jeder Eintrag geht durch dieselbe Pruefung wie `clipLegen` - Spur,
/// Lage, Fenster und die Grenze des Agenten fuer den Pegel -, bevor etwas hinausgeht.
/// Ein falscher Eintrag nennt seine Nummer, und nichts wird geschrieben; die Engine
/// legt alle in einem Rueckgaengig-Schritt an.
fn ausschnitte_rumpf(
    sicht: &Value,
    args: &Value,
    spur: &dyn Fn(usize) -> Result<String, Absage>,
) -> Result<Value, Absage> {
    let Some(eintraege) = args.get("ausschnitte").and_then(Value::as_array) else {
        return Err(ab(
            "clipsLegen braucht ausschnitte: eine Liste aus Objekten mit spur, startTakt, \
             laengeTakte (oder dauerS) und quelleStartS; pfad je Eintrag oder einmal oben.",
            "unvollstaendig",
        ));
    };
    if eintraege.is_empty() || eintraege.len() > AUSSCHNITTE_MAX {
        return Err(ab(
            format!(
                "clipsLegen nimmt 1 bis {AUSSCHNITTE_MAX} Ausschnitte je Ruf, nicht {}. Mehr \
                 geht in einem weiteren Ruf mit der neuen revision.",
                eintraege.len()
            ),
            "grenze",
        ));
    }
    let gemeinsam = text_von(args, "pfad");
    let mut probe = sicht.clone();
    let mut clips = Vec::with_capacity(eintraege.len());
    for (nr, eintrag) in eintraege.iter().enumerate() {
        let mut einzeln = if eintrag.is_object() {
            eintrag.clone()
        } else {
            return Err(ab(
                format!("Ausschnitt {} ist kein Objekt.", nr + 1),
                "ungueltig",
            ));
        };
        if einzeln.get("pfad").is_none()
            && let Some(pfad) = &gemeinsam
        {
            einzeln["pfad"] = json!(pfad);
        }
        let mit_nummer =
            |(satz, status): Absage| (format!("Ausschnitt {}: {satz}", nr + 1), status);
        sicht_tat(&mut probe, "clipLegen", &einzeln).map_err(mit_nummer)?;
        palette(&einzeln).map_err(mit_nummer)?;
        let c = liste(&probe, "clips")
            .last()
            .ok_or_else(|| ab("Der neue Clip fehlt.", "abgelehnt"))?;
        let mut neu = json!({});
        for key in [
            "pfad",
            "name",
            "startTakt",
            "laengeTakte",
            "quelleStartS",
            "db",
        ] {
            neu[key] = c[key].clone();
        }
        if f(c, "dauerS") > 0.0 {
            neu["dauerS"] = c["dauerS"].clone();
        }
        neu["spur"] = json!(spur(c["spur"].as_u64().unwrap_or(0) as usize).map_err(mit_nummer)?);
        if let Some(b) = bool_arg(&einzeln, "stumm").map_err(|s| mit_nummer(ab(s, "ungueltig")))? {
            neu["stumm"] = json!(b);
        }
        if let Some(v) = einzeln.get("farbe") {
            neu["farbe"] = v.clone();
        }
        clips.push(neu);
    }
    Ok(json!({ "tat": "clipsLegen", "clips": clips }))
}

fn rumpf(dokument: &Value, sicht: &Value, tat: &str, args: &Value) -> Result<Value, Absage> {
    let spuren = audio_spuren(dokument);
    let spur = |index: usize| {
        spuren.get(index).cloned().ok_or_else(|| {
            ab(
                "Die kanonische Audiospur fehlt; neu lesen.",
                "nicht_gefunden",
            )
        })
    };
    let root = liste(dokument, "arrangements")
        .iter()
        .find(|a| a["id"] == dokument["rootArrangementId"])
        .ok_or_else(|| ab("Das Hauptarrangement fehlt.", "abgelehnt"))?;
    let marke = |args: &Value| {
        let n = args.get("marke").and_then(Value::as_u64).unwrap_or(0) as usize;
        liste(root, "markers")
            .get(n.wrapping_sub(1))
            .and_then(|m| m.get("id"))
            .filter(|v| v.is_string())
            .cloned()
            .ok_or_else(|| {
                ab(
                    "marke nennt eine vorhandene Marke ab 1 aus schnitt_lesen.",
                    "nicht_gefunden",
                )
            })
    };
    let mut neu = json!({"tat":tat});
    let mut probe = sicht.clone();
    match tat {
        "clipsLegen" => return ausschnitte_rumpf(sicht, args, &spur),
        "clipLegen" => {
            sicht_tat(&mut probe, tat, args)?;
            palette(args)?;
            let c = liste(&probe, "clips")
                .last()
                .ok_or_else(|| ab("Der neue Clip fehlt.", "abgelehnt"))?;
            for key in [
                "pfad",
                "name",
                "startTakt",
                "laengeTakte",
                "quelleStartS",
                "db",
            ] {
                neu[key] = c[key].clone();
            }
            if f(c, "dauerS") > 0.0 {
                neu["dauerS"] = c["dauerS"].clone();
            }
            neu["spur"] = json!(spur(c["spur"].as_u64().unwrap_or(0) as usize)?);
            if let Some(b) = bool_arg(args, "stumm").map_err(|s| ab(s, "ungueltig"))? {
                neu["stumm"] = json!(b);
            }
            if let Some(v) = args.get("farbe") {
                neu["farbe"] = v.clone();
            }
        }
        "clipTeilen" => {
            let i = clip_index(sicht, args, tat)?;
            let c = &sicht["clips"][i];
            let bei = takt_arg(args, "beiTakt", tat)?;
            if bei <= f(c, "startTakt") || bei >= f(c, "startTakt") + f(c, "laengeTakte") {
                return Err(ab(
                    "beiTakt muss strikt innerhalb des Clips liegen.",
                    "ungueltig",
                ));
            }
            neu["clip"] = c["id"].clone();
            neu["beiTakt"] = json!(bei);
        }
        "clipDoppeln" => {
            sicht_tat(&mut probe, tat, args)?;
            neu["clip"] = args["clip"].clone();
            let c = liste(&probe, "clips")
                .last()
                .ok_or_else(|| ab("Die Kopie fehlt.", "abgelehnt"))?;
            neu["startTakt"] = json!(im("startTakt", f(c, "startTakt"), 0.0, TAKT_MAX)?);
            neu["spur"] = json!(spur(c["spur"].as_u64().unwrap_or(0) as usize)?);
        }
        "clipLoeschen" => {
            clip_index(sicht, args, tat)?;
            neu["clip"] = args["clip"].clone();
        }
        "clipSetzen" => {
            clip_index(sicht, args, tat)?;
            palette(args)?;
            let alte_felder = [
                "name",
                "einblendTakte",
                "ausblendTakte",
                "einblendKurve",
                "ausblendKurve",
            ];
            let hat_alt = alte_felder
                .iter()
                .any(|key| args.get(*key).is_some_and(|v| !v.is_null()));
            let stumm = bool_arg(args, "stumm").map_err(|s| ab(s, "ungueltig"))?;
            if hat_alt {
                sicht_tat(&mut probe, tat, args)?;
            }
            if !hat_alt && stumm.is_none() && args.get("farbe").is_none() {
                return Err(ab(
                    "clipSetzen braucht Name, Blenden, stumm oder farbe.",
                    "unvollstaendig",
                ));
            }
            neu["clip"] = args["clip"].clone();
            let c = &probe["clips"][clip_index(&probe, args, tat)?];
            for key in alte_felder {
                if args.get(key).is_some_and(|v| !v.is_null()) {
                    neu[key] = c[key].clone();
                }
            }
            if let Some(b) = stumm {
                neu["stumm"] = json!(b);
            }
            if let Some(v) = args.get("farbe") {
                neu["farbe"] = v.clone();
            }
        }
        "spurAnlegen" => {
            sicht_tat(&mut probe, tat, args)?;
            palette(args)?;
            neu["name"] = liste(&probe, "spuren")
                .last()
                .and_then(|s| s.get("name"))
                .cloned()
                .unwrap_or(Value::Null);
            if let Some(v) = args.get("farbe").filter(|v| !v.is_null()) {
                neu["farbe"] = v.clone();
            }
        }
        "spurLoeschen" => {
            let i = spur_arg(args, sicht, tat)?;
            sicht_tat(&mut probe, tat, args)?;
            neu["spur"] = json!(spur(i)?);
        }
        "markeSetzen" => {
            neu["takt"] = json!(takt_arg(args, "takt", tat)?);
            neu["name"] = json!(bereinige(&text_von(args, "name").unwrap_or_default(), 60));
            if args.get("marke").is_some_and(|v| !v.is_null()) {
                neu["marke"] = marke(args)?;
            }
        }
        "markeLoeschen" => {
            neu["marke"] = marke(args)?;
        }
        "zeitEntfernen" => {
            let von = takt_arg(args, "vonTakt", tat)?;
            let bis = takt_arg(args, "bisTakt", tat)?;
            if bis <= von {
                return Err(ab("bisTakt muss hinter vonTakt liegen.", "ungueltig"));
            }
            neu["vonTakt"] = json!(von);
            neu["bisTakt"] = json!(bis);
        }
        "effektAnlegen" => {
            let track = args.get("spurId").and_then(Value::as_str).ok_or_else(|| {
                ab(
                    "spurId muss eine stabile kanonische Spurkennung sein.",
                    "unvollstaendig",
                )
            })?;
            if !spuren.iter().any(|id| id == track) {
                return Err(ab(
                    "spurId ist keine Root-Audiospur dieser Revision.",
                    "nicht_gefunden",
                ));
            }
            let art = args
                .get("art")
                .and_then(Value::as_str)
                .filter(|a| {
                    matches!(
                        *a,
                        "echo"
                            | "hall"
                            | "filter"
                            | "saturation"
                            | "compressor"
                            | "distortionChain"
                            | "movement"
                            | "gate"
                    ) || crate::spurtafeln::tafel(a).is_some()
                })
                .ok_or_else(|| {
                    ab(
                        format!(
                            "art muss echo, hall, filter, saturation, compressor, distortionChain, movement, gate, {} sein.",
                            crate::spureffekte::arten().collect::<Vec<_>>().join(" oder ")
                        ),
                        "ungueltig",
                    )
                })?;
            neu["spurId"] = json!(track);
            neu["art"] = json!(art);
            if let Some(parameters) = args.get("parameters") {
                if !parameters.is_object() {
                    return Err(ab(
                        "parameters muss ein vollstaendiges Effektobjekt sein.",
                        "ungueltig",
                    ));
                }
                neu["parameters"] = parameters.clone();
            }
        }
        "effektEntfernen" | "effektVerschieben" | "effektSetzen" => {
            let track = args.get("spurId").and_then(Value::as_str).ok_or_else(|| {
                ab(
                    "spurId muss eine stabile kanonische Spurkennung sein.",
                    "unvollstaendig",
                )
            })?;
            let effect = args
                .get("effektId")
                .and_then(Value::as_str)
                .ok_or_else(|| {
                    ab(
                        "effektId muss eine stabile Effektenkennung sein.",
                        "unvollstaendig",
                    )
                })?;
            if !spuren.iter().any(|id| id == track) {
                return Err(ab(
                    "spurId ist keine Root-Audiospur dieser Revision.",
                    "nicht_gefunden",
                ));
            }
            let effects = liste(dokument, "tracks")
                .iter()
                .find(|t| t["id"] == track)
                .and_then(|t| t.pointer("/channel/effects").and_then(Value::as_array));
            if !effects.is_some_and(|es| es.iter().any(|e| e["id"] == effect)) {
                return Err(ab(
                    "effektId gehoert nicht zu spurId in dieser Revision.",
                    "nicht_gefunden",
                ));
            }
            if tat == "effektEntfernen"
                && liste(dokument, "automation").iter().any(|lane| {
                    lane.get("targetId").and_then(Value::as_str) == Some(track)
                        && lane.get("effectId").and_then(Value::as_str) == Some(effect)
                })
            {
                return Err(ab(
                    "Der Effekt hat noch eine Automationsbahn. Entferne diese gezielt ueber ueberschreiben (automationEntfernen), bevor du den Effekt loeschst.",
                    "referenziert",
                ));
            }
            neu["spurId"] = json!(track);
            neu["effektId"] = json!(effect);
            match tat {
                "effektVerschieben" => {
                    let platz = args
                        .get("platz")
                        .and_then(Value::as_u64)
                        .filter(|n| *n > 0)
                        .ok_or_else(|| ab("platz ist die Position ab 1.", "ungueltig"))?;
                    neu["platz"] = json!(platz);
                }
                "effektSetzen" => {
                    let felder = [
                        "enabled",
                        "bypassed",
                        "mix",
                        "beats",
                        "length",
                        "damping",
                        "parameters",
                    ];
                    let mut hat = false;
                    for feld in felder {
                        if let Some(wert) = args.get(feld) {
                            if wert.is_null() {
                                return Err(ab(
                                    "Effektfelder duerfen nicht null sein.",
                                    "ungueltig",
                                ));
                            }
                            neu[feld] = wert.clone();
                            hat = true;
                        }
                    }
                    if let Some(parameters) = args.get("parameters")
                        && !parameters.is_object()
                    {
                        return Err(ab(
                            "parameters muss ein vollstaendiges Effektobjekt sein.",
                            "ungueltig",
                        ));
                    }
                    if !hat {
                        return Err(ab(
                            "effektSetzen braucht mindestens ein Effektfeld.",
                            "unvollstaendig",
                        ));
                    }
                }
                _ => {}
            }
        }
        _ => return Err(ab("Unbekannte kanonische Schnittabsicht.", "ungueltig")),
    }
    Ok(neu)
}

impl Dienst {
    pub(super) fn schnitt_kanonische_tat(
        &self,
        projekt: &str,
        erwartet: &str,
        tat: &str,
        args: &Value,
    ) -> Value {
        let flaeche = match self.schnitt_sicht(projekt) {
            Ok(f) => f,
            Err(e) => return e,
        };
        if flaeche.revision != erwartet {
            return self.schnitt_konflikt(projekt, &flaeche.revision);
        }
        let (dokument, revision) = match self.kanonisch(projekt) {
            Ok(d) => d,
            Err(e) => return e,
        };
        if revision != erwartet {
            return self.schnitt_konflikt(projekt, &revision);
        }
        let rumpf = match rumpf(&dokument, &flaeche.sicht, tat, args) {
            Ok(r) => r,
            Err(e) => return self.schnitt_absage(projekt, &e),
        };
        let antwort = self.schnitt_dienst_tat(projekt, "bearbeitung", erwartet, &rumpf, tat);
        if antwort["isError"] != false {
            return antwort;
        }
        let mut wert = antwort["structuredContent"].clone();
        let ids: Vec<Value> = liste(&wert, "clipIds").clone();
        if !ids.is_empty() {
            match self.schnitt_sicht(projekt) {
                Ok(danach) if Some(danach.revision.as_str()) == wert["revision"].as_str() => {
                    let neue: Vec<Value> = liste(&danach.sicht, "clips")
                        .iter()
                        .filter(|c| ids.contains(&c["id"]))
                        .map(clip_kurz)
                        .collect();
                    wert["teile"] = json!(ids.len());
                    // clipsLegen: nachgelesen, nicht geglaubt - wie viele der verlangten
                    // Clips die Fläche jetzt wirklich trägt; die Liste bleibt begrenzt.
                    if tat == "clipsLegen" {
                        let verlangt = args
                            .get("ausschnitte")
                            .and_then(Value::as_array)
                            .map_or(0, Vec::len);
                        wert["verlangt"] = json!(verlangt);
                        wert["angekommen"] = json!(neue.len());
                        if neue.len() > AUSSCHNITTE_GEZEIGT {
                            wert["gekuerzt"] = json!(true);
                        }
                        wert["clips"] = json!(
                            neue.into_iter()
                                .take(AUSSCHNITTE_GEZEIGT)
                                .collect::<Vec<_>>()
                        );
                    } else {
                        wert["clips"] = json!(neue);
                    }
                }
                _ => {
                    wert["nachlesen"] = json!(
                        "Der Stand hat sich nach der Tat geaendert oder liess sich nicht lesen; echte clipIds bleiben angegeben."
                    );
                }
            }
        }
        crate::werkzeug_ergebnis(wert)
    }
}

#[cfg(test)]
mod tests {
    use super::super::tests::{Projektpuppe, dienst, flaeche};
    use super::*;
    use crate::testhilfe::{alle_rechte, rufe, rufe_text};

    #[test]
    fn zeitentnahme_braucht_freigabe_und_sendet_explizite_grenzen_revision_und_sitzung() {
        let p = Projektpuppe::neu(flaeche());
        let d = dienst(&p, alle_rechte());
        let (nein, fehler) = rufe(
            &d,
            "schnitt_bearbeiten",
            json!({"projekt":"Probe","erwartet":"rev1","tat":"zeitEntfernen","vonTakt":1,"bisTakt":2}),
        );
        assert!(fehler);
        assert_eq!(nein["status"], "nur_ueberschreiben");
        assert!(
            p.rufe.lock().unwrap().is_empty(),
            "Ohne Freigabe kein Lese-/Schreibversuch"
        );
        let (ja, fehler) = rufe(
            &d,
            "ueberschreiben",
            json!({"projekt":"Probe","erwartet":"rev1","aktion":"zeitEntfernen","vonTakt":1,"bisTakt":2}),
        );
        assert!(!fehler, "{ja}");
        let letzter = p.geschrieben().pop().unwrap();
        assert!(
            letzter
                .0
                .contains("format=bearbeitung&erwartet=rev1&sitzung=4711")
        );
        assert_eq!(
            serde_json::from_str::<Value>(&letzter.1).unwrap(),
            json!({"tat":"zeitEntfernen","vonTakt":1.0,"bisTakt":2.0})
        );
    }

    /// Hundert Ausschnitte einer Referenz, geschichtet auf zwei Spuren, gehen als ein
    /// Schreibruf hinaus und werden nachgelesen, nicht geglaubt.
    #[test]
    fn mcp_nachbau_hundert_ausschnitte_ein_schritt_und_nachgelesen() {
        let p = Projektpuppe::neu(flaeche());
        let d = dienst(&p, alle_rechte());
        let ausschnitte: Vec<Value> = (0..100)
            .map(|i| {
                json!({ "spur": 1 + i % 2, "startTakt": 8.0 + (i / 2) as f64 * 0.25,
                        "laengeTakte": 0.25, "quelleStartS": i as f64 * 0.5,
                        "name": format!("Ausschnitt {}", i + 1), "db": -6 })
            })
            .collect();
        let (ja, fehler) = rufe(
            &d,
            "schnitt_bearbeiten",
            json!({ "projekt": "Probe", "erwartet": "rev1", "tat": "clipsLegen",
                    "pfad": "C:/m/referenz.mp3", "ausschnitte": ausschnitte }),
        );
        assert!(!fehler, "{ja}");
        assert_eq!(ja["revision"], "rev2");
        assert_eq!(ja["verlangt"], 100);
        assert_eq!(ja["angekommen"], 100);
        assert_eq!(ja["teile"], 100);
        assert_eq!(ja["gekuerzt"], true);
        assert_eq!(ja["clips"].as_array().unwrap().len(), 40);
        let geschrieben = p.geschrieben();
        assert_eq!(geschrieben.len(), 1, "ein Schreibruf fuer hundert Clips");
        assert!(
            geschrieben[0]
                .0
                .contains("format=bearbeitung&erwartet=rev1&sitzung=4711")
        );
        let rumpf: Value = serde_json::from_str(&geschrieben[0].1).unwrap();
        assert_eq!(rumpf["tat"], "clipsLegen");
        let clips = rumpf["clips"].as_array().unwrap();
        assert_eq!(clips.len(), 100);
        assert_eq!(clips[0]["spur"], "t0");
        assert_eq!(clips[1]["spur"], "t1");
        assert_eq!(clips[57]["pfad"], "C:/m/referenz.mp3");
        assert_eq!(clips[57]["quelleStartS"], 28.5);
        assert_eq!(clips[57]["db"], -6.0);
        // Uebereinander: an Takt 8 liegen nach dem Nachlesen zwei Clips auf zwei Spuren.
        let sicht = p.sicht.lock().unwrap().clone();
        let takt8: Vec<&Value> = liste(&sicht, "clips")
            .iter()
            .filter(|c| c["startTakt"] == 8.0)
            .collect();
        assert_eq!(takt8.len(), 2);
        assert_ne!(takt8[0]["spur"], takt8[1]["spur"]);
    }

    /// Kontrolle: Ein Eintrag ueber der Grenze des Agenten, zu viele Eintraege oder
    /// keine Liste - es geht nichts hinaus, und der Satz nennt den Eintrag.
    #[test]
    fn mcp_nachbau_ausschnitte_pruefen_vorab_und_schreiben_nichts_halbes() {
        let p = Projektpuppe::neu(flaeche());
        let d = dienst(&p, alle_rechte());
        let mut ausschnitte: Vec<Value> = (0..60)
            .map(|i| json!({ "spur": 1, "startTakt": i as f64, "laengeTakte": 1 }))
            .collect();
        ausschnitte[56]["db"] = json!(7);
        let falsch = json!({ "projekt": "Probe", "erwartet": "rev1", "tat": "clipsLegen",
                             "pfad": "C:/m/r.mp3", "ausschnitte": ausschnitte });
        let (nein, fehler) = rufe(&d, "schnitt_bearbeiten", falsch.clone());
        assert!(fehler);
        assert_eq!(nein["status"], "grenze");
        let satz = rufe_text(&d, "schnitt_bearbeiten", falsch);
        assert!(satz.starts_with("Ausschnitt 57: "), "{satz}");
        let zu_viele: Vec<Value> = (0..=AUSSCHNITTE_MAX)
            .map(|i| json!({ "spur": 1, "startTakt": i as f64, "laengeTakte": 1 }))
            .collect();
        let (nein, _) = rufe(
            &d,
            "schnitt_bearbeiten",
            json!({ "projekt": "Probe", "erwartet": "rev1", "tat": "clipsLegen",
                    "pfad": "C:/m/r.mp3", "ausschnitte": zu_viele }),
        );
        assert_eq!(nein["status"], "grenze");
        let (nein, _) = rufe(
            &d,
            "schnitt_bearbeiten",
            json!({ "projekt": "Probe", "erwartet": "rev1", "tat": "clipsLegen", "pfad": "C:/m/r.mp3" }),
        );
        assert_eq!(nein["status"], "unvollstaendig");
        let (nein, _) = rufe(
            &d,
            "schnitt_bearbeiten",
            json!({ "projekt": "Probe", "erwartet": "rev1", "tat": "clipsLegen",
                    "ausschnitte": [{ "spur": 1, "startTakt": 0, "laengeTakte": 1 }] }),
        );
        assert_eq!(nein["status"], "unvollstaendig", "ohne pfad kein Clip");
        assert!(p.geschrieben().is_empty(), "nichts Halbes geschrieben");
    }

    #[test]
    fn clipfarbe_stumm_und_echte_antwortids_geht_ohne_sichtrueckschreiben() {
        let p = Projektpuppe::neu(flaeche());
        let d = dienst(&p, alle_rechte());
        let (ja, fehler) = rufe(
            &d,
            "schnitt_bearbeiten",
            json!({"projekt":"Probe","erwartet":"rev1","tat":"clipSetzen","clip":"a","stumm":true,"farbe":6}),
        );
        assert!(!fehler, "{ja}");
        assert_eq!(ja["clipIds"], json!(["a"]));
        assert_eq!(ja["clips"][0]["clip"], "a");
        assert_eq!(ja["clips"][0]["stumm"], true);
        assert_eq!(ja["clips"][0]["farbe"], 6);
        let geschrieben = p.geschrieben();
        assert_eq!(geschrieben.len(), 1);
        assert!(geschrieben[0].0.contains("format=bearbeitung"));
        assert_eq!(
            serde_json::from_str::<Value>(&geschrieben[0].1).unwrap(),
            json!({"tat":"clipSetzen","clip":"a","stumm":true,"farbe":6})
        );
        let (ja, fehler) = rufe(
            &d,
            "schnitt_bearbeiten",
            json!({"projekt":"Probe","erwartet":"rev2","tat":"clipSetzen","clip":"a","farbe":null}),
        );
        assert!(!fehler, "{ja}");
        assert!(ja["clips"][0].get("farbe").is_none());
        assert_eq!(
            serde_json::from_str::<Value>(&p.geschrieben().last().unwrap().1).unwrap()["farbe"],
            Value::Null
        );
        let vor = p.geschrieben().len();
        let (nein, fehler) = rufe(
            &d,
            "schnitt_bearbeiten",
            json!({"projekt":"Probe","erwartet":"rev1","tat":"clipSetzen","clip":"a","stumm":false}),
        );
        assert!(fehler);
        assert_eq!(nein["status"], "konflikt");
        assert_eq!(p.geschrieben().len(), vor);
    }

    #[test]
    fn effektaktionen_binden_an_kanonische_spur_und_effektkennungen() {
        let dokument = json!({
            "rootArrangementId":"w",
            "arrangements":[{"id":"w","trackIds":["track-a"]}],
            "tracks":[{"id":"track-a","deckId":null,"content":{"kind":"audio"},"channel":{"effects":[{"id":"fx-a"}]}}]
        });
        let sicht = json!({"spuren":[{}],"clips":[]});
        for (tat, args, erwartet) in [
            (
                "effektAnlegen",
                json!({"spurId":"track-a","art":"hall"}),
                json!({"tat":"effektAnlegen","spurId":"track-a","art":"hall"}),
            ),
            (
                "effektEntfernen",
                json!({"spurId":"track-a","effektId":"fx-a"}),
                json!({"tat":"effektEntfernen","spurId":"track-a","effektId":"fx-a"}),
            ),
            (
                "effektVerschieben",
                json!({"spurId":"track-a","effektId":"fx-a","platz":1}),
                json!({"tat":"effektVerschieben","spurId":"track-a","effektId":"fx-a","platz":1}),
            ),
            (
                "effektSetzen",
                json!({"spurId":"track-a","effektId":"fx-a","mix":0.25}),
                json!({"tat":"effektSetzen","spurId":"track-a","effektId":"fx-a","mix":0.25}),
            ),
        ] {
            assert_eq!(rumpf(&dokument, &sicht, tat, &args).unwrap(), erwartet);
        }
        let falsch = rumpf(
            &dokument,
            &sicht,
            "effektSetzen",
            &json!({"spurId":"track-a","effektId":"fx-other","mix":0.25}),
        );
        assert!(
            falsch.is_err(),
            "Effektkennungen werden auf der gelesenen Spur geprueft"
        );
    }

    #[test]
    fn effekt_entfernen_blockiert_solange_eine_gebundene_automationsbahn_steht() {
        let dokument = json!({
            "rootArrangementId":"w",
            "arrangements":[{"id":"w","trackIds":["track-a"]}],
            "tracks":[{"id":"track-a","deckId":null,"content":{"kind":"audio"},"channel":{"effects":[{"id":"fx-a"}]}}],
            "automation":[{"id":"lane-a","targetId":"track-a","effectId":"fx-a","parameter":"mix"}]
        });
        let sicht = json!({"spuren":[{}],"clips":[]});
        let fehler = rumpf(
            &dokument,
            &sicht,
            "effektEntfernen",
            &json!({"spurId":"track-a","effektId":"fx-a"}),
        )
        .unwrap_err();
        assert_eq!(fehler.1, "referenziert");
        assert!(fehler.0.contains("automationEntfernen"));

        let mut ohne_bahn = dokument;
        ohne_bahn["automation"] = json!([]);
        assert!(
            rumpf(
                &ohne_bahn,
                &sicht,
                "effektEntfernen",
                &json!({"spurId":"track-a","effektId":"fx-a"}),
            )
            .is_ok()
        );
    }
}
