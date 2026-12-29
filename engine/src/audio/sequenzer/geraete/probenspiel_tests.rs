//! Prüfungen des Probenspielers. Die Klangbänke sind hier Prüfbänke aus einem Sägezahn
//! (`klangbank::pruefbank_fuer`); an echten Aufnahmen misst nur der von Hand gerufene Test am Ende.

use super::katalog::{GeraeteStimme, param_index, vorgaben};
use super::probenspiel::{KOPF, Probenspieler};
use super::{GeraeteZustand, Metallquelle, SATZ_MAX, Takt};
use crate::audio::klangbank::{self, BankKennung};

const FS: f32 = 48_000.0;

fn werte(liste: &[(&str, f32)]) -> [f32; super::GERAET_PARAM_MAX] {
    let mut w = vorgaben(GeraeteStimme::BankPoly);
    for (kennung, wert) in liste {
        w[usize::from(param_index(GeraeteStimme::BankPoly, kennung).expect(kennung))] = *wert;
    }
    w
}

/// Spielt `frames` und lässt bei `los` los.
fn spiele(
    note: u8,
    w: &[f32; super::GERAET_PARAM_MAX],
    frames: usize,
    los: usize,
) -> Vec<(f32, f32)> {
    klangbank::wuensche(BankKennung::Chor);
    let mut z = GeraeteZustand::neu(GeraeteStimme::BankPoly, FS);
    z.anschlag(note, 100, w, 7, Metallquelle::OHNE);
    let mut leitung = vec![0.0f32; KOPF];
    (0..frames)
        .map(|i| {
            if i == los {
                z.loslassen();
            }
            z.naechstes_stereo_mit(&mut leitung)
        })
        .collect()
}

fn effektiv(x: &[(f32, f32)]) -> f32 {
    (x.iter().map(|(l, r)| l * l + r * r).sum::<f32>() / (2 * x.len()).max(1) as f32).sqrt()
}

#[test]
fn ein_ton_klingt_und_endet_nach_dem_loslassen() {
    let w = werte(&[("amp.releaseSeconds", 0.4), ("amp.attackSeconds", 0.01)]);
    let ton = spiele(60, &w, 96_000, 48_000);
    assert!(ton.iter().all(|(l, r)| l.is_finite() && r.is_finite()));
    let gehalten = effektiv(&ton[24_000..48_000]);
    assert!(gehalten > 0.01, "gehalten {gehalten}");
    assert!(
        ton[95_000..].iter().all(|x| *x == (0.0, 0.0)),
        "Ausklang endet nicht"
    );
}

/// Die Innenwerte: Ein klingender Ton nennt seine Lautstärkehülle, seinen Tiefpass und die gespielte Tonhöhe; nach dem
/// Loslassen fällt die Hülle.
#[test]
fn die_innenwerte_folgen_dem_ton() {
    klangbank::wuensche(BankKennung::Chor);
    let w = werte(&[
        ("filter.baseHz", 500.0),
        ("vibrato.cents", 0.0),
        ("amp.releaseSeconds", 0.4),
        ("amp.attackSeconds", 0.01),
    ]);
    let mut z = GeraeteZustand::neu(GeraeteStimme::BankPoly, FS);
    z.anschlag(69, 100, &w, 7, Metallquelle::OHNE);
    let mut leitung = vec![0.0f32; KOPF];
    let mut spiele = |z: &mut GeraeteZustand, frames| {
        for _ in 0..frames {
            z.naechstes_stereo_mit(&mut leitung);
        }
        z.innen()
    };
    let gehalten = spiele(&mut z, 24_000);
    assert!((gehalten.ton_hz / 440.0 - 1.0).abs() < 0.02, "{gehalten:?}");
    assert!(
        gehalten.huelle > 0.3 && gehalten.huelle <= 1.0,
        "{gehalten:?}"
    );
    assert!(
        (20.0..24_000.0).contains(&gehalten.filter_hz),
        "{gehalten:?}"
    );
    z.loslassen();
    let danach = spiele(&mut z, 9_600);
    assert!(danach.huelle < gehalten.huelle, "{danach:?}");
}

