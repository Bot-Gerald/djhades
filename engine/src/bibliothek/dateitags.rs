//! Begrenzter WAV-Tagleser im Analysepfad.
//!
//! PCM wird nur uebersprungen. INFO und ID3 bleiben getrennt, damit ID3
//! unabhaengig von der Chunkfolge Vorrang hat. Genre bleibt getrennt von
//! frei vergebenen Schlagworten, unbekannte Tags werden uebersprungen.

use std::io::{Read, Seek, SeekFrom};
use std::path::Path;

use symphonia::core::formats::FormatReader;
use symphonia::core::meta::StandardTag;

use super::Eintrag;

const MAX_TAG_BYTES: usize = 1024 * 1024;
const MAX_CHUNKS: usize = 4096;
const MAX_TEXT_BYTES: usize = 4096;

#[cfg(test)]
mod tests;

#[derive(Default)]
pub(super) struct FileTags {
    title: Option<String>,
    artist: Option<String>,
    album: Option<String>,
    genre: Option<String>,
}

impl FileTags {
    pub(super) fn from_reader(reader: &mut dyn FormatReader) -> Self {
        let mut tags = Self::default();
        let mut metadata = reader.metadata();
        // Neuere nichtleere Werte gewinnen; eine partielle Revision darf
        // Album oder Interpret einer aelteren Revision nicht verschlucken.
        loop {
            if let Some(revision) = metadata.current() {
                for tag in &revision.media.tags {
                    let (field, value) = match tag.std.as_ref() {
                        Some(StandardTag::TrackTitle(t)) => (&mut tags.title, t.to_string()),
                        Some(StandardTag::Artist(t)) => (&mut tags.artist, t.to_string()),
                        Some(StandardTag::Album(t)) => (&mut tags.album, t.to_string()),
                        Some(StandardTag::Genre(t)) => (&mut tags.genre, t.to_string()),
                        // BPM bleibt ausschliesslich Sache der eigenen Analyse.
                        _ => continue,
                    };
                    if let Some(text) = clean_text(&value) {
                        *field = Some(text);
                    }
                }
            }
            if metadata.pop().is_none() {
                break;
            }
        }
        tags
    }

    pub(super) fn apply_to(self, entry: &mut Eintrag) {
        if self.title.is_some() {
            entry.titel = self.title;
        }
        if self.artist.is_some() {
            entry.interpret = self.artist;
        }
        if self.album.is_some() {
            entry.album = self.album;
        }
        if self.genre.is_some() {
            entry.genre = self.genre;
        }
    }

    fn set_info(&mut self, id: &[u8], data: &[u8]) {
        let field = match id {
            b"INAM" => &mut self.title,
            b"IART" => &mut self.artist,
            b"IPRD" => &mut self.album,
            b"IGNR" => &mut self.genre,
            _ => return,
        };
        let bytes = &data[..data.iter().position(|b| *b == 0).unwrap_or(data.len())];
        let text = match std::str::from_utf8(bytes) {
            Ok(text) => text.to_owned(),
            Err(_) => decode_windows_text(bytes),
        };
        if let Some(text) = clean_text(&text) {
            *field = Some(text);
        }
    }
}

fn clean_text(text: &str) -> Option<String> {
    let text = text.split('\0').next()?.trim();
    if text.is_empty() {
        return None;
    }
    let text: String = text
        .chars()
        .filter(|c| !c.is_control())
        .take(1024)
        .collect();
    (!text.is_empty()).then_some(text)
}

/// RIFF-INFO ist oft Windows-1252, gelegentlich bereits UTF-8.
fn decode_windows_text(bytes: &[u8]) -> String {
    const SPECIAL: [char; 32] = [
        '€', '�', '‚', 'ƒ', '„', '…', '†', '‡', 'ˆ', '‰', 'Š', '‹', 'Œ', '�', 'Ž', '�', '�', '‘',
        '’', '“', '”', '•', '–', '—', '˜', '™', 'š', '›', 'œ', '�', 'ž', 'Ÿ',
    ];
    bytes
        .iter()
        .map(|&b| {
            if (0x80..=0x9f).contains(&b) {
                SPECIAL[usize::from(b - 0x80)]
            } else {
                char::from(b)
            }
        })
        .collect()
}

