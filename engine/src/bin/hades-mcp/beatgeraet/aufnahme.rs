//! `beatgeraet aufnahme`: die Aufnahme von Kokytos laden, zuschneiden, teilen und herausnehmen.
//!
//! Alles zusammen ist eine Tat `geraetMaterial` und damit ein Rückgängig-Schritt; die Engine lädt eine geänderte
//! Aufnahme selbst nach. Sekunden zählen hier immer ab dem Anfang der Datei, wie `einsaetze` und `datei_untersuchen` sie
//! nennen; die Engine rechnet in Frames.

use serde_json::{Value, json};

use super::{liste, spur, tonname};
use crate::{Dienst, text_von, werkzeug_fehler};

const TAT: &str = "geraetMaterial";
/// Die Klangart, die eine Aufnahme liest.
const KLANG: &str = "slicepoly";
/// Felder der Spur, die zur Aufnahme gehören und keine Regler sind.
const FELDER: [&str; 2] = ["sampleAusschnitt", "schnipsel"];
const SCHNIPSEL_MAX: u64 = 64;
/// C2: die Taste des ersten Schnipsels.
const ERSTE_TASTE: i64 = 36;
/// Ein Schnipsel beginnt so viele Sekunden vor seinem Schlag (`VORLAUF_S` in `projekt/geraete/material.rs`). Gezeigt wird
/// der Schlag und nicht die Grenze: Dieselbe Liste zurückgeschrieben ergibt dieselben Grenzen.
const VORLAUF_S: f64 = 0.0015;

/// Eine geladene Aufnahme mit ihrem Fenster, in Frames der Datei.
#[derive(Debug, Clone, PartialEq)]
struct Aufnahme {
    pfad: String,
    name: Value,
    rate: f64,
    frames: f64,
    anfang: f64,
    laenge: f64,
    grenzen: Vec<f64>,
}

impl Aufnahme {
    fn aus(
        pfad: &Value,
        name: &Value,
        rate: &Value,
        frames: &Value,
        ausschnitt: &Value,
        schnipsel: &Value,
    ) -> Option<Self> {
        let frames = frames.as_f64()?;
        let anfang = ausschnitt["anfang"].as_f64().unwrap_or(0.0);
        let grenzen: Vec<f64> = schnipsel
            .as_array()
            .into_iter()
            .flatten()
            .filter_map(Value::as_f64)
            .collect();
        Some(Self {
            pfad: pfad.as_str().filter(|p| !p.is_empty())?.to_owned(),
            name: name.clone(),
            rate: rate.as_f64().filter(|r| *r > 0.0)?,
            frames,
            anfang,
            laenge: ausschnitt["laenge"].as_f64().unwrap_or(frames - anfang),
            grenzen: if grenzen.is_empty() {
                vec![0.0]
            } else {
                grenzen
            },
        })
    }

    fn der_spur(dokument: &Value, track: &Value) -> Option<Self> {
        let instrument = track.pointer("/content/instrument")?;
        let id = instrument["sampleSourceId"].as_str()?;
        let quelle = dokument["sources"]
            .as_array()?
            .iter()
            .find(|q| q["id"] == id)?;
        let werte = &instrument["parameters"];
        Self::aus(
            &quelle["location"],
            &quelle["name"],
            &quelle["format"]["sampleRate"],
            &quelle["format"]["frames"],
            &werte[FELDER[0]],
            &werte[FELDER[1]],
        )
    }

    fn bild(&self) -> Value {
        let s = |frames: f64| (frames / self.rate * 1e5).round() / 1e5;
        let schlaege: Vec<f64> = self.grenzen[1..]
            .iter()
            .map(|g| s(self.anfang + g + VORLAUF_S * self.rate))
            .collect();
        let letzte = ERSTE_TASTE + i64::try_from(self.grenzen.len()).unwrap_or(1) - 1;
        json!({
            "pfad": self.pfad, "name": self.name, "dateiS": s(self.frames),
            "vonS": s(self.anfang), "bisS": s(self.anfang + self.laenge),
            "schnipsel": self.grenzen.len(), "schlaegeS": schlaege,
            "tasten": format!("Schnipsel 1 liegt auf {} ({ERSTE_TASTE}), der letzte auf {} ({letzte})",
                tonname(ERSTE_TASTE), tonname(letzte)),
        })
    }
}

/// `material` aus der Quittung der Engine, in den Worten des Werkzeugs; ohne Aufnahme `null`.
pub(super) fn aus_quittung(material: &Value) -> Value {
    let q = &material["quelle"];
    Aufnahme::aus(
        &q["pfad"],
        &q["name"],
        &q["rate"],
        &q["frames"],
        &material["ausschnitt"],
        &material["schnipsel"],
    )
    .map_or(Value::Null, |a| a.bild())
}

