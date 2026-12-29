//! Messwerte, die der Audio-Thread meldet.
//!
//! Der Callback darf nicht loggen und nichts allozieren. Alles, was er mitteilen
//! kann, geht deshalb durch Atomics. Der Steuer-Thread liest sie und macht daraus
//! lesbare Meldungen und WebSocket-Ereignisse.
//!
//! Rust hat kein stabiles `AtomicF32`.

use std::sync::LazyLock;
use std::sync::atomic::{AtomicBool, AtomicI32, AtomicU32, AtomicU64, Ordering};
use std::time::{Duration, Instant};

use crate::deck::MAX_KANAELE;

/// Zusammengehöriger Master-Stereoblock; ein Leser wartet nie auf den Callback.
#[derive(Debug, Default)]
pub struct StereoTelemetrie {
    stand: AtomicU32,
    spitze_links: AtomicU32,
    spitze_rechts: AtomicU32,
    rms_links: AtomicU32,
    rms_rechts: AtomicU32,
    korrelation: AtomicU32,
    frames: AtomicU32,
    /// Mitte, Seite und bitgleiche Kanäle desselben Blocks.
    mitte_rms: AtomicU32,
    seite_rms: AtomicU32,
    kanaele_gleich: AtomicBool,
}

impl StereoTelemetrie {
    pub fn setze(&self, s: super::dsp::StereoStand) {
        self.stand.fetch_add(1, Ordering::AcqRel);
        // Der Release-Zaun gehört zwischen den Zählschritt und die Datenstores: Die Doku zu
        // `std::sync::atomic::fence` verlangt für die Synchronisation mit dem Acquire-Zaun des Lesers einen
        // Release-Zaun, *gefolgt von* einem atomaren Schreibzugriff — hier den Datenstores. Ohne ihn darf ein Leser ein
        // neues Datum sehen und trotzdem noch den alten geraden Stand lesen: ein unerkannter Torn Read.
        std::sync::atomic::fence(Ordering::Release);
        self.spitze_links
            .store(s.spitze_links.to_bits(), Ordering::Relaxed);
        self.spitze_rechts
            .store(s.spitze_rechts.to_bits(), Ordering::Relaxed);
        self.rms_links
            .store(s.rms_links.to_bits(), Ordering::Relaxed);
        self.rms_rechts
            .store(s.rms_rechts.to_bits(), Ordering::Relaxed);
        self.korrelation.store(
            s.korrelation.unwrap_or(f32::NAN).to_bits(),
            Ordering::Relaxed,
        );
        self.frames.store(s.frames, Ordering::Relaxed);
        self.mitte_rms
            .store(s.mitte_rms.to_bits(), Ordering::Relaxed);
        self.seite_rms
            .store(s.seite_rms.to_bits(), Ordering::Relaxed);
        self.kanaele_gleich
            .store(s.kanaele_gleich, Ordering::Relaxed);
        // Release veröffentlicht den vollständigen Block; ungerader Stand heißt Schreibphase.
        self.stand.fetch_add(1, Ordering::Release);
    }

    pub fn lies(&self) -> Option<super::dsp::StereoStand> {
        for _ in 0..3 {
            let vorher = self.stand.load(Ordering::Acquire);
            if vorher == 0 || vorher & 1 != 0 {
                continue;
            }
            let k = f32::from_bits(self.korrelation.load(Ordering::Relaxed));
            let s = super::dsp::StereoStand {
                spitze_links: f32::from_bits(self.spitze_links.load(Ordering::Relaxed)),
                spitze_rechts: f32::from_bits(self.spitze_rechts.load(Ordering::Relaxed)),
                rms_links: f32::from_bits(self.rms_links.load(Ordering::Relaxed)),
                rms_rechts: f32::from_bits(self.rms_rechts.load(Ordering::Relaxed)),
                korrelation: k.is_finite().then_some(k),
                frames: self.frames.load(Ordering::Relaxed),
                mitte_rms: f32::from_bits(self.mitte_rms.load(Ordering::Relaxed)),
                seite_rms: f32::from_bits(self.seite_rms.load(Ordering::Relaxed)),
                kanaele_gleich: self.kanaele_gleich.load(Ordering::Relaxed),
            };
            // Alle Datenloads müssen vor der abschließenden Standprüfung bleiben.
            std::sync::atomic::fence(Ordering::Acquire);
            if self.stand.load(Ordering::Relaxed) == vorher {
                return Some(s);
            }
        }
        None
    }
}

/// Nummer und Bedienzeit werden als ein konsistenter Messsatz gelesen.
/// Enthalten sind Sendermutex-Wartezeit, Warteschlange und Callbackblock;
/// WebSocket-Eingang und physische DAC-Latenz sind eigene Messstrecken.
#[derive(Debug, Clone, Copy, serde::Serialize)]
#[serde(rename_all = "camelCase")]
pub struct TransportMessung {
    pub nummer: u64,
    pub bedien_ms: f64,
}

#[derive(Debug, Default)]
pub struct TransportMessstelle {
    stand: AtomicU64,
    nummer: AtomicU64,
    dauer_ns: AtomicU64,
    gueltig: AtomicBool,
}
impl TransportMessstelle {
    pub(super) fn setze(&self, nummer: u64, dauer_ns: Option<u64>) {
        self.stand.fetch_add(1, Ordering::Relaxed);
        std::sync::atomic::fence(Ordering::Release);
        self.nummer.store(nummer, Ordering::Relaxed);
        self.dauer_ns
            .store(dauer_ns.unwrap_or(0), Ordering::Relaxed);
        self.gueltig.store(dauer_ns.is_some(), Ordering::Relaxed);
        self.stand.fetch_add(1, Ordering::Release);
    }
    pub fn lies(&self) -> Option<TransportMessung> {
        for _ in 0..3 {
            let vorher = self.stand.load(Ordering::Acquire);
            if vorher == 0 || vorher & 1 != 0 {
                continue;
            }
            let nummer = self.nummer.load(Ordering::Relaxed);
            let dauer_ns = self.dauer_ns.load(Ordering::Relaxed);
            let gueltig = self.gueltig.load(Ordering::Relaxed);
            std::sync::atomic::fence(Ordering::Acquire);
            if self.stand.load(Ordering::Relaxed) == vorher {
                return gueltig.then_some(TransportMessung {
                    nummer,
                    bedien_ms: dauer_ns as f64 / 1_000_000.0,
                });
            }
        }
        None
    }
}

/// Messwerte eines einzelnen Decks.
#[derive(Debug, Default)]
pub struct DeckTelemetrie {
    /// Kohärenter nominaler Programmrest mit gelatchter Endwarnung.
    pub rest_messung: super::deck_rest::DeckRestMessstelle,
    /// Laufender Zustand der lokalen Instrumentenquelle, vom Callback bestaetigt.
    pub sequenzer: DeckSeqTelemetrie,
    /// Ob ein Track geladen ist.
    pub hat_track: AtomicBool,
    /// Ob das Deck gerade spielt.
    pub laeuft: AtomicBool,
    /// Nummer des letzten im Callback bestätigten Decktransports. 0: noch keine
    /// Bestätigung dieser Streamgeneration. Leser laden Acquire vor dem Zustand.
    pub transport_angewendet: AtomicU64,
    /// Transfermarke nach einem tatsächlich gerenderten Callbackblock.
    pub transfer_angewendet: AtomicU64,
    pub transport_messung: TransportMessstelle,
    pub am_ende: AtomicBool,
    /// Die gehörte Stelle in Frames der Datei, nicht des Geräts. Unter Key-Lock liegt sie hinter dem Lesekopf;
    /// der steht daneben in [`Self::lesekopf`].
    pub position: AtomicU64,
    /// Der Lesekopf in Frames der Datei plus eins; 0: noch nichts gemeldet, dann gilt `position`.
    lesekopf_plus_eins: AtomicU64,
    /// Gesamtlänge des Tracks in Frames.
    pub frames: AtomicU64,
    /// Abtastrate des Tracks. Weicht sie von der Geräterate ab, rechnet das Deck den
    /// Unterschied in seine Schrittweite ein.
    pub rate: AtomicU32,
    /// Der Callback schreibt den lokalen Deckzaehler einmal je Hostblock.
    pub stream_unterlaeufe: AtomicU64,
    /// Der Callback schreibt den lokalen Deckzähler einmal je Hostblock.
    pub keylock_deckel: AtomicU64,
    /// Der Tempofaktor als `f32`-Bits. 1,0 ist Originalgeschwindigkeit.
    pitch_bits: AtomicU32,
    /// Ob gerade eine Schleife läuft, und wo sie liegt.
    pub loop_an: AtomicBool,
    /// Tatsächlich angewendeter freiwilliger Nahtmodus dieser Deckquelle.
    pub loop_naht_sanft: AtomicBool,
    pub loop_von: AtomicU64,
    pub loop_bis: AtomicU64,
    /// 0: aus. Sonst nichtnegative f64-Datei-Frames als Bits + 1.
    /// Ein Atomic bindet Modus und Uhr auch waehrend eines Umschaltens.
    slip_position_bits: AtomicU64,
    /// Kanalpegel hinter dem Fader, linear, als `f32`-Bits.
    spitze_bits: AtomicU32,
    rms_bits: AtomicU32,
    gehalten_bits: AtomicU32,
    /// Derselbe Kanalpegel vor dem Fader. Eigene Felder und kein zweites
    /// `DeckTelemetrie`: Beide Werte entstehen im selben Callback-Durchlauf und gehören
    /// in denselben Bericht.
    vor_spitze_bits: AtomicU32,
    vor_rms_bits: AtomicU32,
    vor_gehalten_bits: AtomicU32,
    /// Was der Kanalzug wirklich anlegt: die Faktoren der Glaetter von Kanalfader, Crossfader und Effekt-Send am Ende
    /// eines Blocks, als `f32`-Bits. Nicht der Wunsch der Hand (`mischung` spiegelt ihn), sondern derselbe Wert, mit dem
    /// die Mischschleife rechnet - auch wenn eine Zeitlinie den Fader oder Send schreibt. Drei einzelne Atomics, kein
    /// gemeinsamer Schnappschuss: Wer liest, bekommt je Faktor den Stand am Ende eines der letzten Bloecke, und die
    /// drei koennen aus zwei aufeinanderfolgenden Bloecken stammen (siehe `kanal_wirksam`).
    wirksam_fader_bits: AtomicU32,
    wirksam_xfade_bits: AtomicU32,
    wirksam_send_bits: AtomicU32,
    /// Ob der Callback die drei Faktoren schon einmal geschrieben hat; Release nach den drei Stores.
    wirksam_da: AtomicBool,
}

/// Kleine Laufzeitdaten je Deck; Muster und Klangparameter bleiben im Steuerpfad.
#[derive(Debug, Default)]
pub struct DeckSeqTelemetrie {
    pub vorhanden: AtomicBool,
    pub laeuft: AtomicBool,
    pub schritt: AtomicU32,
    pub bpm_bits: AtomicU32,
    pub note: AtomicU32,
    pub platz: AtomicU32,
    pub klingt: AtomicU32,
    pub glied: AtomicU32,
    pub durchlauf: AtomicU32,
    pub ketten_laenge: AtomicU32,
    pub stimmen: AtomicU32,
    pub clips: AtomicU64,
    pub belegung: AtomicU32,
    pub belegung_plaetze: [AtomicU64; super::SLOTS],
}

impl DeckSeqTelemetrie {
    pub fn melde(&self, seq: Option<&super::Sequenzer>) {
        if let Some(s) = seq {
            let (glied, durchlauf) = s.kettenstand();
            self.laeuft.store(s.laeuft(), Ordering::Relaxed);
            self.schritt
                .store(s.aktueller_schritt() as u32, Ordering::Relaxed);
            self.bpm_bits
                .store((s.bpm() as f32).to_bits(), Ordering::Relaxed);
            self.note.store(u32::from(s.bass_note()), Ordering::Relaxed);
            self.platz
                .store(s.bearbeiteter_platz() as u32, Ordering::Relaxed);
            self.klingt
                .store(s.klingender_platz() as u32, Ordering::Relaxed);
            self.glied.store(glied as u32, Ordering::Relaxed);
            self.durchlauf
                .store(u32::from(durchlauf), Ordering::Relaxed);
            self.ketten_laenge
                .store(s.ketten_laenge() as u32, Ordering::Relaxed);
            self.stimmen
                .store(s.aktive_stimmen() as u32, Ordering::Relaxed);
            self.clips.store(s.clip_maske(), Ordering::Relaxed);
            self.belegung.store(s.belegung(), Ordering::Relaxed);
            for (ziel, wert) in self.belegung_plaetze.iter().zip(s.belegung_plaetze()) {
                ziel.store(wert, Ordering::Relaxed);
            }
        }
        self.vorhanden.store(seq.is_some(), Ordering::Release);
    }
}

