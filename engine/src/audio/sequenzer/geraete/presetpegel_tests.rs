//! Werkspresets der sechs Synthesizer nach Lautheit: Jedes spielt die Phrase seiner Rolle zwei Takte lang bei 138 BPM
//! durch den Sequenzer und liegt mit seinem Spurpegel gleich weit unter dem Kickmuster (−14,29 LUFS). Wer Presets
//! durchgeht, hört den Klang wechseln, nicht die Lautstärke. Alles im Speicher, keine Hördatei.

use super::katalog::{GeraeteArt, Tonschritt};
use super::*;
use crate::audio::Stimme;
use crate::audio::sequenzer::{Klangart, MAX_STIMMEN, NotenDauer, NotenInstanzId, Sequenzer};

const FS: u32 = 48_000;
const BPM: f64 = 138.0;
const KICK_LUFS: f64 = -14.29;
const SPUR: Stimme = Stimme::Bass;

/// Ein Ton einer Phrase: Beginn in Sechzehnteln, Note, Anschlag, Länge in Sechzehnteln.
type Ton = (usize, u8, u8, f64);

/// Zwei Takte einer Vorlage.
fn figur(toene: &[Tonschritt]) -> Vec<Ton> {
    (0..32)
        .map(|i| (i, toene[i % 16]))
        .filter(|(_, t)| t.ton > 0)
        .map(|(i, t)| {
            let staerke = if t.akzent { 127 } else { 100 };
            (i, t.ton, staerke, f64::from(t.laenge_ticks) / 240.0)
        })
        .collect()
}

/// Die Phrase nach der Rolle eines Presets und wie viele LU es unter dem Kickmuster liegt. Was nur in seiner eigenen Figur
/// zu hören ist, misst sich daran, so wie die Klangliste es vorstellt (`klangphrase` in `ui/js/klang-liste.js`): Ein Lead,
/// der in Sechzehnteln rollt, ist lauter als eine Melodie, ein Zap in den Lücken leiser als ein durchlaufender Bass.
fn phrase(kennung: &str) -> (Vec<Ton>, f64) {
    let (geraet, rest) = kennung.split_once('-').unwrap();
    let ist = |worte: &[&str]| rest.split('-').any(|t| worte.contains(&t));
    if ist(&["irrlicht"]) {
        (figur(GeraeteArt::PhaseSynth.def().vorlagen[0].toene), 7.5)
    } else if ist(&["blitz"]) {
        const TON: [(usize, u8, u8); 6] = [
            (2, 57, 118),
            (6, 57, 104),
            (9, 69, 112),
            (11, 57, 98),
            (14, 64, 118),
            (15, 57, 98),
        ];
        let toene = (0..2).flat_map(|t| TON.map(|(i, n, v)| (16 * t + i, n, v, 0.9)));
        (toene.collect(), 7.0)
    } else if ist(&["mahlwerk"]) {
        let akkorde = [[57, 60, 64], [53, 57, 60], [55, 60, 64], [55, 59, 62]];
        let toene = (0..4).flat_map(|k| akkorde[k].map(|n| (8 * k, n, 100, 7.6)));
        (toene.collect(), 7.0)
    } else if geraet == "charon" || ist(&["saeure"]) {
        const TON: [u8; 16] = [
            33, 33, 45, 36, 33, 33, 43, 0, 33, 31, 33, 48, 45, 33, 36, 38,
        ];
        let toene = (0..32).filter(|i| TON[i % 16] > 0).map(|i| {
            let akzent = [1, 5, 10, 14].contains(&(i % 16));
            let gebunden = [1, 5, 9, 11, 14].contains(&(i % 16));
            let laenge = if gebunden { 1.3 } else { 0.8 };
            (i, TON[i % 16], if akzent { 127 } else { 100 }, laenge)
        });
        (toene.collect(), 5.5)
    } else if ist(&["lead", "heuler", "hymne", "hook"]) {
        const TON: [Ton; 8] = [
            (0, 57, 100, 2.8),
            (3, 60, 100, 2.8),
            (6, 64, 100, 3.8),
            (10, 62, 100, 1.9),
            (12, 60, 100, 3.8),
            (16, 57, 100, 5.7),
            (22, 55, 100, 1.9),
            (24, 57, 100, 7.6),
        ];
        (TON.to_vec(), 7.5)
    } else if ist(&["zupf", "arp", "pluck"]) {
        const TON: [u8; 8] = [57, 64, 60, 69, 64, 57, 72, 67];
        let toene = (0..32).map(|i| (i, TON[i % 8], if i % 4 == 0 { 118 } else { 96 }, 0.8));
        (toene.collect(), 10.0)
    } else if ist(&["stab", "saalstab"]) {
        let mut toene = Vec::new();
        for i in [2, 6, 10, 13, 18, 22, 26, 29] {
            let akkord = if i < 16 { [57, 60, 64] } else { [53, 57, 60] };
            toene.extend(akkord.map(|n| (i, n, 105, 1.5)));
        }
        (toene, 10.0)
    } else if ist(&["pad", "flaeche", "aufgang", "schein"]) {
        ([57, 60, 64, 67].map(|n| (0, n, 100, 31.5)).to_vec(), 14.0)
    } else if ist(&["schwebebass", "schwebung", "schub", "triolen", "reiss"]) {
        (vec![(0, 33, 100, 16.4), (16, 36, 100, 16.0)], 5.5)
    } else {
        let zerr = ist(&["zerr", "zap", "blubbern"]);
        let rollen = figur(GeraeteArt::WaveTable.def().vorlagen[0].toene);
        (rollen, if zerr { 6.0 } else { 5.5 })
    }
}

