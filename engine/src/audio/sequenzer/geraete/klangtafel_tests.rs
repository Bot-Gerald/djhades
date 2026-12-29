//! Klang je Muster im Sequenzer: der Platz setzt Zeile und Pegel, eine Fahrt liegt darüber, die Tafel fährt
//! über den Müllring zurück.

use super::*;
use crate::audio::sequenzer::{Klangart, NotenDauer, NotenInstanzId};
use crate::audio::{Abfall, Mixer, Sequenzer, Stimme};
use crate::commands::{Befehlsart, SeqBefehl, Seqadresse};
use crate::deck::DeckId;

fn platz(
    stimme: Stimme,
    art: GeraeteStimme,
    werte: [f32; GERAET_PARAM_MAX],
    pegel: Option<f32>,
) -> KlangPlatz {
    let mut p = KlangPlatz::neu();
    assert!(p.anhaengen(KlangEintrag {
        stimme,
        art,
        werte,
        pegel,
    }));
    p
}

/// Der Platz setzt die Zeile der Gerätespur; ein Platz, den es nicht gibt, ändert nichts; eine Tafel mit `sofort`
/// wendet den klingenden Platz gleich an, eine ohne vergisst ihn; ein Eintrag für eine andere Geräteart schreibt
/// nichts. Eine Fahrt liegt über dem Satz, nach ihrer Freigabe gilt der Satz des Musters — nicht der Grundklang.
/// Kontrolle: Der Grundklang steht vor dem ersten Platz wirklich auf einem anderen Wert.
#[test]
fn der_platz_setzt_die_zeile_und_die_fahrt_liegt_darueber() {
    let mut seq = Sequenzer::neu(48_000.0);
    let s = Stimme::Kick;
    let art = GeraeteStimme::AcidLadder;
    let mut grund = GeraeteSatz::neu();
    assert!(grund.anhaengen(GeraeteEintrag::vorgabe(s, art)));
    seq.setze_geraet_satz(&grund);
    let index = usize::from(param_index(art, "filter.baseHz").expect("Filter"));
    let mut werte_a = vorgaben(art);
    werte_a[index] = 300.0;
    let mut werte_b = vorgaben(art);
    werte_b[index] = 2000.0;
    assert_ne!(
        vorgaben(art)[index],
        300.0,
        "Kontrolle: der Grundklang steht woanders"
    );
    let tafel = KlangTafel {
        plaetze: vec![
            platz(s, art, werte_a, Some(0.5)),
            platz(s, art, werte_b, None),
        ]
        .into_boxed_slice(),
        sofort: false,
    };
    assert!(
        seq.setze_klang_tafel(Some(Box::new(tafel.clone())))
            .is_none()
    );
    assert_eq!(seq.klang_platz(), None);
    assert_eq!(
        seq.geraet_werte(s),
        Some(&vorgaben(art)),
        "eine Tafel allein setzt nichts"
    );
    seq.wende_klang_platz(0);
    assert_eq!(seq.geraet_werte(s), Some(&werte_a));
    assert_eq!(seq.klang_platz(), Some(0));
    seq.wende_klang_platz(1);
    assert_eq!(seq.geraet_werte(s), Some(&werte_b));
    seq.wende_klang_platz(7);
    assert_eq!(
        seq.geraet_werte(s),
        Some(&werte_b),
        "ein fehlender Platz aendert nichts"
    );
    assert_eq!(seq.klang_platz(), Some(1));

    // Die Fahrt liegt über dem Satz; nach der Freigabe gilt der Satz des Musters.
    let i = s.index();
    seq.starte_fahrt(s, index as u8, false, false, 0, 0, 999.0, 999.0, 1.0, 1.0);
    assert_eq!(
        seq.geraet_werte_fuer(i, art)[index],
        999.0,
        "die Fahrt gewinnt"
    );
    seq.gib_fahrt_frei(s, index as u8);
    assert_eq!(
        seq.geraet_werte_fuer(i, art)[index],
        2000.0,
        "nach der Freigabe gilt der Satz"
    );

    // `sofort`: Der klingende Platz gilt gleich mit seinem neuen Satz.
    let mut neu = tafel.clone();
    neu.plaetze[1].eintraege[0].werte[index] = 1234.0;
    neu.sofort = true;
    assert!(
        seq.setze_klang_tafel(Some(Box::new(neu))).is_some(),
        "die alte Tafel kommt heraus"
    );
    assert_eq!(seq.geraet_werte(s).unwrap()[index], 1234.0);
    // Ohne `sofort` (eine Aktivierung).
    assert!(
        seq.setze_klang_tafel(Some(Box::new(tafel.clone())))
            .is_some()
    );
    assert_eq!(seq.klang_platz(), None);
    assert_eq!(seq.geraet_werte(s).unwrap()[index], 1234.0);
    // Ein Eintrag für eine andere Geräteart schreibt nicht in diese Zeile.
    let mut fremd = tafel.clone();
    for p in fremd.plaetze.iter_mut() {
        p.eintraege[0].art = GeraeteStimme::DrumKick;
    }
    assert!(seq.setze_klang_tafel(Some(Box::new(fremd))).is_some());
    seq.wende_klang_platz(0);
    assert_eq!(
        seq.geraet_werte(s).unwrap()[index],
        1234.0,
        "ein fremder Klang bleibt unberuehrt"
    );
    // Ohne Tafel tut ein Platz nichts.
    assert!(seq.setze_klang_tafel(None).is_some());
    seq.wende_klang_platz(0);
    assert_eq!(seq.geraet_werte(s).unwrap()[index], 1234.0);
}

