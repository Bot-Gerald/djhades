//! Spektrogrammbild und abgeleitete Quelle — die Fensterrechnung mit Budget.
//!
//! Analyse-Pfad. Beide Funktionen laufen in einem brokerverwalteten
//! Worker (`server/wellen.rs`), starten selbst keinen Thread und prüfen den
//! Abbruch zwischen den Decoderpaketen — dieselbe Form wie
//! [`super::wellenfenster::analyse_fenster`], die sie benutzen.
//!
//! ## Das Fenster ist das der Analyse
//!
//! Gerechnet wird über höchstens dieselben
//! [`ANALYSE_FENSTER_FRAMES_MAX`](super::wellenfenster::ANALYSE_FENSTER_FRAMES_MAX) Frames wie
//! Deckanalyse, Slices und Lautheit — das sind 90 Sekunden bei 48 kHz, mit frei platzierbarem
//! Anfang. Und beide Antworten sagen es mit (`fensterS`, `gekuerzt`), statt eine
//! Vollständigkeit zu behaupten, die es nicht gibt.

use std::path::{Path, PathBuf};

use crate::analyze::spektrum::{self, Bildwunsch, Maske};

use super::wellenfenster::{
    ANALYSE_FENSTER_FRAMES_MAX, Analysebereich, Fensterfehler, Quellenmetadaten, Wellenquelle,
    analyse_fenster_ab, analysebereich, metadaten,
};

const MIB: u64 = 1024 * 1024;

const HSG_MAGIC: [u8; 4] = *b"HSG1";
const HSG_VERSION: u16 = 1;

/// Kopfgrösse des `HSG1`-Blocks.
pub const KOPF_BYTES: usize = 44;

/// Die tiefste dargestellte Frequenz. Unter 20 Hz hört niemand mehr etwas,
/// und die Zeilen liegen logarithmisch — eine 0 hätte keinen Logarithmus.
pub const HZ_MIN: u32 = 20;

/// Höchste Spaltenzahl. 2048 sind mehr Spalten, als die Nahansicht auf
/// einem 5K-Schirm Gerätepixel hat.
pub const SPALTEN_MAX: u32 = 2048;

/// Höchste Zeilenzahl. Die Nahansicht ist 102 px hoch; 512 Zeilen sind fünf Zellen
/// je Pixel und damit weit mehr, als sich zeigen lässt — die Grenze ist der Deckel
/// für den Haushalt, keine Bedienung.
pub const ZEILEN_MAX: u32 = 512;

/// Das Bild ist höchstens eine Million Bytes gross.
pub const SPEKTRO_ERGEBNIS_MAX_BYTES: u64 =
    KOPF_BYTES as u64 + SPALTEN_MAX as u64 * ZEILEN_MAX as u64;

/// Dieselbe Grössenordnung wie ein Slice-Lauf: 90 s Stereo-`f32` sind
/// 34,5 MiB, dazu der Decoder und der sichtbare Ausschnitt als Monokopie.
pub const SPEKTRO_ARBEIT_MAX_BYTES: u64 = 96 * MIB;

/// Die Dämpfung braucht zwei Fassungen des Fensters im Speicher: den
/// dekodierten Puffer und die Arbeitskopie, auf der Overlap-Add rechnet.
/// 2 × 34,5 MiB plus Decoder- und Containerpuffer.
pub const DAEMPFUNG_ARBEIT_MAX_BYTES: u64 = 128 * MIB;

/// Die Antwort auf eine Dämpfung ist ein Dateiname und eine Handvoll Zahlen.
pub const DAEMPFUNG_ERGEBNIS_MAX_BYTES: u64 = 4 * 1024;

/// Wonach ein Spektrogrammbild gefragt wird.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Bildanfrage {
    pub von_s: f64,
    pub bis_s: f64,
    pub spalten: u32,
    pub zeilen: u32,
}

impl Bildanfrage {
    /// Klemmt Spalten und Zeilen auf ihre Grenzen und die Zeitspanne auf
    /// eine, die eine Ausdehnung hat.
    pub fn sauber(self) -> Self {
        let zahl = |x: f64| if x.is_finite() && x > 0.0 { x } else { 0.0 };
        let von = zahl(self.von_s);
        let bis = zahl(self.bis_s);
        Self {
            von_s: von.min(bis),
            bis_s: von.max(bis),
            spalten: self.spalten.clamp(1, SPALTEN_MAX),
            zeilen: self.zeilen.clamp(1, ZEILEN_MAX),
        }
    }
}

