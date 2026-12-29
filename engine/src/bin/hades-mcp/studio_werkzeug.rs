//! `sequenzer_lesen`, `sequenzer_muster` und `sequenzer_transport` am offenen Stück, dazu `musterLeeren` und `musterKopieren` von
//! `ueberschreiben`.
//!
//! Ist im Studio ein Stück offen, gelten diese Werkzeuge ihm und nicht dem alten Raster. Welches Stück das ist, sagt
//! [`crate::studio_ziel`]; was eine Zeile bedeutet, [`crate::studio_muster`]. Hier steht, was davon hinausgeht: ein Schreiben je
//! Ruf, als ein Schritt, den Strg + Z in seinem Fenster zurücknimmt.
//!
//! Der Griff des Benutzers gewinnt.

use serde_json::{Map, Value, json};

use crate::beatgeraet::tonname;
use crate::sequenzer::{BPM_MAX, BPM_MIN};
use crate::sequenzer_projekt::state_mut;
use crate::studio_muster::{Absage, Aenderung, Bereich, JE_TAKT, Stueck, TAKTE_MAX, Wunsch};
use crate::studio_ziel::{Offen, Ziel};
use crate::zustand::bereinige;
use crate::{Dienst, Recht, mustertempo, text_von, url_kodieren, werkzeug_fehler};

/// So lang darf der Name eines Schritts sein, wie die Engine ihn nimmt (`TITEL_MAX` in `server/projekte.rs`).
const TITEL_MAX: usize = 60;
/// So viele Noten nennt `bereich detail` höchstens.
const GENAU_MAX: usize = 200;
/// Damit beginnt der Name eines Schritts, der im Verlauf seines Fensters liegt (`AGENT` in `projekt/bearbeitung/geteilt.rs`).
pub(crate) const AGENT: &str = "Agent: ";

const SCHON_SO: &str = "Es stand schon so da.";
const KLINGT_GERADE_NICHT: &str =
    "Die Zahl gilt dem Muster, das er sieht. Gerade klingt ein anderes, und das behält sein Tempo.";
const NICHT_GANZ: &str = "Ein ganzes Muster leert nur ueberschreiben (musterLeeren), wo der Mensch gefragt wird; einzelne Spuren leert \
     stimmen mit leeren: true.";
const NUR_AUF_LEERES: &str =
    "Auf ein belegtes kopiert nur ueberschreiben (musterKopieren), wo der Mensch gefragt wird.";

/// Die Tonfahrt der Kick, die mit dem Bass des Startstücks zusammengehört, und ihr Wert bei `FUNDAMENT_BPM`: eine
/// Millisekunde je Schlag in der Minute, höchstens 300. Dieselben Zahlen wie `fundamentFahrt` in `ui/js/klangprobe.js`.
const TONFAHRT: &str = "vcokick.sweepMs";
const FUNDAMENT_BPM: f64 = 142.0;
const FUNDAMENT_MS: f64 = 288.0;

const LESEN: [&str; 7] = [
    "bereich", "stimme", "gruppe", "seqDeck", "projekt", "platz", "takte",
];
const TRANSPORT: [&str; 6] = [
    "laeuft",
    "bpm",
    "angleichenAn",
    "ziel",
    "seqDeck",
    "projekt",
];
const SCHREIBEN: [&str; 11] = [
    "projekt", "seqDeck", "platz", "takte", "stimmen", "laengen", "leeren", "kopieren", "kette",
    "titel", "erwartet",
];

/// Der Ruf gilt dem alten Raster: die Argumente ohne das, was es nicht kennt, und warum.
pub(crate) type AmRaster = (Value, Option<&'static str>);

/// Ein Muster des Stücks, wie es gemeint ist.
pub(crate) struct Gemeint<'a> {
    nr: usize,
    pub(crate) muster: &'a Value,
    id: &'a str,
    /// Ist es das, das der Benutzer gerade sieht? Nur dort gilt seine Taktwahl.
    vor_ihm: bool,
}

fn fremdes_feld(name: &str, args: &Value, erlaubt: &[&str]) -> Result<(), String> {
    let mut felder = args.as_object().into_iter().flat_map(Map::keys);
    match felder.find(|k| !erlaubt.contains(&k.as_str())) {
        Some(fremd) => Err(format!(
            "{name} kennt {fremd:?} nicht. Erlaubt sind {}.",
            erlaubt.join(", ")
        )),
        None => Ok(()),
    }
}

/// Das genannte Muster (`platz`), sonst das, das der Benutzer sieht.
pub(crate) fn gemeint<'a>(
    stueck: &Stueck<'a>,
    offen: &Offen,
    args: &Value,
) -> Result<Gemeint<'a>, String> {
    let anzahl = stueck.muster.len();
    let stelle = |id: Option<&str>| {
        let id = id?;
        stueck.muster.iter().position(|m| m["id"] == id)
    };
    let i = match args.get("platz").filter(|p| !p.is_null()) {
        Some(p) => p
            .as_u64()
            .and_then(|n| usize::try_from(n).ok())
            .filter(|n| (1..=anzahl).contains(n))
            .map(|n| n - 1)
            .ok_or_else(|| {
                format!("platz {p} gibt es nicht: Das Stück hat {anzahl} Muster, gezählt ab 1.")
            })?,
        None => stelle(offen.muster.as_deref())
            .or_else(|| stelle(stueck.zustand["selectedPatternId"].as_str()))
            .or((anzahl > 0).then_some(0))
            .ok_or("Das Stück hat hier kein Muster.")?,
    };
    let muster = stueck.muster[i];
    let id = muster["id"].as_str().unwrap_or_default();
    Ok(Gemeint {
        nr: i + 1,
        muster,
        id,
        vor_ihm: offen.muster.as_deref() == Some(id),
    })
}

/// Ein Muster, dessen Nummer genannt sein muss.
fn am_platz<'a>(stueck: &Stueck<'a>, offen: &Offen, platz: &Value) -> Result<Gemeint<'a>, String> {
    if platz.is_null() {
        return Err("Es fehlt die Nummer eines Musters.".into());
    }
    gemeint(stueck, offen, &json!({ "platz": platz }))
}

