//! Eine Klangbank laden und prüfen. Steuerpfad: liest Dateien, alloziert, meldet Fehler als Satz. Der Audio-Callback
//! bekommt nur `&'static Klangbank` ([`super::bereit`]) und liest daraus: Zonenwahl O(1) über eine Tafel.
//!
//! Wahlfreie Felder über den Vertrag hinaus: `fahrt` (Namen der Artikulationen in der Reihenfolge des Reglers
//! „Färbung“; nur sie dürfen ineinander überblendet werden), `solist` (true: genau eine Ebene je Anschlag; ohne Angabe
//! aus Familie und Gruppe), `bezugLufs` (Lautheit der Zonen, ohne Angabe −18), je Zone `cent` (gemessene Restablage).
//! `loslassen.artikulation` nennt die Loslass-Schicht (ohne Angabe die Artikulation `loslassen`); sie steht nie auf dem
//! Reglerweg.

use std::fs::File;
use std::io::{BufReader, ErrorKind, Read, Seek};
use std::path::Path;

use serde_json::Value;

use super::toene::Toene;

/// So viele Schutzframes stehen hinter jedem Schleifenende, so viel Stille vor jeder Zone.
pub const SCHUTZ: u32 = 128;
pub const STILLE: u32 = 64;
/// Deckel gegen kaputte Dateien.
const FRAMES_MAX: u64 = 150_000_000;
/// So gross darf der Datenteil einer Bank höchstens sein (der Chor hat 191,5 MiB).
const BYTES_MAX: u64 = 256 << 20;
const ZONEN_MAX: usize = 4096;
pub const WEG_MAX: usize = 8;
pub const GRUPPEN_MAX: usize = 8;
const KEINE: u16 = u16::MAX;

/// Eine Aufnahme in der Bank. Frames absolut im Datenteil.
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct Zone {
    /// Bankframes je Ausgabeframe bei gleicher Rate, wenn MIDI 60 klingen soll: `2^((60 − note − cent/100)/12)`.
    pub basis: f64,
    pub start: u32,
    pub einsatz: u32,
    /// Beide 0: keine Schleife, der Ton endet bei `ende`.
    pub schleife_a: u32,
    pub schleife_b: u32,
    pub ende: u32,
    pub pegel: f32,
    /// Nachbarzonen derselben Reihe (selber Vokal, selbe Ebene), eine höher und eine tiefer; am Rand die zweitnächste.
    pub hoch: u16,
    pub tief: u16,
    pub note: u8,
}

#[derive(Debug)]
pub struct Klangbank {
    pub rate: f64,
    pub kanaele: usize,
    pub gruppen: usize,
    pub ebenen: usize,
    pub wechsel: usize,
    /// Der Weg des Reglers „Färbung“: Artikulationsnummern in Reihenfolge.
    weg: [u8; WEG_MAX],
    pub weg_laenge: usize,
    /// Ob benachbarte Artikulationen des Wegs überblendet werden dürfen (Vokale ja, Spielarten nein).
    pub fahrbar: bool,
    /// Genau eine Ebene je Anschlag, keine Nachbarzonen.
    pub solist: bool,
    pub loslassen: Option<u8>,
    /// Übergabe zwischen Gruppe i und i+1: Mitte und halbe Breite in Halbtönen.
    pub uebergabe: [(f32, f32); GRUPPEN_MAX],
    artikulationen: usize,
    tafel: Box<[u16]>,
    zonen: Box<[Zone]>,
    pcm: Toene,
}

