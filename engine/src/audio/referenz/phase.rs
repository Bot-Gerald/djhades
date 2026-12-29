//! Steht der Isolator neutral, umgehen ihn Deck, Schnitt, Sequenzer-Stimme und Master-Isolator; sonst hätte dieselbe Quelle, über Deck
//! und Schnitt gemischt, in der Summe Kerben.
//!
//! Das Orakel: [`isolator_uebertragung`] ist die Bilinearabbildung der Linkwitz-Riley-Weiche,
//! aus dem Lehrbuch geschrieben (nicht aus `dsp/eq.rs`). Die Messung ist ein Impuls durch den
//! echten Callback, dessen Antwort die vorhandene FFT in einen Frequenzgang verwandelt; Betrag und
//! Phase werden Bin für Bin gegen das Orakel gehalten. Was dabei auffällt, ist entweder der
//! beschriebene Vertrag oder ein Fehler.

use std::ops::Range;

use super::abgriff::Abgriffstelle;
use super::ergebnis::melde_gefallene;
use super::fixtures::{Fixture, Klick, q02, q03, q04_ton, standard_b};
use super::gemeinsam::{
    Komplex, beide, bin_hz, frames_aus, frequenzgang, groesster_schritt, gruppenlaufzeit_frames,
    isolator_uebertragung, kopf, neuer_fall, pruefe_ehrlichen_lauf, setup_kanaele,
};
use super::messung::{dbfs, differenz, rms_dbfs, schlimmer, seite, sinus_fit, versatz_erkennen};
use super::sitzung::{Aufbau, Aufnahme, Blockplan, Eingriff, Lauf, Sitzung, deck};
use super::vertrag::{NULL_MAX_FEHLER, NULL_RMS_REST_DBFS, RATE_HAUPT, SEED};
use crate::audio::dsp::{
    Band, Glaetter, MAX_BOOST_DB, MIN_EQ_DB, TRENNUNG_1_HZ, TRENNUNG_2_HZ, knopf_zu_gain,
};
use crate::commands::AudioBefehl;
use crate::schnitt_kette::{Kette, Spurzug};

/// Der Frame, auf dem der Impuls liegt: 0,4 s — Hülle des Decks, Fader, Bänder, Blende und die Hülle
/// des Abspielkopfs sind eingeschwungen.
const KLICK: usize = 19_200;
/// Länge der Impulsantwort, eine Zweierpotenz: 0,34 s bei 48 kHz, 2,93 Hz je Bin. Die Antwort der
/// Weiche ist nach wenigen Millisekunden abgeklungen.
const FENSTER_N: usize = 16_384;
/// Länge eines Impulslaufs in Frames.
const LAUF_FRAMES: usize = KLICK + FENSTER_N + 256;
/// Höhe des Impulses links und rechts (verschieden, damit eine vertauschte Seite auffiele).
const IMPULS: [f32; 2] = [0.25, -0.125];
/// Größter zulässiger komplexer Abstand zwischen gemessenem und analytischem Frequenzgang, absolut.
/// Die Messung rechnet in `f32` (Rauschen um 1e-5 je Bin); 1e-3 sind −60 dB.
const ANTWORT_TOLERANZ: f64 = 1e-3;
/// Das Nutzband der Frequenzgang-Vergleiche: ab 20 Hz bis 45 % der Abtastrate.
const BAND_VON_HZ: f64 = 20.0;
const BAND_BIS_ANTEIL: f64 = 0.45;

const NULL03_S: f64 = 1.3;
/// Ab hier gilt ein Lauf als eingeschwungen.
const AB_S: f64 = 0.3;

/// Eine Einstellung der drei Bänder als Reglerstellung (0…1, 0,5 neutral). Daraus werden die
/// Faktoren auf demselben Weg gerechnet, den Deck (`knopf_zu_gain`) und Schnitt-Spur (`Kette`)
/// gehen — also bitgleich.
#[derive(Debug, Clone, Copy)]
struct Einstellung {
    name: &'static str,
    knoepfe: [f32; 3],
}

impl Einstellung {
    fn gains(self) -> [f32; 3] {
        let g = |u| knopf_zu_gain(u, true, MAX_BOOST_DB, MIN_EQ_DB);
        [g(self.knoepfe[0]), g(self.knoepfe[1]), g(self.knoepfe[2])]
    }

    fn kette(self) -> Kette {
        Kette {
            baender: self.knoepfe,
            ..Kette::default()
        }
    }

    /// Die Bandfaktoren als Befehle an Kanal `k`.
    fn befehle(self, k: usize) -> Vec<AudioBefehl> {
        [Band::Tief, Band::Mitte, Band::Hoch]
            .into_iter()
            .zip(self.gains())
            .map(|(band, g)| AudioBefehl::DeckEqGain(deck(k), band, g))
            .collect()
    }
}

/// Die drei Einstellungen der EQ-Kopie: eine Anhebung in der Mitte, eine Absenkung der Höhen, ein
/// Bass-Kill. Keine ist neutral — sonst wäre die „Kopie“ der Bypass.
const EINSTELLUNGEN: [Einstellung; 3] = [
    Einstellung {
        name: "mitte_plus_3_db",
        knoepfe: [0.5, 0.75, 0.5],
    },
    Einstellung {
        name: "hoehen_zurueck",
        knoepfe: [0.5, 0.5, 0.4],
    },
    Einstellung {
        name: "bass_kill",
        knoepfe: [0.0, 0.5, 0.5],
    },
];

// ── Quellen und Läufe ───────────────────────────────────────────────────────────────

/// Q02 mit einem Impuls auf `KLICK`, links 0,25 und rechts −0,125.
fn impuls_quelle(rate: u32) -> Fixture {
    q02(
        rate,
        LAUF_FRAMES,
        &[Klick {
            frame: KLICK,
            links: IMPULS[0],
            rechts: IMPULS[1],
        }],
    )
}

fn mix_quelle(rate: u32) -> Fixture {
    let frames = frames_aus(rate, NULL03_S);
    let (klicks, _) = standard_b(rate, frames);
    let ton = q03(rate, frames, 0.05, SEED);
    let name = format!("{} + {}", klicks.name, ton.name);
    klicks.plus(&ton, &name)
}

/// Ein Lauf: Kanal `k` spielt die Quelle mit der Einstellung `decks[k]` (`None` heißt neutral);
/// mit `schnitt` spielt dieselbe Quelle zugleich über den Abspielkopf des Schnitts. Eine leere Liste
/// ist nur der Schnitt. `zusatz` geht ins zeitlose Setup, `eingriffe` liegen auf ihren Frames.
fn lauf(
    aufbau: Aufbau,
    quelle: &Fixture,
    decks: &[Option<Einstellung>],
    schnitt: bool,
    zusatz: Vec<AudioBefehl>,
    eingriffe: Vec<Eingriff>,
    frames: usize,
) -> Aufnahme {
    let mut s = Sitzung::neu(aufbau);
    let mut setup = Vec::new();
    if !decks.is_empty() {
        let quellen: Vec<&Fixture> = decks.iter().map(|_| quelle).collect();
        setup.extend(setup_kanaele(&quellen));
        for (k, eq) in decks.iter().enumerate() {
            if let Some(eq) = eq {
                setup.extend(eq.befehle(k));
            }
        }
    }
    if schnitt {
        s.schnitt_quelle(quelle);
        setup.push(AudioBefehl::SchnittFrames(quelle.frames() as u64));
        setup.push(AudioBefehl::SchnittPlay(true));
    }
    setup.extend(zusatz);
    s.befehle_anwenden(setup);
    let plan = Blockplan::fest(480);
    s.lauf(Lauf {
        frames,
        aktive_kanaele: decks.len().max(1),
        blockplan: &plan,
        eingriffe,
    })
}

/// Der Frequenzgang eines Abgriffs aus einem Impulslauf, links und rechts.
fn antwort(a: &Aufnahme, stelle: Abgriffstelle, kanal: usize) -> [Vec<Komplex>; 2] {
    let spur = match stelle {
        Abgriffstelle::VorKanalfx | Abgriffstelle::NachFader => a.rekorder.kanal(stelle, kanal),
        andere => a.rekorder.summe(andere),
    };
    let (l, r) = beide(spur);
    [
        frequenzgang(&l[KLICK..KLICK + FENSTER_N], f64::from(IMPULS[0])),
        frequenzgang(&r[KLICK..KLICK + FENSTER_N], f64::from(IMPULS[1])),
    ]
}

/// Die Freeze-Kopie: dieselbe Quelle durch den Zug einer Schnitt-Spur (`Spurzug`) — genau der
/// Baustein, den der Bounce (und damit „Einfrieren“) benutzt. Nur mit aktiver Kette: Ein
/// neutraler Zug wird im Betrieb umgangen und gäbe sonst den Allpass.
fn freeze_kopie(quelle: &Fixture, kette: &Kette) -> [Vec<f32>; 2] {
    assert!(
        !kette.umgangen(),
        "die Freeze-Kopie einer neutralen Kette wird im Betrieb umgangen"
    );
    let mut zug = Spurzug::neu(kette, quelle.rate as f32);
    let n = quelle.frames();
    let (mut l, mut r) = (Vec::with_capacity(n), Vec::with_capacity(n));
    for paar in quelle.pcm.as_chunks::<2>().0 {
        let (a, b) = zug.schritt(paar[0], paar[1]);
        l.push(a);
        r.push(b);
    }
    [l, r]
}

// ── Vergleichen ─────────────────────────────────────────────────────────────────────

/// Die Bins im Nutzband.
fn nutzband(rate: u32, n: usize) -> Range<usize> {
    let von = (BAND_VON_HZ / (f64::from(rate) / n as f64)).ceil() as usize;
    let bis = (BAND_BIS_ANTEIL * f64::from(rate) / (f64::from(rate) / n as f64)) as usize;
    von..bis
}

