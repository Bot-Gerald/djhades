//! Begrenztes, streng geprueftes HUMX0001 statt Pickle im Engineprozess.
use super::{
    hash::Sha256,
    network::{Network, Tensor},
};
use std::{
    collections::BTreeMap,
    fs::File,
    io::{BufReader, Read, Seek, SeekFrom},
    path::{Path, PathBuf},
};

pub const TARGETS: [&str; 4] = ["vocals", "drums", "bass", "other"];
const LOCK: &str = include_str!("../../../../engine/src/analyze/umx/quellen.json");
/// Obergrenze je Gewichtsdatei; die vier festgelegten haben je 35.615.442 Byte.
const MAX_BYTES: u64 = 40_000_000;
/// Groesster Tensor: fc3 mit 4098 x 512 Werten.
const MAX_VALUES: usize = 4_000_000;
/// Lesestueck des Dekoders; ein Vielfaches von vier Byte.
const CHUNK: usize = 1 << 16;

pub fn directory() -> PathBuf {
    std::env::var_os("HADES_UMX_MODELLE")
        .map(PathBuf::from)
        .unwrap_or_else(|| {
            crate::orte::systemort()
                .unwrap_or_else(|| PathBuf::from("DJ HADES"))
                .join("modelle")
                .join("umxhq")
        })
}

/// Eine registrierte Gewichtsdatei: offener Griff, festgelegte Laenge und Pruefsumme.
struct Weight {
    file: File,
    bytes: u64,
    sha256: String,
}

pub struct Models {
    weights: Vec<Weight>,
}

impl Models {
    /// Prueft Ordner, Register und Laengen und haelt die Dateien fuer den ganzen
    /// Auftrag offen. Die SHA-256-Summe rechnet [`Models::load`] beim einzigen Lesen
    /// jeder Datei: Jede Gewichtsdatei wird je Auftrag genau einmal gelesen, gehasht
    /// und dekodiert, und ein Netz wird erst benutzt, wenn die gelesenen Bytes die
    /// festgelegte Summe haben.
    pub fn open(directory: &Path, cancel: &mut dyn FnMut() -> bool) -> Result<Self, String> {
        let ready: serde_json::Value = serde_json::from_reader(
            File::open(directory.join("bereit.json"))
                .map_err(|_| missing(directory))?
                .take(4096),
        )
        .map_err(|_| missing(directory))?;
        if ready["format"] != "HUMX0001" || ready["model"] != "umxhq" || ready["revision"] != 1 {
            return Err(missing(directory));
        }
        let lock: serde_json::Value = serde_json::from_str(LOCK).map_err(|e| e.to_string())?;
        let mut weights = Vec::new();
        for target in TARGETS {
            if cancel() {
                return Err("abgebrochen".into());
            }
            let entry = lock["files"]
                .as_array()
                .and_then(|entries| entries.iter().find(|e| e["target"] == target))
                .ok_or("Modellregister ungueltig")?;
            let (Some(bytes), Some(sha256)) = (entry["bytes"].as_u64(), entry["sha256"].as_str())
            else {
                return Err("Modellregister ungueltig".into());
            };
            let file = open_weight(&directory.join(format!("{target}.humx")))
                .map_err(|_| missing(directory))?;
            let size = file.metadata().map_err(|e| e.to_string())?.len();
            if size > MAX_BYTES || size != bytes {
                return Err(checksum(target));
            }
            weights.push(Weight {
                file,
                bytes,
                sha256: sha256.to_string(),
            });
        }
        Ok(Self { weights })
    }

    /// Liest, hasht und dekodiert ein Netz in einem Durchgang. Nur ein Netz ist
    /// resident; `separate` laedt jedes Ziel genau einmal je Auftrag. Kein roher
    /// Bytepuffer neben den Tensoren: Gelesen wird in Stuecken von 64 KiB direkt in die
    /// Werte.
    pub(super) fn load(
        &mut self,
        target: usize,
        cancel: &mut dyn FnMut() -> bool,
    ) -> Result<Network, String> {
        self.load_shaped(target, 2049, 1487, 512, cancel)
    }

