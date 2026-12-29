//! Was am Pult, an der Bibliothek und an den Geräten nur mit Nachfrage geht —
//! weitere Aktionen des Werkzeugs `ueberschreiben`.
//!
//! Die Aktionen hängen am selben Werkzeug: `ueberschreiben` fragt dieses Modul
//! zuerst (`pult_ueberschreiben`), und `tools/list` bekommt Aktionen, Felder und
//! Beschreibung dazu (`werkzeugliste_ergaenzen`).
//!
//! Rechte. `ueberschreiben` verlangt `bearbeiten` und `spielen`.

use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::live::{
    Antwort, BIBLIOTHEK_FRIST, Setzung, bool_arg, deck_arg, im_bereich, kanal_aktiv, zahl_arg,
};
use crate::pult_bibliothek::{PFADE_MAX, listen_name, pflicht_text, text_liste};
use crate::pult_geraete::{aufnahme_schema_zusatz, geraet_finden, geraete_bild};
use crate::pult_mixer::{
    Plan, deck_sequenzer_belegt, kanal_belegt, nur_felder, raster_setzung, spiegel, spiegel_f,
    spiegel_text, tempoquelle, wort_arg,
};
use crate::zustand::{aktive_kanaele, bereinige, kuerzel};
use crate::{Dienst, Recht, name_taugt, werkzeug_fehler};

/// Die Aktionen, die dieses Modul dem Werkzeug `ueberschreiben` gibt.
pub const PULT_AKTIONEN: [&str; 22] = [
    "ausgabeGeraet",
    "kopfhoererGeraet",
    "boothGeraet",
    "mikrofonMithoeren",
    "engineBeenden",
    "pultLaden",
    "pultErsetzen",
    "startpult",
    "kanalzahlVerringern",
    "masterSchutz",
    "deckRaster",
    "deckSequenzerEntfernen",
    "bibliothekBereinigen",
    "playlistLoeschen",
    "playlistKuerzen",
    "kisteLoeschen",
    "kisteErsetzen",
    "tagsErsetzen",
    "trackWerteLoeschen",
    "exportAbbrechen",
    "titelmarkeBenennen",
    "titelmarkeLoeschen",
];

/// Welche davon zusätzlich das Recht `system` verlangen.
const MIT_SYSTEM: [&str; 8] = [
    "ausgabeGeraet",
    "kopfhoererGeraet",
    "boothGeraet",
    "mikrofonMithoeren",
    "engineBeenden",
    "pultLaden",
    "pultErsetzen",
    "startpult",
];

const FELDER: [&str; 21] = [
    "aktion",
    "marke",
    "geraet",
    "anlage",
    "kopfhoerer",
    "name",
    "anzahl",
    "limiterStufe",
    "modus",
    "driveDb",
    "qualitaet",
    "deck",
    "bpm",
    "ankerS",
    "art",
    "pfad",
    "pfade",
    "abfrage",
    "tags",
    "was",
    "exportId",
];

const WERTE: [&str; 4] = ["sterne", "farbe", "bpm", "tonart"];

/// Was `tools/list` am Werkzeug `ueberschreiben` und am Werkzeug `aufnahme`
/// dazubekommt.
pub(crate) fn werkzeugliste_ergaenzen(name: &str, eintrag: &mut Value) {
    let (aktionen, felder, satz, aktion_text): (Vec<&str>, Value, &str, &str) = match name {
        "ueberschreiben" => (
            PULT_AKTIONEN.to_vec(),
            json!({
                "geraet": { "type": ["string", "null"], "description": "Gerätename aus geraete_system (lesen); null: Standardgerät (Ausgabe) oder Weg aus (Kopfhörer, Booth)." },
                "anlage": { "type": "boolean", "description": "mikrofonMithoeren: das Mikrofon auf die Anlage." },
                "kopfhoerer": { "type": "boolean", "description": "mikrofonMithoeren: das Mikrofon in den Kopfhörer." },
                "name": { "type": "string", "description": "Name des Pults, der Playlist oder der Kiste." },
                "anzahl": { "type": "integer", "description": "kanalzahlVerringern: wie viele Kanäle bleiben." },
                "limiterStufe": { "type": "integer", "description": "masterSchutz: 0 bis 6." },
                "modus": { "type": "string", "enum": ["transparent", "saturator", "clipper", "legacy"] },
                "driveDb": { "type": "number", "description": "masterSchutz: 0 bis 24." },
                "qualitaet": { "type": "string", "enum": ["standard", "oversampled4x"] },
                "bpm": { "type": ["number", "null"], "description": "deckRaster: das Tempo von Hand; null stellt die Analyse wieder her." },
                "ankerS": { "type": "number" },
                "art": { "type": "string", "enum": ["manuell", "tap"] },
                "pfad": { "type": "string", "description": "Der Track." },
                "pfade": { "type": "array", "items": { "type": "string" }, "description": "playlistKuerzen: die Tracks, die herausgenommen werden." },
                "abfrage": { "type": "string" },
                "tags": { "type": "array", "items": { "type": "string" }, "description": "tagsErsetzen: die ganze neue Liste; leer nimmt alle weg." },
                "was": { "type": "array", "items": { "type": "string", "enum": WERTE }, "description": "trackWerteLoeschen: welche Werte des Tracks." },
                "exportId": { "type": "integer", "description": "exportAbbrechen: die Nummer aus zustand (exporte)." },
                "marke": { "type": "integer", "description": "titelmarkeBenennen, titelmarkeLoeschen: die Kennung aus bibliothek_pflegen (titelmarke)." }
            }),
            " Dazu am Pult (Beschreibung des Feldes aktion): Geräte der Ausgabe umstellen, \
             Mikrofon mithören, Engine beenden, Pult laden oder ersetzen, Kanäle abschalten, \
             Master-Schutz lockern, Raster und Deck-Sequenzer, Bibliothek bereinigen, Playlists, \
             Kisten, Schlagworte und Werte löschen, Export abbrechen.",
            " Pult: ausgabeGeraet, kopfhoererGeraet, boothGeraet stellen das Gerät um (geraet; \
             braucht system; die Ausgabe wird neu aufgebaut). mikrofonMithoeren legt das \
             Mikrofon auf anlage und/oder kopfhoerer (Rückkopplung möglich; system). \
             engineBeenden fährt die Engine geordnet herunter (system). pultLaden lädt ein \
             gesichertes Pult (name) über die ganze Mischung; pultErsetzen sichert das Pult \
             über einen vorhandenen name (beide system). startpult wählt das Pult, das die \
             Engine bei jedem Start einmal lädt, sobald die Ausgabe läuft (name; null: keins; \
             system). Jetzt ändert sich nichts. kanalzahlVerringern schaltet Kanäle ab \
             (anzahl), auch belegte - ihre Tracks werden entladen. masterSchutz lockert die \
             Master-Kette: limiterStufe tiefer, modus legacy, driveDb bis 24. deckRaster \
             ersetzt das Raster von Hand eines Decks (deck, bpm, ankerS) oder nimmt es zurück \
             (bpm null). deckSequenzerEntfernen stellt ein Deck auf seinen Track zurück; die \
             Muster seines Sequenzers sind weg. bibliothekBereinigen nimmt Einträge heraus, \
             deren Datei fehlt und an denen nichts Eigenes hängt (Sterne, Hotcues, Listen); alles \
             Übrige und das Zurückholen geht nur in der Bibliothek der Oberfläche. playlistLoeschen (name), playlistKuerzen (name, pfade), \
             kisteLoeschen (name), kisteErsetzen (name, abfrage). tagsErsetzen setzt die \
             Schlagworte eines Tracks (pfad, tags) neu. trackWerteLoeschen löscht sterne, \
             farbe, bpm oder tonart eines Tracks (pfad, was). exportAbbrechen bricht einen \
             laufenden Export ab (exportId); seine Teil-Dateien sind danach weg. \
             titelmarkeBenennen (pfad, marke, name) und titelmarkeLoeschen (pfad, marke) ändern \
             eine titelgebundene Marke auf jedem Deck und im Schnitt.",
        ),
        "aufnahme" => {
            let (aktionen, felder, satz) = aufnahme_schema_zusatz();
            (aktionen, felder, satz, "")
        }
        _ => return,
    };
    if let Some(liste) = eintrag
        .pointer_mut("/inputSchema/properties/aktion/enum")
        .and_then(Value::as_array_mut)
    {
        for aktion in &aktionen {
            if !liste.iter().any(|a| a == aktion) {
                liste.push(json!(aktion));
            }
        }
    }
    if !aktion_text.is_empty()
        && let Some(text) = eintrag
            .pointer("/inputSchema/properties/aktion/description")
            .and_then(Value::as_str)
            .map(|alt| format!("{alt}{aktion_text}"))
    {
        eintrag["inputSchema"]["properties"]["aktion"]["description"] = json!(text);
    }
    if let (Some(ziel), Some(neu)) = (
        eintrag
            .pointer_mut("/inputSchema/properties")
            .and_then(Value::as_object_mut),
        felder.as_object(),
    ) {
        for (feld, schema) in neu {
            ziel.entry(feld.clone()).or_insert_with(|| schema.clone());
        }
    }
    // Der Zusatz steht vor dem Recht: Die Beschreibung endet weiter mit ihm.
    if let Some(text) = eintrag.get("description").and_then(Value::as_str) {
        let neu = match text.rfind(" Recht: ") {
            Some(stelle) => format!("{}{satz}{}", &text[..stelle], &text[stelle..]),
            None => format!("{text}{satz}"),
        };
        eintrag["description"] = json!(neu);
    }
}

