//! Die Referenz für „bitgleich“ ist der Monoweg selbst. Jeder Vergleich hier hat seine Kontrolle — ein Fall, in dem
//! sich die beiden Wege unterscheiden müssen.
//!
//! Die Stereoquelle ist [`STEREO_TESTQUELLE`]: Sie macht aus jedem gebauten Klang `(w · links, w · rechts)`. Mit
//! Zweierpotenzen als Faktoren ist das Verhältnis der Seiten durch jede lineare Stufe hindurch exakt — Multiplizieren
//! mit 0,5 ändert nur den Exponenten.

use super::klang::STEREO_TESTQUELLE;
use super::*;

const SR: f32 = 48_000.0;
/// Zwei Sekunden: bei 128 BPM gut ein Takt mit allen Schlägen, Ratschen und Tasten.
const FRAMES: usize = 96_000;

/// Acht Spuren mit acht verschiedenen Klängen und einem dichten Muster. Noch nicht gestartet.
fn voll() -> Sequenzer {
    let mut seq = Sequenzer::neu(SR);
    seq.setze_bpm(128.0);
    seq.setze_stimmen_zahl(8);
    seq.setze_klang(Stimme::Frei(0), Klangart::Sub);
    seq.setze_klang(Stimme::Frei(1), Klangart::Acid);
    seq.setze_klang(Stimme::Frei(2), Klangart::Pad);
    seq.setze_klang(Stimme::Frei(3), Klangart::Clap);
    for schritt in (0..SCHRITTE).step_by(4) {
        seq.setze_schritt(Stimme::Kick, schritt, true);
    }
    for schritt in [4, 12] {
        seq.setze_schritt(Stimme::Snare, schritt, true);
        seq.setze_schritt(Stimme::Frei(3), schritt, true);
    }
    for schritt in (2..SCHRITTE).step_by(2) {
        seq.setze_schritt(Stimme::HiHat, schritt, true);
    }
    for schritt in [0, 3, 6, 8, 11, 14] {
        seq.setze_schritt(Stimme::Bass, schritt, true);
    }
    for schritt in [0, 8] {
        seq.setze_schritt(Stimme::Frei(0), schritt, true);
    }
    for schritt in [1, 5, 9, 13] {
        seq.setze_schritt(Stimme::Frei(1), schritt, true);
    }
    seq.setze_schritt(Stimme::Frei(2), 0, true);
    seq
}

/// Alles über die Setter, die auch der Callback ruft.
#[derive(Clone, Copy, Default)]
struct Aufbau {
    zug: bool,
    echo: bool,
    hall: bool,
    ratsche: bool,
    tasten: bool,
}

fn stelle(seq: &mut Sequenzer, a: Aufbau) {
    if a.zug {
        seq.setze_stimme_eq(Stimme::Bass, Band::Tief, 0.5);
        seq.setze_stimme_eq(Stimme::HiHat, Band::Hoch, 1.6);
        seq.setze_stimme_filter(Stimme::Frei(1), -0.6, 2.0);
        seq.setze_stimme_filter_art(Stimme::Snare, Filterart::Hoch);
        seq.setze_stimme_gain(Stimme::Kick, 0.7);
    }
    if a.echo || a.hall {
        let typ = if a.hall {
            crate::audio::Effekttyp::Hall
        } else {
            crate::audio::Effekttyp::Echo
        };
        seq.setze_stimmen_fx(typ, 0.117, 0.5, 0.3);
        seq.setze_stimme_send(Stimme::Snare, 0.8);
        seq.setze_stimme_send(Stimme::HiHat, 0.4);
        seq.setze_stimme_send(Stimme::Frei(1), 0.6);
    }
    if a.ratsche {
        seq.setze_schritt_ratchet(Stimme::HiHat, 6, 3);
        seq.setze_schritt_ratchet(Stimme::Snare, 12, 2);
    }
}