pub(super) fn read_wave(path: &Path, entry: &mut Eintrag) {
    let Ok(mut file) = std::fs::File::open(path) else {
        return;
    };
    let Ok(length) = file.metadata().map(|m| m.len()) else {
        return;
    };
    let mut header = [0; 12];
    if file.read_exact(&mut header).is_err() || &header[..4] != b"RIFF" || &header[8..] != b"WAVE" {
        return;
    }
    let declared = u32::from_le_bytes(header[4..8].try_into().unwrap_or_default());
    let end = if declared == u32::MAX {
        length
    } else {
        length.min(u64::from(declared) + 8)
    };
    let mut position = 12u64;
    let mut remaining = MAX_TAG_BYTES;
    let mut info = FileTags::default();
    let mut id3 = FileTags::default();
    for _ in 0..MAX_CHUNKS {
        if position + 8 > end || file.seek(SeekFrom::Start(position)).is_err() {
            break;
        }
        let mut chunk = [0; 8];
        if file.read_exact(&mut chunk).is_err() {
            break;
        }
        let size = u32::from_le_bytes(chunk[4..].try_into().unwrap_or_default());
        let next = position + 8 + u64::from(size);
        if next > end {
            break;
        }
        let is_info = if &chunk[..4] == b"LIST" && size >= 4 {
            let mut form = [0; 4];
            file.read_exact(&mut form).is_ok() && &form == b"INFO"
        } else {
            false
        };
        let is_id3 = chunk[..4].eq_ignore_ascii_case(b"id3 ");
        let payload_size = size as usize - if is_info { 4 } else { 0 };
        if (is_info || is_id3) && payload_size <= remaining {
            remaining -= payload_size;
            let mut data = vec![0; payload_size];
            if file.read_exact(&mut data).is_err() {
                break;
            }
            if is_info {
                read_info(&data, &mut info);
            } else {
                read_id3(&data, &mut id3);
            }
        }
        position = next + u64::from(size & 1);
    }
    info.apply_to(entry);
    id3.apply_to(entry);
}

fn read_info(mut data: &[u8], tags: &mut FileTags) {
    for _ in 0..MAX_CHUNKS {
        if data.len() < 8 {
            break;
        }
        let size = u32::from_le_bytes(data[4..8].try_into().unwrap_or_default()) as usize;
        let Some(payload) = data.get(8..8usize.saturating_add(size)) else {
            break;
        };
        if payload.len() <= MAX_TEXT_BYTES {
            tags.set_info(&data[..4], payload);
        }
        let Some(rest) = data.get(8usize.saturating_add(size).saturating_add(size & 1)..) else {
            break;
        };
        data = rest;
    }
}

fn sync_size(data: &[u8]) -> Option<usize> {
    if data.len() != 4 || data.iter().any(|b| b & 0x80 != 0) {
        return None;
    }
    Some(
        data.iter()
            .fold(0usize, |size, b| (size << 7) | usize::from(*b)),
    )
}

fn deunsync(data: &[u8]) -> Vec<u8> {
    let mut result = Vec::with_capacity(data.len());
    for (index, &byte) in data.iter().enumerate() {
        if byte != 0 || index == 0 || data[index - 1] != 0xff {
            result.push(byte);
        }
    }
    result
}

