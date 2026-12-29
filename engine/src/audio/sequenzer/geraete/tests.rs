//! Der Vertrag der Beatgeräte als Test.

use super::super::Klangzustand;
use super::katalog::{GeraeteArtDef, ParamDef};
use super::*;
use crate::audio::{Abfall, KlangParam, Klangart, Mixer, Sequenzer};
use crate::commands::{AudioBefehl, Befehlsart, SeqBefehl, Seqadresse};
use crate::deck::DeckId;
use std::collections::HashSet;

fn alle_arten() -> impl Iterator<Item = &'static GeraeteArtDef> {
    GeraeteArt::ALLE.into_iter().map(GeraeteArt::def)
}

fn im_bereich(p: &ParamDef, wert: f64) -> bool {
    match p.stufen {
        Some(stufen) => wert.fract() == 0.0 && wert >= 0.0 && (wert as usize) < stufen.len(),
        None => wert >= p.min && wert <= p.max,
    }
}

#[test]
fn jede_tafel_passt_in_den_laufzeitblock() {
    for s in GeraeteStimme::ALLE {
        let n = tafel(s).len();
        assert!(
            (1..=GERAET_PARAM_MAX).contains(&n),
            "{}: {n} Parameter",
            s.name()
        );
    }
}

#[test]
fn kennungen_sind_eindeutig() {
    let alte: HashSet<&str> = Klangart::ALLE.iter().map(|k| k.name()).collect();
    let alte_regler: HashSet<&str> = KlangParam::ALLE.iter().map(|p| p.name()).collect();

    let mut arten = HashSet::new();
    for a in GeraeteArt::ALLE {
        assert!(arten.insert(a.name()), "Geräteart {} doppelt", a.name());
        assert_eq!(art_von_name(a.name()), Some(a));
    }
    let mut stimmen = HashSet::new();
    for s in GeraeteStimme::ALLE {
        assert!(stimmen.insert(s.name()), "Stimme {} doppelt", s.name());
        assert!(
            !alte.contains(s.name()),
            "{} verdeckt eine alte Klangart",
            s.name()
        );
        let mut kennungen = HashSet::new();
        for p in tafel(s) {
            assert!(
                kennungen.insert(p.kennung),
                "{}: {} doppelt",
                s.name(),
                p.kennung
            );
            assert!(p.kennung.contains('.'), "{} ohne Punkt", p.kennung);
            assert!(
                !alte_regler.contains(p.kennung),
                "{} ist ein alter Reglername",
                p.kennung
            );
        }
    }
    let mut presets = HashSet::new();
    let mut vorlagen = HashSet::new();
    for def in alle_arten() {
        let mut rollen = HashSet::new();
        for r in def.rollen {
            assert!(
                rollen.insert(r.rolle),
                "{}: Rolle {} doppelt",
                def.art,
                r.rolle
            );
        }
        let mut gruppen = HashSet::new();
        for g in def.gruppenregler {
            assert!(
                gruppen.insert(g.kennung),
                "{}: Gruppenregler {} doppelt",
                def.art,
                g.kennung
            );
        }
        for p in def.presets {
            assert!(presets.insert(p.kennung), "Preset {} doppelt", p.kennung);
            assert_eq!(
                p.art.def().art,
                def.art,
                "Preset {} hängt an der falschen Art",
                p.kennung
            );
        }
        for v in def.vorlagen {
            assert!(vorlagen.insert(v.kennung), "Vorlage {} doppelt", v.kennung);
        }
    }
}

