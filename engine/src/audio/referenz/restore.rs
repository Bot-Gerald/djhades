//! Das Projekt-Datei-I/O gibt es in dieser Testumgebung nicht. Was hier gemessen wird, ist die Mixerseite des Satzes „derselbe Zustand,
//! derselbe Klang“:
//!
//! Der Zielzustand deckt alles ab, was der Mixer an Klangparametern kennt und das `geraetewechsel::mischungsbefehle` zurückschickt:
//! Kanalzahl, Trim, Fader, Isolator samt Trennfrequenzen, Filter mit Art, Crossfader-Seite und -Gains, Insert-Echo, Kanal-Sends, Master-Echo,
//! Summenregler, Master-Isolator und -Filter, Ausgangsmodus. Nicht darin: Key-Lock — er gehört zum Deck-Wiederaufbau, nicht zu
//! `mischungsbefehle`.
//!
//! Pipeline-ID: `SUMME-CB-G2-TRANSPARENT-48000`.

use super::abgriff::Abgriffstelle;
use super::ergebnis::Ergebnis;
use super::fixtures::{Fixture, Zufall, q03};
use super::gemeinsam::{frames_aus, kopf, neuer_fall, pruefe_ehrlichen_lauf};
use super::messung::{differenz, rms, schlimmer, verschachtelt};
use super::sitzung::{Aufbau, Aufnahme, Blockplan, Eingriff, Lauf, Sitzung, deck, kanaele_setzen};
use super::vertrag::{NULL_MAX_FEHLER, NULL_RMS_REST_DBFS, RATE_HAUPT, SEED};
use crate::audio::dsp::{Band, Filterart};
use crate::audio::master::{Mastermodus, Masterqualitaet};
use crate::audio::{Effekttyp, Stimme};
use crate::commands::{AudioBefehl, SeqBefehl, Seqadresse};
use crate::server::XfadeSeite;

const KANAELE: usize = 4;

const LAUF_S: f64 = 1.0;
const LAUF_R3_S: f64 = 1.5;
/// Wann der Zielzustand im Handbewegungs-Lauf gesetzt wird.
const ZIEL_BEI_S: f64 = 0.2;
/// Ab hier gilt der Handbewegungs-Lauf als eingeschwungen: 0,6 s nach dem Setzen. Die Fahnen der
/// Echos (≤ 0,125 s), alle Rampen (≤ 0,1 s) und das Ausklingen der Filter sind vorbei.
const R3_AB_S: f64 = 0.8;
const R2_AB_S: f64 = 0.5;

/// Ein ganzer Mixzustand, so wie ein Snapshot ihn trüge.
#[derive(Debug, Clone)]
struct Zustand {
    trim_db: [f32; KANAELE],
    fader_db: [f32; KANAELE],
    eq: [[f32; 3]; KANAELE],
    trennung: [(f32, f32); KANAELE],
    filter: [(Filterart, f32, f32); KANAELE],
    seiten: [XfadeSeite; KANAELE],
    crossfader: (f32, f32),
    /// Insert-Echo je Kanal: Anteil und Zeit; Anteil 0 und umgangen ist der neutrale Slot.
    insert: [Option<(f32, f32)>; KANAELE],
    sends: [f32; KANAELE],
    /// Master-Echo: Send und Zeit.
    master_effekt: (f32, f32),
    master_gain_db: f32,
    master_eq: [f32; 3],
    master_filter: (Filterart, f32, f32),
    modus: (Mastermodus, f32),
}

/// Die neutrale Güte der Filter (Butterworth, `1/√2`).
const GUETE_NEUTRAL: f32 = std::f32::consts::FRAC_1_SQRT_2;

