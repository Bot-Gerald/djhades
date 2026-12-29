//! Der Prüfling ist der echte Callback (`sitzung`). Das Material geht über den Abspielkopf des Schnitts hinein: Er
//! gibt seine Blöcke 1:1 aus, die Summe ist dann die Quelle selbst — Q06 bis Q08 mit Pegeln weit über der Decke — und
//! nichts davor (Deck-Isolator, Interpolation) verändert Phase und Spitze des Signals, das die Ausgangsstufe sieht.
//! Das Orakel für den Eingang ist so die Fixture, nicht der Prüfling.
//!
//! | Ort | Was dort steht |
//! |---|---|
//! | `nach_summenregler` | der Eingang der Ausgangsstufe — dort misst die Telemetrie `vor_peak` |
//! | `nach_master` | der Ausgang — dort messen `nach_peak`, Sample- und True-Peak der Telemetrie; das hört das Gerät |
//!
//! Der Eingang der Stufe muss die Quelle sein (≤ 1e-6).

use std::ops::Range;

use super::abgriff::Abgriffstelle;
use super::ergebnis::{Ergebnis, melde_gefallene};
use super::fixtures::{
    Fixture, ISP_FAKTOR, faktor_aus_dbfs, mehrton_hf_b, q04_ton, q05, q06_isp, q07_kicks,
};
use super::messung::{
    dbfs, differenz, erwartete_stille, max_abs, rms, schlimmer, seite, spektrum, true_peak_kausal,
    verhaeltnis_db,
};
use super::sitzung::{Aufbau, Aufnahme, Blockplan, Eingriff, Lauf, Sitzung};
use super::vertrag::{
    CLIP_ANZEIGE_FEHLER, CLIP_DECKE_TOLERANZ, CLIP_TRUE_PEAK_UEBER_DB, CLIP_TRUE_PEAK_UNTER_DB,
    NULL_MAX_FEHLER, RATE_HAUPT, RATEN, SUM_STILL_DBFS,
};
use crate::audio::master::{Mastermodus, Masterqualitaet};
use crate::commands::AudioBefehl;

/// Länge eines Laufs in Sekunden.
const LAUF_S: f64 = 1.0;
/// Ab hier gilt ein Lauf als eingeschwungen (die Hülle des Abspielkopfs, die Anstiegsrampe des
/// Schutzes und die Blende der Stufe sind lange vorbei).
const AB_S: f64 = 0.4;
/// Die Decke der Masterstufe im Grundschutz: −1 dBFS. Wie `MASTER_DECKE` in `tests.rs` bewusst
/// eine eigene Zahl und nicht `master::DECKE`: Ändert sich das Produkt, soll der Test es
/// zeigen und nicht mitlaufen.
const GRUNDSCHUTZ_DECKE: f64 = 0.891;
/// Die Limiterstufen 1 bis 6 in dB unter der Decke. Eine eigene Liste aus demselben Grund.
const STUFEN_DB: [f64; 6] = [0.0, 3.0, 6.0, 9.0, 12.0, 15.0];
/// Der Eingang zählt für die abgeleitete Absenkung erst ab diesem Anteil der Eingangsspitze (darunter
/// teilt man Rundung durch fast Null).
const GAIN_SCHWELLE: f32 = 0.1;
/// Länge des Spektralfensters für den Fremdton (Zweierpotenz).
const FFT_N: usize = 16_384;

fn frames_aus(rate: u32, sekunden: f64) -> usize {
    (f64::from(rate) * sekunden).round() as usize
}

fn beide(spur: &[super::abgriff::Frame]) -> (Vec<f32>, Vec<f32>) {
    (seite(spur, 0), seite(spur, 1))
}

/// Die Decke der Stufe im Grundschutz (0 und 1) und mit Limiterstufe 2 bis 6.
fn decke_fuer(limiter: u8) -> f64 {
    let index = usize::from(limiter.saturating_sub(1)).min(5);
    GRUNDSCHUTZ_DECKE * faktor_aus_dbfs(-STUFEN_DB[index])
}

// ── Zustände und Läufe ──────────────────────────────────────────────────────────────

/// Der Zustand der Ausgangsstufe, wie ihn die Oberfläche einstellt.
#[derive(Debug, Clone, Copy, PartialEq)]
struct Stufe {
    modus: Mastermodus,
    /// Linearer Faktor 1,0 bis 15,85 (0 bis +24 dB).
    drive: f32,
    qualitaet: Masterqualitaet,
    limiter: u8,
}

impl Stufe {
    const GRUNDSCHUTZ: Self = Self {
        modus: Mastermodus::Transparent,
        drive: 1.0,
        qualitaet: Masterqualitaet::Standard,
        limiter: 0,
    };

    fn mit(modus: Mastermodus, drive: f32) -> Self {
        Self {
            modus,
            drive,
            ..Self::GRUNDSCHUTZ
        }
    }

    fn befehle(self) -> Vec<AudioBefehl> {
        vec![
            AudioBefehl::MasterAusgang(self.modus, self.drive, self.qualitaet),
            AudioBefehl::LimiterSetzen(self.limiter),
        ]
    }

    /// Ob der Ausgang die verzögerte Summe mal einem glatten Gain ist: nur im Transparent-Modus.
    fn ist_transparent(self) -> bool {
        self.modus == Mastermodus::Transparent
    }
}

fn modus_kurz(m: Mastermodus) -> &'static str {
    match m {
        Mastermodus::Transparent => "TRANSPARENT",
        Mastermodus::Saturator => "SATURATOR",
        Mastermodus::Clipper => "CLIPPER",
        Mastermodus::Legacy => "LEGACY",
    }
}

fn pipeline_id(rate: u32, s: Stufe) -> String {
    let mut id = format!("CLIP-CB-G2-{}", modus_kurz(s.modus));
    if s.qualitaet == Masterqualitaet::Oversampled4x {
        id.push_str("-4X");
    }
    if s.limiter > 0 {
        id.push_str(&format!("-L{}", s.limiter));
    }
    format!("{id}-{rate}")
}

/// Ein Lauf über den Abspielkopf des Schnitts: Die Quelle ist die Summe, die Stufe steht auf `start`,
/// `vorweg` sind zusätzliche Befehle im zeitlosen Setup, `eingriffe` liegen auf ihren Frames.
fn lauf_ueber_schnitt(
    quelle: &Fixture,
    start: Stufe,
    vorweg: Vec<AudioBefehl>,
    eingriffe: Vec<Eingriff>,
) -> Aufnahme {
    let mut s = Sitzung::neu(Aufbau::stereo(quelle.rate));
    s.schnitt_quelle(quelle);
    let mut setup = vec![
        AudioBefehl::SchnittFrames(quelle.frames() as u64),
        AudioBefehl::SchnittPlay(true),
    ];
    setup.extend(start.befehle());
    setup.extend(vorweg);
    s.befehle_anwenden(setup);
    let plan = Blockplan::fest(480);
    s.lauf(Lauf {
        frames: quelle.frames(),
        aktive_kanaele: 2,
        blockplan: &plan,
        eingriffe,
    })
}