impl DeckTelemetrie {
    /// Was man hört und wo gelesen wird, in Frames der Datei. Zwei Stores je Deck und Block.
    pub(crate) fn setze_stelle(&self, gehoert: u64, lesekopf: u64) {
        self.position.store(gehoert, Ordering::Relaxed);
        self.lesekopf_plus_eins
            .store(lesekopf.saturating_add(1), Ordering::Relaxed);
    }

    /// Wo das Deck gerade liest: Danach richtet sich der Vorhalt der Streamquelle, nicht nach dem Gehörten.
    pub fn lesekopf(&self) -> u64 {
        match self.lesekopf_plus_eins.load(Ordering::Relaxed) {
            0 => self.position.load(Ordering::Relaxed),
            kopf => kopf - 1,
        }
    }

    pub(super) fn setze_slip_position(&self, frame: Option<f64>) {
        self.slip_position_bits.store(
            frame.map_or(0, |f| f.to_bits().wrapping_add(1)),
            Ordering::Release,
        );
    }

    /// Nur Testfixtures ausserhalb des Audiomoduls duerfen den echten Schreiber verwenden.
    #[cfg(test)]
    pub(crate) fn setze_slip_position_fuer_test(&self, frame: Option<f64>) {
        self.setze_slip_position(frame);
    }

    pub fn slip_position(&self) -> Option<f64> {
        let bits = self.slip_position_bits.load(Ordering::Acquire);
        (bits != 0).then(|| f64::from_bits(bits.wrapping_sub(1)))
    }

    pub fn setze_pegel(&self, spitze: f32, rms: f32, gehalten: f32) {
        self.spitze_bits.store(spitze.to_bits(), Ordering::Relaxed);
        self.rms_bits.store(rms.to_bits(), Ordering::Relaxed);
        self.gehalten_bits
            .store(gehalten.to_bits(), Ordering::Relaxed);
    }

    pub fn setze_pitch(&self, faktor: f32) {
        self.pitch_bits.store(faktor.to_bits(), Ordering::Relaxed);
    }

    pub fn pitch(&self) -> f32 {
        let p = f32::from_bits(self.pitch_bits.load(Ordering::Relaxed));
        // Ein frisch gebautes Feld steht auf 0 — das wäre Stillstand statt
        // Originalgeschwindigkeit.
        if p > 0.0 { p } else { 1.0 }
    }

    pub fn gehalten(&self) -> f32 {
        f32::from_bits(self.gehalten_bits.load(Ordering::Relaxed))
    }

    pub fn spitze(&self) -> f32 {
        f32::from_bits(self.spitze_bits.load(Ordering::Relaxed))
    }

    pub fn rms(&self) -> f32 {
        f32::from_bits(self.rms_bits.load(Ordering::Relaxed))
    }

    /// Der Kanalpegel vor dem Fader.
    pub fn setze_pegel_vor_fader(&self, spitze: f32, rms: f32, gehalten: f32) {
        self.vor_spitze_bits
            .store(spitze.to_bits(), Ordering::Relaxed);
        self.vor_rms_bits.store(rms.to_bits(), Ordering::Relaxed);
        self.vor_gehalten_bits
            .store(gehalten.to_bits(), Ordering::Relaxed);
    }

    pub fn vor_spitze(&self) -> f32 {
        f32::from_bits(self.vor_spitze_bits.load(Ordering::Relaxed))
    }

    pub fn vor_rms(&self) -> f32 {
        f32::from_bits(self.vor_rms_bits.load(Ordering::Relaxed))
    }

    pub fn vor_gehalten(&self) -> f32 {
        f32::from_bits(self.vor_gehalten_bits.load(Ordering::Relaxed))
    }

    /// Die angelegten Faktoren des Kanalzugs. Vier Stores, kein Heap, kein Lock - im Callback erlaubt.
    pub fn setze_kanal_wirksam(&self, fader: f32, crossfader: f32, send: f32) {
        self.wirksam_fader_bits
            .store(fader.to_bits(), Ordering::Relaxed);
        self.wirksam_xfade_bits
            .store(crossfader.to_bits(), Ordering::Relaxed);
        self.wirksam_send_bits
            .store(send.to_bits(), Ordering::Relaxed);
        self.wirksam_da.store(true, Ordering::Release);
    }

    /// `(fader, crossfader, send)` wie zuletzt angelegt, oder `None`, solange der Callback sie nie geschrieben hat - dann
    /// waere eine 0 eine Behauptung ("Fader zu"), keine Messung.
    ///
    /// Kein Schnappschuss eines Blocks: Die drei Werte werden einzeln gelesen, waehrend der Callback sie je Block
    /// nacheinander schreibt. Jeder Faktor ist der Stand am Ende eines der letzten Bloecke; liegt ein Blockende zwischen
    /// den drei Loads, stammen sie aus zwei aufeinanderfolgenden Bloecken (wird der Leser laenger als einen Block
    /// unterbrochen, auch aus weiter auseinanderliegenden).
    pub fn kanal_wirksam(&self) -> Option<(f32, f32, f32)> {
        if !self.wirksam_da.load(Ordering::Acquire) {
            return None;
        }
        Some((
            f32::from_bits(self.wirksam_fader_bits.load(Ordering::Relaxed)),
            f32::from_bits(self.wirksam_xfade_bits.load(Ordering::Relaxed)),
            f32::from_bits(self.wirksam_send_bits.load(Ordering::Relaxed)),
        ))
    }
}

// ── Der Takt: wie puenktlich der Callback drankommt

/// Nullpunkt aller Zeitstempel dieses Prozesses.
///
/// Ein gemeinsamer Bezugspunkt, damit Steuer-Pfad und Callback ueber
/// dieselbe Zahl reden. `Instant` selbst laesst sich nicht in ein Atomic
/// legen; die Nanosekunden seit diesem Punkt schon.
static NULLPUNKT: LazyLock<Instant> = LazyLock::new(Instant::now);

/// Im Callback erlaubt: `Instant::now` ist unter Windows ein
/// `QueryPerformanceCounter` — keine Allokation, kein Lock, kein I/O. Der
/// erste Aufruf baut den `LazyLock` auf; deshalb wird er beim Aufbau des
/// Streams einmal aus dem Steuer-Thread gerufen (siehe `Takt::wecke`).
#[inline]
pub fn jetzt_ns() -> u64 {
    NULLPUNKT.elapsed().as_nanos() as u64
}

/// Ein schon vorhandener Callbackeintritt in derselben vorgewärmten Prozessepoche.
/// Kein neuer Timeraufruf: fuelle nimmt sein existentes Instant mit bis nach PCM.
#[inline]
pub(super) fn zeitpunkt_ns(zeitpunkt: Instant) -> u64 {
    zeitpunkt.saturating_duration_since(*NULLPUNKT).as_nanos() as u64
}

/// Vier je Oktave ab einer Mikrosekunde: 64 Eimer decken 1 us bis 65 ms ab, mit
/// rund 19 % Auflösung. Ein Median braucht eine Verteilung, und eine Verteilung im
/// Callback geht nur als Zaehlfeld — sortieren duerfte er nicht.
pub const EIMER: usize = 64;

/// In welchen Eimer eine Dauer faellt.
///
/// Monoton steigend, damit Median und Perzentil ueberhaupt einen Sinn haben, und
/// umkehrbar: Zu jedem Index gibt es eine Dauer, die genau dort landet.
/// Gerechnet wird in Viertel-Mikrosekunden.
#[inline]
pub fn eimer(ns: u64) -> usize {
    // Vier Zaehleinheiten je Mikrosekunde.
    let vier = ns / 250;
    if vier < 4 {
        return 0;
    }
    let oktave = 63 - u64::from(vier.leading_zeros());
    // `oktave >= 2`, weil `vier >= 4`. Der Index waechst um vier je Oktave.
    let stufe = oktave - 2;
    if stufe >= 16 {
        return EIMER - 1;
    }
    let unter = (vier >> stufe) & 3;
    (stufe * 4 + unter) as usize
}

/// Die untere Grenze eines Eimers in Nanosekunden — die exakte
/// Umkehrung von [`eimer`].
///
/// Nanosekunden und nicht Mikrosekunden: Die Grenzen liegen auf Vierteln
/// einer Mikrosekunde, und eine Ganzzahl in Mikrosekunden haette sie
/// zusammenfallen lassen.
pub fn eimer_untergrenze_ns(i: usize) -> u64 {
    let stufe = (i / 4) as u64;
    let unter = (i % 4) as u64;
    ((4 + unter) << stufe) * 250
}

/// Reine Auskunft, vom Steuer-Thread aus den Atomics gelesen.
#[derive(Debug, Clone, Copy, Default)]
pub struct TaktFenster {
    /// Sollperiode in Millisekunden, wie der Callback sie sieht.
    pub periode_ms: f32,
    pub luecke_max_ms: f32,
    /// Luecken ueber 1,5 bzw. 2 Perioden.
    pub luecken15: u64,
    pub luecken2: u64,
    /// Gemessene Rechenzeiten oberhalb der Periode desselben Blocks.
    /// Eintrittsluecken und vom Geraet gemeldete Unterlaeufe sind eigene Werte.
    pub deadline_ueberschreitungen: u64,
    /// Dauer im Callback: die ganze Verteilung, nicht nur ihr Rand.
    pub dauer_max_ms: f32,
    pub dauer_median_ms: f32,
    pub dauer_p95_ms: f32,
    pub dauer_p99_ms: f32,
    pub dauer_p999_ms: f32,
    /// Kleinste und groesste echte Blockgroesse in Frames.
    ///
    /// WASAPI darf nach einem verspaeteten Aufruf einen groesseren Block
    /// verlangen. Ohne diese beiden Zahlen sieht eine berechtigte grosse
    /// Luecke aus wie ein Aussetzer - und umgekehrt waechst das Zeitbudget
    /// unbemerkt mit.
    pub frames_min: u32,
    pub frames_max: u32,
    pub fenster: u64,
    pub befehle_stau: u32,
    /// Letzte und groesste Bedienlatenz, und wie alt die letzte ist.
    pub bedien_ms: f32,
    pub bedien_max_ms: f32,
    pub bedien_alter_ms: f32,
}

/// Die Puenktlichkeit des Audio-Threads, gemessen im Callback.
///
/// `xruns` allein sagt sie nicht.
#[derive(Debug)]
pub struct Takt {
    /// Sollperiode in Nanosekunden, aus Blockgroesse und Rate.
    periode_ns: AtomicU64,
    luecke_max_ns: AtomicU64,
    luecke_juengst_ns: AtomicU64,
    dauer_juengst_ns: AtomicU64,
    luecken15: AtomicU64,
    luecken2: AtomicU64,
    /// Wie viel Ton im Gerätepuffer liegt, 0: die Vorgabe des Systems. Erst eine längere Lücke lässt ihn leerlaufen.
    vorrat_ns: AtomicU64,
    eigener_ausgang: AtomicBool,
    still_juengst_ns: AtomicU64,
    halt_juengst_ns: AtomicU64,
    deadline_ueberschreitungen: AtomicU64,
    dauer_max_ns: AtomicU64,
    /// Verteilung der Callback-Dauern, ein Zaehler je Eimer.
    dauer_eimer: [AtomicU32; EIMER],
    /// Kleinste und groesste echte Blockgroesse in Frames.
    frames_min: AtomicU32,
    frames_max: AtomicU32,
    fenster: AtomicU64,
    befehle_stau: AtomicU32,
    bedien_ns: AtomicU64,
    bedien_max_ns: AtomicU64,
    bedien_bei_ns: AtomicU64,
}

impl Default for Takt {
    fn default() -> Self {
        Self {
            periode_ns: AtomicU64::new(0),
            luecke_max_ns: AtomicU64::new(0),
            luecke_juengst_ns: AtomicU64::new(0),
            dauer_juengst_ns: AtomicU64::new(0),
            luecken15: AtomicU64::new(0),
            luecken2: AtomicU64::new(0),
            vorrat_ns: AtomicU64::new(0),
            eigener_ausgang: AtomicBool::new(false),
            still_juengst_ns: AtomicU64::new(0),
            halt_juengst_ns: AtomicU64::new(0),
            deadline_ueberschreitungen: AtomicU64::new(0),
            dauer_max_ns: AtomicU64::new(0),
            dauer_eimer: std::array::from_fn(|_| AtomicU32::new(0)),
            frames_min: AtomicU32::new(u32::MAX),
            frames_max: AtomicU32::new(0),
            fenster: AtomicU64::new(0),
            befehle_stau: AtomicU32::new(0),
            bedien_ns: AtomicU64::new(0),
            bedien_max_ns: AtomicU64::new(0),
            bedien_bei_ns: AtomicU64::new(0),
        }
    }
}

