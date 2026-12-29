//! Das Gedächtnis des Adapters.
//!
//! Die Engine holt einen Moment an seiner Nummer zurück (`editRevision`), nie an einer Uhrzeit. Ein Agent hört „vor einer halben
//! Minute“. Dazwischen steht dieses Buch: Zu jedem Schreiben, das der Draht meldet (`projektGeschrieben`), fragt ein eigener Faden
//! gleich nach der Nummer, die jetzt gilt, und wie der Schritt heißt. Mitzählen scheidet aus: Eine Musterwahl schreibt, ohne dass die
//! Nummer steigt, und eine Meldung kann zwei Schreiben zusammenfassen.

use std::collections::{HashMap, VecDeque};
use std::sync::mpsc::{self, Receiver, Sender};
use std::sync::{Arc, Mutex};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::http::{HttpMotor, Motor, Zugang, url_kodieren};
use crate::verlauf::Wer;
use crate::zustand::{bereinige, runde};
use crate::{Dienst, name_taugt, schloss, text_von, werkzeug_fehler, zahl_von};

/// So viele Stände je Stück und so viele Musterwechsel behält das Buch.
const STAENDE_MAX: usize = 512;
/// So lange wartet der Faden nach einer Meldung: Die Oberfläche liest zuerst, und was dicht folgt, ist eine Frage.
const SAMMELN: Duration = Duration::from_millis(120);
/// Die Adresse des Studios unter den Zeitlinien.
const STUDIO: u64 = 255;
/// Weiter zurück fragt niemand mit einer Uhr: zehn Stunden.
const VOR_S_MAX: f64 = 36_000.0;

#[derive(Clone, Debug, PartialEq)]
struct Stand {
    zeit_ms: u64,
    wer: Wer,
    was: Option<String>,
    nummer: Option<u64>,
}

#[derive(Default)]
struct Stueck {
    staende: VecDeque<Stand>,
    /// Die Dateirevision, die zuletzt gemeldet und beantwortet ist.
    revision: String,
    /// Je Sitzung, wie viele Schritte zuletzt zum Wiederholen bereitlagen.
    wiederholen: HashMap<u64, u64>,
    fort_seit: Option<u64>,
    luecken: Vec<(u64, u64)>,
}

/// Ohne Muster ist es die Kette.
#[derive(Clone, Debug, PartialEq)]
struct Klang {
    zeit_ms: u64,
    projekt: String,
    muster: Option<String>,
    spielt: bool,
}

/// Eine Frage an die Engine: Welche Nummer trägt dieses Stück?
#[derive(Clone, Debug)]
struct Frage {
    projekt: String,
    zeit_ms: u64,
    /// Revision und Sitzung eines Schreibens; `None`: Das Stück kommt in Sicht, oder der Draht steht wieder.
    schreiben: Option<(String, Option<u64>)>,
}

/// Was die Engine dazu sagt (`GET /projekt?…&format=bearbeitung`).
#[derive(Clone, Debug, Default)]
struct Auskunft {
    revision: String,
    nummer: u64,
    marke: Option<String>,
    marke_vor: Option<String>,
    wiederholen: u64,
}

/// Ein Moment, wie ihn die Engine zurückholt.
#[derive(Clone, Debug, PartialEq)]
struct Moment {
    nummer: u64,
    vor_ms: u64,
    klang: Option<Option<String>>,
    danach: Vec<Stand>,
}

#[derive(Default)]
struct Buch {
    /// Mit dieser Nummer schreibt dieser Adapter.
    eigene: u64,
    stuecke: HashMap<String, Stueck>,
    klang: VecDeque<Klang>,
}

/// „24 s“, „3 min“: so genau, wie man es sagt.
fn dauer(ms: u64) -> String {
    match ms / 1000 {
        s @ 0..=120 => format!("{s} s"),
        s => format!("{} min", s / 60),
    }
}

