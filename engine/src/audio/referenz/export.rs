//! Der Exportweg als Referenz — nur Tests.
//!
//! Hier läuft nicht der Callback, sondern `schnitt::exportiere_mit_abbruch`: derselbe Weg, den
//! der Server für `schnittRendern` geht — Auftrag, Rendern, Fahne, Ratenwandlung, Zahlenformat,
//! Schreiben. Das Material kommt aus den Fixtures der Referenzaufnahme (Q03, Q05); die Quelle
//! ist eine kleine WAV, die der Test selbst anlegt und mit seinem Ordner wieder löscht.
//! Gelesen wird die geschriebene Datei mit dem Decoder des Projekts — also so, wie ein erneuter
//! Import sie läse. Was die Datei enthält, ist die Wahrheit; was die Engine darüber meldet,
//! wird daran gemessen.

use std::path::Path;
use std::sync::atomic::{AtomicUsize, Ordering};

use super::ergebnis::{Ergebnis, melde_gefallene};
use super::fixtures::{Fixture, q03, q05};
use super::messung::{differenz, kanal_aus, max_abs, rms_dbfs, summe_f32, true_peak};
use super::vertrag::{NULL_MAX_FEHLER, RATE_HAUPT, SEED};
use crate::audio::mastermix::Mastermix;
use crate::aufnahme::WavSchreiber;
use crate::decode;
use crate::schnitt::{
    self, Auftrag, Ausgabestand, Bitformat, Clip, Dither, Exportdatei, Exportwunsch, Format,
};
use crate::testordner::Testordner;

/// Die Rate des Auftrags und damit der Quellen.
const RATE: u32 = RATE_HAUPT;
/// Ein Takt bei 120 BPM und 48 kHz — zwei Sekunden, ein Clip. Auch `klangauftrag.rs` misst daran.
pub(super) const FRAMES: usize = 96_000;
/// Der Rand des Materials bleibt still: Die Ausklinghülle der Clipkanten berührt das
/// Signal so nie, und die Erwartung darf die Quelle selbst sein.
const RAND_FRAMES: usize = 4_800;
const SPITZEN: [f32; 5] = [0.5, 0.99, 1.01, 1.5, 4.0];

/// Das Material mit stillen Rändern: Seine Summe ist die Quelle, und eine Hülle an der
/// Clipkante ändert daran nichts.
fn mit_stillen_raendern(mut q: Fixture) -> Fixture {
    for n in (0..RAND_FRAMES).chain(FRAMES - RAND_FRAMES..FRAMES) {
        q.pcm[n * 2] = 0.0;
        q.pcm[n * 2 + 1] = 0.0;
    }
    q.name = format!("{} (erste und letzte {RAND_FRAMES} Frames still)", q.name);
    q
}

/// Q05 mit einer einzigen Spur: Die Summe erreicht `spitze`, und die Frames über dem Bereich
/// eines Zahlenformats lassen sich an der Quelle zählen, ohne dass der Export davon etwas
/// wüsste.
fn clip_quelle(spitze: f32) -> Fixture {
    mit_stillen_raendern(q05(RATE, FRAMES, 1, spitze))
}

/// Q03: Mehrton mit Rauschboden bei −14 dBFS Spitze — Material, das nicht auf dem Raster liegt und
/// bei dem das Dither etwas zu tun hat. Breitbandig und unter jeder Schwelle der Masterstufe: auch die
/// Fläche von `klangauftrag.rs`, an der ein Master-Filter zu hören ist.
pub(super) fn dither_quelle() -> Fixture {
    mit_stillen_raendern(q03(RATE, FRAMES, 0.2, SEED))
}

/// Schreibt die Quelle als Float32-WAV — der Weg, auf dem eine frühere Aufnahme oder ein
/// früherer Export (Float32) in den Schnitt zurückkommt. Auch `automation.rs` und `naht.rs`
/// brauchen ihn: Der Bounce liest seine Quellen von der Platte.
pub(super) fn schreibe_quelle(pfad: &Path, q: &Fixture) {
    let mut w = WavSchreiber::neu(pfad, q.rate, 2).expect("die Quell-WAV ließ sich nicht anlegen");
    for block in q.pcm.chunks(16_384) {
        w.schreibe(block)
            .expect("die Quell-WAV ließ sich nicht schreiben");
    }
    w.sichere().expect("die Quell-WAV ließ sich nicht sichern");
}

/// Was ein Exportlauf wünscht — dasselbe wie `Exportwunsch`, nur ohne die Teile, die der Test
/// nie ändert.
#[derive(Debug, Clone, Copy)]
pub(super) struct Optionen {
    format: Format,
    bits: Bitformat,
    dither: Dither,
    seed: u64,
    zielrate: Option<u32>,
    stems: bool,
    master_db: f32,
}

impl Optionen {
    /// Float32-WAV ohne Dither, mit der Zielrate — der Export, der nichts verändert ausser
    /// der Rate.
    pub(super) fn float32(zielrate: Option<u32>) -> Self {
        Self {
            format: Format::Wav,
            bits: Bitformat::Float32,
            dither: Dither::Aus,
            seed: 0,
            zielrate,
            stems: false,
            master_db: 0.0,
        }
    }

    fn von(format: &Zahlenformat, dither: Dither) -> Self {
        Self {
            format: format.datei,
            bits: format.bits,
            dither,
            seed: 0,
            zielrate: None,
            stems: false,
            master_db: 0.0,
        }
    }
}

/// Zählt die Läufe des Prozesses: Jeder bekommt seinen eigenen Ordner.
static LAUF_ZAEHLER: AtomicUsize = AtomicUsize::new(0);

/// Ein frischer Testordner mit eigener Nummer. `cargo test` läuft nebenläufig, und
/// `Testordner::neu` räumt einen gleichnamigen Ordner weg: Ein gemeinsamer Name ließe den ersten
/// fertigen Test den Nachbarn die Quellen unter den Füßen wegräumen. Auch `automation.rs` und
/// `naht.rs` legen ihre Quellen hier ab.
pub(super) fn neuer_ordner(praefix: &str) -> Testordner {
    let nummer = LAUF_ZAEHLER.fetch_add(1, Ordering::Relaxed);
    Testordner::neu(&format!("{praefix}-{nummer}"))
}