fn read_id3(data: &[u8], tags: &mut FileTags) {
    if data.len() < 10 || &data[..3] != b"ID3" || !(2..=4).contains(&data[3]) {
        return;
    }
    let version = data[3];
    let flags = data[5];
    let Some(size) = sync_size(&data[6..10]) else {
        return;
    };
    let Some(mut frames) = data.get(10..10 + size) else {
        return;
    };
    // ID3v2.2-Kompression hat hier keinen Leser.
    if version == 2 && flags & 0x40 != 0 {
        return;
    }
    let decoded;
    if version < 4 && flags & 0x80 != 0 {
        decoded = deunsync(frames);
        frames = &decoded;
    }
    if version >= 3 && flags & 0x40 != 0 {
        if frames.len() < 4 {
            return;
        }
        let skip = if version == 4 {
            let Some(size) = sync_size(&frames[..4]) else {
                return;
            };
            if size < 6 {
                return;
            }
            size
        } else {
            4usize.saturating_add(
                u32::from_be_bytes(frames[..4].try_into().unwrap_or_default()) as usize,
            )
        };
        let Some(rest) = frames.get(skip..) else {
            return;
        };
        frames = rest;
    }
    for _ in 0..MAX_CHUNKS {
        let header_size = if version == 2 { 6 } else { 10 };
        if frames.len() < header_size || frames[0] == 0 {
            break;
        }
        let id_size = if version == 2 { 3 } else { 4 };
        let id = &frames[..id_size];
        if !id
            .iter()
            .all(|b| b.is_ascii_uppercase() || b.is_ascii_digit())
        {
            break;
        }
        let size = match version {
            2 => {
                (usize::from(frames[3]) << 16)
                    | (usize::from(frames[4]) << 8)
                    | usize::from(frames[5])
            }
            3 => u32::from_be_bytes(frames[4..8].try_into().unwrap_or_default()) as usize,
            _ => match sync_size(&frames[4..8]) {
                Some(size) => size,
                None => break,
            },
        };
        let Some(mut payload) = frames.get(header_size..header_size.saturating_add(size)) else {
            break;
        };
        let field = match id {
            b"TIT2" | b"TT2" => Some(&mut tags.title),
            b"TPE1" | b"TP1" => Some(&mut tags.artist),
            b"TALB" | b"TAL" => Some(&mut tags.album),
            b"TCON" | b"TCO" => Some(&mut tags.genre),
            _ => None,
        };
        let frame_flags = if version == 2 { 0 } else { frames[9] };
        // Komprimierte/verschluesselte Frames nicht als Text missverstehen.
        let unsupported = if version == 3 {
            frame_flags & 0xc0 != 0
        } else {
            frame_flags & 0x0c != 0
        };
        if let Some(field) = field
            && !unsupported
            && size <= MAX_TEXT_BYTES
        {
            let decoded;
            if version == 4 && (flags & 0x80 != 0 || frame_flags & 2 != 0) {
                decoded = deunsync(payload);
                payload = &decoded;
            }
            let group = (version == 3 && frame_flags & 0x20 != 0)
                || (version == 4 && frame_flags & 0x40 != 0);
            let skip = usize::from(group)
                + if version == 4 && frame_flags & 1 != 0 {
                    4
                } else {
                    0
                };
            if let Some(text) = payload.get(skip..).and_then(id3_text) {
                *field = Some(text);
            }
        }
        frames = &frames[header_size + size..];
    }
}

fn id3_text(data: &[u8]) -> Option<String> {
    let (&encoding, bytes) = data.split_first()?;
    let text = match encoding {
        0 => bytes.iter().map(|&b| char::from(b)).collect(),
        3 => std::str::from_utf8(bytes).ok()?.to_owned(),
        1 | 2 => {
            let (little, bytes) = if encoding == 1 {
                match bytes.get(..2)? {
                    [0xff, 0xfe] => (true, &bytes[2..]),
                    [0xfe, 0xff] => (false, &bytes[2..]),
                    _ => return None,
                }
            } else {
                (false, bytes)
            };
            let words: Vec<u16> = bytes
                .as_chunks::<2>()
                .0
                .iter()
                .map(|&b| {
                    if little {
                        u16::from_le_bytes(b)
                    } else {
                        u16::from_be_bytes(b)
                    }
                })
                .collect();
            String::from_utf16(&words).ok()?
        }
        _ => return None,
    };
    clean_text(&text)
}
