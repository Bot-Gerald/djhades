//! Prüfvektoren von Thanatos: jeder Zustand im festen Feld, die Club-Kick fährt in ihren Grundton, die gezeichnete
//! Tonfahrt trifft ihre Punkte, Kick (Druck in der Leitung), Clap mit Raum und Grollen sind blockweise 128/480/1024
//! gleich am Stück, und eine zu kurze Leitung schaltet den Raum ab, statt zu paniken; Clap und Grollen bleiben im vorab
//! beschriebenen Anfang der Leitung. Alles im Speicher, keine Hördatei.

use super::thanatos::{self, Clap, Grollen, Kick, PARAM_MAX, Werte};
use super::{GeraeteArt, GeraeteZustand, Metallquelle, metallbank, preset, thanatos_tafeln};

const FS: f32 = 48_000.0;
/// Die Leitung eines Stimmenplatzes (`PLUCK_LEITUNG`).
const LEITUNG: usize = 16_384;

fn w(paare: &[(usize, f32)]) -> Werte {
    let mut z = [0.0f32; PARAM_MAX];
    for &(i, v) in paare {
        z[i] = v;
    }
    z
}

/// Preset `club`: Ton 49 Hz, Tiefe 24 Halbtöne, Fahrt 18 ms, Halt 30 ms, Druck 8 dB.
fn kick_club() -> Werte {
    w(&[
        (0, 1.0),
        (1, 49.0),
        (2, 24.0),
        (3, 18.0),
        (4, 12.0),
        (5, 6.0),
        (6, 0.5),
        (7, 30.0),
        (8, 0.34),
        (9, 0.55),
        (10, 3800.0),
        (11, 0.2),
        (12, 8.0),
        (13, 0.0),
        (14, 0.0),
        (15, 9000.0),
        (16, 32.0),
    ])
}

/// Clap mit Raum.
fn clap_raum() -> Werte {
    w(&[
        (0, 1.0),
        (1, 1.0),
        (2, 0.22),
        (3, -2.0),
        (4, 1150.0),
        (5, 0.35),
        (6, 4.0),
        (7, 0.25),
        (8, 1.2),
        (9, 18.0),
        (10, 6000.0),
        (11, 450.0),
    ])
}

/// Grollen (Ton 46,25 Hz, Länge 1,6 s, Tiefpass 110 Hz).
fn grollen() -> Werte {
    w(&[
        (0, 1.0),
        (1, 46.25),
        (2, 1.6),
        (3, 110.0),
        (4, 4.0),
        (5, 0.9),
        (6, 0.22),
        (7, 0.0),
    ])
}

/// Jeder Zustand passt in das feste Feld, damit `Klangzustand` nicht wächst (384 B, davon acht für Stimme und Rate). Nur
/// die Kick braucht mehr als 256 B: Sie trägt ihre gezeichnete Tonfahrt.
#[test]
fn jeder_zustand_passt_in_das_feste_feld() {
    for (name, groesse) in thanatos::groessen() {
        let grenze = if name == "Kick" { 376 } else { 256 };
        assert!(groesse <= grenze, "{name}: {groesse} B");
    }
}

/// Die Club-Kick beginnt mindestens dreimal über ihrem Grundton (24 Halbtöne Tiefe), landet nach höchstens 30 ms
/// (Fahrt 18 ms) auf ihm und steht dann bei 49 Hz.
#[test]
fn die_club_kick_faehrt_in_ihren_grundton() {
    let mut k = Kick::default();
    k.anschlag(FS, 36, 100, &kick_club(), 1);
    let grund = {
        let mut z = k;
        let mut l = vec![0.0f32; LEITUNG];
        for _ in 0..24_000 {
            z.naechstes_mit(&mut l);
        }
        z.frequenz()
    };
    assert!((grund - 49.0).abs() < 0.5, "Grundton {grund} Hz");
    let anfang = k.frequenz();
    assert!(
        anfang > 3.0 * grund,
        "Anfang {anfang} Hz gegen Grundton {grund} Hz"
    );
    let mut l = vec![0.0f32; LEITUNG];
    let erreicht = (0..4_800usize).find(|_| {
        let f = k.frequenz();
        k.naechstes_mit(&mut l);
        f <= grund * 1.0001
    });
    assert!(
        matches!(erreicht, Some(n) if n <= 1_440),
        "Grundton nach {erreicht:?} Frames (höchstens 30 ms)"
    );
}

