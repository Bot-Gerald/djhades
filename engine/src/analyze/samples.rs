//! Die Sample-Stufe unter der Pyramide: rohe Abtastwerte für den tiefsten Zoom.
//!
//! Analyse-Pfad. Läuft offline auf einem Worker-Thread, nie im Callback.
//!
//! ## Warum das hier steht und nicht in `pyramide.rs`
//!
//! Die Pyramide trägt je Spalte vier Extremwerte, zwei Effektivwerte und drei
//! Bandspitzen — alle auf einer Dezibel-Kennlinie, weil sie Lautheit zeigt.
//! Hier stehen zwei lineare Abtastwerte je Frame.

use crate::decode::TrackPuffer;

/// Dateikennung am Anfang jeder Sample-Antwort.
pub const MAGIC: [u8; 4] = *b"HWS1";

/// Formatversion. Wird erhöht, sobald sich die Bedeutung der Bytes ändert.
pub const VERSION: u16 = 1;

/// Größe des Kopfes in Byte — derselbe Umfang wie bei `HWF1` und `HWP1`.
pub const KOPF_BYTES: usize = 32;

/// Byte je Frame: zwei `i16`, links und rechts.
pub const BYTES_PRO_FRAME: usize = 4;

/// Die grösste Zahl Frames, die eine Antwort trägt.
///
/// 65.536 Frames sind 256 KiB und bei 48 kHz 1,37 s Ton. Ein Schirm zeigt bei
/// einem Pixel je Sample 1600 Samples, also 33 ms — die Grenze liegt vierzig
/// Bildschirmbreiten darüber und trotzdem so tief, dass eine einzelne Anfrage
/// die Engine nicht beschäftigen kann.
pub const ANZAHL_MAX: u32 = 65_536;

/// Die `i16`-Fassung eines Tracks, verschachtelt L/R.
///
/// Nicht der `TrackPuffer` selbst: Der hält `f32` und damit das Doppelte, und
/// ausgeliefert wird ohnehin `i16`.
#[derive(Debug)]
pub struct Samples {
    abtastrate: u32,
    frames: usize,
    /// Zwei Werte je Frame, links und rechts.
    werte: Vec<i16>,
}

/// Rechnet einen Gleitkommawert auf `i16`.
///
/// ±32767 und nicht −32768. Die Skala bleibt damit symmetrisch: Ein
/// gespiegeltes Signal sieht gespiegelt aus, und der Nullpunkt liegt in der
/// Mitte. Was nicht endlich ist, wird 0 — dieselbe Vorsicht wie in
/// `waveform.rs` und `pyramide.rs`, wo eine kaputte Datei die Anzeige sonst
/// vergiften würde.
#[inline]
fn zu_i16(wert: f32) -> i16 {
    if !wert.is_finite() {
        return 0;
    }
    let x = (f64::from(wert) * 32767.0).round();
    x.clamp(-32767.0, 32767.0) as i16
}

impl Samples {
    /// Zieht die Abtastwerte aus einem dekodierten Track.
    pub fn aus(puffer: &TrackPuffer) -> Self {
        let frames = puffer.frames();
        let mut werte = Vec::with_capacity(frames * 2);
        for i in 0..frames {
            let (l, r) = puffer.frame(i);
            werte.push(zu_i16(l));
            werte.push(zu_i16(r));
        }
        Self {
            abtastrate: puffer.abtastrate(),
            frames,
            werte,
        }
    }

