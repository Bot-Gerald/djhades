//! Die Bibliothek pflegen.
//!
//! Drei Werkzeuge:
//!
//! - `bibliothek_blaettern` (`lesen`) — die Bibliothek seitenweise, mit ihren
//!   Playlists (samt Zahl) und Smart-Kisten (samt Abfrage). `bibliothek_suchen`
//!   bleibt die Suche; dies ist das Blättern und die Übersicht.
//! - `bibliothek_pflegen` (`bearbeiten`) — Sterne, Farbe, Schlagworte dazu, Tempo
//!   und Tonart von Hand, Playlists anlegen, füllen und umbenennen, Smart-Kisten
//!   anlegen und umbenennen.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Map, Value, json};

use crate::live::{Antwort, BIBLIOTHEK_FRIST, bibliothek_eintrag};
use crate::pult_mixer::{nur_felder, wort_arg};
use crate::zustand::{bereinige, runde};
use crate::{Dienst, Jobstand, schloss, text_von};

const SORTIERUNGEN: [&str; 7] = [
    "name",
    "titel",
    "interpret",
    "bpm",
    "tonart",
    "dauer",
    "bewertung",
];
const SEITE_VORGABE: usize = 25;
const SEITE_MAX: usize = 100;
/// Wie viele Zeichen die Trefferliste höchstens hat (wie `bibliothek_suchen`).
const LISTE_ZEICHEN_MAX: usize = 24_000;
pub(crate) const PFADE_MAX: usize = 500;
const TAGS_MAX: usize = 32;

/// Ein Pfad so, dass zwei Schreibweisen derselben Datei gleich sind.
pub(crate) fn pfad_gleich(a: &str, b: &str) -> bool {
    let norm = |p: &str| {
        let ohne = p
            .strip_prefix(&format!("{0}{0}?{0}", '\\'))
            .unwrap_or(p)
            .replace('/', "\\");
        ohne.to_lowercase()
    };
    norm(a) == norm(b)
}

/// Das längste Wort aus Buchstaben und Ziffern im Dateinamen: eine Suche, die
/// die Abfragesprache nicht als Feld oder Vergleich liest.
fn suchwort(pfad: &str) -> String {
    let name = pfad.rsplit(['\\', '/']).next().unwrap_or(pfad);
    let stamm = name.rsplit_once('.').map_or(name, |(s, _)| s);
    stamm
        .split(|c: char| !c.is_alphanumeric())
        .max_by_key(|w| w.chars().count())
        .unwrap_or("")
        .to_string()
}

/// Eine Liste von Texten aus einem Feld.
pub(crate) fn text_liste(args: &Value, feld: &str, max: usize) -> Result<Vec<String>, String> {
    let Some(liste) = args.get(feld).and_then(Value::as_array) else {
        return Err(format!("{feld} ist eine Liste von Texten."));
    };
    if liste.len() > max {
        return Err(format!("{feld} trägt höchstens {max} Einträge."));
    }
    liste
        .iter()
        .map(|x| {
            x.as_str()
                .filter(|t| !t.trim().is_empty())
                .map(str::to_string)
                .ok_or_else(|| format!("{feld} ist eine Liste von nicht leeren Texten."))
        })
        .collect()
}

pub(crate) fn pflicht_text(args: &Value, feld: &str, wozu: &str) -> Result<String, String> {
    text_von(args, feld).ok_or_else(|| format!("{wozu} braucht {feld}."))
}

// ── Schemas ───────────────────────────────────────────────────────────────

pub fn schema_blaettern() -> Value {
    json!({
        "type": "object",
        "properties": {
            "suche": { "type": "string", "description": "Abfrage wie bei bibliothek_suchen; leer: alles." },
            "playlist": { "type": "string", "description": "Nur Tracks dieser Playlist." },
            "sortierung": { "type": "string", "enum": SORTIERUNGEN },
            "absteigend": { "type": "boolean" },
            "fuerAlle": { "type": "boolean", "default": false, "description": "Nur ausdrücklich true setzt die gemeinsame Engine-Sortierung für Folgeantworten aller Verbindungen (zusätzlich bearbeiten). Fenster behalten ihre eigene Anzeigeordnung." },
            "ab": { "type": "integer", "description": "Ab welchem Treffer, gezählt ab 1 (Vorgabe 1)." },
            "max": { "type": "integer", "description": "Wie viele (Vorgabe 25, höchstens 100)." }
        }
    })
}

pub fn schema_pflegen() -> Value {
    json!({
        "type": "object",
        "properties": {
            "aktion": {
                "type": "string",
                "enum": PFLEGE_AKTIONEN,
                "description": "bewerten: sterne 1 bis 5 für pfad. farbe: Farbmarke für pfad. \
                                tagsDazu: Schlagworte (tags) zu denen von pfad hinzufügen. \
                                tempoTonart: bpm und/oder tonart (etwa 8A) von Hand \
                                für pfad. playlist: die Playlist name anlegen oder um pfade \
                                ergänzen. playlistUmbenennen: name heisst danach neu. kiste: \
                                eine Smart-Kiste name mit der abfrage anlegen (eine \
                                gespeicherte Frage in der Abfragesprache). kisteUmbenennen: \
                                name heisst danach neu. titelmarke: die titelgebundenen \
                                Marken von pfad lesen (ohne s) oder eine neue bei s Sekunden \
                                der Quelle setzen (name optional); sie erscheint auf jedem \
                                Deck und im Schnitt, wo dieser Titel liegt. Benennen und \
                                Löschen gehen nur über ueberschreiben (titelmarkeBenennen, \
                                titelmarkeLoeschen)."
            },
            "s": { "type": "number", "description": "titelmarke: Stelle in Sekunden der Quelle, ab 0." },
            "pfad": { "type": "string", "description": "Der Track (pfad aus der Bibliothek)." },
            "sterne": { "type": "integer", "description": "1 bis 5." },
            "farbe": { "type": "string" },
            "tags": { "type": "array", "items": { "type": "string" } },
            "bpm": { "type": "number", "description": "Tempo von Hand, 20 bis 400." },
            "tonart": { "type": "string", "description": "Zahl und Buchstabe, 1A bis 12B." },
            "name": { "type": "string", "description": "Name der Playlist oder Kiste." },
            "neu": { "type": "string", "description": "Der neue Name beim Umbenennen." },
            "pfade": { "type": "array", "items": { "type": "string" } },
            "abfrage": { "type": "string" }
        },
        "required": ["aktion"]
    })
}

pub fn schema_analyse() -> Value {
    json!({
        "type": "object",
        "properties": {
            "aktion": {
                "type": "string",
                "enum": ["start", "stopp"],
                "description": "start: Tempo und Tonart im Stapel messen, als Job (job_status \
                                zeigt den Stand). stopp: die laufende Stapelanalyse nach dem \
                                laufenden Track abbrechen."
            },
            "pfade": {
                "type": "array",
                "items": { "type": "string" },
                "description": "Welche Tracks. Ohne pfade: alle, denen Tempo oder Tonart fehlt."
            }
        },
        "required": ["aktion"]
    })
}

const PFLEGE_AKTIONEN: [&str; 9] = [
    "bewerten",
    "farbe",
    "tagsDazu",
    "tempoTonart",
    "playlist",
    "playlistUmbenennen",
    "kiste",
    "kisteUmbenennen",
    "titelmarke",
];
const PFLEGE_FELDER: [&str; 12] = [
    "aktion", "pfad", "sterne", "farbe", "tags", "bpm", "tonart", "name", "neu", "pfade",
    "abfrage", "s",
];