/// Was nur echte Aufnahmen haben: Die Stelle wandert und bleibt in der Aufnahme, die Schicht folgt der Stärke, und mit
/// mehr Spielern klingen mehr Aufnahmen nebeneinander.
#[test]
fn die_innenwerte_nennen_stelle_schicht_und_spieler() {
    klangbank::wuensche(BankKennung::Chor);
    let eigen = |spieler: f32, staerke: f32, frames: usize| {
        let w = werte(&[
            ("sample.players", spieler),
            ("sample.dynamics", staerke),
            ("sample.velocity", 0.0),
            ("sample.bite", 0.0),
        ]);
        let mut z = GeraeteZustand::neu(GeraeteStimme::BankPoly, FS);
        z.anschlag(60, 100, &w, 7, Metallquelle::OHNE);
        let mut leitung = vec![0.0f32; KOPF];
        (0..frames).for_each(|_| {
            z.naechstes_stereo_mit(&mut leitung);
        });
        z.innen_aus(&leitung, None).eigen
    };
    let (frueh, spaet) = (eigen(1.0, 0.9, 6_000), eigen(1.0, 0.9, 12_000));
    assert!(
        frueh[0] >= 0.0 && spaet[0] <= 1.0 && frueh[0] != spaet[0],
        "{frueh:?} {spaet:?}"
    );
    let wenige = eigen(0.0, 0.9, 12_000)[2];
    assert!(
        wenige >= 1.0 && spaet[2] > wenige,
        "{wenige} statt weniger als {spaet:?}"
    );
    let leise = eigen(1.0, 0.1, 12_000)[1];
    assert!(leise.is_nan() || leise < spaet[1], "{leise} {spaet:?}");
}

#[test]
fn die_tonhoehe_stimmt() {
    // Der Prüfsägezahn steht auf C4; A4 muss 440 Hz geben: Nulldurchgänge der Mitte hinter dem Tiefpass.
    let w = werte(&[
        ("filter.baseHz", 500.0),
        ("sample.players", 0.0),
        ("sample.motion", 0.0),
        ("vibrato.cents", 0.0),
        ("filter.envOctaves", 0.0),
        ("sample.bite", 0.0),
    ]);
    let ton = spiele(69, &w, 72_000, usize::MAX);
    let mitte: Vec<f32> = ton[24_000..].iter().map(|(l, r)| l + r).collect();
    let steigend = mitte
        .windows(2)
        .filter(|p| p[0] <= 0.0 && p[1] > 0.0)
        .count();
    assert!((436..=444).contains(&steigend), "{steigend} Hz statt 440");
}

/// „Schlag“: Die Stufe wählt die Aufnahme, und das Raster trifft sie mit seinem festen Ton 36; jede andere Note
/// verstimmt sie um ihren Abstand.
#[test]
fn der_schlag_waehlt_die_aufnahme_und_die_note_verstimmt() {
    let wahl = |schlag: f32, lage: f32, note: u8, bank: f32| {
        let w = werte(&[
            ("sample.bank", bank),
            ("sample.hit", schlag),
            ("pitch.transposeSemitones", lage),
            ("sample.sizeSemitones", 0.0),
        ]);
        let mut p = Probenspieler::neu(FS, 3);
        p.starte_mit(note, 100, &w, Takt::OHNE);
        p.quelle_und_ton()
    };
    assert_eq!(wahl(25.0, 0.0, 36, 6.0), (60, 60.0));
    assert_eq!(wahl(1.0, 0.0, 36, 6.0), (36, 36.0));
    assert_eq!(wahl(68.0, 0.0, 36, 6.0), (103, 103.0));
    assert_eq!(wahl(25.0, 0.0, 39, 6.0), (60, 63.0), "die Note verstimmt");
    assert_eq!(wahl(25.0, -5.0, 36, 6.0), (60, 55.0), "die Lage verstimmt");
    assert_eq!(wahl(0.0, 0.0, 58, 6.0), (58, 58.0));
    assert_eq!(wahl(25.0, 0.0, 57, 7.0), (57, 57.0));
}

