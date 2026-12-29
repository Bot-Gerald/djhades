//! Der Drop für den Agenten: spannen, landen, abbrechen, auf Wunsch mit einem neuen Muster.
//!
//! Keiner bleibt offen. Jeder Druck trägt seine Dauer, und nach ihr landet die Engine ihn selbst. Reißt die Verbindung, löst sie
//! ihn.
//!
//! Mit einem Muster fallen beide auf dieselbe Eins, auf dem Weg des Studios: Kurz davor wird das Muster auf die nächste Eins
//! bestellt, die Engine sagt, wann es einsetzt, und erst dann landet der Drop.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

use serde_json::{Value, json};

use crate::live::{Antwort, sende_robust};
use crate::ws::{Bild, Leitung};
use crate::zaehlung::PLATZ;
use crate::zustand::{bereinige, runde};
use crate::{Dienst, Jobstand, Jobtafel, schloss, werkzeug_fehler};

/// Ein Takt in Schlägen. Die Engine zählt den Drop ab dem Anfang seiner vier Takte: Ein Vielfaches von vier ist eine Eins.
const TAKT: f64 = 4.0;
const FRIST: f64 = 1.0 / 16.0;
/// So viele Schläge vor der Eins wird bestellt: Das Muster will übersetzt sein und liegt rund 85 ms voraus im Plan, und der letzte
/// Schlag ist schon still.
const VORLAUF: f64 = 2.0;
/// So viele Schläge länger hält die Engine ihn, als der Job braucht.
const RESERVE: f64 = 8.0;
/// So lange darf der eigene Druck brauchen, bis der Bericht ihn zeigt.
const SICHTBAR: Duration = Duration::from_millis(1500);
/// So oft sieht der Job nach.
const BLICK: Duration = Duration::from_millis(25);
/// Die Adresse des Studios unter den Zeitlinien.
const STUDIO: u64 = 255;
/// `dannMuster`: das nächste im Stück, in dem etwas steht.
const NAECHSTES: [&str; 2] = ["naechstes", "nächstes"];

/// Der Drop, der gerade als Job läuft.
pub(crate) struct DropLauf {
    job: String,
    /// `landen` von außen: nicht warten, bis die gewünschten Schläge um sind.
    jetzt: Arc<AtomicBool>,
}

/// Die erste Eins, die mindestens `frueh` Schläge nach `lage` kommt.
fn eins_nach(lage: f64, frueh: f64) -> f64 {
    ((lage + frueh) / TAKT - 1e-6).ceil() * TAKT
}

/// Wo ein Drop steht, auf jetzt gerechnet.
#[derive(Clone, Copy, Debug, PartialEq)]
struct Stand {
    schlaege: f64,
    schlag_s: f64,
    eins_s: Option<f64>,
}

impl Stand {
    fn aus(bild: &Bild, ort: &str) -> Option<Self> {
        let d = bild.status.pointer(&format!("/griffe/{ort}Drop"))?;
        let alter = bild.alter.as_secs_f64();
        let schlag_s = d["schlagS"].as_f64().filter(|s| *s > 0.0)?;
        Some(Self {
            schlaege: d["schlaege"].as_f64()? + alter / schlag_s,
            schlag_s,
            eins_s: d["einsS"].as_f64().map(|s| (s - alter).max(0.0)),
        })
    }

    /// Sekunden bis zur ersten Eins, die mindestens `frueh` Schläge entfernt ist.
    fn bis_eins_s(self, frueh: f64) -> f64 {
        (eins_nach(self.schlaege, frueh) - self.schlaege) * self.schlag_s
    }
}

/// Ob dort schon ein Drop steht, gleich wer ihn hält.
fn steht(bild: &Bild, ort: &str) -> bool {
    let namen = bild.status.pointer(&format!("/griffe/{ort}"));
    namen
        .and_then(Value::as_array)
        .is_some_and(|n| n.contains(&json!("drop")))
}