impl Buch {
    /// Trägt ein, was die Engine auf die Fragen zu einem Stück geantwortet hat, die älteste zuerst.
    fn trage_ein(&mut self, projekt: &str, fragen: &[Frage], a: &Auskunft) {
        let eigene = self.eigene;
        let s = self.stuecke.entry(projekt.to_string()).or_default();
        a.revision.clone_into(&mut s.revision);
        for (i, frage) in fragen.iter().enumerate() {
            let bekannt = s.staende.iter().rev().find_map(|x| x.nummer);
            let (wer, was, gilt) = match &frage.schreiben {
                Some((revision, sitzung)) => {
                    let gilt = *revision == a.revision;
                    let vorher = sitzung
                        .filter(|_| gilt)
                        .and_then(|n| s.wiederholen.insert(n, a.wiederholen));
                    let was = match &a.marke_vor {
                        Some(marke) if vorher.is_some_and(|v| a.wiederholen > v) => {
                            Some(format!("zurückgenommen: {marke}"))
                        }
                        _ => a.marke.clone(),
                    };
                    let wer = match sitzung {
                        Some(n) if *n == eigene => Wer::Du,
                        Some(_) => Wer::Mensch,
                        None => Wer::Unbekannt,
                    };
                    (wer, was.filter(|_| gilt), gilt)
                }
                None => (Wer::Unbekannt, None, i + 1 == fragen.len()),
            };
            let nummer = gilt.then_some(a.nummer);
            if let Some(seit) = s.fort_seit.take()
                && nummer != bekannt
            {
                // Was in der Zwischenzeit geschah, hat niemand gemeldet.
                s.luecken.push((seit, frage.zeit_ms));
            }
            // Eine bloße Musterwahl lässt die Nummer stehen, und ein zweiter Blick sagt nichts Neues.
            if nummer.is_some() && nummer == bekannt {
                continue;
            }
            s.staende.push_back(Stand {
                zeit_ms: frage.zeit_ms,
                wer,
                was,
                nummer,
            });
            if s.staende.len() > STAENDE_MAX {
                s.staende.pop_front();
            }
        }
    }

    fn klang_merken(&mut self, neu: Klang) {
        let gleich = |k: &Klang| {
            (&k.projekt, &k.muster, k.spielt) == (&neu.projekt, &neu.muster, neu.spielt)
        };
        if self.klang.back().is_some_and(gleich) {
            return;
        }
        self.klang.push_back(neu);
        if self.klang.len() > STAENDE_MAX {
            self.klang.pop_front();
        }
    }

    fn stueck(&self, projekt: &str) -> Result<&Stueck, String> {
        self.stuecke
            .get(projekt)
            .filter(|s| !s.staende.is_empty())
            .ok_or_else(|| {
                format!(
                    "Von {projekt:?} kennt diese Sitzung noch keinen Moment: Sie sieht einem Stück erst zu, seit es klingt oder \
                     geschrieben wird."
                )
            })
    }

    /// Der Stand von vor `vor_ms`.
    fn vor(&self, projekt: &str, vor_ms: u64, jetzt: u64) -> Result<Moment, String> {
        let s = self.stueck(projekt)?;
        let beginn = s.staende[0].zeit_ms;
        let Some(t) = jetzt.checked_sub(vor_ms).filter(|t| *t >= beginn) else {
            return Err(format!(
                "So weit reicht das Gedächtnis dieser Sitzung nicht: {projekt:?} sieht sie seit {} zu.",
                dauer(jetzt.saturating_sub(beginn))
            ));
        };
        if s.luecken.iter().any(|(ab, bis)| (*ab..*bis).contains(&t)) {
            return Err(
                "In diesem Augenblick war der Adapter nicht mit der Engine verbunden, und danach stand das Stück anders da. \
                 Was genau galt, weiß er nicht."
                    .into(),
            );
        }
        let i = s.staende.iter().rposition(|x| x.zeit_ms <= t).unwrap_or(0);
        self.ab(projekt, s, i, t, jetzt)
    }

    /// Der Stand mit dieser Nummer.
    fn nummer(&self, projekt: &str, nummer: u64, jetzt: u64) -> Result<Moment, String> {
        let s = self.stueck(projekt)?;
        let i = s
            .staende
            .iter()
            .rposition(|x| x.nummer == Some(nummer))
            .ok_or_else(|| {
                format!("Den Stand {nummer} hat diese Sitzung nicht gesehen; sequenzer_projekt mit aktion verlauf nennt die bekannten.")
            })?;
        self.ab(projekt, s, i, s.staende[i].zeit_ms, jetzt)
    }

