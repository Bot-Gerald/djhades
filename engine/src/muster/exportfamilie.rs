//! Raster-WAV und optionale Familie als ein Paket.
use std::path::Path;

use super::{BEAT_RATE, Gerendert};
use crate::schnitt::{ExportDateien, SchnittFehler};

pub(super) fn schreibe(
    ziel: &Path,
    pcm: &[f32],
    spitze: f32,
    bpm: f64,
    ueberschreiben: bool,
    abbrechen: &mut dyn FnMut() -> bool,
    bereinigung_melden: impl Fn(&Path, &std::io::Error),
) -> Result<Gerendert, String> {
    let frames = (pcm.len() / 2) as u64;
    let manifest = crate::schnitt::exportfamilie::manifest_pfad(ziel);
    let mut paket = ExportDateien::mit_ersatz(ueberschreiben);
    let arbeit = (|| {
        paket.pruefe_ziele_vorab(&[ziel.to_path_buf(), manifest.clone()])?;
        let temp = paket.vorbereiten(ziel)?;
        let mut writer = crate::aufnahme::WavSchreiber::neu(&temp, BEAT_RATE, 2)
            .map_err(SchnittFehler::Datei)?;
        for block in pcm.chunks(8192) {
            if abbrechen() {
                return Err(SchnittFehler::Abgebrochen);
            }
            writer.schreibe(block).map_err(SchnittFehler::Datei)?;
        }
        writer.sichere().map_err(SchnittFehler::Datei)?;
        drop(writer);
        let pruefung = paket.pruefe_ziel(
            ziel,
            frames as f64 / f64::from(BEAT_RATE),
            BEAT_RATE,
            2,
            abbrechen,
        )?;
        let manifest = paket.lege_familie_an(ziel, &pruefung, None)?;
        paket.veroeffentliche(abbrechen)?;
        Ok(Gerendert {
            pfad: ziel.to_path_buf(),
            name: ziel
                .file_name()
                .unwrap_or_default()
                .to_string_lossy()
                .into_owned(),
            frames,
            dauer_s: frames as f64 / f64::from(BEAT_RATE),
            spitze,
            bpm,
            endpruefung: Some(pruefung),
            familie: Some(manifest),
        })
    })();
    arbeit.map_err(|e| {
        let e = paket.bei_fehler(e);
        if matches!(e, SchnittFehler::Bereinigung { .. }) {
            bereinigung_melden(ziel, &std::io::Error::other(e.to_string()));
        }
        e.to_string()
    })
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn raster_familie_ersetzt_verwaistes_manifest_und_prueft_vor_commit() {
        let ordner = crate::testordner::Testordner::neu("raster-familie");
        let ziel = ordner.join("raster.wav");
        let manifest = crate::schnitt::exportfamilie::manifest_pfad(&ziel);
        let pcm = [0.25; 1920];
        // Ein eigenes gültiges Manifest ohne Master; beliebiger fremder Text ist kein Manifest.
        schreibe(&ziel, &pcm, 0.25, 120.0, false, &mut || false, |_, _| {}).unwrap();
        assert!(std::fs::read(&manifest).unwrap().starts_with(b"{"));
        std::fs::remove_file(&ziel).unwrap();
        let ergebnis = schreibe(&ziel, &pcm, 0.25, 120.0, false, &mut || false, |_, _| {}).unwrap();
        assert_eq!(ergebnis.familie.as_deref(), Some(manifest.as_path()));
        assert_eq!(ergebnis.endpruefung.as_ref().unwrap().frames, 960);
        assert_eq!(std::fs::read_dir(&*ordner).unwrap().count(), 2);
        let vorher = std::fs::read(&ziel).unwrap();
        let familie = std::fs::read(&manifest).unwrap();
        assert!(schreibe(&ziel, &pcm, 0.25, 120.0, false, &mut || false, |_, _| {}).is_err());
        assert!(
            schreibe(
                &ziel,
                &[f32::NAN; 1920],
                0.25,
                120.0,
                true,
                &mut || false,
                |_, _| {}
            )
            .is_err()
        );
        assert_eq!(std::fs::read(&ziel).unwrap(), vorher);
        assert_eq!(std::fs::read(&manifest).unwrap(), familie);
        assert_eq!(std::fs::read_dir(&*ordner).unwrap().count(), 2);
    }

    #[test]
    fn endpruefung_baustein_stoppt_verkuerzte_temp_vor_veroeffentlichung() {
        let ordner = crate::testordner::Testordner::neu("transfer-pruefbaustein");
        let ziel = ordner.join("transfer.wav");
        // Der Beat-Weg schreibt in 48 kHz, der Deck-Transfer und die Deckplan-Wandlung in der Rate des
        // Geräts: derselbe Baustein, beide Raten, defekt und heil.
        for (rate, defekt) in [
            (BEAT_RATE, true),
            (BEAT_RATE, false),
            (44_100, true),
            (44_100, false),
        ] {
            std::fs::write(&ziel, b"Altziel").unwrap();
            let ergebnis = crate::ressourcen::schreibweg::schreiben_mit_wahl_mit_abbruch(
                &ziel,
                true,
                &mut || false,
                |temp, abbruch| {
                    let mut w = crate::aufnahme::WavSchreiber::neu(temp, rate, 2)
                        .map_err(|e| e.to_string())?;
                    w.schreibe(&[0.25; 1920]).map_err(|e| e.to_string())?;
                    w.sichere().map_err(|e| e.to_string())?;
                    drop(w);
                    if defekt {
                        std::fs::OpenOptions::new()
                            .write(true)
                            .open(temp)
                            .map_err(|e| e.to_string())?
                            .set_len(44 + 480 * 8)
                            .map_err(|e| e.to_string())?;
                    }
                    crate::muster::endpruefung_vor_veroeffentlichung_in_rate(
                        temp, &ziel, 960, rate, abbruch,
                    )
                },
                |e| e.to_string(),
                || "abgebrochen".to_string(),
                |_, _| {},
            );
            if defekt {
                assert!(ergebnis.is_err(), "{rate} Hz: abgeschnittene Temp");
                assert_eq!(std::fs::read(&ziel).unwrap(), b"Altziel");
            } else {
                let pruefung = ergebnis.unwrap();
                assert_eq!((pruefung.frames, pruefung.abtastrate), (960, rate));
            }
            assert_eq!(
                std::fs::read_dir(&*ordner).unwrap().count(),
                1,
                "keine Tempdatei bleibt"
            );
        }
        // Kontrolle: Der Beat-Baustein ist an 48 kHz gebunden und weist eine Datei in Geräterate ab;
        // mit der Rate des Geräts geprüft, besteht sie.
        let datei = ordner.join("geraeterate.wav");
        let mut w = crate::aufnahme::WavSchreiber::neu(&datei, 44_100, 2).unwrap();
        w.schreibe(&[0.25; 1920]).unwrap();
        w.sichere().unwrap();
        drop(w);
        assert!(
            crate::muster::endpruefung_vor_veroeffentlichung(&datei, &datei, 960, &mut || false)
                .is_err()
        );
        assert_eq!(
            crate::muster::endpruefung_vor_veroeffentlichung_in_rate(
                &datei,
                &datei,
                960,
                44_100,
                &mut || false
            )
            .unwrap()
            .frames,
            960
        );
    }
}