/// Ergänzt die Rolle in `lesen`: Die Aufnahme steht für sich, unter `werte` bleiben nur Regler.
pub(super) fn ergaenze_rolle(rolle: &mut Value, dokument: &Value, track: &Value) {
    if track.pointer("/content/instrument/name") != Some(&json!(KLANG)) {
        return;
    }
    if let Some(werte) = rolle["werte"].as_object_mut() {
        for feld in FELDER {
            werte.remove(feld);
        }
    }
    rolle["aufnahme"] =
        Aufnahme::der_spur(dokument, track).map_or(Value::Null, |a: Aufnahme| a.bild());
}

#[derive(Debug, PartialEq)]
enum Teilung {
    /// Keine genannt: Die vorhandenen Grenzen bleiben an ihrer Stelle.
    Bleibt,
    Teile(u64),
    Finden(Option<f64>),
    Schlaege(Vec<f64>),
}

#[derive(Debug)]
struct Wunsch {
    pfad: Option<String>,
    von: Option<f64>,
    bis: Option<f64>,
    teilung: Teilung,
}

const WUNSCHFELDER: [&str; 6] = [
    "pfad",
    "vonS",
    "bisS",
    "teile",
    "empfindlichkeit",
    "schlaegeS",
];

fn sekunde(wert: &Value, feld: &str) -> Result<f64, String> {
    wert.as_f64()
        .filter(|s| s.is_finite() && *s >= 0.0)
        .ok_or_else(|| format!("{feld} zählt Sekunden ab dem Anfang der Datei"))
}

impl Wunsch {
    fn lesen(args: &Value) -> Result<Self, String> {
        let da = |feld: &str| args.get(feld).filter(|w| !w.is_null());
        if WUNSCHFELDER.iter().all(|f| da(f).is_none()) {
            return Err(format!(
                "aufnahme braucht {} oder leeren",
                WUNSCHFELDER.join(", ")
            ));
        }
        let pfad = text_von(args, "pfad");
        let zeit = |feld: &str| da(feld).map(|w| sekunde(w, feld)).transpose();
        let (von, bis) = (zeit("vonS")?, zeit("bisS")?);
        let teile = da("teile")
            .map(|w| {
                w.as_u64()
                    .filter(|n| (1..=SCHNIPSEL_MAX).contains(n))
                    .ok_or_else(|| format!("teile ist eine ganze Zahl von 1 bis {SCHNIPSEL_MAX}"))
            })
            .transpose()?;
        let empfindlichkeit = da("empfindlichkeit")
            .map(|w| {
                w.as_f64()
                    .filter(|e| (0.0..=1.0).contains(e))
                    .ok_or("empfindlichkeit liegt zwischen 0 und 1")
            })
            .transpose()?;
        let schlaege = da("schlaegeS")
            .map(|w| {
                let l = w
                    .as_array()
                    .ok_or("schlaegeS ist eine Liste von Sekunden")?;
                l.iter().map(|s| sekunde(s, "schlaegeS")).collect()
            })
            .transpose()
            .map_err(|satz: String| satz)?;
        let teilung = match (teile, empfindlichkeit, schlaege) {
            // Eine neue Aufnahme teilt sich von selbst an ihren Silben und Schlägen.
            (None, None, None) if pfad.is_some() => Teilung::Finden(None),
            (None, None, None) => Teilung::Bleibt,
            (Some(n), None, None) => Teilung::Teile(n),
            (None, Some(e), None) => Teilung::Finden(Some(e)),
            (None, None, Some(l)) => Teilung::Schlaege(l),
            _ => {
                return Err(
                    "aufnahme nimmt nur eines von teile, empfindlichkeit und schlaegeS".into(),
                );
            }
        };
        Ok(Self {
            pfad,
            von,
            bis,
            teilung,
        })
    }
}

