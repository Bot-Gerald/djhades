//! Signalbelege am tatsächlichen Mixer, nicht nur am Listenmodell.
use super::engine::Mixer;
use super::{EffektZiel, Effektfolge, Stimme};
use crate::commands::{AudioBefehl, SeqBefehl, Seqadresse};
use crate::deck::DeckId;
use crate::projekt::{Effect, EffectKind, ObjectId};

fn saettigung() -> Effect {
    Effect {
        id: ObjectId("fx:test".into()),
        kind: EffectKind::Saturation,
        enabled: true,
        bypassed: false,
        mix: 1.0,
        beats: 1.0,
        length: 0.5,
        damping: 0.5,
        parameters: [("driveDb".into(), serde_json::json!(18.0))]
            .into_iter()
            .collect(),
    }
}

#[test]
fn stimmenbefehl_veraendert_den_tatsaechlichen_ausgang_und_nullmix_bleibt_neutral() {
    let render = |mix: Option<f64>| {
        let mut mixer = Mixer::neu(48_000.0);
        if let Some(mix) = mix {
            let mut e = saettigung();
            e.mix = mix;
            let f = Effektfolge::vorbereiten(&[e], 48_000, 128.0, 1, std::sync::Arc::default())
                .unwrap();
            drop(mixer.befehl(AudioBefehl::EffektfolgeSetzen(
                EffektZiel::Stimme {
                    seq_deck: None,
                    stimme: 0,
                },
                f,
            )));
        }
        drop(mixer.befehl(SeqBefehl::Schritt(Stimme::Kick, 0, true).an(Seqadresse::Global)));
        drop(mixer.befehl(SeqBefehl::Start.an(Seqadresse::Global)));
        let mut pcm = vec![0.0; 48_000 * 2];
        for block in pcm.chunks_mut(480 * 2) {
            mixer.rendere(block, 2);
        }
        pcm
    };
    let trocken = render(None);
    let neutral = render(Some(0.0));
    let nass = render(Some(1.0));
    assert!(
        trocken.iter().any(|x| x.abs() > 0.001),
        "Fixture muss tatsächlich klingen"
    );
    assert!(
        trocken
            .iter()
            .zip(&neutral)
            .all(|(a, b)| a.to_bits() == b.to_bits()),
        "Nullmix muss im vollständigen Mixer bitgleich bleiben"
    );
    assert!(
        trocken.iter().zip(&nass).any(|(a, b)| (a - b).abs() > 1e-5),
        "Der Befehl muss hörbares DSP erreichen"
    );
}

/// Ein Effekt der Lastprobe: `art` ist hall, echo, kompressor oder gemischt (je Platz reihum).
fn lastprobe_effekt(art: &str, stimme: u8, platz: usize) -> Effect {
    let art = match art {
        "gemischt" => ["hall", "echo", "kompressor"][platz % 3],
        andere => andere,
    };
    let id = ObjectId(format!("fx:last-{art}-{stimme}-{platz}"));
    match art {
        "hall" => Effect {
            id,
            kind: EffectKind::Hall,
            enabled: true,
            bypassed: false,
            mix: 0.5,
            beats: 1.0,
            length: 0.6,
            damping: 0.4,
            parameters: Default::default(),
        },
        "echo" => Effect {
            id,
            kind: EffectKind::Echo,
            enabled: true,
            bypassed: false,
            mix: 0.5,
            beats: 0.25,
            length: 0.5,
            damping: 0.3,
            parameters: Default::default(),
        },
        _ => Effect {
            id,
            kind: EffectKind::Compressor,
            enabled: true,
            bypassed: false,
            mix: 1.0,
            beats: 1.0,
            length: 0.5,
            damping: 0.5,
            // Jede der acht seriellen Stufen bleibt über ihrer Schwelle.
            // Neutrale Vorgaben würden nach der ersten Reduktion gerade den
            // teuren Logarithmus-/Potenzweg der hinteren Stufen umgehen.
            parameters: serde_json::from_value(serde_json::json!({
                "thresholdDbfs": -60.0, "ratio": 20.0, "attackMs": 0.1,
                "releaseMs": 2000.0, "kneeDb": 0.0, "makeupDb": 12.0
            }))
            .unwrap(),
        },
    }
}

