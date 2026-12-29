//! Budgetierte fertig gerenderte Datei hinter dem Live-Master. Prüfung im budgetierten Blockingworker, Übergabe in
//! O(1); Callback liest vorhandene Frames.
//!
//! Der Spieler liefert nur Frames und seinen Zustand. Blenden, Halten des letzten Frames und die letzte Klemme
//! gehören dem Mixer: Der Halt und das Entfernen treffen im selben Callbackblock ein, der Spieler ist dann schon
//! entsorgt, bevor eine Blende in ihm einen Frame gespielt hätte.
mod naht;

use self::naht::Naht;
use crate::decode::{GeteilterTrack, TrackPuffer};
use crate::ressourcen::RessourcenLeihe;
use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};

pub const DATEIVORSCHAU_MAX_BYTES: usize = 64 * 1024 * 1024;

#[derive(Debug)]
pub struct DateivorschauStatus {
    pub frames: u64,
    pub abtastrate: u32,
    version: AtomicU64,
    angewendet: AtomicBool,
    position: AtomicU64,
    fertig: AtomicBool,
    ausgabe_aktiv: AtomicBool,
}
#[derive(Debug, Clone, Copy)]
pub struct DateivorschauStand {
    pub position: u64,
    pub fertig: bool,
    pub ausgabe_aktiv: bool,
    pub angewendet: bool,
}
impl DateivorschauStatus {
    #[cfg(test)]
    pub fn angewendet(&self) -> bool {
        self.angewendet.load(Ordering::Acquire)
    }
    pub fn lies(&self) -> Option<DateivorschauStand> {
        for _ in 0..4 {
            let version = self.version.load(Ordering::Acquire);
            if version & 1 != 0 {
                continue;
            }
            let stand = DateivorschauStand {
                position: self.position.load(Ordering::Relaxed),
                fertig: self.fertig.load(Ordering::Relaxed),
                ausgabe_aktiv: self.ausgabe_aktiv.load(Ordering::Relaxed),
                angewendet: self.angewendet.load(Ordering::Relaxed),
            };
            std::sync::atomic::fence(Ordering::Acquire);
            if self.version.load(Ordering::Relaxed) == version {
                return Some(stand);
            }
        }
        None
    }
    #[cfg(test)]
    pub fn position(&self) -> u64 {
        self.position.load(Ordering::Acquire)
    }
    #[cfg(test)]
    pub fn fertig(&self) -> bool {
        self.fertig.load(Ordering::Acquire)
    }
    #[cfg(test)]
    pub fn ausgabe_aktiv(&self) -> bool {
        self.ausgabe_aktiv.load(Ordering::Acquire)
    }
}

/// Nur der budgetierte Worker konstruiert diesen unveränderlichen, geprüften PCM-Wert.
/// Private Felder verhindern einen ungeprüften Callbackpuffer trotz Queueannahme.
#[derive(Debug)]
pub(crate) struct GeprueftesVorhoerPcm {
    track: GeteilterTrack,
}
impl GeprueftesVorhoerPcm {
    pub(crate) fn pruefe(
        pcm: TrackPuffer,
        rate: u32,
        soll_abbrechen: &mut dyn FnMut() -> bool,
    ) -> Result<Self, String> {
        Self::pruefe_geteilt(Arc::new(pcm), rate, soll_abbrechen)
    }
    fn pruefe_geteilt(
        track: GeteilterTrack,
        ausgabe_rate: u32,
        soll_abbrechen: &mut dyn FnMut() -> bool,
    ) -> Result<Self, String> {
        if ausgabe_rate == 0 || track.abtastrate() != ausgabe_rate || track.kanaele() != 2 {
            return Err("Vorhördatei braucht Stereo bei der aktuellen Ausgaberate".into());
        }
        let bytes = track
            .frames()
            .checked_mul(2)
            .and_then(|n| n.checked_mul(size_of::<f32>()))
            .ok_or_else(|| "Vorhördatei ist zu groß".to_string())?;
        if bytes == 0 || bytes > DATEIVORSCHAU_MAX_BYTES || bytes != track.bytes() {
            return Err(
                "Vorhörbereich ist leer oder überschreitet 64 MiB; kürzeren Bereich wählen".into(),
            );
        }
        for n in 0..track.frames() {
            if n % 4096 == 0 && soll_abbrechen() {
                return Err("Vorhörauftrag abgebrochen".into());
            }
            let (l, r) = track.frame(n);
            if !l.is_finite() || !r.is_finite() {
                return Err("Vorhördatei enthält nicht endliche Samples".into());
            }
        }
        Ok(Self { track })
    }
    pub(crate) fn bytes(&self) -> usize {
        self.track.bytes()
    }
}

