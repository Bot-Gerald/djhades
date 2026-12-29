//! Der Audio-Pfad.
//!
//! Die Module `callback`, `engine` und `dsp` laufen im Echtzeit-Thread.
//! Diese Datei selbst nicht: sie baut auf, startet und überwacht.
//!
//! Zwei Regeln bestimmen den Aufbau: cpal-Aufrufe gehören auf einen dedizierten,
//! langlebigen Thread, niemals in eine tokio-Task (COM/STA-Problem, cpal-Issue
//! #1302). Und der Stream muss in einem Feld gehalten werden — fällt er aus dem
//! Geltungsbereich, verstummt der Ton sofort und lautlos.

/// Der Live-Abgriff: Messbilder der Summe und einer gewählten Quelle.
pub(crate) mod abgriff;
pub(crate) mod arrangementkanal;
mod aufnahmegrenze;
/// Der eigene Ausgang: ein Tonstrom, dessen Vorrat mit der Not wächst.
mod ausgang;
/// Nur Tests: was ein Block im Callback getan hat.
#[cfg(test)]
pub(crate) mod blockprobe;
/// Die Brücke zu einem zweiten Ausgang — Kopfhörer und Booth.
mod bus;
pub(crate) use aufnahmegrenze::AufnahmeGrenze;
mod callback;
mod dateivorschau;
/// Die Signalmathematik wird auch vom Deck gebraucht — deshalb crate-weit sichtbar,
/// aber nicht öffentlich.
pub(crate) mod dsp;
pub(crate) mod effektfolge;
/// Der Mikrofon-Eingang — der einzige Strom, der in die Engine hinein läuft.
/// Eigener Thread, eigene Uhr, eigene Zähler.
pub mod eingang;
mod engine;
#[cfg(all(test, windows))]
mod n1_standard_tests;
#[cfg(test)]
mod probe_tests;
#[cfg(test)]
mod umbau_tests;
pub(crate) use effektfolge::pruefe as pruefe_effektfolge;
pub(crate) use effektfolge::pruefe_echozeit as pruefe_effektfolge_echozeit;
pub(crate) use effektfolge::{
    EFFEKT_LIVE_PARAMETER, EFFEKT_LOSLASSEN, effekt_live_kennung, klingende_effekte,
    nur_werte as effekt_nur_werte, setze_effekt_live_wert,
};
pub use effektfolge::{
    EffektQuittung, EffektZiel, Effektfolge, MAX_KANAL_EFFEKTE, MAX_LIVE_EFFEKTE,
};
mod ereignisleitung;
pub(crate) mod gruppenstart;
/// Der Insert-Slot je Kanal. Wie `dsp` und `master` Echtzeit-Zone: keine
/// Allokation, kein Lock, kein Panic.
pub(crate) mod kanalfx;
pub(crate) mod klangbank;
/// Die Master-Kette am Summenpunkt.
pub(crate) mod master;
pub(crate) mod masterauftrag;
/// Der Mastermix — das zweite Renderziel des Exports: die Fläche durch den Master-Weg des Pults, mit dem
/// Zustand beim Start eingefroren. Analyse-Pfad, kein Callback-Code; er hält den einzigen Mixer ausserhalb
/// des Callbacks (siehe die Anmerkung an `Mixer` unten).
pub(crate) mod mastermix;
pub(crate) mod mustervorhoeren;
/// Das Ohr: die Summe fortlaufend mitgehört und neben dem Callback ausgewertet.
/// Analyse-Pfad — im Callback steht davon nur `callback::write_ear_block`.
pub(crate) mod ohr;
mod transfer;
pub(crate) use dateivorschau::DateivorschauSpieler;
pub(crate) use dateivorschau::{
    DATEIVORSCHAU_MAX_BYTES, DateivorschauStatus, GeprueftesVorhoerPcm,
};
/// Optionaler vierfacher Farbpfad fuer Saturator und Clipper.
pub(crate) mod oversampling;
/// Die Referenzaufnahme am Produktionsweg — nur Tests: Der echte Callback läuft
/// offline mit festem Input, explizitem Zustand und einem Ereignisplan, und ein
/// Rekorder schreibt die Abgriffe mit.
#[cfg(test)]
mod referenz;
#[cfg(test)]
pub(crate) use referenz::pult_referenz_pcm;
mod blendenbeleg;
pub(crate) mod deck_rest;
mod herkunft;
/// Was am Rechner klingt: der Ton aller anderen Programme. Eigener Faden, offen nur während der Aufnahme.
pub(crate) mod rechnerton;
mod reglermessung;
mod reglerprodukt;
pub mod schnitt;
/// Der Sendespeicher der Steuerseite: absolute Reglerwerte ersetzen einander, wo der Ring staut. Steuer-Pfad,
/// nie der Callback.
mod sendespeicher;
mod sequenzer;
mod streamwache;
mod systemlage;
mod telemetrie;
mod tonwerk;
pub use deck_rest::DeckRestMessung;
mod transport;
mod wiederaufbau;
/// Echtzeit-Zone wie `dsp`: keine Allokation, kein Lock, kein Panic.
mod zeitlinienclips;
#[cfg(test)]
pub use reglermessung::ReglerEnde;
pub use reglermessung::{ReglerBericht, ReglerQuittung};
#[cfg(test)]
pub use reglerprodukt::ReglerProduktEnde;
pub use reglerprodukt::ReglerProduktZeile;
pub use telemetrie::TransportMessung;
pub(crate) use wiederaufbau::{DeckWiederaufbauWunsch, WiederaufbauAnforderung};
pub(crate) use zeitlinienclips::{
    ClipEinstieg, ClipFenster, ClipHuelle, ClipInstanz, ZEITLINIEN_CLIP_BYTES_MAX,
    ZEITLINIEN_CLIP_FENSTER_MAX, ZEITLINIEN_CLIP_INSTANZEN_MAX, ZeitlinienClipbank, ZeitlinienPcm,
};
/// Lesende True-Peak-Schätzung hinter den drei Ausgangsstufen.
pub(crate) mod truepeak;

pub use dsp::rueckkopplung_aus_nachhall as dsp_rueckkopplung_aus_nachhall;
pub use dsp::sekunden_aus_beats as dsp_sekunden_aus_beats;
/// Die Griffe: Live-Effekte im Takt, solange man sie hält.
pub use dsp::{GRIFFE, Griff, GriffDruck, GriffOrt, GriffStart, TORMUSTER};
pub(crate) use engine::Abfall;
/// Der Mixer — nur für Tests ausserhalb des Audio-Pfads.
///
/// `muster::rechne` behauptet, offline dasselbe zu rechnen wie der Callback. Diese Behauptung ist nur zu
/// prüfen, indem man beide gegeneinander hält — und dafür muss der Prüfer an den Mixer herankommen.
#[cfg(test)]
pub(crate) use engine::Mixer;
pub(crate) use engine::{
    BOOTH_PEGEL_START_DB, CUE_MIX_START, CUE_PEGEL_START_DB, FADER_START_DB as DECK_START_GAIN_DB,
    SEQ_START_GAIN_DB, START_FREQUENZ_HZ as TESTTON_START_HZ,
    START_GAIN_DB as TESTTON_START_GAIN_DB,
};

/// Welcher Effekt im Master-Slot steckt.
///
/// Ein Slot und nicht zwei: Echo und Hall sind beides Send-Effekte am
/// selben Punkt der Kette, und zwei gleichzeitig sind kein Übergang mehr,
/// sondern Matsch. Der Typ wählt, welcher gefüttert wird — der andere klingt
/// aus, statt abgeschnitten zu werden.
#[derive(Debug, Clone, Copy, PartialEq, Eq, Default)]
pub enum Effekttyp {
    #[default]
    Echo,
    Hall,
}

pub use bus::{BOOTH_KANALPAAR, BusStand, BusWeg, CUE_KANALPAAR};
#[cfg(test)]
pub(crate) use callback::voller_aufnahmering_fuer_test;
pub use ereignisleitung::{
    AutomationsZiel, EreignisFehler, EreignisPosition, EreignisRouting, EreignisStandbild,
};
pub(crate) use ereignisleitung::{Warteantwort, Warteart};
pub use schnitt::{RendererSeite, SchnittStand};
/// Wie weit sich der Clip einer Stimme stimmen lässt, in Halbtönen.
pub use sequenzer::CLIP_TONHOEHE_MAX;
/// Nur Tests: der Schalter der Kontrolle „der Pegel eines Musters gleitet immer“.
#[cfg(test)]
pub(crate) use sequenzer::KLANG_GLEITET_IMMER;
/// Der Sequenzer selbst — für die zweite Instanz im Steuer-Pfad.
///
/// `pub(crate)` und nicht `pub`: Ausserhalb des Audio-Pfads wird er an genau
/// einer Stelle gebaut, nämlich in [`crate::muster::rechne`], das ein Muster
/// offline zu einer WAV rechnet. Derselbe Code, dieselben Zahlen — eine
/// zweite Klangerzeugung daneben wäre eine zweite Wahrheit über den Klang.
pub(crate) use sequenzer::Sequenzer;
/// Die Hades-Beatgeräte — Katalog und Befehlssätze, als Modul.
pub use sequenzer::geraete;
/// Die benannte Klangpalette — als Modul, nicht als Einzelnamen.
pub use sequenzer::presets;
pub use sequenzer::{
    ALT_SPURBREITE, AutoZiel, Automation, BREITE_MAX, CHOKE_GRUPPEN, HUMANIZE_MS_MAX,
    HUMANIZE_VELOCITY_MAX, KETTE_MAX, KLANG_PARAM_ZAHL, KlangParam, Klangart, MAX_NOTE,
    MAX_POLY_STIMMEN, MAX_STIMMEN, MESSWEGE, MIN_NOTE, MIX_RUECKWEGE, Messplatz, MixBefehl,
    MixKennung, MixReturn, MixSpurwert, RATCHET_MAX, RATCHET_VORGABE, SCHRITTE, SEQ_GRUNDPEGEL,
    SLOTS, STARTSPUREN, STIMME_MAX_DB, STIMME_MIN_DB, SUMME_PRESETS, SWING_MAX, SWING_VORGABE,
    SampleAusschnitt, Spurspeicher, Stimme, StimmenModus, VELOCITY_VORGABE, VORGABE_STIMMEN,
    ZUG_MAX_DB, ZUG_MIN_DB, clip_fuer_geraet, mix_kennung_aufloesen, mix_summe_vorgaben,
    stimme_faktor,
};
pub(crate) use sequenzer::{clubfahrt_bereich, clubfahrt_platz};
use telemetrie::{TaktAnlass, TaktWaechter};
pub use telemetrie::{Telemetrie, fehlercode, neuaufbaugrund};

use std::sync::atomic::{AtomicBool, AtomicU64, Ordering};
use std::sync::{Arc, Mutex, mpsc};
use std::time::{Duration, Instant};

use cpal::traits::{DeviceTrait, HostTrait, StreamTrait};
use rtrb::RingBuffer;
use tracing::{debug, error, info, warn};

use crate::commands::AudioBefehl;
use callback::{AudioCallback, Busziel};
use sendespeicher::Sendekern;

/// Platz im Befehls-Ringbuffer. Grosszügig: ein Regler, den jemand schnell zieht,
/// erzeugt viele Werte, und Verwerfen wäre hier unnötig.
///
/// `pub(crate)`, weil die Wiederherstellung nach einem Neuaufbau dagegen prüft
/// (`geraetewechsel.rs`).
pub(crate) const BEFEHLSPUFFER: usize = 16384;

/// Wieviel vom Befehlsring nur das Anhalten bekommt: ein 256stel der Kapazität — beim echten Ring (16 384) 64
/// Plätze, bei Ringen unter 256 Plätzen (die kleinen der Tests) keiner.
///
/// Alle anderen Befehle lassen die letzten Plätze frei; dort ist nur für das Anhalten Platz.
pub(crate) fn transport_reserve(kapazitaet: usize) -> usize {
    #[cfg(test)]
    if crate::ressourcen::mutanten::aktiv("reserve_aus") {
        return 0;
    }
    kapazitaet / 256
}

/// Ob ein Befehl die Reserve des Befehlsrings nutzen darf: jedes Anhalten. Das sind `DeckStop` und
/// `DeckPause`, dazu das, was sonst etwas weiterklingen ließe, wenn es den Ring nicht erreicht: `Seq(_, Stop)`
/// (der Sequenzer läuft weiter), `Seq(_, AlleNotenAus)` (Noten bleiben hängen — der Befehl, den der
/// Verbindungsabriss schickt) und `SchnittPlay(false)` (die Fläche spielt weiter).
///
/// Absichtlich nicht dabei: `SchnittPlay(true)`, `Seq(_, Start)` und `Seq(_, NoteAn)` — wer etwas anfängt,
/// kann es später noch einmal versuchen.
fn darf_reserve_nutzen(befehl: &AudioBefehl) -> bool {
    #[cfg(test)]
    if crate::ressourcen::mutanten::aktiv("reserve_nur_decks") {
        return matches!(befehl, AudioBefehl::DeckStop(_) | AudioBefehl::DeckPause(_));
    }
    matches!(
        befehl,
        AudioBefehl::DeckStop(_)
            | AudioBefehl::DeckStopBei(..)
            | AudioBefehl::DeckPause(_)
            | AudioBefehl::DeckTransportMarke(..)
            | AudioBefehl::DateivorschauStop
            | AudioBefehl::SchnittPlay(false)
            | AudioBefehl::Seq(
                _,
                crate::commands::SeqBefehl::Stop | crate::commands::SeqBefehl::AlleNotenAus
            )
    )
}

/// Was der Callback über seine Entsorgung zählt, gelesen im Steuerpfad. Die Zähler liegen in
/// `callback::ENTSORGUNG`. Prozessweit und monoton: Sie überleben einen Neuaufbau.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub(crate) struct EntsorgungsStand {
    pub gebremst: u64,
    pub muell_belegt_max: u32,
}

/// Liest die Zähler der Entsorgung (siehe [`EntsorgungsStand`]).
pub(crate) fn entsorgung_stand() -> EntsorgungsStand {
    EntsorgungsStand {
        gebremst: callback::ENTSORGUNG.gebremst.load(Ordering::Relaxed),
        muell_belegt_max: callback::ENTSORGUNG
            .muell_belegt_max
            .load(Ordering::Relaxed),
    }
}

/// Der Vorverstaerker des Mithoerens beim Start, in dB.
///
/// Dieselbe Zahl wie Kanalfader und Kopfhoerer: Wer den Schalter
/// umlegt, bekommt einen brauchbaren Pegel und keinen Schreck.
pub const MITHOEREN_START_DB: f32 = -6.0;

const WACHHUND_INTERVALL: Duration = Duration::from_millis(250);

/// Platz im Müllkanal für verdrängte Tracks.
///
/// Der Callback darf einen `Arc<TrackPuffer>` nicht fallen lassen — `drop` bei
/// Zählerstand 0 ruft den Allokator. Er schickt ihn stattdessen hierher, und der
/// Audio-Thread gibt ihn ausserhalb des Callbacks frei.
const MUELL_KAPAZITAET: usize = 64;

/// Fehler beim Aufbau des Audio-Pfads.
#[derive(Debug, thiserror::Error)]
pub enum AudioFehler {
    #[error("kein Standard-Ausgabegerät gefunden")]
    KeinGeraet,
    #[error("Gerätekonfiguration nicht lesbar: {0}")]
    Konfiguration(String),
    #[error("Sampleformat {0} wird nicht unterstützt — DJ HADES rechnet in f32")]
    Sampleformat(String),
    #[error("Stream liess sich nicht bauen: {0}")]
    StreamBau(String),
    #[error("Stream liess sich nicht starten: {0}")]
    StreamStart(String),
    #[error("Audio-Thread liess sich nicht starten: {0}")]
    Thread(String),
}

/// Fünf Auskünfte, für Cue und Booth Wort für Wort dieselben. Ein Bündel und
/// nicht zehn Felder am [`AudioHandle`]: Zehn gleichnamige Felder mit
/// vorangestelltem `cue_`/`booth_` wären dieselbe Wiederholung, nur
/// unsichtbar.
pub struct Busgriff {
    /// Gebaute Konfiguration; beobachtete Blöcke kommen aus seinem Stand.
    profil: Option<Geraeteprofil>,
    /// Auf welchem Weg dieser Bus zu seinem Gerät kommt.
    pub weg: BusWeg,
    /// Über welches Gerät er läuft. `None` heisst: keiner.
    pub geraet: Option<String>,
    /// Ein zweiter Ausgang, der nicht kommt, darf nicht die Musik
    /// mitnehmen — also läuft die Engine weiter und sagt, was los ist.
    pub fehler: Option<String>,
    /// Unter- und Überläufe seines Rings, plus die Latenz seines Geräts.
    pub stand: Arc<BusStand>,
    /// Wie viele Frames der Ring vorhält, bevor der eigene Stream anläuft.
    /// Zusammen mit der gemessenen Gerätelatenz ergibt das seine Latenz.
    pub ziel_frames: usize,
}

impl Busgriff {
    pub fn geraet_id(&self) -> Option<&str> {
        self.profil.as_ref().and_then(|p| p.endpunkt_id.as_deref())
    }

    /// Was diesem Weg jetzt fehlt: die Absage vom Bau, oder sein Gerät ist im Betrieb verschwunden.
    pub fn stoerung(&self) -> Option<String> {
        self.fehler.clone().or_else(|| {
            self.stand.ausgefallen.load(Ordering::Acquire).then(|| {
                format!(
                    "{} ist weg. Anlage und Aufnahme laufen weiter; der Weg kommt zurück, sobald das Gerät wieder da ist \
                     und weder Aufnahme noch Stück läuft.",
                    self.geraet.as_deref().unwrap_or("Das Gerät")
                )
            })
        })
    }
}

impl Default for Busgriff {
    fn default() -> Self {
        Self {
            profil: None,
            weg: BusWeg::Aus,
            geraet: None,
            fehler: None,
            stand: Arc::new(BusStand::default()),
            ziel_frames: 0,
        }
    }
}

/// Die Callbackseite der Ereignisleitung an einem gerätelosen Testgriff
/// ([`AudioHandle::fuer_test_mit_planung`]). Fällt sie, endet der Dienstthread wie nach einem echten Streamende.
#[cfg(test)]
pub(crate) struct PlanungImTest {
    leitung: ereignisleitung::EreignisEmpfaenger,
    /// So viele Frames hat [`Self::spiele_bis`] schon gespielt.
    frame: u64,
    beenden: Arc<AtomicBool>,
    audio_beendet: Arc<AtomicBool>,
    thread_ablage: Arc<Mutex<Option<std::thread::JoinHandle<()>>>>,
}

#[cfg(test)]
impl PlanungImTest {
    /// Vor jedem Block steht der Vorlauf wieder.
    pub(crate) fn spiele_bis(&mut self, bis: u64) -> Vec<(u64, u8)> {
        let mut gehoert = Vec::new();
        while self.frame < bis {
            let frist = std::time::Instant::now() + std::time::Duration::from_secs(5);
            while !self.leitung.vorlauf_steht() && std::time::Instant::now() < frist {
                std::thread::sleep(std::time::Duration::from_millis(1));
            }
            let frames = (bis - self.frame).min(256);
            self.leitung
                .hoere_block(frames as u32, |frame, ton| gehoert.push((frame, ton)));
            self.frame += frames;
        }
        gehoert
    }

    /// Ein Block ohne auf den Vorlauf zu warten: So läuft der Callback am Gerät auch dann, wenn nichts klingt. Nach einem
    /// Stopp gibt erst er die Pakete des alten Laufs zurück; steht er, bekommt der nächste Lauf keinen Vorlauf.
    pub(crate) fn ein_block(&mut self) {
        self.leitung.hoere_block(256, |_, _| {});
        self.frame += 256;
    }
}

#[cfg(test)]
impl Drop for PlanungImTest {
    fn drop(&mut self) {
        ereignisleitung::audio_ist_beendet(&self.audio_beendet, &self.beenden, &self.thread_ablage);
    }
}

/// Fällt er, endet erst der Callback, dann der Planungsdienst — die Reihenfolge eines echten Streamendes.
#[cfg(test)]
pub(crate) struct CallbackImTest {
    cb: Option<AudioCallback>,
    muell: rtrb::Consumer<Abfall>,
    ohr: rtrb::Consumer<f32>,
    beenden: Arc<AtomicBool>,
    audio_beendet: Arc<AtomicBool>,
    thread_ablage: Arc<Mutex<Option<std::thread::JoinHandle<()>>>>,
}

#[cfg(test)]
impl CallbackImTest {
    /// Ein Block wie von cpal gerufen.
    pub(crate) fn fuelle(&mut self, aus: &mut [f32]) {
        if let Some(cb) = self.cb.as_mut() {
            cb.fuelle(aus);
        }
    }

    /// Was der Wachhund täte: Müllring und Ohr leeren. Nie im gemessenen Block rufen.
    pub(crate) fn raeume(&mut self) {
        while self.muell.pop().is_ok() {}
        while self.ohr.pop().is_ok() {}
    }

    /// Ob der Planungsdienst seinen Vorlauf nachgefüllt hat.
    pub(crate) fn vorlauf_steht(&self) -> bool {
        self.cb.as_ref().is_none_or(AudioCallback::vorlauf_steht)
    }

    pub(crate) fn mixer(&mut self) -> &mut Mixer {
        self.cb
            .as_mut()
            .expect("der Callback lebt bis zum Ende des Prüfaufbaus")
            .mixer_fuer_test()
    }
}

#[cfg(test)]
impl Drop for CallbackImTest {
    fn drop(&mut self) {
        drop(self.cb.take());
        ereignisleitung::audio_ist_beendet(&self.audio_beendet, &self.beenden, &self.thread_ablage);
    }
}

/// Der Griff, mit dem der Steuer-Pfad den Audio-Thread bedient.
pub struct AudioHandle {
    /// Der Sendeweg: der `rtrb`-Sender samt Sendespeicher unter einer Sperre.
    ///
    /// Der `rtrb`-Sender ist Single-Producer, mehrere WebSocket-Verbindungen könnten aber gleichzeitig senden
    /// wollen. Der Mutex serialisiert sie.
    kern: Arc<Sendekern>,
    befehle_gesendet: AtomicU64,
    telemetrie: Arc<Telemetrie>,
    beenden: Arc<AtomicBool>,
    ereignisse: Option<ereignisleitung::EreignisDienst>,
    geraet: String,
    geraet_id: Option<String>,
    backend: String,
    sampleformat: String,
    stream_generation: u64,
    /// Vor Veröffentlichung einmalig gesetzter Sollbeleg. Bleibt auch bei
    /// Fristablauf erhalten; der Callback besitzt ausschließlich das Atomic.
    wiederaufbau: Option<WiederaufbauAnforderung>,
    pufferwahl: String,
    /// Ob das laufende Gerät das gewünschte ist.
    wunsch_erfuellt: bool,
    stumm: bool,

    /// Der Lese-Griff des Aufnahmepuffers.
    ///
    /// Liegt hier und wandert beim Start in den Schreib-Thread. Danach kommt
    /// er zurück — so bleibt der Ringbuffer über die ganze Laufzeit derselbe.
    pub aufnahme_puffer: Mutex<Option<rtrb::Consumer<f32>>>,
    /// Schaltet den Abgriff im Callback ein und aus.
    pub aufnahme_an: Arc<AtomicBool>,
    pub(crate) aufnahme_grenze: Arc<AufnahmeGrenze>,
    pub aufnahme_verworfen: Arc<AtomicU64>,
    pub abtastrate: u32,
    /// Der Weg, auf dem der Monitor-Ring zum Callback geht.
    ///
    /// Mutex aus demselben Grund wie beim Befehlssender darueber: Der
    /// `rtrb`-Sender ist Single-Producer, mehrere Verbindungen koennten
    /// gleichzeitig mithoeren wollen. Er liegt auf der Steuer-Seite; der
    /// Callback sieht ihn nie.
    mithoer_sender: Mutex<rtrb::Producer<eingang::Mithoerring>>,
    pub kanaele: u16,
    /// Gleich [`AudioHandle::kanaele`] — ausser wenn Cue oder Booth auf einem eigenen
    /// Kanalpaar desselben Streams liegen: Dann ist der Gerätepuffer vier- oder
    /// sechskanalig, die Aufnahme aber zweikanalig. Kopfhörer- und Monitorweg gehören
    /// nicht in die Aufnahme.
    pub aufnahme_kanaele: u16,

    /// Der Kopfhörerweg.
    cue: Busgriff,
    /// Der Booth-Weg — dieselben fünf Auskünfte.
    booth: Busgriff,
    /// Der Mikrofon-Eingang.
    ///
    /// Hinter einem `Mutex` und nicht als nacktes Feld, weil er als einziger Strom im
    /// Betrieb ausgetauscht wird, ohne dass die Ausgabe davon erfährt: `setMicDevice`
    /// ersetzt genau diesen Inhalt. Der Kopfhörer kann das nicht — er hängt am selben
    /// Callback wie die Anlage, und ein Wechsel baut dort alles neu.
    pub mikro: Mutex<eingang::Mikrofon>,
    /// Die Renderer-Seite der Schnitt-Ringe. Der Renderer-Thread nimmt sie sich beim
    /// Start.
    pub schnitt_renderer: Mutex<Option<RendererSeite>>,
    /// Was der Abspielkopf meldet - Position, Epoche, Unterlauf.
    pub schnitt_stand: Arc<SchnittStand>,
    /// Der Stand des Ohrs. `None` heisst: Es hört niemand mit — `HADES_OHR=0`, der Faden liess sich
    /// nicht starten, oder dies ist ein Griff ohne Gerät.
    ear: Option<Arc<ohr::EarState>>,
    /// Der Live-Abgriff. `None`: Sein Faden ließ sich nicht starten, oder dies ist ein Griff ohne Gerät.
    abgriff: Option<Arc<abgriff::Abgriff>>,
}