#[test]
#[ignore = "Gezielte Zeitmessung: mit --release --ignored --nocapture --test-threads=1 fahren"]
fn probe_32_live_effekte_blockkosten() {
    use std::{hint::black_box, time::Instant};
    const BLOCK: usize = 480;
    for art in ["hall", "echo", "kompressor", "gemischt"] {
        let mut mixer = Mixer::neu(48_000.0);
        for stimme in 0..4u8 {
            drop(
                mixer.befehl(
                    SeqBefehl::Klang(Stimme::von_index(usize::from(stimme)), super::Klangart::Pad)
                        .an(Seqadresse::Global),
                ),
            );
            let effekte: Vec<Effect> = (0..8).map(|p| lastprobe_effekt(art, stimme, p)).collect();
            let folge =
                Effektfolge::vorbereiten(&effekte, 48_000, 128.0, 1, std::sync::Arc::default())
                    .expect("gültige Lastfolge");
            drop(mixer.befehl(AudioBefehl::EffektfolgeSetzen(
                EffektZiel::Stimme {
                    seq_deck: None,
                    stimme,
                },
                folge,
            )));
            for schritt in 0..16 {
                drop(
                    mixer.befehl(
                        SeqBefehl::Schritt(Stimme::von_index(usize::from(stimme)), schritt, true)
                            .an(Seqadresse::Global),
                    ),
                );
            }
        }
        drop(mixer.befehl(SeqBefehl::Start.an(Seqadresse::Global)));
        let mut block = vec![0.0f32; BLOCK * 2];
        for _ in 0..100 {
            mixer.rendere(&mut block, 2);
        }
        let mut zeiten = Vec::with_capacity(256);
        let heiss_vorher = super::dsp::InsertCompressor::heisse_schritte();
        let mut spitze = 0.0f32;
        for _ in 0..256 {
            let start = Instant::now();
            mixer.rendere(black_box(&mut block), 2);
            zeiten.push(start.elapsed().as_nanos() as u64);
            spitze = block.iter().fold(spitze, |m, x| m.max(x.abs()));
        }
        assert!(spitze > 0.0, "{art}: gemessen wurde Stille");
        let heiss = super::dsp::InsertCompressor::heisse_schritte() - heiss_vorher;
        if art == "kompressor" {
            assert_eq!(
                heiss,
                32 * BLOCK as u64 * 256,
                "alle 32 Kompressoren müssen ihren teuren Weg rechnen"
            );
        }
        zeiten.sort_unstable();
        let mittel = zeiten.iter().sum::<u64>() as f64 / zeiten.len() as f64;
        let periode = BLOCK as f64 / 48_000.0 * 1e9;
        eprintln!(
            "PROBE_LAST art={art} effekte=32 heisse_schritte={heiss} frames={BLOCK} rate=48000 bloecke=256 mean_ns={mittel:.0} p50_ns={} p99_ns={} max_ns={} mean_period_pct={:.3} p99_period_pct={:.3}",
            zeiten[128],
            zeiten[253],
            zeiten[255],
            mittel / periode * 100.0,
            zeiten[253] as f64 / periode * 100.0
        );
    }
}

/// Sechzehn Kanäle, jeder mit einem Deck-Sequenzer, der 64 Pad-Instanzen anfordert; der globale Sequenzer mit vier
/// Stimmen zu je acht Effekten (32 Live-Effekte, gemischt) auf jedem Sechzehntel; sechzehn Transferrouten vom globalen
/// auf jeden Kanal; das Livebudget wie im Callback. Ein Messwert, keine Schwelle. Release, seriell.
#[test]
#[ignore = "Gezielte Zeitmessung: mit --release --ignored --nocapture --test-threads=1 fahren"]
fn gesamtfall_kanaele_sequenzer_effekte_routen() {
    use crate::audio::sequenzer::{NotenDauer, NotenInstanzId, Sequenzer};
    use std::{hint::black_box, time::Instant};
    const BLOCK: usize = 480;
    let mut mixer = Mixer::neu(48_000.0);
    drop(mixer.befehl(AudioBefehl::KanaeleSetzen(16)));
    for d in DeckId::alle() {
        let mut seq = Box::new(Sequenzer::neu_mit_spuren(64, 48_000.0));
        seq.setze_stimmen_zahl(64);
        for i in 0..64 {
            seq.setze_klang(Stimme::von_index(i), super::Klangart::Pad);
            let _ = seq.starte_instanz(
                Stimme::von_index(i),
                NotenInstanzId::legacy(i),
                36 + (i % 24) as u8,
                100,
                NotenDauer::Gate,
            );
        }
        drop(mixer.befehl(AudioBefehl::SeqDeckSetzen(d, Some(seq))));
    }
    for stimme in 0..4u8 {
        let s = Stimme::von_index(usize::from(stimme));
        drop(mixer.befehl(SeqBefehl::Klang(s, super::Klangart::Pad).an(Seqadresse::Global)));
        let effekte: Vec<Effect> = (0..8)
            .map(|p| lastprobe_effekt("gemischt", stimme, p))
            .collect();
        let folge = Effektfolge::vorbereiten(&effekte, 48_000, 128.0, 1, std::sync::Arc::default())
            .expect("gültige Lastfolge");
        drop(mixer.befehl(AudioBefehl::EffektfolgeSetzen(
            EffektZiel::Stimme {
                seq_deck: None,
                stimme,
            },
            folge,
        )));
        for schritt in 0..16 {
            drop(mixer.befehl(SeqBefehl::Schritt(s, schritt, true).an(Seqadresse::Global)));
        }
    }
    for d in DeckId::alle() {
        drop(mixer.befehl(SeqBefehl::Transfer(d, 0b1111).an(Seqadresse::Global)));
    }
    mixer.enable_live_budget();
    drop(mixer.befehl(SeqBefehl::Start.an(Seqadresse::Global)));
    let mut block = vec![0.0f32; BLOCK * 2];
    for _ in 0..100 {
        mixer.rendere(&mut block, 2);
    }
    let mut zeiten = Vec::with_capacity(256);
    let mut spitze = 0.0f32;
    for _ in 0..256 {
        let start = Instant::now();
        mixer.rendere(black_box(&mut block), 2);
        zeiten.push(start.elapsed().as_nanos() as u64);
        spitze = block.iter().fold(spitze, |m, x| m.max(x.abs()));
    }
    assert!(spitze > 0.0, "gemessen wurde Stille");
    zeiten.sort_unstable();
    let mittel = zeiten.iter().sum::<u64>() as f64 / zeiten.len() as f64;
    let (stimmen, klau) = mixer.live_voice_snapshot();
    eprintln!(
        "PROBE_GESAMT kanaele=16 sequenzer=17 effekte=32 routen=16 stimmen={stimmen} klau={klau} frames={BLOCK} rate=48000 bloecke=256 mean_ns={mittel:.0} p50_ns={} p99_ns={} max_ns={} mean_period_pct={:.3} p99_period_pct={:.3}",
        zeiten[128],
        zeiten[253],
        zeiten[255],
        mittel / 100_000.0,
        zeiten[253] as f64 / 100_000.0
    );
}