/// Gleiche Werte ändern kein Bit: Ein Platz mit dem Grundklang lässt Zeile und Pegelziel stehen.
#[test]
fn ein_platz_mit_dem_grundklang_aendert_nichts() {
    let mut seq = Sequenzer::neu(48_000.0);
    let s = Stimme::Snare;
    let art = GeraeteStimme::DrumSnare;
    let mut grund = GeraeteSatz::neu();
    let mut eintrag = GeraeteEintrag::vorgabe(s, art);
    eintrag.pegel_db = Some(-4.0);
    assert!(grund.anhaengen(eintrag));
    seq.setze_geraet_satz(&grund);
    let vorher = *seq.geraet_werte(s).unwrap();
    let faktor = 10f32.powf((-4.0f32).clamp(-60.0, 12.0) / 20.0);
    seq.setze_klang_tafel(Some(Box::new(KlangTafel {
        plaetze: vec![platz(s, art, vorgaben(art), Some(faktor))].into_boxed_slice(),
        sofort: false,
    })));
    seq.wende_klang_platz(0);
    assert_eq!(
        seq.geraet_werte(s).unwrap().map(f32::to_bits),
        vorher.map(f32::to_bits)
    );
}

/// Die Tafel trägt Haufen und fährt über den Müllring zurück: eine Transaktion in `verdraengt_track`, die
/// verdrängte Tafel als `Abfall::KlangTafel`, verworfen an einem Deck ohne eigenen Sequenzer ebenso.
#[test]
fn die_tafel_faehrt_ueber_den_muellring_zurueck() {
    let tafel = || SeqBefehl::KlangTafel(Some(Box::default()));
    assert!(tafel().an(Seqadresse::Global).verdraengt_track());
    assert!(
        SeqBefehl::KlangTafel(None)
            .an(Seqadresse::Global)
            .verdraengt_track()
    );
    assert_eq!(tafel().art(), Befehlsart::Transaktion);
    let mut mixer = Mixer::neu(48_000.0);
    assert!(
        mixer.befehl(tafel().an(Seqadresse::Global)).is_none(),
        "die erste Tafel bleibt"
    );
    assert!(matches!(
        mixer.befehl(tafel().an(Seqadresse::Global)),
        Some(Abfall::KlangTafel(_))
    ));
    assert!(matches!(
        mixer.befehl(SeqBefehl::KlangTafel(None).an(Seqadresse::Global)),
        Some(Abfall::KlangTafel(_))
    ));
    assert!(
        mixer
            .befehl(SeqBefehl::KlangTafel(None).an(Seqadresse::Global))
            .is_none()
    );
    assert!(matches!(
        mixer.befehl(tafel().an(Seqadresse::Deck(DeckId::B))),
        Some(Abfall::KlangTafel(_))
    ));
}

/// Das Ziel des geglätteten Spurpegels: der Glätter läuft, bis er steht.
fn pegel_ziel(seq: &mut Sequenzer, s: Stimme) -> f32 {
    let g = &mut seq.spur.stimme_gain[s.index()];
    for _ in 0..96_000 {
        if let Some(w) = g.fest() {
            return w;
        }
        g.naechstes();
    }
    panic!("der Spurpegel kommt nicht an");
}