impl AudioHandle {
    /// Der Live-Abgriff, sofern es ihn gibt.
    pub(crate) fn abgriff(&self) -> Option<&Arc<abgriff::Abgriff>> {
        self.abgriff.as_ref()
    }

    /// Der Stand des Ohrs, sofern eines mithört.
    pub(crate) fn ear(&self) -> Option<&Arc<ohr::EarState>> {
        self.ear.as_ref()
    }

    /// Gibt einem Griff ohne Gerät ein Ohr — nur Tests: Die Route `/ohr` lässt sich so prüfen, ohne
    /// einen Stream zu bauen. Im Betrieb entsteht das Ohr ausschliesslich in [`starte_mit_endpunkten`].
    #[cfg(test)]
    pub(crate) fn with_ear_for_test(mut self, ear: Arc<ohr::EarState>) -> Self {
        self.ear = Some(ear);
        self
    }

    /// Schickt einen Befehl an den Audio-Thread.
    ///
    /// War der Ringbuffer voll, ist der Befehl verloren — das ist gewollt: warten
    /// dürfte hier niemand.
    ///
    /// Ein Ereignis oder eine Transaktion leert den Speicher zuerst.
    pub fn sende(&self, befehl: impl Into<AudioBefehl>) -> bool {
        let befehl = befehl.into();
        // Die Zeitmarken und die Reserve für das Anhalten stehen im Sendekern (`sendespeicher::Sender::schiebe`):
        // Dort sind sie mit dem Weg in den Ring verbunden, den auch der Speicher benutzt.
        let nummer = self.befehle_gesendet.fetch_add(1, Ordering::Relaxed);
        match self.kern.sende(befehl, nummer) {
            Some(true) => true,
            Some(false) => {
                self.telemetrie
                    .verworfene_befehle
                    .fetch_add(1, Ordering::Relaxed);
                false
            }
            None => {
                // Der Mutex ist vergiftet: ein anderer Thread ist beim Senden
                // gestorben. Der Audio-Thread läuft davon unbeeindruckt weiter.
                error!("Befehlskanal vergiftet, Befehl verworfen");
                false
            }
        }
    }

    pub(crate) fn reglermessung_start_own(&self, sitzung: u32) -> bool {
        self.kern
            .reglermessung_start_own(self.stream_generation, sitzung)
    }
    pub(crate) fn reglermessung_ende_own(&self, sitzung: u32) -> bool {
        self.kern
            .reglermessung_ende_own(self.stream_generation, sitzung)
    }
    pub(crate) fn reglerbericht_own(&self, sitzung: u32) -> Option<ReglerBericht> {
        self.kern
            .regler
            .gehoert(self.stream_generation, sitzung)
            .then(|| self.kern.regler.lies())
    }
    pub(crate) fn reglermessung_abbruch_own(&self, sitzung: u32) {
        self.kern.reglermessung_abbruch_own(sitzung);
    }

    pub(crate) fn sende_regler_mit_own_beleg(
        &self,
        befehl: AudioBefehl,
        sitzung: u32,
        id: u32,
    ) -> Option<(bool, Option<ReglerQuittung>)> {
        let nummer = self.befehle_gesendet.fetch_add(1, Ordering::Relaxed);
        let ergebnis = self
            .kern
            .sende_mit_own_beleg(befehl, nummer, Some((sitzung, id)));
        match ergebnis {
            Some((false, _)) => {
                self.telemetrie
                    .verworfene_befehle
                    .fetch_add(1, Ordering::Relaxed);
            }
            None => {
                error!("Befehlskanal vergiftet, Befehl verworfen");
            }
            _ => {}
        }
        ergebnis
    }

    /// Individueller Produktbeleg; ohne freien Belegplatz wird nichts eingereiht.
    pub(crate) fn sende_regler_verfolgt(
        &self,
        befehl: AudioBefehl,
        sitzung: u32,
        id: u32,
    ) -> Option<(bool, Option<ReglerQuittung>)> {
        let nummer = self.befehle_gesendet.fetch_add(1, Ordering::Relaxed);
        let ergebnis = self
            .kern
            .sende_produkt(befehl, nummer, self.stream_generation, sitzung, id);
        match ergebnis {
            Some((false, _)) => {
                self.telemetrie
                    .verworfene_befehle
                    .fetch_add(1, Ordering::Relaxed);
            }
            None => {
                error!("Befehlskanal vergiftet, Befehl verworfen");
            }
            _ => {}
        }
        ergebnis
    }
    pub(crate) fn reglerprodukt_holen_own(&self, sitzung: u32) -> Vec<ReglerProduktZeile> {
        self.kern.produkt_hole(self.stream_generation, sitzung)
    }
    pub(crate) fn reglerprodukt_verbindung_ende(&self, sitzung: u32) {
        self.kern.produkt_verbindung_ende(sitzung);
    }

    /// Reiht mehrere zusammengehörige Befehle vollständig oder gar nicht ein.
    ///
    /// Der freie Platz und alle Pushes liegen unter demselben Producer-Mutex. Der Audio-Callback kann
    /// währenddessen nur Elemente entnehmen und damit weiteren Platz schaffen.
    pub fn sende_alle(&self, befehle: Vec<AudioBefehl>) -> bool {
        if befehle.is_empty() {
            return true;
        }
        let anzahl = u64::try_from(befehle.len()).unwrap_or(u64::MAX);
        let verworfen = u32::try_from(befehle.len()).unwrap_or(u32::MAX);
        let erster = self.befehle_gesendet.fetch_add(anzahl, Ordering::Relaxed);
        match self.kern.sende_alle(befehle, erster) {
            Some(true) => true,
            Some(false) => {
                self.telemetrie
                    .verworfene_befehle
                    .fetch_add(verworfen, Ordering::Relaxed);
                false
            }
            None => {
                error!("Befehlskanal vergiftet, Befehlsstapel verworfen");
                false
            }
        }
    }

    /// Nur am noch unveröffentlichten neuen Handle: ganze Folge samt Endmarke
    /// einreihen. Eine Ablehnung lässt den bisherigen Audiostream unberührt.
    pub(crate) fn sende_wiederaufbau(
        &mut self,
        decks: [DeckWiederaufbauWunsch; crate::deck::MAX_KANAELE],
        mut befehle: Vec<AudioBefehl>,
    ) -> Result<(), String> {
        if self.stream_generation == 0 || self.wiederaufbau.is_some() {
            return Err("Wiederaufbau braucht einen neuen eindeutigen Audiostream".into());
        }
        befehle.push(AudioBefehl::WiederaufbauMarke(self.stream_generation));
        if !self.sende_alle(befehle) {
            return Err("Wiederaufbau nicht eingereiht: Befehlspuffer voll oder Sender ausgefallen; bisheriger Stream bleibt erhalten".into());
        }
        self.wiederaufbau = Some(WiederaufbauAnforderung {
            stream_generation: self.stream_generation,
            decks,
        });
        Ok(())
    }

    pub(crate) fn wiederaufbau_offen(&self) -> Option<WiederaufbauAnforderung> {
        self.wiederaufbau.filter(|a| {
            !a.bestaetigt(
                self.stream_generation,
                self.telemetrie
                    .wiederaufbau_angewendet
                    .load(Ordering::Acquire),
            )
        })
    }

    /// Ein besitzfreies Schnittpaket plus sein tatsächliches Sendekern-Ticket.
    pub(crate) fn sende_schnitt(&self, befehle: Vec<AudioBefehl>) -> Option<SchnittQuittung> {
        let anzahl = u64::try_from(befehle.len()).ok()?;
        let erster = self.befehle_gesendet.fetch_add(anzahl, Ordering::Relaxed);
        match self.kern.sende_schnitt(befehle, erster) {
            Some(nummer) => Some(SchnittQuittung {
                nummer,
                stream_generation: self.stream_generation,
            }),
            None => {
                self.telemetrie
                    .verworfene_befehle
                    .fetch_add(u32::try_from(anzahl).unwrap_or(u32::MAX), Ordering::Relaxed);
                None
            }
        }
    }

    /// Der Dienst plant danach selbsttaetig weiter; dieser Aufruf gehoert nie in den
    /// Callback.
    ///
    /// Das Routing ist explizit und fest: Nur hier eingetragene Handles duerfen
    /// Automation auf DSP-Regler anwenden. Im WS-Empfang, bevor der Auftrag auf
    /// Broker/Projektuebersetzung wartet.
    pub fn reserviere_ereignisauftrag(&self) -> Result<EreignisAuftrag, EreignisFehler> {
        let nummer = self
            .kern
            .reserviere_planauftrag()
            .ok_or(EreignisFehler::TransportUeberlastet)?;
        Ok(EreignisAuftrag {
            nummer,
            stream_generation: self.stream_generation,
        })
    }

    /// Vor und nach der Uebersetzung pruefen; echte Streamgenerationen sind
    /// pro Prozess eindeutig und werden nie wiederverwendet.
    pub fn pruefe_ereignisauftrag(&self, auftrag: EreignisAuftrag) -> Result<(), EreignisFehler> {
        if auftrag.stream_generation == self.stream_generation {
            Ok(())
        } else {
            Err(EreignisFehler::Ueberholt)
        }
    }

    /// Fertige, budgetierte Stereo-Vorschau mit dem vor dem Worker reservierten Ticket.
    pub(crate) fn starte_dateivorschau_mit_nummer(
        &self,
        spieler: Box<DateivorschauSpieler>,
        auftrag: EreignisAuftrag,
    ) -> Result<Arc<DateivorschauStatus>, EreignisFehler> {
        self.pruefe_ereignisauftrag(auftrag)?;
        let status = spieler.status();
        if !self.kern.vorschau_setzen(Some(spieler), auftrag.nummer) {
            return Err(EreignisFehler::TransportUeberlastet);
        }
        Ok(status)
    }

    pub(crate) fn stoppe_dateivorschau_geordnet(&self) -> Result<EreignisAuftrag, EreignisFehler> {
        let nummer = self
            .kern
            .vorschau_sperren()
            .ok_or(EreignisFehler::TransportUeberlastet)?;
        Ok(EreignisAuftrag {
            nummer,
            stream_generation: self.stream_generation,
        })
    }

    /// Nur das Stop-Ticket räumt Besitz; eine neuere Vorschau bleibt bestehen.
    pub(crate) fn entferne_dateivorschau_mit_nummer(
        &self,
        stop: EreignisAuftrag,
    ) -> Result<(), EreignisFehler> {
        self.pruefe_ereignisauftrag(stop)?;
        if !self.kern.vorschau_setzen(None, stop.nummer) {
            return Err(EreignisFehler::TransportUeberlastet);
        }
        Ok(())
    }

    #[cfg(test)]
    pub fn aktiviere_ereignisplanung_mit_nummer(
        &self,
        adresse: u8,
        planner: crate::projekt::planung::BlockPlanner,
        routing: EreignisRouting,
        auftrag: EreignisAuftrag,
    ) -> Result<u32, EreignisFehler> {
        let epoche = self.bereite_ereignisplanung_vor(adresse, planner, routing, auftrag)?;
        if !self.kern.plan_freigeben(adresse, epoche, auftrag.nummer) {
            // Die unbekannte Epoche bleibt im Callback gesperrt. Dienst besitzt die Puffer.
            return Err(EreignisFehler::TransportUeberlastet);
        }
        Ok(epoche)
    }

    /// Aktivieren mit nahtlosem Tausch: Klingt an der Adresse schon ein Plan, setzt der neue dessen Lauf fort —
    /// dieselbe Stelle, dieselbe Epoche, klingende Stimmen bleiben. `Ok((epoche, true))` heißt: übernommen. Sonst
    /// (`false`) ist es die Aktivierung von [`Self::aktiviere_ereignisplanung_mit_nummer`], mit neuer Epoche und
    /// Freigabe über den Ring.
    pub fn tausche_ereignisplanung_nahtlos(
        &self,
        adresse: u8,
        planner: crate::projekt::planung::BlockPlanner,
        routing: EreignisRouting,
        auftrag: EreignisAuftrag,
    ) -> Result<(u32, bool), EreignisFehler> {
        if transport::seqadresse(adresse).is_none() {
            return Err(EreignisFehler::Adresse(adresse));
        }
        let dienst = self
            .ereignisse
            .as_ref()
            .ok_or(EreignisFehler::DienstBeendet)?;
        self.pruefe_ereignisauftrag(auftrag)?;
        let (epoche, uebernommen) =
            dienst.aktiviere_nahtlos(adresse, planner, routing, auftrag.nummer)?;
        if !self.kern.plan_freigeben(adresse, epoche, auftrag.nummer) && !uebernommen {
            // Die unbekannte Epoche bleibt im Callback gesperrt. Dienst besitzt die Puffer.
            return Err(EreignisFehler::TransportUeberlastet);
        }
        Ok((epoche, uebernommen))
    }

    /// Ein Auftrag für die nächste Taktgrenze: Der klingende Plan der Adresse läuft weiter, der neue setzt auf
    /// seiner Eins ein. Keine Freigabe über den Ring: Die Epoche klingt schon und bleibt. Gehört nie in den Callback.
    pub(crate) fn stelle_ereignisplanung_an(
        &self,
        adresse: u8,
        planner: crate::projekt::planung::BlockPlanner,
        routing: EreignisRouting,
        auftrag: EreignisAuftrag,
        art: Warteart,
    ) -> Result<Warteantwort, EreignisFehler> {
        if transport::seqadresse(adresse).is_none() {
            return Err(EreignisFehler::Adresse(adresse));
        }
        let dienst = self
            .ereignisse
            .as_ref()
            .ok_or(EreignisFehler::DienstBeendet)?;
        self.pruefe_ereignisauftrag(auftrag)?;
        dienst.warte(adresse, planner, routing, auftrag.nummer, art)
    }

    /// Nimmt an dieser Adresse weg, was auf eine Taktgrenze wartet und älter ist als `auftrag`. Der klingende Plan
    /// bleibt. Wartet nicht auf den Planungsdienst.
    pub(crate) fn verwirf_wartende_ereignisplanung(&self, adresse: u8, auftrag: EreignisAuftrag) {
        if let Some(dienst) = self.ereignisse.as_ref() {
            dienst.verwirf_wartenden(adresse, auftrag.nummer);
        }
    }

    /// Lässt die Takte zwischen zwei Ticks der klingenden Folge kreisen, oder sie mit `None` weiterlaufen.
    pub(crate) fn setze_kreis(
        &self,
        adresse: u8,
        bereich: Option<(i64, i64)>,
    ) -> Result<(), EreignisFehler> {
        self.ereignisse
            .as_ref()
            .ok_or(EreignisFehler::DienstBeendet)?
            .setze_kreis(adresse, bereich)
    }

    /// Wer an dieser Adresse auf eine Taktgrenze wartet (seine Kennung) und wie viele Takte noch.
    pub(crate) fn wartende_ereignisplanung(&self, adresse: u8) -> Option<(u64, f64)> {
        self.ereignisse.as_ref()?.stand().wartender(adresse)
    }

    /// Die erste Hälfte einer Aktivierung: Der Planungsdienst installiert die Zeitlinie und füllt ihren Vorlauf,
    /// ihre Epoche bleibt im Callback gesperrt — bis zu einer Freigabe klingt nichts davon.
    ///
    /// Hier fallen die Absagen, die eine Aktivierung haben kann (überholt von einem neueren Halt, Zeitüberschreitung,
    /// Planungsfehler, Dienst beendet). Wer vor der Freigabe noch etwas mitschicken muss — das Klangladen seinen
    /// Stapel —, ruft danach [`Self::sende_alle_und_gib_plan_frei`]; alle anderen nehmen
    /// [`Self::aktiviere_ereignisplanung_mit_nummer`].
    pub fn bereite_ereignisplanung_vor(
        &self,
        adresse: u8,
        planner: crate::projekt::planung::BlockPlanner,
        routing: EreignisRouting,
        auftrag: EreignisAuftrag,
    ) -> Result<u32, EreignisFehler> {
        if transport::seqadresse(adresse).is_none() {
            return Err(EreignisFehler::Adresse(adresse));
        }
        let dienst = self
            .ereignisse
            .as_ref()
            .ok_or(EreignisFehler::DienstBeendet)?;
        self.pruefe_ereignisauftrag(auftrag)?;
        dienst.aktiviere_mit_routing(adresse, planner, routing, auftrag.nummer)
    }

    /// Die zweite Hälfte mit Gepäck: ein Befehlsstapel und die Freigabe der vorbereiteten Epoche —
    /// vollständig oder gar nicht, in dieser Reihenfolge im Ring.
    ///
    /// `Err(Ueberholt)`: Der Auftrag gehört zu einem anderen Stream. `Err(TransportUeberlastet)`.
    pub fn sende_alle_und_gib_plan_frei(
        &self,
        befehle: Vec<AudioBefehl>,
        adresse: u8,
        epoche: u32,
        auftrag: EreignisAuftrag,
    ) -> Result<(), EreignisFehler> {
        self.pruefe_ereignisauftrag(auftrag)?;
        let anzahl = u64::try_from(befehle.len()).unwrap_or(u64::MAX);
        let verworfen = u32::try_from(befehle.len()).unwrap_or(u32::MAX);
        let erster = self.befehle_gesendet.fetch_add(anzahl, Ordering::Relaxed);
        match self.kern.sende_alle_mit_planfreigabe(
            befehle,
            erster,
            adresse,
            epoche,
            auftrag.nummer,
        ) {
            Some(true) => Ok(()),
            Some(false) => {
                self.telemetrie
                    .verworfene_befehle
                    .fetch_add(verworfen, Ordering::Relaxed);
                Err(EreignisFehler::TransportUeberlastet)
            }
            None => {
                error!("Befehlskanal vergiftet, Klangstapel und Planfreigabe verworfen");
                Err(EreignisFehler::TransportUeberlastet)
            }
        }
    }

    /// Der Blick vor der ersten Hälfte: Ob ein Stapel aus `anzahl` Befehlen samt seiner Planfreigabe
    /// jetzt in den Ring passte. Wer hier schon keinen Platz hat, sagt ab, bevor der Planungsdienst die
    /// laufende Zeitlinie der Adresse ersetzt. Kein Versprechen für den Zug danach.
    pub fn hat_platz_fuer_stapel_mit_planfreigabe(&self, anzahl: usize) -> bool {
        self.kern.platz_fuer_planfreigabe(anzahl).unwrap_or(false)
    }

    /// Die erste Hälfte zurücknehmen: Blieb die Freigabe aus, hält der Planungsdienst eine Zeitlinie, die nie
    /// klingen wird. Der Auftrag, der sie installiert hat, nimmt sie hier wieder weg.
    ///
    /// Kein neuer Halt, keine neue Nummer: Wer nach diesem Auftrag reserviert hat, wird nicht überholt.
    pub fn verwirf_vorbereitete_ereignisplanung(
        &self,
        adresse: u8,
        auftrag: EreignisAuftrag,
    ) -> Result<(), EreignisFehler> {
        if transport::seqadresse(adresse).is_none() {
            return Err(EreignisFehler::Adresse(adresse));
        }
        let dienst = self
            .ereignisse
            .as_ref()
            .ok_or(EreignisFehler::DienstBeendet)?;
        self.pruefe_ereignisauftrag(auftrag)?;
        dienst.verwirf_vorbereitete(adresse, auftrag.nummer)
    }

    /// Gibt die Zeitlinie frei.
    pub fn deaktiviere_ereignisplanung(&self, adresse: u8) -> Result<(), EreignisFehler> {
        if transport::seqadresse(adresse).is_none() {
            return Err(EreignisFehler::Adresse(adresse));
        }
        let dienst = self
            .ereignisse
            .as_ref()
            .ok_or(EreignisFehler::DienstBeendet)?;
        let nummer = self
            .kern
            .plan_sperren(adresse)
            .ok_or(EreignisFehler::TransportUeberlastet)?;
        dienst.deaktiviere_geordnet(adresse, nummer)
    }

    /// Nur im Testbau: Ob der Planungsdienst an dieser Adresse eine Zeitlinie hält (auch eine gesperrte).
    #[cfg(test)]
    pub(crate) fn plant_an(&self, adresse: u8) -> bool {
        self.ereignisse
            .as_ref()
            .is_some_and(|dienst| dienst.stand().plant(adresse))
    }

    /// Momentaufnahme des lockfreien Planpfads fuer Diagnose und UI.
    pub fn ereignisstand(&self) -> Option<EreignisStandbild> {
        self.ereignisse
            .as_ref()
            .map(|dienst| dienst.stand().standbild())
    }

    /// Die gemeinsamen Messwerte.
    pub fn telemetrie(&self) -> &Arc<Telemetrie> {
        &self.telemetrie
    }

    /// Name des benutzten Ausgabegeräts.
    pub fn geraet(&self) -> &str {
        &self.geraet
    }

    pub fn geraet_id(&self) -> Option<&str> {
        self.geraet_id.as_deref()
    }

    /// Identität des tatsächlich gebauten Streams ohne Kopie der Profilstrings.
    pub(crate) fn stream_generation(&self) -> u64 {
        self.stream_generation
    }

    /// Gebaute Streamkonfiguration und tatsächlich beobachtete Blockgrößen.
    /// Die Konfiguration beschreibt keinen Windows-Hardwaremix und keine
    /// zugesicherte Latenz. Vor dem ersten Callback bleiben Min/Max unbekannt.
    pub fn geraeteprofil(&self) -> Geraeteprofil {
        let t = &self.telemetrie;
        let min = t.puffer_min_frames.load(Ordering::Relaxed);
        let max = t.puffer_max_frames.load(Ordering::Relaxed);
        Geraeteprofil {
            endpunkt_id: self.geraet_id.clone(),
            backend: self.backend.clone(),
            sampleformat: self.sampleformat.clone(),
            stream_generation: self.stream_generation,
            abtastrate: self.abtastrate,
            kanaele: self.kanaele,
            pufferwahl: self.pufferwahl.clone(),
            puffer_frames: t.puffer_frames.load(Ordering::Relaxed),
            puffer_min_frames: (min > 0).then_some(min),
            puffer_max_frames: (max > 0).then_some(max),
            format_bestaetigt: t.format_bestaetigt.load(Ordering::Acquire),
            stumm: stumm_gemeldet(self.stumm),
            echtzeit_verweigert: Some(echtzeit_gemeldet(&t.echtzeit_verweigert, &t.letzter_fehler)),
        }
    }

    /// Die Oberfläche braucht sie, um zu wissen, ob sie „Kanal 3/4 desselben Geräts"
    /// überhaupt anbieten darf.
    pub fn geraete_kanaele(&self) -> u16 {
        self.kanaele
    }

    /// Ob das laufende Gerät das gewünschte ist.
    pub fn wunsch_erfuellt(&self) -> bool {
        self.wunsch_erfuellt
    }

    /// Der Kopfhörerweg.
    pub fn cue(&self) -> &Busgriff {
        &self.cue
    }

    /// Der Booth-Weg.
    pub fn booth(&self) -> &Busgriff {
        &self.booth
    }

    pub fn busprofil(&self, bus: &Busgriff) -> Option<Geraeteprofil> {
        if bus.weg == BusWeg::GleicherStream {
            return Some(self.geraeteprofil());
        }
        let mut profil = bus.profil.clone()?;
        let min = bus.stand.block_min_frames.load(Ordering::Relaxed);
        let max = bus.stand.block_max_frames.load(Ordering::Relaxed);
        profil.puffer_frames = bus.stand.block_frames.load(Ordering::Relaxed);
        profil.puffer_min_frames = (min > 0).then_some(min);
        profil.puffer_max_frames = (max > 0).then_some(max);
        profil.format_bestaetigt = bus.stand.format_bestaetigt.load(Ordering::Acquire);
        profil.echtzeit_verweigert = Some(echtzeit_gemeldet(
            &bus.stand.echtzeit_verweigert,
            &bus.stand.letzter_fehler,
        ));
        Some(profil)
    }

    /// Der Weg ist derselbe Melder, den der cpal-Fehler-Callback dieses Stroms ruft
    /// ([`streamwache::melde_master`] bzw. [`streamwache::melde_bus`] mit
    /// `cpal::ErrorKind::RealtimeDenied`) — gewählt wird nur der Strom, nicht die
    /// Folge. Danach gilt alles, was nach einer echten Meldung gälte.
    ///
    /// Ein Bus im gemeinsamen Stream (Kanal 3/4, 5/6) hat keinen eigenen Audio-Thread —
    /// dort gehört die Meldung dem Hauptstrom, und die Absage sagt es.
    pub fn pruefstand_echtzeit_verweigert(&self, strom: Strom) -> Result<(), String> {
        let (bus, wort) = match strom {
            Strom::Haupt => {
                streamwache::melde_master(&self.telemetrie, cpal::ErrorKind::RealtimeDenied);
                return Ok(());
            }
            Strom::Cue => (&self.cue, "Cue"),
            Strom::Booth => (&self.booth, "Booth"),
        };
        match bus.weg {
            BusWeg::ZweiterStream => {
                streamwache::melde_bus(&bus.stand, cpal::ErrorKind::RealtimeDenied);
                Ok(())
            }
            BusWeg::GleicherStream => Err(format!(
                "Der {wort}-Weg liegt im Stream des Hauptausgangs und hat keinen eigenen Audio-Thread — \
                 die Meldung gehört dem Strom \"haupt\"."
            )),
            BusWeg::Aus => Err(format!("Es läuft kein {wort}-Strom.")),
        }
    }

