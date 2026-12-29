//! Vorschau und Export als ein Klangauftrag, aufgelöst über die zwei benannten Renderziele — nur Tests. Mit dem Ziel Schnittmix tragen die
//! Vorschau des Schnitts und die exportierte Datei nicht dasselbe.
//!
//! Live geht der Schnitt-Abspielkopf in die Summe des Pults (`engine.rs`: `summe = ton + beat + schnitt + mikro`), durch Master-Isolator und
//! Master-Filter (`Masterkette::vor_effekt`), den Effekt-Slot am Master (Echo oder Hall), den Summenregler und die Ausgangsstufe. Der Export
//! (`schnitt::exportiere_mit_abbruch`) rendert mit diesem Ziel die Fläche allein: Schnittpegel (`master_db`), Ketten je Spur, Zahlenformat —
//! keine Pultkette. Wer im Pult den Master-Filter zudreht oder einen Effekt auf den Master legt, hört in dieser Datei nichts davon; das Ziel
//! Mastermix trägt es.

use super::ergebnis::Ergebnis;
use super::export::{FRAMES, Optionen, dither_quelle, exportiere_mit_ziel, lies_zurueck};
use super::fixtures::Fixture;
use super::gemeinsam::{kopf, pruefe_ehrlichen_lauf};
use super::messung::{
    dbfs, differenz, differenz_mit_versatz, kanal_aus, max_abs, rms_dbfs, schlimmer,
};
use super::sitzung::{Aufbau, Aufnahme, Blockplan, Eingriff, Lauf, Sitzung};
use super::vertrag::{NULL_MAX_FEHLER, NULL_RMS_REST_DBFS, RATE_HAUPT, SUM_STILL_DBFS};
use crate::audio::Effekttyp;
use crate::audio::dsp::{Band, Filterart, Q_NEUTRAL};
use crate::audio::master::{Mastermodus, Masterqualitaet};
use crate::audio::mastermix::Mastermix;
use crate::commands::AudioBefehl;

const RATE: u32 = RATE_HAUPT;
/// Die Reglerstellung des Master-Filters: Sweep, links von der Mitte — ein Tiefpass bei rund 680 Hz
/// (`dsp::sweep::abbildung`: `20000 · (20 / 20000)^((0,5 − 0,02) / 0,98)`). Hörbar, ohne den Ton zu töten.
const FILTER_STELLUNG: f32 = -0.5;
/// Die Echozeit des Master-Slots, in Sekunden: 6000 Frames bei 48 kHz — länger als der stille Rand der Quelle
/// (4800 Frames), sodass der letzte Ton der Fläche hinter ihrem Ende nachklingt.
const ECHO_S: f32 = 0.125;
/// Wie weit die Vorschau über das Ende der Fläche hinaus läuft: Echozeit, Leitung und etwas Luft.
const NACHLAUF_FRAMES: usize = 12_000;
/// Mit Hall trägt die Datei eine Fahne bis zu zehn Sekunden (`schnitt::FAHNE_MAX_S`, bis sie unter −60 dBFS
/// fällt), und die Vorschau muss sie ganz sehen: 11,7 s sind die zehn Sekunden, die Leitung und etwas Luft.
const HALL_NACHLAUF_FRAMES: usize = 560_000;
/// Der Master-Isolator der Fälle: Tiefen +6 dB (Faktor 2,0, dieselbe Zahl, die `MasterEqGain` dem
/// Callback als fertigen Faktor gibt), Höhen −12 dB (Faktor 0,25), Mitten neutral.
const ISOLATOR_TIEF: f32 = 2.0;
const ISOLATOR_HOCH: f32 = 0.25;
/// Der Hall des Master-Slots: Raumgröße und Dämpfung je 0,5 (Freeverb), Send 1,0.
const HALL_LAENGE: f32 = 0.5;
const HALL_DAEMPFUNG: f32 = 0.5;
/// Der Drive des Ausgangsklangs Saturator (der fertige Faktor, den `MasterAusgang` trägt).
const DRIVE_FAKTOR: f32 = 2.0;
/// Wie lange das Pult vor der Fläche einschwingt: eine halbe Sekunde. Der Summenregler hat τ = 20 ms und rastet
/// nach rund neun Zeitkonstanten ein; in dieser Zeit kommen alle Rampen des Pults an, und die Fläche beginnt erst
/// danach (`SchnittPlay` als Eingriff).
const EINSCHWINGEN_FRAMES: usize = 24_000;
const HINTER_DEM_ENDE_FRAMES: usize = 1_000;