/// Ein Name für Playlist oder Kiste: nicht leer, höchstens 80 Zeichen, ohne
/// Steuerzeichen.
pub(crate) fn listen_name(args: &Value, feld: &str, wozu: &str) -> Result<String, String> {
    let name = pflicht_text(args, feld, wozu)?;
    if name.trim() != name || name.chars().count() > 80 || name.chars().any(char::is_control) {
        return Err(format!(
            "{feld} ist ein Name ohne Leerraum am Rand, höchstens 80 Zeichen."
        ));
    }
    Ok(name)
}

/// Eine Tonart im Camelot-Rad: 1A bis 12B.
pub(crate) fn camelot_pruefen(text: &str) -> Result<String, String> {
    let gross = text.trim().to_uppercase();
    let (zahl, buchstabe) = gross.split_at(gross.len().saturating_sub(1));
    let gut =
        matches!(buchstabe, "A" | "B") && zahl.parse::<u8>().is_ok_and(|n| (1..=12).contains(&n));
    if gut {
        Ok(gross)
    } else {
        Err(format!("tonart {text:?} ist keine Tonart von 1A bis 12B."))
    }
}

impl Dienst {
    /// Ein Bibliotheksbefehl: Die Engine antwortet mit `bibliothek` (oder `ok`).
    /// Eine schwere Meldung (`meldungSchwer`, etwa „Speichern gescheitert“) wird
    /// ein Werkzeugfehler.
    pub(crate) fn bibliothek_befehl(&self, typ: &str, felder: Value) -> Result<Value, Value> {
        let mut felder = felder;
        if typ == "libList" {
            if felder.get("nurLesen").is_none() {
                felder["nurLesen"] = json!(true);
            }
            if felder.get("limit").is_none() {
                felder["limit"] = json!(500);
            }
        }
        match self.sende_erwartet(
            typ,
            felder,
            &["bibliothek", "ok", "error"],
            BIBLIOTHEK_FRIST,
        ) {
            Ok(Antwort::Ok(ereignis)) => {
                if ereignis.get("meldungSchwer").and_then(Value::as_bool) == Some(true) {
                    let meldung = ereignis
                        .get("meldung")
                        .and_then(Value::as_str)
                        .map_or_else(|| "ohne Begründung".to_string(), |m| bereinige(m, 300));
                    return Err(self.live_fehler(
                        &format!("Die Engine meldet zu {typ}: {meldung}"),
                        "gescheitert",
                    ));
                }
                Ok(ereignis)
            }
            Ok(Antwort::Absage { satz, .. }) => Err(self.live_fehler(&satz, "abgelehnt")),
            Err(fehler) => Err(self.leitung_fehler(&fehler)),
        }
    }

    fn bibliothek_seite(&self, suche: &str, playlist: Option<&str>) -> Result<Value, Value> {
        self.bibliothek_seite_ab(suche, playlist, 0)
    }

    fn bibliothek_seite_ab(
        &self,
        suche: &str,
        playlist: Option<&str>,
        offset: usize,
    ) -> Result<Value, Value> {
        let mut felder = json!({ "suche": suche, "sortierung": "name", "absteigend": false,
            "nurLesen": true, "offset": offset, "limit": 500 });
        if let Some(p) = playlist {
            felder["playlist"] = json!(p);
        }
        self.bibliothek_befehl("libList", felder)
    }

    /// Der Eintrag eines Pfades, wie die Bibliothek ihn führt - `None`, wenn sie
    /// ihn nicht kennt oder er auf keiner Seite steht, die die Engine liefert.
    pub(crate) fn bibliothek_eintrag_von(&self, pfad: &str) -> Result<Option<Value>, Value> {
        let wort = suchwort(pfad);
        let mut suchen = vec![wort.as_str()];
        if !wort.is_empty() {
            suchen.push("");
        }
        for suche in suchen {
            let mut offset = 0;
            loop {
                let seite = self.bibliothek_seite_ab(suche, None, offset)?;
                let mut treffer = seite
                    .get("eintraege")
                    .and_then(Value::as_array)
                    .and_then(|alle| {
                        alle.iter().find(|e| {
                            e.get("pfad")
                                .and_then(Value::as_str)
                                .is_some_and(|p| pfad_gleich(p, pfad))
                        })
                    })
                    .cloned();
                if treffer.is_some() {
                    if let Some(e) = &mut treffer {
                        let pfad = e["pfad"].as_str().unwrap_or("").to_string();
                        e["tagStand"] = seite["tagStaende"][pfad.as_str()].clone();
                    }
                    return Ok(treffer);
                }
                let gelesen = seite["eintraege"].as_array().map_or(0, Vec::len);
                offset += gelesen;
                if gelesen == 0
                    || offset >= 20_000
                    || offset as u64 >= seite["treffer"].as_u64().unwrap_or(0)
                {
                    break;
                }
                if seite["offset"].as_u64().is_none() {
                    return Err(self.live_fehler("Die Engine unterstützt keine Bibliotheksseiten; neu starten/aktualisieren.", "vertrag_fehlt"));
                }
            }
        }
        Ok(None)
    }

    /// Anzahl und CAS-Stand; keine vollständige Playlist muss über den Draht.
    pub(crate) fn playlist_kopf(&self, name: &str) -> Result<(Option<usize>, String), Value> {
        let uebersicht = self.bibliothek_seite("", None)?;
        let kopf = uebersicht["playlists"]
            .as_array()
            .and_then(|p| p.iter().find(|p| p["name"] == name));
        let anzahl = kopf.and_then(|p| p["anzahl"].as_u64()).map(|n| n as usize);
        let stand = kopf
            .map_or(&uebersicht["playlistNeuStand"], |p| &p["stand"])
            .as_str()
            .ok_or_else(|| {
                self.live_fehler(
                    "Die Engine nennt keinen atomaren Playliststand; gesendet wurde nichts.",
                    "vertrag_fehlt",
                )
            })?;
        Ok((anzahl, stand.to_string()))
    }

    /// Die Abfrage einer Smart-Kiste - `None`, wenn es sie nicht gibt.
    pub(crate) fn kiste_abfrage(&self, name: &str) -> Result<Option<String>, Value> {
        let uebersicht = self.bibliothek_seite("", None)?;
        Ok(uebersicht
            .get("smartkisten")
            .and_then(Value::as_array)
            .and_then(|k| k.iter().find(|x| x["name"] == name))
            .and_then(|x| x.get("abfrage").and_then(Value::as_str))
            .map(str::to_string))
    }

    // ── bibliothek_blaettern ──────────────────────────────────────────────