fn id(event: usize) -> NotenInstanzId {
    NotenInstanzId {
        generation: 1,
        container: 2,
        event: event as u32,
        occurrence: 0,
        loop_iteration: 0,
        sub_index: 0,
        reserved: 0,
    }
}

/// Die Phrase durch Sequenzer und Instanzpool, ohne Spurpegel, mit drei Sekunden Ausklang.
fn spiele(stimme: GeraeteStimme, werte: [f32; GERAET_PARAM_MAX], toene: &[Ton]) -> Vec<(f32, f32)> {
    let mut seq = Sequenzer::neu(FS as f32);
    seq.setze_bpm(BPM);
    seq.setze_klang(SPUR, Klangart::Geraet(stimme));
    let mut satz = GeraeteSatz::neu();
    let mut e = GeraeteEintrag::vorgabe(SPUR, stimme);
    e.werte = werte;
    assert!(satz.anhaengen(e));
    seq.setze_geraet_satz(&satz);
    let bei = |x: f64| (x * f64::from(FS) * 60.0 / BPM / 4.0) as usize;
    (0..bei(32.0) + 3 * FS as usize)
        .map(|n| {
            seq.ereignisframe = n as u64;
            for (k, (i, _, _, laenge)) in toene.iter().enumerate() {
                if bei(*i as f64 + laenge) == n {
                    seq.beende_instanz(id(k));
                }
            }
            for (k, (i, note, staerke, _)) in toene.iter().enumerate() {
                if bei(*i as f64) == n {
                    seq.starte_instanz(SPUR, id(k), *note, *staerke, NotenDauer::Gate);
                }
            }
            seq.regler_uebergeben();
            let (mut l, mut r) = ([0.0f32; MAX_STIMMEN], [0.0f32; MAX_STIMMEN]);
            let _ = seq
                .instanzstimmen
                .naechste_summen_stereo(&seq.spur.clips, &mut l, &mut r);
            (l[SPUR.index()], r[SPUR.index()])
        })
        .collect()
}

/// Jedes Werkspreset von Charon, Lethe, Makaria, Phlegethon, Tantalos und Empusa trifft seine Lautheit auf 0,7 LU, bleibt unter −4 dBFS
/// Spitze und unter 0 dB Pegel. Die Club-Presets stehen im Mix gestimmt und dürfen 1,5 LU daneben liegen; einige weitere sind ebenso
/// gestimmt, und „Blips“ reicht mit 0 dB nicht heran: Bei ihnen zählt nur die Spitze.
#[test]
fn die_presets_liegen_nach_lautheit() {
    super::phlegethon_tafeln::tafeln();
    let messe = |(stimme, rolle, p): &(GeraeteStimme, &str, &PresetDef)| {
        let (toene, unter) = phrase(p.kennung);
        let mut m = crate::analyze::lautheit::Lautheitsmesser::neu(FS, 0);
        for (l, r) in spiele(*stimme, p.werte_fuer(rolle).unwrap(), &toene) {
            assert!(l.is_finite() && r.is_finite(), "{}", p.kennung);
            m.schritt(l, r);
        }
        let m = m.fertig();
        let db = f64::from(p.pegel_db_fuer(rolle).unwrap());
        let ist = m.integriert_lufs.unwrap_or(-99.0) + db;
        let (soll, spitze) = (KICK_LUFS - unter, m.sample_peak_dbfs + db);
        println!(
            "{:<30} {ist:6.2} LUFS, Soll {soll:6.2}, Spitze {spitze:6.2} dBFS",
            p.kennung
        );
        let spanne = if p.kennung.contains("-horizon-") || p.kennung == "charon-blips" {
            f64::INFINITY
        } else if p.kennung.contains("-club-") {
            1.5
        } else {
            0.7
        };
        ((ist - soll).abs() > spanne || spitze > -4.0 || db > 0.0).then(|| {
            format!(
                "{}: {ist:.2} statt {soll:.2} LUFS, Spitze {spitze:.2}",
                p.kennung
            )
        })
    };
    let alle: Vec<_> = [
        GeraeteArt::AcidBass,
        GeraeteArt::MonoSynth,
        GeraeteArt::SuperSaw,
        GeraeteArt::WaveTable,
        GeraeteArt::StringBass,
        GeraeteArt::PhaseSynth,
    ]
    .into_iter()
    .flat_map(|a| {
        let rolle = &a.def().rollen[0];
        a.def()
            .presets
            .iter()
            .map(|p| (rolle.stimme, rolle.rolle, p))
    })
    .collect();
    assert!(alle.len() >= 90, "{} Presets", alle.len());
    let daneben: Vec<String> = std::thread::scope(|s| {
        let faeden: Vec<_> = alle
            .chunks(alle.len().div_ceil(4))
            .map(|teil| s.spawn(move || teil.iter().filter_map(messe).collect::<Vec<_>>()))
            .collect();
        faeden.into_iter().flat_map(|f| f.join().unwrap()).collect()
    });
    assert!(daneben.is_empty(), "{daneben:#?}");
}
