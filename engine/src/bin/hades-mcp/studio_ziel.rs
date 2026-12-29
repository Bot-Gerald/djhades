//! Welches Stück gemeint ist.
//!
//! Wer zum Agenten „mach den Bass hier dichter“ sagt, meint, was er vor sich sieht. Jedes Fenster meldet der Engine, welches
//! Stück, welches Muster und welche Takte das sind (`/seq-kontext`); hier wird daraus das Ziel eines Werkzeugs. Zwei Fenster
//! mit verschiedenen Stücken sind nicht zu erraten: Dann fragt der Agent nach.

use std::time::Duration;

use serde_json::{Value, json};

use crate::{Dienst, name_taugt, text_von, url_kodieren, werkzeug_fehler};

/// So lange wartet ein Schreiben höchstens, bis die Hand des Benutzers frei ist: zehnmal eine
/// Viertelsekunde.
const HAND_PAUSE: Duration = Duration::from_millis(if cfg!(test) { 1 } else { 250 });
const HAND_MAL: usize = 10;

/// Steht dabei, wenn ein Werkzeug auf das alte Raster ausweicht, weil kein Stück offen ist.
pub(crate) const KEIN_STUECK: &str = "Im Studio ist kein Stück offen: Das hier ist das alte 16-Schritt-Raster, nicht das Studio. \
     Ein Stück legt sequenzer_projekt mit aktion anlegen an.";

/// Worauf ein Werkzeug wirkt.
#[derive(Debug, PartialEq)]
pub(crate) enum Ziel {
    Stueck(Box<Offen>),
    /// Das alte Raster; `hinweis` sagt, warum.
    Raster(Option<&'static str>),
}

/// Ein Stück und was sein Fenster darüber meldet. Ohne Fenster steht nur der Name da.
#[derive(Clone, Debug, Default, PartialEq)]
pub(crate) struct Offen {
    pub projekt: String,
    /// Die Sitzung des Fensters: In sein Fach gehen die Schritte des Agenten.
    pub fenster: Option<u32>,
    /// `None`: der globale Sequenzer, sonst das Deck.
    pub deck: Option<String>,
    /// Das Muster, das der Benutzer sieht, und die gewählte Spur.
    pub muster: Option<String>,
    pub spur: Option<String>,
    /// Die gewählten Takte dieses Musters in Ticks.
    pub takte: Option<(i64, i64)>,
    /// Was im Fenster gerade unterwegs ist, als Satz; `None`: Die Hand des Benutzers
    /// ist frei.
    pub belegt: Option<&'static str>,
    pub lauf: Option<Lauf>,
}

#[derive(Clone, Debug, PartialEq)]
pub(crate) struct Lauf {
    /// `None`: die Kette.
    pub muster: Option<String>,
    /// Plant die Engine nach jedem Schreiben selbst neu? Dann ist eine Änderung gleich zu hören.
    pub folgt: bool,
}

fn text(wert: &Value) -> Option<String> {
    wert.as_str().map(str::to_string)
}

fn belegt(sicht: &Value) -> Option<&'static str> {
    if sicht["frisch"] != true {
        return None;
    }
    match sicht["sperrgrund"].as_str() {
        Some("aufnahmeLaeuft" | "aufnahmeWartet" | "aufnahmeEntwurf") => {
            Some("Im Studio läuft eine Aufnahme, oder ihr Entwurf ist noch offen")
        }
        Some("fremd") => Some("Im Studio wartet ein Konflikt darauf, dass der Mensch wählt"),
        _ if sicht["entwurf"] == true => {
            Some("Der Mensch hat im Studio gerade selbst etwas in der Hand")
        }
        _ => None,
    }
}