    fn ab(
        &self,
        projekt: &str,
        s: &Stueck,
        i: usize,
        t: u64,
        jetzt: u64,
    ) -> Result<Moment, String> {
        // Kam das nächste Schreiben, bevor die Engine antwortete, gilt dessen Stand.
        let (k, nummer) = (i..s.staende.len())
            .find_map(|k| Some((k, s.staende[k].nummer?)))
            .ok_or(
                "Die Engine hat zu diesem Stand noch keine Nummer genannt; gleich noch einmal.",
            )?;
        let klang = self.klang.iter().rev().find(|x| x.zeit_ms <= t);
        Ok(Moment {
            nummer,
            vor_ms: jetzt.saturating_sub(t),
            klang: klang
                .filter(|x| x.spielt && x.projekt == projekt)
                .map(|x| x.muster.clone()),
            danach: s.staende.range(k + 1..).cloned().collect(),
        })
    }

    /// Die bekannten Stände, das Jüngste zuerst.
    fn liste(&self, projekt: &str, max: usize, jetzt: u64) -> Vec<Value> {
        let staende = self.stuecke.get(projekt).map(|s| &s.staende);
        let bekannt = staende.into_iter().flatten().rev();
        bekannt
            .filter(|x| x.nummer.is_some())
            .take(max)
            .map(|x| zeile(x, jetzt))
            .collect()
    }
}

fn zeile(x: &Stand, jetzt: u64) -> Value {
    let mut z = json!({
        "vorS": runde(jetzt.saturating_sub(x.zeit_ms) as f64 / 1000.0, 1),
        "wer": x.wer.wort(),
    });
    if let Some(was) = &x.was {
        z["was"] = json!(bereinige(was, 80));
    }
    if let Some(nummer) = x.nummer {
        z["nummer"] = json!(nummer);
    }
    z
}

/// Das Buch samt Uhr und dem Weg zu dem Faden, der fragt.
pub struct Gedaechtnis {
    start: Instant,
    buch: Arc<Mutex<Buch>>,
    fragen: Sender<Frage>,
}

impl Gedaechtnis {
    /// Beginnt zuzusehen. Der Faden endet mit dem Draht.
    pub fn starten(zugang: Arc<Zugang>, eigene: u32) -> Result<Arc<Self>, String> {
        let (g, fragen) = Self::ohne_faden(eigene);
        let buch = Arc::clone(&g.buch);
        std::thread::Builder::new()
            .name("hades-momente".to_string())
            .spawn(move || frage_nach(&HttpMotor::neu(zugang), &buch, &fragen))
            .map_err(|e| format!("Das Gedächtnis konnte keinen Faden starten: {e}."))?;
        Ok(g)
    }

    fn ohne_faden(eigene: u32) -> (Arc<Self>, Receiver<Frage>) {
        let (fragen, empfaenger) = mpsc::channel();
        let buch = Buch {
            eigene: u64::from(eigene),
            ..Buch::default()
        };
        let g = Self {
            start: Instant::now(),
            buch: Arc::new(Mutex::new(buch)),
            fragen,
        };
        (Arc::new(g), empfaenger)
    }

    #[cfg(test)]
    pub fn taub() -> Arc<Self> {
        Self::ohne_faden(4711).0
    }

    fn jetzt(&self) -> u64 {
        u64::try_from(self.start.elapsed().as_millis()).unwrap_or(u64::MAX)
    }

    fn frage(&self, projekt: &str, schreiben: Option<(String, Option<u64>)>) {
        // Ist der Faden fort, weiß das Buch nichts Neues mehr, und das sagt es.
        let _ = self.fragen.send(Frage {
            projekt: projekt.to_string(),
            zeit_ms: self.jetzt(),
            schreiben,
        });
    }

    /// Ein Ereignis des Drahts, sobald es da ist.
    pub fn ereignis(&self, art: &str, e: &Value) {
        let Some(projekt) = e["projekt"].as_str().filter(|p| name_taugt(p)) else {
            return;
        };
        match art {
            "projektGeschrieben" => {
                let revision = e["revision"].as_str().unwrap_or_default().to_string();
                self.frage(projekt, Some((revision, e["sessionId"].as_u64())));
            }
            "seqZeitlinie" if e["adresse"].as_u64() == Some(STUDIO) => {
                let neu = {
                    let mut buch = schloss(&self.buch);
                    buch.klang_merken(Klang {
                        zeit_ms: self.jetzt(),
                        projekt: projekt.to_string(),
                        muster: e["muster"].as_str().map(str::to_string),
                        spielt: e["spielend"] == true,
                    });
                    buch.stueck(projekt).is_err()
                };
                if neu {
                    self.frage(projekt, None);
                }
            }
            _ => {}
        }
    }