    /// Derselbe Weg mit genannten Netzmassen; die Tests laden damit Kleinnetze.
    fn load_shaped(
        &mut self,
        target: usize,
        bins: usize,
        input_bins: usize,
        hidden: usize,
        cancel: &mut dyn FnMut() -> bool,
    ) -> Result<Network, String> {
        let name = TARGETS.get(target).ok_or("Unbekanntes Instrument")?;
        let weight = self
            .weights
            .get_mut(target)
            .ok_or("Unbekanntes Instrument")?;
        weight
            .file
            .seek(SeekFrom::Start(0))
            .map_err(|e| e.to_string())?;
        let mut reader = Hashing {
            inner: BufReader::with_capacity(CHUNK, (&mut weight.file).take(weight.bytes + 1)),
            hasher: Sha256::new(),
            count: 0,
        };
        let decoded = decode(&mut reader, bins, input_bins, hidden, cancel);
        let Hashing { hasher, count, .. } = reader;
        match decoded {
            Err(error) if error == "abgebrochen" => Err(error),
            // Erst die Pruefsumme, dann das Netz: Wer andere Bytes liest als die
            // festgelegten, bekommt keine Rechnung, auch nicht mit gueltigem Format.
            Ok(network) if count == weight.bytes && hasher.finish() == weight.sha256 => Ok(network),
            _ => Err(checksum(name)),
        }
    }
}

/// Zaehlt und hasht genau die Bytes, die der Dekoder verbraucht.
struct Hashing<R> {
    inner: R,
    hasher: Sha256,
    count: u64,
}

impl<R: Read> Read for Hashing<R> {
    fn read(&mut self, buffer: &mut [u8]) -> std::io::Result<usize> {
        let count = self.inner.read(buffer)?;
        self.hasher.update(&buffer[..count]);
        self.count += count as u64;
        Ok(count)
    }
}

#[cfg(windows)]
fn open_weight(path: &Path) -> std::io::Result<File> {
    use std::os::windows::fs::OpenOptionsExt;
    // Kein WRITE/DELETE-Sharing: Hash und Tensorread sehen dieselben Bytes.
    std::fs::OpenOptions::new()
        .read(true)
        .share_mode(1)
        .open(path)
}
#[cfg(not(windows))]
fn open_weight(path: &Path) -> std::io::Result<File> {
    File::open(path)
}

pub fn missing(directory: &Path) -> String {
    format!(
        "nicht verfügbar: Das Modell dafür liegt DJ HADES nicht bei. Gesucht wurde es in {}.",
        directory.display()
    )
}

fn checksum(target: &str) -> String {
    format!("nicht verfügbar: Die Prüfsumme des UMX-HQ-Modells {target} stimmt nicht.")
}

fn decode(
    reader: &mut impl Read,
    bins: usize,
    input_bins: usize,
    hidden: usize,
    cancel: &mut dyn FnMut() -> bool,
) -> Result<Network, String> {
    fn exact<const N: usize>(reader: &mut impl Read) -> Result<[u8; N], String> {
        let mut bytes = [0u8; N];
        reader
            .read_exact(&mut bytes)
            .map_err(|_| "Verkuerztes Modell".to_string())?;
        Ok(bytes)
    }
    if exact::<8>(reader)? != *b"HUMX0001" || u32::from_le_bytes(exact::<4>(reader)?) != 43 {
        return Err("Falsches Modellformat".into());
    }
    let mut tensors = BTreeMap::new();
    let mut chunk = vec![0u8; CHUNK];
    for _ in 0..43 {
        if cancel() {
            return Err("abgebrochen".into());
        }
        let length = u16::from_le_bytes(exact::<2>(reader)?) as usize;
        if length > 100 {
            return Err("Tensorname zu lang".into());
        }
        let mut name = vec![0u8; length];
        reader
            .read_exact(&mut name)
            .map_err(|_| "Verkuerztes Modell".to_string())?;
        let name = String::from_utf8(name).map_err(|e| e.to_string())?;
        let rank = exact::<1>(reader)?[0];
        if !(1..=2).contains(&rank) {
            return Err("Falscher Tensorrang".into());
        }
        let mut shape = Vec::new();
        let mut count = 1usize;
        for _ in 0..rank {
            let dim = u32::from_le_bytes(exact::<4>(reader)?) as usize;
            count = count
                .checked_mul(dim)
                .filter(|n| *n <= MAX_VALUES)
                .ok_or("Tensor zu gross")?;
            shape.push(dim);
        }
        let mut values = Vec::new();
        values
            .try_reserve_exact(count)
            .map_err(|_| "Kein Speicher fuer das Modell".to_string())?;
        let mut remaining = count * 4;
        while remaining > 0 {
            let take = remaining.min(chunk.len());
            reader
                .read_exact(&mut chunk[..take])
                .map_err(|_| "Verkuerztes Modell".to_string())?;
            values.extend(
                chunk[..take]
                    .as_chunks::<4>()
                    .0
                    .iter()
                    .map(|b| f32::from_le_bytes(*b)),
            );
            remaining -= take;
        }
        if tensors.insert(name, Tensor { shape, values }).is_some() {
            return Err("Doppelter Tensor".into());
        }
    }
    let mut probe = [0u8; 1];
    if reader.read(&mut probe).map_err(|e| e.to_string())? != 0 {
        return Err("Anhang am Modell".into());
    }
    let network = Network {
        tensors,
        bins,
        input_bins,
        hidden,
    };
    network.validate()?;
    Ok(network)
}

