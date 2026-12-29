//! Was die sechs Beat-Werkzeuge teilen - die Sequenzer-Adresse (`seqDeck`), der
//! Verteiler und die Erweiterung von `ueberschreiben`.
//!
//! Die Adresse. Die Engine führt siebzehn Sequenzer: den globalen und je Deck
//! einen. Fast jeder `seq…`-Befehl trägt dafür das Feld `seqDeck`. Statt jedes
//! Werkzeug zweimal zu bauen, steht hier eine Leitung, die adressiert
//! ([`Deckleitung`]): Sie zeigt den Sequenzer des Decks an der Stelle, an der sonst
//! der globale steht (`status.sequenzer`), und hängt `seqDeck` an jeden Befehl, der
//! es kennt.

use std::sync::Arc;
use std::time::Duration;

use serde_json::{Value, json};

use crate::Dienst;
use crate::live::{Antwort, DECKS, Setzung, kanal_aktiv};
use crate::verlauf::Sparte;
use crate::ws::{Bild, ExportBezug, Leitung, LeitungsFehler, deck_index};

/// Die sechs Werkzeuge dieser Gruppe.
#[cfg(test)]
pub const BEAT_WERKZEUGE: [&str; 6] = [
    "beat_verstehen",
    "beat_formen",
    "beat_spielen",
    "beat_rendern",
    "beat_sample",
    "beat_sichern",
];

/// Die Aktionen, um die diese Gruppe `ueberschreiben` erweitert.
pub const BEAT_AKTIONEN: [&str; 7] = [
    "sampleErsetzen",
    "sampleEntfernen",
    "sampleStapelZurueck",
    "stimmenzahlSenken",
    "musterLaden",
    "musterSichernErsetzen",
    "musterDateiLoeschen",
];

/// Die `seq…`-Befehle, die kein `seqDeck` kennen (`enum Command`,
/// `deny_unknown_fields`): Ein angehängtes Feld wäre eine Absage.
const OHNE_SEQ_DECK: [&str; 6] = [
    "seqPresets",
    "seqList",
    "seqDelete",
    "seqAufnahme",
    "seqRendern",
    "seqZiel",
];

/// Wie lange ein Befehl dieser Gruppe auf seine Antwort wartet, wenn die Engine
/// daneben arbeitet (Clip dekodieren, Muster laden).
pub const ARBEIT_FRIST: Duration = Duration::from_secs(60);

/// Das Feld `seqDeck` für jedes Schema dieser Gruppe.
pub fn schema_seq_deck() -> Value {
    json!({
        "type": "string",
        "description": "Welcher Sequenzer: global (Vorgabe) oder der eines Decks, a bis p. \
                        Kein Ausgabeziel - ein Deck-Sequenzer klingt durch den Kanalzug \
                        seines Decks."
    })
}

/// `seqDeck` an den drei Werkzeugen, die ohne Angabe das offene Stück meinen.
fn schema_seq_deck_studio() -> Value {
    json!({
        "type": "string",
        "description": "Ohne Angabe das Stück im Studio. global oder ein Deck a bis p meint den Sequenzer dort, raster das 16-Schritt-Raster."
    })
}

/// Trennt `seqDeck` von den übrigen Argumenten: (Argumente ohne das Feld, das
/// Deck als Kürzel und Index oder `None` für global).
pub fn adresse_trennen(args: &Value) -> Result<(Value, Option<(String, usize)>), String> {
    let mut ohne = args.clone();
    let roh = ohne.as_object_mut().and_then(|o| o.remove("seqDeck"));
    let deck = match roh {
        None | Some(Value::Null) => None,
        // `raster`: der globale Sequenzer, auch wenn im Studio ein Stück offen ist.
        Some(Value::String(text)) if text == "global" || text == "raster" => None,
        Some(Value::String(text)) => match deck_index(&text) {
            Some(index) => Some((text, index)),
            None => {
                return Err(format!(
                    "seqDeck: {text:?} ist keine Adresse (global oder ein Deck a bis p)."
                ));
            }
        },
        Some(_) => return Err("seqDeck ist global oder ein Deck a bis p.".into()),
    };
    Ok((ohne, deck))
}