    /// Der Draht steht (wieder): Was tragen die bekannten Stücke jetzt?
    pub fn verbunden(&self) {
        let bekannt: Vec<String> = schloss(&self.buch).stuecke.keys().cloned().collect();
        for projekt in bekannt {
            self.frage(&projekt, None);
        }
    }

    pub fn getrennt(&self) {
        let jetzt = self.jetzt();
        for s in schloss(&self.buch).stuecke.values_mut() {
            s.fort_seit.get_or_insert(jetzt);
        }
    }
}

/// Der Faden: fragt je Schwung einmal nach jedem Stück, das darin vorkommt.
fn frage_nach(motor: &dyn Motor, buch: &Mutex<Buch>, fragen: &Receiver<Frage>) {
    while let Ok(erste) = fragen.recv() {
        std::thread::sleep(SAMMELN);
        let mut offen: Vec<Frage> = std::iter::once(erste).chain(fragen.try_iter()).collect();
        while let Some(letzte) = offen.last().cloned() {
            let (dieses, rest): (Vec<Frage>, Vec<Frage>) =
                offen.into_iter().partition(|f| f.projekt == letzte.projekt);
            offen = rest;
            let mut pfad = format!(
                "/projekt?name={}&format=bearbeitung",
                url_kodieren(&letzte.projekt)
            );
            // Der Name des Schritts steht im Verlauf dessen, der ihn getan hat. Gelesen wird er nur.
            if let Some((_, Some(sitzung))) = &letzte.schreiben {
                pfad.push_str(&format!("&sitzung={sitzung}"));
            }
            let Some(a) = motor.hole(&pfad).ok().and_then(auskunft) else {
                continue;
            };
            schloss(buch).trage_ein(&letzte.projekt, &dieses, &a);
        }
    }
}

fn auskunft(antwort: crate::http::Antwort) -> Option<Auskunft> {
    let w = antwort.wert();
    let text = |feld: &str| w[feld].as_str().map(str::to_string);
    Some(Auskunft {
        nummer: antwort.nummer.filter(|_| antwort.status == 200)?,
        revision: text("revision")?,
        marke: text("marke"),
        marke_vor: text("markeVor"),
        wiederholen: w["wiederholen"].as_u64().unwrap_or(0),
    })
}

/// Die beiden Felder, die einen Moment nennen, für `rueckgaengig` und `ueberschreiben`.
pub(crate) fn felder() -> Value {
    json!({
        "vorS": {
            "type": "number", "exclusiveMinimum": 0, "maximum": VOR_S_MAX,
            "description": "Statt eines Schritts: der ganze Stand von vor so vielen Sekunden, samt dem Muster, das da klang."
        },
        "nummer": {
            "type": "integer", "minimum": 0,
            "description": "Statt vorS: der Stand mit dieser Nummer, aus momente von sequenzer_projekt mit aktion verlauf."
        }
    })
}

/// Hängt `momentHolen` an `ueberschreiben`.
pub(crate) fn ergaenze_schutz(name: &str, eintrag: &mut Value) {
    if name != "ueberschreiben" {
        return;
    }
    let schema = &mut eintrag["inputSchema"]["properties"];
    if let Some(aktionen) = schema["aktion"]["enum"].as_array_mut() {
        aktionen.push(json!("momentHolen"));
    }
    for (feld, wert) in felder().as_object().into_iter().flatten() {
        schema[feld] = wert.clone();
        let text = wert["description"].as_str().unwrap_or_default();
        schema[feld]["description"] = json!(format!("momentHolen: {text}"));
    }
}

impl Dienst {
    /// Die bekannten Stände eines Stücks, das Jüngste zuerst.
    pub(crate) fn momente(&self, projekt: &str, max: usize) -> Vec<Value> {
        self.leitung.gedaechtnis().map_or_else(Vec::new, |g| {
            let jetzt = g.jetzt();
            schloss(&g.buch).liste(projekt, max, jetzt)
        })
    }

