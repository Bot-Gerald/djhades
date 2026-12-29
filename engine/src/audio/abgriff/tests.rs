//! Die Bausteine des Abgriffs ohne Gerät: Wahl, Ringe, Faden. Der Mixer steht in `engine/liveabgriff.rs`, die Rechnung in
//! `bild.rs`, die Zeit in `uhrwerk.rs`.

use super::*;

const SPUR: Stelle = Stelle::Spur {
    adresse: GLOBAL,
    stimme: 30,
};
const KANAL: Stelle = Stelle::Kanal(15);

impl Leser {
    fn platz_fuer_test(&mut self, stelle: Stelle) -> Option<&mut Leseplatz> {
        let kode = |p: &Leseplatz| p.marken.peek().map_or(p.kode, |marke| marke.kode);
        self.plaetze.iter_mut().find(|p| kode(p) == stelle.kode())
    }

    /// Alle Frames, die für eine Quelle bereitliegen.
    pub(in crate::audio) fn alles_fuer_test(&mut self, stelle: Stelle) -> Vec<[f32; 2]> {
        let Some(platz) = self.platz_fuer_test(stelle) else {
            return Vec::new();
        };
        let mut alle = Vec::new();
        while let Ok(marke) = platz.marken.pop() {
            assert_eq!(marke.kode, stelle.kode());
            let stueck = platz
                .ton
                .read_chunk(2 * marke.frames as usize)
                .expect("hinter jeder Marke liegen ihre Frames");
            let (erstes, zweites) = stueck.as_slices();
            alle.extend(erstes.iter().chain(zweites).copied());
            stueck.commit_all();
            platz.kode = marke.kode;
            platz.werte = marke.werte;
        }
        assert_eq!(platz.ton.slots(), 0, "Frames ohne Marke");
        alle.as_chunks::<2>().0.to_vec()
    }

    /// Die Innenwerte der zuletzt mit [`Self::alles_fuer_test`] gelesenen Marke.
    pub(in crate::audio) fn innen_fuer_test(&mut self, stelle: Stelle) -> Innen {
        self.platz_fuer_test(stelle)
            .map_or(Innen::NICHTS, |platz| platz.werte.innen)
    }

    pub(in crate::audio) fn abgriff_fuer_test(&self) -> &Arc<Abgriff> {
        &self.abgriff
    }
}

/// Die Rechenwerte einer Spur, von der nur die Anschläge bekannt sind.
fn nur_anschlaege(anschlaege: u32) -> Rechenwerte {
    Rechenwerte {
        innen: Innen {
            anschlaege,
            ..Innen::NICHTS
        },
        ..Rechenwerte::NICHTS
    }
}

/// Ein Block, wie der Mixer ihn abliefert: Jede Quelle bekommt `wert(stelle)`. `ab`: der Geräteframe am Anfang.
fn block_ab(zapf: &mut Zapfstelle, ab: Option<u64>, frames: usize, wert: impl Fn(Stelle) -> f32) {
    if !zapf.beginne_block(ab, frames, |_, _| ()) {
        return;
    }
    for _ in 0..frames {
        zapf.frame(|stelle| (wert(stelle), -wert(stelle)));
    }
    zapf.beende_block(0, |_, stimme| nur_anschlaege(u32::from(stimme)));
    let summe = wert(Stelle::Summe);
    zapf.summe(&[summe, -summe].repeat(frames), 2);
}

fn block(zapf: &mut Zapfstelle, wert: f32, frames: usize) {
    block_ab(zapf, None, frames, |_| wert);
}

fn spitze_links(bild: &Bild) -> f32 {
    f32::from_le_bytes(std::array::from_fn(|i| bild.bytes[16 + i]))
}

#[test]
fn jede_stelle_kommt_aus_ihrem_wort_zurueck() {
    for (stelle, linie) in [
        (Stelle::Keine, 16),
        (Stelle::Summe, 16),
        (Stelle::Studio, 16),
        (SPUR, 16),
        (KANAL, 15),
        (Stelle::Kanal(0), 0),
        (
            Stelle::Spur {
                adresse: 0,
                stimme: 0,
            },
            0,
        ),
        (
            Stelle::Spur {
                adresse: 15,
                stimme: 63,
            },
            15,
        ),
        (Stelle::OhneKick(GLOBAL), 16),
        (Stelle::OhneKick(3), 3),
    ] {
        assert_eq!(Stelle::aus_kode(stelle.kode()), stelle);
        assert_eq!(stelle.zeitlinie(), linie, "{stelle:?}");
    }
    assert_eq!(Stelle::Keine.kode(), 0);
    for unsinn in [
        Stelle::Kanal(16),
        Stelle::OhneKick(16),
        Stelle::Spur {
            adresse: 16,
            stimme: 0,
        },
        Stelle::Spur {
            adresse: GLOBAL,
            stimme: 64,
        },
    ] {
        assert_eq!(Stelle::aus_kode(unsinn.kode()), Stelle::Keine);
    }
    assert_eq!(Stelle::aus_kode(u32::MAX), Stelle::Keine);
}

