use super::*;
use crate::projekt::{Effect, EffectKind, ObjectId, Parameters};

/// Ein Echo mit hörbarer Fahne für die Effektfolge einer Spur: volle Mischung, ein Viertelschlag, halbe Rückkopplung.
fn fahnen_echo(id: &str) -> Effect {
    Effect {
        id: ObjectId(id.into()),
        kind: EffectKind::Echo,
        enabled: true,
        bypassed: false,
        mix: 1.0,
        beats: 0.25,
        length: 0.5,
        damping: 0.1,
        parameters: Parameters::new(),
    }
}

fn folge(effekte: &[Effect]) -> Box<crate::audio::Effektfolge> {
    crate::audio::Effektfolge::vorbereiten(effekte, 48_000, 128.0, 1, std::sync::Arc::default())
        .expect("gültige Testfolge")
}

/// Wie der Callback: `saeubere` einmal je 480 Frames, dann der Frame.
fn rechne(seq: &mut Sequenzer, frames: usize, mut je_frame: impl FnMut(&Sequenzer, f32)) {
    for n in 0..frames {
        if n % 480 == 0 {
            seq.saeubere();
        }
        let y = seq.naechstes();
        je_frame(seq, y);
    }
}

/// Eine geschlossene HiHat mit Echo auf ihrer Spur schlägt einmal an; sie ruht nach rund 0,1 s, die erste
/// Wiederholung kommt nach 0,117 s. Wenn die HiHat ruht, klingt die Fahne noch (über 1e-3); erst danach fällt das Bit
/// der Spur, und von dort an ist der Ausgang exakt null, ohne Stufe (der letzte Wert davor liegt unter 1e-6). Danach
/// ruht der Sequenzer.
#[test]
fn echofahne_klingt_nach_dem_klang_weiter_und_endet_sauber() {
    let spur = Stimme::HiHat;
    let bit = 1u64 << spur.index();
    let lauf = |mutant: bool| {
        FOLGE_NICHT_IN_DER_RUHE.with(|c| c.set(mutant));
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_bpm(128.0);
        assert!(
            seq.setze_effektfolge(spur.index(), folge(&[fahnen_echo("fx:z1")]))
                .is_none()
        );
        assert_ne!(seq.render_mask & bit, 0, "die Effektfolge weckt ihre Spur");
        seq.setze_schritt(spur, 0, true);
        seq.starte();
        let mut pcm = vec![seq.naechstes()];
        seq.halte_an();
        let mut klang_aus = None;
        let mut bit_aus = None;
        rechne(&mut seq, 48_000 * 8, |s, y| {
            let n = pcm.len();
            pcm.push(y);
            if klang_aus.is_none() && s.spur.klaenge[spur.index()].ruht() {
                klang_aus = Some(n);
            }
            if klang_aus.is_some() && bit_aus.is_none() && s.render_mask & bit == 0 {
                bit_aus = Some(n);
            }
        });
        let ruht = seq.ruht();
        FOLGE_NICHT_IN_DER_RUHE.with(|c| c.set(false));
        (pcm, klang_aus.expect("die HiHat klingt aus"), bit_aus, ruht)
    };
    let (pcm, klang_aus, bit_aus, ruht) = lauf(false);
    let fahne = pcm[klang_aus..].iter().fold(0.0f32, |m, y| m.max(y.abs()));
    assert!(
        fahne > 1e-3,
        "nach dem Klang klingt keine Fahne mehr ({fahne})"
    );
    let aus = bit_aus.expect("die Spur fällt nie aus der Maske");
    assert!(aus > klang_aus, "die Spur ruhte vor ihrer Fahne");
    assert!(
        pcm[aus - 1].abs() < 1e-6,
        "Stufe beim Übergang in die Ruhe: {}",
        pcm[aus - 1]
    );
    assert!(
        pcm[aus..].iter().all(|y| *y == 0.0),
        "nach dem Bit klingt noch etwas"
    );
    assert!(
        ruht,
        "der Sequenzer findet nach der Fahne nicht in die Ruhe"
    );

    let (pcm, klang_aus, _, ruht) = lauf(true);
    let fahne = pcm[klang_aus + 1..]
        .iter()
        .fold(0.0f32, |m, y| m.max(y.abs()));
    assert_eq!(
        fahne, 0.0,
        "Kontrolle: Der Mutant schnitt die Fahne nicht ab — dann sähe der Test den Fehler nicht"
    );
    assert!(!ruht, "Kontrolle: Der Mutant fand in die Ruhe");
}

