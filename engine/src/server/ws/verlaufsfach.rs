//! Der Rückgängig-Verlauf einer Verbindung, vom `hello` bis über ihr Ende hinaus.
//!
//! Endet eine Verbindung, geht ihr Verlauf mit ihr; er wüchse sonst je Neuladen und je Agentensitzung um ein Fach, solange
//! die Engine läuft. Ein Fenster, das eine Kennung nennt, bekommt [`FRIST`] Zeit, wiederzukommen: Das tut es nach F5, und
//! das tut die App, wenn sie ihre Seite nach einem Absturz neu holt. Umgezogen wird in `projekt/bearbeitung/uebernahme.rs`.

use std::time::Duration;

use tracing::info;

use crate::projekt::bearbeitung;

/// Wie lange der Verlauf eines geschlossenen Fensters noch liegt. So lange gilt in der Oberfläche auch das Tagebuch der
/// Griffe, die auf ihre Quittung warten (`seq-tagebuch.js`).
const FRIST: Duration = Duration::from_secs(10 * 60);

/// Fällt der Wert weg, ist die Verbindung zu Ende.
pub(super) struct Verlaufsfach {
    /// `None`: Das Ende ist schon verbucht.
    sitzung: Option<u32>,
    kennung: Option<String>,
    uebernommen: bool,
}

impl Verlaufsfach {
    /// Vor dem `hello` zu rufen: Mit ihm erfährt das Fenster seine Nummer und fragt gleich nach seinem Verlauf.
    pub(super) fn oeffne(kennung: Option<String>, sitzung: u32) -> Self {
        let kennung = kennung.filter(|k| bearbeitung::kennung_gilt(k));
        let uebernommen = kennung
            .as_deref()
            .is_some_and(|k| bearbeitung::verbinde(k, sitzung));
        Self {
            sitzung: Some(sitzung),
            kennung,
            uebernommen,
        }
    }

    /// Ob die Engine das Fenster kannte. Dann hat es alle seine Schritte noch.
    pub(super) fn uebernommen(&self) -> bool {
        self.uebernommen
    }

    /// Die Verbindung ist zu Ende. Gibt zurück, wie viele Schritte damit jetzt weg sind.
    pub(super) fn schliesse(mut self) -> usize {
        self.verbuche()
    }

    fn verbuche(&mut self) -> usize {
        let Some(sitzung) = self.sitzung.take() else {
            return 0;
        };
        let Some(kennung) = self.kennung.take() else {
            return bearbeitung::vergiss_sitzung(sitzung);
        };
        // Ohne Laufzeit gibt es keine Uhr: Dann geht die Engine gerade, und mit ihr jeder Verlauf.
        if let Ok(laufzeit) = tokio::runtime::Handle::try_current() {
            laufzeit.spawn(async move {
                tokio::time::sleep(FRIST).await;
                if let Some(verworfen) = bearbeitung::verfalle(&kennung, sitzung) {
                    info!(
                        sitzung,
                        verworfen, "Das Fenster kam nicht wieder, sein Verlauf ist vergessen"
                    );
                }
            });
        }
        0
    }
}

impl Drop for Verlaufsfach {
    fn drop(&mut self) {
        self.verbuche();
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ein Agent nennt keine Kennung: Seine Schritte gehen mit seiner Verbindung.
    #[test]
    fn ohne_kennung_geht_der_verlauf_mit_der_verbindung() {
        for kennung in [None, Some("mit leerzeichen".to_string())] {
            let fach = Verlaufsfach::oeffne(kennung, 780_001);
            assert!(!fach.uebernommen());
            fach.schliesse();
            assert_eq!(
                bearbeitung::verfalle("mit leerzeichen", 780_001),
                None,
                "eine unbrauchbare Kennung ist nirgends vermerkt"
            );
        }
    }

    /// F5: Die neue Verbindung kommt an, die alte endet danach. Ihr Ende nimmt nichts mit, und erst wenn auch die neue
    /// geht und ihre Frist um ist, ist das Fenster vergessen.
    #[tokio::test]
    async fn ein_fenster_das_neu_laedt_wird_wiedererkannt() {
        let kennung = "verlaufsfach-f5";
        let alt = Verlaufsfach::oeffne(Some(kennung.into()), 780_011);
        assert!(!alt.uebernommen(), "zum ersten Mal da");
        let neu = Verlaufsfach::oeffne(Some(kennung.into()), 780_012);
        assert!(neu.uebernommen(), "dasselbe Fenster");
        alt.schliesse();
        assert_eq!(
            bearbeitung::verfalle(kennung, 780_011),
            None,
            "die Frist der alten Verbindung trifft das neue Fach nicht"
        );
        assert_eq!(bearbeitung::heutige_sitzung(780_011), 780_012);
        drop(neu);
        assert_eq!(
            bearbeitung::heutige_sitzung(780_011),
            780_012,
            "bis zur Frist liegt der Verlauf da"
        );
        assert!(bearbeitung::verfalle(kennung, 780_012).is_some());
        assert_eq!(bearbeitung::heutige_sitzung(780_011), 780_011);
    }
}
