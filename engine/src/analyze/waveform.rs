//! Die Dezibel-Kennlinie der Wellenform — die eine Skala für alle Ansichten.
//!
//! Analyse-Pfad. Reine Mathematik, läuft überall, nie im Callback.

/// Anzeigebereich der Kennlinie in Dezibel.
///
/// Eine lineare Skala lässt moderne, laut gemasterte Tracks wie einen Balken
/// aussehen.
const DB_FENSTER: f32 = 48.0;

/// Untere Schranke vor dem Logarithmus. `log10(0)` wäre −∞.
const STILLE: f32 = 1e-6;

/// Rechnet einen linearen Spitzenwert auf die Anzeigeskala 0–255 um.
///
/// `v = 255 · clamp((20·log10(max(peak, 1e-6)) + 48) / 48, 0, 1)` — also 255 bei 0
/// dBFS, 0 bei −48 dBFS und darunter.
#[inline]
pub(super) fn db_skala(peak: f32) -> u8 {
    // 255.0 * anteil liegt in [0, 255]; round bleibt im u8-Bereich.
    (db_anteil(peak) * 255.0).round() as u8
}

/// Der nackte Anteil auf der Kennlinie, 0…1 — ohne Skalierung auf ein Ziel.
///
/// Die Detailwelle des Schnitts (`pyramide.rs`) legt ihre Werte auf ±127
/// statt auf 0…255 und braucht deshalb dieselbe Kurve mit einem anderen
/// Faktor.
#[inline]
pub(super) fn db_anteil(peak: f32) -> f32 {
    if !peak.is_finite() || peak <= 0.0 {
        return 0.0;
    }
    let db = 20.0 * peak.max(STILLE).log10();
    ((db + DB_FENSTER) / DB_FENSTER).clamp(0.0, 1.0)
}

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn kennlinie_trifft_die_lehrbuchwerte() {
        // 0 dBFS -> 255, -24 dBFS -> die Hälfte, -48 dBFS -> 0.
        assert_eq!(db_skala(1.0), 255);
        assert_eq!(db_skala(0.0), 0);
        let halb = db_skala(10f32.powf(-24.0 / 20.0));
        assert!((127..=129).contains(&halb), "-24 dBFS ergab {halb}");
        assert_eq!(
            db_skala(10f32.powf(-48.0 / 20.0)),
            0,
            "-48 dBFS ist der Boden"
        );
        assert_eq!(
            db_skala(10f32.powf(-60.0 / 20.0)),
            0,
            "unter dem Boden bleibt 0"
        );
    }

    #[test]
    fn nan_und_unendlich_vergiften_die_anzeige_nicht() {
        // Eine kaputte Datei darf die Anzeige nicht auf Vollausschlag
        // reissen: Was nicht endlich ist, liegt am Boden.
        assert_eq!(db_anteil(f32::NAN), 0.0);
        assert_eq!(db_anteil(f32::INFINITY), 0.0);
        assert_eq!(db_skala(f32::NAN), 0);
        assert_eq!(db_skala(f32::INFINITY), 0);
    }

    #[test]
    fn anteil_und_skala_sind_dieselbe_kurve() {
        // Die Zusage aus dem Modulkopf, gemessen: `db_skala` ist `db_anteil`
        // mal 255 und nichts anderes. Kontrolle gegen eine zweite Wahrheit.
        for i in 0..=200 {
            let peak = i as f32 / 200.0;
            let erwartet = (db_anteil(peak) * 255.0).round() as u8;
            assert_eq!(db_skala(peak), erwartet, "bei peak {peak}");
        }
    }
}
