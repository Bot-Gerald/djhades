//! Stereo- und Kanalidentität verständlich benennen.
//!
//! Zwei identische Kanäle sind gültiges Zweikanalaudio, aber ohne seitliche Breite. Dieses Modul ordnet einen
//! [`StereoStand`] in eine von sieben Arten ein — für den Master (Statusstrom), eine Datei
//! (`/schnitt-lautheit`, `datei_untersuchen`) und die Exportprüfung. Eine Einordnung an einer Stelle: Master,
//! Datei und Export sagen dasselbe Wort zu demselben Ton.
//!
//! ## Die Grenzen
//!
//! Ohne die absolute Grenze hiesse ein sehr leiser Mix nach dem Dithern „Stereo“ — eine Räumlichkeit, die die
//! Wandlung vortäuscht.
use crate::audio::dsp::StereoStand;
use serde::{Deserialize, Serialize};

/// Unter diesem Effektivwert beider Kanäle gibt es nichts zu beurteilen.
pub const STILLE_DBFS: f32 = -90.0;
/// Seite so weit unter der Mitte: keine hörbare Breite.
pub const FAST_MONO_DB: f32 = -40.0;
/// Seite absolut unter dieser Grenze: Dither- und Rundungsniveau.
pub const SEITE_HOERGRENZE_DBFS: f32 = -90.0;
/// Der leisere Kanal so weit unter dem lauteren: einseitig.
pub const EINSEITIG_DB: f32 = -40.0;
/// Darunter löscht die Monosumme hörbar aus (dieselbe Grenze wie `hoeren`).
pub const GEGENPHASIG_KORRELATION: f32 = -0.5;

#[derive(Debug, Clone, Copy, PartialEq, Eq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase")]
pub enum Kanalbild {
    Stille,
    DualMono,
    NurLinks,
    NurRechts,
    FastMono,
    Gegenphasig,
    Stereo,
    /// Eine Datei mit nur einem Kanal — keine Stereofrage.
    EinKanal,
}

/// Die Einordnung samt ihren Zahlen, für Datei und Export.
#[derive(Debug, Clone, Copy, PartialEq, Serialize, Deserialize)]
#[serde(rename_all = "camelCase", deny_unknown_fields)]
pub struct Stereobefund {
    pub kanalbild: Kanalbild,
    /// Seite relativ zur Mitte in dB; `None` ohne Seite (Dual-Mono) oder ohne Mitte.
    pub seite_db: Option<f32>,
    pub korrelation: Option<f32>,
    /// Effektivwerte in dBFS, −120 für null.
    pub mitte_dbfs: f32,
    pub seite_dbfs: f32,
    pub links_dbfs: f32,
    pub rechts_dbfs: f32,
}

fn db(linear: f32) -> f32 {
    20.0 * linear.log10()
}

fn anzeige_db(linear: f32) -> f32 {
    if linear.is_finite() && linear > 0.0 {
        db(linear).max(-120.0)
    } else {
        -120.0
    }
}

/// Seite relativ zur Mitte in dB, wenn beide da sind.
pub fn seite_db(stand: &StereoStand) -> Option<f32> {
    (stand.mitte_rms > 0.0 && stand.seite_rms > 0.0)
        .then(|| db(stand.seite_rms) - db(stand.mitte_rms))
        .filter(|d| d.is_finite())
}

/// Ordnet einen Stand in eine der sieben Arten ein.
pub fn kanalbild(stand: &StereoStand) -> Kanalbild {
    let lauter = stand.rms_links.max(stand.rms_rechts);
    // `lauter` ist endlich und nicht negativ: db() ist endlich oder −∞, nie NaN.
    if stand.frames == 0 || !lauter.is_finite() || db(lauter) < STILLE_DBFS {
        return Kanalbild::Stille;
    }
    if stand.kanaele_gleich {
        return Kanalbild::DualMono;
    }
    let leiser = stand.rms_links.min(stand.rms_rechts);
    if db(leiser) - db(lauter) <= EINSEITIG_DB {
        return if stand.rms_links >= stand.rms_rechts {
            Kanalbild::NurLinks
        } else {
            Kanalbild::NurRechts
        };
    }
    if db(stand.seite_rms) <= SEITE_HOERGRENZE_DBFS
        || seite_db(stand).is_some_and(|d| d <= FAST_MONO_DB)
    {
        return Kanalbild::FastMono;
    }
    if stand
        .korrelation
        .is_some_and(|k| k < GEGENPHASIG_KORRELATION)
    {
        return Kanalbild::Gegenphasig;
    }
    Kanalbild::Stereo
}

