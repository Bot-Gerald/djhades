//! Eine neutrale Naht bekommt keine 5-ms-Mindesthülle: Die Engine leitet die Naht aus den Clips ab
//! (`schnitt::naehte`, die Zwillingsfunktion von `naehte()` der Fläche) und legt eine Kette neutraler Nähte als
//! einen Clip (`schnitt::lege_ketten_zusammen`).
//!
//! Die Hülle sitzt dann nur an den Außenkanten der Kette. Eingeschaltet wird sie von der Fläche mit dem Feld
//! `tonhoeheHalbtoene` an den Clips.

use std::path::{Path, PathBuf};

use super::ergebnis::{Ergebnis, melde_gefallene};
use super::export::{lies_zurueck, neuer_ordner, schreibe_quelle};
use super::fixtures::{Fixture, q04_sweep, q04_ton};
use super::messung::{dbfs, differenz, rms, schlimmer, verhaeltnis_db};
use super::vertrag::{NULL_MAX_FEHLER, NULL_RMS_REST_DBFS, RATE_HAUPT};
use crate::schnitt::{
    self, Auftrag, Beschreibung, Bitformat, Clip, Dither, Exportwunsch, Format, HUELLE_MS, Stueck,
    TonhoeheModus, lege_ketten_zusammen,
};

const RATE: u32 = RATE_HAUPT;
/// 120 BPM: ein Takt sind zwei Sekunden.
const TEMPO: f64 = 120.0;
/// Die Fläche und der ganze Clip: ein Takt.
const FRAMES: usize = 96_000;
/// Die Nahtzone um einen Schnitt: die Hülle (5 ms) und zwei Frames Rand.
const ZONE: usize = 240 + 2;
/// Das Fenster, in dem der Pegel auf dem Schnitt gemessen wird: 1 ms.
const PEGEL_FENSTER: usize = 48;

fn je_takt() -> f64 {
    schnitt::samples_je_takt(TEMPO, RATE).expect("ein brauchbares Tempo")
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Material {
    /// Ein kontinuierlicher Ton, 997 Hz, −6 dBFS.
    Ton,
    /// Ein logarithmischer Sweep von 20 Hz bis 20 kHz über den ganzen Clip, −6 dBFS.
    Sweep,
}

impl Material {
    const ALLE: [Material; 2] = [Self::Ton, Self::Sweep];

    fn name(self) -> &'static str {
        match self {
            Self::Ton => "ton",
            Self::Sweep => "sweep",
        }
    }

    fn quelle(self) -> Fixture {
        match self {
            Self::Ton => q04_ton(RATE, FRAMES, 997.0, -6.0),
            Self::Sweep => q04_sweep(RATE, FRAMES, 20.0, 20_000.0, -6.0),
        }
    }
}

/// Ein Eingriff, der dem Orakel verborgen bleibt.
#[derive(Debug, Clone, Copy, PartialEq)]
enum Stoerung {
    Keine,
    /// Der Teil mit diesem Index beginnt einen Frame zu spät in seiner Quelle: ein echter
    /// Quellenversatz an der Naht, kein neutraler Schnitt.
    Quellenversatz(usize),
}

/// Ob die Teile so beschrieben sind, wie die Fläche es schickt.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Absicht {
    /// Mit `tonhoeheHalbtoene` an jedem Clip: Die Engine leitet die Naht ab und legt Ketten neutraler
    /// Nähte als einen Clip. Der Weg der Fläche, die das Feld schickt.
    Beschrieben,
    /// Ohne das Feld: Jede Naht ist unbekannt, jede Clipkante behält ihre Hülle.
    Unbeschrieben,
}

/// Die Beschreibung, die die Fläche zu einem Clip schickt: Pegel, Dehnung, Polarität, Zeitlage und
/// Tonhöhe, ungefaltet — hier die Werte eines unveränderten Clips (alles neutral), mit der Quellstelle des
/// Clips selbst.
fn beschreibung_zu(c: &Clip) -> Beschreibung {
    Beschreibung {
        quelle_start_s: c.quelle_start_s,
        gain: c.gain,
        dehnung: c.dehnung,
        polaritaet: false,
        versatz_ms: 0.0,
        tonhoehe_halbtoene: 0.0,
        tonhoehe_modus: TonhoeheModus::Geschwindigkeit,
    }
}

/// Die Clips als Stücke, wie die Nutzlast der Fläche sie liefert — beschrieben oder nicht.
fn stuecke(clips: Vec<Clip>, absicht: Absicht) -> Vec<Stueck> {
    clips
        .into_iter()
        .map(|clip| Stueck {
            beschreibung: (absicht == Absicht::Beschrieben).then(|| beschreibung_zu(&clip)),
            clip,
        })
        .collect()
}

/// Derselbe Weg wie in `ws::schnitt_clips_vom_draht`: Stücke durch die Kettenbildung, heraus kommt
/// die Clipliste, die Bounce, Export und Abspielkopf mischen.
fn lege(clips: Vec<Clip>, absicht: Absicht, tempo: f64) -> Vec<Clip> {
    lege_ketten_zusammen(stuecke(clips, absicht), tempo)
}

// ── Der Auftrag: ganz und geteilt ───────────────────────────────────────────────────

fn clip(pfad: &Path, start: usize, ende: usize, spur: usize, quelle_s: f64) -> Clip {
    Clip {
        pfad: pfad.to_path_buf(),
        // Auf einem ganzen Frame: `lage_in_samples` rundet `start_takt · je_takt` und findet `start`.
        start_takt: start as f64 / je_takt(),
        laenge_takte: (ende - start) as f64 / je_takt(),
        quelle_start_s: quelle_s,
        gain: 1.0,
        spur,
        // Keine gewollte Blende: 0 heißt nicht „hart“, die 5-ms-Hülle bleibt der Boden.
        einblend_takte: 0.0,
        ausblend_takte: 0.0,
        einblend_kurve: None,
        ausblend_kurve: None,
        dehnung: 1.0,

        lokaler_warp: None,
    }
}

fn auftrag(clips: Vec<Clip>) -> Auftrag {
    Auftrag {
        tempo: TEMPO,
        abtastrate: RATE,
        clips,
        spuren: Vec::new(),
        master_db: 0.0,
    }
}

/// Die Grenzen der Teile in Frames: `stellen` Schnitte ergeben `stellen + 1` Teile, jeder so lang wie
/// die anderen (±1 Frame), von 0 bis `FRAMES`.
fn grenzen(stellen: usize) -> Vec<usize> {
    (0..=stellen + 1)
        .map(|k| FRAMES * k / (stellen + 1))
        .collect()
}

/// Auf die Speichergenauigkeit des Modells: sechs Nachkommastellen (`rund` in `ui/js/schnitt-modell.js`).
/// Alle Werte, die die Fläche schickt, liegen auf diesem Raster — und nur dann ist „exakt
/// angrenzend“ (`luecke == 0`) eine Aussage: Ein Takt mit sieben Stellen liegt gelegentlich genau auf der
/// Hälfte der Rundung und trennt die Naht um 1e-6 Takt, was die Fläche nie schickt.
fn rund6(x: f64) -> f64 {
    (x * 1e6).round() / 1e6
}

/// Sekunden je Takt bei [`TEMPO`] (vier Schläge).
fn sekunden_je_takt() -> f64 {
    4.0 * 60.0 / TEMPO
}