/// Was der Zustand über gehaltene Griffe sagt; `None`, solange niemand einen hält.
pub(crate) fn griffe_bild(bild: &Bild) -> Option<Value> {
    let mut aus = json!({});
    for ort in ["studio", "pult"] {
        let namen = bild.status.pointer(&format!("/griffe/{ort}"));
        let Some(namen) = namen.and_then(Value::as_array).filter(|n| !n.is_empty()) else {
            continue;
        };
        aus[ort] = json!(namen);
        if let Some(s) = Stand::aus(bild, ort) {
            aus[format!("{ort}Drop")] = match s.eins_s {
                Some(rest) => json!({ "lage": "landet", "einschlagInS": runde(rest, 2) }),
                None => json!({ "lage": "spannt", "schlaege": runde(s.schlaege, 1) }),
            };
        }
    }
    aus.as_object()
        .is_some_and(|o| !o.is_empty())
        .then_some(aus)
}

/// Die Zeitlinie des Studios, wenn sie an ein Stück gebunden ist.
fn zeitlinie(bild: &Bild) -> Option<&Value> {
    let studio = |z: &&Value| z["adresse"].as_u64() == Some(STUDIO) && z["aktiv"] == true;
    bild.zeitlinien.iter().find(studio)
}

fn studio_klingt(bild: &Bild) -> bool {
    bild.status["sequenzer"]["laeuft"] == true
        || crate::auge::studio_global_laeuft(bild)
        || zeitlinie(bild).is_some_and(|z| z["spielend"] == true)
}

/// Wo nichts klingt, klingt auch der Drop nicht. Durch den Griff des Pults geht alles, durch den des Studios nur das Studio.
fn klingt_etwas(bild: &Bild, ort: &str) -> bool {
    let laeuft = |d: &Value| d["laeuft"] == true || d["sequenzer"]["laeuft"] == true;
    studio_klingt(bild)
        || (ort == "pult"
            && bild.status["decks"]
                .as_array()
                .is_some_and(|decks| decks.iter().any(laeuft)))
}

/// Ein Muster des Stücks, das gerade klingt.
struct Muster {
    projekt: String,
    id: String,
    name: String,
    /// Gezählt wie im Studio, ab 1.
    platz: usize,
}

/// Spielt ein Muster (`None`: die Kette), wie der Druck auf seine Kachel: ab der nächsten Eins oder, ohne sie, gleich an derselben
/// Stelle; was noch wartet, fällt dann weg. Zurück kommen die Schläge, bis es einsetzt; 0: Es klingt schon.
fn spiele(
    leitung: &dyn Leitung,
    projekt: &str,
    muster: Option<&str>,
    auf_der_eins: bool,
) -> Result<f64, String> {
    let mut felder = json!({
        "projekt": projekt, "abTakt": 0.0, "klangLaden": false, "spielen": true,
        "kette": muster.is_none(), "nahtlos": true, "folgen": true,
    });
    if let Some(muster) = muster {
        felder["muster"] = json!(muster);
    }
    if auf_der_eins {
        felder["wechselTakte"] = json!(1);
    }
    let antwort = sende_robust(
        leitung,
        "seqZeitlinieAktivieren",
        felder,
        &["seqZeitlinie", "error"],
        Duration::from_secs(10),
        true,
    );
    match antwort {
        Ok(Antwort::Ok(a)) if a["wartet"] == true => {
            Ok(a["restTakte"].as_f64().unwrap_or(0.0) * TAKT)
        }
        Ok(Antwort::Ok(_)) => Ok(0.0),
        Ok(Antwort::Absage { satz, .. }) => Err(satz),
        Err(fehler) => Err(fehler.satz()),
    }
}

/// `griffLoesen` für den Drop: landen oder, ohne Stille und ohne Einschlag, abbrechen.
fn lass_los(leitung: &dyn Leitung, ort: &str, landen: bool) -> Result<(), String> {
    let mut felder = json!({ "ort": ort, "griff": "drop" });
    if landen {
        felder["landen"] = json!(true);
    }
    let frist = Duration::from_secs(5);
    match sende_robust(
        leitung,
        "griffLoesen",
        felder,
        &["ok", "error"],
        frist,
        true,
    ) {
        Ok(Antwort::Ok(_)) => Ok(()),
        Ok(Antwort::Absage { satz, .. }) => Err(satz),
        Err(fehler) => Err(fehler.satz()),
    }
}

