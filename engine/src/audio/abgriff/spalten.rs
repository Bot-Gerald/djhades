//! Das Klangbild einer gerechneten Spur: Spalte für Spalte das Spektrum, das ein Messbild an dieser Stelle trüge.
//!
//! Analyse-Pfad. Gerechnet wird im Auftrag des Klangbilds (`server/seq_klangbild.rs`), nie im Callback.
//!
//! Eine Spalte gilt für ihr Ende: Dort hört ihr Fenster auf, wie das eines Messbilds am jüngsten Frame. Was der
//! Abspielkopf später misst, liegt darum an derselben Stelle.

use super::bild::{BAENDER, Rechner, Verlauf};

/// Eine Spalte: 160 Bänder, dann die Spitze beider Seiten. Alles auf der Skala des Messbilds: 0 = −96 dBFS, 255 = 0 dBFS.
pub(crate) const SPALTE_BYTES: usize = BAENDER + 1;

/// Hört einen Ton der Länge `frames` in Stücken und macht daraus `spalten` gleich breite Spalten.
#[derive(Debug)]
pub(crate) struct Klangspalten {
    rechner: Rechner,
    verlauf: Verlauf,
    frames: u64,
    spalten: u32,
    /// So viele Frames sind gehört, so viele Spalten fertig.
    gehoert: u64,
    fertig: u32,
}

impl Klangspalten {
    pub(crate) fn neu(rate: u32, frames: u64, spalten: u32) -> Self {
        Self {
            rechner: Rechner::neu(rate),
            verlauf: Verlauf::neu(),
            frames,
            spalten,
            gehoert: 0,
            fertig: 0,
        }
    }

    pub(crate) fn fertig(&self) -> u32 {
        self.fertig
    }

    /// Nimmt verschränktes Stereo auf und hängt jede Spalte, die dabei fertig wird, an `ziel`.
    pub(crate) fn nimm(&mut self, mut ton: &[f32], ziel: &mut Vec<u8>) {
        while self.fertig < self.spalten {
            let bis = u64::from(self.fertig + 1) * self.frames / u64::from(self.spalten);
            let fehlt = usize::try_from(bis - self.gehoert).unwrap_or(usize::MAX);
            let (vorn, rest) = ton.split_at(2 * fehlt.min(ton.len() / 2));
            self.verlauf.nimm(vorn);
            self.gehoert += vorn.len() as u64 / 2;
            ton = rest;
            if self.gehoert < bis {
                return;
            }
            self.rechner.lade(&self.verlauf);
            let mut baender = [0u8; BAENDER];
            self.rechner.spektrum(&mut baender);
            ziel.extend_from_slice(&baender);
            ziel.push(self.rechner.spitze());
            self.fertig += 1;
        }
    }
}

#[cfg(test)]
mod tests {
    use super::super::bild::Nachlauf;
    use super::*;

    const RATE: u32 = 48_000;

    /// Ein Ton, der in einer Sekunde von 100 Hz auf 6,4 kHz steigt, links lauter als rechts.
    fn fahrt(frames: usize) -> Vec<f32> {
        let mut phase = 0.0f64;
        (0..frames)
            .flat_map(|n| {
                phase += 100.0 * 64f64.powf(n as f64 / f64::from(RATE)) / f64::from(RATE);
                let x = 0.5 * (std::f64::consts::TAU * phase).sin();
                [x as f32, 0.4 * x as f32]
            })
            .collect()
    }

    fn spalten(ton: &[f32], anzahl: u32, block: usize) -> Vec<u8> {
        let mut werk = Klangspalten::neu(RATE, ton.len() as u64 / 2, anzahl);
        let mut aus = Vec::new();
        for stueck in ton.chunks(2 * block) {
            werk.nimm(stueck, &mut aus);
        }
        assert_eq!(werk.fertig(), anzahl);
        assert_eq!(aus.len(), anzahl as usize * SPALTE_BYTES);
        aus
    }

    /// Eine Spalte ist das Messbild an ihrem Ende, Byte für Byte, und die Stückelung des Tons ändert nichts daran.
    /// Kontrolle: Die Spalte daneben trägt etwas anderes.
    #[test]
    fn eine_spalte_ist_das_messbild_an_ihrem_ende() {
        let ton = fahrt(48_000);
        let bild = spalten(&ton, 40, 480);
        for block in [7, 1_024, 48_000] {
            assert_eq!(bild, spalten(&ton, 40, block), "in Stücken zu {block}");
        }
        for k in [3usize, 17, 39] {
            let mut verlauf = Verlauf::neu();
            verlauf.nimm(&ton[..2 * 1_200 * (k + 1)]);
            let mut rechner = Rechner::neu(RATE);
            rechner.lade(&verlauf);
            let live = rechner.bild(&mut Nachlauf::default(), verlauf.gesamt());
            let spalte = &bild[k * SPALTE_BYTES..][..SPALTE_BYTES];
            assert_eq!(spalte[..BAENDER], live[32..192], "Spalte {k}");
            // Die Spitze des Bildes steht in dBFS, die der Spalte auf der Skala der Bänder.
            let db = f32::from_le_bytes([live[16], live[17], live[18], live[19]]);
            let soll = (f64::from(db) + 96.0) * 255.0 / 96.0;
            assert!((f64::from(spalte[BAENDER]) - soll).abs() <= 0.51);
            assert_ne!(spalte, &bild[(k - 1) * SPALTE_BYTES..][..SPALTE_BYTES]);
        }
    }

    /// Jede Länge ergibt genau so viele Spalten wie bestellt, auch wenn sie nicht aufgeht oder kürzer ist als ihre Zahl.
    #[test]
    fn es_werden_immer_so_viele_spalten_wie_bestellt() {
        for (frames, anzahl) in [(1_000, 7), (479, 480), (3, 128), (1, 1)] {
            spalten(&fahrt(frames), anzahl, 100);
        }
        let mut werk = Klangspalten::neu(RATE, 100, 4);
        let mut aus = Vec::new();
        werk.nimm(&fahrt(300), &mut aus);
        assert_eq!(aus.len(), 4 * SPALTE_BYTES);
        // Stille ist null, auch in der Spitze.
        let mut aus = Vec::new();
        Klangspalten::neu(RATE, 960, 2).nimm(&[0.0; 1_920], &mut aus);
        assert!(aus.iter().all(|b| *b == 0));
    }
}