    /// Die volle Latenz eines Bus-Wegs in Millisekunden.
    ///
    /// Vorfüllziel plus gemessener Gerätepuffer. Im gemeinsamen Stream
    /// gibt es keinen Ring, also ist es genau die Latenz des Ausgabegeräts —
    /// der zweite Ausgang liegt dort im selben Stream wie die Anlage.
    pub fn bus_latenz_ms(&self, bus: &Busgriff) -> f32 {
        match bus.weg {
            BusWeg::Aus => 0.0,
            BusWeg::GleicherStream => {
                self.telemetrie.ausgabelatenz_us.load(Ordering::Relaxed) as f32 / 1000.0
            }
            BusWeg::ZweiterStream => {
                let ring = if self.abtastrate > 0 {
                    bus.ziel_frames as f32 * 1000.0 / self.abtastrate as f32
                } else {
                    0.0
                };
                ring + bus.stand.latenz_us.load(Ordering::Relaxed) as f32 / 1000.0
            }
        }
    }

    /// Die volle Latenz des Cue-Wegs in Millisekunden.
    pub fn cue_latenz_ms(&self) -> f32 {
        self.bus_latenz_ms(&self.cue)
    }

    /// Die volle Latenz des Booth-Wegs in Millisekunden.
    pub fn booth_latenz_ms(&self) -> f32 {
        self.bus_latenz_ms(&self.booth)
    }

    /// Der Mikrofon-Eingang, zum Lesen und Austauschen.
    ///
    /// Ein vergifteter Mutex wird ausgepackt statt zu panicken — dieselbe
    /// Haltung wie überall im Steuer-Pfad: Ein Thread, der beim Wechseln
    /// gestorben ist, darf nicht die ganze Engine mitnehmen.
    pub fn mikro(&self) -> std::sync::MutexGuard<'_, eingang::Mikrofon> {
        self.mikro
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner())
    }

    /// Reicht den Monitor-Ring an den Callback weiter.
    ///
    /// `Ok`, wenn er im Kanal liegt. Sonst kommt er zurück — der Callback
    /// hat den vorigen noch nicht abgeholt, und der Aufrufer legt ihn an
    /// seinen Platz zurück, statt ihn zu verlieren.
    pub fn mithoerer_verbinden(
        &self,
        ring: eingang::Mithoerring,
    ) -> Result<(), eingang::Mithoerring> {
        let mut sender = self
            .mithoer_sender
            .lock()
            .unwrap_or_else(|vergiftet| vergiftet.into_inner());
        match sender.push(ring) {
            Ok(()) => Ok(()),
            Err(rtrb::PushError::Full(zurueck)) => Err(zurueck),
        }
    }

    /// Tauscht den Mikrofon-Eingang aus und gibt den alten zurück.
    ///
    /// Der neue wird ausserhalb gebaut und erst hier eingehängt —
    /// dieselbe Reihenfolge wie beim Gerätewechsel (`geraetewechsel.rs`):
    /// Erst steht der neue, dann fällt der alte. Fallengelassen wird er beim
    /// Aufrufer, ausserhalb des Schlosses; sein `Drop` beendet den alten
    /// Eingangsthread.
    pub fn tausche_mikro(&self, neu: eingang::Mikrofon) -> eingang::Mikrofon {
        std::mem::replace(&mut *self.mikro(), neu)
    }

    /// Ein Griff ohne Gerät — nur für Tests, wie `Mixer` weiter oben.
    ///
    /// Er beantwortet eine Frage, die sonst nicht zu stellen ist: *Was tut der
    /// Steuer-Pfad, wenn der Befehlsring voll ist?* Der echte Ring fasst
    /// [`BEFEHLSPUFFER`] = 16384 Befehle; ihn vollzuschreiben, um eine Reihenfolge zu
    /// prüfen, wäre teuer und immer noch vom Ausräumen des Callbacks abhängig.
    #[cfg(test)]
    pub(crate) fn fuer_reglermessung_test(
        kapazitaet: usize,
        stream: u64,
    ) -> (Self, rtrb::Consumer<AudioBefehl>) {
        let (mut griff, empfaenger) = Self::fuer_test(kapazitaet);
        griff.stream_generation = stream;
        // Nur Sender-/WS-Vertrag: kein echter Callback, deshalb bleibt jeder Beleg Offen.
        // Kapazitaet des ungeleerten Metadatenrings muss im Fixture ausreichen.
        drop(
            griff
                .kern
                .transport_empfaenger()
                .expect("geordnetes Senderfixture"),
        );
        (griff, empfaenger)
    }

    #[cfg(test)]
    pub(crate) fn fuer_test(kapazitaet: usize) -> (Self, rtrb::Consumer<AudioBefehl>) {
        let (sender, empfaenger) = RingBuffer::<AudioBefehl>::new(kapazitaet);
        let (mithoer_sender, mithoer_empfaenger) = RingBuffer::<eingang::Mithoerring>::new(1);
        // Der Mithoer-Empfänger wird hier bewusst fallengelassen: Kein Test
        // dieser Art schickt einen Monitor-Ring, und `rtrb` lässt `push`
        // auch ohne Gegenstück zu, bis der Ring voll ist.
        drop(mithoer_empfaenger);
        let (schnitt_renderer, schnitt_spieler) = schnitt::ringe();
        let schnitt_stand = Arc::clone(&schnitt_renderer.stand);
        drop(schnitt_spieler);
        let griff = Self {
            // Der Speicher ist hier von Anfang an erlaubt; den Takt fahren die Tests von Hand
            // (`Sendekern::takt`), damit nichts von der Uhr abhängt.
            kern: Arc::new(Sendekern::neu(sender, true)),
            befehle_gesendet: AtomicU64::new(0),
            telemetrie: Arc::new(Telemetrie::default()),
            beenden: Arc::new(AtomicBool::new(false)),
            ereignisse: None,
            geraet: "Testgerät ohne Ton".to_string(),
            geraet_id: None,
            backend: "test".into(),
            sampleformat: "F32".into(),
            stream_generation: 0,
            wiederaufbau: None,
            pufferwahl: "test".into(),
            wunsch_erfuellt: true,
            stumm: false,
            aufnahme_puffer: Mutex::new(None),
            aufnahme_an: Arc::new(AtomicBool::new(false)),
            aufnahme_grenze: Arc::new(AufnahmeGrenze::default()),
            aufnahme_verworfen: Arc::new(AtomicU64::new(0)),
            abtastrate: 48_000,
            mithoer_sender: Mutex::new(mithoer_sender),
            kanaele: 2,
            aufnahme_kanaele: 2,
            cue: Busgriff::default(),
            booth: Busgriff::default(),
            mikro: Mutex::new(eingang::Mikrofon::default()),
            schnitt_renderer: Mutex::new(Some(schnitt_renderer)),
            schnitt_stand,
            ear: None,
            abgriff: None,
        };
        (griff, empfaenger)
    }

    /// Wie [`Self::fuer_test`], aber mit laufendem Planungsdienst: Aktivieren, Sperren und die Absage
    /// „überholt“ sind damit am gerätelosen Griff echt — der Dienst füllt seinen Vorlauf ohne Callback.
    ///
    /// Die [`PlanungImTest`] hält die Callbackseite der Leitung am Leben und beendet den Dienstthread, wenn sie
    /// fällt; sie muss beim Aufrufer bleiben, solange der Test läuft.
    #[cfg(test)]
    pub(crate) fn fuer_test_mit_planung(
        kapazitaet: usize,
    ) -> (Self, rtrb::Consumer<AudioBefehl>, PlanungImTest) {
        let (mut griff, empfaenger) = Self::fuer_test(kapazitaet);
        let ereignisleitung::Leitungsaufbau {
            dienst,
            empfaenger: leitung,
            audio_beendet,
            thread_ablage,
        } = ereignisleitung::starte(Arc::clone(&griff.beenden)).expect("Planungsdienst im Test");
        griff.ereignisse = Some(dienst);
        // Wie ein echter Stream: eine eigene Generation (`fuer_test` trägt immer die 0). Zwei Testgriffe mit Planung
        // sind damit zwei Streams — ein Auftrag des einen gilt am anderen als überholt, wie nach einem Gerätewechsel.
        griff.stream_generation =
            naechste_stream_generation().expect("Streamgeneration für den Testgriff");
        let planung = PlanungImTest {
            leitung,
            frame: 0,
            beenden: Arc::clone(&griff.beenden),
            audio_beendet,
            thread_ablage,
        };
        (griff, empfaenger, planung)
    }

    /// Wie [`Self::fuer_test_mit_planung`], dazu der echte Callback in der Verkettung des Betriebs: So geht eine
    /// Tat durch dieselben Ringe, dieselbe Transportspur und denselben Planungsdienst wie am Gerät, und jeder Block
    /// lässt sich einzeln messen.
    #[cfg(test)]
    pub(crate) fn fuer_test_mit_callback(kapazitaet: usize, rate: u32) -> (Self, CallbackImTest) {
        let (mut griff, befehle) = Self::fuer_test(kapazitaet);
        griff.abtastrate = rate;
        let ereignisleitung::Leitungsaufbau {
            dienst,
            empfaenger,
            audio_beendet,
            thread_ablage,
        } = ereignisleitung::starte(Arc::clone(&griff.beenden)).expect("Planungsdienst im Test");
        griff.ereignisse = Some(dienst);
        griff.stream_generation =
            naechste_stream_generation().expect("Streamgeneration für den Testgriff");
        let transport = griff
            .kern
            .transport_empfaenger()
            .expect("geordnete Transportspur im Test");
        let (muell_tx, muell) = RingBuffer::<Abfall>::new(MUELL_KAPAZITAET);
        let (_mithoer_tx, mithoer_rx) = RingBuffer::<eingang::Mithoerring>::new(1);
        let (aufnahme_tx, _aufnahme_rx) = RingBuffer::<f32>::new(16);
        let (ohr_tx, ohr_rx) = ohr::ear_ring(rate);
        let cb = AudioCallback::neu(
            rate as f32,
            2,
            befehle,
            muell_tx,
            mithoer_rx,
            Arc::clone(&griff.telemetrie),
            None,
            callback::Aufnahmeabgriff {
                puffer: aufnahme_tx,
                an: Arc::clone(&griff.aufnahme_an),
                grenze: Arc::clone(&griff.aufnahme_grenze),
                verworfen: Arc::clone(&griff.aufnahme_verworfen),
            },
        )
        .with_ear(Some(callback::EarTap {
            ring: ohr_tx,
            dropped_frames: Arc::new(AtomicU64::new(0)),
        }))
        .mit_ereignissen(empfaenger)
        .mit_transport(transport)
        .mit_regler_profil(griff.stream_generation, rate)
        .mit_stauabbau(true);
        let kette = CallbackImTest {
            cb: Some(cb),
            muell,
            ohr: ohr_rx,
            beenden: Arc::clone(&griff.beenden),
            audio_beendet,
            thread_ablage,
        };
        (griff, kette)
    }

    /// Echte geordnete Kanäle am gerätelosen Testgriff aktivieren; kein Ersatz-Stopweg.
    /// Die opake Drain-Funktion hält beide Consumer und zählt ausschließlich Copy-Vorhörstops.
    #[cfg(test)]
    pub(crate) fn aktiviere_transport_fuer_test(&self) -> impl FnMut() -> usize + use<> {
        let mut transport = self
            .kern
            .transport_empfaenger()
            .expect("leerer Testtransport");
        move || {
            while transport.ordnung.pop().is_ok() {}
            let mut stops = 0;
            while let Ok(p) = transport.prioritaet.pop() {
                if matches!(
                    p.art,
                    transport::Prioritaetsart::Halt(transport::Halt::DateivorschauStop)
                ) {
                    stops += 1;
                }
            }
            stops
        }
    }

    /// Schreibt den Befehlsring voll und meldet, wie viele Befehle
    /// hineinpassten. Nur für Tests.
    ///
    /// Mit Zusicherung statt mit Hoffnung: Der letzte Aufruf muss scheitern, sonst
    /// ist der Ring nicht voll und der Test daneben misst nichts.
    #[cfg(test)]
    pub(crate) fn ring_vollschreiben(&self) -> usize {
        let mut n = 0;
        while self.sende(AudioBefehl::TestTon(false)) {
            n += 1;
            assert!(n < 100_000, "der Ring wird nicht voll");
        }
        assert!(
            !self.sende(AudioBefehl::TestTon(false)),
            "nach dem Vollschreiben muss jeder weitere Befehl fallen"
        );
        n
    }
}

impl Drop for AudioHandle {
    fn drop(&mut self) {
        self.beenden.store(true, Ordering::Relaxed);
        // Der Takt des Sendespeichers schläft; er soll nicht bis zu einer Viertelsekunde auf das Ende warten.
        self.kern.wecken();
    }
}

pub(crate) fn naechste_stream_generation() -> Result<u64, String> {
    static GENERATION: AtomicU64 = AtomicU64::new(0);
    GENERATION
        .fetch_update(Ordering::Relaxed, Ordering::Relaxed, |n| n.checked_add(1))
        .map(|n| n + 1)
        .map_err(|_| "Streamgenerationen erschöpft".into())
}

/// Kopierbarer Planauftrag. Bindet Empfangsreihenfolge an genau einen Stream.
#[derive(Debug, Clone, Copy)]
pub struct EreignisAuftrag {
    nummer: u64,
    stream_generation: u64,
}

impl EreignisAuftrag {
    /// Die Nummer, die jedes Paket des Plans dieses Auftrags trägt: Danach bindet der Steuerpfad die Clipbank
    /// an genau diesen Plan.
    pub fn nummer(&self) -> u64 {
        self.nummer
    }
}

/// Einreihung ist keine Anwendung. Der Callback veröffentlicht dieselbe Nummer erst nach seinem Block.
#[derive(Debug, Clone, Copy)]
pub(crate) struct SchnittQuittung {
    pub nummer: u64,
    pub stream_generation: u64,
}

/// Profil des aufgebauten Hauptstreams. CPAL nennt die Endpunkt-ID stabil,
/// soweit das Backend dies ermöglicht; ein Treiberwechsel kann sie ändern.
#[derive(Debug, Clone, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct Geraeteprofil {
    pub endpunkt_id: Option<String>,
    pub backend: String,
    pub sampleformat: String,
    pub stream_generation: u64,
    pub abtastrate: u32,
    pub kanaele: u16,
    pub pufferwahl: String,
    pub puffer_frames: u32,
    pub puffer_min_frames: Option<u32>,
    pub puffer_max_frames: Option<u32>,
    /// Fällt bei einem CPAL-Gerätewechsel/Streamausfall sofort auf false.
    pub format_bestaetigt: bool,
    /// Additiv. Ob dieser Strom Nullen in seinen Gerätepuffer schreibt. Nach jedem
    /// Neuaufbau steht hier, was der neue Strom bekommen hat.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub stumm: Option<bool>,
    /// Additiv. Ob cpal dem Audio-Thread dieses Stroms die Echtzeitpriorität
    /// verweigert hat. `false` heisst nur: keine Meldung — cpal sagt selbst, dass das
    /// Fehlen der Meldung keine zugesicherte Priorität ist.
    #[serde(skip_serializing_if = "Option::is_none")]
    pub echtzeit_verweigert: Option<bool>,
}

/// Welcher Ausgabestrom gemeint ist.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum Strom {
    /// Der Hauptausgang samt der Busse, die im selben Stream liegen.
    Haupt,
    /// Der eigene Stream des Kopfhörerwegs.
    Cue,
    /// Der eigene Stream des Booth-Wegs.
    Booth,
}

/// Was ein Ausgabeprofil über den Stummschalter seines Stroms meldet.
fn stumm_gemeldet(stumm: bool) -> Option<bool> {
    #[cfg(test)]
    if crate::ressourcen::mutanten::aktiv("stumm_ohne_strom") {
        return None;
    }
    Some(stumm)
}

/// Was ein Ausgabeprofil über die Echtzeitpriorität meldet: das haftende Feld.
#[cfg_attr(not(test), allow(unused_variables))]
fn echtzeit_gemeldet(haftend: &AtomicBool, letzter_fehler: &std::sync::atomic::AtomicU32) -> bool {
    #[cfg(test)]
    if crate::ressourcen::mutanten::aktiv("echtzeit_fluechtig") {
        return letzter_fehler.load(Ordering::Relaxed) == fehlercode::ECHTZEIT_VERWEIGERT;
    }
    haftend.load(Ordering::Acquire)
}

/// Ein Ausgabegerät, wie es die Oberfläche zur Auswahl anbietet.
#[derive(Debug, Clone)]
pub struct GeraeteInfo {
    pub name: String,
    pub endpunkt_id: Option<String>,
    /// Ob Windows dieses Gerät als Standard führt.
    pub standard: bool,
    /// Rate und Kanalzahl der Standardkonfiguration, `None` wenn nicht lesbar.
    pub abtastrate: Option<u32>,
    pub kanaele: Option<u16>,
    /// Ob DJ HADES darüber ausgeben kann. Die Engine rechnet in `f32`; ein
    /// Gerät, das nur ganzzahlige Formate anbietet, wird angezeigt, aber
    /// ausgegraut — wortlos verschwiegen wäre schlimmer als abgewiesen.
    pub nutzbar: bool,
}

/// Zählt die Ausgabegeräte auf.
///
/// Ein eigener Thread je Abfrage kostet Mikrosekunden und ist die einzige Antwort,
/// die nicht auf Glück baut. Die Abfrage kommt ein paar Mal je Sitzung, nicht ein
/// paar Mal je Sekunde.
pub fn ausgabegeraete() -> Result<Vec<GeraeteInfo>, AudioFehler> {
    std::thread::Builder::new()
        .name("hades-geraete".into())
        .spawn(zaehle_geraete_auf)
        .map_err(|e| AudioFehler::Thread(e.to_string()))?
        .join()
        .map_err(|_| AudioFehler::Thread("Geräteaufzählung abgestürzt".into()))?
}

/// Der eigentliche Aufzählungslauf. Nur aus [`ausgabegeraete`] aufrufen.
fn zaehle_geraete_auf() -> Result<Vec<GeraeteInfo>, AudioFehler> {
    let host = cpal::default_host();
    let standard = host.default_output_device();
    let standard_id = standard
        .as_ref()
        .and_then(|d| d.id().ok())
        .map(|id| id.to_string());
    let standardname = standard
        .and_then(|d| d.description().ok())
        .map(|b| b.name().to_string());

    let geraete = host
        .output_devices()
        .map_err(|e| AudioFehler::Konfiguration(e.to_string()))?;

    let mut liste = Vec::new();
    for geraet in geraete {
        // Ein Gerät ohne lesbare Beschreibung wird übersprungen statt als
        // "unbenannt" angezeigt: Ein Name, den man nicht wiedererkennt, ist
        // keine Wahl.
        let Ok(beschreibung) = geraet.description() else {
            continue;
        };
        let name = beschreibung.name().to_string();
        let endpunkt_id = geraet.id().ok().map(|id| id.to_string());
        let konfiguration = geraet.default_output_config().ok();
        let nutzbar = konfiguration
            .as_ref()
            .is_some_and(|k| k.sample_format() == cpal::SampleFormat::F32);
        liste.push(GeraeteInfo {
            standard: match standard_id.as_deref() {
                Some(id) => endpunkt_id.as_deref() == Some(id),
                None => standardname.as_deref() == Some(name.as_str()),
            },
            endpunkt_id,
            abtastrate: konfiguration.as_ref().map(|k| k.sample_rate()),
            kanaele: konfiguration.as_ref().map(|k| k.channels()),
            nutzbar,
            name,
        });
    }

    // Alphabetisch, damit dieselbe Liste bei jeder Abfrage gleich aussieht.
    // Die Reihenfolge, in der WASAPI die Geräte nennt, ist nicht zugesichert.
    liste.sort_by(|a, b| {
        a.name
            .cmp(&b.name)
            .then_with(|| a.endpunkt_id.cmp(&b.endpunkt_id))
    });
    Ok(liste)
}

struct Aufbauergebnis {
    folgt_standard: bool,
    geraet: String,
    geraet_id: Option<String>,
    backend: String,
    sampleformat: String,
    stream_generation: u64,
    pufferwahl: String,
    wunsch_erfuellt: bool,
    stumm: bool,
    abtastrate: u32,
    kanaele: u16,
    /// Der Lese-Griff des Aufnahmepuffers, angelegt im Audio-Thread.
    aufnahme_puffer: rtrb::Consumer<f32>,
    aufnahme_an: Arc<AtomicBool>,
    aufnahme_grenze: Arc<AufnahmeGrenze>,
    aufnahme_verworfen: Arc<AtomicU64>,
    aufnahme_kanaele: u16,
    cue: Busgriff,
    booth: Busgriff,
    /// Der Sendegriff fuer den Monitor-Ring.
    mithoer_sender: Mutex<rtrb::Producer<eingang::Mithoerring>>,
    /// Das Leseende des Ohrs samt Verlustzähler. `None` bei `HADES_OHR=0`.
    ear: Option<(rtrb::Consumer<f32>, Arc<AtomicU64>)>,
    /// Das Leseende des Live-Abgriffs.
    abgriff: abgriff::Leser,
}

/// Startet den Audio-Thread und wartet, bis der Stream läuft.
///
/// `wunschgeraet` ist der gespeicherte Gerätename.
///
/// `stumm` schreibt in den Gerätepuffer nur Nullen.
pub fn starte(
    wunschgeraet: Option<&str>,
    cue_wunsch: Option<&str>,
    booth_wunsch: Option<&str>,
    mikro_wunsch: Option<&str>,
    stumm: bool,
) -> Result<AudioHandle, AudioFehler> {
    starte_mit_geraete_id(
        wunschgeraet,
        None,
        cue_wunsch,
        booth_wunsch,
        mikro_wunsch,
        stumm,
    )
}

#[derive(Clone, Copy, Default)]
pub struct EndpunktWuensche<'a> {
    pub ausgabe: Option<&'a str>,
    pub cue: Option<&'a str>,
    pub booth: Option<&'a str>,
    pub mikro: Option<&'a str>,
}

/// Der native Endpunkt hat Vorrang vor dem Anzeigenamen. Alte Aufrufer und
/// Dateien ohne ID behalten ihren bisherigen Namen-/Standardweg.
pub fn starte_mit_geraete_id(
    wunschgeraet: Option<&str>,
    geraete_id: Option<&str>,
    cue_wunsch: Option<&str>,
    booth_wunsch: Option<&str>,
    mikro_wunsch: Option<&str>,
    stumm: bool,
) -> Result<AudioHandle, AudioFehler> {
    starte_mit_endpunkten(
        wunschgeraet,
        cue_wunsch,
        booth_wunsch,
        mikro_wunsch,
        EndpunktWuensche {
            ausgabe: geraete_id,
            ..EndpunktWuensche::default()
        },
        stumm,
    )
}

