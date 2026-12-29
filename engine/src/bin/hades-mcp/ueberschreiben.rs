//! Vier, eine fünfte: eine Aufnahme beenden, die der Adapter nicht selbst gestartet hat
//! (`aufnahmeStoppen`; die eigene beendet das Werkzeug `aufnahme`, siehe `aufnahme.rs`).
//!
//! Die vier Taten.
//!
//! Warum ein eigenes Werkzeug.
//!
//! Das Kennzeichen ist eine Bitte an den Host, kein Schloss des Adapters. Ein Host, der es
//! nicht kennt, ruft das Werkzeug wie jedes andere.

use serde_json::{Value, json};

use crate::Dienst;
use crate::aufnahme::laufend;
use crate::hotcue::Hotcues;
use crate::live::{Antwort, DECKS, Setzung, WIRKUNG_FRIST, deck_arg, kanal_aktiv};
use crate::sequenzer::sequenzer_bild;
use crate::sequenzer_muster::{Belegung, plaetze_im_status};
use crate::ws::Bild;
use crate::zaehlung::{HOTCUE, PLATZ};
use crate::zustand::{deck_bild, hotcues_des_decks, runde};

/// Die sechs Aktionen.
pub const AKTIONEN: [&str; 6] = [
    "hotcueErsetzen",
    "hotcueLoeschen",
    "musterLeeren",
    "musterKopieren",
    "aufnahmeStoppen",
    "sequenzerKlangLaden",
];

const FELDER: [&str; 10] = [
    "aktion", "deck", "hotcue", "platz", "von", "nach", "projekt", "seqDeck", "starten", "abTakt",
];

/// Die Felder von `sequenzerKlangLaden` (ausser `aktion`): Sie gehen an
/// `sequenzer_projekt` weiter, das sie prüft.
const KLANG_FELDER: [&str; 4] = ["projekt", "seqDeck", "starten", "abTakt"];

pub fn schema_ueberschreiben() -> Value {
    json!({
        "type": "object",
        "properties": {
            "aktion": {
                "type": "string",
                "enum": AKTIONEN,
                "description": "hotcueErsetzen: den Hotcue (deck, hotcue) an die AKTUELLE Position \
                                des Decks setzen, auch wenn er belegt ist. hotcueLoeschen: den \
                                Hotcue (deck, hotcue) löschen. musterLeeren: alle Noten des \
                                Musters (platz) löschen. musterKopieren: das Muster von auf \
                                das Muster nach kopieren; was dort stand, ist weg. Beide gelten \
                                dem Stück im Studio (dort nimmt es Strg + Z zurück), sonst, oder \
                                mit seqDeck raster, dem alten Raster. \
                                aufnahmeStoppen: die laufende Aufnahme beenden, auch wenn du \
                                sie nicht selbst gestartet hast (kein weiteres Feld). \
                                sequenzerKlangLaden: den GESPEICHERTEN Klang eines Projekts \
                                (projekt) an eine Sequenzer-Adresse (seqDeck) laden und es \
                                dort bereitstellen - ersetzt Klänge, Stimmenzahl, Kanalzug, \
                                Tempo, Swing und Clips, die dort stehen."
            },
            "projekt": {
                "type": "string",
                "description": "sequenzerKlangLaden: der gespeicherte Projektname."
            },
            "seqDeck": {
                "type": "string",
                "description": "sequenzerKlangLaden: global (Vorgabe) oder a bis p. Die Adresse \
                                muss gestoppt sein."
            },
            "starten": {
                "type": "boolean",
                "description": "sequenzerKlangLaden: nach dem Laden starten; Vorgabe false."
            },
            "abTakt": {
                "type": "number",
                "description": "sequenzerKlangLaden: Position in Takten ab 0."
            },
            "deck": {
                "type": "string",
                "enum": DECKS,
                "description": "Für hotcueErsetzen und hotcueLoeschen: das Deck."
            },
            "hotcue": {
                "type": "integer",
                "description": "Welcher Hotcue, 1 bis 8 - gezählt wie die Pads am Pult."
            },
            "platz": {
                "type": "integer",
                "description": "musterLeeren: welcher Muster-Platz, 1 bis 8 (\"Muster 1\" bis \
                                \"Muster 8\" am Pult). Er muss genannt werden."
            },
            "von": { "type": "integer", "description": "musterKopieren: Quelle, Platz 1 bis 8." },
            "nach": {
                "type": "integer",
                "description": "musterKopieren: Ziel, Platz 1 bis 8 - es wird überschrieben."
            }
        },
        "required": ["aktion"]
    })
}

