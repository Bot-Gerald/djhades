//! Abschlussgrenze eines Aufnahmeproducers.
//!
//! Der Callback wartet nie. Seine geliehene Wache setzt nur Atomics.
//! Die Steuerung darf den leeren Writer erst nach dem echten Austritt beenden.
use std::sync::atomic::{AtomicBool, Ordering};
use std::time::{Duration, Instant};

#[derive(Debug, Default)]
pub(crate) struct AufnahmeGrenze {
    im_abgriff: AtomicBool,
    herkunft: Option<super::herkunft::HerkunftKontrolle>,
}

pub(crate) struct AbgriffWache<'a> {
    im_abgriff: &'a AtomicBool,
}

impl AufnahmeGrenze {
    #[cfg(test)]
    pub(crate) fn mit_herkunft(stream: u64) -> (Self, super::herkunft::HerkunftAudio) {
        Self::mit_herkunft_und_blenden(stream, false)
    }

    pub(crate) fn mit_herkunft_und_blenden(
        stream: u64,
        blenden: bool,
    ) -> (Self, super::herkunft::HerkunftAudio) {
        let (kontrolle, audio) = super::herkunft::baue_mit_blenden(stream, blenden);
        (
            Self {
                im_abgriff: AtomicBool::new(false),
                herkunft: Some(kontrolle),
            },
            audio,
        )
    }

    pub(crate) fn herkunft(&self) -> Option<&super::herkunft::HerkunftKontrolle> {
        self.herkunft.as_ref()
    }

    pub(crate) fn beginne_herkunft(&self, an: &AtomicBool) -> Result<(), String> {
        let Some(k) = &self.herkunft else {
            return Ok(());
        };
        if an.load(Ordering::SeqCst) || self.im_abgriff.load(Ordering::SeqCst) {
            return Err("Herkunft: vorheriger Aufnahmeabgriff noch offen".into());
        }
        k.beginne()
    }

    /// Vor dem Flaglesen eintreten. Ein spaeterer Stop sieht dieses Intervall;
    /// Eintritt nach seinem SeqCst-Abschalten kann kein altes true verwenden.
    #[inline]
    pub(crate) fn eintritt(&self, an: &AtomicBool) -> Option<AbgriffWache<'_>> {
        self.im_abgriff.store(true, Ordering::SeqCst);
        if !an.load(Ordering::SeqCst) {
            self.im_abgriff.store(false, Ordering::SeqCst);
            return None;
        }
        Some(AbgriffWache {
            im_abgriff: &self.im_abgriff,
        })
    }

    pub(crate) fn schalte_ab(&self, an: &AtomicBool) {
        an.store(false, Ordering::SeqCst);
    }

    /// Nur Steuerpfad. Bei Timeout bleibt der Recorder beim Aufrufer gebunden.
    pub(crate) fn warte_auf_ruhe(&self, deadline: Instant) -> bool {
        while self.im_abgriff.load(Ordering::SeqCst) {
            if Instant::now() >= deadline {
                return false;
            }
            std::thread::sleep(Duration::from_millis(1));
        }
        true
    }
}

impl Drop for AbgriffWache<'_> {
    #[inline]
    fn drop(&mut self) {
        self.im_abgriff.store(false, Ordering::SeqCst);
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn eintritt_nach_stop_bleibt_aus_und_grenzen_sind_unabhaengig() {
        let master = AufnahmeGrenze::default();
        let mic = AufnahmeGrenze::default();
        let master_an = AtomicBool::new(true);
        let mic_an = AtomicBool::new(true);
        let master_wache = master.eintritt(&master_an).unwrap();
        let mic_wache = mic.eintritt(&mic_an).unwrap();
        master.schalte_ab(&master_an);
        mic.schalte_ab(&mic_an);
        assert!(!master.warte_auf_ruhe(Instant::now()));
        assert!(!mic.warte_auf_ruhe(Instant::now()));
        drop(master_wache);
        assert!(master.warte_auf_ruhe(Instant::now()));
        assert!(!mic.warte_auf_ruhe(Instant::now()));
        drop(mic_wache);
        assert!(mic.warte_auf_ruhe(Instant::now()));
        assert!(master.eintritt(&master_an).is_none());
        assert!(mic.eintritt(&mic_an).is_none());
        assert!(master.warte_auf_ruhe(Instant::now()));
        assert!(mic.warte_auf_ruhe(Instant::now()));
    }
    #[test]
    fn herkunft_stop_timeout_behaelt_take_und_wartet_auf_echten_writerjoin() {
        use std::sync::{Arc, mpsc};
        let ordner = crate::testordner::Testordner::neu("herkunft-stop");
        let pfad = ordner.join("take.wav");
        let (grenze, _) = AufnahmeGrenze::mit_herkunft(23);
        let an = AtomicBool::new(false);
        grenze.beginne_herkunft(&an).unwrap();
        let (_producer, consumer) = rtrb::RingBuffer::<f32>::new(16);
        let (tx, _rx) = mpsc::channel();
        let writer = crate::aufnahme::Aufnahme::starte(&pfad, 48_000, 2, consumer, tx).unwrap();
        let status = Arc::clone(&writer.status);
        an.store(true, Ordering::SeqCst);
        let wache = grenze.eintritt(&an).unwrap();
        grenze.schalte_ab(&an);
        assert!(!grenze.warte_auf_ruhe(Instant::now()));
        assert!(grenze.beginne_herkunft(&an).is_err());
        assert!(
            status.laeuft.load(Ordering::Acquire),
            "derselbe echte Writer bleibt gehalten"
        );
        assert!(!status.schreiber_beendet.load(Ordering::Acquire));
        drop(wache);
        assert!(grenze.warte_auf_ruhe(Instant::now()));
        assert!(
            grenze.beginne_herkunft(&an).is_err(),
            "Producerende allein ist kein Writerende"
        );
        let k = grenze.herkunft().unwrap();
        let offen = k.beende(
            &pfad,
            status.frames.load(Ordering::Acquire),
            status.schreiber_beendet.load(Ordering::Acquire),
            false,
            0,
        );
        assert_eq!(serde_json::to_value(offen).unwrap()["vollstaendig"], false);
        writer.beende().unwrap();
        assert!(status.schreiber_beendet.load(Ordering::Acquire));
        let ende = k.beende(
            &pfad,
            status.frames.load(Ordering::Acquire),
            status.schreiber_beendet.load(Ordering::Acquire),
            true,
            0,
        );
        let e = serde_json::to_value(ende).unwrap();
        assert_eq!(e["take"], 1);
        assert_eq!(e["writerEndeBestaetigt"], true);
        grenze.beginne_herkunft(&an).unwrap();
        let neu = k.beende(&pfad, 0, false, false, 0);
        let n = serde_json::to_value(neu).unwrap();
        assert_eq!(n["take"], 2);
        assert_eq!(n["streamGeneration"], 23);
        assert_eq!(n["vollstaendig"], false);
    }
}