fn gemessen(abgriff: &Abgriff) -> Vec<Stelle> {
    abgriff
        .wahl
        .iter()
        .map(|w| Stelle::aus_kode(w.load(Ordering::Relaxed)))
        .filter(|s| *s != Stelle::Keine)
        .collect()
}

/// Niemand verdrängt einen anderen. Jede Quelle bekommt ihre Messstelle, zwei Zuschauer derselben teilen sich eine,
/// und sie wird erst frei, wenn der letzte geht. Erst die siebzehnte Quelle findet keinen Platz mehr.
#[test]
fn jede_quelle_bekommt_ihre_messstelle() {
    let (_zapf, leser) = baue(48_000);
    let abgriff = &leser.abgriff;
    let schau = |stelle, bilder| abgriff.zuschauen(stelle, bilder);
    let summe = schau(Stelle::Summe, 30).expect("frei");
    let spur = schau(SPUR, 15).expect("frei");
    let kanal = schau(KANAL, 200).expect("frei");
    assert_eq!(gemessen(abgriff), [Stelle::Summe, SPUR, KANAL]);
    let noch_eine = schau(SPUR, 45).expect("frei");
    assert_eq!(noch_eine.eintrag.platz, spur.eintrag.platz);
    let raten = abgriff.auftrag().expect("vier sehen zu");
    assert_eq!(raten[..4], [30, 45, BILDER_MAX, 0]);
    assert!(kanal.sieht(abgriff, KANAL, BILDER_MAX) && !kanal.sieht(abgriff, KANAL, 30));

    drop(spur);
    assert_eq!(gemessen(abgriff), [Stelle::Summe, SPUR, KANAL]);
    drop(noch_eine);
    assert_eq!(gemessen(abgriff), [Stelle::Summe, KANAL]);
    let andere = schau(Stelle::Kanal(3), 30).expect("frei");
    assert_eq!(andere.eintrag.platz, 1, "der frei gewordene Platz");
    drop((summe, kanal, andere));

    let spur = |stimme| Stelle::Spur { adresse: 2, stimme };
    let mut voll: Vec<_> = (0..16).map(|s| schau(spur(s), 30).expect("frei")).collect();
    assert!(schau(spur(16), 30).is_none(), "die siebzehnte Quelle");
    voll.extend((0..16).map(|s| schau(spur(s), 30).expect("dieselbe Quelle")));
    assert!(schau(spur(0), 30).is_none(), "der dreiunddreißigste");
    drop(voll);
    assert!(gemessen(abgriff).is_empty());
}

/// Der Callback meldet jedem Sequenzer seine Spuren, und einmal, dass es keine mehr sind. Ohne Zuschauer sagt er nichts.
#[test]
fn jeder_sequenzer_erfaehrt_seine_spuren() {
    let (mut zapf, leser) = baue(48_000);
    let abgriff = Arc::clone(&leser.abgriff);
    let beginne = |zapf: &mut Zapfstelle| {
        let mut gemeldet = Vec::new();
        let misst = zapf.beginne_block(None, 480, |adresse, spuren| {
            gemeldet.push((adresse, spuren))
        });
        (misst, gemeldet, zapf.kanaele())
    };
    assert_eq!(beginne(&mut zapf), (false, vec![], 0));
    let spur = |adresse, stimme| {
        abgriff
            .zuschauen(Stelle::Spur { adresse, stimme }, 30)
            .expect("frei")
    };
    let a = [spur(3, 0), spur(3, 63), spur(GLOBAL, 5)];
    let kanal = abgriff.zuschauen(KANAL, 30);
    let soll = vec![(3, 1 | 1 << 63), (GLOBAL, 1 << 5)];
    assert_eq!(beginne(&mut zapf), (true, soll.clone(), 1 << 15));
    assert_eq!(beginne(&mut zapf), (true, soll, 1 << 15), "in jedem Block");
    drop(a);
    assert_eq!(
        beginne(&mut zapf),
        (true, vec![(3, 0), (GLOBAL, 0)], 1 << 15)
    );
    assert_eq!(beginne(&mut zapf), (true, vec![], 1 << 15));
    drop(kanal);
    assert_eq!(beginne(&mut zapf), (false, vec![], 0));
}

