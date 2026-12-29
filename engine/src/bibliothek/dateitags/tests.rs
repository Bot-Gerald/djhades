use super::*;
use crate::bibliothek::{Bibliothek, lies_kopf, merke_dateitags, scanne};

#[test]
fn ordnerfilter_trifft_nur_den_exakten_elternpfad_und_kombiniert_playlist_und_suche() {
    let mut library = Bibliothek::default();
    for (name, path, bpm) in [
        ("a", "C:/Meine  Musik/Set/a.wav", 124.0),
        ("b", "C:/Meine  Musik/Set/b.wav", 90.0),
        ("c", "C:/Meine  Musik/Set/Kind/c.wav", 124.0),
        ("d", "D:/Meine  Musik/Set/d.wav", 124.0),
        ("e", "C:/Meine  Musik/Set2/e.wav", 124.0),
        ("f", "C:/f.wav", 124.0),
    ] {
        library.eintraege.push(Eintrag {
            pfad: path.replace('/', "\\"),
            name: name.into(),
            bpm: Some(bpm),
            ..Default::default()
        });
    }
    library.playlists.push(crate::bibliothek::Playlist {
        name: "Set".into(),
        pfade: vec![
            library.eintraege[0].pfad.clone(),
            library.eintraege[2].pfad.clone(),
        ],
    });
    let query = r#"ordner:"c:\MEINE  MUSIK\set\""#;
    let names = |query: &str, playlist| {
        crate::bibliothek::suche(&library, query, playlist, usize::MAX)
            .into_iter()
            .map(|e| e.name.as_str())
            .collect::<Vec<_>>()
    };
    assert_eq!(names(query, None), vec!["a", "b"]);
    assert_eq!(names(&format!("{query} bpm:>=120"), None), vec!["a"]);
    assert_eq!(names(query, Some("Set")), vec!["a"]);
    assert_eq!(names("folder:C:/", None), vec!["f"]);
    assert!(names("ordner:C:/fehlt", None).is_empty());
}

fn chunk(id: &[u8; 4], payload: &[u8]) -> Vec<u8> {
    let mut bytes = id.to_vec();
    bytes.extend_from_slice(&(payload.len() as u32).to_le_bytes());
    bytes.extend_from_slice(payload);
    if !payload.len().is_multiple_of(2) {
        bytes.push(0);
    }
    bytes
}

fn info(fields: &[(&[u8; 4], &[u8])]) -> Vec<u8> {
    let mut bytes = b"INFO".to_vec();
    for (id, text) in fields {
        bytes.extend(chunk(id, text));
    }
    chunk(b"LIST", &bytes)
}

fn wave(before: &[u8], after: &[u8]) -> Vec<u8> {
    let mut body = b"WAVE".to_vec();
    let mut format = Vec::new();
    for number in [1u16, 1] {
        format.extend_from_slice(&number.to_le_bytes());
    }
    for number in [8000u32, 16000] {
        format.extend_from_slice(&number.to_le_bytes());
    }
    for number in [2u16, 16] {
        format.extend_from_slice(&number.to_le_bytes());
    }
    body.extend(chunk(b"fmt ", &format));
    body.extend(before);
    body.extend(chunk(b"data", &[0; 256]));
    body.extend(after);
    let mut bytes = b"RIFF".to_vec();
    bytes.extend_from_slice(&(body.len() as u32).to_le_bytes());
    bytes.extend(body);
    bytes
}

fn sync_bytes(size: usize) -> [u8; 4] {
    [
        ((size >> 21) & 127) as u8,
        ((size >> 14) & 127) as u8,
        ((size >> 7) & 127) as u8,
        (size & 127) as u8,
    ]
}

