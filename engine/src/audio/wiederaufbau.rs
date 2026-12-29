//! Begrenzter Steuerbeleg eines Geräteumbaus. Die Anforderung ist keine Telemetrie
//! und bleibt auch bei Fristablauf erhalten.

use crate::deck::MAX_KANAELE;

/// Vollständiger angeforderter Decktransport, in Frames der Quelldatei.
/// Kein Quellenbesitz und kein Zugriff des Audiocallbacks auf diese Kopie.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct DeckWiederaufbauWunsch {
    pub hat_track: bool,
    pub position: u64,
    pub laeuft: bool,
    pub transport_nummer: u64,
    pub pitch: f64,
    pub loop_an: bool,
    pub loop_naht_sanft: bool,
    pub loop_von: u64,
    pub loop_bis: u64,
    pub keylock: bool,
    pub slip: Option<f64>,
}

/// Genau ein Wiederaufbaustapel je neu gebautem Stream. Seine eigene Generation
/// ist zugleich die FIFO-Endmarke; die globale Generation wird nie wiederverwendet.
#[derive(Debug, Clone, Copy, PartialEq)]
pub(crate) struct WiederaufbauAnforderung {
    pub stream_generation: u64,
    pub decks: [DeckWiederaufbauWunsch; MAX_KANAELE],
}

impl WiederaufbauAnforderung {
    pub(crate) fn bestaetigt(&self, stream_generation: u64, angewendet: u64) -> bool {
        self.stream_generation != 0
            && self.stream_generation == stream_generation
            && angewendet == self.stream_generation
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::AudioHandle;
    use crate::commands::AudioBefehl;
    use std::sync::atomic::Ordering;

    fn decks() -> [DeckWiederaufbauWunsch; MAX_KANAELE] {
        std::array::from_fn(|i| DeckWiederaufbauWunsch {
            hat_track: i == 0,
            position: 45_123 + i as u64,
            laeuft: i == 0,
            transport_nummer: 8,
            pitch: 1.25,
            loop_an: i == 0,
            loop_naht_sanft: false,
            loop_von: 24_000,
            loop_bis: 168_000,
            keylock: false,
            slip: Some(200_123.5),
        })
    }

    #[test]
    fn ablehnung_laesst_anforderung_und_ring_unveraendert() {
        let (mut griff, mut leser) = AudioHandle::fuer_test(4);
        griff.stream_generation = 12;
        let liste = (0..4).map(|_| AudioBefehl::TestTon(false)).collect();
        assert!(griff.sende_wiederaufbau(decks(), liste).is_err());
        assert!(griff.wiederaufbau.is_none());
        assert!(leser.pop().is_err());
        assert_eq!(
            griff
                .telemetrie
                .wiederaufbau_angewendet
                .load(Ordering::Acquire),
            0
        );
    }

    #[test]
    fn annahme_ist_offen_einmalig_und_bewahrt_jeden_transportwert() {
        let (mut griff, mut leser) = AudioHandle::fuer_test(16);
        griff.stream_generation = 12;
        let erwartet = WiederaufbauAnforderung {
            stream_generation: 12,
            decks: decks(),
        };
        griff
            .sende_wiederaufbau(decks(), vec![AudioBefehl::TestTon(false)])
            .unwrap();
        assert_eq!(griff.wiederaufbau_offen(), Some(erwartet));
        assert!(griff.sende_wiederaufbau(decks(), Vec::new()).is_err());
        let alle: Vec<_> = std::iter::from_fn(|| leser.pop().ok()).collect();
        assert!(matches!(
            alle.last(),
            Some(AudioBefehl::WiederaufbauMarke(12))
        ));
        for angewendet in [0, 11, 13] {
            griff
                .telemetrie
                .wiederaufbau_angewendet
                .store(angewendet, Ordering::Release);
            assert_eq!(griff.wiederaufbau_offen(), Some(erwartet));
        }
        griff
            .telemetrie
            .wiederaufbau_angewendet
            .store(12, Ordering::Release);
        assert!(griff.wiederaufbau_offen().is_none());
        assert_eq!(
            griff.wiederaufbau,
            Some(erwartet),
            "Originalanforderung bleibt gesichert"
        );
    }

    #[test]
    fn nur_die_eigene_exakte_generation_bestaetigt_den_vollen_wunsch() {
        let deck = DeckWiederaufbauWunsch {
            hat_track: true,
            position: 45_123,
            laeuft: true,
            transport_nummer: 8,
            pitch: 1.25,
            loop_an: true,
            loop_naht_sanft: false,
            loop_von: 24_000,
            loop_bis: 168_000,
            keylock: false,
            slip: Some(200_123.5),
        };
        let anforderung = WiederaufbauAnforderung {
            stream_generation: 12,
            decks: [deck; MAX_KANAELE],
        };
        for (stream, angewendet) in [(12, 0), (12, 11), (12, 13), (13, 12), (0, 12)] {
            assert!(!anforderung.bestaetigt(stream, angewendet));
            assert_eq!(anforderung.decks, [deck; MAX_KANAELE]);
        }
        assert!(anforderung.bestaetigt(12, 12));
        assert!(
            !WiederaufbauAnforderung {
                stream_generation: 0,
                ..anforderung
            }
            .bestaetigt(0, 0)
        );
        assert!(size_of::<WiederaufbauAnforderung>() <= 2_048);
    }
}