/// Der größte komplexe Abstand `|ist − soll(f)|` im Nutzband und die Frequenz, bei der er auftritt.
fn groesste_abweichung(rate: u32, ist: &[Komplex], soll: &dyn Fn(f64) -> Komplex) -> (f64, f64) {
    let n = (ist.len() - 1) * 2;
    let mut groesste = (0.0f64, 0.0f64);
    for k in nutzband(rate, n) {
        let f = bin_hz(rate, n, k);
        let abstand = (ist[k] - soll(f)).betrag();
        if abstand.is_nan() {
            return (f64::NAN, f);
        }
        if abstand > groesste.0 {
            groesste = (abstand, f);
        }
    }
    groesste
}

/// Die tiefste Kerbe eines Frequenzgangs im Nutzband: Betrag in dB und Frequenz.
fn tiefste_kerbe(rate: u32, g: &[Komplex]) -> (f64, f64) {
    let n = (g.len() - 1) * 2;
    let mut tiefste = (f64::INFINITY, 0.0);
    for k in nutzband(rate, n) {
        let db = g[k].db();
        if db < tiefste.0 {
            tiefste = (db, bin_hz(rate, n, k));
        }
    }
    tiefste
}

/// Das Orakel für eine Einstellung: der analytische Frequenzgang des Isolators mit den Vorgabe-
/// Trennfrequenzen.
fn orakel(rate: u32, eq: Einstellung) -> impl Fn(f64) -> Komplex {
    let g = eq.gains().map(f64::from);
    move |hz| {
        isolator_uebertragung(
            f64::from(rate),
            f64::from(TRENNUNG_1_HZ),
            f64::from(TRENNUNG_2_HZ),
            g,
            hz,
        )
    }
}

/// Das Orakel des neutralen Pfads: der Eingang, bitgleich — Eins in jedem Bin.
fn eins(_hz: f64) -> Komplex {
    Komplex::EINS
}