fn belegt(muster: &Value) -> bool {
    muster["notes"].as_array().is_some_and(|n| !n.is_empty())
}

/// `takte`: eine Zahl oder `{von, bis}`, ab 1.
fn takte_arg(args: &Value, takte: usize, nr: usize) -> Result<Option<(usize, usize)>, String> {
    let Some(roh) = args.get("takte").filter(|t| !t.is_null()) else {
        return Ok(None);
    };
    let zahl = |w: &Value| w.as_u64().and_then(|n| usize::try_from(n).ok());
    let (von, bis) = match roh {
        Value::Object(o) if o.keys().all(|k| k == "von" || k == "bis") => {
            let von = zahl(&roh["von"]);
            (von, o.get("bis").map_or(von, zahl))
        }
        _ => (zahl(roh), zahl(roh)),
    };
    match von.zip(bis) {
        Some((von, bis)) if von >= 1 && von <= bis && von <= takte => {
            Ok(Some((von, bis.min(takte))))
        }
        Some((von, bis)) if von >= 1 && von <= bis => Err(format!(
            "Takt {von} gibt es nicht: Muster {nr} hat {takte} Takte."
        )),
        _ => Err("takte ist eine Zahl oder {\"von\": 9, \"bis\": 12}, gezählt ab 1.".into()),
    }
}

/// Der Name eines Musters, wenn der Benutzer ihm einen gegeben hat; die Migration nennt namenlose „global 2“ oder
/// „deck:1 2“.
fn mustername(muster: &Value) -> Option<String> {
    let name = muster["name"].as_str()?.trim();
    let erzeugt = name.rsplit_once(' ').is_some_and(|(vorn, zahl)| {
        zahl.bytes().all(|b| b.is_ascii_digit())
            && (vorn == "global" || vorn.starts_with("deck:") || vorn.starts_with("library:"))
    });
    (!name.is_empty() && !erzeugt).then(|| bereinige(name, 40))
}

/// Welche Muster zu hören sind: eines oder die der Kette.
fn klingende(stueck: &Stueck, offen: &Offen) -> Vec<usize> {
    let Some(lauf) = &offen.lauf else {
        return Vec::new();
    };
    let nummer = |id: &str| {
        let stelle = stueck.muster.iter().position(|m| m["id"] == id);
        stelle.map(|i| i + 1)
    };
    let mut aus: Vec<usize> = match &lauf.muster {
        Some(id) => nummer(id).into_iter().collect(),
        None => {
            let kette = stueck.zustand["chain"].as_array().into_iter().flatten();
            kette
                .filter_map(|glied| nummer(glied["patternId"].as_str()?))
                .collect()
        }
    };
    aus.sort_unstable();
    aus.dedup();
    aus
}

/// Der Kopf jeder Antwort am Stück: welches Muster, welche Takte, und ob es gerade zu hören
/// ist.
fn kopf(stueck: &Stueck, offen: &Offen, g: &Gemeint, bereich: Bereich, gewaehlt: bool) -> Value {
    let mut muster = json!({"nr":g.nr,"id":g.id,"takte":stueck.takte(g.muster)});
    if let Some(name) = mustername(g.muster) {
        muster["name"] = json!(name);
    }
    let klingt = klingende(stueck, offen);
    let mut aus = json!({"quelle":"projekt","muster":muster,"takte":{"von":bereich.von,"bis":bereich.bis},
        "gewaehlt":gewaehlt,"klingt":klingt.contains(&g.nr)});
    if !klingt.is_empty() && !klingt.contains(&g.nr) {
        aus["klingtMuster"] = json!(klingt);
    }
    if let Some((von, bis)) = bereich.schritte_im_takt(stueck.schritte(g.muster)) {
        // Die Wahl liegt mitten in einem Takt: Geändert wird nur dort.
        aus["gewaehlteSchritte"] = json!({"vonSchritt":von,"bisSchritt":bis});
    }
    aus
}

impl Dienst {
    /// Die drei Werkzeuge des Sequenzers am offenen Stück. `Err`: Der Ruf gilt dem alten Raster.
    pub(crate) fn im_stueck(&self, name: &str, args: &Value) -> Result<Value, AmRaster> {
        let raster = |hinweis| {
            let mut ohne = args.clone();
            if let Some(felder) = ohne.as_object_mut() {
                felder.remove("titel");
            }
            Err((ohne, hinweis))
        };
        if name == "sequenzer_lesen" && args["bereich"] == "presets" {
            return raster(None);
        }
        let offen = match self.studio_ziel(args) {
            Ok(Ziel::Stueck(offen)) => *offen,
            Ok(Ziel::Raster(_))
                if name == "sequenzer_muster" && !self.rechte.hat(Recht::Spielen) =>
            {
                return Ok(self.recht_fehlt(name, Recht::Spielen, "am alten Raster"));
            }
            Ok(Ziel::Raster(hinweis)) => return raster(hinweis),
            Err(absage) => return Ok(absage),
        };
        Ok(match name {
            "sequenzer_lesen" => self.studio_lesen(&offen, args),
            "sequenzer_transport" => return self.studio_transport(&offen, args),
            _ if !self.rechte.hat(Recht::Bearbeiten) => {
                self.recht_fehlt(name, Recht::Bearbeiten, "im offenen Stück")
            }
            _ => self.studio_schreiben(offen, args, false),
        })
    }