fn id3(version: u8, fields: &[(&str, Vec<u8>)]) -> Vec<u8> {
    let mut frames = Vec::new();
    for (id, text) in fields {
        frames.extend_from_slice(id.as_bytes());
        match version {
            2 => frames.extend_from_slice(&(text.len() as u32).to_be_bytes()[1..]),
            3 => frames.extend_from_slice(&(text.len() as u32).to_be_bytes()),
            _ => frames.extend_from_slice(&sync_bytes(text.len())),
        }
        if version != 2 {
            frames.extend_from_slice(&[0, 0]);
        }
        frames.extend(text);
    }
    let mut bytes = vec![b'I', b'D', b'3', version, 0, 0];
    bytes.extend_from_slice(&sync_bytes(frames.len()));
    bytes.extend(frames);
    bytes
}

fn utf8(text: &str) -> Vec<u8> {
    let mut bytes = vec![3];
    bytes.extend_from_slice(text.as_bytes());
    bytes.push(0);
    bytes
}

#[test]
fn scan_liest_info_vor_und_hinter_pcm_mit_padding() {
    let folder = crate::testordner::Testordner::neu("info-scan");
    let tags = info(&[
        (b"IART", b"Mira Hell\0"),
        (b"IPRD", b"Ufer\0"),
        (b"INAM", b"Nacht\0"),
        (b"IGNR", b"House\0"),
    ]);
    std::fs::write(folder.join("vor.wav"), wave(&tags, &[])).unwrap();
    std::fs::write(folder.join("nach.wav"), wave(&chunk(b"JUNK", &[1]), &tags)).unwrap();
    let mut library = Bibliothek::default();
    let result = scanne(&mut library, &folder).unwrap();
    assert_eq!(result.neu, 2);
    assert_eq!(result.unlesbar, 0);
    assert_eq!(
        crate::bibliothek::suche(&library, "house", None, usize::MAX).len(),
        2
    );
    for entry in library.eintraege {
        assert_eq!(entry.interpret.as_deref(), Some("Mira Hell"));
        assert_eq!(entry.album.as_deref(), Some("Ufer"));
        assert_eq!(entry.titel.as_deref(), Some("Nacht"));
        assert_eq!(entry.genre.as_deref(), Some("House"));
        assert!(
            entry.tags.is_empty(),
            "IGNR ersetzt keine freien Schlagworte"
        );
        assert_eq!(entry.dauer_s, Some(0.016));
        assert!(entry.bpm.is_none());
    }
}

#[test]
fn info_liest_utf8_windows1252_und_nul_terminierung() {
    let folder = crate::testordner::Testordner::neu("info-encoding");
    let path = folder.join("unicode.wav");
    let tags = info(&[
        (b"IART", b"M\xfcller \x96 live\0falsch"),
        (b"IPRD", "Über die Brücke\0".as_bytes()),
        (b"INAM", b"   \0"),
    ]);
    std::fs::write(&path, wave(&tags, &[])).unwrap();
    let entry = lies_kopf(&path).unwrap();
    assert_eq!(entry.interpret.as_deref(), Some("Müller – live"));
    assert_eq!(entry.album.as_deref(), Some("Über die Brücke"));
    assert!(entry.titel.is_none());
    assert_eq!(entry.name, "unicode");
}

#[test]
fn wav_id3_22_23_24_hat_vorrang_unabhaengig_von_chunkfolge() {
    let folder = crate::testordner::Testordner::neu("id3-versionen");
    for version in [2, 3, 4] {
        let artist = if version == 2 { "TP1" } else { "TPE1" };
        let album = if version == 2 { "TAL" } else { "TALB" };
        let title = if version == 2 { "TT2" } else { "TIT2" };
        let genre = if version == 2 { "TCO" } else { "TCON" };
        let id3 = chunk(
            b"id3 ",
            &id3(
                version,
                &[
                    (artist, utf8("Kollektiv Ost")),
                    (album, utf8("Fahrplan")),
                    (title, utf8("Nachtzug")),
                    (genre, utf8("House")),
                ],
            ),
        );
        let info = info(&[(b"IART", b"alt\0"), (b"IPRD", b"alt\0")]);
        for reverse in [false, true] {
            let path = folder.join(format!("v{version}-{reverse}.wav"));
            let bytes = if reverse {
                wave(&id3, &info)
            } else {
                wave(&info, &id3)
            };
            std::fs::write(&path, bytes).unwrap();
            let entry = lies_kopf(&path).unwrap();
            assert_eq!(entry.interpret.as_deref(), Some("Kollektiv Ost"));
            assert_eq!(entry.album.as_deref(), Some("Fahrplan"));
            assert_eq!(entry.titel.as_deref(), Some("Nachtzug"));
            assert_eq!(entry.genre.as_deref(), Some("House"));
        }
    }
}

