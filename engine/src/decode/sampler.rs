use crate::audio::dsp::{Bank, Kern, Stufe, Wandler};
use crate::decode::TrackPuffer;
use crate::ressourcen::RessourcenLeihe;
use std::sync::{Arc, Mutex, Weak};

/// 20*u32::MAX/1 < 2^37: alle akzeptierten Original-/Geräteraten bleiben lesbar.
pub const SAMPLER_STUFEN: usize = 36;
pub const SAMPLER_GUARD: usize = 128;
pub const SAMPLER_TAPS_MAX: usize = 240;
const BANK_STUFEN: usize = 96;
#[inline(always)]
fn halbstufen_inverse(stufe: usize) -> f64 {
    f64::from_bits((1023 - stufe as u64) << 52)
}

/// Eine Stereoquelle hält beide Seiten in jeder Stufe: die Aufnahme selbst und alle Halbstufen zusammen noch einmal so
/// viel.
pub const SAMPLER_PCM_BYTES_MAX: usize = 2 * super::SEQUENZER_CLIP_PCM_BYTES_MAX
    + (SAMPLER_STUFEN + 1) * 2 * 2 * SAMPLER_GUARD * size_of::<f32>()
    + SAMPLER_STUFEN * 2 * size_of::<f32>();

#[derive(Debug)]
struct SamplerBank {
    skala: f64,
    bank: Bank,
}

/// Echter Cachewert, keine Prozess-OnceLock und keine Markergebühr.
/// Source hält eine RessourcenLeihe auf diesen gesamten unveränderlichen Besitzer.
#[derive(Debug)]
pub struct SamplerBanken {
    banken: Box<[SamplerBank]>,
    offline: Arc<Kern>,
}
impl SamplerBanken {
    pub fn bauen(abbrechen: &mut dyn FnMut() -> bool) -> Result<Self, String> {
        if abbrechen() {
            return Err("Samplerbankwahl wurde ersetzt".into());
        }
        let echtzeit = Kern::neu(Stufe::Echtzeit);
        let pfad = crate::audio::dsp::SamplerMonoPfad::bereitstellen();
        let mut banken = Vec::with_capacity(BANK_STUFEN + 1);
        for k in 0..=BANK_STUFEN {
            if abbrechen() {
                return Err("Samplerbankwahl wurde ersetzt".into());
            }
            let skala = 2f64.powf(-(k as f64) / BANK_STUFEN as f64);
            let bank = Bank::neu_sampler(&echtzeit, skala, pfad);
            if bank.breite() > SAMPLER_TAPS_MAX || bank.hd() > SAMPLER_GUARD {
                return Err("Samplerbank verletzt die qualifizierte Tap-/Guardgrenze".into());
            }
            banken.push(SamplerBank { skala, bank });
        }
        // Koeffizienten besitzen ihre eigenen Zahlen; Echtzeitprototyp wird nicht resident.
        drop(echtzeit);
        if abbrechen() {
            return Err("Samplerbankwahl wurde ersetzt".into());
        }
        let offline = Arc::new(Kern::neu(Stufe::Offline));
        if abbrechen() {
            return Err("Samplerbankwahl wurde ersetzt".into());
        }
        Ok(Self {
            banken: banken.into_boxed_slice(),
            offline,
        })
    }
    pub fn coefficient_bytes(&self) -> usize {
        self.banken.iter().map(|b| b.bank.coefficient_bytes()).sum()
    }
    /// Layoutbytes der Bankzeilen, Metadaten, tatsächlichen Offline-Kerntabellen
    /// und beider Arcwerte; Cache-/Brokercontainer werden separat geprüft.
    pub fn payload_bytes(&self) -> usize {
        self.coefficient_bytes()
            + self.banken.len() * size_of::<SamplerBank>()
            + self.offline.heap_bytes()
            + 2 * size_of::<usize>()
            + size_of::<Self>()
            + 2 * size_of::<usize>()
    }
}

#[derive(Debug)]
struct SampleStufe {
    pcm: Box<[f32]>,
    frames: usize,
    stride: usize,
    kanaele: usize,
}

impl SampleStufe {
    fn frame(&self, n: usize) -> (f32, f32) {
        if n >= self.frames {
            return (0.0, 0.0);
        }
        let i = SAMPLER_GUARD + n;
        let l = self.pcm.get(i).copied().unwrap_or(0.0);
        let r = if self.kanaele == 1 {
            l
        } else {
            self.pcm.get(self.stride + i).copied().unwrap_or(0.0)
        };
        (l, r)
    }

    /// Das Fenster einer Monoquelle. Eine Stereoquelle hat keines: Sie liest beide Seiten ([`Self::fenster`]).
    fn fenster_mono(&self, ganz: usize, halb: usize) -> Option<&[f32]> {
        if self.kanaele != 1 {
            return None;
        }
        self.fenster(ganz, halb, 0)
    }

    fn fenster(&self, ganz: usize, halb: usize, kanal: usize) -> Option<&[f32]> {
        let anfang = ganz.checked_add(SAMPLER_GUARD + 1)?.checked_sub(halb)?;
        if ganz >= self.frames || halb > SAMPLER_GUARD {
            return None;
        }
        let kanal = kanal.min(self.kanaele - 1);
        let ab = kanal.checked_mul(self.stride)?.checked_add(anfang)?;
        self.pcm.get(ab..ab.checked_add(2 * halb)?)
    }
}

/// Dieser Wert ersetzt das rohe PCM beim Track; das PCM lebt genau einmal.
#[derive(Debug)]
pub struct SamplerQuelle {
    stufen: Box<[SampleStufe]>,
    quellrate: u32,
    zielrate_min: u32,
    original: SamplerOriginal,
    banken: RessourcenLeihe<SamplerBanken>,
    pub(super) track: Mutex<Option<Weak<TrackPuffer>>>,
}

#[derive(Debug, Clone, Copy)]
pub struct SamplerOriginal {
    pub kanaele: u16,
    pub abtastrate: u32,
    pub frames: usize,
}

#[derive(Debug, Default, Clone, Copy)]
pub struct SamplerLeser {
    letzter_schritt: f64,
    stufe: usize,
    faktor: f64,
    bank: Option<std::num::NonZeroU8>,
    /// Exakt dieselben Grenzen wie partition_point(skala > x), ohne Ratio-Toleranz.
    skala_unten: f64,
    skala_oben: f64,
    quellstufen: usize,
}

#[cfg(test)]
impl SamplerLeser {
    pub(crate) fn zustandsbits(&self) -> [u64; 7] {
        [
            self.letzter_schritt.to_bits(),
            self.stufe as u64,
            self.faktor.to_bits(),
            self.bank.map_or(0, |x| u64::from(x.get())),
            self.skala_unten.to_bits(),
            self.skala_oben.to_bits(),
            self.quellstufen as u64,
        ]
    }
}

