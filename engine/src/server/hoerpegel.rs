//! Der Hörpegel gehört dem Hörer, nicht dem Stück.
//!
//! Steuer-Pfad. Der Regler am Lautsprecher des Studios und „Satt“ daneben überdauern das Öffnen jedes Stücks und den
//! Neustart. Sie stehen in den Einstellungen; geschrieben wird, wenn die Hand eine Sekunde ruht, und beim Beenden.

use std::path::{Path, PathBuf};
use std::sync::atomic::{AtomicBool, Ordering};
use std::sync::{Arc, OnceLock};
use std::time::Duration;

use tracing::warn;

use super::state::AppState;
use crate::commands::{AudioBefehl, SeqBefehl, Seqadresse};
use crate::einstellungen;

const RUHE: Duration = Duration::from_secs(1);

#[derive(Debug, Default)]
pub struct Merker {
    /// Wohin geschrieben wird.
    datei: OnceLock<PathBuf>,
    /// Es ist noch kein Regler gemerkt: Der des ersten geöffneten Stücks gilt, genau einmal. Ohne das wäre das erste Öffnen
    /// plötzlich laut.
    vom_stueck: AtomicBool,
    ruf: tokio::sync::Notify,
}

impl Merker {
    /// Der Regler steht neu, von Hand oder einmalig vom Stück.
    pub(super) fn regler_steht(&self) {
        self.vom_stueck.store(false, Ordering::Relaxed);
        self.ruf.notify_one();
    }

    pub(super) fn satt_steht(&self) {
        self.ruf.notify_one();
    }

    #[cfg(test)]
    pub(super) fn kennt_noch_keinen(&self) {
        self.vom_stueck.store(true, Ordering::Relaxed);
    }

    /// Wohin der Regler geht, wenn ein Stück mit `db` geladen wird. `None`, und das ist der Alltag: Er bleibt, wo er steht.
    pub(super) fn vom_stueck(&self, adresse: Seqadresse, db: f32) -> Option<f32> {
        (adresse == Seqadresse::Global && self.vom_stueck.load(Ordering::Relaxed))
            .then(|| im_bereich(db))
    }
}

/// Die Grenzen von `seqGain`.
fn im_bereich(db: f32) -> f32 {
    if db.is_finite() {
        db.clamp(-60.0, 0.0)
    } else {
        crate::audio::SEQ_START_GAIN_DB
    }
}

/// Beim Start: den gemerkten Stand übernehmen und ab jetzt jede Änderung merken.
pub fn starte(state: Arc<AppState>) {
    uebernimm(&state, &einstellungen::datei());
    tokio::spawn(async move {
        loop {
            state.hoerpegel.ruf.notified().await;
            while tokio::time::timeout(RUHE, state.hoerpegel.ruf.notified())
                .await
                .is_ok()
            {}
            sichere(&state);
        }
    });
}

fn uebernimm(state: &AppState, datei: &Path) {
    let gemerkt = einstellungen::lade_aus(datei);
    let _ = state.hoerpegel.datei.set(datei.to_path_buf());
    let regler = gemerkt
        .studio_pegel_zehntel
        .map(|z| im_bereich(f32::from(z) / 10.0));
    state
        .hoerpegel
        .vom_stueck
        .store(regler.is_none(), Ordering::Relaxed);
    state.in_audio_spiegel_folge(|| {
        state.spiegle(|m| {
            if let Some(db) = regler {
                m.seq_gain_db = db;
            }
            m.satt = gemerkt.studio_satt;
        });
        // Der Tonstrom ist älter als der Zustand und steht noch auf der Vorgabe. Jeder spätere bekommt beides beim Aufbau.
        let m = state.mischung();
        if let Some(audio) = state.audio().as_ref()
            && !audio.sende_alle(vec![
                SeqBefehl::GainDb(m.seq_gain_db).an(Seqadresse::Global),
                AudioBefehl::Satt(m.satt),
            ])
        {
            warn!("Hörpegel beim Start nicht gestellt: Befehlspuffer voll");
        }
    });
}