/// Solange die Bank lädt, wartet ein Ton.
#[test]
fn ein_schlag_wartet_nur_kurz_auf_seine_bank() {
    let wartet = |bank: BankKennung, frames: usize| {
        let mut p = Probenspieler::neu(FS, 3);
        let w = werte(&[("sample.bank", f32::from(bank as u8))]);
        p.starte_mit(60, 100, &w, Takt::OHNE);
        (0..frames).for_each(|_| p.warte());
        !p.ruht()
    };
    assert!(wartet(BankKennung::Schlagwerk, 2_000));
    assert!(!wartet(BankKennung::Schlagwerk, 2_500));
    assert!(
        wartet(BankKennung::Chor, 96_000),
        "ein Akkord wartet, bis der Chor da ist"
    );
    assert!(
        !wartet(BankKennung::Chor, 200_000),
        "ohne Bank wird der Platz frei"
    );
}

/// Ein Schlag hat keine Schleife und wird im Raster nie losgelassen: Ist seine Aufnahme zu Ende, ist der Platz frei. Ein
/// Ton aus einer Bank mit Schleife hält dagegen, bis er losgelassen wird.
#[test]
fn ein_schlag_gibt_seinen_platz_frei() {
    let frei_nach = |bank: BankKennung| {
        klangbank::wuensche(bank);
        let w = werte(&[
            ("sample.bank", f32::from(bank as u8)),
            ("sample.hit", 25.0),
            ("sample.players", 0.0),
            ("amp.sustain", 1.0),
        ]);
        let note = if bank == BankKennung::Schlagwerk {
            36
        } else {
            60
        };
        let mut p = Probenspieler::neu(FS, 3);
        p.starte_mit(note, 100, &w, Takt::OHNE);
        let mut leitung = vec![0.0f32; KOPF];
        let mut laut = 0.0f32;
        for i in 0..96_000 {
            let (l, r) = p.naechstes_stereo(&mut leitung);
            assert!(l.is_finite() && r.is_finite());
            laut = laut.max(l.abs()).max(r.abs());
            if p.ruht() {
                assert!(laut > 0.01, "{laut}");
                return Some(i);
            }
        }
        assert!(laut > 0.01, "{laut}");
        None
    };
    // Die Aufnahme ist 367 · 130 = 47 710 Frames lang, dahinter schwingt das Filter 30 Takte zu 16 Frames aus.
    let frei = frei_nach(BankKennung::Schlagwerk).expect("der Platz bleibt belegt");
    assert!((46_000..49_500).contains(&frei), "frei nach {frei}");
    assert_eq!(frei_nach(BankKennung::Orgel), None, "die Schleife hält");
}

/// Eine Saite verklingt vor dem Ende der Note: Das Loslassgeräusch gehört trotzdem dorthin. Ohne seinen Anteil ist der
/// Platz schon frei.
#[test]
fn die_loslass_aufnahme_kommt_auch_nach_dem_verklungenen_ton() {
    klangbank::wuensche(BankKennung::Gitarre);
    let nach_dem_loslassen = |anteil: f32| {
        let w = werte(&[
            ("sample.bank", f32::from(BankKennung::Gitarre as u8)),
            ("sample.players", 0.0),
            ("sample.releaseLayer", anteil),
            ("amp.sustain", 1.0),
        ]);
        let mut p = Probenspieler::neu(FS, 3);
        p.starte_mit(60, 100, &w, Takt::OHNE);
        let mut leitung = vec![0.0f32; KOPF];
        for _ in 0..60_000 {
            p.naechstes_stereo(&mut leitung);
        }
        let frei = p.ruht();
        p.loslassen();
        let mut laut = 0.0f32;
        for _ in 0..12_000 {
            let (l, r) = p.naechstes_stereo(&mut leitung);
            laut = laut.max(l.abs()).max(r.abs());
        }
        (frei, laut)
    };
    let (frei, laut) = nach_dem_loslassen(0.6);
    assert!(!frei && laut > 0.001, "frei {frei}, laut {laut}");
    assert_eq!(nach_dem_loslassen(0.0), (true, 0.0));
}