/// Ein Szenario über alle Quellen und Weckwege, deterministisch, für `n` Spuren: jede Klangart, versetzte
/// Schritte, eine Ratsche, ein aktiver Kanalzug, ein Filter, ein Send ins Effektpaar, eine Effektfolge, ein
/// Gainsprung, eine Noteninstanz mit Note-Off, ein Klangwechsel unter Ton und ein Filterartwechsel.
fn szenario(n: usize, frames: usize) -> Vec<f32> {
    const ARTEN: [Klangart; 16] = [
        Klangart::Kick,
        Klangart::Snare,
        Klangart::HiHat,
        Klangart::Bass,
        Klangart::Pad,
        Klangart::Pluck,
        Klangart::Acid,
        Klangart::Sub,
        Klangart::EPiano,
        Klangart::Lead,
        Klangart::Clap,
        Klangart::Tom,
        Klangart::Rim,
        Klangart::Cowbell,
        Klangart::MetalHat,
        Klangart::Noise,
    ];
    let s = |i: usize| Stimme::von_index(i % n);
    let mut seq = Sequenzer::neu_mit_spuren(n, 48_000.0);
    seq.setze_stimmen_zahl(n as u8);
    seq.setze_bpm(128.0);
    for i in 0..n {
        seq.setze_klang(s(i), ARTEN[i % ARTEN.len()]);
        seq.setze_schritt(s(i), (i * 3) % SCHRITTE, true);
        if i % 4 == 0 {
            seq.setze_schritt(s(i), 8, true);
        }
    }
    seq.setze_schritt_ratchet(s(2), 6 % SCHRITTE, 3);
    seq.setze_stimme_eq(s(1), Band::Tief, 0.5);
    seq.setze_stimme_filter(s(2), 0.4, 1.0);
    seq.setze_stimmen_fx(crate::audio::Effekttyp::Echo, 0.2, 0.5, 0.3);
    seq.setze_stimme_send(s(3), 0.6);
    let _ = seq.setze_effektfolge(5 % n, folge(&[fahnen_echo("fx:e2")]));
    seq.starte();
    let mut pcm = Vec::with_capacity(frames);
    for f in 0..frames {
        if f % 480 == 0 {
            seq.saeubere();
        }
        match f {
            20_000 => seq.setze_stimme_gain(s(0), 0.3),
            30_000 => {
                let _ = seq.starte_instanz(
                    s(4),
                    NotenInstanzId::legacy(4 % n),
                    48,
                    100,
                    NotenDauer::Gate,
                );
            }
            40_000 => {
                let _ = seq.beende_instanz(NotenInstanzId::legacy(4 % n));
            }
            50_000 => seq.setze_klang(s(6), Klangart::Pad),
            60_000 => seq.setze_stimme_filter_art(s(7), Filterart::Tief),
            _ => {}
        }
        pcm.push(seq.naechstes());
    }
    pcm
}

/// Die grösste Abweichung zweier Läufe und ob sie Bit für Bit gleich sind.
fn vergleiche(a: &[f32], b: &[f32]) -> (f32, bool) {
    let abweichung = a
        .iter()
        .zip(b)
        .map(|(x, y)| (x - y).abs())
        .fold(0.0f32, f32::max);
    let bitgleich = a.len() == b.len() && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits());
    (abweichung, bitgleich)
}

/// Wie weit das Überspringen ruhender Spuren vom Vollrechnen abweichen darf: −100 dBFS (1e-5, unter einem
/// 16-Bit-LSB von 3e-5). Übersprungen wird nur, was ruht. Einen ausklingenden Rest friert das Überspringen ein,
/// das Vollrechnen lässt ihn weiter abklingen.
const TOLERANZ_B: f32 = 1e-5;

