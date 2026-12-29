//! Die Sitzung: der Produktions-Callback ohne Gerät.
//!
//! Eine [`Sitzung`] baut den [`AudioCallback`] so, wie `baue_stream` in `audio/mod.rs` es tut
//! — dieselben Ringe (Befehle, Müll, Mikrofon, Aufnahme, Schnitt), dieselbe Ereignisleitung,
//! dieselben Bus-Wege im gemeinsamen Stream —, nur ohne `cpal`. Befehle gehen durch den
//! echten Befehlsring und werden vom Callback abgeholt, mit seinem Deckel von 32 je Block;
//! der Ton geht durch `fuelle`; die Aufnahme kommt aus dem echten Aufnahmering. Ein
//! Ereignisplan legt Befehle auf absolute Frames, ein Blockplan bestimmt, in welchen Stücken
//! der Callback gefüllt wird.

use std::collections::VecDeque;
use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex};
use std::thread::JoinHandle;

use rtrb::{Consumer, Producer, RingBuffer};

use super::abgriff::Rekorder;
use super::fixtures::Fixture;
use super::vertrag::{BLOCKGROESSEN, WECHSELPLAN};
use crate::audio::bus::{BOOTH_ERSTER_KANAL, CUE_ERSTER_KANAL};
use crate::audio::callback::{AudioCallback, Aufnahmeabgriff, Busziel};
use crate::audio::eingang::Mithoerring;
use crate::audio::ereignisleitung::{self, EreignisDienst};
use crate::audio::master::{Mastermodus, Masterqualitaet};
use crate::audio::schnitt::{self, BLOCK_FRAMES, RendererSeite};
use crate::audio::{Abfall, BEFEHLSPUFFER, Mixer, Telemetrie};
use crate::commands::AudioBefehl;
use crate::deck::DeckId;

/// Wie viele Befehle der Callback je Block höchstens abholt. Die Zahl steht in `callback.rs`
/// als private Konstante; `der_befehlsdeckel_ist_32` misst sie am Produktions-Callback nach.
pub(super) const BEFEHLE_JE_BLOCK: usize = 32;

/// Wie der Callback gebaut wird: Rate und Gerätekanäle, und ob Cue (3/4) und Booth (5/6) auf
/// ihrem Kanalpaar desselben Streams liegen.
#[derive(Debug, Clone, Copy)]
pub(super) struct Aufbau {
    pub(super) rate: u32,
    pub(super) geraet_kanaele: usize,
    pub(super) cue: bool,
    pub(super) booth: bool,
}

impl Aufbau {
    /// Ein Stereogerät: Summe auf Kanal 1/2, sonst nichts.
    pub(super) const fn stereo(rate: u32) -> Self {
        Self {
            rate,
            geraet_kanaele: 2,
            cue: false,
            booth: false,
        }
    }

    /// Ein Sechskanalgerät: Summe 1/2, Cue 3/4, Booth 5/6.
    pub(super) const fn mit_bussen(rate: u32) -> Self {
        Self {
            rate,
            geraet_kanaele: 6,
            cue: true,
            booth: true,
        }
    }

    /// `CB` ist der Produktions-Callback, `G2`/`G6` die Gerätekanäle, `TRANSPARENT` der
    /// Masterklang (die Vorgabe, vom Callback beim Bau gesetzt —
    /// `die_pipeline_ist_wirklich_transparent` misst es an der Telemetrie nach), dann die
    /// Rate.
    pub(super) fn kennung(&self) -> String {
        format!(
            "CALLBACK-CB-G{}-TRANSPARENT-{}",
            self.geraet_kanaele, self.rate
        )
    }

    /// Dieselbe ID in der Kurzform, die in Testnamen passt: `cb_g2_t_48000`.
    pub(super) fn kurz(&self) -> String {
        format!("cb_g{}_t_{}", self.geraet_kanaele, self.rate)
    }

    /// Die Länge der Leitung des Ausgangs in Frames — der bekannte Latenzversatz der
    /// Masterstufe im Modus Transparent (und aller anderen ausser Legacy).
    pub(super) fn leitung(&self) -> usize {
        crate::audio::master::lookahead_frames(self.rate as f32)
    }
}

