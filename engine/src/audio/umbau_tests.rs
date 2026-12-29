//! Eine Kette wird umgebaut und klingt weiter: kein Trockenblitz, keine abgerissene Fahne, kein Sprung, kein
//! Haufenaufruf. Getauscht wird wie im Callback, über [`KanalFolge::setze`].
use std::f32::consts::TAU;
use std::sync::Arc;
use std::sync::atomic::Ordering;

use super::effektfolge::{EffektQuittung, Effektfolge, KanalFolge};
use crate::projekt::{Effect, EffectKind, ObjectId};
use serde_json::json;

fn effekt(id: &str, kind: EffectKind, werte: serde_json::Value) -> Effect {
    Effect {
        id: ObjectId(id.into()),
        kind,
        enabled: true,
        bypassed: false,
        mix: 1.0,
        beats: 1.0,
        length: 0.5,
        damping: 0.5,
        parameters: serde_json::from_value(werte).expect("Parameter"),
    }
}

fn tiefpass(id: &str, hz: f64) -> Effect {
    effekt(
        id,
        EffectKind::Filter,
        json!({"mode": "lowpass", "cutoffHz": hz, "resonanceQ": std::f64::consts::FRAC_1_SQRT_2}),
    )
}

fn zerrung(id: &str) -> Effect {
    effekt(id, EffectKind::Saturation, json!({"driveDb": 6.0}))
}

fn echo(id: &str) -> Effect {
    Effect {
        mix: 0.7,
        beats: 0.125,
        length: 0.4,
        damping: 0.2,
        ..effekt(id, EffectKind::Echo, json!({}))
    }
}

/// Der Clubfilter bei rund 280 Hz; `slope` ist eine Wahltaste, also eine andere Bauart.
fn club(id: &str, slope: &str) -> Effect {
    effekt(
        id,
        EffectKind::ClubFilter,
        json!({"sweep": -0.75, "resonance": 0.2, "driveDb": 6.0, "spreadOct": 0.0, "morph": -1.0,
               "mode": "sweep", "slope": slope}),
    )
}

fn folge(effekte: &[Effect], revision: u64, quittung: &Arc<EffektQuittung>) -> Box<Effektfolge> {
    Effektfolge::vorbereiten(effekte, 48_000, 120.0, revision, quittung.clone()).expect("Folge")
}

/// Ein stehender Ton bei 2 kHz, halbe Aussteuerung.
fn ton(n: usize) -> f32 {
    0.5 * (TAU * (n % 24) as f32 / 24.0).sin()
}

/// Kein Trockenblitz: Ein Ton bei 2 kHz steht vor einem fast geschlossenen Filter. Was auch immer an der Kette
/// geändert wird — dazu, weg, umgestellt, ausgetauscht, andere Bauart —, er kommt nie offen durch, und nichts springt.
/// Kontrolle: Ohne Filter steht er offen da.
#[test]
fn umbau_ohne_trockenblitz_und_ohne_sprung() {
    let ketten: [(&str, Vec<Effect>); 10] = [
        ("nur das Filter", vec![tiefpass("f", 150.0)]),
        ("Zerrung dahinter", vec![tiefpass("f", 150.0), zerrung("s")]),
        (
            "Zerrung davor",
            vec![zerrung("v"), tiefpass("f", 150.0), zerrung("s")],
        ),
        (
            "umgestellt",
            vec![tiefpass("f", 150.0), zerrung("v"), zerrung("s")],
        ),
        ("Echo statt Zerrung", vec![tiefpass("f", 150.0), echo("e")]),
        (
            "Filter hinter das Echo",
            vec![echo("e"), tiefpass("f", 150.0)],
        ),
        ("Filter vor das Echo", vec![tiefpass("f", 150.0), echo("e")]),
        ("anderes Filter", vec![club("c", "steep"), echo("e")]),
        ("andere Bauart", vec![club("c", "gentle"), echo("e")]),
        ("Echo weg", vec![club("c", "gentle")]),
    ];
    let quittung = Arc::default();
    let mut kanal = KanalFolge::default();
    let (mut uhr, mut letzter) = (0, 0.0f32);
    let mut lauf = |kanal: &mut KanalFolge, frames: usize| {
        let (mut laut, mut sprung) = (0.0f32, 0.0f32);
        for _ in 0..frames {
            let x = ton(uhr);
            uhr += 1;
            let y = kanal.schritt(x, x).0;
            laut = laut.max(y.abs());
            sprung = sprung.max((y - letzter).abs());
            letzter = y;
        }
        (laut, sprung)
    };
    for (i, (name, kette)) in ketten.iter().enumerate() {
        let vorher = lauf(&mut kanal, 4_800).1;
        assert!(
            kanal.setze(folge(kette, i as u64 + 1, &quittung)).is_none(),
            "{name}"
        );
        let (laut, sprung) = lauf(&mut kanal, 14_400);
        drop(kanal.abfall());
        let nachher = lauf(&mut kanal, 4_800).1;
        println!(
            "{name}: Spitze {laut:.4}, grösster Schritt {sprung:.4} ({vorher:.4}, {nachher:.4})"
        );
        // Das erste Filter kommt vor den offenen Ton: Dieser eine Übergang beginnt trocken.
        if i > 0 {
            assert!(laut < 0.1, "{name}: {laut}");
            assert!(
                sprung < 1.5 * vorher.max(nachher) + 0.004,
                "{name}: Schritt {sprung}, sonst {vorher} und {nachher}"
            );
        }
    }
    assert!(kanal.setze(folge(&[], 99, &quittung)).is_none());
    let (offen, _) = lauf(&mut kanal, 14_400);
    assert!(offen > 0.4, "Kontrolle: der offene Ton ({offen})");
}