    /// `musterLeeren` und `musterKopieren` von `ueberschreiben`. Am offenen Stück ist auch das ein Schritt, den Strg + Z
    /// zurücknimmt. `None`: Der Ruf gilt dem alten Raster.
    pub(crate) fn studio_ersetzen(&self, args: &Value) -> Option<Value> {
        let offen = match self.studio_ziel(args) {
            Ok(Ziel::Stueck(offen)) => *offen,
            Ok(Ziel::Raster(_)) => return None,
            Err(absage) => return Some(absage),
        };
        let leeren = args["aktion"] == "musterLeeren";
        let felder: &[&str] = if leeren {
            &["aktion", "projekt", "seqDeck", "platz"]
        } else {
            &["aktion", "projekt", "seqDeck", "von", "nach"]
        };
        let fehlt = felder.iter().skip(3).find(|feld| args[**feld].is_null());
        let geprueft = fremdes_feld("ueberschreiben", args, felder).and_then(|()| match fehlt {
            Some(feld) => Err(format!("Es fehlt {feld}: die Nummer eines Musters.")),
            None => Ok(()),
        });
        if let Err(satz) = geprueft {
            return Some(self.studio_absage(&offen, None, &satz, "ungueltig"));
        }
        let ruf = if leeren {
            json!({"leeren":true,"platz":args["platz"]})
        } else {
            json!({"kopieren":{"von":args["von"],"nach":args["nach"]}})
        };
        Some(self.studio_schreiben(offen, &ruf, true))
    }

    fn recht_fehlt(&self, name: &str, recht: Recht, wo: &str) -> Value {
        werkzeug_fehler(
            &format!(
                "Diese Sitzung darf nicht {}. {name} braucht das Recht {} {wo}; gegeben sind: {}. Der Mensch erteilt es beim \
                 Start des Adapters mit --rechte {}.",
                recht.wort(),
                recht.wort(),
                self.rechte.liste().join(", "),
                recht.wort()
            ),
            self.mit_kopf("", None, "recht_fehlt", json!({ "recht": recht.wort() })),
        )
    }

    pub(crate) fn studio_absage(
        &self,
        offen: &Offen,
        revision: Option<&str>,
        satz: &str,
        status: &str,
    ) -> Value {
        werkzeug_fehler(satz, self.kopf(&offen.projekt, revision, status))
    }

    fn studio_lesen(&self, offen: &Offen, args: &Value) -> Value {
        let nein = |satz: &str, revision: Option<&str>| {
            self.studio_absage(offen, revision, satz, "ungueltig")
        };
        if let Err(satz) = fremdes_feld("sequenzer_lesen", args, &LESEN) {
            return nein(&satz, None);
        }
        let genau = match args["bereich"].as_str() {
            None if args["bereich"].is_null() => false,
            Some("muster") => false,
            Some("detail") => true,
            _ => return nein("bereich ist muster, detail oder presets.", None),
        };
        let (dokument, revision) = match self.kanonisch(&offen.projekt) {
            Ok(beides) => beides,
            Err(absage) => return absage,
        };
        let gelesen = (|| {
            let stueck = Stueck::lies(&dokument, offen.deck.as_deref())?;
            let g = gemeint(&stueck, offen, args)?;
            let takte = stueck.takte(g.muster);
            let schritte = stueck.schritte(g.muster);
            let wahl = offen
                .takte
                .filter(|_| g.vor_ihm)
                .and_then(|w| stueck.wahl(g.muster, w));
            let (ganz, gewaehlt) = match takte_arg(args, takte, g.nr)? {
                Some((von, bis)) => (Bereich::takte(von, bis, schritte), false),
                None => (
                    wahl.unwrap_or(Bereich::takte(1, takte, schritte)),
                    wahl.is_some(),
                ),
            };
            let bereich = if ganz.bis - ganz.von < TAKTE_MAX {
                ganz
            } else {
                let bis = ganz.von + TAKTE_MAX - 1;
                Bereich {
                    bis,
                    ende: bis * JE_TAKT,
                    ..ganz
                }
            };
            let nur = match args.get("stimme").filter(|s| !s.is_null()) {
                None => None,
                Some(Value::String(wort)) => Some(stueck.spur(wort, g.muster)?),
                Some(zahl) => Some(stueck.spur(&zahl.to_string(), g.muster)?),
            };
            let mut aus = kopf(&stueck, offen, &g, bereich, gewaehlt);
            if bereich.bis < ganz.bis {
                aus["weitereTakte"] = json!({"von":bereich.bis + 1,"bis":ganz.bis});
            }
            let inhalt = if genau {
                let i = nur.ok_or("bereich detail braucht stimme: Name oder Nummer einer Spur.")?;
                let spur = &stueck.spuren[i];
                let (noten, alle) = stueck.genau(g.muster, spur, bereich, GENAU_MAX);
                let mut inhalt = Map::new();
                inhalt.insert(
                    "spur".into(),
                    json!({"nr":spur.nr,"id":spur.id,"name":bereinige(spur.name, 40)}),
                );
                if noten.len() < alle {
                    inhalt.insert("notenGesamt".into(), json!(alle));
                }
                inhalt.insert("noten".into(), json!(noten));
                inhalt
            } else {
                stueck.zeige(
                    g.muster,
                    bereich,
                    nur.map(|i| [i]).as_ref().map(|i| i.as_slice()),
                    offen.spur.as_deref(),
                )
            };
            for (feld, wert) in inhalt {
                aus[feld.as_str()] = wert;
            }
            if let Some(bpm) = mustertempo::von(stueck.zustand, g.muster).as_f64() {
                aus["bpm"] = json!(crate::zustand::runde(bpm, 2));
            }
            if mustertempo::traegt_eigenes(g.muster) {
                aus["eigenesTempo"] = json!(true);
            }
            let tonart = dokument.pointer("/extensions/tonart");
            if let Some((grund, leiter)) =
                tonart.and_then(|t| Some((t["grundton"].as_i64()?, t["leiter"].as_str()?)))
            {
                let name = tonname(grund.rem_euclid(12) + 12);
                let name = name.trim_end_matches(|c: char| c.is_ascii_digit());
                aus["tonart"] = json!(format!("{name} {}", bereinige(leiter, 20)));
            }
            let andere: Vec<usize> = stueck
                .muster
                .iter()
                .zip(1..)
                .filter(|(m, nr)| {
                    *nr != g.nr && m["notes"].as_array().is_some_and(|n| !n.is_empty())
                })
                .map(|(_, nr)| nr)
                .collect();
            if !andere.is_empty() {
                aus["weitereMuster"] = json!(andere);
            }
            Ok::<Value, String>(aus)
        })();
        match gelesen {
            Ok(aus) => self.werkzeug_ok(&offen.projekt, Some(&revision), "ok", aus),
            Err(satz) => nein(&satz, Some(&revision)),
        }
    }

