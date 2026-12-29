//! Prüfung geschlossener Aufnahmeteile im budgetierten Analysearbeiter.
use std::path::{Path, PathBuf};

/// Nach dem Writerjoin erfasster Sollzustand. Kein Zugriff auf den laufenden Recorder.
#[derive(Debug)]
pub struct Pruefauftrag {
    pub dateien: Vec<PathBuf>,
    pub frames: u64,
    pub abtastrate: u32,
    pub kanaele: u16,
}

/// Dieselben Namen wie beim echten Teilwechsel des Schreibers.
pub fn teildateien(basis: &Path, anzahl: u64) -> Vec<PathBuf> {
    (1..=anzahl)
        .map(|teil| {
            if teil == 1 {
                basis.to_path_buf()
            } else {
                super::naechster_teil(basis, teil)
            }
        })
        .collect()
}

/// Dekodiert alle Teile, ohne sie zu verändern; der Writerzähler bleibt die unabhängige Sollzahl.
/// Ein leerer letzter Teil ist beim Wechsel genau an der Teilgrenze zulässig.
pub fn pruefe_geschlossen(
    auftrag: &Pruefauftrag,
    abbrechen: &mut dyn FnMut() -> bool,
) -> Result<u64, String> {
    if auftrag.dateien.is_empty() || auftrag.abtastrate == 0 || auftrag.kanaele == 0 {
        return Err("Aufnahmeprüfung: unvollständiger Prüfauftrag".into());
    }
    let mut frames = 0_u64;
    for datei in &auftrag.dateien {
        if abbrechen() {
            return Err("Aufnahmeprüfung abgebrochen".into());
        }
        // Der eigene Float-WAV-Schreiber erzeugt bei null Frames genau diesen Kopf.
        // Auch hier Rate/Kanäle prüfen, damit eine beliebige 44-Byte-Datei nicht genügt.
        if std::fs::metadata(datei).map_err(|e| e.to_string())?.len() == 44 {
            let kopf = std::fs::read(datei).map_err(|e| e.to_string())?;
            if kopf.len() != 44
                || &kopf[0..4] != b"RIFF"
                || &kopf[8..16] != b"WAVEfmt "
                || u32::from_le_bytes(kopf[4..8].try_into().unwrap()) != 36
                || u32::from_le_bytes(kopf[16..20].try_into().unwrap()) != 16
                || u16::from_le_bytes(kopf[20..22].try_into().unwrap()) != 3
                || u16::from_le_bytes(kopf[22..24].try_into().unwrap()) != auftrag.kanaele
                || u32::from_le_bytes(kopf[24..28].try_into().unwrap()) != auftrag.abtastrate
                || u16::from_le_bytes(kopf[34..36].try_into().unwrap()) != 32
                || &kopf[36..40] != b"data"
                || kopf[40..44] != [0; 4]
            {
                return Err(format!(
                    "Aufnahmeprüfung: ungültiger Leerkopf: {}",
                    datei.display()
                ));
            }
            continue;
        }
        let befund = crate::schnitt::endpruefung::pruefe_bis_kanaele(
            datei,
            datei,
            usize::from(auftrag.kanaele.max(2)),
            abbrechen,
        )?;
        if befund.abtastrate != auftrag.abtastrate || befund.kanaele != auftrag.kanaele {
            return Err(format!(
                "Aufnahmeprüfung: Rate oder Kanalzahl abweichend: {}",
                datei.display()
            ));
        }
        frames = frames
            .checked_add(befund.frames)
            .ok_or("Aufnahmeprüfung: Frameüberlauf")?;
    }
    if frames != auftrag.frames {
        return Err(format!(
            "Aufnahmeprüfung: {} Frames erwartet, {frames} gelesen",
            auftrag.frames
        ));
    }
    Ok(frames)
}

#[cfg(test)]
mod tests {
    use super::*;

    fn schreibe(pfad: &Path, kanaele: u16, frames: usize) {
        let mut w = super::super::WavSchreiber::neu(pfad, 48_000, kanaele).unwrap();
        w.schreibe(&vec![0.25; frames * usize::from(kanaele)])
            .unwrap();
        w.sichere().unwrap();
    }