/// Rechnet das `HSG1`-Bild eines Zeitausschnitts.
///
/// Dekodiert wird der Ausschnitt samt einem halben Fenster Kontext davor und
/// dahinter. Gerechnet wird nur über den Ausschnitt selbst.
pub fn spektrogramm_fenster<'a>(
    pfad: impl Into<super::wellenfenster::Wellenquelle<'a>>,
    anfrage: Bildanfrage,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Vec<u8>, Fensterfehler> {
    let quelle = pfad.into();
    let anfrage = anfrage.sauber();
    let info = metadaten(quelle)?;
    if info.abtastrate == 0 {
        return Err(Fensterfehler::KeineAbtastrate);
    }
    let rate = f64::from(info.abtastrate);
    // Der Ausschnitt liegt irgendwo in der Quelle.
    let ende = info.frames.unwrap_or(u64::MAX);
    let in_frames = |s: f64| -> u64 { (s * rate).round().max(0.0) as u64 };
    // Ein halbes Fenster Kontext auf beiden Seiten. Die Rahmen am Rand
    // des Ausschnitts greifen darüber hinaus; ohne den Kontext läge dort
    // Stille, und die Kante zwischen Stille und Ton wäre ein Knack mit
    // breitem Spektrum — ein Artefakt der Anzeige, nicht des Materials.
    let rand = (spektrum::FENSTER / 2) as u64;
    let von_frame = in_frames(anfrage.von_s).min(ende);
    let dekodiert_ab = von_frame.saturating_sub(rand);
    let lese_grenze = dekodiert_ab.saturating_add(ANALYSE_FENSTER_FRAMES_MAX);
    let bis_frame = in_frames(anfrage.bis_s)
        .clamp(von_frame, ende)
        .min(lese_grenze);
    if bis_frame <= von_frame {
        return Ok(kopf_bauen(
            &anfrage,
            &info,
            von_frame,
            bis_frame,
            Vec::new(),
        ));
    }

    let bis_dekodiert = bis_frame.saturating_add(rand).min(ende).min(lese_grenze);
    // Index 0 des Puffers ist `dekodiert_ab` - der Kontext vor dem Bild.
    let puffer = analyse_fenster_ab(
        quelle,
        dekodiert_ab,
        bis_dekodiert - dekodiert_ab,
        soll_abbrechen,
    )?;
    if soll_abbrechen() {
        return Err(Fensterfehler::Abgebrochen);
    }
    let kopiert_von = 0usize;
    let kopiert_bis = puffer.frames();
    if kopiert_bis <= kopiert_von {
        return Ok(kopf_bauen(
            &anfrage,
            &info,
            von_frame,
            bis_frame,
            Vec::new(),
        ));
    }
    // Monokopie des sichtbaren Bereichs.
    let mut mono = Vec::with_capacity(kopiert_bis - kopiert_von);
    for index in kopiert_von..kopiert_bis {
        if (index - kopiert_von).is_multiple_of(4096) && soll_abbrechen() {
            return Err(Fensterfehler::Abgebrochen);
        }
        let (links, rechts) = puffer.frame(index);
        mono.push((links + rechts) * 0.5);
    }
    let bild = spektrum::spektrogramm_mit_abbruch(
        &mono,
        1,
        info.abtastrate,
        Bildwunsch {
            von_frame: (von_frame - dekodiert_ab) as usize,
            bis_frame: (bis_frame - dekodiert_ab) as usize,
            spalten: anfrage.spalten as usize,
            zeilen: anfrage.zeilen as usize,
            hz_min: HZ_MIN,
            hz_max: info.abtastrate / 2,
        },
        soll_abbrechen,
    )
    .map_err(|_| Fensterfehler::Abgebrochen)?;
    Ok(kopf_bauen(&anfrage, &info, von_frame, bis_frame, bild))
}

fn kopf_bauen(
    anfrage: &Bildanfrage,
    info: &super::wellenfenster::Quellenmetadaten,
    von_frame: u64,
    bis_frame: u64,
    bild: Vec<u8>,
) -> Vec<u8> {
    let mut bytes = Vec::with_capacity(KOPF_BYTES + bild.len());
    bytes.extend_from_slice(&HSG_MAGIC);
    bytes.extend_from_slice(&HSG_VERSION.to_le_bytes());
    bytes.extend_from_slice(&0u16.to_le_bytes());
    bytes.extend_from_slice(&anfrage.spalten.to_le_bytes());
    bytes.extend_from_slice(&anfrage.zeilen.to_le_bytes());
    bytes.extend_from_slice(&info.abtastrate.to_le_bytes());
    bytes.extend_from_slice(&(info.abtastrate / 2).to_le_bytes());
    bytes.extend_from_slice(&von_frame.to_le_bytes());
    bytes.extend_from_slice(&bis_frame.to_le_bytes());
    bytes.extend_from_slice(&HZ_MIN.to_le_bytes());
    bytes.extend_from_slice(&bild);
    bytes
}

#[derive(Debug, Clone, Copy, Default)]
pub struct Materialwahl {
    pub von_s: Option<f64>,
    pub bis_s: Option<f64>,
}

impl Materialwahl {
    pub fn pruefen(self) -> Result<(), Fensterfehler> {
        if self
            .von_s
            .into_iter()
            .chain(self.bis_s)
            .any(|s| !s.is_finite() || s < 0.0)
            || self
                .bis_s
                .is_some_and(|bis| bis <= self.von_s.unwrap_or(0.0))
        {
            return Err(Fensterfehler::UngueltigeAnfrage);
        }
        Ok(())
    }

