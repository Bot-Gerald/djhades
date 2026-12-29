//! `beat_sample` (Recht `spielen`): eine Datei oder eine Aufnahme als Klang einer
//! Stimme.
//!
//! - ganze Datei: `seqClip {stimme, pfad}`.
//! - Ausschnitt: `seqClipAusschnitt` mit Anfang, Länge und Blenden in Frames
//!   der Originalquelle. Der Agent nennt Sekunden; die Abtastrate liest der
//!   Adapter aus `GET /schnitt-slices` (dieselbe Route, dieselbe Quelle).
//! - Slices: Die Einsätze der Datei werden der Reihe nach auf
//!   aufeinanderfolgende Stimmen verteilt - jeder Schlag ein Pad.

use std::time::Duration;

use serde_json::{Map, Value, json};

use crate::Dienst;
use crate::aufnahme_wahl::{Wahl, waehle};
use crate::beat::{schema_seq_deck, traegt_clip};
use crate::http::url_kodieren;
use crate::live::{bool_arg, im_bereich, zahl_arg};
use crate::sequenzer::{SCHRITTE, stimme_aus_wert, stimme_name, stimme_wert, stimmen_anzahl};
use crate::ws::Bild;
use crate::zaehlung::SCHRITT;
use crate::zustand::{bereinige, runde};

const SLICES_MAX: i64 = 16;
/// Die Ausblende eines Slices: fünf Millisekunden gegen den Knacks am Ende.
const SLICE_BLENDE_S: f64 = 0.005;
/// Wie lange der Callback braucht, bis er einen Clip meldet.
const CLIP_FRIST: Duration = Duration::from_secs(4);
/// Wie lange der MCP-Adapter nach bestaetigtem Undo auf einen neueren
/// Statusbericht wartet.
const RUECKWEG_STATUS_FRIST: Duration = Duration::from_secs(2);
const FELDER: [&str; 6] = [
    "stimme",
    "pfad",
    "aufnahme",
    "ausschnitt",
    "slices",
    "tonhoehe",
];
/// Wie weit sich ein Sample stimmen lässt (Halbtöne; die Engine prüft dasselbe).
const TONHOEHE_MAX: f64 = 24.0;
/// Wie lange der Spiegel braucht, bis er eine gestellte Tonhöhe zeigt.
const TON_FRIST: Duration = Duration::from_secs(2);

pub fn schema_sample() -> Value {
    json!({
        "type": "object",
        "properties": {
            "seqDeck": schema_seq_deck(),
            "stimme": {
                "type": ["string", "integer"],
                "description": "Die Stimme, die das Sample bekommt (kick, snare, hihat, bass \
                                oder die Nummer der Spur); bei slices die erste."
            },
            "pfad": {
                "type": "string",
                "description": "Die Datei, wie bibliothek_suchen oder beat_rendern sie nennt."
            },
            "aufnahme": {
                "type": "string",
                "description": "Statt pfad: letzte (die neueste Datei im Aufnahmeordner) oder \
                                die datei aus aufnahmen_finden. Mit Endung trifft sie nur diesen \
                                Typ; ein Name ohne Endung gilt nur, wenn ihn genau eine Datei \
                                trägt (sonst mehrdeutig mit den kandidaten)."
            },
            "ausschnitt": {
                "type": "object",
                "description": "Nur ein Teil der Datei: abS (Vorgabe 0), dauerS, einblendMs \
                                (Vorgabe 0), ausblendMs (Vorgabe 5). Höchstens rund 30 s.",
                "properties": {
                    "abS": { "type": "number" }, "dauerS": { "type": "number" },
                    "einblendMs": { "type": "number" }, "ausblendMs": { "type": "number" }
                }
            },
            "slices": {
                "type": "object",
                "description": "Die Einsätze der Datei als einzelne Samples auf \
                                aufeinanderfolgende aktive Stimmen ab stimme: anzahl (1 bis 16, \
                                Vorgabe 4; nur tatsächlich aktive Stimmen). Der Cliptransfer \
                                ist gemeinsam atomar; muster und tonhoehe werden danach separat \
                                gesetzt und können bei einer späteren Ablehnung als Teilfolge enden. \
                                empfindlichkeit \
                                (0 bis 1, grösser findet mehr), abstandS \
                                (Mindestabstand), muster (wahr setzt je Slice den Schritt, auf \
                                dem der Einsatz im Takt liegt), vonS und bisS (der Bereich der \
                                Datei, irgendwo, höchstens 90 s; ohne beide die ersten 90 s).",
                "properties": {
                    "anzahl": { "type": "integer" }, "empfindlichkeit": { "type": "number" },
                    "abstandS": { "type": "number" }, "muster": { "type": "boolean" },
                    "vonS": { "type": "number" }, "bisS": { "type": "number" }
                }
            },
            "tonhoehe": {
                "type": "number",
                "description": "Stimmt das Sample in Halbtönen, -24 bis +24, gebrochen sind Cent \
                                (0.5 = 50 Cent). +12 klingt eine Oktave höher und ist halb so \
                                lang. Gilt für die Stimme und bleibt beim nächsten Sample \
                                stehen (0 ist die Originallage). Ohne pfad und aufnahme stimmt \
                                es das Sample, das schon aufliegt."
            }
        },
        "required": ["stimme"]
    })
}

/// Ein Ausschnitt in Frames der Originalquelle, wie `seqClipAusschnitt` ihn nimmt.
pub fn ausschnitt_wert(rate: f64, ab_s: f64, dauer_s: f64, ein_s: f64, aus_s: f64) -> Value {
    let frames = |s: f64| (s * rate).round().max(0.0) as u64;
    let laenge = frames(dauer_s).max(1);
    // Die Blenden zusammen nie länger als der Ausschnitt (die Engine lehnt das ab).
    let ein = frames(ein_s).min(laenge / 2);
    let aus = frames(aus_s).min(laenge - ein).min(laenge / 2);
    json!({
        "abtastrate": rate as u64,
        "anfang": frames(ab_s),
        "laenge": laenge,
        "einblendFrames": ein,
        "ausblendFrames": aus,
        "einblendKurve": "linear",
        "ausblendKurve": "linear",
    })
}

/// Der Schritt (Index 0 bis 15), auf dem ein Einsatz im Takt liegt.
pub fn schritt_von(einsatz_s: f64, bpm: f64) -> usize {
    let sechzehntel = 60.0 / bpm.max(1.0) / 4.0;
    ((einsatz_s / sechzehntel).round().max(0.0) as usize) % SCHRITTE
}

impl Dienst {
    pub(crate) fn beat_sample(&self, args: &Value) -> Value {
        self.beat_sample_mit(args, false)
    }

    pub(crate) fn beat_sample_mit(&self, args: &Value, ersetzen: bool) -> Value {
        self.an_adresse(args, |dienst, ohne, adresse| {
            dienst.beat_sample_hier(ohne, adresse, ersetzen)
        })
    }

    /// Die Datei hinter `pfad` oder `aufnahme`: (Pfad, Name zum Zeigen) und bei
    /// einer Aufnahme die Wahl, die die Antwort nennt (`aufnahme_wahl.rs`).
    fn sample_quelle(
        &self,
        objekt: &Map<String, Value>,
    ) -> Result<(String, String, Option<Wahl>), Value> {
        let text = |feld: &str| {
            objekt
                .get(feld)
                .and_then(Value::as_str)
                .map(str::trim)
                .filter(|t| !t.is_empty())
        };
        match (text("pfad"), text("aufnahme")) {
            (Some(pfad), None) => {
                let name = pfad.rsplit(['/', '\\']).next().unwrap_or(pfad);
                Ok((pfad.to_string(), bereinige(name, 60), None))
            }
            (None, Some(anfrage)) => {
                let (eintraege, _) = self.aufnahmen_liste()?;
                let wahl = waehle(&eintraege, anfrage, true).map_err(|f| self.wahl_absage(&f))?;
                let name = bereinige(&wahl.datei.datei, 60);
                Ok((wahl.datei.pfad.clone(), name, Some(wahl)))
            }
            _ => Err(self.live_fehler(
                "beat_sample braucht genau eine Quelle: pfad ODER aufnahme.",
                "ungueltig",
            )),
        }
    }