    /// Ein PUT `format=bearbeitung`, dessen Schritt im Verlauf seines Fensters liegt.
    fn studio_tat(
        &self,
        offen: &Offen,
        revision: &str,
        rumpf: &Value,
    ) -> Result<Value, Option<Value>> {
        self.studio_put(offen, revision, "bearbeitung", rumpf)
    }

    /// Dasselbe in einem anderen Format: `kanonisch` trägt das ganze Dokument.
    fn studio_put(
        &self,
        offen: &Offen,
        revision: &str,
        format: &str,
        rumpf: &Value,
    ) -> Result<Value, Option<Value>> {
        let mut pfad = format!(
            "/projekt?name={}&format={format}&erwartet={}&sitzung={}",
            url_kodieren(&offen.projekt),
            url_kodieren(revision),
            self.sitzung
        );
        if let Some(fenster) = offen.fenster {
            pfad.push_str(&format!("&verlaufsfach={fenster}"));
        }
        let antwort = match self.motor.setze(&pfad, &rumpf.to_string()) {
            Ok(antwort) => antwort,
            Err(e) => return Err(Some(self.motor_fehler(&offen.projekt, &e))),
        };
        let inhalt = antwort.wert();
        match antwort.status {
            200 => Ok(inhalt),
            409 => Err(None),
            status => {
                let grund = inhalt["message"]
                    .as_str()
                    .map_or_else(|| antwort.rumpf.trim().to_string(), str::to_string);
                Err(Some(werkzeug_fehler(
                    &format!("Die Engine lehnt das ab: {grund} Geschrieben wurde nichts."),
                    self.mit_kopf(
                        &offen.projekt,
                        Some(revision),
                        "abgelehnt",
                        json!({ "httpStatus": status }),
                    ),
                )))
            }
        }
    }

    /// `ersetzen`: Ein ganzes belegtes Muster darf weichen.
    fn studio_schreiben(&self, offen: Offen, args: &Value, ersetzen: bool) -> Value {
        if let Err(satz) = fremdes_feld("sequenzer_muster", args, &SCHREIBEN) {
            return self.studio_absage(&offen, None, &satz, "ungueltig");
        }
        let taten: Vec<&str> = ["stimmen", "kopieren", "kette"]
            .into_iter()
            .filter(|feld| args.get(feld).is_some_and(|w| !w.is_null()))
            .collect();
        let tat = match taten.as_slice() {
            [tat] => tat,
            [] if args["leeren"] == true => "leeren",
            _ => {
                let satz = "Im Stück ist jeder Ruf ein Schritt: Nenne eines von stimmen, kopieren, kette oder leeren.";
                return self.studio_absage(&offen, None, satz, "ungueltig");
            }
        };
        let offen = match self.hand_frei(offen) {
            Ok(offen) => offen,
            Err(absage) => return absage,
        };
        let erwartet = text_von(args, "erwartet");
        for versuch in 0..2 {
            let (dokument, revision) = match self.kanonisch(&offen.projekt) {
                Ok(beides) => beides,
                Err(absage) => return absage,
            };
            if erwartet.as_ref().is_some_and(|e| *e != revision) {
                let satz = "Der Projektstand hat sich geändert; geschrieben wurde nichts. sequenzer_lesen zeigt, was jetzt gilt.";
                return self.studio_absage(&offen, Some(&revision), satz, "konflikt");
            }
            let stueck = match Stueck::lies(&dokument, offen.deck.as_deref()) {
                Ok(stueck) => stueck,
                Err(satz) => {
                    return self.studio_absage(&offen, Some(&revision), &satz, "nicht_gefunden");
                }
            };
            let ergebnis = match tat {
                "stimmen" => self.studio_noten(&offen, &stueck, &revision, args),
                "kette" => self.studio_kette(&offen, &stueck, &revision, args),
                _ => self.studio_ganzes_muster(&offen, &stueck, &revision, args, ersetzen),
            };
            match ergebnis {
                Ok(antwort) | Err(Some(antwort)) => return antwort,
                // Der Benutzer hat im selben Augenblick geschrieben: einmal neu lesen und auf seinem Stand
                // neu rechnen.
                Err(None) if versuch == 0 && erwartet.is_none() => {}
                Err(None) => break,
            }
        }
        let satz = "Am Stück wird gerade geschrieben, der Griff des Menschen geht vor. Geschrieben wurde nichts; gleich noch einmal.";
        self.studio_absage(&offen, None, satz, "konflikt")
    }

