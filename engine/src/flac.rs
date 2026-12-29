//! FLAC als zweites Exportformat — blockweise in eine Datei.
//!
//! Analyse-Pfad. Der Encoder rechnet je Sample eine LPC-Vorhersage. Er darf
//! niemals aus dem Audio-Callback gerufen werden — er gehört an das Ende eines
//! Exports, auf einen Worker-Thread.
//!
//! Der Schnitt-Export verwendet [`FlacSchreiber`], damit weder eine vollständige
//! Ganzzahlkopie noch die fertige Datei zusätzlich im Speicher liegen.

use std::fs::File;
use std::io::BufWriter;
use std::mem::size_of;
#[cfg(test)]
use std::path::Path;

use flac_codec::encode::{FlacSampleWriter, Options};

/// Auflösung des Exports in Bit.
pub const BITS: u32 = 24;

/// Der Skalenfaktor von `f32` nach 24-Bit-Ganzzahl: 2²³.
///
/// 2²³ und nicht 2²³−1, obwohl 8_388_607 der grösste darstellbare Wert ist. Der
/// Grund steht im Decoder, mit dem der Rundlauf-Test gegenprüft: symphonia teilt
/// beim Zurücklesen durch genau diese Zahl.
const SKALA: f32 = 8_388_608.0;

/// Grösster Wert, den 24 Bit tragen: 2²³ − 1.
const HOECHST: i32 = 8_388_607;

/// Kleinster Wert, den 24 Bit tragen: −2²³.
const TIEFST: i32 = -8_388_608;

/// Die Grenzen sind die des Formats: `flac-codec` prüft sie in `encode.rs` selbst
/// (`sample_rate` gegen `0..1048576`, `channels` gegen `1..=8`) und antwortet mit
/// einem englischen `Error::InvalidSampleRate`.
#[derive(Debug, thiserror::Error)]
pub enum FlacFehler {
    #[error("Kanalzahl {0} geht nicht — FLAC kennt 1 bis 8 Kanäle")]
    Kanaele(u16),

    #[error("Abtastrate {0} Hz geht nicht — FLAC erlaubt 1 bis 1.048.575 Hz")]
    Abtastrate(u32),

    #[error("Der Puffer hat {0} Werte und ist damit kein Vielfaches von {1} Kanälen")]
    Unvollstaendig(usize, u16),

    #[error("Der Puffer ist leer — es gibt nichts zu kodieren")]
    Leer,

    #[error("FLAC-Encoder: {0}")]
    Encoder(String),

    #[error("FLAC-Datei: {0}")]
    Datei(#[source] std::io::Error),

    #[error("Nicht genug Speicher für {0} Bytes FLAC-Arbeitsdaten")]
    KeinSpeicher(usize),
}

/// Blockweiser 24-Bit-FLAC-Schreiber für den budgetierten Schnitt-Export.
///
/// Er hält weder eine vollständige `Vec<i32>` noch die fertige Datei im
/// Speicher: Der Encoder schreibt seine Rahmen direkt in die Zieldatei und
/// springt beim Abschluss nur für STREAMINFO zurück.
pub(crate) struct FlacSchreiber {
    inner: FlacSampleWriter<BufWriter<File>>,
    ganze: Vec<i32>,
    kanaele: u16,
}

impl FlacSchreiber {
    #[cfg(test)]
    pub(crate) fn neu(
        pfad: &Path,
        kanaele: u16,
        abtastrate: u32,
        samples_gesamt: u64,
    ) -> Result<Self, FlacFehler> {
        pruefe_parameter(kanaele, abtastrate)?;
        if samples_gesamt == 0 {
            return Err(FlacFehler::Leer);
        }
        let inner = FlacSampleWriter::create(
            pfad,
            Options::default(),
            abtastrate,
            BITS,
            kanaele as u8,
            Some(samples_gesamt),
        )
        .map_err(flac_fehler)?;
        Ok(Self {
            inner,
            ganze: Vec::new(),
            kanaele,
        })
    }

    /// Übernimmt die bereits exklusiv reservierte Tempdatei des Exportlaufs.
    /// Der Pfad wird weder neu angelegt noch vor dem Schreiben gelöscht.
    pub(crate) fn aus_datei(
        datei: File,
        kanaele: u16,
        abtastrate: u32,
        samples_gesamt: u64,
    ) -> Result<Self, FlacFehler> {
        pruefe_parameter(kanaele, abtastrate)?;
        if samples_gesamt == 0 {
            return Err(FlacFehler::Leer);
        }
        let inner = FlacSampleWriter::new(
            BufWriter::new(datei),
            Options::default(),
            abtastrate,
            BITS,
            kanaele as u8,
            Some(samples_gesamt),
        )
        .map_err(flac_fehler)?;
        Ok(Self {
            inner,
            ganze: Vec::new(),
            kanaele,
        })
    }