/// Was die Datei hören soll — dieselben zwei benannten Ziele wie `schnitt::Renderziel`.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Ziel {
    Schnittmix,
    Mastermix,
}

impl Ziel {
    fn name(self) -> &'static str {
        match self {
            Self::Schnittmix => "schnittmix",
            Self::Mastermix => "mastermix",
        }
    }
}

#[derive(Debug, Clone, Copy)]
struct Pult {
    /// Der Name im Messprotokoll.
    name: &'static str,
    /// Master-Filter: Sweep, Reglerstellung [`FILTER_STELLUNG`].
    filter: bool,
    /// Effekt-Slot am Master: Echo [`ECHO_S`], Send 1,0, ohne Rückkopplung, ohne Dämpfung.
    echo: bool,
    /// Master-Isolator (der EQ am Master): Tiefen [`ISOLATOR_TIEF`], Höhen [`ISOLATOR_HOCH`].
    isolator: bool,
    /// Effekt-Slot am Master als Hall: Raum [`HALL_LAENGE`], Dämpfung [`HALL_DAEMPFUNG`], Send 1,0.
    hall: bool,
    /// Ausgangsklang Saturator mit dem Drive [`DRIVE_FAKTOR`].
    drive: bool,
}

impl Pult {
    const NEUTRAL: Self = Self {
        name: "neutral",
        filter: false,
        echo: false,
        isolator: false,
        hall: false,
        drive: false,
    };
    const FILTER: Self = Self {
        name: "master_filter",
        filter: true,
        ..Self::NEUTRAL
    };
    const ECHO: Self = Self {
        name: "master_echo",
        echo: true,
        ..Self::NEUTRAL
    };
    const BEIDES: Self = Self {
        name: "master_filter_und_echo",
        filter: true,
        echo: true,
        ..Self::NEUTRAL
    };
    const ISOLATOR: Self = Self {
        name: "master_isolator",
        isolator: true,
        ..Self::NEUTRAL
    };
    const HALL: Self = Self {
        name: "master_hall",
        hall: true,
        ..Self::NEUTRAL
    };
    const DRIVE: Self = Self {
        name: "master_drive",
        drive: true,
        ..Self::NEUTRAL
    };

    fn name(self) -> &'static str {
        self.name
    }

    /// Wie weit die Vorschau über das Ende der Fläche hinaus läuft: Mit Hall die ganze Fahne (bis zehn Sekunden),
    /// sonst Echozeit, Leitung und etwas Luft.
    fn nachlauf(self) -> usize {
        if self.hall {
            HALL_NACHLAUF_FRAMES
        } else {
            NACHLAUF_FRAMES
        }
    }

    /// Die Befehle, die das Pult so stellen — wie der Server sie für `masterFilter`, `effektSetzen`, `masterEq`
    /// und `masterAusgang` schickt.
    fn befehle(self) -> Vec<AudioBefehl> {
        let mut befehle = Vec::new();
        if self.filter {
            befehle.push(AudioBefehl::MasterFilter(
                Filterart::Sweep,
                FILTER_STELLUNG,
                Q_NEUTRAL,
            ));
        }
        if self.isolator {
            befehle.push(AudioBefehl::MasterEqGain(Band::Tief, ISOLATOR_TIEF));
            befehle.push(AudioBefehl::MasterEqGain(Band::Hoch, ISOLATOR_HOCH));
        }
        if self.echo {
            befehle.push(AudioBefehl::EffektSetzen {
                typ: Effekttyp::Echo,
                send: 1.0,
                zeit_s: ECHO_S,
                laenge: 0.0,
                daempfung: 0.0,
            });
        }
        if self.hall {
            befehle.push(AudioBefehl::EffektSetzen {
                typ: Effekttyp::Hall,
                send: 1.0,
                zeit_s: 0.0,
                laenge: HALL_LAENGE,
                daempfung: HALL_DAEMPFUNG,
            });
        }
        if self.drive {
            befehle.push(AudioBefehl::MasterAusgang(
                Mastermodus::Saturator,
                DRIVE_FAKTOR,
                Masterqualitaet::Standard,
            ));
        }
        befehle
    }
}