/// Der Kopf jedes Ergebnisses: Rate, Gerät, Blockplan, Länge, tatsächliche Blockverteilung.
fn kopf(e: &mut Ergebnis, a: &Aufnahme) {
    e.lauf(
        a.aufbau.rate,
        a.aufbau.geraet_kanaele,
        2,
        "fest-480",
        a.frames,
        &a.bloecke,
    );
    for (frame, name) in &a.ereignisse {
        e.ereignis(*frame, name);
    }
}

/// War es ein ehrlicher Lauf des Produktionswegs, und ist der Abgriff `nach_master` der Ort, an dem
/// das Gerät hört (Bit für Bit)?
fn pruefe_lauf(e: &mut Ergebnis, a: &Aufnahme) {
    e.pruefe_wahr(
        "rekorder_hat_jeden_frame_und_alle_spuren_sind_gleich_lang",
        a.rekorder.frames() == a.frames && a.rekorder.pruefe_laengen().is_ok(),
        &format!(
            "Rekorder {} Frames, Lauf {} Frames; {:?}",
            a.rekorder.frames(),
            a.frames,
            a.rekorder.pruefe_laengen().err()
        ),
    );
    e.pruefe_gleich(
        "callbacks_gleich_bloecke",
        a.callbacks as f64,
        a.bloecke.len() as f64,
        "",
    );
    e.pruefe_gleich(
        "nicht_endliche_werte_im_geraetepuffer",
        a.nicht_endlich as f64,
        0.0,
        "",
    );
    e.pruefe_gleich(
        "aufnahme_verworfen",
        a.aufnahme_verworfen as f64,
        0.0,
        "Samples",
    );
    let (nl, nr) = beide(a.rekorder.summe(Abgriffstelle::NachMaster));
    let (gl, gr) = a.master();
    e.pruefe_wahr(
        "geraetepuffer_ist_nach_master_bitgleich",
        differenz(&gl, &nl).bitgleich && differenz(&gr, &nr).bitgleich,
        "Gerätekanal 1/2 gegen den Abgriff nach der Ausgangsstufe",
    );
}

// ── Messen ──────────────────────────────────────────────────────────────────────────

/// Der Gain der Stufe, aus den Abgriffen abgeleitet: Der Ausgang ist der um `leitung` Frames
/// verzögerte Eingang mal Gain, also `gain[n] = aus[n + leitung] / ein[n]` — nur dort, wo der Eingang
/// über der Schwelle liegt. Kein Messzweig des Produkts, nur die beiden Abgriffe.
fn gain_ableiten(ein: &[f32], aus: &[f32], leitung: usize, schwelle: f32) -> Vec<Option<f32>> {
    (0..ein.len().saturating_sub(leitung))
        .map(|n| (ein[n].abs() > schwelle).then(|| aus[n + leitung] / ein[n]))
        .collect()
}

#[derive(Debug, Clone, Copy)]
struct Absenkung {
    kleinster: f64,
    /// In wie vielen Frames des Bereichs der Gain um mehr gesprungen ist, als die Anstiegsrampe des
    /// Schutzes erzeugen kann: das Netz greift, die Sofortklemme.
    netz_frames: usize,
    /// Der größte Schritt zwischen zwei Frames im Bereich — protokolliert.
    groesster_schritt: f64,
}

/// Die Anstiegsrampe des Schutzes senkt höchstens um `(1 − kleinster) / leitung` je Frame
/// (`attack_schritt = (gain − ziel) / laenge`), das Abklingen (Release, 100 ms) um höchstens
/// 2,3·10⁻⁴ je Frame (bei 44,1 kHz). Das Fünftausendstel als Zuschlag deckt beides; mehr ist ein Sprung.
///
/// Der kleinste Gain und die Schranke stehen für den ganzen Lauf; gezählt wird im `bereich`.
fn absenkung(ein: &[f32], aus: &[f32], leitung: usize, bereich: Range<usize>) -> Absenkung {
    let schwelle = GAIN_SCHWELLE * ein.iter().fold(0.0f32, |a, x| a.max(x.abs()));
    let gain = gain_ableiten(ein, aus, leitung, schwelle);
    let kleinster = gain
        .iter()
        .flatten()
        .fold(1.0f64, |a, &x| a.min(f64::from(x)));
    let grenze = (1.0 - kleinster) / leitung as f64 * 1.001 + 5e-4;
    let mut netz_frames = 0;
    let mut groesster = 0.0f64;
    let (von, bis) = (bereich.start.min(gain.len()), bereich.end.min(gain.len()));
    for paar in gain[von..bis.max(von)].windows(2) {
        if let [Some(a), Some(b)] = paar {
            let schritt = (f64::from(*b) - f64::from(*a)).abs();
            groesster = groesster.max(schritt);
            if schritt > grenze {
                netz_frames += 1;
            }
        }
    }
    Absenkung {
        kleinster,
        netz_frames,
        groesster_schritt: groesster,
    }
}

/// Der größte Schritt zwischen zwei benachbarten Frames, beide Seiten, im Bereich.
fn schritt_max(l: &[f32], r: &[f32], bereich: Range<usize>) -> f64 {
    let mut m = 0.0f64;
    for n in bereich.start.max(1)..bereich.end.min(l.len()).min(r.len()) {
        m = m
            .max((f64::from(l[n]) - f64::from(l[n - 1])).abs())
            .max((f64::from(r[n]) - f64::from(r[n - 1])).abs());
    }
    m
}

fn spitze_beide(spur: &(Vec<f32>, Vec<f32>), bereich: Range<usize>) -> f64 {
    schlimmer(max_abs(&spur.0[bereich.clone()]), max_abs(&spur.1[bereich]))
}

// ── Material ────────────────────────────────────────────────────────────────────────

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Signal {
    /// Q06: Inter-Sample-Peak, die wahre Spitze liegt 3,01 dB über jedem Sample.
    Isp,
    /// Q07: harte Kicks, rechts −0,37 davon.
    Kicks,
    /// Q08: vier Töne zwischen 9 und 19 kHz je Seite.
    MehrtonHf,
}

impl Signal {
    const ALLE: [Signal; 3] = [Self::Isp, Self::Kicks, Self::MehrtonHf];

    fn name(self) -> &'static str {
        match self {
            Self::Isp => "isp",
            Self::Kicks => "kicks",
            Self::MehrtonHf => "mehrton_hf",
        }
    }

    fn bauen(self, rate: u32, frames: usize, spitze: f32) -> Fixture {
        match self {
            Self::Isp => q06_isp(rate, frames, spitze),
            Self::Kicks => q07_kicks(rate, frames, spitze),
            Self::MehrtonHf => mehrton_hf_b(rate, frames, spitze),
        }
    }
}