    pub(crate) fn schreibe(&mut self, pcm: &[f32]) -> Result<(), FlacFehler> {
        if pcm.is_empty() {
            return Ok(());
        }
        if !pcm.len().is_multiple_of(self.kanaele as usize) {
            return Err(FlacFehler::Unvollstaendig(pcm.len(), self.kanaele));
        }
        self.ganze.clear();
        self.ganze
            .try_reserve_exact(pcm.len())
            .map_err(|_| FlacFehler::KeinSpeicher(pcm.len().saturating_mul(size_of::<i32>())))?;
        self.ganze.extend(pcm.iter().copied().map(quantisiere));
        self.inner.write(&self.ganze).map_err(flac_fehler)
    }

    pub(crate) fn sichere(self) -> Result<(), FlacFehler> {
        self.inner.finalize().map_err(flac_fehler)
    }
}

fn flac_fehler(e: flac_codec::Error) -> FlacFehler {
    match e {
        flac_codec::Error::Io(io) => FlacFehler::Datei(io),
        andere => FlacFehler::Encoder(andere.to_string()),
    }
}

fn pruefe_parameter(kanaele: u16, abtastrate: u32) -> Result<(), FlacFehler> {
    if !(1..=8).contains(&kanaele) {
        return Err(FlacFehler::Kanaele(kanaele));
    }
    if !(1..1_048_576).contains(&abtastrate) {
        return Err(FlacFehler::Abtastrate(abtastrate));
    }
    Ok(())
}

/// Ein `f32` auf das 24-Bit-Raster.
///
/// Erst klemmen, dann wandeln. Ein Bounce, der über 0 dBFS geht, ist keine
/// Seltenheit — zwei Clips übereinander reichen.
fn quantisiere(wert: f32) -> i32 {
    let geklemmt = wert.clamp(-1.0, 1.0);
    // Ein NaN überlebt `clamp` als NaN. Der Cast nach `i32` sättigt es in Rust seit
    // 1.45 auf 0 — ein Loch im Ton statt eines zufälligen Bytes.
    ((geklemmt * SKALA).round() as i32).clamp(TIEFST, HOECHST)
}

#[cfg(test)]
mod tests {
    use super::*;
    use std::path::PathBuf;

    const KANAELE: u16 = 2;
    const RATE: u32 = 48_000;

    /// Ein Schritt des 24-Bit-Rasters, auf der `f32`-Skala.
    const LSB: f32 = 1.0 / SKALA;

    /// Sinus links, Impulsfolge rechts.
    ///
    /// Beides mit Absicht: Der Sinus prüft die LPC-Vorhersage im
    /// Normalfall, der Impuls den Ausreisser, den ein Prädiktor gerade
    /// nicht vorhersagen kann. Ein Encoder, der nur Sinus überlebt, fiele
    /// bei einer Bassdrum auf.
    #[test]
    fn flac_erhaelt_den_typ_eines_schreibfehlers() {
        let e = flac_fehler(flac_codec::Error::Io(std::io::Error::from(
            std::io::ErrorKind::StorageFull,
        )));
        assert!(matches!(e,FlacFehler::Datei(io) if io.kind()==std::io::ErrorKind::StorageFull));
    }

    fn testsignal(frames: usize, hz: f32) -> Vec<f32> {
        let mut pcm = Vec::with_capacity(frames * KANAELE as usize);
        for n in 0..frames {
            let t = n as f32 / RATE as f32;
            let links = 0.8 * (std::f32::consts::TAU * hz * t).sin();
            let rechts = if n % 512 == 0 { 0.95 } else { -0.05 };
            pcm.push(links);
            pcm.push(rechts);
        }
        pcm
    }

    fn tempdatei(name: &str) -> PathBuf {
        let p = std::env::temp_dir().join(format!("hades-flac-{name}-{}.flac", std::process::id()));
        let _ = std::fs::remove_file(&p);
        p
    }