impl Takt {
    /// Baut den Zeit-Nullpunkt auf, bevor der erste Callback laeuft.
    ///
    /// Der `LazyLock` alloziert beim ersten Zugriff nichts, nimmt aber ein `Once`. Im
    /// Steuer-Thread gerufen ist das folgenlos; im Callback waere es eine
    /// Wartemoeglichkeit, die dort niemand haben will.
    pub fn wecke() {
        let _ = jetzt_ns();
    }

    /// Nennt den Vorrat im Gerätepuffer. Steuerpfad, beim Aufbau jedes Streams.
    pub fn setze_vorrat(&self, ms: u32) {
        self.vorrat_ns
            .store(u64::from(ms) * 1_000_000, Ordering::Relaxed);
    }

    /// Ab jetzt zählt der eigene Ausgang die Aussetzer. Steuerpfad, beim Aufbau jedes Streams.
    pub fn setze_eigenen_ausgang(&self, eigener: bool) {
        self.eigener_ausgang.store(eigener, Ordering::Relaxed);
    }

    /// Was der eigene Ausgang bei jedem Blick im Gerät vorfand: kein Schluss aus Lücken, sondern der Füllstand.
    #[inline]
    #[cfg_attr(not(windows), allow(dead_code))] // nur der eigene Ausgang fragt danach
    pub(super) fn melde_fuellstand(&self, b: super::ausgang::Befund) {
        use super::ausgang::vorrat::Lage;
        self.vorrat_ns.store(b.vorrat_ns, Ordering::Relaxed);
        if b.lage == Lage::Ruhig {
            return;
        }
        self.luecken15.fetch_add(1, Ordering::Relaxed);
        if b.lage == Lage::Leer {
            self.luecken2.fetch_add(1, Ordering::Relaxed);
            self.still_juengst_ns
                .fetch_max(b.still_ns, Ordering::Relaxed);
        }
    }

    #[inline]
    #[cfg_attr(not(windows), allow(dead_code))] // nur der eigene Ausgang fragt danach
    pub(super) fn melde_halt(&self, dauer_ns: u64, gerechnet_ns: u64) {
        self.halt_juengst_ns
            .fetch_max(dauer_ns.saturating_sub(gerechnet_ns), Ordering::Relaxed);
    }

    pub fn nimm_ausfall(&self) -> (f32, f32) {
        let nimm = |a: &AtomicU64| a.swap(0, Ordering::Relaxed) as f32 / 1_000_000.0;
        (nimm(&self.still_juengst_ns), nimm(&self.halt_juengst_ns))
    }

    /// Wie viel fertiger Ton gerade vorgehalten wird, in Millisekunden; 0 bei der Vorgabe des Systems.
    pub fn vorrat_ms(&self) -> f32 {
        self.vorrat_ns.load(Ordering::Relaxed) as f32 / 1_000_000.0
    }

    /// Meldet einen Callback-Eintritt: seine Luecke zum vorigen und die Sollperiode,
    /// beide in Nanosekunden. Nur Atomics.
    #[inline]
    pub fn melde_eintritt(&self, luecke_ns: u64, periode_ns: u64, frames: u32) {
        self.periode_ns.store(periode_ns, Ordering::Relaxed);
        self.frames_min.fetch_min(frames, Ordering::Relaxed);
        self.frames_max.fetch_max(frames, Ordering::Relaxed);
        self.luecke_max_ns.fetch_max(luecke_ns, Ordering::Relaxed);
        self.luecke_juengst_ns
            .fetch_max(luecke_ns, Ordering::Relaxed);
        if periode_ns > 0 && !self.eigener_ausgang.load(Ordering::Relaxed) {
            // Ganzzahlig, damit im Callback keine Fliesskomma-Division steht:
            // 2 * luecke > 3 * periode ist luecke > 1,5 Perioden.
            if luecke_ns.saturating_mul(2) > periode_ns.saturating_mul(3) {
                self.luecken15.fetch_add(1, Ordering::Relaxed);
            }
            // Mit Vorrat zählt allein er: Nach einem Halt ist der Nachholblock so lang wie der Halt selbst, und zwei
            // Perioden davon verdeckten den nächsten, der das Gerät wirklich leert.
            let vorrat = self.vorrat_ns.load(Ordering::Relaxed);
            let leer_ab = if vorrat > 0 {
                vorrat
            } else {
                periode_ns.saturating_mul(2)
            };
            if luecke_ns > leer_ab {
                self.luecken2.fetch_add(1, Ordering::Relaxed);
            }
        }
    }

    /// Meldet die Rechenzeit im Callback und die Periode dieses Blocks.
    ///
    /// Die Periode wird explizit mitgegeben: `melde_eintritt` kennt noch die Periode
    /// des vorigen Blocks. Bei wechselnden Blockgroessen waere dieser Wert der falsche
    /// Massstab.
    #[inline]
    pub fn melde_dauer(&self, ns: u64, periode_ns: u64) {
        self.dauer_max_ns.fetch_max(ns, Ordering::Relaxed);
        self.dauer_juengst_ns.fetch_max(ns, Ordering::Relaxed);
        self.dauer_eimer[eimer(ns)].fetch_add(1, Ordering::Relaxed);
        if periode_ns > 0 && ns > periode_ns {
            self.deadline_ueberschreitungen
                .fetch_add(1, Ordering::Relaxed);
        }
        self.fenster.fetch_add(1, Ordering::Relaxed);
    }

    #[inline]
    pub fn melde_stau(&self, offen: u32) {
        self.befehle_stau.fetch_max(offen, Ordering::Relaxed);
    }

    /// Meldet eine Bedienlatenz: die Zeit von der Absendung eines Befehls
    /// bis zu dem Block, in dem er wirkt.
    #[inline]
    pub fn melde_bedienlatenz(&self, latenz_ns: u64, jetzt: u64) {
        self.bedien_ns.store(latenz_ns, Ordering::Relaxed);
        self.bedien_max_ns.fetch_max(latenz_ns, Ordering::Relaxed);
        self.bedien_bei_ns.store(jetzt, Ordering::Relaxed);
    }

    pub fn nimm_juengste(&self) -> (f32, f32) {
        let nimm = |a: &AtomicU64| a.swap(0, Ordering::Relaxed) as f32 / 1_000_000.0;
        (nimm(&self.luecke_juengst_ns), nimm(&self.dauer_juengst_ns))
    }

    /// Setzt das Fenster zurueck. Steuer-Thread.
    ///
    /// Die Sollperiode bleibt stehen — sie ist eine Eigenschaft des Geraets,
    /// keine Messung.
    pub fn zuruecksetzen(&self) {
        self.luecke_max_ns.store(0, Ordering::Relaxed);
        self.luecken15.store(0, Ordering::Relaxed);
        self.luecken2.store(0, Ordering::Relaxed);
        self.deadline_ueberschreitungen.store(0, Ordering::Relaxed);
        self.dauer_max_ns.store(0, Ordering::Relaxed);
        for e in &self.dauer_eimer {
            e.store(0, Ordering::Relaxed);
        }
        self.fenster.store(0, Ordering::Relaxed);
        self.frames_min.store(u32::MAX, Ordering::Relaxed);
        self.frames_max.store(0, Ordering::Relaxed);
        self.befehle_stau.store(0, Ordering::Relaxed);
        self.bedien_ns.store(0, Ordering::Relaxed);
        self.bedien_max_ns.store(0, Ordering::Relaxed);
        self.bedien_bei_ns.store(0, Ordering::Relaxed);
    }

    /// Liest das Fenster. Steuer-Thread — hier darf gerechnet werden.
    pub fn lies(&self) -> TaktFenster {
        let ms = |ns: u64| ns as f32 / 1_000_000.0;
        let periode_ns = self.periode_ns.load(Ordering::Relaxed);
        let mut zaehler = [0u32; EIMER];
        let mut gesamt: u64 = 0;
        for (z, e) in zaehler.iter_mut().zip(self.dauer_eimer.iter()) {
            *z = e.load(Ordering::Relaxed);
            gesamt += u64::from(*z);
        }
        let bedien_bei = self.bedien_bei_ns.load(Ordering::Relaxed);
        TaktFenster {
            periode_ms: ms(periode_ns),
            luecke_max_ms: ms(self.luecke_max_ns.load(Ordering::Relaxed)),
            luecken15: self.luecken15.load(Ordering::Relaxed),
            luecken2: self.luecken2.load(Ordering::Relaxed),
            deadline_ueberschreitungen: self.deadline_ueberschreitungen.load(Ordering::Relaxed),
            dauer_max_ms: ms(self.dauer_max_ns.load(Ordering::Relaxed)),
            dauer_median_ms: perzentil_ms(&zaehler, gesamt, 0.5),
            dauer_p95_ms: perzentil_ms(&zaehler, gesamt, 0.95),
            dauer_p99_ms: perzentil_ms(&zaehler, gesamt, 0.99),
            dauer_p999_ms: perzentil_ms(&zaehler, gesamt, 0.999),
            frames_min: match self.frames_min.load(Ordering::Relaxed) {
                u32::MAX => 0,
                v => v,
            },
            frames_max: self.frames_max.load(Ordering::Relaxed),
            fenster: self.fenster.load(Ordering::Relaxed),
            befehle_stau: self.befehle_stau.load(Ordering::Relaxed),
            bedien_ms: ms(self.bedien_ns.load(Ordering::Relaxed)),
            bedien_max_ms: ms(self.bedien_max_ns.load(Ordering::Relaxed)),
            bedien_alter_ms: if bedien_bei == 0 {
                0.0
            } else {
                ms(jetzt_ns().saturating_sub(bedien_bei))
            },
        }
    }
}

/// Das Perzentil einer Eimer-Verteilung, in Millisekunden.
///
/// Innerhalb des getroffenen Eimers wird die Mitte genommen. Genauer geht
/// es nicht — der Eimer ist alles, was der Callback festgehalten hat.
fn perzentil_ms(zaehler: &[u32; EIMER], gesamt: u64, anteil: f64) -> f32 {
    if gesamt == 0 {
        return 0.0;
    }
    let ziel = (gesamt as f64 * anteil).ceil().max(1.0) as u64;
    let mut summe: u64 = 0;
    for (i, z) in zaehler.iter().enumerate() {
        summe += u64::from(*z);
        if summe >= ziel {
            let unten = eimer_untergrenze_ns(i);
            let oben = if i + 1 < EIMER {
                eimer_untergrenze_ns(i + 1)
            } else {
                unten * 2
            };
            return (unten + oben) as f32 / 2.0 / 1_000_000.0;
        }
    }
    0.0
}

// ── Wer den Takt liest und ins Tagesprotokoll schreibt ──────────────────

/// Ein Aussetzer kommt selten allein: Steht die Maschine unter Last, kommt danach
/// oft *jeder* Block zu spät.
pub const MELDE_ABSTAND: Duration = Duration::from_secs(5);

/// Die Reihenfolge ist die Rangfolge: Ein Aussetzer ist ein Ereignis über den
/// Ton, ein neues Maximum eine Warnung über die Reserve. Treffen
/// mehrere zusammen, nennt die Zeile den schwersten Anlass — die Zahlen der
/// anderen stehen trotzdem darin.
#[derive(Debug, Clone, Copy, PartialEq, Eq)]
pub enum TaktAnlass {
    /// `luecken2` ist gestiegen: Das Gerät hat einen Block lang nichts
    /// bekommen. Das ist der Aussetzer, den man hört.
    Aussetzer,
    /// Eine grössere Eintrittslücke als je zuvor, aber noch unter zwei Perioden.
    NeueLuecke,
    /// Eine längere Rechenzeit im Callback als je zuvor.
    NeueDauer,
}

/// Reine Zahlen — das Formulieren macht der Aufrufer, der auch den Zusammenhang
/// kennt (Kanäle, Decks, Aufnahme).
#[derive(Debug, Clone, Copy, PartialEq)]
pub struct TaktMeldung {
    pub anlass: TaktAnlass,
    pub luecken2: u64,
    pub neue_luecken2: u64,
    pub luecke_ms: f32,
    pub dauer_ms: f32,
    pub luecke_max_ms: f32,
    pub dauer_max_ms: f32,
    pub periode_ms: f32,
    /// Ohne diese Zahl sähe eine Störung mit hundert Ereignissen aus wie eine mit
    /// einem.
    pub unterdrueckt: u32,
}