/// Die Vorschau: die Fläche im Schnitt-Abspielkopf der Sitzung, das Pult gestellt und eingeschwungen, der
/// Gerätepuffer aufgenommen. Die Fläche beginnt bei [`EINSCHWINGEN_FRAMES`] (`SchnittPlay` als Eingriff); davor
/// rampen die Regler des Pults an ihr Ziel, und der Abspielkopf schweigt.
fn vorschau(quelle: &Fixture, pult: Pult, aufbau: Aufbau, plan: &Blockplan) -> Aufnahme {
    let mut sitzung = Sitzung::neu(aufbau);
    sitzung.schnitt_quelle(quelle);
    let mut setup = vec![AudioBefehl::SchnittFrames(quelle.frames() as u64)];
    setup.extend(pult.befehle());
    sitzung.befehle_anwenden(setup);
    sitzung.lauf(Lauf {
        frames: EINSCHWINGEN_FRAMES + FRAMES + pult.nachlauf(),
        aktive_kanaele: 2,
        blockplan: plan,
        eingriffe: vec![Eingriff::neu(
            EINSCHWINGEN_FRAMES,
            "flaeche_beginnt",
            vec![AudioBefehl::SchnittPlay(true)],
        )],
    })
}

/// Ein Fall: dieselbe Fläche durch beide Wege, Messaufbau und Vertrag als Messwerte.
fn vorschau_gegen_datei(pult: Pult, ziel: Ziel) -> Ergebnis {
    let aufbau = Aufbau::stereo(RATE);
    let leitung = aufbau.leitung();
    let plan = Blockplan::fest(480);
    let q = dither_quelle();

    // Der Export: dieselbe Fläche, gelesen, wie ein Wiederimport sie läse. Beim Mastermix mit denselben Befehlen,
    // mit denen die Vorschau gestellt wird: eingefroren beim Start.
    let mastermix = (ziel == Ziel::Mastermix).then(|| Mastermix::aus_befehlen(pult.befehle()));
    let exportiert = exportiere_mit_ziel(&[&q], Optionen::float32(None), mastermix.as_ref());
    let (datei, datei_rate) = lies_zurueck(&exportiert.dateien[0].pfad);
    let (datei_l, datei_r) = (kanal_aus(&datei, 2, 0), kanal_aus(&datei, 2, 1));
    let datei_frames = datei_l.len();

    let a = vorschau(&q, pult, aufbau, &plan);
    let (vor_l_voll, vor_r_voll) = a.master();
    // Die Vorschau beginnt mit dem Einschwingen des Pults; die Fläche erst bei `EINSCHWINGEN_FRAMES`.
    let (vor_l, vor_r) = (
        &vor_l_voll[EINSCHWINGEN_FRAMES..],
        &vor_r_voll[EINSCHWINGEN_FRAMES..],
    );

    let mut e = Ergebnis::neu(
        "Nullprobe",
        &format!("vorschau_gegen_datei_{}_{}", pult.name(), ziel.name()),
        &format!("KLANG-CB-G2-TRANSPARENT-{RATE}-GEGEN-EX-F32-{RATE}"),
    )
    .bereich("KLANG");
    kopf(&mut e, &a, &plan, 2);
    e.quelle(&q.name, &q.hash_hex());
    pruefe_ehrlichen_lauf(&mut e, &a);

    // Der Messaufbau: Beide Wege tragen dieselbe Fläche, und sie hat Ton.
    e.pruefe_gleich(
        "abtastrate_der_datei",
        f64::from(datei_rate),
        f64::from(RATE),
        "Hz",
    );
    match ziel {
        Ziel::Schnittmix => {
            e.pruefe_gleich(
                "frames_der_datei",
                datei_frames as f64,
                FRAMES as f64,
                "Frames",
            );
            e.pruefe_wahr(
                "datei_bitgleich_zur_quelle",
                differenz(&datei, &q.pcm).bitgleich,
                "die Datei ist die Fläche, ohne Zutat",
            );
        }
        Ziel::Mastermix => {
            // Die Datei trägt die Fläche und die Fahne des Pults: nie kürzer als die Fläche.
            e.pruefe_min(
                "frames_der_datei_mindestens_die_flaeche",
                datei_frames as f64,
                FRAMES as f64,
                "Frames",
            );
            e.protokoll(
                "fahne_der_datei",
                (datei_frames - FRAMES.min(datei_frames)) as f64,
                "Frames",
            );
        }
    }
    e.pruefe_min("spitze_der_quelle", max_abs(&q.pcm), 0.05, "");
    e.protokoll("leitung_der_masterstufe", leitung as f64, "Frames");

    // Der Vertrag: Die Datei trägt, was die Vorschau spielt (um die Leitung versetzt gelesen).
    let dl = differenz_mit_versatz(vor_l, &datei_l, leitung);
    let dr = differenz_mit_versatz(vor_r, &datei_r, leitung);
    e.pruefe_max(
        "vorschau_gegen_datei_max_fehler",
        schlimmer(dl.max_fehler, dr.max_fehler),
        NULL_MAX_FEHLER,
        "",
    );
    e.pruefe_max(
        "vorschau_gegen_datei_rms_rest",
        schlimmer(dl.rms_rest_dbfs, dr.rms_rest_dbfs),
        NULL_RMS_REST_DBFS,
        "dBFS",
    );

    // Die Abweichung sichtbar machen: Pegel beider Wege im gemeinsamen Bereich, links.
    let gemeinsam = leitung..leitung + FRAMES.min(datei_frames);
    e.protokoll("vorschau_rms", rms_dbfs(&vor_l[gemeinsam]), "dBFS");
    e.protokoll(
        "datei_rms",
        rms_dbfs(&datei_l[..FRAMES.min(datei_frames)]),
        "dBFS",
    );

    // Hinter dem Ende der Datei darf die Vorschau nichts mehr sagen — beim Schnittmix ist es still
    // (−110 dBFS), beim Mastermix liegt, was die Fahne noch trägt, bis −60 dBFS in der Datei.
    let ende = datei_frames + leitung;
    let hinter = ende..ende + HINTER_DEM_ENDE_FRAMES;
    let fahne = max_abs(&vor_l[hinter.clone()]).max(max_abs(&vor_r[hinter]));
    let grenze = match ziel {
        Ziel::Schnittmix => SUM_STILL_DBFS,
        Ziel::Mastermix => f64::from(crate::schnitt::FAHNE_SCHWELLE_DBFS),
    };
    e.pruefe_max(
        "vorschau_hinter_dem_ende_der_datei",
        dbfs(fahne),
        grenze,
        "dBFS",
    );

    // Die Kontrollen des Messaufbaus. Ein Frame Versatz fiele auf: Ein Vergleich, der auch dann „gleich“
    // sagt, wenn die Lage um einen Frame falsch ist, belegte die Gleichheit oben nicht.
    let falsch = differenz_mit_versatz(vor_l, &datei_l, leitung + 1);
    e.pruefe_min(
        "gegenprobe_ein_frame_versatz_faellt_auf",
        falsch.max_fehler,
        1e-3,
        "",
    );
    // Das Fenster hinter dem Ende findet etwas, wo etwas ist: ein Impuls von −40 dBFS, zehn Frames hinter
    // dem Ende eingesetzt. Stille dort belegte nichts, wenn die Lage des Fensters oder die Messung ihn übersähe.
    let mut mit_impuls = vor_l.to_vec();
    mit_impuls[ende + 10] = 0.01;
    e.pruefe_min(
        "gegenprobe_das_fenster_findet_einen_impuls",
        dbfs(max_abs(&mit_impuls[ende..ende + HINTER_DEM_ENDE_FRAMES])),
        -60.0,
        "dBFS",
    );
    e
}