#[test]
fn abgeschalteter_deckkanal_friert_die_umbau_blende_nicht_ein() {
    let mut mixer = Mixer::neu(48_000.0);
    let f = Effektfolge::vorbereiten(&[saettigung()], 48_000, 128.0, 1, std::sync::Arc::default())
        .unwrap();
    let deck = DeckId::neu(15).unwrap();
    drop(mixer.befehl(AudioBefehl::EffektfolgeSetzen(EffektZiel::Deck { deck }, f)));
    let mut block = [0.0; 960];
    for _ in 0..4 {
        mixer.rendere(&mut block, 2);
    }
    // Ein frischer Mixer und der letzte Kanal ohne Quelle liefern exakt Stille.
    assert!(block.iter().all(|x| *x == 0.0));
    let leer = Effektfolge::vorbereiten(&[], 48_000, 128.0, 2, std::sync::Arc::default()).unwrap();
    drop(mixer.befehl(AudioBefehl::EffektfolgeSetzen(
        EffektZiel::Deck { deck },
        leer,
    )));
    for _ in 0..4 {
        mixer.rendere(&mut block, 2);
    }
    assert!(mixer.effektfolgen_abfall().is_some());
}

/// Ein echter Callback samt Befehls- und Müllring: kein Start, auch Stimme 8
/// außerhalb der aktiven Stimmen und Deck P außerhalb der aktiven Kanäle.
#[test]
fn umbau_im_stand_wird_quittiert_und_zweiter_umbau_geht() {
    use super::callback::{AudioCallback, Aufnahmeabgriff};
    use super::engine::Abfall;
    use std::sync::{Arc, atomic::AtomicBool, atomic::AtomicU64, atomic::Ordering};

    for rate in [8_000, 48_000, 192_000] {
        for frames in [1, 64, 480] {
            for seq_deck in [None, Some(DeckId::A), Some(DeckId::neu(15).unwrap())] {
                for stimme in [0, 7] {
                    let (mut sender, empfaenger) = rtrb::RingBuffer::new(8);
                    let (muell, mut abfall) = rtrb::RingBuffer::new(8);
                    let (_monitor, mithoeren) = rtrb::RingBuffer::new(2);
                    let (aufnahme, _leser) = rtrb::RingBuffer::new(2);
                    let mut callback = AudioCallback::neu(
                        rate as f32,
                        2,
                        empfaenger,
                        muell,
                        mithoeren,
                        Arc::default(),
                        None,
                        Aufnahmeabgriff {
                            puffer: aufnahme,
                            an: Arc::new(AtomicBool::new(false)),
                            grenze: Arc::default(),
                            verworfen: Arc::new(AtomicU64::new(0)),
                        },
                    )
                    .mit_regler_profil(73, rate);
                    if let Some(deck) = seq_deck {
                        sender
                            .push(AudioBefehl::SeqDeckSetzen(
                                deck,
                                Some(Box::new(super::Sequenzer::neu(rate as f32))),
                            ))
                            .unwrap();
                    }
                    let mut pcm = [0.0; 960];
                    callback.fuelle(&mut pcm);
                    let quittung = Arc::new(super::EffektQuittung::default());
                    for revision in 1..=4 {
                        let effekte = if revision % 2 == 0 {
                            vec![saettigung()]
                        } else {
                            Vec::new()
                        };
                        let folge = Effektfolge::vorbereiten(
                            &effekte,
                            rate,
                            128.0,
                            revision,
                            quittung.clone(),
                        )
                        .unwrap();
                        sender
                            .push(AudioBefehl::EffektfolgeSetzen(
                                EffektZiel::Stimme { seq_deck, stimme },
                                folge,
                            ))
                            .unwrap();
                        crate::haufenzaehler::nullen();
                        callback.fuelle(&mut pcm[..frames * 2]);
                        let heap = (
                            crate::haufenzaehler::rufe(),
                            crate::haufenzaehler::freigegeben(),
                        );
                        assert_eq!(heap, (0, 0), "Umbau bleibt ohne Haufenaufruf");
                        assert_eq!(
                            quittung.revision.load(Ordering::Acquire),
                            revision,
                            "Stand: {rate} Hz, {frames} Frames, {seq_deck:?}, Stimme {stimme}"
                        );
                        assert_eq!(quittung.stream.load(Ordering::Relaxed), 73);
                        assert!(pcm[..frames * 2].iter().all(|s| *s == 0.0));
                        // Der nächste Block holt den alten Kasten ab. Sein Drop
                        // liegt hier im Test-Steuerpfad, außerhalb der Messung.
                        crate::haufenzaehler::nullen();
                        callback.fuelle(&mut pcm[..frames * 2]);
                        let heap = (
                            crate::haufenzaehler::rufe(),
                            crate::haufenzaehler::freigegeben(),
                        );
                        assert_eq!(heap, (0, 0), "Müllübergabe bleibt ohne Haufenaufruf");
                        if revision > 1 {
                            assert!(matches!(abfall.pop(), Ok(Abfall::Effektfolge(_))));
                        }
                        assert!(abfall.pop().is_err(), "genau ein verdrängter Kasten");
                        for _ in 0..(rate / 24_000 + 1) {
                            callback.fuelle(&mut pcm);
                        }
                    }
                }
            }
        }
    }
}