fn aus_sicht(sicht: &Value, projekt: &str, lage: &Value) -> Offen {
    let adresse = sicht["adresse"].as_str().unwrap_or("global");
    let tick = |feld: &str| sicht["takte"][feld].as_i64();
    Offen {
        projekt: projekt.to_string(),
        fenster: sicht["sitzung"]
            .as_u64()
            .and_then(|n| u32::try_from(n).ok()),
        deck: (adresse != "global").then(|| adresse.to_string()),
        muster: text(&sicht["muster"]),
        spur: text(&sicht["spur"]),
        takte: tick("vonTick").zip(tick("bisTick")),
        belegt: belegt(sicht),
        lauf: lauf(lage, adresse, projekt),
    }
}

fn lauf(lage: &Value, adresse: &str, projekt: &str) -> Option<Lauf> {
    let bindung = &lage["live"]["bindung"];
    (lage["adresse"] == adresse
        && bindung["aktiv"] == true
        && bindung["spielend"] == true
        && bindung["projekt"] == projekt)
        .then(|| Lauf {
            muster: text(&bindung["muster"]),
            folgt: bindung["folgen"] == true,
        })
}

/// Wie sehr ein Fenster gemeint ist: das Studio, das man sieht, vor einem anderen sichtbaren, vor einem wachen, vor irgendeinem.
fn rang(sicht: &Value) -> u8 {
    let frisch = sicht["frisch"] == true;
    match (frisch && sicht["sichtbar"] == true, frisch) {
        (true, _) if sicht["arbeitsbereich"] == "sequenzer" => 3,
        (true, _) => 2,
        (false, true) => 1,
        _ => 0,
    }
}

/// Das gemeinte Stück aus der Antwort der Engine; `Ok(None)`: Es ist keines offen. `Err` nennt die Stücke, zwischen denen
/// jemand wählen muss.
fn waehle(
    lage: &Value,
    projekt: Option<&str>,
    adresse: Option<&str>,
) -> Result<Option<Offen>, Vec<String>> {
    let offen: Vec<(&Value, &str)> = lage["ui"]
        .as_array()
        .into_iter()
        .flatten()
        .filter(|sicht| adresse.is_none_or(|a| sicht["adresse"] == a))
        .filter_map(|sicht| Some((sicht, sicht["projekt"].as_str()?)))
        .filter(|(_, name)| projekt.is_none_or(|p| p == *name))
        .collect();
    let mut sichtbar: Vec<String> = offen
        .iter()
        .filter(|(sicht, _)| rang(sicht) >= 2)
        .map(|(_, name)| name.to_string())
        .collect();
    sichtbar.sort();
    sichtbar.dedup();
    if sichtbar.len() > 1 {
        return Err(sichtbar);
    }
    let bestes = offen
        .into_iter()
        .max_by_key(|(sicht, _)| (rang(sicht), sicht["takte"].is_object()));
    if let Some((sicht, name)) = bestes {
        return Ok(Some(aus_sicht(sicht, name, lage)));
    }
    if let Some(name) = projekt {
        let adresse = adresse.unwrap_or("global");
        return Ok(Some(Offen {
            projekt: name.to_string(),
            deck: (adresse != "global").then(|| adresse.to_string()),
            lauf: lauf(lage, adresse, name),
            ..Offen::default()
        }));
    }
    // Kein Fenster zeigt etwas, aber hier klingt ein Stück: Dann ist es das.
    let bindung = &lage["live"]["bindung"];
    let Some(name) = bindung["projekt"]
        .as_str()
        .filter(|_| bindung["aktiv"] == true)
    else {
        return Ok(None);
    };
    let hier = lage["adresse"].as_str().unwrap_or("global");
    Ok(Some(Offen {
        projekt: name.to_string(),
        deck: (hier != "global").then(|| hier.to_string()),
        muster: text(&bindung["muster"]),
        lauf: lauf(lage, hier, name),
        ..Offen::default()
    }))
}

impl Dienst {
    /// Wer was offen hat und was klingt. `None`: Die Engine antwortet darauf nicht (eine ältere, oder keine).
    fn fenster(&self, adresse: Option<&str>) -> Option<Value> {
        let seq = adresse.unwrap_or("global");
        let pfad = format!("/seq-kontext?nurFenster=true&seqDeck={}", url_kodieren(seq));
        let antwort = self.motor.hole(&pfad).ok().filter(|a| a.status == 200)?;
        Some(antwort.wert()).filter(Value::is_object)
    }