/// Das Überspringen ruhender Spuren ändert den Ausgang nicht — für 4, 16, 32 und 64 Spuren. Derselbe Lauf mit und
/// ohne Überspringen (`OHNE_UEBERSPRINGEN`, nur im Test) weicht um höchstens [`TOLERANZ_B`] ab. Kontrolle: Mit
/// Überspringen werden wirklich weniger Spuren gerechnet — sonst verglichen die zwei Läufe denselben Weg.
#[test]
fn ueberspringen_ruhender_spuren_aendert_den_ausgang_nicht() {
    const FRAMES: usize = 96_000;
    for n in [4usize, 16, 32, 64] {
        OHNE_UEBERSPRINGEN.with(|c| c.set(false));
        stimm_rufe_nullen();
        let mit = szenario(n, FRAMES);
        let rufe_mit = stimm_rufe();
        OHNE_UEBERSPRINGEN.with(|c| c.set(true));
        stimm_rufe_nullen();
        let ohne = szenario(n, FRAMES);
        let rufe_ohne = stimm_rufe();
        OHNE_UEBERSPRINGEN.with(|c| c.set(false));
        let (abweichung, bitgleich) = vergleiche(&mit, &ohne);
        eprintln!(
            "{n} Spuren: Abweichung {abweichung:e}, bitgleich {bitgleich}, gerechnete Spuren {rufe_mit} statt {rufe_ohne}"
        );
        assert!(
            mit.iter().any(|y| y.abs() > 0.01),
            "{n} Spuren: Kontrolle — das Szenario klingt nicht"
        );
        assert!(
            rufe_mit < rufe_ohne,
            "{n} Spuren: Kontrolle — das Überspringen überspringt nichts ({rufe_mit} gegen {rufe_ohne})"
        );
        assert!(
            abweichung <= TOLERANZ_B,
            "{n} Spuren: das Überspringen weicht um {abweichung:e} vom Vollrechnen ab"
        );
    }
}

/// Ein Weckweg an Spur 5, die eine ruhende HiHat trägt.
type Weckweg = fn(&mut Sequenzer);

/// Jeder Weckweg setzt das Bit seiner Spur — Raster, Noteninstanz, Gain, EQ, Filter, Filterart, Send, Klang und
/// Effektfolge (die Ratsche hat einen eigenen Test).
#[test]
fn jeder_weckweg_setzt_sein_bit() {
    let spur = Stimme::von_index(5);
    let bit = 1u64 << 5;
    let wege: [(&str, Weckweg); 9] = [
        ("Raster", |s| {
            s.setze_schritt(Stimme::von_index(5), 0, true);
            s.starte();
            let _ = s.naechstes();
        }),
        ("Noteninstanz", |s| {
            let _ = s.starte_instanz(
                Stimme::von_index(5),
                NotenInstanzId::legacy(5),
                60,
                100,
                NotenDauer::OneShot,
            );
        }),
        ("Gain", |s| s.setze_stimme_gain(Stimme::von_index(5), 0.4)),
        ("EQ", |s| {
            s.setze_stimme_eq(Stimme::von_index(5), Band::Tief, 0.5)
        }),
        ("Filter", |s| {
            s.setze_stimme_filter(Stimme::von_index(5), 0.5, 1.0)
        }),
        ("Filterart", |s| {
            s.setze_stimme_filter_art(Stimme::von_index(5), Filterart::Hoch)
        }),
        ("Send", |s| {
            s.setze_stimmen_fx(crate::audio::Effekttyp::Hall, 0.1, 0.5, 0.5);
            s.setze_stimme_send(Stimme::von_index(5), 0.5);
        }),
        ("Klang", |s| {
            s.setze_klang(Stimme::von_index(5), Klangart::Pad)
        }),
        ("Effektfolge", |s| {
            let _ = s.setze_effektfolge(5, folge(&[fahnen_echo("fx:weck")]));
        }),
    ];
    for (name, weg) in wege {
        let lauf = |ohne: bool| {
            OHNE_UEBERSPRINGEN.with(|c| c.set(ohne));
            let mut seq = Sequenzer::neu(48_000.0);
            seq.setze_stimmen_zahl(8);
            seq.setze_bpm(128.0);
            seq.setze_klang(spur, Klangart::HiHat);
            rechne(&mut seq, 9_600, |_, _| {});
            let maske = |s: &Sequenzer| (s.render_mask | s.instanzstimmen.aktive_spurmaske()) & bit;
            let vorher = maske(&seq);
            weg(&mut seq);
            let nachher = maske(&seq);
            let mut pcm = Vec::with_capacity(28_800);
            rechne(&mut seq, 14_400, |_, y| pcm.push(y));
            let _ = seq.starte_instanz(
                spur,
                NotenInstanzId::legacy(5),
                64,
                110,
                NotenDauer::OneShot,
            );
            rechne(&mut seq, 14_400, |_, y| pcm.push(y));
            OHNE_UEBERSPRINGEN.with(|c| c.set(false));
            (vorher, nachher, pcm)
        };
        let (vorher, nachher, mit) = lauf(false);
        let (_, _, ohne) = lauf(true);
        assert_eq!(
            vorher, 0,
            "{name}: die Spur ruhte vorher nicht — der Weg weckt dann nichts"
        );
        assert_ne!(nachher, 0, "{name}: der Weckweg setzt kein Bit");
        let (abweichung, _) = vergleiche(&mit, &ohne);
        assert!(
            mit.iter().any(|y| y.abs() > 1e-3),
            "{name}: Kontrolle — der Anschlag klingt nicht"
        );
        assert!(
            abweichung <= TOLERANZ_B,
            "{name}: mit Überspringen {abweichung:e} anders als ohne"
        );
    }
}