    fn studio_noten(
        &self,
        offen: &Offen,
        stueck: &Stueck,
        revision: &str,
        args: &Value,
    ) -> Result<Value, Option<Value>> {
        let nein = |satz: &str| {
            let satz = format!("{}. Geschrieben wurde nichts.", satz.trim_end_matches('.'));
            Some(self.studio_absage(offen, Some(revision), &satz, "ungueltig"))
        };
        let g = gemeint(stueck, offen, args).map_err(|e| nein(&e))?;
        if args["leeren"] == true && belegt(g.muster) {
            return Err(Some(self.platz_belegt(offen, revision, g.nr, NICHT_GANZ)));
        }
        let wuensche = wuensche(stueck, g.muster, args).map_err(|e| nein(&e))?;
        let takte = stueck.takte(g.muster);
        let schritte = stueck.schritte(g.muster);
        let wahl = offen
            .takte
            .filter(|_| g.vor_ihm)
            .and_then(|w| stueck.wahl(g.muster, w));
        let genannt = takte_arg(args, takte, g.nr).map_err(|e| nein(&e))?;
        let gewaehlt = genannt.is_none() && wahl.is_some();
        let bereich = match (genannt, wahl) {
            (Some((von, bis)), _) => Bereich::takte(von, bis, schritte),
            (None, Some(wahl)) => wahl,
            // Ohne Wahl so viele Takte ab dem ersten, wie der Ruf beschreibt.
            (None, None) => {
                let lang = wuensche.iter().map(Wunsch::takte).max().unwrap_or(1);
                if lang > takte {
                    return Err(nein(&format!(
                        "Der Ruf beschreibt {lang} Takte, Muster {} hat {takte}",
                        g.nr
                    )));
                }
                Bereich::takte(1, lang, schritte)
            }
        };
        if bereich.bis - bereich.von >= TAKTE_MAX {
            return Err(nein(&format!(
                "Ein Ruf schreibt höchstens {TAKTE_MAX} Takte"
            )));
        }
        let nur: Vec<usize> = wuensche.iter().map(|w| w.spur).collect();
        let plan = stueck.plane(g.muster, bereich, &wuensche, || {
            format!("note:{}-{}", self.sitzungs_id, self.naechste_nummer())
        });
        let aenderung = match plan {
            Ok(aenderung) => aenderung,
            Err(Absage::Ungueltig(satz)) => return Err(nein(&satz)),
            Err(Absage::Feiner(stellen)) => {
                return Err(Some(self.zu_grob(offen, revision, &stellen)));
            }
        };
        let mut aus = kopf(stueck, offen, &g, bereich, gewaehlt);
        let zeige = |aus: &mut Value, muster: &Value| {
            for (feld, wert) in stueck.zeige(muster, bereich, Some(&nur), None) {
                aus[feld.as_str()] = wert;
            }
        };
        if aenderung.leer() {
            aus["geaendert"] = json!(false);
            aus["hinweis"] = json!(SCHON_SO);
            zeige(&mut aus, g.muster);
            return Ok(self.werkzeug_ok(&offen.projekt, Some(revision), "unveraendert", aus));
        }
        let Aenderung { weg, setzen } = &aenderung;
        let mut rumpf = json!({"tat":"notenAendern","ziel":{"muster":g.id},"geltung":"quelle","weg":weg,"setzen":setzen});
        if let Some(titel) = text_von(args, "titel") {
            rumpf["titel"] = json!(bereinige(&titel, TITEL_MAX));
        }
        let inhalt = self.studio_tat(offen, revision, &rumpf)?;
        aus["geaendert"] = json!(true);
        aus["notenNeu"] = json!(setzen.len());
        aus["notenWeg"] = json!(weg.len());
        zeige(&mut aus, &aenderung.auf(g.muster));
        Ok(self.studio_quittung(offen, &inhalt, aus))
    }

    /// Die Antwort nach einem Schreiben: wie der Schritt heißt und wer ihn zurücknimmt.
    fn studio_quittung(&self, offen: &Offen, inhalt: &Value, mut aus: Value) -> Value {
        let projekt = inhalt["projekt"].as_str().unwrap_or(&offen.projekt);
        let revision = inhalt["revision"].as_str();
        let gemerkt = inhalt["bearbeitung"] == "gemerkt";
        if inhalt["geaendert"] == false
            || (inhalt["bearbeitung"] == "nichts" && inhalt["schritt"].is_null())
        {
            aus["geaendert"] = json!(false);
            aus["hinweis"] = json!(SCHON_SO);
            return self.werkzeug_ok(projekt, revision, "unveraendert", aus);
        }
        // Wo die Quittung keinen Satz trägt (ein ganzes Dokument), nennt ihn die Marke.
        let satz = inhalt["schritt"].as_str().or(inhalt["marke"].as_str());
        aus["schritt"] = json!(satz.map(|satz| satz.strip_prefix(AGENT).unwrap_or(satz)));
        let original = inhalt.get("varianteVon").filter(|v| v.is_string());
        // Ein Auftrag aus mehreren Schritten nennt keine Marke.
        let bei_ihm = inhalt["marke"]
            .as_str()
            .is_none_or(|m| m.starts_with(AGENT));
        let im_fenster = gemerkt && original.is_none() && offen.fenster.is_some() && bei_ihm;
        aus["strgZ"] = json!(im_fenster);
        let hinweis = if let Some(original) = original {
            aus["varianteVon"] = original.clone();
            "Das Stück ist geschützt: Die Änderung liegt in einer Variante, im Studio ist weiter das Original offen."
        } else if !gemerkt {
            "Geschrieben, aber kein Schritt: Weder Strg + Z noch rueckgaengig nimmt das zurück."
        } else if !im_fenster {
            "Das Stück ist in keinem Fenster offen: Zurück nimmt diesen Schritt nur rueckgaengig."
        } else if offen.lauf.as_ref().is_some_and(|l| !l.folgt) {
            "Die Wiedergabe folgt dem Stück gerade nicht: Zu hören ist das nach dem nächsten Start (sequenzer_transport)."
        } else {
            return self.werkzeug_ok(projekt, revision, "geschrieben", aus);
        };
        aus["hinweis"] = json!(hinweis);
        self.werkzeug_ok(projekt, revision, "geschrieben", aus)
    }

    /// Die Absage, wenn eine Zeile Feineres überschriebe: wo, warum, und die zwei Wege weiter.
    fn zu_grob(&self, offen: &Offen, revision: &str, stellen: &[Value]) -> Value {
        let wo: Vec<String> = stellen
            .iter()
            .take(4)
            .map(|s| {
                format!(
                    "Spur {} {}, Takt {}, Schritt {}: {}",
                    s["spur"],
                    s["name"].as_str().unwrap_or_default(),
                    s["takt"],
                    s["schritt"],
                    s["grund"].as_str().unwrap_or_default()
                )
            })
            .collect();
        let mehr = stellen.len().saturating_sub(wo.len());
        werkzeug_fehler(
            &format!(
                "Hier steht mehr, als eine Zeile sagen kann ({}{}). Geschrieben wurde nichts. Mit # an diesen Schritten bleibt es \
                 stehen; genau ändert es sequenzer_noten (Kennungen: sequenzer_lesen mit bereich detail); leeren: true an der \
                 Spur ersetzt dort alles.",
                wo.join("; "),
                if mehr > 0 {
                    format!(" und {mehr} weitere")
                } else {
                    String::new()
                }
            ),
            self.mit_kopf(
                &offen.projekt,
                Some(revision),
                "feiner_als_zeile",
                json!({ "stellen": stellen }),
            ),
        )
    }

