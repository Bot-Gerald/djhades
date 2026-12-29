//! Die Aufnahme dessen, was andere Programme am Rechner spielen: der Ton von Windows, sein Schreiber und was mit der Datei
//! geschieht, sobald sie zu ist.
//!
//! Sie hängt nicht am Ausgabestrom der Engine. Fällt das Gerät aus oder wechselt es, läuft sie weiter.

use std::path::{Path, PathBuf};
use std::sync::atomic::Ordering;
use std::sync::{Arc, mpsc};

use tracing::warn;

use super::protocol::{Pegel, RechnerStatus};
use crate::audio::rechnerton::{self, KANAELE, RATE, Rechnerton};
use crate::aufnahme::{Aufnahme, PUFFER_SEKUNDEN, Pruefauftrag, stelle_pegel};

/// Darunter ist nichts zu hören (−80 dBFS): Manche Programme spielen auch in der Pause ein Rauschen in der letzten Stelle.
const HOERBAR: f32 = 1e-4;
const SPITZE: f32 = 0.891;
/// Lauter macht sie das höchstens um so viel (+40 dB). Kokytos hebt eine leise Datei selbst noch einmal an, um bis zu 18 dB: Ein
/// Rauschen bei −70 dBFS spielt damit rund 10 dB leiser als jede andere Aufnahme, ohne die Grenze genauso laut.
const LAUTER_HOECHSTENS: f32 = 100.0;
const NICHTS_ZU_HOEREN: &str =
    "Es war nichts zu hören. Lass den Klang laufen, während du aufnimmst.";

pub(super) struct Rechneraufnahme {
    /// Fällt zuerst: Danach kommt nichts mehr, und der Schreiber leert den Ring.
    ton: Rechnerton,
    datei: Aufnahme,
}

impl Rechneraufnahme {
    pub(super) fn starte(pfad: &Path) -> Result<Self, String> {
        Self::mit(pfad, rechnerton::starte)
    }

    /// Erst der Ton, dann die Datei: Gibt Windows nichts heraus, liegt auch keine leere Datei da.
    fn mit(
        pfad: &Path,
        oeffne: impl FnOnce(rtrb::Producer<f32>) -> Result<Rechnerton, String>,
    ) -> Result<Self, String> {
        let (schreiben, lesen) =
            rtrb::RingBuffer::new(PUFFER_SEKUNDEN * RATE as usize * usize::from(KANAELE));
        let ton = oeffne(schreiben)?;
        // Den Lesegriff braucht danach niemand zurück: Jede Aufnahme hat ihren eigenen Ring.
        let datei = Aufnahme::starte(pfad, RATE, KANAELE, lesen, mpsc::channel().0)
            .map_err(|e| format!("Aufnahme nicht startbar: {e}"))?;
        Ok(Self { ton, datei })
    }

    /// Schließt die Aufnahme und bringt sie auf ihre Spitze. War nichts zu hören, gibt es danach auch keine Datei.
    pub(super) fn beende(self) -> Result<(String, Pruefauftrag), String> {
        let Self { ton, datei } = self;
        let stand = Arc::clone(ton.stand());
        drop(ton);
        let pfad = datei.pfad().display().to_string();
        let (ende, auftrag) = datei.beende_mit_pruefauftrag();
        ende?;
        let hoechst = stand.hoechst();
        if hoechst < HOERBAR {
            for datei in &auftrag.dateien {
                let _ = std::fs::remove_file(datei);
            }
            return Err(NICHTS_ZU_HOEREN.into());
        }
        for datei in &auftrag.dateien {
            // Misslingt das, ist sie leiser als gewollt, aber heil.
            if let Err(e) = stelle_pegel(datei, faktor(hoechst)) {
                warn!(datei = %datei.display(), "Der Pegel der Aufnahme blieb, wie er war: {e}");
            }
        }
        Ok((pfad, auftrag))
    }

    pub(super) fn status(&self) -> RechnerStatus {
        let stand = self.ton.stand();
        let (spitze, rms) = stand.pegel();
        RechnerStatus {
            pegel: Pegel {
                spitze,
                rms,
                gehalten: stand.hoechst(),
            },
            luecken: stand.luecken(),
        }
    }

    /// Datei, bisher geschriebene Frames und ihre Rate.
    pub(super) fn laufend(&self) -> (PathBuf, u64, u32) {
        let frames = self.datei.status.frames.load(Ordering::Relaxed);
        (self.datei.pfad().to_path_buf(), frames, RATE)
    }

    /// Verworfene Samples und angelegte Dateien.
    pub(super) fn zaehler(&self) -> (u64, u64) {
        (
            self.ton.stand().verworfen(),
            self.datei.status.dateien.load(Ordering::Relaxed),
        )
    }

    pub(super) fn fehler(&self) -> Option<String> {
        self.datei
            .status
            .fehler()
            .or_else(|| self.ton.stand().fehler())
    }
}

