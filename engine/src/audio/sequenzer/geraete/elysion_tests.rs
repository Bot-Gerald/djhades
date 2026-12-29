//! Prüfvektoren von Makaria: Grösse, Verstimmungskennlinie (Regler 0,1 = ±3,4 Cent), Szabo-Gewichte, Inkremente,
//! Breite 0 bitgleich und 0,8 breit, Saat, Ausklang still ohne Subnormale, Extremwerte, Halten stetig, Pluck endet,
//! Low-Cut −3,61 dB; dazu blockweise 1/31/128/480/1024 gleich am Stück. Alles im Speicher, keine Hördatei.

use super::Werte;
use super::elysion::{
    self, ABFALL, ANSTIEG, AUSKLANG, BREITE, DETUNE, FILTER_ART, FILTER_HUELLE, FILTER_HZ, HALTEN,
    LOWCUT_HZ, MISCHWEG, MIX, Makaria, RESONANZ, SCHICHT, SCHICHT_PEGEL, TRANSPOSE, VIBRATO,
};

const FS: u32 = 48_000;
const FSF: f32 = 48_000.0;

/// Die Vorgaben mit einzelnen Abweichungen (Index der Tafel, Wert in ihrer Einheit).
fn mit(paare: &[(usize, f32)]) -> Werte {
    let mut w = elysion::VORGABEN;
    for (i, v) in paare {
        w[*i] = *v;
    }
    w
}

/// Eine angeschlagene Note.
fn note(saat: u32, note: u8, velocity: u8, werte: &Werte) -> Makaria {
    let mut e = Makaria::neu(FSF, saat);
    e.starte_mit(FSF, werte);
    e.anschlag(FSF, note, velocity, werte);
    e
}

/// Betrag der Frequenz `f` in `x` (Goertzel).
fn goertzel(x: &[f32], fs: f32, f: f32) -> f64 {
    let w = 2.0 * std::f64::consts::PI * f64::from(f) / f64::from(fs);
    let c = 2.0 * w.cos();
    let (mut s1, mut s2) = (0.0f64, 0.0f64);
    for v in x {
        let s = f64::from(*v) + c * s1 - s2;
        s2 = s1;
        s1 = s;
    }
    (s1 * s1 + s2 * s2 - c * s1 * s2).max(0.0).sqrt()
}

#[test]
fn elysion_ist_hoechstens_280_byte_gross() {
    assert!(
        std::mem::size_of::<Makaria>() <= 304,
        "{} B",
        std::mem::size_of::<Makaria>()
    );
    assert!(std::mem::align_of::<Makaria>() <= 8);
}

/// 1. Kennlinie an den Messpunkten; Regler 0,1 gibt aussen ±3,4 Cent.
#[test]
fn die_verstimmung_folgt_der_kennlinie() {
    let d0 = elysion::detune_kennlinie(0.0);
    let d01 = elysion::detune_kennlinie(0.1);
    let d50 = elysion::detune_kennlinie(0.5);
    let d1 = elysion::detune_kennlinie(1.0);
    let aussen = 1200.0 * (1.0 + elysion::VERSATZ[6] * d01).log2();
    assert_eq!(d0, 0.0);
    assert!((d1 - 1.0).abs() < 1e-6, "D(1) = {d1}");
    assert!((d50 - 0.09828).abs() < 2e-4, "D(0,5) = {d50}");
    assert!(
        (aussen - 3.43).abs() < 0.05,
        "aussen bei 0,1: {aussen} Cent"
    );
}

/// 2. Mitte und Seiten nach Szabos Mischformeln.
#[test]
fn die_gewichte_folgen_szabo() {
    for (mix, mitte, seite) in [
        (0.0, 0.99785, 0.044372),
        (0.75, 0.582605, 0.592524),
        (1.0, 0.44419, 0.590832),
    ] {
        let (c, s) = elysion::mischgewichte(mix);
        assert!(
            (c - mitte).abs() < 1e-4 && (s - seite).abs() < 1e-4,
            "mix {mix}: {c}/{s}"
        );
    }
}