/// Der geprüfte Aufruf. Plätze und Hotcues sind hier schon der Index der Engine.
#[derive(Debug, Clone, PartialEq)]
pub enum Tat {
    Hotcue {
        deck: String,
        index: usize,
        platz: usize,
        loeschen: bool,
    },
    MusterLeeren {
        platz: usize,
    },
    MusterKopieren {
        von: usize,
        nach: usize,
    },
    /// Die laufende Aufnahme beenden, wem auch immer sie gehört.
    AufnahmeStoppen,
    /// Den gespeicherten Klang eines Projekts an eine Sequenzer-Adresse laden. Die
    /// Argumente gehen an `sequenzer_projekt` weiter.
    SequenzerKlangLaden {
        args: Value,
    },
}

/// Zerlegt einen Aufruf und prüft ihn, bevor etwas gesendet wird.
pub fn plane(args: &Value) -> Result<Tat, String> {
    let Some(objekt) = args.as_object() else {
        return Err(format!(
            "ueberschreiben erwartet ein Objekt mit aktion: {}.",
            AKTIONEN.join(", ")
        ));
    };
    if let Some(fremd) = objekt.keys().find(|k| !FELDER.contains(&k.as_str())) {
        return Err(format!(
            "ueberschreiben kennt {fremd:?} nicht. Erlaubt sind {}.",
            FELDER.join(", ")
        ));
    }
    let Some(aktion) = objekt.get("aktion").and_then(Value::as_str) else {
        return Err(format!(
            "ueberschreiben braucht aktion: {}.",
            AKTIONEN.join(", ")
        ));
    };
    let feld = |wort: &str, wozu: &str| -> Result<&Value, String> {
        objekt
            .get(wort)
            .filter(|w| !w.is_null())
            .ok_or_else(|| format!("{aktion} braucht {wort}: {wozu}."))
    };
    match aktion {
        "hotcueErsetzen" | "hotcueLoeschen" => {
            let (deck, index) = deck_arg(args, "deck")?;
            let platz = HOTCUE.index_aus(
                feld(
                    "hotcue",
                    &format!("welcher Hotcue, {} wie am Pult", HOTCUE.bereich()),
                )?,
                "hotcue",
            )?;
            Ok(Tat::Hotcue {
                deck,
                index,
                platz,
                loeschen: aktion == "hotcueLoeschen",
            })
        }
        "musterLeeren" => {
            // Der Platz wird genannt, nie erraten.
            let platz = PLATZ.index_aus(
                feld(
                    "platz",
                    &format!("welcher Muster-Platz, {} wie am Pult", PLATZ.bereich()),
                )?,
                "platz",
            )?;
            Ok(Tat::MusterLeeren { platz })
        }
        "musterKopieren" => {
            let wozu = format!("ein Muster-Platz, {} wie am Pult", PLATZ.bereich());
            let von = PLATZ.index_aus(feld("von", &wozu)?, "von")?;
            let nach = PLATZ.index_aus(feld("nach", &wozu)?, "nach")?;
            if von == nach {
                return Err(
                    "musterKopieren: Ein Platz auf sich selbst kopiert bleibt derselbe.".into(),
                );
            }
            Ok(Tat::MusterKopieren { von, nach })
        }
        "aufnahmeStoppen" => {
            // `recStop` trägt kein Feld und beendet alle laufenden Aufnahmen; ein Feld
            // daneben wäre ein Irrtum darüber, was hier geschieht.
            if let Some(fremd) = objekt.keys().find(|k| k.as_str() != "aktion") {
                return Err(format!(
                    "aufnahmeStoppen braucht kein {fremd}: Es beendet die laufende Aufnahme."
                ));
            }
            Ok(Tat::AufnahmeStoppen)
        }
        "sequenzerKlangLaden" => {
            if let Some(fremd) = objekt
                .keys()
                .find(|k| k.as_str() != "aktion" && !KLANG_FELDER.contains(&k.as_str()))
            {
                return Err(format!(
                    "sequenzerKlangLaden kennt {fremd} nicht. Erlaubt sind {}.",
                    KLANG_FELDER.join(", ")
                ));
            }
            feld("projekt", "der gespeicherte Projektname")?;
            // Dieselben Felder, mit der Aktion des Werkzeugs, das sie prüft.
            let mut weiter = objekt.clone();
            weiter.insert("aktion".to_string(), json!("aktivieren"));
            Ok(Tat::SequenzerKlangLaden {
                args: Value::Object(weiter),
            })
        }
        sonst => Err(format!(
            "Die Aktion {sonst:?} kennt ueberschreiben nicht. Erlaubt sind {}.",
            AKTIONEN.join(", ")
        )),
    }
}