/// Ein Schnitt, wie die Fläche ihn rechnet (`teilStuecke` in `ui/js/schnitt-modell.js`): `links` und
/// `rechts` auf sechs Stellen, der hintere Teil beginnt bei `rund(start + links)`, und seine Quellstelle ist
/// die des Ursprungs plus die Quellspanne des vorderen Teils, gerundet (ohne Tempo-Angleich). An der frischen
/// Kante steht auf beiden Seiten keine Blende — wer teilt, hat dort nie eine gesetzt.
fn teile_einmal(c: &Clip, schnitt_takt: f64) -> (Clip, Clip) {
    let links = rund6(schnitt_takt - c.start_takt);
    let rechts = rund6(c.laenge_takte - links);
    let mut vorne = c.clone();
    vorne.laenge_takte = links;
    vorne.ausblend_takte = 0.0;
    vorne.ausblend_kurve = None;
    let mut hinten = c.clone();
    hinten.start_takt = rund6(c.start_takt + links);
    hinten.laenge_takte = rechts;
    hinten.quelle_start_s = rund6(c.quelle_start_s + rund6(links * sekunden_je_takt()));
    hinten.einblend_takte = 0.0;
    hinten.einblend_kurve = None;
    (vorne, hinten)
}

/// Ein unveränderter Clip, an den inneren Grenzen (in Frames) nacheinander geteilt. Die Quelle
/// bleibt unberührt.
fn teile_clip(ganz: &Clip, grenzen: &[usize]) -> Vec<Clip> {
    let mut teile = Vec::with_capacity(grenzen.len() - 1);
    let mut rest = ganz.clone();
    for &g in &grenzen[1..grenzen.len() - 1] {
        let (vorne, hinten) = teile_einmal(&rest, rund6(g as f64 / je_takt()));
        teile.push(vorne);
        rest = hinten;
    }
    teile.push(rest);
    teile
}

/// Wie [`teile_clip`], mit der Quellstelle jedes Teils exakt auf seinem Frame: Start und Länge liegen
/// auf dem Raster der Fläche, die Quelle nicht. So misst die Matrix die Nahtzone und nicht die Rundung der
/// Quellstelle auf 1 µs (die hat einen eigenen Test).
fn teile_clip_exakt(ganz: &Clip, grenzen: &[usize]) -> Vec<Clip> {
    let mut teile = teile_clip(ganz, grenzen);
    for (teil, &frame) in teile.iter_mut().zip(grenzen) {
        teil.quelle_start_s = ganz.quelle_start_s + frame as f64 / f64::from(RATE);
    }
    teile
}

/// Beginnt Teil `k` einen Frame zu spät in seiner Quelle? (Die Störung der Kontrolle.)
fn versetze(teile: &mut [Clip], stoerung: Stoerung) {
    if let Stoerung::Quellenversatz(k) = stoerung {
        teile[k].quelle_start_s += 1.0 / f64::from(RATE);
    }
}

/// Der ganze Clip auf `spuren` Spuren: je Spur ein Clip, Pegel je Spur `1 / spuren`.
fn ganz_auf_spuren(pfad: &Path, spuren: usize) -> Vec<Clip> {
    (0..spuren)
        .map(|spur| {
            let mut c = clip(pfad, 0, FRAMES, spur, 0.0);
            c.gain = 1.0 / spuren as f32;
            c
        })
        .collect()
}

/// S/T über alle Spuren: Jede Spur trägt ihren eigenen Clip, jeder wird an denselben Stellen geteilt,
/// beide Teile bleiben auf ihrer Spur. Spur für Spur steht in der Liste, wie die Fläche sie schickt.
fn teile_ueber_spuren(
    pfad: &Path,
    grenzen: &[usize],
    spuren: usize,
    stoerung: Stoerung,
) -> Vec<Clip> {
    ganz_auf_spuren(pfad, spuren)
        .iter()
        .flat_map(|ganz| {
            let mut teile = teile_clip_exakt(ganz, grenzen);
            versetze(&mut teile, stoerung);
            teile
        })
        .collect()
}

fn teile_verteilt(pfad: &Path, grenzen: &[usize], spuren: usize, stoerung: Stoerung) -> Vec<Clip> {
    let mut teile = teile_clip_exakt(&clip(pfad, 0, FRAMES, 0, 0.0), grenzen);
    versetze(&mut teile, stoerung);
    for (k, teil) in teile.iter_mut().enumerate() {
        teil.spur = k % spuren;
    }
    teile
}

#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Aufbau {
    /// Der Weg der Fläche (S/T über alle Spuren): jede Spur ihr eigener Clip, überall geteilt.
    JedeSpurGeteilt,
    /// Ein Clip, reihum auf die Spuren verteilt — keine Naht im Sinne des Vertrags (Kontrolle).
    Verteilt,
}

impl Aufbau {
    /// Die Referenz: derselbe Inhalt ungeteilt.
    fn ganz(self, pfad: &Path, spuren: usize) -> Vec<Clip> {
        match self {
            Self::JedeSpurGeteilt => ganz_auf_spuren(pfad, spuren),
            Self::Verteilt => vec![clip(pfad, 0, FRAMES, 0, 0.0)],
        }
    }

    /// Die Teile an den `grenzen`.
    fn teile(self, pfad: &Path, grenzen: &[usize], spuren: usize, stoerung: Stoerung) -> Vec<Clip> {
        match self {
            Self::JedeSpurGeteilt => teile_ueber_spuren(pfad, grenzen, spuren, stoerung),
            Self::Verteilt => teile_verteilt(pfad, grenzen, spuren, stoerung),
        }
    }
}

// ── Messen ──────────────────────────────────────────────────────────────────────────

/// Ob ein Frame in einer Nahtzone liegt (±[`ZONE`] um irgendeinen inneren Schnitt).
fn in_zone(frame: usize, grenzen: &[usize]) -> bool {
    grenzen[1..grenzen.len() - 1]
        .iter()
        .any(|&b| frame + ZONE >= b && frame < b + ZONE)
}

/// Die größte Abweichung außerhalb aller Nahtzonen, beide Seiten.
fn abweichung_ausserhalb(geteilt: &[f32], ganz: &[f32], grenzen: &[usize]) -> f64 {
    let mut m = 0.0f64;
    for frame in 0..FRAMES.min(geteilt.len() / 2).min(ganz.len() / 2) {
        if in_zone(frame, grenzen) {
            continue;
        }
        for seite in 0..2 {
            let i = frame * 2 + seite;
            m = m.max((f64::from(geteilt[i]) - f64::from(ganz[i])).abs());
        }
    }
    m
}

/// Der tiefste Pegel auf einem Schnitt, im 1-ms-Fenster, gegen den Ganzclip, in dB (linker Kanal).
/// 0 dB heißt: kein Loch.
fn pegelloch_db(geteilt: &[f32], ganz: &[f32], grenzen: &[usize]) -> f64 {
    let links = |pcm: &[f32], von: usize| -> Vec<f32> {
        (von..von + PEGEL_FENSTER).map(|f| pcm[f * 2]).collect()
    };
    grenzen[1..grenzen.len() - 1]
        .iter()
        .map(|&b| {
            let von = b - PEGEL_FENSTER / 2;
            verhaeltnis_db(rms(&links(geteilt, von)), rms(&links(ganz, von)))
        })
        .fold(f64::MAX, f64::min)
}

/// Der größte Schritt zwischen zwei benachbarten Frames (linker Kanal) — die Zahl, die der vorhandene
/// Test benutzt, um zu zeigen, dass die Naht kein Sprung ist.
fn nachbarschritt(pcm: &[f32]) -> f64 {
    (1..pcm.len() / 2)
        .map(|f| (f64::from(pcm[f * 2]) - f64::from(pcm[(f - 1) * 2])).abs())
        .fold(0.0, f64::max)
}

const M_FRAMES: &str = "framezahl_gleich_dem_ganzclip";
const M_ABWEICHUNG: &str = "max_abweichung_gegen_den_ganzclip";
const M_AUSSERHALB: &str = "max_abweichung_ausserhalb_der_nahtzonen";

