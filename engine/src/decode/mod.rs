//! Dateien in Sample-Puffer verwandeln.
//!
//! Läuft nie im Audio-Callback: symphonia alloziert pro Paket und macht
//! Datei-I/O. Das Ergebnis ist ein fertiger Puffer, den der Callback danach nur
//! noch liest.
//!
//! Von aussen wird nur über diesen Index importiert.

mod sampler;
mod symphonia;
pub use sampler::{SamplerBanken, SamplerLeser, SamplerQuelle, StereoSamplerQuelle};

/// Codec-Randfälle — nur Tests, kein Produktionscode.
///
/// Nicht blockgenaue Seeks, Anfang, Ende und eine Paketlücke, gemessen an
/// WAV und an selbst geschriebenem FLAC. MP3 und AAC stehen dort als zwei
/// `#[ignore]`-Tests, deren Grund sagt, welche Datei fehlt.
#[cfg(test)]
mod codec_randfaelle;

#[cfg(test)]
pub use symphonia::lade_begrenzt;
pub use symphonia::{DecodeFehler, lade_begrenzt_aus};

/// Der Volldecode ohne eigene Grenze.
///
/// Nur für Tests: Ein gutes Dutzend davon braucht die vollständige Referenzfassung
/// einer Datei, um ein gestreamtes Ergebnis dagegen zu halten.
#[cfg(test)]
pub use symphonia::lade;

/// Dauerhafte Samples eines Sequenzer-Clips duerfen hoechstens 12 MiB PCM belegen.
pub const SEQUENZER_CLIP_PCM_BYTES_MAX: usize = 12 * 1024 * 1024;

use std::sync::Arc;

use crate::audio::geraete::kokytos_gut::Schnipselgut;

/// Ein vollständig dekodierter Track im Arbeitsspeicher.
///
/// Preis: 8 Minuten Stereo `f32` bei 44,1 kHz belegen 161,5 MiB.
#[derive(Debug)]
pub struct TrackPuffer {
    /// Verschachtelte Samples: Frame für Frame, je `kanaele` Werte.
    pcm: Box<[f32]>,
    kanaele: u16,
    abtastrate: u32,
    frames: usize,
    sampler: Option<crate::ressourcen::RessourcenLeihe<SamplerQuelle>>,
    worker_stereo: Option<Arc<StereoSamplerQuelle>>,
    /// Dieselbe Aufnahme als Schnipselgut, wenn die Spur Kokytos spielt.
    schnipselgut: Option<Arc<Schnipselgut>>,
}

impl TrackPuffer {
    /// Baut den Puffer aus fertig dekodierten Daten.
    ///
    /// Nur der Decoder ruft das auf — deshalb `pub(super)` statt `pub`.
    pub(super) fn neu(pcm: Box<[f32]>, kanaele: u16, abtastrate: u32, frames: usize) -> Self {
        Self {
            pcm,
            kanaele,
            abtastrate,
            frames,
            sampler: None,
            worker_stereo: None,
            schnipselgut: None,
        }
    }

    /// Baut einen Puffer aus schon gerechneten Samples.
    ///
    /// Der Weg für alles, was aus einem Puffer einen anderen macht.
    pub fn aus_samples(pcm: Box<[f32]>, kanaele: u16, abtastrate: u32, frames: usize) -> Self {
        Self::neu(pcm, kanaele, abtastrate, frames)
    }

    /// Baut einen Puffer für Tests, ohne eine Datei zu dekodieren.
    #[cfg(test)]
    pub fn fuer_test(pcm: Box<[f32]>, kanaele: u16, abtastrate: u32, frames: usize) -> Self {
        Self::aus_samples(pcm, kanaele, abtastrate, frames)
    }