/// Was bleibt, merkt nichts: Dieselbe Kette noch einmal gebaut und eingesetzt klingt Bit für Bit weiter, jede Art mit
/// ihren Vorgaben. Kontrolle: Eine frisch begonnene Kette klingt an dieser Stelle anders, denn ihr fehlt das
/// Gedächtnis.
#[test]
fn umbau_derselben_kette_ist_bitgleich() {
    let mut vorgaben: Vec<Effect> = serde_json::from_str(include_str!(
        "../../../proben/vertraege/effektvorgaben.json"
    ))
    .expect("die Vertragsdatei ist eine Effektliste");
    for e in &mut vorgaben {
        e.mix = e.mix.max(0.5);
        if e.kind == EffectKind::ClubFilter {
            e.parameters.insert("sweep".into(), json!(-0.4));
        }
    }
    let quittung = Arc::default();
    let laut =
        |n: usize| 0.4 * (TAU * 0.0031 * n as f32).sin() + 0.2 * (TAU * 0.0127 * n as f32).sin();
    for kette in vorgaben.chunks(4) {
        let mut bleibt = KanalFolge::default();
        let mut kanal = KanalFolge::default();
        let mut frisch = KanalFolge::default();
        for k in [&mut bleibt, &mut kanal, &mut frisch] {
            assert!(k.replace_silent(folge(kette, 1, &quittung)).is_none());
        }
        let mut gegenprobe = 0.0f32;
        for n in 0..14_400 {
            if n == 7_200 {
                assert!(kanal.setze(folge(kette, 2, &quittung)).is_none());
                frisch = KanalFolge::default();
                assert!(frisch.replace_silent(folge(kette, 2, &quittung)).is_none());
            }
            let x = laut(n);
            let (a, b) = (bleibt.schritt(x, -x), kanal.schritt(x, -x));
            assert_eq!(
                (a.0.to_bits(), a.1.to_bits()),
                (b.0.to_bits(), b.1.to_bits()),
                "{}: Frame {n}",
                kette[0].id.0
            );
            let c = frisch.schritt(x, -x);
            gegenprobe = gegenprobe.max((a.0 - c.0).abs());
        }
        assert!(gegenprobe > 1e-3, "{}: {gegenprobe}", kette[0].id.0);
        assert!(kanal.abfall().is_some());
    }
}