// ── Die gezeichnete Tonfahrt

/// Eine Zeichnung über der Club-Kick: Fahrt `ms`, Regler „Kurve“ `kurve`, drei freie Punkte und vier Bögen.
fn kick_gezeichnet(ms: f32, kurve: f32, punkte: [(f32, f32); 3], bogen: [f32; 4]) -> Werte {
    use thanatos::kick;
    let mut z = kick_club();
    z[kick::FAHRT_MS] = ms;
    z[kick::KURVE] = kurve;
    z[kick::ZEICHNEN] = 1.0;
    for (i, (zeit, hoehe)) in punkte.into_iter().enumerate() {
        z[kick::ZEIT[i]] = zeit;
        z[kick::HOEHE[i]] = hoehe;
    }
    for (platz, b) in kick::BOGEN.into_iter().zip(bogen) {
        z[platz] = b;
    }
    z
}

/// Der Ton in jedem Frame ab dem Anschlag, in Hertz.
fn tonverlauf(fs: f32, w: &Werte, velocity: u8, frames: usize) -> Vec<f64> {
    let mut k = Kick::default();
    k.anschlag(fs, 36, velocity, w, 1);
    let mut l = vec![0.0f32; LEITUNG];
    (0..frames)
        .map(|_| {
            let f = f64::from(k.frequenz());
            k.naechstes_mit(&mut l);
            f
        })
        .collect()
}

fn cent(ist: f64, soll: f64) -> f64 {
    1200.0 * (ist / soll).log2()
}

/// Jeder Punkt klingt auf ein Cent dort, wo er liegt, bei jeder Rate und bei jeder Stellung von „Kurve“: der Anfang auf
/// Tiefe und Schnalz, die drei freien auf ihrer Höhe, das Ende auf dem Grundton. Der Akzent hebt nur den Anfang, um
/// zwei Halbtöne. Kontrolle: Ohne den Schalter liegt keiner der freien Punkte auf der Fahrt.
#[test]
fn die_gezeichnete_kick_trifft_jeden_punkt() {
    let punkte = [(0.08f32, 9.0f32), (0.25, 21.0), (0.6, -5.0)];
    for fs in [44_100.0f32, 48_000.0, 96_000.0] {
        for kurve in [0.0f32, 0.35, 1.0] {
            let w = kick_gezeichnet(120.0, kurve, punkte, [0.7, -0.5, 0.0, 1.0]);
            let f = tonverlauf(fs, &w, 100, (fs * 0.2) as usize);
            let bei = |zeit: f32| f[(f64::from(zeit) * 0.12 * f64::from(fs)).round() as usize];
            let ziel = |ht: f64| 49.0 * (ht / 12.0).exp2();
            assert!(cent(f[0], ziel(36.0)).abs() < 1.0, "Anfang {}", f[0]);
            for (zeit, ht) in punkte {
                let c = cent(bei(zeit), ziel(f64::from(ht)));
                assert!(c.abs() < 1.0, "{fs} Hz, Kurve {kurve}, {zeit}: {c} Cent");
            }
            assert!(cent(bei(1.0), 49.0).abs() < 1.0, "Ende {}", bei(1.0));
            assert!(f[f.len() - 1] == 49.0, "danach steht sie");
            let betont = tonverlauf(fs, &w, 127, 8);
            assert!(cent(betont[0], ziel(38.0)).abs() < 1.0, "{}", betont[0]);
            let mut ohne = w;
            ohne[thanatos::kick::ZEICHNEN] = 0.0;
            let f = tonverlauf(fs, &ohne, 100, (fs * 0.2) as usize);
            for (zeit, ht) in punkte {
                let da = f[(f64::from(zeit) * 0.12 * f64::from(fs)).round() as usize];
                assert!(cent(da, ziel(f64::from(ht))).abs() > 100.0, "Kontrolle");
            }
        }
    }
}