    fn platz_belegt(&self, offen: &Offen, revision: &str, nr: usize, satz: &str) -> Value {
        werkzeug_fehler(
            &format!("Muster {nr} ist belegt. {satz} Geschrieben wurde nichts."),
            self.mit_kopf(
                &offen.projekt,
                Some(revision),
                "platz_belegt",
                json!({ "platz": nr }),
            ),
        )
    }

    /// Ein ganzes Muster leeren oder auf ein anderes kopieren.
    fn studio_ganzes_muster(
        &self,
        offen: &Offen,
        stueck: &Stueck,
        revision: &str,
        args: &Value,
        ersetzen: bool,
    ) -> Result<Value, Option<Value>> {
        let nein = |satz: &str| Some(self.studio_absage(offen, Some(revision), satz, "ungueltig"));
        let Some(kopieren) = args.get("kopieren").filter(|k| !k.is_null()) else {
            let g = gemeint(stueck, offen, args).map_err(|e| nein(&e))?;
            let mut aus = json!({"quelle":"projekt","muster":{"nr":g.nr,"id":g.id}});
            if !belegt(g.muster) {
                aus["geaendert"] = json!(false);
                aus["hinweis"] = json!("Es war schon leer.");
                return Ok(self.werkzeug_ok(&offen.projekt, Some(revision), "unveraendert", aus));
            }
            if !ersetzen {
                return Err(Some(self.platz_belegt(offen, revision, g.nr, NICHT_GANZ)));
            }
            let noten = g.muster["notes"].as_array().into_iter().flatten();
            let weg: Vec<&Value> = noten.map(|note| &note["id"]).collect();
            let rumpf = json!({"tat":"notenAendern","ziel":{"muster":g.id},"geltung":"quelle","weg":weg,"setzen":[],
                "titel":format!("Muster {} geleert", g.nr)});
            let inhalt = self.studio_tat(offen, revision, &rumpf)?;
            aus["geaendert"] = json!(true);
            aus["notenWeg"] = json!(weg.len());
            return Ok(self.studio_quittung(offen, &inhalt, aus));
        };
        let von = am_platz(stueck, offen, &kopieren["von"]).map_err(|e| nein(&e))?;
        let nach = am_platz(stueck, offen, &kopieren["nach"]).map_err(|e| nein(&e))?;
        if von.nr == nach.nr {
            return Err(nein(
                "kopieren: Ein Muster auf sich selbst kopiert bleibt dasselbe.",
            ));
        }
        if belegt(nach.muster) && !ersetzen {
            return Err(Some(self.platz_belegt(
                offen,
                revision,
                nach.nr,
                NUR_AUF_LEERES,
            )));
        }
        let titel = text_von(args, "titel")
            .unwrap_or_else(|| format!("Muster {} auf {} kopiert", von.nr, nach.nr));
        let rumpf = json!({"tat":"projektTransaktion","titel":bereinige(&titel, TITEL_MAX),"trocken":false,
            "operationen":[{"aktion":"musterKopieren","quelle":von.id,"ziel":nach.id,"modus":"vollstaendig"}]});
        let inhalt = self.studio_tat(offen, revision, &rumpf)?;
        let aus = json!({"quelle":"projekt","geaendert":true,"von":von.nr,"nach":nach.nr});
        Ok(self.studio_quittung(offen, &inhalt, aus))
    }

    /// Die Reihenfolge der Muster (`ketteSetzen`). Was ein Glied schon trägt (Name, Pausen, Fahrten), behält es; eine leere
    /// Liste schaltet die Kette nur aus.
    fn studio_kette(
        &self,
        offen: &Offen,
        stueck: &Stueck,
        revision: &str,
        args: &Value,
    ) -> Result<Value, Option<Value>> {
        let nein = |satz: &str| Some(self.studio_absage(offen, Some(revision), satz, "ungueltig"));
        let Some(liste) = args["kette"].as_array() else {
            return Err(nein("kette ist eine Liste von {platz, wiederholungen}."));
        };
        let mut bisher: Vec<Option<&Value>> = stueck.zustand["chain"]
            .as_array()
            .into_iter()
            .flatten()
            .map(Some)
            .collect();
        let mut glieder = Vec::new();
        for (glied, nr) in liste.iter().zip(1..) {
            let g = am_platz(stueck, offen, &glied["platz"])
                .map_err(|e| nein(&format!("Glied {nr}: {e}")))?;
            let mal = match &glied["wiederholungen"] {
                Value::Null => 1,
                mal => mal.as_u64().ok_or_else(|| {
                    nein(&format!("Glied {nr}: wiederholungen {mal} ist keine Zahl."))
                })?,
            };
            if mal == 0 {
                continue;
            }
            // Das erste noch nicht vergebene Glied desselben Musters gibt mit, was an ihm hängt.
            let alt = bisher
                .iter_mut()
                .find(|b| b.is_some_and(|b| b["patternId"] == g.id))
                .and_then(Option::take);
            let mut neu = alt.cloned().unwrap_or_else(|| json!({}));
            neu["patternId"] = json!(g.id);
            neu["repeats"] = json!(mal);
            glieder.push(neu);
        }
        let an = !glieder.is_empty();
        if !an {
            glieder = bisher.into_iter().flatten().cloned().collect();
        }
        let rumpf = json!({"tat":"ketteSetzen","seqDeck":offen.deck,"glieder":glieder,"an":an});
        let inhalt = self.studio_tat(offen, revision, &rumpf)?;
        let aus =
            json!({"quelle":"projekt","geaendert":true,"kette":{"an":an,"glieder":glieder.len()}});
        Ok(self.studio_quittung(offen, &inhalt, aus))
    }

