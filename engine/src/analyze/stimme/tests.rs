//! Der Kern an einer selbst gerechneten Stimme: Puls mit drei Formanten, Tonfolge mit Vibrato, dazwischen Rauschen als „S“.
use super::*;

const FS: u32 = 48_000;

/// Eine künstliche Phrase aus Tönen (MIDI, Sekunden), verstimmt um `cent`, mit Vibrato und einem Zischlaut je Silbe.
pub(crate) fn kunststimme(toene: &[(f32, f32)], cent: f32) -> Vec<f32> {
    let fs = FS as f32;
    let mut aus = Vec::new();
    let mut phase = 0.0f32;
    let mut zufall = 1u32;
    let mut formant = [[0.0f32; 2]; 3];
    for &(ton, sekunden) in toene {
        let n = (sekunden * fs) as usize;
        for i in 0..n {
            let t = i as f32 / fs;
            zufall = zufall.wrapping_mul(1_664_525).wrapping_add(1_013_904_223);
            let rausch = (zufall >> 9) as f32 / 4_194_304.0 - 1.0;
            let y = if t < 0.08 {
                rausch * 0.08 * (t / 0.02).min(1.0)
            } else {
                let vib = 0.25
                    * (std::f32::consts::TAU * 5.5 * t).sin()
                    * ((t - 0.2) * 5.0).clamp(0.0, 1.0);
                let hz = kern::ton_zu_hz(ton + cent / 100.0 + vib);
                phase = (phase + hz / fs).fract();
                let puls = if phase < hz / fs { 1.0 } else { 0.0 };
                let mut s = 0.0;
                for (z, (f, b)) in
                    formant
                        .iter_mut()
                        .zip([(700.0, 90.0), (1_200.0, 110.0), (2_600.0, 160.0)])
                {
                    let r = (-std::f32::consts::PI * b / fs).exp();
                    let w = 2.0 * r * (std::f32::consts::TAU * f / fs).cos() * z[0] - r * r * z[1]
                        + puls;
                    z[1] = z[0];
                    z[0] = w;
                    s += w * 0.09;
                }
                s * ((sekunden - t) * 20.0).clamp(0.0, 1.0)
            };
            aus.extend([y, y]);
        }
    }
    aus
}

fn phrase() -> Vec<f32> {
    kunststimme(&[(57.0, 0.7), (60.0, 0.7), (64.0, 0.7), (57.0, 0.7)], 35.0)
}

/// Untersuchen und Singen in einem Zug, wie die Hörprobe der Route.
fn forme(
    pcm: &[f32],
    abtastrate: u32,
    wahl: &Stimmwahl,
    weiter: &mut dyn FnMut(f32) -> bool,
) -> Result<(Vec<f32>, Befund), Abgebrochen> {
    Vorrat::neu(pcm.to_vec(), abtastrate, weiter)?.singe(wahl, weiter)
}

/// Nur lesen: derselbe Weg wie an der Route, ohne Schreiber wird nichts gerendert.
pub(crate) fn untersuche(pcm: &[f32]) -> Befund {
    let frames = (pcm.len() / 2) as u64;
    forme_lang::<Abgebrochen>(
        frames,
        FS,
        60 * u64::from(FS),
        &Stimmwahl::default(),
        &mut |von, anzahl| Ok(pcm[2 * von as usize..2 * (von + anzahl) as usize].to_vec()),
        None,
        &mut |_| true,
    )
    .unwrap()
}

fn toene_nachher(pcm: &[f32]) -> Vec<f32> {
    let b = untersuche(pcm);
    b.linie.vorher.into_iter().filter(|t| *t > 0.0).collect()
}

/// Mittlerer Abstand zum nächsten Ton der a-Moll-Leiter in Halbtönen.
fn neben_der_leiter(toene: &[f32]) -> f32 {
    toene
        .iter()
        .map(|t| (t - kern::leiterton(0, 9.0, *t, 0.0)).abs())
        .sum::<f32>()
        / toene.len() as f32
}