/// Landet den Drop, mit einem Muster auf der Eins, auf der es einsetzt. Die Antwort nennt das Muster und `einschlagInS`.
fn lande(leitung: &dyn Leitung, ort: &str, muster: Option<&Muster>) -> Result<Value, String> {
    let mut aus = json!({ "gelandet": true });
    if let Some(m) = muster {
        match spiele(leitung, &m.projekt, Some(&m.id), true) {
            Ok(rest) => {
                aus["muster"] =
                    json!({ "platz": m.platz, "name": bereinige(&m.name, 48), "muster": m.id });
                let stand = leitung.bild().ok().and_then(|b| Stand::aus(&b, ort));
                if let Some(s) = stand
                    && rest * s.schlag_s > s.bis_eins_s(FRIST) + 2.0 * s.schlag_s
                {
                    let vorbei = (s.bis_eins_s(FRIST) + 0.02).clamp(0.0, 5.0);
                    std::thread::sleep(Duration::from_secs_f64(vorbei));
                }
            }
            // Es landet trotzdem, mit dem Muster, das klingt.
            Err(satz) => aus["musterBlieb"] = json!(satz),
        }
    }
    lass_los(leitung, ort, true)?;
    let landet = |b: &Bild| Stand::aus(b, ort).is_none_or(|s| s.eins_s.is_some());
    let bild = leitung.warte(&landet, Duration::from_millis(600)).ok();
    if let Some(rest) = bild
        .and_then(|b| Stand::aus(&b, ort))
        .and_then(|s| s.eins_s)
    {
        aus["einschlagInS"] = json!(runde(rest, 2));
    }
    Ok(aus)
}

enum Ende {
    Gelandet(Value),
    /// Er ist fort, ohne dass dieser Job ihn gelandet hat.
    Fort(&'static str),
    Gescheitert(String),
}

/// Der Drop mit Muster in seinem Faden.
struct Lauf {
    leitung: Arc<dyn Leitung>,
    tafel: Jobtafel,
    job: String,
    neu: Muster,
    alt: Option<String>,
    /// Die Schläge zählen ab hier, wie in der Antwort an den Agenten.
    gedrueckt: Instant,
    schlaege: f64,
    abbruch: Arc<AtomicBool>,
    jetzt: Arc<AtomicBool>,
}

impl Lauf {
    fn abgebrochen(&self) -> bool {
        self.abbruch.load(Ordering::SeqCst)
    }

    /// Sofort zurück zur Musik. War das Muster schon bestellt, geht auch die Bestellung zurück.
    fn brich_ab(&self, bestellt: bool) -> Ende {
        if let Err(satz) = lass_los(self.leitung.as_ref(), "studio", false) {
            return Ende::Gescheitert(satz);
        }
        if bestellt {
            let leitung = self.leitung.as_ref();
            let _ = spiele(leitung, &self.neu.projekt, self.alt.as_deref(), false);
        }
        Ende::Fort("auf Anforderung abgebrochen, ohne Stille und ohne Einschlag")
    }

    fn halte(&self) -> Ende {
        let leitung = self.leitung.as_ref();
        let mut ziel = None;
        loop {
            if self.abgebrochen() {
                return self.brich_ab(false);
            }
            let bild = match leitung.bild() {
                Ok(bild) => bild,
                Err(fehler) => return Ende::Gescheitert(fehler.satz()),
            };
            match Stand::aus(&bild, "studio") {
                Some(s) if s.eins_s.is_some() => {
                    return Ende::Fort(
                        "Jemand anders hat ihn schon landen lassen; das Muster blieb",
                    );
                }
                Some(s) => {
                    let ziel = *ziel.get_or_insert_with(|| {
                        let seither = self.gedrueckt.elapsed().as_secs_f64() / s.schlag_s;
                        eins_nach(s.schlaege - seither, self.schlaege)
                    });
                    if self.jetzt.load(Ordering::SeqCst) || s.schlaege >= ziel - VORLAUF {
                        break;
                    }
                    self.melde(ziel, s);
                }
                None if ziel.is_some() || self.gedrueckt.elapsed() > SICHTBAR => {
                    return Ende::Fort("Er ist fort: Jemand hat ihn gelöst, oder das Stück steht");
                }
                None => {}
            }
            std::thread::sleep(BLICK);
        }
        let mut aus = match lande(leitung, "studio", Some(&self.neu)) {
            Ok(aus) => aus,
            Err(satz) => return Ende::Gescheitert(satz),
        };
        let rest = aus["einschlagInS"].as_f64().unwrap_or(0.0);
        let eins = Instant::now() + Duration::from_secs_f64(rest.clamp(0.0, 10.0));
        while Instant::now() < eins {
            if self.abgebrochen() {
                return self.brich_ab(true);
            }
            std::thread::sleep(BLICK);
        }
        // Wer das Ergebnis liest, hat den Einschlag schon gehört.
        if let Some(o) = aus.as_object_mut() {
            o.remove("einschlagInS");
        }
        Ende::Gelandet(aus)
    }