/// Der Ausklang wird sparsamer gelesen, ohne dass der Pegel springt: Der Abfall bleibt nahe der reinen Hülle.
#[test]
fn der_ausklang_spart_leser() {
    klangbank::wuensche(BankKennung::Chor);
    let w = werte(&[
        ("amp.releaseSeconds", 3.0),
        ("sample.players", 1.0),
        ("sample.releaseLayer", 0.0),
    ]);
    let mut p = Probenspieler::neu(FS, 3);
    p.starte_mit(64, 110, &w, Takt::OHNE);
    let mut leitung = vec![0.0f32; KOPF];
    for _ in 0..24_000 {
        p.naechstes_stereo(&mut leitung);
    }
    // Die Prüfbank hat je Anschlag eine Ebene: Gehalten singen drei Sänger, im Ausklang höchstens zwei.
    let gehalten = p.leser();
    assert_eq!(gehalten, 3);
    p.loslassen();
    for _ in 0..96_000 {
        p.naechstes_stereo(&mut leitung);
    }
    assert!(!p.ruht());
    assert!(p.leser() < gehalten, "{} statt unter {gehalten}", p.leser());
    assert!(p.gewicht() <= 2);
}

/// Ein gemeinsamer Ton zweier Akkorde bleibt liegen: An dieselbe Taste gebunden klingt er Frame für Frame weiter, auch
/// wenn ihn im selben Augenblick erst sein Nachbar genommen hat.
#[test]
fn ein_gemeinsamer_ton_bleibt_liegen() {
    klangbank::wuensche(BankKennung::Chor);
    let w = werte(&[("glide.seconds", 0.1)]);
    let lauf = |neue: &[u8]| -> Vec<(f32, f32)> {
        let mut z = GeraeteZustand::neu(GeraeteStimme::BankPoly, FS);
        z.anschlag(60, 100, &w, 1, Metallquelle::OHNE);
        let mut leitung = vec![0.0f32; KOPF];
        (0..24_000)
            .map(|i| {
                for note in neue.iter().filter(|_| i == 12_000) {
                    z.binde(*note, 100, &w, 2, Metallquelle::OHNE);
                }
                z.naechstes_stereo_mit(&mut leitung)
            })
            .collect()
    };
    let liegt = lauf(&[]);
    assert!(effektiv(&liegt[12_000..]) > 0.01);
    assert!(lauf(&[60]) == liegt, "derselbe Ton setzt neu an");
    assert!(
        lauf(&[57, 60]) == liegt,
        "nach dem Nachbarn setzt er neu an"
    );
    assert!(lauf(&[62]) != liegt, "ein anderer Ton gleitet nicht");
}