/// Das Wort eines Platzes im Statusbericht (`belegungPlaetze`).
fn platz_wort(bild: &Bild, platz: usize) -> Option<u64> {
    crate::beat::mask_word(&bild.status["sequenzer"], "belegungPlaetze", Some(platz))
}

/// Die Auskunft für die Antwort: `true`, `false` oder `"unbekannt"`.
fn belegt_wert(belegung: &Belegung, platz: usize) -> Value {
    match belegung.belegt(platz) {
        Some(belegt) => json!(belegt),
        None => json!("unbekannt"),
    }
}

impl Dienst {
    pub(crate) fn ueberschreiben(&self, args: &Value) -> Value {
        if args["aktion"] == "sequenzerQuelleErsetzen" {
            return self.sequenzer_quelle_ersetzen(args);
        }
        if let Some(antwort) = self.pult_ueberschreiben(args) {
            return antwort;
        }
        // Alles prüfen, bevor etwas hinausgeht.
        let tat = match plane(args) {
            Ok(tat) => tat,
            Err(satz) => return self.live_fehler(&satz, "ungueltig"),
        };
        if let Tat::SequenzerKlangLaden { args } = &tat {
            return self.sequenzer_projekt_mit(args, true);
        }
        let bild = match self.leitung_bild() {
            Ok(bild) => bild,
            Err(fehler) => return fehler,
        };
        match tat {
            Tat::Hotcue {
                deck,
                index,
                platz,
                loeschen,
            } => self.hotcue_ueberschreiben(&bild, &deck, index, platz, loeschen),
            Tat::MusterLeeren { platz } => self.muster_leeren(&bild, platz),
            Tat::MusterKopieren { von, nach } => self.muster_kopieren(&bild, von, nach),
            Tat::AufnahmeStoppen => self.aufnahme_ueberschreiben(&bild),
            Tat::SequenzerKlangLaden { args } => self.sequenzer_projekt_mit(&args, true),
        }
    }

    /// Läuft keine, geht nichts hinaus.
    fn aufnahme_ueberschreiben(&self, bild: &Bild) -> Value {
        if laufend(bild).is_none() {
            return self.werkzeug_ok(
                "",
                None,
                "ok",
                json!({
                    "aktion": "aufnahmeStoppen",
                    "gesendet": 0,
                    "laeuft": false,
                    "hinweis": "Es lief keine Aufnahme: Es gab nichts zu beenden, gesendet \
                                wurde nichts.",
                }),
            );
        }
        self.aufnahme_beenden(bild, "aufnahmeStoppen")
    }

    fn hotcue_ueberschreiben(
        &self,
        bild: &Bild,
        deck: &str,
        index: usize,
        platz: usize,
        loeschen: bool,
    ) -> Value {
        if let Err(satz) = kanal_aktiv(bild, deck, index) {
            return self.live_fehler(&satz, "kanal_inaktiv");
        }
        let hat_track = bild.status["decks"]
            .get(index)
            .is_some_and(|d| d["hatTrack"] == true);
        if !hat_track {
            return self.live_fehler(
                &format!("Auf Deck {deck} liegt kein Track - erst deck_laden."),
                "kein_track",
            );
        }
        let aktion = if loeschen {
            "hotcueLoeschen"
        } else {
            "hotcueErsetzen"
        };
        let nummer = HOTCUE.nummer(platz);
        let stand = hotcues_des_decks(bild, index);
        let vorher = match &stand {
            Hotcues::Bekannt(plaetze) => plaetze
                .get(platz)
                .copied()
                .flatten()
                .map_or(Value::Null, |s| json!(runde(s, 2))),
            Hotcues::Unbekannt => json!("unbekannt"),
        };
        // Ein sicher freier Hotcue hat nichts zu löschen.
        if loeschen && vorher.is_null() {
            return self.werkzeug_ok(
                "",
                None,
                "ok",
                json!({
                    "deck": deck,
                    "aktion": aktion,
                    "hotcue": nummer,
                    "gesendet": 0,
                    "hinweis": format!(
                        "Hotcue {nummer} auf Deck {deck} war frei: Es gab nichts zu löschen, \
                         gesendet wurde nichts."
                    ),
                    "zustand": deck_bild(bild, index),
                }),
            );
        }
        let setzung = Setzung {
            typ: if loeschen { "clearHotcue" } else { "setHotcue" },
            felder: json!({ "deck": deck, "index": platz }),
        };
        match self.sende(&setzung) {
            Ok(Antwort::Ok(_)) => {}
            Ok(Antwort::Absage { satz, .. }) => return self.live_fehler(&satz, "abgelehnt"),
            Err(fehler) => return self.leitung_fehler(&fehler),
        }
        let danach = self
            .nach_wirkung(bild.status_nr)
            .unwrap_or_else(|| bild.clone());
        self.werkzeug_ok(
            "",
            None,
            "ok",
            json!({
                "deck": deck,
                "aktion": aktion,
                "hotcue": nummer,
                "gesendet": 1,
                "vorherS": vorher,
                "zustand": deck_bild(&danach, index),
            }),
        )
    }