/// Die Hand vor dem Satz eines Musters: Ein gehaltener Regler und ein Pegel aus der Hand behalten an der
/// Musterkante ihren Wert; ein losgelassener Regler hält weiter, bis eine Tafel die Tat quittiert. Danach gilt
/// der Satz wieder, auch an der nächsten Kante. Eine Tafel mit `sofort` übergeht eine Hand, die noch greift.
#[test]
fn die_hand_haelt_gegen_den_satz_bis_zur_quittung() {
    let mut seq = Sequenzer::neu(48_000.0);
    let s = Stimme::Kick;
    let art = GeraeteStimme::AcidLadder;
    let mut grund = GeraeteSatz::neu();
    assert!(grund.anhaengen(GeraeteEintrag::vorgabe(s, art)));
    seq.setze_geraet_satz(&grund);
    let filter = param_index(art, "filter.baseHz").expect("Filter");
    let reso = param_index(art, "filter.resonance").expect("Resonanz");
    let (f, r) = (usize::from(filter), usize::from(reso));
    let mut werte_a = vorgaben(art);
    werte_a[f] = 300.0;
    werte_a[r] = 0.2;
    let mut werte_b = vorgaben(art);
    werte_b[f] = 2000.0;
    werte_b[r] = 0.6;
    let tafel = KlangTafel {
        plaetze: vec![
            platz(s, art, werte_a, Some(0.5)),
            platz(s, art, werte_b, Some(0.25)),
        ]
        .into_boxed_slice(),
        sofort: false,
    };
    assert!(
        seq.setze_klang_tafel(Some(Box::new(tafel.clone())))
            .is_none()
    );
    seq.wende_klang_platz(0);
    assert_eq!(seq.geraet_werte(s).unwrap()[f], 300.0);
    assert_eq!(pegel_ziel(&mut seq, s), 0.5);

    // Die Hand greift den Filter und zieht ihn auf 800 Hz; den Pegel stellt sie über den Ring.
    let maske = 1u64 << s.index();
    seq.setze_geraet_griff(maske, filter, true);
    seq.setze_geraet_param(s, filter, 800.0);
    seq.setze_stimme_gain_hand(s, 0.9);
    seq.wende_klang_platz(1);
    let zeile = *seq.geraet_werte(s).unwrap();
    assert_eq!(zeile[f], 800.0, "die greifende Hand hält an der Kante");
    assert_eq!(
        zeile[r], 0.6,
        "Kontrolle: ein Regler ohne Hand folgt dem Satz"
    );
    assert_eq!(
        pegel_ziel(&mut seq, s),
        0.9,
        "der Pegel aus der Hand hält an der Kante"
    );

    // Losgelassen, die Tat ist noch nicht quittiert: der nächste Umlauf übergeht den Regler weiter.
    seq.setze_geraet_griff(maske, filter, false);
    seq.wende_klang_platz(0);
    assert_eq!(
        seq.geraet_werte(s).unwrap()[f],
        800.0,
        "die losgelassene Hand hält bis zur Quittung"
    );

    // Die Quittung: Die Tafel nach der Tat trägt den geschriebenen Wert und gilt mit `sofort` gleich.
    let mut quittung = tafel.clone();
    quittung.plaetze[0].eintraege[0].werte[f] = 800.0;
    quittung.sofort = true;
    assert!(seq.setze_klang_tafel(Some(Box::new(quittung))).is_some());
    assert_eq!(seq.geraet_werte(s).unwrap()[f], 800.0);
    assert_eq!(
        pegel_ziel(&mut seq, s),
        0.5,
        "nach der Quittung gilt der Pegel des Satzes"
    );
    seq.wende_klang_platz(1);
    assert_eq!(
        seq.geraet_werte(s).unwrap()[f],
        2000.0,
        "nach der Quittung folgt der Regler wieder dem Satz"
    );

    // Greift die Hand, übergeht auch eine Tafel mit `sofort` den Regler.
    seq.setze_geraet_griff(maske, filter, true);
    seq.setze_geraet_param(s, filter, 900.0);
    let mut noch = tafel.clone();
    noch.sofort = true;
    assert!(seq.setze_klang_tafel(Some(Box::new(noch))).is_some());
    assert_eq!(
        seq.geraet_werte(s).unwrap()[f],
        900.0,
        "eine Tafel mit sofort übergeht die greifende Hand"
    );
    assert_eq!(seq.geraet_werte(s).unwrap()[r], 0.6);
}