#[test]
fn silben_sprechen_vor_dem_vokal() {
    let grund = [("amp.attackSeconds", 0.004), ("filter.baseHz", 20_000.0)];
    let mit = |silbe: f32, pegel: f32| {
        let mut liste = grund.to_vec();
        liste.extend([("sample.syllable", silbe), ("sample.syllableLevel", pegel)]);
        spiele(60, &werte(&liste), 24_000, usize::MAX)
    };
    let ohne = spiele(60, &werte(&grund), 24_000, usize::MAX);
    assert!(mit(0.0, 1.0) == ohne && mit(1.0, 0.0) == ohne && mit(2.0, 0.0) == ohne);
    // Der Weg hinter der Silbe ist linear: Der Unterschied ist der Konsonant allein.
    let allein = |silbe: f32, pegel: f32| -> Vec<(f32, f32)> {
        let x = mit(silbe, pegel);
        x.iter()
            .zip(&ohne)
            .map(|(a, b)| (a.0 - b.0, a.1 - b.1))
            .collect()
    };
    for (silbe, name) in [(1.0, "H"), (2.0, "T")] {
        let x = allein(silbe, 0.5);
        assert!(x.iter().all(|x| x.0.is_finite() && x.1.is_finite()));
        let (anfang, spaet) = (effektiv(&x[..2_400]), effektiv(&x[12_000..]));
        assert!(anfang > 1.0e-3, "{name}: {anfang}");
        assert!(spaet < 1.0e-5, "{name} endet nicht: {spaet}");
        let laut = effektiv(&allein(silbe, 1.0)[..2_400]);
        assert!(laut > 3.0 * anfang, "{name}: der Pegel wirkt nicht");
        assert!(x[..2_400].iter().any(|x| (x.0 - x.1).abs() > 1.0e-4));
    }
    // „T“ schlägt sofort, „H“ schwillt an.
    let schlag = |x: &[(f32, f32)]| effektiv(&x[..192]) / effektiv(&x[..2_400]);
    assert!(schlag(&allein(2.0, 0.5)) > 1.5 && schlag(&allein(1.0, 0.5)) < 0.5);
}

/// Der Anteil über und unter `hz`, als Effektivwerte (hoch, tief): ein Hochpass erster Ordnung, viermal hintereinander.
fn geteilt(x: &[(f32, f32)], hz: f32) -> (f32, f32) {
    let c = 1.0 - (-std::f32::consts::TAU * hz / FS).exp();
    let (mut tief, mut hoch) = (x.to_vec(), x.to_vec());
    for _ in 0..4 {
        let (mut a, mut b) = ((0.0f32, 0.0f32), (0.0f32, 0.0f32));
        for (t, h) in tief.iter_mut().zip(&mut hoch) {
            a = (a.0 + c * (t.0 - a.0), a.1 + c * (t.1 - a.1));
            b = (b.0 + c * (h.0 - b.0), b.1 + c * (h.1 - b.1));
            *t = a;
            *h = (h.0 - b.0, h.1 - b.1);
        }
    }
    (effektiv(&hoch), effektiv(&tief))
}

/// Die Vokalspur: Auf jedem Achtel steht ihr eigener Vokal, bei jedem Tempo, und ein später angeschlagener Ton singt
/// denselben wie seine Nachbarn. Ohne sie gilt der Regler, und die vier Vokale ändern nichts.
#[test]
fn die_vokalspur_singt_im_takt() {
    let mut bank = klangbank::pruefbank_fuer(BankKennung::Chor);
    (bank.weg_laenge, bank.fahrbar) = (5, true);
    klangbank::wuensche(BankKennung::Chor);
    let vokale = [
        ("sample.vowel1", 0.0),
        ("sample.vowel2", 0.25),
        ("sample.vowel3", 0.5),
        ("sample.vowel4", 1.0),
    ];
    let ziel = |je: f32, bpm: f32, lage: f64, takte: f64| -> f32 {
        let mut liste = vokale.to_vec();
        liste.extend([("sample.vowelSync", je), ("sample.color", 0.75)]);
        let frames = 4.0 * 60.0 / bpm * FS;
        let mut p = Probenspieler::neu(FS, 3);
        p.starte_mit(60, 100, &werte(&liste), Takt { frames, lage });
        let mut leitung = vec![0.0f32; KOPF];
        for _ in 0..(takte * f64::from(frames)) as usize {
            p.naechstes_stereo(&mut leitung);
        }
        p.vokalziel(&bank)
    };
    for bpm in [120.0, 142.0] {
        for achtel in 0..8 {
            let mitte = (f64::from(achtel) + 0.5) / 8.0;
            let soll = [0.0, 1.0, 2.0, 4.0][achtel as usize % 4];
            assert_eq!(
                ziel(2.0, bpm, 3.0, mitte),
                soll,
                "{bpm} BPM, Achtel {achtel}"
            );
            assert_eq!(
                ziel(2.0, bpm, 3.0 + mitte - 0.05, 0.05),
                soll,
                "später, {achtel}"
            );
        }
        assert_eq!(ziel(3.0, bpm, 0.0, 0.3), 1.0, "Viertel");
        assert_eq!(ziel(0.0, bpm, 0.0, 0.3), 3.0, "aus: der Regler");
    }
    let mut mit = vokale.to_vec();
    mit.iter_mut().for_each(|v| v.1 = 1.0 - v.1);
    assert!(
        spiele(60, &werte(&mit), 9_600, usize::MAX) == spiele(60, &werte(&[]), 9_600, usize::MAX),
        "ohne Vokalspur ändern ihre Vokale nichts"
    );
}