#[test]
fn jede_klangart_der_rollen_existiert() {
    for def in alle_arten() {
        assert!(!def.rollen.is_empty(), "{} ohne Rollen", def.art);
        for r in def.rollen {
            assert_eq!(
                Klangart::von_name(r.stimme.name()),
                Some(Klangart::Geraet(r.stimme)),
                "{}: {}",
                def.art,
                r.rolle
            );
            assert_eq!(stimme_von_name(r.stimme.name()), Some(r.stimme));
            assert!(matches!(r.note_mode, "oneShot" | "gate"), "{}", r.rolle);
        }
        for g in def.gruppenregler {
            let ziele: Vec<&str> = match g.rollen {
                Some(liste) => liste.to_vec(),
                None => def.rollen.iter().map(|r| r.rolle).collect(),
            };
            for rolle in ziele {
                let r = def
                    .rolle(rolle)
                    .unwrap_or_else(|| panic!("{}: {rolle} fehlt", g.kennung));
                let i = param_index(r.stimme, g.param)
                    .unwrap_or_else(|| panic!("{}: {} fehlt bei {rolle}", g.kennung, g.param));
                // Die Tafel von `bankpoly` teilen sich sechs Geräte: Was beim Schlagwerk alle zwölf Spuren zugleich
                // stellt, ist bei den übrigen ein Regler ihrer einen Spur.
                assert!(
                    r.stimme == GeraeteStimme::BankPoly
                        || tafel(r.stimme)[usize::from(i)].sichtbar == Sichtbar::Gruppe,
                    "{}: {}",
                    g.kennung,
                    g.param
                );
            }
        }
        for v in def.vorlagen {
            for (rolle, zeile) in v.zeilen {
                assert!(def.rolle(rolle).is_some(), "{}: {rolle}", v.kennung);
                assert_eq!(zeile.chars().count(), 16, "{}: {rolle}", v.kennung);
                assert!(
                    zeile.chars().all(|c| matches!(c, '.' | 'x' | 'X')),
                    "{}",
                    v.kennung
                );
            }
            assert!(v.toene.is_empty() || v.toene.len() == 16, "{}", v.kennung);
            if !v.toene.is_empty() {
                assert!(
                    def.rolle(v.tonrolle).is_some(),
                    "{}: {}",
                    v.kennung,
                    v.tonrolle
                );
            }
            assert!(!v.noten().is_empty(), "{} ist leer", v.kennung);
        }
    }
}

#[test]
fn jede_vorgabe_liegt_im_bereich() {
    for s in GeraeteStimme::ALLE {
        for p in tafel(s) {
            assert!(p.min < p.max, "{}", p.kennung);
            assert!(
                im_bereich(p, p.vorgabe),
                "{}: Vorgabe {}",
                p.kennung,
                p.vorgabe
            );
            if let Some(m) = p.mitte {
                assert!(m > p.min && m < p.max, "{}: Mitte {m}", p.kennung);
            }
            if p.kurve == Kurve::Log {
                assert!(p.min > 0.0, "{}: log ab {}", p.kennung, p.min);
            }
            assert_eq!(
                p.kurve == Kurve::Stufen,
                p.stufen.is_some(),
                "{}",
                p.kennung
            );
        }
    }
}

#[test]
fn jede_presetkennung_steht_in_der_tafel_und_im_bereich() {
    for def in alle_arten() {
        // Ein Preset „Grund“ (die Vorgaben der Tafel) haben vier Geräte. Der Rest des Tests gilt für alle.
        let art = art_von_name(def.art).unwrap();
        if !matches!(
            art,
            GeraeteArt::ClubDrums
                | GeraeteArt::SuperSaw
                | GeraeteArt::TransitionFx
                | GeraeteArt::Choir
                | GeraeteArt::Strings
                | GeraeteArt::Brass
                | GeraeteArt::Guitar
                | GeraeteArt::Percussion
                | GeraeteArt::Keys
                | GeraeteArt::Tutti
                | GeraeteArt::Slicer
                | GeraeteArt::StringBass
                | GeraeteArt::PhaseSynth
        ) {
            let grund = format!("{}-grund", def.anzeigename.to_lowercase());
            let p = preset(art, &grund).unwrap_or_else(|| panic!("{grund}"));
            assert_eq!(p.name, "Grund");
        }
        for pr in def.presets {
            for a in pr.abweichungen {
                let r = def
                    .rolle(a.rolle)
                    .unwrap_or_else(|| panic!("{}: Rolle {}", pr.kennung, a.rolle));
                let i = param_index(r.stimme, a.kennung).unwrap_or_else(|| {
                    panic!("{}: {} nicht in {}", pr.kennung, a.kennung, r.stimme.name())
                });
                let pd = &tafel(r.stimme)[usize::from(i)];
                assert!(
                    im_bereich(pd, a.wert),
                    "{}: {}.{} = {} ausserhalb {}..{}",
                    pr.kennung,
                    a.rolle,
                    a.kennung,
                    a.wert,
                    pd.min,
                    pd.max
                );
            }
            for r in def.rollen {
                let n = pr
                    .pegel_db
                    .iter()
                    .filter(|(rolle, _)| *rolle == r.rolle)
                    .count();
                assert_eq!(n, 1, "{}: Pegel von {}", pr.kennung, r.rolle);
                let db = pr.pegel_db_fuer(r.rolle).unwrap();
                assert!((-60.0..=0.0).contains(&db), "{}: {db} dB", pr.kennung);
                assert!(pr.werte_fuer(r.rolle).is_some());
            }
            assert_eq!(
                pr.pegel_db.len(),
                def.rollen.len(),
                "{}: fremde Pegelrolle",
                pr.kennung
            );
        }
    }
}