/// Merkt sich, was der Takt zuletzt sagte, und beantwortet die eine Frage:
/// Ist etwas passiert, das ins Tagesprotokoll gehört?
///
/// Ein Zähler ohne Zeitstempel sagt nicht, wann etwas war.
#[derive(Debug, Default)]
pub struct TaktWaechter {
    begonnen: bool,
    luecken2: u64,
    luecke_max_ms: f32,
    dauer_max_ms: f32,
    fenster: u64,
    letzte: Option<Instant>,
    unterdrueckt: u32,
    gesammelt: (f32, f32),
    runde: (f32, f32),
}

impl TaktWaechter {
    /// Vor [`Self::pruefe`] zu rufen.
    pub fn merke(&mut self, juengste: (f32, f32)) {
        self.runde = juengste;
        self.gesammelt.0 = self.gesammelt.0.max(juengste.0);
        self.gesammelt.1 = self.gesammelt.1.max(juengste.1);
    }

    /// Eine Runde. `None` heisst: nichts, was eine Zeile wert wäre.
    pub fn pruefe(&mut self, f: &TaktFenster, jetzt: Instant) -> Option<TaktMeldung> {
        // Ein Zurücksetzen ist kein Ereignis.
        //
        // Erkannt am Fensterzähler, nicht an den Maxima: Er wächst mit jedem Callback,
        // also hundertmal je Sekunde, und ist damit die verlässlichste Spur eines
        // Neuanfangs.
        if f.fenster < self.fenster {
            self.gesammelt = self.runde;
            self.uebernimm(f);
            return None;
        }

        let neue_luecken2 = f.luecken2.saturating_sub(self.luecken2);
        let neue_luecke = self.begonnen && f.luecke_max_ms > self.luecke_max_ms;
        let neue_dauer = self.begonnen && f.dauer_max_ms > self.dauer_max_ms;

        let anlass = if neue_luecken2 > 0 {
            Some(TaktAnlass::Aussetzer)
        } else if neue_luecke {
            Some(TaktAnlass::NeueLuecke)
        } else if neue_dauer {
            Some(TaktAnlass::NeueDauer)
        } else {
            None
        };

        // Der Stand wird immer übernommen — auch wenn geschwiegen wird.
        let luecken2 = f.luecken2;
        let luecke_max_ms = f.luecke_max_ms;
        let dauer_max_ms = f.dauer_max_ms;
        let periode_ms = f.periode_ms;
        self.uebernimm(f);

        let Some(anlass) = anlass else {
            // Ruhe: Die jüngste Runde bleibt stehen. Der Callback kann zwischen den zwei Blicken geschrieben haben, dann
            // kennt der Zähler die Lücke erst beim nächsten Mal.
            if self.unterdrueckt == 0 {
                self.gesammelt = self.runde;
            }
            return None;
        };

        if let Some(letzte) = self.letzte
            && jetzt.duration_since(letzte) < MELDE_ABSTAND
        {
            self.unterdrueckt = self.unterdrueckt.saturating_add(1);
            return None;
        }

        let unterdrueckt = self.unterdrueckt;
        self.unterdrueckt = 0;
        self.letzte = Some(jetzt);
        let (luecke_ms, dauer_ms) = std::mem::take(&mut self.gesammelt);
        Some(TaktMeldung {
            anlass,
            luecken2,
            neue_luecken2,
            luecke_ms,
            dauer_ms,
            luecke_max_ms,
            dauer_max_ms,
            periode_ms,
            unterdrueckt,
        })
    }

    fn uebernimm(&mut self, f: &TaktFenster) {
        self.begonnen = true;
        self.luecken2 = f.luecken2;
        self.luecke_max_ms = f.luecke_max_ms;
        self.dauer_max_ms = f.dauer_max_ms;
        self.fenster = f.fenster;
    }
}

/// Die Pegel der Mixerseite eines Sequenzers: je Spur ihr Zug, dazu Raum, Delay, Glanz, Summe und die Kurvenhöhe des
/// Duckers.
///
/// Gemessen wird nur auf Wunsch. Eine Abfrage setzt `wunsch` auf eine Blockzahl, der Callback zählt sie herunter;
/// bei null rechnet der Sequenzer keine Spitzen.
#[derive(Debug)]
pub struct SeqPegelTelemetrie {
    wunsch: AtomicU32,
    stimmen: [AtomicU32; super::MAX_STIMMEN],
    wege: [AtomicU32; super::MESSWEGE],
    gekuerzt: AtomicU64,
}

impl Default for SeqPegelTelemetrie {
    fn default() -> Self {
        Self {
            wunsch: AtomicU32::new(0),
            stimmen: std::array::from_fn(|_| AtomicU32::new(0)),
            wege: std::array::from_fn(|_| AtomicU32::new(0)),
            gekuerzt: AtomicU64::new(0),
        }
    }
}

impl SeqPegelTelemetrie {
    /// Wie viele Blöcke eine Abfrage weitermisst: rund vier Sekunden bei 10 ms, gut eine bei 3 ms. Die Mixerseite
    /// fragt rund 25-mal je Sekunde; ist sie zu, endet die Messung von selbst.
    const BLOECKE: u32 = 400;

    pub fn abfragen(&self) -> ([f32; super::MAX_STIMMEN], [f32; super::MESSWEGE], u64) {
        self.wunsch.store(Self::BLOECKE, Ordering::Relaxed);
        let lies = |b: &AtomicU32| f32::from_bits(b.load(Ordering::Relaxed));
        (
            std::array::from_fn(|i| self.stimmen.get(i).map_or(0.0, lies)),
            std::array::from_fn(|i| self.wege.get(i).map_or(0.0, lies)),
            self.gekuerzt.swap(0, Ordering::Relaxed),
        )
    }

    /// Callback, einmal je Block: Will jemand die Pegel? Zählt den Wunsch herunter. Schreibt die Abfrage gerade einen
    /// neuen, gewinnt sie — ein Versuch, keine Schleife.
    pub(super) fn gewuenscht(&self) -> bool {
        let w = self.wunsch.load(Ordering::Relaxed);
        if w == 0 {
            return false;
        }
        let _ = self
            .wunsch
            .compare_exchange(w, w - 1, Ordering::Relaxed, Ordering::Relaxed);
        true
    }

    /// Callback: die Spuren, denen dieser Block hörbar einen Ton genommen hat. Sie sammeln sich bis zur nächsten Abfrage.
    pub(super) fn melde_gekuerzt(&self, spuren: u64) {
        if spuren != 0 {
            self.gekuerzt.fetch_or(spuren, Ordering::Relaxed);
        }
    }

    /// Callback: ein abgelesener Wert.
    pub(super) fn melde(&self, platz: super::Messplatz, wert: f32) {
        let ziel = match platz {
            super::Messplatz::Spur(i) => self.stimmen.get(i),
            super::Messplatz::Weg(i) => self.wege.get(i),
        };
        if let Some(ziel) = ziel {
            ziel.store(wert.to_bits(), Ordering::Relaxed);
        }
    }
}

/// Gemeinsame Messwerte zwischen Audio- und Steuer-Thread.
#[derive(Debug, Default)]
pub struct Telemetrie {
    pub group_start: super::gruppenstart::GroupTelemetry,
    /// Quellenwege vor der Masterkette, als zusammengehöriger Block.
    pub ear_sources: super::ohr::quellen::SourceTelemetry,
    /// Vor Mono-Vorschau und Geräte-Stummschaltung, hinter dem Master-Ausgang.
    pub stereo: StereoTelemetrie,
    /// Tatsächlich vom Callback angewendete Monitorwahl, kein Exportparameter.
    pub mono_vorschau: AtomicBool,
    pub mono_abgriff: StereoTelemetrie,
    /// Der einzige Kanal, der einen Ausgabe-Aussetzer sichtbar macht.
    pub takt: Takt,

    /// Zählt jeden Callback-Aufruf. Grundlage des Wachhunds: bleibt der Zähler stehen,
    /// obwohl der Stream laufen soll, ist der Audio-Thread tot — und genau das würde
    /// sonst niemand bemerken.
    pub herzschlag: AtomicU64,

    /// Interne Bestätigung der vollständigen Wiederaufbaufolge. Einziger Schreiber ist
    /// der eigene Callback, nach den echten Deckwerten. Die Steuerseite liest Acquire;
    /// Annahme im Ring setzt dieses Feld nie.
    pub(crate) wiederaufbau_angewendet: AtomicU64,

    /// Ob der Testton gerade gewünscht ist.
    pub ton_an: AtomicBool,

    /// Je ein Satz Messwerte pro Deck.
    pub decks: [DeckTelemetrie; MAX_KANAELE],

    /// Die Pegel der Mixerseite je Sequenzeradresse, nur solange sie jemand abfragt.
    pub seq_pegel: [SeqPegelTelemetrie; crate::commands::SEQ_ADRESSEN],

    /// Summenpegel, linear, als `f32`-Bits.
    master_spitze_bits: AtomicU32,
    master_rms_bits: AtomicU32,
    master_gehalten_bits: AtomicU32,
    master_vor_peak_bits: AtomicU32,
    master_nach_peak_bits: AtomicU32,
    master_reduktion_bits: AtomicU32,
    /// Der Steuerpfad darf daraus keinen Sollwert ableiten; dieser steht separat in
    /// `Mischung`.
    master_modus: AtomicU32,
    master_qualitaet: AtomicU32,
    master_qualitaetswechsel: AtomicBool,
    master_oversampling_aktiv: AtomicBool,
    master_ausgang_block: TruePeakAtomics,
    master_ausgang_gehalten: TruePeakAtomics,

    /// Pegel des Cue-Busses, linear, als `f32`-Bits.
    ///
    /// Ein eigener Satz und nicht der des Masters: Der Kopfhörer hat seinen
    /// eigenen Pegelregler und seinen eigenen Mix, und eine Anzeige, die
    /// beides in eine Zahl legt, sagt über keins von beidem etwas.
    cue_spitze_bits: AtomicU32,
    cue_rms_bits: AtomicU32,
    cue_gehalten_bits: AtomicU32,
    cue_ausgang_block: TruePeakAtomics,
    cue_ausgang_gehalten: TruePeakAtomics,

    /// Finaler Booth-Ausgang. Dieser Satz beschreibt den wirklich ausgegebenen
    /// Stereo-Block hinter Schutz und Booth-Regler; deshalb ist er keine Kopie des
    /// Master-Meters.
    booth_ausgang_block: TruePeakAtomics,
    booth_ausgang_gehalten: TruePeakAtomics,

    /// Blockgrösse des letzten Callbacks in Frames.
    pub puffer_frames: AtomicU32,
    /// Kleinster/größter nichtleerer Callback dieser Streamgeneration.
    /// Null bedeutet: Noch kein Block beobachtet.
    pub puffer_min_frames: AtomicU32,
    pub puffer_max_frames: AtomicU32,
    pub format_bestaetigt: AtomicBool,

    /// Wie lange es dauert, bis der gerade geschriebene Frame zu hören ist.
    ///
    /// Kein Schätzwert: cpal rechnet unter WASAPI `playback = callback + buffered +
    /// stream_latency`. Die Differenz beider Zeitstempel ist damit die tatsächliche
    /// Ausgabelatenz des Geräts — inklusive dessen, was die Karte selbst noch vorhält.
    pub ausgabelatenz_us: AtomicU32,

    /// Rechenzeit im Verhältnis zum Zeitbudget, als `f32`-Bits.
    last_bits: AtomicU32,

    /// Höchste je gemessene Auslastung, als `f32`-Bits. Der Momentanwert
    /// verschluckt genau die Spitzen, die zu Aussetzern führen.
    last_spitze_bits: AtomicU32,

    /// Wie oft cpal einen Unter- oder Überlauf gemeldet hat.
    pub xruns: AtomicU32,

    /// Letzter Fehlercode aus dem cpal-Fehler-Callback, siehe [`fehlercode`].
    pub letzter_fehler: AtomicU32,

    /// Warum ein Neuaufbau nötig ist — siehe [`neuaufbaugrund`].
    ///
    /// Ein zweites Feld neben [`Telemetrie::letzter_fehler`] und nicht dessen
    /// Wiederverwendung: Der Wachhund im Audio-Thread liest jenes alle 250 ms mit
    /// `swap` leer, um es in Sprache zu übersetzen. Zwei Leser an einem `swap` heisst,
    /// dass einer von beiden den Wert nie sieht — und der, der ihn nicht sieht, wäre
    /// hier ausgerechnet der, der handeln soll.
    pub neuaufbau_grund: AtomicU32,

