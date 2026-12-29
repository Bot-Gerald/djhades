//! Optionale INFO-Daten hinter dem fertigen WAV-Datenchunk. Nur eigene
//! Offline-Tempdateien; niemals eine laufende Aufnahme.
//!
//! Zeichensatz: Ohne `CSET`-Chunk schreibt die RIFF-Spezifikation (Microsoft/IBM,
//! *Multimedia Programming Interface and Data Specifications 1.0*) ISO 8859-1 als
//! Zeichensatz der INFO-Texte vor.
use std::fs::OpenOptions;
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::Path;

/// Höchstens so viele Bytes hängt [`ergaenze`] an: `LIST`-Kopf samt `INFO` (12), `INAM` mit
/// höchstens 1024 Zeichen, NUL und Füllbyte (1034) und `ISFT` „DJ HADES“ (18). Die RIFF-Grenze
/// rechnet damit vor dem Render, nicht erst am fertigen Export.
pub(super) const INFO_MAX_BYTES: u64 = 12 + 1034 + 18;

pub(super) fn ergaenze(pfad: &Path, titel: &str) -> io::Result<()> {
    let mut datei = OpenOptions::new().read(true).write(true).open(pfad)?;
    let mut kopf = [0_u8; 12];
    datei.read_exact(&mut kopf)?;
    if &kopf[..4] != b"RIFF" || &kopf[8..] != b"WAVE" {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "kein RIFF-WAVE-Export",
        ));
    }
    let laenge = datei.metadata()?.len();
    let riff = u32::from_le_bytes(kopf[4..8].try_into().map_err(io::Error::other)?);
    if u64::from(riff) + 8 != laenge || !laenge.is_multiple_of(2) {
        return Err(io::Error::new(
            io::ErrorKind::InvalidData,
            "unvollstaendiger WAV-Export",
        ));
    }
    let info = info_chunk(titel);
    let neu = laenge
        .checked_add(info.len() as u64)
        .and_then(|n| n.checked_sub(8))
        .and_then(|n| u32::try_from(n).ok())
        .ok_or_else(|| {
            io::Error::new(
                io::ErrorKind::InvalidData,
                "RIFF-Groessenlimit durch INFO ueberschritten",
            )
        })?;
    datei.seek(SeekFrom::End(0))?;
    datei.write_all(&info)?;
    datei.seek(SeekFrom::Start(4))?;
    datei.write_all(&neu.to_le_bytes())?;
    datei.sync_all()
}

/// Ein Text als ISO 8859-1 (die Vorgabe der RIFF-Spezifikation ohne `CSET`): höchstens 1024
/// Zeichen ohne Steuerzeichen, U+0000 bis U+00FF als ein Byte, alles darüber als `?`.
fn latin1(text: &str) -> Vec<u8> {
    text.chars()
        .filter(|c| !c.is_control())
        .take(1024)
        .map(|c| u8::try_from(u32::from(c)).unwrap_or(b'?'))
        .collect()
}

fn info_chunk(titel: &str) -> Vec<u8> {
    let mut inhalt = b"INFO".to_vec();
    // Keine eingebetteten Terminatoren; jedes Feld auf WORD ausrichten.
    for (kennung, text) in [(b"INAM", latin1(titel)), (b"ISFT", b"DJ HADES".to_vec())] {
        inhalt.extend_from_slice(kennung);
        inhalt.extend_from_slice(&((text.len() + 1) as u32).to_le_bytes());
        inhalt.extend_from_slice(&text);
        inhalt.push(0);
        if !(text.len() + 1).is_multiple_of(2) {
            inhalt.push(0);
        }
    }
    let mut chunk = b"LIST".to_vec();
    chunk.extend_from_slice(&(inhalt.len() as u32).to_le_bytes());
    chunk.extend(inhalt);
    chunk
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn info_hat_feldgroessen_terminatoren_und_word_padding() {
        for titel in ["", "a", "ab", "Grün", "a\0b\nc"] {
            let bytes = info_chunk(titel);
            assert_eq!(&bytes[..4], b"LIST");
            assert_eq!(
                u32::from_le_bytes(bytes[4..8].try_into().unwrap()) as usize + 8,
                bytes.len()
            );
            assert_eq!(&bytes[8..12], b"INFO");
            let mut offset = 12;
            for (id, text) in [(b"INAM", latin1(titel)), (b"ISFT", b"DJ HADES".to_vec())] {
                assert_eq!(&bytes[offset..offset + 4], id);
                let n =
                    u32::from_le_bytes(bytes[offset + 4..offset + 8].try_into().unwrap()) as usize;
                assert_eq!(&bytes[offset + 8..offset + 8 + n - 1], text.as_slice());
                assert_eq!(bytes[offset + 8 + n - 1], 0);
                offset += 8 + n + n % 2;
            }
            assert_eq!(offset, bytes.len());
        }
    }

    /// Ohne `CSET` liest ein spezifikationstreuer Leser ISO 8859-1 — „ü“ ist dort ein Byte
    /// (0xFC), nicht die zwei UTF-8-Bytes 0xC3 0xBC. Zeichen über U+00FF werden `?`.
    #[test]
    fn inam_ist_iso_8859_1_und_die_reserve_deckt_den_laengsten_titel() {
        let bytes = info_chunk("Grün € ß");
        let inam = &bytes[20..20 + "Grün € ß".chars().count()];
        assert_eq!(inam, &[b'G', b'r', 0xFC, b'n', b' ', b'?', b' ', 0xDF]);
        assert!(
            !bytes.windows(2).any(|w| w == [0xC3, 0xBC]),
            "Kontrolle: kein UTF-8-ü"
        );
        // Die feste Reserve ist eine echte Obergrenze: 2000 Zeichen werden auf 1024 gekürzt.
        let lang = "ä".repeat(2000);
        assert_eq!(info_chunk(&lang).len() as u64, INFO_MAX_BYTES);
        assert!(info_chunk("").len() as u64 <= INFO_MAX_BYTES);
    }

    #[test]
    fn info_veraendert_keinen_audioframe_und_wird_wieder_dekodiert() {
        let ordner = crate::testordner::Testordner::neu("checka-info");
        let pfad = ordner.pfad().join("mix.wav");
        let pcm = [0.25_f32, -0.25, 0.5, -0.5];
        {
            let mut writer = crate::aufnahme::WavSchreiber::neu(&pfad, 8000, 2).unwrap();
            writer.schreibe(&pcm).unwrap();
            writer.sichere().unwrap();
        }
        let alt = std::fs::read(&pfad).unwrap();
        ergaenze(&pfad, "Mix ä").unwrap();
        let neu = std::fs::read(&pfad).unwrap();
        assert_eq!(&alt[8..], &neu[8..alt.len()]);
        assert_eq!(
            u32::from_le_bytes(neu[4..8].try_into().unwrap()) as usize + 8,
            neu.len()
        );
        assert_eq!(&neu[alt.len()..alt.len() + 4], b"LIST");
        let gelesen = crate::decode::lade(&pfad).unwrap();
        assert_eq!(gelesen.frames(), 2);
        assert_eq!(gelesen.frame(0), (pcm[0], pcm[1]));
        assert_eq!(gelesen.frame(1), (pcm[2], pcm[3]));
    }
}