/// Das Bild mit dem Sequenzer des Decks an der Stelle des globalen. Fehlt er,
/// steht dort `null` - dann gilt nichts als bekannt.
fn umadressiert(mut bild: Bild, index: usize) -> Bild {
    let sequenzer = bild
        .status
        .pointer(&format!("/decks/{index}/sequenzer"))
        .filter(|s| s.is_object())
        .cloned()
        .unwrap_or(Value::Null);
    bild.status["sequenzer"] = sequenzer;
    // Ein Deck-Sequenzer klingt durch seinen eigenen Kanal: Das ist sein Ziel.
    if let Some(mischung) = bild.mischung.as_mut().filter(|m| m.is_object()) {
        mischung["seqZiel"] = json!(index);
    }
    bild
}

/// Eine Leitung, die einen Deck-Sequenzer zeigt und adressiert.
pub struct Deckleitung {
    innen: Arc<dyn Leitung>,
    deck: String,
    index: usize,
}

impl Leitung for Deckleitung {
    fn bild(&self) -> Result<Bild, LeitungsFehler> {
        self.innen.bild().map(|b| umadressiert(b, self.index))
    }

    fn befehl(
        &self,
        typ: &str,
        mut felder: Value,
        antworten: &[&str],
        frist: Duration,
    ) -> Result<Value, LeitungsFehler> {
        if typ.starts_with("seq") && !OHNE_SEQ_DECK.contains(&typ) && felder.is_object() {
            felder["seqDeck"] = json!(self.deck);
        }
        self.innen.befehl(typ, felder, antworten, frist)
    }

    fn warte(&self, bis: &dyn Fn(&Bild) -> bool, frist: Duration) -> Result<Bild, LeitungsFehler> {
        let index = self.index;
        self.innen
            .warte(&|b| bis(&umadressiert(b.clone(), index)), frist)
            .map(|b| umadressiert(b, index))
    }

    fn verlauf(&self, marke: Option<&str>, sparte: Option<Sparte>, max: usize) -> Value {
        self.innen.verlauf(marke, sparte, max)
    }

    fn exportiere(
        &self,
        typ: &str,
        mut felder: Value,
        antworten: &[&str],
        frist: Duration,
        gestartet: &dyn Fn(ExportBezug),
    ) -> Result<Value, LeitungsFehler> {
        if typ.starts_with("seq") && !OHNE_SEQ_DECK.contains(&typ) && felder.is_object() {
            felder["seqDeck"] = json!(self.deck);
        }
        self.innen
            .exportiere(typ, felder, antworten, frist, gestartet)
    }

    fn export_abbrechen(
        &self,
        bezug: &ExportBezug,
        frist: Duration,
    ) -> Result<Value, LeitungsFehler> {
        self.innen.export_abbrechen(bezug, frist)
    }
}

/// Ob `maske` das Bit der Stimme trägt (`sequenzer.clips`, `belegungPlaetze`).
pub fn bit(maske: Option<u64>, stimme: usize) -> bool {
    maske.is_some_and(|m| stimme < 64 && m & (1u64 << stimme) != 0)
}

/// Ob die Stimme einen Audio-Clip trägt (`sequenzer.clips`, aus dem Callback).
pub fn traegt_clip(bild: &Bild, stimme: usize) -> bool {
    bit(mask_word(&bild.status["sequenzer"], "clips", None), stimme)
}

/// Ob die Stimme in irgendeinem der acht Plätze Schritte hat.
pub fn stimme_belegt(bild: &Bild, stimme: usize) -> bool {
    (0..8).any(|slot| {
        bit(
            mask_word(&bild.status["sequenzer"], "belegungPlaetze", Some(slot)),
            stimme,
        )
    })
}