    /// Ob cpal für den Audio-Thread dieses Hauptstreams die Echtzeitpriorität
    /// verweigert hat.
    ///
    /// Haftend wie [`Telemetrie::neuaufbau_grund`] und aus demselben Grund. Die
    /// Verweigerung ist aber kein Ereignis, sondern ein Zustand.
    pub echtzeit_verweigert: AtomicBool,

    pub fehler_zaehler: AtomicU32,

    /// Womit Windows den eigenen Ausgang beendet hat, 0 ohne. Der Wachhund schreibt es ins Protokoll.
    pub abriss: AtomicI32,
    /// Mit wie vielen Perioden Verbrauch der Ausgang rechnen soll, bevor etwas fehlt. Der Wachhund setzt es, solange der
    /// Rechner voll ausgelastet ist.
    pub vorsorge: AtomicU32,

    /// Abtastrate des laufenden Streams.
    pub abtastrate: AtomicU32,

    /// Kanalzahl des laufenden Streams.
    pub kanaele: AtomicU32,

    pub verworfene_befehle: AtomicU32,

    /// Wie oft ein verdrängter Track zwischengeparkt wurde, weil der Müllkanal voll
    /// war; sollte immer 0 sein.
    pub entsorgung_geparkt: AtomicU32,

    /// Ob der Sequenzer läuft, und auf welchem Schritt er steht.
    pub seq_laeuft: AtomicBool,
    pub seq_schritt: AtomicU32,
    /// `seq_schritt` sagt nur, in welchem der sechzehn Fächer er steht;
    /// wo genau darin, sagt allein dieser Zähler. Ohne ihn liesse sich
    /// eine gespielte Note nicht auf den nächstliegenden Schritt runden,
    /// sondern nur auf den gerade laufenden abrunden — und jede Note kurz
    /// vor einem Schlag landete einen Schritt zu früh.
    ///
    /// Geschrieben einmal je Block, gelesen im Steuer-Pfad: derselbe `store`/`load` mit
    /// `Ordering::Relaxed` wie bei den Feldern daneben.
    pub seq_sample: AtomicU64,
    /// Die gehaltenen Griffe je Ort als Maske, einmal je Block.
    pub griffe: [AtomicU32; 2],
    /// Gilt nur, solange die Maske ihn nennt.
    pub drop: [[AtomicU32; 3]; 2],
    /// Der Geräteframe, ab dem die gemeldeten Stellen der Decks gelten, plus eins. Null: Der Callback schreibt sie eben, oder es
    /// gibt keine Ereignisleitung. Damit stehen ein Deck und das Stück zum selben Augenblick nebeneinander.
    stellen_frame: AtomicU64,
    /// Um so viele Frames klingt das Stück hinter seiner Zeitlinie: die Verzögerung seiner Summenkette, null ohne sie.
    pub seq_verzug: AtomicU32,
    /// Tonhöhe der Bass-Stimme als MIDI-Nummer.
    pub seq_note: AtomicU32,
    /// Welche der vier gebauten Stimmen in welchem Muster-Platz vorkommt.
    ///
    /// Bit `platz * STIMMEN + stimme`.
    pub seq_belegung: AtomicU32,
    /// Dieselbe Auskunft fuer alle Stimmen, ein Wort je Platz.
    ///
    /// Bit `stimme` im Wort `platz`.
    pub seq_belegung_plaetze: [AtomicU64; crate::audio::SLOTS],
    /// Wie viele Sequenzer-Stimmen mitlaufen, 1 bis 64.
    ///
    /// Aus dem CALLBACK, wie die Belegung: Er allein weiss, wie viele
    /// Stimmen wirklich gerechnet werden.
    pub seq_stimmen: AtomicU32,
    pub seq_live_voice_count: AtomicU32,
    /// Wo dieser Zähler steigt, klingt Live anders als der Export (der rechnet ohne
    /// Budget).
    pub seq_live_voice_steals: AtomicU64,
    /// Welche Stimmen einen Audio-Clip tragen.
    ///
    /// Bit `stimme.index()`. Aus dem Callback gemeldet, nicht aus dem Steuer-Pfad:
    /// Nur er weiss, was wirklich aufliegt.
    pub seq_clips: AtomicU64,
    pub seq_platz: AtomicU32,
    /// Welcher Platz gerade klingt. Ohne Kette derselbe wie `seq_platz`.
    pub seq_klingt: AtomicU32,
    /// Kettenstand: Glied und Wiederholung.
    pub seq_glied: AtomicU32,
    pub seq_durchlauf: AtomicU32,
    /// 0 heisst: keine Kette.
    ///
    /// Sie steht hier und nicht im Steuer-Pfad, weil der Callback sie fuehrt,
    /// und weil der Statusbericht daran ablesen muss, ob `glied` ueberhaupt
    /// eine Bedeutung hat.
    pub seq_ketten_laenge: AtomicU32,
    /// Sein Tempo, als `f32`-Bits.
    seq_bpm_bits: AtomicU32,
}

/// Atomarer Transport eines [`super::truepeak::TruePeakWerte`]-Satzes.
///
/// Die Rekonstruktion rechnet absichtlich in `f64`; `AtomicU64` bewahrt diese Werte
/// bitgenau. Geschrieben wird genau einmal je Callback-Block und damit ausserhalb
/// der Sample-Schleife.
#[derive(Debug, Default)]
struct TruePeakAtomics {
    sample_peak_bits: [AtomicU64; 2],
    true_peak_bits: [AtomicU64; 2],
    ungueltige_samples: AtomicU64,
}

impl TruePeakAtomics {
    fn schreibe(&self, werte: super::truepeak::TruePeakWerte) {
        for kanal in 0..2 {
            self.sample_peak_bits[kanal]
                .store(werte.sample_peak[kanal].to_bits(), Ordering::Relaxed);
            self.true_peak_bits[kanal].store(werte.true_peak[kanal].to_bits(), Ordering::Relaxed);
        }
        self.ungueltige_samples
            .store(werte.ungueltige_samples, Ordering::Relaxed);
    }

    fn lies(&self) -> super::truepeak::TruePeakWerte {
        super::truepeak::TruePeakWerte {
            sample_peak: std::array::from_fn(|kanal| {
                f64::from_bits(self.sample_peak_bits[kanal].load(Ordering::Relaxed))
            }),
            true_peak: std::array::from_fn(|kanal| {
                f64::from_bits(self.true_peak_bits[kanal].load(Ordering::Relaxed))
            }),
            ungueltige_samples: self.ungueltige_samples.load(Ordering::Relaxed),
        }
    }
}

impl Telemetrie {
    /// Vor den Stellen der Decks: Was jetzt gelesen wird, gehört zu keinem Frame. Ein Schreiber, der Callback.
    #[inline]
    pub(super) fn decks_im_umbau(&self) {
        self.stellen_frame.store(0, Ordering::Relaxed);
        std::sync::atomic::fence(Ordering::Release);
    }

    /// Nach den Stellen der Decks: Sie gelten ab diesem Geräteframe. `None` ohne Ereignisleitung.
    #[inline]
    pub(super) fn decks_gelten_ab(&self, frame: Option<u64>) {
        self.stellen_frame
            .store(frame.map_or(0, |f| f.saturating_add(1)), Ordering::Release);
    }

    /// Die gehörte Stelle eines Decks in Frames seiner Datei und der Geräteframe, zu dem sie gehört. `None`, solange der Callback
    /// sie schreibt; dann hilft ein zweiter Blick.
    pub fn deckstelle(&self, deck: crate::deck::DeckId) -> Option<(u64, u64)> {
        let vorher = self.stellen_frame.load(Ordering::Acquire);
        let stelle = self.decks[deck.index()].position.load(Ordering::Relaxed);
        std::sync::atomic::fence(Ordering::Acquire);
        (vorher != 0 && self.stellen_frame.load(Ordering::Relaxed) == vorher)
            .then(|| (stelle, vorher - 1))
    }

    /// Schreibt die gemessene Auslastung und zieht die Spitze nach.
    pub fn setze_last(&self, last: f32) {
        self.last_bits.store(last.to_bits(), Ordering::Relaxed);
        let alt = f32::from_bits(self.last_spitze_bits.load(Ordering::Relaxed));
        if last > alt {
            self.last_spitze_bits
                .store(last.to_bits(), Ordering::Relaxed);
        }
    }

    /// Zuletzt gemessene Auslastung. 1.0 bedeutet: das Zeitbudget ist aufgebraucht.
    pub fn last(&self) -> f32 {
        f32::from_bits(self.last_bits.load(Ordering::Relaxed))
    }

    /// Höchste je gemessene Auslastung.
    pub fn last_spitze(&self) -> f32 {
        f32::from_bits(self.last_spitze_bits.load(Ordering::Relaxed))
    }

    /// Schreibt den Summenpegel.
    pub fn setze_master_pegel(&self, spitze: f32, rms: f32, gehalten: f32) {
        self.master_spitze_bits
            .store(spitze.to_bits(), Ordering::Relaxed);
        self.master_rms_bits.store(rms.to_bits(), Ordering::Relaxed);
        self.master_gehalten_bits
            .store(gehalten.to_bits(), Ordering::Relaxed);
    }

    pub fn master_spitze(&self) -> f32 {
        f32::from_bits(self.master_spitze_bits.load(Ordering::Relaxed))
    }

    pub fn setze_master_ausgang(&self, m: super::master::Mastermessung) {
        self.master_vor_peak_bits
            .store(m.vor_peak.to_bits(), Ordering::Relaxed);
        self.master_nach_peak_bits
            .store(m.nach_peak.to_bits(), Ordering::Relaxed);
        self.master_reduktion_bits
            .store(m.reduktion.to_bits(), Ordering::Relaxed);
        self.master_modus.store(
            match m.modus {
                super::master::Mastermodus::Transparent => 0,
                super::master::Mastermodus::Saturator => 1,
                super::master::Mastermodus::Clipper => 2,
                super::master::Mastermodus::Legacy => 3,
            },
            Ordering::Relaxed,
        );
        self.master_qualitaet.store(
            u32::from(m.qualitaet == super::master::Masterqualitaet::Oversampled4x),
            Ordering::Relaxed,
        );
        self.master_qualitaetswechsel
            .store(m.qualitaetswechsel_laeuft, Ordering::Relaxed);
        self.master_oversampling_aktiv
            .store(m.oversampling_aktiv, Ordering::Relaxed);
        self.master_ausgang_block.schreibe(m.true_peak_block);
        self.master_ausgang_gehalten.schreibe(m.true_peak_gehalten);
    }

    /// Lesende Anzeige: mehrere WebSocket-Clients verbrauchen keine Spitzen.
    pub fn master_ausgang(&self) -> super::master::Mastermessung {
        super::master::Mastermessung {
            vor_peak: f32::from_bits(self.master_vor_peak_bits.load(Ordering::Relaxed)),
            nach_peak: f32::from_bits(self.master_nach_peak_bits.load(Ordering::Relaxed)),
            reduktion: f32::from_bits(self.master_reduktion_bits.load(Ordering::Relaxed)),
            true_peak_block: self.master_ausgang_block.lies(),
            true_peak_gehalten: self.master_ausgang_gehalten.lies(),
            modus: match self.master_modus.load(Ordering::Relaxed) {
                1 => super::master::Mastermodus::Saturator,
                2 => super::master::Mastermodus::Clipper,
                3 => super::master::Mastermodus::Legacy,
                _ => super::master::Mastermodus::Transparent,
            },
            qualitaet: if self.master_qualitaet.load(Ordering::Relaxed) == 0 {
                super::master::Masterqualitaet::Standard
            } else {
                super::master::Masterqualitaet::Oversampled4x
            },
            qualitaetswechsel_laeuft: self.master_qualitaetswechsel.load(Ordering::Relaxed),
            oversampling_aktiv: self.master_oversampling_aktiv.load(Ordering::Relaxed),
        }
    }

    /// Schreibt die Messung hinter der Cue-Ausgangsstufe. Eigene Methode statt
    /// Wiederverwendung von `setze_cue_pegel`: Jener Pegel liegt vor der
    /// Begrenzung und beantwortet damit eine andere Frage.
    pub fn setze_cue_ausgang(&self, m: super::master::Mastermessung) {
        self.cue_ausgang_block.schreibe(m.true_peak_block);
        self.cue_ausgang_gehalten.schreibe(m.true_peak_gehalten);
    }

    pub fn cue_ausgang(
        &self,
    ) -> (
        super::truepeak::TruePeakWerte,
        super::truepeak::TruePeakWerte,
    ) {
        (
            self.cue_ausgang_block.lies(),
            self.cue_ausgang_gehalten.lies(),
        )
    }