#[test]
fn harter_tonfang_zieht_die_verstimmte_phrase_auf_die_leiter() {
    let pcm = phrase();
    let vorher = neben_der_leiter(&toene_nachher(&pcm));
    let wahl = Stimmwahl {
        tonfang: 1.0,
        vibrato: 0.0,
        grundton: Some(9),
        skala: Some(Skala::Moll),
        ..Default::default()
    };
    let (aus, befund) = forme(&pcm, FS, &wahl, &mut |_| true).unwrap();
    assert_eq!(aus.len(), pcm.len());
    let nachher = neben_der_leiter(&toene_nachher(&aus));
    assert!(vorher > 0.25, "Ausgangslage {vorher}");
    assert!(nachher < 0.08, "nach dem Tonfang {nachher}");
    assert!(!befund.tonart_erkannt && befund.linie.nachher.iter().any(|t| *t > 0.0));
}

#[test]
fn tonart_kommt_aus_der_melodie() {
    let pcm = kunststimme(
        &[
            (57.0, 0.8),
            (60.0, 0.5),
            (64.0, 0.5),
            (62.0, 0.4),
            (59.0, 0.4),
            (57.0, 0.9),
        ],
        0.0,
    );
    let b = untersuche(&pcm);
    assert_eq!((b.grundton, b.skala), (9, Skala::Moll));
    assert!(b.silben >= 4 && b.stimmhaft > 0.5, "{b:?}");
}

#[test]
fn verschieben_aendert_den_ton_und_nicht_die_laenge() {
    let pcm = phrase();
    let wahl = Stimmwahl {
        tonhoehe: 7.0,
        ..Default::default()
    };
    let (aus, _) = forme(&pcm, FS, &wahl, &mut |_| true).unwrap();
    let mitte = |v: &[f32]| v.iter().sum::<f32>() / v.len() as f32;
    let hub = mitte(&toene_nachher(&aus)) - mitte(&toene_nachher(&pcm));
    assert!((hub - 7.0).abs() < 0.35, "Hub {hub}");
}

#[test]
fn jedes_preset_klingt_bleibt_endlich_und_ist_gleich_laut() {
    let pcm = phrase();
    let rms = |x: &[f32]| (x.iter().map(|v| v * v).sum::<f32>() / x.len() as f32).sqrt();
    let katalog = katalog();
    for p in katalog["presets"].as_array().unwrap() {
        let mut werte = p["werte"].clone();
        werte["bpm"] = 140.0.into();
        let wahl: Stimmwahl =
            serde_json::from_value(werte).unwrap_or_else(|e| panic!("{}: {e}", p["kennung"]));
        let (aus, b) = forme(&pcm, FS, &wahl, &mut |_| true).unwrap();
        assert_eq!(aus.len(), pcm.len());
        assert!(
            aus.iter().all(|x| x.is_finite() && x.abs() <= 1.0),
            "{}",
            p["kennung"]
        );
        let d = 20.0 * (rms(&aus) / rms(&pcm)).log10();
        // Der Vorbeiflug ist fern leise und nur nah laut. Angeglichen wird an den lauten Stellen, über alles gemessen
        // liegt er darum tiefer als ein Preset mit stehendem Pegel.
        let grenze = if p["kennung"] == "vorbeiflug" {
            9.0
        } else {
            6.0
        };
        assert!(
            d.abs() < grenze,
            "{}: {d} dB, Ausgleich {}",
            p["kennung"],
            b.ausgleich_db
        );
    }
}

#[test]
fn schnipsel_wiederholt_im_takt_und_laesst_den_rest_stehen() {
    let pcm = phrase();
    let mut wahl = Stimmwahl {
        bpm: 120.0,
        schnipsel_silbe: false,
        schnipsel_tor: 1.0,
        ..Default::default()
    };
    let (glatt, _) = forme(&pcm, FS, &wahl, &mut |_| true).unwrap();
    wahl.schnipsel[4..8].fill(true);
    let (aus, _) = forme(&pcm, FS, &wahl, &mut |_| true).unwrap();
    // Bei 120 BPM dauert ein Sechzehntel 6000 Frames.
    let mitte = |s: usize| &aus[2 * (s * 6_000 + 1_000)..2 * (s * 6_000 + 5_000)];
    let ab: f32 = mitte(4)
        .iter()
        .zip(mitte(5))
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max);
    assert!(ab < 1e-3, "Wiederholung weicht ab: {ab}");
    let ruhig: f32 = aus[..2 * 23_000]
        .iter()
        .zip(&glatt[..2 * 23_000])
        .map(|(a, b)| (a - b).abs())
        .fold(0.0, f32::max);
    assert!(ruhig < 1e-3, "vor dem Schnipsel verändert: {ruhig}");
}