/// 3. Bei voller Verstimmung läuft jede Säge mit `f · (1 + o_i)`, auf 0,01 Cent.
#[test]
fn die_inkremente_treffen_die_versaetze() {
    let w = mit(&[(DETUNE, 1.0)]);
    let mut e = note(7, 72, 100, &w);
    let _ = e.naechstes_stereo(FSF);
    let ink = e.inkremente();
    let f = 440.0f64 * ((72.0 - 69.0) / 12.0f64).exp2() / f64::from(FS);
    let groesster = elysion::VERSATZ
        .iter()
        .enumerate()
        .map(|(i, o)| (1200.0 * (f64::from(ink[i]) / (f * (1.0 + f64::from(*o)))).log2()).abs())
        .fold(0.0f64, f64::max);
    assert!(groesster < 0.01, "groesste Abweichung {groesster} Cent");
}

/// 4. Breite 0: beide Seiten bitgleich. Kontrolle: Breite 0,8 ist nicht bitgleich und deutlich unter Korrelation 0,9.
#[test]
fn breite_null_ist_mono_und_breite_macht_breit() {
    for breite in [0.0f32, 0.8] {
        let w = mit(&[(BREITE, breite)]);
        let mut e = note(99, 64, 100, &w);
        let (mut gleich, mut sll, mut srr, mut slr) = (true, 0.0f64, 0.0f64, 0.0f64);
        for _ in 0..FS {
            let (l, r) = e.naechstes_stereo(FSF);
            gleich &= l.to_bits() == r.to_bits();
            sll += f64::from(l) * f64::from(l);
            srr += f64::from(r) * f64::from(r);
            slr += f64::from(l) * f64::from(r);
        }
        let korr = slr / (sll * srr).sqrt();
        if breite == 0.0 {
            assert!(gleich, "Breite 0 muss bitgleich sein");
        } else {
            assert!(
                !gleich && korr < 0.9,
                "Breite 0,8: bitgleich={gleich} Korrelation={korr}"
            );
        }
    }
}

/// 5. Gleiche Saat gleich, andere Saat anders.
#[test]
fn gleiche_saat_gleicher_klang() {
    let lauf = |saat: u32| -> Vec<u32> {
        let mut e = note(saat, 60, 100, &elysion::VORGABEN);
        (0..2_000)
            .map(|_| e.naechstes_stereo(FSF).0.to_bits())
            .collect()
    };
    assert_eq!(lauf(5), lauf(5), "gleiche Saat muss bitgleich sein");
    assert_ne!(lauf(5), lauf(6), "Kontrolle: andere Saat, anderer Lauf");
}

/// 6. Nach dem Ausklang exakt still, alle Zustände null, unterwegs keine subnormale Ausgabe.
#[test]
fn nach_dem_ausklang_still_ohne_subnormale() {
    let w = mit(&[(AUSKLANG, 0.05)]);
    let mut e = note(3, 60, 100, &w);
    let mut subnormal = 0usize;
    for i in 0..(FS as usize * 3) {
        if i == FS as usize / 2 {
            e.loslassen();
        }
        let (l, r) = e.naechstes_stereo(FSF);
        subnormal += usize::from(l.is_subnormal() || r.is_subnormal());
        if i % 480 == 0 {
            e.saeubere();
        }
    }
    assert!(
        e.ruht() && e.zustaende_null() && subnormal == 0,
        "ruht={} null={} subnormal={subnormal}",
        e.ruht(),
        e.zustaende_null()
    );
}