    /// Holt den Stand von vor `vorS` Sekunden oder mit dieser `nummer` ganz zurück, in einem Schritt dieser Sitzung.
    pub(crate) fn moment_holen(&self, args: &Value, gefragt: bool) -> Value {
        let projekt = text_von(args, "projekt").unwrap_or_default();
        let absage = |satz: &str, status: &str, mehr: Value| {
            werkzeug_fehler(satz, self.mit_kopf(&projekt, None, status, mehr))
        };
        if !name_taugt(&projekt) {
            return absage(
                "Ein Moment braucht projekt: das Stück.",
                "unvollstaendig",
                json!({}),
            );
        }
        let vor_ms = match args.get("vorS").filter(|v| !v.is_null()) {
            None => None,
            Some(v) => match v.as_f64().filter(|s| *s > 0.0 && *s <= VOR_S_MAX) {
                Some(s) => Some((s * 1000.0) as u64),
                None => {
                    return absage(
                        "vorS liegt über 0 und höchstens bei 36000.",
                        "ungueltig",
                        json!({}),
                    );
                }
            },
        };
        let nummer = zahl_von(args, "nummer").and_then(|n| u64::try_from(n).ok());
        if vor_ms.is_some() == nummer.is_some() {
            return absage(
                "Ein Moment braucht vorS oder nummer, genau eines.",
                "unvollstaendig",
                json!({}),
            );
        }
        let Some(g) = self.leitung.gedaechtnis() else {
            return absage(
                "Dieser Draht führt kein Gedächtnis.",
                "unbekannt",
                json!({}),
            );
        };
        // Der Augenblick des Rufs zählt, auch wenn das Buch gleich noch eine Antwort abwartet.
        let jetzt = g.jetzt();
        let (moment, mut revision) = match self.moment_suchen(&g, &projekt, vor_ms, nummer, jetzt) {
            Ok(beides) => beides,
            Err(fehler) => return fehler,
        };
        let danach: Vec<Value> = moment
            .danach
            .iter()
            .rev()
            .take(12)
            .map(|x| zeile(x, jetzt))
            .collect();
        if moment.danach.is_empty() {
            return self.werkzeug_ok(
                &projekt,
                Some(&revision),
                "nichts",
                json!({
                    "muster": moment.klang,
                    "satz": "Seit diesem Moment hat niemand etwas geändert; geschrieben wurde nichts. Klang da ein anderes \
                             Muster (muster), wählt es sequenzer_projekt mit aktivieren. Was nur live gestellt ist \
                             (sequenzer_klang), steht in keiner Datei: Den gespeicherten Klang lädt aktivierenMitKlang.",
                }),
            );
        }
        let fremd = moment.danach.iter().filter(|x| x.wer != Wer::Du).count();
        if fremd > 0 && !gefragt {
            let was = match fremd {
                1 => "kam eine Änderung nicht von dir. Sie ginge".to_string(),
                n => format!("kamen {n} Änderungen nicht von dir. Sie gingen"),
            };
            return absage(
                &format!(
                    "Seit diesem Moment {was} mit zurück; ueberschreiben mit aktion momentHolen fragt den Menschen."
                ),
                "mensch_dazwischen",
                json!({ "nummer": moment.nummer, "danach": danach }),
            );
        }
        let mut tat = json!({
            "tat": "standHolen", "nummer": moment.nummer, "vorMs": moment.vor_ms,
        });
        if let Some(klang) = &moment.klang {
            tat["kette"] = json!(klang.is_none());
            if let Some(muster) = klang {
                tat["muster"] = json!(muster);
            }
            if let Some(neu) = self.klingendes_sichern(&projekt, &revision) {
                revision = neu;
            }
        }
        let antwort = match self
            .motor
            .setze(&self.moment_pfad(&projekt, &revision), &tat.to_string())
        {
            Ok(antwort) => antwort,
            Err(fehler) => return self.motor_fehler(&projekt, &fehler),
        };
        let w = antwort.wert();
        match antwort.status {
            200 => self.werkzeug_ok(
                w["projekt"].as_str().unwrap_or(&projekt),
                w["revision"].as_str(),
                "geholt",
                json!({
                    "schritt": w["schritt"],
                    "vorS": runde(moment.vor_ms as f64 / 1000.0, 1),
                    "muster": tat["muster"],
                    "zurueckgerechnet": w["schritte"],
                    "danach": danach,
                    "satz": "Das Stück steht wieder wie in diesem Moment und läuft weiter. rueckgaengig ohne vorS führt \
                             zurück ins Jetzt von eben.",
                }),
            ),
            409 => absage(
                "Am Stück wurde eben gearbeitet; geschrieben wurde nichts. Noch einmal holt den Moment.",
                "konflikt",
                json!({ "revision": w["revision"] }),
            ),
            404 => absage(&format!("Es gibt kein Projekt {projekt:?}."), "nicht_gefunden", json!({})),
            _ => {
                let satz = w["message"].as_str().or(w.as_str()).unwrap_or("Die Engine lehnt ab.");
                absage(&bereinige(satz, 300), "abgelehnt", json!({ "nummer": moment.nummer }))
            }
        }
    }