    /// Schreibt die Messung hinter der Booth-Ausgangsstufe.
    pub fn setze_booth_ausgang(&self, m: super::master::Mastermessung) {
        self.booth_ausgang_block.schreibe(m.true_peak_block);
        self.booth_ausgang_gehalten.schreibe(m.true_peak_gehalten);
    }

    pub fn booth_ausgang(
        &self,
    ) -> (
        super::truepeak::TruePeakWerte,
        super::truepeak::TruePeakWerte,
    ) {
        (
            self.booth_ausgang_block.lies(),
            self.booth_ausgang_gehalten.lies(),
        )
    }

    pub fn master_rms(&self) -> f32 {
        f32::from_bits(self.master_rms_bits.load(Ordering::Relaxed))
    }

    pub fn setze_seq_bpm(&self, bpm: f32) {
        self.seq_bpm_bits.store(bpm.to_bits(), Ordering::Relaxed);
    }

    pub fn seq_bpm(&self) -> f32 {
        let b = f32::from_bits(self.seq_bpm_bits.load(Ordering::Relaxed));
        if b > 0.0 { b } else { 128.0 }
    }

    pub fn master_gehalten(&self) -> f32 {
        f32::from_bits(self.master_gehalten_bits.load(Ordering::Relaxed))
    }

    /// Schreibt den Pegel des Cue-Busses.
    pub fn setze_cue_pegel(&self, spitze: f32, rms: f32, gehalten: f32) {
        self.cue_spitze_bits
            .store(spitze.to_bits(), Ordering::Relaxed);
        self.cue_rms_bits.store(rms.to_bits(), Ordering::Relaxed);
        self.cue_gehalten_bits
            .store(gehalten.to_bits(), Ordering::Relaxed);
    }

    pub fn cue_spitze(&self) -> f32 {
        f32::from_bits(self.cue_spitze_bits.load(Ordering::Relaxed))
    }

    pub fn cue_rms(&self) -> f32 {
        f32::from_bits(self.cue_rms_bits.load(Ordering::Relaxed))
    }

    pub fn cue_gehalten(&self) -> f32 {
        f32::from_bits(self.cue_gehalten_bits.load(Ordering::Relaxed))
    }
}

/// Übersetzt einen cpal-Fehler in eine Zahl.
///
/// Der Fehler-Callback läuft im Echtzeitkontext und darf dort weder loggen noch
/// formatieren. Er kann nur eine Zahl ablegen — der Steuer-Thread macht daraus
/// Sprache.
pub mod fehlercode {
    pub const KEINER: u32 = 0;
    /// Unter- oder Überlauf des Puffers. Es hat geknackt.
    pub const XRUN: u32 = 1;
    /// Standardgerät gewechselt. Der Stream läuft weiter, kein Neuaufbau nötig.
    pub const GERAET_GEWECHSELT: u32 = 2;
    /// Stream ungültig oder Gerät weg. Neuaufbau nötig.
    pub const NEUAUFBAU_NOETIG: u32 = 3;
    /// Läuft, aber anfällig für Aussetzer.
    pub const ECHTZEIT_VERWEIGERT: u32 = 4;
    pub const UNBEKANNT: u32 = 255;

    /// Klartext für die Oberfläche und das Log.
    pub fn klartext(code: u32) -> &'static str {
        match code {
            KEINER => "kein Fehler",
            XRUN => "Puffer-Unterlauf (es hat geknackt)",
            GERAET_GEWECHSELT => "Standardgerät gewechselt, Stream läuft weiter",
            NEUAUFBAU_NOETIG => "Stream ungültig, Neuaufbau nötig",
            ECHTZEIT_VERWEIGERT => "Echtzeitpriorität verweigert, Aussetzer möglich",
            _ => "unbekannter Audiofehler",
        }
    }
}

/// Getrennt von [`fehlercode`], obwohl es sich überschneidet. Jener sagt, was
/// cpal gemeldet hat — auch Dinge, nach denen nichts zu tun ist (ein gewechseltes
/// Standardgerät läuft weiter, ein Xrun hat geknackt und ist vorbei). Dieser hier
/// sagt: *handeln*.
pub mod neuaufbaugrund {
    pub const KEINER: u32 = 0;
    /// Der Hauptstream ist ungültig oder sein Gerät weg.
    pub const STREAM_WEG: u32 = 1;
    /// Der Kopfhörer-Stream ist ungültig oder sein Gerät weg.
    pub const CUE_WEG: u32 = 2;
    /// Der Booth-Stream ist ungültig oder sein Gerät weg.
    pub const BOOTH_WEG: u32 = 3;
    /// Der Herzschlag steht still: Panic im Callback oder verschwundenes Gerät ohne
    /// Fehlermeldung. Der Prozess lebt, der Ton nicht.
    pub const THREAD_TOT: u32 = 4;
    pub const PRUEFSTAND: u32 = 5;
    /// CPAL hat den laufenden Endpunkt geändert; Profil neu bestätigen.
    pub const GERAET_GEWECHSELT: u32 = 6;
    /// Es gibt gar keinen Stream. Steht nie in der Telemetrie — die hängt am Stream —,
    /// der Wächter setzt ihn selbst ein.
    pub const KEINE_AUSGABE: u32 = 7;

    /// Klartext für Log, Oberfläche und Statusbericht.
    pub fn klartext(grund: u32) -> &'static str {
        match grund {
            KEINER => "kein Grund",
            STREAM_WEG => "Ausgabegerät weg",
            CUE_WEG => "Kopfhörergerät weg",
            BOOTH_WEG => "Booth-Gerät weg",
            THREAD_TOT => "Audio-Thread antwortet nicht",
            PRUEFSTAND => "Prüfstand",
            GERAET_GEWECHSELT => "Ausgabe-Endpunkt geändert",
            KEINE_AUSGABE => "Kein Ausgabegerät beim Start",
            _ => "unbekannter Grund",
        }
    }
}

#[cfg(test)]
mod tests {
    use super::*;
    use crate::deck::DeckId;

    #[test]
    fn last_ueberlebt_die_bit_umwandlung() {
        let t = Telemetrie::default();
        t.setze_last(0.375);
        assert_eq!(t.last(), 0.375);
    }

    #[test]
    fn slip_atom_bindet_aus_null_und_grosse_dateiuhr_ohne_zerrissenen_modus() {
        let t = DeckTelemetrie::default();
        assert_eq!(t.slip_position(), None);
        for frame in [0.0, 17.5, 48_000.0 * 86_400.0, u64::MAX as f64] {
            t.setze_slip_position(Some(frame));
            assert_eq!(t.slip_position(), Some(frame));
            t.setze_slip_position(None);
            assert_eq!(t.slip_position(), None);
        }
    }

    #[test]
    fn spitze_merkt_sich_das_maximum() {
        let t = Telemetrie::default();
        t.setze_last(0.2);
        t.setze_last(0.9);
        t.setze_last(0.1);
        assert_eq!(t.last(), 0.1, "Momentanwert muss der letzte sein");
        assert_eq!(t.last_spitze(), 0.9, "Spitze muss erhalten bleiben");
    }

    #[test]
    fn jedes_deck_hat_eigene_messwerte() {
        let t = Telemetrie::default();
        t.decks[DeckId::A.index()].setze_pegel(0.5, 0.3, 0.6);
        t.decks[DeckId::B.index()].setze_pegel(0.9, 0.7, 1.1);
        assert_eq!(t.decks[0].spitze(), 0.5);
        assert_eq!(t.decks[0].rms(), 0.3);
        assert_eq!(t.decks[1].spitze(), 0.9);
        assert_eq!(t.decks[1].rms(), 0.7);
        assert_eq!(t.decks[0].gehalten(), 0.6);
        assert_eq!(t.decks[1].gehalten(), 1.1);
    }

    #[test]
    fn masterpegel_ueberlebt_die_bit_umwandlung() {
        let t = Telemetrie::default();
        t.setze_master_pegel(0.8, 0.4, 1.2);
        assert_eq!(t.master_spitze(), 0.8);
        assert_eq!(t.master_rms(), 0.4);
        assert_eq!(t.master_gehalten(), 1.2);
    }

    #[test]
    fn ausgangsspitzen_bleiben_fuer_master_cue_und_booth_getrennt() {
        fn messung(seed: f64) -> super::super::master::Mastermessung {
            super::super::master::Mastermessung {
                vor_peak: seed as f32,
                nach_peak: (seed + 0.01) as f32,
                reduktion: 0.125,
                true_peak_block: super::super::truepeak::TruePeakWerte {
                    sample_peak: [seed, seed + 0.1],
                    true_peak: [seed + 1.0, seed + 1.1],
                    ungueltige_samples: 2,
                },
                true_peak_gehalten: super::super::truepeak::TruePeakWerte {
                    sample_peak: [seed + 2.0, seed + 2.1],
                    true_peak: [seed + 3.0, seed + 3.1],
                    ungueltige_samples: 7,
                },
                modus: super::super::master::Mastermodus::Clipper,
                qualitaet: super::super::master::Masterqualitaet::Oversampled4x,
                qualitaetswechsel_laeuft: true,
                oversampling_aktiv: true,
            }
        }

        let t = Telemetrie::default();
        let master = messung(0.1);
        let cue = messung(0.2);
        let booth = messung(0.3);
        t.setze_master_ausgang(master);
        t.setze_cue_ausgang(cue);
        t.setze_booth_ausgang(booth);

        let gelesen_master = t.master_ausgang();
        assert_eq!(gelesen_master.vor_peak, master.vor_peak);
        assert_eq!(gelesen_master.nach_peak, master.nach_peak);
        assert_eq!(gelesen_master.reduktion, master.reduktion);
        assert_eq!(gelesen_master.true_peak_block, master.true_peak_block);
        assert_eq!(gelesen_master.true_peak_gehalten, master.true_peak_gehalten);
        assert_eq!(gelesen_master.modus, master.modus);
        assert_eq!(gelesen_master.qualitaet, master.qualitaet);
        assert_eq!(
            gelesen_master.qualitaetswechsel_laeuft,
            master.qualitaetswechsel_laeuft
        );
        assert_eq!(gelesen_master.oversampling_aktiv, master.oversampling_aktiv);
        assert_eq!(
            t.cue_ausgang(),
            (cue.true_peak_block, cue.true_peak_gehalten)
        );
        assert_eq!(
            t.booth_ausgang(),
            (booth.true_peak_block, booth.true_peak_gehalten)
        );
    }

    #[test]
    fn eimer_steigen_monoton() {
        let mut letzter = 0usize;
        // Ueber vier Dekaden in feinen Schritten: Kein Sprung zurueck.
        let mut ns = 1u64;
        while ns < 200_000_000 {
            let e = eimer(ns);
            assert!(e >= letzter, "Eimer faellt bei {ns} ns: {e} nach {letzter}");
            assert!(e < EIMER);
            letzter = e;
            ns = ns + ns / 7 + 1;
        }
    }

    /// Die Umkehrung muss fuer jeden Index stimmen, nicht nur fuer die bequemen.
    #[test]
    fn eimer_und_untergrenze_passen_zusammen() {
        for i in 0..EIMER {
            let ns = eimer_untergrenze_ns(i);
            assert_eq!(eimer(ns), i, "Eimer {i} hat Untergrenze {ns} ns");
            // Und die Grenze darunter gehoert noch in den Eimer davor.
            if i > 0 {
                assert_eq!(
                    eimer(ns - 1),
                    i - 1,
                    "die Grenze von Eimer {i} liegt schief"
                );
            }
        }
    }

    #[test]
    fn der_eigene_ausgang_zaehlt_leere_puffer_statt_luecken() {
        use crate::audio::ausgang::{Befund, vorrat::Lage};
        let t = Takt::default();
        t.setze_eigenen_ausgang(true);
        t.melde_eintritt(75_000_000, 10_000_000, 480);
        let befund = |lage, still_ns| Befund {
            lage,
            vorrat_ns: 102_000_000,
            still_ns,
        };
        t.melde_fuellstand(befund(Lage::Ruhig, 0));
        assert_eq!((t.lies().luecken15, t.lies().luecken2), (0, 0));
        t.melde_fuellstand(befund(Lage::Knapp, 0));
        assert_eq!((t.lies().luecken15, t.lies().luecken2), (1, 0));
        t.melde_fuellstand(befund(Lage::Leer, 43_000_000));
        assert_eq!((t.lies().luecken15, t.lies().luecken2), (2, 1));
        t.melde_halt(65_000_000, 3_000_000);
        assert_eq!(t.nimm_ausfall(), (43.0, 62.0));
        assert_eq!(t.nimm_ausfall(), (0.0, 0.0), "gelesen ist geleert");
        assert_eq!(t.vorrat_ms(), 102.0);
        // Der Ersatzweg rechnet weiter aus den Lücken.
        t.setze_eigenen_ausgang(false);
        t.setze_vorrat(50);
        t.melde_eintritt(75_000_000, 10_000_000, 480);
        assert_eq!(t.lies().luecken2, 2);
    }