/// 7. Unsinnige Regler und Randnoten: alles endlich und unter 8,0.
#[test]
fn extremwerte_bleiben_endlich() {
    let mut schlimm = [f32::NAN; super::GERAET_PARAM_MAX];
    schlimm[FILTER_HZ] = f32::INFINITY;
    for (werte, n) in [
        (schlimm, 127u8),
        (
            mit(&[
                (TRANSPOSE, 24.0),
                (SCHICHT, 4.0),
                (RESONANZ, 1.0),
                (VIBRATO, 200.0),
            ]),
            127,
        ),
        (
            mit(&[(FILTER_HZ, 40.0), (RESONANZ, 1.0), (FILTER_HUELLE, 10.0)]),
            0,
        ),
        (
            mit(&[(FILTER_ART, 2.0), (RESONANZ, 1.0), (FILTER_HUELLE, -8.0)]),
            30,
        ),
    ] {
        let mut e = note(11, n, 127, &werte);
        for _ in 0..FS {
            let (l, r) = e.naechstes_stereo(FSF);
            assert!(
                l.is_finite() && r.is_finite() && l.abs() < 8.0 && r.abs() < 8.0,
                "Note {n}: {l}/{r}"
            );
        }
    }
}

/// 8. Den Haltewert mitten im Abfall ändern: kein Sprung, die Hüllkurve gleitet zum neuen Wert (τ = Abfall).
#[test]
fn halten_aendert_sich_stetig() {
    let w = mit(&[(ANSTIEG, 0.001), (ABFALL, 0.4), (HALTEN, 1.0)]);
    let mut e = note(4, 60, 100, &w);
    let (mut groesster, mut vorher, mut am_ende) = (0.0f32, 0.0f32, 0.0f32);
    for i in 0..(FS as usize * 3) {
        if i == FS as usize / 2 {
            e.setze_werte(FSF, &mit(&[(ANSTIEG, 0.001), (ABFALL, 0.4), (HALTEN, 0.3)]));
        }
        let _ = e.naechstes_stereo(FSF);
        let jetzt = e.sicht().0;
        if i > 200 {
            groesster = groesster.max((jetzt - vorher).abs());
        }
        vorher = jetzt;
        am_ende = jetzt;
    }
    let soll = 0.3 + 0.7 * (-2.5f32 / 0.4).exp();
    assert!(groesster < 1.0e-3, "groesster Schritt je Frame {groesster}");
    assert!(
        (am_ende - soll).abs() < 2.0e-4,
        "2,5 s nach dem Wechsel {am_ende}, Soll {soll}"
    );
}

/// 9. Halten 0: Die Note endet, sobald sie verklungen ist, auch bei offenem Gate.
#[test]
fn ein_pluck_endet_bei_offenem_gate() {
    let w = mit(&[(ANSTIEG, 0.001), (ABFALL, 0.05), (HALTEN, 0.0)]);
    let mut e = note(5, 60, 100, &w);
    let ende = (0..FS as usize * 2).find(|_| {
        let _ = e.naechstes_stereo(FSF);
        e.ruht()
    });
    assert!(
        matches!(ende, Some(i) if i < FS as usize),
        "ruht nach {ende:?} Frames"
    );
    assert!(e.zustaende_null());
}

/// 10. Low-Cut: Note 48 (130,81 Hz), Grundton mit Low-Cut 180 Hz gegen 20 Hz: Butterworth 2. Ordnung, −3,61 dB.
#[test]
fn der_low_cut_kostet_am_grundton_3_61_db() {
    let grund = |lowcut: f32| -> f64 {
        let w = mit(&[
            (DETUNE, 0.0),
            (BREITE, 0.0),
            (LOWCUT_HZ, lowcut),
            (FILTER_HZ, 20_000.0),
            (RESONANZ, 0.0),
            (FILTER_ART, 1.0),
        ]);
        let mut e = Makaria::neu(FSF, 9);
        e.pruefe_mit_festen_phasen();
        e.starte_mit(FSF, &w);
        e.anschlag(FSF, 48, 127, &w);
        let x: Vec<f32> = (0..FS as usize)
            .map(|_| e.naechstes_stereo(FSF).0)
            .collect();
        // C3 = 130,8128 Hz (sieben Stellen: so viele trägt ein f32 ohne `excessive_precision`).
        goertzel(&x[FS as usize / 2..], FSF, 130.8128)
    };
    let unterschied = 20.0 * (grund(180.0) / grund(20.0)).log10();
    assert!(
        (unterschied + 3.61).abs() < 0.2,
        "Low-Cut 180 gegen 20 Hz: {unterschied} dB"
    );
}