    pub fn bereich(
        self,
        info: Quellenmetadaten,
        max: u64,
    ) -> Result<Analysebereich, Fensterfehler> {
        self.pruefen()?;
        let bereich = analysebereich(self.von_s, self.bis_s, info.abtastrate, info.frames, max, 0);
        if bereich.bis <= bereich.von {
            return Err(Fensterfehler::UngueltigeAnfrage);
        }
        Ok(bereich)
    }
}

/// Die neue WAV beginnt bei 0; ihr Frame 0 stammt aus `vonFrame` des Originals.
#[derive(Debug, Clone, PartialEq, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Materialherkunft {
    pub original_pfad: String,
    pub quellen_fassung: Option<String>,
    pub abtastrate: u32,
    pub von_frame: u64,
    pub bis_frame: u64,
    pub von_s: f64,
    pub bis_s: f64,
    pub datei_s: Option<f64>,
    pub bereich_max_s: f64,
    pub weiter_ab_s: Option<f64>,
    pub vollstaendig: bool,
}

impl Materialherkunft {
    pub fn aus(
        quelle: Wellenquelle<'_>,
        info: Quellenmetadaten,
        bereich: Analysebereich,
        frames: u64,
        max: u64,
    ) -> Self {
        let fs = f64::from(info.abtastrate);
        let bis = bereich.von.saturating_add(frames);
        let weiter = info
            .frames
            .map_or(frames == bereich.bis - bereich.von, |gesamt| bis < gesamt);
        Self {
            original_pfad: quelle.pfad().to_string_lossy().into_owned(),
            quellen_fassung: None,
            abtastrate: info.abtastrate,
            von_frame: bereich.von,
            bis_frame: bis,
            von_s: bereich.von as f64 / fs,
            bis_s: bis as f64 / fs,
            datei_s: info.frames.map(|f| f as f64 / fs),
            bereich_max_s: max as f64 / fs,
            weiter_ab_s: weiter.then_some(bis as f64 / fs),
            vollstaendig: bereich.von == 0 && info.frames == Some(bis),
        }
    }

    pub fn resident(&self) -> u64 {
        std::mem::size_of::<Self>() as u64
            + self.original_pfad.capacity() as u64
            + self
                .quellen_fassung
                .as_ref()
                .map_or(0, |s| s.capacity() as u64)
    }
}

#[derive(Debug, Clone, PartialEq)]
pub struct Abgeleitet {
    pub pfad: PathBuf,
    pub abtastrate: u32,
    /// Frames der geschriebenen Datei.
    pub frames: u64,
    pub fenster_s: f64,
    /// Ob die Quelle länger ist als das Analysefenster.
    pub gekuerzt: bool,
}

#[derive(Debug, Clone, PartialEq)]
pub struct Materialableitung {
    pub datei: Abgeleitet,
    pub material: Materialherkunft,
}

impl std::ops::Deref for Materialableitung {
    type Target = Abgeleitet;
    fn deref(&self) -> &Self::Target {
        &self.datei
    }
}

/// Der Ordner der abgeleiteten Quellen: `<Datenordner>/schnitte/abgeleitet`,
/// als absoluter Pfad.
///
/// Unter dem Schnittordner und nicht daneben, damit er ohne eine weitere
/// Wurzel in `pfad_erlaubt` lesbar ist: Der Datenordner steht dort schon.
///
/// Absolut, weil der Pfad ins Projekt geschrieben wird: Tonhöhe, Dämpfung und
/// Stems tragen ihn als `location` ihrer neuen Quelle, und ein relativer Ort gilt
/// im Projekt als relativ zum Projektordner (`herkunft::lesen`,
/// `arrangement_audio`, `mustervorhoeren`, `paket`).
pub fn ordner() -> PathBuf {
    let ordner = crate::schnitt::ordner().join("abgeleitet");
    std::path::absolute(&ordner).unwrap_or(ordner)
}

/// Schreibt die gedämpfte Fassung einer Quelle als 32-Bit-Float-WAV.
///
/// Das Original wird nicht angefasst. Die neue Datei ist eine eigene
/// Quelle; der Clip zeigt danach auf sie, und ein Rückgängig legt ihn
/// wieder auf die alte — deshalb muss beides nebeneinander liegenbleiben.
#[cfg(test)]
pub fn daempfung_schreiben<'a>(
    quelle: impl Into<super::wellenfenster::Wellenquelle<'a>>,
    ziel: &Path,
    maske: Maske,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Abgeleitet, Fensterfehler> {
    daempfung_schreiben_bereich(quelle, ziel, maske, Materialwahl::default(), soll_abbrechen)
        .map(|r| r.datei)
}