pub fn starte_mit_endpunkten(
    wunschgeraet: Option<&str>,
    cue_wunsch: Option<&str>,
    booth_wunsch: Option<&str>,
    mikro_wunsch: Option<&str>,
    ids: EndpunktWuensche<'_>,
    stumm: bool,
) -> Result<AudioHandle, AudioFehler> {
    // Den Zeit-Nullpunkt hier aufbauen, im Steuer-Thread.
    //
    // `jetzt_ns()` liegt hinter einem `LazyLock`, und der erste Zugriff nimmt ein
    // `Once`.
    telemetrie::Takt::wecke();
    // Die Prüfschalter der Umgebung wirken nur im stummen Betrieb — und das Protokoll sagt, ob sie es
    // tun.
    melde_pruefschalter();

    let (sender, empfaenger) = RingBuffer::<AudioBefehl>::new(BEFEHLSPUFFER);
    let kern = Arc::new(Sendekern::neu(sender, false));
    let transport = kern
        .transport_empfaenger()
        .ok_or_else(|| AudioFehler::Thread("Transportspur nicht aufgebaut".into()))?;
    let telemetrie = Arc::new(Telemetrie::default());
    let beenden = Arc::new(AtomicBool::new(false));
    let leitungsaufbau = ereignisleitung::starte(Arc::clone(&beenden))
        .map_err(|fehler| AudioFehler::Thread(fehler.to_string()))?;
    let ereignisleitung::Leitungsaufbau {
        dienst: ereignisse,
        empfaenger: ereignis_empfaenger,
        audio_beendet,
        thread_ablage,
    } = leitungsaufbau;
    if !stumm && !ereignisse.nimm_vorrang() {
        warn!("Der Planungsfaden bekommt keinen Vorrang");
    }
    let audio_beendet_bei_startfehler = Arc::clone(&audio_beendet);
    let beenden_bei_startfehler = Arc::clone(&beenden);

    let (rueckmeldung_tx, rueckmeldung_rx) = mpsc::channel::<Result<Aufbauergebnis, AudioFehler>>();

    let tele_thread = Arc::clone(&telemetrie);
    let beenden_thread = Arc::clone(&beenden);
    // Der Name wird kopiert: Der Thread überlebt diesen Aufruf.
    let wuensche = Wunschnamen {
        geraet: wunschgeraet.map(str::to_string),
        geraet_id: ids.ausgabe.map(str::to_string),
        cue: cue_wunsch.map(str::to_string),
        cue_id: ids.cue.map(str::to_string),
        booth: booth_wunsch.map(str::to_string),
        booth_id: ids.booth.map(str::to_string),
    };

    // Die Schnitt-Ringe entstehen hier, mit dem Befehlsring: Beide Enden stehen fest,
    // bevor ein Callback läuft. Kein Arc muss je über den Befehlsring wandern.
    let (schnitt_renderer, schnitt_spieler) = schnitt::ringe();
    let schnitt_stand = Arc::clone(&schnitt_renderer.stand);
    let zeitlinien = Arc::clone(ereignisse.stand());
    let audio_start = std::thread::Builder::new()
        .name("hades-audio".into())
        .spawn(move || {
            audio_thread(
                empfaenger,
                rueckmeldung_tx,
                wuensche,
                schnitt_spieler,
                Threadgriffe {
                    telemetrie: tele_thread,
                    beenden: beenden_thread,
                    ereignisse: ereignis_empfaenger,
                    zeitlinien,
                    transport,
                    audio_beendet,
                    thread_ablage,
                },
                stumm,
            )
        });
    if let Err(fehler) = audio_start {
        // Ohne Audiothread kann kein Stream die Ereignisempfaenger halten.
        // Das Signal laesst den Planungsdienst seine Puffer hier freigeben.
        beenden_bei_startfehler.store(true, Ordering::Release);
        audio_beendet_bei_startfehler.store(true, Ordering::Release);
        return Err(AudioFehler::Thread(fehler.to_string()));
    }

    // Auf das Ergebnis des Aufbaus warten. Ohne Frist bliebe die Engine
    // hängen, falls der Treiber nicht antwortet.
    let ergebnis = match rueckmeldung_rx.recv_timeout(Duration::from_secs(10)) {
        Ok(ergebnis) => ergebnis?,
        Err(_) => {
            beenden.store(true, Ordering::Release);
            return Err(AudioFehler::StreamBau(
                "Audio-Thread hat nicht geantwortet".into(),
            ));
        }
    };

    info!(
        geraet = %ergebnis.geraet,
        abtastrate = ergebnis.abtastrate,
        kanaele = ergebnis.kanaele,
        cue = ergebnis.cue.geraet.as_deref().unwrap_or("keins"),
        cue_weg = ergebnis.cue.weg.name(CUE_KANALPAAR),
        booth = ergebnis.booth.geraet.as_deref().unwrap_or("keins"),
        booth_weg = ergebnis.booth.weg.name(BOOTH_KANALPAAR),
        // Je Bau, nicht je Prozess: Die Zeile „stumm: Ausgabe wird genullt“ kommt einmal beim Start; diese hier
        // steht nach jedem Neuaufbau und nennt den Wert, den die neuen Streams bekommen haben.
        stumm = ergebnis.stumm,
        stream_generation = ergebnis.stream_generation,
        "Audio-Ausgabe läuft"
    );
    if let Some(grund) = ergebnis.cue.fehler.as_deref() {
        warn!(grund, "Kopfhörerausgang läuft nicht");
    }
    if let Some(grund) = ergebnis.booth.fehler.as_deref() {
        warn!(grund, "Booth-Ausgang läuft nicht");
    }

    // Das Ohr: ein eigener Faden der Steuerseite, der den Ring des Callbacks leert und auswertet. Er
    // hängt am selben `beenden` wie der Wachhund und endet mit diesem Griff.
    let abgriff = match abgriff::starte(
        ergebnis.abgriff,
        Arc::clone(&beenden),
        Some(Arc::clone(ereignisse.stand())),
    ) {
        Ok(abgriff) => Some(abgriff),
        Err(fehler) => {
            warn!(%fehler, "Live-Abgriff ließ sich nicht starten, Live-Ansichten bleiben still");
            None
        }
    };
    let ohr_rate = ergebnis.abtastrate;
    let ear = ergebnis.ear.and_then(|(ring, verworfen)| {
        let stand = Arc::new(ohr::EarState::new(ohr_rate, verworfen));
        match ohr::spawn_ear_thread(ring, Arc::clone(&stand), Arc::clone(&beenden)) {
            Ok(()) => {
                info!(
                    abtastrate = ohr_rate,
                    "Ohr hört mit (Summe hinter der Master-Kette)"
                );
                Some(stand)
            }
            Err(fehler) => {
                warn!(%fehler, "Ohr liess sich nicht starten — es hört niemand mit");
                None
            }
        }
    });

    // Der Eingang zuletzt und auf seinem eigenen Thread. Er scheitert lautlos in
    // seinen Griff hinein: Die Musik läuft in jedem Fall, auch wenn Windows den
    // Zugriff auf das Mikrofon verweigert.
    let mikro = eingang::starte_mit_id(mikro_wunsch, ids.mikro);

    // Erst jetzt startet der Sendespeichertakt; bei Fehler bleibt Zusammenfassen aus,
    // Stop bleibt priorisiert.
    sendespeicher::starte_takt(&kern, &beenden);

    Ok(AudioHandle {
        kern,
        befehle_gesendet: AtomicU64::new(0),
        telemetrie,
        beenden,
        ereignisse: Some(ereignisse),
        geraet: ergebnis.geraet,
        geraet_id: ergebnis.geraet_id,
        backend: ergebnis.backend,
        sampleformat: ergebnis.sampleformat,
        stream_generation: ergebnis.stream_generation,
        wiederaufbau: None,
        pufferwahl: ergebnis.pufferwahl,
        wunsch_erfuellt: ergebnis.wunsch_erfuellt,
        stumm: ergebnis.stumm,
        aufnahme_puffer: Mutex::new(Some(ergebnis.aufnahme_puffer)),
        aufnahme_an: ergebnis.aufnahme_an,
        aufnahme_grenze: ergebnis.aufnahme_grenze,
        aufnahme_verworfen: ergebnis.aufnahme_verworfen,
        abtastrate: ergebnis.abtastrate,
        mithoer_sender: ergebnis.mithoer_sender,
        kanaele: ergebnis.kanaele,
        aufnahme_kanaele: ergebnis.aufnahme_kanaele,
        cue: ergebnis.cue,
        booth: ergebnis.booth,
        mikro: Mutex::new(mikro),
        schnitt_renderer: Mutex::new(Some(schnitt_renderer)),
        schnitt_stand,
        ear,
        abgriff,
    })
}

/// Schreibt einmal je Prozess, was die Prüfschalter der Umgebung bewirken: je gesetztem Schalter eine Zeile.
/// Wirkt er (die Engine ist stumm), steht es als Hinweis da — wirkt er nicht (sie ist es nicht), als
/// Warnung. Ein Schalter, der nicht wirkt, sagt es: Eine Probe, die sich auf ihn verliesse, mässe sonst still den
/// Normalbetrieb.
fn melde_pruefschalter() {
    static EINMAL: std::sync::Once = std::sync::Once::new();
    EINMAL.call_once(|| {
        use crate::ressourcen::pruefschalter::{NAMEN, Schalter, lies};
        for name in NAMEN {
            match lies(name) {
                Schalter::Ungesetzt => {}
                Schalter::Wirkt(wert) => {
                    info!(schalter = name, wert = %wert, "Prüfschalter wirkt (stummer Prüfbetrieb)");
                }
                Schalter::Wirkungslos(wert) => warn!(
                    schalter = name,
                    wert = %wert,
                    "Prüfschalter ist gesetzt, wirkt aber nicht: Diese Engine ist nicht stumm (HADES_STUMM=1 fehlt) — es gilt der Normalbetrieb"
                ),
            }
        }
    });
}

/// Die fuenf geteilten Griffe, die der Audiothread beim Start uebernimmt.
///
/// Ein Wertepaket und keine fuenf einzelnen Parameter: Sie gehoeren
/// zusammen (alle fuenf beschreiben dieselbe Streamsitzung), sie sind
/// gleichartig genug, um an der Aufrufstelle vertauscht zu werden, und
/// zusammen mit den vier uebrigen waeren es zehn.
struct Threadgriffe {
    telemetrie: Arc<Telemetrie>,
    beenden: Arc<AtomicBool>,
    ereignisse: ereignisleitung::EreignisEmpfaenger,
    /// Der Stand der Zeitlinien, nur für den Wachhund.
    zeitlinien: Arc<ereignisleitung::EreignisStand>,
    transport: transport::TransportEmpfaenger,
    audio_beendet: Arc<AtomicBool>,
    thread_ablage: Arc<Mutex<Option<std::thread::JoinHandle<()>>>>,
}

/// Der dedizierte Audio-Thread.
fn audio_thread(
    empfaenger: rtrb::Consumer<AudioBefehl>,
    rueckmeldung: mpsc::Sender<Result<Aufbauergebnis, AudioFehler>>,
    wuensche: Wunschnamen,
    schnitt: schnitt::SpielerSeite,
    griffe: Threadgriffe,
    stumm: bool,
) {
    let Threadgriffe {
        telemetrie,
        beenden,
        ereignisse,
        zeitlinien,
        transport,
        audio_beendet,
        thread_ablage,
    } = griffe;
    // Vor allen Streamwerten angelegt, damit sein Drop in umgekehrter
    // Reihenfolge wirklich erst nach Callback und Streams meldet. Erst dann
    // darf der Planungsdienst die letzten Payloads freigeben.
    struct AudioEnde {
        audio_beendet: Arc<AtomicBool>,
        beenden: Arc<AtomicBool>,
        thread_ablage: Arc<Mutex<Option<std::thread::JoinHandle<()>>>>,
    }
    impl Drop for AudioEnde {
        fn drop(&mut self) {
            ereignisleitung::audio_ist_beendet(
                &self.audio_beendet,
                &self.beenden,
                &self.thread_ablage,
            );
        }
    }
    let _audio_ende = AudioEnde {
        audio_beendet,
        beenden: Arc::clone(&beenden),
        thread_ablage,
    };
    let (muell_tx, muell_rx) = RingBuffer::<Abfall>::new(MUELL_KAPAZITAET);
    let aufbau = baue_stream(
        empfaenger,
        muell_tx,
        Arc::clone(&telemetrie),
        Wuensche {
            geraet: wuensche.geraet.as_deref(),
            geraet_id: wuensche.geraet_id.as_deref(),
            cue: wuensche.cue.as_deref(),
            cue_id: wuensche.cue_id.as_deref(),
            booth: wuensche.booth.as_deref(),
            booth_id: wuensche.booth_id.as_deref(),
        },
        schnitt,
        stumm,
        ereignisse,
        transport,
    );
    let abtastrate_fuer_wachhund;
    let staende_fuer_wachhund;
    let aufnahme_fuer_wachhund;
    let standard_fuer_wachhund;

    // Alle Streams werden gehalten, nicht nur einer. Fällt ein `cpal::Stream` aus
    // dem Geltungsbereich, verstummt er sofort und lautlos — beim Kopfhörer und in der
    // Kabine wäre das genauso still wie bei der Anlage, nur schwerer zu bemerken.
    let (ausgang, _streams) = match aufbau {
        Ok((ausgang, streams, info)) => {
            // Das Ergebnis wird verschoben, nicht kopiert: Es trägt den Lese-Griff des
            // Aufnahmepuffers, und ein `rtrb::Consumer` lässt sich nicht klonen.
            abtastrate_fuer_wachhund = info.abtastrate;
            staende_fuer_wachhund = [Arc::clone(&info.cue.stand), Arc::clone(&info.booth.stand)];
            // Kanäle und spielende Decks stehen in der Telemetrie; ob aufgenommen wird, nur
            // hier.
            aufnahme_fuer_wachhund = Arc::clone(&info.aufnahme_an);
            // Läuft der Stream auf dem Windows-Standard, folgt der Wachhund dessen Wechsel.
            standard_fuer_wachhund = if info.folgt_standard {
                info.geraet_id.clone()
            } else {
                None
            };
            let _ = rueckmeldung.send(Ok(info));
            (ausgang, streams)
        }
        Err(e) => {
            let _ = rueckmeldung.send(Err(e));
            return;
        }
    };

    wachhund(
        &telemetrie,
        &staende_fuer_wachhund,
        &beenden,
        abtastrate_fuer_wachhund,
        muell_rx,
        &aufnahme_fuer_wachhund,
        &zeitlinien,
        standard_fuer_wachhund,
        ausgang.is_some(),
    );
}

/// Ein Bündel statt dreier Argumente an [`baue_stream`]: Sieben sind die
/// Grenze, ab der `clippy::too_many_arguments` zuschlägt, und die drei
/// gehören ohnehin zusammen.
#[derive(Debug, Clone, Copy, Default)]
struct Wuensche<'a> {
    geraet: Option<&'a str>,
    geraet_id: Option<&'a str>,
    cue: Option<&'a str>,
    cue_id: Option<&'a str>,
    booth: Option<&'a str>,
    booth_id: Option<&'a str>,
}

/// Dieselben drei Wünsche, aber besitzend — für den Weg über die
/// Threadgrenze. Ein `&str` überlebt den Aufruf nicht, der Thread schon.
#[derive(Debug, Clone, Default)]
struct Wunschnamen {
    geraet: Option<String>,
    geraet_id: Option<String>,
    cue: Option<String>,
    cue_id: Option<String>,
    booth: Option<String>,
    booth_id: Option<String>,
}

/// So viel Ton liegt auf dem Ersatzweg im Gerätepuffer, in Millisekunden. Von sich aus gibt Windows rund 22: Hält der Rechner den
/// Tonfaden länger an, hört man ein Loch. Der eigene Ausgang stellt den Vorrat selbst.
const VORRAT_MS: u32 = if cfg!(windows) {
    50
} else if cfg!(target_os = "macos") {
    11
} else {
    20
};

/// [`VORRAT_MS`] in Frames, höchstens sechs Pakete des Plans.
fn vorrat_frames(rate: u32) -> u32 {
    (rate * VORRAT_MS / 1000).min(6 * ereignisleitung::PLAN_FRAMES)
}

static AUSGANG_VERSAGT: AtomicBool = AtomicBool::new(false);

/// Der Hauptausgang über die Tonkiste, wenn der eigene nicht geht.
fn baue_ersatzweg(
    geraet: &cpal::Device,
    k: cpal::StreamConfig,
    mut quelle: Box<dyn ausgang::Tonquelle>,
    telemetrie: &Arc<Telemetrie>,
) -> Result<cpal::Stream, AudioFehler> {
    // Nur unter Windows nennt die feste Größe den ganzen Puffer, anderswo einen Block. Als Vorrat genommen, zählte dort jeder zweite als
    // Aussetzer, weil er einen Hauch später kommt als genau einen Block nach dem vorigen.
    let vorrat = match k.buffer_size {
        cpal::BufferSize::Fixed(frames) if cfg!(windows) => frames * 1000 / k.sample_rate.max(1),
        _ => 0,
    };
    telemetrie.takt.setze_eigenen_ausgang(false);
    telemetrie.takt.setze_vorrat(vorrat);
    let tele_fehler = Arc::clone(telemetrie);
    let stream = geraet
        .build_output_stream(
            k,
            move |daten: &mut [f32], info: &cpal::OutputCallbackInfo| {
                // Echtzeitkontext. `saturating_duration_since` statt `duration_since`: Letzteres bricht ab, wenn die Uhr
                // rückwärts läuft, und ein Panic hier bedeutet Stille.
                let zeit = info.timestamp();
                quelle.rechne(
                    daten,
                    zeit.playback.saturating_duration_since(zeit.callback),
                );
            },
            move |fehler: cpal::Error| {
                // Läuft im Echtzeitkontext: nur Atomics setzen. Kein Logging, kein Formatieren,
                // keine Allokation.
                streamwache::melde_master(&tele_fehler, fehler.kind());
            },
            None,
        )
        .map_err(|e| AudioFehler::StreamBau(e.to_string()))?;
    // Ohne diese Zeile läuft alles fehlerfrei — nur eben lautlos.
    stream
        .play()
        .map_err(|e| AudioFehler::StreamStart(e.to_string()))?;
    Ok(stream)
}

/// Öffnet den eigenen Ausgang. `None`: Er geht hier nicht, der Grund steht im Protokoll, und der Ton läuft über die
/// Tonkiste.
fn oeffne_ausgang(
    geraet: &cpal::Device,
    k: &cpal::StreamConfig,
    stumm: bool,
) -> Option<ausgang::Offen> {
    use crate::ressourcen::pruefschalter;
    if AUSGANG_VERSAGT.load(Ordering::Relaxed) {
        warn!(
            "Der eigene Ausgang blieb in diesem Lauf schon einmal still; der Ton läuft auf dem Ersatzweg"
        );
        return None;
    }
    if pruefschalter::wert("HADES_PRUEF_AUSGANG").as_deref() == Some("kiste") {
        info!("Prüfschalter: Der Ton läuft auf dem Ersatzweg");
        return None;
    }
    let auftrag = ausgang::Auftrag {
        endpunkt: geraet.id().ok()?.id().to_string(),
        abtastrate: k.sample_rate,
        kanaele: k.channels,
        vorrang: !stumm || pruefschalter::wert("HADES_PRUEF_VORRANG").as_deref() == Some("1"),
    };
    match ausgang::oeffne(auftrag) {
        Ok(offen) => {
            info!(
                periode_frames = offen.eck.periode_frames,
                puffer_frames = offen.eck.puffer_frames,
                "Der eigene Ausgang ist offen"
            );
            Some(offen)
        }
        Err(grund) => {
            warn!(%grund, "Der eigene Ausgang geht an diesem Gerät nicht; der Ton läuft auf dem Ersatzweg");
            None
        }
    }
}

/// Die Konfiguration mit [`VORRAT_MS`], wenn das Gerät sie nimmt, sonst die unveränderte. Zur Probe geht ein Strom auf, der nie
/// läuft: Scheiterte erst der echte, wäre sein Callback samt allen Decks schon verbraucht.
fn mit_vorrat(geraet: &cpal::Device, k: cpal::StreamConfig) -> cpal::StreamConfig {
    let wunsch = cpal::StreamConfig {
        buffer_size: cpal::BufferSize::Fixed(vorrat_frames(k.sample_rate)),
        ..k
    };
    let probe = geraet.build_output_stream(
        wunsch,
        |_: &mut [f32], _: &cpal::OutputCallbackInfo| {},
        |_: cpal::Error| {},
        None,
    );
    match probe {
        Ok(_) => wunsch,
        Err(grund) => {
            warn!(%grund, "Das Gerät nimmt diesen Puffer nicht; es bleibt bei der Vorgabe des Systems");
            k
        }
    }
}

/// Baut den Hauptausgang und, wo gewünscht, die zweiten Ausgänge. Läuft auf dem Audio-Thread.
///
/// Zurück kommt der eigene Ausgang, sofern er trägt, und alles, was über die Tonkiste läuft: die zweiten Ausgänge und auf dem
/// Ersatzweg auch der Hauptausgang.
#[allow(clippy::too_many_arguments)]
fn baue_stream(
    empfaenger: rtrb::Consumer<AudioBefehl>,
    muell: rtrb::Producer<Abfall>,
    telemetrie: Arc<Telemetrie>,
    wuensche: Wuensche<'_>,
    schnitt: schnitt::SpielerSeite,
    stumm: bool,
    ereignisse: ereignisleitung::EreignisEmpfaenger,
    transport: transport::TransportEmpfaenger,
) -> Result<(Option<ausgang::Ausgang>, Vec<cpal::Stream>, Aufbauergebnis), AudioFehler> {
    let host = cpal::default_host();
    let (geraet, wunsch_erfuellt) =
        waehle_geraet_mit_id(&host, wuensche.geraet, wuensche.geraet_id)?;
    // Auf dem Windows-Standard: kein Endpunkt gewählt, und kein Wunsch oder der Wunsch fehlt.
    let folgt_standard =
        wuensche.geraet_id.is_none() && (wuensche.geraet.is_none() || !wunsch_erfuellt);
    let geraet_id = geraet.id().ok().map(|id| id.to_string());
    let backend = host.id().name().to_string();

    // Den Namen liefert `description()`.
    let name = geraet
        .description()
        .map(|b| b.name().to_string())
        .unwrap_or_else(|_| "unbenanntes Gerät".to_string());

    let unterstuetzt = geraet
        .default_output_config()
        .map_err(|e| AudioFehler::Konfiguration(e.to_string()))?;

    let format = unterstuetzt.sample_format();
    if format != cpal::SampleFormat::F32 {
        return Err(AudioFehler::Sampleformat(format!("{format:?}")));
    }

    let konfiguration: cpal::StreamConfig = unterstuetzt.into();
    let abtastrate = konfiguration.sample_rate;
    let kanaele = konfiguration.channels;
    let pufferwahl = match konfiguration.buffer_size {
        cpal::BufferSize::Default => "system".to_string(),
        cpal::BufferSize::Fixed(frames) => format!("fest:{frames}"),
    };
    let stream_generation = naechste_stream_generation().map_err(AudioFehler::StreamBau)?;

    telemetrie.abtastrate.store(abtastrate, Ordering::Relaxed);
    telemetrie
        .kanaele
        .store(u32::from(kanaele), Ordering::Relaxed);

    // Der Aufnahme-Ringbuffer wird einmal angelegt und bleibt bestehen. Ihn beim
    // Start einer Aufnahme auszutauschen hiesse, den alten im Callback fallen zu
    // lassen — ein `drop` dort ruft den Allokator.
    let aufnahme_kapazitaet =
        abtastrate as usize * usize::from(kanaele) * crate::aufnahme::PUFFER_SEKUNDEN;
    let (aufnahme_sender, aufnahme_empfaenger) = rtrb::RingBuffer::<f32>::new(aufnahme_kapazitaet);
    let aufnahme_an = Arc::new(AtomicBool::new(false));
    // Ausschließlich Steuerpfad; keine Umgebungsabfrage im Callback.
    let (aufnahme_grenze, aufnahme_herkunft) =
        if std::env::var_os("HADES_PROBE_HERKUNFT").is_some_and(|v| v == "1") {
            // Nur Aufbau/Steuerpfad: kein env-Zugriff im Callback.
            let blenden = std::env::var_os("HADES_PROBE_BLENDE").is_some_and(|v| v == "1")
                && std::env::var_os("HADES_STUMM").is_some_and(|v| v == "1");
            let (g, h) = AufnahmeGrenze::mit_herkunft_und_blenden(stream_generation, blenden);
            (Arc::new(g), Some(h))
        } else {
            (Arc::new(AufnahmeGrenze::default()), None)
        };
    let aufnahme_verworfen = Arc::new(AtomicU64::new(0));

    // Die zwei Bus-Wege werden geplant, bevor ein Stream gebaut wird. So steht früh
    // fest, ob der Callback sie überhaupt rechnen muss — und ein gescheiterter zweiter
    // Ausgang nimmt nie die Musik mit.
    let hauptprofil = Geraeteprofil {
        endpunkt_id: geraet_id.clone(),
        backend: backend.clone(),
        sampleformat: format!("{format:?}"),
        stream_generation,
        abtastrate,
        kanaele,
        pufferwahl: pufferwahl.clone(),
        puffer_frames: 0,
        puffer_min_frames: None,
        puffer_max_frames: None,
        format_bestaetigt: false,
        // Derselbe Wert wie `.mit_stumm(stumm)` unten. Gemeldet wird er über `AudioHandle::geraeteprofil`.
        stumm: Some(stumm),
        echtzeit_verweigert: None,
    };
    let haupt = Hauptausgang {
        name: &name,
        profil: &hauptprofil,
    };
    let (cue_plan, cue_grund) =
        plane_bus(&host, wuensche.cue, wuensche.cue_id, &haupt, Busart::Cue);
    let (booth_plan, booth_grund) = plane_bus(
        &host,
        wuensche.booth,
        wuensche.booth_id,
        &haupt,
        Busart::Booth,
    );
    let bus_puffer_frames = (abtastrate as usize / 2).max(1);
    let mut zweite_streams = Vec::new();
    let (cue_griff, cue_sender) = baue_bus(
        cue_plan,
        cue_grund,
        &haupt,
        stumm,
        Busart::Cue,
        &mut zweite_streams,
    );
    let (booth_griff, booth_sender) = baue_bus(
        booth_plan,
        booth_grund,
        &haupt,
        stumm,
        Busart::Booth,
        &mut zweite_streams,
    );
    let zweiter_ausgang = !zweite_streams.is_empty();
    // Erst öffnen, dann den Callback bauen: Scheitert der eigene Ausgang, ist noch nichts verbraucht.
    let offen = oeffne_ausgang(&geraet, &konfiguration, stumm);

    // Die Aufnahme schreibt zwei Kanäle mit, sobald ein Bus im gemeinsamen Stream
    // liegt — auch wenn das Gerät vier oder sechs hat: Auf den übrigen liegen
    // Kopfhörer und Monitor.
    let aufnahme_kanaele =
        if cue_griff.weg == BusWeg::GleicherStream || booth_griff.weg == BusWeg::GleicherStream {
            2
        } else {
            kanaele
        };

    // Der Weg fuer den Monitor-Ring des Mikrofons. Er entsteht hier, weil er zum
    // Callback gehoert; gefuellt wird er spaeter, wenn jemand ein Mikrofon waehlt und
    // mithoeren will.
    let (mithoer_tx, mithoer_rx) = RingBuffer::<eingang::Mithoerring>::new(2);
    let mithoer_sender = Mutex::new(mithoer_tx);

    // Der Ring des Ohrs: immer stereo, eine Sekunde — der Faden liest alle 25 ms. Er entsteht hier
    // wie der Aufnahmering und bleibt, solange der Stream lebt.
    let (ear_tap, ear_leser) = if std::env::var_os("HADES_OHR").is_some_and(|v| v == "0") {
        info!("Ohr ist aus (HADES_OHR=0)");
        (None, None)
    } else {
        let (tx, rx) = ohr::ear_ring(abtastrate);
        let verworfen = Arc::new(AtomicU64::new(0));
        (
            Some(callback::EarTap {
                ring: tx,
                dropped_frames: Arc::clone(&verworfen),
            }),
            Some((rx, verworfen)),
        )
    };

    let (zapfstelle, abgriff_leser) = abgriff::baue(abtastrate);

    let mut cb = AudioCallback::neu(
        abtastrate as f32,
        usize::from(kanaele),
        empfaenger,
        muell,
        mithoer_rx,
        Arc::clone(&telemetrie),
        Some(schnitt),
        callback::Aufnahmeabgriff {
            puffer: aufnahme_sender,
            an: Arc::clone(&aufnahme_an),
            grenze: Arc::clone(&aufnahme_grenze),
            verworfen: Arc::clone(&aufnahme_verworfen),
        },
    )
    // Der Schalter wird hier gefangen, nicht im Callback gelesen: Ein `std::env::var`
    // im Echtzeitpfad wäre Allokation und Locking auf einmal. Ein Gerätewechsel baut
    // diese Closure neu — und ruft `starte` mit demselben Wert.
    .mit_stumm(stumm)
    .with_ear(ear_tap)
    .mit_live_abgriff(zapfstelle)
    .mit_aufnahme_herkunft(aufnahme_herkunft)
    .mit_ereignissen(ereignisse)
    .mit_transport(transport)
    .mit_regler_profil(stream_generation, abtastrate)
    // Bei Stau holt ein junger Block weiter ab, höchstens ein Zweiunddreißigstel seiner Periode lang.
    .mit_stauabbau(true)
    .mit_live_luft();

    if let Some(ziel) = busziel(cue_griff.weg, cue_sender, Busart::Cue) {
        cb = cb.mit_cue(ziel, bus_puffer_frames);
    }
    if let Some(ziel) = busziel(booth_griff.weg, booth_sender, Busart::Booth) {
        cb = cb.mit_booth(ziel, bus_puffer_frames);
    }

    let quelle: Box<dyn ausgang::Tonquelle> = Box::new(tonwerk::Tonwerk::neu(
        cb,
        Arc::clone(&telemetrie),
        zweiter_ausgang,
    ));
    telemetrie.format_bestaetigt.store(true, Ordering::Release);
    let uebergeben = match offen {
        Some(offen) => {
            if offen.eck.ohne_vorrang {
                streamwache::melde_master(&telemetrie, cpal::ErrorKind::RealtimeDenied);
            }
            telemetrie.takt.setze_eigenen_ausgang(true);
            let puffer = offen.eck.puffer_frames;
            offen
                .uebergib(quelle)
                .map(|ausgang| (ausgang, format!("eigen:{puffer}")))
        }
        None => Err(quelle),
    };
    let (eigener, pufferwahl) = match uebergeben {
        Ok((ausgang, pufferwahl)) => (Some(ausgang), pufferwahl),
        // Der Callback ist noch da.
        Err(quelle) => {
            let k = if zweiter_ausgang {
                // Neben einem Kopfhörer an einem eigenen Gerät käme die Anlage mit dem festen Vorrat 28 ms später, und beim
                // Vorhören zählt der Abstand der beiden.
                konfiguration
            } else {
                mit_vorrat(&geraet, konfiguration)
            };
            zweite_streams.push(baue_ersatzweg(&geraet, k, quelle, &telemetrie)?);
            match k.buffer_size {
                cpal::BufferSize::Default => (None, pufferwahl),
                cpal::BufferSize::Fixed(frames) => (None, format!("fest:{frames}")),
            }
        }
    };

    Ok((
        eigener,
        zweite_streams,
        Aufbauergebnis {
            folgt_standard,
            geraet: name,
            geraet_id,
            backend,
            sampleformat: format!("{format:?}"),
            stream_generation,
            pufferwahl,
            wunsch_erfuellt,
            stumm,
            abtastrate,
            kanaele,
            aufnahme_puffer: aufnahme_empfaenger,
            aufnahme_an,
            aufnahme_grenze,
            aufnahme_verworfen,
            aufnahme_kanaele,
            cue: cue_griff,
            booth: booth_griff,
            mithoer_sender,
            ear: ear_leser,
            abgriff: abgriff_leser,
        },
    ))
}

