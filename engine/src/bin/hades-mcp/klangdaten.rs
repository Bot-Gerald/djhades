//! Der rohe HTTP-Weg (Bytes, `POST`) und die Leser der vier Binärformate, in denen
//! die Engine Klang herausgibt.
//!
//! `Motor::hole` liefert Text. Beides steht hier, damit die Werkzeuge in
//! `untersuchen.rs` nur noch mit Zahlen arbeiten.
//!
//! Alle Pegel dieser Formate liegen auf einer Dezibel-Kennlinie, nicht
//! linear: `HWF1` und die Bandbytes von `HWP1` 0 bis 255 für −48 bis 0 dBFS,
//! die Hüllkurve von `HWP1` ±127 für dieselbe Spanne, `HSG1` 0 bis 255 für
//! −96 bis 0 dB. Ein Byte 0 heisst „unter dem Boden“ und wird hier `None` —
//! nie eine erfundene Zahl.

use std::io::{Read, Write};
use std::time::Duration;

use serde_json::Value;

use crate::http::{MotorFehler, Zugang, mit_marke, verbinde};

/// Die Antwort einer Route als Bytes.
#[derive(Debug, Clone, Default)]
pub struct Rohantwort {
    pub status: u16,
    pub bytes: Vec<u8>,
}

impl Rohantwort {
    /// Der Rumpf als Text — die Engine sagt Absagen als nackten Satz.
    pub fn text(&self) -> String {
        String::from_utf8_lossy(&self.bytes).trim().to_string()
    }

    /// Der Rumpf als JSON, oder der Satz als Zeichenkette.
    pub fn json(&self) -> Value {
        serde_json::from_slice(&self.bytes).unwrap_or_else(|_| Value::String(self.text()))
    }
}

/// Ein Ruf an die Engine, dessen Antwort Bytes bleiben. Die Marke kommt aus
/// demselben [`Zugang`] wie beim Textweg. Ein `POST` geht darum nie zweimal mit
/// derselben Marke hinaus.
pub fn rufe_roh(zugang: &Zugang, methode: &str, pfad: &str) -> Result<Rohantwort, MotorFehler> {
    let marke = zugang.marke()?;
    let erste =
        einmal(&zugang.adresse, methode, &mit_marke(pfad, &marke)).map_err(MotorFehler::Weg)?;
    if !matches!(erste.status, 403 | 404) || zugang.ist_fest() {
        return Ok(erste);
    }
    let neu = zugang.frische_marke()?;
    if neu == marke {
        return Ok(erste);
    }
    einmal(&zugang.adresse, methode, &mit_marke(pfad, &neu)).map_err(MotorFehler::Weg)
}

fn einmal(adresse: &str, methode: &str, pfad: &str) -> Result<Rohantwort, String> {
    let mut strom = verbinde(adresse, Duration::from_secs(3))?;
    strom
        .set_read_timeout(Some(Duration::from_secs(300)))
        .map_err(|e| e.to_string())?;
    strom
        .set_write_timeout(Some(Duration::from_secs(30)))
        .map_err(|e| e.to_string())?;
    let mut kopf = format!("{methode} {pfad} HTTP/1.1\r\nHost: {adresse}\r\nConnection: close\r\n");
    kopf.push_str(&crate::http::diagnose_kopfzeile());
    if methode != "GET" {
        kopf.push_str("Content-Length: 0\r\n");
    }
    kopf.push_str("\r\n");
    strom
        .write_all(kopf.as_bytes())
        .map_err(|e| format!("Anfrage nicht gesendet: {e}"))?;
    strom.flush().map_err(|e| e.to_string())?;
    let mut roh = Vec::new();
    strom
        .read_to_end(&mut roh)
        .map_err(|e| format!("Antwort nicht gelesen: {e}"))?;
    zerlege_roh(&roh)
}