impl Zustand {
    /// Der Zielzustand: Vier Kanäle, jeder anders — einer neutral (Isolator wird umgangen), einer mit
    /// angehobener Mitte und eigener Trennung, einer mit Bass-Kill und Tiefpass, einer mit Höhen
    /// zurück und Hochpass —, Crossfader nicht in der Mitte, Insert, Sends, Master-Kette.
    fn ziel(modus: (Mastermodus, f32)) -> Self {
        Self {
            trim_db: [0.0, 3.0, -2.0, 0.0],
            fader_db: [0.0, -3.0, 0.0, -6.0],
            eq: [
                [1.0, 1.0, 1.0],
                [1.0, 1.4125, 1.0],
                [0.0, 1.0, 1.0],
                [1.0, 1.0, 0.64],
            ],
            trennung: [
                (250.0, 2500.0),
                (200.0, 3000.0),
                (250.0, 2500.0),
                (250.0, 2500.0),
            ],
            filter: [
                (Filterart::Sweep, 0.0, GUETE_NEUTRAL),
                (Filterart::Sweep, 0.0, GUETE_NEUTRAL),
                (Filterart::Tief, -0.3, 1.0),
                (Filterart::Sweep, 0.2, GUETE_NEUTRAL),
            ],
            seiten: [
                XfadeSeite::A,
                XfadeSeite::B,
                XfadeSeite::Durch,
                XfadeSeite::A,
            ],
            crossfader: (1.0, 0.8),
            insert: [Some((0.3, 0.0625)), None, None, Some((0.25, 0.125))],
            sends: [1.0, 0.5, 0.0, 1.0],
            master_effekt: (0.6, 0.125),
            master_gain_db: -1.0,
            master_eq: [1.0, 1.0, 0.7],
            master_filter: (Filterart::Sweep, -0.1, GUETE_NEUTRAL),
            modus,
        }
    }

    /// Ein ganz anderer Zustand: die Handbewegungen vor dem Ziel. Jeder Parameter weicht ab.
    fn zwischen() -> Self {
        Self {
            trim_db: [-3.0, 2.0, 0.0, 4.0],
            fader_db: [-6.0, -12.0, -3.0, 0.0],
            eq: [
                [0.0, 1.0, 1.0],
                [1.0, 0.0, 1.0],
                [1.0, 1.0, 0.3],
                [1.5, 1.5, 1.5],
            ],
            trennung: [
                (120.0, 6000.0),
                (250.0, 2500.0),
                (400.0, 2000.0),
                (300.0, 4000.0),
            ],
            filter: [
                (Filterart::Hoch, 0.4, 2.0),
                (Filterart::Band, 0.0, 1.5),
                (Filterart::Sweep, 0.5, GUETE_NEUTRAL),
                (Filterart::Tief, 0.3, GUETE_NEUTRAL),
            ],
            seiten: [XfadeSeite::B, XfadeSeite::A, XfadeSeite::A, XfadeSeite::B],
            crossfader: (0.2, 1.0),
            insert: [None, Some((0.5, 0.0625)), Some((0.4, 0.125)), None],
            sends: [0.5, 1.0, 1.0, 0.0],
            master_effekt: (0.8, 0.0625),
            master_gain_db: -6.0,
            master_eq: [0.3, 1.0, 1.0],
            master_filter: (Filterart::Tief, 0.3, 1.0),
            modus: (Mastermodus::Saturator, 1.5),
        }
    }