    /// Worauf dieser Ruf wirkt: das genannte Projekt (`projekt`), sonst das Stück im Studio, sonst das Raster. Nennt der Ruf
    /// eine Adresse (`seqDeck`), muss das Stück dort offen sein.
    pub(crate) fn studio_ziel(&self, args: &Value) -> Result<Ziel, Value> {
        let projekt = text_von(args, "projekt");
        if let Some(name) = projekt.as_deref().filter(|name| !name_taugt(name)) {
            return Err(werkzeug_fehler(
                "Ein Projektname besteht aus Buchstaben, Ziffern, Leerzeichen, _ und - und ist höchstens 64 Zeichen lang.",
                self.kopf(name, None, "name_verboten"),
            ));
        }
        let adresse = match args.get("seqDeck").filter(|a| !a.is_null()) {
            None => None,
            Some(Value::String(a)) if a != "raster" => Some(a.as_str()),
            // `raster` und alles, was keine Adresse ist.
            Some(_) => return Ok(Ziel::Raster(None)),
        };
        let Some(lage) = self.fenster(adresse) else {
            return Ok(match projekt {
                Some(projekt) => Ziel::Stueck(Box::new(Offen {
                    projekt,
                    deck: adresse.filter(|a| *a != "global").map(str::to_string),
                    ..Offen::default()
                })),
                None => Ziel::Raster(None),
            });
        };
        match waehle(&lage, projekt.as_deref(), adresse) {
            Ok(Some(offen)) => Ok(Ziel::Stueck(Box::new(offen))),
            Ok(None) => Ok(Ziel::Raster(adresse.is_none().then_some(KEIN_STUECK))),
            Err(stuecke) => Err(werkzeug_fehler(
                &format!(
                    "Es sind mehrere Stücke zu sehen: {}. Welches ist gemeint? Frag den Menschen und nenne es als projekt. \
                     Geschrieben wurde nichts.",
                    stuecke.join(", ")
                ),
                self.mit_kopf("", None, "mehrdeutig", json!({ "stuecke": stuecke })),
            )),
        }
    }