/// Aus den rohen Bytes werden Status und Rumpf — ohne den Rumpf je als Text
/// zu lesen.
pub fn zerlege_roh(roh: &[u8]) -> Result<Rohantwort, String> {
    let Some(ende) = roh.windows(4).position(|f| f == b"\r\n\r\n") else {
        return Err("Antwort ohne Kopfende".into());
    };
    let kopf = String::from_utf8_lossy(&roh[..ende]).into_owned();
    let erste = kopf.lines().next().unwrap_or_default();
    let status = erste
        .split_whitespace()
        .nth(1)
        .and_then(|z| z.parse::<u16>().ok())
        .ok_or_else(|| format!("Antwort ohne Status: {erste:?}"))?;
    let rumpf = &roh[ende + 4..];
    let gestueckelt = kopf.lines().skip(1).any(|zeile| {
        zeile.split_once(':').is_some_and(|(name, wert)| {
            name.trim().eq_ignore_ascii_case("transfer-encoding")
                && wert.to_ascii_lowercase().contains("chunked")
        })
    });
    let bytes = if gestueckelt {
        entstueckeln(rumpf)
    } else {
        rumpf.to_vec()
    };
    Ok(Rohantwort { status, bytes })
}

/// `Transfer-Encoding: chunked` zurück in einen Rumpf.
fn entstueckeln(mut rest: &[u8]) -> Vec<u8> {
    let mut fertig = Vec::with_capacity(rest.len());
    while let Some(zeilenende) = rest.windows(2).position(|f| f == b"\r\n") {
        let zeile = String::from_utf8_lossy(&rest[..zeilenende]).into_owned();
        let hex = zeile.split(';').next().unwrap_or_default().trim();
        let Ok(laenge) = usize::from_str_radix(hex, 16) else {
            break;
        };
        rest = &rest[zeilenende + 2..];
        if laenge == 0 || rest.len() < laenge {
            fertig.extend_from_slice(&rest[..laenge.min(rest.len())]);
            break;
        }
        fertig.extend_from_slice(&rest[..laenge]);
        rest = &rest[laenge..];
        if rest.starts_with(b"\r\n") {
            rest = &rest[2..];
        }
    }
    fertig
}

// ── Kleine Leser ──────────────────────────────────────────────────────────

fn u16_bei(b: &[u8], ab: usize) -> Option<u16> {
    Some(u16::from_le_bytes(b.get(ab..ab + 2)?.try_into().ok()?))
}

fn u32_bei(b: &[u8], ab: usize) -> Option<u32> {
    Some(u32::from_le_bytes(b.get(ab..ab + 4)?.try_into().ok()?))
}

fn u64_bei(b: &[u8], ab: usize) -> Option<u64> {
    Some(u64::from_le_bytes(b.get(ab..ab + 8)?.try_into().ok()?))
}

fn kennung_pruefen(b: &[u8], kennung: &[u8; 4]) -> Result<(), String> {
    if b.get(0..4) == Some(&kennung[..]) {
        Ok(())
    } else {
        Err(format!(
            "Die Antwort der Engine ist kein {}-Block.",
            String::from_utf8_lossy(kennung)
        ))
    }
}

/// Die 48-dB-Kennlinie der Wellenformate: `stufen` (255 oder 127) ist 0 dBFS,
/// 0 liegt unter −48 dBFS und ist darum keine Zahl.
pub fn db_kennlinie(wert: u8, stufen: u8) -> Option<f64> {
    (wert > 0).then(|| -48.0 + 48.0 * f64::from(wert.min(stufen)) / f64::from(stufen))
}

/// Dezibel → Leistung. `None` (unter dem Boden) ist null.
pub fn leistung(db: Option<f64>) -> f64 {
    db.map_or(0.0, |d| 10f64.powf(d / 10.0))
}

/// Leistung → Dezibel, `None` unter `boden`.
pub fn db_aus_leistung(leistung: f64, boden: f64) -> Option<f64> {
    if leistung <= 0.0 {
        return None;
    }
    let db = 10.0 * leistung.log10();
    (db > boden).then_some(db)
}

