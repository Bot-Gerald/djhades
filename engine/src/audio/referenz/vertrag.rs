//! Der Testvertrag v1 — die Grenzen der Referenzaufnahme an einer Stelle.
//!
//! Kein Test trägt eine eigene Zahl. Die Selbstprüfung am Ende der Datei hält die Zahlen
//! fest.

/// Die Fassung des Vertrags, wie sie in jedem Ergebnis steht.
pub(super) const VERTRAG: &str = "Testvertrag v1";

/// Größter zulässiger Betragsfehler zweier Läufe gleicher Operationsfolge. Bitgleich ist
/// das Ziel; erst wenn die Operationsreihenfolge nicht dieselbe sein kann, gilt diese
/// Schranke.
pub(super) const NULL_MAX_FEHLER: f64 = 1e-6;

/// Größter zulässiger Effektivwert des Rests (Ist minus Soll) in dBFS.
pub(super) const NULL_RMS_REST_DBFS: f64 = -110.0;

/// Größter zulässiger Betragsfehler der Summe gegen die Referenzsumme, bis vor die erste
/// Nichtlinearität.
pub(super) const SUM_MAX_FEHLER: f64 = 1e-6;

/// Ein Kanal, der still sein muss (falsche Seite, nicht adressiert), liegt unter diesem
/// Pegel in dBFS. Der nicht adressierte digitale Kanal ist sogar bitgleich.
pub(super) const SUM_STILL_DBFS: f64 = -110.0;

/// Größte zulässige Abweichung eines Crossfader-Gains nach Rampenende, in dB.
pub(super) const SUM_GAIN_ABWEICHUNG_DB: f64 = 0.01;

/// Nutzband: bis zu diesem Anteil der kleineren Nyquistfrequenz.
pub(super) const RATE_NUTZBAND_ANTEIL: f64 = 0.9;
/// Größter Pegelfehler im Nutzband, in dB.
pub(super) const RATE_PEGELFEHLER_DB: f64 = 0.1;
/// Aliasprodukte eines −6-dBFS-Prüftons liegen unter diesem Pegel, in dBFS.
pub(super) const RATE_ALIAS_DBFS: f64 = -80.0;
/// Zeitfehler in Zielframes.
pub(super) const RATE_ZEITFEHLER_FRAMES: f64 = 1.0;

/// Unterhalb dieser Frequenz zählt ein Faltprodukt des Decks.
pub(super) const DECK_HOERBAND_HZ: f64 = 20_000.0;
/// So leise muss jedes Faltprodukt im Hörband bleiben, gegen einen Ton von 0 dBFS.
pub(super) const DECK_FALTPRODUKT_DBFS: f64 = -90.0;

// Die Toleranzen sind die, gegen die `audio/truepeak.rs` selbst geprüft ist (EBU Tech 3341, Fälle 15
// bis 23: −0,4 bis +0,2 dB). Sie stehen hier, weil kein Test eine eigene Grenze tragen soll.

/// Wie weit der True-Peak-Schätzer (4× überabgetastet, ITU-R BS.1770-5 Annex 2) nach
/// unten vom wahren Wert abweichen darf, in dB.
pub(super) const CLIP_TRUE_PEAK_UNTER_DB: f64 = 0.4;
/// … und nach oben, in dB.
pub(super) const CLIP_TRUE_PEAK_UEBER_DB: f64 = 0.2;
/// Um wie viel der Sample-Peak am Ausgang die Decke der Stufe überschreiten darf. Die Decke
/// ist eine Klemme; was hier steht, ist Rundung und kein Spielraum.
pub(super) const CLIP_DECKE_TOLERANZ: f64 = 1e-6;
/// Um wie viel eine Anzeige der Stufe (Telemetrie) von der Messung am benannten Abgriff
/// abweichen darf. Beide rechnen auf denselben Samples; ein Unterschied wäre ein falscher Ort.
pub(super) const CLIP_ANZEIGE_FEHLER: f64 = 1e-6;

// ── Automation, Tonhöhe, Naht ───────────────────────────────────────────────────────