/// Die Vorgabe der Färbung (0,5) ist ein Vokal des Chors; an jeder anderen Bank wählte sie eine falsche Spielart. Darum
/// nennt jedes Preset über den Klangbänken seine Bank und seine Spielart selbst, und den Raum dazu.
#[test]
fn jedes_bankpreset_nennt_bank_und_spielart() {
    let platz = |k| usize::from(param_index(GeraeteStimme::BankPoly, k).unwrap());
    let mut gezaehlt = 0;
    for def in alle_arten().filter(|d| d.front == "klangbank") {
        for pr in def.presets {
            assert!(super::katalog::preset_raum(pr.kennung).is_some());
            let mut schlaege = Vec::new();
            for r in def.rollen {
                for k in ["sample.bank", "sample.color", "amp.levelDb"] {
                    let n = pr
                        .abweichungen
                        .iter()
                        .filter(|a| a.rolle == r.rolle && a.kennung == k)
                        .count();
                    assert_eq!(n, 1, "{}/{}: {k}", pr.kennung, r.rolle);
                }
                let werte = pr.werte_fuer(r.rolle).unwrap();
                let bank = werte[platz("sample.bank")];
                assert!(bank >= 1.0, "{}: der Chor gehört Threnos", pr.kennung);
                assert_eq!(bank == 6.0, def.art == "percussion", "{}", pr.kennung);
                schlaege.push(werte[platz("sample.hit")]);
                gezaehlt += 1;
            }
            if def.art == "percussion" {
                assert!(schlaege.iter().all(|s| (1.0..=68.0).contains(s)));
                let n = schlaege.len();
                schlaege.sort_by(f32::total_cmp);
                schlaege.dedup();
                assert_eq!(schlaege.len(), n, "{}: ein Schlag doppelt", pr.kennung);
            } else {
                assert_eq!(schlaege, [0.0], "{}", pr.kennung);
            }
        }
    }
    assert_eq!(gezaehlt, 31 + 5 * 12);
}

/// Ein Gummibass federt in jeder Note gleich: Die Welle läuft im Takt und beginnt mit der Note neu, die Filterhülle hält nichts
/// zurück, sonst stünde der Filter vor dem zweiten Aufschwung offen.
#[test]
fn die_gummibaesse_federn_mit_jeder_note_neu() {
    let platz = |k| usize::from(param_index(GeraeteStimme::MonoOta, k).unwrap());
    for kennung in [
        "lethe-spannband",
        "lethe-spannband-doppelt",
        "lethe-trampolin",
        "lethe-dreier",
    ] {
        let werte = preset(GeraeteArt::MonoSynth, kennung)
            .expect(kennung)
            .werte_fuer("synth")
            .unwrap();
        assert_eq!(werte[platz("lethe.lfoRestart")], 1.0, "{kennung}");
        assert!(werte[platz("lethe.lfoSync")] > 0.0, "{kennung}");
        assert!(werte[platz("lethe.lfoFilter")] >= 1.0, "{kennung}");
        assert_eq!(werte[platz("lethe.filterEnvMode")], 1.0, "{kennung}");
        assert_eq!(werte[platz("lethe.filterSustain")], 0.0, "{kennung}");
        assert_eq!(werte[platz("filter.keyTrack")], 0.5, "{kennung}");
    }
}

#[test]
fn die_grundpresets_tragen_die_zahlen_des_bauplans() {
    let kerberos = preset(GeraeteArt::AnalogDrums, "kerberos-grund").unwrap();
    let tom = |rolle| kerberos.werte_fuer(rolle).unwrap()[1];
    assert_eq!(
        (tom("tomLow"), tom("tomMid"), tom("tomHigh")),
        (105.0, 145.0, 202.0)
    );
    assert_eq!(kerberos.werte_fuer("hatClosed").unwrap()[2], 0.065);
    assert_eq!(
        kerberos.werte_fuer("kick").unwrap()[..9],
        [1.0, 52.0, 0.6, 0.5, 0.3, 4000.0, 0.25, 15.0, 1.0]
    );

    // Hypnos: ohne Schub und ohne Anschlagfahrt, mit Tonfall 6 HT, halbem Klick und Druck 0,5.
    let hypnos = preset(GeraeteArt::LightDrums, "hypnos-grund").unwrap();
    assert_eq!(
        hypnos.werte_fuer("kick").unwrap()[..9],
        [0.8, 62.0, 0.28, 0.25, 0.0, 4000.0, 0.5, 0.0, 6.0]
    );
    assert_eq!(hypnos.werte_fuer("hatOpen").unwrap()[..3], [0.8, 2.0, 0.32]);
    assert!(hypnos.werte_fuer("rim").is_none(), "Hypnos hat keinen Rim");

    let charon = preset(GeraeteArt::AcidBass, "charon-grund").unwrap();
    assert_eq!(
        charon.werte_fuer("bass").unwrap()[..9],
        [0.0, 0.0, 210.0, 0.78, 3.2, 0.18, 0.72, 0.035, 0.0]
    );
    // Nach Lautheit gestimmt (`presetpegel_tests.rs`).
    assert!(charon.pegel_db_fuer("bass").is_some_and(|db| db <= 0.0));
    assert!(preset(GeraeteArt::AcidBass, "kerberos-grund").is_none());
}

