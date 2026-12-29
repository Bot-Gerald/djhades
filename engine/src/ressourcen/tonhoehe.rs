//! Die gerenderte Tonhöhe eines Clips.
//!
//! Analyse-Pfad. Die Funktion läuft in einem brokerverwalteten Worker
//! (`server/projekte.rs`), startet selbst keinen Thread und prüft den Abbruch
//! zwischen den Blöcken — dieselbe Form wie
//! [`super::spektrogramm::daempfung_schreiben`].
//!
//! ## Warum eine Datei und keine zweite Rechnung im Mischer
//!
//! Der Vertrag steht in `projekt/pegel.rs`: `2^(n/12)` für die Tonhöhe, `2^(−n/12)`
//! für die Dauer im Modus [`PitchMode::Speed`](crate::projekt::PitchMode::Speed),
//! `1,0` im Modus `PreserveDuration`.
//!
//! In beiden Mischschleifen — dem Bounce in `schnitt::mische_clip` und dem
//! Abspielkopf in `schnitt_spieler::mische_fenster` — wären das zwei Umsetzungen
//! derselben Rechnung. Eine abgeleitete Quelle lesen beide gleich.

use std::path::{Path, PathBuf};

use crate::projekt::PitchMode;
use crate::projekt::pegel::{halbtoene_sauber, tonhoehe_verhaeltnis};

use super::spektrogramm::Abgeleitet;
use super::wellenfenster::{ANALYSE_FENSTER_FRAMES_MAX, Fensterfehler, analyse_fenster, metadaten};

const MIB: u64 = 1024 * 1024;

/// Wie [`super::spektrogramm::DAEMPFUNG_ARBEIT_MAX_BYTES`], und aus
/// demselben Grund: Der dekodierte Puffer und die neu abgetastete
/// Arbeitskopie liegen gleichzeitig im Speicher. Beim Herunterstimmen wird
/// die Kopie länger als die Quelle — bei −12 Halbtönen doppelt so lang —,
/// deshalb eine Reserve mehr als dort.
pub const TONHOEHE_ARBEIT_MAX_BYTES: u64 = 192 * MIB;

/// Der Dateiname der abgeleiteten Quelle: `<stamm>-tonhoehe-<abdruck>.wav`.
///
/// Derselbe Auftrag gibt dieselbe Datei.
pub fn zielpfad<'a>(
    quelle: impl Into<super::wellenfenster::Wellenquelle<'a>>,
    halbtoene: f64,
    modus: PitchMode,
) -> PathBuf {
    let quelle = quelle.into();
    let stamm = quelle
        .pfad()
        .file_stem()
        .map(|s| crate::schnitt::sicherer_name(&s.to_string_lossy()))
        .unwrap_or_else(|| "quelle".to_string());
    let abdruck = abdruck(quelle, halbtoene, modus);
    super::spektrogramm::ordner().join(format!("{stamm}-tonhoehe-{abdruck:016x}.wav"))
}

/// Der Abdruck über die drei bestimmenden Grössen.
///
/// Der Pfad gehört dazu, obwohl er auch im Namensstamm steckt: Zwei
/// Ordner können dieselbe `kick.wav` enthalten, und der Stamm wäre für
/// beide `kick`. Ohne den Pfad im Abdruck trüge die zweite das Ergebnis
/// der ersten.
pub fn abdruck<'a>(
    quelle: impl Into<super::wellenfenster::Wellenquelle<'a>>,
    halbtoene: f64,
    modus: PitchMode,
) -> u64 {
    let quelle = quelle.into();
    let mut hash: u64 = 0xcbf2_9ce4_8422_2325;
    let mut nimm = |byte: u8| {
        hash ^= u64::from(byte);
        hash = hash.wrapping_mul(0x0000_0100_0000_01b3);
    };
    for byte in quelle.pfad().to_string_lossy().as_bytes() {
        nimm(*byte);
    }
    // Im Betrieb stammt die Identitaet aus derselben voll bestimmten Haltung wie die Decoderbytes (auch Vollhash ohne
    // ChangeTime). Den Weg ueber den Pfad nehmen nur Proben; produktive Aufrufer geben ihre Haltung weiter.
    if let Some(fassung) = quelle.fassung() {
        for byte in fassung.namensabdruck().to_le_bytes() {
            nimm(byte);
        }
    } else if let Ok(fassung) = super::dateifassung::Dateifassung::lesen(quelle.pfad()) {
        for byte in fassung.namensabdruck().to_le_bytes() {
            nimm(byte);
        }
    }
    for byte in halbtoene_sauber(halbtoene).to_bits().to_le_bytes() {
        nimm(byte);
    }
    nimm(match modus {
        PitchMode::Speed => 1,
        PitchMode::PreserveDuration => 2,
    });
    hash
}