/// Ein Lauf über [`FRAMES`] Frames, `saeubere` im Raster `block` (0 = einmal am Anfang). Mit `tasten` kommen
/// unterwegs Instanzstimmen des Pools dazu, auf Spuren mit und ohne Kanalzug.
fn lauf(a: Aufbau, block: usize, vor_dem_start: impl FnOnce(&mut Sequenzer)) -> Vec<(f32, f32)> {
    let mut seq = voll();
    stelle(&mut seq, a);
    vor_dem_start(&mut seq);
    seq.starte();
    let mut aus = Vec::with_capacity(FRAMES);
    for n in 0..FRAMES {
        if (block == 0 && n == 0) || (block != 0 && n % block == 0) {
            seq.saeubere();
        }
        if a.tasten {
            match n {
                5_000 => seq.spiele_taste(Stimme::Bass, 45, 0.9, 1),
                7_000 => seq.spiele_taste(Stimme::Frei(2), 57, 0.8, 2),
                7_001 => seq.spiele_taste(Stimme::Frei(2), 60, 0.8, 3),
                30_000 => seq.beende_taste(Stimme::Bass, 45, 1),
                52_000 => {
                    seq.beende_taste(Stimme::Frei(2), 57, 2);
                    seq.beende_taste(Stimme::Frei(2), 60, 3);
                }
                _ => {}
            }
        }
        aus.push(seq.naechstes_stereo());
    }
    aus
}

fn lauf_von_vorher(a: Aufbau) -> Vec<(f32, f32)> {
    MONOWEG_VON_VORHER.with(|c| c.set(true));
    let aus = lauf(a, 480, |_| {});
    MONOWEG_VON_VORHER.with(|c| c.set(false));
    aus
}

/// Derselbe Lauf mit der Test-Stereoquelle.
fn lauf_stereo(
    faktoren: (f32, f32),
    a: Aufbau,
    block: usize,
    vor_dem_start: impl FnOnce(&mut Sequenzer),
) -> Vec<(f32, f32)> {
    STEREO_TESTQUELLE.with(|c| c.set(Some(faktoren)));
    let aus = lauf(a, block, vor_dem_start);
    STEREO_TESTQUELLE.with(|c| c.set(None));
    aus
}

fn spitze(pcm: &[(f32, f32)]) -> f32 {
    pcm.iter()
        .fold(0.0f32, |m, (l, r)| m.max(l.abs()).max(r.abs()))
}

/// Kontrolle: Mit Hall im Send müssen sich die Wege unterscheiden (der Monoweg faltet den Raum zu Mono, der
/// Stereoweg nicht) — sonst vergliche der Test zweimal dieselbe Rechnung. Und die Monosumme des Stereowegs ist
/// dort die Zahl des Monowegs, bis auf Rundung.
#[test]
fn mono_ist_bit_fuer_bit_der_weg_von_vorher() {
    let faelle = [
        ("nackt", Aufbau::default()),
        (
            "Kanalzug",
            Aufbau {
                zug: true,
                ..Aufbau::default()
            },
        ),
        (
            "Echo-Send",
            Aufbau {
                echo: true,
                ..Aufbau::default()
            },
        ),
        (
            "Ratschen",
            Aufbau {
                ratsche: true,
                ..Aufbau::default()
            },
        ),
        (
            "Tasten",
            Aufbau {
                tasten: true,
                ..Aufbau::default()
            },
        ),
        (
            "alles",
            Aufbau {
                zug: true,
                echo: true,
                hall: false,
                ratsche: true,
                tasten: true,
            },
        ),
    ];
    for (name, aufbau) in faelle {
        let alt = lauf_von_vorher(aufbau);
        let neu = lauf(aufbau, 480, |_| {});
        assert!(
            spitze(&alt) > 0.05,
            "{name}: der Lauf klingt ({})",
            spitze(&alt)
        );
        for (n, (a, b)) in alt.iter().zip(&neu).enumerate() {
            assert_eq!(
                b.0.to_bits(),
                a.0.to_bits(),
                "{name}, Frame {n}: links {} statt {} — Mono weicht vom Vergleichslauf ab",
                b.0,
                a.0
            );
            assert_eq!(
                b.1.to_bits(),
                b.0.to_bits(),
                "{name}, Frame {n}: rechts {} weicht von links {} ab",
                b.1,
                b.0
            );
        }
    }

    // Kontrolle: Der Hall ist der eine Monofall, in dem sich die Wege unterscheiden.
    let hall = Aufbau {
        hall: true,
        ..Aufbau::default()
    };
    let alt = lauf_von_vorher(hall);
    let neu = lauf(hall, 480, |_| {});
    let verschieden = neu
        .iter()
        .filter(|(l, r)| l.to_bits() != r.to_bits())
        .count();
    assert!(
        verschieden > FRAMES / 4,
        "mit Hall im Send tragen die Seiten Verschiedenes: nur {verschieden} von {FRAMES} Frames"
    );
    for (n, (a, b)) in alt.iter().zip(&neu).enumerate() {
        let mono = mono_aus(b.0, b.1);
        assert!(
            (mono - a.0).abs() <= 1e-5,
            "Frame {n}: die Monosumme {mono} weicht vom Vergleichslauf ab ({})",
            a.0
        );
    }
}