// ── HWP1: der Ausschnitt der Detailwelle ──────────────────────────────────

/// Eine Spalte von `HWP1`, alles in dBFS.
#[derive(Debug, Clone, Copy, Default, PartialEq)]
pub struct Spalte {
    /// Die grösste Auslenkung beider Seiten.
    pub spitze: Option<f64>,
    /// Der Effektivwert als Leistung (Mittel beider Seiten), linear.
    pub rms_leistung: f64,
    /// Die drei Bandspitzen als Leistung (unter 600 Hz, 600 bis 4000 Hz,
    /// darüber), linear; null ohne Farbe.
    pub tief: f64,
    pub mitte: f64,
    pub hoch: f64,
    /// Die Stärke eines Einsatzes in dieser Spalte, 0 ohne.
    pub einsatz: u8,
}

#[derive(Debug, Clone, Default)]
pub struct Pyramide {
    pub rate: u32,
    pub frames_je_spalte: u32,
    pub erster_frame: u64,
    pub mit_farbe: bool,
    pub spalten: Vec<Spalte>,
}

impl Pyramide {
    pub fn spalte_s(&self) -> f64 {
        if self.rate == 0 {
            return 0.0;
        }
        f64::from(self.frames_je_spalte) / f64::from(self.rate)
    }

    /// Wo der Ausschnitt beginnt.
    pub fn von_s(&self) -> f64 {
        if self.rate == 0 {
            return 0.0;
        }
        self.erster_frame as f64 / f64::from(self.rate)
    }
}

pub fn pyramide_lesen(b: &[u8]) -> Result<Pyramide, String> {
    kennung_pruefen(b, b"HWP1")?;
    let kurz = || "Der HWP1-Block ist kürzer als sein Kopf.".to_string();
    let flags = u16_bei(b, 6).ok_or_else(kurz)?;
    let rate = u32_bei(b, 8).ok_or_else(kurz)?;
    let frames_je_spalte = u32_bei(b, 12).ok_or_else(kurz)?;
    let anzahl = u32_bei(b, 16).ok_or_else(kurz)? as usize;
    let erster_frame = u64_bei(b, 20).ok_or_else(kurz)?;
    let mit_farbe = flags & 1 != 0;
    let mit_einsatz = flags & 2 != 0;
    let schritt = 6 + if mit_farbe { 3 } else { 0 } + usize::from(mit_einsatz);
    let daten = b.get(32..).unwrap_or_default();
    let mut spalten = Vec::with_capacity(anzahl.min(daten.len() / schritt));
    for stueck in daten.chunks_exact(schritt).take(anzahl) {
        let betrag = |i: usize| (stueck[i] as i8).unsigned_abs();
        let spitze = (0..4)
            .filter_map(|i| db_kennlinie(betrag(i), 127))
            .fold(None, |a: Option<f64>, d| Some(a.map_or(d, |x| x.max(d))));
        let rms_leistung =
            (leistung(db_kennlinie(betrag(4), 127)) + leistung(db_kennlinie(betrag(5), 127))) / 2.0;
        let band = |i: usize| {
            if mit_farbe {
                leistung(db_kennlinie(stueck[i], 255))
            } else {
                0.0
            }
        };
        spalten.push(Spalte {
            spitze,
            rms_leistung,
            tief: band(6),
            mitte: band(7),
            hoch: band(8),
            einsatz: if mit_einsatz { stueck[schritt - 1] } else { 0 },
        });
    }
    Ok(Pyramide {
        rate,
        frames_je_spalte,
        erster_frame,
        mit_farbe,
        spalten,
    })
}

// ── HWF1: die Übersicht eines Decks ───────────────────────────────────────

#[derive(Debug, Clone, Default)]
pub struct Uebersicht {
    pub rate: u32,
    pub frames_je_bucket: u32,
    pub frames: u64,
    pub echte_baender: bool,
    /// Je Bucket `[peak, low, mid, high]` als Leistung, linear.
    pub buckets: Vec<[f64; 4]>,
}