    /// Liegen 50 ms Ton im Gerät, hört niemand eine Lücke von 45 ms; eine von 51 ms schon.
    #[test]
    fn mit_vorrat_zaehlt_erst_die_luecke_die_ihn_leert() {
        let t = Takt::default();
        let ms = 1_000_000u64;
        t.setze_vorrat(50);
        t.melde_eintritt(45 * ms, 10 * ms, 480);
        assert_eq!(t.lies().luecken2, 0);
        t.melde_eintritt(51 * ms, 10 * ms, 480);
        assert_eq!(t.lies().luecken2, 1);
        // Der Nachholblock nach einem Halt ist selbst 45 ms lang; der nächste Halt von 60 ms leert das Gerät trotzdem.
        t.melde_eintritt(60 * ms, 45 * ms, 2_160);
        assert_eq!(t.lies().luecken2, 2);
        t.setze_vorrat(0);
        t.melde_eintritt(25 * ms, 10 * ms, 480);
        assert_eq!(t.lies().luecken2, 3, "ohne Vorrat gelten zwei Perioden");
    }

    #[test]
    fn eine_luecke_ueber_zwei_perioden_wird_gezaehlt() {
        let t = Takt::default();
        let periode = 10_000_000u64; // 10 ms
        // Puenktlich: nichts wird gezaehlt.
        t.melde_eintritt(periode, periode, 480);
        // 1,6 Perioden: nur die erste Schwelle.
        t.melde_eintritt(periode * 16 / 10, periode, 480);
        // 2,5 Perioden: beide.
        t.melde_eintritt(periode * 25 / 10, periode, 480);
        let f = t.lies();
        assert_eq!(f.luecken15, 2, "1,6 und 2,5 Perioden sind beide ueber 1,5");
        assert_eq!(f.luecken2, 1, "nur 2,5 Perioden ist ueber 2");
        assert!(
            (f.luecke_max_ms - 25.0).abs() < 0.01,
            "groesste Luecke 25 ms, gemessen {}",
            f.luecke_max_ms
        );
        assert!((f.periode_ms - 10.0).abs() < 0.01);
        assert_eq!(f.frames_min, 480, "die echte Blockgroesse wird mitgefuehrt");
        assert_eq!(f.frames_max, 480);
    }

    /// Die Kontrolle zum Test darueber: Ein puenktlicher Takt darf keine Luecke
    /// melden.
    #[test]
    fn ein_puenktlicher_takt_meldet_keine_luecke() {
        let t = Takt::default();
        let periode = 10_000_000u64;
        for _ in 0..100 {
            t.melde_eintritt(periode, periode, 480);
        }
        let f = t.lies();
        assert_eq!(f.luecken15, 0);
        assert_eq!(f.luecken2, 0);
    }

    #[test]
    fn deadline_nimmt_die_explizite_blockperiode_bei_jeder_groesse() {
        let t = Takt::default();
        let mut erwartet = 0;
        for frames in [128u64, 480, 1024, 128, 1024, 480] {
            let periode = frames * 1_000_000_000 / 48_000;
            // Der Eintritt darf einen ganz anderen Zeitraum melden: Seine
            // Messung gehoert zum vorigen Block, nicht zu dieser Rechenzeit.
            t.melde_eintritt(30_000_000, 30_000_000, frames as u32);
            t.melde_dauer(periode - 1, periode);
            t.melde_dauer(periode, periode);
            assert_eq!(t.lies().deadline_ueberschreitungen, erwartet);
            t.melde_dauer(periode + 1, periode);
            erwartet += 1;
            let f = t.lies();
            assert_eq!(f.deadline_ueberschreitungen, erwartet);
            assert_eq!(f.luecken15, 0, "Rechendauer ist keine Eintrittsluecke");
            assert_eq!(f.luecken2, 0);
        }
        assert_eq!(t.lies().fenster, 18);
    }

    #[test]
    fn deadline_ohne_periode_bleibt_unbewertet() {
        let t = Takt::default();
        t.melde_dauer(30_000_000, 0);
        let f = t.lies();
        assert_eq!(f.deadline_ueberschreitungen, 0);
        assert_eq!(f.fenster, 1);
        assert_eq!(f.dauer_max_ms, 30.0);
    }

    #[test]
    fn spaeter_eintritt_ist_keine_rechenzeitueberschreitung() {
        let t = Takt::default();
        t.melde_eintritt(30_000_000, 10_000_000, 480);
        t.melde_dauer(100_000, 10_000_000);
        let f = t.lies();
        assert_eq!(f.luecken2, 1);
        assert_eq!(f.deadline_ueberschreitungen, 0);
    }

    #[test]
    fn median_und_p99_kommen_aus_der_verteilung() {
        let t = Takt::default();
        // 98 mal 100 us, zweimal 20 ms. Der Median muss bei 100 us liegen,
        // das Maximum bei 20 ms - genau der Unterschied, den ein Mittelwert
        // verschluckt.
        for _ in 0..98 {
            t.melde_dauer(100_000, 10_000_000);
        }
        t.melde_dauer(20_000_000, 10_000_000);
        t.melde_dauer(20_000_000, 10_000_000);
        let f = t.lies();
        assert_eq!(f.fenster, 100);
        assert!(
            (f.dauer_median_ms - 0.1).abs() < 0.02,
            "Median sollte rund 0,1 ms sein, ist {}",
            f.dauer_median_ms
        );
        assert!(
            (f.dauer_max_ms - 20.0).abs() < 0.01,
            "Maximum 20 ms, gemessen {}",
            f.dauer_max_ms
        );
        assert!(
            f.dauer_p95_ms < 0.2,
            "p95 liegt noch unter den Ausreissern, ist {}",
            f.dauer_p95_ms
        );
        assert!(
            f.dauer_p99_ms > 1.0,
            "das 99. Perzentil muss die Ausreisser sehen, ist {}",
            f.dauer_p99_ms
        );
    }

    #[test]
    fn zuruecksetzen_leert_das_fenster_aber_nicht_die_periode() {
        let t = Takt::default();
        t.melde_eintritt(30_000_000, 10_000_000, 480);
        t.melde_dauer(10_000_001, 10_000_000);
        assert_eq!(t.lies().deadline_ueberschreitungen, 1);
        t.melde_stau(17);
        t.melde_bedienlatenz(4_000_000, jetzt_ns());
        t.zuruecksetzen();
        let f = t.lies();
        assert_eq!(f.luecken2, 0);
        assert_eq!(f.deadline_ueberschreitungen, 0);
        assert_eq!(f.fenster, 0);
        assert_eq!(f.befehle_stau, 0);
        assert_eq!(f.dauer_max_ms, 0.0);
        assert_eq!(f.bedien_max_ms, 0.0);
        assert!((f.periode_ms - 10.0).abs() < 0.01, "die Periode bleibt");
    }

    #[test]
    fn bedienlatenz_behaelt_ihr_maximum() {
        let t = Takt::default();
        let jetzt = jetzt_ns();
        t.melde_bedienlatenz(120_000_000, jetzt);
        t.melde_bedienlatenz(2_000_000, jetzt);
        let f = t.lies();
        assert!((f.bedien_ms - 2.0).abs() < 0.01, "letzte ist 2 ms");
        assert!(
            (f.bedien_max_ms - 120.0).abs() < 0.01,
            "groesste bleibt 120 ms"
        );
    }

    #[test]
    fn jeder_fehlercode_hat_klartext() {
        for code in [
            fehlercode::KEINER,
            fehlercode::XRUN,
            fehlercode::GERAET_GEWECHSELT,
            fehlercode::NEUAUFBAU_NOETIG,
            fehlercode::ECHTZEIT_VERWEIGERT,
            fehlercode::UNBEKANNT,
            12345,
        ] {
            assert!(!fehlercode::klartext(code).is_empty());
        }
    }

    /// Jeder Neuaufbau-Grund hat ein Wort — und jeder ein eigenes.
    ///
    /// Die Kontrolle steckt in der zweiten Zusicherung. Sonst stünde im Log
    /// „Ausgabegerät weg", wenn der Kopfhörer weg ist, und man suchte an der falschen
    /// Buchse.
    #[test]
    fn jeder_neuaufbau_grund_hat_ein_eigenes_wort() {
        let gruende = [
            neuaufbaugrund::STREAM_WEG,
            neuaufbaugrund::CUE_WEG,
            neuaufbaugrund::BOOTH_WEG,
            neuaufbaugrund::THREAD_TOT,
            neuaufbaugrund::PRUEFSTAND,
            neuaufbaugrund::GERAET_GEWECHSELT,
            neuaufbaugrund::KEINE_AUSGABE,
        ];
        let mut worte = Vec::new();
        for grund in gruende {
            let text = neuaufbaugrund::klartext(grund);
            assert!(!text.is_empty(), "Grund {grund} hat kein Wort");
            assert!(
                !worte.contains(&text),
                "Grund {grund} teilt sich sein Wort mit einem anderen: {text}"
            );
            worte.push(text);
        }
        assert_eq!(
            neuaufbaugrund::klartext(neuaufbaugrund::KEINER),
            "kein Grund"
        );
        assert_eq!(neuaufbaugrund::klartext(9999), "unbekannter Grund");
    }

    // ── Der Takt-Wächter ────────────────────────────────────────────────

    /// Ein Fenster, wie der Steuer-Thread es liest. Nur die vier Zahlen,
    /// auf die der Wächter sieht — der Rest steht auf Vorgabe.
    fn fenster(luecken2: u64, luecke_ms: f32, dauer_ms: f32, callbacks: u64) -> TaktFenster {
        TaktFenster {
            periode_ms: 10.0,
            luecke_max_ms: luecke_ms,
            luecken2,
            dauer_max_ms: dauer_ms,
            fenster: callbacks,
            ..Default::default()
        }
    }

    /// Der zweite Aussetzer nennt seine eigene Länge, nicht den Höchstwert des Laufs.
    #[test]
    fn jeder_aussetzer_nennt_seine_eigene_laenge() {
        let t = Takt::default();
        let mut w = TaktWaechter::default();
        let beginn = Instant::now();
        let mut blick = |t: &Takt, s: u64| {
            let f = t.lies();
            w.merke(t.nimm_juengste());
            w.pruefe(&f, beginn + Duration::from_secs(s))
        };
        t.melde_eintritt(80_000_000, 10_000_000, 480);
        t.melde_dauer(1_000_000, 10_000_000);
        let erste = blick(&t, 0).unwrap();
        assert_eq!((erste.luecke_ms, erste.luecke_max_ms), (80.0, 80.0));
        t.melde_eintritt(10_000_000, 10_000_000, 480);
        t.melde_dauer(1_000_000, 10_000_000);
        assert_eq!(blick(&t, 8), None);
        t.melde_eintritt(30_000_000, 10_000_000, 480);
        t.melde_dauer(1_000_000, 10_000_000);
        let zweite = blick(&t, 10).unwrap();
        assert_eq!((zweite.luecke_ms, zweite.luecke_max_ms), (30.0, 80.0));
        // Innerhalb der Sperre verschwiegen, in der nächsten Zeile mit seiner Länge genannt.
        t.melde_eintritt(50_000_000, 10_000_000, 480);
        t.melde_dauer(1_000_000, 10_000_000);
        assert_eq!(blick(&t, 12), None);
        t.melde_dauer(1_000_000, 10_000_000);
        assert_eq!(blick(&t, 14), None);
        t.melde_eintritt(25_000_000, 10_000_000, 480);
        t.melde_dauer(1_000_000, 10_000_000);
        let dritte = blick(&t, 16).unwrap();
        assert_eq!((dritte.luecke_ms, dritte.unterdrueckt), (50.0, 1));
    }

    /// Der erste Blick hat nichts, wovon er das Grössere wäre.
    ///
    /// Und die Kontrolle steht in derselben Prüfung: Der zweite Blick
    /// mit einer grösseren Lücke muss melden. Ein Wächter, der beim ersten
    /// Mal schweigt, weil er immer schweigt, fiele hier durch.
    #[test]
    fn der_erste_blick_uebernimmt_die_maxima_schweigend() {
        let mut w = TaktWaechter::default();
        let jetzt = Instant::now();
        assert_eq!(
            w.pruefe(&fenster(0, 12.5, 3.4, 100), jetzt),
            None,
            "beim ersten Blick gibt es kein voriges Maximum"
        );
        let m = w
            .pruefe(&fenster(0, 14.0, 3.4, 200), jetzt)
            .expect("eine groessere Luecke ist ein Anlass");
        assert_eq!(m.anlass, TaktAnlass::NeueLuecke);
        assert_eq!(m.luecke_max_ms, 14.0);
    }