    /// Kodiert einen Puffer über den Produktionsweg und gibt die Bytes
    /// der geschriebenen Datei zurück.
    ///
    /// Ein Test gegen eine Funktion, die nur er selbst ruft, misst nichts über das
    /// Produkt — deshalb geht er durch [`FlacSchreiber`], genau wie der Schnitt-Export.
    fn kodiere(pfad: &Path, pcm: &[f32], kanaele: u16, abtastrate: u32) -> Vec<u8> {
        let mut schreiber = FlacSchreiber::neu(pfad, kanaele, abtastrate, pcm.len() as u64)
            .expect("Schreiber anlegen");
        schreiber.schreibe(pcm).expect("kodieren");
        schreiber.sichere().expect("abschliessen");
        std::fs::read(pfad).expect("zurueckelesen")
    }

    /// Rundlauf durch einen fremden Decoder.
    ///
    /// Zurückgelesen wird mit symphonia über `crate::decode::lade`, nicht
    /// mit `flac-codec` selbst. Das ist der Kern des Tests: Ein Encoder,
    /// der seinen eigenen Fehler beim Lesen wiederholt, bestünde einen
    /// Selbst-Rundlauf mühelos.
    #[test]
    fn rundlauf_ueber_symphonia_bleibt_unter_einem_lsb() {
        // Absichtlich kein Vielfaches der Blockgrösse (4096): so bleibt ein
        // Teilrahmen übrig, den erst `finalize` schreibt.
        let frames = 4096 + 777;
        let pcm = testsignal(frames, 440.0);

        let pfad = tempdatei("rundlauf");
        kodiere(&pfad, &pcm, KANAELE, RATE);

        let puffer = crate::decode::lade(&pfad).expect("dekodieren");
        assert_eq!(puffer.abtastrate(), RATE);
        assert_eq!(puffer.kanaele(), KANAELE);
        assert_eq!(puffer.frames(), frames);

        let mut groesste = 0.0f32;
        for n in 0..frames {
            let (links, rechts) = puffer.frame(n);
            groesste = groesste.max((links - pcm[n * 2]).abs());
            groesste = groesste.max((rechts - pcm[n * 2 + 1]).abs());
        }
        assert!(
            groesste <= LSB,
            "Abweichung {groesste} liegt über einem LSB ({LSB})"
        );

        // Kontrolle zum Vergleich selbst: Dieselbe Schleife gegen ein um
        // einen Frame verschobenes Signal muss deutlich reissen. Sonst
        // misst die Schleife oben nichts — etwa weil `frame()` still Null
        // liefert und `pcm` zufällig auch.
        let mut verschoben = 0.0f32;
        for n in 0..frames - 1 {
            let (links, _) = puffer.frame(n + 1);
            verschoben = verschoben.max((links - pcm[n * 2]).abs());
        }
        assert!(
            verschoben > 100.0 * LSB,
            "der Vergleich schlaegt bei einem verschobenen Signal nicht an ({verschoben})"
        );

        let _ = std::fs::remove_file(&pfad);
    }

    /// Frames rein gleich Frames raus — und die Zahl ist keine Konstante.
    #[test]
    fn laenge_bleibt_erhalten() {
        for frames in [1usize, 4095, 4096, 4097, 9000] {
            let pcm = testsignal(frames, 220.0);
            let pfad = tempdatei(&format!("laenge-{frames}"));
            kodiere(&pfad, &pcm, KANAELE, RATE);

            let puffer = crate::decode::lade(&pfad).expect("dekodieren");
            assert_eq!(
                puffer.frames(),
                frames,
                "bei {frames} Frames kam etwas anderes zurueck"
            );

            // Kontrolle: Die Erwartung ist an `frames` gebunden, nicht an
            // eine feste Zahl. Ein Encoder, der immer 4096 Frames schriebe,
            // fiele hier durch — deshalb steht die Zusicherung in einer
            // Schleife über fünf verschiedene Längen und nicht einmal.
            assert_ne!(puffer.frames(), 0);

            let _ = std::fs::remove_file(&pfad);
        }
    }

    /// Verschiedene Signale ergeben verschiedene Bytes, gleiche gleiche.
    ///
    /// Ohne die zweite Hälfte wäre das kein Beweis: Ein Encoder, der Rauschen
    /// schreibt, käme auch bei gleichem Eingang zu verschiedenen Bytes.
    #[test]
    fn andere_toene_andere_bytes() {
        let a = kodiere(
            &tempdatei("toene-a"),
            &testsignal(3000, 440.0),
            KANAELE,
            RATE,
        );
        let b = kodiere(
            &tempdatei("toene-b"),
            &testsignal(3000, 1000.0),
            KANAELE,
            RATE,
        );
        let a_wieder = kodiere(
            &tempdatei("toene-a2"),
            &testsignal(3000, 440.0),
            KANAELE,
            RATE,
        );

        assert_eq!(a, a_wieder, "derselbe Eingang ergibt nicht dieselben Bytes");
        assert_ne!(a, b, "440 Hz und 1000 Hz ergeben dieselbe Datei");
    }