/// Ein Exportlauf: ein Testordner, ein Auftrag mit einem Clip je Quelle (Clip `n` liegt auf
/// Spur `n`, ohne Spurstufe), der Export.
pub(super) struct ExportLauf {
    /// Hält den Ordner am Leben, bis der Lauf zu Ende gelesen ist; sein Ende löscht alles.
    _ordner: Testordner,
    pub(super) dateien: Vec<Exportdatei>,
}

/// Exportiert Quellen, die als Fixture vorliegen: Sie werden zuerst als WAV in den Ordner des
/// Laufs geschrieben.
pub(super) fn exportiere(quellen: &[&Fixture], o: Optionen) -> ExportLauf {
    exportiere_mit_ziel(quellen, o, None)
}

/// Dasselbe mit einem Renderziel: `Some` ist der Mastermix mit diesem eingefrorenen Pult-Zustand,
/// `None` der Schnittmix.
pub(super) fn exportiere_mit_ziel(
    quellen: &[&Fixture],
    o: Optionen,
    mastermix: Option<&Mastermix>,
) -> ExportLauf {
    exportiere_aus(
        o,
        |ordner| {
            quellen
                .iter()
                .enumerate()
                .map(|(spur, q)| {
                    let pfad = ordner.join(format!("quelle-{spur}.wav"));
                    schreibe_quelle(&pfad, q);
                    pfad
                })
                .collect()
        },
        mastermix,
    )
}

/// Exportiert Dateien, die schon da sind — ein früherer Export als Quelle des nächsten.
fn exportiere_dateien(pfade: &[&Path], o: Optionen) -> ExportLauf {
    exportiere_aus(o, |_| pfade.iter().map(|p| p.to_path_buf()).collect(), None)
}

fn exportiere_aus(
    o: Optionen,
    quellen: impl FnOnce(&Testordner) -> Vec<std::path::PathBuf>,
    mastermix: Option<&Mastermix>,
) -> ExportLauf {
    // Ein Ordner je Lauf (siehe [`neuer_ordner`]).
    let ordner = neuer_ordner("probe-export");
    let clips: Vec<Clip> = quellen(&ordner)
        .into_iter()
        .enumerate()
        .map(|(spur, pfad)| Clip {
            pfad,
            start_takt: 0.0,
            laenge_takte: 1.0,
            quelle_start_s: 0.0,
            gain: 1.0,
            spur,
            einblend_takte: 0.0,
            ausblend_takte: 0.0,
            einblend_kurve: None,
            ausblend_kurve: None,
            dehnung: 1.0,

            lokaler_warp: None,
        })
        .collect();
    let auftrag = Auftrag {
        tempo: 120.0,
        abtastrate: RATE,
        clips,
        spuren: Vec::new(),
        master_db: o.master_db,
    };
    let _waechter = schnitt::export_ordner_umlenken(ordner.join("export"));
    let wunsch = Exportwunsch {
        wav_info: false,
        ordner_je_export: false,
        familie: false,
        stem_spuren: None,
        name: "au02",
        format: o.format,
        bereich: None,
        stems: o.stems,
        cue_sheet: false,
        marken: &[],
        zielrate: o.zielrate,
        bitformat: o.bits,
        dither: o.dither,
        dither_seed: o.seed,
        namensvorlage: None,
        fahne: false,
        mastermix,
    };
    let dateien = schnitt::exportiere_mit_abbruch(&auftrag, &wunsch, &mut || false, &mut |_| {})
        .expect("der Export muss gelingen");
    ExportLauf {
        _ordner: ordner,
        dateien,
    }
}

/// Liest eine geschriebene Datei mit dem Decoder des Projekts: verschachtelt, mit ihrer Rate.
pub(super) fn lies_zurueck(pfad: &Path) -> (Vec<f32>, u32) {
    let t = decode::lade(pfad).expect("die Exportdatei ließ sich nicht lesen");
    let mut pcm = Vec::with_capacity(t.frames() * 2);
    for i in 0..t.frames() {
        let (l, r) = t.frame(i);
        pcm.push(l);
        pcm.push(r);
    }
    (pcm, t.abtastrate())
}

/// Der Ausgabestand, den die Engine zu einer Audiodatei meldet.
fn stand(d: &Exportdatei) -> Ausgabestand {
    d.ausgabe.expect("eine Audiodatei trägt ihren Ausgabestand")
}

/// Der True-Peak einer Datei, unabhängig von der Engine gemessen: an dem, was der Decoder
/// zurückgibt, mit dem Messzweig der Referenzaufnahme.
fn true_peak_der_datei(pcm: &[f32]) -> f64 {
    let (l, r) = (kanal_aus(pcm, 2, 0), kanal_aus(pcm, 2, 1));
    let w = true_peak(&l, &r);
    w.true_peak[0].max(w.true_peak[1])
}

/// Die Meldung stimmt mit der Datei überein — der Kern von „Meldung bezieht sich auf den
/// finalen Ausgang“.
fn pruefe_meldung_gegen_datei(e: &mut Ergebnis, d: &Exportdatei, pcm: &[f32], format: Bitformat) {
    let a = stand(d);
    e.pruefe_wahr(
        "format_gemeldet",
        a.format == format,
        &format!("gemeldet {:?}, erwartet {format:?}", a.format),
    );
    e.pruefe_gleich(
        "spitze_final_gemeldet_gleich_datei",
        f64::from(a.spitze_final),
        max_abs(pcm),
        "",
    );
    let tp = true_peak_der_datei(pcm);
    e.pruefe_max(
        "true_peak_gemeldet_gegen_datei_abweichung",
        (f64::from(a.true_peak_final) - tp).abs(),
        1e-6 * tp.max(1.0),
        "",
    );
    e.pruefe_min(
        "true_peak_nie_unter_der_spitze",
        f64::from(a.true_peak_final),
        f64::from(a.spitze_final) - 1e-9,
        "",
    );
    e.pruefe_gleich(
        "nicht_endliche_samples_der_datei",
        pcm.iter().filter(|x| !x.is_finite()).count() as f64,
        0.0,
        "Stück",
    );
}