/// Eine Stereoquelle kommt auf beiden Seiten an: von der Legacy-Stimme und aus dem Instanzpool durch Fader,
/// Summe und Grundpegel. Mit den Faktoren `(1, 0,5)` ist rechts exakt die Hälfte von links — und links ist der
/// Monolauf, Bit für Bit.
///
/// Kontrolle: Ohne die Testquelle sind die Seiten gleich (der Test darüber); hier unterscheiden sie sich in
/// jedem klingenden Frame.
#[test]
fn eine_stereoquelle_kommt_auf_beiden_seiten_an() {
    let aufbau = Aufbau {
        ratsche: true,
        tasten: true,
        ..Aufbau::default()
    };
    let mono = lauf(aufbau, 480, |_| {});
    let stereo = lauf_stereo((1.0, 0.5), aufbau, 480, |_| {});
    let mut klingend = 0usize;
    for (n, (m, s)) in mono.iter().zip(&stereo).enumerate() {
        assert_eq!(
            s.0.to_bits(),
            m.0.to_bits(),
            "Frame {n}: links ist der Monolauf ({} statt {})",
            s.0,
            m.0
        );
        // Unterhalb von 1e-30 rundet die Halbierung im Subnormalen; dort zählt nur noch die Stille.
        if s.0.abs() > 1e-30 {
            klingend += 1;
            assert_eq!(
                s.1.to_bits(),
                (s.0 * 0.5).to_bits(),
                "Frame {n}: rechts {} ist nicht die Hälfte von links {}",
                s.1,
                s.0
            );
        } else {
            assert!(
                s.1.abs() <= 1e-30,
                "Frame {n}: rechts klingt allein ({})",
                s.1
            );
        }
    }
    assert!(
        klingend > FRAMES / 2,
        "der Lauf klingt: {klingend} von {FRAMES} Frames"
    );
}

/// Der Kanalzug, die Effektfolge-Stelle und der Send führen beide Seiten. Mit EQ, Filter und Echo-Send auf den
/// Spuren bleibt das Verhältnis der Seiten das der Quelle — die Stufen sind linear, das Echo auch. Geprüft mit
/// Toleranz (Filter und Echo tragen Zustand; die Halbierung kommutiert dort nur bis auf Rundung) und in beiden
/// Richtungen, damit keine Seite bevorzugt durchkommt.
#[test]
fn kanalzug_und_send_fuehren_beide_seiten() {
    let aufbau = Aufbau {
        zug: true,
        echo: true,
        ratsche: true,
        tasten: true,
        ..Aufbau::default()
    };
    for (faktoren, name) in [
        ((1.0f32, 0.5f32), "rechts halb"),
        ((0.25, 1.0), "links ein Viertel"),
    ] {
        let stereo = lauf_stereo(faktoren, aufbau, 480, |_| {});
        assert!(spitze(&stereo) > 0.05, "{name}: der Lauf klingt");
        let mut groesste = 0.0f32;
        for (l, r) in &stereo {
            // l / faktor_l == r / faktor_r, umgestellt ohne Division.
            groesste = groesste.max((l * faktoren.1 - r * faktoren.0).abs());
        }
        assert!(
            groesste <= 2e-6,
            "{name}: die Seiten laufen auseinander (größte Abweichung {groesste})"
        );
        let (summe_l, summe_r) = stereo.iter().fold((0.0f64, 0.0f64), |(a, b), (l, r)| {
            (a + f64::from(l * l), b + f64::from(r * r))
        });
        let verhaeltnis = (summe_r / summe_l).sqrt();
        let soll = f64::from(faktoren.1 / faktoren.0);
        assert!(
            (verhaeltnis - soll).abs() < 1e-4 * soll,
            "{name}: Effektivwert rechts zu links {verhaeltnis} statt {soll}"
        );
    }
}