impl Dienst {
    /// Die Aktionen von `ueberschreiben`, die dieses Modul trägt. `None`: nicht seine.
    pub(crate) fn pult_ueberschreiben(&self, args: &Value) -> Option<Value> {
        let aktion = args.get("aktion").and_then(Value::as_str)?;
        if !PULT_AKTIONEN.contains(&aktion) {
            return None;
        }
        if MIT_SYSTEM.contains(&aktion) && !self.rechte.hat(Recht::System) {
            return Some(werkzeug_fehler(
                &format!(
                    "Diese Sitzung darf nicht system. Die Aktion {aktion} von ueberschreiben \
                     braucht die Rechte bearbeiten, spielen und system; gegeben sind: {}. Der \
                     Mensch erteilt es beim Start des Adapters mit --rechte system.",
                    self.rechte.liste().join(", ")
                ),
                self.mit_kopf("", None, "recht_fehlt", json!({ "recht": "system" })),
            ));
        }
        Some(match self.schutz_ausfuehren(aktion, args) {
            Ok(mut mehr) => {
                mehr["aktion"] = json!(aktion);
                self.werkzeug_ok("", None, "ok", mehr)
            }
            Err(fehler) => fehler,
        })
    }

    /// Ein `titelMarke` an die Engine; die Antwort `titelMarken` oder ein Fehler des
    /// Werkzeugs.
    fn titelmarke_befehl(&self, felder: Value) -> Result<Value, Value> {
        match self.sende_erwartet(
            "titelMarke",
            felder,
            &["titelMarken", "error"],
            BIBLIOTHEK_FRIST,
        ) {
            Ok(Antwort::Ok(ereignis)) => Ok(ereignis),
            Ok(Antwort::Absage { satz, .. }) => Err(self.live_fehler(&satz, "abgelehnt")),
            Err(fehler) => Err(self.leitung_fehler(&fehler)),
        }
    }