impl SamplerQuelle {
    /// Offline: nur die fuer Originalrate, niedrigste Zielrate und Pitch20 benoetigten Halbstufen.
    pub fn bauen_fuer_rate(
        track: &TrackPuffer,
        zielrate_min: u32,
        banken: RessourcenLeihe<SamplerBanken>,
        abbrechen: &mut dyn FnMut() -> bool,
    ) -> Result<Self, String> {
        if track.abtastrate() == 0 || zielrate_min == 0 {
            return Err("Sampler-Quell-/Zielrate muss positiv sein".into());
        }
        let original_bytes = track
            .frames()
            .checked_mul(usize::from(track.kanaele()))
            .and_then(|n| n.checked_mul(size_of::<f32>()))
            .ok_or("Sampler-Original ist zu gross")?;
        if track.kanaele() == 0 || original_bytes > super::SEQUENZER_CLIP_PCM_BYTES_MAX {
            return Err("Sampler-Original verletzt die Kanal-/12MiB-Grenze".into());
        }
        let original = SamplerOriginal {
            kanaele: track.kanaele(),
            abtastrate: track.abtastrate(),
            frames: track.frames(),
        };
        let max_schritt = max_schritt_fuer_rate(track.abtastrate(), zielrate_min);
        let anzahl =
            (((max_schritt.max(1.0).to_bits() >> 52) & 0x7ff) as usize - 1023).min(SAMPLER_STUFEN);
        let kanaele = usize::from(track.kanaele().clamp(1, 2));
        let mut stufen: Vec<SampleStufe> = Vec::with_capacity(anzahl + 1);
        stufen.push(SampleStufe::aus_track(track, kanaele, abbrechen)?);
        for _ in 0..anzahl {
            if abbrechen() {
                return Err("Samplerwahl wurde ersetzt".into());
            }
            // Jede Stufe hält ihre Seiten selbst; die nächste liest sie von dort, ohne zweite Kopie.
            let vorher = stufen.last().ok_or("Samplerbasis fehlt")?;
            let frames = vorher.frames.div_ceil(2);
            let aus = halbiere(
                &banken.offline,
                vorher.frames,
                kanaele,
                &mut |n| vorher.frame(n),
                abbrechen,
            )?;
            stufen.push(SampleStufe::aus_interleaved(&aus, frames, kanaele));
        }
        Ok(Self {
            stufen: stufen.into_boxed_slice(),
            quellrate: track.abtastrate(),
            zielrate_min,
            original,
            banken,
            track: Mutex::new(None),
        })
    }

    /// Im Steuerpfad vor Uebergabe pruefen; anderer/kleinerer Zielrate folgt neuer budgetierter Bau.
    pub fn passt_fuer_rate(&self, rate: u32) -> bool {
        rate >= self.zielrate_min && rate > 0
    }
    #[cfg(test)]
    pub fn stufen_anzahl(&self) -> usize {
        self.stufen.len()
    }
    pub fn original(&self) -> SamplerOriginal {
        self.original
    }
    pub fn bytes(&self) -> usize {
        self.stufen
            .iter()
            .map(|s| s.pcm.len() * size_of::<f32>())
            .sum()
    }
    pub fn heap_bytes(&self) -> usize {
        self.bytes() + self.stufen.len() * size_of::<SampleStufe>()
    }
    /// Eine einzige geteilte Track-Arc-Hülle je Sourcecachewert ist vorab mitreserviert.
    /// Weak verhindert einen Source-/Track-Leihenzyklus; Erstellung nur im Produceradapter.
    pub fn payload_bytes(&self) -> usize {
        self.heap_bytes()
            + size_of::<Self>()
            + 2 * size_of::<usize>()
            + size_of::<TrackPuffer>()
            + 2 * size_of::<usize>()
    }
    #[cfg(test)]
    pub fn bank_bytes(&self) -> usize {
        self.banken.coefficient_bytes()
    }
    pub fn frame(&self, n: usize) -> (f32, f32) {
        self.stufen.first().map_or((0.0, 0.0), |s| s.frame(n))
    }

    /// Cache nur des exakten Bankintervalls; kein geaenderter Filter oder Ratioquantisierer.
    #[inline]
    fn waehle_bank(&self, schritt: f64, leser: &mut SamplerLeser) -> bool {
        self.waehle_bank_fuer_stufen(schritt, leser, self.stufen.len())
    }
    #[inline]
    fn waehle_bank_fuer_stufen(
        &self,
        schritt: f64,
        leser: &mut SamplerLeser,
        quellstufen: usize,
    ) -> bool {
        if leser.letzter_schritt == schritt && leser.quellstufen == quellstufen {
            return leser.bank.is_some();
        }
        let exponent = ((schritt.max(1.0).to_bits() >> 52) & 0x7ff) as usize - 1023;
        let stufe = exponent.min(quellstufen.saturating_sub(1));
        let faktor = (1u64 << stufe) as f64;
        let rest = schritt * halbstufen_inverse(stufe);
        if rest > 2.0 {
            return false;
        }
        let x = (1.0 / rest).min(1.0) + 1e-12;
        if leser.bank.is_some()
            && leser.stufe == stufe
            && leser.quellstufen == quellstufen
            && leser.skala_unten <= x
            && x < leser.skala_oben
        {
            leser.letzter_schritt = schritt;
            return true;
        }
        let banken = &self.banken.banken;
        let i = banken.partition_point(|b| b.skala > x);
        leser.stufe = stufe;
        leser.faktor = faktor;
        leser.bank = banken
            .get(i)
            .and_then(|_| u8::try_from(i + 1).ok())
            .and_then(std::num::NonZeroU8::new);
        leser.skala_unten = banken.get(i).map_or(f64::INFINITY, |b| b.skala);
        leser.skala_oben = if i == 0 {
            f64::INFINITY
        } else {
            banken[i - 1].skala
        };
        leser.quellstufen = quellstufen;
        leser.letzter_schritt = schritt;
        leser.bank.is_some()
    }