#[test]
fn die_vorlagen_ergeben_die_noten_des_bauplans() {
    let vier = &GeraeteArt::AnalogDrums.def().vorlagen[0];
    let noten = vier.noten();
    assert_eq!(noten.len(), 16);
    let kicks: Vec<(u8, u8)> = noten
        .iter()
        .filter(|n| n.rolle == "kick")
        .map(|n| (n.schritt, n.anschlag))
        .collect();
    assert_eq!(kicks, [(1, 127), (5, 127), (9, 127), (13, 127)]);
    assert!(
        noten
            .iter()
            .all(|n| n.tonhoehe == TROMMEL_TONHOEHE && n.laenge_ticks == 240)
    );

    let versuch = &GeraeteArt::AcidBass.def().vorlagen[0];
    let noten = versuch.noten();
    assert_eq!(noten.len(), 14, "16 Schritte, zwei Pausen");
    let akzente: Vec<u8> = noten
        .iter()
        .filter(|n| n.anschlag == 127)
        .map(|n| n.schritt)
        .collect();
    assert_eq!(akzente, [1, 6, 9, 14]);
    let gleiten: Vec<u8> = noten
        .iter()
        .filter(|n| n.laenge_ticks == 240 + GLEITEN_UEBERLAPPUNG_TICKS)
        .map(|n| n.schritt)
        .collect();
    assert_eq!(gleiten, [2, 6, 11, 15]);
    // Jede gleitende Note hat einen Folgeton im nächsten Schritt.
    for s in gleiten {
        assert!(
            noten.iter().any(|n| n.schritt == s + 1),
            "Schritt {s} gleitet ins Leere"
        );
    }
}

#[test]
fn wert_pruefen_begrenzt_mit_satz_und_weist_unbekanntes_ab() {
    let (i, w, h) = wert_pruefen(GeraeteStimme::DrumSnare, "snare.snappy", 0.85).unwrap();
    assert_eq!((i, w, h), (3, 0.85, None));
    let (_, w, h) = wert_pruefen(GeraeteStimme::DrumSnare, "snare.snappy", 1.5).unwrap();
    assert_eq!(w, 1.0);
    assert_eq!(
        h.as_deref(),
        Some("„Teppich“ auf 1 begrenzt (erlaubt 0 bis 1).")
    );
    let (_, w, h) = wert_pruefen(GeraeteStimme::DrumSnare, "drum.tuneSemitones", -20.0).unwrap();
    assert_eq!(w, -12.0);
    assert!(h.unwrap().contains("\u{2212}12"));
    let (i, w, h) = wert_pruefen(GeraeteStimme::AcidLadder, "acid.waveform", 0.7).unwrap();
    assert_eq!((i, w), (0, 1.0));
    assert!(h.unwrap().contains("square"));
    assert!(wert_pruefen(GeraeteStimme::DrumKick, "snare.snappy", 0.5).is_err());
    assert!(wert_pruefen(GeraeteStimme::DrumKick, "ton", 0.5).is_err());
    assert!(wert_pruefen(GeraeteStimme::DrumKick, "kick.tuneHz", f64::NAN).is_err());
}

#[test]
fn werte_aus_parametern_nimmt_nur_die_tafel() {
    let mut p = crate::projekt::Parameters::new();
    assert_eq!(
        werte_aus_parametern(GeraeteStimme::DrumHat, &p).unwrap(),
        vorgaben(GeraeteStimme::DrumHat)
    );
    p.insert("hat.decayT60Seconds".into(), serde_json::json!(0.065));
    p.insert("metal.tuneSemitones".into(), serde_json::json!(40.0));
    let w = werte_aus_parametern(GeraeteStimme::DrumHat, &p).unwrap();
    assert_eq!(w[..3], [1.0, 12.0, 0.065]);
    assert!(w[3..].iter().all(|x| *x == 0.0));
    p.insert("dauer".into(), serde_json::json!(1.0));
    assert!(
        werte_aus_parametern(GeraeteStimme::DrumHat, &p).is_err(),
        "alter Reglername"
    );
    let mut q = crate::projekt::Parameters::new();
    q.insert("hat.decayT60Seconds".into(), serde_json::json!("lang"));
    assert!(
        werte_aus_parametern(GeraeteStimme::DrumHat, &q).is_err(),
        "keine Zahl"
    );
}