// ── Blockplan und Ereignisplan ──────────────────────────────────────────────────────

/// In welchen Stücken der Callback gefüllt wird: eine feste Länge oder ein fester,
/// wechselnder Plan, der nach seiner letzten Länge von vorn beginnt.
#[derive(Debug, Clone)]
pub(super) struct Blockplan {
    name: String,
    groessen: Vec<usize>,
}

impl Blockplan {
    pub(super) fn fest(frames: usize) -> Self {
        assert!(frames > 0, "ein Block hat mindestens einen Frame");
        Self {
            name: format!("fest-{frames}"),
            groessen: vec![frames],
        }
    }

    pub(super) fn wechselnd() -> Self {
        Self {
            name: "wechselnd-v1".to_string(),
            groessen: WECHSELPLAN.to_vec(),
        }
    }

    /// Alle neun festen Längen des Vertrags und der wechselnde Plan.
    pub(super) fn alle() -> Vec<Self> {
        BLOCKGROESSEN
            .iter()
            .map(|&g| Self::fest(g))
            .chain([Self::wechselnd()])
            .collect()
    }

    pub(super) fn name(&self) -> &str {
        &self.name
    }

    fn groesse(&self, index: usize) -> usize {
        self.groessen[index % self.groessen.len()]
    }
}

/// Befehle, die auf einem absoluten Frame des Laufs in den Ring gehen.
///
/// Nicht `Clone`: Ein `AudioBefehl` ist es nicht (er trägt Tracks und Sequenzer). Ein Lauf
/// verbraucht seine Eingriffe; wer denselben Plan mehrmals fährt, baut ihn mehrmals.
#[derive(Debug)]
pub(super) struct Eingriff {
    pub(super) frame: usize,
    pub(super) name: String,
    pub(super) befehle: Vec<AudioBefehl>,
}

impl Eingriff {
    pub(super) fn neu(frame: usize, name: &str, befehle: Vec<AudioBefehl>) -> Self {
        Self {
            frame,
            name: name.to_string(),
            befehle,
        }
    }
}

/// Ein Lauf: wie lang, mit wie vielen aktiven Kanälen, in welchen Blöcken, mit welchen
/// Eingriffen.
#[derive(Debug)]
pub(super) struct Lauf<'a> {
    pub(super) frames: usize,
    pub(super) aktive_kanaele: usize,
    pub(super) blockplan: &'a Blockplan,
    pub(super) eingriffe: Vec<Eingriff>,
}

/// Was die Telemetrie der Masterstufe über einen Lauf gemeldet hat — also genau das, was die
/// Oberfläche anzeigte (`status.audio.master…`). Die Sitzung liest sie nach jedem Block und hält
/// fest, was ein Betrachter nach dem Lauf sähe: die Höchstwerte der Blockmessungen, den gehaltenen
/// Wert nach dem letzten Block und den Zustand am Ende.
#[derive(Debug, Clone, Copy, Default)]
pub(super) struct MasterTelemetrie {
    /// Der größte Block-`vor_peak`.
    pub(super) vor_peak_max: f32,
    /// Der größte Block-`nach_peak`.
    pub(super) nach_peak_max: f32,
    /// Der größte Sample-Peak der Blockmessungen je Seite (`true_peak_block.sample_peak`).
    pub(super) sample_peak_block_max: [f64; 2],
    /// Der größte True-Peak der Blockmessungen je Seite (`true_peak_block.true_peak`).
    pub(super) true_peak_block_max: [f64; 2],
    /// Die gehaltenen Spitzen nach dem letzten Block: Sample-Peak und True-Peak je Seite, dazu
    /// die Zahl ungültiger Samples.
    pub(super) gehalten: crate::audio::truepeak::TruePeakWerte,
    pub(super) qualitaetswechsel_bloecke: usize,
    pub(super) oversampling_aktiv: bool,
    /// Die Qualität, die nach dem Lauf gilt.
    pub(super) qualitaet: Masterqualitaet,
}