    /// Borrow only; unary/unity/invalid requests retain their original path.
    #[inline]
    pub(crate) fn mono_fenster<'a>(
        &'a self,
        pos: f64,
        schritt: f64,
        leser: &mut SamplerLeser,
    ) -> Option<crate::audio::dsp::SamplerMonoFenster<'a>> {
        if !pos.is_finite() || pos < 0.0 || !schritt.is_finite() || schritt <= 0.0 {
            return None;
        }
        if schritt == 1.0 && pos.fract() == 0.0 {
            return None;
        }
        if !self.waehle_bank(schritt, leser) {
            return None;
        }
        let stufe = self.stufen.get(leser.stufe)?;
        let bank = leser
            .bank
            .and_then(|i| self.banken.banken.get(usize::from(i.get()) - 1))
            .map(|b| &b.bank)?;
        let ort = pos * halbstufen_inverse(leser.stufe);
        let ganz = ort as usize;
        let mono = stufe.fenster_mono(ganz, bank.hd())?;
        bank.sampler_mono_fenster(mono, ort - ganz as f64)
    }

    /// Callback: beide Seiten derselben Stelle aus derselben Bankzeile. Eine Monoquelle liegt auf beiden. Dieselbe
    /// Rechnung wie im Export ([`StereoSamplerQuelle::lesen`]), aus denselben Stufen.
    #[inline]
    pub fn lesen_stereo(&self, pos: f64, schritt: f64, leser: &mut SamplerLeser) -> (f32, f32) {
        if !pos.is_finite() || pos < 0.0 || !schritt.is_finite() || schritt <= 0.0 {
            return (0.0, 0.0);
        }
        if schritt == 1.0 && pos.fract() == 0.0 {
            return self.frame(pos as usize);
        }
        if !self.waehle_bank(schritt, leser) {
            return (0.0, 0.0);
        }
        let Some(stufe) = self.stufen.get(leser.stufe) else {
            return (0.0, 0.0);
        };
        self.seiten(stufe, pos, leser)
    }

    /// Beide Seiten einer Stufe an `pos` mit der im Leser gewählten Bank. Ausserhalb der Aufnahme Stille, nie eine Panik.
    #[inline]
    fn seiten(&self, stufe: &SampleStufe, pos: f64, leser: &SamplerLeser) -> (f32, f32) {
        let Some(bank) = leser
            .bank
            .and_then(|i| self.banken.banken.get(usize::from(i.get()) - 1))
            .map(|b| &b.bank)
        else {
            return (0.0, 0.0);
        };
        let ort = pos * halbstufen_inverse(leser.stufe);
        let ganz = ort as usize;
        let (Some(l), Some(r)) = (
            stufe.fenster(ganz, bank.hd(), 0),
            stufe.fenster(ganz, bank.hd(), 1),
        ) else {
            return (0.0, 0.0);
        };
        bank.werte_sampler(l, r, ort - ganz as f64)
    }

    /// Callback: aktualisiert nur Copy-Werte; Bank, Kanalfenster und PCM werden bloss gelesen. Eine Stereoquelle gibt
    /// hier die Mitte ihrer beiden Seiten.
    #[inline]
    pub fn lesen_mono(&self, pos: f64, schritt: f64, leser: &mut SamplerLeser) -> f32 {
        if self.original.kanaele > 1 {
            let (l, r) = self.lesen_stereo(pos, schritt, leser);
            return (l + r) * 0.5;
        }
        if !pos.is_finite() || pos < 0.0 || !schritt.is_finite() || schritt <= 0.0 {
            return 0.0;
        }
        if schritt == 1.0 && pos.fract() == 0.0 {
            let (l, r) = self.frame(pos as usize);
            return (l + r) * 0.5;
        }
        if !self.waehle_bank(schritt, leser) {
            return 0.0;
        }
        let Some(stufe) = self.stufen.get(leser.stufe) else {
            return 0.0;
        };
        let Some(bank) = leser
            .bank
            .and_then(|i| self.banken.banken.get(usize::from(i.get()) - 1))
            .map(|b| &b.bank)
        else {
            return 0.0;
        };
        let ort = pos * halbstufen_inverse(leser.stufe);
        let ganz = ort as usize;
        let Some(mono) = stufe.fenster_mono(ganz, bank.hd()) else {
            return 0.0;
        };
        bank.wert_sampler_mono_vorbereitet(mono, ort - ganz as f64)
    }
}

/// Offline-Bau aus genau den bereits zugeschnittenen Frames; keine Nachbarregion.
impl SampleStufe {
    fn aus_track(
        track: &TrackPuffer,
        kanaele: usize,
        abbrechen: &mut dyn FnMut() -> bool,
    ) -> Result<Self, String> {
        let frames = track.frames();
        let stride = frames
            .checked_add(2 * SAMPLER_GUARD)
            .ok_or("Samplerquelle ist zu gross")?;
        let mut pcm = vec![
            0.0;
            stride
                .checked_mul(kanaele)
                .ok_or("Samplerquelle ist zu gross")?
        ];
        for n in 0..frames {
            if n.is_multiple_of(4096) && abbrechen() {
                return Err("Samplerwahl wurde ersetzt".into());
            }
            let (l, r) = track.frame(n);
            pcm[SAMPLER_GUARD + n] = l;
            if kanaele == 2 {
                pcm[stride + SAMPLER_GUARD + n] = r;
            }
        }
        Ok(Self {
            pcm: pcm.into_boxed_slice(),
            frames,
            stride,
            kanaele,
        })
    }
    fn aus_interleaved(pcm: &[f32], frames: usize, kanaele: usize) -> Self {
        let stride = frames + 2 * SAMPLER_GUARD;
        let mut planar = vec![0.0; stride * kanaele];
        for kanal in 0..kanaele {
            for n in 0..frames {
                planar[kanal * stride + SAMPLER_GUARD + n] = pcm[n * kanaele + kanal];
            }
        }
        Self {
            pcm: planar.into_boxed_slice(),
            frames,
            stride,
            kanaele,
        }
    }
}

/// Dieselbe 2:1-Wandlerfolge, aber nur ein begrenzter Eingangschunk statt PCM-Kopie.
fn halbiere(
    kern: &Arc<Kern>,
    frames: usize,
    kanaele: usize,
    frame: &mut dyn FnMut(usize) -> (f32, f32),
    abbrechen: &mut dyn FnMut() -> bool,
) -> Result<Vec<f32>, String> {
    let mut aus = vec![0.0; frames.div_ceil(2) * kanaele];
    let mut block = vec![0.0; frames.min(4096) * kanaele];
    let mut strom = Wandler::fuer_raten(Arc::clone(kern), kanaele, 2, 1);
    let mut gelesen = 0;
    let mut geschrieben = 0;
    while gelesen < frames {
        if abbrechen() {
            return Err("Samplerwahl wurde ersetzt".into());
        }
        let blockframes = (frames - gelesen).min(4096);
        for n in 0..blockframes {
            let (l, r) = frame(gelesen + n);
            block[n * kanaele] = l;
            if kanaele == 2 {
                block[n * kanaele + 1] = r;
            }
        }
        let mut offset = 0;
        while offset < blockframes {
            if abbrechen() {
                return Err("Samplerwahl wurde ersetzt".into());
            }
            let (verbrauch, erzeugt) = strom.verarbeite(
                &block[offset * kanaele..blockframes * kanaele],
                &mut aus[geschrieben..],
            );
            offset += verbrauch;
            geschrieben += erzeugt * kanaele;
            if verbrauch == 0 && erzeugt == 0 {
                return Err("Samplerwandlung macht keinen Fortschritt".into());
            }
        }
        gelesen += blockframes;
    }
    let erzeugt = strom.abschliessen(&mut aus[geschrieben..]);
    if geschrieben + erzeugt * kanaele != aus.len() {
        return Err("Samplerwandlung ist unvollstaendig".into());
    }
    Ok(aus)
}

