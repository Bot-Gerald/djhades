//! Die drei Farbbänder einer Wellenform — tief, Mitte, hoch.
//!
//! Analyse-Pfad. Läuft offline auf einem Worker-Thread, nie im Callback.
//!
//! Warum das hier steht und nicht zweimal. Die Miniatur des Decks
//! ([`super::waveform`], 128 Frames je Bucket) und die Detailwelle des Schnitts
//! ([`super::pyramide`], 64 Frames je Spalte) brauchen dieselbe Farbe zu
//! verschiedenen Rastern.

use crate::audio::dsp::{Svf, SvfKoeffizienten};
use crate::decode::TrackPuffer;

/// Trennfrequenz zwischen Bass und Mitten.
///
/// 600 Hz, nicht 250: Mit einer tieferen Trennung wird die Wellenform fast
/// durchgehend rot, weil Musikenergie stark bass-lastig ist.
pub const TRENNUNG_TIEF_HZ: f32 = 600.0;

/// Trennfrequenz zwischen Mitten und Höhen.
pub const TRENNUNG_HOCH_HZ: f32 = 4000.0;

/// Güte der Trennfilter. Butterworth: flachster Durchlassbereich, keine
/// Überhöhung an der Trennstelle.
pub const Q_TRENNUNG: f32 = std::f32::consts::FRAC_1_SQRT_2;

/// Zahl der Bänder: tief, Mitte, hoch.
pub const BAENDER: usize = 3;

/// Kürzeste Länge, ab der sich das Filtern lohnt.
///
/// Darunter ist der Einschwingvorgang länger als das Signal, und die drei
/// Zahlen sagten mehr über den Filter als über die Musik.
const MINDEST_FRAMES: usize = 256;

/// Wie oft der Filterzustand in der Offline-Schleife gesäubert wird.
///
/// Subnormale Zahlen kosten je nach CPU ein Vielfaches an Rechenzeit — die Analyse
/// würde ausgerechnet bei leiser Musik zäh. FTZ/DAZ wäre der schnellere Weg und ist
/// laut Rust-Doku Undefined Behavior; deshalb der ausdrückliche Clamp.
const SAEUBERN_ALLE: usize = 4096;

/// Rechnet je Bucket die Spitzen der drei Bänder, 0–255 auf der
/// Dezibel-Kennlinie der Wellenform.
///
/// `schritt` ist die Bucket-Breite in Frames — 128 für die Miniatur, 64 für
/// die Detailwelle. Zurück kommt ein Eintrag je Bucket, also
/// `frames.div_ceil(schritt)` Stück, oder `None`, wenn der Track für eine
/// sinnvolle Aussage zu kurz ist.
pub fn band_spitzen(puffer: &TrackPuffer, schritt: usize) -> Option<Vec<[u8; BAENDER]>> {
    let frames = puffer.frames();
    let fs = puffer.abtastrate() as f32;
    if schritt == 0 || frames < MINDEST_FRAMES || !fs.is_finite() || fs <= 0.0 {
        return None;
    }
    let anzahl = frames.div_ceil(schritt);

    // Jede Kette wird einzeln gebaut, weil die Mitte zwei Filter trägt.
    let tief = [SvfKoeffizienten::tiefpass(fs, TRENNUNG_TIEF_HZ, Q_TRENNUNG)];
    let mitte = [
        SvfKoeffizienten::hochpass(fs, TRENNUNG_TIEF_HZ, Q_TRENNUNG),
        SvfKoeffizienten::tiefpass(fs, TRENNUNG_HOCH_HZ, Q_TRENNUNG),
    ];
    let hoch = [SvfKoeffizienten::hochpass(fs, TRENNUNG_HOCH_HZ, Q_TRENNUNG)];
    let ketten: [&[SvfKoeffizienten]; BAENDER] = [&tief, &mitte, &hoch];

    let mut aus = vec![[0u8; BAENDER]; anzahl];

    // Ein Arbeitspuffer für alle drei Bänder, neu befüllt statt kopiert:
    // Ein zweiter Puffer für das Mono-Signal kostete bei sechs Minuten
    // weitere 64 MiB, und der Downmix ist gegen acht Filterläufe nichts.
    let mut arbeit = vec![0.0f32; frames];

    for (b, kette) in ketten.iter().enumerate() {
        // Mono reicht für die Farbe: sie sagt, welcher Frequenzbereich gerade trägt, nicht
        // wie breit das Stereobild ist. Die Höhe bleibt getrennt — dort wäre der
        // Downmix der Fehler.
        for (i, ziel) in arbeit.iter_mut().enumerate() {
            let (l, r) = puffer.frame(i);
            let m = (l + r) * 0.5;
            // NaN aus einer kaputten Datei darf die Anzeige nicht vergiften.
            *ziel = if m.is_finite() { m } else { 0.0 };
        }

        for c in kette.iter() {
            let mut vorwaerts = Svf::neu();
            for (n, x) in arbeit.iter_mut().enumerate() {
                *x = vorwaerts.schritt(*x, c);
                if n % SAEUBERN_ALLE == 0 {
                    vorwaerts.saeubere();
                }
            }
            let mut rueckwaerts = Svf::neu();
            for (n, x) in arbeit.iter_mut().rev().enumerate() {
                *x = rueckwaerts.schritt(*x, c);
                if n % SAEUBERN_ALLE == 0 {
                    rueckwaerts.saeubere();
                }
            }
        }

        for (bucket, ziel) in aus.iter_mut().enumerate() {
            let von = bucket * schritt;
            let bis = (von + schritt).min(frames);
            let mut spitze = 0.0f32;
            for &x in &arbeit[von..bis] {
                if x.is_finite() {
                    spitze = spitze.max(x.abs());
                }
            }
            ziel[b] = super::waveform::db_skala(spitze);
        }
    }
    Some(aus)
}