#[test]
fn id3_textkennt_latin1_utf16_bom_und_big_endian() {
    assert_eq!(id3_text(&[0, b'M', 0xfc, b'x', 0]).as_deref(), Some("Müx"));
    for little in [false, true] {
        let mut bytes = vec![1];
        bytes.extend_from_slice(if little { &[0xff, 0xfe] } else { &[0xfe, 0xff] });
        for word in "Überall 🎵\0".encode_utf16() {
            bytes.extend_from_slice(&if little {
                word.to_le_bytes()
            } else {
                word.to_be_bytes()
            });
        }
        assert_eq!(id3_text(&bytes).as_deref(), Some("Überall 🎵"));
        if !little {
            bytes.drain(1..3);
            bytes[0] = 2;
            assert_eq!(id3_text(&bytes).as_deref(), Some("Überall 🎵"));
        }
    }
    assert!(id3_text(&[1, 0, 0]).is_none(), "UTF-16 ohne BOM");
    assert!(id3_text(&[3, 0xff]).is_none(), "kaputtes UTF-8");
    assert!(id3_text(&[0, 7]).is_none(), "nur Steuerzeichen");
}

#[test]
fn id3_unsynchronisation_und_erweiterte_koepfe() {
    for version in [3, 4] {
        let mut bytes = id3(version, &[("TPE1", vec![0, b'A', 0xff, 0xe1, 0])]);
        let mut body = bytes.split_off(10);
        if version == 3 {
            // Globale Unsynchronisation: Framegroesse bezeichnet dekodierte Bytes.
            let index = body.iter().position(|b| *b == 0xff).unwrap();
            body.insert(index + 1, 0);
        } else {
            // v2.4: Framegroesse bezeichnet gespeicherte Bytes.
            body[9] = 2;
            body[7] += 1;
            let index = body.iter().position(|b| *b == 0xff).unwrap();
            body.insert(index + 1, 0);
        }
        let mut extended = if version == 3 {
            vec![0, 0, 0, 6, 0, 0, 0, 0, 0, 0]
        } else {
            vec![0, 0, 0, 6, 1, 0]
        };
        extended.extend(body);
        bytes[5] = if version == 3 { 0xc0 } else { 0x40 };
        bytes[6..10].copy_from_slice(&sync_bytes(extended.len()));
        bytes.extend(extended);
        let mut tags = FileTags::default();
        read_id3(&bytes, &mut tags);
        assert_eq!(tags.artist.as_deref(), Some("Aÿá"), "ID3v2.{version}");
    }
}

#[test]
fn unbekannte_bpm_und_verschluesselte_frames_werden_uebersprungen() {
    let mut bytes = id3(
        4,
        &[
            ("TBPM", utf8("200")),
            ("TPE1", utf8("geheim")),
            ("TALB", utf8("sichtbar")),
        ],
    );
    // Zweiter Frame: Verschluesselung, davor der komplette TBPM-Frame.
    bytes[10 + 10 + utf8("200").len() + 9] = 4;
    let mut tags = FileTags::default();
    read_id3(&bytes, &mut tags);
    assert!(tags.artist.is_none());
    assert_eq!(tags.album.as_deref(), Some("sichtbar"));
}