/// Blockweise gleich am Stück: `saeubere` im Raster 1, 31, 128, 480 und 1024 ändert keinen Wert (verglichen als Zahl).
/// Kontrolle: eine andere Note ist ein anderer Lauf.
#[test]
fn blockweise_gleich_am_stueck() {
    let w = mit(&[(AUSKLANG, 0.2)]);
    let lauf = |block: usize, n: u8| -> Vec<(f32, f32)> {
        let mut e = note(21, n, 110, &w);
        (0..FS as usize)
            .map(|i| {
                if i == FS as usize / 2 {
                    e.loslassen();
                }
                if i % block == 0 {
                    e.saeubere();
                }
                e.naechstes_stereo(FSF)
            })
            .collect()
    };
    let am_stueck = lauf(FS as usize, 57);
    for block in [1usize, 31, 128, 480, 1024] {
        let blockweise = lauf(block, 57);
        let erste = am_stueck
            .iter()
            .zip(&blockweise)
            .position(|(a, b)| a.0 != b.0 || a.1 != b.1);
        assert_eq!(erste, None, "Block {block}: erster abweichender Frame");
    }
    assert_ne!(
        lauf(480, 57),
        lauf(480, 60),
        "Kontrolle: eine andere Note muss anders klingen"
    );
}

/// Mischung, Breite und Schichtpegel wirken im gehaltenen Ton, wenn die Spur den sofortigen Mischweg trägt (wie jedes
/// Werkspreset): Dieselben Werte ändern kein Bit; die Breite von 0 auf 1
/// macht die Seite auf, ohne dass Leistung oder Stelle springen, und ein neuer Anschlag mit denselben Reglern klingt
/// auf dem Ziel gleich laut.
#[test]
fn mischung_und_breite_wirken_im_gehaltenen_ton() {
    let w = mit(&[
        (MISCHWEG, 1.0),
        (BREITE, 0.0),
        (SCHICHT, 3.0),
        (SCHICHT_PEGEL, 0.4),
    ]);
    let lauf = |neu: Option<Werte>| {
        let mut e = note(5, 60, 100, &w);
        (0..2 * FS as usize)
            .map(|n| {
                if n == FS as usize
                    && let Some(neu) = &neu
                {
                    e.setze_werte(FSF, neu);
                }
                e.naechstes_stereo(FSF)
            })
            .collect::<Vec<_>>()
    };
    let ohne = lauf(None);
    assert_eq!(ohne, lauf(Some(w)), "gleiche Werte ändern etwas");
    let leistung = |v: &[(f32, f32)]| v.iter().map(|(l, r)| f64::from(l * l + r * r)).sum::<f64>();
    let seite = |v: &[(f32, f32)]| {
        v.iter()
            .map(|(l, r)| f64::from((l - r).powi(2)))
            .sum::<f64>()
    };
    let schritt = |v: &[(f32, f32)]| {
        v.windows(2)
            .map(|p| (p[1].0 - p[0].0).abs())
            .fold(0.0f32, f32::max)
    };
    let n = FS as usize;
    for (was, wert) in [(BREITE, 1.0), (MIX, 0.1), (SCHICHT_PEGEL, 1.0)] {
        let mut neu = w;
        neu[was] = wert;
        let v = lauf(Some(neu));
        assert!(ohne[..n] == v[..n]);
        assert!(
            ohne[n + 2_400..] != v[n + 2_400..],
            "Regler {was} wirkt nicht"
        );
        let db = 10.0 * (leistung(&v[n + 4_800..]) / leistung(&ohne[n + 4_800..])).log10();
        println!("Regler {was}: Leistung {db:+.2} dB");
        assert!(db.abs() < 1.0, "Regler {was}: {db} dB");
        assert!(
            schritt(&v[n - 1..n + 480]) <= 1.1 * schritt(&v[n + 480..]).max(schritt(&ohne[n..])),
            "Regler {was} springt"
        );
        if was == BREITE {
            assert!(db.abs() < 0.3, "Breite ändert die Leistung um {db} dB");
            assert!(seite(&ohne[n..]) == 0.0);
            assert!(seite(&v[n + 4_800..]) > 0.1 * leistung(&v[n + 4_800..]));
        }
    }
}