/// Tafel mit zwei Plätzen: Filter 300 und 2000 Hz, Pegel 0,5 und 0,25; Platz 0 klingt.
fn nachpruefung_aufbau() -> (Sequenzer, Stimme, u8, usize) {
    let mut seq = Sequenzer::neu(48_000.0);
    let s = Stimme::Kick;
    let art = GeraeteStimme::AcidLadder;
    let mut grund = GeraeteSatz::neu();
    assert!(grund.anhaengen(GeraeteEintrag::vorgabe(s, art)));
    seq.setze_geraet_satz(&grund);
    let filter = param_index(art, "filter.baseHz").expect("Filter");
    let f = usize::from(filter);
    let mut werte_a = vorgaben(art);
    werte_a[f] = 300.0;
    let mut werte_b = vorgaben(art);
    werte_b[f] = 2000.0;
    let tafel = KlangTafel {
        plaetze: vec![
            platz(s, art, werte_a, Some(0.5)),
            platz(s, art, werte_b, Some(0.25)),
        ]
        .into_boxed_slice(),
        sofort: false,
    };
    assert!(seq.setze_klang_tafel(Some(Box::new(tafel))).is_none());
    seq.wende_klang_platz(0);
    assert_eq!(seq.geraet_werte(s).unwrap()[f], 300.0);
    (seq, s, filter, f)
}

/// Ein Zug ohne Tat: Die Hand greift, zieht live auf 800 Hz und bricht ab. Die nächste Kante folgt dem Satz (2000
/// Hz), statt den Regler bis zu einer fremden Schreibung festzuhalten. Kontrolle: Hat die Hand den Wert wirklich
/// geändert, hält er an der Kante weiter (die Tat ist unterwegs).
#[test]
fn nachpruefung_ein_zug_ohne_tat_haelt_nicht() {
    let (mut seq, s, filter, f) = nachpruefung_aufbau();
    let maske = 1u64 << s.index();

    // Abbruch: greifen, live auf 800, zurück auf 300 und loslassen (der Weg von `seqGeraetParam` mit `griff`).
    seq.setze_geraet_griff(maske, filter, true);
    seq.setze_geraet_param_maske(maske, filter, 800.0);
    seq.setze_geraet_param_maske(maske, filter, 300.0);
    seq.setze_geraet_griff(maske, filter, false);
    seq.wende_klang_platz(1);
    assert_eq!(
        seq.geraet_werte(s).unwrap()[f],
        2000.0,
        "ein abgebrochener Zug hält nicht gegen den Satz"
    );
    assert_eq!(seq.klang_nachlauf[s.index()], 0);

    // Kontrolle: Die Hand ändert den Wert wirklich (800 statt 2000) — er hält an der Kante bis zur Quittung.
    seq.setze_geraet_griff(maske, filter, true);
    seq.setze_geraet_param(s, filter, 800.0);
    seq.setze_geraet_griff(maske, filter, false);
    assert_eq!(
        seq.hand_frist,
        8 * 48_000,
        "das Loslassen startet die Frist"
    );
    seq.wende_klang_platz(1);
    assert_eq!(
        seq.geraet_werte(s).unwrap()[f],
        800.0,
        "Kontrolle: ein geänderter Wert hält bis zur Quittung"
    );

    // Das Netz: Die Quittung bleibt aus (Tat gescheitert). Der letzte Frame der Frist löscht das Bit.
    seq.hand_frist = 1;
    let _ = seq.naechstes_stereo();
    assert_eq!(seq.hand_frist, 0);
    assert_eq!(
        seq.klang_nachlauf[s.index()],
        0,
        "die Frist löscht die Hand"
    );
    seq.wende_klang_platz(0);
    assert_eq!(
        seq.geraet_werte(s).unwrap()[f],
        300.0,
        "nach der Frist folgt die Kante wieder dem Satz"
    );
}

/// Verbindungsende im Zug: Die Hand hält den Filter auf 800 Hz und den Pegel auf 0,9, dann reisst die
/// Verbindung (`AlleNotenAus` → `lasse_alle_griffe`). Keine Tat folgt; die nächste Kante stellt den gespeicherten
/// Satz her — Filter und Pegel.
#[test]
fn nachpruefung_verbindungsende_laesst_nichts_haengen() {
    let (mut seq, s, filter, f) = nachpruefung_aufbau();
    let maske = 1u64 << s.index();
    seq.setze_geraet_griff(maske, filter, true);
    seq.setze_geraet_param(s, filter, 800.0);
    seq.setze_stimme_gain_hand(s, 0.9);
    seq.wende_klang_platz(0);
    assert_eq!(
        seq.geraet_werte(s).unwrap()[f],
        800.0,
        "Kontrolle: die greifende Hand hält an der Kante"
    );
    assert_eq!(
        pegel_ziel(&mut seq, s),
        0.9,
        "Kontrolle: der Pegel aus der Hand hält"
    );

    seq.lasse_alle_griffe();
    assert_eq!(seq.klang_nachlauf[s.index()], 0);
    assert_eq!(seq.pegel_hand, 0);
    seq.wende_klang_platz(1);
    assert_eq!(
        seq.geraet_werte(s).unwrap()[f],
        2000.0,
        "nach dem Verbindungsende folgt der Regler dem Satz"
    );
    assert_eq!(
        pegel_ziel(&mut seq, s),
        0.25,
        "nach dem Verbindungsende folgt der Pegel dem Satz"
    );
}