/// Ein Eingriff, der dem Orakel verborgen bleibt — oder ein Fehler im Messort.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Stoerung {
    Keine,
    /// Die Anzeige wird gegen den Eingang der Stufe gehalten statt gegen ihren Ausgang: der
    /// falsche Abgriff. Auf einem Signal unter der Decke ist das dasselbe, darüber nicht.
    FalscherAbgriff,
    /// Der Summenregler steht heimlich auf diesem Wert in dB.
    VerdeckterSummenregler(f32),
    /// Die Stufe läuft heimlich im Modus Legacy ohne Limiter, das Orakel erwartet den Grundschutz.
    LegacyOhneLimiter,
    /// Auf den aufgenommenen Ausgang wird ein Gleichanteil gelegt (nur die Messfunktion, nicht der
    /// Prüfling): ein Sprung von dieser Höhe beim Wechsel.
    SprungImAusgang(f32),
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Der Abgriff am Master: Sample-Peak, True-Peak und Absenkung gegen die Anzeige
// ═════════════════════════════════════════════════════════════════════════════════════

const M_EINGANG: &str = "eingang_der_stufe_ist_die_quelle_max_fehler";
const M_DECKE: &str = "sample_peak_am_ausgang_hoechstens_decke";
const M_NACH_PEAK: &str = "anzeige_nach_peak_gleich_abgriff_nach_master";
const M_VOR_PEAK: &str = "anzeige_vor_peak_gleich_abgriff_nach_summenregler";
const M_SP_GEHALTEN: &str = "anzeige_sample_peak_gehalten_gleich_abgriff_nach_master";
const M_TP_GEHALTEN: &str = "anzeige_true_peak_gehalten_gleich_messung_am_abgriff_nach_master";
const M_BLOCK_GEHALTEN: &str = "anzeige_blockwerte_und_haltewerte_stimmen_ueberein";
const M_REDUKTION: &str = "anzeige_reduktion_gleich_aus_abgriffen_abgeleitet";
const M_NETZ: &str = "schutz_ohne_netz_greift_frames";
const M_ISP_UNTEN: &str = "isp_true_peak_gegen_analytische_spitze_untere_abweichung_db";
const M_ISP_OBEN: &str = "isp_true_peak_gegen_analytische_spitze_obere_abweichung_db";
const M_STEREO: &str = "stereoverhaeltnis_gehalten_max_fehler";