pub fn uebersicht_lesen(b: &[u8]) -> Result<Uebersicht, String> {
    kennung_pruefen(b, b"HWF1")?;
    let kurz = || "Der HWF1-Block ist kürzer als sein Kopf.".to_string();
    let flags = u16_bei(b, 6).ok_or_else(kurz)?;
    let rate = u32_bei(b, 8).ok_or_else(kurz)?;
    let frames_je_bucket = u32_bei(b, 12).ok_or_else(kurz)?;
    let anzahl = u32_bei(b, 16).ok_or_else(kurz)? as usize;
    let frames = u64_bei(b, 20).ok_or_else(kurz)?;
    let buckets = b
        .get(32..)
        .unwrap_or_default()
        .as_chunks::<4>()
        .0
        .iter()
        .take(anzahl)
        .map(|s| {
            [
                leistung(db_kennlinie(s[0], 255)),
                leistung(db_kennlinie(s[1], 255)),
                leistung(db_kennlinie(s[2], 255)),
                leistung(db_kennlinie(s[3], 255)),
            ]
        })
        .collect();
    Ok(Uebersicht {
        rate,
        frames_je_bucket,
        frames,
        echte_baender: flags & 1 != 0,
        buckets,
    })
}

// ── HWS1: rohe Abtastwerte ────────────────────────────────────────────────

#[derive(Debug, Clone, Default)]
pub struct Abtastwerte {
    pub rate: u32,
    pub erster_frame: u64,
    /// Je Frame `[links, rechts]`, linear −1 bis 1.
    pub frames: Vec<[f64; 2]>,
}

pub fn abtastwerte_lesen(b: &[u8]) -> Result<Abtastwerte, String> {
    kennung_pruefen(b, b"HWS1")?;
    let kurz = || "Der HWS1-Block ist kürzer als sein Kopf.".to_string();
    let rate = u32_bei(b, 8).ok_or_else(kurz)?;
    let anzahl = u32_bei(b, 16).ok_or_else(kurz)? as usize;
    let erster_frame = u64_bei(b, 20).ok_or_else(kurz)?;
    let frames = b
        .get(32..)
        .unwrap_or_default()
        .as_chunks::<4>()
        .0
        .iter()
        .take(anzahl)
        .map(|s| {
            [
                f64::from(i16::from_le_bytes([s[0], s[1]])) / 32767.0,
                f64::from(i16::from_le_bytes([s[2], s[3]])) / 32767.0,
            ]
        })
        .collect();
    Ok(Abtastwerte {
        rate,
        erster_frame,
        frames,
    })
}

// ── HSG1: das Spektrogramm ────────────────────────────────────────────────

#[derive(Debug, Clone, Default)]
pub struct Spektrogramm {
    pub spalten: usize,
    pub zeilen: usize,
    pub rate: u32,
    pub hz_min: f64,
    pub hz_max: f64,
    pub erster_frame: u64,
    pub letzter_frame: u64,
    /// Spaltenweise, je Zelle 0 (−96 dB) bis 255 (0 dB).
    pub zellen: Vec<u8>,
}

impl Spektrogramm {
    /// Wo Zeile `r` beginnt — logarithmisch zwischen `hz_min` und `hz_max`.
    pub fn zeile_hz(&self, r: usize) -> f64 {
        if self.zeilen == 0 || self.hz_min <= 0.0 {
            return 0.0;
        }
        self.hz_min * (self.hz_max / self.hz_min).powf(r as f64 / self.zeilen as f64)
    }