    fn moment_pfad(&self, projekt: &str, revision: &str) -> String {
        format!(
            "/projekt?name={}&format=bearbeitung&erwartet={}&sitzung={}",
            url_kodieren(projekt),
            url_kodieren(revision),
            self.sitzung
        )
    }

    /// Wer nur live gewechselt hat, dessen Muster kennt die Datei nicht: Es bliebe beim Sprung stehen, und der Weg zurück fände es
    /// nicht. Zurück kommt die Revision danach.
    fn klingendes_sichern(&self, projekt: &str, revision: &str) -> Option<String> {
        let bild = self.leitung.bild().ok()?;
        let klingt = bild.zeitlinien.iter().find(|z| {
            z["adresse"].as_u64() == Some(STUDIO)
                && z["spielend"] == true
                && z["projekt"] == projekt
        })?;
        let mut tat =
            json!({ "tat": "musterWahl", "seqDeck": null, "kette": klingt["muster"].is_null() });
        if klingt["muster"].is_string() {
            tat["spielt"] = klingt["muster"].clone();
        }
        let pfad = self.moment_pfad(projekt, revision);
        let antwort = self.motor.setze(&pfad, &tat.to_string()).ok()?;
        let neu = antwort.wert()["revision"].as_str().map(str::to_string);
        neu.filter(|_| antwort.status == 200)
    }

    /// Der Moment und die Revision von jetzt. Beides gehört zusammen: Hat eben jemand geschrieben und das Buch weiß es noch nicht,
    /// wartet er kurz, sonst ginge dessen Arbeit ungefragt mit zurück.
    fn moment_suchen(
        &self,
        g: &Gedaechtnis,
        projekt: &str,
        vor_ms: Option<u64>,
        nummer: Option<u64>,
        jetzt: u64,
    ) -> Result<(Moment, String), Value> {
        for versuch in 0..20 {
            if versuch == 10 {
                // Ein Schreiben, das niemand gemeldet hat, etwa ein anderes Programm: selbst nachsehen.
                g.frage(projekt, None);
            }
            let revision = self.revision_holen(projekt)?;
            let gefunden = {
                let buch = schloss(&g.buch);
                let steht = buch
                    .stuecke
                    .get(projekt)
                    .is_none_or(|s| s.revision == revision);
                steht.then(|| match (vor_ms, nummer) {
                    (Some(ms), _) => buch.vor(projekt, ms, jetzt),
                    (_, n) => buch.nummer(projekt, n.unwrap_or_default(), jetzt),
                })
            };
            match gefunden {
                Some(Ok(moment)) => return Ok((moment, revision)),
                Some(Err(satz)) => {
                    let mehr = json!({ "momente": self.momente(projekt, 12) });
                    let kopf = self.mit_kopf(projekt, Some(&revision), "unbekannt", mehr);
                    return Err(werkzeug_fehler(&satz, kopf));
                }
                None => std::thread::sleep(Duration::from_millis(50)),
            }
        }
        Err(werkzeug_fehler(
            "Am Stück wird gerade gearbeitet; geschrieben wurde nichts. Noch einmal, sobald Ruhe ist.",
            self.kopf(projekt, None, "konflikt"),
        ))
    }
}

#[cfg(test)]
#[path = "momente_tests.rs"]
mod tests;