/// Der Fall: ein Signal bei einer Sample-Spitze durch eine Stufe, am Eingang und Ausgang gemessen und
/// gegen die Anzeige gehalten.
fn abgriff_fall(
    signal: Signal,
    spitze: f32,
    rate: u32,
    stufe: Stufe,
    stoerung: Stoerung,
) -> Ergebnis {
    let mut e = Ergebnis::neu(
        "CLIP-02",
        &format!("abgriff_{}_{spitze}_{stoerung:?}", signal.name()),
        &pipeline_id(rate, stufe),
    )
    .bereich("CLIP");
    let frames = frames_aus(rate, LAUF_S);
    let ab = frames_aus(rate, AB_S);
    let leitung = Aufbau::stereo(rate).leitung();
    let q = signal.bauen(rate, frames, spitze);
    e.quelle(&q.name, &q.hash_hex());
    e.ereignis(
        0,
        &format!(
            "Setup: {} über den Abspielkopf des Schnitts, Stufe {:?}",
            signal.name(),
            stufe
        ),
    );

    let (lauf_stufe, vorweg) = match stoerung {
        Stoerung::LegacyOhneLimiter => {
            e.ereignis(
                0,
                "Störung: Modus Legacy ohne Limiter, dem Orakel verborgen",
            );
            (Stufe::mit(Mastermodus::Legacy, 1.0), Vec::new())
        }
        Stoerung::VerdeckterSummenregler(db) => {
            e.ereignis(
                0,
                &format!("Störung: Summenregler {db:+} dB, dem Orakel verborgen"),
            );
            (stufe, vec![AudioBefehl::MasterGainDb(db)])
        }
        _ => (stufe, Vec::new()),
    };
    let a = lauf_ueber_schnitt(&q, lauf_stufe, vorweg, Vec::new());
    kopf(&mut e, &a);
    pruefe_lauf(&mut e, &a);

    // Die zwei Orte. Die Kontrolle „falscher Abgriff“ liest den Ausgang am Eingang.
    let ein = beide(a.rekorder.summe(Abgriffstelle::NachSummenregler));
    let aus = if stoerung == Stoerung::FalscherAbgriff {
        e.ereignis(
            0,
            "Störung: Der Ausgang wird am Eingang der Stufe gemessen (falscher Abgriff)",
        );
        ein.clone()
    } else {
        beide(a.rekorder.summe(Abgriffstelle::NachMaster))
    };
    let ganz = 0..frames;
    let fenster = ab..frames - leitung;

    // 1. Der Eingang der Stufe ist die Quelle.
    let (ql, qr) = (q.kanal(0), q.kanal(1));
    let d_ein = schlimmer(
        differenz(&ein.0[ab..], &ql[ab..]).max_fehler,
        differenz(&ein.1[ab..], &qr[ab..]).max_fehler,
    );
    e.pruefe_max(M_EINGANG, d_ein, NULL_MAX_FEHLER, "");

    // 2. Der Sample-Peak am Ausgang unter der Decke — über den ganzen Lauf.
    let decke = decke_fuer(stufe.limiter);
    let sp_aus = spitze_beide(&aus, ganz.clone());
    let sp_ein = spitze_beide(&ein, ganz.clone());
    e.pruefe_max(M_DECKE, sp_aus, decke + CLIP_DECKE_TOLERANZ, "");

    // 3. Jede Anzeige ist das, was am benannten Ort gemessen wird.
    let m = &a.master_messung;
    e.pruefe_max(
        M_NACH_PEAK,
        (f64::from(m.nach_peak_max) - sp_aus).abs(),
        CLIP_ANZEIGE_FEHLER,
        "",
    );
    e.pruefe_max(
        M_VOR_PEAK,
        (f64::from(m.vor_peak_max) - sp_ein).abs(),
        CLIP_ANZEIGE_FEHLER,
        "",
    );
    // Kausal, ohne den FIR-Schwanz zu leeren: Der Messzweig der Stufe läuft ohne Ende und kennt
    // keinen Schwanz; mit ihm erfände der Vergleich hinter dem letzten Frame eine Spitze.
    let tp = true_peak_kausal(&aus.0, &aus.1);
    e.pruefe_max(
        M_SP_GEHALTEN,
        schlimmer(
            (m.gehalten.sample_peak[0] - tp.sample_peak[0]).abs(),
            (m.gehalten.sample_peak[1] - tp.sample_peak[1]).abs(),
        ),
        CLIP_ANZEIGE_FEHLER,
        "",
    );
    e.pruefe_max(
        M_TP_GEHALTEN,
        schlimmer(
            (m.gehalten.true_peak[0] - tp.true_peak[0]).abs(),
            (m.gehalten.true_peak[1] - tp.true_peak[1]).abs(),
        ),
        CLIP_ANZEIGE_FEHLER,
        "",
    );
    e.pruefe_min(
        "true_peak_nie_unter_dem_sample_peak",
        tp.true_peak[0].min(tp.true_peak[1]),
        tp.sample_peak[0].min(tp.sample_peak[1]) - 1e-9,
        "",
    );
    // Block- und Haltewerte erzählen dasselbe, solange nie quittiert wird: Der größte Blockwert über
    // den Lauf ist der gehaltene Wert (beide Lebenszeiten rechnen auf denselben Samples).
    e.pruefe_max(
        M_BLOCK_GEHALTEN,
        [0usize, 1]
            .into_iter()
            .map(|s| {
                (m.sample_peak_block_max[s] - m.gehalten.sample_peak[s])
                    .abs()
                    .max((m.true_peak_block_max[s] - m.gehalten.true_peak[s]).abs())
            })
            .fold(0.0, f64::max),
        CLIP_ANZEIGE_FEHLER,
        "",
    );

    // 4. Die Absenkung — nur dort, wo der Ausgang die verzögerte Summe mal einem Gain ist.
    let ueber_decke = sp_ein > decke;
    let abs = absenkung(&ein.0, &aus.0, leitung, ab..frames);
    if stufe.ist_transparent() && stoerung != Stoerung::LegacyOhneLimiter {
        e.pruefe_max(
            M_REDUKTION,
            (f64::from(a.reduktion_max) - (1.0 - abs.kleinster)).abs(),
            1e-3,
            "",
        );
        e.pruefe_gleich(M_NETZ, abs.netz_frames as f64, 0.0, "Frames");
        if ueber_decke {
            e.pruefe_min(
                "schutz_hat_gegriffen_reduktion",
                f64::from(a.reduktion_max),
                1e-3,
                "",
            );
        } else {
            e.pruefe_max(
                "unter_der_decke_nichts_abgesenkt",
                f64::from(a.reduktion_max),
                0.0,
                "",
            );
            let d = schlimmer(
                differenz(&aus.0[leitung..], &ein.0[..frames - leitung]).max_fehler,
                differenz(&aus.1[leitung..], &ein.1[..frames - leitung]).max_fehler,
            );
            e.pruefe_max(
                "unter_der_decke_ausgang_ist_die_verzoegerte_summe_max_fehler",
                d,
                NULL_MAX_FEHLER,
                "",
            );
        }
    }
    e.protokoll("absenkung_kleinster_gain", abs.kleinster, "");
    e.protokoll(
        "absenkung_groesster_gainschritt_je_frame",
        abs.groesster_schritt,
        "",
    );

    // 5. Inter-Sample-Peak: der True-Peak am Ausgang gegen die analytische Spitze des Ausgangs.
    let tp_fenster = true_peak_kausal(&aus.0[fenster.clone()], &aus.1[fenster.clone()]);
    let sp_fenster = spitze_beide(&aus, fenster.clone());
    let tp_fenster_max = tp_fenster.true_peak[0].max(tp_fenster.true_peak[1]);
    if signal == Signal::Isp {
        let abweichung = verhaeltnis_db(tp_fenster_max, sp_fenster * ISP_FAKTOR);
        e.pruefe_min(M_ISP_UNTEN, abweichung, -CLIP_TRUE_PEAK_UNTER_DB, "dB");
        e.pruefe_max(M_ISP_OBEN, abweichung, CLIP_TRUE_PEAK_UEBER_DB, "dB");
    }

    // 6. Die Seiten der Kicks halten ihr Verhältnis (stereogekoppelter Schutz).
    if signal == Signal::Kicks && stufe.ist_transparent() && stoerung == Stoerung::Keine {
        let fehler = aus.0[fenster.clone()]
            .iter()
            .zip(&aus.1[fenster.clone()])
            .map(|(l, r)| (f64::from(*r) + 0.37 * f64::from(*l)).abs())
            .fold(0.0f64, f64::max);
        e.pruefe_max(M_STEREO, fehler, 1e-6, "");
    }

    e.protokoll("sample_peak_ausgang_dbfs", dbfs(sp_aus), "dBFS");
    e.protokoll("true_peak_ausgang_dbtp", dbfs(tp_fenster_max), "dBTP");
    e.protokoll(
        "true_peak_ueber_der_decke_db",
        verhaeltnis_db(tp_fenster_max, decke),
        "dB",
    );
    e.protokoll(
        "true_peak_ueber_dem_sample_peak_db",
        verhaeltnis_db(tp_fenster_max, sp_fenster),
        "dB",
    );
    e.protokoll("reduktion_anzeige", f64::from(a.reduktion_max), "");
    if signal == Signal::MehrtonHf {
        let spek = spektrum(&aus.0[ab..ab + FFT_N], f64::from(rate), FFT_N);
        let (fremd, bei_hz) = spek.groesster_fremdton(&[9_000.0, 13_000.0, 17_000.0, 19_000.0], 8);
        e.protokoll("groesster_fremdton_dbfs", dbfs(fremd), "dBFS");
        e.protokoll("groesster_fremdton_bei_hz", bei_hz, "Hz");
    }
    e
}

const SPITZEN: [f32; 3] = [0.8, 1.2, 4.0];

/// Der Grundschutz am Master, alle drei Raten, alle drei Signale, drei Pegel: Der Ausgang bleibt
/// unter der Decke, jede Anzeige stimmt mit dem Abgriff überein, die Absenkung ist die der Anzeige und
/// glatt, und der True-Peak des Inter-Sample-Signals liegt bei seiner analytischen Spitze.
#[test]
fn spitze_alle_raten_abgriff_am_master_isp_kicks_mehrton() {
    let mut gefallen = Vec::new();
    for rate in RATEN {
        for signal in Signal::ALLE {
            for spitze in SPITZEN {
                abgriff_fall(signal, spitze, rate, Stufe::GRUNDSCHUTZ, Stoerung::Keine)
                    .sammle(&mut gefallen);
            }
        }
    }
    melde_gefallene(&gefallen);
}