impl Klangbank {
    /// Lädt `ordner/bank.json` und die WAV-Datei daneben. Länge, Format und jede Zone werden geprüft; die Prüfsumme aus
    /// `bank.json` ist für die Herstellung da und wird hier nicht gerechnet (sie kostete beim Chor 1,7 s je Start).
    pub fn laden(ordner: &Path) -> Result<Self, String> {
        let text = std::fs::read(ordner.join("bank.json")).map_err(|e| {
            format!(
                "Die Klangbank {} lässt sich nicht lesen: {e}.",
                ordner.display()
            )
        })?;
        if text.len() > 8 << 20 {
            return Err("bank.json ist größer als 8 MiB.".into());
        }
        let text = text.strip_prefix(b"\xef\xbb\xbf").unwrap_or(&text);
        let j: Value = serde_json::from_slice(text)
            .map_err(|e| format!("bank.json ist kein gültiges JSON: {e}."))?;
        if zahl(&j, "schema")? != 1.0 {
            return Err(
                "Diese Klangbank hat ein unbekanntes Schema; dieser Stand liest nur Schema 1."
                    .into(),
            );
        }
        let datei = text_aus(&j, "datei")?;
        if datei.contains(['/', '\\', ':']) || datei.contains("..") {
            return Err("Der Dateiname in bank.json darf keinen Ordner nennen.".into());
        }
        let frames = zahl(&j, "frames")? as u64;
        let kanaele = zahl(&j, "kanaele")? as usize;
        let rate = zahl(&j, "rate")?;
        if !(1..=2).contains(&kanaele)
            || !(8_000.0..=192_000.0).contains(&rate)
            || frames == 0
            || frames > FRAMES_MAX
            || frames * kanaele as u64 * 2 > BYTES_MAX
        {
            return Err(
                "Kanalzahl, Rate oder Länge der Klangbank liegt außerhalb des Erlaubten.".into(),
            );
        }
        let pcm = lies_wav(&ordner.join(&datei), kanaele, rate as u32, frames)?;
        Self::aus(&j, pcm, rate, kanaele, frames as u32)
    }

    /// Dieselbe Bank aus dem Speicher statt von der Platte: Im Browser kommt sie als Kopf und Töne aus dem Netz. Geprüft
    /// wird wie beim Laden.
    #[cfg(target_arch = "wasm32")]
    pub fn aus_speicher(kopf: &[u8], pcm: Vec<i16>) -> Result<Self, String> {
        let j: Value = serde_json::from_slice(kopf)
            .map_err(|e| format!("bank.json ist kein gültiges JSON: {e}."))?;
        let kanaele = zahl(&j, "kanaele")? as usize;
        let rate = zahl(&j, "rate")?;
        let frames = zahl(&j, "frames")? as usize;
        if !(1..=2).contains(&kanaele)
            || !(8_000.0..=192_000.0).contains(&rate)
            || frames == 0
            || pcm.len() != frames * kanaele
        {
            return Err("Kanalzahl, Rate oder Länge der Klangbank stimmen nicht.".into());
        }
        Self::aus(&j, pcm.into(), rate, kanaele, frames as u32)
    }

