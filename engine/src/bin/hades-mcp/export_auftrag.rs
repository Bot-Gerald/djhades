//! Ein Export gehoert genau dem bestaetigten WS-Auftrag. Keine Auswahl einer neuen
//! Nummer aus der globalen Exportliste.

use crate::analyse_auftrag::Abbruchweg;
use crate::ws::{ExportBezug, Leitung};
use crate::{Jobtafel, schloss};
use serde_json::{Value, json};
use std::sync::Arc;
use std::sync::Mutex;
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::Duration;

#[derive(Default)]
struct Stand {
    bezug: Option<ExportBezug>,
    beendet: bool,
}

pub(crate) struct Exportauftrag {
    leitung: Arc<dyn Leitung>,
    art: &'static str,
    abbruch: Arc<AtomicBool>,
    tafel: Jobtafel,
    job: String,
    stand: Mutex<Stand>,
}

impl Exportauftrag {
    pub(crate) fn neu(
        leitung: Arc<dyn Leitung>,
        art: &'static str,
        abbruch: Arc<AtomicBool>,
        tafel: Jobtafel,
        job: &str,
    ) -> Arc<Self> {
        Arc::new(Self {
            leitung,
            art,
            abbruch,
            tafel,
            job: job.into(),
            stand: Mutex::new(Stand::default()),
        })
    }

    pub(crate) fn gestartet(&self, bezug: ExportBezug) {
        if bezug.export_id == 0 || bezug.art != self.art {
            return;
        }
        {
            let mut stand = schloss(&self.stand);
            if stand.beendet || stand.bezug.as_ref().is_some_and(|alt| alt != &bezug) {
                return;
            }
            stand.bezug = Some(bezug.clone());
        }
        if let Some(job) = schloss(&self.tafel).get_mut(&self.job) {
            let zwischen = job.zwischen.get_or_insert_with(|| json!({}));
            zwischen["exportId"] = json!(bezug.export_id);
            zwischen["sitzung"] = json!(bezug.sitzung);
            zwischen["auftrag"] = json!(bezug.auftrag);
            zwischen["verbindung"] = json!(bezug.verbindung);
        }
        // Cancel kann vor ExportGestartet eingetroffen sein. Erst jetzt ist
        // eine Nummer belegt; nur diese wird nachtraeglich abgebrochen.
        if self.abbruch.load(Ordering::SeqCst) {
            let _ = self.abbrechen();
        }
    }

    pub(crate) fn beendet(&self) {
        schloss(&self.stand).beendet = true;
    }

    pub(crate) fn antwort_ende(&self, drahtfehler: bool) {
        // Eine Antwortfrist kann enden, waehrend der eigene Engineexport weiterrechnet.
        // Bei bestaetigter Kennung wird er noch abgebrochen.
        let kennt_export = schloss(&self.stand).bezug.is_some();
        if drahtfehler && kennt_export {
            let _ = self.abbrechen();
        }
        self.beendet();
    }

    pub(crate) fn export_id(&self) -> Option<u64> {
        schloss(&self.stand).bezug.as_ref().map(|b| b.export_id)
    }

    pub(crate) fn fortschritt(&self) -> Option<f64> {
        let bezug = schloss(&self.stand).bezug.clone()?;
        let bild = self.leitung.bild().ok()?;
        if bild.verbindung != bezug.verbindung || bild.hello.sitzung != bezug.sitzung {
            return None;
        }
        bild.status
            .get("exporte")?
            .as_array()?
            .iter()
            .find(|e| {
                e.get("exportId").and_then(Value::as_u64) == Some(bezug.export_id)
                    && e.get("sitzung").and_then(Value::as_u64) == Some(u64::from(bezug.sitzung))
                    && e.get("auftrag").and_then(Value::as_u64) == Some(u64::from(bezug.auftrag))
                    && e.get("art").and_then(Value::as_str) == Some(bezug.art.as_str())
            })?
            .get("anteil")?
            .as_f64()
            .filter(|a| a.is_finite())
    }

    fn melde(&self, ergebnis: &Result<Value, String>) {
        if let Some(job) = schloss(&self.tafel).get_mut(&self.job) {
            let zwischen = job.zwischen.get_or_insert_with(|| json!({}));
            if zwischen
                .pointer("/engineAbbruch/angenommen")
                .and_then(Value::as_bool)
                == Some(true)
                && !ergebnis
                    .as_ref()
                    .is_ok_and(|v| v.get("angenommen").and_then(Value::as_bool) == Some(true))
            {
                return;
            }
            zwischen["engineAbbruch"] = match ergebnis {
                Ok(wert) => wert.clone(),
                Err(grund) => json!({ "angenommen": false, "grund": grund }),
            };
            if let Err(grund) = ergebnis {
                job.grund = Some(format!("Engineabbruch nicht bestaetigt: {grund}"));
            }
        }
    }
}