/// Ein Fall: derselbe Clip ganz und an `stellen` Stellen auf `spuren` Spuren geteilt (`aufbau`), beide
/// durch den Bounce, verglichen. Die Teile gehen als Stücke durch die Kettenbildung (`absicht`), genau
/// wie die Nutzlast der Fläche in `ws::schnitt_clips_vom_draht`.
fn seam_01(
    material: Material,
    stellen: usize,
    spuren: usize,
    stoerung: Stoerung,
    absicht: Absicht,
    aufbau: Aufbau,
) -> Ergebnis {
    let zusatz = if aufbau == Aufbau::Verteilt {
        "_Verteilt"
    } else {
        ""
    };
    let mut e = Ergebnis::neu(
        "SEAM-01",
        &format!(
            "{}_{stellen}_stellen_{spuren}_spuren_{stoerung:?}_{absicht:?}{zusatz}",
            material.name()
        ),
        &format!("NAHT-SEAM-BOUNCE-{}-{RATE}", material.name().to_uppercase()),
    )
    .exportweg("NAHT");
    let q = material.quelle();
    e.lauf(RATE, 2, spuren, "bounce", FRAMES, &[]);
    e.quelle(&q.name, &q.hash_hex());
    let grenzen = grenzen(stellen);
    e.ereignis(
        0,
        &format!(
            "Ganzclip gegen {} Teile an den Frames {:?} auf {spuren} Spur(en) ({aufbau:?}), ohne Blende, ohne Verschiebung, {absicht:?}",
            stellen + 1,
            grenzen[1..grenzen.len() - 1].iter().take(8).collect::<Vec<_>>()
        ),
    );
    if let Stoerung::Quellenversatz(k) = stoerung {
        e.ereignis(
            grenzen[k],
            &format!("Störung: Teil {k} beginnt einen Frame zu spät in seiner Quelle"),
        );
    }

    let ordner = neuer_ordner(&format!("probe-{}-{stellen}-{spuren}", material.name()));
    let pfad: PathBuf = ordner.join("quelle.wav");
    schreibe_quelle(&pfad, &q);
    let ganz = schnitt::rendere(&auftrag(aufbau.ganz(&pfad, spuren)))
        .expect("der Ganzclip muss sich rendern lassen");
    let geteilt = schnitt::rendere(&auftrag(lege(
        aufbau.teile(&pfad, &grenzen, spuren, stoerung),
        absicht,
        TEMPO,
    )))
    .expect("der geteilte Clip muss sich rendern lassen");

    // Der Referenzlauf lebt: In der Mitte des Ganzclips (Frame 48 000, weit von jeder Hülle) steht
    // Signal. Ein Nulltest ohne Signal ist grün und sagt nichts.
    e.pruefe_min(
        "ganzclip_lebt_rms",
        rms(&ganz.pcm[FRAMES - 2_000..FRAMES + 2_000]),
        0.01,
        "",
    );
    e.pruefe_gleich(
        M_FRAMES,
        geteilt.frames as f64,
        ganz.frames as f64,
        "Frames",
    );
    let d = differenz(&geteilt.pcm, &ganz.pcm);
    e.pruefe_max(M_ABWEICHUNG, d.max_fehler, NULL_MAX_FEHLER, "");
    e.protokoll(
        "max_abweichung_liegt_bei_frame",
        (d.max_bei / 2) as f64,
        "Frames",
    );
    let ausserhalb = abweichung_ausserhalb(&geteilt.pcm, &ganz.pcm, &grenzen);
    e.pruefe_max(M_AUSSERHALB, ausserhalb, NULL_MAX_FEHLER, "");
    if stellen > 0 {
        let loch = pegelloch_db(&geteilt.pcm, &ganz.pcm, &grenzen);
        e.protokoll(
            "pegelloch_tiefster_pegel_auf_dem_schnitt_gegen_den_ganzclip_db",
            loch,
            "dB",
        );
        e.protokoll("nachbarschritt_geteilt", nachbarschritt(&geteilt.pcm), "");
        e.protokoll("nachbarschritt_ganz", nachbarschritt(&ganz.pcm), "");
    }
    e.protokoll("huelle_ms_am_schnitt", HUELLE_MS, "ms");
    e.protokoll("spitze_ganz", dbfs(f64::from(ganz.spitze)), "dBFS");
    e
}

/// Beide Materialien, ein Fall der Matrix — als beschriebene Stücke, der Weg der Fläche.
fn seam_matrix(stellen: usize, spuren: usize) {
    let mut gefallen = Vec::new();
    for material in Material::ALLE {
        seam_01(
            material,
            stellen,
            spuren,
            Stoerung::Keine,
            Absicht::Beschrieben,
            Aufbau::JedeSpurGeteilt,
        )
        .sammle(&mut gefallen);
    }
    melde_gefallene(&gefallen);
}

/// Für die Hörmappe: derselbe Clip an `stellen` Stellen geteilt. Rückgabe: beide Ausgänge, Stereo verschachtelt,
/// 48 kHz, 2 s (`unbeschrieben`, `beschrieben`). Der Test-Build rechnet über denselben Weg wie die Matrix
/// (`schnitt::rendere` mit `lege_ketten_zusammen`).
pub(super) fn hoermappe_nahtpaar(sweep: bool, stellen: usize) -> (Vec<f32>, Vec<f32>) {
    let material = if sweep {
        Material::Sweep
    } else {
        Material::Ton
    };
    let q = material.quelle();
    let grenzen = grenzen(stellen);
    let ordner = neuer_ordner(&format!("hoermappe-{}-{stellen}", material.name()));
    let pfad: PathBuf = ordner.join("quelle.wav");
    schreibe_quelle(&pfad, &q);
    let render = |absicht: Absicht| {
        schnitt::rendere(&auftrag(lege(
            Aufbau::JedeSpurGeteilt.teile(&pfad, &grenzen, 1, Stoerung::Keine),
            absicht,
            TEMPO,
        )))
        .expect("der geteilte Clip muss sich rendern lassen")
        .pcm
        .to_vec()
    };
    (render(Absicht::Unbeschrieben), render(Absicht::Beschrieben))
}

/// Ein Fall der Matrix als Test.
macro_rules! seam_fall {
    ($name:ident, $stellen:expr, $spuren:expr) => {
        #[test]
        fn $name() {
            seam_matrix($stellen, $spuren);
        }
    };
}

// ═════════════════════════════════════════════════════════════════════════════════════
//
// Geteilte Clips gegen den Ganzclip. Grenze: 1e-6, Framezahl gleich; ein Fall, der fällt, legt sein
// Ergebnis als JSON ab (`HADES_PROBE_ARTEFAKTE`).

seam_fall!(seam_01_bounce_1_stelle_1_spur, 1, 1);
seam_fall!(seam_01_bounce_8_stellen_1_spur, 8, 1);
seam_fall!(seam_01_bounce_64_stellen_1_spur, 64, 1);
seam_fall!(seam_01_bounce_1_stelle_8_spuren, 1, 8);
seam_fall!(seam_01_bounce_8_stellen_8_spuren, 8, 8);
seam_fall!(seam_01_bounce_64_stellen_8_spuren, 64, 8);

// ═════════════════════════════════════════════════════════════════════════════════════
// Kontrollfall und Kontrollen
// ═════════════════════════════════════════════════════════════════════════════════════

/// Kontrollfall, grün: Ein Clip, der nirgends geteilt ist (`stellen = 0`), ist bitgleich dem
/// Ganzclip, auf einer und auf acht Spuren. Der Messaufbau kann „ok“ sagen.
#[test]
fn seam_01_kontrolle_ungeteilt_ist_bitgleich_dem_ganzclip() {
    let mut gefallen = Vec::new();
    for material in Material::ALLE {
        for spuren in [1usize, 8] {
            seam_01(
                material,
                0,
                spuren,
                Stoerung::Keine,
                Absicht::Beschrieben,
                Aufbau::JedeSpurGeteilt,
            )
            .sammle(&mut gefallen);
        }
    }
    melde_gefallene(&gefallen);
}