/// Blockweise gleich am Stück: `saeubere` im Raster 128, 480 und 1024 gibt Frame für Frame dieselben Werte
/// wie ein einziger Block — mit Stereoquelle, Kanalzug, Echo-Send, Ratschen, Instanzstimmen, einem gestellten Pan
/// und einer gestellten Breite. Nichts im Stereoweg entscheidet an einer Blockgrenze: Der Zug nimmt die rechte
/// Seite im ersten Frame mit verschiedenen Seiten dazu, das Bild fällt im Frame, in dem seine Rampe ankommt.
#[test]
fn blockweise_gleich_am_stueck() {
    let aufbau = Aufbau {
        zug: true,
        echo: true,
        hall: false,
        ratsche: true,
        tasten: true,
    };
    let bild = |seq: &mut Sequenzer| {
        seq.setze_stimme_pan(Stimme::HiHat, 0.5);
        seq.setze_stimme_pan(Stimme::Frei(1), -0.75);
        seq.setze_stimme_breite(Stimme::Frei(2), 0.3);
        seq.setze_stimme_breite(Stimme::Bass, 1.5);
    };
    let am_stueck = lauf_stereo((0.25, 1.0), aufbau, 0, bild);
    assert!(spitze(&am_stueck) > 0.05, "der Lauf klingt");
    for block in [128usize, 480, 1024] {
        let blockweise = lauf_stereo((0.25, 1.0), aufbau, block, bild);
        for (n, (a, b)) in am_stueck.iter().zip(&blockweise).enumerate() {
            assert!(
                a.0 == b.0 && a.1 == b.1,
                "Block {block}, Frame {n}: ({}, {}) statt ({}, {})",
                b.0,
                b.1,
                a.0,
                a.1
            );
        }
    }
    // Dasselbe ohne Stereoquelle und mit Hall im Send — der Monoweg mit dem einen Stereobaustein, den er hat.
    let hall = Aufbau {
        zug: true,
        hall: true,
        ratsche: true,
        tasten: true,
        echo: false,
    };
    let am_stueck = lauf(hall, 0, bild);
    for block in [128usize, 480, 1024] {
        let blockweise = lauf(hall, block, bild);
        for (n, (a, b)) in am_stueck.iter().zip(&blockweise).enumerate() {
            assert!(
                a.0 == b.0 && a.1 == b.1,
                "Hall, Block {block}, Frame {n}: ({}, {}) statt ({}, {})",
                b.0,
                b.1,
                a.0,
                a.1
            );
        }
    }
}

/// Nur die Kick, im Stand eingeschwungen: Eine gestellte Rampe ist abgelaufen, bevor der erste Schlag kommt.
fn kick_mit(stellen: impl FnOnce(&mut Sequenzer)) -> Vec<(f32, f32)> {
    let mut seq = Sequenzer::neu(SR);
    seq.setze_bpm(128.0);
    for schritt in (0..SCHRITTE).step_by(4) {
        seq.setze_schritt(Stimme::Kick, schritt, true);
    }
    stellen(&mut seq);
    for _ in 0..9_600 {
        let _ = seq.naechstes_stereo();
    }
    seq.starte();
    (0..24_000).map(|_| seq.naechstes_stereo()).collect()
}