    /// Alle Parameterbefehle in der kanonischen Reihenfolge — jeder Parameter, auch der neutrale,
    /// wie `mischungsbefehle` es hält.
    fn befehle(&self) -> Vec<AudioBefehl> {
        let mut b = Vec::new();
        for k in 0..KANAELE {
            let d = deck(k);
            b.push(AudioBefehl::XfadeSeite(d, self.seiten[k]));
            b.push(AudioBefehl::DeckGainDb(d, self.fader_db[k]));
            b.push(AudioBefehl::DeckTrimDb(d, self.trim_db[k]));
            b.push(AudioBefehl::DeckSendGain(d, self.sends[k]));
            b.push(AudioBefehl::DeckEqTrennung(
                d,
                self.trennung[k].0,
                self.trennung[k].1,
            ));
            for (band, g) in [Band::Tief, Band::Mitte, Band::Hoch]
                .into_iter()
                .zip(self.eq[k])
            {
                b.push(AudioBefehl::DeckEqGain(d, band, g));
            }
            // Erst die Art, dann die Stellung — wie der Wiederaufbau.
            b.push(AudioBefehl::DeckFilterTyp(d, self.filter[k].0));
            b.push(AudioBefehl::DeckFilter(
                d,
                self.filter[k].1,
                self.filter[k].2,
            ));
            b.push(match self.insert[k] {
                Some((anteil, zeit)) => AudioBefehl::KanalEffektSetzen {
                    deck: d,
                    typ: Effekttyp::Echo,
                    anteil,
                    zeit_s: zeit,
                    laenge: 0.0,
                    daempfung: 0.0,
                    umgangen: false,
                },
                None => AudioBefehl::KanalEffektSetzen {
                    deck: d,
                    typ: Effekttyp::Echo,
                    anteil: 0.0,
                    zeit_s: 0.125,
                    laenge: 0.0,
                    daempfung: 0.0,
                    umgangen: true,
                },
            });
        }
        b.push(AudioBefehl::Crossfader {
            a: self.crossfader.0,
            b: self.crossfader.1,
        });
        b.push(AudioBefehl::EffektSetzen {
            typ: Effekttyp::Echo,
            send: self.master_effekt.0,
            zeit_s: self.master_effekt.1,
            laenge: 0.0,
            daempfung: 0.0,
        });
        b.push(AudioBefehl::MasterGainDb(self.master_gain_db));
        for (band, g) in [Band::Tief, Band::Mitte, Band::Hoch]
            .into_iter()
            .zip(self.master_eq)
        {
            b.push(AudioBefehl::MasterEqGain(band, g));
        }
        b.push(AudioBefehl::MasterFilter(
            self.master_filter.0,
            self.master_filter.1,
            self.master_filter.2,
        ));
        b.push(AudioBefehl::MasterAusgang(
            self.modus.0,
            self.modus.1,
            Masterqualitaet::Standard,
        ));
        b
    }
}

/// Die vier Quellen: je ein Mehrton mit Rauschboden (eigene Saat), leise genug, dass die Summe auch
/// in jedem der beiden Zustände unter der Decke der Ausgangsstufe bleibt.
fn quellen(frames: usize) -> Vec<Fixture> {
    (0..KANAELE)
        .map(|k| q03(RATE_HAUPT, frames, 0.06, SEED + k as u64))
        .collect()
}

/// Der globale Sequenzer: Kick auf jedem zweiten Schritt, leise, 128 bpm, mit Humanize — der
/// Zufallsanteil des Mixzustands, der seine Saat hat.
fn sequenzer_befehle() -> Vec<AudioBefehl> {
    let global = |b: SeqBefehl| b.an(Seqadresse::Global);
    let mut b: Vec<AudioBefehl> = (0..16u8)
        .step_by(2)
        .map(|s| global(SeqBefehl::Schritt(Stimme::Kick, s, true)))
        .collect();
    b.push(global(SeqBefehl::GainDb(-24.0)));
    b.push(global(SeqBefehl::Bpm(128.0)));
    b.push(global(SeqBefehl::Humanize(8.0, 0.1)));
    b.push(global(SeqBefehl::Start));
    b
}

/// Laden und Spielen: Kanalzahl zuerst, dann je Kanal Track und Start.
fn laden(q: &[Fixture]) -> (Vec<AudioBefehl>, Vec<AudioBefehl>) {
    let kanalzahl = vec![kanaele_setzen(KANAELE)];
    let mut spielen = Vec::new();
    for (k, f) in q.iter().enumerate() {
        spielen.push(AudioBefehl::DeckLade(deck(k), f.track()));
        spielen.push(AudioBefehl::DeckPlay(deck(k)));
    }
    (kanalzahl, spielen)
}