/// Zwei Punkte zur selben Zeit sind ein Sprung, ein Punkt vor seinem Vorgänger rückt auf ihn: Es bleibt bei der Dauer der
/// Fahrt, und nichts läuft daneben. Unlesbares zählt als null.
#[test]
fn verdrehte_punkte_bleiben_in_der_fahrt() {
    let schief = [
        kick_gezeichnet(40.0, 0.5, [(0.5, 12.0), (0.5, 24.0), (0.2, 6.0)], [0.0; 4]),
        kick_gezeichnet(40.0, 0.5, [(0.0, 12.0), (1.0, 24.0), (1.0, 6.0)], [1.0; 4]),
        kick_gezeichnet(
            40.0,
            f32::NAN,
            [(f32::NAN, f32::NAN), (f32::INFINITY, 99.0), (-3.0, -99.0)],
            [f32::NAN, 9.0, -9.0, 0.0],
        ),
    ];
    for w in schief {
        let f = tonverlauf(FS, &w, 100, 4_800);
        assert!(f.iter().all(|f| (20.0..=900.0).contains(f)), "{w:?}");
        assert!(f[1_920..].iter().all(|&f| f == 49.0), "nach 40 ms gelandet");
        assert!(
            f[..1_900].iter().any(|&f| (f - 49.0).abs() > 10.0),
            "davor nicht"
        );
    }
}

/// Solange der Schalter aus ist, liest niemand die Punkte. Eingeschaltet liegen die Vorgaben der Tafel auf der Fahrt der
/// Vorgabe: Nach drei Millisekunden höchstens ein Zehntelhalbton daneben, und die Schwingung bleibt in Phase (ein
/// Hundertstel eines Umlaufs).
#[test]
fn ohne_schalter_bleibt_die_kick_und_mit_ihm_beginnt_sie_dort() {
    use thanatos::kick;
    let vorgabe: Werte = super::vorgaben(super::GeraeteStimme::VcoKick);
    assert_eq!(vorgabe[kick::ZEICHNEN], 0.0);
    let mut leer = vorgabe;
    leer[kick::ZEICHNEN..].fill(0.0);
    let lauf = |w: &Werte| {
        let mut k = Kick::default();
        let mut l = vec![0.0f32; LEITUNG];
        let mut aus = Vec::new();
        for (note, v) in [(36u8, 100u8), (41, 127), (33, 70)] {
            k.anschlag(FS, note, v, w, 9);
            aus.extend((0..7_000).map(|_| k.naechstes_mit(&mut l).to_bits()));
        }
        aus
    };
    assert_eq!(lauf(&vorgabe), lauf(&leer));
    let mut an = vorgabe;
    an[kick::ZEICHNEN] = 1.0;
    assert_ne!(lauf(&an), lauf(&vorgabe), "Kontrolle");
    let (alt, neu) = (
        tonverlauf(FS, &vorgabe, 100, 2_880),
        tonverlauf(FS, &an, 100, 2_880),
    );
    let mut phase = 0.0f64;
    for (i, (a, n)) in alt.iter().zip(&neu).enumerate() {
        phase += (n - a) / f64::from(FS);
        assert!(
            i < 144 || cent(*n, *a).abs() < 10.0,
            "Frame {i}: {n} statt {a}"
        );
        assert!(phase.abs() < 0.01, "Frame {i}: {phase} Umläufe");
    }
}

/// Ein Zug im Lauf: Die Punkte wandern, während die Kick klingt. Der klingende Schlag ändert dabei kein Bit, der nächste
/// fährt die neue Linie und setzt ein wie immer: Im Einsatz springt kein Sample weiter als beim Wechsel ohne Zug.
#[test]
fn ein_zug_an_den_punkten_wirkt_am_naechsten_schlag_ohne_knack() {
    let grund = kick_gezeichnet(
        290.0,
        0.6,
        [(0.02, 28.0), (0.12, 20.0), (0.5, 5.0)],
        [0.9, 0.1, 0.2, 0.3],
    );
    let ziehe = |anteil: f32| {
        let mut w = grund;
        w[thanatos::kick::HOEHE[1]] = 20.0 - 18.0 * anteil;
        w[thanatos::kick::ZEIT[1]] = 0.12 + 0.3 * anteil;
        w[thanatos::kick::BOGEN[2]] = 0.2 - anteil;
        w
    };
    let lauf = |zug: bool| {
        let mut k = Kick::default();
        let mut l = vec![0.0f32; LEITUNG];
        let mut aus = Vec::new();
        for schlag in 0..12 {
            let anteil = if zug { schlag as f32 / 11.0 } else { 0.0 };
            k.anschlag(FS, 36, 110, &ziehe(anteil), 5);
            for i in 0..9_000usize {
                // Sechzigmal in der Sekunde ein neuer Wert von der Hand.
                if zug && i % 800 == 0 {
                    k.setze_werte(FS, &ziehe(anteil + i as f32 / 9_000.0 / 11.0));
                }
                aus.push(k.naechstes_mit(&mut l));
            }
        }
        aus
    };
    let (ruhig, gezogen) = (lauf(false), lauf(true));
    assert_eq!(ruhig[..9_000], gezogen[..9_000], "der erste Schlag");
    assert_ne!(
        ruhig[9_000..18_000],
        gezogen[9_000..18_000],
        "der zweite fährt neu"
    );
    let sprung = |x: &[f32]| {
        (1..12)
            .flat_map(|s| (s * 9_000 - 48..s * 9_000 + 240).map(|i| (x[i] - x[i - 1]).abs()))
            .fold(0.0f32, f32::max)
    };
    let (a, b) = (sprung(&ruhig), sprung(&gezogen));
    assert!(b <= 1.05 * a, "größter Schritt am Einsatz {b} gegen {a}");
}