    fn schutz_ausfuehren(&self, aktion: &str, args: &Value) -> Result<Value, Value> {
        let ungueltig = |satz: String| self.live_fehler(&satz, "ungueltig");
        let Some(objekt) = args.as_object() else {
            return Err(ungueltig("ueberschreiben erwartet ein Objekt.".into()));
        };
        nur_felder(objekt, &FELDER, "ueberschreiben").map_err(ungueltig)?;
        let kurz = Duration::from_secs(5);
        match aktion {
            "ausgabeGeraet" | "kopfhoererGeraet" | "boothGeraet" => {
                let (befehl, abschnitt, vorher_feld) = match aktion {
                    "ausgabeGeraet" => ("setDevice", "ausgabe", "aktiv"),
                    "kopfhoererGeraet" => ("setCueDevice", "kopfhoerer", "cueAktiv"),
                    _ => ("setBoothDevice", "booth", "boothAktiv"),
                };
                let e = self.einstellungen_holen()?;
                let vorher = e.get(vorher_feld).cloned().unwrap_or(Value::Null);
                let felder = match args.get("geraet") {
                    Some(Value::Null) => json!({ "geraet": null }),
                    Some(Value::String(name)) if !name.is_empty() => {
                        let (name, endpunkt) =
                            geraet_finden(&e, "geraete", name).map_err(ungueltig)?;
                        let mut f = json!({ "geraet": name });
                        if let Some(id) = endpunkt {
                            f["endpunktId"] = json!(id);
                        }
                        f
                    }
                    _ => {
                        return Err(ungueltig(format!(
                            "{aktion} braucht geraet: den Namen aus geraete_system (lesen) oder \
                             null."
                        )));
                    }
                };
                // Der Aufbau wartet bis zu zehn Sekunden auf den Treiber.
                self.pult_befehl(befehl, felder, Duration::from_secs(30))?;
                let danach = self.einstellungen_holen()?;
                let bild = self.leitung_bild()?;
                let ganz = geraete_bild(&danach, &bild);
                let mut aus = json!({ "vorher": vorher, abschnitt: ganz[abschnitt] });
                if let Some(fehlt) = ganz.get("fehlt") {
                    aus["fehlt"] = fehlt.clone();
                }
                Ok(aus)
            }
            "mikrofonMithoeren" => {
                let anlage = bool_arg(args, "anlage")
                    .map_err(ungueltig)?
                    .unwrap_or(false);
                let kopfhoerer = bool_arg(args, "kopfhoerer")
                    .map_err(ungueltig)?
                    .unwrap_or(false);
                if !anlage && !kopfhoerer {
                    return Err(ungueltig(
                        "mikrofonMithoeren braucht anlage oder kopfhoerer mit true. Ausschalten \
                         geht ohne Nachfrage: geraete_system (mithoerenAus)."
                            .into(),
                    ));
                }
                self.pult_befehl(
                    "setMicMonitor",
                    json!({ "anlage": anlage, "kopfhoerer": kopfhoerer }),
                    kurz,
                )?;
                Ok(json!({ "mithoerenAnlage": anlage, "mithoerenKopfhoerer": kopfhoerer }))
            }
            "engineBeenden" => {
                if let Some(fremd) = objekt.keys().find(|k| k.as_str() != "aktion") {
                    return Err(ungueltig(format!("engineBeenden braucht kein {fremd}.")));
                }
                let bild = self.leitung_bild()?;
                let aufnahme = crate::aufnahme::laufend(&bild).is_some();
                self.pult_befehl("beenden", json!({}), kurz)?;
                Ok(json!({
                    "beendet": true,
                    "aufnahmeLief": aufnahme,
                    "hinweis": "Die Engine fährt herunter; eine laufende Aufnahme hat sie vorher \
                                geschlossen. Der Adapter verbindet sich von selbst wieder, \
                                sobald der Mensch sie neu startet."
                }))
            }
            "pultLaden" | "pultErsetzen" => {
                let name = pflicht_text(args, "name", aktion).map_err(ungueltig)?;
                if !name_taugt(&name) {
                    return Err(ungueltig(
                        "name besteht aus Buchstaben, Ziffern, Leerzeichen, _ und - und ist \
                         höchstens 64 Zeichen lang."
                            .into(),
                    ));
                }
                if aktion == "pultLaden" {
                    self.pult_befehl("pultLaden", json!({ "name": name }), kurz)?;
                    Ok(json!({
                        "name": name, "geladen": true,
                        "hinweis": "Die Mischung von vorher ist ersetzt; zustand zeigt, was gilt."
                    }))
                } else {
                    self.pult_befehl(
                        "pultSichern",
                        json!({ "name": name, "ueberschreiben": true }),
                        kurz,
                    )?;
                    Ok(json!({ "name": name, "gesichert": true }))
                }
            }
            "startpult" => {
                let name = match args.get("name") {
                    Some(Value::Null) => None,
                    Some(Value::String(n)) if name_taugt(n) => Some(n.clone()),
                    _ => {
                        return Err(ungueltig(
                            "startpult braucht name: den Namen eines gesicherten Pults \
                             (geraete_system, pultListe) oder null für keins."
                                .into(),
                        ));
                    }
                };
                let vorher = self.pultliste_holen()?["startpult"]
                    .as_str()
                    .map(|s| bereinige(s, 64));
                self.pult_befehl("pultStartSetzen", json!({ "name": name }), kurz)?;
                Ok(json!({
                    "startpult": name,
                    "vorher": vorher,
                    "hinweis": "Gilt ab dem nächsten Start der Engine: Sie lädt das Pult einmal, \
                                sobald die Ausgabe läuft."
                }))
            }
            "kanalzahlVerringern" => {
                let bild = self.leitung_bild()?;
                let aktive = aktive_kanaele(&bild);
                let Some(n) = args
                    .get("anzahl")
                    .and_then(Value::as_u64)
                    .and_then(|n| usize::try_from(n).ok())
                    .filter(|n| (1..aktive).contains(n))
                else {
                    return Err(ungueltig(format!(
                        "kanalzahlVerringern braucht anzahl: 1 bis {} (es laufen {aktive}). Mehr \
                         Kanäle stellt pult_einrichten.",
                        aktive.saturating_sub(1)
                    )));
                };
                let entladen: Vec<String> = (n..aktive)
                    .filter(|i| kanal_belegt(&bild, *i))
                    .map(kuerzel)
                    .collect();
                let mut plan = Plan::default();
                plan.setze("setKanaele", json!({ "anzahl": n }));
                plan.erwarte("kanalzahl", "m:/aktiveKanaele", json!(n));
                // Die fertige Antwort des Plans reist im Fehlerzweig (siehe pult_geraete.rs).
                Err(self.pult_ausfuehren(
                    &bild,
                    plan,
                    json!({ "aktion": aktion, "kanalzahl": n, "entladen": entladen }),
                ))
            }
            "masterSchutz" => {
                let bild = self.leitung_bild()?;
                let mut plan = Plan::default();
                let mut echo = Map::new();
                echo.insert("aktion".into(), json!(aktion));
                if let Some(stufe) = args.get("limiterStufe").filter(|w| !w.is_null()) {
                    let Some(stufe) = stufe.as_u64().filter(|s| *s <= 6) else {
                        return Err(ungueltig(
                            "limiterStufe ist eine ganze Zahl von 0 bis 6.".into(),
                        ));
                    };
                    echo.insert(
                        "limiterVorher".into(),
                        spiegel(&bild, "/limiter").cloned().unwrap_or(Value::Null),
                    );
                    plan.setze("setLimiter", json!({ "stufe": stufe }));
                    plan.erwarte("limiterStufe", "m:/limiter", json!(stufe));
                    echo.insert("limiterStufe".into(), json!(stufe));
                }
                let ausgang = ["modus", "driveDb", "qualitaet"]
                    .iter()
                    .any(|f| objekt.get(*f).is_some_and(|w| !w.is_null()));
                if ausgang {
                    let modi = ["transparent", "saturator", "clipper", "legacy"];
                    let modus = match wort_arg(args, "modus", &modi).map_err(ungueltig)? {
                        Some(m) => m,
                        None => spiegel_text(&bild, "/masterModus")
                            .unwrap_or_else(|| "transparent".into()),
                    };
                    let drive = match zahl_arg(args, "driveDb").map_err(ungueltig)? {
                        Some(d) => im_bereich("Drive", d, 0.0, 24.0, " dB").map_err(ungueltig)?,
                        None => spiegel_f(&bild, "/masterDriveDb").unwrap_or(0.0),
                    };
                    let qualitaet =
                        match wort_arg(args, "qualitaet", &["standard", "oversampled4x"])
                            .map_err(ungueltig)?
                        {
                            Some(q) => q,
                            None => spiegel_text(&bild, "/masterQualitaet")
                                .unwrap_or_else(|| "standard".into()),
                        };
                    echo.insert(
                        "ausgangVorher".into(),
                        json!({
                            "modus": spiegel(&bild, "/masterModus"),
                            "driveDb": spiegel(&bild, "/masterDriveDb"),
                        }),
                    );
                    plan.setze(
                        "setMasterAusgang",
                        json!({ "modus": modus, "driveDb": drive, "qualitaet": qualitaet }),
                    );
                    plan.erwarte("modus", "m:/masterModus", json!(modus));
                    plan.erwarte("driveDb", "m:/masterDriveDb", json!(drive));
                    echo.insert("modus".into(), json!(modus));
                    echo.insert("driveDb".into(), json!(drive));
                }
                if plan.setzungen.is_empty() {
                    return Err(ungueltig(
                        "masterSchutz braucht limiterStufe, modus, driveDb oder qualitaet.".into(),
                    ));
                }
                Err(self.pult_ausfuehren(&bild, plan, Value::Object(echo)))
            }
            "deckRaster" => {
                let (deck, index) = deck_arg(args, "deck").map_err(ungueltig)?;
                let bild = self.leitung_bild()?;
                kanal_aktiv(&bild, &deck, index).map_err(ungueltig)?;
                let mut raster = Map::new();
                for feld in ["bpm", "ankerS", "art"] {
                    if let Some(w) = objekt.get(feld) {
                        raster.insert(feld.into(), w.clone());
                    }
                }
                let vorher = tempoquelle(&bild, index).unwrap_or(Value::Null);
                let setzung: Setzung = raster_setzung(&bild, &deck, index, &Value::Object(raster))
                    .map_err(ungueltig)?;
                let gesetzt = setzung.felder.clone();
                match self.pult_sende(&setzung) {
                    Ok(Antwort::Ok(_)) => {}
                    Ok(Antwort::Absage { satz, .. }) => {
                        return Err(self.live_fehler(&satz, "abgelehnt"));
                    }
                    Err(fehler) => return Err(self.leitung_fehler(&fehler)),
                }
                Ok(json!({ "deck": deck, "vorher": vorher, "gesetzt": gesetzt }))
            }
            "deckSequenzerEntfernen" => {
                let (deck, index) = deck_arg(args, "deck").map_err(ungueltig)?;
                let bild = self.leitung_bild()?;
                kanal_aktiv(&bild, &deck, index).map_err(ungueltig)?;
                let war_belegt = deck_sequenzer_belegt(&bild, index);
                let mut plan = Plan::default();
                plan.setze("deckInhalt", json!({ "deck": deck, "inhalt": "track" }));
                plan.erwarte(
                    "inhalt",
                    &format!("s:/decks/{index}/inhalt"),
                    json!("track"),
                );
                Err(self.pult_ausfuehren(
                    &bild,
                    plan,
                    json!({ "aktion": aktion, "deck": deck, "warBelegt": war_belegt }),
                ))
            }
            "bibliothekBereinigen" => {
                let vorher = self.bibliothek_befehl("libList", json!({ "suche": "" }))?;
                let e = self.bibliothek_befehl("libClean", json!({ "aktion": "ohneAngaben" }))?;
                let mut aus = json!({
                    "vorher": vorher.get("gesamt").cloned().unwrap_or(Value::Null),
                    "gesamt": e.get("gesamt").cloned().unwrap_or(Value::Null),
                });
                if let Some(meldung) = e.get("meldung").and_then(Value::as_str) {
                    aus["meldung"] = json!(bereinige(meldung, 240));
                }
                Ok(aus)
            }
            "playlistLoeschen" | "playlistKuerzen" => {
                let name = listen_name(args, "name", aktion).map_err(ungueltig)?;
                let (vorher, erwartet) = self.playlist_kopf(&name)?;
                let Some(vorher) = vorher else {
                    return Err(self.live_fehler(
                        &format!("Eine Playlist {name:?} gibt es nicht."),
                        "nicht_gefunden",
                    ));
                };
                let weg: Vec<String> = if aktion == "playlistLoeschen" {
                    Vec::new()
                } else {
                    text_liste(args, "pfade", PFADE_MAX).map_err(ungueltig)?
                };
                let e = self.bibliothek_befehl("libPlaylist", json!({ "name": name, "pfade": weg,
                    "aktion": if aktion == "playlistLoeschen" { "loeschen" } else { "entfernen" }, "erwartet": erwartet }))?;
                let anzahl = if aktion == "playlistLoeschen" {
                    Some(0)
                } else {
                    e["playlists"]
                        .as_array()
                        .and_then(|p| p.iter().find(|p| p["name"] == name))
                        .and_then(|p| p["anzahl"].as_u64())
                };
                Ok(json!({ "name": name, "vorher": vorher, "anzahl": anzahl }))
            }
            "kisteLoeschen" | "kisteErsetzen" => {
                let name = listen_name(args, "name", aktion).map_err(ungueltig)?;
                let Some(vorher) = self.kiste_abfrage(&name)? else {
                    return Err(self.live_fehler(
                        &format!("Eine Kiste {name:?} gibt es nicht."),
                        "nicht_gefunden",
                    ));
                };
                let abfrage = if aktion == "kisteLoeschen" {
                    String::new()
                } else {
                    pflicht_text(args, "abfrage", aktion).map_err(ungueltig)?
                };
                self.bibliothek_befehl("libSmart", json!({ "name": name, "abfrage": abfrage }))?;
                Ok(json!({
                    "name": name, "vorher": bereinige(&vorher, 160),
                    "abfrage": abfrage, "geloescht": aktion == "kisteLoeschen"
                }))
            }
            "tagsErsetzen" => {
                let pfad = pflicht_text(args, "pfad", aktion).map_err(ungueltig)?;
                let tags = text_liste(args, "tags", 32).map_err(ungueltig)?;
                let eintrag = self.bibliothek_eintrag_von(&pfad)?.ok_or_else(|| {
                    self.live_fehler("Der Track steht nicht in der Bibliothek.", "nicht_gefunden")
                })?;
                let vorher = eintrag.get("tags").cloned();
                let erwartet = eintrag["tagStand"].as_str().ok_or_else(|| {
                    self.live_fehler(
                        "Die Engine nennt keinen atomaren Tagstand; gesendet wurde nichts.",
                        "vertrag_fehlt",
                    )
                })?;
                self.bibliothek_befehl(
                    "libTags",
                    json!({ "pfad": pfad, "tags": tags, "erwartet": erwartet }),
                )?;
                Ok(json!({ "pfad": pfad, "vorher": vorher, "tags": tags }))
            }
            "trackWerteLoeschen" => {
                let pfad = pflicht_text(args, "pfad", aktion).map_err(ungueltig)?;
                let was = text_liste(args, "was", 4).map_err(ungueltig)?;
                if was.is_empty() || was.iter().any(|w| !WERTE.contains(&w.as_str())) {
                    return Err(ungueltig(format!(
                        "was ist eine Liste aus: {}.",
                        WERTE.join(", ")
                    )));
                }
                let vorher = self.bibliothek_eintrag_von(&pfad)?.map(|e| {
                    json!({
                        "sterne": e.get("bewertung"), "farbe": e.get("farbe"),
                        "bpm": e.get("bpm"), "tonart": e.get("camelot"),
                    })
                });
                let hat = |wort: &str| was.iter().any(|w| w == wort);
                if hat("sterne") {
                    self.bibliothek_befehl("libRate", json!({ "pfad": pfad, "sterne": 0 }))?;
                }
                if hat("farbe") {
                    self.bibliothek_befehl("libColor", json!({ "pfad": pfad, "farbe": null }))?;
                }
                if hat("bpm") || hat("tonart") {
                    // `null` löscht, ein weggelassenes Feld bleibt.
                    let mut f = json!({ "pfad": pfad });
                    if hat("bpm") {
                        f["bpm"] = Value::Null;
                    }
                    if hat("tonart") {
                        f["camelot"] = Value::Null;
                    }
                    self.bibliothek_befehl("libSetzeAnalyse", f)?;
                }
                Ok(json!({ "pfad": pfad, "geloescht": was, "vorher": vorher }))
            }
            "titelmarkeBenennen" | "titelmarkeLoeschen" => {
                let pfad = pflicht_text(args, "pfad", aktion).map_err(ungueltig)?;
                let Some(marke) = args
                    .get("marke")
                    .and_then(Value::as_u64)
                    .and_then(|m| u32::try_from(m).ok())
                else {
                    return Err(ungueltig(format!(
                        "{aktion} braucht marke: die Kennung aus bibliothek_pflegen (titelmarke)."
                    )));
                };
                let name = if aktion == "titelmarkeBenennen" {
                    Some(pflicht_text(args, "name", aktion).map_err(ungueltig)?)
                } else {
                    None
                };
                let vorher = self.titelmarke_befehl(json!({ "pfad": pfad, "aktion": "lesen" }))?;
                let Some(alt) = vorher["marken"].as_array().and_then(|liste| {
                    liste
                        .iter()
                        .find(|m| m["id"].as_u64() == Some(u64::from(marke)))
                        .cloned()
                }) else {
                    return Err(self.live_fehler(
                        &format!("Die Marke {marke} gibt es an diesem Titel nicht."),
                        "nicht_gefunden",
                    ));
                };
                let mut felder = json!({ "pfad": pfad, "marke": marke });
                match name {
                    Some(name) => {
                        felder["aktion"] = json!("benennen");
                        felder["name"] = json!(name);
                    }
                    None => felder["aktion"] = json!("loeschen"),
                }
                let e = self.titelmarke_befehl(felder)?;
                Ok(json!({
                    "pfad": pfad,
                    "vorher": alt,
                    "marken": e.get("marken").cloned().unwrap_or_else(|| json!([])),
                    "decks": e.get("decks").cloned().unwrap_or_else(|| json!([])),
                    "speicherfehler": e.get("speicherfehler").cloned(),
                }))
            }
            _ => {
                let Some(nummer) = args.get("exportId").and_then(Value::as_u64) else {
                    return Err(ungueltig(
                        "exportAbbrechen braucht exportId: die Nummer aus zustand (exporte)."
                            .into(),
                    ));
                };
                match self.sende_erwartet(
                    "exportAbbrechen",
                    json!({ "exportId": nummer }),
                    &["exportAbbruch", "ok", "error"],
                    kurz,
                ) {
                    Ok(Antwort::Ok(e)) => {
                        let mut aus = json!({ "exportId": nummer });
                        if let Some(o) = e.as_object() {
                            for (feld, wert) in o {
                                if !["type", "id", "exportId"].contains(&feld.as_str()) {
                                    aus[feld] = wert.clone();
                                }
                            }
                        }
                        Ok(aus)
                    }
                    Ok(Antwort::Absage { satz, .. }) => Err(self.live_fehler(&satz, "abgelehnt")),
                    Err(fehler) => Err(self.leitung_fehler(&fehler)),
                }
            }
        }
    }
}