/// Die geliehene Basis kann nicht vor dieser Erweiterung verschwinden; kein Arc/PCM
/// wird in den Callback geliefert.
#[derive(Debug)]
pub struct StereoSamplerQuelle {
    basis: RessourcenLeihe<SamplerQuelle>,
    stufen: Box<[SampleStufe]>,
    zielrate: u32,
    max_schritt: f64,
    quellstufen: usize,
}
impl StereoSamplerQuelle {
    pub(super) fn bauen(
        basis: RessourcenLeihe<SamplerQuelle>,
        zielrate: u32,
        abbrechen: &mut dyn FnMut() -> bool,
    ) -> Result<Self, String> {
        if zielrate == 0 {
            return Err("Stereo-Workerzielrate muss positiv sein".into());
        }
        let max_schritt = max_schritt_fuer_rate(basis.quellrate, zielrate);
        let anzahl =
            (((max_schritt.max(1.0).to_bits() >> 52) & 0x7ff) as usize - 1023).min(SAMPLER_STUFEN);
        // Die Basis trägt ihre Halbstufen schon je Seite; nur tiefere werden hier zusätzlich gebaut.
        let kanaele = basis.stufen.first().ok_or("Samplerbasis fehlt")?.kanaele;
        let erste = basis.stufen.len().saturating_sub(1);
        let mut stufen: Vec<SampleStufe> = Vec::with_capacity(anzahl.saturating_sub(erste));
        for _ in erste..anzahl {
            if abbrechen() {
                return Err("Stereo-Samplerwahl wurde ersetzt".into());
            }
            let vorher = stufen
                .last()
                .or_else(|| basis.stufen.last())
                .ok_or("Samplerbasis fehlt")?;
            let frames = vorher.frames.div_ceil(2);
            let aus = halbiere(
                &basis.banken.offline,
                vorher.frames,
                kanaele,
                &mut |n| vorher.frame(n),
                abbrechen,
            )?;
            stufen.push(SampleStufe::aus_interleaved(&aus, frames, kanaele));
        }
        Ok(Self {
            basis,
            stufen: stufen.into_boxed_slice(),
            zielrate,
            max_schritt,
            quellstufen: anzahl + 1,
        })
    }
    pub fn zielrate(&self) -> u32 {
        self.zielrate
    }
    /// Die Stufe `i`: erst die der Basis, dahinter die eigenen tieferen.
    #[inline]
    fn stufe(&self, i: usize) -> Option<&SampleStufe> {
        self.basis
            .stufen
            .get(i)
            .or_else(|| self.stufen.get(i.checked_sub(self.basis.stufen.len())?))
    }
    pub fn bytes(&self) -> usize {
        self.stufen
            .iter()
            .map(|s| s.pcm.len() * size_of::<f32>())
            .sum()
    }
    pub fn heap_bytes(&self) -> usize {
        self.bytes() + self.stufen.len() * size_of::<SampleStufe>()
    }
    #[inline]
    pub fn lesen(&self, pos: f64, schritt: f64, leser: &mut SamplerLeser) -> (f32, f32) {
        if !pos.is_finite()
            || pos < 0.0
            || !schritt.is_finite()
            || schritt <= 0.0
            || schritt > self.max_schritt
        {
            return (0.0, 0.0);
        }
        if schritt == 1.0 && pos.fract() == 0.0 {
            return self.basis.frame(pos as usize);
        }
        if !self
            .basis
            .waehle_bank_fuer_stufen(schritt, leser, self.quellstufen)
        {
            return (0.0, 0.0);
        }
        let Some(stufe) = self.stufe(leser.stufe) else {
            return (0.0, 0.0);
        };
        self.basis.seiten(stufe, pos, leser)
    }
}

/// Beide tatsächlichen Reihungen zulassen, ohne Filter-/Ratioschranken zu lockern.
fn max_schritt_fuer_rate(quellrate: u32, zielrate: u32) -> f64 {
    let fs = f64::from(quellrate);
    let ft = f64::from(zielrate);
    (20.0 * fs / ft).max((fs / ft) * 20.0)
}

impl SamplerQuelle {
    /// Vor der Sourceadmission berechnet, mit der Grenze von 12 MiB. Ergebnis enthält
    /// genau eine sourcehaltende Trackhülle; keine Raw-Mirrorkopie.
    pub fn aufnahmegrenzen_max() -> (u64, u64) {
        let b = super::SEQUENZER_CLIP_PCM_BYTES_MAX;
        let meta = (SAMPLER_STUFEN + 1) * size_of::<SampleStufe>();
        let resident = SAMPLER_PCM_BYTES_MAX
            + meta
            + size_of::<Self>()
            + 2 * size_of::<usize>()
            + size_of::<TrackPuffer>()
            + 2 * size_of::<usize>();
        // Zugleich leben höchstens zweimal das Original-PCM: die fertigen Stufen, dazu die neue verschachtelt und
        // planar. 2.5× ist die obere Schranke.
        let stream = (320 + 8) * 2 * 2 * size_of::<f32>() + 320 * size_of::<f32>();
        let chunk = 4096 * 2 * size_of::<f32>();
        let producer = 5 * b / 2
            + (SAMPLER_STUFEN + 1) * 3 * 2 * SAMPLER_GUARD * size_of::<f32>()
            + meta
            + chunk
            + stream
            + size_of::<Self>()
            + 2 * size_of::<usize>()
            + size_of::<TrackPuffer>()
            + 2 * size_of::<usize>();
        (resident as u64, producer as u64)
    }
}

