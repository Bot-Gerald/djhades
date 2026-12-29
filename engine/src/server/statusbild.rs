//! Ein Statusbild je Takt für alle Verbindungen.
//!
//! Der Statusbericht wächst mit Sequenzern mal Stimmen (rund 0,45 KB je Stimme und
//! Sequenzer; im Vollausbau mit 17 Sequenzern zu 64 Stimmen rund 0,5 MB).
//!
//! Alle Verbindungen ticken auf demselben Raster (ein gemeinsamer Ursprung,
//! derselbe Abstand). Die erste Verbindung eines Takts baut und serialisiert das
//! Bild, alle weiteren nehmen dieselben Bytes; nur die Aufnahmestellung der eigenen
//! Sitzung (`seqAufnahme`) wird je Verbindung angehängt.

use std::sync::{Arc, Mutex, OnceLock};
use std::time::{Duration, Instant};

/// Der gemeinsame Ursprung aller Takte dieses Prozesses.
fn ursprung() -> Instant {
    static URSPRUNG: OnceLock<Instant> = OnceLock::new();
    *URSPRUNG.get_or_init(Instant::now)
}

/// Der nächste Rasterpunkt ab `jetzt` — dort beginnt der Takt einer neuen
/// Verbindung, damit alle Verbindungen gemeinsam ticken.
pub(super) fn naechster_takt(jetzt: Instant, takt: Duration) -> Instant {
    let u = ursprung();
    let t = takt.as_nanos().max(1);
    let n = jetzt.saturating_duration_since(u).as_nanos().div_ceil(t);
    u + Duration::from_nanos(u64::try_from(n * t).unwrap_or(u64::MAX))
}

/// Die Nummer des Rasterpunkts, der `jetzt` am nächsten liegt.
pub(super) fn taktnummer(jetzt: Instant, takt: Duration) -> u64 {
    let t = takt.as_nanos().max(1);
    let seit = jetzt.saturating_duration_since(ursprung()).as_nanos();
    u64::try_from((seit + t / 2) / t).unwrap_or(u64::MAX)
}

/// Das zuletzt gebaute Bild samt seiner Taktnummer.
#[derive(Default)]
pub(in crate::server) struct Statusbild {
    bild: Mutex<Option<(u64, Arc<str>)>>,
    gebaut: std::sync::atomic::AtomicU64,
}

impl Statusbild {
    /// Das serialisierte Statusbild des Takts `nummer`: gebaut von der ersten
    /// Verbindung, die danach fragt, geteilt von allen weiteren. Wer während
    /// des Bauens fragt, wartet auf dieses Bild statt ein eigenes zu bauen.
    pub(super) fn fuer_takt(
        &self,
        nummer: u64,
        bauen: impl FnOnce() -> Option<String>,
    ) -> Option<Arc<str>> {
        let mut bild = self.bild.lock().unwrap_or_else(|p| p.into_inner());
        if let Some((t, text)) = bild.as_ref()
            && *t == nummer
        {
            return Some(Arc::clone(text));
        }
        let text: Arc<str> = Arc::from(bauen()?);
        self.gebaut
            .fetch_add(1, std::sync::atomic::Ordering::Relaxed);
        *bild = Some((nummer, Arc::clone(&text)));
        Some(text)
    }

    #[cfg(test)]
    pub(super) fn gebaut(&self) -> u64 {
        self.gebaut.load(std::sync::atomic::Ordering::Relaxed)
    }
}

/// Hängt die Aufnahmestellung einer Sitzung an das gemeinsame Bild — ein
/// JSON-Objekt, das mit `}` endet und kein `seqAufnahme` trägt.
pub(super) fn mit_aufnahme(bild: &str, aufnahme_json: &str) -> Option<String> {
    let ohne = bild.strip_suffix('}')?;
    let mut text = String::with_capacity(bild.len() + aufnahme_json.len() + 16);
    text.push_str(ohne);
    text.push_str(",\"seqAufnahme\":");
    text.push_str(aufnahme_json);
    text.push('}');
    Some(text)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn ein_bild_je_takt_fuer_alle_verbindungen() {
        let bild = Statusbild::default();
        let mut baue = 0;
        for _ in 0..5 {
            let text = bild.fuer_takt(7, || {
                baue += 1;
                Some("{\"type\":\"status\"}".into())
            });
            assert_eq!(text.as_deref(), Some("{\"type\":\"status\"}"));
        }
        assert_eq!(baue, 1, "fünf Verbindungen, ein Bau");
        assert!(bild.fuer_takt(8, || Some("{}".into())).is_some());
        assert_eq!(bild.gebaut(), 2, "der nächste Takt baut neu");
        // Kann nicht gebaut werden (kein Audio): nichts gemerkt, nichts gesendet.
        assert!(bild.fuer_takt(9, || None).is_none());
        assert_eq!(bild.gebaut(), 2);
    }

    #[test]
    fn aufnahmestellung_steht_im_objekt_wie_vorher() {
        let gemeinsam = serde_json::json!({"type":"status","decks":[1,2],"master":{"spitze":0.5}});
        let text =
            mit_aufnahme(&gemeinsam.to_string(), "{\"raster\":null,\"aktiv\":false}").unwrap();
        let mut erwartet = gemeinsam.clone();
        erwartet["seqAufnahme"] = serde_json::json!({"raster":null,"aktiv":false});
        let gelesen: serde_json::Value = serde_json::from_str(&text).unwrap();
        assert_eq!(gelesen, erwartet);
        assert!(mit_aufnahme("kein objekt", "{}").is_none());
    }

    #[test]
    fn alle_verbindungen_ticken_auf_demselben_raster() {
        let takt = Duration::from_millis(100);
        let jetzt = Instant::now();
        let a = naechster_takt(jetzt, takt);
        let b = naechster_takt(jetzt + Duration::from_millis(37), takt);
        let c = naechster_takt(jetzt + Duration::from_millis(137), takt);
        assert!(a >= jetzt && b >= a);
        assert_eq!((c - a).as_millis() % 100, 0);
        // Rund um einen Rasterpunkt gehört jeder Zeitpunkt zum selben Takt.
        let n = taktnummer(a, takt);
        assert_eq!(taktnummer(a + Duration::from_millis(20), takt), n);
        assert_eq!(
            taktnummer(a.checked_sub(Duration::from_millis(20)).unwrap_or(a), takt),
            n
        );
        assert_eq!(taktnummer(a + takt, takt), n + 1);
    }
}