/// „M“: Der Ton beginnt mit geschlossenem Mund, dumpf und leiser, und ist nach 180 ms Bit für Bit der offene.
#[test]
fn m_summt_und_oeffnet_sich() {
    let grund = [("amp.attackSeconds", 0.004), ("filter.baseHz", 20_000.0)];
    let mit = |pegel: f32| {
        let mut liste = grund.to_vec();
        liste.extend([("sample.syllable", 3.0), ("sample.syllableLevel", pegel)]);
        spiele(60, &werte(&liste), 24_000, usize::MAX)
    };
    let ohne = spiele(60, &werte(&grund), 24_000, usize::MAX);
    assert!(mit(0.0) == ohne, "ohne Pegel ist es der offene Ton");
    let m = mit(1.0);
    assert!(m.iter().all(|x| x.0.is_finite() && x.1.is_finite()));
    let (hoch_m, _) = geteilt(&m[1_200..4_800], 1_000.0);
    let (hoch, _) = geteilt(&ohne[1_200..4_800], 1_000.0);
    assert!(hoch_m < 0.1 * hoch, "nicht dumpf: {hoch_m} gegen {hoch}");
    let summt = effektiv(&m[1_200..4_800]) / effektiv(&ohne[1_200..4_800]);
    assert!((0.2..0.9).contains(&summt), "das Summen klingt mit {summt}");
    // Die Klangkette dahinter hat ein kurzes Gedächtnis; eine Viertelsekunde nach dem Öffnen ist auch das vorbei.
    let rest: Vec<(f32, f32)> = (21_000..24_000)
        .map(|i| (m[i].0 - ohne[i].0, m[i].1 - ohne[i].1))
        .collect();
    assert!(effektiv(&rest) < 1.0e-5, "{}", effektiv(&rest));
    let sprung = |x: &[(f32, f32)]| {
        x.windows(2)
            .map(|p| (p[1].0 - p[0].0).abs())
            .fold(0.0f32, f32::max)
    };
    assert!(sprung(&m) <= 1.2 * sprung(&ohne), "ein Knacken beim Öffnen");
}

/// „M“ kurz gespielt: Bei 140 BPM ist ein Sechzehntel 107 ms lang, und beim Loslassen steht der Vokal offen da. Gehalten
/// bleibt es bei jedem Tempo das lange Summen, Bit für Bit.
#[test]
fn ein_kurzes_m_geht_im_takt_auf() {
    let spiel = |einsatz: f32, pegel: f32, bpm: f64| -> Vec<(f32, f32)> {
        klangbank::wuensche(BankKennung::Chor);
        let mut p = Probenspieler::neu(FS, 3);
        let w = werte(&[
            ("sample.startMode", einsatz),
            ("sample.syllable", 3.0),
            ("sample.syllableLevel", pegel),
            ("amp.attackSeconds", 0.006),
            ("filter.baseHz", 20_000.0),
        ]);
        p.starte_mit(60, 100, &w, Takt::neu(bpm, f64::from(FS), 0));
        let mut leitung = vec![0.0f32; KOPF];
        (0..9_600)
            .map(|_| p.naechstes_stereo(&mut leitung))
            .collect()
    };
    let hoch = |x: &[(f32, f32)]| geteilt(x, 1_000.0).0;
    let (kurz, offen) = (spiel(2.0, 1.0, 140.0), spiel(2.0, 0.0, 140.0));
    let sechzehntel = 5_143;
    assert!(
        hoch(&kurz[1_200..2_400]) < 0.1 * hoch(&offen[1_200..2_400]),
        "die ersten 50 ms sind gesummt"
    );
    let (am_ende, soll) = (
        hoch(&kurz[sechzehntel - 480..sechzehntel]),
        hoch(&offen[sechzehntel - 480..sechzehntel]),
    );
    assert!(
        am_ende > 0.8 * soll,
        "beim Loslassen noch zu: {am_ende} gegen {soll}"
    );
    // Schneller gespielt, geht der Mund schneller auf.
    let schnell = spiel(2.0, 1.0, 180.0);
    assert!(hoch(&schnell[3_600..4_000]) > 1.2 * hoch(&kurz[3_600..4_000]));
    for einsatz in [0.0, 1.0] {
        assert!(
            spiel(einsatz, 1.0, 140.0) == spiel(einsatz, 1.0, 90.0),
            "gehalten: ohne Takt"
        );
    }
    let gehalten = spiel(1.0, 1.0, 140.0);
    assert!(
        hoch(&gehalten[sechzehntel - 480..sechzehntel]) < 0.2 * am_ende,
        "gehalten bleibt der Mund so lange zu wie immer"
    );
}