/// Was ein Lauf ergeben hat — alle Abgriffe, in Frames des Laufs.
#[derive(Debug)]
pub(super) struct Aufnahme {
    pub(super) aufbau: Aufbau,
    pub(super) frames: usize,
    /// Der Gerätepuffer, verschachtelt, `geraet_kanaele` Werte je Frame.
    pub(super) geraetepuffer: Vec<f32>,
    /// Der Inhalt des Aufnahmerings (`nimm_auf`): Stereo, wenn ein Bus im gemeinsamen Stream
    /// liegt, sonst so breit wie das Gerät.
    pub(super) dateipuffer: Vec<f32>,
    pub(super) rekorder: Rekorder,
    /// Die tatsächliche Blockverteilung: nominell der Plan, an Eingriffen geteilt.
    pub(super) bloecke: Vec<usize>,
    /// Die Ereignisfolge des Laufs: Frame und Name jedes Eingriffs.
    pub(super) ereignisse: Vec<(usize, String)>,
    pub(super) callbacks: u64,
    pub(super) aufnahme_verworfen: u64,
    pub(super) nicht_endlich: usize,
    /// Die größte Absenkung, die die Masterstufe in einem Block gemeldet hat.
    pub(super) reduktion_max: f32,
    /// Alles, was die Telemetrie der Masterstufe über den Lauf gemeldet hat — nicht zu
    /// verwechseln mit [`Aufnahme::master`], dem Ausgang der Stufe als Audio.
    pub(super) master_messung: MasterTelemetrie,
    /// Der Masterklang, wie die Telemetrie ihn nach dem Lauf meldet.
    pub(super) master_modus: Mastermodus,
    pub(super) schnitt_unterlauf: u64,
}

impl Aufnahme {
    /// Ein Gerätekanal (0-basiert).
    pub(super) fn geraet(&self, kanal: usize) -> Vec<f32> {
        super::messung::kanal_aus(&self.geraetepuffer, self.aufbau.geraet_kanaele, kanal)
    }

    /// Die Summe: Gerätekanal 1 und 2 (links, rechts).
    pub(super) fn master(&self) -> (Vec<f32>, Vec<f32>) {
        (self.geraet(0), self.geraet(1))
    }

    /// Das Cue-Paar: Gerätekanal 3 und 4. Nur mit Cue im gemeinsamen Stream.
    pub(super) fn cue(&self) -> (Vec<f32>, Vec<f32>) {
        assert!(self.aufbau.cue, "diese Sitzung hat keinen Cue-Weg");
        (
            self.geraet(CUE_ERSTER_KANAL),
            self.geraet(CUE_ERSTER_KANAL + 1),
        )
    }

    /// Das Booth-Paar: Gerätekanal 5 und 6. Nur mit Booth im gemeinsamen Stream.
    pub(super) fn booth(&self) -> (Vec<f32>, Vec<f32>) {
        assert!(self.aufbau.booth, "diese Sitzung hat keinen Booth-Weg");
        (
            self.geraet(BOOTH_ERSTER_KANAL),
            self.geraet(BOOTH_ERSTER_KANAL + 1),
        )
    }

    /// Der Dateipuffer als zwei Seiten (Stereo, wie `nimm_auf` ihn mit Bus im Stream
    /// schreibt; ohne Bus so breit wie das Gerät, dann die ersten beiden Kanäle).
    pub(super) fn datei(&self) -> (Vec<f32>, Vec<f32>) {
        let breite = if self.aufbau.cue || self.aufbau.booth {
            2
        } else {
            self.aufbau.geraet_kanaele
        };
        (
            super::messung::kanal_aus(&self.dateipuffer, breite, 0),
            super::messung::kanal_aus(&self.dateipuffer, breite, 1),
        )
    }
}

// ── Die Sitzung ─────────────────────────────────────────────────────────────────────

struct SchnittQuelle {
    pcm: Vec<f32>,
    naechster_block: usize,
    epoche: u32,
}