/// Ob der bearbeitete Platz Schritte trägt. `true`, wenn der Bericht es nicht
/// sicher verneint: Was der Adapter nicht weiss, gilt als belegt.
pub fn bearbeiteter_platz_belegt(bild: &Bild) -> bool {
    let Some(s) = bild.status.get("sequenzer").filter(|s| s.is_object()) else {
        return true;
    };
    let platz = s.get("platz").and_then(Value::as_u64).unwrap_or(0);
    mask_word(s, "belegungPlaetze", usize::try_from(platz).ok()).is_none_or(|maske| maske != 0)
}

pub fn schema_erweitern(name: &str, eintrag: &mut Value) {
    let anhang = match name {
        "sequenzer_lesen" | "sequenzer_muster" | "sequenzer_transport" => {
            eintrag["inputSchema"]["properties"]["seqDeck"] = schema_seq_deck_studio();
            ""
        }
        "ueberschreiben" => {
            let schema = &mut eintrag["inputSchema"]["properties"];
            if let Some(aktionen) = schema["aktion"]["enum"].as_array_mut() {
                aktionen.extend(BEAT_AKTIONEN.iter().map(|a| json!(a)));
            }
            schema["stimme"] = json!({
                "type": ["string", "integer"],
                "description": "sampleErsetzen, sampleEntfernen: kick, snare, hihat, bass oder \
                                die Nummer der Spur."
            });
            schema["pfad"] =
                json!({ "type": "string", "description": "sampleErsetzen: die Datei." });
            schema["aufnahme"] = json!({
                "type": "string",
                "description": "sampleErsetzen: letzte oder der Dateiname einer Aufnahme."
            });
            schema["ausschnitt"] = json!({
                "type": "object",
                "description": "sampleErsetzen: abS, dauerS, einblendMs, ausblendMs."
            });
            schema["slices"] = crate::beat_sample::schema_sample()["properties"]["slices"].clone();
            schema["tonhoehe"] = json!({
                "type": "number",
                "description": "sampleErsetzen: Halbtöne von -24 bis +24 wie bei beat_sample."
            });
            schema["rueckwegId"] = json!({
                "type": "string",
                "description": "sampleStapelZurueck: die rueckwegId aus beat_sample mit slices."
            });
            schema["anzahl"] = json!({ "type": "integer", "minimum": 1, "maximum": crate::sequenzer::STIMMEN_ENGINE, "description": "stimmenzahlSenken: 1 bis 64." });
            schema["name"] = json!({
                "type": "string",
                "description": "musterLaden, musterSichernErsetzen, musterDateiLoeschen: der \
                                Name des gesicherten Musters (beat_verstehen, bereich ablage)."
            });
            " Beats: sampleErsetzen legt ein Sample auf eine Stimme, die schon eines trägt (Felder wie beat_sample), sampleEntfernen nimmt es herunter; stimmenzahlSenken nimmt Stimmen weg, die Schritte oder ein Sample tragen; musterLaden lädt ein gesichertes Muster auf den belegten bearbeiteten Platz; musterSichernErsetzen überschreibt ein gesichertes Muster, musterDateiLoeschen löscht es. sampleStapelZurueck stellt mit rueckwegId ausschliesslich die Clips des letzten Slice-Stapels wieder her. seqDeck adressiert bei allen Muster- und Sample-Taten ein Deck."
        }
        _ => return,
    };
    if let Some(text) = eintrag["description"].as_str() {
        // Das Recht steht am Ende der Beschreibung: Der Anhang kommt davor.
        let neu = match text.rfind(" Recht: ") {
            Some(stelle) => format!("{}{anhang}{}", &text[..stelle], &text[stelle..]),
            None => format!("{text}{anhang}"),
        };
        eintrag["description"] = json!(neu);
    }
}

impl Dienst {
    /// Ein Dienst, dessen Leitung den Sequenzer von `deck` zeigt und adressiert.
    /// Jobs, Rampen und die Sitzung teilt er mit diesem.
    fn dienst_an(&self, deck: &str, index: usize) -> Dienst {
        let leitung = Arc::new(Deckleitung {
            innen: Arc::clone(&self.leitung),
            deck: deck.to_string(),
            index,
        });
        let mut dienst = Dienst::neu(Arc::clone(&self.motor), leitung, self.rechte, self.sitzung);
        dienst.sitzungs_id = self.sitzungs_id.clone();
        dienst.jobs = Arc::clone(&self.jobs);
        dienst.laufend = Arc::clone(&self.laufend);
        dienst.abbruchwege = Arc::clone(&self.abbruchwege);
        dienst.zaehler = Arc::clone(&self.zaehler);
        dienst.rampen = Arc::clone(&self.rampen);
        dienst
    }