#[test]
fn defekte_und_uebergrosse_tags_lassen_gueltige_werte_stehen() {
    let folder = crate::testordner::Testordner::neu("taggrenzen");
    let path = folder.join("grenzen.wav");
    let mut after = info(&[(b"IART", b"bleibt\0")]);
    after.extend(info(&[(b"IPRD", &vec![b'x'; MAX_TAG_BYTES + 1])]));
    after.extend(chunk(b"ID3 ", b"ID3\x04\0\0\x7f\x7f\x7f\x7f"));
    after.extend(info(&[(b"IPRD", b"gueltig\0")]));
    // Gefaelschter Chunk darf weder einen riesigen Puffer anlegen noch ueber EOF lesen.
    after.extend_from_slice(b"LIST\xff\xff\xff\xffINFO");
    std::fs::write(&path, wave(&[], &after)).unwrap();
    let entry = lies_kopf(&path).unwrap();
    assert_eq!(entry.interpret.as_deref(), Some("bleibt"));
    assert_eq!(entry.album.as_deref(), Some("gueltig"));
}

#[test]
fn ungetaggte_und_abgeschnittene_wavs_bleiben_ohne_erfundene_tags() {
    let folder = crate::testordner::Testordner::neu("ohne-tags");
    let path = folder.join("leer.wav");
    std::fs::write(&path, wave(&[], &[])).unwrap();
    let entry = lies_kopf(&path).unwrap();
    assert!(entry.titel.is_none() && entry.interpret.is_none() && entry.album.is_none());
    for bytes in [
        Vec::new(),
        b"RIFF".to_vec(),
        b"RIFF\xff\xff\xff\xffWAVE".to_vec(),
    ] {
        std::fs::write(&path, bytes).unwrap();
        let mut entry = Eintrag::default();
        read_wave(&path, &mut entry);
        assert_eq!(entry, Eintrag::default());
    }
}

#[test]
fn gesamtbudget_und_chunkgrenze_sind_endlich() {
    let folder = crate::testordner::Testordner::neu("tagbudget");
    let path = folder.join("budget.wav");
    let mut after = chunk(b"id3 ", &vec![0; MAX_TAG_BYTES]);
    after.extend(info(&[(b"IART", b"zu spaet\0")]));
    std::fs::write(&path, wave(&[], &after)).unwrap();
    let mut entry = Eintrag::default();
    read_wave(&path, &mut entry);
    assert!(entry.interpret.is_none(), "kein zweites Tagbudget");
    let mut before = Vec::new();
    for _ in 0..MAX_CHUNKS {
        before.extend(chunk(b"JUNK", &[]));
    }
    std::fs::write(&path, wave(&before, &info(&[(b"IART", b"zu spaet\0")]))).unwrap();
    read_wave(&path, &mut entry);
    assert!(entry.interpret.is_none(), "hoechstens 4096 Chunks");
}

#[test]
fn mp3_id3_liefert_symfonia_tags_und_ergaenzt_partielle_revisionen() {
    let folder = crate::testordner::Testordner::neu("mp3");
    let path = folder.join("selbstgebaut.mp3");
    let mut bytes = id3(
        3,
        &[
            ("TPE1", vec![0, b'N', b'e', b'u', 0]),
            ("TIT2", vec![0, b'T', b'i', b't', b'e', b'l', 0]),
            ("TCON", vec![0, b'H', b'o', b'u', b's', b'e', 0]),
        ],
    );
    for _ in 0..6 {
        bytes.extend_from_slice(&[0xff, 0xfb, 0x90, 0]);
        bytes.extend_from_slice(&[0; 413]);
    }
    let mut old = [0; 128];
    old[..3].copy_from_slice(b"TAG");
    old[33..36].copy_from_slice(b"Alt");
    old[63..68].copy_from_slice(b"Album");
    bytes.extend(old);
    std::fs::write(&path, bytes).unwrap();
    let entry = lies_kopf(&path).expect("MP3-Kopf mit sechs gueltigen Framekoepfen");
    assert_eq!(entry.interpret.as_deref(), Some("Neu"));
    assert_eq!(entry.titel.as_deref(), Some("Titel"));
    assert_eq!(entry.album.as_deref(), Some("Album"));
    assert_eq!(entry.genre.as_deref(), Some("House"));
}

