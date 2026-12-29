//! Gibt der EXE unter Windows ihr Zeichen und ihre Fassungsangabe.
//!
//! Ohne beides zeigt der Explorer ein leeres Blatt, und in den Eigenschaften steht nichts. Das Ergebnis ist eine Ressourcendatei
//! (`.res`), wie sie der Ressourcenübersetzer von Microsoft schriebe; der Linker nimmt sie unverändert. Selbst geschrieben, weil
//! die üblichen Kisten dafür `rc.exe` suchen und das Format klein ist (Microsoft: RESOURCEHEADER, GRPICONDIR, VS_VERSIONINFO).
//! Auf Mac und Linux tut dieses Skript nichts.

use std::path::PathBuf;

const ZEICHEN: &str = "../ui/bild/hades.ico";

fn main() {
    println!("cargo:rerun-if-changed=build.rs");
    println!("cargo:rerun-if-changed={ZEICHEN}");
    if std::env::var("CARGO_CFG_TARGET_ENV").as_deref() != Ok("msvc") {
        return;
    }
    let fassung = std::env::var("CARGO_PKG_VERSION").expect("Fassung von cargo");
    let ziel =
        PathBuf::from(std::env::var_os("OUT_DIR").expect("OUT_DIR von cargo")).join("hades.res");
    let zeichen = std::fs::read(ZEICHEN).expect("ui/bild/hades.ico fehlt");
    std::fs::write(&ziel, ressourcen(&zeichen, &fassung))
        .expect("Ressourcendatei nicht schreibbar");
    println!("cargo:rustc-link-arg-bin=hades-engine={}", ziel.display());
}

/// Die ganze Datei: ein leerer Eintrag als Kennung, die Bilder, ihr Verzeichnis, die Fassung.
fn ressourcen(ico: &[u8], fassung: &str) -> Vec<u8> {
    const BILD: u16 = 3;
    const BILDGRUPPE: u16 = 14;
    const FASSUNG: u16 = 16;

    let wort = |i: usize| u16::from_le_bytes([ico[i], ico[i + 1]]);
    let lang = |i: usize| u32::from_le_bytes([ico[i], ico[i + 1], ico[i + 2], ico[i + 3]]) as usize;
    assert_eq!((wort(0), wort(2)), (0, 1), "keine ICO-Datei");
    let anzahl = wort(4);

    let mut aus = Vec::new();
    eintrag(&mut aus, 0, 0, &[]);
    // In der EXE steht statt der Stelle in der Datei (vier Byte) die Nummer des Bildes (zwei Byte), sonst ist das Verzeichnis gleich.
    let mut gruppe = ico[..6].to_vec();
    for nr in 0..anzahl {
        let e = 6 + 16 * usize::from(nr);
        let (laenge, stelle) = (lang(e + 8), lang(e + 12));
        eintrag(&mut aus, BILD, nr + 1, &ico[stelle..stelle + laenge]);
        gruppe.extend_from_slice(&ico[e..e + 12]);
        gruppe.extend_from_slice(&(nr + 1).to_le_bytes());
    }
    eintrag(&mut aus, BILDGRUPPE, 1, &gruppe);
    eintrag(&mut aus, FASSUNG, 1, &fassungsangabe(fassung));
    aus
}

/// Ein Eintrag: Kopf mit zwei Längen, Art und Name als Zahl, dann die Daten; alles auf vier Byte aufgefüllt.
fn eintrag(aus: &mut Vec<u8>, art: u16, name: u16, daten: &[u8]) {
    const DEUTSCH: u16 = 0x0407;
    aus.extend_from_slice(&(daten.len() as u32).to_le_bytes());
    aus.extend_from_slice(&32_u32.to_le_bytes());
    for zahl in [0xffff, art, 0xffff, name, 0, 0] {
        aus.extend_from_slice(&u16::to_le_bytes(zahl));
    }
    let sprache = if art == 0 { 0 } else { DEUTSCH };
    for zahl in [0, sprache, 0, 0, 0, 0] {
        aus.extend_from_slice(&u16::to_le_bytes(zahl));
    }
    aus.extend_from_slice(daten);
    aus.resize(aus.len().next_multiple_of(4), 0);
}

fn utf16(text: &str) -> Vec<u8> {
    text.encode_utf16()
        .chain([0])
        .flat_map(u16::to_le_bytes)
        .collect()
}

/// Ein Block aus VS_VERSIONINFO: Länge, Länge des Werts, Art, Name, Wert, Unterblöcke. Jeder Teil beginnt auf vier Byte.
fn block(name: &str, wert: &[u8], ist_text: bool, darunter: &[Vec<u8>]) -> Vec<u8> {
    let mut b = vec![0; 6];
    b.extend_from_slice(&utf16(name));
    b.resize(b.len().next_multiple_of(4), 0);
    b.extend_from_slice(wert);
    for kind in darunter {
        b.resize(b.len().next_multiple_of(4), 0);
        b.extend_from_slice(kind);
    }
    // Text zählt in Zeichen, alles andere in Byte.
    let wertlaenge = if ist_text { wert.len() / 2 } else { wert.len() };
    let laenge = b.len() as u16;
    b[0..2].copy_from_slice(&laenge.to_le_bytes());
    b[2..4].copy_from_slice(&(wertlaenge as u16).to_le_bytes());
    b[4..6].copy_from_slice(&u16::from(ist_text).to_le_bytes());
    b
}

fn fassungsangabe(fassung: &str) -> Vec<u8> {
    let mut teile = fassung
        .split(['.', '-'])
        .map(|t| t.parse::<u32>().unwrap_or(0));
    let mut naechster = || teile.next().unwrap_or(0);
    let hoch = naechster() << 16 | naechster();
    let tief = naechster() << 16;
    // VS_FIXEDFILEINFO: Kennung, Fassung des Aufbaus, Datei- und Programmfassung, Schalter, Windows NT, ein Programm.
    let fest: Vec<u8> = [
        0xfeef_04bd,
        0x0001_0000,
        hoch,
        tief,
        hoch,
        tief,
        0x3f,
        0,
        0x0004_0004,
        1,
        0,
        0,
        0,
    ]
    .into_iter()
    .flat_map(u32::to_le_bytes)
    .collect();
    let texte: Vec<Vec<u8>> = [
        ("FileDescription", "DJ HADES"),
        ("ProductName", "DJ HADES"),
        ("FileVersion", fassung),
        ("ProductVersion", fassung),
        ("InternalName", "hades-engine"),
        ("OriginalFilename", "hades-engine.exe"),
    ]
    .into_iter()
    .map(|(name, wert)| block(name, &utf16(wert), true, &[]))
    .collect();
    // Sprache Deutsch (0407), Zeichensatz Unicode (04b0).
    let tafel = block("040704b0", &[], true, &texte);
    let uebersetzung: Vec<u8> = [0x0407_u16, 0x04b0]
        .into_iter()
        .flat_map(u16::to_le_bytes)
        .collect();
    block(
        "VS_VERSION_INFO",
        &fest,
        false,
        &[
            block("StringFileInfo", &[], true, &[tafel]),
            block(
                "VarFileInfo",
                &[],
                true,
                &[block("Translation", &uebersetzung, false, &[])],
            ),
        ],
    )
}