/// Die Befehle auf Eingriffe verteilen: höchstens 32 je Frame (der Deckel des Callbacks), die
/// Frames aufeinanderfolgend.
fn in_stuecken(befehle: Vec<AudioBefehl>, ab: usize, name: &str) -> Vec<Eingriff> {
    let mut stuecke = Vec::new();
    let mut aktuell = Vec::new();
    for b in befehle {
        aktuell.push(b);
        if aktuell.len() == 32 {
            stuecke.push(std::mem::take(&mut aktuell));
        }
    }
    if !aktuell.is_empty() {
        stuecke.push(aktuell);
    }
    stuecke
        .into_iter()
        .enumerate()
        .map(|(i, s)| Eingriff::neu(ab + i, &format!("{name} (Teil {})", i + 1), s))
        .collect()
}

/// Ein Fisher-Yates-Mischen mit der festen Saat des Projekts: dieselbe Reihenfolge bei jedem Lauf.
fn mischen<T>(liste: &mut [T], saat: u64) {
    let mut z = Zufall::neu(saat);
    for i in (1..liste.len()).rev() {
        let j = (z.naechstes_u64() % (i as u64 + 1)) as usize;
        liste.swap(i, j);
    }
}

/// Ein Lauf: Setup (Kanalzahl, Parameter, Laden/Spielen, Sequenzer), dann `frames` Frames mit den
/// Eingriffen.
fn lauf(
    aufbau: Aufbau,
    q: &[Fixture],
    parameter: Vec<AudioBefehl>,
    eingriffe: Vec<Eingriff>,
    frames: usize,
) -> Aufnahme {
    let (kanalzahl, spielen) = laden(q);
    let mut setup = kanalzahl;
    setup.extend(parameter);
    setup.extend(spielen);
    setup.extend(sequenzer_befehle());
    let mut s = Sitzung::neu(aufbau);
    s.befehle_anwenden(setup);
    let plan = Blockplan::fest(480);
    s.lauf(Lauf {
        frames,
        aktive_kanaele: KANAELE,
        blockplan: &plan,
        eingriffe,
    })
}

/// Alle Abgriffe eines Laufs als eine Liste verschachtelter Spuren, mit Namen.
fn abgriffe(a: &Aufnahme) -> Vec<(String, Vec<f32>)> {
    let mut v = Vec::new();
    for k in 0..KANAELE {
        for stelle in [Abgriffstelle::VorKanalfx, Abgriffstelle::NachFader] {
            v.push((
                format!("{}_{k}", stelle.name()),
                verschachtelt(a.rekorder.kanal(stelle, k)),
            ));
        }
    }
    for stelle in [
        Abgriffstelle::VorMaster,
        Abgriffstelle::NachSummenregler,
        Abgriffstelle::NachMaster,
    ] {
        v.push((
            stelle.name().to_string(),
            verschachtelt(a.rekorder.summe(stelle)),
        ));
    }
    v.push(("geraetepuffer".to_string(), a.geraetepuffer.clone()));
    v
}

const M_R1: &str = "alle_abgriffe_bitgleich";
const M_R2: &str = "reihenfolge_gegen_kanonisch_max_fehler";
const M_R3: &str = "handbewegung_gegen_frisch_max_fehler";

/// Zweimal aufgebaut, bitgleich.
fn r1(modus: (Mastermodus, f32), name: &str) -> Ergebnis {
    let aufbau = Aufbau::stereo(RATE_HAUPT);
    let mut e = neuer_fall("RESTORE-01", name, aufbau);
    let frames = frames_aus(RATE_HAUPT, LAUF_S);
    let q = quellen(frames);
    for f in &q {
        e.quelle(&f.name, &f.hash_hex());
    }
    let a = lauf(
        aufbau,
        &q,
        Zustand::ziel(modus).befehle(),
        Vec::new(),
        frames,
    );
    let b = lauf(
        aufbau,
        &q,
        Zustand::ziel(modus).befehle(),
        Vec::new(),
        frames,
    );
    let plan = Blockplan::fest(480);
    kopf(&mut e, &a, &plan, KANAELE);
    pruefe_ehrlichen_lauf(&mut e, &a);
    let (mut gleich, mut erste) = (true, None);
    for ((name, x), (_, y)) in abgriffe(&a).iter().zip(abgriffe(&b).iter()) {
        let d = differenz(x, y);
        if !d.bitgleich && erste.is_none() {
            erste = Some(format!(
                "{name}: größter Unterschied {:e} bei {}",
                d.max_fehler, d.max_bei
            ));
        }
        gleich &= d.bitgleich;
    }
    e.pruefe_wahr(
        M_R1,
        gleich,
        &erste.unwrap_or_else(|| "alle zwölf Abgriffe und der Gerätepuffer".to_string()),
    );
    // Der Mixer klingt wirklich — ohne Ton wäre „bitgleich“ eine Aussage über Stille.
    let (ml, _) = a.master();
    e.pruefe_min(
        "ausgang_lebt_rms",
        rms(&ml[frames_aus(RATE_HAUPT, 0.5)..]),
        0.005,
        "",
    );
    e
}