    fn melde(&self, ziel: f64, s: Stand) {
        if let Some(stand) = schloss(&self.tafel).get_mut(&self.job)
            && stand.status == "laeuft"
        {
            let rest = (ziel - s.schlaege).max(0.0);
            stand.fortschritt = Some(runde(
                (1.0 - rest / self.schlaege.max(1.0)).clamp(0.0, 1.0),
                2,
            ));
            stand.zwischen = Some(json!({
                "lage": "spannt", "einschlagInS": runde(rest * s.schlag_s, 1)
            }));
        }
    }

    fn fahre(self) {
        let ende = self.halte();
        let mut tafel = schloss(&self.tafel);
        let Some(stand) = tafel.get_mut(&self.job).filter(|s| s.status == "laeuft") else {
            return;
        };
        stand.zwischen = None;
        match ende {
            Ende::Gelandet(aus) => {
                stand.status = "fertig";
                stand.fortschritt = Some(1.0);
                stand.ergebnis = Some(aus);
            }
            Ende::Fort(grund) => {
                stand.status = "abgebrochen";
                stand.grund = Some(grund.to_string());
            }
            Ende::Gescheitert(satz) => {
                stand.status = "gescheitert";
                stand.grund = Some(satz);
            }
        }
    }
}

impl Dienst {
    /// Die Kennung des Drops, der gerade als Job läuft.
    fn drop_job(&self) -> Option<String> {
        let job = schloss(&self.drop_lauf).as_ref().map(|d| d.job.clone())?;
        let laeuft = schloss(&self.jobs)
            .get(&job)
            .is_some_and(|s| s.status == "laeuft");
        laeuft.then_some(job)
    }

    /// `dannMuster`: eine Nummer wie im Studio, ein Name, eine Kennung oder `naechstes`, im Stück, das gerade klingt. Dazu die Kennung
    /// des Musters, das jetzt klingt; `None`: die Kette.
    fn drop_muster(&self, bild: &Bild, wunsch: &Value) -> Result<(Muster, Option<String>), Value> {
        let klingt = zeitlinie(bild).filter(|_| studio_klingt(bild));
        let Some((klingt, projekt)) = klingt.and_then(|z| Some((z, z["projekt"].as_str()?))) else {
            return Err(self.live_fehler(
                "Im Studio klingt gerade kein gespeichertes Stück, also gibt es kein Muster zum Wechseln. \
                 sequenzer_projekt mit aktivieren und starten spielt eines.",
                "laeuft_nicht",
            ));
        };
        let (dokument, _) = self.kanonisch(projekt)?;
        let leer = Vec::new();
        let ids: Vec<&str> = dokument
            .pointer("/globalSequencer/state/patternIds")
            .and_then(Value::as_array)
            .unwrap_or(&leer)
            .iter()
            .filter_map(Value::as_str)
            .collect();
        let muster = dokument["patterns"].as_array().unwrap_or(&leer);
        let feld = |id: &str, name: &str| {
            muster
                .iter()
                .find(|m| m["id"].as_str() == Some(id))
                .map_or(Value::Null, |m| m[name].clone())
        };
        let name = |id: &str| feld(id, "name").as_str().unwrap_or_default().to_string();
        let alt = klingt["muster"].as_str();
        let hier = alt.and_then(|m| ids.iter().position(|id| *id == m));
        let platz = match wunsch {
            Value::Number(_) => match PLATZ.index_aus(wunsch, "dannMuster") {
                Ok(i) => Some(i).filter(|i| *i < ids.len()),
                Err(satz) => return Err(self.live_fehler(&satz, "ungueltig")),
            },
            Value::String(w) if NAECHSTES.contains(&w.trim()) => {
                let ab = hier.map_or(0, |i| i + 1);
                (0..ids.len()).map(|k| (ab + k) % ids.len()).find(|i| {
                    let noten = feld(ids[*i], "notes");
                    Some(*i) != hier && noten.as_array().is_some_and(|n| !n.is_empty())
                })
            }
            Value::String(w) => {
                let gesucht = w.trim().to_lowercase();
                ids.iter()
                    .position(|id| *id == w.trim() || name(id).to_lowercase() == gesucht)
            }
            _ => None,
        };
        let Some(platz) = platz else {
            let namen: Vec<String> = (0..ids.len())
                .map(|i| format!("{} {:?}", PLATZ.nummer(i), bereinige(&name(ids[i]), 32)))
                .collect();
            return Err(self.live_fehler(
                &format!(
                    "Dieses Muster gibt es in {projekt:?} nicht. Da sind: {}; naechstes nimmt das nächste mit Noten.",
                    namen.join(", ")
                ),
                "nicht_gefunden",
            ));
        };
        let neu = Muster {
            projekt: projekt.to_string(),
            id: ids[platz].to_string(),
            name: name(ids[platz]),
            platz: PLATZ.nummer(platz),
        };
        Ok((neu, alt.map(str::to_string)))
    }