pub fn daempfung_schreiben_bereich<'a>(
    quelle: impl Into<Wellenquelle<'a>>,
    ziel: &Path,
    maske: Maske,
    materialwahl: Materialwahl,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Materialableitung, Fensterfehler> {
    let quelle = quelle.into();
    let info = metadaten(quelle)?;
    if info.abtastrate == 0 {
        return Err(Fensterfehler::KeineAbtastrate);
    }
    let bereich = materialwahl.bereich(info, ANALYSE_FENSTER_FRAMES_MAX)?;
    let puffer = analyse_fenster_ab(
        quelle,
        bereich.von,
        bereich.bis - bereich.von,
        soll_abbrechen,
    )?;
    if soll_abbrechen() {
        return Err(Fensterfehler::Abgebrochen);
    }
    let frames = puffer.frames();
    if frames == 0 {
        return Err(Fensterfehler::UngueltigeAnfrage);
    }
    let material = Materialherkunft::aus(
        quelle,
        info,
        bereich,
        frames as u64,
        ANALYSE_FENSTER_FRAMES_MAX,
    );
    let versatz = material.von_s;
    if maske.bis_s <= versatz || maske.von_s >= material.bis_s {
        return Err(Fensterfehler::UngueltigeAnfrage);
    }
    // Maske bleibt auf Dateizeit; ausschließlich der DSP-Puffer ist lokal.
    let maske = Maske {
        von_s: (maske.von_s - versatz).max(0.0),
        bis_s: (maske.bis_s - versatz).max(0.0),
        ..maske
    };
    let mut pcm = Vec::new();
    pcm.try_reserve_exact(frames * 2)
        .map_err(|_| Fensterfehler::KeinSpeicher {
            bytes: frames as u64 * 8,
        })?;
    for index in 0..frames {
        if index % 4096 == 0 && soll_abbrechen() {
            return Err(Fensterfehler::Abgebrochen);
        }
        let (links, rechts) = puffer.frame(index);
        pcm.push(links);
        pcm.push(rechts);
    }
    drop(puffer);
    if soll_abbrechen() {
        return Err(Fensterfehler::Abgebrochen);
    }
    spektrum::daempfe_mit_abbruch(&mut pcm, 2, info.abtastrate, &maske, soll_abbrechen)
        .map_err(|_| Fensterfehler::Abgebrochen)?;
    if soll_abbrechen() {
        return Err(Fensterfehler::Abgebrochen);
    }

    schreibe_wav_ersetzend(ziel, &pcm, info.abtastrate, soll_abbrechen)?;

    Ok(Materialableitung {
        datei: Abgeleitet {
            pfad: ziel.to_path_buf(),
            abtastrate: info.abtastrate,
            frames: frames as u64,
            fenster_s: frames as f64 / f64::from(info.abtastrate),
            gekuerzt: !material.vollstaendig,
        },
        material,
    })
}