/// „Luft“: Bei null ist der Ton der alte, sonst hebt sie nur die Höhen, und der Ton bleibt, wie er ist.
#[test]
fn luft_hebt_nur_die_hoehen() {
    let mit = |luft: f32| {
        let w = werte(&[
            ("sample.air", luft),
            ("filter.baseHz", 20_000.0),
            ("sample.dynamics", 1.0),
        ]);
        spiele(60, &w, 48_000, 24_000)
    };
    let ohne = spiele(
        60,
        &werte(&[("filter.baseHz", 20_000.0), ("sample.dynamics", 1.0)]),
        48_000,
        24_000,
    );
    assert!(mit(0.0) == ohne);
    let (halb, voll) = (mit(0.5), mit(1.0));
    assert!(voll.iter().all(|x| x.0.is_finite() && x.1.is_finite()));
    // Die Kette hinter der Luft ist linear: Der Unterschied zum alten Ton ist genau das, was sie dazulegt.
    let dazu = |x: &[(f32, f32)]| -> Vec<(f32, f32)> {
        (9_600..24_000)
            .map(|i| (x[i].0 - ohne[i].0, x[i].1 - ohne[i].1))
            .collect()
    };
    let (h, v) = (dazu(&halb), dazu(&voll));
    let (hoch, tief) = geteilt(&v, 1_000.0);
    assert!(tief < 0.1 * hoch, "die Tiefen bleiben: {hoch} {tief}");
    let doppelt = effektiv(&v) / effektiv(&h);
    assert!(
        (doppelt - 2.0).abs() < 0.05,
        "der Regler geht gerade: {doppelt}"
    );
    // Nachgerechnet am Prüfsägezahn: 20 dB unter dem Ton.
    let anteil = effektiv(&v) / effektiv(&ohne[9_600..24_000]);
    assert!((0.03..0.25).contains(&anteil), "Luft gegen Ton: {anteil}");
}