/// Eine Notenkennung für einen Einzelschlag.
fn schlag(event: u32) -> NotenInstanzId {
    NotenInstanzId {
        generation: 5,
        container: 3,
        event,
        occurrence: 0,
        loop_iteration: 0,
        sub_index: 0,
        reserved: 0,
    }
}

/// Kontrollen: Derselbe Wert auf dem Weg der Hand (`setze_geraet_param`) im selben Frame ändert den klingenden
/// Schlag — der Vergleich findet eine Änderung, wenn es eine gibt; die Zeile trägt nach der Kante wirklich den neuen
/// Satz; und der nächste Schlag klingt mit dem neuen Abklingen hörbar länger.
#[test]
fn g_ein_trommelschlag_ueber_die_kante_behaelt_seinen_ausklang() {
    // Kante bei 50 ms, zweiter Schlag bei 1,05 s, Spätfenster 0,9 bis 1,1 s nach dem zweiten Schlag.
    const KANTE: usize = 2_400;
    const ZWEITER: usize = 50_400;
    const ENDE: usize = ZWEITER + 57_600;
    let spaet = (ZWEITER + 43_200)..(ZWEITER + 52_800);
    let energie = |x: &[f32]| x.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>();
    for g in [GeraeteStimme::DrumKick, GeraeteStimme::VcoKick] {
        let i = param_index(g, "drum.decayT60Seconds").expect("Abklingen");
        let k = usize::from(i);
        let grund = vorgaben(g);
        let mut lang = grund;
        lang[k] = grund[k] * 2.0;
        // weg 0: keine Kante; 1: die Kante zum Muster mit längerem Abklingen; 2: derselbe Wert von der Hand.
        let lauf = |weg: u8| -> (Vec<f32>, f32) {
            let s = Stimme::Kick;
            let mut seq = Sequenzer::neu(48_000.0);
            seq.setze_klang(s, Klangart::Geraet(g));
            let mut satz = GeraeteSatz::neu();
            assert!(satz.anhaengen(GeraeteEintrag::vorgabe(s, g)));
            seq.setze_geraet_satz(&satz);
            let tafel = KlangTafel {
                plaetze: vec![platz(s, g, grund, None), platz(s, g, lang, None)].into_boxed_slice(),
                sofort: false,
            };
            assert!(seq.setze_klang_tafel(Some(Box::new(tafel))).is_none());
            seq.wende_klang_platz(0);
            assert!(
                seq.starte_instanz(s, schlag(1), 36, 110, NotenDauer::OneShot)
                    .is_some()
            );
            let mut aus = Vec::with_capacity(ENDE);
            for n in 0..ENDE {
                if n == KANTE {
                    match weg {
                        1 => seq.wende_klang_platz(1),
                        2 => seq.setze_geraet_param(s, i, lang[k]),
                        _ => {}
                    }
                }
                if n == ZWEITER {
                    assert!(
                        seq.starte_instanz(s, schlag(2), 36, 110, NotenDauer::OneShot)
                            .is_some()
                    );
                }
                aus.push(seq.naechstes());
            }
            (aus, seq.geraet_werte(s).expect("Spur")[k])
        };
        let (ohne, zeile_ohne) = lauf(0);
        let (kante, zeile_kante) = lauf(1);
        let (hand, _) = lauf(2);
        assert!(ohne[..ZWEITER].iter().any(|x| *x != 0.0), "{g:?} klingt");
        assert_eq!(zeile_ohne, grund[k]);
        assert_eq!(
            zeile_kante, lang[k],
            "{g:?}: Kontrolle, die Kante setzt die Zeile auf den neuen Satz"
        );
        assert!(
            ohne[..ZWEITER]
                .iter()
                .zip(&kante[..ZWEITER])
                .all(|(x, y)| x.to_bits() == y.to_bits()),
            "{g:?}: der Schlag über die Kante behält seinen Ausklang"
        );
        assert!(
            ohne[..ZWEITER]
                .iter()
                .zip(&hand[..ZWEITER])
                .any(|(x, y)| x.to_bits() != y.to_bits()),
            "{g:?}: Kontrolle, die Hand erreicht den klingenden Schlag"
        );
        assert!(
            energie(&kante[spaet.clone()]) > 100.0 * energie(&ohne[spaet.clone()]),
            "{g:?}: der nächste Schlag hört den neuen Satz"
        );
    }
}
