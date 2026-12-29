//! Begrenzter PCM-Arbeitsstrom auf Platte, ausschließlich im Offlineworker.
//! Das Betriebssystem entfernt die eigene Datei beim Schließen, auch nach Panik.
use std::fs::{File, OpenOptions};
use std::io::{self, Read, Seek, SeekFrom, Write};
use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicU64, Ordering};

pub(crate) const BLOCK_FRAMES: usize = 8192;
static FOLGE: AtomicU64 = AtomicU64::new(0);

pub(crate) struct PcmSpool {
    datei: File,
    ordner: PathBuf,
    frames: u64,
}

impl PcmSpool {
    pub(crate) fn neu(ordner: &Path) -> io::Result<Self> {
        std::fs::create_dir_all(ordner)?;
        for _ in 0..128 {
            let pfad = ordner.join(format!(
                ".hades-pcm-{}-{}.arbeit",
                std::process::id(),
                FOLGE.fetch_add(1, Ordering::Relaxed)
            ));
            let mut optionen = OpenOptions::new();
            optionen.read(true).write(true).create_new(true);
            #[cfg(windows)]
            {
                use std::os::windows::fs::OpenOptionsExt;
                use windows::Win32::Storage::FileSystem::{
                    FILE_ATTRIBUTE_TEMPORARY, FILE_FLAG_DELETE_ON_CLOSE,
                };
                optionen
                    .share_mode(1 | 2 | 4)
                    .custom_flags(FILE_FLAG_DELETE_ON_CLOSE.0)
                    .attributes(FILE_ATTRIBUTE_TEMPORARY.0);
            }
            match optionen.open(&pfad) {
                Ok(datei) => {
                    // Auf Unix bleibt der geöffnete Griff nach unlink les-/schreibbar.
                    #[cfg(not(windows))]
                    std::fs::remove_file(&pfad)?;
                    return Ok(Self {
                        datei,
                        ordner: ordner.to_path_buf(),
                        frames: 0,
                    });
                }
                Err(e) if e.kind() == io::ErrorKind::AlreadyExists => continue,
                Err(e) => return Err(e),
            }
        }
        Err(io::Error::new(
            io::ErrorKind::AlreadyExists,
            "kein PCM-Tempname frei",
        ))
    }

    pub(crate) fn daneben(&self) -> io::Result<Self> {
        Self::neu(&self.ordner)
    }

    pub(crate) fn frames(&self) -> u64 {
        self.frames
    }

    pub(crate) fn schreibe(&mut self, pcm: &[f32]) -> io::Result<()> {
        self.ersetze(self.frames, pcm)
    }

    pub(crate) fn ersetze(&mut self, frame: u64, pcm: &[f32]) -> io::Result<()> {
        if !pcm.len().is_multiple_of(2) {
            return Err(io::Error::other("PCM-Block endet mitten im Frame"));
        }
        self.datei.seek(SeekFrom::Start(byteposition(frame)?))?;
        let mut bytes = Vec::with_capacity(BLOCK_FRAMES * 8);
        for block in pcm.chunks(BLOCK_FRAMES * 2) {
            bytes.clear();
            for v in block {
                bytes.extend_from_slice(&v.to_le_bytes());
            }
            self.datei.write_all(&bytes)?;
        }
        self.frames = self.frames.max(
            frame
                .checked_add(pcm.len() as u64 / 2)
                .ok_or_else(|| io::Error::other("PCM-Länge überläuft"))?,
        );
        Ok(())
    }

    pub(crate) fn lies(&mut self, frame: u64, pcm: &mut [f32]) -> io::Result<()> {
        if !pcm.len().is_multiple_of(2)
            || frame
                .checked_add(pcm.len() as u64 / 2)
                .is_none_or(|n| n > self.frames)
        {
            return Err(io::Error::other("PCM-Lesen außerhalb des Arbeitsstroms"));
        }
        self.datei.seek(SeekFrom::Start(byteposition(frame)?))?;
        let mut bytes = vec![0u8; BLOCK_FRAMES * 8];
        for block in pcm.chunks_mut(BLOCK_FRAMES * 2) {
            let bytes = &mut bytes[..block.len() * 4];
            self.datei.read_exact(bytes)?;
            for (v, b) in block.iter_mut().zip(bytes.as_chunks::<4>().0) {
                *v = f32::from_le_bytes(*b);
            }
        }
        Ok(())
    }