#[test]
fn laufendes_raster_und_klaviatur_im_stand_blenden_den_umbau() {
    use std::sync::{Arc, atomic::Ordering};
    for keyboard in [false, true] {
        let quittung = Arc::new(super::EffektQuittung::default());
        let bau = || {
            let mut seq = super::Sequenzer::neu(48_000.0);
            let leer = Effektfolge::vorbereiten(&[], 48_000, 128.0, 1, quittung.clone()).unwrap();
            assert!(seq.setze_effektfolge(0, leer).is_none());
            if keyboard {
                seq.setze_klang(Stimme::Kick, super::Klangart::Pad);
                seq.spiele_note(Stimme::Kick, 60, 1.0);
            } else {
                seq.setze_schritt(Stimme::Kick, 0, true);
                seq.starte();
            }
            seq
        };
        let (mut seq, mut ohne) = (bau(), bau());
        let peak = (0..2000)
            .map(|_| {
                ohne.naechstes();
                seq.naechstes().abs()
            })
            .fold(0.0f32, f32::max);
        assert_eq!(seq.laeuft(), !keyboard);
        assert!(peak > 0.001, "die Spur klingt tatsächlich");
        let neu =
            Effektfolge::vorbereiten(&[saettigung()], 48_000, 128.0, 2, quittung.clone()).unwrap();
        crate::haufenzaehler::nullen();
        let zurueck = seq.setze_effektfolge(0, neu);
        assert_eq!(seq.naechstes().to_bits(), ohne.naechstes().to_bits());
        let mut anders = 0.0f32;
        for _ in 0..1100 {
            anders = anders.max((seq.naechstes() - ohne.naechstes()).abs());
        }
        let heap = (
            crate::haufenzaehler::rufe(),
            crate::haufenzaehler::freigegeben(),
        );
        assert_eq!(heap, (0, 0));
        assert!(zurueck.is_none());
        assert!(anders > 1e-3, "der neue Effekt klingt ({anders})");
        assert_eq!(quittung.revision.load(Ordering::Acquire), 2);
        assert!(seq.effektfolgen_abfall().is_some());
    }
}

/// Die Verzerrerkette mit ihren Vorgaben.
fn verzerrer(mix: f64) -> Effect {
    Effect {
        id: ObjectId("fx:verzerrer".into()),
        kind: EffectKind::DistortionChain,
        enabled: true,
        bypassed: false,
        mix,
        beats: 1.0,
        length: 0.5,
        damping: 0.5,
        parameters: crate::projekt::effekt_parameter::default_effekt_parameter(
            EffectKind::DistortionChain,
        ),
    }
}

/// Ohne die Verzerrerkette bleibt alles Bit für Bit, mit ihr ist sie hörbar: eine Stimme im ganzen
/// Mixer ohne Folge, mit einer Kette bei Mischung 0 (nicht gebaut, wie jeder Vollsignal-Insert) und bei
/// 0,8.
#[test]
fn verzerrer_nullmix_bleibt_bitgleich_und_die_kette_erreicht_den_ausgang() {
    let render = |mix: Option<f64>| {
        let mut mixer = Mixer::neu(48_000.0);
        if let Some(mix) = mix {
            let f = Effektfolge::vorbereiten(
                &[verzerrer(mix)],
                48_000,
                128.0,
                1,
                std::sync::Arc::default(),
            )
            .unwrap();
            drop(mixer.befehl(AudioBefehl::EffektfolgeSetzen(
                EffektZiel::Stimme {
                    seq_deck: None,
                    stimme: 0,
                },
                f,
            )));
        }
        drop(mixer.befehl(SeqBefehl::Schritt(Stimme::Kick, 0, true).an(Seqadresse::Global)));
        drop(mixer.befehl(SeqBefehl::Start.an(Seqadresse::Global)));
        let mut pcm = vec![0.0; 48_000 * 2];
        for block in pcm.chunks_mut(480 * 2) {
            mixer.rendere(block, 2);
        }
        pcm
    };
    let trocken = render(None);
    let neutral = render(Some(0.0));
    let nass = render(Some(0.8));
    assert!(
        trocken.iter().any(|x| x.abs() > 0.001),
        "Fixture muss klingen"
    );
    assert!(
        trocken
            .iter()
            .zip(&neutral)
            .all(|(a, b)| a.to_bits() == b.to_bits()),
        "Mischung 0: kein Bau, Bit für Bit trocken"
    );
    assert!(
        trocken.iter().zip(&nass).any(|(a, b)| (a - b).abs() > 1e-4),
        "die Kette muss den Ausgang erreichen"
    );
}

/// Live = Tat = Render-Setter, und die Kette mischt selbst: Ein Live-Wert (`effekt_live`) wirkt Bit für Bit wie
/// derselbe Wert über die direkten Setter des Gruppenbusses (`effekt_parameter`, `effekt_mix`) — beide rampen in der
/// Kette. Der Kanal vor dem Fader ist genau die Kette (kein äußeres Trocken/Nass gegen ihre Latenz). Kontrolle: ohne
/// den Wert klingt es anders.
#[test]
fn verzerrer_live_wert_wirkt_wie_der_direkte_setter_und_der_kanal_ist_die_kette() {
    use super::arrangementkanal::KanonischerKanal;
    let e = verzerrer(0.8);
    let kanal = crate::projekt::ChannelSettings {
        effects: vec![e.clone()],
        ..Default::default()
    };
    let neu = || KanonischerKanal::neu(&kanal, 48_000, 120.0).unwrap();
    let (mut live, mut tat, mut ohne) = (neu(), neu(), neu());
    let mut werte = super::dsp::verzerrer_vorgaben();
    werte[super::dsp::VERZERRER_MIX] = 0.8;
    let mut kette = super::dsp::DistortionChain::neu(48_000, &werte);
    let zerrung = super::effekt_live_kennung("distortionDb").unwrap();
    let (mut abweichung, mut kette_gleich) = (0.0f32, true);
    for i in 0..48_000usize {
        if i == 4_800 {
            live.effekt_live(0, zerrung, 33.0, true);
            tat.effekt_parameter(&e.id, "distortionDb", 33.0);
        }
        // Ein zweiter Wert derselben Hand 33 ms später: Die Kette rampt selbst, keine Live-Rampe der Effektfolge
        // davor — sonst käme er als Folge von Zwischenzielen an und wiche hier vom direkten Setter ab.
        if i == 6_400 {
            live.effekt_live(0, zerrung, 20.0, true);
            tat.effekt_parameter(&e.id, "distortionDb", 20.0);
        }
        if i == 24_000 {
            live.effekt_live(0, super::effektfolge::LIVE_MIX, 0.3, true);
            assert!(tat.effekt_mix(&e.id, 0.3));
        }
        let t = i as f32 / 48_000.0;
        let x = 0.4 * (2.0 * ((t * 55.0) % 1.0) - 1.0);
        let a = live.schritt_vor_fader(x, x);
        let b = tat.schritt_vor_fader(x, x);
        assert_eq!(
            (a.0.to_bits(), a.1.to_bits()),
            (b.0.to_bits(), b.1.to_bits()),
            "Frame {i}"
        );
        let c = ohne.schritt_vor_fader(x, x);
        abweichung = abweichung.max((a.0 - c.0).abs());
        if i < 4_800 {
            let k = kette.schritt(x, x);
            kette_gleich &= k.0.to_bits() == c.0.to_bits() && k.1.to_bits() == c.1.to_bits();
        }
    }
    assert!(
        kette_gleich,
        "der Kanal vor dem Fader ist Bit für Bit die Kette"
    );
    assert!(
        abweichung > 1e-3,
        "Kontrolle: Zerrung und Mischung müssen wirken"
    );
}