    /// Start, Stopp und Tempo des offenen Stücks. Wohin der Sequenzer klingt (`ziel`), geht weiter an ihn selbst.
    fn studio_transport(&self, offen: &Offen, args: &Value) -> Result<Value, AmRaster> {
        let genannt: Vec<&str> = ["laeuft", "bpm", "angleichenAn", "ziel"]
            .into_iter()
            .filter(|feld| !args[*feld].is_null())
            .collect();
        let nein = |satz: String| {
            let satz = format!("Im Studio ist {:?} offen: {satz}", offen.projekt);
            Ok(self.studio_absage(offen, None, &satz, "ungueltig"))
        };
        match genannt.as_slice() {
            [] | ["ziel"] => {
                let mut ohne = args.clone();
                if let Some(felder) = ohne.as_object_mut() {
                    felder.remove("projekt");
                }
                return Err((ohne, None));
            }
            ["angleichenAn"] => {
                return nein(
                    "Seine Noten folgen angleichenAn nicht. Stell sein Tempo mit bpm; seqDeck raster meint das alte Raster. \
                     Gesendet wurde nichts."
                        .into(),
                );
            }
            [_] => {}
            _ => {
                return nein(format!(
                    "laeuft startet und hält dieses Stück, bpm stellt sein Tempo, und jedes gehört in einen eigenen Ruf \
                     (genannt sind {}). Gesendet wurde nichts.",
                    genannt.join(", ")
                ));
            }
        }
        if let Err(satz) = fremdes_feld("sequenzer_transport", args, &TRANSPORT) {
            return Ok(self.studio_absage(offen, None, &satz, "ungueltig"));
        }
        if genannt == ["bpm"] {
            return Ok(self.studio_tempo(offen, args));
        }
        let Some(laeuft) = args["laeuft"].as_bool() else {
            return Err((args.clone(), None));
        };
        let mut wunsch = json!({"aktion":"stopp"});
        let mut kette = false;
        if let Some(deck) = &offen.deck {
            wunsch["seqDeck"] = json!(deck);
        }
        if laeuft {
            if offen.lauf.is_some() {
                let aus = json!({"quelle":"projekt","laeuft":true,"hinweis":"Es läuft schon; gesendet wurde nichts."});
                return Ok(self.werkzeug_ok(&offen.projekt, None, "ok", aus));
            }
            let (dokument, revision) = match self.kanonisch(&offen.projekt) {
                Ok(beides) => beides,
                Err(absage) => return Ok(absage),
            };
            let stueck = match Stueck::lies(&dokument, offen.deck.as_deref()) {
                Ok(stueck) => stueck,
                Err(satz) => {
                    return Ok(self.studio_absage(offen, Some(&revision), &satz, "nicht_gefunden"));
                }
            };
            wunsch["aktion"] = json!("aktivieren");
            wunsch["projekt"] = json!(offen.projekt);
            wunsch["starten"] = json!(true);
            // Sofort, und die Wiedergabe folgt jedem Schreiben.
            wunsch["aufTakt"] = json!(0);
            // Mit Kette spielt das Stück, ohne sie das Muster, das der Benutzer sieht.
            kette = stueck.zustand["chainEnabled"] == true;
            if !kette && let Some(muster) = &offen.muster {
                wunsch["muster"] = json!(muster);
            }
        }
        let antwort = self.sequenzer_projekt(&wunsch);
        if antwort["isError"] == true {
            return Ok(antwort);
        }
        // Was `aktivieren` über den gespeicherten Klang rät, gilt hier nicht: Im Studio klingt das Stück, wie der Benutzer es
        // gestellt hat, und ein Klangladen nähme ihm, was er gerade live verändert.
        let inhalt = &antwort["structuredContent"];
        let mut aus = json!({"quelle":"projekt","laeuft":false});
        if laeuft {
            aus["laeuft"] = inhalt["zeitlinie"]["spielend"].clone();
            aus["kette"] = json!(kette);
            let hinweise = &inhalt["zeitlinie"]["hinweise"];
            if hinweise.as_array().is_some_and(|h| !h.is_empty()) {
                aus["hinweise"] = hinweise.clone();
            }
        }
        Ok(self.werkzeug_ok(&offen.projekt, inhalt["revision"].as_str(), "ok", aus))
    }