#[test]
fn die_neun_namen_gehen_hin_und_zurueck_und_die_alte_palette_bleibt() {
    for s in GeraeteStimme::ALLE {
        let k = Klangart::Geraet(s);
        assert_eq!(k.name(), s.name());
        assert_eq!(Klangart::von_name(s.name()), Some(k));
        assert!(
            !Klangart::ALLE.contains(&k),
            "{} in der alten Palette",
            s.name()
        );
        assert!(k.regler().is_empty());
    }
    assert_eq!(Klangart::ALLE.len(), 17);
    assert_eq!(Klangart::von_name("drumKick"), None);
    assert_eq!(
        Klangart::von_name("analogdrums"),
        None,
        "Gerätearten sind keine Klangarten"
    );
}

/// Wer mitten in einem Ton einsteigt, hört nur Geräte, die ihn halten. Die Fahrten im Styx gehen über Takte, sein
/// Einschlag ist ein Schlag; eine Trommel ist an der Stelle vorbei.
#[test]
fn styx_und_trommeln_halten_keinen_ton() {
    for s in [
        GeraeteStimme::AcidLadder,
        GeraeteStimme::MonoOta,
        GeraeteStimme::SupersawPoly,
        GeraeteStimme::BankPoly,
        GeraeteStimme::WavePoly,
        GeraeteStimme::TuttiPoly,
        GeraeteStimme::SlicePoly,
        GeraeteStimme::TensionString,
        GeraeteStimme::PhasePoly,
    ] {
        assert!(s.haelt_ton(), "{s:?}");
    }
    for s in [
        GeraeteStimme::FxSweep,
        GeraeteStimme::FxTone,
        GeraeteStimme::FxImpact,
    ] {
        assert!(s.hat_tonhoehe() && !s.haelt_ton(), "{s:?}");
    }
    for s in [
        GeraeteStimme::VcoKick,
        GeraeteStimme::KickRumble,
        GeraeteStimme::DrumCymbal,
    ] {
        assert!(!s.haelt_ton(), "{s:?}");
    }
}

#[test]
fn der_platzhalter_schweigt_und_behaelt_seine_art() {
    let mut leitung = [0.0f32; super::super::pluck::PLUCK_LEITUNG];
    for s in GeraeteStimme::ALLE {
        let mut z = Klangzustand::neu(Klangart::Geraet(s), 48_000.0);
        assert_eq!(z.art(), Klangart::Geraet(s));
        assert_eq!(
            z.hat_tonhoehe(),
            matches!(
                s,
                GeraeteStimme::AcidLadder
                    | GeraeteStimme::MonoOta
                    | GeraeteStimme::SupersawPoly
                    | GeraeteStimme::FxSweep
                    | GeraeteStimme::FxTone
                    | GeraeteStimme::FxImpact
                    | GeraeteStimme::BankPoly
                    | GeraeteStimme::WavePoly
                    | GeraeteStimme::TuttiPoly
                    | GeraeteStimme::SlicePoly
                    | GeraeteStimme::TensionString
                    | GeraeteStimme::PhasePoly
            )
        );
        assert!(z.ruht(), "frisch gewählt schweigt jede Gerätestimme");
        // Die Trommeln klingen, die Metallstimmen, Charon (`klang_tests`, `charon_tests`).
        // Der allgemeine Weg ohne Tabellen lässt die Metallstimmen schweigen.
        if !matches!(
            s,
            GeraeteStimme::DrumBell | GeraeteStimme::DrumCymbal | GeraeteStimme::DrumHat
        ) {
            continue;
        }
        z.anschlag(48, 0, 1.0, &mut leitung);
        z.setze_param(KlangParam::Ton, 3.0);
        assert!(z.ruht());
        for _ in 0..512 {
            assert_eq!(z.naechstes(&mut leitung).to_bits(), 0.0f32.to_bits());
        }
    }
}