    /// Fragt `/schnitt-slices` nach Abtastrate und Einsätzen der Datei.
    pub(crate) fn slices_holen(&self, pfad: &str, zusatz: &str) -> Result<Value, Value> {
        let ziel = format!("/schnitt-slices?pfad={}{zusatz}", url_kodieren(pfad));
        let antwort = self
            .motor
            .hole(&ziel)
            .map_err(|fehler| self.motor_fehler("", &fehler))?;
        if antwort.status != 200 {
            return Err(self.live_fehler(
                &format!(
                    "Die Engine liest die Datei nicht (Status {}): {}",
                    antwort.status,
                    bereinige(&antwort.rumpf, 160)
                ),
                "abgelehnt",
            ));
        }
        let wert = antwort.wert();
        if wert["abtastrate"].as_f64().is_none_or(|r| r <= 0.0) {
            return Err(self.live_fehler(
                "Die Engine nennt für diese Datei keine Abtastrate.",
                "abgelehnt",
            ));
        }
        if wert["quellenFassung"].as_str().is_none_or(str::is_empty) {
            return Err(self.live_fehler(
                "Die Engine bindet die Einsatzanalyse nicht an eine Quellenfassung; Samples wurden nicht gesendet.",
                "abgelehnt",
            ));
        }
        Ok(wert)
    }