    /// Das Tempo des Stücks als ein Schritt. Danach bekommt es auch der laufende Sequenzer: Die Noten plant die Engine nach dem
    /// Schreiben selbst neu, Echo, Pumpen und Geräte im Takt hören auf ihn. So macht es auch das Tempofeld des Studios: Trägt
    /// das Muster, das er sieht, ein eigenes Tempo, gilt die Zahl ihm, und klingt gerade ein anderes, behält die Musik ihres.
    fn studio_tempo(&self, offen: &Offen, args: &Value) -> Value {
        if !self.rechte.hat(Recht::Bearbeiten) {
            let wo = "für das Tempo des offenen Stücks";
            return self.recht_fehlt("sequenzer_transport", Recht::Bearbeiten, wo);
        }
        let gueltig = |bpm: &f64| (BPM_MIN..=BPM_MAX).contains(bpm);
        let Some(bpm) = args["bpm"].as_f64().filter(gueltig) else {
            let satz =
                format!("bpm ist eine Zahl von {BPM_MIN} bis {BPM_MAX}. Geschrieben wurde nichts.");
            return self.studio_absage(offen, None, &satz, "ungueltig");
        };
        let offen = match self.hand_frei(offen.clone()) {
            Ok(offen) => offen,
            Err(absage) => return absage,
        };
        for _ in 0..2 {
            let (mut dokument, revision) = match self.kanonisch(&offen.projekt) {
                Ok(beides) => beides,
                Err(absage) => return absage,
            };
            let deck = offen.deck.as_deref();
            let ziel = mustertempo::ziel(&dokument, offen.muster.as_deref());
            let zu_hoeren = klingendes_ziel(&mut dokument, &offen).is_none_or(|k| k == ziel);
            let Some(ort) = mustertempo::stelle(&mut dokument, deck, ziel.as_deref()) else {
                let satz = "Das Stück hat hier keinen Sequenzer.";
                return self.studio_absage(&offen, Some(&revision), satz, "nicht_gefunden");
            };
            let vorher = ort.as_f64();
            let mut aus = json!({"quelle":"projekt","bpm":bpm,"vorher":vorher});
            if ziel.is_some() {
                aus["eigenesTempo"] = json!(true);
            }
            let inhalt = if vorher == Some(bpm) {
                json!({"revision":revision,"geaendert":false})
            } else {
                *ort = json!(bpm);
                if deck.is_none() && ziel.is_none() {
                    fundament_stellen(&mut dokument, bpm);
                }
                if let Some(nummer) = dokument["editRevision"].as_u64() {
                    dokument["editRevision"] = json!(nummer.saturating_add(1));
                }
                match self.studio_put(&offen, &revision, "kanonisch", &dokument) {
                    Ok(inhalt) => inhalt,
                    Err(Some(absage)) => return absage,
                    // Der Benutzer hat im selben Augenblick geschrieben.
                    Err(None) => continue,
                }
            };
            let mut felder = json!({ "bpm": bpm });
            if let Some(deck) = &offen.deck {
                felder["seqDeck"] = json!(deck);
            }
            aus["live"] = json!(zu_hoeren && self.beat_sende("seqBpm", felder).is_ok());
            if !zu_hoeren {
                aus["hinweis"] = json!(KLINGT_GERADE_NICHT);
            }
            aus["geaendert"] = json!(true);
            return self.studio_quittung(&offen, &inhalt, aus);
        }
        let satz = "Am Stück wird gerade geschrieben, der Griff des Menschen geht vor. Geschrieben wurde nichts; gleich noch einmal.";
        self.studio_absage(&offen, None, satz, "konflikt")
    }
}

/// Wem das Tempo dessen gehört, was gerade klingt (`mustertempo::ziel`). `None`: Es klingt nichts.
fn klingendes_ziel(dokument: &mut Value, offen: &Offen) -> Option<Option<String>> {
    let lauf = offen.lauf.as_ref()?;
    let erstes = |zustand: &Value| {
        let kette = zustand["chain"].as_array()?;
        let glied = kette.iter().find(|glied| glied["repeats"] != 0)?;
        Some(glied["patternId"].as_str()?.to_string())
    };
    let id = match &lauf.muster {
        Some(id) => Some(id.clone()),
        None => state_mut(dokument, offen.deck.as_deref()).and_then(|z| erstes(z)),
    };
    Some(mustertempo::ziel(dokument, id.as_deref()))
}

/// Hat der Benutzer selbst an der Tonfahrt gedreht, bleibt sein Wert. Wie `fundamentStellen` in `ui/js/klangprobe.js`: im
/// Grundklang und in jedem Muster mit eigenem Klang, das noch denselben Wert trägt.
fn fundament_stellen(dokument: &mut Value, bpm: f64) {
    let fundament = dokument.pointer("/extensions/fundament").cloned();
    let fundament = fundament.unwrap_or_default();
    let (Some(kick), Some(alt)) = (fundament["kick"].as_str(), fundament["fahrtMs"].as_f64())
    else {
        return;
    };
    let neu = (FUNDAMENT_MS + bpm - FUNDAMENT_BPM).round().min(300.0);
    let mut spuren = dokument["tracks"].as_array().into_iter().flatten();
    let Some(spur) = spuren.position(|spur| spur["id"] == kick) else {
        return;
    };
    let im_grundklang = format!("/tracks/{spur}/content/instrument/parameters/{TONFAHRT}");
    let steht = dokument.pointer(&im_grundklang).and_then(Value::as_f64);
    if steht != Some(alt) && steht != Some(neu) {
        return;
    }
    let stellen = |ort: &mut Value| {
        if ort.as_f64() == Some(alt) {
            *ort = json!(neu);
        }
    };
    if let Some(ort) = dokument.pointer_mut(&im_grundklang) {
        stellen(ort);
    }
    let muster = dokument.pointer_mut("/extensions/musterKlang/muster");
    let muster = muster.and_then(Value::as_object_mut).into_iter().flatten();
    for (_, klang) in muster {
        let geraete = klang.get_mut("geraete").and_then(Value::as_object_mut);
        for (_, geraet) in geraete.into_iter().flatten() {
            let werte = geraet
                .get_mut("spuren")
                .and_then(|spuren| spuren.get_mut(kick))
                .and_then(|spur| spur.get_mut("werte"));
            if let Some(ort) = werte.and_then(|werte| werte.get_mut(TONFAHRT)) {
                stellen(ort);
            }
        }
    }
    if let Some(ort) = dokument.pointer_mut("/extensions/fundament/fahrtMs") {
        *ort = json!(neu);
    }
}

fn wuensche(stueck: &Stueck, muster: &Value, args: &Value) -> Result<Vec<Wunsch>, String> {
    let stimmen = args["stimmen"]
        .as_object()
        .filter(|s| !s.is_empty())
        .ok_or("stimmen ist ein Objekt: Schlüssel die Spur (Name oder Nummer), Wert ihre Zeile")?;
    let laengen = args.get("laengen").filter(|l| !l.is_null());
    let mut aus: Vec<Wunsch> = Vec::new();
    for (wort, roh) in stimmen {
        let spur = stueck.spur(wort, muster)?;
        if aus.iter().any(|w| w.spur == spur) {
            return Err(format!("Die Spur {wort:?} steht zweimal in stimmen"));
        }
        aus.push(Wunsch::lies(spur, roh, laengen).map_err(|e| format!("Spur {wort}: {e}"))?);
    }
    aus.sort_by_key(|w| w.spur);
    Ok(aus)
}

#[cfg(test)]
#[path = "studio_werkzeug_tests.rs"]
mod tests;