impl SamplerQuelle {
    /// Genau die benötigten Workerlevel zählen vor Admission; keine PCM-Allokation.
    /// Rückgabe (dauerhaft während Job, zusätzlicher Baupeak). Die Basis bleibt separat gepinnt.
    pub fn stereo_arbeitsgrenzen(&self, zielrate: u32) -> Result<(u64, u64), String> {
        if zielrate == 0 {
            return Err("Stereo-Workerzielrate muss positiv sein".into());
        }
        let max_schritt = max_schritt_fuer_rate(self.quellrate, zielrate);
        let anzahl =
            (((max_schritt.max(1.0).to_bits() >> 52) & 0x7ff) as usize - 1023).min(SAMPLER_STUFEN);
        // Die Basis trägt ihre Halbstufen schon je Seite: Zusätzlich zählen nur tiefere.
        let letzte = self.stufen.last().ok_or("Samplerbasis fehlt")?;
        let kanaele = letzte.kanaele;
        let erste = self.stufen.len().saturating_sub(1);
        let mut frames = letzte.frames;
        let mut pcm = 0usize;
        let mut temp = 0usize;
        for _ in erste..anzahl {
            frames = frames.div_ceil(2);
            pcm = pcm
                .checked_add(
                    (frames + 2 * SAMPLER_GUARD)
                        .checked_mul(kanaele)
                        .and_then(|n| n.checked_mul(size_of::<f32>()))
                        .ok_or("Stereo-Workerreserve läuft über")?,
                )
                .ok_or("Stereo-Workerreserve läuft über")?;
            temp = temp.max(
                frames
                    .checked_mul(kanaele)
                    .and_then(|n| n.checked_mul(size_of::<f32>()))
                    .ok_or("Stereo-Workerreserve läuft über")?,
            );
        }
        let resident = pcm
            .checked_add(anzahl.saturating_sub(erste) * size_of::<SampleStufe>())
            .and_then(|n| n.checked_add(size_of::<TrackPuffer>() + 2 * size_of::<usize>()))
            .ok_or("Stereo-Workerreserve läuft über")?;
        let bau = if anzahl > erste {
            temp + 4096 * kanaele * size_of::<f32>()
                + (320 + 8) * 2 * kanaele * size_of::<f32>()
                + 320 * size_of::<f32>()
        } else {
            0
        };
        Ok((resident as u64, (resident + bau) as u64))
    }
}