/// Der Pan legt die Stimme zur Seite, nach dem Gesetz des Arrangements: Ganz links schweigt die rechte Seite
/// exakt und die linke ist der Monolauf; halb rechts ist die linke exakt die Hälfte. Die Mitte ist Bit für Bit der
/// Lauf ohne Pan.
///
/// Kontrolle: Ohne die Einschwingzeit läuft die Rampe hörbar durch den ersten Schlag (der Pan springt nicht).
#[test]
fn der_pan_legt_die_stimme_zur_seite() {
    let mitte = kick_mit(|_| {});
    assert!(spitze(&mitte) > 0.05, "die Kick klingt");

    let links = kick_mit(|s| s.setze_stimme_pan(Stimme::Kick, -1.0));
    let halb_rechts = kick_mit(|s| s.setze_stimme_pan(Stimme::Kick, 0.5));
    let zurueck = kick_mit(|s| {
        s.setze_stimme_pan(Stimme::Kick, 0.8);
        for _ in 0..9_600 {
            let _ = s.naechstes_stereo();
        }
        s.setze_stimme_pan(Stimme::Kick, 0.0);
    });
    for (n, m) in mitte.iter().enumerate() {
        assert_eq!(
            m.0.to_bits(),
            m.1.to_bits(),
            "Frame {n}: die Mitte ist mono"
        );
        assert_eq!(
            links[n].0.to_bits(),
            m.0.to_bits(),
            "Frame {n}: ganz links, linke Seite"
        );
        assert_eq!(links[n].1, 0.0, "Frame {n}: ganz links schweigt rechts");
        assert_eq!(
            halb_rechts[n].1.to_bits(),
            m.1.to_bits(),
            "Frame {n}: halb rechts, rechte Seite"
        );
        if m.0.abs() > 1e-30 {
            assert_eq!(
                halb_rechts[n].0.to_bits(),
                (m.0 * 0.5).to_bits(),
                "Frame {n}: halb rechts ist links die Hälfte"
            );
        }
        assert_eq!(
            (zurueck[n].0.to_bits(), zurueck[n].1.to_bits()),
            (m.0.to_bits(), m.1.to_bits()),
            "Frame {n}: zurück in der Mitte ist es der Lauf ohne Pan"
        );
    }

    // Kontrolle: Der Pan springt nicht. Direkt vor dem Start gestellt, läuft die Rampe durch den ersten Schlag.
    let mut seq = Sequenzer::neu(SR);
    seq.setze_bpm(128.0);
    seq.setze_schritt(Stimme::Kick, 0, true);
    seq.setze_stimme_pan(Stimme::Kick, -1.0);
    seq.starte();
    let rampe: Vec<(f32, f32)> = (0..2_400).map(|_| seq.naechstes_stereo()).collect();
    let rechts_frueh = rampe[..240].iter().fold(0.0f32, |m, (_, r)| m.max(r.abs()));
    let rechts_spaet = rampe[2_000..]
        .iter()
        .fold(0.0f32, |m, (_, r)| m.max(r.abs()));
    assert!(
        rechts_frueh > 1e-3 && rechts_spaet < rechts_frueh * 0.05,
        "die rechte Seite fährt herunter statt zu springen: früh {rechts_frueh}, spät {rechts_spaet}"
    );
}

/// Breite 0 macht eine Stereostimme mono, Breite 1 lässt sie, wie sie ist. Mit der Testquelle `(1, 0,25)`
/// tragen die Seiten bei Breite 0 dieselbe Zahl — die Mitte, also fünf Achtel des Monolaufs.
///
/// Kontrolle: Ohne gestellte Breite unterscheiden sich die Seiten in jedem klingenden Frame.
#[test]
fn die_breite_null_macht_eine_stereostimme_mono() {
    let mono = kick_mit(|_| {});
    STEREO_TESTQUELLE.with(|c| c.set(Some((1.0, 0.25))));
    let breit = kick_mit(|_| {});
    let schmal = kick_mit(|s| s.setze_stimme_breite(Stimme::Kick, 0.0));
    STEREO_TESTQUELLE.with(|c| c.set(None));

    let mut klingend = 0usize;
    for (n, m) in mono.iter().enumerate() {
        assert_eq!(
            schmal[n].0.to_bits(),
            schmal[n].1.to_bits(),
            "Frame {n}: Breite 0 lässt die Seiten verschieden"
        );
        if m.0.abs() > 1e-6 {
            klingend += 1;
            assert!(
                breit[n].0 != breit[n].1,
                "Frame {n}: Kontrolle — ohne Breite sind die Seiten verschieden"
            );
            let soll = m.0 * 0.625;
            assert!(
                (schmal[n].0 - soll).abs() <= 1e-6,
                "Frame {n}: die Mitte ist {} statt {soll}",
                schmal[n].0
            );
        }
    }
    assert!(klingend > 2_000, "die Kick klingt: {klingend} Frames");
}