/// Außerhalb der Nahtzonen stimmt der geteilte Clip — bis auf die Rundung der Quellstelle
/// (`quelle_start_s` ist ein Bruch von Sekunden; die Abweichung liegt weit unter 1e-6, in der Regel ist
/// es Bit für Bit gleich). Es ist die Grundlage der Kontrolle darunter: Die Hülle an der inneren Naht
/// fällt weg, das übrige Signal ändert sich nicht.
#[test]
fn seam_01_ausserhalb_der_nahtzonen_ist_der_geteilte_clip_dem_ganzclip_gleich() {
    for material in Material::ALLE {
        for (stellen, spuren) in [(1usize, 1usize), (8, 8), (64, 1), (64, 8)] {
            for absicht in [Absicht::Beschrieben, Absicht::Unbeschrieben] {
                for aufbau in [Aufbau::JedeSpurGeteilt, Aufbau::Verteilt] {
                    let e = seam_01(material, stellen, spuren, Stoerung::Keine, absicht, aufbau);
                    let ausserhalb = e
                        .wert(M_AUSSERHALB)
                        .expect("die Abweichung außerhalb steht im Ergebnis");
                    assert!(
                        ausserhalb <= NULL_MAX_FEHLER,
                        "{} mit {stellen} Stellen auf {spuren} Spuren ({absicht:?}, {aufbau:?}): außerhalb der Nahtzonen weicht der Teil um {ausserhalb} ab",
                        material.name()
                    );
                }
            }
        }
    }
}

/// Kontrolle: Ein echter Quellenversatz muss rot werden. Beginnt ein Teil einen Frame zu spät in
/// seiner Quelle, ist das kein neutraler Schnitt: Die Ableitung sieht den Quellsprung (20,8 µs gegen
/// die Toleranz 2 µs), trennt die Naht, und die Abweichung außerhalb der Nahtzonen schlägt an (bei 997
/// Hz um 0,065, beim Sweep je nach Stelle). Sie beweist, dass der Wegfall der Hülle an der inneren
/// Naht keinen Quellenversatz verschwinden lässt.
#[test]
fn seam_01_gegenprobe_echter_quellenversatz_macht_den_test_rot() {
    for material in Material::ALLE {
        for (stellen, spuren, teil) in [(8usize, 1usize, 3usize), (8, 8, 5), (64, 8, 30)] {
            seam_01(
                material,
                stellen,
                spuren,
                Stoerung::Quellenversatz(teil),
                Absicht::Beschrieben,
                Aufbau::JedeSpurGeteilt,
            )
            .erwarte_gefallen(&[M_AUSSERHALB]);
        }
    }
}

#[test]
fn ohne_beschreibung_bleibt_die_naht_wie_frueher() {
    for material in Material::ALLE {
        // Die Clipliste ist dieselbe (Debug-Ausgabe, jedes Feld).
        let ordner = neuer_ordner(&format!("gestern-{}", material.name()));
        let pfad: PathBuf = ordner.join("quelle.wav");
        schreibe_quelle(&pfad, &material.quelle());
        let g = grenzen(8);
        let roh = teile_ueber_spuren(&pfad, &g, 1, Stoerung::Keine);
        let ohne = lege(roh.clone(), Absicht::Unbeschrieben, TEMPO);
        assert_eq!(
            format!("{roh:?}"),
            format!("{ohne:?}"),
            "{}: ohne Beschreibung kommt die Clipliste unverändert zurück",
            material.name()
        );
        // Und der Render hat das Loch: Das Maß sieht, was ohne die Kettenbildung steht.
        let e = seam_01(
            material,
            8,
            1,
            Stoerung::Keine,
            Absicht::Unbeschrieben,
            Aufbau::JedeSpurGeteilt,
        );
        let abweichung = e.wert(M_ABWEICHUNG).expect("Abweichung");
        let loch = e
            .wert("pegelloch_tiefster_pegel_auf_dem_schnitt_gegen_den_ganzclip_db")
            .expect("Pegelloch");
        assert!(
            abweichung > 0.3,
            "{}: ohne Beschreibung muss die Hülle den Schnitt aufreißen, Abweichung {abweichung}",
            material.name()
        );
        assert!(
            loch < -20.0,
            "{}: ohne Beschreibung muss das Pegelloch stehen, gemessen {loch} dB",
            material.name()
        );
    }
}

/// Die Kontrolle des Messaufbaus für alle sechs Fälle (1, 8, 64 Stellen, eine und acht Spuren): Ohne
/// Beschreibung steht an jeder Naht das Loch — der Aufbau der Fläche (jede Spur geteilt, auf dem Raster)
/// sieht den Fehler. Ohne diesen Test bewiese ein grüner Fall der Matrix nur, dass der Aufbau nichts misst.
#[test]
fn ohne_beschreibung_haben_alle_sechs_faelle_ein_loch_an_der_naht() {
    for material in Material::ALLE {
        for (stellen, spuren) in [(1usize, 1usize), (8, 1), (64, 1), (1, 8), (8, 8), (64, 8)] {
            let e = seam_01(
                material,
                stellen,
                spuren,
                Stoerung::Keine,
                Absicht::Unbeschrieben,
                Aufbau::JedeSpurGeteilt,
            );
            let abweichung = e.wert(M_ABWEICHUNG).expect("Abweichung");
            let loch = e
                .wert("pegelloch_tiefster_pegel_auf_dem_schnitt_gegen_den_ganzclip_db")
                .expect("Pegelloch");
            println!(
                "MESSUNG ohne Beschreibung, {} mit {stellen} Stellen auf {spuren} Spuren: größte Abweichung {abweichung:.4}, Pegelloch {loch:.1} dB",
                material.name()
            );
            assert!(
                abweichung > 0.3,
                "{} mit {stellen} Stellen auf {spuren} Spuren: ohne Beschreibung muss die Hülle den Schnitt aufreißen, Abweichung {abweichung}",
                material.name()
            );
            assert!(
                loch < -20.0,
                "{} mit {stellen} Stellen auf {spuren} Spuren: ohne Beschreibung muss das Pegelloch stehen, gemessen {loch} dB",
                material.name()
            );
        }
    }
}

/// Ein Clip, der reihum auf die Spuren verteilt wird (Teil `k` auf Spur `k mod 8`), hat auf keiner Spur
/// Nachbarn, die sich berühren; die Spuren können verschieden eingestellt sein (Pegel, Panorama, Kette), und
/// die Engine weiß nicht, ob die Teile zusammengehören. Jedes Stück behält seine Hülle — das Loch bleibt,
/// auch mit Beschreibung.
#[test]
fn seam_01_gegenprobe_teile_verschiedener_spuren_sind_keine_naht() {
    for material in Material::ALLE {
        let e = seam_01(
            material,
            8,
            8,
            Stoerung::Keine,
            Absicht::Beschrieben,
            Aufbau::Verteilt,
        );
        let abweichung = e.wert(M_ABWEICHUNG).expect("Abweichung");
        let loch = e
            .wert("pegelloch_tiefster_pegel_auf_dem_schnitt_gegen_den_ganzclip_db")
            .expect("Pegelloch");
        assert!(
            abweichung > 0.3,
            "{}: Teile auf verschiedenen Spuren behalten ihre Hülle, Abweichung {abweichung}",
            material.name()
        );
        assert!(
            loch < -20.0,
            "{}: Das Pegelloch muss bleiben, gemessen {loch} dB",
            material.name()
        );
    }
}

// ── Kontrollen ohne neutrale Naht: Das Loch muss bleiben ────────────────────────────

/// Wie die rechte Hälfte eines in der Mitte geteilten Clips von der linken abweicht.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Variante {
    /// Nichts: ein neutraler Schnitt (die Kontrolle).
    Neutral,
    /// Dieselben Samples, aber eine andere Datei: echt getrennte Quellen.
    GetrennteQuelle,
    /// Ein absichtlicher Fade an der Naht: Ausblende links, 0,01 Takt = 960 Frames = 20 ms.
    AbsichtlicherFade,
    /// Eine andere Tonhöhe (+1 Halbton, nur die Absicht): Das Material ist dasselbe, die Behandlung nicht.
    AndereTonhoehe,
}