    fn beat_sample_hier(&self, args: &Value, adresse: &str, ersetzen: bool) -> Value {
        let Some(objekt) = args.as_object() else {
            return self.live_fehler("beat_sample erwartet ein Objekt.", "ungueltig");
        };
        if let Some(fremd) = objekt.keys().find(|k| !FELDER.contains(&k.as_str())) {
            return self.live_fehler(
                &format!(
                    "beat_sample kennt {fremd:?} nicht. Erlaubt sind {}.",
                    FELDER.join(", ")
                ),
                "ungueltig",
            );
        }
        let bild = match self.leitung_bild() {
            Ok(bild) => bild,
            Err(fehler) => return fehler,
        };
        let anzahl = stimmen_anzahl(&bild);
        let Some(wert) = objekt.get("stimme").filter(|s| !s.is_null()) else {
            return self.live_fehler(
                "beat_sample braucht stimme: kick, snare, hihat, bass oder eine Nummer.",
                "ungueltig",
            );
        };
        let erste = match stimme_aus_wert(wert, anzahl) {
            Ok(index) => index,
            Err(satz) => return self.live_fehler(&satz, "ungueltig"),
        };
        let slices = objekt.get("slices").filter(|s| !s.is_null());
        let ausschnitt = objekt.get("ausschnitt").filter(|a| !a.is_null());
        if slices.is_some() && ausschnitt.is_some() {
            return self.live_fehler("slices und ausschnitt zugleich geht nicht.", "ungueltig");
        }

        // Alles prüfen, bevor etwas hinausgeht: die Angaben, dann die Stimmen.
        let slice_plan = match slices.map(slice_angaben).transpose() {
            Ok(plan) => plan,
            Err(satz) => return self.live_fehler(&satz, "ungueltig"),
        };
        let schnitt = match ausschnitt.map(ausschnitt_angaben).transpose() {
            Ok(schnitt) => schnitt,
            Err(satz) => return self.live_fehler(&satz, "ungueltig"),
        };
        let tonhoehe = match zahl_arg(args, "tonhoehe").and_then(|t| {
            t.map(|t| im_bereich("tonhoehe", t, -TONHOEHE_MAX, TONHOEHE_MAX, " Halbtöne"))
                .transpose()
        }) {
            Ok(tonhoehe) => tonhoehe,
            Err(satz) => return self.live_fehler(&satz, "ungueltig"),
        };
        // Nur stimmen: keine Quelle, kein Zuschnitt - das Sample, das aufliegt, bleibt.
        let ohne_quelle = ["pfad", "aufnahme"]
            .iter()
            .all(|feld| objekt.get(*feld).is_none_or(Value::is_null));
        if let Some(halbtoene) = tonhoehe
            && ohne_quelle
            && slices.is_none()
            && ausschnitt.is_none()
        {
            return self.sample_stimmen(&bild, adresse, erste, halbtoene);
        }
        let wunsch = slice_plan.as_ref().map_or(1, |p| p.anzahl);
        if erste + wunsch > anzahl {
            return self.live_fehler(
                &format!(
                    "{wunsch} Slices ab Stimme {} brauchen Stimmen bis {}; der Sequenzer führt \
                     {anzahl}. beat_formen mit stimmenzahl gibt mehr. Gesendet wurde nichts.",
                    stimme_name(erste),
                    erste + wunsch
                ),
                "ungueltig",
            );
        }
        if !ersetzen && let Some(belegt) = (erste..erste + wunsch).find(|i| traegt_clip(&bild, *i))
        {
            return self.live_fehler(
                &format!(
                    "Stimme {} trägt schon ein Sample ({}): Ein neues ersetzte es. Das kann nur \
                     ueberschreiben (sampleErsetzen), dort wird der Mensch gefragt. Gesendet \
                     wurde nichts.",
                    stimme_name(belegt),
                    clip_name(&bild, belegt)
                ),
                "stimme_belegt",
            );
        }
        let (pfad, name, wahl) = match self.sample_quelle(objekt) {
            Ok(quelle) => quelle,
            Err(fehler) => return fehler,
        };

        let mut gelegt: Vec<Value> = Vec::new();
        let mut gesendet = 0usize;
        let mut hinweise: Vec<String> = Vec::new();
        let mut rueckweg_id: Option<String> = None;
        if let Some(plan) = &slice_plan {
            let analyse = match self.slices_holen(&pfad, &plan.abfrage) {
                Ok(analyse) => analyse,
                Err(fehler) => return fehler,
            };
            let rate = analyse["abtastrate"].as_f64().unwrap_or(48_000.0);
            // Mit einem Bereich nennt die Engine, was sie wirklich gesehen hat; ohne ihn ist
            // es ihr Fenster ab 0.
            let bereich_ab = analyse["vonS"].as_f64();
            let ende = analyse["bisS"]
                .as_f64()
                .or_else(|| analyse["fensterS"].as_f64())
                .unwrap_or(0.0);
            let einsaetze: Vec<f64> = analyse["einsaetze"]
                .as_array()
                .map(|l| l.iter().filter_map(Value::as_f64).collect())
                .unwrap_or_default();
            if einsaetze.is_empty() {
                return self.live_fehler(
                    "In dieser Datei wurde kein Einsatz gefunden: Mit grösserer empfindlichkeit \
                     findet die Analyse mehr - oder lege sie mit ausschnitt als Ganzes auf eine \
                     Stimme. Gesendet wurde nichts.",
                    "keine_einsaetze",
                );
            }
            if einsaetze.len() < plan.anzahl {
                hinweise.push(format!(
                    "Gefunden wurden {} Einsätze, gewünscht waren {}.",
                    einsaetze.len(),
                    plan.anzahl
                ));
            }
            match (bereich_ab, analyse["dateiS"].as_f64()) {
                (Some(ab), Some(datei)) => hinweise.push(format!(
                    "Gesehen wurde {} bis {} s von {} s.",
                    runde(ab, 1),
                    runde(ende, 1),
                    runde(datei, 1)
                )),
                _ if analyse["gekuerzt"] == true => hinweise.push(format!(
                    "Gerechnet wurden nur die ersten {} s der Datei; slices.vonS legt den \
                     Bereich weiter nach hinten.",
                    runde(ende, 0)
                )),
                _ => {}
            }
            let bpm = bild.status["sequenzer"]["bpm"].as_f64().unwrap_or(120.0);
            let mut stapel = Vec::with_capacity(plan.anzahl);
            let mut schritte = Vec::with_capacity(plan.anzahl);
            for (k, ab) in einsaetze.iter().take(plan.anzahl).enumerate() {
                let bis = einsaetze.get(k + 1).copied().unwrap_or(ende).max(ab + 0.01);
                let index = erste + k;
                stapel.push(json!({
                    "stimme": stimme_wert(index),
                    "pfad": pfad,
                    "quellenFassung": analyse
                        .get("quellenFassung")
                        .and_then(Value::as_str),
                    "ausschnitt": ausschnitt_wert(rate, *ab, bis - ab, 0.0, SLICE_BLENDE_S),
                }));
                let mut eintrag = json!({
                    "stimme": stimme_name(index),
                    "abS": runde(*ab, 3),
                    "dauerS": runde(bis - ab, 3),
                });
                if plan.muster {
                    // Der Takt beginnt am Bereichsanfang, nicht am Dateianfang.
                    let schritt = schritt_von(*ab - bereich_ab.unwrap_or(0.0), bpm);
                    schritte.push((index, schritt));
                    eintrag["schritt"] = json!(SCHRITT.nummer(schritt));
                }
                gelegt.push(eintrag);
            }
            let kennung = match neue_rueckweg_id() {
                Ok(kennung) => kennung,
                Err(()) => {
                    return self.live_fehler(
                        "Es konnte keine sichere rueckwegId erzeugt werden; gesendet wurde nichts.",
                        "zufall_fehler",
                    );
                }
            };
            if let Err(fehler) = self.beat_frage_einmalig(
                "seqClipStapel",
                json!({ "clips": stapel, "nurLeer": !ersetzen, "rueckwegId": kennung }),
                &["ok", "error"],
            ) {
                return self.teilweise(fehler, gesendet, None);
            }
            rueckweg_id = Some(kennung);
            gesendet += 1;
            for (index, schritt) in schritte {
                if let Err(fehler) = self.beat_sende(
                    "seqStep",
                    json!({ "stimme": stimme_wert(index), "schritt": schritt, "an": true }),
                ) {
                    return self.teilweise(fehler, gesendet, rueckweg_id.as_deref());
                }
                gesendet += 1;
            }
        } else if let Some((ab_s, dauer_s, ein_s, aus_s)) = schnitt {
            let analyse = match self.slices_holen(&pfad, "") {
                Ok(analyse) => analyse,
                Err(fehler) => return fehler,
            };
            let rate = analyse["abtastrate"].as_f64().unwrap_or(48_000.0);
            let felder = json!({
                "stimme": stimme_wert(erste),
                "pfad": pfad,
                "quellenFassung": analyse
                    .get("quellenFassung")
                    .and_then(Value::as_str),
                "ausschnitt": ausschnitt_wert(rate, ab_s, dauer_s, ein_s, aus_s),
            });
            if let Err(fehler) = self.beat_frage("seqClipAusschnitt", felder, &["ok", "error"]) {
                return fehler;
            }
            gesendet += 1;
            gelegt.push(json!({
                "stimme": stimme_name(erste), "abS": runde(ab_s, 3), "dauerS": runde(dauer_s, 3),
            }));
        } else {
            let felder = json!({ "stimme": stimme_wert(erste), "pfad": pfad });
            if let Err(fehler) = self.beat_frage("seqClip", felder, &["ok", "error"]) {
                return fehler;
            }
            gesendet += 1;
            gelegt.push(json!({ "stimme": stimme_name(erste) }));
        }

        // Die Tonhöhe gehört der Stimme: stellen, wenn sie gewünscht ist.
        for (k, eintrag) in gelegt.iter_mut().enumerate() {
            let index = erste + k;
            match tonhoehe {
                Some(halbtoene) => {
                    if let Err(fehler) = self.beat_sende(
                        "seqClipTonhoehe",
                        json!({ "stimme": stimme_wert(index), "halbtoene": halbtoene }),
                    ) {
                        return self.teilweise(fehler, gesendet, rueckweg_id.as_deref());
                    }
                    gesendet += 1;
                    eintrag["tonhoehe"] = json!(halbtoene);
                }
                None => {
                    if let Some(alt) =
                        clip_tonhoehe(&bild, adresse, index).filter(|t| t.abs() > 0.001)
                    {
                        eintrag["tonhoehe"] = json!(runde(alt, 2));
                        hinweise.push(format!(
                            "Stimme {} ist von vorher auf {} Halbtöne gestimmt: Das neue Sample \
                             klingt so. tonhoehe 0 stellt die Originallage her.",
                            stimme_name(index),
                            runde(alt, 2)
                        ));
                    }
                }
            }
        }

        // Der Callback meldet, was wirklich aufliegt (`clips`): darauf warten.
        let belegt: Vec<usize> = (erste..erste + gelegt.len()).collect();
        let liegt = |b: &Bild| belegt.iter().all(|i| traegt_clip(b, *i));
        // Die Tonhöhe steht im Spiegel, der einen Takt später kommt; nennt die
        // Engine sie gar nicht, gibt es nichts abzuwarten.
        let gestimmt = |b: &Bild| {
            tonhoehe.is_none_or(|t| {
                belegt
                    .iter()
                    .all(|i| clip_tonhoehe(b, adresse, *i).is_none_or(|ist| nahe(ist, t)))
            })
        };
        let danach = self
            .leitung
            .warte(&|b| liegt(b) && gestimmt(b), CLIP_FRIST)
            .ok()
            .or_else(|| self.leitung.bild().ok())
            .unwrap_or_else(|| bild.clone());
        let mut mehr = Map::new();
        mehr.insert("sample".into(), json!(name));
        if let Some(wahl) = &wahl {
            wahl.einfuegen(&mut mehr);
        }
        mehr.insert("stimmen".into(), json!(gelegt));
        if !hinweise.is_empty() {
            mehr.insert("hinweise".into(), json!(hinweise));
        }
        if let Some(kennung) = rueckweg_id {
            mehr.insert("rueckwegId".into(), json!(kennung));
        }
        let mut antwort = self.beat_antwort(&danach, adresse, gesendet, &[], mehr);
        if !liegt(&danach) {
            crate::beat::ergaenze(
                &mut antwort,
                "abweichungen",
                json!([
                    "Die Engine hat das Sample angenommen, der Bericht zeigt es an der Stimme \
                        aber (noch) nicht; beat_verstehen zeigt, was gilt."
                ]),
            );
        } else if !gestimmt(&danach) {
            crate::beat::ergaenze(
                &mut antwort,
                "abweichungen",
                json!([
                    "Die Engine hat die Tonhöhe angenommen, der Bericht zeigt sie aber (noch) \
                        nicht; beat_verstehen zeigt, was gilt."
                ]),
            );
        }
        antwort
    }

    /// Stimmt das Sample, das schon auf der Stimme liegt. Nichts wird ersetzt: Das ist
    /// ein Reglerwert der Stimme.
    fn sample_stimmen(&self, bild: &Bild, adresse: &str, stimme: usize, halbtoene: f64) -> Value {
        if !traegt_clip(bild, stimme) {
            return self.live_fehler(
                &format!(
                    "Stimme {} trägt kein Sample: tonhoehe stimmt nur ein Sample. Mit pfad oder \
                     aufnahme legst du eines auf. Gesendet wurde nichts.",
                    stimme_name(stimme)
                ),
                "kein_sample",
            );
        }
        let davor = clip_tonhoehe(bild, adresse, stimme);
        if let Err(fehler) = self.beat_sende(
            "seqClipTonhoehe",
            json!({ "stimme": stimme_wert(stimme), "halbtoene": halbtoene }),
        ) {
            return fehler;
        }
        let steht =
            |b: &Bild| clip_tonhoehe(b, adresse, stimme).is_some_and(|t| nahe(t, halbtoene));
        let danach = self
            .leitung
            .warte(&steht, TON_FRIST)
            .ok()
            .or_else(|| self.leitung.bild().ok())
            .unwrap_or_else(|| bild.clone());
        let mut eintrag = json!({ "stimme": stimme_name(stimme), "tonhoehe": halbtoene });
        if let Some(davor) = davor {
            eintrag["tonhoeheVorher"] = json!(runde(davor, 2));
        }
        let mut mehr = Map::new();
        mehr.insert("sample".into(), json!(clip_name(bild, stimme)));
        mehr.insert("stimmen".into(), json!([eintrag]));
        let mut antwort = self.beat_antwort(&danach, adresse, 1, &[], mehr);
        if !steht(&danach) {
            crate::beat::ergaenze(
                &mut antwort,
                "abweichungen",
                json!([
                    "Die Engine hat die Tonhöhe angenommen, der Bericht zeigt sie aber (noch) \
                        nicht; beat_verstehen zeigt, was gilt."
                ]),
            );
        }
        antwort
    }