/// Die Ereignisleitung des Betriebs, wie `starte` in `audio/mod.rs` sie baut: Der
/// Planungsdienst läuft auf seinem eigenen Thread, die Empfängerseite hängt im Callback
/// (`mit_ereignissen`). Aktiviert wird in der Referenzaufnahme keine Zeitlinie.
struct Leitung {
    dienst: EreignisDienst,
    beenden: Arc<AtomicBool>,
    audio_beendet: Arc<AtomicBool>,
    thread_ablage: Arc<Mutex<Option<JoinHandle<()>>>>,
}

impl Drop for Leitung {
    /// Wie `AudioEnde` im Betrieb: Erst wird gemeldet, dass der Callback gefallen ist — er
    /// steht in [`Sitzung`] vor dieser Leitung und fällt damit zuerst —, dann darf der
    /// Planungsdienst enden. Sein Griff, `dienst`, wartet danach beim eigenen Drop auf ihn.
    fn drop(&mut self) {
        ereignisleitung::audio_ist_beendet(&self.audio_beendet, &self.beenden, &self.thread_ablage);
    }
}

/// Der Prüfling: ein Produktions-Callback mit allem, was zu ihm gehört.
pub(super) struct Sitzung {
    aufbau: Aufbau,
    cb: AudioCallback,
    // Nach `cb`: Felder fallen in der Reihenfolge ihrer Deklaration, und der Callback
    // trägt die Empfängerseite der Leitung.
    leitung: Leitung,
    befehle: Producer<AudioBefehl>,
    muell: Consumer<Abfall>,
    // Gehalten, damit der Ring nicht verwaist: `rtrb` meldet sonst den Abbruch.
    _mithoer: Producer<Mithoerring>,
    aufnahme: Consumer<f32>,
    aufnahme_an: Arc<AtomicBool>,
    aufnahme_grenze: Arc<crate::audio::AufnahmeGrenze>,
    aufnahme_verworfen: Arc<AtomicU64>,
    renderer: RendererSeite,
    schnitt_quelle: Option<SchnittQuelle>,
    telemetrie: Arc<Telemetrie>,
}

impl Sitzung {
    /// Baut den Callback wie `baue_stream` — ohne `cpal`.
    pub(super) fn neu(aufbau: Aufbau) -> Self {
        let (befehle_tx, befehle_rx) = RingBuffer::<AudioBefehl>::new(BEFEHLSPUFFER);
        let (muell_tx, muell_rx) = RingBuffer::<Abfall>::new(64);
        let (mithoer_tx, mithoer_rx) = RingBuffer::<Mithoerring>::new(2);
        let telemetrie = Arc::new(Telemetrie::default());
        // Zwei Sekunden Aufnahmering: Die Sitzung leert ihn nach jedem Block.
        let (aufnahme_tx, aufnahme_rx) =
            RingBuffer::<f32>::new(aufbau.rate as usize * aufbau.geraet_kanaele * 2);
        let aufnahme_an = Arc::new(AtomicBool::new(false));
        let aufnahme_grenze = Arc::new(crate::audio::AufnahmeGrenze::default());
        let aufnahme_verworfen = Arc::new(AtomicU64::new(0));
        let (renderer, spieler) = schnitt::ringe();
        let beenden = Arc::new(AtomicBool::new(false));
        let ereignisleitung::Leitungsaufbau {
            dienst,
            empfaenger,
            audio_beendet,
            thread_ablage,
        } = ereignisleitung::starte(Arc::clone(&beenden))
            .expect("die Ereignisleitung ließ sich nicht starten");

        let mut cb = AudioCallback::neu(
            aufbau.rate as f32,
            aufbau.geraet_kanaele,
            befehle_rx,
            muell_tx,
            mithoer_rx,
            Arc::clone(&telemetrie),
            Some(spieler),
            Aufnahmeabgriff {
                puffer: aufnahme_tx,
                an: Arc::clone(&aufnahme_an),
                grenze: Arc::clone(&aufnahme_grenze),
                verworfen: Arc::clone(&aufnahme_verworfen),
            },
        )
        .mit_ereignissen(empfaenger);
        // Dieselbe halbe Sekunde Busblock wie im Betrieb.
        let bus_frames = (aufbau.rate as usize / 2).max(1);
        if aufbau.cue {
            cb = cb.mit_cue(
                Busziel::GleicherStream {
                    erster_kanal: CUE_ERSTER_KANAL,
                },
                bus_frames,
            );
        }
        if aufbau.booth {
            cb = cb.mit_booth(
                Busziel::GleicherStream {
                    erster_kanal: BOOTH_ERSTER_KANAL,
                },
                bus_frames,
            );
        }
        Self {
            aufbau,
            cb,
            leitung: Leitung {
                dienst,
                beenden,
                audio_beendet,
                thread_ablage,
            },
            befehle: befehle_tx,
            muell: muell_rx,
            _mithoer: mithoer_tx,
            aufnahme: aufnahme_rx,
            aufnahme_an,
            aufnahme_grenze,
            aufnahme_verworfen,
            renderer,
            schnitt_quelle: None,
            telemetrie,
        }
    }