    /// Wartet kurz, bis der Benutzer im Studio nichts mehr in der Hand hat, und nennt dann, was dort jetzt gilt. Sein Griff
    /// geht vor: Bleibt die Hand belegt, wird nichts geschrieben.
    pub(crate) fn hand_frei(&self, mut offen: Offen) -> Result<Offen, Value> {
        for mal in 0..=HAND_MAL {
            let Some(grund) = offen.belegt else {
                return Ok(offen);
            };
            if mal == HAND_MAL {
                return Err(werkzeug_fehler(
                    &format!(
                        "{grund}. Geschrieben wurde nichts; sag es dem Menschen oder versuch es gleich noch einmal."
                    ),
                    self.kopf(&offen.projekt, None, "hand_belegt"),
                ));
            }
            std::thread::sleep(HAND_PAUSE);
            let adresse = offen.deck.clone().unwrap_or_else(|| "global".to_string());
            let jetzt = self.fenster(Some(&adresse)).and_then(|lage| {
                let sicht = lage["ui"]
                    .as_array()?
                    .iter()
                    .find(|s| s["sitzung"].as_u64() == offen.fenster.map(u64::from))?;
                (sicht["projekt"] == offen.projekt.as_str())
                    .then(|| aus_sicht(sicht, &offen.projekt, &lage))
            });
            // Das Fenster ist zu oder zeigt etwas anderes: Dort liegt nichts mehr in der Hand.
            offen = jetzt.unwrap_or(Offen {
                fenster: None,
                belegt: None,
                ..offen
            });
        }
        Ok(offen)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testhilfe::{Puppenmotor, alle_rechte, dienst_mit};
    use std::sync::Arc;

    fn sicht(sitzung: u32, projekt: &str) -> Value {
        json!({"sitzung":sitzung,"folge":1,"adresse":"global","sichtbar":true,"frisch":true,"projekt":projekt,"revision":"r1",
            "muster":"m2","spur":"bass","entwurf":false,"arbeitsbereich":"sequenzer","ladezustand":"bereit"})
    }

    fn lage(ui: Vec<Value>) -> Value {
        json!({"schema":"hades-projekt-kontext-v1","adresse":"global","nurFenster":true,"live":{"bindung":null},"ui":ui})
    }

    fn ziel(lage: &Value, args: Value) -> (Result<Ziel, Value>, Arc<Puppenmotor>) {
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet("/seq-kontext", 200, &lage.to_string());
        let d = dienst_mit(Arc::clone(&motor), alle_rechte());
        (d.studio_ziel(&args), motor)
    }

    fn stueck(z: Result<Ziel, Value>) -> Offen {
        match z {
            Ok(Ziel::Stueck(offen)) => *offen,
            anderes => panic!("{anderes:?}"),
        }
    }

    #[test]
    fn gemeint_ist_was_er_vor_sich_sieht_samt_muster_spur_und_gewaehlten_takten() {
        let mut vorn = sicht(7, "Styx");
        vorn["takte"] = json!({"vonTick":30_720,"bisTick":46_080});
        let mut hinten = sicht(3, "Anderes");
        hinten["sichtbar"] = json!(false);
        let mut l = lage(vec![hinten, vorn]);
        l["live"]["bindung"] =
            json!({"aktiv":true,"spielend":true,"projekt":"Styx","muster":"m2","folgen":true});
        let (z, motor) = ziel(&l, json!({}));
        assert_eq!(
            stueck(z),
            Offen {
                projekt: "Styx".into(),
                fenster: Some(7),
                deck: None,
                muster: Some("m2".into()),
                spur: Some("bass".into()),
                takte: Some((30_720, 46_080)),
                belegt: None,
                lauf: Some(Lauf {
                    muster: Some("m2".into()),
                    folgt: true
                }),
            }
        );
        assert_eq!(motor.rufzahl("GET"), 1, "eine kleine Frage");
    }

    #[test]
    fn zwei_sichtbare_stuecke_sind_nicht_zu_erraten_und_projekt_entscheidet() {
        let l = lage(vec![sicht(7, "Styx"), sicht(8, "Acheron")]);
        let (z, _) = ziel(&l, json!({}));
        let absage = z.expect_err("mehrdeutig");
        assert_eq!(absage["structuredContent"]["status"], "mehrdeutig");
        assert_eq!(
            absage["structuredContent"]["stuecke"],
            json!(["Acheron", "Styx"])
        );
        let (z, _) = ziel(&l, json!({"projekt":"Acheron"}));
        assert_eq!(stueck(z).fenster, Some(8));
        // Dasselbe Stück in zwei Fenstern ist eines; das mit gewählten Takten ist gemeint.
        let mut mit = sicht(5, "Styx");
        mit["takte"] = json!({"vonTick":0,"bisTick":3840});
        let (z, _) = ziel(&lage(vec![mit, sicht(9, "Styx")]), json!({}));
        assert_eq!(stueck(z).fenster, Some(5));
    }

    #[test]
    fn ohne_offenes_stueck_gilt_was_klingt_und_sonst_das_raster() {
        let leer = {
            let mut s = sicht(7, "x");
            s["projekt"] = Value::Null;
            lage(vec![s])
        };
        let (z, _) = ziel(&leer, json!({}));
        assert_eq!(z, Ok(Ziel::Raster(Some(KEIN_STUECK))));
        let mut klingt = leer.clone();
        klingt["live"]["bindung"] =
            json!({"aktiv":true,"spielend":true,"projekt":"Styx","muster":null});
        let (z, _) = ziel(&klingt, json!({}));
        let offen = stueck(z);
        assert_eq!((offen.projekt.as_str(), offen.fenster), ("Styx", None));
        // Ein genanntes Projekt braucht kein Fenster.
        let (z, _) = ziel(&leer, json!({"projekt":"Nacht"}));
        assert_eq!(stueck(z).projekt, "Nacht");
    }

    #[test]
    fn raster_und_eine_aeltere_engine_gehen_den_alten_weg() {
        let (z, motor) = ziel(&lage(vec![sicht(7, "Styx")]), json!({"seqDeck":"raster"}));
        assert_eq!(z, Ok(Ziel::Raster(None)));
        assert_eq!(motor.rufzahl("GET"), 0, "ohne zu fragen");
        // 404 (Puppe ohne Antwort) und 400 (eine Engine, die nurFenster nicht kennt).
        let motor = Arc::new(Puppenmotor::default());
        let d = dienst_mit(Arc::clone(&motor), alle_rechte());
        assert_eq!(d.studio_ziel(&json!({})), Ok(Ziel::Raster(None)));
        motor.antwortet("/seq-kontext", 400, "unknown field");
        assert_eq!(d.studio_ziel(&json!({})), Ok(Ziel::Raster(None)));
        let z = d.studio_ziel(&json!({"projekt":"Nacht"}));
        assert_eq!(stueck(z).projekt, "Nacht");
    }

    #[test]
    fn eine_deckadresse_gilt_nur_wenn_das_stueck_dort_offen_ist() {
        let mut am_deck = sicht(7, "Styx");
        am_deck["adresse"] = json!("b");
        let (z, motor) = ziel(&lage(vec![am_deck.clone()]), json!({"seqDeck":"b"}));
        assert_eq!(stueck(z).deck.as_deref(), Some("b"));
        assert!(motor.rufe.lock().unwrap()[0].1.contains("seqDeck=b"));
        for seq in ["a", "global"] {
            let (z, _) = ziel(&lage(vec![am_deck.clone()]), json!({"seqDeck":seq}));
            assert_eq!(z, Ok(Ziel::Raster(None)), "{seq}");
        }
        let (z, _) = ziel(&lage(vec![am_deck]), json!({}));
        assert_eq!(
            stueck(z).deck.as_deref(),
            Some("b"),
            "ohne Angabe zählt, was er sieht"
        );
    }

    #[test]
    fn seine_hand_geht_vor() {
        let mut haelt = sicht(7, "Styx");
        haelt["entwurf"] = json!(true);
        let l = lage(vec![haelt.clone()]);
        let (z, _) = ziel(&l, json!({}));
        let offen = stueck(z);
        assert!(offen.belegt.is_some());
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet("/seq-kontext", 200, &l.to_string());
        let d = dienst_mit(Arc::clone(&motor), alle_rechte());
        let absage = d.hand_frei(offen.clone()).expect_err("belegt");
        assert_eq!(absage["structuredContent"]["status"], "hand_belegt");
        assert_eq!(
            motor.rufzahl("GET"),
            HAND_MAL,
            "nachgesehen, nicht aufgegeben"
        );
        // Lässt der Benutzer los, gilt, was er jetzt markiert hat.
        let mut frei = sicht(7, "Styx");
        frei["takte"] = json!({"vonTick":3840,"bisTick":7680});
        motor.antwortet("/seq-kontext", 200, &lage(vec![frei]).to_string());
        let danach = d.hand_frei(offen.clone()).expect("frei");
        assert_eq!(danach.takte, Some((3840, 7680)));
        // Das Fenster ist zu: Es hält nichts mehr.
        motor.antwortet("/seq-kontext", 200, &lage(vec![]).to_string());
        assert_eq!(d.hand_frei(offen).expect("zu").fenster, None);
        // Eine alte Meldung hält niemanden auf.
        haelt["frisch"] = json!(false);
        assert_eq!(belegt(&haelt), None);
        haelt["frisch"] = json!(true);
        haelt["sperrgrund"] = json!("aufnahmeEntwurf");
        assert!(belegt(&haelt).is_some_and(|s| s.contains("Aufnahme")));
    }
}