    /// Ein Fehler mitten in einer Folge: Der Satz nennt, was schon gilt.
    fn teilweise(&self, mut fehler: Value, gesendet: usize, rueckweg_id: Option<&str>) -> Value {
        if gesendet > 0 {
            fehler["structuredContent"]["status"] = json!("teilweise");
            fehler["structuredContent"]["gesendet"] = json!(gesendet);
            if let Some(kennung) = rueckweg_id {
                fehler["structuredContent"]["rueckwegId"] = json!(kennung);
            }
            let text = fehler["content"][0]["text"]
                .as_str()
                .unwrap_or("")
                .to_string();
            fehler["content"][0]["text"] = json!(format!(
                "{text} Davor wurden {gesendet} Befehle angenommen; beat_verstehen zeigt, was \
                 gilt."
            ));
        }
        fehler
    }

    /// `ueberschreiben` mit `sampleEntfernen`: nimmt den Clip herunter.
    pub(crate) fn beat_sample_entfernen(&self, args: &Value) -> Value {
        self.an_adresse(args, |dienst, ohne, adresse| {
            let bild = match dienst.leitung_bild() {
                Ok(bild) => bild,
                Err(fehler) => return fehler,
            };
            let Some(wert) = ohne.get("stimme").filter(|s| !s.is_null()) else {
                return dienst.live_fehler("sampleEntfernen braucht stimme.", "ungueltig");
            };
            let index = match stimme_aus_wert(wert, stimmen_anzahl(&bild)) {
                Ok(index) => index,
                Err(satz) => return dienst.live_fehler(&satz, "ungueltig"),
            };
            let mut mehr = Map::new();
            mehr.insert("stimme".into(), json!(stimme_name(index)));
            if !traegt_clip(&bild, index) {
                mehr.insert(
                    "hinweis".into(),
                    json!("Die Stimme trug kein Sample: Es gab nichts herunterzunehmen."),
                );
                return dienst.beat_antwort(&bild, adresse, 0, &[], mehr);
            }
            mehr.insert("warSample".into(), json!(clip_name(&bild, index)));
            if let Err(fehler) = dienst.beat_frage(
                "seqClip",
                json!({ "stimme": stimme_wert(index), "pfad": null }),
                &["ok", "error"],
            ) {
                return fehler;
            }
            let danach = dienst
                .leitung
                .warte(&|b| !traegt_clip(b, index), CLIP_FRIST)
                .ok()
                .unwrap_or_else(|| bild.clone());
            dienst.beat_antwort(&danach, adresse, 1, &[], mehr)
        })
    }

    /// `ueberschreiben` mit `sampleStapelZurueck`: nur der letzte atomare
    /// Slice-Cliptransfer wird wiederhergestellt.
    pub(crate) fn beat_sample_stapel_zurueck(&self, args: &Value) -> Value {
        self.an_adresse(args, |dienst, ohne, adresse| {
            let Some(objekt) = ohne.as_object() else {
                return dienst.live_fehler("sampleStapelZurueck erwartet ein Objekt.", "ungueltig");
            };
            if let Some(fremd) = objekt.keys().find(|feld| feld.as_str() != "rueckwegId") {
                return dienst.live_fehler(
                    &format!("sampleStapelZurueck kennt das Feld {fremd:?} nicht."),
                    "ungueltig",
                );
            }
            let Some(kennung) = objekt.get("rueckwegId").and_then(Value::as_str) else {
                return dienst.live_fehler(
                    "sampleStapelZurueck braucht rueckwegId aus beat_sample.",
                    "ungueltig",
                );
            };
            if kennung.len() != 32 || !kennung.bytes().all(|b| b.is_ascii_hexdigit()) {
                return dienst.live_fehler(
                    "rueckwegId muss aus genau 32 hexadezimalen Zeichen bestehen.",
                    "ungueltig",
                );
            }
            let bild = match dienst.leitung_bild() {
                Ok(bild) => bild,
                Err(fehler) => return fehler,
            };
            if let Err(fehler) = dienst.beat_frage(
                "seqClipStapelZurueck",
                json!({ "rueckwegId": kennung }),
                &["ok", "error"],
            ) {
                return fehler;
            }
            let danach = dienst
                .leitung
                .warte(
                    &|bericht| bericht.status_nr > bild.status_nr,
                    RUECKWEG_STATUS_FRIST,
                )
                .ok();
            let mut mehr = Map::new();
            mehr.insert("rueckwegId".into(), json!(kennung));
            mehr.insert("zurueckgenommen".into(), json!(true));
            dienst.beat_rueckweg_antwort(danach.as_ref(), bild.status_nr, adresse, mehr)
        })
    }
}

fn neue_rueckweg_id() -> Result<String, ()> {
    let mut bytes = [0u8; 16];
    crate::zufall::fuelle(&mut bytes).map_err(|_| ())?;
    let mut kennung = String::with_capacity(32);
    for byte in bytes {
        use std::fmt::Write as _;
        let _ = write!(kennung, "{byte:02x}");
    }
    Ok(kennung)
}

/// Die Tonhöhe des Clips einer Stimme in Halbtönen, wie der Bericht sie führt: am
/// globalen Sequenzer im Spiegel der Mischung (`mischung.seqClipTonhoehe`), an
/// einem Deck im Kanalzug seines Sequenzers.
pub fn clip_tonhoehe(bild: &Bild, adresse: &str, stimme: usize) -> Option<f64> {
    let im_kanalzug = bild
        .status
        .pointer(&format!("/sequenzer/kanalzug/seqClipTonhoehe/{stimme}"));
    let wert = if adresse == "global" {
        bild.mischung
            .as_ref()
            .and_then(|m| m.pointer(&format!("/seqClipTonhoehe/{stimme}")))
            .or(im_kanalzug)
    } else {
        im_kanalzug
    };
    wert.and_then(Value::as_f64)
}

/// Zwei Tonhöhen gelten als gleich, wenn sie sich um weniger als einen
/// Zehntelcent unterscheiden (die Engine führt `f32`).
fn nahe(a: f64, b: f64) -> bool {
    (a - b).abs() < 0.001
}

/// Der Name des Clips einer Stimme, wie der Bericht ihn nennt.
fn clip_name(bild: &Bild, stimme: usize) -> String {
    bild.status
        .pointer(&format!("/sequenzer/clipNamen/{stimme}"))
        .and_then(Value::as_str)
        .map_or_else(|| "ohne Namen".to_string(), |n| bereinige(n, 60))
}

/// Die geprüften Angaben zu `slices`.
struct SlicePlan {
    anzahl: usize,
    muster: bool,
    /// Der Anhang an die Anfrage (`&empfindlichkeit=…&abstand_s=…`).
    abfrage: String,
}

