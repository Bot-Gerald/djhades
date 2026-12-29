//! Besitzschein eines MCP-Analysejobs, vor Bekanntgabe der Jobkennung.

use crate::http::{Motor, MotorErgebnis, MotorFehler, url_kodieren};
use crate::klangdaten::Rohantwort;
use serde_json::Value;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, Ordering};

pub(crate) trait Abbruchweg: Send + Sync {
    fn abbrechen(&self) -> Result<Value, String>;
}

/// Die A/B-Vorschau, die ein Schein abbrechen darf (Engine: `analyse_auftraege::analysepfad`).
pub(crate) const VORSCHAU: &str = "/exporte/vorschau";

pub(crate) struct Auftrag {
    motor: Arc<dyn Motor>,
    abfrage: String,
    beendet: AtomicBool,
}

impl Auftrag {
    pub(crate) fn anmelden(
        motor: Arc<dyn Motor>,
        aufrufer: &str,
        generation: u64,
    ) -> Result<Arc<Self>, String> {
        let abfrage = format!(
            "aufrufer={}&analyse_auftrag={generation}",
            url_kodieren(aufrufer)
        );
        let antwort = motor
            .sende_post(&format!("/analyse-auftrag?{abfrage}"))
            .map_err(|e| crate::fehler_satz(&e))?;
        if antwort.status != 200 {
            return Err(format!(
                "Analyseauftrag nicht angemeldet ({}): {}",
                antwort.status,
                antwort.text()
            ));
        }
        let wert = antwort.json();
        let schluessel = wert
            .get("analyseSchluessel")
            .and_then(Value::as_str)
            .filter(|s| s.len() == 32 && s.bytes().all(|b| b.is_ascii_hexdigit()))
            .ok_or("Die Engine bestaetigt keinen Analyseauftragsschluessel")?;
        Ok(Arc::new(Self {
            motor,
            abfrage: format!("{abfrage}&analyse_schluessel={schluessel}"),
            beendet: AtomicBool::new(false),
        }))
    }

    fn ziel(&self, pfad: &str) -> String {
        let (route, _) = pfad.split_once('?').unwrap_or((pfad, ""));
        if matches!(
            route,
            "/noten-vorschlag"
                | "/stems-trennen"
                | "/stems-instrumente"
                | "/datei-analyse"
                | "/schnitt-lautheit"
                | "/schnitt-slices"
                | "/wellenform-datei"
                | "/wellen-ausschnitt"
                | "/wellen-samples"
                | "/spektrogramm"
                | VORSCHAU
        ) {
            format!(
                "{pfad}{}{}",
                if pfad.contains('?') { '&' } else { '?' },
                self.abfrage
            )
        } else {
            pfad.to_string()
        }
    }

    pub(crate) fn beenden(&self) {
        self.beendet.store(true, Ordering::Release);
        // Nach Fehler, Erfolg und Vorab-Abbruch freigeben. Bei Drahtausfall
        // begrenzt die Engine verwaiste inaktive Scheine auf 60 Sekunden/128.
        let _ = self
            .motor
            .sende_post(&format!("/analyse-auftrag-beenden?{}", self.abfrage));
    }
}

impl Abbruchweg for Auftrag {
    fn abbrechen(&self) -> Result<Value, String> {
        if self.beendet.load(Ordering::Acquire) {
            return Ok(
                serde_json::json!({ "angenommen": false, "httpBeendet": true, "workerBeendet": false }),
            );
        }
        let antwort = self
            .motor
            .sende_post(&format!("/analyse-abbruch?{}", self.abfrage))
            .map_err(|e| crate::fehler_satz(&e))?;
        let wert = antwort.json();
        if antwort.status == 200 && wert.get("angenommen").and_then(Value::as_bool) == Some(true) {
            Ok(wert)
        } else if self.beendet.load(Ordering::Acquire) {
            Ok(
                serde_json::json!({ "angenommen": false, "httpBeendet": true, "workerBeendet": false }),
            )
        } else {
            Err(format!(
                "Engineabbruch nicht bestaetigt ({}): {}",
                antwort.status,
                antwort.text()
            ))
        }
    }
}

impl Motor for Auftrag {
    fn hole(&self, pfad: &str) -> MotorErgebnis {
        self.motor.hole(&self.ziel(pfad))
    }
    /// Geschrieben wird unter einem Schein genau eines: das A/B-Paar der Vorschau, eine
    /// Exportdatei, kein Projekt.
    fn setze(&self, pfad: &str, rumpf: &str) -> MotorErgebnis {
        if pfad.split_once('?').map_or(pfad, |(route, _)| route) == VORSCHAU {
            return self.motor.setze(&self.ziel(pfad), rumpf);
        }
        Err(MotorFehler::Weg(
            "Ein Analyseauftrag schreibt kein Projekt".into(),
        ))
    }
    fn hole_bytes(&self, pfad: &str) -> Result<Rohantwort, MotorFehler> {
        self.motor.hole_bytes(&self.ziel(pfad))
    }
    fn sende_post(&self, pfad: &str) -> Result<Rohantwort, MotorFehler> {
        self.motor.sende_post(&self.ziel(pfad))
    }
    fn sende_post_rumpf(&self, pfad: &str, rumpf: &str) -> MotorErgebnis {
        self.motor.sende_post_rumpf(&self.ziel(pfad), rumpf)
    }
}