/// Schreibt die verstimmte Fassung einer Quelle als 32-Bit-Float-WAV.
///
/// Das Original wird nicht angefasst. Die neue Datei ist eine eigene
/// Quelle; der Clip zeigt danach auf sie, und ein Rückgängig legt ihn
/// wieder auf die alte — deshalb muss beides nebeneinander liegenbleiben.
pub fn tonhoehe_schreiben<'a>(
    quelle: impl Into<super::wellenfenster::Wellenquelle<'a>>,
    ziel: &Path,
    halbtoene: f64,
    modus: PitchMode,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Abgeleitet, Fensterfehler> {
    let quelle = quelle.into();
    let info = metadaten(quelle)?;
    if info.abtastrate == 0 {
        return Err(Fensterfehler::KeineAbtastrate);
    }
    let grenze = info.frames.map_or(ANALYSE_FENSTER_FRAMES_MAX, |f| {
        f.min(ANALYSE_FENSTER_FRAMES_MAX)
    });
    let gekuerzt = info.frames.is_some_and(|f| f > ANALYSE_FENSTER_FRAMES_MAX);
    let puffer = analyse_fenster(quelle, grenze, soll_abbrechen)?;
    if soll_abbrechen() {
        return Err(Fensterfehler::Abgebrochen);
    }
    let frames = puffer.frames();
    let mut pcm = Vec::new();
    pcm.try_reserve_exact(frames * 2)
        .map_err(|_| Fensterfehler::KeinSpeicher {
            bytes: frames as u64 * 8,
        })?;
    for index in 0..frames {
        let (links, rechts) = puffer.frame(index);
        pcm.push(links);
        pcm.push(rechts);
    }
    drop(puffer);

    let pcm = verstimme(pcm, info.abtastrate, halbtoene, modus, soll_abbrechen)?;
    let neue_frames = pcm.len() / 2;

    // Ersetzend: Dieselbe Datei wird bei jedem Auftrag neu geschrieben, und ein Deck
    // kann die letzte Fassung gerade halten.
    super::spektrogramm::schreibe_wav_ersetzend(ziel, &pcm, info.abtastrate, soll_abbrechen)?;

    Ok(Abgeleitet {
        pfad: ziel.to_path_buf(),
        abtastrate: info.abtastrate,
        frames: neue_frames as u64,
        fenster_s: frames as f64 / f64::from(info.abtastrate),
        gekuerzt,
    })
}