#[test]
fn rueckkehr_zweimal_aufgebaut_ist_bitgleich_transparent() {
    r1(
        (Mastermodus::Transparent, 1.0),
        "zweimal_aufgebaut_transparent",
    )
    .erwarte_bestanden();
}

/// Dasselbe mit Sättigung im Master (Drive 1,5): Die nichtlineare Stufe ist deterministisch.
#[test]
fn rueckkehr_zweimal_aufgebaut_ist_bitgleich_saettigung() {
    r1(
        (Mastermodus::Saturator, 1.5),
        "zweimal_aufgebaut_saettigung",
    )
    .erwarte_bestanden();
}

/// Kontrolle: Ein Zustand, der sich in einem Parameter unterscheidet (Trim −0,1 dB auf Kanal 3),
/// ist nicht bitgleich — der Vergleich ist scharf genug für den kleinsten hörbaren Schritt.
#[test]
fn rueckkehr_gegenprobe_ein_anderer_trim_macht_den_test_rot() {
    let aufbau = Aufbau::stereo(RATE_HAUPT);
    let frames = frames_aus(RATE_HAUPT, LAUF_S);
    let q = quellen(frames);
    let modus = (Mastermodus::Transparent, 1.0);
    let a = lauf(
        aufbau,
        &q,
        Zustand::ziel(modus).befehle(),
        Vec::new(),
        frames,
    );
    let mut anders = Zustand::ziel(modus);
    anders.trim_db[2] -= 0.1;
    let b = lauf(aufbau, &q, anders.befehle(), Vec::new(), frames);
    let mut e = neuer_fall("RESTORE-01", "gegenprobe_ein_anderer_trim", aufbau);
    let plan = Blockplan::fest(480);
    kopf(&mut e, &a, &plan, KANAELE);
    let gleich = abgriffe(&a)
        .iter()
        .zip(abgriffe(&b).iter())
        .all(|((_, x), (_, y))| differenz(x, y).bitgleich);
    e.pruefe_wahr(
        M_R1,
        gleich,
        "Trim −0,1 dB auf Kanal 3 gegen den Zielzustand",
    );
    e.erwarte_gefallen(&[M_R1]);
}