/// Das Rezept „Knurrend“ auf einem Verzerrer: Mischung 0,6, Zerrung 33 dB, Härte 0,6, Glanz 4500 Hz.
const KNURREND: [(&str, f64); 3] = [
    ("distortionDb", 33.0),
    ("hardness", 0.6),
    ("toneHz", 4_500.0),
];

/// Ein Charon-artiger Eingang: Säge auf 55 Hz in Sechzehnteln (120 BPM), jede mit kurzer Hüllkurve.
fn saege_in_sechzehnteln(i: usize) -> f32 {
    let t = i as f32 / 48_000.0;
    let in_note = (i % 6_000) as f32 / 48_000.0;
    let huelle = (-in_note / 0.04).exp();
    0.4 * huelle * (2.0 * ((t * 55.0) % 1.0) - 1.0)
}

/// Live-Werte enden Bit für Bit im Kanal des Renders: Die gebaute Folge einer Stimme trägt den Verzerrer mit den
/// Vorgaben; Mischung und die Werte von „Knurrend“ kommen als Live-Werte (`KanalFolge::live_wert`, der Weg von
/// `effektParam`). Nach einer Pause, länger als ihre Rampe (30 ms) und als die Ruhe der Kette (0,25 s), rechnet die
/// Folge Bit für Bit wie der kanonische Kanal, den der Render mit „Knurrend“ im Projekt baut (`KanonischerKanal::neu`,
/// wie `StereoInstrumentMix`). Kontrolle: Ohne die Live-Werte weicht sie ab, sobald Ton kommt.
#[test]
fn verzerrer_live_werte_enden_bitgleich_im_kanal_des_renders() {
    use super::arrangementkanal::KanonischerKanal;
    use super::effektfolge::{KanalFolge, LIVE_MIX};
    let mut knurrend = verzerrer(0.6);
    for (name, wert) in KNURREND {
        knurrend
            .parameters
            .insert(name.into(), serde_json::json!(wert));
    }
    let kanal = crate::projekt::ChannelSettings {
        effects: vec![knurrend],
        ..Default::default()
    };
    let lauf = |live_werte: bool| {
        let mut folge = KanalFolge::default();
        let vorgaben = Effektfolge::vorbereiten(
            &[verzerrer(0.8)],
            48_000,
            120.0,
            1,
            std::sync::Arc::default(),
        )
        .unwrap();
        assert!(folge.replace_silent(vorgaben).is_none());
        if live_werte {
            // Werte der Hand; an der Kette gehen sie ohne Live-Rampe direkt zu ihr.
            folge.live_wert(1, 0, LIVE_MIX, 0.6, true);
            for (name, wert) in KNURREND {
                folge.live_wert(
                    1,
                    0,
                    super::effekt_live_kennung(name).unwrap(),
                    wert as f32,
                    true,
                );
            }
        }
        let mut render = KanonischerKanal::neu(&kanal, 48_000, 120.0).unwrap();
        let (mut gleich, mut abweichung) = (true, 0.0f32);
        for i in 0..48_000usize {
            // 0,3 s Stille (Rampe und Ruhe), dann Ton.
            let x = if i < 14_400 {
                0.0
            } else {
                saege_in_sechzehnteln(i)
            };
            let a = folge.schritt(x, x);
            let b = render.schritt_vor_fader(x, x);
            gleich &= a.0.to_bits() == b.0.to_bits() && a.1.to_bits() == b.1.to_bits();
            abweichung = abweichung.max((a.0 - b.0).abs());
        }
        (gleich, abweichung)
    };
    let (gleich, abweichung) = lauf(true);
    assert!(
        gleich,
        "mit den Live-Werten Bit für Bit der Kanal des Renders (grösste Abweichung {abweichung})"
    );
    let (gleich, abweichung) = lauf(false);
    assert!(
        !gleich && abweichung > 1e-3,
        "Kontrolle: ohne die Live-Werte klingt die Folge anders ({abweichung})"
    );
}