fn slice_angaben(wert: &Value) -> Result<SlicePlan, String> {
    let objekt = wert.as_object().ok_or("slices ist ein Objekt.")?;
    const SLICE_FELDER: [&str; 6] = [
        "anzahl",
        "empfindlichkeit",
        "abstandS",
        "muster",
        "vonS",
        "bisS",
    ];
    if let Some(fremd) = objekt.keys().find(|k| !SLICE_FELDER.contains(&k.as_str())) {
        return Err(format!(
            "slices kennt {fremd:?} nicht: {}.",
            SLICE_FELDER.join(", ")
        ));
    }
    let anzahl = match objekt.get("anzahl").filter(|a| !a.is_null()) {
        None => 4,
        Some(a) => a
            .as_i64()
            .filter(|n| (1..=SLICES_MAX).contains(n))
            .and_then(|n| usize::try_from(n).ok())
            .ok_or_else(|| format!("slices.anzahl ist eine ganze Zahl von 1 bis {SLICES_MAX}."))?,
    };
    let mut abfrage = String::new();
    if let Some(e) = zahl_arg(wert, "empfindlichkeit")? {
        let e = im_bereich("slices.empfindlichkeit", e, 0.0, 1.0, "")?;
        abfrage.push_str(&format!("&empfindlichkeit={e}"));
    }
    if let Some(a) = zahl_arg(wert, "abstandS")? {
        let a = im_bereich("slices.abstandS", a, 0.01, 10.0, " s")?;
        abfrage.push_str(&format!("&abstand_s={a}"));
    }
    // Der Bereich irgendwo in der Datei: Die Engine klemmt ihn auf das Dateiende und
    // auf ihr Fenster und nennt, was sie gesehen hat.
    let von = zahl_arg(wert, "vonS")?
        .map(|v| im_bereich("slices.vonS", v, 0.0, 36_000.0, " s"))
        .transpose()?;
    let bis = zahl_arg(wert, "bisS")?
        .map(|b| im_bereich("slices.bisS", b, 0.0, 36_000.0, " s"))
        .transpose()?;
    if let (Some(von), Some(bis)) = (von, bis)
        && bis <= von
    {
        return Err("slices.bisS muss grösser sein als slices.vonS.".into());
    }
    if let Some(von) = von {
        abfrage.push_str(&format!("&von_s={von}"));
    }
    if let Some(bis) = bis {
        abfrage.push_str(&format!("&bis_s={bis}"));
    }
    Ok(SlicePlan {
        anzahl,
        muster: bool_arg(wert, "muster")?.unwrap_or(false),
        abfrage,
    })
}