/// Ein Lauf einer Stimme mit `saeubere` im Raster `block`.
fn lauf(frames: usize, block: usize, mut schritt: impl FnMut(bool, &mut [f32]) -> f32) -> Vec<f32> {
    let mut l = vec![0.0f32; LEITUNG];
    (0..frames)
        .map(|i| schritt(i % block == 0, &mut l))
        .collect()
}

fn kick_lauf(block: usize, velocity: u8) -> Vec<f32> {
    kick_lauf_mit(&kick_club(), block, velocity)
}

fn kick_lauf_mit(w: &Werte, block: usize, velocity: u8) -> Vec<f32> {
    let mut k = Kick::default();
    k.anschlag(FS, 36, velocity, w, 3);
    lauf(48_000, block, |saeubern, l| {
        if saeubern {
            k.saeubere();
        }
        k.naechstes_mit(l)
    })
}

fn gezeichnet_lauf(block: usize) -> Vec<f32> {
    let punkte = [(0.05, 5.0), (0.15, 17.0), (0.5, 3.0)];
    kick_lauf_mit(
        &kick_gezeichnet(290.0, 0.4, punkte, [0.6, -0.4, 0.5, 0.0]),
        block,
        127,
    )
}

fn clap_lauf(block: usize) -> Vec<f32> {
    let mut c = Clap::default();
    c.anschlag(FS, &clap_raum(), 100, 5);
    lauf(72_000, block, |saeubern, l| {
        if saeubern {
            c.saeubere();
        }
        c.naechstes_mit(l)
    })
}

fn grollen_lauf(block: usize) -> Vec<f32> {
    let mut g = Grollen::default();
    g.anschlag(FS, &grollen(), 100);
    lauf(96_000, block, |saeubern, l| {
        if saeubern {
            g.saeubere();
        }
        g.naechstes_mit(l)
    })
}

/// Blockweise gleich am Stück (als Zahl verglichen): Kick mit Druck, auch gezeichnet, Clap mit Raum, Grollen. Kontrolle:
/// ein anderer Anschlag ist ein anderer Lauf, und alle klingen.
#[test]
fn blockweise_gleich_am_stueck() {
    for (name, lauf_mit) in [
        ("Kick", (|b| kick_lauf(b, 127)) as fn(usize) -> Vec<f32>),
        ("gezeichnete Kick", gezeichnet_lauf),
        ("Clap mit Raum", clap_lauf),
        ("Grollen", grollen_lauf),
    ] {
        let am_stueck = lauf_mit(usize::MAX);
        let spitze = am_stueck.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!(
            spitze.is_finite() && spitze > 0.01,
            "{name} klingt nicht: {spitze}"
        );
        for block in [128usize, 480, 1024] {
            let blockweise = lauf_mit(block);
            let erste = am_stueck.iter().zip(&blockweise).position(|(a, b)| a != b);
            assert_eq!(
                erste, None,
                "{name}, Block {block}: erster abweichender Frame"
            );
        }
    }
    assert_ne!(
        kick_lauf(480, 127),
        kick_lauf(480, 100),
        "Kontrolle: ein anderer Anschlag"
    );
}