    /// Führt `tat` an der Adresse aus `seqDeck` aus: am globalen Sequenzer mit
    /// diesem Dienst, an einem Deck mit einem adressierten. `tat` bekommt die
    /// Argumente ohne `seqDeck` und das Wort der Adresse (`global` oder das Deck).
    pub(crate) fn an_adresse(
        &self,
        args: &Value,
        tat: impl FnOnce(&Dienst, &Value, &str) -> Value,
    ) -> Value {
        let (ohne, deck) = match adresse_trennen(args) {
            Ok(beides) => beides,
            Err(satz) => return self.live_fehler(&satz, "ungueltig"),
        };
        let Some((deck, index)) = deck else {
            return tat(self, &ohne, "global");
        };
        let bild = match self.leitung_bild() {
            Ok(bild) => bild,
            Err(fehler) => return fehler,
        };
        if let Err(satz) = kanal_aktiv(&bild, &deck, index) {
            return self.live_fehler(&satz, "kanal_inaktiv");
        }
        let offen = bild
            .status
            .pointer(&format!("/decks/{index}/sequenzer"))
            .is_some_and(Value::is_object);
        if !offen {
            return self.live_fehler(
                &format!(
                    "An Deck {deck} ist kein Sequenzer geöffnet: Der Bericht nennt dort keinen. \
                     Den Deckinhalt (Track oder Sequenzer) stellt der Mensch am Pult um. \
                     Gesendet wurde nichts."
                ),
                "kein_sequenzer",
            );
        }
        tat(&self.dienst_an(&deck, index), &ohne, &deck)
    }

    /// Sendet einen Befehl dieser Gruppe und gibt bei einer Absage den fertigen
    /// Werkzeugfehler zurück.
    pub(crate) fn beat_sende(&self, typ: &'static str, felder: Value) -> Result<Value, Value> {
        match self.sende(&Setzung { typ, felder }) {
            Ok(Antwort::Ok(ereignis)) => Ok(ereignis),
            Ok(Antwort::Absage { satz, .. }) => Err(self.live_fehler(&satz, "abgelehnt")),
            Err(fehler) => Err(self.leitung_fehler(&fehler)),
        }
    }

    /// Dasselbe mit eigener Antwortart und Frist (Clips, Listen, Laden).
    pub(crate) fn beat_frage(
        &self,
        typ: &str,
        felder: Value,
        antworten: &[&str],
    ) -> Result<Value, Value> {
        match self.sende_erwartet(typ, felder, antworten, ARBEIT_FRIST) {
            Ok(Antwort::Ok(ereignis)) => Ok(ereignis),
            Ok(Antwort::Absage { satz, .. }) => Err(self.live_fehler(&satz, "abgelehnt")),
            Err(fehler) => Err(self.leitung_fehler(&fehler)),
        }
    }

    /// Wie [`Self::beat_frage`] für einen Befehl mit einmaliger Kennung: Ein `verworfen` ist
    /// hier eine Absage und kein Grund, eine Viertelsekunde zu warten.
    pub(crate) fn beat_frage_einmalig(
        &self,
        typ: &str,
        felder: Value,
        antworten: &[&str],
    ) -> Result<Value, Value> {
        for versuch in 0..4u32 {
            match crate::live::sende_robust(
                self.leitung.as_ref(),
                typ,
                felder.clone(),
                antworten,
                ARBEIT_FRIST,
                false,
            ) {
                Ok(Antwort::Ok(ereignis)) => return Ok(ereignis),
                Ok(Antwort::Absage { code, .. }) if code == "ueberlastet" && versuch < 3 => {
                    std::thread::sleep(Duration::from_millis(30));
                }
                Ok(Antwort::Absage { satz, .. }) => {
                    return Err(self.live_fehler(&satz, "abgelehnt"));
                }
                Err(fehler) => return Err(self.leitung_fehler(&fehler)),
            }
        }
        // Der vierte Versuch kehrt immer oben zurück (wie in `sende_robust`).
        Err(self.leitung_fehler(&LeitungsFehler::Frist))
    }