    /// Der Mixer des Callbacks, zum Nachsehen in Selbsttests.
    pub(super) fn mixer(&mut self) -> &mut Mixer {
        self.cb.mixer_fuer_test()
    }

    /// Der Planungsdienst der Ereignisleitung.
    pub(super) fn ereignisdienst(&self) -> &EreignisDienst {
        &self.leitung.dienst
    }

    pub(super) fn befehle_im_ring(&self) -> usize {
        BEFEHLSPUFFER - self.befehle.slots()
    }

    /// Ein Block ohne jeden Frame: der Callback holt Befehle ab, es vergeht keine Zeit.
    pub(super) fn leerer_block(&mut self) {
        self.cb.fuelle(&mut []);
    }

    /// Ein Befehl in den Ring. Ein voller Ring ist ein Fehler im Test, kein Messwert.
    pub(super) fn sende(&mut self, befehl: AudioBefehl) {
        self.befehle
            .push(befehl)
            .expect("der Befehlsring ist voll — das Setup ist größer als BEFEHLSPUFFER");
    }

    /// Entsorgt, was der Callback zurückgegeben hat (verdrängte Tracks) — die Rolle des
    /// Steuer-Threads.
    fn muell_leeren(&mut self) {
        while self.muell.pop().is_ok() {}
    }

    /// Bringt Befehle in den Callback, ohne dass Zeit vergeht: Sie gehen in den Ring, und
    /// Null-Frame-Aufrufe von `fuelle` holen sie ab, bis der Ring leer ist.
    pub(super) fn befehle_anwenden(&mut self, befehle: impl IntoIterator<Item = AudioBefehl>) {
        for b in befehle {
            self.sende(b);
        }
        let mut runden = 0;
        while self.befehle_im_ring() > 0 {
            self.leerer_block();
            self.muell_leeren();
            runden += 1;
            assert!(runden < 10_000, "der Callback holt keine Befehle ab");
        }
    }

    /// Legt die Quelle des Schnitt-Abspielkopfs fest und füllt den Ring, so weit er reicht.
    /// Die Sitzung füllt ihn nach jedem Block nach — die Rolle des Renderer-Threads.
    pub(super) fn schnitt_quelle(&mut self, quelle: &Fixture) {
        assert_eq!(
            quelle.rate, self.aufbau.rate,
            "Schnittquelle und Sitzung haben verschiedene Raten"
        );
        self.schnitt_quelle = Some(SchnittQuelle {
            pcm: quelle.pcm.clone(),
            naechster_block: 0,
            epoche: 0,
        });
        self.schnitt_nachfuellen();
    }

    fn schnitt_nachfuellen(&mut self) {
        let Some(q) = self.schnitt_quelle.as_mut() else {
            return;
        };
        let frames = q.pcm.len() / 2;
        loop {
            let ab = q.naechster_block * BLOCK_FRAMES;
            if ab >= frames {
                break;
            }
            let Ok(mut block) = self.renderer.leer.pop() else {
                break;
            };
            let laenge = BLOCK_FRAMES.min(frames - ab);
            block.daten[..laenge * 2].copy_from_slice(&q.pcm[ab * 2..(ab + laenge) * 2]);
            block.ab = ab as u64;
            block.len = laenge;
            block.epoche = q.epoche;
            // `Block` hat kein `Debug`, also kein `expect` auf dem `Result`.
            if self.renderer.voll.push(block).is_err() {
                panic!("der Voll-Ring fasst so viele Blöcke, wie es gibt");
            }
            q.naechster_block += 1;
        }
    }