    fn muster_leeren(&self, bild: &Bild, platz: usize) -> Value {
        let war_belegt = belegt_wert(&plaetze_im_status(bild), platz);
        let setzung = Setzung {
            typ: "seqClear",
            felder: json!({ "slot": platz }),
        };
        match self.sende(&setzung) {
            Ok(Antwort::Ok(_)) => {}
            Ok(Antwort::Absage { satz, .. }) => return self.live_fehler(&satz, "abgelehnt"),
            Err(fehler) => return self.leitung_fehler(&fehler),
        }
        let leer = |b: &Bild| platz_wort(b, platz) == Some(0);
        let danach = self
            .leitung
            .warte(&leer, WIRKUNG_FRIST)
            .ok()
            .or_else(|| self.leitung.bild().ok())
            .unwrap_or_else(|| bild.clone());
        let nummer = PLATZ.nummer(platz);
        let mut mehr = json!({
            "aktion": "musterLeeren",
            "platz": nummer,
            "gesendet": 1,
            "warBelegt": war_belegt,
            "sequenzer": sequenzer_bild(&danach, None),
        });
        if !leer(&danach) {
            mehr["abweichungen"] = json!([format!(
                "Muster-Platz {nummer}: Die Engine hat das Leeren angenommen, der Statusbericht \
                 zeigt den Platz aber nicht leer."
            )]);
        }
        self.werkzeug_ok("", None, "ok", mehr)
    }