/// Eine Leitung, die für den Raum zu kurz ist, schaltet ihn ab: kein Zugriff daneben, der trockene Clap klingt.
/// Kontrolle: Mit der ganzen Leitung trägt die Raumfahne nach einer halben Sekunde mehr Energie.
#[test]
fn eine_zu_kurze_leitung_schaltet_den_raum_ab() {
    let fahne = |laenge: usize| -> (f32, f64) {
        let mut c = Clap::default();
        c.anschlag(FS, &clap_raum(), 100, 5);
        let mut l = vec![0.0f32; laenge];
        let mut spitze = 0.0f32;
        let mut spaet = 0.0f64;
        for i in 0..72_000usize {
            let x = c.naechstes_mit(&mut l);
            assert!(x.is_finite(), "Frame {i}: {x}");
            spitze = spitze.max(x.abs());
            if i >= 24_000 {
                spaet += f64::from(x) * f64::from(x);
            }
        }
        (spitze, spaet)
    };
    let (spitze_kurz, spaet_kurz) = fahne(1_000);
    let (_, spaet_lang) = fahne(LEITUNG);
    assert!(
        spitze_kurz > 0.01,
        "der trockene Clap muss klingen: {spitze_kurz}"
    );
    assert!(
        spaet_lang > 10.0 * spaet_kurz,
        "Raumfahne lang {spaet_lang} gegen kurz {spaet_kurz}"
    );
}

/// Clap (Raum an, längster Vorlauf, längster Nachhall) und Grollen (längster Versatz) bleiben in den ersten
/// [`thanatos::leitung_bedarf`] Werten der Leitung — so viele beschreibt der Pool vorab, damit der erste Raum auf einem
/// Platz keine frische Seite im Callback berührt. Eine Wächterzahl hinter der Grenze bleibt stehen.
#[test]
fn clap_und_grollen_bleiben_im_vorab_beschriebenen_anfang() {
    const WACHE: f32 = 1234.5;
    for fs in [44_100.0f32, 48_000.0, 96_000.0] {
        let grenze = thanatos::leitung_bedarf(fs);
        assert!(grenze < LEITUNG, "{fs} Hz: {grenze}");
        let mut werte = clap_raum();
        werte[thanatos::clap::RAUM] = 1.0;
        werte[thanatos::clap::RAUM_T60] = 6.0;
        // Über der Reglergrenze: geklemmt auf den längsten Vorlauf.
        werte[thanatos::clap::RAUM_VORLAUF_MS] = 500.0;
        let mut c = Clap::default();
        c.anschlag(fs, &werte, 127, 5);
        let mut l = vec![WACHE; LEITUNG];
        for _ in 0..(fs as usize / 4) {
            c.naechstes_mit(&mut l);
        }
        assert!(
            l[grenze..].iter().all(|&x| x == WACHE),
            "{fs} Hz: der Clap schreibt hinter {grenze}"
        );
        assert_ne!(
            l[grenze - 1],
            WACHE,
            "Kontrolle {fs} Hz: der Clap reicht nicht bis an die Grenze"
        );
        let mut werte = grollen();
        // Über der Reglergrenze: geklemmt auf den längsten Versatz.
        werte[thanatos::grollen::VERSATZ] = 1.0;
        let mut g = Grollen::default();
        g.anschlag(fs, &werte, 127);
        let mut l = vec![WACHE; LEITUNG];
        for _ in 0..(fs as usize / 4) {
            g.naechstes_mit(&mut l);
        }
        assert!(
            l[grenze..].iter().all(|&x| x == WACHE),
            "{fs} Hz: das Grollen schreibt hinter {grenze}"
        );
        assert_ne!(
            l[0], WACHE,
            "Kontrolle {fs} Hz: das Grollen hat die Leitung nicht benutzt"
        );
    }
}