    /// Führt einen Lauf aus und gibt alle Abgriffe zurück.
    ///
    /// Die Eingriffe müssen nach Frame sortiert sein und höchstens
    /// [`BEFEHLE_JE_BLOCK`] Befehle tragen: Mehr würde der Callback erst im nächsten Block
    /// abholen, und das Ergebnis hinge vom Blockplan ab.
    pub(super) fn lauf(&mut self, lauf: Lauf<'_>) -> Aufnahme {
        let kanaele = self.aufbau.geraet_kanaele;
        for paar in lauf.eingriffe.windows(2) {
            assert!(
                paar[0].frame <= paar[1].frame,
                "Eingriffe nicht nach Frame sortiert"
            );
        }
        for e in &lauf.eingriffe {
            assert!(e.frame < lauf.frames, "Eingriff {} hinter dem Ende", e.name);
            assert!(
                e.befehle.len() <= BEFEHLE_JE_BLOCK,
                "Eingriff {} hat {} Befehle, der Callback holt {BEFEHLE_JE_BLOCK} je Block",
                e.name,
                e.befehle.len()
            );
        }
        let ereignisse: Vec<(usize, String)> = lauf
            .eingriffe
            .iter()
            .map(|e| (e.frame, e.name.clone()))
            .collect();
        let mut eingriffe: VecDeque<Eingriff> = lauf.eingriffe.into();

        self.cb.mixer_fuer_test().abgriff =
            Some(Box::new(Rekorder::neu(lauf.aktive_kanaele, lauf.frames)));
        self.aufnahme_an.store(true, Ordering::SeqCst);
        let herzschlag_vorher = self.telemetrie.herzschlag.load(Ordering::Relaxed);
        let verworfen_vorher = self.aufnahme_verworfen.load(Ordering::Relaxed);
        let unterlauf_vorher = self.renderer.stand.unterlauf.load(Ordering::Relaxed);

        let mut geraetepuffer = Vec::with_capacity(lauf.frames * kanaele);
        let mut dateipuffer = Vec::new();
        let mut bloecke = Vec::new();
        let mut puffer: Vec<f32> = Vec::new();
        let mut nicht_endlich = 0usize;
        let mut reduktion_max = 0.0f32;
        let mut master_messung = MasterTelemetrie::default();

        let mut pos = 0usize;
        while pos < lauf.frames {
            // Eingriffe, die auf diesem Frame liegen, gehen vor dem Block in den Ring.
            while eingriffe.front().is_some_and(|e| e.frame <= pos) {
                if let Some(eingriff) = eingriffe.pop_front() {
                    for b in eingriff.befehle {
                        self.sende(b);
                    }
                }
            }
            let bis_eingriff = eingriffe.front().map_or(lauf.frames, |e| e.frame);
            let nominell = lauf.blockplan.groesse(bloecke.len());
            let block = nominell.min(bis_eingriff - pos).min(lauf.frames - pos);
            bloecke.push(block);

            puffer.clear();
            puffer.resize(block * kanaele, f32::NAN);
            self.cb.fuelle(&mut puffer);
            nicht_endlich += puffer.iter().filter(|x| !x.is_finite()).count();
            geraetepuffer.extend_from_slice(&puffer);
            while let Ok(x) = self.aufnahme.pop() {
                dateipuffer.push(x);
            }
            let messung = self.telemetrie.master_ausgang();
            reduktion_max = reduktion_max.max(messung.reduktion);
            master_messung.vor_peak_max = master_messung.vor_peak_max.max(messung.vor_peak);
            master_messung.nach_peak_max = master_messung.nach_peak_max.max(messung.nach_peak);
            // Nicht `block`: So heißt in dieser Schleife die Blocklänge in Frames.
            let blockspitzen = messung.true_peak_block;
            master_messung.sample_peak_block_max = [
                master_messung.sample_peak_block_max[0].max(blockspitzen.sample_peak[0]),
                master_messung.sample_peak_block_max[1].max(blockspitzen.sample_peak[1]),
            ];
            master_messung.true_peak_block_max = [
                master_messung.true_peak_block_max[0].max(blockspitzen.true_peak[0]),
                master_messung.true_peak_block_max[1].max(blockspitzen.true_peak[1]),
            ];
            master_messung.gehalten = messung.true_peak_gehalten;
            master_messung.qualitaetswechsel_bloecke +=
                usize::from(messung.qualitaetswechsel_laeuft);
            master_messung.oversampling_aktiv = messung.oversampling_aktiv;
            master_messung.qualitaet = messung.qualitaet;
            self.muell_leeren();
            self.schnitt_nachfuellen();
            pos += block;
        }
        assert!(eingriffe.is_empty(), "nicht alle Eingriffe liefen");

        self.aufnahme_grenze.schalte_ab(&self.aufnahme_an);
        assert!(
            self.aufnahme_grenze
                .warte_auf_ruhe(std::time::Instant::now() + std::time::Duration::from_secs(1))
        );
        let rekorder = *self
            .cb
            .mixer_fuer_test()
            .abgriff
            .take()
            .expect("der Rekorder hing die ganze Zeit am Mixer");
        Aufnahme {
            aufbau: self.aufbau,
            frames: lauf.frames,
            geraetepuffer,
            dateipuffer,
            rekorder,
            bloecke,
            ereignisse,
            callbacks: self.telemetrie.herzschlag.load(Ordering::Relaxed) - herzschlag_vorher,
            aufnahme_verworfen: self.aufnahme_verworfen.load(Ordering::Relaxed) - verworfen_vorher,
            nicht_endlich,
            reduktion_max,
            master_messung,
            master_modus: self.telemetrie.master_ausgang().modus,
            schnitt_unterlauf: self.renderer.stand.unterlauf.load(Ordering::Relaxed)
                - unterlauf_vorher,
        }
    }
}