    /// Baut Tafel und Zonen aus dem gelesenen Kopf; alles wird geprüft, bevor der Callback es sieht.
    fn aus(j: &Value, pcm: Toene, rate: f64, kanaele: usize, frames: u32) -> Result<Self, String> {
        let namen = |k: &str| -> Result<Vec<String>, String> {
            liste_aus(j, k)?
                .iter()
                .map(|v| {
                    v.as_str()
                        .map(str::to_owned)
                        .ok_or_else(|| format!("„{k}“ enthält keinen Text."))
                })
                .collect()
        };
        let (gruppen, arten, ebenen) = (
            namen("gruppen")?,
            namen("artikulationen")?,
            namen("ebenen")?,
        );
        let wechsel = j.get("wechsel").and_then(Value::as_f64).unwrap_or(1.0) as usize;
        let zahlen = [gruppen.len(), arten.len(), ebenen.len(), wechsel];
        if zahlen.iter().any(|n| *n == 0 || *n > 16) || gruppen.len() > GRUPPEN_MAX {
            return Err("Gruppen, Artikulationen, Ebenen oder Wechselproben: 1 bis 16 (Gruppen bis 8) sind erlaubt.".into());
        }
        let liste = liste_aus(j, "zonen")?;
        if liste.is_empty() || liste.len() > ZONEN_MAX {
            return Err(format!(
                "Eine Klangbank trägt 1 bis {ZONEN_MAX} Zonen, diese {}.",
                liste.len()
            ));
        }
        let reihe = |g: usize, a: usize, e: usize, w: usize| {
            ((g * arten.len() + a) * ebenen.len() + e) * wechsel + w
        };
        let mut tafel = vec![
            KEINE;
            reihe(
                gruppen.len() - 1,
                arten.len() - 1,
                ebenen.len() - 1,
                wechsel - 1
            ) * 128
                + 128
        ];
        let mut zonen = Vec::with_capacity(liste.len());
        let mut lage: Vec<(usize, usize)> = Vec::with_capacity(liste.len());
        let mut ebenenpegel = vec![(0.0f64, 0.0f64); arten.len() * ebenen.len()];
        let mut db_roh: Vec<(usize, f64)> = Vec::with_capacity(liste.len());
        for (i, z) in liste.iter().enumerate() {
            let n = |k: &str| -> Result<u32, String> {
                let x = zahl(z, k).map_err(|e| format!("Zone {i}: {e}"))?;
                if x.fract() == 0.0 && (0.0..=4.0e9).contains(&x) {
                    Ok(x as u32)
                } else {
                    Err(format!("Zone {i}: „{k}“ ist keine Framezahl."))
                }
            };
            let (g, a, e, w) = (
                n("g")? as usize,
                n("a")? as usize,
                n("e")? as usize,
                n("w")? as usize,
            );
            let (note, von, bis) = (n("note")?, n("von")?, n("bis")?);
            let (start, einsatz, sa, sb, ende) = (
                n("start")?,
                n("einsatz")?,
                n("schleifeA")?,
                n("schleifeB")?,
                n("ende")?,
            );
            if g >= gruppen.len()
                || a >= arten.len()
                || e >= ebenen.len()
                || w >= wechsel
                || note > 127
                || von > bis
                || bis > 127
            {
                return Err(format!(
                    "Zone {i} zeigt auf eine Reihe oder Note, die es nicht gibt."
                ));
            }
            let schleife_gut = if sb == 0 {
                sa == 0
            } else {
                einsatz < sa && sa < sb && sb.saturating_add(SCHUTZ) <= ende
            };
            if start < STILLE
                || start > einsatz
                || einsatz >= ende
                || ende > frames
                || !schleife_gut
            {
                return Err(format!(
                    "Zone {i}: Start, Einsatz, Schleife und Ende passen nicht zueinander."
                ));
            }
            let cent = z
                .get("cent")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                .clamp(-100.0, 100.0);
            let db = z
                .get("pegelDb")
                .and_then(Value::as_f64)
                .unwrap_or(0.0)
                .clamp(-60.0, 24.0);
            ebenenpegel[a * ebenen.len() + e].0 += db;
            ebenenpegel[a * ebenen.len() + e].1 += 1.0;
            db_roh.push((a * ebenen.len() + e, db));
            let r = reihe(g, a, e, w);
            for t in von..=bis {
                let f = &mut tafel[r * 128 + t as usize];
                if *f != KEINE {
                    return Err(format!("Zone {i} überlappt eine andere bei Note {t}."));
                }
                *f = i as u16;
            }
            lage.push((r, note as usize));
            zonen.push(Zone {
                basis: 2f64.powf((60.0 - f64::from(note) - cent / 100.0) / 12.0),
                start,
                einsatz,
                schleife_a: sa,
                schleife_b: sb,
                ende,
                pegel: 1.0,
                hoch: i as u16,
                tief: i as u16,
                note: note as u8,
            });
        }
        // Lautheit: Alle Bänke auf −18 LUFS je Zone. Den Unterschied der Ebenen spielt der Regler „Stärke“ stetig aus,
        // darum fällt das Mittel je Artikulation und Ebene heraus; bleiben darf, was eine einzelne Zone ausgleicht.
        let bezug = j
            .get("bezugLufs")
            .and_then(Value::as_f64)
            .unwrap_or(-18.0)
            .clamp(-40.0, 0.0);
        for (z, (reihe, db)) in zonen.iter_mut().zip(&db_roh) {
            let (summe, zahl) = ebenenpegel[*reihe];
            z.pegel = 10f64.powf((db - summe / zahl.max(1.0) - 18.0 - bezug) / 20.0) as f32;
        }
        let losname = j
            .get("loslassen")
            .and_then(|l| l.get("artikulation"))
            .and_then(Value::as_str)
            .unwrap_or("loslassen");
        let loslassen = arten.iter().position(|a| a == losname).map(|a| a as u8);
        for (i, z) in tafel.iter().enumerate() {
            if *z == KEINE {
                let a = i / 128 / wechsel / ebenen.len() % arten.len();
                if loslassen != Some(a as u8) {
                    return Err(format!(
                        "Die Klangbank hat eine Lücke: Artikulation „{}“, Note {}.",
                        arten[a],
                        i % 128
                    ));
                }
            }
        }
        // Nachbarn: nächste andere Zone derselben Reihe nach oben und unten; am Rand die zweitnächste der anderen Seite.
        for i in 0..zonen.len() {
            let mut reihe_noten: Vec<(usize, usize)> = lage
                .iter()
                .enumerate()
                .filter(|(_, l)| l.0 == lage[i].0)
                .map(|(k, l)| (l.1, k))
                .collect();
            reihe_noten.sort_unstable();
            let p = reihe_noten.iter().position(|(_, k)| *k == i).unwrap_or(0);
            let hol = |q: i64| -> u16 {
                let letzte = reihe_noten.len() as i64 - 1;
                let q = if q < 0 {
                    -2 * q
                } else if q > letzte {
                    2 * letzte - q - (q - letzte)
                } else {
                    q
                };
                reihe_noten[q.clamp(0, letzte) as usize].1 as u16
            };
            zonen[i].hoch = hol(p as i64 + 1);
            zonen[i].tief = hol(p as i64 - 1);
        }
        let mut weg = [0u8; WEG_MAX];
        let mut weg_laenge = 0;
        let fahrt = j.get("fahrt").is_some();
        let reihenfolge = if fahrt {
            namen("fahrt")?
        } else {
            arten.clone()
        };
        for n in reihenfolge.iter().filter(|n| *n != losname).take(WEG_MAX) {
            let a = arten.iter().position(|a| a == n).ok_or(format!(
                "„fahrt“ nennt „{n}“, das ist keine Artikulation dieser Bank."
            ))?;
            weg[weg_laenge] = a as u8;
            weg_laenge += 1;
        }
        if weg_laenge == 0 {
            return Err("Die Klangbank hat keine spielbare Artikulation.".into());
        }
        // Übergabe der Gruppen aus den aufgenommenen Tonumfängen: Mitte der Überlappung, mindestens drei Halbtöne breit.
        let mut uebergabe = [(200.0f32, 1.0f32); GRUPPEN_MAX];
        let umfang = |g: usize| {
            let je = arten.len() * ebenen.len() * wechsel;
            let l = lage.iter().filter(|l| l.0 / je == g).map(|l| l.1);
            (
                l.clone().min().unwrap_or(0) as f32,
                l.max().unwrap_or(127) as f32,
            )
        };
        let naehte = gruppen.len().saturating_sub(1);
        for (g, naht) in uebergabe.iter_mut().enumerate().take(naehte) {
            let (oben, unten) = (umfang(g).1, umfang(g + 1).0);
            *naht = ((oben + unten) * 0.5, ((oben - unten) * 0.5).clamp(1.5, 5.0));
        }
        let familie = j.get("familie").and_then(Value::as_str).unwrap_or_default();
        let ensemble = matches!(familie, "chor" | "streicher" | "ensemble") && gruppen[0] != "solo";
        // Ohne Namen ist die Beschreibung unvollständig; gezeigt wird der Name aus `BankKennung`.
        text_aus(j, "name")?;
        Ok(Self {
            rate,
            kanaele,
            gruppen: gruppen.len(),
            ebenen: ebenen.len(),
            wechsel,
            weg,
            weg_laenge,
            fahrbar: fahrt,
            solist: j
                .get("solist")
                .and_then(Value::as_bool)
                .unwrap_or(!ensemble),
            loslassen,
            uebergabe,
            artikulationen: arten.len(),
            tafel: tafel.into_boxed_slice(),
            zonen: zonen.into_boxed_slice(),
            pcm,
        })
    }