/// Die Ratsche weckt ihre Spur zwischen zwei Auslösern. Beim langsamsten Tempo liegen drei Auslöser eines
/// Schritts 0,125 s auseinander; eine geschlossene HiHat ruht dazwischen, die Spur fällt aus der Maske — und der
/// nächste Auslöser holt sie zurück. Mit und ohne Überspringen derselbe Ausgang.
#[test]
fn die_ratsche_weckt_ihre_spur() {
    let spur = Stimme::von_index(5);
    let lauf = |ohne: bool| {
        OHNE_UEBERSPRINGEN.with(|c| c.set(ohne));
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_stimmen_zahl(8);
        seq.setze_bpm(MIN_BPM);
        seq.setze_klang(spur, Klangart::HiHat);
        seq.setze_schritt(spur, 0, true);
        seq.setze_schritt_ratchet(spur, 0, 3);
        seq.starte();
        let mut pcm = Vec::new();
        let mut bits = Vec::new();
        rechne(&mut seq, 30_000, |s, y| {
            pcm.push(y);
            bits.push(s.render_mask & (1 << 5) != 0);
        });
        OHNE_UEBERSPRINGEN.with(|c| c.set(false));
        (pcm, bits)
    };
    let (mit, bits) = lauf(false);
    let (ohne, _) = lauf(true);
    // 40 BPM: ein Sechzehntel sind 0,375 s = 18 000 Frames, drei Auslöser im Abstand von 6000.
    let ruhe = bits[3_000..6_000].iter().position(|b| !b);
    assert!(
        ruhe.is_some(),
        "die HiHat ruht zwischen den Auslösern nicht — der Test misst nichts"
    );
    assert!(
        bits[6_000..6_100].iter().any(|b| *b),
        "die Ratsche weckt ihre Spur nicht"
    );
    let zweiter = mit[6_000..9_000].iter().fold(0.0f32, |m, y| m.max(y.abs()));
    assert!(
        zweiter > 1e-3,
        "der zweite Auslöser klingt nicht ({zweiter})"
    );
    let (abweichung, _) = vergleiche(&mit, &ohne);
    assert!(abweichung <= TOLERANZ_B, "Ratsche: {abweichung:e}");
}

#[test]
fn nur_drei_belegte_stimmen_werden_gemischt() {
    let mut seq = Sequenzer::neu_mit_spuren(64, 48_000.0);
    seq.setze_stimmen_zahl(64);
    for i in [0, 31, 63] {
        let voice = Stimme::von_index(i);
        seq.setze_klang(voice, Klangart::Pad);
        seq.setze_schritt(voice, 0, true);
    }
    seq.starte();
    STIMM_RUFE.with(|c| c.set(0));
    let mut peak = 0.0f32;
    for _ in 0..4_800 {
        peak = peak.max(seq.naechstes().abs());
    }
    assert!(peak > 0.0, "Kontrolle gegen eine stumme Messung");
    assert_eq!(STIMM_RUFE.with(|c| c.get()), 4_800 * 3);
    assert_eq!(seq.belegung_plaetze()[0], 1 | (1u64 << 31) | (1u64 << 63));
}