// ── Setup-Bausteine ─────────────────────────────────────────────────────────────────

/// Der Kanal mit dieser Nummer (0-basiert).
pub(super) fn deck(index: usize) -> DeckId {
    DeckId::neu(u8::try_from(index).expect("Kanalnummer")).expect("es gibt höchstens 16 Kanäle")
}

/// Die Befehle, die einen Kanal mit einer Quelle belegen und spielen lassen: laden, Fader auf
/// 0 dB (er startet auf −6 dB), Play.
pub(super) fn deck_spielt(index: usize, quelle: &Fixture) -> Vec<AudioBefehl> {
    let d = deck(index);
    vec![
        AudioBefehl::DeckLade(d, quelle.track()),
        AudioBefehl::DeckGainDb(d, 0.0),
        AudioBefehl::DeckPlay(d),
    ]
}

pub(super) fn kanaele_setzen(n: usize) -> AudioBefehl {
    AudioBefehl::KanaeleSetzen(u8::try_from(n).expect("Kanalzahl"))
}

/// Der Offline-Weg: derselbe Mixer, ohne Callback, ohne Ring, ohne Blockzuschnitt — ein
/// einziger Aufruf über die ganze Länge. Er bekommt dieselben Befehle wie die Sitzung und
/// dieselbe Masterstufe, die der Callback beim Bau setzt (Transparent). Stereo, verschachtelt.
pub(super) fn offline_ein_block(rate: u32, befehle: Vec<AudioBefehl>, frames: usize) -> Vec<f32> {
    let mut mixer = Mixer::neu(rate as f32);
    // Dieselbe ausdrückliche Vorgabe wie in `AudioCallback::neu`.
    let _ = mixer.befehl(AudioBefehl::MasterAusgang(
        Mastermodus::Transparent,
        1.0,
        Masterqualitaet::Standard,
    ));
    for b in befehle {
        let verdraengt = mixer.befehl(b);
        assert!(verdraengt.is_none(), "im Setup wird kein Track verdrängt");
    }
    let mut aus = vec![f32::NAN; frames * 2];
    mixer.rendere_mit_bussen_ereignissen(&mut aus, 2, None, None, None);
    aus
}