    /// Ein Zähler ist etwas anderes als ein Maximum: Von 0 auf 2 ist ein Ereignis, auch
    /// beim allerersten Blick.
    #[test]
    fn ein_aussetzer_meldet_sich_auch_beim_ersten_blick() {
        let mut w = TaktWaechter::default();
        let m = w
            .pruefe(&fenster(2, 70.9, 52.6, 100), Instant::now())
            .expect("luecken2 = 2 ist ein Aussetzer");
        assert_eq!(m.anlass, TaktAnlass::Aussetzer);
        assert_eq!(m.luecken2, 2);
        assert_eq!(m.neue_luecken2, 2);
        assert_eq!(m.unterdrueckt, 0);
        // Die Begleitzahlen fahren mit, auch wenn sie nicht der Anlass sind
        // — sonst stünde im Log ein Aussetzer ohne seinen Zusammenhang.
        assert_eq!(m.luecke_max_ms, 70.9);
        assert_eq!(m.dauer_max_ms, 52.6);
        assert_eq!(m.periode_ms, 10.0);
    }

    /// Kontrolle zum Ganzen: Ein unveränderter Stand ist kein Ereignis.
    /// Ohne diese Prüfung wäre ein Wächter, der immer meldet, oben grün.
    #[test]
    fn derselbe_stand_meldet_kein_zweites_mal() {
        let mut w = TaktWaechter::default();
        let jetzt = Instant::now();
        assert!(w.pruefe(&fenster(1, 20.0, 5.0, 100), jetzt).is_some());
        for n in 1..5 {
            assert_eq!(
                w.pruefe(
                    &fenster(1, 20.0, 5.0, 100 + n * 25),
                    jetzt + MELDE_ABSTAND * n as u32
                ),
                None,
                "Runde {n}: nichts hat sich geaendert"
            );
        }
    }

    /// Die Sperre schweigt — aber sie zählt, was sie verschweigt.
    #[test]
    fn die_sperre_zaehlt_was_sie_verschweigt() {
        let mut w = TaktWaechter::default();
        let t0 = Instant::now();
        assert!(w.pruefe(&fenster(1, 20.0, 5.0, 100), t0).is_some());
        // Zwei weitere Aussetzer innerhalb der Sperre: kein Wort.
        assert_eq!(
            w.pruefe(&fenster(2, 20.0, 5.0, 125), t0 + Duration::from_secs(1)),
            None
        );
        assert_eq!(
            w.pruefe(&fenster(3, 20.0, 5.0, 150), t0 + Duration::from_secs(2)),
            None
        );
        // Danach wieder, und die Zeile sagt, wie viele sie verschluckt hat.
        let m = w
            .pruefe(&fenster(4, 20.0, 5.0, 200), t0 + Duration::from_secs(6))
            .expect("nach der Sperre wird wieder gemeldet");
        assert_eq!(m.unterdrueckt, 2);
        assert_eq!(m.luecken2, 4, "der Zaehler selbst verliert nichts");
        assert_eq!(m.neue_luecken2, 1, "seit der letzten Runde kam einer dazu");
    }

    /// Ein Zurücksetzen des Fensters ist kein Ereignis — und der Wächter
    /// bleibt danach nicht auf dem alten Maximum sitzen.
    ///
    /// Die zweite Hälfte ist die eigentliche Prüfung.
    #[test]
    fn ein_zuruecksetzen_ist_kein_ereignis_und_macht_nicht_taub() {
        let mut w = TaktWaechter::default();
        let t0 = Instant::now();
        assert!(w.pruefe(&fenster(0, 70.0, 50.0, 5000), t0).is_none());
        assert!(
            w.pruefe(&fenster(0, 71.0, 50.0, 5100), t0)
                .is_some_and(|m| m.anlass == TaktAnlass::NeueLuecke)
        );
        // Jetzt setzt jemand zurueck: Der Fensterzaehler faellt.
        assert_eq!(
            w.pruefe(&fenster(0, 0.0, 0.0, 0), t0 + Duration::from_secs(10)),
            None,
            "ein Neuanfang ist kein Aussetzer"
        );
        // Und 30 ms sind im neuen Fenster ein Maximum, obwohl sie im alten
        // keines gewesen waeren.
        let m = w
            .pruefe(&fenster(0, 30.0, 0.0, 50), t0 + Duration::from_secs(20))
            .expect("im neuen Fenster ist 30 ms das Maximum");
        assert_eq!(m.anlass, TaktAnlass::NeueLuecke);
        assert_eq!(m.luecke_max_ms, 30.0);
    }

    /// Die Rangfolge: Ein Aussetzer schlägt ein neues Maximum, ein neues
    /// Lückenmaximum schlägt eine neue Dauer. Sonst hiesse eine Zeile über
    /// einen hörbaren Ausfall „neue Rechenzeit".
    #[test]
    fn der_schwerste_anlass_steht_in_der_zeile() {
        let mut w = TaktWaechter::default();
        let t0 = Instant::now();
        assert!(w.pruefe(&fenster(0, 10.0, 2.0, 100), t0).is_none());
        // Alles drei auf einmal.
        let m = w
            .pruefe(&fenster(1, 40.0, 9.0, 200), t0)
            .expect("drei Anlaesse sind mindestens einer");
        assert_eq!(m.anlass, TaktAnlass::Aussetzer);
        // Nur Luecke und Dauer.
        let m = w
            .pruefe(&fenster(1, 45.0, 11.0, 300), t0 + Duration::from_secs(6))
            .expect("zwei Anlaesse");
        assert_eq!(m.anlass, TaktAnlass::NeueLuecke);
        // Nur die Dauer.
        let m = w
            .pruefe(&fenster(1, 45.0, 12.0, 400), t0 + Duration::from_secs(12))
            .expect("ein Anlass");
        assert_eq!(m.anlass, TaktAnlass::NeueDauer);
    }
}

#[cfg(test)]
mod transportmessung_proben {
    use super::*;
    #[test]
    fn nummer_und_bedienzeit_sind_gemeinsam_gueltig_oder_unmessbar() {
        let m = TransportMessstelle::default();
        assert!(m.lies().is_none());
        m.setze(7, Some(21_000_123));
        let s = m.lies().unwrap();
        assert_eq!(s.nummer, 7);
        assert_eq!(s.bedien_ms, 21.000123);
        m.setze(8, None);
        assert!(m.lies().is_none(), "keine Uhrdaten sind kein Nullerfolg");
        m.setze(9, Some(0));
        let s = m.lies().unwrap();
        assert_eq!((s.nummer, s.bedien_ms), (9, 0.0));
    }
}

#[cfg(test)]
mod stereo_seqlock_proben {
    use super::*;
    use crate::audio::dsp::StereoStand;
    use std::sync::Arc;

    /// Der Leser sieht nie ein zerrissenes Paar: Alle sechs Felder eines Standes stammen aus demselben `setze`.
    ///
    /// Dieser Test ist auf x86 auch ohne den Zaun grün — Total Store Order lässt die Stores des Schreibers ohnehin in
    /// ihrer Reihenfolge sichtbar werden, der Fehler wäre erst auf ARM zu sehen. Er bewacht das Verhalten (Konsistenz,
    /// Fortschritt), nicht den Zaun; den Zaun bewacht der Test darunter.
    #[test]
    fn stereo_telemetrie_liefert_nie_ein_zerrissenes_paar() {
        let t = Arc::new(StereoTelemetrie::default());
        let aus = Arc::new(AtomicBool::new(false));
        let gesehen = Arc::new(AtomicU32::new(0));
        let zerrissen = Arc::new(AtomicU32::new(0));
        let leser = {
            let (t, aus) = (Arc::clone(&t), Arc::clone(&aus));
            let (gesehen, zerrissen) = (Arc::clone(&gesehen), Arc::clone(&zerrissen));
            std::thread::spawn(move || {
                while !aus.load(Ordering::Acquire) {
                    if let Some(s) = t.lies() {
                        gesehen.fetch_add(1, Ordering::Relaxed);
                        let n = s.frames as f32;
                        if s.spitze_links != n
                            || s.spitze_rechts != n + 1.0
                            || s.rms_links != n + 2.0
                            || s.rms_rechts != n + 3.0
                            || s.korrelation != Some(n + 4.0)
                            || s.mitte_rms != n + 5.0
                            || s.seite_rms != n + 6.0
                            || s.kanaele_gleich != s.frames.is_multiple_of(2)
                        {
                            zerrissen.fetch_add(1, Ordering::Relaxed);
                        }
                    }
                }
            })
        };
        let start = Instant::now();
        let mut zaehler = 0u32;
        while gesehen.load(Ordering::Relaxed) < 1_000 && start.elapsed() < Duration::from_secs(10) {
            // Zyklisch, damit jeder Wert in `f32` exakt bleibt (unter 2^24).
            zaehler = zaehler % 1_000_000 + 1;
            let n = zaehler as f32;
            t.setze(StereoStand {
                spitze_links: n,
                spitze_rechts: n + 1.0,
                rms_links: n + 2.0,
                rms_rechts: n + 3.0,
                korrelation: Some(n + 4.0),
                frames: zaehler,
                mitte_rms: n + 5.0,
                seite_rms: n + 6.0,
                kanaele_gleich: zaehler.is_multiple_of(2),
            });
        }
        aus.store(true, Ordering::Release);
        leser.join().unwrap();
        assert!(
            gesehen.load(Ordering::Relaxed) >= 1_000,
            "der Leser hat in 10 s keine tausend Stände gesehen: Der Test misst nichts"
        );
        assert_eq!(zerrissen.load(Ordering::Relaxed), 0);
    }

    /// Der Schreibweg hat seinen Release-Zaun zwischen dem ersten Zählschritt und den Datenstores.
    ///
    /// Ein Formtest: Er befragt den Quelltext, weil das Speichermodell hier auf x86 nicht zu erschüttern ist (Test
    /// darüber). Die Rust-Doku zu `std::sync::atomic::fence` verlangt für die Synchronisation zweier Zäune einen
    /// Release-Zaun, *gefolgt von* einem atomaren Schreibzugriff — hier den Datenstores — und im Leser einen
    /// Acquire-Zaun hinter einem atomaren Lesezugriff.
    #[test]
    fn stereo_telemetrie_setze_hat_den_release_zaun_zwischen_zaehler_und_daten() {
        let quelle = include_str!("telemetrie.rs");
        // Der Rumpf einer Methode (Einrückung 4) ohne jedes Leerzeichen, damit `cargo fmt` nichts verschieben kann.
        let rumpf = |kopf: &str| -> String {
            let ab = &quelle[quelle.find(kopf).expect("Kopf der Methode fehlt")..];
            let bis = ab.find("\n    }\n").expect("Ende der Methode fehlt");
            ab[..bis].split_whitespace().collect()
        };
        let zaun_steht_dazwischen = |rumpf: &str| {
            let zaehler = rumpf.find("fetch_add(1,").expect("kein Zählschritt");
            let daten = rumpf.find(".store(").expect("kein Datenstore");
            rumpf
                .find("fence(Ordering::Release)")
                .is_some_and(|zaun| zaehler < zaun && zaun < daten)
        };
        assert!(
            zaun_steht_dazwischen(&rumpf(
                "pub(super) fn setze(&self, nummer: u64, dauer_ns: Option<u64>)"
            )),
            "Kontrolle: Der Prüfer findet den Zaun nicht, wo er steht"
        );
        assert!(
            zaun_steht_dazwischen(&rumpf("pub fn setze(&self, s: super::dsp::StereoStand)")),
            "StereoTelemetrie::setze: Der Release-Zaun fehlt oder steht nicht zwischen Zählschritt und Datenstores"
        );
    }

    /// Der Bericht nennt die gehörte Stelle, die Streamquelle fragt den Lesekopf.
    #[test]
    fn der_lesekopf_steht_neben_der_gehoerten_stelle() {
        let t = DeckTelemetrie::default();
        t.position.store(4_800, Ordering::Relaxed);
        assert_eq!(t.lesekopf(), 4_800, "noch nichts gemeldet: die eine Stelle");
        t.setze_stelle(4_800, 6_100);
        assert_eq!(t.position.load(Ordering::Relaxed), 4_800);
        assert_eq!(t.lesekopf(), 6_100);
        t.setze_stelle(0, 0);
        assert_eq!(t.lesekopf(), 0, "Frame null ist eine Stelle, keine Lücke");
    }
}