#[cfg(test)]
mod tests {
    use super::*;
    #[test]
    fn kein_pickle_keine_unbegrenzten_dimensionen() {
        assert!(decode(&mut &b"pickle"[..], 2, 1, 2, &mut || false).is_err());
        let mut bytes = b"HUMX0001".to_vec();
        bytes.extend(43u32.to_le_bytes());
        bytes.extend(1u16.to_le_bytes());
        bytes.push(b'x');
        bytes.push(2);
        bytes.extend(u32::MAX.to_le_bytes());
        bytes.extend(u32::MAX.to_le_bytes());
        assert!(decode(&mut bytes.as_slice(), 2, 1, 2, &mut || false).is_err());
    }

    /// Ein Netz wird einmal gelesen, dabei gehasht und dekodiert. Gute Datei: Netz da.
    /// Ein einziges geaendertes Byte bei unveraenderter Laenge: keine Rechnung, sondern
    /// der Pruefsummensatz.
    #[test]
    fn netz_wird_beim_einzigen_lesen_gehasht_und_abgewiesen_wenn_ein_byte_kippt() {
        let fixtures: serde_json::Value =
            serde_json::from_str(include_str!("../../../../proben/umx/kleinnetz.json")).unwrap();
        let mut bytes = b"HUMX0001".to_vec();
        bytes.extend(43u32.to_le_bytes());
        let tensors = fixtures[0]["tensors"].as_object().unwrap();
        for (name, tensor) in tensors {
            bytes.extend((name.len() as u16).to_le_bytes());
            bytes.extend(name.as_bytes());
            let shape: Vec<u32> = tensor["shape"]
                .as_array()
                .unwrap()
                .iter()
                .map(|v| v.as_u64().unwrap() as u32)
                .collect();
            bytes.push(shape.len() as u8);
            for dim in shape {
                bytes.extend(dim.to_le_bytes());
            }
            for value in tensor["values"].as_array().unwrap() {
                bytes.extend((value.as_f64().unwrap() as f32).to_le_bytes());
            }
        }
        let mut sha = Sha256::new();
        sha.update(&bytes);
        let summe = sha.finish();
        let folder = crate::testordner::Testordner::neu("umxhq-einmal-lesen");
        let gut = folder.join("gut.humx");
        std::fs::write(&gut, &bytes).unwrap();
        let mut kaputt_bytes = bytes.clone();
        let mitte = kaputt_bytes.len() / 2;
        kaputt_bytes[mitte] ^= 0x01;
        let kaputt = folder.join("kaputt.humx");
        std::fs::write(&kaputt, &kaputt_bytes).unwrap();
        let models = |pfad: &Path| Models {
            weights: vec![Weight {
                file: open_weight(pfad).unwrap(),
                bytes: bytes.len() as u64,
                sha256: summe.clone(),
            }],
        };
        // Kleinnetz statt 2049/1487/512: derselbe Lade- und Pruefweg.
        let mut gute = models(&gut);
        assert!(gute.load_shaped(0, 2, 1, 2, &mut || false).is_ok());
        assert!(
            gute.load_shaped(0, 2, 1, 2, &mut || false).is_ok(),
            "ein zweites Laden liest wieder von vorn"
        );
        assert_eq!(kaputt_bytes.len(), bytes.len(), "nur die Summe darf fallen");
        assert_eq!(
            models(&kaputt)
                .load_shaped(0, 2, 1, 2, &mut || false)
                .err()
                .expect("ein gekipptes Byte darf kein Netz ergeben"),
            checksum("vocals")
        );
        assert_eq!(
            gute.load_shaped(0, 2, 1, 2, &mut || true).err().as_deref(),
            Some("abgebrochen")
        );
    }
}
