//! Untersuchen und Singen getrennt.
//!
//! Was an einer Aufnahme gleich bleibt (Tonmarken, Silben, Luft, Klangbild), wird einmal gerechnet und liegt als
//! [`Vorrat`] bereit. Jeder Dreh an den Reglern singt nur noch daraus.

use super::kern::{Stimmspur, Suchbereich, Tafeln};
use super::klangbild::Summe;
use super::{
    Abgebrochen, Befund, Stimmwahl, Teil, befund_aus, forme_teil, klangbild, linienschritt,
    mittlerer_ton, tonart, zug,
};
use super::{Skala, Tonlage};

/// Ein untersuchtes Stück. Nach dem Bauen wird nur noch gelesen, darum dürfen mehrere Fäden daraus singen. Gezogene Töne
/// liegen auf einer Kopie der Stimmspur ([`zug::gezogen`]).
pub struct Vorrat {
    /// Das Original, Stereo verschachtelt.
    pub(super) pcm: Vec<f32>,
    pub(super) abtastrate: u32,
    pub(super) tafeln: Tafeln,
    pub(super) spur: Stimmspur,
    /// Melodie, Pegel und Silben des Originals; Klang steht hier noch keiner.
    pub(super) linie: Teil,
    pub(super) mitte: f32,
    /// Klangfarbe des ganzen Stücks. Der lange Weg misst je Abschnitt selbst und lässt sie leer.
    bild: Summe,
}

impl Vorrat {
    /// Untersucht `pcm` (Stereo, verschachtelt). `weiter(anteil)` meldet Fortschritt 0…1, `false` bricht ab.
    pub fn neu(
        pcm: Vec<f32>,
        abtastrate: u32,
        weiter: &mut dyn FnMut(f32) -> bool,
    ) -> Result<Self, Abgebrochen> {
        let mut v = Self::untersuche(pcm, abtastrate, weiter)?;
        v.bild.miss(&v.pcm, abtastrate);
        Ok(v)
    }

    /// Wie [`Vorrat::neu`], ohne Klangbild.
    pub(super) fn untersuche(
        pcm: Vec<f32>,
        abtastrate: u32,
        weiter: &mut dyn FnMut(f32) -> bool,
    ) -> Result<Self, Abgebrochen> {
        let fs = abtastrate as f32;
        let tafeln = Tafeln::neu(fs);
        let mono: Vec<f32> = pcm
            .as_chunks::<2>()
            .0
            .iter()
            .map(|f| 0.5 * (f[0] + f[1]))
            .collect();
        let spur = Stimmspur::analysiere(&mono, fs, Suchbereich::default(), &tafeln, weiter)?;
        Ok(Self {
            linie: Teil::aus(&spur, mono.len(), linienschritt(abtastrate), fs),
            mitte: mittlerer_ton(&spur),
            pcm,
            abtastrate,
            tafeln,
            spur,
            bild: Summe::default(),
        })
    }

    pub fn frames(&self) -> usize {
        self.pcm.len() / 2
    }

    pub fn abtastrate(&self) -> u32 {
        self.abtastrate
    }

    /// Residente Größe für den Haushalt.
    pub fn bytes(&self) -> u64 {
        let s = &self.spur;
        let gross = size_of_val(&self.pcm[..])
            + size_of_val(&s.pcm[..])
            + size_of_val(&s.luft[..])
            + size_of_val(&s.marken[..])
            + size_of_val(&s.silben[..])
            + size_of_val(&s.baender[..])
            + size_of_val(&s.rahmen[..]);
        // Tafeln, Linie und Klangbild: zusammen unter einem halben Megabyte.
        gross as u64 + 512 * 1024
    }

    /// Singt das Stück neu. Bit für Bit dasselbe wie [`super::forme_lang`] über dieselbe Aufnahme, solange sie in einen
    /// Abschnitt passt.
    pub fn singe(
        &self,
        wahl: &Stimmwahl,
        weiter: &mut dyn FnMut(f32) -> bool,
    ) -> Result<(Vec<f32>, Befund), Abgebrochen> {
        let wahl = wahl.sauber();
        let mut lage = feste_tonlage(&wahl);
        let mut ausgleich = None;
        let spur = zug::gezogen(&self.spur, &wahl.zuege, self.abtastrate as f32);
        let mut teil = forme_teil(self, &spur, &wahl, &mut lage, &mut ausgleich, weiter)?;
        let stereo = std::mem::take(&mut teil.stereo);
        let mut alles = Teil::default();
        alles.bild[0] = self.bild.clone();
        alles.bild[1].miss(&stereo, self.abtastrate);
        let (frames, je) = (self.frames() as u64, linienschritt(self.abtastrate) as u64);
        alles.nimm(&teil, 0, 0, frames, je);
        Ok((
            stereo,
            schluss(&alles, lage, ausgleich, &wahl, self.abtastrate),
        ))
    }
}

pub(super) fn feste_tonlage(wahl: &Stimmwahl) -> Option<Tonlage> {
    match (wahl.grundton, wahl.skala) {
        (Some(g), Some(s)) => Some((g, s, false)),
        _ => None,
    }
}

pub(super) fn schluss(
    alles: &Teil,
    lage: Option<Tonlage>,
    ausgleich: Option<f32>,
    wahl: &Stimmwahl,
    abtastrate: u32,
) -> Befund {
    let (grundton, skala, tonart_erkannt): (u8, Skala, bool) = lage.unwrap_or_else(|| {
        let (g, s) = tonart(&alles.silben, wahl.grundton, wahl.skala);
        (g, s, true)
    });
    Befund {
        grundton,
        skala,
        tonart_erkannt,
        ausgleich_db: 20.0 * ausgleich.unwrap_or(1.0).max(1e-6).log10(),
        klangbild: klangbild::klangbild(&alles.bild[0], &alles.bild[1]),
        ..befund_aus(
            alles,
            linienschritt(abtastrate) as f32 / abtastrate as f32,
            abtastrate,
        )
    }
}
