//! Streamfehler melden und tote Bus-Streams erkennen. Die Fehlerhelfer laufen im
//! Echtzeitkontext und setzen ausschließlich Atomics. Die Lebensprüfung selbst
//! läuft nur im vorhandenen Steuer-Wachhund.

use std::sync::atomic::Ordering;
use std::time::Duration;

use super::{BusStand, Telemetrie, fehlercode, neuaufbaugrund};

fn fehler_code(art: cpal::ErrorKind) -> u32 {
    match art {
        cpal::ErrorKind::Xrun => fehlercode::XRUN,
        cpal::ErrorKind::DeviceChanged => fehlercode::GERAET_GEWECHSELT,
        cpal::ErrorKind::StreamInvalidated
        | cpal::ErrorKind::DeviceNotAvailable
        | cpal::ErrorKind::HostUnavailable
        | cpal::ErrorKind::BackendError => fehlercode::NEUAUFBAU_NOETIG,
        cpal::ErrorKind::RealtimeDenied => fehlercode::ECHTZEIT_VERWEIGERT,
        _ => fehlercode::UNBEKANNT,
    }
}

pub(super) fn melde_master(telemetrie: &Telemetrie, art: cpal::ErrorKind) {
    let code = fehler_code(art);
    if code == fehlercode::XRUN {
        telemetrie.xruns.fetch_add(1, Ordering::Relaxed);
    }
    if code == fehlercode::NEUAUFBAU_NOETIG || code == fehlercode::GERAET_GEWECHSELT {
        telemetrie.format_bestaetigt.store(false, Ordering::Release);
        let grund = if code == fehlercode::GERAET_GEWECHSELT {
            neuaufbaugrund::GERAET_GEWECHSELT
        } else {
            neuaufbaugrund::STREAM_WEG
        };
        // Eigenes, haftendes Feld: Ein nachfolgender Xrun darf den Auftrag
        // nicht durch Überschreiben der letzten Diagnose verlieren lassen.
        telemetrie.neuaufbau_grund.store(grund, Ordering::Relaxed);
    }
    if code == fehlercode::ECHTZEIT_VERWEIGERT {
        // Haftend: ein Zustand des Threads, kein Ereignis.
        telemetrie
            .echtzeit_verweigert
            .store(true, Ordering::Release);
    }
    telemetrie.letzter_fehler.store(code, Ordering::Relaxed);
    telemetrie.fehler_zaehler.fetch_add(1, Ordering::Relaxed);
}

pub(super) fn melde_bus(stand: &BusStand, art: cpal::ErrorKind) {
    let code = fehler_code(art);
    if code == fehlercode::NEUAUFBAU_NOETIG || code == fehlercode::GERAET_GEWECHSELT {
        stand.format_bestaetigt.store(false, Ordering::Release);
        stand.neuaufbau_noetig.store(true, Ordering::Release);
    }
    if code == fehlercode::ECHTZEIT_VERWEIGERT {
        stand.echtzeit_verweigert.store(true, Ordering::Release);
    }
    stand.letzter_fehler.store(code, Ordering::Relaxed);
}

/// Zwei Sekunden für den kalten Geräteanlauf, danach mindestens 500 ms ohne
/// Callbackfortschritt. Stille im PCM zählt als Leben.
#[derive(Default)]
pub(super) struct Streamwache {
    aktiv_seit: Option<Duration>,
    fortschritt: Duration,
    herzschlag: u64,
    gemeldet: bool,
}