    #[test]
    fn aufnahmepruefung_findet_trunkierung_und_falschen_zaehler() {
        let ordner = crate::testordner::Testordner::neu("aufnahmepruefung");
        let datei = ordner.join("take.wav");
        schreibe(&datei, 2, 960);
        let mut auftrag = Pruefauftrag {
            dateien: vec![datei.clone()],
            frames: 960,
            abtastrate: 48_000,
            kanaele: 2,
        };
        assert_eq!(pruefe_geschlossen(&auftrag, &mut || false).unwrap(), 960);
        let heil = std::fs::read(&datei).unwrap();
        std::fs::write(&datei, &heil[..44 + 480 * 8]).unwrap();
        assert!(pruefe_geschlossen(&auftrag, &mut || false).is_err());
        schreibe(&datei, 2, 480);
        assert!(
            pruefe_geschlossen(&auftrag, &mut || false)
                .unwrap_err()
                .contains("960 Frames erwartet, 480 gelesen")
        );
        auftrag.frames = 480;
        assert_eq!(pruefe_geschlossen(&auftrag, &mut || false).unwrap(), 480);
        assert!(pruefe_geschlossen(&auftrag, &mut || true).is_err());
    }

    #[test]
    fn aufnahmepruefung_mehrkanal_teile_und_leerer_schlussteil() {
        let ordner = crate::testordner::Testordner::neu("aufnahmepruefung-teile");
        let datei = ordner.join("take.wav");
        let dateien = teildateien(&datei, 3);
        assert_eq!(dateien[1], ordner.join("take.002.wav"));
        schreibe(&dateien[0], 6, 480);
        schreibe(&dateien[1], 6, 240);
        schreibe(&dateien[2], 6, 0);
        let mut auftrag = Pruefauftrag {
            dateien,
            frames: 720,
            abtastrate: 48_000,
            kanaele: 6,
        };
        assert_eq!(pruefe_geschlossen(&auftrag, &mut || false).unwrap(), 720);
        auftrag.kanaele = 2;
        assert!(pruefe_geschlossen(&auftrag, &mut || false).is_err());
        auftrag.kanaele = 6;
        auftrag.abtastrate = 44_100;
        assert!(pruefe_geschlossen(&auftrag, &mut || false).is_err());
    }

    #[test]
    fn aufnahmepruefung_auftrag_entsteht_nach_dem_echten_writerende() {
        let ordner = crate::testordner::Testordner::neu("aufnahmepruefung-writerende");
        let datei = ordner.join("take.wav");
        let (mut producer, consumer) = rtrb::RingBuffer::new(6000);
        let (sender, rueckgabe) = std::sync::mpsc::channel();
        let recorder = super::super::Aufnahme::starte_mit_teilgrenze(
            &datei,
            48_000,
            6,
            consumer,
            sender,
            240 * 6 * 4,
        )
        .unwrap();
        for _ in 0..720 * 6 {
            producer.push(0.25).unwrap();
        }
        // Ohne Wartefrist sofort stoppen: der Join muss den noch ausstehenden Ringrest erfassen.
        let (ende, auftrag) = recorder.beende_mit_pruefauftrag();
        ende.unwrap();
        assert_eq!(auftrag.frames, 720);
        assert_eq!((auftrag.abtastrate, auftrag.kanaele), (48_000, 6));
        assert!(auftrag.dateien.len() >= 2, "echter Teilwechsel");
        assert_eq!(pruefe_geschlossen(&auftrag, &mut || false).unwrap(), 720);
        assert!(
            rueckgabe
                .recv_timeout(std::time::Duration::from_secs(1))
                .is_ok()
        );
    }

    #[test]
    fn aufnahmepruefung_leerer_take_braucht_gueltigen_kopf() {
        let ordner = crate::testordner::Testordner::neu("aufnahmepruefung-leer");
        let datei = ordner.join("take.wav");
        schreibe(&datei, 2, 0);
        let auftrag = Pruefauftrag {
            dateien: vec![datei.clone()],
            frames: 0,
            abtastrate: 48_000,
            kanaele: 2,
        };
        assert_eq!(pruefe_geschlossen(&auftrag, &mut || false).unwrap(), 0);
        std::fs::write(&datei, [0; 44]).unwrap();
        assert!(pruefe_geschlossen(&auftrag, &mut || false).is_err());
    }
}
