//! Gruppenstart bleibt ein Ringelement; höchstens zweimal 16 Decks.
use super::*;

impl AudioCallback {
    pub(super) fn start_group(&mut self, mask: u16, request: u32, order: Option<u64>) {
        let selected = |d: DeckId| mask & (1u16 << d.index()) != 0;
        let stopped = DeckId::alle()
            .into_iter()
            .filter(|d| selected(*d))
            .any(|d| order.is_some_and(|n| n <= self.haltegrenze[TransportZiel::Deck(d).index()]));
        let mut length = None;
        let ready = mask.count_ones() >= 2
            && DeckId::alle()
                .into_iter()
                .filter(|d| selected(*d))
                .all(|d| {
                    let deck = self.mixer.deck(d);
                    let Some((from, to)) = deck.loop_grenzen() else {
                        return false;
                    };
                    let frames = to.saturating_sub(from);
                    let same_length = length.is_none_or(|previous| previous == frames);
                    length = Some(frames);
                    self.mixer.deck_track_fuehrt(d)
                        && deck.hat_track()
                        && !deck.laeuft()
                        && deck.pitch() == 1.0
                        && frames > 0
                        && to <= deck.frames_u64()
                        && deck.track_rate() == self.abtastrate as u32
                        && deck.lesbar_ab(from)
                        && same_length
                });
        let result = if stopped {
            2
        } else if !ready {
            3
        } else {
            1
        };
        if result == 1 {
            for d in DeckId::alle().into_iter().filter(|d| selected(*d)) {
                if let Some((from, _)) = self.mixer.deck(d).loop_grenzen() {
                    let _ = self.mixer.befehl(AudioBefehl::DeckSuche(d, from));
                    let _ = self.mixer.befehl(AudioBefehl::DeckPlay(d));
                }
            }
        }
        self.group_mask = if result == 1 { mask } else { 0 };
        self.telemetrie
            .group_start
            .publish(request, mask, self.device_frame, result);
    }