/// Das Raster eines Ganzzahlformats: Skala 2^(Bits−1), kleinster und größter Code.
#[derive(Debug, Clone, Copy)]
struct Raster {
    skala: f64,
    tiefst: f64,
    hoechst: f64,
}

impl Raster {
    fn von(bits: Bitformat) -> Option<Self> {
        let bruch = match bits {
            Bitformat::Float32 => return None,
            Bitformat::Int24 => 23,
            Bitformat::Int16 => 15,
        };
        let skala = f64::from(1u32 << bruch);
        Some(Self {
            skala,
            tiefst: -skala,
            hoechst: skala - 1.0,
        })
    }

    /// Der größte Betrag, den ein Code darstellt (die negative Seite reicht eine Stufe weiter).
    fn groesster_betrag(&self) -> f64 {
        self.tiefst.abs() / self.skala
    }

    /// Was aus einem Sample in einer Datei dieses Formats wird, ohne Dither: gerundet, dann
    /// auf den Bereich begrenzt. Die Rechnung ist eine eigene, einfache — nicht der
    /// Produktcode.
    fn erwartet(&self, x: f32) -> (f32, bool) {
        let n = (f64::from(x) * self.skala).round();
        let begrenzt = n > self.hoechst || n < self.tiefst;
        let n = n.clamp(self.tiefst, self.hoechst);
        ((n / self.skala) as f32, begrenzt)
    }

    fn erwartet_puffer(&self, pcm: &[f32]) -> (Vec<f32>, u64) {
        let mut aus = Vec::with_capacity(pcm.len());
        let mut frames = 0u64;
        for frame in pcm.as_chunks::<2>().0 {
            let (l, bl) = self.erwartet(frame[0]);
            let (r, br) = self.erwartet(frame[1]);
            aus.push(l);
            aus.push(r);
            frames += u64::from(bl || br);
        }
        (aus, frames)
    }
}

/// Eine Spalte der Prüfmatrix: wie ein Format heißt, was es schreibt und wie die Pipeline-ID
/// lautet.
struct Zahlenformat {
    kurz: &'static str,
    datei: Format,
    bits: Bitformat,
}

const ZAHLENFORMATE: [Zahlenformat; 4] = [
    Zahlenformat {
        kurz: "F32",
        datei: Format::Wav,
        bits: Bitformat::Float32,
    },
    Zahlenformat {
        kurz: "I24",
        datei: Format::Wav,
        bits: Bitformat::Int24,
    },
    Zahlenformat {
        kurz: "I16",
        datei: Format::Wav,
        bits: Bitformat::Int16,
    },
    // FLAC kennt nur 24 Bit; was in `bits` steht, ist dort ohne Wirkung.
    Zahlenformat {
        kurz: "FLAC",
        datei: Format::Flac,
        bits: Bitformat::Int24,
    },
];

fn pipeline(format: &Zahlenformat, rate: u32) -> String {
    format!("CLIP-EX-{}-{rate}", format.kurz)
}