/// Im Callback keine Allokation: eine Sequenzerstimme mit Verzerrer im ganzen Mixer, auf jedem Sechzehntel
/// angeschlagen, dazu je Block ein Live-Wert (Zerrung im 10-ms-Takt, wie eine Hand am Regler).
#[test]
fn verzerrer_auf_einer_stimme_allokiert_im_callback_nicht() {
    let ziel = EffektZiel::Stimme {
        seq_deck: None,
        stimme: 3,
    };
    let mut mixer = Mixer::neu(48_000.0);
    let folge = Effektfolge::vorbereiten(
        &[verzerrer(0.8)],
        48_000,
        128.0,
        1,
        std::sync::Arc::default(),
    )
    .unwrap();
    assert!(
        mixer
            .befehl(AudioBefehl::EffektfolgeSetzen(ziel, folge))
            .is_none()
    );
    for schritt in 0..16 {
        drop(mixer.befehl(SeqBefehl::Schritt(Stimme::Bass, schritt, true).an(Seqadresse::Global)));
    }
    drop(mixer.befehl(SeqBefehl::Start.an(Seqadresse::Global)));
    let mut block = vec![0.0f32; 480 * 2];
    for _ in 0..20 {
        mixer.rendere(&mut block, 2);
    }
    let zerrung = super::effekt_live_kennung("distortionDb").unwrap();
    let mut spitze = 0.0f32;
    crate::haufenzaehler::nullen();
    for i in 0..200u16 {
        let wert = AudioBefehl::EffektParam {
            ziel,
            revision: 1,
            index: 0,
            kennung: zerrung,
            wert: 18.0 + f32::from(i % 20),
            gleiten: true,
        };
        assert!(mixer.befehl(wert).is_none());
        mixer.rendere(&mut block, 2);
        spitze = block.iter().fold(spitze, |m, x| m.max(x.abs()));
    }
    let haufen = (
        crate::haufenzaehler::rufe(),
        crate::haufenzaehler::freigegeben(),
    );
    assert_eq!(haufen, (0, 0), "Allokationen und Freigaben im Callback");
    assert!(spitze > 1e-3, "Kontrolle gegen Stille: Spitze {spitze}");
    crate::haufenzaehler::nullen();
    drop(std::hint::black_box(vec![1u8; 64]));
    assert!(
        crate::haufenzaehler::rufe() > 0,
        "Kontrolle: der Zähler sieht eine Allokation"
    );
}

/// Die Bewegung: `mode`, `stages` und eigene Werte über den Vorgaben.
fn bewegung(mix: f64, mode: &str, stages: u8, werte: &[(&str, f64)]) -> Effect {
    let mut parameters =
        crate::projekt::effekt_parameter::default_effekt_parameter(EffectKind::Movement);
    parameters.insert("mode".into(), serde_json::json!(mode));
    parameters.insert("stages".into(), serde_json::json!(stages));
    for &(name, wert) in werte {
        parameters.insert(name.into(), serde_json::json!(wert));
    }
    Effect {
        id: ObjectId("fx:bewegung".into()),
        kind: EffectKind::Movement,
        parameters,
        ..verzerrer(mix)
    }
}

const BEWEGUNGEN: [(&str, u8); 5] = [
    ("chorus", 2),
    ("ensemble", 2),
    ("phaser", 8),
    ("flanger", 2),
    ("tremolo", 2),
];

fn folge_auf_die_kick(mixer: &mut Mixer, e: Effect) {
    let folge =
        Effektfolge::vorbereiten(&[e], 48_000, 128.0, 1, std::sync::Arc::default()).unwrap();
    drop(mixer.befehl(AudioBefehl::EffektfolgeSetzen(
        EffektZiel::Stimme {
            seq_deck: None,
            stimme: 0,
        },
        folge,
    )));
}

/// Ein Mixer mit einer Kick auf der Eins; die Folge liegt auf ihrer Stimme.
fn kick_mit(effekt: Option<Effect>) -> Mixer {
    let mut mixer = Mixer::neu(48_000.0);
    if let Some(e) = effekt {
        folge_auf_die_kick(&mut mixer, e);
    }
    drop(mixer.befehl(SeqBefehl::Schritt(Stimme::Kick, 0, true).an(Seqadresse::Global)));
    mixer
}

fn sekunden(mixer: &mut Mixer, wie_viele: usize) -> Vec<f32> {
    let mut pcm = vec![0.0; wie_viele * 48_000 * 2];
    for block in pcm.chunks_mut(480 * 2) {
        mixer.rendere(block, 2);
    }
    pcm
}

fn bits(pcm: &[f32]) -> Vec<u32> {
    pcm.iter().map(|x| x.to_bits()).collect()
}

/// Ohne sie Bit für Bit, mit ihr hörbar — und zweimal Start klingt zweimal gleich: im ganzen Mixer bei Mischung 0
/// (nicht gebaut), bei 0,5 je Art, und nach Halt und Pause ein zweiter Lauf, der auch bei frei laufender Schwingung
/// Bit für Bit wie eine frische Bewegung beginnt. Verglichen wird bei gleicher Vorgeschichte der Kick, weil sie ihre
/// Phase über den Anschlag behält. Kontrolle: Weiterlaufen ohne Neustart klingt anders.
#[test]
fn bewegung_ist_bei_nullmix_bitgleich_und_jeder_start_klingt_gleich() {
    let start = || SeqBefehl::Start.an(Seqadresse::Global);
    let mut ohne = kick_mit(None);
    drop(ohne.befehl(start()));
    let trocken = sekunden(&mut ohne, 2);
    assert!(trocken.iter().any(|x| x.abs() > 0.001), "Fixture klingt");
    let mut null = kick_mit(Some(bewegung(0.0, "chorus", 2, &[])));
    drop(null.befehl(start()));
    assert_eq!(bits(&trocken), bits(&sekunden(&mut null, 2)), "Mischung 0");
    let halt = || SeqBefehl::Stop.an(Seqadresse::Global);
    for (mode, stages) in BEWEGUNGEN {
        let e = || bewegung(0.5, mode, stages, &[("rateHz", 0.37)]);
        let mut mixer = kick_mit(Some(e()));
        drop(mixer.befehl(start()));
        let erster = sekunden(&mut mixer, 2);
        assert!(
            erster
                .iter()
                .zip(&trocken)
                .any(|(a, b)| (a - b).abs() > 1e-4),
            "{mode}: erreicht den Ausgang"
        );
        let weiter = sekunden(&mut mixer, 2);
        assert_ne!(bits(&erster), bits(&weiter), "Kontrolle {mode}");
        drop(mixer.befehl(halt()));
        let rest = sekunden(&mut mixer, 3);
        assert!(
            rest[rest.len() - 960..].iter().all(|x| *x == 0.0),
            "{mode}: Stille"
        );
        drop(mixer.befehl(start()));
        let zweiter = sekunden(&mut mixer, 2);
        // Dieselbe Kick ohne Effekt durch dieselbe Zeit, erst in der Pause kommt eine unbenutzte Bewegung dazu.
        let mut frisch = kick_mit(None);
        drop(frisch.befehl(start()));
        let _ = sekunden(&mut frisch, 4);
        drop(frisch.befehl(halt()));
        let _ = sekunden(&mut frisch, 2);
        folge_auf_die_kick(&mut frisch, e());
        let _ = sekunden(&mut frisch, 1);
        drop(frisch.befehl(start()));
        assert_eq!(
            bits(&zweiter),
            bits(&sekunden(&mut frisch, 2)),
            "{mode}: zweiter Start"
        );
    }
}