    /// Übersteuerung wird geklemmt, nicht umgeklappt.
    #[test]
    fn ueber_vollaussteuerung_wird_geklemmt() {
        // Kontrolle zuerst: Das Testsignal muss die Klemme überhaupt
        // auslösen. Ohne Klemme läge 1,5 bei 12.582.912 und damit weit
        // über dem, was 24 Bit tragen.
        let ohne_klemme = (1.5f32 * SKALA) as i32;
        assert!(
            ohne_klemme > HOECHST,
            "das Testsignal reizt die Klemme gar nicht aus"
        );

        assert_eq!(quantisiere(1.5), HOECHST);
        assert_eq!(quantisiere(-1.5), TIEFST);
        assert_eq!(quantisiere(f32::NAN), 0);

        let frames = 600;
        let mut pcm = vec![0.0f32; frames * KANAELE as usize];
        for n in 0..frames {
            pcm[n * 2] = 1.5;
            pcm[n * 2 + 1] = -1.5;
        }

        let pfad = tempdatei("klemme");
        kodiere(&pfad, &pcm, KANAELE, RATE);
        let puffer = crate::decode::lade(&pfad).expect("dekodieren");

        for n in 0..frames {
            let (links, rechts) = puffer.frame(n);
            assert!(
                (0.99..=1.0).contains(&links),
                "Frame {n} links ist {links} statt nahe +1,0 — umgeklappt?"
            );
            assert!(
                (-1.0..=-0.99).contains(&rechts),
                "Frame {n} rechts ist {rechts} statt nahe −1,0 — umgeklappt?"
            );
        }

        let _ = std::fs::remove_file(&pfad);
    }

    /// Die Datei beginnt mit der Kennung `fLaC`.
    #[test]
    fn datei_traegt_die_flac_kennung() {
        let bytes = kodiere(
            &tempdatei("kennung"),
            &testsignal(1000, 440.0),
            KANAELE,
            RATE,
        );
        assert!(bytes.len() > 4);
        assert_eq!(&bytes[..4], b"fLaC");

        // Kontrolle: Die Kennung steht nur am Anfang. Käme sie überall vor
        // — etwa weil der Vergleich gar nichts prüft —, träfe sie auch hier.
        assert_ne!(&bytes[1..5], b"fLaC");
    }

    /// Die Vorprüfungen antworten mit einem Fehler statt mit einer Panik.
    ///
    /// Drei davon sitzen in `neu` (Kanalzahl, Abtastrate, leerer Auftrag),
    /// die vierte in `schreibe` — dort, wo der Puffer ankommt.
    #[test]
    fn unmoegliche_parameter_ergeben_fehler() {
        let pcm = testsignal(100, 440.0);
        let p = tempdatei("parameter");
        assert!(matches!(
            FlacSchreiber::neu(&p, KANAELE, RATE, 0),
            Err(FlacFehler::Leer)
        ));
        assert!(matches!(
            FlacSchreiber::neu(&p, 0, RATE, pcm.len() as u64),
            Err(FlacFehler::Kanaele(0))
        ));
        assert!(matches!(
            FlacSchreiber::neu(&p, 9, RATE, pcm.len() as u64),
            Err(FlacFehler::Kanaele(9))
        ));
        assert!(matches!(
            FlacSchreiber::neu(&p, KANAELE, 0, pcm.len() as u64),
            Err(FlacFehler::Abtastrate(0))
        ));

        let mut schreiber =
            FlacSchreiber::neu(&p, KANAELE, RATE, pcm.len() as u64).expect("gueltige Parameter");
        assert!(matches!(
            schreiber.schreibe(&pcm[..99]),
            Err(FlacFehler::Unvollstaendig(99, 2))
        ));

        // Kontrolle: Genau dieselben Daten in voller Länge gehen durch.
        // Sonst könnte der Schreiber alles ablehnen und der Test wäre
        // trotzdem grün.
        assert!(schreiber.schreibe(&pcm).is_ok());
        assert!(schreiber.sichere().is_ok());
        let _ = std::fs::remove_file(&p);
    }
}