/// Rendert den Ganzclip und zwei Teile (Schnitt bei `FRAMES / 2`) in der `variante`, beschrieben wie die
/// Fläche es schickt. Gibt zurück: größte Abweichung gegen den Ganzclip, das Pegelloch auf dem Schnitt in
/// dB und die Zahl der Clips, die die Kettenbildung übrig lässt (1: eine Kette, 2: getrennt).
fn schnitt_in_der_mitte(variante: Variante) -> (f64, f64, usize) {
    let q = Material::Ton.quelle();
    let ordner = neuer_ordner(&format!("mitte-{variante:?}"));
    let pfad: PathBuf = ordner.join("quelle.wav");
    let pfad_b: PathBuf = ordner.join("quelle-b.wav");
    schreibe_quelle(&pfad, &q);
    schreibe_quelle(&pfad_b, &q);
    let mitte = FRAMES / 2;
    let ganz = schnitt::rendere(&auftrag(vec![clip(&pfad, 0, FRAMES, 0, 0.0)]))
        .expect("der Ganzclip muss sich rendern lassen");

    let mut links = clip(&pfad, 0, mitte, 0, 0.0);
    let mut rechts = clip(&pfad, mitte, FRAMES, 0, mitte as f64 / f64::from(RATE));
    let beschr_links = beschreibung_zu(&links);
    let mut beschr_rechts = beschreibung_zu(&rechts);
    match variante {
        Variante::Neutral => {}
        Variante::GetrennteQuelle => rechts.pfad = pfad_b,
        Variante::AbsichtlicherFade => links.ausblend_takte = 0.01,
        Variante::AndereTonhoehe => beschr_rechts.tonhoehe_halbtoene = 1.0,
    }
    let stuecke = vec![
        Stueck {
            clip: links,
            beschreibung: Some(beschr_links),
        },
        Stueck {
            clip: rechts,
            beschreibung: Some(beschr_rechts),
        },
    ];
    let clips = lege_ketten_zusammen(stuecke, TEMPO);
    let n = clips.len();
    let geteilt = schnitt::rendere(&auftrag(clips)).expect("die Teile müssen sich rendern lassen");
    assert_eq!(geteilt.frames, ganz.frames, "{variante:?}: gleich lang");
    let d = differenz(&geteilt.pcm, &ganz.pcm);
    let loch = pegelloch_db(&geteilt.pcm, &ganz.pcm, &[0, mitte, FRAMES]);
    (d.max_fehler, loch, n)
}

/// Die Kontrolle (ohne Abweichung) wird eine Kette und hat kein Loch: Ohne sie bewiese keine
/// Kontrolle etwas.
#[test]
fn gegenproben_ohne_neutrale_naht_behalten_ihr_loch_die_kontrolle_nicht() {
    let (abweichung, loch, n) = schnitt_in_der_mitte(Variante::Neutral);
    assert_eq!(n, 1, "die Kontrolle ist eine Kette");
    assert!(
        abweichung <= NULL_MAX_FEHLER,
        "die Kontrolle weicht um {abweichung} ab"
    );
    assert!(loch.abs() < 1e-3, "die Kontrolle hat ein Loch: {loch} dB");
    for variante in [
        Variante::GetrennteQuelle,
        Variante::AbsichtlicherFade,
        Variante::AndereTonhoehe,
    ] {
        let (abweichung, loch, n) = schnitt_in_der_mitte(variante);
        assert_eq!(n, 2, "{variante:?}: Die Naht darf keine Kette werden");
        assert!(
            abweichung > 0.3,
            "{variante:?}: Die Hülle muss den Schnitt aufreißen, Abweichung {abweichung}"
        );
        assert!(
            loch < -20.0,
            "{variante:?}: Das Pegelloch muss bleiben, gemessen {loch} dB"
        );
    }
}

// ── Krumme Tempi: Die Kette rundet gemeinsam ──────────────────────────────────────────

/// 133,5 bpm bei 44,1 kHz sind 79 280,9 Samples je Takt, und die Schnitte, die das Modell auf sechs Stellen
/// speichert, liegen nicht auf ganzen Frames. Einzeln gerundet haben die Stücke Frame-Lücken oder
/// Überlappungen an ihren Nähten — `Voraussetzung` unten zählt sie —, und die Quelle springt dort. Als
/// Kette ist es der ganze Clip: gleiche Framezahl, größte Abweichung ≤ 1e-6.
#[test]
fn eine_kette_bei_krummen_tempi_ist_der_ganze_clip() {
    const TEMPO_K: f64 = 133.5;
    const RATE_K: u32 = 44_100;
    let je_takt_k = schnitt::samples_je_takt(TEMPO_K, RATE_K).expect("ein brauchbares Tempo");
    let sek_je_takt = 4.0 * 60.0 / TEMPO_K;
    let q = q04_ton(RATE_K, RATE_K as usize * 3, 997.0, -6.0);
    let ordner = neuer_ordner("krumm");
    let pfad: PathBuf = ordner.join("quelle.wav");
    schreibe_quelle(&pfad, &q);

    // Der ganze Clip: Takt 0,3 bis 1,0, die Quelle ab 0,5 s — nichts davon liegt auf ganzen Frames.
    let (start, ende, quelle0) = (0.3f64, 1.0f64, 0.5f64);
    let teil = |von: f64, bis: f64| Clip {
        pfad: pfad.clone(),
        start_takt: von,
        laenge_takte: rund6(bis - von),
        // Wie das Modell sie speichert: auf sechs Stellen, mit der Dehnung 1.
        quelle_start_s: rund6(quelle0 + (von - start) * sek_je_takt),
        gain: 1.0,
        spur: 0,
        einblend_takte: 0.0,
        ausblend_takte: 0.0,
        einblend_kurve: None,
        ausblend_kurve: None,
        dehnung: 1.0,

        lokaler_warp: None,
    };
    let auftrag_k = |clips: Vec<Clip>| Auftrag {
        tempo: TEMPO_K,
        abtastrate: RATE_K,
        clips,
        spuren: Vec::new(),
        master_db: 0.0,
    };
    let schnitte = [start, 0.456_789, 0.612_345, 0.801_111, ende];
    let teile_k: Vec<Clip> = schnitte.windows(2).map(|w| teil(w[0], w[1])).collect();

    // Voraussetzung: Einzeln gerundet haben die Stücke an mindestens einer Naht eine Frame-Lücke oder
    // -Überlappung — sonst bewiese dieser Test nichts über die gemeinsame Rundung.
    let frames_von = |c: &Clip| {
        (
            (c.start_takt * je_takt_k).round() as i64,
            (c.laenge_takte * je_takt_k).round() as i64,
        )
    };
    let versatz: Vec<i64> = teile_k
        .windows(2)
        .map(|w| frames_von(&w[1]).0 - (frames_von(&w[0]).0 + frames_von(&w[0]).1))
        .collect();
    assert!(
        versatz.iter().any(|&v| v != 0),
        "Voraussetzung: Die einzeln gerundeten Stücke haben Frame-Lücken oder Überlappungen {versatz:?}"
    );

    let ganz = schnitt::rendere(&auftrag_k(vec![teil(start, ende)])).expect("Ganzclip");
    let kette = lege(teile_k.clone(), Absicht::Beschrieben, TEMPO_K);
    assert_eq!(kette.len(), 1, "fünf Stücke ohne Sprung sind eine Kette");
    let geteilt = schnitt::rendere(&auftrag_k(kette)).expect("Kette");
    assert_eq!(geteilt.frames, ganz.frames, "gleiche Framezahl");
    assert!(rms(&ganz.pcm[ganz.pcm.len() / 2..]) > 0.01, "der Clip lebt");
    let d = differenz(&geteilt.pcm, &ganz.pcm);
    assert!(
        d.max_fehler <= NULL_MAX_FEHLER,
        "die Kette weicht um {} vom ganzen Clip ab (bei Frame {}), Grenze {NULL_MAX_FEHLER}",
        d.max_fehler,
        d.max_bei / 2
    );

    // Kontrolle: Ohne Beschreibung sind es fünf Clips, jede Naht reißt ihr Loch, und die Frame-Lücken
    // stehen im Ergebnis.
    let einzeln = schnitt::rendere(&auftrag_k(lege(teile_k, Absicht::Unbeschrieben, TEMPO_K)))
        .expect("Einzelstücke");
    let d_einzeln = differenz(&einzeln.pcm, &ganz.pcm);
    assert!(
        d_einzeln.max_fehler > 0.1,
        "ohne Kette muss der Vergleich den Fehler sehen, Abweichung {}",
        d_einzeln.max_fehler
    );
}