    /// Die Namen der gesicherten Muster (`seqList`, Antwort `musterListe`).
    pub(crate) fn muster_namen(&self) -> Result<Vec<String>, Value> {
        let ereignis = self.beat_frage("seqList", json!({}), &["musterListe", "error"])?;
        Ok(namen_aus(&ereignis))
    }

    /// Der Verteiler dieser Gruppe.
    pub(crate) fn beats_verteiler(&self, name: &str, args: &Value) -> Option<Value> {
        match name {
            "beat_verstehen" => Some(self.beat_verstehen(args)),
            "beat_formen" => Some(self.beat_formen(args)),
            "beat_spielen" => Some(self.beat_spielen(args)),
            "beat_rendern" => Some(self.beat_rendern(args)),
            "beat_sample" => Some(self.beat_sample(args)),
            "beat_sichern" => Some(self.beat_sichern(args)),
            "ueberschreiben" => self.beats_ueberschreiben(args),
            "sequenzer_lesen" | "sequenzer_muster" | "sequenzer_transport" => {
                // Ist im Studio ein Stück offen, gilt der Ruf ihm, sonst dem Raster.
                let (args, hinweis) = match self.im_stueck(name, args) {
                    Ok(antwort) => return Some(antwort),
                    Err(am_raster) => am_raster,
                };
                Some(self.an_adresse(&args, |dienst, ohne, adresse| {
                    if name == "sequenzer_transport"
                        && adresse != "global"
                        && ohne.get("ziel").is_some_and(|z| !z.is_null())
                    {
                        return dienst.live_fehler(
                            &format!(
                                "ziel gibt es am Sequenzer von Deck {adresse} nicht: Er klingt \
                                 durch den Kanalzug seines Decks. Gesendet wurde nichts."
                            ),
                            "ungueltig",
                        );
                    }
                    let mut antwort = match name {
                        "sequenzer_lesen" => dienst.sequenzer_lesen(ohne),
                        "sequenzer_muster" => dienst.sequenzer_muster(ohne),
                        _ => dienst.sequenzer_transport(ohne),
                    };
                    if adresse != "global" {
                        ergaenze(&mut antwort, "seqDeck", json!(adresse));
                    }
                    if let Some(satz) = hinweis {
                        ergaenze(&mut antwort, "quelle", json!("raster"));
                        ergaenze(&mut antwort, "studio", json!(satz));
                    }
                    antwort
                }))
            }
            _ => None,
        }
    }

    /// Die Aktionen, um die diese Gruppe `ueberschreiben` erweitert - und die beiden
    /// Muster-Taten `musterLeeren` und `musterKopieren`, wenn sie ein Deck adressieren.
    /// `None`: Die Aktion gehört nicht zu dieser Gruppe.
    fn beats_ueberschreiben(&self, args: &Value) -> Option<Value> {
        let aktion = args.get("aktion").and_then(Value::as_str)?;
        let an_deck = args
            .get("seqDeck")
            .and_then(Value::as_str)
            .is_some_and(|d| DECKS.contains(&d));
        let ganzes_muster = ["musterLeeren", "musterKopieren"].contains(&aktion);
        // Ist im Studio ein Stück offen, gilt auch das ihm.
        if ganzes_muster && let Some(antwort) = self.studio_ersetzen(args) {
            return Some(antwort);
        }
        if ganzes_muster && an_deck {
            return Some(self.an_adresse(args, |dienst, ohne, adresse| {
                let mut antwort = dienst.ueberschreiben(ohne);
                ergaenze(&mut antwort, "seqDeck", json!(adresse));
                antwort
            }));
        }
        if !BEAT_AKTIONEN.contains(&aktion) {
            return None;
        }
        // Die Aktion gehört nicht in die Argumente des Werkzeugs, das sie ausführt.
        let mut ohne = args.clone();
        if let Some(objekt) = ohne.as_object_mut() {
            objekt.remove("aktion");
        }
        let mut antwort = match aktion {
            "sampleErsetzen" => self.beat_sample_mit(&ohne, true),
            "sampleEntfernen" => self.beat_sample_entfernen(&ohne),
            "sampleStapelZurueck" => self.beat_sample_stapel_zurueck(&ohne),
            "stimmenzahlSenken" => self.beat_stimmenzahl_senken(&ohne),
            "musterLaden" => self.beat_muster_laden(&ohne),
            "musterSichernErsetzen" => self.beat_sichern_mit(&ohne, true),
            _ => self.beat_muster_datei_loeschen(&ohne),
        };
        ergaenze(&mut antwort, "aktion", json!(aktion));
        Some(antwort)
    }
}