/// Die zwölf Rollen in Tafelreihenfolge und je Preset ihr Zielabstand zur Kick in LU (K-gewichtet über 400 ms ab dem
/// Anschlag, Anschlag 100).
const ROLLEN: [&str; 12] = [
    "kick",
    "rumble",
    "snare",
    "clap",
    "tomLow",
    "tomMid",
    "tomHigh",
    "rim",
    "hatClosed",
    "hatOpen",
    "crash",
    "ride",
];
const KITS: [(&str, [f64; 12]); 10] = [
    (
        "thanatos-club",
        [
            0.0, -6.0, -6.0, -5.0, -8.0, -8.0, -8.0, -13.0, -12.0, -10.0, -11.0, -13.0,
        ],
    ),
    (
        "thanatos-rumble",
        [
            0.0, -4.0, -7.0, -6.0, -8.0, -8.0, -8.0, -14.0, -13.0, -11.0, -12.0, -14.0,
        ],
    ),
    (
        "thanatos-hart",
        [
            0.0, -7.0, -5.0, -4.0, -7.0, -7.0, -7.0, -12.0, -11.0, -9.0, -10.0, -12.0,
        ],
    ),
    (
        "thanatos-psy",
        [
            0.0, -7.0, -6.0, -6.0, -9.0, -9.0, -9.0, -14.0, -11.0, -9.0, -11.0, -12.0,
        ],
    ),
    (
        "thanatos-gummiball",
        [
            0.0, -12.0, -13.0, -12.5, -13.0, -13.0, -13.0, -18.0, -21.0, -18.0, -17.0, -19.0,
        ],
    ),
    (
        "thanatos-feder",
        [
            0.0, -7.0, -6.0, -5.5, -8.0, -8.0, -8.0, -14.0, -11.5, -9.5, -11.0, -13.0,
        ],
    ),
    (
        "thanatos-gummi",
        [
            0.0, -6.0, -6.5, -5.5, -8.0, -8.0, -8.0, -13.0, -12.0, -10.0, -11.0, -13.0,
        ],
    ),
    (
        "thanatos-federboden",
        [
            0.0, -5.0, -7.0, -6.0, -8.0, -8.0, -8.0, -13.0, -13.0, -11.0, -12.0, -14.0,
        ],
    ),
    (
        "thanatos-sprung",
        [
            0.0, -6.5, -5.5, -5.0, -8.0, -8.0, -8.0, -13.0, -12.0, -10.0, -11.0, -13.0,
        ],
    ),
    (
        "thanatos-geist",
        [
            0.0, -8.0, -8.0, -8.0, -9.0, -9.0, -9.0, -13.0, -13.0, -12.0, -11.0, -13.0,
        ],
    ),
];

/// Eine Rolle eines Presets über den Weg der Engine (`GeraeteZustand`, wie der Instanzpool sie anschlägt): Anschlag
/// 100, feste Saat, Blockpflege je 480 Frames, mal ihrem Presetpegel. 0,6 s.
fn preset_lauf(kennung: &str, rolle: &str) -> Vec<f32> {
    let p = preset(GeraeteArt::ClubDrums, kennung).unwrap();
    let stimme = GeraeteArt::ClubDrums.def().rolle(rolle).unwrap().stimme;
    let pegel = 10f32.powf(p.pegel_db_fuer(rolle).unwrap() / 20.0);
    let mut z = GeraeteZustand::neu(stimme, FS);
    z.anschlag(
        36,
        100,
        &p.werte_fuer(rolle).unwrap(),
        0x5EED_0042,
        Metallquelle {
            frame: 0,
            takt: super::Takt::OHNE,
            tabellen: Some(metallbank::Metalltabellen::fuer(FS)),
            thanatos: Some(thanatos_tafeln()),
        },
    );
    let mut l = vec![0.0f32; LEITUNG];
    (0..28_800)
        .map(|i| {
            if i % 480 == 0 {
                z.saeubere();
            }
            z.naechstes_mit(&mut l) * pegel
        })
        .collect()
}

/// K-Gewichtung bei 48 kHz (ITU-R BS.1770-4, Tabelle 1 und 2).
fn k_gewichtet(x: &[f32]) -> Vec<f64> {
    fn stufe(x: &[f64], b: [f64; 3], a: [f64; 2]) -> Vec<f64> {
        let (mut x1, mut x2, mut y1, mut y2) = (0.0, 0.0, 0.0, 0.0);
        x.iter()
            .map(|&x0| {
                let y0 = b[0] * x0 + b[1] * x1 + b[2] * x2 - a[0] * y1 - a[1] * y2;
                (x2, x1, y2, y1) = (x1, x0, y1, y0);
                y0
            })
            .collect()
    }
    let x: Vec<f64> = x.iter().map(|&v| f64::from(v)).collect();
    let y = stufe(
        &x,
        [1.53512485958697, -2.69169618940638, 1.19839281085285],
        [-1.69065929318241, 0.73248077421585],
    );
    stufe(&y, [1.0, -2.0, 1.0], [-1.99004745483398, 0.99007225036621])
}