fn frames_ab(rate: u32) -> usize {
    frames_aus(rate, AB_S)
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Der neutrale Deck-Pfad ist die Quelle
// ═════════════════════════════════════════════════════════════════════════════════════

const DECK_B: &str = "deck_neutral_gegen_quelle_max_fehler";
const DECK_REST: &str = "deck_neutral_gegen_quelle_rest_dbfs";
const SUMME_B: &str = "deck_plus_schnitt_gegen_doppelte_quelle_max_fehler";

fn deck_f(rate: u32) -> super::ergebnis::Ergebnis {
    let aufbau = Aufbau::stereo(rate);
    let mut e = neuer_fall("Nullprobe", "deck_neutral_ist_die_quelle", aufbau);
    let quelle = mix_quelle(rate);
    e.quelle(&quelle.name, &quelle.hash_hex());
    e.ereignis(
        0,
        "Setup: Deck A spielt Q02+Q03, alles neutral (Isolator, Filter, Trim, Fader)",
    );
    let frames = quelle.frames();
    let a = lauf(aufbau, &quelle, &[None], false, vec![], vec![], frames);
    let plan = Blockplan::fest(480);
    kopf(&mut e, &a, &plan, 1);
    pruefe_ehrlichen_lauf(&mut e, &a);

    let ab = frames_ab(rate);
    let (vl, vr) = beide(a.rekorder.kanal(Abgriffstelle::VorKanalfx, 0));
    let (ql, qr) = (quelle.kanal(0), quelle.kanal(1));
    let dl = differenz(&vl[ab..], &ql[ab..]);
    let dr = differenz(&vr[ab..], &qr[ab..]);
    e.pruefe_max(
        DECK_B,
        schlimmer(dl.max_fehler, dr.max_fehler),
        NULL_MAX_FEHLER,
        "",
    );
    e.pruefe_max(
        DECK_REST,
        schlimmer(dl.rms_rest_dbfs, dr.rms_rest_dbfs),
        NULL_RMS_REST_DBFS,
        "dBFS",
    );
    e.protokoll(
        "deck_neutral_gegen_quelle_bitgleich",
        f64::from(u8::from(dl.bitgleich && dr.bitgleich)),
        "",
    );
    // Betrag und Phase des 1003-Hz-Tons von Q03 (links).
    let f = ab..frames;
    let (a_q, p_q) = sinus_fit(&ql[f.clone()], 1003.0, f64::from(rate));
    let (a_d, p_d) = sinus_fit(&vl[f], 1003.0, f64::from(rate));
    e.protokoll(
        "deck_neutral_gain_db_1003hz",
        20.0 * (a_d / a_q).log10(),
        "dB",
    );
    let grad = ((p_d - p_q).to_degrees() + 540.0).rem_euclid(360.0) - 180.0;
    e.protokoll("deck_neutral_phase_grad_1003hz", grad, "°");
    e.hinweis(
        "Kontrolle: Neutral durch den Isolator gerechnet entsteht ein Allpass AP(250 Hz)·AP(2500 Hz): 0,327 größter Fehler, Rest −29,4 dBFS, −26,4° bei 1003 Hz.",
    );
    e
}

#[test]
fn null_deck_neutral_ist_die_quelle() {
    deck_f(RATE_HAUPT).erwarte_bestanden();
}

/// Auf allen drei Geräteraten: Die Allpass-Phase hängt an der Rate, die Bitgleichheit nicht.
#[test]
fn null_alle_raten_deck_neutral_ist_die_quelle() {
    let mut gefallen = Vec::new();
    for rate in super::vertrag::RATEN {
        deck_f(rate).sammle(&mut gefallen);
    }
    melde_gefallene(&gefallen);
}

fn deck_und_schnitt(rate: u32) -> super::ergebnis::Ergebnis {
    let aufbau = Aufbau::stereo(rate);
    let mut e = neuer_fall("Nullprobe", "deck_und_schnitt_dieselbe_quelle", aufbau);
    let quelle = mix_quelle(rate);
    e.quelle(&quelle.name, &quelle.hash_hex());
    e.ereignis(
        0,
        "Setup: Deck A und der Abspielkopf des Schnitts spielen dieselbe Quelle",
    );
    let frames = quelle.frames();
    let a = lauf(aufbau, &quelle, &[None], true, vec![], vec![], frames);
    let plan = Blockplan::fest(480);
    kopf(&mut e, &a, &plan, 1);
    pruefe_ehrlichen_lauf(&mut e, &a);

    let ab = frames_ab(rate);
    // Der Schnitt ist die Quelle; das Deck muss es auch sein, dann ist die Summe genau doppelt
    // so groß — Sample für Sample, ohne Kerbe.
    let (sl, sr) = beide(a.rekorder.summe(Abgriffstelle::SchnittAusgang));
    let (ql, qr) = (quelle.kanal(0), quelle.kanal(1));
    e.pruefe_max(
        "schnitt_ausgang_gegen_quelle_max_fehler",
        schlimmer(
            differenz(&sl[ab..], &ql[ab..]).max_fehler,
            differenz(&sr[ab..], &qr[ab..]).max_fehler,
        ),
        NULL_MAX_FEHLER,
        "",
    );
    let (vl, vr) = beide(a.rekorder.summe(Abgriffstelle::VorMaster));
    let doppelt_l: Vec<f32> = ql.iter().map(|x| x + x).collect();
    let doppelt_r: Vec<f32> = qr.iter().map(|x| x + x).collect();
    let dl = differenz(&vl[ab..], &doppelt_l[ab..]);
    let dr = differenz(&vr[ab..], &doppelt_r[ab..]);
    e.pruefe_max(
        SUMME_B,
        schlimmer(dl.max_fehler, dr.max_fehler),
        NULL_MAX_FEHLER,
        "",
    );
    e.protokoll(
        "deck_plus_schnitt_gegen_doppelte_quelle_bitgleich",
        f64::from(u8::from(dl.bitgleich && dr.bitgleich)),
        "",
    );
    e.protokoll(
        "deck_plus_schnitt_rest_dbfs_befund",
        schlimmer(dl.rms_rest_dbfs, dr.rms_rest_dbfs),
        "dBFS",
    );
    e
}

#[test]
fn null_deck_plus_schnitt_ist_die_doppelte_quelle() {
    deck_und_schnitt(RATE_HAUPT).erwarte_bestanden();
}

/// Kontrolle: Ein Deck, das die Quelle nur um einen Frame verschoben liefert (hier: das Deck
/// bekommt die verzögerte Quelle), macht dieselben Messwerte rot — der Messaufbau kann „falsch“
/// sagen.
#[test]
fn null_gegenprobe_ein_frame_versatz_am_deck_macht_den_test_rot() {
    let rate = RATE_HAUPT;
    let aufbau = Aufbau::stereo(rate);
    let quelle = mix_quelle(rate);
    let verschoben = quelle.verzoegert(1);
    let mut s = Sitzung::neu(aufbau);
    s.schnitt_quelle(&quelle);
    let mut setup = setup_kanaele(&[&verschoben]);
    setup.push(AudioBefehl::SchnittFrames(quelle.frames() as u64));
    setup.push(AudioBefehl::SchnittPlay(true));
    s.befehle_anwenden(setup);
    let plan = Blockplan::fest(480);
    let a = s.lauf(Lauf {
        frames: quelle.frames(),
        aktive_kanaele: 1,
        blockplan: &plan,
        eingriffe: Vec::new(),
    });
    let mut e = neuer_fall("Nullprobe", "gegenprobe_ein_frame_versatz", aufbau);
    kopf(&mut e, &a, &plan, 1);
    let ab = frames_ab(rate);
    let (vl, vr) = beide(a.rekorder.summe(Abgriffstelle::VorMaster));
    let doppelt_l: Vec<f32> = quelle.kanal(0).iter().map(|x| x + x).collect();
    let doppelt_r: Vec<f32> = quelle.kanal(1).iter().map(|x| x + x).collect();
    e.pruefe_max(
        SUMME_B,
        schlimmer(
            differenz(&vl[ab..], &doppelt_l[ab..]).max_fehler,
            differenz(&vr[ab..], &doppelt_r[ab..]).max_fehler,
        ),
        NULL_MAX_FEHLER,
        "",
    );
    e.erwarte_gefallen(&[SUMME_B]);
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Kammfilter — zwei Decks, dieselbe Quelle, nur eines aktiv; Deck + Schnitt; zwei neutrale
// ═════════════════════════════════════════════════════════════════════════════════════

const M_KAMM_SUMME: &str = "summe_gegen_eins_plus_h_max_abweichung";

/// Eine Mono-Summe aus dem neutralen Original (Kanal 0), dazu entweder die EQ-Kopie auf Kanal 1,
/// einen zweiten neutralen Kanal oder den Schnitt. Erwartet wird `Original + Kopie = 1 + H`.
#[derive(Debug, Clone, Copy)]
enum Partner {
    EqKopie(Einstellung),
    ZweitesNeutralesDeck,
    Schnitt,
}

fn kamm(rate: u32, partner: Partner) -> super::ergebnis::Ergebnis {
    let aufbau = Aufbau::stereo(rate);
    let (name, decks, schnitt): (String, Vec<Option<Einstellung>>, bool) = match partner {
        Partner::EqKopie(eq) => (
            format!("original_plus_eq_kopie_{}", eq.name),
            vec![None, Some(eq)],
            false,
        ),
        Partner::ZweitesNeutralesDeck => {
            ("zwei_neutrale_decks".to_string(), vec![None, None], false)
        }
        Partner::Schnitt => ("deck_plus_schnitt".to_string(), vec![None], true),
    };
    let mut e = neuer_fall("PHASE-01", &name, aufbau);
    let quelle = impuls_quelle(rate);
    e.quelle(&quelle.name, &quelle.hash_hex());
    e.ereignis(
        0,
        "Setup: dieselbe Impulsquelle auf beiden Wegen; Mono-Summe am Abgriff vor_master",
    );
    let a = lauf(
        aufbau,
        &quelle,
        &decks,
        schnitt,
        vec![],
        vec![],
        quelle.frames(),
    );
    let plan = Blockplan::fest(480);
    kopf(&mut e, &a, &plan, decks.len().max(1));
    pruefe_ehrlichen_lauf(&mut e, &a);

    // Orakel: `1 + H` mit `H` der Kopie — und Eins für „zweites neutrales Deck“ und „Schnitt“,
    // denn beide sind der Eingang, bitgleich.
    let kopie: Box<dyn Fn(f64) -> Komplex> = match partner {
        Partner::EqKopie(eq) => Box::new(orakel(rate, eq)),
        _ => Box::new(eins),
    };
    let soll = move |hz: f64| Komplex::EINS + kopie(hz);
    let [g_l, g_r] = antwort(&a, Abgriffstelle::VorMaster, 0);
    let (abw_l, bei_l) = groesste_abweichung(rate, &g_l, &soll);
    let (abw_r, _) = groesste_abweichung(rate, &g_r, &soll);
    e.pruefe_max(
        M_KAMM_SUMME,
        schlimmer(abw_l, abw_r),
        2.0 * ANTWORT_TOLERANZ,
        "",
    );
    e.protokoll("summe_groesste_abweichung_bei_hz", bei_l, "Hz");

    // Die benannten Kerben: die tiefste, wie sie gemessen wird, und wie das Orakel sie vorhersagt.
    let (db_ist, hz_ist) = tiefste_kerbe(rate, &g_l);
    let soll_gang: Vec<Komplex> = (0..g_l.len())
        .map(|k| soll(bin_hz(rate, (g_l.len() - 1) * 2, k).max(1.0)))
        .collect();
    let (db_soll, hz_soll) = tiefste_kerbe(rate, &soll_gang);
    e.protokoll("tiefste_kerbe_gemessen_db", db_ist, "dB");
    e.protokoll("tiefste_kerbe_gemessen_hz", hz_ist, "Hz");
    e.protokoll("tiefste_kerbe_erwartet_db", db_soll, "dB");
    e.protokoll("tiefste_kerbe_erwartet_hz", hz_soll, "Hz");
    // Eine Summe zweier gleicher Pfade (2,0 überall) hat keine Kerbe: ihr Minimum ist +6,02 dB.
    if !matches!(partner, Partner::EqKopie(_)) {
        e.pruefe_min("keine_kerbe_tiefster_pegel_db", db_ist, 6.0, "dB");
    }
    e
}

#[test]
fn phase_zwei_neutrale_decks_summieren_ohne_kerbe() {
    kamm(RATE_HAUPT, Partner::ZweitesNeutralesDeck).erwarte_bestanden();
}

#[test]
fn phase_deck_plus_schnitt_summiert_ohne_kerbe() {
    kamm(RATE_HAUPT, Partner::Schnitt).erwarte_bestanden();
}

/// Der Kammfilterfall: zwei Decks, dieselbe Quelle, nur ein Isolator aktiv. Die Summe ist
/// `1 + H` mit dem analytischen `H` — die Kerben sind benannt und vorhergesagt, nicht zufällig.
#[test]
fn phase_original_plus_eq_kopie_hat_nur_die_erwarteten_kerben() {
    let mut gefallen = Vec::new();
    for eq in EINSTELLUNGEN {
        kamm(RATE_HAUPT, Partner::EqKopie(eq)).sammle(&mut gefallen);
    }
    melde_gefallene(&gefallen);
}

/// Kontrolle: Der Lauf wird mit einer *zweiten EQ-Kopie* gestört, die das Orakel nicht kennt: Das
/// Orakel sagt `1 + H1`, im Lauf steht `H2 + H1`.
#[test]
fn phase_gegenprobe_ein_verdeckter_zweiter_filter_macht_den_test_rot() {
    let rate = RATE_HAUPT;
    let aufbau = Aufbau::stereo(rate);
    let quelle = impuls_quelle(rate);
    // Kanal 0 trägt heimlich die Einstellung „Höhen zurück“, dem Orakel nicht gesagt.
    let verdeckt = EINSTELLUNGEN[1];
    let kopie = EINSTELLUNGEN[0];
    let a = lauf(
        aufbau,
        &quelle,
        &[Some(verdeckt), Some(kopie)],
        false,
        vec![],
        vec![],
        quelle.frames(),
    );
    let mut e = neuer_fall("PHASE-01", "gegenprobe_verdeckter_zweiter_filter", aufbau);
    let plan = Blockplan::fest(480);
    kopf(&mut e, &a, &plan, 2);
    let h = orakel(rate, kopie);
    let soll = move |hz: f64| Komplex::EINS + h(hz);
    let [g_l, _] = antwort(&a, Abgriffstelle::VorMaster, 0);
    e.pruefe_max(
        M_KAMM_SUMME,
        groesste_abweichung(rate, &g_l, &soll).0,
        2.0 * ANTWORT_TOLERANZ,
        "",
    );
    e.erwarte_gefallen(&[M_KAMM_SUMME]);
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Die EQ-Kopie am Deck hat den analytischen Frequenzgang; die Freeze-Kopie ist dieselbe
// ═════════════════════════════════════════════════════════════════════════════════════

const M_P_DECK: &str = "deck_antwort_gegen_analytisch_max_abweichung";
const M_P_FREEZE: &str = "deck_antwort_gleich_freeze_kopie_max_fehler";

fn eq_kopie(rate: u32, eq: Einstellung) -> super::ergebnis::Ergebnis {
    let aufbau = Aufbau::stereo(rate);
    let mut e = neuer_fall("PHASE-01", &format!("eq_kopie_{}", eq.name), aufbau);
    let quelle = impuls_quelle(rate);
    e.quelle(&quelle.name, &quelle.hash_hex());
    e.ereignis(
        0,
        &format!("Setup: Kanal 0 neutral, Kanal 1 mit {}", eq.name),
    );
    let a = lauf(
        aufbau,
        &quelle,
        &[None, Some(eq)],
        false,
        vec![],
        vec![],
        quelle.frames(),
    );
    let plan = Blockplan::fest(480);
    kopf(&mut e, &a, &plan, 2);
    pruefe_ehrlichen_lauf(&mut e, &a);

    // 1. Die Kopie hat den analytischen Frequenzgang — links und rechts, Bin für Bin.
    let soll = orakel(rate, eq);
    let [h_l, h_r] = antwort(&a, Abgriffstelle::VorKanalfx, 1);
    let (abw_l, bei) = groesste_abweichung(rate, &h_l, &soll);
    let (abw_r, _) = groesste_abweichung(rate, &h_r, &soll);
    e.pruefe_max(M_P_DECK, schlimmer(abw_l, abw_r), ANTWORT_TOLERANZ, "");
    e.protokoll("deck_antwort_groesste_abweichung_bei_hz", bei, "Hz");

    // 2. Das Original (Kanal 0) ist der Impuls, bitgleich — der neutrale Vertrag.
    let (ol, orr) = beide(a.rekorder.kanal(Abgriffstelle::VorKanalfx, 0));
    let mut soll_l = vec![0.0f32; ol.len()];
    let mut soll_r = vec![0.0f32; ol.len()];
    soll_l[KLICK] = IMPULS[0];
    soll_r[KLICK] = IMPULS[1];
    e.pruefe_wahr(
        "original_ist_der_impuls_bitgleich",
        differenz(&ol, &soll_l).bitgleich && differenz(&orr, &soll_r).bitgleich,
        "Kanal 0 vor dem Insert-Slot gegen die Quelle",
    );

    // 3. Freeze-Kopie: derselbe Baustein im Spurzug. Gleich bis auf die Denormalsäuberung: Der Mixer
    //    räumt die Filterzustände je Block (`Isolator::saeubere`, < 1e-30 wird 0), der Spurzug im
    //    Bounce in seinem eigenen Takt — im ausklingenden Schwanz weichen beide um 1e-30 ab, 300
    //    Dezibel unter der Quelle.
    let freeze = freeze_kopie(&quelle, &eq.kette());
    let (kl, kr) = beide(a.rekorder.kanal(Abgriffstelle::VorKanalfx, 1));
    let df_l = differenz(&kl[KLICK..], &freeze[0][KLICK..]);
    let df_r = differenz(&kr[KLICK..], &freeze[1][KLICK..]);
    e.pruefe_max(
        M_P_FREEZE,
        schlimmer(df_l.max_fehler, df_r.max_fehler),
        1e-12,
        "",
    );
    e.protokoll(
        "deck_antwort_gleich_freeze_kopie_ist_bitgleich",
        f64::from(u8::from(df_l.bitgleich && df_r.bitgleich)),
        "1 = ja",
    );
    // Und die Freeze-Kopie selbst hat den analytischen Gang (kein zweiter Zeuge desselben Fehlers).
    let fz = frequenzgang(&freeze[0][KLICK..KLICK + FENSTER_N], f64::from(IMPULS[0]));
    e.pruefe_max(
        "freeze_antwort_gegen_analytisch_max_abweichung",
        groesste_abweichung(rate, &fz, &soll).0,
        ANTWORT_TOLERANZ,
        "",
    );

    // 4. Betrag und Phase an den Trennstellen und bei 1003 Hz, protokolliert — der Phasengang als
    //    benannter Zustand.
    for hz in [250.0, 1003.0, 2500.0] {
        let k = (hz / (f64::from(rate) / FENSTER_N as f64)).round() as usize;
        let z = h_l[k];
        e.protokoll(&format!("betrag_db_{hz:.0}hz"), z.db(), "dB");
        e.protokoll(&format!("phase_grad_{hz:.0}hz"), z.phase_grad(), "°");
    }
    // 5. Latenz getrennt vom Phasengang: die Gruppenlaufzeit bei sehr tiefen Frequenzen — dort, wo
    //    das untere Band noch durchgeht. Beim Bass-Kill ist sie nicht definiert (nichts geht durch).
    if eq.gains()[0] > 0.0 {
        let n = FENSTER_N;
        let (k1, k2) = (3usize, 5usize);
        let (f1, f2) = (bin_hz(rate, n, k1), bin_hz(rate, n, k2));
        // Dieselbe Rechnung für beide: Phase des Quotienten zweier Bins, in Frames umgerechnet.
        let latenz = |z1: Komplex, z2: Komplex| {
            let q = z2 / z1;
            -q.im.atan2(q.re) / (2.0 * std::f64::consts::PI * (f2 - f1)) * f64::from(rate)
        };
        let messung = latenz(h_l[k1], h_l[k2]);
        let erwartet = latenz(soll(f1), soll(f2));
        e.protokoll("latenz_frames_bei_9_bis_15_hz_gemessen", messung, "Frames");
        e.protokoll("latenz_frames_bei_9_bis_15_hz_erwartet", erwartet, "Frames");
        e.protokoll(
            "latenz_frames_analytisch_bei_5_hz",
            gruppenlaufzeit_frames(f64::from(rate), &soll, 5.0, 1.0),
            "Frames",
        );
        e.pruefe_max(
            "latenz_gemessen_gegen_erwartet_frames",
            (messung - erwartet).abs(),
            1.0,
            "Frames",
        );
    } else {
        e.hinweis("Bass-Kill: bei tiefen Frequenzen geht nichts durch, die Latenz ist dort nicht definiert");
    }
    e
}

#[test]
fn phase_eq_kopie_hat_den_analytischen_frequenzgang() {
    let mut gefallen = Vec::new();
    for eq in EINSTELLUNGEN {
        eq_kopie(RATE_HAUPT, eq).sammle(&mut gefallen);
    }
    melde_gefallene(&gefallen);
}

/// Die Phase hängt an der Rate: bei 44,1 und 96 kHz gilt dasselbe Orakel (die Vorverzerrung
/// `tan(π·f/fs)` rechnet die Rate mit).
#[test]
fn phase_alle_raten_eq_kopie_hat_den_analytischen_frequenzgang() {
    let mut gefallen = Vec::new();
    for rate in [44_100u32, 96_000] {
        eq_kopie(rate, EINSTELLUNGEN[0]).sammle(&mut gefallen);
    }
    melde_gefallene(&gefallen);
}

/// Kontrolle: Ein Orakel mit falschen Trennfrequenzen (nicht 250/2500, sondern 300/2500) muss
/// die Messung als falsch erkennen — der Frequenzgang-Vergleich ist scharf genug für 50 Hz.
#[test]
fn phase_gegenprobe_falsche_trennfrequenz_im_orakel_macht_den_test_rot() {
    let rate = RATE_HAUPT;
    let aufbau = Aufbau::stereo(rate);
    let eq = EINSTELLUNGEN[0];
    let quelle = impuls_quelle(rate);
    let a = lauf(
        aufbau,
        &quelle,
        &[None, Some(eq)],
        false,
        vec![],
        vec![],
        quelle.frames(),
    );
    let mut e = neuer_fall("PHASE-01", "gegenprobe_falsche_trennfrequenz", aufbau);
    let plan = Blockplan::fest(480);
    kopf(&mut e, &a, &plan, 2);
    let g = eq.gains().map(f64::from);
    let falsch = move |hz: f64| isolator_uebertragung(f64::from(rate), 300.0, 2500.0, g, hz);
    let [h_l, _] = antwort(&a, Abgriffstelle::VorKanalfx, 1);
    e.pruefe_max(
        M_P_DECK,
        groesste_abweichung(rate, &h_l, &falsch).0,
        ANTWORT_TOLERANZ,
        "",
    );
    e.erwarte_gefallen(&[M_P_DECK]);
}

// ── Die Sinus-Probe bei 250 und 2500 Hz ─────────────────────────────────────────────

/// Sinus um 250 und 2500 Hz. Zwei Decks mit demselben Ton, Kanal 1 mit EQ-Kopie: Betrag und Phase
/// der Kopie gegen das Orakel, die Mono-Summe gegen `|1 + H|`.
fn sinus_probe(rate: u32, hz: f64, eq: Einstellung) -> super::ergebnis::Ergebnis {
    let aufbau = Aufbau::stereo(rate);
    let mut e = neuer_fall("PHASE-01", &format!("sinus_{hz:.0}hz_{}", eq.name), aufbau);
    let frames = frames_aus(rate, 0.8);
    let quelle = q04_ton(rate, frames, hz, -18.0);
    e.quelle(&quelle.name, &quelle.hash_hex());
    let a = lauf(
        aufbau,
        &quelle,
        &[None, Some(eq)],
        false,
        vec![],
        vec![],
        frames,
    );
    let plan = Blockplan::fest(480);
    kopf(&mut e, &a, &plan, 2);
    pruefe_ehrlichen_lauf(&mut e, &a);

    let f = frames_aus(rate, 0.4)..frames;
    let fs = f64::from(rate);
    let q = quelle.kanal(0);
    let (a_q, p_q) = sinus_fit(&q[f.clone()], hz, fs);
    let kopie = seite(a.rekorder.kanal(Abgriffstelle::VorKanalfx, 1), 0);
    let original = seite(a.rekorder.kanal(Abgriffstelle::VorKanalfx, 0), 0);
    let summe = seite(a.rekorder.summe(Abgriffstelle::VorMaster), 0);
    let (a_k, p_k) = sinus_fit(&kopie[f.clone()], hz, fs);
    let (a_o, p_o) = sinus_fit(&original[f.clone()], hz, fs);
    let (a_s, p_s) = sinus_fit(&summe[f], hz, fs);

    let h = orakel(rate, eq)(hz);
    // Der Winkelunterschied `p − q` in Grad, auf −180…+180 gefaltet.
    let grad = |p: f64, q: f64| winkel_falten((p - q).to_degrees());
    // Das Original ist der Ton: Betrag eins, Phase null (bitgleich — hier als Betrag/Phase belegt).
    e.pruefe_max(
        "original_gain_abweichung_db",
        (20.0 * (a_o / a_q).log10()).abs(),
        0.001,
        "dB",
    );
    e.pruefe_max(
        "original_phase_abweichung_grad",
        grad(p_o, p_q).abs(),
        0.01,
        "°",
    );
    // Die Kopie: Betrag und Phase des Orakels.
    e.pruefe_max(
        "kopie_gain_abweichung_gegen_orakel_db",
        (20.0 * (a_k / a_q).log10() - h.db()).abs(),
        0.02,
        "dB",
    );
    e.pruefe_max(
        "kopie_phase_abweichung_gegen_orakel_grad",
        winkel_falten(grad(p_k, p_q) - h.phase_grad()).abs(),
        0.3,
        "°",
    );
    // Die Mono-Summe: Betrag gegen `|1 + H|`.
    let erwartet = (Komplex::EINS + h).betrag() * a_q;
    e.pruefe_max(
        "mono_summe_amplitude_abweichung_gegen_eins_plus_h",
        (a_s - erwartet).abs() / a_q,
        2e-3,
        "",
    );
    e.protokoll("kopie_gain_db", 20.0 * (a_k / a_q).log10(), "dB");
    e.protokoll("kopie_phase_grad", grad(p_k, p_q), "°");
    e.protokoll(
        "mono_summe_gain_db_gegen_einem_kanal",
        20.0 * (a_s / a_q).log10(),
        "dB",
    );
    e.protokoll("mono_summe_phase_grad", grad(p_s, p_q), "°");
    e
}

/// Faltet einen Winkel in Grad auf −180…+180.
fn winkel_falten(grad: f64) -> f64 {
    (grad + 540.0).rem_euclid(360.0) - 180.0
}

#[test]
fn phase_sinus_250_und_2500_hz_gegen_das_orakel() {
    let mut gefallen = Vec::new();
    for hz in [250.0, 2500.0] {
        for eq in EINSTELLUNGEN {
            sinus_probe(RATE_HAUPT, hz, eq).sammle(&mut gefallen);
        }
    }
    melde_gefallene(&gefallen);
}

// ── Die Pitch-Kopie: Key-Lock bei Tempo 1,0 ─────────────────────────────────────────

/// Wie viele Frames vor dem Trackende der Zeitdehner nichts mehr liefert. Das Innenfenster der
/// Messung endet davor.
const KEYLOCK_ENDE_FRAMES: usize = 2_048;

/// Der erste Frame in `von..bis`, auf dem sich Kopie und Original um mehr als `schwelle` unterscheiden.
fn erste_abweichung(
    kopie: &[f32],
    orig: &[f32],
    von: usize,
    bis: usize,
    schwelle: f32,
) -> Option<usize> {
    (von..bis.min(kopie.len()).min(orig.len())).find(|&n| (kopie[n] - orig[n]).abs() > schwelle)
}

/// Der letzte Frame in `von..bis`, auf dem sie sich um mehr als `schwelle` unterscheiden.
fn letzte_abweichung(
    kopie: &[f32],
    orig: &[f32],
    von: usize,
    bis: usize,
    schwelle: f32,
) -> Option<usize> {
    (von..bis.min(kopie.len()).min(orig.len()))
        .rev()
        .find(|&n| (kopie[n] - orig[n]).abs() > schwelle)
}

/// Der gemeinsame Teil der beiden Pitch-Kopie-Fälle: Original (Kanal 0) gegen die Kopie mit
/// Key-Lock (Kanal 1), links, am Abgriff `vor_kanalfx`.
///
/// Was Key-Lock bei Tempo 1,0 tut: Im Inneren des Tracks ist die Kopie dem Original gleich. Zwei
/// Ränder sind benannt, nicht geheilt: Der Anfang blendet über die ersten 512 Frames ein (die
/// Fensterfunktion des Dehners, kein Gegenstück im Original), und das Ende fehlt um den Vorlauf des
/// Dehners (1536 Frames, 32 ms bei 48 kHz) — er hat dort keinen Eingang mehr, um seinen letzten Block zu
/// bauen.
fn keylock_vergleich(
    e: &mut super::ergebnis::Ergebnis,
    rate: u32,
    orig: &[f32],
    kopie: &[f32],
    frames: usize,
    periodisch: bool,
) -> Range<usize> {
    let innen = frames_aus(rate, 0.5)..frames - KEYLOCK_ENDE_FRAMES;
    let d = differenz(&kopie[innen.clone()], &orig[innen.clone()]);
    if !periodisch {
        let versatz = versatz_erkennen(&kopie[innen.clone()], &orig[innen.clone()], 1_024);
        let latenz = versatz.map_or(f64::NAN, |(v, _)| v as f64);
        e.protokoll("keylock_innen_latenz_frames_erkannt", latenz, "Frames");
        e.pruefe_gleich("keylock_latenz_ist_null_frames", latenz, 0.0, "Frames");
    }
    e.protokoll("keylock_innen_rest_max_fehler", d.max_fehler, "");
    e.protokoll("keylock_innen_rest_dbfs", d.rms_rest_dbfs, "dBFS");
    e.protokoll(
        "keylock_innen_bitgleich",
        f64::from(u8::from(d.bitgleich)),
        "1 = ja",
    );
    // Die Ränder.
    let anfang_bis = letzte_abweichung(kopie, orig, 0, innen.start, 1e-6).map_or(0, |n| n + 1);
    let ende_ab = erste_abweichung(kopie, orig, innen.start, frames, 1e-6);
    e.protokoll(
        "keylock_anfang_weicht_ab_bis_frame",
        anfang_bis as f64,
        "Frame",
    );
    e.protokoll(
        "keylock_ende_weicht_ab_ab_frame",
        ende_ab.map_or(f64::NAN, |n| n as f64),
        "Frame",
    );
    e.protokoll(
        "keylock_ende_fehlt_frames_vor_dem_trackende",
        ende_ab.map_or(0.0, |n| (frames - n) as f64),
        "Frames",
    );
    // Der Vertrag im Inneren: gleich bis auf Rundung (kein Versatz: oben bzw. an der Phase).
    e.pruefe_max("keylock_innen_rest_max_fehler_gate", d.max_fehler, 1e-6, "");
    e.pruefe_max(
        "keylock_anfang_weicht_nicht_laenger_ab_als_ein_fenster_frames",
        anfang_bis as f64,
        1_024.0,
        "Frames",
    );
    e.pruefe_max(
        "keylock_ende_fehlt_nicht_mehr_als_der_vorlauf_frames",
        ende_ab.map_or(0.0, |n| (frames - n) as f64),
        1_536.0 + 16.0,
        "Frames",
    );
    innen
}

/// „Original parallel zu Pitch-Kopie“ an der Klick-Quelle (Q02 plus leiser Mehrton): das Deck mit
/// Key-Lock bei Tempo 1,0 gegen dasselbe Deck ohne. Details und Ränder in [`keylock_vergleich`].
fn pitch_kopie(rate: u32) -> super::ergebnis::Ergebnis {
    let aufbau = Aufbau::stereo(rate);
    let mut e = neuer_fall("PHASE-01", "pitch_kopie_keylock_tempo_1", aufbau);
    let frames = frames_aus(rate, 1.3);
    let quelle = mix_quelle(rate);
    e.quelle(&quelle.name, &quelle.hash_hex());
    let a = lauf(
        aufbau,
        &quelle,
        &[None, None],
        false,
        vec![AudioBefehl::DeckKeylock(deck(1), true)],
        vec![],
        frames,
    );
    let plan = Blockplan::fest(480);
    kopf(&mut e, &a, &plan, 2);
    pruefe_ehrlichen_lauf(&mut e, &a);

    let orig = seite(a.rekorder.kanal(Abgriffstelle::VorKanalfx, 0), 0);
    let kopie = seite(a.rekorder.kanal(Abgriffstelle::VorKanalfx, 1), 0);
    let _ = keylock_vergleich(&mut e, rate, &orig, &kopie, frames, false);
    e
}

/// Dasselbe an einem stationären Ton (1000 Hz, −20 dBFS), dazu Verstärkung und Phase der Kopie
/// im Innenfenster: Beide sind Null, wo die Kopie dem Original gleich ist.
fn pitch_kopie_ton(rate: u32) -> super::ergebnis::Ergebnis {
    let aufbau = Aufbau::stereo(rate);
    let mut e = neuer_fall("PHASE-01", "pitch_kopie_keylock_tempo_1_ton", aufbau);
    let hz = 1000.0;
    let frames = frames_aus(rate, 1.3);
    let quelle = q04_ton(rate, frames, hz, -20.0);
    e.quelle(&quelle.name, &quelle.hash_hex());
    let a = lauf(
        aufbau,
        &quelle,
        &[None, None],
        false,
        vec![AudioBefehl::DeckKeylock(deck(1), true)],
        vec![],
        frames,
    );
    let plan = Blockplan::fest(480);
    kopf(&mut e, &a, &plan, 2);
    pruefe_ehrlichen_lauf(&mut e, &a);

    let fs = f64::from(rate);
    let orig = seite(a.rekorder.kanal(Abgriffstelle::VorKanalfx, 0), 0);
    let kopie = seite(a.rekorder.kanal(Abgriffstelle::VorKanalfx, 1), 0);
    let innen = keylock_vergleich(&mut e, rate, &orig, &kopie, frames, true);
    let (a_o, p_o) = sinus_fit(&orig[innen.clone()], hz, fs);
    let (a_k, p_k) = sinus_fit(&kopie[innen], hz, fs);
    let gain_db = 20.0 * (a_k / a_o).log10();
    // `sin(w·n + p)`: Eine Verzögerung um `d` Frames dreht die Phase um `−w·d`.
    let phase_grad = winkel_falten((p_k - p_o).to_degrees());
    let versatz_frames = -phase_grad / 360.0 * fs / hz;
    e.protokoll("keylock_ton_gain_db", gain_db, "dB");
    e.protokoll("keylock_ton_phase_grad", phase_grad, "°");
    e.protokoll("keylock_ton_versatz_frames", versatz_frames, "Frames");
    e.pruefe_max("keylock_ton_gain_abweichung_db", gain_db.abs(), 1e-3, "dB");
    e.pruefe_max(
        "keylock_ton_phase_abweichung_grad",
        phase_grad.abs(),
        0.01,
        "°",
    );
    e.pruefe_max(
        "keylock_ton_versatz_betrag_frames",
        versatz_frames.abs(),
        0.001,
        "Frames",
    );
    e
}

#[test]
fn phase_pitch_kopie_keylock_tempo_1_am_dauerton_ist_benannt() {
    pitch_kopie_ton(RATE_HAUPT).erwarte_bestanden();
}

#[test]
fn phase_pitch_kopie_keylock_tempo_1_ist_benannt() {
    pitch_kopie(RATE_HAUPT).erwarte_bestanden();
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Umschalten neutral ↔ aktiv ohne Sprung
// ═════════════════════════════════════════════════════════════════════════════════════

/// Die Einstellung für den Wechsel: Bass-Kill, Mitte angehoben, Höhen zurück — alle drei Bänder
/// zugleich, damit der Wechsel möglichst viel Phasen- und Betragsunterschied trägt.
const WECHSEL: Einstellung = Einstellung {
    name: "kill_mitte_hoehen",
    knoepfe: [0.0, 0.75, 0.4],
};

/// Wann der Wechsel nach „aktiv“ und zurück nach „neutral“ liegt.
const WECHSEL_AN_S: f64 = 0.5;
const WECHSEL_AUS_S: f64 = 1.0;

fn wechsel_quelle(rate: u32, frames: usize) -> Fixture {
    q04_ton(rate, frames, 997.0, -20.0).plus(&q04_ton(rate, frames, 3001.0, -20.0), "997 + 3001 Hz")
}

/// Ein Lauf mit dem Wechsel auf den Frames `wechsel = (an, aus)`; `aktiv_von_anfang` stellt die
/// Einstellung schon im Setup (der Referenzlauf „aktiv“); ohne beides ist es der Referenzlauf
/// „neutral“.
fn wechsel_lauf(
    rate: u32,
    frames: usize,
    wechsel: Option<(usize, usize)>,
    aktiv_von_anfang: bool,
) -> Aufnahme {
    let aufbau = Aufbau::stereo(rate);
    let quelle = wechsel_quelle(rate, frames);
    let zusatz = if aktiv_von_anfang {
        WECHSEL.befehle(0)
    } else {
        Vec::new()
    };
    let eingriffe = if let Some((an, aus)) = wechsel {
        let neutral: Vec<AudioBefehl> = [Band::Tief, Band::Mitte, Band::Hoch]
            .into_iter()
            .map(|b| AudioBefehl::DeckEqGain(deck(0), b, 1.0))
            .collect();
        vec![
            Eingriff::neu(
                an,
                "EQ auf Kill/Mitte/Höhen (neutral → aktiv)",
                WECHSEL.befehle(0),
            ),
            Eingriff::neu(aus, "EQ zurück auf 1,0 (aktiv → neutral)", neutral),
        ]
    } else {
        Vec::new()
    };
    lauf(aufbau, &quelle, &[None], false, zusatz, eingriffe, frames)
}

/// Warum der Wechsel nicht auf einem festen Frame liegt: Der Sprung eines harten Umschaltens ist
/// der Unterschied der beiden Zustände auf dem Wechselframe, und der kann an einem Nulldurchgang der
/// Quelle klein sein. Auf dem schlimmsten Frame sieht er beide, und die Kontrolle splicet auf
/// demselben Frame.
fn schlimmster_wechselframe(rate: u32, nominal_s: f64, davor: &[f32], danach: &[f32]) -> usize {
    let von = frames_aus(rate, nominal_s);
    (von..von + 48)
        .max_by(|&m, &n| {
            (danach[m] - davor[m - 1])
                .abs()
                .total_cmp(&(danach[n] - davor[n - 1]).abs())
        })
        .unwrap_or(von)
}

/// Das Fenster um einen Wechsel: 10 ms davor bis 200 ms danach — die Blende (10 ms), die Rampen der
/// Bänder (12 ms) und das Ausklingen des Filters sind darin.
fn wechsel_fenster(rate: u32, wechsel_s: f64) -> Range<usize> {
    frames_aus(rate, wechsel_s - 0.01)..frames_aus(rate, wechsel_s + 0.2)
}

const M_W_AN: &str = "schritt_beim_umschalten_neutral_zu_aktiv_gegen_grenze";
const M_W_AUS: &str = "schritt_beim_umschalten_aktiv_zu_neutral_gegen_grenze";

/// Das Gate: Der größte Schritt im Wechselfenster liegt unter dem, den die beiden Zustände für sich
/// erzeugen (mal 1,25, dazu eine kleine absolute Reserve) — die Überblendung zweier stetiger Signale
/// ist stetig. Dieselbe Form wie beim Moduswechsel der Ausgangsstufe.
fn schritt_grenze(a: f64, b: f64) -> f64 {
    1.25 * a.max(b) + 0.005
}

fn wechsel_fall(rate: u32, stoerung: WechselStoerung) -> super::ergebnis::Ergebnis {
    let aufbau = Aufbau::stereo(rate);
    let mut e = neuer_fall(
        "Blockprobe",
        &format!("umschalten_neutral_aktiv_{stoerung:?}"),
        aufbau,
    );
    let frames = frames_aus(rate, 1.5);
    let q = wechsel_quelle(rate, frames);
    e.quelle(&q.name, &q.hash_hex());
    // Erst die beiden Referenzläufe, dann die Wechselframes aus ihnen, dann der Prüflauf.
    let neutral = wechsel_lauf(rate, frames, None, false);
    let aktiv = wechsel_lauf(rate, frames, None, true);
    let tap = |a: &Aufnahme| seite(a.rekorder.kanal(Abgriffstelle::VorKanalfx, 0), 0);
    let (x_neutral, x_aktiv) = (tap(&neutral), tap(&aktiv));
    let an = schlimmster_wechselframe(rate, WECHSEL_AN_S, &x_neutral, &x_aktiv);
    let aus = schlimmster_wechselframe(rate, WECHSEL_AUS_S, &x_aktiv, &x_neutral);
    e.protokoll("wechselframe_neutral_zu_aktiv", an as f64, "Frame");
    e.protokoll("wechselframe_aktiv_zu_neutral", aus as f64, "Frame");
    let mit = wechsel_lauf(rate, frames, Some((an, aus)), false);
    let plan = Blockplan::fest(480);
    kopf(&mut e, &mit, &plan, 1);
    pruefe_ehrlichen_lauf(&mut e, &mit);
    let mut x_mit = tap(&mit);
    let wan = wechsel_fenster(rate, WECHSEL_AN_S);
    let waus = wechsel_fenster(rate, WECHSEL_AUS_S);

    match stoerung {
        WechselStoerung::Keine => {}
        // Ein Gleichanteil, der auf dem Wechselframe einsetzt: ein Sprung, den kein Zustand hat.
        // 0,25 und nicht 0,1: Beide Töne stehen bei 0,5 s im fallenden Nulldurchgang, die
        // natürliche Flanke dort ist −0,052 — ein Gleichanteil von 0,1 ergäbe netto +0,048, unter der
        // Grenze von 0,071.
        WechselStoerung::SprungAufDemWechselframe => {
            e.ereignis(
                an,
                "Störung: +0,25 Gleichanteil ab hier, dem Orakel verborgen",
            );
            for x in &mut x_mit[an..] {
                *x += 0.25;
            }
        }
        // Hartes Umschalten, aus den beiden Referenzläufen zusammengesetzt, auf denselben (schlimmsten)
        // Frames wie der Prüflauf: so sähe ein Bypass aus, der den Isolator ohne Blende zuschaltet —
        // das ist der Fehler, gegen den die Blende gebaut ist.
        WechselStoerung::HartesUmschalten => {
            e.ereignis(
                an,
                "Störung: hartes Umschalten statt Blende (aus den Referenzläufen)",
            );
            e.ereignis(
                aus,
                "Störung: hartes Umschalten zurück (aus den Referenzläufen)",
            );
            for n in 0..x_mit.len() {
                x_mit[n] = if (an..aus).contains(&n) {
                    x_aktiv[n]
                } else {
                    x_neutral[n]
                };
            }
        }
    }

    for (name, w) in [(M_W_AN, &wan), (M_W_AUS, &waus)] {
        let ist = groesster_schritt(&x_mit, w.start, w.end);
        let grenze = schritt_grenze(
            groesster_schritt(&x_neutral, w.start, w.end),
            groesster_schritt(&x_aktiv, w.start, w.end),
        );
        e.pruefe_max(name, ist, grenze, "");
        e.protokoll(&format!("{name}_ist"), ist, "");
        e.protokoll(&format!("{name}_grenze"), grenze, "");
    }
    // Die Zustände selbst: Vor dem Wechsel ist der Ausgang die Quelle, bitgleich; nach dem Wechsel
    // zurück ebenfalls (die Blende ist unten, der Eingang geht wieder bitgleich durch).
    if stoerung == WechselStoerung::Keine {
        let vor = ..an;
        e.pruefe_wahr(
            "vor_dem_wechsel_ist_der_ausgang_die_quelle_bitgleich",
            differenz(&x_mit[vor], &x_neutral[vor]).bitgleich,
            "neutraler Zustand = Bypass",
        );
        let nach = frames_aus(rate, WECHSEL_AUS_S + 0.4)..frames;
        e.pruefe_wahr(
            "nach_dem_zurueck_ist_der_ausgang_wieder_die_quelle_bitgleich",
            differenz(&x_mit[nach.clone()], &x_neutral[nach]).bitgleich,
            "die Blende ist unten, kein Rest des Isolators",
        );
        // Der aktive Zustand klingt anders — sonst maß der Wechsel nichts.
        let mitte = frames_aus(rate, 0.8)..frames_aus(rate, 0.95);
        e.pruefe_min(
            "aktiver_zustand_weicht_von_der_quelle_ab_rms_dbfs",
            rms_dbfs(
                &x_mit[mitte.clone()]
                    .iter()
                    .zip(&x_neutral[mitte])
                    .map(|(a, b)| a - b)
                    .collect::<Vec<f32>>(),
            ),
            -40.0,
            "dBFS",
        );
    }
    e
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum WechselStoerung {
    Keine,
    SprungAufDemWechselframe,
    HartesUmschalten,
}

#[test]
fn blockgroesse_umschalten_neutral_aktiv_klickt_nicht() {
    wechsel_fall(RATE_HAUPT, WechselStoerung::Keine).erwarte_bestanden();
}

/// Kontrolle 1: Ein Gleichanteil, der auf dem Wechselframe einsetzt, schlägt am Schritt an.
#[test]
fn blockgroesse_gegenprobe_ein_sprung_macht_den_test_rot() {
    wechsel_fall(RATE_HAUPT, WechselStoerung::SprungAufDemWechselframe).erwarte_gefallen(&[M_W_AN]);
}

/// Kontrolle 2: Ein hartes Umschalten zwischen den beiden Referenzzuständen — so sähe der
/// Bypass ohne Blende aus — schlägt an beiden Wechseln an. Es ist dasselbe Signal, nur ohne die
/// Überblendung: Der Messer kann also genau den Fehler sehen, gegen den die Blende gebaut ist.
#[test]
fn blockgroesse_gegenprobe_hartes_umschalten_macht_den_test_rot() {
    wechsel_fall(RATE_HAUPT, WechselStoerung::HartesUmschalten)
        .erwarte_gefallen(&[M_W_AN, M_W_AUS]);
}

// ═════════════════════════════════════════════════════════════════════════════════════
//
// Die Blende des Decks kreuzt Eingang `x` und Weiche `y = H·x`: `(1 − b)·x + b·y`. Ist die Weiche ein
// Allpass mit der Phase φ gegen den Eingang, hat die Mischung den Betrag `|(1 − b) + b·H|`; bei `b = ½`
// ist er `|cos(φ/2)|` — bei 250 Hz (164°) 0,14, also −17 dB.

/// Der Hoch-Faktor, mit dem der Wechsel „fast neutral“ wird: Die Weiche ist ein Allpass, dessen Betrag
/// um höchstens 0,001 dB von 1 abweicht (der Faktor greift erst über 2,5 kHz), und die Blende läuft
/// trotzdem — `g == 1.0` ist exakt, 0,9999 ist es nicht.
const FAST_NEUTRAL: f32 = 0.9999;

/// Wo der Wechsel liegt.
const RMS_WECHSEL_S: f64 = 0.4;

/// Die kleinste lokale RMS in `x[an ..= bis]` gegen die RMS davor, in dB — mit einem gleitenden Fenster
/// von `w` Frames (eine Periode des Tons: ganze Perioden lassen die RMS eines reinen Tons konstant).
fn kleinste_lokale_rms(x: &[f32], an: usize, bis: usize, w: usize) -> (f64, usize, usize) {
    let quadrat = |n: usize| f64::from(x[n]) * f64::from(x[n]);
    // Die RMS davor: die letzte volle Periode vor dem Wechsel (dort ist der Ausgang die Quelle).
    let davor = ((an - w)..an).map(quadrat).sum::<f64>() / w as f64;
    let mut summe: f64 = ((an + 1 - w)..=an).map(quadrat).sum();
    let mut kleinste = (f64::INFINITY, 0usize);
    let mut unter_3_db = 0usize;
    for n in an + 1..=bis {
        summe += quadrat(n) - quadrat(n - w);
        let db = 10.0 * (summe.max(0.0) / w as f64 / davor).log10();
        if db < kleinste.0 {
            kleinste = (db, n - an);
        }
        if db < -3.0 {
            unter_3_db += 1;
        }
    }
    (kleinste.0, kleinste.1, unter_3_db)
}

/// Der kleinste Betrag der Mischung `(1 − b)·1 + b·H` über alle `b` in `[0, 1]`, in dB — die
/// Modellrechnung. Bei `|H| = 1` ist es `20·log10 |cos(φ/2)|` an der Stelle `b = ½`.
fn kleinster_mischbetrag_db(h: Komplex) -> f64 {
    (0..=1000)
        .map(|i| {
            let b = f64::from(i) / 1000.0;
            (Komplex::EINS * (1.0 - b) + h * b).db()
        })
        .fold(f64::INFINITY, f64::min)
}

/// Ein Ton von −6 dBFS über den Callback, der Wechsel von Bypass auf „fast neutral“ auf Frame
/// `RMS_WECHSEL_S`; die kleinste lokale RMS des Abgriffs vor dem Kanalfx, links, danach.
fn rms_beim_bypass_wechsel(rate: u32, hz: f64) -> (f64, usize, usize) {
    let aufbau = Aufbau::stereo(rate);
    let frames = frames_aus(rate, 1.2);
    let quelle = q04_ton(rate, frames, hz, -6.0);
    let an = frames_aus(rate, RMS_WECHSEL_S);
    let eingriffe = vec![Eingriff::neu(
        an,
        "EQ: Hoch auf 0,9999 (Bypass → Weiche, fast neutral)",
        vec![AudioBefehl::DeckEqGain(deck(0), Band::Hoch, FAST_NEUTRAL)],
    )];
    let a = lauf(aufbau, &quelle, &[None], false, vec![], eingriffe, frames);
    let x = seite(a.rekorder.kanal(Abgriffstelle::VorKanalfx, 0), 0);
    let w = (f64::from(rate) / hz).round() as usize;
    // 0,25 s nach dem Wechsel: Die Blende (τ 10 ms) und die Rampe des Bandes sind lange unten.
    kleinste_lokale_rms(&x, an, an + frames_aus(rate, 0.25), w)
}

/// Die RMS-Hüllkurve beim Bypass-Wechsel, am echten Weg: bei 250, 997 und 3001 Hz. Gemessen wird der
/// kleinste Pegel der lokalen RMS gegen die davor; das Modell steht daneben. Der Test hält die Tiefe —
/// der Einbruch ist nie tiefer als das Modell (mit einem dB Luft) und nie ein Anstieg — und auch die
/// Dauer.
#[test]
fn blockgroesse_rms_huellkurve_beim_bypass_wechsel_am_echten_weg() {
    for hz in [250.0, 997.0, 3001.0] {
        let (gemessen, nach, unter) = rms_beim_bypass_wechsel(RATE_HAUPT, hz);
        let h = isolator_uebertragung(
            f64::from(RATE_HAUPT),
            f64::from(TRENNUNG_1_HZ),
            f64::from(TRENNUNG_2_HZ),
            [1.0, 1.0, f64::from(FAST_NEUTRAL)],
            hz,
        );
        let modell = kleinster_mischbetrag_db(h);
        println!(
            "MESSUNG RMS-Hüllkurve beim Bypass-Wechsel, {hz} Hz: kleinste lokale RMS {gemessen:.2} dB \
             (Frame +{nach} nach dem Wechsel), {unter} Frames mehr als 3 dB darunter; \
             Modell {modell:.2} dB (Phase der Weiche {:.1}°)",
            h.phase_grad()
        );
        assert!(
            gemessen >= modell - 1.0,
            "{hz} Hz: gemessen {gemessen:.2} dB liegt unter dem Modell {modell:.2} dB — dann stimmt das Modell nicht"
        );
        assert!(gemessen < 0.5, "{hz} Hz: die RMS stieg um {gemessen:.2} dB");
        // Die Dauer: höchstens die Modelldauer plus ein RMS-Fenster.
        let (dauer_modell, grenze) = dauergrenze(RATE_HAUPT, hz, h);
        println!(
            "MESSUNG Dauer des Bypass-Einbruchs, {hz} Hz: {unter} Frames unter −3 dB; Modelldauer {dauer_modell} \
             Frames, Grenze {grenze} Frames (Modelldauer + w)"
        );
        assert!(
            unter <= grenze,
            "{hz} Hz: {unter} Frames unter −3 dB, mehr als die Modelldauer {dauer_modell} plus ein Fenster ({grenze})"
        );
    }
}

/// Die Zeitkonstante der Blende des Isolators im Modell. Eine Kopie der Produktkonstante, mit Absicht:
/// Das Modell sagt, was die Blende tun soll; ändert jemand die Konstante im Produkt, wird der Dauertest
/// rot, statt still mitzuwandern.
const TAU_BLENDE_MODELL_MS: f64 = 10.0;

/// Die Modelldauer des Einbruchs unter −3 dB: die Zahl der Frames `j ≥ 0` ab dem Wechselframe, in denen `|1 − b_j +
/// b_j·H| < −3 dB` mit `b_j = 1 − (1 − k)^(j+1)` und `k = 1 − e^(−1/(τ·fs))` — die Blende als One-Pole wie `Glaetter`
/// (`dsp/gain.rs`), die Mischung wie `kanalblock.rs` (`roh + (iso − roh)·b`), der Isolator warm (`iso = H·x`).
/// Gerechnet in `f64`, aus den Formeln, nicht aus dem Produktcode. Die Bandrampe trägt nichts bei: 1,0 → 0,9999 liegt
/// in der Einrastschwelle des Glätters, der Faktor steht im ersten Frame.
fn modelldauer_unter_3_db(rate: u32, tau_ms: f64, h: Komplex) -> usize {
    let k = 1.0 - (-1.0 / (tau_ms / 1000.0 * f64::from(rate))).exp();
    let mut rest = 1.0f64;
    let mut n = 0usize;
    for _ in 0..frames_aus(rate, 1.0) {
        rest *= 1.0 - k;
        let b = 1.0 - rest;
        if (Komplex::EINS * (1.0 - b) + h * b).db() < -3.0 {
            n += 1;
        }
    }
    n
}

/// Modelldauer (τ = 10 ms) und Gate (Modelldauer + ein RMS-Fenster `w = round(fs/f)`) für einen Ton.
fn dauergrenze(rate: u32, hz: f64, h: Komplex) -> (usize, usize) {
    let dauer = modelldauer_unter_3_db(rate, TAU_BLENDE_MODELL_MS, h);
    let w = (f64::from(rate) / hz).round() as usize;
    (dauer, dauer + w)
}

/// Die drei Läufe eines Bypass-Wechsels, links am Abgriff vor dem Kanalfx: mit dem Wechsel auf `an` (wie in
/// [`rms_beim_bypass_wechsel`]), ohne Wechsel (neutral: die Quelle, bitgleich) und „fast neutral“ von Anfang an
/// (die Weiche: Blende auf 1, Isolator warm). Zurück: `(mit, neutral, weiche, an)`.
fn bypass_drei_laeufe(rate: u32, hz: f64) -> (Vec<f32>, Vec<f32>, Vec<f32>, usize) {
    let aufbau = Aufbau::stereo(rate);
    let frames = frames_aus(rate, 1.2);
    let quelle = q04_ton(rate, frames, hz, -6.0);
    let an = frames_aus(rate, RMS_WECHSEL_S);
    let fast_neutral = || AudioBefehl::DeckEqGain(deck(0), Band::Hoch, FAST_NEUTRAL);
    let tap = |a: &Aufnahme| seite(a.rekorder.kanal(Abgriffstelle::VorKanalfx, 0), 0);
    let mit = lauf(
        aufbau,
        &quelle,
        &[None],
        false,
        vec![],
        vec![Eingriff::neu(
            an,
            "EQ: Hoch auf 0,9999",
            vec![fast_neutral()],
        )],
        frames,
    );
    let neutral = lauf(aufbau, &quelle, &[None], false, vec![], vec![], frames);
    let weiche = lauf(
        aufbau,
        &quelle,
        &[None],
        false,
        vec![fast_neutral()],
        vec![],
        frames,
    );
    (tap(&mit), tap(&neutral), tap(&weiche), an)
}

/// Der Wechsel, aus den Läufen `neutral` und `weiche` zusammengesetzt — mit dem Glätter des Produkts
/// ([`Glaetter`], Ziel 1 ab `an`) bei der Zeitkonstante `tau_ms` und der Mischformel des Kanalzugs
/// (`roh + (iso − roh)·b`, `kanalblock.rs`). Mit 10 ms ist das der echte Wechsel (geprüft in der Kontrolle).
fn wechsel_zusammengesetzt(
    neutral: &[f32],
    weiche: &[f32],
    an: usize,
    rate: u32,
    tau_ms: f32,
) -> Vec<f32> {
    let mut blende = Glaetter::neu(rate as f32, tau_ms, 0.0);
    blende.setze_ziel(1.0);
    neutral
        .iter()
        .zip(weiche)
        .enumerate()
        .map(|(n, (&roh, &iso))| {
            if n < an {
                return roh;
            }
            let b = blende.naechstes();
            if b <= 0.0 {
                roh
            } else if b >= 1.0 {
                iso
            } else {
                roh + (iso - roh) * b
            }
        })
        .collect()
}

/// Kontrolle der Dauergrenze: Dieselbe Messung an einer Blende mit 2·τ (20 ms) muss rot werden. τ ist eine
/// Produktkonstante; das 2τ-Signal wird darum aus den zwei echten Referenzläufen des Callbacks zusammengesetzt — mit
/// dem Glätter des Produkts und der Mischformel des Kanalzugs, dieselbe Bauart wie die Kontrolle „hartes Umschalten“
/// oben. Dass die Zusammensetzung den echten Weg trägt, zeigt sie selbst. Bei 997 Hz hat das Modell keinen Einbruch,
/// dort macht auch 2·τ nichts rot (benannt).
#[test]
fn blockgroesse_gegenprobe_die_blende_mit_doppeltem_tau_macht_die_dauer_rot() {
    let rate = RATE_HAUPT;
    for hz in [250.0, 3001.0] {
        let (mit, neutral, weiche, an) = bypass_drei_laeufe(rate, hz);
        let w = (f64::from(rate) / hz).round() as usize;
        let bis = an + frames_aus(rate, 0.25);
        // 1. Die Zusammensetzung mit 1·τ ist der echte Wechsel.
        let eins =
            wechsel_zusammengesetzt(&neutral, &weiche, an, rate, TAU_BLENDE_MODELL_MS as f32);
        let d = differenz(&eins[..=bis], &mit[..=bis]);
        println!(
            "Kontrolle 2τ, {hz} Hz: Zusammensetzung mit τ gegen den echten Wechsel: größter Fehler {:.3e}, bitgleich {}",
            d.max_fehler, d.bitgleich
        );
        assert!(
            d.bitgleich,
            "{hz} Hz: die Zusammensetzung mit τ = 10 ms trägt den echten Weg nicht (größter Fehler {:.3e})",
            d.max_fehler
        );
        // 2. Dieselbe Messung mit 2·τ.
        let doppelt = wechsel_zusammengesetzt(
            &neutral,
            &weiche,
            an,
            rate,
            2.0 * TAU_BLENDE_MODELL_MS as f32,
        );
        let (_, _, unter_eins) = kleinste_lokale_rms(&eins, an, bis, w);
        let (db_doppelt, _, unter_doppelt) = kleinste_lokale_rms(&doppelt, an, bis, w);
        let h = isolator_uebertragung(
            f64::from(rate),
            f64::from(TRENNUNG_1_HZ),
            f64::from(TRENNUNG_2_HZ),
            [1.0, 1.0, f64::from(FAST_NEUTRAL)],
            hz,
        );
        let (dauer_modell, grenze) = dauergrenze(rate, hz, h);
        let dauer_modell_2tau = modelldauer_unter_3_db(rate, 2.0 * TAU_BLENDE_MODELL_MS, h);
        println!(
            "Kontrolle 2τ, {hz} Hz: τ {unter_eins} Frames, 2τ {unter_doppelt} Frames unter −3 dB (kleinste RMS \
             {db_doppelt:.2} dB); Modelldauer τ {dauer_modell}, 2τ {dauer_modell_2tau}; Grenze {grenze}"
        );
        assert!(
            unter_eins <= grenze,
            "{hz} Hz: schon τ verletzt die Grenze ({unter_eins} > {grenze})"
        );
        assert!(
            unter_doppelt > grenze,
            "{hz} Hz: die Blende mit 2·τ bleibt unter der Grenze ({unter_doppelt} <= {grenze}) — das Gate sieht die Dauer nicht"
        );
    }
}

/// Selbsttest des Modells: Die Modelldauer wächst linear mit τ (die Blende ist exponentiell, die Dauer ist
/// `τ·fs·ln((1 − b1)/(1 − b2))`), und ein Ton ohne Phasensprung (997 Hz, −25,75°) bricht nie um 3 dB ein.
#[test]
fn blockgroesse_die_modelldauer_folgt_tau_und_der_phase() {
    let rate = RATE_HAUPT;
    let h = |hz: f64| {
        isolator_uebertragung(
            f64::from(rate),
            f64::from(TRENNUNG_1_HZ),
            f64::from(TRENNUNG_2_HZ),
            [1.0, 1.0, f64::from(FAST_NEUTRAL)],
            hz,
        )
    };
    let d250 = modelldauer_unter_3_db(rate, 10.0, h(250.0));
    let d250_2 = modelldauer_unter_3_db(rate, 20.0, h(250.0));
    assert_eq!(d250, 834, "834 Frames bei 250 Hz");
    assert_eq!(modelldauer_unter_3_db(rate, 10.0, h(3001.0)), 834);
    assert_eq!(modelldauer_unter_3_db(rate, 10.0, h(997.0)), 0);
    assert!(d250_2.abs_diff(2 * d250) <= 1, "{d250_2} gegen 2·{d250}");
    assert_eq!(dauergrenze(rate, 250.0, h(250.0)).1, 1026);
    assert_eq!(dauergrenze(rate, 997.0, h(997.0)).1, 48);
    assert_eq!(dauergrenze(rate, 3001.0, h(3001.0)).1, 850);
}

/// Kontrolle des Maßes: Ein Loch von 5 ms mit dem Faktor 0,1 (−20 dB) in einem reinen Ton
/// meldet der Messer als deutlichen Einbruch — er sieht einen, wenn einer da ist.
#[test]
fn blockgroesse_gegenprobe_der_rms_messer_sieht_ein_loch() {
    let rate = RATE_HAUPT;
    let hz = 250.0;
    let frames = frames_aus(rate, 1.0);
    let quelle = q04_ton(rate, frames, hz, -6.0);
    let mut x: Vec<f32> = quelle.kanal(0).to_vec();
    let an = frames_aus(rate, 0.4);
    for v in &mut x[an..an + frames_aus(rate, 0.005)] {
        *v *= 0.1;
    }
    let w = (f64::from(rate) / hz).round() as usize;
    let (db, _, unter) = kleinste_lokale_rms(&x, an, an + frames_aus(rate, 0.25), w);
    assert!(
        db < -8.0,
        "der Messer sieht ein Loch von −20 dB nicht: kleinste lokale RMS {db:.2} dB"
    );
    assert!(unter > 0, "und es liegt mehr als 3 dB darunter");
}

#[cfg(test)]
mod selbsttests {
    use super::*;

    /// Die Einstellungen sind nicht neutral, und Deck und Schnitt rechnen sie auf demselben Weg:
    /// dieselben Faktoren aus derselben Funktion.
    #[test]
    fn die_einstellungen_sind_aktiv_und_deck_und_kette_haben_dieselben_faktoren() {
        for eq in EINSTELLUNGEN.iter().chain([&WECHSEL]) {
            assert!(!eq.kette().umgangen(), "{} ist neutral", eq.name);
            assert_eq!(eq.kette().gains(), eq.gains(), "{}", eq.name);
            assert_ne!(eq.gains(), [1.0, 1.0, 1.0], "{}", eq.name);
        }
    }

    /// Das Nutzband beginnt bei 20 Hz und endet bei 45 % der Rate.
    #[test]
    fn das_nutzband_hat_die_grenzen_des_plans() {
        let n = FENSTER_N;
        let band = nutzband(48_000, n);
        assert!(bin_hz(48_000, n, band.start) >= 20.0);
        assert!(bin_hz(48_000, n, band.start - 1) < 20.0);
        assert!(bin_hz(48_000, n, band.end) <= 0.45 * 48_000.0 + 3.0);
    }

    /// Der Messer sieht eine Kerbe: ein Gang mit einer Delle bei Bin 200 meldet sie.
    #[test]
    fn die_tiefste_kerbe_wird_gefunden() {
        let n = 1024usize;
        let mut g = vec![Komplex::EINS; n / 2 + 1];
        g[200] = Komplex::neu(0.01, 0.0);
        let (db, hz) = tiefste_kerbe(48_000, &g);
        assert!((db + 40.0).abs() < 0.01);
        assert!((hz - bin_hz(48_000, n, 200)).abs() < 1e-9);
    }

    /// `dbfs` und `Komplex::db` rechnen dieselbe Zahl.
    #[test]
    fn komplex_db_ist_dbfs() {
        assert!((Komplex::neu(0.5, 0.0).db() - dbfs(0.5)).abs() < 1e-9);
    }
}