/// Trägt ein Feld in eine fertige Werkzeugantwort nach - in die Struktur und,
/// bei einem Erfolg, in den Text, der dieselbe Struktur zeigt.
pub fn ergaenze(antwort: &mut Value, feld: &str, wert: Value) {
    if !antwort["structuredContent"].is_object() {
        return;
    }
    antwort["structuredContent"][feld] = wert;
    if antwort["isError"] == false
        && let Ok(text) = serde_json::to_string(&antwort["structuredContent"])
    {
        antwort["content"][0]["text"] = json!(text);
    }
}

/// Die Namen aus dem Ereignis `musterListe`.
pub fn namen_aus(ereignis: &Value) -> Vec<String> {
    ereignis
        .get("namen")
        .and_then(Value::as_array)
        .map(|liste| {
            liste
                .iter()
                .filter_map(Value::as_str)
                .map(|n| crate::zustand::bereinige(n, 48))
                .collect()
        })
        .unwrap_or_default()
}

#[cfg(test)]
pub(crate) mod testbild {
    use super::*;
    use crate::testhilfe::{
        Puppenleitung, alle_rechte, bild_mit, dienst_mit_leitung, sequenzer_leer,
    };
    use crate::{Dienst, Rechte};

    pub fn mit_rechten(bild: Bild, rechte: Rechte) -> (Dienst, Arc<Puppenleitung>) {
        let leitung = Arc::new(Puppenleitung::neu(bild));
        (dienst_mit_leitung(Arc::clone(&leitung), rechte), leitung)
    }

    pub fn mit(bild: Bild) -> (Dienst, Arc<Puppenleitung>) {
        mit_rechten(bild, alle_rechte())
    }

    /// Ein Bild mit zwei Decks; Deck b trägt einen eigenen Sequenzer.
    pub fn bild_mit_deck_sequenzer() -> Bild {
        let mut bild = bild_mit(2);
        let mut s = sequenzer_leer(4);
        s["bpm"] = json!(140.0);
        bild.status["decks"][1]["sequenzer"] = s;
        bild.status["decks"][1]["inhalt"] = json!("sequenzer");
        bild
    }

    pub fn status_von(wert: &Value) -> &str {
        wert["status"].as_str().expect("Status")
    }

    pub fn arten(leitung: &Puppenleitung) -> Vec<String> {
        leitung.gesendet().into_iter().map(|(typ, _)| typ).collect()
    }
}

/// Zwei exakte Drahtwörter lesen, ohne den rohen Status umzuschreiben.
pub fn mask_word(status: &Value, field: &str, slot: Option<usize>) -> Option<u64> {
    let value = |key: &str| slot.map_or_else(|| status.get(key), |i| status.get(key)?.get(i));
    let low = value(field)?.as_u64()?;
    let high_key = format!("{field}Hoch");
    let high = match status.get(&high_key) {
        Some(_) => value(&high_key)?.as_u64()?,
        None => 0,
    };
    if high > u64::from(u32::MAX) {
        return None;
    }
    Some(low | (high << 32))
}

#[cfg(test)]
mod tests {
    use super::testbild::*;
    use super::*;
    use crate::testhilfe::{bild_mit, rufe};