/// Der reine Rechenteil: ein verschachtelter Stereopuffer hinein, der
/// verstimmte heraus.
///
/// Getrennt von [`tonhoehe_schreiben`], damit ein Test die Rechnung ohne
/// Datei prüfen kann — derselbe Grund wie bei `zeitlinie_aus_projekt` in
/// `server/ws.rs`.
pub fn verstimme(
    pcm: Vec<f32>,
    abtastrate: u32,
    halbtoene: f64,
    modus: PitchMode,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Vec<f32>, Fensterfehler> {
    let verhaeltnis = tonhoehe_verhaeltnis(halbtoene);
    // Genau eins heisst: nichts tun. `tonhoehe_verhaeltnis(0.0)` ist exakt
    // 1,0 (`2^0`), der Vergleich ist also kein Glücksspiel — und der Puffer
    // geht Bit für Bit unverändert zurück.
    if verhaeltnis == 1.0 || pcm.len() < 4 {
        return Ok(pcm);
    }
    let nach = (f64::from(abtastrate) / verhaeltnis).round();
    if !(1.0..=f64::from(u32::MAX)).contains(&nach) {
        return Err(Fensterfehler::UngueltigeAnfrage);
    }
    let gestimmt = crate::schnitt::wandle_rate(&pcm, abtastrate, nach as u32);
    if soll_abbrechen() {
        return Err(Fensterfehler::Abgebrochen);
    }
    match modus {
        PitchMode::Speed => Ok(gestimmt),
        // Und zurück auf die alte Länge. Der Kehrwert der Verdichtung
        // ist genau das Verhältnis selbst: Aus `L / v` wird wieder `L`.
        PitchMode::PreserveDuration => dehne(&gestimmt, verhaeltnis, soll_abbrechen),
    }
}

/// WSOLA über einen ganzen verschachtelten Stereopuffer, ohne die
/// ±8-%-Klemme des Tempo-Angleichs.
///
/// `schnitt_warp::dehne` kann dasselbe, klemmt seinen Faktor aber auf
/// [`crate::schnitt_warp::ABWEICHUNG_MAX`] — das ist die Regel des Tempo-Angleichs
/// und dort richtig. Ein Tonhöhenversatz braucht bis zu einer Oktave in beide
/// Richtungen; die Klemme hier zu lockern hiesse, sie für den Angleich mit zu
/// lockern.
fn dehne(
    pcm: &[f32],
    dehnung: f64,
    soll_abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Vec<f32>, Fensterfehler> {
    use crate::audio::dsp::Wsola;
    const ABBRUCH_INTERVALL_FRAMES: usize = 256;

    let frames = pcm.len() / 2;
    let ziel_frames = ((frames as f64) * dehnung).round().max(0.0) as usize;
    let mut aus: Vec<f32> = Vec::new();
    aus.try_reserve_exact(ziel_frames * 2)
        .map_err(|_| Fensterfehler::KeinSpeicher {
            bytes: ziel_frames as u64 * 8,
        })?;

    let mut w = Wsola::neu();
    w.setze_dehnung(dehnung);
    let mut i = 0usize;
    for ausgabe_frame in 0..ziel_frames {
        if ausgabe_frame % ABBRUCH_INTERVALL_FRAMES == 0 && soll_abbrechen() {
            return Err(Fensterfehler::Abgebrochen);
        }
        loop {
            let fehlt = w.braucht();
            if fehlt == 0 {
                break;
            }
            for _ in 0..fehlt {
                // Hinter dem Ende der Quelle kommt Stille — dieselbe
                // Antwort, die `TrackPuffer::frame` dort gibt, damit der
                // letzte Block überhaupt gebaut werden kann.
                let (l, r) = if i < frames {
                    (pcm[i * 2], pcm[i * 2 + 1])
                } else {
                    (0.0, 0.0)
                };
                w.schiebe(l, r);
                i += 1;
            }
        }
        let (l, r) = w.hole();
        aus.push(l);
        aus.push(r);
    }
    Ok(aus)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::io::Write;

    const RATE: u32 = 48_000;
    const GRUNDTON: f64 = 440.0;
    /// Und zwei Halbtöne darüber: `440 · 2^(2/12)` = 493,8833 Hz.
    const ZWEI_HALBTOENE_HZ: f64 = 493.883_301_256_124_1;

    /// Ein Sinus als 16-Bit-Stereo-WAV — beide Kanäle gleich.
    fn sinus_wav(pfad: &Path, hz: f64, sekunden: f64) {
        let frames = (f64::from(RATE) * sekunden) as u32;
        let daten_bytes = frames * 4;
        let mut datei = std::fs::File::create(pfad).unwrap();
        datei.write_all(b"RIFF").unwrap();
        datei.write_all(&(36 + daten_bytes).to_le_bytes()).unwrap();
        datei.write_all(b"WAVEfmt ").unwrap();
        datei.write_all(&16u32.to_le_bytes()).unwrap();
        datei.write_all(&1u16.to_le_bytes()).unwrap();
        datei.write_all(&2u16.to_le_bytes()).unwrap();
        datei.write_all(&RATE.to_le_bytes()).unwrap();
        datei.write_all(&(RATE * 4).to_le_bytes()).unwrap();
        datei.write_all(&4u16.to_le_bytes()).unwrap();
        datei.write_all(&16u16.to_le_bytes()).unwrap();
        datei.write_all(b"data").unwrap();
        datei.write_all(&daten_bytes.to_le_bytes()).unwrap();
        let mut block: Vec<u8> = Vec::with_capacity(8_192);
        for i in 0..frames {
            let t = f64::from(i) / f64::from(RATE);
            let wert = 0.5 * (2.0 * std::f64::consts::PI * hz * t).sin();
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

    /// Die Leistung eines verschachtelten Stereopuffers bei einer
    /// Frequenz — Goertzel, zwei Zeilen, keine ganze FFT.
    fn leistung_bei(pcm: &[f32], hz: f64, von: usize, bis: usize) -> f64 {
        let n = bis.saturating_sub(von);
        if n == 0 {
            return 0.0;
        }
        let w = 2.0 * std::f64::consts::PI * hz / f64::from(RATE);
        let (mut re, mut im) = (0.0f64, 0.0f64);
        for k in 0..n {
            let x = f64::from(pcm[(von + k) * 2]);
            let phase = w * k as f64;
            re += x * phase.cos();
            im -= x * phase.sin();
        }
        (re * re + im * im) / (n * n) as f64
    }

    /// Die Frequenz mit der grössten Leistung in einem Fenster — grob
    /// gerastert und dann verfeinert. Ein Sinus hat genau eine.
    fn spitzenfrequenz(pcm: &[f32], von: usize, bis: usize) -> f64 {
        let mut beste = 0.0;
        let mut bester_wert = -1.0;
        // 300 bis 700 Hz deckt beide Kandidaten und zwei Halbtöne Reserve.
        let mut schritt = 1.0;
        let (mut unten, mut oben) = (300.0f64, 700.0f64);
        for _ in 0..4 {
            let mut hz = unten;
            while hz <= oben {
                let wert = leistung_bei(pcm, hz, von, bis);
                if wert > bester_wert {
                    bester_wert = wert;
                    beste = hz;
                }
                hz += schritt;
            }
            unten = beste - schritt;
            oben = beste + schritt;
            schritt /= 20.0;
            bester_wert = -1.0;
        }
        beste
    }

    fn quelle(ordner: &crate::testordner::Testordner, hz: f64, sekunden: f64) -> PathBuf {
        let pfad = ordner.join("ton.wav");
        sinus_wav(&pfad, hz, sekunden);
        pfad
    }

    /// `+2` Halbtöne, Modus Geschwindigkeit.
    ///
    /// Die Zusage aus `projekt/pegel.rs`: Tonhöhe mal `2^(2/12)`, Dauer mal
    /// `2^(−2/12)`. Beides wird gemessen, nicht behauptet — die Länge an
    /// der Framezahl, die Tonhöhe an einer eigenen Goertzel-Rechnung.
    #[test]
    fn zwei_halbtoene_geschwindigkeit_machen_kuerzer_und_hoeher() {
        let ordner = crate::testordner::Testordner::neu("tonhoehe-speed");
        let pfad = quelle(&ordner, GRUNDTON, 2.0);
        // Das Ziel liegt im Testordner, nicht unter `zielpfad` — der fuehrt in den echten
        // Ordner `daten/schnitte/abgeleitet`, und dort soll kein Test Dateien
        // hinterlassen. Den Namen prueft
        // `der_zielname_haengt_an_pfad_halbtoenen_und_modus`, ohne zu schreiben.
        let ziel = ordner.join("ton-tonhoehe-speed.wav");
        let ergebnis =
            tonhoehe_schreiben(&pfad, &ziel, 2.0, PitchMode::Speed, &mut || false).unwrap();

        let erwartet = (2.0 * f64::from(RATE) * 2.0_f64.powf(-2.0 / 12.0)).round();
        let abweichung = (ergebnis.frames as f64 - erwartet).abs() / erwartet;
        assert!(
            abweichung < 1e-3,
            "Laenge {} statt {erwartet} ({abweichung})",
            ergebnis.frames
        );

        let pcm = crate::decode::lade(&ziel).unwrap();
        let mut flach = Vec::with_capacity(pcm.frames() * 2);
        for i in 0..pcm.frames() {
            let (l, r) = pcm.frame(i);
            flach.push(l);
            flach.push(r);
        }
        let hz = spitzenfrequenz(&flach, 4_800, 43_200);
        // Mit `--nocapture` liest man die Zahlen selbst, statt sie nur an
        // einer Toleranz vorbeikommen zu sehen.
        eprintln!(
            "Geschwindigkeit: {} Frames (erwartet {erwartet}), {hz} Hz",
            ergebnis.frames
        );
        assert!(
            (hz - ZWEI_HALBTOENE_HZ).abs() < 1.0,
            "gemessen {hz} Hz statt {ZWEI_HALBTOENE_HZ}"
        );
        assert!((hz - GRUNDTON).abs() > 10.0);
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// `+2` Halbtöne, Modus Dauer halten.
    ///
    /// Dieselbe Tonhöhe, aber die Länge bleibt — `dauer_faktor` ist in
    /// diesem Modus `1,0`. Toleranz ein Block: WSOLA rundet seine
    /// Ausgabelänge auf ganze Frames und schiebt am Ende Stille nach.
    #[test]
    fn dauer_halten_behaelt_die_laenge_und_hebt_die_tonhoehe() {
        let ordner = crate::testordner::Testordner::neu("tonhoehe-dauer");
        let pfad = quelle(&ordner, GRUNDTON, 2.0);
        let ziel = ordner.join("ton-tonhoehe-dauer.wav");
        let ergebnis =
            tonhoehe_schreiben(&pfad, &ziel, 2.0, PitchMode::PreserveDuration, &mut || {
                false
            })
            .unwrap();

        let erwartet = 2.0 * f64::from(RATE);
        let fehlt = (ergebnis.frames as f64 - erwartet).abs();
        assert!(
            fehlt <= 512.0,
            "Laenge {} statt {erwartet}, Abweichung {fehlt} Frames",
            ergebnis.frames
        );

        let pcm = crate::decode::lade(&ziel).unwrap();
        let mut flach = Vec::with_capacity(pcm.frames() * 2);
        for i in 0..pcm.frames() {
            let (l, r) = pcm.frame(i);
            flach.push(l);
            flach.push(r);
        }
        let hz = spitzenfrequenz(&flach, 24_000, 72_000);
        eprintln!(
            "Dauer halten: {} Frames (erwartet {erwartet}), {hz} Hz",
            ergebnis.frames
        );
        assert!(
            (hz - ZWEI_HALBTOENE_HZ).abs() < 1.0,
            "gemessen {hz} Hz statt {ZWEI_HALBTOENE_HZ}"
        );
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Die Kontrolle zu den beiden Messungen darüber: Ohne Versatz darf
    /// weder die Länge noch ein einziges Sample wandern.
    #[test]
    fn ohne_versatz_aendert_sich_kein_bit() {
        let roh: Vec<f32> = (0..2_000)
            .map(|i| (i as f32 * 0.01).sin() * 0.5)
            .flat_map(|x| [x, -x])
            .collect();
        let zurueck = verstimme(roh.clone(), RATE, 0.0, PitchMode::Speed, &mut || false).unwrap();
        assert_eq!(
            zurueck.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
            roh.iter().map(|v| v.to_bits()).collect::<Vec<_>>()
        );
        // Kontrolle: Mit Versatz wandert sehr wohl etwas.
        let anders = verstimme(roh.clone(), RATE, 2.0, PitchMode::Speed, &mut || false).unwrap();
        assert_ne!(anders.len(), roh.len());
    }

    /// Derselbe Auftrag gibt dieselbe Datei; ein anderer eine andere.
    #[test]
    fn der_zielname_haengt_an_pfad_halbtoenen_und_modus() {
        let a = Path::new("C:/musik/kick.wav");
        let b = Path::new("C:/andere/kick.wav");
        assert_eq!(
            zielpfad(a, 2.0, PitchMode::Speed),
            zielpfad(a, 2.0, PitchMode::Speed)
        );
        assert_ne!(
            zielpfad(a, 2.0, PitchMode::Speed),
            zielpfad(a, 2.0, PitchMode::PreserveDuration)
        );
        assert_ne!(
            zielpfad(a, 2.0, PitchMode::Speed),
            zielpfad(a, 3.0, PitchMode::Speed)
        );
        assert_ne!(
            zielpfad(a, 2.0, PitchMode::Speed),
            zielpfad(b, 2.0, PitchMode::Speed),
            "zwei Ordner mit demselben Dateinamen duerfen sich nicht ueberschreiben"
        );
    }

    /// Der Kontrollfall steht daneben: dieselbe, unveränderte Quelle gibt denselben Namen (und damit dieselbe
    /// Datei).
    #[test]
    fn eine_neu_geschriebene_quelle_bekommt_einen_anderen_zielnamen() {
        let ordner = crate::testordner::Testordner::neu("tonhoehe-fassung");
        let pfad = quelle(&ordner, GRUNDTON, 0.5);
        let alt = zielpfad(&pfad, 2.0, PitchMode::Speed);
        assert_eq!(
            alt,
            zielpfad(&pfad, 2.0, PitchMode::Speed),
            "dieselbe, unveränderte Quelle: derselbe Name"
        );
        let alt_abdruck = abdruck(&pfad, 2.0, PitchMode::Speed);

        // Dieselbe Datei, anderer Inhalt: eine andere Tonhöhe, gleich lang — Länge und Pfad sind gleich geblieben.
        sinus_wav(&pfad, GRUNDTON * 1.5, 0.5);
        let neu = zielpfad(&pfad, 2.0, PitchMode::Speed);
        assert_ne!(
            alt, neu,
            "die neue Quelle trägt den Namen der Ableitung der alten"
        );
        assert_ne!(alt_abdruck, abdruck(&pfad, 2.0, PitchMode::Speed));

        // Und wieder dieselbe Quelle gelesen: derselbe Name wie eben (die Fassung ist stabil, solange niemand schreibt).
        assert_eq!(neu, zielpfad(&pfad, 2.0, PitchMode::Speed));
        let _ = std::fs::remove_dir_all(&ordner);
    }

    /// Bounce und Abspielkopf hören dieselbe Datei — und rechnen daraus Bit für Bit
    /// dasselbe.
    ///
    /// Verglichen wird über `to_bits` — `-0.0 == 0.0` ist wahr, und der Unterschied
    /// wäre unsichtbar.
    #[test]
    fn bounce_und_spieler_hoeren_dieselbe_verstimmte_datei() {
        use crate::schnitt::{Auftrag, Clip, Spur};

        let ordner = crate::testordner::Testordner::neu("tonhoehe-bounce");
        let pfad = quelle(&ordner, GRUNDTON, 2.0);
        let ziel = ordner.join("ton-tonhoehe-bounce.wav");
        tonhoehe_schreiben(&pfad, &ziel, 2.0, PitchMode::Speed, &mut || false).unwrap();

        let auftrag = Auftrag {
            tempo: 120.0,
            abtastrate: RATE,
            master_db: 0.0,
            // Zwei Takte bei 120 BPM sind vier Sekunden. Gemessen wird die erste Sekunde.
            clips: vec![Clip {
                pfad: ziel.clone(),
                start_takt: 0.0,
                laenge_takte: 0.5,
                quelle_start_s: 0.0,
                gain: 1.0,
                spur: 0,
                einblend_takte: 0.0,
                ausblend_takte: 0.0,
                einblend_kurve: None,
                ausblend_kurve: None,
                dehnung: 1.0,

                lokaler_warp: None,
            }],
            spuren: vec![Spur::default()],
        };
        let bounce = crate::schnitt::rendere(&auftrag).unwrap();
        assert!(bounce.spitze > 0.05, "Spitze {}", bounce.spitze);

        let liste = crate::schnitt_spieler::baue(&auftrag).unwrap();
        let quellen: Vec<crate::schnitt_spieler::Quelle> = liste
            .clips
            .iter()
            .map(|c| {
                let puffer = std::sync::Arc::new(crate::decode::lade(&c.pfad).unwrap());
                crate::schnitt_spieler::Quelle::binde(c, puffer, auftrag.abtastrate)
            })
            .collect();
        assert_eq!(liste.frames, bounce.frames);

        // In krummen Bloecken, wie es die Soundkarte tut.
        const BLOCK: usize = 1_000;
        let mut zusammen = vec![0.0f32; liste.frames * 2];
        let mut fenster = vec![0.0f32; BLOCK * 2];
        let mut ketten = crate::schnitt_kette::Ketten::neu(&liste.ketten, liste.abtastrate, 0);
        let mut ab = 0;
        while ab < liste.frames {
            let len = BLOCK.min(liste.frames - ab);
            crate::schnitt_spieler::rendere_fenster(
                &liste,
                &quellen,
                ab,
                &mut fenster[..len * 2],
                &mut ketten,
            );
            zusammen[ab * 2..(ab + len) * 2].copy_from_slice(&fenster[..len * 2]);
            ab += len;
        }
        let eine_sekunde = (RATE as usize * 2).min(zusammen.len());
        let abweichend = zusammen[..eine_sekunde]
            .iter()
            .zip(&bounce.pcm[..eine_sekunde])
            .position(|(x, y)| x.to_bits() != y.to_bits());
        assert_eq!(abweichend, None, "erste Abweichung bei {abweichend:?}");

        // Und die Tonhoehe steht auch am Ausgang des Bounce.
        let hz = spitzenfrequenz(&bounce.pcm, 2_400, 21_600);
        assert!((hz - ZWEI_HALBTOENE_HZ).abs() < 1.0, "gemessen {hz} Hz");
        let _ = std::fs::remove_dir_all(&ordner);
    }
    #[cfg(windows)]
    #[test]
    fn tonhoehenname_id_und_pcm_verwenden_dieselbe_gehaltene_fassung() {
        use crate::ressourcen::quellanker::Quellenhaltung;
        let ordner = crate::testordner::Testordner::neu("tonhoehe-griff");
        let pfad = quelle(&ordner, GRUNDTON, 0.2);
        let referenz = ordner.join("a-ergebnis.wav");
        tonhoehe_schreiben(&pfad, &referenz, 2.0, PitchMode::Speed, &mut || false).unwrap();
        let haltung = Quellenhaltung::nehmen(&pfad, &mut || false).unwrap();
        let name_a = zielpfad(&haltung, 2.0, PitchMode::Speed);
        let id_a = abdruck(&haltung, 2.0, PitchMode::Speed);
        let ersatz = ordner.join("ersatz.wav");
        sinus_wav(&ersatz, 880.0, 0.2);
        std::fs::rename(&ersatz, &pfad).expect("gehaltener Griff erlaubt Namensaustausch");
        let wirklich = ordner.join("gehalten-ergebnis.wav");
        tonhoehe_schreiben(&haltung, &wirklich, 2.0, PitchMode::Speed, &mut || false).unwrap();
        assert_eq!(
            std::fs::read(&wirklich).unwrap(),
            std::fs::read(&referenz).unwrap(),
            "tatsachlicher WAV-Writer schreibt A-PCM und keine neue Pfadfassung"
        );
        assert_eq!(zielpfad(&haltung, 2.0, PitchMode::Speed), name_a);
        assert_eq!(abdruck(&haltung, 2.0, PitchMode::Speed), id_a);
        let neu = Quellenhaltung::nehmen(&pfad, &mut || false).unwrap();
        assert_ne!(zielpfad(&neu, 2.0, PitchMode::Speed), name_a);
        assert_ne!(abdruck(&neu, 2.0, PitchMode::Speed), id_a);
        let neu_wav = ordner.join("neue-generation.wav");
        tonhoehe_schreiben(&neu, &neu_wav, 2.0, PitchMode::Speed, &mut || false).unwrap();
        assert_ne!(
            std::fs::read(&neu_wav).unwrap(),
            std::fs::read(&referenz).unwrap()
        );
    }
    #[test]
    fn ableitung_tonhoehe_cancel_nach_echtem_wavblock_erhaelt_altziel() {
        let ordner = crate::testordner::Testordner::neu("tonhoehe-write-cancel");
        let quelle = ordner.join("quelle.wav");
        let ziel = ordner.join("ziel.wav");
        sinus_wav(&quelle, GRUNDTON, 0.5);
        sinus_wav(&ziel, 220.0, 0.1);
        let vorher = std::fs::read(&ziel).unwrap();
        let quelle_vorher = std::fs::read(&quelle).unwrap();
        let mut wavblock_gesehen = false;
        let ergebnis = tonhoehe_schreiben(&quelle, &ziel, 2.0, PitchMode::Speed, &mut || {
            wavblock_gesehen |= std::fs::read_dir(ordner.pfad()).unwrap().any(|e| {
                let e = e.unwrap();
                e.file_name().to_string_lossy().starts_with(".ziel.wav.")
                    && e.metadata().unwrap().len() >= 44 + 65_536
            });
            wavblock_gesehen
        });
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
}