/// Eine Fahne klingt aus, wo sie steht. Und sie kommt wieder: Ein Effekt, der in dieser Zeit zurückkehrt, nimmt
/// seinen Kern.
#[test]
fn umbau_fahne_klingt_aus_und_kommt_zurueck() {
    let bandecho = effekt(
        "b",
        EffectKind::TapeEcho,
        json!({"timeBeats": 0.25, "timeMs": 375.0, "feedback": 0.6, "wow": 0.0, "flutter": 0.0, "driveDb": 0.0,
               "lowCutHz": 20.0, "highCutHz": 8000.0, "pingPong": 0.0, "hold": 0.0, "medium": "tape"}),
    );
    let hall = Effect {
        mix: 0.6,
        length: 0.6,
        damping: 0.3,
        ..effekt("h", EffectKind::Hall, json!({}))
    };
    let quittung = Arc::default();
    for e in [echo("e"), bandecho, hall] {
        let kette = std::slice::from_ref(&e);
        let mut bleibt = KanalFolge::default();
        let mut geht = KanalFolge::default();
        let mut kehrt = KanalFolge::default();
        for k in [&mut bleibt, &mut geht, &mut kehrt] {
            assert!(k.replace_silent(folge(kette, 1, &quittung)).is_none());
            for n in 0..4_800 {
                k.schritt(ton(n), ton(n));
            }
            for _ in 0..240 {
                k.schritt(0.0, 0.0);
            }
        }
        let leer = folge(&[], 2, &quittung);
        assert!(geht.setze(leer).is_none());
        assert!(kehrt.setze(folge(&[], 2, &quittung)).is_none());
        assert_eq!(geht.test_klingen_aus(), 1);
        let (mut fern, mut fern_zurueck, mut laut) = (0.0f32, 0.0f32, 0.0f32);
        for n in 0..48_000 * 3 {
            if n == 9_600 {
                drop(kehrt.abfall());
                assert!(kehrt.setze(folge(kette, 3, &quittung)).is_none());
                assert_eq!(kehrt.test_klingen_aus(), 0, "der alte Kern ist zurück");
            }
            let a = bleibt.schritt(0.0, 0.0);
            let b = geht.schritt(0.0, 0.0);
            let c = kehrt.schritt(0.0, 0.0);
            fern = fern.max((a.0 - b.0).abs()).max((a.1 - b.1).abs());
            fern_zurueck = fern_zurueck.max((a.0 - c.0).abs());
            laut = laut.max(a.0.abs());
        }
        let name = &e.id.0;
        assert!(laut > 0.02, "{name}: Kontrolle, die Fahne klingt ({laut})");
        assert!(fern < 1e-5, "{name}: nach dem Entfernen {fern}");
        assert!(fern_zurueck < 1e-5, "{name}: zurückgekehrt {fern_zurueck}");
        for _ in 0..48_000 * 4 {
            geht.schritt(0.0, 0.0);
        }
        assert_eq!(geht.test_klingen_aus(), 0, "{name}");
        assert!(geht.ruht(), "{name}");
        // Danach ist die Kette wieder gerade, auch für die negative Null.
        assert_eq!(
            geht.schritt(-0.0, 0.0).0.to_bits(),
            (-0.0f32).to_bits(),
            "{name}"
        );
    }
}