/// Welcher der beiden zweiten Ausgänge gerade gemeint ist.
///
/// Alles, worin sich Cue und Booth im Aufbau unterscheiden, steht in diesen
/// vier Zeilen: ihr Wort in Meldungen, wie viele Kanäle ein gemeinsames Gerät
/// dafür haben muss, ab welchem Kanal ihr Paar liegt und wie es heisst.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
enum Busart {
    Cue,
    Booth,
}

impl Busart {
    fn wort(self) -> &'static str {
        match self {
            Busart::Cue => "Cue",
            Busart::Booth => "Booth",
        }
    }

    /// Vier für den Cue (Paar 3/4), sechs für den Booth (Paar 5/6). Der
    /// Booth rutscht nicht auf 3/4, wenn gerade kein Cue läuft: Ein
    /// Kanalpaar hat einen Namen. Sonst wechselte die Bedeutung derselben
    /// zwei Buchsen mit dem Zustand einer anderen Einstellung.
    fn noetige_kanaele(self) -> u16 {
        match self {
            Busart::Cue => 4,
            Busart::Booth => 6,
        }
    }

    /// Der erste Kanal des Paares, 0-basiert.
    fn erster_kanal(self) -> usize {
        match self {
            Busart::Cue => bus::CUE_ERSTER_KANAL,
            Busart::Booth => bus::BOOTH_ERSTER_KANAL,
        }
    }

    fn kanalpaar(self) -> &'static str {
        match self {
            Busart::Cue => "3/4",
            Busart::Booth => "5/6",
        }
    }
}

/// Baut aus einem Plan den fertigen Bus: Stream, Ring und Auskunft.
///
/// Scheitert der Streambau, läuft die Engine ohne diesen Bus weiter und trägt
/// den Grund ein. Ein zweiter Ausgang, der nicht kommt, darf nicht die Musik
/// mitnehmen.
fn baue_bus(
    plan: Busplan,
    grund: Option<String>,
    haupt: &Hauptausgang<'_>,
    stumm: bool,
    art: Busart,
    streams: &mut Vec<cpal::Stream>,
) -> (Busgriff, Option<bus::BusSender>) {
    match plan {
        Busplan::Aus => (
            Busgriff {
                fehler: grund,
                ..Busgriff::default()
            },
            None,
        ),
        Busplan::GleicherStream => (
            Busgriff {
                weg: BusWeg::GleicherStream,
                profil: Some(haupt.profil.clone()),
                geraet: Some(haupt.name.to_string()),
                ..Busgriff::default()
            },
            None,
        ),
        Busplan::Geraet {
            geraet,
            konfiguration,
            name,
            profil,
        } => {
            let (sender, empfaenger, stand) = bus::ringe(haupt.profil.abtastrate);
            let ziel_frames = empfaenger.ziel_frames();
            match baue_bus_stream(
                &geraet,
                konfiguration,
                Arc::clone(&stand),
                empfaenger,
                stumm,
            ) {
                Ok(s) => {
                    streams.push(s);
                    (
                        Busgriff {
                            profil: Some(Geraeteprofil {
                                stumm: Some(stumm),
                                ..profil
                            }),
                            weg: BusWeg::ZweiterStream,
                            geraet: Some(name),
                            fehler: None,
                            stand,
                            ziel_frames,
                        },
                        Some(sender),
                    )
                }
                Err(e) => (
                    Busgriff {
                        fehler: Some(format!("{}-Stream liess sich nicht bauen: {e}", art.wort())),
                        ..Busgriff::default()
                    },
                    None,
                ),
            }
        }
    }
}

/// Übersetzt Weg und Ring in das Ziel, das der Callback braucht.
///
/// `None` heisst: Dieser Bus wird gar nicht erst eingehängt — dann rechnet
/// der Mixer ihn nicht, und seine Rampe wird gesetzt statt gerampt.
fn busziel(weg: BusWeg, sender: Option<bus::BusSender>, art: Busart) -> Option<Busziel> {
    match (weg, sender) {
        (BusWeg::GleicherStream, _) => Some(Busziel::GleicherStream {
            erster_kanal: art.erster_kanal(),
        }),
        (BusWeg::ZweiterStream, Some(s)) => Some(Busziel::Ring(s)),
        _ => None,
    }
}

#[cfg_attr(not(windows), allow(clippy::large_enum_variant))] // dort wiegt ein `cpal::Device` mehr; es gibt höchstens zwei zugleich
enum Busplan {
    /// Kein zweiter Ausgang.
    Aus,
    /// Das eigene Kanalpaar desselben Streams — 3/4 beim Cue, 5/6 beim Booth.
    GleicherStream,
    /// Ein eigenes Gerät mit seiner Konfiguration.
    Geraet {
        geraet: cpal::Device,
        konfiguration: cpal::StreamConfig,
        name: String,
        profil: Geraeteprofil,
    },
}

/// Entscheidet, wie ein zweiter Ausgang angeschlossen wird — vor jedem
/// Streambau.
///
/// Ein wortloses „geht nicht" wäre auf einer Bühne dasselbe wie ein Defekt.
///
/// Eine Funktion für beide Busse.
struct Hauptausgang<'a> {
    name: &'a str,
    profil: &'a Geraeteprofil,
}

fn ist_gemeinsamer_endpunkt(
    wunsch_id: Option<&str>,
    wunsch_name: &str,
    haupt_id: Option<&str>,
    haupt_name: &str,
) -> bool {
    match wunsch_id {
        Some(id) => haupt_id == Some(id),
        None => wunsch_name == haupt_name,
    }
}

fn plane_bus(
    host: &cpal::Host,
    wunsch: Option<&str>,
    endpunkt: Option<&str>,
    haupt: &Hauptausgang<'_>,
    art: Busart,
) -> (Busplan, Option<String>) {
    if wunsch.is_none() && endpunkt.is_none() {
        return (Busplan::Aus, None);
    }
    let gesucht = wunsch.or(endpunkt).unwrap_or("");
    let wort = art.wort();
    if ist_gemeinsamer_endpunkt(
        endpunkt,
        gesucht,
        haupt.profil.endpunkt_id.as_deref(),
        haupt.name,
    ) {
        let noetig = art.noetige_kanaele();
        if haupt.profil.kanaele >= noetig {
            return (Busplan::GleicherStream, None);
        }
        return (
            Busplan::Aus,
            Some(format!(
                "Das Gerät {} hat nur {} Kanäle. Für den {wort}-Weg auf Kanal {} braucht es {noetig}.",
                haupt.name,
                haupt.profil.kanaele,
                art.kanalpaar()
            )),
        );
    }
    let geraet = if let Some(endpunkt) = endpunkt {
        endpunkt
            .parse::<cpal::DeviceId>()
            .ok()
            .filter(|id| id.host() == host.id() && !id.id().is_empty())
            .and_then(|id| host.device_by_id(&id))
            .filter(|d| d.supports_output())
    } else {
        match host.output_devices() {
            Ok(mut geraete) => geraete.find(|g| g.description().is_ok_and(|b| b.name() == gesucht)),
            Err(e) => return (Busplan::Aus, Some(format!("Geräte nicht aufzählbar: {e}"))),
        }
    };
    let Some(geraet) = geraet else {
        return (
            Busplan::Aus,
            Some(format!("{wort}-Endpunkt {gesucht} ist nicht verfügbar.")),
        );
    };
    let name = geraet
        .description()
        .map(|b| b.name().to_string())
        .unwrap_or_else(|_| gesucht.to_string());
    let konfiguration = match geraet.default_output_config() {
        Ok(k) => k,
        Err(e) => return (Busplan::Aus, Some(format!("{wort}-Gerät {name}: {e}"))),
    };
    let format = konfiguration.sample_format();
    if format != cpal::SampleFormat::F32 {
        return (
            Busplan::Aus,
            Some(format!(
                "{wort}-Gerät {name} bietet nur {format:?}. DJ HADES rechnet in f32."
            )),
        );
    }
    if konfiguration.sample_rate() != haupt.profil.abtastrate {
        return (
            Busplan::Aus,
            Some(format!(
                "{wort}-Gerät {name} läuft mit {} Hz, das Ausgabegerät mit {} Hz. Beide am Rechner auf dieselbe Rate stellen.",
                konfiguration.sample_rate(),
                haupt.profil.abtastrate
            )),
        );
    }
    let generation = match naechste_stream_generation() {
        Ok(n) => n,
        Err(e) => return (Busplan::Aus, Some(e)),
    };
    let profil = Geraeteprofil {
        endpunkt_id: geraet.id().ok().map(|id| id.to_string()),
        backend: host.id().name().to_string(),
        sampleformat: format!("{format:?}"),
        stream_generation: generation,
        abtastrate: konfiguration.sample_rate(),
        kanaele: konfiguration.channels(),
        pufferwahl: "system".into(),
        puffer_frames: 0,
        puffer_min_frames: None,
        puffer_max_frames: None,
        format_bestaetigt: false,
        // Beide setzt erst der Bau (`baue_bus`) bzw. das Lesen (`AudioHandle::busprofil`).
        stumm: None,
        echtzeit_verweigert: None,
    };
    (
        Busplan::Geraet {
            geraet,
            konfiguration: konfiguration.into(),
            name,
            profil,
        },
        None,
    )
}

/// Baut den eigenen Stream eines Busses — Kopfhörer oder Booth.
///
/// Sein Callback tut nur eins — aus dem Ring lesen. Er kennt den Mixer
/// nicht, er rechnet nichts, und er wartet nie.
fn baue_bus_stream(
    geraet: &cpal::Device,
    konfiguration: cpal::StreamConfig,
    stand: Arc<BusStand>,
    empfaenger: bus::BusEmpfaenger,
    stumm: bool,
) -> Result<cpal::Stream, String> {
    let kanaele = usize::from(konfiguration.channels);
    let mut empf = empfaenger.mit_kanaelen(kanaele).mit_stumm(stumm);
    let stand_zeit = Arc::clone(&stand);
    let stand_fehler = Arc::clone(&stand);
    // Der Zeitstempel des letzten Aufrufs, für die Lücke dazwischen. Ein `Copy`-Wert
    // in der Closure, kein geteilter Zustand.
    let mut letzter_aufruf: Option<cpal::StreamInstant> = None;

    let stream = geraet
        .build_output_stream(
            konfiguration,
            move |daten: &mut [f32], info: &cpal::OutputCallbackInfo| {
                // Echtzeitkontext. Zwei Subtraktionen, zwei Stores, ein Blick
                // in den Ring — keine Allokation, kein Lock, kein Panic
                // (`saturating_duration_since` kann nicht panicken).
                let zeit = info.timestamp();
                let latenz = zeit.playback.saturating_duration_since(zeit.callback);
                stand_zeit.latenz_us.store(
                    latenz.as_micros().min(u128::from(u32::MAX)) as u32,
                    Ordering::Relaxed,
                );
                if let Some(vorher) = letzter_aufruf {
                    let luecke = zeit.callback.saturating_duration_since(vorher);
                    // Immer in `lueckeMaxUs`, im Betrieb auch in `lueckeMaxBetriebUs`: ein Load und
                    // ein oder zwei `fetch_max`.
                    stand_zeit.melde_luecke(luecke.as_micros().min(u128::from(u32::MAX)) as u32);
                }
                letzter_aufruf = Some(zeit.callback);
                empf.fuelle(daten);
                stand_zeit.herzschlag.fetch_add(1, Ordering::Relaxed);
            },
            move |fehler: cpal::Error| {
                // Echtzeitkontext: nur Atomics, kein Logging.
                streamwache::melde_bus(&stand_fehler, fehler.kind());
            },
            None,
        )
        .map_err(|e| e.to_string())?;

    stand.format_bestaetigt.store(true, Ordering::Release);
    stream.play().map_err(|e| e.to_string())?;
    Ok(stream)
}

/// Was die Suche nach einem Gerätenamen in einer Liste findet: Zwei Geräte können denselben Namen tragen —
/// zwei gleiche USB-Interfaces, zwei Endpunkte desselben Treibers. Eine reine Funktion über die Namen, damit
/// die Fälle ohne Hardware prüfbar sind.
#[derive(Debug, Clone, PartialEq, Eq)]
pub(crate) enum Namenstreffer {
    /// Kein Gerät dieses Namens. Die Engine nimmt das Standardgerät und sagt es (`wunsch_erfuellt: false`).
    Keiner,
    /// Genau eines, an dieser Stelle der Liste.
    Eines(usize),
    /// Mehrere gleichnamige, an diesen Stellen. Die Engine nimmt das erste und sagt es im Protokoll; mit dem
    /// Namen allein ist das zweite nicht wählbar. Eindeutig ist die Endpunkt-ID: `cpal` 0.18.2 liefert unter
    /// WASAPI eine `DeviceId` (`wasapi:` plus die Endpunkt-ID von Windows).
    Mehrere(Vec<usize>),
}

/// Sucht `gesucht` genau (ohne Groß- und Kleinschreibung zu verbiegen) in `namen`.
pub(crate) fn suche_namen<S: AsRef<str>>(namen: &[S], gesucht: &str) -> Namenstreffer {
    #[cfg(test)]
    if crate::ressourcen::mutanten::aktiv("namen_erster") {
        return match namen.iter().position(|n| n.as_ref() == gesucht) {
            Some(i) => Namenstreffer::Eines(i),
            None => Namenstreffer::Keiner,
        };
    }
    let stellen: Vec<usize> = namen
        .iter()
        .enumerate()
        .filter(|(_, n)| n.as_ref() == gesucht)
        .map(|(i, _)| i)
        .collect();
    match stellen.len() {
        0 => Namenstreffer::Keiner,
        1 => Namenstreffer::Eines(stellen[0]),
        _ => Namenstreffer::Mehrere(stellen),
    }
}

/// ID-Vorrang ohne Namensverwechslung bei doppelten Anzeigenamen.
/// Ein fehlender ausdrücklich gewählter Endpunkt wird als Fehler gemeldet.
/// Ein anderes Gerät gleichen Namens erfüllt diesen Wunsch nicht.
fn waehle_geraet_mit_id(
    host: &cpal::Host,
    wunsch: Option<&str>,
    endpunkt: Option<&str>,
) -> Result<(cpal::Device, bool), AudioFehler> {
    let Some(endpunkt) = endpunkt else {
        return waehle_geraet(host, wunsch);
    };
    if let Ok(id) = endpunkt.parse::<cpal::DeviceId>()
        && id.host() == host.id()
        && !id.id().is_empty()
        && let Some(geraet) = host.device_by_id(&id).filter(|d| d.supports_output())
    {
        return Ok((geraet, true));
    }
    Err(AudioFehler::Konfiguration(format!(
        "Der gewählte Ausgabe-Endpunkt ist nicht verfügbar: {endpunkt}"
    )))
}

/// Sucht das gewünschte Gerät, sonst das Standardgerät.
///
/// Die Oberfläche muss sagen können, dass etwas anderes läuft als eingestellt —
/// stillschweigend auf die Bildschirmlautsprecher auszuweichen ist auf einer Bühne
/// fatal.
fn waehle_geraet(
    host: &cpal::Host,
    wunsch: Option<&str>,
) -> Result<(cpal::Device, bool), AudioFehler> {
    if let Some(gesucht) = wunsch {
        match host.output_devices() {
            Ok(geraete) => {
                // Kompatibilitätsweg ohne native ID: Zwei Geräte können den Namen teilen. Geräte
                // ohne lesbare Beschreibung zählen nicht.
                let mit_namen: Vec<(cpal::Device, String)> = geraete
                    .filter_map(|g| {
                        let name = g.description().ok()?.name().to_string();
                        Some((g, name))
                    })
                    .collect();
                let namen: Vec<&str> = mit_namen.iter().map(|(_, n)| n.as_str()).collect();
                let stelle = match suche_namen(&namen, gesucht) {
                    Namenstreffer::Keiner => None,
                    Namenstreffer::Eines(i) => Some(i),
                    Namenstreffer::Mehrere(stellen) => {
                        warn!(
                            geraet = gesucht,
                            anzahl = stellen.len(),
                            "mehrere Ausgabegeräte tragen diesen Namen — das erste wird genommen, das andere ist mit dem Namen allein nicht wählbar"
                        );
                        stellen.first().copied()
                    }
                };
                if let Some((g, _)) = stelle.and_then(|i| mit_namen.into_iter().nth(i)) {
                    info!(geraet = gesucht, "gewünschtes Ausgabegerät gefunden");
                    return Ok((g, true));
                }
                warn!(
                    geraet = gesucht,
                    "gewünschtes Ausgabegerät ist nicht da — es läuft das Standardgerät"
                );
            }
            Err(e) => warn!("Geräte nicht aufzählbar ({e}) — es läuft das Standardgerät"),
        }
    }

    let geraet = host
        .default_output_device()
        .ok_or(AudioFehler::KeinGeraet)?;
    Ok((konkreter_standard(host, geraet), wunsch.is_none()))
}

/// Der Standard als konkreter Endpunkt statt als cpals virtuelles Standardgerät.
///
/// Warum. cpal 0.18.2 öffnet `DeviceHandle::DefaultOutput` über `ActivateAudioInterfaceAsync` und hängt einen
/// `DefaultDeviceMonitor` an den Stream. Dessen Rückrufe `OnDeviceStateChanged` und `OnDeviceRemoved` rufen
/// `current_default_endpoint` und damit `CoInitializeEx(COINIT_APARTMENTTHREADED)` — auf einem Faden von Windows,
/// und geben es nie frei.
fn konkreter_standard(host: &cpal::Host, standard: cpal::Device) -> cpal::Device {
    standard
        .id()
        .ok()
        .and_then(|id| host.device_by_id(&id))
        .filter(|d| d.supports_output())
        .unwrap_or(standard)
}

/// Die Endpunkt-ID des jetzigen Windows-Standards für die Ausgabe. Steuer-Pfad: Der Wachhund fragt sie
/// einmal je Sekunde, wenn der laufende Stream dem Standard folgt. `None`: kein Standard oder nicht lesbar.
fn standard_endpunkt_jetzt() -> Option<String> {
    cpal::default_host()
        .default_output_device()
        .and_then(|d| d.id().ok())
        .map(|id| id.to_string())
}

/// Hat der Strom seinen Verlust schon gemeldet, ist `format_bestaetigt` gelöscht und bleibt es
/// ([`streamwache::melde_master`]): Der Wächter baut längst neu, und der stille Callback ist die Folge — `None`.
/// `neuaufbau_grund` taugt als Zeichen nicht: Der Wächter leert ihn beim Lesen.
///
/// Ohne Meldung ist es der Fall, ein toter Callback, den sonst niemand bemerkt.
fn grund_bei_stillstand(telemetrie: &Telemetrie) -> Option<u32> {
    telemetrie
        .format_bestaetigt
        .load(Ordering::Acquire)
        .then_some(neuaufbaugrund::THREAD_TOT)
}

/// Ob der Tonfaden steht. Im Lauf genügen zwei Runden ohne Fortschritt: Bei ~10 ms Periode wären das rund fünfzig
/// ausgefallene Callbacks, und das ist kein Zufall mehr. Vor dem ersten Block sind es acht, denn ein Funkkopfhörer
/// braucht zum Öffnen länger als eine halbe Sekunde.
fn steht_still(herzschlag: u64, stille_runden: u32) -> bool {
    stille_runden >= if herzschlag == 0 { 8 } else { 2 }
}

/// Ein Gerät, das jemand abzieht, sagt nichts über den Ausgang.
fn ausgang_traegt_nicht(herzschlag: u64, grund: Option<u32>) -> bool {
    grund.is_some() && herzschlag < 100
}