    /// Serialisiert ein Fenster binär — Little Endian, 32-Byte-Kopf.
    ///
    /// ```text
    /// Offset  0  u8[4]  magic = "HWS1"
    /// Offset  4  u16    version
    /// Offset  6  u16    flags        (heute 0)
    /// Offset  8  u32    sample_rate
    /// Offset 12  u32    kanaele      (immer 2)
    /// Offset 16  u32    anzahl       (gelieferte Frames)
    /// Offset 20  u64    von_frame
    /// Offset 28  u32    reserved
    /// ```
    ///
    /// Ab Offset 32 je Frame zwei vorzeichenbehaftete `i16`, links und
    /// rechts, linear auf ±32767.
    ///
    /// An der Dateigrenze wird gekürzt, nicht aufgefüllt.
    pub fn fenster(&self, von_frame: u64, anzahl: u32) -> Vec<u8> {
        let anzahl = anzahl.min(ANZAHL_MAX);
        let von = usize::try_from(von_frame)
            .unwrap_or(usize::MAX)
            .min(self.frames);
        let bis = von.saturating_add(anzahl as usize).min(self.frames);
        let n = bis - von;

        let mut aus = Vec::with_capacity(KOPF_BYTES + n * BYTES_PRO_FRAME);
        aus.extend_from_slice(&MAGIC);
        aus.extend_from_slice(&VERSION.to_le_bytes());
        aus.extend_from_slice(&0u16.to_le_bytes()); // flags
        aus.extend_from_slice(&self.abtastrate.to_le_bytes());
        aus.extend_from_slice(&2u32.to_le_bytes()); // kanaele
        aus.extend_from_slice(&u32::try_from(n).unwrap_or(u32::MAX).to_le_bytes());
        aus.extend_from_slice(&(von as u64).to_le_bytes());
        aus.extend_from_slice(&0u32.to_le_bytes()); // reserved
        debug_assert_eq!(aus.len(), KOPF_BYTES);

        for i in von..bis {
            aus.extend_from_slice(&self.werte[i * 2].to_le_bytes());
            aus.extend_from_slice(&self.werte[i * 2 + 1].to_le_bytes());
        }
        aus
    }

    /// Nur für Tests: ein einzelner Frame als Paar.
    #[cfg(test)]
    fn frame(&self, index: usize) -> (i16, i16) {
        (self.werte[index * 2], self.werte[index * 2 + 1])
    }