#[test]
fn flac_vorbiskommentare_liefert_symfonia() {
    let folder = crate::testordner::Testordner::neu("flac");
    let path = folder.join("selbstgebaut.flac");
    let mut writer = crate::flac::FlacSchreiber::neu(&path, 1, 8000, 256).unwrap();
    writer.schreibe(&[0.0; 256]).unwrap();
    writer.sichere().unwrap();
    let original = std::fs::read(&path).unwrap();
    let mut bytes = original[..4].to_vec();
    let mut position = 4;
    loop {
        let header = &original[position..position + 4];
        let size =
            (usize::from(header[1]) << 16) | (usize::from(header[2]) << 8) | usize::from(header[3]);
        bytes.push(header[0] & 127);
        bytes.extend_from_slice(&original[position + 1..position + 4 + size]);
        position += 4 + size;
        if header[0] & 128 != 0 {
            break;
        }
    }
    let mut comments = Vec::new();
    comments.extend_from_slice(&0u32.to_le_bytes());
    comments.extend_from_slice(&5u32.to_le_bytes());
    for text in [
        "ARTIST=Mira Hüll",
        "ALBUM=Ufer",
        "TITLE=Brücke",
        "GENRE=House",
        "BPM=200",
    ] {
        comments.extend_from_slice(&(text.len() as u32).to_le_bytes());
        comments.extend_from_slice(text.as_bytes());
    }
    bytes.push(0x84);
    bytes.extend_from_slice(&(comments.len() as u32).to_be_bytes()[1..]);
    bytes.extend(comments);
    bytes.extend_from_slice(&original[position..]);
    std::fs::write(&path, bytes).unwrap();
    let entry = lies_kopf(&path).unwrap();
    assert_eq!(entry.interpret.as_deref(), Some("Mira Hüll"));
    assert_eq!(entry.album.as_deref(), Some("Ufer"));
    assert_eq!(entry.titel.as_deref(), Some("Brücke"));
    assert_eq!(entry.genre.as_deref(), Some("House"));
    assert!(entry.bpm.is_none());
}

#[test]
fn stapel_ergaenzt_dateitags_und_bewahrt_saemtliche_handarbeit() {
    let old: Eintrag = serde_json::from_str(r#"{"pfad":"alt.wav"}"#).unwrap();
    assert!(old.genre.is_none(), "Altdaten brauchen keine Migration");
    let folder = crate::testordner::Testordner::neu("stapel-tags");
    let path = folder.join("alt.wav");
    std::fs::write(
        &path,
        wave(
            &[],
            &info(&[
                (b"INAM", b"Dateititel\0"),
                (b"IART", b"Mira\0"),
                (b"IPRD", b"Ufer\0"),
                (b"IGNR", b"House\0"),
            ]),
        ),
    )
    .unwrap();
    let mut entry = lies_kopf(&path).unwrap();
    entry.titel = Some("Handtitel".into());
    entry.interpret = None;
    entry.album = Some(" ".into());
    entry.genre = None;
    entry.bpm = Some(124.0);
    entry.camelot = Some("8A".into());
    entry.von_hand = true;
    entry.bewertung = 5;
    entry.farbe = Some("rot".into());
    entry.tags = vec!["warmup".into()];
    entry.hotcues[0] = Some(0.005);
    let mut library = Bibliothek::default();
    library.eintraege.push(entry.clone());
    assert!(merke_dateitags(&mut library, lies_kopf(&path).unwrap()));
    entry.interpret = Some("Mira".into());
    entry.album = Some("Ufer".into());
    entry.genre = Some("House".into());
    let saved = serde_json::to_string(&entry).unwrap();
    let restored: Eintrag = serde_json::from_str(&saved).unwrap();
    assert_eq!(
        restored, entry,
        "Genre wird zusammen mit Handarbeit gespeichert"
    );
    assert_eq!(library.eintraege, vec![entry]);
    assert!(
        !merke_dateitags(&mut library, lies_kopf(&path).unwrap()),
        "idempotent"
    );
    library.eintraege.clear();
    assert!(
        !merke_dateitags(&mut library, lies_kopf(&path).unwrap()),
        "keine entfernten Eintraege neu anlegen"
    );
}