    pub(crate) fn bibliothek_blaettern(&self, args: &Value) -> Value {
        let fuer_alle = match args.get("fuerAlle") {
            None | Some(Value::Bool(false)) => false,
            Some(Value::Bool(true)) => true,
            _ => {
                return self.live_fehler(
                    "fuerAlle ist ein boolescher Schalter (Vorgabe false).",
                    "ungueltig",
                );
            }
        };
        if fuer_alle && self.beobachter {
            return self.live_fehler(
                "Der Beobachter darf die gemeinsame Sortierung nicht ändern.",
                "beobachter_lesend",
            );
        }
        if fuer_alle && !self.rechte.hat(crate::Recht::Bearbeiten) {
            return crate::werkzeug_fehler(
                "fuerAlle braucht zusätzlich das Recht bearbeiten; gesendet wurde nichts.",
                self.mit_kopf("", None, "recht_fehlt", json!({ "recht": "bearbeiten" })),
            );
        }
        let sortierung = match wort_arg(args, "sortierung", &SORTIERUNGEN) {
            Ok(s) => s.unwrap_or_else(|| "name".to_string()),
            Err(satz) => return self.live_fehler(&satz, "ungueltig"),
        };
        let ganz = |feld: &str, vorgabe: usize, max: usize| -> usize {
            args.get(feld).and_then(Value::as_i64).map_or(vorgabe, |m| {
                usize::try_from(m.clamp(1, max as i64)).unwrap_or(vorgabe)
            })
        };
        let ab = ganz("ab", 1, 20_001);
        let max = ganz("max", SEITE_VORGABE, SEITE_MAX);
        let mut felder = json!({
            "suche": text_von(args, "suche").unwrap_or_default(),
            "sortierung": sortierung,
            "absteigend": args.get("absteigend").and_then(Value::as_bool).unwrap_or(false),
            "nurLesen": !fuer_alle, "offset": (ab - 1).min(20_000), "limit": max,
        });
        if let Some(p) = text_von(args, "playlist") {
            felder["playlist"] = json!(p);
        }
        let seite = match self.bibliothek_befehl("libList", felder) {
            Ok(seite) => seite,
            Err(fehler) => return fehler,
        };
        if seite["offset"].as_u64() != Some((ab - 1) as u64) {
            return self.live_fehler("Die Engine bestätigt den angeforderten Seitenoffset nicht; kein geschätzter Ausschnitt.", "vertrag_fehlt");
        }
        let alle = seite
            .get("eintraege")
            .and_then(Value::as_array)
            .map_or(&[][..], Vec::as_slice);
        let treffer = seite
            .get("treffer")
            .and_then(Value::as_u64)
            .unwrap_or(alle.len() as u64);
        let mut eintraege = Vec::new();
        let mut zeichen = 0usize;
        for e in alle.iter().take(max) {
            let eintrag = bibliothek_eintrag(e);
            let laenge = serde_json::to_string(&eintrag).map_or(0, |t| t.chars().count()) + 1;
            if zeichen + laenge > LISTE_ZEICHEN_MAX && !eintraege.is_empty() {
                break;
            }
            zeichen += laenge;
            eintraege.push(eintrag);
        }
        let bis = ab - 1 + eintraege.len();
        let kisten: Vec<Value> = seite
            .get("smartkisten")
            .and_then(Value::as_array)
            .map(|k| {
                k.iter()
                    .take(40)
                    .map(|x| {
                        json!({
                            "name": bereinige(x["name"].as_str().unwrap_or(""), 60),
                            "abfrage": bereinige(x["abfrage"].as_str().unwrap_or(""), 120),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let playlists: Vec<Value> = seite
            .get("playlists")
            .and_then(Value::as_array)
            .map(|p| {
                p.iter()
                    .take(60)
                    .map(|x| {
                        json!({
                            "name": bereinige(x["name"].as_str().unwrap_or(""), 60),
                            "anzahl": x.get("anzahl").cloned().unwrap_or(Value::Null),
                        })
                    })
                    .collect()
            })
            .unwrap_or_default();
        let tags: Vec<Value> = seite
            .get("alleTags")
            .and_then(Value::as_array)
            .map(|t| {
                t.iter()
                    .filter_map(Value::as_str)
                    .take(60)
                    .map(|x| json!(bereinige(x, 30)))
                    .collect()
            })
            .unwrap_or_default();
        let mut mehr = json!({
            "sortierung": sortierung,
            "fuerAlle": fuer_alle,
            "treffer": treffer,
            "gesamt": seite.get("gesamt").cloned().unwrap_or(Value::Null),
            "ab": ab,
            "bis": bis,
            "eintraege": eintraege,
            "playlists": playlists,
            "kisten": kisten,
            "alleTags": tags,
            "analyse": seite.get("analyse").cloned(),
        });
        if (bis as u64) < treffer {
            mehr["weiter"] = json!(bis + 1);
        }
        self.werkzeug_ok("", None, "ok", mehr)
    }

    // ── bibliothek_pflegen ────────────────────────────────────────────────

    pub(crate) fn bibliothek_pflegen(&self, args: &Value) -> Value {
        match self.pflege_ausfuehren(args) {
            Ok(mehr) => self.werkzeug_ok("", None, "ok", mehr),
            Err(fehler) => fehler,
        }
    }

    fn pflege_ausfuehren(&self, args: &Value) -> Result<Value, Value> {
        let ungueltig = |satz: String| self.live_fehler(&satz, "ungueltig");
        let Some(objekt) = args.as_object() else {
            return Err(ungueltig("bibliothek_pflegen erwartet ein Objekt.".into()));
        };
        nur_felder(objekt, &PFLEGE_FELDER, "bibliothek_pflegen").map_err(ungueltig)?;
        let aktion = wort_arg(args, "aktion", &PFLEGE_AKTIONEN)
            .map_err(ungueltig)?
            .ok_or_else(|| {
                ungueltig(format!(
                    "bibliothek_pflegen braucht aktion: {}.",
                    PFLEGE_AKTIONEN.join(", ")
                ))
            })?;
        let nimmt_weg = |was: &str, aktion: &str| {
            self.live_fehler(
                &format!(
                    "{was} Das nimmt dem Menschen etwas weg und geht nur mit ueberschreiben \
                     (Aktion {aktion}), wo er gefragt wird. Gesendet wurde nichts."
                ),
                "nur_mit_nachfrage",
            )
        };
        match aktion.as_str() {
            // Titelgebundene Marke: ohne s nur lesen, mit s eine neue Marke setzen.
            "titelmarke" => {
                let pfad = pflicht_text(args, "pfad", "titelmarke").map_err(ungueltig)?;
                let s = args.get("s").and_then(Value::as_f64);
                if args.get("s").is_some_and(|v| !v.is_null()) && s.is_none() {
                    return Err(ungueltig("s ist eine Zahl in Sekunden der Quelle.".into()));
                }
                let mut felder = json!({ "pfad": pfad, "aktion": "lesen" });
                if let Some(s) = s {
                    if !s.is_finite() || s < 0.0 {
                        return Err(ungueltig("s liegt ab 0 Sekunden in der Quelle.".into()));
                    }
                    felder["aktion"] = json!("setzen");
                    felder["s"] = json!(s);
                    if let Some(name) = text_von(args, "name") {
                        felder["name"] = json!(name);
                    }
                }
                let antwort = match self.sende_erwartet(
                    "titelMarke",
                    felder,
                    &["titelMarken", "error"],
                    BIBLIOTHEK_FRIST,
                ) {
                    Ok(Antwort::Ok(ereignis)) => ereignis,
                    Ok(Antwort::Absage { satz, .. }) => {
                        return Err(self.live_fehler(&satz, "abgelehnt"));
                    }
                    Err(fehler) => return Err(self.leitung_fehler(&fehler)),
                };
                Ok(json!({
                    "aktion": aktion,
                    "pfad": pfad,
                    "gesetzt": antwort.get("marke").cloned(),
                    "marken": antwort.get("marken").cloned().unwrap_or_else(|| json!([])),
                    "decks": antwort.get("decks").cloned().unwrap_or_else(|| json!([])),
                    "speicherfehler": antwort.get("speicherfehler").cloned(),
                }))
            }
            "bewerten" => {
                let pfad = pflicht_text(args, "pfad", "bewerten").map_err(ungueltig)?;
                let Some(sterne) = args.get("sterne").and_then(Value::as_u64) else {
                    return Err(ungueltig("bewerten braucht sterne (1 bis 5).".into()));
                };
                if sterne == 0 {
                    return Err(nimmt_weg(
                        "sterne 0 löscht die Bewertung.",
                        "trackWerteLoeschen",
                    ));
                }
                if sterne > 5 {
                    return Err(ungueltig("sterne liegt zwischen 1 und 5.".into()));
                }
                let vorher = self
                    .bibliothek_eintrag_von(&pfad)?
                    .and_then(|e| e.get("bewertung").cloned());
                self.bibliothek_befehl("libRate", json!({ "pfad": pfad, "sterne": sterne }))?;
                Ok(json!({ "aktion": aktion, "pfad": pfad, "sterne": sterne, "vorher": vorher }))
            }
            "farbe" => {
                let pfad = pflicht_text(args, "pfad", "farbe").map_err(ungueltig)?;
                let Some(farbe) = text_von(args, "farbe") else {
                    return Err(nimmt_weg(
                        "Ohne farbe würde die Farbmarke gelöscht.",
                        "trackWerteLoeschen",
                    ));
                };
                let vorher = self
                    .bibliothek_eintrag_von(&pfad)?
                    .and_then(|e| e.get("farbe").cloned());
                self.bibliothek_befehl("libColor", json!({ "pfad": pfad, "farbe": farbe }))?;
                Ok(json!({ "aktion": aktion, "pfad": pfad, "farbe": farbe, "vorher": vorher }))
            }
            "tagsDazu" => {
                let pfad = pflicht_text(args, "pfad", "tagsDazu").map_err(ungueltig)?;
                let neu = text_liste(args, "tags", TAGS_MAX).map_err(ungueltig)?;
                if neu.is_empty() {
                    return Err(ungueltig(
                        "tagsDazu braucht mindestens ein Schlagwort.".into(),
                    ));
                }
                let Some(eintrag) = self.bibliothek_eintrag_von(&pfad)? else {
                    return Err(self.live_fehler(
                        &format!(
                            "Die Bibliothek zeigt {pfad:?} nicht: Ohne seine vorhandenen \
                             Schlagworte zu kennen, würde tagsDazu sie ersetzen. Gesendet wurde \
                             nichts."
                        ),
                        "nicht_gefunden",
                    ));
                };
                let vorher = eintrag.get("tags").cloned();
                let erwartet = eintrag["tagStand"].as_str().ok_or_else(|| {
                    self.live_fehler(
                        "Die Engine nennt keinen atomaren Tagstand; gesendet wurde nichts.",
                        "vertrag_fehlt",
                    )
                })?;
                let e = self.bibliothek_befehl(
                    "libTags",
                    json!({ "pfad": pfad, "tags": neu, "dazu": true, "erwartet": erwartet }),
                )?;
                let tags = e["eintraege"]
                    .as_array()
                    .and_then(|a| {
                        a.iter()
                            .find(|e| e["pfad"].as_str().is_some_and(|p| pfad_gleich(p, &pfad)))
                    })
                    .and_then(|e| e.get("tags"));
                Ok(json!({ "aktion": aktion, "pfad": pfad, "tags": tags, "vorher": vorher }))
            }
            "tempoTonart" => {
                let pfad = pflicht_text(args, "pfad", "tempoTonart").map_err(ungueltig)?;
                let mut felder = Map::new();
                felder.insert("pfad".into(), json!(pfad));
                for feld in ["bpm", "tonart"] {
                    if args.get(feld).is_some_and(Value::is_null) {
                        return Err(nimmt_weg(
                            &format!("{feld} null löscht den Wert."),
                            "trackWerteLoeschen",
                        ));
                    }
                }
                if let Some(bpm) = args.get("bpm") {
                    let Some(bpm) = bpm.as_f64().filter(|b| (20.0..=400.0).contains(b)) else {
                        return Err(ungueltig("bpm liegt zwischen 20 und 400.".into()));
                    };
                    felder.insert("bpm".into(), json!(bpm));
                }
                if let Some(tonart) = text_von(args, "tonart") {
                    felder.insert(
                        "camelot".into(),
                        json!(camelot_pruefen(&tonart).map_err(ungueltig)?),
                    );
                }
                if felder.len() < 2 {
                    return Err(ungueltig("tempoTonart braucht bpm oder tonart.".into()));
                }
                let vorher = self.bibliothek_eintrag_von(&pfad)?.map(|e| {
                    json!({
                        "bpm": e.get("bpm").and_then(Value::as_f64).map(|b| runde(b, 2)),
                        "tonart": e.get("camelot").cloned(),
                    })
                });
                let gesetzt = Value::Object(felder.clone());
                self.bibliothek_befehl("libSetzeAnalyse", Value::Object(felder))?;
                Ok(json!({ "aktion": aktion, "gesetzt": gesetzt, "vorher": vorher }))
            }
            "playlist" => {
                let name = listen_name(args, "name", "playlist").map_err(ungueltig)?;
                let neu = text_liste(args, "pfade", PFADE_MAX).map_err(ungueltig)?;
                if neu.is_empty() {
                    return Err(nimmt_weg(
                        "Eine leere Liste löscht die Playlist.",
                        "playlistLoeschen",
                    ));
                }
                let (war, erwartet) = self.playlist_kopf(&name)?;
                let e = self.bibliothek_befehl(
                    "libPlaylist",
                    json!({ "name": name, "pfade": neu, "aktion": "dazu", "erwartet": erwartet }),
                )?;
                let anzahl = e["playlists"]
                    .as_array()
                    .and_then(|p| p.iter().find(|p| p["name"] == name))
                    .and_then(|p| p["anzahl"].as_u64());
                Ok(json!({
                    "aktion": aktion, "name": name, "angelegt": war.is_none(),
                    "vorher": war, "anzahl": anzahl
                }))
            }
            "playlistUmbenennen" => {
                let name = listen_name(args, "name", "playlistUmbenennen").map_err(ungueltig)?;
                let neu = listen_name(args, "neu", "playlistUmbenennen").map_err(ungueltig)?;
                let (anzahl, erwartet) = self.playlist_kopf(&name)?;
                let Some(anzahl) = anzahl else {
                    return Err(self.live_fehler(
                        &format!("Eine Playlist {name:?} gibt es nicht."),
                        "nicht_gefunden",
                    ));
                };
                if self.playlist_kopf(&neu)?.0.is_some() {
                    return Err(nimmt_weg(
                        &format!("Eine Playlist {neu:?} gibt es schon; sie würde ersetzt."),
                        "playlistLoeschen",
                    ));
                }
                self.bibliothek_befehl("libPlaylist", json!({ "name": name, "neu": neu, "aktion": "umbenennen", "erwartet": erwartet }))?;
                Ok(json!({ "aktion": aktion, "von": name, "nach": neu, "anzahl": anzahl }))
            }
            "kiste" => {
                let name = listen_name(args, "name", "kiste").map_err(ungueltig)?;
                let Some(abfrage) = text_von(args, "abfrage") else {
                    return Err(nimmt_weg(
                        "Eine leere abfrage löscht die Kiste.",
                        "kisteLoeschen",
                    ));
                };
                if let Some(alt) = self.kiste_abfrage(&name)? {
                    return Err(self.live_fehler(
                        &format!(
                            "Die Kiste {name:?} gibt es schon (Abfrage {:?}). Sie zu ersetzen geht \
                             nur mit ueberschreiben (Aktion kisteErsetzen), wo der Mensch gefragt \
                             wird. Gesendet wurde nichts.",
                            bereinige(&alt, 120)
                        ),
                        "kiste_belegt",
                    ));
                }
                self.bibliothek_befehl("libSmart", json!({ "name": name, "abfrage": abfrage }))?;
                Ok(json!({ "aktion": aktion, "name": name, "abfrage": abfrage, "angelegt": true }))
            }
            _ => {
                let name = listen_name(args, "name", "kisteUmbenennen").map_err(ungueltig)?;
                let neu = listen_name(args, "neu", "kisteUmbenennen").map_err(ungueltig)?;
                let Some(abfrage) = self.kiste_abfrage(&name)? else {
                    return Err(self.live_fehler(
                        &format!("Eine Kiste {name:?} gibt es nicht."),
                        "nicht_gefunden",
                    ));
                };
                if self.kiste_abfrage(&neu)?.is_some() {
                    return Err(nimmt_weg(
                        &format!("Eine Kiste {neu:?} gibt es schon; sie würde ersetzt."),
                        "kisteErsetzen",
                    ));
                }
                self.bibliothek_befehl("libSmart", json!({ "name": neu, "abfrage": abfrage }))?;
                self.bibliothek_befehl("libSmart", json!({ "name": name, "abfrage": "" }))?;
                Ok(json!({ "aktion": "kisteUmbenennen", "von": name, "nach": neu }))
            }
        }
    }

    // ── bibliothek_analyse ────────────────────────────────────────────────

    pub(crate) fn bibliothek_analyse(&self, args: &Value) -> Value {
        let aktion = match wort_arg(args, "aktion", &["start", "stopp"]) {
            Ok(Some(a)) => a,
            Ok(None) => {
                return self.live_fehler(
                    "bibliothek_analyse braucht aktion: start oder stopp.",
                    "ungueltig",
                );
            }
            Err(satz) => return self.live_fehler(&satz, "ungueltig"),
        };
        if aktion == "stopp" {
            return match self.sende_erwartet(
                "libAnalyseStop",
                json!({}),
                &["ok", "error"],
                Duration::from_secs(5),
            ) {
                Ok(Antwort::Ok(_)) => self.werkzeug_ok(
                    "",
                    None,
                    "ok",
                    json!({
                        "aktion": "stopp",
                        "hinweis": "Die Stapelanalyse endet nach dem laufenden Track; lief \
                                    keine, ist nichts geschehen."
                    }),
                ),
                Ok(Antwort::Absage { satz, .. }) => self.live_fehler(&satz, "abgelehnt"),
                Err(fehler) => self.leitung_fehler(&fehler),
            };
        }
        let pfade = match args.get("pfade") {
            None | Some(Value::Null) => None,
            Some(_) => match text_liste(args, "pfade", PFADE_MAX) {
                Ok(p) if p.is_empty() => {
                    return self
                        .live_fehler("pfade ist leer: Es gäbe nichts zu messen.", "ungueltig");
                }
                Ok(p) => Some(p),
                Err(satz) => return self.live_fehler(&satz, "ungueltig"),
            },
        };
        // Ohne Verbindung gar nicht erst einen Job anlegen.
        if let Err(fehler) = self.leitung_bild() {
            return fehler;
        }
        let ziel = pfade.as_ref().map_or_else(
            || "alle ohne Tempo oder Tonart".to_string(),
            |p| format!("{} Tracks", p.len()),
        );
        let id = format!("job-{}", self.naechste_nummer());
        let abbruch = Arc::new(AtomicBool::new(false));
        schloss(&self.jobs).insert(id.clone(), Jobstand::neu("stapelanalyse", &ziel));
        schloss(&self.laufend).insert(id.clone(), Arc::clone(&abbruch));
        let leitung = Arc::clone(&self.leitung);
        let tafel = Arc::clone(&self.jobs);
        let laufend = Arc::clone(&self.laufend);
        let jobid = id.clone();
        let gestartet = std::thread::Builder::new().name(id.clone()).spawn(move || {
            let ergebnis = stapel_fahren(leitung.as_ref(), pfade, &abbruch, &|zwischen| {
                if let Some(stand) = schloss(&tafel).get_mut(&jobid) {
                    stand.fortschritt = zwischen["fertig"]
                        .as_f64()
                        .zip(zwischen["gesamt"].as_f64())
                        .and_then(|(f, g)| (g > 0.0).then_some((f / g).clamp(0.0, 1.0)));
                    stand.zwischen = Some(zwischen);
                }
            });
            // Erst die Laufliste, dann die Tafel - nie beide zugleich (main.rs).
            schloss(&laufend).remove(&jobid);
            let mut tafel = schloss(&tafel);
            let Some(stand) = tafel.get_mut(&jobid) else {
                return;
            };
            if stand.status == "laeuft" {
                match ergebnis {
                    Ok(wert) => {
                        let abgebrochen = wert["abgebrochen"] == true;
                        stand.status = if abgebrochen { "abgebrochen" } else { "fertig" };
                        stand.fortschritt = wert["fertig"]
                            .as_f64()
                            .zip(wert["gesamt"].as_f64())
                            .and_then(|(f, g)| {
                                if g > 0.0 {
                                    Some((f / g).clamp(0.0, 1.0))
                                } else {
                                    (!abgebrochen).then_some(1.0)
                                }
                            });
                        stand.ergebnis = Some(wert);
                    }
                    Err(grund) => {
                        stand.status = "gescheitert";
                        stand.grund = Some(grund);
                    }
                }
            }
        });
        if gestartet.is_err() {
            schloss(&self.laufend).remove(&id);
            if let Some(stand) = schloss(&self.jobs).get_mut(&id) {
                stand.status = "gescheitert";
                stand.grund = Some("Das Betriebssystem gab keinen Faden her.".into());
            }
        }
        self.werkzeug_ok(
            "",
            None,
            "ok",
            json!({
                "jobId": id, "art": "stapelanalyse", "ziel": ziel,
                "hinweis": "job_status zeigt den Stand; bibliothek_blaettern danach Tempo und Tonart."
            }),
        )
    }
}

/// Wie oft der Job nachsieht, ob die Engine noch misst.
#[cfg(not(test))]
const STAPEL_TAKT: Duration = Duration::from_millis(1500);
#[cfg(test)]
const STAPEL_TAKT: Duration = Duration::from_millis(5);
/// Wie lange ein Stapel höchstens laufen darf, bevor der Job aufgibt.
const STAPEL_HOECHSTENS: Duration = Duration::from_secs(4 * 3600);

/// Fährt eine Stapelanalyse: startet sie, liest das erste Ereignis und sieht
/// dann nach, bis die Engine fertig ist.
///
/// Der Draht liefert je Befehl eine Antwort. Danach wird der tatsächliche
/// Snapshot desselben Laufs gelesen; ein Leseaufruf startet keine neue Analyse.
pub(crate) fn stapel_fahren(
    leitung: &dyn crate::ws::Leitung,
    pfade: Option<Vec<String>>,
    abbruch: &AtomicBool,
    zwischen: &dyn Fn(Value),
) -> Result<Value, String> {
    let beginn = Instant::now();
    let arten = ["libAnalyseFortschritt", "error"];
    let felder = match pfade {
        Some(p) => json!({ "pfade": p }),
        None => json!({}),
    };
    let erstes = leitung
        .befehl("libAnalyse", felder, &arten, Duration::from_secs(900))
        .map_err(|f| f.satz())?;
    if erstes["type"] == "error" {
        return Err(format!(
            "Die Engine lehnt die Stapelanalyse ab: {}",
            bereinige(erstes["message"].as_str().unwrap_or("ohne Begründung"), 300)
        ));
    }
    let gesamt = erstes
        .get("geplant")
        .or_else(|| erstes.get("gesamt"))
        .cloned()
        .unwrap_or(Value::Null);
    let schluss = |fertig: Value, gesamt: Value, abgebrochen: bool| {
        json!({
            "gesamt": gesamt,
            "fertig": fertig,
            "abgebrochen": abgebrochen,
            "dauerS": runde(beginn.elapsed().as_secs_f64(), 1),
        })
    };
    // Das Schlussereignis trägt einen leeren Pfad.
    if erstes["pfad"].as_str().is_none_or(str::is_empty) {
        return Ok(schluss(
            erstes.get("fertig").cloned().unwrap_or(Value::Null),
            gesamt,
            erstes["abgebrochen"].as_bool().unwrap_or(false),
        ));
    }
    let lauf = erstes["lauf"].as_u64().ok_or("Die Engine nennt keine Laufkennung; der Analysestand kann nicht sicher nachgelesen werden.")?;
    zwischen(json!({
        "gesamt": gesamt,
        "fertig": erstes.get("fertig").cloned(),
        "lauf": lauf,
        "ersterTrack": bereinige(erstes["name"].as_str().unwrap_or(""), 60),
        "bpm": erstes.get("bpm").cloned(),
        "tonart": erstes.get("camelot").cloned(),
    }));
    let mut gestoppt = false;
    loop {
        std::thread::sleep(STAPEL_TAKT);
        if abbruch.load(Ordering::SeqCst) && !gestoppt {
            let _ = leitung.befehl(
                "libAnalyseStop",
                json!({ "lauf": lauf }),
                &["ok", "error"],
                Duration::from_secs(5),
            );
            gestoppt = true;
        }
        if beginn.elapsed() > STAPEL_HOECHSTENS {
            return Err("Die Stapelanalyse lief länger als vier Stunden; der Job gibt auf.".into());
        }
        let probe = leitung
            .befehl(
                "libList",
                json!({ "nurLesen": true, "offset": 0, "limit": 1 }),
                &["bibliothek", "error"],
                Duration::from_secs(20),
            )
            .map_err(|f| f.satz())?;
        if probe["type"] == "error" {
            return Err(format!("Analysestand nicht lesbar: {}", probe["message"]));
        }
        let stand = &probe["analyse"];
        if stand["lauf"].as_u64() != Some(lauf) {
            return Err("Der gemessene Lauf ist nicht mehr im Snapshot; einen fremden Lauf übernimmt dieser Job nicht.".into());
        }
        zwischen(stand.clone());
        match stand["laeuft"].as_bool() {
            Some(false) => {
                return Ok(schluss(
                    stand["fertig"].clone(),
                    stand["gesamt"].clone(),
                    stand["abgebrochen"].as_bool().unwrap_or(gestoppt),
                ));
            }
            Some(true) => {}
            None => return Err("Die Engine nennt keinen tatsächlichen Analysestand.".into()),
        }
    }
}

// ── Proben ────────────────────────────────────────────────────────────────

#[cfg(test)]
pub(crate) mod tests {
    use super::*;
    use crate::testhilfe::{
        Puppenleitung, alle_rechte, bild_mit, dienst_mit_leitung, rechte_ohne, rufe, rufe_text,
    };
    use crate::{Recht, Rechte};

    pub(crate) fn bib_ereignis() -> Value {
        json!({
            "type": "bibliothek", "id": 1, "treffer": 3, "gesamt": 3,
            "offset": 0, "limit": 500,
            "tagStaende": { "C:/musik/eins.wav": "tag-1", "C:/musik/zwei.wav": "tag-2", "C:/musik/drei.wav": "tag-3" },
            "playlistNeuStand": "leer",
            "eintraege": [
                { "pfad": "C:/musik/eins.wav", "name": "eins.wav", "bewertung": 2,
                  "tags": ["techno"], "bpm": 128.0, "camelot": "8A" },
                { "pfad": "C:/musik/zwei.wav", "name": "zwei.wav", "bewertung": 0, "tags": [] },
                { "pfad": "C:/musik/drei.wav", "name": "drei.wav", "bewertung": 0, "tags": [] }
            ],
            "playlists": [{ "name": "Abend", "anzahl": 3, "stand": "set-1" }],
            "smartkisten": [{ "name": "Schnell", "abfrage": "bpm:>=140" }],
            "alleTags": ["techno"]
        })
    }

    fn mit_rechten(rechte: Rechte) -> (Dienst, Arc<Puppenleitung>) {
        let leitung = Arc::new(Puppenleitung::neu(bild_mit(2)));
        for typ in [
            "libList",
            "libRate",
            "libColor",
            "libTags",
            "libSetzeAnalyse",
            "libPlaylist",
            "libSmart",
        ] {
            leitung.antwortet(typ, bib_ereignis());
        }
        leitung.antwortet(
            "titelMarke",
            json!({
                "type": "titelMarken", "id": 1, "pfad": "C:\\musik\\eins.wav",
                "marken": [{ "id": 1, "name": "Drop", "s": 61.5 }], "decks": ["a", "c"],
                "marke": { "id": 1, "name": "Drop", "s": 61.5 }
            }),
        );
        (dienst_mit_leitung(Arc::clone(&leitung), rechte), leitung)
    }

    #[test]
    fn mcp_titelmarke_liest_ohne_s_und_setzt_mit_s() {
        let (dienst, leitung) = mit();
        let (z, fehler) = rufe(
            &dienst,
            "bibliothek_pflegen",
            json!({ "aktion": "titelmarke", "pfad": "C:/musik/eins.wav" }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(z["decks"], json!(["a", "c"]));
        let (z, fehler) = rufe(
            &dienst,
            "bibliothek_pflegen",
            json!({ "aktion": "titelmarke", "pfad": "C:/musik/eins.wav", "s": 61.5, "name": "Drop" }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(z["gesetzt"]["name"], "Drop");
        let gesendet: Vec<Value> = leitung
            .gesendet()
            .into_iter()
            .filter(|(typ, _)| typ == "titelMarke")
            .map(|(_, felder)| felder)
            .collect();
        assert_eq!(gesendet.len(), 2);
        assert_eq!(gesendet[0]["aktion"], "lesen");
        assert_eq!(gesendet[1]["aktion"], "setzen");
        assert_eq!(gesendet[1]["s"], 61.5);
        // Unsinn geht nicht hinaus.
        for args in [
            json!({ "aktion": "titelmarke", "pfad": "C:/musik/eins.wav", "s": -1 }),
            json!({ "aktion": "titelmarke", "pfad": "C:/musik/eins.wav", "s": "eins" }),
            json!({ "aktion": "titelmarke", "s": 3 }),
        ] {
            let (_, fehler) = rufe(&dienst, "bibliothek_pflegen", args);
            assert!(fehler);
        }
        assert_eq!(
            leitung
                .gesendet()
                .iter()
                .filter(|(typ, _)| typ == "titelMarke")
                .count(),
            2
        );
    }

    fn mit() -> (Dienst, Arc<Puppenleitung>) {
        mit_rechten(alle_rechte())
    }

    fn schreibend(leitung: &Puppenleitung) -> Vec<(String, Value)> {
        leitung
            .gesendet()
            .into_iter()
            .filter(|(a, _)| a != "libList")
            .collect()
    }

    #[test]
    fn mcp_pult_bibliothek_rechte_je_werkzeug() {
        for (fehlend, name, args) in [
            (
                Recht::Bearbeiten,
                "bibliothek_pflegen",
                json!({ "aktion": "bewerten", "pfad": "x", "sterne": 3 }),
            ),
            (
                Recht::Analysieren,
                "bibliothek_analyse",
                json!({ "aktion": "stopp" }),
            ),
            (Recht::Lesen, "bibliothek_blaettern", json!({})),
        ] {
            let (dienst, leitung) = mit_rechten(rechte_ohne(fehlend));
            let (z, fehler) = rufe(&dienst, name, args);
            assert!(fehler, "{name}: {z}");
            assert_eq!(z["status"], "recht_fehlt", "{z}");
            assert_eq!(z["recht"], fehlend.wort(), "{z}");
            assert!(leitung.gesendet().is_empty());
        }
    }

    #[test]
    fn mcp_pult_blaettern_zaehlt_ab_eins_und_nennt_kisten_und_playlists() {
        let (dienst, leitung) = mit();
        let mut seite = bib_ereignis();
        seite["eintraege"] = json!([seite["eintraege"][1].clone()]);
        seite["offset"] = json!(1);
        seite["limit"] = json!(1);
        leitung.antwortet("libList", seite);
        let (z, fehler) = rufe(
            &dienst,
            "bibliothek_blaettern",
            json!({ "ab": 2, "max": 1, "sortierung": "bpm", "absteigend": true }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(z["ab"], 2);
        assert_eq!(z["bis"], 2);
        assert_eq!(z["weiter"], 3, "{z}");
        assert_eq!(z["eintraege"].as_array().unwrap().len(), 1);
        assert_eq!(z["eintraege"][0]["pfad"], "C:/musik/zwei.wav");
        assert_eq!(
            z["kisten"][0],
            json!({ "name": "Schnell", "abfrage": "bpm:>=140" })
        );
        assert_eq!(z["playlists"][0], json!({ "name": "Abend", "anzahl": 3 }));
        let gesendet = leitung.gesendet();
        assert_eq!(gesendet[0].0, "libList");
        assert_eq!(gesendet[0].1["sortierung"], "bpm");
        assert_eq!(gesendet[0].1["absteigend"], true);
        assert_eq!(gesendet[0].1["nurLesen"], true);
        assert_eq!(gesendet[0].1["offset"], 1);
        assert_eq!(gesendet[0].1["limit"], 1);
        // Fortsetzung auch über die gelieferte Seite hinaus.
        let mut gross = bib_ereignis();
        gross["treffer"] = json!(900);
        gross["offset"] = json!(2);
        leitung.antwortet("libList", gross);
        let (z, _) = rufe(&dienst, "bibliothek_blaettern", json!({ "ab": 3 }));
        assert_eq!(z["weiter"], 6, "{z}");
        assert_eq!(leitung.gesendet().last().unwrap().1["offset"], 2);
    }

    #[test]
    fn mcp_pult_pflegen_sendet_je_aktion_den_befehl_und_nennt_was_vorher_stand() {
        let (dienst, leitung) = mit();
        let (z, fehler) = rufe(
            &dienst,
            "bibliothek_pflegen",
            json!({ "aktion": "bewerten", "pfad": "C:/musik/eins.wav", "sterne": 5 }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(z["vorher"], 2, "{z}");
        let (z, fehler) = rufe(
            &dienst,
            "bibliothek_pflegen",
            json!({ "aktion": "tagsDazu", "pfad": "C:/musik/eins.wav", "tags": ["dunkel", "Techno"] }),
        );
        assert!(!fehler, "{z}");
        let (_, fehler) = rufe(
            &dienst,
            "bibliothek_pflegen",
            json!({ "aktion": "tempoTonart", "pfad": "C:/musik/eins.wav", "bpm": 130, "tonart": "9a" }),
        );
        assert!(!fehler);
        let (_, fehler) = rufe(
            &dienst,
            "bibliothek_pflegen",
            json!({ "aktion": "farbe", "pfad": "C:/musik/eins.wav", "farbe": "rot" }),
        );
        assert!(!fehler);
        let (z, fehler) = rufe(
            &dienst,
            "bibliothek_pflegen",
            json!({ "aktion": "playlist", "name": "Neu", "pfade": ["C:/musik/eins.wav"] }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(z["angelegt"], true, "{z}");
        let (z, fehler) = rufe(
            &dienst,
            "bibliothek_pflegen",
            json!({ "aktion": "kiste", "name": "Langsam", "abfrage": "bpm:<100" }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(
            schreibend(&leitung),
            [
                (
                    "libRate".to_string(),
                    json!({ "pfad": "C:/musik/eins.wav", "sterne": 5 })
                ),
                // Das vorhandene Schlagwort bleibt, das gleiche in anderer Schreibung kommt nicht doppelt.
                (
                    "libTags".to_string(),
                    json!({ "pfad": "C:/musik/eins.wav", "tags": ["dunkel", "Techno"], "dazu": true, "erwartet": "tag-1" })
                ),
                (
                    "libSetzeAnalyse".to_string(),
                    json!({ "pfad": "C:/musik/eins.wav", "bpm": 130.0, "camelot": "9A" })
                ),
                (
                    "libColor".to_string(),
                    json!({ "pfad": "C:/musik/eins.wav", "farbe": "rot" })
                ),
                (
                    "libPlaylist".to_string(),
                    json!({ "name": "Neu", "pfade": ["C:/musik/eins.wav"], "aktion": "dazu", "erwartet": "leer" })
                ),
                (
                    "libSmart".to_string(),
                    json!({ "name": "Langsam", "abfrage": "bpm:<100" })
                ),
            ]
        );
    }

    #[test]
    fn mcp_pult_pflegen_ergaenzt_eine_playlist_und_benennt_um_ohne_etwas_zu_verlieren() {
        let (dienst, leitung) = mit();
        // Die Playlist Abend trägt (laut Puppe) alle drei Einträge der Seite.
        let (z, fehler) = rufe(
            &dienst,
            "bibliothek_pflegen",
            json!({ "aktion": "playlist", "name": "Abend", "pfade": ["C:/musik/vier.wav", "c:\\musik\\EINS.wav"] }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(z["angelegt"], false);
        assert_eq!(
            z["anzahl"], 3,
            "der Ergebniswert stammt aus der Engineantwort: {z}"
        );
        let (z, fehler) = rufe(
            &dienst,
            "bibliothek_pflegen",
            json!({ "aktion": "kisteUmbenennen", "name": "Schnell", "neu": "Rasant" }),
        );
        assert!(!fehler, "{z}");
        let s = schreibend(&leitung);
        assert_eq!(
            s[0].1,
            json!({ "name": "Abend", "pfade": ["C:/musik/vier.wav", "c:\\musik\\EINS.wav"], "aktion": "dazu", "erwartet": "set-1" })
        );
        assert_eq!(
            s[1],
            (
                "libSmart".to_string(),
                json!({ "name": "Rasant", "abfrage": "bpm:>=140" })
            )
        );
        assert_eq!(
            s[2],
            (
                "libSmart".to_string(),
                json!({ "name": "Schnell", "abfrage": "" })
            )
        );
        // Eine große Playlist wird atomar ergänzt; die Seite wird nicht zurückgeschrieben.
        let mut gross = bib_ereignis();
        gross["treffer"] = json!(5000);
        leitung.antwortet("libList", gross);
        let vorher = schreibend(&leitung).len();
        let (z, fehler) = rufe(
            &dienst,
            "bibliothek_pflegen",
            json!({ "aktion": "playlist", "name": "Abend", "pfade": ["C:/musik/fuenf.wav"] }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(schreibend(&leitung).len(), vorher + 1);
        assert_eq!(
            schreibend(&leitung).last().unwrap().1["pfade"],
            json!(["C:/musik/fuenf.wav"])
        );
    }

    #[test]
    fn mcp_pult_pflegen_was_wegnimmt_geht_nur_mit_nachfrage() {
        let (dienst, leitung) = mit();
        for (args, wort) in [
            (
                json!({ "aktion": "bewerten", "pfad": "C:/musik/eins.wav", "sterne": 0 }),
                "trackWerteLoeschen",
            ),
            (
                json!({ "aktion": "farbe", "pfad": "C:/musik/eins.wav" }),
                "trackWerteLoeschen",
            ),
            (
                json!({ "aktion": "tempoTonart", "pfad": "C:/musik/eins.wav", "bpm": null }),
                "trackWerteLoeschen",
            ),
            (
                json!({ "aktion": "playlist", "name": "Abend", "pfade": [] }),
                "playlistLoeschen",
            ),
            (json!({ "aktion": "kiste", "name": "Neu" }), "kisteLoeschen"),
            (
                json!({ "aktion": "kiste", "name": "Schnell", "abfrage": "bpm:<90" }),
                "kisteErsetzen",
            ),
            (
                json!({ "aktion": "playlistUmbenennen", "name": "Abend", "neu": "Abend" }),
                "playlistLoeschen",
            ),
        ] {
            let text = rufe_text(&dienst, "bibliothek_pflegen", args.clone());
            assert!(
                text.contains("ueberschreiben") && text.contains(wort),
                "{args}: {text}"
            );
            let (z, fehler) = rufe(&dienst, "bibliothek_pflegen", args);
            assert!(fehler, "{z}");
        }
        for args in [
            json!({ "aktion": "bewerten", "pfad": "C:/musik/eins.wav", "sterne": 9 }),
            json!({ "aktion": "tempoTonart", "pfad": "C:/musik/eins.wav", "tonart": "13C" }),
            json!({ "aktion": "tagsDazu", "pfad": "C:/musik/fremd.wav", "tags": ["x"] }),
            json!({ "aktion": "loeschen" }),
            json!({ "aktion": "bewerten", "sterne": 3 }),
        ] {
            let (z, fehler) = rufe(&dienst, "bibliothek_pflegen", args.clone());
            assert!(fehler, "{args}: {z}");
        }
        assert!(schreibend(&leitung).is_empty(), "nichts geht hinaus");
    }

    #[test]
    fn mcp_pult_stapelanalyse_startet_einen_job_und_sieht_nach_bis_die_engine_fertig_ist() {
        let leitung = Puppenleitung::neu(bild_mit(2));
        // Erstes Trackereignis, danach echte Snapshots desselben Laufs.
        let laeuft = json!({ "type": "error", "id": 1, "code": "badRequest", "message": "Es läuft schon eine Stapelanalyse" });
        leitung.antwortet("libAnalyse", json!({ "type": "libAnalyseFortschritt", "id": 1, "lauf": 4, "pfad": "C:/a.wav", "name": "a.wav", "fertig": 1, "gesamt": 7, "bpm": 126.0 }));
        leitung.antwortet_nacheinander(
            "libList",
            vec![
                json!({ "type": "bibliothek", "analyse": { "lauf": 4, "laeuft": true, "fertig": 2, "gesamt": 7 } }),
                json!({ "type": "bibliothek", "analyse": { "lauf": 4, "laeuft": false, "fertig": 2, "gesamt": 7, "abgebrochen": true } }),
            ],
        );
        let abbruch = AtomicBool::new(true);
        let zwischen = std::sync::Mutex::new(Vec::new());
        let ergebnis = stapel_fahren(&leitung, Some(vec!["C:/a.wav".into()]), &abbruch, &|z| {
            zwischen.lock().unwrap().push(z);
        })
        .expect("fertig");
        assert_eq!(ergebnis["gesamt"], 7);
        assert_eq!(ergebnis["fertig"], 2);
        assert_eq!(
            ergebnis["abgebrochen"], true,
            "der Abbruch wurde gesendet: {ergebnis}"
        );
        assert_eq!(zwischen.lock().unwrap()[0]["bpm"], 126.0);
        let arten: Vec<String> = leitung.gesendet().into_iter().map(|(a, _)| a).collect();
        assert_eq!(
            arten,
            ["libAnalyse", "libAnalyseStop", "libList", "libList"]
        );
        assert_eq!(leitung.gesendet()[0].1, json!({ "pfade": ["C:/a.wav"] }));
        assert_eq!(leitung.gesendet()[1].1, json!({ "lauf": 4 }));
        assert_eq!(
            leitung.gesendet()[2].1,
            json!({ "nurLesen": true, "offset": 0, "limit": 1 })
        );
        // Eine Absage beim Start ist ein gescheiterter Job mit dem Satz der Engine.
        let leitung = Puppenleitung::neu(bild_mit(2));
        leitung.antwortet("libAnalyse", laeuft);
        let fehler = stapel_fahren(&leitung, None, &AtomicBool::new(false), &|_| {}).unwrap_err();
        assert!(fehler.contains("läuft schon"), "{fehler}");
        assert_eq!(
            leitung.gesendet()[0].1,
            json!({}),
            "ohne pfade: alle, denen etwas fehlt"
        );
    }

    #[test]
    fn mcp_bibliothek_umbenennen_ist_eine_cas_tat_und_fehlende_staende_sperren_schreiber() {
        let (dienst, leitung) = mit();
        let (z, fehler) = rufe(
            &dienst,
            "bibliothek_pflegen",
            json!({ "aktion": "playlistUmbenennen", "name": "Abend", "neu": "Morgen" }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(
            schreibend(&leitung),
            [(
                "libPlaylist".into(),
                json!({ "name": "Abend", "neu": "Morgen", "aktion": "umbenennen", "erwartet": "set-1" })
            )]
        );
        let mut alt = bib_ereignis();
        alt["tagStaende"] = Value::Null;
        alt["playlistNeuStand"] = Value::Null;
        leitung.antwortet("libList", alt);
        for args in [
            json!({ "aktion": "tagsDazu", "pfad": "C:/musik/eins.wav", "tags": ["neu"] }),
            json!({ "aktion": "playlist", "name": "Neu", "pfade": ["C:/musik/eins.wav"] }),
        ] {
            let (z, fehler) = rufe(&dienst, "bibliothek_pflegen", args);
            assert!(fehler, "{z}");
            assert_eq!(z["status"], "vertrag_fehlt");
        }
        assert_eq!(schreibend(&leitung).len(), 1);
    }

    #[test]
    fn mcp_stapeljob_uebernimmt_keinen_fremden_lauf() {
        let leitung = Puppenleitung::neu(bild_mit(2));
        leitung.antwortet("libAnalyse", json!({ "type": "libAnalyseFortschritt", "lauf": 4, "pfad": "a.wav", "fertig": 1, "gesamt": 7 }));
        leitung.antwortet("libList", json!({ "type": "bibliothek", "analyse": { "lauf": 5, "laeuft": true, "fertig": 0, "gesamt": 40 } }));
        let fehler = stapel_fahren(&leitung, None, &AtomicBool::new(false), &|_| {}).unwrap_err();
        assert!(fehler.contains("fremden Lauf"), "{fehler}");
        assert_eq!(leitung.gesendet().len(), 2);
        assert_eq!(leitung.gesendet()[1].0, "libList");
    }

    #[test]
    fn mcp_pult_stapelanalyse_als_werkzeug_gibt_eine_jobkennung_und_stopp_sendet_den_abbruch() {
        let (dienst, leitung) = mit();
        leitung.antwortet(
            "libAnalyse",
            json!({ "type": "libAnalyseFortschritt", "id": 1, "pfad": "", "name": "", "fertig": 0, "gesamt": 0 }),
        );
        let (z, fehler) = rufe(&dienst, "bibliothek_analyse", json!({ "aktion": "start" }));
        assert!(!fehler, "{z}");
        let id = z["jobId"].as_str().expect("jobId").to_string();
        // Der Job endet von selbst (Schlussereignis sofort).
        let mut stand = Value::Null;
        for _ in 0..200 {
            stand = rufe(&dienst, "job_status", json!({ "jobId": id })).0;
            if stand["status"] != "laeuft" {
                break;
            }
            std::thread::sleep(Duration::from_millis(10));
        }
        assert_eq!(stand["status"], "fertig", "{stand}");
        assert_eq!(stand["ergebnis"]["gesamt"], 0, "{stand}");
        let (z, fehler) = rufe(&dienst, "bibliothek_analyse", json!({ "aktion": "stopp" }));
        assert!(!fehler, "{z}");
        assert!(
            leitung
                .gesendet()
                .iter()
                .any(|(a, _)| a == "libAnalyseStop")
        );
        let (z, fehler) = rufe(
            &dienst,
            "bibliothek_analyse",
            json!({ "aktion": "start", "pfade": [] }),
        );
        assert!(fehler, "{z}");
    }
}