/// Das Raster, das ein Zahlenformat wirklich schreibt (FLAC immer 24 Bit).
fn geschriebenes_raster(format: &Zahlenformat) -> Option<Raster> {
    Raster::von(format.bits)
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Summenspitzen 0,5 / 0,99 / 1,01 / 1,5 / 4,0 in Float32 und Ganzzahl
// ═════════════════════════════════════════════════════════════════════════════════════

/// Float32 behält den Überpegel. Eine Quelle mit der Spitze `P` ergibt eine Datei, die Bit
/// für Bit die Quelle ist.
#[test]
fn spitze_float32_behaelt_den_ueberpegel() {
    let format = &ZAHLENFORMATE[0];
    let mut gefallen = Vec::new();
    for spitze in SPITZEN {
        let q = clip_quelle(spitze);
        let lauf = exportiere(&[&q], Optionen::von(format, Dither::Auto));
        let mix = &lauf.dateien[0];
        let (pcm, rate) = lies_zurueck(&mix.pfad);
        let a = stand(mix);

        let mut e = Ergebnis::neu(
            "CLIP-01",
            &format!("float32_spitze_{spitze}"),
            &pipeline(format, RATE),
        )
        .exportweg("CLIP");
        e.lauf(RATE, 2, 1, "export", FRAMES, &[]);
        e.quelle(&q.name, &q.hash_hex());
        e.pruefe_gleich(
            "abtastrate_der_datei",
            f64::from(rate),
            f64::from(RATE),
            "Hz",
        );
        e.pruefe_gleich(
            "frames_der_datei",
            (pcm.len() / 2) as f64,
            FRAMES as f64,
            "Frames",
        );
        e.pruefe_gleich("spitze_der_datei", max_abs(&pcm), f64::from(spitze), "");
        let d = differenz(&pcm, &q.pcm);
        e.pruefe_wahr(
            "datei_bitgleich_zur_quelle",
            d.bitgleich,
            &format!("größter Unterschied {}", d.max_fehler),
        );
        e.pruefe_gleich(
            "begrenzte_frames_gemeldet",
            a.begrenzte_frames as f64,
            0.0,
            "Frames",
        );
        e.pruefe_gleich(
            "spitze_vor_begrenzung_gemeldet",
            f64::from(a.spitze_vor_begrenzung),
            f64::from(spitze),
            "",
        );
        e.pruefe_gleich(
            "spitze_der_renderstufe_gemeldet",
            f64::from(mix.spitze),
            f64::from(spitze),
            "",
        );
        pruefe_meldung_gegen_datei(&mut e, mix, &pcm, format.bits);
        e.sammle(&mut gefallen);
    }
    melde_gefallene(&gefallen);
}

/// Eine Ganzzahl begrenzt erst am Formatpfad, und die Meldung sagt es. Die Datei enthält
/// genau, was eine einfache Rechnung (runden, dann auf den Bereich begrenzen) aus der Quelle
/// macht; die Zahl der begrenzten Frames ist die, die sich an der Quelle zählen lässt; Spitze
/// und True-Peak der Meldung sind die der Datei. Ohne Dither, damit die Erwartung exakt sein
/// kann — der Dither hat seinen eigenen Fall.
#[test]
fn spitze_ganzzahl_begrenzt_erst_am_formatpfad_und_meldet_es() {
    let mut gefallen = Vec::new();
    for format in &ZAHLENFORMATE[1..] {
        let raster = geschriebenes_raster(format).expect("ein Ganzzahlformat");
        for spitze in SPITZEN {
            let q = clip_quelle(spitze);
            let lauf = exportiere(&[&q], Optionen::von(format, Dither::Aus));
            let mix = &lauf.dateien[0];
            let (pcm, rate) = lies_zurueck(&mix.pfad);
            let (soll, soll_frames) = raster.erwartet_puffer(&q.pcm);
            let a = stand(mix);

            let mut e = Ergebnis::neu(
                "CLIP-01",
                &format!("ganzzahl_spitze_{spitze}"),
                &pipeline(format, RATE),
            )
            .exportweg("CLIP");
            e.lauf(RATE, 2, 1, "export", FRAMES, &[]);
            e.quelle(&q.name, &q.hash_hex());
            e.pruefe_gleich(
                "abtastrate_der_datei",
                f64::from(rate),
                f64::from(RATE),
                "Hz",
            );
            e.pruefe_gleich(
                "frames_der_datei",
                (pcm.len() / 2) as f64,
                FRAMES as f64,
                "Frames",
            );
            let d = differenz(&pcm, &soll);
            e.pruefe_wahr(
                "datei_bitgleich_zur_erwarteten_begrenzung",
                d.bitgleich,
                &format!("größter Unterschied {}", d.max_fehler),
            );
            e.pruefe_max(
                "spitze_der_datei_hoechstens_groesster_code",
                max_abs(&pcm),
                raster.groesster_betrag(),
                "",
            );
            e.pruefe_gleich(
                "begrenzte_frames_gemeldet_gleich_gezaehlt",
                a.begrenzte_frames as f64,
                soll_frames as f64,
                "Frames",
            );
            e.pruefe_gleich(
                "spitze_vor_begrenzung_gemeldet",
                f64::from(a.spitze_vor_begrenzung),
                f64::from(spitze),
                "",
            );
            e.pruefe_gleich(
                "spitze_der_renderstufe_gemeldet",
                f64::from(mix.spitze),
                f64::from(spitze),
                "",
            );
            // Unter 0 dBFS wird nichts begrenzt — und das steht dann auch so da.
            if spitze < 1.0 {
                e.pruefe_gleich(
                    "unter_0_dbfs_nichts_begrenzt",
                    soll_frames as f64,
                    0.0,
                    "Frames",
                );
            }
            pruefe_meldung_gegen_datei(&mut e, mix, &pcm, format.bits);
            e.sammle(&mut gefallen);
        }
    }
    melde_gefallene(&gefallen);
}

/// Der finale Wert wird an der Datei gemessen — nicht an einem Puffer davor. 1,5 in Float32 und
/// in 16 Bit, auf 44,1 und auf 96 kHz: Die Meldung beschreibt die Datei (Rate, Länge, Spitze,
/// True-Peak).
#[test]
fn spitze_zielrate_final_wird_nach_der_ratenwandlung_gemessen() {
    let mut gefallen = Vec::new();
    let q = clip_quelle(1.5);
    for ziel in [44_100u32, 96_000] {
        for format in [&ZAHLENFORMATE[0], &ZAHLENFORMATE[2]] {
            let o = Optionen {
                zielrate: Some(ziel),
                ..Optionen::von(format, Dither::Aus)
            };
            let lauf = exportiere(&[&q], o);
            let mix = &lauf.dateien[0];
            let (pcm, rate) = lies_zurueck(&mix.pfad);
            let a = stand(mix);

            let mut e = Ergebnis::neu(
                "CLIP-01",
                &format!("zielrate_{ziel}_{}", format.kurz),
                &pipeline(format, ziel),
            )
            .exportweg("CLIP");
            e.lauf(ziel, 2, 1, "export mit ratenwandlung", pcm.len() / 2, &[]);
            e.quelle(&q.name, &q.hash_hex());
            e.pruefe_gleich(
                "abtastrate_der_datei",
                f64::from(rate),
                f64::from(ziel),
                "Hz",
            );
            let soll_frames = (FRAMES as f64 * f64::from(ziel) / f64::from(RATE)).round();
            e.pruefe_gleich(
                "frames_der_datei",
                (pcm.len() / 2) as f64,
                soll_frames,
                "Frames",
            );
            // Die Renderstufe rendert direkt in der Zielrate: ihre Spitze ist die Quellspitze 1,5 bis
            // auf den Überschwinger der bandbegrenzten Interpolation zwischen den Stützstellen
            // (gemessen −0,00001 bei 44,1 kHz und +0,0011 bei 96 kHz).
            e.pruefe_max(
                "spitze_der_renderstufe_weicht_hoechstens_um_den_ueberschwinger_von_der_quelle_ab",
                (f64::from(mix.spitze) - 1.5).abs(),
                0.01,
                "",
            );
            pruefe_meldung_gegen_datei(&mut e, mix, &pcm, format.bits);
            if ziel == 44_100 {
                // Das Maß sieht den Unterschied zwischen Datei und Quelle: Die Wandlung hat die
                // Spitze verändert (sonst bewiese die Gleichheit von Meldung und Datei nichts).
                e.pruefe_wahr(
                    "wandlung_hat_die_spitze_gegen_die_quelle_veraendert",
                    (f64::from(a.spitze_vor_begrenzung) - 1.5).abs() > 1e-7,
                    &format!(
                        "Spitze der Datei {}, Quelle 1,5 — die Meldung gilt der Datei, nicht der Quelle",
                        a.spitze_vor_begrenzung
                    ),
                );
            }
            if format.bits == Bitformat::Float32 {
                e.pruefe_gleich(
                    "float32_spitze_vor_begrenzung_ist_die_der_datei",
                    f64::from(a.spitze_vor_begrenzung),
                    f64::from(a.spitze_final),
                    "",
                );
                e.pruefe_gleich(
                    "float32_nichts_begrenzt",
                    a.begrenzte_frames as f64,
                    0.0,
                    "Frames",
                );
            } else {
                e.pruefe_min(
                    "ganzzahl_hat_begrenzt",
                    a.begrenzte_frames as f64,
                    1.0,
                    "Frames",
                );
            }
            e.sammle(&mut gefallen);
        }
    }
    melde_gefallene(&gefallen);
}

/// Import → Float → erneuter Import erhält die erlaubten Spitzen: Ein Float32-Export mit
/// 4,0 wird als Quelle eines zweiten Exports gelesen und ergibt wieder Bit für Bit dieselbe
/// Datei; erst der Ganzzahl-Export am Ende begrenzt, einmal, und zählt es.
#[test]
fn spitze_import_float_reimport_erhaelt_die_spitze() {
    let q = clip_quelle(4.0);
    let f32_format = &ZAHLENFORMATE[0];
    let erster = exportiere(&[&q], Optionen::von(f32_format, Dither::Auto));
    let (erste_pcm, _) = lies_zurueck(&erster.dateien[0].pfad);
    let zweiter = exportiere_dateien(
        &[erster.dateien[0].pfad.as_path()],
        Optionen::von(f32_format, Dither::Auto),
    );
    let (zweite_pcm, _) = lies_zurueck(&zweiter.dateien[0].pfad);
    let sechzehn = &ZAHLENFORMATE[2];
    let letzter = exportiere_dateien(
        &[zweiter.dateien[0].pfad.as_path()],
        Optionen::von(sechzehn, Dither::Aus),
    );
    let (letzte_pcm, _) = lies_zurueck(&letzter.dateien[0].pfad);
    let raster = geschriebenes_raster(sechzehn).expect("16 Bit");
    let (soll, soll_frames) = raster.erwartet_puffer(&q.pcm);

    let mut e = Ergebnis::neu(
        "CLIP-01",
        "import_float_reimport",
        &pipeline(f32_format, RATE),
    )
    .exportweg("CLIP");
    e.lauf(
        RATE,
        2,
        1,
        "export, import, export, import, export",
        FRAMES,
        &[],
    );
    e.quelle(&q.name, &q.hash_hex());
    e.pruefe_gleich("erste_datei_spitze", max_abs(&erste_pcm), 4.0, "");
    let d = differenz(&zweite_pcm, &erste_pcm);
    e.pruefe_wahr(
        "reimport_ist_bitgleich_zum_ersten_export",
        d.bitgleich,
        &format!("größter Unterschied {}", d.max_fehler),
    );
    e.pruefe_gleich("zweite_datei_spitze", max_abs(&zweite_pcm), 4.0, "");
    let d = differenz(&letzte_pcm, &soll);
    e.pruefe_wahr(
        "ganzzahl_am_ende_ist_die_einmal_begrenzte_quelle",
        d.bitgleich,
        &format!("größter Unterschied {}", d.max_fehler),
    );
    let a = stand(&letzter.dateien[0]);
    e.pruefe_gleich(
        "begrenzte_frames_gemeldet_gleich_gezaehlt",
        a.begrenzte_frames as f64,
        soll_frames as f64,
        "Frames",
    );
    e.pruefe_gleich(
        "spitze_vor_begrenzung_ist_die_erhaltene_spitze",
        f64::from(a.spitze_vor_begrenzung),
        4.0,
        "",
    );
    let mut gefallen = Vec::new();
    e.sammle(&mut gefallen);
    melde_gefallene(&gefallen);
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Zwei Stems, einzeln unter 0 dBFS, die Summe darüber
// ═════════════════════════════════════════════════════════════════════════════════════

/// Zwei gleiche Quellen mit je 0,7: einzeln sauber, die Summe 1,4.
fn stem_quellen() -> (Fixture, Fixture) {
    (clip_quelle(0.7), clip_quelle(0.7))
}

/// Der lineare Referenzweg: Float32 ohne Master. Die Stems sind je 0,7 und unberührt, der
/// Mix ist ihre Summe (1,4) — ungekappt, und deshalb nullt `Stem 0 + Stem 1 − Mix` Bit für
/// Bit.
#[test]
fn spitze_stemsumme_nullt_gegen_den_mix() {
    let format = &ZAHLENFORMATE[0];
    let (a, b) = stem_quellen();
    let o = Optionen {
        stems: true,
        ..Optionen::von(format, Dither::Auto)
    };
    let lauf = exportiere(&[&a, &b], o);
    assert_eq!(lauf.dateien.len(), 3, "Mix und zwei Stems");
    let (mix, _) = lies_zurueck(&lauf.dateien[0].pfad);
    let (s0, _) = lies_zurueck(&lauf.dateien[1].pfad);
    let (s1, _) = lies_zurueck(&lauf.dateien[2].pfad);
    assert_eq!(lauf.dateien[1].spur, Some(0));
    assert_eq!(lauf.dateien[2].spur, Some(1));

    let mut e =
        Ergebnis::neu("CLIP-03", "linear_float32", &pipeline(format, RATE)).exportweg("CLIP");
    e.lauf(RATE, 2, 2, "export mit stems", FRAMES, &[]);
    e.quelle(&a.name, &a.hash_hex());
    e.quelle(&b.name, &b.hash_hex());
    e.pruefe_wahr(
        "jeder_stem_liegt_unter_0_dbfs",
        max_abs(&s0) < 1.0 && max_abs(&s1) < 1.0,
        &format!("Stem-Spitzen {} / {}", max_abs(&s0), max_abs(&s1)),
    );
    e.pruefe_min("mix_spitze_ueber_0_dbfs", max_abs(&mix), 1.0 + 1e-6, "");
    let summe = summe_f32(&[&s0[..], &s1[..]]);
    let d = differenz(&mix, &summe);
    e.pruefe_wahr(
        "stemsumme_nullt_gegen_den_mix",
        d.bitgleich,
        &format!(
            "größter Unterschied {} (Mix-Spitze {}, Summen-Spitze {})",
            d.max_fehler,
            max_abs(&mix),
            max_abs(&summe)
        ),
    );
    e.pruefe_max(
        "stemsumme_gegen_mix_max_fehler",
        d.max_fehler,
        NULL_MAX_FEHLER,
        "",
    );
    // Die Meldung sagt dasselbe: nichts begrenzt, Stems 0,7, Mix 1,4.
    for (n, (datei, soll)) in lauf.dateien.iter().zip([1.4f64, 0.7, 0.7]).enumerate() {
        let st = stand(datei);
        e.pruefe_gleich(
            &format!("datei_{n}_nichts_begrenzt"),
            st.begrenzte_frames as f64,
            0.0,
            "Frames",
        );
        e.pruefe_gleich(
            &format!("datei_{n}_spitze_final"),
            f64::from(st.spitze_final),
            soll as f32 as f64,
            "",
        );
    }
    let mut gefallen = Vec::new();
    e.sammle(&mut gefallen);
    melde_gefallene(&gefallen);
}

/// Der nichtlineare Fall, ausdrücklich als solcher: Dieselben Stems in 16 Bit. Der Mix wird
/// am Formatpfad begrenzt, die Stems (je 0,7) nicht. Er ist keine Garantie, sondern die Grenze
/// einer: Stems werden vor einer gemeinsamen Nichtlinearität abgegriffen.
#[test]
fn spitze_nichtlinear_stemsumme_ist_nicht_der_mix() {
    let format = &ZAHLENFORMATE[2];
    let raster = geschriebenes_raster(format).expect("16 Bit");
    let (a, b) = stem_quellen();
    let o = Optionen {
        stems: true,
        ..Optionen::von(format, Dither::Aus)
    };
    let lauf = exportiere(&[&a, &b], o);
    let (mix, _) = lies_zurueck(&lauf.dateien[0].pfad);
    let (s0, _) = lies_zurueck(&lauf.dateien[1].pfad);
    let (s1, _) = lies_zurueck(&lauf.dateien[2].pfad);
    let (_, soll_begrenzt) = raster.erwartet_puffer(&summe_f32(&[&a.pcm[..], &b.pcm[..]]));

    let mut e =
        Ergebnis::neu("CLIP-03", "nichtlinear_int16", &pipeline(format, RATE)).exportweg("CLIP");
    e.lauf(RATE, 2, 2, "export mit stems", FRAMES, &[]);
    e.quelle(&a.name, &a.hash_hex());
    e.quelle(&b.name, &b.hash_hex());
    let summe = summe_f32(&[&s0[..], &s1[..]]);
    let d = differenz(&mix, &summe);
    e.pruefe_max(
        "mix_spitze_hoechstens_groesster_code",
        max_abs(&mix),
        raster.groesster_betrag(),
        "",
    );
    e.pruefe_min("stemsumme_spitze_ueber_0_dbfs", max_abs(&summe), 1.0, "");
    e.pruefe_wahr(
        "stemsumme_ist_hier_nicht_der_mix",
        !d.bitgleich && d.max_fehler > 0.3,
        &format!(
            "größter Unterschied {} — der Fall ist nichtlinear und so gekennzeichnet",
            d.max_fehler
        ),
    );
    e.pruefe_gleich(
        "mix_begrenzte_frames_gemeldet",
        stand(&lauf.dateien[0]).begrenzte_frames as f64,
        soll_begrenzt as f64,
        "Frames",
    );
    e.pruefe_min("mix_hat_begrenzt", soll_begrenzt as f64, 1.0, "Frames");
    for n in [1, 2] {
        e.pruefe_gleich(
            &format!("stem_{n}_begrenzte_frames_gemeldet"),
            stand(&lauf.dateien[n]).begrenzte_frames as f64,
            0.0,
            "Frames",
        );
    }
    let mut gefallen = Vec::new();
    e.sammle(&mut gefallen);
    melde_gefallene(&gefallen);
}

/// Der Mix trägt den Summenregler, die Stems nicht: `(Stem 0 + Stem 1) · Summenregler` ergibt
/// den Mix in Float32 bitgleich. Das entscheidet die Renderstufe
/// (`rendere_teil_mit_quelllimit`), nicht der Export, denn die Fahne eines Stems gehört dazu.
#[test]
fn spitze_stems_tragen_den_summenregler_nicht_der_mix_schon() {
    let format = &ZAHLENFORMATE[0];
    let (a, b) = stem_quellen();
    let o = Optionen {
        stems: true,
        master_db: -6.0,
        ..Optionen::von(format, Dither::Auto)
    };
    let lauf = exportiere(&[&a, &b], o);
    assert_eq!(lauf.dateien.len(), 3, "Mix und zwei Stems");
    let (mix, _) = lies_zurueck(&lauf.dateien[0].pfad);
    let (s0, _) = lies_zurueck(&lauf.dateien[1].pfad);
    let (s1, _) = lies_zurueck(&lauf.dateien[2].pfad);
    let faktor = schnitt::db_zu_linear_bounce(-6.0);

    let mut e = Ergebnis::neu(
        "CLIP-03",
        "stems_ohne_summenregler",
        &pipeline(format, RATE),
    )
    .exportweg("CLIP");
    e.lauf(
        RATE,
        2,
        2,
        "export mit stems, Summenregler −6 dB",
        FRAMES,
        &[],
    );
    e.quelle(&a.name, &a.hash_hex());
    e.quelle(&b.name, &b.hash_hex());
    // Die Stems tragen den Pegel ihrer Spur (0,7) — nicht 0,7 · 0,501 = 0,351.
    for (n, (stem, datei)) in [(&s0, 1usize), (&s1, 2usize)].into_iter().enumerate() {
        e.pruefe_gleich(
            &format!("stem_{n}_spitze_ohne_summenregler"),
            max_abs(stem),
            f64::from(0.7f32),
            "",
        );
        e.pruefe_gleich(
            &format!("stem_{n}_spitze_gemeldet_gleich_datei"),
            f64::from(lauf.dateien[datei].spitze),
            max_abs(stem),
            "",
        );
    }
    // Der Mix trägt ihn: Stemsumme mal Summenregler, Bit für Bit.
    let soll: Vec<f32> = summe_f32(&[&s0[..], &s1[..]])
        .into_iter()
        .map(|x| x * faktor)
        .collect();
    let d = differenz(&mix, &soll);
    e.pruefe_wahr(
        "mix_ist_stemsumme_mal_summenregler_bitgleich",
        d.bitgleich,
        &format!(
            "größter Unterschied {} (Mix-Spitze {}, erwartet {})",
            d.max_fehler,
            max_abs(&mix),
            max_abs(&soll)
        ),
    );
    e.pruefe_max(
        "mix_gegen_stemsumme_mal_summenregler_max_fehler",
        d.max_fehler,
        NULL_MAX_FEHLER,
        "",
    );
    // Kontrolle der Aussage: Der Mix trägt den Summenregler wirklich (1,4 · 0,501 = 0,7017).
    e.pruefe_wahr(
        "mix_traegt_den_summenregler",
        (max_abs(&mix) / 1.4 - f64::from(faktor)).abs() < 1e-6,
        &format!(
            "Mix-Spitze {} bei 1,4 und {} als Faktor",
            max_abs(&mix),
            faktor
        ),
    );
    let mut gefallen = Vec::new();
    e.sammle(&mut gefallen);
    melde_gefallene(&gefallen);
}

/// Dither nur am Formatübergang: Der Rauschteppich gegen die Float32-Quelle ist
/// einstufig — TPDF plus Rundung, q/2, −96,3 dBFS.
///
/// Zweistufig wären es −93,3: drei Dezibel, die diese Messung sehen würde.
#[test]
fn dither_einmal_deterministisch_und_beim_wiederexport_nicht_doppelt() {
    let sechzehn = &ZAHLENFORMATE[2];
    let q = dither_quelle();
    let auto = Optionen::von(sechzehn, Dither::Auto);

    let referenz = exportiere(&[&q], Optionen::von(&ZAHLENFORMATE[0], Dither::Auto));
    let (ref_pcm, _) = lies_zurueck(&referenz.dateien[0].pfad);
    let direkt = exportiere(&[&q], auto);
    let (direkt_pcm, _) = lies_zurueck(&direkt.dateien[0].pfad);
    let nochmal = exportiere(&[&q], auto);
    let (nochmal_pcm, _) = lies_zurueck(&nochmal.dateien[0].pfad);
    let anderer_seed = exportiere(&[&q], Optionen { seed: 7, ..auto });
    let (anderer_pcm, _) = lies_zurueck(&anderer_seed.dateien[0].pfad);
    let ueber_float = exportiere_dateien(&[referenz.dateien[0].pfad.as_path()], auto);
    let (ueber_float_pcm, _) = lies_zurueck(&ueber_float.dateien[0].pfad);
    let ueber_ganzzahl = exportiere_dateien(&[direkt.dateien[0].pfad.as_path()], auto);
    let (ueber_ganzzahl_pcm, _) = lies_zurueck(&ueber_ganzzahl.dateien[0].pfad);
    let mit_pegel = exportiere_dateien(
        &[direkt.dateien[0].pfad.as_path()],
        Optionen {
            master_db: -0.1,
            ..auto
        },
    );
    let (mit_pegel_pcm, _) = lies_zurueck(&mit_pegel.dateien[0].pfad);

    // Nur das Innere: Die stillen Ränder sind digitale Stille und bleiben es (kein Sample dort
    // liegt neben dem Raster), das Dither wirkt auf dem Rest.
    let innen = RAND_FRAMES * 2..(FRAMES - RAND_FRAMES) * 2;
    let teppich = |pcm: &[f32]| {
        let fehler: Vec<f32> = pcm[innen.clone()]
            .iter()
            .zip(&ref_pcm[innen.clone()])
            .map(|(a, b)| a - b)
            .collect();
        rms_dbfs(&fehler)
    };
    let mut e = Ergebnis::neu(
        "DITHER-01",
        "einmal_deterministisch_kein_doppeltes",
        &pipeline(sechzehn, RATE),
    )
    .exportweg("CLIP");
    e.lauf(RATE, 2, 1, "export", FRAMES, &[]);
    e.quelle(&q.name, &q.hash_hex());
    let t = teppich(&direkt_pcm);
    e.pruefe_wahr(
        "rauschteppich_ist_einstufig_minus_96_3_dbfs",
        (t + 96.33).abs() < 0.5,
        &format!("Rauschteppich {t:.2} dBFS; einstufig −96,3, zweistufig −93,3"),
    );
    e.protokoll("rauschteppich_dbfs", t, "dBFS");
    e.pruefe_wahr(
        "derselbe_seed_ist_bitgleich",
        differenz(&nochmal_pcm, &direkt_pcm).bitgleich,
        "zwei Exporte mit Seed 0",
    );
    e.pruefe_wahr(
        "ein_anderer_seed_ergibt_eine_andere_datei",
        !differenz(&anderer_pcm, &direkt_pcm).bitgleich,
        "Seed 7 gegen Seed 0",
    );
    let t7 = teppich(&anderer_pcm);
    e.pruefe_wahr(
        "anderer_seed_hat_denselben_pegel",
        (t7 + 96.33).abs() < 0.5,
        &format!("Rauschteppich {t7:.2} dBFS"),
    );
    e.pruefe_wahr(
        "float32_zwischendatei_traegt_kein_dither",
        differenz(&ueber_float_pcm, &direkt_pcm).bitgleich,
        "Float32 → 16 Bit gegen direkt 16 Bit",
    );
    e.pruefe_wahr(
        "ganzzahl_wiederexport_bekommt_kein_zweites_dither",
        differenz(&ueber_ganzzahl_pcm, &direkt_pcm).bitgleich,
        "16 Bit → 16 Bit gegen die Quelle",
    );
    e.pruefe_wahr(
        "gegenprobe_neuer_pegel_wird_wieder_gedithert",
        !differenz(&mit_pegel_pcm, &direkt_pcm).bitgleich,
        "−0,1 dB: das Signal liegt nicht mehr auf dem Raster",
    );
    let mut gefallen = Vec::new();
    e.sammle(&mut gefallen);
    melde_gefallene(&gefallen);
}

// ═════════════════════════════════════════════════════════════════════════════════════
// Selbsttests der Bausteine
// ═════════════════════════════════════════════════════════════════════════════════════

/// `begrenze_auf_format` zählt Frames, klemmt auf den Bereich des Zweierkomplements
/// (größter Code `1 − LSB`, kleinster `−1`), macht aus `NaN` eine 0 und lässt `Float32` in Ruhe.
#[test]
fn selbsttest_begrenze_auf_format_zaehlt_frames_und_klemmt_den_bereich() {
    for (format, lsb) in [
        (Bitformat::Int16, 1.0f32 / 32_768.0),
        (Bitformat::Int24, 1.0f32 / 8_388_608.0),
    ] {
        let hoechst = 1.0 - lsb;
        #[rustfmt::skip]
        let mut pcm = vec![
            0.5, -0.5,             // 0: innen
            1.0, 0.0,              // 1: +1,0 hat keinen Code → begrenzt
            -1.0, 0.0,             // 2: −1,0 ist der kleinste Code → unverändert
            2.0, -2.0,             // 3: beide Seiten → zählt einmal
            f32::NAN, 0.25,        // 4: NaN wird 0 und zählt
            f32::INFINITY, 0.0,    // 5: Unendlich läuft in die Klemme
            -1.0001, 0.0,          // 6: knapp unter dem kleinsten Code
            hoechst, 0.0,          // 7: der größte Code, unverändert
        ];
        #[rustfmt::skip]
        let soll = vec![
            0.5, -0.5,
            hoechst, 0.0,
            -1.0, 0.0,
            hoechst, -1.0,
            0.0, 0.25,
            hoechst, 0.0,
            -1.0, 0.0,
            hoechst, 0.0,
        ];
        let n = schnitt::begrenze_auf_format(&mut pcm, format);
        assert_eq!(n, 5, "{format:?}: Frames 1, 3, 4, 5 und 6 sind begrenzt");
        assert_eq!(pcm, soll, "{format:?}");
    }
    // Float32 hat nichts zu begrenzen: kein Frame, kein Bit — auch kein NaN, das bleibt.
    let mut float = vec![4.0f32, -4.0, f32::NAN, 0.0];
    let n = schnitt::begrenze_auf_format(&mut float, Bitformat::Float32);
    assert_eq!(n, 0);
    assert_eq!(float[0], 4.0);
    assert_eq!(float[1], -4.0);
    assert!(float[2].is_nan());
}

/// `auf_raster` dithert je Sample: Eines, das schon auf dem Raster liegt, bleibt, was es
/// ist; eines daneben wird gedithert. Die Würfe hängen nur von Seed und Position ab — das
/// Rauschen an einer Stelle ändert sich nicht, wenn davor ein Sample auf das Raster gelegt
/// wird.
#[test]
fn selbsttest_auf_raster_dithert_kein_sample_das_schon_auf_dem_raster_liegt() {
    let lsb = 1.0f32 / 32_768.0;
    let auf_dem_raster: Vec<f32> = (0..2_000)
        .map(|n| ((n % 200) as f32 - 100.0) * 3.0 * lsb)
        .collect();
    let mut a = auf_dem_raster.clone();
    assert!(
        !schnitt::auf_raster(&mut a, Bitformat::Int16, Dither::Auto, 7),
        "ein Signal auf dem Raster wird nicht gedithert"
    );
    assert_eq!(a, auf_dem_raster, "und bleibt, was es ist");

    let mut stille = vec![0.0f32; 512];
    assert!(!schnitt::auf_raster(
        &mut stille,
        Bitformat::Int16,
        Dither::Auto,
        7
    ));
    assert!(stille.iter().all(|&x| x == 0.0), "Stille bleibt Stille");

    // Kontrolle: lauter Samples um 0,3 LSB daneben — alle werden gedithert.
    let daneben: Vec<f32> = auf_dem_raster.iter().map(|&x| x + 0.3 * lsb).collect();
    let mut b = daneben.clone();
    assert!(schnitt::auf_raster(
        &mut b,
        Bitformat::Int16,
        Dither::Auto,
        7
    ));
    assert_ne!(b, auf_dem_raster);

    // Gemischt: Jedes zehnte Sample liegt auf dem Raster, der Rest daneben. Die auf dem Raster
    // bleiben bitgleich; der Rest bekommt dasselbe Rauschen wie im vollständig
    // gedithertem Puffer darüber — die Würfe sind an die Position gebunden.
    let mut gemischt = daneben.clone();
    for n in (0..gemischt.len()).step_by(10) {
        gemischt[n] = auf_dem_raster[n];
    }
    let mut c = gemischt.clone();
    assert!(schnitt::auf_raster(
        &mut c,
        Bitformat::Int16,
        Dither::Auto,
        7
    ));
    for n in 0..c.len() {
        if n % 10 == 0 {
            assert_eq!(c[n], auf_dem_raster[n], "Sample {n} lag auf dem Raster");
        } else {
            assert_eq!(c[n], b[n], "Sample {n}: das Rauschen hängt an der Position");
        }
    }
}

/// Zehn Minuten Stereo bei 48 kHz, ein Durchlauf.
#[test]
#[ignore = "Nur messen: Kosten der Spitzenmessung je Datei, mit --ignored --nocapture"]
fn messlauf_spitzenmessung_kostet_fuer_zehn_minuten_stereo() {
    let frames = 48_000 * 600;
    // Die Phase wird in f64 gerechnet: In f32 hätte sie bei 28,8 Millionen Frames kein
    // Dutzend Bit mehr hinter dem Komma, und aus dem Sinus würde Rauschen.
    let pcm: Vec<f32> = (0..frames * 2)
        .map(|n| (0.5 * ((n / 2) as f64 * 0.131).sin()) as f32)
        .collect();
    let start = std::time::Instant::now();
    let s = schnitt::messe_spitzen(&pcm, &mut || false).expect("kein Abbruch");
    let dauer = start.elapsed();
    println!(
        "Messlauf: Spitzenmessung über {frames} Frames (zehn Minuten Stereo, 48 kHz) in {:.2} s; Sample-Peak {:.4}, True-Peak {:.4}",
        dauer.as_secs_f64(),
        s.sample,
        s.true_peak
    );
}