    /// Quelle und Residentanker reisen gemeinsam mit jedem Callback-/Tail-TrackArc.
    /// Brokerwert ist SamplerQuelle; deshalb entsteht kein Track-/Leihenzyklus.
    pub fn aus_sampler_leihe(
        quelle: crate::ressourcen::RessourcenLeihe<SamplerQuelle>,
    ) -> GeteilterTrack {
        // Nur der Steuer-/Producerpfad betritt die Slot-Sperre.
        // Jeder Cachetreffer übernimmt dieselbe Arc-Hülle; kein unbeschränktes Wrapperwachstum.
        let mut slot = quelle.track.lock().unwrap_or_else(|e| e.into_inner());
        if let Some(track) = slot.as_ref().and_then(std::sync::Weak::upgrade) {
            return track;
        }
        // Eine tote alte Weak-Hülle endet vor der neuen Allokation.
        drop(slot.take());
        let original = quelle.original();
        let track = Arc::new(Self {
            pcm: Box::default(),
            kanaele: original.kanaele,
            abtastrate: original.abtastrate,
            frames: original.frames,
            sampler: Some(quelle.clone()),
            worker_stereo: None,
            schnipselgut: None,
        });
        *slot = Some(Arc::downgrade(&track));
        drop(slot);
        track
    }
    pub fn sampler_passt_fuer_rate(&self, rate: u32) -> bool {
        self.sampler
            .as_ref()
            .is_some_and(|p| p.passt_fuer_rate(rate))
    }
    #[inline]
    pub(crate) fn sampler_mono_fenster<'a>(
        &'a self,
        pos: f64,
        step: f64,
        leser: &mut SamplerLeser,
    ) -> Option<crate::audio::dsp::SamplerMonoFenster<'a>> {
        let p = self.sampler.as_ref()?;
        if self
            .worker_stereo
            .as_ref()
            .is_some_and(|worker| !p.passt_fuer_rate(worker.zielrate()))
        {
            return None;
        }
        p.mono_fenster(pos, step, leser)
    }
    pub fn sampler_mono(&self, pos: f64, step: f64, leser: &mut SamplerLeser) -> Option<f32> {
        self.sampler.as_ref().map(|p| {
            // Der ältere Beatworker darf eine niedrigere Renderzielrate benötigen.
            if let Some(worker) = &self.worker_stereo
                && !p.passt_fuer_rate(worker.zielrate())
            {
                let (l, r) = worker.lesen(pos, step, leser);
                (l + r) * 0.5
            } else {
                p.lesen_mono(pos, step, leser)
            }
        })
    }
    /// Callback: beide Seiten an `pos`. `None`: Dieser Puffer trägt rohes PCM. Keine Panik, keine Allokation: Ein
    /// fehlender Zusatz ist hier kein Vertragsfehler, die Basis hält ihre Stufen selbst je Seite.
    #[inline]
    pub fn sampler_stereo(
        &self,
        pos: f64,
        step: f64,
        leser: &mut SamplerLeser,
    ) -> Option<(f32, f32)> {
        self.sampler.as_ref().map(|p| match &self.worker_stereo {
            Some(worker) if !p.passt_fuer_rate(worker.zielrate()) => worker.lesen(pos, step, leser),
            _ => p.lesen_stereo(pos, step, leser),
        })
    }
    /// Ob diese Aufnahme zwei Seiten hat. Mehr als zwei Kanäle werden auf die ersten beiden beschnitten ([`Self::frame`]).
    #[inline]
    pub fn ist_stereo(&self) -> bool {
        self.kanaele > 1
    }
    /// Vor Eintritt in den Stereo-Renderloop im bereits reservierten Workerjob.
    /// Kein akzeptierter Track bekommt einen späteren linearen Stereoersatz.
    pub fn sampler_stereo_fuer_rate(
        &self,
        rate: u32,
        abbrechen: &mut dyn FnMut() -> bool,
    ) -> Result<GeteilterTrack, String> {
        let quelle = self
            .sampler
            .as_ref()
            .ok_or("Stereo-Worker braucht vorbereitete Samplerbasis")?;
        let original = quelle.original();
        let worker = StereoSamplerQuelle::bauen(quelle.clone(), rate, abbrechen)?;
        Ok(Arc::new(Self {
            pcm: Box::default(),
            kanaele: original.kanaele,
            abtastrate: original.abtastrate,
            frames: original.frames,
            sampler: Some(quelle.clone()),
            worker_stereo: Some(Arc::new(worker)),
            schnipselgut: self.schnipselgut.clone(),
        }))
    }
    /// Steuerpfad: dieselbe Aufnahme, dazu ihr Schnipselgut ([`crate::audio::geraete::kokytos_gut::mit_gut`]). Die
    /// geteilte Hülle bleibt unberührt; ein Sampler hält kein eigenes PCM, die Kopie ist dann ein paar Zeiger.
    pub fn mit_schnipselgut(&self, gut: Arc<Schnipselgut>) -> Self {
        Self {
            pcm: self.pcm.clone(),
            kanaele: self.kanaele,
            abtastrate: self.abtastrate,
            frames: self.frames,
            sampler: self.sampler.clone(),
            worker_stereo: self.worker_stereo.clone(),
            schnipselgut: Some(gut),
        }
    }
    /// Callback: das Schnipselgut dieser Aufnahme, wenn Kokytos sie spielt.
    #[inline]
    pub fn schnipselgut(&self) -> Option<&Arc<Schnipselgut>> {
        self.schnipselgut.as_ref()
    }
    pub fn sampler_leihe(&self) -> Option<&crate::ressourcen::RessourcenLeihe<SamplerQuelle>> {
        self.sampler.as_ref()
    }
    pub fn ist_sampler(&self) -> bool {
        self.sampler.is_some()
    }
    pub fn sampler_stereo_arbeitsgrenzen(&self, rate: u32) -> Result<(u64, u64), String> {
        self.sampler
            .as_ref()
            .ok_or("Stereo-Worker braucht vorbereitete Samplerbasis")?
            .stereo_arbeitsgrenzen(rate)
    }
    pub fn sampler_worker_bytes(&self) -> usize {
        self.worker_stereo.as_ref().map_or(0, |s| s.heap_bytes())
            + size_of::<Self>()
            + 2 * size_of::<usize>()
    }
    pub fn sampler_worker_bereit(&self, rate: u32) -> bool {
        self.worker_stereo
            .as_ref()
            .is_some_and(|s| s.zielrate() == rate)
    }
    /// Ein fehlender vorbereiteter Stereoabgriff ist ein Vertragsfehler vor Renderannahme.
    /// Clip-Worker nutzt diese Prüfung vor dem ersten Sample; niemals linearer Pitchersatz.
    pub fn sampler_frame(
        &self,
        pos: f64,
        step: f64,
        leser: &mut SamplerLeser,
    ) -> Result<(f32, f32), &'static str> {
        self.worker_stereo
            .as_ref()
            .map(|s| s.lesen(pos, step, leser))
            .ok_or("Sampler-Stereo wurde nicht vor dem Workerloop vorbereitet")
    }

    pub fn kanaele(&self) -> u16 {
        self.kanaele
    }

    pub fn abtastrate(&self) -> u32 {
        self.abtastrate
    }

    /// Anzahl der Frames — also Samples pro Kanal.
    pub fn frames(&self) -> usize {
        self.frames
    }

    /// Spieldauer in Sekunden.
    #[cfg(test)]
    pub fn dauer_s(&self) -> f64 {
        if self.abtastrate == 0 {
            0.0
        } else {
            self.frames as f64 / f64::from(self.abtastrate)
        }
    }

    /// Belegter Speicher in Byte.
    pub fn bytes(&self) -> usize {
        self.sampler
            .as_ref()
            .map_or_else(|| self.pcm.len() * size_of::<f32>(), |p| p.heap_bytes())
    }

    /// Liest einen Frame. Gibt `(links, rechts)` zurück.
    ///
    /// Mono wird auf beide Seiten gelegt, mehr als zwei Kanäle werden auf die ersten
    /// beiden beschnitten.
    #[inline]
    pub fn frame(&self, index: usize) -> (f32, f32) {
        if let Some(sampler) = &self.sampler {
            return sampler.frame(index);
        }
        if index >= self.frames || self.kanaele == 0 {
            return (0.0, 0.0);
        }
        let basis = index * self.kanaele as usize;
        match self.pcm.get(basis) {
            None => (0.0, 0.0),
            Some(&links) if self.kanaele == 1 => (links, links),
            Some(&links) => {
                let rechts = self.pcm.get(basis + 1).copied().unwrap_or(links);
                (links, rechts)
            }
        }
    }
}