impl Streamwache {
    pub(super) fn pruefe(&mut self, aktiv: bool, herzschlag: u64, jetzt: Duration) -> bool {
        if !aktiv {
            *self = Self::default();
            return false;
        }
        let seit = *self.aktiv_seit.get_or_insert(jetzt);
        if herzschlag != self.herzschlag || jetzt == seit {
            self.herzschlag = herzschlag;
            self.fortschritt = jetzt;
            self.gemeldet = false;
        }
        if jetzt.saturating_sub(seit) < Duration::from_secs(2)
            || jetzt.saturating_sub(self.fortschritt) < Duration::from_millis(500)
            || self.gemeldet
        {
            return false;
        }
        self.gemeldet = true;
        true
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn streamfehler_bleibt_trotz_nachfolgendem_xrun_lesbar() {
        for art in [
            cpal::ErrorKind::DeviceNotAvailable,
            cpal::ErrorKind::StreamInvalidated,
            cpal::ErrorKind::HostUnavailable,
            cpal::ErrorKind::BackendError,
        ] {
            let telemetrie = Telemetrie::default();
            melde_master(&telemetrie, art);
            melde_master(&telemetrie, cpal::ErrorKind::Xrun);
            assert_eq!(
                telemetrie.neuaufbau_grund.load(Ordering::Relaxed),
                neuaufbaugrund::STREAM_WEG
            );
            assert_eq!(telemetrie.fehler_zaehler.load(Ordering::Relaxed), 2);
            assert_eq!(telemetrie.xruns.load(Ordering::Relaxed), 1);
            assert!(!telemetrie.format_bestaetigt.load(Ordering::Acquire));
        }
    }

    #[test]
    fn busfehler_ueberlebt_das_lesen_der_diagnose() {
        let stand = BusStand::default();
        melde_bus(&stand, cpal::ErrorKind::StreamInvalidated);
        melde_bus(&stand, cpal::ErrorKind::Xrun);
        stand
            .letzter_fehler
            .swap(fehlercode::KEINER, Ordering::Relaxed);
        assert!(stand.neuaufbau_noetig.swap(false, Ordering::AcqRel));
        assert!(!stand.neuaufbau_noetig.load(Ordering::Acquire));
    }

    #[test]
    fn xrun_und_prioritaetswarnung_starten_keinen_neuaufbau() {
        for art in [cpal::ErrorKind::Xrun, cpal::ErrorKind::RealtimeDenied] {
            let t = Telemetrie::default();
            let b = BusStand::default();
            melde_master(&t, art);
            melde_bus(&b, art);
            assert_eq!(
                t.neuaufbau_grund.load(Ordering::Relaxed),
                neuaufbaugrund::KEINER
            );
            assert!(!b.neuaufbau_noetig.load(Ordering::Acquire));
        }
    }

    /// Die Ablehnung der Echtzeitpriorität ist ein Zustand und haftet — ein nachfolgender Xrun überschreibt den
    /// letzten Fehlercode, nicht sie. Kontrollfall: Keine andere Fehlerart setzt sie; sonst bewiese das
    /// `true` nach `RealtimeDenied` nichts.
    #[test]
    fn verweigerte_echtzeit_haftet_und_nur_sie_setzt_das_feld() {
        let t = Telemetrie::default();
        let b = BusStand::default();
        for art in [
            cpal::ErrorKind::Xrun,
            cpal::ErrorKind::DeviceChanged,
            cpal::ErrorKind::StreamInvalidated,
            cpal::ErrorKind::DeviceNotAvailable,
            cpal::ErrorKind::BackendError,
            cpal::ErrorKind::Other,
        ] {
            melde_master(&t, art);
            melde_bus(&b, art);
        }
        assert!(!t.echtzeit_verweigert.load(Ordering::Acquire));
        assert!(!b.echtzeit_verweigert.load(Ordering::Acquire));

        let t = Telemetrie::default();
        let b = BusStand::default();
        melde_master(&t, cpal::ErrorKind::RealtimeDenied);
        melde_bus(&b, cpal::ErrorKind::RealtimeDenied);
        melde_master(&t, cpal::ErrorKind::Xrun);
        melde_bus(&b, cpal::ErrorKind::Xrun);
        assert_eq!(t.letzter_fehler.load(Ordering::Relaxed), fehlercode::XRUN);
        assert!(t.echtzeit_verweigert.load(Ordering::Acquire));
        assert!(b.echtzeit_verweigert.load(Ordering::Acquire));
    }

    #[test]
    fn endpunktwechsel_verlangt_neue_formatbestaetigung() {
        let t = Telemetrie::default();
        t.format_bestaetigt.store(true, Ordering::Release);
        melde_master(&t, cpal::ErrorKind::DeviceChanged);
        assert!(!t.format_bestaetigt.load(Ordering::Acquire));
        assert_eq!(
            t.neuaufbau_grund.load(Ordering::Relaxed),
            neuaufbaugrund::GERAET_GEWECHSELT
        );
    }

    #[test]
    fn kalter_bus_bekommt_zwei_sekunden_und_meldet_dann_einmal() {
        let mut w = Streamwache::default();
        for ms in [0, 250, 500, 1000, 1750, 1999] {
            assert!(!w.pruefe(true, 0, Duration::from_millis(ms)));
        }
        assert!(w.pruefe(true, 0, Duration::from_secs(2)));
        assert!(!w.pruefe(true, 0, Duration::from_secs(3)));
    }

    #[test]
    fn laufender_bus_darf_nicht_lautlos_stehenbleiben() {
        let mut w = Streamwache::default();
        for schritt in 0..=10 {
            assert!(!w.pruefe(true, schritt, Duration::from_millis(schritt * 250)));
        }
        assert!(!w.pruefe(true, 10, Duration::from_millis(2999)));
        assert!(w.pruefe(true, 10, Duration::from_secs(3)));
        assert!(!w.pruefe(true, 11, Duration::from_millis(3250)));
    }

    #[test]
    fn ausgeschaltete_und_gemeinsame_buswege_sind_keine_toten_streams() {
        let mut w = Streamwache::default();
        for sekunden in [0, 2, 30, 60] {
            assert!(!w.pruefe(false, 0, Duration::from_secs(sekunden)));
        }
        assert!(!w.pruefe(true, 0, Duration::from_secs(60)));
        assert!(!w.pruefe(true, 0, Duration::from_secs(61)));
        assert!(w.pruefe(true, 0, Duration::from_secs(62)));
    }

    #[test]
    fn fehlerhelfer_und_lebenszeichen_benoetigen_keinen_haufen() {
        let t = Telemetrie::default();
        let b = BusStand::default();
        crate::haufenzaehler::nullen();
        for art in [
            cpal::ErrorKind::Xrun,
            cpal::ErrorKind::DeviceChanged,
            cpal::ErrorKind::StreamInvalidated,
            cpal::ErrorKind::DeviceNotAvailable,
            cpal::ErrorKind::HostUnavailable,
            cpal::ErrorKind::BackendError,
            cpal::ErrorKind::RealtimeDenied,
            cpal::ErrorKind::Other,
        ] {
            melde_master(&t, art);
            melde_bus(&b, art);
            b.herzschlag.fetch_add(1, Ordering::Relaxed);
        }
        let rufe = crate::haufenzaehler::rufe();
        let frei = crate::haufenzaehler::freigegeben();
        assert_eq!(rufe, 0);
        assert_eq!(frei, 0);
        assert_eq!(b.herzschlag.load(Ordering::Relaxed), 8);
    }
}