/// Schreibt eine einzelne Ableitung in den eigenen Temp und ersetzt das Ziel
/// erst nach dem letzten Cancelcheck unter der vorhandenen Schreibfolge.
/// HPSS benutzt denselben Blockschreiber, aber einen gemeinsamen Paketcommit.
pub(crate) fn schreibe_wav_ersetzend(
    ziel: &Path,
    pcm: &[f32],
    abtastrate: u32,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<(), Fensterfehler> {
    let datei = |e: std::io::Error| Fensterfehler::Datei(e.to_string());
    let mut abbrechen = || soll_abbrechen();
    super::schreibweg::ersetzend_schreiben_mit_abbruch(
        ziel,
        &mut abbrechen,
        |temp, abbrechen| schreibe_wav_temp(temp, pcm, abtastrate, abbrechen),
        datei,
        || Fensterfehler::Abgebrochen,
        |pfad, e| {
            tracing::error!(pfad = %pfad.display(), grund = %e, "Ableitungs-Temp nicht bereinigt");
        },
    )
}

/// Schreibt ausschliesslich einen bereits eigenen, reservierten WAV-Temp.
/// 64 KiB je Block; kein Zielrename und kein gemeinsames Schloss beim Schreiben.
pub(crate) fn schreibe_wav_temp(
    temp: &Path,
    pcm: &[f32],
    abtastrate: u32,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<(), Fensterfehler> {
    let datei = |e: std::io::Error| Fensterfehler::Datei(e.to_string());
    if soll_abbrechen() {
        return Err(Fensterfehler::Abgebrochen);
    }
    let mut schreiber = crate::aufnahme::WavSchreiber::neu(temp, abtastrate, 2).map_err(datei)?;
    for block in pcm.chunks(16_384) {
        if soll_abbrechen() {
            return Err(Fensterfehler::Abgebrochen);
        }
        schreiber.schreibe(block).map_err(datei)?;
    }
    if soll_abbrechen() {
        return Err(Fensterfehler::Abgebrochen);
    }
    schreiber.sichere().map_err(datei)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    #[test]
    fn materialbereich_haelt_ort_budget_und_unbekannte_laenge_getrennt() {
        let info = Quellenmetadaten {
            abtastrate: 48_000,
            kanaele: 2,
            frames: Some(48_000 * 300),
        };
        let wahl = Materialwahl {
            von_s: Some(100.0),
            bis_s: Some(108.0),
        };
        let b = wahl.bereich(info, ANALYSE_FENSTER_FRAMES_MAX).unwrap();
        assert_eq!(
            (b.von, b.bis, b.dekodiert_ab),
            (4_800_000, 5_184_000, 4_800_000)
        );
        let q = Path::new("lange-quelle.wav");
        let h = Materialherkunft::aus(q.into(), info, b, b.bis - b.von, ANALYSE_FENSTER_FRAMES_MAX);
        assert_eq!(h.von_s, 100.0);
        assert_eq!(h.bis_s, 108.0);
        assert_eq!(h.weiter_ab_s, Some(108.0));
        assert!(!h.vollstaendig);
        assert_eq!(h.bereich_max_s, 90.0);
        let mut unbekannt = info;
        unbekannt.frames = None;
        let h = Materialherkunft::aus(q.into(), unbekannt, b, 4_000, ANALYSE_FENSTER_FRAMES_MAX);
        assert_eq!(h.datei_s, None);
        assert!(!h.vollstaendig);
        assert_eq!(h.weiter_ab_s, None);
        for w in [
            Materialwahl {
                von_s: Some(-1.0),
                bis_s: None,
            },
            Materialwahl {
                von_s: Some(2.0),
                bis_s: Some(1.0),
            },
            Materialwahl {
                von_s: None,
                bis_s: Some(f64::NAN),
            },
        ] {
            assert!(w.pruefen().is_err());
        }
        let gross = Materialwahl {
            von_s: Some(100.0),
            bis_s: Some(300.0),
        }
        .bereich(info, ANALYSE_FENSTER_FRAMES_MAX)
        .unwrap();
        assert_eq!(gross.bis - gross.von, ANALYSE_FENSTER_FRAMES_MAX);
    }

    #[test]
    fn daempfung_hinter_neunzig_sekunden_schreibt_nur_den_belegten_ausschnitt() {
        let ordner = crate::testordner::Testordner::neu("spaete-daempfung");
        let quelle = ordner.join("lang.wav");
        let ziel = ordner.join("spaet.wav");
        referenz_wav(&quelle, 8_000, 550.0);
        let mut bytes = std::fs::read(&quelle).unwrap();
        bytes[44..44 + 545 * 8_000 * 4].fill(0);
        std::fs::write(&quelle, &bytes).unwrap();
        let fertig = daempfung_schreiben_bereich(
            &quelle,
            &ziel,
            Maske {
                von_s: 545.0,
                bis_s: 546.0,
                von_hz: 180.0,
                bis_hz: 220.0,
                faktor: 0.0,
            },
            Materialwahl {
                von_s: Some(545.0),
                bis_s: Some(546.0),
            },
            &mut || false,
        )
        .unwrap();
        assert_eq!(fertig.frames, 8_000);
        assert_eq!(fertig.material.von_frame, 4_360_000);
        assert_eq!(fertig.material.bis_s, 546.0);
        assert_eq!(fertig.material.weiter_ab_s, Some(546.0));
        assert!(!fertig.material.vollstaendig);
        let pcm = crate::decode::lade(&ziel).unwrap();
        assert_eq!(pcm.frames(), 8_000);
        assert!((0..pcm.frames()).any(|i| pcm.frame(i).0.abs() > 0.001));
        assert_eq!(std::fs::read(&quelle).unwrap(), bytes);
    }

    /// Schreibt eine Test-WAV: 200 Hz Nutzton plus 4 kHz Störton 20 dB
    /// darunter, 16 Bit, stereo.
    fn referenz_wav(pfad: &Path, rate: u32, sekunden: f64) {
        let frames = (f64::from(rate) * sekunden) as u32;
        let daten_bytes = frames * 4;
        let mut datei = std::fs::File::create(pfad).unwrap();
        datei.write_all(b"RIFF").unwrap();
        datei.write_all(&(36 + daten_bytes).to_le_bytes()).unwrap();
        datei.write_all(b"WAVEfmt ").unwrap();
        datei.write_all(&16u32.to_le_bytes()).unwrap();
        datei.write_all(&1u16.to_le_bytes()).unwrap();
        datei.write_all(&2u16.to_le_bytes()).unwrap();
        datei.write_all(&rate.to_le_bytes()).unwrap();
        datei.write_all(&(rate * 4).to_le_bytes()).unwrap();
        datei.write_all(&4u16.to_le_bytes()).unwrap();
        datei.write_all(&16u16.to_le_bytes()).unwrap();
        datei.write_all(b"data").unwrap();
        datei.write_all(&daten_bytes.to_le_bytes()).unwrap();
        let mut block: Vec<u8> = Vec::with_capacity(8_192);
        for i in 0..frames {
            let t = f64::from(i) / f64::from(rate);
            let wert = 0.5 * (2.0 * std::f64::consts::PI * 200.0 * t).sin()
                + 0.05 * (2.0 * std::f64::consts::PI * 4_000.0 * t).sin();
            let ganz = (wert * 30_000.0) as i16;
            block.extend_from_slice(&ganz.to_le_bytes());
            block.extend_from_slice(&ganz.to_le_bytes());
            if block.len() >= 8_192 {
                datei.write_all(&block).unwrap();
                block.clear();
            }
        }
        datei.write_all(&block).unwrap();
        datei.sync_all().unwrap();
    }

    #[test]
    fn das_bild_traegt_seinen_kopf_und_seine_zellen() {
        let ordner = crate::testordner::Testordner::neu("spektrogramm-kopf");
        let pfad = ordner.join("referenz.wav");
        referenz_wav(&pfad, 48_000, 2.0);
        let bytes = spektrogramm_fenster(
            &pfad,
            Bildanfrage {
                von_s: 0.5,
                bis_s: 1.5,
                spalten: 32,
                zeilen: 64,
            },
            &mut || false,
        )
        .unwrap();
        assert_eq!(&bytes[..4], b"HSG1");
        assert_eq!(u32::from_le_bytes(bytes[8..12].try_into().unwrap()), 32);
        assert_eq!(u32::from_le_bytes(bytes[12..16].try_into().unwrap()), 64);
        assert_eq!(
            u32::from_le_bytes(bytes[16..20].try_into().unwrap()),
            48_000
        );
        assert_eq!(bytes.len(), KOPF_BYTES + 32 * 64);
        assert!(bytes.len() as u64 <= SPEKTRO_ERGEBNIS_MAX_BYTES);

        // Logarithmische Zeilen: Bei 64 Zeilen von 20 Hz bis 24 kHz steht der Nutzton
        // bei 200 Hz in Zeile 20, der Stoerton bei 4 kHz in Zeile 47 - und dazwischen, in
        // Zeile 35 (rund 1,2 kHz), ist es leise.
        let zelle = |spalte: usize, zeile: usize| bytes[KOPF_BYTES + spalte * 64 + zeile];
        assert!(zelle(16, 20) > 200, "Nutzton: {}", zelle(16, 20));
        assert!(zelle(16, 47) > 150, "Stoerton: {}", zelle(16, 47));
        assert!(zelle(16, 35) < 80, "dazwischen: {}", zelle(16, 35));
    }

    #[test]
    fn eine_leere_spanne_gibt_nur_den_kopf() {
        let ordner = crate::testordner::Testordner::neu("spektrogramm-leer");
        let pfad = ordner.join("referenz.wav");
        referenz_wav(&pfad, 48_000, 1.0);
        let bytes = spektrogramm_fenster(
            &pfad,
            Bildanfrage {
                von_s: 0.5,
                bis_s: 0.5,
                spalten: 8,
                zeilen: 8,
            },
            &mut || false,
        )
        .unwrap();
        assert_eq!(bytes.len(), KOPF_BYTES, "kein Bild ohne Spanne");
    }

    #[test]
    fn die_abgeleitete_quelle_hat_den_stoerton_verloren() {
        let ordner = crate::testordner::Testordner::neu("probe-abgeleitet");
        let quelle = ordner.join("referenz.wav");
        let ziel = ordner.join("abgeleitet").join("referenz-gedaempft.wav");
        referenz_wav(&quelle, 48_000, 2.0);

        let vorher = spektrogramm_fenster(
            &quelle,
            Bildanfrage {
                von_s: 0.5,
                bis_s: 1.5,
                spalten: 16,
                zeilen: 64,
            },
            &mut || false,
        )
        .unwrap();

        let ergebnis = daempfung_schreiben(
            &quelle,
            &ziel,
            Maske {
                von_s: 0.0,
                bis_s: 2.0,
                von_hz: 3_900.0,
                bis_hz: 4_100.0,
                faktor: 0.0,
            },
            &mut || false,
        )
        .unwrap();
        assert!(ziel.exists(), "die abgeleitete Datei fehlt");
        assert_eq!(ergebnis.abtastrate, 48_000);
        assert!(!ergebnis.gekuerzt, "zwei Sekunden passen ins Fenster");
        assert!(quelle.exists(), "das Original bleibt liegen");

        let nachher = spektrogramm_fenster(
            &ziel,
            Bildanfrage {
                von_s: 0.5,
                bis_s: 1.5,
                spalten: 16,
                zeilen: 64,
            },
            &mut || false,
        )
        .unwrap();
        let zelle =
            |bytes: &[u8], spalte: usize, zeile: usize| bytes[KOPF_BYTES + spalte * 64 + zeile];
        assert!(
            zelle(&vorher, 8, 47) > 150,
            "der Stoerton stand vorher nicht da: {}",
            zelle(&vorher, 8, 47)
        );
        assert!(
            zelle(&nachher, 8, 47) < 60,
            "der Stoerton steht noch da: {}",
            zelle(&nachher, 8, 47)
        );
        assert!(
            zelle(&nachher, 8, 20) > 200,
            "der Nutzton ist mitgegangen: {}",
            zelle(&nachher, 8, 20)
        );
    }

    #[test]
    fn eine_lange_quelle_bleibt_im_fenster() {
        // 60 Sekunden bei 44,1 kHz - laenger als jede Kachel und kuerzer
        // als das Analysefenster. Die Rechnung muss durchlaufen, ohne mehr
        // als ihr Budget zu belegen: Zwei Fassungen des Fensters sind
        // 2 * 60 * 44100 * 2 * 4 Byte = 40,4 MiB, also unter den 128 MiB,
        // die `DAEMPFUNG_ARBEIT_MAX_BYTES` reserviert.
        let ordner = crate::testordner::Testordner::neu("lange-quelle");
        let quelle = ordner.join("lang.wav");
        let ziel = ordner.join("abgeleitet").join("lang-gedaempft.wav");
        referenz_wav(&quelle, 44_100, 60.0);
        let ergebnis = daempfung_schreiben(
            &quelle,
            &ziel,
            Maske {
                von_s: 10.0,
                bis_s: 20.0,
                von_hz: 3_900.0,
                bis_hz: 4_100.0,
                faktor: 0.0,
            },
            &mut || false,
        )
        .unwrap();
        assert_eq!(ergebnis.frames, 44_100 * 60);
        assert!(!ergebnis.gekuerzt);
        let bytes = 2 * ergebnis.frames * 2 * 4;
        assert!(
            bytes < DAEMPFUNG_ARBEIT_MAX_BYTES,
            "{bytes} Byte ueber dem Budget"
        );

        // Ausserhalb des gewaehlten Zeitfensters steht der Stoerton noch.
        let spaet = spektrogramm_fenster(
            &ziel,
            Bildanfrage {
                von_s: 40.0,
                bis_s: 41.0,
                spalten: 8,
                zeilen: 64,
            },
            &mut || false,
        )
        .unwrap();
        let zeile = 48; // 4 kHz, logarithmisch bei 22,05 kHz Nyquist
        assert!(
            spaet[KOPF_BYTES + 4 * 64 + zeile] > 140,
            "die Daempfung hat ausserhalb ihres Fensters gewirkt: {}",
            spaet[KOPF_BYTES + 4 * 64 + zeile]
        );
    }

    #[test]
    fn ein_abbruch_liefert_keine_datei() {
        let ordner = crate::testordner::Testordner::neu("daempfung-abbruch");
        let quelle = ordner.join("referenz.wav");
        let ziel = ordner.join("abgeleitet").join("nie.wav");
        referenz_wav(&quelle, 48_000, 1.0);
        let fehler = daempfung_schreiben(
            &quelle,
            &ziel,
            Maske {
                von_s: 0.0,
                bis_s: 1.0,
                von_hz: 3_900.0,
                bis_hz: 4_100.0,
                faktor: 0.0,
            },
            &mut || true,
        );
        assert!(matches!(fehler, Err(Fensterfehler::Abgebrochen)));
        assert!(
            !ziel.exists(),
            "ein Abbruch darf keine halbe Datei zuruecklassen"
        );
    }
    #[cfg(windows)]
    #[test]
    fn spektrogramm_und_daempfungswav_behalten_die_originalgeneration() {
        use crate::ressourcen::quellanker::Quellenhaltung;
        let ordner = crate::testordner::Testordner::neu("spektrum-griff");
        let pfad = ordner.join("quelle.wav");
        referenz_wav(&pfad, 48_000, 0.2);
        let bild = Bildanfrage {
            von_s: 0.0,
            bis_s: 0.2,
            spalten: 16,
            zeilen: 32,
        };
        let maske = Maske {
            von_s: 0.0,
            bis_s: 0.2,
            von_hz: 3_900.0,
            bis_hz: 4_100.0,
            faktor: 0.0,
        };
        let original_bild = spektrogramm_fenster(&pfad, bild, &mut || false).unwrap();
        let original_wav = ordner.join("original-daempfung.wav");
        daempfung_schreiben(&pfad, &original_wav, maske, &mut || false).unwrap();
        let haltung = Quellenhaltung::nehmen(&pfad, &mut || false).unwrap();
        let ersatz = ordner.join("ersatz.wav");
        let mut b = std::fs::read(&pfad).unwrap();
        b[44..].fill(0);
        std::fs::write(&ersatz, b).unwrap();
        std::fs::rename(&ersatz, &pfad).unwrap();
        assert_eq!(
            spektrogramm_fenster(&haltung, bild, &mut || false).unwrap(),
            original_bild
        );
        assert_ne!(
            spektrogramm_fenster(&pfad, bild, &mut || false).unwrap(),
            original_bild
        );
        let wirklich = ordner.join("gehalten-daempfung.wav");
        daempfung_schreiben(&haltung, &wirklich, maske, &mut || false).unwrap();
        assert_eq!(
            std::fs::read(&wirklich).unwrap(),
            std::fs::read(&original_wav).unwrap()
        );
    }
    #[test]
    fn ableitung_daempfung_cancel_nach_echtem_wavblock_erhaelt_altziel() {
        let ordner = crate::testordner::Testordner::neu("daempfung-write-cancel");
        let quelle = ordner.join("quelle.wav");
        let ziel = ordner.join("ziel.wav");
        referenz_wav(&quelle, 48_000, 0.5);
        referenz_wav(&ziel, 44_100, 0.1);
        let vorher = std::fs::read(&ziel).unwrap();
        let quelle_vorher = std::fs::read(&quelle).unwrap();
        let mut wavblock_gesehen = false;
        let ergebnis = daempfung_schreiben(
            &quelle,
            &ziel,
            Maske {
                von_s: 0.0,
                bis_s: 0.5,
                von_hz: 3_900.0,
                bis_hz: 4_100.0,
                faktor: 0.0,
            },
            &mut || {
                wavblock_gesehen |= std::fs::read_dir(ordner.pfad()).unwrap().any(|e| {
                    let e = e.unwrap();
                    e.file_name().to_string_lossy().starts_with(".ziel.wav.")
                        && e.metadata().unwrap().len() >= 44 + 65_536
                });
                wavblock_gesehen
            },
        );
        assert!(
            matches!(ergebnis, Err(Fensterfehler::Abgebrochen)),
            "{ergebnis:?}"
        );
        assert!(
            wavblock_gesehen,
            "Cancel erst nach einem real geschriebenen PCM-Block"
        );
        assert_eq!(std::fs::read(&ziel).unwrap(), vorher);
        assert_eq!(std::fs::read(&quelle).unwrap(), quelle_vorher);
        assert_eq!(std::fs::read_dir(ordner.pfad()).unwrap().count(), 2);
    }

    #[cfg(windows)]
    #[test]
    fn ableitung_cancel_mit_gehaltenem_temp_bleibt_ein_sichtbarer_dateifehler() {
        use std::os::windows::fs::OpenOptionsExt;
        let ordner = crate::testordner::Testordner::neu("daempfung-cleanupfehler");
        let quelle = ordner.join("quelle.wav");
        let ziel = ordner.join("ziel.wav");
        referenz_wav(&quelle, 48_000, 0.5);
        referenz_wav(&ziel, 44_100, 0.1);
        let vorher = std::fs::read(&ziel).unwrap();
        let quelle_vorher = std::fs::read(&quelle).unwrap();
        let mut gehalten: Option<(PathBuf, std::fs::File)> = None;
        let ergebnis = daempfung_schreiben(
            &quelle,
            &ziel,
            Maske {
                von_s: 0.0,
                bis_s: 0.5,
                von_hz: 3_900.0,
                bis_hz: 4_100.0,
                faktor: 0.0,
            },
            &mut || {
                if gehalten.is_none() {
                    let temp = std::fs::read_dir(ordner.pfad()).unwrap().find_map(|e| {
                        let e = e.unwrap();
                        (e.file_name().to_string_lossy().starts_with(".ziel.wav.")
                            && e.metadata().unwrap().len() >= 44 + 65_536)
                            .then(|| e.path())
                    });
                    if let Some(temp) = temp {
                        // READ|WRITE laesst den echten WAV-Schreiber weiterleben;
                        // fehlendes DELETE verbietet danach die Tempbereinigung.
                        let griff = std::fs::OpenOptions::new()
                            .read(true)
                            .share_mode(1 | 2)
                            .open(&temp)
                            .unwrap();
                        gehalten = Some((temp, griff));
                    }
                }
                gehalten.is_some()
            },
        );
        assert!(
            matches!(&ergebnis, Err(Fensterfehler::Datei(_))),
            "{ergebnis:?}"
        );
        let (temp, griff) = gehalten.take().expect("echter bereits geschriebener Temp");
        let grund = ergebnis.unwrap_err().to_string();
        assert!(grund.contains("Tempbereinigung fehlgeschlagen"), "{grund}");
        assert!(grund.contains(&temp.display().to_string()), "{grund}");
        assert_eq!(std::fs::read(&ziel).unwrap(), vorher);
        assert_eq!(std::fs::read(&quelle).unwrap(), quelle_vorher);
        assert!(std::fs::metadata(&temp).unwrap().len() >= 44 + 65_536);
        assert_eq!(
            std::fs::remove_file(&temp).unwrap_err().raw_os_error(),
            Some(32)
        );
        assert_eq!(std::fs::read_dir(ordner.pfad()).unwrap().count(), 3);
        drop(griff);
        std::fs::remove_file(&temp).unwrap();
        let fertig = daempfung_schreiben(
            &quelle,
            &ziel,
            Maske {
                von_s: 0.0,
                bis_s: 0.5,
                von_hz: 3_900.0,
                bis_hz: 4_100.0,
                faktor: 0.0,
            },
            &mut || false,
        )
        .unwrap();
        assert_eq!(fertig.abtastrate, 48_000);
        assert_eq!(fertig.frames, 24_000);
        assert_ne!(std::fs::read(&ziel).unwrap(), vorher);
        assert_eq!(std::fs::read(&quelle).unwrap(), quelle_vorher);
        assert_eq!(std::fs::read_dir(ordner.pfad()).unwrap().count(), 2);
    }
}