impl Dienst {
    pub(super) fn beatgeraet_aufnahme(
        &self,
        projekt: &str,
        erwartet: &str,
        geraet: &str,
        args: &Value,
    ) -> Value {
        let absage = |satz: &str, status: &str| {
            werkzeug_fehler(
                &format!("{satz}; geschrieben wurde nichts"),
                self.kopf(projekt, None, status),
            )
        };
        if args["leeren"] == true {
            if let Some(feld) = WUNSCHFELDER
                .iter()
                .find(|f| args.get(**f).is_some_and(|w| !w.is_null()))
            {
                return absage(
                    &format!("leeren nimmt die Aufnahme heraus und geht nicht mit {feld} zusammen"),
                    "ungueltig",
                );
            }
            let rumpf = json!({"tat":TAT,"geraet":geraet,"quelle":null});
            return self.geraet_tat(projekt, erwartet, &rumpf, None);
        }
        let wunsch = match Wunsch::lesen(args) {
            Ok(w) => w,
            Err(satz) => return absage(&satz, "ungueltig"),
        };
        // Ohne neue Datei gelten Datei und Fenster, die im Projekt stehen.
        let alt = if wunsch.pfad.is_some() {
            None
        } else {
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
            let Some(eintrag) = liste(&dokument).iter().find(|g| g["id"] == geraet) else {
                return absage(
                    &format!("Das Gerät {geraet} gibt es im Projekt nicht"),
                    "nicht_gefunden",
                );
            };
            let geladen = eintrag["rollen"]
                .as_array()
                .into_iter()
                .flatten()
                .filter_map(|r| spur(&dokument, r["spur"].as_str()?))
                .find_map(|t| Aufnahme::der_spur(&dokument, t));
            match geladen {
                Some(a) => Some(a),
                None => {
                    return absage(
                        "Das Gerät hat keine Aufnahme; nenne pfad aus bibliothek_suchen oder aufnahmen_finden",
                        "nicht_gefunden",
                    );
                }
            }
        };
        let Some(pfad) = wunsch
            .pfad
            .clone()
            .or_else(|| alt.as_ref().map(|a| a.pfad.clone()))
        else {
            return absage("aufnahme braucht pfad", "ungueltig");
        };
        let fenster_neu = wunsch.von.is_some() || wunsch.bis.is_some();
        let von = wunsch
            .von
            .or_else(|| alt.as_ref().map(|a| a.anfang / a.rate))
            .unwrap_or(0.0);
        let bis = wunsch
            .bis
            .or_else(|| alt.as_ref().map(|a| (a.anfang + a.laenge) / a.rate));
        if bis.is_some_and(|b| b <= von) {
            return absage(
                "Das Fenster ist leer: bisS muss hinter vonS liegen",
                "ungueltig",
            );
        }

        // Die Engine findet Silben und Schläge und nennt dabei die Abtastrate der Datei.
        let mut rate = alt.as_ref().map(|a| a.rate);
        let mut gefunden = None;
        if matches!(wunsch.teilung, Teilung::Finden(_)) || (fenster_neu && rate.is_none()) {
            let mut zusatz = String::new();
            if let Teilung::Finden(Some(e)) = wunsch.teilung {
                zusatz.push_str(&format!("&empfindlichkeit={e}"));
            }
            if alt.is_some() || fenster_neu {
                zusatz.push_str(&format!("&von_s={von}"));
                if let Some(b) = bis {
                    zusatz.push_str(&format!("&bis_s={b}"));
                }
            }
            let antwort = match self.slices_holen(&pfad, &zusatz) {
                Ok(a) => a,
                Err(e) => return e,
            };
            rate = antwort["abtastrate"].as_f64();
            gefunden = Some(antwort["einsaetze"].clone());
        }

        let mut rumpf = json!({"tat":TAT,"geraet":geraet});
        if let Some(p) = &wunsch.pfad {
            rumpf["quelle"] = json!({"pfad": p});
        }
        if fenster_neu && let Some(rate) = rate {
            let anfang = (von * rate).round();
            let mut fenster = json!({"anfang": anfang as u64});
            if let Some(b) = bis {
                fenster["laenge"] = json!(((b * rate).round() - anfang).max(1.0) as u64);
            }
            rumpf["ausschnitt"] = fenster;
        }
        let mut mehr = json!({});
        match wunsch.teilung {
            Teilung::Bleibt => {}
            Teilung::Teile(n) => rumpf["teile"] = json!(n),
            Teilung::Schlaege(l) => rumpf["einsaetze"] = json!(l),
            Teilung::Finden(_) => {
                let einsaetze = gefunden.unwrap_or_else(|| json!([]));
                if einsaetze.as_array().is_none_or(Vec::is_empty) {
                    mehr["hinweisEinsaetze"] = json!(
                        "Keine Schläge gefunden; die Aufnahme ist ein Schnipsel. Höhere empfindlichkeit oder teile teilen sie."
                    );
                }
                rumpf["einsaetze"] = einsaetze;
            }
        }
        self.geraet_tat(projekt, erwartet, &rumpf, Some(mehr))
    }
}