#[test]
fn belegung_folgt_jeder_schreibstelle() {
    let pruefe = |seq: &Sequenzer, wo: &str| {
        assert_eq!(
            seq.belegung_plaetze(),
            seq.belegung_plaetze_gerechnet(),
            "{wo}: Platzwörter"
        );
        let mut vierer = 0u32;
        for platz in 0..SLOTS {
            for stimme in 0..STIMMEN {
                if seq.spur.muster[platz][stimme].iter().any(|x| *x) {
                    vierer |= 1 << (platz * STIMMEN + stimme);
                }
            }
        }
        assert_eq!(seq.belegung(), vierer, "{wo}: Viererbelegung");
    };
    let mut seq = Sequenzer::neu(48_000.0);
    pruefe(&seq, "frisch");
    seq.setze_schritt(Stimme::Kick, 3, true);
    pruefe(&seq, "setzen");
    seq.setze_schritt(Stimme::von_index(7), 0, true);
    pruefe(&seq, "Spur 8");
    seq.setze_schritt(Stimme::Kick, 3, false);
    pruefe(&seq, "löschen");
    seq.waehle_platz(2);
    seq.setze_schritt(Stimme::Snare, 15, true);
    pruefe(&seq, "Platz 3");
    seq.kopiere_platz(2, 5);
    pruefe(&seq, "kopieren");
    assert_ne!(
        seq.belegung_plaetze()[5],
        0,
        "Kontrolle: die Kopie trägt Schritte"
    );
    seq.leere_platz(2);
    pruefe(&seq, "leeren");
    let alt = seq.tausche_spuren(Box::new(Spurspeicher::roh(MAX_STIMMEN)));
    drop(alt);
    pruefe(&seq, "Speichertausch");
    seq.setze_stimmen_zahl(MAX_STIMMEN as u8);
    seq.waehle_platz(7);
    seq.setze_schritt(Stimme::von_index(MAX_STIMMEN - 1), 1, true);
    pruefe(&seq, "Spur 64");
    assert_eq!(
        seq.belegung_plaetze()[7],
        1u64 << 63,
        "Bit 63 ist die 64. Spur"
    );
}

/// Nur im ruhigen Gatefenster einzeln fahren; Zeit ist ein Messwert,
/// keine willkürliche Schwelle für einen gemeinsam benutzten Rechner.
#[test]
#[ignore = "Gezielte Zeitmessung: mit --ignored --nocapture --test-threads=1 fahren"]
fn blockkosten_16_32_64() {
    use std::{hint::black_box, time::Instant};
    const BLOCK: usize = 512;
    for mode in ["raster", "zeitlinie"] {
        for voices in [16, 32, 64] {
            let mut seq = Sequenzer::neu_mit_spuren(64, 48_000.0);
            seq.setze_stimmen_zahl(voices);
            for i in 0..usize::from(voices) {
                let voice = Stimme::von_index(i);
                seq.setze_klang(voice, Klangart::Pad);
                for step in [0, 4, 8, 12] {
                    seq.setze_schritt(voice, step, true);
                }
            }
            if mode == "raster" {
                seq.starte();
            } else {
                for i in 0..usize::from(voices) {
                    assert!(
                        seq.starte_instanz(
                            Stimme::von_index(i),
                            NotenInstanzId::legacy(i),
                            36,
                            100,
                            NotenDauer::Gate
                        )
                        .is_some()
                    );
                }
                assert_eq!(seq.aktive_instanzstimmen(), usize::from(voices));
            }
            for _ in 0..BLOCK * 20 {
                black_box(seq.naechstes());
            }
            let mut times = Vec::with_capacity(256);
            let mut peak = 0.0f32;
            for _ in 0..256 {
                let start = Instant::now();
                for _ in 0..BLOCK {
                    peak = peak.max(black_box(seq.naechstes()).abs());
                }
                times.push(start.elapsed().as_nanos() as u64);
            }
            assert!(peak > 0.0);
            times.sort_unstable();
            let mean = times.iter().sum::<u64>() as f64 / times.len() as f64;
            let period = BLOCK as f64 / 48_000.0 * 1e9;
            eprintln!(
                "SEQ64_BLOCK mode={mode} voices={voices} frames={BLOCK} rate=48000 blocks=256 mean_ns={mean:.0} p50_ns={} p99_ns={} max_ns={} mean_period_pct={:.3} p99_period_pct={:.3}",
                times[128],
                times[253],
                times[255],
                mean / period * 100.0,
                times[253] as f64 / period * 100.0
            );
        }
    }
}

