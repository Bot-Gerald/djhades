//! Der Audio-Callback — die schmalste und gefährlichste Stelle im Projekt.
//!
//! Alles hier läuft auf dem Echtzeit-Thread.
//!
//! Deshalb ist diese Datei absichtlich kurz. Sie tut nur vier Dinge:
//! Befehle abholen, rendern, verdrängte Tracks entsorgen, Messwerte melden.

use std::sync::Arc;
use std::sync::atomic::{AtomicBool, AtomicU32, AtomicU64, Ordering};
use std::time::Instant;

use rtrb::{Consumer, Producer, PushError};

use super::AufnahmeGrenze;
use super::bus::BusSender;
use super::eingang::Mithoerring;
use super::engine::Abfall;
use super::engine::Mixer;
use super::ereignisleitung::EreignisEmpfaenger;
use super::telemetrie::{Telemetrie, jetzt_ns, zeitpunkt_ns};
use super::transport::{
    self, Halt, MAX_PRIORITAET_PRO_BLOCK, Prioritaetsart, TRANSPORTZIELE, TransportEmpfaenger,
    TransportZiel,
};
use crate::commands::AudioBefehl;
use crate::deck::DeckId;

/// Obergrenze für Befehle pro Block.
///
/// Ohne Deckel könnte ein Befehlssturm aus der Oberfläche das Zeitbudget sprengen.
/// Der Rest wartet auf den nächsten Block — bei ~10 ms Periode fällt das niemandem
/// auf.
const MAX_BEFEHLE_PRO_BLOCK: usize = 32;
/// Der Rückfall der Pegel auf der Mixerseite, in Sekunden.
const PEGEL_RUECKFALL_S: f32 = 0.14;

/// Stauabbau: Wie viele Befehle ein Block höchstens abholt, wenn mehr als [`MAX_BEFEHLE_PRO_BLOCK`] warten
/// und das Zeitbudget ([`STAUABBAU_TEIL`]) noch reicht.
///
/// Die 32 bleiben die Zusage je Block; darüber holt der Callback weiter ab, solange der Block jung ist. Die
/// harte Decke hält den ungünstigsten Block begrenzt, auch wenn die Uhr einmal stünde.
const MAX_BEFEHLE_STAUABBAU: usize = 2048;

/// Welcher Teil der Periode höchstens für den Stauabbau verwendet wird: ein Zweiunddreißigstel, bei 10 ms rund
/// 0,31 ms, bei 2,9 ms (128 Frames) rund 0,09 ms. Gemessen wird ab dem Eintritt in den Block.
const STAUABBAU_TEIL: u64 = 32;

/// Was der Callback über seine Entsorgung zählt, das `Telemetrie` nicht trägt. Beides sind Zähler im
/// Callback, gelesen im Steuerpfad — prozessweit und monoton, damit sie einen Neuaufbau des Geräts überleben (wie
/// die Wartezähler der Decks).
///
/// Speicherordnung: `Relaxed`, an jeder Stelle.
pub struct Entsorgungszaehler {
    /// Jede Zaehhlung ist ein Block, in dem normale Befehle hinter dem Ladebefehl warten. Die getrennte
    /// priorisierte Stopspur wird davor bereits abgearbeitet.
    pub gebremst: AtomicU64,
    pub muell_belegt_max: AtomicU32,
}

/// Die Entsorgungszähler des Prozesses (siehe [`Entsorgungszaehler`]).
pub static ENTSORGUNG: Entsorgungszaehler = Entsorgungszaehler {
    gebremst: AtomicU64::new(0),
    muell_belegt_max: AtomicU32::new(0),
};

/// Zustand, den der Callback besitzt. Nichts davon wird geteilt, ausser den Atomics.
pub struct Aufnahmeabgriff {
    pub puffer: Producer<f32>,
    pub an: Arc<AtomicBool>,
    pub(crate) grenze: Arc<AufnahmeGrenze>,
    pub verworfen: Arc<AtomicU64>,
}

/// Das Schreibende des Ohrs.
///
/// Gebaut im Steuer-Thread (`mod.rs`), gelesen vom Faden `hades-ohr` (`ohr.rs`). Der Callback schreibt
/// nur — siehe [`write_ear_block`].
pub struct EarTap {
    pub ring: Producer<f32>,
    pub dropped_frames: Arc<AtomicU64>,
}

/// Wohin ein gerechneter Busblock geht.
///
/// Ein Typ für beide Busse. Cue und Booth unterscheiden sich hier um
/// genau eine Zahl — das Kanalpaar im gemeinsamen Stream —, und ein zweiter
/// Aufzählungstyp daneben wäre die grössere Wiederholung gewesen.
#[derive(Debug)]
pub enum Busziel {
    /// Ein eigenes Kanalpaar desselben Streams, ab diesem Kanal
    /// (0-basiert): 2 für den Cue (Kanal 3/4), 4 für den Booth (Kanal 5/6).
    /// Eine Uhr, kein Ring, keine Zusatzlatenz.
    GleicherStream { erster_kanal: usize },
    /// Über den Ring in den Callback eines eigenen Streams.
    Ring(BusSender),
}

/// Ein angeschlossener Bus: sein Ziel und sein vorgerechneter Block.
///
/// Der Block wird im Steuer-Thread angelegt und nie wieder — eine Allokation im
/// Callback ist verboten.
#[derive(Debug)]
struct Bus {
    ziel: Busziel,
    /// Der gerechnete Busblock, stereo verschachtelt.
    ///
    /// Eine halbe Sekunde ist weit mehr, als je ein Treiber am Stück verlangt — die
    /// Periode ist 10 ms, und selbst der erste Aufruf nach `play()` fordert höchstens
    /// den ganzen Ringpuffer.
    puffer: Vec<f32>,
}

impl Bus {
    /// Ab welchem Kanal dieser Bus im gemeinsamen Stream liegt, sofern
    /// er dort liegt und das Gerät die Kanäle wirklich hat.
    ///
    /// Die Kanalprüfung steht hier und nicht nur beim Aufbau: Ein Index daneben wäre
    /// ein Panic im Callback, und ein Panic ist Stille.
    #[inline]
    fn kanal_im_stream(&self, kanaele: usize) -> Option<usize> {
        match self.ziel {
            Busziel::GleicherStream { erster_kanal } if erster_kanal + 2 <= kanaele => {
                Some(erster_kanal)
            }
            _ => None,
        }
    }
}

/// Schiebt einen fertig gerechneten Busblock in seinen Ring — falls er einen
/// hat und der Block ganz hineinpasst.
///
/// Eine freie Funktion und keine Methode: Sie wird aus einem Block gerufen, in dem
/// `self` schon feldweise aufgeteilt ist.
#[inline]
fn fuettere_ring(bus: &mut Option<Bus>, werte: usize) {
    let Some(Bus { ziel, puffer }) = bus.as_mut() else {
        return;
    };
    let Busziel::Ring(sender) = ziel else {
        return;
    };
    if let Some(block) = puffer.get(..werte) {
        sender.schreibe(block);
    }
}

mod gruppenstart;

pub struct AudioCallback {
    device_frame: u64,
    group_mask: u16,
    mixer: Mixer,
    /// Alle grossen Puffer kommen ueber SPSC herein und auf demselben Weg zur
    /// Steuerseite zurueck.
    ereignisse: Option<EreignisEmpfaenger>,
    befehle: Consumer<AudioBefehl>,
    /// Callback-lokale Nummern; publiziert nach Signalrechnung und Deckzustand.
    transport_angewendet: [u64; crate::deck::MAX_KANAELE],
    /// Eine reine Zahl; quittiert erst nach der echten Telemetrie dieses Blocks.
    wiederaufbau_melden: Option<u64>,
    transport_beginn_ns: [Option<u64>; crate::deck::MAX_KANAELE],
    transport_dauer_ns: [Option<u64>; crate::deck::MAX_KANAELE],
    transport: Option<TransportEmpfaenger>,
    regler_marken: [Option<super::reglermessung::ReglerMarke>; MAX_BEFEHLE_PRO_BLOCK],
    regler_nummern: [u64; MAX_BEFEHLE_PRO_BLOCK],
    /// Ob ein Block über [`MAX_BEFEHLE_PRO_BLOCK`] hinaus abholt, solange sein Zeitbudget reicht. Im Betrieb an
    /// ([`AudioCallback::mit_stauabbau`]); die gerätelosen Prüfaufbauten behalten ohne Aufruf die feste Grenze.
    stauabbau: bool,
    regler_im_block: bool,
    regler_messung_im_block: bool,
    regler_stream: u64,
    regler_rate: u32,
    regler_herzschlag: u64,
    rest_block_folge: u64,
    rest_warnung: [super::deck_rest::DeckRestWarnung; crate::deck::MAX_KANAELE],
    haltegrenze: [u64; TRANSPORTZIELE],
    planfreigabe: [u64; crate::commands::SEQ_ADRESSEN],
    vorschau_nummer: u64,
    /// Rückweg für verdrängte Tracks. Freigegeben wird im Steuer-Thread — `Arc::drop` bei
    /// Zählerstand 0 ruft den Allokator, und das ist hier verboten.
    muell: Producer<Abfall>,
    /// Der Weg, auf dem der Monitor-Ring hereinkommt.
    ///
    /// Ein eigener SPSC-Ring und kein Befehl. `AudioBefehl` ist `Debug`, aber nicht
    /// `Clone`; der Ringgriff ist ebenfalls nicht `Clone` und hat sein `Debug` von Hand
    /// (`eingang.rs`).
    mithoer_eingang: Consumer<Mithoerring>,
    /// Notablage, falls der Müllkanal beim Entsorgen doch einmal voll ist.
    parkplatz: Option<Abfall>,
    telemetrie: Arc<Telemetrie>,
    kanaele: usize,
    abtastrate: f32,

    /// Abgriff für die Aufnahme, hinter der Begrenzung.
    ///
    /// Der Ringbuffer wird einmal beim Start angelegt und bleibt für immer. Ihn beim
    /// Aufnahmestart auszutauschen hiesse, den alten hier fallen zu lassen — und ein
    /// `drop` im Callback ruft den Allokator.
    aufnahme: Producer<f32>,
    /// Ob gerade aufgenommen wird. Wird vom Steuer-Pfad gesetzt.
    aufnahme_an: Arc<AtomicBool>,
    aufnahme_grenze: Arc<AufnahmeGrenze>,
    aufnahme_verworfen: Arc<AtomicU64>,

    /// Das Ohr — `None` heisst: Es hört niemand mit (`HADES_OHR=0` oder ein Test).
    ///
    /// Anders als die Aufnahme hat es keinen Schalter: Es läuft, solange der Stream läuft, damit schon die
    /// erste Abfrage die letzten Sekunden kennt. Ein eigener Ring und nicht der der Aufnahme — der gehört
    /// dem Schreib-Thread der Aufnahme, und zwei Leser an einem SPSC-Ring gibt es nicht.
    ear: Option<EarTap>,

    /// Der Kopfhörerweg — `None` heisst: kein zweiter Ausgang.
    cue: Option<Bus>,
    /// Der Booth-Weg — `None` heisst: kein dritter Ausgang.
    ///
    /// Ein zweites Feld desselben Typs und keine Liste: Es sind genau zwei,
    /// sie heissen verschieden, und ein `Vec` im Callback wäre eine
    /// Indexschleife mehr für nichts.
    booth: Option<Bus>,
    /// Die Summe als eigener Stereoblock — nur wenn ein Bus im
    /// gemeinsamen Stream liegt.
    ///
    /// Warum es ihn braucht: Bei mehr als zwei Kanälen legt der Mixer einen Monodownmix
    /// auf alle Kanäle. Der überschriebe den Kopfhörer- oder Monitorweg sofort
    /// wieder, und die Anlage bekäme kein Stereo.
    master_puffer: Vec<f32>,

    /// `None` beim allerersten Block.
    ///
    /// Ein gewöhnliches Feld, kein Atomic: Der Callback hat `&mut self` und ist der
    /// einzige Leser. Daraus entsteht die Eintrittslücke, der einzige Messwert, der
    /// einen Ausgabe-Aussetzer sichtbar macht.
    letzter_eintritt: Option<Instant>,

    /// Die Lücke gehört zum vorigen Block, also auch die Sollperiode, gegen
    /// die sie gemessen wird. Unter WASAPI sind alle Blöcke gleich gross —
    /// die Unterscheidung kostet ein Feld und macht die Zahl richtig, wenn
    /// sie es einmal nicht sind.
    letzte_periode_ns: u64,
    /// Einziger Schreiber: keine CAS-Schleife für die Profilgrenzen.
    puffer_min_frames: u32,
    puffer_max_frames: u32,

    /// Absichtliche Bremse im Callback, in Nanosekunden.
    ///
    /// Ohne `HADES_PRUEF_BREMSE` ist sie 0 und kostet einen Vergleich je Block. Gelesen
    /// wird die Variable beim Bau im Steuer-Thread — ein `env::var` im Callback wäre
    /// eine Allokation.
    bremse_ns: u64,

    /// Ob der fertige Block genullt wird, bevor er ans Gerät geht.
    ///
    /// Ein einfaches `bool`, kein Atomic: Der Wert steht beim Bau der Closure
    /// fest und ändert sich zur Laufzeit nie. Ein Gerätewechsel baut den
    /// Callback neu und bekommt denselben Wert.
    stumm: bool,
    mono_vorschau: super::dsp::MonoVorschau,
    /// Der Messabgriff hinter der Mono-Faltung: Kanal 1/2 des Gerätepuffers, wie er
    /// nach `mono_vorschau.verarbeite` an das Gerät ginge. Gemessen wird vor der
    /// Stumm-Nullung — wie die Aufnahme —, damit auch eine stumme Engine die tatsächlich
    /// gefaltete Summe meldet. Nur lesen, nie schreiben: Der Ausgang bleibt bitgleich.
    mono_abgriff: super::dsp::StereoMessung,
}

impl AudioCallback {
    /// Baut den Callback-Zustand. Läuft noch im Steuer-Thread — hier ist
    /// Allokation erlaubt und erwünscht, damit im Callback keine mehr nötig ist.
    #[allow(clippy::too_many_arguments)]
    pub fn neu(
        abtastrate: f32,
        kanaele: usize,
        befehle: Consumer<AudioBefehl>,
        muell: Producer<Abfall>,
        mithoer_eingang: Consumer<Mithoerring>,
        telemetrie: Arc<Telemetrie>,
        schnitt: Option<super::schnitt::SpielerSeite>,
        aufnahme: Aufnahmeabgriff,
    ) -> Self {
        let mut mixer = Mixer::neu(abtastrate);
        mixer.enable_live_budget();
        // Dieselbe ausdrückliche Vorgabe wie Mischung::default(). Altprojekte
        // stellen beim Wiederherstellen ihren gespeicherten Legacy-Modus ein.
        let _ = mixer.befehl(AudioBefehl::MasterAusgang(
            super::master::Mastermodus::Transparent,
            1.0,
            super::master::Masterqualitaet::Standard,
        ));
        if let Some(s) = schnitt {
            mixer.verbinde_schnitt(s);
        }
        Self {
            mixer,
            device_frame: 0,
            group_mask: 0,
            ereignisse: None,
            befehle,
            transport_angewendet: [0; crate::deck::MAX_KANAELE],
            wiederaufbau_melden: None,
            transport_beginn_ns: [None; crate::deck::MAX_KANAELE],
            transport_dauer_ns: [None; crate::deck::MAX_KANAELE],
            transport: None,
            regler_marken: [None; MAX_BEFEHLE_PRO_BLOCK],
            regler_nummern: [0; MAX_BEFEHLE_PRO_BLOCK],
            stauabbau: false,
            regler_im_block: false,
            regler_messung_im_block: false,
            regler_stream: 0,
            regler_rate: 0,
            regler_herzschlag: 0,
            rest_block_folge: 0,
            rest_warnung: [super::deck_rest::DeckRestWarnung::default(); crate::deck::MAX_KANAELE],
            haltegrenze: [0; TRANSPORTZIELE],
            planfreigabe: [0; crate::commands::SEQ_ADRESSEN],
            vorschau_nummer: 0,
            muell,
            mithoer_eingang,
            parkplatz: None,
            telemetrie,
            kanaele,
            abtastrate,
            aufnahme: aufnahme.puffer,
            aufnahme_an: aufnahme.an,
            aufnahme_grenze: aufnahme.grenze,
            aufnahme_verworfen: aufnahme.verworfen,
            ear: None,
            cue: None,
            booth: None,
            master_puffer: Vec::new(),
            letzter_eintritt: None,
            letzte_periode_ns: 0,
            puffer_min_frames: 0,
            puffer_max_frames: 0,
            bremse_ns: bremse_ns(),
            stumm: false,
            mono_vorschau: super::dsp::MonoVorschau::neu(abtastrate),
            mono_abgriff: super::dsp::StereoMessung::default(),
        }
    }

    /// Der Mixer dieses Callbacks — nur Tests.
    ///
    /// Die Referenzaufnahme braucht ihn, um den Rekorder einzuhängen und wieder
    /// herauszunehmen; der Callback selbst läuft dabei unverändert über `fuelle`.
    /// Im Betrieb gibt es diesen Zugang nicht.
    #[cfg(test)]
    pub(crate) fn mixer_fuer_test(&mut self) -> &mut Mixer {
        &mut self.mixer
    }

    /// Nur Tests: ob der Planungsdienst seinen Vorlauf nachgefüllt hat.
    #[cfg(test)]
    pub(crate) fn vorlauf_steht(&self) -> bool {
        self.ereignisse
            .as_ref()
            .is_none_or(EreignisEmpfaenger::vorlauf_steht)
    }

    pub(crate) fn mit_aufnahme_herkunft(
        mut self,
        h: Option<super::herkunft::HerkunftAudio>,
    ) -> Self {
        if let Some(h) = h {
            self.mixer.mit_aufnahme_herkunft(h);
        }
        self
    }

    /// Hängt den Kopfhörerweg ein. Läuft im Steuer-Thread.
    ///
    /// `puffer_frames` ist die grösste Blockgrösse, für die vorgesorgt wird.
    pub fn mit_cue(mut self, ziel: Busziel, puffer_frames: usize) -> Self {
        self.haenge_ein(ziel, puffer_frames, false);
        // Und der Mixer erfährt, dass es einen Cue-Weg gibt: Davon hängt ab,
        // ob er rechnet und ob seine zwei Cue-Regler rampen dürfen.
        self.mixer.cue_einschalten();
        self
    }

    /// Hängt den Booth-Weg ein. Läuft im Steuer-Thread.
    ///
    /// Dieselbe Mechanik wie eine Funktion darüber; was den Booth
    /// unterscheidet, steht im `Busziel` (sein Kanalpaar) und im Mixer (sein
    /// Abgriff vor dem Summenregler).
    pub fn mit_booth(mut self, ziel: Busziel, puffer_frames: usize) -> Self {
        self.haenge_ein(ziel, puffer_frames, true);
        self.mixer.booth_einschalten();
        self
    }

    /// Legt die Puffer eines Busses an und merkt sich sein Ziel.
    fn haenge_ein(&mut self, ziel: Busziel, puffer_frames: usize, ist_booth: bool) {
        // Den Master-Block gibt es nur, wenn ein Bus im gemeinsamen Stream
        // liegt. Ihn immer anzulegen wäre eine halbe Sekunde Speicher, die
        // nie jemand anfasst — und beide Busse teilen sich denselben.
        if matches!(ziel, Busziel::GleicherStream { .. }) && self.master_puffer.is_empty() {
            self.master_puffer = vec![0.0; puffer_frames * 2];
        }
        let bus = Bus {
            ziel,
            puffer: vec![0.0; puffer_frames * 2],
        };
        if ist_booth {
            self.booth = Some(bus);
        } else {
            self.cue = Some(bus);
        }
    }

    /// Setzt die Stummschaltung. Läuft im Steuer-Thread.
    ///
    /// Ein eigener Schritt statt eines weiteren Arguments an `neu`: Ein Schalter, der
    /// beim Bauen gesetzt wird, liest sich hier besser als mitten in einer
    /// Argumentliste.
    pub fn mit_stumm(mut self, stumm: bool) -> Self {
        self.stumm = stumm;
        self
    }

    /// Hängt das Ohr ein. Läuft im Steuer-Thread.
    ///
    /// `None` lässt es weg — so reicht `mod.rs` den Schalter `HADES_OHR=0` durch, ohne dass der Callback
    /// je eine Umgebungsvariable liest.
    pub fn with_ear(mut self, tap: Option<EarTap>) -> Self {
        self.ear = tap;
        self
    }

    /// Hängt die Zapfstelle der Live-Ansichten in den Mixer. Läuft beim Streamaufbau.
    pub fn mit_live_abgriff(mut self, zapfstelle: super::abgriff::Zapfstelle) -> Self {
        self.mixer.live_abgriff_setzen(zapfstelle);
        self
    }

    /// Der Besitzwechsel geschieht hier im Steuerthread, vor `play()`.
    pub fn mit_ereignissen(mut self, ereignisse: EreignisEmpfaenger) -> Self {
        self.ereignisse = Some(ereignisse);
        self
    }

    pub(super) fn mit_transport(mut self, transport: TransportEmpfaenger) -> Self {
        if let Some(e) = self.ereignisse.as_mut() {
            e.transportkontrolle_einschalten();
        }
        self.transport = Some(transport);
        self
    }

    /// Schaltet den Stauabbau ein: Warten mehr als [`MAX_BEFEHLE_PRO_BLOCK`] Befehle, holt ein Block weiter ab,
    /// bis ein Zweiunddreißigstel seiner Periode verbraucht ist oder [`MAX_BEFEHLE_STAUABBAU`] erreicht sind. Läuft im
    /// Steuer-Thread, vor `play()`. Ohne Stau ändert sich nichts — kein Befehl, kein Bit.
    pub(super) fn mit_stauabbau(mut self, an: bool) -> Self {
        self.stauabbau = an;
        self
    }

    /// Lässt das Livebudget der gemessenen Rechenzeit folgen. Nur am echten Gerät; ohne Aufruf gilt allein das
    /// Kostenmodell. Läuft im Steuer-Thread, vor `play()`.
    pub(super) fn mit_live_luft(mut self) -> Self {
        self.mixer.live_luft_ein();
        self
    }

    /// Ob die geplanten Noten für den nächsten Block bereitliegen. Ohne Planung immer.
    #[cfg_attr(not(windows), allow(dead_code))] // nur der eigene Ausgang fragt danach
    pub(super) fn plan_reicht(&self) -> bool {
        self.ereignisse.as_ref().is_none_or(|e| e.plan_reicht())
    }

    /// Ob das Mikrofon gerade auf Anlage oder Kopfhörer liegt: Dann zählt jede Millisekunde Verzögerung.
    #[cfg_attr(not(windows), allow(dead_code))] // nur der eigene Ausgang fragt danach
    pub(super) fn mithoert(&self) -> bool {
        self.mixer.mithoert()
    }

    /// Exaktes beim Bau bestaetigtes Streamprofil, nicht f32-DSP-Rate oder Wunschprofil.
    pub(super) fn mit_regler_profil(mut self, stream: u64, rate: u32) -> Self {
        self.regler_stream = stream;
        self.regler_rate = rate;
        self
    }

    /// Füllt einen Ausgabeblock. Wird von cpal aufgerufen.
    pub fn fuelle(&mut self, aus: &mut [f32]) {
        let beginn = Instant::now();
        self.miss_eintritt(beginn, aus.len());

        self.prioritaet_abholen();
        self.parkplatz_leeren();
        #[cfg(test)]
        let vor_befehlen = (Instant::now(), self.befehle.slots());
        self.befehle_abholen(beginn);
        #[cfg(test)]
        {
            let ns = u64::try_from(vor_befehlen.0.elapsed().as_nanos()).unwrap_or(u64::MAX);
            let n = vor_befehlen.1.saturating_sub(self.befehle.slots());
            super::blockprobe::trage_ein(|a| {
                a.befehle += u32::try_from(n).unwrap_or(u32::MAX);
                a.befehle_ns += ns;
            });
        }
        self.mithoerer_abholen();
        self.rest_block_folge = self.rest_block_folge.wrapping_add(1).max(1);
        self.rest_abtasten();
        self.rendere_und_verteile(aus);
        self.device_frame = self
            .device_frame
            .saturating_add(aus.len().checked_div(self.kanaele).unwrap_or(0) as u64);
        self.group_progress();
        self.rest_abtasten();
        // Hinter Aufnahme, Cue und Booth: nur Mastergerät-Kanal 1/2 wird gefaltet.
        self.mono_vorschau.verarbeite(aus, self.kanaele);
        // Direkt dahinter und vor der Stumm-Nullung: was Kanal 1/2 des Geräts jetzt trägt.
        self.miss_mono_abgriff(aus);
        self.melde(aus.len(), beginn);

        // Die absichtliche Bremse steht nach `melde`. Die gemeldete Callback-Dauer bleibt
        // damit klein, während der nächste Eintritt zu spät kommt.
        if self.bremse_ns > 0 {
            let bis = std::time::Duration::from_nanos(self.bremse_ns);
            while beginn.elapsed() < bis {
                std::hint::spin_loop();
            }
        }

        // Zuletzt und nur hier. Gerechnet, gemessen und aufgenommen wird das echte
        // Signal — genullt wird erst, was das Gerät bekommt.
        if self.stumm {
            aus.fill(0.0);
        }
        self.regler_melden(aus.len(), beginn);
    }

    /// Misst die Eintrittslücke — den Abstand zu diesem Callback vom vorigen.
    ///
    /// Warum diese Zahl und nicht `xruns`: cpal 0.18.2 setzt `ErrorKind::Xrun` unter
    /// WASAPI nur in `process_input`, nie in `process_output`. Und warum nicht
    /// `lastSpitze`: Die misst die Dauer im Callback.
    #[inline]
    fn miss_eintritt(&mut self, beginn: Instant, samples: usize) {
        let frames = samples.checked_div(self.kanaele).unwrap_or(0) as u64;
        if let Some(vorher) = self.letzter_eintritt {
            let luecke = beginn.saturating_duration_since(vorher).as_nanos() as u64;
            // Die echte Blockgrösse geht mit: WASAPI darf nach einem verspäteten Aufruf
            // mehr Frames verlangen, und dann ist eine grosse Lücke berechtigt statt ein
            // Aussetzer. Ohne diese Zahl wüchse ausserdem das Zeitbudget unbemerkt mit.
            self.telemetrie.takt.melde_eintritt(
                luecke,
                self.letzte_periode_ns,
                frames.min(u64::from(u32::MAX)) as u32,
            );
        }
        self.letzter_eintritt = Some(beginn);

        self.letzte_periode_ns = if self.abtastrate > 0.0 {
            // Ganzzahlig gerechnet: 480 Frames bei 48 kHz sind 10 000 000 ns.
            frames.saturating_mul(1_000_000_000) / (self.abtastrate as u64).max(1)
        } else {
            0
        };

        // Steht der Wert dauerhaft hoch, hat der Steuer-Pfad mehr geschickt, als ein Block
        // abarbeiten darf (`MAX_BEFEHLE_PRO_BLOCK`) — und dann wartet die Bedienung.
        self.telemetrie
            .takt
            .melde_stau(self.befehle.slots().min(u32::MAX as usize) as u32);
    }

    /// Rechnet einen Block und verteilt ihn.
    ///
    /// Vier Empfänger, in dieser Reihenfolge: das Gerät, die Aufnahme, der
    /// Kopfhörerweg, der Booth-Weg. Was wohin geht, hängt allein davon ab, wo die
    /// beiden zweiten Ausgänge hängen.
    fn rendere_und_verteile(&mut self, aus: &mut [f32]) {
        let kanaele = self.kanaele;
        let frames = aus.len().checked_div(kanaele).unwrap_or(0);
        let werte = frames * 2;

        // Getrennte Feldgriffe statt mehrfach `self.…`: Mixer, Busse und Aufnahme sind
        // verschiedene Felder, für den Borrow-Checker aber alle „self".
        let Self {
            mixer,
            ereignisse,
            cue,
            booth,
            master_puffer,
            aufnahme,
            aufnahme_an,
            aufnahme_grenze,
            aufnahme_verworfen,
            ear,
            ..
        } = self;

        mixer.ear_sources.enabled = ear.is_some();
        if let Some(ereignisse) = ereignisse.as_mut() {
            ereignisse.beginne_block(frames);
        }

        // Ein Bus zählt nur, wenn sein Block ganz hineinpasst. Fehlt der Platz — ein
        // Gerätepuffer grösser als eine halbe Sekunde, den es in der Praxis nicht gibt —,
        // läuft alles wie ohne diesen Bus weiter.
        let cue_da = cue.as_ref().is_some_and(|b| b.puffer.len() >= werte);
        let booth_da = booth.as_ref().is_some_and(|b| b.puffer.len() >= werte);
        let cue_kanal = cue
            .as_ref()
            .filter(|_| cue_da)
            .and_then(|b| b.kanal_im_stream(kanaele));
        let booth_kanal = booth
            .as_ref()
            .filter(|_| booth_da)
            .and_then(|b| b.kanal_im_stream(kanaele));

        // Liegt einer der beiden im gemeinsamen Stream, wird die Summe
        // stereo in den Master-Block gerechnet und danach von Hand verteilt.
        let gemeinsam =
            (cue_kanal.is_some() || booth_kanal.is_some()) && master_puffer.len() >= werte;

        if gemeinsam {
            {
                let cue_block = if cue_da {
                    cue.as_mut().and_then(|b| b.puffer.get_mut(..werte))
                } else {
                    None
                };
                let booth_block = if booth_da {
                    booth.as_mut().and_then(|b| b.puffer.get_mut(..werte))
                } else {
                    None
                };
                let master = &mut master_puffer[..werte];
                master.fill(0.0);
                mixer.rendere_mit_bussen_ereignissen(
                    master,
                    2,
                    cue_block,
                    booth_block,
                    ereignisse.as_mut(),
                );
            }

            let master = &master_puffer[..werte];
            let cue_werte = cue.as_ref().filter(|_| cue_da).map(|b| &b.puffer[..werte]);
            let booth_werte = booth
                .as_ref()
                .filter(|_| booth_da)
                .map(|b| &b.puffer[..werte]);
            for (i, frame) in aus.chunks_exact_mut(kanaele).enumerate() {
                // Erst alles still, dann die Paare hineinlegen. So bleibt
                // jeder Kanal, den niemand belegt, wirklich leer — auch
                // wenn nur einer der beiden Busse hier liegt.
                frame.fill(0.0);
                let (a, b) = (i * 2, i * 2 + 1);
                frame[0] = master[a];
                frame[1] = master[b];
                if let Some(k) = cue_kanal
                    && let Some(q) = cue_werte
                    && let Some(paar) = frame.get_mut(k..k + 2)
                {
                    paar[0] = q[a];
                    paar[1] = q[b];
                }
                if let Some(k) = booth_kanal
                    && let Some(q) = booth_werte
                    && let Some(paar) = frame.get_mut(k..k + 2)
                {
                    paar[0] = q[a];
                    paar[1] = q[b];
                }
            }
            // Aufgenommen wird die Summe, nicht der Gerätepuffer: Auf
            // den übrigen Kanälen liegen Kopfhörer und Monitor, und die
            // gehören nicht in die Aufnahme.
            //
            // Zwei Kanäle, nicht `kanaele`: Der Master-Block ist stereo,
            // und genau so legt `mod.rs` die WAV an (`aufnahme_kanaele`).
            if let Some(h) = mixer.aufnahme_herkunft.as_deref_mut() {
                nimm_auf_mit_herkunft(
                    aufnahme,
                    aufnahme_an,
                    aufnahme_verworfen,
                    master,
                    2,
                    aufnahme_grenze,
                    h,
                );
            } else {
                nimm_auf(
                    aufnahme,
                    aufnahme_an,
                    aufnahme_verworfen,
                    master,
                    2,
                    aufnahme_grenze,
                );
            }
        } else {
            let cue_block = if cue_da {
                cue.as_mut().and_then(|b| b.puffer.get_mut(..werte))
            } else {
                None
            };
            let booth_block = if booth_da {
                booth.as_mut().and_then(|b| b.puffer.get_mut(..werte))
            } else {
                None
            };
            mixer.rendere_mit_bussen_ereignissen(
                aus,
                kanaele,
                cue_block,
                booth_block,
                ereignisse.as_mut(),
            );
            // Hier ist der Gerätepuffer die Aufnahme, also gilt seine
            // Kanalzahl — dieselbe, die `mod.rs` in den WAV-Kopf schreibt.
            if let Some(h) = mixer.aufnahme_herkunft.as_deref_mut() {
                nimm_auf_mit_herkunft(
                    aufnahme,
                    aufnahme_an,
                    aufnahme_verworfen,
                    aus,
                    kanaele,
                    aufnahme_grenze,
                    h,
                );
            } else {
                nimm_auf(
                    aufnahme,
                    aufnahme_an,
                    aufnahme_verworfen,
                    aus,
                    kanaele,
                    aufnahme_grenze,
                );
            }
        }

        // Das Ohr hört denselben Block wie die Aufnahme: die Summe hinter der Master-Kette. Liegt ein
        // Bus im gemeinsamen Stream, ist das der Master-Block (stereo) — auf den übrigen Kanälen des
        // Gerätepuffers liegen Kopfhörer und Monitor.
        if gemeinsam {
            if let Some(block) = master_puffer.get(..werte) {
                write_ear_block(ear, block, 2);
                mixer.zapfe_summe(block, 2);
            }
        } else {
            write_ear_block(ear, aus, kanaele);
            mixer.zapfe_summe(aus, kanaele);
        }

        fuettere_ring(cue, werte);
        fuettere_ring(booth, werte);
    }

    /// Schiebt einen zwischengeparkten Track nach, sobald wieder Platz ist.
    #[inline]
    fn parkplatz_leeren(&mut self) {
        if self.parkplatz.is_some()
            && self.muell.slots() > 0
            && let Some(alt) = self.parkplatz.take()
        {
            let _ = self.muell.push(alt);
        }
    }

    /// Ob ein verdrängter Track ein Zuhause fände.
    #[inline]
    fn entsorgung_frei(&self) -> bool {
        self.muell.slots() > 0 || self.parkplatz.is_none()
    }

    /// Holt Befehle aus dem Ringbuffer — gedeckelt, nicht bis zur Erschöpfung.
    /// Vollstaendig unabhaengig von Befehls-/Muellring und Parkplatz.
    /// Maximal 32 Copy-Pakete, kein Besitzer kann hier freigegeben werden.
    fn prioritaet_abholen(&mut self) {
        for _ in 0..MAX_PRIORITAET_PRO_BLOCK {
            let Some(t) = self.transport.as_mut() else {
                break;
            };
            let Ok(p) = t.prioritaet.pop() else {
                break;
            };
            match p.art {
                Prioritaetsart::Halt(halt) => {
                    let Some(ziel) = halt.ziel() else {
                        continue;
                    };
                    if p.nummer <= self.haltegrenze[ziel.index()]
                        || (ziel == TransportZiel::Dateivorschau
                            && p.nummer <= self.vorschau_nummer)
                    {
                        continue;
                    }
                    self.haltegrenze[ziel.index()] = p.nummer;
                    if let Halt::SeqStop(a) = halt {
                        self.haltegrenze[TransportZiel::Tasten(a).index()] = p.nummer;
                    }
                    if let Halt::SeqStop(a) = halt {
                        if let Some(e) = self.ereignisse.as_mut() {
                            e.transport_sperren(transport::ereignisadresse(a));
                        }
                    } else if let Halt::PlanSperre(a) = halt {
                        if let Some(seq) = transport::seqadresse(a) {
                            self.haltegrenze[TransportZiel::Tasten(seq).index()] = p.nummer;
                        }
                        if let Some(e) = self.ereignisse.as_mut() {
                            e.transport_sperren(a);
                        }
                    }
                    if let Some(b) = halt.befehl() {
                        // Halt enthaelt nur reine Werte, Mixer::befehl liefert hier immer None.
                        let _ = self.mixer.befehl(b);
                    }
                    if matches!(halt, Halt::SchnittPause) {
                        self.mixer.markiere_schnitt_befehl(p.nummer);
                    }
                    if let Some((d, n)) = p.deckmarke {
                        self.transport_markieren(d, n, Some(p.gesendet_ns));
                    }
                }
            }
        }
    }

    fn transport_markieren(&mut self, d: DeckId, nummer: u64, beginn_ns: Option<u64>) {
        if nummer > self.transport_angewendet[d.index()] {
            self.transport_angewendet[d.index()] = nummer;
            self.transport_beginn_ns[d.index()] = beginn_ns;
            self.transport_dauer_ns[d.index()] = None;
        }
    }

    fn plan_freigeben(&mut self, adresse: u8, epoche: u32, nummer: u64) {
        let Some(a) = transport::seqadresse(adresse) else {
            return;
        };
        if nummer <= self.haltegrenze[TransportZiel::Seq(a).index()]
            || nummer <= self.planfreigabe[a.index()]
        {
            return;
        }
        self.planfreigabe[a.index()] = nummer;
        if let Some(e) = self.ereignisse.as_mut() {
            e.transport_freigeben(adresse, epoche);
        }
    }

    /// Ob der Block über die Zusage von [`MAX_BEFEHLE_PRO_BLOCK`] hinaus weiter abholt.
    ///
    /// Nur Rechnen und ein Lesen der Uhr (`Instant::now`, QueryPerformanceCounter): keine Allokation, kein Lock, kein
    /// I/O. Ein Befehl mit Reglerbeleg wartet auf den nächsten Block — seine Marke braucht einen der
    /// [`MAX_BEFEHLE_PRO_BLOCK`] Plätze der Blocktafel (`regler_marken`), sonst ginge der Beleg verloren.
    #[inline]
    fn stauabbau_weiter(&self, verarbeitet: usize, beginn: Instant) -> bool {
        if !self.stauabbau || verarbeitet >= MAX_BEFEHLE_STAUABBAU {
            return false;
        }
        let budget_ns = self.letzte_periode_ns / STAUABBAU_TEIL;
        if budget_ns == 0 {
            return false;
        }
        let verbraucht = Instant::now().saturating_duration_since(beginn).as_nanos();
        if verbraucht >= u128::from(budget_ns) {
            return false;
        }
        match self.transport.as_ref() {
            // Eine leere Ordnung heisst hier: aufhören. Schob der Steuerfaden zwischen diesem Blick und dem Holen
            // einen Befehl mit Beleg nach, ginge dessen Marke verloren.
            Some(t) => matches!(t.ordnung.peek(), Ok(o) if o.regler.is_none()),
            None => true,
        }
    }

    fn befehle_abholen(&mut self, beginn: Instant) {
        if self.entsorgung_frei()
            && let Some(alt) = self.mixer.effektfolgen_abfall()
        {
            self.entsorge(alt);
        }
        // Die abgelöste Clipbank der Zeitlinie, sobald sie still ist: derselbe Weg, ein Kasten je Block.
        if self.entsorgung_frei()
            && let Some(alt) = self.mixer.zeitlinien_clips_abfall()
        {
            self.entsorge(alt);
        }
        let mut verarbeitet = 0;
        // Bis 32 wie immer; darüber nur, solange Stau und Zeitbudget es erlauben.
        while verarbeitet < MAX_BEFEHLE_PRO_BLOCK || self.stauabbau_weiter(verarbeitet, beginn) {
            // Ein Ladebefehl wird erst dann herausgenommen, wenn der verdrängte Track sicher
            // untergebracht werden kann. Sonst bliebe dieser im Callback übrig, und ihn fallen
            // zu lassen hiesse `dealloc` im Callback.
            match self.befehle.peek() {
                Ok(befehl) if befehl.verdraengt_track() && !self.entsorgung_frei() => {
                    // Der Kopf der Schlange wartet auf die Entsorgung — und mit ihm jeder Befehl
                    // dahinter. Ein atomarer Zähler, kein Lock, keine Allokation.
                    ENTSORGUNG.gebremst.fetch_add(1, Ordering::Relaxed);
                    break;
                }
                Ok(_) => {}
                Err(_) => break,
            }

            // Metadaten gehen vor dem Nutzlastpush in ihren Ring. Ohne sie
            // bleibt die Nutzlast liegen; beide Consumer laufen stets paarweise.
            let ordnung = if let Some(t) = self.transport.as_mut() {
                let Ok(o) = t.ordnung.pop() else {
                    break;
                };
                Some(o)
            } else {
                None
            };
            let Ok(mut befehl) = self.befehle.pop() else {
                break;
            };
            if let Some(o) = ordnung
                && let Some((adresse, epoche)) = o.planfreigabe
            {
                self.plan_freigeben(adresse, epoche, o.nummer);
                verarbeitet += 1;
                continue;
            }
            if let Some(o) = ordnung
                && let Some(ziel) = o.ziel
                && o.nummer <= self.haltegrenze[ziel.index()]
            {
                // Nur die expliziten besitzfreien Transportvarianten haben ein Ziel.
                verarbeitet += 1;
                continue;
            }
            if let AudioBefehl::DateivorschauSetzen(neu) = befehl {
                let nummer = ordnung.map(|o| o.nummer);
                let veraltet = nummer.is_some_and(|n| {
                    if neu.is_some() {
                        n <= self.haltegrenze[TransportZiel::Dateivorschau.index()]
                            || n <= self.vorschau_nummer
                    } else {
                        n < self.vorschau_nummer
                    }
                });
                if veraltet {
                    // Besitz wird nie im Callback gedroppt.
                    if let Some(mut spieler) = neu {
                        spieler.stop();
                        spieler.melde();
                        self.entsorge(Abfall::Dateivorschau(spieler));
                    }
                } else {
                    if let Some(n) = nummer {
                        self.vorschau_nummer = n;
                    }
                    if let Some(alt) = self.mixer.befehl(AudioBefehl::DateivorschauSetzen(neu)) {
                        self.entsorge(alt);
                    }
                }
                verarbeitet += 1;
                continue;
            }
            let nach_laden_sperren = match (&befehl, ordnung) {
                (AudioBefehl::SeqDeckSetzen(d, _), Some(o))
                    if o.nummer
                        <= self.haltegrenze
                            [TransportZiel::Seq(crate::commands::Seqadresse::Deck(*d)).index()] =>
                {
                    Some(crate::commands::Seqadresse::Deck(*d))
                }
                _ => None,
            };
            // Die Zeitmarke geht nicht an den Mixer. Sie ist kein Klangbefehl, sondern das
            // Lineal für die Bedienlatenz: Absendezeit im Steuer-Pfad, gelesen in dem Block,
            // in dem sie ankommt.
            if let AudioBefehl::Zeitmarke(gesendet_ns) = befehl {
                let jetzt = jetzt_ns();
                self.telemetrie
                    .takt
                    .melde_bedienlatenz(jetzt.saturating_sub(gesendet_ns), jetzt);
                verarbeitet += 1;
                continue;
            }
            if let AudioBefehl::DeckGruppenstart(mask, request) = befehl {
                self.start_group(mask, request, ordnung.map(|o| o.nummer));
                verarbeitet += 1;
                continue;
            }
            if let AudioBefehl::DeckTransportMarke(deck, nummer) = befehl {
                self.transport_markieren(deck, nummer, ordnung.and_then(|o| o.gesendet_ns));
                verarbeitet += 1;
                continue;
            }
            if let AudioBefehl::WiederaufbauMarke(generation) = befehl {
                if generation != 0 && generation == self.regler_stream {
                    self.wiederaufbau_melden = Some(generation);
                }
                verarbeitet += 1;
                continue;
            }
            if let AudioBefehl::MonoVorschau(an) = befehl {
                self.mono_vorschau.setze(an);
                verarbeitet += 1;
                continue;
            }
            if let AudioBefehl::EffektfolgeSetzen(_, folge) = &mut befehl {
                folge.stream(self.regler_stream);
            }
            let schnitt_nummer = ordnung
                .filter(|_| transport::ist_schnittbefehl(&befehl))
                .map(|o| o.nummer);
            if let Some(alt) = self.mixer.befehl(befehl) {
                self.entsorge(alt);
            }
            if let Some(o) = ordnung
                && let Some(marke) = o.regler
                && let Some(stelle) = self.regler_marken.get_mut(verarbeitet)
            {
                // Erst nach mixer.befehl: angenommene Queue ist noch keine Anwendung.
                *stelle = Some(marke);
                if let Some(n) = self.regler_nummern.get_mut(verarbeitet) {
                    *n = o.nummer;
                }
                self.regler_im_block = true;
                self.regler_messung_im_block |= !marke.ist_produkt();
            }
            if let Some(nummer) = schnitt_nummer {
                self.mixer.markiere_schnitt_befehl(nummer);
            }
            if let Some(a) = nach_laden_sperren {
                let _ = self
                    .mixer
                    .befehl(AudioBefehl::Seq(a, crate::commands::SeqBefehl::Stop));
            }
            verarbeitet += 1;
        }
    }

    fn regler_melden(&mut self, samples: usize, beginn: Instant) {
        if !self.regler_im_block {
            return;
        }
        self.regler_im_block = false;
        let ns = jetzt_ns();
        let frames = samples
            .checked_div(self.kanaele)
            .and_then(|n| u32::try_from(n).ok())
            .unwrap_or(0);
        let produkt_frames = if self.kanaele > 0 && samples.is_multiple_of(self.kanaele) {
            frames
        } else {
            0
        };
        let hb = self.regler_herzschlag;
        let Some(t) = self.transport.as_ref() else {
            return;
        };
        if self.regler_messung_im_block {
            t.regler.block_fertig(super::reglermessung::ReglerBlock {
                stream_generation: self.regler_stream,
                herzschlag: hb,
                eintritt_ns: zeitpunkt_ns(beginn),
                ende_ns: ns,
                ausgabe_samples: u64::try_from(samples).unwrap_or(0),
                kanaele: u32::try_from(self.kanaele).unwrap_or(0),
                rate: self.regler_rate,
            });
        }
        self.regler_messung_im_block = false;
        for (stelle, nummer) in self
            .regler_marken
            .iter_mut()
            .zip(self.regler_nummern.iter())
        {
            if let Some(marke) = stelle.take() {
                t.regler.angewendet(
                    marke,
                    *nummer,
                    ns,
                    self.regler_stream,
                    hb,
                    if marke.ist_produkt() {
                        produkt_frames
                    } else {
                        frames
                    },
                    self.regler_rate,
                );
            }
        }
    }

    /// Holt einen wartenden Monitor-Ring ab.
    ///
    /// Einmal je Block, vor dem Rendern. Der abgeloeste Griff geht auf den Muell - im
    /// Callback darf er nicht fallen.
    #[inline]
    fn mithoerer_abholen(&mut self) {
        if !self.entsorgung_frei() {
            return;
        }
        if let Ok(neu) = self.mithoer_eingang.pop()
            && let Some(alt) = self.mixer.verbinde_mithoerer(Some(neu))
        {
            self.entsorge(Abfall::Mithoerring(alt));
        }
    }

    /// Schickt Verdrängtes zurück an den Steuer-Thread.
    #[inline]
    fn entsorge(&mut self, alt: Abfall) {
        match self.muell.push(alt) {
            Ok(()) => {
                // Wie voll der Rückkanal wird — belegt = Kapazität minus freie Plätze. Zwei atomare
                // Lesezugriffe des Rings und ein `fetch_max`, kein Lock, keine Allokation.
                let belegt = self
                    .muell
                    .buffer()
                    .capacity()
                    .saturating_sub(self.muell.slots());
                ENTSORGUNG
                    .muell_belegt_max
                    .fetch_max(u32::try_from(belegt).unwrap_or(u32::MAX), Ordering::Relaxed);
            }
            Err(PushError::Full(zurueck)) => {
                // Kann nach der Prüfung in `befehle_abholen` nicht eintreten.
                // Falls doch: parken statt fallen lassen.
                self.parkplatz = Some(zurueck);
                self.telemetrie
                    .entsorgung_geparkt
                    .fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    /// Vor und nach jedem Renderblock: auch ein kurzer gültiger Rest wird
    /// gelatcht, bevor Pause/EOF/Quellenwechsel den nächsten Status entwerten.
    fn rest_abtasten(&mut self) {
        use super::deck_rest::{DeckRestPunkt, RestGrund};
        let gemessen_ns = jetzt_ns();
        for d in DeckId::alle() {
            let deck = self.mixer.deck(d);
            let rest =
                if self.regler_stream == 0 || self.regler_rate == 0 || self.rest_block_folge == 0 {
                    Err(RestGrund::Messwert)
                } else if self.mixer.deck_track_fuehrt(d) {
                    deck.rest_ausgabe_frames()
                } else {
                    Err(RestGrund::DeckInhalt)
                };
            let punkt = DeckRestPunkt {
                stream_generation: self.regler_stream,
                quellen_epoche: deck.quellen_epoche(),
                block_folge: self.rest_block_folge,
                gemessen_ns,
                ausgabe_rate: self.regler_rate,
                rest_ausgabe_frames: rest.ok(),
                ungueltig_grund: rest.err(),
            };
            let messung = self.rest_warnung[d.index()].messen(punkt);
            self.telemetrie.decks[d.index()].rest_messung.setze(messung);
        }
    }

    /// Misst Kanal 1/2 des Gerätepuffers hinter der Mono-Faltung.
    ///
    /// Echtzeit: nur Lesen und Rechnen auf festen Feldern (`StereoMessung::nimm`), kein Heap,
    /// kein Lock, kein I/O. `chunks_exact` erst ab zwei Kanälen: Mit null Kanälen wäre es ein
    /// Panic und damit Stille; mit einem gibt es kein Paar, und der Stand bleibt leer (`frames
    /// == 0`, im Status `null`).
    #[inline]
    fn miss_mono_abgriff(&mut self, aus: &[f32]) {
        self.mono_abgriff.leeren();
        if self.kanaele < 2 {
            return;
        }
        for frame in aus.chunks_exact(self.kanaele) {
            self.mono_abgriff.nimm(frame[0], frame[1]);
        }
    }

    /// Schreibt die Messwerte. Nur Atomics — kein Logging, kein Formatieren.
    #[inline]
    fn melde(&mut self, samples: usize, beginn: Instant) {
        let t = &self.telemetrie;
        self.mixer.ear_sources.publish(&t.ear_sources);
        self.regler_herzschlag = t.herzschlag.fetch_add(1, Ordering::Relaxed).wrapping_add(1);
        t.ton_an.store(self.mixer.testton_an(), Ordering::Relaxed);

        let (seq_laeuft, seq_schritt, seq_bpm, seq_note) = self.mixer.sequenzer_zustand();
        t.seq_laeuft.store(seq_laeuft, Ordering::Relaxed);
        t.seq_schritt.store(seq_schritt as u32, Ordering::Relaxed);
        t.setze_seq_bpm(seq_bpm as f32);
        t.seq_note.store(u32::from(seq_note), Ordering::Relaxed);
        // Der Zeitstempel der freien Aufnahme. Ein `store` mehr, sonst nichts: Quantisiert
        // wird im Steuer-Pfad.
        t.seq_sample
            .store(self.mixer.sequenzer_sample(), Ordering::Relaxed);
        t.seq_verzug
            .store(self.mixer.sequenzer_verzug(), Ordering::Relaxed);
        for (ziel, maske) in t.griffe.iter().zip(self.mixer.griffmasken()) {
            ziel.store(u32::from(maske), Ordering::Relaxed);
        }
        for (ziel, stand) in t.drop.iter().zip(self.mixer.dropstaende()) {
            if let Some(s) = stand {
                let werte = [s.schlaege, s.schlag_s, s.eins_s.unwrap_or(f32::NAN)];
                for (z, w) in ziel.iter().zip(werte) {
                    z.store(w.to_bits(), Ordering::Relaxed);
                }
            }
        }

        // Platz und Kettenstand. Die Oberflaeche zeigt damit, was klingt -
        // nicht nur, was gerade bearbeitet wird.
        let (platz, klingt, glied, durchlauf, ketten_laenge) = self.mixer.kettenzustand();
        // Einmal je Block, nicht je Frame: 512 Vergleiche auf einem Feld, das ohnehin im
        // Cache liegt.
        t.seq_belegung
            .store(self.mixer.sequenzer_belegung(), Ordering::Relaxed);
        t.seq_clips
            .store(self.mixer.sequenzer_clip_maske(), Ordering::Relaxed);
        // Die Belegung ueber alle acht Stimmen - ebenfalls einmal je Block, nicht je
        // Frame.
        let plaetze = self.mixer.sequenzer_belegung_plaetze();
        for (ziel, wort) in t.seq_belegung_plaetze.iter().zip(plaetze) {
            ziel.store(wort, Ordering::Relaxed);
        }
        t.seq_stimmen
            .store(self.mixer.sequenzer_stimmen() as u32, Ordering::Relaxed);
        let (stimmen, klau) = self.mixer.live_voice_snapshot();
        t.seq_live_voice_count.store(stimmen, Ordering::Relaxed);
        t.seq_live_voice_steals.store(klau, Ordering::Relaxed);
        t.seq_platz.store(platz as u32, Ordering::Relaxed);
        t.seq_klingt.store(klingt as u32, Ordering::Relaxed);
        t.seq_glied.store(glied as u32, Ordering::Relaxed);
        t.seq_durchlauf
            .store(u32::from(durchlauf), Ordering::Relaxed);
        t.seq_ketten_laenge
            .store(ketten_laenge as u32, Ordering::Relaxed);

        t.decks_im_umbau();
        for d in DeckId::alle() {
            let deck = self.mixer.deck(d);
            let ziel = &t.decks[d.index()];
            ziel.sequenzer.melde(self.mixer.deck_sequenzer(d));
            ziel.laeuft.store(deck.laeuft(), Ordering::Relaxed);
            ziel.hat_track.store(deck.hat_track(), Ordering::Relaxed);
            ziel.am_ende.store(deck.am_ende(), Ordering::Relaxed);
            ziel.setze_stelle(deck.hoerframe(), deck.position());
            ziel.frames.store(deck.frames() as u64, Ordering::Relaxed);
            ziel.rate.store(deck.track_rate(), Ordering::Relaxed);
            ziel.stream_unterlaeufe
                .store(deck.stream_unterlaeufe(), Ordering::Relaxed);
            ziel.keylock_deckel
                .store(deck.keylock_deckel(), Ordering::Relaxed);

            let pegel = self.mixer.deck_pegel(d);
            ziel.setze_pegel(pegel.spitze(), pegel.rms(), pegel.gehalten());
            // Der zweite Abgriff je Kanal. Er kostet drei Stores je Deck und Callback —
            // dieselbe Grössenordnung wie die Zeile darüber, und beide liegen ausserhalb der
            // Mischschleife.
            let vor = self.mixer.deck_pegel_vor_fader(d);
            ziel.setze_pegel_vor_fader(vor.spitze(), vor.rms(), vor.gehalten());
            // Die angelegten Faktoren von Fader, Crossfader und Send: drei Lesezugriffe auf die Glaetter und vier Stores
            // je Deck und Block, ausserhalb der Mischschleife - kein Heap, kein Lock, kein Panic.
            if let Some((fader, xfade, send)) = self.mixer.kanal_wirksam(d) {
                ziel.setze_kanal_wirksam(fader, xfade, send);
            }
            let (loop_von, loop_bis) = deck.loop_grenzen().unwrap_or((0, 0));
            ziel.setze_pitch(deck.pitch() as f32);
            ziel.loop_an.store(deck.loop_laeuft(), Ordering::Relaxed);
            ziel.loop_naht_sanft
                .store(deck.loop_naht_sanft(), Ordering::Relaxed);
            ziel.loop_von.store(loop_von, Ordering::Relaxed);
            ziel.loop_bis.store(loop_bis, Ordering::Relaxed);
            ziel.setze_slip_position(deck.slip_position());
            // Release nach den Transportwerten dieses gerenderten Blocks.
            if let Some(beginn) = self.transport_beginn_ns[d.index()].take() {
                self.transport_dauer_ns[d.index()] = Some(jetzt_ns().saturating_sub(beginn));
            }
            ziel.transport_messung.setze(
                self.transport_angewendet[d.index()],
                self.transport_dauer_ns[d.index()],
            );
            ziel.transport_angewendet
                .store(self.transport_angewendet[d.index()], Ordering::Release);
            ziel.transfer_angewendet
                .store(self.mixer.transfer_stamp(d), Ordering::Release);
        }
        t.decks_gelten_ab(self.ereignisse.as_ref().map(|e| e.block_ende()));

        let master = self.mixer.master_pegel();
        t.setze_master_pegel(master.spitze(), master.rms(), master.gehalten());
        t.setze_master_ausgang(self.mixer.master_messung());
        t.stereo.setze(self.mixer.stereo_stand());
        t.mono_vorschau
            .store(self.mono_vorschau.an(), Ordering::Relaxed);
        // Derselbe Block hinter der Faltung: ein Seqlock-Satz wie `stereo`, nur Atomics.
        t.mono_abgriff.setze(self.mono_abgriff.stand());
        t.setze_cue_ausgang(self.mixer.cue_messung());
        t.setze_booth_ausgang(self.mixer.booth_messung());
        // Und der Kopfhörerbus daneben — drei Stores je Callback, ausserhalb der
        // Mischschleife, dieselbe Grössenordnung wie die Zeile darüber.
        let cue = self.mixer.cue_pegel();
        t.setze_cue_pegel(cue.spitze(), cue.rms(), cue.gehalten());

        let frames = samples.checked_div(self.kanaele).unwrap_or(0);
        // Die Pegel der Mixerseite: gehaltene Spitzen mit rund 140 ms Rückfall, nur wo jemand sie abfragt.
        let rest = 1.0 - frames as f32 / (self.abtastrate.max(1.0) * PEGEL_RUECKFALL_S);
        self.mixer
            .melde_seq_pegel(&t.seq_pegel, rest.clamp(0.0, 1.0));
        let block_frames = frames.min(u32::MAX as usize) as u32;
        if block_frames > 0 {
            self.puffer_min_frames = if self.puffer_min_frames == 0 {
                block_frames
            } else {
                self.puffer_min_frames.min(block_frames)
            };
            self.puffer_max_frames = self.puffer_max_frames.max(block_frames);
            t.puffer_min_frames
                .store(self.puffer_min_frames, Ordering::Relaxed);
            t.puffer_max_frames
                .store(self.puffer_max_frames, Ordering::Relaxed);
        }
        t.puffer_frames.store(block_frames, Ordering::Relaxed);

        self.melde_rechenzeit(beginn.elapsed(), frames);
        // Erst nach allen tatsächlichen Deck-/Mixerwerten. Ein priorisierter Stop kann
        // diese separate FIFO-Endmarke nicht vorziehen.
        if let Some(generation) = self.wiederaufbau_melden.take() {
            self.telemetrie
                .wiederaufbau_angewendet
                .store(generation, Ordering::Release);
        }
    }

    #[inline]
    fn melde_rechenzeit(&mut self, gebraucht: std::time::Duration, frames: usize) {
        let t = &self.telemetrie;
        // Auslastung: Rechenzeit im Verhältnis zur Blockdauer. Dauerhaft über 0,7 heisst,
        // dass es demnächst knackt.
        if frames > 0 && self.abtastrate > 0.0 {
            let budget = f64::from(frames as u32) / f64::from(self.abtastrate);
            let last = (gebraucht.as_secs_f64() / budget) as f32;
            t.setze_last(last);
            // Dieselbe Zahl trägt das Livebudget: Wer Luft hat, gibt keinen Ton ab.
            self.mixer.live_last_melden(last);
        }
        // Dieselbe Dauer noch einmal, aber als Verteilung. `last` ist ein Momentanwert
        // und `lastSpitze` ein Maximum über die ganze Laufzeit.
        t.takt
            .melde_dauer(gebraucht.as_nanos() as u64, self.letzte_periode_ns);
    }
}

/// Liest `HADES_PRUEF_BREMSE` — Millisekunden, die der Callback absichtlich zu lange rechnet.
///
/// Die Kontrolle des Messplatzes. Eine Probe, die keine Lücken findet, hat entweder eine gesunde Engine
/// gemessen oder gar nichts.
fn bremse_ns() -> u64 {
    let Some(text) = crate::ressourcen::pruefschalter::wert("HADES_PRUEF_BREMSE") else {
        return 0;
    };
    let ms: f64 = text.trim().parse().unwrap_or(0.0);
    if ms.is_finite() && ms > 0.0 {
        (ms * 1_000_000.0) as u64
    } else {
        0
    }
}

/// Schiebt einen fertigen Block in den Aufnahme-Ringbuffer.
///
/// Abgegriffen wird hinter Soft-Clip und Klemmung: Aufgenommen wird,
/// was aus dem Gerät kommt, nicht was der Mixer gerne hätte.
///
/// Ist der Puffer voll, werden die Samples verworfen.
#[inline]
fn nimm_auf(
    puffer: &mut Producer<f32>,
    an: &AtomicBool,
    verworfen_gesamt: &AtomicU64,
    aus: &[f32],
    kanaele: usize,
    grenze: &AufnahmeGrenze,
) {
    nimm_auf_mit_eintritt(puffer, an, verworfen_gesamt, aus, kanaele, grenze, || {});
}

#[inline]
fn nimm_auf_mit_eintritt(
    puffer: &mut Producer<f32>,
    an: &AtomicBool,
    verworfen_gesamt: &AtomicU64,
    aus: &[f32],
    kanaele: usize,
    grenze: &AufnahmeGrenze,
    nach_an: impl FnOnce(),
) {
    nimm_auf_begleitet(
        puffer,
        an,
        verworfen_gesamt,
        aus,
        kanaele,
        grenze,
        AufnahmeBegleitung {
            nach_an,
            herkunft: None,
        },
    );
}

struct AufnahmeBegleitung<'a, F> {
    nach_an: F,
    herkunft: Option<&'a mut super::herkunft::HerkunftAudio>,
}

fn nimm_auf_mit_herkunft(
    puffer: &mut Producer<f32>,
    an: &AtomicBool,
    verworfen_gesamt: &AtomicU64,
    aus: &[f32],
    kanaele: usize,
    grenze: &AufnahmeGrenze,
    herkunft: &mut super::herkunft::HerkunftAudio,
) {
    nimm_auf_begleitet(
        puffer,
        an,
        verworfen_gesamt,
        aus,
        kanaele,
        grenze,
        AufnahmeBegleitung {
            nach_an: || {},
            herkunft: Some(herkunft),
        },
    );
}

fn nimm_auf_begleitet(
    puffer: &mut Producer<f32>,
    an: &AtomicBool,
    verworfen_gesamt: &AtomicU64,
    aus: &[f32],
    kanaele: usize,
    grenze: &AufnahmeGrenze,
    begleitung: AufnahmeBegleitung<'_, impl FnOnce()>,
) {
    let Some(_wache) = grenze.eintritt(an) else {
        return;
    };
    (begleitung.nach_an)();
    // `max(1)`: Eine Division durch null wäre ein Panic, und ein Panic im Callback ist
    // Stille.
    let kanaele = kanaele.max(1);
    let angeboten = aus.len() / kanaele;
    // `slots()` ist die Zahl freier Plätze; sie wird vor dem Chunk gelesen, denn
    // `write_chunk_uninit` gibt bei zu wenig Platz `Err` zurück, und ein Fehlschlag
    // hier wäre ein ganzer Block statt eines Frames.
    let passt = puffer.slots() / kanaele;
    let frames = angeboten.min(passt);
    let werte = frames * kanaele;

    let mut geschrieben = 0usize;
    if werte > 0
        && let Some(block) = aus.get(..werte)
        && let Ok(chunk) = puffer.write_chunk_uninit(werte)
    {
        geschrieben = chunk.fill_from_iter(block.iter().copied());
    }

    if let Some(h) = begleitung.herkunft
        && let Some(k) = grenze.herkunft()
    {
        // Noch innerhalb derselben geliehenen Wache: Stop sieht auch den
        // tatsächlichen Abschluss dieses Segment-Schreibvorgangs.
        h.angenommen(k, geschrieben / kanaele);
    }

    // Gezählt wird, was wirklich fehlt, in Samples — so steht es im Protokoll
    // (`audio.aufnahmeVerworfen`) und so zeigt es die Oberfläche. Ein angebrochener
    // letzter Frame im Eingang zählt nicht mit: Er ist kein Frame und käme so auch nie
    // in die Datei; cpal liefert ohnehin nur ganze.
    let verworfen = (angeboten * kanaele).saturating_sub(geschrieben) as u64;
    if verworfen > 0 {
        verworfen_gesamt.fetch_add(verworfen, Ordering::Relaxed);
    }
}

/// Kopiert einen fertigen Summenblock in den Ring des Ohrs.
///
/// Echtzeit.
#[inline]
fn write_ear_block(tap: &mut Option<EarTap>, block: &[f32], channels: usize) {
    let Some(tap) = tap.as_mut() else {
        return;
    };
    let channels = channels.max(1);
    let offered = block.len() / channels;
    let fits = tap.ring.slots() / 2;
    let frames = offered.min(fits);

    let mut written = 0usize;
    if frames > 0
        && let Ok(chunk) = tap.ring.write_chunk_uninit(frames * 2)
    {
        written = if channels == 2 {
            match block.get(..frames * 2) {
                Some(part) => chunk.fill_from_iter(part.iter().copied()),
                None => 0,
            }
        } else {
            let second = usize::from(channels > 1);
            chunk.fill_from_iter(block.chunks_exact(channels).take(frames).flat_map(|frame| {
                let left = frame.first().copied().unwrap_or(0.0);
                [left, frame.get(second).copied().unwrap_or(left)]
            }))
        };
    }

    let dropped = (offered as u64).saturating_sub(written as u64 / 2);
    if dropped > 0 {
        tap.dropped_frames.fetch_add(dropped, Ordering::Relaxed);
    }
}

/// Kontrollierter echter Callback-Abgriff am vollen Stereo-Ring; nur Testpfad.
#[cfg(test)]
pub(crate) fn voller_aufnahmering_fuer_test(verworfen: &AtomicU64) {
    let (mut sender, _empfaenger) = rtrb::RingBuffer::<f32>::new(2);
    let an = AtomicBool::new(true);
    nimm_auf(
        &mut sender,
        &an,
        verworfen,
        &[0.25, -0.25],
        2,
        &AufnahmeGrenze::default(),
    );
    // Kein Consumer liest: Der zweite ganze Stereo-Frame muss verworfen werden.
    nimm_auf(
        &mut sender,
        &an,
        verworfen,
        &[0.5, -0.5],
        2,
        &AufnahmeGrenze::default(),
    );
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::decode::GeteilterTrack;
    use crate::decode::TrackPuffer;
    use rtrb::RingBuffer;

    // Direkte Ringtests verwenden denselben begrenzten Produktweg.
    fn nimm_auf(p: &mut Producer<f32>, an: &AtomicBool, v: &AtomicU64, pcm: &[f32], k: usize) {
        super::nimm_auf(p, an, v, pcm, k, &AufnahmeGrenze::default());
    }

    const SR: f32 = 48_000.0;
    const KANAELE: usize = 2;
    const MUELL_KAPAZITAET: usize = 4;

    struct Aufbau {
        sender: Producer<AudioBefehl>,
        muell_rx: Consumer<Abfall>,
        cb: AudioCallback,
        tele: Arc<Telemetrie>,
    }

    fn aufbau() -> Aufbau {
        aufbau_mit(false)
    }

    fn aufbau_mit(stumm: bool) -> Aufbau {
        let (sender, empfaenger) = RingBuffer::<AudioBefehl>::new(64);
        let (muell_tx, muell_rx) = RingBuffer::<Abfall>::new(MUELL_KAPAZITAET);
        let (_mithoer_tx, mithoer_rx) = RingBuffer::<Mithoerring>::new(2);
        let tele = Arc::new(Telemetrie::default());
        let (auf_tx, _auf_rx) = rtrb::RingBuffer::<f32>::new(1024);
        let cb = AudioCallback::neu(
            SR,
            KANAELE,
            empfaenger,
            muell_tx,
            mithoer_rx,
            Arc::clone(&tele),
            None,
            Aufnahmeabgriff {
                puffer: auf_tx,
                an: Arc::new(AtomicBool::new(false)),
                grenze: Arc::new(AufnahmeGrenze::default()),
                verworfen: Arc::new(AtomicU64::new(0)),
            },
        )
        .mit_stumm(stumm);
        Aufbau {
            sender,
            muell_rx,
            cb,
            tele,
        }
    }

    fn track(frames: usize) -> GeteilterTrack {
        Arc::new(TrackPuffer::fuer_test(
            vec![0.25f32; frames * 2].into_boxed_slice(),
            2,
            48_000,
            frames,
        ))
    }

    #[test]
    fn wiederaufbau_quittiert_fifoende_erst_nach_echtem_deckzustand_ohne_heap() {
        let mut a = aufbau();
        a.cb = a.cb.mit_regler_profil(51, 48_000);
        for _ in 0..MAX_BEFEHLE_PRO_BLOCK {
            a.sender.push(AudioBefehl::TestTon(false)).unwrap();
        }
        for b in [
            AudioBefehl::DeckLade(DeckId::A, track(192_000)),
            AudioBefehl::DeckSuche(DeckId::A, 45_123),
            AudioBefehl::DeckLoop(DeckId::A, 24_000, 168_000),
            AudioBefehl::DeckLoopNaht(DeckId::A, true),
            AudioBefehl::DeckPlay(DeckId::A),
            AudioBefehl::WiederaufbauMarke(51),
        ] {
            a.sender.push(b).unwrap();
        }
        let mut aus = [0.0; 128 * KANAELE];
        a.cb.fuelle(&mut aus);
        assert_eq!(a.tele.wiederaufbau_angewendet.load(Ordering::Acquire), 0);
        assert!(!a.tele.decks[0].hat_track.load(Ordering::Relaxed));
        // Selbst das vollständige Abholen ist noch keine Veröffentlichung.
        a.cb.befehle_abholen(Instant::now());
        assert_eq!(a.tele.wiederaufbau_angewendet.load(Ordering::Acquire), 0);
        crate::haufenzaehler::nullen();
        a.cb.fuelle(&mut aus);
        let allokationen = crate::haufenzaehler::rufe();
        let freigaben = crate::haufenzaehler::freigegeben();
        assert_eq!((allokationen, freigaben), (0, 0));
        assert_eq!(a.tele.wiederaufbau_angewendet.load(Ordering::Acquire), 51);
        let deck = &a.tele.decks[0];
        assert!(deck.hat_track.load(Ordering::Relaxed));
        assert!(deck.laeuft.load(Ordering::Relaxed));
        assert!(deck.loop_an.load(Ordering::Relaxed));
        assert!(deck.loop_naht_sanft.load(Ordering::Relaxed));
        assert_eq!(deck.loop_von.load(Ordering::Relaxed), 24_000);
        assert_eq!(deck.loop_bis.load(Ordering::Relaxed), 168_000);
        assert_eq!(deck.position.load(Ordering::Relaxed), 45_251);
        // Ein späterer echter Bedienbefehl gewinnt; die Bestätigung ist kein Sollspiegel.
        a.sender.push(AudioBefehl::DeckLoopAus(DeckId::A)).unwrap();
        a.sender.push(AudioBefehl::DeckPause(DeckId::A)).unwrap();
        a.sender
            .push(AudioBefehl::DeckSuche(DeckId::A, 72_123))
            .unwrap();
        a.cb.fuelle(&mut aus);
        assert_eq!(a.tele.wiederaufbau_angewendet.load(Ordering::Acquire), 51);
        assert!(!deck.loop_an.load(Ordering::Relaxed));
        assert!(!deck.laeuft.load(Ordering::Relaxed));
        assert_eq!(deck.position.load(Ordering::Relaxed), 72_123);
    }

    #[test]
    fn wiederaufbau_ignoriert_null_alte_und_fremde_generation_auch_in_ruhe() {
        let mut a = aufbau();
        a.cb = a.cb.mit_regler_profil(12, 48_000);
        for generation in [0, 11, 13] {
            a.sender
                .push(AudioBefehl::WiederaufbauMarke(generation))
                .unwrap();
            a.cb.fuelle(&mut [0.0; 128 * KANAELE]);
            assert_eq!(a.tele.wiederaufbau_angewendet.load(Ordering::Acquire), 0);
        }
        a.sender.push(AudioBefehl::WiederaufbauMarke(12)).unwrap();
        a.cb.fuelle(&mut [0.0; 128 * KANAELE]);
        assert_eq!(a.tele.wiederaufbau_angewendet.load(Ordering::Acquire), 12);
        assert!(!a.tele.decks[0].hat_track.load(Ordering::Relaxed));
        assert!(!a.tele.decks[0].laeuft.load(Ordering::Relaxed));
    }

    #[test]
    fn priorisierter_stop_bestaetigt_keinen_blockierten_wiederaufbau() {
        let mut a = prioritaetsaufbau();
        a.cb = a.cb.mit_regler_profil(7, 48_000);
        deck_direkt_starten(&mut a);
        muell_und_parkplatz_fuellen(&mut a);
        assert_eq!(
            a.kern.sende_alle(
                vec![
                    AudioBefehl::DeckLade(DeckId::A, track(192_000)),
                    AudioBefehl::DeckSuche(DeckId::A, 45_123),
                    AudioBefehl::DeckLoop(DeckId::A, 24_000, 168_000),
                    AudioBefehl::DeckPlay(DeckId::A),
                    AudioBefehl::WiederaufbauMarke(7),
                ],
                1
            ),
            Some(true)
        );
        assert_eq!(
            a.kern.sende_alle(
                vec![
                    AudioBefehl::DeckStop(DeckId::A),
                    AudioBefehl::DeckTransportMarke(DeckId::A, 999),
                ],
                10
            ),
            Some(true)
        );
        let mut aus = [0.0; 128 * KANAELE];
        crate::haufenzaehler::nullen();
        a.cb.fuelle(&mut aus);
        let allokationen = crate::haufenzaehler::rufe();
        let freigaben = crate::haufenzaehler::freigegeben();
        assert_eq!((allokationen, freigaben), (0, 0));
        assert_eq!(
            a.tele.decks[0].transport_angewendet.load(Ordering::Acquire),
            999
        );
        assert_eq!(a.tele.wiederaufbau_angewendet.load(Ordering::Acquire), 0);
        while a.muell.pop().is_ok() {}
        drop(a.cb.parkplatz.take());
        a.cb.fuelle(&mut aus);
        assert_eq!(a.tele.wiederaufbau_angewendet.load(Ordering::Acquire), 7);
        assert!(
            !a.tele.decks[0].laeuft.load(Ordering::Relaxed),
            "der neuere Stop bleibt wirksam"
        );
        assert_eq!(a.tele.decks[0].frames.load(Ordering::Relaxed), 192_000);
    }

    // ── Das Ohr

    /// Hängt einem Aufbau ein Ohr ein und gibt Leseende und Verlustzähler zurück.
    fn haenge_ohr_ein(
        cb: &mut AudioCallback,
        kapazitaet: usize,
    ) -> (Consumer<f32>, Arc<AtomicU64>) {
        let (tx, rx) = RingBuffer::<f32>::new(kapazitaet);
        let verworfen = Arc::new(AtomicU64::new(0));
        cb.ear = Some(EarTap {
            ring: tx,
            dropped_frames: Arc::clone(&verworfen),
        });
        (rx, verworfen)
    }

    #[test]
    fn callback_meldet_globalen_beat_trotz_stummer_geraeteausgabe() {
        use crate::audio::ohr::quellen::GLOBAL;
        use crate::commands::{SeqBefehl, Seqadresse};
        let mut a = aufbau_mit(true);
        let (_ring, _lost) = haenge_ohr_ein(&mut a.cb, 192_000);
        for step in [0, 4, 8, 12] {
            a.sender
                .push(
                    SeqBefehl::Schritt(crate::audio::Stimme::Kick, step, true)
                        .an(Seqadresse::Global),
                )
                .unwrap();
        }
        a.sender
            .push(SeqBefehl::Start.an(Seqadresse::Global))
            .unwrap();
        let mut peak = 0.0f32;
        for _ in 0..100 {
            let mut output = [1.0; 960];
            crate::haufenzaehler::nullen();
            a.cb.fuelle(&mut output);
            assert_eq!(crate::haufenzaehler::rufe(), 0);
            assert_eq!(crate::haufenzaehler::freigegeben(), 0);
            assert!(output.iter().all(|s| *s == 0.0));
            peak = peak.max(a.tele.ear_sources.read().unwrap()[GLOBAL].rms);
        }
        assert!(peak > 0.01);
    }

    /// Ein Stereotrack, dessen Seiten sich unterscheiden: links ein Sinus, rechts derselbe halb so laut
    /// und gegenphasig. Ein Abgriff, der die Seiten vertauschte oder mischte, fiele daran auf.
    fn ohr_track(frames: usize) -> GeteilterTrack {
        let pcm: Vec<f32> = (0..frames)
            .flat_map(|n| {
                let x = 0.3 * (n as f32 * 0.05).sin();
                [x, -0.5 * x]
            })
            .collect();
        Arc::new(TrackPuffer::fuer_test(
            pcm.into_boxed_slice(),
            2,
            48_000,
            frames,
        ))
    }

    fn spiele_ohr_track(sender: &mut Producer<AudioBefehl>) {
        sender
            .push(AudioBefehl::DeckLade(DeckId::A, ohr_track(48_000)))
            .unwrap();
        sender
            .push(AudioBefehl::DeckGainDb(DeckId::A, 0.0))
            .unwrap();
        sender.push(AudioBefehl::DeckPlay(DeckId::A)).unwrap();
    }

    fn leere(ring: &mut Consumer<f32>) -> Vec<f32> {
        std::iter::from_fn(|| ring.pop().ok()).collect()
    }

    /// Treue: Das Ohr hört Sample für Sample, was die Aufnahme schreibt — bei 128, 480 und 1024
    /// Frames je Block. Kontrolle: An einer stummen Engine ist der Geräteblock null, der Ohr-Ring
    /// nicht: Das Ohr hört, was die Summe täte.
    #[test]
    fn das_ohr_hoert_sample_fuer_sample_was_die_aufnahme_schreibt() {
        for frames in [128usize, 480, 1024] {
            for stumm in [false, true] {
                let mut a = aufbau_mit(stumm);
                let (auf_tx, mut auf_rx) = RingBuffer::<f32>::new(1 << 16);
                a.cb.aufnahme = auf_tx;
                a.cb.aufnahme_an.store(true, Ordering::Relaxed);
                let (mut ohr_rx, verworfen) = haenge_ohr_ein(&mut a.cb, 1 << 16);
                spiele_ohr_track(&mut a.sender);

                let mut aus = vec![0.0; frames * KANAELE];
                let mut geraet = Vec::new();
                for _ in 0..8 {
                    a.cb.fuelle(&mut aus);
                    geraet.extend_from_slice(&aus);
                }
                let aufgenommen = leere(&mut auf_rx);
                let gehoert = leere(&mut ohr_rx);
                assert_eq!(
                    gehoert.len(),
                    frames * 2 * 8,
                    "{frames} Frames, stumm {stumm}"
                );
                assert!(
                    gehoert == aufgenommen,
                    "{frames} Frames, stumm {stumm}: Ohr und Aufnahme weichen ab"
                );
                assert!(
                    gehoert.iter().any(|x| x.abs() > 0.05),
                    "das Ohr hat Ton gehört, nicht Nullen"
                );
                assert_eq!(verworfen.load(Ordering::Relaxed), 0);
                if stumm {
                    assert!(
                        geraet.iter().all(|x| *x == 0.0),
                        "die stumme Engine gibt Nullen aus"
                    );
                } else {
                    assert!(geraet == gehoert, "ohne Stumm ist das Gerät die Summe");
                }
            }
        }
    }

    /// Der gemeinsame Stream: Liegt der Kopfhörer auf Kanal 3/4, hört das Ohr den Master-Block
    /// (stereo) und nicht den vierkanaligen Gerätepuffer. Kontrolle: Der Gerätepuffer ist doppelt so
    /// lang, und seine Kanäle 1/2 sind genau das Gehörte.
    #[test]
    fn das_ohr_hoert_im_gemeinsamen_stream_die_summe_und_nicht_den_kopfhoerer() {
        let (mut sender, empfaenger) = RingBuffer::<AudioBefehl>::new(64);
        let (muell_tx, _muell_rx) = RingBuffer::<Abfall>::new(MUELL_KAPAZITAET);
        let (_mithoer_tx, mithoer_rx) = RingBuffer::<Mithoerring>::new(2);
        let (auf_tx, mut auf_rx) = RingBuffer::<f32>::new(1 << 16);
        let an = Arc::new(AtomicBool::new(true));
        let mut cb = AudioCallback::neu(
            SR,
            4,
            empfaenger,
            muell_tx,
            mithoer_rx,
            Arc::new(Telemetrie::default()),
            None,
            Aufnahmeabgriff {
                puffer: auf_tx,
                an,
                grenze: Arc::new(AufnahmeGrenze::default()),
                verworfen: Arc::new(AtomicU64::new(0)),
            },
        )
        .mit_cue(Busziel::GleicherStream { erster_kanal: 2 }, 4_800);
        let (mut ohr_rx, verworfen) = haenge_ohr_ein(&mut cb, 1 << 16);
        spiele_ohr_track(&mut sender);

        let frames = 480;
        let mut aus = vec![0.0; frames * 4];
        let mut geraet = Vec::new();
        for _ in 0..4 {
            cb.fuelle(&mut aus);
            geraet.extend_from_slice(&aus);
        }
        let gehoert = leere(&mut ohr_rx);
        assert_eq!(gehoert.len(), frames * 2 * 4, "stereo, nicht vierkanalig");
        assert!(
            gehoert == leere(&mut auf_rx),
            "derselbe Block wie die Aufnahme"
        );
        assert!(gehoert.iter().any(|x| x.abs() > 0.05));
        let vorn: Vec<f32> = geraet
            .as_chunks::<4>()
            .0
            .iter()
            .flat_map(|f| [f[0], f[1]])
            .collect();
        assert!(
            vorn == gehoert,
            "Kanal 1/2 des Geräts ist die gehörte Summe"
        );
        assert_eq!(verworfen.load(Ordering::Relaxed), 0);
    }

    /// Jede andere Kanalzahl ergibt zwei Werte je Frame, die ersten zwei — bei einem Kanal denselben
    /// zweimal. Ein angebrochener Frame am Ende zählt nicht. Kontrolle: Kanalzahl null ist kein Panic
    /// (sie wird wie eins behandelt).
    #[test]
    fn das_ohr_nimmt_je_frame_die_ersten_zwei_werte() {
        let (tx, mut rx) = RingBuffer::<f32>::new(64);
        let verworfen = Arc::new(AtomicU64::new(0));
        let mut tap = Some(EarTap {
            ring: tx,
            dropped_frames: Arc::clone(&verworfen),
        });
        write_ear_block(&mut tap, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0], 4);
        assert_eq!(leere(&mut rx), [1.0, 2.0, 5.0, 6.0]);
        write_ear_block(&mut tap, &[0.5, 0.25], 1);
        assert_eq!(leere(&mut rx), [0.5, 0.5, 0.25, 0.25]);
        write_ear_block(&mut tap, &[1.0, 2.0, 3.0], 2);
        assert_eq!(
            leere(&mut rx),
            [1.0, 2.0],
            "der halbe Frame bleibt draussen"
        );
        write_ear_block(&mut tap, &[0.75], 0);
        assert_eq!(leere(&mut rx), [0.75, 0.75]);
        write_ear_block(&mut tap, &[], 2);
        assert!(leere(&mut rx).is_empty());
        assert_eq!(verworfen.load(Ordering::Relaxed), 0);

        // Ohne Ohr geschieht nichts — auch kein Zählen.
        let mut keins: Option<EarTap> = None;
        write_ear_block(&mut keins, &[1.0, 2.0], 2);
    }

    /// Voller Ring: Kapazität für einen Frame, niemand liest — der zweite Frame wird verworfen, der
    /// Zähler steigt um genau eins, der Aufruf kehrt zurück. Passt nur ein Teil, fällt der Schwanz, und
    /// nie ein halber Frame. Kontrolle: Mit einem Leser dazwischen bleibt der Zähler null.
    #[test]
    fn ein_voller_ohr_ring_verwirft_ganze_frames_und_zaehlt_sie() {
        let (tx, mut rx) = RingBuffer::<f32>::new(2);
        let verworfen = Arc::new(AtomicU64::new(0));
        let mut tap = Some(EarTap {
            ring: tx,
            dropped_frames: Arc::clone(&verworfen),
        });
        write_ear_block(&mut tap, &[0.25, -0.25], 2);
        assert_eq!(verworfen.load(Ordering::Relaxed), 0);
        write_ear_block(&mut tap, &[0.5, -0.5], 2);
        assert_eq!(verworfen.load(Ordering::Relaxed), 1);
        assert_eq!(
            leere(&mut rx),
            [0.25, -0.25],
            "der erste Frame steht unversehrt"
        );

        // Mit Leser: derselbe Ring, dieselben zwei Blöcke, kein Verlust mehr.
        write_ear_block(&mut tap, &[0.25, -0.25], 2);
        assert_eq!(leere(&mut rx).len(), 2);
        write_ear_block(&mut tap, &[0.5, -0.5], 2);
        assert_eq!(leere(&mut rx), [0.5, -0.5]);
        assert_eq!(
            verworfen.load(Ordering::Relaxed),
            1,
            "mit Leser kommt keiner dazu"
        );

        // Fünf freie Plätze sind zwei Frames und ein halber: Zwei gehen hinein, zwei fallen.
        let (tx, mut rx) = RingBuffer::<f32>::new(5);
        let verworfen = Arc::new(AtomicU64::new(0));
        let mut tap = Some(EarTap {
            ring: tx,
            dropped_frames: Arc::clone(&verworfen),
        });
        write_ear_block(&mut tap, &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0], 2);
        assert_eq!(verworfen.load(Ordering::Relaxed), 2);
        assert_eq!(
            leere(&mut rx),
            [1.0, 2.0, 3.0, 4.0],
            "der Anfang bleibt, der Schwanz fällt"
        );
        // Und mit vier Kanälen zählt der Verlust weiter in Frames, nicht in Werten.
        let (tx, _rx) = RingBuffer::<f32>::new(2);
        let verworfen = Arc::new(AtomicU64::new(0));
        let mut tap = Some(EarTap {
            ring: tx,
            dropped_frames: Arc::clone(&verworfen),
        });
        write_ear_block(&mut tap, &[1.0; 12], 4);
        assert_eq!(
            verworfen.load(Ordering::Relaxed),
            2,
            "drei Frames angeboten, einer passte"
        );
    }

    /// Bitgleich und ohne Haufen: Über tausend Blöcke ist die Ausgabe mit Ohr dieselbe wie ohne, und
    /// der Callback berührt mit Ohr den Haufen nicht — auch dann nicht, wenn der Ring längst voll ist und
    /// jeder Block verworfen wird. Kontrolle: Ein absichtliches `Vec` zählt.
    #[test]
    fn das_ohr_aendert_die_ausgabe_nicht_und_beruehrt_den_haufen_nicht() {
        use crate::haufenzaehler;
        let bloecke = 1000;
        let frames = 480;
        let lauf = |mit_ohr: bool| -> (Vec<f32>, u64, (u64, u64)) {
            let mut a = aufbau();
            // 20 000 Werte: Nach rund zwanzig Blöcken ist der Ring voll, und niemand liest.
            let ohr = mit_ohr.then(|| haenge_ohr_ein(&mut a.cb, 20_000));
            spiele_ohr_track(&mut a.sender);
            let mut aus = vec![0.0; frames * KANAELE];
            let mut alles = Vec::with_capacity(bloecke * frames * KANAELE);
            // Der erste Block holt die Befehle ab und lädt das Deck; gezählt wird danach.
            a.cb.fuelle(&mut aus);
            alles.extend_from_slice(&aus);
            haufenzaehler::nullen();
            let mut gezaehlt = (0, 0);
            for _ in 1..bloecke {
                a.cb.fuelle(&mut aus);
                gezaehlt.0 += haufenzaehler::rufe();
                gezaehlt.1 += haufenzaehler::freigegeben();
                alles.extend_from_slice(&aus);
                haufenzaehler::nullen();
            }
            let verworfen = ohr.map_or(0, |(_, v)| v.load(Ordering::Relaxed));
            (alles, verworfen, gezaehlt)
        };
        let (ohne, _, haufen_ohne) = lauf(false);
        let (mit, verworfen, haufen_mit) = lauf(true);
        assert!(ohne == mit, "das Ohr hat die Ausgabe verändert");
        assert!(ohne.iter().any(|x| x.abs() > 0.05), "der Lauf hatte Ton");
        assert_eq!(
            haufen_mit,
            (0, 0),
            "der Callback mit Ohr hat den Haufen berührt"
        );
        assert_eq!(haufen_ohne, (0, 0));
        assert_eq!(
            verworfen,
            (bloecke * frames - 10_000) as u64,
            "der volle Ring verwirft, was nicht mehr passt, und zählt jeden Frame"
        );

        haufenzaehler::nullen();
        let absichtlich: Vec<u8> = Vec::with_capacity(64);
        assert!(
            haufenzaehler::rufe() > 0,
            "das Messgerät sieht ein Vec nicht"
        );
        // Der Vektor muss gebraucht werden, sonst darf ihn der Übersetzer wegwerfen.
        assert_eq!(absichtlich.capacity(), 64);
    }

    /// Was der Abgriff kostet — nur im Release-Lauf sinnvoll, darum ignoriert:
    /// `cargo test --release ohr_kosten_je_block -- --ignored --nocapture`.
    ///
    /// Gemessen wird `write_ear_block` allein, mit dem echten Ring (eine Sekunde Stereo bei 48 kHz) und
    /// einem zweiten Faden, der ihn fortlaufend leert und dabei jeden Wert liest, wie der Faden des
    /// Ohrs. Der Leser schläft hier nicht 25 ms: Hunderttausend Blöcke im Gerätetakt wären siebzehn
    /// Minuten.
    #[test]
    #[ignore = "Messung, nur im Release-Lauf aussagekräftig"]
    fn ohr_kosten_je_block_release() {
        /// Der Ring des Messaufbaus: eine Sekunde Stereo bei 48 kHz, wie in der Engine.
        const RING: usize = 96_000;
        struct Messung {
            mittel_us: f64,
            median_us: f64,
            p999_us: f64,
            verworfen_anteil: f64,
        }
        fn miss(werte: usize, kopien: usize, runden: usize) -> Messung {
            let bedarf = werte * kopien;
            assert!(
                bedarf <= RING / 2,
                "eine Runde ({bedarf} Werte) muss in den halben Ring passen"
            );
            let (tx, mut rx) = RingBuffer::<f32>::new(RING);
            let verworfen = Arc::new(AtomicU64::new(0));
            let mut tap = Some(EarTap {
                ring: tx,
                dropped_frames: Arc::clone(&verworfen),
            });
            let stop = Arc::new(AtomicBool::new(false));
            let stop_leser = Arc::clone(&stop);
            let leser = std::thread::spawn(move || {
                let mut summe = 0.0f64;
                while !stop_leser.load(Ordering::Relaxed) {
                    let n = rx.slots();
                    if n > 0
                        && let Ok(chunk) = rx.read_chunk(n)
                    {
                        let (a, b) = chunk.as_slices();
                        // Jeden Wert, nicht nur den ersten: Erst das holt die Datenzeilen des Rings auf
                        // den Kern des Lesers, wie es der Faden des Ohrs tut.
                        for wert in a.iter().chain(b) {
                            summe += f64::from(*wert);
                        }
                        chunk.commit_all();
                    } else {
                        std::hint::spin_loop();
                    }
                }
                summe
            });
            let block: Vec<f32> = (0..werte).map(|i| (i as f32 * 0.01).sin()).collect();
            let mut dauern = Vec::with_capacity(runden);
            for _ in 0..runden {
                // Erst Schreiben, wenn Platz ist — und das Warten zählt nicht in die Messung. Der Leser
                // holt die Zeilen des Rings damit vor jeder Runde auf seinen Kern, wie im Betrieb, wo er
                // zwischen zwei Blöcken längst gelesen hat.
                let wartet_seit = Instant::now();
                while tap
                    .as_ref()
                    .is_some_and(|abgriff| abgriff.ring.slots() < bedarf)
                {
                    assert!(
                        wartet_seit.elapsed() < std::time::Duration::from_secs(10),
                        "der Leser holt nicht auf"
                    );
                    std::hint::spin_loop();
                }
                let t = Instant::now();
                for _ in 0..kopien {
                    write_ear_block(&mut tap, std::hint::black_box(&block), 2);
                }
                dauern.push(t.elapsed().as_nanos() as u64);
            }
            stop.store(true, Ordering::Relaxed);
            std::hint::black_box(leser.join().unwrap());
            // Das Mittel aus den einzelnen Runden, nicht aus der Gesamtzeit: Die enthielte das Warten.
            let summe_ns: u64 = dauern.iter().sum();
            dauern.sort_unstable();
            let angeboten = (runden * kopien * werte / 2) as f64;
            Messung {
                mittel_us: summe_ns as f64 / runden as f64 / 1000.0,
                median_us: dauern[runden / 2] as f64 / 1000.0,
                p999_us: dauern[runden * 999 / 1000] as f64 / 1000.0,
                verworfen_anteil: verworfen.load(Ordering::Relaxed) as f64 / angeboten,
            }
        }
        for werte in [960usize, 1920] {
            let m = miss(werte, 1, 100_000);
            let g = miss(werte, 20, 5_000);
            println!(
                "OHR-KOSTEN werte={werte} mittel_us={:.3} median_us={:.3} p999_us={:.3} verworfen_anteil={:.4} | gegenprobe_20_kopien mittel_us={:.3} median_us={:.3} verworfen_anteil={:.4}",
                m.mittel_us,
                m.median_us,
                m.p999_us,
                m.verworfen_anteil,
                g.mittel_us,
                g.median_us,
                g.verworfen_anteil
            );
            assert!(
                m.verworfen_anteil == 0.0 && g.verworfen_anteil == 0.0,
                "es wurde verworfen ({} und {}) - gemessen ist dann das Verwerfen, nicht das Schreiben",
                m.verworfen_anteil,
                g.verworfen_anteil
            );
            assert!(
                g.mittel_us > m.mittel_us * 5.0,
                "das Messgerät sieht zwanzig Kopien nicht: {} gegen {}",
                g.mittel_us,
                m.mittel_us
            );
        }
    }

    #[test]
    fn rechenzeit_bewertet_auch_den_ersten_und_jeden_gewechselten_block() {
        let mut a = aufbau();
        let mut eintritt = Instant::now();
        let mut vorherige_periode = std::time::Duration::ZERO;
        let mut erwartet = 0;
        for frames in [128usize, 1024, 480, 128, 1024] {
            eintritt += vorherige_periode;
            a.cb.miss_eintritt(eintritt, frames * KANAELE);
            // Vier Millisekunden passen in 480/1024 Frames bei 48 kHz,
            // aber nicht in 128. Die reale Wanduhr spielt keine Rolle.
            a.cb.melde_rechenzeit(std::time::Duration::from_millis(4), frames);
            if frames == 128 {
                erwartet += 1;
            }
            assert_eq!(a.tele.takt.lies().deadline_ueberschreitungen, erwartet);
            vorherige_periode =
                std::time::Duration::from_nanos(frames as u64 * 1_000_000_000 / 48_000);
        }
        let f = a.tele.takt.lies();
        assert_eq!(f.fenster, 5);
        assert_eq!(f.luecken2, 0);
        assert_eq!(a.tele.xruns.load(Ordering::Relaxed), 0);
        a.tele.takt.zuruecksetzen();
        assert_eq!(a.tele.takt.lies().deadline_ueberschreitungen, 0);
    }

    #[test]
    fn monovorschau_laesst_die_masteraufnahme_unveraendert() {
        let mut a = aufbau();
        let (auf_tx, mut auf_rx) = rtrb::RingBuffer::<f32>::new(20_000);
        a.cb.aufnahme = auf_tx;
        a.cb.aufnahme_an.store(true, Ordering::Relaxed);
        let frames = 8_000;
        let pcm: Vec<f32> = (0..frames)
            .flat_map(|n| {
                let x = 0.3 * (n as f32 * 0.1).sin();
                [x, -x]
            })
            .collect();
        let track = Arc::new(TrackPuffer::fuer_test(
            pcm.into_boxed_slice(),
            2,
            48_000,
            frames,
        ));
        a.sender
            .push(AudioBefehl::DeckLade(DeckId::A, track))
            .unwrap();
        a.sender
            .push(AudioBefehl::DeckGainDb(DeckId::A, 0.0))
            .unwrap();
        a.sender.push(AudioBefehl::DeckPlay(DeckId::A)).unwrap();
        a.sender.push(AudioBefehl::MonoVorschau(true)).unwrap();
        let mut aus = vec![0.0; 4_800 * 2];
        a.cb.fuelle(&mut aus);
        let aufgenommen: Vec<f32> = std::iter::from_fn(|| auf_rx.pop().ok()).collect();
        assert_eq!(aufgenommen.len(), aus.len());
        assert!(
            aus[4_000..].iter().all(|x| x.abs() < 1e-6),
            "Mono muss Gegenphase aufheben"
        );
        assert!(
            aufgenommen[4_000..].iter().any(|x| x.abs() > 0.01),
            "Aufnahme behält Stereo"
        );
        assert!(a.tele.mono_vorschau.load(Ordering::Relaxed));
        let stereo = a.tele.stereo.lies().expect("Stereo-Status");
        assert!((stereo.korrelation.expect("Energie") + 1.0).abs() < 1e-6);
    }

    /// Die Nullmutante wird gefahren: Derselbe Lauf an einem Callback mit `mit_stumm(true)` — der Gerätepuffer wird
    /// nach der Faltung genullt, die Aufnahme bleibt Stereo.
    #[test]
    fn monovorschau_liefert_positive_pcm_summe_und_haelt_recording_stereo() {
        fn gerate_pcm(
            track: &GeteilterTrack,
            mono: bool,
            nullmutante: bool,
        ) -> (Vec<f32>, Vec<f32>) {
            let mut a = aufbau_mit(nullmutante);
            let (auf_tx, mut auf_rx) = RingBuffer::<f32>::new(20_000);
            a.cb.aufnahme = auf_tx;
            a.cb.aufnahme_an.store(true, Ordering::SeqCst);
            a.sender
                .push(AudioBefehl::DeckLade(DeckId::A, Arc::clone(track)))
                .unwrap();
            a.sender
                .push(AudioBefehl::DeckGainDb(DeckId::A, 0.0))
                .unwrap();
            a.sender.push(AudioBefehl::DeckPlay(DeckId::A)).unwrap();
            a.sender.push(AudioBefehl::MonoVorschau(mono)).unwrap();
            let mut ausgabe = Vec::with_capacity(4_800 * 2);
            let mut rest = 4_800usize;
            let mut block = 0usize;
            while rest > 0 {
                let frames = [128usize, 480, 37, 512][block % 4].min(rest);
                let mut aus = vec![0.0; frames * 2];
                a.cb.fuelle(&mut aus);
                ausgabe.extend_from_slice(&aus);
                rest -= frames;
                block += 1;
            }
            let aufgenommen: Vec<f32> = std::iter::from_fn(|| auf_rx.pop().ok()).collect();
            assert_eq!(aufgenommen.len(), ausgabe.len());
            assert_eq!(a.cb.aufnahme_verworfen.load(Ordering::Relaxed), 0);
            assert_eq!(a.tele.mono_vorschau.load(Ordering::Relaxed), mono);
            (ausgabe, aufgenommen)
        }
        /// Das Summenorakel: ab der fertigen Rampe trägt jeder Gerätekanal Bit für Bit `(L + R)/2` der Aufnahme.
        /// Zurück: falsche Frames, der erste davon `(Frame, ist, soll)` und ob die Summe irgendwo nicht null ist.
        fn summenorakel(
            mono: &[f32],
            monoaufnahme: &[f32],
        ) -> (usize, Option<(usize, f32, f32)>, bool) {
            let rampe = (f64::from(SR) * 0.005).round() as usize;
            let mut falsch = 0usize;
            let mut erster = None;
            let mut positive_summe = false;
            for (n, (gerat, record)) in mono
                .as_chunks::<2>()
                .0
                .iter()
                .zip(monoaufnahme.as_chunks::<2>().0.iter())
                .enumerate()
                .skip(rampe)
            {
                let erwartet = ((f64::from(record[0]) + f64::from(record[1])) * 0.5) as f32;
                positive_summe |= erwartet.abs() > 0.01;
                if gerat[0].to_bits() != erwartet.to_bits()
                    || gerat[1].to_bits() != erwartet.to_bits()
                {
                    falsch += 1;
                    erster.get_or_insert((n, gerat[0], erwartet));
                }
            }
            (falsch, erster, positive_summe)
        }
        for (name, links, rechts) in [
            ("L-only", 0.5f32, 0.0f32),
            ("R-only", 0.0, 0.5),
            ("Mitte", 0.3, 0.3),
            ("ungleiche Mischung", 0.6, -0.2),
        ] {
            let track = Arc::new(TrackPuffer::fuer_test(
                (0..8_000)
                    .flat_map(|_| [links, rechts])
                    .collect::<Vec<_>>()
                    .into_boxed_slice(),
                2,
                48_000,
                8_000,
            ));
            let (stereo, referenzaufnahme) = gerate_pcm(&track, false, false);
            let (mono, monoaufnahme) = gerate_pcm(&track, true, false);
            assert!(
                referenzaufnahme
                    .iter()
                    .zip(&monoaufnahme)
                    .all(|(a, b)| a.to_bits() == b.to_bits()),
                "{name}: Monitorwahl darf den echten Stereo-Recordring nicht ändern"
            );
            assert!(
                stereo
                    .iter()
                    .zip(&referenzaufnahme)
                    .all(|(a, b)| a.to_bits() == b.to_bits()),
                "{name}: tatsächlicher Stereo-Gerätepfad und Recording müssen hier gleich sein"
            );
            let (falsch, erster, positive_summe) = summenorakel(&mono, &monoaufnahme);
            assert_eq!(
                falsch, 0,
                "{name}: echtes Gerät weicht von (L+R)/2 ab, erster Frame (Frame, ist, soll) {erster:?}"
            );
            // Wirksame Kontrolle: ein nur genullter Monitor könnte diese vier Fälle nicht erfüllen.
            assert!(
                positive_summe,
                "{name}: reine Nullmutante muss am wirklichen Summenorakel scheitern"
            );
            // Und sie scheitert tatsächlich: die Nullmutante am echten Callback (stumm nullt nach der Faltung).
            let (null, nullaufnahme) = gerate_pcm(&track, true, true);
            assert!(
                nullaufnahme
                    .iter()
                    .zip(&monoaufnahme)
                    .all(|(a, b)| a.to_bits() == b.to_bits()),
                "{name}: die Nullmutante darf die Aufnahme nicht ändern (sonst prüfte das Orakel etwas anderes)"
            );
            assert!(
                null.iter().all(|x| *x == 0.0),
                "{name}: die Nullmutante gibt Nullen aus"
            );
            let (null_falsch, null_erster, _) = summenorakel(&null, &nullaufnahme);
            println!(
                "NULLMUTANTE {name}: {null_falsch} von {} Frames falsch, erster (Frame, ist, soll) {null_erster:?}",
                null.len() / 2 - (f64::from(SR) * 0.005).round() as usize
            );
            assert!(
                null_falsch > 0,
                "{name}: die Nullmutante besteht das Summenorakel — die Kontrolle ist blind"
            );
        }
    }

    /// Mit Mono ist das die tatsächliche Monosumme — genau die Messung des Gerätepuffers, beide
    /// Kanäle gleich, ihr Effektivwert die Mitte des Masters davor —, und zwar auch an einer
    /// stummen Engine, deren Gerätepuffer danach genullt ist. Ohne Mono ist er das ungefaltete
    /// Gerätepaar. Kontrolle: Der Stand vor der Faltung (`stereo`) besteht dieselben
    /// Prüfungen nicht; ein Abgriff an falscher Stelle oder ein genullter risse den Test.
    #[test]
    fn mono_abgriff_misst_die_gefaltete_summe_hinter_der_faltung_auch_stumm() {
        use crate::audio::dsp::{StereoMessung, StereoStand};
        fn fahre(stumm: bool, mono: bool, l: f32, r: f32) -> (Vec<f32>, StereoStand, StereoStand) {
            let mut a = aufbau_mit(stumm);
            let pcm: Vec<f32> = (0..8_000)
                .flat_map(|n| {
                    let x = (n as f32 * 0.05).sin();
                    [x * l, x * r]
                })
                .collect();
            let track = Arc::new(TrackPuffer::fuer_test(
                pcm.into_boxed_slice(),
                2,
                48_000,
                8_000,
            ));
            a.sender
                .push(AudioBefehl::DeckLade(DeckId::A, track))
                .unwrap();
            a.sender
                .push(AudioBefehl::DeckGainDb(DeckId::A, 0.0))
                .unwrap();
            a.sender.push(AudioBefehl::DeckPlay(DeckId::A)).unwrap();
            a.sender.push(AudioBefehl::MonoVorschau(mono)).unwrap();
            // Der erste Block trägt die 5-ms-Rampe (240 Frames), gemessen wird der zweite.
            let mut aus = vec![0.0f32; 480 * KANAELE];
            a.cb.fuelle(&mut aus);
            let mut aus = vec![0.0f32; 480 * KANAELE];
            a.cb.fuelle(&mut aus);
            assert_eq!(a.tele.mono_vorschau.load(Ordering::Relaxed), mono);
            let stereo = a.tele.stereo.lies().expect("Stand vor der Faltung");
            let abgriff = a
                .tele
                .mono_abgriff
                .lies()
                .expect("Stand hinter der Faltung");
            (aus, stereo, abgriff)
        }
        fn nachgemessen(aus: &[f32]) -> StereoStand {
            let mut m = StereoMessung::default();
            for f in aus.as_chunks::<2>().0 {
                m.nimm(f[0], f[1]);
            }
            m.stand()
        }
        let nah = |a: f32, b: f32| (a - b).abs() <= 1e-5 * a.abs().max(b.abs()) + 1e-7;
        for (name, l, r) in [
            ("L-only", 0.5f32, 0.0f32),
            ("R-only", 0.0, 0.5),
            ("Mitte", 0.3, 0.3),
            ("Gegenphase", 0.4, -0.4),
            ("ungleiche Mischung", 0.6, -0.2),
        ] {
            // Mono an, hörbar: Der Abgriff ist die Messung des Gerätepuffers.
            let (aus, stereo, abgriff) = fahre(false, true, l, r);
            assert_eq!(abgriff.frames, 480, "{name}: ganzer Block");
            assert_eq!(
                abgriff,
                nachgemessen(&aus),
                "{name}: Abgriff = Gerätepuffer"
            );
            assert!(
                abgriff.kanaele_gleich,
                "{name}: Monosumme auf beiden Kanälen"
            );
            assert!(
                nah(abgriff.rms_links, stereo.mitte_rms)
                    && nah(abgriff.rms_rechts, stereo.mitte_rms),
                "{name}: Effektivwert der Summe {} gegen Mitte davor {}",
                abgriff.rms_links,
                stereo.mitte_rms
            );
            if name == "Gegenphase" {
                assert_eq!(
                    (abgriff.spitze_links, abgriff.spitze_rechts),
                    (0.0, 0.0),
                    "Gegenphase löscht sich in der Summe aus"
                );
                // Kontrolle der Lage: Vor der Faltung ist dieselbe Prüfung rot.
                assert!(stereo.spitze_links > 0.1 && stereo.korrelation.is_some_and(|k| k < -0.99));
            } else {
                // Kontrolle gegen die Nullmutante: eine echte, positive Summe.
                assert!(abgriff.rms_links > 0.01, "{name}: Summe nicht null");
            }
            if l != r {
                // Kontrolle der Lage: Vor der Faltung sind die Kanäle nicht gleich.
                assert!(!stereo.kanaele_gleich, "{name}: Stand davor ist nicht mono");
            }

            // Mono an, stumm: Der Gerätepuffer ist null, der Abgriff meldet dieselbe Summe.
            let (stumm_aus, _, stumm_abgriff) = fahre(true, true, l, r);
            assert!(
                stumm_aus.iter().all(|x| x.to_bits() == 0),
                "{name}: stumm nullt"
            );
            assert_eq!(
                stumm_abgriff, abgriff,
                "{name}: stumm misst vor der Nullung"
            );

            // Mono aus: das ungefaltete Gerätepaar, Seite und Korrelation wie vor der Faltung.
            let (aus, stereo, abgriff) = fahre(false, false, l, r);
            assert_eq!(
                abgriff,
                nachgemessen(&aus),
                "{name}: Abgriff = Gerätepuffer (Stereo)"
            );
            assert_eq!(
                abgriff.kanaele_gleich,
                l == r,
                "{name}: ohne Mono keine Faltung"
            );
            assert!(
                nah(abgriff.spitze_links, stereo.spitze_links)
                    && nah(abgriff.spitze_rechts, stereo.spitze_rechts)
                    && nah(abgriff.seite_rms, stereo.seite_rms),
                "{name}: ohne Mono gleich dem Stand davor: {abgriff:?} gegen {stereo:?}"
            );
        }
    }

    /// Ein Gerät mit einem Kanal hat kein Paar — der Abgriff bleibt leer statt zu raten, und
    /// null Kanäle lösen keinen Panic aus.
    #[test]
    fn mono_abgriff_ohne_geraetepaar_bleibt_leer() {
        let mut a = aufbau();
        a.cb.kanaele = 1;
        let mut aus = vec![0.25f32; 480];
        a.cb.miss_mono_abgriff(&aus);
        assert_eq!(a.cb.mono_abgriff.stand().frames, 0);
        a.cb.kanaele = 0;
        a.cb.miss_mono_abgriff(&aus);
        assert_eq!(a.cb.mono_abgriff.stand().frames, 0);
        a.cb.kanaele = 2;
        aus.truncate(5); // ein halber Frame am Ende wird nicht gelesen
        a.cb.miss_mono_abgriff(&aus);
        assert_eq!(a.cb.mono_abgriff.stand().frames, 2);
    }

    /// Der Abgriff im Callback ruft den Allokator nicht (Messung über den Haufenzähler, mit
    /// Kontrolle des Messgeräts wie in `dsp::stereo`).
    #[test]
    fn mono_abgriff_bleibt_ohne_haufenaufruf() {
        use crate::haufenzaehler::{freigegeben, gezaehlt, nullen, rufe};
        let mut a = aufbau();
        let aus: Vec<f32> = (0..960).map(|n| (n as f32 * 0.01).sin()).collect();
        nullen();
        a.cb.miss_mono_abgriff(std::hint::black_box(&aus));
        a.tele.mono_abgriff.setze(a.cb.mono_abgriff.stand());
        let heap = (gezaehlt(), rufe(), freigegeben());
        assert_eq!(heap, (0, 0, 0));
        assert_eq!(a.tele.mono_abgriff.lies().map(|s| s.frames), Some(480));
        nullen();
        let probe = std::hint::black_box(vec![1u8; 64]);
        drop(probe);
        assert!(gezaehlt() >= 64 && rufe() > 0 && freigegeben() >= 64);
    }

    #[test]
    fn kurzer_track_latcht_die_warnung_vor_eof_und_neue_quelle_hat_eigene_identitaet() {
        use super::super::deck_rest::RestGrund;
        let mut a = aufbau();
        a.cb = a.cb.mit_regler_profil(7, 48_000);
        a.sender
            .push(AudioBefehl::DeckLade(DeckId::A, track(128)))
            .unwrap();
        a.sender.push(AudioBefehl::DeckPlay(DeckId::A)).unwrap();
        a.cb.fuelle(&mut [0.0; 256 * KANAELE]);
        let erster = a.tele.decks[0].rest_messung.lies().unwrap();
        assert_eq!(erster.punkt.ungueltig_grund, Some(RestGrund::Ende));
        assert_eq!(erster.warn_folge, 1);
        let warnung = erster.letzte_warnung.unwrap();
        assert_eq!(warnung.rest_ausgabe_frames, Some(128));
        assert_eq!(warnung.stream_generation, 7);
        assert_eq!(warnung.block_folge, erster.punkt.block_folge);
        a.sender
            .push(AudioBefehl::DeckLade(DeckId::A, track(128)))
            .unwrap();
        a.sender.push(AudioBefehl::DeckPlay(DeckId::A)).unwrap();
        a.cb.fuelle(&mut [0.0; 256 * KANAELE]);
        let zweiter = a.tele.decks[0].rest_messung.lies().unwrap();
        assert_eq!(zweiter.warn_folge, 2);
        assert_ne!(
            zweiter.letzte_warnung.unwrap().quellen_epoche,
            warnung.quellen_epoche
        );
        assert!(zweiter.punkt.block_folge > erster.punkt.block_folge);
        // Neuaufbau darf dieselbe lokale Quellenepoche haben, aber niemals dieselbe Streamidentität.
        let mut neu = aufbau();
        neu.cb = neu.cb.mit_regler_profil(8, 48_000);
        neu.sender
            .push(AudioBefehl::DeckLade(DeckId::A, track(128)))
            .unwrap();
        neu.sender.push(AudioBefehl::DeckPlay(DeckId::A)).unwrap();
        neu.cb.fuelle(&mut [0.0; 256 * KANAELE]);
        let neu = neu.tele.decks[0].rest_messung.lies().unwrap();
        assert_eq!(neu.warn_folge, 1);
        assert_ne!(neu.punkt.stream_generation, erster.punkt.stream_generation);
    }

    #[test]
    fn verdeckter_track_unter_decksequenzer_erzeugt_keine_trackendwarnung() {
        use super::super::deck_rest::RestGrund;
        let mut a = aufbau();
        a.cb = a.cb.mit_regler_profil(7, 48_000);
        a.sender
            .push(AudioBefehl::DeckLade(DeckId::A, track(4093)))
            .unwrap();
        a.sender.push(AudioBefehl::DeckPlay(DeckId::A)).unwrap();
        a.sender
            .push(AudioBefehl::SeqDeckSetzen(
                DeckId::A,
                Some(Box::new(crate::audio::Sequenzer::neu(SR))),
            ))
            .unwrap();
        a.cb.fuelle(&mut [0.0; 128 * KANAELE]);
        let m = a.tele.decks[0].rest_messung.lies().unwrap();
        assert_eq!(m.warn_folge, 0);
        assert_eq!(m.punkt.ungueltig_grund, Some(RestGrund::DeckInhalt));
        assert!(
            a.cb.mixer.deck(DeckId::A).position() > 0,
            "der versteckte Trackkopf läuft tatsächlich"
        );
    }

    #[test]
    fn sechzehn_decks_publizieren_konsistent_ohne_haufenzugriff() {
        let mut a = aufbau();
        a.cb = a.cb.mit_regler_profil(7, 48_000);
        let _ = a.cb.mixer.befehl(AudioBefehl::KanaeleSetzen(16));
        let quelle = track(4093);
        for d in DeckId::alle() {
            let _ =
                a.cb.mixer
                    .befehl(AudioBefehl::DeckLade(d, Arc::clone(&quelle)));
            let _ = a.cb.mixer.befehl(AudioBefehl::DeckPlay(d));
        }
        let mut pcm = [0.0; 128 * KANAELE];
        a.cb.fuelle(&mut pcm);
        crate::haufenzaehler::nullen();
        for _ in 0..4 {
            a.cb.fuelle(&mut pcm);
        }
        let haufen = (
            crate::haufenzaehler::rufe(),
            crate::haufenzaehler::freigegeben(),
        );
        assert_eq!(haufen, (0, 0));
        for d in DeckId::alle() {
            let m = a.tele.decks[d.index()].rest_messung.lies().unwrap();
            assert!(m.punkt.gueltig());
            assert_eq!(m.punkt.block_folge, 5);
            assert_eq!(m.warn_folge, 1);
            assert!(m.letzte_warnung.is_some());
        }
    }

    #[test]
    fn herzschlag_zaehlt_hoch() {
        let mut a = aufbau();
        let mut puffer = vec![0.0f32; 256 * KANAELE];
        assert_eq!(a.tele.herzschlag.load(Ordering::Relaxed), 0);
        a.cb.fuelle(&mut puffer);
        a.cb.fuelle(&mut puffer);
        assert_eq!(a.tele.herzschlag.load(Ordering::Relaxed), 2);
    }

    /// Der Callback schreibt die angelegten Faktoren jedes Decks; vor dem ersten Block steht dort nichts (`None`), nie
    /// eine erfundene 0.
    #[test]
    fn callback_meldet_die_angelegten_kanalfaktoren() {
        let mut a = aufbau();
        let mut puffer = vec![0.0f32; 256 * KANAELE];
        assert!(
            a.tele.decks[0].kanal_wirksam().is_none(),
            "vor dem ersten Block keine Behauptung"
        );
        a.cb.fuelle(&mut puffer);
        for d in DeckId::alle() {
            let (fader, xfade, send) = a.tele.decks[d.index()]
                .kanal_wirksam()
                .expect("nach einem Block gemeldet");
            let (f, x, s) = a.cb.mixer.kanal_wirksam(d).unwrap();
            assert_eq!(
                (fader.to_bits(), xfade.to_bits(), send.to_bits()),
                (f.to_bits(), x.to_bits(), s.to_bits()),
                "Deck {d:?}: Telemetrie gleich dem Glaetter"
            );
        }
    }

    #[test]
    fn deck_sequenzer_callback_meldet_getrennte_bestaetigte_laufzustaende() {
        use crate::commands::{SeqBefehl, Seqadresse};
        let mut a = aufbau();
        a.sender.push(AudioBefehl::KanaeleSetzen(4)).unwrap();
        for (index, bpm) in [(2, 111.0), (3, 137.0)] {
            let deck = DeckId::neu(index).unwrap();
            a.sender
                .push(AudioBefehl::SeqDeckSetzen(
                    deck,
                    Some(Box::new(crate::audio::Sequenzer::neu(SR))),
                ))
                .unwrap();
            a.sender
                .push(SeqBefehl::Bpm(bpm).an(Seqadresse::Deck(deck)))
                .unwrap();
            a.sender
                .push(SeqBefehl::Start.an(Seqadresse::Deck(deck)))
                .unwrap();
        }
        let mut puffer = [0.0f32; 960];
        a.cb.fuelle(&mut puffer);
        for (index, bpm) in [(2, 111.0f32), (3, 137.0)] {
            let seq = &a.tele.decks[index].sequenzer;
            assert!(seq.vorhanden.load(Ordering::Acquire));
            assert!(seq.laeuft.load(Ordering::Relaxed));
            assert_eq!(f32::from_bits(seq.bpm_bits.load(Ordering::Relaxed)), bpm);
        }
        assert!(!a.tele.seq_laeuft.load(Ordering::Relaxed));
        a.sender
            .push(AudioBefehl::SeqDeckSetzen(DeckId::neu(2).unwrap(), None))
            .unwrap();
        a.cb.fuelle(&mut puffer);
        assert!(!a.tele.decks[2].sequenzer.vorhanden.load(Ordering::Acquire));
        assert!(a.tele.decks[3].sequenzer.laeuft.load(Ordering::Relaxed));
    }

    #[test]
    fn testton_befehl_kommt_an() {
        let mut a = aufbau();
        let mut puffer = vec![0.0f32; 4096 * KANAELE];
        a.sender.push(AudioBefehl::TestTon(true)).unwrap();
        a.sender.push(AudioBefehl::TestGainDb(0.0)).unwrap();
        a.cb.fuelle(&mut puffer);
        assert!(a.tele.ton_an.load(Ordering::Relaxed));
        let spitze = puffer.iter().fold(0.0f32, |x, s| x.max(s.abs()));
        assert!(spitze > 0.0, "nach TestTon(true) muss Signal entstehen");
    }

    #[test]
    fn deck_spielt_und_meldet_position() {
        let mut a = aufbau();
        let mut puffer = vec![0.0f32; 1000 * KANAELE];
        a.sender
            .push(AudioBefehl::DeckLade(DeckId::A, track(48_000)))
            .unwrap();
        a.sender
            .push(AudioBefehl::DeckGainDb(DeckId::A, 0.0))
            .unwrap();
        a.sender.push(AudioBefehl::DeckPlay(DeckId::A)).unwrap();
        a.cb.fuelle(&mut puffer);
        assert!(
            a.tele.decks[DeckId::A.index()]
                .hat_track
                .load(Ordering::Relaxed)
        );
        assert!(
            a.tele.decks[DeckId::A.index()]
                .laeuft
                .load(Ordering::Relaxed)
        );
        assert_eq!(
            a.tele.decks[DeckId::A.index()]
                .position
                .load(Ordering::Relaxed),
            1000
        );
        assert_eq!(
            a.tele.decks[DeckId::A.index()]
                .frames
                .load(Ordering::Relaxed),
            48_000
        );
    }

    /// Im Betrieb ist der Stand null; der Test legt einen falschen Wert vor und sieht, dass der Block ihn
    /// überschreibt (der Zähler selbst, wenn der Deckel greift, steht in `deck::player::tests`).
    #[test]
    fn der_callback_meldet_den_key_lock_deckel_je_block() {
        let mut a = aufbau();
        let mut puffer = vec![0.0f32; 1000 * KANAELE];
        let deck = &a.tele.decks[DeckId::A.index()];
        deck.keylock_deckel.store(99, Ordering::Relaxed);
        a.sender
            .push(AudioBefehl::DeckLade(DeckId::A, track(48_000)))
            .unwrap();
        a.sender
            .push(AudioBefehl::DeckKeylock(DeckId::A, true))
            .unwrap();
        a.sender.push(AudioBefehl::DeckPlay(DeckId::A)).unwrap();
        a.cb.fuelle(&mut puffer);
        assert!(deck.laeuft.load(Ordering::Relaxed), "das Deck läuft");
        assert_eq!(
            deck.keylock_deckel.load(Ordering::Relaxed),
            0,
            "der Block überschreibt den Wert mit dem Stand des Decks (im Betrieb null)"
        );
    }

    #[test]
    fn verdraengter_track_geht_auf_den_muell_statt_zu_sterben() {
        let mut a = aufbau();
        let mut puffer = vec![0.0f32; 64 * KANAELE];
        a.sender
            .push(AudioBefehl::DeckLade(DeckId::A, track(100)))
            .unwrap();
        a.cb.fuelle(&mut puffer);
        assert!(
            a.muell_rx.pop().is_err(),
            "beim ersten Laden nichts zu entsorgen"
        );

        a.sender
            .push(AudioBefehl::DeckLade(DeckId::A, track(200)))
            .unwrap();
        a.cb.fuelle(&mut puffer);
        assert!(
            a.muell_rx.pop().is_ok(),
            "der alte Track muss auf dem Müllkanal landen"
        );
    }

    /// Der Zwilling zu `ladebefehl_wartet_wenn_die_entsorgung_voll_ist`, und
    /// er hat denselben Zweck: Lieber wartet der Befehl, als dass im Callback
    /// neunzehn Haufenbloecke sterben - darunter bis zu 256 kB
    /// Verzoegerungsleitungen.
    ///
    /// Grenze dieses Tests: Solange der Muellkanal voll ist, laesst das Gate keinen
    /// verdraengenden Befehl durch - also kann der Parkplatz gar nicht erst belegt
    /// werden.
    #[test]
    fn der_spurspeicher_wartet_wenn_die_entsorgung_voll_ist() {
        let mut a = aufbau();
        let mut puffer = vec![0.0f32; 64 * KANAELE];

        // Den Muellkanal randvoll machen - mit Track-Abfaellen, damit der Zustand derselbe
        // ist wie im Betrieb.
        for _ in 0..=MUELL_KAPAZITAET {
            a.sender
                .push(AudioBefehl::DeckLade(DeckId::A, track(100)))
                .unwrap();
            a.cb.fuelle(&mut puffer);
        }
        assert_eq!(
            a.muell_rx.slots(),
            MUELL_KAPAZITAET,
            "Muellkanal muss voll sein"
        );

        // Die Vorgabe, gegen die gemessen wird.
        let vorher = a.tele.seq_stimmen.load(Ordering::Relaxed);
        assert!(vorher > 0, "die Telemetrie meldet ueberhaupt eine Zahl");

        // Jetzt der Tausch auf zwoelf Spuren. Er darf nicht verarbeitet
        // werden, solange der alte Kasten nirgends hinkann.
        a.sender
            .push(
                crate::commands::SeqBefehl::Spurspeicher(
                    Box::new(crate::audio::Spurspeicher::roh(12)),
                    12,
                )
                .an(crate::commands::Seqadresse::Global),
            )
            .unwrap();
        a.cb.fuelle(&mut puffer);
        let nachher = a.tele.seq_stimmen.load(Ordering::Relaxed);
        // Zurueckgestellt oder auf dem Parkplatz gelandet - beides ist
        // erlaubt, ein Drop waere es nicht. Dieselbe Zusicherung wie beim
        // Zwilling, und aus demselben Grund (siehe Docstring).
        assert!(
            nachher == vorher || nachher == 12,
            "unerwarteter Zustand: vorher {vorher}, nachher {nachher}"
        );

        // Muell abtragen, danach muss der wartende Befehl durchgehen.
        while a.muell_rx.pop().is_ok() {}
        for _ in 0..4 {
            a.cb.fuelle(&mut puffer);
        }
        assert_eq!(
            a.tele.seq_stimmen.load(Ordering::Relaxed),
            12,
            "nach dem Abtragen muss der Tausch durchgehen"
        );
    }

    #[test]
    fn ladebefehl_wartet_wenn_die_entsorgung_voll_ist() {
        // Das ist die Zusicherung, die den Regelbruch verhindert: lieber
        // wartet der Befehl, als dass im Callback ein Arc stirbt.
        let mut a = aufbau();
        let mut puffer = vec![0.0f32; 64 * KANAELE];

        // Ersten Track laden, dann den Müllkanal vollmachen.
        a.sender
            .push(AudioBefehl::DeckLade(DeckId::A, track(100)))
            .unwrap();
        a.cb.fuelle(&mut puffer);
        for _ in 0..MUELL_KAPAZITAET {
            a.sender
                .push(AudioBefehl::DeckLade(DeckId::A, track(100)))
                .unwrap();
            a.cb.fuelle(&mut puffer);
        }
        assert_eq!(
            a.muell_rx.slots(),
            MUELL_KAPAZITAET,
            "Müllkanal muss voll sein"
        );

        // Jetzt ist auch der Parkplatz belegt oder der Kanal voll: der nächste
        // Ladebefehl darf nicht verarbeitet werden.
        let vorher = a.tele.decks[DeckId::A.index()]
            .frames
            .load(Ordering::Relaxed);
        a.sender
            .push(AudioBefehl::DeckLade(DeckId::A, track(777)))
            .unwrap();
        a.cb.fuelle(&mut puffer);
        let nachher = a.tele.decks[DeckId::A.index()]
            .frames
            .load(Ordering::Relaxed);

        assert!(
            nachher == vorher || nachher == 777,
            "unerwarteter Zustand: vorher {vorher}, nachher {nachher}"
        );

        // Müll abtragen, danach muss der wartende Befehl durchgehen.
        while a.muell_rx.pop().is_ok() {}
        a.cb.fuelle(&mut puffer);
        a.cb.fuelle(&mut puffer);
        assert_eq!(
            a.tele.decks[DeckId::A.index()]
                .frames
                .load(Ordering::Relaxed),
            777,
            "nach dem Leeren muss der wartende Ladebefehl greifen"
        );
    }

    /// Der Müllkanal ist voll, der erste weitere Ladebefehl geht noch auf den Parkplatz, der zweite findet beide
    /// belegt und bleibt liegen. Der Kontrollfall steht am Ende: Wird der Müll abgetragen, geht der Ladebefehl
    /// durch und der Play dahinter wirkt — ohne ihn bewiese das Warten auch einen Befehl, der nie ankäme.
    #[test]
    fn eine_blockierte_entsorgung_haelt_den_kopf_der_schlange_an_und_wird_gezaehlt() {
        let mut a = aufbau();
        let mut puffer = vec![0.0f32; 64 * KANAELE];
        a.sender
            .push(AudioBefehl::DeckLade(DeckId::A, track(100)))
            .unwrap();
        a.cb.fuelle(&mut puffer);
        for _ in 0..MUELL_KAPAZITAET {
            a.sender
                .push(AudioBefehl::DeckLade(DeckId::A, track(100)))
                .unwrap();
            a.cb.fuelle(&mut puffer);
        }
        assert_eq!(
            a.muell_rx.slots(),
            MUELL_KAPAZITAET,
            "Müllkanal muss voll sein"
        );
        assert!(
            ENTSORGUNG.muell_belegt_max.load(Ordering::Relaxed) >= MUELL_KAPAZITAET as u32,
            "der Rückkanal meldet seine volle Belegung"
        );

        let gebremst_vorher = ENTSORGUNG.gebremst.load(Ordering::Relaxed);
        // Der erste geht auf den Parkplatz, der zweite bleibt liegen — und der Play dahinter mit ihm.
        a.sender
            .push(AudioBefehl::DeckLade(DeckId::A, track(777)))
            .unwrap();
        a.sender
            .push(AudioBefehl::DeckLade(DeckId::A, track(888)))
            .unwrap();
        a.sender.push(AudioBefehl::DeckPlay(DeckId::A)).unwrap();
        a.cb.fuelle(&mut puffer);
        assert!(
            ENTSORGUNG.gebremst.load(Ordering::Relaxed) > gebremst_vorher,
            "die Blockade am Kopf der Schlange ist gezählt"
        );
        assert!(
            !a.tele.decks[DeckId::A.index()]
                .laeuft
                .load(Ordering::Relaxed),
            "der Play hinter dem blockierten Ladebefehl wartet mit ihm"
        );

        // Kontrollfall: Der Müll wird abgetragen, danach geht alles durch.
        while a.muell_rx.pop().is_ok() {}
        for _ in 0..3 {
            a.cb.fuelle(&mut puffer);
        }
        assert!(
            a.tele.decks[DeckId::A.index()]
                .laeuft
                .load(Ordering::Relaxed),
            "nach dem Abtragen geht der Ladebefehl durch, und der Play wirkt"
        );
        assert_eq!(
            a.tele.decks[DeckId::A.index()]
                .frames
                .load(Ordering::Relaxed),
            888
        );
    }

    #[test]
    fn befehlssturm_wird_gedeckelt() {
        let mut a = aufbau();
        let mut puffer = vec![0.0f32; 64 * KANAELE];
        for i in 0..64 {
            a.sender
                .push(AudioBefehl::TestFrequenz(100.0 + i as f32))
                .unwrap();
        }
        a.cb.fuelle(&mut puffer);
        assert_eq!(
            a.sender.slots(),
            MAX_BEFEHLE_PRO_BLOCK,
            "es müssen genau {MAX_BEFEHLE_PRO_BLOCK} Befehle verarbeitet worden sein"
        );
    }

    /// Wie [`aufbau`], aber mit einem Befehlsring der gewünschten Größe (Stau von mehr als 64 Befehlen).
    fn aufbau_ring(kapazitaet: usize) -> Aufbau {
        let (sender, empfaenger) = RingBuffer::<AudioBefehl>::new(kapazitaet);
        let (muell_tx, muell_rx) = RingBuffer::<Abfall>::new(MUELL_KAPAZITAET);
        let (_mithoer_tx, mithoer_rx) = RingBuffer::<Mithoerring>::new(2);
        let tele = Arc::new(Telemetrie::default());
        let (auf_tx, _auf_rx) = rtrb::RingBuffer::<f32>::new(1024);
        let cb = AudioCallback::neu(
            SR,
            KANAELE,
            empfaenger,
            muell_tx,
            mithoer_rx,
            Arc::clone(&tele),
            None,
            Aufnahmeabgriff {
                puffer: auf_tx,
                an: Arc::new(AtomicBool::new(false)),
                grenze: Arc::new(AufnahmeGrenze::default()),
                verworfen: Arc::new(AtomicU64::new(0)),
            },
        );
        Aufbau {
            sender,
            muell_rx,
            cb,
            tele,
        }
    }

    /// Ein Klangladen legt rund 2000 Befehle in den Ring, und mit 32 je Block wartet alles dahinter. Mit
    /// Stauabbau holt ein Block, dessen Budget reicht, den ganzen Stau ab; die harte Decke
    /// ([`MAX_BEFEHLE_STAUABBAU`]) gilt auch dann. Kontrolle: Derselbe Aufbau ohne Stauabbau holt genau 32.
    #[test]
    fn stauabbau_holt_den_stau_in_einem_block_und_ohne_ihn_genau_32() {
        const KAP: usize = 4096;
        for (an, gesendet, erwartet) in [
            (true, 2000, 2000),
            (true, 3000, MAX_BEFEHLE_STAUABBAU),
            (false, 2000, MAX_BEFEHLE_PRO_BLOCK),
        ] {
            let mut a = aufbau_ring(KAP);
            a.cb = a.cb.mit_stauabbau(an);
            for i in 0..gesendet {
                a.sender
                    .push(AudioBefehl::TestFrequenz(100.0 + (i % 50) as f32))
                    .unwrap();
            }
            let mut puffer = vec![0.0f32; 48_000 * KANAELE];
            a.cb.fuelle(&mut puffer);
            let abgeholt = a.sender.slots() - (KAP - gesendet);
            assert_eq!(
                abgeholt, erwartet,
                "Stauabbau {an}: {gesendet} gesendet, {abgeholt} in einem Block abgeholt"
            );
        }
    }

    /// Ohne Stau ändert der Stauabbau nichts — derselbe Block, dieselben Samples.
    #[test]
    fn stauabbau_ohne_stau_ist_bitgleich() {
        let mut mit = aufbau_ring(256);
        mit.cb = mit.cb.mit_stauabbau(true);
        let mut ohne = aufbau_ring(256);
        for a in [&mut mit, &mut ohne] {
            a.sender.push(AudioBefehl::TestFrequenz(330.0)).unwrap();
            a.sender.push(AudioBefehl::TestGainDb(-12.0)).unwrap();
        }
        let mut x = vec![0.0f32; 480 * KANAELE];
        let mut y = vec![0.0f32; 480 * KANAELE];
        for _ in 0..4 {
            mit.cb.fuelle(&mut x);
            ohne.cb.fuelle(&mut y);
            assert_eq!(
                x.iter().map(|v| v.to_bits()).collect::<Vec<_>>(),
                y.iter().map(|v| v.to_bits()).collect::<Vec<_>>()
            );
        }
    }

    /// Ein Befehl mit Reglerbeleg hinter einem Stau wartet auf den nächsten Block — seine Marke braucht einen
    /// der 32 Plätze der Blocktafel. Ohne diese Wache würde er im Stauabbau angewendet, die Marke fiele aus
    /// der Tafel, und der Beleg bliebe für immer „offen“ (das prüft die letzte Zusicherung).
    #[test]
    fn stauabbau_laesst_reglerbeleg_fuer_den_naechsten_block() {
        use super::super::reglermessung::ReglerEnde;
        let Aufbau { sender, cb, .. } = aufbau_ring(1024);
        let kern = super::super::sendespeicher::Sendekern::neu(sender, true);
        let transport = kern.transport_empfaenger().unwrap();
        let mut cb = cb
            .mit_transport(transport)
            .mit_regler_profil(7, 48_000)
            .mit_stauabbau(true);
        assert!(kern.reglermessung_beginnen(7));
        for n in 1..=40u64 {
            assert_eq!(
                kern.sende(AudioBefehl::TestFrequenz(200.0 + n as f32), n),
                Some(true)
            );
        }
        // Der absolute Wert geht bei Stau in den Sendespeicher; das nächste Ereignis leert ihn als Barriere in den
        // Ring — hinter die vierzig.
        let (ok, q) = kern
            .sende_mit_beleg(AudioBefehl::DeckGainDb(DeckId::A, -30.0), 41)
            .unwrap();
        assert!(ok && q.is_some());
        assert_eq!(kern.sende(AudioBefehl::TestFrequenz(999.0), 42), Some(true));
        let mut block = vec![0.0f32; 48_000 * KANAELE];
        cb.fuelle(&mut block);
        assert_eq!(kern.regler.lies().zeilen[0].ende, ReglerEnde::Offen);
        cb.fuelle(&mut block);
        assert_eq!(
            kern.regler.lies().zeilen[0].ende,
            ReglerEnde::Angewendet,
            "der Reglerbeleg hinter dem Stau ist im nächsten Block angewendet"
        );
    }

    #[test]
    fn last_wird_gemessen_und_ist_plausibel() {
        let mut a = aufbau();
        let mut puffer = vec![0.0f32; 512 * KANAELE];
        a.cb.fuelle(&mut puffer);
        let last = a.tele.last();
        assert!(last.is_finite() && last >= 0.0, "unplausible Last: {last}");
        assert!(
            last < 1.0,
            "Rendern dauerte länger als das Zeitbudget: {last}"
        );
    }

    #[test]
    fn leerer_puffer_stuerzt_nicht_ab() {
        let mut a = aufbau();
        let mut puffer: Vec<f32> = Vec::new();
        a.cb.fuelle(&mut puffer);
    }

    /// Der Stummschalter: Das Gerät bekommt Nullen, die Messung sieht weiterhin das
    /// echte Signal.
    ///
    /// Die Kontrolle steht im selben Test.
    ///
    /// Vier Blockgrössen, nicht eine.
    #[test]
    fn stumm_nullt_die_ausgabe_und_laesst_die_messung_stehen() {
        for frames in [128usize, 480, 1024, 4096] {
            let mut laut = aufbau_mit(false);
            let mut puffer = vec![0.0f32; frames * KANAELE];
            laut.sender.push(AudioBefehl::TestTon(true)).unwrap();
            laut.sender.push(AudioBefehl::TestGainDb(0.0)).unwrap();
            laut.cb.fuelle(&mut puffer);
            let spitze_laut = puffer.iter().fold(0.0f32, |x, s| x.max(s.abs()));
            assert!(
                spitze_laut > 0.0,
                "Kontrolle bei {frames} Frames: ohne Schalter muss Signal im Puffer stehen"
            );

            let mut a = aufbau_mit(true);
            let mut puffer = vec![0.0f32; frames * KANAELE];
            a.sender.push(AudioBefehl::TestTon(true)).unwrap();
            a.sender.push(AudioBefehl::TestGainDb(0.0)).unwrap();
            a.cb.fuelle(&mut puffer);

            assert!(
                puffer.iter().all(|&s| s == 0.0),
                "stumm heisst: jedes Sample im Gerätepuffer exakt 0,0 ({frames} Frames)"
            );

            assert!(
                a.tele.ton_an.load(Ordering::Relaxed),
                "der Testton muss laufen ({frames} Frames)"
            );
            let spitze = a.tele.master_spitze();
            let db = 20.0 * spitze.max(1e-12).log10();
            assert!(
                db > -60.0,
                "Metering muss das echte Signal sehen, gemessen {db} dB bei {frames} Frames"
            );
        }
    }

    /// Der Stummschalter ändert die Ruhe-Abkürzung nicht.
    ///
    /// Die beiden wissen nichts voneinander, und das soll so bleiben:
    /// `stumm` sitzt im Callback und nullt den fertigen Block; `alles_ruht`
    /// sitzt im `Mixer` und entscheidet, ob überhaupt gerechnet wird. Wäre
    /// der Schalter in die Abkürzung geraten, klänge eine stumm gestartete
    /// Engine nach dem Umschalten kurz falsch — genau der Sprung, vor dem
    /// der Kopfkommentar von `alles_ruht` warnt.
    #[test]
    fn stumm_aendert_die_ruhe_abkuerzung_nicht() {
        // Ohne Quelle ruht der Mixer — stumm wie laut. `rendere` steigt aus,
        // bevor ein einziges `naechstes()` läuft, und die Anzeigen bleiben
        // auf null.
        for stumm in [false, true] {
            let mut a = aufbau_mit(stumm);
            let mut puffer = vec![0.0f32; 480 * KANAELE];
            a.cb.fuelle(&mut puffer);
            assert_eq!(
                a.tele.master_spitze(),
                0.0,
                "ohne Quelle muss die Anzeige auf null stehen (stumm = {stumm})"
            );
            assert!(
                puffer.iter().all(|&s| s == 0.0),
                "ohne Quelle muss der Puffer still sein (stumm = {stumm})"
            );
        }

        // Mit laufender Quelle ruht sie nicht — auch stumm nicht. Genau das
        // ist der Punkt des Schalters: Gerechnet und gemessen wird weiter,
        // genullt wird allein der Gerätepuffer.
        for stumm in [false, true] {
            let mut a = aufbau_mit(stumm);
            let mut puffer = vec![0.0f32; 480 * KANAELE];
            a.sender.push(AudioBefehl::TestTon(true)).unwrap();
            a.sender.push(AudioBefehl::TestGainDb(0.0)).unwrap();
            a.cb.fuelle(&mut puffer);
            assert!(
                a.tele.master_spitze() > 0.0,
                "mit laufender Quelle darf die Abkürzung nicht greifen \
                 (stumm = {stumm}, gemessen {})",
                a.tele.master_spitze()
            );
        }
    }
    // ── Die zwei zweiten Ausgaenge

    /// 480 Frames sind 10 ms bei 48 kHz.
    const BLOCK: usize = 480;

    /// Ein Callback mit so vielen Kanaelen wie gewuenscht.
    ///
    /// Neben [`aufbau_mit`], weil der dort die Kanalzahl festnagelt — hier
    /// geht es gerade um sie.
    fn baue_mit_telemetrie(
        kanaele: usize,
    ) -> (AudioCallback, Producer<AudioBefehl>, Arc<Telemetrie>) {
        let (sender, empfaenger) = RingBuffer::<AudioBefehl>::new(64);
        let (muell_tx, _muell_rx) = RingBuffer::<Abfall>::new(MUELL_KAPAZITAET);
        let (_mithoer_tx, mithoer_rx) = RingBuffer::<Mithoerring>::new(2);
        let (auf_tx, _auf_rx) = RingBuffer::<f32>::new(1024);
        let telemetrie = Arc::new(Telemetrie::default());
        let cb = AudioCallback::neu(
            SR,
            kanaele,
            empfaenger,
            muell_tx,
            mithoer_rx,
            Arc::clone(&telemetrie),
            None,
            Aufnahmeabgriff {
                puffer: auf_tx,
                an: Arc::new(AtomicBool::new(false)),
                grenze: Arc::new(AufnahmeGrenze::default()),
                verworfen: Arc::new(AtomicU64::new(0)),
            },
        );
        (cb, sender, telemetrie)
    }

    #[test]
    fn profilgrenzen_zaehlen_frames_und_beginnen_pro_stream_neu() {
        let (mut cb, _sender, tele) = baue_mit_telemetrie(6);
        assert_eq!(tele.puffer_min_frames.load(Ordering::Relaxed), 0);
        assert_eq!(tele.puffer_max_frames.load(Ordering::Relaxed), 0);
        for frames in [480usize, 128, 1024, 257] {
            cb.fuelle(&mut vec![0.0; frames * 6]);
        }
        assert_eq!(tele.puffer_frames.load(Ordering::Relaxed), 257);
        assert_eq!(tele.puffer_min_frames.load(Ordering::Relaxed), 128);
        assert_eq!(tele.puffer_max_frames.load(Ordering::Relaxed), 1024);
        let (mut neu, _sender, neuer_stand) = baue_mit_telemetrie(2);
        assert_eq!(neuer_stand.puffer_min_frames.load(Ordering::Relaxed), 0);
        neu.fuelle(&mut [0.0; 960]);
        assert_eq!(neuer_stand.puffer_min_frames.load(Ordering::Relaxed), 480);
        assert_eq!(neuer_stand.puffer_max_frames.load(Ordering::Relaxed), 480);
    }

    fn baue(kanaele: usize) -> (AudioCallback, Producer<AudioBefehl>) {
        let (cb, sender, _telemetrie) = baue_mit_telemetrie(kanaele);
        (cb, sender)
    }

    /// Schickt die Befehle, die aus Stille ein messbares Signal machen.
    ///
    /// Der Testton und nicht ein Deck: Geprueft wird hier die Verteilung
    /// auf die Kanalpaare, nicht die Klangerzeugung.
    fn ton_an(sender: &mut Producer<AudioBefehl>) {
        // −20 dB: weit unter der Biegung von `soft_clip` (bei 0,5 sind es
        // schon 3,7 %). Gemessen wird auf „ist da Signal", aber ein
        // uebersteuerter Testton verwischte auch das.
        assert!(sender.push(AudioBefehl::TestGainDb(-20.0)).is_ok());
        assert!(sender.push(AudioBefehl::TestTon(true)).is_ok());
        // Cue/Master ganz rechts: Ohne PFL traegt der Cue-Bus sonst Stille,
        // und der Test bewiese nichts ueber Kanal 3/4.
        assert!(sender.push(AudioBefehl::CueMix(1.0)).is_ok());
    }

    /// Die groesste Auslenkung eines Kanals ueber alle Frames.
    fn kanal_spitze(block: &[f32], kanaele: usize, kanal: usize) -> f32 {
        block
            .chunks_exact(kanaele)
            .map(|f| f[kanal].abs())
            .fold(0.0f32, f32::max)
    }

    /// Rendert genug Bloecke, damit alle Rampen oben angekommen sind.
    fn laufen_lassen(cb: &mut AudioCallback, kanaele: usize) -> Vec<f32> {
        let mut puffer = vec![0.0f32; BLOCK * kanaele];
        for _ in 0..20 {
            puffer.fill(0.0);
            cb.fuelle(&mut puffer);
        }
        puffer
    }

    /// Im gemeinsamen Stream hat jeder Bus sein eigenes Kanalpaar: Summe auf 1/2,
    /// Cue auf 3/4, Booth auf 5/6.
    ///
    /// Gemessen wird genau das, was der Callback tut: Er bekommt einen sechskanaligen
    /// Puffer und muss drei Paare unterscheidbar befuellen.
    #[test]
    fn im_gemeinsamen_stream_hat_jeder_bus_sein_kanalpaar() {
        let (cb, mut sender) = baue(6);
        let mut cb = cb
            .mit_cue(
                Busziel::GleicherStream {
                    erster_kanal: super::super::bus::CUE_ERSTER_KANAL,
                },
                BLOCK,
            )
            .mit_booth(
                Busziel::GleicherStream {
                    erster_kanal: super::super::bus::BOOTH_ERSTER_KANAL,
                },
                BLOCK,
            );
        ton_an(&mut sender);
        let puffer = laufen_lassen(&mut cb, 6);

        for kanal in 0..6 {
            let s = kanal_spitze(&puffer, 6, kanal);
            assert!(
                s > 0.01,
                "Kanal {} muss Signal tragen, gemessen {s}",
                kanal + 1
            );
        }
    }

    #[test]
    fn master_cue_und_booth_melden_und_quittieren_ihre_eigenen_true_peaks() {
        let (cb, mut sender, telemetrie) = baue_mit_telemetrie(6);
        let mut cb = cb
            .mit_cue(
                Busziel::GleicherStream {
                    erster_kanal: super::super::bus::CUE_ERSTER_KANAL,
                },
                BLOCK,
            )
            .mit_booth(
                Busziel::GleicherStream {
                    erster_kanal: super::super::bus::BOOTH_ERSTER_KANAL,
                },
                BLOCK,
            );
        ton_an(&mut sender);
        let _puffer = laufen_lassen(&mut cb, 6);

        let master = telemetrie.master_ausgang();
        let (cue_block, cue_gehalten) = telemetrie.cue_ausgang();
        let (booth_block, booth_gehalten) = telemetrie.booth_ausgang();
        assert!(master.true_peak_block.true_peak[0] > 0.01);
        assert!(cue_block.true_peak[0] > 0.01);
        assert!(booth_block.true_peak[0] > 0.01);
        assert!(master.true_peak_gehalten.true_peak[0] > 0.01);
        assert!(cue_gehalten.true_peak[0] > 0.01);
        assert!(booth_gehalten.true_peak[0] > 0.01);

        sender.push(AudioBefehl::PegelZuruecksetzen).unwrap();
        cb.fuelle(&mut []);
        assert_eq!(
            telemetrie.master_ausgang().true_peak_gehalten,
            super::super::truepeak::TruePeakWerte::default()
        );
        assert_eq!(
            telemetrie.cue_ausgang().1,
            super::super::truepeak::TruePeakWerte::default()
        );
        assert_eq!(
            telemetrie.booth_ausgang().1,
            super::super::truepeak::TruePeakWerte::default()
        );
    }

    /// Kontrolle zum Test darueber: Ohne Booth bleibt 5/6 exakt still.
    ///
    /// Ohne sie bewiese die Zeile oben nur, dass irgendetwas auf allen sechs
    /// Kanaelen liegt — zum Beispiel der Monodownmix, gegen den
    /// `master_puffer` ueberhaupt gebaut ist.
    #[test]
    fn ohne_booth_bleiben_kanal_fuenf_und_sechs_still() {
        let (cb, mut sender) = baue(6);
        let mut cb = cb.mit_cue(
            Busziel::GleicherStream {
                erster_kanal: super::super::bus::CUE_ERSTER_KANAL,
            },
            BLOCK,
        );
        ton_an(&mut sender);
        let puffer = laufen_lassen(&mut cb, 6);

        for kanal in 0..4 {
            assert!(
                kanal_spitze(&puffer, 6, kanal) > 0.01,
                "Kanal {} traegt Summe oder Cue",
                kanal + 1
            );
        }
        for kanal in 4..6 {
            let s = kanal_spitze(&puffer, 6, kanal);
            assert_eq!(s, 0.0, "Kanal {} muss ohne Booth still sein", kanal + 1);
        }
    }

    /// Ein Bus, dessen Kanalpaar im Geraet gar nicht existiert, wird nicht
    /// geschrieben — und reisst nichts mit.
    #[test]
    fn ein_kanalpaar_ausserhalb_des_geraets_bringt_niemanden_um() {
        let (cb, mut sender) = baue(2);
        let mut cb = cb.mit_booth(
            Busziel::GleicherStream {
                erster_kanal: super::super::bus::BOOTH_ERSTER_KANAL,
            },
            BLOCK,
        );
        ton_an(&mut sender);
        let puffer = laufen_lassen(&mut cb, 2);
        // Die Anlage spielt weiter — das ist die ganze Zusicherung.
        assert!(
            kanal_spitze(&puffer, 2, 0) > 0.01,
            "die Summe muss trotzdem laufen"
        );
    }

    // ── Die Aufnahme uebergibt nur ganze Frames
    //
    // Diese sechs Tests messen `nimm_auf` direkt, ohne Mixer und ohne
    // Geraet: Es geht um die Buchhaltung am Ring, und die ist an der
    // Funktion vollstaendig zu sehen.

    /// Ein Aufnahme-Ring mit `platz` Plaetzen, Schalter auf „an".
    fn aufnahme_ring(
        platz: usize,
    ) -> (
        Producer<f32>,
        Consumer<f32>,
        Arc<AtomicBool>,
        Arc<AtomicU64>,
    ) {
        let (p, c) = RingBuffer::<f32>::new(platz);
        (
            p,
            c,
            Arc::new(AtomicBool::new(true)),
            Arc::new(AtomicU64::new(0)),
        )
    }

    /// Alles, was im Ring steht — so, wie der Schreib-Thread es liest.
    fn ring_inhalt(c: &mut Consumer<f32>) -> Vec<f32> {
        let mut raus = Vec::new();
        while let Ok(x) = c.pop() {
            raus.push(x);
        }
        raus
    }

    /// Drei freie Plaetze, zwei Stereo-Frames angeboten: ein Frame geht
    /// hinein, der halbe bleibt draussen.
    ///
    /// Der dritte Platz bleibt leer, obwohl ein Sample hineinpasste: Ein halber Frame
    /// im Ring ist schlimmer als ein fehlender ganzer.
    #[test]
    fn drei_plaetze_nehmen_genau_einen_stereo_frame() {
        let (mut p, mut c, an, verworfen) = aufnahme_ring(3);
        nimm_auf(&mut p, &an, &verworfen, &[1.0, 2.0, 3.0, 4.0], 2);
        assert_eq!(
            ring_inhalt(&mut c),
            vec![1.0, 2.0],
            "genau der erste Frame, und zwar in seiner Reihenfolge"
        );
        assert_eq!(
            verworfen.load(Ordering::Relaxed),
            2,
            "der zweite Frame fehlt ganz — zwei Samples"
        );
    }

    /// Ein voller Ring nimmt nichts und zaehlt alles.
    #[test]
    fn ein_voller_ring_nimmt_nichts_und_zaehlt_alles() {
        let (mut p, mut c, an, verworfen) = aufnahme_ring(2);
        nimm_auf(&mut p, &an, &verworfen, &[1.0, 2.0], 2);
        assert_eq!(verworfen.load(Ordering::Relaxed), 0, "der erste passt noch");
        nimm_auf(&mut p, &an, &verworfen, &[3.0, 4.0], 2);
        assert_eq!(
            verworfen.load(Ordering::Relaxed),
            2,
            "der zweite findet keinen Platz"
        );
        assert_eq!(
            ring_inhalt(&mut c),
            vec![1.0, 2.0],
            "und er hat nichts ueberschrieben"
        );
    }

    /// Mono und vier Kanaele: Die Frame-Grenze haengt an der Kanalzahl,
    /// nicht an der Zwei.
    #[test]
    fn die_frame_grenze_gilt_fuer_jede_kanalzahl() {
        // Mono: jeder Wert ist ein Frame, also passt jeder freie Platz.
        let (mut p, mut c, an, verworfen) = aufnahme_ring(3);
        nimm_auf(&mut p, &an, &verworfen, &[1.0, 2.0, 3.0, 4.0, 5.0], 1);
        assert_eq!(ring_inhalt(&mut c), vec![1.0, 2.0, 3.0]);
        assert_eq!(verworfen.load(Ordering::Relaxed), 2);

        // Vier Kanaele, sieben Plaetze: ein Frame passt, der zweite nicht.
        let (mut p4, mut c4, an4, verworfen4) = aufnahme_ring(7);
        nimm_auf(
            &mut p4,
            &an4,
            &verworfen4,
            &[1.0, 2.0, 3.0, 4.0, 5.0, 6.0, 7.0, 8.0],
            4,
        );
        assert_eq!(
            ring_inhalt(&mut c4),
            vec![1.0, 2.0, 3.0, 4.0],
            "ein ganzer Vierkanal-Frame, in Reihenfolge"
        );
        assert_eq!(verworfen4.load(Ordering::Relaxed), 4);
    }

    /// Bei genuegend Platz ist der Chunk-Weg bitgleich zu einem Push je Sample.
    #[test]
    fn mit_platz_ist_der_chunk_weg_bitgleich_zum_push_weg() {
        let block: Vec<f32> = (0..64).map(|i| (i as f32) * 0.01 - 0.3).collect();

        let (mut neu_p, mut neu_c, an, verworfen) = aufnahme_ring(256);
        nimm_auf(&mut neu_p, &an, &verworfen, &block, 2);

        let (mut alt_p, mut alt_c) = RingBuffer::<f32>::new(256);
        for &x in &block {
            let _ = alt_p.push(x);
        }

        let neu = ring_inhalt(&mut neu_c);
        assert_eq!(neu, ring_inhalt(&mut alt_c), "dieselben Werte");
        assert_eq!(neu, block, "und zwar der Block selbst");
        assert_eq!(verworfen.load(Ordering::Relaxed), 0);
    }

    /// Kontrolle: Wer Sample fuer Sample schreibt, vertauscht bei drei freien Plaetzen
    /// Links und Rechts.
    #[test]
    fn gegenprobe_der_alte_weg_vertauscht_links_und_rechts() {
        let (mut p, mut c) = RingBuffer::<f32>::new(3);
        // Erster Block: zwei Frames, links negativ, rechts positiv.
        for &x in &[-1.0f32, 1.0, -2.0, 2.0] {
            let _ = p.push(x);
        }
        // Drei Samples sind drin — eine ungerade Zahl.
        assert_eq!(c.slots(), 3, "anderthalb Frames im Ring");

        // Der Schreib-Thread liest paarweise. Der erste Frame stimmt noch.
        let l1 = c.pop().unwrap();
        let r1 = c.pop().unwrap();
        assert!(l1 < 0.0 && r1 > 0.0, "Frame 1 ist heil");

        // Zweiter Block, wieder links negativ.
        for &x in &[-3.0f32, 3.0] {
            let _ = p.push(x);
        }
        // Und jetzt der Schaden: Als „rechts" liest er das linke Sample des
        // naechsten Blocks.
        let l2 = c.pop().unwrap();
        let r2 = c.pop().unwrap();
        assert!(l2 < 0.0, "der Rest des ersten Blocks");
        assert!(
            r2 < 0.0,
            "die rechte Seite ist in Wahrheit ein linkes Sample ({r2}): Kanaltausch"
        );

        // Zum Vergleich: `nimm_auf` laesst diesen Zustand gar nicht erst zu.
        let (mut p2, c2, an, verworfen) = aufnahme_ring(3);
        nimm_auf(&mut p2, &an, &verworfen, &[-1.0, 1.0, -2.0, 2.0], 2);
        assert_eq!(c2.slots() % 2, 0, "im Ring steht immer eine gerade Zahl");
    }

    /// Die sechs Tests darueber messen je einen Aufruf, dieser das Zusammenspiel: Der
    /// Leser nimmt zwischen zwei Aufrufen eine ungerade Zahl Samples heraus, und der
    /// naechste Aufruf trifft auf eine ungerade Zahl freier Plaetze.
    #[test]
    fn verzahnt_gelesen_bleibt_jeder_frame_ganz() {
        // Ringgroesse vier.
        let (mut p, mut c, an, verworfen) = aufnahme_ring(4);
        let mut strom: Vec<f32> = Vec::new();

        for k in 0..40u32 {
            let links = (k * 2) as f32;
            nimm_auf(&mut p, &an, &verworfen, &[links, links + 1.0], 2);
            // Ein einzelnes Sample heraus.
            if let Ok(x) = c.pop() {
                strom.push(x);
            }
        }
        // Was noch drin ist, kommt auch heraus.
        while let Ok(x) = c.pop() {
            strom.push(x);
        }

        assert!(
            strom.len() >= 8,
            "der Lauf muss ueberhaupt etwas gefoerdert haben"
        );
        assert!(
            strom.len().is_multiple_of(2),
            "eine ungerade Zahl im Strom heisst: irgendwo fehlt eine Haelfte"
        );
        let (paare, rest) = strom.as_chunks::<2>();
        assert!(rest.is_empty(), "kein halbes Paar am Ende");
        for (i, paar) in paare.iter().enumerate() {
            assert_eq!(
                paar[1],
                paar[0] + 1.0,
                "Paar {i} ist kein ganzer Frame: {paar:?}"
            );
        }
        assert!(
            verworfen.load(Ordering::Relaxed).is_multiple_of(2),
            "auch verworfen wird nur in ganzen Frames"
        );
    }

    /// Kontrolle zum Test darueber: Der Melder findet einen Schaden, wenn es einen
    /// gibt.
    #[test]
    fn kontrolle_der_alte_weg_faellt_am_selben_harness() {
        fn nimm_auf_alt(puffer: &mut Producer<f32>, aus: &[f32]) {
            for &x in aus {
                if puffer.push(x).is_err() {
                    break;
                }
            }
        }

        let (mut p, mut c) = RingBuffer::<f32>::new(4);
        let mut strom: Vec<f32> = Vec::new();
        for k in 0..40u32 {
            let links = (k * 2) as f32;
            nimm_auf_alt(&mut p, &[links, links + 1.0]);
            if let Ok(x) = c.pop() {
                strom.push(x);
            }
        }
        while let Ok(x) = c.pop() {
            strom.push(x);
        }

        let (paare, _) = strom.as_chunks::<2>();
        let kaputt = !strom.len().is_multiple_of(2)
            || paare
                .iter()
                .any(|paar| (paar[1] - paar[0] - 1.0).abs() > f32::EPSILON);
        assert!(
            kaputt,
            "der Vergleichsweg muss hier scheitern, sonst misst der Test nichts. Strom: {:?}",
            &strom[..strom.len().min(12)]
        );
    }

    /// Ein ausgeschalteter Abgriff nimmt nichts und zaehlt nichts.
    ///
    /// Sonst zaehlte eine ruhende Engine stundenlang „verworfene" Samples,
    /// und die Zahl im Technik-Panel waere Unsinn.
    #[test]
    fn ohne_aufnahme_wird_nichts_gezaehlt() {
        let (mut p, mut c, an, verworfen) = aufnahme_ring(2);
        an.store(false, Ordering::Relaxed);
        nimm_auf(&mut p, &an, &verworfen, &[1.0, 2.0, 3.0, 4.0], 2);
        assert!(ring_inhalt(&mut c).is_empty());
        assert_eq!(verworfen.load(Ordering::Relaxed), 0);
    }
    #[test]
    fn transportnummer_bestaetigt_callbackanwendung_statt_ringannahme() {
        let mut a = aufbau();
        let mut puffer = [0.0; 128 * KANAELE];
        a.sender
            .push(AudioBefehl::DeckLade(DeckId::A, track(10_000)))
            .unwrap();
        a.cb.fuelle(&mut puffer);
        for _ in 0..MAX_BEFEHLE_PRO_BLOCK {
            a.sender.push(AudioBefehl::TestTon(false)).unwrap();
        }
        a.sender.push(AudioBefehl::DeckPlay(DeckId::A)).unwrap();
        a.sender
            .push(AudioBefehl::DeckTransportMarke(DeckId::A, 1))
            .unwrap();
        a.cb.fuelle(&mut puffer);
        assert_eq!(
            a.tele.decks[0].transport_angewendet.load(Ordering::Acquire),
            0
        );
        assert!(!a.tele.decks[0].laeuft.load(Ordering::Relaxed));
        a.cb.fuelle(&mut puffer);
        assert_eq!(
            a.tele.decks[0].transport_angewendet.load(Ordering::Acquire),
            1
        );
        assert!(a.tele.decks[0].laeuft.load(Ordering::Relaxed));
        a.sender.push(AudioBefehl::DeckStop(DeckId::A)).unwrap();
        a.sender
            .push(AudioBefehl::DeckTransportMarke(DeckId::A, 2))
            .unwrap();
        a.cb.fuelle(&mut puffer);
        assert_eq!(
            a.tele.decks[0].transport_angewendet.load(Ordering::Acquire),
            2
        );
        assert!(!a.tele.decks[0].laeuft.load(Ordering::Relaxed));
    }

    #[test]
    fn transfermarke_bestaetigt_einen_gerenderten_block_ohne_heap() {
        use crate::commands::{SeqBefehl, Seqadresse};
        let mut a = aufbau();
        a.sender
            .push(SeqBefehl::Transfer(DeckId::B, 1).an(Seqadresse::Global))
            .unwrap();
        a.sender
            .push(AudioBefehl::DeckQuellMarke(DeckId::B, 73))
            .unwrap();
        assert_eq!(
            a.tele.decks[1].transfer_angewendet.load(Ordering::Acquire),
            0
        );
        a.cb.befehle_abholen(Instant::now());
        assert_eq!(
            a.tele.decks[1].transfer_angewendet.load(Ordering::Acquire),
            0
        );
        let mut out = [0.0; 128 * KANAELE];
        crate::haufenzaehler::nullen();
        a.cb.fuelle(&mut out);
        assert_eq!(
            (
                crate::haufenzaehler::rufe(),
                crate::haufenzaehler::freigegeben()
            ),
            (0, 0)
        );
        assert_eq!(
            a.tele.decks[1].transfer_angewendet.load(Ordering::Acquire),
            73
        );
    }

    #[test]
    fn ein_bestaetigtes_play_darf_danach_das_trackende_erreichen() {
        let mut a = aufbau();
        let mut puffer = [0.0; 128 * KANAELE];
        a.sender
            .push(AudioBefehl::DeckLade(DeckId::A, track(2)))
            .unwrap();
        a.sender.push(AudioBefehl::DeckPlay(DeckId::A)).unwrap();
        a.sender
            .push(AudioBefehl::DeckTransportMarke(DeckId::A, 1))
            .unwrap();
        a.cb.fuelle(&mut puffer);
        let d = &a.tele.decks[0];
        assert_eq!(d.transport_angewendet.load(Ordering::Acquire), 1);
        assert!(d.am_ende.load(Ordering::Relaxed));
        assert!(!d.laeuft.load(Ordering::Relaxed));
        // Noch nicht angewendetes Play an derselben Endposition ist anhand der Nummer unterscheidbar.
        a.sender.push(AudioBefehl::DeckPlay(DeckId::A)).unwrap();
        a.sender
            .push(AudioBefehl::DeckTransportMarke(DeckId::A, 2))
            .unwrap();
        assert_eq!(d.transport_angewendet.load(Ordering::Acquire), 1);
        a.cb.fuelle(&mut puffer);
        assert_eq!(d.transport_angewendet.load(Ordering::Acquire), 2);
        assert!(d.am_ende.load(Ordering::Relaxed));
        assert!(!d.laeuft.load(Ordering::Relaxed));
    }
    /// Der echte Sendespeicher liefert die Klassenfolge an den echten Callback.
    /// Die Referenz wendet die vollständige, fachliche Reglerfolge zum selben
    /// Zeitpunkt an und rendert dieselben wechselnden Blöcke. Kein zweiter DSP.
    #[test]
    fn filterklassen_aus_dem_sendespeicher_sind_blockweise_pcm_der_vollen_folge() {
        let source = Arc::new(TrackPuffer::fuer_test(
            (0..120_000)
                .flat_map(|n| {
                    let x = (2.0 * std::f32::consts::PI * 1_000.0 * n as f32 / SR).sin() * 0.2;
                    [x, x]
                })
                .collect::<Vec<_>>()
                .into_boxed_slice(),
            2,
            48_000,
            120_000,
        ));
        let einrichten = |a: &mut Aufbau| {
            assert!(
                a.cb.mixer
                    .befehl(AudioBefehl::DeckLade(DeckId::A, Arc::clone(&source)))
                    .is_none()
            );
            assert!(
                a.cb.mixer
                    .befehl(AudioBefehl::DeckGainDb(DeckId::A, 0.0))
                    .is_none()
            );
            assert!(
                a.cb.mixer
                    .befehl(AudioBefehl::DeckPlay(DeckId::A))
                    .is_none()
            );
            assert!(
                a.cb.mixer
                    .befehl(AudioBefehl::DeckFilter(DeckId::A, -0.5, 0.7))
                    .is_none()
            );
            assert!(
                a.cb.mixer
                    .befehl(AudioBefehl::MasterFilter(
                        super::super::dsp::Filterart::Sweep,
                        -0.5,
                        0.7
                    ))
                    .is_none()
            );
            let mut warm = [0.0; 480 * KANAELE];
            for _ in 0..20 {
                a.cb.fuelle(&mut warm);
            }
        };
        let (mut a, mut referenz, mut mutant) = (aufbau(), aufbau(), aufbau());
        for s in [&mut a, &mut referenz, &mut mutant] {
            einrichten(s);
        }
        let (griff, leser) = super::super::AudioHandle::fuer_test(4_096);
        a.cb.befehle = leser;
        for _ in 0..super::super::sendespeicher::marke(4_096) {
            assert!(griff.sende(AudioBefehl::TestTon(false)));
        }
        let zug = [
            -0.40f32, -0.35, -0.30, -0.25, -0.20, -0.10, 0.0, 0.01, 0.10, 0.15, 0.20, 0.25, 0.30,
        ];
        for u in zug {
            assert!(griff.sende(AudioBefehl::DeckFilter(DeckId::A, u, 0.7)));
            assert!(griff.sende(AudioBefehl::MasterFilter(
                super::super::dsp::Filterart::Sweep,
                u,
                0.7
            )));
            assert!(
                referenz
                    .cb
                    .mixer
                    .befehl(AudioBefehl::DeckFilter(DeckId::A, u, 0.7))
                    .is_none()
            );
            assert!(
                referenz
                    .cb
                    .mixer
                    .befehl(AudioBefehl::MasterFilter(
                        super::super::dsp::Filterart::Sweep,
                        u,
                        0.7
                    ))
                    .is_none()
            );
        }
        assert!(
            griff.sende(AudioBefehl::TestTon(false)),
            "Barriere liefert die Folge"
        );
        assert!(
            a.cb.befehle.slots() <= MAX_BEFEHLE_PRO_BLOCK,
            "gleicher fachlicher Zeitpunkt"
        );
        assert!(
            mutant
                .cb
                .mixer
                .befehl(AudioBefehl::DeckFilter(DeckId::A, 0.30, 0.7))
                .is_none()
        );
        assert!(
            mutant
                .cb
                .mixer
                .befehl(AudioBefehl::MasterFilter(
                    super::super::dsp::Filterart::Sweep,
                    0.30,
                    0.7
                ))
                .is_none()
        );
        let mut gegenprobe = 0.0f32;
        for frames in [128usize, 480, 1_024, 257].into_iter().cycle().take(20) {
            let mut ist = vec![0.0; frames * KANAELE];
            let mut soll = vec![0.0; frames * KANAELE];
            let mut falsch = vec![0.0; frames * KANAELE];
            a.cb.fuelle(&mut ist);
            referenz.cb.fuelle(&mut soll);
            mutant.cb.fuelle(&mut falsch);
            for (i, ((x, y), z)) in ist.iter().zip(&soll).zip(&falsch).enumerate() {
                assert_eq!(
                    x.to_bits(),
                    y.to_bits(),
                    "Klassenfolge bei {frames} Frames, Sample {i}"
                );
                gegenprobe = gegenprobe.max((y - z).abs());
            }
        }
        assert!(
            gegenprobe > 1e-4,
            "letzter Wert allein muss hörbares PCM verändern: {gegenprobe}"
        );
    }

    #[test]
    fn product_beweist_own_pcm_und_verbraucht_keine_slots() {
        use super::super::ReglerProduktEnde;
        let mut a = prioritaetsaufbau();
        a.cb = a.cb.mit_regler_profil(7, 48_000);
        deck_direkt_starten(&mut a);
        let mut referenz = prioritaetsaufbau();
        deck_direkt_starten(&mut referenz);
        let (ok, q) = a
            .kern
            .sende_produkt(AudioBefehl::DeckGainDb(DeckId::A, -30.0), 41, 7, 81, 101)
            .unwrap();
        assert!(ok);
        let q = q.unwrap();
        assert!(a.kern.produkt_hole(7, 81).is_empty());
        let mut block = [0.0; 128 * KANAELE];
        let mut soll = [0.0; 128 * KANAELE];
        crate::haufenzaehler::nullen();
        a.cb.fuelle(&mut block);
        assert_eq!(crate::haufenzaehler::rufe(), 0);
        assert_eq!(crate::haufenzaehler::freigegeben(), 0);
        referenz.cb.fuelle(&mut soll);
        assert!(block.iter().zip(soll).any(|(a, b)| (a - b).abs() > 1e-5));
        assert!(a.kern.produkt_hole(7, 82).is_empty());
        let z = a.kern.produkt_hole(7, 81).pop().unwrap();
        assert_eq!(z.quittung, q);
        assert_eq!(z.ende, ReglerProduktEnde::Angewendet);
        assert_eq!(z.frames, 128);
        let r = a.kern.regler.lies();
        assert_eq!(r.versuche, 0);
        assert_eq!(r.block_versuche, 0);
        assert!(r.bloecke.is_empty());
    }
    #[test]
    fn product_ringvoll_ersetzt_und_reject_sind_eindeutig_terminal() {
        use super::super::ReglerProduktEnde;
        let mut a = prioritaetsaufbau();
        a.cb = a.cb.mit_regler_profil(7, 48_000);
        for n in 1..=4 {
            assert_eq!(a.kern.sende(AudioBefehl::TestTon(false), n), Some(true));
        }
        let (ok, qa) = a
            .kern
            .sende_produkt(AudioBefehl::DeckGainDb(DeckId::A, -6.0), 10, 7, 81, 101)
            .unwrap();
        assert!(ok);
        let (ok, qb) = a
            .kern
            .sende_produkt(AudioBefehl::DeckGainDb(DeckId::A, -30.0), 11, 7, 81, 102)
            .unwrap();
        assert!(ok);
        let a_ende = a.kern.produkt_hole(7, 81).pop().unwrap();
        assert_eq!(a_ende.quittung, qa.unwrap());
        assert_eq!(a_ende.ende, ReglerProduktEnde::Ersetzt);
        assert_eq!(a_ende.nachfolger, qb.unwrap().nummer);
        let mut block = [0.0; 480 * KANAELE];
        a.cb.fuelle(&mut block);
        assert!(a.kern.produkt_hole(7, 81).is_empty());
        assert_eq!(a.kern.takt(), 1);
        a.cb.fuelle(&mut block);
        assert_eq!(
            a.kern.produkt_hole(7, 81)[0].ende,
            ReglerProduktEnde::Angewendet
        );
        assert_eq!(a.kern.takt_beendet(), Ok(0));
        let mut n = 50;
        while a.kern.sende(AudioBefehl::PegelZuruecksetzen, n) == Some(true) {
            n += 1;
        }
        let (ok, q) = a
            .kern
            .sende_produkt(AudioBefehl::DeckGainDb(DeckId::A, -3.0), n, 7, 81, 103)
            .unwrap();
        assert!(!ok);
        let z = a.kern.produkt_hole(7, 81).pop().unwrap();
        assert_eq!(z.quittung, q.unwrap());
        assert_eq!(z.ende, ReglerProduktEnde::Abgewiesen);
        assert_eq!(z.frames, 0);
    }
    #[test]
    fn product_muellstau_und_abriss_lassen_angenommene_audioarbeit_offen() {
        let mut a = prioritaetsaufbau();
        a.cb = a.cb.mit_regler_profil(7, 48_000);
        deck_direkt_starten(&mut a);
        muell_und_parkplatz_fuellen(&mut a);
        assert_eq!(
            a.kern
                .sende(AudioBefehl::DeckLade(DeckId::A, track(100_000)), 1),
            Some(true)
        );
        assert!(
            a.kern
                .sende_produkt(AudioBefehl::DeckGainDb(DeckId::A, -30.0), 2, 7, 81, 101)
                .unwrap()
                .0
        );
        let mut block = [0.0; 480 * KANAELE];
        a.cb.fuelle(&mut block);
        assert!(a.kern.produkt_hole(7, 81).is_empty());
        a.kern.produkt_verbindung_ende(81);
        while a.muell.pop().is_ok() {}
        drop(a.cb.parkplatz.take());
        crate::haufenzaehler::nullen();
        a.cb.fuelle(&mut block);
        assert_eq!(crate::haufenzaehler::rufe(), 0);
        assert_eq!(crate::haufenzaehler::freigegeben(), 0);
        assert!(a.kern.produkt_hole(7, 81).is_empty());
        assert!(
            a.kern
                .sende_produkt(AudioBefehl::DeckPitch(DeckId::A, 1.1), 3, 7, 82, 102)
                .unwrap()
                .0
        );
        a.cb.fuelle(&mut block);
        assert_eq!(a.kern.produkt_hole(7, 82)[0].quittung.auftrag, 102);
    }
    #[test]
    fn product_belegplatzmangel_verwirft_vor_audioannahme() {
        let mut a = prioritaetsaufbau();
        a.cb = a.cb.mit_regler_profil(7, 48_000);
        deck_direkt_starten(&mut a);
        let mut referenz = prioritaetsaufbau();
        deck_direkt_starten(&mut referenz);
        for n in 0..512 {
            assert!(a.kern.regler.produkt_vormerken(7, 81, n, 1, 1).is_some());
        }
        assert_eq!(
            a.kern
                .sende_produkt(AudioBefehl::DeckGainDb(DeckId::A, -30.0), 9999, 7, 81, 9999),
            Some((false, None))
        );
        let mut block = [0.0; 128 * KANAELE];
        let mut soll = [0.0; 128 * KANAELE];
        a.cb.fuelle(&mut block);
        referenz.cb.fuelle(&mut soll);
        assert_eq!(block, soll);
        assert!(a.kern.produkt_hole(7, 81).is_empty());
    }
    #[test]
    fn product_ereignis_pitch_keylock_bleibt_barriere_mit_eigenem_beleg() {
        let mut a = prioritaetsaufbau();
        a.cb = a.cb.mit_regler_profil(7, 48_000);
        deck_direkt_starten(&mut a);
        let (ok, qp) = a
            .kern
            .sende_produkt(AudioBefehl::DeckPitch(DeckId::A, 1.1), 1, 7, 81, 101)
            .unwrap();
        assert!(ok);
        let (ok, qk) = a
            .kern
            .sende_produkt(AudioBefehl::DeckKeylock(DeckId::A, true), 2, 7, 81, 102)
            .unwrap();
        assert!(ok);
        let mut block = [0.0; 128 * KANAELE];
        a.cb.fuelle(&mut block);
        let z = a.kern.produkt_hole(7, 81);
        assert_eq!(z.len(), 2);
        assert_eq!(z[0].quittung, qp.unwrap());
        assert_eq!(z[1].quittung, qk.unwrap());
        assert!(
            z.iter()
                .all(|x| x.ende == super::super::ReglerProduktEnde::Angewendet)
        );
        assert!(z[1].ordnungsnummer > z[0].ordnungsnummer);
    }

    #[test]
    fn regler_beleg_bestaetigt_erst_echten_block_und_pcm_ohne_heap() {
        use super::super::reglermessung::ReglerEnde;
        let mut a = prioritaetsaufbau();
        a.cb = a.cb.mit_regler_profil(7, 48_000);
        let mut referenz = prioritaetsaufbau();
        deck_direkt_starten(&mut a);
        deck_direkt_starten(&mut referenz);
        assert!(a.kern.reglermessung_beginnen(7));
        let (ok, q) = a
            .kern
            .sende_mit_beleg(AudioBefehl::DeckGainDb(DeckId::A, -30.0), 41)
            .unwrap();
        let q = q.unwrap();
        assert!(ok);
        assert_eq!(a.kern.regler.lies().zeilen[0].ende, ReglerEnde::Offen);
        let mut block = [0.0; 128 * KANAELE];
        let mut soll = [0.0; 128 * KANAELE];
        crate::haufenzaehler::nullen();
        a.cb.fuelle(&mut block);
        assert_eq!(crate::haufenzaehler::rufe(), 0);
        assert_eq!(crate::haufenzaehler::freigegeben(), 0);
        referenz.cb.fuelle(&mut soll);
        assert!(
            block.iter().zip(&soll).any(|(a, b)| (a - b).abs() > 1e-5),
            "echte Gain-Anwendung muss PCM aendern"
        );
        let r = a.kern.regler.lies();
        let z = &r.zeilen[0];
        assert_eq!(z.quittung, q);
        assert_eq!(z.ende, ReglerEnde::Angewendet);
        assert_eq!(z.callback_stream, 7);
        assert_eq!(z.frames, 128);
        assert_eq!(z.rate, 48_000);
        assert!(z.ordnungsnummer > 0 && z.herzschlag > 0 && z.terminal_ns >= q.annahme_ns);
    }
    #[test]
    fn koaleszierte_regler_behalten_annahmezeit_und_terminalen_nachfolger() {
        use super::super::reglermessung::ReglerEnde;
        let mut a = prioritaetsaufbau();
        a.cb = a.cb.mit_regler_profil(7, 48_000);
        assert!(a.kern.reglermessung_beginnen(7));
        for n in 1..=4 {
            assert_eq!(a.kern.sende(AudioBefehl::TestTon(false), n), Some(true));
        }
        let mut own = Vec::new();
        for (i, db) in [-3.0, -6.0, -30.0].into_iter().enumerate() {
            let (ok, q) = a
                .kern
                .sende_mit_beleg(AudioBefehl::DeckGainDb(DeckId::A, db), 10 + i as u64)
                .unwrap();
            assert!(ok);
            own.push(q.unwrap());
        }
        let r = a.kern.regler.lies();
        assert_eq!(r.zeilen.len(), 3);
        assert_eq!(r.zeilen[0].ende, ReglerEnde::Ersetzt);
        assert_eq!(r.zeilen[0].nachfolger, own[1].nummer);
        assert_eq!(r.zeilen[1].ende, ReglerEnde::Ersetzt);
        assert_eq!(r.zeilen[1].nachfolger, own[2].nummer);
        assert_eq!(r.zeilen[2].ende, ReglerEnde::Offen);
        let mut block = [0.0; 480 * KANAELE];
        a.cb.fuelle(&mut block);
        assert_eq!(
            a.kern.regler.lies().zeilen[2].ende,
            ReglerEnde::Offen,
            "vor Takt wurde gespeicherter Endwert nicht angewendet"
        );
        assert_eq!(a.kern.takt(), 1);
        a.cb.fuelle(&mut block);
        let r = a.kern.regler.lies();
        assert_eq!(r.zeilen[2].ende, ReglerEnde::Angewendet);
        assert_eq!(
            r.zeilen[2].quittung, own[2],
            "Flush darf die urspruengliche Annahmezeit nicht ersetzen"
        );
        assert_eq!(r.zeilen[2].frames, 480);
        assert_eq!(r.zeilen[2].rate, 48_000);
    }
    #[test]
    fn volles_entsorgen_ist_trotz_reglerannahme_keine_anwendung() {
        use super::super::reglermessung::ReglerEnde;
        let mut a = prioritaetsaufbau();
        a.cb = a.cb.mit_regler_profil(7, 48_000);
        deck_direkt_starten(&mut a);
        muell_und_parkplatz_fuellen(&mut a);
        assert!(a.kern.reglermessung_beginnen(7));
        assert_eq!(
            a.kern
                .sende(AudioBefehl::DeckLade(DeckId::A, track(100_000)), 1),
            Some(true)
        );
        let (ok, q) = a
            .kern
            .sende_mit_beleg(AudioBefehl::DeckGainDb(DeckId::A, -30.0), 2)
            .unwrap();
        assert!(ok);
        assert!(q.is_some());
        let mut block = [0.0; 480 * KANAELE];
        a.cb.fuelle(&mut block);
        assert_eq!(a.kern.regler.lies().zeilen[0].ende, ReglerEnde::Offen);
        while a.muell.pop().is_ok() {}
        drop(a.cb.parkplatz.take());
        a.cb.fuelle(&mut block);
        assert_eq!(a.kern.regler.lies().zeilen[0].ende, ReglerEnde::Angewendet);
    }
    #[test]
    fn ringablehnung_hat_eigenen_terminalen_beleg() {
        use super::super::reglermessung::ReglerEnde;
        let a = prioritaetsaufbau();
        assert_eq!(a.kern.takt_beendet(), Ok(0));
        assert!(a.kern.reglermessung_beginnen(7));
        let mut n = 1;
        while a.kern.sende(AudioBefehl::PegelZuruecksetzen, n) == Some(true) {
            n += 1;
        }
        let (ok, q) = a
            .kern
            .sende_mit_beleg(AudioBefehl::DeckGainDb(DeckId::A, -30.0), n + 1)
            .unwrap();
        assert!(!ok);
        assert!(q.is_some());
        assert_eq!(a.kern.regler.lies().zeilen[0].ende, ReglerEnde::Abgewiesen);
        assert_eq!(a.kern.regler.lies().zeilen[0].frames, 0);
    }

    #[test]
    fn filterklassen_behalten_alle_angenommenen_anfangs_und_endbelege() {
        use super::super::reglermessung::ReglerEnde;
        let mut a = prioritaetsaufbau();
        a.cb = a.cb.mit_regler_profil(7, 48_000);
        assert!(a.kern.reglermessung_beginnen(7));
        for n in 1..=4 {
            assert_eq!(a.kern.sende(AudioBefehl::TestTon(false), n), Some(true));
        }
        let mut own = Vec::new();
        for (i, u) in [-0.5, -0.4, -0.3, -0.2, -0.1, 0.0, 0.1, 0.2, 0.3, 0.4, 0.5]
            .into_iter()
            .enumerate()
        {
            let (ok, q) = a
                .kern
                .sende_mit_beleg(AudioBefehl::DeckFilter(DeckId::A, u, 0.7), 100 + i as u64)
                .unwrap();
            assert!(ok && q.is_some());
            own.push(q.unwrap());
        }
        let vor = a.kern.regler.lies();
        assert_eq!(vor.zeilen.len(), 11);
        assert_eq!(
            vor.zeilen
                .iter()
                .filter(|z| z.ende == ReglerEnde::Ersetzt)
                .count(),
            6
        );
        assert_eq!(a.kern.speicher_stand().0, 5);
        assert_eq!(
            vor.zeilen
                .iter()
                .filter(|z| z.ende == ReglerEnde::Offen)
                .count(),
            5
        );
        let mut block = [0.0; 257 * KANAELE];
        a.cb.fuelle(&mut block);
        // Ringkapazitaet 64, Stau-Marke 4: der Takt behaelt den fuenften
        // Klassenwert, bis der echte Callback die ersten vier abgeholt hat.
        assert_eq!(a.kern.takt(), 4);
        assert_eq!(a.kern.speicher_stand().0, 1);
        assert_eq!(
            a.kern
                .regler
                .lies()
                .zeilen
                .iter()
                .filter(|z| z.ende == ReglerEnde::Offen)
                .count(),
            5,
            "Queueuebertragung ist noch keine Callbackanwendung"
        );
        a.cb.fuelle(&mut block);
        let zwischen = a.kern.regler.lies();
        assert_eq!(
            zwischen
                .zeilen
                .iter()
                .filter(|z| z.ende == ReglerEnde::Angewendet)
                .count(),
            4
        );
        assert_eq!(zwischen.zeilen[10].ende, ReglerEnde::Offen);
        assert_eq!(zwischen.zeilen[10].quittung, own[10]);
        assert_eq!(zwischen.zeilen[10].terminal_ns, 0);
        assert_eq!(zwischen.zeilen[10].frames, 0);
        assert_eq!(a.kern.takt(), 1);
        assert_eq!(a.kern.speicher_stand().0, 0);
        assert_eq!(a.kern.regler.lies().zeilen[10].ende, ReglerEnde::Offen);
        a.cb.fuelle(&mut block);
        assert_eq!(a.kern.takt(), 0);
        let r = a.kern.regler.lies();
        assert_eq!(r.versuche, 11);
        assert_eq!(r.zeilen.len(), 11);
        assert_eq!(r.messluecken, 0);
        assert_eq!(r.fehler_vor_annahme, 0);
        assert_eq!(r.block_luecken, 0);
        assert_eq!(r.block_versuche, 2);
        assert_eq!(r.bloecke.len(), 2);
        for (i, b) in r.bloecke.iter().enumerate() {
            assert_eq!(b.stream_generation, 7);
            assert_eq!(b.herzschlag, 2 + i as u64);
            assert_eq!(b.ausgabe_samples, block.len() as u64);
            assert_eq!(b.kanaele, KANAELE as u32);
            assert_eq!(b.rate, 48_000);
            assert!(b.eintritt_ns > 0 && b.ende_ns >= b.eintritt_ns);
            if i > 0 {
                assert!(b.eintritt_ns >= r.bloecke[i - 1].ende_ns);
            }
        }
        let erhalten = [0, 4, 5, 6, 10];
        for (i, z) in r.zeilen.iter().enumerate() {
            assert_eq!(
                z.quittung, own[i],
                "Annahmebeleg und -zeit bleiben unveraendert"
            );
            assert_eq!(z.quittung.nummer, 1 + i as u64);
            assert_eq!(z.quittung.stream_generation, 7);
            assert_eq!(z.anforderung, 100 + i as u64);
            assert!(z.quittung.annahme_ns > 0);
            assert!(z.terminal_ns >= z.quittung.annahme_ns);
            assert_eq!(
                z.ende,
                if erhalten.contains(&i) {
                    ReglerEnde::Angewendet
                } else {
                    ReglerEnde::Ersetzt
                }
            );
            if z.ende == ReglerEnde::Angewendet {
                let rang = erhalten.iter().position(|n| *n == i).unwrap();
                let b = &r.bloecke[usize::from(rang == 4)];
                assert_eq!(z.callback_stream, 7);
                assert_eq!(z.ordnungsnummer, 5 + rang as u64);
                assert_eq!(z.herzschlag, b.herzschlag);
                assert_eq!(z.terminal_ns, b.ende_ns);
                assert_eq!(z.nachfolger, 0);
                assert_eq!(z.frames, 257);
                assert_eq!(z.rate, 48_000);
            } else {
                assert_eq!(z.nachfolger, own[i + 1].nummer);
                assert!(z.terminal_ns >= own[i + 1].annahme_ns);
                assert_eq!(z.callback_stream, 0);
                assert_eq!(z.ordnungsnummer, 0);
                assert_eq!(z.herzschlag, 0);
                assert_eq!(z.frames, 0);
                assert_eq!(z.rate, 0);
            }
        }
    }

    #[test]
    fn own_abriss_beendet_keinen_angenommenen_reglerauftrag() {
        let mut a = prioritaetsaufbau();
        a.cb = a.cb.mit_regler_profil(7, 48_000);
        let mut referenz = prioritaetsaufbau();
        deck_direkt_starten(&mut a);
        deck_direkt_starten(&mut referenz);
        assert!(a.kern.reglermessung_start_own(7, 81));
        let (ok, q) = a
            .kern
            .sende_mit_own_beleg(
                AudioBefehl::DeckGainDb(DeckId::A, -30.0),
                41,
                Some((81, 101)),
            )
            .unwrap();
        assert!(ok);
        let q = q.unwrap();
        a.kern.reglermessung_abbruch_own(81);
        let mut block = [0.0; 480 * KANAELE];
        let mut soll = [0.0; 480 * KANAELE];
        crate::haufenzaehler::nullen();
        a.cb.fuelle(&mut block);
        assert_eq!(crate::haufenzaehler::rufe(), 0);
        assert_eq!(crate::haufenzaehler::freigegeben(), 0);
        referenz.cb.fuelle(&mut soll);
        assert!(block.iter().zip(soll).any(|(a, b)| (a - b).abs() > 1e-5));
        let bericht = a.kern.regler.lies();
        assert_eq!(
            bericht.zeilen[0].ende,
            super::super::reglermessung::ReglerEnde::Angewendet
        );
        assert!(bericht.abgebrochen);
        assert!(bericht.abnahme(7, 48_000, 2, &[(true, q)]).is_err());
    }
    #[test]
    fn messueberlauf_beendet_keinen_angenommenen_reglerauftrag() {
        let mut a = prioritaetsaufbau();
        a.cb = a.cb.mit_regler_profil(7, 48_000);
        let mut referenz = prioritaetsaufbau();
        deck_direkt_starten(&mut a);
        deck_direkt_starten(&mut referenz);
        assert!(a.kern.reglermessung_start_own(7, 81));
        // Reiner Slotdruck, kein Beleg fuer Annahmezeiten.
        for n in 0..super::super::reglermessung::MESSPLAETZE {
            assert!(
                a.kern
                    .regler
                    .vormerken_mit_own(1, n as u64, 1, Some((81, n as u32 + 1)))
                    .is_some()
            );
        }
        let (ok, q) = a
            .kern
            .sende_mit_own_beleg(
                AudioBefehl::DeckGainDb(DeckId::A, -30.0),
                9999,
                Some((81, 9999)),
            )
            .unwrap();
        assert!(ok);
        assert!(q.is_none());
        let mut block = [0.0; 480 * KANAELE];
        let mut soll = [0.0; 480 * KANAELE];
        a.cb.fuelle(&mut block);
        referenz.cb.fuelle(&mut soll);
        assert!(block.iter().zip(soll).any(|(a, b)| (a - b).abs() > 1e-5));
        let bericht = a.kern.regler.lies();
        assert_eq!(bericht.messluecken, 1);
        assert_eq!(bericht.versuche, 4097);
        assert_eq!(bericht.zeilen.len(), 4096);
        assert!(bericht.abnahme(7, 48_000, 2, &[]).is_err());
    }

    struct Prioritaetsaufbau {
        kern: super::super::sendespeicher::Sendekern,
        cb: AudioCallback,
        muell: Consumer<Abfall>,
        tele: Arc<Telemetrie>,
    }
    fn prioritaetsaufbau() -> Prioritaetsaufbau {
        let Aufbau {
            sender,
            cb,
            muell_rx,
            tele,
        } = aufbau();
        let kern = super::super::sendespeicher::Sendekern::neu(sender, true);
        let transport = kern.transport_empfaenger().unwrap();
        Prioritaetsaufbau {
            kern,
            cb: cb.mit_transport(transport),
            muell: muell_rx,
            tele,
        }
    }
    fn muell_und_parkplatz_fuellen(a: &mut Prioritaetsaufbau) {
        for _ in 0..MUELL_KAPAZITAET {
            a.cb.muell.push(Abfall::Track(track(32))).unwrap();
        }
        a.cb.parkplatz = Some(Abfall::Track(track(32)));
        assert_eq!(a.muell.slots(), MUELL_KAPAZITAET);
        assert!(!a.cb.entsorgung_frei());
    }
    fn deck_direkt_starten(a: &mut Prioritaetsaufbau) {
        assert!(
            a.cb.mixer
                .befehl(AudioBefehl::DeckLade(DeckId::A, track(100_000)))
                .is_none()
        );
        assert!(
            a.cb.mixer
                .befehl(AudioBefehl::DeckGainDb(DeckId::A, 0.0))
                .is_none()
        );
        assert!(
            a.cb.mixer
                .befehl(AudioBefehl::DeckPlay(DeckId::A))
                .is_none()
        );
        let mut warm = [0.0; 1024 * KANAELE];
        a.cb.fuelle(&mut warm);
        assert!(a.tele.decks[0].laeuft.load(Ordering::Relaxed));
        assert!(warm.iter().any(|s| s.abs() > 0.01));
    }

    #[test]
    fn stop_und_marke_umgehen_vollen_ring_und_vollen_muell_ohne_callback_drop() {
        let mut a = prioritaetsaufbau();
        deck_direkt_starten(&mut a);
        muell_und_parkplatz_fuellen(&mut a);
        let quelle = track(100_000);
        assert_eq!(
            a.kern
                .sende(AudioBefehl::DeckLade(DeckId::A, Arc::clone(&quelle)), 1),
            Some(true)
        );
        assert_eq!(
            a.kern.sende_alle(
                vec![
                    AudioBefehl::DeckPlay(DeckId::A),
                    AudioBefehl::DeckTransportMarke(DeckId::A, 7)
                ],
                2
            ),
            Some(true)
        );
        assert_eq!(
            a.kern.sende(AudioBefehl::DeckSuche(DeckId::A, 20_000), 3),
            Some(true)
        );
        while a.kern.sende(AudioBefehl::PegelZuruecksetzen, 3) == Some(true) {}
        assert_eq!(a.cb.befehle.slots(), 64, "wirklich voller normaler Ring");
        assert_eq!(
            a.kern.sende_alle(
                vec![
                    AudioBefehl::DeckStop(DeckId::A),
                    AudioBefehl::DeckTransportMarke(DeckId::A, 9)
                ],
                4
            ),
            Some(true)
        );
        let mut block = [0.0; 1024 * KANAELE];
        crate::haufenzaehler::nullen();
        a.cb.fuelle(&mut block);
        let allokationen = crate::haufenzaehler::rufe();
        let freigaben = crate::haufenzaehler::freigegeben();
        assert_eq!(allokationen, 0);
        assert_eq!(
            freigaben, 0,
            "auch gestauter Arc-/Box-Besitz bleibt gebunden"
        );
        assert_eq!(
            a.tele.decks[0].transport_angewendet.load(Ordering::Acquire),
            9
        );
        assert!(!a.tele.decks[0].laeuft.load(Ordering::Relaxed));
        let messung = a.tele.decks[0]
            .transport_messung
            .lies()
            .expect("nummergebundene Messung");
        assert_eq!(messung.nummer, 9);
        assert!(messung.bedien_ms.is_finite() && messung.bedien_ms >= 0.0);
        assert_eq!(a.cb.befehle.slots(), 64);
        assert_eq!(Arc::strong_count(&quelle), 2, "Lade-Arc blieb im Ring");
        while a.muell.pop().is_ok() {}
        drop(a.cb.parkplatz.take());
        for _ in 0..3 {
            a.cb.fuelle(&mut block);
        }
        assert!(
            !a.tele.decks[0].laeuft.load(Ordering::Relaxed),
            "altes Play darf nicht starten"
        );
        assert_eq!(
            a.tele.decks[0].position.load(Ordering::Relaxed),
            0,
            "alter Sprung darf nicht gewinnen"
        );
        assert_eq!(
            a.tele.decks[0].transport_angewendet.load(Ordering::Acquire),
            9,
            "alte Marke darf nicht quittieren"
        );
        assert_eq!(Arc::strong_count(&quelle), 2, "Quelle liegt jetzt im Deck");
        assert_eq!(
            a.kern.sende_alle(
                vec![
                    AudioBefehl::DeckPlay(DeckId::A),
                    AudioBefehl::DeckTransportMarke(DeckId::A, 10)
                ],
                5
            ),
            Some(true)
        );
        a.cb.fuelle(&mut block);
        assert!(a.tele.decks[0].laeuft.load(Ordering::Relaxed));
        assert_eq!(
            a.tele.decks[0].transport_angewendet.load(Ordering::Acquire),
            10
        );
        assert!(
            block.iter().any(|s| s.abs() > 0.01),
            "neueres Play erzeugt echtes PCM"
        );
    }

    /// Der Cue-Rücksprung an einen Punkt überholt einen gestauten Ring wie `DeckStop`: Halt, Sprung und Marke in
    /// einem Block, ältere Play- und Suchbefehle entfallen. Läge `DeckStopBei` im normalen Ring hinter dem
    /// blockierten Kopf, liefe das Deck weiter, und Marke 9 fehlte.
    #[test]
    fn cue_ruecksprung_an_einen_punkt_ueberholt_den_gestauten_ring() {
        let mut a = prioritaetsaufbau();
        deck_direkt_starten(&mut a);
        muell_und_parkplatz_fuellen(&mut a);
        let quelle = track(100_000);
        assert_eq!(
            a.kern
                .sende(AudioBefehl::DeckLade(DeckId::B, Arc::clone(&quelle)), 1),
            Some(true)
        );
        assert_eq!(
            a.kern.sende_alle(
                vec![
                    AudioBefehl::DeckPlay(DeckId::A),
                    AudioBefehl::DeckTransportMarke(DeckId::A, 7)
                ],
                2
            ),
            Some(true)
        );
        assert_eq!(
            a.kern.sende(AudioBefehl::DeckSuche(DeckId::A, 40_000), 3),
            Some(true)
        );
        while a.kern.sende(AudioBefehl::PegelZuruecksetzen, 3) == Some(true) {}
        assert_eq!(a.cb.befehle.slots(), 64, "wirklich voller normaler Ring");
        assert_eq!(
            a.kern.sende_alle(
                vec![
                    AudioBefehl::DeckStopBei(DeckId::A, 12_000),
                    AudioBefehl::DeckTransportMarke(DeckId::A, 9)
                ],
                4
            ),
            Some(true)
        );
        let mut block = [0.0; 1024 * KANAELE];
        crate::haufenzaehler::nullen();
        a.cb.fuelle(&mut block);
        assert_eq!(crate::haufenzaehler::rufe(), 0);
        assert_eq!(crate::haufenzaehler::freigegeben(), 0);
        assert_eq!(
            a.tele.decks[0].transport_angewendet.load(Ordering::Acquire),
            9,
            "Rücksprung und Marke in einem Block, trotz gestautem Ring"
        );
        assert!(!a.tele.decks[0].laeuft.load(Ordering::Relaxed));
        assert_eq!(a.tele.decks[0].position.load(Ordering::Relaxed), 12_000);
        // Ring frei: Das alte Play und der alte Sprung entfallen, die Ladung von Deck B kommt an.
        while a.muell.pop().is_ok() {}
        drop(a.cb.parkplatz.take());
        for _ in 0..3 {
            a.cb.fuelle(&mut block);
        }
        assert!(
            !a.tele.decks[0].laeuft.load(Ordering::Relaxed),
            "altes Play darf nicht starten"
        );
        assert_eq!(
            a.tele.decks[0].position.load(Ordering::Relaxed),
            12_000,
            "alter Sprung darf nicht gewinnen"
        );
        assert_eq!(
            a.tele.decks[0].transport_angewendet.load(Ordering::Acquire),
            9
        );
        assert_eq!(
            Arc::strong_count(&quelle),
            2,
            "Quelle liegt jetzt in Deck B"
        );
    }

    #[test]
    fn prioritaet_voll_lehnt_stopmarke_ganz_ab_und_arbeitet_hoechstens_32_ab() {
        let mut a = prioritaetsaufbau();
        for n in 1..=super::super::transport::PRIORITAETSPLAETZE as u64 {
            assert_eq!(
                a.kern.sende_alle(
                    vec![
                        AudioBefehl::DeckStop(DeckId::A),
                        AudioBefehl::DeckTransportMarke(DeckId::A, n)
                    ],
                    1
                ),
                Some(true)
            );
        }
        assert_eq!(
            a.kern.sende_alle(
                vec![
                    AudioBefehl::DeckPause(DeckId::A),
                    AudioBefehl::DeckTransportMarke(DeckId::A, 999)
                ],
                1
            ),
            Some(false)
        );
        assert_eq!(a.cb.befehle.slots(), 0, "kein Teilpaket in normalem Ring");
        let mut block = [0.0; 1024 * KANAELE];
        a.cb.fuelle(&mut block);
        assert_eq!(
            a.tele.decks[0].transport_angewendet.load(Ordering::Acquire),
            32
        );
        a.cb.fuelle(&mut block);
        assert_eq!(
            a.tele.decks[0].transport_angewendet.load(Ordering::Acquire),
            64
        );
        a.cb.fuelle(&mut block);
        assert_eq!(
            a.tele.decks[0].transport_angewendet.load(Ordering::Acquire),
            64,
            "abgelehnte Nummer 999 niemals sichtbar"
        );
    }

    #[test]
    fn neueres_play_hinter_gestauter_quelle_bleibt_gueltig() {
        let mut a = prioritaetsaufbau();
        deck_direkt_starten(&mut a);
        muell_und_parkplatz_fuellen(&mut a);
        assert_eq!(
            a.kern
                .sende(AudioBefehl::DeckLade(DeckId::A, track(100_000)), 1),
            Some(true)
        );
        assert_eq!(
            a.kern.sende(AudioBefehl::DeckPlay(DeckId::A), 2),
            Some(true)
        );
        assert_eq!(
            a.kern.sende_alle(
                vec![
                    AudioBefehl::DeckStop(DeckId::A),
                    AudioBefehl::DeckTransportMarke(DeckId::A, 20)
                ],
                3
            ),
            Some(true)
        );
        assert_eq!(
            a.kern.sende_alle(
                vec![
                    AudioBefehl::DeckPlay(DeckId::A),
                    AudioBefehl::DeckTransportMarke(DeckId::A, 21)
                ],
                4
            ),
            Some(true)
        );
        let mut block = [0.0; 1024 * KANAELE];
        a.cb.fuelle(&mut block);
        assert!(!a.tele.decks[0].laeuft.load(Ordering::Relaxed));
        assert_eq!(
            a.tele.decks[0].transport_angewendet.load(Ordering::Acquire),
            20
        );
        while a.muell.pop().is_ok() {}
        drop(a.cb.parkplatz.take());
        a.cb.fuelle(&mut block);
        assert!(a.tele.decks[0].laeuft.load(Ordering::Relaxed));
        assert_eq!(
            a.tele.decks[0].transport_angewendet.load(Ordering::Acquire),
            21
        );
        assert!(block.iter().any(|s| s.abs() > 0.01));
    }

    fn preview_b(wert: f32) -> Box<super::super::DateivorschauSpieler> {
        let t = Arc::new(TrackPuffer::fuer_test(
            vec![wert; 100_000 * 2].into_boxed_slice(),
            2,
            48_000,
            100_000,
        ));
        Box::new(super::super::DateivorschauSpieler::neu(t, 48_000).unwrap())
    }
    #[test]
    fn vorhoerstop_umgeht_muellstau_und_altes_pcm_startergebnis() {
        let mut a = prioritaetsaufbau();
        deck_direkt_starten(&mut a);
        let laufend = preview_b(-0.25);
        let stand = laufend.status();
        assert!(
            a.cb.mixer
                .befehl(AudioBefehl::DateivorschauSetzen(Some(laufend)))
                .is_none()
        );
        let alt = a.kern.reserviere_planauftrag().unwrap();
        let veraltet = preview_b(-0.5);
        let altstand = veraltet.status();
        muell_und_parkplatz_fuellen(&mut a);
        assert!(a.kern.vorschau_setzen(Some(veraltet), alt));
        while a.kern.sende(AudioBefehl::PegelZuruecksetzen, 0) == Some(true) {}
        assert_eq!(a.cb.befehle.slots(), 64);
        let stop = a.kern.vorschau_sperren().unwrap();
        assert!(stop > alt);
        let mut pcm = [0.0; 1024 * KANAELE];
        crate::haufenzaehler::nullen();
        a.cb.fuelle(&mut pcm);
        let allokationen = crate::haufenzaehler::rufe();
        let freigaben = crate::haufenzaehler::freigegeben();
        assert_eq!((allokationen, freigaben), (0, 0));
        assert!(!stand.ausgabe_aktiv());
        assert!(
            pcm.iter().any(|s| *s > 0.01),
            "Live wird im Stopblock wieder ausgegeben"
        );
        assert_eq!(a.cb.befehle.slots(), 64, "Besitz wartet am Müllstau");
        while a.muell.pop().is_ok() {}
        drop(a.cb.parkplatz.take());
        for _ in 0..3 {
            a.cb.fuelle(&mut pcm);
        }
        assert!(
            !altstand.ausgabe_aktiv(),
            "alter Worker darf nicht wieder starten"
        );
        assert!(pcm.iter().any(|s| *s > 0.01));
        assert!(matches!(a.muell.pop(), Ok(Abfall::Dateivorschau(_))));
    }
    #[test]
    fn neueste_vorschau_bleibt_trotz_spaetem_altem_worker_und_stopcleanup() {
        let mut a = prioritaetsaufbau();
        let alt = a.kern.reserviere_planauftrag().unwrap();
        let stop = a.kern.vorschau_sperren().unwrap();
        let neu = a.kern.reserviere_planauftrag().unwrap();
        let spieler = preview_b(-0.125);
        let stand = spieler.status();
        assert!(a.kern.vorschau_setzen(Some(spieler), neu));
        let alter = preview_b(0.75);
        let altstand = alter.status();
        assert!(a.kern.vorschau_setzen(Some(alter), alt));
        assert!(a.kern.vorschau_setzen(None, stop));
        let mut pcm = [0.0; 1024 * KANAELE];
        crate::haufenzaehler::nullen();
        a.cb.fuelle(&mut pcm);
        let allokationen = crate::haufenzaehler::rufe();
        let freigaben = crate::haufenzaehler::freigegeben();
        assert_eq!((allokationen, freigaben), (0, 0));
        assert!(stand.ausgabe_aktiv());
        assert!(!altstand.ausgabe_aktiv());
        assert!(
            pcm.iter().all(|x| x.to_bits() == (-0.125f32).to_bits()),
            "keine alte Quelle und kein zweiter Master"
        );
        assert_eq!(a.cb.vorschau_nummer, neu);
        assert!(matches!(a.muell.pop(), Ok(Abfall::Dateivorschau(_))));
    }

    #[test]
    fn sechzehn_deckpads_warten_ohne_heap_und_gehen_beim_abbau_vollstaendig_in_den_abfall() {
        use crate::commands::{SeqBefehl, Seqadresse};
        use crate::haufenzaehler;
        let mut a = aufbau();
        let mut aus = [0.0f32; 128];
        for deck in [DeckId::A, DeckId::B] {
            a.sender
                .push(AudioBefehl::SeqDeckSetzen(
                    deck,
                    Some(Box::new(crate::audio::Sequenzer::neu(SR))),
                ))
                .unwrap();
        }
        a.sender
            .push(
                SeqBefehl::Spurspeicher(Box::new(crate::audio::Spurspeicher::roh(16)), 16)
                    .an(Seqadresse::Deck(DeckId::A)),
            )
            .unwrap();
        for i in 0..16 {
            a.sender
                .push(
                    SeqBefehl::Clip(crate::audio::Stimme::von_index(i), Some(track(4_096)))
                        .an(Seqadresse::Deck(DeckId::A)),
                )
                .unwrap();
        }
        a.cb.fuelle(&mut aus);
        while a.muell_rx.pop().is_ok() {}
        assert_eq!(
            a.tele.decks[0].sequenzer.stimmen.load(Ordering::Relaxed),
            16
        );
        assert_eq!(
            a.tele.decks[0].sequenzer.clips.load(Ordering::Relaxed),
            0xffff
        );

        // Beide tatsächlichen Entsorgungsplätze voll: Keine Nutzlast darf aus dem Ring fallen.
        for _ in 0..MUELL_KAPAZITAET {
            assert!(a.cb.muell.push(Abfall::Track(track(32))).is_ok());
        }
        a.cb.parkplatz = Some(Abfall::Track(track(32)));
        let adresse = Seqadresse::Deck(DeckId::A);
        a.sender
            .push(
                SeqBefehl::Clip(crate::audio::Stimme::von_index(15), Some(track(8_192)))
                    .an(adresse),
            )
            .unwrap();
        a.sender
            .push(AudioBefehl::SeqDeckSetzen(DeckId::A, None))
            .unwrap();
        // Bereits wartende Pakete bleiben auch nach Deckabbau Besitz und dürfen nicht lokal droppen.
        a.sender
            .push(
                SeqBefehl::Clip(crate::audio::Stimme::von_index(15), Some(track(16_384)))
                    .an(adresse),
            )
            .unwrap();
        a.sender
            .push(
                SeqBefehl::Spurspeicher(Box::new(crate::audio::Spurspeicher::roh(16)), 16)
                    .an(adresse),
            )
            .unwrap();
        let freie_senderplaetze = a.sender.slots();
        haufenzaehler::nullen();
        a.cb.fuelle(&mut aus);
        let warten_allokation = haufenzaehler::gezaehlt();
        let warten_freigabe = haufenzaehler::freigegeben();
        assert_eq!((warten_allokation, warten_freigabe), (0, 0));
        assert_eq!(
            a.sender.slots(),
            freie_senderplaetze,
            "Besitzpakete warten vor dem pop"
        );
        assert!(a.tele.decks[0].sequenzer.vorhanden.load(Ordering::Acquire));

        // Freigabe geschieht ausdrücklich auf dem Steuerpfad dieses Tests.
        while a.muell_rx.pop().is_ok() {}
        drop(a.cb.parkplatz.take());
        haufenzaehler::nullen();
        a.cb.fuelle(&mut aus);
        let uebernahme_allokation = haufenzaehler::gezaehlt();
        let uebernahme_freigabe = haufenzaehler::freigegeben();
        assert_eq!((uebernahme_allokation, uebernahme_freigabe), (0, 0));
        assert!(!a.tele.decks[0].sequenzer.vorhanden.load(Ordering::Acquire));
        assert!(a.tele.decks[1].sequenzer.vorhanden.load(Ordering::Acquire));
        assert_eq!(a.tele.seq_stimmen.load(Ordering::Relaxed), 4);
        assert_eq!(a.tele.decks[1].sequenzer.stimmen.load(Ordering::Relaxed), 4);
        assert_eq!(
            a.sender.slots(),
            64,
            "Alle vier wartenden Pakete wurden bearbeitet"
        );

        let mut tracks = 0;
        let mut sequenzer = 0;
        let mut spuren = 0;
        haufenzaehler::nullen();
        while let Ok(abfall) = a.muell_rx.pop() {
            match &abfall {
                Abfall::Track(_) => tracks += 1,
                Abfall::Sequenzer(_) => sequenzer += 1,
                Abfall::Spuren(_) => spuren += 1,
                _ => panic!("Unerwarteter Samplerabfall"),
            }
            drop(abfall);
        }
        let echt_freigegeben = haufenzaehler::freigegeben();
        assert_eq!((tracks, sequenzer, spuren), (2, 1, 1));
        assert!(
            echt_freigegeben > 16 * 4_096 * 2 * size_of::<f32>() as u64,
            "Kontrolle: alle großen allein gehaltenen Puffer fallen jetzt außerhalb des Callbacks"
        );
    }
    fn schnittblock(r: &mut super::super::schnitt::RendererSeite, ab: u64, epoche: u32, wert: f32) {
        let mut b = r.leer.pop().unwrap();
        b.ab = ab;
        b.epoche = epoche;
        b.len = super::super::schnitt::BLOCK_FRAMES;
        b.daten.fill(wert);
        r.voll.push(b).ok().unwrap();
    }
    #[test]
    fn schnittquittung_beweist_blockanwendung_und_nicht_neue_pcm_epoche() {
        let mut a = prioritaetsaufbau();
        let (mut r, spieler) = super::super::schnitt::ringe();
        a.cb.mixer.verbinde_schnitt(spieler);
        schnittblock(&mut r, 0, 1, 0.25);
        let erste = a
            .kern
            .sende_schnitt(
                vec![
                    AudioBefehl::SchnittEpoche(1, 0),
                    AudioBefehl::SchnittFrames(4096),
                    AudioBefehl::SchnittPlay(true),
                ],
                0,
            )
            .unwrap();
        assert_eq!(
            r.stand.befehl_angewendet.load(Ordering::Acquire),
            0,
            "Queueannahme ist noch keine Callbackanwendung"
        );
        let mut aus = [0.0; 480 * KANAELE];
        a.cb.fuelle(&mut aus);
        assert_eq!(r.stand.befehl_angewendet.load(Ordering::Acquire), erste);
        assert_eq!(r.stand.epoche_gespielt.load(Ordering::Relaxed), 1);
        assert!(
            aus.iter().any(|x| x.abs() > 0.1),
            "wirkliche erste PCM-Quelle muss klingen"
        );
        schnittblock(&mut r, 2048, 2, 0.75);
        r.stand.epoche_vorbereitet.store(2, Ordering::Release);
        let zweite = a
            .kern
            .sende_schnitt(
                vec![
                    AudioBefehl::SchnittEpoche(2, 2048),
                    AudioBefehl::SchnittFrames(4096),
                ],
                100,
            )
            .unwrap();
        assert_ne!(zweite, erste);
        assert_eq!(r.stand.befehl_angewendet.load(Ordering::Acquire), erste);
        a.cb.fuelle(&mut aus);
        assert_eq!(r.stand.befehl_angewendet.load(Ordering::Acquire), zweite);
        assert_eq!(
            r.stand.epoche.load(Ordering::Relaxed),
            2,
            "neue Epoche ist dem Callback bekannt"
        );
        assert_eq!(
            r.stand.epoche_gespielt.load(Ordering::Relaxed),
            1,
            "die alte Quelle spielt bis zur wirklichen Wechselstelle"
        );
        assert_eq!(
            r.stand.epoche_vorbereitet.load(Ordering::Acquire),
            2,
            "Kontrolle: vorbereitet meldet fälschlich schon Pack B"
        );
        for _ in 0..4 {
            a.cb.fuelle(&mut aus);
        }
        assert_eq!(r.stand.epoche_gespielt.load(Ordering::Relaxed), 2);
        assert!(
            aus.iter().any(|x| x.abs() > 0.5),
            "wirkliche zweite PCM-Quelle muss klingen"
        );
    }
    #[test]
    fn priorisierter_schnittstop_bestaetigt_keinen_blockierten_pack() {
        let mut a = prioritaetsaufbau();
        let (mut r, spieler) = super::super::schnitt::ringe();
        a.cb.mixer.verbinde_schnitt(spieler);
        schnittblock(&mut r, 0, 1, 0.25);
        let erste = a
            .kern
            .sende_schnitt(
                vec![
                    AudioBefehl::SchnittEpoche(1, 0),
                    AudioBefehl::SchnittFrames(4096),
                    AudioBefehl::SchnittPlay(true),
                ],
                0,
            )
            .unwrap();
        let mut aus = [0.0; 480 * KANAELE];
        a.cb.fuelle(&mut aus);
        assert_eq!(r.stand.befehl_angewendet.load(Ordering::Acquire), erste);
        muell_und_parkplatz_fuellen(&mut a);
        assert_eq!(
            a.kern
                .sende(AudioBefehl::DeckLade(DeckId::A, track(4096)), 3),
            Some(true)
        );
        let pack = a
            .kern
            .sende_schnitt(
                vec![
                    AudioBefehl::SchnittEpoche(2, 2048),
                    AudioBefehl::SchnittFrames(4096),
                ],
                5,
            )
            .unwrap();
        r.stand.epoche_vorbereitet.store(2, Ordering::Release);
        let stop = a
            .kern
            .sende_schnitt(vec![AudioBefehl::SchnittPlay(false)], 9)
            .unwrap();
        assert!(stop > pack);
        a.cb.fuelle(&mut aus);
        assert_eq!(r.stand.befehl_angewendet.load(Ordering::Acquire), stop);
        assert!(!r.stand.laeuft.load(Ordering::Relaxed));
        assert_eq!(
            r.stand.epoche.load(Ordering::Relaxed),
            1,
            "Pack B wartet unverändert hinter der Entsorgung"
        );
        assert_eq!(
            r.stand.epoche_gespielt.load(Ordering::Relaxed),
            1,
            "Stop bestätigt nicht die nie gelesene zweite PCM-Quelle"
        );
        assert_eq!(
            a.muell.slots(),
            MUELL_KAPAZITAET,
            "Callback räumt keinen Besitz unsicher"
        );
    }

    /// Ein priorisierter Halt darf einen noch wartenden Sprung eines früheren Pakets nicht verwerfen. Der
    /// Steuerpfad hat Renderer und Epoche schon bei der Annahme auf die neue Epoche gestellt; verwirft der
    /// Callback den Sprung, steht der Spieler auf der alten Epoche, und ein Play ohne Sprung findet keine Blöcke.
    /// Richtig ist: stehen an der neuen Stelle, mit der neuen Epoche.
    #[test]
    fn priorisierter_halt_verwirft_keinen_wartenden_schnittsprung() {
        let mut a = prioritaetsaufbau();
        let (mut r, spieler) = super::super::schnitt::ringe();
        a.cb.mixer.verbinde_schnitt(spieler);
        schnittblock(&mut r, 0, 1, 0.25);
        let erste = a
            .kern
            .sende_schnitt(
                vec![
                    AudioBefehl::SchnittEpoche(1, 0),
                    AudioBefehl::SchnittFrames(65_536),
                    AudioBefehl::SchnittPlay(true),
                ],
                0,
            )
            .unwrap();
        let mut aus = [0.0; 480 * KANAELE];
        a.cb.fuelle(&mut aus);
        assert_eq!(r.stand.befehl_angewendet.load(Ordering::Acquire), erste);
        assert_eq!(r.stand.epoche.load(Ordering::Relaxed), 1);
        assert!(r.stand.laeuft.load(Ordering::Relaxed));
        // Das frühere Paket (wie `schnitt_scrub`): Sprung mit Epoche 8 und Play, beide im normalen Ring.
        let sprung = a
            .kern
            .sende_schnitt(
                vec![
                    AudioBefehl::SchnittSpringen(8_192, 8),
                    AudioBefehl::SchnittPlay(true),
                ],
                5,
            )
            .unwrap();
        // Der Halt geht über die Prioritätsspur, bevor der Callback das Paket abgeholt hat.
        let halt = a
            .kern
            .sende_schnitt(vec![AudioBefehl::SchnittPlay(false)], 9)
            .unwrap();
        assert!(halt > sprung);
        schnittblock(&mut r, 8_192, 8, 0.75);
        r.stand.epoche_vorbereitet.store(8, Ordering::Release);
        for _ in 0..8 {
            a.cb.fuelle(&mut aus);
        }
        assert_eq!(r.stand.befehl_angewendet.load(Ordering::Acquire), halt);
        assert!(
            !r.stand.laeuft.load(Ordering::Relaxed),
            "der Halt gilt: das Play des früheren Pakets entfällt"
        );
        assert_eq!(
            r.stand.epoche.load(Ordering::Relaxed),
            8,
            "der wartende Sprung des früheren Pakets ist angewandt, nicht verworfen"
        );
        assert_eq!(
            r.stand.pos.load(Ordering::Relaxed),
            8_192,
            "der Spieler steht an der neuen Stelle"
        );
        // Ein Play ohne Sprung findet jetzt die Blöcke der neuen Epoche. Der pausierte Spieler hält keinen Block
        // (`gib_aktuellen_zurueck`); der Renderer legt ihn für die Epoche, die er kennt, wieder ab — hier der Test.
        schnittblock(&mut r, 8_192, 8, 0.75);
        a.kern
            .sende_schnitt(vec![AudioBefehl::SchnittPlay(true)], 13)
            .unwrap();
        for _ in 0..4 {
            a.cb.fuelle(&mut aus);
        }
        assert_eq!(r.stand.epoche_gespielt.load(Ordering::Relaxed), 8);
        assert!(
            aus.iter().any(|x| x.abs() > 0.5),
            "das Play nach dem Halt klingt aus der neuen Epoche"
        );
    }

    #[test]
    fn sprung_hinter_blockiertem_pack_bestaetigt_erst_tatsaechliche_pcm_epoche() {
        use crate::haufenzaehler;
        let mut a = prioritaetsaufbau();
        let (mut r, spieler) = super::super::schnitt::ringe();
        a.cb.mixer.verbinde_schnitt(spieler);
        schnittblock(&mut r, 0, 1, 0.25);
        let erste = a
            .kern
            .sende_schnitt(
                vec![
                    AudioBefehl::SchnittEpoche(1, 0),
                    AudioBefehl::SchnittFrames(8192),
                    AudioBefehl::SchnittPlay(true),
                ],
                0,
            )
            .unwrap();
        let mut aus = [0.0; 480 * KANAELE];
        a.cb.fuelle(&mut aus);
        assert_eq!(r.stand.befehl_angewendet.load(Ordering::Acquire), erste);
        assert_eq!(r.stand.epoche_gespielt.load(Ordering::Relaxed), 1);
        assert!(aus.iter().any(|x| *x > 0.1));

        // Ein echter Besitzer am FIFO-Kopf haelt das neue Pack und den folgenden Seek auf.
        // Der fertige B-Block allein darf weder dessen Annahme noch den neuen Sprung bestaetigen.
        muell_und_parkplatz_fuellen(&mut a);
        assert_eq!(
            a.kern
                .sende(AudioBefehl::DeckLade(DeckId::A, track(4096)), 3),
            Some(true)
        );
        schnittblock(&mut r, 2048, 2, 0.75);
        r.stand.epoche_vorbereitet.store(2, Ordering::Release);
        let pack = a
            .kern
            .sende_schnitt(
                vec![
                    AudioBefehl::SchnittEpoche(2, 2048),
                    AudioBefehl::SchnittFrames(8192),
                ],
                5,
            )
            .unwrap();
        let sprung = a
            .kern
            .sende_schnitt(vec![AudioBefehl::SchnittSpringen(3072, 3)], 7)
            .unwrap();
        assert!(erste < pack && pack < sprung);
        haufenzaehler::nullen();
        a.cb.fuelle(&mut aus);
        let warten_allokation = haufenzaehler::gezaehlt();
        let warten_freigabe = haufenzaehler::freigegeben();
        assert_eq!((warten_allokation, warten_freigabe), (0, 0));
        assert_eq!(
            r.stand.befehl_angewendet.load(Ordering::Acquire),
            erste,
            "angenommener Pack/Seek warten wirklich vor der Callbackanwendung"
        );
        assert_eq!(r.stand.epoche.load(Ordering::Relaxed), 1);
        assert_eq!(r.stand.epoche_gespielt.load(Ordering::Relaxed), 1);
        assert_eq!(
            r.stand.epoche_vorbereitet.load(Ordering::Acquire),
            2,
            "negative Kontrolle: Fertigmeldung kennt B schon, PCM kommt noch aus A"
        );
        assert!(aus.iter().any(|x| *x > 0.1));
        assert!(r.stand.pos.load(Ordering::Relaxed) < 3072);

        // Entsorgen ausschliesslich hier auf dem Steuerpfad; danach wird der echte Seek-Befehl
        // angewendet. Ohne einen C-Block darf der Ticketstand weiterhin kein C-PCM behaupten.
        while a.muell.pop().is_ok() {}
        drop(a.cb.parkplatz.take());
        haufenzaehler::nullen();
        a.cb.fuelle(&mut aus);
        let uebernahme_allokation = haufenzaehler::gezaehlt();
        let uebernahme_freigabe = haufenzaehler::freigegeben();
        assert_eq!((uebernahme_allokation, uebernahme_freigabe), (0, 0));
        assert_eq!(
            r.stand.befehl_angewendet.load(Ordering::Acquire),
            sprung,
            "nur jetzt ist die Queueannahme des Seek zur Blockanwendung geworden"
        );
        assert_eq!(
            r.stand.epoche_gespielt.load(Ordering::Relaxed),
            1,
            "derselbe neue Seek-Ticketstand bleibt bei tatsaechlich alter PCM-Quelle"
        );
        assert!(aus.iter().any(|x| *x > 0.1));
        assert!(r.stand.pos.load(Ordering::Relaxed) < 3072);

        // Die dritte Epoche ist akustisch vom positiven A/B unterscheidbar und wird erst hier
        // resident. Gleicher Callback, gleiche Quittung: die PCM-Epoche darf erst beim Lesen wechseln.
        schnittblock(&mut r, 3072, 3, -0.75);
        r.stand.epoche_vorbereitet.store(3, Ordering::Release);
        assert_eq!(r.stand.epoche_gespielt.load(Ordering::Relaxed), 1);
        let mut neue_pcm_deutlich = false;
        for _ in 0..20 {
            haufenzaehler::nullen();
            a.cb.fuelle(&mut aus);
            let lesen_allokation = haufenzaehler::gezaehlt();
            let lesen_freigabe = haufenzaehler::freigegeben();
            assert_eq!((lesen_allokation, lesen_freigabe), (0, 0));
            assert_eq!(r.stand.befehl_angewendet.load(Ordering::Acquire), sprung);
            if aus.iter().any(|x| *x < -0.5) {
                assert_eq!(
                    r.stand.epoche_gespielt.load(Ordering::Relaxed),
                    3,
                    "neue negative PCM wurde vom echten Mixer gelesen"
                );
                neue_pcm_deutlich = true;
                break;
            }
        }
        assert!(
            neue_pcm_deutlich,
            "Seek muss innerhalb begrenzter wirklicher Callbackbloecke C-PCM lesen"
        );
        assert_eq!(r.stand.epoche.load(Ordering::Relaxed), 3);
        assert!(r.stand.pos.load(Ordering::Relaxed) >= 3072);
    }

    /// Gegenorakel: Selbst starkes Flag-Abschalten ohne Abschlussgrenze
    /// verliert den angenommenen Frame und uebertraegt ihn in den naechsten Take.
    /// Positivfall: gleicher echter Callback/Ring/Writer mit gewartetem Austritt.
    #[test]
    fn master_record_stop_grenze_verhindert_verlust_und_take_transfer() {
        use std::sync::mpsc;
        use std::time::{Duration, Instant};
        for mit_grenze in [false, true] {
            let ordner = crate::testordner::Testordner::neu("master-stoprand");
            let erste = ordner.join("erster.wav");
            let zweite = ordner.join("zweiter.wav");
            let (mut producer, consumer) = RingBuffer::<f32>::new(8);
            let an = Arc::new(AtomicBool::new(true));
            let verlust = Arc::new(AtomicU64::new(0));
            let grenze = Arc::new(AufnahmeGrenze::default());
            let (rueck_tx, rueck_rx) = mpsc::channel();
            let recorder =
                crate::aufnahme::Aufnahme::starte(&erste, 48_000, 2, consumer, rueck_tx.clone())
                    .expect("echter erster Writer");
            let (ein_tx, ein_rx) = mpsc::channel();
            let (weiter_tx, weiter_rx) = mpsc::channel();
            let cb_an = Arc::clone(&an);
            let cb_verlust = Arc::clone(&verlust);
            let cb_grenze = Arc::clone(&grenze);
            let callback = std::thread::spawn(move || {
                nimm_auf_mit_eintritt(
                    &mut producer,
                    &cb_an,
                    &cb_verlust,
                    &[0.25, -0.5],
                    2,
                    &cb_grenze,
                    || {
                        ein_tx.send(()).unwrap();
                        weiter_rx.recv_timeout(Duration::from_secs(10)).unwrap();
                    },
                );
                // Neuer Eintritt nach dem echten Stopfalse schreibt nichts.
                nimm_auf_mit_eintritt(
                    &mut producer,
                    &cb_an,
                    &cb_verlust,
                    &[0.75, -0.75],
                    2,
                    &cb_grenze,
                    || panic!("nach Stop kein altes true mehr"),
                );
                producer
            });
            ein_rx.recv_timeout(Duration::from_secs(10)).unwrap();
            grenze.schalte_ab(&an);
            assert!(!grenze.warte_auf_ruhe(Instant::now()));
            if mit_grenze {
                let stop_grenze = Arc::clone(&grenze);
                let (fertig_tx, fertig_rx) = mpsc::channel();
                let stop = std::thread::spawn(move || {
                    assert!(stop_grenze.warte_auf_ruhe(Instant::now() + Duration::from_secs(10)));
                    recorder
                        .beende()
                        .expect("Writer nach letztem Ringpush beenden");
                    fertig_tx.send(()).unwrap();
                });
                assert!(matches!(
                    fertig_rx.try_recv(),
                    Err(mpsc::TryRecvError::Empty)
                ));
                weiter_tx.send(()).unwrap();
                callback.join().unwrap();
                stop.join().unwrap();
                fertig_rx.recv_timeout(Duration::from_secs(10)).unwrap();
            } else {
                // Die Reihenfolge ohne Abschlussgrenze, am echten Writer. SeqCst allein beseitigt
                // die Lebenszeitluecke nicht: der Abgriff hat true schon gelesen.
                recorder
                    .beende()
                    .expect("alter leerer Writer wird zu frueh beendet");
                assert_eq!(std::fs::read(&erste).unwrap().len(), 44);
                weiter_tx.send(()).unwrap();
                callback.join().unwrap();
            }
            assert!(grenze.warte_auf_ruhe(Instant::now()));
            let consumer = rueck_rx.recv_timeout(Duration::from_secs(10)).unwrap();
            assert_eq!(consumer.slots(), if mit_grenze { 0 } else { 2 });
            assert_eq!(
                verlust.load(Ordering::Relaxed),
                0,
                "kein Ringmangel: der Verlust ist null"
            );
            let wav = std::fs::read(&erste).unwrap();
            assert_eq!(wav.len(), if mit_grenze { 52 } else { 44 });
            if mit_grenze {
                assert_eq!(&wav[44..48], &0.25f32.to_le_bytes());
                assert_eq!(&wav[48..52], &(-0.5f32).to_le_bytes());
            }
            let neu =
                crate::aufnahme::Aufnahme::starte(&zweite, 48_000, 2, consumer, rueck_tx).unwrap();
            neu.beende().unwrap();
            let danach = std::fs::read(&zweite).unwrap();
            assert_eq!(danach.len(), if mit_grenze { 44 } else { 52 });
            if !mit_grenze {
                assert_eq!(&danach[44..48], &0.25f32.to_le_bytes());
                assert_eq!(&danach[48..52], &(-0.5f32).to_le_bytes());
            }
        }
    }

    #[test]
    fn master_aufnahme_wache_alloziert_und_entsorgt_nichts() {
        let (mut sender, mut empfaenger) = RingBuffer::<f32>::new(8);
        let an = AtomicBool::new(true);
        let verlust = AtomicU64::new(0);
        let grenze = AufnahmeGrenze::default();
        crate::haufenzaehler::nullen();
        super::nimm_auf(&mut sender, &an, &verlust, &[0.25, -0.5], 2, &grenze);
        grenze.schalte_ab(&an);
        super::nimm_auf(&mut sender, &an, &verlust, &[0.5, -0.25], 2, &grenze);
        let allokationen = crate::haufenzaehler::gezaehlt();
        let freigaben = crate::haufenzaehler::freigegeben();
        assert_eq!(allokationen, 0);
        assert_eq!(freigaben, 0);
        assert_eq!(empfaenger.pop().unwrap(), 0.25);
        assert_eq!(empfaenger.pop().unwrap(), -0.5);
        assert!(empfaenger.pop().is_err());
    }
    #[test]
    fn periodenbeleg_nimmt_echten_pcm_slice_bei_wechselnden_blockgroessen_ohne_heap() {
        let mut a = prioritaetsaufbau();
        a.cb = a.cb.mit_regler_profil(7, 48_000);
        assert!(a.kern.reglermessung_beginnen(7));
        let (ok, _) = a
            .kern
            .sende_mit_beleg(AudioBefehl::DeckGainDb(DeckId::A, -3.0), 1)
            .unwrap();
        assert!(ok);
        let mut gross = [0.0; 480 * KANAELE];
        crate::haufenzaehler::nullen();
        a.cb.fuelle(&mut gross);
        assert_eq!(crate::haufenzaehler::rufe(), 0);
        assert_eq!(crate::haufenzaehler::freigegeben(), 0);
        let (ok, _) = a
            .kern
            .sende_mit_beleg(AudioBefehl::DeckGainDb(DeckId::A, -6.0), 2)
            .unwrap();
        assert!(ok);
        let mut klein = [0.0; 128 * KANAELE];
        crate::haufenzaehler::nullen();
        a.cb.fuelle(&mut klein);
        assert_eq!(crate::haufenzaehler::rufe(), 0);
        assert_eq!(crate::haufenzaehler::freigegeben(), 0);
        let r = a.kern.regler.lies();
        assert_eq!(r.bloecke.len(), 2);
        assert_eq!(r.block_luecken, 0);
        for ((block, zeile), samples) in r
            .bloecke
            .iter()
            .zip(&r.zeilen)
            .zip([gross.len(), klein.len()])
        {
            assert_eq!(block.ausgabe_samples, samples as u64);
            assert_eq!(block.kanaele, KANAELE as u32);
            assert_eq!(block.rate, 48_000);
            assert_eq!(block.stream_generation, 7);
            assert_eq!(block.herzschlag, zeile.herzschlag);
            assert_eq!(block.ende_ns, zeile.terminal_ns);
            assert_eq!(
                u64::from(zeile.frames),
                block.ausgabe_samples / u64::from(block.kanaele)
            );
            assert!(block.eintritt_ns > 0 && block.ende_ns >= block.eintritt_ns);
        }
        assert!(r.bloecke[1].herzschlag > r.bloecke[0].herzschlag);
        assert!(r.bloecke[1].eintritt_ns >= r.bloecke[0].ende_ns);
    }
    // Echte Callback->SPSC->Float-WAV-Kette.
    fn echte_epochenaufnahme(blockgroessen: &[usize]) -> (Vec<f32>, Vec<f32>, usize) {
        let (pcm, wav, status, _) = epochenaufnahme_diagnose(blockgroessen, false, false);
        (pcm, wav, status)
    }

    fn epochenaufnahme_diagnose(
        blockgroessen: &[usize],
        transparent: bool,
        herkunft: bool,
    ) -> (
        Vec<f32>,
        Vec<f32>,
        usize,
        Option<super::super::herkunft::HerkunftBericht>,
    ) {
        use std::sync::mpsc;
        use std::time::{Duration, Instant};
        // Testordner::neu leert name+PID: parallele Rust-Tests dürfen
        // deshalb auch beim gemeinsamen echten Aufnahmehelfer keinen Namen teilen.
        static AUFNAHME: AtomicU64 = AtomicU64::new(0);
        let name = format!(
            "epoch-recordingframe-{}",
            AUFNAHME.fetch_add(1, Ordering::Relaxed)
        );
        let ordner = crate::testordner::Testordner::neu(&name);
        let pfad = ordner.join("epochen.wav");
        let mut a = prioritaetsaufbau();
        // Die mathematische Framegrenze braucht hier ausdrücklich null Masterlatenz.
        // Transparent mit 72 Frames bleibt im nativen Anschluss ein eigener Abgriff.
        assert!(
            a.cb.mixer
                .befehl(AudioBefehl::MasterAusgang(
                    if transparent {
                        super::super::master::Mastermodus::Transparent
                    } else {
                        super::super::master::Mastermodus::Legacy
                    },
                    1.0,
                    super::super::master::Masterqualitaet::Standard,
                ))
                .is_none()
        );
        if herkunft {
            let (g, h) = AufnahmeGrenze::mit_herkunft(41);
            a.cb.aufnahme_grenze = Arc::new(g);
            a.cb = a.cb.mit_aufnahme_herkunft(Some(h));
        }
        let (mut r, spieler) = super::super::schnitt::ringe();
        a.cb.mixer.verbinde_schnitt(spieler);
        for (ab, epoche) in [(0_u64, 1_u32), (2048, 2)] {
            let mut b = r.leer.pop().unwrap();
            b.ab = ab;
            b.epoche = epoche;
            b.len = super::super::schnitt::BLOCK_FRAMES;
            for (i, frame) in b.daten.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                // Eindeutige nichtperiodische Frames; die zweite Epoche hat andere Polarität.
                let wert = if epoche == 1 {
                    0.125 + i as f32 / 65_536.0
                } else {
                    -0.375 - i as f32 / 32_768.0
                };
                frame[0] = wert;
                frame[1] = wert * 0.5;
            }
            r.voll.push(b).ok().unwrap();
        }
        let (producer, consumer) = RingBuffer::<f32>::new(16_384);
        a.cb.aufnahme = producer;
        a.cb.aufnahme_grenze
            .beginne_herkunft(&a.cb.aufnahme_an)
            .unwrap();
        a.cb.aufnahme_an.store(true, Ordering::SeqCst);
        let (rueck_tx, _rueck_rx) = mpsc::channel();
        let writer = crate::aufnahme::Aufnahme::starte(&pfad, 48_000, 2, consumer, rueck_tx)
            .expect("tatsaechlicher Float-WAV-Writer");
        let writer_status = Arc::clone(&writer.status);
        a.kern
            .sende_schnitt(
                vec![
                    AudioBefehl::SchnittEpoche(1, 0),
                    AudioBefehl::SchnittFrames(4096),
                    AudioBefehl::SchnittPlay(true),
                ],
                0,
            )
            .unwrap();
        let mut pcm = Vec::with_capacity(8192);
        let mut position = 0usize;
        let mut durchlauf = 0usize;
        let mut status_erst_neu = None;
        while position < 4096 {
            if durchlauf == 1 {
                a.kern
                    .sende_schnitt(vec![AudioBefehl::SchnittEpoche(2, 2048)], 1)
                    .unwrap();
            }
            let frames = blockgroessen[durchlauf % blockgroessen.len()].min(4096 - position);
            let mut aus = vec![0.0; frames * KANAELE];
            a.cb.fuelle(&mut aus);
            position += frames;
            pcm.extend_from_slice(&aus);
            if r.stand.epoche_gespielt.load(Ordering::Relaxed) == 2 && status_erst_neu.is_none() {
                status_erst_neu = Some(position);
            }
            durchlauf += 1;
        }
        a.cb.aufnahme_grenze.schalte_ab(&a.cb.aufnahme_an);
        assert!(
            a.cb.aufnahme_grenze
                .warte_auf_ruhe(Instant::now() + Duration::from_secs(10))
        );
        writer
            .beende()
            .expect("tatsaechlicher Writerjoin vor WAV-Lesen");
        assert_eq!(a.cb.aufnahme_verworfen.load(Ordering::Relaxed), 0);
        assert_eq!(writer_status.frames.load(Ordering::Relaxed), 4096);
        assert!(!writer_status.laeuft.load(Ordering::Relaxed));
        let wav = std::fs::read(&pfad).unwrap();
        assert_eq!(&wav[..4], b"RIFF");
        assert_eq!(&wav[8..12], b"WAVE");
        assert_eq!(u16::from_le_bytes(wav[20..22].try_into().unwrap()), 3);
        assert_eq!(u16::from_le_bytes(wav[22..24].try_into().unwrap()), 2);
        assert_eq!(u32::from_le_bytes(wav[24..28].try_into().unwrap()), 48_000);
        assert_eq!(u16::from_le_bytes(wav[34..36].try_into().unwrap()), 32);
        assert_eq!(&wav[36..40], b"data");
        assert_eq!(wav.len(), 44 + 8192 * 4);
        let aufgenommen: Vec<f32> = wav[44..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|s| f32::from_le_bytes(*s))
            .collect();
        let bericht = a.cb.aufnahme_grenze.herkunft().map(|k| {
            let b = k.beende(
                &pfad,
                writer_status.frames.load(Ordering::Acquire),
                writer_status.schreiber_beendet.load(Ordering::Acquire),
                true,
                a.cb.aufnahme_verworfen.load(Ordering::Acquire),
            );
            b.sichere_in(&ordner, &pfad).unwrap();
            b
        });
        (
            pcm,
            aufgenommen,
            status_erst_neu.expect("tatsaechlicher letzter PCM-Epochenstatus"),
            bericht,
        )
    }

    #[test]
    fn herkunft_bewahrt_masterlookahead_und_jeden_echten_wavframe() {
        for groessen in [&[480_usize][..], &[128][..], &[1024, 257, 480][..]] {
            let (referenz, referenz_wav, _, _) = epochenaufnahme_diagnose(groessen, true, false);
            let (pcm, wav, status_ende, bericht) = epochenaufnahme_diagnose(groessen, true, true);
            assert!(
                ganze_pcm_stimmt(&referenz, &pcm),
                "Diagnose ändert kein PCM-Bit"
            );
            assert!(ganze_pcm_stimmt(&referenz_wav, &wav));
            assert!(ganze_pcm_stimmt(&pcm, &wav));
            let b = serde_json::to_value(bericht.unwrap()).unwrap();
            assert_eq!(b["streamGeneration"], 41);
            assert_eq!(b["take"], 1);
            assert_eq!(b["angenommeneFrames"], 4096);
            assert_eq!(b["geschriebeneFrames"], 4096);
            assert_eq!(b["writerEndeBestaetigt"], true);
            assert_eq!(b["vollstaendig"], true);
            let erster_neu = wav
                .as_chunks::<2>()
                .0
                .iter()
                .position(|f| f[0] < 0.0)
                .unwrap();
            assert_eq!(
                erster_neu, 2120,
                "2048 echte Quellframes plus 72 echte Masterframes"
            );
            assert_ne!(
                status_ende - 1,
                erster_neu,
                "Blockstatus ist kein Erstframe-Orakel"
            );
            let mut aufnahmeframe = 0usize;
            let mut erster_beleg_neu = None;
            for s in b["segmente"].as_array().unwrap() {
                assert_eq!(s["take"], 1);
                assert_eq!(s["aufnahmeAb"].as_u64().unwrap() as usize, aufnahmeframe);
                let n = s["frames"].as_u64().unwrap() as usize;
                for offset in 0..n {
                    let i = aufnahmeframe + offset;
                    if i < 72 {
                        assert_eq!(s["herkunft"]["art"], "stille");
                        assert_eq!(wav[i * 2].to_bits(), 0.0f32.to_bits());
                        assert_eq!(wav[i * 2 + 1].to_bits(), 0.0f32.to_bits());
                    } else {
                        assert_eq!(s["herkunft"]["art"], "schnitt");
                        assert_eq!(
                            s["herkunft"]["frame"].as_u64().unwrap() + offset as u64,
                            (i - 72) as u64
                        );
                        let epoche = if i < 2120 { 1 } else { 2 };
                        assert_eq!(s["herkunft"]["epoche"], epoche);
                        assert_eq!(wav[i * 2] < 0.0, epoche == 2);
                        if epoche == 2 && erster_beleg_neu.is_none() {
                            erster_beleg_neu = Some(i);
                        }
                    }
                }
                aufnahmeframe += n;
            }
            assert_eq!(
                aufnahmeframe,
                wav.len() / 2,
                "vollständige WAV, nicht einzelne Marker"
            );
            assert_eq!(erster_beleg_neu, Some(erster_neu));
            let ziel = 2200 * 2;
            let mut alt = wav.clone();
            alt[ziel..ziel + 2].copy_from_slice(&wav[1000 * 2..1000 * 2 + 2]);
            assert!(!ganze_pcm_stimmt(&pcm, &alt));
            let mut doppelt = wav.clone();
            doppelt.splice(ziel..ziel, wav[ziel - 2..ziel].iter().copied());
            doppelt.truncate(wav.len());
            assert!(!ganze_pcm_stimmt(&pcm, &doppelt));
            let mut fehlt = wav.clone();
            fehlt.drain(ziel..ziel + 2);
            assert!(!ganze_pcm_stimmt(&pcm, &fehlt));
        }
    }

    #[test]
    fn herkunft_takebeginn_nach_render_und_partieller_recordring_bleiben_echt() {
        use std::sync::mpsc;
        let ordner = crate::testordner::Testordner::neu("herkunft-prefix");
        let pfad = ordner.join("prefix.wav");
        let mut a = prioritaetsaufbau();
        let (g, h) = AufnahmeGrenze::mit_herkunft(83);
        a.cb.aufnahme_grenze = Arc::new(g);
        a.cb = a.cb.mit_aufnahme_herkunft(Some(h));
        let _ = a.cb.mixer.befehl(AudioBefehl::MasterAusgang(
            super::super::master::Mastermodus::Legacy,
            1.0,
            super::super::master::Masterqualitaet::Standard,
        ));
        let (mut r, seite) = super::super::schnitt::ringe();
        a.cb.mixer.verbinde_schnitt(seite);
        let mut block = r.leer.pop().unwrap();
        block.ab = 0;
        block.epoche = 1;
        block.len = 32;
        for (i, p) in block
            .daten
            .as_chunks_mut::<2>()
            .0
            .iter_mut()
            .take(32)
            .enumerate()
        {
            p[0] = 0.2 + i as f32 / 128.0;
            p[1] = p[0] * 0.5;
        }
        r.voll.push(block).ok().unwrap();
        let (producer, consumer) = RingBuffer::<f32>::new(10);
        a.cb.aufnahme = producer;
        a.kern
            .sende_schnitt(
                vec![
                    AudioBefehl::SchnittEpoche(1, 0),
                    AudioBefehl::SchnittFrames(32),
                    AudioBefehl::SchnittPlay(true),
                ],
                0,
            )
            .unwrap();
        let mut erster = [0.0f32; 4];
        a.cb.fuelle(&mut erster); // Tatsächlich rendern, Aufnahme noch aus.
        assert_eq!(a.cb.aufnahme.slots(), 10);
        a.cb.aufnahme_grenze
            .beginne_herkunft(&a.cb.aufnahme_an)
            .unwrap();
        a.cb.aufnahme_an.store(true, Ordering::SeqCst);
        // Derselbe Render->Abgriff-Pfad: das Flag wird erst zwischen beiden Schritten
        // eingeschaltet.
        nimm_auf_mit_herkunft(
            &mut a.cb.aufnahme,
            &a.cb.aufnahme_an,
            &a.cb.aufnahme_verworfen,
            &erster,
            2,
            &a.cb.aufnahme_grenze,
            a.cb.mixer.aufnahme_herkunft.as_deref_mut().unwrap(),
        );
        let mut zweiter = [0.0f32; 16];
        a.cb.fuelle(&mut zweiter);
        assert_eq!(
            a.cb.aufnahme.slots(),
            0,
            "nur drei weitere ganze Frames passen"
        );
        assert_eq!(a.cb.aufnahme_verworfen.load(Ordering::Acquire), 10);
        a.cb.aufnahme_grenze.schalte_ab(&a.cb.aufnahme_an);
        assert!(a.cb.aufnahme_grenze.warte_auf_ruhe(Instant::now()));
        let (tx, _rx) = mpsc::channel();
        let writer = crate::aufnahme::Aufnahme::starte(&pfad, 48_000, 2, consumer, tx).unwrap();
        let status = Arc::clone(&writer.status);
        writer.beende().unwrap();
        let b = a.cb.aufnahme_grenze.herkunft().unwrap().beende(
            &pfad,
            status.frames.load(Ordering::Acquire),
            status.schreiber_beendet.load(Ordering::Acquire),
            true,
            a.cb.aufnahme_verworfen.load(Ordering::Acquire),
        );
        let v = serde_json::to_value(b).unwrap();
        assert_eq!(v["take"], 1);
        assert_eq!(v["streamGeneration"], 83);
        assert_eq!(v["angenommeneFrames"], 5);
        assert_eq!(v["geschriebeneFrames"], 5);
        assert_eq!(v["segmentdeckung"], true);
        assert_eq!(v["vollstaendig"], false, "echter Verlust bleibt rot");
        let segmente = v["segmente"].as_array().unwrap();
        assert_eq!(segmente.len(), 2);
        assert_eq!(segmente[0]["aufnahmeAb"], 0);
        assert_eq!(segmente[0]["frames"], 2);
        assert_eq!(segmente[0]["herkunft"]["frame"], 0);
        assert_eq!(segmente[1]["aufnahmeAb"], 2);
        assert_eq!(segmente[1]["frames"], 3);
        assert_eq!(segmente[1]["herkunft"]["frame"], 2);
        let bytes = std::fs::read(&pfad).unwrap();
        let wav: Vec<f32> = bytes[44..]
            .as_chunks::<4>()
            .0
            .iter()
            .map(|s| f32::from_le_bytes(*s))
            .collect();
        let mut erwartet = erster.to_vec();
        erwartet.extend_from_slice(&zweiter[..6]);
        assert!(ganze_pcm_stimmt(&erwartet, &wav));
    }

    fn ganze_pcm_stimmt(a: &[f32], b: &[f32]) -> bool {
        a.len() == b.len()
            && a.len().is_multiple_of(2)
            && a.iter().zip(b).all(|(x, y)| x.to_bits() == y.to_bits())
    }

    #[test]
    fn erster_epochenaufnahmeframe_ist_nicht_der_letzte_statusframe() {
        for bloecke in [&[480_usize][..], &[128][..], &[1024, 257, 480][..]] {
            let (pcm, wav, status_frame) = echte_epochenaufnahme(bloecke);
            assert!(
                ganze_pcm_stimmt(&pcm, &wav),
                "gesamte echte Callbackausgabe steht in WAV"
            );
            let erster_neu = wav
                .as_chunks::<2>()
                .0
                .iter()
                .position(|f| f[0] < 0.0)
                .unwrap();
            assert_eq!(
                erster_neu, 2048,
                "aus PCM, nicht aus annahme/Status hergeleitet"
            );
            assert!(
                wav[..erster_neu * 2]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .all(|f| f[0] > 0.0)
            );
            assert!(
                wav[erster_neu * 2..]
                    .as_chunks::<2>()
                    .0
                    .iter()
                    .all(|f| f[0] < 0.0)
            );
            assert!(
                status_frame > erster_neu,
                "Blockstatus ist kein exakter erster Aufnahmeframe"
            );
            // Selbst die aus diesem Status abgeleitete Minus-eins-Koordinate ist falsch.
            assert_ne!(status_frame - 1, erster_neu);
        }
    }

    #[test]
    fn volle_pcm_gegenprobe_sieht_alten_doppelten_und_fehlenden_frame() {
        let (pcm, wav, _) = echte_epochenaufnahme(&[480]);
        assert!(ganze_pcm_stimmt(&pcm, &wav));
        let ziel = 2200_usize * 2;
        let mut alt = wav.clone();
        alt[ziel..ziel + 2].copy_from_slice(&wav[1000 * 2..1000 * 2 + 2]);
        assert!(
            !ganze_pcm_stimmt(&pcm, &alt),
            "echter alter PCMframe wird gefunden"
        );
        let mut doppelt = wav.clone();
        doppelt.splice(ziel..ziel, wav[ziel - 2..ziel].iter().copied());
        doppelt.truncate(wav.len());
        assert_eq!(doppelt.len(), wav.len());
        assert!(
            !ganze_pcm_stimmt(&pcm, &doppelt),
            "gleiche Dateilaenge und Verluste0 sind kein Duplikatbeleg"
        );
        let mut fehlt = wav.clone();
        fehlt.drain(ziel..ziel + 2);
        assert!(
            !ganze_pcm_stimmt(&pcm, &fehlt),
            "ganzer fehlender Frame wird gefunden"
        );
        let mut einframe = wav.clone();
        einframe.rotate_left(2);
        assert!(
            !ganze_pcm_stimmt(&pcm, &einframe),
            "ein Frame Versatz wird gefunden"
        );
    }
}

#[cfg(test)]
#[path = "qos_diagnose.rs"]
mod qos_diagnose;

#[cfg(test)]
mod owned_cpu_gate {
    use super::*;
    use crate::audio::dsp::{SUCHWEG, Suchweg};
    use crate::audio::sequenzer::{
        MAX_BPM, MAX_STIMMEN, OwnedInstanzprobe, RATCHET_MAX, SCHRITTE, STIMM_RUFE, Spurspeicher,
        Stimme, StimmenModus,
    };
    use crate::commands::{SeqBefehl, Seqadresse};
    use crate::decode::{GeteilterTrack, TrackPuffer};
    use crate::ressourcen::broker::Laufzeitbroker;
    use crate::ressourcen::{Jobklasse, Quellschluessel};
    use crate::server::{
        SamplerQuellreserve as Quellreserve, sampler_quelle_fuer_test as quelle,
        sampler_source_key_fuer_test as source_key,
    };
    use rtrb::RingBuffer;
    use std::hint::black_box;

    const KALTE_BLOECKE: usize = 20;
    const WARME_BLOECKE: usize = 1000;
    const QUELLFRAMES: usize = 32_768;
    const QUELLRATEN: [u32; 8] = [
        44_100, 48_000, 96_000, 48_000, 44_100, 96_000, 48_000, 96_000,
    ];

    #[derive(Clone, Copy, Debug)]
    struct Fall {
        rate: u32,
        frames: usize,
        mischkanale: u8,
        glide: bool,
    }

    struct Aufbau {
        cb: AudioCallback,
        sender: Producer<AudioBefehl>,
        _muell_rx: Consumer<Abfall>,
    }

    #[derive(Debug)]
    struct Rohblock {
        kalt: bool,
        nummer: usize,
        beginn: Instant,
        gesamt_ns: u128,
        sende_ns: u128,
        vorher: OwnedInstanzprobe,
        nachher: OwnedInstanzprobe,
        sample_haupt: u64,
        sample_ausklang: u64,
        hoerbar_haupt: u64,
        hoerbar_ausklang: u64,
        sende_fehler: usize,
        offen: usize,
        deck_laeuft: usize,
        alloc_bytes: u64,
        alloc_rufe: u64,
        frei_bytes: u64,
        pcm_finite: bool,
        pcm_peak: f32,
    }

    fn anschlag(fall: Fall, nummer: usize, instanz: usize) -> AudioBefehl {
        let (spur, note, griff) = if fall.glide {
            (instanz, if nummer.is_multiple_of(2) { 36 } else { 48 }, 1)
        } else {
            // Jede alte Hauptinstanz wird genau einmal wieder angeschlagen.
            // Ihre ID enthaelt Spur, Note und Griff: andere neue IDs koennten
            // frisch gestartete Stimmen erneut stehlen statt 32 alte Tails zu bilden.
            (
                instanz % 8,
                [24, 36, 48, 60][instanz / 8],
                (instanz / 8 + 1) as u16,
            )
        };
        SeqBefehl::NoteAn(Stimme::von_index(spur), note, 96, Some(griff), 0).an(Seqadresse::Global)
    }

    fn aufbau(tracks: &[GeteilterTrack], fall: Fall) -> Aufbau {
        aufbau_mit(tracks, fall, true, true)
    }

    /// Wie `aufbau`, aber mit abschaltbaren Lasten fuer die Stufenzerlegung: `decks`
    /// laedt und startet die Mischkanaele, `stimmen` belegt den Sequenzer mit den acht
    /// Clips und den Hauptstimmen. Mit beidem an ist es der volle Aufbau.
    fn aufbau_mit(tracks: &[GeteilterTrack], fall: Fall, decks: bool, stimmen: bool) -> Aufbau {
        assert_eq!(tracks.len(), 8);
        let (sender, empfaenger) = RingBuffer::<AudioBefehl>::new(64);
        let (muell_tx, muell_rx) = RingBuffer::<Abfall>::new(64);
        let (_mithoer_tx, mithoer_rx) = RingBuffer::<Mithoerring>::new(2);
        let (auf_tx, _auf_rx) = RingBuffer::<f32>::new(1024);
        let mut cb = AudioCallback::neu(
            fall.rate as f32,
            2,
            empfaenger,
            muell_tx,
            mithoer_rx,
            Arc::new(Telemetrie::default()),
            None,
            Aufnahmeabgriff {
                puffer: auf_tx,
                an: Arc::new(AtomicBool::new(false)),
                grenze: Arc::new(AufnahmeGrenze::default()),
                verworfen: Arc::new(AtomicU64::new(0)),
            },
        );
        assert_eq!(cb.bremse_ns, 0, "Pruefbremse waere ein anderer CPU-Fall");
        assert!(!cb.stumm);
        assert!(
            cb.mixer
                .befehl(AudioBefehl::KanaeleSetzen(fall.mischkanale))
                .is_none()
        );
        if stimmen {
            // Die Stimmen dieser Familie sind 32 Hauptstimmen und 32 Ausklaenge je Block, die
            // Decke der Instanzmaschine. Das Livebudget liesse live neben acht oder sechzehn
            // Decks nie so viele zugleich zu und gaebe sie im ersten Frame ab: Fuer sie ist es
            // aus.
            cb.mixer.live_budget_aus_fuer_test();
            assert!(cb.mixer.seq_global(SeqBefehl::StimmenZahl(8)).is_none());
            for (i, track) in tracks.iter().enumerate() {
                assert!(
                    cb.mixer
                        .seq_global(SeqBefehl::Clip(
                            Stimme::von_index(i),
                            Some(Arc::clone(track)),
                        ))
                        .is_none()
                );
                if fall.glide {
                    assert!(
                        cb.mixer
                            .seq_global(SeqBefehl::Spielweise(
                                Stimme::von_index(i),
                                StimmenModus::Glide {
                                    gleit_frames: (fall.frames * 4) as u32
                                },
                            ))
                            .is_none()
                    );
                }
            }
        }
        // Die 8/16 Mixerkanale sind wirklich spielend. Der bereits vorhandene Deckloop
        // haelt sie ueber alle 1000 Bloecke aktiv, ohne neuen Worker.
        if decks {
            for i in 0..usize::from(fall.mischkanale) {
                let deck = DeckId::neu(i as u8).expect("gueltiger bestehender Mixerkanal");
                assert!(
                    cb.mixer
                        .befehl(AudioBefehl::DeckLade(deck, Arc::clone(&tracks[i % 8])))
                        .is_none()
                );
                assert!(
                    cb.mixer
                        .befehl(AudioBefehl::DeckGainDb(deck, -18.0))
                        .is_none()
                );
                assert!(
                    cb.mixer
                        .befehl(AudioBefehl::DeckLoop(deck, 0, QUELLFRAMES as u64))
                        .is_none()
                );
                assert!(cb.mixer.befehl(AudioBefehl::DeckPlay(deck)).is_none());
            }
        }
        if stimmen {
            for instanz in 0..if fall.glide { 8 } else { 32 } {
                assert!(cb.mixer.befehl(anschlag(fall, 0, instanz)).is_none());
            }
        }
        // 192 echte Frames fuellen auch den originalen 1.5ms-Mastervorlauf
        // bei 96k und machen die alten Hauptstimmen hoerbar. Die danach
        // gemessenen NoteAn bauen neue Cursor, berechnen Note/powf und erzeugen
        // die echten Steal-Tails innerhalb von fuelle, nicht vor dem Timer.
        cb.fuelle(&mut [0.0f32; 384]);
        if stimmen {
            let probe = cb.mixer.owned_instanzprobe_fuer_test();
            assert_eq!(probe.haupt, if fall.glide { 8 } else { 32 });
            assert_eq!(probe.ausklang, 0);
            assert_eq!(probe.hoerbar_haupt, probe.haupt);
        }
        Aufbau {
            cb,
            sender,
            _muell_rx: muell_rx,
        }
    }

    fn block(a: &mut Aufbau, fall: Fall, kalt: bool, nummer: usize, pcm: &mut [f32]) -> Rohblock {
        block_mit(a, fall, kalt, nummer, pcm, true)
    }

    /// Wie `block`; `anschlaege: false` laesst die 32 bzw. 8 NoteAn je Block weg. Mit
    /// `true` ist es der volle Block.
    fn block_mit(
        a: &mut Aufbau,
        fall: Fall,
        kalt: bool,
        nummer: usize,
        pcm: &mut [f32],
        anschlaege: bool,
    ) -> Rohblock {
        let vorher = a.cb.mixer.owned_instanzprobe_fuer_test();
        let instanzen = match (anschlaege, fall.glide) {
            (false, _) => 0,
            (true, true) => 8,
            (true, false) => 32,
        };
        assert!(a.sender.slots() >= instanzen);
        crate::haufenzaehler::nullen();
        // Volltimer: Befehlskonstruktion/Ringpush + tatsaechliche Annahme,
        // Cursor/Note/Glidevorbereitung, Mixer, PCM/Mono, Melder und Publisher
        // bis nach der Rueckkehr aus fuelle. Kein Histogrampausschnitt.
        let start = Instant::now();
        let mut sende_fehler = 0;
        for instanz in 0..instanzen {
            // Ein neuer kalter Aufbau hat immer Note36 als Glidevorgaenger.
            let anschlag_nummer = if kalt { 1 } else { nummer + 1 };
            if a.sender
                .push(anschlag(fall, anschlag_nummer, instanz))
                .is_err()
            {
                sende_fehler += 1;
            }
        }
        let sende_ns = start.elapsed().as_nanos();
        a.cb.fuelle(pcm);
        let gesamt_ns = start.elapsed().as_nanos();
        let alloc_bytes = crate::haufenzaehler::gezaehlt();
        let alloc_rufe = crate::haufenzaehler::rufe();
        let frei_bytes = crate::haufenzaehler::freigegeben();
        let nachher = a.cb.mixer.owned_instanzprobe_fuer_test();
        let pcm_finite = pcm.iter().all(|x| x.is_finite());
        let pcm_peak = pcm.iter().fold(0.0f32, |peak, x| peak.max(x.abs()));
        black_box(&*pcm);
        let deck_laeuft = (0..usize::from(fall.mischkanale))
            .filter(|&i| a.cb.mixer.deck(DeckId::neu(i as u8).unwrap()).laeuft())
            .count();
        Rohblock {
            kalt,
            nummer,
            beginn: start,
            gesamt_ns,
            sende_ns,
            sample_haupt: nachher.sample_rufe_haupt - vorher.sample_rufe_haupt,
            sample_ausklang: nachher.sample_rufe_ausklang - vorher.sample_rufe_ausklang,
            hoerbar_haupt: nachher.hoerbare_rufe_haupt - vorher.hoerbare_rufe_haupt,
            hoerbar_ausklang: nachher.hoerbare_rufe_ausklang - vorher.hoerbare_rufe_ausklang,
            vorher,
            nachher,
            sende_fehler,
            offen: a.cb.befehle.slots(),
            deck_laeuft,
            alloc_bytes,
            alloc_rufe,
            frei_bytes,
            pcm_finite,
            pcm_peak,
        }
    }

    fn messe(tracks: &[GeteilterTrack], fall: Fall) -> Vec<Rohblock> {
        let mut roh = Vec::with_capacity(KALTE_BLOECKE + WARME_BLOECKE);
        let mut pcm = vec![0.0f32; fall.frames * 2];
        for nummer in 0..KALTE_BLOECKE {
            let mut a = aufbau(tracks, fall);
            // Jeder kalte Block startet mit neuem Callback/Leserzustand.
            // Die acht Quellen und ihre Offlinebank sind bereits budgetiert.
            roh.push(block(&mut a, fall, true, nummer, &mut pcm));
        }
        let mut a = aufbau(tracks, fall);
        for nummer in 0..WARME_BLOECKE {
            roh.push(block(&mut a, fall, false, nummer, &mut pcm));
        }
        roh
    }

    fn echte_tailframes(rate: u32) -> u64 {
        // Die Huelle rechnet in f32: Subtraktion kann um ein Frame vom gerundeten Nennwert
        // abweichen.
        let nominal = (rate as f32 * 8.0 * 0.001).round() as u32;
        let schritt = 1.0f32 / nominal as f32;
        let mut gain = 1.0f32;
        let mut frames = 0;
        while gain > 0.0 {
            gain -= schritt;
            frames += 1;
        }
        frames
    }

    fn ist_gueltig(fall: Fall, r: &Rohblock) -> bool {
        let haupt = if fall.glide { 8 } else { 32 };
        let grund = r.sende_fehler == 0
            && r.offen == 0
            && r.alloc_bytes == 0
            && r.alloc_rufe == 0
            && r.frei_bytes == 0
            && r.deck_laeuft == usize::from(fall.mischkanale)
            && r.vorher.haupt == haupt
            && r.vorher.hoerbar_haupt == haupt
            && r.nachher.haupt == haupt
            && r.nachher.hoerbar_haupt == haupt
            && r.sample_haupt == haupt * fall.frames as u64
            && r.pcm_finite
            && r.pcm_peak > 0.001;
        if fall.glide {
            // Glide ist monophon je Spur. Es sind acht echte Hauptstimmen,
            // keine behaupteten 32 Glide-Hauptstimmen plus 32 Tails.
            grund
                && r.nachher.gleitend == 8
                && r.sample_ausklang > 0
                && r.sample_ausklang <= 32 * fall.frames as u64
                && r.hoerbar_haupt > 0
                && r.hoerbar_ausklang > 0
        } else {
            let tailframes = echte_tailframes(fall.rate);
            let aktive = tailframes.min(fall.frames as u64);
            grund
                && r.sample_ausklang == 32 * aktive
                && r.hoerbar_haupt == r.sample_haupt
                && r.hoerbar_ausklang == r.sample_ausklang
                && r.nachher.ausklang
                    == if fall.frames as u64 >= tailframes {
                        0
                    } else {
                        32
                    }
                && r.nachher.hoerbar_ausklang == r.nachher.ausklang
        }
    }

    fn drucke(fall: Fall, roh: &[Rohblock]) -> bool {
        // Ausschliesslich nach allen gemessenen Bloecken. Alle Einzelwerte
        // bleiben erhalten, einschliesslich erster Bloecke und Ausreisser.
        let budget_ns = fall.frames as u128 * 1_000_000_000 * 30 / (u128::from(fall.rate) * 100);
        println!(
            "PROBE_CALLBACK_CASE rate={} frames={} channels={} glide={} cold={} steady={} budgetNs={} tailNominalMs=8 tailActualFrames={}",
            fall.rate,
            fall.frames,
            fall.mischkanale,
            fall.glide,
            KALTE_BLOECKE,
            WARME_BLOECKE,
            budget_ns,
            echte_tailframes(fall.rate)
        );
        println!(
            "PROBE_CALLBACK_RAW,cold,index,totalNs,sendNs,mainBefore,tailBefore,mainAfter,tailAfter,glideAfter,mainCalls,tailCalls,mainAudibleCalls,tailAudibleCalls,tailEquivalentFrames,mainAudibleAfter,tailAudibleAfter,sendErrors,pending,playingDecks,allocBytes,allocCalls,freeBytes,finite,peak"
        );
        for r in roh {
            println!(
                "PROBE_CALLBACK_RAW,{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{},{}",
                r.kalt,
                r.nummer,
                r.gesamt_ns,
                r.sende_ns,
                r.vorher.haupt,
                r.vorher.ausklang,
                r.nachher.haupt,
                r.nachher.ausklang,
                r.nachher.gleitend,
                r.sample_haupt,
                r.sample_ausklang,
                r.hoerbar_haupt,
                r.hoerbar_ausklang,
                r.sample_ausklang as f64 / 32.0,
                r.nachher.hoerbar_haupt,
                r.nachher.hoerbar_ausklang,
                r.sende_fehler,
                r.offen,
                r.deck_laeuft,
                r.alloc_bytes,
                r.alloc_rufe,
                r.frei_bytes,
                r.pcm_finite,
                r.pcm_peak
            );
        }
        let max = roh.iter().map(|r| r.gesamt_ns).max().unwrap_or(u128::MAX);
        let fehler = roh.iter().filter(|r| !ist_gueltig(fall, r)).count();
        let rot = roh.iter().filter(|r| r.gesamt_ns > budget_ns).count();
        println!(
            "PROBE_CALLBACK_RESULT maxNs={max} budgetNs={budget_ns} overBudget={rot} stateErrors={fehler} rows={}",
            roh.len()
        );
        roh.len() == KALTE_BLOECKE + WARME_BLOECKE && max <= budget_ns && fehler == 0
    }

    async fn owned_quellen() -> (Laufzeitbroker, Vec<GeteilterTrack>) {
        let broker = Laufzeitbroker::speicherschonend();
        let mut tracks = Vec::with_capacity(8);
        for (i, fs) in QUELLRATEN.into_iter().enumerate() {
            let lease = quelle(
                &broker,
                Jobklasse::HoerbaresVorladen,
                source_key(
                    Quellschluessel {
                        algorithmus: "owned-callback-cpu-test".into(),
                        fingerprint: format!("eight-source-{i}-fs{fs}"),
                        decoder_revision: 1,
                    },
                    0,
                    44_100,
                ),
                None,
                44_100,
                Quellreserve {
                    original_pcm_max: (QUELLFRAMES * 8) as u64,
                    decoder_arbeit_max: 0,
                },
                move |_| {
                    let mut pcm = vec![0.0f32; QUELLFRAMES * 2];
                    for (frame, pair) in pcm.as_chunks_mut::<2>().0.iter_mut().enumerate() {
                        // Beide Kanaele sind endlich/hoerbar/verschieden.
                        pair[0] = 0.02 + (frame as f32 * 0.017).sin() * 0.002;
                        pair[1] = 0.025 + (frame as f32 * 0.011).cos() * 0.002;
                    }
                    Ok(TrackPuffer::aus_samples(
                        pcm.into_boxed_slice(),
                        2,
                        fs,
                        QUELLFRAMES,
                    ))
                },
            )
            .await
            .expect("Ownedquelle muss im echten unvergroesserten Broker zugelassen werden");
            assert!(lease.bank_bytes() > 0);
            let track = TrackPuffer::aus_sampler_leihe(lease);
            assert!(track.ist_sampler());
            assert!(track.sampler_passt_fuer_rate(48_000));
            assert!(track.sampler_passt_fuer_rate(96_000));
            assert_eq!(
                (track.frames(), track.kanaele(), track.abtastrate()),
                (QUELLFRAMES, 2, fs)
            );
            tracks.push(track);
        }
        let cache = broker.cachebilanz();
        let h = broker.haushalt().bilanz();
        assert_eq!((cache.eintraege, cache.gepinnt), (9, 9));
        assert!(cache.bytes > 0 && cache.bytes <= cache.bytes_max);
        assert_eq!(h.bytes_resident, cache.bytes);
        assert_eq!(h.bytes_belegt.checked_sub(h.bytes_resident), Some(0));
        println!(
            "PROBE_CALLBACK_OWN sources=8 bank=1 cacheEntries={} pins={} residentBytes={} cacheMaxBytes={} globalMaxBytes={}",
            cache.eintraege,
            cache.gepinnt,
            cache.bytes,
            cache.bytes_max,
            broker.haushalt().grenzen().bytes_gesamt
        );
        (broker, tracks)
    }

    fn heap_gegenprobe() {
        crate::haufenzaehler::nullen();
        let v = black_box(vec![7u8; 4096]);
        assert!(crate::haufenzaehler::gezaehlt() >= 4096);
        assert!(crate::haufenzaehler::rufe() >= 1);
        drop(v);
        assert!(crate::haufenzaehler::freigegeben() >= 4096);
    }

    #[test]
    fn instanzprobe_zaehlt_echte_sampleaufrufe_und_unveraenderte_8ms_huelle() {
        // Instrumentgegenprobe am echten Callback.
        heap_gegenprobe();
        let track = Arc::new(TrackPuffer::fuer_test(
            vec![0.02f32; QUELLFRAMES * 2].into_boxed_slice(),
            2,
            48_000,
            QUELLFRAMES,
        ));
        let tracks: Vec<_> = (0..8).map(|_| Arc::clone(&track)).collect();
        for rate in [48_000, 96_000] {
            for frames in [128, 480, 1024] {
                let fall = Fall {
                    rate,
                    frames,
                    mischkanale: 8,
                    glide: false,
                };
                let mut a = aufbau(&tracks, fall);
                let mut pcm = vec![0.0f32; frames * 2];
                let r = block(&mut a, fall, false, 0, &mut pcm);
                assert!(
                    ist_gueltig(fall, &r),
                    "reale Stimmen-/Huellgegenprobe: {fall:?} {r:?}"
                );
                assert!(
                    !ist_gueltig(
                        fall,
                        &Rohblock {
                            sample_haupt: 0,
                            ..r
                        }
                    ),
                    "eine Nullleser-Mutante muss fallen"
                );
            }
        }
    }

    #[test]
    #[ignore = "Nur im eigenen seriellen Release-Messfenster explizit ausfuehren; kein bestandener Defaulttest"]
    fn owned_sampler_voller_callback_original_max30_release() {
        assert!(
            !black_box(cfg!(debug_assertions)),
            "CPU-Abnahme verlangt ein Release-Testbinary"
        );
        heap_gegenprobe();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let (broker, tracks) = runtime.block_on(owned_quellen());
        drop(runtime);
        let weak: Vec<_> = tracks.iter().map(Arc::downgrade).collect();
        let cache_vorher = broker.cachebilanz();
        assert_eq!(broker.haushalt().cache().unbenutzte_entfernen(), 0);
        // Zuerst die Faelle, die alle 64 Stimmen lesen. 480/1024 bei 48k haben danach nur
        // die 8-ms-Tailarbeit.
        let mut faelle = Vec::with_capacity(16);
        for (rate, frames) in [
            (48_000, 128),
            (96_000, 128),
            (96_000, 480),
            (48_000, 480),
            (48_000, 1024),
            (96_000, 1024),
        ] {
            for mischkanale in [16, 8] {
                faelle.push(Fall {
                    rate,
                    frames,
                    mischkanale,
                    glide: false,
                });
            }
        }
        for (rate, frames) in [(48_000, 128), (96_000, 128), (96_000, 480), (48_000, 1024)] {
            faelle.push(Fall {
                rate,
                frames,
                mischkanale: 16,
                glide: true,
            });
        }
        let mut bestanden = 0;
        for fall in faelle.iter().copied() {
            let roh = messe(&tracks, fall);
            let gruen = drucke(fall, &roh);
            assert_eq!(
                broker.cachebilanz(),
                cache_vorher,
                "Ownedquellen/Bank bleiben im gesamten echten Callbackfall gepinnt"
            );
            if !gruen {
                break; // Kein Retry, keine Folgefaelle oder Min-aus-N bei Rot.
            }
            bestanden += 1;
        }
        drop(tracks);
        assert!(weak.iter().all(|track| track.upgrade().is_none()));
        for _ in 0..3 {
            broker.haushalt().cache().unbenutzte_entfernen();
        }
        assert_eq!(broker.cachebilanz().bytes, 0);
        assert_eq!(broker.haushalt().bilanz().bytes_resident, 0);
        assert_eq!(broker.haushalt().bilanz().bytes_belegt, 0);
        println!(
            "PROBE_CALLBACK_CLEANUP sourceTrackEnds=8 cacheBytes=0 residentBytes=0 jobBytes=0 passedCases={bestanden} plannedCases={}",
            faelle.len()
        );
        assert_eq!(
            bestanden,
            faelle.len(),
            "ein Fall liegt ueber 30 % der Periode oder faellt an Stimmen oder Speicher durch"
        );
    }

    /// Derselbe Aufbau wie im Test darueber, aber in fuenf Varianten, die je eine Last
    /// weglassen. Kein Urteil, nur Verteilungen (p50, p99, p99,9, Maximum, Bloecke ueber dem
    /// Budget) je Fall und Variante: Aus den Unterschieden folgt, welche Stufe die Spitzen
    /// ueber dem 30-%-Budget traegt.
    #[test]
    #[ignore = "Stufenzerlegung: nur im eigenen seriellen Release-Messfenster"]
    fn owned_sampler_stufenzerlegung_release() {
        assert!(
            !black_box(cfg!(debug_assertions)),
            "Stufenzerlegung verlangt ein Release-Testbinary"
        );
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        // Der Broker haelt die Leihen der acht Quellen.
        let (_broker, tracks) = runtime.block_on(owned_quellen());
        drop(runtime);
        // (Name, Decks, Stimmen, Anschlaege je Block)
        const VARIANTEN: [(&str, bool, bool, bool); 5] = [
            ("voll", true, true, true),
            ("ohne-anschlaege", true, true, false),
            ("ohne-decks", false, true, true),
            ("nur-decks", true, false, false),
            ("leer", false, false, false),
        ];
        for (rate, frames) in [
            (48_000, 128),
            (96_000, 128),
            (96_000, 480),
            (48_000, 480),
            (48_000, 1024),
            (96_000, 1024),
        ] {
            for mischkanale in [16u8, 8] {
                let fall = Fall {
                    rate,
                    frames,
                    mischkanale,
                    glide: false,
                };
                let budget_ns =
                    fall.frames as u128 * 1_000_000_000 * 30 / (u128::from(fall.rate) * 100);
                for (name, decks, stimmen, anschlaege) in VARIANTEN {
                    let mut a = aufbau_mit(&tracks, fall, decks, stimmen);
                    let mut pcm = vec![0.0f32; fall.frames * 2];
                    let mut zeiten: Vec<u128> = (0..WARME_BLOECKE)
                        .map(|nummer| {
                            block_mit(&mut a, fall, false, nummer, &mut pcm, anschlaege).gesamt_ns
                        })
                        .collect();
                    zeiten.sort_unstable();
                    let quantil = |p: f64| zeiten[((zeiten.len() - 1) as f64 * p).round() as usize];
                    let ueber = zeiten.iter().filter(|&&t| t > budget_ns).count();
                    println!(
                        "PROBE_STUFEN rate={} frames={} channels={} variante={} p50Ns={} p99Ns={} p999Ns={} maxNs={} budgetNs={} overBudget={} rows={}",
                        fall.rate,
                        fall.frames,
                        fall.mischkanale,
                        name,
                        quantil(0.5),
                        quantil(0.99),
                        quantil(0.999),
                        zeiten[zeiten.len() - 1],
                        budget_ns,
                        ueber,
                        zeiten.len()
                    );
                }
            }
        }
    }

    // Der strenge Test oben verlangt, dass jede Zeile unter 30 % der Periode bleibt, und faehrt
    // 32 Neuanschlaege in jedem Block - bei 128 Frames rund 12 000 je Sekunde, was niemand
    // spielen kann.

    /// Das Mass, an dem die Pflichtfaelle gemessen werden.
    const VOLLLAST_MASS: Mass = Mass::P999;

    fn volllast_mass(frames: usize) -> Mass {
        if frames == 128 {
            Mass::KeinBlockUeber100
        } else {
            VOLLLAST_MASS
        }
    }

    /// Die Tonhoehen des Musters: der ganze Notenbereich eines Schritts (24 bis 60), dieselben
    /// vier Lagen wie im Pflichtfall - ein Viertel der Anschlaege liest unveraendert, der Rest
    /// eine Oktave tiefer, eine und zwei Oktaven hoeher.
    const VOLLLAST_NOTEN: [u8; 4] = [24, 36, 48, 60];

    /// Tempo der Key-Lock-Faelle: ungleich 1,0, sonst ueberspringt der Dehner seine Suche
    /// (`Wsola::suche_anfang`, `ziel == soll`).
    const KEYLOCK_TEMPO: f64 = 1.25;

    /// Ein Hop des Dehners in Ausgabeframes (`dsp/wsola.rs`, `HS`). Nur fuer den Versatz der
    /// Deckstarts: Starten alle Decks im selben Frame, faellt die Suche aller Dehner in denselben
    /// Block; mit `HOP / decks` Abstand verteilen sie sich gleichmaessig ueber einen Hop.
    const DEHNER_HOP: usize = 512;

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    enum Mass {
        /// p99,9 (naechster Rang) hoechstens 30 % der Periode, kein Block ueber 100 %.
        P999,
        JedeZeile,
        /// Die Belastungsprobe: nur "kein Block ueber 100 %".
        KeinBlockUeber100,
    }

    impl Mass {
        fn name(self) -> &'static str {
            match self {
                Mass::P999 => "p999<=30%+max<=100%",
                Mass::JedeZeile => "jedeZeile<=30%",
                Mass::KeinBlockUeber100 => "max<=100%",
            }
        }
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Verteilung {
        zeilen: usize,
        median_ns: u64,
        p99_ns: u64,
        p999_ns: u64,
        max_ns: u64,
        ueber30: usize,
        ueber100: usize,
    }

    /// Ob eine Rechenzeit ueber `prozent` der Blockperiode liegt - exakt, ohne die Periode zu
    /// runden: `zeit > prozent/100 * frames/rate`. Bei 44,1 kHz ist die Periode keine ganze Zahl
    /// Nanosekunden.
    fn ueber_prozent(zeit_ns: u64, rate: u32, frames: usize, prozent: u32) -> bool {
        u128::from(zeit_ns) * u128::from(rate) * 100
            > frames as u128 * 1_000_000_000 * u128::from(prozent)
    }

    /// Das Quantil nach dem naechsten Rang: der Wert mit dem Rang `ceil(n * tausendstel / 1000)`
    /// (ab 1 gezaehlt) in der aufsteigend sortierten Reihe. Bei 1000 Zeilen ist das p99,9 also
    /// der zweitgroesste Wert - ein einzelner Ausreisser hebt es nicht, zwei tun es. Ganzzahlig
    /// gerechnet, damit `0.999 * 1000` nicht an der Gleitkommadarstellung haengt.
    fn naechster_rang(sortiert: &[u64], tausendstel: usize) -> u64 {
        let rang = (sortiert.len() * tausendstel)
            .div_ceil(1000)
            .clamp(1, sortiert.len());
        sortiert[rang - 1]
    }

    /// Die Auswertung einer Zeitreihe. Reine Rechnung, kein Callback - deshalb laesst sie sich
    /// mit eingespeisten Reihen pruefen (`auswertung_findet_rot_und_laesst_gruen_stehen`).
    fn verteilung(zeiten_ns: &[u64], rate: u32, frames: usize) -> Option<Verteilung> {
        if zeiten_ns.is_empty() {
            return None;
        }
        let mut sortiert = zeiten_ns.to_vec();
        sortiert.sort_unstable();
        Some(Verteilung {
            zeilen: sortiert.len(),
            median_ns: naechster_rang(&sortiert, 500),
            p99_ns: naechster_rang(&sortiert, 990),
            p999_ns: naechster_rang(&sortiert, 999),
            max_ns: sortiert[sortiert.len() - 1],
            ueber30: sortiert
                .iter()
                .filter(|&&t| ueber_prozent(t, rate, frames, 30))
                .count(),
            ueber100: sortiert
                .iter()
                .filter(|&&t| ueber_prozent(t, rate, frames, 100))
                .count(),
        })
    }

    /// Das Urteil ueber die warmen Bloecke eines Falls. Weniger als `WARME_BLOECKE` Zeilen
    /// halten nie: Das Urteil verlangt mindestens tausend.
    fn haelt(mass: Mass, v: &Verteilung, rate: u32, frames: usize) -> bool {
        if v.zeilen < WARME_BLOECKE {
            return false;
        }
        match mass {
            Mass::P999 => !ueber_prozent(v.p999_ns, rate, frames, 30) && v.ueber100 == 0,
            Mass::JedeZeile => v.ueber30 == 0,
            Mass::KeinBlockUeber100 => v.ueber100 == 0,
        }
    }

    /// Ein Lastfall der spielbaren Volllast und ihrer Nachbarn.
    #[derive(Clone, Copy, Debug)]
    struct Last {
        gruppe: &'static str,
        rate: u32,
        frames: usize,
        /// 0: kein Deck.
        decks: u8,
        /// Wie viele Stimmen des Sequenzers auf jedem Schritt anschlagen. 0: der Sequenzer steht.
        stimmen: u8,
        /// Ausloeser je Schritt, 1 bis `RATCHET_MAX`.
        ratsche: u8,
        keylock: bool,
        /// Tempofaktor der Decks (`DeckPitch`).
        tempo: f64,
        /// Frames zwischen zwei Deckstarts. 0: alle im selben Frame.
        versatz: usize,
        /// Welche der acht Quellen jedes Deck und jede Stimme liest. `None`: reihum wie im
        /// Pflichtfall (44,1 / 48 / 96 kHz gemischt). `Some(k)`: alle dieselbe - fuer die Frage, was
        /// die Ratenwandlung eines Decks kostet.
        quelle: Option<u8>,
    }

    impl Last {
        fn quellindex(&self, i: usize) -> usize {
            self.quelle.map_or(i, usize::from) % QUELLRATEN.len()
        }

        fn name(&self) -> String {
            let mut name = format!("{}decks-{}stimmen", self.decks, self.stimmen);
            if self.stimmen > 0 {
                name.push_str(&format!("-ratsche{}", self.ratsche));
            }
            if self.quelle.is_some() {
                name.push_str(&format!("-quelle{}", QUELLRATEN[self.quellindex(0)]));
            }
            if (self.tempo - 1.0).abs() > f64::EPSILON {
                name.push_str(&format!("-tempo{:.2}", self.tempo));
            }
            if self.keylock {
                name.push_str("-keylock");
            }
            if self.versatz > 0 {
                name.push_str(&format!("-versatz{}", self.versatz));
            }
            name
        }

        fn voll(gruppe: &'static str, rate: u32, frames: usize, ratsche: u8) -> Last {
            Last {
                gruppe,
                rate,
                frames,
                decks: crate::deck::MAX_KANAELE as u8,
                stimmen: super::super::engine::live_grenze(
                    crate::deck::MAX_KANAELE,
                    super::super::engine::OHR_FESTE_QUELLEN,
                    rate as f32,
                )
                .min(MAX_STIMMEN) as u8,
                ratsche,
                keylock: false,
                tempo: 1.0,
                versatz: 0,
                quelle: None,
            }
        }

        fn nur_decks(gruppe: &'static str, rate: u32, frames: usize, decks: u8) -> Last {
            Last {
                gruppe,
                rate,
                frames,
                decks,
                stimmen: 0,
                ratsche: 1,
                keylock: false,
                tempo: 1.0,
                versatz: 0,
                quelle: None,
            }
        }

        fn mit_keylock(self, versetzt: bool) -> Last {
            Last {
                keylock: true,
                tempo: KEYLOCK_TEMPO,
                versatz: if versetzt && self.decks > 0 {
                    DEHNER_HOP / usize::from(self.decks)
                } else {
                    0
                },
                ..self
            }
        }
    }

    #[derive(Clone, Copy, Debug)]
    struct Lastblock {
        kalt: bool,
        nummer: usize,
        beginn: Instant,
        gesamt_ns: u64,
        sende_fehler: usize,
        offen: usize,
        deck_laeuft: usize,
        seq_laeuft: bool,
        seq_bpm: f64,
        seq_stimmen: usize,
        seq_sample: u64,
        stimm_rufe: u64,
        alloc_bytes: u64,
        alloc_rufe: u64,
        frei_bytes: u64,
        pcm_finite: bool,
        pcm_peak: f32,
    }

    /// Der Aufbau eines Lastfalls: der leere Aufbau (`aufbau_mit` ohne Decks und ohne
    /// Stimmen), darauf das Muster und die Decks. Der Sequenzer ist danach geladen, aber er
    /// steht - gestartet wird er im ersten gemessenen Block ueber den Ring, wie im Betrieb.
    fn aufbau_last(tracks: &[GeteilterTrack], last: Last) -> Aufbau {
        let mut a = aufbau_mit(
            tracks,
            Fall {
                rate: last.rate,
                frames: last.frames,
                mischkanale: last.decks.max(2),
                glide: false,
            },
            false,
            false,
        );
        if last.stimmen > 0 {
            // Mehr als acht Spuren brauchen einen groesseren Speicher; der alte kommt als
            // Abfall zurueck und faellt hier, im Aufbau, nicht im Callback.
            assert!(matches!(
                a.cb.mixer.seq_global(SeqBefehl::Spurspeicher(
                    Box::new(Spurspeicher::roh(MAX_STIMMEN)),
                    last.stimmen,
                )),
                Some(Abfall::Spuren(_))
            ));
            for i in 0..usize::from(last.stimmen) {
                let stimme = Stimme::von_index(i);
                assert!(
                    a.cb.mixer
                        .seq_global(SeqBefehl::Clip(
                            stimme,
                            Some(Arc::clone(&tracks[last.quellindex(i)]))
                        ))
                        .is_none()
                );
                for schritt in 0..SCHRITTE {
                    let platz = schritt as u8;
                    let note = VOLLLAST_NOTEN[(i + schritt) % VOLLLAST_NOTEN.len()];
                    for befehl in [
                        SeqBefehl::Schritt(stimme, platz, true),
                        SeqBefehl::SchrittNote(stimme, platz, note),
                        SeqBefehl::SchrittRatchet(stimme, platz, last.ratsche),
                    ] {
                        assert!(a.cb.mixer.seq_global(befehl).is_none());
                    }
                }
            }
            assert!(a.cb.mixer.seq_global(SeqBefehl::Bpm(MAX_BPM)).is_none());
            let n = u32::from(last.stimmen);
            assert_eq!(a.cb.mixer.sequenzer_stimmen(), usize::from(last.stimmen));
            assert_eq!(a.cb.mixer.sequenzer_clip_maske().count_ones(), n);
            assert_eq!(
                a.cb.mixer.sequenzer_belegung_plaetze()[0].count_ones(),
                n,
                "jede Stimme steht im Muster"
            );
        }
        let mut pause = vec![0.0f32; last.versatz * 2];
        for i in 0..usize::from(last.decks) {
            let deck = DeckId::neu(i as u8).expect("gueltiger bestehender Mixerkanal");
            let mut befehle = vec![
                AudioBefehl::DeckLade(deck, Arc::clone(&tracks[last.quellindex(i)])),
                AudioBefehl::DeckGainDb(deck, -18.0),
                AudioBefehl::DeckLoop(deck, 0, QUELLFRAMES as u64),
            ];
            if (last.tempo - 1.0).abs() > f64::EPSILON {
                befehle.push(AudioBefehl::DeckPitch(deck, last.tempo));
            }
            if last.keylock {
                befehle.push(AudioBefehl::DeckKeylock(deck, true));
            }
            befehle.push(AudioBefehl::DeckPlay(deck));
            for befehl in befehle {
                assert!(a.cb.mixer.befehl(befehl).is_none());
            }
            if !pause.is_empty() {
                a.cb.fuelle(&mut pause);
            }
        }
        // Derselbe Vorlauf wie im Pflichtfall: 192 Frames fuellen den Mastervorlauf, und der
        // Anlauf eines Dehners (er liest nach dem Leeren 1 536 Frames auf einmal) liegt vor
        // dem ersten gemessenen Block.
        a.cb.fuelle(&mut [0.0f32; 384]);
        for i in 0..usize::from(last.decks) {
            let deck = a.cb.mixer.deck(DeckId::neu(i as u8).unwrap());
            assert!(deck.laeuft());
            assert!((deck.pitch() - last.tempo).abs() < f64::EPSILON);
        }
        a
    }

    /// Ein gemessener Block. Der Volltimer umfasst wie im Pflichtfall alles von vor dem Ring bis
    /// nach der Rueckkehr aus `fuelle`. `starten` schiebt den einen Befehl `Start` in den Ring:
    /// im ersten Block eines Aufbaus, danach laeuft der Sequenzer aus eigenem Antrieb.
    fn lastblock(
        a: &mut Aufbau,
        last: Last,
        kalt: bool,
        nummer: usize,
        pcm: &mut [f32],
    ) -> Lastblock {
        let starten = last.stimmen > 0 && (kalt || nummer == 0);
        let rufe_vorher = STIMM_RUFE.with(std::cell::Cell::get);
        crate::haufenzaehler::nullen();
        let start = Instant::now();
        let mut sende_fehler = 0;
        if starten
            && a.sender
                .push(SeqBefehl::Start.an(Seqadresse::Global))
                .is_err()
        {
            sende_fehler += 1;
        }
        a.cb.fuelle(pcm);
        let gesamt_ns = start.elapsed().as_nanos() as u64;
        let alloc_bytes = crate::haufenzaehler::gezaehlt();
        let alloc_rufe = crate::haufenzaehler::rufe();
        let frei_bytes = crate::haufenzaehler::freigegeben();
        let stimm_rufe = STIMM_RUFE.with(std::cell::Cell::get) - rufe_vorher;
        let pcm_finite = pcm.iter().all(|x| x.is_finite());
        let pcm_peak = pcm.iter().fold(0.0f32, |peak, x| peak.max(x.abs()));
        black_box(&*pcm);
        let deck_laeuft = (0..usize::from(last.decks))
            .filter(|&i| a.cb.mixer.deck(DeckId::neu(i as u8).unwrap()).laeuft())
            .count();
        let (seq_laeuft, _, seq_bpm, _) = a.cb.mixer.sequenzer_zustand();
        Lastblock {
            kalt,
            nummer,
            beginn: start,
            gesamt_ns,
            sende_fehler,
            offen: a.cb.befehle.slots(),
            deck_laeuft,
            seq_laeuft,
            seq_bpm,
            seq_stimmen: a.cb.mixer.sequenzer_stimmen(),
            seq_sample: a.cb.mixer.sequenzer_sample(),
            stimm_rufe,
            alloc_bytes,
            alloc_rufe,
            frei_bytes,
            pcm_finite,
            pcm_peak,
        }
    }

    /// Ob der Block den Lastfall wirklich gefahren hat.
    fn last_gueltig(last: Last, r: &Lastblock) -> bool {
        let grund = r.sende_fehler == 0
            && r.offen == 0
            && r.alloc_bytes == 0
            && r.alloc_rufe == 0
            && r.frei_bytes == 0
            && r.deck_laeuft == usize::from(last.decks)
            && r.pcm_finite
            && r.pcm_peak > 0.001;
        if last.stimmen == 0 {
            return grund && !r.seq_laeuft;
        }
        let bloecke = if r.kalt { 1 } else { r.nummer as u64 + 1 };
        grund
            && r.seq_laeuft
            && (r.seq_bpm - MAX_BPM).abs() < f64::EPSILON
            && r.seq_stimmen == usize::from(last.stimmen)
            && r.seq_sample == bloecke * last.frames as u64
            && r.stimm_rufe == u64::from(last.stimmen) * last.frames as u64
    }

    /// Ob zwischen zwei warmen Bloecken auf das Ende der Blockperiode gewartet wird
    /// (`HADES_PROBE_TAKT=1`). Die Vorgabe ist die DAUERSCHLEIFE: Block auf Block,
    /// der Kern steht unter Volllast und taktet hoch. Am Geraet rechnet der Callback einen
    /// Bruchteil der Periode und schlaeft den Rest - unter einem sparsamen Energieprofil auf
    /// einem langsameren Kern.
    fn getaktet() -> bool {
        std::env::var_os("HADES_PROBE_TAKT").is_some_and(|wert| wert == "1")
    }

    /// Ob das Ohr in den warmen Bloecken mithoerte: Abgelegt werden ganze Teilstuecke von 100 ms,
    /// hoechstens eines fehlt am Ende; was der Callback bei vollem Ring verwarf, zaehlt als angeboten.
    fn ohr_hoerte_mit(last: Last, o: &Ohrlast) -> bool {
        let teilstueck = u64::from(last.rate / 10);
        o.gehoert_frames + o.verworfen_frames + teilstueck > o.angeboten_frames
    }

    /// Ob ein Messtest das Ohr mitlaufen lässt: dieselbe Lesart wie `baue_stream` — an, ausser
    /// die Variable `HADES_OHR` ist genau `0`.
    fn ohr_schalter(wert: Option<&std::ffi::OsStr>) -> bool {
        !wert.is_some_and(|wert| wert == "0")
    }

    #[derive(Clone, Copy, Debug, PartialEq, Eq)]
    struct Ohrlast {
        /// Wie viele Frames der Callback dem Ohr in den warmen Bloecken angeboten hat.
        angeboten_frames: u64,
        /// Wie viele davon der Faden des Ohrs ausgewertet und abgelegt hat (ganze Teilstuecke).
        gehoert_frames: u64,
        verworfen_frames: u64,
    }

    /// Haengt einem Aufbau das Ohr ein, wie `baue_stream` es tut: ein Ring fuer eine Sekunde Stereo
    /// aus derselben Funktion (`ohr::ear_ring`, also vorab beruehrt), der Abgriff im Callback und -
    /// mit `faden` - der echte Faden `hades-ohr`, der ihn leert und auswertet. Ohne Faden liegt nur
    /// der frische Ring da: der erste Block eines Streams.
    fn haenge_ohr_an(
        a: &mut Aufbau,
        rate: u32,
        faden: bool,
    ) -> (Arc<crate::audio::ohr::EarState>, Arc<AtomicBool>) {
        use crate::audio::ohr::{EarState, ear_ring, spawn_ear_thread};
        let (tx, rx) = ear_ring(rate);
        let verworfen = Arc::new(AtomicU64::new(0));
        a.cb.ear = Some(EarTap {
            ring: tx,
            dropped_frames: Arc::clone(&verworfen),
        });
        let stand = Arc::new(EarState::new(rate, verworfen));
        let stop = Arc::new(AtomicBool::new(!faden));
        if faden {
            spawn_ear_thread(rx, Arc::clone(&stand), Arc::clone(&stop))
                .expect("der Faden des Ohrs startet");
        }
        (stand, stop)
    }

    /// Wie [`messe_last`], wahlweise mit dem Ohr: Der Callback schreibt jeden Summenblock in
    /// den Ring, und der echte Faden `hades-ohr` liest ihn auf einem anderen Kern - so, wie es in
    /// der Engine laeuft. Gemessen wird weiterhin nur `fuelle`; der Faden zaehlt nicht in die
    /// Zeit, aber er holt die Cache-Zeilen des Rings zu sich, und genau das sieht der
    /// Mikrobenchmark nicht.
    fn messe_last_ohr(
        tracks: &[GeteilterTrack],
        last: Last,
        takt: bool,
        mit_ohr: bool,
    ) -> (Vec<Lastblock>, Option<Ohrlast>) {
        let periode = std::time::Duration::from_nanos(
            last.frames as u64 * 1_000_000_000 / u64::from(last.rate),
        );
        let mut roh = Vec::with_capacity(KALTE_BLOECKE + WARME_BLOECKE);
        let mut pcm = vec![0.0f32; last.frames * 2];
        for nummer in 0..KALTE_BLOECKE {
            // Wie im Pflichtfall: jeder kalte Block mit neuem Callback und neuem Leserzustand.
            let mut a = aufbau_last(tracks, last);
            if mit_ohr {
                haenge_ohr_an(&mut a, last.rate, false);
            }
            roh.push(lastblock(&mut a, last, true, nummer, &mut pcm));
        }
        let mut a = aufbau_last(tracks, last);
        let ohr = mit_ohr.then(|| haenge_ohr_an(&mut a, last.rate, true));
        for nummer in 0..WARME_BLOECKE {
            let beginn = Instant::now();
            roh.push(lastblock(&mut a, last, false, nummer, &mut pcm));
            if takt && let Some(rest) = periode.checked_sub(beginn.elapsed()) {
                std::thread::sleep(rest);
            }
        }
        let ohrlast = ohr.map(|(stand, stop)| {
            // Der Faden liest alle 25 ms; nach vier Durchgaengen liegt nichts mehr im Ring.
            std::thread::sleep(std::time::Duration::from_millis(100));
            let gelesen = stand.read_at(Instant::now());
            stop.store(true, Ordering::Relaxed);
            Ohrlast {
                angeboten_frames: (WARME_BLOECKE * last.frames) as u64,
                gehoert_frames: gelesen.snapshot.frames_heard,
                verworfen_frames: stand.dropped_frames(),
            }
        });
        (roh, ohrlast)
    }

    /// Was ein Test ueber alle seine Faelle sammelt und am Ende ablegt.
    #[derive(Default)]
    struct Messbericht {
        /// Siehe [`getaktet`]. Gilt fuer `fahre`; die Belastungsprobe laeuft immer als Dauerschleife.
        takt: bool,
        /// Der Pflichtfall tut es - die Produktvorgabe, und `Last::voll` rechnet seine Stimmen mit
        /// Ohr. Hoert das Ohr nicht mit, ist der Fall ungueltig wie ein Block, der den Lastfall nicht
        /// fuhr. Steht als `ohr=` im Kopf der Ablage.
        ohr: bool,
        tabelle: Vec<String>,
        roh: Vec<String>,
        /// Faelle, ueber die der Test urteilt und die nicht halten.
        pflicht_rot: Vec<String>,
        /// Faelle mit einem Block, der den Lastfall nicht gefahren hat - das Messgeraet selbst.
        ungueltig: Vec<String>,
    }

    const TABELLENKOPF: &str = "gruppe,takt,fall,rateHz,frames,periodeUs,warm,medianUs,p99Us,p999Us,maxUs,p999Prozent,maxProzent,ueber30,ueber100,kaltMaxUs,kaltUeber100,zustandsfehler,mass,pflicht,urteil";

    struct Fallzeiten {
        gruppe: &'static str,
        takt: bool,
        fall: String,
        rate: u32,
        frames: usize,
        /// Die Bloecke in Messreihenfolge.
        zeilen: Vec<Rohzeile>,
        erster_fehler: Option<String>,
    }

    #[derive(Clone, Copy, Debug)]
    struct Rohzeile {
        kalt: bool,
        /// Rechenzeit des Blocks (Volltimer) in ns.
        ns: u64,
        /// Ob der Block den Lastfall gefahren hat.
        gueltig: bool,
        /// Beginn des Volltimers in Mikrosekunden ab dem Start dieses Prozesses ([`Prozessuhr`]).
        t_us: i64,
    }

    struct Prozessuhr {
        anker: Instant,
        /// Mikrosekunden vom Prozessstart bis `anker`; `None`, wo das System den Start nicht nennt -
        /// dann zaehlt die Uhr ab dem Anker (`uhr=testbeginn` im Kopf der Ablage).
        anker_ab_start_us: Option<u64>,
    }

    impl Prozessuhr {
        fn us(&self, t: Instant) -> i64 {
            let basis = self.anker_ab_start_us.map_or(0, |us| us as i64);
            match t.checked_duration_since(self.anker) {
                Some(nach) => basis + nach.as_micros() as i64,
                None => basis - self.anker.duration_since(t).as_micros() as i64,
            }
        }

        fn bezug(&self) -> &'static str {
            if self.anker_ab_start_us.is_some() {
                "prozessstart"
            } else {
                "testbeginn"
            }
        }
    }

    fn prozessuhr() -> &'static Prozessuhr {
        static UHR: std::sync::OnceLock<Prozessuhr> = std::sync::OnceLock::new();
        UHR.get_or_init(|| {
            let anker = Instant::now();
            Prozessuhr {
                anker,
                anker_ab_start_us: ab_prozessstart_us(),
            }
        })
    }

    /// Wie lange dieser Prozess schon laeuft, in Mikrosekunden: `GetProcessTimes` (Erzeugungszeit)
    /// gegen `GetSystemTimePreciseAsFileTime` (jetzt), beide UTC in 100 ns seit 1601 (kernel32;
    /// Signaturen wie in `windows` 0.62.2, `Win32::System::Threading` und `SystemInformation`).
    /// Dieselbe Form wie `prozessspeicher` in `sequenzer/polyphonie.rs`.
    #[cfg(windows)]
    fn ab_prozessstart_us() -> Option<u64> {
        #[repr(C)]
        #[derive(Default)]
        struct Dateizeit {
            niedrig: u32,
            hoch: u32,
        }
        #[link(name = "kernel32")]
        unsafe extern "system" {
            fn GetCurrentProcess() -> *mut core::ffi::c_void;
            fn GetProcessTimes(
                prozess: *mut core::ffi::c_void,
                erzeugt: *mut Dateizeit,
                beendet: *mut Dateizeit,
                kern: *mut Dateizeit,
                nutzer: *mut Dateizeit,
            ) -> i32;
            fn GetSystemTimePreciseAsFileTime(jetzt: *mut Dateizeit);
        }
        let mut erzeugt = Dateizeit::default();
        let mut beendet = Dateizeit::default();
        let mut kern = Dateizeit::default();
        let mut nutzer = Dateizeit::default();
        let mut jetzt = Dateizeit::default();
        // SAFETY: Pseudohandle des eigenen Prozesses und Zeiger auf lebende, richtig grosse
        // Strukturen (FILETIME: zwei DWORD).
        let ok = unsafe {
            GetProcessTimes(
                GetCurrentProcess(),
                &mut erzeugt,
                &mut beendet,
                &mut kern,
                &mut nutzer,
            )
        };
        if ok == 0 {
            return None;
        }
        // SAFETY: Zeiger auf eine lebende FILETIME-Struktur.
        unsafe { GetSystemTimePreciseAsFileTime(&mut jetzt) };
        let zahl = |d: &Dateizeit| (u64::from(d.hoch) << 32) | u64::from(d.niedrig);
        zahl(&jetzt).checked_sub(zahl(&erzeugt)).map(|h| h / 10)
    }

    #[cfg(not(windows))]
    fn ab_prozessstart_us() -> Option<u64> {
        None
    }

    impl Messbericht {
        /// Wertet einen Fall aus, druckt seine Zeile und merkt sie fuer die Ablage. `pflicht`
        /// sagt, ob der Test ueber diesen Fall urteilt; gemeldet wird das Urteil immer.
        fn trage_ein(&mut self, z: Fallzeiten, mass: Mass, pflicht: bool) {
            let us = |ns: u64| ns as f64 / 1000.0;
            let prozent = |ns: u64| ns as f64 * f64::from(z.rate) / (z.frames as f64 * 1e9) * 100.0;
            let warm: Vec<u64> = z.zeilen.iter().filter(|r| !r.kalt).map(|r| r.ns).collect();
            let kalt: Vec<u64> = z.zeilen.iter().filter(|r| r.kalt).map(|r| r.ns).collect();
            let fehler = z.zeilen.iter().filter(|r| !r.gueltig).count();
            let v = verteilung(&warm, z.rate, z.frames).expect("ein Fall ohne warme Zeile");
            let kalt_max = kalt.iter().copied().max().unwrap_or(0);
            let kalt_ueber100 = kalt
                .iter()
                .filter(|&&t| ueber_prozent(t, z.rate, z.frames, 100))
                .count();
            // "Kein Block ueber 100 %" gilt fuer jeden Block, auch fuer die kalten.
            let gruen = haelt(mass, &v, z.rate, z.frames) && kalt_ueber100 == 0 && fehler == 0;
            let zeile = format!(
                "{},{},{},{},{},{:.1},{},{:.1},{:.1},{:.1},{:.1},{:.1},{:.1},{},{},{:.1},{},{},{},{},{}",
                z.gruppe,
                if z.takt { "getaktet" } else { "dauerschleife" },
                z.fall,
                z.rate,
                z.frames,
                z.frames as f64 * 1e6 / f64::from(z.rate),
                v.zeilen,
                us(v.median_ns),
                us(v.p99_ns),
                us(v.p999_ns),
                us(v.max_ns),
                prozent(v.p999_ns),
                prozent(v.max_ns),
                v.ueber30,
                v.ueber100,
                us(kalt_max),
                kalt_ueber100,
                fehler,
                mass.name(),
                pflicht,
                if gruen { "haelt" } else { "ROT" }
            );
            println!("PROBE_VOLLLAST_ZEILE,{zeile}");
            for (index, r) in z.zeilen.iter().enumerate() {
                self.roh.push(format!(
                    "{},{},{},{},{},{},{},{},{}",
                    z.gruppe, z.fall, z.rate, z.frames, r.kalt, index, r.ns, r.gueltig, r.t_us
                ));
            }
            if fehler > 0 {
                self.ungueltig.push(format!(
                    "{}/{} {} Hz {} Frames: {fehler} Bloecke, zuerst {}",
                    z.gruppe,
                    z.fall,
                    z.rate,
                    z.frames,
                    z.erster_fehler.as_deref().unwrap_or("?")
                ));
            }
            if pflicht && !gruen {
                self.pflicht_rot.push(zeile.clone());
            }
            self.tabelle.push(zeile);
        }

        fn fahre(&mut self, tracks: &[GeteilterTrack], last: Last, pflicht: bool) {
            self.fahre_mit_mass(tracks, last, VOLLLAST_MASS, pflicht);
        }

        fn fahre_mit_mass(
            &mut self,
            tracks: &[GeteilterTrack],
            last: Last,
            mass: Mass,
            pflicht: bool,
        ) {
            let (roh, ohrlast) = messe_last_ohr(tracks, last, self.takt, self.ohr);
            if let Some(o) = ohrlast
                && !ohr_hoerte_mit(last, &o)
            {
                self.ungueltig.push(format!(
                    "{}/{} {} Hz {} Frames: das Ohr hoerte nicht mit - {o:?}",
                    last.gruppe,
                    last.name(),
                    last.rate,
                    last.frames
                ));
            }
            self.werte_aus_mit_mass(last, &roh, mass, pflicht);
        }

        /// Wertet die Bloecke eines schon gefahrenen Lastfalls aus und traegt ihn ein.
        fn werte_aus(&mut self, last: Last, roh: &[Lastblock], pflicht: bool) {
            self.werte_aus_mit_mass(last, roh, VOLLLAST_MASS, pflicht);
        }

        fn werte_aus_mit_mass(&mut self, last: Last, roh: &[Lastblock], mass: Mass, pflicht: bool) {
            let erster_fehler = roh
                .iter()
                .find(|r| !last_gueltig(last, r))
                .map(|r| format!("{r:?}"));
            let uhr = prozessuhr();
            self.trage_ein(
                Fallzeiten {
                    gruppe: last.gruppe,
                    takt: self.takt,
                    fall: last.name(),
                    rate: last.rate,
                    frames: last.frames,
                    zeilen: roh
                        .iter()
                        .map(|r| Rohzeile {
                            kalt: r.kalt,
                            ns: r.gesamt_ns,
                            gueltig: last_gueltig(last, r),
                            t_us: uhr.us(r.beginn),
                        })
                        .collect(),
                    erster_fehler,
                },
                mass,
                pflicht,
            );
        }

        /// Legt Tabelle und Rohzeiten ab.
        fn lege_ab(&self, test: &str) {
            let ordner = std::env::var_os("HADES_PROBE_ABLAGE").map_or_else(
                || {
                    std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                        .join("..")
                        .join("target/proben/volllast")
                },
                std::path::PathBuf::from,
            );
            let lauf = std::env::var("HADES_PROBE_LAUF").unwrap_or_else(|_| {
                let unix = std::time::SystemTime::now()
                    .duration_since(std::time::UNIX_EPOCH)
                    .map_or(0, |d| d.as_secs());
                format!("unix{unix}")
            });
            std::fs::create_dir_all(&ordner).expect("Ablageordner anlegen");
            let kopf = format!(
                "# test={test} lauf={lauf} takt={} ohr={} uhr={} kalt={KALTE_BLOECKE} warm={WARME_BLOECKE} quantil=naechsterRang schritteJeTakt={SCHRITTE} ratscheMax={RATCHET_MAX} bpmMax={MAX_BPM} stimmenMax={MAX_STIMMEN}",
                if self.takt {
                    "getaktet"
                } else {
                    "dauerschleife"
                },
                if self.ohr { "an" } else { "aus" },
                prozessuhr().bezug()
            );
            let tabelle = ordner.join(format!("{lauf}-{test}-tabelle.csv"));
            let roh = ordner.join(format!("{lauf}-{test}-roh.csv"));
            std::fs::write(
                &tabelle,
                format!("{kopf}\n{TABELLENKOPF}\n{}\n", self.tabelle.join("\n")),
            )
            .expect("Tabelle schreiben");
            std::fs::write(
                &roh,
                format!(
                    "{kopf}\ngruppe,fall,rateHz,frames,kalt,index,ns,gueltig,tUs\n{}\n",
                    self.roh.join("\n")
                ),
            )
            .expect("Rohzeiten schreiben");
            println!(
                "PROBE_VOLLLAST_ABLAGE tabelle={} roh={} faelle={} pflichtRot={} ungueltig={}",
                tabelle.display(),
                roh.display(),
                self.tabelle.len(),
                self.pflicht_rot.len(),
                self.ungueltig.len()
            );
        }
    }

    /// Die acht Owned-Quellen des Pflichtfalls (44,1 / 48 / 96 kHz gemischt) fuer einen Messtest.
    fn mit_owned_quellen(messen: impl FnOnce(&[GeteilterTrack])) {
        assert!(
            !black_box(cfg!(debug_assertions)),
            "die Messung verlangt ein Release-Testbinary"
        );
        heap_gegenprobe();
        // Die Uhr der Rohzeiten einmal lesen, bevor der erste Block faellt.
        let _ = prozessuhr();
        let runtime = tokio::runtime::Builder::new_multi_thread()
            .worker_threads(1)
            .enable_all()
            .build()
            .unwrap();
        let (_broker, tracks) = runtime.block_on(owned_quellen());
        drop(runtime);
        println!("PROBE_VOLLLAST_KOPF,{TABELLENKOPF}");
        messen(&tracks);
    }

    /// Die Kontrolle des Messgeraets: eingespeiste Zeitreihen mit bekanntem p99,9. Die
    /// Auswertung muss ein Rot finden - und ein Gruen stehen lassen.
    #[test]
    fn auswertung_findet_rot_und_laesst_gruen_stehen() {
        // 48 kHz, 480 Frames: die Periode ist 10 ms, 30 % sind 3 ms.
        let (rate, frames) = (48_000, 480);
        let reihe = |ruhig: usize, laut: usize, laut_ns: u64| {
            let mut zeiten = vec![2_000_000u64; ruhig];
            zeiten.extend(std::iter::repeat_n(laut_ns, laut));
            // Die Reihenfolge darf nichts aendern: die lauten Werte nach vorn.
            zeiten.rotate_right(laut);
            verteilung(&zeiten, rate, frames).unwrap()
        };

        // Rot: zwei von tausend Bloecken bei 60 % - das p99,9 (Rang 999) ist einer davon.
        let rot = reihe(998, 2, 6_000_000);
        assert_eq!(
            (rot.zeilen, rot.median_ns, rot.p999_ns, rot.max_ns),
            (1000, 2_000_000, 6_000_000, 6_000_000)
        );
        assert_eq!((rot.ueber30, rot.ueber100), (2, 0));
        assert!(!haelt(Mass::P999, &rot, rate, frames), "p99,9 ueber 30 %");
        assert!(haelt(Mass::KeinBlockUeber100, &rot, rate, frames));

        // Gruen: ein einzelner Block bei 60 % kippt das p99,9 nicht - genau das sagt das Urteil.
        let einer = reihe(999, 1, 6_000_000);
        assert_eq!((einer.p999_ns, einer.max_ns), (2_000_000, 6_000_000));
        assert_eq!((einer.ueber30, einer.ueber100), (1, 0));
        assert!(haelt(Mass::P999, &einer, rate, frames));
        // Nach dem strengeren Mass ("jede Zeile") ist dieselbe Reihe rot.
        assert!(!haelt(Mass::JedeZeile, &einer, rate, frames));

        // Rot: ein einzelner Block ueber 100 % der Periode, das p99,9 selbst haelt.
        let aussetzer = reihe(999, 1, 10_000_001);
        assert_eq!((aussetzer.p999_ns, aussetzer.ueber100), (2_000_000, 1));
        assert!(!haelt(Mass::P999, &aussetzer, rate, frames));
        assert!(!haelt(Mass::KeinBlockUeber100, &aussetzer, rate, frames));
        // Genau 100 % ist kein Block ueber 100 %.
        let grenze100 = reihe(999, 1, 10_000_000);
        assert!(haelt(Mass::P999, &grenze100, rate, frames));

        // Die Schwelle selbst: genau 30 % haelt, eine Nanosekunde mehr nicht.
        assert!(haelt(Mass::P999, &reihe(998, 2, 3_000_000), rate, frames));
        assert!(!haelt(Mass::P999, &reihe(998, 2, 3_000_001), rate, frames));
        // 44,1 kHz, 128 Frames: 30 % sind 870 748,29 ns - keine ganze Zahl.
        assert!(!ueber_prozent(870_748, 44_100, 128, 30));
        assert!(ueber_prozent(870_749, 44_100, 128, 30));

        // Weniger als tausend warme Zeilen halten nie, auch wenn jede einzelne klein ist.
        assert!(!haelt(Mass::P999, &reihe(999, 0, 0), rate, frames));
        assert!(verteilung(&[], rate, frames).is_none());

        // Der Rang selbst: naechster Rang, ab 1 gezaehlt.
        let eins_bis_zehn: Vec<u64> = (1..=10).collect();
        assert_eq!(naechster_rang(&eins_bis_zehn, 500), 5);
        assert_eq!(naechster_rang(&eins_bis_zehn, 990), 10);
        assert_eq!(naechster_rang(&eins_bis_zehn, 901), 10);
        assert_eq!(naechster_rang(&eins_bis_zehn, 900), 9);
        let zweitausend: Vec<u64> = (1..=2000).collect();
        assert_eq!(naechster_rang(&zweitausend, 999), 1998);
        assert_eq!(naechster_rang(&[7], 999), 7);

        // Und die Tabelle traegt das Urteil hinaus: Ein kalter Block ueber 100 % oder ein Block,
        // der den Lastfall nicht gefahren hat, macht einen sonst gruenen Fall rot.
        let fall = |kalt_ns: u64, gueltig: bool| Fallzeiten {
            gruppe: "Kontrolle",
            takt: false,
            fall: "eingespeist".into(),
            rate,
            frames,
            zeilen: std::iter::once(Rohzeile {
                kalt: true,
                ns: kalt_ns,
                gueltig: true,
                t_us: -5,
            })
            .chain((0..1000).map(|i| Rohzeile {
                kalt: false,
                ns: 2_000_000,
                gueltig: gueltig || i != 500,
                t_us: 1_000_000 + i * 10_000,
            }))
            .collect(),
            erster_fehler: None,
        };
        let mut bericht = Messbericht::default();
        bericht.trage_ein(fall(2_000_000, true), Mass::P999, true);
        assert!(bericht.pflicht_rot.is_empty() && bericht.ungueltig.is_empty());
        assert!(bericht.tabelle[0].ends_with(",true,haelt"));
        bericht.trage_ein(fall(10_000_001, true), Mass::P999, true);
        assert_eq!(bericht.pflicht_rot.len(), 1, "kalter Block ueber 100 %");
        bericht.trage_ein(fall(2_000_000, false), Mass::P999, false);
        assert_eq!(bericht.ungueltig.len(), 1, "ein ungueltiger Block");
        assert!(bericht.tabelle[2].ends_with(",false,ROT"));
        assert_eq!(bericht.pflicht_rot.len(), 1, "gemeldet, aber kein Urteil");
        assert_eq!(bericht.roh.len(), 3 * 1001);
        assert_eq!(
            bericht.roh[0],
            "Kontrolle,eingespeist,48000,480,true,0,2000000,true,-5"
        );
        assert_eq!(
            bericht.roh[1000],
            "Kontrolle,eingespeist,48000,480,false,1000,2000000,true,10990000"
        );
        assert!(bericht.roh.iter().all(|z| z.split(',').count() == 9));
    }

    #[test]
    fn rohzeit_zaehlt_ab_dem_prozessstart() {
        let uhr = prozessuhr();
        // Windows nennt den Prozessstart; der Anker liegt danach und hoechstens so lange, wie der
        // Testprozess laeuft (grosszuegig: eine Stunde).
        if cfg!(windows) {
            assert_eq!(uhr.bezug(), "prozessstart");
            let ab_start = uhr
                .anker_ab_start_us
                .expect("GetProcessTimes nennt den Start");
            assert!(ab_start > 0 && ab_start < 3_600_000_000, "{ab_start} us");
        }
        let basis = uhr.us(uhr.anker);
        assert_eq!(basis, uhr.anker_ab_start_us.map_or(0, |us| us as i64));
        let spaeter = uhr.anker + std::time::Duration::from_micros(2_500);
        assert_eq!(uhr.us(spaeter), basis + 2_500);
        if let Some(frueher) = uhr.anker.checked_sub(std::time::Duration::from_micros(700)) {
            assert_eq!(uhr.us(frueher), basis - 700);
        }
        // Ein echter Block: Sein Zeitpunkt liegt zwischen zwei Lesungen der Uhr drumherum.
        let vor = uhr.us(Instant::now());
        let jetzt = Instant::now();
        let nach = uhr.us(Instant::now());
        assert!(vor <= uhr.us(jetzt) && uhr.us(jetzt) <= nach);
        // Ohne Prozessstart: ab dem Anker, und der Kopf sagt es.
        let ohne = Prozessuhr {
            anker: uhr.anker,
            anker_ab_start_us: None,
        };
        assert_eq!((ohne.us(spaeter), ohne.bezug()), (2_500, "testbeginn"));
    }

    #[test]
    fn blockprofile_halten_das_verabschiedete_mass() {
        for rate in [44_100, 48_000] {
            for frames in [128, 480, 1024] {
                let periode = frames as u64 * 1_000_000_000 / u64::from(rate);
                let halb = verteilung(&[periode / 2; WARME_BLOECKE], rate, frames).unwrap();
                assert_eq!(
                    haelt(volllast_mass(frames), &halb, rate, frames),
                    frames == 128,
                    "50 % halten nur das Zusatzprofil, nie die Hausgrenze"
                );
                let drueber = verteilung(&[periode + 1; WARME_BLOECKE], rate, frames).unwrap();
                assert!(!haelt(volllast_mass(frames), &drueber, rate, frames));
            }
        }
    }

    #[test]
    fn spielbarer_aufbau_spielt_aus_dem_muster_und_seine_pruefung_findet_stillstand() {
        heap_gegenprobe();
        let track = Arc::new(TrackPuffer::fuer_test(
            vec![0.02f32; QUELLFRAMES * 2].into_boxed_slice(),
            2,
            48_000,
            QUELLFRAMES,
        ));
        let tracks: Vec<_> = (0..8).map(|_| Arc::clone(&track)).collect();
        let (rate, frames) = (48_000, 480);
        let mut pcm = vec![0.0f32; frames * 2];

        // Nur die Stimmen, kein Deck: Was klingt, kommt aus dem Muster.
        let nur_stimmen = Last {
            decks: 0,
            ..Last::voll("Kontrolle", rate, frames, RATCHET_MAX)
        };
        let mut a = aufbau_last(&tracks, nur_stimmen);
        for nummer in 0..40 {
            let r = lastblock(&mut a, nur_stimmen, false, nummer, &mut pcm);
            assert!(last_gueltig(nur_stimmen, &r), "Block {nummer}: {r:?}");
            assert_eq!(
                a.cb.telemetrie.seq_live_voice_count.load(Ordering::Relaxed),
                u32::from(nur_stimmen.stimmen)
            );
            assert!(!last_gueltig(
                nur_stimmen,
                &Lastblock {
                    seq_sample: r.seq_sample - 1,
                    ..r
                }
            ));
            assert!(!last_gueltig(
                nur_stimmen,
                &Lastblock {
                    stimm_rufe: r.stimm_rufe - 1,
                    ..r
                }
            ));
        }
        // Derselbe Aufbau ohne den Startbefehl (Blocknummer 1 schiebt keinen): Der Sequenzer
        // steht, es bleibt exakt still, und die Pruefung faellt.
        let mut steht = aufbau_last(&tracks, nur_stimmen);
        let r = lastblock(&mut steht, nur_stimmen, false, 1, &mut pcm);
        assert!(!r.seq_laeuft && r.pcm_peak == 0.0, "{r:?}");
        assert!(!last_gueltig(nur_stimmen, &r));

        // Die volle Last und ein Key-Lock-Fall (gleichphasig und versetzt): gueltig, also
        // insbesondere ohne einen einzigen Griff auf den Haufen.
        let voll = Last::voll("Kontrolle", rate, frames, RATCHET_MAX);
        let keylock = Last::nur_decks("Kontrolle", rate, frames, 4);
        let eine_quelle = Last {
            quelle: Some(2),
            ..keylock
        };
        assert_eq!(eine_quelle.name(), "4decks-0stimmen-quelle96000");
        assert_eq!((eine_quelle.quellindex(7), keylock.quellindex(11)), (2, 3));
        for last in [
            voll,
            keylock.mit_keylock(false),
            keylock.mit_keylock(true),
            voll.mit_keylock(true),
            eine_quelle,
        ] {
            let mut a = aufbau_last(&tracks, last);
            for nummer in 0..8 {
                let r = lastblock(&mut a, last, false, nummer, &mut pcm);
                assert!(last_gueltig(last, &r), "{last:?} Block {nummer}: {r:?}");
            }
        }
        assert_eq!(keylock.mit_keylock(true).versatz, DEHNER_HOP / 4);
        // Die volle Last ist die Decke.
        assert_eq!(
            voll.mit_keylock(true).name(),
            "16decks-11stimmen-ratsche4-tempo1.25-keylock-versatz32"
        );
    }

    /// Bei 480/1024: p99,9 der 1000 warmen Bloecke hoechstens 30 % der Periode; bei allen Profilen
    /// kein Block (auch kein kalter) ueber 100 %. Dazu, gemeldet und ohne Urteil, dieselben sechs
    /// Faelle mit einem Ausloeser je Platz.
    ///
    /// Mit dem Ohr: Die Stimmenzahl ist mit Ohr gerechnet (`Last::voll`), und das Ohr ist die
    /// Vorgabe der Engine - also misst der Pflichtfall auch mit ihm: Abgriff im Callback, der echte
    /// Faden `hades-ohr` liest.
    #[test]
    #[ignore = "Pflichtfall: nur im eigenen seriellen Release-Messfenster"]
    fn spielbare_volllast_p999_max30_release() {
        let mut bericht = Messbericht {
            takt: getaktet(),
            ohr: true,
            ..Messbericht::default()
        };
        mit_owned_quellen(|tracks| {
            for (gruppe, ratsche, pflicht) in
                [("pflicht", RATCHET_MAX, true), ("ohne-ratsche", 1, false)]
            {
                for rate in [44_100, 48_000] {
                    for frames in [128, 480, 1024] {
                        bericht.fahre_mit_mass(
                            tracks,
                            Last::voll(gruppe, rate, frames, ratsche),
                            volllast_mass(frames),
                            pflicht,
                        );
                    }
                }
            }
        });
        bericht.lege_ab("volllast");
        assert!(
            bericht.ungueltig.is_empty(),
            "der Lastfall lief nicht wie behauptet: {:#?}",
            bericht.ungueltig
        );
        assert!(
            bericht.pflicht_rot.is_empty(),
            "spielbare Volllast haelt das Mass nicht ({}):\n{TABELLENKOPF}\n{}",
            VOLLLAST_MASS.name(),
            bericht.pflicht_rot.join("\n")
        );
    }

    /// Optionaler Diagnoseweg, kein Ersatz fuer den Pflichttest. Beide Varianten rufen
    /// exakt denselben Last-/Schwellentest im selben Binary.
    #[test]
    #[ignore = "optionale Prozess-QoS-A/B-Diagnose, nur seriell getaktet in Release"]
    fn spielbare_volllast_qos_diagnose_release() {
        qos_diagnose::fahre(getaktet(), spielbare_volllast_p999_max30_release);
    }

    /// Welcher Zustand faehrt, sagt `HADES_OHR` - dieselbe Variable und dieselbe Lesart wie in der
    /// Engine: an, ausser sie ist `0`. Ein Prozess faehrt einen Zustand.
    #[test]
    #[ignore = "Ohr an/aus unter Volllast: nur im eigenen seriellen Release-Messfenster"]
    fn ohr_volllast_getrennt_gemeldet_release() {
        let mit_ohr = ohr_schalter(std::env::var_os("HADES_OHR").as_deref());
        let gruppe = if mit_ohr { "ohr-an" } else { "ohr-aus" };
        let mut bericht = Messbericht {
            takt: getaktet(),
            // Gemessen wird unten ueber `messe_last_ohr`; das Feld traegt den Zustand in den Kopf.
            ohr: mit_ohr,
            ..Messbericht::default()
        };
        let mut ohrlasten = Vec::new();
        mit_owned_quellen(|tracks| {
            for frames in [480, 128] {
                let last = Last::voll(gruppe, 48_000, frames, RATCHET_MAX);
                let (roh, ohrlast) = messe_last_ohr(tracks, last, bericht.takt, mit_ohr);
                bericht.werte_aus(last, &roh, false);
                println!(
                    "PROBE_OHR_ZEILE,{gruppe},{},{},{frames},{}",
                    if bericht.takt {
                        "getaktet"
                    } else {
                        "dauerschleife"
                    },
                    last.rate,
                    ohrlast.map_or_else(
                        || "keinOhr".to_string(),
                        |o| format!(
                            "angebotenFrames={},gehoertFrames={},verworfenFrames={}",
                            o.angeboten_frames, o.gehoert_frames, o.verworfen_frames
                        )
                    )
                );
                ohrlasten.push((last, ohrlast));
            }
        });
        bericht.lege_ab(gruppe);
        assert!(bericht.ungueltig.is_empty(), "{:#?}", bericht.ungueltig);
        for (last, ohrlast) in ohrlasten {
            assert_eq!(ohrlast.is_some(), mit_ohr);
            if let Some(o) = ohrlast {
                assert!(
                    ohr_hoerte_mit(last, &o),
                    "{} Frames: das Ohr hoerte nicht mit - {o:?}",
                    last.frames
                );
            }
        }
    }

    /// Die Kontrolle zum Test darueber, im gewoehnlichen Testlauf: Der Aufbau "mit Ohr" haengt
    /// das Ohr wirklich ein - der Callback schreibt jeden Frame in den Ring, der echte Faden hoert
    /// ihn -, und der Aufbau "ohne" tut es nicht. Ein Vergleich an/aus, bei dem beide Seiten
    /// dasselbe fuehren, maesse sonst zweimal denselben Zustand. Dazu die Lesart des Schalters.
    #[test]
    fn ohr_aufbau_haengt_das_ohr_wirklich_ein_und_der_schalter_nimmt_es_heraus() {
        use std::ffi::OsStr;
        assert!(ohr_schalter(None), "ohne Variable laeuft das Ohr");
        assert!(!ohr_schalter(Some(OsStr::new("0"))));
        assert!(ohr_schalter(Some(OsStr::new("1"))));
        assert!(
            ohr_schalter(Some(OsStr::new(""))),
            "nur genau 0 schaltet aus"
        );

        // Ein Ton mit ganzen Perioden in der Quelle (64 Frames, 750 Hz): Die Schleife des Decks ist
        // nahtlos, und der Pegel haengt an keinem Gleichanteil.
        let ton: Vec<f32> = (0..QUELLFRAMES)
            .flat_map(|n| {
                let x = 0.2 * (std::f32::consts::TAU * (n % 64) as f32 / 64.0).sin();
                [x, x]
            })
            .collect();
        let track = Arc::new(TrackPuffer::fuer_test(
            ton.into_boxed_slice(),
            2,
            48_000,
            QUELLFRAMES,
        ));
        let tracks: Vec<_> = (0..8).map(|_| Arc::clone(&track)).collect();
        let (rate, frames, bloecke) = (48_000u32, 480usize, 50usize);
        let last = Last::nur_decks("Kontrolle", rate, frames, 2);
        let mut pcm = vec![0.0f32; frames * 2];

        let mut mit = aufbau_last(&tracks, last);
        let (stand, stop) = haenge_ohr_an(&mut mit, rate, true);
        for nummer in 0..bloecke {
            let r = lastblock(&mut mit, last, false, nummer, &mut pcm);
            assert!(
                last_gueltig(last, &r),
                "mit Ohr, Block {nummer}: {r:?} - der Abgriff darf den Haufen nicht beruehren"
            );
        }
        // 50 Bloecke zu 480 Frames sind genau fuenf Teilstuecke; der Faden liest alle 25 ms.
        let alles = (bloecke * frames) as u64;
        let frist = Instant::now() + std::time::Duration::from_secs(5);
        let gehoert = loop {
            let gelesen = stand.read_at(Instant::now());
            if gelesen.snapshot.frames_heard >= alles {
                break gelesen;
            }
            assert!(
                Instant::now() < frist,
                "der Faden hoerte nur {} von {alles} Frames",
                gelesen.snapshot.frames_heard
            );
            std::thread::sleep(std::time::Duration::from_millis(10));
        };
        stop.store(true, Ordering::Relaxed);
        assert_eq!(gehoert.snapshot.frames_heard, alles);
        assert_eq!(stand.dropped_frames(), 0);
        // Und er hoerte die Decks, nicht Nullen: Das mittlere Quadrat der Summe ist nicht null.
        let quadrat = gehoert.snapshot.mean_square.expect("vier Teilstuecke");
        assert!(quadrat[0] > 0.0 && quadrat[1] > 0.0, "{quadrat:?}");

        let mut ohne = aufbau_last(&tracks, last);
        for nummer in 0..bloecke {
            let r = lastblock(&mut ohne, last, false, nummer, &mut pcm);
            assert!(last_gueltig(last, &r), "ohne Ohr, Block {nummer}: {r:?}");
        }
        assert!(ohne.cb.ear.is_none(), "ohne Ohr haengt nichts im Callback");
        assert!(mit.cb.ear.is_some());
    }

    #[test]
    fn pflichtfall_rechnet_und_misst_mit_dem_ohr() {
        heap_gegenprobe();
        let track = Arc::new(TrackPuffer::fuer_test(
            vec![0.02f32; QUELLFRAMES * 2].into_boxed_slice(),
            2,
            48_000,
            QUELLFRAMES,
        ));
        let tracks: Vec<_> = (0..8).map(|_| Arc::clone(&track)).collect();
        let frames = 480;
        let mut pcm = vec![0.0f32; frames * 2];
        let faellt = |a: &mut Aufbau, last: Last, pcm: &mut [f32]| {
            (0..8).any(|nummer| !last_gueltig(last, &lastblock(a, last, false, nummer, pcm)))
        };
        for (rate, mit_ohr, ohne_ohr) in [(44_100u32, 14u8, 15u8), (48_000, 11, 12)] {
            let voll = Last::voll("Kontrolle", rate, frames, RATCHET_MAX);
            let ohne_ohr_gerechnet =
                super::super::engine::live_grenze(crate::deck::MAX_KANAELE, 0, rate as f32)
                    .min(MAX_STIMMEN) as u8;
            assert_eq!((voll.stimmen, ohne_ohr_gerechnet), (mit_ohr, ohne_ohr));

            let mut a = aufbau_last(&tracks, voll);
            haenge_ohr_an(&mut a, rate, false);
            assert!(
                !faellt(&mut a, voll, &mut pcm),
                "{rate} Hz: mit Ohr gerechnet, mit Ohr gemessen"
            );

            let zuviel = Last {
                stimmen: ohne_ohr_gerechnet,
                ..voll
            };
            let mut b = aufbau_last(&tracks, zuviel);
            haenge_ohr_an(&mut b, rate, false);
            assert!(
                faellt(&mut b, zuviel, &mut pcm),
                "{rate} Hz: ohne Ohr gerechnet, mit Ohr gemessen - das Budget muesste eine Stimme abgeben"
            );
            let mut c = aufbau_last(&tracks, zuviel);
            assert!(
                !faellt(&mut c, zuviel, &mut pcm),
                "{rate} Hz: ohne Ohr traegt es {ohne_ohr}"
            );
        }

        // Die Pruefung, mit der der Pflichttest (`fahre` mit `ohr: true`) einen Fall ungueltig nennt,
        // in dem das Ohr nicht mithoerte: Hoechstens ein Teilstueck (100 ms) darf am Ende fehlen,
        // Verworfenes zaehlt als angeboten. Ob das Ohr am echten Faden hoert, belegt
        // `ohr_aufbau_haengt_das_ohr_wirklich_ein_und_der_schalter_nimmt_es_heraus`.
        let last = Last::voll("Kontrolle", 48_000, frames, RATCHET_MAX);
        let angeboten = (WARME_BLOECKE * frames) as u64;
        let teil = 4_800;
        let ohrlast = |gehoert: u64, verworfen: u64| Ohrlast {
            angeboten_frames: angeboten,
            gehoert_frames: gehoert,
            verworfen_frames: verworfen,
        };
        assert!(ohr_hoerte_mit(last, &ohrlast(angeboten, 0)));
        assert!(ohr_hoerte_mit(last, &ohrlast(angeboten - teil + 1, 0)));
        assert!(!ohr_hoerte_mit(last, &ohrlast(angeboten - teil, 0)));
        assert!(ohr_hoerte_mit(
            last,
            &ohrlast(angeboten - 10 * teil, 10 * teil)
        ));
        assert!(!ohr_hoerte_mit(last, &ohrlast(0, 0)));

        // Die Zeitpunkte der Bloecke steigen in Messreihenfolge und liegen nach dem
        // Prozessstart.
        let uhr = prozessuhr();
        let mut d = aufbau_last(&tracks, last);
        let zeiten: Vec<i64> = (0..8)
            .map(|nummer| uhr.us(lastblock(&mut d, last, false, nummer, &mut pcm).beginn))
            .collect();
        assert!(zeiten.windows(2).all(|p| p[0] <= p[1]), "{zeiten:?}");
        assert!(zeiten[0] >= uhr.us(uhr.anker), "{zeiten:?}");
    }

    /// Keine 30-%-Hausgrenze fuer dieses Zusatzprofil.
    #[test]
    #[ignore = "96 kHz getrennt gemeldet: nur im eigenen seriellen Release-Messfenster"]
    fn probe_96khz_getrennt_gemeldet_release() {
        let mut bericht = Messbericht {
            takt: getaktet(),
            ..Messbericht::default()
        };
        mit_owned_quellen(|tracks| {
            for frames in [128, 480] {
                let decks = crate::deck::MAX_KANAELE as u8;
                bericht.fahre_mit_mass(
                    tracks,
                    Last::nur_decks("96khz-nur-decks", 96_000, frames, decks),
                    Mass::KeinBlockUeber100,
                    true,
                );
                bericht.fahre_mit_mass(
                    tracks,
                    Last::voll("96khz-voll", 96_000, frames, RATCHET_MAX),
                    Mass::KeinBlockUeber100,
                    true,
                );
            }
        });
        bericht.lege_ab("96khz");
        assert!(bericht.ungueltig.is_empty(), "{:#?}", bericht.ungueltig);
        assert!(bericht.pflicht_rot.is_empty(), "{:#?}", bericht.pflicht_rot);
    }

    /// Wo die Zeit der spielbaren Volllast bleibt - gemeldet, ohne Urteil:
    ///
    /// * je Pflichtfall die zwei Haelften einzeln.
    /// * was die Ratenwandlung eines Decks kostet: sechzehn Decks, die alle dieselbe Quelle
    ///   lesen - einmal mit der Rate des Geraets (durchgereicht), einmal mit jeder der zwei
    ///   anderen (gewandelt);
    #[test]
    #[ignore = "Zerlegung getrennt gemeldet: nur im eigenen seriellen Release-Messfenster"]
    fn zerlegung_getrennt_gemeldet_release() {
        let mut bericht = Messbericht {
            takt: getaktet(),
            ..Messbericht::default()
        };
        mit_owned_quellen(|tracks| {
            let alle = crate::deck::MAX_KANAELE as u8;
            for rate in [44_100, 48_000] {
                for frames in [128, 480, 1024] {
                    bericht.fahre(
                        tracks,
                        Last::nur_decks("haelfte-nur-decks", rate, frames, alle),
                        false,
                    );
                    bericht.fahre(
                        tracks,
                        Last {
                            decks: 0,
                            ..Last::voll("haelfte-nur-stimmen", rate, frames, RATCHET_MAX)
                        },
                        false,
                    );
                }
            }
            // QUELLRATEN[0..3] sind 44,1, 48 und 96 kHz.
            for (rate, frames) in [(48_000, 480), (48_000, 128), (44_100, 480), (96_000, 480)] {
                for quelle in 0..3u8 {
                    bericht.fahre(
                        tracks,
                        Last {
                            quelle: Some(quelle),
                            ..Last::nur_decks("deckquelle", rate, frames, alle)
                        },
                        false,
                    );
                }
            }
            for frames in [128, 480] {
                for decks in [2u8, 4, 8, 12, 16] {
                    bericht.fahre(
                        tracks,
                        Last::nur_decks("96khz-treppe", 96_000, frames, decks),
                        false,
                    );
                }
            }
        });
        bericht.lege_ab("zerlegung");
        assert!(bericht.ungueltig.is_empty(), "{:#?}", bericht.ungueltig);
    }

    /// Je Deckzahl 2, 4, 8 und 16 dieselben Decks ohne Key-Lock, mit Key-Lock bei Tempo 1,25
    /// gleichphasig (alle Dehner suchen im selben Block - der schlimmste Fall) und versetzt (die
    /// Suchen verteilen sich ueber einen Hop - der gewoehnliche); dazu sechzehn Decks bei Tempo
    /// 1,25 ohne Key-Lock (ist es der Dehner oder das Tempo?) und die volle Last mit Key-Lock.
    /// Aus der Treppe folgt, bis zu wie vielen Decks die Hausregel mit Key-Lock haelt.
    #[test]
    #[ignore = "Key-Lock getrennt gemeldet: nur im eigenen seriellen Release-Messfenster"]
    fn keylock_treppe_getrennt_gemeldet_release() {
        let mut bericht = Messbericht {
            takt: getaktet(),
            ..Messbericht::default()
        };
        mit_owned_quellen(|tracks| {
            for frames in [480, 128] {
                for decks in [2u8, 4, 8, 16] {
                    let ohne = Last::nur_decks("keylock-ohne", 48_000, frames, decks);
                    bericht.fahre(tracks, ohne, false);
                    bericht.fahre(
                        tracks,
                        Last {
                            gruppe: "keylock-gleichphasig",
                            ..ohne.mit_keylock(false)
                        },
                        false,
                    );
                    bericht.fahre(
                        tracks,
                        Last {
                            gruppe: "keylock-versetzt",
                            ..ohne.mit_keylock(true)
                        },
                        false,
                    );
                }
                bericht.fahre(
                    tracks,
                    Last {
                        gruppe: "tempo-ohne-keylock",
                        tempo: KEYLOCK_TEMPO,
                        ..Last::nur_decks("", 48_000, frames, 16)
                    },
                    false,
                );
                bericht.fahre(
                    tracks,
                    Last {
                        gruppe: "voll-keylock-versetzt",
                        ..Last::voll("", 48_000, frames, RATCHET_MAX).mit_keylock(true)
                    },
                    false,
                );
            }
        });
        bericht.lege_ab("keylock");
        assert!(bericht.ungueltig.is_empty(), "{:#?}", bericht.ungueltig);
    }

    // Testcode, nicht im Echtzeitpfad.

    const TEMPI: [f64; 2] = [1.08, 0.92];
    const NACHLADEN_ALLE: usize = 150;
    /// Die Ladefolge innerhalb eines Zyklus: Pause, fuenf Bloecke Ausklang, Laden, Starten.
    const PAUSE_BEI: usize = 10;
    const LADEN_BEI: usize = 15;
    const START_BEI: usize = 16;

    /// Eine Stufe der Zerlegung.
    #[derive(Clone, Copy, Debug)]
    struct Laststufe {
        name: &'static str,
        decks: u8,
        /// Tempo +-8 % (gerade/ungerade Decks); sonst 1,0.
        tempo: bool,
        /// Wie viele der Decks Key-Lock tragen (die ersten); die uebrigen spielen ohne.
        keylock_decks: u8,
        /// Der Weg der Suche des Dehners (nur im Test umstellbar, `dsp::wsola::SUCHWEG`).
        suche: Suchweg,
        /// Je Block zwei Faderzuege (a, b) und zwei Filterzuege (c, d) ueber den Ring.
        zuege: bool,
        /// Alle [`NACHLADEN_ALLE`] Bloecke ein Deck: Pause, Laden, Starten.
        nachladen: bool,
        /// Das Ohr mit seinem echten Faden (die Vorgabe der Engine).
        ohr: bool,
    }

    impl Laststufe {
        const fn grund(name: &'static str) -> Self {
            Self {
                name,
                decks: crate::deck::MAX_KANAELE as u8,
                tempo: false,
                keylock_decks: 0,
                suche: Suchweg::Spuren,
                zuege: false,
                nachladen: false,
                ohr: false,
            }
        }

        /// Der ganze Lastfall mit sechzehn Key-Lock-Decks und dem gegebenen Suchweg.
        const fn volllast(name: &'static str, suche: Suchweg) -> Self {
            Self {
                name,
                decks: crate::deck::MAX_KANAELE as u8,
                tempo: true,
                keylock_decks: crate::deck::MAX_KANAELE as u8,
                suche,
                zuege: true,
                nachladen: true,
                ohr: true,
            }
        }
    }

    /// Die Stufen in ihrer Reihenfolge. Jede unterscheidet sich von ihrer Bezugsstufe in genau einer Last. Dahinter drei
    /// Stufen fuer die Frage, was das Einschalten des Key-Locks kostet: der ganze Lastfall ohne Key-Lock (dasselbe
    /// Tempo, Varispeed) bei sechzehn Decks und derselbe bei zwei Decks mit und ohne Key-Lock.
    fn laststufen() -> [Laststufe; 12] {
        let alle = crate::deck::MAX_KANAELE as u8;
        let keylock = |name, suche| Laststufe {
            tempo: true,
            keylock_decks: alle,
            suche,
            ..Laststufe::grund(name)
        };
        let s5 = keylock("5-keylock", Suchweg::Spuren);
        let s6 = Laststufe {
            name: "6-zuege",
            zuege: true,
            ..s5
        };
        let s7 = Laststufe {
            name: "7-nachladen",
            nachladen: true,
            ..s6
        };
        [
            Laststufe::grund("1-grund"),
            Laststufe {
                tempo: true,
                ..Laststufe::grund("2-tempo")
            },
            keylock("3-keylock-ohne-suche", Suchweg::Aus),
            keylock("4-keylock-suche-vorher", Suchweg::WieVorher),
            s5,
            s6,
            s7,
            Laststufe::volllast("8-volllast", Suchweg::Spuren),
            Laststufe::volllast("9-volllast-suche-vorher", Suchweg::WieVorher),
            Laststufe {
                keylock_decks: 0,
                ..Laststufe::volllast("10-volllast-ohne-keylock", Suchweg::Spuren)
            },
            Laststufe {
                decks: 2,
                keylock_decks: 2,
                ..Laststufe::volllast("11-volllast-2decks", Suchweg::Spuren)
            },
            Laststufe {
                decks: 2,
                keylock_decks: 0,
                ..Laststufe::volllast("12-volllast-2decks-ohne-keylock", Suchweg::Spuren)
            },
        ]
    }

    /// Stellt den Suchweg des Dehners fuer diesen Faden um und beim Ende zurueck.
    struct SuchwegGriff(Suchweg);

    impl SuchwegGriff {
        fn neu(weg: Suchweg) -> Self {
            Self(SUCHWEG.with(|z| z.replace(weg)))
        }
    }

    impl Drop for SuchwegGriff {
        fn drop(&mut self) {
            SUCHWEG.with(|z| z.set(self.0));
        }
    }

    /// Was ein Deck beim Aufbau (und beim Nachladen) bekommt: Quelle reihum, -18 dB, die Schleife ueber die
    /// Quelle, das Tempo der Stufe und - fuer die ersten `keylock_decks` - Key-Lock.
    fn deckbefehle_b(
        tracks: &[GeteilterTrack],
        stufe: Laststufe,
        i: usize,
        quelle: usize,
    ) -> Vec<AudioBefehl> {
        let deck = DeckId::neu(i as u8).expect("gueltiger bestehender Mixerkanal");
        let mut befehle = vec![
            AudioBefehl::DeckLade(deck, Arc::clone(&tracks[quelle % tracks.len()])),
            AudioBefehl::DeckGainDb(deck, -18.0),
            AudioBefehl::DeckLoop(deck, 0, QUELLFRAMES as u64),
        ];
        if stufe.tempo {
            befehle.push(AudioBefehl::DeckPitch(deck, TEMPI[i % 2]));
        }
        if i < usize::from(stufe.keylock_decks) {
            befehle.push(AudioBefehl::DeckKeylock(deck, true));
        }
        befehle
    }

    /// Der Aufbau einer Stufe: der leere Aufbau, darauf die Decks, ihre Starts um `HOP / decks` versetzt (der
    /// gewoehnliche Fall der Key-Lock-Treppe), danach derselbe Vorlauf wie im Pflichtfall.
    fn aufbau_stufe(
        tracks: &[GeteilterTrack],
        stufe: Laststufe,
        rate: u32,
        frames: usize,
    ) -> Aufbau {
        let decks = usize::from(stufe.decks);
        let mut a = aufbau_mit(
            tracks,
            Fall {
                rate,
                frames,
                mischkanale: stufe.decks,
                glide: false,
            },
            false,
            false,
        );
        let mut pause = vec![0.0f32; DEHNER_HOP / decks * 2];
        for i in 0..decks {
            for befehl in deckbefehle_b(tracks, stufe, i, i) {
                assert!(a.cb.mixer.befehl(befehl).is_none());
            }
            let deck = DeckId::neu(i as u8).expect("gueltiger bestehender Mixerkanal");
            assert!(a.cb.mixer.befehl(AudioBefehl::DeckPlay(deck)).is_none());
            a.cb.fuelle(&mut pause);
        }
        a.cb.fuelle(&mut [0.0f32; 384]);
        for i in 0..decks {
            let deck = a.cb.mixer.deck(DeckId::neu(i as u8).unwrap());
            assert!(deck.laeuft());
            let tempo = if stufe.tempo { TEMPI[i % 2] } else { 1.0 };
            assert!((deck.pitch() - tempo).abs() < f64::EPSILON);
        }
        a
    }

    /// Ein gemessener Block einer Stufe. Wie `lastblock`: der Volltimer umfasst alles von vor dem Ring bis nach der
    /// Rueckkehr aus `fuelle`, auch die Befehle der Zuege und des Nachladens.
    fn m2block(
        a: &mut Aufbau,
        tracks: &[GeteilterTrack],
        stufe: Laststufe,
        rate: u32,
        kalt: bool,
        nummer: usize,
        pcm: &mut [f32],
    ) -> (Lastblock, bool) {
        let frames = pcm.len() / 2;
        let decks = usize::from(stufe.decks);
        // Der Muellring wird ausserhalb des Timers geleert: Das Nachladen gibt die alte Quelle dorthin ab.
        while a._muell_rx.pop().is_ok() {}
        let zyklus = nummer % NACHLADEN_ALLE;
        let ladedeck = if decks > 4 {
            4 + (nummer / NACHLADEN_ALLE) % (decks - 4)
        } else {
            decks - 1
        };
        let mut befehle: Vec<AudioBefehl> = Vec::with_capacity(8);
        if stufe.zuege {
            let phase = std::f64::consts::TAU * (nummer * frames) as f64 / f64::from(rate);
            befehle.push(AudioBefehl::DeckGainDb(
                DeckId::A,
                (-9.0 + 9.0 * (phase / 4.0).sin()) as f32,
            ));
            befehle.push(AudioBefehl::DeckGainDb(
                DeckId::B,
                (-9.0 + 9.0 * (phase / 4.0).cos()) as f32,
            ));
            let filter = (0.5 * (phase / 5.0).sin()) as f32;
            befehle.push(AudioBefehl::DeckFilter(
                DeckId::neu(2).unwrap(),
                filter,
                0.7,
            ));
            befehle.push(AudioBefehl::DeckFilter(
                DeckId::neu(3).unwrap(),
                -filter,
                0.7,
            ));
        }
        if stufe.nachladen && !kalt {
            let deck = DeckId::neu(ladedeck as u8).unwrap();
            match zyklus {
                PAUSE_BEI => befehle.push(AudioBefehl::DeckPause(deck)),
                LADEN_BEI => befehle.extend(deckbefehle_b(
                    tracks,
                    stufe,
                    ladedeck,
                    ladedeck + 3 * (nummer / NACHLADEN_ALLE + 1),
                )),
                START_BEI => befehle.push(AudioBefehl::DeckPlay(deck)),
                _ => {}
            }
        }
        crate::haufenzaehler::nullen();
        let start = Instant::now();
        let mut sende_fehler = 0;
        for befehl in befehle.drain(..) {
            if a.sender.push(befehl).is_err() {
                sende_fehler += 1;
            }
        }
        a.cb.fuelle(pcm);
        let gesamt_ns = start.elapsed().as_nanos() as u64;
        let alloc_bytes = crate::haufenzaehler::gezaehlt();
        let alloc_rufe = crate::haufenzaehler::rufe();
        let frei_bytes = crate::haufenzaehler::freigegeben();
        let pcm_finite = pcm.iter().all(|x| x.is_finite());
        let pcm_peak = pcm.iter().fold(0.0f32, |peak, x| peak.max(x.abs()));
        black_box(&*pcm);
        let deck_laeuft = (0..decks)
            .filter(|&i| a.cb.mixer.deck(DeckId::neu(i as u8).unwrap()).laeuft())
            .count();
        // Waehrend ein Deck nachlaedt, ruht es.
        let ruht_eins = stufe.nachladen && !kalt && (PAUSE_BEI..START_BEI).contains(&zyklus);
        let decks_ok = deck_laeuft == decks - usize::from(ruht_eins);
        let keylock_ok = (0..decks).all(|i| {
            let deck = a.cb.mixer.deck(DeckId::neu(i as u8).unwrap());
            deck.keylock_deckel() == 0
        });
        let block = Lastblock {
            kalt,
            nummer,
            beginn: start,
            gesamt_ns,
            sende_fehler,
            offen: a.cb.befehle.slots(),
            deck_laeuft,
            seq_laeuft: false,
            seq_bpm: 0.0,
            seq_stimmen: 0,
            seq_sample: 0,
            stimm_rufe: 0,
            alloc_bytes,
            alloc_rufe,
            frei_bytes,
            pcm_finite,
            pcm_peak,
        };
        let gueltig = sende_fehler == 0
            && block.offen == 0
            && alloc_bytes == 0
            && alloc_rufe == 0
            && frei_bytes == 0
            && pcm_finite
            && pcm_peak > 0.001
            && decks_ok
            && keylock_ok;
        (block, gueltig)
    }

    /// Faehrt eine Stufe: zwanzig kalte Bloecke (je ein frischer Aufbau) und tausend warme, wahlweise getaktet.
    fn messe_m2(
        tracks: &[GeteilterTrack],
        stufe: Laststufe,
        rate: u32,
        frames: usize,
        takt: bool,
    ) -> (Vec<(Lastblock, bool)>, Option<Ohrlast>) {
        let _griff = SuchwegGriff::neu(stufe.suche);
        let periode =
            std::time::Duration::from_nanos(frames as u64 * 1_000_000_000 / u64::from(rate));
        let mut roh = Vec::with_capacity(KALTE_BLOECKE + WARME_BLOECKE);
        let mut pcm = vec![0.0f32; frames * 2];
        for nummer in 0..KALTE_BLOECKE {
            let mut a = aufbau_stufe(tracks, stufe, rate, frames);
            if stufe.ohr {
                haenge_ohr_an(&mut a, rate, false);
            }
            roh.push(m2block(&mut a, tracks, stufe, rate, true, nummer, &mut pcm));
        }
        let mut a = aufbau_stufe(tracks, stufe, rate, frames);
        let ohr = stufe.ohr.then(|| haenge_ohr_an(&mut a, rate, true));
        for nummer in 0..WARME_BLOECKE {
            let beginn = Instant::now();
            roh.push(m2block(
                &mut a, tracks, stufe, rate, false, nummer, &mut pcm,
            ));
            if takt && let Some(rest) = periode.checked_sub(beginn.elapsed()) {
                std::thread::sleep(rest);
            }
        }
        let ohrlast = ohr.map(|(stand, stop)| {
            std::thread::sleep(std::time::Duration::from_millis(100));
            let gelesen = stand.read_at(Instant::now());
            stop.store(true, Ordering::Relaxed);
            Ohrlast {
                angeboten_frames: (WARME_BLOECKE * frames) as u64,
                gehoert_frames: gelesen.snapshot.frames_heard,
                verworfen_frames: stand.dropped_frames(),
            }
        });
        (roh, ohrlast)
    }

    impl Messbericht {
        /// Faehrt eine Stufe, traegt sie ein und gibt Median und p99,9 der warmen Bloecke zurueck (ns).
        fn fahre_stufe(
            &mut self,
            tracks: &[GeteilterTrack],
            stufe: Laststufe,
            rate: u32,
            frames: usize,
            pflicht: bool,
        ) -> (u64, u64) {
            let (roh, ohrlast) = messe_m2(tracks, stufe, rate, frames, self.takt);
            if let Some(o) = ohrlast {
                let last = Last::nur_decks("laststufen", rate, frames, stufe.decks);
                if !ohr_hoerte_mit(last, &o) {
                    self.ungueltig.push(format!(
                        "laststufen/{} {rate} Hz {frames} Frames: das Ohr hoerte nicht mit - {o:?}",
                        stufe.name
                    ));
                }
            }
            let erster_fehler = roh
                .iter()
                .find(|(_, gueltig)| !gueltig)
                .map(|(r, _)| format!("{r:?}"));
            let uhr = prozessuhr();
            let warm: Vec<u64> = roh
                .iter()
                .filter(|(r, _)| !r.kalt)
                .map(|(r, _)| r.gesamt_ns)
                .collect();
            let v = verteilung(&warm, rate, frames).expect("tausend warme Bloecke");
            self.trage_ein(
                Fallzeiten {
                    gruppe: "laststufen",
                    takt: self.takt,
                    fall: format!("{}decks-{}", stufe.decks, stufe.name),
                    rate,
                    frames,
                    zeilen: roh
                        .iter()
                        .map(|(r, gueltig)| Rohzeile {
                            kalt: r.kalt,
                            ns: r.gesamt_ns,
                            gueltig: *gueltig,
                            t_us: uhr.us(r.beginn),
                        })
                        .collect(),
                    erster_fehler,
                },
                VOLLLAST_MASS,
                pflicht,
            );
            (v.median_ns, v.p999_ns)
        }
    }

    /// Was jede Komponente je Block kostet, als Unterschied zweier Stufen:
    ///
    /// * Tempo +-8 % ohne Key-Lock - der Wandler der Decks (2 - 1);
    /// * der Rahmen des Key-Locks ohne Suche - Nachschub der Quelle (1,08- bzw. 0,92-mal so viele Frames, gelesen mit
    ///   der Ratenwandlung), Fenster, Kopien (3 - 1);
    /// * die Suche des Dehners auf zwei Wegen (4 - 3 und 5 - 3);
    /// * Fader- und Filterzuege (6 - 5), Nachladen (7 - 6), das Ohr (8 - 7).
    #[test]
    #[ignore = "Sechzehn Decks, Zerlegung: nur im eigenen seriellen Release-Messfenster"]
    fn callback_16d_zerlegung_getrennt_gemeldet_release() {
        let mut bericht = Messbericht {
            takt: getaktet(),
            ohr: true,
            ..Messbericht::default()
        };
        let (rate, frames) = (48_000u32, 480usize);
        let mut werte = Vec::new();
        mit_owned_quellen(|tracks| {
            for stufe in laststufen() {
                werte.push((
                    stufe.name,
                    bericht.fahre_stufe(tracks, stufe, rate, frames, false),
                ));
            }
        });
        let wert = |name: &str| {
            werte
                .iter()
                .find(|(n, _)| *n == name)
                .map(|(_, w)| *w)
                .expect("Stufe gefahren")
        };
        let us = |ns: i128| ns as f64 / 1000.0;
        let differenz = |oben: &str, unten: &str| {
            let (mo, po) = wert(oben);
            let (mu, pu) = wert(unten);
            (
                us(i128::from(mo) - i128::from(mu)),
                us(i128::from(po) - i128::from(pu)),
            )
        };
        let (grund_median, grund_p999) = wert("1-grund");
        let mut zeilen = vec![(
            "mixer-und-16-decks".to_string(),
            (us(i128::from(grund_median)), us(i128::from(grund_p999))),
        )];
        for (name, oben, unten) in [
            ("tempo-wandler", "2-tempo", "1-grund"),
            (
                "keylock-rahmen-nachschub-fenster",
                "3-keylock-ohne-suche",
                "1-grund",
            ),
            (
                "wsola-suche-vorher",
                "4-keylock-suche-vorher",
                "3-keylock-ohne-suche",
            ),
            ("wsola-suche-spuren", "5-keylock", "3-keylock-ohne-suche"),
            ("fader-filter-zuege", "6-zuege", "5-keylock"),
            ("nachladen", "7-nachladen", "6-zuege"),
            ("ohr", "8-volllast", "7-nachladen"),
            (
                "volllast-gesamt-suche-vorher-minus-spuren",
                "9-volllast-suche-vorher",
                "8-volllast",
            ),
            // Was kostet das Einschalten des Key-Locks gegenueber demselben Deck bei demselben Tempo ohne? Bei
            // sechzehn und bei zwei Decks, sonst der ganze Lastfall.
            (
                "keylock-gegen-varispeed-16-decks",
                "8-volllast",
                "10-volllast-ohne-keylock",
            ),
            (
                "keylock-gegen-varispeed-2-decks",
                "11-volllast-2decks",
                "12-volllast-2decks-ohne-keylock",
            ),
        ] {
            zeilen.push((name.to_string(), differenz(oben, unten)));
        }
        let periode_us = frames as f64 * 1e6 / f64::from(rate);
        let mut text = format!(
            "# Sechzehn Decks, Komponenten, {rate} Hz, {frames} Frames, Periode {periode_us:.1} us, takt={}\nkomponente,medianUs,p999Us,medianProzent\n",
            if bericht.takt {
                "getaktet"
            } else {
                "dauerschleife"
            }
        );
        for (name, (median, p999)) in &zeilen {
            let zeile = format!(
                "{name},{median:.1},{p999:.1},{:.2}",
                median / periode_us * 100.0
            );
            println!("PROBE_KOMPONENTE,{zeile}");
            text.push_str(&zeile);
            text.push('\n');
        }
        bericht.lege_ab("laststufen-zerlegung");
        let ordner = std::env::var_os("HADES_PROBE_ABLAGE").map_or_else(
            || {
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("..")
                    .join("target/proben/volllast")
            },
            std::path::PathBuf::from,
        );
        let lauf = std::env::var("HADES_PROBE_LAUF").unwrap_or_else(|_| "ohne-name".to_string());
        std::fs::write(
            ordner.join(format!("{lauf}-laststufen-komponenten.csv")),
            text,
        )
        .expect("Komponenten schreiben");
        assert!(bericht.ungueltig.is_empty(), "{:#?}", bericht.ungueltig);
    }

    /// Je Block rechnet der Mixer in Stufen (`engine::zerlegung`): der Sequenzer mit seinen Stimmen, die Quellen an
    /// der Summe, das Lesen der Decks (getrennt nach Durchreichen und Wandeln), Trim, Bandfaktoren, Isolator, Filter,
    /// Insert und Effektfolge, die Pegelmesser, Fader/Crossfader/Send/Summe, der Master vor dem Effekt samt
    /// Summenregler, die Ausgangsstufe mit True-Peak und das Blockende; dazu das Ohr (der Abgriff im Callback) und die
    /// Summe der Stufen. Daneben derselbe Fall am echten `fuelle` (Zeile `gesamt-fuelle`).
    ///
    /// Je Stufe Median und p99,9 der 1000 warmen Bloecke.
    #[test]
    #[ignore = "Zerlegung an der Lastkante, nur im eigenen seriellen Release-Messfenster"]
    fn kante_zerlegung_getrennt_gemeldet_release() {
        use super::super::engine::zerlegung::{STUFEN, Weg, Zerlegungspuffer};
        let takt = getaktet();
        let mut text = format!(
            "# Zerlegung an der Lastkante, takt={}, ohr=an, warm={WARME_BLOECKE}\nrateHz,frames,weg,stufe,medianUs,p999Us,medianProzent,p999Prozent\n",
            if takt { "getaktet" } else { "dauerschleife" }
        );
        let zeile =
            |text: &mut String, rate: u32, frames: usize, weg: &str, stufe: &str, werte: &[u64]| {
                let v = verteilung(werte, rate, frames).expect("warme Bloecke");
                let prozent = |ns: u64| ns as f64 * f64::from(rate) / (frames as f64 * 1e9) * 100.0;
                let z = format!(
                    "{rate},{frames},{weg},{stufe},{:.1},{:.1},{:.2},{:.2}",
                    v.median_ns as f64 / 1000.0,
                    v.p999_ns as f64 / 1000.0,
                    prozent(v.median_ns),
                    prozent(v.p999_ns)
                );
                println!("PROBE_KANTE,{z}");
                text.push_str(&z);
                text.push('\n');
            };
        mit_owned_quellen(|tracks| {
            for (rate, frames) in [
                (44_100u32, 480usize),
                (48_000, 480),
                (44_100, 1024),
                (48_000, 1024),
            ] {
                let last = Last::voll("kante", rate, frames, RATCHET_MAX);
                let durchreichen = (0..usize::from(last.decks))
                    .filter(|&i| QUELLRATEN[last.quellindex(i)] == rate)
                    .fold(0u16, |m, i| m | (1 << i));
                let periode = std::time::Duration::from_nanos(
                    frames as u64 * 1_000_000_000 / u64::from(rate),
                );
                for (weg, name) in [(Weg::Einzeln, "einzeln"), (Weg::Block, "block")] {
                    let mut a = aufbau_last(tracks, last);
                    let (_stand, stop) = haenge_ohr_an(&mut a, rate, true);
                    a.cb.mixer.ear_sources.enabled = true;
                    let mut pcm = vec![0.0f32; frames * 2];
                    // Der erste Block ueber den Callback startet den Sequenzer, wie im Pflichtfall.
                    let start = lastblock(&mut a, last, false, 0, &mut pcm);
                    assert!(last_gueltig(last, &start), "{start:?}");
                    let mut p = Zerlegungspuffer::neu(frames);
                    let mut je_stufe: Vec<Vec<u64>> =
                        vec![Vec::with_capacity(WARME_BLOECKE); STUFEN.len() + 2];
                    for _ in 0..WARME_BLOECKE {
                        let beginn = Instant::now();
                        let mut z = [0u64; STUFEN.len()];
                        a.cb.mixer.zerlegt_rendern_fuer_test(
                            &mut pcm,
                            &mut p,
                            durchreichen,
                            weg,
                            &mut z,
                        );
                        let t = Instant::now();
                        write_ear_block(&mut a.cb.ear, &pcm, 2);
                        let ohr = t.elapsed().as_nanos() as u64;
                        assert!(pcm.iter().all(|x| x.is_finite()));
                        for (k, wert) in z.iter().enumerate() {
                            je_stufe[k].push(*wert);
                        }
                        je_stufe[STUFEN.len()].push(ohr);
                        je_stufe[STUFEN.len() + 1].push(z.iter().sum::<u64>() + ohr);
                        if takt && let Some(rest) = periode.checked_sub(beginn.elapsed()) {
                            std::thread::sleep(rest);
                        }
                    }
                    stop.store(true, Ordering::Relaxed);
                    assert!(
                        pcm.iter().any(|x| x.abs() > 0.001),
                        "die Zerlegung rechnete Stille"
                    );
                    for (k, stufe) in STUFEN.iter().enumerate() {
                        zeile(&mut text, rate, frames, name, stufe, &je_stufe[k]);
                    }
                    zeile(
                        &mut text,
                        rate,
                        frames,
                        name,
                        "ohr",
                        &je_stufe[STUFEN.len()],
                    );
                    zeile(
                        &mut text,
                        rate,
                        frames,
                        name,
                        "summe-der-stufen",
                        &je_stufe[STUFEN.len() + 1],
                    );
                }
                // Derselbe Fall am echten Callback, wie der Pflichtfall ihn misst.
                let (roh, ohrlast) = messe_last_ohr(tracks, last, takt, true);
                assert!(ohrlast.is_some_and(|o| ohr_hoerte_mit(last, &o)));
                assert!(roh.iter().all(|r| last_gueltig(last, r)));
                let warm: Vec<u64> = roh
                    .iter()
                    .filter(|r| !r.kalt)
                    .map(|r| r.gesamt_ns)
                    .collect();
                zeile(&mut text, rate, frames, "fuelle", "gesamt-fuelle", &warm);
            }
        });
        let ordner = std::env::var_os("HADES_PROBE_ABLAGE").map_or_else(
            || {
                std::path::Path::new(env!("CARGO_MANIFEST_DIR"))
                    .join("..")
                    .join("target/proben/volllast")
            },
            std::path::PathBuf::from,
        );
        let lauf = std::env::var("HADES_PROBE_LAUF").unwrap_or_else(|_| "ohne-name".to_string());
        std::fs::create_dir_all(&ordner).expect("Ablageordner anlegen");
        std::fs::write(ordner.join(format!("{lauf}-kante-zerlegung.csv")), text)
            .expect("Zerlegung schreiben");
    }

    /// Kontrolle im selben Lauf.
    #[test]
    #[ignore = "Sechzehn Decks, Urteil: nur im eigenen seriellen Release-Messfenster"]
    fn callback_16d_keylock_haelt_p999_release() {
        let mut bericht = Messbericht {
            takt: getaktet(),
            ohr: true,
            ..Messbericht::default()
        };
        let mut gegenprobe_rot = false;
        mit_owned_quellen(|tracks| {
            let mut median_betrieb = 0u64;
            for rate in [48_000u32, 44_100] {
                let (median, _) = bericht.fahre_stufe(
                    tracks,
                    Laststufe::volllast("volllast", Suchweg::Spuren),
                    rate,
                    480,
                    true,
                );
                if rate == 48_000 {
                    median_betrieb = median;
                }
            }
            // Die Kontrolle soll rot sein; sie steht ohne Pflicht in der Tabelle, ihr Rot entscheidet hier.
            let (median_vorher, p999) = bericht.fahre_stufe(
                tracks,
                Laststufe::volllast("volllast-Kontrolle-suche-vorher", Suchweg::WieVorher),
                48_000,
                480,
                false,
            );
            gegenprobe_rot = ueber_prozent(p999, 48_000, 480, 30)
                || u128::from(median_vorher) * 10 >= u128::from(median_betrieb) * 13;
        });
        bericht.lege_ab("laststufen-urteil");
        assert!(
            bericht.ungueltig.is_empty(),
            "der Lastfall lief nicht wie behauptet: {:#?}",
            bericht.ungueltig
        );
        assert!(
            bericht.pflicht_rot.is_empty(),
            "sechzehn Key-Lock-Decks halten das Mass nicht ({}):\n{TABELLENKOPF}\n{}",
            VOLLLAST_MASS.name(),
            bericht.pflicht_rot.join("\n")
        );
        assert!(
            gegenprobe_rot,
            "die Kontrolle (vollstaendige Suche) hielt das Mass und blieb unter dem 1,3-fachen Median - die Messung sieht den Unterschied nicht"
        );
    }

    #[test]
    #[ignore = "Belastungsprobe: nur im eigenen seriellen Release-Messfenster"]
    fn owned_sampler_voller_callback_belastungsprobe_max100_release() {
        let mut bericht = Messbericht::default();
        mit_owned_quellen(|tracks| {
            let mut faelle = Vec::with_capacity(16);
            for (rate, frames) in [
                (48_000, 128),
                (96_000, 128),
                (96_000, 480),
                (48_000, 480),
                (48_000, 1024),
                (96_000, 1024),
            ] {
                for mischkanale in [16, 8] {
                    faelle.push(Fall {
                        rate,
                        frames,
                        mischkanale,
                        glide: false,
                    });
                }
            }
            for (rate, frames) in [(48_000, 128), (96_000, 128), (96_000, 480), (48_000, 1024)] {
                faelle.push(Fall {
                    rate,
                    frames,
                    mischkanale: 16,
                    glide: true,
                });
            }
            for fall in faelle {
                let roh = messe(tracks, fall);
                let erster_fehler = roh
                    .iter()
                    .find(|r| !ist_gueltig(fall, r))
                    .map(|r| format!("{r:?}"));
                bericht.trage_ein(
                    Fallzeiten {
                        gruppe: "belastung",
                        takt: false,
                        fall: format!(
                            "{}kanaele-{}",
                            fall.mischkanale,
                            if fall.glide {
                                "8glide-je-block"
                            } else {
                                "32anschlaege-je-block"
                            }
                        ),
                        rate: fall.rate,
                        frames: fall.frames,
                        zeilen: roh
                            .iter()
                            .map(|r| Rohzeile {
                                kalt: r.kalt,
                                ns: r.gesamt_ns as u64,
                                gueltig: ist_gueltig(fall, r),
                                t_us: prozessuhr().us(r.beginn),
                            })
                            .collect(),
                        erster_fehler,
                    },
                    Mass::KeinBlockUeber100,
                    true,
                );
            }
        });
        bericht.lege_ab("belastung");
        assert!(
            bericht.ungueltig.is_empty(),
            "echte Stimmen-/Heapgegenprobe rot: {:#?}",
            bericht.ungueltig
        );
        assert!(
            bericht.pflicht_rot.is_empty(),
            "Belastungsprobe: Block ueber 100 % der Periode:\n{TABELLENKOPF}\n{}",
            bericht.pflicht_rot.join("\n")
        );
    }
}