#[test]
fn zischbremse_nimmt_das_s_und_laesst_den_vokal() {
    let pcm = phrase();
    let (mut l, mut r): (Vec<f32>, Vec<f32>) = pcm
        .as_chunks::<2>()
        .0
        .iter()
        .map(|f| (f[0] * 4.0, f[1] * 4.0))
        .unzip();
    let vor = l.clone();
    effekte::zischbremse(&mut l, &mut r, FS as f32, 1.0);
    let e = |x: &[f32], a: usize, b: usize| x[a..b].iter().map(|v| v * v).sum::<f32>();
    // Zweite Silbe: „S“ in 0,70…0,78 s, Vokal ab 0,9 s.
    let s = 10.0 * (e(&l, 35_000, 37_200) / e(&vor, 35_000, 37_200)).log10();
    let v = 10.0 * (e(&l, 44_000, 60_000) / e(&vor, 44_000, 60_000)).log10();
    assert!(s < -4.0, "S nur {s} dB");
    assert!(v > -1.0, "Vokal {v} dB");
}

#[test]
fn abbruch_haelt_die_rechnung_an() {
    let pcm = phrase();
    let mut n = 0;
    let e = forme(&pcm, FS, &Stimmwahl::default(), &mut |_| {
        n += 1;
        n < 4
    });
    assert_eq!(e.err(), Some(Abgebrochen));
}

/// Eine lange Aufnahme in Abschnitten: gleiche Länge, keine Knackser an den Nähten, eine durchgehende Melodielinie.
#[test]
fn lange_aufnahme_laeuft_in_abschnitten_ohne_naht() {
    let eine = phrase();
    let mut pcm = Vec::new();
    while pcm.len() / 2 < 40 * FS as usize {
        pcm.extend_from_slice(&eine);
        pcm.extend(std::iter::repeat_n(0.0f32, FS as usize / 2));
    }
    let frames = pcm.len() as u64 / 2;
    let wahl = Stimmwahl {
        tonfang: 1.0,
        ..Default::default()
    };
    let fenster = 15 * u64::from(FS);
    let mut stuecke = 0;
    let mut lies = |von: u64, n: u64| -> Result<Vec<f32>, Abgebrochen> {
        assert!(n <= fenster);
        stuecke += 1;
        Ok(pcm[von as usize * 2..(von + n) as usize * 2].to_vec())
    };
    let mut aus = Vec::new();
    let mut schreibe = |x: &[f32]| -> Result<(), Abgebrochen> {
        aus.extend_from_slice(x);
        Ok(())
    };
    let b = forme_lang(
        frames,
        FS,
        fenster,
        &wahl,
        &mut lies,
        Some(&mut schreibe),
        &mut |_| true,
    )
    .unwrap_or_else(|_| panic!("abgebrochen"));
    assert!(stuecke >= 3, "nur {stuecke} Abschnitte");
    assert_eq!(aus.len(), pcm.len());
    let sprung = |x: &[f32]| {
        let frames = x.as_chunks::<2>().0;
        frames
            .iter()
            .zip(&frames[1..])
            .map(|(a, b)| (a[0] - b[0]).abs())
            .fold(0.0, f32::max)
    };
    let (vorher, nachher) = (sprung(&pcm), sprung(&aus));
    assert!(nachher < 2.0 * vorher, "Sprung {nachher} gegen {vorher}");
    let n = frames as usize / linienschritt(FS);
    assert!(b.linie.vorher.len().abs_diff(n) <= 1);
    assert_eq!(b.linie.vorher.len(), b.linie.nachher.len());
}