/// Pegel an Probezeiten, in dB.
pub(super) const AUTO_PEGELFEHLER_DB: f64 = 0.05;
/// Tonhöhenfehler in stabilen Abschnitten, in Cent.
pub(super) const PITCH_FEHLER_CENT: f64 = 5.0;
/// Zeitfehler in Zielframes.
pub(super) const ZEITFEHLER_FRAMES: f64 = 1.0;

// ── Die Matrix der Referenzaufnahme

/// Kanalzahlen der synthetischen Sitzung.
pub(super) const KANALZAHLEN: [usize; 4] = [2, 4, 8, 16];

/// Die festen Blocklängen des Blockplans: klein, krumm, zweierpotenz, eine übliche
/// Geräteperiode (480) und groß.
pub(super) const BLOCKGROESSEN: [usize; 9] = [1, 31, 64, 127, 128, 256, 480, 512, 1024];

/// Der feste, wechselnde Blockplan: Er kehrt nach der letzten Länge zur ersten zurück.
pub(super) const WECHSELPLAN: [usize; 8] = [128, 1024, 31, 480, 1, 512, 127, 64];

/// Die Geräteraten, auf denen der Produktionsweg deterministisch ohne Gerät läuft.
pub(super) const RATEN: [u32; 3] = [44_100, 48_000, 96_000];

/// Der Hauptweg läuft auf dieser Rate.
pub(super) const RATE_HAUPT: u32 = 48_000;

// ── Das Referenzmaterial ────────────────────────────────────────────────────────────

/// Q01: Frequenz des linken Sentinels in Hz.
pub(super) const LINKS_HZ: f64 = 997.0;
/// Q01: Frequenz des rechten Sentinels in Hz.
pub(super) const RECHTS_HZ: f64 = 1499.0;
/// Q01: Pegel in dBFS.
pub(super) const PEGEL_DBFS: f64 = -18.0;

/// Der feste Seed aller Fixtures, die einen Zufallsanteil haben.
pub(super) const SEED: u64 = 0x4841_4445_5341_5530; // „HADESAU0“

#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn die_zahlen_sind_die_des_plans() {
        assert_eq!(NULL_MAX_FEHLER, 1e-6);
        assert_eq!(NULL_RMS_REST_DBFS, -110.0);
        assert_eq!(SUM_MAX_FEHLER, 1e-6);
        assert_eq!(SUM_STILL_DBFS, -110.0);
        assert_eq!(SUM_GAIN_ABWEICHUNG_DB, 0.01);
        assert_eq!(RATE_NUTZBAND_ANTEIL, 0.9);
        assert_eq!(RATE_PEGELFEHLER_DB, 0.1);
        assert_eq!(RATE_ALIAS_DBFS, -80.0);
        assert_eq!(AUTO_PEGELFEHLER_DB, 0.05);
        assert_eq!(PITCH_FEHLER_CENT, 5.0);
        assert_eq!(DECK_HOERBAND_HZ, 20_000.0);
        assert_eq!(DECK_FALTPRODUKT_DBFS, -90.0);
        // Die Toleranz von `audio/truepeak.rs`.
        assert_eq!(CLIP_TRUE_PEAK_UNTER_DB, 0.4);
        assert_eq!(CLIP_TRUE_PEAK_UEBER_DB, 0.2);
        assert_eq!(CLIP_DECKE_TOLERANZ, 1e-6);
        assert_eq!(CLIP_ANZEIGE_FEHLER, 1e-6);
        assert_eq!(KANALZAHLEN, [2, 4, 8, 16]);
        assert_eq!(BLOCKGROESSEN, [1, 31, 64, 127, 128, 256, 480, 512, 1024]);
        assert_eq!(RATEN, [44_100, 48_000, 96_000]);
    }

    /// Der wechselnde Plan enthält kleine, normale und große Blöcke und ist nicht schon
    /// eine der festen Längen.
    #[test]
    fn der_wechselplan_mischt_klein_normal_und_gross() {
        assert!(WECHSELPLAN.contains(&1));
        assert!(WECHSELPLAN.contains(&480));
        assert!(WECHSELPLAN.contains(&1024));
        let mut verschieden = WECHSELPLAN.to_vec();
        verschieden.sort_unstable();
        verschieden.dedup();
        assert!(verschieden.len() >= 6, "zu wenig Abwechslung");
    }
}