// ── Der Rasterfehler der Quellstelle: Die Kette ist genauer als ihre Stücke ──────────

/// Die Kette trägt die Quellstelle nur einmal und ist darum genauer als ihre Stücke. Die Fläche speichert
/// `quelleStartS` jedes Stücks auf sechs Stellen (1 µs). Liest die Engine die Stücke einzeln, liegt jedes bis
/// 0,5 µs neben seiner wahren Quellstelle — bei 997 Hz eine Abweichung gegen den Ganzclip von einigen 1e-4, auch
/// außerhalb der Nahtzonen.
#[test]
fn die_kette_traegt_die_quellstelle_nur_einmal_und_ist_genauer_als_ihre_stuecke() {
    // Dieselben zwei Sekunden Ton wie `Material::Ton`, aber mit der Rate 44,1 kHz.
    let q = q04_ton(44_100, 88_200, 997.0, -6.0);
    let ordner = neuer_ordner("rasterquelle");
    let pfad: PathBuf = ordner.join("quelle.wav");
    schreibe_quelle(&pfad, &q);
    let g = grenzen(8);
    let ganz =
        schnitt::rendere(&auftrag(vec![clip(&pfad, 0, FRAMES, 0, 0.0)])).expect("der Ganzclip");
    // Die Teile genau wie die Fläche sie speichert: auch die Quellstelle auf sechs Stellen.
    let roh = teile_clip(&clip(&pfad, 0, FRAMES, 0, 0.0), &g);
    let kette = schnitt::rendere(&auftrag(lege(roh.clone(), Absicht::Beschrieben, TEMPO)))
        .expect("die Kette");
    let einzeln = schnitt::rendere(&auftrag(lege(roh, Absicht::Unbeschrieben, TEMPO)))
        .expect("die einzelnen Stücke");
    let kette_aussen = abweichung_ausserhalb(&kette.pcm, &ganz.pcm, &g);
    let einzeln_aussen = abweichung_ausserhalb(&einzeln.pcm, &ganz.pcm, &g);
    println!(
        "MESSUNG Rasterfehler der Quellstelle (997 Hz, 8 Stellen, Quelle auf 1 µs): \
         Kette {kette_aussen:.2e}, Stücke einzeln {einzeln_aussen:.2e} (außerhalb der Nahtzonen)"
    );
    assert!(
        kette_aussen <= NULL_MAX_FEHLER,
        "die Kette trägt die Quellstelle nur einmal und weicht um {kette_aussen} ab"
    );
    assert!(
        einzeln_aussen > 1e-5,
        "die einzeln gelesenen Stücke müssen den Rasterfehler der Quellstelle zeigen (Kontrolle des \
         Maßes), gemessen {einzeln_aussen}"
    );
}

#[test]
fn bei_gleicher_rate_rundet_der_leser_den_rasterfehler_weg() {
    let q = Material::Ton.quelle();
    let ordner = neuer_ordner("gleiche-rate");
    let pfad: PathBuf = ordner.join("quelle.wav");
    schreibe_quelle(&pfad, &q);
    let g = grenzen(8);
    let lauf = || {
        let ganz =
            schnitt::rendere(&auftrag(vec![clip(&pfad, 0, FRAMES, 0, 0.0)])).expect("der Ganzclip");
        let roh = teile_clip(&clip(&pfad, 0, FRAMES, 0, 0.0), &g);
        let einzeln = schnitt::rendere(&auftrag(lege(roh, Absicht::Unbeschrieben, TEMPO)))
            .expect("die einzelnen Stücke");
        (ganz.pcm, einzeln.pcm)
    };
    // Ohne die letzten zwei Frames.
    let innen = (FRAMES - 2) * 2;

    let (ganz, einzeln) = lauf();
    let neu_aussen = abweichung_ausserhalb(&einzeln, &ganz, &g);

    schnitt::MUTANT_LETZTER_FRAME.with(|z| z.set(true));
    let (ganz_alt, einzeln_alt) = lauf();
    schnitt::MUTANT_LETZTER_FRAME.with(|z| z.set(false));
    let alt_innen = abweichung_ausserhalb(&einzeln_alt[..innen], &ganz_alt[..innen], &g);
    let alt_aussen = abweichung_ausserhalb(&einzeln_alt, &ganz_alt, &g);

    println!(
        "MESSUNG gleiche Rate (48 kHz in 48 kHz, 997 Hz, 8 Stellen): im Betrieb {neu_aussen:.2e} überall; in der Kontrolle {alt_innen:.2e} bis zum drittletzten Frame und {alt_aussen:.2e} insgesamt"
    );
    assert!(
        neu_aussen <= NULL_MAX_FEHLER,
        "bei gleicher Rate rundet der Leser den Rasterfehler weg, gemessen {neu_aussen}"
    );
    assert!(
        alt_innen <= NULL_MAX_FEHLER,
        "auch in der Kontrolle liegt die Abweichung nicht im Inneren, gemessen {alt_innen}"
    );
    assert!(
        alt_aussen > 1e-5,
        "In der Kontrolle muss die Abweichung an den letzten Frames stehen, gemessen {alt_aussen}"
    );
}

const M_STEMS_ANZAHL: &str = "stems_je_klingender_spur_geteilt";
const M_GANZ_STEMS_ANZAHL: &str = "stems_je_klingender_spur_ganz";
const M_STEM_LEBT: &str = "ganzclip_stem_lebt_kleinster_rms";
const M_STEM_FRAMES: &str = "stems_mit_anderer_framezahl_als_der_ganzclip";
const M_STEM_ABWEICHUNG: &str = "stem_max_abweichung_gegen_den_ganzclip";
const M_STEM_RMS_REST: &str = "stem_rms_rest_gegen_den_ganzclip_dbfs";
const M_STEM_LOCH: &str = "stem_pegelloch_tiefster_pegel_auf_dem_schnitt_gegen_den_ganzclip_db";

/// Die Stems eines Auftrags durch den Exportweg (`schnitt::exportiere_mit_abbruch`, der Weg von
/// `schnittRendern`): Float32, kein Dither, keine Ratenwandlung, kein Master — der neutrale Export. Die
/// geschriebenen Dateien liest der Decoder des Projekts zurück, so wie ein erneuter Import sie läse; was die
/// Datei enthält, ist die Wahrheit. Rückgabe: je klingender Spur `(Spur, Stem)`, Stereo verschachtelt, nach
/// Spur geordnet.
fn stems_exportieren(clips: Vec<Clip>) -> Vec<(usize, Vec<f32>)> {
    // Ein Ordner je Lauf (`neuer_ordner`): `cargo test` läuft nebenläufig, und `export_ordner_umlenken` gilt
    // je Thread — jeder Lauf schreibt in seinen eigenen Ordner, der mit dem Lauf verschwindet.
    let ordner = neuer_ordner("stems-export");
    let _waechter = schnitt::export_ordner_umlenken(ordner.join("export"));
    let wunsch = Exportwunsch {
        wav_info: false,
        ordner_je_export: false,
        familie: false,
        name: "stem",
        format: Format::Wav,
        bereich: None,
        stems: true,
        stem_spuren: None,
        cue_sheet: false,
        marken: &[],
        zielrate: None,
        bitformat: Bitformat::Float32,
        dither: Dither::Aus,
        dither_seed: 0,
        namensvorlage: None,
        fahne: false,
        mastermix: None,
    };
    let dateien =
        schnitt::exportiere_mit_abbruch(&auftrag(clips), &wunsch, &mut || false, &mut |_| {})
            .expect("der Export mit Stems muss gelingen");
    let mut stems: Vec<(usize, Vec<f32>)> = dateien
        .iter()
        .filter_map(|datei| datei.spur.map(|spur| (spur, lies_zurueck(&datei.pfad).0)))
        .collect();
    stems.sort_by_key(|(spur, _)| *spur);
    stems
}