    pub(super) fn group_progress(&self) {
        if self.group_mask == 0 {
            return;
        }
        let mut positions = [0; crate::deck::MAX_KANAELE];
        let mut playing = 0u16;
        let mut underruns = 0u64;
        for d in DeckId::alle() {
            let bit = 1u16 << d.index();
            if self.group_mask & bit != 0 {
                // Was man hört, nicht wo gelesen wird: Daran liest man ab, ob die Gruppe zusammen läuft. Beim Start ist
                // Key-Lock aus; kommt er danach auf einem Deck dazu, stünde hier sonst dessen Vorlauf.
                positions[d.index()] = self.mixer.deck(d).hoerframe();
                underruns = underruns.saturating_add(self.mixer.deck(d).stream_unterlaeufe());
                if self.mixer.deck(d).laeuft() {
                    playing |= bit;
                }
            }
        }
        self.telemetrie
            .group_start
            .progress(self.device_frame, positions, playing, underruns);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::TrackPuffer;
    use rtrb::RingBuffer;

    fn setup() -> (AudioCallback, Producer<AudioBefehl>, Consumer<Abfall>) {
        let (tx, rx) = RingBuffer::new(64);
        let (trash_tx, trash_rx) = RingBuffer::new(16);
        let (_monitor_tx, monitor_rx) = RingBuffer::new(2);
        let (record_tx, _record_rx) = RingBuffer::new(2048);
        let mut callback = AudioCallback::neu(
            48_000.0,
            2,
            rx,
            trash_tx,
            monitor_rx,
            Arc::new(Telemetrie::default()),
            None,
            Aufnahmeabgriff {
                puffer: record_tx,
                an: Arc::new(AtomicBool::new(false)),
                grenze: Arc::new(AufnahmeGrenze::default()),
                verworfen: Arc::new(AtomicU64::new(0)),
            },
        );
        let _ = callback.mixer.befehl(AudioBefehl::KanaeleSetzen(5));
        for (index, level) in [(0, 0.3), (1, 0.1), (2, 0.2)] {
            let d = DeckId::neu(index).unwrap();
            // Mix und zwei Stems; der Ton ist bekannt und nicht still.
            let pcm = (0..12_000)
                .flat_map(|n| {
                    let sample = if n % 2400 < 100 { level } else { 0.0 };
                    [sample, sample]
                })
                .collect::<Vec<f32>>()
                .into_boxed_slice();
            let track = Arc::new(TrackPuffer::fuer_test(pcm, 2, 48_000, 12_000));
            assert!(
                callback
                    .mixer
                    .befehl(AudioBefehl::DeckLade(d, track))
                    .is_none()
            );
            assert!(
                callback
                    .mixer
                    .befehl(AudioBefehl::DeckLoop(d, 100, 9700))
                    .is_none()
            );
        }
        (callback, tx, trash_rx)
    }

    #[test]
    fn mix_und_stems_bleiben_ueber_zwoelf_echte_callback_loops_framegleich() {
        let (mut callback, mut sender, _trash) = setup();
        let mut before = [0.0; 666];
        callback.fuelle(&mut before);
        sender.push(AudioBefehl::DeckGruppenstart(7, 17)).unwrap();
        let mut pcm = [0.0; 960];
        let mut rendered = 0u64;
        let mut audible = false;
        for block in [127, 480, 1, 319].into_iter().cycle().take(600) {
            crate::haufenzaehler::nullen();
            callback.fuelle(&mut pcm[..block * 2]);
            let heap = (
                crate::haufenzaehler::gezaehlt(),
                crate::haufenzaehler::rufe(),
                crate::haufenzaehler::freigegeben(),
            );
            assert_eq!(
                heap,
                (0, 0, 0),
                "auch Start und Wraps bleiben ohne Haufenaufruf"
            );
            rendered += block as u64;
            let expected = 100 + rendered % 9600;
            for d in [DeckId::A, DeckId::B, DeckId::neu(2).unwrap()] {
                assert_eq!(callback.mixer.deck(d).position(), expected);
                assert!(callback.mixer.deck(d).laeuft());
            }
            audible |= pcm[..block * 2].iter().any(|s| s.abs() > 0.001);
        }
        assert!(rendered > 12 * 9600);
        assert!(audible, "ein grünes Positionsbild ohne Signal genügt nicht");
        let receipt = callback.telemetrie.group_start.read().unwrap();
        assert_eq!(
            (receipt.request, receipt.device_frame, receipt.result),
            (17, 333, 1)
        );
    }

    #[test]
    fn neuerer_halt_eines_mitglieds_verwirft_die_ganze_gruppe() {
        let (mut callback, _sender, _trash) = setup();
        callback.haltegrenze[TransportZiel::Deck(DeckId::B).index()] = 12;
        callback.start_group(7, 18, Some(11));
        for d in [DeckId::A, DeckId::B, DeckId::neu(2).unwrap()] {
            assert!(!callback.mixer.deck(d).laeuft());
        }
        assert_eq!(callback.telemetrie.group_start.read().unwrap().result, 2);
        callback.start_group(7, 19, Some(13));
        assert_eq!(callback.telemetrie.group_start.read().unwrap().result, 1);
    }

    #[test]
    fn falsche_looplaenge_startet_kein_einziges_deck() {
        let (mut callback, _sender, _trash) = setup();
        let _ = callback
            .mixer
            .befehl(AudioBefehl::DeckLoop(DeckId::B, 100, 9600));
        callback.start_group(7, 20, None);
        assert_eq!(callback.telemetrie.group_start.read().unwrap().result, 3);
        assert!(!callback.mixer.deck(DeckId::A).laeuft());
        assert!(!callback.mixer.deck(DeckId::B).laeuft());
    }

    #[test]
    fn ein_verborgenes_oder_laufendes_deck_verhindert_den_start() {
        let (mut callback, _sender, _trash) = setup();
        let _ = callback.mixer.befehl(AudioBefehl::KanaeleSetzen(2));
        callback.start_group(7, 21, None);
        assert_eq!(callback.telemetrie.group_start.read().unwrap().result, 3);
        let _ = callback.mixer.befehl(AudioBefehl::KanaeleSetzen(5));
        let _ = callback.mixer.befehl(AudioBefehl::DeckPlay(DeckId::B));
        callback.start_group(7, 22, None);
        assert!(!callback.mixer.deck(DeckId::A).laeuft());
        assert_eq!(callback.telemetrie.group_start.read().unwrap().result, 3);
    }

    #[test]
    fn ein_stream_ohne_pcm_am_loopanfang_startet_keine_gruppe() {
        use crate::ressourcen::pcm_stream::{Quelleninfo, StreamVorhalt};
        let (mut callback, _sender, _trash) = setup();
        let info = Quelleninfo {
            abtastrate: 48_000,
            kanaele: 2,
            frames: Some(12_000),
        };
        let vorhalt = StreamVorhalt::neu(0, info).expect("gueltiger Testvorhalt");
        let stream = Box::new(crate::deck::DeckStreamQuelle::neu(
            1,
            48_000,
            12_000,
            vorhalt.momentaufnahme(),
        ));
        // Der verdrängte Track geht hier an den Test — im Betrieb an den Steuerpfad, nie in den Callback-Drop.
        drop(
            callback
                .mixer
                .befehl(AudioBefehl::DeckStreamLade(DeckId::B, stream)),
        );
        let _ = callback
            .mixer
            .befehl(AudioBefehl::DeckLoop(DeckId::B, 100, 9700));
        assert!(
            callback.mixer.deck(DeckId::A).lesbar_ab(100),
            "Kontrolle: das residente Deck ist am Loopanfang lesbar"
        );
        assert!(
            !callback.mixer.deck(DeckId::B).lesbar_ab(100),
            "das Stream-Fenster hält am Loopanfang noch keinen Block"
        );
        callback.start_group(7, 25, None);
        assert_eq!(callback.telemetrie.group_start.read().unwrap().result, 3);
        for d in [DeckId::A, DeckId::B, DeckId::neu(2).unwrap()] {
            assert!(!callback.mixer.deck(d).laeuft(), "{d:?} läuft trotz Lücke");
        }
    }

    #[test]
    fn ein_anderer_pitch_wird_nicht_still_ersetzt() {
        let (mut callback, _sender, _trash) = setup();
        let _ = callback
            .mixer
            .befehl(AudioBefehl::DeckPitch(DeckId::B, 1.1));
        callback.start_group(7, 23, None);
        assert_eq!(callback.telemetrie.group_start.read().unwrap().result, 3);
        assert_eq!(callback.mixer.deck(DeckId::B).pitch(), 1.1);
    }

    /// Die Gruppe meldet, was man hört: Kommt nach dem gemeinsamen Start auf einem Deck Key-Lock dazu, laufen die Decks
    /// weiter zusammen, und die Quittung sagt es auch, über mehrere Schleifenenden.
    #[test]
    fn die_gruppe_meldet_mit_und_ohne_keylock_dieselbe_stelle() {
        let (mut callback, _sender, _trash) = setup();
        callback.start_group(7, 24, None);
        let _ = callback
            .mixer
            .befehl(AudioBefehl::DeckKeylock(DeckId::B, true));
        let (a, b) = (DeckId::A.index(), DeckId::B.index());
        let mut pcm = [0.0; 960];
        for block in [127, 480, 1, 319].into_iter().cycle().take(200) {
            callback.fuelle(&mut pcm[..block * 2]);
            let stand = callback.telemetrie.group_start.read().unwrap();
            assert_eq!(stand.result, 1);
            assert_eq!(stand.positions[a], stand.positions[b]);
            let kopf = |d: DeckId| callback.mixer.deck(d).position();
            let voraus = (kopf(DeckId::B) + 9_600 - kopf(DeckId::A)) % 9_600;
            assert!(voraus > 800, "Kontrolle: nur {voraus} Frames voraus");
        }
    }
}