    #[test]
    fn mcp_adressierte_dienste_teilen_zaehler_und_abbruchwege() {
        let (dienst, _) = mit(bild_mit_deck_sequenzer());
        let an_b = dienst.dienst_an("b", 1);
        let noch_b = dienst.dienst_an("b", 1);
        assert_eq!(dienst.naechste_nummer(), 1);
        assert_eq!(an_b.naechste_nummer(), 2);
        assert_eq!(noch_b.naechste_nummer(), 3);
        assert_eq!(
            dienst.naechste_nummer(),
            4,
            "keine wiederholte Deckgeneration"
        );
        assert!(Arc::ptr_eq(&dienst.abbruchwege, &an_b.abbruchwege));
        assert!(Arc::ptr_eq(&dienst.jobs, &an_b.jobs));
    }

    #[test]
    fn mcp_beats_adresse_trennt_das_feld_und_prueft_es() {
        let (ohne, deck) = adresse_trennen(&json!({ "seqDeck": "c", "bpm": 120 })).expect("Deck");
        assert_eq!(ohne, json!({ "bpm": 120 }));
        assert_eq!(deck, Some(("c".to_string(), 2)));
        assert_eq!(
            adresse_trennen(&json!({ "seqDeck": "global" }))
                .expect("global")
                .1,
            None
        );
        assert_eq!(adresse_trennen(&json!({})).expect("leer").1, None);
        assert!(adresse_trennen(&json!({ "seqDeck": "z" })).is_err());
        assert!(adresse_trennen(&json!({ "seqDeck": 3 })).is_err());
    }

    #[test]
    fn mcp_beats_alte_sequenzer_werkzeuge_gehen_mit_seqdeck_an_das_deck() {
        let (dienst, leitung) = mit(bild_mit_deck_sequenzer());
        // Lesen zeigt den Sequenzer des Decks (140 BPM), nicht den globalen (128).
        let (lesen, fehler) = rufe(&dienst, "sequenzer_lesen", json!({ "seqDeck": "b" }));
        assert!(!fehler, "{lesen}");
        assert_eq!(lesen["bpm"], 140.0);
        assert_eq!(lesen["seqDeck"], "b");
        assert_eq!(lesen["ziel"], "b");
        // Der Transport adressiert das Deck in jedem Befehl.
        let (_, fehler) = rufe(
            &dienst,
            "sequenzer_transport",
            json!({ "seqDeck": "b", "bpm": 150 }),
        );
        assert!(!fehler);
        let gesendet = leitung.gesendet();
        assert_eq!(gesendet.len(), 1);
        assert_eq!(gesendet[0].0, "seqBpm");
        assert_eq!(gesendet[0].1["seqDeck"], "b");
        // Kontrolle: Ohne das Feld trägt kein Befehl eine Adresse.
        let (_, fehler) = rufe(&dienst, "sequenzer_transport", json!({ "bpm": 150 }));
        assert!(!fehler);
        assert!(leitung.gesendet()[1].1.get("seqDeck").is_none());
    }

    #[test]
    fn mcp_beats_ein_deck_ohne_sequenzer_und_ziel_am_deck_werden_abgelehnt() {
        let (dienst, leitung) = mit(bild_mit_deck_sequenzer());
        let (a, fehler) = rufe(&dienst, "sequenzer_lesen", json!({ "seqDeck": "a" }));
        assert!(fehler);
        assert_eq!(status_von(&a), "kein_sequenzer");
        let (z, fehler) = rufe(
            &dienst,
            "sequenzer_transport",
            json!({ "seqDeck": "b", "ziel": "summe" }),
        );
        assert!(fehler);
        assert_eq!(status_von(&z), "ungueltig");
        let (p, fehler) = rufe(&dienst, "sequenzer_lesen", json!({ "seqDeck": "p" }));
        assert!(fehler);
        assert_eq!(status_von(&p), "kanal_inaktiv");
        assert!(leitung.gesendet().is_empty(), "nichts geht hinaus");
    }