#[cfg(test)]
mod tests {
    use super::*;

    const FS: f32 = 44_100.0;

    /// Ein Stereo-Sinus fester Frequenz mit 0,8 Vollausschlag.
    fn sinus(hz: f32, frames: usize) -> TrackPuffer {
        let mut pcm = Vec::with_capacity(frames * 2);
        for n in 0..frames {
            let x = (std::f32::consts::TAU * hz * n as f32 / FS).sin() * 0.8;
            pcm.push(x);
            pcm.push(x);
        }
        TrackPuffer::fuer_test(pcm.into_boxed_slice(), 2, 44_100, frames)
    }

    /// Rechnet ein Kennlinien-Byte zurück auf eine lineare Amplitude.
    ///
    /// Byte 0 heisst „−48 dBFS oder leiser" und wird als exakt null gelesen.
    fn linear(byte: u8) -> f64 {
        if byte == 0 {
            return 0.0;
        }
        let db = f64::from(byte) / 255.0 * 48.0 - 48.0;
        10f64.powf(db / 20.0)
    }

    /// Der Energieanteil je Band, drei Zahlen mit Summe 1.
    fn anteile(werte: [u8; BAENDER]) -> [f64; BAENDER] {
        let e: Vec<f64> = werte.iter().map(|&b| linear(b) * linear(b)).collect();
        let summe: f64 = e.iter().sum();
        if summe <= 0.0 {
            return [0.0; BAENDER];
        }
        [e[0] / summe, e[1] / summe, e[2] / summe]
    }

    /// Die Werte aus der Mitte des Tracks, wo die Filter eingeschwungen sind.
    fn mitte_der_datei(hz: f32) -> [u8; BAENDER] {
        let p = sinus(hz, 44_100);
        let w = band_spitzen(&p, 128).expect("eine Sekunde reicht");
        w[w.len() / 2]
    }

    #[test]
    fn ein_tiefer_ton_landet_fast_nur_im_tiefband() {
        let a = anteile(mitte_der_datei(80.0));
        assert!(
            a[0] > 0.90,
            "80 Hz: tief {:.4}, mitte {:.4}, hoch {:.4}",
            a[0],
            a[1],
            a[2]
        );
    }

    #[test]
    fn ein_ton_bei_1_khz_landet_fast_nur_in_der_mitte() {
        let a = anteile(mitte_der_datei(1000.0));
        assert!(
            a[1] > 0.90,
            "1 kHz: tief {:.4}, mitte {:.4}, hoch {:.4}",
            a[0],
            a[1],
            a[2]
        );
    }

    #[test]
    fn ein_hoher_ton_landet_fast_nur_im_hochband() {
        let a = anteile(mitte_der_datei(8000.0));
        assert!(
            a[2] > 0.90,
            "8 kHz: tief {:.4}, mitte {:.4}, hoch {:.4}",
            a[0],
            a[1],
            a[2]
        );
    }

