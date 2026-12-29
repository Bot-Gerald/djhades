//! Bitreferenz aller Klangarten.
//!
//! Neue Zahlen nur, wenn eine Klangart absichtlich anders klingen soll: `HADES_BITREFERENZ` auf eine Datei setzen,
//! `die_vorhandenen_klangarten_klingen_bitgleich` laufen lassen und ihre Zeilen übernehmen. Die Zahlen hängen an `sin`,
//! `exp` und `powf` der Laufzeitbibliothek.

use super::*;
use crate::audio::engine::Mixer;
use crate::commands::SeqBefehl;

const SPUR: Stimme = Stimme::Snare;
const FRAMES: usize = 20_000;

const MATHEMATIK: u64 = 0;

/// Name, Zeitlinie 44,1 kHz, Zeitlinie 48 kHz, Raster 44,1 kHz, Raster 48 kHz, Mixer 48 kHz.
const REFERENZ: &[(&str, [u64; 5])] = &[];

/// Der Mixer mit 39 Spuren, jede mit ihrer Klangart und vollem Raster: Das Livebudget nimmt Stimmen weg.
const VOLL: u64 = 0;

fn arten() -> Vec<Klangart> {
    // Ohne seine Tafeln schweigt Phlegethon; kämen sie mitten im Vergleich, verglich er Stille mit Klang.
    geraete::wellentafeln_bereiten();
    Klangart::ALLE
        .into_iter()
        .chain(
            geraete::GeraeteStimme::ALLE
                .into_iter()
                .map(Klangart::Geraet),
        )
        .collect()
}

fn abdruck(werte: impl IntoIterator<Item = u32>) -> u64 {
    let mut hash = 0xcbf2_9ce4_8422_2325_u64;
    for wert in werte {
        for byte in wert.to_le_bytes() {
            hash ^= u64::from(byte);
            hash = hash.wrapping_mul(0x100_0000_01b3);
        }
    }
    hash
}

fn von(werte: &[f32]) -> u64 {
    abdruck(werte.iter().map(|w| w.to_bits()))
}

fn mathematik() -> u64 {
    abdruck((1..2_000).flat_map(|n| {
        let x = n as f32 * 0.013;
        let y = f64::from(x);
        [
            x.sin().to_bits(),
            x.cos().to_bits(),
            (x * 0.05).tan().to_bits(),
            (-x).exp().to_bits(),
            x.ln().to_bits(),
            x.tanh().to_bits(),
            2.0f32.powf(x * 0.1).to_bits(),
            (y.sin() as f32).to_bits(),
            (2.0f64.powf(y * 0.1) as f32).to_bits(),
            ((-y).exp() as f32).to_bits(),
        ]
    }))
}

fn id(event: u32) -> NotenInstanzId {
    NotenInstanzId {
        generation: 7,
        container: 9,
        event,
        occurrence: 0,
        loop_iteration: 0,
        sub_index: 0,
        reserved: 0,
    }
}

/// Die Zeitlinie: Töne, die einander überlappen, losgelassen und mitten im Ausklang neu angeschlagen werden.
fn zeitlinie(art: Klangart, fs: f32) -> Vec<f32> {
    let mut seq = Sequenzer::neu(fs);
    seq.setze_klang(SPUR, art);
    let mut aus = Vec::with_capacity(2 * FRAMES);
    for n in 0..FRAMES {
        seq.setze_ereignisframe(n as u64);
        let mut an = |event, note, velocity, dauer| {
            let _ = seq.starte_instanz(SPUR, id(event), note, velocity, dauer);
        };
        match n {
            0 => an(1, 36, 100, NotenDauer::Gate),
            3_000 => an(2, 43, 127, NotenDauer::Gate),
            5_000 => an(3, 48, 60, NotenDauer::Gate),
            12_000 => an(4, 40, 90, NotenDauer::OneShot),
            12_400 => an(5, 40, 125, NotenDauer::OneShot),
            _ => {}
        }
        match n {
            3_500 => {
                let _ = seq.beende_instanz(id(1));
            }
            7_000 => {
                let _ = seq.beende_instanz(id(2));
            }
            9_000 => {
                let _ = seq.beende_instanz(id(3));
            }
            _ => {}
        }
        let (l, r) = seq.naechstes_stereo();
        aus.extend([l, r]);
    }
    aus
}

const SCHRITTFOLGE: [(usize, u8, u8); 7] = [
    (0, 36, 100),
    (2, 36, 127),
    (3, 43, 80),
    (4, 48, 100),
    (8, 40, 127),
    (9, 40, 64),
    (13, 55, 100),
];