/// Die Parameterbefehle in gemischter Reihenfolge (drei verschiedene Mischungen) ergeben nach dem
/// Einschwingen dasselbe PCM wie die kanonische Reihenfolge.
#[test]
fn rueckkehr_die_reihenfolge_der_befehle_ist_gleichgueltig() {
    let aufbau = Aufbau::stereo(RATE_HAUPT);
    let mut e = neuer_fall("RESTORE-01", "reihenfolge_gemischt", aufbau);
    let frames = frames_aus(RATE_HAUPT, LAUF_S);
    let q = quellen(frames);
    for f in &q {
        e.quelle(&f.name, &f.hash_hex());
    }
    let modus = (Mastermodus::Transparent, 1.0);
    let kanonisch = lauf(
        aufbau,
        &q,
        Zustand::ziel(modus).befehle(),
        Vec::new(),
        frames,
    );
    let plan = Blockplan::fest(480);
    kopf(&mut e, &kanonisch, &plan, KANAELE);
    let ab = frames_aus(RATE_HAUPT, R2_AB_S);
    let (kl, kr) = kanonisch.master();
    for saat in [1u64, 2, 3] {
        let mut b = Zustand::ziel(modus).befehle();
        mischen(&mut b, saat);
        let g = lauf(aufbau, &q, b, Vec::new(), frames);
        let (gl, gr) = g.master();
        let dl = differenz(&gl[ab..], &kl[ab..]);
        let dr = differenz(&gr[ab..], &kr[ab..]);
        e.pruefe_max(
            &format!("{M_R2}_saat_{saat}"),
            schlimmer(dl.max_fehler, dr.max_fehler),
            NULL_MAX_FEHLER,
            "",
        );
        e.protokoll(
            &format!("reihenfolge_saat_{saat}_ganzer_lauf_bitgleich"),
            f64::from(u8::from(
                differenz(&gl, &kl).bitgleich && differenz(&gr, &kr).bitgleich,
            )),
            "",
        );
    }
    e.erwarte_bestanden();
}

/// Erst ein ganz anderer Zustand, nach 0,2 s der Zielzustand.
#[test]
fn rueckkehr_der_weg_zum_zustand_ist_gleichgueltig_kein_versteckter_zustand() {
    let aufbau = Aufbau::stereo(RATE_HAUPT);
    let mut e = neuer_fall("RESTORE-01", "handbewegung_gegen_frisch", aufbau);
    let frames = frames_aus(RATE_HAUPT, LAUF_R3_S);
    let q = quellen(frames);
    for f in &q {
        e.quelle(&f.name, &f.hash_hex());
    }
    let modus = (Mastermodus::Transparent, 1.0);
    let frisch = lauf(
        aufbau,
        &q,
        Zustand::ziel(modus).befehle(),
        Vec::new(),
        frames,
    );
    let ziel_frame = frames_aus(RATE_HAUPT, ZIEL_BEI_S);
    let eingriffe = in_stuecken(
        Zustand::ziel(modus).befehle(),
        ziel_frame,
        "Zielzustand gesetzt",
    );
    let hand = lauf(aufbau, &q, Zustand::zwischen().befehle(), eingriffe, frames);
    let plan = Blockplan::fest(480);
    kopf(&mut e, &hand, &plan, KANAELE);
    pruefe_ehrlichen_lauf(&mut e, &hand);

    let ab = frames_aus(RATE_HAUPT, R3_AB_S);
    let (hl, hr) = hand.master();
    let (fl, fr) = frisch.master();
    let dl = differenz(&hl[ab..], &fl[ab..]);
    let dr = differenz(&hr[ab..], &fr[ab..]);
    e.pruefe_max(
        M_R3,
        schlimmer(dl.max_fehler, dr.max_fehler),
        NULL_MAX_FEHLER,
        "",
    );
    e.pruefe_max(
        "handbewegung_gegen_frisch_rest_dbfs",
        schlimmer(dl.rms_rest_dbfs, dr.rms_rest_dbfs),
        NULL_RMS_REST_DBFS,
        "dBFS",
    );
    e.protokoll(
        "handbewegung_gegen_frisch_bitgleich",
        f64::from(u8::from(dl.bitgleich && dr.bitgleich)),
        "",
    );
    // Und die Kontrolle im selben Lauf.
    let vor = frames_aus(RATE_HAUPT, 0.15)..ziel_frame;
    let anders = differenz(&hl[vor.clone()], &fl[vor]);
    e.pruefe_min(
        "vor_dem_zielzustand_klang_es_anders_max_fehler",
        anders.max_fehler,
        1e-3,
        "",
    );
    e.erwarte_bestanden();
}