    /// Callback: die Nummer der Zone, ein Tafelzugriff.
    #[inline(always)]
    pub fn zonennummer(&self, g: usize, a: usize, e: usize, w: usize, note: usize) -> u16 {
        let i = (((g * self.artikulationen + a) * self.ebenen + e) * self.wechsel + w) * 128
            + note.min(127);
        self.tafel.get(i).copied().unwrap_or(KEINE)
    }

    /// Callback.
    #[inline(always)]
    pub fn zone(&self, nummer: u16) -> Option<&Zone> {
        self.zonen.get(usize::from(nummer))
    }

    /// Callback: die Artikulation an Stelle `p` des Färbungswegs.
    #[inline(always)]
    pub fn art_am_weg(&self, p: usize) -> usize {
        usize::from(self.weg[p.min(self.weg_laenge - 1) & (WEG_MAX - 1)])
    }

    #[inline(always)]
    pub fn pcm(&self) -> &[i16] {
        &self.pcm
    }

    /// Steuerpfad: dieselben Töne zum Warmhalten, Freigeben und Zurückholen.
    pub(super) fn toene(&self) -> &Toene {
        &self.pcm
    }

    pub fn mib(&self) -> f64 {
        (self.pcm.len() * 2) as f64 / (1u64 << 20) as f64
    }