/// Zieht das Filter vor das Echo, bleibt dessen alter Inhalt gefiltert (`arrangementkanal::laege_offen`).
#[test]
fn umbau_filter_vor_das_echo_laesst_die_fahne_gefiltert() {
    let quittung = Arc::default();
    let vorher = [echo("e"), tiefpass("f", 150.0)];
    let mut bleibt = KanalFolge::default();
    let mut geht = KanalFolge::default();
    let mut offen = KanalFolge::default();
    for (k, kette) in [
        (&mut bleibt, &vorher[..]),
        (&mut geht, &vorher[..]),
        (&mut offen, &vorher[..1]),
    ] {
        assert!(k.replace_silent(folge(kette, 1, &quittung)).is_none());
        for n in 0..4_800 {
            k.schritt(ton(n), ton(n));
        }
        for _ in 0..240 {
            k.schritt(0.0, 0.0);
        }
    }
    let nachher = [tiefpass("f", 150.0), echo("e")];
    assert!(geht.setze(folge(&nachher, 2, &quittung)).is_none());
    assert_eq!(geht.test_klingen_aus(), 1, "die alte Kette, ganz");
    let (mut laut, mut laut_offen) = (0.0f32, 0.0f32);
    for n in 0..48_000 * 3 {
        let a = bleibt.schritt(0.0, 0.0);
        let b = geht.schritt(0.0, 0.0);
        // Gleich, bis die alte Kette als ausgeklungen gilt; da ist der Ton längst unter jedem Mass.
        assert!(
            a.0 == b.0 || (a.0 - b.0).abs() < 1e-12,
            "Frame {n}: {} statt {}",
            b.0,
            a.0
        );
        laut = laut.max(a.0.abs());
        laut_offen = laut_offen.max(offen.schritt(0.0, 0.0).0.abs());
    }
    assert!(laut > 1e-4, "die Fahne klingt ({laut})");
    assert!(
        laut_offen > 30.0 * laut,
        "Kontrolle: {laut_offen} gegen {laut}"
    );
    assert!(geht.wartet(), "ihr Kasten kommt noch");
    for _ in 0..48_000 * 4 {
        geht.schritt(0.0, 0.0);
    }
    assert!(geht.ruht());
    assert!(geht.abfall().is_some());
    assert!(!geht.wartet());

    let band = effekt(
        "b",
        EffectKind::TapeEcho,
        json!({"timeBeats": 0.25, "timeMs": 375.0, "feedback": 0.6, "wow": 0.0, "flutter": 0.0, "driveDb": 0.0,
               "lowCutHz": 20.0, "highCutHz": 8000.0, "pingPong": 0.0, "hold": 0.0, "medium": "tape"}),
    );
    let mut haelt = KanalFolge::default();
    let kette = [band.clone(), tiefpass("f", 4_000.0)];
    assert!(haelt.replace_silent(folge(&kette, 1, &quittung)).is_none());
    for n in 0..24_000 {
        if n == 12_000 {
            let hold = super::effektfolge::effekt_live_kennung("hold").expect("ein Live-Wert");
            haelt.live_wert(1, 0, hold, 1.0, false);
        }
        haelt.schritt(ton(n), ton(n));
    }
    let mut fest = band;
    fest.parameters.insert("hold".into(), json!(1.0));
    let kette = [tiefpass("f", 4_000.0), fest];
    assert!(haelt.setze(folge(&kette, 2, &quittung)).is_none());
    let mut spaet = 0.0f32;
    for n in 0..48_000 * 10 {
        let y = haelt.schritt(0.0, 0.0).0;
        if n > 48_000 * 9 {
            spaet = spaet.max(y.abs());
        }
    }
    assert!(spaet > 0.05, "die gehaltene Schleife steht ({spaet})");
}

/// Das Filter hin und her, schneller als etwas ausklingen kann: Zwölfmal in anderthalb Sekunden wechselt es die Seite
/// des Echos, während der Ton bei 2 kHz steht. Er kommt nie offen durch, nichts springt, und jeder Kasten kommt heraus.
#[test]
fn umbau_filter_und_echo_im_schnellen_wechsel() {
    let quittung = Arc::new(EffektQuittung::default());
    let ketten = [
        [echo("e"), tiefpass("f", 150.0)],
        [tiefpass("f", 150.0), echo("e")],
    ];
    let mut kanal = KanalFolge::default();
    let mut zurueck = Vec::with_capacity(32);
    zurueck.extend(kanal.replace_silent(folge(&ketten[0], 1, &quittung)));
    let (mut laut, mut sprung, mut letzter) = (0.0f32, 0.0f32, 0.0f32);
    for n in 0..48_000 * 10 {
        if (24_000..24_000 + 12 * 6_000).contains(&n) && n % 6_000 == 0 {
            let i = (n - 24_000) / 6_000;
            zurueck.extend(kanal.setze(folge(&ketten[(i + 1) % 2], i as u64 + 2, &quittung)));
        }
        let y = kanal.schritt(ton(n), ton(n)).0;
        if n > 12_000 {
            laut = laut.max(y.abs());
            sprung = sprung.max((y - letzter).abs());
        }
        letzter = y;
        if n % 480 == 0 {
            zurueck.extend(kanal.abfall());
        }
    }
    println!("Spitze {laut:.4}, grösster Schritt {sprung:.4}");
    assert!(laut < 0.05, "{laut}");
    assert!(sprung < 0.02, "{sprung}");
    assert_eq!(zurueck.len(), 12);
    assert_eq!(quittung.revision.load(Ordering::Acquire), 13);
    assert!(!kanal.wartet());
}