fn faktor(hoechst: f32) -> f32 {
    (SPITZE / hoechst).min(LAUTER_HOECHSTENS)
}

#[cfg(test)]
pub(crate) mod tests {
    use super::super::protocol::Aufnahmequelle;
    use super::super::state::AppState;
    use super::*;
    use crate::audio::AudioHandle;
    use crate::audio::rechnerton::proben::{Folge, PAKET, frame};
    use crate::testordner::Testordner;

    /// Eine Aufnahme, der eine gerechnete Folge statt des Rechners vorspielt: In keiner Probe läuft der echte Ton mit.
    fn gespielt(
        pfad: &Path,
        pakete: Vec<(usize, bool)>,
        reisst: bool,
    ) -> Result<Rechneraufnahme, String> {
        Rechneraufnahme::mit(pfad, |ziel| {
            Rechnerton::mit(ziel, move || Ok(Folge::neu(pakete, reisst)))
        })
    }

    fn warte_auf(auf: &Rechneraufnahme, frames: u64) {
        for _ in 0..5_000 {
            if auf.laufend().1 >= frames {
                return;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        panic!("nach fünf Sekunden erst {} von {frames}", auf.laufend().1);
    }

    fn samples(pfad: &Path) -> Vec<f32> {
        std::fs::read(pfad).unwrap()[44..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|b| f32::from_le_bytes(*b))
            .collect()
    }

    #[test]
    fn die_aufnahme_kommt_auf_ihre_spitze_und_bleibt_sonst_wie_sie_war() {
        let ordner = Testordner::neu("rechneraufnahme-spitze");
        let pfad = ordner.join("ruf-rechner.wav");
        let auf = gespielt(&pfad, (0..40).map(|i| (i, true)).collect(), false).unwrap();
        warte_auf(&auf, 40 * PAKET as u64);
        let status = auf.status();
        assert!((status.pegel.gehalten - 0.5995).abs() < 1e-3);
        let (genannt, auftrag) = auf.beende().unwrap();
        assert_eq!(genannt, pfad.display().to_string());
        assert_eq!(auftrag.frames, 40 * PAKET as u64);
        let da = samples(&pfad);
        let faktor = SPITZE / status.pegel.gehalten;
        let soll = (0..40 * PAKET).flat_map(frame);
        assert!(
            da.iter()
                .zip(soll)
                .all(|(ist, x)| (ist - x * faktor).abs() < 1e-6)
        );
        let spitze = da.iter().fold(0.0f32, |m, x| m.max(x.abs()));
        assert!((spitze - SPITZE).abs() < 1e-5, "{spitze}");
        // Der Kopf stimmt noch: Die Prüfung nach dem Stopp zählt jeden Frame.
        assert_eq!(
            crate::aufnahme::pruefe_geschlossen(&auftrag, &mut || false),
            Ok(40 * PAKET as u64)
        );
    }

    /// Lautes und Leises kommt auf dieselbe Spitze, ein Rauschen bei −70 dBFS nicht.
    #[test]
    fn rauschen_kommt_nicht_auf_volle_spitze() {
        for (war, wird) in [(1.8, SPITZE), (0.5, SPITZE), (0.01, SPITZE), (3e-4, 0.03)] {
            let spitze = war * faktor(war);
            assert!((spitze - wird).abs() < 1e-3 * wird, "{war} wurde {spitze}");
        }
    }

    #[test]
    fn war_nichts_zu_hoeren_bleibt_keine_datei_und_der_satz_sagt_warum() {
        let ordner = Testordner::neu("rechneraufnahme-still");
        let pfad = ordner.join("ruf-rechner.wav");
        let auf = gespielt(&pfad, (0..40).map(|i| (i, false)).collect(), false).unwrap();
        warte_auf(&auf, 40 * PAKET as u64);
        assert!(pfad.exists());
        assert_eq!(auf.status().pegel.gehalten, 0.0);
        assert_eq!(auf.beende().unwrap_err(), NICHTS_ZU_HOEREN);
        assert!(!pfad.exists());
    }

    #[test]
    fn gibt_windows_nichts_heraus_entsteht_keine_datei() {
        let ordner = Testordner::neu("rechneraufnahme-absage");
        let pfad = ordner.join("ruf-rechner.wav");
        let absage = Rechneraufnahme::mit(&pfad, |_| Err("kein Tondienst".into()));
        assert_eq!(absage.map(|_| ()).unwrap_err(), "kein Tondienst");
        assert!(!pfad.exists());
    }

    #[test]
    fn ein_abriss_steht_im_bericht_und_die_aufnahme_bleibt() {
        let ordner = Testordner::neu("rechneraufnahme-abriss");
        let pfad = ordner.join("ruf-rechner.wav");
        let auf = gespielt(&pfad, (0..8).map(|i| (i, true)).collect(), true).unwrap();
        warte_auf(&auf, 8 * PAKET as u64);
        for _ in 0..5_000 {
            if auf.fehler().is_some() {
                break;
            }
            std::thread::sleep(std::time::Duration::from_millis(1));
        }
        assert_eq!(auf.fehler().as_deref(), Some("abgerissen"));
        let (_, auftrag) = auf.beende().unwrap();
        assert_eq!(auftrag.frames, 8 * PAKET as u64);
        assert!(pfad.exists());
    }

    /// Ein Zustand, in dem gerade vom Rechner aufgenommen wird: 47 Pakete, rund eine halbe Sekunde. Der Ausgang läuft mit einer anderen
    /// Rate als die Aufnahme.
    pub(crate) fn zustand(ordner: &Testordner, klingt: bool) -> Arc<AppState> {
        let (mut handle, _befehle) = AudioHandle::fuer_test(64);
        handle.abtastrate = 44_100;
        // Am Gerät trägt der Stream sie selbst ein.
        handle
            .telemetrie()
            .abtastrate
            .store(44_100, Ordering::Relaxed);
        let state = AppState::mit_audio("127.0.0.1:0", Some(handle), None, true).unwrap();
        let pakete = (0..47).map(|i| (i, klingt)).collect();
        let auf = gespielt(&ordner.join("ruf-rechner.wav"), pakete, false).unwrap();
        warte_auf(&auf, 47 * PAKET as u64);
        *state.rechner_aufnahme.lock().unwrap() = Some(auf);
        state
    }

    /// Die Dauer stimmt auch dann: Wer sie anzeigt, teilt durch die Rate des Ausgangs.
    #[test]
    fn der_bericht_nennt_quelle_dauer_und_pegel() {
        let ordner = Testordner::neu("rechneraufnahme-bericht");
        let state = zustand(&ordner, true);
        let bericht = state.status().unwrap();
        assert!(bericht.audio.aufnahme_laeuft);
        assert_eq!(bericht.audio.aufnahme_quelle, Some(Aufnahmequelle::Rechner));
        let sekunden = bericht.audio.aufnahme_frames as f64 / f64::from(bericht.audio.abtastrate);
        let soll = 47.0 * PAKET as f64 / f64::from(RATE);
        assert!((sekunden - soll).abs() < 0.001, "{sekunden} statt {soll}");
        assert!(bericht.rechner.unwrap().pegel.gehalten > 0.5);
        let ruht = AppState::mit_audio("127.0.0.1:0", None, None, true).unwrap();
        assert_eq!(ruht.aufnahme_quelle(), None);
    }

    /// Sie läuft allein, hält das Ausgabegerät aber nicht fest: Umstecken bricht sie nicht ab.
    #[test]
    fn solange_sie_laeuft_beginnt_keine_zweite_und_der_ausgang_bleibt_frei() {
        let ordner = Testordner::neu("rechneraufnahme-allein");
        let state = zustand(&ordner, true);
        for quelle in [Aufnahmequelle::Master, Aufnahmequelle::Rechner] {
            let absage = state
                .starte_aufnahmen(&ordner.join("zweite.wav"), quelle)
                .unwrap_err();
            assert_eq!(absage, "Es läuft bereits eine Aufnahme", "{quelle:?}");
        }
        assert!(!state.aufnahme_am_ausgang());
        assert_eq!(state.laufende_aufnahmen().len(), 1);
        let pfade = state.beende_aufnahmen().unwrap();
        assert_eq!(
            pfade,
            [ordner.join("ruf-rechner.wav").display().to_string()]
        );
        assert_eq!(state.aufnahme_quelle(), None);
        assert!(state.beende_aufnahmen().is_err());
    }

    /// Eine fertige Aufnahme wird nie überschrieben; gefragt wird, bevor Windows etwas öffnet.
    #[test]
    fn ein_vergebener_name_wird_abgelehnt() {
        let ordner = Testordner::neu("rechneraufnahme-name");
        let state = AppState::mit_audio("127.0.0.1:0", None, None, true).unwrap();
        std::fs::write(ordner.join("ruf-rechner.wav"), b"fertig").unwrap();
        let absage = state
            .starte_aufnahmen(&ordner.join("ruf.wav"), Aufnahmequelle::Rechner)
            .unwrap_err();
        assert!(absage.contains("ruf-rechner.wav gibt es schon"), "{absage}");
        assert_eq!(state.aufnahme_quelle(), None);
    }

    #[test]
    fn eine_stille_aufnahme_haelt_das_beenden_nicht_auf() {
        for klingt in [false, true] {
            let ordner = Testordner::neu("rechneraufnahme-ende");
            let state = zustand(&ordner, klingt);
            let pfade = state.bereite_beenden_vor().unwrap();
            assert_eq!(pfade.len(), usize::from(klingt));
            assert_eq!(ordner.join("ruf-rechner.wav").exists(), klingt);
        }
    }
}