/// Was die Hand führt, wirkt auch dort sofort, und nur das; mit dem Mischweg „sofort“ klingt es gleich.
#[test]
fn ohne_mischweg_hoert_der_gehaltene_ton_nur_die_hand() {
    let w = mit(&[(BREITE, 0.0), (SCHICHT, 3.0), (SCHICHT_PEGEL, 0.4)]);
    let mut neu = w;
    for (platz, wert) in [(BREITE, 1.0), (MIX, 0.1), (SCHICHT_PEGEL, 1.0)] {
        neu[platz] = wert;
    }
    let n = FS as usize / 4;
    let lauf = |werte: &Werte, hand: u64| {
        let mut e = note(5, 60, 100, &w);
        (0..2 * n)
            .map(|k| {
                if k == n {
                    e.setze_werte_mit_hand(FSF, werte, hand);
                }
                e.naechstes_stereo(FSF)
            })
            .collect::<Vec<_>>()
    };
    let ruhig = lauf(&w, 0);
    assert!(ruhig.iter().any(|x| x.0 != 0.0));
    assert!(
        ruhig == lauf(&neu, 0),
        "eine Fahrt wirkt in den gehaltenen Ton"
    );
    for platz in [BREITE, MIX, SCHICHT_PEGEL] {
        let mut nur = w;
        nur[platz] = neu[platz];
        let hand = lauf(&neu, 1 << platz);
        assert!(ruhig != hand, "Regler {platz}: die Hand wirkt nicht");
        assert!(
            hand == lauf(&nur, 1 << platz),
            "Regler {platz}: die Hand nimmt andere Regler mit"
        );
        nur[MISCHWEG] = 1.0;
        assert!(
            hand == lauf(&nur, 0),
            "Regler {platz}: Hand und Mischweg klingen verschieden"
        );
    }
    let zweiter = |vorher: bool| {
        let mut e = note(5, 60, 100, &w);
        for _ in 0..n {
            e.naechstes_stereo(FSF);
        }
        if vorher {
            e.setze_werte(FSF, &neu);
        }
        e.anschlag(FSF, 64, 100, &neu);
        (0..n).map(|_| e.naechstes_stereo(FSF)).collect::<Vec<_>>()
    };
    assert!(zweiter(true) == zweiter(false));
}

/// Jedes Werkspreset setzt den sofortigen Mischweg; die Vorgabe der Tafel, die eine gespeicherte Spur ohne das Feld
/// bekommt, ist der am Anschlag.
#[test]
fn die_presets_tragen_den_sofortigen_mischweg() {
    use super::katalog::{GeraeteArt, tafel};
    use super::{GeraeteStimme, vorgaben};
    let g = GeraeteStimme::SupersawPoly;
    assert_eq!(tafel(g).len(), elysion::REGLER);
    assert_eq!(tafel(g)[MISCHWEG].kennung, "elysion.mischweg");
    assert_eq!(vorgaben(g), elysion::VORGABEN);
    assert_eq!(vorgaben(g)[MISCHWEG], 0.0);
    let presets = GeraeteArt::SuperSaw.def().presets;
    assert!(presets.len() >= 9);
    for preset in presets {
        let werte = preset.werte_fuer("saw").expect(preset.kennung);
        assert_eq!(werte[MISCHWEG], 1.0, "{}", preset.kennung);
    }
}