/// Pan und Breite halten den Sequenzer nicht wach. Ein stehender Pan ist ein Faktor, kein Zustand: Ist die Rampe
/// angekommen und klingt nichts, ruht er. Und die Falle der weggenommenen Stimme (wie `StimmenFx::stimme_weg`):
/// Eine Rampe auf einer Spur, die danach niemand mehr rechnet, kommt sofort an.
#[test]
fn pan_und_breite_halten_die_ruhe_nicht_auf() {
    let mut seq = Sequenzer::neu(SR);
    seq.setze_stimmen_zahl(STARTSPUREN as u8);
    assert!(seq.ruht(), "Ausgangslage: ein frischer Sequenzer ruht");
    seq.setze_stimme_pan(Stimme::Kick, 0.7);
    seq.setze_stimme_breite(Stimme::Bass, 0.2);
    let _ = seq.naechstes_stereo();
    assert!(!seq.ruht(), "Kontrolle: mit laufender Rampe ruht er nicht");
    for _ in 0..9_600 {
        let _ = seq.naechstes_stereo();
    }
    seq.saeubere();
    assert!(seq.ruht(), "mit stehendem Pan und stehender Breite ruht er");
    assert_eq!(
        seq.render_mask, 0,
        "und keine Spur bleibt in der Mischmaske hängen"
    );

    // Die letzte Spur bekommt eine Rampe und wird im selben Zug weggenommen.
    let letzte = Stimme::von_index(STARTSPUREN - 1);
    seq.setze_stimme_pan(letzte, -1.0);
    let _ = seq.naechstes_stereo();
    seq.setze_stimmen_zahl(1);
    for block in 0..200 {
        for _ in 0..480 {
            let _ = seq.naechstes_stereo();
        }
        seq.saeubere();
        if block > 20 && seq.ruht() {
            break;
        }
    }
    assert!(seq.ruht(), "eine weggenommene Spur hält die Ruhe nicht auf");

    // Eine Spur jenseits der laufenden wird ohne Rampe gestellt und weckt nichts.
    let mut still = Sequenzer::neu(SR);
    still.setze_stimme_pan(Stimme::von_index(STARTSPUREN - 1), 1.0);
    assert!(
        still.ruht(),
        "ein Pan auf einer nicht laufenden Spur weckt den Sequenzer nicht"
    );
    assert_eq!(still.render_mask, 0);
}

/// Der Abgriff der Einzelstimmen ist ihr Monoabbild.
#[test]
fn der_spurabgriff_ist_das_monoabbild() {
    let abgriff = |alt: bool, quelle: Option<(f32, f32)>| {
        MONOWEG_VON_VORHER.with(|c| c.set(alt));
        STEREO_TESTQUELLE.with(|c| c.set(quelle));
        let mut seq = voll();
        stelle(
            &mut seq,
            Aufbau {
                zug: true,
                ..Aufbau::default()
            },
        );
        seq.starte();
        let mut aus = Vec::with_capacity(24_000);
        let mut spuren = [0.0f32; MAX_STIMMEN];
        for _ in 0..24_000 {
            let _ = seq.naechstes_stereo_mit_spuren(Some(&mut spuren));
            aus.push([spuren[0], spuren[1], spuren[2], spuren[3]]);
        }
        MONOWEG_VON_VORHER.with(|c| c.set(false));
        STEREO_TESTQUELLE.with(|c| c.set(None));
        aus
    };
    let alt = abgriff(true, None);
    let neu = abgriff(false, None);
    for (n, (a, b)) in alt.iter().zip(&neu).enumerate() {
        for (spur, (x, y)) in a.iter().zip(b).enumerate() {
            assert_eq!(x.to_bits(), y.to_bits(), "Frame {n}, Spur {spur}");
        }
    }
    // Die Kick hat keinen Zug: Ihr Abgriff ist mit `(1, 0,5)` exakt drei Viertel des Monowerts.
    let stereo = abgriff(false, Some((1.0, 0.5)));
    let mut klingend = 0usize;
    for (n, (m, s)) in neu.iter().zip(&stereo).enumerate() {
        if m[0].abs() > 1e-6 {
            klingend += 1;
            assert!(
                (s[0] - m[0] * 0.75).abs() <= 1e-6,
                "Frame {n}: Abgriff {} statt {}",
                s[0],
                m[0] * 0.75
            );
        }
    }
    assert!(klingend > 2_000, "die Kick klingt im Abgriff");
}