/// Live-Werte enden Bit für Bit im Kanal des Renders, wie bei der Verzerrerkette: alle fünf Regler und die
/// Mischung kommen als Werte der Hand, danach klingt die Folge wie der Kanal, den der Render mit diesen Werten baut.
/// Kontrolle: ohne sie klingt sie anders.
#[test]
fn bewegung_live_werte_enden_bitgleich_im_kanal_des_renders() {
    use super::arrangementkanal::KanonischerKanal;
    use super::effektfolge::{KanalFolge, LIVE_MIX};
    let ziel = [
        ("rateHz", 2.3),
        ("rateBeats", 0.0),
        ("depth", 0.4),
        ("width", 0.35),
        ("color", -0.55),
    ];
    for (mode, stages) in BEWEGUNGEN {
        let kanal = crate::projekt::ChannelSettings {
            effects: vec![bewegung(0.8, mode, stages, &ziel)],
            ..Default::default()
        };
        let lauf = |live: bool| {
            let mut folge = KanalFolge::default();
            // Die Vorgabe läuft im Takt: Auch dieser Wechsel muss ankommen.
            let vorgabe = bewegung(0.5, mode, stages, &[("rateBeats", 4.0)]);
            let gebaut =
                Effektfolge::vorbereiten(&[vorgabe], 48_000, 120.0, 1, std::sync::Arc::default())
                    .unwrap();
            assert!(folge.replace_silent(gebaut).is_none());
            if live {
                folge.live_wert(1, 0, LIVE_MIX, 0.8, true);
                for (name, wert) in ziel {
                    let kennung = super::effekt_live_kennung(name).unwrap();
                    folge.live_wert(1, 0, kennung, wert as f32, true);
                }
            }
            // Stille: Rampen und Glätter kommen an. Danach beginnt der Lauf.
            for _ in 0..14_400 {
                folge.schritt(0.0, 0.0);
            }
            folge.lauf_beginnt();
            let mut render = KanonischerKanal::neu(&kanal, 48_000, 120.0).unwrap();
            (0..48_000usize)
                .map(|i| {
                    let x = saege_in_sechzehnteln(i);
                    let (a, b) = (folge.schritt(x, -x), render.schritt_vor_fader(x, -x));
                    (a.0 - b.0).abs().max((a.1 - b.1).abs())
                })
                .fold(0.0f32, f32::max)
        };
        assert_eq!(lauf(true), 0.0, "{mode}: Bit für Bit der Kanal des Renders");
        let ohne = lauf(false);
        assert!(ohne > 1e-3, "Kontrolle {mode}: {ohne}");
    }
}

/// Im Callback keine Allokation: jede Art auf einer Stimme im laufenden Mixer, im Takt und mit einer Hand an
/// jedem Regler. Kontrolle: Der Zähler sieht den Bau der Folge, und die Stimme klingt.
#[test]
fn bewegung_auf_einer_stimme_allokiert_im_callback_nicht() {
    let ziel = EffektZiel::Stimme {
        seq_deck: None,
        stimme: 0,
    };
    for (mode, stages) in BEWEGUNGEN {
        crate::haufenzaehler::nullen();
        let mut mixer = kick_mit(Some(bewegung(0.5, mode, stages, &[("rateBeats", 1.0)])));
        assert!(crate::haufenzaehler::rufe() > 0, "Kontrolle {mode}");
        drop(mixer.befehl(SeqBefehl::Start.an(Seqadresse::Global)));
        let mut block = vec![0.0f32; 480 * 2];
        for _ in 0..20 {
            mixer.rendere(&mut block, 2);
        }
        let mut spitze = 0.0f32;
        crate::haufenzaehler::nullen();
        for i in 0..200u16 {
            for kennung in [super::effektfolge::LIVE_MIX, 21, 22, 23, 24, 25] {
                let wert = AudioBefehl::EffektParam {
                    ziel,
                    revision: 1,
                    index: 0,
                    kennung,
                    wert: 0.25 + f32::from(i % 20) / 40.0,
                    gleiten: true,
                };
                assert!(mixer.befehl(wert).is_none());
            }
            mixer.rendere(&mut block, 2);
            spitze = block.iter().fold(spitze, |m, x| m.max(x.abs()));
        }
        let haufen = (
            crate::haufenzaehler::rufe(),
            crate::haufenzaehler::freigegeben(),
        );
        assert_eq!(haufen, (0, 0), "{mode}: Allokationen und Freigaben");
        assert!(spitze > 1e-3, "{mode}: Spitze {spitze}");
    }
}