#[derive(Debug)]
pub struct DateivorschauSpieler {
    track: GeteilterTrack,
    // Der Broker darf das Ergebnis nicht vor der Callback-Entsorgung ausbuchen.
    _leihe: Option<RessourcenLeihe<GeprueftesVorhoerPcm>>,
    status: Arc<DateivorschauStatus>,
    position: usize,
    /// Der Spieler beansprucht den Ausgang. Fällt erst, wenn der Mixer die Blende auf null gefahren hat (oder hart über
    /// [`DateivorschauSpieler::stop`]) — nicht schon beim Halt.
    ausgabe_aktiv: bool,
    /// Der Halt ist angekommen: Es werden keine Frames mehr geliefert, der Ausgang bleibt aber belegt, bis die Blende
    /// unten ist.
    stoppt: bool,
    naht: Naht,
    /// Aus dem Studio vorgehört: Dann gilt der Hörpegel des Studios auch hier.
    studio: bool,
}
impl DateivorschauSpieler {
    pub(crate) fn aus_leihe(
        leihe: RessourcenLeihe<GeprueftesVorhoerPcm>,
        ausgabe_rate: u32,
    ) -> Result<Self, String> {
        if leihe.track.abtastrate() != ausgabe_rate || ausgabe_rate == 0 {
            return Err("Audiogerät wurde während des Vorhörens gewechselt".into());
        }
        let track = Arc::clone(&leihe.track);
        Ok(Self::bauen(track, Some(leihe), ausgabe_rate))
    }
    #[cfg(test)]
    pub(crate) fn neu(track: GeteilterTrack, ausgabe_rate: u32) -> Result<Self, String> {
        let geprueft = GeprueftesVorhoerPcm::pruefe_geteilt(track, ausgabe_rate, &mut || false)?;
        Ok(Self::bauen(geprueft.track, None, ausgabe_rate))
    }
    fn bauen(
        track: GeteilterTrack,
        leihe: Option<RessourcenLeihe<GeprueftesVorhoerPcm>>,
        ausgabe_rate: u32,
    ) -> Self {
        let status = Arc::new(DateivorschauStatus {
            frames: track.frames() as u64,
            abtastrate: ausgabe_rate,
            version: AtomicU64::new(0),
            angewendet: AtomicBool::new(false),
            position: AtomicU64::new(0),
            fertig: AtomicBool::new(false),
            ausgabe_aktiv: AtomicBool::new(true),
        });
        Self {
            track,
            _leihe: leihe,
            status,
            position: 0,
            ausgabe_aktiv: true,
            stoppt: false,
            naht: Naht::default(),
            studio: false,
        }
    }
    /// Dieselbe Stelle in neuer Fassung: Läuft beim Einsetzen eine gleich lange Vorschau, geht es dort weiter, wo sie
    /// steht, 20 ms übergeblendet. Der Platz dafür entsteht hier, nicht im Callback.
    pub(crate) fn folgend(mut self) -> Self {
        self.naht = Naht::neu(self.track.abtastrate());
        self
    }
    /// Vorgehört aus dem Studio: so leise wie das Studio selbst.
    pub(crate) fn im_studio(mut self) -> Self {
        self.studio = true;
        self
    }
    pub(crate) fn aus_dem_studio(&self) -> bool {
        self.studio
    }
    /// Im Callback: übernimmt die Stelle von `alt`, um höchstens eine Schwingung versetzt. Falsch, wenn es dort nichts
    /// fortzusetzen gibt.
    pub(crate) fn uebernimm(&mut self, alt: &Self) -> bool {
        if self.naht.frames() == 0
            || !alt.spielt()
            // Zwei Wege rechnen dieselben Sekunden mitunter einen Frame verschieden lang.
            || alt.track.frames().abs_diff(self.track.frames()) > self.naht.frames()
            || alt.track.abtastrate() != self.track.abtastrate()
        {
            return false;
        }
        let (track, stelle) = (&self.track, alt.position);
        let versatz = self.naht.beginne(
            |voraus| alt.frame(voraus),
            |neben| {
                stelle
                    .checked_add_signed(neben)
                    .map_or((0.0, 0.0), |p| track.frame(p))
            },
        );
        self.position = stelle
            .saturating_add_signed(versatz)
            .min(self.track.frames());
        true
    }
    /// Was in `voraus` Frames klingt, samt einer laufenden Naht.
    fn frame(&self, voraus: usize) -> (f32, f32) {
        let neu = self.track.frame(self.position + voraus);
        self.naht.frame(voraus, neu)
    }
    pub fn status(&self) -> Arc<DateivorschauStatus> {
        Arc::clone(&self.status)
    }
    pub(crate) fn abtastrate(&self) -> u32 {
        self.track.abtastrate()
    }
    pub(crate) fn ausgabe_aktiv(&self) -> bool {
        self.ausgabe_aktiv
    }
    /// Ob die Quelle gerade Frames liefert: aktiv, nicht angehalten und noch nicht am Ende. Der Mixer fährt seinen
    /// Anteil auf 1, solange das gilt, und sonst auf 0.
    pub(crate) fn spielt(&self) -> bool {
        self.ausgabe_aktiv && !self.stoppt && self.position < self.track.frames()
    }
    /// Hart: Der Spieler gibt den Ausgang sofort frei. Ein Halt mitten im Stück geht über
    /// [`DateivorschauSpieler::ausblenden`].
    pub(crate) fn stop(&mut self) {
        self.ausgabe_aktiv = false;
    }
    /// Der Halt eines laufenden Stücks: keine Frames mehr, aber der Ausgang bleibt belegt, bis der Mixer die Blende auf
    /// null gefahren und dann [`DateivorschauSpieler::stop`] gerufen hat. Idempotent.
    pub(crate) fn ausblenden(&mut self) {
        self.stoppt = true;
    }
    pub(crate) fn naechstes(&mut self) -> (f32, f32) {
        if !self.spielt() {
            return (0.0, 0.0);
        }
        let frame = self.frame(0);
        self.position += 1;
        self.naht.weiter();
        frame
    }
    /// Nur am Blockende publizieren; kein Atomikschreibzugriff je Sample.
    pub(crate) fn melde(&self) {
        self.status.version.fetch_add(1, Ordering::AcqRel);
        self.status
            .position
            .store(self.position as u64, Ordering::Release);
        self.status
            .fertig
            .store(self.position >= self.track.frames(), Ordering::Release);
        self.status
            .ausgabe_aktiv
            .store(self.ausgabe_aktiv, Ordering::Release);
        self.status.angewendet.store(true, Ordering::Release);
        self.status.version.fetch_add(1, Ordering::Release);
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::audio::dsp::Glaetter;
    use crate::audio::master::{Mastermodus, Masterqualitaet};
    use crate::audio::{Abfall, Mixer};
    use crate::commands::AudioBefehl;

    fn track(pcm: Vec<f32>, rate: u32) -> GeteilterTrack {
        let frames = pcm.len() / 2;
        Arc::new(TrackPuffer::aus_samples(
            pcm.into_boxed_slice(),
            2,
            rate,
            frames,
        ))
    }
    #[test]
    fn vorgerenderter_master_kommt_bitgleich_ohne_zweite_masterkette_an() {
        for rate in [44_100, 48_000, 96_000] {
            let quelle: Vec<f32> = (0..rate / 8)
                .flat_map(|n| {
                    let l = (n as f32 * 0.071).sin() * 0.31;
                    let r = (n as f32 * 0.089).sin() * 0.23;
                    [l, r]
                })
                .collect();
            let auftrag = crate::audio::mastermix::Mastermix::aus_befehlen([
                AudioBefehl::MasterAusgang(Mastermodus::Saturator, 2.0, Masterqualitaet::Standard),
                AudioBefehl::MasterGainDb(-4.0),
            ]);
            let pcm =
                crate::audio::mastermix::rendere(&quelle, rate, &auftrag, &mut || false).unwrap();
            let mut mixer = Mixer::neu(rate as f32);
            mixer.cue_einschalten();
            mixer.booth_einschalten();
            let _ = mixer.befehl(AudioBefehl::MasterGainDb(-31.0));
            let _ = mixer.befehl(AudioBefehl::MasterAusgang(
                Mastermodus::Clipper,
                8.0,
                Masterqualitaet::Oversampled4x,
            ));
            let _ = mixer.befehl(AudioBefehl::CuePegel(1.0));
            let _ = mixer.befehl(AudioBefehl::BoothPegel(1.0));
            let mut warm = [0.0f32; 960];
            let mut warm_cue = [0.0f32; 960];
            let mut warm_booth = [0.0f32; 960];
            for _ in 0..100 {
                mixer.rendere_mit_bussen_ereignissen(
                    &mut warm,
                    2,
                    Some(&mut warm_cue),
                    Some(&mut warm_booth),
                    None,
                );
            }
            let spieler = DateivorschauSpieler::neu(track(pcm.clone(), rate), rate).unwrap();
            let status = spieler.status();
            assert!(
                mixer
                    .befehl(AudioBefehl::DateivorschauSetzen(Some(Box::new(spieler))))
                    .is_none()
            );
            let mut gehoert = vec![0.0; pcm.len()];
            let mut cue = vec![0.0; pcm.len()];
            let mut booth = vec![0.0; pcm.len()];
            mixer.rendere_mit_bussen_ereignissen(
                &mut gehoert,
                2,
                Some(&mut cue),
                Some(&mut booth),
                None,
            );
            assert_eq!(
                gehoert, pcm,
                "Main darf die Masterdatei nicht noch einmal färben"
            );
            assert_eq!(cue, pcm, "Cue 0dB ist dieselbe bereits begrenzte Datei");
            assert_eq!(booth, pcm, "Booth 0dB ist dieselbe bereits begrenzte Datei");
            assert!(status.fertig());
            assert_eq!(status.position(), status.frames);
            // Hinter dem Dateiende hält der Mixer den letzten Frame und blendet ihn aus: 18,4 ms, bei 96 kHz sind das
            // knapp vier dieser Blöcke. Hinter der Blende ist es still.
            for _ in 0..5 {
                mixer.rendere(&mut warm, 2);
            }
            assert!(warm.iter().all(|s| *s == 0.0));
            let nochmal =
                crate::audio::mastermix::rendere(&pcm, rate, &auftrag, &mut || false).unwrap();
            assert!(
                pcm.iter().zip(&nochmal).any(|(a, b)| (a - b).abs() > 1e-4),
                "Kontrolle: Doppelbearbeitung verändert diese Datei"
            );
        }
    }
    /// Eine neue Fassung desselben Stücks geht an der klingenden Stelle weiter (bis auf eine Schwingung), ohne Sprung, auch
    /// wenn die nächste mitten in die Überblendung fällt. Dieselbe Fassung noch einmal ändert nichts.
    #[test]
    fn eine_folgende_fassung_setzt_an_der_klingenden_stelle_ein() {
        let rate = 48_000u32;
        let ton = |hz: f32, pegel: f32| -> Vec<f32> {
            (0..rate as usize)
                .flat_map(|n| {
                    let x = (n as f32 / rate as f32 * hz * std::f32::consts::TAU).sin() * pegel;
                    [x, x]
                })
                .collect()
        };
        let (a, b) = (ton(110.0, 0.3), ton(147.0, 0.4));
        let spieler = |pcm: &[f32]| DateivorschauSpieler::neu(track(pcm.to_vec(), rate), rate);
        let folgend = |pcm: &[f32]| Some(Box::new(spieler(pcm).unwrap().folgend()));
        let mut mixer = Mixer::neu(rate as f32);
        let mut aus = Mitschnitt::default();
        // Steht nichts, beginnt sie vorn.
        let _ = mixer.befehl(AudioBefehl::DateivorschauSetzen(folgend(&a)));
        for _ in 0..10 {
            aus.ein_block(&mut mixer, 480);
        }
        let _ = mixer.befehl(AudioBefehl::DateivorschauSetzen(folgend(&a)));
        for _ in 0..10 {
            aus.ein_block(&mut mixer, 480);
        }
        for (n, frame) in aus.main.iter().enumerate() {
            assert!((frame.0 - a[2 * n]).abs() < 1e-6, "Frame {n}");
        }
        // Zwei Drehs kurz nacheinander: Der zweite fällt in die Naht des ersten.
        let mut drehe = |pcm: &[f32], bloecke: usize| {
            let neu = folgend(pcm);
            let status = neu.as_ref().unwrap().status();
            let _ = mixer.befehl(AudioBefehl::DateivorschauSetzen(neu));
            for _ in 0..bloecke {
                aus.ein_block(&mut mixer, 480);
            }
            // So weit steht der Spieler neben der Zeit.
            status.position() as i64 - aus.main.len() as i64
        };
        let schwingung = 48_000 * 6 / 1000;
        let versaetze = [drehe(&b, 1), drehe(&a, 1), drehe(&b, 10)];
        let mut vorher = 0;
        for v in versaetze {
            assert!((v - vorher).abs() <= schwingung, "{versaetze:?}");
            vorher = v;
        }
        let sprung = |x: &[(f32, f32)]| {
            x.windows(2)
                .map(|w| (w[1].0 - w[0].0).abs())
                .fold(0.0f32, f32::max)
        };
        // Der steilste eigene Schritt von `b` ist 0,4 * tau * 147 / 48000; dazu kommt die Blende.
        let groesster = sprung(&aus.main);
        assert!(groesster < 0.4 * std::f32::consts::TAU * 147.0 / 48_000.0 + 0.002);
        let ab = 9_600 + 960 + 960;
        for (n, frame) in aus.main.iter().enumerate().skip(ab) {
            let dort = (n as i64 + vorher) as usize;
            assert!((frame.0 - b[2 * dort]).abs() < 1e-6, "Frame {n}");
        }
        // Ohne das Kennzeichen beginnt die nächste vorn, und eine andere Länge setzt nichts fort.
        let alt = spieler(&a).unwrap();
        assert!(!spieler(&b).unwrap().uebernimm(&alt));
        assert!(!spieler(&b[..9_600]).unwrap().folgend().uebernimm(&alt));
        assert!(spieler(&b).unwrap().folgend().uebernimm(&alt));
    }
    /// Reinhören im Studio klingt so leise wie das Studio: Nachts bei −30 dB wäre die fertige Datei sonst 30 dB
    /// lauter als alles davor. Kontrolle: Von anderswo bleibt sie, wie sie ist.
    #[test]
    fn aus_dem_studio_vorgehoert_gilt_der_hoerpegel() {
        use crate::commands::{SeqBefehl, Seqadresse};
        let quelle: Vec<f32> = (0..24_000)
            .flat_map(|n| {
                let x = (n as f32 * 0.1).sin() * 0.4;
                [x, -x]
            })
            .collect();
        let spitze = |studio: bool| {
            let mut mixer = Mixer::neu(48_000.0);
            let _ = mixer.befehl(SeqBefehl::GainDb(-30.0).an(Seqadresse::Global));
            let mut aus = [0.0f32; 960];
            for _ in 0..40 {
                mixer.rendere(&mut aus, 2);
            }
            let spieler = DateivorschauSpieler::neu(track(quelle.clone(), 48_000), 48_000).unwrap();
            let spieler = if studio { spieler.im_studio() } else { spieler };
            let _ = mixer.befehl(AudioBefehl::DateivorschauSetzen(Some(Box::new(spieler))));
            let mut spitze = 0.0f32;
            for _ in 0..40 {
                mixer.rendere(&mut aus, 2);
                spitze = aus.iter().fold(spitze, |m, x| m.max(x.abs()));
            }
            spitze
        };
        assert!((spitze(false) - 0.4).abs() < 1e-3);
        let abstand = 20.0 * (spitze(true) / 0.4).log10();
        assert!((abstand + 30.0).abs() < 0.1, "{abstand} dB");
    }
    /// Was klingt, schlägt aus: Eine Hörprobe aus dem Studio steht im Pegel des Studios, so laut wie gebaut, auch bei −30 dB
    /// und mit „Satt“. Kontrolle: Was von anderswo kommt, gehört nicht dazu.
    #[test]
    fn eine_hoerprobe_aus_dem_studio_steht_in_seinem_pegel() {
        use crate::audio::telemetrie::SeqPegelTelemetrie;
        use crate::commands::{SEQ_ADRESSEN, SeqBefehl, Seqadresse};
        let quelle: Vec<f32> = (0..24_000)
            .flat_map(|n| {
                let x = (n as f32 * 0.01).sin() * 0.4;
                [x, -x]
            })
            .collect();
        let pegel = |studio: bool| {
            let mut mixer = Mixer::neu(48_000.0);
            let _ = mixer.befehl(SeqBefehl::GainDb(-30.0).an(Seqadresse::Global));
            let _ = mixer.befehl(AudioBefehl::Satt(true));
            let spieler = DateivorschauSpieler::neu(track(quelle.clone(), 48_000), 48_000).unwrap();
            let spieler = if studio { spieler.im_studio() } else { spieler };
            let _ = mixer.befehl(AudioBefehl::DateivorschauSetzen(Some(Box::new(spieler))));
            let ziele: [SeqPegelTelemetrie; SEQ_ADRESSEN] =
                std::array::from_fn(|_| SeqPegelTelemetrie::default());
            // Wie im Betrieb: Erst eine Frage lässt den Callback messen, danach meldet er je Block.
            let _ = ziele[0].abfragen();
            let mut aus = [0.0f32; 960];
            for _ in 0..20 {
                mixer.rendere(&mut aus, 2);
                mixer.melde_seq_pegel(&ziele, 0.9);
            }
            let [_, _, _, summe, ..] = ziele[0].abfragen().1;
            summe
        };
        let gezeigt = pegel(true);
        assert!((gezeigt - 0.4).abs() < 1e-3, "{gezeigt} statt 0,4");
        assert_eq!(pegel(false), 0.0);
    }
    #[test]
    fn stop_gibt_live_frei_besitz_geht_nur_ueber_abfall() {
        let mut mixer = Mixer::neu(48_000.0);
        let quelle = track(vec![0.125, -0.25, 0.5, 0.25], 48_000);
        let spieler = DateivorschauSpieler::neu(Arc::clone(&quelle), 48_000).unwrap();
        let status = spieler.status();
        assert!(
            !status.angewendet(),
            "Annahme ist noch keine Callbackanwendung"
        );
        let _ = mixer.befehl(AudioBefehl::DateivorschauSetzen(Some(Box::new(spieler))));
        let _ = mixer.befehl(AudioBefehl::TestTon(true));
        let mut aus = [0.0; 960];
        mixer.rendere(&mut aus, 2);
        assert!(status.fertig());
        assert!(status.angewendet());
        assert_eq!(status.lies().unwrap().position, status.frames);
        // Das Ende ist erreicht, die Blende läuft aber noch. Erst hinter der Blende gibt die Vorschau den Ausgang frei.
        assert!(status.ausgabe_aktiv());
        assert!(mixer.befehl(AudioBefehl::DateivorschauStop).is_none());
        mixer.rendere(&mut aus, 2);
        assert!(!status.ausgabe_aktiv());
        assert!(aus.iter().any(|x| x.abs() > 1e-4));
        let alt = mixer.befehl(AudioBefehl::DateivorschauSetzen(None));
        assert!(matches!(&alt, Some(Abfall::Dateivorschau(_))));
        assert_eq!(Arc::strong_count(&quelle), 2);
        drop(alt);
        assert_eq!(Arc::strong_count(&quelle), 1);
    }
    #[test]
    fn geraetewechsel_darf_altes_pcm_nicht_mit_doppelter_rate_spielen() {
        let quelle = track(vec![0.25; 960], 48_000);
        assert!(DateivorschauSpieler::neu(Arc::clone(&quelle), 96_000).is_err());
        let alt = DateivorschauSpieler::neu(quelle, 48_000).unwrap();
        let mut mixer = Mixer::neu(96_000.0);
        let zurueck = mixer.befehl(AudioBefehl::DateivorschauSetzen(Some(Box::new(alt))));
        assert!(matches!(zurueck, Some(Abfall::Dateivorschau(_))));
        let mut aus = [1.0; 960];
        mixer.rendere(&mut aus, 2);
        assert!(aus.iter().all(|x| *x == 0.0));
    }

    #[test]
    fn gepruefter_pcm_wert_lehnt_nan_metadatenfehler_und_abbruch_ab() {
        let pcm = TrackPuffer::aus_samples(vec![0.0, f32::NAN].into_boxed_slice(), 2, 48_000, 1);
        assert!(GeprueftesVorhoerPcm::pruefe(pcm, 48_000, &mut || false).is_err());
        let pcm = TrackPuffer::aus_samples(vec![0.0; 2].into_boxed_slice(), 1, 48_000, 2);
        assert!(GeprueftesVorhoerPcm::pruefe(pcm, 48_000, &mut || false).is_err());
        let pcm = TrackPuffer::aus_samples(vec![0.0; 8192].into_boxed_slice(), 2, 48_000, 4096);
        assert!(
            GeprueftesVorhoerPcm::pruefe(pcm, 48_000, &mut || true)
                .unwrap_err()
                .contains("abgebrochen")
        );
        let pcm = TrackPuffer::aus_samples(vec![0.125; 64].into_boxed_slice(), 2, 48_000, 32);
        assert_eq!(
            GeprueftesVorhoerPcm::pruefe(pcm, 48_000, &mut || false)
                .unwrap()
                .bytes(),
            256
        );
    }

    // Gemessen wird gegen einen Referenzmixer, der dieselbe Vorgeschichte hat und nie eine Vorschau bekommt: Was das
    // Live-Programm allein von Frame zu Frame tut, darf die Vorschau nicht überbieten.

    fn block_frames(rate: u32) -> usize {
        (rate / 100) as usize
    }

    /// Was an Main, Cue und Booth ankam, Frame für Frame.
    #[derive(Default)]
    struct Mitschnitt {
        main: Vec<(f32, f32)>,
        cue: Vec<(f32, f32)>,
        booth: Vec<(f32, f32)>,
    }
    impl Mitschnitt {
        /// Ein Block zu `frames` Frames, so wie der Callback ihn rendert.
        fn ein_block(&mut self, mixer: &mut Mixer, frames: usize) {
            let mut main = vec![0.0f32; 2 * frames];
            let mut cue = vec![0.0f32; 2 * frames];
            let mut booth = vec![0.0f32; 2 * frames];
            mixer.rendere_mit_bussen_ereignissen(
                &mut main,
                2,
                Some(&mut cue),
                Some(&mut booth),
                None,
            );
            for (quelle, ziel) in [
                (&main, &mut self.main),
                (&cue, &mut self.cue),
                (&booth, &mut self.booth),
            ] {
                ziel.extend(quelle.as_chunks::<2>().0.iter().map(|p| (p[0], p[1])));
            }
        }

        fn bloecke(&mut self, mixer: &mut Mixer, rate: u32, anzahl: usize) {
            for _ in 0..anzahl {
                self.ein_block(mixer, block_frames(rate));
            }
        }

        /// `anzahl` Frames in Blöcken zu je `block` Frames; `anzahl` muss aus ganzen Blöcken bestehen.
        fn frames(&mut self, mixer: &mut Mixer, block: usize, anzahl: usize) {
            assert_eq!(
                anzahl % block,
                0,
                "{anzahl} Frames sind keine ganzen Blöcke zu {block}"
            );
            for _ in 0..anzahl / block {
                self.ein_block(mixer, block);
            }
        }
    }

    /// Ein Mixer mit laufendem Live-Programm (Testton) und offenen Cue- und Booth-Wegen, eingeschwungen.
    ///
    /// Cue/Master steht auf 1 (der Kopfhörer hört das Programm), beide Pegel auf 1,0: Dann sind die drei Ausgänge
    /// dasselbe Signal, und ein Sprung zeigt sich an allen dreien gleich.
    fn mixer_mit_live(rate: u32) -> Mixer {
        let mut mixer = Mixer::neu(rate as f32);
        mixer.cue_einschalten();
        mixer.booth_einschalten();
        for befehl in [
            AudioBefehl::CueMix(1.0),
            AudioBefehl::CuePegel(1.0),
            AudioBefehl::BoothPegel(1.0),
            AudioBefehl::TestTon(true),
        ] {
            let _ = mixer.befehl(befehl);
        }
        // 600 ms: die Hülle des Testtons (8 ms) und alle Pegelrampen (bis 20 ms) sind exakt eingerastet.
        Mitschnitt::default().bloecke(&mut mixer, rate, 60);
        mixer
    }

    fn konstante_datei(wert: f32, frames: usize, rate: u32) -> Box<DateivorschauSpieler> {
        Box::new(DateivorschauSpieler::neu(track(vec![wert; frames * 2], rate), rate).unwrap())
    }

    fn groesster_schritt(x: &[(f32, f32)]) -> f32 {
        x.windows(2)
            .map(|w| (w[1].0 - w[0].0).abs().max((w[1].1 - w[0].1).abs()))
            .fold(0.0, f32::max)
    }

    /// Der größte Schritt von Frame zu Frame im Fenster ab `stelle`, an Main, Cue und Booth, gegen das Live-Programm
    /// allein. Die Blende selbst darf dazu höchstens ihre eigene Steilheit beitragen: (0,9 − 0,25) · 1,04 % = 0,007
    /// je Frame bei 48 kHz, gerundet auf 0,03 Luft.
    fn pruefe_ohne_sprung(
        was: &str,
        mit: &Mitschnitt,
        ohne: &Mitschnitt,
        stelle: usize,
        breite: usize,
    ) {
        for (name, a, b) in [
            ("Main", &mit.main, &ohne.main),
            ("Cue", &mit.cue, &ohne.cue),
            ("Booth", &mit.booth, &ohne.booth),
        ] {
            let fenster = stelle.saturating_sub(1)..stelle + breite;
            let schritt = groesster_schritt(&a[fenster.clone()]);
            let live = groesster_schritt(&b[fenster]);
            println!("MESSUNG {was} {name}: größter Schritt {schritt:.5}, Live allein {live:.5}");
            assert!(
                schritt <= live + 0.03,
                "{was}: {name} springt um {schritt:.4} (das Live-Programm allein: {live:.4})"
            );
        }
    }

    fn letzter_block(x: &[(f32, f32)], rate: u32) -> &[(f32, f32)] {
        &x[x.len() - block_frames(rate)..]
    }

    #[test]
    fn setzen_unter_laufendem_live_springt_nicht_und_kommt_dann_bitgleich_an() {
        for rate in [44_100, 48_000, 96_000] {
            let (mut mixer, mut referenz) = (mixer_mit_live(rate), mixer_mit_live(rate));
            let (mut mit, mut ohne) = (Mitschnitt::default(), Mitschnitt::default());
            mit.bloecke(&mut mixer, rate, 3);
            ohne.bloecke(&mut referenz, rate, 3);
            let stelle = mit.main.len();
            let spieler = konstante_datei(0.9, rate as usize, rate);
            assert!(
                mixer
                    .befehl(AudioBefehl::DateivorschauSetzen(Some(spieler)))
                    .is_none()
            );
            mit.bloecke(&mut mixer, rate, 6);
            ohne.bloecke(&mut referenz, rate, 6);
            pruefe_ohne_sprung("Setzen", &mit, &ohne, stelle, 2 * block_frames(rate));
            // Eingeschwungen ist es ein Durchreichen, Bit für Bit — an allen drei Ausgängen.
            for (name, x) in [
                ("Main", &mit.main),
                ("Cue", &mit.cue),
                ("Booth", &mit.booth),
            ] {
                assert!(
                    letzter_block(x, rate)
                        .iter()
                        .all(|(l, r)| l.to_bits() == 0.9f32.to_bits()
                            && r.to_bits() == 0.9f32.to_bits()),
                    "{name} bei {rate} Hz: die eingeschwungene Vorschau ist nicht die Datei"
                );
            }
        }
    }

    #[test]
    fn stop_mitten_in_der_datei_springt_nicht_und_gibt_das_live_programm_zurueck() {
        for rate in [44_100, 48_000, 96_000] {
            let (mut mixer, mut referenz) = (mixer_mit_live(rate), mixer_mit_live(rate));
            let (mut mit, mut ohne) = (Mitschnitt::default(), Mitschnitt::default());
            let spieler = konstante_datei(0.9, 2 * rate as usize, rate);
            let status = spieler.status();
            let _ = mixer.befehl(AudioBefehl::DateivorschauSetzen(Some(spieler)));
            mit.bloecke(&mut mixer, rate, 8);
            ohne.bloecke(&mut referenz, rate, 8);
            let stelle = mit.main.len();
            // Der Server schickt den priorisierten Halt und gleich danach das Entfernen; beide treffen im selben
            // Block ein — der Spieler ist weg, bevor er einen Frame mehr gespielt hat.
            assert!(mixer.befehl(AudioBefehl::DateivorschauStop).is_none());
            let alt = mixer.befehl(AudioBefehl::DateivorschauSetzen(None));
            assert!(matches!(alt, Some(Abfall::Dateivorschau(_))));
            mit.bloecke(&mut mixer, rate, 6);
            ohne.bloecke(&mut referenz, rate, 6);
            pruefe_ohne_sprung("Stop", &mit, &ohne, stelle, 2 * block_frames(rate));
            // Danach ist das Live-Programm wieder da, Bit für Bit.
            for (name, a, b) in [
                ("Main", &mit.main, &ohne.main),
                ("Cue", &mit.cue, &ohne.cue),
                ("Booth", &mit.booth, &ohne.booth),
            ] {
                let (a, b) = (letzter_block(a, rate), letzter_block(b, rate));
                assert!(
                    a.iter()
                        .zip(b)
                        .all(|(x, y)| x.0.to_bits() == y.0.to_bits()
                            && x.1.to_bits() == y.1.to_bits()),
                    "{name} bei {rate} Hz: nach dem Stop ist nicht wieder das Live-Programm da"
                );
            }
            assert!(!status.lies().unwrap().ausgabe_aktiv);
        }
    }

    #[test]
    fn stop_meldet_den_liveweg_erst_frei_wenn_die_blende_unten_ist() {
        let rate = 48_000;
        let mut mixer = mixer_mit_live(rate);
        let spieler = konstante_datei(0.9, rate as usize, rate);
        let status = spieler.status();
        let _ = mixer.befehl(AudioBefehl::DateivorschauSetzen(Some(spieler)));
        let mut mit = Mitschnitt::default();
        mit.bloecke(&mut mixer, rate, 6);
        assert!(status.lies().unwrap().ausgabe_aktiv);
        // Nur der Halt, ohne Entfernen.
        let _ = mixer.befehl(AudioBefehl::DateivorschauStop);
        mit.bloecke(&mut mixer, rate, 1);
        assert!(
            status.lies().unwrap().ausgabe_aktiv,
            "nach 10 ms läuft die Blende noch (18,4 ms bis zum Einrasten): Der Liveweg ist noch nicht frei"
        );
        mit.bloecke(&mut mixer, rate, 2);
        assert!(
            !status.lies().unwrap().ausgabe_aktiv,
            "nach 30 ms ist die Blende unten und der Liveweg frei"
        );
    }

    #[test]
    fn dateiende_springt_nicht_gibt_das_live_programm_frei_und_meldet_es_erst_danach() {
        for rate in [44_100, 48_000, 96_000] {
            let (mut mixer, mut referenz) = (mixer_mit_live(rate), mixer_mit_live(rate));
            let (mut mit, mut ohne) = (Mitschnitt::default(), Mitschnitt::default());
            // Endet mitten im zehnten Block und ohne Hülle: Der letzte Frame ist 0,9.
            let frames = 9 * block_frames(rate) + 123;
            let spieler = konstante_datei(0.9, frames, rate);
            let status = spieler.status();
            let anfang = mit.main.len();
            let _ = mixer.befehl(AudioBefehl::DateivorschauSetzen(Some(spieler)));
            mit.bloecke(&mut mixer, rate, 5);
            ohne.bloecke(&mut referenz, rate, 5);
            assert!(status.lies().unwrap().ausgabe_aktiv, "mitten in der Datei");
            mit.bloecke(&mut mixer, rate, 9);
            ohne.bloecke(&mut referenz, rate, 9);
            pruefe_ohne_sprung(
                "Dateiende",
                &mit,
                &ohne,
                anfang + frames,
                2 * block_frames(rate),
            );
            for (name, a, b) in [
                ("Main", &mit.main, &ohne.main),
                ("Cue", &mit.cue, &ohne.cue),
                ("Booth", &mit.booth, &ohne.booth),
            ] {
                let (a, b) = (letzter_block(a, rate), letzter_block(b, rate));
                assert!(
                    a.iter()
                        .zip(b)
                        .all(|(x, y)| x.0.to_bits() == y.0.to_bits()
                            && x.1.to_bits() == y.1.to_bits()),
                    "{name} bei {rate} Hz: hinter dem Dateiende ist nicht wieder das Live-Programm da"
                );
            }
            let s = status.lies().unwrap();
            assert!(s.fertig && s.position == frames as u64);
            assert!(
                !s.ausgabe_aktiv,
                "hinter der Blende gibt die Vorschau den Ausgang frei"
            );
        }
    }

    #[test]
    fn eine_uebersteuerte_datei_wird_an_main_cue_und_booth_geklemmt() {
        let rate = 48_000;
        // Zwei Frames weit über ±1, zwei darunter — die darunter müssen unberührt bleiben.
        let roh = [(2.5f32, -2.5f32), (-3.0, 3.0), (0.3, 0.4), (-0.7, 0.7)];
        let pcm: Vec<f32> = (0..4_800)
            .flat_map(|n| {
                let (l, r) = roh[n % 4];
                [l, r]
            })
            .collect();
        let mut mixer = Mixer::neu(rate as f32);
        mixer.cue_einschalten();
        mixer.booth_einschalten();
        let _ = mixer.befehl(AudioBefehl::CuePegel(1.0));
        let _ = mixer.befehl(AudioBefehl::BoothPegel(1.0));
        Mitschnitt::default().bloecke(&mut mixer, rate, 60);
        let spieler = Box::new(DateivorschauSpieler::neu(track(pcm, rate), rate).unwrap());
        let _ = mixer.befehl(AudioBefehl::DateivorschauSetzen(Some(spieler)));
        let mut mit = Mitschnitt::default();
        mit.bloecke(&mut mixer, rate, 10);
        // Ab 20 ms: Hier wird die Klemme gemessen, nicht die Blende am Anfang (die hat ihren eigenen Test).
        let ein = 2 * block_frames(rate);
        for (name, x) in [
            ("Main", &mit.main),
            ("Cue", &mit.cue),
            ("Booth", &mit.booth),
        ] {
            for (n, &(l, r)) in x.iter().enumerate().take(4_800).skip(ein) {
                let (el, er) = roh[n % 4];
                assert!(
                    l.to_bits() == super::super::dsp::klemme(el).to_bits()
                        && r.to_bits() == super::super::dsp::klemme(er).to_bits(),
                    "{name}, Frame {n}: ({l}, {r}) statt der geklemmten Datei (Datei: {el}, {er})"
                );
            }
        }
    }

    #[test]
    fn die_klemme_sitzt_hinter_dem_kopfhoererpegel() {
        let rate = 48_000;
        let mut mixer = Mixer::neu(rate as f32);
        mixer.cue_einschalten();
        let _ = mixer.befehl(AudioBefehl::CuePegel(4.0));
        Mitschnitt::default().bloecke(&mut mixer, rate, 60);
        let _ = mixer.befehl(AudioBefehl::DateivorschauSetzen(Some(konstante_datei(
            0.5, 4_800, rate,
        ))));
        let mut mit = Mitschnitt::default();
        mit.bloecke(&mut mixer, rate, 5);
        assert!(
            letzter_block(&mit.main, rate)
                .iter()
                .all(|f| *f == (0.5, 0.5)),
            "Main hört die Datei, wie sie ist"
        );
        assert!(
            letzter_block(&mit.cue, rate)
                .iter()
                .all(|f| *f == (1.0, 1.0)),
            "0,5 mal Kopfhörerpegel 4,0 sind 2,0: Cue endet bei 1,0, nicht bei 2,0"
        );
    }

    /// Der größte Schritt von Frame zu Frame im Fenster ab `stelle` — der größte über Main, Cue und Booth.
    fn groesster_schritt_an_allen_dreien(mit: &Mitschnitt, stelle: usize, breite: usize) -> f32 {
        let fenster = stelle.saturating_sub(1)..stelle + breite;
        [&mit.main, &mit.cue, &mit.booth]
            .into_iter()
            .map(|x| groesster_schritt(&x[fenster.clone()]))
            .fold(0.0, f32::max)
    }

    /// Das Ersetzen einer spielenden Vorschau ist der Normalfluss: Die Oberfläche startet die neue, ohne die alte
    /// anzuhalten (`ui/js/dateivorschau-stand.js`). Der Anteil steht dabei schon auf 1, und ohne Wechsel spränge die
    /// Quelle im ersten Frame vom Letztwert der alten auf den ersten der neuen. Die Kontrolle läuft im selben Test mit
    /// ausgeschaltetem Wechsel (`vorschau_wechsel_aus`): A endet bei +0,9, B beginnt bei −0,9, der Schritt wäre 1,8.
    #[test]
    fn ersetzen_einer_spielenden_vorschau_springt_nicht() {
        let rate = 48_000;
        let lauf = |wechsel_an: bool| {
            let mut mixer = mixer_mit_live(rate);
            mixer.vorschau_wechsel_aus = !wechsel_an;
            let a = konstante_datei(0.9, 2 * rate as usize, rate);
            let _ = mixer.befehl(AudioBefehl::DateivorschauSetzen(Some(a)));
            let mut mit = Mitschnitt::default();
            mit.bloecke(&mut mixer, rate, 8);
            let stelle = mit.main.len();
            let b = konstante_datei(-0.9, 2 * rate as usize, rate);
            let alt = mixer.befehl(AudioBefehl::DateivorschauSetzen(Some(b)));
            assert!(matches!(alt, Some(Abfall::Dateivorschau(_))));
            mit.bloecke(&mut mixer, rate, 6);
            let schritt = groesster_schritt_an_allen_dreien(&mit, stelle, 2 * block_frames(rate));
            // Eingeschwungen ist es die neue Datei, Bit für Bit.
            for x in [&mit.main, &mit.cue, &mit.booth] {
                assert!(
                    letzter_block(x, rate)
                        .iter()
                        .all(|(l, r)| l.to_bits() == (-0.9f32).to_bits()
                            && r.to_bits() == (-0.9f32).to_bits()),
                    "wechsel_an={wechsel_an}: Hinter dem Wechsel ist nicht die neue Datei da"
                );
            }
            schritt
        };
        let ohne = lauf(false);
        let mit = lauf(true);
        println!("MESSUNG Ersetzen: größter Schritt ohne Wechsel {ohne:.5}, mit Wechsel {mit:.5}");
        assert!(
            ohne > 1.5,
            "Kontrolle: Ohne Wechsel springt der Ausgang um 1,8, gemessen {ohne:.4}"
        );
        // Der Wechsel selbst: 1,8 mal 1,04 % je Frame = 0,019 bei 48 kHz, gerundet auf 0,05 Luft.
        assert!(mit < 0.05, "Mit Wechsel springt der Ausgang um {mit:.4}");
    }

    /// Wird aus der Ruhe gesetzt und der neue Spieler entfernt, bevor er einen Frame gespielt hat, darf nichts aus einer
    /// früheren Vorschau hörbar werden.
    #[test]
    fn aus_der_ruhe_gesetzt_und_gleich_entfernt_erbt_keinen_alten_haltewert() {
        let rate = 48_000;
        let mut mixer = Mixer::neu(rate as f32);
        // Eine erste Vorschau endet bei 0,9; Dateiende und Blende sind nach acht Blöcken längst vorbei, der Mixer ruht.
        let _ = mixer.befehl(AudioBefehl::DateivorschauSetzen(Some(konstante_datei(
            0.9,
            block_frames(rate),
            rate,
        ))));
        Mitschnitt::default().bloecke(&mut mixer, rate, 8);
        let _ = mixer.befehl(AudioBefehl::DateivorschauSetzen(Some(konstante_datei(
            0.5, 4_800, rate,
        ))));
        let abfall = mixer.befehl(AudioBefehl::DateivorschauSetzen(None));
        assert!(matches!(abfall, Some(Abfall::Dateivorschau(_))));
        let mut danach = Mitschnitt::default();
        danach.bloecke(&mut mixer, rate, 5);
        assert!(
            danach.main.iter().all(|f| *f == (0.0, 0.0)),
            "aus der Stille kam der Rest einer früheren Vorschau: {:?}",
            danach.main.iter().find(|f| **f != (0.0, 0.0))
        );
    }

    #[test]
    fn blenden_und_klemmen_brauchen_keinen_heap_im_callback() {
        use crate::haufenzaehler;
        let rate = 48_000;
        for stop_mitten_drin in [false, true] {
            let mut mixer = mixer_mit_live(rate);
            let spieler = konstante_datei(0.9, 1_920, rate);
            let mut main = [0.0f32; 960];
            let mut cue = [0.0f32; 960];
            let mut booth = [0.0f32; 960];
            haufenzaehler::nullen();
            let mut abfall = mixer.befehl(AudioBefehl::DateivorschauSetzen(Some(spieler)));
            for n in 0..8 {
                if stop_mitten_drin && n == 2 {
                    // Der Server-Weg: Halt und Entfernen zusammen.
                    assert!(mixer.befehl(AudioBefehl::DateivorschauStop).is_none());
                    abfall = mixer.befehl(AudioBefehl::DateivorschauSetzen(None));
                }
                mixer.rendere_mit_bussen_ereignissen(
                    &mut main,
                    2,
                    Some(&mut cue),
                    Some(&mut booth),
                    None,
                );
            }
            let (rufe, frei) = (haufenzaehler::rufe(), haufenzaehler::freigegeben());
            assert_eq!(
                (rufe, frei),
                (0, 0),
                "stop_mitten_drin={stop_mitten_drin}: im Callback wurde alloziert oder freigegeben"
            );
            // Der Abfall fällt erst hier, auf dem Steuerpfad des Tests.
            assert_eq!(
                matches!(abfall, Some(Abfall::Dateivorschau(_))),
                stop_mitten_drin
            );
            drop(abfall);
        }
    }

    // Je Block laufen `alles_ruht()` am Anfang und `melde()` am Ende; die Vorschau selbst soll davon nichts merken.

    const RATE: u32 = 48_000;
    /// Die gemeinsame Blockgrenze von 128, 480 und 1024 Frames: das kgV, 15 360 Frames (320 ms bei 48 kHz). Befehle kommen
    /// nur an ihr, damit jede Blockgröße sie am Blockanfang sieht; der Bezug ist der Lauf mit einem Block je Segment.
    const SEGMENT: usize = 15_360;
    const BLOCKGROESSEN: [usize; 3] = [128, 480, 1024];
    const _: () = assert!(
        SEGMENT.is_multiple_of(128) && SEGMENT.is_multiple_of(480) && SEGMENT.is_multiple_of(1024)
    );

    /// Eine Stereodatei aus zwei Sinustönen. Jedes Sample ist ein eigener Wert: Eine verrutschte Position oder ein
    /// vertauschter Block fiele an der ersten Stelle auf — bei einer Konstanten nie.
    fn sinus_pcm(frames: usize, hz_l: f64, hz_r: f64, amp: f64, phase: f64) -> Vec<f32> {
        (0..frames)
            .flat_map(|n| {
                let t = n as f64 / f64::from(RATE);
                [
                    (amp * (std::f64::consts::TAU * hz_l * t + phase).sin()) as f32,
                    (amp * (std::f64::consts::TAU * hz_r * t + phase).sin()) as f32,
                ]
            })
            .collect()
    }

    fn spieler_aus(pcm: Vec<f32>) -> Box<DateivorschauSpieler> {
        Box::new(DateivorschauSpieler::neu(track(pcm, RATE), RATE).unwrap())
    }

    fn sinus_datei(
        frames: usize,
        hz_l: f64,
        hz_r: f64,
        amp: f64,
        phase: f64,
    ) -> Box<DateivorschauSpieler> {
        spieler_aus(sinus_pcm(frames, hz_l, hz_r, amp, phase))
    }

    /// Wie `mixer_mit_live`, nur ohne Testton: Der Mixer ruht, bis eine Vorschau gesetzt wird.
    fn mixer_ohne_live() -> Mixer {
        let mut mixer = Mixer::neu(RATE as f32);
        mixer.cue_einschalten();
        mixer.booth_einschalten();
        for befehl in [
            AudioBefehl::CueMix(1.0),
            AudioBefehl::CuePegel(1.0),
            AudioBefehl::BoothPegel(1.0),
        ] {
            let _ = mixer.befehl(befehl);
        }
        Mitschnitt::default().bloecke(&mut mixer, RATE, 60);
        mixer
    }

    fn stand_tupel(s: &DateivorschauStand) -> (u64, bool, bool, bool) {
        (s.position, s.fertig, s.ausgabe_aktiv, s.angewendet)
    }

    /// Der erste Unterschied zwischen zwei Mitschnitten, Bit für Bit. `None`, wenn alles gleich ist.
    fn erster_unterschied(a: &Mitschnitt, b: &Mitschnitt) -> Option<String> {
        for (name, x, y) in [
            ("Main", &a.main, &b.main),
            ("Cue", &a.cue, &b.cue),
            ("Booth", &a.booth, &b.booth),
        ] {
            if x.len() != y.len() {
                return Some(format!("{name}: {} gegen {} Frames", x.len(), y.len()));
            }
            let (mut anzahl, mut erstes, mut groesster) = (0usize, None, 0.0f32);
            for (i, (p, q)) in x.iter().zip(y).enumerate() {
                if p.0.to_bits() != q.0.to_bits() || p.1.to_bits() != q.1.to_bits() {
                    anzahl += 1;
                    erstes.get_or_insert(i);
                    groesster = groesster.max((p.0 - q.0).abs()).max((p.1 - q.1).abs());
                }
            }
            if let Some(i) = erstes {
                return Some(format!(
                    "{name}: {anzahl} Frames anders, der erste bei Frame {i}, größter Unterschied {groesster:e}"
                ));
            }
        }
        None
    }

    /// Ein Lauf eines Szenarios: der Mitschnitt, der Bericht der Vorschau nach jedem Segment, und — wo das Szenario es misst —
    /// das Blockende (absoluter Frame), an dem der Bericht zum ersten Mal „Ausgang frei“ sagt.
    struct Lauf {
        mit: Mitschnitt,
        staende: Vec<DateivorschauStand>,
        frei_bei: Option<usize>,
    }

    /// Setzen, Ersetzen, Halt und Entfernen an drei Segmentgrenzen, mit Live-Programm. `versatz` verschiebt alle drei um so
    /// viele Frames nach hinten (die Gesamtlänge bleibt): nur für die Kontrolle des Vergleichs.
    fn lauf_setzen_ersetzen_stop(block: usize, versatz: usize) -> Lauf {
        let mut mixer = mixer_mit_live(RATE);
        let a = sinus_datei(40_000, 700.0, 910.0, 0.6, 0.0);
        let b = sinus_datei(40_000, 1_300.0, 1_100.0, 0.5, 0.7);
        let (status_a, status_b) = (a.status(), b.status());
        let (mut mit, mut staende) = (Mitschnitt::default(), Vec::new());
        mit.frames(&mut mixer, block, SEGMENT + versatz);
        let _ = mixer.befehl(AudioBefehl::DateivorschauSetzen(Some(a)));
        mit.frames(&mut mixer, block, SEGMENT);
        staende.push(status_a.lies().unwrap());
        let alt = mixer.befehl(AudioBefehl::DateivorschauSetzen(Some(b)));
        assert!(matches!(alt, Some(Abfall::Dateivorschau(_))));
        mit.frames(&mut mixer, block, SEGMENT);
        staende.push(status_a.lies().unwrap());
        staende.push(status_b.lies().unwrap());
        // Der Server schickt den Halt und gleich danach das Entfernen.
        assert!(mixer.befehl(AudioBefehl::DateivorschauStop).is_none());
        let alt = mixer.befehl(AudioBefehl::DateivorschauSetzen(None));
        assert!(matches!(alt, Some(Abfall::Dateivorschau(_))));
        mit.frames(&mut mixer, block, SEGMENT - versatz);
        staende.push(status_b.lies().unwrap());
        Lauf {
            mit,
            staende,
            frei_bei: None,
        }
    }

    /// Die Anzahl der Glättungsschritte, bis der Anteil von 1 exakt auf 0 steht (ein Schritt je Frame, wie in der
    /// Mischschleife). Dieselbe Rechnung für den Wechsel wäre 0 → 1; hier gebraucht wird die Abwärtsfahrt.
    fn schritte_bis_null() -> usize {
        let mut g = Glaetter::neu(RATE as f32, 2.0, 1.0);
        g.setze_ziel(0.0);
        let mut n = 0;
        loop {
            n += 1;
            if g.naechstes() <= 0.0 {
                return n;
            }
        }
    }

    /// Das Blockende (absoluter Frame), an dem der Bericht „frei“ sagen darf, wenn der Anteil im Frame `ab` zu fallen
    /// beginnt: Im Frame `ab + n − 1` rastet er ein und die Mischschleife ruft `stop()`, gemeldet wird am Blockende.
    fn erwartetes_frei(ab: usize, block: usize) -> usize {
        ((ab + schritte_bis_null() - 1) / block + 1) * block
    }

    /// Alle Blöcke ab hier einzeln rendern und nach jedem den Bericht lesen; hält fest, wann er zum ersten Mal „frei“ sagt.
    fn frames_mit_bericht(
        mit: &mut Mitschnitt,
        mixer: &mut Mixer,
        block: usize,
        anzahl: usize,
        status: &DateivorschauStatus,
        frei_bei: &mut Option<usize>,
    ) {
        for _ in 0..anzahl / block {
            mit.frames(mixer, block, block);
            if frei_bei.is_none() && !status.lies().unwrap().ausgabe_aktiv {
                *frei_bei = Some(mit.main.len());
            }
        }
    }

    /// Eine Datei von 11 111 Frames (nicht Vielfaches einer Blockgröße), die mitten in Segment 1 endet.
    const DATEI_ENDE_LAENGE: usize = 11_111;

    fn lauf_dateiende(block: usize) -> Lauf {
        let mut mixer = mixer_mit_live(RATE);
        let a = sinus_datei(DATEI_ENDE_LAENGE, 700.0, 910.0, 0.6, 0.0);
        let status = a.status();
        let (mut mit, mut staende, mut frei_bei) = (Mitschnitt::default(), Vec::new(), None);
        mit.frames(&mut mixer, block, SEGMENT);
        let _ = mixer.befehl(AudioBefehl::DateivorschauSetzen(Some(a)));
        for _ in 0..3 {
            frames_mit_bericht(&mut mit, &mut mixer, block, SEGMENT, &status, &mut frei_bei);
            staende.push(status.lies().unwrap());
        }
        Lauf {
            mit,
            staende,
            frei_bei,
        }
    }

    fn lauf_halt_ohne_entfernen(block: usize) -> Lauf {
        let mut mixer = mixer_mit_live(RATE);
        let a = sinus_datei(40_000, 700.0, 910.0, 0.6, 0.0);
        let status = a.status();
        let (mut mit, mut staende, mut frei_bei) = (Mitschnitt::default(), Vec::new(), None);
        mit.frames(&mut mixer, block, SEGMENT);
        let _ = mixer.befehl(AudioBefehl::DateivorschauSetzen(Some(a)));
        mit.frames(&mut mixer, block, SEGMENT);
        staende.push(status.lies().unwrap());
        assert!(mixer.befehl(AudioBefehl::DateivorschauStop).is_none());
        frames_mit_bericht(&mut mit, &mut mixer, block, SEGMENT, &status, &mut frei_bei);
        staende.push(status.lies().unwrap());
        let alt = mixer.befehl(AudioBefehl::DateivorschauSetzen(None));
        assert!(matches!(alt, Some(Abfall::Dateivorschau(_))));
        mit.frames(&mut mixer, block, SEGMENT);
        staende.push(status.lies().unwrap());
        Lauf {
            mit,
            staende,
            frei_bei,
        }
    }

    /// Ohne Live-Programm: Der Mixer ruht, die Vorschau steht beim Setzen sofort voll, und hinter Datei und Blende ruht
    /// er wieder — `alles_ruht()` entscheidet je Blockanfang, ob überhaupt gerechnet wird. Dazu der Randfall „gesetzt und
    /// im selben Block entfernt“ (Haltewert-Reset) und ein Halt mit Entfernen mitten in einer Datei.
    fn lauf_aus_der_ruhe(block: usize) -> Lauf {
        let mut mixer = mixer_ohne_live();
        let a = sinus_datei(DATEI_ENDE_LAENGE, 700.0, 910.0, 0.6, 0.0);
        let b = sinus_datei(9_999, 1_300.0, 1_100.0, 0.5, 0.7);
        let c = sinus_datei(40_000, 500.0, 610.0, 0.4, 1.1);
        let (status_a, status_c) = (a.status(), c.status());
        let (mut mit, mut staende) = (Mitschnitt::default(), Vec::new());
        mit.frames(&mut mixer, block, SEGMENT);
        let _ = mixer.befehl(AudioBefehl::DateivorschauSetzen(Some(a)));
        mit.frames(&mut mixer, block, SEGMENT);
        staende.push(status_a.lies().unwrap());
        let _ = mixer.befehl(AudioBefehl::DateivorschauSetzen(Some(b)));
        let alt = mixer.befehl(AudioBefehl::DateivorschauSetzen(None));
        assert!(matches!(alt, Some(Abfall::Dateivorschau(_))));
        mit.frames(&mut mixer, block, SEGMENT);
        let _ = mixer.befehl(AudioBefehl::DateivorschauSetzen(Some(c)));
        mit.frames(&mut mixer, block, SEGMENT);
        staende.push(status_c.lies().unwrap());
        assert!(mixer.befehl(AudioBefehl::DateivorschauStop).is_none());
        let alt = mixer.befehl(AudioBefehl::DateivorschauSetzen(None));
        assert!(matches!(alt, Some(Abfall::Dateivorschau(_))));
        mit.frames(&mut mixer, block, SEGMENT);
        staende.push(status_c.lies().unwrap());
        Lauf {
            mit,
            staende,
            frei_bei: None,
        }
    }

    /// Der Vergleich „blockweise klingt wie am Stück“ für ein Szenario: Main, Cue und Booth Bit für Bit, dazu der Bericht
    /// nach jedem Segment, gegen den Lauf mit einem Block je Segment. Und, wo das Szenario es misst, der Zeitpunkt von
    /// „frei“: Er ist blockabhängig, und zwar genau so: das erste Blockende hinter dem Frame, in dem der Anteil
    /// einrastet.
    fn pruefe_blockgroessen(name: &str, lauf: impl Fn(usize) -> Lauf, frei_ab: Option<usize>) {
        let bezug = lauf(SEGMENT);
        if let Some(ab) = frei_ab {
            assert_eq!(
                bezug.frei_bei,
                Some(erwartetes_frei(ab, SEGMENT)),
                "{name}: Bezug (ein Block je Segment)"
            );
        }
        for block in BLOCKGROESSEN {
            let geblockt = lauf(block);
            if let Some(unterschied) = erster_unterschied(&bezug.mit, &geblockt.mit) {
                panic!(
                    "{name}, Blockgröße {block} gegen einen Block je Segment ({SEGMENT}): {unterschied}"
                );
            }
            assert_eq!(bezug.staende.len(), geblockt.staende.len());
            for (i, (x, y)) in bezug.staende.iter().zip(&geblockt.staende).enumerate() {
                assert_eq!(
                    stand_tupel(x),
                    stand_tupel(y),
                    "{name}, Blockgröße {block}: Bericht (Position, fertig, aktiv, angewendet) nach Segment {i}"
                );
            }
            if let Some(ab) = frei_ab {
                assert_eq!(
                    geblockt.frei_bei,
                    Some(erwartetes_frei(ab, block)),
                    "{name}, Blockgröße {block}: Ausgang wird zu früh oder zu spät frei gemeldet"
                );
            }
            println!(
                "MESSUNG {name}, Blockgröße {block}: Main, Cue und Booth Bit für Bit gleich dem Bezug ({} Frames je Ausgang), \
                 Bericht nach {} Segmenten gleich, „frei“ bei Frame {:?} (Bezug {:?})",
                bezug.mit.main.len(),
                bezug.staende.len(),
                geblockt.frei_bei,
                bezug.frei_bei
            );
        }
    }

    #[test]
    fn setzen_ersetzen_und_stop_klingen_blockweise_wie_am_stueck() {
        pruefe_blockgroessen(
            "Setzen, Ersetzen, Stop",
            |b| lauf_setzen_ersetzen_stop(b, 0),
            None,
        );
    }

    #[test]
    fn dateiende_klingt_blockweise_wie_am_stueck_und_wird_am_blockende_frei_gemeldet() {
        pruefe_blockgroessen(
            "Dateiende",
            lauf_dateiende,
            Some(SEGMENT + DATEI_ENDE_LAENGE),
        );
    }

    #[test]
    fn halt_ohne_entfernen_klingt_blockweise_wie_am_stueck_und_wird_am_blockende_frei_gemeldet() {
        pruefe_blockgroessen(
            "Halt ohne Entfernen",
            lauf_halt_ohne_entfernen,
            Some(2 * SEGMENT),
        );
    }

    #[test]
    fn aus_der_ruhe_klingt_blockweise_wie_am_stueck() {
        pruefe_blockgroessen("Aus der Ruhe", lauf_aus_der_ruhe, None);
    }

    /// Die Kontrolle des Vergleichs: Ein um 128 Frames verspäteter Befehl muss auffallen.
    #[test]
    fn der_blockvergleich_sieht_einen_um_einen_block_verspaeteten_befehl() {
        let bezug = lauf_setzen_ersetzen_stop(SEGMENT, 0);
        let verspaetet = lauf_setzen_ersetzen_stop(128, 128);
        let unterschied = erster_unterschied(&bezug.mit, &verspaetet.mit)
            .expect("Kontrolle: 128 Frames Verspätung müssen im Bitvergleich auffallen");
        println!("MESSUNG Kontrolle des Blockvergleichs: {unterschied}");
    }

    // Halt, Entfernen und Ersetzen blenden den gehaltenen letzten Frame aus statt die Welle weiterlaufen zu lassen. Das
    // ist stetig (kein Klick), aber ein Exponentialpuls ist ein Gleichanteil: Seine Ecke liegt bei 1/(2π·2 ms) ≈ 80 Hz, rund
    // 57 % seiner Energie liegen unter 100 Hz.

    /// Energie unter `grenze_hz` und Gesamtenergie eines Signals: direkte DFT, mit Nullen auf 16 384 Punkte aufgefüllt
    /// (Δf = 2,93 Hz bei 48 kHz), zweiseitig nach Parseval (Σx² = 1/N · Σ|X|²). Genau genug für ein Fenster von einigen
    /// tausend Frames, und ohne Abhängigkeit.
    fn tiefton_energie(x: &[f64], grenze_hz: f64) -> (f64, f64) {
        let n = 16_384usize;
        assert!(x.len() <= n);
        let kmax = (grenze_hz * n as f64 / f64::from(RATE)).floor() as usize;
        let gesamt: f64 = x.iter().map(|v| v * v).sum();
        let mut tief = 0.0;
        for k in 0..=kmax {
            let w = std::f64::consts::TAU * k as f64 / n as f64;
            let (mut re, mut im) = (0.0, 0.0);
            for (i, v) in x.iter().enumerate() {
                let (s, c) = (w * i as f64).sin_cos();
                re += v * c;
                im -= v * s;
            }
            let betrag2 = re * re + im * im;
            tief += if k == 0 { betrag2 } else { 2.0 * betrag2 };
        }
        (tief / n as f64, gesamt)
    }

    /// Die Folge, die der Anteil- oder Wechsel-Glätter des Mixers nach `setze_ziel` fährt: ein Zug je Frame, τ des
    /// Crossfaders (2 ms), dieselbe Implementierung — bitgleich zur Mischschleife.
    fn glaetter_folge(start: f32, ziel: f32, laenge: usize) -> Vec<f32> {
        let mut g = Glaetter::neu(RATE as f32, 2.0, start);
        g.setze_ziel(ziel);
        (0..laenge).map(|_| g.naechstes()).collect()
    }

    /// Weißes Rauschen aus einem festen Zufallsgenerator (64-Bit-LCG nach Knuth), Betrag unter `amp`.
    fn rausch_pcm(frames: usize, amp: f64, samen: u64) -> Vec<f32> {
        let mut x = samen;
        let mut naechstes = move || {
            x = x
                .wrapping_mul(6_364_136_223_846_793_005)
                .wrapping_add(1_442_695_040_888_963_407);
            ((x >> 11) as f64 / (1u64 << 53) as f64 * 2.0 - 1.0) * amp
        };
        (0..2 * frames).map(|_| naechstes() as f32).collect()
    }

    const FENSTER_ANFANG: usize = 2_400;
    const FENSTER_LAENGE: usize = 8_192;
    const FENSTER_ENDE: usize = FENSTER_ANFANG + FENSTER_LAENGE;

    struct Messung {
        /// Der gehaltene Frame (links).
        halte: f32,
        /// Energie unter 100 Hz der Mixer-Ausgabe im Fenster.
        tief_ausgabe: f64,
        /// Dasselbe für das echte Ausblenden der weiterlaufenden Welle.
        tief_referenz: f64,
        /// Gesamtenergie des gehaltenen Pulses: halte² mal Summe der Anteile².
        puls: f64,
    }

    impl Messung {
        /// Der Beitrag des Haltens gegenüber dem echten Ausblenden, in Einheiten der Pulsenergie. Ein reiner
        /// Exponentialpuls hat (2/π)·atan(2π·100 Hz·2 ms) = 0,573 davon unter 100 Hz.
        fn verhaeltnis(&self) -> f64 {
            (self.tief_ausgabe - self.tief_referenz) / self.puls
        }
    }

    fn links(pcm: &[f32], n: usize) -> f32 {
        pcm[2 * n]
    }

    /// Stop (Halt und Entfernen) im Frame `n_stop` mitten in einer Datei, ohne Live-Programm: Der Mixer ruht, die Vorschau
    /// steht sofort voll, und nach dem Stop gibt er `halte · a` aus — das prüft die Messung selbst, Frame für Frame.
    fn messe_stop(pcm: &[f32], n_stop: usize) -> Messung {
        let mut mixer = Mixer::neu(RATE as f32);
        let _ = mixer.befehl(AudioBefehl::DateivorschauSetzen(Some(spieler_aus(
            pcm.to_vec(),
        ))));
        let mut mit = Mitschnitt::default();
        // Blöcke zu einem Frame: Der Stop trifft frame-genau, jede Phase der Welle ist erreichbar.
        mit.frames(&mut mixer, 1, n_stop);
        assert!(mixer.befehl(AudioBefehl::DateivorschauStop).is_none());
        let alt = mixer.befehl(AudioBefehl::DateivorschauSetzen(None));
        assert!(matches!(alt, Some(Abfall::Dateivorschau(_))));
        mit.frames(&mut mixer, 1, FENSTER_ENDE - n_stop);
        let halte = links(pcm, n_stop - 1);
        let a = glaetter_folge(1.0, 0.0, FENSTER_ENDE - n_stop);
        for n in FENSTER_ANFANG..n_stop {
            assert_eq!(
                mit.main[n].0,
                links(pcm, n),
                "vor dem Stop spielt die Datei"
            );
        }
        for (i, &ai) in a.iter().enumerate() {
            let (ist, soll) = (mit.main[n_stop + i].0, halte * ai);
            assert_eq!(
                ist, soll,
                "Frame {i} nach dem Stop: Ausgabe {ist} gegen die Rechnung halte · a = {soll}"
            );
        }
        let fenster = FENSTER_ANFANG..FENSTER_ENDE;
        let ausgabe: Vec<f64> = fenster.clone().map(|n| f64::from(mit.main[n].0)).collect();
        let referenz: Vec<f64> = fenster
            .map(|n| {
                let datei = f64::from(links(pcm, n));
                if n < n_stop {
                    datei
                } else {
                    datei * f64::from(a[n - n_stop])
                }
            })
            .collect();
        Messung {
            halte,
            tief_ausgabe: tiefton_energie(&ausgabe, 100.0).0,
            tief_referenz: tiefton_energie(&referenz, 100.0).0,
            puls: f64::from(halte).powi(2) * a.iter().map(|v| f64::from(*v).powi(2)).sum::<f64>(),
        }
    }

    /// Ersetzen im Frame `n_w`: A läuft, B kommt. Ausgabe ist `kreuz(halte, B, w)`; das echte Überblenden ließe A
    /// weiterlaufen: `A · (1 − w) + B · w`.
    fn messe_ersetzen(pcm_a: &[f32], pcm_b: &[f32], n_w: usize) -> Messung {
        let mut mixer = Mixer::neu(RATE as f32);
        let _ = mixer.befehl(AudioBefehl::DateivorschauSetzen(Some(spieler_aus(
            pcm_a.to_vec(),
        ))));
        let mut mit = Mitschnitt::default();
        mit.frames(&mut mixer, 1, n_w);
        let alt = mixer.befehl(AudioBefehl::DateivorschauSetzen(Some(spieler_aus(
            pcm_b.to_vec(),
        ))));
        assert!(matches!(alt, Some(Abfall::Dateivorschau(_))));
        mit.frames(&mut mixer, 1, FENSTER_ENDE - n_w);
        let halte = links(pcm_a, n_w - 1);
        let w = glaetter_folge(0.0, 1.0, FENSTER_ENDE - n_w);
        for n in FENSTER_ANFANG..n_w {
            assert_eq!(mit.main[n].0, links(pcm_a, n), "vor dem Ersetzen spielt A");
        }
        for (i, &wi) in w.iter().enumerate() {
            let b = links(pcm_b, i);
            // `kreuz` gibt an den Enden je eine Seite zurück (Wort für Wort), dazwischen die Mischung; die Rechnung muss
            // dieselben Endpunktregeln haben — bei w = 1 liefe `halte + (b − halte)` sonst durch f32-Rundung an B vorbei.
            let gemischt = if wi <= 0.0 {
                halte
            } else if wi >= 1.0 {
                b
            } else {
                halte + (b - halte) * wi
            };
            let (ist, soll) = (mit.main[n_w + i].0, gemischt);
            assert_eq!(
                ist, soll,
                "Frame {i} nach dem Ersetzen: Ausgabe {ist} gegen die Rechnung kreuz(halte, B, w) = {soll}"
            );
        }
        let fenster = FENSTER_ANFANG..FENSTER_ENDE;
        let ausgabe: Vec<f64> = fenster.clone().map(|n| f64::from(mit.main[n].0)).collect();
        let referenz: Vec<f64> = fenster
            .map(|n| {
                if n < n_w {
                    f64::from(links(pcm_a, n))
                } else {
                    let wi = f64::from(w[n - n_w]);
                    f64::from(links(pcm_a, n)) * (1.0 - wi) + f64::from(links(pcm_b, n - n_w)) * wi
                }
            })
            .collect();
        Messung {
            halte,
            tief_ausgabe: tiefton_energie(&ausgabe, 100.0).0,
            tief_referenz: tiefton_energie(&referenz, 100.0).0,
            puls: f64::from(halte).powi(2)
                * w.iter().map(|v| (1.0 - f64::from(*v)).powi(2)).sum::<f64>(),
        }
    }

    /// Die Kontrollen der Messung selbst: ein reiner Exponentialpuls — ein bekannter Gleichanteil — muss rund 57 %
    /// seiner Energie unter 100 Hz zeigen, ein reiner Sinus von 1 kHz über ganze Perioden — ein bekannter Nicht-Gleichanteil —
    /// praktisch keine. Sonst misst die Messung nichts.
    #[test]
    fn die_tiefton_messung_trifft_einen_bekannten_gleichanteil_und_verfehlt_einen_sinus() {
        let a = glaetter_folge(1.0, 0.0, 6_000);
        let puls: Vec<f64> = a.iter().map(|v| 0.5 * f64::from(*v)).collect();
        let (tief, gesamt) = tiefton_energie(&puls, 100.0);
        let anteil = tief / gesamt;
        println!(
            "MESSUNG Kontrolle der Tiefton-Messung: Exponentialpuls {anteil:.4} (Theorie 0,573)"
        );
        assert!((0.52..0.62).contains(&anteil), "Puls: {anteil}");
        let sinus: Vec<f64> = (0..4_800)
            .map(|n| 0.5 * (std::f64::consts::TAU * 1_000.0 * n as f64 / f64::from(RATE)).sin())
            .collect();
        let (tief, gesamt) = tiefton_energie(&sinus, 100.0);
        println!(
            "MESSUNG Kontrolle der Tiefton-Messung: Sinus 1 kHz {:.6}",
            tief / gesamt
        );
        assert!(tief / gesamt < 0.005, "Sinus: {}", tief / gesamt);
    }

    #[test]
    fn der_haltewert_ist_ein_gleichanteil_beim_stop_und_beim_ersetzen_gemessen() {
        let laenge = FENSTER_ENDE;
        let sinus = sinus_pcm(laenge, 1_000.0, 1_000.0, 0.5, 0.0);
        let sinus_b = sinus_pcm(laenge, 1_500.0, 1_500.0, 0.5, 0.0);
        let rauschen = rausch_pcm(laenge, 0.3, 7);
        let rauschen_b = rausch_pcm(laenge, 0.3, 99);
        let mut zeilen = Vec::new();
        for (quelle, pcm, pcm_b) in [
            ("Sinus 1 kHz", &sinus, &sinus_b),
            ("Rauschen", &rauschen, &rauschen_b),
        ] {
            for j in (0..48).step_by(6) {
                let n = 4_800 + j;
                for (was, m) in [
                    ("Stop", messe_stop(pcm, n)),
                    ("Ersetzen", messe_ersetzen(pcm, pcm_b, n)),
                ] {
                    println!(
                        "MESSUNG Gleichanteil {was} {quelle}, Frame {n}: halte {:+.4}, E<100 Hz Ausgabe {:.5}, \
                         echtes Ausblenden {:.5}, Puls {:.5}, Beitrag/Puls {:.3}",
                        m.halte,
                        m.tief_ausgabe,
                        m.tief_referenz,
                        m.puls,
                        m.verhaeltnis()
                    );
                    zeilen.push((was, quelle, m));
                }
            }
        }
        // Die Schranken folgen der Theorie (0,573 des Pulses unter 100 Hz) mit Luft für die Kreuzterme mit der
        // Vorgeschichte, nicht einem Messwert.
        for (was, quelle, m) in zeilen.iter().filter(|(_, q, _)| *q == "Sinus 1 kHz") {
            if m.halte.abs() < 0.2 {
                continue;
            }
            assert!(
                m.tief_referenz < 0.25 * m.tief_ausgabe,
                "{was} {quelle}: Das echte Ausblenden hat kaum Tiefton — hier {} gegen {} beim gehaltenen Wert",
                m.tief_referenz,
                m.tief_ausgabe
            );
            assert!(
                (0.35..0.8).contains(&m.verhaeltnis()),
                "{was} {quelle}: Beitrag/Puls {} liegt außerhalb des dokumentierten Bereichs (Theorie 0,573)",
                m.verhaeltnis()
            );
        }
    }

    /// Der Sofortfall: Der Mixer ruht, `Setzen` springt den Anteil auf 1 (kein Live-Programm zu überblenden).
    #[test]
    fn der_sofortfall_der_vorschau_braucht_keinen_heap_im_callback() {
        use crate::haufenzaehler;
        let mut mixer = mixer_ohne_live();
        let pcm = sinus_pcm(1_920, 700.0, 910.0, 0.6, 1.0);
        let (erster_l, erster_r) = (pcm[0], pcm[1]);
        let spieler = spieler_aus(pcm);
        let mut main = [0.0f32; 960];
        let mut cue = [0.0f32; 960];
        let mut booth = [0.0f32; 960];
        let zweiter = sinus_datei(40_000, 500.0, 610.0, 0.4, 1.1);
        haufenzaehler::nullen();
        let erster_abfall = mixer.befehl(AudioBefehl::DateivorschauSetzen(Some(spieler)));
        mixer.rendere_mit_bussen_ereignissen(&mut main, 2, Some(&mut cue), Some(&mut booth), None);
        assert_eq!(
            (main[0].to_bits(), main[1].to_bits()),
            (erster_l.to_bits(), erster_r.to_bits()),
            "Sofortfall: Frame 0 ist nicht die Datei"
        );
        // Datei zu Ende (4 Blöcke), Blende, Ruhe.
        for _ in 0..7 {
            mixer.rendere_mit_bussen_ereignissen(
                &mut main,
                2,
                Some(&mut cue),
                Some(&mut booth),
                None,
            );
        }
        // Wieder aus der Ruhe: setzen, zwei Blöcke, Halt und Entfernen im selben Block, Blende, Ruhe.
        let zweiter_abfall = mixer.befehl(AudioBefehl::DateivorschauSetzen(Some(zweiter)));
        for _ in 0..2 {
            mixer.rendere_mit_bussen_ereignissen(
                &mut main,
                2,
                Some(&mut cue),
                Some(&mut booth),
                None,
            );
        }
        let halt = mixer.befehl(AudioBefehl::DateivorschauStop);
        let entfernt = mixer.befehl(AudioBefehl::DateivorschauSetzen(None));
        for _ in 0..4 {
            mixer.rendere_mit_bussen_ereignissen(
                &mut main,
                2,
                Some(&mut cue),
                Some(&mut booth),
                None,
            );
        }
        let (rufe, frei) = (haufenzaehler::rufe(), haufenzaehler::freigegeben());
        assert_eq!(
            (rufe, frei),
            (0, 0),
            "Sofortfall: im Callback wurde alloziert oder freigegeben"
        );
        // Der Abfall fällt erst hier, auf dem Steuerpfad des Tests.
        assert!(erster_abfall.is_none() && halt.is_none());
        assert!(matches!(zweiter_abfall, Some(Abfall::Dateivorschau(_))));
        assert!(matches!(entfernt, Some(Abfall::Dateivorschau(_))));
        drop((zweiter_abfall, entfernt));
    }

    /// Das Ersetzen: Der Anteil steht auf 1, der Wechsel fährt vom gehaltenen alten Frame zum neuen Spieler.
    #[test]
    fn das_ersetzen_der_vorschau_braucht_keinen_heap_im_callback() {
        use crate::haufenzaehler;
        // A: 750 Hz, am Ende von vier Blöcken (Frame 1 919) auf dem Maximum 0,6; B beginnt bei −0,5.
        let a = sinus_pcm(
            40_000,
            750.0,
            750.0,
            0.6,
            std::f64::consts::FRAC_PI_2 + 0.098,
        );
        let b = sinus_pcm(40_000, 1_100.0, 1_100.0, 0.5, -std::f64::consts::FRAC_PI_2);
        let sprung = f64::from((links(&b, 0) - links(&a, 1_919)).abs());
        assert!(
            sprung > 0.9,
            "Der Aufbau braucht einen großen Sprung: {sprung}"
        );
        for wechsel_an in [true, false] {
            let mut mixer = mixer_mit_live(RATE);
            mixer.vorschau_wechsel_aus = !wechsel_an;
            let _ = mixer.befehl(AudioBefehl::DateivorschauSetzen(Some(spieler_aus(
                a.clone(),
            ))));
            let spieler_b = spieler_aus(b.clone());
            let mut main = [0.0f32; 960];
            let mut cue = [0.0f32; 960];
            let mut booth = [0.0f32; 960];
            for _ in 0..4 {
                mixer.rendere_mit_bussen_ereignissen(
                    &mut main,
                    2,
                    Some(&mut cue),
                    Some(&mut booth),
                    None,
                );
            }
            let letzter = main[958];
            haufenzaehler::nullen();
            let alt = mixer.befehl(AudioBefehl::DateivorschauSetzen(Some(spieler_b)));
            mixer.rendere_mit_bussen_ereignissen(
                &mut main,
                2,
                Some(&mut cue),
                Some(&mut booth),
                None,
            );
            let schritt = (main[0] - letzter).abs();
            for _ in 0..5 {
                mixer.rendere_mit_bussen_ereignissen(
                    &mut main,
                    2,
                    Some(&mut cue),
                    Some(&mut booth),
                    None,
                );
            }
            let (rufe, frei) = (haufenzaehler::rufe(), haufenzaehler::freigegeben());
            assert_eq!(
                (rufe, frei),
                (0, 0),
                "wechsel_an={wechsel_an}: im Callback wurde alloziert oder freigegeben"
            );
            assert!(matches!(alt, Some(Abfall::Dateivorschau(_))));
            if wechsel_an {
                assert!(schritt < 0.1, "Der Wechsel springt: {schritt}");
            } else {
                assert!(
                    schritt > 0.9,
                    "Kontrolle: ohne Wechsel springt der Ausgang um {schritt}"
                );
            }
            drop(alt);
        }
    }
}