/// Bekommt eine Messstelle eine andere Quelle, steht kein Frame der alten unter dem Namen der neuen.
#[test]
fn der_leser_trennt_die_quellen() {
    let (mut zapf, mut leser) = baue(48_000);
    let abgriff = Arc::clone(&leser.abgriff);
    let mut verlauf = Verlauf::neu();
    let zuschauer = abgriff.zuschauen(SPUR, 30).expect("frei");
    block(&mut zapf, 0.1, 480);
    assert!(leser.plaetze[0].lies(&mut verlauf));
    assert_eq!(leser.plaetze[0].kode, SPUR.kode());
    assert_eq!(leser.plaetze[0].werte.innen.anschlaege, 30);
    assert_eq!((verlauf.gesamt(), verlauf.anfang()), (480, 0));
    assert!(!leser.plaetze[0].lies(&mut verlauf), "nichts Neues");

    block(&mut zapf, 0.1, 480);
    drop(zuschauer);
    let _anderer = abgriff.zuschauen(KANAL, 30).expect("frei");
    block(&mut zapf, 0.2, 300);
    assert!(leser.plaetze[0].lies(&mut verlauf));
    assert_eq!(leser.plaetze[0].kode, KANAL.kode());
    assert_eq!((verlauf.gesamt(), verlauf.anfang()), (1_260, 960));
    let mut frames = Vec::new();
    verlauf.letzte(301, &mut frames);
    assert_eq!(frames[0], [0.0; 2], "von der alten Quelle bleibt nichts");
    assert!(frames[1..].iter().all(|f| *f == [0.2, -0.2]));
}

/// Fehlt ein Block, beginnt der Verlauf neu: Eine Naht mitten in der Schwingung wäre ein falsches Bild.
#[test]
fn eine_luecke_beginnt_den_verlauf_neu() {
    let (mut zapf, mut leser) = baue(48_000);
    let abgriff = Arc::clone(&leser.abgriff);
    let _zuschauer = abgriff.zuschauen(SPUR, 30).expect("frei");
    let mut verlauf = Verlauf::neu();
    let platz = &mut leser.plaetze[0];
    block_ab(&mut zapf, Some(1_000), 480, |_| 0.5);
    platz.lies(&mut verlauf);
    block_ab(&mut zapf, Some(1_480), 480, |_| 0.5);
    assert!(!platz.lies(&mut verlauf));
    assert_eq!((platz.ende, verlauf.anfang()), (Some(1_960), 0));
    block_ab(&mut zapf, Some(2_440), 480, |_| 0.5);
    assert!(platz.lies(&mut verlauf));
    assert_eq!((platz.ende, verlauf.anfang()), (Some(2_920), 960));
}

/// Ein voller Ring verwirft ganze Blöcke, nie halbe, und danach geht es weiter.
#[test]
fn ein_voller_ring_verwirft_ganze_bloecke() {
    let (mut zapf, mut leser) = baue(8_000);
    let abgriff = Arc::clone(&leser.abgriff);
    let _zuschauer = abgriff.zuschauen(SPUR, 30).expect("frei");
    let mut verlauf = Verlauf::neu();
    for _ in 0..20 {
        block(&mut zapf, 0.5, 480);
    }
    leser.plaetze[0].lies(&mut verlauf);
    assert_eq!(verlauf.gesamt(), 4 * 480, "eine Viertelsekunde sind 2000");
    block(&mut zapf, 0.5, 480);
    leser.plaetze[0].lies(&mut verlauf);
    assert_eq!(verlauf.gesamt(), 5 * 480);
}