/// Kontrollfall. Nichts am Pult gestellt: Die Vorschau ist die Datei, Frame für Frame, und hinter dem Ende
/// der Fläche still. Er belegt, dass der Messaufbau beide Wege richtig liest — auch mit dem Einschwingen des Pults
/// vor der Fläche.
#[test]
fn null_neutrale_vorschau_ist_die_datei() {
    vorschau_gegen_datei(Pult::NEUTRAL, Ziel::Schnittmix).erwarte_bestanden();
}

/// Der Mastermix, neutral: Auch er ist die Fläche, wenn am Pult nichts gestellt ist — gleich lang, ohne Fahne
/// (kein Effekt), Frame für Frame innerhalb der Grenze.
#[test]
fn null_neutraler_mastermix_ist_die_vorschau() {
    vorschau_gegen_datei(Pult::NEUTRAL, Ziel::Mastermix).erwarte_bestanden();
}

#[test]
fn null_master_filter_mastermix_ist_die_vorschau() {
    vorschau_gegen_datei(Pult::FILTER, Ziel::Mastermix).erwarte_bestanden();
}

#[test]
fn null_master_echo_mastermix_ist_die_vorschau() {
    vorschau_gegen_datei(Pult::ECHO, Ziel::Mastermix).erwarte_bestanden();
}

/// Master-Filter hörbar verändert und globaler Effekt aktiv, dieselbe Fläche, Ziel Mastermix.
#[test]
fn null_master_filter_und_echo_mastermix_ist_die_vorschau() {
    vorschau_gegen_datei(Pult::BEIDES, Ziel::Mastermix).erwarte_bestanden();
}