    /// Verdichtet auf `abschnitte` × `baender`: je Feld das Mittel der
    /// Leistung seiner Zellen, zurück in dB (`None` unter −96).
    pub fn verdichtet(&self, abschnitte: usize, baender: usize) -> Vec<Vec<Option<f64>>> {
        let abschnitte = abschnitte.clamp(1, self.spalten.max(1));
        let baender = baender.clamp(1, self.zeilen.max(1));
        let mut tafel = Vec::with_capacity(abschnitte);
        for a in 0..abschnitte {
            let (s0, s1) = (
                a * self.spalten / abschnitte,
                ((a + 1) * self.spalten / abschnitte).max(a * self.spalten / abschnitte + 1),
            );
            let mut reihe = Vec::with_capacity(baender);
            for band in 0..baender {
                let (z0, z1) = (
                    band * self.zeilen / baender,
                    ((band + 1) * self.zeilen / baender).max(band * self.zeilen / baender + 1),
                );
                let mut summe = 0.0;
                let mut zahl = 0usize;
                for s in s0..s1.min(self.spalten) {
                    for z in z0..z1.min(self.zeilen) {
                        if let Some(zelle) = self.zellen.get(s * self.zeilen + z) {
                            if *zelle > 0 {
                                summe +=
                                    10f64.powf((-96.0 + 96.0 * f64::from(*zelle) / 255.0) / 10.0);
                            }
                            zahl += 1;
                        }
                    }
                }
                reihe.push(if zahl == 0 {
                    None
                } else {
                    db_aus_leistung(summe / zahl as f64, -96.0)
                });
            }
            tafel.push(reihe);
        }
        tafel
    }
}

pub fn spektrogramm_lesen(b: &[u8]) -> Result<Spektrogramm, String> {
    kennung_pruefen(b, b"HSG1")?;
    let kurz = || "Der HSG1-Block ist kürzer als sein Kopf.".to_string();
    let spalten = u32_bei(b, 8).ok_or_else(kurz)? as usize;
    let zeilen = u32_bei(b, 12).ok_or_else(kurz)? as usize;
    let rate = u32_bei(b, 16).ok_or_else(kurz)?;
    let hz_max = f64::from(u32_bei(b, 20).ok_or_else(kurz)?);
    let erster_frame = u64_bei(b, 24).ok_or_else(kurz)?;
    let letzter_frame = u64_bei(b, 32).ok_or_else(kurz)?;
    let hz_min = f64::from(u32_bei(b, 40).ok_or_else(kurz)?);
    let zellen = b.get(44..).unwrap_or_default().to_vec();
    if zellen.len() < spalten.saturating_mul(zeilen) {
        return Err("Der HSG1-Block trägt weniger Zellen, als sein Kopf nennt.".into());
    }
    Ok(Spektrogramm {
        spalten,
        zeilen,
        rate,
        hz_min,
        hz_max,
        erster_frame,
        letzter_frame,
        zellen,
    })
}

// ── Notennamen ────────────────────────────────────────────────────────────

/// MIDI 69 → `A4`. Ohne Vorzeichenwahl: die Kreuz-Schreibweise.
pub fn notenname(midi: i64) -> String {
    const NAMEN: [&str; 12] = [
        "C", "C#", "D", "D#", "E", "F", "F#", "G", "G#", "A", "A#", "B",
    ];
    let klasse = midi.rem_euclid(12) as usize;
    format!("{}{}", NAMEN[klasse], midi.div_euclid(12) - 1)
}

#[cfg(test)]
pub mod proben {
    //! Bausteine für die Proben: Blöcke in den vier Formaten.