    /// Die Kontrolle zur Kaskade. Sie schlägt fehl, sobald die Mitte ein einzelner
    /// Bandpass auf der geometrischen Mitte wird.
    ///
    /// Ein Bandpass bei 1549 Hz mit Q=1 dämpft 700 Hz um 6,1 dB je Durchlauf, nach
    /// vorwärts und rückwärts also um 12,3 dB — während der Tiefpass bei 600 Hz
    /// dieselbe Frequenz nur um 9,1 dB dämpft.
    #[test]
    fn die_mitte_reicht_bis_an_beide_trennfrequenzen() {
        let unten = mitte_der_datei(700.0);
        assert!(
            unten[1] > unten[0],
            "700 Hz gehört in die Mitte, nicht in den Bass: tief {}, mitte {}",
            unten[0],
            unten[1]
        );

        let oben = mitte_der_datei(3500.0);
        assert!(
            oben[1] > oben[2],
            "3500 Hz gehört in die Mitte, nicht in die Höhen: mitte {}, hoch {}",
            oben[1],
            oben[2]
        );
    }

    #[test]
    fn stille_ergibt_drei_nullen() {
        let p = TrackPuffer::fuer_test(vec![0.0f32; 4096].into_boxed_slice(), 2, 44_100, 2048);
        let w = band_spitzen(&p, 128).expect("2048 Frames reichen");
        assert!(
            w.iter().all(|b| b == &[0, 0, 0]),
            "Stille muss in allen drei Bändern null sein"
        );
    }

    /// Ein Impuls muss in allen drei Bändern denselben Bucket treffen.
    ///
    /// Das ist die Probe auf die Nullphasigkeit: Liefen die drei Ketten nur
    /// vorwärts, hinge die Farbe der Hüllkurve um die Gruppenlaufzeit
    /// hinterher — beim Tiefpass 600 Hz sind das rund 0,4 ms, beim Hochpass
    /// 4 kHz fast nichts. Die drei Spitzen lägen dann in verschiedenen
    /// Buckets, und um jeden Anschlag stünde ein farbiger Schatten.
    #[test]
    fn ein_impuls_trifft_in_allen_drei_baendern_denselben_bucket() {
        // Mitten in Bucket 20 (128 Frames je Bucket), weit weg von den Rändern.
        let frames = 8192;
        let treffer = 20 * 128 + 64;
        let mut pcm = vec![0.0f32; frames * 2];
        pcm[treffer * 2] = 1.0;
        pcm[treffer * 2 + 1] = 1.0;
        let p = TrackPuffer::fuer_test(pcm.into_boxed_slice(), 2, 44_100, frames);
        let w = band_spitzen(&p, 128).expect("8192 Frames reichen");

        let hoechster = |band: usize| -> usize {
            let mut best = 0usize;
            for (i, b) in w.iter().enumerate() {
                if b[band] > w[best][band] {
                    best = i;
                }
            }
            best
        };
        let (t, m, h) = (hoechster(0), hoechster(1), hoechster(2));
        assert!(
            t.abs_diff(20) <= 1 && m.abs_diff(20) <= 1 && h.abs_diff(20) <= 1,
            "Impuls in Bucket 20, gefunden: tief {t}, mitte {m}, hoch {h}"
        );
    }

    #[test]
    fn ein_zu_kurzer_track_ergibt_keine_baender() {
        let p = TrackPuffer::fuer_test(vec![0.5f32; 200].into_boxed_slice(), 2, 44_100, 100);
        assert!(
            band_spitzen(&p, 128).is_none(),
            "unter 256 Frames sagt der Filter mehr als die Musik"
        );
    }

    /// Dieselbe Musik, zwei Raster — die gröbere Spitze ist das Maximum der
    /// beiden feineren. Darauf beruht die Aggregation der Pyramide.
    #[test]
    fn das_groebere_raster_ist_das_maximum_des_feineren() {
        let p = sinus(1000.0, 44_100);
        let fein = band_spitzen(&p, 64).expect("fein");
        let grob = band_spitzen(&p, 128).expect("grob");
        for (g, paar) in grob.iter().zip(fein.chunks(2)) {
            for band in 0..BAENDER {
                let erwartet = paar.iter().map(|f| f[band]).max().unwrap_or(0);
                assert_eq!(
                    g[band], erwartet,
                    "Band {band}: grob {} vs. max der feinen {erwartet}",
                    g[band]
                );
            }
        }
    }
}