/// Bewacht den Audio-Thread.
///
/// Ein `panic!` im Callback beendet lautlos den Thread, den cpal verwaltet —
/// kein Fehler-Callback, kein Absturz, einfach Stille. Der Herzschlag-Zähler
/// macht genau das sichtbar.
#[allow(clippy::too_many_arguments)] // Ein Faden, dessen Griffe alle vom Aufbau kommen.
fn wachhund(
    telemetrie: &Arc<Telemetrie>,
    bus_staende: &[Arc<BusStand>; 2],
    beenden: &Arc<AtomicBool>,
    abtastrate: u32,
    mut muell: rtrb::Consumer<Abfall>,
    aufnahme_an: &Arc<AtomicBool>,
    zeitlinien: &ereignisleitung::EreignisStand,
    standard_endpunkt: Option<String>,
    eigener_ausgang: bool,
) {
    let mut letzter_herzschlag = telemetrie.herzschlag.load(Ordering::Relaxed);
    let mut stille_runden = 0u32;
    let mut gemeldet = false;
    // Einmal je Sekunde den Windows-Standard nachsehen, solange der Stream ihm folgt; höchstens ein Auftrag.
    let mut standard_runde = 0u32;
    let mut standard_gemeldet = false;
    let mut takt_waechter = TaktWaechter::default();
    let mut ausfall = (0.0f32, 0.0f32);
    let mut lagebeobachter = systemlage::Lagebeobachter::default();
    let wachbeginn = Instant::now();
    let mut bus_waechter = [
        streamwache::Streamwache::default(),
        streamwache::Streamwache::default(),
    ];
    // Die Entsorgungszähler sind prozessweit: Gemeldet wird, was seit diesem Wachhund dazukam.
    let mut letzte_bremse = entsorgung_stand().gebremst;

    while !beenden.load(Ordering::Relaxed) {
        std::thread::sleep(WACHHUND_INTERVALL);

        // Verdrängte Tracks freigeben. Hier ist das erlaubt — dies ist nicht der Callback,
        // sondern der Steuer-Thread des Audio-Pfads.
        let mut abgetragen = 0usize;
        while let Ok(alt) = muell.pop() {
            drop(alt);
            abgetragen += 1;
        }
        if abgetragen > 0 {
            debug!(abgetragen, "verdrängte Tracks freigegeben");
        }
        klangbank::sieh_nach();

        // Hat die Entsorgung den Kopf der Befehlsschlange angehalten, seit wir zuletzt hinsahen? Dann wartete
        // jeder Befehl dahinter mit — auch ein Stop — bis zu dieser Leerung (höchstens ein Wachhundintervall).
        let entsorgung = entsorgung_stand();
        if entsorgung.gebremst > letzte_bremse {
            warn!(
                neu = entsorgung.gebremst - letzte_bremse,
                gebremst = entsorgung.gebremst,
                muell_belegt_max = entsorgung.muell_belegt_max,
                "Entsorgung blockiert: Der Kopf der Befehlsschlange wartete auf Platz im Müllkanal, jeder Befehl dahinter wartete mit"
            );
            letzte_bremse = entsorgung.gebremst;
        }

        // Den Takt nachsehen und, wenn etwas passiert ist, eine Zeile schreiben.
        lagebeobachter.runde();
        // Der Rechner schuftet: Der Ausgang legt Vorrat an, bevor Windows seinen Faden zum ersten Mal anhält.
        telemetrie
            .vorsorge
            .store(lagebeobachter.vorsorge(), Ordering::Relaxed);
        let fenster = telemetrie.takt.lies();
        takt_waechter.merke(telemetrie.takt.nimm_juengste());
        let (still_ms, halt_ms) = telemetrie.takt.nimm_ausfall();
        ausfall = (ausfall.0.max(still_ms), ausfall.1.max(halt_ms));
        if let Some(m) = takt_waechter.pruefe(&fenster, Instant::now()) {
            let (still_ms, halt_ms) = std::mem::take(&mut ausfall);
            let vorrat_ms = telemetrie.takt.vorrat_ms();
            let system = lagebeobachter.lage(Instant::now());
            let kanaele = telemetrie.kanaele.load(Ordering::Relaxed);
            let decks_spielen = telemetrie
                .decks
                .iter()
                .filter(|d| d.laeuft.load(Ordering::Relaxed))
                .count();
            let aufnahme = aufnahme_an.load(Ordering::Relaxed);
            let studio = zeitlinien.spielt();
            let raster = telemetrie.seq_laeuft.load(Ordering::Relaxed);
            let stimmen = telemetrie.seq_live_voice_count.load(Ordering::Relaxed);
            match m.anlass {
                TaktAnlass::Aussetzer => warn!(
                    luecken2 = m.luecken2,
                    neu = m.neue_luecken2,
                    luecke_ms = m.luecke_ms,
                    dauer_ms = m.dauer_ms,
                    halt_ms,
                    still_ms,
                    vorrat_ms,
                    luecke_max_ms = m.luecke_max_ms,
                    dauer_max_ms = m.dauer_max_ms,
                    periode_ms = m.periode_ms,
                    kanaele,
                    decks_spielen,
                    aufnahme,
                    studio,
                    raster,
                    stimmen,
                    unterdrueckt = m.unterdrueckt,
                    %system,
                    "Aussetzer: Das Gerät hatte nichts mehr zu spielen"
                ),
                TaktAnlass::NeueLuecke => info!(
                    luecken2 = m.luecken2,
                    luecke_ms = m.luecke_ms,
                    dauer_ms = m.dauer_ms,
                    halt_ms,
                    still_ms,
                    vorrat_ms,
                    luecke_max_ms = m.luecke_max_ms,
                    dauer_max_ms = m.dauer_max_ms,
                    periode_ms = m.periode_ms,
                    kanaele,
                    decks_spielen,
                    aufnahme,
                    studio,
                    raster,
                    stimmen,
                    unterdrueckt = m.unterdrueckt,
                    %system,
                    "neue grösste Eintrittslücke — noch kein Aussetzer, aber weniger Reserve"
                ),
                TaktAnlass::NeueDauer => info!(
                    luecken2 = m.luecken2,
                    luecke_ms = m.luecke_ms,
                    dauer_ms = m.dauer_ms,
                    halt_ms,
                    still_ms,
                    vorrat_ms,
                    luecke_max_ms = m.luecke_max_ms,
                    dauer_max_ms = m.dauer_max_ms,
                    periode_ms = m.periode_ms,
                    kanaele,
                    decks_spielen,
                    aufnahme,
                    studio,
                    raster,
                    stimmen,
                    unterdrueckt = m.unterdrueckt,
                    %system,
                    "neue längste Rechenzeit im Callback"
                ),
            }
        }

        // Wechselt der Windows-Standard, baut derselbe Weg neu wie bei einem Gerätewechsel (`GERAET_GEWECHSELT`).
        // Steuer-Pfad, höchstens einmal je Sekunde ein COM-Aufruf in diesem Faden.
        if let Some(gebaut) = standard_endpunkt.as_deref()
            && !standard_gemeldet
        {
            standard_runde = standard_runde.wrapping_add(1);
            if standard_runde.is_multiple_of(4)
                && let Some(jetzt) = standard_endpunkt_jetzt()
                && jetzt != gebaut
            {
                info!(
                    bisher = gebaut,
                    jetzt = %jetzt,
                    "Windows-Standard der Ausgabe gewechselt — Neuaufbau auf dem neuen Standard"
                );
                streamwache::melde_master(telemetrie, cpal::ErrorKind::DeviceChanged);
                standard_gemeldet = true;
            }
        }

        let abriss = telemetrie.abriss.swap(0, Ordering::Relaxed);
        if abriss != 0 {
            // Der Zahlenwert ist der von Windows, etwa 0x88890004: Das Gerät ist weg.
            warn!(code = %format_args!("{:#010x}", abriss as u32), "Windows hat den Tonstrom beendet");
        }

        // Fehler des Tonstroms auswerten und in Sprache übersetzen.
        let code = telemetrie
            .letzter_fehler
            .swap(fehlercode::KEINER, Ordering::Relaxed);
        match code {
            fehlercode::KEINER => {}
            fehlercode::GERAET_GEWECHSELT => {
                info!("{}", fehlercode::klartext(code));
            }
            fehlercode::XRUN => {
                warn!(
                    xruns = telemetrie.xruns.load(Ordering::Relaxed),
                    last_spitze = telemetrie.last_spitze(),
                    system = %lagebeobachter.lage(Instant::now()),
                    "{}",
                    fehlercode::klartext(code)
                );
            }
            _ => {
                warn!("{}", fehlercode::klartext(code));
            }
        }

        // Und dasselbe für die zweiten Ausgänge, getrennt gezählt: Ein Xrun am Kopfhörer
        // ist kein Xrun an der Anlage und keiner in der Kabine.
        for ((stand, wort), waechter) in bus_staende
            .iter()
            .zip(["Cue-Ausgang", "Booth-Ausgang"])
            .zip(bus_waechter.iter_mut())
        {
            let code = stand
                .letzter_fehler
                .swap(fehlercode::KEINER, Ordering::Relaxed);
            if code != fehlercode::KEINER {
                warn!(
                    unterlauf = stand.unterlauf.load(Ordering::Relaxed),
                    ueberlauf = stand.ueberlauf.load(Ordering::Relaxed),
                    "{wort}: {}",
                    fehlercode::klartext(code)
                );
            }
            // Auch ein verschwundener Kopfhörer kommt nur mit einem Neuaufbau wieder, aber
            // nicht sofort: Der Neuaufbau risse Anlage, Aufnahme und Studio mit. Hier steht
            // nur, dass dieser Weg fehlt; wann gebaut wird, entscheidet der Wächter in
            // `server/neuaufbau.rs`.
            let steht = waechter.pruefe(
                stand.format_bestaetigt.load(Ordering::Acquire),
                stand.herzschlag.load(Ordering::Relaxed),
                wachbeginn.elapsed(),
            );
            if steht {
                stand.format_bestaetigt.store(false, Ordering::Release);
                warn!("{wort}: Callback antwortet nicht");
            }
            if stand.neuaufbau_noetig.swap(false, Ordering::AcqRel)
                || code == fehlercode::NEUAUFBAU_NOETIG
                || steht
            {
                stand.ausgefallen.store(true, Ordering::Release);
                warn!("{wort} ist ausgefallen — Anlage, Aufnahme und Studio laufen weiter");
            }
        }

        // Herzschlag prüfen.
        let jetzt = telemetrie.herzschlag.load(Ordering::Relaxed);
        if jetzt == letzter_herzschlag {
            stille_runden += 1;
            if steht_still(jetzt, stille_runden) && !gemeldet {
                let grund = grund_bei_stillstand(telemetrie);
                if eigener_ausgang && ausgang_traegt_nicht(jetzt, grund) {
                    AUSGANG_VERSAGT.store(true, Ordering::Relaxed);
                }
                if let Some(grund) = grund {
                    error!(
                        herzschlag = jetzt,
                        system = %lagebeobachter.lage(Instant::now()),
                        "Audio-Thread antwortet nicht mehr — kein Ton. \
                         Wahrscheinlich ein Panic im Callback oder ein verschwundenes Gerät."
                    );
                    // Hier wird gehandelt, nicht nur gemeldet.
                    telemetrie.neuaufbau_grund.store(grund, Ordering::Relaxed);
                } else {
                    info!("Kein Herzschlag mehr — das Gerät ist weg, der Neuaufbau läuft schon");
                }
                gemeldet = true;
            }
        } else {
            if gemeldet {
                info!("Audio-Thread arbeitet wieder");
            }
            stille_runden = 0;
            gemeldet = false;
            letzter_herzschlag = jetzt;
        }
    }

    info!(abtastrate, "Audio-Thread beendet");
}
#[cfg(test)]
mod tests {
    use super::*;

    #[test]
    fn gleiche_anzeigenamen_verwechseln_keine_nativeren_endpunkte() {
        assert!(!ist_gemeinsamer_endpunkt(
            Some("wasapi:zwei"),
            "Interface",
            Some("wasapi:eins"),
            "Interface"
        ));
        assert!(ist_gemeinsamer_endpunkt(
            Some("wasapi:eins"),
            "umbenannt",
            Some("wasapi:eins"),
            "Interface"
        ));
        assert!(!ist_gemeinsamer_endpunkt(
            Some("wasapi:eins"),
            "Interface",
            None,
            "Interface"
        ));
        assert!(
            ist_gemeinsamer_endpunkt(None, "Interface", Some("wasapi:eins"), "Interface"),
            "Altdateien behalten den Namenweg"
        );
    }
    use crate::deck::DeckId;

    /// Ein langsames Gerät bekommt beim Öffnen zwei Sekunden, ein laufendes gilt nach einer halben als tot.
    #[test]
    fn ein_langsames_oder_abgezogenes_geraet_kostet_den_eigenen_ausgang_nicht() {
        assert!(!steht_still(0, 7) && steht_still(0, 8));
        assert!(!steht_still(1, 1) && steht_still(1, 2));
        let tot = Some(neuaufbaugrund::THREAD_TOT);
        assert!(ausgang_traegt_nicht(0, tot) && ausgang_traegt_nicht(99, tot));
        assert!(!ausgang_traegt_nicht(100, tot), "er lief schon");
        assert!(!ausgang_traegt_nicht(0, None), "das Gerät ist weg");
    }

    /// Der Wachhund verdächtigt den Callback nur, wenn der Strom seinen Verlust nicht selbst gemeldet hat — dann
    /// aber muss er es, sonst fehlt der Neuaufbau.
    #[test]
    fn ein_gemeldeter_verlust_ist_kein_absturzverdacht() {
        let t = Telemetrie::default();
        t.format_bestaetigt.store(true, Ordering::Release);
        assert_eq!(
            grund_bei_stillstand(&t),
            Some(neuaufbaugrund::THREAD_TOT),
            "ein toter Callback ohne Meldung"
        );
        // Ein Xrun ist kein Verlust.
        streamwache::melde_master(&t, cpal::ErrorKind::Xrun);
        assert!(grund_bei_stillstand(&t).is_some());

        for art in [
            cpal::ErrorKind::DeviceNotAvailable,
            cpal::ErrorKind::StreamInvalidated,
            cpal::ErrorKind::DeviceChanged,
        ] {
            t.format_bestaetigt.store(true, Ordering::Release);
            streamwache::melde_master(&t, art);
            // Der Wächter hat den Auftrag schon geholt, und ein späterer Xrun überschreibt die letzte Diagnose.
            t.neuaufbau_grund
                .store(neuaufbaugrund::KEINER, Ordering::Relaxed);
            streamwache::melde_master(&t, cpal::ErrorKind::Xrun);
            assert_eq!(grund_bei_stillstand(&t), None, "{art:?}");
        }
    }

    /// Zwei Geräte mit demselben Namen sind mehrdeutig, nicht eindeutig: Mit dem Namen allein ist das zweite
    /// nicht wählbar.
    #[test]
    fn ein_name_der_zweimal_vorkommt_ist_mehrdeutig() {
        let namen = [
            "Lautsprecher (USB Audio)",
            "Monitore",
            "Lautsprecher (USB Audio)",
        ];
        assert_eq!(
            suche_namen(&namen, "Lautsprecher (USB Audio)"),
            Namenstreffer::Mehrere(vec![0, 2]),
            "zwei gleichnamige Geräte sind mehrdeutig"
        );
        // Kontrollfall: Ein einmaliger Name trifft genau ein Gerät — ohne ihn bewiese die Mehrdeutigkeit oben nur,
        // dass die Suche nie „eindeutig“ sagt.
        assert_eq!(suche_namen(&namen, "Monitore"), Namenstreffer::Eines(1));
    }

    #[test]
    fn eine_unauffindbare_gespeicherte_auswahl_trifft_kein_geraet() {
        let namen = ["Monitore", "Lautsprecher (USB Audio)"];
        assert_eq!(suche_namen(&namen, "Kopfhörer"), Namenstreffer::Keiner);
        assert_eq!(
            suche_namen(&namen, "monitore"),
            Namenstreffer::Keiner,
            "die Schreibweise zählt: Der gespeicherte Name ist exakt"
        );
        let leer: [&str; 0] = [];
        assert_eq!(suche_namen(&leer, "Monitore"), Namenstreffer::Keiner);
    }