    /// Prüfbank aus einem Feld (nur Tests): eine Zone, eine Reihe, mono oder stereo.
    #[cfg(test)]
    pub fn pruefbank(pcm: Vec<i16>, kanaele: usize, zone: Zone) -> Self {
        Self {
            rate: 48_000.0,
            kanaele,
            gruppen: 1,
            ebenen: 1,
            wechsel: 1,
            weg: [0; WEG_MAX],
            weg_laenge: 1,
            fahrbar: false,
            solist: true,
            loslassen: None,
            uebergabe: [(200.0, 1.0); GRUPPEN_MAX],
            artikulationen: 1,
            tafel: vec![0; 128].into_boxed_slice(),
            zonen: vec![zone].into_boxed_slice(),
            pcm: pcm.into(),
        }
    }
}

/// 16-Bit-PCM lesen, mit Prüfung von Kanalzahl, Rate und Länge.
fn lies_wav(pfad: &Path, kanaele: usize, rate: u32, frames: u64) -> Result<Toene, String> {
    let nenn = || pfad.display().to_string();
    let mut f = BufReader::with_capacity(
        1 << 20,
        File::open(pfad).map_err(|e| format!("{} fehlt: {e}.", nenn()))?,
    );
    let mut lies = |puffer: &mut [u8]| -> Result<(), String> {
        f.read_exact(puffer)
            .map_err(|_| format!("{} ist abgeschnitten.", nenn()))
    };
    let u32_aus = |b: &[u8]| u32::from_le_bytes([b[0], b[1], b[2], b[3]]);
    let mut kopf = [0u8; 12];
    lies(&mut kopf)?;
    if &kopf[..4] != b"RIFF" || &kopf[8..] != b"WAVE" {
        return Err(format!("{} ist keine WAV-Datei.", nenn()));
    }
    let mut format_gut = false;
    loop {
        let mut k = [0u8; 8];
        lies(&mut k)?;
        let n = u32_aus(&k[4..]) as usize;
        if &k[..4] == b"data" {
            if !format_gut {
                return Err(format!(
                    "{}: verlangt sind 16 Bit PCM, {kanaele} Kanäle, {rate} Hz.",
                    nenn()
                ));
            }
            if n as u64 != frames * kanaele as u64 * 2 {
                return Err(format!(
                    "{}: Länge und bank.json widersprechen sich ({n} Byte).",
                    nenn()
                ));
            }
            let toene = f
                .stream_position()
                .and_then(|ab| Toene::lies(pfad, ab, n / 2));
            return toene.map_err(|e| match e.kind() {
                ErrorKind::OutOfMemory => {
                    "Für diese Klangbank reicht der Speicher nicht.".to_owned()
                }
                _ => format!("{} ist abgeschnitten.", nenn()),
            });
        }
        if n > 1 << 16 {
            return Err(format!("{}: unerwarteter Abschnitt vor den Daten.", nenn()));
        }
        let mut b = vec![0u8; n + (n & 1)];
        lies(&mut b)?;
        if &k[..4] == b"fmt " && n >= 16 {
            format_gut = b[..2] == [1, 0]
                && usize::from(b[2]) == kanaele
                && b[3] == 0
                && u32_aus(&b[4..]) == rate
                && b[14] == 16
                && b[15] == 0;
        }
    }
}