    pub(crate) fn kuerze(&mut self, frames: u64) -> io::Result<()> {
        if frames > self.frames {
            return Err(io::Error::other("PCM-Kürzung würde verlängern"));
        }
        self.datei.set_len(byteposition(frames)?)?;
        self.frames = frames;
        Ok(())
    }

    pub(crate) fn pruefe_wav(&self, bits: u16) -> io::Result<()> {
        pruefe_wav_frames(self.frames, bits)
    }
}

fn byteposition(frame: u64) -> io::Result<u64> {
    frame
        .checked_mul(8)
        .ok_or_else(|| io::Error::other("PCM-Position überläuft"))
}

/// RIFF bleibt RIFF: große Fassungen werden vor Veröffentlichung klar abgewiesen.
pub(crate) fn pruefe_wav_frames(frames: u64, bits: u16) -> io::Result<()> {
    pruefe_wav_frames_mit_zusatz(frames, bits, 0)
}

/// Dieselbe Grenze samt Chunks, die hinter den Daten angehängt werden (WAV-INFO, Herkunft):
/// Der RIFF-Zähler trägt `36 + Daten + Zusatz`. Ohne diese Reserve wiese erst
/// `exportinfo::ergaenze` am fertigen Export ab — nach dem vollen Render.
pub(crate) fn pruefe_wav_frames_mit_zusatz(frames: u64, bits: u16, zusatz: u64) -> io::Result<()> {
    if frames
        .checked_mul(2 * u64::from(bits / 8))
        .and_then(|n| n.checked_add(zusatz))
        .is_none_or(|n| n > u64::from(u32::MAX) - 36)
    {
        return Err(io::Error::other(
            "WAV überschreitet die RIFF-Grenze von 4 GiB; FLAC oder einen kleineren Bereich wählen",
        ));
    }
    Ok(())
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn spool_behaelt_bits_und_raeumt_auch_nach_panik_auf() {
        let ordner = crate::testordner::Testordner::neu("spool");
        let original = [0.0f32, -0.0, f32::from_bits(0x7fc00001), -0.1234567];
        let result = std::panic::catch_unwind(|| {
            let mut spool = PcmSpool::neu(ordner.pfad()).unwrap();
            spool.schreibe(&original).unwrap();
            let mut gelesen = [0.0; 4];
            spool.lies(0, &mut gelesen).unwrap();
            assert_eq!(original.map(f32::to_bits), gelesen.map(f32::to_bits));
            spool.kuerze(1).unwrap();
            assert_eq!(spool.frames(), 1);
            panic!("eigene Abbruchgegenprobe");
        });
        assert!(result.is_err());
        assert_eq!(std::fs::read_dir(ordner.pfad()).unwrap().count(), 0);
        assert!(pruefe_wav_frames(u64::from(u32::MAX) / 8, 32).is_err());
    }

    /// Der angehängte INFO-Chunk zählt vor dem Render zur RIFF-Grenze.
    #[test]
    fn riff_grenze_rechnet_angehaengte_chunks_vorher_mit() {
        let grenze = (u64::from(u32::MAX) - 36) / 8;
        assert!(pruefe_wav_frames(grenze, 32).is_ok());
        let rest = u64::from(u32::MAX) - 36 - grenze * 8;
        assert!(pruefe_wav_frames_mit_zusatz(grenze, 32, rest).is_ok());
        assert!(pruefe_wav_frames_mit_zusatz(grenze, 32, rest + 1).is_err());
        assert!(pruefe_wav_frames_mit_zusatz(grenze, 32, u64::MAX).is_err());
    }
}