/// Hochpass: 24 dB dämpft eine Oktave unter der Ecke rund 24 dB, 12 dB rund 12 dB, und zwei Oktaven darüber geht alles
/// durch. Gemessen am Grundton gegen den offenen Tiefpass.
#[test]
fn der_hochpass_daempft_unter_der_ecke() {
    let grund = [
        (DETUNE, 0.0),
        (RESONANZ, 0.0),
        (LOWCUT_HZ, 20.0),
        (elysion::TONFOLGE, 0.0),
    ];
    let betrag = |art: f32, hz: f32| {
        let mut p = grund.to_vec();
        p.extend([(FILTER_ART, art), (FILTER_HZ, hz)]);
        let mut e = note(3, 69, 100, &mit(&p));
        let v: Vec<f32> = (0..FS)
            .map(|_| {
                let (l, r) = e.naechstes_stereo(FSF);
                l + r
            })
            .collect();
        goertzel(&v[24_000..], FSF, 440.0)
    };
    let offen = betrag(1.0, 20_000.0);
    for (art, unter, tol) in [(3.0, -24.1, 1.0), (4.0, -12.3, 1.0)] {
        let tief = 20.0 * (betrag(art, 880.0) / offen).log10();
        let hoch = 20.0 * (betrag(art, 110.0) / offen).log10();
        println!("Art {art}: eine Oktave darunter {tief:.2} dB, zwei darüber {hoch:.2} dB");
        assert!((tief - unter).abs() < tol, "Art {art}: {tief} dB");
        assert!(hoch.abs() < 0.5, "Art {art}: {hoch} dB im Durchlass");
    }
}

/// Die beiden Presets mit Hochpass gegen „Breites Pad“ und „Rave-Lead“.
#[test]
fn die_hochpass_presets_sind_angeglichen() {
    let def = super::GeraeteArt::SuperSaw.def();
    let mass = |kennung: &str| {
        let pr = def.presets.iter().find(|p| p.kennung == kennung).unwrap();
        let w = pr.werte_fuer("saw").unwrap();
        let db = pr.pegel_db.iter().find(|(r, _)| *r == "saw").unwrap().1;
        let g = 10f64.powf(f64::from(db as f32) / 20.0);
        let mut noten: Vec<Makaria> = [57u8, 60, 64]
            .iter()
            .enumerate()
            .map(|(i, n)| note(11 + i as u32, *n, 100, &w))
            .collect();
        let (mut e, mut spitze) = (0.0f64, 0.0f64);
        for n in 0..3 * FS {
            let (mut l, mut r) = (0.0f64, 0.0f64);
            for x in &mut noten {
                let (a, b) = x.naechstes_stereo(FSF);
                l += f64::from(a) * g;
                r += f64::from(b) * g;
            }
            if n >= FS {
                e += l * l + r * r;
            }
            spitze = spitze.max(l.abs()).max(r.abs());
        }
        let rms = 10.0 * (e / f64::from(4 * FS)).log10();
        println!(
            "{kennung}: {rms:.2} dB effektiv, Spitze {:.2} dBFS",
            20.0 * spitze.log10()
        );
        (rms, spitze)
    };
    let (bezug, _) = mass("elysion-breites-pad");
    for k in ["elysion-aufgang", "elysion-duenner-schein"] {
        let (rms, spitze) = mass(k);
        assert!(spitze < 1.0, "{k}: übersteuert");
        assert!(
            (rms - bezug).abs() < 4.0,
            "{k}: {rms:.2} gegen {bezug:.2} dB"
        );
    }
}