/// Zwanzig Umbauten in 60 ms, im Callback ohne Haufenaufruf: Jeder Kasten kommt wieder heraus, die letzte Fassung ist
/// quittiert, und der Ausgang bleibt endlich und im Rahmen.
#[test]
fn umbau_zwanzigmal_schnell_ohne_haufen() {
    let vorrat = [
        tiefpass("f", 900.0),
        echo("e"),
        zerrung("s"),
        club("c", "steep"),
    ];
    let quittung = Arc::new(EffektQuittung::default());
    let kaesten: Vec<Box<Effektfolge>> = (0..20usize)
        .map(|i| {
            let mut kette: Vec<Effect> = (0..=i % 4)
                .map(|k| vorrat[(i * 3 + k * 5) % 4].clone())
                .collect();
            kette.sort_by(|a, b| a.id.0.cmp(&b.id.0));
            kette.dedup_by(|a, b| a.id == b.id);
            if i % 3 == 0 {
                kette.reverse();
            }
            // Neue Kennungen häufen Fahnen an: mehr als Platz haben.
            for e in &mut kette {
                e.id.0 = format!("{}-{}", e.id.0, i / 2);
            }
            folge(&kette, i as u64 + 1, &quittung)
        })
        .collect();
    let mut zurueck = Vec::with_capacity(32);
    let mut kanal = KanalFolge::default();
    let (mut spitze, mut fahnen, mut uhr) = (0.0f32, 0, 0);
    // `by_ref`: Die Schleife selbst gäbe an ihrem Ende den Puffer dieser Liste frei (20 Zeiger, 160 Byte), mitten in der
    // Messung.
    let mut kaesten = kaesten.into_iter();
    crate::haufenzaehler::nullen();
    for kasten in kaesten.by_ref() {
        if let Some(alt) = kanal.setze(kasten) {
            zurueck.push(alt);
        }
        for _ in 0..144 {
            let y = kanal.schritt(ton(uhr), -ton(uhr));
            uhr += 1;
            assert!(y.0.is_finite() && y.1.is_finite());
            spitze = spitze.max(y.0.abs()).max(y.1.abs());
        }
        if let Some(alt) = kanal.abfall() {
            zurueck.push(alt);
        }
        kanal.saeubere();
        fahnen = fahnen.max(kanal.test_klingen_aus());
    }
    for n in 0..48_000 * 8 {
        kanal.schritt(0.0, 0.0);
        if n % 480 == 0
            && let Some(alt) = kanal.abfall()
        {
            zurueck.push(alt);
        }
    }
    let haufen = (
        crate::haufenzaehler::rufe(),
        crate::haufenzaehler::freigegeben(),
    );
    drop(kaesten);
    assert_eq!(
        haufen,
        (0, 0),
        "Allokationen und freigegebene Bytes im Callback"
    );
    assert_eq!(
        zurueck.len(),
        19,
        "neunzehn abgelöst oder überholt, einer klingt"
    );
    assert_eq!(quittung.revision.load(Ordering::Acquire), 20);
    assert!((0.1..4.0).contains(&spitze), "{spitze}");
    assert!((2..=12).contains(&fahnen), "{fahnen} Fahnen zugleich");
    assert!(kanal.ruht());
}

/// Der umgezogene Kern übernimmt die neuen Werte.
#[test]
fn umbau_uebernimmt_die_neuen_werte() {
    let quittung = Arc::default();
    let neu = [tiefpass("f", 2_500.0), zerrung("s")];
    let mut kanal = KanalFolge::default();
    let mut frisch = KanalFolge::default();
    assert!(
        kanal
            .replace_silent(folge(&[tiefpass("f", 150.0)], 1, &quittung))
            .is_none()
    );
    assert!(frisch.replace_silent(folge(&neu, 1, &quittung)).is_none());
    let mut fern = 0.0f32;
    let mut vorher = 0.0f32;
    for n in 0..48_000 {
        if n == 4_800 {
            assert!(kanal.setze(folge(&neu, 2, &quittung)).is_none());
        }
        let x = ton(n);
        let (a, b) = (kanal.schritt(x, x).0, frisch.schritt(x, x).0);
        if n < 4_800 {
            vorher = vorher.max((a - b).abs());
        }
        if n > 24_000 {
            fern = fern.max((a - b).abs());
        }
    }
    assert!(
        vorher > 0.05,
        "Kontrolle: vorher klingt es anders ({vorher})"
    );
    assert!(fern < 1e-4, "nach dem Ausgleiten {fern}");
}