#[test]
fn der_sequenzer_speichert_param_und_satz() {
    let mut seq = Sequenzer::neu(48_000.0);
    let s = crate::audio::Stimme::Frei(1);
    assert_eq!(seq.geraet_werte(s), Some(&[0.0; GERAET_PARAM_MAX]));
    seq.setze_geraet_param(s, 3, 0.85);
    seq.setze_geraet_param(s, GERAET_PARAM_MAX as u8, 9.0);
    seq.setze_geraet_param(s, 4, f32::NAN);
    let mut erwartet = [0.0; GERAET_PARAM_MAX];
    erwartet[3] = 0.85;
    assert_eq!(seq.geraet_werte(s), Some(&erwartet));
    // Eine Spur, die es nicht gibt, wird nicht beschrieben.
    let fern = crate::audio::Stimme::Frei(60);
    seq.setze_geraet_param(fern, 0, 1.0);
    assert_eq!(seq.geraet_werte(fern), None);

    let mut satz = GeraeteSatz::neu();
    for (stimme, art) in [
        (crate::audio::Stimme::Kick, GeraeteStimme::DrumKick),
        (crate::audio::Stimme::Snare, GeraeteStimme::DrumSnare),
    ] {
        assert!(satz.anhaengen(GeraeteEintrag::vorgabe(stimme, art)));
    }
    let mut kaputt = GeraeteEintrag::vorgabe(s, GeraeteStimme::DrumHat);
    kaputt.werte[0] = f32::INFINITY;
    assert!(satz.anhaengen(kaputt));
    seq.setze_geraet_satz(&satz);
    assert_eq!(
        seq.geraet_werte(crate::audio::Stimme::Kick),
        Some(&vorgaben(GeraeteStimme::DrumKick))
    );
    assert_eq!(
        seq.geraet_werte(crate::audio::Stimme::Snare),
        Some(&vorgaben(GeraeteStimme::DrumSnare))
    );
    assert_eq!(
        seq.geraet_werte(s),
        Some(&erwartet),
        "nicht endliche Werte übergangen"
    );

    let mut voll = GeraeteSatz::neu();
    for _ in 0..SATZ_MAX {
        assert!(voll.anhaengen(GeraeteEintrag::vorgabe(s, GeraeteStimme::DrumTom)));
    }
    assert!(!voll.anhaengen(GeraeteEintrag::vorgabe(s, GeraeteStimme::DrumTom)));
    assert_eq!(voll.gueltige().len(), SATZ_MAX);
}

#[test]
fn der_satz_faehrt_ueber_den_muellring_zurueck() {
    let satz = || SeqBefehl::GeraetSatz(Box::default());
    assert!(satz().an(Seqadresse::Global).verdraengt_track());
    assert!(
        !SeqBefehl::GeraetParam(crate::audio::Stimme::Kick, 0, 1.0)
            .an(Seqadresse::Global)
            .verdraengt_track()
    );
    assert_eq!(satz().art(), Befehlsart::Transaktion);
    assert_eq!(
        SeqBefehl::GeraetParam(crate::audio::Stimme::Kick, 0, 1.0).art(),
        Befehlsart::Ereignis
    );
    assert!(std::mem::size_of::<AudioBefehl>() <= 24);

    let mut mixer = Mixer::neu(48_000.0);
    // Angewendet: Der Kasten kommt als Abfall zurück und fällt nicht im Callback.
    assert!(matches!(
        mixer.befehl(satz().an(Seqadresse::Global)),
        Some(Abfall::Geraetesatz(_))
    ));
    // Verworfen (Deck ohne eigenen Sequenzer): ebenso.
    assert!(matches!(
        mixer.befehl(satz().an(Seqadresse::Deck(DeckId::B))),
        Some(Abfall::Geraetesatz(_))
    ));
    assert!(
        mixer
            .befehl(
                SeqBefehl::GeraetParam(crate::audio::Stimme::Kick, 1, 60.0).an(Seqadresse::Global)
            )
            .is_none()
    );
}

#[test]
fn der_katalog_ist_die_vertragsdatei() {
    let pfad =
        std::path::Path::new(env!("CARGO_MANIFEST_DIR")).join("../proben/geraete/katalog.json");
    let katalog = katalog_json();
    // Nachziehen nach einer gewollten Katalogänderung:
    // HADES_KATALOG_SCHREIBEN=1 cargo test der_katalog_ist_die_vertragsdatei
    if std::env::var_os("HADES_KATALOG_SCHREIBEN").is_some() {
        let mut text = serde_json::to_string_pretty(&katalog).unwrap();
        text.push('\n');
        std::fs::write(&pfad, text).unwrap();
    }
    let text = std::fs::read_to_string(&pfad)
        .unwrap_or_else(|e| panic!("{} nicht lesbar: {e}", pfad.display()));
    let datei: serde_json::Value = serde_json::from_str(text.trim_start_matches('\u{feff}'))
        .unwrap_or_else(|e| panic!("{} ist kein JSON: {e}", pfad.display()));
    assert!(
        datei == katalog,
        "proben/geraete/katalog.json weicht von katalog_json() ab"
    );
}