/// Jede Quelle legt ihr eigenes Bild aus, unter ihrem Namen, in ihrer Rate und nur bei neuen Frames.
#[test]
fn ein_durchgang_legt_je_quelle_ein_bild_aus() {
    let (mut zapf, leser) = baue(48_000);
    let abgriff = Arc::clone(&leser.abgriff);
    let mut werkstatt = Werkstatt::neu(leser, None);
    let stellen = [SPUR, KANAL, Stelle::Summe];
    let zuschauer = stellen.map(|s| abgriff.zuschauen(s, 60).expect("frei"));
    let halb = abgriff.zuschauen(Stelle::Kanal(1), 30).expect("frei");
    let mut bilder = zuschauer.each_ref().map(Zuschauer::bilder);
    let mut halbe = halb.bilder();
    let raten = abgriff.auftrag().expect("vier sehen zu");
    let neu = |r: &watch::Receiver<Bild>| r.has_changed().expect("der Abgriff lebt");

    assert_eq!(werkstatt.runde(&raten), 60);
    assert!(!bilder.iter().any(neu), "noch kein Ton");

    let wert = |stelle| match stelle {
        SPUR => 0.5,
        KANAL => 0.25,
        _ => 0.125,
    };
    block_ab(&mut zapf, None, 480, wert);
    werkstatt.runde(&raten);
    for (bild, stelle) in bilder.iter_mut().zip(stellen) {
        assert!(neu(bild), "{stelle:?}");
        let bild = *bild.borrow_and_update();
        assert_eq!(bild.stelle, stelle);
        assert!(bild.lebt);
        let soll = 20.0 * wert(stelle).log10();
        assert!((spitze_links(&bild) - soll).abs() < 0.01, "{stelle:?}");
        assert_eq!(bild.bytes[1588..1592], stelle.kode().to_le_bytes());
        // Innenwerte trägt nur die Spur.
        let merker = MERKER_SIGNAL | MERKER_GEWUENSCHT;
        let innen = if stelle == SPUR { 4 } else { 0 };
        assert_eq!(bild.bytes[3], merker | innen, "{stelle:?}");
    }
    werkstatt.runde(&raten);
    assert!(!bilder.iter().any(neu), "nichts Neues");

    halbe.borrow_and_update();
    let mut gezaehlt = 0;
    for _ in 0..20 {
        block_ab(&mut zapf, None, 480, wert);
        werkstatt.runde(&raten);
        gezaehlt += u32::from(neu(&halbe));
        halbe.borrow_and_update();
        assert!(bilder.iter_mut().all(|b| {
            let da = neu(b);
            b.borrow_and_update();
            da
        }));
    }
    assert!((10..=11).contains(&gezaehlt), "halbe Rate: {gezaehlt}");
}

/// Stille ohne Transport ist ein Standbild, das einmal genügt; mit einer klingenden Stimme nicht.
#[test]
fn ein_stilles_bild_sagt_ob_es_lebt() {
    let (mut zapf, leser) = baue(48_000);
    let abgriff = Arc::clone(&leser.abgriff);
    let mut werkstatt = Werkstatt::neu(leser, None);
    let zuschauer = abgriff.zuschauen(SPUR, 60).expect("frei");
    let mut bilder = zuschauer.bilder();
    let raten = abgriff.auftrag().expect("einer sieht zu");
    let mut lebt = |seit_s| {
        assert!(zapf.beginne_block(None, 480, |_, _| ()));
        zapf.beende_block(480, |_, _| Rechenwerte {
            innen: Innen {
                seit_s,
                ..Innen::NICHTS
            },
            ..Rechenwerte::NICHTS
        });
        werkstatt.runde(&raten);
        let bild = *bilder.borrow_and_update();
        assert_eq!(bild.bytes[3] & MERKER_SIGNAL, 0);
        bild.lebt
    };
    assert!(!lebt(f32::NAN));
    assert!(lebt(0.5));
}

/// Der Faden liefert Bilder, solange jemand zusieht, und endet mit dem Griff.
#[tokio::test]
async fn der_faden_liefert_und_endet() {
    let (mut zapf, leser) = baue(48_000);
    let stop = Arc::new(AtomicBool::new(false));
    let abgriff = starte(leser, Arc::clone(&stop), None).expect("Faden");
    let zuschauer = abgriff.zuschauen(SPUR, 60).expect("frei");
    let mut bilder = zuschauer.bilder();
    let frist = Instant::now() + Duration::from_secs(20);
    loop {
        assert!(Instant::now() < frist, "kein Bild in zwanzig Sekunden");
        block(&mut zapf, 0.5, 480);
        let pause = tokio::time::timeout(Duration::from_millis(10), bilder.changed());
        if pause.await.is_ok() {
            let bild = *bilder.borrow();
            assert_eq!(bild.stelle, SPUR);
            assert!((spitze_links(&bild) + 6.02).abs() < 0.01);
            break;
        }
    }
    stop.store(true, Ordering::Relaxed);
    // Es bleiben: dieser Griff, die Zapfstelle, der Zuschauer.
    while Arc::strong_count(&abgriff) > 3 {
        assert!(Instant::now() < frist, "der Faden endet nicht");
        tokio::time::sleep(Duration::from_millis(10)).await;
    }
}