/// Lautheit eines Fensters von `laenge` Frames ab `von`, in LUFS (mono).
fn lufs(y: &[f64], von: usize, laenge: usize) -> f64 {
    let ende = (von + laenge).min(y.len());
    let energie: f64 = y[von..ende].iter().map(|v| v * v).sum();
    -0.691 + 10.0 * (energie / laenge as f64).max(1e-30).log10()
}

#[derive(Debug, Clone, Copy)]
struct Messung {
    l400: f64,
    l50: f64,
    spitze_db: f64,
}

impl Messung {
    fn lauter(self, db: f64) -> Self {
        Self {
            l400: self.l400 + db,
            l50: self.l50 + db,
            spitze_db: self.spitze_db + db,
        }
    }
}

fn messe(x: &[f32]) -> Messung {
    let y = k_gewichtet(x);
    let n50 = (FS * 0.05) as usize;
    let mut l50 = f64::NEG_INFINITY;
    let mut von = 0;
    while von + n50 <= y.len() {
        l50 = l50.max(lufs(&y, von, n50));
        von += 48;
    }
    let spitze = x.iter().fold(0.0f32, |m, v| m.max(v.abs()));
    Messung {
        l400: lufs(&y, 0, (FS * 0.4) as usize),
        l50,
        spitze_db: 20.0 * f64::from(spitze).max(1e-12).log10(),
    }
}

fn pruefe_kit(m: &[Messung], ziele: &[f64; 12]) -> Vec<String> {
    let kick = m[0];
    let mut befunde = Vec::new();
    for (i, (rolle, ziel)) in ROLLEN.iter().zip(ziele).enumerate().skip(1) {
        let abstand = m[i].l400 - kick.l400;
        if (abstand - ziel).abs() > 1.0 {
            befunde.push(format!("{rolle}: {abstand:.2} LU statt {ziel} LU"));
        }
        if abstand > -3.0 {
            befunde.push(format!("{rolle}: {abstand:.2} LU, zu nah an der Kick"));
        }
    }
    let rim = m[7];
    if rim.l400 > kick.l400 - 10.0
        || rim.l50 > kick.l50 - 6.0
        || rim.spitze_db > kick.spitze_db - 1.0
    {
        befunde.push(format!("rim nicht unter der Kick: {rim:?} gegen {kick:?}"));
    }
    befunde
}

/// Die Presets sind Kits, gepegelt nach Lautheit relativ zur Kick.
#[test]
fn die_presets_sind_kits_nach_lautheit_und_der_rim_bleibt_unter_der_kick() {
    for (kennung, ziele) in KITS {
        let m: Vec<Messung> = ROLLEN
            .iter()
            .map(|r| messe(&preset_lauf(kennung, r)))
            .collect();
        let befunde = pruefe_kit(&m, &ziele);
        assert!(befunde.is_empty(), "{kennung}: {befunde:#?}");
    }
    let mut m: Vec<Messung> = ROLLEN
        .iter()
        .map(|r| messe(&preset_lauf("thanatos-club", r)))
        .collect();
    m[7] = m[7].lauter(12.0);
    let befunde = pruefe_kit(&m, &KITS[0].1);
    assert!(
        befunde.iter().any(|b| b.starts_with("rim")),
        "Kontrolle: ein lauter Rim muss auffallen: {befunde:?}"
    );
    for (i, (a, _)) in KITS.iter().enumerate() {
        for (b, _) in &KITS[i + 1..] {
            let pa = preset(GeraeteArt::ClubDrums, a).unwrap();
            let pb = preset(GeraeteArt::ClubDrums, b).unwrap();
            let verschieden = ROLLEN[1..]
                .iter()
                .filter(|r| pa.werte_fuer(r) != pb.werte_fuer(r))
                .count();
            assert!(
                verschieden >= 8,
                "{a} gegen {b}: nur {verschieden} Rollen ausser der Kick verschieden"
            );
        }
    }
}