/// Im Takt zählt die Lage im Stück: Ein Lauf, den die Zeitlinie bei Schlag 2 beginnt, klingt wie einer, der einen
/// ganzen Umlauf (4 Schläge) später beginnt, Bit für Bit. Kontrolle: Ein Beginn bei Schlag 0 klingt anders.
#[test]
fn bewegung_im_takt_beginnt_an_der_lage_der_zeitlinie() {
    let lauf = |anfang: f64| -> Vec<u32> {
        let mut seq = super::Sequenzer::neu(48_000.0);
        let folge = Effektfolge::vorbereiten(
            &[bewegung(1.0, "tremolo", 2, &[("rateBeats", 4.0)])],
            48_000,
            128.0,
            1,
            std::sync::Arc::default(),
        )
        .unwrap();
        assert!(seq.setze_effektfolge(0, folge).is_none());
        seq.setze_schritt(Stimme::Kick, 0, true);
        seq.starte();
        (0..24_000u64)
            .map(|i| {
                if i % 480 == 0 {
                    // Der Anker kommt mit dem Paket des Blocks: der Schlag an seinem ersten Frame.
                    seq.lage_der_zeitlinie(
                        7,
                        i,
                        Some((anfang + i as f64 * 128.0 / 2_880_000.0, i)),
                    );
                }
                seq.naechstes_stereo().0.to_bits()
            })
            .collect()
    };
    let zwei = lauf(2.0);
    assert!(zwei.iter().any(|b| f32::from_bits(*b).abs() > 1e-3));
    assert_eq!(zwei, lauf(6.0));
    assert_ne!(zwei, lauf(0.0), "Kontrolle");
}

/// Angehalten steht kein Akkord, an der Spur wie im Kanal eines Decks: Eine Viertelsekunde später ist der
/// Klangkörper still. Kontrolle: Kommt nur kein Ton mehr nach, klingt er weiter.
#[test]
fn stopp_und_pause_daempfen_den_klangkoerper() {
    let lege = |mixer: &mut Mixer, ziel: EffektZiel| {
        let saiten = crate::projekt::spureffekte::effekt_fuer_test(
            EffectKind::Resonator,
            1.0,
            &[("decayS", 4.0)],
            &[],
        );
        let folge =
            Effektfolge::vorbereiten(&[saiten], 48_000, 128.0, 1, std::sync::Arc::default())
                .unwrap();
        drop(mixer.befehl(AudioBefehl::EffektfolgeSetzen(ziel, folge)));
    };
    // Die Spitze in der Zehntelsekunde, die eine Viertelsekunde später beginnt.
    let danach = |mixer: &mut Mixer| {
        let mut block = vec![0.0f32; 480 * 2];
        let mut spitze = 0.0f32;
        for nr in 0..35 {
            mixer.rendere(&mut block, 2);
            if nr >= 25 {
                spitze = block.iter().fold(spitze, |m, x| m.max(x.abs()));
            }
        }
        spitze
    };
    for stopp in [true, false] {
        let mut mixer = Mixer::neu(48_000.0);
        let spur = EffektZiel::Stimme {
            seq_deck: None,
            stimme: 1,
        };
        lege(&mut mixer, spur);
        drop(mixer.befehl(SeqBefehl::Schritt(Stimme::Snare, 0, true).an(Seqadresse::Global)));
        drop(mixer.befehl(SeqBefehl::Start.an(Seqadresse::Global)));
        sekunden(&mut mixer, 1);
        let ende = if stopp {
            SeqBefehl::Stop
        } else {
            SeqBefehl::Schritt(Stimme::Snare, 0, false)
        };
        drop(mixer.befehl(ende.an(Seqadresse::Global)));
        let rest = danach(&mut mixer);
        assert_eq!(rest < 1e-5, stopp, "Spur, Stopp {stopp}: {rest}");
    }
    let mut saat = 1u32;
    let pcm: Vec<f32> = (0..48_000)
        .flat_map(|_| {
            saat = saat.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            [0.2 * (saat as i32 as f32 / 2_147_483_648.0); 2]
        })
        .collect();
    let track = std::sync::Arc::new(crate::decode::TrackPuffer::fuer_test(
        pcm.into_boxed_slice(),
        2,
        48_000,
        48_000,
    ));
    for fall in ["Pause", "Stopp", "Cue", "der Track ist zu Ende"] {
        let mut mixer = Mixer::neu(48_000.0);
        lege(&mut mixer, EffektZiel::Deck { deck: DeckId::A });
        drop(mixer.befehl(AudioBefehl::DeckLade(DeckId::A, track.clone())));
        drop(mixer.befehl(AudioBefehl::DeckGainDb(DeckId::A, 0.0)));
        drop(mixer.befehl(AudioBefehl::DeckPlay(DeckId::A)));
        let mut block = vec![0.0f32; 480 * 2];
        for _ in 0..98 {
            mixer.rendere(&mut block, 2);
        }
        assert!(block.iter().any(|x| x.abs() > 1e-3), "{fall}: Fixture");
        match fall {
            "Pause" => drop(mixer.befehl(AudioBefehl::DeckPause(DeckId::A))),
            "Stopp" => drop(mixer.befehl(AudioBefehl::DeckStop(DeckId::A))),
            "Cue" => drop(mixer.befehl(AudioBefehl::DeckStopBei(DeckId::A, 12_000))),
            _ => {}
        }
        let rest = danach(&mut mixer);
        assert_eq!(rest < 1e-5, !fall.starts_with("der"), "{fall}: {rest}");
    }
}