/// Siebzehn Sequenzer (der globale und sechzehn Decks) zugleich, wie der Callback sie je Frame nacheinander
/// rechnet:
///
/// * `raster272` — 17 × 16 Pad-Spuren mit vier Schritten: die Gesamtgrenze der Steuerseite. 17 × 64 Rasterspuren
///   sind nicht erreichbar.
#[test]
#[ignore = "Gezielte Zeitmessung: mit --release --ignored --nocapture --test-threads=1 fahren"]
fn gesamtlast_17_sequenzer() {
    use std::{hint::black_box, time::Instant};
    const BLOCK: usize = 480;
    const SEQUENZER: usize = 17;
    // `raster272_kick` ist das billige Ende derselben Spurzahl: dieselben 272 Rasterspuren mit Kicks statt Pads.
    for fall in [
        "raster272",
        "raster272_kick",
        "raster1088",
        "instanzen17x64",
    ] {
        let mut alle: Vec<Sequenzer> = (0..SEQUENZER)
            .map(|_| {
                let raster = fall.starts_with("raster");
                // Auch die ausdrücklich verlangte Überlastprobe mit 17 × 64
                // Rasterspuren, jenseits der aktuellen Steuerpfadgrenze, messen.
                let spuren = if raster && fall != "raster1088" {
                    16
                } else {
                    64
                };
                let mut seq = Sequenzer::neu_mit_spuren(spuren, 48_000.0);
                seq.setze_stimmen_zahl(spuren as u8);
                seq.setze_bpm(128.0);
                if raster {
                    let klang = if fall == "raster272_kick" {
                        Klangart::Kick
                    } else {
                        Klangart::Pad
                    };
                    for i in 0..spuren {
                        let stimme = Stimme::von_index(i);
                        seq.setze_klang(stimme, klang);
                        for schritt in [0, 4, 8, 12] {
                            seq.setze_schritt(stimme, schritt, true);
                        }
                    }
                    seq.starte();
                } else {
                    let spur = Stimme::von_index(0);
                    seq.setze_klang(spur, Klangart::Pad);
                    seq.setze_instanzquellvertrag(spur, BASIS_NOTE, MAX_POLY_STIMMEN as u16);
                    for k in 0..MAX_POLY_STIMMEN {
                        let id = NotenInstanzId {
                            generation: 1,
                            container: 7,
                            event: k as u32,
                            occurrence: 0,
                            loop_iteration: 0,
                            sub_index: 0,
                            reserved: 0,
                        };
                        assert!(
                            seq.starte_instanz(
                                spur,
                                id,
                                36 + (k % 48) as u8,
                                100,
                                NotenDauer::Gate
                            )
                            .is_some(),
                            "Instanz {k} startet nicht"
                        );
                    }
                    assert_eq!(seq.aktive_instanzstimmen(), MAX_POLY_STIMMEN);
                }
                seq
            })
            .collect();
        let mut summe = 0.0f32;
        for _ in 0..BLOCK * 20 {
            for seq in alle.iter_mut() {
                summe += black_box(seq.naechstes());
            }
        }
        let mut zeiten = Vec::with_capacity(256);
        let mut spitze = 0.0f32;
        for _ in 0..256 {
            let start = Instant::now();
            for seq in alle.iter_mut() {
                seq.saeubere();
            }
            for _ in 0..BLOCK {
                let mut frame = 0.0f32;
                for seq in alle.iter_mut() {
                    frame += black_box(seq.naechstes());
                }
                spitze = spitze.max(frame.abs());
            }
            zeiten.push(start.elapsed().as_nanos() as u64);
        }
        assert!(
            spitze > 0.0 && summe.is_finite(),
            "{fall}: gemessen wurde Stille"
        );
        zeiten.sort_unstable();
        let mittel = zeiten.iter().sum::<u64>() as f64 / zeiten.len() as f64;
        let periode = BLOCK as f64 / 48_000.0 * 1e9;
        eprintln!(
            "SEQ64_GESAMT fall={fall} sequenzer={SEQUENZER} frames={BLOCK} rate=48000 bloecke=256 mean_ns={mittel:.0} p50_ns={} p99_ns={} max_ns={} mean_period_pct={:.3} p99_period_pct={:.3}",
            zeiten[128],
            zeiten[253],
            zeiten[255],
            mittel / periode * 100.0,
            zeiten[253] as f64 / periode * 100.0
        );
    }
}