/// Schreibt den Stand, wenn er sich geändert hat. Solange kein Regler gestellt ist, bleibt er in der Datei leer.
pub fn sichere(state: &AppState) {
    let Some(datei) = state.hoerpegel.datei.get() else {
        return;
    };
    let m = state.mischung();
    let gestellt = !state.hoerpegel.vom_stueck.load(Ordering::Relaxed);
    if let Err(e) = einstellungen::aendere_in(datei, |neu| {
        if gestellt {
            neu.studio_pegel_zehntel = Some((m.seq_gain_db * 10.0).round() as i16);
        }
        neu.studio_satt = m.satt;
    }) {
        warn!(fehler = %e, "Hörpegel nicht gemerkt");
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::einstellungen::lade_aus;

    fn zustand() -> Arc<AppState> {
        AppState::mit_audio("127.0.0.1:1", None, None, true).expect("stummer Zustand")
    }

    /// Der Regler überdauert den Neustart, in Zehnteln, neben dem, was sonst in der Datei steht.
    #[test]
    fn regler_und_satt_ueberdauern_den_neustart() {
        let ordner = crate::testordner::Testordner::neu("hoerpegel-neustart");
        let datei = ordner.join("einstellungen.json");
        std::fs::write(&datei, r#"{"ausgabegeraet":"Interface"}"#).unwrap();
        let erster = zustand();
        uebernimm(&erster, &datei);
        assert_eq!(
            erster.mischung().seq_gain_db,
            crate::audio::SEQ_START_GAIN_DB,
            "ohne gemerkten Wert die Vorgabe"
        );
        erster.spiegle(|m| {
            m.seq_gain_db = -31.5;
            m.satt = true;
        });
        erster.hoerpegel.regler_steht();
        sichere(&erster);
        let gelesen = lade_aus(&datei);
        assert_eq!(gelesen.studio_pegel_zehntel, Some(-315));
        assert_eq!(gelesen.ausgabegeraet.as_deref(), Some("Interface"));

        let zweiter = zustand();
        uebernimm(&zweiter, &datei);
        let m = zweiter.mischung();
        assert_eq!((m.seq_gain_db, m.satt), (-31.5, true));
        assert_eq!(
            zweiter.hoerpegel.vom_stueck(Seqadresse::Global, -3.0),
            None,
            "ein gemerkter Regler weicht keinem Stück"
        );
    }

    /// Nur ein Programm, das noch keinen Regler kennt, nimmt den des ersten Stücks, und danach nie wieder einen. „Satt“ allein
    /// gilt nicht als gestellter Regler.
    #[test]
    fn ohne_gemerkten_wert_gilt_einmal_der_des_stuecks() {
        let ordner = crate::testordner::Testordner::neu("hoerpegel-einmal");
        let datei = ordner.join("einstellungen.json");
        let s = zustand();
        assert_eq!(s.hoerpegel.vom_stueck(Seqadresse::Global, -30.0), None);
        uebernimm(&s, &datei);
        s.spiegle(|m| m.satt = true);
        s.hoerpegel.satt_steht();
        sichere(&s);
        let gelesen = lade_aus(&datei);
        assert_eq!(
            (gelesen.studio_pegel_zehntel, gelesen.studio_satt),
            (None, true)
        );
        assert_eq!(
            s.hoerpegel
                .vom_stueck(Seqadresse::Deck(crate::deck::DeckId::A), -30.0),
            None,
            "ein Deck stellt ihn nie"
        );
        assert_eq!(
            s.hoerpegel.vom_stueck(Seqadresse::Global, -30.0),
            Some(-30.0)
        );
        assert_eq!(s.hoerpegel.vom_stueck(Seqadresse::Global, 1.1), Some(0.0));
        s.hoerpegel.regler_steht();
        assert_eq!(s.hoerpegel.vom_stueck(Seqadresse::Global, -3.0), None);
    }

    /// Der Tonstrom, der schon läuft, bekommt beides beim Start.
    #[test]
    fn der_laufende_strom_bekommt_den_gemerkten_stand() {
        let ordner = crate::testordner::Testordner::neu("hoerpegel-strom");
        let datei = ordner.join("einstellungen.json");
        std::fs::write(&datei, r#"{"studioPegelZehntel":-240,"studioSatt":true}"#).unwrap();
        use super::super::ws::tests::{naechster_audiobefehl, zustand_mit_ring};
        let (s, mut ring) = zustand_mit_ring(16);
        uebernimm(&s, &datei);
        assert!(matches!(
            naechster_audiobefehl(&mut ring),
            Some(AudioBefehl::Seq(Seqadresse::Global, SeqBefehl::GainDb(db))) if db == -24.0
        ));
        assert!(matches!(
            naechster_audiobefehl(&mut ring),
            Some(AudioBefehl::Satt(true))
        ));
    }
}
