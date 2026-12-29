//! * Freeze-Kopie über den Einfrierweg (statt des Bausteins `Spurzug` in `phase.rs`): Der Stem ist der Bounce der Spur
//!   mit ihrer aktiven Kette (`schnitt::rendere`, wie der Stem-Export), als 32-Bit-Float-WAV über den Schreiber des
//!   Projekts geschrieben; die eingefrorene Spur spielt ihn im Bounce neben dem Original. Gemessen wird die Mono-Summe
//!   gegen `1 + H`, die Kopie allein gegen `H` (Betrag und Phase, Bin für Bin) und ihre Latenz getrennt vom Phasengang.
//!   Kontrolle: Ohne das Feld `eingefroren` wirkt die Kette ein zweites Mal (`H²`) — der Vergleich wird rot.
//! * Pitch-Kopie bei Key-Lock ±8 %: gleiche Tonhöhe, also ein messbarer Phasengang.

use std::path::{Path, PathBuf};

use super::abgriff::Abgriffstelle;
use super::ergebnis::Ergebnis;
use super::fixtures::q04_ton;
use super::gemeinsam::{
    Komplex, bin_hz, frames_aus, frequenzgang, gruppenlaufzeit_frames, isolator_uebertragung, kopf,
    neuer_fall, pruefe_ehrlichen_lauf, setup_kanaele,
};
use super::messung::{differenz, seite, sinus_fit};
use super::sitzung::{Aufbau, Aufnahme, Blockplan, Lauf, Sitzung, deck};
use super::vertrag::{PITCH_FEHLER_CENT, RATE_HAUPT};
use crate::audio::dsp::{TRENNUNG_1_HZ, TRENNUNG_2_HZ};
use crate::commands::AudioBefehl;
use crate::schnitt::{Auftrag, Clip, Spur, rendere};
use crate::schnitt_kette::Kette;

// ═════════════════════════════════════════════════════════════════════════════════════
// Freeze-Kopie über den Einfrierweg
// ═════════════════════════════════════════════════════════════════════════════════════

/// Der Impuls liegt bei 0,4 s; die Fläche ist eine Sekunde (ein halber Takt bei 120 BPM).
const KLICK: usize = 19_200;
const FLAECHE_FRAMES: usize = 48_000;
const FLAECHE_TAKTE: f64 = 0.5;
const FENSTER_N: usize = 16_384;
const IMPULS: [f32; 2] = [0.25, -0.125];
/// Wie in `phase.rs`: komplexer Abstand je Bin, absolut (−60 dB).
const ANTWORT_TOLERANZ: f64 = 1e-3;

/// Die Ketten der Freeze-Kopie — dieselben drei Einstellungen wie die EQ-Kopie in `phase.rs`.
const KETTEN: [(&str, [f32; 3]); 3] = [
    ("mitte_plus_3_db", [0.5, 0.75, 0.5]),
    ("hoehen_zurueck", [0.5, 0.5, 0.4]),
    ("bass_kill", [0.0, 0.5, 0.5]),
];

fn kette(baender: [f32; 3]) -> Kette {
    Kette {
        baender,
        ..Kette::default()
    }
}

fn wav(pfad: &Path, pcm: &[f32]) {
    let mut w = crate::aufnahme::WavSchreiber::neu(pfad, RATE_HAUPT, 2).expect("WAV anlegen");
    w.schreibe(pcm).expect("WAV schreiben");
    w.sichere().expect("WAV sichern");
}

fn clip(pfad: PathBuf, spur: usize) -> Clip {
    Clip {
        pfad,
        start_takt: 0.0,
        laenge_takte: FLAECHE_TAKTE,
        quelle_start_s: 0.0,
        gain: 1.0,
        spur,
        einblend_takte: 0.0,
        ausblend_takte: 0.0,
        einblend_kurve: None,
        ausblend_kurve: None,
        dehnung: 1.0,
        lokaler_warp: None,
    }
}

fn bounce(clips: Vec<Clip>, spuren: Vec<Spur>) -> Vec<f32> {
    rendere(&Auftrag {
        tempo: 120.0,
        abtastrate: RATE_HAUPT,
        clips,
        spuren,
        master_db: 0.0,
    })
    .expect("Bounce")
    .pcm
}

fn links_rechts(pcm: &[f32]) -> [Vec<f32>; 2] {
    [
        pcm.iter().step_by(2).copied().collect(),
        pcm.iter().skip(1).step_by(2).copied().collect(),
    ]
}