fn zahl(j: &Value, k: &str) -> Result<f64, String> {
    j.get(k)
        .and_then(Value::as_f64)
        .ok_or_else(|| format!("„{k}“ fehlt oder ist keine Zahl."))
}

fn text_aus(j: &Value, k: &str) -> Result<String, String> {
    j.get(k)
        .and_then(Value::as_str)
        .map(str::to_owned)
        .ok_or_else(|| format!("„{k}“ fehlt oder ist kein Text."))
}

fn liste_aus<'a>(j: &'a Value, k: &str) -> Result<&'a Vec<Value>, String> {
    j.get(k)
        .and_then(Value::as_array)
        .ok_or_else(|| format!("„{k}“ fehlt oder ist keine Liste."))
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Eine WAV-Datei mit einem fremden Abschnitt vor den Daten.
    fn wav(pcm: &[i16], kanaele: u16, rate: u32) -> Vec<u8> {
        let daten: Vec<u8> = pcm.iter().flat_map(|x| x.to_le_bytes()).collect();
        let je_frame = 2 * kanaele;
        let mut b = b"RIFF\0\0\0\0WAVE".to_vec();
        b.extend(b"LIST\x03\0\0\0abc\0");
        b.extend(b"fmt \x10\0\0\0\x01\0");
        b.extend(kanaele.to_le_bytes());
        b.extend(rate.to_le_bytes());
        b.extend((rate * u32::from(je_frame)).to_le_bytes());
        b.extend(je_frame.to_le_bytes());
        b.extend(16u16.to_le_bytes());
        b.extend(b"data");
        b.extend((daten.len() as u32).to_le_bytes());
        b.extend(daten);
        b
    }

    /// Beide Hälften stehen an ihrer Stelle, auch wenn die Mitte ein Wort teilt (mono, ungerade), und eine kurze Datei fällt auf.
    #[test]
    fn eine_bank_kommt_in_zwei_haelften_wort_fuer_wort_an() {
        let ordner = crate::testordner::Testordner::neu("klangbank-lesen");
        let pfad = ordner.join("klang.wav");
        for (kanaele, frames) in [(2u16, 1u64), (1, 1), (1, 5), (1, 70_001), (2, 70_001)] {
            let lies = |k: u16| lies_wav(&pfad, usize::from(k), 48_000, frames);
            let pcm: Vec<i16> = (0..frames as i32 * i32::from(kanaele))
                .map(|i| i.wrapping_mul(31_337) as i16)
                .collect();
            let datei = wav(&pcm, kanaele, 48_000);
            std::fs::write(&pfad, &datei).unwrap();
            assert_eq!(*lies(kanaele).unwrap(), *pcm);
            assert!(lies(3 - kanaele).is_err(), "falsche Kanalzahl");
            std::fs::write(&pfad, &datei[..datei.len() - 1]).unwrap();
            let satz = lies(kanaele).unwrap_err();
            assert!(satz.ends_with("ist abgeschnitten."), "{satz}");
        }
    }
}