    /// Das Wort, das ein Plan ueber sich sagt — fuer lesbare Zusicherungen.
    fn wort(plan: &Busplan) -> &'static str {
        match plan {
            Busplan::Aus => "aus",
            Busplan::GleicherStream => "gleicherStream",
            Busplan::Geraet { .. } => "geraet",
        }
    }

    fn test_hauptprofil(kanaele: u16) -> Geraeteprofil {
        Geraeteprofil {
            endpunkt_id: Some("wasapi:interface-1".into()),
            backend: "WASAPI".into(),
            sampleformat: "F32".into(),
            stream_generation: 1,
            abtastrate: 48_000,
            kanaele,
            pufferwahl: "default".into(),
            puffer_frames: 0,
            puffer_min_frames: None,
            puffer_max_frames: None,
            format_bestaetigt: false,
            stumm: None,
            echtzeit_verweigert: None,
        }
    }

    /// Cue und Booth teilen sich kein Kanalpaar.
    ///
    /// Vier Kanaele reichen fuer den Kopfhoerer auf 3/4 und nicht fuer
    /// den Booth: Der liegt auf 5/6 und rutscht nicht nach vorn, nur weil
    /// gerade kein Cue laeuft. Sonst wechselte die Bedeutung derselben zwei
    /// Buchsen mit dem Zustand einer anderen Einstellung.
    #[test]
    fn ein_kanalpaar_hat_einen_namen() {
        let host = cpal::default_host();
        let geraet = "Interface";
        let profil4 = test_hauptprofil(4);
        let haupt4 = Hauptausgang {
            name: geraet,
            profil: &profil4,
        };
        let profil6 = test_hauptprofil(6);
        let haupt6 = Hauptausgang {
            name: geraet,
            profil: &profil6,
        };

        // Vier Kanaele: Cue ja, Booth nein.
        let (cue, cue_grund) = plane_bus(&host, Some(geraet), None, &haupt4, Busart::Cue);
        assert_eq!(
            wort(&cue),
            "gleicherStream",
            "vier Kanaele reichen fuer 3/4"
        );
        assert!(cue_grund.is_none(), "und es gibt nichts zu erklaeren");

        let (booth, booth_grund) = plane_bus(&host, Some(geraet), None, &haupt4, Busart::Booth);
        assert_eq!(wort(&booth), "aus", "vier Kanaele reichen nicht fuer 5/6");
        let text = booth_grund.expect("eine Absage ohne Begruendung ist ein Defekt");
        assert!(
            text.contains("5/6") && text.contains("Booth") && text.contains(geraet),
            "die Begruendung muss Geraet, Bus und Kanalpaar nennen: {text}"
        );

        // Kontrolle: Sechs Kanaele, und der Booth kommt durch.
        let (booth6, grund6) = plane_bus(&host, Some(geraet), None, &haupt6, Busart::Booth);
        assert_eq!(wort(&booth6), "gleicherStream", "sechs Kanaele reichen");
        assert!(grund6.is_none());
        let (umbenannt, grund) = plane_bus(
            &host,
            Some("Umbenannt"),
            Some("wasapi:interface-1"),
            &haupt6,
            Busart::Booth,
        );
        assert_eq!(
            wort(&umbenannt),
            "gleicherStream",
            "die native ID ueberlebt eine Umbenennung"
        );
        assert!(grund.is_none());
        assert!(
            !ist_gemeinsamer_endpunkt(
                Some("wasapi:interface-2"),
                geraet,
                Some("wasapi:interface-1"),
                geraet
            ),
            "gleiche Namen sind keine gemeinsame native ID"
        );
    }

    /// Ein zweikanaliges Geraet traegt keinen zweiten Ausgang — und sagt warum.
    ///
    /// Ein wortloses „geht nicht" waere auf einer Buehne dasselbe wie ein
    /// Defekt. Kontrolle im selben Test: ohne Wunsch gibt es auch keine
    /// Begruendung, sonst stuende im Technik-Panel dauerhaft eine Klage
    /// ueber etwas, das niemand bestellt hat.
    #[test]
    fn zwei_kanaele_tragen_keinen_zweiten_ausgang() {
        let host = cpal::default_host();
        let profil = test_hauptprofil(2);
        let haupt = Hauptausgang {
            name: "Kopfhoerer",
            profil: &profil,
        };
        for art in [Busart::Cue, Busart::Booth] {
            let (plan, grund) = plane_bus(&host, Some("Kopfhoerer"), None, &haupt, art);
            assert_eq!(wort(&plan), "aus", "{:?} auf zwei Kanaelen", art);
            let text = grund.expect("eine Absage ohne Begruendung ist ein Defekt");
            assert!(
                text.contains("nur 2 Kanäle"),
                "{:?}: die Begruendung muss die Kanalzahl nennen: {text}",
                art
            );
        }

        let (plan, grund) = plane_bus(&host, None, None, &haupt, Busart::Booth);
        assert_eq!(wort(&plan), "aus");
        assert!(
            grund.is_none(),
            "ohne Wunsch gibt es nichts zu beklagen: {grund:?}"
        );
    }

    /// Jeder Bus meldet seinen eigenen Weg und sein eigenes Kanalpaar.
    #[test]
    fn die_busarten_bleiben_unterscheidbar() {
        assert_eq!(Busart::Cue.noetige_kanaele(), 4);
        assert_eq!(Busart::Booth.noetige_kanaele(), 6);
        assert_eq!(Busart::Cue.erster_kanal(), 2);
        assert_eq!(Busart::Booth.erster_kanal(), 4);
        assert_ne!(Busart::Cue.kanalpaar(), Busart::Booth.kanalpaar());
        assert_ne!(Busart::Cue.wort(), Busart::Booth.wort());
    }

    // -----------------------------------------------------------------------
    // Die Zeitmarke nimmt keinem Befehl den Platz
    // -----------------------------------------------------------------------

    /// Fuellt den Befehlsring bis auf `frei` Plaetze — am Zaehler der Marken
    /// vorbei: Die Fuellung geht direkt in den Sender, nicht durch `sende`.
    /// So bestimmt allein der Test, welcher Befehl der „sechzehnte" ist.
    fn ring_bis_auf(griff: &AudioHandle, frei: usize) {
        let mut sender = griff.kern.sender.lock().expect("Sender nicht vergiftet");
        while sender.ring.slots() > frei {
            sender
                .ring
                .push(AudioBefehl::TestTon(false))
                .expect("es war noch Platz");
        }
        assert_eq!(
            sender.ring.slots(),
            frei,
            "der Ring hat genau {frei} freie Plaetze"
        );
    }

    /// Alles, was im Ring liegt, in der Reihenfolge des Rings.
    fn ring_leeren(leser: &mut rtrb::Consumer<AudioBefehl>) -> Vec<AudioBefehl> {
        let mut alle = Vec::new();
        while let Ok(b) = leser.pop() {
            alle.push(b);
        }
        alle
    }

    fn ist_marke(b: &AudioBefehl) -> bool {
        matches!(b, AudioBefehl::Zeitmarke(_))
    }

    /// `sende` stellt jedem sechzehnten Befehl eine Diagnosezeitmarke voran. Ist der
    /// Ring voll, faellt sie und nicht der Klangbefehl.
    #[test]
    fn bei_einem_freien_platz_bekommt_der_befehl_ihn_und_nicht_die_zeitmarke() {
        let (griff, mut leser) = AudioHandle::fuer_test(8);
        ring_bis_auf(&griff, 1);
        // Der naechste Befehl ist der sechzehnte im Zyklus: Ihm geht eine Marke
        // voraus, sobald Platz fuer sie da ist.
        griff.befehle_gesendet.store(16, Ordering::Relaxed);
        let verworfen_vorher = griff.telemetrie.verworfene_befehle.load(Ordering::Relaxed);

        assert!(
            griff.sende(AudioBefehl::TestGainDb(-3.0)),
            "der Nutzbefehl gehoert auf den letzten freien Platz - die Diagnosemarke darf wegfallen"
        );
        assert_eq!(
            griff.telemetrie.verworfene_befehle.load(Ordering::Relaxed),
            verworfen_vorher,
            "ein angenommener Befehl ist kein verworfener"
        );

        let im_ring = ring_leeren(&mut leser);
        assert_eq!(im_ring.len(), 8, "der Ring war voll, und er ist es gewesen");
        assert!(
            matches!(im_ring.last(), Some(AudioBefehl::TestGainDb(db)) if *db == -3.0),
            "zuletzt liegt der Nutzbefehl: {:?}",
            im_ring.last()
        );
        assert!(
            !im_ring.iter().any(ist_marke),
            "ohne Platz fuer beide faellt die Marke"
        );
    }

    /// Die Gegenseite: Ist Platz fuer beide da, geht die Marke vor den Befehl.
    #[test]
    fn mit_platz_fuer_beide_geht_die_zeitmarke_vor_den_befehl() {
        for frei in [2_usize, 3] {
            let (griff, mut leser) = AudioHandle::fuer_test(8);
            ring_bis_auf(&griff, frei);
            griff.befehle_gesendet.store(32, Ordering::Relaxed);
            assert!(griff.sende(AudioBefehl::TestGainDb(-6.0)));
            let im_ring = ring_leeren(&mut leser);
            let neu = &im_ring[8 - frei..];
            assert!(
                matches!(neu, [AudioBefehl::Zeitmarke(_), AudioBefehl::TestGainDb(_)]),
                "bei {frei} freien Plaetzen: erst die Marke, dann der Befehl, bekam {neu:?}"
            );
        }
        // Und ein Befehl, der nicht an der Reihe ist, bekommt keine.
        let (griff, mut leser) = AudioHandle::fuer_test(8);
        griff.befehle_gesendet.store(17, Ordering::Relaxed);
        assert!(griff.sende(AudioBefehl::TestGainDb(-6.0)));
        let im_ring = ring_leeren(&mut leser);
        assert_eq!(im_ring.len(), 1);
        assert!(!ist_marke(&im_ring[0]));
    }

    /// Die Befehle reservieren ihre Plaetze zuerst; die Marken nehmen, was darueber
    /// hinaus frei ist.
    #[test]
    fn ein_stapel_der_ohne_marken_passt_wird_nie_wegen_einer_marke_abgewiesen() {
        // Drei Befehle, drei freie Plaetze, und der zweite waere ein sechzehnter.
        let (griff, mut leser) = AudioHandle::fuer_test(8);
        ring_bis_auf(&griff, 3);
        griff.befehle_gesendet.store(15, Ordering::Relaxed);
        let verworfen_vorher = griff.telemetrie.verworfene_befehle.load(Ordering::Relaxed);
        let stapel = vec![
            AudioBefehl::TestGainDb(-1.0),
            AudioBefehl::TestGainDb(-2.0),
            AudioBefehl::TestGainDb(-3.0),
        ];
        assert!(
            griff.sende_alle(stapel),
            "drei Befehle, drei Plaetze: der Stapel passt, die Marke faellt"
        );
        assert_eq!(
            griff.telemetrie.verworfene_befehle.load(Ordering::Relaxed),
            verworfen_vorher,
            "kein Befehl des Stapels ist verworfen"
        );
        let im_ring = ring_leeren(&mut leser);
        assert!(!im_ring.iter().any(ist_marke));
        let dbs: Vec<f32> = im_ring
            .iter()
            .filter_map(|b| match b {
                AudioBefehl::TestGainDb(db) => Some(*db),
                _ => None,
            })
            .collect();
        assert_eq!(
            dbs,
            vec![-1.0, -2.0, -3.0],
            "alle drei, in ihrer Reihenfolge"
        );

        // Kontrolle: Mit einem Platz mehr bekommt der zweite Befehl seine Marke.
        let (griff, mut leser) = AudioHandle::fuer_test(8);
        ring_bis_auf(&griff, 4);
        griff.befehle_gesendet.store(15, Ordering::Relaxed);
        assert!(griff.sende_alle(vec![
            AudioBefehl::TestGainDb(-1.0),
            AudioBefehl::TestGainDb(-2.0),
            AudioBefehl::TestGainDb(-3.0),
        ]));
        let im_ring = ring_leeren(&mut leser);
        assert_eq!(
            im_ring.iter().filter(|b| ist_marke(b)).count(),
            1,
            "mit Platz fuer die Marke bleibt sie"
        );

        // Und ein Stapel, der auch ohne Marken nicht passt, bleibt abgewiesen —
        // ganz, und gezaehlt.
        let (griff, mut leser) = AudioHandle::fuer_test(8);
        ring_bis_auf(&griff, 2);
        let verworfen_vorher = griff.telemetrie.verworfene_befehle.load(Ordering::Relaxed);
        assert!(!griff.sende_alle(vec![
            AudioBefehl::TestGainDb(-1.0),
            AudioBefehl::TestGainDb(-2.0),
            AudioBefehl::TestGainDb(-3.0),
        ]));
        assert_eq!(
            griff.telemetrie.verworfene_befehle.load(Ordering::Relaxed),
            verworfen_vorher + 3,
            "alle drei sind als verworfen gezaehlt"
        );
        assert_eq!(
            ring_leeren(&mut leser).len(),
            6,
            "und nichts davon liegt im Ring"
        );
    }

    /// Reglerbewegungen füllen den Ring.
    ///
    /// Der Ablauf hat seinen Kontrollfall mitten drin: Der Ring ist wirklich bis zur Reserve voll (ein
    /// Reglerbefehl scheitert und ist gezählt), Stop und Pause gehen durch (und sind nicht gezählt), und die
    /// Reserve selbst ist endlich — ohne die letzte Zusicherung bewiese „geht durch“ auch einen Ring ohne Grenze.
    #[test]
    fn bei_vollem_ring_bleibt_die_reserve_fuer_stop_und_pause() {
        const KAPAZITAET: usize = 4_096;
        let reserve = transport_reserve(KAPAZITAET);
        assert_eq!(reserve, 16, "ein 256stel der Kapazität");
        let (griff, mut leser) = AudioHandle::fuer_test(KAPAZITAET);

        let mut angenommen = 0usize;
        while griff.sende(AudioBefehl::TestGainDb(-6.0)) {
            angenommen += 1;
            assert!(angenommen <= KAPAZITAET, "der Ring wird nicht voll");
        }
        let frei = |griff: &AudioHandle| {
            griff
                .kern
                .sender
                .lock()
                .expect("Sender nicht vergiftet")
                .ring
                .slots()
        };
        assert_eq!(
            frei(&griff),
            reserve,
            "Reglerbefehle füllen den Ring bis auf die Reserve"
        );

        let verworfen_vorher = griff.telemetrie.verworfene_befehle.load(Ordering::Relaxed);
        assert!(!griff.sende(AudioBefehl::TestGainDb(-3.0)));
        assert_eq!(
            griff.telemetrie.verworfene_befehle.load(Ordering::Relaxed),
            verworfen_vorher + 1,
            "der abgewiesene Regler ist gezählt"
        );

        // Stop und Pause nehmen die Reserve — und sind nicht verworfen. Die Zeitmarken (jeder sechzehnte
        // Befehl) sind Diagnose und fallen weg, wenn kein Platz für sie bleibt; hier fiele die einzige Marke
        // des Ablaufs auf den letzten Platz der Reserve (der Zähler steht so, dass der sechzehnte Befehl
        // dort kommt), damit die Rechnung unten aufgeht.
        griff.befehle_gesendet.store(1, Ordering::Relaxed);
        assert!(
            griff.sende(AudioBefehl::DeckStop(DeckId::A)),
            "Stop bei vollem Ring"
        );
        assert!(
            griff.sende(AudioBefehl::DeckPause(DeckId::B)),
            "Pause bei vollem Ring"
        );
        assert_eq!(
            griff.telemetrie.verworfene_befehle.load(Ordering::Relaxed),
            verworfen_vorher + 1,
            "ein angenommener Stop ist kein verworfener"
        );

        // Auch die Reserve ist endlich: Die übrigen Plätze füllt das Anhalten, danach scheitert es.
        for _ in 0..reserve - 2 {
            assert!(griff.sende(AudioBefehl::DeckStop(DeckId::A)));
        }
        assert_eq!(frei(&griff), 0, "die Reserve ist aufgebraucht");
        assert!(
            !griff.sende(AudioBefehl::DeckStop(DeckId::A)),
            "auch die Reserve ist endlich"
        );

        let im_ring = ring_leeren(&mut leser);
        let anhalten = im_ring
            .iter()
            .filter(|b| matches!(b, AudioBefehl::DeckStop(_) | AudioBefehl::DeckPause(_)))
            .count();
        assert_eq!(
            anhalten, reserve,
            "genau die Reserve ist mit Anhalten belegt"
        );
    }

    /// Die Reserve gilt auch für Stapel (`sende_alle`): Ein Stapel mit mehr als Anhalten lässt sie frei, ein
    /// Stapel nur aus Anhalten darf sie nutzen.
    #[test]
    fn ein_stapel_laesst_die_reserve_frei_ausser_er_besteht_aus_anhalten() {
        const KAPAZITAET: usize = 4_096;
        let reserve = transport_reserve(KAPAZITAET);
        let (griff, mut leser) = AudioHandle::fuer_test(KAPAZITAET);
        // Drei Plätze mehr als die Reserve: Der Stapel aus drei Reglern bräuchte drei plus die Reserve.
        ring_bis_auf(&griff, reserve + 2);
        let verworfen_vorher = griff.telemetrie.verworfene_befehle.load(Ordering::Relaxed);
        assert!(
            !griff.sende_alle(vec![
                AudioBefehl::TestGainDb(-1.0),
                AudioBefehl::TestGainDb(-2.0),
                AudioBefehl::TestGainDb(-3.0),
            ]),
            "ein Stapel aus Reglern lässt die Reserve frei"
        );
        assert_eq!(
            griff.telemetrie.verworfene_befehle.load(Ordering::Relaxed),
            verworfen_vorher + 3,
            "alle drei sind als verworfen gezählt"
        );
        assert!(
            griff.sende_alle(vec![
                AudioBefehl::DeckStop(DeckId::A),
                AudioBefehl::DeckStop(DeckId::B),
                AudioBefehl::DeckPause(DeckId::A),
            ]),
            "ein Stapel aus Anhalten darf die Reserve nutzen"
        );
        let im_ring = ring_leeren(&mut leser);
        assert_eq!(
            im_ring.len(),
            KAPAZITAET - reserve - 2 + 3,
            "der Stapel aus Reglern liegt nicht im Ring, der aus Anhalten ganz"
        );
    }

    /// Kontrollfälle mitten im Ablauf: Was etwas anfängt (`SchnittPlay(true)`, `Seq(_, Start)`) bleibt
    /// draußen und ist gezählt, und die Reserve ist endlich.
    #[test]
    fn auch_das_anhalten_des_sequenzers_und_der_flaeche_nimmt_die_reserve() {
        use crate::commands::{SeqBefehl, Seqadresse};
        const KAPAZITAET: usize = 4_096;
        let reserve = transport_reserve(KAPAZITAET);
        let (griff, mut leser) = AudioHandle::fuer_test(KAPAZITAET);
        // Der Ring steht bis auf die Reserve voll (am Zähler der Marken vorbei, wie die Proben darüber). Der Zähler
        // steht so (15), dass der 32. Aufruf — der letzte, der noch in die Reserve passt — auf einen Marken-Takt
        // fällt, wo kein zweiter Platz mehr frei ist: Die Marke fällt weg, und die Rechnung unten geht auf.
        ring_bis_auf(&griff, reserve);
        griff.befehle_gesendet.store(15, Ordering::Relaxed);
        let verworfen_vorher = griff.telemetrie.verworfene_befehle.load(Ordering::Relaxed);

        // Was etwas anfängt, passt nicht in die Reserve — und ist gezählt.
        assert!(
            !griff.sende(AudioBefehl::SchnittPlay(true)),
            "Play der Fläche lässt die Reserve frei"
        );
        assert!(
            !griff.sende(SeqBefehl::Start.an(Seqadresse::Global)),
            "der Start des Sequenzers lässt die Reserve frei"
        );
        assert_eq!(
            griff.telemetrie.verworfene_befehle.load(Ordering::Relaxed),
            verworfen_vorher + 2,
            "beide abgewiesenen Befehle sind gezählt"
        );

        // Das Anhalten geht durch — und ist nicht gezählt.
        assert!(
            griff.sende(SeqBefehl::Stop.an(Seqadresse::Global)),
            "Stop des Sequenzers bei vollem Ring"
        );
        assert!(
            griff.sende(SeqBefehl::AlleNotenAus.an(Seqadresse::Deck(DeckId::B))),
            "alle Noten aus bei vollem Ring (der Verbindungsabriss)"
        );
        assert!(
            griff.sende(AudioBefehl::SchnittPlay(false)),
            "Stop der Fläche bei vollem Ring"
        );
        assert_eq!(
            griff.telemetrie.verworfene_befehle.load(Ordering::Relaxed),
            verworfen_vorher + 2,
            "ein angenommenes Anhalten ist kein verworfener Befehl"
        );

        // Auch diese Reserve ist endlich: Die übrigen Plätze füllt das Anhalten, danach scheitert es.
        while griff.sende(AudioBefehl::SchnittPlay(false)) {}
        let im_ring = ring_leeren(&mut leser);
        let anhalten = im_ring.iter().filter(|b| darf_reserve_nutzen(b)).count();
        assert_eq!(
            anhalten, reserve,
            "genau die Reserve ist mit Anhalten belegt, keinen Platz mehr"
        );
    }

    /// `callback::ENTSORGUNG` liegt in einem privaten Modul. Der Test hebt beide Zähler an (so, wie der Callback
    /// es tut) und liest sie über den Leser. Die Zähler sind prozessweit, andere Proben im selben Prozess heben
    /// sie ebenfalls an: Darum gilt „mindestens“, nie „genau“.
    #[test]
    fn die_zaehler_der_entsorgung_haben_einen_leser() {
        let vorher = entsorgung_stand();
        callback::ENTSORGUNG
            .gebremst
            .fetch_add(1, Ordering::Relaxed);
        callback::ENTSORGUNG
            .muell_belegt_max
            .fetch_max(vorher.muell_belegt_max + 5, Ordering::Relaxed);
        let nachher = entsorgung_stand();
        assert!(
            nachher.gebremst > vorher.gebremst,
            "die Blockade ist über den Leser sichtbar"
        );
        assert!(
            nachher.muell_belegt_max >= vorher.muell_belegt_max + 5,
            "die Belegung des Rückkanals ist über den Leser sichtbar"
        );
    }

    fn frei(griff: &AudioHandle) -> usize {
        griff
            .kern
            .sender
            .lock()
            .expect("Sender nicht vergiftet")
            .ring
            .slots()
    }

    /// Alles, was im Ring liegt, als der Callback es sähe: nur die Befehle, ohne Zeitmarken.
    fn ohne_marken(leser: &mut rtrb::Consumer<AudioBefehl>) -> Vec<AudioBefehl> {
        ring_leeren(leser)
            .into_iter()
            .filter(|b| !ist_marke(b))
            .collect()
    }

    #[test]
    fn ein_reglersturm_fuellt_den_ring_nicht_und_der_endwert_kommt_an() {
        const KAPAZITAET: usize = 4_096;
        const WERTE: usize = 10_000;
        let marke = sendespeicher::marke(KAPAZITAET);
        assert_eq!(marke, 16, "ein 256stel der Kapazität");
        let (griff, mut leser) = AudioHandle::fuer_test(KAPAZITAET);
        let a = DeckId::A;
        let wert = |i: usize| -(i as f32) * 0.001;
        for i in 0..WERTE {
            assert!(
                griff.sende(AudioBefehl::DeckGainDb(a, wert(i))),
                "der Wert {i} wurde abgewiesen: Der Ring ist vollgelaufen, statt dass der Speicher ihn aufnahm"
            );
        }
        let stau = KAPAZITAET - frei(&griff);
        assert!(
            stau <= marke + 2,
            "der Stau blieb an der Marke ({marke}), er stand bei {stau}"
        );
        assert_eq!(
            griff.kern.gespeichert.load(Ordering::Relaxed),
            1,
            "ein Schlüssel, ein wartender Wert"
        );
        let zusammengefasst = griff.kern.zusammengefasst.load(Ordering::Relaxed);
        assert!(
            zusammengefasst >= (WERTE - 2 * marke) as u64,
            "fast alle Werte sind zusammengefasst: {zusammengefasst} von {WERTE}"
        );
        assert_eq!(
            griff.telemetrie.verworfene_befehle.load(Ordering::Relaxed),
            0,
            "kein Wert ist verworfen"
        );

        // Der Callback holt, was im Ring liegt; dann schiebt der Takt den wartenden Endwert hinein.
        let mut letzter = None;
        let mut gesehen = 0usize;
        for b in ohne_marken(&mut leser) {
            if let AudioBefehl::DeckGainDb(_, db) = b {
                letzter = Some(db);
                gesehen += 1;
            }
        }
        assert_eq!(
            griff.kern.takt(),
            1,
            "der Takt schiebt den wartenden Endwert in den Ring"
        );
        assert_eq!(griff.kern.gespeichert.load(Ordering::Relaxed), 0);
        for b in ohne_marken(&mut leser) {
            if let AudioBefehl::DeckGainDb(_, db) = b {
                letzter = Some(db);
                gesehen += 1;
            }
        }
        assert_eq!(
            letzter,
            Some(wert(WERTE - 1)),
            "der letzte gesendete Wert ist der letzte angewendete"
        );
        assert!(
            gesehen <= marke + 4,
            "der Callback sah {gesehen} statt {WERTE} Werte"
        );
    }

    /// Ohne die Barriere ginge der Stop vor dem Pegel hinein, der ihm vorausging.
    #[test]
    fn ein_ereignis_steht_im_ring_hinter_allen_werten_die_vor_ihm_kamen() {
        const KAPAZITAET: usize = 4_096;
        let marke = sendespeicher::marke(KAPAZITAET);
        let (griff, mut leser) = AudioHandle::fuer_test(KAPAZITAET);
        let (a, b) = (DeckId::A, DeckId::B);
        // Der Ring steht an der Marke — mit Ereignissen, die ein Callback gleich holen wird.
        ring_bis_auf(&griff, KAPAZITAET - marke);

        assert!(griff.sende(AudioBefehl::DeckGainDb(a, -3.0)));
        assert!(griff.sende(AudioBefehl::DeckGainDb(b, -9.0)));
        assert!(griff.sende(AudioBefehl::DeckGainDb(a, -6.0)));
        assert_eq!(
            griff.kern.gespeichert.load(Ordering::Relaxed),
            2,
            "zwei Schlüssel warten: Deck a (der zweite Wert hat den ersten ersetzt) und Deck b"
        );
        assert!(
            griff.sende(AudioBefehl::DeckStop(a)),
            "der Stop geht hinein"
        );
        // Ein Wert nach dem Stop: Der Ring steht über der Marke, er wartet wieder im Speicher.
        assert!(griff.sende(AudioBefehl::DeckGainDb(a, -12.0)));
        assert_eq!(
            griff.kern.gespeichert.load(Ordering::Relaxed),
            1,
            "der Wert nach dem Stop wartet — vor dem Stop war der Speicher leer"
        );

        let im_ring = ohne_marken(&mut leser);
        let nach_der_fuellung: Vec<&AudioBefehl> = im_ring
            .iter()
            .filter(|befehl| !matches!(befehl, AudioBefehl::TestTon(_)))
            .collect();
        assert!(
            matches!(
                nach_der_fuellung.as_slice(),
                [
                    AudioBefehl::DeckGainDb(erster, db1),
                    AudioBefehl::DeckGainDb(zweiter, db2),
                    AudioBefehl::DeckStop(_),
                ] if *erster == b && *zweiter == a && *db1 == -9.0 && *db2 == -6.0
            ),
            "erst die Werte in der Reihenfolge ihrer letzten Aktualisierung, dann der Stop — und der ersetzte Wert \
             (-3 dB) nie: {nach_der_fuellung:?}"
        );
        // Und der Wert nach dem Stop kommt mit dem nächsten Takt dahinter.
        assert_eq!(griff.kern.takt(), 1);
        let danach = ohne_marken(&mut leser);
        assert!(
            matches!(danach.as_slice(), [AudioBefehl::DeckGainDb(d, db)] if *d == a && *db == -12.0),
            "{danach:?}"
        );
    }

    /// Der Ring ist von Ereignissen bis auf die Reserve voll, im Speicher wartet ein Wert. Ein Stop dagegen geht
    /// ohne Barriere hinein: Er vertauscht sich mit keinem Pegel.
    #[test]
    fn das_anhalten_geht_auch_ohne_platz_fuer_die_barriere_hinein() {
        const KAPAZITAET: usize = 4_096;
        let reserve = transport_reserve(KAPAZITAET);
        let (griff, mut leser) = AudioHandle::fuer_test(KAPAZITAET);
        ring_bis_auf(&griff, reserve);
        assert!(
            griff.sende(AudioBefehl::DeckGainDb(DeckId::A, -6.0)),
            "ein Wert geht bei vollem Ring in den Speicher und wird angenommen"
        );
        assert_eq!(griff.kern.gespeichert.load(Ordering::Relaxed), 1);
        let verworfen_vorher = griff.telemetrie.verworfene_befehle.load(Ordering::Relaxed);

        assert!(
            !griff.sende(AudioBefehl::TestTon(true)),
            "ein gewöhnliches Ereignis hat weder Platz noch Barriere"
        );
        assert_eq!(
            griff.telemetrie.verworfene_befehle.load(Ordering::Relaxed),
            verworfen_vorher + 1,
            "und ist als verworfen gezählt"
        );
        assert_eq!(
            griff.kern.gespeichert.load(Ordering::Relaxed),
            1,
            "der Wert bleibt liegen"
        );

        assert!(
            griff.sende(AudioBefehl::DeckStop(DeckId::A)),
            "das Anhalten geht in die Reserve — auch ohne Platz für die Barriere"
        );
        assert_eq!(
            griff.kern.gespeichert.load(Ordering::Relaxed),
            1,
            "der Wert wartet weiter: Nur der Stop hat sich vorgedrängt"
        );
        let im_ring = ohne_marken(&mut leser);
        assert!(
            matches!(im_ring.last(), Some(AudioBefehl::DeckStop(_))),
            "zuletzt liegt der Stop: {:?}",
            im_ring.last()
        );
    }

    /// Steht der Ring über der Marke, bleibt der Wert liegen; sobald der Callback geholt hat, geht er
    /// hinein. Und `sende_alle` ist als Ganzes eine Barriere.
    #[test]
    fn der_takt_wartet_auf_die_marke_und_ein_stapel_ist_eine_barriere() {
        const KAPAZITAET: usize = 4_096;
        let marke = sendespeicher::marke(KAPAZITAET);
        let (griff, mut leser) = AudioHandle::fuer_test(KAPAZITAET);
        let a = DeckId::A;
        ring_bis_auf(&griff, KAPAZITAET - marke - 10);
        assert!(griff.sende(AudioBefehl::DeckTrimDb(a, 3.0)));
        assert_eq!(griff.kern.gespeichert.load(Ordering::Relaxed), 1);
        assert_eq!(
            griff.kern.takt(),
            0,
            "der Ring steht über der Marke: nichts geht hinein"
        );
        assert_eq!(griff.kern.gespeichert.load(Ordering::Relaxed), 1);

        // Der Callback holt alles; jetzt liegt der Stau unter der Marke, und der nächste Takt schiebt den Wert hinein.
        let _ = ring_leeren(&mut leser);
        assert_eq!(griff.kern.takt(), 1);
        assert_eq!(griff.kern.gespeichert.load(Ordering::Relaxed), 0);
        assert!(matches!(
            ohne_marken(&mut leser).as_slice(),
            [AudioBefehl::DeckTrimDb(_, _)]
        ));

        // Ein Stapel ist eine Barriere: Der wartende Wert liegt vor seinen Befehlen im Ring.
        ring_bis_auf(&griff, KAPAZITAET - marke - 10);
        assert!(griff.sende(AudioBefehl::DeckSendGain(a, 0.5)));
        assert_eq!(griff.kern.gespeichert.load(Ordering::Relaxed), 1);
        assert!(griff.sende_alle(vec![
            AudioBefehl::DeckPlay(a),
            AudioBefehl::DeckPause(DeckId::B),
        ]));
        assert_eq!(griff.kern.gespeichert.load(Ordering::Relaxed), 0);
        let im_ring = ohne_marken(&mut leser);
        let ohne_fuellung: Vec<&AudioBefehl> = im_ring
            .iter()
            .filter(|befehl| !matches!(befehl, AudioBefehl::TestTon(_)))
            .collect();
        assert!(
            matches!(
                ohne_fuellung.as_slice(),
                [
                    AudioBefehl::DeckSendGain(..),
                    AudioBefehl::DeckPlay(_),
                    AudioBefehl::DeckPause(_)
                ]
            ),
            "der Wert vor dem Stapel, dann der Stapel in seiner Reihenfolge: {ohne_fuellung:?}"
        );
    }

    /// Drei Kanäle und zwei Bänder, kreuz und quer gesendet — über der Marke, mit Ereignissen dazwischen —: Was
    /// der Callback am Ende sieht, ist je Schlüssel der letzte gesendete Wert, und kein Ereignis fehlt.
    #[test]
    fn kein_schluessel_verschluckt_einen_anderen_und_kein_ereignis_geht_verloren() {
        const KAPAZITAET: usize = 4_096;
        let marke = sendespeicher::marke(KAPAZITAET);
        let (griff, mut leser) = AudioHandle::fuer_test(KAPAZITAET);
        ring_bis_auf(&griff, KAPAZITAET - marke);
        let decks = [DeckId::A, DeckId::B, DeckId::neu(2).expect("Kanal 2")];
        let mut letzte_gains = [f32::NAN; 3];
        let mut letzte_eq = [[f32::NAN; 2]; 3];
        let mut ereignisse = 0usize;
        for runde in 0..50 {
            for (i, deck) in decks.iter().enumerate() {
                let g = -(runde as f32) - i as f32 * 0.25;
                letzte_gains[i] = g;
                assert!(griff.sende(AudioBefehl::DeckGainDb(*deck, g)));
                for (k, band) in [crate::audio::dsp::Band::Tief, crate::audio::dsp::Band::Hoch]
                    .into_iter()
                    .enumerate()
                {
                    let e = runde as f32 * 0.01 + k as f32;
                    letzte_eq[i][k] = e;
                    assert!(griff.sende(AudioBefehl::DeckEqGain(*deck, band, e)));
                }
            }
            if runde % 10 == 9 {
                assert!(griff.sende(AudioBefehl::DeckPlay(decks[runde / 10 % 3])));
                ereignisse += 1;
            }
        }
        // Der Callback holt, der Takt schiebt nach, bis der Speicher leer ist.
        let mut gesehen_gain = [f32::NAN; 3];
        let mut gesehen_eq = [[f32::NAN; 2]; 3];
        let mut gesehene_ereignisse = 0usize;
        for _ in 0..4 {
            for b in ohne_marken(&mut leser) {
                match b {
                    AudioBefehl::DeckGainDb(d, g) => gesehen_gain[d.index()] = g,
                    AudioBefehl::DeckEqGain(d, band, e) => {
                        gesehen_eq[d.index()][usize::from(band.index() == 2)] = e;
                    }
                    AudioBefehl::DeckPlay(_) => gesehene_ereignisse += 1,
                    _ => {}
                }
            }
            griff.kern.takt();
        }
        assert_eq!(griff.kern.gespeichert.load(Ordering::Relaxed), 0);
        for (i, gesehen) in gesehen_gain.iter().enumerate() {
            assert_eq!(*gesehen, letzte_gains[i], "Pegel von Kanal {i}");
            assert_eq!(gesehen_eq[i], letzte_eq[i], "Bänder von Kanal {i}");
        }
        assert_eq!(
            gesehene_ereignisse, ereignisse,
            "kein Ereignis geht verloren"
        );
    }

    /// Klassenanfang und Endwert sind beim Deck und Master unabhängig; die Totzone bleibt erhalten.
    #[test]
    fn ein_filterzug_ueber_die_mitte_behaelt_seine_klassenanfaenge_und_endwerte() {
        const KAPAZITAET: usize = 4_096;
        let marke = sendespeicher::marke(KAPAZITAET);
        let (griff, mut leser) = AudioHandle::fuer_test(KAPAZITAET);
        ring_bis_auf(&griff, KAPAZITAET - marke);
        for u in (-5..=5).map(|i| i as f32 / 10.0) {
            assert!(griff.sende(AudioBefehl::DeckFilter(DeckId::A, u, 0.7)));
            assert!(griff.sende(AudioBefehl::MasterFilter(dsp::Filterart::Sweep, u, 0.7)));
        }
        assert_eq!(griff.kern.gespeichert.load(Ordering::Relaxed), 10);
        assert!(griff.sende(AudioBefehl::DeckStop(DeckId::A)));
        let im_ring = ohne_marken(&mut leser);
        let deck: Vec<_> = im_ring
            .iter()
            .filter_map(|b| match b {
                AudioBefehl::DeckFilter(_, u, _) => Some(*u),
                _ => None,
            })
            .collect();
        let master: Vec<_> = im_ring
            .iter()
            .filter_map(|b| match b {
                AudioBefehl::MasterFilter(_, u, _) => Some(*u),
                _ => None,
            })
            .collect();
        assert_eq!(deck, [-0.5, -0.1, 0.0, 0.1, 0.5]);
        assert_eq!(master, deck);
        assert!(matches!(im_ring.last(), Some(AudioBefehl::DeckStop(_))));
    }

    /// Ein Pegelzug bleibt absolut, auch wenn Filterwerte dazwischen stehen.
    /// Ein Klassenwechsel bleibt in der Filterfolge; der Endwert beider Regler kommt an.
    #[test]
    fn pegel_und_filterzug_behalten_die_endwerte_und_keine_falsche_barriere() {
        const KAPAZITAET: usize = 4_096;
        let marke = sendespeicher::marke(KAPAZITAET);
        let (griff, mut leser) = AudioHandle::fuer_test(KAPAZITAET);
        ring_bis_auf(&griff, KAPAZITAET - marke);
        for i in 0..40 {
            assert!(griff.sende(AudioBefehl::DeckGainDb(DeckId::A, -6.0 - i as f32 * 0.25)));
            assert!(griff.sende(AudioBefehl::DeckFilter(
                DeckId::A,
                -0.9 + i as f32 * 0.045,
                1.0
            )));
        }
        assert!(griff.sende(AudioBefehl::DeckPause(DeckId::A)));
        let im_ring = ohne_marken(&mut leser);
        let gains: Vec<_> = im_ring
            .iter()
            .filter_map(|b| match b {
                AudioBefehl::DeckGainDb(_, db) => Some(*db),
                _ => None,
            })
            .collect();
        let filter: Vec<_> = im_ring
            .iter()
            .filter_map(|b| match b {
                AudioBefehl::DeckFilter(_, u, _) => Some(*u),
                _ => None,
            })
            .collect();
        assert_eq!(gains, [-6.0 - 39.0 * 0.25]);
        assert_eq!(filter.first().copied(), Some(-0.9));
        assert_eq!(filter.last().copied(), Some(-0.9 + 39.0 * 0.045));
        assert!(
            filter.iter().any(|u| u.abs() < 0.02),
            "die Totzone wird nicht übersprungen"
        );
        assert!(filter.len() <= 6);
        assert!(matches!(im_ring.last(), Some(AudioBefehl::DeckPause(_))));
    }

    /// Die Barriere hält auch bei einem Ring ohne Reserve. Bei einem Ring unter 256 Plätzen ist die Reserve
    /// des Anhaltens null (`transport_reserve(64) == 0`).
    #[test]
    fn die_barriere_haelt_auch_bei_einem_ring_ohne_reserve() {
        const KAPAZITAET: usize = 64;
        assert_eq!(
            transport_reserve(KAPAZITAET),
            0,
            "die Voraussetzung: keine Reserve"
        );
        let marke = sendespeicher::marke(KAPAZITAET);
        let a = DeckId::A;

        // (1) Ein Ereignis bei einem freien Platz.
        let (griff, mut leser) = AudioHandle::fuer_test(KAPAZITAET);
        ring_bis_auf(&griff, KAPAZITAET - marke);
        assert!(
            griff.sende(AudioBefehl::DeckGainDb(a, -6.0)),
            "der Wert geht in den Speicher"
        );
        assert_eq!(griff.kern.gespeichert.load(Ordering::Relaxed), 1);
        ring_bis_auf(&griff, 1);
        assert!(
            !griff.sende(AudioBefehl::TestTon(true)),
            "ein Ereignis ohne Platz für die Werte und sich: abgewiesen, nicht an ihnen vorbei in den Ring"
        );
        assert_eq!(frei(&griff), 1, "der freie Platz ist unberührt");
        assert_eq!(
            griff.kern.gespeichert.load(Ordering::Relaxed),
            1,
            "der Wert wartet weiter"
        );
        // Der Callback holt, der Takt schiebt den Wert hinein, und das Ereignis steht danach hinter ihm.
        let _ = ring_leeren(&mut leser);
        assert_eq!(griff.kern.takt(), 1);
        assert!(griff.sende(AudioBefehl::TestTon(true)));
        let im_ring = ohne_marken(&mut leser);
        assert!(
            matches!(
                im_ring.as_slice(),
                [AudioBefehl::DeckGainDb(..), AudioBefehl::TestTon(true)]
            ),
            "erst der Wert, dann das Ereignis: {im_ring:?}"
        );

        // (2) Ein Stapel bei zwei freien Plätzen.
        let (griff, mut leser) = AudioHandle::fuer_test(KAPAZITAET);
        ring_bis_auf(&griff, KAPAZITAET - marke);
        assert!(griff.sende(AudioBefehl::DeckGainDb(a, -6.0)));
        assert_eq!(griff.kern.gespeichert.load(Ordering::Relaxed), 1);
        ring_bis_auf(&griff, 2);
        assert!(
            !griff.sende_alle(vec![
                AudioBefehl::TestTon(true),
                AudioBefehl::TestTon(false)
            ]),
            "ein Stapel ohne Platz für die Werte und sich: abgewiesen"
        );
        assert_eq!(frei(&griff), 2, "der Ring ist unberührt");
        let _ = ring_leeren(&mut leser);
        assert_eq!(griff.kern.takt(), 1);
        assert!(griff.sende_alle(vec![
            AudioBefehl::TestTon(true),
            AudioBefehl::TestTon(false)
        ]));
        let im_ring = ohne_marken(&mut leser);
        assert!(
            matches!(
                im_ring.as_slice(),
                [
                    AudioBefehl::DeckGainDb(..),
                    AudioBefehl::TestTon(true),
                    AudioBefehl::TestTon(false)
                ]
            ),
            "erst der Wert, dann der Stapel: {im_ring:?}"
        );
    }

    /// Der Speicher hat seinen Platz im Voraus und wächst nie. Je Schlüssel wartet höchstens ein Wert, und es
    /// gibt `SCHLUESSEL_ZAHL` (105) Schlüssel. Der Test legt alle 105 an — bei einem Stau an der Marke, wo jeder
    /// in den Speicher geht — und prüft.
    #[test]
    fn der_speicher_haelt_seinen_vorrat_und_waechst_nie() {
        use crate::commands::{
            ABSOLUTE_SCHLUESSEL_ZAHL, FILTER_SCHLUESSEL_ZAHL, SCHLUESSEL_ZAHL,
            alle_absoluten_befehle,
        };
        const KAPAZITAET: usize = 4_096;
        let marke = sendespeicher::marke(KAPAZITAET);
        let (griff, mut leser) = AudioHandle::fuer_test(KAPAZITAET);
        ring_bis_auf(&griff, KAPAZITAET - marke);
        let (leer, vorrat) = griff.kern.speicher_stand();
        assert_eq!(leer, 0);
        assert!(vorrat >= ABSOLUTE_SCHLUESSEL_ZAHL + FILTER_SCHLUESSEL_ZAHL * 6);
        for durchgang in 0..3 {
            let mut alle = alle_absoluten_befehle();
            for deck in DeckId::alle() {
                alle.push(AudioBefehl::DeckFilter(deck, 0.25, 0.71));
            }
            alle.push(AudioBefehl::MasterFilter(
                crate::audio::dsp::Filterart::Sweep,
                0.25,
                0.71,
            ));
            assert_eq!(
                alle.len(),
                SCHLUESSEL_ZAHL,
                "Alle tatsächlichen Reglerschlüssel müssen vorkommen"
            );
            for b in alle {
                assert!(griff.sende(b), "Durchgang {durchgang}: abgewiesen");
            }
            let (laenge, platz) = griff.kern.speicher_stand();
            let erwartet = if durchgang == 0 {
                SCHLUESSEL_ZAHL
            } else {
                ABSOLUTE_SCHLUESSEL_ZAHL + FILTER_SCHLUESSEL_ZAHL * 2
            };
            assert_eq!(
                laenge, erwartet,
                "Absolute Werte halten das Ziel; Filterklassen den ersten und letzten Wert"
            );
            assert_eq!(platz, vorrat, "Kein Wachstum nach der Initialisierung");
        }
        assert_eq!(
            griff.kern.zusammengefasst.load(Ordering::Relaxed),
            (ABSOLUTE_SCHLUESSEL_ZAHL * 2 + FILTER_SCHLUESSEL_ZAHL) as u64
        );
        let mut angekommen = 0usize;
        for _ in 0..(SCHLUESSEL_ZAHL * 2 / marke + 4) {
            angekommen += ohne_marken(&mut leser)
                .iter()
                .filter(|b| !matches!(b, AudioBefehl::TestTon(_)))
                .count();
            griff.kern.takt();
        }
        assert_eq!(griff.kern.gespeichert.load(Ordering::Relaxed), 0);
        assert_eq!(
            angekommen,
            ABSOLUTE_SCHLUESSEL_ZAHL + FILTER_SCHLUESSEL_ZAHL * 2
        );
    }

    /// Stirbt der Takt-Faden, lässt sein Wächter keinen Wert zurück. Ein Wert wartet im Speicher, der Takt
    /// stirbt an einem Panic. Ohne Wächter bliebe `erlaubt` wahr, der Wert käme nur noch an der nächsten
    /// Barriere an — ein Endwert ginge ohne Meldung verloren.
    #[test]
    fn ein_gestorbener_takt_laesst_keinen_wartenden_wert_zurueck() {
        const KAPAZITAET: usize = 4_096;
        let marke = sendespeicher::marke(KAPAZITAET);
        let (griff, mut leser) = AudioHandle::fuer_test(KAPAZITAET);
        let a = DeckId::A;
        ring_bis_auf(&griff, KAPAZITAET - marke);
        assert!(griff.sende(AudioBefehl::DeckGainDb(a, -6.0)));
        assert_eq!(
            griff.kern.gespeichert.load(Ordering::Relaxed),
            1,
            "der Wert wartet im Speicher auf den Takt"
        );

        let beenden = Arc::new(AtomicBool::new(false));
        let faden = sendespeicher::starte_faden(&griff.kern, &beenden, |_, _| {
            panic!("Absicht des Tests: der Takt stirbt")
        })
        .expect("der Faden lässt sich starten");
        assert!(
            faden.join().is_err(),
            "der Faden ist an seinem Panic gestorben"
        );

        assert_eq!(
            griff.kern.gespeichert.load(Ordering::Relaxed),
            0,
            "der Wächter hat den Speicher geleert"
        );
        let im_ring = ohne_marken(&mut leser);
        assert!(
            im_ring
                .iter()
                .any(|b| matches!(b, AudioBefehl::DeckGainDb(d, db) if *d == a && *db == -6.0)),
            "der wartende Wert ist im Ring angekommen: {im_ring:?}"
        );

        // Der Speicher ist aus: Ein Wert über der Marke geht in den Ring und nicht in den Speicher.
        ring_bis_auf(&griff, KAPAZITAET - marke);
        assert!(griff.sende(AudioBefehl::DeckGainDb(a, -9.0)));
        assert_eq!(
            griff.kern.gespeichert.load(Ordering::Relaxed),
            0,
            "ohne Takt wird nichts mehr gespeichert"
        );
        let im_ring = ohne_marken(&mut leser);
        assert!(
            matches!(im_ring.last(), Some(AudioBefehl::DeckGainDb(_, db)) if *db == -9.0),
            "der neue Wert liegt im Ring: {im_ring:?}"
        );
    }

    /// Was der Wächter nicht loswird, überholt keinen neuen Wert. Der Ring ist voll, als der Takt endet — der
    /// wartende Wert findet keinen Platz und bleibt im Speicher. Der Speicher ist aus (`erlaubt` fällt).
    #[test]
    fn nach_dem_ende_des_takts_ueberholt_kein_alter_wert_einen_neuen() {
        const KAPAZITAET: usize = 64;
        let marke = sendespeicher::marke(KAPAZITAET);
        let (griff, mut leser) = AudioHandle::fuer_test(KAPAZITAET);
        let a = DeckId::A;
        ring_bis_auf(&griff, KAPAZITAET - marke);
        assert!(griff.sende(AudioBefehl::DeckGainDb(a, -6.0)));
        assert_eq!(griff.kern.gespeichert.load(Ordering::Relaxed), 1);
        ring_bis_auf(&griff, 0);

        assert_eq!(
            griff.kern.takt_beendet(),
            Ok(1),
            "der Ring ist voll: Der Wächter wird den Wert nicht los"
        );
        let _ = ring_leeren(&mut leser);
        assert!(griff.sende(AudioBefehl::DeckGainDb(a, -12.0)));
        let werte: Vec<f32> = ohne_marken(&mut leser)
            .iter()
            .filter_map(|b| match b {
                AudioBefehl::DeckGainDb(_, db) => Some(*db),
                _ => None,
            })
            .collect();
        assert_eq!(
            werte,
            vec![-6.0, -12.0],
            "der ältere Wert geht zuerst hinein, der neue danach — der letzte gesendete gilt"
        );
        assert_eq!(griff.kern.gespeichert.load(Ordering::Relaxed), 0);
    }

    // -----------------------------------------------------------------------
    // Die Endpunkt-ID neben dem Namen
    // -----------------------------------------------------------------------

    /// Die Endpunkt-ID (`cpal` 0.18.2: `DeviceTrait::id`, `HostTrait::device_by_id`) steht additiv neben dem Namen in
    /// `einstellungen.json`. Der Leser (`einstellungen::lade`) liest mit `serde(default)` und ohne
    /// `deny_unknown_fields`: Ein unbekanntes Feld wird übergangen, alle bekannten bleiben erhalten, und der Rückfall
    /// auf die Vorgabe gilt nur für eine Datei, die als Ganzes nicht zu lesen ist.
    ///
    /// Kontrollfall im selben Test: Eine Datei mit einem Feld des falschen Typs wird abgewiesen — die Nachsicht gilt
    /// nur dem unbekannten Feld.
    #[test]
    fn eine_datei_mit_ausgabegeraet_id_bleibt_fuer_den_bestehenden_leser_lesbar() {
        let datei = r#"{
            "ausgabegeraet": "Lautsprecher (USB Audio)",
            "ausgabegeraetId": "wasapi:{0.0.0.00000000}.{abcdef01-2345-6789-abcd-ef0123456789}",
            "cueGeraet": "Kopfhörer",
            "boothGeraet": null,
            "micGeraet": "Mikrofon"
        }"#;
        let gelesen: crate::einstellungen::Einstellungen = serde_json::from_str(datei).expect(
            "ein unbekanntes Feld darf das Lesen nicht kippen (ein älterer Stand liest die Datei)",
        );
        assert_eq!(
            gelesen.ausgabegeraet.as_deref(),
            Some("Lautsprecher (USB Audio)"),
            "der Name bleibt der Rückfall — und bleibt lesbar"
        );
        assert_eq!(gelesen.cue_geraet.as_deref(), Some("Kopfhörer"));
        assert_eq!(gelesen.booth_geraet, None);
        assert_eq!(gelesen.mic_geraet.as_deref(), Some("Mikrofon"));

        // Kontrollfall: Ein Feld des falschen Typs wird abgewiesen.
        assert!(
            serde_json::from_str::<crate::einstellungen::Einstellungen>(
                r#"{"ausgabegeraet": 5, "ausgabegeraetId": "x"}"#
            )
            .is_err(),
            "der Leser ist nicht nachsichtig gegen alles — nur gegen unbekannte Felder"
        );
    }
    #[test]
    fn transport_und_nummer_gehen_atomar_in_die_stopreserve() {
        let (griff, mut leser) = AudioHandle::fuer_test(4_096);
        ring_bis_auf(&griff, 2);
        assert!(griff.sende_alle(vec![
            AudioBefehl::DeckStop(DeckId::A),
            AudioBefehl::DeckTransportMarke(DeckId::A, 7)
        ]));
        let alle = ohne_marken(&mut leser);
        assert!(matches!(
            alle.as_slice().last_chunk::<2>(),
            Some([
                AudioBefehl::DeckStop(_),
                AudioBefehl::DeckTransportMarke(_, 7)
            ])
        ));
        let (griff, mut leser) = AudioHandle::fuer_test(4_096);
        ring_bis_auf(&griff, 1);
        assert!(!griff.sende_alle(vec![
            AudioBefehl::DeckStop(DeckId::A),
            AudioBefehl::DeckTransportMarke(DeckId::A, 8)
        ]));
        assert!(!ohne_marken(&mut leser).iter().any(|b| matches!(
            b,
            AudioBefehl::DeckStop(_) | AudioBefehl::DeckTransportMarke(..)
        )));
    }
}