    /// Spannt den Drop. Ohne Muster landet ihn die Engine nach `schlaege` selbst, mit einem der Job.
    pub(crate) fn drop_halten(
        &self,
        ort: &str,
        staerke: f64,
        schlaege: f64,
        dann: Option<&Value>,
    ) -> Value {
        let bild = match self.leitung_bild() {
            Ok(bild) => bild,
            Err(fehler) => return fehler,
        };
        if !klingt_etwas(&bild, ort) {
            return self.live_fehler(
                "Es läuft gerade nichts, also gibt es nichts zu spannen. Gehalten wurde nichts.",
                "laeuft_nicht",
            );
        }
        // Ein zweiter Druck nähme einem landenden Drop das Landen, und seine Dauer gälte nicht: Er bliebe offen.
        let job = self.drop_job().filter(|_| ort == "studio");
        if job.is_some() || steht(&bild, ort) {
            return werkzeug_fehler(
                "Hier steht schon ein Drop: landen lässt ihn auf der nächsten Eins einschlagen, loesen bricht ihn ab. Gehalten \
                 wurde nichts.",
                self.mit_kopf("", None, "laeuft_schon", json!({ "jobId": job })),
            );
        }
        let muster = match dann.map(|w| self.drop_muster(&bild, w)).transpose() {
            Ok(muster) => muster,
            Err(fehler) => return fehler,
        };
        let haelt = schlaege + if muster.is_some() { RESERVE } else { 0.0 };
        let befehl = json!({
            "ort": ort, "griff": "drop", "an": true, "staerke": staerke, "muster": 1,
            "start": "sofort", "schlaege": haelt,
        });
        let gedrueckt = Instant::now();
        if let Err(fehler) = self.beat_sende("griffHalten", befehl) {
            return fehler;
        }
        let mut aus = json!({
            "griff": "drop", "ort": ort, "staerke": staerke, "schlaege": schlaege,
            "satz": "Er landet von selbst auf der Eins nach diesen Schlägen: ein Schlag Stille, dann der Einschlag.",
        });
        let da = |b: &Bild| Stand::aus(b, ort).is_some();
        let bild = self.leitung.warte(&da, Duration::from_millis(500)).ok();
        if let Some(s) = bild.and_then(|b| Stand::aus(&b, ort)) {
            // Ohne Muster zählt die Engine erst die Schläge ab und sucht dann die Eins.
            let danach = if muster.is_some() { 0.0 } else { FRIST };
            let frueh = schlaege - gedrueckt.elapsed().as_secs_f64() / s.schlag_s + danach;
            aus["einschlagInS"] = json!(runde(s.bis_eins_s(frueh), 1));
        }
        let Some((neu, alt)) = muster else {
            return self.werkzeug_ok("", None, "spannt", aus);
        };
        aus["dannMuster"] = json!({ "platz": neu.platz, "name": bereinige(&neu.name, 48) });
        let job = format!("job-{}", self.naechste_nummer());
        let mut stand = Jobstand::neu("drop", &format!("Drop in Muster {}", neu.platz));
        stand.fortschritt = Some(0.0);
        let (abbruch, jetzt) = (Arc::new(AtomicBool::new(false)), Arc::default());
        schloss(&self.jobs).insert(job.clone(), stand);
        schloss(&self.laufend).insert(job.clone(), Arc::clone(&abbruch));
        *schloss(&self.drop_lauf) = Some(DropLauf {
            job: job.clone(),
            jetzt: Arc::clone(&jetzt),
        });
        let lauf = Lauf {
            leitung: Arc::clone(&self.leitung),
            tafel: Arc::clone(&self.jobs),
            job: job.clone(),
            neu,
            alt,
            gedrueckt,
            schlaege,
            abbruch,
            jetzt,
        };
        let laufend = Arc::clone(&self.laufend);
        let kennung = job.clone();
        let faden = std::thread::Builder::new()
            .name(job.clone())
            .spawn(move || {
                lauf.fahre();
                schloss(&laufend).remove(&kennung);
            });
        if let Err(grund) = faden {
            schloss(&self.jobs).remove(&job);
            schloss(&self.laufend).remove(&job);
            let _ = lass_los(self.leitung.as_ref(), ort, false);
            return self.live_fehler(
                &format!("Der Adapter konnte keinen Arbeitsfaden starten: {grund}. Der Drop ist wieder los."),
                "gescheitert",
            );
        }
        aus["jobId"] = json!(job);
        self.werkzeug_ok("", None, "spannt", aus)
    }