    #[test]
    fn mcp_beats_tools_list_nennt_seqdeck_und_die_neuen_aktionen() {
        let (dienst, _) = mit(bild_mit(2));
        let liste = dienst.tools_list();
        let werkzeug = |name: &str| {
            liste["tools"]
                .as_array()
                .expect("Liste")
                .iter()
                .find(|w| w["name"] == name)
                .cloned()
                .unwrap_or_else(|| panic!("{name} fehlt"))
        };
        for name in ["sequenzer_lesen", "sequenzer_muster", "sequenzer_transport"] {
            let w = werkzeug(name);
            assert!(
                w["inputSchema"]["properties"]["seqDeck"].is_object(),
                "{name}"
            );
            let text = w["description"].as_str().expect("Text");
            assert!(text.contains("seqDeck"), "{name}");
            assert!(text.trim_end().ends_with('.'), "{name}");
            assert!(
                text.chars().count() < 2048,
                "{name}: {}",
                text.chars().count()
            );
        }
        let u = werkzeug("ueberschreiben");
        let aktionen = u["inputSchema"]["properties"]["aktion"]["enum"]
            .as_array()
            .expect("Aktionen");
        for aktion in BEAT_AKTIONEN {
            assert!(aktionen.contains(&json!(aktion)), "{aktion}");
        }
        assert!(
            aktionen.contains(&json!("hotcueErsetzen")),
            "die alten bleiben"
        );
        let text = u["description"].as_str().expect("Text");
        assert!(text.contains("sampleErsetzen") && text.contains(" Recht: "));
        assert!(text.chars().count() < 2048, "{}", text.chars().count());
        for name in BEAT_WERKZEUGE {
            let w = werkzeug(name);
            assert!(w["inputSchema"]["type"] == "object", "{name}");
        }
        // Das Kennzeichen der Nachfrage bleibt an ueberschreiben.
        assert_eq!(u["_meta"]["anthropic/requiresUserInteraction"], true);
    }

    #[test]
    fn mcp_beats_muster_leeren_an_einem_deck_adressiert_das_deck() {
        let (dienst, leitung) = mit(bild_mit_deck_sequenzer());
        let (antwort, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "musterLeeren", "platz": 2, "seqDeck": "b" }),
        );
        assert!(!fehler, "{antwort}");
        let gesendet = leitung.gesendet();
        assert_eq!(gesendet[0].0, "seqClear");
        assert_eq!(gesendet[0].1["seqDeck"], "b");
        assert_eq!(gesendet[0].1["slot"], 1);
        assert_eq!(arten(&leitung), ["seqClear"]);
    }
}

#[cfg(test)]
mod mask64_tests {
    use super::*;
    /// Die Masken lesen sich bis Stimme 64 exakt.
    #[test]
    fn masken_bleiben_bis_stimme_64_exakt_und_alte_status_lesen_sich_halb() {
        let s = serde_json::json!({"clips":1,"clipsHoch":2147483648u32,
            "belegungPlaetze":[1,0,0,0,0,0,0,0],"belegungPlaetzeHoch":[2147483648u32,0,0,0,0,0,0,0]});
        assert_eq!(mask_word(&s, "clips", None), Some((1u64 << 63) | 1));
        assert_eq!(
            mask_word(&s, "belegungPlaetze", Some(0)),
            Some((1u64 << 63) | 1)
        );
        assert!(bit(mask_word(&s, "clips", None), 63));
        assert!(!bit(mask_word(&s, "clips", None), 32));
        assert!(
            !bit(mask_word(&s, "clips", None), 64),
            "eine 65. Stimme gibt es nicht"
        );
        // Ohne Hochwort (alte Engine): die untere Hälfte, nichts dazuerfunden.
        assert_eq!(
            mask_word(&serde_json::json!({"clips":5}), "clips", None),
            Some(5)
        );
        // Ein Hochwort über 32 Bit ist kein Statuswort, ein fehlendes Wort kein leeres.
        assert_eq!(
            mask_word(
                &serde_json::json!({"clips":1,"clipsHoch":1u64 << 32}),
                "clips",
                None
            ),
            None
        );
        assert_eq!(mask_word(&serde_json::json!({}), "clips", None), None);
    }
}