/// Der Sog liegt vor dem Einsatz, schwillt an und lässt die Silbe selbst in Ruhe.
#[test]
fn sog_schwillt_vor_dem_einsatz_an() {
    let stille = FS as usize;
    let mut pcm = vec![0.0f32; stille * 2];
    pcm.extend(phrase());
    let glatt = Stimmwahl::default();
    let wahl = Stimmwahl {
        sog: 0.7,
        sog_takte: 0.5,
        ..Default::default()
    };
    let (a, _) = forme(&pcm, FS, &glatt, &mut |_| true).unwrap();
    let (b, _) = forme(&pcm, FS, &wahl, &mut |_| true).unwrap();
    let kraft = |von: f32, bis: f32| {
        let i = |s: f32| (s * FS as f32) as usize * 2;
        a[i(von)..i(bis)]
            .iter()
            .zip(&b[i(von)..i(bis)])
            .map(|(x, y)| (x - y) * (x - y))
            .sum::<f32>()
    };
    assert!(kraft(0.75, 0.95) > 4.0 * kraft(0.2, 0.4));
    assert!(kraft(0.75, 0.95) > 1e-3);
}

#[test]
fn farben_beschneiden_das_band_und_halten_den_pegel() {
    let pcm = phrase();
    for farbe in [Farbe::Telefon, Farbe::Trichter, Farbe::Funk] {
        let wahl = Stimmwahl {
            farbe,
            ..Default::default()
        };
        let (aus, _) = forme(&pcm, FS, &wahl, &mut |_| true).unwrap();
        // Zweite Differenz misst die Höhen gegen die Kraft.
        let kraft = |x: &[f32]| x.iter().map(|v| v * v).sum::<f32>();
        let d = 10.0 * (kraft(&aus) / kraft(&pcm)).log10();
        assert!(d.abs() < 7.0, "{farbe:?}: {d} dB");
        assert!(aus.as_chunks::<2>().0.iter().all(|f| f[0] == f[1]));
    }
}

/// Das Klangbild zeigt, was die Kehle tut: Bei plus zwölf Halbtönen wandern die Formanten um eine Oktave nach oben.
#[test]
fn klangbild_zeigt_die_verschobenen_formanten() {
    let pcm = phrase();
    let wahl = Stimmwahl {
        kehle: 7.0,
        ..Default::default()
    };
    let (_, b) = forme(&pcm, FS, &wahl, &mut |_| true).unwrap();
    let schwerpunkt = |k: &[f32]| {
        let p: Vec<f32> = k.iter().map(|d| 10f32.powf(d / 10.0)).collect();
        p.iter().enumerate().map(|(i, x)| i as f32 * x).sum::<f32>() / p.iter().sum::<f32>()
    };
    let k = &b.klangbild;
    assert_eq!(k.vorher.len(), klangbild::PUNKTE);
    let weg = schwerpunkt(&k.nachher) - schwerpunkt(&k.vorher);
    // Sieben Halbtöne sind 5,7 Punkte auf der Achse.
    assert!((2.0..12.0).contains(&weg), "Schwerpunkt wandert um {weg}");
}

/// Vier Harmonien, ein Vocoder über eine Akkordfolge und die Leitstimme: neun Lagen, verspätet und unverspätet.
fn grosse_besetzung() -> Stimmwahl {
    let mut wahl = Stimmwahl {
        tonfang: 0.8,
        dopplung: 0.35,
        art: Art::Vocoder,
        art_anteil: 0.5,
        traeger: wahl::Traeger::Akkordfolge,
        ..Default::default()
    };
    for (h, stufen) in wahl.harmonien.iter_mut().zip([2, 4, -3, -7]) {
        h.stufen = stufen;
    }
    wahl
}

fn bits(x: &[f32]) -> Vec<u32> {
    x.iter().map(|v| v.to_bits()).collect()
}