    /// Der gehaltene Drop schlägt auf der nächsten Eins ein, auf Wunsch mit einem Muster.
    pub(crate) fn drop_landen(&self, ort: &str, dann: Option<&Value>) -> Value {
        let bild = match self.leitung_bild() {
            Ok(bild) => bild,
            Err(fehler) => return fehler,
        };
        let Some(stand) = Stand::aus(&bild, ort) else {
            return self.live_fehler(
                "Es hält gerade niemand einen Drop. Gesendet wurde nichts.",
                "kein_drop",
            );
        };
        if let Some(rest) = stand.eins_s {
            let aus = json!({ "gelandet": true, "einschlagInS": runde(rest, 2) });
            return self.werkzeug_ok("", None, "landet", aus);
        }
        if ort == "studio"
            && let Some(job) = self.drop_job()
        {
            if dann.is_some() {
                return self.live_fehler(
                    &format!("Dieser Drop bringt sein Muster schon mit ({job}); landen geht ohne dannMuster."),
                    "laeuft_schon",
                );
            }
            if let Some(lauf) = schloss(&self.drop_lauf).as_ref() {
                lauf.jetzt.store(true, Ordering::SeqCst);
            }
            let landet = |b: &Bild| Stand::aus(b, ort).is_none_or(|s| s.eins_s.is_some());
            let bild = self.leitung.warte(&landet, Duration::from_secs(4)).ok();
            let rest = bild
                .and_then(|b| Stand::aus(&b, ort))
                .and_then(|s| s.eins_s)
                .map(|s| runde(s, 2));
            let aus = json!({ "gelandet": true, "jobId": job, "einschlagInS": rest });
            return self.werkzeug_ok("", None, "landet", aus);
        }
        let muster = match dann.map(|w| self.drop_muster(&bild, w)).transpose() {
            Ok(muster) => muster.map(|(neu, _)| neu),
            Err(fehler) => return fehler,
        };
        match lande(self.leitung.as_ref(), ort, muster.as_ref()) {
            Ok(aus) => self.werkzeug_ok("", None, "landet", aus),
            Err(satz) => self.live_fehler(&satz, "abgelehnt"),
        }
    }

    /// Vor dem Lösen am Studio: Läuft dort ein Drop als Job, endet auch er.
    pub(crate) fn drop_job_beenden(&self) {
        if let Some(job) = self.drop_job() {
            self.job_abbrechen(&json!({ "jobId": job }));
        }
    }
}

#[cfg(test)]
#[path = "griff_drop_tests.rs"]
mod tests;