/// Ein Fall am Stem-Abgriff: derselbe Clip ganz und an `stellen` Stellen auf `spuren` Spuren geteilt (der Weg
/// der Fläche: jede Spur geteilt, Stücke durch die Kettenbildung), beide durch den Exportweg mit Stems — und
/// jeder Stem gegen den Stem des Ganzclips gehalten.
fn seam_stem(
    material: Material,
    stellen: usize,
    spuren: usize,
    stoerung: Stoerung,
    absicht: Absicht,
) -> Ergebnis {
    let mut e = Ergebnis::neu(
        "SEAM-01",
        &format!(
            "stem_{}_{stellen}_stellen_{spuren}_spuren_{stoerung:?}_{absicht:?}",
            material.name()
        ),
        &format!("NAHT-SEAM-STEM-{}-{RATE}", material.name().to_uppercase()),
    )
    .exportweg("NAHT");
    let q = material.quelle();
    e.lauf(RATE, 2, spuren, "export mit stems", FRAMES, &[]);
    e.quelle(&q.name, &q.hash_hex());
    let grenzen = grenzen(stellen);
    e.ereignis(
        0,
        &format!(
            "Stems des Ganzclips gegen die Stems von {} Teilen an den Frames {:?} auf {spuren} Spur(en), ohne Blende, ohne Verschiebung, {absicht:?}",
            stellen + 1,
            grenzen[1..grenzen.len() - 1]
                .iter()
                .take(8)
                .collect::<Vec<_>>()
        ),
    );
    if let Stoerung::Quellenversatz(k) = stoerung {
        e.ereignis(
            grenzen[k],
            &format!("Störung: Teil {k} jeder Spur beginnt einen Frame zu spät in seiner Quelle"),
        );
    }

    let ordner = neuer_ordner(&format!("stem-{}-{stellen}-{spuren}", material.name()));
    let pfad: PathBuf = ordner.join("quelle.wav");
    schreibe_quelle(&pfad, &q);
    let ganz = stems_exportieren(Aufbau::JedeSpurGeteilt.ganz(&pfad, spuren));
    let geteilt = stems_exportieren(lege(
        Aufbau::JedeSpurGeteilt.teile(&pfad, &grenzen, spuren, stoerung),
        absicht,
        TEMPO,
    ));

    // Der Referenzlauf lebt, und es sind die Stems da, die da sein müssen: Ein Nulltest ohne Signal oder
    // ohne Stem ist grün und sagt nichts.
    e.pruefe_gleich(
        M_GANZ_STEMS_ANZAHL,
        ganz.len() as f64,
        spuren as f64,
        "Stück",
    );
    e.pruefe_gleich(M_STEMS_ANZAHL, geteilt.len() as f64, spuren as f64, "Stück");
    let kleinster_rms = ganz
        .iter()
        .map(|(_, stem)| rms(&stem[FRAMES - 2_000..FRAMES + 2_000]))
        .fold(f64::MAX, f64::min);
    e.pruefe_min(M_STEM_LEBT, kleinster_rms, 0.01, "");

    let (mut falsche_laenge, mut fehler, mut rest, mut loch) =
        (0usize, 0.0f64, -120.0f64, f64::MAX);
    for ((_, g), (_, t)) in ganz.iter().zip(&geteilt) {
        falsche_laenge += usize::from(t.len() != g.len());
        let d = differenz(t, g);
        fehler = schlimmer(fehler, d.max_fehler);
        rest = schlimmer(rest, d.rms_rest_dbfs);
        if stellen > 0 {
            loch = loch.min(pegelloch_db(t, g, &grenzen));
        }
    }
    e.pruefe_gleich(M_STEM_FRAMES, falsche_laenge as f64, 0.0, "Stück");
    e.pruefe_max(M_STEM_ABWEICHUNG, fehler, NULL_MAX_FEHLER, "");
    e.pruefe_max(M_STEM_RMS_REST, rest, NULL_RMS_REST_DBFS, "dBFS");
    if stellen > 0 {
        e.protokoll(M_STEM_LOCH, loch, "dB");
    }
    e.protokoll("huelle_ms_am_schnitt", HUELLE_MS, "ms");
    e
}

/// Beide Materialien, ein Fall der Stem-Matrix — als beschriebene Stücke, der Weg der Fläche.
fn seam_stem_matrix(stellen: usize, spuren: usize) {
    let mut gefallen = Vec::new();
    for material in Material::ALLE {
        seam_stem(
            material,
            stellen,
            spuren,
            Stoerung::Keine,
            Absicht::Beschrieben,
        )
        .sammle(&mut gefallen);
    }
    melde_gefallene(&gefallen);
}

/// Ein Fall der Stem-Matrix als Test: dieselben sechs wie am Mix (1, 8 und 64 Stellen, eine und acht Spuren).
macro_rules! seam_stem_fall {
    ($name:ident, $stellen:expr, $spuren:expr) => {
        #[test]
        fn $name() {
            seam_stem_matrix($stellen, $spuren);
        }
    };
}

seam_stem_fall!(seam_01_stem_1_stelle_1_spur, 1, 1);
seam_stem_fall!(seam_01_stem_8_stellen_1_spur, 8, 1);
seam_stem_fall!(seam_01_stem_64_stellen_1_spur, 64, 1);
seam_stem_fall!(seam_01_stem_1_stelle_8_spuren, 1, 8);
seam_stem_fall!(seam_01_stem_8_stellen_8_spuren, 8, 8);
seam_stem_fall!(seam_01_stem_64_stellen_8_spuren, 64, 8);

/// Kontrollfall, grün: Ein Clip, der nirgends geteilt ist (`stellen = 0`), hat an jedem Stem denselben
/// Klang wie der Ganzclip — Bit für Bit, auf einer und auf acht Spuren. Der Messaufbau kann „ok“ sagen: Ohne
/// ihn bewiese kein roter Stem unten etwas über die Naht.
#[test]
fn seam_01_stem_kontrolle_ungeteilt_ist_bitgleich_dem_ganzclip() {
    let mut gefallen = Vec::new();
    for material in Material::ALLE {
        for spuren in [1usize, 8] {
            seam_stem(material, 0, spuren, Stoerung::Keine, Absicht::Beschrieben)
                .sammle(&mut gefallen);
        }
    }
    melde_gefallene(&gefallen);
}

/// Kontrolle: Ein echter Quellenversatz muss am Stem rot werden. Beginnt ein Teil einen Frame zu spät in
/// seiner Quelle, ist das kein neutraler Schnitt (20,8 µs gegen die Toleranz 2 µs): Die Ableitung trennt die
/// Naht, und der Stem weicht vom Stem des Ganzclips ab — an der Abweichung und am RMS-Rest. Sie beweist,
/// dass der Stem-Abgriff die Naht wirklich misst und nicht nur „ok“ meldet.
#[test]
fn seam_01_stem_gegenprobe_echter_quellenversatz_macht_den_stem_rot() {
    for material in Material::ALLE {
        for (stellen, spuren, teil) in [(8usize, 1usize, 3usize), (8, 8, 5)] {
            seam_stem(
                material,
                stellen,
                spuren,
                Stoerung::Quellenversatz(teil),
                Absicht::Beschrieben,
            )
            .erwarte_gefallen(&[M_STEM_ABWEICHUNG, M_STEM_RMS_REST]);
        }
    }
}