/// Das Raster: Anschläge, eine Ratsche und ein Klangwechsel mitten im Ton, hin und zurück.
fn raster(art: Klangart, fs: f32) -> Vec<f32> {
    let mut seq = Sequenzer::neu(fs);
    seq.setze_klang(SPUR, art);
    seq.setze_bpm(170.0);
    for (schritt, note, velocity) in SCHRITTFOLGE {
        seq.setze_schritt(SPUR, schritt, true);
        seq.setze_schritt_note(SPUR, schritt, note);
        seq.setze_schritt_velocity(SPUR, schritt, velocity);
    }
    seq.setze_schritt_ratchet(SPUR, 2, 3);
    seq.starte();
    let mut aus = Vec::with_capacity(4 * FRAMES);
    for n in 0..2 * FRAMES {
        match n {
            17_100 => seq.setze_klang(SPUR, Klangart::Tom),
            17_200 => seq.setze_klang(SPUR, art),
            _ => {}
        }
        let (l, r) = seq.naechstes_stereo();
        aus.extend([l, r]);
    }
    aus
}

fn mixer(arten: &[Klangart], frames: usize, block: usize) -> Vec<f32> {
    let mut mixer = Mixer::neu(48_000.0);
    let mut sende = |befehl: SeqBefehl| drop(mixer.seq_global(befehl));
    let spuren = arten.len().max(STARTSPUREN);
    sende(SeqBefehl::Spurspeicher(
        Box::new(Spurspeicher::roh(spuren)),
        spuren as u8,
    ));
    sende(SeqBefehl::Bpm(170.0));
    for (i, art) in arten.iter().enumerate() {
        let spur = Stimme::von_index(i);
        sende(SeqBefehl::Klang(spur, *art));
        for (schritt, note, velocity) in SCHRITTFOLGE {
            sende(SeqBefehl::Schritt(spur, schritt as u8, true));
            sende(SeqBefehl::SchrittNote(spur, schritt as u8, note));
            sende(SeqBefehl::SchrittVelocity(spur, schritt as u8, velocity));
        }
    }
    sende(SeqBefehl::Start);
    let mut aus = vec![0.0f32; 2 * frames];
    for teil in aus.chunks_mut(2 * block) {
        mixer.rendere(teil, 2);
    }
    aus
}

fn klingt(werte: &[f32], was: &str) {
    assert!(
        werte.iter().any(|w| w.abs() > 1.0e-4),
        "Kontrolle: {was} ist still"
    );
    assert!(werte.iter().all(|w| w.is_finite()), "{was}");
}

#[test]
#[ignore = "braucht eine aufgenommene Referenztabelle"]
fn die_vorhandenen_klangarten_klingen_bitgleich() {
    let mut gemessen: Vec<(&str, [u64; 5])> = Vec::new();
    for art in arten() {
        let laeufe = [
            zeitlinie(art, 44_100.0),
            zeitlinie(art, 48_000.0),
            raster(art, 44_100.0),
            raster(art, 48_000.0),
            mixer(&[art], 9_600, 480),
        ];
        if art != Klangart::Stumm {
            for lauf in &laeufe {
                klingt(lauf, art.name());
            }
        }
        gemessen.push((art.name(), laeufe.each_ref().map(|l| von(l))));
    }
    let alle = mixer(&arten(), 24_000, 480);
    klingt(&alle, "der volle Mixer");
    let voll = von(&alle);
    if let Ok(datei) = std::env::var("HADES_BITREFERENZ") {
        use std::fmt::Write as _;
        let mut text = String::new();
        let _ = writeln!(text, "const MATHEMATIK: u64 = 0x{:016x};", mathematik());
        let _ = writeln!(text, "const VOLL: u64 = 0x{voll:016x};");
        for (name, werte) in &gemessen {
            let zahlen: Vec<String> = werte.iter().map(|w| format!("0x{w:016x}")).collect();
            let _ = writeln!(text, "    (\"{name}\", [{}]),", zahlen.join(", "));
        }
        std::fs::write(datei, text).expect("Bitreferenz schreiben");
        return;
    }
    if mathematik() != MATHEMATIK {
        println!("andere Mathematikbibliothek: Die Tabelle gilt auf diesem Rechner nicht");
        return;
    }
    assert_eq!(REFERENZ.len(), gemessen.len(), "jede Klangart steht darin");
    for (soll, ist) in REFERENZ.iter().zip(&gemessen) {
        assert_eq!(soll, ist, "{}", soll.0);
    }
    assert_eq!(voll, VOLL, "der volle Mixer mit Livebudget");
    // Kontrolle: Der Melder unterscheidet zwei Klangarten und einen einzigen geänderten Wert.
    let mut anders = alle;
    let mitte = anders.len() / 2;
    anders[mitte] += 1.0e-6;
    assert_ne!(von(&anders), voll);
    assert_ne!(REFERENZ.first().map(|r| r.1), REFERENZ.get(1).map(|r| r.1));
}

/// Dieselbe Klangart durch den Mixer, in jedem Block gleich.
#[test]
fn der_mixer_klingt_in_jedem_block_gleich() {
    for art in arten() {
        let am_stueck = mixer(&[art], 6_000, 480);
        for block in [1usize, 31, 128, 1_024] {
            let blockweise = mixer(&[art], 6_000, block);
            let anders = am_stueck
                .iter()
                .zip(&blockweise)
                .filter(|(a, b)| a.to_bits() != b.to_bits())
                .count();
            assert_eq!(anders, 0, "{} in Blöcken zu {block}", art.name());
        }
    }
}