#[cfg(test)]
mod owned_tests {
    use super::*;
    use crate::ressourcen::broker::{Erzeugt, Laufzeitbroker};
    use crate::ressourcen::{
        Bedarf, Jobklasse, Quellschluessel, Ressourcenart, Ressourcenschluessel,
    };
    async fn echte_quelle(
        frames: usize,
        fs: u32,
        ft: u32,
    ) -> (Laufzeitbroker, RessourcenLeihe<SamplerQuelle>) {
        let broker = Laufzeitbroker::speicherschonend();
        let key = |kind: &str| Ressourcenschluessel {
            quelle: Quellschluessel {
                algorithmus: "owned-selector-test".into(),
                fingerprint: kind.into(),
                decoder_revision: 1,
            },
            art: Ressourcenart::SequenzerClip,
            verfahrens_revision: 530,
            parameter_digest: 0,
        };
        let banken = broker
            .anfordern(
                Bedarf {
                    klasse: Jobklasse::Export,
                    cpu_einheiten: 1,
                    io_einheiten: 0,
                    bytes_spitze: 20 * 1024 * 1024,
                    bytes_ergebnis_max: 18 * 1024 * 1024,
                    ergebnis: Some(key("bank")),
                    absicht: None,
                },
                |s| {
                    let banks = SamplerBanken::bauen(&mut || s.soll_abbrechen())?;
                    let bytes = banks.payload_bytes() as u64;
                    Ok::<_, String>(Erzeugt::neu(banks, bytes))
                },
            )
            .await
            .unwrap();
        let (max, peak) = SamplerQuelle::aufnahmegrenzen_max();
        let source = broker
            .anfordern(
                Bedarf {
                    klasse: Jobklasse::Export,
                    cpu_einheiten: 1,
                    io_einheiten: 0,
                    bytes_spitze: peak + (frames * 8) as u64,
                    bytes_ergebnis_max: max,
                    ergebnis: Some(key("source")),
                    absicht: None,
                },
                move |s| {
                    let pcm = TrackPuffer::aus_samples(
                        vec![0.0; frames * 2].into_boxed_slice(),
                        2,
                        fs,
                        frames,
                    );
                    let q = SamplerQuelle::bauen_fuer_rate(&pcm, ft, banken, &mut || {
                        s.soll_abbrechen()
                    })?;
                    let bytes = q.payload_bytes() as u64;
                    drop(pcm);
                    Ok::<_, String>(Erzeugt::neu(q, bytes))
                },
            )
            .await
            .unwrap();
        (broker, source)
    }
    /// Eine Stereoquelle liest im Studio, was der Export liest: jede Stelle, jede Tonhöhe, Bit für Bit; die Mitte
    /// ist die Mitte beider Seiten. Kontrolle: Die zwei Seiten sind wirklich verschieden, auch in den Halbstufen
    /// — eine Monofassung gäbe auf beiden dasselbe.
    #[tokio::test]
    async fn stereo_im_studio_ist_stereo_im_export() {
        let broker = Laufzeitbroker::speicherschonend();
        let key = |kind: &str| Ressourcenschluessel {
            quelle: Quellschluessel {
                algorithmus: "stereo-live-test".into(),
                fingerprint: kind.into(),
                decoder_revision: 1,
            },
            art: Ressourcenart::SequenzerClip,
            verfahrens_revision: 530,
            parameter_digest: 0,
        };
        let bedarf = |name: &str, spitze: u64, ergebnis: u64| Bedarf {
            klasse: Jobklasse::Export,
            cpu_einheiten: 1,
            io_einheiten: 0,
            bytes_spitze: spitze,
            bytes_ergebnis_max: ergebnis,
            ergebnis: Some(key(name)),
            absicht: None,
        };
        let banken = broker
            .anfordern(bedarf("bank", 20 * 1024 * 1024, 18 * 1024 * 1024), |s| {
                let banks = SamplerBanken::bauen(&mut || s.soll_abbrechen())?;
                let bytes = banks.payload_bytes() as u64;
                Ok::<_, String>(Erzeugt::neu(banks, bytes))
            })
            .await
            .unwrap();
        let (max, peak) = SamplerQuelle::aufnahmegrenzen_max();
        let frames = 8192usize;
        let quelle = broker
            .anfordern(
                bedarf("quelle", peak + (frames * 8) as u64, max),
                move |s| {
                    // Links 300 Hz, rechts 500 Hz bei 48 kHz.
                    let pcm: Vec<f32> = (0..frames)
                        .flat_map(|n| {
                            let t = n as f32 / 48_000.0 * std::f32::consts::TAU;
                            [0.5 * (300.0 * t).sin(), 0.4 * (500.0 * t).sin()]
                        })
                        .collect();
                    let roh = TrackPuffer::aus_samples(pcm.into_boxed_slice(), 2, 48_000, frames);
                    let q = SamplerQuelle::bauen_fuer_rate(&roh, 48_000, banken, &mut || {
                        s.soll_abbrechen()
                    })?;
                    let bytes = q.payload_bytes() as u64;
                    Ok::<_, String>(Erzeugt::neu(q, bytes))
                },
            )
            .await
            .unwrap();
        // Vier Teile: die Aufnahme zweimal, ihre Halbstufen zusammen noch einmal so viel (dazu die Ränder).
        let ohne_raender: usize = quelle.stufen.iter().map(|s| s.frames * s.kanaele).sum();
        assert!(quelle.stufen.iter().all(|s| s.kanaele == 2));
        assert!(ohne_raender <= 4 * frames + 2 * SAMPLER_STUFEN);
        assert!(quelle.payload_bytes() <= SAMPLER_PCM_BYTES_MAX);
        let export = StereoSamplerQuelle::bauen(quelle.clone(), 48_000, &mut || false).unwrap();
        assert_eq!(
            export.bytes(),
            0,
            "die Basis trägt jede Stufe, die der Export bei dieser Rate braucht"
        );
        for schritt in [0.25, 0.919, 1.0, 1.0594, 2.0, 3.3, 7.9] {
            let (mut a, mut b, mut m) = (
                SamplerLeser::default(),
                SamplerLeser::default(),
                SamplerLeser::default(),
            );
            let mut pos = 512.0;
            let mut verschieden = 0.0f32;
            for _ in 0..256 {
                crate::haufenzaehler::nullen();
                let live = quelle.lesen_stereo(pos, schritt, &mut a);
                assert_eq!(
                    (
                        crate::haufenzaehler::rufe(),
                        crate::haufenzaehler::freigegeben()
                    ),
                    (0, 0)
                );
                let datei = export.lesen(pos, schritt, &mut b);
                assert_eq!(
                    (live.0.to_bits(), live.1.to_bits()),
                    (datei.0.to_bits(), datei.1.to_bits()),
                    "Schritt {schritt}, Stelle {pos}"
                );
                let mitte = quelle.lesen_mono(pos, schritt, &mut m);
                assert_eq!(mitte.to_bits(), ((live.0 + live.1) * 0.5).to_bits());
                verschieden = verschieden.max((live.0 - live.1).abs());
                pos += schritt;
            }
            assert!(verschieden > 0.1, "Schritt {schritt}: {verschieden}");
        }
        // Ausserhalb der Aufnahme und mit unmöglichen Zahlen: Stille, keine Panik.
        for (pos, schritt) in [
            (-1.0, 1.5),
            (f64::NAN, 1.5),
            (1e12, 1.5),
            (10.0, 0.0),
            (10.0, f64::INFINITY),
        ] {
            assert_eq!(
                quelle.lesen_stereo(pos, schritt, &mut SamplerLeser::default()),
                (0.0, 0.0)
            );
        }
    }
    fn referenz(q: &SamplerQuelle, step: f64) -> Option<(usize, u64, usize)> {
        if !step.is_finite() || step <= 0.0 {
            return None;
        }
        let exponent = ((step.max(1.0).to_bits() >> 52) & 0x7ff) as usize - 1023;
        let stufe = exponent.min(q.stufen.len().saturating_sub(1));
        let factor = 1u64 << stufe;
        let rest = step / factor as f64;
        if rest > 2.0 {
            return None;
        }
        let x = (1.0 / rest).min(1.0) + 1e-12;
        let i = q.banken.banken.partition_point(|b| b.skala > x);
        q.banken.banken.get(i).map(|_| (stufe, factor, i))
    }
    #[tokio::test]
    async fn owned_reader_index_intervall_und_alle37_lods_folgen_dem_exakten_orakel() {
        let (_broker, q) = echte_quelle(513, u32::MAX, 1).await;
        assert_eq!(q.stufen.len(), 37);
        assert_eq!(size_of::<SamplerLeser>(), 56);
        let mut steps = vec![0.05, 0.25, 0.5, 1.0, 1.99, 2.0, 20.0];
        // Bankthreshold plus ULP, jede LOD plus ULP, auf/absteigende Glides,
        // sowie echte beiden Quell-/Geräte-Rechenreihungen.
        for level in 0..37 {
            let factor = (1u64 << level) as f64;
            for bank in &q.banken.banken {
                let step = factor / (bank.skala - 1e-12);
                let bits = step.to_bits();
                steps.extend([f64::from_bits(bits - 1), step, f64::from_bits(bits + 1)]);
            }
            let bits = factor.to_bits();
            steps.extend([f64::from_bits(bits - 1), factor, f64::from_bits(bits + 1)]);
        }
        for fs in [8000u32, 44_100, 48_000, 192_000, u32::MAX] {
            for ft in [1u32, 8000, 44_100, 48_000, 192_000] {
                for pitch in [0.05, 1.0, 20.0] {
                    steps.extend([
                        pitch * f64::from(fs) / f64::from(ft),
                        (f64::from(fs) / f64::from(ft)) * pitch,
                    ]);
                }
            }
        }
        for direction in [false, true] {
            let mut reader = SamplerLeser::default();
            for n in 0..steps.len() {
                let step = steps[if direction { steps.len() - 1 - n } else { n }];
                let want = referenz(&q, step);
                let got = q.waehle_bank(step, &mut reader);
                assert_eq!(got, want.is_some(), "step={step}");
                if let Some((level, factor, index)) = want {
                    assert_eq!(
                        (
                            reader.stufe,
                            reader.faktor.to_bits(),
                            reader.bank.unwrap().get()
                        ),
                        (level, (factor as f64).to_bits(), (index + 1) as u8)
                    );
                }
            }
        }
        // Wirksame Negativprobe: falsch breiter Intervallcache übernimmt Bank0
        // bei tatsächlich ausgewählter tieferer Bank.
        let mut mutant = SamplerLeser {
            bank: std::num::NonZeroU8::new(1),
            stufe: 0,
            faktor: 1.0,
            skala_unten: 0.0,
            skala_oben: f64::INFINITY,
            quellstufen: q.stufen.len(),
            ..Default::default()
        };
        assert!(q.waehle_bank(1.9, &mut mutant));
        assert_ne!(
            usize::from(mutant.bank.unwrap().get()) - 1,
            referenz(&q, 1.9).unwrap().2
        );
        for step in [f64::NAN, f64::INFINITY, -1.0, 0.0] {
            assert_eq!(q.lesen_mono(10.0, step, &mut SamplerLeser::default()), 0.0);
        }
        for level in &q.stufen {
            assert!(level.pcm[..SAMPLER_GUARD].iter().all(|x| *x == 0.0));
            assert!(
                level.pcm[SAMPLER_GUARD + level.frames..level.stride]
                    .iter()
                    .all(|x| *x == 0.0)
            );
        }
    }
}