/// Nur die Hats, vom ersten Schlag an so gestellt.
fn hats_mit(block: usize, stellen: impl FnOnce(&mut Sequenzer)) -> Vec<(f32, f32)> {
    let mut seq = Sequenzer::neu(SR);
    seq.setze_bpm(128.0);
    for schritt in (2..SCHRITTE).step_by(4) {
        seq.setze_schritt(Stimme::HiHat, schritt, true);
    }
    stellen(&mut seq);
    seq.starte();
    (0..48_000)
        .map(|n| {
            if n % block == 0 {
                seq.saeubere();
            }
            seq.naechstes_stereo()
        })
        .collect()
}

#[test]
fn die_weite_oeffnet_eine_monostimme_und_mono_bleibt_gleich() {
    let zu = hats_mit(480, |_| {});
    assert!(spitze(&zu) > 0.02, "die Hats klingen");
    assert!(
        zu.iter().all(|(l, r)| l.to_bits() == r.to_bits()),
        "Kontrolle"
    );
    let zurueck = hats_mit(480, |s| {
        s.setze_stimme_weite(Stimme::HiHat, 0.7);
        s.setze_stimme_weite(Stimme::HiHat, 0.0);
    });
    let auf = |block| hats_mit(block, |s| s.setze_stimme_weite(Stimme::HiHat, 0.7));
    let offen = auf(480);
    let (mut mitte, mut seite) = (0.0f64, 0.0f64);
    for (n, ((z, w), o)) in zu.iter().zip(&zurueck).zip(&offen).enumerate() {
        assert_eq!(
            (z.0.to_bits(), z.1.to_bits()),
            (w.0.to_bits(), w.1.to_bits()),
            "Frame {n}: Weite 0 rechnet nichts"
        );
        assert!(
            ((o.0 + o.1) - (z.0 + z.1)).abs() < 1.0e-6,
            "Frame {n}: Mono ändert sich"
        );
        mitte += f64::from(o.0 + o.1).powi(2);
        seite += f64::from(o.0 - o.1).powi(2);
    }
    let db = 10.0 * (seite / mitte).log10();
    assert!((-7.5..=-5.5).contains(&db), "Seite gegen Mitte {db:.2} dB");
    for block in [1usize, 64, 1_024] {
        assert!(
            auf(block)
                .iter()
                .zip(&offen)
                .all(|(a, b)| a.0.to_bits() == b.0.to_bits() && a.1.to_bits() == b.1.to_bits()),
            "Block {block}"
        );
    }
}

/// Die Fahne der Weite klingt aus, dann ruht die Spur: Der Klang schweigt schon, die Spur rechnet weiter, bis ihre
/// Leitungen leer sind; danach ist nichts mehr zu tun. Fröre der Rest ein, klänge er beim nächsten Schlag mit.
/// Kontrolle: Ohne Weite ruht sie mit dem Klang.
#[test]
fn die_fahne_der_weite_klingt_aus_und_dann_ruht_die_spur() {
    let hat = Stimme::HiHat.index();
    let nachklang = |weite: f32| {
        let mut seq = Sequenzer::neu(SR);
        seq.setze_stimme_weite(Stimme::HiHat, weite);
        seq.setze_schritt(Stimme::HiHat, 0, true);
        seq.starte();
        for _ in 0..480 {
            let _ = seq.naechstes_stereo();
        }
        seq.halte_an();
        let mut still = 0usize;
        for n in 0..5 * SR as usize {
            if n % 480 == 0 {
                seq.saeubere();
            }
            if seq.ruht() {
                assert!(!seq.bild.klingt(hat));
                let _ = seq.naechstes_stereo();
                assert_eq!(seq.render_mask, 0, "keine Spur bleibt in der Mischmaske");
                return still;
            }
            still += usize::from(seq.spur.klaenge[hat].ruht());
            let _ = seq.naechstes_stereo();
        }
        panic!("Weite {weite}: Der Sequenzer kommt nicht zur Ruhe");
    };
    let (ohne, mit) = (nachklang(0.0), nachklang(1.0));
    assert!(
        mit > ohne + 2_400 && mit < ohne + 9_600,
        "nach dem Klang rechnet die Spur noch {mit} Frames, ohne Weite {ohne}"
    );
}