    fn muster_kopieren(&self, bild: &Bild, von: usize, nach: usize) -> Value {
        let war_belegt = belegt_wert(&plaetze_im_status(bild), nach);
        let quelle = platz_wort(bild, von);
        let setzung = Setzung {
            typ: "seqSlotCopy",
            felder: json!({ "von": von, "nach": nach }),
        };
        match self.sende(&setzung) {
            Ok(Antwort::Ok(_)) => {}
            Ok(Antwort::Absage { satz, .. }) => return self.live_fehler(&satz, "abgelehnt"),
            Err(fehler) => return self.leitung_fehler(&fehler),
        }
        // Der Bericht zeigt am Ziel dieselben Stimmen belegt wie an der Quelle. Kennt
        // er die Quelle nicht, gibt es nichts zu vergleichen.
        let gleich = |b: &Bild| quelle.is_none() || platz_wort(b, nach) == platz_wort(b, von);
        let danach = self
            .leitung
            .warte(&gleich, WIRKUNG_FRIST)
            .ok()
            .or_else(|| self.leitung.bild().ok())
            .unwrap_or_else(|| bild.clone());
        let (n_von, n_nach) = (PLATZ.nummer(von), PLATZ.nummer(nach));
        let mut mehr = json!({
            "aktion": "musterKopieren",
            "von": n_von,
            "nach": n_nach,
            "gesendet": 1,
            "warBelegt": war_belegt,
            "sequenzer": sequenzer_bild(&danach, None),
        });
        if !gleich(&danach) {
            mehr["abweichungen"] = json!([format!(
                "Muster-Platz {n_nach}: Die Engine hat das Kopieren angenommen, der \
                 Statusbericht zeigt dort aber nicht die Belegung von Platz {n_von}."
            )]);
        }
        self.werkzeug_ok("", None, "ok", mehr)
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::testhilfe::{
        Puppenleitung, alle_rechte, bild_mit, dienst_mit_leitung, lade_deck, rechte_ohne, rufe,
        rufe_text,
    };
    use crate::{Recht, Rechte, WERKZEUGE};
    use std::sync::Arc;
    use std::time::Duration;

    fn mit_rechten(bild: Bild, rechte: Rechte) -> (Dienst, Arc<Puppenleitung>) {
        let leitung = Arc::new(Puppenleitung::neu(bild));
        (dienst_mit_leitung(Arc::clone(&leitung), rechte), leitung)
    }

    fn mit(bild: Bild) -> (Dienst, Arc<Puppenleitung>) {
        mit_rechten(bild, alle_rechte())
    }

    fn status_von(wert: &Value) -> &str {
        wert["status"].as_str().expect("Status")
    }

    fn belegtes_bild() -> Bild {
        let mut bild = bild_mit(2);
        lade_deck(&mut bild, 0, "ton.wav", true);
        bild.status["decks"][0]["hotcues"][1] = json!(12.5);
        let s = &mut bild.status["sequenzer"];
        for schritt in [0, 4, 8, 12] {
            s["muster"][0][schritt] = json!(true);
        }
        s["belegungPlaetze"] = json!([1, 0, 2, 0, 0, 0, 0, 0]);
        let mut drei = json!({
            "muster": vec![json!(vec![false; 16]); 16],
            "velocity": vec![json!(vec![100; 16]); 16],
            "notenStimmen": vec![json!(vec![36; 16]); 16],
            "gates": vec![1; 16],
            "ratchets": vec![json!(vec![1; 16]); 16],
        });
        drei["muster"][1][4] = json!(true);
        s["_plaetze"] = json!([null, null, drei, null, null, null, null, null]);
        bild
    }

    // ── Die Kennzeichen in tools/list ─────────────────────────────────────

    /// Rot, wenn das Kennzeichen fällt, wenn es kein JSON-Boolean mehr ist (die
    /// Dokumentation: „any other value is ignored“) oder wenn es an ein Werkzeug
    /// gerät, das nicht fragen soll.
    #[test]
    fn mcp_kernsatz_laedt_vorab_und_nur_ueberschreiben_erzwingt_die_nachfrage() {
        let (dienst, _) = mit(bild_mit(2));
        let liste = dienst.tools_list();
        let werkzeuge = liste["tools"].as_array().expect("Liste");
        let meta = |name: &str| {
            werkzeuge
                .iter()
                .find(|w| w["name"] == name)
                .unwrap_or_else(|| panic!("{name} fehlt"))
                .get("_meta")
                .cloned()
        };
        assert_eq!(
            meta("ueberschreiben"),
            Some(json!({ "anthropic/requiresUserInteraction": true })),
            "die Nachfrage steht am Werkzeug"
        );
        // Unabhängig von der Produktionskonstante: Ein versehentlich vergrösserter
        // oder vertippter Kernsatz muss hier rot werden. Reihenfolge aus tools/list.
        let erwartet = [
            "job_status",
            "zustand",
            "verlauf",
            "bibliothek_suchen",
            "deck_laden",
            "deck_steuern",
            "mixer_setzen",
            "sequenzer_lesen",
            "sequenzer_muster",
            "sequenzer_klang",
            "sequenzer_transport",
            "hoeren",
            "beat_rendern",
        ];
        let vorab: Vec<&str> = werkzeuge
            .iter()
            .filter(|w| w.pointer("/_meta/anthropic~1alwaysLoad") == Some(&json!(true)))
            .filter_map(|w| w["name"].as_str())
            .collect();
        assert_eq!(vorab, erwartet);
        for name in erwartet {
            assert_eq!(
                meta(name),
                Some(json!({ "anthropic/alwaysLoad": true })),
                "{name}: genau der JSON-Boolean, keine zusätzliche Freigabe"
            );
        }
        let roh = serde_json::to_string(&liste).expect("JSON");
        assert!(
            roh.contains(r#""anthropic/requiresUserInteraction":true"#),
            "{roh}"
        );
        // Kontrolle: Spezialwerkzeuge bleiben suchbar, ohne Meta; die einzige
        // erzwungene Nachfrage bleibt am Ausnahmeweg ueberschreiben.
        for w in werkzeuge {
            let name = w["name"].as_str().expect("Werkzeugname");
            if name != "ueberschreiben" && !erwartet.contains(&name) {
                assert_eq!(meta(name), None, "{name} gehört nicht zum Kernsatz");
            }
        }
        assert_eq!(roh.matches("requiresUserInteraction").count(), 1);
        assert_eq!(roh.matches("alwaysLoad").count(), erwartet.len());
        assert_eq!(werkzeuge.len(), WERKZEUGE.len());
    }

    #[test]
    fn mcp_kernsatz_bleibt_kleiner_als_der_gesamtkatalog() {
        let (dienst, _) = mit(bild_mit(2));
        let liste = dienst.tools_list();
        let vorab: Vec<&Value> = liste["tools"]
            .as_array()
            .expect("Liste")
            .iter()
            .filter(|w| w.pointer("/_meta/anthropic~1alwaysLoad") == Some(&json!(true)))
            .collect();
        let kern = serde_json::to_string(&vorab).expect("JSON").chars().count();
        let alle = serde_json::to_string(&liste["tools"])
            .expect("JSON")
            .chars()
            .count();
        // Budget für vollständige Definitionen mit Schema, nicht nur Beschreibung.
        // Keine Token-/Kostenmessung: Die macht später der echte Host.
        assert!(kern < 50_000, "Kernsatz: {kern} Zeichen, Katalog: {alle}");
        assert!(kern * 3 < alle * 2, "Kernsatz: {kern}, Katalog: {alle}");
    }

    #[test]
    fn mcp_kernsatz_erteilt_keine_bedienrechte() {
        let (dienst, leitung) = mit_rechten(bild_mit(2), Rechte::vorgabe());
        for name in [
            "deck_laden",
            "deck_steuern",
            "mixer_setzen",
            "sequenzer_muster",
            "sequenzer_klang",
            "sequenzer_transport",
            "beat_rendern",
        ] {
            let (antwort, fehler) = rufe(&dienst, name, json!({}));
            assert!(fehler, "{name}: {antwort}");
            assert_eq!(status_von(&antwort), "recht_fehlt", "{name}: {antwort}");
        }
        assert!(leitung.gesendet().is_empty(), "keine Bedienung ohne Rechte");
    }

    // ── Das Recht ─────────────────────────────────────────────────────────

    #[test]
    fn mcp_ueberschreiben_braucht_bearbeiten_und_spielen_und_sendet_sonst_nichts() {
        let aufrufe = [
            json!({ "aktion": "hotcueErsetzen", "deck": "a", "hotcue": 2 }),
            json!({ "aktion": "hotcueLoeschen", "deck": "a", "hotcue": 2 }),
            json!({ "aktion": "musterLeeren", "platz": 1 }),
            json!({ "aktion": "musterKopieren", "von": 1, "nach": 3 }),
        ];
        for fehlend in [Recht::Bearbeiten, Recht::Spielen] {
            let (dienst, leitung) = mit_rechten(belegtes_bild(), rechte_ohne(fehlend));
            for args in &aufrufe {
                let (z, fehler) = rufe(&dienst, "ueberschreiben", args.clone());
                assert!(fehler, "{args} ohne {}: {z}", fehlend.wort());
                assert_eq!(status_von(&z), "recht_fehlt", "{z}");
                assert_eq!(z["recht"], fehlend.wort(), "{z}");
            }
            assert!(
                leitung.gesendet().is_empty(),
                "ohne {} geht nichts hinaus",
                fehlend.wort()
            );
        }
        // tools/list nennt beide Rechte.
        let (dienst, leitung) = mit(belegtes_bild());
        let liste = dienst.tools_list();
        let beschreibung = liste["tools"]
            .as_array()
            .expect("Liste")
            .iter()
            .find(|w| w["name"] == "ueberschreiben")
            .expect("ueberschreiben")["description"]
            .as_str()
            .expect("Text")
            .to_string();
        assert!(
            beschreibung.ends_with("Recht: bearbeiten und spielen."),
            "{beschreibung}"
        );
        // Kontrolle: Mit beiden Rechten geht jeder der vier Aufrufe hinaus.
        for args in &aufrufe {
            let (z, fehler) = rufe(&dienst, "ueberschreiben", args.clone());
            assert!(!fehler, "{args}: {z}");
        }
        let arten: Vec<String> = leitung.gesendet().into_iter().map(|(typ, _)| typ).collect();
        assert_eq!(
            arten,
            ["setHotcue", "clearHotcue", "seqClear", "seqSlotCopy"]
        );
    }

    #[test]
    fn mcp_ueberschreiben_die_vier_anderen_aktionen_brauchen_aufnehmen_nicht() {
        let (dienst, leitung) = mit_rechten(belegtes_bild(), rechte_ohne(Recht::Aufnehmen));
        for args in [
            json!({ "aktion": "hotcueErsetzen", "deck": "a", "hotcue": 2 }),
            json!({ "aktion": "hotcueLoeschen", "deck": "a", "hotcue": 2 }),
            json!({ "aktion": "musterLeeren", "platz": 1 }),
            json!({ "aktion": "musterKopieren", "von": 1, "nach": 3 }),
        ] {
            let (z, fehler) = rufe(&dienst, "ueberschreiben", args.clone());
            assert!(!fehler, "{args}: {z}");
        }
        assert_eq!(leitung.gesendet().len(), 4);
    }

    // ── Hotcues ───────────────────────────────────────────────────────────

    #[test]
    fn mcp_ueberschreiben_ersetzt_einen_belegten_hotcue_und_nennt_was_dort_stand() {
        let (dienst, leitung) = mit(belegtes_bild());
        let (z, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "hotcueErsetzen", "deck": "a", "hotcue": 2 }),
        );
        assert!(!fehler, "{z}");
        // Hotcue 2 am Pult ist Index 1 der Engine.
        assert_eq!(
            leitung.gesendet(),
            vec![("setHotcue".to_string(), json!({ "deck": "a", "index": 1 }))]
        );
        assert_eq!(z["hotcue"], 2);
        assert_eq!(z["vorherS"], 12.5, "die Antwort nennt, was dort stand: {z}");
        // Die Puppe setzt wie die Engine an die aktuelle Position (10 s).
        assert_eq!(z["zustand"]["hotcues"]["2"], 10.0, "{z}");
        let (z, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "hotcueErsetzen", "deck": "a", "hotcue": 5 }),
        );
        assert!(!fehler, "{z}");
        assert!(z["vorherS"].is_null(), "{z}");
        // Beide Enden: Hotcue 1 ist Index 0, Hotcue 8 ist Index 7.
        for (nummer, index) in [(1, 0), (8, 7)] {
            let (z, fehler) = rufe(
                &dienst,
                "ueberschreiben",
                json!({ "aktion": "hotcueErsetzen", "deck": "a", "hotcue": nummer }),
            );
            assert!(!fehler, "{z}");
            assert_eq!(
                leitung.gesendet().last(),
                Some(&(
                    "setHotcue".to_string(),
                    json!({ "deck": "a", "index": index })
                ))
            );
        }
    }

    #[test]
    fn mcp_ueberschreiben_loescht_einen_hotcue_und_sendet_an_einem_freien_nichts() {
        let (dienst, leitung) = mit(belegtes_bild());
        let (z, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "hotcueLoeschen", "deck": "a", "hotcue": 2 }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(
            leitung.gesendet(),
            vec![(
                "clearHotcue".to_string(),
                json!({ "deck": "a", "index": 1 })
            )]
        );
        assert_eq!(z["vorherS"], 12.5);
        assert!(z["zustand"].get("hotcues").is_none(), "gelöscht: {z}");
        // Ein sicher freier Hotcue: nichts geht hinaus, und die Antwort sagt es.
        let (z, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "hotcueLoeschen", "deck": "a", "hotcue": 4 }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(z["gesendet"], 0);
        assert!(
            z["hinweis"]
                .as_str()
                .is_some_and(|h| h.contains("war frei"))
        );
        assert_eq!(leitung.gesendet().len(), 1, "nichts kam dazu");
        // Weiss der Bericht es nicht, wird gelöscht.
        let mut unbekannt = belegtes_bild();
        unbekannt.alter = Duration::from_secs(3);
        let (dienst, leitung) = mit(unbekannt);
        let (z, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "hotcueLoeschen", "deck": "a", "hotcue": 4 }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(z["vorherS"], "unbekannt");
        assert_eq!(leitung.gesendet().len(), 1);
    }

    // ── Muster-Plätze ─────────────────────────────────────────────────────

    #[test]
    fn mcp_ueberschreiben_leert_einen_belegten_platz_und_kopiert_auf_einen_belegten() {
        let (dienst, leitung) = mit(belegtes_bild());
        // Muster 1 (für die Engine Platz 0) trägt die Kick.
        let (z, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "musterLeeren", "platz": 1 }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(
            leitung.gesendet(),
            vec![("seqClear".to_string(), json!({ "slot": 0 }))]
        );
        assert_eq!(z["platz"], 1);
        assert_eq!(z["warBelegt"], true);
        assert_eq!(z["sequenzer"]["stimmen"][0]["zeile"], "................");
        assert!(z.get("abweichungen").is_none(), "{z}");
        // Muster 3 (Snare) auf Muster 1 kopieren: die Engine bekommt 2 nach 0.
        let (z, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "musterKopieren", "von": 3, "nach": 1 }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(
            leitung.gesendet().last(),
            Some(&("seqSlotCopy".to_string(), json!({ "von": 2, "nach": 0 })))
        );
        assert_eq!((&z["von"], &z["nach"]), (&json!(3), &json!(1)));
        assert_eq!(z["warBelegt"], false, "Muster 1 war eben geleert");
        assert_eq!(z["sequenzer"]["stimmen"][1]["zeile"], "....x...........");
        // Beide Enden: Platz 8 ist slot 7.
        let (z, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "musterLeeren", "platz": 8 }),
        );
        assert!(!fehler, "{z}");
        assert_eq!(
            leitung.gesendet().last(),
            Some(&("seqClear".to_string(), json!({ "slot": 7 })))
        );
        assert_eq!(z["warBelegt"], false);
    }

    #[test]
    fn mcp_ueberschreiben_sagt_wenn_der_bericht_die_wirkung_nicht_zeigt() {
        let (dienst, leitung) = mit(belegtes_bild());
        // Die Engine nimmt an, der Bericht zeigt den Platz aber weiter belegt.
        leitung.wirkt(|typ, _, bild| {
            if typ == "seqClear" {
                bild.status["sequenzer"]["belegungPlaetze"][0] = json!(1);
            }
        });
        let (z, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "musterLeeren", "platz": 1 }),
        );
        assert!(!fehler, "{z}");
        assert!(
            z["abweichungen"][0]
                .as_str()
                .is_some_and(|a| a.contains("Muster-Platz 1") && a.contains("nicht leer")),
            "{z}"
        );
    }

    // ── Der Planer ────────────────────────────────────────────────────────

    #[test]
    fn mcp_ueberschreiben_prueft_alles_bevor_etwas_hinausgeht() {
        let (dienst, leitung) = mit(belegtes_bild());
        for args in [
            json!({}),
            json!({ "aktion": "zaubern" }),
            json!({ "aktion": "hotcueErsetzen" }),
            json!({ "aktion": "hotcueErsetzen", "deck": "a" }),
            json!({ "aktion": "hotcueErsetzen", "deck": "q", "hotcue": 1 }),
            // Hotcues und Plätze zählen wie am Pult: Die 0 und die 9 gibt es nicht.
            json!({ "aktion": "hotcueErsetzen", "deck": "a", "hotcue": 0 }),
            json!({ "aktion": "hotcueLoeschen", "deck": "a", "hotcue": 9 }),
            json!({ "aktion": "hotcueLoeschen", "deck": "a", "index": 1 }),
            json!({ "aktion": "musterLeeren" }),
            json!({ "aktion": "musterLeeren", "platz": 0 }),
            json!({ "aktion": "musterLeeren", "platz": 9 }),
            json!({ "aktion": "musterLeeren", "platz": 1.5 }),
            json!({ "aktion": "musterKopieren", "von": 1 }),
            json!({ "aktion": "musterKopieren", "von": 0, "nach": 1 }),
            json!({ "aktion": "musterKopieren", "von": 1, "nach": 9 }),
            json!({ "aktion": "musterKopieren", "von": 2, "nach": 2 }),
            json!({ "aktion": "musterLeeren", "platz": 1, "ersetzen": true }),
        ] {
            let (z, fehler) = rufe(&dienst, "ueberschreiben", args.clone());
            assert!(fehler, "{args}");
            assert_eq!(status_von(&z), "ungueltig", "{args}: {z}");
        }
        // Ein Deck ohne Track und ein Kanal, der nicht läuft.
        for (args, status) in [
            (
                json!({ "aktion": "hotcueErsetzen", "deck": "b", "hotcue": 1 }),
                "kein_track",
            ),
            (
                json!({ "aktion": "hotcueLoeschen", "deck": "c", "hotcue": 1 }),
                "kanal_inaktiv",
            ),
        ] {
            let (z, fehler) = rufe(&dienst, "ueberschreiben", args.clone());
            assert!(fehler, "{args}");
            assert_eq!(status_von(&z), status, "{args}: {z}");
        }
        assert!(leitung.gesendet().is_empty(), "nichts davon ging hinaus");
        let text = rufe_text(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "musterLeeren", "platz": 0 }),
        );
        assert!(text.contains("1 bis 8"), "{text}");
        let text = rufe_text(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "hotcueErsetzen", "deck": "a", "hotcue": 9 }),
        );
        assert!(text.contains("1 bis 8"), "{text}");
        assert!(leitung.gesendet().is_empty());
    }
}