impl Abbruchweg for Exportauftrag {
    fn abbrechen(&self) -> Result<Value, String> {
        self.abbruch.store(true, Ordering::SeqCst);
        let ergebnis = (|| {
            let bezug = {
                let stand = schloss(&self.stand);
                if stand.beendet {
                    return Ok(
                        json!({ "angenommen": false, "antwortBeendet": true, "workerBeendet": false }),
                    );
                }
                let Some(bezug) = stand.bezug.clone() else {
                    return Ok(
                        json!({ "angenommen": false, "kennungAusstehend": true, "workerBeendet": false }),
                    );
                };
                bezug
            };
            let antwort = self
                .leitung
                .export_abbrechen(&bezug, Duration::from_secs(3))
                .map_err(|e| e.satz())?;
            if antwort.get("type").and_then(Value::as_str) != Some("exportAbbruch")
                || antwort.get("exportId").and_then(Value::as_u64) != Some(bezug.export_id)
            {
                return Err("Die Engine quittiert nicht den bestaetigten eigenen Export".into());
            }
            let ergebnis = antwort
                .get("ergebnis")
                .and_then(Value::as_str)
                .unwrap_or_default();
            if !matches!(ergebnis, "angenommen" | "beendet") {
                return Err(format!("Exportabbruch nicht bestaetigt: {ergebnis}"));
            }
            Ok(
                json!({ "exportId": bezug.export_id, "angenommen": ergebnis == "angenommen", "ergebnis": ergebnis, "workerBeendet": ergebnis == "beendet" }),
            )
        })();
        self.melde(&ergebnis);
        ergebnis
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::Jobstand;
    use crate::testhilfe::{Puppenleitung, bild_mit};
    use std::collections::HashMap;

    fn aufbau() -> (Arc<Exportauftrag>, Arc<Puppenleitung>, Jobtafel) {
        let leitung = Arc::new(Puppenleitung::neu(bild_mit(2)));
        let tafel = Arc::new(Mutex::new(HashMap::from([(
            "eigen".into(),
            Jobstand::neu("export", "eigen"),
        )])));
        let job = Exportauftrag::neu(
            leitung.clone(),
            "schnitt",
            Arc::new(AtomicBool::new(false)),
            tafel.clone(),
            "eigen",
        );
        (job, leitung, tafel)
    }

    fn eigener_bezug() -> ExportBezug {
        ExportBezug {
            export_id: 88,
            art: "schnitt".into(),
            sitzung: 7,
            auftrag: 23,
            verbindung: 1,
        }
    }

    #[test]
    fn mcp_vorgemerkter_exportcancel_nimmt_keine_fremde_nummer_aus_status() {
        let (job, leitung, tafel) = aufbau();
        leitung.aendere(|b| {
            b.status["exporte"] = json!([
                { "exportId": 42, "art": "schnitt", "sitzung": 8, "auftrag": 23, "anteil": 0.9 }
            ])
        });
        let warten = job.abbrechen().unwrap();
        assert_eq!(warten["kennungAusstehend"], true);
        assert!(
            leitung.gesendet().is_empty(),
            "globaler neuer Fremdexport ist kein Besitzbeleg"
        );
        assert!(job.fortschritt().is_none());
        job.gestartet(eigener_bezug());
        assert_eq!(
            leitung.gesendet(),
            [("exportAbbrechen".into(), json!({ "exportId": 88 }))]
        );
        assert_eq!(
            schloss(&tafel)["eigen"].zwischen.as_ref().unwrap()["engineAbbruch"]["angenommen"],
            true
        );
        job.gestartet(ExportBezug {
            export_id: 99,
            ..eigener_bezug()
        });
        assert_eq!(
            leitung.gesendet().len(),
            1,
            "zweite Startnummer ersetzt keinen bestaetigten Besitz"
        );
        assert!(
            job.fortschritt().is_none(),
            "fremder Fortschritt bleibt fremd"
        );
        leitung.aendere(|b| {
            b.status["exporte"] = json!([
                { "exportId": 88, "art": "schnitt", "sitzung": 7, "auftrag": 24, "anteil": 0.99 },
                { "exportId": 88, "art": "schnitt", "sitzung": 7, "auftrag": 23, "anteil": 0.25 }
            ])
        });
        assert_eq!(job.fortschritt(), Some(0.25));
        job.beendet();
        assert_eq!(job.abbrechen().unwrap()["antwortBeendet"], true);
        assert_eq!(leitung.gesendet().len(), 1);
    }

    #[test]
    fn mcp_exportcancel_nach_reconnect_bleibt_unsicher_und_sendet_nichts() {
        let (job, leitung, tafel) = aufbau();
        job.gestartet(eigener_bezug());
        leitung.aendere(|b| {
            b.verbindung = 2;
            b.status["exporte"] = json!([
                { "exportId": 88, "art": "schnitt", "sitzung": 7, "auftrag": 23, "anteil": 0.5 }
            ]);
        });
        assert!(job.abbrechen().is_err());
        assert!(
            leitung.gesendet().is_empty(),
            "wiedervergebene Nummer in neuer Engine bleibt unangetastet"
        );
        assert_eq!(
            schloss(&tafel)["eigen"].zwischen.as_ref().unwrap()["engineAbbruch"]["angenommen"],
            false
        );
        assert!(job.fortschritt().is_none());
    }

    #[test]
    fn mcp_exportcancel_verlangt_eine_quittung_der_richtigen_nummer() {
        let (job, leitung, _) = aufbau();
        job.gestartet(eigener_bezug());
        leitung.antwortet(
            "exportAbbrechen",
            json!({ "type": "exportAbbruch", "exportId": 42, "ergebnis": "angenommen" }),
        );
        assert!(job.abbrechen().is_err());
        leitung.antwortet(
            "exportAbbrechen",
            json!({ "type": "exportAbbruch", "exportId": 88, "ergebnis": "unbekannt" }),
        );
        assert!(job.abbrechen().is_err());
        leitung.antwortet(
            "exportAbbrechen",
            json!({ "type": "exportAbbruch", "exportId": 88, "ergebnis": "beendet" }),
        );
        let spaet = job.abbrechen().unwrap();
        assert_eq!(spaet["angenommen"], false);
        assert_eq!(
            spaet["workerBeendet"], true,
            "nur die ausdrueckliche Enginequittung belegt Ende"
        );
    }
}