/// Saturator und Clipper mit Drive: Auch sie hängen hinter dem Spitzenschutz — der Sample-Peak bleibt
/// unter der Decke, und die Anzeigen stehen am richtigen Ort. (Die abgeleitete Absenkung gilt hier
/// nicht: Der Ausgang ist gefärbt, nicht die verzögerte Summe mal einem Gain.)
#[test]
fn spitze_saturator_und_clipper_abgriff_am_master() {
    let mut gefallen = Vec::new();
    for modus in [Mastermodus::Saturator, Mastermodus::Clipper] {
        for drive in [1.0f32, 4.0, 15.848_932] {
            for signal in Signal::ALLE {
                for spitze in [0.5f32, 1.5] {
                    abgriff_fall(
                        signal,
                        spitze,
                        RATE_HAUPT,
                        Stufe::mit(modus, drive),
                        Stoerung::Keine,
                    )
                    .sammle(&mut gefallen);
                }
            }
        }
    }
    melde_gefallene(&gefallen);
}

/// Kontrolle 1, falscher Abgriff: Wird die Anzeige gegen den Eingang der Stufe gehalten statt
/// gegen ihren Ausgang, schlagen `nach_peak` und die gehaltenen Spitzen an — sobald der Schutz greift.
/// Unter der Decke sind beide Orte dasselbe Signal, deshalb steht der Fall bei 1,2.
#[test]
fn spitze_gegenprobe_falscher_abgriff_macht_den_test_rot() {
    for signal in Signal::ALLE {
        abgriff_fall(
            signal,
            1.2,
            RATE_HAUPT,
            Stufe::GRUNDSCHUTZ,
            Stoerung::FalscherAbgriff,
        )
        .erwarte_gefallen(&[M_NACH_PEAK, M_SP_GEHALTEN, M_TP_GEHALTEN, M_DECKE]);
    }
}

/// Kontrolle 2, verdeckter Summenregler: −0,5 dB vor der Stufe, dem Orakel nicht gesagt.
#[test]
fn spitze_gegenprobe_verdeckter_summenregler_macht_den_test_rot() {
    abgriff_fall(
        Signal::Kicks,
        1.2,
        RATE_HAUPT,
        Stufe::GRUNDSCHUTZ,
        Stoerung::VerdeckterSummenregler(-0.5),
    )
    .erwarte_gefallen(&[M_EINGANG]);
}

