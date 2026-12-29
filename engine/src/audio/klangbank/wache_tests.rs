//! Die Regeln der Wache an einem eigenen Stand: ohne Faden, ohne Uhr und ohne Speicher.

use super::*;
use BankKennung::{Chor, Gitarre, Orgel};

#[derive(Default)]
struct Buch {
    beruehrt: Vec<BankKennung>,
    frei: Vec<BankKennung>,
    gewartet: u32,
}

/// Schreibt mit. `beim_warten` läuft, während die Runde auf die letzten Tonblöcke wartet.
struct Schreiber<'a>(Buch, &'a dyn Fn());

impl Haende for Schreiber<'_> {
    fn beruehre(&mut self, k: BankKennung) {
        self.0.beruehrt.push(k);
    }
    fn gib_frei(&mut self, k: BankKennung) {
        assert!(self.0.gewartet > 0, "erst warten, dann freigeben");
        self.0.frei.push(k);
    }
    fn warte(&mut self) {
        self.0.gewartet += 1;
        (self.1)();
    }
}

fn runde_mit(w: &Wache, jetzt: u32, beim_warten: &dyn Fn()) -> Buch {
    let mut schreiber = Schreiber(Buch::default(), beim_warten);
    let wach = w.runde(jetzt, &Mutex::new(()), &mut schreiber);
    assert_eq!(wach, !schreiber.0.beruehrt.is_empty());
    schreiber.0
}

fn runde(w: &Wache, jetzt: u32) -> Buch {
    runde_mit(w, jetzt, &|| {})
}

/// Ein Stand, in dem diese Bänke seit Sekunde 0 geladen und wach sind.
fn wach(baenke: &[BankKennung]) -> Wache {
    let w = Wache::neu();
    for &k in baenke {
        w.wecke(k, 0, false, || panic!("eine frisch geladene ist schon da"))
            .unwrap();
    }
    w
}

fn stueck(baenke: &[BankKennung]) -> Bankbedarf {
    Bankbedarf {
        stueck: baenke.iter().copied().collect(),
        je_stimme: Vec::new(),
    }
}

#[test]
fn wach_bleibt_nur_was_das_stueck_spielt() {
    let w = wach(&[Chor, Gitarre]);
    w.setze_bedarf(0, &stueck(&[Chor]), 0);
    let b = runde(&w, FRIST_S - 1);
    assert_eq!((b.beruehrt, b.frei), (vec![Chor, Gitarre], vec![]));

    let b = runde(&w, FRIST_S);
    assert_eq!((b.beruehrt, b.frei), (vec![Chor], vec![Gitarre]));
    assert!(w.gib_aus(Chor) && !w.gib_aus(Gitarre));

    // Eine freigegebene Bank wird weder noch einmal freigegeben noch berührt.
    let b = runde(&w, FRIST_S + 21);
    assert_eq!((b.beruehrt, b.frei, b.gewartet), (vec![Chor], vec![], 0));
}

/// Der Tonfaden liest nie eine Bank, die gerade freigegeben ist. Schon bevor die Runde wartet, bekommt sie kein neuer
/// Block mehr; hat einer sie in dieser Zeit noch gelesen, bleibt sie.
#[test]
fn vor_der_freigabe_bekommt_kein_ton_sie_mehr() {
    let w = wach(&[Gitarre]);
    let b = runde_mit(&w, 1_000, &|| assert!(!w.gib_aus(Gitarre)));
    assert_eq!((b.frei, b.gewartet), (vec![Gitarre], 1));

    let w = wach(&[Gitarre]);
    let noch_im_block = || w.klingt[Gitarre as usize].store(true, Ordering::Relaxed);
    let b = runde_mit(&w, 1_000, &noch_im_block);
    assert_eq!((b.frei, b.beruehrt), (vec![], vec![Gitarre]));
    assert!(w.gib_aus(Gitarre));
}

#[test]
fn ein_wunsch_mitten_in_der_freigabe_behaelt_sie() {
    let w = wach(&[Gitarre]);
    let wunsch = || {
        assert!(
            !w.merke_gebrauch(Gitarre, 1_001),
            "sie ist auf dem Weg hinaus"
        );
        w.wecke(Gitarre, 1_001, false, || panic!("noch ist keine Seite weg"))
            .unwrap();
    };
    let b = runde_mit(&w, 1_000, &wunsch);
    assert_eq!((b.frei, b.beruehrt), (vec![], vec![Gitarre]));
}

/// Erst sind die Seiten zurück, dann bekommt der Tonfaden die Bank. Kommen sie nicht, bekommt er sie nie, und kein Render hält
/// sie.
#[test]
fn wecken_holt_die_seiten_vor_dem_ersten_ton() {
    let w = wach(&[Orgel]);
    assert_eq!(runde(&w, 1_000).frei, vec![Orgel]);
    assert!(!w.merke_gebrauch(Orgel, 1_000));
    let weg = w.wecke(Orgel, 1_000, true, || Err("Die Datei fehlt.".into()));
    assert!(weg.is_err() && !w.gib_aus(Orgel));
    assert_eq!(w.gehalten[Orgel as usize].load(Ordering::SeqCst), 0);

    let zurueck = std::cell::Cell::new(false);
    let hole = || {
        assert!(!w.gib_aus(Orgel));
        zurueck.set(true);
        Ok(())
    };
    w.wecke(Orgel, 1_000, false, hole).unwrap();
    assert!(zurueck.get() && w.gib_aus(Orgel));
    assert_eq!(runde(&w, 1_000 + FRIST_S).frei, vec![]);
}