// ── Proben ────────────────────────────────────────────────────────────────

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Rechte;
    use crate::pult_bibliothek::tests::bib_ereignis;
    use crate::pult_geraete::tests::einstellungen;
    use crate::pult_mixer::tests::{pult_bild, pult_wirkung};
    use crate::testhilfe::{
        Puppenleitung, alle_rechte, dienst_mit_leitung, lade_deck, rechte_ohne, rufe, rufe_text,
    };
    use crate::ws::Bild;
    use std::sync::Arc;

    fn mit_rechten(bild: Bild, rechte: Rechte) -> (Dienst, Arc<Puppenleitung>) {
        let leitung = Arc::new(Puppenleitung::neu(bild));
        leitung.wirkt(pult_wirkung);
        leitung.antwortet("getSettings", einstellungen());
        for typ in [
            "libList",
            "libClean",
            "libPlaylist",
            "libSmart",
            "libTags",
            "libRate",
            "libColor",
            "libSetzeAnalyse",
        ] {
            leitung.antwortet(typ, bib_ereignis());
        }
        (dienst_mit_leitung(Arc::clone(&leitung), rechte), leitung)
    }

    fn mit(bild: Bild) -> (Dienst, Arc<Puppenleitung>) {
        mit_rechten(bild, alle_rechte())
    }

    fn schreibend(leitung: &Puppenleitung) -> Vec<(String, Value)> {
        leitung
            .gesendet()
            .into_iter()
            .filter(|(a, _)| a != "getSettings" && a != "libList")
            .collect()
    }

    #[test]
    fn mcp_pult_schutz_tools_list_nennt_die_aktionen_felder_und_bleibt_unter_der_kappung() {
        let (dienst, _) = mit(pult_bild(2));
        let liste = dienst.tools_list();
        let finde = |name: &str| {
            liste["tools"]
                .as_array()
                .unwrap()
                .iter()
                .find(|w| w["name"] == name)
                .unwrap_or_else(|| panic!("{name} fehlt"))
                .clone()
        };
        let u = finde("ueberschreiben");
        let aktionen = u["inputSchema"]["properties"]["aktion"]["enum"]
            .as_array()
            .unwrap();
        for aktion in PULT_AKTIONEN {
            assert!(
                aktionen.iter().any(|a| a == aktion),
                "{aktion} fehlt im Schema"
            );
        }
        // Die übrigen Aktionen stehen daneben.
        for aktion in crate::ueberschreiben::AKTIONEN {
            assert!(
                aktionen.iter().any(|a| a == aktion),
                "{aktion} ist verloren"
            );
        }
        assert!(u["inputSchema"]["properties"]["exportId"].is_object());
        let text = u["description"].as_str().unwrap();
        assert!(text.ends_with("Recht: bearbeiten und spielen."), "{text}");
        // Die Beschreibung ist an einer Stelle gefasst und nennt die Aktion beim Namen.
        assert!(text.contains("engineBeenden"), "{text}");
        assert!(
            text.chars().count() < 2048,
            "{} Zeichen",
            text.chars().count()
        );
        // Jede Aktion steht in der Beschreibung des Feldes aktion.
        let feldtext = u["inputSchema"]["properties"]["aktion"]["description"]
            .as_str()
            .unwrap();
        for aktion in PULT_AKTIONEN {
            assert!(feldtext.contains(aktion), "{aktion} ist nicht beschrieben");
        }
        let a = finde("aufnahme");
        let aktionen = a["inputSchema"]["properties"]["aktion"]["enum"]
            .as_array()
            .unwrap();
        for aktion in [
            "start",
            "marke",
            "stopp",
            "inBibliothek",
            "aufDeck",
            "autoStart",
        ] {
            assert!(
                aktionen.iter().any(|x| x == aktion),
                "{aktion} fehlt: {aktionen:?}"
            );
        }
        let text = a["description"].as_str().unwrap();
        assert!(text.ends_with("Recht: aufnehmen."), "{text}");
        assert!(
            text.chars().count() < 2048,
            "{} Zeichen",
            text.chars().count()
        );
        // Kein anderes Werkzeug ist angefasst.
        assert!(
            !finde("zustand")["description"]
                .as_str()
                .unwrap()
                .contains("Dazu am Pult")
        );
    }

    #[test]
    fn mcp_pult_schutz_geraete_pulte_und_beenden_brauchen_system() {
        let (dienst, leitung) = mit_rechten(pult_bild(2), rechte_ohne(Recht::System));
        for args in [
            json!({ "aktion": "ausgabeGeraet", "geraet": "Kopfhoerer (BT)" }),
            json!({ "aktion": "kopfhoererGeraet", "geraet": null }),
            json!({ "aktion": "boothGeraet", "geraet": null }),
            json!({ "aktion": "mikrofonMithoeren", "anlage": true }),
            json!({ "aktion": "engineBeenden" }),
            json!({ "aktion": "pultLaden", "name": "Abend" }),
            json!({ "aktion": "pultErsetzen", "name": "Abend" }),
            json!({ "aktion": "startpult", "name": "Abend" }),
        ] {
            let (z, fehler) = rufe(&dienst, "ueberschreiben", args.clone());
            assert!(fehler, "{args}: {z}");
            assert_eq!(z["status"], "recht_fehlt", "{z}");
            assert_eq!(z["recht"], "system", "{z}");
        }
        assert!(
            leitung.gesendet().is_empty(),
            "ohne system geht nichts hinaus"
        );
        // Ohne spielen oder bearbeiten bleibt es beim Recht des Werkzeugs.
        for fehlend in [Recht::Spielen, Recht::Bearbeiten] {
            let (dienst, leitung) = mit_rechten(pult_bild(2), rechte_ohne(fehlend));
            let (z, fehler) = rufe(
                &dienst,
                "ueberschreiben",
                json!({ "aktion": "engineBeenden" }),
            );
            assert!(fehler, "{z}");
            assert_eq!(z["recht"], fehlend.wort(), "{z}");
            assert!(leitung.gesendet().is_empty());
        }
    }

    #[test]
    fn mcp_pult_schutz_geraete_und_system_senden_den_befehl_des_protokolls() {
        let (dienst, leitung) = mit(pult_bild(2));
        for args in [
            json!({ "aktion": "ausgabeGeraet", "geraet": "Kopfhoerer (BT)" }),
            json!({ "aktion": "kopfhoererGeraet", "geraet": "Lautsprecher (USB)" }),
            json!({ "aktion": "boothGeraet", "geraet": null }),
            json!({ "aktion": "mikrofonMithoeren", "kopfhoerer": true }),
            json!({ "aktion": "pultLaden", "name": "Abend" }),
            json!({ "aktion": "pultErsetzen", "name": "Abend" }),
            json!({ "aktion": "engineBeenden" }),
        ] {
            let (z, fehler) = rufe(&dienst, "ueberschreiben", args.clone());
            assert!(!fehler, "{args}: {z}");
            assert_eq!(z["aktion"], args["aktion"], "{z}");
        }
        assert_eq!(
            schreibend(&leitung),
            [
                (
                    "setDevice".to_string(),
                    json!({ "geraet": "Kopfhoerer (BT)", "endpunktId": "aus-2" })
                ),
                (
                    "setCueDevice".to_string(),
                    json!({ "geraet": "Lautsprecher (USB)", "endpunktId": "aus-1" })
                ),
                ("setBoothDevice".to_string(), json!({ "geraet": null })),
                (
                    "setMicMonitor".to_string(),
                    json!({ "anlage": false, "kopfhoerer": true })
                ),
                ("pultLaden".to_string(), json!({ "name": "Abend" })),
                (
                    "pultSichern".to_string(),
                    json!({ "name": "Abend", "ueberschreiben": true })
                ),
                ("beenden".to_string(), json!({})),
            ]
        );
        // Ein Gerät, das nicht in der Liste steht, geht nicht hinaus.
        let vorher = schreibend(&leitung).len();
        for args in [
            json!({ "aktion": "ausgabeGeraet", "geraet": "Erfunden" }),
            json!({ "aktion": "ausgabeGeraet" }),
            json!({ "aktion": "mikrofonMithoeren" }),
            json!({ "aktion": "engineBeenden", "name": "x" }),
            json!({ "aktion": "pultLaden", "name": "../x" }),
        ] {
            let (z, fehler) = rufe(&dienst, "ueberschreiben", args.clone());
            assert!(fehler, "{args}: {z}");
        }
        assert_eq!(schreibend(&leitung).len(), vorher);
    }

    /// Ohne name, mit Pfadzeichen oder einer Zahl geht nichts hinaus.
    #[test]
    fn mcp_pult_schutz_startpult_setzen_abwaehlen_und_vorher() {
        let (dienst, leitung) = mit(pult_bild(2));
        // Die Rückfallantwort `ok` der Puppe passt nicht zu `pultListe`.
        leitung.antwortet(
            "pultListe",
            json!({ "type": "pultListe", "id": 1, "namen": ["Abend"], "startpult": "Probe" }),
        );
        let gesetzt = || -> Vec<Value> {
            leitung
                .gesendet()
                .into_iter()
                .filter(|(typ, _)| typ == "pultStartSetzen")
                .map(|(_, felder)| felder)
                .collect()
        };
        let (z, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "startpult", "name": "Abend" }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(z["aktion"], "startpult", "{z}");
        assert_eq!(z["startpult"], "Abend", "{z}");
        assert_eq!(z["vorher"], "Probe", "{z}");
        let (z, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "startpult", "name": null }),
        );
        assert!(!fehler, "{z}");
        assert!(z["startpult"].is_null(), "{z}");
        assert_eq!(
            gesetzt(),
            [json!({ "name": "Abend" }), json!({ "name": null })]
        );
        for args in [
            json!({ "aktion": "startpult" }),
            json!({ "aktion": "startpult", "name": "../x" }),
            json!({ "aktion": "startpult", "name": 5 }),
        ] {
            let (z, fehler) = rufe(&dienst, "ueberschreiben", args.clone());
            assert!(fehler, "{args}: {z}");
        }
        assert_eq!(gesetzt().len(), 2, "nichts weiter ging hinaus");
    }

    #[test]
    fn mcp_pult_schutz_pult_kanaele_master_raster_und_decksequenzer() {
        let mut bild = pult_bild(4);
        lade_deck(&mut bild, 3, "vier.wav", false);
        lade_deck(&mut bild, 0, "eins.wav", false);
        bild.tracks[0] = Some(json!({
            "generation": 3, "tempoQuelle": { "art": "manuell", "bpm": 120.0, "anchorS": 0.0 }
        }));
        bild.status["decks"][2]["inhalt"] = json!("sequenzer");
        bild.status["decks"][2]["sequenzer"] =
            json!({ "belegungPlaetze": [5, 0, 0, 0, 0, 0, 0, 0] });
        let (dienst, leitung) = mit(bild);
        let (z, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "deckRaster", "deck": "a", "bpm": null }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(z["vorher"]["bpm"], 120.0, "{z}");
        let (z, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "deckSequenzerEntfernen", "deck": "c" }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(z["gesetzt"]["warBelegt"], true, "{z}");
        let (z, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "masterSchutz", "limiterStufe": 0, "modus": "legacy", "driveDb": 18 }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(z["gesetzt"]["limiterVorher"], 2, "{z}");
        let (z, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "kanalzahlVerringern", "anzahl": 2 }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(z["gesetzt"]["entladen"], json!(["c", "d"]), "{z}");
        assert_eq!(
            schreibend(&leitung),
            [
                (
                    "setDeckTempo".to_string(),
                    json!({ "deck": "a", "quelleVersion": 3, "bpm": null, "anchorS": 0.0, "art": "manuell" })
                ),
                (
                    "deckInhalt".to_string(),
                    json!({ "deck": "c", "inhalt": "track" })
                ),
                ("setLimiter".to_string(), json!({ "stufe": 0 })),
                (
                    "setMasterAusgang".to_string(),
                    json!({ "modus": "legacy", "driveDb": 18.0, "qualitaet": "standard" })
                ),
                ("setKanaele".to_string(), json!({ "anzahl": 2 })),
            ]
        );
        let vorher = schreibend(&leitung).len();
        for args in [
            json!({ "aktion": "kanalzahlVerringern", "anzahl": 9 }),
            json!({ "aktion": "masterSchutz" }),
            json!({ "aktion": "masterSchutz", "driveDb": 30 }),
            json!({ "aktion": "deckRaster", "deck": "b", "bpm": 120 }),
            json!({ "aktion": "deckRaster", "deck": "a", "bpm": 900 }),
        ] {
            let (z, fehler) = rufe(&dienst, "ueberschreiben", args.clone());
            assert!(fehler, "{args}: {z}");
        }
        assert_eq!(schreibend(&leitung).len(), vorher);
    }

    #[test]
    fn mcp_pult_schutz_bibliothek_loeschen_und_ersetzen() {
        let (dienst, leitung) = mit(pult_bild(2));
        for args in [
            json!({ "aktion": "bibliothekBereinigen" }),
            json!({ "aktion": "playlistKuerzen", "name": "Abend", "pfade": ["c:\\musik\\ZWEI.wav"] }),
            json!({ "aktion": "playlistLoeschen", "name": "Abend" }),
            json!({ "aktion": "kisteErsetzen", "name": "Schnell", "abfrage": "bpm:>=150" }),
            json!({ "aktion": "kisteLoeschen", "name": "Schnell" }),
            json!({ "aktion": "tagsErsetzen", "pfad": "C:/musik/eins.wav", "tags": [] }),
            json!({ "aktion": "trackWerteLoeschen", "pfad": "C:/musik/eins.wav", "was": ["sterne", "farbe", "tonart"] }),
        ] {
            let (z, fehler) = rufe(&dienst, "ueberschreiben", args.clone());
            assert!(!fehler, "{args}: {z}");
        }
        assert_eq!(
            schreibend(&leitung),
            [
                ("libClean".to_string(), json!({ "aktion": "ohneAngaben" })),
                (
                    "libPlaylist".to_string(),
                    json!({ "name": "Abend", "pfade": ["c:\\musik\\ZWEI.wav"], "aktion": "entfernen", "erwartet": "set-1" })
                ),
                (
                    "libPlaylist".to_string(),
                    json!({ "name": "Abend", "pfade": [], "aktion": "loeschen", "erwartet": "set-1" })
                ),
                (
                    "libSmart".to_string(),
                    json!({ "name": "Schnell", "abfrage": "bpm:>=150" })
                ),
                (
                    "libSmart".to_string(),
                    json!({ "name": "Schnell", "abfrage": "" })
                ),
                (
                    "libTags".to_string(),
                    json!({ "pfad": "C:/musik/eins.wav", "tags": [], "erwartet": "tag-1" })
                ),
                (
                    "libRate".to_string(),
                    json!({ "pfad": "C:/musik/eins.wav", "sterne": 0 })
                ),
                (
                    "libColor".to_string(),
                    json!({ "pfad": "C:/musik/eins.wav", "farbe": null })
                ),
                // bpm fehlt: Das Tempo bleibt.
                (
                    "libSetzeAnalyse".to_string(),
                    json!({ "pfad": "C:/musik/eins.wav", "camelot": null })
                ),
            ]
        );
        let vorher = schreibend(&leitung).len();
        for args in [
            json!({ "aktion": "playlistLoeschen", "name": "Gibt es nicht" }),
            json!({ "aktion": "kisteLoeschen", "name": "Gibt es nicht" }),
            json!({ "aktion": "trackWerteLoeschen", "pfad": "C:/musik/eins.wav", "was": ["titel"] }),
            json!({ "aktion": "exportAbbrechen" }),
        ] {
            let (z, fehler) = rufe(&dienst, "ueberschreiben", args.clone());
            assert!(fehler, "{args}: {z}");
        }
        assert_eq!(schreibend(&leitung).len(), vorher);
        // Die Engine prüft Teiloperation und CAS unter demselben Schloss.
        leitung.antwortet("libPlaylist", json!({ "type": "error", "id": 1, "code": "badRequest", "message": "Keiner der genannten Pfade steht in der Playlist" }));
        let (z, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "playlistKuerzen", "name": "Abend", "pfade": ["C:/fremd.wav"] }),
        );
        assert!(fehler, "{z}");
        assert_eq!(schreibend(&leitung).last().unwrap().1["erwartet"], "set-1");
        // exportAbbrechen reicht die Nummer durch.
        leitung.antwortet(
            "exportAbbrechen",
            json!({ "type": "exportAbbruch", "id": 1, "exportId": 7, "angenommen": true }),
        );
        let (z, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "exportAbbrechen", "exportId": 7 }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(z["angenommen"], true, "{z}");
    }

    #[test]
    fn mcp_pult_schutz_titelmarke_benennen_und_loeschen() {
        let (dienst, leitung) = mit(pult_bild(2));
        leitung.antwortet(
            "titelMarke",
            json!({
                "type": "titelMarken", "id": 1, "pfad": "C:\\musik\\eins.wav",
                "marken": [{ "id": 3, "name": "Drop", "s": 61.5 }], "decks": ["a"]
            }),
        );
        let (z, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "titelmarkeBenennen", "pfad": "C:/musik/eins.wav", "marke": 3, "name": "Break" }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(z["vorher"]["name"], "Drop", "{z}");
        assert_eq!(z["aktion"], "titelmarkeBenennen", "{z}");
        let (z, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "titelmarkeLoeschen", "pfad": "C:/musik/eins.wav", "marke": 3 }),
        );
        assert!(!fehler, "{z}");
        let titel: Vec<Value> = leitung
            .gesendet()
            .into_iter()
            .filter(|(typ, _)| typ == "titelMarke")
            .map(|(_, f)| f)
            .collect();
        assert_eq!(
            titel,
            [
                json!({ "pfad": "C:/musik/eins.wav", "aktion": "lesen" }),
                json!({ "pfad": "C:/musik/eins.wav", "marke": 3, "aktion": "benennen", "name": "Break" }),
                json!({ "pfad": "C:/musik/eins.wav", "aktion": "lesen" }),
                json!({ "pfad": "C:/musik/eins.wav", "marke": 3, "aktion": "loeschen" }),
            ]
        );
        // Unbekannte Kennung, fehlende Felder: nur gelesen, nichts geändert.
        for args in [
            json!({ "aktion": "titelmarkeLoeschen", "pfad": "C:/musik/eins.wav", "marke": 9 }),
            json!({ "aktion": "titelmarkeLoeschen", "pfad": "C:/musik/eins.wav" }),
            json!({ "aktion": "titelmarkeBenennen", "pfad": "C:/musik/eins.wav", "marke": 3 }),
            json!({ "aktion": "titelmarkeBenennen", "marke": 3, "name": "x" }),
        ] {
            let (z, fehler) = rufe(&dienst, "ueberschreiben", args.clone());
            assert!(fehler, "{args}: {z}");
        }
        let aendernd = leitung
            .gesendet()
            .into_iter()
            .filter(|(typ, f)| typ == "titelMarke" && f["aktion"] != "lesen")
            .count();
        assert_eq!(aendernd, 2);
    }

    #[test]
    fn mcp_pult_schutz_die_alten_aktionen_gehen_weiter_ihren_weg() {
        // Kontrolle: Eine Aktion, die diesem Modul nicht gehört, landet beim allgemeinen
        // Planer - und der kennt die Felder dieses Moduls nicht.
        let (dienst, _) = mit(pult_bild(2));
        let text = rufe_text(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "musterLeeren" }),
        );
        assert!(text.contains("platz"), "{text}");
        let text = rufe_text(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "gibtEsNicht" }),
        );
        assert!(text.contains("kennt ueberschreiben nicht"), "{text}");
    }
}