#[test]
fn kein_kuenstler_oder_markenname_in_katalog_und_palette() {
    let katalog = katalog_json();
    assert_eq!(
        crate::sperrnamen::treffer_im_baum(&katalog),
        Vec::<String>::new()
    );
    let palette: Vec<serde_json::Value> = crate::audio::presets::PRESETS
        .iter()
        .map(|p| {
            serde_json::json!({"id": p.id, "name": p.name, "gruppe": p.gruppe,
                "klang": p.art.name(), "frueher": crate::audio::presets::frueher(p.id)})
        })
        .collect();
    assert_eq!(
        crate::sperrnamen::treffer_im_baum(&serde_json::Value::Array(palette)),
        Vec::<String>::new()
    );
    // Kontrolle: Ein eingeschleuster Name und eine Modellnummer als Stufe werden gefunden, je an ihrem Ort.
    let (teil, zahl) = crate::sperrnamen::beispiele();
    let mut faul = katalog;
    faul["geraetearten"][3]["presets"][0]["name"] = serde_json::json!(format!("{teil}-Bass"));
    faul["klangarten"][8]["parameter"][15]["stufen"][1] = serde_json::json!(zahl);
    let funde = crate::sperrnamen::treffer_im_baum(&faul);
    assert_eq!(funde.len(), 2, "{funde:?}");
    assert!(
        funde[0].starts_with("/geraetearten/3/presets/0/name"),
        "{funde:?}"
    );
    assert!(
        funde[1].starts_with("/klangarten/8/parameter/15/stufen/1"),
        "{funde:?}"
    );
}

#[test]
fn fruehere_presetkennungen_gelten_als_die_heutigen() {
    let katalog = katalog_json();
    let vierte = format!("lethe-club-{}", crate::sperrnamen::beispiele().0);
    for (art, alt, heute, name) in [
        (GeraeteArt::AcidBass, "charon-teufel", "charon-wild", "Wild"),
        (
            GeraeteArt::MonoSynth,
            "lethe-reese",
            "lethe-schwebung",
            "Schwebung",
        ),
        (
            GeraeteArt::MonoSynth,
            "lethe-hoover",
            "lethe-heuler",
            "Heuler",
        ),
        (
            GeraeteArt::MonoSynth,
            vierte.as_str(),
            "lethe-club-rund",
            "Rund",
        ),
    ] {
        if alt == vierte && fingerabdruck(alt) != 0x32bf_2fe2 {
            continue;
        }
        let p = preset(art, alt).unwrap_or_else(|| panic!("{alt}"));
        assert_eq!((p.kennung, p.name), (heute, name), "{alt}");
        assert!(std::ptr::eq(p, preset(art, heute).unwrap()), "{alt}");
        let eintrag = katalog["geraetearten"]
            .as_array()
            .unwrap()
            .iter()
            .find(|a| a["art"] == art.name())
            .and_then(|a| a["presets"].as_array())
            .and_then(|ps| ps.iter().find(|x| x["kennung"] == heute))
            .unwrap_or_else(|| panic!("{heute} fehlt im Katalog"));
        assert_eq!(
            eintrag["frueher"],
            serde_json::json!([format!("{:08x}", fingerabdruck(alt))]),
            "{heute}"
        );
    }
    // Eine frühere Kennung gilt nur in ihrer Geräteart; ein unbekannter Name bleibt eine Absage.
    assert!(preset(GeraeteArt::MonoSynth, "charon-teufel").is_none());
    assert!(preset(GeraeteArt::MonoSynth, "lethe-unbekannt").is_none());
    // Nur die umbenannten tragen `frueher`, und kein Fingerabdruck trifft eine heutige Kennung.
    let mit_frueher = katalog["geraetearten"]
        .as_array()
        .unwrap()
        .iter()
        .flat_map(|a| a["presets"].as_array().unwrap().iter())
        .filter(|p| p.get("frueher").is_some())
        .count();
    assert_eq!(mit_frueher, FRUEHERE_PRESETS.len());
    for def in alle_arten() {
        for p in def.presets {
            let abdruck = fingerabdruck(p.kennung);
            assert!(
                FRUEHERE_PRESETS.iter().all(|(f, _)| *f != abdruck),
                "{}",
                p.kennung
            );
        }
    }
}