/// Kontrolle 3, die Decke wird gemessen: Läuft die Stufe heimlich als Legacy ohne Limiter, hält
/// der Ausgang die −1 dBFS nicht — der Melder findet es an der Decke.
#[test]
fn spitze_gegenprobe_legacy_ohne_limiter_macht_den_test_rot() {
    abgriff_fall(
        Signal::Kicks,
        1.5,
        RATE_HAUPT,
        Stufe::GRUNDSCHUTZ,
        Stoerung::LegacyOhneLimiter,
    )
    .erwarte_gefallen(&[M_DECKE]);
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Der Grundschutz ist ein Sample-Peak-Schutz, kein True-Peak-Limiter
// ═════════════════════════════════════════════════════════════════════════════════════

/// Gebaut ist ein Sample-Peak-Schutz mit lesender True-Peak-Anzeige, und die Oberfläche beschriftet
/// beides getrennt. Die +0,018 dB (True-Peak 0,8929 über der Decke 0,8910 bei einem 1-kHz-Sinus,
/// dessen Spitze auf einem Sample liegt) sind die Schätzabweichung des 4×-Messzweigs — die wahre
/// Spitze der Rekonstruktion ist dort exakt die Sample-Spitze —, innerhalb der EBU-Toleranz
/// −0,4/+0,2 dB.
#[test]
fn spitze_b2_grundschutz_ist_ein_sample_schutz() {
    let rate = RATE_HAUPT;
    let frames = frames_aus(rate, LAUF_S);
    let ab = frames_aus(rate, AB_S);
    let leitung = Aufbau::stereo(rate).leitung();
    let fenster = ab..frames - leitung;
    let mut e = Ergebnis::neu(
        "CLIP-02",
        "b2_sample_schutz",
        &pipeline_id(rate, Stufe::GRUNDSCHUTZ),
    )
    .bereich("CLIP");

    // 1. Der Sinus mit der Spitze auf dem Sample (Periode 48 Frames, 1 kHz) — der Fall.
    let sinus = q05(rate, frames, 1, 1.2);
    e.quelle(&sinus.name, &sinus.hash_hex());
    let a = lauf_ueber_schnitt(&sinus, Stufe::GRUNDSCHUTZ, Vec::new(), Vec::new());
    kopf(&mut e, &a);
    let aus = beide(a.rekorder.summe(Abgriffstelle::NachMaster));
    let sp = spitze_beide(&aus, fenster.clone());
    let tp = true_peak_kausal(&aus.0[fenster.clone()], &aus.1[fenster.clone()]);
    let tp_max = tp.true_peak[0].max(tp.true_peak[1]);
    e.pruefe_max(
        "sinus_sample_peak_hoechstens_decke",
        sp,
        GRUNDSCHUTZ_DECKE + CLIP_DECKE_TOLERANZ,
        "",
    );
    // Der Schutz hat gegriffen und hält die Decke — nicht tiefer, sonst wäre er kein Grundschutz.
    e.pruefe_min(
        "sinus_sample_peak_erreicht_die_decke",
        sp,
        GRUNDSCHUTZ_DECKE - 1e-4,
        "",
    );
    let schaetzabweichung = verhaeltnis_db(tp_max, sp);
    e.pruefe_min(
        "sinus_true_peak_gegen_wahre_spitze_untere_abweichung_db",
        schaetzabweichung,
        -CLIP_TRUE_PEAK_UNTER_DB,
        "dB",
    );
    e.pruefe_max(
        "sinus_true_peak_gegen_wahre_spitze_obere_abweichung_db",
        schaetzabweichung,
        CLIP_TRUE_PEAK_UEBER_DB,
        "dB",
    );
    e.protokoll(
        "sinus_true_peak_ueber_der_decke_db_b2",
        verhaeltnis_db(tp_max, GRUNDSCHUTZ_DECKE),
        "dB",
    );
    e.protokoll("sinus_sample_peak", sp, "");
    e.protokoll("sinus_true_peak", tp_max, "");

    // 2. Das Inter-Sample-Signal: Samples auf der Decke, wahre Spitze 3 dB darüber.
    let isp = q06_isp(rate, frames, 1.2);
    e.quelle(&isp.name, &isp.hash_hex());
    let b = lauf_ueber_schnitt(&isp, Stufe::GRUNDSCHUTZ, Vec::new(), Vec::new());
    let aus_isp = beide(b.rekorder.summe(Abgriffstelle::NachMaster));
    let sp_isp = spitze_beide(&aus_isp, fenster.clone());
    let tp_isp = true_peak_kausal(&aus_isp.0[fenster.clone()], &aus_isp.1[fenster]);
    let tp_isp_max = tp_isp.true_peak[0].max(tp_isp.true_peak[1]);
    e.pruefe_max(
        "isp_sample_peak_hoechstens_decke",
        sp_isp,
        GRUNDSCHUTZ_DECKE + CLIP_DECKE_TOLERANZ,
        "",
    );
    e.pruefe_min(
        "isp_true_peak_liegt_klar_ueber_der_decke_kein_true_peak_limiter",
        tp_isp_max,
        GRUNDSCHUTZ_DECKE * 1.3,
        "",
    );
    e.pruefe_min(
        "isp_true_peak_ueber_0_dbtp_der_grundschutz_begrenzt_ihn_nicht",
        tp_isp_max,
        1.0,
        "",
    );
    let isp_abweichung = verhaeltnis_db(tp_isp_max, sp_isp * ISP_FAKTOR);
    e.pruefe_min(M_ISP_UNTEN, isp_abweichung, -CLIP_TRUE_PEAK_UNTER_DB, "dB");
    e.pruefe_max(M_ISP_OBEN, isp_abweichung, CLIP_TRUE_PEAK_UEBER_DB, "dB");
    e.protokoll("isp_true_peak_dbtp", dbfs(tp_isp_max), "dBTP");
    e.protokoll(
        "isp_true_peak_ueber_der_decke_db",
        verhaeltnis_db(tp_isp_max, GRUNDSCHUTZ_DECKE),
        "dB",
    );
    e.hinweis(
        "Sample-Peak-Schutz, kein True-Peak-Limiter; die Oberfläche zeigt Sample-Peak und \
         True-Peak (4×) getrennt. Der Unterschied am Sinus ist die Schätzabweichung des Messzweigs, \
         der am Inter-Sample-Signal ist echt.",
    );
    e.erwarte_bestanden();
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Limiterstufen wirken am Ausgang
// ═════════════════════════════════════════════════════════════════════════════════════

/// Eine Limiterstufe, von Anfang an: Der Ausgang bleibt unter ihrer Decke, die Anzeige stimmt, und
/// die Absenkung ist die der Anzeige.
fn limiterstufe(stufe_nr: u8, spitze: f32) -> Ergebnis {
    abgriff_fall(
        Signal::Kicks,
        spitze,
        RATE_HAUPT,
        Stufe {
            limiter: stufe_nr,
            ..Stufe::GRUNDSCHUTZ
        },
        Stoerung::Keine,
    )
}

#[test]
fn spitze_limiterstufen_0_bis_6_halten_ihre_decke() {
    let mut gefallen = Vec::new();
    for stufe_nr in 0..=6u8 {
        for spitze in [0.8f32, 1.5] {
            limiterstufe(stufe_nr, spitze).sammle(&mut gefallen);
        }
    }
    melde_gefallene(&gefallen);
}

/// Die Limiterstufe wechselt im Lauf: 0 → 3 → 6 (die Decke sinkt um 6 und 15 dB unter den
/// Grundschutz). Nach dem Gleiten (Blende 10 ms, Rampe 1,5 ms) liegt der Ausgang unter der neuen
/// Decke, davor unter der alten; und es entsteht kein Sprung.
#[test]
fn spitze_limiterstufe_im_lauf_wirkt_ohne_sprung() {
    let rate = RATE_HAUPT;
    let frames = frames_aus(rate, 1.0);
    let q = q07_kicks(rate, frames, 0.8);
    let mut e = Ergebnis::neu(
        "CLIP-02",
        "limiterstufe_im_lauf",
        &format!("CLIP-CB-G2-TRANSPARENT-WECHSEL-{rate}"),
    )
    .bereich("CLIP");
    e.quelle(&q.name, &q.hash_hex());
    let eingriffe = vec![
        Eingriff::neu(
            frames_aus(rate, 0.35),
            "Limiterstufe 3 (Decke −6 dB unter dem Grundschutz)",
            vec![AudioBefehl::LimiterSetzen(3)],
        ),
        Eingriff::neu(
            frames_aus(rate, 0.65),
            "Limiterstufe 6 (Decke −15 dB)",
            vec![AudioBefehl::LimiterSetzen(6)],
        ),
    ];
    let a = lauf_ueber_schnitt(&q, Stufe::GRUNDSCHUTZ, Vec::new(), eingriffe);
    kopf(&mut e, &a);
    pruefe_lauf(&mut e, &a);
    let aus = beide(a.rekorder.summe(Abgriffstelle::NachMaster));
    let ein = beide(a.rekorder.summe(Abgriffstelle::NachSummenregler));
    let leitung = Aufbau::stereo(rate).leitung();
    // Die drei Abschnitte; gemessen wird erst, wenn die Decke angekommen ist.
    for (name, von, bis, stufe_nr) in [
        ("stufe_0", 0.2, 0.35, 0u8),
        ("stufe_3", 0.5, 0.65, 3),
        ("stufe_6", 0.8, 1.0, 6),
    ] {
        let w = frames_aus(rate, von)..frames_aus(rate, bis);
        e.pruefe_max(
            &format!("{name}_sample_peak_hoechstens_decke"),
            spitze_beide(&aus, w.clone()),
            decke_fuer(stufe_nr) + CLIP_DECKE_TOLERANZ,
            "",
        );
        // In der eingeschwungenen Stufe greift das Netz nicht.
        let stufe_abs = absenkung(&ein.0, &aus.0, leitung, w);
        e.pruefe_gleich(
            &format!("{name}_{M_NETZ}"),
            stufe_abs.netz_frames as f64,
            0.0,
            "Frames",
        );
    }
    // Wie oft das Netz beim Gleiten der Decke selbst greift (die Rampe des Schutzes kennt eine
    // bewegte Decke nicht), steht nur im Protokoll.
    let abs = absenkung(&ein.0, &aus.0, leitung, frames_aus(rate, AB_S)..frames);
    e.protokoll(
        "netz_greift_frames_ueber_den_ganzen_lauf_mit_dem_gleiten_der_decke",
        abs.netz_frames as f64,
        "Frames",
    );
    e.pruefe_min(
        "absenkung_bis_stufe_6_mindestens_so_tief_wie_die_decke_verlangt",
        1.0 - abs.kleinster,
        1.0 - decke_fuer(6) / 0.8 - 0.02,
        "",
    );
    // Kein Sprung: Die Schritte im Ausgang bleiben unter dem, was die Kicks selbst erzeugen.
    let eingang = schritt_max(&ein.0, &ein.1, frames_aus(rate, AB_S)..frames);
    let ausgang = schritt_max(&aus.0, &aus.1, frames_aus(rate, AB_S)..frames);
    e.pruefe_max(
        "ausgang_groesster_schritt_hoechstens_der_des_eingangs",
        ausgang,
        eingang + 0.005,
        "",
    );
    e.protokoll("eingang_groesster_schritt", eingang, "");
    e.protokoll("ausgang_groesster_schritt", ausgang, "");
    e.erwarte_bestanden();
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Moduswechsel ohne Sprung
// ═════════════════════════════════════════════════════════════════════════════════════

/// Ein Übergang zwischen zwei Zuständen der Stufe.
#[derive(Debug, Clone, Copy)]
struct Wechsel {
    name: &'static str,
    von: Stufe,
    nach: Stufe,
}

/// Wann gewechselt wird, wie lang der Lauf ist, wie weit vor und nach dem Wechsel gemessen wird.
const WECHSEL_BEI_S: f64 = 0.5;
const WECHSEL_LAUF_S: f64 = 0.8;
const WECHSEL_VOR_FRAMES: usize = 480;
const WECHSEL_NACH_S: f64 = 0.12;
/// Der Schritt im Wechselfenster darf den größeren der beiden Zustände für sich um diesen Faktor
/// überschreiten — die Überblendung zweier stetiger Signale ist stetig, ihre Steigung die gewichtete.
const SPRUNG_FAKTOR: f64 = 1.25;
/// … und um diesen Betrag: der Weg der Blendgewichte (10 ms) mal der Unterschied der beiden Signale.
const SPRUNG_ZUSCHLAG: f64 = 0.005;

fn wechsel_tabelle() -> Vec<Wechsel> {
    let transparent = Stufe::GRUNDSCHUTZ;
    let saturator = Stufe::mit(Mastermodus::Saturator, 2.0);
    let clipper = Stufe::mit(Mastermodus::Clipper, 2.0);
    let legacy = Stufe::mit(Mastermodus::Legacy, 1.0);
    let saturator_4x = Stufe {
        qualitaet: Masterqualitaet::Oversampled4x,
        ..saturator
    };
    let stufe_3 = Stufe {
        limiter: 3,
        ..transparent
    };
    vec![
        Wechsel {
            name: "transparent_zu_saturator",
            von: transparent,
            nach: saturator,
        },
        Wechsel {
            name: "saturator_zu_clipper",
            von: saturator,
            nach: clipper,
        },
        Wechsel {
            name: "clipper_zu_legacy",
            von: clipper,
            nach: legacy,
        },
        Wechsel {
            name: "legacy_zu_transparent",
            von: legacy,
            nach: transparent,
        },
        Wechsel {
            name: "transparent_zu_limiterstufe_3",
            von: transparent,
            nach: stufe_3,
        },
        Wechsel {
            name: "limiterstufe_3_zu_transparent",
            von: stufe_3,
            nach: transparent,
        },
        Wechsel {
            name: "saturator_zu_saturator_4x",
            von: saturator,
            nach: saturator_4x,
        },
        Wechsel {
            name: "saturator_4x_zu_saturator",
            von: saturator_4x,
            nach: saturator,
        },
    ]
}

fn wechsel_lauf(quelle: &Fixture, von: Stufe, nach: Option<Stufe>) -> Aufnahme {
    let bei = frames_aus(quelle.rate, WECHSEL_BEI_S);
    let eingriffe = nach
        .map(|n| {
            vec![Eingriff::neu(
                bei,
                &format!(
                    "Wechsel auf {:?}/{:?}/Limiter {}",
                    n.modus, n.qualitaet, n.limiter
                ),
                n.befehle(),
            )]
        })
        .unwrap_or_default();
    lauf_ueber_schnitt(quelle, von, Vec::new(), eingriffe)
}

const M_SPRUNG: &str = "groesster_schritt_im_wechselfenster_hoechstens_die_der_zustaende";

fn wechsel(w: &Wechsel, stoerung: Stoerung) -> Ergebnis {
    let rate = RATE_HAUPT;
    let frames = frames_aus(rate, WECHSEL_LAUF_S);
    let bei = frames_aus(rate, WECHSEL_BEI_S);
    // Ein tiefer Ton bei −6 dBFS: Seine eigene Steigung ist klein (0,0115 je Frame), ein Sprung fällt auf.
    let q = q04_ton(rate, frames, 220.0, -6.0);
    let mut e = Ergebnis::neu(
        "CLIP-02",
        &format!("moduswechsel_{}_{stoerung:?}", w.name),
        &format!("CLIP-CB-G2-WECHSEL-{rate}"),
    )
    .bereich("CLIP");
    e.quelle(&q.name, &q.hash_hex());
    let gewechselt = wechsel_lauf(&q, w.von, Some(w.nach));
    let ref_von = wechsel_lauf(&q, w.von, None);
    let ref_nach = wechsel_lauf(&q, w.nach, None);
    kopf(&mut e, &gewechselt);
    pruefe_lauf(&mut e, &gewechselt);

    let (mut l, r) = beide(gewechselt.rekorder.summe(Abgriffstelle::NachMaster));
    if let Stoerung::SprungImAusgang(hoehe) = stoerung {
        e.ereignis(
            bei,
            &format!(
                "Störung: Gleichanteil {hoehe} im aufgenommenen Ausgang (nur die Messfunktion)"
            ),
        );
        for x in l.iter_mut().skip(bei) {
            *x += hoehe;
        }
    }
    let (vl, vr) = beide(ref_von.rekorder.summe(Abgriffstelle::NachMaster));
    let (nl, nr) = beide(ref_nach.rekorder.summe(Abgriffstelle::NachMaster));
    let fenster = bei - WECHSEL_VOR_FRAMES..(bei + frames_aus(rate, WECHSEL_NACH_S)).min(frames);

    // Beide Zustände für sich leben, sind eingeschwungen und erzeugen Schritte.
    e.pruefe_min("zustand_von_lebt_rms", rms(&vl[fenster.clone()]), 0.01, "");
    e.pruefe_min("zustand_nach_lebt_rms", rms(&nl[fenster.clone()]), 0.01, "");
    let schritt_von = schritt_max(&vl, &vr, fenster.clone());
    let schritt_nach = schritt_max(&nl, &nr, fenster.clone());
    let schritt_wechsel = schritt_max(&l, &r, fenster.clone());
    let grenze = SPRUNG_FAKTOR * schritt_von.max(schritt_nach) + SPRUNG_ZUSCHLAG;
    e.pruefe_max(M_SPRUNG, schritt_wechsel, grenze, "");
    e.protokoll("schritt_zustand_von", schritt_von, "");
    e.protokoll("schritt_zustand_nach", schritt_nach, "");
    e.protokoll("schritt_im_wechsel", schritt_wechsel, "");
    e.protokoll("grenze_fuer_den_schritt", grenze, "");

    // Die Anzeige sagt am Ende, wo die Stufe steht — und beim Qualitätswechsel hat sie gewechselt.
    e.pruefe_wahr(
        "anzeige_modus_am_ende_ist_der_zielmodus",
        gewechselt.master_modus == w.nach.modus,
        &format!(
            "Telemetrie meldet {:?}, Ziel {:?}",
            gewechselt.master_modus, w.nach.modus
        ),
    );
    let vierfach_soll = w.nach.qualitaet == Masterqualitaet::Oversampled4x
        && matches!(w.nach.modus, Mastermodus::Saturator | Mastermodus::Clipper);
    e.pruefe_wahr(
        "anzeige_oversampling_am_ende_ist_das_ziel",
        gewechselt.master_messung.oversampling_aktiv == vierfach_soll,
        &format!(
            "Telemetrie oversampling_aktiv {}, Ziel {vierfach_soll}",
            gewechselt.master_messung.oversampling_aktiv
        ),
    );
    e.pruefe_wahr(
        "anzeige_qualitaet_am_ende_ist_das_ziel",
        gewechselt.master_messung.qualitaet == w.nach.qualitaet,
        &format!(
            "Telemetrie meldet {:?}, Ziel {:?}",
            gewechselt.master_messung.qualitaet, w.nach.qualitaet
        ),
    );
    let qualitaet_wechselt = w.von.qualitaet != w.nach.qualitaet;
    e.pruefe_wahr(
        "anzeige_meldet_den_qualitaetswechsel_nur_wenn_einer_ist",
        (gewechselt.master_messung.qualitaetswechsel_bloecke > 0) == qualitaet_wechselt,
        &format!(
            "{} Blöcke mit Qualitätswechsel, Wechsel erwartet: {qualitaet_wechselt}",
            gewechselt.master_messung.qualitaetswechsel_bloecke
        ),
    );

    // Protokoll: die Delle im Pegel während der Überblendung (kein Sprung, aber hörbar).
    let kurz = 480usize;
    let mut tiefster = f64::MAX;
    let mut n = bei;
    while n + kurz <= fenster.end {
        tiefster = tiefster.min(rms(&l[n..n + kurz]));
        n += kurz / 4;
    }
    e.protokoll(
        "tiefster_pegel_im_wechsel_gegen_zustand_nach_db",
        verhaeltnis_db(tiefster, rms(&nl[fenster.clone()])),
        "dB",
    );
    e.hinweis(
        "Gate ist der Schritt zwischen zwei Frames (kein Klick). Die Delle im Pegel, die eine Überblendung \
         zweier um die Leitung versetzter Pfade (Legacy gegen Transparent) erzeugt, ist protokolliert und \
         nicht bewertet.",
    );
    e
}

#[test]
fn spitze_moduswechsel_ohne_sprung() {
    let mut gefallen = Vec::new();
    for w in wechsel_tabelle() {
        wechsel(&w, Stoerung::Keine).sammle(&mut gefallen);
    }
    melde_gefallene(&gefallen);
}

/// Kontrolle: Ein Gleichanteil von 0,1 im aufgenommenen Ausgang ab dem Wechselframe — ein Sprung,
/// wie ihn ein harter Moduswechsel erzeugte — lässt dieselbe Messfunktion anschlagen. Das ist die
/// Probe der Messung, nicht des Produkts: Ein Melder, der keinen Sprung findet, belegt nichts.
#[test]
fn spitze_gegenprobe_sprung_im_ausgang_macht_den_test_rot() {
    for w in wechsel_tabelle() {
        wechsel(&w, Stoerung::SprungImAusgang(0.1)).erwarte_gefallen(&[M_SPRUNG]);
    }
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Selbsttests der Bausteine
// ═════════════════════════════════════════════════════════════════════════════════════

/// Die Decken der Stufen stehen in der Reihe.
#[test]
fn selbsttest_decken_der_limiterstufen() {
    assert!((decke_fuer(0) - 0.891).abs() < 1e-12);
    assert!((decke_fuer(1) - 0.891).abs() < 1e-12);
    assert!((dbfs(decke_fuer(2) / 0.891) + 3.0).abs() < 1e-9);
    assert!((dbfs(decke_fuer(6) / 0.891) + 15.0).abs() < 1e-9);
    assert!(decke_fuer(200) == decke_fuer(6), "über 6 gilt Stufe 6");
}

/// Die abgeleitete Absenkung findet einen glatten Gain als glatt und einen springenden als
/// Sprung — und weiß, wann sie nichts sagen kann.
#[test]
fn selbsttest_absenkung_findet_rampe_und_sprung() {
    let leitung = 72usize;
    let n = 4_000usize;
    let ein: Vec<f32> = (0..n)
        .map(|i| if i % 2 == 0 { 1.0 } else { -1.0 })
        .collect();
    // Ein Gain, der in 72 Frames von 1,0 auf 0,5 fällt: genau die Rampe des Schutzes.
    let rampe = |i: usize| -> f32 {
        if i < 1_000 {
            1.0
        } else if i < 1_000 + leitung {
            1.0 - 0.5 * (i - 1_000) as f32 / leitung as f32
        } else {
            0.5
        }
    };
    let aus_rampe: Vec<f32> = (0..n)
        .map(|i| {
            if i < leitung {
                0.0
            } else {
                ein[i - leitung] * rampe(i - leitung)
            }
        })
        .collect();
    let glatt = absenkung(&ein, &aus_rampe, leitung, 0..n);
    assert!((glatt.kleinster - 0.5).abs() < 1e-6, "{glatt:?}");
    assert_eq!(glatt.netz_frames, 0, "die Rampe ist kein Sprung: {glatt:?}");
    // Dasselbe mit einem Sprung von 1,0 auf 0,5 in einem Frame: das Netz.
    let aus_sprung: Vec<f32> = (0..n)
        .map(|i| {
            if i < leitung {
                0.0
            } else {
                ein[i - leitung] * if i - leitung < 1_000 { 1.0 } else { 0.5 }
            }
        })
        .collect();
    let hart = absenkung(&ein, &aus_sprung, leitung, 0..n);
    assert_eq!(hart.netz_frames, 1, "ein Sprung ist einer: {hart:?}");
    assert!((hart.groesster_schritt - 0.5).abs() < 1e-6);
    // Ohne Absenkung: 1,0 und kein Netz.
    let aus_gleich: Vec<f32> = (0..n)
        .map(|i| if i < leitung { 0.0 } else { ein[i - leitung] })
        .collect();
    let nichts = absenkung(&ein, &aus_gleich, leitung, 0..n);
    assert_eq!(nichts.kleinster, 1.0);
    assert_eq!(nichts.netz_frames, 0);
}

#[test]
fn selbsttest_schritt_max_und_stille() {
    let l = [0.0f32, 0.1, 0.3, 0.3];
    let r = [0.0f32, -0.5, -0.5, -0.5];
    assert!((schritt_max(&l, &r, 0..4) - 0.5).abs() < 1e-6);
    assert!((schritt_max(&l, &r, 2..4) - 0.2).abs() < 1e-6);
    assert_eq!(schritt_max(&l, &r, 3..4), 0.0);
    // Stille wird als Stille erkannt.
    assert!(erwartete_stille(&[0.0; 16], 0..16, SUM_STILL_DBFS).ok);
}
