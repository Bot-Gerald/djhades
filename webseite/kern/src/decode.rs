//! Die Aufnahme einer Spur, wie Kokytos sie liest: dieselben Rufe wie `engine/src/decode`, ohne Dateien und Ausleihe.
use std::sync::Arc;

use crate::audio::sequenzer::geraete::kokytos_gut::Schnipselgut;

#[derive(Clone)]
pub struct TrackPuffer {
    pcm: Arc<[f32]>,
    kanaele: u16,
    abtastrate: u32,
    schnipselgut: Option<Arc<Schnipselgut>>,
}

pub type GeteilterTrack = Arc<TrackPuffer>;

impl TrackPuffer {
    /// Verschachtelte Samples, ein oder zwei Kanäle.
    pub fn neu(pcm: Vec<f32>, kanaele: u16, abtastrate: u32) -> Self {
        Self {
            pcm: pcm.into(),
            kanaele: kanaele.clamp(1, 2),
            abtastrate,
            schnipselgut: None,
        }
    }
    pub fn frames(&self) -> usize {
        self.pcm.len() / usize::from(self.kanaele)
    }
    pub fn abtastrate(&self) -> u32 {
        self.abtastrate
    }
    pub fn frame(&self, i: usize) -> (f32, f32) {
        let k = usize::from(self.kanaele);
        let l = self.pcm.get(i * k).copied().unwrap_or(0.0);
        (l, self.pcm.get(i * k + k - 1).copied().unwrap_or(l))
    }
    pub fn schnipselgut(&self) -> Option<&Arc<Schnipselgut>> {
        self.schnipselgut.as_ref()
    }
    pub fn mit_schnipselgut(&self, gut: Arc<Schnipselgut>) -> Self {
        Self {
            schnipselgut: Some(gut),
            ..self.clone()
        }
    }
}