fn antwort(spur: &[f32], amplitude: f32) -> Vec<Komplex> {
    frequenzgang(&spur[KLICK..KLICK + FENSTER_N], f64::from(amplitude))
}

/// Der größte komplexe Abstand im Nutzband (20 Hz bis 45 % der Rate) und die Frequenz dazu.
fn groesste_abweichung(ist: &[Komplex], soll: &dyn Fn(f64) -> Komplex) -> (f64, f64) {
    let rate = RATE_HAUPT;
    let n = (ist.len() - 1) * 2;
    let von = (20.0 / (f64::from(rate) / n as f64)).ceil() as usize;
    let bis = (0.45 * n as f64) as usize;
    let mut groesste = (0.0f64, 0.0f64);
    for (k, &z) in ist.iter().enumerate().take(bis).skip(von) {
        let f = bin_hz(rate, n, k);
        let abstand = (z - soll(f)).betrag();
        if abstand.is_nan() {
            return (f64::NAN, f);
        }
        if abstand > groesste.0 {
            groesste = (abstand, f);
        }
    }
    groesste
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum FreezeStoerung {
    Keine,
    /// Die Spur spielt den Stem ohne das Feld `eingefroren`: Die Kette wirkt ein zweites Mal.
    KetteDoppelt,
}

const M_F_SUMME: &str = "original_plus_freeze_kopie_gegen_eins_plus_h_max_abweichung";
const M_F_KOPIE: &str = "freeze_kopie_gegen_h_max_abweichung";

fn freeze_fall(name: &str, baender: [f32; 3], stoerung: FreezeStoerung) -> Ergebnis {
    let aufbau = Aufbau::stereo(RATE_HAUPT);
    let mut e = neuer_fall(
        "PHASE-01",
        &format!("freeze_kopie_einfrierweg_{name}_{stoerung:?}"),
        aufbau,
    );
    let ordner = crate::testordner::Testordner::neu(&format!("freeze-{name}-{stoerung:?}"));
    let quelle = ordner.join("quelle.wav");
    let mut pcm = vec![0.0f32; FLAECHE_FRAMES * 2];
    pcm[KLICK * 2] = IMPULS[0];
    pcm[KLICK * 2 + 1] = IMPULS[1];
    wav(&quelle, &pcm);
    e.ereignis(
        0,
        "Quelle: ein Impuls bei 0,4 s (L 0,25, R −0,125), 1 s, 32-Bit-Float-WAV; Bounce 48 kHz, 120 BPM",
    );

    // 1. Der Stem: der Bounce der Spur mit ihrer aktiven Kette (das, was der Stem-Export schreibt).
    let k = kette(baender);
    assert!(!k.umgangen(), "{name}: die Kette ist neutral");
    let spur_aktiv = Spur {
        kette: k,
        ..Spur::default()
    };
    let stem = bounce(vec![clip(quelle.clone(), 0)], vec![spur_aktiv]);
    let stem_pfad = ordner.join("stem.wav");
    wav(&stem_pfad, &stem);
    e.ereignis(
        0,
        "Stem: Bounce der Spur mit aktiver Kette, als WAV geschrieben",
    );

    // 2. Original (Spur 0, neutral) und Freeze-Kopie (Spur 1, eingefroren, Kette steht weiter im Dokument).
    let gefroren = Spur {
        eingefroren: stoerung != FreezeStoerung::KetteDoppelt,
        ..spur_aktiv
    };
    let summe = bounce(
        vec![clip(quelle.clone(), 0), clip(stem_pfad.clone(), 1)],
        vec![Spur::default(), gefroren],
    );
    let kopie = bounce(vec![clip(stem_pfad, 1)], vec![Spur::default(), gefroren]);
    let original = bounce(vec![clip(quelle, 0)], vec![Spur::default(), gefroren]);

    let g = k.gains().map(f64::from);
    let h = move |hz: f64| {
        isolator_uebertragung(
            f64::from(RATE_HAUPT),
            f64::from(TRENNUNG_1_HZ),
            f64::from(TRENNUNG_2_HZ),
            g,
            hz,
        )
    };
    let eins_plus_h = move |hz: f64| Komplex::EINS + h(hz);

    // Das Original ist der Impuls, bitgleich (die neutrale Spur wird umgangen).
    let [ol, or] = links_rechts(&original);
    let mut soll_l = vec![0.0f32; ol.len()];
    let mut soll_r = vec![0.0f32; ol.len()];
    soll_l[KLICK] = IMPULS[0];
    soll_r[KLICK] = IMPULS[1];
    e.pruefe_wahr(
        "original_ist_der_impuls_bitgleich",
        differenz(&ol, &soll_l).bitgleich && differenz(&or, &soll_r).bitgleich,
        "Spur 0 neutral im Bounce",
    );

    // Die Mono-Summe gegen 1 + H — die Kerben sind die erwarteten.
    let [sl, sr] = links_rechts(&summe);
    let (abw_sl, bei) = groesste_abweichung(&antwort(&sl, IMPULS[0]), &eins_plus_h);
    let (abw_sr, _) = groesste_abweichung(&antwort(&sr, IMPULS[1]), &eins_plus_h);
    e.pruefe_max(M_F_SUMME, abw_sl.max(abw_sr), 2.0 * ANTWORT_TOLERANZ, "");
    e.protokoll("summe_groesste_abweichung_bei_hz", bei, "Hz");

    // Die Kopie allein gegen H: Betrag und Phase Bin für Bin.
    let [kl, kr] = links_rechts(&kopie);
    let gang = antwort(&kl, IMPULS[0]);
    let (abw_kl, _) = groesste_abweichung(&gang, &h);
    let (abw_kr, _) = groesste_abweichung(&antwort(&kr, IMPULS[1]), &h);
    e.pruefe_max(M_F_KOPIE, abw_kl.max(abw_kr), ANTWORT_TOLERANZ, "");
    for hz in [250.0, 1003.0, 2500.0] {
        let kk = (hz / (f64::from(RATE_HAUPT) / FENSTER_N as f64)).round() as usize;
        e.protokoll(&format!("freeze_betrag_db_{hz:.0}hz"), gang[kk].db(), "dB");
        e.protokoll(
            &format!("freeze_phase_grad_{hz:.0}hz"),
            gang[kk].phase_grad(),
            "°",
        );
    }
    // Die Latenz getrennt vom Phasengang: Gruppenlaufzeit bei 9 bis 15 Hz, gemessen gegen das Orakel.
    if g[0] > 0.0 {
        let (k1, k2) = (3usize, 5usize);
        let (f1, f2) = (
            bin_hz(RATE_HAUPT, FENSTER_N, k1),
            bin_hz(RATE_HAUPT, FENSTER_N, k2),
        );
        let latenz = |z1: Komplex, z2: Komplex| {
            let q = z2 / z1;
            -q.im.atan2(q.re) / (2.0 * std::f64::consts::PI * (f2 - f1)) * f64::from(RATE_HAUPT)
        };
        let messung = latenz(gang[k1], gang[k2]);
        let erwartet = latenz(h(f1), h(f2));
        e.protokoll(
            "freeze_latenz_frames_bei_9_bis_15_hz_gemessen",
            messung,
            "Frames",
        );
        e.protokoll(
            "freeze_latenz_frames_bei_9_bis_15_hz_erwartet",
            erwartet,
            "Frames",
        );
        e.protokoll(
            "freeze_latenz_frames_analytisch_bei_5_hz",
            gruppenlaufzeit_frames(f64::from(RATE_HAUPT), h, 5.0, 1.0),
            "Frames",
        );
        e.pruefe_max(
            "freeze_latenz_gemessen_gegen_erwartet_frames",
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
fn phase_freeze_kopie_am_einfrierweg_hat_den_analytischen_gang() {
    let mut gefallen = Vec::new();
    for (name, baender) in KETTEN {
        freeze_fall(name, baender, FreezeStoerung::Keine).sammle(&mut gefallen);
    }
    super::ergebnis::melde_gefallene(&gefallen);
}

/// Kontrolle: Ohne das Feld `eingefroren` wirkt die Kette auf den Stem ein zweites Mal — Summe und Kopie werden rot.
#[test]
fn phase_gegenprobe_die_doppelte_kette_macht_die_freeze_kopie_rot() {
    freeze_fall(KETTEN[0].0, KETTEN[0].1, FreezeStoerung::KetteDoppelt)
        .erwarte_gefallen(&[M_F_SUMME, M_F_KOPIE]);
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Pitch-Kopie mit Key-Lock bei ±8 %: gleiche Tonhöhe, definierter Phasengang
// ═════════════════════════════════════════════════════════════════════════════════════

const KL_QUELLE_S: f64 = 2.6;
const KL_LAUF_S: f64 = 2.0;
const KL_VON_S: f64 = 0.5;
const KL_BIS_S: f64 = 1.5;
const KL_TEILE: usize = 20;

/// Zwei Decks mit demselben Ton: Kanal 0 Tempo 1 (Original), Kanal 1 Tempo `tempo` mit oder ohne Key-Lock (Kopie).
fn keylock_lauf(hz: f64, tempo: f64, keylock: bool) -> Aufnahme {
    let aufbau = Aufbau::stereo(RATE_HAUPT);
    let quelle = q04_ton(RATE_HAUPT, frames_aus(RATE_HAUPT, KL_QUELLE_S), hz, -18.0);
    let mut setup = setup_kanaele(&[&quelle, &quelle]);
    setup.push(AudioBefehl::DeckKeylock(deck(1), keylock));
    setup.push(AudioBefehl::DeckPitch(deck(1), tempo));
    let mut s = Sitzung::neu(aufbau);
    s.befehle_anwenden(setup);
    let plan = Blockplan::fest(480);
    s.lauf(Lauf {
        frames: frames_aus(RATE_HAUPT, KL_LAUF_S),
        aktive_kanaele: 2,
        blockplan: &plan,
        eingriffe: Vec::new(),
    })
}

/// Die Frequenz aus steigenden Nulldurchgängen (linear interpoliert): `(N − 1)` Perioden zwischen dem ersten und dem
/// letzten. Ein verlorener oder doppelter Durchgang verschöbe sie um eine ganze Periode — das wäre kein Ton mehr.
fn frequenz_aus_nulldurchgaengen(x: &[f32], rate: f64) -> f64 {
    let mut zeiten = Vec::new();
    for (n, paar) in x.windows(2).enumerate() {
        let (a, b) = (f64::from(paar[0]), f64::from(paar[1]));
        if a < 0.0 && b >= 0.0 {
            zeiten.push(n as f64 + a / (a - b));
        }
    }
    let (Some(erste), Some(letzte)) = (zeiten.first(), zeiten.last()) else {
        return f64::NAN;
    };
    (zeiten.len() - 1) as f64 / (letzte - erste) * rate
}

fn winkel_falten(grad: f64) -> f64 {
    (grad + 540.0).rem_euclid(360.0) - 180.0
}

const M_K_CENT: &str = "kopie_tonhoehe_gegen_original_cent";

fn keylock_fall(hz: f64, tempo: f64, keylock: bool) -> Ergebnis {
    let aufbau = Aufbau::stereo(RATE_HAUPT);
    let mut e = neuer_fall(
        "PHASE-01",
        &format!(
            "pitch_kopie_{}_tempo_{tempo}_{hz:.0}hz",
            if keylock { "keylock" } else { "varispeed" }
        ),
        aufbau,
    );
    e.ereignis(
        0,
        &format!(
            "Setup: Kanal 0 und 1 spielen denselben Ton {hz} Hz (−18 dBFS); Kanal 1 Key-Lock {}, Tempo {tempo}",
            if keylock { "an" } else { "aus" }
        ),
    );
    let a = keylock_lauf(hz, tempo, keylock);
    let plan = Blockplan::fest(480);
    kopf(&mut e, &a, &plan, 2);
    pruefe_ehrlichen_lauf(&mut e, &a);
    let fs = f64::from(RATE_HAUPT);
    let w = frames_aus(RATE_HAUPT, KL_VON_S)..frames_aus(RATE_HAUPT, KL_BIS_S);
    let orig = seite(a.rekorder.kanal(Abgriffstelle::VorKanalfx, 0), 0);
    let kopie = seite(a.rekorder.kanal(Abgriffstelle::VorKanalfx, 1), 0);
    let summe = seite(a.rekorder.summe(Abgriffstelle::VorMaster), 0);

    // 1. Gleiche Tonhöhe: die Kopie gegen das Original, in Cent.
    let f_o = frequenz_aus_nulldurchgaengen(&orig[w.clone()], fs);
    let f_k = frequenz_aus_nulldurchgaengen(&kopie[w.clone()], fs);
    let cent = 1200.0 * (f_k / f_o).log2();
    e.protokoll("original_hz", f_o, "Hz");
    e.protokoll("kopie_hz", f_k, "Hz");
    e.pruefe_max(M_K_CENT, cent.abs(), PITCH_FEHLER_CENT, "Cent");

    // 2. Der Phasengang je Teilfenster (50 ms) und 3. die Mono-Summe gegen die Vorhersage aus ihm.
    let teil = (w.end - w.start) / KL_TEILE;
    let (mut phasen, mut gains) = (Vec::new(), Vec::new());
    let mut summe_abw = 0.0f64;
    for t in 0..KL_TEILE {
        let f = w.start + t * teil..w.start + (t + 1) * teil;
        let (a_o, p_o) = sinus_fit(&orig[f.clone()], hz, fs);
        let (a_k, p_k) = sinus_fit(&kopie[f.clone()], hz, fs);
        let (a_s, _) = sinus_fit(&summe[f], hz, fs);
        let dphi = winkel_falten((p_k - p_o).to_degrees());
        phasen.push(dphi);
        gains.push(20.0 * (a_k / a_o).log10());
        let erwartet = (Komplex::EINS * a_o
            + Komplex::neu(dphi.to_radians().cos(), dphi.to_radians().sin()) * a_k)
            .betrag();
        summe_abw = summe_abw.max((a_s - erwartet).abs() / a_o);
    }
    let (p_min, p_max) = phasen
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &p| {
            (lo.min(p), hi.max(p))
        });
    let (g_min, g_max) = gains
        .iter()
        .fold((f64::INFINITY, f64::NEG_INFINITY), |(lo, hi), &g| {
            (lo.min(g), hi.max(g))
        });
    e.protokoll("phasengang_kopie_gegen_original_grad_min", p_min, "°");
    e.protokoll("phasengang_kopie_gegen_original_grad_max", p_max, "°");
    e.protokoll(
        "phasengang_kopie_gegen_original_grad_erstes_fenster",
        phasen[0],
        "°",
    );
    // Die Drift des Phasengangs: die Fensterphasen abgewickelt, Anfang gegen Ende — und daneben, was die gemessene
    // Tonhöhendifferenz allein ergäbe (360° je Hertz und Sekunde). Liegen beide beieinander, ist der Phasengang bis auf
    // die Tonhöhendifferenz bestimmt; die Zahl wird benannt, nicht begrenzt.
    let mut abgewickelt = phasen[0];
    for paar in phasen.windows(2) {
        abgewickelt += winkel_falten(paar[1] - paar[0]);
    }
    let dauer_s = ((KL_TEILE - 1) * teil) as f64 / fs;
    e.protokoll(
        "phasendrift_grad_je_s_gemessen",
        (abgewickelt - phasen[0]) / dauer_s,
        "°/s",
    );
    e.protokoll(
        "phasendrift_grad_je_s_aus_der_tonhoehendifferenz",
        360.0 * (f_k - f_o),
        "°/s",
    );
    e.protokoll("tonhoehendifferenz_hz", f_k - f_o, "Hz");
    e.protokoll("gain_kopie_gegen_original_db_min", g_min, "dB");
    e.protokoll("gain_kopie_gegen_original_db_max", g_max, "dB");
    e.pruefe_max(
        "mono_summe_gegen_vorhersage_aus_dem_phasengang_relativ",
        summe_abw,
        2e-3,
        "",
    );

    // 4. Reproduzierbar: ein zweiter Lauf ergibt dieselbe Kopie, Bit für Bit — und damit denselben Phasengang.
    let b = keylock_lauf(hz, tempo, keylock);
    let kopie_b = seite(b.rekorder.kanal(Abgriffstelle::VorKanalfx, 1), 0);
    e.pruefe_wahr(
        "phasengang_reproduzierbar_zweiter_lauf_bitgleich",
        differenz(&kopie, &kopie_b).bitgleich,
        "Kanal 1 vor dem Kanalfx, zwei Läufe",
    );
    e
}

/// Die Kopie liegt um ±0,467 Hz (250 Hz, 3,2 Cent) bzw. ±0,93 Hz (2500 Hz, 0,65 Cent) neben dem Original, mit dem
/// Vorzeichen des Tempos; der Phasengang dreht sich darum über die Messung durch den ganzen Kreis. Benannt
/// (`phasendrift_grad_je_s_*`), nicht begrenzt.
#[test]
fn phase_pitch_kopie_keylock_plus_minus_8_prozent_tonhoehe_und_phasengang_benannt() {
    let mut gefallen = Vec::new();
    for hz in [250.0, 2500.0] {
        for tempo in [1.08, 0.92] {
            keylock_fall(hz, tempo, true).sammle(&mut gefallen);
        }
    }
    super::ergebnis::melde_gefallene(&gefallen);
}

/// Kontrolle: Dieselbe Kopie ohne Key-Lock (Varispeed +8 %) klingt um 133 Cent höher — die Tonhöhe wird rot.
#[test]
fn phase_gegenprobe_varispeed_macht_die_gleiche_tonhoehe_rot() {
    keylock_fall(250.0, 1.08, false).erwarte_gefallen(&[M_K_CENT]);
}