/// Die geprüften Angaben zu `ausschnitt`: (abS, dauerS, einblendS, ausblendS).
fn ausschnitt_angaben(wert: &Value) -> Result<(f64, f64, f64, f64), String> {
    let objekt = wert.as_object().ok_or("ausschnitt ist ein Objekt.")?;
    if let Some(fremd) = objekt
        .keys()
        .find(|k| !["abS", "dauerS", "einblendMs", "ausblendMs"].contains(&k.as_str()))
    {
        return Err(format!(
            "ausschnitt kennt {fremd:?} nicht: abS, dauerS, einblendMs, ausblendMs."
        ));
    }
    let ab = im_bereich(
        "ausschnitt.abS",
        zahl_arg(wert, "abS")?.unwrap_or(0.0),
        0.0,
        36_000.0,
        " s",
    )?;
    let Some(dauer) = zahl_arg(wert, "dauerS")? else {
        return Err("ausschnitt braucht dauerS (Sekunden).".into());
    };
    let dauer = im_bereich("ausschnitt.dauerS", dauer, 0.005, 30.0, " s")?;
    let blende = |feld: &str, vorgabe: f64| -> Result<f64, String> {
        let wert_ms = zahl_arg(wert, feld)?.unwrap_or(vorgabe);
        Ok(im_bereich(&format!("ausschnitt.{feld}"), wert_ms, 0.0, 5_000.0, " ms")? / 1000.0)
    };
    Ok((
        ab,
        dauer,
        blende("einblendMs", 0.0)?,
        blende("ausblendMs", 5.0)?,
    ))
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::aufnahme_wahl::tests::{REIHENFOLGEN, rumpf as gleichnamige};
    use crate::beat::testbild::*;
    use crate::testhilfe::{Puppenleitung, Puppenmotor, alle_rechte, bild_mit, rechte_ohne, rufe};
    use crate::ws::Leitung;
    use crate::{Recht, Rechte};
    use std::sync::Arc;

    /// Ein Dienst mit Leitung und Motor: Samples brauchen beide Wege.
    fn mit_motor(bild: Bild, rechte: Rechte) -> (Dienst, Arc<Puppenleitung>, Arc<Puppenmotor>) {
        let leitung = Arc::new(Puppenleitung::neu(bild));
        let motor = Arc::new(Puppenmotor::default());
        motor.antwortet(
            "/aufnahmen",
            200,
            r#"{"aufnahmen":[{"name":"take2.wav","pfad":"C:/auf/take2.wav","dauerS":4.0},{"name":"take1.wav","pfad":"C:/auf/take1.wav","dauerS":2.0}],"ordner":"C:/auf","zustand":"gelesen"}"#,
        );
        motor.antwortet(
            "/schnitt-slices",
            200,
            r#"{"abtastrate":48000,"fensterS":2.0,"gekuerzt":false,"quellenFassung":"path-size-mtime-ctime-probe-v3:2:testquelle","einsaetze":[0.0,0.5,1.0,1.5],"staerken":[9,5,9,5],"muster":null}"#,
        );
        // Der Callback der Puppe: Ein Clip-Befehl setzt Bit und Namen der Stimme.
        leitung.wirkt(|typ, f, bild| {
            if typ == "seqClipStapel" {
                if let Some(clips) = f["clips"].as_array() {
                    for clip in clips {
                        let i = match &clip["stimme"] {
                            Value::String(s) => ["kick", "snare", "hihat", "bass"]
                                .iter()
                                .position(|n| *n == s.as_str())
                                .unwrap_or(0),
                            sonst => sonst.as_u64().unwrap_or(0) as usize,
                        };
                        let s = &mut bild.status["sequenzer"];
                        let maske = s["clips"].as_u64().unwrap_or(0);
                        s["clips"] = json!(maske | (1 << i));
                        s["clipNamen"][i] =
                            json!(clip["pfad"].as_str().unwrap_or("").rsplit('/').next());
                        s["clipAusschnitte"][i] = clip["ausschnitt"].clone();
                    }
                }
                return;
            }
            let i = match &f["stimme"] {
                Value::String(s) => ["kick", "snare", "hihat", "bass"]
                    .iter()
                    .position(|n| *n == s.as_str())
                    .unwrap_or(0),
                sonst => sonst.as_u64().unwrap_or(0) as usize,
            };
            // Der Spiegel der Engine: die Tonhöhe je Stimme.
            if typ == "seqClipTonhoehe"
                && let Some(m) = bild.mischung.as_mut()
            {
                if !m["seqClipTonhoehe"].is_array() {
                    m["seqClipTonhoehe"] = json!(vec![0.0f64; 16]);
                }
                m["seqClipTonhoehe"][i] = f["halbtoene"].clone();
            }
            if typ != "seqClip" && typ != "seqClipAusschnitt" {
                return;
            }
            let s = &mut bild.status["sequenzer"];
            let maske = s["clips"].as_u64().unwrap_or(0);
            match f["pfad"].as_str() {
                Some(pfad) => {
                    s["clips"] = json!(maske | (1 << i));
                    s["clipNamen"][i] = json!(pfad.rsplit('/').next());
                    s["clipAusschnitte"][i] = f.get("ausschnitt").cloned().unwrap_or(Value::Null);
                }
                None => {
                    s["clips"] = json!(maske & !(1 << i));
                    s["clipNamen"][i] = Value::Null;
                }
            }
        });
        let dienst = Dienst::neu(motor.clone(), leitung.clone(), rechte, 4711);
        (dienst, leitung, motor)
    }

    #[test]
    fn mcp_beats_sample_legt_die_letzte_aufnahme_als_ganzes_und_als_ausschnitt_auf_stimmen() {
        let (dienst, leitung, _) = mit_motor(bild_mit(2), alle_rechte());
        let (a, fehler) = rufe(
            &dienst,
            "beat_sample",
            json!({ "stimme": "snare", "aufnahme": "letzte" }),
        );
        assert!(!fehler, "{a}");
        assert_eq!(a["sample"], "take2.wav", "die neueste steht vorn");
        assert_eq!(
            leitung.gesendet()[0],
            (
                "seqClip".to_string(),
                json!({ "stimme": "snare", "pfad": "C:/auf/take2.wav" })
            )
        );
        assert_eq!(a["beat"]["stimmen"][1]["sample"], "take2.wav");
        assert!(a.get("abweichungen").is_none(), "{a}");

        // Ein Ausschnitt in Sekunden wird zu Frames der Quelle (48 kHz).
        let (b, fehler) = rufe(
            &dienst,
            "beat_sample",
            json!({
                "stimme": 5 - 1, "aufnahme": "take1",
                "ausschnitt": { "abS": 0.5, "dauerS": 0.25, "ausblendMs": 10 }
            }),
        );
        assert!(!fehler, "{b}");
        let (typ, felder) = leitung.gesendet().pop().expect("Befehl");
        assert_eq!(typ, "seqClipAusschnitt");
        assert_eq!(felder["stimme"], "bass", "Spur 4 ist die Bass-Stimme");
        assert_eq!(felder["pfad"], "C:/auf/take1.wav");
        assert_eq!(
            felder["ausschnitt"],
            json!({
                "abtastrate": 48000, "anfang": 24000, "laenge": 12000,
                "einblendFrames": 0, "ausblendFrames": 480,
                "einblendKurve": "linear", "ausblendKurve": "linear"
            })
        );
        assert_eq!(
            b["beat"]["stimmen"][3]["ausschnitt"],
            json!({ "abS": 0.5, "dauerS": 0.25 })
        );
    }

    #[test]
    fn mcp_beats_sample_ersetzt_kein_vorhandenes_sample_das_kann_nur_ueberschreiben() {
        let mut bild = bild_mit(2);
        bild.status["sequenzer"]["clips"] = json!(1);
        bild.status["sequenzer"]["clipNamen"][0] = json!("mensch.wav");
        let (dienst, leitung, _) = mit_motor(bild, alle_rechte());
        let (a, fehler) = rufe(
            &dienst,
            "beat_sample",
            json!({ "stimme": "kick", "pfad": "C:/m/neu.wav" }),
        );
        assert!(fehler);
        assert_eq!(status_von(&a), "stimme_belegt");
        assert!(leitung.gesendet().is_empty(), "nichts geht hinaus");
        // Herunternehmen gibt es hier gar nicht.
        let (n, fehler) = rufe(
            &dienst,
            "beat_sample",
            json!({ "stimme": "kick", "entfernen": true }),
        );
        assert!(fehler);
        assert_eq!(status_von(&n), "ungueltig");
        // ueberschreiben darf beides.
        let (e, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "sampleErsetzen", "stimme": "kick", "pfad": "C:/m/neu.wav" }),
        );
        assert!(!fehler, "{e}");
        assert_eq!(e["aktion"], "sampleErsetzen");
        assert_eq!(e["beat"]["stimmen"][0]["sample"], "neu.wav");
        let (w, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "sampleEntfernen", "stimme": "kick" }),
        );
        assert!(!fehler, "{w}");
        assert_eq!(w["warSample"], "neu.wav");
        assert_eq!(
            w["beat"]["stimmen"][0]["klang"], "kick",
            "der gebaute Klang ist wieder da"
        );
        assert_eq!(
            leitung.gesendet().pop().expect("Befehl").1,
            json!({ "stimme": "kick", "pfad": null })
        );
    }

    #[test]
    fn mcp_beats_sample_verteilt_slices_auf_stimmen_und_setzt_auf_wunsch_das_muster() {
        let (dienst, leitung, motor) = mit_motor(bild_mit(2), alle_rechte());
        // 128 BPM: ein Sechzehntel dauert 0,1172 s - die Einsätze 0 / 0,5 / 1,0 s
        // liegen auf den Schritten 1, 5 (0,5 / 0,1172 = 4,27) und 10 (8,53).
        let (a, fehler) = rufe(
            &dienst,
            "beat_sample",
            json!({
                "stimme": "snare", "pfad": "C:/m/loop.wav",
                "slices": { "anzahl": 3, "empfindlichkeit": 0.7, "muster": true }
            }),
        );
        assert!(!fehler, "{a}");
        assert_eq!(
            arten(&leitung),
            ["seqClipStapel", "seqStep", "seqStep", "seqStep"]
        );
        assert_eq!(a["gesendet"], 4);
        let stimmen = a["stimmen"].as_array().expect("Stimmen");
        assert_eq!(stimmen.len(), 3);
        assert_eq!(
            stimmen[0],
            json!({ "stimme": "snare", "abS": 0.0, "dauerS": 0.5, "schritt": 1 })
        );
        assert_eq!(stimmen[1]["stimme"], "hihat");
        assert_eq!(stimmen[1]["schritt"], 5);
        assert_eq!(stimmen[2]["schritt"], 10);
        let gesendet = leitung.gesendet();
        assert_eq!(
            gesendet[0].1["clips"][0]["quellenFassung"],
            "path-size-mtime-ctime-probe-v3:2:testquelle"
        );
        assert_eq!(gesendet[0].1["nurLeer"], true);
        assert_eq!(gesendet[0].1["clips"][1]["ausschnitt"]["anfang"], 24000);
        assert_eq!(gesendet[0].1["clips"][1]["ausschnitt"]["laenge"], 24000);
        assert_eq!(
            gesendet[0].1["clips"][1]["ausschnitt"]["ausblendFrames"],
            240
        );
        assert_eq!(
            gesendet[2].1,
            json!({ "stimme": "hihat", "schritt": 4, "an": true })
        );
        assert_eq!(motor.rufzahl("GET"), 1, "eine Analyse, kein zweiter Ruf");
        // Vier Slices ab snare brauchen Stimme 5: Der Sequenzer führt vier.
        let (z, fehler) = rufe(
            &dienst,
            "beat_sample",
            json!({ "stimme": "snare", "pfad": "C:/m/loop.wav", "slices": { "anzahl": 4 } }),
        );
        assert!(fehler);
        assert_eq!(status_von(&z), "ungueltig");
        assert!(z["sitzung"].is_number());
    }

    #[test]
    fn mcp_slices_nutzt_mehr_als_vier_aktive_stimmen_in_einem_clipstapel() {
        let mut bild = bild_mit(2);
        bild.status["sequenzer"]["stimmen"] = json!(16);
        let (dienst, leitung, motor) = mit_motor(bild, alle_rechte());
        motor.antwortet(
            "/schnitt-slices",
            200,
            r#"{"abtastrate":48000,"fensterS":3.0,"gekuerzt":false,"quellenFassung":"path-size-mtime-ctime-probe-v3:2:testquelle","einsaetze":[0.0,0.5,1.0,1.5,2.0],"staerken":[9,5,9,5,9],"muster":null}"#,
        );
        let (antwort, fehler) = rufe(
            &dienst,
            "beat_sample",
            json!({
                "stimme": "kick", "pfad": "C:/m/loop.wav",
                "slices": { "anzahl": 5 }
            }),
        );
        assert!(!fehler, "{antwort}");
        let gesendet = leitung.gesendet();
        assert_eq!(gesendet.len(), 1, "ein atomarer Transferbefehl");
        assert_eq!(gesendet[0].0, "seqClipStapel");
        assert_eq!(gesendet[0].1["clips"].as_array().unwrap().len(), 5);
        assert_eq!(
            gesendet[0].1["clips"][0]["quellenFassung"],
            "path-size-mtime-ctime-probe-v3:2:testquelle"
        );
        assert_eq!(gesendet[0].1["rueckwegId"], antwort["rueckwegId"]);
        assert_eq!(antwort["rueckwegId"].as_str().unwrap().len(), 32);
        assert_eq!(antwort["stimmen"].as_array().unwrap().len(), 5);
    }

    #[test]
    fn mcp_sample_stapel_rueckweg_wartet_auf_neuen_statusbericht() {
        let (dienst, leitung, _) = mit_motor(bild_mit(2), alle_rechte());
        leitung.status_spaeter_melden(&["seqClipStapelZurueck"]);
        leitung.wirkt(|typ, _, bild| {
            if typ == "seqClipStapelZurueck" {
                bild.status["sequenzer"]["clips"] = json!(1);
                bild.status["sequenzer"]["clipNamen"][0] = json!("zurueck.wav");
            }
        });
        let vorher_status_nr = leitung.bild().unwrap().status_nr;
        let kennung = "0123456789abcdef0123456789abcdef";
        let (antwort, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "sampleStapelZurueck", "rueckwegId": kennung }),
        );
        assert!(!fehler, "{antwort}");
        assert_eq!(antwort["aktion"], "sampleStapelZurueck");
        assert_eq!(antwort["rueckwegId"], kennung);
        assert_eq!(antwort["zurueckgenommen"], true);
        assert_eq!(antwort["statusFrisch"], true);
        assert_eq!(antwort["statusNrVorher"], vorher_status_nr);
        assert!(antwort["statusNr"].as_u64().unwrap() > vorher_status_nr);
        assert_eq!(antwort["beat"]["stimmen"][0]["sample"], "zurueck.wav");
        assert_eq!(
            leitung.bild().unwrap().status["sequenzer"]["clipNamen"][0],
            "zurueck.wav"
        );
        assert_eq!(
            leitung.gesendet(),
            [(
                "seqClipStapelZurueck".to_string(),
                json!({ "rueckwegId": kennung })
            )]
        );

        let (ungueltig, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "sampleStapelZurueck", "rueckwegId": "alt" }),
        );
        assert!(fehler);
        assert_eq!(status_von(&ungueltig), "ungueltig");
        assert_eq!(leitung.gesendet().len(), 1, "ungueltige ID sendet nichts");
    }

    #[test]
    fn mcp_beats_sample_schuetzt_pad_das_nach_statuswahl_und_vor_transfer_belegt_wird() {
        use std::sync::Arc;
        use std::sync::atomic::{AtomicBool, Ordering};
        use std::time::Duration;

        let (dienst, leitung, motor) = mit_motor(bild_mit(2), alle_rechte());
        let zwischenzeitlich_belegt = Arc::new(AtomicBool::new(false));
        let belegt_fuer_antwort = Arc::clone(&zwischenzeitlich_belegt);
        leitung.lehnt_ab(move |typ, felder| {
            if typ == "seqClipStapel"
                && felder["nurLeer"] == true
                && belegt_fuer_antwort.load(Ordering::SeqCst)
            {
                Some(json!({
                    "type": "error", "id": 1, "code": "verworfen",
                    "message": "Stimme wurde inzwischen belegt"
                }))
            } else {
                None
            }
        });
        motor.tor.store(true, Ordering::SeqCst);
        let worker = std::thread::spawn(move || {
            rufe(
                &dienst,
                "beat_sample",
                json!({
                    "stimme": "kick", "pfad": "C:/m/neu.wav",
                    "slices": { "anzahl": 1 }
                }),
            )
        });

        let mut analyse_angefordert = false;
        for _ in 0..500 {
            analyse_angefordert = motor
                .rufe
                .lock()
                .unwrap()
                .iter()
                .any(|(_, pfad, _)| pfad.contains("/schnitt-slices"));
            if analyse_angefordert {
                break;
            }
            std::thread::sleep(Duration::from_millis(2));
        }
        if !analyse_angefordert {
            motor.tor.store(false, Ordering::SeqCst);
            let _ = worker.join();
            panic!("MCP hat die Slice-Analyse nicht angefordert");
        }

        leitung.aendere(|bild| {
            bild.status["sequenzer"]["clips"] = json!(1);
            bild.status["sequenzer"]["clipNamen"][0] = json!("zwischenzeitlich.wav");
        });
        zwischenzeitlich_belegt.store(true, Ordering::SeqCst);
        motor.tor.store(false, Ordering::SeqCst);
        let (antwort, fehler) = worker.join().unwrap();

        assert!(
            fehler,
            "die Engine weist nurLeer nach dem Statusrennen ab: {antwort}"
        );
        let gesendet = leitung.gesendet();
        assert_eq!(gesendet.len(), 1, "{gesendet:?}");
        assert_eq!(gesendet[0].0, "seqClipStapel");
        assert_eq!(gesendet[0].1["nurLeer"], true);
        let stand = crate::ws::Leitung::bild(leitung.as_ref()).unwrap();
        assert_eq!(stand.status["sequenzer"]["clips"], 1);
        assert_eq!(
            stand.status["sequenzer"]["clipNamen"][0],
            "zwischenzeitlich.wav"
        );
    }

    #[test]
    fn mcp_beats_sample_sendet_nichts_ohne_quellenfassung_der_analyse() {
        let (dienst, leitung, motor) = mit_motor(bild_mit(2), alle_rechte());
        motor.antwortet(
            "/schnitt-slices",
            200,
            r#"{"abtastrate":48000,"fensterS":2.0,"gekuerzt":false,"einsaetze":[0.0],"staerken":[9],"muster":null}"#,
        );
        let (antwort, fehler) = rufe(
            &dienst,
            "beat_sample",
            json!({
                "stimme": "kick", "pfad": "C:/m/titel.wav",
                "slices": { "anzahl": 1 }
            }),
        );
        assert!(fehler, "fehlender Quellenbeleg wird abgelehnt: {antwort}");
        assert!(leitung.gesendet().is_empty(), "kein Sample ohne Fassung");
    }

    #[test]
    fn mcp_beats_sample_stimmt_ein_sample_in_halbtoenen_und_nennt_was_von_vorher_gilt() {
        let (dienst, leitung, _) = mit_motor(bild_mit(2), alle_rechte());
        let (a, fehler) = rufe(
            &dienst,
            "beat_sample",
            json!({ "stimme": "snare", "pfad": "C:/m/ton.wav", "tonhoehe": 12 }),
        );
        assert!(!fehler, "{a}");
        assert_eq!(arten(&leitung), ["seqClip", "seqClipTonhoehe"]);
        assert_eq!(
            leitung.gesendet()[1].1,
            json!({ "stimme": "snare", "halbtoene": 12.0 })
        );
        assert_eq!(a["gesendet"], 2);
        assert_eq!(a["stimmen"][0]["tonhoehe"], 12.0);
        assert!(a.get("abweichungen").is_none(), "{a}");
        assert!(a.get("hinweise").is_none(), "{a}");

        // Nur stimmen: Das Sample bleibt liegen, ein Befehl geht hinaus.
        let (b, fehler) = rufe(
            &dienst,
            "beat_sample",
            json!({ "stimme": "snare", "tonhoehe": -0.5 }),
        );
        assert!(!fehler, "{b}");
        assert_eq!(
            leitung.gesendet().pop().expect("Befehl"),
            (
                "seqClipTonhoehe".to_string(),
                json!({ "stimme": "snare", "halbtoene": -0.5 })
            )
        );
        assert_eq!(b["sample"], "ton.wav");
        assert_eq!(
            b["stimmen"][0],
            json!({ "stimme": "snare", "tonhoehe": -0.5, "tonhoeheVorher": 12.0 })
        );
        assert_eq!(arten(&leitung).len(), 3, "kein zweites seqClip");
        assert!(b.get("abweichungen").is_none(), "{b}");

        // Ein neues Sample auf der gestimmten Stimme (nur über ueberschreiben):
        // Die Tonhöhe bleibt stehen, und die Antwort sagt es.
        let (c, fehler) = rufe(
            &dienst,
            "ueberschreiben",
            json!({ "aktion": "sampleErsetzen", "stimme": "snare", "pfad": "C:/m/neu.wav" }),
        );
        assert!(!fehler, "{c}");
        assert_eq!(c["stimmen"][0]["tonhoehe"], -0.5);
        let hinweis = c["hinweise"][0].as_str().expect("Hinweis");
        assert!(
            hinweis.contains("von vorher") && hinweis.contains("-0.5"),
            "{hinweis}"
        );
        // Kontrolle: Auf einer ungestimmten Stimme steht kein Hinweis.
        let (d, fehler) = rufe(
            &dienst,
            "beat_sample",
            json!({ "stimme": "kick", "pfad": "C:/m/neu.wav" }),
        );
        assert!(!fehler, "{d}");
        assert!(d.get("hinweise").is_none(), "{d}");
        assert!(d["stimmen"][0].get("tonhoehe").is_none(), "{d}");
    }

    #[test]
    fn mcp_beats_sample_schneidet_slices_irgendwo_in_der_datei() {
        let (dienst, leitung, motor) = mit_motor(bild_mit(2), alle_rechte());
        motor.antwortet(
            "/schnitt-slices",
            200,
            r#"{"abtastrate":48000,"fensterS":90.0,"gekuerzt":true,"quellenFassung":"path-size-mtime-ctime-probe-v3:2:testquelle","einsaetze":[200.1,200.6],"staerken":[9,5],"muster":null,"vonS":200.1,"bisS":202.0,"dateiS":372.4,"bereichMaxS":90.0}"#,
        );
        let (a, fehler) = rufe(
            &dienst,
            "beat_sample",
            json!({
                "stimme": "snare", "pfad": "C:/m/titel.wav",
                "slices": { "anzahl": 2, "vonS": 200.1, "bisS": 202, "muster": true }
            }),
        );
        assert!(!fehler, "{a}");
        let abfrage = motor.rufe.lock().unwrap()[0].1.clone();
        assert!(
            abfrage.ends_with("&von_s=200.1&bis_s=202"),
            "der Bereich geht an die Engine: {abfrage}"
        );
        let gesendet = leitung.gesendet();
        assert_eq!(gesendet[0].0, "seqClipStapel");
        let clips = &gesendet[0].1["clips"];
        assert_eq!(
            clips[0]["quellenFassung"],
            "path-size-mtime-ctime-probe-v3:2:testquelle"
        );
        assert_eq!(clips[0]["ausschnitt"]["anfang"], 9_604_800);
        assert_eq!(clips[0]["ausschnitt"]["laenge"], 24_000);
        // Der letzte Slice endet am Bereichsende (202,0 s), nicht am Fenster (90 s).
        assert_eq!(clips[1]["ausschnitt"]["anfang"], 9_628_800);
        assert_eq!(clips[1]["ausschnitt"]["laenge"], 67_200);
        assert_eq!(a["stimmen"][0]["schritt"], 1, "{a}");
        assert_eq!(a["stimmen"][1]["schritt"], 5, "{a}");
        assert_ne!(
            schritt_von(200.1, 128.0),
            0,
            "Kontrolle: ab Dateianfang gezählt wäre es nicht Schritt 1"
        );
        assert_eq!(
            a["hinweise"][0],
            "Gesehen wurde 200.1 bis 202 s von 372.4 s."
        );
    }

    #[test]
    fn mcp_beats_sample_prueft_angaben_quelle_und_recht_bevor_etwas_hinausgeht() {
        let (dienst, leitung, _) = mit_motor(bild_mit(2), alle_rechte());
        for (args, status) in [
            (json!({ "pfad": "C:/x.wav" }), "ungueltig"),
            (json!({ "stimme": "kick" }), "ungueltig"),
            (
                json!({ "stimme": "kick", "pfad": "C:/x.wav", "aufnahme": "letzte" }),
                "ungueltig",
            ),
            (
                json!({ "stimme": "kick", "pfad": "C:/x.wav", "tonhoehe": 24.5 }),
                "ungueltig",
            ),
            (
                json!({ "stimme": "kick", "pfad": "C:/x.wav", "tonhoehe": "hoch" }),
                "ungueltig",
            ),
            (json!({ "stimme": "kick", "tonhoehe": 3 }), "kein_sample"),
            (
                json!({
                    "stimme": "kick", "pfad": "C:/x.wav",
                    "slices": { "vonS": 200, "bisS": 100 }
                }),
                "ungueltig",
            ),
            (
                json!({ "stimme": "kick", "pfad": "C:/x.wav", "ausschnitt": { "abS": 1 } }),
                "ungueltig",
            ),
            (
                json!({ "stimme": "kick", "pfad": "C:/x.wav", "ausschnitt": { "dauerS": 90 } }),
                "ungueltig",
            ),
            (
                json!({ "stimme": "kick", "pfad": "C:/x.wav", "slices": { "anzahl": 17 } }),
                "ungueltig",
            ),
            (
                json!({ "stimme": "kick", "aufnahme": "gibtesnicht" }),
                "nicht_gefunden",
            ),
        ] {
            let (a, fehler) = rufe(&dienst, "beat_sample", args.clone());
            assert!(fehler, "{args}");
            assert_eq!(status_von(&a), status, "{args}");
        }
        assert!(leitung.gesendet().is_empty(), "nichts geht hinaus");
        let (ohne, leitung, _) = mit_motor(bild_mit(2), rechte_ohne(Recht::Spielen));
        let (r, fehler) = rufe(
            &ohne,
            "beat_sample",
            json!({ "stimme": "kick", "pfad": "C:/x.wav" }),
        );
        assert!(fehler);
        assert_eq!(status_von(&r), "recht_fehlt");
        assert!(leitung.gesendet().is_empty());
    }

    #[test]
    fn mcp_beats_ausschnitt_und_schritt_rechnen_in_frames_und_sechzehnteln() {
        let a = ausschnitt_wert(44_100.0, 1.0, 0.002, 0.5, 0.5);
        assert_eq!(a["anfang"], 44_100);
        assert_eq!(a["laenge"], 88);
        // Die Blenden sind zusammen nie länger als der Ausschnitt.
        assert_eq!(a["einblendFrames"], 44);
        assert_eq!(a["ausblendFrames"], 44);
        assert_eq!(schritt_von(0.0, 120.0), 0);
        assert_eq!(schritt_von(0.5, 120.0), 4, "eine Viertel bei 120 BPM");
        assert_eq!(
            schritt_von(2.0, 120.0),
            0,
            "ein Takt weiter ist wieder Schritt 1"
        );
    }

    #[test]
    fn sample_nimmt_genau_die_genannte_endung_und_raet_nie() {
        for reihe in REIHENFOLGEN {
            for endung in ["wav", "mp3", "flac"] {
                let (dienst, leitung, motor) = mit_motor(bild_mit(2), alle_rechte());
                motor.antwortet("/aufnahmen", 200, &gleichnamige(&reihe));
                let datei = format!("Titel.{endung}");
                let (a, fehler) = rufe(
                    &dienst,
                    "beat_sample",
                    json!({ "stimme": "kick", "aufnahme": datei }),
                );
                assert!(!fehler, "{reihe:?} {datei}: {a}");
                assert_eq!(
                    leitung.gesendet()[0],
                    (
                        "seqClip".to_string(),
                        json!({ "stimme": "kick", "pfad": format!("C:/auf/{datei}") })
                    ),
                    "{reihe:?} {datei}"
                );
                assert_eq!(a["sample"], datei);
                assert_eq!(a["angefordert"], datei);
                assert_eq!(a["aufgeloest"]["endung"], endung);
            }
            let (dienst, leitung, motor) = mit_motor(bild_mit(2), alle_rechte());
            motor.antwortet("/aufnahmen", 200, &gleichnamige(&reihe));
            let (a, fehler) = rufe(
                &dienst,
                "beat_sample",
                json!({ "stimme": "kick", "aufnahme": "Titel" }),
            );
            assert!(fehler, "{a}");
            assert_eq!(status_von(&a), "mehrdeutig");
            assert_eq!(a["kandidaten"].as_array().map(Vec::len), Some(3), "{a}");
            assert!(leitung.gesendet().is_empty(), "nichts geht hinaus");
        }
    }
}