#[test]
fn die_trommelpresets_tragen_die_zahlen_des_bauplans() {
    let k = |kennung| preset(GeraeteArt::AnalogDrums, kennung).unwrap();
    let h = |kennung| preset(GeraeteArt::LightDrums, kennung).unwrap();
    assert_eq!(GeraeteArt::AnalogDrums.def().presets.len(), 8);
    assert_eq!(GeraeteArt::LightDrums.def().presets.len(), 5);
    assert_eq!(
        k("kerberos-kessel").werte_fuer("kick").unwrap()[..5],
        [1.0, 45.0, 1.6, 0.1, 0.15]
    );
    let trocken = k("kerberos-trocken");
    assert_eq!(
        trocken.werte_fuer("tomLow").unwrap()[..3],
        [1.0, 105.0, 0.6]
    );
    assert_eq!(trocken.werte_fuer("hatClosed").unwrap()[2], 0.045);
    assert_eq!(trocken.werte_fuer("clap").unwrap()[2], 0.15);
    let weich = k("kerberos-weich");
    for r in GeraeteArt::AnalogDrums.def().rollen {
        assert_eq!(weich.werte_fuer(r.rolle).unwrap()[0], 0.4, "{}", r.rolle);
    }
    let hell = k("kerberos-hell");
    assert_eq!(hell.werte_fuer("tomHigh").unwrap()[1], 240.0);
    assert_eq!(hell.werte_fuer("hatOpen").unwrap()[..3], [1.0, 3.0, 0.58]);
    assert_eq!(h("hypnos-knapp").werte_fuer("hatOpen").unwrap()[2], 0.224);
    assert_eq!(
        h("hypnos-blech").werte_fuer("cymbal").unwrap()[..4],
        [0.8, -3.0, 0.9, 0.7]
    );
    for def in [GeraeteArt::AnalogDrums.def(), GeraeteArt::LightDrums.def()] {
        for pr in def.presets {
            for r in def.rollen {
                assert_ne!(
                    pr.pegel_db_fuer(r.rolle),
                    Some(-6.0),
                    "{} {}",
                    pr.kennung,
                    r.rolle
                );
            }
        }
    }
}

/// Wer durch die Bausätze von Kerberos und Hypnos blättert, hört einen anderen Bausatz, nicht nur eine andere Kick: Je zwei
/// unterscheiden sich ausser in der Kick in mindestens vier von fünf Rollen.
#[test]
fn je_zwei_bausaetze_sind_verschiedene_bausaetze() {
    for def in [GeraeteArt::AnalogDrums.def(), GeraeteArt::LightDrums.def()] {
        for (i, a) in def.presets.iter().enumerate() {
            for b in &def.presets[i + 1..] {
                let andere = def.rollen.iter().filter(|r| r.rolle != "kick");
                let gesamt = andere.clone().count();
                let verschieden = andere
                    .filter(|r| a.werte_fuer(r.rolle) != b.werte_fuer(r.rolle))
                    .count();
                assert!(
                    verschieden * 5 >= gesamt * 4,
                    "{} gegen {}: {verschieden} von {gesamt} Rollen",
                    a.kennung,
                    b.kennung
                );
            }
        }
    }
}

/// Kontrolle: Lethe übernimmt ihre klingende Instanz (Restzustand) und bekommt keine Ausklingrampe.
#[test]
fn elysion_im_raster_laesst_die_klingende_vornote_ausklingen() {
    for (art, rampe) in [
        (GeraeteStimme::SupersawPoly, true),
        (GeraeteStimme::MonoOta, false),
    ] {
        let mut seq = Sequenzer::neu(48_000.0);
        seq.setze_bpm(128.0);
        seq.setze_stimmen_zahl(8);
        let s = crate::audio::Stimme::Frei(2);
        seq.setze_klang(s, Klangart::Geraet(art));
        seq.setze_schritt(s, 0, true);
        seq.setze_schritt(s, 4, true);
        seq.setze_schritt_gate(0, 16);
        seq.starte();
        let i = s.index();
        for _ in 0..4 * 5_625 {
            seq.naechstes_stereo();
        }
        assert!(
            !seq.spur.klaenge[i].ruht(),
            "{art:?}: die Vornote klingt nicht mehr (Messfehler)"
        );
        for _ in 0..2 {
            seq.naechstes_stereo();
        }
        assert!(!seq.spur.klaenge[i].ruht(), "{art:?}: die neue Note klingt");
        assert_eq!(
            seq.spur.verklingend_rampe[i] > 0.0,
            rampe,
            "{art:?}: Ausklingrampe der Vornote"
        );
    }
}