fn nacheinander(v: &Vorrat, wahl: &Stimmwahl, lagen: &[Lage]) -> [Vec<f32>; 3] {
    use kern::{BLOCK, Stimme, Werkbank};
    let (frames, fs, je) = (v.frames(), v.abtastrate as f32, linienschritt(v.abtastrate));
    let mut l = vec![0.0f32; frames];
    let mut r = vec![0.0f32; frames];
    let mut linie = vec![0.0f32; frames / je + 1];
    let mut w = Box::new(Werkbank::LEER);
    for (nr, lage) in lagen.iter().enumerate() {
        let mut stimme = Stimme::neu(fs, lage.saat);
        stimme.setze_versatz(lage.versatz);
        stimme.starte_mit(lage.ton.round().clamp(0.0, 127.0) as u8, 100, &lage.werte);
        *w = Werkbank::LEER;
        let (mut alt, mut p) = (0.0f32, 0usize);
        while p < frames && !stimme.ruht() {
            if let Some(ton) = traegerton(
                lage,
                &v.spur,
                wahl,
                9,
                Skala::Moll,
                v.mitte,
                p,
                fs,
                &mut alt,
            ) {
                stimme.gleite(ton);
            }
            let (bl, br) = stimme.naechster_block(&mut w, &v.spur, &v.tafeln);
            if nr == 0
                && let Some(z) = linie.get_mut(p / je)
            {
                *z = if lage.folge == Folge::Keine {
                    w.gesungen
                } else {
                    alt
                };
            }
            for i in 0..BLOCK {
                let q = p + lage.spaet + i;
                let (Some(zl), Some(zr)) = (l.get_mut(q), r.get_mut(q)) else {
                    break;
                };
                *zl += bl[i] * lage.links;
                *zr += br[i] * lage.rechts;
            }
            p += BLOCK;
        }
    }
    [l, r, linie]
}

/// Gleich wie viele Fäden singen und in wie großen Stücken summiert wird: Es kommt Bit für Bit dasselbe heraus.
#[test]
fn gleichzeitig_gesungen_ist_bitgleich_mit_nacheinander() {
    let v = Vorrat::neu(phrase(), FS, &mut |_| true).unwrap();
    let wahl = grosse_besetzung();
    let lagen = besetzung(&wahl, 9, Skala::Moll, v.mitte, FS as f32);
    assert_eq!(lagen.len(), 9);
    assert!(lagen.iter().any(|l| l.spaet % kern::BLOCK != 0));
    let soll = nacheinander(&v, &wahl, &lagen);
    assert!(soll[0].iter().any(|x| x.abs() > 0.01));
    let buehne = lagen::Buehne {
        vorrat: &v,
        spur: &v.spur,
        wahl: &wahl,
        grundton: 9,
        skala: Skala::Moll,
    };
    for (faeden, stueck) in [
        (1, 1 << 20),
        (4, 1 << 20),
        (9, 4_096),
        (3, 20_000),
        (64, 64),
    ] {
        let g = lagen::singe_mit(&lagen, &buehne, faeden, stueck, &mut |_| true).unwrap();
        for (ist, soll) in [&g.links, &g.rechts, &g.linie].into_iter().zip(&soll) {
            assert!(
                bits(ist) == bits(soll),
                "{faeden} Fäden, Stücke zu {stueck}"
            );
        }
    }
}

/// Ein Vorrat, viele Drehs: Jeder klingt genau wie die ganze Rechnung über die Datei, und keiner verändert den nächsten.
#[test]
fn aus_dem_vorrat_gesungen_ist_bitgleich_mit_der_ganzen_rechnung() {
    let pcm = phrase();
    let v = Vorrat::neu(pcm.clone(), FS, &mut |_| true).unwrap();
    assert!(v.bytes() > size_of_val(&pcm[..]) as u64);
    let einfach = Stimmwahl {
        tonfang: 0.45,
        kehle: 3.0,
        ..Default::default()
    };
    for wahl in [&einfach, &grosse_besetzung(), &einfach] {
        let mut lang = Vec::new();
        let b = forme_lang::<Abgebrochen>(
            (pcm.len() / 2) as u64,
            FS,
            60 * u64::from(FS),
            wahl,
            &mut |von, n| Ok(pcm[2 * von as usize..2 * (von + n) as usize].to_vec()),
            Some(&mut |x: &[f32]| {
                lang.extend_from_slice(x);
                Ok(())
            }),
            &mut |_| true,
        )
        .unwrap();
        let (kurz, k) = v.singe(wahl, &mut |_| true).unwrap();
        assert!(bits(&kurz) == bits(&lang));
        assert_eq!(k, b);
    }
}

/// Der Abbruch erreicht auch die Fäden, die nicht selbst fragen dürfen.
#[test]
fn abbruch_beim_singen_haelt_alle_lagen_an() {
    let v = Vorrat::neu(phrase(), FS, &mut |_| true).unwrap();
    let mut n = 0;
    let e = v.singe(&grosse_besetzung(), &mut |_| {
        n += 1;
        n < 2
    });
    assert_eq!((e.err(), n), (Some(Abgebrochen), 2));
}