    /// Ein `HWP1`-Block mit Farbe und Einsätzen; je Spalte
    /// `(huellkurve 0..127, rms 0..127, tief, mitte, hoch, einsatz)`.
    pub fn hwp1(rate: u32, frames_je_spalte: u32, spalten: &[(u8, u8, u8, u8, u8, u8)]) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(b"HWP1");
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&3u16.to_le_bytes());
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&frames_je_spalte.to_le_bytes());
        b.extend_from_slice(&(spalten.len() as u32).to_le_bytes());
        b.extend_from_slice(&0u64.to_le_bytes());
        b.extend_from_slice(&0u32.to_le_bytes());
        for (h, r, t, m, ho, e) in spalten {
            let minus = (-(*h as i16)) as i8 as u8;
            b.extend_from_slice(&[minus, *h, minus, *h, *r, *r, *t, *m, *ho, *e]);
        }
        b
    }

    /// Ein `HSG1`-Block, dessen Zellen `zelle(spalte, zeile)` liefert.
    pub fn hsg1(spalten: u32, zeilen: u32, zelle: impl Fn(u32, u32) -> u8) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(b"HSG1");
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&0u16.to_le_bytes());
        b.extend_from_slice(&spalten.to_le_bytes());
        b.extend_from_slice(&zeilen.to_le_bytes());
        b.extend_from_slice(&48_000u32.to_le_bytes());
        b.extend_from_slice(&24_000u32.to_le_bytes());
        b.extend_from_slice(&0u64.to_le_bytes());
        b.extend_from_slice(&480_000u64.to_le_bytes());
        b.extend_from_slice(&20u32.to_le_bytes());
        for s in 0..spalten {
            for z in 0..zeilen {
                b.push(zelle(s, z));
            }
        }
        b
    }

    /// Ein `HWF1`-Block mit echten Bändern.
    pub fn hwf1(rate: u32, stride: u32, buckets: &[[u8; 4]]) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(b"HWF1");
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&stride.to_le_bytes());
        b.extend_from_slice(&(buckets.len() as u32).to_le_bytes());
        b.extend_from_slice(&(u64::from(stride) * buckets.len() as u64).to_le_bytes());
        b.extend_from_slice(&0u32.to_le_bytes());
        for bucket in buckets {
            b.extend_from_slice(bucket);
        }
        b
    }

    /// Ein `HWS1`-Block aus Frames `[links, rechts]`.
    pub fn hws1(rate: u32, erster: u64, frames: &[[i16; 2]]) -> Vec<u8> {
        let mut b = Vec::new();
        b.extend_from_slice(b"HWS1");
        b.extend_from_slice(&1u16.to_le_bytes());
        b.extend_from_slice(&0u16.to_le_bytes());
        b.extend_from_slice(&rate.to_le_bytes());
        b.extend_from_slice(&2u32.to_le_bytes());
        b.extend_from_slice(&(frames.len() as u32).to_le_bytes());
        b.extend_from_slice(&erster.to_le_bytes());
        b.extend_from_slice(&0u32.to_le_bytes());
        for f in frames {
            b.extend_from_slice(&f[0].to_le_bytes());
            b.extend_from_slice(&f[1].to_le_bytes());
        }
        b
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn mcp_hoeren_kennlinie_trifft_boden_und_vollaussteuerung() {
        assert_eq!(db_kennlinie(255, 255), Some(0.0));
        assert_eq!(db_kennlinie(127, 127), Some(0.0));
        assert_eq!(db_kennlinie(0, 255), None, "unter dem Boden ist keine Zahl");
        let halb = db_kennlinie(128, 255).unwrap();
        assert!((halb + 23.9).abs() < 0.1, "{halb}");
        // Kontrolle: mehr Byte ist mehr Pegel.
        assert!(db_kennlinie(200, 255) > db_kennlinie(100, 255));
    }

    #[test]
    fn mcp_hoeren_hwp1_wird_gelesen_und_ein_fremder_block_abgelehnt() {
        let block = proben::hwp1(
            48_000,
            4096,
            &[(127, 100, 255, 0, 0, 9), (64, 50, 0, 255, 0, 0)],
        );
        let p = pyramide_lesen(&block).unwrap();
        assert_eq!(p.rate, 48_000);
        assert_eq!(p.spalten.len(), 2);
        assert!(p.mit_farbe);
        assert_eq!(p.spalten[0].spitze, Some(0.0));
        assert_eq!(p.spalten[0].einsatz, 9);
        assert!((p.spalten[0].tief - 1.0).abs() < 1e-9, "tief voll");
        assert_eq!(p.spalten[0].mitte, 0.0);
        assert!((p.spalten[1].mitte - 1.0).abs() < 1e-9);
        assert!((p.spalte_s() - 4096.0 / 48_000.0).abs() < 1e-12);
        // Kontrolle: ein Block mit anderer Kennung ist kein HWP1.
        assert!(pyramide_lesen(&proben::hsg1(2, 2, |_, _| 1)).is_err());
        assert!(
            pyramide_lesen(b"HWP1").is_err(),
            "nur die Kennung reicht nicht"
        );
    }

    #[test]
    fn mcp_hoeren_hsg1_verdichtet_ueber_leistung() {
        // Unten (Zeilen 0..3) laut, oben leise.
        let block = proben::hsg1(8, 8, |_, z| if z < 4 { 255 } else { 128 });
        let s = spektrogramm_lesen(&block).unwrap();
        let tafel = s.verdichtet(2, 2);
        assert_eq!(tafel.len(), 2);
        assert_eq!(tafel[0].len(), 2);
        assert!(tafel[0][0].unwrap().abs() < 1e-6, "unten 0 dB");
        let oben = tafel[0][1].unwrap();
        assert!((oben + 47.8).abs() < 0.2, "{oben}");
        // Die Bandgrenzen liegen logarithmisch: Mitte = Wurzel aus 20 * 24000.
        assert!((s.zeile_hz(4) - (20.0f64 * 24_000.0).sqrt()).abs() < 1.0);
        // Kontrolle: zu wenige Zellen werden benannt.
        let mut kurz = block.clone();
        kurz.truncate(50);
        assert!(spektrogramm_lesen(&kurz).is_err());
    }

    #[test]
    fn mcp_hoeren_hwf1_und_hws1_werden_gelesen() {
        let u = uebersicht_lesen(&proben::hwf1(
            44_100,
            512,
            &[[255, 255, 0, 0], [0, 0, 0, 0]],
        ))
        .unwrap();
        assert_eq!(u.buckets.len(), 2);
        assert!(u.echte_baender);
        assert!((u.buckets[0][0] - 1.0).abs() < 1e-9);
        assert_eq!(u.buckets[1][0], 0.0);
        let a = abtastwerte_lesen(&proben::hws1(48_000, 7, &[[32767, -32767], [0, 0]])).unwrap();
        assert_eq!(a.erster_frame, 7);
        assert_eq!(a.frames[0], [1.0, -1.0]);
        assert_eq!(a.frames[1], [0.0, 0.0]);
    }

    #[test]
    fn mcp_hoeren_rohantwort_bleibt_bytes_und_chunked_wird_entstueckelt() {
        let mut roh = b"HTTP/1.1 200 OK\r\nContent-Type: application/octet-stream\r\n\r\n".to_vec();
        roh.extend_from_slice(&[0xff, 0x00, 0x80, 0xfe]);
        let antwort = zerlege_roh(&roh).unwrap();
        assert_eq!(antwort.status, 200);
        assert_eq!(
            antwort.bytes,
            vec![0xff, 0x00, 0x80, 0xfe],
            "kein Byte ersetzt"
        );
        let gestueckelt =
            b"HTTP/1.1 200 OK\r\nTransfer-Encoding: chunked\r\n\r\n3\r\nabc\r\n2\r\nde\r\n0\r\n\r\n";
        assert_eq!(zerlege_roh(gestueckelt).unwrap().bytes, b"abcde");
        assert!(zerlege_roh(b"Murks").is_err());
        let satz = zerlege_roh(b"HTTP/1.1 403 Forbidden\r\n\r\nausgeschaltet").unwrap();
        assert_eq!(satz.status, 403);
        assert_eq!(satz.json(), Value::String("ausgeschaltet".into()));
    }

    #[test]
    fn mcp_hoeren_notennamen() {
        assert_eq!(notenname(69), "A4");
        assert_eq!(notenname(60), "C4");
        assert_eq!(notenname(61), "C#4");
        assert_eq!(notenname(0), "C-1");
    }
}