/// Der benannte Zielunterschied, Master-Filter: Der Schnittmix ist die Fläche ohne Pult. Das ist kein
/// Fehler der Datei, sondern was das Ziel heisst.
#[test]
fn zielunterschied_schnittmix_master_filter_ist_gemessen_und_benannt() {
    vorschau_gegen_datei(Pult::FILTER, Ziel::Schnittmix).erwarte_gefallen(&[
        "vorschau_gegen_datei_max_fehler",
        "vorschau_gegen_datei_rms_rest",
    ]);
}

#[test]
fn zielunterschied_schnittmix_master_echo_ist_gemessen_und_benannt() {
    vorschau_gegen_datei(Pult::ECHO, Ziel::Schnittmix).erwarte_gefallen(&[
        "vorschau_gegen_datei_max_fehler",
        "vorschau_gegen_datei_rms_rest",
        "vorschau_hinter_dem_ende_der_datei",
    ]);
}

/// Der benannte Zielunterschied, beides: Master-Filter und Effekt unter dem Ziel
/// Schnittmix.
#[test]
fn zielunterschied_schnittmix_filter_und_echo_ist_gemessen_und_benannt() {
    vorschau_gegen_datei(Pult::BEIDES, Ziel::Schnittmix).erwarte_gefallen(&[
        "vorschau_gegen_datei_max_fehler",
        "vorschau_gegen_datei_rms_rest",
        "vorschau_hinter_dem_ende_der_datei",
    ]);
}

/// Master-Isolator (EQ) — der Mastermix ist die Vorschau: Tiefen +6 dB, Höhen −12 dB am Master; die Datei trägt
/// dieselbe Kennlinie wie das Pult, Frame für Frame innerhalb der Grenze, ohne Fahne (kein Effekt).
#[test]
fn null_master_isolator_mastermix_ist_die_vorschau() {
    vorschau_gegen_datei(Pult::ISOLATOR, Ziel::Mastermix).erwarte_bestanden();
}

/// Master-Hall — der Mastermix ist die Vorschau: Raum 0,5, Dämpfung 0,5, Send 1,0; die Datei trägt den Hall
/// samt Fahne (bis sie unter −60 dBFS fällt, höchstens zehn Sekunden), und hinter dem Ende der Datei liegt in der
/// Vorschau nichts mehr über der Schwelle der Fahne.
#[test]
fn null_master_hall_mastermix_ist_die_vorschau() {
    vorschau_gegen_datei(Pult::HALL, Ziel::Mastermix).erwarte_bestanden();
}

/// Master-Drive — der Mastermix ist die Vorschau: Ausgangsklang Saturator mit Drive 2,0 (die bewusst nichtlineare
/// Stufe); die Datei trägt dieselbe Kennlinie wie das Pult. Die Stufe ist nichtlinear, die Gleichheit gilt, weil
/// beide Wege denselben Mixer-Code in derselben Reihenfolge rechnen.
#[test]
fn null_master_drive_mastermix_ist_die_vorschau() {
    vorschau_gegen_datei(Pult::DRIVE, Ziel::Mastermix).erwarte_bestanden();
}

/// Die Kontrollen der drei Fälle: Unter dem Ziel Schnittmix trägt die Datei vom Pult nichts — die Vorschau
/// (durch das Pult) weicht von ihr ab. Das ist der benannte Zielunterschied und zugleich der Beleg, dass das Pult
/// in den Fällen oben hörbar etwas tut: Wäre der Isolator, der Hall oder der Drive wirkungslos gestellt, bestünde
/// auch der Vergleich unter Mastermix, ohne etwas zu messen.
#[test]
fn zielunterschied_schnittmix_master_isolator_ist_gemessen_und_benannt() {
    vorschau_gegen_datei(Pult::ISOLATOR, Ziel::Schnittmix).erwarte_gefallen(&[
        "vorschau_gegen_datei_max_fehler",
        "vorschau_gegen_datei_rms_rest",
    ]);
}

#[test]
fn zielunterschied_schnittmix_master_hall_ist_gemessen_und_benannt() {
    vorschau_gegen_datei(Pult::HALL, Ziel::Schnittmix).erwarte_gefallen(&[
        "vorschau_gegen_datei_max_fehler",
        "vorschau_gegen_datei_rms_rest",
        "vorschau_hinter_dem_ende_der_datei",
    ]);
}

#[test]
fn zielunterschied_schnittmix_master_drive_ist_gemessen_und_benannt() {
    vorschau_gegen_datei(Pult::DRIVE, Ziel::Schnittmix).erwarte_gefallen(&[
        "vorschau_gegen_datei_max_fehler",
        "vorschau_gegen_datei_rms_rest",
    ]);
}