#[cfg(test)]
mod transportauftrags_proben {
    use super::*;
    #[test]
    fn reservierter_auftrag_gilt_nur_fuer_seine_eindeutige_streamgeneration() {
        let (mut alt, _alter_leser) = AudioHandle::fuer_test(16);
        alt.stream_generation = 101;
        let auftrag = alt.reserviere_ereignisauftrag().unwrap();
        assert!(alt.pruefe_ereignisauftrag(auftrag).is_ok());
        let (mut neu, _neuer_leser) = AudioHandle::fuer_test(16);
        neu.stream_generation = 102;
        assert!(matches!(
            neu.pruefe_ereignisauftrag(auftrag),
            Err(EreignisFehler::Ueberholt)
        ));
    }
}

/// Was die Profile je Strom über Stummschalter und Echtzeitpriorität melden.
#[cfg(test)]
mod meldungen_je_strom {
    use super::*;

    fn busprofil_fuer_test(stumm: bool, generation: u64) -> Geraeteprofil {
        Geraeteprofil {
            endpunkt_id: Some("wasapi:kopfhoerer".into()),
            backend: "WASAPI".into(),
            sampleformat: "F32".into(),
            stream_generation: generation,
            abtastrate: 48_000,
            kanaele: 2,
            pufferwahl: "system".into(),
            puffer_frames: 0,
            puffer_min_frames: None,
            puffer_max_frames: None,
            format_bestaetigt: false,
            stumm: Some(stumm),
            echtzeit_verweigert: None,
        }
    }

    fn eigener_bus(stumm: bool, generation: u64) -> Busgriff {
        Busgriff {
            profil: Some(busprofil_fuer_test(stumm, generation)),
            weg: BusWeg::ZweiterStream,
            geraet: Some("Kopfhörer".into()),
            fehler: None,
            stand: Arc::new(BusStand::default()),
            ziel_frames: 960,
        }
    }

    /// Was der Wachhund mit einer echten Meldung täte und was danach kommen kann: den letzten Fehler leer lesen,
    /// dann ein Xrun, der ihn überschreibt. Erst danach wird gelesen — so wie ein Statusbericht, der die
    /// Viertelsekunde der flüchtigen Meldung verpasst hat.
    fn wachhund_und_xrun(griff: &AudioHandle) {
        let t = griff.telemetrie();
        t.letzter_fehler.swap(fehlercode::KEINER, Ordering::Relaxed);
        streamwache::melde_master(t, cpal::ErrorKind::Xrun);
        for bus in [griff.cue(), griff.booth()] {
            bus.stand
                .letzter_fehler
                .swap(fehlercode::KEINER, Ordering::Relaxed);
            streamwache::melde_bus(&bus.stand, cpal::ErrorKind::Xrun);
        }
    }

    /// Der Cue-Strom daneben bleibt unberührt.
    ///
    /// Kontrolle: Rot unter `HADES_MUTANT=echtzeit_fluechtig`. Kontrollfall: Vor dem Auslösen steht
    /// `false`, sonst bewiese `true` nach dem Auslösen nichts.
    #[test]
    fn verweigerte_echtzeit_haftet_je_strom_und_baut_nicht_neu() {
        let (mut griff, _ring) = AudioHandle::fuer_test(16);
        griff.cue = eigener_bus(false, 7);
        // Wie nach einem gelungenen Bau (`baue_stream`): Ein Xrun oder eine Ablehnung darf das nicht kippen.
        griff
            .telemetrie()
            .format_bestaetigt
            .store(true, Ordering::Release);
        assert_eq!(griff.geraeteprofil().echtzeit_verweigert, Some(false));
        assert_eq!(
            griff.busprofil(griff.cue()).unwrap().echtzeit_verweigert,
            Some(false)
        );

        griff
            .pruefstand_echtzeit_verweigert(Strom::Haupt)
            .expect("der Hauptstrom nimmt die Meldung");
        wachhund_und_xrun(&griff);

        let t = griff.telemetrie();
        assert_eq!(
            griff.geraeteprofil().echtzeit_verweigert,
            Some(true),
            "die Verweigerung haftet über Wachhund und Xrun hinweg"
        );
        assert_eq!(
            griff.busprofil(griff.cue()).unwrap().echtzeit_verweigert,
            Some(false),
            "der Cue-Strom hat seinen eigenen Thread und seine eigene Meldung"
        );
        assert_eq!(
            t.neuaufbau_grund.load(Ordering::Relaxed),
            neuaufbaugrund::KEINER,
            "eine verweigerte Priorität ist kein Geräteverlust"
        );
        assert_eq!(
            t.fehler_zaehler.load(Ordering::Relaxed),
            2,
            "die Ablehnung und der Xrun zählen wie echte Meldungen"
        );
        assert!(
            griff.geraeteprofil().format_bestaetigt,
            "das bestätigte Format bleibt bestätigt"
        );

        // Der Cue-Strom: dieselbe Meldung an seinem eigenen Stand, der Hauptstrom ändert sich dadurch nicht.
        griff
            .pruefstand_echtzeit_verweigert(Strom::Cue)
            .expect("ein eigener Cue-Stream nimmt die Meldung");
        wachhund_und_xrun(&griff);
        assert_eq!(
            griff.busprofil(griff.cue()).unwrap().echtzeit_verweigert,
            Some(true)
        );
        assert!(
            !griff.cue().stand.neuaufbau_noetig.load(Ordering::Acquire),
            "auch am Bus kein Neuaufbau"
        );
    }

    /// Die Absage nennt den Grund, und nichts wird gesetzt.
    #[test]
    fn ohne_eigenen_thread_sagt_der_bus_ab() {
        let (mut griff, _ring) = AudioHandle::fuer_test(16);
        let aus = griff
            .pruefstand_echtzeit_verweigert(Strom::Booth)
            .unwrap_err();
        assert!(aus.contains("kein Booth-Strom"), "{aus}");
        griff.cue = Busgriff {
            weg: BusWeg::GleicherStream,
            profil: Some(busprofil_fuer_test(false, 0)),
            geraet: Some("Testgerät ohne Ton".into()),
            ..Busgriff::default()
        };
        let gemeinsam = griff
            .pruefstand_echtzeit_verweigert(Strom::Cue)
            .unwrap_err();
        assert!(gemeinsam.contains("\"haupt\""), "{gemeinsam}");
        assert!(
            !griff
                .telemetrie()
                .echtzeit_verweigert
                .load(Ordering::Acquire)
        );
        assert_eq!(griff.telemetrie().fehler_zaehler.load(Ordering::Relaxed), 0);
    }

    /// Kontrolle: Rot unter `HADES_MUTANT=stumm_ohne_strom` (kein Profil sagt etwas, übrig bliebe
    /// `hello.stumm`). Kontrollfall: Hauptstrom und Bus tragen hier absichtlich verschiedene Werte.
    #[test]
    fn jedes_ausgabeprofil_nennt_den_stummschalter_seines_stroms() {
        let (mut griff, _ring) = AudioHandle::fuer_test(16);
        griff.stumm = true;
        griff.cue = eigener_bus(false, 9);
        griff.booth = Busgriff {
            weg: BusWeg::GleicherStream,
            profil: Some(busprofil_fuer_test(false, 0)),
            geraet: Some("Testgerät ohne Ton".into()),
            ..Busgriff::default()
        };
        assert_eq!(griff.geraeteprofil().stumm, Some(true));
        assert_eq!(griff.busprofil(griff.cue()).unwrap().stumm, Some(false));
        assert_eq!(
            griff.busprofil(griff.booth()).unwrap().stumm,
            Some(true),
            "im gemeinsamen Stream gilt der Wert des Hauptstroms"
        );

        let json = serde_json::to_value(griff.geraeteprofil()).unwrap();
        assert_eq!(json["stumm"], serde_json::json!(true));
        assert_eq!(json["echtzeitVerweigert"], serde_json::json!(false));

        let mut eingang = busprofil_fuer_test(false, 3);
        eingang.stumm = None;
        let json = serde_json::to_value(&eingang).unwrap();
        assert!(
            json.get("stumm").is_none() && json.get("echtzeitVerweigert").is_none(),
            "das Eingangsprofil bleibt ohne die neuen Felder: {json}"
        );
        assert!(
            json.get("formatBestaetigt").is_some(),
            "Kontrollfall: das Profil ist da"
        );
    }
}