/// Kontrolle: Wird der Zielzustand unvollständig gesetzt (ohne die Kanal-Sends — ein
/// Parameter, den ein Snapshot vergessen könnte), klingt der Mixer danach anders: Die Messung findet
/// die fehlende Einstellung.
#[test]
fn rueckkehr_gegenprobe_ein_vergessener_parameter_macht_den_test_rot() {
    let aufbau = Aufbau::stereo(RATE_HAUPT);
    let frames = frames_aus(RATE_HAUPT, LAUF_R3_S);
    let q = quellen(frames);
    let modus = (Mastermodus::Transparent, 1.0);
    let frisch = lauf(
        aufbau,
        &q,
        Zustand::ziel(modus).befehle(),
        Vec::new(),
        frames,
    );
    // Ohne die Kanal-Sends: Die Handbewegung (Sends 0,5/1/1/0) bleibt stehen.
    let unvollstaendig: Vec<AudioBefehl> = Zustand::ziel(modus)
        .befehle()
        .into_iter()
        .filter(|b| !matches!(b, AudioBefehl::DeckSendGain(..)))
        .collect();
    let eingriffe = in_stuecken(
        unvollstaendig,
        frames_aus(RATE_HAUPT, ZIEL_BEI_S),
        "Zielzustand ohne Sends",
    );
    let hand = lauf(aufbau, &q, Zustand::zwischen().befehle(), eingriffe, frames);
    let mut e = neuer_fall("RESTORE-01", "gegenprobe_vergessener_parameter", aufbau);
    let plan = Blockplan::fest(480);
    kopf(&mut e, &hand, &plan, KANAELE);
    let ab = frames_aus(RATE_HAUPT, R3_AB_S);
    let (hl, hr) = hand.master();
    let (fl, fr) = frisch.master();
    e.pruefe_max(
        M_R3,
        schlimmer(
            differenz(&hl[ab..], &fl[ab..]).max_fehler,
            differenz(&hr[ab..], &fr[ab..]).max_fehler,
        ),
        NULL_MAX_FEHLER,
        "",
    );
    e.erwarte_gefallen(&[M_R3]);
}

#[test]
fn restore_01_selbsttest_der_zielzustand_weicht_von_der_handbewegung_in_jedem_feld_ab() {
    let z = Zustand::ziel((Mastermodus::Transparent, 1.0));
    let h = Zustand::zwischen();
    assert_ne!(z.trim_db, h.trim_db);
    assert_ne!(z.fader_db, h.fader_db);
    assert_ne!(z.eq, h.eq);
    assert_ne!(z.trennung, h.trennung);
    assert_ne!(z.filter, h.filter);
    assert_ne!(z.seiten, h.seiten);
    assert_ne!(z.crossfader, h.crossfader);
    assert_ne!(z.insert, h.insert);
    assert_ne!(z.sends, h.sends);
    assert_ne!(z.master_effekt, h.master_effekt);
    assert_ne!(z.master_gain_db, h.master_gain_db);
    assert_ne!(z.master_eq, h.master_eq);
    assert_ne!(z.master_filter, h.master_filter);
    assert_ne!(z.modus, h.modus);
    // Jeder Kanal hat in den Zuständen etwas anderes — kein Feld, das nur für Kanal 1 gilt.
    for k in 1..KANAELE {
        assert_ne!(z.eq[0], z.eq[k]);
    }
    // 14 Felder + Befehle: 4 Kanäle · 11 + 8 (Crossfader, Effekt, Summenregler, 3 Bänder, Filter, Ausgang).
    assert_eq!(z.befehle().len(), KANAELE * 11 + 8);
}

/// Die gemischte Reihenfolge ist eine Permutation: nichts geht verloren, nichts kommt dazu.
#[test]
fn restore_01_selbsttest_das_mischen_ist_eine_feste_permutation() {
    let mut a: Vec<u32> = (0..50).collect();
    let mut b = a.clone();
    mischen(&mut a, 7);
    mischen(&mut b, 7);
    assert_eq!(a, b, "dieselbe Saat, dieselbe Reihenfolge");
    let mut sortiert = a.clone();
    sortiert.sort_unstable();
    assert_eq!(sortiert, (0..50).collect::<Vec<u32>>());
    assert_ne!(a, (0..50).collect::<Vec<u32>>(), "es wurde gemischt");
}