/// Kontrolle: Ohne Beschreibung steht das Loch auch im Stem.
#[test]
fn seam_01_stem_gegenprobe_ohne_beschreibung_bleibt_das_loch_im_stem() {
    for material in Material::ALLE {
        for (stellen, spuren) in [(1usize, 1usize), (8, 8)] {
            let e = seam_stem(
                material,
                stellen,
                spuren,
                Stoerung::Keine,
                Absicht::Unbeschrieben,
            );
            let abweichung = e.wert(M_STEM_ABWEICHUNG).expect("Abweichung");
            let loch = e.wert(M_STEM_LOCH).expect("Pegelloch");
            // Das Material hat −6 dBFS (Amplitude 0,5), und jede Spur trägt `1 / spuren` davon: Die Hülle zieht den
            // Ton am Schnitt auf Null, die Abweichung erreicht also fast die Amplitude des Stems (gemessen
            // 0,476 bei einer Spur, 0,06 bei acht). Die Grenze ist die halbe Stem-Amplitude.
            let mindest_abweichung = 0.25 / spuren as f64;
            println!(
                "MESSUNG Stem ohne Beschreibung, {} mit {stellen} Stellen auf {spuren} Spuren: größte Abweichung {abweichung:.4}, Pegelloch {loch:.1} dB",
                material.name()
            );
            assert!(
                abweichung > mindest_abweichung,
                "{} mit {stellen} Stellen auf {spuren} Spuren: ohne Beschreibung muss die Hülle den Stem aufreißen (mehr als {mindest_abweichung}), Abweichung {abweichung}",
                material.name()
            );
            assert!(
                loch < -20.0,
                "{} mit {stellen} Stellen auf {spuren} Spuren: ohne Beschreibung muss das Pegelloch im Stem stehen, gemessen {loch} dB",
                material.name()
            );
            e.erwarte_gefallen(&[M_STEM_ABWEICHUNG, M_STEM_RMS_REST]);
        }
    }
}

// ── Selbsttests ─────────────────────────────────────────────────────────────────────

/// Prüft die Teile einer Spur: lückenlos und ohne Überlappung auf der Fläche, jeder an seiner Stelle der
/// Quelle — auf einem ganzen Frame — und mit Start und Länge auf dem Raster der Fläche (sechs Stellen).
fn pruefe_teile(teile: &[&Clip], wie: &str) {
    let mut ende = 0usize;
    for (k, c) in teile.iter().enumerate() {
        let start = (c.start_takt * je_takt()).round() as usize;
        let laenge = (c.laenge_takte * je_takt()).round() as usize;
        assert_eq!(
            start, ende,
            "{wie}: Teil {k} beginnt nicht, wo der vorige endet"
        );
        assert!(
            laenge >= 480,
            "{wie}: Teil {k} ist nur {laenge} Frames lang"
        );
        let quelle_frame = (c.quelle_start_s * f64::from(RATE)).round() as usize;
        assert_eq!(
            quelle_frame, start,
            "{wie}: Teil {k}: die Quelle liegt nicht auf der Fläche"
        );
        for wert in [c.start_takt, c.laenge_takte] {
            assert_eq!(
                rund6(wert),
                wert,
                "{wie}: Teil {k}: {wert} liegt nicht auf dem Raster"
            );
        }
        ende = start + laenge;
    }
    assert_eq!(
        ende, FRAMES,
        "{wie}: die Teile enden nicht am Ende des Clips"
    );
}

/// Die Teile liegen lückenlos und ohne Überlappung auf der Fläche, jeder an seiner Stelle der
/// Quelle — auf einem ganzen Frame, auf dem Raster der Fläche, in beiden Aufbauten.
#[test]
fn selbsttest_die_teile_decken_die_flaeche_lueckenlos_und_stimmen_mit_der_quelle() {
    let pfad = PathBuf::from("quelle.wav");
    for stellen in [0usize, 1, 8, 64] {
        let g = grenzen(stellen);
        assert_eq!(g.len(), stellen + 2);
        assert_eq!(g[0], 0);
        assert_eq!(g[stellen + 1], FRAMES);
        // S/T über alle Spuren: je Spur `stellen + 1` Teile, jede Spur für sich lückenlos, Pegel 1/8.
        let clips = teile_ueber_spuren(&pfad, &g, 8, Stoerung::Keine);
        assert_eq!(clips.len(), (stellen + 1) * 8);
        for spur in 0..8 {
            let teile: Vec<&Clip> = clips.iter().filter(|c| c.spur == spur).collect();
            assert_eq!(teile.len(), stellen + 1);
            pruefe_teile(&teile, &format!("Spur {spur}, {stellen} Stellen"));
            assert!(teile.iter().all(|c| c.gain == 0.125), "Pegel je Spur 1/8");
        }
        // Reihum verteilt: ein Clip, alle Teile hintereinander, Teil `k` auf Spur `k mod 8`.
        let clips = teile_verteilt(&pfad, &g, 8, Stoerung::Keine);
        assert_eq!(clips.len(), stellen + 1);
        let alle: Vec<&Clip> = clips.iter().collect();
        pruefe_teile(&alle, &format!("verteilt, {stellen} Stellen"));
        for (k, c) in clips.iter().enumerate() {
            assert_eq!(c.spur, k % 8);
        }
    }
    // Der Quellenversatz verschiebt genau einen Teil um genau einen Frame.
    let g = grenzen(8);
    let sauber = teile_ueber_spuren(&pfad, &g, 1, Stoerung::Keine);
    let versetzt = teile_ueber_spuren(&pfad, &g, 1, Stoerung::Quellenversatz(3));
    for (k, (a, b)) in sauber.iter().zip(&versetzt).enumerate() {
        let d = (b.quelle_start_s - a.quelle_start_s) * f64::from(RATE);
        if k == 3 {
            assert!((d - 1.0).abs() < 1e-6, "Teil 3 um {d} Frames versetzt");
        } else {
            assert_eq!(d, 0.0, "Teil {k} darf sich nicht bewegen");
        }
    }
}

/// Die Nahtzonen und das Pegelloch werden dort gefunden, wo ein Loch ist, und nirgends sonst.
#[test]
fn selbsttest_pegelloch_und_nahtzone_finden_ein_loch() {
    let g = grenzen(1);
    let ganz: Vec<f32> = (0..FRAMES * 2)
        .map(|i| if i % 2 == 0 { 0.5 } else { -0.5 })
        .collect();
    let mut geteilt = ganz.clone();
    // Ein Loch von 100 Frames auf dem Schnitt (Frame 48 000).
    for f in 47_950..48_050 {
        geteilt[f * 2] = 0.0;
        geteilt[f * 2 + 1] = 0.0;
    }
    assert!(in_zone(48_000, &g) && in_zone(47_800, &g) && !in_zone(40_000, &g));
    assert_eq!(
        abweichung_ausserhalb(&geteilt, &ganz, &g),
        0.0,
        "das Loch liegt in der Zone"
    );
    assert!(pegelloch_db(&geteilt, &ganz, &g) < -40.0);
    assert!(
        pegelloch_db(&ganz, &ganz, &g).abs() < 1e-9,
        "ohne Loch 0 dB"
    );
    // Ein Fehler außerhalb der Zone wird dagegen als solcher gezählt.
    let mut weit = ganz.clone();
    weit[40_000 * 2] = 0.4;
    assert!((abweichung_ausserhalb(&weit, &ganz, &g) - 0.1).abs() < 1e-6);
}