/// Ein geteilter Track. Der Callback bekommt genau diesen Typ.
pub type GeteilterTrack = Arc<TrackPuffer>;

#[cfg(test)]
mod tests {
    use super::*;

    fn puffer(pcm: Vec<f32>, kanaele: u16) -> TrackPuffer {
        let frames = if kanaele == 0 {
            0
        } else {
            pcm.len() / kanaele as usize
        };
        TrackPuffer {
            pcm: pcm.into_boxed_slice(),
            kanaele,
            abtastrate: 48_000,
            frames,
            sampler: None,
            worker_stereo: None,
            schnipselgut: None,
        }
    }

    #[test]
    fn stereo_wird_richtig_getrennt() {
        let t = puffer(vec![0.1, 0.2, 0.3, 0.4], 2);
        assert_eq!(t.frames(), 2);
        assert_eq!(t.frame(0), (0.1, 0.2));
        assert_eq!(t.frame(1), (0.3, 0.4));
    }

    #[test]
    fn mono_landet_auf_beiden_seiten() {
        let t = puffer(vec![0.5, -0.5], 1);
        assert_eq!(t.frames(), 2);
        assert_eq!(t.frame(0), (0.5, 0.5));
        assert_eq!(t.frame(1), (-0.5, -0.5));
    }

    #[test]
    fn mehr_als_zwei_kanaele_werden_beschnitten() {
        // 5.1 würde sonst die Frame-Grenzen verschieben.
        let t = puffer(vec![1.0, 2.0, 3.0, 4.0, 5.0, 6.0], 3);
        assert_eq!(t.frames(), 2);
        assert_eq!(t.frame(0), (1.0, 2.0));
        assert_eq!(t.frame(1), (4.0, 5.0));
    }

    #[test]
    fn index_ausserhalb_gibt_stille_statt_panik() {
        let t = puffer(vec![0.1, 0.2], 2);
        assert_eq!(t.frame(1), (0.0, 0.0));
        assert_eq!(t.frame(999_999), (0.0, 0.0));
        assert_eq!(t.frame(usize::MAX), (0.0, 0.0));
    }

    #[test]
    fn leerer_puffer_stuerzt_nicht_ab() {
        let t = puffer(vec![], 2);
        assert_eq!(t.frames(), 0);
        assert_eq!(t.frame(0), (0.0, 0.0));
        assert_eq!(t.dauer_s(), 0.0);
    }

    #[test]
    fn dauer_wird_aus_frames_und_rate_berechnet() {
        let t = puffer(vec![0.0; 96_000], 2);
        assert_eq!(t.frames(), 48_000);
        assert!((t.dauer_s() - 1.0).abs() < 1e-9);
    }
}