#[test]
fn ein_render_haelt_seine_bank_und_was_klingt_bleibt() {
    let w = wach(&[Chor]);
    w.wecke(Chor, 0, true, || panic!("sie war wach")).unwrap();
    assert_eq!(runde(&w, 50_000).beruehrt, vec![Chor]);
    w.gehalten[Chor as usize].fetch_sub(1, Ordering::SeqCst);
    assert!(w.gib_aus(Chor));
    assert_eq!(runde(&w, 60_000).beruehrt, vec![Chor]);
    assert_eq!(runde(&w, 59_999 + FRIST_S).beruehrt, vec![Chor]);
    assert_eq!(runde(&w, 60_000 + FRIST_S).frei, vec![Chor]);
}

/// Wer das Stück wechselt, hat für das alte noch die Frist; spielt es ein anderer Sequenzer, bleibt es ganz.
#[test]
fn ein_anderes_stueck_gibt_nach_der_frist_frei() {
    let w = wach(&[Chor, Orgel]);
    w.setze_bedarf(0, &stueck(&[Chor, Orgel]), 0);
    w.setze_bedarf(3, &stueck(&[Orgel]), 0);
    assert_eq!(runde(&w, 5_000).beruehrt, vec![Chor, Orgel]);
    w.setze_bedarf(0, &stueck(&[]), 5_000);
    assert_eq!(runde(&w, 4_999 + FRIST_S).frei, vec![]);
    let b = runde(&w, 5_000 + FRIST_S);
    assert_eq!((b.frei, b.beruehrt), (vec![Chor], vec![Orgel]));
    // Nach zwei Stunden ohne Ton und Griff schläft auch das offene Stück.
    assert_eq!(runde(&w, 4_999 + RUHE_S).frei, vec![]);
    assert_eq!(runde(&w, 5_000 + RUHE_S).frei, vec![Orgel]);
}

/// Beim Öffnen lädt, was Noten hat. Kommt im selben Stück ein Gerät dazu oder bekommt eine Stimme eine andere Bank, hat das
/// eben jemand in der Hand: Das lädt auch ohne Note.
#[test]
fn geladen_wird_was_noten_hat_oder_eben_dazukam() {
    let w = Wache::neu();
    let menge = |baenke: &[BankKennung]| baenke.iter().copied().collect::<Bankmenge>();
    let bedarf = Bankbedarf {
        stueck: menge(&[Chor]),
        je_stimme: vec![menge(&[]), menge(&[Chor]), menge(&[Gitarre])],
    };
    assert_eq!(w.neu_verlangt(0, &bedarf, false), menge(&[Chor]));
    w.setze_bedarf(0, &bedarf, 0);
    assert_eq!(w.der_stimme(0, 2), menge(&[Gitarre]));
    assert_eq!(w.neu_verlangt(0, &bedarf, true), menge(&[Chor]));

    let mut mehr = bedarf.clone();
    mehr.je_stimme[2] = menge(&[Orgel]);
    assert_eq!(w.neu_verlangt(0, &mehr, true), menge(&[Chor, Orgel]));
    assert_eq!(w.neu_verlangt(0, &mehr, false), menge(&[Chor]));
    // Eine Spur weiter vorn ist weg: Dieselbe Gitarre rückt nur nach.
    mehr.je_stimme = vec![menge(&[Chor]), menge(&[Gitarre])];
    assert_eq!(w.neu_verlangt(0, &mehr, true), menge(&[Chor]));
    // Was es nicht gibt, hat keine Bank.
    assert_eq!(w.der_stimme(99, 0), menge(&[]));
    assert_eq!(w.der_stimme(0, 999), menge(&[]));
}

#[test]
fn ein_ton_ohne_bank_verlangt_sie() {
    let w = wach(&[Chor]);
    assert!(w.gib_aus(Chor) && !w.gib_aus(Gitarre) && !w.gib_aus(Gitarre));
    let verlangt = Bankmenge(w.verlangt.load(Ordering::Relaxed));
    assert_eq!(verlangt.iter().collect::<Vec<_>>(), vec![Gitarre]);
}

/// Ein Render zählt jede seiner Bänke einmal und lässt sie am Ende los. Klavier hält sonst keine Probe.
#[test]
fn die_haltung_endet_mit_dem_render() {
    let gehalten = || WACHE.gehalten[BankKennung::Klavier as usize].load(Ordering::SeqCst);
    let mut haltung = Haltung::default();
    assert_eq!(gehalten(), 0);
    haltung.nimm(BankKennung::Klavier).expect("Prüfbank");
    haltung.nimm(BankKennung::Klavier).expect("Prüfbank");
    assert_eq!(
        (gehalten(), WACHE.ist_wach(BankKennung::Klavier)),
        (1, true)
    );
    drop(haltung);
    assert_eq!(gehalten(), 0);
}

/// Der erste Schlag nach langer Ruhe: Das Schlagwerk lädt zuerst, alles andere danach.
#[test]
fn beim_start_kommt_das_schlagwerk_zuerst() {
    let stueck: Bankmenge = [
        BankKennung::Chor,
        BankKennung::Geige,
        BankKennung::Schlagwerk,
    ]
    .into_iter()
    .collect();
    let folge: Vec<_> = nach_dringlichkeit(stueck).collect();
    assert_eq!(
        folge,
        [
            BankKennung::Schlagwerk,
            BankKennung::Chor,
            BankKennung::Geige
        ]
    );
    assert_eq!(nach_dringlichkeit(Bankmenge::default()).count(), 0);
}