    /// Nur für Tests: eine Fassung gegebener Größe ohne Decoder.
    #[cfg(test)]
    fn fuer_test(frames: usize) -> Self {
        Self {
            abtastrate: 44_100,
            frames,
            werte: vec![0; frames * 2],
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;

    /// Ein Stereo-Puffer aus einer Funktion über den Frame-Index.
    fn puffer(frames: usize, f: impl Fn(usize) -> (f32, f32)) -> TrackPuffer {
        let mut pcm = Vec::with_capacity(frames * 2);
        for n in 0..frames {
            let (l, r) = f(n);
            pcm.push(l);
            pcm.push(r);
        }
        TrackPuffer::fuer_test(pcm.into_boxed_slice(), 2, 44_100, frames)
    }

    /// Liest einen `i16` aus dem Rumpf einer Antwort.
    fn lies(bytes: &[u8], frame: usize, kanal: usize) -> i16 {
        let p = KOPF_BYTES + frame * BYTES_PRO_FRAME + kanal * 2;
        i16::from_le_bytes([bytes[p], bytes[p + 1]])
    }

    fn u32_bei(bytes: &[u8], p: usize) -> u32 {
        u32::from_le_bytes([bytes[p], bytes[p + 1], bytes[p + 2], bytes[p + 3]])
    }

    /// (1) Der Weg vom Gleitkommawert zum Byte, in beiden Richtungen.
    ///
    /// Ein Wert von 0,5 muss auf der halben Skala landen; auf der Kennlinie der
    /// Pyramide läge er bei 87 %.
    #[test]
    fn die_werte_sind_linear_und_nicht_dezibel_verzerrt() {
        let s = Samples::aus(&puffer(4, |n| match n {
            0 => (1.0, -1.0),
            1 => (0.5, -0.5),
            2 => (0.0, 0.0),
            _ => (0.25, 0.75),
        }));
        assert_eq!(s.frame(0), (32767, -32767));
        assert_eq!(s.frame(1), (16384, -16384));
        assert_eq!(s.frame(2), (0, 0));
        assert_eq!(s.frame(3), (8192, 24575));
    }

    /// (2) Übersteuertes Material klemmt symmetrisch — und stürzt nicht ab.
    #[test]
    fn uebersteuerung_klemmt_symmetrisch() {
        let s = Samples::aus(&puffer(
            2,
            |n| if n == 0 { (2.5, -2.5) } else { (9e9, -9e9) },
        ));
        assert_eq!(s.frame(0), (32767, -32767));
        assert_eq!(s.frame(1), (32767, -32767));
    }

    /// (3) NaN und Unendlich aus einer kaputten Datei werden 0.
    #[test]
    fn nan_und_unendlich_werden_null() {
        let s = Samples::aus(&puffer(2, |n| {
            if n == 0 {
                (f32::NAN, f32::INFINITY)
            } else {
                (f32::NEG_INFINITY, 0.3)
            }
        }));
        assert_eq!(s.frame(0), (0, 0));
        assert_eq!(s.frame(1).0, 0);
        assert!(s.frame(1).1 > 0);
    }

    /// (4) Der Kopf sagt, was im Rumpf steht.
    #[test]
    fn der_kopf_beschreibt_den_rumpf() {
        let s = Samples::aus(&puffer(1000, |n| (n as f32 / 1000.0, 0.0)));
        let b = s.fenster(100, 50);
        assert_eq!(&b[0..4], b"HWS1");
        assert_eq!(u16::from_le_bytes([b[4], b[5]]), VERSION);
        assert_eq!(u16::from_le_bytes([b[6], b[7]]), 0, "flags");
        assert_eq!(u32_bei(&b, 8), 44_100, "abtastrate");
        assert_eq!(u32_bei(&b, 12), 2, "kanaele");
        assert_eq!(u32_bei(&b, 16), 50, "anzahl");
        assert_eq!(
            u64::from_le_bytes([b[20], b[21], b[22], b[23], b[24], b[25], b[26], b[27]]),
            100,
            "von_frame"
        );
        assert_eq!(b.len(), KOPF_BYTES + 50 * BYTES_PRO_FRAME);
    }

    /// (5) Das Fenster liefert genau die angefragte Stelle.
    ///
    /// Ohne diesen Test wäre ein Versatz von einem Frame unsichtbar — und
    /// genau ein Frame ist auf dieser Zoomstufe vier Pixel.
    #[test]
    fn das_fenster_beginnt_am_angefragten_frame() {
        // Jeder Frame trägt seinen eigenen Index als Wert.
        let s = Samples::aus(&puffer(1000, |n| {
            (n as f32 / 32767.0, -(n as f32) / 32767.0)
        }));
        let b = s.fenster(700, 3);
        assert_eq!(lies(&b, 0, 0), 700);
        assert_eq!(lies(&b, 0, 1), -700);
        assert_eq!(lies(&b, 1, 0), 701);
        assert_eq!(lies(&b, 2, 0), 702);
    }

    /// (6) An der Dateigrenze wird gekürzt, nicht mit Stille aufgefüllt.
    #[test]
    fn an_der_dateigrenze_wird_gekuerzt() {
        let s = Samples::aus(&puffer(100, |_| (0.5, 0.5)));
        let b = s.fenster(90, 50);
        assert_eq!(u32_bei(&b, 16), 10, "angefragt waren 50, da sind noch 10");
        assert_eq!(b.len(), KOPF_BYTES + 10 * BYTES_PRO_FRAME);
        // Kontrolle: Innerhalb der Datei kommen die vollen 50.
        let voll = s.fenster(40, 50);
        assert_eq!(u32_bei(&voll, 16), 50);
    }

    /// (7) Hinter dem Ende kommt ein leerer Rumpf und kein Absturz.
    #[test]
    fn hinter_dem_ende_kommt_nur_der_kopf() {
        let s = Samples::aus(&puffer(100, |_| (0.5, 0.5)));
        for von in [100u64, 101, 10_000, u64::MAX] {
            let b = s.fenster(von, 10);
            assert_eq!(b.len(), KOPF_BYTES, "von_frame={von}");
            assert_eq!(u32_bei(&b, 16), 0, "von_frame={von}");
        }
    }

    /// (8) Die Obergrenze der Anzahl gilt, auch wenn mehr gefragt wird.
    #[test]
    fn die_anzahl_wird_gedeckelt() {
        let s = Samples::fuer_test(ANZAHL_MAX as usize * 2);
        let b = s.fenster(0, u32::MAX);
        assert_eq!(u32_bei(&b, 16), ANZAHL_MAX);
        assert_eq!(b.len(), KOPF_BYTES + ANZAHL_MAX as usize * BYTES_PRO_FRAME);
    }

    /// (9) Mono wird auf beide Seiten gelegt — wie beim `TrackPuffer` selbst.
    #[test]
    fn mono_kommt_auf_beiden_seiten_an() {
        let pcm = vec![0.5f32, -0.5, 0.25];
        let p = TrackPuffer::fuer_test(pcm.into_boxed_slice(), 1, 44_100, 3);
        let s = Samples::aus(&p);
        assert_eq!(s.frame(0), (16384, 16384));
        assert_eq!(s.frame(1), (-16384, -16384));
    }
}