pub fn befund(stand: &StereoStand) -> Stereobefund {
    Stereobefund {
        kanalbild: kanalbild(stand),
        seite_db: seite_db(stand),
        korrelation: stand.korrelation,
        mitte_dbfs: anzeige_db(stand.mitte_rms),
        seite_dbfs: anzeige_db(stand.seite_rms),
        links_dbfs: anzeige_db(stand.rms_links),
        rechts_dbfs: anzeige_db(stand.rms_rechts),
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::dsp::StereoMessung;

    fn miss(paare: impl Iterator<Item = (f32, f32)>) -> StereoStand {
        let mut m = StereoMessung::default();
        for (l, r) in paare {
            m.nimm(l, r);
        }
        m.stand()
    }

    fn ton(n: usize, hz: f32, amplitude: f32) -> impl Iterator<Item = f32> {
        (0..n).map(move |i| (i as f32 * hz * std::f32::consts::TAU / 48_000.0).sin() * amplitude)
    }

    /// Ein Dither wie beim Export auf 16 Bit: zwei unabhängige Dreieckszahlen
    /// je Kanal, ein LSB breit (TPDF), aus einer festen Folge.
    fn tpdf(seed: &mut u64) -> f32 {
        let mut gleich = || {
            *seed = seed
                .wrapping_mul(6364136223846793005)
                .wrapping_add(1442695040888963407);
            ((*seed >> 40) as f32 / (1u64 << 24) as f32) - 0.5
        };
        (gleich() + gleich()) / 32768.0
    }

    #[test]
    fn mono_und_stereotest_werden_richtig_beschriftet() {
        let mono = miss(ton(48_000, 440.0, 0.5).map(|x| (x, x)));
        assert_eq!(kanalbild(&mono), Kanalbild::DualMono);
        assert_eq!(befund(&mono).seite_db, None);

        // Echte Stereoszene: zwei Quellen, verschieden gepannt.
        let links: Vec<f32> = ton(48_000, 440.0, 0.4).collect();
        let rechts: Vec<f32> = ton(48_000, 660.0, 0.3).collect();
        let szene = miss(
            links
                .iter()
                .zip(&rechts)
                .map(|(a, b)| (0.8 * a + 0.2 * b, 0.2 * a + 0.8 * b)),
        );
        assert_eq!(kanalbild(&szene), Kanalbild::Stereo);
        let seite = befund(&szene).seite_db.expect("Seite und Mitte");
        assert!((-20.0..0.0).contains(&seite), "{seite}");

        assert_eq!(
            kanalbild(&miss(ton(4_800, 440.0, 0.5).map(|x| (x, 0.0)))),
            Kanalbild::NurLinks
        );
        assert_eq!(
            kanalbild(&miss(ton(4_800, 440.0, 0.5).map(|x| (0.0, x)))),
            Kanalbild::NurRechts
        );
        assert_eq!(
            kanalbild(&miss(ton(4_800, 440.0, 0.5).map(|x| (x, -x)))),
            Kanalbild::Gegenphasig
        );
        assert_eq!(
            kanalbild(&miss(std::iter::repeat_n((0.0, 0.0), 4_800))),
            Kanalbild::Stille
        );
        assert_eq!(kanalbild(&StereoStand::default()), Kanalbild::Stille);
    }

    #[test]
    fn gedithertes_dual_mono_bleibt_praktisch_mono_auch_leise() {
        for amplitude in [0.5, 0.01, 0.001] {
            let mut seed = 7;
            let gedithert: Vec<(f32, f32)> = ton(48_000, 440.0, amplitude)
                .map(|x| (x + tpdf(&mut seed), x + tpdf(&mut seed)))
                .collect();
            let stand = miss(gedithert.into_iter());
            assert!(!stand.kanaele_gleich, "Dither macht die Kanäle ungleich");
            assert_eq!(
                kanalbild(&stand),
                Kanalbild::FastMono,
                "Amplitude {amplitude}"
            );
        }
        let quelle: Vec<f32> = ton(48_000, 440.0, 0.5).collect();
        let versetzt = miss(
            quelle
                .iter()
                .enumerate()
                .map(|(i, x)| (*x, if i >= 24 { quelle[i - 24] } else { 0.0 })),
        );
        assert_eq!(kanalbild(&versetzt), Kanalbild::Stereo);
    }

    #[test]
    fn befund_traegt_zahlen_und_haelt_den_draht() {
        let stand = miss(ton(4_800, 440.0, 0.5).map(|x| (x, 0.5 * x)));
        let b = befund(&stand);
        assert_eq!(b.kanalbild, Kanalbild::Stereo);
        assert!(b.korrelation.is_some_and(|k| (k - 1.0).abs() < 1e-5));
        // L = x, R = x/2: Seite x/4, Mitte 3x/4 → −9,54 dB.
        assert!(
            (b.seite_db.unwrap() + 9.542).abs() < 0.01,
            "{:?}",
            b.seite_db
        );
        let draht = serde_json::to_value(b).unwrap();
        assert_eq!(draht["kanalbild"], "stereo");
        assert!(draht.get("seiteDb").is_some() && draht.get("mitteDbfs").is_some());
        let zurueck: Stereobefund = serde_json::from_value(draht).unwrap();
        assert_eq!(zurueck, b);
        assert_eq!(
            serde_json::to_value(Kanalbild::DualMono).unwrap(),
            "dualMono"
        );
    }
}