/// Von Hand, mit der echten Bank (`HADES_KLANGBAENKE`): was „Luft“, „M“ und die Klänge damit messen.
#[test]
#[ignore = "braucht die Klangbänke auf der Platte"]
fn der_chor_gemessen() {
    use super::katalog::{GeraeteArt, preset};
    let lufs = |x: &[(f32, f32)]| {
        let mut m = crate::analyze::lautheit::Lautheitsmesser::neu(48_000, 0);
        x.iter().for_each(|(l, r)| m.schritt(*l, *r));
        m.fertig().momentan_max_lufs.unwrap_or(f64::NEG_INFINITY)
    };
    let akkord = |w: &[f32; super::GERAET_PARAM_MAX]| -> Vec<(f32, f32)> {
        let toene = [45u8, 57, 60, 64, 69].map(|n| spiele(n, w, 96_000, 84_000));
        (0..96_000)
            .map(|i| {
                toene
                    .iter()
                    .fold((0.0, 0.0), |a, t| (a.0 + t[i].0, a.1 + t[i].1))
            })
            .collect()
    };
    for kennung in [
        "threnos-gross",
        "threnos-stich",
        "threnos-ta",
        "threnos-melodie",
        "threnos-spruch",
        "threnos-summen",
    ] {
        let art = preset(GeraeteArt::Choir, kennung).expect(kennung);
        let mut w = art.werte_fuer("choir").unwrap();
        let luft = usize::from(param_index(GeraeteStimme::BankPoly, "sample.air").unwrap());
        for menge in [0.0, 0.3, 0.6, 1.0] {
            w[luft] = menge;
            let x = akkord(&w);
            let x = &x[..];
            let (hoch, _) = geteilt(&x[24_000..84_000], 5_000.0);
            println!(
                "{kennung:<16} Luft {menge:.1}: {:>6.1} LUFS, über 5 kHz {:>6.1} dB, Anfang {:>6.1} dB",
                lufs(x),
                20.0 * hoch.log10(),
                20.0 * effektiv(&x[..4_800]).log10()
            );
        }
        println!(
            "  eigene Luft {:?}",
            art.werte_fuer("choir").map(|w| w[luft])
        );
    }
}

/// Mehrstimmig ohne Gleiten; mit Gleiten bindet ein neuer Ton an den gehaltenen. Welchen eines Akkords er nimmt, sucht
/// der Pool (`ein_gleitender_akkord_bleibt_mehrstimmig` in `polyphonie.rs`).
#[test]
fn gleiten_bindet_an_den_gehaltenen_ton() {
    klangbank::wuensche(BankKennung::Chor);
    let mut leitung = vec![0.0f32; KOPF];
    for (gleiten, bindet) in [(0.0, false), (0.1, true)] {
        let w = werte(&[("glide.seconds", gleiten)]);
        let mut z = GeraeteZustand::neu(GeraeteStimme::BankPoly, FS);
        z.anschlag(60, 100, &w, 1, Metallquelle::OHNE);
        for _ in 0..12_000 {
            z.naechstes_stereo_mit(&mut leitung);
        }
        assert_eq!(z.bindet(true), bindet);
        assert!(!z.bindet(false));
        z.binde(67, 100, &w, 2, Metallquelle::OHNE);
        let mut laut = 0.0f32;
        for _ in 0..12_000 {
            let (l, r) = z.naechstes_stereo_mit(&mut leitung);
            assert!(l.is_finite() && r.is_finite());
            laut = laut.max(l.abs()).max(r.abs());
        }
        assert!(laut > 0.01);
        z.loslassen();
        assert!(!z.bindet(true), "ein losgelassener Ton bindet nicht");
    }
}

#[test]
fn der_zustand_bleibt_klein() {
    assert!(
        std::mem::size_of::<Probenspieler>() <= 288,
        "{}",
        std::mem::size_of::<Probenspieler>()
    );
    const { assert!(SATZ_MAX >= 1) };
}

/// Von Hand, mit den echten Bänken (`HADES_KLANGBAENKE`): Jede lädt, jede klingt, der Pegel liegt im Rahmen.
#[test]
#[ignore = "braucht die Klangbänke auf der Platte"]
fn echte_baenke_laden() {
    let ordner = std::env::var("HADES_KLANGBAENKE").expect("HADES_KLANGBAENKE");
    for k in BankKennung::ALLE {
        let start = std::time::Instant::now();
        let bank = klangbank::Klangbank::laden(&std::path::Path::new(&ordner).join(k.ordner()))
            .unwrap_or_else(|satz| panic!("{}: {satz}", k.ordner()));
        println!(
            "{:<11} {:>6.1} MiB {:>5} ms, {} Ebenen",
            k.ordner(),
            bank.mib(),
            start.elapsed().as_millis(),
            bank.ebenen
        );
    }
}