#[cfg(test)]
impl SamplerQuelle {
    fn waehle_bank_fuer_stufen_power_old(
        &self,
        schritt: f64,
        leser: &mut SamplerLeser,
        quellstufen: usize,
    ) -> bool {
        if leser.letzter_schritt == schritt && leser.quellstufen == quellstufen {
            return leser.bank.is_some();
        }
        let exponent = ((schritt.max(1.0).to_bits() >> 52) & 0x7ff) as usize - 1023;
        let stufe = exponent.min(quellstufen.saturating_sub(1));
        let faktor = (1u64 << stufe) as f64;
        let rest = schritt / faktor;
        if rest > 2.0 {
            return false;
        }
        let x = (1.0 / rest).min(1.0) + 1e-12;
        if leser.bank.is_some()
            && leser.stufe == stufe
            && leser.quellstufen == quellstufen
            && leser.skala_unten <= x
            && x < leser.skala_oben
        {
            leser.letzter_schritt = schritt;
            return true;
        }
        let banken = &self.banken.banken;
        let i = banken.partition_point(|b| b.skala > x);
        leser.stufe = stufe;
        leser.faktor = faktor;
        leser.bank = banken
            .get(i)
            .and_then(|_| u8::try_from(i + 1).ok())
            .and_then(std::num::NonZeroU8::new);
        leser.skala_unten = banken.get(i).map_or(f64::INFINITY, |b| b.skala);
        leser.skala_oben = if i == 0 {
            f64::INFINITY
        } else {
            banken[i - 1].skala
        };
        leser.quellstufen = quellstufen;
        leser.letzter_schritt = schritt;
        leser.bank.is_some()
    }
    fn lesen_stereo_power_old(
        &self,
        pos: f64,
        schritt: f64,
        leser: &mut SamplerLeser,
    ) -> (f32, f32) {
        if !pos.is_finite() || pos < 0.0 || !schritt.is_finite() || schritt <= 0.0 {
            return (0.0, 0.0);
        }
        if schritt == 1.0 && pos.fract() == 0.0 {
            return self.frame(pos as usize);
        }
        if !self.waehle_bank_fuer_stufen_power_old(schritt, leser, self.stufen.len()) {
            return (0.0, 0.0);
        }
        let Some(stufe) = self.stufen.get(leser.stufe) else {
            return (0.0, 0.0);
        };
        self.seiten_power_old(stufe, pos, leser)
    }
    fn seiten_power_old(&self, stufe: &SampleStufe, pos: f64, leser: &SamplerLeser) -> (f32, f32) {
        let Some(bank) = leser
            .bank
            .and_then(|i| self.banken.banken.get(usize::from(i.get()) - 1))
            .map(|b| &b.bank)
        else {
            return (0.0, 0.0);
        };
        let ort = pos / leser.faktor;
        let ganz = ort as usize;
        let (Some(l), Some(r)) = (
            stufe.fenster(ganz, bank.hd(), 0),
            stufe.fenster(ganz, bank.hd(), 1),
        ) else {
            return (0.0, 0.0);
        };
        bank.werte_sampler(l, r, ort - ganz as f64)
    }
    fn lesen_mono_power_old(&self, pos: f64, schritt: f64, leser: &mut SamplerLeser) -> f32 {
        if self.original.kanaele > 1 {
            let (l, r) = self.lesen_stereo_power_old(pos, schritt, leser);
            return (l + r) * 0.5;
        }
        if !pos.is_finite() || pos < 0.0 || !schritt.is_finite() || schritt <= 0.0 {
            return 0.0;
        }
        if schritt == 1.0 && pos.fract() == 0.0 {
            let (l, r) = self.frame(pos as usize);
            return (l + r) * 0.5;
        }
        if !self.waehle_bank_fuer_stufen_power_old(schritt, leser, self.stufen.len()) {
            return 0.0;
        }
        let Some(stufe) = self.stufen.get(leser.stufe) else {
            return 0.0;
        };
        let Some(bank) = leser
            .bank
            .and_then(|i| self.banken.banken.get(usize::from(i.get()) - 1))
            .map(|b| &b.bank)
        else {
            return 0.0;
        };
        let ort = pos / leser.faktor;
        let ganz = ort as usize;
        let Some(mono) = stufe.fenster_mono(ganz, bank.hd()) else {
            return 0.0;
        };
        bank.wert_sampler_mono_vorbereitet(mono, ort - ganz as f64)
    }
}
#[cfg(test)]
impl StereoSamplerQuelle {
    fn lesen_power_old(&self, pos: f64, schritt: f64, leser: &mut SamplerLeser) -> (f32, f32) {
        if !pos.is_finite()
            || pos < 0.0
            || !schritt.is_finite()
            || schritt <= 0.0
            || schritt > self.max_schritt
        {
            return (0.0, 0.0);
        }
        if schritt == 1.0 && pos.fract() == 0.0 {
            return self.basis.frame(pos as usize);
        }
        if !self
            .basis
            .waehle_bank_fuer_stufen_power_old(schritt, leser, self.quellstufen)
        {
            return (0.0, 0.0);
        }
        let Some(stufe) = self.stufe(leser.stufe) else {
            return (0.0, 0.0);
        };
        self.basis.seiten_power_old(stufe, pos, leser)
    }
}
#[cfg(test)]
mod power_division_owned_tests {
    use super::*;
    use crate::ressourcen::broker::{Erzeugt, Laufzeitbroker};
    use crate::ressourcen::{
        Bedarf, Jobklasse, Quellschluessel, Ressourcenart, Ressourcenschluessel,
    };
    fn state(r: &SamplerLeser) -> [u64; 8] {
        [
            r.letzter_schritt.to_bits(),
            r.stufe as u64,
            r.faktor.to_bits(),
            r.bank.map_or(0, |i| u64::from(i.get())),
            r.skala_unten.to_bits(),
            r.skala_oben.to_bits(),
            r.quellstufen as u64,
            size_of::<SamplerLeser>() as u64,
        ]
    }
    fn key(tag: &str) -> Ressourcenschluessel {
        Ressourcenschluessel {
            quelle: Quellschluessel {
                algorithmus: "owned-power-test".into(),
                fingerprint: tag.into(),
                decoder_revision: 1,
            },
            art: Ressourcenart::SequenzerClip,
            verfahrens_revision: 530,
            parameter_digest: 0,
        }
    }
    async fn sources() -> (Laufzeitbroker, Vec<RessourcenLeihe<SamplerQuelle>>) {
        let broker = Laufzeitbroker::speicherschonend();
        let banks = broker
            .anfordern(
                Bedarf {
                    klasse: Jobklasse::Export,
                    cpu_einheiten: 1,
                    io_einheiten: 0,
                    bytes_spitze: 20 * 1024 * 1024,
                    bytes_ergebnis_max: 18 * 1024 * 1024,
                    ergebnis: Some(key("banks")),
                    absicht: None,
                },
                |s| {
                    let b = SamplerBanken::bauen(&mut || s.soll_abbrechen())?;
                    let n = b.payload_bytes() as u64;
                    Ok::<_, String>(Erzeugt::neu(b, n))
                },
            )
            .await
            .expect("actual owned banks");
        let mut sources = Vec::new();
        for fs in [1u32, 48_000, u32::MAX] {
            for channels in [1u16, 2] {
                let banks = banks.clone();
                let frames = 4096usize;
                let (resident, peak) = SamplerQuelle::aufnahmegrenzen_max();
                let source = broker
                    .anfordern(
                        Bedarf {
                            klasse: Jobklasse::Export,
                            cpu_einheiten: 1,
                            io_einheiten: 0,
                            bytes_spitze: peak + (frames * usize::from(channels) * 4) as u64,
                            bytes_ergebnis_max: resident,
                            ergebnis: Some(key(&format!("{fs}-{channels}"))),
                            absicht: None,
                        },
                        move |s| {
                            let pcm: Vec<f32> = (0..frames)
                                .flat_map(|n| {
                                    let l = ((n * 37 % 83) as f32 - 41.0) / 128.0;
                                    let r = ((n * 19 % 97) as f32 - 48.0) / 128.0;
                                    if channels == 1 { vec![l] } else { vec![l, r] }
                                })
                                .collect();
                            let raw = TrackPuffer::aus_samples(
                                pcm.into_boxed_slice(),
                                channels,
                                fs,
                                frames,
                            );
                            let q = SamplerQuelle::bauen_fuer_rate(&raw, 1, banks, &mut || {
                                s.soll_abbrechen()
                            })?;
                            let n = q.payload_bytes() as u64;
                            drop(raw);
                            Ok::<_, String>(Erzeugt::neu(q, n))
                        },
                    )
                    .await
                    .expect("actual charged owned source");
                sources.push(source);
            }
        }
        (broker, sources)
    }
    #[test]
    fn power_scaling_all37_levels_has_original_ieee_bits() {
        for level in 0..=SAMPLER_STUFEN {
            let factor = (1u64 << level) as f64;
            assert_eq!(
                halbstufen_inverse(level).to_bits(),
                (1.0 / factor).to_bits()
            );
            for x in [
                -0.0,
                0.0,
                f64::from_bits(1),
                f64::from_bits(2),
                f64::from_bits(0x000f_ffff_ffff_ffff),
                f64::MIN_POSITIVE,
                f64::MIN_POSITIVE.next_up(),
                1.0f64.next_down(),
                1.0,
                1.0f64.next_up(),
                20.0 * f64::from(u32::MAX),
                f64::MAX,
            ] {
                assert_eq!(
                    (x * halbstufen_inverse(level)).to_bits(),
                    (x / factor).to_bits()
                );
            }
        }
    }
    #[tokio::test]
    async fn owned_selector_mono_and_stereo_pcm_keep_whole_original_state() {
        let (broker, sources) = sources().await;
        let mut cases = 0usize;
        let mut wrong_position_detected = false;
        for source in sources {
            assert!(source.stufen.len() <= 37);
            let mut steps = vec![
                -1.0,
                -0.0,
                0.0,
                f64::from_bits(1),
                f64::NAN,
                f64::INFINITY,
                0.05,
                0.5,
                1.0f64.next_down(),
                1.0,
                1.0f64.next_up(),
                1.9,
                20.0,
            ];
            for level in 0..=SAMPLER_STUFEN {
                let factor = (1u64 << level) as f64;
                steps.extend([factor.next_down(), factor, factor.next_up()]);
                for bank in &source.banken.banken {
                    let edge = factor / (bank.skala - 1e-12);
                    steps.extend([edge.next_down(), edge, edge.next_up()]);
                }
            }
            let positions = [
                -1.0,
                -0.0,
                0.0,
                f64::from_bits(1),
                0.5,
                1.0f64.next_down(),
                1.0,
                1.0f64.next_up(),
                127.5,
                2048.25,
                4095.5,
                4096.0,
                f64::NAN,
                f64::INFINITY,
            ];
            let mut actual = SamplerLeser::default();
            let mut old = actual;
            for step in &steps {
                if step.is_finite() && *step > 0.0 {
                    assert_eq!(
                        source.waehle_bank_fuer_stufen(*step, &mut actual, source.stufen.len()),
                        source.waehle_bank_fuer_stufen_power_old(
                            *step,
                            &mut old,
                            source.stufen.len()
                        )
                    );
                    assert_eq!(state(&actual), state(&old));
                }
            }
            let mut actual = SamplerLeser::default();
            let mut old = actual;
            for (i, step) in steps.iter().enumerate() {
                let pos = positions[i % positions.len()];
                let a = source.lesen_mono(pos, *step, &mut actual);
                let b = source.lesen_mono_power_old(pos, *step, &mut old);
                assert_eq!(a.to_bits(), b.to_bits());
                assert_eq!(state(&actual), state(&old));
                cases += 1;
                if pos.is_finite() && pos > 0.0 && step.is_finite() && *step > 0.0 {
                    wrong_position_detected |= a.to_bits()
                        != source
                            .lesen_mono(pos * 0.5, *step, &mut SamplerLeser::default())
                            .to_bits();
                }
            }
            let (_, peak) = source.stereo_arbeitsgrenzen(1).expect("worker bounds");
            let stereo_cases = broker
                .ausfuehren(
                    Bedarf {
                        klasse: Jobklasse::Export,
                        cpu_einheiten: 1,
                        io_einheiten: 0,
                        bytes_spitze: peak,
                        bytes_ergebnis_max: 0,
                        ergebnis: None,
                        absicht: None,
                    },
                    move |_| {
                        let stereo = StereoSamplerQuelle::bauen(source, 1, &mut || false)?;
                        let mut a = SamplerLeser::default();
                        let mut b = a;
                        for (i, step) in steps.iter().enumerate().rev() {
                            let pos = positions[i % positions.len()];
                            let got = stereo.lesen(pos, *step, &mut a);
                            let old = stereo.lesen_power_old(pos, *step, &mut b);
                            assert_eq!(
                                (got.0.to_bits(), got.1.to_bits()),
                                (old.0.to_bits(), old.1.to_bits())
                            );
                            assert_eq!(state(&a), state(&b));
                        }
                        Ok::<_, String>(steps.len())
                    },
                )
                .await
                .expect("real charged stereo worker");
            cases += stereo_cases;
        }
        assert!(cases > 100_000, "real full reader cases");
        assert!(wrong_position_detected);
    }
}
